// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (GR-02 of the GX-01 recheck, judgment-log 145.6): a decoration whose offset follows the
//! velocity of its window's move asks for frames while the move moves, and for none once the
//! move is held still past the velocity's window, though every loop reads the window's
//! position again (`follow_interactions`); the offset drawn is the velocity's, and 0 once
//! still.

use std::cell::RefCell;
use std::time::Duration;

use koke_policy::contract::ui::{
    UiBindTarget, UiBinding, UiDecoration, UiInputComponent, UiInteraction, UiMap, UiStage,
};
use koke_time::{Clock, MonoTime};
use koke_ui::{Animator, Look, NodeId};

use super::{Hosted, frame, hosted_window};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::presentation::{FrameId, Redraw};
use crate::app::ui::test_support::bar;
use crate::input::OutputId;
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::WindowId;

/// The velocity's window (`koke_ui::limits::VELOCITY_WINDOW`).
const STILL_AFTER: Duration = Duration::from_millis(100);

/// A 30 px bar (the title role) whose offset across follows its window's move's velocity
/// across, 1,000 px/s to 8 px.
fn dragged() -> UiDecoration {
    let mut d = bar(30);
    d.root.children[0].bindings = vec![UiBinding {
        target: UiBindTarget::OffsetX,
        source: UiInteraction::WindowDrag,
        component: UiInputComponent::VelocityX,
        stages: vec![UiStage::Map(UiMap {
            in0: 0.0,
            in1: 1000.0,
            out0: 0.0,
            out1: 8.0,
        })],
        mix_to: 0,
        chase: None,
        spin_back: None,
        spin_back_ms_per_degree: 0.0,
    }];
    d
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// The offset across window `id`'s decoration draws the bar at `t` (0: as declared).
fn bar_offset(hosted: &Hosted, id: WindowId, t: MonoTime) -> f64 {
    struct Probe<'a>(&'a dyn Animator, RefCell<Option<Look>>);
    impl Animator for Probe<'_> {
        fn look(&self, node: NodeId, target: &Look) -> Option<Look> {
            let drawn = self.0.look(node, target);
            if node == NodeId(2) {
                *self.1.borrow_mut() = Some(drawn.clone().unwrap_or_else(|| target.clone()));
            }
            drawn
        }
    }
    let drawn = hosted
        .fixture
        .state()
        .decoration_drawn(id, t)
        .expect("a tree's decoration");
    let Some(motion) = drawn.motion.as_ref() else {
        return 0.0;
    };
    let probe = Probe(motion, RefCell::new(None));
    let _scene = drawn.revision.scene_with(&probe);
    probe
        .1
        .into_inner()
        .map_or(0.0, |look| f64::from(look.offset.x))
}

/// Output `output` draws its frame for `t` and tells it as `redraw`: whether it asks for its
/// next frame (a submitted frame at the clock's next chance, an unchanged one at its next
/// refresh).
fn asks(hosted: &mut Hosted, output: OutputId, t: MonoTime, redraw: Redraw) -> bool {
    let state = hosted.fixture.state_mut();
    state.scene_at(output, t);
    state.take_redraw();
    state.output_redrawn(output, redraw);
    let asked = state.take_redraw();
    asked.animating.contains(&output) || asked.frame_callbacks.contains(&output)
}

/// The window's move moves it 50 px across in 10 ms and is then held: each loop reads the
/// same position. While the velocity's window holds the move, the decoration moves and its
/// output's frames ask for the next; from then on neither, the offset back at 0.
#[test]
fn a_held_move_asks_for_no_frame_once_its_velocity_is_still() {
    let (mut hosted, mut client, _toplevel, id) = hosted_window(dragged());
    let output = hosted.fixture.output_id();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    hosted.fixture.pointer_at(20.0, 10.0);
    hosted.fixture.button(BTN_LEFT, true);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let moved = after(start, Duration::from_millis(10));
    pin.set(moved);
    hosted.fixture.pointer_at(70.0, 10.0);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        frame(&hosted.fixture, id).origin().x(),
        50.0,
        "the move follows the pointer"
    );
    assert!(
        bar_offset(&hosted, id, moved) > 0.0,
        "the bar follows the move's velocity"
    );

    let mut frames = 0u64;
    for k in 1..=10u32 {
        let now = after(moved, Duration::from_millis(16) * k);
        pin.set(now);
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
        let still = now >= after(moved, STILL_AFTER);
        let state = hosted.fixture.state();
        assert_eq!(
            state.decoration_moves(id, now),
            !still,
            "held {} ms: moving while the move is in the window",
            16 * k
        );
        assert_eq!(state.decorations_animating(output), !still, "held {k}");
        for redraw in [Redraw::Unchanged, Redraw::Submitted(FrameId(frames))] {
            frames += 1;
            assert_eq!(
                asks(&mut hosted, output, now, redraw),
                !still,
                "held {} ms: a {redraw:?} frame asks for the next while it moves",
                16 * k
            );
        }
        if still {
            assert_eq!(bar_offset(&hosted, id, now), 0.0, "still: as declared");
        }
    }
}
