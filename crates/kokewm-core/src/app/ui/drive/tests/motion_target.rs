// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (GR-04 of the GX-01 recheck, judgment-log 145.6): whether a frame that drew a decoration's
//! motion asks for its output's next frame is judged at the frame's target, where the frame
//! sampled the motion, not when it is told drawn: a late frame drawn for a time before the
//! motion's end and told drawn after it asks for the frame of the end; a frame drawn for a
//! time past the end, told drawn before it, asks for none.

use std::time::Duration;

use koke_policy::contract::ui::{UiAnimation, UiDecoration, UiFill, UiStyle};
use koke_policy::contract::{AnimationSpec, Effect};
use koke_time::{Clock, MonoTime};
use koke_ui::{Color, Fill, NodeId, Paint, Part, UiScene};

use super::{Hosted, declare, hosted_window};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::presentation::{FrameId, Redraw};
use crate::app::ui::test_support::bar;
use crate::input::OutputId;
use crate::wm::WindowId;

const RED: u32 = 0xFF00_00FF;
const BLUE: u32 = 0x0000_FFFF;
/// How long the bar's fill moves.
const MOTION: Duration = Duration::from_millis(1000);

/// A 30 px bar whose fill is `fill`, moving linearly over [`MOTION`].
fn timed(fill: u32) -> UiDecoration {
    let mut d = bar(30);
    let node = &mut d.root.children[0];
    node.animation = Some(UiAnimation::Timed(AnimationSpec {
        effect: Effect::Unspecified,
        duration_ms: u32::try_from(MOTION.as_millis()).expect("a duration"),
        curve: None,
        params: None,
        user_effect: None,
    }));
    node.style = Some(UiStyle {
        fill: Some(UiFill::Solid(fill)),
        ..node.style.clone().unwrap_or_default()
    });
    d
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

fn fill_of(scene: &UiScene) -> Paint {
    scene
        .items()
        .iter()
        .find(|i| i.node == NodeId(2) && i.part == Part::Fill)
        .expect("the bar's fill")
        .paint
        .clone()
}

/// The bar's fill as window `id`'s decoration is drawn at `t`.
fn bar_fill(hosted: &Hosted, id: WindowId, t: MonoTime) -> Paint {
    let drawn = hosted
        .fixture
        .state()
        .decoration_drawn(id, t)
        .expect("drawn");
    match &drawn.motion {
        Some(motion) => fill_of(&drawn.revision.scene_with(motion)),
        None => fill_of(drawn.revision.scene()),
    }
}

/// Output `output` draws its frame for `target` and submits it, told drawn at `told` (the
/// clock pinned there): whether the frame asks for the output's next one.
fn submitted(
    hosted: &mut Hosted,
    pin: &Pin,
    output: OutputId,
    target: MonoTime,
    told: MonoTime,
) -> bool {
    let state = hosted.fixture.state_mut();
    state.scene_at(output, target);
    state.take_redraw();
    pin.set(told);
    let frame = FrameId(target.since_origin().as_nanos() as u64);
    state.output_redrawn(output, Redraw::Submitted(frame));
    state.take_redraw().animating.contains(&output)
}

/// The bar's fill moves from red to blue over [`MOTION`], from the time returned (the clock
/// pinned there).
fn moving() -> (Hosted, Pin, OutputId, WindowId, MonoTime) {
    let (mut hosted, _client, _toplevel, id) = hosted_window(timed(RED));
    let output = hosted.fixture.output_id();
    let start = MonotonicClock.now();
    let pin = Pin::at(start);
    hosted.send(vec![declare(1, 2, timed(BLUE))]);
    let state = hosted.fixture.state();
    assert!(
        state.decoration_moves(id, after(start, MOTION / 2)),
        "it moves"
    );
    assert!(
        !state.decoration_moves(id, ended(start)),
        "it ends after {MOTION:?}"
    );
    (hosted, pin, output, id, start)
}

/// Just past the end of the motion from `start`.
fn ended(start: MonoTime) -> MonoTime {
    after(start, MOTION + Duration::from_millis(1))
}

/// A late frame: drawn for the motion's middle and told drawn past its end, it asks for the
/// frame that draws the end; that frame asks for none.
#[test]
fn a_late_frame_of_a_decorations_motion_asks_for_the_frame_of_its_end() {
    let (mut hosted, pin, output, id, start) = moving();
    let middle = after(start, MOTION / 2);
    let blue = Paint::Fill(Fill::Solid(Color(BLUE)));
    assert_ne!(bar_fill(&hosted, id, middle), blue, "drawn on its way");
    assert_eq!(bar_fill(&hosted, id, ended(start)), blue);

    let late = after(ended(start), Duration::from_millis(100));
    assert!(
        submitted(&mut hosted, &pin, output, middle, late),
        "the frame of its middle asks for the next"
    );
    assert!(
        !submitted(&mut hosted, &pin, output, after(late, MOTION / 60), late),
        "the frame of its end asks for none"
    );
}

/// A frame drawn for a time past the motion's end, told drawn before the end, drew the end:
/// it asks for no other.
#[test]
fn a_frame_drawn_past_a_decorations_motions_end_asks_for_no_other() {
    let (mut hosted, pin, output, _id, start) = moving();
    let told = after(start, MOTION - Duration::from_millis(5));
    assert!(
        !submitted(
            &mut hosted,
            &pin,
            output,
            after(ended(start), Duration::from_millis(10)),
            told
        ),
        "it drew the end"
    );
}
