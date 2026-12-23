// SPDX-License-Identifier: GPL-3.0-or-later
//! The screencopy global, frame offers and validation of the single copy request.

use std::sync::atomic::{AtomicBool, Ordering};

use koke_geom::Rect;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer as _, Fourcc};
use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1 as frame,
    zwlr_screencopy_manager_v1::{Request, ZwlrScreencopyManagerV1 as Manager},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_shm};
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::with_buffer_contents;
use smithay::wayland::{Dispatch2, GlobalDispatch2};

use super::{CopyRequest, Frame, ManagerData, Pending, Stage, copy_bytes, crop};
use crate::app::State;
use crate::app::census_keys::{CAPTURE_FRAMES, CAPTURE_SESSIONS};
use crate::app::client::ClientCaps;
use crate::output::capture::CaptureDest;

const FORMAT: wl_shm::Format = wl_shm::Format::Xrgb8888;
/// [`FORMAT`] as a dmabuf's.
const DMABUF_FORMAT: Fourcc = Fourcc::Xrgb8888;

struct Global;

pub(super) fn register(display: &DisplayHandle) {
    display.create_global::<State, Manager, _>(3, Global);
}

impl GlobalDispatch2<Manager, State> for Global {
    fn can_view(&self, client: &Client) -> bool {
        ClientCaps::of(client).contains(ClientCaps::CAPTURE)
    }

    fn bind(
        &self,
        _state: &mut State,
        _handle: &DisplayHandle,
        _client: &Client,
        resource: New<Manager>,
        init: &mut DataInit<'_, State>,
    ) {
        init.init(resource, ManagerData::default());
    }
}

impl Dispatch2<Manager, State> for ManagerData {
    fn request(
        &self,
        state: &mut State,
        client: &Client,
        _manager: &Manager,
        request: Request,
        _handle: &DisplayHandle,
        init: &mut DataInit<'_, State>,
    ) {
        let (frame, output, cursor, region) = match request {
            Request::CaptureOutput {
                frame,
                output,
                overlay_cursor,
            } => (frame, output, overlay_cursor, None),
            Request::CaptureOutputRegion {
                frame,
                output,
                overlay_cursor,
                x,
                y,
                width,
                height,
            } => (frame, output, overlay_cursor, Some((x, y, width, height))),
            _ => return,
        };
        let resource = init.init(frame, FrameData::default());
        let source = Output::from_resource(&output).and_then(|output| {
            state
                .outputs
                .lit()
                .find_map(|(id, entry)| (entry.output == output).then_some((id, entry.frame)))
        });
        let Some((output, frame)) = source.filter(|_| state.room_for_session(Some(client))) else {
            resource.failed();
            return;
        };
        let Some(crop) = crop(frame, region) else {
            resource.failed();
            return;
        };
        let Some(stride) = crop.width().checked_mul(4) else {
            resource.failed();
            return;
        };
        resource.buffer(
            FORMAT,
            crop.width() as u32,
            crop.height() as u32,
            stride as u32,
        );
        // The encode writes a target of the scene's size: a part of it is only read back.
        let dmabuf = resource.version() >= 3
            && crop == Rect::from_size(frame.mode_size())
            && !state.capture.dmabuf_modifiers(DMABUF_FORMAT).is_empty();
        if dmabuf {
            resource.linux_dmabuf(
                DMABUF_FORMAT as u32,
                crop.width() as u32,
                crop.height() as u32,
            );
        }
        if resource.version() >= 3 {
            resource.buffer_done();
        }
        self.history().retain(|id| state.outputs.get(id).is_some());
        state.capture.screencopy.pending.push(Pending {
            client: client.id(),
            resource,
            manager: self.clone(),
            output,
            frame,
            crop,
            dmabuf,
            cursor: cursor != 0,
            copy: None,
            _session: state.capture.census.track(CAPTURE_SESSIONS),
        });
    }
}

#[derive(Default)]
struct FrameData {
    // The resource can outlive its slot after ready or failed.
    used: AtomicBool,
}

impl Dispatch2<Frame, State> for FrameData {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        frame: &Frame,
        request: frame::Request,
        _handle: &DisplayHandle,
        _init: &mut DataInit<'_, State>,
    ) {
        let (buffer, damage) = match request {
            frame::Request::Copy { buffer } => (buffer, false),
            frame::Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if self.used.swap(true, Ordering::Relaxed) {
            frame.post_error(frame::Error::AlreadyUsed, "frame already copied");
            return;
        }
        let copies = &state.capture.screencopy;
        let Some(index) = copies.pending.iter().position(|p| p.resource == *frame) else {
            // The offer already failed, possibly while copy was in transit.
            return;
        };
        match state.start_screencopy(index, buffer, damage) {
            Ok(()) => state.redraw_capture(),
            Err(Refusal::NotOffered) => frame.post_error(
                frame::Error::InvalidBuffer,
                "buffer does not match a buffer offer",
            ),
            Err(Refusal::Failed) => {
                state.capture.screencopy.pending.remove(index);
                frame.failed();
            }
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, frame: &Frame) {
        state
            .capture
            .screencopy
            .pending
            .retain(|p| p.resource != *frame);
    }
}

/// Why a frame is not copied into a buffer.
enum Refusal {
    /// The frame offered no such buffer.
    NotOffered,
    /// The frame offered it, but it cannot be copied into.
    Failed,
}

/// A buffer the frame offered.
enum Offered {
    Shm,
    Dmabuf(Dmabuf),
}

impl State {
    /// Starts copying the pending frame `index` into `buffer`: once its pending users are
    /// done, it rides its output's next frame (only a changed one if `damage`).
    fn start_screencopy(
        &mut self,
        index: usize,
        buffer: WlBuffer,
        damage: bool,
    ) -> Result<(), Refusal> {
        let pending = &self.capture.screencopy.pending[index];
        let (dest, bytes) = match pending.offered(&buffer).ok_or(Refusal::NotOffered)? {
            Offered::Shm => {
                let (output, scene, crop) =
                    (pending.output, pending.frame.mode_size(), pending.crop);
                let copies = &mut self.capture.screencopy;
                let bytes = copy_bytes(scene, crop.size())
                    .filter(|bytes| *bytes <= copies.available_bytes())
                    .ok_or(Refusal::Failed)?;
                let dest = CaptureDest::Shm {
                    buffer: buffer.clone(),
                    image: copies.images.take(output, scene),
                    crop: Some(crop),
                };
                (dest, bytes)
            }
            Offered::Dmabuf(dmabuf) => {
                let modifiers = self.capture.dmabuf_modifiers(DMABUF_FORMAT);
                if !modifiers.contains(&dmabuf.format().modifier) {
                    tracing::debug!("a screencopy dmabuf's layout cannot be drawn into");
                    return Err(Refusal::Failed);
                }
                (CaptureDest::AwaitedDmabuf(dmabuf), 0)
            }
        };
        let until = self.buffer_wait(&buffer).map_err(|e| {
            tracing::warn!(%e, "a screencopy frame cannot wait for its buffer; it fails");
            Refusal::Failed
        })?;
        self.capture.screencopy.pending[index].copy = Some(CopyRequest {
            buffer,
            dest,
            bytes,
            until,
            damage,
            stage: Stage::Waiting,
            _tracked: self.capture.census.track(CAPTURE_FRAMES),
        });
        Ok(())
    }
}

impl Pending {
    /// `buffer`, if the frame offered one of its kind, format and size.
    fn offered(&self, buffer: &WlBuffer) -> Option<Offered> {
        let (width, height) = (self.crop.width(), self.crop.height());
        if let Ok(dmabuf) = get_dmabuf(buffer) {
            let size = dmabuf.size();
            let fits = (size.w, size.h) == (width, height) && dmabuf.format().code == DMABUF_FORMAT;
            return (self.dmabuf && fits).then(|| Offered::Dmabuf(dmabuf.clone()));
        }
        with_buffer_contents(buffer, |_, _, data| {
            data.format == FORMAT
                && data.width == width
                && data.height == height
                && data.stride == width * 4
        })
        .unwrap_or(false)
        .then_some(Offered::Shm)
    }
}
