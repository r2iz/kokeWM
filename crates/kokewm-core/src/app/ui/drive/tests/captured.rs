// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (judgment-log 144.5): a shared window's Captured look as the decorations take it: set
//! like `moving` (no configure, no rebuild notice, the frame unchanged), a tree whose space
//! holds it switching its combination without a rebuild, and a turn in the loop's flush laid
//! out by the next run of the decorations without any input. The window is shared by a window
//! cast on fake streams; the app's clock is pinned on the test's thread (no sleep).

use std::time::Duration;

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};
use koke_pipewire::{Memory, VideoFormat, XRGB8888};
use koke_policy::contract::ui::{
    UiAnimation, UiAtom, UiDecoration, UiSpring, UiStateAtom, UiStateSpace,
};
use koke_policy::contract::{Command, UiPatch, UiSlotId};
use koke_render::EncodeDamage;
use koke_time::{Clock as _, MonoTime};
use koke_ui::StateAtom;

use super::{Hosted, declare, frame};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge;
use crate::app::ui::test_support::rebuilt_bar;
use crate::testkit::client::{ClientCapture, ClientToplevel, TestClient};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream};
use crate::testkit::fixture::Fixture;
use crate::wm::WindowId;

/// `ms` milliseconds after `t`.
fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// [`rebuilt_bar`] whose state space is the Captured state alone (no insets case reads it):
/// the bar shows in combination 0, while the window is not shared.
fn captured_bar(top: u32) -> UiDecoration {
    UiDecoration {
        space: Some(UiStateSpace {
            atoms: vec![UiAtom::State(UiStateAtom::Captured)],
        }),
        insets_cases: Vec::new(),
        ..rebuilt_bar(top)
    }
}

/// A host of `version` that declared `decoration`, and an SSD window of it whose opening
/// rebuild notice the host answered.
fn hosted(
    version: u32,
    decoration: UiDecoration,
) -> (Hosted, TestClient, ClientToplevel, WindowId) {
    let mut hosted = Hosted::speaking(Fixture::new().expect("a fixture"), version);
    hosted.send(vec![declare(1, 1, decoration)]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "one");
    let notices = hosted.notices();
    let [opening] = &notices[..] else {
        panic!("the opening notice: {notices:?}");
    };
    hosted.send(vec![Command::UiPatch(UiPatch {
        slot: UiSlotId(1),
        ops: Vec::new(),
        window: Some(bridge::policy_window(id)),
        revision: 1,
        rebuild_id: Some(opening.rebuild_id),
    })]);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(hosted.notices(), [], "answered");
    (hosted, client, toplevel, id)
}

/// The cast 7 of the fixture's only window (`GetWindows`' id), its node there now.
fn share(fixture: &mut Fixture) -> FakeStream {
    let windows = fixture.state().portal_windows();
    let [window] = &windows[..] else {
        panic!("one window: {windows:?}");
    };
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let (answer, reply) = Reply::channel();
    fixture.state_mut().start_cast(
        CastRequest {
            id: CastId::from_raw(7),
            source: CastSource::Window { id: window.id },
            cursor: CursorMode::Hidden,
        },
        answer,
    );
    let opened = streams.opened();
    let [stream] = &opened[..] else {
        panic!("a stream");
    };
    let offer = &stream.offers()[0];
    let format = VideoFormat {
        fourcc: XRGB8888,
        width: offer.width,
        height: offer.height,
        max_fps: (60, 1),
        memory: Memory::Memfd,
    };
    stream.ready(42);
    stream.negotiate(format, 4);
    fixture.state_mut().dispatch_casts();
    assert!(
        reply.wait_blocking(Duration::from_secs(5)).is_ok(),
        "started"
    );
    stream.clone()
}

/// The combination window `id`'s shown revision shows.
fn combination(fixture: &Fixture, id: WindowId) -> u8 {
    fixture
        .state()
        .decoration_revision(id)
        .expect("a revision")
        .combination()
}

fn captured(fixture: &Fixture, id: WindowId) -> bool {
    fixture
        .state()
        .decoration_atoms(id)
        .expect("mapped")
        .contains(StateAtom::Captured)
}

/// Judgment-log 144.5: the look turns on and off like `moving`, an atom no configure carries:
/// the window gets no configure, its frame stays, and a host whose slot rebuilds the window on
/// its title and its focus hears nothing (the Captured state is never a rebuild input: J-11600).
#[test]
fn a_captured_flip_sends_no_configure_and_no_ui_state_notice() {
    let (mut hosted, mut client, toplevel, id) = hosted(3, rebuilt_bar(30));
    let configures = client.configures(toplevel).len();
    let before = frame(&hosted.fixture, id);
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _stream = share(&mut hosted.fixture);
    for (ms, on) in [(1000, true), (2000, true), (5000, false)] {
        pin.set(after(t0, ms));
        if ms == 2000 {
            hosted.fixture.state_mut().stop_cast(CastId::from_raw(7));
        }
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
        hosted.fixture.settle(&mut [&mut client]).expect("laid out");
        assert_eq!(hosted.notices(), [], "{ms} ms: no notice");
        assert_eq!(
            client.configures(toplevel).len(),
            configures,
            "{ms} ms: no configure"
        );
        assert_eq!(frame(&hosted.fixture, id), before, "{ms} ms: the frame");
        assert_eq!(captured(&hosted.fixture, id), on, "{ms} ms");
    }
}

/// Judgment-log 144.5 with 144.4: under a host of the fifth stage whose tree's space holds the
/// Captured state, the shared window shows the other combination once the look is on, with no
/// rebuild notice and no configure; the UI fills' state word stays the same (stage 3's atoms
/// alone: J-11596).
#[test]
fn a_captured_window_switches_its_combination_without_a_rebuild() {
    let (mut hosted, mut client, toplevel, id) = hosted(5, captured_bar(30));
    assert_eq!(combination(&hosted.fixture, id), 0);
    let fill_word = hosted
        .fixture
        .state()
        .decoration_revision(id)
        .expect("a revision")
        .states()
        .fill_bits();
    let configures = client.configures(toplevel).len();
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _stream = share(&mut hosted.fixture);
    pin.set(after(t0, 1000));
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    hosted.fixture.settle(&mut [&mut client]).expect("laid out");
    assert_eq!(
        combination(&hosted.fixture, id),
        1,
        "the shared combination"
    );
    let revision = hosted
        .fixture
        .state()
        .decoration_revision(id)
        .expect("a revision");
    assert!(revision.states().contains(StateAtom::Captured));
    assert_eq!(revision.states().fill_bits(), fill_word, "the fill word");
    assert_eq!(hosted.notices(), [], "no rebuild notice");
    assert_eq!(
        client.configures(toplevel).len(),
        configures,
        "no configure"
    );
}

/// Judgment-log 144.5 (Codex F12): the look turns off in the loop's flush, after that loop's
/// decorations ran: the state says the decorations are behind (the backends wake the loop
/// again, as for the capture indicator's badge), and the next run of the decorations lays the
/// window out without the look, with no input in between.
#[test]
fn the_last_turn_off_is_laid_out_without_another_input() {
    let (mut hosted, mut client, _toplevel, id) = hosted(5, captured_bar(30));
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let _stream = share(&mut hosted.fixture);
    pin.set(after(t0, 1000));
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    hosted.fixture.settle(&mut [&mut client]).expect("laid out");
    assert_eq!(combination(&hosted.fixture, id), 1);
    assert!(!hosted.fixture.state().decorations_behind());
    pin.set(after(t0, 2000));
    hosted.fixture.state_mut().stop_cast(CastId::from_raw(7));
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert!(!hosted.fixture.state().decorations_behind(), "held");

    pin.set(after(t0, 5000));
    hosted.fixture.state_mut().refresh_published();
    assert!(!captured(&hosted.fixture, id), "off");
    assert!(
        hosted.fixture.state().decorations_behind(),
        "the loop owner is told that the decorations are behind"
    );
    assert_eq!(combination(&hosted.fixture, id), 1, "not laid out yet");

    hosted
        .fixture
        .state_mut()
        .run_decorations_with(&koke_ui::FixedAdvance::default());
    assert!(!hosted.fixture.state().decorations_behind());
    assert_eq!(
        combination(&hosted.fixture, id),
        0,
        "laid out without the look"
    );
}

/// Claude's review of the step (7): a turn that changes no atom (the window did not wear the
/// look) leaves the decorations as they ran: the loop owner is not told they are behind; one
/// that changes it is.
#[test]
fn a_turn_that_changes_nothing_leaves_the_decorations_not_behind() {
    let (mut hosted, _client, _toplevel, id) = hosted(5, captured_bar(30));
    assert!(!hosted.fixture.state().decorations_behind());
    hosted.fixture.state_mut().decoration_captured(id, false);
    assert!(
        !hosted.fixture.state().decorations_behind(),
        "it did not wear the look"
    );
    hosted.fixture.state_mut().decoration_captured(id, true);
    assert!(
        hosted.fixture.state().decorations_behind(),
        "it wears it now"
    );
}

/// Asks `lister` for a frame of `capture` of `size`: the offscreen jobs the loop then makes
/// (each drawn whole by `drawer` and completed), before the frame goes.
fn jobs_for_a_frame(
    hosted: &mut Hosted,
    (client, lister): (&mut TestClient, &mut TestClient),
    drawer: &mut FakeCaptureDrawer,
    capture: ClientCapture,
    (w, h): (u32, u32),
) -> usize {
    let frame = lister
        .capture_frame(capture, w as i32, h as i32)
        .expect("a frame");
    hosted
        .fixture
        .settle(&mut [client, lister])
        .expect("settled");
    let jobs = hosted
        .fixture
        .state_mut()
        .offscreen_captures(&mut |_, _, _| false);
    let made = jobs.len();
    for job in jobs {
        drawer.frame(EncodeDamage::Full);
        drawer.draw(job.captures);
    }
    drawer.complete();
    hosted
        .fixture
        .settle(&mut [client, lister])
        .expect("settled");
    lister.destroy_capture_frame(frame);
    made
}

/// Codex's review of the step (3; J-11571, the most seen of Claude's carried items): a share of
/// a window's frame follows its decoration's motion (a sprung fill after a new revision) with
/// nothing else changing and no output drawing: a job at every loop while it moves, the capture
/// engine running again a capture interval later, and one more when it came to rest; then none.
#[test]
fn a_frame_share_follows_its_decorations_motion_until_it_rests() {
    let quick = |fill| {
        let mut d = super::sprung(fill);
        d.root.children[0].animation = Some(UiAnimation::Spring(UiSpring {
            response: 0.1,
            damping_fraction: 1.0,
        }));
        d
    };
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let (mut hosted, mut client, _toplevel, _id) = super::hosted_window(quick(0xFF00_00FF));
    let mut lister = hosted.fixture.connect().expect("a lister");
    lister.bind_toplevel_list().expect("the toplevel list");
    hosted
        .fixture
        .settle(&mut [&mut client, &mut lister])
        .expect("settled");
    let capture = lister.capture_foreign_toplevel(0).expect("a session");
    hosted
        .fixture
        .settle(&mut [&mut client, &mut lister])
        .expect("settled");
    let size = (lister.capture_constraints(capture))
        .and_then(|c| c.size)
        .expect("the frame's size");
    let mut drawer = FakeCaptureDrawer::new();
    let mut jobs = |hosted: &mut Hosted, client: &mut TestClient, lister: &mut TestClient| {
        jobs_for_a_frame(hosted, (client, lister), &mut drawer, capture, size)
    };
    assert_eq!(jobs(&mut hosted, &mut client, &mut lister), 1, "the first");
    assert_eq!(
        jobs(&mut hosted, &mut client, &mut lister),
        0,
        "nothing changed"
    );

    hosted.send(vec![declare(1, 2, quick(0x0000_FFFF))]);
    hosted
        .fixture
        .settle(&mut [&mut client, &mut lister])
        .expect("published");
    assert_eq!(
        jobs(&mut hosted, &mut client, &mut lister),
        1,
        "the new revision"
    );
    let moving = after(t0, 20);
    pin.set(moving);
    assert_eq!(
        jobs(&mut hosted, &mut client, &mut lister),
        1,
        "moving: drawn again with nothing else changed"
    );
    let deadline = hosted.fixture.state().capture_deadline();
    assert!(
        deadline.is_some_and(|d| d <= after(t0, 37)),
        "the engine runs again a capture interval later: {deadline:?}"
    );

    pin.set(after(t0, 900));
    assert_eq!(
        jobs(&mut hosted, &mut client, &mut lister),
        1,
        "came to rest: its last look"
    );
    assert_eq!(jobs(&mut hosted, &mut client, &mut lister), 0, "at rest");
}

/// Codex's review of the fixup's plan (F13): a moving decoration redraws only its own window's
/// shares: another window's session, shared at the same time, is not drawn again while it
/// moves (the capture engine's other captures have nothing new).
#[test]
fn a_moving_decoration_redraws_only_its_own_windows_shares() {
    use crate::testkit::client::{DecorationMode, ShmContents};

    let quick = |fill| {
        let mut d = super::sprung(fill);
        d.root.children[0].animation = Some(UiAnimation::Spring(UiSpring {
            response: 0.1,
            damping_fraction: 1.0,
        }));
        d
    };
    let t0 = MonotonicClock.now();
    let pin = Pin::at(t0);
    let (mut hosted, mut client, _toplevel, _id) = super::hosted_window(quick(0xFF00_00FF));
    let csd = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(csd, Some(DecorationMode::Client))
        .expect("client-side");
    client.commit(csd).expect("the initial commit");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    hosted.place_next(200.0, 0.0);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            csd,
            ShmContents::White {
                width: 64,
                height: 48,
            },
        )
        .expect("mapped");
    let mut lister = hosted.fixture.connect().expect("a lister");
    lister.bind_toplevel_list().expect("the toplevel list");
    hosted
        .fixture
        .settle(&mut [&mut client, &mut lister])
        .expect("settled");
    let shares: Vec<(ClientCapture, (u32, u32))> = (0..2)
        .map(|index| {
            let capture = lister.capture_foreign_toplevel(index).expect("a session");
            hosted
                .fixture
                .settle(&mut [&mut client, &mut lister])
                .expect("settled");
            let size = (lister.capture_constraints(capture))
                .and_then(|c| c.size)
                .expect("a size");
            (capture, size)
        })
        .collect();
    let mut drawer = FakeCaptureDrawer::new();
    // Whether each job of a frame asked of every share is a share of a window's frame.
    let mut framed = |hosted: &mut Hosted, client: &mut TestClient, lister: &mut TestClient| {
        let frames: Vec<_> = (shares.iter())
            .map(|&(capture, (w, h))| {
                lister
                    .capture_frame(capture, w as i32, h as i32)
                    .expect("a frame")
            })
            .collect();
        hosted
            .fixture
            .settle(&mut [client, lister])
            .expect("settled");
        let jobs = hosted
            .fixture
            .state_mut()
            .offscreen_captures(&mut |_, _, _| false);
        let framed: Vec<bool> = jobs.iter().map(|job| job.frame.is_some()).collect();
        for job in jobs {
            drawer.frame(EncodeDamage::Full);
            drawer.draw(job.captures);
        }
        drawer.complete();
        hosted
            .fixture
            .settle(&mut [client, lister])
            .expect("settled");
        for frame in frames {
            lister.destroy_capture_frame(frame);
        }
        let mut framed = framed;
        framed.sort_unstable();
        framed
    };
    assert_eq!(
        framed(&mut hosted, &mut client, &mut lister),
        [false, true],
        "the first of each"
    );
    hosted.send(vec![declare(1, 2, quick(0x0000_FFFF))]);
    hosted
        .fixture
        .settle(&mut [&mut client, &mut lister])
        .expect("published");
    assert_eq!(
        framed(&mut hosted, &mut client, &mut lister).len(),
        2,
        "a new revision shows: what the outputs show changed"
    );
    pin.set(after(t0, 20));
    assert_eq!(
        framed(&mut hosted, &mut client, &mut lister),
        [true],
        "moving: the frame's share alone"
    );
}
