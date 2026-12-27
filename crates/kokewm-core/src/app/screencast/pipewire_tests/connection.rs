// SPDX-License-Identifier: GPL-3.0-or-later
//! The casts' connection on a private PipeWire: an object let go of while the daemon removes
//! it breaks nothing, though the daemon answers it with an error; a daemon that leaves does,
//! and the next cast is on the one that came after it.

use koke_pipewire::StreamError;
use koke_pipewire::testing::remove_global;

use super::*;
use crate::app::screencast::stream::{CastStream, CastStreams};
use crate::testkit::log_capture::{self, CapturedLog};

const ROUNDS: usize = 10;

fn offer() -> StreamOffer {
    StreamOffer {
        width: 64,
        height: 64,
        sizes: None,
        max_fps: 60,
        formats: vec![FormatOffer {
            fourcc: XRGB8888,
            modifiers: Vec::new(),
        }],
        cursor: false,
    }
}

/// Where the daemon of a test is, and how its clients are set up.
struct Daemon {
    remote: PipeWireRemote,
    config: ClientConfig,
}

impl Daemon {
    fn of(sandbox: &Sandbox, pipewire: &PrivatePipeWire) -> Self {
        Self {
            remote: PipeWireRemote::new(sandbox.pipewire_remote()).unwrap(),
            config: client_config(pipewire),
        }
    }

    fn connect(&self) -> PipeWire {
        PipeWire::connect(&self.remote, &self.config).expect("a connection")
    }

    fn streams(&self) -> PipeWireStreams {
        PipeWireStreams::new(self.remote.clone(), self.config.clone())
    }
}

/// A stream of `PipeWireStreams` that frames flow in, and its consumer.
struct Share {
    // Dropped before the connection it is on.
    reader: Reader,
    reader_pw: PipeWire,
    stream: Box<dyn CastStream>,
    node: u32,
    free: Vec<BufferId>,
}

impl Share {
    fn open(streams: &mut PipeWireStreams, daemon: &Daemon) -> Self {
        let allocator = Box::new(crate::app::screencast::allocator::CastAllocator::new(None));
        let stream = streams
            .open("kokewm-test-connection", offer(), allocator)
            .expect("a stream");
        let reader_pw = daemon.connect();
        let reader =
            Reader::new(&reader_pw, "kokewm-test-reader", &offer(), false).expect("a reader");
        let mut share = Self {
            reader,
            reader_pw,
            stream,
            node: u32::MAX,
            free: Vec::new(),
        };
        share.until(streams, "its nodes are placed", |share| {
            share.node != u32::MAX && share.reader.node().is_some()
        });
        share.reader.link(share.node).expect("a link");
        share.until(streams, "it streams", |share| share.reader.streaming());
        share
    }

    /// Its stream takes in what it was told, and queues a frame if it can.
    fn feed(&mut self) {
        for event in self.stream.events() {
            match event {
                StreamEvent::Ready { node } => self.node = node,
                StreamEvent::Free(id) => self.free.push(id),
                StreamEvent::Removed(id) => self.free.retain(|f| *f != id),
                StreamEvent::Ended(why) => panic!("the stream ended: {why}"),
                _ => {}
            }
        }
        if self.reader.streaming() {
            match self.free.pop() {
                Some(id) => {
                    let queued = self.stream.queue(id, &FrameMeta::default());
                    queued.expect("queued");
                }
                None => self.stream.recycle(),
            }
        }
    }

    #[track_caller]
    fn until(
        &mut self,
        streams: &mut PipeWireStreams,
        what: &str,
        mut is: impl FnMut(&Self) -> bool,
    ) {
        for _ in 0..TIMEOUT.as_millis() {
            if is(self) {
                return;
            }
            streams.dispatch().expect("the connection holds");
            self.feed();
            self.reader_pw.dispatch().expect("the reader's connection");
            thread::sleep(Duration::from_millis(1));
        }
        panic!("not yet: {what}");
    }

    /// Its consumer gets `frames` more.
    #[track_caller]
    fn flows(&mut self, streams: &mut PipeWireStreams, frames: usize) {
        self.reader.take_frames();
        let mut got = 0;
        self.until(streams, "frames flow", |share| {
            got += share.reader.take_frames().len();
            got >= frames
        });
    }
}

/// How often the daemon said that something let go of was gone already.
fn crossed(log: &CapturedLog) -> usize {
    (log.at_or_above(tracing::Level::TRACE).iter())
        .filter(|e| e.target.starts_with("koke_pipewire"))
        .filter(|e| e.field("id") == Some("0") && e.field("res") == Some("-2"))
        .count()
}

/// The daemon removes one cast's node just as the cast is let go of: the other cast, on the
/// same connection, goes on.
#[test]
fn a_removal_that_crosses_the_daemons_ends_no_other_cast_on_a_private_pipewire() {
    let sandbox = sandbox("p5-crossed");
    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
    let daemon = Daemon::of(&sandbox, &pipewire);
    let mut streams = daemon.streams();
    let mut kept = Share::open(&mut streams, &daemon);
    let ((), log) = log_capture::capture(|| {
        for _ in 0..ROUNDS {
            let gone = Share::open(&mut streams, &daemon);
            // The daemon refuses one that was not told of the node now at that id.
            let remover = daemon.connect();
            remove_global(&remover, gone.node).expect("asked");
            // The casts' connection hears nothing of it yet.
            for _ in 0..TIMEOUT.as_millis() {
                remover.dispatch().expect("the remover's connection");
                gone.reader_pw.dispatch().expect("the reader's connection");
                if !gone.reader.streaming() {
                    break;
                }
                thread::sleep(Duration::from_millis(1));
            }
            assert!(!gone.reader.streaming(), "the daemon removed nothing");
            drop(gone);
            kept.flows(&mut streams, 5);
        }
    });
    assert!(crossed(&log) > 0, "nothing crossed: this shows nothing");
}

/// The daemon leaves: the casts' connection says so, no cast opens while it is away, and one
/// does, on a new connection, once it is back.
#[test]
fn a_daemon_that_leaves_and_comes_back_is_noticed_on_a_private_pipewire() {
    let sandbox = sandbox("p5-restart");
    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
    let daemon = Daemon::of(&sandbox, &pipewire);
    let mut streams = daemon.streams();
    let mut share = Share::open(&mut streams, &daemon);
    assert!(streams.take_watch().is_some());
    assert!(streams.take_watch().is_none(), "it is watched already");
    share.flows(&mut streams, 5);

    drop(pipewire);
    let broke = (0..TIMEOUT.as_millis()).find_map(|_| {
        thread::sleep(Duration::from_millis(1));
        streams.dispatch().err()
    });
    assert!(
        matches!(broke, Some(StreamError::Disconnected(_))),
        "{broke:?}"
    );
    drop(share);
    let allocator = Box::new(crate::app::screencast::allocator::CastAllocator::new(None));
    let refused = streams.open("kokewm-test-connection", offer(), allocator);
    assert!(matches!(refused, Err(StreamError::Connect { .. })));
    assert!(streams.take_watch().is_none(), "there is nothing to watch");

    let socket = sandbox.pipewire_remote();
    assert!(!socket.exists(), "the daemon left {}", socket.display());
    let _pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire again");
    let mut share = Share::open(&mut streams, &daemon);
    assert!(streams.take_watch().is_some(), "the new one is watched");
    share.flows(&mut streams, 5);
}
