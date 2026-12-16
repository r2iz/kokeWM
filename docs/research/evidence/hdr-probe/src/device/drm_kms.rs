// SPDX-License-Identifier: GPL-3.0-or-later
//! `Kms` on the card opened through the seat: MODE_ID and HDR_OUTPUT_METADATA blobs, dumb
//! XRGB8888 (linear) framebuffers with the test image, raw atomic commits, property reads,
//! and a poll of the device (page-flip events) and the seat (pause) together.

use std::io;
use std::time::Duration;

use drm::buffer::{Buffer as _, DrmFourcc};
use drm::control::dumbbuffer::DumbBuffer;
use drm::control::{
    self, AtomicCommitFlags, Device as ControlDevice, Event, ResourceHandle, atomic::AtomicModeReq,
    connector, crtc, framebuffer, from_u32, plane, property,
};
use rustix::event::{PollFd, PollFlags, poll};

use super::mode::mode_info;
use super::seat::SeatCard;
use crate::atomic::{AtomicRequest, CommitFlags, Errno, Object, Value};
use crate::facts::ModeFacts;
use crate::hdr_metadata::BLOB_SIZE;
use crate::kms::{CommitError, Kms, KmsError, Pumped};
use crate::log::Log;
use crate::test_image;

/// The display device of a run.
pub(crate) struct DrmKms<'l> {
    card: SeatCard,
    log: &'l Log,
    mode_blob: Option<u64>,
    hdr_blob: Option<u64>,
    images: Vec<Image>,
}

struct Image {
    step: u8,
    fb: framebuffer::Handle,
    buffer: DumbBuffer,
}

fn failed(operation: &'static str) -> impl FnOnce(io::Error) -> KmsError {
    move |source| KmsError { operation, source }
}

impl<'l> DrmKms<'l> {
    pub(crate) fn new(card: SeatCard, log: &'l Log) -> Self {
        Self {
            card,
            log,
            mode_blob: None,
            hdr_blob: None,
            images: Vec::new(),
        }
    }

    fn resolve(&self, value: Value) -> Option<u64> {
        match value {
            Value::Raw(v) => Some(v),
            Value::ModeBlob => self.mode_blob,
            Value::HdrBlob => self.hdr_blob,
            Value::Image(step) => self
                .images
                .iter()
                .find(|i| i.step == step)
                .map(|i| u64::from(u32::from(i.fb))),
        }
    }

    fn blob(
        &self,
        operation: &'static str,
        value: property::Value<'static>,
    ) -> Result<u64, KmsError> {
        match value {
            property::Value::Blob(id) => Ok(id),
            _ => Err(KmsError {
                operation,
                source: io::Error::other("the kernel returned no blob id"),
            }),
        }
    }
}

/// The current value of property `id` of `handle`.
fn value_of<H: ResourceHandle>(card: &SeatCard, handle: H, id: u32) -> io::Result<u64> {
    card.get_properties(handle)?
        .iter()
        .find(|(p, _)| u32::from(**p) == id)
        .map(|(_, v)| *v)
        .ok_or_else(|| io::Error::from_raw_os_error(Errno::EINVAL.0))
}

fn handle<H: From<control::RawResourceHandle>>(id: u32) -> io::Result<H> {
    from_u32(id).ok_or_else(|| io::Error::from_raw_os_error(Errno::EINVAL.0))
}

impl Kms for DrmKms<'_> {
    fn create_mode_blob(&mut self, mode: &ModeFacts) -> Result<(), KmsError> {
        let mode = control::Mode::from(mode_info(mode));
        let value = self
            .card
            .create_property_blob(&mode)
            .map_err(failed("create the MODE_ID blob"))?;
        self.mode_blob = Some(self.blob("create the MODE_ID blob", value)?);
        Ok(())
    }

    fn create_hdr_blob(&mut self, blob: &[u8; BLOB_SIZE]) -> Result<(), KmsError> {
        let value = self
            .card
            .create_property_blob(blob)
            .map_err(failed("create the HDR_OUTPUT_METADATA blob"))?;
        self.hdr_blob = Some(self.blob("create the HDR_OUTPUT_METADATA blob", value)?);
        Ok(())
    }

    fn create_image(&mut self, step: u8, width: u16, height: u16) -> Result<(), KmsError> {
        let mut buffer = self
            .card
            .create_dumb_buffer((width.into(), height.into()), DrmFourcc::Xrgb8888, 32)
            .map_err(failed("create a dumb buffer"))?;
        let pitch = buffer.pitch() as usize;
        let drawn = self.card.map_dumb_buffer(&mut buffer).map(|mut map| {
            test_image::draw(&mut map, width.into(), height.into(), pitch, step);
        });
        let fb = drawn.and_then(|()| self.card.add_framebuffer(&buffer, 24, 32));
        match fb {
            Ok(fb) => {
                self.images.push(Image { step, fb, buffer });
                Ok(())
            }
            Err(source) => {
                let _ = self.card.destroy_dumb_buffer(buffer);
                Err(KmsError {
                    operation: "make a test image",
                    source,
                })
            }
        }
    }

    fn commit(&mut self, request: &AtomicRequest, flags: CommitFlags) -> Result<(), CommitError> {
        let mut req = AtomicModeReq::new();
        for write in request.writes() {
            let value = self
                .resolve(write.value)
                .ok_or(CommitError::Unresolved(write.value))?;
            let (Some(object), Some(property)) = (
                control::RawResourceHandle::new(write.object.id()),
                from_u32::<property::Handle>(write.property_id),
            ) else {
                return Err(CommitError::Rejected(Errno::EINVAL));
            };
            req.add_raw_property(object, property, value);
        }
        self.card
            .atomic_commit(AtomicCommitFlags::from_bits_retain(flags.bits()), req)
            .map_err(|e| CommitError::Rejected(Errno(e.raw_os_error().unwrap_or(0))))
    }

    fn read(&mut self, object: Object, property_id: u32) -> Result<u64, KmsError> {
        let card = &self.card;
        match object {
            Object::Connector(id) => {
                handle::<connector::Handle>(id).and_then(|h| value_of(card, h, property_id))
            }
            Object::Crtc(id) => {
                handle::<crtc::Handle>(id).and_then(|h| value_of(card, h, property_id))
            }
            Object::Plane(id) => {
                handle::<plane::Handle>(id).and_then(|h| value_of(card, h, property_id))
            }
        }
        .map_err(failed("read a property"))
    }

    fn pump(&mut self, timeout: Duration) -> Result<Pumped, KmsError> {
        let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
        let device_ready = {
            let seat_fd = self.card.seat_fd();
            let mut fds = [
                PollFd::new(&self.card, PollFlags::IN),
                PollFd::new(&seat_fd, PollFlags::IN),
            ];
            match poll(&mut fds, ms) {
                Ok(_) => fds[0].revents().contains(PollFlags::IN),
                Err(rustix::io::Errno::INTR) => false,
                Err(e) => {
                    return Err(KmsError {
                        operation: "poll the device and the seat",
                        source: e.into(),
                    });
                }
            }
        };
        let mut flipped = Vec::new();
        if device_ready {
            for event in self
                .card
                .receive_events()
                .map_err(failed("read the device's events"))?
            {
                if let Event::PageFlip(flip) = event {
                    flipped.push(u32::from(flip.crtc));
                }
            }
        }
        let session_active = self
            .card
            .dispatch()
            .map_err(failed("dispatch the seat's events"))?;
        Ok(Pumped {
            flipped,
            session_active,
        })
    }

    fn release(&mut self) {
        for (what, blob) in [
            ("HDR_OUTPUT_METADATA", self.hdr_blob.take()),
            ("MODE_ID", self.mode_blob.take()),
        ] {
            if let Some(Err(e)) = blob.map(|id| self.card.destroy_property_blob(id)) {
                self.log
                    .line(format_args!("release: cannot destroy the {what} blob: {e}"));
            }
        }
        for image in self.images.drain(..) {
            if let Err(e) = self.card.destroy_framebuffer(image.fb) {
                self.log.line(format_args!(
                    "release: cannot remove the fb of image {}: {e}",
                    image.step
                ));
            }
            if let Err(e) = self.card.destroy_dumb_buffer(image.buffer) {
                self.log.line(format_args!(
                    "release: cannot destroy the buffer of image {}: {e}",
                    image.step
                ));
            }
        }
    }
}
