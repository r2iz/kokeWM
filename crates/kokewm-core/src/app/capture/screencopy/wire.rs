// SPDX-License-Identifier: GPL-3.0-or-later
//! The screencopy global, frame offers and validation of the single copy request.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::screencopy::v1::server::{
    zwlr_screencopy_frame_v1 as frame,
    zwlr_screencopy_manager_v1::{Request, ZwlrScreencopyManagerV1 as Manager},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_shm};
use smithay::reexports::wayland_server::{Client, DataInit, DisplayHandle, New, Resource};
use smithay::wayland::shm::with_buffer_contents;
use smithay::wayland::{Dispatch2, GlobalDispatch2};

use super::{CopyRequest, Frame, ManagerData, Pending, Stage, copy_bytes, crop};
use crate::app::State;
use crate::app::census_keys::{CAPTURE_FRAMES, CAPTURE_SESSIONS};
use crate::app::client::ClientCaps;
use crate::output::capture::CaptureImageKey;

const FORMAT: wl_shm::Format = wl_shm::Format::Xrgb8888;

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
        let copies = &mut state.capture.screencopy;
        let Some(index) = copies.pending.iter().position(|p| p.resource == *frame) else {
            // The offer already failed, possibly while copy was in transit.
            return;
        };
        let pending = &copies.pending[index];
        if !pending.accepts(&buffer) {
            frame.post_error(
                frame::Error::InvalidBuffer,
                "buffer does not match the shm offer",
            );
            return;
        }
        let Some(bytes) = copy_bytes(pending.frame.mode_size(), pending.crop.size())
            .filter(|bytes| *bytes <= copies.available_bytes())
        else {
            copies.pending.remove(index);
            frame.failed();
            return;
        };
        copies.pending[index].copy = Some(CopyRequest {
            buffer,
            bytes,
            image: CaptureImageKey::new(),
            damage,
            stage: Stage::Waiting,
            _tracked: state.capture.census.track(CAPTURE_FRAMES),
        });
        state.redraw_capture();
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, frame: &Frame) {
        state
            .capture
            .screencopy
            .pending
            .retain(|p| p.resource != *frame);
    }
}

impl Pending {
    fn accepts(&self, buffer: &WlBuffer) -> bool {
        with_buffer_contents(buffer, |_, _, data| {
            data.format == FORMAT
                && data.width == self.crop.width()
                && data.height == self.crop.height()
                && data.stride == self.crop.width() * 4
        })
        .unwrap_or(false)
    }
}
