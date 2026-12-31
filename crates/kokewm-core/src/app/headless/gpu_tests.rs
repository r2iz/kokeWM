// SPDX-License-Identifier: GPL-3.0-or-later
//! The headless mode on the real GPU (feature `gpu-tests`): its outputs as `--outputs` makes
//! them, a window drawn into the offscreen buffer of its output (read back by an independent
//! device), the clients' frame callbacks and presentation feedback at the vblanks of each
//! output's grid, and a clean exit with the census and validation checks. Run through
//! `scripts/check-gpu.sh`.
//!
//! Every session runs with `--validation fatal`, and its [`ValidationGate`] fails the test,
//! once the session is gone, on any validation message.

use std::ffi::OsString;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use calloop::EventLoop;
use koke_geom::{Point, Scale120};
use koke_gpu::testing::{GpuTestEnv, SecondDevice};
use koke_render::reference::Image8;
use koke_time::{Clock as _, MonoTime};

use super::HeadlessApp;
use crate::app::cli::{LaunchConfig, ValidationMode};
use crate::app::clock::MonotonicClock;
use crate::app::control::{BackendControl, ConfigureMode, ControlError};
use crate::app::ipc::IpcTarget as _;
use crate::app::recovery::{RealLoss, Recovery, RecoveryLimits, RecoveryPolicy};
use crate::app::selfcheck::ExitStatus;
use crate::app::stop::Stop;
use crate::output::configure::{DesiredColor, HeadId, Power};
use crate::testkit::client::{
    CaptureFrameState, ClientCaptureFrame, ClientToplevel, FeedbackEvent, PresentedFeedback,
    ShmContents, TestClient,
};
use crate::testkit::validation_gate::ValidationGate;
use crate::vk_smithay::testing::read_image;

mod color_budget;
mod counts;
mod crossfades;
mod ghosts;
mod hidden;
mod locked;
mod losses;
mod overlays;
mod shader_losses;
mod shares;
mod shots;
mod sky_losses;
mod small_protocols;
mod starts;
mod switched;
mod text_shadows;
mod virtual_monitors;

/// The most loop iterations any wait may take.
const MAX_ITERATIONS: usize = 2_000;
/// How long one iteration waits for an event: a vblank timer wakes it sooner.
const DISPATCH: Duration = Duration::from_millis(5);
/// The outputs of the tests: a small one at 60 Hz, and one at 30 Hz and scale 2 right of it.
const OUTPUTS: &str = "320x240@60,160x120@30:2";
/// The window's white buffer.
const WINDOW: (i32, i32) = (64, 48);
/// The `kind` flag `vsync` of a presentation feedback.
const VSYNC: u32 = 1;

/// The headless mode and its loop.
struct Session {
    event_loop: EventLoop<'static, HeadlessApp>,
    app: HeadlessApp,
    validation: ValidationMode,
    /// Declared last, so that it checks once the app has dropped the device.
    _validation: ValidationGate,
}

impl Session {
    /// The headless mode with `--outputs OUTPUTS --validation fatal --debug-no-trial-markers`
    /// (the heavy effects run when a test sets their transitions) and `args`, on the GPU of
    /// `env`.
    fn start(env: &GpuTestEnv, args: &[&str]) -> Self {
        Self::start_with(env, OUTPUTS, ValidationMode::Fatal, args)
    }

    /// As [`Session::start`], with `--outputs outputs` and the validation `validation` (off
    /// for a timing measurement).
    fn start_with(
        env: &GpuTestEnv,
        outputs: &str,
        validation: ValidationMode,
        args: &[&str],
    ) -> Self {
        let mode = match validation {
            ValidationMode::Off => "off",
            ValidationMode::On => "on",
            ValidationMode::Fatal => "fatal",
        };
        let head = ["kokewm", "--backend", "headless", "--outputs", outputs];
        let flags = ["--validation", mode, "--debug-no-trial-markers"];
        let args = head.iter().chain(&flags).chain(args).map(OsString::from);
        let cfg = LaunchConfig::parse(args).expect("a valid command line");
        let event_loop: EventLoop<'static, HeadlessApp> =
            EventLoop::try_new().expect("an event loop");
        let mut app = HeadlessApp::start(
            &cfg,
            env.device().info().render_node,
            event_loop.handle(),
            event_loop.get_signal(),
        )
        .expect("the headless mode starts");
        // The backend retired the built-ins (E4): the default package a stage-4 host declares
        // runs the configured effects.
        app.runtime.state_mut().hold_the_default_package();
        let gate = ValidationGate::new(app.runtime.renderer_mut().gpu());
        Self {
            event_loop,
            app,
            validation,
            _validation: gate,
        }
    }

    /// A client connected over a socket pair, its globals bound.
    fn connect(&mut self) -> TestClient {
        let (server, client) = UnixStream::pair().expect("a socket pair");
        self.app
            .runtime
            .insert_client(server)
            .expect("the client is accepted");
        let mut client = TestClient::new(client).expect("a client");
        let token = client.sync();
        self.until(&mut client, "the binds are processed", |_, c| {
            c.is_synced(token)
        });
        client
    }

    /// One loop iteration, as `EventLoop::run` does, then the client reads its events.
    fn iterate(&mut self, client: Option<&mut TestClient>) {
        if let Some(client) = &client {
            client.flush().expect("the client flushes");
        }
        self.event_loop
            .dispatch(Some(DISPATCH), &mut self.app)
            .expect("the loop dispatches");
        self.app.after_iteration();
        if let Some(client) = client {
            client.read_and_dispatch().expect("the client reads");
        }
    }

    /// Iterates until `done` holds.
    fn until(
        &mut self,
        client: &mut TestClient,
        what: &str,
        mut done: impl FnMut(&Session, &TestClient) -> bool,
    ) {
        for _ in 0..MAX_ITERATIONS {
            if done(self, client) {
                return;
            }
            self.iterate(Some(client));
        }
        panic!("{what}: not within {MAX_ITERATIONS} iterations");
    }

    /// Iterates without a client until `done` holds.
    fn until_alone(&mut self, what: &str, mut done: impl FnMut(&Session) -> bool) {
        for _ in 0..MAX_ITERATIONS {
            if done(self) {
                return;
            }
            self.iterate(None);
        }
        panic!("{what}: not within {MAX_ITERATIONS} iterations");
    }

    /// Whether every output has shown a frame and has nothing left to draw or flip.
    fn settled(&self) -> bool {
        let shown = self.app.stop.frames() >= self.app.heads.len() as u64;
        shown
            && self.app.heads.iter().all(|h| {
                !h.vblanks.is_pending() && h.render_target.is_none() && !h.clock.has_work()
            })
    }

    /// What output `index` shows, as `second` reads it.
    fn screen(&mut self, index: usize, second: &SecondDevice) -> Image8 {
        // Not kept: a buffer the test holds would outlive the exit.
        let buffer = self.app.heads[index]
            .output
            .presenter_mut()
            .shown()
            .cloned()
            .expect("a frame shown");
        read_image(second, &buffer)
    }

    /// Maps a toplevel showing an opaque white `WINDOW` buffer, and waits until every output
    /// shows it and has nothing left to draw.
    fn map_white_window(&mut self, client: &mut TestClient) -> ClientToplevel {
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        let (width, height) = WINDOW;
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        client.request_frame(toplevel).expect("a frame request");
        self.until(client, "the window's frame callback is done", |_, c| {
            c.frames_done(toplevel) >= 1
        });
        self.until(client, "the outputs settle", |s, _| s.settled());
        toplevel
    }

    /// Commits `toplevel`'s buffer again with a presentation feedback request, and returns
    /// what the feedback was told.
    fn present_again(
        &mut self,
        client: &mut TestClient,
        toplevel: ClientToplevel,
    ) -> PresentedFeedback {
        let feedback = client
            .request_presentation_feedback(toplevel)
            .expect("a presentation feedback");
        let (width, height) = WINDOW;
        client
            .attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        self.until(client, "the feedback is told", |_, c| {
            c.feedback_event(feedback).is_some()
        });
        match client.feedback_event(feedback) {
            Some(FeedbackEvent::Presented(presented)) => presented.clone(),
            other => panic!("the commit did not show: {other:?}"),
        }
    }

    /// Ends the session as kokewm does: a requested stop, then the exit with the census
    /// check, which must be clean.
    fn end(mut self) {
        self.app.stop.stop(Stop::Requested);
        let Self {
            mut event_loop,
            app,
            validation,
            ..
        } = self;
        let status = app.exit(&mut event_loop, true, validation);
        assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    }
}

/// The pixels of `image` that are opaque white (every channel 255).
fn white_pixels(image: &Image8) -> usize {
    (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let at = (y * image.stride + x * 4) as usize;
            image.bytes[at..at + 3].iter().all(|&b| b == 255)
        })
        .count()
}

/// `--outputs` makes the outputs left to right, named `HEADLESS-n`, each with its mode,
/// refresh and scale, and draws a first frame on each.
#[test]
fn the_outputs_are_made_left_to_right_as_asked_and_each_shows_a_frame() {
    let env = GpuTestEnv::new("the_outputs_are_made_left_to_right_as_asked");
    let mut s = Session::start(&env, &[]);

    s.until_alone("each output shows its first frame", Session::settled);

    let outputs: Vec<_> = s
        .app
        .heads
        .iter()
        .map(|h| {
            let output = h.output.output();
            let mode = output.current_mode().expect("a mode");
            let frame = s.app.runtime.state().output_frame(h.id).expect("a frame");
            (
                output.name(),
                (mode.size.w, mode.size.h, mode.refresh),
                frame.origin(),
                frame.scale(),
            )
        })
        .collect();
    assert_eq!(
        outputs,
        [
            (
                "HEADLESS-1".to_owned(),
                (320, 240, 60_000),
                Point::new(0, 0),
                Scale120::ONE
            ),
            (
                "HEADLESS-2".to_owned(),
                (160, 120, 30_000),
                Point::new(320, 0),
                Scale120::from_wire(240).expect("2")
            ),
        ]
    );
    assert_eq!(s.app.stop.frames(), 2, "one first frame each");
    s.end();
    env.finish();
}

/// A window shows on its output's offscreen buffer, read back by an independent device; the
/// other output stays black.
#[test]
fn a_window_shows_in_the_offscreen_buffer_of_its_output() {
    let env = GpuTestEnv::new("a_window_shows_in_the_offscreen_buffer_of_its_output");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();

    let toplevel = s.map_white_window(&mut client);

    assert_eq!(client.entered_output_names(toplevel), ["HEADLESS-1"]);
    let first = s.screen(0, &second);
    assert_eq!((first.width, first.height), (320, 240));
    let (width, height) = WINDOW;
    assert_eq!(white_pixels(&first), (width * height) as usize);
    let other = s.screen(1, &second);
    assert_eq!((other.width, other.height), (160, 120));
    assert_eq!(white_pixels(&other), 0);
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A commit shows at a vblank of its output's grid: its feedback has the output's refresh,
/// vsync and no hardware clock, and two commits a few frames apart show at vblanks whose
/// times differ by their sequence numbers' difference times the refresh.
#[test]
fn commits_show_at_the_vblanks_of_their_outputs_grid() {
    let env = GpuTestEnv::new("commits_show_at_the_vblanks_of_their_outputs_grid");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let refresh = s.app.heads[0].vblanks.refresh();

    let first = s.present_again(&mut client, toplevel);
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    let second = s.present_again(&mut client, toplevel);

    for presented in [&first, &second] {
        assert_eq!(presented.refresh, refresh);
        assert_eq!(
            presented.flags, VSYNC,
            "a timer's vblank: no hardware clock"
        );
        assert_eq!(presented.outputs, ["HEADLESS-1"]);
    }
    assert!(second.seq > first.seq);
    let vblanks = u32::try_from(second.seq - first.seq).expect("a few vblanks");
    assert_eq!(second.time - first.time, refresh * vblanks);
    drop(client);
    s.end();
    env.finish();
}

/// ADR-006 (Z5b): a synthetic vblank's time goes to the output's clock as the frame seen,
/// so the frame drawn for the damage left behind the flip targets the next vblank of the
/// grid, not a refresh after the loop looked.
#[test]
fn the_frame_after_a_vblank_targets_the_next_vblank_of_the_grid() {
    let env = GpuTestEnv::new("the_frame_after_a_vblank_targets_the_next_vblank_of_the_grid");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let refresh = s.app.heads[0].vblanks.refresh();
    let grid = MonoTime::from_since_origin(s.present_again(&mut client, toplevel).time);

    let (width, height) = WINDOW;
    for _ in 0..MAX_ITERATIONS {
        let head = &s.app.heads[0];
        if head.vblanks.is_pending() && head.clock.has_work() {
            break;
        }
        client
            .attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        s.iterate(Some(&mut client));
    }
    let head = &s.app.heads[0];
    assert!(
        head.vblanks.is_pending() && head.clock.has_work(),
        "damage waits behind a flip"
    );
    // The flip alone, without the iteration's end that draws the frame it asks for.
    for _ in 0..MAX_ITERATIONS {
        if !s.app.heads[0].vblanks.is_pending() {
            break;
        }
        s.event_loop
            .dispatch(Some(DISPATCH), &mut s.app)
            .expect("the loop dispatches");
    }

    let target = s.app.heads[0].render_target.expect("a frame is asked for");
    let since = target
        .checked_duration_since(grid)
        .expect("a target after the frame seen before");
    assert_eq!(
        since.as_nanos() % refresh.as_nanos(),
        0,
        "{target:?} is on the grid of {grid:?} every {refresh:?}"
    );
    drop(client);
    s.end();
    env.finish();
}

/// ADR-027 decision 7 (m4-plan N3): a window that fades in as it opens is drawn frame after
/// frame to the fade's end without a commit of its client, then the outputs draw nothing;
/// its last frame shows it as it is (the default package's fade: `Session::start_with`).
#[test]
fn an_opening_window_is_drawn_to_the_end_of_its_fade_and_then_nothing() {
    let env = GpuTestEnv::new("an_opening_window_is_drawn_to_the_end_of_its_fade_and_then_nothing");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut defaults = crate::fx::TransitionDefaults::AT_ONCE;
    defaults.set(
        crate::fx::Trigger::Open,
        Some(crate::fx::TransitionSpec {
            effect: crate::fx::EffectKind::Fade,
            duration: Duration::from_millis(300),
            curve: koke_anim::Curve::wf_linear(),
            params: None,
        }),
    );
    s.app.runtime.state_mut().set_transition_defaults(defaults);
    let mut client = s.connect();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let before = s.app.stop.frames();

    s.map_white_window(&mut client);
    let drawn = s.app.stop.frames() - before;
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }

    // 300 ms at 60 Hz is 18 frames; the client committed once.
    assert!(drawn >= 12, "{drawn} frames");
    assert_eq!(
        s.app.stop.frames() - before,
        drawn,
        "a quiet desktop draws nothing"
    );
    let (width, height) = WINDOW;
    assert_eq!(
        white_pixels(&s.screen(0, &second)),
        (width * height) as usize
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// A client that asks for a frame callback at each one gets one per refresh of its output:
/// the vblanks pace it, not the loop.
#[test]
fn frame_callbacks_follow_the_refresh_of_the_output() {
    let env = GpuTestEnv::new("frame_callbacks_follow_the_refresh_of_the_output");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let frames = 30;

    let before = client.frames_done(toplevel);
    let started = MonotonicClock.now();
    for n in 1..=frames {
        client.request_frame(toplevel).expect("a frame request");
        let (width, height) = WINDOW;
        client
            .attach_shm(toplevel, ShmContents::White { width, height })
            .expect("the buffer commit");
        s.until(&mut client, "the frame callback", |_, c| {
            c.frames_done(toplevel) >= before + n
        });
    }
    let took = MonotonicClock.now().saturating_duration_since(started);

    let refresh = s.app.heads[0].vblanks.refresh();
    let at_least = refresh * u32::try_from(frames - 1).expect("a few frames");
    assert!(
        took >= at_least,
        "{frames} frame callbacks took {took:?}, less than {at_least:?}: not paced by the \
         vblanks"
    );
    drop(client);
    s.end();
    env.finish();
}

/// The headless mode has no VT and keeps its outputs as `--outputs` made them: of the
/// backend actions, only the exit happens. kokectl's output requests are unsupported, and
/// `debug frames` lists every output.
#[test]
fn the_headless_backend_does_nothing_it_is_asked_but_the_exit() {
    let env = GpuTestEnv::new("the_headless_backend_does_nothing_it_is_asked_but_the_exit");
    let mut s = Session::start(&env, &[]);
    s.until_alone("each output shows its first frame", Session::settled);
    let unsupported = |r: Result<(), ControlError>| matches!(r, Err(ControlError::Unsupported));

    assert!(unsupported(s.app.switch_vt(2)));
    assert!(unsupported(
        s.app.configure_outputs(ConfigureMode::Test, &[])
    ));
    assert!(unsupported(s.app.set_power(HeadId(0), Power::Off)));
    assert!(unsupported(s.app.set_color(HeadId(1), DesiredColor::Sdr)));
    let frames = s.app.recent_frames();
    assert_eq!(frames.len(), 2);
    assert!(frames.iter().all(|(_, recent)| recent.len() == 1));
    assert!(!s.app.stop.is_stopping());

    s.app.request_exit();

    assert!(matches!(s.app.stop.reason(), Some(Stop::Requested)));
    s.end();
    env.finish();
}

/// A loss injected as `kokectl debug gpu-lost` does (`--debug-allow-gpu-lost`) is rebuilt
/// in the process (ADR-021): every output draws a frame of the new device, which flips and
/// stops the watchdog, the window shows again, one device is left, and no validation
/// message (the gate checks both generations).
#[test]
fn a_lost_device_is_rebuilt_and_every_output_flips_a_frame_of_the_new_one() {
    let env = GpuTestEnv::new("a_lost_device_is_rebuilt_and_every_output_flips");
    let second = env.second_device();
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost"]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let frames = s.app.stop.frames();

    assert!(s.app.allow_gpu_lost());
    s.app.inject_gpu_lost();
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() == 1 || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.until(&mut client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    s.until(&mut client, "the outputs settle", |s, _| s.settled());

    assert!(s.app.stop.frames() >= frames + 2, "each output drew again");
    let devices = s
        .app
        .runtime
        .state()
        .census()
        .snapshot()
        .count(koke_gpu::census_keys::DEVICES);
    assert_eq!(devices, 1);
    assert_eq!(
        s.app.runtime.renderer_mut().gpu().epoch(),
        koke_gpu::DeviceEpoch::FIRST.next()
    );
    let (width, height) = WINDOW;
    assert_eq!(
        white_pixels(&s.screen(0, &second)),
        (width * height) as usize
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// CP-M3-1a's D3-03 (J-375): a frame queued before a device loss and still waiting for its
/// vblank when the rebuild runs was cancelled with the lost device, so it never flips: its
/// feedback is discarded, and the output draws a frame of the new device in its place.
#[test]
fn a_frame_pending_at_a_rebuild_is_abandoned_not_flipped() {
    let env = GpuTestEnv::new("a_frame_pending_at_a_rebuild_is_abandoned_not_flipped");
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost"]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);

    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a presentation feedback");
    let (width, height) = WINDOW;
    client
        .attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    s.until(&mut client, "the frame waits for its flip", |s, _| {
        s.app.heads[0].vblanks.is_pending()
    });
    // The loss and the rebuild before the vblank comes.
    s.app.inject_gpu_lost();
    s.app.after_iteration();
    assert_eq!(s.app.recovery.rebuilds(), 1);
    s.until(&mut client, "the feedback is told", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Discarded)
    );
    s.until(&mut client, "a frame of the new device flips", |s, _| {
        s.app.recovery.deadline().is_none()
    });
    drop(client);
    s.end();
    env.finish();
}

/// `failure_reason.unknown` of a capture frame.
const CAPTURE_UNKNOWN: u32 = 0;

/// Iterates until `frame` of `client` is ready or failed, and returns which.
fn finish_capture(
    s: &mut Session,
    client: &mut TestClient,
    frame: ClientCaptureFrame,
) -> CaptureFrameState {
    s.until(client, "the capture frame ends", |_, c| {
        c.capture_frame_state(frame) != Some(CaptureFrameState::Pending)
    });
    client
        .capture_frame_state(frame)
        .expect("a frame of the client")
}

/// Whether `(x, y)` of the first output (320x240 at scale 1) lies under the capture
/// indicator's badge while something captures (m6-plan 4.6): its circle of 24 logical px,
/// 12 in from the top and right edges, with a pixel of its edge's coverage around it. The
/// screen shows it there, and no capture does.
fn under_badge(x: usize, y: usize) -> bool {
    (283..309).contains(&x) && (11..37).contains(&y)
}

/// The badge's middle on the first output.
const BADGE_MIDDLE: (usize, usize) = (296, 24);

/// The blue, green and red of the XRGB8888 pixel `(x, y)` of `screen`.
fn bgr(screen: &Image8, (x, y): (usize, usize)) -> [u8; 3] {
    let at = y * screen.stride as usize + x * 4;
    [screen.bytes[at], screen.bytes[at + 1], screen.bytes[at + 2]]
}

/// Whether the pixel `at` of `screen` is the badge's red.
fn badge_red(screen: &Image8, at: (usize, usize)) -> bool {
    let [b, g, r] = bgr(screen, at);
    r > 200 && g < 50 && b < 50
}

/// Whether the ARGB8888 pixels of a capture (`pixels`, unpadded rows) show `screen` (an
/// XRGB8888 image of the same size) outside the capture indicator's badge
/// ([`under_badge`]): the same color channels, and opaque.
fn shows(pixels: &[u8], screen: &Image8) -> Result<(), String> {
    let (w, h) = (screen.width as usize, screen.height as usize);
    if pixels.len() < w * h * 4 {
        return Err(format!("{} bytes for {w}x{h}", pixels.len()));
    }
    for y in 0..h {
        for x in (0..w).filter(|&x| !under_badge(x, y)) {
            let at = (y * w + x) * 4;
            let on_screen = y * screen.stride as usize + x * 4;
            let captured = &pixels[at..at + 4];
            if captured[..3] != screen.bytes[on_screen..on_screen + 3] || captured[3] != 255 {
                return Err(format!(
                    "({x}, {y}): captured {captured:?}, the screen shows {:?}",
                    &screen.bytes[on_screen..on_screen + 4]
                ));
            }
        }
    }
    Ok(())
}

/// m3-plan C2 (ADR-010 decisions 2, 3, 9 and 12): a capture of an output is told the mode's
/// size, the shm formats and the renderer's dmabufs; its frame shows what the output shows
/// (read back into the client's shm buffer), told the whole buffer as damage; the next frame
/// waits for a change and is told what changed. m6-plan 4.6 and 3 の 41 (X5; the L3 through
/// the app): while the session lives the screen shows the capture indicator's badge and the
/// capture does not; once the session goes the badge goes too.
#[test]
fn an_output_capture_shows_what_the_output_shows() {
    let env = GpuTestEnv::new("an_output_capture_shows_what_the_output_shows");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);

    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    let constraints = client
        .capture_constraints(capture)
        .expect("constraints")
        .clone();
    assert_eq!(constraints.size, Some((320, 240)));
    assert!(constraints.dmabuf_device.is_some(), "the renderer's node");
    assert!(!constraints.dmabuf_formats.is_empty());

    let first = client.capture_frame(capture, 320, 240).expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, first),
        CaptureFrameState::Ready
    );
    let screen = s.screen(0, &second);
    let pixels = client.capture_frame_pixels(first).expect("the buffer");
    if let Err(e) = shows(&pixels, &screen) {
        panic!("the capture is not the screen: {e}");
    }
    assert!(
        badge_red(&screen, BADGE_MIDDLE),
        "the screen shows the badge"
    );
    let (x, y) = BADGE_MIDDLE;
    let at = (y * 320 + x) * 4;
    let captured = [pixels[at], pixels[at + 1], pixels[at + 2]];
    let [b, g, r] = captured;
    assert!(
        !(r > 200 && g < 50 && b < 50),
        "the capture shows no badge: {captured:?}"
    );
    let told = client.capture_frame_told(first).expect("told").clone();
    assert_eq!(told.damage, [(0, 0, 320, 240)]);
    assert_eq!(told.transform, Some(0));

    client.destroy_capture_frame(first);
    let next = client.capture_frame(capture, 320, 240).expect("a frame");
    for _ in 0..10 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(
        client.capture_frame_state(next),
        Some(CaptureFrameState::Pending),
        "nothing changed"
    );
    let (width, height) = WINDOW;
    client
        .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
        .expect("the buffer commit");
    assert_eq!(
        finish_capture(&mut s, &mut client, next),
        CaptureFrameState::Ready
    );
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let screen = s.screen(0, &second);
    let pixels = client.capture_frame_pixels(next).expect("the buffer");
    if let Err(e) = shows(&pixels, &screen) {
        panic!("the second capture is not the screen: {e}");
    }
    let damage = &client.capture_frame_told(next).expect("told").damage;
    assert!(
        !damage.is_empty() && !damage.contains(&(0, 0, 320, 240)),
        "{damage:?}"
    );
    client.destroy_capture(capture);
    s.until(&mut client, "the session goes", |s, _| {
        s.app.runtime.state().captures_running() == 0
    });
    for _ in 0..10 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert!(!badge_red(&s.screen(0, &second), BADGE_MIDDLE), "no badge");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// ADR-042: the outputs show the badge in amber from the start of a remote desktop session
/// to its end, though nothing captures.
#[test]
fn the_badge_is_amber_while_a_remote_desktop_session_may_act() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{RemoteId, RemoteRequest};

    let env = GpuTestEnv::new("the_badge_is_amber_while_a_remote_desktop_session_may_act");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    s.until_alone("the outputs settle", |s| s.settled());
    let before = bgr(&s.screen(0, &second), BADGE_MIDDLE);
    let after = |s: &mut Session, request| {
        s.app.runtime.state_mut().remote_desktop(request);
        for _ in 0..10 {
            s.iterate(None);
        }
        s.until_alone("the outputs settle", |s| s.settled());
        bgr(&s.screen(0, &second), BADGE_MIDDLE)
    };

    let id = RemoteId::from_raw(1);
    let (answer, _started) = Reply::channel();
    let [b, g, r] = after(&mut s, RemoteRequest::Start(id, Vec::new(), answer));
    assert!(
        r > 200 && (120..200).contains(&g) && b < 50,
        "amber: {r} {g} {b}"
    );
    assert_eq!(after(&mut s, RemoteRequest::Stop(id)), before);
    s.end();
    drop(second);
    env.finish();
}

/// The readbacks of captures drawn and not yet written into their buffers
/// (`capture.readback`).
fn readbacks(s: &Session) -> u64 {
    s.app
        .runtime
        .state()
        .census()
        .snapshot()
        .count(crate::vk_smithay::renderer::capture::CAPTURE_READBACK)
}

/// m3-plan 6.1 (L3) and ADR-010 decision 14: ten device losses while a client captures an
/// output (its frames take 40 ms of GPU time, `--debug-gpu-delay`). An even loss comes as
/// the frame is asked for, before any frame draws it: the frame is drawn on the new device.
/// An odd one comes once the frame was drawn and its readback waits to be written
/// (CP-M3-1b's E1-05): that frame fails (`unknown`, told once), the lost device's readback
/// is let go at once, and the frame asked for again is drawn on the new device. Each frame
/// drawn shows the window; the session lives on, one device is left, and the exit's census
/// and validation checks are clean.
#[test]
fn ten_device_losses_during_a_capture() {
    let env = GpuTestEnv::new("ten_device_losses_during_a_capture");
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost", "--debug-gpu-delay", "40"]);
    // Ten losses back to back: none is "too often".
    s.app.recovery = Recovery::new(RecoveryPolicy {
        limits: RecoveryLimits {
            window: Duration::from_millis(1),
            ..RecoveryLimits::DEBUG
        },
        real_loss: RealLoss::Exit,
    });
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    let mut failed = 0;
    for loss in 0..10u64 {
        let mut frame = client.capture_frame(capture, 320, 240).expect("a frame");
        client.flush().expect("the client flushes");
        let drawn_first = loss % 2 == 1;
        if drawn_first {
            s.until(
                &mut client,
                "the frame is drawn, its readback waits",
                |s, _| readbacks(s) == 1,
            );
            assert_eq!(
                client.capture_frame_state(frame),
                Some(CaptureFrameState::Pending),
                "loss {loss}: not delivered yet"
            );
        }
        s.app.inject_gpu_lost();
        s.until(&mut client, "the device is rebuilt", |s, _| {
            s.app.recovery.rebuilds() == loss + 1 || s.app.stop.is_stopping()
        });
        assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
        if drawn_first {
            assert_eq!(readbacks(&s), 0, "loss {loss}: the lost device's readback");
        }
        let ended = finish_capture(&mut s, &mut client, frame);
        if drawn_first {
            assert_eq!(
                ended,
                CaptureFrameState::Failed(CAPTURE_UNKNOWN),
                "loss {loss}: drawn on the lost device"
            );
            assert_eq!(client.capture_frame_outcomes(frame), 1, "told once");
            failed += 1;
            client.destroy_capture_frame(frame);
            frame = client.capture_frame(capture, 320, 240).expect("a frame");
            assert_eq!(
                finish_capture(&mut s, &mut client, frame),
                CaptureFrameState::Ready,
                "loss {loss}: asked for again"
            );
        } else {
            assert_eq!(
                ended,
                CaptureFrameState::Ready,
                "loss {loss}: asked for before a frame drew it"
            );
        }
        let pixels = client.capture_frame_pixels(frame).expect("the buffer");
        let white = pixels
            .chunks(4)
            .filter(|p| p[..3] == [255, 255, 255])
            .count();
        let (width, height) = WINDOW;
        assert_eq!(white, (width * height) as usize, "loss {loss}");
        client.destroy_capture_frame(frame);
        s.until(&mut client, "a frame of the new device flips", |s, _| {
            s.app.recovery.deadline().is_none()
        });
    }
    assert_eq!(
        failed, 5,
        "every odd loss failed the frame drawn on the lost device"
    );
    let census = s.app.runtime.state().census().snapshot();
    assert_eq!(census.count(koke_gpu::census_keys::DEVICES), 1);
    assert_eq!(census.count(crate::app::census_keys::CAPTURE_FRAMES), 0);
    assert_eq!(readbacks(&s), 0);
    drop(client);
    s.end();
    env.finish();
}

/// `bo` (XRGB8888, LINEAR, 320x240) as a dmabuf of `client`'s.
fn client_dmabuf(
    s: &mut Session,
    client: &mut TestClient,
    bo: &koke_gpu::testing::TestBuffer,
) -> crate::testkit::client::ClientBuffer {
    use smithay::backend::allocator::Fourcc as DrmFourcc;

    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane};

    let planes = bo.planes();
    let spec = DmabufSpec {
        width: 320,
        height: 240,
        fourcc: DrmFourcc::Xrgb8888 as u32,
        modifier: bo.modifier().0,
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    s.iterate(Some(client));
    buffer
}

/// A 320x240 XRGB8888 LINEAR buffer to render to.
fn capture_bo(env: &GpuTestEnv) -> koke_gpu::testing::TestBuffer {
    use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};

    crate::vk_smithay::testing::render_buffer(
        env,
        320,
        240,
        DrmFourcc::Xrgb8888,
        DrmModifier::from(
            koke_gpu::testing::render_modifier(env.device(), koke_gpu::Fourcc::XRGB8888).0,
        ),
    )
}

/// About a second of reads of `bo` on the independent device `second` (fifty heavy passes
/// of about 20 ms in one submission), which attaches its read fence to the buffer object.
fn long_read(
    second: &SecondDevice,
    bo: &koke_gpu::testing::TestBuffer,
) -> koke_gpu::testing::PendingRead {
    let planes = bo.planes();
    second.begin_long_read(&bo.desc(&planes), 50)
}

/// CP-M3-1b's E1-01 (ADR-010 decision 11 as amended, ADR-015): a capture frame into a
/// client's dmabuf that another device still reads waits for those reads in the loop, not
/// on the GPU: meanwhile the output shows the window's commits; the frame is drawn once the
/// reads are done, and shows what the output shows. A frame destroyed while it waits ends
/// its wait, and the output goes on.
#[test]
fn a_capture_into_a_busy_dmabuf_does_not_hold_the_outputs() {
    let env = GpuTestEnv::new("a_capture_into_a_busy_dmabuf_does_not_hold_the_outputs");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    let bo = capture_bo(&env);
    let buffer = client_dmabuf(&mut s, &mut client, &bo);

    let read = long_read(&second, &bo);
    let frame = client
        .capture_frame_into(capture, buffer, (320, 240))
        .expect("a frame");
    s.present_again(&mut client, toplevel);
    assert!(
        !read.fence().is_signaled(),
        "the output showed the commit only once the capture's buffer was no longer read"
    );
    assert_eq!(
        client.capture_frame_state(frame),
        Some(CaptureFrameState::Pending),
        "the frame waits for the read"
    );
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );
    assert!(read.fence().is_signaled(), "drawn after the read");
    read.wait();
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let captured = {
        let planes = bo.planes();
        second.read_back(&bo.desc(&planes))
    };
    let screen = s.screen(0, &second);
    let rows_match = (0..240usize).all(|y| {
        let row = y * 320 * 4;
        let on_screen = y * screen.stride as usize;
        (0..320usize).filter(|&x| !under_badge(x, y)).all(|x| {
            captured[row + x * 4..row + x * 4 + 3]
                == screen.bytes[on_screen + x * 4..on_screen + x * 4 + 3]
        })
    });
    assert!(rows_match, "the capture is not the screen");

    client.destroy_capture_frame(frame);
    let read = long_read(&second, &bo);
    let waiting = client
        .capture_frame_into(capture, buffer, (320, 240))
        .expect("a frame");
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    client.destroy_capture_frame(waiting);
    s.present_again(&mut client, toplevel);
    assert!(
        !read.fence().is_signaled(),
        "the output goes on while the buffer is read"
    );
    let census = s.app.runtime.state().census().snapshot();
    assert_eq!(census.count(crate::app::census_keys::CAPTURE_FRAMES), 0);
    read.wait();
    drop(client);
    s.end();
    drop(bo);
    drop(second);
    env.finish();
}

/// CP-M3-1b's E1-02: a client that captures into the dmabuf its window shows (the same
/// wl_buffer, or another made of the same fd) while it keeps committing it is refused that
/// capture alone (`buffer_constraints`): no frame of the outputs fails, and another
/// session's capture into a buffer of its own is drawn meanwhile.
#[test]
fn a_capture_into_the_buffer_a_window_shows_is_refused_alone() {
    let env = GpuTestEnv::new("a_capture_into_the_buffer_a_window_shows_is_refused_alone");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let bo = capture_bo(&env);
    let shown = client_dmabuf(&mut s, &mut client, &bo);
    let same_bo = client_dmabuf(&mut s, &mut client, &bo);
    client
        .ack_configure_and_attach_buffer(toplevel, shown)
        .expect("the buffer commit");
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the window shows", |_, c| {
        c.frames_done(toplevel) >= 1
    });
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    let other_bo = capture_bo(&env);
    let own = client_dmabuf(&mut s, &mut client, &other_bo);
    let other = client
        .capture_output("HEADLESS-1", false)
        .expect("another capture session");
    s.until(
        &mut client,
        "the sessions are told their buffers",
        |_, c| {
            [capture, other]
                .iter()
                .all(|&k| c.capture_constraints(k).is_some_and(|k| k.dones > 0))
        },
    );

    let mut worst = 0;
    for (dest, what) in [
        (shown, "the same wl_buffer"),
        (same_bo, "another of the fd"),
    ] {
        let frame = client
            .capture_frame_into(capture, dest, (320, 240))
            .expect("a frame");
        let drawn = client
            .capture_frame_into(other, own, (320, 240))
            .expect("a frame");
        // The window commits its buffer again, damaged, at each of its frame callbacks.
        let mut committed_at = None;
        for _ in 0..MAX_ITERATIONS {
            let pending = [frame, drawn]
                .iter()
                .any(|&f| client.capture_frame_state(f) == Some(CaptureFrameState::Pending));
            if !pending {
                break;
            }
            let frames = client.frames_done(toplevel);
            if committed_at != Some(frames) {
                committed_at = Some(frames);
                client.attach_buffer(toplevel, shown).expect("a commit");
                client.request_frame(toplevel).expect("a frame request");
            }
            s.iterate(Some(&mut client));
            let failures = s.app.heads.iter().map(|h| h.clock.consecutive_failures());
            worst = worst.max(failures.max().unwrap_or(0));
            assert!(
                !s.app.stop.is_stopping(),
                "{what}: {:?}",
                s.app.stop.reason()
            );
        }
        assert_eq!(
            client.capture_frame_state(frame),
            Some(CaptureFrameState::Failed(1)),
            "{what}: buffer_constraints"
        );
        assert_eq!(
            client.capture_frame_state(drawn),
            Some(CaptureFrameState::Ready),
            "{what}: the other session"
        );
        client.destroy_capture_frame(frame);
        client.destroy_capture_frame(drawn);
    }
    assert_eq!(worst, 0, "no frame of the outputs failed");
    assert!(!s.app.stop.is_stopping());
    drop(client);
    s.end();
    drop((bo, other_bo));
    env.finish();
}

/// m3-plan C2 (ADR-010 decisions 8 and 11): a capture into a client's dmabuf (XRGB8888,
/// LINEAR, of the renderer's formats) is encoded straight into it, and shows what the
/// output shows, as an independent device reads it.
#[test]
fn an_output_capture_into_a_dmabuf_shows_what_the_output_shows() {
    use smithay::backend::allocator::Fourcc as DrmFourcc;

    use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane};
    use crate::vk_smithay::testing::render_buffer;

    let env = GpuTestEnv::new("an_output_capture_into_a_dmabuf_shows_what_the_output_shows");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    assert!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .dmabuf_formats
            .contains(&(DrmFourcc::Xrgb8888 as u32))
    );

    let bo = render_buffer(
        &env,
        320,
        240,
        DrmFourcc::Xrgb8888,
        smithay::backend::allocator::Modifier::from(
            koke_gpu::testing::render_modifier(env.device(), koke_gpu::Fourcc::XRGB8888).0,
        ),
    );
    let planes = bo.planes();
    let spec = DmabufSpec {
        width: 320,
        height: 240,
        fourcc: DrmFourcc::Xrgb8888 as u32,
        modifier: bo.modifier().0,
        planes: planes
            .iter()
            .map(|p| DmabufSpecPlane {
                fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                offset: p.offset,
                stride: p.stride,
            })
            .collect(),
    };
    let buffer = client
        .create_dmabuf_with(spec, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    s.iterate(Some(&mut client));
    let frame = client
        .capture_frame_into(capture, buffer, (320, 240))
        .expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );
    let captured = second.read_back(&bo.desc(&planes));
    drop(planes);
    let screen = s.screen(0, &second);
    let rows_match = (0..240usize).all(|y| {
        let row = y * 320 * 4;
        let on_screen = y * screen.stride as usize;
        (0..320usize).filter(|&x| !under_badge(x, y)).all(|x| {
            captured[row + x * 4..row + x * 4 + 3]
                == screen.bytes[on_screen + x * 4..on_screen + x * 4 + 3]
        })
    });
    assert!(rows_match, "the dmabuf capture is not the screen");
    drop(client);
    drop(bo);
    s.end();
    drop(second);
    env.finish();
}

/// The client's toplevel list's first toplevel, captured once the list told of it: the
/// capture session, its constraints told.
fn capture_first_toplevel(
    s: &mut Session,
    client: &mut TestClient,
) -> crate::testkit::client::ClientCapture {
    client.bind_toplevel_list().expect("the toplevel list");
    s.until(client, "the list tells of the window", |_, c| {
        !c.foreign_toplevels().is_empty()
    });
    let capture = client
        .capture_foreign_toplevel(0)
        .expect("a capture session");
    s.until(client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    capture
}

/// How many pixels of a capture's ARGB8888 `pixels` are opaque white, and how many are
/// transparent (alpha 0).
fn white_and_clear(pixels: &[u8]) -> (usize, usize) {
    let white = pixels.chunks(4).filter(|p| *p == [255; 4]).count();
    let clear = pixels.chunks(4).filter(|p| p[3] == 0).count();
    (white, clear)
}

/// The only window of the session.
fn only_window(s: &Session) -> crate::wm::WindowId {
    let windows = s.app.runtime.state().windows();
    let mut ids = windows.iter().map(|(id, _)| id);
    let id = ids.next().expect("a window");
    assert!(ids.next().is_none(), "one window");
    id
}

/// m3-plan C3 (ADR-010 decisions 5 and 10): a toplevel's capture is drawn on an offscreen
/// of its own: its frame shows the window (opaque white), told the whole buffer as damage
/// and the normal transform. Hidden on another workspace, the window no longer shows on the
/// output, and its capture still shows it as it changes (the corner it rewrote, transparent
/// now), told only what changed.
#[test]
fn a_toplevel_capture_shows_the_window_even_hidden() {
    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;

    let env = GpuTestEnv::new("a_toplevel_capture_shows_the_window_even_hidden");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (width, height) = WINDOW;
    assert_eq!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .size,
        Some((64, 48))
    );

    let first = client
        .capture_frame(capture, width, height)
        .expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, first),
        CaptureFrameState::Ready
    );
    let pixels = client.capture_frame_pixels(first).expect("the buffer");
    let all = (width * height) as usize;
    assert_eq!(white_and_clear(&pixels[..all * 4]), (all, 0));
    let told = client.capture_frame_told(first).expect("told").clone();
    assert_eq!(told.damage, [(0, 0, width, height)]);
    assert_eq!(told.transform, Some(0));
    client.destroy_capture_frame(first);

    let window = only_window(&s);
    s.app
        .runtime
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(window, true)));
    // The outputs draw what the hiding changed before they settle again.
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert_eq!(white_pixels(&s.screen(0, &second)), 0, "hidden");

    client
        .rewrite(toplevel, [0, 0, 8, 8])
        .expect("the corner's commit");
    let next = client
        .capture_frame(capture, width, height)
        .expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, next),
        CaptureFrameState::Ready
    );
    let pixels = client.capture_frame_pixels(next).expect("the buffer");
    assert_eq!(white_and_clear(&pixels[..all * 4]), (all - 64, 64));
    assert_eq!(
        client.capture_frame_told(next).expect("told").damage,
        [(0, 0, 8, 8)],
        "only what changed"
    );
    let census = s.app.runtime.state().census().snapshot();
    assert_eq!(census.count(crate::app::census_keys::CAPTURE_OFFSCREENS), 1);
    assert_eq!(
        census.count(koke_gpu::census_keys::IMAGE_LAYER),
        1,
        "the capture is encoded from the window's raw layer (m4-plan G6)"
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// ADR-010 decision 5 (m3-plan C3's L3): a toplevel's capture keeps the scale its session
/// started at: on the second output (scale 2) the window's frames keep the first output's
/// size and still show the window whole.
#[test]
fn a_toplevel_capture_keeps_its_size_on_another_output() {
    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;

    let env = GpuTestEnv::new("a_toplevel_capture_keeps_its_size_on_another_output");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (width, height) = WINDOW;
    let window = only_window(&s);
    let rect = koke_geom::Rect::new(
        Point::new(330.0, 10.0),
        koke_geom::Size::new(f64::from(width), f64::from(height)).expect("a size"),
    )
    .expect("a rect");
    s.app
        .runtime
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(window, rect)));
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert_eq!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .size,
        Some((64, 48)),
        "the first output's scale"
    );
    let frame = client
        .capture_frame(capture, width, height)
        .expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );
    let pixels = client.capture_frame_pixels(frame).expect("the buffer");
    let all = (width * height) as usize;
    assert_eq!(white_and_clear(&pixels[..all * 4]), (all, 0));
    drop(client);
    s.end();
    env.finish();
}

/// ADR-010 decision 14 for a toplevel's capture: a device loss drops the offscreens (of the
/// lost device); a frame drawn on it fails (`unknown`), and the next is drawn whole on a new
/// offscreen of the new device, showing the window. One device is left, and the exit's
/// census and validation checks are clean.
#[test]
fn a_device_loss_during_a_toplevel_capture() {
    let env = GpuTestEnv::new("a_device_loss_during_a_toplevel_capture");
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost"]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (width, height) = WINDOW;
    let frame = client
        .capture_frame(capture, width, height)
        .expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );
    client.destroy_capture_frame(frame);
    let mut frame = client
        .capture_frame(capture, width, height)
        .expect("a frame");
    client.flush().expect("the client flushes");
    s.app.inject_gpu_lost();
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() == 1 || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    // Nothing changed in the window: the frame waits, unless the loss failed it.
    for _ in 0..10 {
        s.iterate(Some(&mut client));
    }
    if client.capture_frame_state(frame) == Some(CaptureFrameState::Failed(CAPTURE_UNKNOWN)) {
        client.destroy_capture_frame(frame);
        frame = client
            .capture_frame(capture, width, height)
            .expect("a frame");
    }
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready,
        "the loss is a change: the new offscreen is drawn whole"
    );
    let pixels = client.capture_frame_pixels(frame).expect("the buffer");
    let all = (width * height) as usize;
    assert_eq!(white_and_clear(&pixels[..all * 4]), (all, 0));
    let census = s.app.runtime.state().census().snapshot();
    assert_eq!(census.count(koke_gpu::census_keys::DEVICES), 1);
    drop(client);
    s.end();
    env.finish();
}

/// ADR-010 decisions 7 and 10 (m3-plan C2's rest): a cursor session's frame shows the
/// cursor's own image alone (the theme's image the outputs draw, at the source's scale),
/// within one code; nothing of the window under it.
#[test]
fn a_cursor_capture_shows_the_cursors_image() {
    let env = GpuTestEnv::new("a_cursor_capture_shows_the_cursors_image");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = client
        .capture_cursor("HEADLESS-1")
        .expect("a cursor session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    let image = s
        .app
        .runtime
        .state_mut()
        .cursor_capture(Scale120::ONE)
        .expect("the cursor shows");
    let (w, h) = (image.size.w(), image.size.h());
    assert_eq!(
        client
            .capture_constraints(capture)
            .expect("constraints")
            .size,
        Some((w.unsigned_abs(), h.unsigned_abs()))
    );
    let crate::elements::scene::CaptureContent::Cursor(crate::elements::scene::SceneCursor::Image(
        expected,
    )) = image.content
    else {
        panic!("the theme's image");
    };
    let frame = client.capture_frame(capture, w, h).expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );
    let pixels = client.capture_frame_pixels(frame).expect("the buffer");
    let off: Vec<String> = pixels
        .chunks(4)
        .zip(expected.pixels.chunks(4))
        .enumerate()
        .filter(|(_, (got, want))| {
            let opaque = want[3] == 255;
            let colors_off = got[..3]
                .iter()
                .zip(&want[..3])
                .any(|(g, w)| g.abs_diff(*w) > 1);
            got[3].abs_diff(want[3]) > 1 || (opaque && colors_off)
        })
        .take(5)
        .map(|(i, (got, want))| format!("pixel {i}: {got:?}, the image {want:?}"))
        .collect();
    assert!(off.is_empty(), "{off:?}");
    drop(client);
    s.end();
    env.finish();
}

/// CP-M3-2 F2-5 (m3-plan P5, ADR-024 decision 13): a cast whose consumer draws the cursor
/// (cursor mode "metadata") tells the cursor beside its frames: where its hotspot is on the
/// output, the hotspot, and its image, drawn on the GPU as a cursor session's (the theme's
/// image the outputs draw) and read back as PipeWire's RGBA, within one code.
#[test]
fn a_metadata_cast_tells_the_cursors_image_as_rgba() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{CastId, CastRequest, CursorMode};
    use koke_pipewire::{CursorMeta, Memory, VideoFormat, XRGB8888};

    use crate::app::portal::recorded;
    use crate::input::InputEvent;
    use crate::testkit::fake_cast_stream::FakeCastStreams;

    let env = GpuTestEnv::new("a_metadata_cast_tells_the_cursors_image_as_rgba");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let output = s.app.heads[0].id;
    let state = s.app.runtime.state_mut();
    crate::app::input::handle(
        state,
        InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(100.0, 50.0),
            time_us: 1,
        },
    );
    let streams = FakeCastStreams::default();
    state.serve_casts(Box::new(streams.clone()));
    let (answer, _reply) = Reply::channel();
    let source = recorded(&state.outputs, "HEADLESS-1");
    state.start_cast(
        CastRequest {
            id: CastId::from_raw(1),
            source,
            cursor: CursorMode::Metadata,
        },
        answer,
    );
    let stream = streams.opened()[0].clone();
    stream.ready(1);
    stream.negotiate(
        VideoFormat {
            fourcc: XRGB8888,
            width: 320,
            height: 240,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        },
        4,
    );
    let mut told = None;
    for _ in 0..MAX_ITERATIONS {
        s.app.runtime.state_mut().dispatch_casts();
        stream.consume();
        told = stream
            .take_queued()
            .into_iter()
            .find_map(|f| match f.meta.cursor {
                Some(CursorMeta::On {
                    position,
                    hotspot,
                    bitmap: Some(bitmap),
                }) => Some((position, hotspot, bitmap)),
                _ => None,
            });
        if told.is_some() {
            break;
        }
        s.iterate(Some(&mut client));
    }
    let (position, hotspot, bitmap) = told.expect("a frame carries the cursor's image");
    let image = s
        .app
        .runtime
        .state_mut()
        .cursor_capture(Scale120::ONE)
        .expect("the cursor shows");
    assert_eq!(position, (100, 50));
    assert_eq!(hotspot, (image.hotspot.x(), image.hotspot.y()));
    assert_eq!(
        (bitmap.width, bitmap.height),
        (image.size.w().unsigned_abs(), image.size.h().unsigned_abs())
    );
    let crate::elements::scene::CaptureContent::Cursor(crate::elements::scene::SceneCursor::Image(
        expected,
    )) = image.content
    else {
        panic!("the theme's image");
    };
    // The theme's pixels are B, G, R, A bytes; the bitmap's R, G, B, A.
    let off: Vec<String> = bitmap
        .pixels
        .chunks(4)
        .zip(expected.pixels.chunks(4))
        .enumerate()
        .filter(|(_, (got, want))| {
            let rgba = [want[2], want[1], want[0], want[3]];
            got.iter().zip(rgba).any(|(g, w)| g.abs_diff(w) > 1)
        })
        .take(5)
        .map(|(i, (got, want))| format!("pixel {i}: {got:?}, the image's BGRA {want:?}"))
        .collect();
    assert!(off.is_empty(), "{off:?}");
    assert!(
        bitmap.pixels.chunks(4).any(|p| p[3] == 255) && bitmap.pixels.chunks(4).any(|p| p[3] == 0),
        "the image keeps its alpha"
    );
    s.app.runtime.state_mut().stop_cast(CastId::from_raw(1));
    drop(client);
    s.end();
    env.finish();
}

/// Judgment-log 140 (S3b): under `[capture] policy_cursor = "embed"`, a metadata cast of an
/// output where a cursor of the policy's shows draws it into its frames' pixels (the cursor
/// tile, as a cast that embeds the cursor does) and tells the transparent image beside them;
/// after a move the next frame shows it at the new place and not at the old; once the
/// policy forgets it, the frame shows no stale picture (the cast's own image is drawn whole)
/// and tells the plain cursor's image again.
#[test]
fn an_embedding_metadata_cast_shows_the_policys_cursor_in_its_pixels() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{CastId, CastRequest, CursorMode};
    use koke_pipewire::{CursorMeta, Memory, VideoFormat, XRGB8888};
    use koke_policy::contract::{DeclareImage, Point as PolicyPoint};

    use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
    use crate::app::cursor::look::Look;
    use crate::app::policy::images::ImageKey;
    use crate::app::portal::recorded;
    use crate::config::PolicyCursorCapture;
    use crate::input::InputEvent;
    use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream, QueuedFrame};

    /// The policy's picture: opaque green, nothing else on the screen is.
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const WIDTH: usize = 320;

    let env = GpuTestEnv::new("an_embedding_metadata_cast_shows_the_policys_cursor_in_its_pixels");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let output = s.app.heads[0].id;
    let point = |s: &mut Session, (x, y): (f64, f64), time_us: u64| {
        crate::app::input::handle(
            s.app.runtime.state_mut(),
            InputEvent::PointerMotionAbsolute {
                output,
                at: Point::new(x, y),
                time_us,
            },
        );
    };
    point(&mut s, (100.0, 50.0), 1);
    let state = s.app.runtime.state_mut();
    let mut config = state.config().clone();
    config.capture.policy_cursor = PolicyCursorCapture::Embed;
    state.use_config(config);
    let rgba = GREEN.repeat(16 * 16);
    let image = DeclareImage {
        key: ImageKey::of(16, 16, 120, &rgba).as_bytes().to_vec(),
        width: 16,
        height: 16,
        scale120: 120,
        rgba,
    };
    let key = ImageKey::from_wire(&image.key).expect("a key");
    state.restore_policy_images([image]);
    state
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot: PolicyPoint { x: 8.0, y: 8.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Replace,
            brightness: 1.0,
            live: None,
        })
        .expect("declared");
    let streams = FakeCastStreams::default();
    state.serve_casts(Box::new(streams.clone()));
    let (answer, _reply) = Reply::channel();
    let source = recorded(&state.outputs, "HEADLESS-1");
    state.start_cast(
        CastRequest {
            id: CastId::from_raw(1),
            source,
            cursor: CursorMode::Metadata,
        },
        answer,
    );
    let stream = streams.opened()[0].clone();
    stream.ready(1);
    stream.negotiate(
        VideoFormat {
            fourcc: XRGB8888,
            width: 320,
            height: 240,
            max_fps: (60, 1),
            memory: Memory::Memfd,
        },
        4,
    );

    // The first frame `wanted` takes, and its buffer's pixels (B, G, R, X bytes).
    let next = |s: &mut Session,
                client: &mut TestClient,
                stream: &FakeStream,
                what: &str,
                wanted: &dyn Fn(&QueuedFrame) -> bool| {
        for _ in 0..MAX_ITERATIONS {
            s.app.runtime.state_mut().dispatch_casts();
            let found = stream.take_queued().into_iter().rev().find(|f| wanted(f));
            if let Some(frame) = found {
                let pixels = stream.pixels(frame.buffer).expect("the buffer's pixels");
                stream.consume();
                return (frame, pixels);
            }
            stream.consume();
            s.iterate(Some(client));
        }
        panic!("{what}: no such frame within {MAX_ITERATIONS} iterations");
    };
    let cursor = |frame: &QueuedFrame| match &frame.meta.cursor {
        Some(CursorMeta::On {
            position,
            hotspot,
            bitmap: Some(bitmap),
        }) => Some((*position, *hotspot, bitmap.width, bitmap.height)),
        _ => None,
    };
    let green_at = |pixels: &[u8], (x, y): (usize, usize)| {
        let at = (y * WIDTH + x) * 4;
        let bgr = [GREEN[2], GREEN[1], GREEN[0]];
        pixels[at..at + 3]
            .iter()
            .zip(bgr)
            .all(|(got, want)| got.abs_diff(want) <= 1)
    };
    // The picture's pixels around the hotspot at `at` (its edges left out).
    let picture = |at: (usize, usize)| {
        (at.1 - 6..at.1 + 6).flat_map(move |y| (at.0 - 6..at.0 + 6).map(move |x| (x, y)))
    };

    let (frame, pixels) = next(&mut s, &mut client, &stream, "an embedded frame", &|f| {
        cursor(f).is_some_and(|c| c.0 == (100, 50) && (c.2, c.3) == (1, 1))
    });
    assert_eq!(cursor(&frame), Some(((100, 50), (0, 0), 1, 1)));
    let Some(CursorMeta::On {
        bitmap: Some(transparent),
        ..
    }) = &frame.meta.cursor
    else {
        panic!("the transparent image");
    };
    assert_eq!(transparent.pixels[..], [0; 4], "it draws nothing");
    let off: Vec<_> = picture((100, 50))
        .filter(|p| !green_at(&pixels, *p))
        .collect();
    assert!(
        off.is_empty(),
        "the picture in the frame: {:?}",
        &off[..off.len().min(5)]
    );

    point(&mut s, (200.0, 100.0), 2);
    let (_, pixels) = next(
        &mut s,
        &mut client,
        &stream,
        "a frame after the move",
        &|f| cursor(f).is_some_and(|c| c.0 == (200, 100)),
    );
    assert!(
        picture((200, 100)).all(|p| green_at(&pixels, p)),
        "at the new place"
    );
    assert!(
        picture((100, 50)).all(|p| !green_at(&pixels, p)),
        "not at the old"
    );

    s.app.runtime.state_mut().forget_policy_cursor(CursorId(1));
    let (frame, pixels) = next(&mut s, &mut client, &stream, "a frame without it", &|f| {
        cursor(f).is_some_and(|c| c.2 > 1)
    });
    let plain = s
        .app
        .runtime
        .state_mut()
        .cursor_capture(Scale120::ONE)
        .expect("the cursor shows");
    assert_eq!(
        cursor(&frame),
        Some((
            (200, 100),
            (plain.hotspot.x(), plain.hotspot.y()),
            plain.size.w().unsigned_abs(),
            plain.size.h().unsigned_abs()
        )),
        "the plain image again"
    );
    let stale: Vec<_> = (0..240)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .filter(|p| green_at(&pixels, *p))
        .take(5)
        .collect();
    assert!(stale.is_empty(), "no stale picture: {stale:?}");
    s.app.runtime.state_mut().stop_cast(CastId::from_raw(1));
    drop(client);
    s.end();
    env.finish();
}

/// Judgment-log 140 (S4): under `[capture] policy_cursor = "image"`, a metadata cast of an
/// output where a cursor of the policy's shows tells its picture as the cursor's image: drawn
/// on the GPU on the cast's offscreen as the cursor tile stretches it (a 16 px picture over
/// 32 pixels on the scale-2 output), read back as PipeWire's RGBA within one code (its colors
/// not swapped, its clear half clear), its hotspot scaled with it.
#[test]
fn an_image_metadata_cast_tells_the_policys_picture_as_rgba() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{CastId, CastRequest, CursorMode};
    use koke_pipewire::{CursorMeta, Memory, VideoFormat, XRGB8888};
    use koke_policy::contract::{DeclareImage, Point as PolicyPoint};

    use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
    use crate::app::cursor::look::Look;
    use crate::app::policy::images::ImageKey;
    use crate::app::portal::recorded;
    use crate::config::PolicyCursorCapture;
    use crate::input::InputEvent;
    use crate::testkit::fake_cast_stream::FakeCastStreams;

    /// The picture's top half (premultiplied RGBA); its bottom half is clear.
    const ORANGE: [u8; 4] = [255, 128, 0, 255];

    let env = GpuTestEnv::new("an_image_metadata_cast_tells_the_policys_picture_as_rgba");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    // The second output is 160 x 120 at scale 2.
    let output = s.app.heads[1].id;
    let state = s.app.runtime.state_mut();
    crate::app::input::handle(
        state,
        InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(20.0, 10.0),
            time_us: 1,
        },
    );
    let mut config = state.config().clone();
    config.capture.policy_cursor = PolicyCursorCapture::Image;
    state.use_config(config);
    let rgba: Vec<u8> = ORANGE
        .repeat(16 * 8)
        .into_iter()
        .chain([0; 16 * 8 * 4])
        .collect();
    let image = DeclareImage {
        key: ImageKey::of(16, 16, 120, &rgba).as_bytes().to_vec(),
        width: 16,
        height: 16,
        scale120: 120,
        rgba,
    };
    let key = ImageKey::from_wire(&image.key).expect("a key");
    state.restore_policy_images([image]);
    state
        .declare_policy_cursor(CursorDeclaration {
            id: CursorId(1),
            look: Look::Image(key),
            hotspot: PolicyPoint { x: 8.0, y: 4.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Replace,
            brightness: 1.0,
            live: None,
        })
        .expect("declared");
    let streams = FakeCastStreams::default();
    state.serve_casts(Box::new(streams.clone()));
    let (answer, _reply) = Reply::channel();
    let source = recorded(&state.outputs, "HEADLESS-2");
    state.start_cast(
        CastRequest {
            id: CastId::from_raw(1),
            source,
            cursor: CursorMode::Metadata,
        },
        answer,
    );
    let stream = streams.opened()[0].clone();
    stream.ready(1);
    stream.negotiate(
        VideoFormat {
            fourcc: XRGB8888,
            width: 160,
            height: 120,
            max_fps: (30, 1),
            memory: Memory::Memfd,
        },
        4,
    );
    let mut told = None;
    for _ in 0..MAX_ITERATIONS {
        s.app.runtime.state_mut().dispatch_casts();
        stream.consume();
        told = stream
            .take_queued()
            .into_iter()
            .find_map(|f| match f.meta.cursor {
                Some(CursorMeta::On {
                    position,
                    hotspot,
                    bitmap: Some(bitmap),
                }) => Some((position, hotspot, bitmap)),
                _ => None,
            });
        if told.is_some() {
            break;
        }
        s.iterate(Some(&mut client));
    }
    let (position, hotspot, bitmap) = told.expect("a frame carries the cursor's image");
    assert_eq!(position, (40, 20), "the pointer in the output's pixels");
    assert_eq!(hotspot, (16, 8), "the hotspot (8, 4) at scale 2");
    assert_eq!(
        (bitmap.width, bitmap.height),
        (32, 32),
        "the picture stretched"
    );
    let off = |rows: std::ops::Range<usize>, want: [u8; 4]| -> Vec<String> {
        rows.flat_map(|y| (2..30).map(move |x| (x, y)))
            .filter_map(|(x, y)| {
                let at = (y * 32 + x) * 4;
                let got = &bitmap.pixels[at..at + 4];
                got.iter()
                    .zip(want)
                    .any(|(g, w)| g.abs_diff(w) > 1)
                    .then(|| format!("({x}, {y}): {got:?}"))
            })
            .take(5)
            .collect()
    };
    let top = off(2..14, ORANGE);
    assert!(top.is_empty(), "the top half orange, RGBA: {top:?}");
    let bottom = off(18..30, [0; 4]);
    assert!(bottom.is_empty(), "the bottom half clear: {bottom:?}");
    s.app.runtime.state_mut().stop_cast(CastId::from_raw(1));
    drop(client);
    s.end();
    env.finish();
}

/// m3-plan C4: a capture of an output that shows nothing new is encoded without a frame of
/// the output; `debug frames` lists that submission too, with its captures' GPU time.
#[test]
fn a_capture_without_a_frame_shows_its_gpu_time_in_debug_frames() {
    use koke_render::FrameTimes;

    let env = GpuTestEnv::new("a_capture_without_a_frame_shows_its_gpu_time_in_debug_frames");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    // A first capture rides a frame of the output; once the output settled, the second
    // session's first frame (forced) finds nothing new to draw: no frame, the scene encoded
    // as it is.
    let warm_up = client.capture_frame(capture, 320, 240).expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, warm_up),
        CaptureFrameState::Ready
    );
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let before = s.app.recent_frames()[0].1.len();
    let second = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(second).is_some_and(|k| k.dones > 0)
    });
    let frame = client.capture_frame(second, 320, 240).expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );
    let mut listed = Vec::new();
    for _ in 0..MAX_ITERATIONS {
        let recent = s.app.recent_frames();
        let new = recent[0].1.get(before..).unwrap_or_default();
        if !new.is_empty()
            && new
                .iter()
                .all(|f| f.gpu.is_some_and(|gpu| gpu.times != FrameTimes::Pending))
        {
            listed = new.to_vec();
            break;
        }
        s.iterate(Some(&mut client));
    }
    assert!(!listed.is_empty(), "the capture's submission is listed");
    let capture_only = listed.iter().any(|f| match f.gpu.map(|gpu| gpu.times) {
        Some(FrameTimes::Measured(t)) => t.capture > Duration::ZERO && t.scene == Duration::ZERO,
        Some(FrameTimes::Unknown | FrameTimes::Pending) => true,
        None => false,
    });
    assert!(capture_only, "{listed:?}");
    drop(client);
    s.end();
    env.finish();
}

/// m3-plan P6a (L3): a screenshot of the desktop is drawn by each output into the
/// compositor's memory and read back: the PNG shows each output's screen where the output
/// is, at the larger scale (2; the first output's pixels scaled up linearly: m6-plan 3 の
/// 56), transparent where no output is.
#[test]
fn a_screenshot_shows_what_each_output_shows() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{ShotKind, ShotName, ShotRequest};

    let env = GpuTestEnv::new("a_screenshot_shows_what_each_output_shows");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let shots = tempfile::tempdir().expect("a directory");
    let state = s.app.runtime.state_mut();
    state.set_screenshot_dir(shots.path().to_owned());
    let (answer, reply) = Reply::channel();
    state.take_screenshot(
        ShotRequest {
            kind: ShotKind::Screen,
            include_cursor: false,
            name: ShotName::parse("shot").expect("a name"),
        },
        answer,
    );
    // The D-Bus thread's wait, while the loop draws and reads back.
    let waiting = std::thread::spawn(move || reply.wait_blocking(Duration::from_secs(60)));
    s.until(&mut client, "the screenshot is written", |_, _| {
        waiting.is_finished()
    });
    let written = waiting
        .join()
        .expect("the wait")
        .expect("an answer")
        .expect("written");
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let screens = [s.screen(0, &second), s.screen(1, &second)];

    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(&written).expect("the file"),
    ));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut rgba).expect("a frame");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(
        (info.width, info.height),
        (800, 480),
        "400x240 logical at 2"
    );
    let shown = |screen: &Image8, x: u32, y: u32| {
        let at = (y * screen.stride + x * 4) as usize;
        [screen.bytes[at + 2], screen.bytes[at + 1], screen.bytes[at]].map(f64::from)
    };
    // The first output's screen (320x240 at 1) under the picture's (x, y) at 2, scaled up
    // linearly: the centre of (x, y) is at its (x + 0.5) / 2 - 0.5, between two of its pixels.
    let scaled_up = |x: u32, y: u32| {
        let around = |v: u32, extent: u32| {
            let centre = (f64::from(v) + 0.5) / 2.0 - 0.5;
            let low = centre.floor().clamp(0.0, f64::from(extent - 1));
            let t = (centre - low).clamp(0.0, 1.0);
            (low as u32, (low as u32 + 1).min(extent - 1), t)
        };
        let ((x0, x1, tx), (y0, y1, ty)) = (around(x, 320), around(y, 240));
        let [a, b, c, d] =
            [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| shown(&screens[0], x, y));
        std::array::from_fn(|i| {
            let top = a[i] * (1.0 - tx) + b[i] * tx;
            let bottom = c[i] * (1.0 - tx) + d[i] * tx;
            (top * (1.0 - ty) + bottom * ty).round() as u8
        })
    };
    for y in 0..480 {
        for x in 0..800 {
            let at = ((y * 800 + x) * 4) as usize;
            let got: [u8; 4] = rgba[at..at + 4].try_into().expect("a pixel");
            let want = match (x, y) {
                (0..640, _) => {
                    let [r, g, b] = scaled_up(x, y);
                    [r, g, b, 255]
                }
                (_, 0..120) => {
                    let [r, g, b] = shown(&screens[1], x - 640, y).map(|v| v as u8);
                    [r, g, b, 255]
                }
                _ => [0, 0, 0, 0],
            };
            assert_eq!(got, want, "({x}, {y})");
        }
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// m6-plan 4.6 (CP-M6-4's J-4586 and J-4665; L3): while a pick is open, its cover (the dim)
/// shows on the screen alone: an image-copy capture of the output and an ordinary
/// `Shell.Screenshot` taken meanwhile show the desktop as it is, the window white; once the
/// pick ends, the screen shows it white again.
#[test]
fn a_picks_cover_is_on_the_screen_and_in_no_capture() {
    use koke_dbus::Reply;
    use koke_dbus::mutter::{PickId, PickKind, PickRequest, ShotKind, ShotName, ShotRequest};

    let env = GpuTestEnv::new("a_picks_cover_is_on_the_screen_and_in_no_capture");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let shots = tempfile::tempdir().expect("a directory");
    s.app
        .runtime
        .state_mut()
        .set_screenshot_dir(shots.path().to_owned());
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture session");
    s.until(&mut client, "the session is told its buffers", |_, c| {
        c.capture_constraints(capture).is_some_and(|k| k.dones > 0)
    });
    // The window's middle on the first output (320x240 at 1), away from the badge.
    let (x, y) = ((WINDOW.0 / 2) as usize, (WINDOW.1 / 2) as usize);
    let white = |screen: &Image8| {
        let at = y * screen.stride as usize + x * 4;
        screen.bytes[at..at + 3] == [255; 3]
    };
    assert!(white(&s.screen(0, &second)), "the window is white");

    let (answer, pick) = Reply::channel();
    s.app.runtime.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(1),
            kind: PickKind::Screenshot,
        },
        answer,
    );
    s.until(&mut client, "the pick is open", |s, _| {
        s.app.runtime.state().screenshot_owns_input()
    });
    // The pointer off the window, which the cover would frame undimmed under it.
    let output = s.app.heads[0].id;
    crate::app::input::handle(
        s.app.runtime.state_mut(),
        crate::input::InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(200.0, 200.0),
            time_us: 1_000,
        },
    );
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let screen = s.screen(0, &second);
    let at = y * screen.stride as usize + x * 4;
    let dimmed = &screen.bytes[at..at + 3];
    assert!(
        dimmed.iter().all(|&c| (60..250).contains(&c)),
        "the screen shows the window dimmed: {dimmed:?}"
    );

    let frame = client.capture_frame(capture, 320, 240).expect("a frame");
    assert_eq!(
        finish_capture(&mut s, &mut client, frame),
        CaptureFrameState::Ready
    );
    let pixels = client.capture_frame_pixels(frame).expect("the buffer");
    let at = (y * 320 + x) * 4;
    assert_eq!(
        pixels[at..at + 4],
        [255; 4],
        "the capture shows the window as it is"
    );

    let (answer, reply) = Reply::channel();
    s.app.runtime.state_mut().take_screenshot(
        ShotRequest {
            kind: ShotKind::Screen,
            include_cursor: false,
            name: ShotName::parse("during").expect("a name"),
        },
        answer,
    );
    let waiting = std::thread::spawn(move || reply.wait_blocking(Duration::from_secs(60)));
    s.until(&mut client, "the screenshot is written", |_, _| {
        waiting.is_finished()
    });
    let written = waiting
        .join()
        .expect("the wait")
        .expect("an answer")
        .expect("written");
    let decoder = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(&written).expect("the file"),
    ));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut rgba).expect("a frame");
    // The picture is at scale 2 (the second output's): the window's middle is at (2x, 2y).
    let at = ((2 * y * info.width as usize) + 2 * x) * 4;
    assert_eq!(
        rgba[at..at + 4],
        [255; 4],
        "the screenshot shows the window as it is"
    );
    assert!(
        s.app.runtime.state().screenshot_owns_input(),
        "the pick goes on"
    );

    s.app
        .runtime
        .state_mut()
        .pick_abandoned(PickId::from_raw(1));
    drop(pick);
    for _ in 0..10 {
        s.iterate(Some(&mut client));
    }
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    assert!(white(&s.screen(0, &second)), "the cover went");
    client.destroy_capture(capture);
    s.until(&mut client, "the session goes", |s, _| {
        s.app.runtime.state().captures_running() == 0
    });
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// Queues the layer `image` of `surface`'s tree on `vk` through the layer view, with the
/// client buffers its elements read.
fn queue_window_layer(
    vk: &mut crate::vk_smithay::VkRenderer,
    image: &crate::vk_smithay::renderer::generation::OffscreenImage,
    surface: &smithay::reexports::wayland_server::protocol::wl_surface::WlSurface,
) {
    use smithay::backend::renderer::element::surface::{
        WaylandSurfaceRenderElement, render_elements_from_surface_tree,
    };
    use smithay::backend::renderer::element::{Element, Kind, RenderElement};
    use smithay::backend::renderer::{Frame, Renderer};
    use smithay::utils::{Rectangle, Scale, Transform};

    use crate::vk_smithay::renderer::layers::LayerTarget;

    let mut lr = vk.layer_view();
    let elements = render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<_>>(
        &mut lr,
        surface,
        (0, 0),
        Scale::from(1.0),
        1.0,
        Kind::Unspecified,
    );
    let buffers = elements.iter().map(|e| e.buffer().clone()).collect();
    let mut target = LayerTarget::new(image.clone(), buffers);
    let mut frame = lr
        .render(&mut target, WINDOW.into(), Transform::Normal)
        .expect("a layer frame");
    for e in elements.iter().rev() {
        let g = e.geometry(Scale::from(1.0));
        e.draw(
            &mut frame,
            e.src(),
            g,
            &[Rectangle::from_size(g.size)],
            &[],
            None,
        )
        .expect("draws");
    }
    let _ = frame.finish().expect("queued");
}

/// ADR-005's M4 addendum, 5 (m4-plan 4.7): a layer's handle and a draw no submission
/// recorded, with the client buffer it reads, kept across an injected device loss: the
/// rebuild installs the new renderer without `OldDeviceRetained`, one device is left, the
/// old generation's pool images and pending inputs are gone from the census, the handle
/// resolves in the new renderer to nothing, and a new layer is drawn on the new device. The
/// runtime's idle maintenance then takes its image back into the pool once its handle is
/// dropped.
#[test]
fn a_layer_and_its_pending_draw_across_a_device_loss_leave_one_device() {
    use koke_gpu::census_keys::{
        DEVICES, IMAGE_LAYER, IMAGE_POOL_IDLE, IMAGE_POOL_RETURNING, IMAGE_SNAPSHOT,
    };
    use koke_render::OffscreenKind;

    use crate::vk_smithay::renderer::generation::OFFSCREEN_PENDING;

    let env = GpuTestEnv::new("a_layer_and_its_pending_draw_across_a_device_loss");
    let mut s = Session::start(&env, &["--debug-allow-gpu-lost"]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let window = only_window(&s);
    let surface = s
        .app
        .runtime
        .state()
        .windows()
        .get(window)
        .expect("the window")
        .window()
        .toplevel()
        .expect("a toplevel")
        .wl_surface()
        .clone();
    let vk = s.app.runtime.renderer_mut();
    let kept = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer");
    queue_window_layer(vk, &kept, &surface);
    assert!(vk.owns(&kept));
    let census = s.app.runtime.state().census().clone();
    assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 1);

    s.app.inject_gpu_lost();
    s.until(&mut client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() == 1 || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    let after = census.snapshot();
    assert_eq!(after.count(DEVICES), 1);
    for key in [
        IMAGE_LAYER,
        IMAGE_SNAPSHOT,
        IMAGE_POOL_RETURNING,
        IMAGE_POOL_IDLE,
        OFFSCREEN_PENDING,
    ] {
        assert_eq!(after.count(key), 0, "{}", key.name());
    }
    let vk = s.app.runtime.renderer_mut();
    assert!(
        !vk.owns(&kept),
        "the old generation's handle resolves to nothing"
    );

    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    let vk = s.app.runtime.renderer_mut();
    let again = vk
        .create_offscreen(OffscreenKind::Layer, WINDOW.into())
        .expect("a layer of the new device");
    queue_window_layer(vk, &again, &surface);
    vk.flush_uploads().expect("the layer is drawn");
    let inputs = vk.take_submitted_inputs();
    assert_eq!(inputs.len(), 1, "the flush recorded the layer");
    assert!(vk.owns(&again));
    assert_eq!(census.snapshot().count(IMAGE_LAYER), 1);

    drop(again);
    let mut idle = false;
    for _ in 0..MAX_ITERATIONS {
        s.app.runtime.maintain_for_test().expect("maintain");
        idle = s.app.runtime.renderer_mut().offscreen_stats().idle == 1;
        if idle {
            break;
        }
        s.iterate(Some(&mut client));
    }
    assert!(idle, "the idle maintenance takes the layer back");
    assert_eq!(census.snapshot().count(IMAGE_POOL_IDLE), 1);
    drop((kept, inputs, surface));
    drop(client);
    s.end();
    env.finish();
}

/// The window of the session's only window, as Smithay's desktop knows it.
fn only_desktop_window(s: &Session) -> smithay::desktop::Window {
    let window = only_window(s);
    s.app
        .runtime
        .state()
        .windows()
        .get(window)
        .expect("the window")
        .window()
        .clone()
}

/// m4-plan G6's L2 (the revision table): a window's raw layer is drawn once and kept while
/// the window shows the same (no new draw), drawn again when the client commits, its change
/// the damage the client gave, and still drawn while the window is hidden (whatever the
/// outputs show). Not asked for during a whole maintenance period, it is forgotten.
#[test]
fn a_window_layer_is_drawn_again_only_when_the_window_changed() {
    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;
    use smithay::utils::Rectangle;

    let env = GpuTestEnv::new("a_window_layer_is_drawn_again_only_when_the_window_changed");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let window = only_desktop_window(&s);
    let scale = Scale120::from_wire(120).expect("scale 1");

    let first = s
        .app
        .runtime
        .window_layer_for_test(&window, scale)
        .expect("a layer");
    let (w, h) = WINDOW;
    assert_eq!(first.rect, Rectangle::new((0, 0).into(), (w, h).into()));
    assert_eq!(first.geometry, first.rect);
    let drawn = s
        .app
        .runtime
        .renderer_mut()
        .pending_draw_of(&first.image)
        .expect("its draw is pending");
    let again = s
        .app
        .runtime
        .window_layer_for_test(&window, scale)
        .expect("a layer");
    assert_eq!(again.revision, first.revision, "nothing changed");
    assert_eq!(
        s.app.runtime.renderer_mut().pending_draw_of(&again.image),
        Some(drawn),
        "not drawn again"
    );

    client
        .rewrite(toplevel, [0, 0, 8, 8])
        .expect("the corner's commit");
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    let changed = s
        .app
        .runtime
        .window_layer_for_test(&window, scale)
        .expect("a layer");
    assert_eq!(changed.revision.content, first.revision.content + 1);
    assert_eq!(changed.change.from, first.revision.content);
    assert_eq!(
        changed.change.area,
        Some(vec![Rectangle::new((0, 0).into(), (8, 8).into())])
    );

    let id = only_window(&s);
    s.app
        .runtime
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetHidden(id, true)));
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    let hidden = s
        .app
        .runtime
        .window_layer_for_test(&window, scale)
        .expect("a hidden window's layer");
    assert_eq!(hidden.revision, changed.revision, "the same contents");

    s.app.runtime.maintain_for_test().expect("maintain");
    assert_eq!(
        s.app.runtime.window_layers_kept(),
        1,
        "asked for this period"
    );
    s.app.runtime.maintain_for_test().expect("maintain");
    assert_eq!(s.app.runtime.window_layers_kept(), 0, "not asked for since");
    drop((first, again, changed, hidden, window));
    drop(client);
    s.end();
    env.finish();
}

/// ADR-003's M4 addendum, 5: the backend holds the client buffers of the offscreen draws
/// that a submission recorded after every iteration, as a frame's: none is left with the
/// renderer (counted as pending) once the iteration ends.
#[test]
fn the_offscreen_draws_inputs_are_held_after_every_iteration() {
    use crate::vk_smithay::renderer::generation::OFFSCREEN_PENDING;

    let env = GpuTestEnv::new("the_offscreen_draws_inputs_are_held_after_every_iteration");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let window = only_desktop_window(&s);
    let scale = Scale120::from_wire(120).expect("scale 1");
    let layer = s
        .app
        .runtime
        .window_layer_for_test(&window, scale)
        .expect("a layer");
    let census = s.app.runtime.state().census().clone();
    assert_eq!(census.snapshot().count(OFFSCREEN_PENDING), 1);
    s.app.runtime.flush_uploads();
    s.iterate(Some(&mut client));
    assert_eq!(
        census.snapshot().count(OFFSCREEN_PENDING),
        0,
        "the iteration handed the recorded draw's buffer to the frames' holds"
    );
    assert!(
        s.app
            .runtime
            .renderer_mut()
            .take_submitted_inputs()
            .is_empty(),
        "nothing left with the renderer"
    );
    drop((layer, window));
    drop(client);
    s.end();
    env.finish();
}

/// ADR-003's M4 addendum, 5: a layer's draw still pending when the session ends is recorded
/// (or cancelled) before the exit's census: the clients' buffers it read are let go, and
/// the census check passes.
#[test]
fn a_pending_layer_draw_is_let_go_before_the_exit_census() {
    let env = GpuTestEnv::new("a_pending_layer_draw_is_let_go_before_the_exit_census");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let window = only_desktop_window(&s);
    let scale = Scale120::from_wire(120).expect("scale 1");
    let layer = s
        .app
        .runtime
        .window_layer_for_test(&window, scale)
        .expect("a layer");
    assert!(
        s.app
            .runtime
            .renderer_mut()
            .pending_draw_of(&layer.image)
            .is_some()
    );
    drop((layer, window));
    drop(client);
    s.end();
    env.finish();
}
