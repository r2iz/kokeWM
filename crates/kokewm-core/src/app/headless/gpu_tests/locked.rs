// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's captures under a lock on the GPU (ADR-010 decision 20): every pixel of what
//! they give out is opaque black, in the buffers that held the window before too, and the
//! window is back once unlocked though its client did nothing.

use koke_dbus::Reply;
use koke_dbus::mutter::{CastId, CastRequest, CastSource, CursorMode};
use koke_gpu::testing::GpuTestEnv;
use koke_pipewire::{Memory, VideoFormat, XRGB8888};

use super::shares::frame_sized;
use super::{MAX_ITERATIONS, Session, WINDOW, capture_first_toplevel, white_and_clear};
use crate::testkit::client::TestClient;
use crate::testkit::fake_cast_stream::{FakeCastStreams, FakeStream};

/// The pixels of [`WINDOW`].
const PIXELS: usize = (WINDOW.0 * WINDOW.1) as usize;

/// How many of an ARGB8888 capture's `pixels` are opaque black.
fn black(pixels: &[u8]) -> usize {
    let opaque_black = [0, 0, 0, 255];
    pixels.chunks(4).filter(|p| **p == opaque_black).count()
}

/// `client` locks the session, and every output shows the lock.
pub(super) fn lock(s: &mut Session, client: &mut TestClient) {
    client.lock_session().expect("a lock");
    s.until(client, "the session is locked", |_, c| c.is_locked());
}

pub(super) fn unlock(s: &mut Session, client: &mut TestClient) {
    client.unlock_session().expect("an unlock");
    s.until(client, "the session is unlocked", |s, _| {
        !s.app.runtime.state().session_locked()
    });
}

/// An image-copy capture of a toplevel: the window, black under the lock (told as damage
/// over the whole buffer), the window again.
#[test]
fn a_toplevel_capture_is_black_while_the_session_is_locked() {
    let env = GpuTestEnv::new("a_toplevel_capture_is_black_while_the_session_is_locked");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let capture = capture_first_toplevel(&mut s, &mut client);
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, WINDOW);
    assert_eq!(white_and_clear(&pixels), (PIXELS, 0));

    lock(&mut s, &mut client);
    let (pixels, damage) = frame_sized(&mut s, &mut client, capture, WINDOW);
    assert_eq!(black(&pixels), PIXELS);
    assert_eq!(damage, [(0, 0, WINDOW.0, WINDOW.1)]);

    unlock(&mut s, &mut client);
    let (pixels, _) = frame_sized(&mut s, &mut client, capture, WINDOW);
    assert_eq!(white_and_clear(&pixels), (PIXELS, 0));
    drop(client);
    s.end();
    env.finish();
}

/// The pixels of a frame in each of the `count` buffers of `stream`, whose consumer holds each
/// until all have one.
fn frame_of_each_buffer(
    s: &mut Session,
    client: &mut TestClient,
    stream: &FakeStream,
    count: usize,
) -> Vec<Vec<u8>> {
    stream.consume();
    let mut frames = Vec::new();
    for _ in 0..MAX_ITERATIONS {
        let state = s.app.runtime.state_mut();
        // A frame for the changes, not for the resend's timer.
        state.capture_changed();
        state.dispatch_casts();
        let queued = stream.take_queued().into_iter();
        frames.extend(queued.map(|frame| stream.pixels(frame.buffer).expect("the buffer")));
        if frames.len() == count {
            return frames;
        }
        s.iterate(Some(client));
    }
    panic!("{} frames within {MAX_ITERATIONS} iterations", frames.len());
}

/// A cast of a window: its four buffers all hold the window when the session locks, and each
/// comes back black, no pixel of the window left in it.
#[test]
fn a_window_casts_buffers_are_black_while_the_session_is_locked() {
    const BUFFERS: usize = 4;

    let env = GpuTestEnv::new("a_window_casts_buffers_are_black_while_the_session_is_locked");
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    s.map_white_window(&mut client);
    let streams = FakeCastStreams::default();
    let state = s.app.runtime.state_mut();
    state.serve_casts(Box::new(streams.clone()));
    let (answer, _reply) = Reply::channel();
    let window = state.portal_windows()[0].id;
    let id = CastId::from_raw(1);
    state.start_cast(
        CastRequest {
            id,
            source: CastSource::Window { id: window },
            cursor: CursorMode::Hidden,
        },
        answer,
    );
    let stream = streams.opened()[0].clone();
    stream.ready(1);
    stream.negotiate(
        VideoFormat {
            fourcc: XRGB8888,
            width: WINDOW.0.unsigned_abs(),
            height: WINDOW.1.unsigned_abs(),
            max_fps: (60, 1),
            memory: Memory::Memfd,
        },
        BUFFERS,
    );
    let mut round = |s: &mut Session| frame_of_each_buffer(s, &mut client, &stream, BUFFERS);
    let color = |pixels: &[u8], of: u8| pixels.chunks(4).filter(|p| p[..3] == [of; 3]).count();
    for pixels in round(&mut s) {
        assert_eq!(color(&pixels, 255), PIXELS, "the window");
    }
    let mut locker = s.connect();
    lock(&mut s, &mut locker);
    for pixels in round(&mut s) {
        assert_eq!(color(&pixels, 0), PIXELS, "black");
    }
    unlock(&mut s, &mut locker);
    for pixels in round(&mut s) {
        assert_eq!(color(&pixels, 255), PIXELS, "the window again");
    }
    s.app.runtime.state_mut().stop_cast(id);
    drop((client, locker));
    s.end();
    env.finish();
}
