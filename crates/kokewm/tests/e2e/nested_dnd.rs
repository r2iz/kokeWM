// SPDX-License-Identifier: GPL-3.0-or-later
//! A drop on a real file manager in the nested kokewm (M2 A11; the S5 finding of
//! 2026-10-06): dolphin answers a drop of a file with KIO's menu on its window (Move Here,
//! Copy Here, Link Here, Cancel), a popup that grabs the keyboard and the pointer with the
//! serial of dolphin's latest press. The drop gives dolphin's window the focus, so the grab
//! holds and the menu takes the keys; S5's kokewm refused it (dolphin's window had no focus)
//! and the drop did nothing.
//!
//! dolphin runs in the session's sandbox (throwaway HOME and config) and logs its protocol
//! (`WAYLAND_DEBUG=client`); the drag is the test client's, of the file's URI, from its own
//! window. Every wait is on dolphin's log, the test client's round trips or the file system.

use std::fs::{self, File};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::Duration;

use kokewm_core::testkit::client::{SeatEvent, TestClient};
use kokewm_core::testkit::input_codes::{BTN_LEFT, KEY_DOWN, KEY_ENTER};
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::deadline::Deadline;
use crate::input_client::InputClient;
use crate::nested_input::session_with_input;
use crate::nested_session::NestedSession;

/// The test client's window (at the origin, the first window).
const SOURCE_WINDOW: (i32, i32) = (200, 150);
/// Where the drag starts: on the test client's window, left of dolphin's, which the
/// cascade puts at (32, 32).
const DRAG_FROM: (f64, f64) = (16.0, 16.0);
/// Where it is dropped: inside dolphin's view, whatever its size within reason.
const DROP_AT: (f64, f64) = (420.0, 330.0);
const DRAG_STEPS: u32 = 20;
/// How long dolphin may take to start, and each step after.
const DOLPHIN_TIMEOUT: Duration = Duration::from_secs(30);
const STEP_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(20);
const MIME: &str = "text/uri-list";
const FILE: &str = "dropped.txt";

/// A process of the test in its own process group, ended with it.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let group = Pid::from_raw(i32::try_from(self.0.id()).expect("a pid fits in i32"));
        let _ = killpg(group, Signal::SIGTERM);
        let ended =
            Deadline::after(Duration::from_secs(5)).poll(POLL, || self.0.try_wait().ok().flatten());
        if ended.is_none() {
            let _ = killpg(group, Signal::SIGKILL);
            let _ = self.0.wait();
        }
    }
}

/// Starts dolphin on `dir` in the session's sandbox, as a client of the nested kokewm,
/// logging its protocol to `dolphin.log`.
fn start_dolphin(s: &NestedSession, dir: &Path) -> Process {
    let log = File::create(s.artifacts.path("dolphin.log")).expect("the dolphin.log artifact");
    let mut command = s.sway.command("dolphin");
    command
        .arg("--new-window")
        .arg(dir)
        .env("WAYLAND_DISPLAY", s.kokewm.socket())
        .env("WAYLAND_DEBUG", "client")
        .env("QT_QPA_PLATFORM", "wayland")
        .stdout(log.try_clone().expect("the log"))
        .stderr(log)
        .process_group(0);
    s.sway.assert_in_sandbox(&command);
    Process(command.spawn().expect("dolphin starts (package dolphin)"))
}

/// Waits until `done` holds of dolphin's log, the test client answering kokewm all along
/// (it is the drag's source: dolphin reads the dragged data from it).
fn until_dolphin(
    s: &NestedSession,
    c: &mut InputClient,
    what: &str,
    timeout: Duration,
    mut done: impl FnMut(&str) -> bool,
) {
    let path = s.artifacts.path("dolphin.log");
    let reached = Deadline::after(timeout).poll(POLL, || {
        serve(c.client());
        done(&fs::read_to_string(&path).unwrap_or_default()).then_some(())
    });
    assert!(
        reached.is_some(),
        "{what}: not within {timeout:?}; see {}",
        s.artifacts.dir().display()
    );
}

fn serve(client: &mut TestClient) {
    client
        .roundtrip_blocking()
        .expect("the test client's connection to kokewm");
}

/// What became of the drop menu, as dolphin's protocol log tells: the last popup that asked
/// for a grab is the menu.
#[derive(Debug, PartialEq, Eq)]
enum Menu {
    /// No popup asked for a grab yet.
    Absent,
    /// It asked for its grab and was not dismissed yet.
    Asked,
    /// It drew its first buffer.
    Shown,
    /// kokewm dismissed it.
    Dismissed,
}

/// The drop menu in dolphin's protocol log `log`.
fn drop_menu(log: &str) -> Menu {
    let lines: Vec<&str> = log.lines().collect();
    let Some((at, popup)) = lines.iter().enumerate().rev().find_map(|(i, line)| {
        let popup = request_object(line, "xdg_popup")?;
        line.contains(".grab(").then_some((i, popup))
    }) else {
        return Menu::Absent;
    };
    let after = &lines[at..];
    if after
        .iter()
        .any(|l| !l.contains("->") && l.contains(&format!("{popup}.popup_done(")))
    {
        return Menu::Dismissed;
    }
    // `xdg_surface#S.get_popup(new id xdg_popup#P, ...)`, then
    // `get_xdg_surface(new id xdg_surface#S, wl_surface#W)`.
    let surface = lines[..at]
        .iter()
        .rev()
        .find(|l| l.contains(&format!("new id {popup},")))
        .and_then(|l| request_object(l, "xdg_surface"))
        .and_then(|xdg| {
            lines[..at]
                .iter()
                .rev()
                .find(|l| l.contains(&format!("new id {xdg},")))
                .and_then(|l| l.split(", ").nth(1))
                .map(|w| w.trim_end_matches(')').to_owned())
        });
    let shown = surface.is_some_and(|surface| {
        after
            .iter()
            .any(|l| l.contains(&format!("-> {surface}.attach(wl_buffer#")))
    });
    if shown { Menu::Shown } else { Menu::Asked }
}

/// The object a request of `interface` in `line` is sent on (`xdg_popup#61`):
/// libwayland's `-> interface#id.request(...)`.
fn request_object(line: &str, interface: &str) -> Option<String> {
    let rest = line.split("-> ").nth(1)?;
    let object = rest.split('.').next()?;
    object
        .strip_prefix(interface)?
        .starts_with('#')
        .then(|| object.to_owned())
}

/// A file in its own directory, and an empty directory to drop it on, in the sandbox's
/// HOME.
fn directories(s: &NestedSession) -> (PathBuf, PathBuf) {
    let home = s.sway.dir(SandboxDir::Home);
    let (from, to) = (home.join("from"), home.join("to"));
    fs::create_dir_all(&from).expect("a directory");
    fs::create_dir_all(&to).expect("a directory");
    fs::write(from.join(FILE), "kokeWM drop\n").expect("the file");
    (from, to)
}

/// S5: a file dropped on dolphin's window opens KIO's drop menu there, which holds its grab
/// and takes the keys (Down, Return: Move Here); the file goes into dolphin's directory.
#[test]
fn nested_dnd_a_drop_on_dolphin_opens_its_menu_which_takes_the_keys() {
    let mut s = session_with_input(
        Artifacts::new("nested_dnd_a_drop_on_dolphin_opens_its_menu_which_takes_the_keys"),
        &[],
    );
    let (from, to) = directories(&s);
    let mut c = InputClient::connect(&s.kokewm);
    c.client().create_data_device().expect("a data device");
    let window = c.map(SOURCE_WINDOW);
    let dolphin = start_dolphin(&s, &to);
    until_dolphin(
        &s,
        &mut c,
        "dolphin maps its window",
        DOLPHIN_TIMEOUT,
        |log| log.contains(".ack_configure(") && log.contains(".attach(wl_buffer#"),
    );
    // dolphin has had a press, as a window the user works with has: Qt's menus grab with
    // the serial of the latest one.
    s.sway.input().click(DROP_AT.0, DROP_AT.1).expect("a click");
    until_dolphin(&s, &mut c, "dolphin gets the click", STEP_TIMEOUT, |log| {
        log.lines()
            .any(|l| l.contains("wl_pointer#") && l.contains(".button("))
    });

    let input = s.sway.input();
    input
        .pointer_at(DRAG_FROM.0, DRAG_FROM.1)
        .expect("a motion");
    input.button(BTN_LEFT, true).expect("the press");
    c.until("the test client gets the press", |c| {
        c.seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { pressed: true, .. }))
    });
    let uri = format!("file://{}\r\n", from.join(FILE).display());
    c.client()
        .start_drag(window, MIME, uri.as_bytes(), false)
        .expect("the drag");
    for step in 1..=DRAG_STEPS {
        let along = f64::from(step) / f64::from(DRAG_STEPS);
        let at = |a: f64, b: f64| a + (b - a) * along;
        s.sway
            .input()
            .pointer_at(at(DRAG_FROM.0, DROP_AT.0), at(DRAG_FROM.1, DROP_AT.1))
            .expect("a motion");
        serve(c.client());
    }
    let accepted = format!("\"{MIME}\")");
    until_dolphin(&s, &mut c, "dolphin takes the drag", STEP_TIMEOUT, |log| {
        log.lines().any(|l| {
            l.contains("-> wl_data_offer#") && l.contains(".accept(") && l.contains(&accepted)
        })
    });
    s.sway.input().button(BTN_LEFT, false).expect("the release");
    until_dolphin(&s, &mut c, "the drop menu shows", STEP_TIMEOUT, |log| {
        let menu = drop_menu(log);
        assert_ne!(menu, Menu::Dismissed, "kokewm dismissed the drop menu");
        menu == Menu::Shown
    });

    let input = s.sway.input();
    input.key_combo(&[KEY_DOWN]).expect("Down");
    input.key_combo(&[KEY_ENTER]).expect("Return");
    let moved = Deadline::after(STEP_TIMEOUT).poll(POLL, || {
        serve(c.client());
        to.join(FILE).exists().then_some(())
    });
    assert!(
        moved.is_some(),
        "the menu did not move the file; see {}",
        s.artifacts.dir().display()
    );
    assert!(!from.join(FILE).exists(), "Move Here moves the file");
    drop(dolphin);
    s.close_from_host();
}

/// The oracle of the drop menu, on lines as Qt's libwayland prints them.
#[test]
fn the_drop_menu_is_read_from_dolphins_log() {
    let asked = "\
[1] {Default Queue}  -> xdg_wm_base#3.get_xdg_surface(new id xdg_surface#59, wl_surface#39)
[2] {Default Queue}  -> xdg_surface#59.get_popup(new id xdg_popup#61, xdg_surface#32, xdg_positioner#60)
[3] {Default Queue}  -> xdg_popup#61.grab(wl_seat#13, 59)
[4] {Default Queue}  -> wl_surface#39.commit()
";
    assert_eq!(drop_menu(""), Menu::Absent);
    assert_eq!(drop_menu(asked), Menu::Asked);
    let shown =
        format!("{asked}[5] {{Default Queue}}  -> wl_surface#39.attach(wl_buffer#70, 0, 0)\n");
    assert_eq!(drop_menu(&shown), Menu::Shown);
    let dismissed = format!(
        "{asked}[5] {{Default Queue}} xdg_popup#61.popup_done()\n\
         [6] {{Default Queue}}  -> xdg_popup#61.destroy()\n"
    );
    assert_eq!(drop_menu(&dismissed), Menu::Dismissed);
}
