// SPDX-License-Identifier: GPL-3.0-or-later
//! How many casts run at once, and what their buffers take together (`screencast::limits`).

use koke_dbus::mutter::NoticeLog;

use super::*;
use crate::app::screencast::limits::{MEMORY, MOST};

/// The most a cast's frames are here: 256 MiB of buffers.
const LARGE: VideoFormat = VideoFormat {
    width: 4096,
    height: 4096,
    ..FORMAT
};

struct Casts {
    fixture: Fixture,
    streams: FakeCastStreams,
    notices: NoticeLog,
}

impl Casts {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let streams = FakeCastStreams::default();
        let (handle, notices) = MutterHandle::recording();
        fixture.state_mut().link_portal(handle);
        fixture.state_mut().serve_casts(Box::new(streams.clone()));
        Self {
            fixture,
            streams,
            notices,
        }
    }

    /// The cast `id` of the monitor starts: its stream, unless it is refused.
    fn start(&mut self, id: u64) -> Option<FakeStream> {
        let before = self.streams.opened().len();
        let (answer, reply) = Reply::channel();
        let source = monitor("fixture-1");
        let state = self.fixture.state_mut();
        state.start_cast(request(id, source), answer);
        let stream = self.streams.opened().get(before).cloned();
        assert!(stream.is_some() || reply.wait_blocking(LONG) == Err(ReplyError::Dropped));
        stream
    }

    fn stop(&mut self, id: u64) {
        self.fixture.state_mut().stop_cast(CastId::from_raw(id));
    }

    /// The consumer of `stream` takes `format`, before any buffer is made for it.
    fn take(&mut self, stream: &FakeStream, format: VideoFormat) {
        stream.lose_format();
        stream.negotiate(format, 0);
        assert!(self.fixture.state_mut().dispatch_casts());
    }
}

#[test]
fn so_many_casts_run_at_once() {
    let mut casts = Casts::new();
    let most = MOST as u64;
    for id in 0..most {
        assert!(casts.start(id).is_some(), "{id}");
    }
    assert!(casts.start(most).is_none(), "one more");
    casts.stop(3);
    assert!(casts.start(most + 1).is_some(), "room again");
    let running = casts.fixture.census().count(SCREENCAST_CASTS);
    assert_eq!(running, most);
}

/// The cast whose consumer takes more than is left ends, and no other; what a cast took is
/// there again once it ended, or takes less.
#[test]
fn the_casts_buffers_take_so_much_together() {
    let mut casts = Casts::new();
    let fit = MEMORY / (4096 * 4096 * 4 * 4);
    let streams: Vec<_> = (0..fit).map(|id| casts.start(id).expect("room")).collect();
    for stream in &streams {
        casts.take(stream, LARGE);
    }
    // The same again is not twice as much.
    casts.take(&streams[0], LARGE);
    assert_eq!(casts.notices.casts_closed(), []);

    let small = casts.start(100).expect("it takes nothing yet");
    casts.take(&small, FORMAT);
    assert_eq!(casts.notices.casts_closed(), [CastId::from_raw(100)]);
    assert!(small.dropped());
    assert!(streams.iter().all(|stream| !stream.dropped()));

    casts.stop(0);
    let next = casts.start(101).expect("room");
    casts.take(&next, FORMAT);
    casts.take(&streams[1], FORMAT);
    let other = casts.start(102).expect("room");
    casts.take(&other, LARGE);
    assert_eq!(casts.notices.casts_closed(), []);
}

/// Of the formats taken at once, the one there is no room left for ends its cast, whichever
/// started first; one that is told again takes nothing more.
#[test]
fn of_casts_that_take_at_once_the_one_that_takes_too_much_ends() {
    for told_again in [false, true] {
        let mut casts = Casts::new();
        for id in 0..3 {
            let stream = casts.start(id).expect("room");
            casts.take(&stream, LARGE);
        }
        let small = casts.start(3).expect("room");
        let large = casts.start(4).expect("room");
        if told_again {
            casts.take(&small, FORMAT);
        }
        small.negotiate(FORMAT, 0);
        large.negotiate(LARGE, 0);
        assert!(casts.fixture.state_mut().dispatch_casts());
        let closed = casts.notices.casts_closed();
        assert_eq!(closed, [CastId::from_raw(4)], "told again: {told_again}");
        assert!(large.dropped() && !small.dropped());
    }
}
