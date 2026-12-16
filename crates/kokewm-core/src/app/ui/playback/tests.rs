// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 and L2 (pure): `app::ui::playback` (m6-plan U5's rows; C-41, C-42, C-43, C-51): the
//! implicit animations' springs across revisions and a redeclaration, FLIP with the hits at
//! once, the fades, the tracks of the triggers, the bindings and their release velocity,
//! the budget, the clamp to the ranges (J-4173) and when frames are asked for.

use std::sync::Arc;
use std::time::Duration;

use koke_time::MonoTime;
use koke_ui::{
    Animation, Animator, BindTarget, Binding, BindingSource, Color, Combination, Content,
    Decoration, Direction, FixedAdvance, Hit, InputComponent, Insets, LayoutInput, Length, Look,
    Motion, MotionValue, Node, NodeId, PointerState, Property, PropertyAnimation, Segment,
    Selection, SpringSpec, Stage, StateSpace, Style, Track, Tree, Trigger, UiPoint, WindowFacts,
    WindowSize,
};

use super::{PlayLimits, Playback};
use crate::app::ui::budget::Holding;
use crate::app::ui::revision::UiSceneRevision;
use crate::app::ui::test_support::window;

const RED: Color = Color(0xFF00_00FF);
const BLUE: Color = Color(0x0000_FFFF);
const GREEN: Color = Color(0x00FF_00FF);

/// Room for any fade (the app's budget is not the playback's to test here).
const ROOM: Holding = Holding {
    nodes: usize::MAX,
    regions: usize::MAX,
};

/// Room for fades that hold `n` nodes and as many hit regions.
fn fade_room(n: usize) -> Holding {
    Holding {
        nodes: n,
        regions: n,
    }
}

/// What `revision` holds of the budget while a fade keeps it.
fn holding(revision: &UiSceneRevision) -> Holding {
    Holding {
        nodes: revision.tree().len(),
        regions: revision.layout().nodes().len(),
    }
}

fn at(ms: u64) -> MonoTime {
    MonoTime::ORIGIN
        .checked_add(Duration::from_millis(ms))
        .expect("a time")
}

fn px(v: f32) -> Option<Length> {
    Some(Length::Px(v))
}

/// A box of `id`, `width` wide, filled with `fill`.
fn button(id: u32, width: f32, fill: Color) -> Node {
    Node {
        style: Style {
            width: px(width),
            fill: Some(koke_ui::Fill::Solid(fill)),
            ..Style::default()
        },
        ..Node::new(id, Content::Box)
    }
}

/// A column (node 1) of a bar 20 high (node 2, a row of `buttons`) over the client area
/// (node 3), insets 20 above; the root springs SMOOTH.
fn tree(buttons: Vec<Node>, animation: Animation) -> Arc<Tree> {
    tree_of(buttons, animation, 20.0, Style::default())
}

/// [`tree`] with a bar `bar` high and the root's `root` style besides its column.
fn tree_of(buttons: Vec<Node>, animation: Animation, bar: f32, root: Style) -> Arc<Tree> {
    let bar = Node {
        style: Style {
            height: px(bar),
            direction: Some(Direction::Row),
            ..Style::default()
        },
        children: buttons,
        ..Node::new(2, Content::Box)
    };
    let client = Node {
        style: Style {
            grow: Some(1.0),
            ..Style::default()
        },
        ..Node::new(3, Content::ClientArea)
    };
    let root = Node {
        style: Style {
            direction: Some(Direction::Column),
            ..root
        },
        children: vec![bar, client],
        animation: Some(animation),
        ..Node::new(1, Content::Box)
    };
    Arc::new(
        Tree::new(Decoration {
            insets: Insets {
                top: 20,
                ..Insets::default()
            },
            insets_cases: Vec::new(),
            space: StateSpace::default(),
            root,
        })
        .expect("a tree"),
    )
}

fn revision_of(tree: &Arc<Tree>, width: u32) -> UiSceneRevision {
    let selection = Selection::new(tree, Combination(0), &PointerState::default());
    let facts = WindowFacts::default();
    let layout = koke_ui::layout(&LayoutInput::new(
        tree,
        &selection,
        &facts,
        WindowSize { width, height: 100 },
        &FixedAdvance::default(),
    ));
    UiSceneRevision::new(Arc::clone(tree), selection, layout, &facts)
}

fn spring() -> Animation {
    Animation::Spring(SpringSpec::SMOOTH)
}

/// The look `motion` draws `node` of `revision` with at `t` (`None`: its target).
fn look(play: &Playback, revision: &UiSceneRevision, node: u32, t: MonoTime) -> Option<Look> {
    struct Probe<'a>(&'a dyn Animator, NodeId, std::cell::RefCell<Option<Look>>);
    impl Animator for Probe<'_> {
        fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
            let drawn = self.0.look(node, target);
            if node == self.1 {
                *self.2.borrow_mut() = Some(drawn.clone().unwrap_or_else(|| target.clone()));
            }
            drawn
        }
    }
    let animator = play.animator(window(1), t)?;
    let probe = Probe(&animator, NodeId(node), std::cell::RefCell::new(None));
    let _scene = revision.scene_with(&probe);
    probe.2.into_inner()
}

fn fill(look: &Look) -> Color {
    match look.fill {
        Some(koke_ui::Fill::Solid(c)) => c,
        ref other => panic!("a solid fill, not {other:?}"),
    }
}

/// C-42: a changed fill springs from the color drawn to the new one, lands exactly on it,
/// and then asks for no frame.
#[test]
fn springs_stop_needs_frame() {
    let mut play = Playback::default();
    let a = revision_of(&tree(vec![button(5, 40.0, RED)], spring()), 200);
    let b = revision_of(&tree(vec![button(5, 40.0, BLUE)], spring()), 200);
    play.published(window(1), Some(&a), at(0), ROOM);
    assert!(
        !play.moves(window(1), at(0)),
        "the first revision is at rest"
    );
    play.published(window(1), Some(&b), at(1000), ROOM);
    assert!(play.moves(window(1), at(1000)));
    let start = look(&play, &b, 5, at(1000)).expect("a look");
    assert_eq!(fill(&start), RED, "from the color drawn");
    let mid = fill(&look(&play, &b, 5, at(1100)).expect("a look"));
    assert!(mid != RED && mid != BLUE, "between: {mid:?}");
    let landed = look(&play, &b, 5, at(3000)).expect("a look");
    assert_eq!(fill(&landed), BLUE, "landed on the target");
    play.settle(at(3000));
    assert!(!play.moves(window(1), at(3000)), "no frame once landed");
    assert!(
        play.animator(window(1), at(3000)).is_none(),
        "nothing left to draw differently"
    );
}

/// C-50 / the redeclaration: a new tree whose node keeps its id moves on from where it is
/// drawn with its velocity (no jump, no new start), to the new declaration's value.
#[test]
fn a_redeclared_node_springs_on_with_its_velocity() {
    let mut play = Playback::default();
    let a = revision_of(&tree(vec![button(5, 40.0, RED)], spring()), 200);
    let b = revision_of(&tree(vec![button(5, 40.0, BLUE)], spring()), 200);
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), ROOM);
    let before = fill(&look(&play, &b, 5, at(1100)).expect("a look"));
    let just_before = fill(&look(&play, &b, 5, at(1099)).expect("a look"));
    // The redeclaration: another tree, the same ids.
    let c = revision_of(&tree(vec![button(5, 40.0, GREEN)], spring()), 200);
    play.published(window(1), Some(&c), at(1100), ROOM);
    let after = fill(&look(&play, &c, 5, at(1100)).expect("a look"));
    assert_eq!(after, before, "it goes on from the color drawn");
    let next = fill(&look(&play, &c, 5, at(1101)).expect("a look"));
    let [r0, _, b0, _] = just_before.rgba();
    let [r1, _, b1, _] = before.rgba();
    let [r2, _, b2, _] = next.rgba();
    // Red was falling and blue rising: they keep their direction a millisecond on.
    assert!(r0 >= r1 && r1 >= r2, "red goes on falling: {r0} {r1} {r2}");
    assert!(b0 <= b1 && b1 <= b2, "blue goes on rising: {b0} {b1} {b2}");
    let landed = fill(&look(&play, &c, 5, at(4000)).expect("a look"));
    assert_eq!(landed, GREEN);
}

/// C-41: a node whose box moves within one window size is drawn from its old box to its
/// new one while the hits are the new revision's at once; a node that leaves fades out in
/// its last box, drawn from the revision it left; a resize moves nothing this way.
#[test]
fn flip_moves_hits_at_once() {
    let mut play = Playback::default();
    let two = tree(vec![button(5, 40.0, RED), button(6, 30.0, BLUE)], spring());
    let one = tree(vec![button(6, 30.0, BLUE)], spring());
    let a = revision_of(&two, 200);
    let b = revision_of(&one, 200);
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), ROOM);
    let drawn = look(&play, &b, 6, at(1000)).expect("a look");
    assert_eq!(drawn.frame.left(), 40.0, "drawn where it was");
    let later = look(&play, &b, 6, at(1150)).expect("a look");
    assert!(later.frame.left() > 0.0 && later.frame.left() < 40.0);
    assert!(
        matches!(b.hits().at(UiPoint::new(10.0, 10.0)), Some(Hit::Decoration { node, .. }) if node == NodeId(6)),
        "the hit is the new box at once"
    );
    let fading = play.fading(window(1), at(1100));
    assert_eq!(fading.len(), 1, "the left node fades");
    let (left, animator) = &fading[0];
    assert_eq!(left.id(), a.id(), "from the revision it left");
    let scene = left.scene_with(animator);
    let nodes: Vec<NodeId> = scene.items().iter().map(|i| i.node).collect();
    assert_eq!(nodes, [NodeId(5)], "the fading node alone: {nodes:?}");
    let opacity = scene.items()[0].opacity;
    assert!(opacity > 0.0 && opacity < 1.0, "fading: {opacity}");
    assert_eq!(scene.items()[0].frame.left(), 0.0, "in its last box");
    play.settle(at(5000));
    assert!(play.fading(window(1), at(5000)).is_empty(), "faded out");
    assert!(!play.moves(window(1), at(5000)));
}

/// C-41: a change of the window's size moves no box (FLIP is for one size).
#[test]
fn a_window_resize_does_not_flip() {
    let mut play = Playback::default();
    let two = tree(vec![button(5, 40.0, RED), button(6, 30.0, BLUE)], spring());
    let one = tree(vec![button(6, 30.0, BLUE)], spring());
    play.published(window(1), Some(&revision_of(&two, 200)), at(0), ROOM);
    let b = revision_of(&one, 300);
    play.published(window(1), Some(&b), at(1000), ROOM);
    let drawn = look(&play, &b, 6, at(1000));
    assert!(
        drawn.is_none_or(|l| l.frame.left() == 0.0),
        "at its new box at once"
    );
    assert!(
        play.fading(window(1), at(1000)).is_empty(),
        "no fade on a resize"
    );
    assert!(!play.moves(window(1), at(1000)));
}

/// C-41: the client area never moves: while a FLIP moves the bar that grew above it and the
/// root springs to an offset, the client area's box stays the insets' (not where the column
/// would put it), the scene samples the client clip without painting the client node, and
/// its hits are where the client is at once.
#[test]
fn the_client_area_never_moves() {
    let mut play = Playback::default();
    let a = revision_of(&tree(vec![button(5, 40.0, RED)], spring()), 200);
    let moved = Style {
        offset: Some(koke_ui::Vec2 { x: 8.0, y: 4.0 }),
        ..Style::default()
    };
    let b = revision_of(
        &tree_of(vec![button(5, 40.0, RED)], spring(), 40.0, moved),
        200,
    );
    let client = |r: &UiSceneRevision| r.layout().get(NodeId(3)).expect("laid").frame;
    let insets_box = b.layout().client();
    assert_eq!(insets_box.top(), 20.0, "below the insets");
    assert_eq!(client(&a), a.layout().client());
    assert_eq!(client(&b), insets_box, "the insets' box, not the column's");
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), ROOM);
    assert!(play.moves(window(1), at(1000)), "the bar moves");
    for t in [at(1000), at(1100), at(1400)] {
        let animator = play.animator(window(1), t).expect("moving");
        let scene = b.scene_with(&animator);
        assert_eq!(scene.client_clip().0, insets_box);
        assert!(
            scene.items().iter().all(|i| i.node != NodeId(3)),
            "nothing of it is drawn"
        );
        assert!(
            t == at(1000)
                || scene
                    .items()
                    .iter()
                    .any(|i| i.node == NodeId(5) && !i.is_still()),
            "the bar's button is moved meanwhile"
        );
        let inside = UiPoint::new(insets_box.left() + 4.0, insets_box.top() + 40.0);
        assert_eq!(b.hits().at(inside), Some(Hit::ClientArea), "hit at once");
    }
}

/// A node that appears fades in from 0; with no animation everything changes at once.
#[test]
fn a_new_node_fades_in_and_none_is_at_once() {
    let mut play = Playback::default();
    let one = tree(vec![button(6, 30.0, BLUE)], spring());
    let two = tree(vec![button(5, 40.0, RED), button(6, 30.0, BLUE)], spring());
    play.published(window(1), Some(&revision_of(&one, 200)), at(0), ROOM);
    let b = revision_of(&two, 200);
    play.published(window(1), Some(&b), at(1000), ROOM);
    let appearing = look(&play, &b, 5, at(1000)).expect("a look");
    assert_eq!(appearing.opacity, 0.0, "from 0");
    let mut still = Playback::default();
    let one = tree(vec![button(6, 30.0, BLUE)], Animation::None);
    let two = tree(
        vec![button(5, 40.0, RED), button(6, 30.0, GREEN)],
        Animation::None,
    );
    still.published(window(1), Some(&revision_of(&one, 200)), at(0), ROOM);
    still.published(window(1), Some(&revision_of(&two, 200)), at(1000), ROOM);
    assert!(!still.moves(window(1), at(1000)), "none moves nothing");
    assert!(still.animator(window(1), at(1000)).is_none());
}

/// A property's own animation wins over the node's; `none` stops the inherited one.
#[test]
fn a_propertys_animation_wins_and_none_stops_the_inherited() {
    let mut play = Playback::default();
    let own = |fill: Color| {
        let mut b = button(5, 40.0, fill);
        b.animations = vec![PropertyAnimation {
            property: Property::Fill,
            animation: Animation::None,
        }];
        tree(vec![b], spring())
    };
    play.published(window(1), Some(&revision_of(&own(RED), 200)), at(0), ROOM);
    let b = revision_of(&own(BLUE), 200);
    play.published(window(1), Some(&b), at(1000), ROOM);
    assert!(!play.moves(window(1), at(1000)), "the fill's none: at once");
}

/// C-51: a hover enter starts the node's track from the identity; it ends at its value and
/// keeps it; the frames stop with it.
#[test]
fn motion_stops_needs_frame() {
    let mut play = Playback::default();
    let mut b = button(5, 40.0, RED);
    b.motion = Some(Motion {
        tracks: vec![Track {
            trigger: Trigger::HoverEnter,
            segments: vec![Segment {
                delay_ms: 0,
                duration_ms: 100,
                value: MotionValue::Opacity(0.5),
                curve: None,
            }],
            repeat: None,
        }],
    });
    let r = revision_of(&tree(vec![b], Animation::None), 200);
    play.published(window(1), Some(&r), at(0), ROOM);
    let hovered = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    play.pointer(window(1), Some(UiPoint::new(5.0, 5.0)), &hovered, at(1000));
    assert!(play.moves(window(1), at(1000)));
    let mid = look(&play, &r, 5, at(1050)).expect("a look").opacity;
    assert!((mid - 0.75).abs() < 0.01, "halfway: {mid}");
    play.settle(at(1200));
    assert!(!play.moves(window(1), at(1200)), "ended");
    let end = look(&play, &r, 5, at(1200))
        .expect("its end is kept")
        .opacity;
    assert!((end - 0.5).abs() < 1e-6, "{end}");
}

fn bound(source: BindingSource) -> Node {
    let mut b = button(5, 40.0, RED);
    b.bindings = vec![Binding {
        target: BindTarget::OffsetX,
        source,
        component: InputComponent::X,
        stages: vec![Stage::Map {
            in0: -1.0,
            in1: 1.0,
            out0: -8.0,
            out1: 8.0,
        }],
        mix_to: Color::TRANSPARENT,
        chase: Animation::None,
        spin_back: None,
    }];
    b
}

/// C-43: a pointer binding follows the pointer on its node; when the pointer leaves, the
/// value goes back to the declared one on a spring that starts with the release's rate; no
/// frame is asked for while the input is still.
#[test]
fn bindings_follow_the_pointer_and_hand_the_release_velocity_to_the_spring() {
    let mut play = Playback::default();
    let r = revision_of(
        &tree(vec![bound(BindingSource::Pointer)], Animation::None),
        200,
    );
    play.published(window(1), Some(&r), at(0), ROOM);
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    // The node's box is 0..40 across: its center is 20, its half 20.
    play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
    let offset = look(&play, &r, 5, at(1000)).expect("a look").offset.x;
    assert!((offset - 4.0).abs() < 1e-4, "(30 - 20) / 20 * 8: {offset}");
    assert!(play.follows_input(window(1)));
    assert!(
        !play.moves(window(1), at(1001)),
        "no frame while the input is still"
    );
    play.pointer(window(1), Some(UiPoint::new(35.0, 10.0)), &on, at(1010));
    play.pointer(window(1), Some(UiPoint::new(38.0, 10.0)), &on, at(1020));
    play.pointer(window(1), None, &PointerState::default(), at(1020));
    assert!(!play.follows_input(window(1)));
    assert!(play.moves(window(1), at(1020)), "it goes back");
    let released = look(&play, &r, 5, at(1020)).expect("a look").offset.x;
    let next = look(&play, &r, 5, at(1030)).expect("a look").offset.x;
    assert!((released - 7.2).abs() < 0.01, "from the value: {released}");
    assert!(
        next > released,
        "the release's velocity carries it on first: {released} -> {next}"
    );
    play.settle(at(4000));
    assert!(!play.moves(window(1), at(4000)));
}

/// C-43, CP-M6-0: a cancel goes back with no velocity.
#[test]
fn bindings_cancel_with_zero_velocity() {
    let mut play = Playback::default();
    let r = revision_of(
        &tree(vec![bound(BindingSource::Pointer)], Animation::None),
        200,
    );
    play.published(window(1), Some(&r), at(0), ROOM);
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
    play.pointer(window(1), Some(UiPoint::new(38.0, 10.0)), &on, at(1020));
    play.cancelled(at(1020));
    let released = look(&play, &r, 5, at(1020)).expect("a look").offset.x;
    let next = look(&play, &r, 5, at(1021)).expect("a look").offset.x;
    assert!(
        next <= released,
        "no velocity carries it on: {released} -> {next}"
    );
}

/// C-43: a bound velocity asks for frames until its samples run out, then none.
#[test]
fn bindings_decay_the_velocity_component() {
    let mut play = Playback::default();
    let mut b = button(5, 40.0, RED);
    b.bindings = vec![Binding {
        target: BindTarget::OffsetX,
        source: BindingSource::Pointer,
        component: InputComponent::VelocityX,
        stages: Vec::new(),
        mix_to: Color::TRANSPARENT,
        chase: Animation::None,
        spin_back: None,
    }];
    let r = revision_of(&tree(vec![b], Animation::None), 200);
    play.published(window(1), Some(&r), at(0), ROOM);
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    play.pointer(window(1), Some(UiPoint::new(10.0, 10.0)), &on, at(1000));
    play.pointer(window(1), Some(UiPoint::new(20.0, 10.0)), &on, at(1010));
    assert!(play.moves(window(1), at(1050)), "while the samples last");
    assert!(!play.moves(window(1), at(1110)), "none once they ran out");
}

/// GR-02 (judgment-log 145.6): a velocity bound with a timed chase, its window's move held
/// still at a logical position of scale 1.5 and read again at loops of uneven times (as
/// `follow_interactions` reads a held move): once the move left the velocity's window and the
/// chase to 0 ended, no frame is asked for, however long the hold.
#[test]
fn a_held_moves_timed_chase_of_its_velocity_ends() {
    let mut node = button(5, 40.0, RED);
    node.bindings = vec![Binding {
        target: BindTarget::OffsetX,
        source: BindingSource::WindowDrag,
        component: InputComponent::VelocityX,
        stages: vec![Stage::Map {
            in0: 0.0,
            in1: 1000.0,
            out0: 0.0,
            out1: 8.0,
        }],
        mix_to: Color::TRANSPARENT,
        chase: Animation::Timed {
            duration_ms: 50,
            curve: None,
        },
        spin_back: None,
    }];
    let r = revision_of(&tree(vec![node], Animation::None), 200);
    let mut play = Playback::default();
    play.published(window(1), Some(&r), at(0), ROOM);
    let x = 1280.0 / 1.5;
    play.dragged(window(1), Some([x - 50.0, 0.0]), at(1000));
    play.dragged(window(1), Some([x, 0.0]), at(1010));
    assert!(play.moves(window(1), at(1010)), "it moves");
    let mut ms = 1010;
    for gap in [16, 17, 15, 16, 18, 14, 16, 17].iter().cycle().take(40) {
        ms += gap;
        play.dragged(window(1), Some([x, 0.0]), at(ms));
        // Still from 1110 ms; the chase to 0 starts at the next loop and lasts 50 ms.
        if ms >= 1110 + 18 + 50 {
            assert!(!play.moves(window(1), at(ms)), "held, no frame at {ms} ms");
        }
    }
}

/// m6-plan 4.11: past the moving values' budget a new motion jumps, warned and counted.
#[test]
fn past_the_budget_a_motion_jumps() {
    let mut play = Playback::new(PlayLimits {
        motions: 1,
        ..PlayLimits::PLAN
    });
    let a = revision_of(
        &tree(vec![button(5, 40.0, RED), button(6, 30.0, RED)], spring()),
        200,
    );
    let b = revision_of(
        &tree(vec![button(5, 40.0, BLUE), button(6, 30.0, BLUE)], spring()),
        200,
    );
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), ROOM);
    let five = fill(&look(&play, &b, 5, at(1000)).expect("a look"));
    let six = look(&play, &b, 6, at(1000)).map(|l| fill(&l));
    assert_eq!(five, RED, "the first moves");
    assert!(six.is_none_or(|c| c == BLUE), "the second jumps: {six:?}");
    assert_eq!(play.counts().jumped, 1);
}

/// J-4173: an overshooting spring's drawn value stays within its property's range.
#[test]
fn a_bouncy_opacity_stays_within_its_range() {
    let mut play = Playback::default();
    let faded = |opacity: f32| {
        let mut b = button(5, 40.0, RED);
        b.style.opacity = Some(opacity);
        tree(
            vec![b],
            Animation::Spring(SpringSpec {
                response: 0.5,
                damping_fraction: 0.1,
            }),
        )
    };
    play.published(window(1), Some(&revision_of(&faded(0.0), 200)), at(0), ROOM);
    let b = revision_of(&faded(1.0), 200);
    play.published(window(1), Some(&b), at(1000), ROOM);
    for ms in (1000..3000).step_by(5) {
        let o = look(&play, &b, 5, at(ms)).expect("a look").opacity;
        assert!((0.0..=1.0).contains(&o), "{o} at {ms}");
    }
}

/// A window that shows no tree any more has no motion.
#[test]
fn a_bare_window_has_no_motion() {
    let mut play = Playback::default();
    let a = revision_of(&tree(vec![button(5, 40.0, RED)], spring()), 200);
    let b = revision_of(&tree(vec![button(5, 40.0, BLUE)], spring()), 200);
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), ROOM);
    play.published(window(1), None, at(1001), ROOM);
    assert!(!play.moves(window(1), at(1001)));
    play.unmapped(window(1));
    assert!(play.animator(window(1), at(1001)).is_none());
}

/// C-43: a binding whose input does not move asks for no frame.
#[test]
fn bindings_ask_no_frame_while_still() {
    let mut play = Playback::default();
    let r = revision_of(
        &tree(vec![bound(BindingSource::Pointer)], Animation::None),
        200,
    );
    play.published(window(1), Some(&r), at(0), ROOM);
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
    assert!(play.follows_input(window(1)), "it follows the pointer");
    for ms in [1000, 1001, 1050, 2000] {
        assert!(!play.moves(window(1), at(ms)), "no frame at {ms}");
    }
}

/// C-43, m6-plan 4.11: past the active bindings' budget a binding stays at its declared
/// value (warned once, counted).
#[test]
fn bindings_past_the_active_cap_stay_declared() {
    let mut play = Playback::new(PlayLimits {
        bindings: 0,
        ..PlayLimits::PLAN
    });
    let r = revision_of(
        &tree(vec![bound(BindingSource::Pointer)], Animation::None),
        200,
    );
    play.published(window(1), Some(&r), at(0), ROOM);
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
    assert!(!play.follows_input(window(1)));
    assert!(look(&play, &r, 5, at(1000)).is_none_or(|l| l.offset.x == 0.0));
    assert_eq!(play.counts().bindings_held, 1);
}

/// Two nodes that left one revision fade on their own clocks: the one faded out first is
/// drawn no more (nor counted in the budget) while the other still fades.
#[test]
fn a_node_faded_out_first_stays_gone_while_its_sibling_fades() {
    let mut play = Playback::default();
    let timed = |id: u32, ms: u32| {
        let mut b = button(id, 30.0, RED);
        b.animations = vec![PropertyAnimation {
            property: Property::Layout,
            animation: Animation::Timed {
                duration_ms: ms,
                curve: None,
            },
        }];
        b
    };
    let three = tree(
        vec![timed(5, 100), timed(6, 1000), button(7, 30.0, BLUE)],
        spring(),
    );
    let one = tree(vec![button(7, 30.0, BLUE)], spring());
    play.published(window(1), Some(&revision_of(&three, 200)), at(0), ROOM);
    play.published(window(1), Some(&revision_of(&one, 200)), at(1000), ROOM);
    assert_eq!(play.fading_nodes(window(1)), 2, "both fade");
    play.settle(at(1200));
    assert_eq!(play.fading_nodes(window(1)), 1, "the first faded out");
    let fading = play.fading(window(1), at(1200));
    assert_eq!(fading.len(), 1, "the other fades on");
    let (left, animator) = &fading[0];
    let scene = left.scene_with(animator);
    let nodes: Vec<NodeId> = scene.items().iter().map(|i| i.node).collect();
    assert_eq!(
        nodes,
        [NodeId(6)],
        "the faded one is drawn no more: {nodes:?}"
    );
}

/// Two timed buttons (5 and 6) and a still one (7); then the still one alone.
fn two_leave() -> (UiSceneRevision, UiSceneRevision) {
    let timed = |id: u32, ms: u32| {
        let mut b = button(id, 30.0, RED);
        b.animations = vec![PropertyAnimation {
            property: Property::Layout,
            animation: Animation::Timed {
                duration_ms: ms,
                curve: None,
            },
        }];
        b
    };
    let three = tree(
        vec![timed(5, 100), timed(6, 1000), button(7, 30.0, BLUE)],
        spring(),
    );
    let one = tree(vec![button(7, 30.0, BLUE)], spring());
    (revision_of(&three, 200), revision_of(&one, 200))
}

/// CP-M6-3 G2-04 (P2-16, J-4292): the fades are within the room the app's budget has for
/// them: with none, a left node goes at once (no fade outside the ledger). A fade holds the
/// revision it left whole (CP-M6-4 H5-P1): with room for all of it but one node or one hit
/// region, none fades; with room for it, both leave and it is held once.
#[test]
fn a_fade_is_within_the_room_the_budget_has() {
    let (a, b) = two_leave();
    let mut play = Playback::default();
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), Holding::default());
    assert_eq!(play.fading_nodes(window(1)), 0, "no room: no fade");
    assert!(play.fading(window(1), at(1000)).is_empty(), "none drawn");

    let whole = holding(&a);
    for short in [
        Holding {
            nodes: whole.nodes - 1,
            ..whole
        },
        Holding {
            regions: whole.regions - 1,
            ..whole
        },
    ] {
        let mut play = Playback::default();
        play.published(window(1), Some(&a), at(0), ROOM);
        play.published(window(1), Some(&b), at(1000), short);
        assert_eq!(play.fading_nodes(window(1)), 0, "{short:?}: no fade");
        assert_eq!(play.fading_holding(window(1)), Holding::default());
    }

    let mut play = Playback::default();
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), whole);
    assert_eq!(play.fading_nodes(window(1)), 2, "both fade");
    assert_eq!(play.fading_holding(window(1)), whole, "the revision, once");
}

/// CP-M6-3 G2-04 (J-4538; wave 4a audit): a fading root's subtree fades with it (a box of
/// two buttons, and a leaf beside it), within the room of the revision they left.
#[test]
fn a_fading_root_takes_its_subtree_with_it() {
    let timed = |node: Node| Node {
        animations: vec![PropertyAnimation {
            property: Property::Layout,
            animation: Animation::Timed {
                duration_ms: 1000,
                curve: None,
            },
        }],
        ..node
    };
    let group = timed(Node {
        style: Style {
            width: px(60.0),
            direction: Some(Direction::Row),
            ..Style::default()
        },
        children: vec![button(8, 30.0, RED), button(9, 30.0, GREEN)],
        ..Node::new(5, Content::Box)
    });
    let both = tree(
        vec![group, timed(button(6, 30.0, RED)), button(7, 30.0, BLUE)],
        spring(),
    );
    let one = tree(vec![button(7, 30.0, BLUE)], spring());
    let (a, b) = (revision_of(&both, 200), revision_of(&one, 200));

    let mut play = Playback::default();
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), holding(&a));
    assert_eq!(
        play.fading_nodes(window(1)),
        4,
        "both fade, the group whole"
    );
    assert_eq!(play.fading_holding(window(1)), holding(&a));
}

/// CP-M6-4's H5-P1: a fade holds the revision it left whole (its tree, layout, scene and
/// hits), not only the nodes that fade. Publications in a row that each leave one timed leaf
/// of a tree of many nodes keep no more of those revisions than the room has: past it, a
/// leaf goes at once.
#[test]
fn fades_in_a_row_hold_no_more_of_their_revisions_than_the_room_has() {
    let timed = |id: u32| Node {
        animations: vec![PropertyAnimation {
            property: Property::Layout,
            animation: Animation::Timed {
                duration_ms: 10_000,
                curve: None,
            },
        }],
        ..button(id, 1.0, RED)
    };
    // Each revision: 40 still buttons and the leaf of its publication.
    let revision = |k: u32| {
        let mut buttons: Vec<Node> = (0..40).map(|i| button(100 + i, 1.0, BLUE)).collect();
        buttons.push(timed(500 + k));
        revision_of(&tree(buttons, spring()), 200)
    };
    let nodes = revision(0).tree().len();
    let regions = revision(0).layout().nodes().len();
    let room = fade_room(2 * nodes.max(regions));
    let mut play = Playback::default();
    for k in 0..10u32 {
        play.published(window(1), Some(&revision(k)), at(u64::from(k)), room);
        let fading = play.fading(window(1), at(u64::from(k)));
        let held: usize = fading.iter().map(|(r, _)| r.tree().len()).sum();
        assert!(
            held <= 2 * nodes.max(regions),
            "publication {k}: the fades hold {held} nodes of their revisions, past a room of {}",
            2 * nodes.max(regions)
        );
    }
    assert!(
        !play.fading(window(1), at(10)).is_empty(),
        "within the room, a leaf fades"
    );
}

/// CP-M6-3 G2-05 and G3-4: the loop's settle names the windows whose fading nodes changed
/// (the app then hands their part of the budget, their images' pins and the draw path's
/// holdings back), once.
#[test]
fn settle_names_the_windows_whose_fade_ended() {
    let (a, b) = two_leave();
    let mut play = Playback::default();
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), ROOM);
    assert_eq!(play.settle(at(1050)), [], "both still fade");
    assert_eq!(play.settle(at(1200)), [window(1)], "the first faded out");
    assert_eq!(play.settle(at(1300)), []);
    assert_eq!(play.settle(at(5000)), [window(1)], "the second");
    assert_eq!(play.fading_nodes(window(1)), 0);
    assert_eq!(play.settle(at(6000)), []);
}

/// CP-M6-3 G2-06 (J-4297): a binding going back to its declared value is a moving value of
/// the budget: with no room it is at its declared value at once (counted as jumped), and
/// with room it is counted among the moving values.
#[test]
fn a_binding_s_return_is_within_the_moving_budget() {
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    let r = revision_of(
        &tree(vec![bound(BindingSource::Pointer)], Animation::None),
        200,
    );
    let mut play = Playback::new(PlayLimits {
        motions: 0,
        ..PlayLimits::PLAN
    });
    play.published(window(1), Some(&r), at(0), ROOM);
    play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
    play.pointer(window(1), None, &PointerState::default(), at(1010));
    assert!(
        look(&play, &r, 5, at(1010)).is_none_or(|l| l.offset.x == 0.0),
        "at its declared value at once"
    );
    assert!(!play.moves(window(1), at(1010)));
    assert_eq!(play.counts().jumped, 1);

    let mut play = Playback::default();
    play.published(window(1), Some(&r), at(0), ROOM);
    play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
    play.pointer(window(1), None, &PointerState::default(), at(1010));
    play.settle(at(1011));
    assert_eq!(play.counts().moving, 1, "its return moves");
}

/// CP-M6-3 G2-07 (ADR-031 decision 37's note): a redeclaration that takes a following
/// binding away sends its value back from where it is drawn (no jump), still (a cancel: no
/// release velocity).
#[test]
fn a_binding_a_redeclaration_takes_away_goes_back_still() {
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    let mut play = Playback::default();
    let r = revision_of(
        &tree(vec![bound(BindingSource::Pointer)], Animation::None),
        200,
    );
    play.published(window(1), Some(&r), at(0), ROOM);
    play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
    play.pointer(window(1), Some(UiPoint::new(35.0, 10.0)), &on, at(1010));
    play.pointer(window(1), Some(UiPoint::new(38.0, 10.0)), &on, at(1020));
    let before = look(&play, &r, 5, at(1020)).expect("a look").offset.x;
    let unbound = revision_of(&tree(vec![button(5, 40.0, RED)], Animation::None), 200);
    play.published(window(1), Some(&unbound), at(1020), ROOM);
    let after = look(&play, &unbound, 5, at(1020))
        .expect("going back")
        .offset
        .x;
    assert!(
        (after - before).abs() < 1e-4,
        "from where it is drawn: {before} -> {after}"
    );
    let next = look(&play, &unbound, 5, at(1030))
        .expect("going back")
        .offset
        .x;
    assert!(
        next <= after && next > 0.0,
        "no release velocity carries it on: {after} -> {next}"
    );
    play.settle(at(5000));
    assert!(!play.moves(window(1), at(5000)));
    assert!(look(&play, &unbound, 5, at(5000)).is_none_or(|l| l.offset.x == 0.0));
}

/// G2-07 with a spin back (judgment-log 132.3's J-9045): a redeclaration that takes a wound
/// angle's binding away sends it back by the spin back of the binding that drew it, from the
/// value drawn with all its turns (wound 1¾ turns to 630: from 630, not from -90), over the
/// spin back's duration and degrees.
#[test]
fn a_binding_taken_away_while_wound_goes_back_by_the_spin_back_it_had() {
    let mut turning = button(5, 40.0, RED);
    turning.bindings = vec![Binding {
        target: BindTarget::Rotation,
        source: BindingSource::Press,
        component: InputComponent::Angle,
        stages: Vec::new(),
        mix_to: Color::TRANSPARENT,
        chase: Animation::None,
        spin_back: Some(koke_ui::SpinBack {
            duration_ms: 200,
            curve: None,
            ms_per_degree: 0.5,
        }),
    }];
    let r = revision_of(&tree(vec![turning], Animation::None), 200);
    let mut play = Playback::default();
    play.published(window(1), Some(&r), at(0), ROOM);
    let pressed = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: vec![NodeId(5), NodeId(2), NodeId(1)],
    };
    play.pointer(window(1), Some(UiPoint::new(20.0, 10.0)), &pressed, at(10));
    let mut ms = 20;
    for step in 0..=21_u32 {
        let turned = f64::from(step * 30).to_radians();
        let p = UiPoint::new(20.0 + 10.0 * turned.cos(), 10.0 + 10.0 * turned.sin());
        play.pointer(window(1), Some(p), &pressed, at(ms));
        ms += 10;
    }
    let wound = look(&play, &r, 5, at(ms)).expect("a look").rotation;
    assert!((wound - 630.0).abs() < 1e-3, "wound: {wound}");
    let unbound = revision_of(&tree(vec![button(5, 40.0, RED)], Animation::None), 200);
    play.published(window(1), Some(&unbound), at(ms), ROOM);
    let from = look(&play, &unbound, 5, at(ms))
        .expect("going back")
        .rotation;
    assert!((from - 630.0).abs() < 1e-3, "with all its turns: {from}");
    let half = look(&play, &unbound, 5, at(ms + 257))
        .expect("going back")
        .rotation;
    assert!(
        (half - 315.0).abs() < 1.0,
        "200 + 0.5 × 630 ms, linear: {half}"
    );
    assert!(play.moves(window(1), at(ms + 514)));
    assert!(!play.moves(window(1), at(ms + 515)));
}

/// A redeclaration that gives an active binding a chase starts the chase from what the binding
/// drew before it (`restart_chases`' `last`; judgment-log 132.6's J-9096): a press's angle wound
/// to 630 stays there at the publication and after, and no frame is asked for (from its
/// declared value it would chase from 720).
#[test]
fn a_chase_given_to_an_active_binding_starts_from_what_it_drew() {
    let turning = |chase: Animation| {
        let mut node = button(5, 40.0, RED);
        node.bindings = vec![Binding {
            target: BindTarget::Rotation,
            source: BindingSource::Press,
            component: InputComponent::Angle,
            stages: Vec::new(),
            mix_to: Color::TRANSPARENT,
            chase,
            spin_back: None,
        }];
        node
    };
    let r = revision_of(&tree(vec![turning(Animation::None)], Animation::None), 200);
    let mut play = Playback::default();
    play.published(window(1), Some(&r), at(0), ROOM);
    let pressed = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: vec![NodeId(5), NodeId(2), NodeId(1)],
    };
    play.pointer(window(1), Some(UiPoint::new(20.0, 10.0)), &pressed, at(10));
    let mut ms = 20;
    for step in 0..=21_u32 {
        let turned = f64::from(step * 30).to_radians();
        let p = UiPoint::new(20.0 + 10.0 * turned.cos(), 10.0 + 10.0 * turned.sin());
        play.pointer(window(1), Some(p), &pressed, at(ms));
        ms += 10;
    }
    let wound = look(&play, &r, 5, at(ms)).expect("a look").rotation;
    assert!((wound - 630.0).abs() < 1e-3, "wound: {wound}");
    let timed = Animation::Timed {
        duration_ms: 120,
        curve: None,
    };
    let chased = revision_of(&tree(vec![turning(timed)], Animation::None), 200);
    play.published(window(1), Some(&chased), at(ms), ROOM);
    for later in [0, 60] {
        let drawn = look(&play, &chased, 5, at(ms + later))
            .expect("a look")
            .rotation;
        assert!(
            (drawn - 630.0).abs() < 1e-3,
            "from what it drew, {later} ms on: {drawn}"
        );
    }
    assert!(!play.moves(window(1), at(ms)));
}

/// CP-M6-3 G2-08: a resize ends the fades of an earlier publication (their boxes were of the
/// window's old size).
#[test]
fn a_resize_ends_the_earlier_fades() {
    let mut play = Playback::default();
    let two = tree(vec![button(5, 40.0, RED), button(6, 30.0, BLUE)], spring());
    let one = tree(vec![button(6, 30.0, BLUE)], spring());
    play.published(window(1), Some(&revision_of(&two, 200)), at(0), ROOM);
    play.published(window(1), Some(&revision_of(&one, 200)), at(1000), ROOM);
    assert_eq!(play.fading(window(1), at(1050)).len(), 1, "it fades");
    play.published(window(1), Some(&revision_of(&one, 300)), at(1050), ROOM);
    assert!(play.fading(window(1), at(1050)).is_empty(), "resized: gone");
    assert_eq!(play.fading_nodes(window(1)), 0);
}

/// G2-07's drawing order (verifier): a node's active bindings are drawn in the order it
/// declares them, whether or not the node has other motion (a spring of its fill here): of a
/// `ScaleX` and a later `Scale` (which sets both axes), the later wins on x.
#[test]
fn active_bindings_are_drawn_in_their_declared_order() {
    let constant = |target: BindTarget, v: f32| Binding {
        target,
        source: BindingSource::Pointer,
        component: InputComponent::X,
        stages: vec![Stage::Map {
            in0: -1.0,
            in1: 1.0,
            out0: v,
            out1: v,
        }],
        mix_to: Color::TRANSPARENT,
        chase: Animation::None,
        spin_back: None,
    };
    let scaled = |fill: Color| {
        let mut b = button(5, 40.0, fill);
        b.bindings = vec![
            constant(BindTarget::ScaleX, 3.0),
            constant(BindTarget::Scale, 2.0),
        ];
        b
    };
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    for moving in [false, true] {
        let a = revision_of(&tree(vec![scaled(RED)], spring()), 200);
        let r = revision_of(
            &tree(vec![scaled(if moving { BLUE } else { RED })], spring()),
            200,
        );
        let mut play = Playback::default();
        play.published(window(1), Some(&a), at(0), ROOM);
        play.published(window(1), Some(&r), at(1000), ROOM);
        play.pointer(window(1), Some(UiPoint::new(30.0, 10.0)), &on, at(1000));
        let drawn = look(&play, &r, 5, at(1000)).expect("a look");
        assert_eq!(
            (drawn.scale.x, drawn.scale.y),
            (2.0, 2.0),
            "the later-declared Scale wins (its fill moving: {moving})"
        );
    }
}

/// [`tree`] whose bar (node 2, the buttons' parent) runs `tracks`.
fn tree_with_a_moving_bar(buttons: Vec<Node>, tracks: Vec<Track>) -> Arc<Tree> {
    let tree = tree(buttons, Animation::None);
    let mut decoration = tree.decoration().clone();
    decoration.root.children[0].motion = Some(Motion { tracks });
    Arc::new(Tree::new(decoration).expect("a tree"))
}

/// An offset of the bar by (`x`, 0) over `ms`, from its appearance.
fn the_bar_goes_right(x: f32, ms: u32) -> Track {
    Track {
        trigger: Trigger::Appear,
        segments: vec![Segment {
            delay_ms: 0,
            duration_ms: ms,
            value: MotionValue::Offset(koke_ui::Vec2 { x, y: 0.0 }),
            curve: None,
        }],
        repeat: None,
    }
}

/// The horizontal translation `scene` draws `node`'s first item with.
fn moved_across(scene: &koke_ui::UiScene, node: u32) -> f64 {
    let item = scene
        .items()
        .iter()
        .find(|i| i.node == NodeId(node))
        .expect("the node is drawn");
    item.transform[0][2]
}

/// C-51 (CP-M6-0): a track of an ancestor alone (the bar) moves its descendant (a button with
/// no motion of its own) with it on the draw path: the button's own look stays at rest, its
/// items carry the bar's offset, the window asks for frames while it runs, and the hits stay
/// on the layout.
#[test]
fn motion_moves_only_through_an_ancestor() {
    let mut play = Playback::default();
    let r = revision_of(
        &tree_with_a_moving_bar(
            vec![button(5, 40.0, RED)],
            vec![the_bar_goes_right(10.0, 100)],
        ),
        200,
    );
    play.published(window(1), Some(&r), at(0), ROOM);
    assert!(play.moves(window(1), at(0)), "the bar's track runs");
    for (ms, across) in [(50, 5.0), (100, 10.0)] {
        let own = look(&play, &r, 5, at(ms)).expect("a look");
        assert_eq!(
            (own.offset.x, own.offset.y),
            (0.0, 0.0),
            "{ms} ms: the button has no motion of its own"
        );
        let animator = play.animator(window(1), at(ms)).expect("moving");
        let scene = r.scene_with(&animator);
        let button = moved_across(&scene, 5);
        assert!(
            (button - across).abs() < 0.05,
            "{ms} ms: the button moves with its bar: {button}, not {across}"
        );
        assert!(
            matches!(r.hits().at(UiPoint::new(5.0, 10.0)), Some(Hit::Decoration { node, .. }) if node == NodeId(5)),
            "{ms} ms: hit where it is laid out"
        );
    }
    play.settle(at(200));
    assert!(!play.moves(window(1), at(200)), "ended");
}

/// C-51 (CP-M6-0): two outputs of other refreshes (60 and 144 Hz) draw a moving window at
/// their own next presentation times, the later one first, after the loop settled at its
/// own time: each draws what the window is at its own time, as one output drawing alone in
/// time order does (drawing is a pure function of the time, and the settle drops nothing
/// either output still draws).
#[test]
fn motion_samples_outputs_of_other_refresh_in_reverse_order() {
    let us = |us: u64| {
        MonoTime::ORIGIN
            .checked_add(Duration::from_micros(us))
            .expect("a time")
    };
    let moving = || {
        let tracks = vec![the_bar_goes_right(40.0, 2000)];
        let a = revision_of(
            &tree_with_a_moving_bar(vec![button(5, 40.0, RED)], tracks.clone()),
            200,
        );
        let b = revision_of(
            &tree_with_a_moving_bar(vec![button(5, 40.0, BLUE)], tracks),
            200,
        );
        let mut play = Playback::default();
        play.published(window(1), Some(&a), at(0), ROOM);
        play.published(window(1), Some(&b), at(1000), ROOM);
        (play, b)
    };
    let drawn = |play: &Playback, r: &UiSceneRevision, t: MonoTime| {
        let animator = play.animator(window(1), t).expect("moving");
        format!("{:?}", r.scene_with(&animator).items())
    };
    let (sixty, one_forty_four) = (us(1_016_667), us(1_006_944));

    let (mut play, r) = moving();
    play.settle(us(1_001_000));
    let late_first = drawn(&play, &r, sixty);
    let early_after = drawn(&play, &r, one_forty_four);
    assert_eq!(
        drawn(&play, &r, sixty),
        late_first,
        "the same time draws the same"
    );

    let (alone, r) = moving();
    let early = drawn(&alone, &r, one_forty_four);
    let late = drawn(&alone, &r, sixty);
    assert_ne!(early, late, "the window moves between the two times");
    assert_eq!(early_after, early, "the 144 Hz output's frame");
    assert_eq!(late_first, late, "the 60 Hz output's frame");
}

// --- Publications prepared before they are published (m7-plan C16-5, CX1-10). ---

fn prepared_over(base: Option<&UiSceneRevision>, revision: &UiSceneRevision) -> super::Prepared {
    super::Prepared::over(
        base,
        revision.tree_arc(),
        koke_ui::Combination(revision.combination()),
        revision.looks(),
        revision.layout(),
        revision.motion(),
    )
}

/// What a publication moves, worked out over its base: nothing over none; over a revision, the
/// nodes whose looks changed in more than their box, the boxes FLIP moves, and whether the
/// window's size changed; a tree's own declared motion is the same for its revisions.
#[test]
fn a_prepared_publication_holds_what_changed_over_its_base() {
    let red = tree(vec![button(5, 40.0, RED), button(6, 30.0, BLUE)], spring());
    let a = revision_of(&red, 200);
    let first = prepared_over(None, &a);
    assert_eq!(first.base(), None);
    assert!(first.changed().is_empty() && first.flip() == &koke_ui::Flip::default());

    let wider = revision_of(&red, 300);
    let resized = prepared_over(Some(&a), &wider);
    assert_eq!(resized.base(), Some(a.id()));
    assert!(resized.resized(), "the window's size changed");
    assert_eq!(resized.changed(), [], "only boxes moved");
    assert_eq!(resized.motion_changed(), [], "the same tree");
    assert!(Arc::ptr_eq(a.motion(), wider.motion()) || a.motion() == wider.motion());

    let blue = revision_of(
        &tree(vec![button(5, 40.0, BLUE), button(6, 30.0, BLUE)], spring()),
        200,
    );
    let refilled = prepared_over(Some(&a), &blue);
    assert!(!refilled.resized());
    assert_eq!(refilled.changed(), [NodeId(5)], "the fill changed");
    assert_eq!(refilled.flip(), &blue.layout().flip_from(a.layout()));

    let one = revision_of(&tree(vec![button(6, 30.0, BLUE)], spring()), 200);
    let left = prepared_over(Some(&a), &one);
    assert_eq!(left.flip(), &one.layout().flip_from(a.layout()));
    assert_eq!(
        left.flip().left.iter().map(|l| l.id).collect::<Vec<_>>(),
        [NodeId(5)]
    );
}

/// CX1-10: FLIP runs against the revision the window shows. Over B, a node that left in B and
/// is laid out again in C comes back from where its fade draws it, and the box that moved in B
/// moves on from where it is drawn: no jump. A publication prepared over another revision (A,
/// the one before B) is of no use: it is worked out over B instead, the same way.
#[test]
fn flip_runs_against_the_revision_shown_and_a_fading_node_comes_back_without_a_jump() {
    let two = tree(vec![button(5, 40.0, RED), button(6, 30.0, BLUE)], spring());
    let one = tree(vec![button(6, 30.0, BLUE)], spring());
    let (a, b, c) = (
        revision_of(&two, 200),
        revision_of(&one, 200),
        revision_of(&two, 200),
    );
    for stale in [false, true] {
        let mut play = Playback::default();
        assert!(play.published_prepared(
            window(1),
            Some(&a),
            Some(prepared_over(None, &a)),
            at(0),
            ROOM
        ));
        assert!(play.published_prepared(
            window(1),
            Some(&b),
            Some(prepared_over(Some(&a), &b)),
            at(1000),
            ROOM
        ));
        let t = at(1100);
        let fading = play.fading(window(1), t);
        let (left, animator) = &fading[0];
        let scene = left.scene_with(animator);
        let (fade_opacity, fade_left) = (scene.items()[0].opacity, scene.items()[0].frame.left());
        drop(fading);
        let six = look(&play, &b, 6, t).expect("a look").frame.left();
        assert!(six > 0.0 && six < 40.0, "6 moves: {six}");

        let base = if stale { &a } else { &b };
        let of_use = play.published_prepared(
            window(1),
            Some(&c),
            Some(prepared_over(Some(base), &c)),
            t,
            ROOM,
        );
        assert_eq!(of_use, !stale, "prepared over A: worked out over B");
        assert_eq!(
            play.fading_nodes(window(1)),
            0,
            "stale {stale}: 5 comes back"
        );
        let five = look(&play, &c, 5, t).expect("a look");
        assert!(
            (five.opacity - fade_opacity).abs() < 1e-3,
            "stale {stale}: 5 from the opacity its fade drew ({} for {fade_opacity})",
            five.opacity
        );
        assert_eq!(five.frame.left(), fade_left, "stale {stale}: in its box");
        let moved = look(&play, &c, 6, t).expect("a look").frame.left();
        assert!(
            (moved - six).abs() < 1e-3,
            "stale {stale}: 6 from where it was drawn ({moved} for {six})"
        );
        let later = look(&play, &c, 6, at(1200)).expect("a look").frame.left();
        assert!(
            later > six,
            "stale {stale}: back towards C's box at 40: {later}"
        );
    }
}

/// J-6019: a channel whose spring is in flight and that the next revision changes at once (its
/// animation none, or the shape of its value another) is drawn at its new value at once: what
/// goes at once (`Prepared::at_once`, applied in the loop's order) ends the spring in flight.
#[test]
fn a_channel_that_goes_at_once_ends_its_spring_in_flight() {
    let a = revision_of(&tree(vec![button(5, 40.0, RED)], spring()), 200);
    let b = revision_of(&tree(vec![button(5, 40.0, BLUE)], spring()), 200);
    let unanimated = revision_of(&tree(vec![button(5, 40.0, GREEN)], Animation::None), 200);
    let mut striped = button(5, 40.0, GREEN);
    striped.style.fill = Some(koke_ui::Fill::Gradient(koke_ui::Gradient {
        shape: None,
        stops: vec![
            koke_ui::Stop {
                offset: 0.0,
                color: GREEN,
            },
            koke_ui::Stop {
                offset: 1.0,
                color: RED,
            },
        ],
    }));
    let gradient = revision_of(&tree(vec![striped], spring()), 200);
    for (c, why) in [(unanimated, "no animation"), (gradient, "another shape")] {
        let mut play = Playback::default();
        play.published(window(1), Some(&a), at(0), ROOM);
        play.published(window(1), Some(&b), at(1000), ROOM);
        let mid = fill(&look(&play, &b, 5, at(1100)).expect("a look"));
        assert!(mid != RED && mid != BLUE, "{why}: in flight: {mid:?}");
        play.published(window(1), Some(&c), at(1100), ROOM);
        let target = c.looks()[&NodeId(5)].fill.clone();
        for t in [1100, 1150] {
            let drawn = look(&play, &c, 5, at(t)).map_or_else(|| target.clone(), |l| l.fill);
            assert_eq!(drawn, target, "{why}: at once, at {t} ms");
        }
    }
}

/// J-6020 (G2-04's rule, worked out by `Prepared` since J-5922): a fading root takes its subtree
/// with it, its children fading in it even when they declare a fade of their own: the root alone
/// takes a motion of the budget, so with room for one the whole group fades and none jumps.
#[test]
fn a_fading_subtree_takes_one_motion_of_the_budget() {
    let timed = |node: Node| Node {
        animations: vec![PropertyAnimation {
            property: Property::Layout,
            animation: Animation::Timed {
                duration_ms: 1000,
                curve: None,
            },
        }],
        ..node
    };
    let group = timed(Node {
        style: Style {
            width: px(60.0),
            direction: Some(Direction::Row),
            ..Style::default()
        },
        children: vec![timed(button(8, 30.0, RED)), timed(button(9, 30.0, GREEN))],
        ..Node::new(5, Content::Box)
    });
    let both = tree(vec![button(7, 30.0, BLUE), group], spring());
    let one = tree(vec![button(7, 30.0, BLUE)], spring());
    let (a, b) = (revision_of(&both, 200), revision_of(&one, 200));
    let mut play = Playback::new(PlayLimits {
        motions: 1,
        ..PlayLimits::PLAN
    });
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), holding(&a));
    assert_eq!(play.fading_nodes(window(1)), 3, "the group fades whole");
    assert_eq!(play.counts().jumped, 0, "its root alone took a motion");
}

/// J-6021 (J-5918 (i)): a prepared publication's work counts what it moves, a unit each, and
/// what goes at once a sixty-fourth each (rounded up); the loop's publication adds a window's
/// own part, and one worked out where it is published, or of another tree than its base's (or
/// over none; L1-1), counts its nodes walked.
#[test]
fn a_prepared_publication_s_work_counts_what_it_moves() {
    let of = |color: Color, animation: Animation| {
        revision_of(
            &tree(
                vec![button(5, 40.0, color), button(6, 30.0, color)],
                animation,
            ),
            200,
        )
    };
    let (red, blue) = (of(RED, spring()), of(BLUE, spring()));
    let moving = prepared_over(Some(&red), &blue);
    assert_eq!(moving.work(), 2, "two fills move");
    let at_once = prepared_over(Some(&blue), &of(GREEN, Animation::None));
    assert_eq!(at_once.work(), 1, "two fills at once");
    let unchanged = prepared_over(Some(&red), &red);
    assert_eq!(unchanged.work(), 0, "nothing changed");
    let own = super::publication_work(None, 0);
    assert_eq!(super::publication_work(Some(&unchanged), 1000), own);
    assert_eq!(
        super::publication_work(Some(&moving), 1000),
        own + 2 + 250,
        "over another tree's revision: its nodes walked too (L1-1)"
    );
    assert_eq!(
        super::publication_work(Some(&prepared_over(None, &red)), 8),
        own + 2,
        "over none: its nodes walked"
    );
    assert_eq!(
        super::publication_work(None, 8),
        own + 2,
        "eight nodes walked"
    );
}

/// L2-3 (J-6023): what a publication moves holds each channel's numbers sized to them, in one
/// store of its own, not two blocks of 32 numbers each: a retarget is small however many numbers
/// its channel moves.
#[test]
fn a_retarget_holds_its_numbers_sized_to_them() {
    assert!(
        std::mem::size_of::<super::prepared::Retarget>() <= 160,
        "{} bytes",
        std::mem::size_of::<super::prepared::Retarget>()
    );
    let (red, blue) = (
        revision_of(&tree(vec![button(5, 40.0, RED)], spring()), 200),
        revision_of(&tree(vec![button(5, 40.0, BLUE)], spring()), 200),
    );
    let mut play = Playback::default();
    play.published_prepared(window(1), Some(&red), None, at(0), ROOM);
    play.published_prepared(
        window(1),
        Some(&blue),
        Some(prepared_over(Some(&red), &blue)),
        at(100),
        ROOM,
    );
    let fill = look(&play, &blue, 5, at(116)).expect("a look").fill;
    assert!(
        fill != Some(koke_ui::Fill::Solid(RED)) && fill != Some(koke_ui::Fill::Solid(BLUE)),
        "the fill moves between the two: {fill:?}"
    );
}

/// L2-3: a publication's prepared moves, once applied, and an untaken one a later revision
/// replaces, are let go off the loop (`revision::drop_off_loop`), as a large tree is.
#[test]
fn a_consumed_publication_plan_is_let_go_off_the_loop() {
    let drops = crate::app::ui::revision::DeferredDrops::begin();
    let (red, blue) = (
        revision_of(&tree(vec![button(5, 40.0, RED)], spring()), 200),
        revision_of(&tree(vec![button(5, 40.0, BLUE)], spring()), 200),
    );
    let mut play = Playback::default();
    play.published_prepared(window(1), Some(&red), None, at(0), ROOM);
    let before = drops.kept_let_go();
    play.published_prepared(
        window(1),
        Some(&blue),
        Some(prepared_over(Some(&red), &blue)),
        at(100),
        ROOM,
    );
    assert_eq!(drops.kept_let_go(), before + 1, "the applied plan let go");
}

/// A text shadow of `color`, `radius` and `spread`, `offset_y` down, of `blend`.
fn text_shadow(
    color: Color,
    radius: f32,
    offset_y: f32,
    spread: f32,
    blend: Option<koke_ui::Blend>,
) -> koke_ui::TextShadow {
    koke_ui::TextShadow {
        color,
        radius,
        offset_x: 0.0,
        offset_y,
        spread,
        blend,
    }
}

/// A label (node 5) 40 wide of `shadows`, its text shadows animated by `animation`, the rest
/// at once.
fn shadowed_label(shadows: Vec<koke_ui::TextShadow>, animation: Animation) -> Arc<Tree> {
    let label = Node {
        style: Style {
            width: px(40.0),
            text_shadows: Some(shadows),
            ..Style::default()
        },
        animations: vec![PropertyAnimation {
            property: Property::TextShadows,
            animation,
        }],
        ..Node::new(5, Content::Text(koke_ui::Text::Literal("label".into())))
    };
    tree(vec![label], Animation::None)
}

/// m8-plan 3.1 (J-8404): `TEXT_SHADOWS` springs the text shadows' colors and offsets from
/// those drawn to the new ones and lands on them; their radii and spreads are the new ones at
/// once (a new mask, never one between).
#[test]
fn text_shadows_spring_their_colors_and_offsets_and_switch_their_radii_at_once() {
    let mut play = Playback::default();
    let black = Color(0x0000_00FF);
    let white = Color(0xFFFF_FFFF);
    let a = revision_of(
        &shadowed_label(vec![text_shadow(black, 3.0, 1.0, 0.0, None)], spring()),
        200,
    );
    let b = revision_of(
        &shadowed_label(vec![text_shadow(white, 8.0, 4.0, 2.0, None)], spring()),
        200,
    );
    play.published(window(1), Some(&a), at(0), ROOM);
    play.published(window(1), Some(&b), at(1000), ROOM);
    assert!(play.moves(window(1), at(1000)));
    let start = look(&play, &b, 5, at(1000)).expect("a look").text_shadows;
    assert_eq!(start[0].color, black, "from the color drawn");
    let mid = look(&play, &b, 5, at(1100)).expect("a look").text_shadows;
    let [r, _, _, _] = mid[0].color.rgba();
    assert!(r > 0 && r < 255, "between: {:?}", mid[0].color);
    assert!(
        mid[0].offset_y > 1.0 && mid[0].offset_y < 4.0,
        "between: {}",
        mid[0].offset_y
    );
    assert_eq!(
        (mid[0].radius, mid[0].spread),
        (8.0, 2.0),
        "the new radius and spread at once"
    );
    let landed = look(&play, &b, 5, at(3000)).expect("a look").text_shadows;
    assert_eq!(
        landed,
        [text_shadow(
            white,
            8.0,
            4.0,
            2.0,
            Some(koke_ui::Blend::Normal)
        )]
    );
    play.settle(at(3000));
    assert!(!play.moves(window(1), at(3000)));
}

/// m8-plan 3.1: text shadows of another count or other blends change at once, as shadows do.
#[test]
fn text_shadows_of_another_count_or_blend_change_at_once() {
    let black = Color(0x0000_00FF);
    let one = vec![text_shadow(black, 3.0, 1.0, 0.0, None)];
    let two = vec![
        text_shadow(black, 3.0, 1.0, 0.0, None),
        text_shadow(RED, 0.0, 0.0, 1.0, None),
    ];
    let added = vec![text_shadow(RED, 3.0, 4.0, 0.0, Some(koke_ui::Blend::Add))];
    for (from, to) in [(&one, &two), (&one, &added)] {
        let mut play = Playback::default();
        let a = revision_of(&shadowed_label(from.clone(), spring()), 200);
        let b = revision_of(&shadowed_label(to.clone(), spring()), 200);
        play.published(window(1), Some(&a), at(0), ROOM);
        play.published(window(1), Some(&b), at(1000), ROOM);
        assert!(
            !play.moves(window(1), at(1000)),
            "{from:?} to {to:?}: at once"
        );
    }
}

/// m8-plan 3.1: `TEXT_SHADOW_MIX` mixes each text shadow's color toward `mix_to` (the text's
/// color and the shadows' radii stay), following the pointer on its node.
#[test]
fn a_text_shadow_mix_binding_mixes_the_shadows_colors() {
    let mut play = Playback::default();
    let black = Color(0x0000_00FF);
    let mut d = shadowed_label(
        vec![
            text_shadow(black, 3.0, 1.0, 0.0, None),
            text_shadow(GREEN, 8.0, 0.0, 0.0, None),
        ],
        Animation::None,
    )
    .decoration()
    .clone();
    d.root.children[0].children[0].bindings = vec![Binding {
        target: BindTarget::TextShadowMix,
        source: BindingSource::Pointer,
        component: InputComponent::X,
        stages: vec![Stage::Map {
            in0: -1.0,
            in1: 1.0,
            out0: 0.0,
            out1: 1.0,
        }],
        mix_to: Color(0xFFFF_FFFF),
        chase: Animation::None,
        spin_back: None,
    }];
    let r = revision_of(&Arc::new(Tree::new(d).expect("a tree")), 200);
    play.published(window(1), Some(&r), at(0), ROOM);
    let on = PointerState {
        hovered: vec![NodeId(5), NodeId(2), NodeId(1)],
        pressed: Vec::new(),
    };
    // The node's box is 0..40 across: its center 20 reads 0, a half mix.
    play.pointer(window(1), Some(UiPoint::new(20.0, 10.0)), &on, at(1000));
    let mixed = look(&play, &r, 5, at(1000)).expect("a look");
    assert_eq!(mixed.text_shadows[0].color, Color(0x8080_80FF));
    assert_eq!(mixed.text_shadows[1].color, Color(0x80FF_80FF));
    assert_eq!(
        (mixed.text_shadows[0].radius, mixed.text_shadows[1].radius),
        (3.0, 8.0)
    );
    assert_eq!(mixed.color, Color::WHITE, "the text's own color stays");
}
