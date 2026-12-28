// SPDX-License-Identifier: GPL-3.0-or-later
//! An HDR cast's buffers: the dmabufs the renderer draws into, and what is offered once it
//! refuses them.

use std::cell::RefCell;
use std::fs::File;

use koke_pipewire::Plane;
use smithay::backend::allocator::Buffer as _;

use super::*;
use crate::capture::{CaptureScheduler, Pacing};
use crate::testkit::fake_capture::FakeCaptureDrawer;

const LINEAR: u64 = 0;
const I915_4_TILED: u64 = 0x0100_0000_0000_0009;

const SIZE: (u32, u32) = (64, 32);

/// A stream whose consumer the test speaks for, and what the sink offered it.
#[derive(Clone, Default)]
struct Consumer {
    says: Rc<RefCell<Vec<StreamEvent>>>,
    offered: Rc<RefCell<Vec<StreamOffer>>>,
}

impl CastStream for Consumer {
    fn events(&mut self) -> Vec<StreamEvent> {
        self.says.take()
    }

    fn claim(&mut self, _: BufferId) -> bool {
        true
    }

    fn queue(&mut self, _: BufferId, _: &FrameMeta) -> Result<u64, StreamError> {
        Ok(0)
    }

    fn take_back(&mut self) {}

    fn recycle(&mut self) {}

    fn make_buffers_again(&mut self) {}

    fn set_offer(&mut self, offer: StreamOffer) -> Result<(), StreamError> {
        self.offered.borrow_mut().push(offer);
        Ok(())
    }

    fn renegotiate(&mut self) {}
}

impl Consumer {
    /// It takes XR30 in `memory`, and gives one free buffer of `planes`.
    fn takes(&self, memory: Memory, planes: &[(u32, u32)]) -> CastNews {
        let format = VideoFormat {
            fourcc: XRGB2101010,
            width: SIZE.0,
            height: SIZE.1,
            max_fps: (60, 1),
            memory,
        };
        let id = BufferId::from_raw(0);
        self.says.borrow_mut().extend([
            StreamEvent::Format(format),
            StreamEvent::Added {
                id,
                memory: BufferMemory {
                    memory,
                    planes: planes
                        .iter()
                        .map(|&(offset, stride)| Plane {
                            fd: File::open("/dev/null").expect("/dev/null").into(),
                            offset,
                            stride,
                        })
                        .collect(),
                },
            },
            StreamEvent::Free(id),
        ]);
        CastNews::Format(format)
    }

    /// XR30's modifiers in the last offer; `None` for an SDR one.
    fn offered_hdr(&self) -> Option<Vec<u64>> {
        let offered = self.offered.borrow();
        hdr_of(offered.last().expect("an offer")).map(|f| f.modifiers.clone())
    }
}

fn offer() -> StreamOffer {
    let modifiers = vec![I915_4_TILED, LINEAR];
    StreamOffer {
        width: SIZE.0,
        height: SIZE.1,
        sizes: None,
        max_fps: 60,
        formats: [XRGB2101010, koke_pipewire::XRGB8888]
            .map(|fourcc| FormatOffer {
                fourcc,
                modifiers: modifiers.clone(),
            })
            .to_vec(),
        cursor: false,
    }
}

fn cast() -> (Consumer, CastSink) {
    let consumer = Consumer::default();
    let id = CaptureScheduler::new().add((), Pacing::Asked, MonoTime::ORIGIN);
    let sink = CastSink::new(
        id,
        Box::new(consumer.clone()),
        offer(),
        CursorMode::Hidden,
        0,
        &Census::default(),
    );
    (consumer, sink)
}

fn asks(sink: &mut CastSink) -> Ride {
    let color = CaptureColor {
        tone: CaptureTone::Clip,
        beyond_white: false,
    };
    sink.ride(MonoTime::ORIGIN, true, 0, color, false, None)
}

fn ride(sink: &mut CastSink) -> CaptureEncode {
    match asks(sink) {
        Ride::Encode(encode) => encode,
        other => panic!("a frame rides: {other:?}"),
    }
}

/// A frame of the HDR stream is drawn right into its dmabuf (as GBM laid it out: with a
/// stride of its own), and asks for the scene's PQ encode.
#[test]
fn an_hdr_frame_is_drawn_into_the_consumers_dmabuf() {
    let (consumer, mut sink) = cast();
    let memory = Memory::Dmabuf { modifier: LINEAR };
    let taken = consumer.takes(memory, &[(4096, 512)]);
    assert_eq!(sink.follow_stream(), [taken, CastNews::Freed]);
    let encode = ride(&mut sink);
    assert!(encode.requires_pq());
    let CaptureDest::Dmabuf(dmabuf) = encode.dest else {
        panic!("no copy: {:?}", encode.dest);
    };
    assert_eq!(dmabuf.format().code, Fourcc::Xrgb2101010);
    assert_eq!(dmabuf.format().modifier, Modifier::Linear);
    assert_eq!(dmabuf.offsets().collect::<Vec<_>>(), [4096]);
    assert_eq!(dmabuf.strides().collect::<Vec<_>>(), [512]);
    assert!(consumer.offered.borrow().is_empty(), "the offer stands");
}

/// The renderer refuses the dmabufs: the stream stays HDR in memfds, which it refuses only
/// then for SDR; a source that offers the same again changes nothing, a new mode offers all
/// of it again.
#[test]
fn refused_hdr_dmabufs_leave_hdr_memfds_then_sdr() {
    let (consumer, mut sink) = cast();
    let refuse = |sink: &mut CastSink| {
        ride(sink).ticket.fulfil(CaptureOutcome::Refused);
        assert!(sink.follow(MonoTime::ORIGIN).hdr_refused);
        sink.refuse_hdr().expect("an offer");
        assert_eq!(sink.size(), None, "its buffers are the consumer's no more");
        assert!(!sink.hdr_changed(&offer()));
    };
    consumer.takes(Memory::Dmabuf { modifier: LINEAR }, &[(0, 512)]);
    sink.follow_stream();
    refuse(&mut sink);
    assert_eq!(consumer.offered_hdr(), Some(Vec::new()), "memfds alone");

    let taken = consumer.takes(Memory::Memfd, &[(0, SIZE.0 * 4)]);
    assert_eq!(sink.follow_stream(), [taken, CastNews::Freed]);
    refuse(&mut sink);
    assert_eq!(consumer.offered_hdr(), None, "SDR");

    let faster = StreamOffer {
        sizes: None,
        max_fps: 120,
        ..offer()
    };
    sink.set_offer(faster).expect("an offer");
    assert_eq!(consumer.offered_hdr(), Some(vec![I915_4_TILED, LINEAR]));
}

/// A dmabuf layout the stream was not offered is not drawn into: it is offered SDR.
#[test]
fn an_unoffered_hdr_modifier_is_offered_sdr() {
    let (consumer, mut sink) = cast();
    consumer.takes(Memory::Dmabuf { modifier: 7 }, &[(0, 512)]);
    assert_eq!(sink.follow_stream(), [CastNews::Freed]);
    assert_eq!(consumer.offered_hdr(), None);
}

/// A frame withdrawn before the GPU drew it holds its dmabuf until it did: nothing orders two
/// draws into one, so what was withdrawn could come out on top of the next frame.
#[test]
fn a_withdrawn_frames_dmabuf_is_free_once_the_gpu_drew_it() {
    for answered in [false, true] {
        let (consumer, mut sink) = cast();
        consumer.takes(Memory::Dmabuf { modifier: LINEAR }, &[(0, 512)]);
        sink.follow_stream();
        let mut drawer = FakeCaptureDrawer::new();
        drawer.set_hdr(true);
        let mut late = vec![ride(&mut sink)];
        if answered {
            drawer.draw(std::mem::take(&mut late));
            sink.follow(MonoTime::ORIGIN);
        }
        sink.withdraw();
        assert!(matches!(asks(&mut sink), Ride::NoBuffer));
        drawer.draw(late);
        assert_eq!(sink.follow(MonoTime::ORIGIN), Followed::default());
        assert!(matches!(asks(&mut sink), Ride::NoBuffer));
        drawer.complete();
        let followed = sink.follow(MonoTime::ORIGIN);
        assert!(followed.freed && followed.queued == 0, "{followed:?}");
        ride(&mut sink);
    }
}
