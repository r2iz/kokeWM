// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer's cursor as a [`TestClient`] sets it: a shape of cursor-shape-v1, or a surface
//! of its own with a hotspot (`wl_pointer.set_cursor`), which its offset moves, and the
//! frame callbacks of that surface.

use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
pub use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape as CursorShape;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::WpCursorShapeDeviceV1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::tablet::zv2::client::zwp_tablet_tool_v2::ZwpTabletToolV2;

use super::{
    ClientError, Events, PreferredScales, ShmBuffer, ShmContents, TestClient, commit_buffer,
};

/// The client's cursor: the shape manager and its device for the pointer, and the one cursor
/// surface.
#[derive(Default)]
pub(super) struct ClientCursor {
    manager: Option<WpCursorShapeManagerV1>,
    device: Option<WpCursorShapeDeviceV1>,
    surface: Option<CursorSurface>,
}

pub(super) struct CursorSurface {
    surface: WlSurface,
    buffer: ShmBuffer,
    frames_done: usize,
}

impl ClientCursor {
    /// Keeps the shape manager the client bound.
    pub(super) fn bound(&mut self, manager: WpCursorShapeManagerV1) {
        self.manager = Some(manager);
    }

    /// The device whose shapes are the cursor of `tool`.
    pub(super) fn shape_device_of(
        &self,
        tool: &ZwpTabletToolV2,
        qh: &QueueHandle<Events>,
    ) -> Result<WpCursorShapeDeviceV1, ClientError> {
        let manager = self.manager.as_ref();
        manager
            .map(|manager| manager.get_tablet_tool_v2(tool, qh, ()))
            .ok_or(ClientError::MissingGlobal("wp_cursor_shape_manager_v1"))
    }

    /// The cursor surface's wl_surface, if the client set one.
    pub(super) fn wl_surface(&self) -> Option<&WlSurface> {
        self.surface.as_ref().map(|c| &c.surface)
    }
}

impl CursorSurface {
    pub(super) fn wl_surface(&self) -> &WlSurface {
        &self.surface
    }
}

/// The user data of a frame callback of the cursor surface.
struct CursorFrame;

impl TestClient {
    /// Asks for the cursor `shape` (cursor-shape-v1, for the seat's pointer) with the serial
    /// of the pointer's latest enter.
    pub fn set_cursor_shape(&mut self, shape: CursorShape) -> Result<(), ClientError> {
        let serial = self.pointer_enter_serial()?;
        self.set_cursor_shape_with_serial(shape, serial)
    }

    /// Asks for the cursor `shape` with `serial` (another than the latest enter's is ignored
    /// by the compositor).
    pub fn set_cursor_shape_with_serial(
        &mut self,
        shape: CursorShape,
        serial: u32,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let (pointer, _) =
            self.events
                .seat_devices
                .pointer_entered()
                .ok_or(ClientError::MissingGlobal(
                    "a pointer that entered a surface",
                ))?;
        let pointer = pointer.clone();
        let cursor = &mut self.events.cursor;
        let manager = cursor
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal("wp_cursor_shape_manager_v1"))?;
        let device = cursor
            .device
            .get_or_insert_with(|| manager.get_pointer(&pointer, &qh, ()));
        device.set_shape(serial, shape);
        Ok(())
    }

    /// Shows a white `size` surface of the client as the cursor, with the pointer's latest
    /// enter serial, its hotspot at `hotspot` in surface coordinates.
    pub fn set_cursor_surface(
        &mut self,
        size: (i32, i32),
        hotspot: (i32, i32),
    ) -> Result<(), ClientError> {
        let contents = ShmContents::White {
            width: size.0,
            height: size.1,
        };
        self.set_cursor_surface_with(contents, hotspot)
    }

    /// Like [`set_cursor_surface`](Self::set_cursor_surface), with a buffer holding
    /// `contents` (its size, layout in the pool and format).
    pub fn set_cursor_surface_with(
        &mut self,
        contents: ShmContents,
        hotspot: (i32, i32),
    ) -> Result<(), ClientError> {
        let serial = self.pointer_enter_serial()?;
        let surface = self.make_cursor_surface(contents)?;
        let (pointer, _) =
            self.events
                .seat_devices
                .pointer_entered()
                .ok_or(ClientError::MissingGlobal(
                    "a pointer that entered a surface",
                ))?;
        pointer.set_cursor(serial, Some(&surface.surface), hotspot.0, hotspot.1);
        self.keep_cursor_surface(surface);
        Ok(())
    }

    /// A new surface holding `contents`, for a cursor.
    pub(super) fn make_cursor_surface(
        &mut self,
        contents: ShmContents,
    ) -> Result<CursorSurface, ClientError> {
        let qh = self.queue.handle();
        let compositor = self.events.compositor()?;
        let shm = self.events.shm()?;
        let id = self.events.next_shm_id();
        let buffer = ShmBuffer::new(&shm, &qh, contents, id)?;
        let surface = compositor.create_surface(&qh, ());
        commit_buffer(&surface, &buffer.buffer);
        Ok(CursorSurface {
            surface,
            buffer,
            frames_done: 0,
        })
    }

    /// `surface` is the client's cursor surface now: the one before it goes.
    pub(super) fn keep_cursor_surface(&mut self, surface: CursorSurface) {
        if let Some(old) = self.events.cursor.surface.replace(surface) {
            old.surface.destroy();
            old.buffer.destroy();
        }
    }

    /// Attaches the cursor surface's buffer again at the offset (`dx`, `dy`) and commits
    /// (`wl_surface.offset` from wl_compositor v5 on, `attach`'s x and y before): the
    /// hotspot moves by (−`dx`, −`dy`).
    pub fn offset_cursor_surface(&mut self, dx: i32, dy: i32) -> Result<(), ClientError> {
        let cursor = self.cursor_surface()?;
        if cursor.surface.version() >= 5 {
            cursor.surface.attach(Some(&cursor.buffer.buffer), 0, 0);
            cursor.surface.offset(dx, dy);
        } else {
            cursor.surface.attach(Some(&cursor.buffer.buffer), dx, dy);
        }
        cursor.surface.commit();
        Ok(())
    }

    /// Commits the cursor surface without attaching a buffer: what was set on it since (its
    /// viewport, say) applies to the buffer it has.
    pub fn commit_cursor_surface(&mut self) -> Result<(), ClientError> {
        self.cursor_surface()?.surface.commit();
        Ok(())
    }

    /// Attaches no buffer to the cursor surface and commits: it stays the cursor, with no
    /// pixel of its own.
    pub fn unmap_cursor_surface(&mut self) -> Result<(), ClientError> {
        let cursor = self.cursor_surface()?;
        cursor.surface.attach(None, 0, 0);
        cursor.surface.commit();
        Ok(())
    }

    /// Attaches the cursor surface's buffer again and commits.
    pub fn remap_cursor_surface(&mut self) -> Result<(), ClientError> {
        let cursor = self.cursor_surface()?;
        commit_buffer(&cursor.surface, &cursor.buffer.buffer);
        Ok(())
    }

    /// What the cursor surface was told to draw at.
    pub fn cursor_preferred_scales(&self) -> Result<PreferredScales, ClientError> {
        Ok(self.events.scales.told(&self.cursor_surface()?.surface))
    }

    /// The `wl_output.name` of each output the cursor surface is on (entered and not left),
    /// sorted.
    pub fn cursor_output_names(&self) -> Result<Vec<String>, ClientError> {
        Ok(self
            .events
            .entered_output_names(&self.cursor_surface()?.surface))
    }

    /// Requests a frame callback on the cursor surface and commits.
    pub fn request_cursor_frame(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let cursor = self.cursor_surface()?;
        cursor.surface.frame(&qh, CursorFrame);
        cursor.surface.commit();
        Ok(())
    }

    /// How many frame callbacks of the cursor surface are done.
    pub fn cursor_frames_done(&self) -> usize {
        self.events
            .cursor
            .surface
            .as_ref()
            .map_or(0, |c| c.frames_done)
    }

    /// Hides the cursor (`wl_pointer.set_cursor` without a surface), with the pointer's
    /// latest enter serial.
    pub fn hide_cursor(&mut self) -> Result<(), ClientError> {
        let serial = self.pointer_enter_serial()?;
        let (pointer, _) =
            self.events
                .seat_devices
                .pointer_entered()
                .ok_or(ClientError::MissingGlobal(
                    "a pointer that entered a surface",
                ))?;
        pointer.set_cursor(serial, None, 0, 0);
        Ok(())
    }

    /// Destroys the cursor surface (and its buffer).
    pub fn destroy_cursor_surface(&mut self) -> Result<(), ClientError> {
        let cursor = self
            .events
            .cursor
            .surface
            .take()
            .ok_or(ClientError::UnknownBuffer)?;
        cursor.surface.destroy();
        cursor.buffer.destroy();
        Ok(())
    }

    /// The serial of the pointer's latest enter, which the cursor is set with.
    pub fn pointer_enter_serial(&self) -> Result<u32, ClientError> {
        self.events
            .seat_devices
            .pointer_entered()
            .map(|(_, serial)| serial)
            .ok_or(ClientError::MissingGlobal(
                "a pointer that entered a surface",
            ))
    }

    fn cursor_surface(&self) -> Result<&CursorSurface, ClientError> {
        self.events
            .cursor
            .surface
            .as_ref()
            .ok_or(ClientError::UnknownBuffer)
    }
}

impl Dispatch<WlCallback, CursorFrame> for Events {
    fn event(
        events: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &CursorFrame,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event
            && let Some(cursor) = &mut events.cursor.surface
        {
            cursor.frames_done += 1;
        }
    }
}

delegate_noop!(Events: ignore WpCursorShapeManagerV1);
delegate_noop!(Events: ignore WpCursorShapeDeviceV1);
