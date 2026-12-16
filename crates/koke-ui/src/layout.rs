// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's tree laid out (m6-plan 3.30, 4.2; ADR-031 decisions 2, 9, 34): flexbox
//! (taffy, hidden here) in logical px, the origin at the decorated box's top-left.
//!
//! | Rule | |
//! |---|---|
//! | the root | as big as the window and its insets, at the origin (its size and margin are not read) |
//! | the client area | always the window's box, inside the insets (its size and margin are not read); laid out among its siblings at the window's size |
//! | absent nodes | not laid out (nor their subtrees) |
//! | text | one line: as wide as measured, or the room it has (it may shrink to nothing: the end goes to `…` or is cut) and as tall as measured |
//! | icons | a square of the font size, unless sized |
//! | images | of no size of their own: their style sizes them |
//! | borders | drawn inside the box's edge: they take no room (padding makes room) |
//! | rounding | none: a renderer snaps each edge to its output's pixels (ADR-012) |
//!
//! A [`LayoutInput`] is owned and measured: [`layout`] reads nothing else, so a tree of more
//! than [`SYNC_LAYOUT_NODES`] nodes, or of a [`LayoutInput::cost`] over [`SYNC_LAYOUT_COST`],
//! is laid out on the [`LayoutWorker`](crate::LayoutWorker) and its [`Layout`] taken in later
//! (the user's answers of 2026-10-23 and J-4253; [`Place`]).

use std::collections::HashMap;

use koke_geom::{Point, Rect, Size};
use taffy::prelude::{
    AlignItems, AvailableSpace, Dimension, Display, FlexDirection, JustifyContent,
    LengthPercentage, LengthPercentageAuto, Size as TaffySize, Style as Flex,
};

use self::flex::{FlexTree, Leaf};

use crate::limits::{LAYOUT_COST_DEPTH, SYNC_LAYOUT_COST, SYNC_LAYOUT_NODES};
use crate::node::NodeId;
use crate::resolve::Selection;
use crate::resolved::LayoutStyle;
use crate::state::WindowFacts;
use crate::style::{Align, Direction, FontFamily, Justify, Length, Sides};
use crate::tree::{Insets, Tree};
use crate::walked::WalkedContent;

mod flex;

/// The logical px of one decoration, the origin at its decorated box's top-left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiSpace {}

/// A rectangle of a decoration.
pub type UiRect = Rect<f64, UiSpace>;
/// A point of a decoration.
pub type UiPoint = Point<f64, UiSpace>;

/// A rectangle of `x, y, w, h` (a negative or non-finite extent is none).
pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> UiRect {
    let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
    let size = Size::new(finite(w).max(0.0), finite(h).max(0.0))
        .unwrap_or_else(|_| Size::new(0.0, 0.0).expect("zero is a size"));
    Rect::new(Point::new(finite(x), finite(y)), size).unwrap_or_else(|_| Rect::from_size(size))
}

/// A window's size, in whole logical px (its client area's).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct WindowSize {
    /// Across.
    pub width: u32,
    /// Down.
    pub height: u32,
}

/// A text to measure: one line, in logical px.
#[derive(Copy, Clone, Debug)]
pub struct TextRun<'a> {
    /// The text.
    pub text: &'a str,
    /// Its family.
    pub family: &'a FontFamily,
    /// Its size, logical px.
    pub size: f32,
    /// Its weight, `100..=900`.
    pub weight: u32,
}

/// A text's size on one line, logical px.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TextSize {
    /// Its natural width.
    pub width: f32,
    /// Its line's height.
    pub height: f32,
    /// From the line's top to the baseline.
    pub baseline: f32,
}

/// Measures text for the layout (`koke-text`'s shape cache in the app; [`FixedAdvance`] in
/// tests). Called when the [`LayoutInput`] is made, on the caller's thread.
pub trait TextMeasure {
    /// `run`'s size on one line.
    fn measure(&self, run: &TextRun<'_>) -> TextSize;
}

/// A [`TextMeasure`] of a fixed advance: every character is `advance` of the font size wide;
/// the line is `line_height` of it, the baseline `baseline` of it down.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct FixedAdvance {
    /// A character's width, of the font size.
    pub advance: f32,
    /// The line's height, of the font size.
    pub line_height: f32,
    /// The baseline, of the font size.
    pub baseline: f32,
}

impl Default for FixedAdvance {
    fn default() -> Self {
        Self {
            advance: 0.5,
            line_height: 1.25,
            baseline: 1.0,
        }
    }
}

impl TextMeasure for FixedAdvance {
    fn measure(&self, run: &TextRun<'_>) -> TextSize {
        TextSize {
            width: run.text.chars().count() as f32 * run.size * self.advance,
            height: run.size * self.line_height,
            baseline: run.size * self.baseline,
        }
    }
}

/// Where a layout runs.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// In the frame: at most [`SYNC_LAYOUT_NODES`] nodes and a cost of at most
    /// [`SYNC_LAYOUT_COST`].
    Frame,
    /// On the [`LayoutWorker`](crate::LayoutWorker).
    Worker,
}

impl Place {
    /// Where a layout of `nodes` nodes at a cost of `cost` runs.
    pub(crate) fn of(nodes: usize, cost: usize) -> Self {
        if nodes <= SYNC_LAYOUT_NODES && cost <= SYNC_LAYOUT_COST {
            Self::Frame
        } else {
            Self::Worker
        }
    }

    /// Where a tree of `tree_nodes` nodes is built (selected, laid out, its declared motion
    /// read) when `nodes` of them are laid out at a cost of `cost`: on the worker for a tree of
    /// more than [`SYNC_LAYOUT_NODES`] nodes whatever is present (its selection resolves every
    /// node's style, an absent one's too: CX1-4), else where its layout runs ([`Self::of`]).
    pub(crate) fn of_tree(tree_nodes: usize, nodes: usize, cost: usize) -> Self {
        if tree_nodes > SYNC_LAYOUT_NODES {
            Self::Worker
        } else {
            Self::of(nodes, cost)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Box,
    Text(TextSize),
    Icon(f32),
    Image,
    ClientArea,
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    id: NodeId,
    parent: Option<usize>,
    kind: Kind,
    /// Of the selection's styles.
    style: u32,
}

/// What a layout reads, measured and owned: the present nodes of a window's tree in one
/// combination, their styles and their texts' sizes, the window's size and insets.
#[derive(Clone, Debug)]
pub struct LayoutInput {
    window: WindowSize,
    insets: Insets,
    items: Vec<Item>,
    /// The selection the items' styles are of, shared (C-16: no copy of each node's style).
    selection: Selection,
    cost: usize,
}

/// Two inputs are equal when they lay out the same nodes of the same layout styles, however
/// they share the styles.
impl PartialEq for LayoutInput {
    fn eq(&self, other: &Self) -> bool {
        let item =
            |input: &Self, i: &Item| (i.id, i.parent, i.kind.clone(), input.style(i).clone());
        self.window == other.window
            && self.insets == other.insets
            && self.cost == other.cost
            && self.items.len() == other.items.len()
            && self
                .items
                .iter()
                .zip(&other.items)
                .all(|(a, b)| item(self, a) == item(other, b))
    }
}

impl LayoutInput {
    /// `tree` as `selection` has it, for a window of `window` whose facts are `facts`, its
    /// texts measured by `measure`.
    pub fn new(
        tree: &Tree,
        selection: &Selection,
        facts: &WindowFacts<'_>,
        window: WindowSize,
        measure: &dyn TextMeasure,
    ) -> Self {
        let walked = tree.walked();
        let mut items = Vec::with_capacity(selection.present());
        let mut placed: Vec<Option<usize>> = Vec::with_capacity(walked.nodes().len());
        let mut cost = 0;
        for (index, node) in walked.nodes().iter().enumerate() {
            let Some(selected) = selection.at(index).filter(|s| s.present) else {
                placed.push(None);
                continue;
            };
            let style = selected.style;
            let kind = match node.content {
                WalkedContent::Box => Kind::Box,
                WalkedContent::Text(text) => Kind::Text(measure.measure(&TextRun {
                    text: walked.text(text).resolve(facts),
                    family: &style.font_family,
                    size: style.font_size,
                    weight: style.font_weight,
                })),
                WalkedContent::Icon => Kind::Icon(style.font_size),
                WalkedContent::Image | WalkedContent::WindowAppIcon => Kind::Image,
                WalkedContent::ClientArea => Kind::ClientArea,
            };
            placed.push(Some(items.len()));
            cost += (node.depth as usize).min(LAYOUT_COST_DEPTH);
            let style = selection.style_index(index).expect("selected");
            items.push(Item {
                id: node.id,
                parent: node.parent.and_then(|p| placed[p as usize]),
                kind,
                style: u32::try_from(style).expect("a style per node at most"),
            });
        }
        Self {
            window,
            insets: tree.insets(selection.combination()),
            items,
            selection: selection.clone(),
            cost,
        }
    }

    fn style(&self, item: &Item) -> &LayoutStyle {
        self.selection.layout_style(item.style as usize)
    }

    /// How many nodes it lays out.
    pub fn nodes(&self) -> usize {
        self.items.len()
    }

    /// What laying it out costs: each node its depth (the root's is 1), up to
    /// [`LAYOUT_COST_DEPTH`].
    pub fn cost(&self) -> usize {
        self.cost
    }

    /// Where it is laid out: in the frame up to [`SYNC_LAYOUT_NODES`] nodes and a
    /// [`cost`](Self::cost) of [`SYNC_LAYOUT_COST`], else on the worker.
    pub fn place(&self) -> Place {
        Place::of(self.items.len(), self.cost)
    }

    /// The window's size.
    pub fn window(&self) -> WindowSize {
        self.window
    }
}

/// One node laid out.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Laid {
    /// The node.
    pub id: NodeId,
    /// Its box.
    pub frame: UiRect,
    /// A text node's measured size.
    pub text: Option<TextSize>,
}

/// A window's tree laid out: the present nodes' boxes.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    window: WindowSize,
    insets: Insets,
    outer: UiRect,
    client: UiRect,
    client_id: Option<NodeId>,
    nodes: Vec<Laid>,
    index: HashMap<NodeId, usize>,
}

impl Layout {
    /// The box of the node of `id`, if it is laid out.
    pub fn get(&self, id: NodeId) -> Option<&Laid> {
        self.index.get(&id).map(|&i| &self.nodes[i])
    }

    /// Every node laid out, in the tree's walk order.
    pub fn nodes(&self) -> &[Laid] {
        &self.nodes
    }

    /// The decorated box: the window and its insets.
    pub fn outer(&self) -> UiRect {
        self.outer
    }

    /// The window's box.
    pub fn client(&self) -> UiRect {
        self.client
    }

    /// The insets it was laid out with.
    pub fn insets(&self) -> Insets {
        self.insets
    }

    /// The window's size it was laid out for.
    pub fn window(&self) -> WindowSize {
        self.window
    }

    /// The boxes that changed from `before` (FLIP's first and last): the nodes laid out in
    /// both whose boxes differ, the nodes only `self` has, the nodes only `before` had (with
    /// their last boxes). The client area never moves this way. Whether to animate them is
    /// the app's (not when the window's size changed, m6-plan 4.3a).
    pub fn flip_from(&self, before: &Layout) -> Flip {
        let mut flip = Flip::default();
        for laid in &self.nodes {
            if Some(laid.id) == self.client_id {
                continue;
            }
            match before.get(laid.id) {
                Some(old) if old.frame != laid.frame => flip.moved.push(Moved {
                    id: laid.id,
                    from: old.frame,
                    to: laid.frame,
                }),
                Some(_) => {}
                None => flip.appeared.push(laid.id),
            }
        }
        flip.left = before
            .nodes
            .iter()
            .filter(|old| Some(old.id) != before.client_id && self.get(old.id).is_none())
            .copied()
            .collect();
        flip
    }
}

/// What changed between two layouts of a window ([`Layout::flip_from`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Flip {
    /// The nodes whose boxes moved.
    pub moved: Vec<Moved>,
    /// The nodes laid out now and not before.
    pub appeared: Vec<NodeId>,
    /// The nodes laid out before and not now, with their last boxes.
    pub left: Vec<Laid>,
}

/// A node whose box moved.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Moved {
    /// The node.
    pub id: NodeId,
    /// Its box before.
    pub from: UiRect,
    /// Its box now.
    pub to: UiRect,
}

impl Moved {
    /// How far the box's origin moved back to where it was, logical px: FLIP's invert.
    pub fn offset(&self) -> (f64, f64) {
        (
            self.from.left() - self.to.left(),
            self.from.top() - self.to.top(),
        )
    }
}

/// Lays `input` out (the table of [`crate::layout`]).
pub fn layout(input: &LayoutInput) -> Layout {
    let insets = input.insets;
    let (w, h) = (
        f64::from(input.window.width),
        f64::from(input.window.height),
    );
    let outer_w = w + f64::from(insets.left) + f64::from(insets.right);
    let outer_h = h + f64::from(insets.top) + f64::from(insets.bottom);
    let client = rect(f64::from(insets.left), f64::from(insets.top), w, h);

    let mut flex: FlexTree<Kind> = FlexTree::with_capacity(input.items.len());
    for (i, item) in input.items.iter().enumerate() {
        let mut style = flex_style(input.style(item));
        match item.kind {
            Kind::ClientArea => {
                let size = TaffySize {
                    width: Dimension::length(w as f32),
                    height: Dimension::length(h as f32),
                };
                style.size = size;
                style.min_size = size;
                style.max_size = size;
                style.margin = taffy::Rect::zero();
                style.flex_grow = 0.0;
                style.flex_shrink = 0.0;
            }
            _ if i == 0 => {
                let size = TaffySize {
                    width: Dimension::length(outer_w as f32),
                    height: Dimension::length(outer_h as f32),
                };
                style.size = size;
                style.min_size = size;
                style.max_size = size;
                style.margin = taffy::Rect::zero();
            }
            _ => {}
        }
        flex.add(style, item.kind.clone(), item.parent);
    }
    flex.compute(TaffySize {
        width: AvailableSpace::Definite(outer_w as f32),
        height: AvailableSpace::Definite(outer_h as f32),
    });
    let mut nodes = Vec::with_capacity(input.items.len());
    let mut origins: Vec<(f64, f64)> = Vec::with_capacity(input.items.len());
    for (i, item) in input.items.iter().enumerate() {
        let laid = flex.placed(i);
        let (px, py) = item.parent.map_or((0.0, 0.0), |p| origins[p]);
        let x = px + f64::from(laid.location.x);
        let y = py + f64::from(laid.location.y);
        origins.push((x, y));
        let frame = match item.kind {
            Kind::ClientArea => client,
            _ => rect(
                x,
                y,
                f64::from(laid.size.width),
                f64::from(laid.size.height),
            ),
        };
        let text = match item.kind {
            Kind::Text(size) => Some(size),
            _ => None,
        };
        nodes.push(Laid {
            id: item.id,
            frame,
            text,
        });
    }
    let index = nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
    Layout {
        window: input.window,
        insets,
        outer: rect(0.0, 0.0, outer_w, outer_h),
        client,
        client_id: input
            .items
            .iter()
            .find(|i| i.kind == Kind::ClientArea)
            .map(|i| i.id),
        nodes,
        index,
    }
}

impl Leaf for Kind {
    fn measure(
        &self,
        known: TaffySize<Option<f32>>,
        room: TaffySize<AvailableSpace>,
    ) -> TaffySize<f32> {
        measure(known, room, self)
    }

    fn reads_room(&self) -> TaffySize<bool> {
        TaffySize {
            width: matches!(self, Kind::Text(_)),
            height: false,
        }
    }
}

fn measure(
    known: TaffySize<Option<f32>>,
    available: TaffySize<AvailableSpace>,
    kind: &Kind,
) -> TaffySize<f32> {
    let natural = match kind {
        Kind::Text(size) => {
            let width = match available.width {
                AvailableSpace::Definite(room) => size.width.min(room.max(0.0)),
                AvailableSpace::MinContent => 0.0,
                AvailableSpace::MaxContent => size.width,
            };
            TaffySize {
                width,
                height: size.height,
            }
        }
        Kind::Icon(side) => TaffySize {
            width: *side,
            height: *side,
        },
        _ => TaffySize::ZERO,
    };
    TaffySize {
        width: known.width.unwrap_or(natural.width),
        height: known.height.unwrap_or(natural.height),
    }
}

fn flex_style(s: &LayoutStyle) -> Flex {
    let dimension = |l: Length| match l {
        Length::Auto => Dimension::auto(),
        Length::Px(v) => Dimension::length(v),
        Length::Fraction(v) => Dimension::percent(v),
    };
    let padding = |s: Sides| taffy::Rect {
        left: LengthPercentage::length(s.left),
        right: LengthPercentage::length(s.right),
        top: LengthPercentage::length(s.top),
        bottom: LengthPercentage::length(s.bottom),
    };
    let margin = |s: Sides| taffy::Rect {
        left: LengthPercentageAuto::length(s.left),
        right: LengthPercentageAuto::length(s.right),
        top: LengthPercentageAuto::length(s.top),
        bottom: LengthPercentageAuto::length(s.bottom),
    };
    Flex {
        display: Display::Flex,
        flex_direction: match s.direction {
            Direction::Row => FlexDirection::Row,
            Direction::Column => FlexDirection::Column,
        },
        align_items: Some(match s.align_items {
            Align::Start => AlignItems::START,
            Align::Center => AlignItems::CENTER,
            Align::End => AlignItems::END,
            Align::Stretch => AlignItems::STRETCH,
        }),
        justify_content: Some(match s.justify_content {
            Justify::Start => JustifyContent::START,
            Justify::Center => JustifyContent::CENTER,
            Justify::End => JustifyContent::END,
            Justify::SpaceBetween => JustifyContent::SPACE_BETWEEN,
            Justify::SpaceAround => JustifyContent::SPACE_AROUND,
            Justify::SpaceEvenly => JustifyContent::SPACE_EVENLY,
        }),
        gap: TaffySize {
            width: LengthPercentage::length(s.gap),
            height: LengthPercentage::length(s.gap),
        },
        padding: padding(s.padding),
        margin: margin(s.margin),
        size: TaffySize {
            width: dimension(s.width),
            height: dimension(s.height),
        },
        min_size: TaffySize {
            width: dimension(s.min_width),
            height: dimension(s.min_height),
        },
        max_size: TaffySize {
            width: dimension(s.max_width),
            height: dimension(s.max_height),
        },
        flex_grow: s.grow,
        flex_shrink: s.shrink,
        ..Flex::default()
    }
}
