// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;

use resvg::usvg::roxmltree::{Document, Node};

use super::{fragments, href_fragment, stylesheets};

const MAX_STYLESHEET_BYTES: usize = 16 * 1024;
const MAX_STYLESHEET_SELECTORS: usize = 128;
const MAX_STYLESHEET_DECLARATIONS: usize = 256;
const MAX_CSS_COPIES: usize = 65_536;
const MAX_CSS_COPY_BYTES: usize = 8 * 1024 * 1024;
const MAX_FILTER_CHILDREN: usize = 32;
const MAX_FILTER_COPIES: usize = 4096;
const MAX_FILTER_COPY_BYTES: usize = 4 * 1024 * 1024;
const MAX_GRADIENT_STOPS: usize = 256;
const MAX_GRADIENT_STOP_COPIES: usize = 32_768;
const MAX_DEFINITION_LINKS: usize = 32;

/// Bounds CSS copies and the conversion of referenced filters and gradients.
pub(super) struct MaterialBudget<'a> {
    definitions: Definitions<'a>,
    stylesheet: PaintCost,
    css_declarations: usize,
    css_bytes: usize,
    css_declarations_left: usize,
    css_bytes_left: usize,
    filters_left: usize,
    filter_bytes_left: usize,
    stops_left: usize,
}

impl<'a> MaterialBudget<'a> {
    pub(super) fn new(document: &'a Document<'_>) -> Option<Self> {
        let definitions = Definitions::new(document)?;
        let mut stylesheet = PaintCost::default();
        let mut selectors = 0;
        let mut declarations = 0;
        let mut bytes = 0;
        let mut css_declarations = 0;
        let mut css_bytes = 0;
        for css in stylesheets(document) {
            let selector_count = css.bytes().filter(|b| matches!(b, b'{' | b',')).count();
            let declaration_count = css.bytes().filter(|b| *b == b':').count();
            selectors += selector_count;
            declarations += declaration_count;
            bytes += css.len();
            if selectors > MAX_STYLESHEET_SELECTORS
                || declarations > MAX_STYLESHEET_DECLARATIONS
                || bytes > MAX_STYLESHEET_BYTES
            {
                return None;
            }
            // simplecss duplicates a rule's declarations for each selector in its list.
            css_declarations += declaration_count * selector_count;
            css_bytes += css.len() * selector_count;
            stylesheet.add(definitions.paint_cost(css, css.contains("filter")));
        }
        Some(Self {
            definitions,
            stylesheet,
            css_declarations,
            css_bytes,
            css_declarations_left: MAX_CSS_COPIES,
            css_bytes_left: MAX_CSS_COPY_BYTES,
            filters_left: MAX_FILTER_COPIES,
            filter_bytes_left: MAX_FILTER_COPY_BYTES,
            stops_left: MAX_GRADIENT_STOP_COPIES,
        })
    }

    pub(super) fn charge(&mut self, node: Node<'_, '_>, inherited: PaintCost) -> Option<PaintCost> {
        self.css_declarations_left = self
            .css_declarations_left
            .checked_sub(self.css_declarations)?;
        self.css_bytes_left = self.css_bytes_left.checked_sub(self.css_bytes)?;
        let mut paint = self.stylesheet;
        for attr in node.attributes() {
            let value = attr.value();
            match attr.name() {
                "fill" | "stroke" => paint.add(self.definitions.paint_cost(value, false)),
                "filter" => paint.add(self.definitions.paint_cost(value, true)),
                "style" => {
                    let declarations = value.bytes().filter(|b| *b == b':').count();
                    self.css_declarations_left =
                        self.css_declarations_left.checked_sub(declarations)?;
                    self.css_bytes_left = self.css_bytes_left.checked_sub(value.len())?;
                    paint.add(self.definitions.paint_cost(value, value.contains("filter")));
                }
                _ => {}
            }
        }
        if paint.inherits_filter {
            paint.filters = paint.filters.max(inherited.filters);
            paint.filter_bytes = paint.filter_bytes.max(inherited.filter_bytes);
        }
        paint.stops = paint.stops.max(inherited.stops);
        self.filters_left = self.filters_left.checked_sub(paint.filters)?;
        self.filter_bytes_left = self.filter_bytes_left.checked_sub(paint.filter_bytes)?;
        // The inherited maximum covers one fill and one stroke on each expanded element.
        self.stops_left = self.stops_left.checked_sub(paint.stops * 2)?;
        Some(paint)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct PaintCost {
    filters: usize,
    filter_bytes: usize,
    stops: usize,
    inherits_filter: bool,
}

impl PaintCost {
    fn add(&mut self, other: Self) {
        self.filters = self.filters.saturating_add(other.filters);
        self.filter_bytes = self.filter_bytes.saturating_add(other.filter_bytes);
        self.stops = self.stops.max(other.stops);
        self.inherits_filter |= other.inherits_filter;
    }
}

#[derive(Clone, Copy)]
enum Material {
    Filter { children: usize, bytes: usize },
    Gradient { stops: usize },
}

impl Material {
    fn with_inherited(self, inherited: Self) -> Self {
        match (self, inherited) {
            (
                Self::Filter { children, bytes },
                Self::Filter {
                    children: linked,
                    bytes: linked_bytes,
                },
            ) => Self::Filter {
                children: children.max(linked),
                bytes: bytes.max(linked_bytes),
            },
            (Self::Gradient { stops }, Self::Gradient { stops: linked }) => Self::Gradient {
                stops: stops.max(linked),
            },
            _ => self,
        }
    }
}

struct Definition<'a> {
    material: Material,
    href: Option<&'a str>,
}

struct Definitions<'a> {
    ids: HashMap<&'a str, Material>,
}

impl<'a> Definitions<'a> {
    fn new(document: &'a Document<'_>) -> Option<Self> {
        let mut definitions = HashMap::new();
        for node in document.descendants().filter(Node::is_element) {
            let material = match node.tag_name().name() {
                "filter" => {
                    if node.children().filter(Node::is_element).count() > MAX_FILTER_CHILDREN {
                        return None;
                    }
                    let mut elements = 0;
                    let mut bytes = 0;
                    for child in node.descendants().skip(1).filter(Node::is_element) {
                        elements += 1;
                        bytes += child
                            .attributes()
                            .map(|attr| attr.value().len())
                            .sum::<usize>();
                    }
                    Material::Filter {
                        children: elements,
                        bytes,
                    }
                }
                "linearGradient" | "radialGradient" => {
                    let stops = node
                        .children()
                        .filter(|child| child.has_tag_name("stop"))
                        .count();
                    if stops > MAX_GRADIENT_STOPS {
                        return None;
                    }
                    Material::Gradient { stops }
                }
                _ => continue,
            };
            let mut links = node
                .attributes()
                .filter(|attr| attr.name() == "href")
                .map(|attr| attr.value());
            let link = links.next();
            if links.any(|other| Some(other) != link) {
                return None;
            }
            let href = link.and_then(href_fragment);
            for id in node.attributes().filter(|attr| attr.name() == "id") {
                if definitions
                    .insert(id.value(), Definition { material, href })
                    .is_some()
                {
                    return None;
                }
            }
        }
        let mut ids = HashMap::with_capacity(definitions.len());
        for (&id, definition) in &definitions {
            let mut material = definition.material;
            let mut link = definition.href.and_then(|id| definitions.get(id));
            // A filter or gradient derives its children from a single definition in its chain.
            for _ in 0..MAX_DEFINITION_LINKS {
                let Some(target) = link else { break };
                material = material.with_inherited(target.material);
                link = target.href.and_then(|id| definitions.get(id));
            }
            if link.is_some() {
                return None;
            }
            ids.insert(id, material);
        }
        Some(Self { ids })
    }

    fn paint_cost(&self, value: &str, may_contain_filter: bool) -> PaintCost {
        let mut paint = PaintCost::default();
        if may_contain_filter {
            // CSS filter functions also create primitives without a URL reference.
            paint.filters = value.bytes().filter(|b| *b == b'(').count();
            paint.inherits_filter = value.contains("inherit");
        }
        for target in fragments(value).filter_map(|id| self.ids.get(id)) {
            match *target {
                Material::Filter { children, bytes } if may_contain_filter => {
                    paint.filters = paint.filters.saturating_add(children);
                    paint.filter_bytes = paint.filter_bytes.saturating_add(bytes);
                }
                Material::Gradient { stops } => paint.stops = paint.stops.max(stops),
                Material::Filter { .. } => {}
            }
        }
        paint
    }
}
