// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: the table of `koke_ui::patch` (m6-plan 4.3's diff, 4.3a's applying) and a window's
//! tree over its slot's.

mod common;

use std::sync::Arc;

use common::{BAR, CLIENT, CLOSE, MINIMIZE, OUTER, TITLE, wf_tree};
use koke_ui::limits::MAX_OPS;
use koke_ui::{
    Color, Content, Fill, Icon, Insets, Instance, Motion, MotionValue, Node, NodeId, Op, Role,
    Segment, Style, StyleState, Target, Text, Track, TreeError, Trigger, Vec2,
};

fn children(tree: &koke_ui::Tree, id: NodeId) -> Vec<u32> {
    tree.node(id)
        .expect("there")
        .children
        .iter()
        .map(|c| c.id.0)
        .collect()
}

#[test]
fn replace_takes_the_subtree_of_the_id() {
    let tree = wf_tree();
    let bar = Node::boxed(
        2,
        vec![Node::new(20, Content::Text(Text::Literal("x".into())))],
    );
    let after = tree.patched(&[Op::Replace(bar)], Target::Slot).unwrap();
    assert_eq!(children(&after, BAR), [20]);
    assert!(after.node(CLOSE).is_none());
    assert_eq!(after.len(), 4);
}

#[test]
fn the_root_may_be_replaced_but_not_removed() {
    let tree = wf_tree();
    let root = Node::boxed(1, vec![Node::new(8, Content::ClientArea)]);
    assert_eq!(
        tree.patched(&[Op::Replace(root)], Target::Slot)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        tree.patched(&[Op::Remove(OUTER)], Target::Slot),
        Err(TreeError::RootRemoved)
    );
}

#[test]
fn insert_goes_at_its_index_or_last_and_only_into_boxes() {
    let tree = wf_tree();
    let node = |id| Node::new(id, Content::Icon(Icon::Close));
    let first = Op::Insert {
        parent: BAR,
        index: 0,
        node: node(30),
    };
    let last = Op::Insert {
        parent: BAR,
        index: 99,
        node: node(31),
    };
    let after = tree.patched(&[first, last], Target::Slot).unwrap();
    assert_eq!(children(&after, BAR), [30, 3, 4, 5, 6, 7, 31]);
    let into_leaf = Op::Insert {
        parent: TITLE,
        index: 0,
        node: node(32),
    };
    assert_eq!(
        tree.patched(&[into_leaf], Target::Slot),
        Err(TreeError::ChildrenOfLeaf(TITLE))
    );
}

#[test]
fn remove_takes_the_subtree() {
    let after = wf_tree().patched(&[Op::Remove(BAR)], Target::Slot).unwrap();
    assert_eq!(after.len(), 2);
}

#[test]
fn set_style_replaces_the_state_whole() {
    let red = Style {
        fill: Some(Fill::Solid(Color(0xFF00_00FF))),
        ..Style::default()
    };
    let after = wf_tree()
        .patched(
            &[Op::SetStyle {
                id: CLOSE,
                state: StyleState::Hover,
                style: red.clone(),
            }],
            Target::Slot,
        )
        .unwrap();
    let close = after.node(CLOSE).unwrap();
    assert_eq!(close.hover, red);
    // The base is untouched; a whole base replaces every field of it.
    assert_eq!(
        close.style.width,
        wf_tree().node(CLOSE).unwrap().style.width
    );
    let after = after
        .patched(
            &[Op::SetStyle {
                id: CLOSE,
                state: StyleState::Base,
                style: Style::default(),
            }],
            Target::Slot,
        )
        .unwrap();
    assert_eq!(after.node(CLOSE).unwrap().style, Style::default());
}

#[test]
fn set_text_is_for_text_nodes() {
    let tree = wf_tree();
    let set = |id| Op::SetText {
        id,
        text: Text::Literal("hello".into()),
    };
    let after = tree.patched(&[set(TITLE)], Target::Slot).unwrap();
    assert_eq!(
        after.node(TITLE).unwrap().content,
        Content::Text(Text::Literal("hello".into()))
    );
    assert_eq!(
        tree.patched(&[set(CLOSE)], Target::Slot),
        Err(TreeError::TextOfAnotherNode(CLOSE))
    );
}

#[test]
fn set_insets_is_a_slots() {
    let op = Op::SetInsets {
        insets: Insets::all(5),
        cases: Vec::new(),
    };
    let tree = wf_tree();
    let after = tree
        .patched(std::slice::from_ref(&op), Target::Slot)
        .unwrap();
    assert_eq!(after.decoration().insets, Insets::all(5));
    assert_eq!(
        tree.patched(&[op], Target::Window),
        Err(TreeError::InsetsOfWindow)
    );
}

#[test]
fn set_motion_replaces_the_tracks() {
    let motion = Motion {
        tracks: vec![Track {
            trigger: Trigger::HoverEnter,
            segments: vec![Segment {
                delay_ms: 0,
                duration_ms: 100,
                value: MotionValue::Scale(Vec2 { x: 1.1, y: 1.1 }),
                curve: None,
            }],
            repeat: None,
        }],
    };
    let after = wf_tree()
        .patched(
            &[Op::SetMotion {
                id: CLOSE,
                motion: Some(motion.clone()),
            }],
            Target::Slot,
        )
        .unwrap();
    assert_eq!(after.node(CLOSE).unwrap().motion, Some(motion));
}

#[test]
fn update_node_keeps_the_children() {
    let tree = wf_tree();
    let bar = Node::new(2, Content::Box).with_role(Role::Move);
    let after = tree.patched(&[Op::UpdateNode(bar)], Target::Slot).unwrap();
    let bar = after.node(BAR).unwrap();
    assert_eq!(bar.role, Some(Role::Move));
    assert_eq!(bar.style, Style::default());
    assert_eq!(children(&after, BAR), [3, 4, 5, 6, 7]);
    let with_children = Node::boxed(2, vec![Node::boxed(40, vec![])]);
    assert_eq!(
        tree.patched(&[Op::UpdateNode(with_children)], Target::Slot),
        Err(TreeError::UpdateWithChildren)
    );
}

#[test]
fn unknown_ids_are_passed_over() {
    let tree = wf_tree();
    let ops = [
        Op::Remove(NodeId(77)),
        Op::Replace(Node::boxed(78, vec![])),
        Op::SetStyle {
            id: NodeId(79),
            state: StyleState::Base,
            style: Style::default(),
        },
    ];
    assert_eq!(tree.patched(&ops, Target::Slot).unwrap(), tree);
}

#[test]
fn a_patch_applies_all_or_none() {
    let tree = wf_tree();
    // The first operation is fine; the second loses the client area.
    let ops = [Op::Remove(MINIMIZE), Op::Remove(CLIENT)];
    assert_eq!(
        tree.patched(&ops, Target::Slot),
        Err(TreeError::ClientAreas(0))
    );
    assert_eq!(tree, wf_tree());
    let mut many = vec![Op::Remove(NodeId(77)); MAX_OPS];
    assert!(tree.patched(&many, Target::Slot).is_ok());
    many.push(Op::Remove(NodeId(77)));
    assert_eq!(
        tree.patched(&many, Target::Slot),
        Err(TreeError::TooManyOps(MAX_OPS + 1))
    );
}

#[test]
fn an_id_twice_in_the_middle_of_a_patch_names_its_first_node_depth_first() {
    // As K1's `KP/ui/patch.rs`: the twin inserted last under the root is not the first.
    let twin = Node::new(7, Content::Text(Text::Literal("twin".into())));
    let ops = [
        Op::Insert {
            parent: OUTER,
            index: 99,
            node: twin.clone(),
        },
        Op::Remove(CLOSE),
    ];
    let after = wf_tree().patched(&ops, Target::Slot).unwrap();
    assert_eq!(children(&after, BAR), [3, 4, 5, 6]);
    assert_eq!(children(&after, OUTER), [2, 8, 7]);
    assert_eq!(after.node(CLOSE), Some(&twin));
}

#[test]
fn a_patch_with_two_nodes_of_one_id_is_refused() {
    let op = Op::Insert {
        parent: BAR,
        index: 0,
        node: Node::boxed(7, vec![]),
    };
    assert_eq!(
        wf_tree().patched(&[op], Target::Slot),
        Err(TreeError::DuplicateId(CLOSE))
    );
}

#[test]
fn a_windows_tree_is_its_slots_with_its_diff() {
    let slot = Arc::new(wf_tree());
    let plain = Instance::new(Arc::clone(&slot));
    assert!(Arc::ptr_eq(plain.tree(), &slot));
    let diff = vec![Op::Remove(MINIMIZE)];
    let window = Instance::with_diff(Arc::clone(&slot), diff.clone()).unwrap();
    assert_eq!(window.tree().len(), 7);
    assert_eq!(window.diff(), diff.as_slice());
    assert_eq!(slot.len(), 8);
    // No operations: no diff.
    let none = Instance::with_diff(Arc::clone(&slot), Vec::new()).unwrap();
    assert!(Arc::ptr_eq(none.tree(), &slot));
    // A window's diff may not set the insets.
    let insets = vec![Op::SetInsets {
        insets: Insets::all(0),
        cases: Vec::new(),
    }];
    assert_eq!(
        Instance::with_diff(Arc::clone(&slot), insets),
        Err(TreeError::InsetsOfWindow)
    );
}

#[test]
fn a_windows_diff_goes_onto_the_slots_new_tree() {
    let slot = Arc::new(wf_tree());
    let window = Instance::with_diff(Arc::clone(&slot), vec![Op::Remove(MINIMIZE)]).unwrap();
    // The slot's patch recolors the close button: the window keeps its diff over it.
    let recolor = Op::SetStyle {
        id: CLOSE,
        state: StyleState::Base,
        style: Style {
            color: Some(Color(0xFF00_00FF)),
            ..Style::default()
        },
    };
    let new_slot = Arc::new(slot.patched(&[recolor], Target::Slot).unwrap());
    let rebased = window.rebased(Arc::clone(&new_slot)).unwrap();
    assert!(rebased.tree().node(MINIMIZE).is_none());
    assert_eq!(
        rebased.tree().node(CLOSE).unwrap().style.color,
        Some(Color(0xFF00_00FF))
    );
    // A slot's tree the diff no longer applies to (it would hold two nodes of one id).
    let window = Instance::with_diff(
        Arc::clone(&slot),
        vec![Op::Insert {
            parent: BAR,
            index: 0,
            node: Node::boxed(50, vec![]),
        }],
    )
    .unwrap();
    let clash = Op::Insert {
        parent: OUTER,
        index: 0,
        node: Node::boxed(50, vec![]),
    };
    let new_slot = Arc::new(slot.patched(&[clash], Target::Slot).unwrap());
    assert_eq!(
        window.rebased(new_slot),
        Err(TreeError::DuplicateId(NodeId(50)))
    );
}

// Each operation is checked as it applies (m6-plan 4.3a, ADR-031 decision 8; K1's J-3651,
// J-3653, J-3655): a diff that breaks a cap or a rule and later undoes it is refused.

/// The id each case below hangs its operations on: absent from the WF tree, a box under the
/// root in [`with_anchor`].
const ANCHOR: NodeId = NodeId(60);

/// The WF tree with an empty box of [`ANCHOR`] under the root (depth 2; 9 nodes).
fn with_anchor() -> koke_ui::Tree {
    let insert = Op::Insert {
        parent: OUTER,
        index: 0,
        node: Node::boxed(ANCHOR.0, vec![]),
    };
    wf_tree().patched(&[insert], Target::Slot).unwrap()
}

/// `ops` are refused with `error` on the tree that has the anchor, as a slot's patch and as
/// a window's diff, and as a window's diff rebased from the tree that lacks it (where every
/// operation names an unknown id and is passed over, what it brings too: J-3652).
fn refused_whenever_it_applies(ops: Vec<Op>, error: TreeError) {
    let slot = Arc::new(with_anchor());
    assert_eq!(slot.patched(&ops, Target::Slot), Err(error.clone()), "slot");
    assert_eq!(*slot, with_anchor(), "the slot's tree is unchanged");
    assert_eq!(
        Instance::with_diff(Arc::clone(&slot), ops.clone()),
        Err(error.clone()),
        "window"
    );
    let without = Arc::new(wf_tree());
    let window = Instance::with_diff(Arc::clone(&without), ops).expect("passed over");
    assert_eq!(**window.tree(), *without);
    assert_eq!(window.rebased(slot), Err(error), "rebased");
}

/// A chain of `len` boxes, ids from `first`, the last one its tip.
fn chain(first: u32, len: u32) -> Node {
    let mut node = Node::boxed(first + len - 1, vec![]);
    for id in (first..first + len - 1).rev() {
        node = Node::boxed(id, vec![node]);
    }
    node
}

#[test]
fn a_patch_that_grows_deep_by_shallow_inserts_is_refused_whole() {
    // 1024 chains of 32, each at the tip of the one before: 32768 deep if nothing stopped it.
    let ops: Vec<Op> = (0..MAX_OPS as u32)
        .map(|k| Op::Insert {
            parent: if k == 0 {
                ANCHOR
            } else {
                NodeId(1000 + 32 * k - 1)
            },
            index: 0,
            node: chain(1000 + 32 * k, 32),
        })
        .collect();
    refused_whenever_it_applies(ops, TreeError::TooDeep);
}

#[test]
fn a_patch_past_the_depth_cap_that_comes_back_is_refused() {
    // The anchor is at depth 2: a chain of 63 under it reaches 65; the tip's removal, 64.
    let ops = vec![
        Op::Insert {
            parent: ANCHOR,
            index: 0,
            node: chain(1000, 63),
        },
        Op::Remove(NodeId(1062)),
    ];
    refused_whenever_it_applies(ops, TreeError::TooDeep);
}

#[test]
fn a_patch_past_the_node_cap_that_comes_back_is_refused() {
    // 9 nodes and a box of 4087 leaves: 4097; a leaf's removal, 4096.
    let leaves = (0..4087).map(|i| Node::boxed(1000 + i, vec![])).collect();
    let ops = vec![
        Op::Insert {
            parent: ANCHOR,
            index: 0,
            node: Node::boxed(999, leaves),
        },
        Op::Remove(NodeId(1000)),
    ];
    refused_whenever_it_applies(ops, TreeError::TooManyNodes(4097));
}

#[test]
fn a_style_that_is_not_finite_is_refused_though_set_back() {
    let style = |width| Op::SetStyle {
        id: ANCHOR,
        state: StyleState::Base,
        style: Style {
            width: Some(koke_ui::Length::Px(width)),
            ..Style::default()
        },
    };
    refused_whenever_it_applies(
        vec![style(f32::NAN), style(10.0)],
        TreeError::NotFinite("width"),
    );
}

#[test]
fn what_an_operation_brings_is_checked_as_it_applies() {
    let text = |bytes| Node::new(1100, Content::Text(Text::Literal("a".repeat(bytes))));
    let cases = [
        // A replaced subtree with an id 0, replaced back.
        (
            vec![
                Op::Replace(Node::boxed(ANCHOR.0, vec![Node::boxed(0, vec![])])),
                Op::Replace(Node::boxed(ANCHOR.0, vec![])),
            ],
            TreeError::ZeroId,
        ),
        // An inserted subtree with an id twice in it, removed.
        (
            vec![
                Op::Insert {
                    parent: ANCHOR,
                    index: 0,
                    node: Node::boxed(1000, vec![Node::boxed(1001, vec![]); 2]),
                },
                Op::Remove(NodeId(1000)),
            ],
            TreeError::DuplicateId(NodeId(1001)),
        ),
        // A text too long, made short.
        (
            vec![
                Op::Insert {
                    parent: ANCHOR,
                    index: 0,
                    node: text(4097),
                },
                Op::Remove(NodeId(1100)),
            ],
            TreeError::LiteralTooLong(4097),
        ),
        // A box with children made a text and a box again.
        (
            vec![
                Op::Insert {
                    parent: ANCHOR,
                    index: 0,
                    node: Node::boxed(1000, vec![]),
                },
                Op::UpdateNode(Node::new(ANCHOR.0, Content::Text(Text::WindowTitle))),
                Op::UpdateNode(Node::boxed(ANCHOR.0, vec![])),
            ],
            TreeError::ChildrenOfLeaf(ANCHOR),
        ),
        // A node of 17 cases, updated to none.
        (
            vec![
                Op::UpdateNode(Node {
                    cases: vec![
                        koke_ui::Case {
                            when: koke_ui::Mask::of([0]),
                            style: Style::default(),
                        };
                        17
                    ],
                    ..Node::boxed(ANCHOR.0, vec![])
                }),
                Op::UpdateNode(Node::boxed(ANCHOR.0, vec![])),
            ],
            TreeError::TooManyCases(17),
        ),
    ];
    for (ops, error) in cases {
        refused_whenever_it_applies(ops, error);
    }
    // A text set too long, then short.
    let set = |bytes| Op::SetText {
        id: TITLE,
        text: Text::Literal("a".repeat(bytes)),
    };
    assert_eq!(
        wf_tree().patched(&[set(4097), set(1)], Target::Slot),
        Err(TreeError::LiteralTooLong(4097))
    );
    // Insets cases past their cap, then none (a slot's patch only).
    let insets = |cases| Op::SetInsets {
        insets: Insets::all(1),
        cases,
    };
    let case = koke_ui::InsetsCase {
        when: koke_ui::Mask::of([2, 3]),
        insets: Insets::all(0),
    };
    assert_eq!(
        wf_tree().patched(&[insets(vec![case; 17]), insets(Vec::new())], Target::Slot),
        Err(TreeError::TooManyInsetsCases(17))
    );
}

#[test]
fn an_operation_on_an_unknown_id_brings_nothing_to_check() {
    let tree = wf_tree();
    let ops = [
        Op::Insert {
            parent: NodeId(77),
            index: 0,
            node: chain(1000, 100),
        },
        Op::SetStyle {
            id: NodeId(78),
            state: StyleState::Hover,
            style: Style {
                opacity: Some(f32::NAN),
                ..Style::default()
            },
        },
        Op::Replace(Node::boxed(79, vec![Node::boxed(0, vec![])])),
        Op::SetText {
            id: NodeId(80),
            text: Text::Literal("a".repeat(5000)),
        },
    ];
    assert_eq!(tree.patched(&ops, Target::Slot).unwrap(), tree);
}
