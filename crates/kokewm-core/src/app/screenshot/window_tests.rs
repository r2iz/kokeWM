// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (judgment-log 149.8, plan section 5 S3b): the window shots of `kokectl screenshot
//! window` through the State, on fake drawers. A driver takes the State's steps in the
//! runtime's order (`app::runtime::shots`), the shot's look made without a texture store (the
//! State's own dressing decision, the unready count given) and its layer's extent given: the
//! ticket, the spool's file, the scale, the lock, the indicator, the streams left alone, the
//! limits, the failures and deadlines, the encode, the undressed words, one shot drawn and one
//! writer a loop, and the pool taken back after a readback. The app's clock is pinned on the
//! test's thread where time matters.

use std::fs::{self, File};
use std::io::BufReader;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use koke_geom::{Framebuffer, Scale120};
use koke_render::OffscreenUse;
use koke_resource::census::Tracked;
use koke_time::{Clock as _, MonoTime};

use super::window::{Due, ShotJob, ShotLook, ShotRefusal, ShotStatus, WrittenShot};
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::policy::bridge::Effect;
use crate::app::ui::paint::captures::Undressed;
use crate::app::ui::paint::decorations::UiShows;
use crate::app::ui::paint::testing::decoration_for;
use crate::app::ui::text_cache::UiTextureStore;
use crate::app::window_layers::bent::testing::ssd;
use crate::config::ModContext;
use crate::output::capture::{CaptureDest, CaptureEncode, HostFormat, HostImage};
use crate::testkit::client::{
    ClientColorManager, ClientImageDescription, ClientToplevel, DecorationMode, ParamsRequest,
    ShmContents, TestClient,
};
use crate::testkit::fake_capture::FakeCaptureDrawer;
use crate::testkit::fixture::Fixture;
use crate::vk_smithay::texture::VkTexture;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// How long a test waits for a writer thread at a gate.
const WAIT: Duration = Duration::from_secs(10);
/// How often, and how long apart, the loop is followed while a writer writes (10 s at least).
pub(crate) const POLLS: usize = 10_000;
pub(crate) const POLL: Duration = Duration::from_millis(1);
/// A pool with room for any test's shot.
const ROOMY: OffscreenUse = OffscreenUse {
    in_use: 0,
    budget: 1 << 30,
};
/// The size of a shot's layer the driver gives: the window's 64 × 48 with 4 px around.
pub(crate) const EXTENT: (i32, i32) = (72, 56);

/// A fixture of one output (two if `two`), whose window shots' spool is in a new directory in
/// memory, as a session's is (a file synced on a busy disk takes seconds): the fixture, that
/// directory and the spool's path.
pub(crate) fn rig(two: bool) -> (Fixture, tempfile::TempDir, PathBuf) {
    let mut fixture = if two {
        Fixture::two_outputs()
    } else {
        Fixture::new()
    }
    .expect("a fixture");
    let base = tempfile::tempdir_in("/dev/shm").expect("a directory");
    let spool = base.path().join("kokewm-t-shots");
    fixture.state_mut().open_window_shot_spool(&spool);
    (fixture, base, spool)
}

/// The app's clock now (the pin's time if pinned).
fn now() -> MonoTime {
    MonotonicClock.now()
}

/// `ms` milliseconds after `t`.
fn after(t: MonoTime, ms: u64) -> MonoTime {
    t.checked_add(Duration::from_millis(ms)).expect("a time")
}

/// The look of `job`'s shot as the runtime makes it, without a texture store: dressed (with
/// `unready` lookups not drawn yet) where the State dresses it, else undressed and why.
fn look(fixture: &Fixture, job: &ShotJob, unready: usize) -> ShotLook {
    match fixture.state().shot_dress(job.id, job.scale) {
        Ok(_) => ShotLook::Dressed { unready },
        Err(reason) => ShotLook::Undressed(reason),
    }
}

/// One draw step in the runtime's order: each waiting shot's look (with `unready(n)` lookups
/// not drawn, for shot number `n`), the State's answer, and for the one it draws its admission
/// with a layer of `extent` and its encode. The answers, and the encodes of the shots drawn.
fn step_with(
    fixture: &mut Fixture,
    unready: impl Fn(u64) -> usize,
    extent: (i32, i32),
) -> (Vec<Due>, Vec<CaptureEncode>) {
    step_looking(
        fixture,
        |fixture, job| look(fixture, job, unready(job.n)),
        extent,
    )
}

/// [`step_with`], each waiting shot looking as `look` makes it.
fn step_looking(
    fixture: &mut Fixture,
    look: impl Fn(&Fixture, &ShotJob) -> ShotLook,
    extent: (i32, i32),
) -> (Vec<Due>, Vec<CaptureEncode>) {
    let at = now();
    fixture.state_mut().window_shots_step_begins();
    let (mut dues, mut encodes) = (Vec::new(), Vec::new());
    for job in fixture.state().window_shot_jobs() {
        let look = look(fixture, &job);
        let due = fixture.state_mut().window_shot_due(&job, look, at);
        dues.push(due);
        if due != Due::Draw {
            continue;
        }
        let extent = smithay::utils::Size::from(extent);
        let state = fixture.state_mut();
        let Some(admitted) = state.window_shot_admit(&job, extent, ROOMY, 0, None) else {
            continue;
        };
        encodes.push(state.window_shot_encode(admitted).expect("its encode"));
    }
    (dues, encodes)
}

/// One draw step whose shots are all ready, of [`EXTENT`]: the encodes of the shots drawn.
pub(crate) fn step(fixture: &mut Fixture) -> Vec<CaptureEncode> {
    step_with(fixture, |_| 0, EXTENT).1
}

/// Pixels of `w` by `h` (ABGR8888, premultiplied) transparent 4 px around and opaque white
/// within.
fn framed(w: i32, h: i32) -> HostImage {
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let inside = (4..w - 4).contains(&x) && (4..h - 4).contains(&y);
            bytes.extend_from_slice(if inside { &[255; 4] } else { &[0; 4] });
        }
    }
    HostImage {
        size: koke_geom::Size::<i32, Framebuffer>::new(w, h).expect("a size"),
        stride: w as usize * 4,
        bytes,
    }
}

/// `drawer` draws `encodes` (each reading [`framed`] pixels of [`EXTENT`] back) and the GPU
/// completes them.
pub(crate) fn draw(drawer: &mut FakeCaptureDrawer, encodes: Vec<CaptureEncode>) {
    drawer.paint(framed(EXTENT.0, EXTENT.1));
    drawer.draw(encodes);
    drawer.complete();
}

/// The state of `ticket`'s shot once it is not pending (the loop followed until its writer
/// answered).
pub(crate) fn settled(fixture: &mut Fixture, ticket: &str) -> ShotStatus {
    let mut status = ShotStatus::Pending;
    for _ in 0..POLLS {
        fixture.state_mut().refresh_published();
        status = fixture.state_mut().window_shot_status(ticket);
        if status != ShotStatus::Pending {
            break;
        }
        std::thread::sleep(POLL);
    }
    status
}

/// The written shot of `status`.
fn written(status: ShotStatus) -> WrittenShot {
    match status {
        ShotStatus::Written(written) => written,
        other => panic!("written: {other:?}"),
    }
}

/// Why the shot of `status` failed.
fn failed(status: ShotStatus) -> String {
    match status {
        ShotStatus::Failed(why) => why,
        other => panic!("failed: {other:?}"),
    }
}

/// Asks for a shot of `target` with its shadow: its ticket's text.
pub(crate) fn shoot(fixture: &mut Fixture, target: Option<&str>) -> String {
    let ticket = fixture.state_mut().shoot_window(target, true);
    ticket.expect("a ticket").as_str().to_owned()
}

/// A client with a window mapped (64 × 48), and its window.
pub(crate) fn mapped(fixture: &mut Fixture) -> (TestClient, ClientToplevel, WindowId) {
    let mut app = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut app).expect("mapped");
    fixture.settle(&mut [&mut app]).expect("settled");
    let id = (fixture.state().windows().iter().map(|(id, _)| id))
        .last()
        .expect("a window");
    (app, toplevel, id)
}

/// The identifier the toplevel list tells for `window`.
fn identifier(fixture: &mut Fixture, window: WindowId) -> String {
    fixture.state_mut().refresh_published();
    let list = fixture.state().toplevel_list();
    list.identifier(list.id_of(window).expect("listed"))
}

/// A toplevel of `client` that decorates itself, mapped (64 × 48); its id.
fn csd(fixture: &mut Fixture, client: &mut TestClient) -> WindowId {
    csd_sized(fixture, client, (64, 48))
}

/// A toplevel of `client` that decorates itself, mapped with a buffer of `width` × `height`;
/// its id.
fn csd_sized(
    fixture: &mut Fixture,
    client: &mut TestClient,
    (width, height): (i32, i32),
) -> WindowId {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Client))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    let white = ShmContents::White { width, height };
    (client.ack_configure_and_attach_shm(toplevel, white)).expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    (fixture.state().windows().iter().map(|(id, _)| id))
        .last()
        .expect("a window")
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

/// T1, T9 (plan D12, D13): the focused window's shot answers a ticket at once, pending until
/// it is written into its ticket's file in the spool (0600, RGBA, cut to what shows); its
/// written state is told once, with its size, scale, look and readiness. While it is drawn it
/// holds twice its picture's bytes in the shots' in flight and in the window shots' own.
#[test]
fn a_focused_windows_shot_is_written_into_the_spool_and_fetched_once() {
    let (mut fixture, _base, spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, _window) = ssd(&mut fixture, &mut client, (96, 64));
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    assert!(ticket.starts_with("shot-"), "{ticket}");
    let state = fixture.state_mut();
    assert_eq!(state.window_shot_status(&ticket), ShotStatus::Pending);

    let encodes = step(&mut fixture);
    assert_eq!(encodes.len(), 1, "drawn");
    let bytes = 2 * 72 * 56 * 4;
    assert_eq!(
        fixture.state().window_shots_in_flight(),
        (bytes, bytes),
        "the readback and the picture, in both"
    );
    draw(&mut drawer, encodes);
    let shot = written(settled(&mut fixture, &ticket));
    let path = spool.join(format!("{ticket}.png"));
    assert_eq!(
        shot,
        WrittenShot {
            path: path.to_str().expect("UTF-8").to_owned(),
            width: 64,
            height: 48,
            scale: 1.0,
            dressed: true,
            undressed: None,
            ready: true,
        }
    );
    let mode = fs::symlink_metadata(&path)
        .expect("there")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let png = read_png(&path);
    assert_eq!((png.0, png.1), (64, 48));
    assert!(png.2.iter().all(|&b| b == 255), "opaque white, cut");
    assert_eq!(fixture.state().window_shots_in_flight(), (0, 0));
    assert_eq!(
        fixture.state_mut().window_shot_status(&ticket),
        ShotStatus::NotFound,
        "told once"
    );
}

/// D14, D20: without a focused window a shot is `not_found` (no window at all, or the only
/// one minimized), and no ticket is issued.
#[test]
fn no_focused_window_is_not_found_and_issues_no_ticket() {
    let (mut fixture, _base, _spool) = rig(false);
    assert!(matches!(
        fixture.state_mut().shoot_window(None, true),
        Err(ShotRefusal::NotFound(_))
    ));
    let (mut app, _toplevel, window) = mapped(&mut fixture);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(window, true)));
    fixture.settle(&mut [&mut app]).expect("settled");
    assert_eq!(fixture.state().window_focus(), None, "minimized: no focus");
    assert!(matches!(
        fixture.state_mut().shoot_window(None, true),
        Err(ShotRefusal::NotFound(_))
    ));
    assert_eq!(fixture.state().window_shots_under_way(), 0);
    assert_eq!(fixture.state().captures_running(), 0);
}

/// D14, D12 [R25]: an identifier that names no mapped window of this launch is `not_found`:
/// an unknown one, another launch's generation, a ticket.
#[test]
fn an_identifier_of_no_mapped_window_is_not_found() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, window) = mapped(&mut fixture);
    let id = identifier(&mut fixture, window);
    let (generation, n) = id.split_once('.').expect("GENERATION.ID");
    let other = u32::from_str_radix(generation, 16).expect("hex") ^ 1;
    let earlier = format!("{other:08x}.{n}");
    for target in [
        "ffffffff.999".to_owned(),
        earlier,
        "shot-0123456789abcdef".to_owned(),
    ] {
        assert!(
            matches!(
                fixture.state_mut().shoot_window(Some(&target), true),
                Err(ShotRefusal::NotFound(_))
            ),
            "{target}"
        );
    }
    assert_eq!(fixture.state().window_shots_under_way(), 0);
    assert!(fixture.state_mut().shoot_window(Some(&id), true).is_ok());
}

/// T11, D14: a minimized window is shot by its identifier, dressed where it rests.
#[test]
fn a_minimized_window_is_shot_by_its_identifier_dressed() {
    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client, (96, 64));
    let id = identifier(&mut fixture, window);
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(window, true)));
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        fixture.state().windows().shown_at(window),
        None,
        "minimized"
    );
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, Some(&id));
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    let shot = written(settled(&mut fixture, &ticket));
    assert!(shot.dressed && shot.ready, "{shot:?}");
}

/// T4, D8 (F4): a shot is taken at its window's own output's scale (as grim -T's is): here
/// the window lies mostly on the output of scale 1, touching the one of 1.5.
#[test]
fn a_shot_is_taken_at_the_windows_own_outputs_scale() {
    let (mut fixture, _base, _spool) = rig(true);
    let (mut app, toplevel, window) = mapped(&mut fixture);
    let rect = koke_geom::Rect::new(
        koke_geom::Point::new(1270.0, 100.0),
        koke_geom::Size::new(64.0, 48.0).expect("a size"),
    )
    .expect("a rectangle");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, rect)));
    app.rewrite(toplevel, [0, 0, 8, 8]).expect("a commit");
    fixture.settle(&mut [&mut app]).expect("settled");
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let jobs = fixture.state().window_shot_jobs();
    assert_eq!(jobs[0].scale, Scale120::ONE, "its own output's");
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    assert_eq!(written(settled(&mut fixture, &ticket)).scale, 1.0);
}

/// D8 [R23]: a shot whose window's output changed its scale before the shot is drawn fails.
#[test]
fn a_shot_whose_outputs_scale_changes_before_it_is_drawn_fails() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let ticket = shoot(&mut fixture, None);
    fixture.change_output(
        koke_geom::OutputFrame::new(
            koke_geom::Point::new(0, 0),
            koke_geom::Size::new(1920, 1200).expect("a size"),
            Scale120::from_wire(180).expect("1.5"),
            koke_geom::Transform::Normal,
        )
        .expect("a frame"),
    );
    let (dues, encodes) = step_with(&mut fixture, |_| 0, EXTENT);
    assert_eq!(dues, [Due::Failed]);
    assert!(encodes.is_empty());
    let why = failed(settled(&mut fixture, &ticket));
    assert!(why.contains("changed its scale"), "{why}");
}

/// T7, D16: a shot is refused while the session is locked.
#[test]
fn a_shot_is_refused_while_the_session_is_locked() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut locker = fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(
        fixture.state_mut().shoot_window(None, true),
        Err(ShotRefusal::Refused("the session is locked".into()))
    );
    assert_eq!(fixture.state().window_shots_under_way(), 0);
}

/// T7, D16: a lock that begins fails every shot not read back yet; one read back (its writer
/// holds it) is written.
#[test]
fn a_lock_fails_the_shots_not_read_back() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let gate = fixture.state_mut().hold_screenshot_writers();
    let mut drawer = FakeCaptureDrawer::new();
    let read = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    fixture.state_mut().refresh_published();
    assert!(gate.arrived(1, WAIT), "its writer has it");
    let waiting = shoot(&mut fixture, None);

    let mut locker = fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    let why = failed(fixture.state_mut().window_shot_status(&waiting));
    assert!(why.contains("locked"), "{why}");
    gate.open();
    written(settled(&mut fixture, &read));
}

/// T8, D17 [R24]: a shot counts as a capture from its request until it is written: the badge
/// is wanted at once (behind until the redraw requests are taken); under `indicator = "none"`
/// it still counts, and no badge is wanted.
#[test]
fn a_window_shot_counts_as_a_capture_while_it_is_under_way() {
    use crate::config::{CaptureConfig, Config, IndicatorStyle};

    for badge in [true, false] {
        let (mut fixture, _base, _spool) = rig(false);
        if !badge {
            fixture.state_mut().use_config(Config {
                capture: CaptureConfig {
                    indicator: IndicatorStyle::None,
                    ..CaptureConfig::default()
                },
                ..Config::default()
            });
        }
        let (_app, _toplevel, _window) = mapped(&mut fixture);
        drop(fixture.state_mut().take_redraw());
        assert_eq!(fixture.state().captures_running(), 0);
        let mut drawer = FakeCaptureDrawer::new();
        let ticket = shoot(&mut fixture, None);
        assert_eq!(fixture.state().captures_running(), 1, "badge {badge}");
        assert_eq!(
            fixture.state().capture_indicator_behind(),
            badge,
            "the badge is wanted (badge {badge})"
        );
        drop(fixture.state_mut().take_redraw());
        assert!(!fixture.state().capture_indicator_behind());
        let encodes = step(&mut fixture);
        draw(&mut drawer, encodes);
        written(settled(&mut fixture, &ticket));
        assert_eq!(fixture.state().captures_running(), 0, "badge {badge}");
        assert_eq!(fixture.state().capture_indicator_behind(), badge);
    }
}

/// What the streams of `window` show and hold: the frame shares, the share's size and frame,
/// whether its tone is held, the texts' holders.
fn streams_of(fixture: &Fixture, window: WindowId) -> String {
    let state = fixture.state();
    format!(
        "{:?} {:?} {:?} {} {}",
        state.frame_shares(),
        state.share_size(window),
        state.capture_frame(window, Scale120::ONE),
        state.window_tone_held(window),
        state.ui_paint.texts().usage().holders,
    )
}

/// T12 [R28]: a shot of a window that a toplevel session and a window cast capture leaves
/// what they show and hold as it was (the shares, their size and frame, the tone's hold, the
/// texts' holders), and its Captured look turns on a second into the cast as without a shot,
/// the shot pending meanwhile.
#[test]
fn a_window_shot_touches_no_stream() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{CastId, CastRequest, CastSource, CastStarted, CursorMode};
    use koke_pipewire::{Memory, VideoFormat, XRGB8888};
    use koke_ui::StateAtom;

    use crate::testkit::fake_cast_stream::FakeCastStreams;

    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client, (96, 64));
    let mut lister = fixture.connect().expect("a lister");
    lister.bind_toplevel_list().expect("bound");
    fixture
        .settle(&mut [&mut client, &mut lister])
        .expect("settled");
    // Before the first share: the look turns on a second after that.
    let t0 = now();
    let pin = Pin::at(t0);
    let _session = lister.capture_foreign_toplevel(0).expect("a session");
    fixture
        .settle(&mut [&mut client, &mut lister])
        .expect("settled");
    let streams = FakeCastStreams::default();
    fixture.state_mut().serve_casts(Box::new(streams.clone()));
    let published = fixture.state().portal_windows()[0].id;
    let (answer, reply) = Reply::channel();
    fixture.state_mut().start_cast(
        CastRequest {
            id: CastId::from_raw(7),
            source: CastSource::Window { id: published },
            cursor: CursorMode::Hidden,
        },
        answer,
    );
    let stream = streams.opened()[0].clone();
    stream.ready(42);
    let format = VideoFormat {
        fourcc: XRGB8888,
        width: 96,
        height: 64,
        max_fps: (1000, 1),
        memory: Memory::Memfd,
    };
    stream.negotiate(format, 4);
    fixture.state_mut().dispatch_casts();
    assert_eq!(
        reply.wait_blocking(WAIT),
        Ok(CastStarted { node: 42 }),
        "the cast runs"
    );
    fixture.state_mut().refresh_published();
    let before = streams_of(&fixture, window);
    assert!(before.contains(&format!("{window:?}")), "shared: {before}");

    let ticket = shoot(&mut fixture, None);
    let captured = |fixture: &Fixture| {
        (fixture.state().decoration_atoms(window))
            .expect("mapped")
            .contains(StateAtom::Captured)
    };
    for (ms, on) in [(999, false), (1000, true), (1500, true)] {
        pin.set(after(t0, ms));
        fixture.state_mut().refresh_published();
        assert_eq!(captured(&fixture), on, "{ms} ms");
        assert_eq!(streams_of(&fixture, window), before, "during, {ms} ms");
    }
    assert_eq!(
        fixture.state_mut().window_shot_status(&ticket),
        ShotStatus::Pending
    );
    let mut drawer = FakeCaptureDrawer::new();
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    written(settled(&mut fixture, &ticket));
    assert_eq!(streams_of(&fixture, window), before, "after");
}

/// F5, D9 [R22]: a shot whose drawn extent is past the window shots' limits fails before
/// anything is encoded, holding no bytes.
#[test]
fn a_shot_past_the_limits_once_drawn_fails_before_its_readback() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let ticket = shoot(&mut fixture, None);
    let (dues, encodes) = step_with(&mut fixture, |_| 0, (8192, 4097));
    assert_eq!(dues, [Due::Draw]);
    assert!(encodes.is_empty(), "no encode");
    assert_eq!(fixture.state().window_shots_in_flight(), (0, 0));
    let why = failed(settled(&mut fixture, &ticket));
    assert!(why.contains("33562624 pixels"), "{why}");
}

/// D19: a shot whose window goes before it is read back fails.
#[test]
fn a_shot_whose_window_goes_fails() {
    let (mut fixture, _base, _spool) = rig(false);
    let (mut app, toplevel, _window) = mapped(&mut fixture);
    let ticket = shoot(&mut fixture, None);
    let _riding = step(&mut fixture);
    app.destroy_toplevel(toplevel).expect("destroyed");
    fixture.settle(&mut [&mut app]).expect("settled");
    let why = failed(fixture.state_mut().window_shot_status(&ticket));
    assert!(why.contains("went"), "{why}");
    assert_eq!(fixture.state().captures_running(), 0);
}

/// D19: a shot drawn on a device that is lost before it is read back fails.
#[test]
fn a_shot_on_a_lost_device_fails() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    drawer.draw(encodes);
    fixture.state_mut().refresh_published();
    fixture.state_mut().capture_device_lost();
    let why = failed(fixture.state_mut().window_shot_status(&ticket));
    assert!(why.contains("device was lost"), "{why}");
    assert_eq!(fixture.state().captures_running(), 0);
}

/// D19: a shot whose capture the renderer drops (drawn nothing) fails: a shot never rides
/// again.
#[test]
fn a_shot_whose_capture_the_renderer_drops_fails() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let ticket = shoot(&mut fixture, None);
    drop(step(&mut fixture));
    let why = failed(settled(&mut fixture, &ticket));
    assert!(why.contains("dropped"), "{why}");
    assert!(fixture.state().window_shot_jobs().is_empty(), "never again");
}

/// D19: a shot not read back within 3 s of its request fails.
#[test]
fn a_shot_not_read_back_within_its_deadline_fails() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let t0 = now();
    let pin = Pin::at(t0);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    drawer.draw(encodes);
    pin.set(after(t0, 2999));
    fixture.state_mut().refresh_published();
    assert_eq!(
        fixture.state_mut().window_shot_status(&ticket),
        ShotStatus::Pending
    );
    pin.set(after(t0, 3000));
    fixture.state_mut().refresh_published();
    let why = failed(fixture.state_mut().window_shot_status(&ticket));
    assert!(why.contains("3 s"), "{why}");
}

/// D19 [R10]: the capture deadline wakes the loop for a waiting shot at its readiness bound,
/// then at its deadline once it is drawn.
#[test]
fn the_capture_deadline_wakes_for_a_waiting_shot() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let t0 = now();
    let _pin = Pin::at(t0);
    let _ticket = shoot(&mut fixture, None);
    assert_eq!(fixture.state().capture_deadline(), Some(after(t0, 500)));
    let _riding = step(&mut fixture);
    assert_eq!(fixture.state().capture_deadline(), Some(after(t0, 3000)));
}

/// D19 [R10]: a readiness bound that passed is no deadline (the loop would spin) while the
/// shot is not drawn: its deadline is.
#[test]
fn a_passed_readiness_bound_is_no_deadline_while_the_shot_is_not_drawn() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let t0 = now();
    let pin = Pin::at(t0);
    let _ticket = shoot(&mut fixture, None);
    pin.set(after(t0, 600));
    assert_eq!(fixture.state().capture_deadline(), Some(after(t0, 3000)));
}

/// D7: a dressed shot whose texts are not up waits until its readiness bound, then is drawn
/// with what is up and says it was not ready.
#[test]
fn a_shot_past_its_readiness_bound_is_written_and_says_it_was_not_ready() {
    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, _window) = ssd(&mut fixture, &mut client, (96, 64));
    let t0 = now();
    let pin = Pin::at(t0);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    pin.set(after(t0, 499));
    let (dues, encodes) = step_with(&mut fixture, |_| 1, EXTENT);
    assert_eq!((dues, encodes.len()), (vec![Due::Wait], 0));
    pin.set(after(t0, 500));
    let (dues, encodes) = step_with(&mut fixture, |_| 1, EXTENT);
    assert_eq!(dues, [Due::Draw]);
    draw(&mut drawer, encodes);
    let shot = written(settled(&mut fixture, &ticket));
    assert!(shot.dressed && !shot.ready, "{shot:?}");
}

/// SHOT-A#2 (chapter 151): a shot whose decoration draws nothing in an image yet, with lookups
/// not up (a title-only decoration whose title is cold), waits for them like a dressed one;
/// past its readiness bound it is drawn undressed ("draws nothing") and says it was not ready.
#[test]
fn a_shot_whose_decoration_draws_nothing_yet_waits_then_is_undressed() {
    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, _window) = ssd(&mut fixture, &mut client, (96, 64));
    let t0 = now();
    let pin = Pin::at(t0);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let cold = |_: &Fixture, _: &ShotJob| ShotLook::made(false, 1);
    pin.set(after(t0, 499));
    let (dues, encodes) = step_looking(&mut fixture, cold, EXTENT);
    assert_eq!(
        (dues, encodes.len()),
        (vec![Due::Wait], 0),
        "its title not up: it waits"
    );
    pin.set(after(t0, 500));
    let (dues, encodes) = step_looking(&mut fixture, cold, EXTENT);
    assert_eq!(dues, [Due::Draw]);
    draw(&mut drawer, encodes);
    let shot = written(settled(&mut fixture, &ticket));
    assert!(!shot.dressed && !shot.ready, "{shot:?}");
    assert_eq!(
        shot.undressed.as_deref(),
        Some("its decoration draws nothing in a picture")
    );
    assert_eq!(
        ShotLook::made(false, 0),
        ShotLook::Undressed(Undressed::NothingDrawn)
    );
}

/// A texture store that uploads nothing (no GPU): the shot's texts are held and asked for,
/// never up.
struct NoTextures;

impl UiTextureStore for NoTextures {
    type Texture = VkTexture;
    type Error = &'static str;

    fn upload(
        &mut self,
        _width: u32,
        _height: u32,
        _pixels: &[u8],
        _counted: Tracked,
    ) -> Result<VkTexture, Self::Error> {
        Err("no GPU in this test")
    }

    fn holds(&self, _texture: &VkTexture) -> bool {
        false
    }
}

/// SHOT-A#4 (chapter 151): a shot's own text holders go once it is drawn (its layer drawn with
/// the pieces made before), before its read-back and its writing, the screen's staying.
#[test]
fn shot_texts_are_let_go_before_the_read_back() {
    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, window) = ssd(&mut fixture, &mut client, (96, 64));
    let titled = decoration_for("kokeWM", None, (96, 64));
    (fixture.state_mut().ui_paint).published(window, Some(UiShows::Decoration(titled)));
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let holders = |fixture: &Fixture| fixture.state().ui_paint.texts().usage().holders;
    let screen = holders(&fixture);
    let jobs = fixture.state().window_shot_jobs();
    let [job] = &jobs[..] else {
        panic!("one shot: {jobs:?}");
    };
    let spot = (fixture.state().shot_dress(job.id, job.scale)).expect("dressed");
    let made = (fixture
        .state_mut()
        .shot_pieces(job.id, job.viewer, &spot, &NoTextures))
    .expect("its pieces");
    assert!(
        holders(&fixture) > screen,
        "the premise: the shot's own holders ({} unready)",
        made.unready
    );

    let state = fixture.state_mut();
    state.window_shots_step_begins();
    // As the runtime does once its texts are up: due, admitted, its layer drawn, encoded.
    assert_eq!(
        state.window_shot_due(job, ShotLook::Dressed { unready: 0 }, now()),
        Due::Draw
    );
    let extent = smithay::utils::Size::from(EXTENT);
    let admitted = (state.window_shot_admit(job, extent, ROOMY, 0, None)).expect("admitted");
    let encode = state.window_shot_encode(admitted).expect("its encode");
    assert_eq!(
        holders(&fixture),
        screen,
        "drawn: the shot's holders go before its read-back"
    );
    draw(&mut drawer, vec![encode]);
    let shot = written(settled(&mut fixture, &ticket));
    assert!(shot.dressed, "{shot:?}");
    assert_eq!(holders(&fixture), screen, "written");
}

/// The image description of `requests` on a parametric creator of `manager`.
fn described(
    client: &mut TestClient,
    manager: ClientColorManager,
    requests: &[ParamsRequest],
) -> ClientImageDescription {
    let creator = client.create_params(manager).expect("a creator");
    for &request in requests {
        client.params(creator, request).expect("a request");
    }
    client.create_from_params(creator).expect("a create")
}

/// SHOT-A#9 (chapter 151; judgment-log 149.8 J-12373 (5)): a shot's dress and tone follow
/// its surfaces' colour: an untagged window is dressed and clipped; a PQ one is not dressed
/// (it needs its colour adapted) and is tone mapped; one of BT.2020's primaries on gamma 2.2
/// (clamped on the SDR output) is not dressed and is gamut mapped.
#[test]
fn shot_tones_follow_the_surfaces_colour() {
    use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
        Primaries, RenderIntent, TransferFunction,
    };

    use crate::output::capture::CaptureTone;

    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let manager = client.bind_color_manager(2).expect("a manager");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (toplevel, window) = ssd(&mut fixture, &mut client, (96, 64));
    let scale = Scale120::ONE;
    let shot = |fixture: &Fixture| {
        let state = fixture.state();
        (
            state.shot_dress(window, scale).err(),
            state.window_shot_color(window).tone,
        )
    };
    assert_eq!(shot(&fixture), (None, CaptureTone::Clip), "untagged");

    let surface = (client.get_color_surface(manager, toplevel)).expect("a colour surface");
    let named = |tf: TransferFunction, primaries: Primaries| {
        [
            ParamsRequest::TfNamed(tf.into()),
            ParamsRequest::PrimariesNamed(primaries.into()),
        ]
    };
    let rows = [
        (
            "PQ",
            named(TransferFunction::St2084Pq, Primaries::Bt2020),
            CaptureTone::ToneMapped,
        ),
        (
            "BT.2020 on SDR",
            named(TransferFunction::Gamma22, Primaries::Bt2020),
            CaptureTone::GamutMapped,
        ),
    ];
    for (row, requests, tone) in rows {
        let description = described(&mut client, manager, &requests);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let perceptual = RenderIntent::Perceptual.into();
        (client.set_surface_description(surface, description, perceptual)).expect("a set");
        client.commit(toplevel).expect("a commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            shot(&fixture),
            (Some(Undressed::ManagedColor), tone),
            "{row}"
        );
    }
}

/// T3, D11 [R14]: a shot's capture is an alpha capture into the compositor's memory, forced,
/// without the cursor, from nothing known.
#[test]
fn a_shots_encode_is_an_alpha_host_capture_forced_without_the_cursor() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let _ticket = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    let [encode] = &encodes[..] else {
        panic!("one encode: {encodes:?}");
    };
    assert!(
        matches!(
            encode.dest,
            CaptureDest::Host {
                format: HostFormat::Alpha,
                ..
            }
        ),
        "{:?}",
        encode.dest
    );
    assert!(encode.force, "forced");
    assert!(!encode.cursor, "no cursor");
    assert_eq!((encode.since, encode.news_since), (None, None));
    assert!(encode.damage.is_empty());
}

/// T6, D15 [R23]: a window that decorates itself and a fullscreen one are shot undressed,
/// saying why in the shot's own words.
#[test]
fn an_undressed_shot_says_why() {
    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let client_side = csd(&mut fixture, &mut client);
    let (full, fullscreen) = ssd(&mut fixture, &mut client, (96, 64));
    client.set_fullscreen(full).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(full).expect("acked");
    fixture.settle(&mut [&mut client]).expect("settled");
    let mut drawer = FakeCaptureDrawer::new();
    for window in [client_side, fullscreen] {
        let id = identifier(&mut fixture, window);
        let ticket = shoot(&mut fixture, Some(&id));
        let encodes = step(&mut fixture);
        draw(&mut drawer, encodes);
        let shot = written(settled(&mut fixture, &ticket));
        assert!(!shot.dressed, "{shot:?}");
        assert_eq!(
            shot.undressed.as_deref(),
            Some("kokeWM draws no decoration for it"),
            "{window:?}"
        );
    }
}

/// T9, D21 [R19]: a shot whose file cannot be made (something is at its name) fails, leaves
/// what is there, and holds nothing after.
#[test]
fn a_shot_whose_file_cannot_be_written_fails() {
    let (mut fixture, _base, spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let planted = spool.join(format!("{ticket}.png"));
    fs::write(&planted, b"planted").expect("planted");
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    let why = failed(settled(&mut fixture, &ticket));
    assert!(why.contains("cannot be made"), "{why}");
    assert_eq!(fs::read(&planted).expect("there"), b"planted", "untouched");
    assert_eq!(fixture.state().window_shots_in_flight(), (0, 0));
    assert_eq!(fixture.state().captures_running(), 0);
}

/// D13 [R20]: a caller that fetches its shots and never removes their files is refused once
/// 32 files are in the spool, a shot under way counted as a file to come.
#[test]
fn a_caller_that_fetches_and_never_removes_is_refused_at_the_spools_cap() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let mut taken = |fixture: &mut Fixture, ticket: &str| {
        let encodes = step(fixture);
        draw(&mut drawer, encodes);
        matches!(settled(fixture, ticket), ShotStatus::Written(_))
    };
    for n in 0..31 {
        let ticket = shoot(&mut fixture, None);
        assert!(taken(&mut fixture, &ticket), "shot {n}");
    }
    let last = shoot(&mut fixture, None);
    let refused = |fixture: &mut Fixture| {
        let refused = fixture.state_mut().shoot_window(None, true);
        assert!(
            matches!(&refused, Err(ShotRefusal::Refused(why)) if why.contains("32 files")),
            "{refused:?}"
        );
    };
    refused(&mut fixture);
    assert!(taken(&mut fixture, &last), "the 32nd");
    refused(&mut fixture);
}

/// D11 [R21]: one shot is drawn a loop: of two due shots the second is behind (the loop owner
/// wakes again) and drawn in the next step; a shot that waits for its texts ahead of a due one
/// does not hold it.
#[test]
fn two_waiting_shots_draw_in_two_loops() {
    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let (_toplevel, _window) = ssd(&mut fixture, &mut client, (96, 64));
    let _pin = Pin::at(now());
    let _first = shoot(&mut fixture, None);
    let _second = shoot(&mut fixture, None);
    let (dues, encodes) = step_with(&mut fixture, |_| 0, EXTENT);
    assert_eq!((dues, encodes.len()), (vec![Due::Draw, Due::Behind], 1));
    assert!(
        fixture.state().window_shots_behind(),
        "the loop wakes again"
    );
    let (dues, encodes) = step_with(&mut fixture, |_| 0, EXTENT);
    assert_eq!((dues, encodes.len()), (vec![Due::Draw], 1));

    let unready = shoot(&mut fixture, None);
    let _ready = shoot(&mut fixture, None);
    let first_n = fixture.state().window_shot_jobs()[0].n;
    let (dues, encodes) = step_with(&mut fixture, |n| usize::from(n == first_n), EXTENT);
    assert_eq!((dues, encodes.len()), (vec![Due::Wait, Due::Draw], 1));
    assert_eq!(
        fixture.state_mut().window_shot_status(&unready),
        ShotStatus::Pending
    );
}

/// D19 [R21]: a shot left behind for the next loop that ends before it (here by a lock) wakes no
/// more loops: the loop owner would spin until another shot came.
#[test]
fn a_shot_left_behind_that_ends_wakes_no_more_loops() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let _first = shoot(&mut fixture, None);
    let _second = shoot(&mut fixture, None);
    let (dues, _riding) = step_with(&mut fixture, |_| 0, EXTENT);
    assert_eq!(dues, [Due::Draw, Due::Behind]);
    assert!(fixture.state().window_shots_behind());
    let mut locker = fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert_eq!(fixture.state().window_shots_under_way(), 0, "both failed");
    assert!(!fixture.state().window_shots_behind(), "no loop to wake");
}

/// D19 [R21]: one writer thread at a time: the second shot read back waits until the first is
/// written.
#[test]
fn one_window_shot_writer_at_a_time() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let gate = fixture.state_mut().hold_screenshot_writers();
    let mut drawer = FakeCaptureDrawer::new();
    let first = shoot(&mut fixture, None);
    let second = shoot(&mut fixture, None);
    for _ in 0..2 {
        let encodes = step(&mut fixture);
        draw(&mut drawer, encodes);
    }
    fixture.state_mut().refresh_published();
    assert!(gate.arrived(1, WAIT), "the first's writer");
    fixture.state_mut().refresh_published();
    assert!(
        !gate.arrived(2, Duration::from_millis(200)),
        "the second's picture waits"
    );
    for ticket in [&first, &second] {
        assert_eq!(
            fixture.state_mut().window_shot_status(ticket),
            ShotStatus::Pending
        );
    }
    gate.open();
    written(settled(&mut fixture, &first));
    written(settled(&mut fixture, &second));
}

/// D10 [R8]: once a shot is read back the loop owner wakes again and the runtime takes the
/// pool back, once.
#[test]
fn a_read_back_shot_asks_for_its_pool_to_be_taken_back() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    assert!(!fixture.state().window_shots_behind(), "not read back yet");
    draw(&mut drawer, encodes);
    fixture.state_mut().refresh_published();
    assert!(fixture.state().window_shots_behind(), "read back");
    assert!(fixture.state_mut().take_window_shot_read_back());
    assert!(!fixture.state_mut().take_window_shot_read_back(), "once");
    assert!(!fixture.state().window_shots_behind());
    written(settled(&mut fixture, &ticket));
}

/// Review fix (judgment-log 149.11, M1): kokeWM's log names a shot's window by the identifier
/// `--id` takes and `debug toplevels` tells (its internal slot beside it), so a line can be
/// matched to the window shot.
#[test]
fn a_shots_log_line_names_the_window_by_its_identifier() {
    use crate::testkit::log_capture::capture;

    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, window) = mapped(&mut fixture);
    let id = identifier(&mut fixture, window);
    let (ticket, log) = capture(|| fixture.state_mut().shoot_window(Some(&id), true));
    let ticket = ticket.expect("a ticket");
    let [line] = log.lines("a window screenshot is asked")[..] else {
        panic!("logged once: {log:?}");
    };
    assert_eq!(line.field("window"), Some(id.as_str()), "{line:?}");
    assert_eq!(line.field("ticket"), Some(ticket.as_str()), "{line:?}");
}

/// Review fix (judgment-log 149.11, m1 of the correctness review, m2 of the streams review):
/// a writer thread that panics fails its shot, its ticket saying so, and leaves nothing under
/// way (no bytes held, no capture counted, no file); the next shot is written.
#[test]
fn a_writer_that_panics_fails_its_shot_and_the_next_is_written() {
    let (mut fixture, _base, spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    fixture.state_mut().panic_next_window_shot_writer();
    let first = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    let why = failed(settled(&mut fixture, &first));
    assert!(why.contains("writer stopped"), "{why}");
    assert_eq!(fixture.state().window_shots_under_way(), 0);
    assert_eq!(fixture.state().captures_running(), 0);
    assert_eq!(fixture.state().window_shots_in_flight(), (0, 0));
    assert!(!spool.join(format!("{first}.png")).exists(), "no file");

    let second = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    written(settled(&mut fixture, &second));
}

/// Review fix (judgment-log 149.11, m1 of the streams review): shots asked together while the
/// spool had room are written only while its files hold less than 256 MiB: the one handed to
/// the writer below it is written, the next one fails, and no file of it is made.
#[test]
fn a_shot_is_not_written_once_the_spools_files_hold_256_mib() {
    use super::spool::SPOOL_MAX;

    let (mut fixture, _base, spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let first = shoot(&mut fixture, None);
    let second = shoot(&mut fixture, None);
    for _ in 0..2 {
        let encodes = step(&mut fixture);
        draw(&mut drawer, encodes);
    }
    fixture.state_mut().count_window_shot_file(SPOOL_MAX - 1);
    written(settled(&mut fixture, &first));
    let why = failed(settled(&mut fixture, &second));
    assert!(why.contains("268435456 bytes"), "{why}");
    assert!(!spool.join(format!("{second}.png")).exists(), "no file");
    assert_eq!(fixture.state().window_shots_in_flight(), (0, 0));
    assert_eq!(fixture.state().window_shots_under_way(), 0);
}

/// Review pin (judgment-log 149.11, correctness review m2 (a)): at its ticket's expiry a shot
/// read back and queued behind another's writer ends (`not_found`: its ticket went), giving
/// back its bytes; the one its writer writes goes on, and its file is counted, so that it is
/// removed 30 s after it was written.
#[test]
fn an_expired_ticket_ends_its_queued_shot_and_spares_the_one_written() {
    let (mut fixture, _base, spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let t0 = now();
    let pin = Pin::at(t0);
    let gate = fixture.state_mut().hold_screenshot_writers();
    let mut drawer = FakeCaptureDrawer::new();
    let first = shoot(&mut fixture, None);
    let second = shoot(&mut fixture, None);
    for _ in 0..2 {
        let encodes = step(&mut fixture);
        draw(&mut drawer, encodes);
    }
    fixture.state_mut().refresh_published();
    assert!(gate.arrived(1, WAIT), "the first's writer has it");
    let one = 2 * 72 * 56 * 4;
    assert_eq!(fixture.state().window_shots_in_flight(), (one, one));

    pin.set(after(t0, 30_000));
    fixture.state_mut().refresh_published();
    assert_eq!(
        fixture.state_mut().window_shot_status(&second),
        ShotStatus::NotFound,
        "its ticket went"
    );
    assert_eq!(
        fixture.state().window_shots_under_way(),
        1,
        "the one its writer writes goes on"
    );
    assert_eq!(
        fixture.state().window_shots_in_flight(),
        (0, 0),
        "the queued one's bytes are given back"
    );

    gate.open();
    for _ in 0..POLLS {
        fixture.state_mut().refresh_published();
        if fixture.state().window_shots_under_way() == 0 {
            break;
        }
        std::thread::sleep(POLL);
    }
    assert_eq!(fixture.state().window_shots_under_way(), 0, "written");
    let file = spool.join(format!("{first}.png"));
    assert!(file.exists(), "its file, though no ticket names it");
    assert_eq!(
        fixture.state_mut().window_shot_status(&first),
        ShotStatus::NotFound
    );
    pin.set(after(t0, 59_999));
    fixture.state_mut().refresh_published();
    assert!(file.exists(), "kept for 30 s after it was written");
    pin.set(after(t0, 60_000));
    fixture.state_mut().refresh_published();
    assert!(!file.exists(), "counted: gone 30 s after it was written");
}

/// Review pin (judgment-log 149.11, correctness review m2 (b)): a shot that still waits when
/// the device is lost is not failed: it is drawn on the next device and written.
#[test]
fn a_waiting_shot_outlives_a_device_loss() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    fixture.state_mut().capture_device_lost();
    assert_eq!(
        fixture.state_mut().window_shot_status(&ticket),
        ShotStatus::Pending
    );
    let encodes = step(&mut fixture);
    assert_eq!(encodes.len(), 1, "drawn after the loss");
    draw(&mut drawer, encodes);
    written(settled(&mut fixture, &ticket));
}

/// Review pin (judgment-log 149.11, correctness review m2 (c)): with eight tickets live, a
/// ninth shot is refused, saying so, and nothing more is under way.
#[test]
fn a_ninth_live_ticket_is_refused() {
    let (mut fixture, _base, _spool) = rig(false);
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    for _ in 0..8 {
        shoot(&mut fixture, None);
    }
    assert_eq!(
        fixture.state_mut().shoot_window(None, true),
        Err(ShotRefusal::Refused(
            "8 window shots are waiting to be fetched".into()
        ))
    );
    assert_eq!(fixture.state().window_shots_under_way(), 8);
}

/// Review pin (judgment-log 149.11, correctness review m2 (d)): a window whose frame is past
/// the window shots' limits at its scale already is refused at the request: no ticket, nothing
/// under way (here a side past 16384 px).
#[test]
fn a_window_past_the_limits_is_refused_at_the_request() {
    let (mut fixture, _base, _spool) = rig(false);
    let mut client = fixture.connect().expect("a client");
    let window = csd_sized(&mut fixture, &mut client, (16_400, 8));
    let id = identifier(&mut fixture, window);
    let refused = fixture.state_mut().shoot_window(Some(&id), true);
    assert!(
        matches!(&refused, Err(ShotRefusal::Refused(why)) if why.contains("over 16384")),
        "{refused:?}"
    );
    assert_eq!(fixture.state().window_shots_under_way(), 0);
    assert_eq!(fixture.state().captures_running(), 0);
}

/// Review pin (judgment-log 149.11, correctness review m2): without a spool, and with a spool
/// whose path is not UTF-8, a shot is refused, saying why, before any ticket.
#[test]
fn a_shot_without_a_usable_spool_is_refused() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, _toplevel, _window) = mapped(&mut fixture);
    assert_eq!(
        fixture.state_mut().shoot_window(None, true),
        Err(ShotRefusal::Refused(
            "kokeWM has no spool for window shots".into()
        ))
    );
    let base = tempfile::tempdir().expect("a directory");
    let path = base.path().join(OsStr::from_bytes(b"kokewm-\xff-shots"));
    fixture.state_mut().open_window_shot_spool(&path);
    let refused = fixture.state_mut().shoot_window(None, true);
    assert!(
        matches!(&refused, Err(ShotRefusal::Refused(why)) if why.contains("not a UTF-8 path")),
        "{refused:?}"
    );
    assert!(!path.exists(), "nothing made");
    assert_eq!(fixture.state().window_shots_under_way(), 0);
}

/// ADR-045 decision 4: a shot of a window hidden from every capture is refused, and fails when
/// the rule comes to match before it is drawn; one hidden from the shares alone is taken.
#[test]
fn a_shot_of_a_window_hidden_from_every_capture_is_refused() {
    let rule = |from: &str| format!("[[capture.hide]]\ntitle = \"Vault\"\nfrom = \"{from}\"\n");
    let config = tempfile::tempdir().expect("a directory");
    let write = |rules: &str| fs::write(config.path().join("config.toml"), rules).expect("a file");
    let (mut fixture, _base, _spool) = rig(false);
    let (mut app, toplevel, _window) = mapped(&mut fixture);
    app.set_title(toplevel, "Vault").expect("a title");
    app.commit(toplevel).expect("a commit");
    fixture.settle(&mut [&mut app]).expect("settled");
    write(&rule("shares"));
    let dir = config.path().to_owned();
    fixture.state_mut().start_config(Some(dir), ModContext::Tty);
    let mut drawer = FakeCaptureDrawer::new();
    let ticket = shoot(&mut fixture, None);
    let encodes = step(&mut fixture);
    draw(&mut drawer, encodes);
    written(settled(&mut fixture, &ticket));

    let waiting = shoot(&mut fixture, None);
    write(&rule("captures"));
    fixture.state_mut().reload_config().expect("reloaded");
    assert!(step(&mut fixture).is_empty(), "not drawn");
    let why = failed(settled(&mut fixture, &waiting));
    assert!(why.contains("capture.hide"), "{why}");
    let refused = fixture.state_mut().shoot_window(None, true);
    assert!(
        matches!(&refused, Err(ShotRefusal::Refused(why)) if why.contains("capture.hide")),
        "{refused:?}"
    );
}
