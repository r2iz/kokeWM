// SPDX-License-Identifier: GPL-3.0-or-later
//! The cast of a virtual monitor in the TTY loop (ADR-051): its output comes and goes beside
//! the screens, draws while another VT has them and goes on after a lost device, and nothing
//! of it reaches the KMS device.

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};
use koke_gpu::testing::inject_loss_at_submission;
use koke_pipewire::{Memory, VideoFormat, XRGB8888};

use super::{GpuSlot, MAX_ITERATIONS, Session};
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream};
use crate::testkit::tty_journal::TtyEntry;

const NAME: &str = "VIRTUAL-1";
const SIZE: (u32, u32) = (640, 480);
/// The frames in a row that must be right.
const RUN: usize = 3;

fn virtual_outputs(s: &Session) -> usize {
    let outputs = s.app.runtime.state().outputs.iter();
    outputs.filter(|(_, entry)| entry.is_virtual).count()
}

/// The virtual output's own frame finds the device lost, and the `n`-th rebuild follows.
fn loses_the_device(s: &mut Session, client: &mut TestClient, toplevel: ClientToplevel, n: u64) {
    inject_loss_at_submission(s.app.runtime.renderer_mut().gpu(), 1);
    client.redraw(toplevel, [0, 0, 1, 1]).expect("a commit");
    s.until(client, "the device is rebuilt", |s, _| {
        s.app.recovery.rebuilds() >= n || s.app.stop.is_stopping()
    });
    let stopped = s.app.stop.is_stopping();
    assert!(!stopped, "the session ended: {:?}", s.app.stop.reason());
}

/// The consumer gets frames, [`RUN`] of them in a row with the window `toplevel` in them, or
/// black ones, as `lit` says; the window draws all the while.
fn gets(
    s: &mut Session,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    stream: &FakeStream,
    lit: bool,
    what: &str,
) {
    let mut run = 0;
    for _ in 0..MAX_ITERATIONS {
        client.redraw(toplevel, [0, 0, 1, 1]).expect("a commit");
        s.app.runtime.state_mut().dispatch_casts();
        for frame in stream.take_queued() {
            let pixels = stream.pixels(frame.buffer).expect("a memfd");
            let mut pixels = pixels.as_chunks::<4>().0.iter();
            let right = pixels.any(|p| p[..3] != [0; 3]) == lit;
            run = if right { run + 1 } else { 0 };
        }
        stream.consume();
        if run >= RUN {
            return;
        }
        s.iterate(Some(client));
    }
    panic!("{what}: {run} frames in a row within {MAX_ITERATIONS} iterations");
}

/// A virtual monitor is shared, with nothing on it yet; `client` draws the window `toplevel`.
fn share(
    s: &mut Session,
    client: &mut TestClient,
    toplevel: ClientToplevel,
) -> (CastId, FakeStream) {
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    state.allow_virtual_monitors(true);
    let id = CastId::from_raw(1);
    let (answer, _reply) = Reply::channel();
    let request = CastRequest {
        id,
        source: CastSource::Virtual,
        cursor: CursorMode::Hidden,
    };
    state.start_cast(request, answer);
    let stream = streams.opened()[0].clone();
    stream.ready(1);
    let format = VideoFormat {
        fourcc: XRGB8888,
        width: SIZE.0,
        height: SIZE.1,
        max_fps: (60, 1),
        memory: Memory::Memfd,
    };
    stream.negotiate(format, 4);
    gets(s, client, toplevel, &stream, false, "with nothing on it");
    assert_eq!((virtual_outputs(s), s.app.heads.ids().len()), (1, 1));
    (id, stream)
}

#[test]
fn a_virtual_monitor_goes_on_while_another_vt_has_the_screens() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    let window = s.app.runtime.state().windows().focus().expect("a window");
    let on_screen = s.app.runtime.state().windows().output_of(window);
    let (id, stream) = share(&mut s, &mut client, toplevel);

    let state = s.app.runtime.state_mut();
    state.send_window(window, None, Some(NAME)).expect("sent");
    gets(&mut s, &mut client, toplevel, &stream, true, "the window");

    s.settle(&mut client);
    s.journal.take();
    s.pause();
    gets(
        &mut s,
        &mut client,
        toplevel,
        &stream,
        true,
        "with the VT away",
    );
    loses_the_device(&mut s, &mut client, toplevel, 1);
    gets(
        &mut s,
        &mut client,
        toplevel,
        &stream,
        true,
        "after a loss with the VT away",
    );
    assert_eq!(s.journal.take(), [TtyEntry::KmsPause], "no KMS call");
    s.resume_until_flipped(&mut client);
    gets(
        &mut s,
        &mut client,
        toplevel,
        &stream,
        true,
        "back on the VT",
    );
    loses_the_device(&mut s, &mut client, toplevel, 2);
    gets(
        &mut s,
        &mut client,
        toplevel,
        &stream,
        true,
        "after a loss on the VT",
    );

    s.app.runtime.state_mut().stop_cast(id);
    s.until(&mut client, "the virtual output is gone", |s, _| {
        virtual_outputs(s) == 0
    });
    let back = s.app.runtime.state().windows().output_of(window);
    assert_eq!(back, on_screen, "the window is on the screen again");
    s.settle(&mut client);
    s.end();
}

/// The one screen is off, for the idleness or a sleep, and KMS never powers its output on again. The
/// virtual monitor goes on all the while, and is no screen the user sees: beside it, the other is
/// asked again and then made anew.
#[test]
fn a_virtual_monitor_goes_on_while_the_screen_is_off() {
    let _slot = GpuSlot::acquire();
    for sleeps in [false, true] {
        let mut s = Session::start(&[]);
        s.first_frame();
        let mut client = s.connect();
        let toplevel = s.map_window(&mut client);
        let window = s.app.runtime.state().windows().focus().expect("a window");
        let (_, stream) = share(&mut s, &mut client, toplevel);
        let state = s.app.runtime.state_mut();
        state.send_window(window, None, Some(NAME)).expect("sent");
        let mut goes_on = |s: &mut Session, what| {
            let what = format!("{what}, sleeps: {sleeps}");
            gets(s, &mut client, toplevel, &stream, true, &what);
        };
        goes_on(&mut s, "the window");
        let made = s.app.runtime.state().windows().output_of(window);

        if sleeps {
            s.every_head_to_sleep();
        } else {
            s.app.runtime.state_mut().dpms_idle();
            s.until_app("the screen is off", |s| s.heads_on().is_empty());
        }
        s.journal.take();
        goes_on(&mut s, "in the dark");
        assert_eq!(s.journal.take(), [], "no KMS call, sleeps: {sleeps}");

        let screen = s.app.heads.ids()[0];
        s.chain_of(screen).fail_next_resumes(u32::MAX);
        if sleeps {
            s.app.runtime.state_mut().resumed_from_sleep();
        } else {
            s.app.runtime.state_mut().user_activity();
        }
        s.iterate(None);
        assert_eq!(s.heads_on(), [], "refused, sleeps: {sleeps}");
        goes_on(&mut s, "as KMS refuses");
        s.until_app("the screen is lit", |s| s.heads_on() == [screen]);
        goes_on(&mut s, "beside the screen");
        let windows = s.app.runtime.state().windows();
        assert_eq!(windows.output_of(window), made, "sleeps: {sleeps}");
        s.end();
    }
}
