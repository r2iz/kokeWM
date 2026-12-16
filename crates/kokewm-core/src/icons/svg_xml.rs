// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;

use resvg::usvg::roxmltree::{Document, Node, ParsingOptions};

mod materials;

use materials::{MaterialBudget, PaintCost};

const MAX_ELEMENTS: usize = 8192;
const MAX_DEPTH: usize = 64;
const MAX_USE_ELEMENTS: usize = 128;
const MAX_EFFECT_DEFINITIONS: usize = 256;
const MAX_EXPANDED_ATTRIBUTE_BYTES: usize = 4 * 1024 * 1024;
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

/// Bounds the XML structure and reference expansion before usvg builds its scene.
pub(super) fn parse(bytes: &[u8]) -> Option<Document<'_>> {
    let text = std::str::from_utf8(bytes).ok()?;
    scan(text)?;
    let document = Document::parse_with_options(
        text,
        ParsingOptions {
            // The scan allows legacy doctypes without an internal subset.
            allow_dtd: true,
            entity_resolver: None,
            nodes_limit: 3 * MAX_ELEMENTS as u32 + 1,
        },
    )
    .ok()?;
    validate_references(&document)?;
    Some(document)
}

fn scan(mut text: &str) -> Option<()> {
    let mut elements = 0;
    let mut uses = 0;
    let mut effects = 0;
    let mut depth = 0usize;
    while let Some((_, markup)) = text.split_once('<') {
        let delimited = [("!--", "-->"), ("![CDATA[", "]]>"), ("?", "?>")];
        if let Some((section, end)) = delimited
            .into_iter()
            .find_map(|(start, end)| markup.strip_prefix(start).map(|section| (section, end)))
        {
            text = section.split_once(end)?.1;
            continue;
        }

        let doctype = markup.starts_with("!DOCTYPE");
        let end = tag_end(markup, doctype)?;
        let tag = &markup[..end];
        text = &markup[end + 1..];
        if doctype {
            continue;
        }
        if tag.starts_with('/') {
            depth = depth.checked_sub(1)?;
            continue;
        }
        if tag.starts_with('!') {
            return None;
        }
        let name = tag.split([' ', '\t', '\r', '\n', '/']).next()?;
        let local_name = name.rsplit(':').next()?;
        if matches!(local_name, "pattern" | "marker" | "feImage") {
            return None;
        }
        elements += 1;
        uses += usize::from(local_name == "use");
        effects += usize::from(matches!(local_name, "clipPath" | "mask" | "filter"));
        if elements > MAX_ELEMENTS
            || uses > MAX_USE_ELEMENTS
            || effects > MAX_EFFECT_DEFINITIONS
            || depth >= MAX_DEPTH
        {
            return None;
        }
        if !tag.ends_with('/') {
            depth += 1;
        }
    }
    (depth == 0).then_some(())
}

fn tag_end(markup: &str, doctype: bool) -> Option<usize> {
    let mut quote = None;
    for (index, byte) in markup.bytes().enumerate() {
        match quote {
            Some(delimiter) if delimiter == byte => quote = None,
            Some(_) => {}
            None => match byte {
                b'\'' | b'"' => quote = Some(byte),
                b'>' => return Some(index),
                b'[' if doctype => return None,
                _ => {}
            },
        }
    }
    None
}

fn validate_references(document: &Document<'_>) -> Option<()> {
    let mut references = References::default();
    for node in document.descendants().filter(Node::is_element) {
        if let Some(id) = node.attribute("id") {
            // usvg resolves use targets to the first element with the unqualified ID.
            references.uses.entry(id).or_insert(node);
        }
        if matches!(node.tag_name().name(), "clipPath" | "mask") {
            for id in node.attributes().filter(|attr| attr.name() == "id") {
                if references.effects.insert(id.value(), node).is_some() {
                    return None;
                }
            }
        }
    }
    let materials = MaterialBudget::new(document)?;
    // Stylesheet rules can attach recursive effects to elements without an XML attribute.
    for stylesheet in stylesheets(document) {
        if inherits_effect(stylesheet)
            || effect_targets(stylesheet, &references.effects)
                .next()
                .is_some()
        {
            return None;
        }
    }
    let mut budget = ExpansionBudget {
        elements: MAX_ELEMENTS,
        attribute_bytes: MAX_EXPANDED_ATTRIBUTE_BYTES,
        materials,
    };
    count_expanded_elements(
        document.root_element(),
        1,
        &references,
        &mut budget,
        PaintCost::default(),
    )
}

fn stylesheets<'a>(document: &'a Document<'_>) -> impl Iterator<Item = &'a str> {
    document
        .descendants()
        .filter(|node| node.has_tag_name("style"))
        .filter_map(|node| node.text())
}

#[derive(Default)]
struct References<'a, 'input> {
    uses: HashMap<&'a str, Node<'a, 'input>>,
    effects: HashMap<&'a str, Node<'a, 'input>>,
}

struct ExpansionBudget<'a> {
    elements: usize,
    attribute_bytes: usize,
    materials: MaterialBudget<'a>,
}

fn count_expanded_elements<'a, 'input>(
    node: Node<'a, 'input>,
    depth: usize,
    references: &References<'a, 'input>,
    budget: &mut ExpansionBudget<'a>,
    inherited: PaintCost,
) -> Option<()> {
    if depth > MAX_DEPTH {
        return None;
    }
    budget.elements = budget.elements.checked_sub(1)?;
    let paint = budget.materials.charge(node, inherited)?;
    for attr in node.attributes() {
        let value = attr.value();
        budget.attribute_bytes = budget.attribute_bytes.checked_sub(value.len())?;
        if (matches!(attr.name(), "clip-path" | "mask") && value == "inherit")
            || (attr.name() == "style" && inherits_effect(value))
        {
            return None;
        }
        for target in effect_targets(value, &references.effects) {
            count_expanded_elements(target, depth + 1, references, budget, paint)?;
        }
    }
    if node.tag_name().name() == "use" {
        let href = node
            .attribute((XLINK_NS, "href"))
            .or_else(|| node.attribute("href"));
        // Match usvg's fragment lookup, counting each referenced subtree at every use.
        let target = href
            .and_then(href_fragment)
            .and_then(|id| references.uses.get(id));
        if let Some(&target) = target {
            count_expanded_elements(target, depth + 2, references, budget, paint)?;
        }
    }
    for child in node.children().filter(Node::is_element) {
        count_expanded_elements(child, depth + 1, references, budget, paint)?;
    }
    Some(())
}

fn inherits_effect(style: &str) -> bool {
    style.contains("inherit") && (style.contains("clip-path") || style.contains("mask"))
}

fn effect_targets<'a, 'input, 'text>(
    value: &'text str,
    ids: &'text HashMap<&'a str, Node<'a, 'input>>,
) -> impl Iterator<Item = Node<'a, 'input>> + 'text {
    fragments(value).filter_map(|fragment| ids.get(fragment).copied())
}

fn href_fragment(value: &str) -> Option<&str> {
    value
        .trim_ascii_start()
        .strip_prefix('#')?
        .split(' ')
        .next()
}

fn fragments(value: &str) -> impl Iterator<Item = &str> {
    value.match_indices("url(").filter_map(|(index, open)| {
        let value = value[index + open.len()..].trim_ascii_start();
        Some(match value.as_bytes().first().copied()? {
            quote @ (b'\'' | b'"') => value[1..]
                .trim_ascii_start()
                .strip_prefix('#')?
                .split_once(char::from(quote))?
                .0
                .trim_end(),
            _ => value.strip_prefix('#')?.split([' ', ')']).next()?,
        })
    })
}
