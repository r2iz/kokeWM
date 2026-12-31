// SPDX-License-Identifier: GPL-3.0-or-later
//! VRR's pacing in the TTY loop (m5a-plan V4): once a flip applied VRR, the head's clock
//! paces at a variable refresh and its frames are told at one; while its cursor is
//! throttled a cursor-only update waits for the content's next frame, at most the longest
//! interval of the range after the last flip (`[vrr] cursor_max_interval_ms` shortens it); a
//! desk under `always` whose content stands still moves its cursor at once. VRR is asked
//! through the head's mode (`kokectl output DP-2 vrr always|off`), and what drives it
//! (`VrrDrive`: whether the content requests VRR, and the mode) the VRR policy (m5a-plan V3)
//! tells at every iteration (J-2037's handoff, T2). The flips that change the VRR applied cut
//! the head's estimate (m5a-tables V-E9).

use std::time::Duration;

use koke_geom::Point;
use koke_gpu::testing::GpuSlot;
use koke_ipc::{Request, Response, reply};
use koke_timing::Grid;

use super::vrr::vrr_mode;
use super::{LIMITS, MODE, Session, test_head};
use crate::app::clock::MonotonicClock;
use crate::app::ipc::answer;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeSource};
use crate::config::{Config, VrrConfig};
use crate::input::InputEvent;
use crate::output::vrr::VrrMode;
use crate::testkit::client::{ClientToplevel, FeedbackEvent, ShmContents, TestClient};
use koke_time::Clock as _;

/// VRR's fastest in the 60 Hz mode: the mode's refresh.
const SHORTEST: Duration = Duration::from_nanos(16_666_666);

/// The head of the sessions, vrr_capable with a range of `min_hz`-160 Hz, at 60 Hz.
fn vrr_head(min_hz: u16) -> HeadFacts {
    let mut facts = test_head(MODE).with_vrr_capable(Some(true));
    facts.vrr_range = Ok(Some(VrrRange {
        min_hz,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    }));
    facts
}

impl Session {
    /// Puts the one head's VRR mode at `always` (`on`) or `off` and iterates until a flip
    /// applied it and no flip is pending.
    fn apply_vrr(&mut self, on: bool) {
        let mode = if on { VrrMode::Always } else { VrrMode::Off };
        self.app
            .change_output(&vrr_mode(mode))
            .expect("the mode changed");
        self.until_app("a flip applies VRR", |s| {
            s.head().output.presenter_mut().vrr().applied == Some(on) && !s.flip_pending()
        });
    }

    /// Moves the pointer onto the one head's output, at `x`.
    fn move_pointer(&mut self, x: f64) {
        let output = self.head().id;
        self.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, 100.0),
            time_us: 1_000,
        });
    }
}

/// m5a-plan 3 の 19 and 4.13: a flip that applied VRR makes the head's clock pace at a
/// variable refresh (the shortest interval of the range in the mode), and its frames are
/// told so: a client of wp_presentation version 2 gets that interval as the refresh. The
/// flip that lets VRR go brings the fixed grid back.
#[test]
fn applied_vrr_paces_the_head_and_tells_its_frames_at_a_variable_refresh() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head(48)]);
    s.first_frame();
    let mut client = s.connect();
    client.bind_presentation(2).expect("version 2");
    let toplevel = s.map_window(&mut client);
    assert!(matches!(s.head().clock.grid(), Grid::Fixed { .. }));

    s.apply_vrr(true);
    assert!(
        matches!(
            s.head().clock.grid(),
            Grid::Variable {
                shortest: SHORTEST,
                ..
            }
        ),
        "{:?}",
        s.head().clock.grid()
    );
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(&mut client, "the commit is presented", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    match client.feedback_event(feedback) {
        Some(FeedbackEvent::Presented(presented)) => assert_eq!(presented.refresh, SHORTEST),
        other => panic!("{other:?}"),
    }

    s.apply_vrr(false);
    assert!(matches!(s.head().clock.grid(), Grid::Fixed { .. }));
    s.end();
}

/// m5a-plan 2.1 の 7 and m5a-tables 4.5: while the content requests VRR (a fullscreen
/// window, which the policy tells the head), a cursor-only update waits: no frame is queued
/// for it until its wait after the last flip (the longest interval of a range down to 4 Hz,
/// 250 ms, shortened to 150 ms by the configuration's `[vrr] cursor_max_interval_ms`), and
/// then one is.
#[test]
fn a_throttled_cursor_waits_until_its_longest_wait_after_the_last_flip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head(4)]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    client.set_fullscreen(toplevel).expect("a request");
    s.until(
        &mut client,
        "the toplevel is configured fullscreen",
        |_, c| c.last_configure(toplevel).is_some_and(|c| c.fullscreen),
    );
    let (width, height) = MODE;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the fullscreen buffer");
    s.settle(&mut client);
    assert_eq!(
        s.app.runtime.state().txn_deadline(),
        None,
        "no arrangement waits for the client: its end would draw a frame"
    );
    s.app.runtime.state_mut().use_config(Config {
        vrr: VrrConfig {
            cursor_max_interval: Some(Duration::from_millis(150)),
            ..VrrConfig::default()
        },
        ..Config::default()
    });
    s.apply_vrr(true);
    s.settle(&mut client);
    let flipped = MonotonicClock.now();
    let queued = s.queued();

    s.move_pointer(10.0);
    s.iterate(None);
    assert!(s.head().clock.holds_cursor(), "the cursor waits");
    assert_eq!(s.queued(), queued, "no frame for the cursor alone");
    let wait = s.head().timer.expect("the wait's end");
    assert!(
        wait <= flipped
            .checked_add(Duration::from_millis(150))
            .expect("a time"),
        "the wait is at most 150 ms after the last flip"
    );

    s.until_app("the cursor's frame", |s| s.queued() > queued);
    assert!(MonotonicClock.now() >= wait, "not before the wait's end");
    assert!(!s.head().clock.holds_cursor());
    s.until_app("the cursor's frame is flipped", |s| !s.flip_pending());
    s.end();
}

/// J-2037 (T2): the configuration's `[vrr] cursor_max_interval_ms` reaches the heads at the
/// start and when a reload changes it.
#[test]
fn the_configured_cursor_wait_reaches_the_heads() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head(4)]);
    s.first_frame();
    assert_eq!(s.app.heads.cursor_max_interval(), None);
    let config = |ms: Option<u64>| Config {
        vrr: VrrConfig {
            cursor_max_interval: ms.map(Duration::from_millis),
            ..VrrConfig::default()
        },
        ..Config::default()
    };
    s.app.runtime.state_mut().use_config(config(Some(20)));
    s.iterate(None);
    assert_eq!(
        s.app.heads.cursor_max_interval(),
        Some(Duration::from_millis(20))
    );
    s.app.runtime.state_mut().use_config(config(None));
    s.iterate(None);
    assert_eq!(s.app.heads.cursor_max_interval(), None);
    s.end();
}

/// m5a-tables 4.5's last row: on a desk under `always` whose content has stood still for a
/// second, the cursor is not throttled: it moves at once, also right after the flip of its
/// last move (a throttled cursor would wait for the longest interval after it). Nothing but
/// the head's mode and its content tells it (the VRR policy's drive: no content asks for
/// VRR on an empty desk; J-2037).
#[test]
fn a_still_desk_under_always_moves_the_cursor_at_once() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head(4)]);
    s.first_frame();
    s.apply_vrr(true);
    s.run_for(Duration::from_millis(1100));
    for x in [10.0, 20.0] {
        let queued = s.queued();
        s.move_pointer(x);
        s.iterate(None);
        assert!(!s.head().clock.holds_cursor(), "at {x}");
        assert!(s.queued() > queued, "the cursor's frame is queued at once");
        s.until_app("the cursor's frame is flipped", |s| !s.flip_pending());
    }
    s.end();
}

/// The start reasons `kokectl debug frames` tells of the one head's frames, oldest first.
fn start_reasons(s: &mut Session) -> Vec<String> {
    let frames: reply::Frames = match answer(&mut s.app, Request::DebugFrames) {
        Response::Ok(payload) => reply::decode(payload).expect("frames"),
        other => panic!("{other:?}"),
    };
    frames.outputs[0]
        .frames
        .iter()
        .filter_map(|f| f.start.as_ref().map(|start| start.reason.clone()))
        .collect()
}

/// A new buffer of `toplevel`, its frame queued and flipped, the head idle.
fn commit_and_flip(s: &mut Session, client: &mut TestClient, toplevel: ClientToplevel) {
    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(client, "the commit's frame is queued", |s, _| {
        s.queued() > queued
    });
    s.settle(client);
}

/// m5a-tables V-E9 (J-2187): the flips that change the VRR applied cut the head's estimate
/// (`RenderEstimate::cut(VrrChanged)`, ADR-006's M5a addendum, 8). Once warm, a client's
/// frames are not started for a cold estimate; while VRR is applied they start at once
/// (`vrr`), the estimate warm again by their number; the first after the flip that lets VRR
/// go starts at once, cold: that flip cut the window. The clock paces at the variable
/// refresh from the flip that applied VRR, at the mode's from the one that let it go.
#[test]
fn the_flips_that_change_the_vrr_applied_cut_the_heads_estimate() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head(48)]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    for _ in 0..45 {
        commit_and_flip(&mut s, &mut client, toplevel);
    }
    let warm = start_reasons(&mut s);
    assert!(
        warm.last().is_some_and(|reason| reason != "cold"),
        "the premise: the estimate is warm (its frames start as planned, or at once when the \
         plan is not later): {warm:?}"
    );

    s.apply_vrr(true);
    assert!(matches!(s.head().clock.grid(), Grid::Variable { .. }));
    for _ in 0..45 {
        commit_and_flip(&mut s, &mut client, toplevel);
    }
    assert_eq!(
        start_reasons(&mut s).last().map(String::as_str),
        Some("vrr")
    );

    s.apply_vrr(false);
    assert!(matches!(s.head().clock.grid(), Grid::Fixed { .. }));
    commit_and_flip(&mut s, &mut client, toplevel);
    assert_eq!(
        start_reasons(&mut s).last().map(String::as_str),
        Some("cold"),
        "the estimate's window was cut at the flip"
    );
    s.end();
}
