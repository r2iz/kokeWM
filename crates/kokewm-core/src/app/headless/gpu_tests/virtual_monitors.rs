// SPDX-License-Identifier: GPL-3.0-or-later
//! The cast of a virtual monitor on the GPU (ADR-051): the output with no monitor comes in the
//! size its consumer took, a window put on it is in the frames pixel for pixel, a hidden one
//! and anything under a lock is black there, and it goes with the cast, its windows back on a
//! monitor and nothing of it left, a lost device or not.

use std::time::Duration;

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};
use koke_geom::{OutputFrame, Point, Rect, Size};
use koke_gpu::testing::GpuTestEnv;
use koke_pipewire::{Memory, VideoFormat, XRGB8888};

use super::hidden::{HIDE_SECRET, SLOW_FADES, configure, map_secret, place};
use super::locked::{lock, unlock};
use super::losses::{expect_back, session, still_census};
use super::{MAX_ITERATIONS, Session, WINDOW};
use crate::app::census_keys::VIRTUAL_OUTPUTS;
use crate::app::clock::pinned::Pin;
use crate::app::ipc::IpcTarget as _;
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream};
use crate::testkit::ledger::Ledger;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

const BUFFERS: usize = 4;
/// The sizes the consumers take.
const SMALL: (i32, i32) = (640, 480);
const WIDE: (i32, i32) = (800, 600);
/// Where windows are put on the virtual output, from its corner.
const WHITE_AT: (i32, i32) = (40, 30);
const SECRET_AT: (i32, i32) = (70, 50);

/// The cast of a virtual monitor and its consumer.
struct Share {
    id: CastId,
    stream: FakeStream,
    size: (i32, i32),
    /// The window that draws the same picture again and again.
    white: ClientToplevel,
    /// A hidden window lies at [`SECRET_AT`], over it.
    covered: bool,
}

impl Share {
    /// The cast `n` starts, on `streams`; its consumer has taken no size yet.
    fn start(s: &mut Session, streams: &FakeCastStreams, n: u64, white: ClientToplevel) -> Self {
        let id = CastId::from_raw(n);
        let (answer, _reply) = Reply::channel();
        let request = CastRequest {
            id,
            source: CastSource::Virtual,
            cursor: CursorMode::Hidden,
        };
        let state = s.app.runtime.state_mut();
        state.allow_virtual_monitors(true);
        state.start_cast(request, answer);
        let stream = streams.opened().last().expect("a stream").clone();
        stream.ready(1);
        Self {
            id,
            stream,
            size: (0, 0),
            white,
            covered: false,
        }
    }

    /// The consumer takes frames of `size`, in new buffers.
    fn take(&mut self, s: &mut Session, size: (i32, i32)) {
        self.size = size;
        self.stream.lose_format();
        self.stream.remove_buffers();
        // The frames in the former ones went with them.
        self.stream.take_queued();
        let format = VideoFormat {
            fourcc: XRGB8888,
            width: size.0.unsigned_abs(),
            height: size.1.unsigned_abs(),
            max_fps: (60, 1),
            memory: Memory::Memfd,
        };
        self.stream.negotiate(format, BUFFERS);
        s.app.runtime.state_mut().dispatch_casts();
    }

    /// The next `count` frames, each the white window at `at` alone (black without one).
    fn shows(
        &self,
        s: &mut Session,
        client: &mut TestClient,
        at: Option<(i32, i32)>,
        count: usize,
        what: &str,
    ) {
        self.stream.consume();
        let mut frames = 0;
        for _ in 0..MAX_ITERATIONS {
            let all = [0, 0, WINDOW.0, WINDOW.1];
            client.redraw(self.white, all).expect("a commit");
            s.app.runtime.state_mut().dispatch_casts();
            for frame in self.stream.take_queued() {
                let pixels = self.stream.pixels(frame.buffer).expect("a memfd");
                self.assert_picture(&pixels, at, what);
                frames += 1;
            }
            if frames >= count {
                return;
            }
            s.iterate(Some(client));
        }
        panic!("{what}: {frames} frames within {MAX_ITERATIONS} iterations");
    }

    /// PipeWire's end of an iteration: the consumer gives back the frames it got. Returns how
    /// many those were.
    fn serve(&self, s: &mut Session) -> usize {
        let frames = self.stream.take_queued().len();
        self.stream.consume();
        s.app.runtime.state_mut().dispatch_casts();
        frames
    }

    /// The loop alone gets the consumer a frame.
    fn gets_one(&self, s: &mut Session, client: &mut TestClient, what: &str) {
        for _ in 0..MAX_ITERATIONS {
            s.iterate(Some(client));
            if self.serve(s) > 0 {
                return;
            }
        }
        panic!("{what}: no frame within {MAX_ITERATIONS} iterations");
    }

    fn assert_picture(&self, pixels: &[u8], at: Option<(i32, i32)>, what: &str) {
        let (width, height) = self.size;
        assert_eq!(pixels.len(), (width * height * 4) as usize, "{what}");
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let i = i32::try_from(i).expect("a small picture");
            let (x, y) = (i % width, i / width);
            let white = at.is_some_and(|(l, t)| {
                let secret = self.covered
                    && (SECRET_AT.0..SECRET_AT.0 + WINDOW.0).contains(&x)
                    && (SECRET_AT.1..SECRET_AT.1 + WINDOW.1).contains(&y);
                (l..l + WINDOW.0).contains(&x) && (t..t + WINDOW.1).contains(&y) && !secret
            });
            let color = if white { 255 } else { 0 };
            assert_eq!(pixel[..3], [color; 3], "{what}: ({x}, {y})");
        }
    }

    fn stop(self, s: &mut Session, client: &mut TestClient) {
        s.app.runtime.state_mut().stop_cast(self.id);
        s.until(client, "the virtual output is gone", |s, _| {
            virtual_output(s).is_none() && s.settled()
        });
        assert!(self.stream.dropped());
    }
}

fn virtual_output(s: &Session) -> Option<(OutputId, OutputFrame)> {
    let mut outputs = s.app.runtime.state().outputs.iter();
    let (id, entry) = outputs.find(|(_, entry)| entry.is_virtual)?;
    Some((id, entry.frame))
}

/// The name of the virtual output.
fn name(s: &Session) -> String {
    let mut outputs = s.app.runtime.state().outputs.iter();
    let output = outputs.find(|(_, entry)| entry.is_virtual);
    output
        .expect("a virtual output")
        .1
        .identity
        .connector
        .clone()
}

/// The virtual output, once it shows `size`.
fn comes(s: &mut Session, client: &mut TestClient, size: (i32, i32)) -> (OutputId, OutputFrame) {
    s.until(client, "the virtual output has the size", |s, _| {
        virtual_output(s).is_some_and(|(_, frame)| {
            let mode = frame.mode_size();
            (mode.w(), mode.h()) == size
        })
    });
    virtual_output(s).expect("a virtual output")
}

/// Window `id` is sent to the virtual output, as `kokectl toplevel send` does, and put `at`
/// from its corner.
fn put(s: &mut Session, client: &mut TestClient, id: WindowId, at: (i32, i32)) {
    let (output, frame) = virtual_output(s).expect("a virtual output");
    let name = name(s);
    let state = s.app.runtime.state_mut();
    state.send_window(id, None, Some(&name)).expect("sent");
    s.until(client, "the window is there", |s, _| {
        s.app.runtime.state().windows().output_of(id) == Some(output)
    });
    let corner = frame.origin();
    let at = Point::new(f64::from(corner.x() + at.0), f64::from(corner.y() + at.1));
    let size = Size::new(f64::from(WINDOW.0), f64::from(WINDOW.1)).expect("a size");
    let rect = Rect::new(at, size).expect("a rect");
    let state = s.app.runtime.state_mut();
    state.apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    s.until(client, "it is placed", |s, _| {
        !s.app.runtime.state().redraw_pending() && s.settled()
    });
}

/// The frames of the outputs that have a monitor.
fn monitors(s: &Session) -> Vec<(OutputId, OutputFrame)> {
    let outputs = s.app.runtime.state().outputs.monitors();
    outputs.map(|(id, entry)| (id, entry.frame)).collect()
}

#[test]
fn a_window_on_a_virtual_monitor_is_in_its_cast_and_comes_back_at_its_end() {
    let env = GpuTestEnv::new("a_window_on_a_virtual_monitor_is_in_its_cast_and_comes_back");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, HIDE_SECRET);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let white = place(&mut s, &mut client, (10, 10));
    map_secret(&mut s, &mut client, (100, 100));
    let secret = s.app.runtime.state().windows().focus().expect("a window");
    let before = monitors(&s);
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));

    let mut share = Share::start(&mut s, &streams, 1, toplevel);
    let offered = share.stream.offers()[0].sizes.expect("a range of sizes");
    assert_eq!((offered.least, offered.most), ((640, 480), (4096, 4096)));
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    assert!(virtual_output(&s).is_none(), "nobody took a size");

    share.take(&mut s, SMALL);
    let (output, frame) = comes(&mut s, &mut client, SMALL);
    share.shows(&mut s, &mut client, None, 1, "with nothing on it");
    assert_eq!(monitors(&s), before, "no monitor moved");
    let clear = |(_, m): &(_, OutputFrame)| m.logical_rect().right() + 4096 < frame.origin().x();
    assert!(before.iter().all(clear), "{frame:?}");

    put(&mut s, &mut client, white, WHITE_AT);
    put(&mut s, &mut client, secret, SECRET_AT);
    share.covered = true;
    assert_eq!(client.last_entered_output_name(toplevel), Some(name(&s)));
    share.stream.take_queued();
    share.shows(&mut s, &mut client, Some(WHITE_AT), BUFFERS, "the window");

    let mut locker = s.connect();
    lock(&mut s, &mut locker);
    share.stream.take_queued();
    share.shows(&mut s, &mut client, None, 2, "locked");
    unlock(&mut s, &mut locker);
    share.stream.take_queued();
    share.shows(&mut s, &mut client, Some(WHITE_AT), BUFFERS, "unlocked");

    // The consumer takes another size: the same output shows it.
    share.take(&mut s, WIDE);
    assert_eq!(comes(&mut s, &mut client, WIDE).0, output);
    put(&mut s, &mut client, white, WHITE_AT);
    put(&mut s, &mut client, secret, SECRET_AT);
    share.stream.take_queued();
    share.shows(
        &mut s,
        &mut client,
        Some(WHITE_AT),
        BUFFERS,
        "in another size",
    );

    share.stop(&mut s, &mut client);
    assert_eq!(monitors(&s), before);
    for id in [white, secret] {
        let state = s.app.runtime.state();
        let on = state.windows().output_of(id).expect("an output");
        assert!(before.iter().any(|(monitor, _)| *monitor == on), "{id:?}");
    }
    let named = client
        .last_entered_output_name(toplevel)
        .expect("an output");
    assert!(named.starts_with("HEADLESS-"), "{named}");
    let census = s.app.runtime.state().census().snapshot();
    assert_eq!(census.count(VIRTUAL_OUTPUTS), 0);
    drop((client, locker));
    s.end();
    env.finish();
}

/// A window of a monitor that hangs far over its edge, to where the virtual output lies, is in
/// none of the cast's frames.
#[test]
fn a_window_that_reaches_a_virtual_monitor_is_not_in_its_cast() {
    let env = GpuTestEnv::new("a_window_that_reaches_a_virtual_monitor_is_not_in_its_cast");
    let (mut s, mut client) = session(&env);
    let toplevel = s.map_white_window(&mut client);
    let wide = place(&mut s, &mut client, (10, 10));
    let (width, height) = (7680, SMALL.1);
    client
        .attach_shm(toplevel, ShmContents::White { width, height })
        .expect("a buffer");
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    let mut share = Share::start(&mut s, &streams, 1, toplevel);
    share.take(&mut s, SMALL);
    let (_, frame) = comes(&mut s, &mut client, SMALL);
    let covered = |s: &Session| {
        let rect = s.app.runtime.state().windows().rect(wide).expect("a rect");
        rect.intersects(&frame.logical_rect().to_f64())
    };
    let what = "the window lies over the output";
    s.until(&mut client, what, |s, _| covered(s));
    share.stream.take_queued();
    share.shows(&mut s, &mut client, None, 2, "with the window over it");
    share.stop(&mut s, &mut client);
    drop(client);
    s.end();
    env.finish();
}

/// A window that fades out on the virtual output is in the cast until a rule hides it, and in
/// no frame after.
#[test]
fn a_rule_saved_as_a_window_fades_out_hides_it_in_a_virtual_monitors_cast() {
    let env = GpuTestEnv::new("a_rule_saved_as_a_window_fades_out_hides_it_in_its_cast");
    let dir = tempfile::tempdir().expect("a directory");
    let mut s = Session::start(&env, &[]);
    configure(&mut s, &dir, SLOW_FADES);
    let mut client = s.connect();
    let toplevel = map_secret(&mut s, &mut client, (10, 10));
    let secret = s.app.runtime.state().windows().focus().expect("a window");
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    let mut share = Share::start(&mut s, &streams, 1, toplevel);
    share.take(&mut s, SMALL);
    comes(&mut s, &mut client, SMALL);
    put(&mut s, &mut client, secret, SECRET_AT);
    s.app.runtime.state_mut().animate_as_configured();
    client.destroy_toplevel(toplevel).expect("it goes");

    let mut next = |s: &mut Session, what: &str| {
        for _ in 0..MAX_ITERATIONS {
            s.app.runtime.state_mut().dispatch_casts();
            let frame = share.stream.take_queued().pop();
            share.stream.consume();
            if let Some(frame) = frame {
                return share.stream.pixels(frame.buffer).expect("a memfd");
            }
            s.iterate(Some(&mut client));
        }
        panic!("{what}: no frame within {MAX_ITERATIONS} iterations");
    };
    let middle = (SECRET_AT.1 + WINDOW.1 / 2) * SMALL.0 + SECRET_AT.0 + WINDOW.0 / 2;
    let middle = (middle * 4) as usize;
    let fades = (0..MAX_ITERATIONS).any(|_| {
        let shown = next(&mut s, "the ghost")[middle];
        (1..255).contains(&shown)
    });
    assert!(fades, "the ghost is not in the cast");

    configure(&mut s, &dir, &[SLOW_FADES, HIDE_SECRET].concat());
    share.stream.take_queued();
    share.stream.consume();
    for n in 0..2 * BUFFERS {
        let pixels = next(&mut s, "the ghost, hidden");
        share.assert_picture(&pixels, None, &format!("frame {n} after the rule"));
    }
    assert_eq!(
        s.app.runtime.state().fx_under_way().ghosts,
        1,
        "it fades on"
    );
    share.stop(&mut s, &mut client);
    drop(client);
    s.end();
    env.finish();
}

/// Nothing but the loop drives the output here: its first picture and that of a window's change
/// come, and in between nothing is drawn and no timer runs for it.
#[test]
fn a_virtual_monitor_draws_changes_alone() {
    let env = GpuTestEnv::new("a_virtual_monitor_draws_changes_alone");
    let (mut s, mut client) = session(&env);
    let toplevel = s.map_white_window(&mut client);
    let white = place(&mut s, &mut client, (10, 10));
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    let mut share = Share::start(&mut s, &streams, 1, toplevel);
    share.take(&mut s, SMALL);
    share.gets_one(&mut s, &mut client, "the first picture");

    put(&mut s, &mut client, white, WHITE_AT);
    let rests = |s: &Session| s.app.runtime.virtual_outputs_deadline().is_none();
    s.until(&mut client, "it rests", |s, _| rests(s));
    share.stream.take_queued();
    // Two of the scheduler's resends at most, which give a consumer the same picture again.
    let (mut frames, mut looks, mut busy) = (0, 0, 0);
    let since = s.app.runtime.now();
    while s.app.runtime.now().saturating_duration_since(since) < Duration::from_millis(600) {
        s.iterate(Some(&mut client));
        frames += share.serve(&mut s);
        looks += 1;
        busy += usize::from(!rests(&s));
    }
    assert!(frames <= 2, "{frames} frames of nothing new");
    assert!(busy * 2 < looks, "a timer runs in {busy} of {looks} looks");

    s.until(&mut client, "it rests again", |s, _| rests(s));
    share.serve(&mut s);
    let (width, height) = WINDOW;
    client
        .attach_shm(toplevel, ShmContents::Checker { width, height })
        .expect("a buffer");
    share.gets_one(&mut s, &mut client, "the window's change");
    share.stop(&mut s, &mut client);
    drop(client);
    s.end();
    env.finish();
}

/// Cycles of a cast with a window on its virtual output, `lose` losing the device in the middle
/// of each: the cast goes on over the loss, and the census is back after each.
fn cycles(name: &str, lose: bool, count: usize) {
    let env = GpuTestEnv::new(name);
    let (mut s, mut client) = session(&env);
    let toplevel = s.map_white_window(&mut client);
    let white = place(&mut s, &mut client, (10, 10));
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));

    let mut ledger = None;
    for n in 0..=count {
        let mut share = Share::start(&mut s, &streams, n as u64 + 1, toplevel);
        share.take(&mut s, SMALL);
        comes(&mut s, &mut client, SMALL);
        put(&mut s, &mut client, white, WHITE_AT);
        share.stream.take_queued();
        share.shows(&mut s, &mut client, Some(WHITE_AT), 2, "the window");
        if lose {
            let rebuilds = s.app.recovery.rebuilds();
            s.app.inject_gpu_lost();
            s.until(&mut client, "the device is rebuilt", |s, _| {
                s.app.recovery.rebuilds() > rebuilds || s.app.stop.is_stopping()
            });
            assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
            share.take(&mut s, SMALL);
            share.shows(&mut s, &mut client, Some(WHITE_AT), 2, "after the loss");
        }
        share.stop(&mut s, &mut client);
        // The global goes a while later.
        let later = Duration::from_secs(6);
        let pin = Pin::at(s.app.runtime.now().checked_add(later).expect("a time"));
        s.app.runtime.virtual_outputs_due().expect("the device");
        drop(pin);
        match &ledger {
            None => ledger = Some(Ledger::new(still_census(&mut s, &mut client))),
            Some(ledger) => expect_back(&mut s, &mut client, ledger, n),
        }
    }
    drop(client);
    s.end();
    env.finish();
}

#[test]
fn virtual_monitors_that_come_and_go_leave_nothing() {
    cycles("virtual_monitors_that_come_and_go_leave_nothing", false, 20);
}

#[test]
fn a_virtual_monitor_outlives_a_lost_device() {
    cycles("a_virtual_monitor_outlives_a_lost_device", true, 5);
}
