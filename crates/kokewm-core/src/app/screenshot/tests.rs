// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m3-plan P6a): screenshots through the capture engine on fake drawers: what each
//! output is asked to draw, the file written, the shots that cannot be taken, and those
//! whose capture is dropped, whose device is lost or whose caller stopped waiting.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_dbus::mutter::{ShotArea, ShotKind, ShotName, ShotRequest, ShotResult};
use koke_dbus::{Reply, ReplyError};
use koke_geom::{Framebuffer, Rect, Size};

use super::limits::readback_bytes;
use crate::output::capture::{CaptureDest, CaptureEncode, HostFormat, HostImage};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fixture::{Fixture, OutputSpec};

const WAIT: Duration = Duration::from_secs(10);

/// [`Fixture::two_outputs`] at a tenth of its size, for the tests that write the whole desktop: a
/// debug build works some 5 s on the picture of that one, half of what they wait.
pub(super) const SMALL_DESKTOP: [OutputSpec; 2] = [
    OutputSpec {
        mode: (192, 120),
        scale: 180,
    },
    OutputSpec {
        mode: (128, 80),
        scale: 120,
    },
];

/// A fixture whose shots go to a temporary directory.
fn fixture(outputs: usize) -> (Fixture, tempfile::TempDir) {
    let fixture = if outputs == 1 {
        Fixture::new()
    } else {
        Fixture::two_outputs()
    };
    with_shots_dir(fixture.expect("a fixture"))
}

/// `fixture` with a temporary directory its shots go to, in memory: a file synced on a busy disk
/// takes seconds.
pub(super) fn with_shots_dir(mut fixture: Fixture) -> (Fixture, tempfile::TempDir) {
    let dir = tempfile::tempdir_in("/dev/shm").expect("a directory");
    fixture
        .state_mut()
        .set_screenshot_dir(dir.path().to_owned());
    (fixture, dir)
}

fn request(kind: ShotKind, include_cursor: bool) -> ShotRequest {
    ShotRequest {
        kind,
        include_cursor,
        name: ShotName::parse("Screenshot").expect("a name"),
    }
}

/// Asks for `request`: its reply.
fn shoot(fixture: &mut Fixture, request: ShotRequest) -> Reply<ShotResult> {
    let (answer, reply) = Reply::channel();
    fixture.state_mut().take_screenshot(request, answer);
    reply
}

/// An image of the size `w` by `h` all of `rgb`.
fn solid(w: i32, h: i32, rgb: [u8; 3]) -> HostImage {
    let stride = w as usize * 4;
    let mut bytes = Vec::with_capacity(stride * h as usize);
    for _ in 0..w * h {
        bytes.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 0]);
    }
    HostImage {
        size: Size::<i32, Framebuffer>::new(w, h).unwrap(),
        stride,
        bytes,
    }
}

/// The captures output `n` of `fixture` carries in its next frame.
fn captures(fixture: &mut Fixture, n: usize) -> Vec<CaptureEncode> {
    let id = fixture.output_ids()[n];
    fixture.state_mut().scene_for(id).captures
}

/// The PNG at `path`: its size and RGBA rows.
fn read_png(path: &Path) -> (u32, u32, Vec<u8>) {
    let decoder = png::Decoder::new(BufReader::new(File::open(path).expect("the file")));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buf = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut buf).expect("a frame");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

/// The RGB of the PNG's pixel `(x, y)`, which is opaque.
fn rgb_at(png: &(u32, u32, Vec<u8>), x: u32, y: u32) -> [u8; 3] {
    let at = ((y * png.0 + x) * 4) as usize;
    assert_eq!(png.2[at + 3], u8::MAX, "({x}, {y}) is opaque");
    png.2[at..at + 3].try_into().unwrap()
}

/// Draws output `n`'s carried captures with `drawer` painting `image`, and completes them.
fn draw(fixture: &mut Fixture, n: usize, drawer: &mut FakeCaptureDrawer, image: HostImage) {
    let carried = captures(fixture, n);
    drawer.paint(image);
    assert_eq!(drawer.draw(carried), 1, "output {n} draws the shot");
    drawer.complete();
}

/// m3-plan P6a: the screen's shot asks each output for a forced capture into memory (the
/// cursor as asked), and once both are read back writes `Screenshot.png`: the desktop at
/// the larger scale (1.5), each output's pixels where it is.
#[test]
fn the_screen_is_drawn_by_each_output_and_written_to_a_new_file() {
    let desktop = Fixture::with_outputs(&SMALL_DESKTOP).expect("a fixture");
    let (mut fixture, dir) = with_shots_dir(desktop);
    fixture.state_mut().take_redraw();
    let reply = shoot(&mut fixture, request(ShotKind::Screen, true));
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "the shot asks the outputs to draw"
    );
    for n in 0..2 {
        let carried = captures(&mut fixture, n);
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
            ),
            "an output's scene is read back opaque"
        );
        assert!(capture.force && capture.cursor && capture.since.is_none());
    }
    assert!(captures(&mut fixture, 0).is_empty(), "each rides once");

    // The captures were taken above and dropped unanswered: they ride again.
    fixture.settle(&mut []).unwrap();
    let mut first = FakeCaptureDrawer::new();
    let mut second = FakeCaptureDrawer::new();
    draw(&mut fixture, 0, &mut first, solid(192, 120, [200, 10, 10]));
    draw(&mut fixture, 1, &mut second, solid(128, 80, [10, 200, 10]));
    fixture.settle(&mut []).unwrap();

    let written = reply
        .wait_blocking(WAIT)
        .expect("an answer")
        .expect("written");
    assert_eq!(written, dir.path().join("Screenshot.png"));
    let png = read_png(&written);
    assert_eq!((png.0, png.1), (384, 120), "256x80 logical at 1.5");
    assert_eq!(rgb_at(&png, 0, 0), [200, 10, 10]);
    assert_eq!(rgb_at(&png, 191, 119), [200, 10, 10]);
    assert_eq!(rgb_at(&png, 192, 0), [10, 200, 10]);
    assert_eq!(rgb_at(&png, 383, 119), [10, 200, 10]);
}

/// An area is cut out of the outputs under it, at their scale: here only the first.
#[test]
fn an_area_is_cut_out_of_the_outputs_under_it() {
    let (mut fixture, dir) = fixture(2);
    let area = ShotArea {
        x: 10,
        y: 20,
        width: 30,
        height: 40,
    };
    let reply = shoot(&mut fixture, request(ShotKind::Area(area), false));
    assert_eq!(
        fixture.state().screenshots.in_flight.bytes(),
        2 * readback_bytes(45, 60),
        "the area's pixels read back and its picture"
    );
    let carried = captures(&mut fixture, 0);
    assert!(
        matches!(&carried[..], [CaptureEncode { dest: CaptureDest::Host { crop, .. }, .. }]
            if *crop == Rect::from_edges(15, 30, 60, 90).ok()),
        "the area's pixels alone: {carried:?}"
    );
    let mut first = FakeCaptureDrawer::new();
    first.paint(solid(1920, 1200, [1, 2, 3]));
    assert_eq!(first.draw(carried), 1);
    first.complete();
    assert!(
        captures(&mut fixture, 1).is_empty(),
        "the second is not under it"
    );
    fixture.settle(&mut []).unwrap();
    let written = reply.wait_blocking(WAIT).unwrap().unwrap();
    assert_eq!(written, dir.path().join("Screenshot.png"));
    let png = read_png(&written);
    assert_eq!((png.0, png.1), (45, 60));
    assert_eq!(rgb_at(&png, 44, 59), [1, 2, 3]);
}

/// The window's shot is the focused window's geometry (64x48 at 1), or its frame.
#[test]
fn the_window_shot_is_the_focused_windows_rectangle() {
    let (mut fixture, _dir) = fixture(1);
    let mut app = fixture.connect().unwrap();
    let _toplevel = fixture.map_toplevel(&mut app).unwrap();
    fixture.settle(&mut [&mut app]).unwrap();
    assert!(fixture.state().window_focus().is_some());
    let reply = shoot(
        &mut fixture,
        request(
            ShotKind::Window {
                include_frame: false,
            },
            false,
        ),
    );
    let mut drawer = FakeCaptureDrawer::new();
    draw(&mut fixture, 0, &mut drawer, solid(1280, 800, [9, 9, 9]));
    fixture.settle(&mut [&mut app]).unwrap();
    let written = reply.wait_blocking(WAIT).unwrap().unwrap();
    let png = read_png(&written);
    assert_eq!((png.0, png.1), (64, 48));
}

/// A shot of nothing fails at once: no window focused, an area off every output.
#[test]
fn a_shot_of_nothing_fails_at_once() {
    let (mut fixture, dir) = fixture(1);
    let window = shoot(
        &mut fixture,
        request(
            ShotKind::Window {
                include_frame: true,
            },
            false,
        ),
    );
    assert!(window.wait_blocking(Duration::ZERO).unwrap().is_err());
    let off = ShotArea {
        x: 5000,
        y: 0,
        width: 10,
        height: 10,
    };
    let area = shoot(&mut fixture, request(ShotKind::Area(off), false));
    assert!(area.wait_blocking(Duration::ZERO).unwrap().is_err());
    assert!(captures(&mut fixture, 0).is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// A capture the device's loss took rides again on the new device, and the shot is
/// written from it.
#[test]
fn a_capture_lost_with_the_device_rides_again() {
    let (mut fixture, _dir) = fixture(1);
    let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
    let mut drawer = FakeCaptureDrawer::new();
    let carried = captures(&mut fixture, 0);
    drawer.paint(solid(1280, 800, [5, 5, 5]));
    assert_eq!(drawer.draw(carried), 1);
    fixture.settle(&mut []).unwrap();
    drawer.lose();
    fixture.state_mut().capture_device_lost();
    fixture.settle(&mut []).unwrap();
    draw(&mut fixture, 0, &mut drawer, solid(1280, 800, [6, 6, 6]));
    fixture.settle(&mut []).unwrap();
    let written: PathBuf = reply.wait_blocking(WAIT).unwrap().unwrap();
    assert_eq!(rgb_at(&read_png(&written), 0, 0), [6, 6, 6]);
}

/// A caller that stopped waiting ends its shot: nothing more is drawn for it.
#[test]
fn a_shot_nobody_waits_for_ends() {
    let (mut fixture, dir) = fixture(1);
    let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
    drop(reply);
    fixture.settle(&mut []).unwrap();
    assert!(captures(&mut fixture, 0).is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// m6-plan 3 の 56: a shot whose picture would be past the limits fails at once, before
/// anything is drawn: a side of 16,385 pixels fails, one of 16,384 is taken; 16,384 by
/// 4,096 (64 Mi pixels, and with its output's read back pixels exactly the 512 MiB the shots
/// under way may hold) is taken, one row more fails.
#[test]
fn a_shot_past_the_size_limits_fails_at_once() {
    for ((width, height), taken, why) in [
        ((16_384, 2), true, ""),
        ((16_385, 2), false, "16384"),
        ((16_384, 4_096), true, ""),
        ((16_384, 4_097), false, "67108864"),
    ] {
        let mut fixture = Fixture::with_outputs(&[OutputSpec {
            mode: (width, height),
            scale: 120,
        }])
        .expect("a fixture");
        let dir = tempfile::tempdir().expect("a directory");
        fixture
            .state_mut()
            .set_screenshot_dir(dir.path().to_owned());
        let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
        let size = (width, height);
        assert_eq!(
            captures(&mut fixture, 0).len(),
            usize::from(taken),
            "{size:?}"
        );
        let answer = reply.wait_blocking(Duration::ZERO);
        if taken {
            assert!(
                matches!(answer, Err(ReplyError::TimedOut(_))),
                "{size:?}: {answer:?}"
            );
        } else {
            assert!(
                matches!(&answer, Ok(Err(e)) if e.0.contains(why)),
                "{size:?}: {answer:?}"
            );
        }
    }
}

/// R-X32-3 (CP-M6-4's second run): the screen's shot over outputs of mixed scales whose
/// picture would be past the longest side at the largest scale (12,000 logical px at 1
/// beside 1,000 at 2: 26,000 pixels at 2) is taken at the largest scale it fits at (1),
/// not refused: each output draws, and the picture is the desktop at 1.
#[test]
fn the_screen_of_mixed_scales_past_the_limits_at_the_largest_is_taken_at_a_smaller_one() {
    let desktop = Fixture::with_outputs(&[
        OutputSpec {
            mode: (12_000, 10),
            scale: 120,
        },
        OutputSpec {
            mode: (2_000, 10),
            scale: 240,
        },
    ])
    .expect("a fixture");
    let (mut fixture, _dir) = with_shots_dir(desktop);
    let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
    let mut drawers = [FakeCaptureDrawer::new(), FakeCaptureDrawer::new()];
    for (n, (drawer, mode)) in drawers
        .iter_mut()
        .zip([(12_000, 10), (2_000, 10)])
        .enumerate()
    {
        draw(&mut fixture, n, drawer, solid(mode.0, mode.1, [10, 20, 30]));
    }
    fixture.settle(&mut []).unwrap();
    let path = reply
        .wait_blocking(WAIT)
        .expect("an answer")
        .expect("the picture");
    let png = read_png(&path);
    assert_eq!((png.0, png.1), (13_000, 10), "the desktop at 1");
    assert_eq!(
        rgb_at(&png, 12_500, 2),
        [10, 20, 30],
        "the output at 2, at 1"
    );
}

/// m6-plan 3 の 56: the shots under way hold at most 512 MiB of read back pixels and
/// pictures: each of these holds 1920x1200 and 1280x800 read back and its 3840x1200 picture,
/// four bytes a pixel (31,744,000 bytes), so 16 fit and the 17th fails at once; once a shot
/// ends, what it held is free again.
#[test]
fn the_shots_under_way_hold_at_most_512_mib() {
    let (mut fixture, _dir) = fixture(2);
    let mut replies: Vec<Reply<ShotResult>> = (0..16)
        .map(|_| shoot(&mut fixture, request(ShotKind::Screen, false)))
        .collect();
    let over = shoot(&mut fixture, request(ShotKind::Screen, false));
    let answer = over.wait_blocking(Duration::ZERO);
    assert!(
        matches!(&answer, Ok(Err(e)) if e.0.contains("536870912")),
        "{answer:?}"
    );
    for reply in replies.drain(..15) {
        assert!(matches!(
            reply.wait_blocking(Duration::ZERO),
            Err(ReplyError::TimedOut(_))
        ));
    }
    fixture.settle(&mut []).unwrap();
    let next = shoot(&mut fixture, request(ShotKind::Screen, false));
    assert!(
        matches!(
            next.wait_blocking(Duration::ZERO),
            Err(ReplyError::TimedOut(_))
        ),
        "the shots that ended gave their bytes back"
    );
}

/// CP-M6-4 I1-2 (b): a shot whose output changed before its part was read back (here its
/// mode grew, while the part waits or after it rode) fails: its bytes were held for the
/// output as it was asked, and its picture would be composed of the output as it was. The
/// caller's error, and the bytes it held are free again.
#[test]
fn a_shot_whose_output_changed_before_it_was_read_back_fails() {
    use koke_geom::{OutputFrame, Size};
    for rode in [false, true] {
        let (mut fixture, dir) = fixture(1);
        let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
        assert!(fixture.state().screenshots.in_flight.bytes() > 0);
        let carried = if rode {
            captures(&mut fixture, 0)
        } else {
            Vec::new()
        };
        let id = fixture.output_ids()[0];
        let old = fixture.state().output_frame(id).expect("the output");
        let grown = OutputFrame::new(
            old.origin(),
            Size::new(2560, 1600).unwrap(),
            old.scale(),
            old.transform(),
        )
        .expect("a frame");
        fixture.state_mut().output_changed(id, grown);
        if rode {
            let mut drawer = FakeCaptureDrawer::new();
            drawer.paint(solid(2560, 1600, [9, 9, 9]));
            assert_eq!(drawer.draw(carried), 1);
            drawer.complete();
        }
        fixture.settle(&mut []).unwrap();
        let answer = reply.wait_blocking(WAIT);
        assert!(matches!(answer, Ok(Err(_))), "rode {rode}: {answer:?}");
        assert_eq!(
            fixture.state().screenshots.in_flight.bytes(),
            0,
            "rode {rode}: its bytes are free"
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            0,
            "rode {rode}"
        );
    }
}

/// CP-M6-4 I1-2 (b), after the read back (the audit before S11): a part read back holds its
/// output's pixels as it was asked, so an output that then moves or goes ends nothing: the
/// screen's shot whose second output's part is done when that output moves (or goes) is
/// written once the first is read back, each output's pixels where it was asked.
#[test]
fn a_shot_whose_output_changed_after_it_was_read_back_is_written() {
    use koke_geom::{OutputFrame, Point};
    for gone in [false, true] {
        let desktop = Fixture::with_outputs(&SMALL_DESKTOP).expect("a fixture");
        let (mut fixture, dir) = with_shots_dir(desktop);
        let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
        let mut first = FakeCaptureDrawer::new();
        let mut second = FakeCaptureDrawer::new();
        draw(&mut fixture, 1, &mut second, solid(128, 80, [10, 200, 10]));
        fixture.settle(&mut []).unwrap();
        let id = fixture.output_ids()[1];
        if gone {
            fixture.remove_output(id);
        } else {
            let old = fixture.state().output_frame(id).expect("the output");
            let moved = OutputFrame::new(
                Point::new(old.origin().x() + 100, old.origin().y()),
                old.mode_size(),
                old.scale(),
                old.transform(),
            )
            .expect("a frame");
            fixture.state_mut().output_changed(id, moved);
        }
        fixture.settle(&mut []).unwrap();
        draw(&mut fixture, 0, &mut first, solid(192, 120, [200, 10, 10]));
        fixture.settle(&mut []).unwrap();
        let written = reply
            .wait_blocking(WAIT)
            .expect("an answer")
            .unwrap_or_else(|e| panic!("gone {gone}: written: {e:?}"));
        assert_eq!(written, dir.path().join("Screenshot.png"));
        let png = read_png(&written);
        assert_eq!((png.0, png.1), (384, 120), "gone {gone}: as it was asked");
        assert_eq!(rgb_at(&png, 0, 0), [200, 10, 10], "gone {gone}");
        assert_eq!(rgb_at(&png, 192, 0), [10, 200, 10], "gone {gone}");
        assert_eq!(fixture.state().screenshots.in_flight.bytes(), 0);
    }
}

/// CP-M6-4 I1-2 (b), at the ride: the loop changes an output (kokectl's turn, a hotplug's
/// reload) before it draws in the same iteration, and follows the shots only at its end. A
/// part that waits for the output as it was asked rides no frame of it as it is now (its
/// readback would be the new mode's bytes, past those it holds); the loop's look then fails
/// the shot, and its bytes are free.
#[test]
fn a_shot_rides_no_frame_of_an_output_changed_since_it_was_asked() {
    use koke_geom::{OutputFrame, Size};
    let (mut fixture, dir) = fixture(1);
    let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
    let id = fixture.output_ids()[0];
    let old = fixture.state().output_frame(id).expect("the output");
    let grown = OutputFrame::new(
        old.origin(),
        Size::new(2560, 1600).unwrap(),
        old.scale(),
        old.transform(),
    )
    .expect("a frame");
    fixture.state_mut().output_changed(id, grown);
    assert!(
        captures(&mut fixture, 0).is_empty(),
        "nothing rides the changed output's frame"
    );
    fixture.settle(&mut []).unwrap();
    let answer = reply.wait_blocking(WAIT);
    assert!(matches!(answer, Ok(Err(_))), "{answer:?}");
    assert_eq!(fixture.state().screenshots.in_flight.bytes(), 0);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// A lock that begins fails every shot not read back whole yet, as the window shots': its
/// picture would be the desktop's, or half the lock's. One read back is written, and one asked
/// for under the lock shows the lock.
#[test]
fn a_lock_fails_the_shots_not_read_back() {
    use crate::testkit::locker::Locker;

    let failed = |reply: Reply<ShotResult>| {
        let answer = reply.wait_blocking(WAIT).expect("an answer");
        answer.expect_err("no picture").0
    };
    for drawn in [0, 1] {
        let (mut fixture, _dir) = fixture(2);
        let mut locker = Locker::connect(&mut fixture);
        let reply = shoot(&mut fixture, request(ShotKind::Screen, false));
        let mut drawers = [FakeCaptureDrawer::new(), FakeCaptureDrawer::new()];
        let sizes = [(1920, 1200), (1280, 800)];
        for n in 0..drawn {
            let (w, h) = sizes[n];
            draw(&mut fixture, n, &mut drawers[n], solid(w, h, [200, 10, 10]));
        }
        locker.lock(&mut fixture);
        let why = failed(reply);
        assert!(why.contains("locked"), "{drawn} drawn: {why}");
        assert!(captures(&mut fixture, 1).is_empty(), "it rides no frame");
    }

    let (mut fixture, _dir) = fixture(1);
    let mut locker = Locker::connect(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let read = shoot(&mut fixture, request(ShotKind::Screen, false));
    draw(
        &mut fixture,
        0,
        &mut drawer,
        solid(1280, 800, [200, 10, 10]),
    );
    fixture.state_mut().refresh_published();
    locker.lock(&mut fixture);
    let written = read.wait_blocking(WAIT).expect("an answer");
    written.expect("read back before the lock");

    let under = shoot(&mut fixture, request(ShotKind::Screen, false));
    let id = fixture.output_ids()[0];
    let scene = fixture.state_mut().scene_for(id);
    assert!(scene.lock.is_some(), "it shows the lock");
    drawer.paint(solid(1280, 800, [0, 0, 0]));
    assert_eq!(drawer.draw(scene.captures), 1);
    drawer.complete();
    fixture.state_mut().refresh_published();
    let written = under.wait_blocking(WAIT).expect("an answer");
    written.expect("the lock's picture");
}

/// Under the lock no shot is of the focused window: the lock's picture cut to its rectangle
/// would tell where it is and how large.
#[test]
fn a_locked_session_has_no_shot_of_the_focused_window() {
    use crate::testkit::locker::Locker;

    let (mut fixture, _dir) = fixture(1);
    let mut locker = Locker::connect(&mut fixture);
    let mut app = fixture.connect().expect("a client");
    let _toplevel = fixture.map_toplevel(&mut app).expect("a window");
    fixture.settle(&mut [&mut app]).expect("settled");
    locker.lock(&mut fixture);
    let kind = ShotKind::Window {
        include_frame: false,
    };
    let reply = shoot(&mut fixture, request(kind, false));
    let answer = reply.wait_blocking(Duration::ZERO).expect("an answer");
    let why = answer.expect_err("no picture").0;
    assert!(why.contains("locked"), "{why}");
}
