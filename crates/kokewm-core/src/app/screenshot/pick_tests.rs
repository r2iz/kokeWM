// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan X1–X3): a pick against the headless fixture: who has the keyboard and the
//! pointer while it is open, its cover (on the scanout alone), its picture (with no cover in
//! it) of the three forms (an area, a window, a screen), the area of `SelectArea`, and every
//! way it ends: Escape (also while the overview closes), a right click, the lock, leaving the
//! VT, the device's rebuild, an output's going (under the area selected), the caller's going,
//! the lock and the loss while its picture is made; one pick at a time, none while no
//! output is lit, and an overview mode closed first.

use std::path::Path;
use std::time::Duration;

use koke_dbus::mutter::{PickError, PickId, PickKind, PickRequest, PickResult, Picked};
use koke_dbus::{Reply, ReplyError};
use koke_geom::{Framebuffer, Size};
use koke_policy::contract::{Command, GridCell, GroupDecl, GroupId, PolicyOutputId};
use koke_time::{Clock as _, MonoTime};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    Anchor, KeyboardInteractivity,
};

use super::Abort;
use super::limits::PictureSize;
use super::tests::{SMALL_DESKTOP, with_shots_dir};
use crate::app::clock::MonotonicClock;
use crate::app::focus::FocusTarget;
use crate::app::overview::{Mode, Phase as OverviewPhase};
use crate::elements::scene::ScanoutShape;
use crate::output::capture::{CaptureDest, CaptureEncode, HostFormat, HostImage};
use crate::testkit::client::{ClientToplevel, LayerSpec, SeatEvent, ShmContents, TestClient};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::{
    BTN_LEFT, BTN_RIGHT, KEY_A, KEY_E, KEY_ENTER, KEY_ESC, KEY_LEFTMETA,
};
use crate::testkit::log_capture::capture;

const WAIT: Duration = Duration::from_secs(10);

/// A fixture of `outputs` (1 or 2) whose pictures go to a temporary directory, with a
/// client's window focused.
fn desk(outputs: usize) -> (Fixture, TestClient, ClientToplevel, tempfile::TempDir) {
    let fixture = if outputs == 1 {
        Fixture::new()
    } else {
        Fixture::two_outputs()
    };
    desk_of(fixture.expect("a fixture"))
}

/// [`desk`] of `fixture`'s outputs.
fn desk_of(fixture: Fixture) -> (Fixture, TestClient, ClientToplevel, tempfile::TempDir) {
    let (mut fixture, dir) = with_shots_dir(fixture);
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    (fixture, client, toplevel, dir)
}

/// Asks for a pick of `kind` numbered `n`: its caller's reply.
fn begin(fixture: &mut Fixture, n: u64, kind: PickKind) -> Reply<PickResult> {
    let (answer, reply) = Reply::channel();
    fixture.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(n),
            kind,
        },
        answer,
    );
    reply
}

/// The answer `reply` holds now, if one came.
fn answered(reply: Reply<PickResult>) -> Result<PickResult, ReplyError> {
    reply.wait_blocking(Duration::ZERO)
}

/// Whether output `n`'s next frame shows the cover: on its scanout alone, nothing of it in
/// the scene (CP-M6-4's J-4586).
fn covered(fixture: &mut Fixture, n: usize) -> bool {
    let id = fixture.output_ids()[n];
    let scene = fixture.state_mut().scene_for(id);
    assert!(
        scene.overlays.is_empty(),
        "nothing of the cover in the scene"
    );
    !scene.scanout_shapes.is_empty()
}

/// The cover's shapes on output `n`'s next frame.
fn cover_shapes(fixture: &mut Fixture, n: usize) -> Vec<ScanoutShape> {
    let id = fixture.output_ids()[n];
    let scene = fixture.state_mut().scene_for(id);
    scene.scanout_shapes.into_iter().map(|s| s.shape).collect()
}

/// Whether `shapes` frame `rect` (a border just outside it).
fn frames(shapes: &[ScanoutShape], rect: (f64, f64, f64, f64), by: f64) -> bool {
    shapes.iter().any(|s| {
        matches!(*s, ScanoutShape::Border { rect: r, radius, .. }
            if radius == 0.0
                && (r.left(), r.top(), r.right(), r.bottom())
                    == (rect.0 - by, rect.1 - by, rect.0 + rect.2 + by, rect.1 + rect.3 + by))
    })
}

/// The keyboard's events of `events`.
fn keyboard(events: &[SeatEvent]) -> Vec<SeatEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                SeatEvent::KeyboardEnter { .. }
                    | SeatEvent::KeyboardLeave { .. }
                    | SeatEvent::Key { .. }
            )
        })
        .cloned()
        .collect()
}

fn left(toplevel: ClientToplevel) -> SeatEvent {
    SeatEvent::KeyboardLeave {
        surface: Some(toplevel),
    }
}

fn entered(toplevel: ClientToplevel) -> SeatEvent {
    SeatEvent::KeyboardEnter {
        surface: Some(toplevel),
        keys: vec![],
    }
}

/// The captures output `n` carries in its next frame, and whether that frame shows the
/// cover.
fn captures(fixture: &mut Fixture, n: usize) -> (Vec<CaptureEncode>, bool) {
    let id = fixture.output_ids()[n];
    let scene = fixture.state_mut().scene_for(id);
    (scene.captures, !scene.scanout_shapes.is_empty())
}

/// An image of `w` by `h` all of one gray.
fn gray(w: i32, h: i32) -> HostImage {
    HostImage {
        size: Size::<i32, Framebuffer>::new(w, h).unwrap(),
        stride: w as usize * 4,
        bytes: vec![90; w as usize * h as usize * 4],
    }
}

fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).expect("the directory").count()
}

/// The picture's operation is under way: Enter chose it, and its one output's capture is
/// carried (by a frame without the cover).
fn producing(fixture: &mut Fixture) -> Reply<PickResult> {
    let reply = begin(fixture, 1, PickKind::Screenshot);
    fixture.key_combo(&[KEY_ENTER]);
    assert!(!fixture.state().screenshot_owns_input());
    let (carried, cover) = captures(fixture, 0);
    assert_eq!(carried.len(), 1, "the picture rides the output's frame");
    assert!(!cover, "a frame without the cover");
    fixture.settle(&mut []).unwrap();
    reply
}

/// m6-plan 4.6: while a pick is open the keyboard leaves the client and no key reaches it,
/// the cover dims every output; Escape cancels it (`Cancelled`, `(false, "")` on the wire),
/// the cover goes and the keyboard enters the window again.
#[test]
fn escape_cancels_the_pick_and_gives_the_keyboard_back() {
    let (mut fixture, mut client, toplevel, dir) = desk(2);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    assert!(fixture.state().screenshot_owns_input());
    assert_eq!(fixture.state().keyboard_owner(), None);
    assert!(covered(&mut fixture, 0) && covered(&mut fixture, 1));
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(keyboard(&client.take_seat_events()), [left(toplevel)]);

    fixture.key_combo(&[KEY_ESC]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().screenshot_owns_input());
    assert!(!covered(&mut fixture, 0) && !covered(&mut fixture, 1));
    assert_eq!(keyboard(&client.take_seat_events()), [entered(toplevel)]);
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
    assert_eq!(files(dir.path()), 0);
}

/// The pointer is the pick's while it is open: a left click reaches no window and focuses
/// none; a right click cancels it.
#[test]
fn a_right_click_cancels_and_no_click_reaches_a_window() {
    let (mut fixture, mut client, _, _dir) = desk(1);
    fixture.pointer_at(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    // An area's pick, which a click does not end (a picture's takes the window clicked).
    let reply = begin(&mut fixture, 1, PickKind::Area);
    fixture.button(BTN_LEFT, true);
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        !client
            .take_seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "the click reached no window"
    );
    assert!(fixture.state().screenshot_owns_input());
    fixture.button(BTN_RIGHT, true);
    fixture.button(BTN_RIGHT, false);
    assert!(!fixture.state().screenshot_owns_input());
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
}

/// The right click that cancels the pick is the pick's: neither its press nor its release
/// reaches the window under the pointer (its menu does not open), though the pointer is
/// the clients' again once it is cancelled.
#[test]
fn the_right_click_that_cancels_reaches_no_window() {
    let (mut fixture, mut client, _, _dir) = desk(1);
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_RIGHT, true);
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        client
            .take_seat_events()
            .iter()
            .any(|e| matches!(e, SeatEvent::Button { .. })),
        "without a pick the click reaches the window"
    );
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.button(BTN_RIGHT, true);
    fixture.button(BTN_RIGHT, false);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
    let buttons: Vec<SeatEvent> = client
        .take_seat_events()
        .into_iter()
        .filter(|e| matches!(e, SeatEvent::Button { .. }))
        .collect();
    assert_eq!(buttons, [], "the cancelling click reached the window");
}

/// Enter chooses the picture (the whole desktop until X3's selection): the cover goes and
/// the input is the clients' again before the outputs draw it, so the picture is drawn by
/// frames without the cover; once read back it is written and its file is the answer.
#[test]
fn enter_makes_the_picture_without_the_cover() {
    let desktop = Fixture::with_outputs(&SMALL_DESKTOP).expect("a fixture");
    let (mut fixture, mut client, toplevel, dir) = desk_of(desktop);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.key_combo(&[KEY_ENTER]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard(&client.take_seat_events()),
        [left(toplevel), entered(toplevel)]
    );
    let mut drawers = [FakeCaptureDrawer::new(), FakeCaptureDrawer::new()];
    for (n, drawer) in drawers.iter_mut().enumerate() {
        let (carried, cover) = captures(&mut fixture, n);
        let [capture] = &carried[..] else {
            panic!("one capture of output {n}: {carried:?}");
        };
        assert!(
            matches!(
                capture.dest,
                CaptureDest::Host {
                    format: HostFormat::Opaque,
                    ..
                }
            ) && capture.force
        );
        assert!(!capture.cursor);
        assert!(!cover, "output {n} draws the picture without the cover");
        let size = fixture
            .state()
            .output_frame(fixture.output_ids()[n])
            .unwrap();
        let size = size.mode_size();
        drawer.paint(gray(size.w(), size.h()));
        assert_eq!(drawer.draw(carried), 1);
        drawer.complete();
    }
    fixture.settle(&mut []).unwrap();
    let picked = reply.wait_blocking(WAIT).expect("an answer");
    let Ok(Picked::Screenshot(path)) = picked else {
        panic!("a picture: {picked:?}");
    };
    assert_eq!(path.parent(), Some(dir.path()));
    assert!(path.exists());
}

/// The lock cancels an open pick at once (the lock takes the keyboard, no cover over it),
/// and a pick asked while locked fails at once.
#[test]
fn the_lock_cancels_the_pick() {
    let (mut fixture, _client, _, _dir) = desk(1);
    let mut locker = fixture.connect().expect("a lock client");
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(!fixture.state().screenshot_owns_input());
    assert!(!covered(&mut fixture, 0));
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));

    let reply = begin(&mut fixture, 2, PickKind::Screenshot);
    assert!(!fixture.state().screenshot_owns_input());
    assert!(matches!(answered(reply), Ok(Err(PickError::Failed(_)))));
    assert!(matches!(
        fixture.state().keyboard_owner(),
        Some(FocusTarget::Lock(_)) | None
    ));
}

/// Leaving the VT and the device's rebuild cancel an open pick at once; the window gets
/// the keyboard back.
#[test]
fn leaving_the_vt_and_the_rebuild_cancel_the_pick() {
    for vt in [true, false] {
        let (mut fixture, mut client, toplevel, _dir) = desk(1);
        let reply = begin(&mut fixture, 1, PickKind::Screenshot);
        if vt {
            fixture.state_mut().end_pick(Abort::VtLeft);
        } else {
            fixture.state_mut().capture_device_lost();
        }
        assert!(!fixture.state().screenshot_owns_input(), "vt {vt}");
        assert!(!covered(&mut fixture, 0));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            keyboard(&client.take_seat_events()),
            [left(toplevel), entered(toplevel)]
        );
        assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)), "vt {vt}");
    }
}

/// An output's going ends an open pick only under the area selected, or when it was the
/// last (CP-M6-4, J-4583 narrowed): one elsewhere goes and the pick goes on over the outputs
/// left. The picture under way fails if one of its outputs went, and goes on otherwise.
#[test]
fn an_outputs_going_ends_the_pick_only_under_its_area() {
    let (mut fixture, _client, _, _dir) = desk(2);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    let second = fixture.output_ids()[1];
    fixture.remove_output(second);
    assert!(
        fixture.state().screenshot_owns_input(),
        "no area: it goes on"
    );
    assert!(covered(&mut fixture, 0));
    // The fixture keeps its last output's global: the state alone sees it go.
    let first = fixture.output_ids()[0];
    assert!(fixture.state_mut().remove_output(first));
    assert!(
        !fixture.state().screenshot_owns_input(),
        "the last output went"
    );
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));

    for (area, ends) in [
        ((100.0, 100.0, 1300.0, 200.0), true),
        ((10.0, 10.0, 50.0, 50.0), false),
    ] {
        let (mut fixture, _client, _, _dir) = desk(2);
        let reply = begin(&mut fixture, 1, PickKind::Screenshot);
        drag(&mut fixture, area);
        let second = fixture.output_ids()[1];
        fixture.remove_output(second);
        assert_eq!(
            fixture.state().screenshot_owns_input(),
            !ends,
            "an area of {area:?}"
        );
        if ends {
            assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
        } else {
            drop(reply);
        }
    }

    let (mut fixture, _client, _, dir) = desk(2);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.key_combo(&[KEY_ENTER]);
    let second = fixture.output_ids()[1];
    fixture.remove_output(second);
    fixture.settle(&mut []).unwrap();
    assert!(matches!(answered(reply), Ok(Err(PickError::Failed(_)))));
    assert!(
        captures(&mut fixture, 0).0.is_empty(),
        "nothing more is drawn"
    );
    assert_eq!(files(dir.path()), 0);

    let (mut fixture, _client, _, dir) = desk(2);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    drag(&mut fixture, (10.0, 10.0, 50.0, 50.0));
    fixture.key_combo(&[KEY_ENTER]);
    let second = fixture.output_ids()[1];
    fixture.remove_output(second);
    fixture.settle(&mut []).unwrap();
    let (carried, _) = captures(&mut fixture, 0);
    assert_eq!(carried.len(), 1, "the picture of the first output goes on");
    let mut drawer = FakeCaptureDrawer::new();
    drawer.paint(gray(1920, 1200));
    assert_eq!(drawer.draw(carried), 1);
    drawer.complete();
    fixture.settle(&mut []).unwrap();
    let picked = reply.wait_blocking(WAIT).expect("an answer");
    assert!(matches!(picked, Ok(Picked::Screenshot(_))), "{picked:?}");
    assert_eq!(files(dir.path()), 1);
}

/// The caller's going ends the pick without an answer: told by the faces at once
/// (`pick_abandoned`), or found at the loop's next iteration (it stopped waiting); the
/// keyboard is the window's again.
#[test]
fn the_callers_going_ends_the_pick_unanswered() {
    let (mut fixture, _client, _, _dir) = desk(1);
    let reply = begin(&mut fixture, 7, PickKind::Screenshot);
    fixture.state_mut().pick_abandoned(PickId::from_raw(6));
    assert!(fixture.state().screenshot_owns_input(), "another pick's");
    fixture.state_mut().pick_abandoned(PickId::from_raw(7));
    assert!(!fixture.state().screenshot_owns_input());
    assert!(!covered(&mut fixture, 0));
    assert_eq!(answered(reply), Err(ReplyError::Dropped), "no answer");

    let reply = begin(&mut fixture, 8, PickKind::Screenshot);
    drop(reply);
    fixture.settle(&mut []).unwrap();
    assert!(!fixture.state().screenshot_owns_input());
    assert!(matches!(
        fixture.state().keyboard_owner(),
        Some(FocusTarget::Window(_))
    ));
}

/// m6-plan 4.6: the lock and the device's loss while the picture is made, before its output
/// is read back, fail it: nothing rides any more and no file is written; so does the
/// caller's going, unanswered. (Once the outputs are read back, the writer's race with them
/// is `what_ends_a_written_picture_and_its_writer_answer_once_in_either_order`.)
#[test]
fn the_lock_the_loss_and_the_callers_going_while_the_picture_is_made() {
    for way in ["lock", "loss", "caller"] {
        let (mut fixture, _client, _, dir) = desk(1);
        let mut locker = fixture.connect().expect("a lock client");
        let reply = producing(&mut fixture);
        let reply = match way {
            "lock" => {
                locker.lock_session().expect("a lock");
                fixture.roundtrip(&mut locker).expect("a roundtrip");
                Some(reply)
            }
            "loss" => {
                fixture.state_mut().capture_device_lost();
                Some(reply)
            }
            _ => {
                drop(reply);
                None
            }
        };
        fixture.settle(&mut []).unwrap();
        if let Some(reply) = reply {
            assert!(
                matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
                "{way}"
            );
        }
        assert!(
            captures(&mut fixture, 0).0.is_empty(),
            "{way}: nothing rides"
        );
        assert_eq!(files(dir.path()), 0, "{way}");
        let next = begin(&mut fixture, 2, PickKind::Screenshot);
        assert_eq!(
            fixture.state().screenshot_owns_input(),
            way != "lock",
            "{way}: the next pick is no longer busy"
        );
        drop(next);
    }
}

/// CP-M6-4 H1-3: once the outputs are read back, the thread that writes the picture races
/// the lock, the device's loss and the caller's going. Held after its file is written,
/// before it answers: what ends the pick first answers (`Failed`, or nothing to a caller
/// who went), and the writer's file, which nobody takes, is removed; the writer first, its
/// file is the answer and stays, and what ends the pick after answers nothing more. Either
/// way the next pick is not busy.
#[test]
fn what_ends_a_written_picture_and_its_writer_answer_once_in_either_order() {
    for way in ["lock", "loss", "caller"] {
        for writer_first in [false, true] {
            let case = format!("{way}, the writer first: {writer_first}");
            let (mut fixture, _client, _, dir) = desk(1);
            let mut locker = fixture.connect().expect("a lock client");
            let gate = fixture.state_mut().hold_screenshot_writers();
            let reply = begin(&mut fixture, 1, PickKind::Screenshot);
            fixture.key_combo(&[KEY_ENTER]);
            draw_outputs(&mut fixture, &[1]);
            assert!(gate.arrived(1, WAIT), "{case}: the writer wrote its file");
            assert_eq!(files(dir.path()), 1, "{case}");
            let mut reply = Some(reply);
            if writer_first {
                gate.open();
                let got = reply.take().expect("the reply").wait_blocking(WAIT);
                assert!(
                    matches!(got, Ok(Ok(Picked::Screenshot(_)))),
                    "{case}: {got:?}"
                );
            }
            match way {
                "lock" => {
                    locker.lock_session().expect("a lock");
                    fixture.roundtrip(&mut locker).expect("a roundtrip");
                }
                "loss" => fixture.state_mut().capture_device_lost(),
                _ => drop(reply.take()),
            }
            fixture.settle(&mut []).unwrap();
            if let Some(reply) = reply {
                assert!(
                    matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
                    "{case}: what ended the pick answered"
                );
            }
            if !writer_first {
                gate.open();
                let step = Duration::from_millis(5);
                for _ in 0..WAIT.as_millis() / step.as_millis() {
                    if files(dir.path()) == 0 {
                        break;
                    }
                    std::thread::sleep(step);
                }
            }
            assert_eq!(
                files(dir.path()),
                usize::from(writer_first),
                "{case}: the file stays only if it was the answer"
            );
            fixture.settle(&mut []).unwrap();
            let next = begin(&mut fixture, 2, PickKind::Screenshot);
            assert_eq!(
                fixture.state().screenshot_owns_input(),
                way != "lock",
                "{case}: the next pick is not busy"
            );
            drop(next);
        }
    }
}

/// One pick at a time: a second one while the first is open is `Busy`, and the first goes
/// on; once it ended, a new one opens.
#[test]
fn one_pick_at_a_time() {
    let (mut fixture, _client, _, _dir) = desk(1);
    let first = begin(&mut fixture, 1, PickKind::Screenshot);
    let second = begin(&mut fixture, 2, PickKind::Screenshot);
    assert_eq!(answered(second), Ok(Err(PickError::Busy)));
    assert!(fixture.state().screenshot_owns_input());
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(answered(first), Ok(Err(PickError::Cancelled)));
    let third = begin(&mut fixture, 3, PickKind::Screenshot);
    assert!(fixture.state().screenshot_owns_input());
    drop(third);
}

/// The answer X2 and X4 give an area or a color (`ScreenshotOp::pick`, wave 4a audit): the
/// pick that answered ends at the loop's next look (it gives the input back), and the next
/// pick is not refused as busy. (`begin_pick` takes no area yet: the area pick is set up as
/// it would be once active.)
#[test]
fn an_answered_area_pick_leaves_room_for_the_next() {
    let (mut fixture, _client, _, _dir) = desk(1);
    let (answer, reply) = Reply::channel();
    let mut op = super::op::ScreenshotOp::new(
        PickRequest {
            id: PickId::from_raw(1),
            kind: PickKind::Area,
        },
        answer,
    );
    assert!(op.opened());
    fixture.state_mut().screenshots.pick = Some(op);
    assert!(fixture.state().screenshot_owns_input());
    let area = Picked::Area(koke_dbus::mutter::ShotArea {
        x: 1,
        y: 2,
        width: 30,
        height: 40,
    });
    let pick = fixture.state_mut().screenshots.pick.as_mut();
    assert!(pick.expect("the pick").pick(area.clone()));
    fixture.state_mut().follow_pick();
    assert!(
        !fixture.state().screenshot_owns_input(),
        "the input is back"
    );
    assert_eq!(answered(reply), Ok(Ok(area)));
    let next = begin(&mut fixture, 2, PickKind::Screenshot);
    assert!(
        fixture.state().screenshot_owns_input(),
        "the next pick opens, not busy"
    );
    drop(next);
}

/// m6-plan 4.6: an overview mode open when the pick is asked closes first: the pick owns
/// the input from the start (the keyboard never comes back to the window in between), and
/// its cover shows once the mode's closing ended.
#[test]
fn the_pick_starts_once_the_overview_closed() {
    let (mut fixture, mut client, toplevel, _dir) = desk(1);
    let output = open_expo(&mut fixture);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    assert!(matches!(
        fixture.state().overview_phase(),
        OverviewPhase::Closing(_)
    ));
    assert!(fixture.state().screenshot_owns_input());
    fixture.settle(&mut []).unwrap();
    assert!(!covered(&mut fixture, 0), "not while the expo closes");

    let closed = after(MonotonicClock.now(), Duration::from_secs(2));
    fixture.state_mut().scene_at(output, closed);
    assert_eq!(fixture.state().overview_phase(), OverviewPhase::Inactive);
    fixture.settle(&mut []).unwrap();
    assert!(fixture.state().screenshot_owns_input());
    assert!(covered(&mut fixture, 0), "the cover shows once it closed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(keyboard(&client.take_seat_events()), [left(toplevel)]);

    fixture.state_mut().open_expo();
    assert_eq!(
        fixture.state().overview_phase(),
        OverviewPhase::Inactive,
        "no mode opens over a pick"
    );
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
}

/// m6-plan 4.6 on the product path (F; O4's stage 3): the default package's declared expo
/// open when the pick is asked closes first as today's did: the pick owns the input from the
/// start, its cover shows once the mode's closing ended, and no mode opens over the pick.
#[test]
fn the_pick_starts_once_the_declared_expo_closed() {
    let (mut fixture, mut client, toplevel, _dir) = desk(1);
    crate::app::overview::product_tests::product(&mut fixture);
    let output = groups_shown(&mut fixture);
    fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    assert_eq!(
        fixture.state().overview_shown(),
        Some((crate::app::overview::product_tests::EXPO, output)),
        "the declared expo opens"
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard(&client.take_seat_events()).last(),
        Some(&left(toplevel)),
        "the expo took the keyboard"
    );
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    assert!(matches!(
        fixture.state().overview_phase(),
        OverviewPhase::Closing(_)
    ));
    assert!(fixture.state().screenshot_owns_input());
    fixture.settle(&mut []).unwrap();
    assert!(!covered(&mut fixture, 0), "not while the expo closes");

    let closed = after(MonotonicClock.now(), Duration::from_secs(2));
    fixture.state_mut().scene_at(output, closed);
    assert_eq!(fixture.state().overview_phase(), OverviewPhase::Inactive);
    fixture.settle(&mut []).unwrap();
    assert!(fixture.state().screenshot_owns_input());
    assert!(covered(&mut fixture, 0), "the cover shows once it closed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard(&client.take_seat_events()),
        [],
        "the keyboard never came back in between"
    );

    fixture.key_combo(&[KEY_LEFTMETA, KEY_E]);
    assert_eq!(
        fixture.state().overview_phase(),
        OverviewPhase::Inactive,
        "no mode opens over a pick"
    );
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
}

/// Declares two groups on a row of the grid, the first shown on the fixture's output: that
/// output.
fn groups_shown(fixture: &mut Fixture) -> crate::input::OutputId {
    fixture.bypass_trial_markers();
    let output = fixture.output_id();
    let groups = (0..2)
        .map(|i| GroupDecl {
            id: GroupId(i + 1),
            name: format!("{}", i + 1),
            output: None,
            cell: Some(GridCell { column: i, row: 0 }),
        })
        .collect();
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: GroupId(1),
                transition: None,
            },
        ],
        2,
    );
    output
}

/// Opens the expo over two groups on the fixture's output: that output.
fn open_expo(fixture: &mut Fixture) -> crate::input::OutputId {
    let output = groups_shown(fixture);
    fixture.state_mut().open_expo();
    assert_eq!(
        fixture.state().overview_shown(),
        Some((Mode::Expo, output)),
        "the expo opens"
    );
    output
}

/// CP-M6-4 (J-4654 (1)): Escape while the overview a pick closes first is still closing is
/// the pick's: it cancels it, and is not lost to the closing overview.
#[test]
fn escape_cancels_the_pick_while_the_overview_closes() {
    let (mut fixture, _client, _, _dir) = desk(1);
    open_expo(&mut fixture);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    assert!(matches!(
        fixture.state().overview_phase(),
        OverviewPhase::Closing(_)
    ));
    fixture.key_combo(&[KEY_ESC]);
    assert!(!fixture.state().screenshot_owns_input());
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
}

/// CP-M6-4 (J-4654 (2)): a pick asked while no output is lit (kokeWM's VT is away, every
/// output off) fails at once, nothing takes the input; once an output is lit again, a pick
/// opens.
#[test]
fn a_pick_while_no_output_is_lit_fails() {
    let (mut fixture, _client, _, _dir) = desk(2);
    let outputs = fixture.output_ids();
    fixture.state_mut().set_output_lit(outputs[0], false);
    let one_lit = begin(&mut fixture, 1, PickKind::Screenshot);
    assert!(fixture.state().screenshot_owns_input(), "one output is lit");
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(answered(one_lit), Ok(Err(PickError::Cancelled)));
    fixture.state_mut().set_output_lit(outputs[1], false);
    for (n, kind) in [(2, PickKind::Screenshot), (3, PickKind::Area)] {
        let reply = begin(&mut fixture, n, kind);
        assert!(!fixture.state().screenshot_owns_input(), "{kind:?}");
        assert!(
            matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
            "{kind:?}"
        );
    }
    fixture.state_mut().set_output_lit(outputs[1], true);
    let lit = begin(&mut fixture, 4, PickKind::Screenshot);
    assert!(fixture.state().screenshot_owns_input());
    drop(lit);
}

/// Presses the left button at `area`'s top left, drags to its bottom right and lets go.
fn drag(fixture: &mut Fixture, (x, y, w, h): (f64, f64, f64, f64)) {
    fixture.pointer_at(x, y);
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(x + w / 2.0, y + h / 2.0);
    fixture.pointer_at(x + w, y + h);
    fixture.button(BTN_LEFT, false);
}

/// The size of the PNG at `path`.
fn png_size(path: &Path) -> (u32, u32) {
    let file = std::io::BufReader::new(std::fs::File::open(path).expect("the PNG"));
    let info = png::Decoder::new(file).read_info().expect("a PNG");
    (info.info().width, info.info().height)
}

/// Draws the captures each output of the fixture carries in its next frame (`expected[n]` of
/// them on output `n`), and completes them.
fn draw_outputs(fixture: &mut Fixture, expected: &[usize]) {
    let mut drawers: Vec<FakeCaptureDrawer> =
        expected.iter().map(|_| FakeCaptureDrawer::new()).collect();
    for (n, drawer) in drawers.iter_mut().enumerate() {
        let (carried, cover) = captures(fixture, n);
        assert_eq!(carried.len(), expected[n], "output {n}'s captures");
        assert!(!cover, "output {n} draws without the cover");
        if carried.is_empty() {
            continue;
        }
        let mode = fixture
            .state()
            .output_frame(fixture.output_ids()[n])
            .unwrap()
            .mode_size();
        drawer.paint(gray(mode.w(), mode.h()));
        assert_eq!(drawer.draw(carried), 1);
        drawer.complete();
    }
    fixture.settle(&mut []).unwrap();
}

/// The picture a pick answered with: its file.
fn picture(reply: Reply<PickResult>) -> std::path::PathBuf {
    match reply.wait_blocking(WAIT).expect("an answer") {
        Ok(Picked::Screenshot(path)) => path,
        other => panic!("a picture: {other:?}"),
    }
}

/// m6-plan X3 (InteractiveScreenshot's area): a drag selects an area across the outputs of
/// 1.5 and 1; it is held, undimmed, framed with its handles and labelled with the size of
/// its picture (at 1.5, the largest scale under it); Enter takes it: the outputs under it
/// draw, and the picture is the area at 1.5.
#[test]
fn a_dragged_area_is_framed_and_enter_takes_it() {
    let (mut fixture, _client, _, dir) = desk(2);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    drag(&mut fixture, (1200.0, 100.0, 200.0, 100.0));
    assert!(
        fixture.state().screenshot_owns_input(),
        "held, not taken yet"
    );
    for n in 0..2 {
        let shapes = cover_shapes(&mut fixture, n);
        assert!(
            frames(&shapes, (1200.0, 100.0, 200.0, 100.0), 2.0),
            "output {n} frames the area"
        );
    }
    // The label, under the area's middle, lies across both outputs: each draws its strokes
    // that reach it.
    let mut strokes: Vec<ScanoutShape> = Vec::new();
    for n in 0..2 {
        for shape in cover_shapes(&mut fixture, n) {
            if matches!(shape, ScanoutShape::Segment { .. }) && !strokes.contains(&shape) {
                strokes.push(shape);
            }
        }
    }
    assert_eq!(
        strokes.len(),
        5 + 6 + 6 + 2 + 2 + 5 + 6,
        "the label 300 × 150"
    );
    fixture.key_combo(&[KEY_ENTER]);
    assert!(!fixture.state().screenshot_owns_input());
    draw_outputs(&mut fixture, &[1, 1]);
    let path = picture(reply);
    assert_eq!(path.parent(), Some(dir.path()));
    assert_eq!(png_size(&path), (300, 150), "200x100 logical at 1.5");
}

/// m6-plan X3 (the window): with no area selected, the window under the pointer is framed;
/// a click takes it: its frame at its output's scale, drawn by that output alone.
#[test]
fn a_click_takes_the_window_under_it() {
    let (mut fixture, _client, _, _dir) = desk(2);
    let id = fixture.state().window_focus().expect("the window");
    let rect = fixture.state().window_shot_rect(id, true).expect("shown");
    let (x, y) = (
        f64::from(rect.left()) + f64::from(rect.width()) / 2.0,
        f64::from(rect.top()) + f64::from(rect.height()) / 2.0,
    );
    assert!(x < 1280.0, "the window is on the first output");
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.pointer_at(x, y);
    let whole = |r: koke_geom::Rect<i32, koke_geom::GlobalLogical>| {
        let r = r.to_f64();
        (r.left(), r.top(), r.width(), r.height())
    };
    assert!(frames(&cover_shapes(&mut fixture, 0), whole(rect), 3.0));
    fixture.pointer_at(1300.0, 10.0);
    assert!(
        !frames(&cover_shapes(&mut fixture, 0), whole(rect), 3.0),
        "the frame follows the pointer off the window"
    );
    fixture.click(x, y);
    assert!(!fixture.state().screenshot_owns_input());
    draw_outputs(&mut fixture, &[1, 0]);
    let size = PictureSize::of(rect, 1.5).expect("a size");
    assert_eq!(png_size(&picture(reply)), (size.width, size.height));
}

/// m6-plan X3 (the screen): a click where no window is takes the output there, at its own
/// scale, drawn by it alone.
#[test]
fn a_click_off_every_window_takes_that_screen() {
    let (mut fixture, _client, _, _dir) = desk(2);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.click(1900.0, 400.0);
    assert!(!fixture.state().screenshot_owns_input());
    draw_outputs(&mut fixture, &[0, 1]);
    assert_eq!(png_size(&picture(reply)), (1280, 800));
}

/// m6-plan X2 (`SelectArea`): the area dragged out across the outputs of 1.5 and 1 is the
/// answer as the button is let go, in the desktop's logical pixels; a click before selects
/// nothing and no window is framed; the keyboard is the window's again. Escape cancels
/// another.
#[test]
fn select_area_answers_the_area_dragged_across_two_scales() {
    let (mut fixture, mut client, toplevel, dir) = desk(2);
    let id = fixture.state().window_focus().expect("the window");
    let rect = fixture.state().window_shot_rect(id, true).expect("shown");
    let reply = begin(&mut fixture, 1, PickKind::Area);
    let (x, y) = (f64::from(rect.left()) + 5.0, f64::from(rect.top()) + 5.0);
    fixture.click(x, y);
    assert!(
        fixture.state().screenshot_owns_input(),
        "a click selects nothing"
    );
    let shapes = cover_shapes(&mut fixture, 0);
    assert!(
        shapes
            .iter()
            .all(|s| matches!(s, ScanoutShape::Fill { radius, .. } if *radius == 0.0)),
        "the dim alone: no window is framed: {shapes:?}"
    );
    drag(&mut fixture, (1200.0, 700.0, 200.0, 80.0));
    assert!(!fixture.state().screenshot_owns_input());
    assert!(!covered(&mut fixture, 0) && !covered(&mut fixture, 1));
    assert_eq!(
        answered(reply),
        Ok(Ok(Picked::Area(koke_dbus::mutter::ShotArea {
            x: 1200,
            y: 700,
            width: 200,
            height: 80
        })))
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard(&client.take_seat_events()),
        [left(toplevel), entered(toplevel)]
    );
    assert_eq!(files(dir.path()), 0, "an area is no picture");

    let cancelled = begin(&mut fixture, 2, PickKind::Area);
    fixture.key_combo(&[KEY_ESC]);
    assert_eq!(answered(cancelled), Ok(Err(PickError::Cancelled)));
}

fn after(t: MonoTime, d: Duration) -> MonoTime {
    t.checked_add(d).expect("a time")
}

/// m6-plan 4.6: a client that inhibits the shortcuts keeps no key from the pick: Escape
/// still cancels it, and reaches no client.
#[test]
fn escape_reaches_the_pick_while_a_client_inhibits_the_shortcuts() {
    let (mut fixture, mut client, toplevel, _dir) = desk(1);
    client.inhibit_shortcuts(toplevel).expect("an inhibitor");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.key_combo(&[KEY_ESC]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
    assert_eq!(
        keyboard(&client.take_seat_events()),
        [left(toplevel), entered(toplevel)],
        "Escape reached no client"
    );
}

/// CP-M6-4 H1-2 (its right click's half; J-4706's Escape): a right click while the overview
/// mode open when the pick started still closes is the pick's: it cancels the pick, as
/// Escape does then, and is no click of the closing mode's.
#[test]
fn a_right_click_cancels_the_pick_while_the_overview_closes() {
    let (mut fixture, _client, _, _dir) = desk(1);
    open_expo(&mut fixture);
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    assert!(matches!(
        fixture.state().overview_phase(),
        OverviewPhase::Closing(_)
    ));
    fixture.pointer_at(10.0, 10.0);
    fixture.button(BTN_RIGHT, true);
    fixture.button(BTN_RIGHT, false);
    assert!(!fixture.state().screenshot_owns_input());
    assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)));
}

/// J-4722: a right press in the middle of a left drag cancels the pick, as a right click
/// does before it (the press reaches no client either way); letting the buttons go then
/// answers no area, and no client hears them.
#[test]
fn a_right_press_in_the_middle_of_a_drag_cancels_the_pick() {
    for kind in [PickKind::Area, PickKind::Screenshot] {
        let (mut fixture, mut client, _, _dir) = desk(1);
        fixture.pointer_at(10.0, 10.0);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.take_seat_events();
        let reply = begin(&mut fixture, 1, kind);
        fixture.button(BTN_LEFT, true);
        fixture.pointer_at(100.0, 60.0);
        fixture.pointer_at(200.0, 120.0);
        fixture.button(BTN_RIGHT, true);
        assert!(!fixture.state().screenshot_owns_input(), "{kind:?}");
        fixture.button(BTN_RIGHT, false);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(answered(reply), Ok(Err(PickError::Cancelled)), "{kind:?}");
        assert!(
            !client
                .take_seat_events()
                .iter()
                .any(|e| matches!(e, SeatEvent::Button { .. })),
            "{kind:?}: no client heard the buttons"
        );
        assert!(
            captures(&mut fixture, 0).0.is_empty(),
            "{kind:?}: no picture"
        );
    }
}

/// A panel of `layer` on the first output over the top left quarter of `rect`, drawn, with
/// its client.
fn panel_over(
    fixture: &mut Fixture,
    layer: Layer,
    rect: koke_geom::Rect<i32, koke_geom::GlobalLogical>,
) -> TestClient {
    let (w, h) = (rect.width() / 2, rect.height() / 2);
    let mut shell = fixture.connect().expect("a panel's client");
    let spec = LayerSpec {
        layer,
        output: Some("fixture-1".into()),
        size: (w.unsigned_abs(), h.unsigned_abs()),
        anchor: Anchor::Top | Anchor::Left,
        exclusive_zone: 0,
        margin: (rect.top(), 0, 0, rect.left()),
        keyboard: KeyboardInteractivity::None,
    };
    let surface = shell.create_layer_surface(&spec).expect("a layer surface");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    shell.ack_layer_and_attach(surface).expect("a drawn layer");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    shell
}

/// The rectangle `r` as the cover's shapes are matched with.
fn whole(r: koke_geom::Rect<i32, koke_geom::GlobalLogical>) -> (f64, f64, f64, f64) {
    let r = r.to_f64();
    (r.left(), r.top(), r.width(), r.height())
}

/// J-4702 (the panels are no windows), CP-M6-4's second run (`pick_window_at` and the layer
/// shell): a panel of the top layer over a window is what a click there is on, as the
/// clients would have it without the cover: the window under it is not framed, and the
/// click takes the screen; off the panel, the window is framed again.
#[test]
fn a_click_on_a_panel_over_a_window_takes_the_screen() {
    a_click_on_a_panel_of_over_a_window_takes_the_screen(Layer::Top);
}

/// The same with a panel of the overlay layer, which is in front of every window (the
/// audit of CP-M6-4: `pick_window_at`'s first branch).
#[test]
fn a_click_on_an_overlay_panel_over_a_window_takes_the_screen() {
    a_click_on_a_panel_of_over_a_window_takes_the_screen(Layer::Overlay);
}

/// A fullscreen window is in front of the top layer (as the clients have it): a top panel
/// over it does not hide it from the pick, which frames the fullscreen window there (the
/// audit of CP-M6-4: `pick_window_at`'s order).
#[test]
fn a_fullscreen_window_under_a_top_panel_is_framed() {
    let (mut fixture, mut client, toplevel, _dir) = desk(2);
    let id = fixture.state().window_focus().expect("the window");
    client.set_fullscreen(toplevel).expect("fullscreen");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (width, height) = client.last_configure(toplevel).expect("a configure").size;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("a fullscreen buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let rect = fixture.state().window_shot_rect(id, true).expect("shown");
    assert_eq!(
        (rect.width(), rect.height()),
        (width, height),
        "the whole output"
    );
    let _shell = panel_over(&mut fixture, Layer::Top, rect);
    let on_panel = (
        f64::from(rect.left() + rect.width() / 4),
        f64::from(rect.top() + rect.height() / 4),
    );
    let _reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.pointer_at(on_panel.0, on_panel.1);
    assert!(
        frames(&cover_shapes(&mut fixture, 0), whole(rect), 3.0),
        "the fullscreen window is in front of the top panel: it is framed"
    );
}

fn a_click_on_a_panel_of_over_a_window_takes_the_screen(layer: Layer) {
    let (mut fixture, _client, _, _dir) = desk(2);
    let id = fixture.state().window_focus().expect("the window");
    let rect = fixture.state().window_shot_rect(id, true).expect("shown");
    let (w, h) = (rect.width() / 2, rect.height() / 2);
    let _shell = panel_over(&mut fixture, layer, rect);
    assert_eq!(
        fixture.state().window_shot_rect(id, true),
        Some(rect),
        "the panel reserves nothing"
    );
    let (on_panel, on_window) = (
        (
            f64::from(rect.left() + w / 2),
            f64::from(rect.top() + h / 2),
        ),
        (
            f64::from(rect.left() + w + w / 2),
            f64::from(rect.top() + h + h / 2),
        ),
    );
    assert!(
        rect.to_f64()
            .contains_point(koke_geom::Point::new(on_window.0, on_window.1))
    );
    let reply = begin(&mut fixture, 1, PickKind::Screenshot);
    fixture.pointer_at(on_window.0, on_window.1);
    assert!(frames(&cover_shapes(&mut fixture, 0), whole(rect), 3.0));
    fixture.pointer_at(on_panel.0, on_panel.1);
    assert!(
        !frames(&cover_shapes(&mut fixture, 0), whole(rect), 3.0),
        "the panel is in front of the window: no window is framed"
    );
    fixture.click(on_panel.0, on_panel.1);
    assert!(!fixture.state().screenshot_owns_input());
    draw_outputs(&mut fixture, &[1, 0]);
    assert_eq!(
        png_size(&picture(reply)),
        (1920, 1200),
        "the first output, at 1.5"
    );
}

/// m6-s11 2.1 (s11-screenshot, the picture's size as m6-plan 3 の 56 makes it): once a pick's
/// picture is its caller's answer, kokeWM's INFO `a pick's picture is answered` tells the
/// pick's id, the picture's size in pixels and its scale, the area's logical size and the
/// outputs under it (their connectors' names) with their scales; nothing of it while the
/// picture is written and not yet answered, nor for a picture that failed.
#[test]
fn the_answered_picture_is_logged_with_its_size_scale_and_outputs() {
    const ANSWERED: &str = "a pick's picture is answered";
    let (mut fixture, _client, _, _dir) = desk(2);
    let gate = fixture.state_mut().hold_screenshot_writers();
    let (reply, made) = capture(|| {
        let reply = begin(&mut fixture, 4, PickKind::Screenshot);
        drag(&mut fixture, (1200.0, 100.0, 200.0, 100.0));
        fixture.key_combo(&[KEY_ENTER]);
        draw_outputs(&mut fixture, &[1, 1]);
        assert!(gate.arrived(1, WAIT), "the writer wrote its file");
        fixture.settle(&mut []).unwrap();
        reply
    });
    assert!(made.lines(ANSWERED).is_empty(), "not before its answer");
    // CP-M6-R R1-2: s11-screenshot finds a call's picture by its pick's start (its id, its kind).
    let [started] = &made.lines("a pick starts")[..] else {
        panic!("one start: {made:?}");
    };
    crate::testkit::pinned_log::assert_pinned(started, &[]);
    gate.open();
    let path = picture(reply);
    assert_eq!(png_size(&path), (300, 150));
    let ((), told) = capture(|| fixture.settle(&mut []).unwrap());
    let [line] = &told.lines(ANSWERED)[..] else {
        panic!("one line: {told:?}");
    };
    assert_eq!(line.level, tracing::Level::INFO);
    for (field, value) in [
        ("id", "4"),
        ("width", "300"),
        ("height", "150"),
        ("scale", "1.5"),
        ("logical", "200x100"),
        ("outputs", "fixture-1@1.5,fixture-2@1"),
    ] {
        assert_eq!(line.field(field), Some(value), "{field}: {line:?}");
    }
    crate::testkit::pinned_log::assert_pinned(line, &[]);

    let ((), failed) = capture(|| {
        let reply = begin(&mut fixture, 5, PickKind::Screenshot);
        fixture.key_combo(&[KEY_ENTER]);
        let second = fixture.output_ids()[1];
        fixture.remove_output(second);
        fixture.settle(&mut []).unwrap();
        assert!(matches!(answered(reply), Ok(Err(PickError::Failed(_)))));
        fixture.settle(&mut []).unwrap();
    });
    assert!(failed.lines(ANSWERED).is_empty(), "{failed:?}");
}

/// m6-s11 2.1 (s11-screenshot): a quiet loop learns of a pick's picture at once. Its writer
/// wakes the loop once the picture is the answer (the loop's ping: `Runtime::
/// insert_screenshot_wake`), not before, so that the pick ends and `a pick's picture is
/// answered` is logged while the caller still waits for the portal's answer, not at the
/// next input or the second's maintenance (the report reads it within the call's marks).
#[test]
fn the_writer_wakes_the_loop_once_the_picture_is_answered() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (mut fixture, _client, _, _dir) = desk(2);
    let woken = Arc::new(AtomicUsize::new(0));
    let wakes = Arc::clone(&woken);
    fixture.state_mut().set_screenshot_wake(Arc::new(move || {
        wakes.fetch_add(1, Ordering::SeqCst);
    }));
    let gate = fixture.state_mut().hold_screenshot_writers();
    let reply = begin(&mut fixture, 4, PickKind::Screenshot);
    drag(&mut fixture, (1200.0, 100.0, 200.0, 100.0));
    fixture.key_combo(&[KEY_ENTER]);
    draw_outputs(&mut fixture, &[1, 1]);
    assert!(gate.arrived(1, WAIT), "the writer wrote its file");
    assert_eq!(woken.load(Ordering::SeqCst), 0, "not before its answer");
    gate.open();
    let _path = picture(reply);
    for _ in 0..WAIT.as_millis() {
        if woken.load(Ordering::SeqCst) > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(woken.load(Ordering::SeqCst), 1, "woken once it answered");
    let ((), told) = capture(|| fixture.settle(&mut []).unwrap());
    assert_eq!(
        told.lines("a pick's picture is answered").len(),
        1,
        "the woken loop logs it: {told:?}"
    );
}

/// A pick of a picture on `fixture` whose click took the focused window (in the middle of its
/// frame): its caller's reply.
fn click_focused_window(fixture: &mut Fixture, n: u64) -> Reply<PickResult> {
    let id = fixture.state().window_focus().expect("the window");
    let rect = fixture.state().window_shot_rect(id, true).expect("shown");
    let reply = begin(fixture, n, PickKind::Screenshot);
    fixture.click(
        f64::from(rect.left()) + f64::from(rect.width()) / 2.0,
        f64::from(rect.top()) + f64::from(rect.height()) / 2.0,
    );
    assert!(
        !fixture.state().screenshot_owns_input(),
        "the click chose it"
    );
    reply
}

/// Draws whatever each output of `fixture` carries in its next frame, and completes it.
fn draw_carried(fixture: &mut Fixture) {
    for n in 0..fixture.output_ids().len() {
        let (carried, _) = captures(fixture, n);
        if carried.is_empty() {
            continue;
        }
        let mode = fixture
            .state()
            .output_frame(fixture.output_ids()[n])
            .unwrap()
            .mode_size();
        let mut drawer = FakeCaptureDrawer::new();
        drawer.paint(gray(mode.w(), mode.h()));
        assert_eq!(drawer.draw(carried), 1);
        drawer.complete();
    }
    fixture.settle(&mut []).unwrap();
}

/// CP-M6-4 I1-3 (m6-plan 4.6: the target's window going): the window a click took that
/// unmaps or is destroyed before its picture is read back fails the picture (its area would
/// show what lies under it): `Failed`, nothing rides any more and no file is left. Once the
/// picture is written first, its going changes nothing (one answer, the picture); another
/// window's going leaves the picture be.
#[test]
fn a_clicked_window_that_goes_before_it_is_drawn_fails_the_picture() {
    for way in ["unmap", "destroy"] {
        let (mut fixture, mut client, toplevel, dir) = desk(2);
        let reply = click_focused_window(&mut fixture, 1);
        match way {
            "unmap" => client.unmap(toplevel),
            _ => client.destroy_toplevel(toplevel),
        }
        .expect(way);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.settle(&mut []).unwrap();
        assert!(
            matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
            "{way}"
        );
        assert!(
            captures(&mut fixture, 0).0.is_empty() && captures(&mut fixture, 1).0.is_empty(),
            "{way}: nothing rides"
        );
        assert_eq!(files(dir.path()), 0, "{way}");
    }

    let (mut fixture, mut client, toplevel, dir) = desk(2);
    let gate = fixture.state_mut().hold_screenshot_writers();
    let reply = click_focused_window(&mut fixture, 1);
    draw_carried(&mut fixture);
    assert!(gate.arrived(1, WAIT), "the writer wrote its file");
    client.unmap(toplevel).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut []).unwrap();
    gate.open();
    let _written = picture(reply);
    fixture.settle(&mut []).unwrap();
    assert_eq!(
        files(dir.path()),
        1,
        "the picture written first is the answer"
    );

    let (mut fixture, mut client, first, dir) = desk(2);
    let mut other = fixture.connect().expect("another client");
    let _front = fixture.map_toplevel(&mut other).expect("a window in front");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let reply = click_focused_window(&mut fixture, 1);
    client.unmap(first).expect("the other window unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut []).unwrap();
    draw_carried(&mut fixture);
    let _written = picture(reply);
    assert_eq!(files(dir.path()), 1, "another window's going");
}

/// J-5088 (4) (m6-plan 4.6: the target's window going): the window a click took that is
/// hidden another way before its picture is read back (its client minimizes it, the policy
/// puts it into a group its output does not show or hides it) fails the picture as its unmap
/// does (its area would show what lies under it): `Failed`, nothing rides any more and no
/// file is left.
#[test]
fn a_clicked_window_hidden_before_it_is_drawn_fails_the_picture() {
    for way in ["minimize", "group", "policy"] {
        let (mut fixture, mut client, toplevel, dir) = desk(1);
        let output = fixture.output_id();
        let groups = (0..2)
            .map(|i| GroupDecl {
                id: GroupId(i + 1),
                name: format!("{}", i + 1),
                output: None,
                cell: Some(GridCell { column: i, row: 0 }),
            })
            .collect();
        fixture.state_mut().apply_commands(
            vec![
                Command::DeclareGroups(groups),
                Command::ActivateGroup {
                    output: PolicyOutputId(output.0),
                    group: GroupId(1),
                    transition: None,
                },
            ],
            2,
        );
        fixture.settle(&mut []).unwrap();
        let id = fixture.state().window_focus().expect("the window");
        let reply = click_focused_window(&mut fixture, 1);
        let window = crate::app::policy::bridge::policy_window(id);
        match way {
            "minimize" => {
                client.set_minimized(toplevel).expect(way);
                fixture.roundtrip(&mut client).expect("a roundtrip");
            }
            "group" => fixture.state_mut().apply_commands(
                vec![Command::SetGroup {
                    id: window,
                    group: Some(GroupId(2)),
                }],
                2,
            ),
            _ => fixture.state_mut().apply_commands(
                vec![Command::SetVisible {
                    id: window,
                    visible: false,
                }],
                2,
            ),
        }
        fixture.settle(&mut []).unwrap();
        assert!(
            fixture.state().windows().shown_at(id).is_none(),
            "{way}: hidden"
        );
        assert!(
            matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
            "{way}"
        );
        assert!(
            captures(&mut fixture, 0).0.is_empty(),
            "{way}: nothing rides"
        );
        assert_eq!(files(dir.path()), 0, "{way}");
    }
}

/// CP-M6-R B3-1 (J-5161, m6-plan 4.6): the window a click took that is hidden by one of the
/// policy's batches and shown again by the next, both within one turn of the loop (before it
/// looks at the shots), fails the picture as if it stayed hidden: each batch's end looks at
/// the shots. `Failed`, nothing rides and no file is left; hidden and shown again within one
/// batch, it was never hidden at a batch's end (see the last way).
#[test]
fn a_clicked_window_hidden_and_shown_again_before_it_is_drawn_fails_the_picture() {
    for way in ["policy", "group", "minimize", "within one batch"] {
        let (mut fixture, _client, _toplevel, dir) = desk(1);
        let output = fixture.output_id();
        let groups = (0..2)
            .map(|i| GroupDecl {
                id: GroupId(i + 1),
                name: format!("{}", i + 1),
                output: None,
                cell: Some(GridCell { column: i, row: 0 }),
            })
            .collect();
        fixture.state_mut().apply_commands(
            vec![
                Command::DeclareGroups(groups),
                Command::ActivateGroup {
                    output: PolicyOutputId(output.0),
                    group: GroupId(1),
                    transition: None,
                },
            ],
            2,
        );
        fixture.settle(&mut []).unwrap();
        let id = fixture.state().window_focus().expect("the window");
        let reply = click_focused_window(&mut fixture, 1);
        let window = crate::app::policy::bridge::policy_window(id);
        let visible = |visible| Command::SetVisible {
            id: window,
            visible,
        };
        let group = |group| Command::SetGroup {
            id: window,
            group: Some(GroupId(group)),
        };
        let minimized = |minimized| Command::SetMinimized {
            id: window,
            minimized,
            transition: None,
        };
        let batches = match way {
            "policy" => vec![vec![visible(false)], vec![visible(true)]],
            "group" => vec![vec![group(2)], vec![group(1)]],
            "minimize" => vec![vec![minimized(true)], vec![minimized(false)]],
            _ => vec![vec![visible(false), visible(true)]],
        };
        for batch in batches {
            fixture.state_mut().apply_commands(batch, 2);
        }
        assert!(
            fixture.state().windows().shown_at(id).is_some(),
            "{way}: shown again"
        );
        fixture.settle(&mut []).unwrap();
        if way == "within one batch" {
            draw_carried(&mut fixture);
            let _written = picture(reply);
            assert_eq!(files(dir.path()), 1, "{way}: written");
            continue;
        }
        assert!(
            matches!(answered(reply), Ok(Err(PickError::Failed(_)))),
            "{way}"
        );
        assert!(
            captures(&mut fixture, 0).0.is_empty(),
            "{way}: nothing rides"
        );
        assert_eq!(files(dir.path()), 0, "{way}");
    }
}

/// CP-M6-R B3-1, its held placements (the verifier's case): the window a click took that a
/// batch which waited for its size moves where its group is hidden (onto an output showing
/// another group), and the next batch of the same turn of the loop brings back, fails the
/// picture as if it stayed hidden: the end of a held batch's application looks at the shots
/// as a batch's end does. `Failed`, nothing rides and no file is left.
#[test]
fn a_clicked_window_a_held_place_hides_and_the_next_batch_shows_fails_the_picture() {
    use koke_policy::contract::Rect as PolicyRect;

    let (mut fixture, _client, _toplevel, dir) = desk(2);
    let outputs = fixture.output_ids();
    let groups = (0..2)
        .map(|i| GroupDecl {
            id: GroupId(i + 1),
            name: format!("{}", i + 1),
            output: None,
            cell: Some(GridCell { column: i, row: 0 }),
        })
        .collect();
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            Command::ActivateGroup {
                output: PolicyOutputId(outputs[0].0),
                group: GroupId(1),
                transition: None,
            },
            Command::ActivateGroup {
                output: PolicyOutputId(outputs[1].0),
                group: GroupId(2),
                transition: None,
            },
        ],
        2,
    );
    fixture.settle(&mut []).unwrap();
    let id = fixture.state().window_focus().expect("the window");
    fixture.state_mut().apply_commands(
        vec![Command::SetGroup {
            id: crate::app::policy::bridge::policy_window(id),
            group: Some(GroupId(1)),
        }],
        2,
    );
    fixture.settle(&mut []).unwrap();
    let home = fixture.state().windows().rect(id).expect("placed");
    let right = fixture
        .state()
        .output_frame(outputs[1])
        .expect("the right output")
        .logical_rect()
        .to_f64();
    let reply = click_focused_window(&mut fixture, 1);
    let window = crate::app::policy::bridge::policy_window(id);
    // A place with another size waits for the client's commit, here its deadline.
    fixture.state_mut().apply_commands(
        vec![Command::Place {
            id: window,
            rect: PolicyRect {
                x: right.left() + 10.0,
                y: right.top() + 10.0,
                width: home.size().w() + 20.0,
                height: home.size().h() + 20.0,
            },
            transition: None,
        }],
        2,
    );
    assert!(
        fixture.state().windows().shown_at(id).is_some(),
        "shown while the place waits"
    );
    let deadline = fixture.state().txn_deadline().expect("the place waits");
    fixture.state_mut().apply_due_batches(deadline);
    assert!(
        fixture.state().windows().shown_at(id).is_none(),
        "hidden by its group on the right output: {:?} {:?} {:?} {:?}",
        fixture.state().windows().rect(id),
        fixture.state().windows().group(id),
        fixture.state().windows().output_of(id),
        fixture.state().windows().shown_group(outputs[1]),
    );
    fixture.state_mut().apply_commands(
        vec![Command::Place {
            id: window,
            rect: PolicyRect {
                x: home.left(),
                y: home.top(),
                width: home.size().w(),
                height: home.size().h(),
            },
            transition: None,
        }],
        2,
    );
    assert!(
        fixture.state().windows().shown_at(id).is_some(),
        "shown again"
    );
    fixture.settle(&mut []).unwrap();
    assert!(matches!(answered(reply), Ok(Err(PickError::Failed(_)))));
    assert!(captures(&mut fixture, 0).0.is_empty(), "nothing rides");
    assert_eq!(files(dir.path()), 0);
}

/// CP-M6-4 I1-4: the label of an area at the bottom of the shorter of two outputs of
/// different heights (1920x1080 left of 2560x1440) goes inside the area on that output, not
/// under it past that output's bottom, where no output shows it: its background lies on an
/// output.
#[test]
fn the_label_of_an_area_at_a_shorter_outputs_bottom_shows_on_it() {
    let mut fixture = Fixture::with_outputs(&[
        OutputSpec {
            mode: (1920, 1080),
            scale: 120,
        },
        OutputSpec {
            mode: (2560, 1440),
            scale: 120,
        },
    ])
    .expect("a fixture");
    let _reply = begin(&mut fixture, 1, PickKind::Screenshot);
    drag(&mut fixture, (100.0, 900.0, 400.0, 170.0));
    assert!(fixture.state().screenshot_owns_input(), "held");
    let outputs: Vec<koke_geom::Rect<f64, koke_geom::GlobalLogical>> = fixture
        .output_ids()
        .iter()
        .map(|&id| {
            fixture
                .state()
                .output_frame(id)
                .unwrap()
                .logical_rect()
                .to_f64()
        })
        .collect();
    let mut backs = Vec::new();
    for n in 0..2 {
        for shape in cover_shapes(&mut fixture, n) {
            if let ScanoutShape::Fill { rect, radius, .. } = shape
                && radius == 4.0
            {
                backs.push(rect);
            }
        }
    }
    assert!(!backs.is_empty(), "the label shows on an output");
    for back in backs {
        assert!(
            outputs.iter().any(|o| o.left() <= back.left()
                && back.right() <= o.right()
                && o.top() <= back.top()
                && back.bottom() <= o.bottom()),
            "the label's background {back:?} lies on an output of {outputs:?}"
        );
    }
}

#[test]
fn a_policy_warp_leaves_the_pointer_with_the_screenshot_pick() {
    use koke_policy::contract::Point;

    let (mut fixture, _client, _, _dir) = desk(1);
    fixture.pointer_at(10.0, 10.0);
    let _reply = begin(&mut fixture, 1, PickKind::Screenshot);
    assert!(fixture.state().screenshot_owns_input());
    let before = fixture.state().pointer_location();
    fixture
        .state_mut()
        .apply_commands(vec![Command::WarpCursor(Point { x: 640.0, y: 400.0 })], 6);
    assert_eq!(fixture.state().pointer_location(), before);
    assert!(fixture.state().screenshot_owns_input());
}
