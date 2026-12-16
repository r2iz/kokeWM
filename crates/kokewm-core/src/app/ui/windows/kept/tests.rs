// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: a kept selection is taken only when it is the one the tree, combination and pointer
//! select (m6-plan C-16; J-4922's (1)): every selection handed out equals a new one.

use koke_ui::{
    Atom, Color, Combination, Content, Decoration, Fill, Node, NodeId, PointerState, Selection,
    StateAtom, StateSpace, Style, Tree,
};

use super::KeptSelections;

const BUTTON: NodeId = NodeId(3);
const PLAIN: NodeId = NodeId(4);

/// A root around the client area, a button of a hover style and a box of none, in a space of
/// focus.
fn tree() -> Tree {
    let mut button = Node::boxed(3, vec![]);
    button.hover = Style {
        fill: Some(Fill::Solid(Color(0x10))),
        ..Style::default()
    };
    button.pressed = Style {
        fill: Some(Fill::Solid(Color(0x20))),
        ..Style::default()
    };
    Tree::new(Decoration {
        root: Node::boxed(
            1,
            vec![
                Node::new(2, Content::ClientArea),
                button,
                Node::boxed(4, vec![]),
            ],
        ),
        space: StateSpace {
            atoms: vec![Atom::State(StateAtom::Focused)],
        },
        ..Decoration::default()
    })
    .expect("valid")
}

fn on(hovered: &[NodeId], pressed: &[NodeId]) -> PointerState {
    PointerState {
        hovered: hovered.to_vec(),
        pressed: pressed.to_vec(),
    }
}

/// Selects through `kept` and checks it is what a new selection is.
fn select(kept: &mut KeptSelections, tree: &Tree, c: u8, pointer: &PointerState) -> Selection {
    let s = kept.select(tree, Combination(c), pointer);
    assert_eq!(
        s,
        Selection::new(tree, Combination(c), pointer),
        "{c} {pointer:?}"
    );
    s
}

#[test]
fn the_same_tree_combination_and_pointer_take_the_kept_selection() {
    let (tree, mut kept) = (tree(), KeptSelections::default());
    let none = PointerState::default();
    select(&mut kept, &tree, 0, &none);
    select(&mut kept, &tree, 0, &none);
    select(&mut kept, &tree.clone(), 0, &none);
    assert_eq!(
        kept.made(),
        1,
        "a resize or a remeasure selects nothing anew"
    );
    select(&mut kept, &tree, 0, &on(&[PLAIN], &[PLAIN]));
    assert_eq!(
        kept.made(),
        1,
        "the pointer on a node no layer of which reads it"
    );
}

#[test]
fn a_new_pointer_state_or_combination_selects_anew_and_two_are_kept() {
    let (tree, mut kept) = (tree(), KeptSelections::default());
    let none = PointerState::default();
    select(&mut kept, &tree, 0, &none);
    select(&mut kept, &tree, 0, &on(&[BUTTON], &[]));
    assert_eq!(kept.made(), 2, "hover on the button");
    select(&mut kept, &tree, 0, &on(&[BUTTON], &[BUTTON]));
    assert_eq!(kept.made(), 3, "a press on it");
    select(&mut kept, &tree, 1, &on(&[BUTTON], &[BUTTON]));
    assert_eq!(kept.made(), 4, "focus");
    select(&mut kept, &tree, 0, &on(&[BUTTON], &[BUTTON]));
    select(&mut kept, &tree, 1, &on(&[BUTTON], &[BUTTON]));
    assert_eq!(kept.made(), 4, "the two lanes' combinations are both kept");
    select(&mut kept, &tree, 0, &none);
    assert_eq!(kept.made(), 5, "a third is not kept");
}

#[test]
fn another_tree_however_equal_selects_anew_and_lets_the_old_tree_go() {
    let (old, mut kept) = (tree(), KeptSelections::default());
    let none = PointerState::default();
    select(&mut kept, &old, 0, &none);
    select(&mut kept, &old, 1, &none);
    assert_eq!(kept.trees(&old), (2, 0));
    let new = tree();
    assert_eq!(new, old);
    select(&mut kept, &new, 0, &none);
    assert_eq!(kept.made(), 3, "a new revision of the tree");
    assert_eq!(
        kept.trees(&new),
        (1, 0),
        "the old tree's selections are let go"
    );
}

#[test]
fn a_selection_let_go_is_made_anew() {
    let (tree, mut kept) = (tree(), KeptSelections::default());
    let none = PointerState::default();
    select(&mut kept, &tree, 0, &none);
    select(&mut kept, &tree, 1, &none);
    kept.let_go();
    assert_eq!(kept.trees(&tree), (0, 0), "none kept");
    select(&mut kept, &tree, 0, &none);
    assert_eq!(kept.made(), 3, "selected anew");
}
