// SPDX-License-Identifier: GPL-3.0-or-later
//! The session lock against the headless fixture (m2-plan 3.7, D3): `locked` once the lit
//! outputs showed the lock, the cover, the keyboard and the pointer while locked, the
//! policy's focus applied at the unlock, the lock client's death, and the VT round trip.
//! The tests stand in for the backend's loop: they build each output's lock scene and say
//! when its frame reached the screen.

use std::collections::BTreeSet;
use std::os::unix::net::UnixStream;

use koke_geom::Point;
use koke_policy::contract::{Event, SessionEvent};
use koke_time::Clock;
use smithay::backend::renderer::element::Element;
use smithay::input::pointer::CursorImageStatus;

use crate::app::census_keys::DRAGS;
use crate::app::client::ClientCaps;
use crate::app::clock::MonotonicClock;
use crate::app::focus::FocusTarget;
use crate::app::policy::bridge::Effect;
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneCursor};
use crate::input::OutputId;
use crate::testkit::client::{
    ClientLockSurface, ClientSurface, ClientToplevel, PopupParent, PopupSpec, SeatEvent,
    ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    BTN_LEFT, KEY_A, KEY_E, KEY_ENTER, KEY_F1, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_Q,
};
use crate::testkit::recording::RecordingRenderer;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The wl_output names of the fixture's outputs, left to right.
const LEFT: &str = "fixture-1";
const RIGHT: &str = "fixture-2";
/// Where nothing is, on the left output.
const NOWHERE: (f64, f64) = (600.0, 400.0);

fn outputs(fixture: &Fixture) -> [OutputId; 2] {
    let ids = fixture.output_ids();
    [ids[0], ids[1]]
}

/// Asks to lock with `locker` and gives it a lock surface on each output named, drawn.
fn lock_with(
    fixture: &mut Fixture,
    locker: &mut TestClient,
    on: &[&str],
) -> Vec<ClientLockSurface> {
    locker.lock_session().expect("a lock");
    fixture.roundtrip(locker).expect("a roundtrip");
    let surfaces: Vec<ClientLockSurface> = on
        .iter()
        .map(|name| locker.lock_surface(name).expect("a lock surface"))
        .collect();
    fixture.roundtrip(locker).expect("a roundtrip");
    for &surface in &surfaces {
        locker
            .ack_lock_surface_and_attach(surface)
            .expect("a drawn lock surface");
    }
    fixture.roundtrip(locker).expect("a roundtrip");
    surfaces
}

/// What the backend's loop does for each output: builds its lock scene and, the frame
/// having reached the screen, says so.
fn show_frames(fixture: &mut Fixture, outputs: &[OutputId]) {
    for &id in outputs {
        assert!(
            fixture.state_mut().scene_lock(id).is_some(),
            "a locked scene"
        );
        fixture.state_mut().lock_frame_shown(id);
    }
}

/// Shows the lock on every output, as the backend's next frames do, and waits until
/// `locker` is told it locked.
fn hold(fixture: &mut Fixture, locker: &mut TestClient) {
    let ids = fixture.output_ids();
    show_frames(fixture, &ids);
    fixture.roundtrip(locker).expect("a roundtrip");
    assert!(locker.is_locked());
}

/// A fixture with two outputs, a client with one window (focused, at the origin) and a lock
/// client.
fn locked_desktop() -> (Fixture, TestClient, ClientToplevel, TestClient) {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let locker = fixture.connect().expect("a lock client");
    (fixture, client, toplevel, locker)
}

fn keyboard_events(events: &[SeatEvent]) -> Vec<SeatEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                SeatEvent::KeyboardEnter { .. } | SeatEvent::KeyboardLeave { .. }
            )
        })
        .cloned()
        .collect()
}

fn the_window(fixture: &Fixture) -> WindowId {
    fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("a window")
}

/// m2-plan 3.7: the client is told it locked only once every lit output drew the lock: its
/// lock surface on one, the cover on the other.
#[test]
fn locked_is_sent_once_every_lit_output_showed_the_lock() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let [left, right] = outputs(&fixture);

    let [surface] = lock_with(&mut fixture, &mut locker, &[LEFT])[..] else {
        panic!("one lock surface");
    };
    assert_eq!(
        locker.lock_surface_sizes(surface),
        [(1280, 800)],
        "the logical size of its output"
    );
    assert!(!locker.is_locked(), "no frame showed the lock yet");

    let scene = fixture.state_mut().scene_lock(left).expect("locked");
    assert!(scene.surface.is_some(), "the lock surface on the left");
    fixture.state_mut().lock_frame_shown(left);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(!locker.is_locked(), "the right output has not shown it");

    let scene = fixture.state_mut().scene_lock(right).expect("locked");
    assert!(scene.surface.is_none(), "only the cover on the right");
    fixture.state_mut().lock_frame_shown(right);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());
    assert!(!locker.is_lock_finished());
}

/// m2-plan 4.6: an output that is not lit (its session paused, or powered off) or that went
/// does not hold the lock back.
#[test]
fn an_output_that_goes_dark_or_away_counts_as_covered() {
    for away in [false, true] {
        let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
        let [left, right] = outputs(&fixture);
        lock_with(&mut fixture, &mut locker, &[LEFT, RIGHT]);
        show_frames(&mut fixture, &[left]);
        fixture.roundtrip(&mut locker).expect("a roundtrip");
        assert!(!locker.is_locked());

        if away {
            fixture.remove_output(right);
        } else {
            fixture.state_mut().set_output_lit(right, false);
        }
        fixture.roundtrip(&mut locker).expect("a roundtrip");

        assert!(locker.is_locked(), "away: {away}");
    }
}

/// ADR-041 decision 4: a lit mirror still shows the desktop at the request, so the client is
/// told it locked only once the mirror shows none of it either, or goes dark.
#[test]
fn a_lit_mirror_holds_the_lock_back_until_it_hides_the_desktop_or_goes_dark() {
    for dark in [false, true] {
        let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
        let mirror = fixture.state_mut().reserve_output_id();
        fixture.state_mut().set_mirror_lit(mirror, true);
        lock_with(&mut fixture, &mut locker, &[LEFT, RIGHT]);

        let outputs = outputs(&fixture);
        show_frames(&mut fixture, &outputs);
        fixture.roundtrip(&mut locker).expect("a roundtrip");
        assert!(!locker.is_locked(), "the mirror shows the desktop");

        if dark {
            fixture.state_mut().set_mirror_lit(mirror, false);
        } else {
            fixture.state_mut().lock_frame_shown(mirror);
        }
        fixture.roundtrip(&mut locker).expect("a roundtrip");
        assert!(locker.is_locked(), "dark: {dark}");
    }
}

/// A request to lock while no output is lit (on another VT, say) holds at once, and the
/// outputs show the lock first when they light up.
#[test]
fn with_every_output_dark_the_lock_holds_at_once() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let [left, right] = outputs(&fixture);
    for id in [left, right] {
        fixture.state_mut().set_output_lit(id, false);
    }

    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert!(locker.is_locked());
    fixture.state_mut().set_output_lit(left, true);
    assert!(fixture.state_mut().scene_lock(left).is_some());
}

/// While locked, an output draws its lock surface over a cover of all of it and none of the
/// desktop: no window, and no buffer of one.
#[test]
fn a_locked_output_draws_the_cover_and_not_the_desktop() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let [left, _] = outputs(&fixture);
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    let frame = fixture
        .state()
        .output_frame(left)
        .expect("the left output's frame");

    let mut scene = fixture.state().scene_snapshot();
    scene.lock = fixture.state_mut().scene_lock(left);
    let placed = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements");

    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    let [surface, cover] = &placed.elements[..] else {
        panic!("the lock surface and the cover: {:?}", placed.elements);
    };
    assert!(
        surface.client_buffers().next().is_some(),
        "the lock surface's buffer"
    );
    assert!(cover.client_buffers().next().is_none());
    assert_eq!(
        cover.geometry(1.5.into()),
        smithay::utils::Rectangle::from_size((1920, 1200).into()),
        "the whole output"
    );
}

/// The keyboard leaves the desktop for the lock surface; the keys go there, and a window
/// gets no key.
#[test]
fn the_lock_surface_has_the_keyboard_and_the_desktop_gets_no_key() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    let [surface] = lock_with(&mut fixture, &mut locker, &[RIGHT])[..] else {
        panic!("one lock surface");
    };
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert_eq!(
        keyboard_events(client.seat_events()),
        [SeatEvent::KeyboardLeave {
            surface: Some(toplevel)
        }]
    );
    assert!(client.keys().is_empty(), "no key reaches the desktop");
    assert_eq!(locker.keyboard_focus(), Some(ClientSurface::Lock(surface)));
    assert_eq!(locker.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert!(matches!(
        fixture.state().keyboard_owner(),
        Some(FocusTarget::Lock(_))
    ));
}

/// m2-plan 3.7: what the policy focuses while the screen is locked is recorded and gets the
/// keyboard at the unlock, not before.
#[test]
fn the_policys_focus_while_locked_applies_at_the_unlock() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let back = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let front = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let mut locker = fixture.connect().expect("a lock client");
    let back_id = the_window(&fixture);
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    hold(&mut fixture, &mut locker);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_activated(front));
    client.take_seat_events();

    fixture
        .state_mut()
        .apply_batch(vec![Effect::Wm(WmOp::Focus(Some(back_id)))]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(fixture.state().window_focus(), Some(back_id), "recorded");
    assert!(keyboard_events(client.seat_events()).is_empty());
    assert!(!client.is_activated(back), "not shown before the unlock");

    locker.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        keyboard_events(client.seat_events()),
        [SeatEvent::KeyboardEnter {
            surface: Some(back),
            keys: Vec::new()
        }]
    );
    assert!(client.is_activated(back));
    assert!(!client.is_activated(front));
}

/// m2-plan 3.7: a window opened while the screen is locked gets no keyboard and no pointer
/// enter, even focused and under the pointer, until the unlock.
#[test]
fn a_window_opened_while_locked_gets_no_enter_until_the_unlock() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    hold(&mut fixture, &mut locker);
    let mut late = fixture.connect().expect("a client");

    let toplevel = fixture.map_toplevel(&mut late).expect("a mapped toplevel");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .last()
        .expect("the new window");
    let at = fixture.state().windows().shown_at(id).expect("placed");
    fixture.pointer_at(at.x() + 2.0, at.y() + 2.0);
    fixture.roundtrip(&mut late).expect("a roundtrip");

    assert_eq!(
        fixture.state().window_focus(),
        Some(id),
        "the policy focused it"
    );
    assert!(late.seat_events().is_empty(), "{:?}", late.seat_events());

    locker.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.roundtrip(&mut late).expect("a roundtrip");

    let events = late.seat_events();
    assert!(
        events.contains(&SeatEvent::KeyboardEnter {
            surface: Some(toplevel),
            keys: Vec::new()
        }),
        "{events:?}"
    );
    assert!(
        events.iter().any(
            |e| matches!(e, SeatEvent::PointerEnter { surface, .. } if *surface == Some(toplevel))
        ),
        "{events:?}"
    );
}

/// A button held on a window when the screen locks: the window loses the pointer at once,
/// and gets neither the release nor the motion after.
#[test]
fn a_window_holding_a_button_loses_the_pointer_when_the_screen_locks() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    client.take_seat_events();

    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), None, "left for the cover");

    fixture.pointer_at(12.0, 12.0);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let events = client.seat_events();
    assert_eq!(
        events.last(),
        Some(&SeatEvent::PointerLeave {
            surface: Some(toplevel)
        }),
        "nothing after the leave: {events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e, SeatEvent::Button { .. })),
        "no release: {events:?}"
    );
}

/// The pointer leaves the desktop: over the lock surface it is the lock client's, over a
/// cover nobody's, and a click focuses and raises nothing behind.
#[test]
fn the_pointer_goes_to_the_lock_and_a_click_reaches_no_window() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    let focus = fixture.state().window_focus();

    let [surface] = lock_with(&mut fixture, &mut locker, &[RIGHT])[..] else {
        panic!("one lock surface");
    };
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), None, "left for the cover");

    fixture.click(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), None);
    assert_eq!(fixture.state().window_focus(), focus);

    fixture.pointer_at(1300.0, 10.0);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(locker.pointer_focus(), Some(ClientSurface::Lock(surface)));
}

/// RouteContext.locked: no binding but the emergency ones works (the exit binding never
/// does), the policy's included.
#[test]
fn while_locked_only_the_emergency_combinations_work() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    lock_with(&mut fixture, &mut locker, &[LEFT]);

    fixture.key_combo(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_E]);
    fixture.key_combo(&[KEY_LEFTMETA, KEY_Q]);
    fixture.key_combo(&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_F1]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(fixture.backend().exits, 0, "the exit binding does not work");
    assert!(!client.close_requested(toplevel), "nor the policy's Mod+Q");
    assert_eq!(fixture.backend().vt_switches, [1], "the VT switch does");
}

/// m2-plan 3.7: when the lock client goes without unlocking, the session stays locked under
/// a cover of its own; a new lock client may take it over and unlock.
#[test]
fn a_dead_lock_client_leaves_the_session_locked_under_the_cover() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    let [left, right] = outputs(&fixture);
    lock_with(&mut fixture, &mut locker, &[LEFT, RIGHT]);
    show_frames(&mut fixture, &[left, right]);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());
    let locked_cover = fixture.state_mut().scene_lock(left).expect("locked").cover;

    fixture.disconnect(locker).expect("the lock client went");

    let scene = fixture.state_mut().scene_lock(left).expect("still locked");
    assert!(scene.surface.is_none(), "its lock surface went with it");
    assert_ne!(scene.cover.id, locked_cover.id, "the abandoned cover");
    assert_ne!(scene.cover.color, locked_cover.color);
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.keys().is_empty(), "the desktop gets no key");

    let mut second = fixture.connect().expect("a second lock client");
    lock_with(&mut fixture, &mut second, &[LEFT]);
    show_frames(&mut fixture, &[left, right]);
    fixture.roundtrip(&mut second).expect("a roundtrip");
    assert!(second.is_locked(), "took the session over");
    second.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut second).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(fixture.state_mut().scene_lock(left).is_none(), "unlocked");
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// A lock client that gives its lock up before it holds leaves the session locked too.
#[test]
fn a_lock_destroyed_before_it_holds_leaves_the_session_locked() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let [left, _] = outputs(&fixture);
    lock_with(&mut fixture, &mut locker, &[LEFT]);

    locker.destroy_lock().expect("destroyed");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    let scene = fixture.state_mut().scene_lock(left).expect("still locked");
    assert!(scene.surface.is_none());
    assert!(!locker.is_locked());
}

/// A second lock is refused (`finished`) while one holds.
#[test]
fn a_second_lock_is_finished_at_once() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    let mut other = fixture.connect().expect("another client");

    other.lock_session().expect("a lock");
    fixture.roundtrip(&mut other).expect("a roundtrip");

    assert!(other.is_lock_finished());
    assert!(!other.is_locked());
}

/// m2-plan 3.7: a VT round trip (the outputs dark, then lit again) leaves the session
/// locked: the outputs show the lock again first.
#[test]
fn a_vt_round_trip_stays_locked() {
    let (mut fixture, mut client, _toplevel, mut locker) = locked_desktop();
    let [left, right] = outputs(&fixture);
    lock_with(&mut fixture, &mut locker, &[LEFT, RIGHT]);
    show_frames(&mut fixture, &[left, right]);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());

    for lit in [false, true] {
        for id in [left, right] {
            fixture.state_mut().set_output_lit(id, lit);
        }
    }
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert!(
        fixture
            .state_mut()
            .scene_lock(left)
            .is_some_and(|l| l.surface.is_some())
    );
    assert!(client.keys().is_empty());
    assert_eq!(locker.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert!(locker.is_locked() && !locker.is_lock_finished());
}

/// The policy is told when the screen locks and unlocks.
#[test]
fn the_policy_is_told_of_the_lock_and_the_unlock() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    hold(&mut fixture, &mut locker);
    locker.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    let sessions: Vec<&Event> = fixture
        .state()
        .policy_events()
        .iter()
        .filter(|e| matches!(e, Event::Session(_)))
        .collect();
    assert_eq!(
        sessions,
        [
            &Event::Session(SessionEvent::Locked),
            &Event::Session(SessionEvent::Unlocked)
        ]
    );
}

/// When an output goes while the screen is locked, the keyboard goes to the lock surface of
/// an output left: the lock surface of the gone output, which the lock client destroys then,
/// keeps it no more, and the password typed next reaches the lock.
#[test]
fn the_keyboard_goes_to_a_lock_surface_left_when_an_output_goes() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let [left, right] = outputs(&fixture);
    let [on_left, on_right] = lock_with(&mut fixture, &mut locker, &[LEFT, RIGHT])[..] else {
        panic!("two lock surfaces");
    };
    hold(&mut fixture, &mut locker);
    assert_eq!(locker.keyboard_focus(), Some(ClientSurface::Lock(on_left)));

    fixture.remove_output(left);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    locker
        .destroy_lock_surface(on_left)
        .expect("the surface of the gone output destroyed");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert_eq!(locker.keyboard_focus(), Some(ClientSurface::Lock(on_right)));
    assert_eq!(locker.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert!(
        fixture.state_mut().scene_lock(right).is_some(),
        "still locked"
    );
}

/// The lock surfaces follow their outputs: a new mode or scale configures them again.
#[test]
fn a_lock_surface_is_configured_again_when_its_output_changes() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let [left, _] = outputs(&fixture);
    let [surface] = lock_with(&mut fixture, &mut locker, &[LEFT])[..] else {
        panic!("one lock surface");
    };
    let frame = fixture.state().output_frame(left).expect("a frame");
    let bigger = koke_geom::OutputFrame::new(
        frame.origin(),
        koke_geom::Size::new(2560, 1600).expect("a size"),
        frame.scale(),
        frame.transform(),
    )
    .expect("a frame");

    fixture.change_output_of(left, bigger);
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert_eq!(
        locker.lock_surface_sizes(surface),
        [(1280, 800), (1707, 1067)]
    );
}

/// The lock's global is listed only to the clients that hold the session_lock cap (every
/// client of the listening socket does).
#[test]
fn only_clients_with_the_session_lock_cap_see_the_global() {
    let mut fixture = Fixture::new().expect("a fixture");
    for (caps, listed) in [
        (ClientCaps::NONE, false),
        (ClientCaps::INPUT_METHOD, false),
        (ClientCaps::ORDINARY, true),
    ] {
        let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
        fixture
            .state_mut()
            .insert_client_with(server_end, caps)
            .expect("a client");
        let mut client = TestClient::new(client_end).expect("a client");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            client
                .global_version("ext_session_lock_manager_v1")
                .is_some(),
            listed,
            "{caps:?}"
        );
    }
    let ordinary = fixture.connect().expect("a client");
    assert_eq!(
        ordinary.global_version("ext_session_lock_manager_v1"),
        Some(1)
    );
}

/// B1 with D3: a lock surface's frame callbacks are its output's to answer: a request asks
/// that output's clock, whose frame answers it, and the other output's frame does not.
#[test]
fn a_lock_surface_is_answered_by_its_outputs_frames() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let [left, right] = outputs(&fixture);
    let [surface] = lock_with(&mut fixture, &mut locker, &[RIGHT])[..] else {
        panic!("one lock surface");
    };
    hold(&mut fixture, &mut locker);
    let _drawn = fixture.state_mut().take_redraw();

    locker.request_lock_frame(surface).expect("a frame request");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().take_redraw().frame_callbacks,
        BTreeSet::from([right]),
        "its output's clock is asked"
    );

    let now = MonotonicClock.now();
    fixture.state_mut().send_frame_callbacks(left, now, None);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(
        locker.lock_frames_done(surface),
        0,
        "not the other output's frame"
    );
    fixture.state_mut().send_frame_callbacks(right, now, None);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(locker.lock_frames_done(surface), 1);
}

/// B5 with D3: a first press of the exit binding before the screen locks is forgotten, so
/// one press after the unlock does not end the session.
#[test]
fn a_first_exit_press_is_forgotten_when_the_screen_locks() {
    let (mut fixture, _client, _toplevel, mut locker) = locked_desktop();
    let exit = [KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_E];
    fixture.key_combo(&exit);
    assert_eq!(fixture.backend().exits, 0, "armed");

    lock_with(&mut fixture, &mut locker, &[LEFT, RIGHT]);
    hold(&mut fixture, &mut locker);
    locker.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(!fixture.state().session_locked());

    fixture.key_combo(&exit);
    assert_eq!(
        fixture.backend().exits,
        0,
        "the first press after the unlock arms it"
    );
    fixture.key_combo(&exit);
    assert_eq!(fixture.backend().exits, 1);
}

/// B4-01: input held for a binding's answer when the screen unlocks was typed on the lock:
/// it goes there before the unlock, and never to the desktop.
#[test]
fn input_held_across_the_unlock_reaches_the_lock_and_not_the_desktop() {
    let (mut fixture, mut client, _toplevel, mut locker) = locked_desktop();
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    hold(&mut fixture, &mut locker);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.key_combo(&[KEY_A]);
    locker.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.state_mut().policy.pretend_answered(awaited);
    fixture.state_mut().policy_due();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert!(client.keys().is_empty(), "{:?}", client.seat_events());
    assert_eq!(locker.keys(), [(KEY_A, true), (KEY_A, false)]);
}

/// B4-01: a click held for a binding's answer when the screen unlocks was made on the lock:
/// it reaches no window, and focuses none.
#[test]
fn a_click_held_across_the_unlock_reaches_no_window() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    // No window is focused, so that a click reaching the one under the pointer focuses it.
    fixture
        .state_mut()
        .apply_batch(vec![Effect::Wm(WmOp::Focus(None))]);
    assert_eq!(fixture.state().window_focus(), None);
    lock_with(&mut fixture, &mut locker, &[RIGHT]);
    hold(&mut fixture, &mut locker);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    locker.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.state_mut().policy.pretend_answered(awaited);
    fixture.state_mut().policy_due();
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(fixture.state().window_focus(), None, "no window clicked");
    let events = client.seat_events();
    assert!(
        !events.iter().any(|e| matches!(e, SeatEvent::Button { .. })),
        "{events:?}"
    );
}

/// B4-01: input held for a binding's answer when the screen locks was typed on the desktop:
/// it goes there before the lock, and never to the lock.
#[test]
fn input_held_across_the_lock_reaches_the_desktop_and_not_the_lock() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.key_combo(&[KEY_A]);
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    hold(&mut fixture, &mut locker);
    fixture.state_mut().policy.pretend_answered(awaited);
    fixture.state_mut().policy_due();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert_eq!(
        client
            .seat_events()
            .iter()
            .filter(|e| matches!(e, SeatEvent::Key { .. } | SeatEvent::KeyboardLeave { .. }))
            .cloned()
            .collect::<Vec<_>>(),
        [
            SeatEvent::Key {
                key: KEY_A,
                pressed: true
            },
            SeatEvent::Key {
                key: KEY_A,
                pressed: false
            },
            SeatEvent::KeyboardLeave {
                surface: Some(toplevel)
            },
        ]
    );
    assert!(locker.keys().is_empty(), "{:?}", locker.seat_events());
}

/// B4-01: the release of a key the desktop got, held for a binding's answer when the screen
/// locks, reaches the desktop before the lock: no key is left down, and the lock surface's
/// enter lists none.
#[test]
fn a_release_held_across_the_lock_leaves_no_key_down() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    fixture.key(KEY_A, true);

    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.key(KEY_A, false);
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    hold(&mut fixture, &mut locker);
    fixture.state_mut().policy.pretend_answered(awaited);
    fixture.state_mut().policy_due();
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    assert_eq!(
        client
            .seat_events()
            .iter()
            .filter(|e| matches!(e, SeatEvent::Key { .. } | SeatEvent::KeyboardLeave { .. }))
            .cloned()
            .collect::<Vec<_>>(),
        [
            SeatEvent::Key {
                key: KEY_A,
                pressed: true
            },
            SeatEvent::Key {
                key: KEY_A,
                pressed: false
            },
            SeatEvent::KeyboardLeave {
                surface: Some(toplevel)
            },
        ]
    );
    assert_eq!(
        keyboard_events(locker.seat_events()),
        [SeatEvent::KeyboardEnter {
            surface: None,
            keys: Vec::new()
        }]
    );
    assert!(locker.keys().is_empty(), "{:?}", locker.seat_events());
    assert!(fixture.state().seat.keyboard.pressed_keys().is_empty());
}

/// B4-01: the release of a key the lock got, held for a binding's answer when the screen
/// unlocks, reaches the lock before the unlock: the desktop's enter lists no key, and the
/// desktop gets no release.
#[test]
fn a_release_held_across_the_unlock_leaves_no_key_down() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    lock_with(&mut fixture, &mut locker, &[LEFT]);
    hold(&mut fixture, &mut locker);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    fixture.key(KEY_A, true);

    let awaited = fixture.state_mut().policy.pretend_awaiting();
    fixture.key(KEY_A, false);
    locker.unlock_session().expect("an unlock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.state_mut().policy.pretend_answered(awaited);
    fixture.state_mut().policy_due();
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(locker.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert_eq!(
        keyboard_events(client.seat_events()),
        [SeatEvent::KeyboardEnter {
            surface: Some(toplevel),
            keys: Vec::new()
        }]
    );
    assert!(client.keys().is_empty(), "{:?}", client.seat_events());
    assert!(fixture.state().seat.keyboard.pressed_keys().is_empty());
}

/// Presses the left button on `toplevel` (at the origin) and starts a drag from it there,
/// with an icon if `icon`.
fn drag_from(fixture: &mut Fixture, client: &mut TestClient, toplevel: ClientToplevel, icon: bool) {
    client.create_data_device().expect("a data device");
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .start_drag(toplevel, "text/plain", b"kokeWM", icon)
        .expect("a drag");
    fixture.settle(&mut [client]).expect("settled");
}

/// How many of the elements of output `id`'s locked scene draw a client's buffer (each of
/// them placed).
fn client_buffers_over_the_cover(fixture: &mut Fixture, id: OutputId) -> usize {
    let frame = fixture
        .state()
        .output_frame(id)
        .expect("the output's frame");
    let mut scene = fixture.state_mut().scene_for(id);
    scene.lock = fixture.state_mut().scene_lock(id);
    assert!(scene.lock.is_some(), "locked");
    let placed = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements");
    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    placed
        .elements
        .iter()
        .flat_map(OutputElement::client_buffers)
        .count()
}

/// B8-01: `client`, which holds the pointer's grab, shows a white 256x256 cursor surface
/// with the pointer over nothing (no pointer focus: Smithay lets the grab's client set the
/// cursor), then `locker` locks. Neither the cover of the left output, nor its lock surface
/// once the pointer is over it, has that surface drawn over it.
fn lock_over_a_cursor_surface_set_without_focus(
    fixture: &mut Fixture,
    client: &mut TestClient,
    locker: &mut TestClient,
) {
    let [left, _] = outputs(fixture);
    fixture.pointer_at(NOWHERE.0, NOWHERE.1);
    fixture.roundtrip(client).expect("a roundtrip");
    assert!(
        fixture
            .state()
            .hit(Point::new(NOWHERE.0, NOWHERE.1))
            .is_none()
    );
    client
        .set_cursor_surface((256, 256), (0, 0))
        .expect("a cursor surface");
    fixture.roundtrip(client).expect("a roundtrip");
    assert!(
        matches!(
            fixture.state_mut().scene_cursor(left),
            Some(SceneCursor::Surface(_))
        ),
        "the grab lets the client set the cursor"
    );

    locker.lock_session().expect("a lock");
    fixture.roundtrip(locker).expect("a roundtrip");
    fixture.roundtrip(client).expect("a roundtrip");

    let cursor = fixture.state_mut().scene_cursor(left);
    assert!(
        !matches!(cursor, Some(SceneCursor::Surface(_))),
        "{cursor:?}"
    );
    assert_eq!(
        client_buffers_over_the_cover(fixture, left),
        0,
        "the cover alone"
    );

    let surface = locker.lock_surface(LEFT).expect("a lock surface");
    fixture.roundtrip(locker).expect("a roundtrip");
    locker
        .ack_lock_surface_and_attach(surface)
        .expect("a drawn lock surface");
    fixture.roundtrip(locker).expect("a roundtrip");
    fixture.pointer_at(20.0, 20.0);
    fixture.roundtrip(locker).expect("a roundtrip");
    assert_eq!(locker.pointer_focus(), Some(ClientSurface::Lock(surface)));
    assert_eq!(
        client_buffers_over_the_cover(fixture, left),
        1,
        "the lock surface alone"
    );
}

/// B8-01: a drag's source has no pointer focus while it drags, but may set the cursor.
#[test]
fn a_cursor_surface_a_drag_source_set_is_not_drawn_over_the_lock() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    drag_from(&mut fixture, &mut client, toplevel, false);

    lock_over_a_cursor_surface_set_without_focus(&mut fixture, &mut client, &mut locker);
}

/// B8-01: a client whose popup holds the grab has no pointer focus off its surfaces, but
/// may set the cursor.
#[test]
fn a_cursor_surface_set_under_a_popup_grab_is_not_drawn_over_the_lock() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    fixture.click(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let menu = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((10, 10), (60, 40)),
        )
        .expect("a popup");
    client.grab_popup(menu).expect("a grab request");
    client.commit_popup(menu).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_popup_and_attach(
            menu,
            ShmContents::SizedPattern {
                width: 60,
                height: 40,
            },
        )
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.popups_done().is_empty(), "the grab holds");

    lock_over_a_cursor_surface_set_without_focus(&mut fixture, &mut client, &mut locker);
}

/// A drag ends when the screen locks (the pointer's grab does): its icon is drawn no more.
#[test]
fn a_drag_and_its_icon_end_when_the_screen_locks() {
    let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
    let [left, _] = outputs(&fixture);
    drag_from(&mut fixture, &mut client, toplevel, true);
    assert!(fixture.state_mut().scene_for(left).drag_icon.is_some());
    assert_eq!(fixture.census().count(DRAGS), 1);

    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(fixture.state_mut().scene_for(left).drag_icon.is_none());
    assert_eq!(fixture.census().count(DRAGS), 0);
}

/// B8-01's second guard: should another client than the lock's get to set the cursor while
/// locked, its surface is still not drawn (the default shape is); the lock client's own
/// cursor surface is.
#[test]
fn only_the_lock_clients_cursor_surface_is_drawn_while_locked() {
    let (mut fixture, mut client, _toplevel, mut locker) = locked_desktop();
    let [left, _] = outputs(&fixture);
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_cursor_surface((16, 16), (0, 0))
        .expect("a cursor surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let Some(SceneCursor::Surface(theirs)) = fixture.state_mut().scene_cursor(left) else {
        panic!("the client's cursor surface");
    };
    let [surface] = lock_with(&mut fixture, &mut locker, &[LEFT])[..] else {
        panic!("one lock surface");
    };
    fixture.pointer_at(20.0, 20.0);
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(locker.pointer_focus(), Some(ClientSurface::Lock(surface)));

    fixture
        .state_mut()
        .cursor_requested(CursorImageStatus::Surface(theirs.surface));
    let cursor = fixture.state_mut().scene_cursor(left);
    assert!(matches!(cursor, Some(SceneCursor::Image(_))), "{cursor:?}");

    locker
        .set_cursor_surface((16, 16), (0, 0))
        .expect("the lock client's cursor surface");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    let cursor = fixture.state_mut().scene_cursor(left);
    assert!(
        matches!(cursor, Some(SceneCursor::Surface(_))),
        "{cursor:?}"
    );
    assert_eq!(
        client_buffers_over_the_cover(&mut fixture, left),
        2,
        "the lock surface and its client's cursor"
    );
}

/// B4-02: a key held on the lock when the screen unlocks goes up there first: the desktop's
/// enter lists no key and no modifier, and the key's own release, later, is nothing. So too
/// when the lock surface went before the unlock.
#[test]
fn a_key_held_at_the_unlock_goes_up_on_the_lock_surface_and_not_to_the_desktop() {
    for (key, surface_gone) in [
        (KEY_ENTER, false),
        (KEY_LEFTSHIFT, false),
        (KEY_ENTER, true),
    ] {
        let (mut fixture, mut client, toplevel, mut locker) = locked_desktop();
        let [surface] = lock_with(&mut fixture, &mut locker, &[LEFT])[..] else {
            panic!("one lock surface");
        };
        hold(&mut fixture, &mut locker);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.take_seat_events();
        fixture.key(key, true);
        fixture.roundtrip(&mut locker).expect("a roundtrip");
        if surface_gone {
            locker
                .destroy_lock_surface(surface)
                .expect("the lock surface destroyed");
            fixture.roundtrip(&mut locker).expect("a roundtrip");
        }

        locker.unlock_session().expect("an unlock");
        fixture.roundtrip(&mut locker).expect("a roundtrip");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let on_the_lock: &[(u32, bool)] = if surface_gone {
            &[(key, true)]
        } else {
            &[(key, true), (key, false)]
        };
        assert_eq!(
            keyboard_events(client.seat_events()),
            [SeatEvent::KeyboardEnter {
                surface: Some(toplevel),
                keys: Vec::new()
            }],
            "{key} ({surface_gone})"
        );
        assert_eq!(locker.keys(), on_the_lock, "{key} ({surface_gone})");
        assert!(
            !client
                .seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Modifiers { depressed } if *depressed != 0)),
            "{key} ({surface_gone}): {:?}",
            client.seat_events()
        );

        fixture.key(key, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(
            client.keys().is_empty(),
            "{key} ({surface_gone}): {:?}",
            client.seat_events()
        );
        assert!(fixture.state().seat.keyboard.pressed_keys().is_empty());
    }
}

#[test]
fn a_policy_warp_cannot_enter_a_lock_surface() {
    use koke_policy::contract::{Command, Point};
    let (mut fixture, _client, _, mut locker) = locked_desktop();
    fixture.pointer_at(10.0, 10.0);
    lock_with(&mut fixture, &mut locker, &[RIGHT]);
    let before = fixture.state().pointer_location();
    fixture
        .state_mut()
        .apply_commands(vec![Command::WarpCursor(Point { x: 1300.0, y: 10.0 })], 6);
    assert_eq!(fixture.state().pointer_location(), before);
    fixture.roundtrip(&mut locker).unwrap();
    assert_eq!(locker.pointer_focus(), None);
}

#[test]
fn remote_input_on_lock_stays_on_lock_even_if_held_at_unlock() {
    let (mut f, mut app, window, mut locker) = locked_desktop();
    let mut remote = f.connect().unwrap();
    remote.start_virtual_keyboard().unwrap();
    let p = remote.virtual_pointer(Some(LEFT)).unwrap();
    let surfaces = lock_with(&mut f, &mut locker, &[LEFT, RIGHT]);
    hold(&mut f, &mut locker);
    app.take_seat_events();
    p.motion_absolute(0, 10, 10, 1280, 800);
    for key in [KEY_LEFTCTRL, KEY_LEFTALT, KEY_F1] {
        remote.virtual_key(key, true).unwrap();
    }
    f.roundtrip(&mut remote).unwrap();
    f.roundtrip(&mut locker).unwrap();
    assert!(f.backend().vt_switches.is_empty());
    assert_eq!(
        locker.pointer_focus(),
        Some(ClientSurface::Lock(surfaces[0]))
    );
    assert!(locker.keys().contains(&(KEY_F1, true)));
    locker.unlock_session().unwrap();
    f.roundtrip(&mut locker).unwrap();
    f.roundtrip(&mut app).unwrap();
    assert!(locker.keys().contains(&(KEY_F1, false)));
    assert!(app.keys().is_empty());
    assert!(!app.close_requested(window));
    assert!(f.state().seat.keyboard.pressed_keys().is_empty());
}
