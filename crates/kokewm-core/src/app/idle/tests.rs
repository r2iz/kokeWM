// SPDX-License-Identifier: GPL-3.0-or-later
//! The seat's idleness against the headless fixture (m2-plan 3.30, D4): ext-idle-notify-v1's
//! timeouts, the user's input, idle-inhibit's inhibitors on visible and invisible surfaces,
//! and what follows an output going dark (DPMS).
//!
//! The tests stand in for the loop's idle timer: they call `follow_idle` at the times a
//! `ManualClock` gives, set from the deadline it returns (the countdowns start at the
//! state's clock).

use std::time::Duration;

use koke_geom::Point;
use koke_time::{Clock, ManualClock, MonoTime};
use smithay::backend::input::{TabletToolCapabilities, TabletToolDescriptor, TabletToolType};
use tracing::Level;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use crate::app::census_keys::{IDLE_DBUS_HOLDS, IDLE_INHIBITORS, SURFACES};
use crate::app::policy::bridge::Effect;
use crate::assert_census_eq;
use crate::input::tablet::{ToolAction, ToolAxes, ToolEvent};
use crate::input::{DeviceId, GestureEvent, InputEvent};
use crate::testkit::client::{
    ClientIdleNotification, ClientSurface, ClientToplevel, IdleEvent, LayerSpec, ShmContents,
    TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_A;
use crate::testkit::log_capture::{LoggedEvent, capture};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The timeout the tests' notifications ask for.
const TIMEOUT: Duration = Duration::from_millis(500);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A client with a notification of [`TIMEOUT`] (`input_only` or not), and a clock a
/// millisecond before it is due (made before any inhibitor counts).
fn notified(
    fixture: &mut Fixture,
    client: &mut TestClient,
    input_only: bool,
) -> (ClientIdleNotification, ManualClock) {
    let ms_timeout = u32::try_from(TIMEOUT.as_millis()).expect("a short timeout");
    let notification = client
        .idle_notification(ms_timeout, input_only)
        .expect("a notification");
    fixture.roundtrip(client).expect("a roundtrip");
    let deadline = fixture
        .state_mut()
        .follow_idle(MonoTime::ORIGIN)
        .expect("a countdown");
    let start = MonoTime::from_since_origin(deadline.since_origin() - ms(1));
    (notification, ManualClock::new(start))
}

/// Calls `follow_idle` at `clock`'s time, as the loop's timer does, and lets `client` read
/// what it sent.
fn follow(fixture: &mut Fixture, client: &mut TestClient, clock: &ManualClock) -> Option<MonoTime> {
    let next = fixture.state_mut().follow_idle(clock.now());
    fixture.roundtrip(client).expect("a roundtrip");
    next
}

/// A fixture with a client and its mapped window.
fn with_window() -> (Fixture, TestClient, ClientToplevel, WindowId) {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("the window");
    (fixture, client, toplevel, id)
}

#[test]
fn the_idle_notifier_and_the_inhibit_manager_are_advertised() {
    let mut fixture = Fixture::new().expect("a fixture");
    let client = fixture.connect().expect("a client");
    assert_eq!(client.global_version("ext_idle_notifier_v1"), Some(2));
    assert_eq!(
        client.global_version("zwp_idle_inhibit_manager_v1"),
        Some(1)
    );
}

/// A notification is idle once its timeout passed without input, once; the next input
/// resumes it and starts its countdown again.
#[test]
fn a_notification_idles_after_its_timeout_and_input_resumes_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (notification, clock) = notified(&mut fixture, &mut client, false);

    follow(&mut fixture, &mut client, &clock);
    assert!(client.idle_events(notification).is_empty(), "not yet");
    clock.advance(ms(1));
    assert_eq!(
        follow(&mut fixture, &mut client, &clock),
        None,
        "nothing left to wait for"
    );
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);
    follow(&mut fixture, &mut client, &clock);
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled], "once");

    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.idle_events(notification),
        [IdleEvent::Idled, IdleEvent::Resumed]
    );
    let next = fixture
        .state_mut()
        .follow_idle(clock.now())
        .expect("counting again");
    assert!(next > clock.now(), "from the input on");
}

/// The pointer's motion is activity too; a nested host's leave is not.
#[test]
fn pointer_motion_is_activity() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (notification, clock) = notified(&mut fixture, &mut client, false);
    clock.advance(ms(1));
    follow(&mut fixture, &mut client, &clock);
    fixture.inject(crate::input::InputEvent::PointerLeft);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);

    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.idle_events(notification),
        [IdleEvent::Idled, IdleEvent::Resumed]
    );
}

/// A device's motion that does not move the pointer (the nested host's relative pointer)
/// and a touchpad's gesture are activity too (B5, D5).
#[test]
fn relative_motion_gestures_and_a_tablets_tool_are_activity() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (notification, clock) = notified(&mut fixture, &mut client, false);
    let events = [
        InputEvent::PointerRelative {
            delta: Point::new(1.0, 0.0),
            unaccel: Point::new(1.0, 0.0),
            time_us: 0,
        },
        InputEvent::Gesture(GestureEvent::HoldBegin {
            fingers: 3,
            time_us: 0,
        }),
        InputEvent::Tablet(Box::new(ToolEvent {
            tablet: DeviceId(1),
            tool: TabletToolDescriptor {
                tool_type: TabletToolType::Pen,
                hardware_serial: 1,
                hardware_id_wacom: 0,
                capabilities: TabletToolCapabilities::empty(),
            },
            action: ToolAction::Axis,
            at: [0.5, 0.5],
            delta: [0.0, 0.0],
            axes: ToolAxes::default(),
            wheel: (0.0, 0),
            time_us: 0,
        })),
    ];
    clock.advance(ms(1));
    follow(&mut fixture, &mut client, &clock);
    let mut seen = vec![IdleEvent::Idled];
    for event in events {
        assert_eq!(client.idle_events(notification), seen, "idle");
        fixture.inject(event);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        seen.push(IdleEvent::Resumed);
        assert_eq!(client.idle_events(notification), seen);

        let next = fixture
            .state_mut()
            .follow_idle(clock.now())
            .expect("counting again");
        clock.advance(next.saturating_duration_since(clock.now()));
        follow(&mut fixture, &mut client, &clock);
        seen.push(IdleEvent::Idled);
    }
    assert_eq!(client.idle_events(notification), seen);
}

/// An inhibitor on a shown window holds the notifications that obey inhibitors; an input
/// one ignores it.
#[test]
fn an_inhibitor_on_a_shown_window_holds_the_notification() {
    let (mut fixture, mut client, toplevel, _) = with_window();
    let (held, clock) = notified(&mut fixture, &mut client, false);
    let (input, _) = notified(&mut fixture, &mut client, true);
    client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    clock.advance(Duration::from_secs(3600));
    follow(&mut fixture, &mut client, &clock);

    assert!(client.idle_events(held).is_empty());
    assert_eq!(client.idle_events(input), [IdleEvent::Idled]);
}

/// m2-plan 4.6: an inhibitor counts only while its surface shows on a lit output: not on a
/// window that is unmapped, minimized or hidden, nor behind the lock's cover.
#[test]
fn inhibitors_on_invisible_surfaces_do_not_count() {
    for case in ["unmapped", "minimized", "hidden", "locked"] {
        let (mut fixture, mut client, toplevel, id) = with_window();
        client
            .inhibit_idle(ClientSurface::Toplevel(toplevel))
            .expect("an inhibitor");
        let mut locker = None;
        match case {
            "unmapped" => client.unmap(toplevel).expect("unmapped"),
            "minimized" => fixture
                .state_mut()
                .apply_batch(vec![Effect::Wm(WmOp::SetMinimized(id, true))]),
            "hidden" => fixture
                .state_mut()
                .apply_batch(vec![Effect::Wm(WmOp::SetHidden(id, true))]),
            _ => {
                let mut client = fixture.connect().expect("a lock client");
                client.lock_session().expect("a lock");
                locker = Some(client);
            }
        }
        if let Some(locker) = &mut locker {
            fixture.roundtrip(locker).expect("a roundtrip");
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let (notification, clock) = notified(&mut fixture, &mut client, false);

        clock.advance(ms(1));
        follow(&mut fixture, &mut client, &clock);

        assert_eq!(
            client.idle_events(notification),
            [IdleEvent::Idled],
            "{case}"
        );
    }
}

/// Nobody here sees what is on a virtual output (ADR-051): an inhibitor there holds nothing
/// back, and one on a monitor does all the same.
#[test]
fn an_inhibitor_on_a_virtual_output_does_not_count() {
    let (mut fixture, mut client, toplevel, id) = with_window();
    let mode = crate::app::virtual_outputs::mode(1280, 720, 60).expect("a mode");
    (fixture.state_mut().want_virtual_output(mode)).expect("room");
    fixture.follow_virtual_outputs();
    let (notification, clock) = notified(&mut fixture, &mut client, false);
    client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    clock.advance(Duration::from_secs(3600));
    follow(&mut fixture, &mut client, &clock);
    assert!(client.idle_events(notification).is_empty(), "on a monitor");

    let state = fixture.state_mut();
    state
        .send_window(id, None, Some("VIRTUAL-1"))
        .expect("sent");
    let due = follow(&mut fixture, &mut client, &clock).expect("counting");
    clock.set(due);
    follow(&mut fixture, &mut client, &clock);
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);
}

/// While the session is locked, the lock surfaces show: an inhibitor on one counts.
#[test]
fn an_inhibitor_on_a_lock_surface_counts_while_locked() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut locker = fixture.connect().expect("a lock client");
    let (notification, clock) = notified(&mut fixture, &mut locker, false);
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    let surface = locker.lock_surface("fixture-1").expect("a lock surface");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    locker
        .ack_lock_surface_and_attach(surface)
        .expect("a drawn lock surface");
    locker
        .inhibit_idle(ClientSurface::Lock(surface))
        .expect("an inhibitor");
    fixture.roundtrip(&mut locker).expect("a roundtrip");

    clock.advance(Duration::from_secs(3600));
    follow(&mut fixture, &mut locker, &clock);

    assert!(locker.idle_events(notification).is_empty());
}

/// m2-plan D4 note: a layer surface shows on its output while it is mapped: an inhibitor on
/// one counts then (a video wallpaper's, say), and stops counting once it unmaps.
#[test]
fn an_inhibitor_on_a_mapped_layer_surface_counts() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (notification, clock) = notified(&mut fixture, &mut client, false);
    let spec = LayerSpec::top_panel(Layer::Background, 30).on("fixture-2");
    let layer = client.create_layer_surface(&spec).expect("a layer surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(layer).expect("a drawn layer");
    client
        .inhibit_idle(ClientSurface::Layer(layer))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    clock.advance(Duration::from_secs(3600));
    follow(&mut fixture, &mut client, &clock);
    assert!(client.idle_events(notification).is_empty(), "inhibited");

    client.unmap_layer(layer).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let due = follow(&mut fixture, &mut client, &clock).expect("counting");
    clock.set(due);
    follow(&mut fixture, &mut client, &clock);
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);
}

/// idle-inhibit-unstable-v1 (M8 R's C7-5): an inhibitor on a subsurface holds the idleness
/// back while the subsurface is mapped (it and each surface up to its window's hold a buffer)
/// and its window shows. Unmapped (a null buffer committed) while its window still shows, it
/// no longer holds it back, told once, and the countdown starts; it stays counted until
/// destroyed. Mapped again, it holds it back again.
#[test]
fn an_inhibitor_on_an_unmapped_subsurface_does_not_hold() {
    let (mut fixture, mut client, toplevel, _) = with_window();
    let subsurface = client
        .create_subsurface(toplevel, (0, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("its content");
    client.commit(toplevel).expect("the subsurface shows");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (notification, clock) = notified(&mut fixture, &mut client, false);
    let ((), made) = capture(|| {
        client
            .inhibit_idle(ClientSurface::Subsurface(subsurface))
            .expect("an inhibitor");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        follow(&mut fixture, &mut client, &clock);
    });
    let made = made.lines("a client made an idle inhibitor");
    assert_eq!(made.len(), 1);
    assert_eq!(
        made[0].field("holds"),
        Some("true"),
        "mapped, its window shown"
    );
    clock.advance(Duration::from_secs(60));
    follow(&mut fixture, &mut client, &clock);
    assert!(client.idle_events(notification).is_empty(), "inhibited");

    let ((), unmapped) = capture(|| {
        client.unmap_subsurface(subsurface).expect("unmapped");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let due = follow(&mut fixture, &mut client, &clock).expect("counting");
        clock.set(due);
        follow(&mut fixture, &mut client, &clock);
    });
    assert_eq!(
        unmapped
            .lines("an idle inhibitor no longer holds the idleness back")
            .len(),
        1,
        "its window still shows"
    );
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);
    assert_eq!(fixture.census().count(IDLE_INHIBITORS), 1, "still counted");

    let ((), mapped) = capture(|| {
        client
            .attach_subsurface_shm(subsurface, ShmContents::Zero)
            .expect("mapped again");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        follow(&mut fixture, &mut client, &clock);
    });
    assert_eq!(
        mapped
            .lines("an idle inhibitor holds the idleness back")
            .len(),
        1
    );
}

/// When the last inhibitor goes (destroyed, or its window hidden), the countdown starts
/// from then.
#[test]
fn the_countdown_starts_when_the_inhibitor_stops_counting() {
    let (mut fixture, mut client, toplevel, _) = with_window();
    let (notification, clock) = notified(&mut fixture, &mut client, false);
    let inhibitor = client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    clock.advance(Duration::from_secs(60));
    follow(&mut fixture, &mut client, &clock);

    client.destroy_idle_inhibitor(inhibitor);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let due = follow(&mut fixture, &mut client, &clock).expect("counting");

    assert_eq!(due, clock.now().checked_add(TIMEOUT).expect("no overflow"));
    clock.set(due);
    follow(&mut fixture, &mut client, &clock);
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);
}

/// An inhibitor whose client goes without destroying it (killed, as the exit ends the
/// clients) keeps nothing of it: S6a's s6-media exit failed its census check on mpv's
/// surface and its two buffers, which the inhibitor's surface held.
#[test]
fn the_inhibitor_of_a_client_that_went_keeps_nothing_of_it() {
    let (mut fixture, mut client, toplevel, _) = with_window();
    client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.disconnect(client).expect("the client goes");

    assert_eq!(fixture.census().count(SURFACES), 0, "no surface is left");
}

/// m2-plan 3.26, 4.6: an output that goes dark (DPMS) shows nothing, so the inhibitors on
/// it stop counting and the seat becomes idle; it lighting up again is no activity, and
/// the next input resumes the notifications.
#[test]
fn after_dpms_the_inhibitors_on_the_dark_output_stop_counting() {
    let (mut fixture, mut client, toplevel, _) = with_window();
    let (notification, clock) = notified(&mut fixture, &mut client, false);
    client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    clock.advance(Duration::from_secs(60));
    follow(&mut fixture, &mut client, &clock);
    assert!(client.idle_events(notification).is_empty(), "inhibited");

    let left = fixture.output_ids()[0];
    fixture.state_mut().set_output_lit(left, false);
    let due = follow(&mut fixture, &mut client, &clock).expect("counting");
    clock.set(due);
    follow(&mut fixture, &mut client, &clock);
    assert_eq!(client.idle_events(notification), [IdleEvent::Idled]);

    fixture.state_mut().set_output_lit(left, true);
    follow(&mut fixture, &mut client, &clock);
    assert_eq!(
        client.idle_events(notification),
        [IdleEvent::Idled],
        "lighting up is no activity"
    );

    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.idle_events(notification),
        [IdleEvent::Idled, IdleEvent::Resumed]
    );
}

/// A notification its client destroyed, or whose client went, is forgotten.
#[test]
fn a_notification_that_goes_is_forgotten() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (notification, _) = notified(&mut fixture, &mut client, false);
    notified(&mut fixture, &mut client, true);
    assert_eq!(fixture.state().idle.timers.len(), 2);

    client.destroy_idle_notification(notification);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().idle.timers.len(), 1);

    fixture.disconnect(client).expect("the client went");
    assert_eq!(fixture.state().idle.timers.len(), 0);
    assert_eq!(fixture.state_mut().follow_idle(MonoTime::ORIGIN), None);
}

/// An inhibitor holds nothing of its surface: the surface, and what it holds, goes with its
/// client at once, not at the next `follow_idle` (the exit checks the census without one;
/// s6-media, where mpv's inhibitor kept its surface and two of its dmabufs at the exit).
#[test]
fn an_inhibitors_surface_goes_with_its_client() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let base = fixture.census();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    fixture.disconnect(client).expect("the client went");

    assert_census_eq!(base, fixture.census());
}

/// judgment-log 138: the census counts each live idle inhibitor (`idle.inhibitors`), until it
/// is destroyed or its client goes (at once then, without a `follow_idle`: the exit checks
/// the census without one).
#[test]
fn each_idle_inhibitor_is_counted_until_destroyed_or_its_client_goes() {
    let inhibitors = IDLE_INHIBITORS;
    let (mut fixture, mut client, toplevel, _) = with_window();
    let first = client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("a second inhibitor on the same surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(inhibitors), 2);

    client.destroy_idle_inhibitor(first);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(inhibitors), 1);

    fixture.disconnect(client).expect("the client goes");
    assert_eq!(fixture.census().count(inhibitors), 0);
}

/// judgment-log 138: an idle inhibitor whose surface its client destroyed first (keeping the
/// inhibitor) goes from the idleness with its surface, told once each, and stays counted
/// until it is destroyed itself: one count each, whatever else holds the dead surface.
#[test]
fn an_inhibitor_whose_surface_went_first_is_counted_until_destroyed() {
    let inhibitors = IDLE_INHIBITORS;
    let (mut fixture, mut client, toplevel, _) = with_window();
    let clock = ManualClock::new(MonoTime::ORIGIN);
    let first = client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    let second = client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("a second inhibitor on the same surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let ((), log) = capture(|| {
        client.destroy_toplevel(toplevel).expect("the surface goes");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        follow(&mut fixture, &mut client, &clock);
    });
    assert_eq!(
        log.lines("an idle inhibitor went with its surface").len(),
        2
    );
    assert_eq!(fixture.census().count(inhibitors), 2, "both still live");

    client.destroy_idle_inhibitor(first);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(inhibitors), 1);

    client.destroy_idle_inhibitor(second);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.census().count(inhibitors), 0);
}

/// The fields of `line`, by name.
fn field_names(line: &LoggedEvent) -> Vec<&'static str> {
    line.fields.iter().map(|(name, _)| *name).collect()
}

/// judgment-log 138: an idle inhibitor is told at INFO when it is made (with its client's pid
/// and whether it holds the idleness back now: its surface shown on a lit output), each time
/// it starts or stops holding it back, when it is destroyed and when it goes with its
/// surface; by its pid alone, never a title or an app id.
#[test]
fn each_idle_inhibitor_is_told_by_its_pid_and_whether_it_holds() {
    let (mut fixture, mut client, toplevel, id) = with_window();
    let pid = std::process::id().to_string();
    let clock = ManualClock::new(MonoTime::ORIGIN);
    let ((), log) = capture(|| {
        client
            .inhibit_idle(ClientSurface::Toplevel(toplevel))
            .expect("an inhibitor");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        follow(&mut fixture, &mut client, &clock);
    });
    assert!(
        log.lines("an idle inhibitor holds the idleness back")
            .is_empty(),
        "its made line said so"
    );
    let made = log.lines("a client made an idle inhibitor");
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].level, Level::INFO);
    assert_eq!(field_names(made[0]), ["pid", "holds"]);
    assert_eq!(made[0].field("pid"), Some(pid.as_str()));
    assert_eq!(made[0].field("holds"), Some("true"));

    let ((), hidden) = capture(|| {
        fixture
            .state_mut()
            .apply_batch(vec![Effect::Wm(WmOp::SetHidden(id, true))]);
        follow(&mut fixture, &mut client, &clock);
        follow(&mut fixture, &mut client, &clock);
    });
    let stopped = hidden.lines("an idle inhibitor no longer holds the idleness back");
    assert_eq!(stopped.len(), 1, "once");
    assert_eq!(field_names(stopped[0]), ["pid"]);
    assert_eq!(stopped[0].field("pid"), Some(pid.as_str()));

    let ((), shown) = capture(|| {
        fixture
            .state_mut()
            .apply_batch(vec![Effect::Wm(WmOp::SetHidden(id, false))]);
        follow(&mut fixture, &mut client, &clock);
    });
    let holds = shown.lines("an idle inhibitor holds the idleness back");
    assert_eq!(holds.len(), 1);
    assert_eq!(holds[0].field("pid"), Some(pid.as_str()));

    let inhibitor = client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("a second inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let ((), destroyed) = capture(|| {
        client.destroy_idle_inhibitor(inhibitor);
        fixture.roundtrip(&mut client).expect("a roundtrip");
    });
    let destroyed = destroyed.lines("a client destroyed an idle inhibitor");
    assert_eq!(destroyed.len(), 1);
    assert_eq!(field_names(destroyed[0]), ["pid", "held"]);
    assert_eq!(destroyed[0].field("held"), Some("true"));

    let ((), went) = capture(|| {
        fixture.disconnect(client).expect("the client goes");
        fixture.state_mut().follow_idle(clock.now());
    });
    let went = went.lines("an idle inhibitor went with its surface");
    assert_eq!(went.len(), 1, "the first inhibitor");
    assert_eq!(field_names(went[0]), ["pid"]);
    assert_eq!(went[0].field("pid"), Some(pid.as_str()));
}

/// m3-plan P6b: programs that hold the idleness back over D-Bus (`ScreenSaver.Inhibit`,
/// PowerManagement's too: judgment-log 138) count as a visible inhibitor does, whatever is
/// shown, and the countdown starts again once none does; the census counts their cookies.
#[test]
fn programs_over_dbus_hold_the_notification_back() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let (held, clock) = notified(&mut fixture, &mut client, false);
    let (input, _) = notified(&mut fixture, &mut client, true);
    fixture.state_mut().programs_hold_idle(1);
    fixture.state_mut().programs_hold_idle(2);
    assert_eq!(fixture.census().count(IDLE_DBUS_HOLDS), 2);

    clock.advance(Duration::from_secs(3600));
    follow(&mut fixture, &mut client, &clock);
    assert!(client.idle_events(held).is_empty(), "held back");
    assert_eq!(client.idle_events(input), [IdleEvent::Idled]);

    fixture.state_mut().programs_hold_idle(1);
    follow(&mut fixture, &mut client, &clock);
    assert!(client.idle_events(held).is_empty(), "one still holds");
    fixture.state_mut().programs_hold_idle(0);
    assert_eq!(fixture.census().count(IDLE_DBUS_HOLDS), 0);
    let due = follow(&mut fixture, &mut client, &clock).expect("counting");
    assert_eq!(due, clock.now().checked_add(TIMEOUT).expect("no overflow"));
    clock.set(due);
    follow(&mut fixture, &mut client, &clock);
    assert_eq!(client.idle_events(held), [IdleEvent::Idled]);

    // Nobody can let go of them once the faces are gone.
    fixture.state_mut().programs_hold_idle(1);
    fixture.state_mut().end_portal_sessions();
    assert_eq!(fixture.census().count(IDLE_DBUS_HOLDS), 0);
}

#[test]
fn remote_input_resumes_idle_and_restarts_the_timer() {
    for keyboard in [false, true] {
        let mut f = Fixture::new().unwrap();
        let mut c = f.connect().unwrap();
        let (notification, clock) = notified(&mut f, &mut c, true);
        clock.advance(ms(1));
        follow(&mut f, &mut c, &clock);
        if keyboard {
            c.start_virtual_keyboard().unwrap();
            c.virtual_key(KEY_A, true).unwrap();
        } else {
            c.virtual_pointer(None).unwrap().motion(0, 1., 2.);
        }
        f.roundtrip(&mut c).unwrap();
        assert_eq!(
            c.idle_events(notification),
            [IdleEvent::Idled, IdleEvent::Resumed]
        );
        assert!(f.state_mut().follow_idle(clock.now()).unwrap() > clock.now());
    }
}
