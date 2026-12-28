// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-051 decision 4 on a private PipeWire: what a cast showed before it was switched, taken
//! back, reaches no consumer after, whenever that pauses and goes on. The frames before are red
//! and those after blue, in their pixels: a buffer drawn again under an old frame's header would
//! show too.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;

use super::*;
use crate::app::screencast::allocator::CastAllocator;

pub(super) const SIDE: u32 = 64;
/// Its first pixel says what a frame shows, whole.
pub(super) const BEFORE: [u8; 4] = [0, 0, 255, 255];
pub(super) const AFTER: [u8; 4] = [255, 0, 0, 255];
/// Every other one without what the test is about, where that has to be shown to matter.
const ROUNDS: usize = 24;

/// A stream and the consumers linked to it, each on a connection of its own.
pub(super) struct Rig {
    // Dropped before the connections they are on.
    pub(super) readers: Vec<Reader>,
    pub(super) stream: VideoStream,
    connection: PipeWire,
    reader_pw: Vec<PipeWire>,
    memory: HashMap<BufferId, std::fs::File>,
    pub(super) free: Vec<BufferId>,
    /// Whether frames flowed, as the stream was told, since [`Self::forget`].
    heard: Vec<bool>,
    /// The stream takes in nothing it is told.
    deaf: bool,
    /// How often the consumers were to negotiate again.
    renegotiated: usize,
    _pipewire: PrivatePipeWire,
    _sandbox: Sandbox,
}

impl Rig {
    /// The consumers take frames.
    pub(super) fn new(test: &str, readers: usize) -> Self {
        let mut rig = Self::linked(test, readers);
        rig.until("they stream", |rig| {
            rig.readers.iter().all(Reader::streaming) && !rig.free.is_empty()
        });
        rig
    }

    /// The consumers are linked, and yet to negotiate.
    fn linked(test: &str, readers: usize) -> Self {
        let sandbox = sandbox(test);
        let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
        let remote = PipeWireRemote::new(sandbox.pipewire_remote()).unwrap();
        let config = client_config(&pipewire);
        let connect = || PipeWire::connect(&remote, &config).expect("a connection");
        let offer = Self::offer();
        let connection = connect();
        let allocator = Box::new(CastAllocator::memfds());
        let stream = connection
            .video_stream("kokewm-test-withdrawn", offer.clone(), allocator)
            .expect("a stream");
        let reader_pw: Vec<_> = (0..readers).map(|_| connect()).collect();
        let readers = (reader_pw.iter())
            .map(|pw| Reader::new(pw, "kokewm-test-reader", &offer, false).expect("a reader"))
            .collect();
        let mut rig = Self {
            readers,
            stream,
            connection,
            reader_pw,
            memory: HashMap::new(),
            free: Vec::new(),
            heard: Vec::new(),
            deaf: false,
            renegotiated: 0,
            _pipewire: pipewire,
            _sandbox: sandbox,
        };
        rig.until("the nodes are placed", |rig| {
            rig.stream.node().is_some() && rig.readers.iter().all(|r| r.node().is_some())
        });
        let node = rig.stream.node().expect("placed");
        rig.until("its port is known", |rig| {
            rig.readers.iter().all(|r| r.knows_port_of(node))
        });
        for reader in &mut rig.readers {
            reader.link(node).expect("a link");
        }
        rig
    }

    /// What the stream offers.
    fn offer() -> StreamOffer {
        StreamOffer {
            width: SIDE,
            height: SIDE,
            sizes: None,
            max_fps: 60,
            formats: vec![FormatOffer {
                fourcc: XRGB8888,
                modifiers: Vec::new(),
            }],
            cursor: false,
        }
    }

    /// The stream takes in what it was told.
    pub(super) fn hear(&mut self) {
        for event in self.stream.events() {
            match event {
                StreamEvent::Added { id, mut memory } => {
                    let fd: OwnedFd = memory.planes.remove(0).fd;
                    self.memory.insert(id, fd.into());
                }
                StreamEvent::Free(id) => self.free.push(id),
                StreamEvent::Removed(id) => {
                    self.free.retain(|f| *f != id);
                    self.memory.remove(&id);
                }
                StreamEvent::FormatLost => {
                    self.renegotiated += 1;
                    self.free.clear();
                }
                StreamEvent::Streaming => self.heard.push(true),
                StreamEvent::Paused => self.heard.push(false),
                StreamEvent::Ended(why) => panic!("the stream ended: {why}"),
                StreamEvent::Ready { .. } | StreamEvent::Format(_) => {}
            }
        }
    }

    fn turn_readers(&mut self) {
        for pw in &self.reader_pw {
            pw.dispatch().expect("the reader's dispatch");
        }
        thread::sleep(Duration::from_millis(1));
    }

    pub(super) fn turn(&mut self) {
        self.connection.dispatch().expect("a dispatch");
        if !self.deaf {
            self.hear();
        }
        self.turn_readers();
    }

    /// The first consumer reads; the second is behind, and does not.
    fn turn_beside_one_behind(&mut self) {
        for _ in 0..4 {
            self.end_a_cycle();
            self.reader_pw[0].dispatch().expect("the reader's dispatch");
            self.hear();
        }
    }

    /// The consumers are behind: the stream's cycles run, and none of them reads.
    pub(super) fn turn_alone(&mut self) {
        for _ in 0..4 {
            self.end_a_cycle();
            self.hear();
        }
    }

    /// The cycle that runs ends, no consumer reading.
    pub(super) fn end_a_cycle(&mut self) {
        for _ in 0..4 {
            self.connection.dispatch().expect("a dispatch");
            thread::sleep(Duration::from_micros(200));
        }
    }

    /// The next frame finds no free buffer.
    pub(super) fn miss(&mut self) {
        self.stream.recycle();
        self.hear();
    }

    #[track_caller]
    pub(super) fn until(&mut self, what: &str, mut is: impl FnMut(&mut Self) -> bool) {
        for _ in 0..TIMEOUT.as_millis() {
            if is(self) {
                return;
            }
            self.turn();
        }
        panic!("not yet: {what}");
    }

    /// A free buffer, if there is one, goes out showing `pixel`: the one free for longest, which
    /// leaves what the last frames show for a consumer that is behind.
    pub(super) fn queue(&mut self, pixel: [u8; 4]) -> bool {
        if self.free.is_empty() {
            return false;
        }
        let id = self.free.remove(0);
        if !self.stream.claim(id) {
            return self.queue(pixel);
        }
        let pixels = pixel.repeat((SIDE * SIDE) as usize);
        self.memory[&id].write_all_at(&pixels, 0).expect("drawn");
        self.stream
            .queue(id, &FrameMeta::default())
            .expect("queued");
        true
    }

    /// Queues `pixel` as a cast does, now and then, until `reader` got `frames` more; returns
    /// what those show.
    pub(super) fn show(&mut self, pixel: [u8; 4], reader: usize, frames: usize) -> Vec<[u8; 4]> {
        let mut got = Vec::new();
        for n in 0..TIMEOUT.as_millis() {
            if n % 4 == 0 && !self.queue(pixel) {
                self.miss();
            }
            self.turn();
            let read = self.readers[reader].take_frames();
            got.extend(read.iter().filter_map(|frame| frame.first_pixel));
            if got.len() >= frames {
                return got;
            }
        }
        panic!("only {} of {frames} frames came", got.len());
    }

    /// Every frame queued went out, and `count` buffers came back.
    pub(super) fn drain(&mut self, count: usize) {
        self.until("the buffers come back", |rig| {
            rig.miss();
            rig.free.len() >= count
        });
        self.forget();
    }

    /// Queues `count` frames of `pixel`, between which nothing runs.
    #[track_caller]
    pub(super) fn fill(&mut self, pixel: [u8; 4], count: usize) {
        for _ in 0..count {
            assert!(self.queue(pixel), "no buffer is free");
        }
    }

    /// Forgets what the readers got until now, and what the stream heard.
    fn forget(&mut self) {
        self.heard.clear();
        for reader in &self.readers {
            reader.take_frames();
        }
    }
}

/// How many of `got` show what was before.
fn leaked(got: &[[u8; 4]]) -> usize {
    got.iter().filter(|pixel| **pixel == BEFORE).count()
}

/// The consumer paused for a moment and goes on when the cast is switched, which the stream heard
/// of as it was, or all at once: a frame that waited for it is not handed over by any cycle after.
/// What one handed over before is the consumer's own.
#[test]
fn a_consumer_that_went_on_gets_nothing_from_before_on_a_private_pipewire() {
    for at_once in [false, true] {
        let mut rig = Rig::new("p5-went-on", 1);
        let mut without = 0;
        for round in 0..ROUNDS {
            let taken_back = round % 2 == 1;
            rig.show(BEFORE, 0, 3);
            rig.forget();
            rig.deaf = at_once;
            rig.readers[0].set_active(false).expect("paused");
            rig.until("it paused", |rig| {
                !rig.readers[0].streaming() && (at_once || rig.heard.last() == Some(&false))
            });
            for _ in 0..=round / 2 % 3 {
                rig.queue(BEFORE);
                rig.turn();
            }
            rig.readers[0].set_active(true).expect("on");
            rig.until("it goes on", |rig| {
                rig.readers[0].streaming() && (at_once || rig.heard.last() == Some(&true))
            });
            if at_once {
                for _ in 0..10 {
                    rig.turn();
                }
                assert!(rig.heard.is_empty(), "round {round}");
                rig.deaf = false;
                rig.hear();
            }
            assert_eq!(rig.heard, [false, true], "round {round}");
            if round / 4 % 2 == 1 {
                rig.queue(BEFORE);
            }
            // No cycle begins meanwhile.
            for _ in 0..20 {
                rig.turn_readers();
            }
            rig.forget();
            if taken_back {
                rig.stream.take_back();
                rig.hear();
            }
            for _ in 0..round / 8 * 10 {
                rig.turn();
            }
            if round / 2 % 2 == 1 {
                rig.miss();
            }
            let got = rig.show(AFTER, 0, 6);
            if taken_back {
                assert_eq!(leaked(&got), 0, "{at_once}, round {round}: {got:?}");
            } else {
                without += leaked(&got);
            }
        }
        assert!(without > 0, "nothing waited: this shows nothing");
    }
}

/// A pause that is over when the cast is switched has the consumer negotiate nothing: it gets
/// black in the next frame.
#[test]
fn a_consumer_that_went_on_long_ago_keeps_its_buffers_on_a_private_pipewire() {
    let mut rig = Rig::new("p5-long-ago", 1);
    for round in 0..ROUNDS {
        rig.show(BEFORE, 0, 3);
        rig.readers[0].set_active(false).expect("paused");
        rig.until("it paused", |rig| {
            !rig.readers[0].streaming() && rig.heard.last() == Some(&false)
        });
        for _ in 0..round % 3 {
            rig.queue(BEFORE);
        }
        rig.readers[0].set_active(true).expect("on");
        rig.show(BEFORE, 0, 8);
        rig.renegotiated = 0;
        rig.stream.take_back();
        // What a cycle handed over before is the consumer's own.
        for _ in 0..20 {
            rig.turn();
        }
        rig.forget();
        assert_eq!(rig.renegotiated, 0, "round {round}");
        let got = rig.show(AFTER, 0, 6);
        assert_eq!(leaked(&got), 0, "round {round}: {got:?}");
    }
}

/// What is queued while the consumer is paused reaches it as soon as it goes on, with no other
/// frame: the last of it, also if one from before the pause was heard is still on its way.
#[test]
fn the_last_frame_queued_in_a_pause_comes_with_its_end_on_a_private_pipewire() {
    let mut rig = Rig::new("p5-queued", 1);
    for round in 0..ROUNDS {
        rig.show(BEFORE, 0, 3);
        let waits = if round % 2 == 0 { 3 } else { 1 };
        if waits > 1 {
            rig.drain(waits);
        }
        rig.readers[0].set_active(false).expect("paused");
        rig.until("it paused", |rig| {
            !rig.readers[0].streaming() && rig.heard.last() == Some(&false)
        });
        rig.forget();
        rig.fill(BEFORE, waits - 1);
        rig.fill(AFTER, 1);
        rig.readers[0].set_active(true).expect("on");
        rig.until("it comes", |rig| {
            let read = rig.readers[0].take_frames();
            read.last().and_then(|frame| frame.first_pixel) == Some(AFTER)
        });
    }
}

/// So it does to a consumer that is behind by then: no cycle without a frame follows the last
/// one's, which would have it read that one's place no more.
#[test]
fn the_last_frame_queued_in_a_pause_reaches_a_consumer_behind_on_a_private_pipewire() {
    let mut rig = Rig::new("p5-behind-last", 1);
    for _ in 0..ROUNDS {
        rig.show(BEFORE, 0, 3);
        rig.drain(3);
        rig.readers[0].set_active(false).expect("paused");
        rig.until("it paused", |rig| {
            !rig.readers[0].streaming() && rig.heard.last() == Some(&false)
        });
        rig.forget();
        rig.fill(BEFORE, 1);
        rig.fill(AFTER, 1);
        rig.readers[0].set_active(true).expect("on");
        rig.until("it goes on", |rig| rig.heard.last() == Some(&true));
        for _ in 0..4 {
            rig.turn_alone();
        }
        rig.until("it comes", |rig| {
            let read = rig.readers[0].take_frames();
            read.last().and_then(|frame| frame.first_pixel) == Some(AFTER)
        });
    }
}

/// A consumer that has not paused, and is behind when the cast is switched: PipeWire keeps the
/// last two frames for it, and a cycle without one has it read the older. It gets none from
/// before once one from after was handed over, also when a frame finds no free buffer then, as
/// another consumer keeps them.
#[test]
fn a_consumer_behind_gets_nothing_from_before_after_a_later_frame_on_a_private_pipewire() {
    // How many frames came after, how many buffers the other one keeps, and whether they
    // negotiate again: while one from before is unread, and no buffer is the app's.
    for (round, (after, kept, negotiates)) in [(1, 4, 1), (2, 4, 0), (1, 3, 0)].iter().enumerate() {
        let mut rig = Rig::new(&format!("p5-behind-{round}"), 2);
        rig.show(BEFORE, 0, 3);
        rig.show(BEFORE, 1, 3);
        rig.drain(4);
        rig.readers[0].keep(*kept);
        for _ in 0..kept - after {
            rig.fill(BEFORE, 1);
            rig.turn_beside_one_behind();
        }
        rig.stream.take_back();
        for _ in 0..*after {
            rig.fill(AFTER, 1);
            rig.turn_beside_one_behind();
        }
        assert_eq!(rig.readers[0].take_frames().len(), *kept);
        assert_eq!(rig.free.len(), 4 - kept);
        rig.renegotiated = 0;
        rig.miss();
        assert_eq!(rig.renegotiated, *negotiates, "round {round}");
        rig.turn_beside_one_behind();
        // It reads what is there, before another frame.
        for _ in 0..20 {
            rig.turn();
        }
        let read = rig.readers[1].take_frames();
        let mut got: Vec<_> = read.iter().filter_map(|frame| frame.first_pixel).collect();
        if !rig.free.is_empty() {
            got.extend(rig.show(AFTER, 1, 3));
        }
        assert_eq!(leaked(&got), 0, "round {round}: {got:?}");
    }
}

/// A buffer a consumer keeps hides none that came back after it.
#[test]
fn a_buffer_that_is_kept_hides_no_free_one_on_a_private_pipewire() {
    let mut rig = Rig::new("p5-kept", 1);
    rig.show(BEFORE, 0, 3);
    rig.drain(4);
    rig.readers[0].keep(1);
    rig.fill(BEFORE, 1);
    rig.until("it is read", |rig| !rig.readers[0].take_frames().is_empty());
    rig.turn_alone();
    for n in 0..8 {
        rig.fill(BEFORE, 1);
        rig.end_a_cycle();
        rig.hear();
        assert_eq!(rig.free.len(), 3, "frame {n}");
    }
}

/// Each buffer waited for a consumer that goes on, and the next frame finds none free: the
/// cycles that run then are not given up, which would have a switch negotiate again.
#[test]
fn a_consumer_that_goes_on_to_a_full_stream_keeps_its_buffers_on_a_private_pipewire() {
    let mut rig = Rig::new("p5-full", 1);
    for round in 0..ROUNDS {
        rig.show(BEFORE, 0, 3);
        rig.drain(4);
        rig.readers[0].set_active(false).expect("paused");
        rig.until("it paused", |rig| {
            !rig.readers[0].streaming() && rig.heard.last() == Some(&false)
        });
        rig.fill(BEFORE, 4);
        rig.readers[0].set_active(true).expect("on");
        rig.until("it goes on", |rig| rig.heard.last() == Some(&true));
        rig.miss();
        rig.until("the buffers come back", |rig| rig.free.len() >= 3);
        rig.renegotiated = 0;
        rig.stream.take_back();
        for _ in 0..20 {
            rig.turn();
        }
        assert_eq!(rig.renegotiated, 0, "round {round}");
        rig.forget();
        let got = rig.show(AFTER, 0, 6);
        assert_eq!(leaked(&got), 0, "round {round}: {got:?}");
    }
}

/// The first frame of all, queued before the consumer takes any, waits where it can be taken
/// back as every other does.
#[test]
fn the_first_frame_is_taken_back_as_any_other_on_a_private_pipewire() {
    let mut early = 0;
    for round in 0..ROUNDS / 4 {
        let mut rig = Rig::linked(&format!("p5-first-{round}"), 1);
        rig.until("a buffer is free", |rig| !rig.free.is_empty());
        if rig.heard.last() == Some(&true) {
            continue;
        }
        early += 1;
        rig.fill(BEFORE, 1);
        rig.stream.take_back();
        let got = rig.show(AFTER, 0, 3);
        assert_eq!(leaked(&got), 0, "round {round}: {got:?}");
    }
    assert!(
        early > 0,
        "it always took frames by then: this shows nothing"
    );
}

/// One of two consumers pauses, which the stream is not told: its cycles go on for the other,
/// and what is queued meanwhile waits nowhere for the one that paused. There is nothing to take
/// back for it.
#[test]
fn a_consumer_paused_beside_another_misses_what_is_queued_on_a_private_pipewire() {
    let mut rig = Rig::new("p5-two", 2);
    for round in 0..ROUNDS {
        rig.show(BEFORE, 0, 3);
        rig.show(BEFORE, 1, 3);
        rig.forget();
        rig.readers[1].set_active(false).expect("paused");
        rig.until("it paused", |rig| !rig.readers[1].streaming());
        rig.show(BEFORE, 0, 1 + round / 2 % 5);
        assert!(rig.heard.is_empty(), "round {round}: {:?}", rig.heard);
        rig.forget();
        if round % 2 == 0 {
            // It goes on right after the last old frame in the other rounds.
            rig.show(AFTER, 0, 6);
        }
        rig.readers[1].set_active(true).expect("on");
        let got = rig.show(AFTER, 1, 6);
        assert_eq!(leaked(&got), 0, "round {round}: {got:?}");
    }
}
