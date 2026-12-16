// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: [`FlexTree`]'s cache changes no box of random trees (laid out with it and without),
//! and a node is computed a bounded number of times however deep it is.

use taffy::prelude::{
    AlignItems, AvailableSpace, Dimension, FlexDirection, JustifyContent, LengthPercentage,
    LengthPercentageAuto, Size, Style,
};

use super::{FlexTree, Leaf};

/// A leaf as koke-ui's: a box (no size of its own), a square, or a text that may shrink to
/// nothing under a min-content room.
#[derive(Copy, Clone, Debug)]
enum Probe {
    Box,
    Square(f32),
    Text(f32, f32),
}

impl Leaf for Probe {
    fn measure(&self, known: Size<Option<f32>>, room: Size<AvailableSpace>) -> Size<f32> {
        let natural = match *self {
            Probe::Box => Size::ZERO,
            Probe::Square(side) => Size {
                width: side,
                height: side,
            },
            Probe::Text(width, height) => Size {
                width: match room.width {
                    AvailableSpace::Definite(r) => width.min(r.max(0.0)),
                    AvailableSpace::MinContent => 0.0,
                    AvailableSpace::MaxContent => width,
                },
                height,
            },
        };
        Size {
            width: known.width.unwrap_or(natural.width),
            height: known.height.unwrap_or(natural.height),
        }
    }

    fn reads_room(&self) -> Size<bool> {
        Size {
            width: matches!(self, Probe::Text(..)),
            height: false,
        }
    }
}

/// A small, fixed pseudo-random sequence (xorshift).
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    fn px(&mut self, most: u64) -> f32 {
        self.roll(most + 1) as f32
    }

    fn dimension(&mut self) -> Dimension {
        match self.roll(8) {
            0 | 1 => Dimension::length(self.px(80)),
            2 => Dimension::percent(self.roll(101) as f32 / 100.0),
            _ => Dimension::auto(),
        }
    }

    fn bound(&mut self) -> Dimension {
        match self.roll(10) {
            0 => Dimension::length(self.px(60)),
            1 => Dimension::percent(self.roll(101) as f32 / 100.0),
            _ => Dimension::auto(),
        }
    }

    fn style(&mut self) -> Style {
        let side = |d: &mut Dice| LengthPercentage::length(d.px(3));
        let margin = |d: &mut Dice| LengthPercentageAuto::length(d.px(3));
        Style {
            flex_direction: if self.roll(2) == 0 {
                FlexDirection::Row
            } else {
                FlexDirection::Column
            },
            align_items: Some(
                [
                    AlignItems::START,
                    AlignItems::CENTER,
                    AlignItems::END,
                    AlignItems::STRETCH,
                    AlignItems::STRETCH,
                ][self.roll(5) as usize],
            ),
            justify_content: Some(
                [
                    JustifyContent::START,
                    JustifyContent::CENTER,
                    JustifyContent::END,
                    JustifyContent::SPACE_BETWEEN,
                    JustifyContent::SPACE_AROUND,
                    JustifyContent::SPACE_EVENLY,
                ][self.roll(6) as usize],
            ),
            gap: Size {
                width: LengthPercentage::length(self.px(3)),
                height: LengthPercentage::length(self.px(3)),
            },
            padding: taffy::Rect {
                left: side(self),
                right: side(self),
                top: side(self),
                bottom: side(self),
            },
            margin: taffy::Rect {
                left: margin(self),
                right: margin(self),
                top: margin(self),
                bottom: margin(self),
            },
            size: Size {
                width: self.dimension(),
                height: self.dimension(),
            },
            min_size: Size {
                width: self.bound(),
                height: self.bound(),
            },
            max_size: Size {
                width: self.bound(),
                height: self.bound(),
            },
            flex_grow: [0.0, 0.0, 1.0, 2.0][self.roll(4) as usize],
            flex_shrink: [1.0, 1.0, 0.0][self.roll(3) as usize],
            ..Style::default()
        }
    }

    fn leaf(&mut self) -> Probe {
        match self.roll(3) {
            0 => Probe::Box,
            1 => Probe::Square(self.px(20)),
            _ => Probe::Text(self.px(120), 10.0 + self.px(10)),
        }
    }
}

/// A random tree of up to `most` nodes: (parent, style, leaf), parents first, the root sized.
fn random_tree(dice: &mut Dice, most: usize) -> Vec<(Option<usize>, Style, Probe)> {
    let mut root = dice.style();
    let size = Size {
        width: Dimension::length(400.0),
        height: Dimension::length(300.0),
    };
    root.size = size;
    root.min_size = size;
    root.max_size = size;
    let mut nodes = vec![(None, root, Probe::Box)];
    let mut depth = vec![1];
    let count = 2 + dice.roll(most as u64 - 1) as usize;
    while nodes.len() < count {
        // Deeper trees more often than not: the last node, or any.
        let parent = if dice.roll(3) > 0 {
            nodes.len() - 1
        } else {
            dice.roll(nodes.len() as u64) as usize
        };
        if depth[parent] >= 9 {
            continue;
        }
        depth.push(depth[parent] + 1);
        nodes.push((Some(parent), dice.style(), dice.leaf()));
    }
    nodes
}

const ROOM: Size<AvailableSpace> = Size {
    width: AvailableSpace::Definite(400.0),
    height: AvailableSpace::Definite(300.0),
};

type Nodes = [(Option<usize>, Style, Probe)];

/// `nodes` laid out (from the cache, or `uncached`), and how many times a node was computed.
fn laid(nodes: &Nodes, uncached: bool) -> (Vec<taffy::Layout>, usize) {
    let mut tree = if uncached {
        FlexTree::uncached(nodes.len())
    } else {
        FlexTree::with_capacity(nodes.len())
    };
    for (parent, style, leaf) in nodes {
        tree.add(style.clone(), *leaf, *parent);
    }
    tree.compute(ROOM);
    let placed = (0..nodes.len()).map(|i| *tree.placed(i)).collect();
    (placed, tree.computed())
}

/// The first node whose box differs between laying `nodes` out with the cache and without.
fn changed_by_the_cache(nodes: &Nodes) -> Option<String> {
    let (cached, _) = laid(nodes, false);
    let (uncached, _) = laid(nodes, true);
    cached
        .iter()
        .zip(&uncached)
        .position(|(a, b)| a.location != b.location || a.size != b.size)
        .map(|i| {
            format!(
                "node {i} of {}: {:?} {:?} cached, {:?} {:?} not",
                nodes.len(),
                cached[i].location,
                cached[i].size,
                uncached[i].location,
                uncached[i].size
            )
        })
}

#[test]
fn the_cache_changes_no_box_of_random_trees() {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    for round in 0..600 {
        let nodes = random_tree(&mut dice, 24);
        if let Some(changed) = changed_by_the_cache(&nodes) {
            panic!("round {round}: {changed}");
        }
    }
}

/// A chain of `per` boxes (padding and margin 1) under a sized root: columns, or rows and
/// columns alternating, growing when `grow`, a text at its foot when `text`.
fn chain(
    per: usize,
    alternate: bool,
    grow: bool,
    text: bool,
) -> Vec<(Option<usize>, Style, Probe)> {
    let one = LengthPercentage::length(1.0);
    let one_auto = LengthPercentageAuto::length(1.0);
    let boxed = |direction| Style {
        flex_direction: direction,
        padding: taffy::Rect {
            left: one,
            right: one,
            top: one,
            bottom: one,
        },
        margin: taffy::Rect {
            left: one_auto,
            right: one_auto,
            top: one_auto,
            bottom: one_auto,
        },
        flex_grow: if grow { 1.0 } else { 0.0 },
        ..Style::default()
    };
    let mut root = boxed(FlexDirection::Column);
    let size = Size {
        width: Dimension::length(1936.0),
        height: Dimension::length(1096.0),
    };
    root.size = size;
    root.min_size = size;
    root.max_size = size;
    let mut nodes = vec![(None, root, Probe::Box)];
    for depth in 0..per {
        let direction = if alternate && depth % 2 == 1 {
            FlexDirection::Row
        } else {
            FlexDirection::Column
        };
        nodes.push((Some(depth), boxed(direction), Probe::Box));
    }
    if text {
        nodes.push((Some(per), Style::default(), Probe::Text(80.0, 16.0)));
    }
    nodes
}

#[test]
fn a_node_is_computed_a_bounded_number_of_times_however_deep_it_is() {
    for (alternate, grow, text, most) in [
        (false, false, false, 4),
        (false, true, false, 6),
        (true, true, false, 10),
        (true, true, true, 24),
    ] {
        let shallow = laid(&chain(8, alternate, grow, text), false).1;
        let deep = laid(&chain(63, alternate, grow, text), false).1;
        let nodes = 64 + usize::from(text);
        assert!(
            deep <= most * nodes,
            "alternate {alternate} grow {grow} text {text}: {deep} computes for {nodes} nodes"
        );
        assert!(deep < 10 * shallow, "{shallow} at 8, {deep} at 63: linear");
    }
}

#[test]
fn the_cache_changes_no_box_of_deep_chains() {
    for (alternate, grow, text) in [
        (false, true, true),
        (true, true, true),
        (true, false, false),
    ] {
        assert_eq!(
            changed_by_the_cache(&chain(10, alternate, grow, text)),
            None,
            "alternate {alternate} grow {grow} text {text}"
        );
    }
}

/// A request of a size of `known` in `room` along `axis`, the parent's size unknown.
fn asked(
    known: Size<Option<f32>>,
    room: Size<AvailableSpace>,
    axis: taffy::RequestedAxis,
) -> taffy::LayoutInput {
    taffy::LayoutInput {
        run_mode: taffy::RunMode::ComputeSize,
        sizing_mode: taffy::SizingMode::InherentSize,
        axis,
        known_dimensions: known,
        parent_size: Size::NONE,
        available_space: room,
        vertical_margins_are_collapsible: taffy::Line::FALSE,
    }
}

/// How many nodes' layouts `requests` of node `node` of `nodes` computed, after the tree's
/// reads are found (as [`FlexTree::compute`] finds them).
fn computed_by(nodes: &Nodes, node: usize, requests: &[taffy::LayoutInput]) -> usize {
    use taffy::LayoutPartialTree;
    let mut tree = FlexTree::with_capacity(nodes.len());
    for (parent, style, leaf) in nodes {
        tree.add(style.clone(), *leaf, *parent);
    }
    tree.find_reads();
    for request in requests {
        tree.compute_child_layout(taffy::NodeId::from(node), *request);
    }
    tree.computed()
}

const NONE: Size<Option<f32>> = Size::NONE;

fn room(width: AvailableSpace, height: AvailableSpace) -> Size<AvailableSpace> {
    Size { width, height }
}

/// A leaf's size reads only its known sizes and, where its measure reads it, its room (a text:
/// its room across): requests that differ in what it does not read, the axis among them, share
/// one computation.
#[test]
fn a_leaf_is_computed_once_for_requests_that_differ_only_in_what_it_does_not_read() {
    use AvailableSpace::{Definite, MaxContent, MinContent};
    use taffy::RequestedAxis::{Both, Horizontal, Vertical};
    let alone = |leaf| vec![(None, Style::default(), leaf)];
    let boxed = computed_by(
        &alone(Probe::Box),
        0,
        &[
            asked(NONE, room(Definite(40.0), MaxContent), Horizontal),
            asked(NONE, room(MinContent, Definite(9.0)), Vertical),
            asked(NONE, room(MaxContent, MinContent), Both),
        ],
    );
    assert_eq!(boxed, 1, "a box reads no room");
    let text = alone(Probe::Text(80.0, 16.0));
    let across = |width| {
        [MaxContent, MinContent, Definite(12.0)]
            .map(|height| asked(NONE, room(width, height), Vertical))
    };
    assert_eq!(
        computed_by(&text, 0, &across(Definite(50.0))),
        1,
        "nor a text's down"
    );
    let both: Vec<_> = across(Definite(50.0))
        .into_iter()
        .chain(across(Definite(30.0)))
        .chain(across(MinContent))
        .collect();
    assert_eq!(computed_by(&text, 0, &both), 3, "a text's room across");
    let known = Size {
        width: Some(20.0),
        height: None,
    };
    let sized: Vec<_> = [Definite(50.0), MinContent, MaxContent]
        .map(|width| asked(known, room(width, MaxContent), Horizontal))
        .into();
    assert_eq!(computed_by(&text, 0, &sized), 1, "nor a known width's room");
}

/// A box (no wrap, no bounded child) under a min-content or a max-content room in an axis lays
/// out alike unless a leaf under it reads its room in that axis (a text reads its room across
/// only); with its width known, it reads no room across; with no width of its own (none known,
/// none of its style), it reads no axis.
#[test]
fn a_box_is_computed_once_for_requests_that_differ_only_in_what_it_does_not_read() {
    use AvailableSpace::{Definite, MaxContent, MinContent};
    use taffy::RequestedAxis::{Horizontal, Vertical};
    let column = Style {
        flex_direction: FlexDirection::Column,
        ..Style::default()
    };
    let nodes = vec![
        (None, column.clone(), Probe::Box),
        (Some(0), Style::default(), Probe::Text(80.0, 16.0)),
        (Some(0), Style::default(), Probe::Square(10.0)),
    ];
    // The computations of the box and of its children.
    let boxes = |requests: &[taffy::LayoutInput]| computed_by(&nodes, 0, requests);
    let down = boxes(&[
        asked(NONE, room(MaxContent, MinContent), Vertical),
        asked(NONE, room(MaxContent, MaxContent), Vertical),
    ]);
    let across = boxes(&[
        asked(NONE, room(MinContent, MaxContent), Vertical),
        asked(NONE, room(MaxContent, MaxContent), Vertical),
    ]);
    assert!(
        down < across,
        "min- and max-content down share ({down}), across do not ({across})"
    );
    let one = boxes(&[asked(NONE, room(MaxContent, MaxContent), Vertical)]);
    assert_eq!(down, one, "the room down is not read");
    let known = Size {
        width: Some(60.0),
        height: None,
    };
    assert_eq!(
        boxes(&[
            asked(known, room(Definite(100.0), MaxContent), Vertical),
            asked(known, room(Definite(70.0), MaxContent), Vertical),
            asked(known, room(MinContent, MaxContent), Vertical),
        ]),
        boxes(&[asked(known, room(Definite(100.0), MaxContent), Vertical)]),
        "a known width reads no room across"
    );
    assert_eq!(
        boxes(&[
            asked(NONE, room(Definite(100.0), MaxContent), Horizontal),
            asked(NONE, room(Definite(100.0), MaxContent), Vertical),
        ]),
        boxes(&[asked(NONE, room(Definite(100.0), MaxContent), Vertical)]),
        "no width of its own: the axis asked for is not read"
    );
}

/// Random requests of random nodes answer from the cache (warmed by a layout and by the
/// requests before) the size a layout without the cache computes for them.
#[test]
fn the_cache_answers_random_requests_as_a_layout_without_it() {
    use AvailableSpace::{Definite, MaxContent, MinContent};
    use taffy::LayoutPartialTree;
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    for round in 0..300 {
        let nodes = random_tree(&mut dice, 24);
        let mut cached = FlexTree::with_capacity(nodes.len());
        let mut uncached = FlexTree::uncached(nodes.len());
        for (parent, style, leaf) in &nodes {
            cached.add(style.clone(), *leaf, *parent);
            uncached.add(style.clone(), *leaf, *parent);
        }
        cached.compute(ROOM);
        uncached.find_reads();
        for _ in 0..40 {
            let node = dice.roll(nodes.len() as u64) as usize;
            let length = |d: &mut Dice| (d.roll(3) == 0).then(|| d.px(120));
            let known = Size {
                width: length(&mut dice),
                height: length(&mut dice),
            };
            let space = |d: &mut Dice| match d.roll(4) {
                0 => MinContent,
                1 => MaxContent,
                _ => Definite(d.px(160)),
            };
            let request = taffy::LayoutInput {
                sizing_mode: if dice.roll(2) == 0 {
                    taffy::SizingMode::InherentSize
                } else {
                    taffy::SizingMode::ContentSize
                },
                parent_size: Size {
                    width: length(&mut dice),
                    height: length(&mut dice),
                },
                ..asked(
                    known,
                    room(space(&mut dice), space(&mut dice)),
                    [
                        taffy::RequestedAxis::Horizontal,
                        taffy::RequestedAxis::Vertical,
                        taffy::RequestedAxis::Both,
                    ][dice.roll(3) as usize],
                )
            };
            let id = taffy::NodeId::from(node);
            let from_cache = cached.compute_child_layout(id, request).size;
            let computed = uncached.compute_child_layout(id, request).size;
            assert_eq!(
                from_cache,
                computed,
                "round {round}: node {node} of {}: {request:?}",
                nodes.len()
            );
        }
    }
}
