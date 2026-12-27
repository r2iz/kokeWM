// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl screenshot window` on the GPU (judgment-log 149.8 and 149.9; plan section 5 S3b's
//! L3): a window's shot is drawn from its own layer with its decoration and its shadow, read
//! back with its alpha and written into the spool as a straight-alpha PNG cut to what shows,
//! which these tests read back. Shown here: the frame, the shadow and the client on
//! transparent, translucent pixels written straight, the frame alone without the shadow, the
//! popups whole, nothing that covers the window and no cursor, a minimized window by its
//! identifier, a client-side window's own margin; a loop with no share draws the shot. The
//! streams stay as they were: a share beside a shot still cuts its shadow, a stream's damage
//! stays partial, a shot short of offscreen memory fails and the streams' frames go on (every
//! live stream's kept layers are reserved), the pool takes the shot's bytes back in the loop
//! after its readback, its submission records the snapshot copies queued, and nothing of its
//! layer outlives its draw step.
//!
//! The decorations are the red frame of `shares` (a hard green shadow grown by [`SPREAD`], a
//! blue bar casting a shadow over the bands): their pieces ask for no text, so a shot draws in
//! its first loop. The headless mode listens on no socket here, so each test opens a spool in
//! a directory of its own ([`spool`]), and asks for a shot by the window's identifier.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use koke_geom::{Point, Rect, Scale120};
use koke_gpu::testing::GpuTestEnv;
use koke_render::OffscreenKind;
use koke_ui::{Color, Fill, Shadow, Style};

use super::ghosts::closing_fade;
use super::shares::{
    AT, BLUE, FRAME, GREEN, INSET, RED, dress, frame_sized, green_shadow, map_decorated_window,
    near, pixel_of,
};
use super::{DISPATCH, MAX_ITERATIONS, Session, WINDOW, capture_first_toplevel, only_window};
use crate::app::cli::ValidationMode;
use crate::app::policy::bridge::Effect;
use crate::app::screenshot::ShotStatus;
use crate::app::window_layers::bent::testing::{framed_casting, framed_looking};
use crate::input::InputEvent;
use crate::testkit::client::{
    CaptureFrameState, ClientCapture, ClientToplevel, DecorationMode, PopupParent, PopupSpec,
    ShmContents, TestClient,
};
use crate::vk_smithay::renderer::generation::{OffscreenImage, layer_class_bytes};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// How far the frames' hard shadow reaches past the frame.
const SPREAD: i32 = 8;
/// A shot of the red frame with its shadow: the frame grown by [`SPREAD`] on each side.
const SHADOWED: (i32, i32) = (FRAME.0 + 2 * SPREAD, FRAME.1 + 2 * SPREAD);
/// Where the frame's left and right bands show its red in a shot with shadows: below the bar's
/// shadow, which reaches the band's width below the bar.
const BELOW_BAR: i32 = 50;
/// The PNG's straight RGBA of the frames' looks and of the client.
const RED_RGBA: [u8; 4] = [255, 0, 0, 255];
const GREEN_RGBA: [u8; 4] = [0, 255, 0, 255];
const BLUE_RGBA: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255; 4];
/// [`RED`] as a share's ARGB8888 pixel (`[b, g, r, a]`).
const RED_ARGB: [u8; 4] = [0, 0, 255, 255];
/// Green at half its alpha (`0x80`): a translucent shadow.
const HALF_GREEN: Color = Color(0x00FF_0080);
/// The buffer of a window that decorates itself and whose geometry is a part of it
/// ([`GEOMETRY`], `[x, y, w, h]`, in its middle): its streams are of the geometry's size, its
/// raw layer covers the whole buffer, of a larger size class.
const MARGINED: (i32, i32) = (256, 192);
const GEOMETRY: [i32; 4] = [88, 66, 80, 60];
/// Why a shot the offscreen pool has no room for beside the live streams' layers fails.
const SHORT: &str = "the renderer is short of offscreen memory";

/// A written shot: its picture read back from its file, and what its state told.
pub(super) struct Shot {
    width: i32,
    height: i32,
    /// Its straight RGBA rows.
    rgba: Vec<u8>,
    pub(super) dressed: bool,
    undressed: Option<String>,
    pub(super) ready: bool,
    scale: f64,
}

impl Shot {
    /// The RGBA pixel `(x, y)`.
    fn at(&self, at: (i32, i32)) -> [u8; 4] {
        pixel_of(&self.rgba, self.width, at)
    }
}

/// Opens the session's window shots' spool in a new directory, which the test keeps until
/// the session ended (the headless mode's start listens on no socket here, so it has none). In
/// memory, as beside a session's socket: on a disk others keep busy, a shot's file takes
/// seconds to be synced.
pub(super) fn spool(s: &mut Session) -> tempfile::TempDir {
    let base = tempfile::tempdir_in("/dev/shm").expect("a directory");
    (s.app.runtime.state_mut()).open_window_shot_spool(&base.path().join("kokewm-t-shots"));
    base
}

/// The identifier the toplevel list tells for window `id` (`GENERATION.ID`).
fn identifier(s: &mut Session, id: WindowId) -> String {
    let state = s.app.runtime.state_mut();
    state.refresh_published();
    let list = state.toplevel_list();
    list.identifier(list.id_of(id).expect("listed"))
}

/// Asks for a shot of window `id` by its identifier, with its shadow if `shadow`: its ticket.
pub(super) fn shoot(s: &mut Session, id: WindowId, shadow: bool) -> String {
    let target = identifier(s, id);
    let ticket = s
        .app
        .runtime
        .state_mut()
        .shoot_window(Some(&target), shadow);
    ticket.expect("a ticket").as_str().to_owned()
}

/// Iterates until `ticket`'s shot is no longer pending, calling `each` after every iteration:
/// its state (told once).
pub(super) fn outcome(
    s: &mut Session,
    client: &mut TestClient,
    ticket: &str,
    mut each: impl FnMut(&mut Session),
) -> ShotStatus {
    for _ in 0..MAX_ITERATIONS {
        let status = s.app.runtime.state_mut().window_shot_status(ticket);
        if status != ShotStatus::Pending {
            return status;
        }
        s.iterate(Some(client));
        each(s);
    }
    panic!("the shot is still pending after {MAX_ITERATIONS} iterations");
}

/// Iterates until `ticket`'s shot is no longer pending and a frame of `capture` asked now (in
/// the same loops; the client committed something new for it) ended: the shot's state, and
/// the frame's ARGB8888 pixels of `(width, height)`.
fn outcome_beside(
    s: &mut Session,
    client: &mut TestClient,
    ticket: &str,
    capture: ClientCapture,
    (width, height): (i32, i32),
) -> (ShotStatus, Vec<u8>) {
    let frame = client
        .capture_frame(capture, width, height)
        .expect("a frame");
    let mut status = ShotStatus::Pending;
    for _ in 0..MAX_ITERATIONS {
        if status == ShotStatus::Pending {
            status = s.app.runtime.state_mut().window_shot_status(ticket);
        }
        let ended = client.capture_frame_state(frame) != Some(CaptureFrameState::Pending);
        if ended && status != ShotStatus::Pending {
            break;
        }
        s.iterate(Some(client));
    }
    assert_eq!(
        client.capture_frame_state(frame),
        Some(CaptureFrameState::Ready),
        "the stream's frame beside the shot is drawn"
    );
    let pixels = client.capture_frame_pixels(frame).expect("the buffer");
    client.destroy_capture_frame(frame);
    (status, pixels[..(width * height * 4) as usize].to_vec())
}

/// The shot `status` tells written, its file read back (an RGBA PNG of the size told).
pub(super) fn written(status: ShotStatus) -> Shot {
    let shot = match status {
        ShotStatus::Written(shot) => shot,
        other => panic!("written: {other:?}"),
    };
    let decoder = png::Decoder::new(BufReader::new(
        File::open(Path::new(&shot.path)).expect("the file"),
    ));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut rgba).expect("a frame");
    assert_eq!(info.color_type, png::ColorType::Rgba, "RGBA");
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    assert_eq!(
        (info.width, info.height),
        (shot.width, shot.height),
        "the size told"
    );
    rgba.truncate(info.buffer_size());
    Shot {
        width: i32::try_from(info.width).expect("a width"),
        height: i32::try_from(info.height).expect("a height"),
        rgba,
        dressed: shot.dressed,
        undressed: shot.undressed,
        ready: shot.ready,
        scale: shot.scale,
    }
}

/// Why the shot `status` tells failed.
pub(super) fn failed(status: ShotStatus) -> String {
    match status {
        ShotStatus::Failed(why) => why,
        other => panic!("failed: {other:?}"),
    }
}

/// Maps a toplevel that decorates itself, showing an opaque white buffer of `size`, with the
/// window geometry `geometry` if given (a margin around it, as a client that draws its own
/// shadow has), and waits until the outputs settle.
fn map_csd(
    s: &mut Session,
    client: &mut TestClient,
    (width, height): (i32, i32),
    geometry: Option<[i32; 4]>,
) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Client))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    if let Some(rect) = geometry {
        client
            .set_window_geometry(toplevel, rect)
            .expect("a geometry");
    }
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    client.request_frame(toplevel).expect("a frame request");
    s.until(client, "the window's frame callback is done", |_, c| {
        c.frames_done(toplevel) >= 1
    });
    s.until(client, "the outputs settle", |s, _| s.settled());
    toplevel
}

/// `toplevel`'s client commits its buffer filled with `pixel` (B, G, R, A), its 8 × 8 corner
/// at `at` damaged: something new for a stream's next frame, which waits for it otherwise.
fn commit_corner_at(
    client: &mut TestClient,
    toplevel: ClientToplevel,
    pixel: [u8; 4],
    at: (i32, i32),
) {
    client
        .fill(toplevel, pixel, [at.0, at.1, 8, 8])
        .expect("the corner's commit");
}

/// [`commit_corner_at`] the buffer's corner.
fn commit_corner(client: &mut TestClient, toplevel: ClientToplevel, pixel: [u8; 4]) {
    commit_corner_at(client, toplevel, pixel, (0, 0));
}

/// The session's newest window.
fn newest_window(s: &Session) -> WindowId {
    (s.app.runtime.state().windows().iter())
        .map(|(id, _)| id)
        .last()
        .expect("a window")
}

/// Window `id` as Smithay's desktop knows it.
fn desktop_window(s: &Session, id: WindowId) -> smithay::desktop::Window {
    (s.app.runtime.state().windows().get(id))
        .expect("the window")
        .window()
        .clone()
}

/// Window `id`'s frame rests with its corner at `at`.
fn place(s: &mut Session, id: WindowId, (x, y): (f64, f64)) {
    let state = s.app.runtime.state_mut();
    let size = state.windows().rect(id).expect("its frame").size();
    let frame = Rect::new(Point::new(x, y), size).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(id, frame)));
    state.redraw_moved();
}

/// Window `id` dressed in the red frame with its blue bar (`shares`' look), each casting a hard
/// shadow of `color`: the frame's grown by [`SPREAD`], the bar's by the band's width over the
/// bands; its frame at [`AT`].
fn dress_red(s: &mut Session, client: &mut TestClient, id: WindowId, color: Color) {
    let bar = Style {
        fill: Some(Fill::Solid(BLUE)),
        shadows: Some(vec![Shadow {
            color,
            ..green_shadow(INSET.0 as f32)
        }]),
        ..Style::default()
    };
    let frame = Shadow {
        color,
        ..green_shadow(SPREAD as f32)
    };
    let (w, h) = WINDOW;
    let revision = framed_casting((w as u32, h as u32), RED, Some(bar), vec![frame]);
    dress(s, client, id, revision);
}

/// Whether every pixel of a shot's client place, its frame's corner at `frame`, is opaque
/// white.
fn client_white(shot: &Shot, frame: (i32, i32)) -> bool {
    let (w, h) = WINDOW;
    let at = |x, y| (frame.0 + INSET.0 + x, frame.1 + INSET.1 + y);
    (0..h).all(|y| (0..w).all(|x| shot.at(at(x, y)) == WHITE))
}

/// Checks that `shot` is the red frame of [`dress_red`] with its opaque green shadow, on
/// transparent: cut to the shadow's extent, transparent outside the shadow's rounded corners
/// (rounded by its spread), the shadow's green at its edges, the frame's red in its bands
/// below the bar's shadow, the bar blue, the client white at its place.
fn assert_framed_with_shadow(shot: &Shot) {
    assert_eq!(
        (shot.width, shot.height),
        SHADOWED,
        "cut to the shadow's extent"
    );
    let (w, h) = SHADOWED;
    for at in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        assert_eq!(shot.at(at)[3], 0, "{at:?}: outside the shadow's corner");
    }
    for at in [(0, h / 2), (w - 1, h / 2), (w / 2, 0), (w / 2, h - 1)] {
        let got = shot.at(at);
        assert!(
            near(got, GREEN_RGBA),
            "{at:?}: the shadow's green, not {got:?}"
        );
    }
    let frame = (SPREAD, SPREAD);
    let (fw, fh) = FRAME;
    for (x, y) in [(1, BELOW_BAR), (fw - 2, BELOW_BAR), (fw / 2, fh - 2)] {
        let got = shot.at((frame.0 + x, frame.1 + y));
        assert!(
            near(got, RED_RGBA),
            "({x}, {y}) of the frame: red, not {got:?}"
        );
    }
    let got = shot.at((frame.0 + fw / 2, frame.1 + INSET.1 / 2));
    assert!(near(got, BLUE_RGBA), "the bar's blue, not {got:?}");
    assert!(client_white(shot, frame), "the client at its place");
}

/// Whether no pixel of a share's ARGB8888 frame of [`FRAME`] outside the client's place shows
/// green (of a shadow), and its band shows the frame's red: dressed, its shadows cut.
fn dressed_without_shadows(pixels: &[u8]) -> bool {
    let (cw, ch) = WINDOW;
    let (fw, fh) = FRAME;
    let cut = (0..fh).all(|y| {
        (0..fw).all(|x| {
            let client =
                (INSET.0..INSET.0 + cw).contains(&x) && (INSET.1..INSET.1 + ch).contains(&y);
            client || pixel_of(pixels, fw, (x, y))[1] <= 2
        })
    });
    cut && near(pixel_of(pixels, fw, (1, 10)), RED_ARGB)
}

/// An offscreen image of 512 × 512 held from the pool (2 MiB), so that the budget a test
/// lowers is past four times a shot's layer: the quarter cap is not what refuses it.
fn ballast(s: &mut Session) -> OffscreenImage {
    (s.app.runtime.renderer_mut())
        .create_offscreen(OffscreenKind::Layer, (512, 512).into())
        .expect("the ballast")
}

/// Lowers the offscreen budget, once the idle maintenance gave back what it could, to what is
/// in use and `shot` bytes and half of `reserve`: a shot's layer of `shot` bytes fits beside
/// what is in use, but not beside the live streams' layers of `reserve` too. The streams'
/// layers asked for since the last maintenance stay.
fn squeeze(s: &mut Session, shot: u64, reserve: u64) {
    s.app.runtime.maintain_for_test().expect("maintain");
    let vk = s.app.runtime.renderer_mut();
    let in_use = vk.offscreen_use().in_use;
    let budget = in_use + shot + reserve / 2;
    assert!(
        shot <= budget / 4,
        "the setup: a quarter of the budget {budget} would refuse the shot's {shot} bytes"
    );
    assert!(reserve > 1, "the setup: a stream's layer to leave room for");
    vk.set_offscreen_budget(budget);
}

/// T1, T2, F3 (judgment-log 149.8, plan D11; the placement's only pin [R12]): with no capture
/// running, so that the loop's only offscreen job is the shot, a window's shot is written:
/// the red frame with its hard green shadow on transparent (an RGBA PNG cut to the shadow's
/// extent, its corners transparent, its edges green, the frame red, the bar blue, the client
/// white at its place), dressed, ready, at the window's scale.
#[test]
fn a_window_shot_keeps_its_frame_and_shadow_on_transparent() {
    let env = GpuTestEnv::new("a_window_shot_keeps_its_frame_and_shadow_on_transparent");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    assert_eq!(
        s.app.runtime.state().captures_running(),
        0,
        "the setup: no share runs"
    );
    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(shot.dressed, "dressed: {:?}", shot.undressed);
    assert!(shot.ready, "its pieces ask for no text");
    assert!((shot.scale - 1.0).abs() < f64::EPSILON, "{}", shot.scale);
    assert_framed_with_shadow(&shot);
    assert_eq!(
        s.app.runtime.state().captures_running(),
        0,
        "the shot ended"
    );
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// T1 [R11]: the writer makes the GPU's premultiplied bytes straight: a shadow of green at
/// alpha `0x80` over transparent is written as green at that alpha (within the rounding of
/// the layer's half floats), where only the shadow shows.
#[test]
fn a_window_shots_translucent_pixels_are_written_straight() {
    let env = GpuTestEnv::new("a_window_shots_translucent_pixels_are_written_straight");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, HALF_GREEN);
    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert_eq!(
        (shot.width, shot.height),
        SHADOWED,
        "cut to the shadow's extent"
    );
    let (w, h) = SHADOWED;
    for at in [(0, h / 2), (w - 1, h / 2), (w / 2, 0), (w / 2, h - 1)] {
        let got = shot.at(at);
        assert!(
            near(got, [0, 255, 0, 0x80]),
            "{at:?}: the shadow's green, straight, at its alpha, not {got:?}"
        );
    }
    let got = shot.at((SPREAD + 1, SPREAD + BELOW_BAR));
    assert!(
        near(got, RED_RGBA),
        "the frame over its shadow, not {got:?}"
    );
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// T10 (`--no-shadow`): a shot without its shadow is the frame alone on transparent, the
/// frame's size: no green anywhere, the frame's red in its bands beside the bar too, the bar
/// blue, the client white.
#[test]
fn a_window_shot_without_shadow_is_its_frame_on_transparent() {
    let env = GpuTestEnv::new("a_window_shot_without_shadow_is_its_frame_on_transparent");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    let ticket = shoot(&mut s, id, false);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(shot.dressed, "dressed: {:?}", shot.undressed);
    assert_eq!((shot.width, shot.height), FRAME, "the frame alone");
    let (cw, ch) = WINDOW;
    for y in 0..FRAME.1 {
        for x in 0..FRAME.0 {
            let client =
                (INSET.0..INSET.0 + cw).contains(&x) && (INSET.1..INSET.1 + ch).contains(&y);
            let [_, green, _, _] = shot.at((x, y));
            assert!(
                client || green <= 2,
                "({x}, {y}): green {green}, of a shadow"
            );
        }
    }
    for at in [(1, 10), (FRAME.0 - 2, 10), (FRAME.0 / 2, FRAME.1 - 2)] {
        let got = shot.at(at);
        assert!(near(got, RED_RGBA), "{at:?}: the frame's red, not {got:?}");
    }
    let got = shot.at((FRAME.0 / 2, INSET.1 / 2));
    assert!(near(got, BLUE_RGBA), "the bar's blue, not {got:?}");
    assert!(client_white(&shot, (0, 0)), "the client at its place");
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// T12: a share of the window runs; its frame before the shot, one asked in the same loops as
/// the shot, and one after (each after a commit of the client's corner) hold no green (the
/// share cuts its shadows, dressed from its own layer), while the shot's PNG holds its shadow.
#[test]
fn a_shot_beside_a_live_share_leaves_the_share_cutting_its_shadow() {
    let env = GpuTestEnv::new("a_shot_beside_a_live_share_leaves_the_share_cutting_its_shadow");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    let toplevel = map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (before, _) = frame_sized(&mut s, &mut client, capture, FRAME);
    assert!(
        dressed_without_shadows(&before),
        "the share before the shot"
    );

    commit_corner(&mut client, toplevel, [255; 4]);
    let ticket = shoot(&mut s, id, true);
    let (status, beside) = outcome_beside(&mut s, &mut client, &ticket, capture, FRAME);
    assert!(
        dressed_without_shadows(&beside),
        "the share beside the shot"
    );
    assert_framed_with_shadow(&written(status));

    commit_corner(&mut client, toplevel, [255; 4]);
    let (after, _) = frame_sized(&mut s, &mut client, capture, FRAME);
    assert!(dressed_without_shadows(&after), "the share after the shot");
    let window = desktop_window(&s, id);
    assert!(
        s.app.runtime.holds_shared_layer(&window, Scale120::ONE),
        "the share's own decorated layer"
    );
    drop((window, client));
    s.end();
    drop(spool);
    env.finish();
}

/// T3: a shot is the window's own layer: a second window over its client (magenta on the
/// screen there) and the pointer over the client leave no pixel of the second window and no
/// cursor in the PNG: the client is white all over.
#[test]
fn a_shot_shows_nothing_that_covers_its_window_and_no_cursor() {
    let env = GpuTestEnv::new("a_shot_shows_nothing_that_covers_its_window_and_no_cursor");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    let over = map_csd(&mut s, &mut client, WINDOW, None);
    let over_id = newest_window(&s);
    assert_ne!(over_id, id, "the setup: a second window");
    let (w, h) = WINDOW;
    client
        .fill(over, [255, 0, 255, 255], [0, 0, w, h])
        .expect("magenta");
    let client_at = (AT.0 + f64::from(INSET.0), AT.1 + f64::from(INSET.1));
    place(&mut s, over_id, (client_at.0 + 16.0, client_at.1 + 12.0));
    dress_red(&mut s, &mut client, id, GREEN);
    let output = s.app.heads[0].id;
    crate::app::input::handle(
        s.app.runtime.state_mut(),
        InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(client_at.0 + 4.0, client_at.1 + 4.0),
            time_us: 1,
        },
    );
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let screen = s.screen(0, &second);
    let [r, g, b, _] = screen.rgba(client_at.0 as u32 + 40, client_at.1 as u32 + 30);
    assert!(
        r > 200 && b > 200 && g < 50,
        "the setup: the second window covers the client on the screen, not [{r}, {g}, {b}]"
    );
    assert!(
        (s.app.runtime.state_mut())
            .cursor_capture(Scale120::ONE)
            .is_some(),
        "the setup: a cursor shows at the pointer"
    );
    let dark = (2..16).any(|dy| {
        (2..16).any(|dx| {
            let [r, g, b, _] = screen.rgba(client_at.0 as u32 + dx, client_at.1 as u32 + dy);
            r < 128 && g < 128 && b < 128
        })
    });
    assert!(
        dark,
        "the setup: the screen shows the cursor over the white client near the pointer"
    );

    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert_framed_with_shadow(&shot);
    let magenta = shot
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 200 && p[2] > 200 && p[1] < 50)
        .count();
    assert_eq!(magenta, 0, "no pixel of the second window");
    drop(client);
    s.end();
    drop(spool);
    drop(second);
    env.finish();
}

/// T2: a popup past the frame's corner is in the shot whole: without the shadow, the shot is
/// the frame and the popup's part past it, every pixel of the popup white.
#[test]
fn a_window_shot_holds_its_popup_whole() {
    let env = GpuTestEnv::new("a_window_shot_holds_its_popup_whole");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    let top = map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    let (w, h) = WINDOW;
    let side = 16;
    let popup = client
        .create_popup(
            PopupParent::Toplevel(top),
            PopupSpec::at((w - 4, h - 4), (side, side)),
        )
        .expect("a popup");
    client.commit_popup(popup).expect("the popup's commit");
    s.until(&mut client, "the popup is configured", |_, c| {
        c.is_popup_configured(popup)
    });
    client
        .ack_popup_and_attach(
            popup,
            ShmContents::White {
                width: side,
                height: side,
            },
        )
        .expect("the popup's buffer");
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    dress_red(&mut s, &mut client, id, GREEN);

    let ticket = shoot(&mut s, id, false);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    let popup_at = (INSET.0 + w - 4, INSET.1 + h - 4);
    assert_eq!(
        (shot.width, shot.height),
        (popup_at.0 + side, popup_at.1 + side),
        "the frame and the popup past it"
    );
    for y in 0..side {
        for x in 0..side {
            let at = (popup_at.0 + x, popup_at.1 + y);
            assert_eq!(shot.at(at), WHITE, "{at:?}: the popup");
        }
    }
    assert!(near(shot.at((1, BELOW_BAR)), RED_RGBA), "the frame");
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// T11 (plan D14): a minimized window is shot by its identifier, dressed where it rests: its
/// frame and shadow as a shown window's.
#[test]
fn a_minimized_windows_shot_by_id_keeps_its_frame() {
    let env = GpuTestEnv::new("a_minimized_windows_shot_by_id_keeps_its_frame");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    (s.app.runtime.state_mut()).apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    dress_red(&mut s, &mut client, id, GREEN);
    assert_eq!(
        s.app.runtime.state().window_focus(),
        None,
        "the setup: minimized"
    );
    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(shot.dressed, "dressed: {:?}", shot.undressed);
    assert_framed_with_shadow(&shot);
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// Plan D6 [R9]: nothing of a shot's layer is kept past its draw step, dressed or undressed:
/// after each loop no shot layer of the window is kept, and once the shot is written the
/// layers kept are those before it.
#[test]
fn a_shots_layer_is_forgotten_whatever_ends_its_draw() {
    let env = GpuTestEnv::new("a_shots_layer_is_forgotten_whatever_ends_its_draw");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let dressed = only_window(&s);
    map_csd(&mut s, &mut client, WINDOW, None);
    let undressed = newest_window(&s);
    dress_red(&mut s, &mut client, dressed, GREEN);
    let kept = s.app.runtime.window_layers_kept();
    for (id, is_dressed) in [(dressed, true), (undressed, false)] {
        let window = desktop_window(&s, id);
        let ticket = shoot(&mut s, id, true);
        let mut held = false;
        let status = outcome(&mut s, &mut client, &ticket, |s| {
            held |= s.app.runtime.holds_shot_layer(&window, Scale120::ONE);
        });
        let shot = written(status);
        assert_eq!(shot.dressed, is_dressed, "{:?}", shot.undressed);
        assert!(
            !held,
            "dressed {is_dressed}: a shot's layer was kept past its step"
        );
        assert_eq!(
            s.app.runtime.window_layers_kept(),
            kept,
            "dressed {is_dressed}: the layers kept, as before the shot"
        );
    }
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// R9: a shot refused at its admission, after its layer's extent was seen (no room in the
/// offscreen pool), fails with the memory reason and leaves nothing of its layer: no shot
/// layer kept, the layers' contents counted as before.
#[test]
fn a_shot_refused_after_its_extent_leaves_no_layer_state() {
    let env = GpuTestEnv::new("a_shot_refused_after_its_extent_leaves_no_layer_state");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    let window = desktop_window(&s, id);
    let shown = s.app.runtime.shot_layers_shown();
    let vk = s.app.runtime.renderer_mut();
    let in_use = vk.offscreen_use().in_use;
    vk.set_offscreen_budget(in_use);

    let ticket = shoot(&mut s, id, true);
    let mut held = false;
    let status = outcome(&mut s, &mut client, &ticket, |s| {
        held |= s.app.runtime.holds_shot_layer(&window, Scale120::ONE);
    });
    let why = failed(status);
    assert!(
        why.contains("offscreen memory"),
        "refused at its admission: {why}"
    );
    assert!(!held, "no shot layer kept");
    assert_eq!(
        s.app.runtime.shot_layers_shown(),
        shown,
        "what the refused shot's layer showed is not counted"
    );
    drop((window, client));
    s.end();
    drop(spool);
    env.finish();
}

/// Plan D10, T12: with the offscreen budget lowered so that a shot's layer fits beside what
/// is in use but not beside the share's layer too (the share's next frame asked in the same
/// loops, after a commit), the shot fails as short of offscreen memory, and the share's frames
/// stay dressed from its own layer, each told only its commit.
#[test]
fn a_shot_short_of_offscreen_memory_fails_and_the_share_stays_dressed() {
    let env = GpuTestEnv::new("a_shot_short_of_offscreen_memory_fails_and_the_share_stays_dressed");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    let toplevel = map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    let window = desktop_window(&s, id);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let ballast = ballast(&mut s);
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, FRAME);
    assert!(
        dressed_without_shadows(&pixels),
        "the setup: the share, dressed"
    );
    let reserve = s.app.runtime.shot_stream_reserve();
    squeeze(&mut s, layer_class_bytes(SHADOWED.0, SHADOWED.1), reserve);

    commit_corner(&mut client, toplevel, [0, 0, 0, 255]);
    let ticket = shoot(&mut s, id, true);
    let (status, beside) = outcome_beside(&mut s, &mut client, &ticket, capture, FRAME);
    assert_eq!(failed(status), SHORT);
    assert!(
        dressed_without_shadows(&beside),
        "the share beside the shot"
    );
    commit_corner(&mut client, toplevel, [255; 4]);
    let (after, damage) = frame_sized(&mut s, &mut client, capture, FRAME);
    assert!(dressed_without_shadows(&after), "the share after the shot");
    assert_eq!(damage, [(INSET.0, INSET.1, 8, 8)], "only the commit");
    assert!(
        s.app.runtime.holds_shared_layer(&window, Scale120::ONE),
        "the share's own decorated layer"
    );
    drop((ballast, window, client));
    s.end();
    drop(spool);
    env.finish();
}

/// Plan D10 [R7], T12: a window that decorates itself streams from its raw layer, which covers
/// its whole buffer, of a larger size class than the stream's own size (its geometry). With the
/// offscreen budget lowered so that a shot's layer fits beside what is in use but not beside
/// that kept layer too (the stream's next frame asked in the same loops), the shot fails as
/// short of offscreen memory and the stream's frames are drawn (each after a commit). The
/// budget is set from the kept layer's class, not read back from the reserve, so that a
/// reserve that leaves the kept raw layer out shows here.
#[test]
fn a_shot_short_of_offscreen_memory_leaves_a_raw_layer_streams_frames() {
    let env = GpuTestEnv::new("a_shot_short_of_offscreen_memory_leaves_a_raw_layer_streams_frames");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    let toplevel = map_csd(&mut s, &mut client, MARGINED, Some(GEOMETRY));
    let id = only_window(&s);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let size = (GEOMETRY[2], GEOMETRY[3]);
    assert_eq!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .size,
        Some((size.0 as u32, size.1 as u32)),
        "the setup: the stream is the geometry's size"
    );
    // White again over the geometry's corner: news for the stream's next frame.
    let news = |client: &mut TestClient| {
        commit_corner_at(client, toplevel, [255; 4], (GEOMETRY[0], GEOMETRY[1]));
    };
    let layer = layer_class_bytes(MARGINED.0, MARGINED.1);
    assert!(
        layer > 2 * layer_class_bytes(size.0, size.1),
        "the setup: the kept layer's class is past the stream's own"
    );
    let ballast = ballast(&mut s);
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, size);
    assert!(
        pixels.iter().all(|&b| b == 255),
        "the setup: the stream shows the client"
    );
    // The undressed shot's layer is the raw layer's extent: the whole buffer.
    squeeze(&mut s, layer, layer);

    news(&mut client);
    let ticket = shoot(&mut s, id, true);
    let (status, beside) = outcome_beside(&mut s, &mut client, &ticket, capture, size);
    assert_eq!(failed(status), SHORT);
    assert!(
        beside.iter().all(|&b| b == 255),
        "the stream's frame beside the shot"
    );
    news(&mut client);
    let (after, _) = frame_sized(&mut s, &mut client, capture, size);
    assert!(
        after.iter().all(|&b| b == 255),
        "the stream's frame after the shot"
    );
    drop((ballast, client));
    s.end();
    drop(spool);
    env.finish();
}

/// Plan D10 [R7]: the reserve a shot leaves free counts the layers a live stream keeps (a
/// window's raw layer of its whole buffer, past its stream's own size class), not a layer of a
/// window no stream reads; once the stream's layers are forgotten, its own size's class.
#[test]
fn a_streams_kept_layers_count_in_the_reserve() {
    let env = GpuTestEnv::new("a_streams_kept_layers_count_in_the_reserve");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    map_csd(&mut s, &mut client, MARGINED, Some(GEOMETRY));
    map_csd(&mut s, &mut client, WINDOW, None);
    let other = newest_window(&s);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let size = (GEOMETRY[2], GEOMETRY[3]);
    assert_eq!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .size,
        Some((size.0 as u32, size.1 as u32)),
        "the setup: the stream is of the window whose geometry is a part of its buffer"
    );
    frame_sized(&mut s, &mut client, capture, size);
    let unstreamed = s
        .app
        .runtime
        .window_layer_for_test(&desktop_window(&s, other), Scale120::ONE)
        .expect("the other window's raw layer");
    assert_eq!(
        s.app.runtime.shot_stream_reserve(),
        layer_class_bytes(MARGINED.0, MARGINED.1),
        "the stream's kept raw layer, not the other window's"
    );
    drop(unstreamed);
    s.app.runtime.maintain_for_test().expect("maintain");
    s.app.runtime.maintain_for_test().expect("maintain");
    assert_eq!(
        s.app.runtime.window_layers_kept(),
        0,
        "the setup: no layer asked for a whole period"
    );
    assert_eq!(
        s.app.runtime.shot_stream_reserve(),
        layer_class_bytes(size.0, size.1),
        "the stream's own size's class"
    );
    drop(client);
    s.end();
    env.finish();
}

/// R8: the pool takes a shot's bytes back in the loop after its readback, not at the next
/// idle maintenance: the pool's bytes in use, raised by the shot's layer, are back to what
/// they were before the shot once its state tells it written (with no maintenance between).
#[test]
fn a_shots_pool_bytes_come_back_in_the_loop_after_its_readback() {
    let env = GpuTestEnv::new("a_shots_pool_bytes_come_back_in_the_loop_after_its_readback");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    s.app.runtime.maintain_for_test().expect("maintain");
    let before = s.app.runtime.renderer_mut().offscreen_use().in_use;

    let ticket = shoot(&mut s, id, true);
    let mut most = before;
    let status = outcome(&mut s, &mut client, &ticket, |s| {
        most = most.max(s.app.runtime.renderer_mut().offscreen_use().in_use);
    });
    written(status);
    assert!(
        most > before,
        "the setup: the shot's layer came from the pool"
    );
    let now = s.app.runtime.renderer_mut().offscreen_use().in_use;
    assert!(
        now <= before,
        "{now} bytes in use, {before} before the shot"
    );
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// R5 (CP-M4-4 R2-6): a shot's submission records the snapshot copies queued before it, as a
/// share's does, so that the next frame does not take them: a closing window's ghost queues
/// its snapshot's copy, and the offscreen captures' step that draws the shot (no share in the
/// loop, no frame between) leaves none queued.
#[test]
fn a_shots_submission_records_its_snapshot_copies() {
    let env = GpuTestEnv::new("a_shots_submission_records_its_snapshot_copies");
    let mut s = Session::start(&env, &[]);
    closing_fade(&mut s, 300);
    let spool = spool(&mut s);
    let mut client = s.connect();
    let closing = s.map_white_window(&mut client);
    map_csd(&mut s, &mut client, WINDOW, None);
    let id = newest_window(&s);
    let ticket = shoot(&mut s, id, true);
    client.unmap(closing).expect("the window closes");
    client.flush().expect("the client flushes");

    // The loop's dispatch takes the unmap, the deferred work queues the ghost's copy, then the
    // offscreen captures' step runs alone, before any frame could take the copy.
    s.event_loop
        .dispatch(Some(DISPATCH), &mut s.app)
        .expect("the loop dispatches");
    let handle = s.app.handle.clone();
    (s.app.runtime)
        .process_deferred(&handle, |app| &mut app.runtime)
        .expect("the deferred work");
    let queued = |s: &Session| s.app.runtime.state().effect_uses.snapshots_queued();
    assert!(queued(&s) > 0, "the setup: the ghost's copy is queued");
    let holds = s.app.runtime.draw_offscreen_captures();
    assert!(
        s.app.runtime.state().window_shot_jobs().is_empty(),
        "the setup: the step drew the shot"
    );
    assert_eq!(queued(&s), 0, "the shot's submission recorded the copies");
    for (point, buffers) in holds {
        s.app.hold_until(point, buffers);
    }
    s.app.after_iteration();
    client.read_and_dispatch().expect("the client reads");

    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(!shot.dressed, "a window that decorates itself");
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// R9, T12: an undressed shot draws its own layer, not the stream's raw one: a window that
/// decorates itself under a stream commits a corner, a shot runs, the client commits the same
/// corner again, and the stream's next frame is told that corner, not the whole buffer.
#[test]
fn an_undressed_shot_leaves_a_streams_damage_partial() {
    let env = GpuTestEnv::new("an_undressed_shot_leaves_a_streams_damage_partial");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    let toplevel = map_csd(&mut s, &mut client, WINDOW, None);
    let id = only_window(&s);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (w, h) = WINDOW;
    let (_, damage) = frame_sized(&mut s, &mut client, capture, WINDOW);
    assert_eq!(damage, [(0, 0, w, h)], "the setup: the first frame, whole");

    let corner = [0, 0, 8, 8];
    client
        .fill(toplevel, [0, 0, 0, 255], corner)
        .expect("the first commit");
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(!shot.dressed, "undressed: {:?}", shot.undressed);
    client
        .fill(toplevel, [0, 0, 255, 255], corner)
        .expect("the second commit");
    let (pixels, damage) = frame_sized(&mut s, &mut client, capture, WINDOW);
    // Each commit's damage may be told apart: every rectangle told lies in the corner.
    let in_corner =
        |&(x, y, rw, rh): &(i32, i32, i32, i32)| x >= 0 && y >= 0 && x + rw <= 8 && y + rh <= 8;
    assert!(
        !damage.is_empty() && damage.iter().all(in_corner),
        "the corner both commits changed, not the whole buffer: {damage:?}"
    );
    assert_eq!(pixel_of(&pixels, w, (4, 4)), RED_ARGB, "the corner, red");
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// T6, plan D15: a window that decorates itself is shot undressed with the margin its buffer
/// has outside its geometry (as a client that draws its own shadow): the whole buffer, its
/// translucent pixels kept translucent, told why it is not dressed.
#[test]
fn a_csd_windows_shot_keeps_its_own_margin() {
    let env = GpuTestEnv::new("a_csd_windows_shot_keeps_its_own_margin");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    let buffer = (96, 80);
    let toplevel = map_csd(&mut s, &mut client, buffer, Some([16, 16, 64, 48]));
    let id = only_window(&s);
    client
        .fill(toplevel, [0, 0, 0x80, 0x80], [0, 0, buffer.0, buffer.1])
        .expect("red at half its alpha");
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());

    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(!shot.dressed);
    assert_eq!(
        shot.undressed.as_deref(),
        Some("kokeWM draws no decoration for it")
    );
    assert_eq!(
        (shot.width, shot.height),
        buffer,
        "the margin outside its geometry too"
    );
    for at in [
        (2, 2),
        (buffer.0 - 3, buffer.1 / 2),
        (buffer.0 / 2, buffer.1 / 2),
    ] {
        let got = shot.at(at);
        assert!(
            near(got, [255, 0, 0, 0x80]),
            "{at:?}: translucent red written straight (premultiplied 0x80 at 0x80), not {got:?}"
        );
    }
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// Two outputs, left to right: scale 1, and 1.5 (320 × 240 logical at x 320).
const FRACTIONAL: &str = "320x240@60,480x360@60:1.5";
/// Where a frame rests wholly on the output of scale 1.5 of [`FRACTIONAL`]. The frame lies
/// around the client's pixels, which are whole: its bands of 3 are 4.5 px there, so its left
/// and right edges cover half a pixel each.
const ON_FRACTIONAL: (f64, f64) = (340.0, 40.0);

/// The box `(x0, y0, x1, y1)` (inclusive) of `shot`'s pixels that `of` takes.
fn box_of(shot: &Shot, of: impl Fn([u8; 4]) -> bool) -> (i32, i32, i32, i32) {
    let at: Vec<(i32, i32)> = (0..shot.height)
        .flat_map(|y| (0..shot.width).map(move |x| (x, y)))
        .filter(|&p| of(shot.at(p)))
        .collect();
    let min = |f: fn(&(i32, i32)) -> i32| at.iter().map(f).min().expect("such pixels");
    let max = |f: fn(&(i32, i32)) -> i32| at.iter().map(f).max().expect("such pixels");
    (min(|p| p.0), min(|p| p.1), max(|p| p.0), max(|p| p.1))
}

/// The largest alpha of `shot`'s outermost rows and columns: what the trim left at its edges.
fn edge_alpha(shot: &Shot) -> u8 {
    let (w, h) = (shot.width, shot.height);
    let rows = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]);
    let columns = (0..h).flat_map(|y| [(0, y), (w - 1, y)]);
    rows.chain(columns)
        .map(|p| shot.at(p)[3])
        .max()
        .unwrap_or(0)
}

/// The review of the picture (judgment-log 149.11, its minor 1: the user's own case): a window
/// on an output of scale 1.5 is shot at 1.5 with its frame and its shadow whole. The red frame
/// with its hard shadow: 86 × 95 logical at 1.5 (129 × 142.5, its top edge on a whole pixel, the
/// others on a half one: [`ON_FRACTIONAL`]), corners transparent, the shadow's green at the
/// edges (half covered but at the top, whole one pixel further in), the frame red, the bar
/// blue, the
/// client a white box of 96 × 72. Then a frame casting a blurred shadow 4 px down (radius 6,
/// sigma 3 px at 1.5): the trim leaves only the shadow's faint tail at the picture's edges
/// (never a cut), and the shadow reaches 12 px (2 × 4 × 1.5) further below the frame than
/// above it, as far left as right.
#[test]
fn a_window_shot_at_a_fractional_scale_keeps_its_frame_and_shadow() {
    let env = GpuTestEnv::new("a_window_shot_at_a_fractional_scale_keeps_its_frame_and_shadow");
    let mut s = Session::start_with(&env, FRACTIONAL, ValidationMode::Fatal, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    place(&mut s, id, ON_FRACTIONAL);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());

    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(shot.dressed && shot.ready, "{:?}", shot.undressed);
    assert!(
        (shot.scale - 1.5).abs() < f64::EPSILON,
        "the window's own output's scale (1.5), not {}",
        shot.scale
    );
    let (w, h) = (shot.width, shot.height);
    assert!(
        w.abs_diff(129) <= 1 && h.abs_diff(143) <= 1,
        "86 x 95 logical at 1.5, not {w} x {h}"
    );
    for at in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        assert_eq!(shot.at(at)[3], 0, "{at:?}: outside the shadow's corner");
    }
    let half = [0, 255, 0, 128];
    for (at, green) in [
        ((w / 2, 0), GREEN_RGBA),
        ((0, h / 2), half),
        ((1, h / 2), GREEN_RGBA),
        ((w - 2, h / 2), GREEN_RGBA),
        ((w - 1, h / 2), half),
        ((w / 2, h - 2), GREEN_RGBA),
        ((w / 2, h - 1), half),
    ] {
        let got = shot.at(at);
        assert!(
            near(got, green),
            "{at:?}: the shadow's green written straight, {green:?}, not {got:?}"
        );
    }
    let frame = (12, 12);
    let got = shot.at((frame.0 + 1, frame.1 + 75));
    assert!(
        near(got, RED_RGBA),
        "the frame's left band: red, not {got:?}"
    );
    let got = shot.at((frame.0 + 52, frame.1 + 21));
    assert!(near(got, BLUE_RGBA), "the bar's blue, not {got:?}");
    let (x0, y0, x1, y1) = box_of(&shot, |p| p == WHITE);
    let white = (x1 - x0 + 1, y1 - y0 + 1);
    assert!(
        white.0.abs_diff(96) <= 1 && white.1.abs_diff(72) <= 1,
        "the client 64 x 48 at 1.5, not {white:?}"
    );

    let (cw, ch) = WINDOW;
    let blurred = Shadow {
        color: GREEN,
        radius: 6.0,
        offset_x: 0.0,
        offset_y: 4.0,
        spread: 0.0,
        blend: None,
    };
    let revision = framed_casting((cw as u32, ch as u32), RED, None, vec![blurred]);
    dress(&mut s, &mut client, id, revision);
    place(&mut s, id, ON_FRACTIONAL);
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!((shot.scale - 1.5).abs() < f64::EPSILON, "{}", shot.scale);
    let edge = edge_alpha(&shot);
    assert!(
        edge <= 2,
        "the blurred shadow's tail at the picture's edges, never a cut: alpha {edge}"
    );
    let (x0, y0, x1, y1) = box_of(&shot, |[r, g, _, a]| a == 255 && r >= 250 && g <= 5);
    let (left, right) = (x0, shot.width - 1 - x1);
    let (above, below) = (y0, shot.height - 1 - y1);
    assert!(
        (9..=16).contains(&(below - above)),
        "the shadow 4 px down at 1.5 reaches 12 px further below than above: above {above}, \
         below {below}"
    );
    assert!(
        left.abs_diff(right) <= 2 && left >= 6,
        "the shadow's reach (3 sigma of 3 px) beside the frame: left {left}, right {right}"
    );
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// The review of the picture (judgment-log 149.11, its info 8): a window across two outputs
/// (mostly on the first, of scale 1) and one partly past every output are shot whole: nothing
/// on the shot's path cuts to an output, so either picture is test 1's.
#[test]
fn a_shot_across_outputs_or_past_them_keeps_its_frame_and_shadow() {
    let env = GpuTestEnv::new("a_shot_across_outputs_or_past_them_keeps_its_frame_and_shadow");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    dress_red(&mut s, &mut client, id, GREEN);
    for at in [(280.0, 10.0), (-30.0, 60.0)] {
        place(&mut s, id, at);
        s.until(&mut client, "the outputs settle", |s, _| s.settled());
        let ticket = shoot(&mut s, id, true);
        let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
        assert!(
            (shot.scale - 1.0).abs() < f64::EPSILON,
            "{at:?}: the first output's scale (most of the frame lies there), not {}",
            shot.scale
        );
        assert_framed_with_shadow(&shot);
    }
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}

/// The review of the picture (judgment-log 149.11, its info 7): a rounded frame (corners of
/// 12, its shadow grown by 12) is shot through the rounded client's branch: the picture is the
/// frame grown by 12, transparent outside the shadow's rounded corners, green at its edges,
/// the frame's red where it rounds the client's bottom corners off, the client white within.
#[test]
fn a_rounded_frames_shot_is_transparent_outside_its_corners() {
    let env = GpuTestEnv::new("a_rounded_frames_shot_is_transparent_outside_its_corners");
    let mut s = Session::start(&env, &[]);
    let spool = spool(&mut s);
    let mut client = s.connect();
    map_decorated_window(&mut s, &mut client);
    let id = only_window(&s);
    let look = Style {
        fill: Some(Fill::Solid(RED)),
        corner_radius: Some(12.0),
        shadows: Some(vec![green_shadow(12.0)]),
        ..Style::default()
    };
    let (cw, ch) = WINDOW;
    dress(
        &mut s,
        &mut client,
        id,
        framed_looking((cw as u32, ch as u32), look, None),
    );
    let ticket = shoot(&mut s, id, true);
    let shot = written(outcome(&mut s, &mut client, &ticket, |_| {}));
    assert!(shot.dressed && shot.ready, "{:?}", shot.undressed);
    let (w, h) = (FRAME.0 + 24, FRAME.1 + 24);
    assert_eq!((shot.width, shot.height), (w, h), "the frame grown by 12");
    for at in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
        assert_eq!(
            shot.at(at)[3],
            0,
            "{at:?}: outside the shadow's rounded corner"
        );
    }
    for at in [(0, h / 2), (w - 1, h / 2), (w / 2, 0), (w / 2, h - 1)] {
        let got = shot.at(at);
        assert!(
            near(got, GREEN_RGBA),
            "{at:?}: the shadow's green, not {got:?}"
        );
    }
    let bottom = 12 + INSET.1 + ch - 1;
    for x in [12 + INSET.0 + 1, 12 + INSET.0 + cw - 2] {
        let got = shot.at((x, bottom));
        assert!(
            near(got, RED_RGBA),
            "({x}, {bottom}): the frame where it rounds the client's corner off, not {got:?}"
        );
    }
    let middle = shot.at((12 + INSET.0 + cw / 2, 12 + INSET.1 + ch / 2));
    assert_eq!(middle, WHITE, "the client within");
    drop(client);
    s.end();
    drop(spool);
    env.finish();
}
