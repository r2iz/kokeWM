// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-010 decision 11 on a private PipeWire: a buffer is not drawn into while a consumer reads
//! it, also one that began to only after PipeWire had given the buffer back.

use std::sync::atomic::{AtomicBool, Ordering};

use super::withdrawn::{BEFORE, Rig};
use super::*;

/// The consumer is behind: it begins to read a frame once its buffer came back and was told to be
/// free.
#[test]
fn a_buffer_read_late_is_not_drawn_into_on_a_private_pipewire() {
    let mut rig = Rig::new("p5-read-late", 1);
    rig.show(BEFORE, 0, 3);
    rig.drain(4);
    rig.fill(BEFORE, 2);
    rig.turn_alone();
    assert_eq!(rig.free.len(), 4, "they came back unread");
    rig.readers[0].keep(1);
    rig.until("one is read", |rig| {
        !rig.readers[0].take_frames().is_empty()
    });
    let free = std::mem::take(&mut rig.free);
    let claimed: Vec<bool> = free.iter().map(|id| rig.stream.claim(*id)).collect();
    assert_eq!(claimed[..2], [true; 2], "those that hold no frame of now");
    let read = claimed.iter().filter(|claimed| !**claimed).count();
    assert_eq!(read, 1, "{claimed:?}");
    rig.turn_alone();
    assert_eq!(rig.free, [], "it is read still");
}

/// Each frame of a consumer that takes several frames' time over one is whole, and the buffers it
/// was slow with come round again.
#[test]
fn a_consumer_that_takes_its_time_reads_whole_frames_on_a_private_pipewire() {
    const FRAMES: usize = 20;
    let mut rig = Rig::linked("p5-takes-its-time", 0);
    let (remote, config) = rig.address();
    let node = rig.stream.node().expect("placed");
    let done = Arc::new(AtomicBool::new(false));
    let (reads, read) = mpsc::channel();
    let reader = thread::spawn({
        let done = Arc::clone(&done);
        move || {
            let connection = PipeWire::connect(&remote, &config).expect("a connection");
            let mut reader =
                Reader::new(&connection, "kokewm-test-slow", &Rig::offer(), false).expect("one");
            reader.linger(Duration::from_millis(60));
            let mut linked = false;
            while !done.load(Ordering::Relaxed) {
                connection.dispatch().expect("the reader's dispatch");
                if !linked && reader.node().is_some() && reader.knows_port_of(node) {
                    reader.link(node).expect("a link");
                    linked = true;
                }
                for frame in reader.take_frames() {
                    reads.send(frame).expect("the test takes it");
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
    });
    let mut got: Vec<ReadFrame> = Vec::new();
    let mut shown = 0u32;
    for _ in 0..TIMEOUT.as_millis() / 4 {
        rig.turn();
        shown += 1;
        if !rig.queue(shown.to_le_bytes()) {
            rig.miss();
        }
        thread::sleep(Duration::from_millis(3));
        got.extend(read.try_iter());
        if got.len() >= FRAMES {
            break;
        }
    }
    assert!(got.len() >= FRAMES, "{} frames", got.len());
    let rewritten = got.iter().filter(|frame| frame.rewritten).count();
    assert_eq!(rewritten, 0, "of {}, in {shown}", got.len());
    assert!(shown as usize > got.len() * 2, "it was behind: {shown}");
    done.store(true, Ordering::Relaxed);
    reader.join().expect("the reader");
}
