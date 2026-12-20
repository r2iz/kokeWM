// SPDX-License-Identifier: GPL-3.0-or-later
//! A versioned wlr-screencopy binding with each frame's wire events in order.

use wayland_client::protocol::{wl_buffer::WlBuffer, wl_registry::WlRegistry, wl_shm::Format};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{Event, ZwlrScreencopyFrameV1 as Frame},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Manager,
};

use super::{ClientError, Events, ShmBuffer, ShmContents, TestClient};

#[derive(Default)]
pub(super) struct Screencopy {
    pub(super) global: Option<(WlRegistry, u32)>,
    frames: Vec<Vec<Event>>,
}

impl TestClient {
    pub(crate) fn bind_screencopy(&self, version: u32) -> Result<Manager, ClientError> {
        let (registry, name) = self
            .events
            .screencopy
            .global
            .as_ref()
            .ok_or(ClientError::MissingGlobal("zwlr_screencopy_manager_v1"))?;
        Ok(registry.bind(*name, version, &self.queue.handle(), ()))
    }

    pub(crate) fn screencopy(
        &mut self,
        manager: &Manager,
        output: &str,
        overlay_cursor: bool,
        region: Option<(i32, i32, i32, i32)>,
    ) -> Result<Frame, ClientError> {
        let output = self.events.output_named(output)?;
        let cursor = i32::from(overlay_cursor);
        let qh = self.queue.handle();
        let key = self.events.screencopy.frames.len();
        self.events.screencopy.frames.push(Vec::new());
        Ok(match region {
            Some((x, y, w, h)) => {
                manager.capture_output_region(cursor, &output, x, y, w, h, &qh, key)
            }
            None => manager.capture_output(cursor, &output, &qh, key),
        })
    }

    pub(crate) fn screencopy_events(&self, frame: &Frame) -> &[Event] {
        &self.events.screencopy.frames[*frame.data::<usize>().expect("a test client's frame")]
    }

    pub(crate) fn screencopy_buffer(
        &mut self,
        format: Format,
        width: u32,
        height: u32,
        stride: u32,
    ) -> Result<WlBuffer, ClientError> {
        let dimension = |n| i32::try_from(n).map_err(|_| ClientError::UnknownBuffer);
        let dest = ShmBuffer::with_format(
            &self.events.shm()?,
            &self.queue.handle(),
            ShmContents::Sparse {
                width: dimension(width)?,
                height: dimension(height)?,
                stride: dimension(stride)?,
            },
            self.events.next_shm_id(),
            format,
        )?;
        dest.pool.destroy();
        Ok(dest.buffer)
    }
}

delegate_noop!(Events: ignore Manager);

impl Dispatch<Frame, usize> for Events {
    fn event(
        state: &mut Self,
        _: &Frame,
        event: Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        state.screencopy.frames[*key].push(event);
    }
}
