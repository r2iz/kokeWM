// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (the GX-01 recheck's GR-01 and GR-03, judgment-log 145.6): the outputs a decoration's
//! motion asks for frames. One whose frames draw the window turned (wrot) asks, though the
//! window's rest does not reach it (appendix A 146 (14)(a)); one that does not draw it asks
//! for none. While the session is locked no output draws a window, and none asks; unlocked in
//! the motion, the output asks again.

use std::collections::BTreeSet;
use std::f64::consts::FRAC_PI_4;
use std::time::Duration;

use koke_time::{Clock, MonoTime};

use super::{Hosted, declare, hosted_window, sprung};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::presentation::{FrameId, Redraw};
use crate::input::OutputId;
use crate::testkit::fixture::Fixture;

const RED: u32 = 0xFF00_00FF;
const BLUE: u32 = 0x0000_FFFF;

fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// Output `output` draws its frame for `t` and submits it as frame `frame`: how many windows
/// it drew, and whether it asks for its next frame.
fn submitted(hosted: &mut Hosted, output: OutputId, t: MonoTime, frame: u64) -> (usize, bool) {
    let state = hosted.fixture.state_mut();
    let drawn = state.scene_at(output, t).windows.len();
    state.take_redraw();
    state.output_redrawn(output, Redraw::Submitted(FrameId(frame)));
    (drawn, state.take_redraw().animating.contains(&output))
}

/// A sprung bar's window whose frame ends 4 px left of the right output, turned an eighth or
/// not: the right output's frame draws it turned, and then asks for the frames of its
/// decoration's motion as the left output does; not turned, it draws no window and asks for
/// none.
#[test]
fn a_turned_windows_decoration_motion_asks_the_output_that_draws_it() {
    for turned in [false, true] {
        let mut hosted = Hosted::on(Fixture::two_outputs().expect("a fixture"));
        hosted.send(vec![declare(1, 1, sprung(RED))]);
        let mut client = hosted.fixture.connect().expect("a client");
        let (_toplevel, id) = hosted.map_ssd_at(&mut client, "t", (1280.0 - 4.0 - 64.0, 100.0));
        let [left, right] = hosted.fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        assert_eq!(
            hosted
                .fixture
                .state()
                .outputs_drawing(id)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([left]),
            "it rests on the left output alone"
        );
        if turned {
            hosted
                .fixture
                .state_mut()
                .fx_mut()
                .set_rotation(id, FRAC_PI_4);
        }
        let start = MonotonicClock.now();
        let _pin = Pin::at(start);
        assert_eq!(
            submitted(&mut hosted, right, start, 1),
            (usize::from(turned), false),
            "turned {turned}: the right output's frame, the decoration at rest"
        );

        hosted.send(vec![declare(1, 2, sprung(BLUE))]);
        let state = hosted.fixture.state();
        assert!(state.decoration_moves(id, start), "it moves");
        assert_eq!(
            [left, right].map(|o| state.decorations_animating(o)),
            [true, turned],
            "turned {turned}: the outputs that draw it ask"
        );
        assert_eq!(
            submitted(&mut hosted, right, after(start, 16), 2),
            (usize::from(turned), turned),
            "turned {turned}: the right output's frame in the motion"
        );
    }
}

/// A sprung bar's window in its decoration's motion, and then the session locked (asked: the
/// desktop is hidden at once): the motion goes on behind the lock and asks for no frame; the
/// lock's frame draws no window and asks for none. Unlocked in the motion, it asks again.
#[test]
fn a_locked_session_asks_no_frame_for_a_decorations_motion() {
    let (mut hosted, _client, _toplevel, id) = hosted_window(sprung(RED));
    let output = hosted.fixture.output_id();
    let start = MonotonicClock.now();
    let _pin = Pin::at(start);
    hosted.send(vec![declare(1, 2, sprung(BLUE))]);
    assert!(
        hosted.fixture.state().decorations_animating(output),
        "it moves"
    );

    let mut locker = hosted.fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    hosted.fixture.roundtrip(&mut locker).expect("a roundtrip");
    let state = hosted.fixture.state();
    assert!(
        state.decoration_moves(id, start),
        "it moves behind the lock"
    );
    assert!(
        !state.decorations_animating(output),
        "locked: no frame asked for it"
    );
    assert_eq!(
        submitted(&mut hosted, output, start, 1),
        (0, false),
        "the lock's frame draws no window and asks for none"
    );

    let surface = locker.lock_surface("fixture-1").expect("a lock surface");
    hosted.fixture.roundtrip(&mut locker).expect("a roundtrip");
    locker
        .ack_lock_surface_and_attach(surface)
        .expect("a drawn lock surface");
    hosted.fixture.roundtrip(&mut locker).expect("a roundtrip");
    let state = hosted.fixture.state_mut();
    assert!(state.scene_lock(output).is_some(), "a locked scene");
    state.lock_frame_shown(output);
    hosted.fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());
    locker.unlock_session().expect("an unlock");
    hosted.fixture.roundtrip(&mut locker).expect("a roundtrip");
    let state = hosted.fixture.state();
    assert!(state.decoration_moves(id, start), "still in the motion");
    assert!(
        state.decorations_animating(output),
        "unlocked: its frames are asked for again"
    );
}
