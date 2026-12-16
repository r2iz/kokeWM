// SPDX-License-Identifier: GPL-3.0-or-later
//! L0: `app::ui::motion_decl` (m6-plan 4.3a; m7-plan C16-5): a node's animation of a property
//! is its own for the property, else its or its nearest ancestor's `animation`, else none;
//! the nodes with bindings and with tracks are listed apart; a redeclaration's changed tracks
//! are found among the nodes both trees declare.

use koke_ui::{
    Animation, BindTarget, Binding, BindingSource, Content, Decoration, InputComponent, Motion,
    MotionValue, Node, NodeId, Property, PropertyAnimation, Segment, SpringSpec, Track, Tree,
    Trigger,
};

use super::MotionDecl;

fn track(to: f32) -> Track {
    Track {
        trigger: Trigger::HoverEnter,
        segments: vec![Segment {
            delay_ms: 0,
            duration_ms: 100,
            value: MotionValue::Opacity(to),
            curve: None,
        }],
        repeat: None,
    }
}

fn binding() -> Binding {
    Binding {
        target: BindTarget::OffsetX,
        source: BindingSource::Pointer,
        component: InputComponent::X,
        stages: Vec::new(),
        mix_to: koke_ui::Color(0),
        chase: Animation::None,
        spin_back: None,
    }
}

/// A root (1) that springs SMOOTH over a box (2) whose fill is at once, holding a box (3)
/// with a binding and a box (4) with tracks fading to `to`, beside the client area (5).
fn tree(to: f32) -> Tree {
    let leaf = Node {
        bindings: vec![binding()],
        ..Node::new(3, Content::Box)
    };
    let tracked = Node {
        motion: Some(Motion {
            tracks: vec![track(to)],
        }),
        ..Node::new(4, Content::Box)
    };
    let middle = Node {
        animations: vec![PropertyAnimation {
            property: Property::Fill,
            animation: Animation::None,
        }],
        children: vec![leaf, tracked],
        ..Node::new(2, Content::Box)
    };
    let root = Node {
        animation: Some(Animation::Spring(SpringSpec::SMOOTH)),
        children: vec![middle, Node::new(5, Content::ClientArea)],
        ..Node::new(1, Content::Box)
    };
    Tree::new(Decoration {
        root,
        ..Decoration::default()
    })
    .expect("a tree")
}

#[test]
fn a_node_s_animation_is_its_own_else_its_nearest_ancestor_s() {
    let decl = MotionDecl::of(&tree(0.5));
    let spring = Animation::Spring(SpringSpec::SMOOTH);
    let of = |id: u32, p: Property| {
        decl.get(&NodeId(id))
            .expect("declared")
            .animation(p)
            .clone()
    };
    assert_eq!(of(1, Property::Fill), spring);
    assert_eq!(of(2, Property::Fill), Animation::None, "its own");
    assert_eq!(of(2, Property::Opacity), spring, "the root's");
    assert_eq!(
        of(3, Property::Fill),
        spring,
        "a property's own is not inherited"
    );
    assert_eq!(decl.get(&NodeId(3)).and_then(|d| d.parent), Some(NodeId(2)));
    assert_eq!(decl.get(&NodeId(1)).and_then(|d| d.parent), None);
}

#[test]
fn the_nodes_with_bindings_and_with_tracks_are_listed_apart() {
    let decl = MotionDecl::of(&tree(0.5));
    let bound: Vec<NodeId> = decl.bound().map(|(id, _)| id).collect();
    assert_eq!(bound, [NodeId(3)]);
    assert_eq!(decl.tracked(), [NodeId(4)]);
}

#[test]
fn a_redeclaration_s_changed_tracks_are_found() {
    let before = MotionDecl::of(&tree(0.5));
    assert_eq!(MotionDecl::of(&tree(0.5)).motion_changed(&before), []);
    assert_eq!(
        MotionDecl::of(&tree(0.2)).motion_changed(&before),
        [NodeId(4)]
    );
    let mut untracked = tree(0.5).decoration().clone();
    untracked.root.children[0].children[1].motion = None;
    let untracked = MotionDecl::of(&Tree::new(untracked).expect("a tree"));
    assert_eq!(
        untracked.motion_changed(&before),
        [NodeId(4)],
        "tracks taken away"
    );
}
