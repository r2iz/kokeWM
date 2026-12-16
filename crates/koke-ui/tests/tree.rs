// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the table of `koke_ui::tree` (m6-plan 4.3's caps, 4.3a's rules).

mod common;

use common::{around_client, decoration, wf_decoration, wf_tree};
use koke_ui::limits::{MAX_DEPTH, MAX_NODES};
use koke_ui::{
    Atom, Backdrop, Case, Color, Combination, Content, Decoration, Fill, FontFamily, Gradient,
    Insets, InsetsCase, Instance, Length, Mask, MatchField, MatchKind, Matcher, Node, NodeId, Op,
    Shadow, StateAtom, StateSpace, Stop, Style, StyleState, Text, Tree, TreeError,
};

fn refused(d: Decoration) -> TreeError {
    Tree::new(d).expect_err("refused")
}

#[test]
fn the_wf_tree_is_valid_and_walks_parents_first() {
    let tree = wf_tree();
    assert_eq!(tree.len(), 8);
    let order: Vec<(u32, Option<usize>, usize)> = tree
        .walk()
        .map(|v| (v.node.id.0, v.parent, v.depth))
        .collect();
    assert_eq!(
        order,
        [
            (1, None, 1),
            (2, Some(0), 2),
            (3, Some(1), 3),
            (4, Some(1), 3),
            (5, Some(1), 3),
            (6, Some(1), 3),
            (7, Some(1), 3),
            (8, Some(0), 2),
        ]
    );
    assert_eq!(tree.node(NodeId(7)).map(|n| n.id), Some(NodeId(7)));
}

#[test]
fn ids_are_not_zero_and_unique() {
    let mut d = decoration(around_client(1, vec![Node::boxed(0, vec![])]));
    assert_eq!(refused(d.clone()), TreeError::ZeroId);
    d.root = around_client(1, vec![Node::boxed(2, vec![]), Node::boxed(2, vec![])]);
    assert_eq!(refused(d), TreeError::DuplicateId(NodeId(2)));
}

#[test]
fn only_boxes_have_children() {
    for content in [Content::Text(Text::WindowTitle), Content::WindowAppIcon] {
        let leaf = Node {
            children: vec![Node::boxed(3, vec![])],
            ..Node::new(2, content)
        };
        assert_eq!(
            refused(decoration(around_client(1, vec![leaf]))),
            TreeError::ChildrenOfLeaf(NodeId(2))
        );
    }
}

#[test]
fn a_decoration_has_exactly_one_client_area() {
    assert_eq!(
        refused(decoration(Node::boxed(1, vec![]))),
        TreeError::ClientAreas(0)
    );
    let two = around_client(1, vec![Node::new(2, Content::ClientArea)]);
    assert_eq!(refused(decoration(two)), TreeError::ClientAreas(2));
}

/// A tree laid out alone (a cursor's look; cp-m6-4-review I2-1) has no client area, and is
/// as deep as [`MAX_DEPTH`] itself, with the other rules of a decoration's.
#[test]
fn a_tree_laid_out_alone_has_no_client_area() {
    assert!(Tree::standalone(decoration(Node::boxed(1, vec![]))).is_ok());
    assert_eq!(
        Tree::standalone(decoration(around_client(1, vec![]))).expect_err("refused"),
        TreeError::ClientAreas(1)
    );
    let mut deep = Node::boxed(MAX_DEPTH as u32, vec![]);
    for id in (1..MAX_DEPTH as u32).rev() {
        deep = Node::boxed(id, vec![deep]);
    }
    assert!(Tree::standalone(decoration(deep.clone())).is_ok());
    let deeper = Node::boxed(MAX_DEPTH as u32 + 1, vec![deep]);
    assert_eq!(
        Tree::standalone(decoration(deeper)).expect_err("refused"),
        TreeError::TooDeep
    );
    let twice = Node::boxed(1, vec![Node::boxed(2, vec![]), Node::boxed(2, vec![])]);
    assert_eq!(
        Tree::standalone(decoration(twice)).expect_err("refused"),
        TreeError::DuplicateId(NodeId(2))
    );
}

#[test]
fn the_client_area_and_its_ancestors_have_no_present() {
    let mut d = wf_decoration();
    d.root.present = Some(Mask::of([0, 1, 2, 3]));
    assert_eq!(refused(d), TreeError::PresentOverClientArea(NodeId(1)));
    let mut d = wf_decoration();
    d.root.children[1].present = Some(Mask::of([0, 1, 2, 3]));
    assert_eq!(refused(d), TreeError::PresentOverClientArea(NodeId(8)));
    // A sibling of the client area may.
    let mut d = wf_decoration();
    d.root.children[0].present = Some(Mask::of([1]));
    assert!(Tree::new(d).is_ok());
}

#[test]
fn the_node_and_depth_caps() {
    let wide = around_client(
        1,
        (2..MAX_NODES as u32)
            .map(|id| Node::boxed(id, vec![]))
            .collect(),
    );
    assert_eq!(Tree::new(decoration(wide)).map(|t| t.len()), Ok(MAX_NODES));
    let wider = around_client(
        1,
        (2..=MAX_NODES as u32)
            .map(|id| Node::boxed(id, vec![]))
            .collect(),
    );
    assert_eq!(
        refused(decoration(wider)),
        TreeError::TooManyNodes(MAX_NODES + 1)
    );

    let chain = |depth: u32| {
        let mut node = Node::new(depth, Content::ClientArea);
        for id in (1..depth).rev() {
            node = Node::boxed(id, vec![node]);
        }
        node
    };
    assert!(Tree::new(decoration(chain(MAX_DEPTH as u32))).is_ok());
    assert_eq!(
        refused(decoration(chain(MAX_DEPTH as u32 + 1))),
        TreeError::TooDeep
    );
}

#[test]
fn text_caps() {
    let literal =
        |id: u32, bytes: usize| Node::new(id, Content::Text(Text::Literal("a".repeat(bytes))));
    assert!(Tree::new(decoration(around_client(1, vec![literal(2, 4096)]))).is_ok());
    assert_eq!(
        refused(decoration(around_client(1, vec![literal(2, 4097)]))),
        TreeError::LiteralTooLong(4097)
    );
    let many = (2..=18).map(|id| literal(id, 4096)).collect();
    assert_eq!(
        refused(decoration(around_client(1, many))),
        TreeError::TreeTextTooLong(17 * 4096)
    );
    let named = Node::boxed(2, vec![]).with_style(Style {
        font_family: Some(FontFamily::Name("x".repeat(65))),
        ..Style::default()
    });
    assert_eq!(
        refused(decoration(around_client(1, vec![named]))),
        TreeError::FontNameTooLong(65)
    );
}

#[test]
fn numbers_that_are_not_finite_are_refused_in_every_layer() {
    let nan = Style {
        width: Some(Length::Px(f32::NAN)),
        ..Style::default()
    };
    let mut d = wf_decoration();
    d.root.children[0].hover = nan.clone();
    assert_eq!(refused(d), TreeError::NotFinite("width"));
    let mut d = wf_decoration();
    d.root.cases[0].style.opacity = Some(f32::INFINITY);
    assert_eq!(refused(d), TreeError::NotFinite("opacity"));
}

#[test]
fn the_space_caps() {
    let state = |a| Atom::State(a);
    let mut d = wf_decoration();
    d.space.atoms = StateAtom::ALL[..9].iter().map(|&a| state(a)).collect();
    assert_eq!(refused(d), TreeError::TooManyAtoms(9));
    let mut d = wf_decoration();
    d.space.atoms.push(state(StateAtom::Focused));
    assert_eq!(refused(d), TreeError::DuplicateAtom);
    let mut d = wf_decoration();
    d.space.atoms.push(Atom::Matcher(Matcher {
        field: MatchField::Title,
        kind: MatchKind::Glob,
        pattern: "*".repeat(257),
    }));
    assert_eq!(refused(d), TreeError::PatternTooLong(257));
}

#[test]
fn masks_stay_in_the_space() {
    // Two atoms: combinations 0..4.
    let mut d = wf_decoration();
    d.root.children[0].present = Some(Mask::of([4]));
    assert_eq!(refused(d), TreeError::MaskPastSpace(2));
    let mut d = wf_decoration();
    d.root.cases[0].when = Mask::of([0, 7]);
    assert_eq!(refused(d), TreeError::MaskPastSpace(2));
    let mut d = wf_decoration();
    d.root.cases = vec![
        Case {
            when: Mask::of([0]),
            style: Style::default(),
        };
        17
    ];
    assert_eq!(refused(d), TreeError::TooManyCases(17));
}

#[test]
fn insets_cases_hang_on_window_states_alone() {
    // MAXIMIZED is bit 1: combinations 2 and 3 split by it alone.
    let maximized = InsetsCase {
        when: Mask::of([2, 3]),
        insets: Insets::all(0),
    };
    let mut d = wf_decoration();
    d.insets_cases = vec![maximized.clone()];
    let tree = Tree::new(d).expect("window state only");
    assert_eq!(tree.insets(Combination(3)), Insets::all(0));
    assert_eq!(tree.insets(Combination(1)).top, 28);
    // FOCUSED (bit 0) splits this one.
    let mut d = wf_decoration();
    d.insets_cases = vec![InsetsCase {
        when: Mask::of([1, 3]),
        insets: Insets::all(0),
    }];
    assert_eq!(refused(d), TreeError::InsetsOnOtherAtoms);
    let mut d = wf_decoration();
    d.insets_cases = vec![maximized; 17];
    assert_eq!(refused(d), TreeError::TooManyInsetsCases(17));
}

#[test]
fn insets_are_clamped() {
    let mut d = wf_decoration();
    d.insets = Insets::all(1000);
    assert_eq!(
        Tree::new(d).unwrap().insets(Combination(0)),
        Insets::all(256)
    );
}

#[test]
fn a_space_without_atoms_has_one_combination() {
    assert_eq!(StateSpace::default().combinations(), 1);
    assert_eq!(wf_tree().space().combinations(), 4);
}

// m6-plan 4.3's Aero row: 2 to 8 stops, ascending after their clamp; at most 4 shadows; at
// most 4 nodes of a (window's) tree with a backdrop. Refused, as K1's `KP/ui/check.rs`.

/// The WF decoration with `style` as one of its layers, one decoration a layer: the bar's
/// base, hover and pressed, and the root's case.
fn in_every_layer(style: &Style) -> Vec<Decoration> {
    let mut layers = Vec::new();
    for layer in 0..4 {
        let mut d = wf_decoration();
        *match layer {
            0 => &mut d.root.children[0].style,
            1 => &mut d.root.children[0].hover,
            2 => &mut d.root.children[0].pressed,
            _ => &mut d.root.cases[0].style,
        } = style.clone();
        layers.push(d);
    }
    layers
}

fn gradient(offsets: &[f32]) -> Style {
    Style {
        fill: Some(Fill::Gradient(Gradient {
            shape: None,
            stops: offsets
                .iter()
                .map(|&offset| Stop {
                    offset,
                    color: Color::WHITE,
                })
                .collect(),
        })),
        ..Style::default()
    }
}

fn shadows(n: usize) -> Style {
    let shadow = Shadow {
        color: Color(0x0000_0080),
        radius: 4.0,
        offset_x: 0.0,
        offset_y: 1.0,
        spread: 0.0,
        blend: None,
    };
    Style {
        shadows: Some(vec![shadow; n]),
        ..Style::default()
    }
}

#[track_caller]
fn accepted_in_every_layer(style: Style) {
    for (layer, d) in in_every_layer(&style).into_iter().enumerate() {
        assert!(Tree::new(d).is_ok(), "layer {layer}");
    }
}

#[track_caller]
fn refused_in_every_layer(style: Style, error: TreeError) {
    for (layer, d) in in_every_layer(&style).into_iter().enumerate() {
        assert_eq!(refused(d), error, "layer {layer}");
    }
}

#[test]
fn a_gradient_has_2_to_8_stops() {
    refused_in_every_layer(gradient(&[0.0]), TreeError::StopCount(1));
    refused_in_every_layer(gradient(&[0.0; 9]), TreeError::StopCount(9));
    refused_in_every_layer(gradient(&[]), TreeError::StopCount(0));
    accepted_in_every_layer(gradient(&[0.0, 1.0]));
    accepted_in_every_layer(gradient(&[0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 1.0]));
}

#[test]
fn stops_ascend_after_their_clamp() {
    accepted_in_every_layer(gradient(&[0.5, 0.5]));
    refused_in_every_layer(gradient(&[0.6, 0.4]), TreeError::StopsOutOfOrder);
    // Both clamp to 1: equal, so ascending.
    accepted_in_every_layer(gradient(&[1.2, 1.5]));
    accepted_in_every_layer(gradient(&[1.5, 1.2]));
    refused_in_every_layer(gradient(&[0.2, 1.5, 0.9]), TreeError::StopsOutOfOrder);
    refused_in_every_layer(gradient(&[0.5, -1.0]), TreeError::StopsOutOfOrder);
}

#[test]
fn a_style_has_at_most_4_shadows() {
    accepted_in_every_layer(shadows(4));
    refused_in_every_layer(shadows(5), TreeError::TooManyShadows(5));
}

fn backdrop() -> Option<Backdrop> {
    Some(Backdrop {
        blur_radius: 8.0,
        saturation: None,
        tint: Color(0xFFFF_FF20),
        under_client: None,
    })
}

/// The WF decoration with backdrops on 4 nodes, each counted once (the bar has two).
fn four_backdrop_nodes() -> Decoration {
    let mut d = wf_decoration();
    d.root.cases[0].style.backdrop = backdrop();
    let bar = &mut d.root.children[0];
    bar.style.backdrop = backdrop();
    bar.hover.backdrop = backdrop();
    bar.children[0].pressed.backdrop = backdrop();
    bar.children[1].hover.backdrop = backdrop();
    d
}

#[test]
fn a_tree_has_at_most_4_nodes_with_a_backdrop() {
    assert!(Tree::new(four_backdrop_nodes()).is_ok());
    let mut d = four_backdrop_nodes();
    d.root.children[0].children[4].style.backdrop = backdrop();
    assert_eq!(refused(d), TreeError::BackdropNodes(5));
    let mut d = four_backdrop_nodes();
    d.root.children[0].children[2].cases = vec![Case {
        when: Mask::of([0]),
        style: Style {
            backdrop: backdrop(),
            ..Style::default()
        },
    }];
    assert_eq!(refused(d), TreeError::BackdropNodes(5));
}

#[test]
fn a_windows_diff_may_not_bring_a_fifth_backdrop_node() {
    let slot = std::sync::Arc::new(Tree::new(four_backdrop_nodes()).unwrap());
    let fifth = Op::SetStyle {
        id: NodeId(7),
        state: StyleState::Base,
        style: Style {
            backdrop: backdrop(),
            ..Style::default()
        },
    };
    assert_eq!(
        Instance::with_diff(slot, vec![fifth]),
        Err(TreeError::BackdropNodes(5))
    );
}

/// L1-1: a tree names its image keys once, as it is checked: its images', and its fills' in
/// every style, pointer state and case; and it tells whether it has a node without a walk.
#[test]
fn a_tree_names_its_image_keys_and_tells_its_nodes() {
    let image = |key: &str| {
        Some(Fill::Image(koke_ui::ImageFill {
            image_key: key.as_bytes().to_vec(),
            anchor: None,
            fit: None,
            opacity: None,
        }))
    };
    let filled = |key: &str| Style {
        fill: image(key),
        ..Style::default()
    };
    let mut cased = Node::new(5, Content::Box);
    cased.cases = vec![Case {
        when: Mask::of([1]),
        style: filled("case"),
    }];
    let mut d = decoration(around_client(
        1,
        vec![
            Node::new(2, Content::Image(b"content".to_vec())),
            Node::new(3, Content::Box).with_style(filled("style")),
            Node {
                hover: filled("hover"),
                pressed: filled("pressed"),
                ..Node::new(4, Content::Box)
            },
            cased,
        ],
    ));
    d.space = StateSpace {
        atoms: vec![Atom::State(StateAtom::Focused)],
    };
    let tree = Tree::new(d).expect("valid");
    let keys: Vec<&[u8]> = tree.image_keys().iter().map(Vec::as_slice).collect();
    assert_eq!(
        keys,
        [
            b"case".as_slice(),
            b"content",
            b"hover",
            b"pressed",
            b"style"
        ]
    );
    assert!(tree.contains(NodeId(5)));
    assert!(!tree.contains(NodeId(99)));
    assert!(wf_tree().image_keys().is_empty());
}
