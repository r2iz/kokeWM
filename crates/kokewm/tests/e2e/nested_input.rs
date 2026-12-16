// SPDX-License-Identifier: GPL-3.0-or-later
//! Input through the host (M2 A9, A10; m2-plan 6.4): the virtual pointer and keyboard of
//! the harness's sway (`testkit::host_input`) type and point into the nested kokewm, which
//! reads the keys with its own xkb configuration (`us` here) and hands them to its clients
//! and bindings. Each test waits on what a client received or on kokewm's log, with
//! deadlines; the injector waits for sway with `wl_display.sync`.
//!
//! The host is sway's 1920x1080 output at scale 1, and kokeWM's window fills it at (0, 0),
//! so a point of sway's layout is the same point of kokeWM's output. New windows go to the
//! cascade of the built-in policy: the first at (0, 0), the next at (32, 32).

use std::fs;
use std::path::Path;
use std::time::Duration;

use kokewm_core::testkit::client::{ClientSurface, ClientToplevel, SeatEvent, TestClient};
use kokewm_core::testkit::input_codes::{
    BTN_LEFT, KEY_A, KEY_B, KEY_E, KEY_ENTER, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_Q,
};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::input_client::{INPUT_TIMEOUT, InputClient};
use crate::kokewm::Launch;
use crate::nested_session::{EXIT_TIMEOUT, Host, NestedSession};
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::sway::STILL_ANIMATIONS;
use crate::sway::{HeadlessSway, HostRenderer};
use crate::wire_log;

/// The size of the test windows: the second one's cascade step still leaves each a part
/// of its own.
const WINDOW: (i32, i32) = (200, 150);
/// What the foot test types: capitals and punctuation take Shift.
const TYPED: &str = "Typed into foot by kokeWM: 42!";
/// How long foot may take to start and show its window.
const FOOT_TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(20);

/// Starts sway with its virtual pointer and keyboard, then kokewm in it with `args`, and
/// waits until both entered kokewm's window.
pub(crate) fn session_with_input(artifacts: Artifacts, args: &[&str]) -> NestedSession {
    session_with_input_launched(artifacts, args, Launch::default(), |_| {})
}

/// As [`session_with_input`], with kokewm started as `launch` says and `prepare` run on
/// sway's session before kokewm starts (to put files in its sandbox, say).
pub(crate) fn session_with_input_launched(
    artifacts: Artifacts,
    args: &[&str],
    launch: Launch,
    prepare: impl FnOnce(&HeadlessSway),
) -> NestedSession {
    let mut sway = NestedSession::start_host(&artifacts, host());
    sway.add_input_devices();
    prepare(&sway);
    let s = NestedSession::start_in(sway, artifacts, args, launch);
    wait_for_host_events(
        &s,
        &[("wl_keyboard", "enter", 1), ("wl_pointer", "enter", 1)],
    );
    s
}

/// Waits until kokewm has received, of each (interface, event, n) of `wanted`, at least n
/// events from the host (its `WAYLAND_DEBUG` lines): the host's keyboard and pointer
/// entering its window, say, after which the host sends it what is injected.
pub(crate) fn wait_for_host_events(s: &NestedSession, wanted: &[(&str, &str, usize)]) {
    let received = || {
        let messages = wire_log::messages(&s.kokewm.log());
        wanted.iter().all(|&(interface, event, n)| {
            let count = messages
                .iter()
                .filter(|m| !m.sent && m.interface == interface && m.name == event)
                .count();
            count >= n
        })
    };
    let done = poll(INPUT_TIMEOUT, POLL, || received().then_some(()));
    assert!(
        done.is_some(),
        "kokewm did not receive {wanted:?} from the host within {INPUT_TIMEOUT:?}"
    );
}

fn host() -> Host {
    Host::full_hd(HostRenderer::Gles2, 1.0)
}

/// The buttons `client` received, in order.
fn buttons(client: &TestClient) -> Vec<(u32, bool)> {
    client
        .seat_events()
        .iter()
        .filter_map(|e| match *e {
            SeatEvent::Button { button, pressed } => Some((button, pressed)),
            _ => None,
        })
        .collect()
}

/// Whether the pointer is on `toplevel` at (`x`, `y`) of it, to wl_fixed's precision.
fn pointer_on(client: &TestClient, toplevel: ClientToplevel, (x, y): (f64, f64)) -> bool {
    client.pointer_position().is_some_and(|(on, (px, py))| {
        on == Some(toplevel) && (px - x).abs() <= 1.0 / 256.0 && (py - y).abs() <= 1.0 / 256.0
    })
}

/// Waits until kokewm's log has a line with each of `marks`, and returns it.
fn wait_for_log_line(s: &NestedSession, marks: &[&str]) -> String {
    let found = poll(INPUT_TIMEOUT, POLL, || {
        s.kokewm
            .log()
            .lines()
            .find(|l| marks.iter().all(|m| l.contains(m)))
            .map(str::to_owned)
    });
    found.unwrap_or_else(|| panic!("kokewm logged no line with {marks:?} within {INPUT_TIMEOUT:?}"))
}

/// Waits until `path` exists.
fn wait_for_file(path: &Path, timeout: Duration) {
    let found = poll(timeout, POLL, || path.exists().then_some(()));
    assert!(
        found.is_some(),
        "{} did not appear within {timeout:?}",
        path.display()
    );
}

/// Keys typed on the host reach foot as text: kokewm reads them with its own `us` keymap,
/// which foot gets too, and holds Shift where the injector does. The text never shows in
/// kokewm's log (m2-plan 3.40).
#[test]
fn nested_input_types_into_foot() {
    let artifacts = Artifacts::new("nested_input_types_into_foot");
    let ready = artifacts.path("ready");
    let typed = artifacts.path("typed.txt");
    let foot = format!(
        "foot --config=/dev/null -e sh -c 'touch \"{}\"; IFS= read -r line; printf %s \"$line\" > \"{}\"' >'{}' 2>&1",
        ready.display(),
        typed.display(),
        artifacts.path("foot.log").display()
    );
    let mut s = session_with_input(artifacts, &["--run", &foot]);
    wait_for_file(&ready, FOOT_TIMEOUT);
    let shown = screen::wait_until(&s.sway, FOOT_TIMEOUT, |screen| {
        screen.bounding_box(BACKGROUND).is_some()
    });
    assert!(shown.is_ok(), "foot's window did not show");

    s.sway
        .input()
        .type_text(&format!("{TYPED}\n"))
        .expect("the text is typed");

    let text = poll(INPUT_TIMEOUT, POLL, || {
        fs::read_to_string(&typed).ok().filter(|t| !t.is_empty())
    });
    assert_eq!(text.as_deref(), Some(TYPED));
    assert!(
        !s.kokewm.log().contains(TYPED),
        "kokewm logged the typed text"
    );
    s.close_from_host();
}

/// A click focuses the window under the pointer and raises it, and the window gets the
/// click and the wheel; the pointer lands where the host put it.
#[test]
fn nested_input_click_focuses_and_raises() {
    let artifacts = Artifacts::new("nested_input_click_focuses_and_raises");
    let mut s = session_with_input(artifacts, &[]);
    let mut c = InputClient::connect(&s.kokewm);
    let back = c.map(WINDOW);
    let front = c.map(WINDOW);
    c.until("the front window has the keyboard", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(front))
    });

    s.sway.input().pointer_at(10.5, 20.25).expect("a motion");
    c.until("the pointer is on the back window at (10.5, 20.25)", |c| {
        pointer_on(c, back, (10.5, 20.25))
    });
    s.sway.input().pointer_at(100.0, 100.0).expect("a motion");
    c.until("the front window covers the back one at (100, 100)", |c| {
        pointer_on(c, front, (68.0, 68.0))
    });

    s.sway.input().click(10.0, 10.0).expect("a click");
    c.until("the click focuses the back window", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(back))
            && c.is_activated(back)
            && !c.is_activated(front)
            && buttons(c).len() == 2
    });
    assert_eq!(
        buttons(c.client()),
        [(BTN_LEFT, true), (BTN_LEFT, false)],
        "the window gets the click"
    );
    s.sway.input().pointer_at(100.0, 100.0).expect("a motion");
    c.until("the back window is in front at (100, 100)", |c| {
        pointer_on(c, back, (100.0, 100.0))
    });

    s.sway.input().wheel(2).expect("a wheel turn");
    c.until("the wheel scrolls the back window down", |c| {
        c.seat_events()
            .iter()
            .any(|e| matches!(*e, SeatEvent::Axis { horizontal: false, value } if value > 0.0))
    });
    s.close_from_host();
}

/// The built-in policy's Mod+Q (Mod is Super: sway can pass kokeWM its shortcuts) closes
/// the focused window; the client sees Super, not Q.
#[test]
fn nested_input_mod_q_closes_the_focused_window() {
    let artifacts = Artifacts::new("nested_input_mod_q_closes_the_focused_window");
    let mut s = session_with_input(artifacts, &[]);
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);
    c.until("the window has the keyboard", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(window))
    });

    s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_Q])
        .expect("Super+Q");

    c.until("kokewm asks the window to close", |c| {
        c.close_requested(window)
    });
    c.until("the client has Super's release", |c| c.keys().len() == 2);
    assert_eq!(
        c.client().keys(),
        [(KEY_LEFTMETA, true), (KEY_LEFTMETA, false)]
    );
    s.close_from_host();
}

/// The exit binding of appendix A, Mod+Shift+E, ends the session with exit code 0 on its
/// second press within 2 s (M2 B5): the first only arms it, and the session goes on.
#[test]
fn nested_input_exit_binding_ends_the_session() {
    let artifacts = Artifacts::new("nested_input_exit_binding_ends_the_session");
    let mut s = session_with_input(artifacts, &[]);
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);
    s.sway.input().key_combo(&[KEY_A]).expect("A");
    c.until("the window gets A", |c| c.keys().len() == 2);
    assert!(!c.client().close_requested(window));
    let exit = [KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_E];

    s.sway.input().key_combo(&exit).expect("Super+Shift+E");
    wait_for_log_line(&s, &["press the exit binding again within 2 s to exit"]);
    assert_eq!(s.kokewm.poll_exit(), None, "one press does not exit");
    s.sway
        .input()
        .key_combo(&exit)
        .expect("Super+Shift+E again");

    s.expect_exit(0, EXIT_TIMEOUT);
    wait_for_log_line(&s, &["exiting on a binding"]);
    s.assert_acks_in_order();
}

/// A spawn binding of the configuration starts its program once, as a client of the
/// session, and kokewm reaps it.
#[test]
fn nested_input_spawn_binding_starts_its_program() {
    let artifacts = Artifacts::new("nested_input_spawn_binding_starts_its_program");
    let config = artifacts.path("config");
    let spawned = artifacts.path("spawned");
    fs::create_dir(&config).expect("the configuration directory");
    let bindings = format!(
        "[ime]\nenabled = false\n[bindings]\n\"Mod+Return\" = {{ spawn = [\"sh\", \"-c\", \"echo $WAYLAND_DISPLAY > '{}'\"] }}\n{STILL_ANIMATIONS}",
        spawned.display()
    );
    fs::write(config.join("config.toml"), bindings).expect("the configuration");
    let config = config.to_str().expect("a UTF-8 path").to_owned();
    let mut s = session_with_input(artifacts, &["--config-dir", &config]);
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);
    c.until("the window has the keyboard", |c| {
        c.keyboard_focus() == Some(ClientSurface::Toplevel(window))
    });

    s.sway
        .input()
        .key_combo(&[KEY_LEFTMETA, KEY_ENTER])
        .expect("Super+Return");

    c.until("the client has Super's release", |c| c.keys().len() == 2);
    wait_for_file(&spawned, INPUT_TIMEOUT);
    let started = wait_for_log_line(&s, &["started client", "program=\"sh\""]);
    let pid = started
        .split_once(" pid=")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .expect("the started program's pid")
        .to_owned();
    let exited = wait_for_log_line(&s, &["program exited", &format!("pid={pid} ")]);
    assert!(exited.contains(", 0)"), "{exited}");
    let display = fs::read_to_string(&spawned).expect("the program's file");
    assert_eq!(
        display.trim(),
        s.kokewm.socket(),
        "the program is kokewm's client"
    );
    assert_eq!(
        c.client().keys(),
        [(KEY_LEFTMETA, true), (KEY_LEFTMETA, false)],
        "the client sees Super only"
    );
    s.close_from_host();
}

/// Devices that come after kokewm (spike X1, finding 3): the host seat's capabilities change,
/// kokewm gets the pointer and the keyboard then, and its clients their input.
#[test]
fn nested_input_late_devices_reach_the_clients() {
    let artifacts = Artifacts::new("nested_input_late_devices_reach_the_clients");
    let sway = NestedSession::start_host(&artifacts, host());
    let mut s = NestedSession::start_in(sway, artifacts, &[], Launch::default());
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);

    s.sway.add_input_devices();
    wait_for_host_events(
        &s,
        &[("wl_keyboard", "enter", 1), ("wl_pointer", "enter", 1)],
    );
    s.sway.input().pointer_at(50.0, 40.0).expect("a motion");
    s.sway.input().key_combo(&[KEY_A]).expect("A");

    c.until("the pointer comes to the window", |c| {
        pointer_on(c, window, (50.0, 40.0))
    });
    c.until("the window gets A", |c| c.keys().len() == 2);
    assert_eq!(c.client().keys(), [(KEY_A, true), (KEY_A, false)]);
    s.close_from_host();
}

/// Devices that came late and go while they hold a key and a button: sway then sends the
/// surface two leaves for each (spike X1, finding 4; devices that were there before kokewm
/// get one).
#[test]
fn nested_input_double_leave_releases_once() {
    let artifacts = Artifacts::new("nested_input_double_leave_releases_once");
    let sway = NestedSession::start_host(&artifacts, host());
    let mut s = NestedSession::start_in(sway, artifacts, &[], Launch::default());
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);
    s.sway.add_input_devices();
    wait_for_host_events(
        &s,
        &[("wl_keyboard", "enter", 1), ("wl_pointer", "enter", 1)],
    );

    held_devices_go_and_come_back(&mut s, &mut c, window, 2);
    s.close_from_host();
}

/// Devices that were there before kokewm go and come back, first with nothing held, then
/// while they hold a key and a button.
#[test]
fn nested_input_removed_devices_leave_nothing_held() {
    let artifacts = Artifacts::new("nested_input_removed_devices_leave_nothing_held");
    let mut s = session_with_input(artifacts, &[]);
    let mut c = InputClient::connect(&s.kokewm);
    let window = c.map(WINDOW);

    remove_devices(&mut s);
    wait_for_host_events(
        &s,
        &[("wl_keyboard", "leave", 1), ("wl_pointer", "leave", 1)],
    );
    add_devices(&mut s);
    held_devices_go_and_come_back(&mut s, &mut c, window, 2);
    s.close_from_host();
}

/// Holds A and the left button on `window`, removes the devices, and waits until kokewm
/// has received `leaves` leaves of each from the host in all: the client sees the key and
/// the button released once and keeps the keyboard. Then the devices that come back type
/// and click.
fn held_devices_go_and_come_back(
    s: &mut NestedSession,
    c: &mut InputClient,
    window: ClientToplevel,
    leaves: usize,
) {
    let input = s.sway.input();
    input.key(KEY_A, true).expect("A down");
    input.pointer_at(20.0, 20.0).expect("a motion");
    input.button(BTN_LEFT, true).expect("the button down");
    c.until("the window gets the press and the button", |c| {
        c.keys() == [(KEY_A, true)] && buttons(c) == [(BTN_LEFT, true)]
    });

    remove_devices(s);
    wait_for_host_events(
        s,
        &[
            ("wl_keyboard", "leave", leaves),
            ("wl_pointer", "leave", leaves),
        ],
    );
    c.until("the key and the button are released", |c| {
        c.keys().len() == 2 && buttons(c).len() == 2 && c.pointer_focus().is_none()
    });
    add_devices(s);
    let input = s.sway.input();
    input.key_combo(&[KEY_B]).expect("B");
    input.click(30.0, 30.0).expect("a click");

    c.until("the devices that came back reach the window", |c| {
        c.keys().len() == 4 && buttons(c).len() == 4
    });
    assert_eq!(
        c.client().keys(),
        [(KEY_A, true), (KEY_A, false), (KEY_B, true), (KEY_B, false)]
    );
    assert_eq!(
        buttons(c.client()),
        [
            (BTN_LEFT, true),
            (BTN_LEFT, false),
            (BTN_LEFT, true),
            (BTN_LEFT, false)
        ]
    );
    assert_eq!(
        c.client().keyboard_focus(),
        Some(ClientSurface::Toplevel(window))
    );
}

fn remove_devices(s: &mut NestedSession) {
    let input = s.sway.input();
    input.remove_keyboard().expect("the keyboard goes");
    input.remove_pointer().expect("the pointer goes");
}

/// Adds the devices back, and waits until both entered kokewm's window again.
fn add_devices(s: &mut NestedSession) {
    let entered = |s: &NestedSession, interface: &str| {
        wire_log::messages(&s.kokewm.log())
            .iter()
            .filter(|m| !m.sent && m.interface == interface && m.name == "enter")
            .count()
    };
    let keyboard = entered(s, "wl_keyboard");
    let pointer = entered(s, "wl_pointer");
    let input = s.sway.input();
    input.add_keyboard().expect("the keyboard comes back");
    input.add_pointer().expect("the pointer comes back");
    wait_for_host_events(
        s,
        &[
            ("wl_keyboard", "enter", keyboard + 1),
            ("wl_pointer", "enter", pointer + 1),
        ],
    );
}
