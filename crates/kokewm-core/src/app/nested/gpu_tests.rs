// SPDX-License-Identifier: GPL-3.0-or-later
//! The nested mode on the real GPU against the fake host compositor (feature `gpu-tests`):
//! start-up, the first frame answering the first configure, client frame callbacks driven
//! by host frame dones, the output frame the windows follow, and a clean exit with the
//! census and validation checks. Run through `scripts/check-gpu.sh`.
//!
//! Every session runs with `--validation fatal` unless its test chooses otherwise, and its
//! [`ValidationGate`] fails the test, once the session is gone, on any validation message,
//! whether the test ends with an exit or not (ADR-014 decision 9).

use std::ffi::OsString;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use calloop::EventLoop;
use koke_geom::Point;
use koke_gpu::testing::GpuSlot;
use koke_time::Clock;
use smithay::input::keyboard::Keycode;

use super::{NestedApp, Runtime, Stop};
use crate::app::census_keys::{CLIENT_BUFFERS_IN_FLIGHT, FENCE_WAITS};
use crate::app::cli::{LaunchConfig, ValidationMode};
use crate::app::clock::MonotonicClock;
use crate::app::control::{BackendControl, ConfigureMode, ControlError};
use crate::app::entry::LaunchErrorKind;
use crate::app::ipc::IpcTarget as _;
use crate::app::policy::bridge::Effect;
use crate::app::selfcheck::ExitStatus;
use crate::backend::nested::host::HostConnection;
use crate::output::configure::{DesiredColor, HeadId, Power};
use crate::testkit::client::{
    ClientToplevel, DmabufCreate, IdleEvent, PreferredScales, ShmContents, TestClient,
    ToplevelConfigure,
};
use crate::testkit::fake_wl_host::{CommitRecord, FakeHostConfig, FakeWaylandHost, HostScript};
use crate::testkit::validation_gate::ValidationGate;
use crate::wm::ops::WmOp;

mod color;
mod counts;
mod ipc;
mod scene_replaced;
mod timing;

/// The most loop iterations any wait may take.
const MAX_ITERATIONS: usize = 400;
/// How many frames [`Session::submit_a_frame_in_flight`] draws at most.
const IN_FLIGHT_ATTEMPTS: usize = 10;
/// How many times [`Session::wait_for_the_gpu`] looks at the GPU, a millisecond apart.
const GPU_LOOKS: usize = 5_000;
/// The evdev code of the A key.
const KEY_A: u32 = 30;

/// The nested mode and its loop, on a fake host.
struct Session {
    event_loop: EventLoop<'static, NestedApp>,
    app: NestedApp,
    host: FakeWaylandHost,
    /// Declared last, so that it checks once the app has dropped the device. A test that
    /// takes the session apart leaves it in the session (`..`), so it takes a variable apart
    /// (which drops the gate at its end), not a temporary (which drops it at once).
    _validation: ValidationGate,
}

/// The command line of a nested session with `args`, with `--validation fatal` unless
/// `args` choose the validation.
fn config(args: &[&str]) -> LaunchConfig {
    let validation: &[&str] = if args.contains(&"--validation") {
        &[]
    } else {
        &["--validation", "fatal"]
    };
    let args = ["kokewm", "--backend", "nested"]
        .iter()
        .chain(validation)
        .chain(args)
        .map(OsString::from);
    LaunchConfig::parse(args).expect("a valid command line")
}

impl Session {
    fn start(args: &[&str]) -> Self {
        Self::start_on(FakeHostConfig::default(), args)
    }

    /// [`Session::start`] on a host offering `host`.
    fn start_on(host: FakeHostConfig, args: &[&str]) -> Self {
        let (host, stream) = FakeWaylandHost::spawn_with(host);
        let cfg = config(args);
        let connection = HostConnection::from_stream(stream).expect("the fake host");
        let event_loop: EventLoop<'static, NestedApp> =
            EventLoop::try_new().expect("an event loop");
        let mut app = NestedApp::start(
            &cfg,
            connection,
            event_loop.handle(),
            event_loop.get_signal(),
        )
        .expect("the nested mode starts");
        let validation = ValidationGate::new(app.runtime.renderer_mut().gpu());
        Self {
            event_loop,
            app,
            host,
            _validation: validation,
        }
    }

    /// A client connected over a socket pair.
    fn connect(&mut self) -> TestClient {
        let (server, client) = UnixStream::pair().expect("a socket pair");
        self.app
            .runtime
            .insert_client(server)
            .expect("the client is accepted");
        let mut client = TestClient::new(client).expect("a client");
        self.until(&mut client, "the client binds the globals", |_, c| {
            c.global_version("wl_compositor").is_some()
        });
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
            .dispatch(Some(Duration::from_millis(2)), &mut self.app)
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
    fn until_host(&mut self, what: &str, mut done: impl FnMut(&Session) -> bool) {
        for _ in 0..MAX_ITERATIONS {
            if done(self) {
                return;
            }
            self.iterate(None);
        }
        panic!("{what}: not within {MAX_ITERATIONS} iterations");
    }

    /// Maps a window with an shm buffer once the host has configured the output, and draws
    /// it until a frame is submitted whose client buffers are still held. The GPU may
    /// complete a small frame before the hold looks at it, and the buffers are then let go
    /// of at once, so another frame is drawn (at most [`IN_FLIGHT_ATTEMPTS`]). No dispatch
    /// runs after the returned frame's submission, so its completion is not noticed yet.
    fn submit_a_frame_in_flight(&mut self) -> (TestClient, ClientToplevel) {
        self.host.script(HostScript::Enter(0));
        self.host.script(HostScript::Configure {
            width: 0,
            height: 0,
        });
        self.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
        let mut client = self.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(&mut client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
            .expect("the buffer commit");
        let mut shown = None;
        for attempt in 0..IN_FLIGHT_ATTEMPTS {
            let frames = self.app.stop.frames();
            // The host completes only the frame callbacks it has read.
            self.until(&mut client, "the host has the latest frame", |s, _| {
                u64::try_from(s.buffer_commits().len()).is_ok_and(|n| n >= frames)
            });
            if attempt > 0 {
                client
                    .attach_shm(toplevel, ShmContents::Pattern)
                    .expect("another buffer commit");
            }
            // Like a real host, release the buffer the latest frame replaced, so that the
            // attempts do not run out of host buffers.
            let latest = self.host.commits().iter().rposition(|c| c.buffer.is_some());
            if let Some(replaced) = std::mem::replace(&mut shown, latest) {
                self.host.script(HostScript::ReleaseCommitted(replaced));
            }
            self.host.script(HostScript::FrameDone);
            self.until(&mut client, "the window's frame is submitted", |s, _| {
                s.app.stop.frames() > frames
            });
            if self.client_buffers_in_flight() > 0 {
                return (client, toplevel);
            }
        }
        panic!(
            "none of {IN_FLIGHT_ATTEMPTS} frames of the window held its client buffers once \
             submitted: a frame does not hold them, or the GPU completed each first"
        );
    }

    /// Ends the session as kokewm does: a requested stop, then the exit (without the census
    /// check), which must be clean. A test whose client still has a surface with a texture
    /// ends so: only the exit cleans the clients up, and the surfaces of a client that is
    /// not cleaned up outlive the display (Smithay's surface data holds its own surface),
    /// with their textures and so the device, which the validation gate does not allow.
    fn end(mut self) {
        self.app.stop.stop(Stop::Requested);
        let Self {
            mut event_loop,
            app,
            ..
        } = self;
        let status = app.exit(&mut event_loop, false, ValidationMode::Fatal);
        assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    }

    fn client_buffers_in_flight(&self) -> u64 {
        self.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(CLIENT_BUFFERS_IN_FLIGHT)
    }

    /// Waits until the GPU has completed everything submitted so far.
    fn wait_for_the_gpu(&self) {
        let point = self.app.runtime.last_submitted();
        for _ in 0..GPU_LOOKS {
            if self.app.runtime.completed().expect("the GPU") >= point {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the GPU did not complete what was submitted");
    }

    fn buffer_commits(&self) -> Vec<CommitRecord> {
        self.host
            .commits()
            .into_iter()
            .filter(|c| c.buffer.is_some())
            .collect()
    }
}

/// The nested backend has no VT and drives its one output as the host shows it: of the
/// backend actions, only the exit happens.
#[test]
fn the_nested_backend_does_nothing_it_is_asked_but_the_exit() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    let unsupported = |r: Result<(), ControlError>| matches!(r, Err(ControlError::Unsupported));

    assert!(unsupported(s.app.switch_vt(2)));
    assert!(unsupported(
        s.app.configure_outputs(ConfigureMode::Test, &[])
    ));
    assert!(unsupported(s.app.set_power(HeadId(0), Power::Off)));
    assert!(unsupported(s.app.set_color(HeadId(0), DesiredColor::Sdr)));
    assert!(!s.app.stop.is_stopping());

    s.app.request_exit();

    assert!(matches!(s.app.stop.reason(), Some(Stop::Requested)));
    s.end();
}

/// The host seat's input goes through the app's input path: the keys held as the host's
/// keyboard enters are pressed on kokeWM's keyboard until the host releases them, and the
/// pointer goes where the host's went.
#[test]
fn the_host_seats_input_reaches_the_app() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    let a = Keycode::new(KEY_A + 8);
    let pressed = |s: &Session| s.app.runtime.state().seat.keyboard.pressed_keys();

    s.host.script(HostScript::KeyboardEnter(vec![KEY_A]));
    s.host.script(HostScript::PointerEnter { x: 1.0, y: 1.0 });
    s.until_host("the held key and the pointer reach the app", |s| {
        pressed(s).contains(&a) && s.app.runtime.state().pointer_location() == Point::new(1.0, 1.0)
    });

    s.host.script(HostScript::Key {
        time: 1,
        key: KEY_A,
        pressed: false,
    });
    s.until_host("the release reaches the app", |s| pressed(s).is_empty());
    s.end();
}

#[test]
fn nested_mode_presents_on_a_fake_host_and_exits_cleanly() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200", "--census-check"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });

    s.until_host("the first configure is answered with a buffer", |s| {
        !s.buffer_commits().is_empty()
    });
    let first = s.buffer_commits()[0].clone();
    assert!(first.acked_serial.is_some(), "{first:?}");
    assert_eq!(first.viewport_dst, Some((320, 200)));
    assert_eq!(first.damage, [(0, 0, 320, 200)], "the first frame is full");
    assert!(first.frame_requested);

    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    client.request_frame(toplevel).expect("a frame request");
    for _ in 0..10 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(
        s.buffer_commits().len(),
        1,
        "damage waits for the host's frame done"
    );

    s.host.script(HostScript::FrameDone);
    s.until(&mut client, "the window is drawn", |s, _| {
        s.buffer_commits().len() == 2
    });
    let second = s.buffer_commits()[1].clone();
    assert_eq!(second.acked_serial, None, "the configure was acked before");
    s.host.script(HostScript::FrameDone);
    s.until(
        &mut client,
        "the client's frame callback is done",
        |_, c| c.frames_done(toplevel) >= 1,
    );

    s.host.script(HostScript::Close);
    s.until(&mut client, "the host's close stops the loop", |s, _| {
        s.app.stop.is_stopping()
    });
    drop(client);
    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let status = app.exit(&mut event_loop, true, ValidationMode::Fatal);
    drop(host);
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "no validation message, and the census is back"
    );
}

/// `--census-check`: a client that connected before the first frame (as `--run` clients
/// do) and hung up before the exit leaves the client-scoped kinds at zero.
#[test]
fn a_client_connected_before_the_first_frame_passes_the_census_check() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200", "--census-check"]);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    assert!(s.buffer_commits().is_empty(), "no frame yet");

    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until(&mut client, "the first frame is committed", |s, _| {
        !s.buffer_commits().is_empty()
    });
    s.app.stop.stop(Stop::Requested);
    drop(client);
    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let status = app.exit(&mut event_loop, true, ValidationMode::Fatal);
    drop(host);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
}

/// A client that is still connected when the session ends (a `--run` client that has not
/// handled its SIGTERM yet, or one that never disconnects) is ended by the exit, so the
/// census check passes.
#[test]
fn a_client_still_connected_at_exit_passes_the_census_check() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200", "--census-check"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    s.until(&mut client, "the first frame is committed", |s, _| {
        !s.buffer_commits().is_empty()
    });
    s.host.script(HostScript::FrameDone);
    s.until(&mut client, "the window is drawn", |s, _| {
        s.buffer_commits().len() >= 2
    });

    s.app.stop.stop(Stop::Requested);
    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let status = app.exit(&mut event_loop, true, ValidationMode::Fatal);
    drop(host);
    drop(client);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
}

/// A commit still waiting for its dmabuf's fence when the session ends does not fail the
/// census check: the wait ends with its client, which hung up before the exit.
#[test]
fn a_fence_wait_pending_at_exit_passes_the_census_check() {
    fence_wait_pending_at_exit(ClientAtExit::HungUp);
}

/// The client that the renderer ended outside dispatch (it rejected its dmabuf) keeps its
/// connection open and quiet until after the exit: the exit still cleans it up, although
/// the backend lists only the clients that are not ended yet, and cleans up an ended one
/// only in a dispatch.
#[test]
fn a_client_ended_outside_dispatch_and_still_connected_at_exit_passes_the_census_check() {
    fence_wait_pending_at_exit(ClientAtExit::StillConnected);
}

/// What the client of [`fence_wait_pending_at_exit`] does before the exit.
enum ClientAtExit {
    HungUp,
    StillConnected,
}

/// A client whose buffer commit waits for its dmabuf's fence, and whose import the renderer
/// rejects, which ends the client outside dispatch; then a clean exit with the census check.
fn fence_wait_pending_at_exit(client_at_exit: ClientAtExit) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200", "--census-check"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is committed", |s| {
        !s.buffer_commits().is_empty()
    });
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });

    // A pipe stands in for a dma-buf whose fence never signals.
    s.app.runtime.state_mut().fence_any_plane_fd();
    let (never_readable, _writer) = rustix::pipe::pipe().expect("a pipe");
    let buffer = client
        .create_dmabuf(never_readable, DmabufCreate::Immediate)
        .expect("a client dmabuf");
    client
        .ack_configure_and_attach_buffer(toplevel, buffer)
        .expect("the blocked commit");
    // The renderer rejects the pipe, which ends the client with a protocol error: it
    // does not read any more.
    client.flush().expect("the client flushes");
    s.iterate(None);
    assert_eq!(
        s.app.runtime.state().census().snapshot().count(FENCE_WAITS),
        1,
        "the commit waits for its fence"
    );

    s.app.stop.stop(Stop::Requested);
    let client = match client_at_exit {
        ClientAtExit::HungUp => {
            drop(client);
            None
        }
        ClientAtExit::StillConnected => Some(client),
    };
    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let status = app.exit(&mut event_loop, true, ValidationMode::Fatal);
    drop(host);
    drop(client);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
}

/// CT-6 in the nested mode: a submitted frame holds its client buffers (counted as
/// `app.client_buffers_in_flight`) until the GPU has completed it, and the client gets a
/// replaced buffer back once it has. That the frame holds them is what
/// [`Session::submit_a_frame_in_flight`] waits for.
#[test]
fn a_submitted_frame_holds_its_client_buffers_until_the_gpu_completes_it() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200", "--census-check"]);
    let (mut client, toplevel) = s.submit_a_frame_in_flight();
    let drawn = client.shm_buffer(toplevel).expect("the drawn buffer");

    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a new buffer replaces the drawn one");
    s.until(&mut client, "the replaced buffer is released", |_, c| {
        c.is_released(drawn)
    });
    assert_eq!(s.client_buffers_in_flight(), 0);
}

/// A frame whose client buffers are still held when the session ends does not fail the
/// census check: the exit waits for the GPU and lets go of them once it has completed the
/// frame, and the device is destroyed. The exit's own dispatch is left out, as the completion watch would let go of them
/// there first whenever the GPU is fast.
#[test]
fn buffers_held_by_a_frame_at_exit_pass_the_census_check() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200", "--census-check"]);
    let (client, _) = s.submit_a_frame_in_flight();

    s.app.stop.stop(Stop::Requested);
    let Session {
        event_loop,
        app,
        host,
        ..
    } = s;
    let checks = Runtime::exit(
        app,
        |app| &mut app.runtime,
        &event_loop.handle(),
        |_| {},
        |app| app.runtime,
    );
    drop(host);
    drop(client);
    assert!(checks.gpu.is_none(), "{:?}", checks.gpu);
    assert!(checks.census.is_empty(), "{:?}", checks.census);
    assert_eq!(checks.validation_errors, 0);
    assert!(!checks.device_kept, "{checks:?}");
}

/// `--exit-after-frames 2` stops the session once two frames are submitted, not before.
#[test]
fn exit_after_frames_stops_once_the_frames_are_submitted() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[
        "--nested-size",
        "320x200",
        "--exit-after-frames",
        "2",
        "--census-check",
    ]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    assert!(!s.app.stop.is_stopping(), "one frame of two");

    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    s.host.script(HostScript::FrameDone);
    s.until(&mut client, "the second frame is submitted", |s, _| {
        s.app.stop.frames() == 2
    });
    assert!(
        matches!(s.app.stop.reason(), Some(Stop::Requested)),
        "{:?}",
        s.app.stop.reason()
    );

    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let status = app.exit(&mut event_loop, true, ValidationMode::Fatal);
    drop(host);
    drop(client);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
}

/// `--stats`: the line of a frame that reached the host names that host commit, numbered as
/// the host saw the commits that ask for a frame (with a buffer or without); an attempt that
/// committed nothing names none, so the numbers part from `seq`.
#[test]
fn stats_lines_name_the_host_commit_of_their_frame() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let mut s = Session::start(&[
        "--nested-size",
        "320x200",
        "--census-check",
        "--stats",
        path.to_str().expect("a UTF-8 path"),
    ]);
    // Host commit 1 answers the configure on buffer A, 2 draws the window on buffer B.
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    s.host.script(HostScript::FrameDone);
    s.until(&mut client, "the window is drawn", |s, _| {
        s.buffer_commits().len() == 2
    });
    // Each round: the host releases the buffer of commit `released` and ends the latest
    // commit's frame (the release first, on the same connection), then a frame request
    // makes an attempt at once. The first redraws the window on A (host commit 3); the
    // second finds B's picture current, draws nothing, and commits without a buffer to ask
    // the host for the frame (host commit 4).
    for released in [1, 2] {
        s.host.script(HostScript::ReleaseCommitted(released));
        client.request_frame(toplevel).expect("a frame request");
        s.until(&mut client, "the request waits for the host", |s, _| {
            s.app.driver.has_work()
        });
        let done = client.frames_done(toplevel);
        s.host.script(HostScript::FrameDone);
        s.until(&mut client, "the host's frame done answers it", |_, c| {
            c.frames_done(toplevel) > done
        });
        let commits = s.host.commits().len();
        client.request_frame(toplevel).expect("a frame request");
        s.until(&mut client, "the request makes a commit", |s, _| {
            s.host.commits().len() > commits
        });
    }

    // Judgment-log 146.3: each present is one attempt by its outcome (the stats' submitted
    // and skipped lines below); the commit without a buffer is none.
    let counts = crate::app::ipc::IpcTarget::frame_counts(&s.app);
    let [(_, counts)] = &counts[..] else {
        panic!("one output: {counts:?}");
    };
    assert_eq!(
        crate::app::frame_counts::Attempt::ALL.map(|attempt| counts.attempts(attempt)),
        [3, 1, 0, 0],
        "(submitted, skipped, captured, failed)"
    );

    s.host.script(HostScript::Close);
    s.until(&mut client, "the host's close stops the loop", |s, _| {
        s.app.stop.is_stopping()
    });
    drop(client);
    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let status = app.exit(&mut event_loop, true, ValidationMode::Fatal);
    let host_commits = host.commits().iter().filter(|c| c.frame_requested).count();
    drop(host);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);

    let text = std::fs::read_to_string(&path).expect("the stats file");
    let lines: Vec<(String, Option<u64>)> = text
        .lines()
        .map(|line| {
            let field = |key: &str| {
                line.split(' ')
                    .find_map(|f| f.strip_prefix(key)?.strip_prefix('='))
            };
            let commit = field("host_commit").map(|n| n.parse().expect("a number"));
            (field("outcome").expect("an outcome").to_owned(), commit)
        })
        .collect();
    let expected = [
        ("submitted", Some(1)),
        ("submitted", Some(2)),
        ("submitted", Some(3)),
        ("skipped", None),
        ("bufferless", Some(4)),
    ];
    let lines: Vec<(&str, Option<u64>)> = lines.iter().map(|(o, c)| (o.as_str(), *c)).collect();
    assert_eq!(lines, expected, "{text}");
    assert_eq!(host_commits, 4, "the host saw each numbered commit");
}

/// C2: at scale 0.2 the host's logical widths 100 and 101 make the same 20 px buffer, so
/// the output does not change; the configure of 101 is still answered by a full frame
/// that acks it with the new viewport.
#[test]
fn a_host_configure_that_keeps_the_output_is_answered_by_a_full_frame() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "100x50"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::PreferredScale(24));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is committed", |s| {
        s.buffer_commits()
            .iter()
            .any(|c| c.viewport_dst == Some((100, 50)))
    });
    let before = s.host.commits().len();
    s.host.script(HostScript::FrameDone);
    s.host.script(HostScript::Configure {
        width: 101,
        height: 50,
    });
    s.until_host("the configure of 101 is acked", |s| {
        s.host.commits()[before..]
            .iter()
            .any(|c| c.acked_serial.is_some())
    });
    let ack = s.host.commits()[before..]
        .iter()
        .find(|c| c.acked_serial.is_some())
        .cloned()
        .expect("an acking commit");
    assert!(ack.buffer.is_some(), "a full frame answers it: {ack:?}");
    assert_eq!(ack.viewport_dst, Some((101, 50)), "{ack:?}");
    assert_eq!(ack.damage, [(0, 0, 20, 10)], "{ack:?}");
}

/// The nested mode hands its output's frame to the compositor state: a fullscreen window
/// covers the output the session starts with, and is configured again when a host resize
/// changes it.
#[test]
fn a_fullscreen_window_follows_a_host_resize() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    let fullscreen = |size| {
        Some(ToplevelConfigure {
            size,
            fullscreen: true,
            maximized: false,
        })
    };

    client.set_fullscreen(toplevel).expect("a request");
    s.until(&mut client, "the fullscreen configure", |_, c| {
        c.last_configure(toplevel).is_some_and(|c| c.fullscreen)
    });
    assert_eq!(client.last_configure(toplevel), fullscreen((320, 200)));
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");

    s.host.script(HostScript::Configure {
        width: 400,
        height: 300,
    });
    s.until(
        &mut client,
        "the configure of the resized output",
        |_, c| c.last_configure(toplevel) == fullscreen((400, 300)),
    );
    s.end();
}

/// A window no output shows (minimized) is not answered by the host's frame dones, however
/// often they come, but by the fallback timer, about once a second (B1).
#[test]
fn a_hidden_window_is_answered_by_the_fallback_not_the_host() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");
    s.until(&mut client, "the window maps", |s, _| {
        s.app.runtime.state().windows().world().windows.len() == 1
    });
    let id = s.app.runtime.state().windows().world().windows[0].id;
    s.app
        .runtime
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    let done = client.frames_done(toplevel);
    let within = |s: &mut Session, client: &mut TestClient, d: Duration, n: usize| {
        let start = MonotonicClock.now();
        while MonotonicClock.now().saturating_duration_since(start) < d {
            if client.frames_done(toplevel) >= n {
                return true;
            }
            s.iterate(Some(client));
        }
        client.frames_done(toplevel) >= n
    };

    client.request_frame(toplevel).expect("a frame request");
    assert!(
        within(&mut s, &mut client, Duration::from_secs(3), done + 1),
        "the fallback answers"
    );
    let answered = MonotonicClock.now();
    client.request_frame(toplevel).expect("a frame request");
    // A host that answers every commit at once: its frame dones would answer the window if
    // its output paced it.
    while MonotonicClock.now().saturating_duration_since(answered) < Duration::from_millis(300) {
        s.host.script(HostScript::FrameDone);
        s.iterate(Some(&mut client));
    }
    assert_eq!(
        client.frames_done(toplevel),
        done + 1,
        "not the host's frame dones"
    );
    assert!(
        within(&mut s, &mut client, Duration::from_secs(3), done + 2),
        "the fallback's next tick"
    );
    assert!(
        MonotonicClock.now().saturating_duration_since(answered) >= Duration::from_millis(900),
        "about a second later"
    );
    s.end();
}

/// m2-plan A13: following the host's scale (`--nested-scale follow`, the default), a
/// window is told the host's scale before its first configure, and told again, with its
/// buffer scale, when the host's scale changes.
#[test]
fn the_hosts_scale_reaches_the_windows_preferred_scales() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::PreferredScale(180));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .create_fractional_scale(toplevel)
        .expect("a fractional scale");
    client.commit(toplevel).expect("the initial commit");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    assert_eq!(
        client.preferred_scales_at_first_configure(toplevel),
        Some(PreferredScales {
            fractional: Some(180),
            buffer_scale: Some(2),
            buffer_transform: None,
        })
    );
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
        .expect("the buffer commit");

    s.host.script(HostScript::PreferredScale(120));
    s.until(&mut client, "the window is told scale 1", |_, c| {
        c.preferred_scales(toplevel).fractional == Some(120)
    });
    assert_eq!(client.preferred_scales(toplevel).buffer_scale, Some(1));
    s.end();
}

/// A session that fails still ends its started clients before returning the error.
#[test]
fn a_fatal_error_still_ends_the_started_clients() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    let dir = tempfile::tempdir().expect("a directory");
    let (ready, terminated) = (dir.path().join("ready"), dir.path().join("terminated"));
    let client = format!(
        "trap \": > '{}'; exit\" TERM; : > '{}'; while :; do sleep 0.05; done",
        terminated.display(),
        ready.display()
    );
    s.app
        .runtime
        .spawn_clients(&[client], "kokewm-test-none")
        .expect("the client starts");
    wait_for_file(&ready, "the client did not start");
    s.app
        .stop
        .stop(Stop::Fatal(LaunchErrorKind::DeviceLost.into()));

    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let result = app.exit(&mut event_loop, false, ValidationMode::On);
    drop(host);
    assert!(result.is_err(), "the fatal error is returned: {result:?}");
    wait_for_file(&terminated, "the started client was not sent SIGTERM");
}

/// Waits up to 2 s for `path` to exist.
fn wait_for_file(path: &std::path::Path, failure: &str) {
    for _ in 0..200 {
        if path.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{failure}");
}

/// M1b G3b: a debug scene that moves is drawn again at each host frame done without any
/// client (while a still output waits for damage), and the session exits cleanly with the
/// census check.
#[test]
fn a_moving_debug_scene_is_drawn_at_each_frame_done() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[
        "--nested-size",
        "320x200",
        "--census-check",
        "--debug-invert-moving",
        "64,48",
        "--debug-hdr-pattern",
    ]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame", |s| s.buffer_commits().len() == 1);

    for frames in 2..6 {
        let shown = s.host.commits().iter().rposition(|c| c.buffer.is_some());
        s.host.script(HostScript::FrameDone);
        s.until_host("another frame without a client", |s| {
            s.buffer_commits().len() == frames
        });
        if let Some(replaced) = shown {
            s.host.script(HostScript::ReleaseCommitted(replaced));
        }
    }

    s.app.stop.stop(Stop::Requested);
    let Session {
        mut event_loop,
        app,
        host,
        ..
    } = s;
    let status = app.exit(&mut event_loop, true, ValidationMode::Fatal);
    drop(host);
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
}

/// M1b G4: `--debug-gpu-delay 40` holds every nested frame back on the GPU (the TTY's wiring
/// has its own test, `app::tty::gpu_tests::a_gpu_delay_holds_every_frame_back`). A moving
/// scene draws a frame at each host frame done; from just before the loop iteration that
/// submits one to the GPU's completion of it takes at least half of the 40 ms (the GPU may
/// be faster than G2's measured rate, never twice as fast), where such an iteration and its
/// frame alone take a few milliseconds.
#[test]
fn a_gpu_delay_holds_every_frame_back() {
    const FRAMES: u64 = 3;
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[
        "--nested-size",
        "320x200",
        "--debug-invert-moving",
        "64,48",
        "--debug-gpu-delay",
        "40",
    ]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);

    let mut took = Vec::new();
    for frames in 2..2 + FRAMES {
        // The host completes only the frame callbacks it has read.
        s.until_host("the host has the latest frame", |s| {
            u64::try_from(s.buffer_commits().len()).is_ok_and(|n| n + 1 >= frames)
        });
        let shown = s.host.commits().iter().rposition(|c| c.buffer.is_some());
        s.host.script(HostScript::FrameDone);
        let started = (0..MAX_ITERATIONS)
            .find_map(|_| {
                let before = MonotonicClock.now();
                s.iterate(None);
                (s.app.stop.frames() == frames).then_some(before)
            })
            .expect("the next frame is submitted");
        s.wait_for_the_gpu();
        took.push(MonotonicClock.now().saturating_duration_since(started));
        if let Some(replaced) = shown {
            s.host.script(HostScript::ReleaseCommitted(replaced));
        }
    }

    assert!(
        took.iter().all(|t| *t >= Duration::from_millis(20)),
        "from the drawing iteration to the GPU's completion: {took:?}"
    );
    s.end();
}

/// D3 and D4 in the nested loop: a lock client is told it locked once a frame of the
/// locked scene went to the host, and the loop's idle timer sends an idle notification that
/// falls due without anything else waking the loop.
#[test]
fn the_nested_loop_shows_the_lock_and_sends_idle_notifications() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut locker = s.connect();
    // The host completes only the frame callbacks it has read.
    s.until(&mut locker, "the host has the first frame", |s, _| {
        !s.buffer_commits().is_empty()
    });

    locker.lock_session().expect("a lock");
    s.host.script(HostScript::FrameDone);
    s.until(&mut locker, "the lock holds", |_, c| c.is_locked());
    assert!(s.app.stop.frames() >= 2, "a locked frame went to the host");

    let notification = locker
        .idle_notification(30, true)
        .expect("an idle notification");
    s.until(&mut locker, "the seat is idle", |_, c| {
        c.idle_events(notification) == [IdleEvent::Idled]
    });
    s.end();
}

impl Session {
    /// The devices alive (`gpu.devices`).
    fn devices(&self) -> u64 {
        self.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(koke_gpu::census_keys::DEVICES)
    }

    /// Iterates with `client` until the device is rebuilt, the host asked for a frame and a
    /// frame of the new device went to the host.
    fn until_rebuilt_and_shown(&mut self, client: &mut TestClient) {
        self.until(client, "the device is rebuilt", |s, _| {
            s.app.recovery.rebuilds() == 1 || s.app.stop.is_stopping()
        });
        assert!(!self.app.stop.is_stopping(), "{:?}", self.app.stop.reason());
        let shown = self.host.commits().iter().rposition(|c| c.buffer.is_some());
        if let Some(replaced) = shown {
            self.host.script(HostScript::ReleaseCommitted(replaced));
        }
        self.host.script(HostScript::FrameDone);
        self.until(
            client,
            "a frame of the new device goes to the host",
            |s, _| s.app.recovery.deadline().is_none(),
        );
    }
}

/// B16: a loss injected as `kokectl debug gpu-lost` does is rebuilt on the fake host: the
/// next frame goes to the host on the new device, with one device alive and no validation
/// message (the gate checks both generations).
#[test]
fn a_lost_device_is_rebuilt_on_the_fake_host() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    s.host.script(HostScript::Enter(0));
    s.host.script(HostScript::Configure {
        width: 0,
        height: 0,
    });
    s.until_host("the first frame is submitted", |s| s.app.stop.frames() == 1);
    let mut client = s.connect();
    let commits = s.buffer_commits().len();

    s.app.inject_gpu_lost();
    s.until_rebuilt_and_shown(&mut client);
    s.until(
        &mut client,
        "the host has the new device's frame",
        |s, _| s.buffer_commits().len() > commits,
    );

    assert_eq!(s.devices(), 1);
    assert_eq!(
        s.app.runtime.renderer_mut().gpu().epoch(),
        koke_gpu::DeviceEpoch::FIRST.next()
    );
    drop(client);
    s.end();
}

/// B16 with a drawn window (z2-rebuild plan 4.2, 4.7): the window's current buffer, which
/// the lost device sampled and Smithay keeps a texture of, does not keep the lost device
/// (one device after the rebuild); the new device imports it again, which prunes the lost
/// renderer's context (one context for the surface), and the rebuild does not release it.
#[test]
fn a_window_drawn_by_the_lost_device_is_drawn_again_by_the_next_one() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200"]);
    let (mut client, toplevel) = s.submit_a_frame_in_flight();
    let current = client.shm_buffer(toplevel).expect("the drawn buffer");
    assert_eq!(s.app.runtime.state().renderer_contexts_per_surface(), [1]);

    s.app.inject_gpu_lost();
    s.until_rebuilt_and_shown(&mut client);

    assert_eq!(s.devices(), 1);
    assert_eq!(
        s.app.runtime.state().renderer_contexts_per_surface(),
        [1],
        "the lost renderer's context is pruned at the import"
    );
    assert!(!client.is_released(current), "the surface shows it");
    drop(client);
    s.end();
}

/// B16 (R1): a frame of the lost device still holds the window's buffer when a new buffer
/// replaces it and the loss is injected. The replaced buffer, held only by that frame, is
/// released at the rebuild, once the quiesce waited for the frame; the current buffer is not
/// released by the rebuild nor by the new device's frame that samples it, only once the
/// surface replaces it and that frame completes. The window gets no configure from the
/// rebuild (user decision Q2): its buffer is imported again as it is.
#[test]
fn a_frame_in_flight_at_an_injected_loss_keeps_the_current_buffer_unreleased() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--nested-size", "320x200", "--debug-gpu-delay", "40"]);
    let (mut client, toplevel) = s.submit_a_frame_in_flight();
    let replaced = client.shm_buffer(toplevel).expect("the drawn buffer");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a new buffer replaces the drawn one");
    let current = client.shm_buffer(toplevel).expect("the current buffer");
    let configures = client.configures(toplevel).len();

    s.app.inject_gpu_lost();
    assert!(
        !client.is_released(replaced),
        "the frame of the lost device reads it"
    );
    s.until(&mut client, "the replaced buffer is released", |s, c| {
        c.is_released(replaced) || s.app.stop.is_stopping()
    });

    assert_eq!(s.app.recovery.rebuilds(), 1, "released by the rebuild");
    assert!(!client.is_released(current), "the surface shows it");
    s.until_rebuilt_and_shown(&mut client);
    s.wait_for_the_gpu();
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    assert!(
        !client.is_released(current),
        "the new device's frame sampled it, and the surface still shows it"
    );
    assert_eq!(
        client.configures(toplevel).len(),
        configures,
        "no configure after the rebuild (z2-rebuild plan Q2)"
    );

    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("another buffer replaces it");
    let shown = s.host.commits().iter().rposition(|c| c.buffer.is_some());
    if let Some(shown) = shown {
        s.host.script(HostScript::ReleaseCommitted(shown));
    }
    s.host.script(HostScript::FrameDone);
    s.until(
        &mut client,
        "the replaced current buffer is released",
        |_, c| c.is_released(current),
    );
    assert_eq!(s.devices(), 1);
    s.end();
}
