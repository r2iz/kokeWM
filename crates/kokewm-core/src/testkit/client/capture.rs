// SPDX-License-Identifier: GPL-3.0-or-later
//! ext-image-capture-source and ext-image-copy-capture as a [`TestClient`] uses them (grim,
//! xdpw): a source of an output or of a toplevel of the toplevel list, a capture session of
//! it (or a cursor session and its capture session), the constraints the session is told,
//! and frames captured into shm buffers.

use wayland_client::protocol::wl_shm;
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_image_capture_source_v1::ExtImageCaptureSourceV1;
use wayland_protocols::ext::image_capture_source::v1::client::ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1;
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_cursor_session_v1::{
    self, ExtImageCopyCaptureCursorSessionV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_frame_v1::{
    self, ExtImageCopyCaptureFrameV1,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_manager_v1::{
    ExtImageCopyCaptureManagerV1, Options,
};
use wayland_protocols::ext::image_copy_capture::v1::client::ext_image_copy_capture_session_v1::{
    self, ExtImageCopyCaptureSessionV1,
};

use super::{ClientError, Events, ShmBuffer, ShmContents, TestClient};

/// A capture session of a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientCapture(usize);

/// A frame of a capture session of a [`TestClient`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientCaptureFrame(usize);

/// What a capture session was told of the buffers it takes, as of its latest `done`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureConstraints {
    /// The buffer size (`buffer_size`).
    pub size: Option<(u32, u32)>,
    /// The shm formats, in the order told.
    pub shm_formats: Vec<wl_shm::Format>,
    /// The dmabuf device, if one was told.
    pub dmabuf_device: Option<u64>,
    /// The dmabuf formats (fourcc codes), in the order told.
    pub dmabuf_formats: Vec<u32>,
    /// How many `done` events came.
    pub dones: usize,
    /// The session was stopped (`stopped`).
    pub stopped: bool,
}

/// What a cursor session was told of the cursor on its source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CursorTold {
    /// The cursor is on the source (`enter`, until `leave`).
    pub on: bool,
    /// The hotspot's position in the source's buffer (`position`).
    pub position: Option<(i32, i32)>,
    /// The hotspot in the cursor's buffer (`hotspot`).
    pub hotspot: Option<(i32, i32)>,
    /// The events, in the order they came.
    pub events: Vec<CursorEvent>,
}

/// An event of a cursor session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorEvent {
    /// `enter`.
    Enter,
    /// `leave`.
    Leave,
    /// `position`.
    Position,
    /// `hotspot`.
    Hotspot,
}

/// Where a capture frame stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureFrameState {
    /// Neither `ready` nor `failed` came yet.
    Pending,
    /// `ready` came.
    Ready,
    /// `failed` came, with this reason (`failure_reason`).
    Failed(u32),
}

/// The capture globals, sessions and frames of a client.
#[derive(Default)]
pub(super) struct CaptureObjects {
    pub(super) output_sources: Option<ExtOutputImageCaptureSourceManagerV1>,
    pub(super) toplevel_sources: Option<ExtForeignToplevelImageCaptureSourceManagerV1>,
    pub(super) manager: Option<ExtImageCopyCaptureManagerV1>,
    /// The sessions, with their constraints as of the latest `done`, and since.
    sessions: Vec<(
        ExtImageCopyCaptureSessionV1,
        CaptureConstraints,
        CaptureConstraints,
    )>,
    /// The cursor sessions (kept alive), with the capture each gave first and what each was
    /// told of the cursor.
    cursor_sessions: Vec<(
        ExtImageCopyCaptureCursorSessionV1,
        ClientCapture,
        CursorTold,
    )>,
    /// The frames, their buffers (kept alive) and where they stand.
    frames: Vec<CaptureFrame>,
}

/// A frame of a client, the buffer attached to it (kept alive), where it stands, and how
/// many `ready` and `failed` events came, with what the frame was told before `ready`.
struct CaptureFrame {
    object: ExtImageCopyCaptureFrameV1,
    buffer: Option<ShmBuffer>,
    state: CaptureFrameState,
    outcomes: usize,
    told: ReadyFrame,
}

/// What a frame was told before its `ready`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadyFrame {
    /// The `damage` rectangles: x, y, width and height.
    pub damage: Vec<(i32, i32, i32, i32)>,
    /// The `transform` (wl_output's).
    pub transform: Option<u32>,
    /// The `presentation_time` (CLOCK_MONOTONIC).
    pub presented: Option<std::time::Duration>,
}

impl TestClient {
    /// Captures the bound output named `output`, painting the cursors into the frames if
    /// `paint_cursors`.
    pub fn capture_output(
        &mut self,
        output: &str,
        paint_cursors: bool,
    ) -> Result<ClientCapture, ClientError> {
        let source = self.output_source(output)?;
        let options = if paint_cursors {
            Options::PaintCursors
        } else {
            Options::empty()
        };
        self.capture_source(&source, options)
    }

    /// Captures the `index`th toplevel the toplevel list told of (bind the list first).
    pub fn capture_foreign_toplevel(&mut self, index: usize) -> Result<ClientCapture, ClientError> {
        let source = self.foreign_toplevel_source(index)?;
        self.capture_source(&source, Options::empty())
    }

    /// Captures the pointer's cursor on the bound output named `output`: a cursor session,
    /// and the capture session it gives.
    pub fn capture_cursor(&mut self, output: &str) -> Result<ClientCapture, ClientError> {
        let source = self.output_source(output)?;
        self.capture_cursor_of(&source)
    }

    /// Captures the pointer's cursor on the `index`th toplevel the toplevel list told of
    /// (bind the list first): a cursor session, and the capture session it gives.
    pub fn capture_foreign_toplevel_cursor(
        &mut self,
        index: usize,
    ) -> Result<ClientCapture, ClientError> {
        let source = self.foreign_toplevel_source(index)?;
        self.capture_cursor_of(&source)
    }

    /// A cursor session of the pointer on `source`, and the capture session it gives.
    fn capture_cursor_of(
        &mut self,
        source: &ExtImageCaptureSourceV1,
    ) -> Result<ClientCapture, ClientError> {
        let manager = self.copy_capture_manager()?;
        let pointer = self
            .events
            .seat_devices
            .pointer()
            .cloned()
            .ok_or(ClientError::MissingGlobal("wl_pointer"))?;
        let qh = self.queue.handle();
        let key = self.events.capture.sessions.len();
        let cursor = manager.create_pointer_cursor_session(source, &pointer, &qh, key);
        let session = cursor.get_capture_session(&qh, key);
        self.events.capture.cursor_sessions.push((
            cursor,
            ClientCapture(key),
            CursorTold::default(),
        ));
        self.events.capture.sessions.push((
            session,
            CaptureConstraints::default(),
            CaptureConstraints::default(),
        ));
        Ok(ClientCapture(key))
    }

    /// Asks the cursor session of `capture` (made by [`Self::capture_cursor`]) for its
    /// capture session once more: a protocol error (`duplicate_session`).
    pub fn get_cursor_capture_session_again(
        &mut self,
        capture: ClientCapture,
    ) -> Result<(), ClientError> {
        let cursor = self
            .events
            .capture
            .cursor_sessions
            .iter()
            .find(|(_, of, _)| *of == capture)
            .map(|(cursor, _, _)| cursor.clone())
            .ok_or(ClientError::UnknownToplevel)?;
        let key = self.events.capture.sessions.len();
        let session = cursor.get_capture_session(&self.queue.handle(), key);
        self.events.capture.sessions.push((
            session,
            CaptureConstraints::default(),
            CaptureConstraints::default(),
        ));
        Ok(())
    }

    /// What `capture` was told of its buffers, as of its latest `done`.
    pub fn capture_constraints(&self, capture: ClientCapture) -> Option<&CaptureConstraints> {
        self.events
            .capture
            .sessions
            .get(capture.0)
            .map(|(_, done, _)| done)
    }

    /// Whether `capture` was stopped.
    pub fn capture_stopped(&self, capture: ClientCapture) -> bool {
        self.events
            .capture
            .sessions
            .get(capture.0)
            .is_some_and(|(_, _, pending)| pending.stopped)
    }

    /// Creates a frame of `capture` without capturing it.
    pub fn create_capture_frame(
        &mut self,
        capture: ClientCapture,
    ) -> Result<ClientCaptureFrame, ClientError> {
        let session = self
            .events
            .capture
            .sessions
            .get(capture.0)
            .map(|(session, _, _)| session.clone())
            .ok_or(ClientError::UnknownToplevel)?;
        let key = self.events.capture.frames.len();
        let object = session.create_frame(&self.queue.handle(), key);
        self.events.capture.frames.push(CaptureFrame {
            object,
            buffer: None,
            state: CaptureFrameState::Pending,
            outcomes: 0,
            told: ReadyFrame::default(),
        });
        Ok(ClientCaptureFrame(key))
    }

    /// Captures a frame of `capture` into a new ARGB8888 shm buffer of `width` x `height`,
    /// all of it damaged.
    pub fn capture_frame(
        &mut self,
        capture: ClientCapture,
        width: i32,
        height: i32,
    ) -> Result<ClientCaptureFrame, ClientError> {
        let frame = self.create_capture_frame(capture)?;
        self.attach_capture_buffer(frame, width, height)?;
        self.capture_created_frame(frame)?;
        Ok(frame)
    }

    /// Captures a frame of `capture` into the created dmabuf `buffer`, all of it damaged.
    pub fn capture_frame_into(
        &mut self,
        capture: ClientCapture,
        buffer: super::ClientBuffer,
        size: (i32, i32),
    ) -> Result<ClientCaptureFrame, ClientError> {
        let wl_buffer = self.events.created_dmabuf(buffer)?;
        let frame = self.create_capture_frame(capture)?;
        let entry = self
            .events
            .capture
            .frames
            .get_mut(frame.0)
            .ok_or(ClientError::UnknownBuffer)?;
        entry.object.attach_buffer(&wl_buffer);
        entry.object.damage_buffer(0, 0, size.0, size.1);
        entry.object.capture();
        Ok(frame)
    }

    /// Captures a frame of `capture` into a single-pixel buffer.
    #[cfg(test)]
    pub(crate) fn capture_frame_into_pixel(
        &mut self,
        capture: ClientCapture,
    ) -> Result<ClientCaptureFrame, ClientError> {
        let buffer = self.pixel_buffer([u32::MAX; 4])?;
        let frame = self.create_capture_frame(capture)?;
        let entry = self
            .events
            .capture
            .frames
            .get_mut(frame.0)
            .ok_or(ClientError::UnknownBuffer)?;
        entry.object.attach_buffer(&buffer);
        entry.object.damage_buffer(0, 0, 1, 1);
        entry.object.capture();
        Ok(frame)
    }

    /// Attaches a new ARGB8888 shm buffer of `width` x `height` to `frame`, all of it
    /// damaged, without capturing it.
    pub fn attach_capture_buffer(
        &mut self,
        frame: ClientCaptureFrame,
        width: i32,
        height: i32,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let shm = self.events.shm()?;
        let id = self.events.next_shm_id();
        let stride = width.checked_mul(4).ok_or(ClientError::UnknownBuffer)?;
        let buffer = ShmBuffer::new(
            &shm,
            &qh,
            ShmContents::Sparse {
                width,
                height,
                stride,
            },
            id,
        )?;
        let entry = self
            .events
            .capture
            .frames
            .get_mut(frame.0)
            .ok_or(ClientError::UnknownBuffer)?;
        entry.object.attach_buffer(&buffer.buffer);
        entry.object.damage_buffer(0, 0, width, height);
        entry.buffer = Some(buffer);
        Ok(())
    }

    /// Sends `capture` on `frame` (made by [`Self::create_capture_frame`]).
    pub fn capture_created_frame(&mut self, frame: ClientCaptureFrame) -> Result<(), ClientError> {
        self.events
            .capture
            .frames
            .get(frame.0)
            .ok_or(ClientError::UnknownBuffer)?
            .object
            .capture();
        Ok(())
    }

    /// Where `frame` stands.
    pub fn capture_frame_state(&self, frame: ClientCaptureFrame) -> Option<CaptureFrameState> {
        self.events
            .capture
            .frames
            .get(frame.0)
            .map(|entry| entry.state)
    }

    /// What `frame` was told before its `ready` (its damage, transform and time).
    pub fn capture_frame_told(&self, frame: ClientCaptureFrame) -> Option<&ReadyFrame> {
        self.events
            .capture
            .frames
            .get(frame.0)
            .map(|entry| &entry.told)
    }

    /// The bytes of `frame`'s shm buffer's pool, as the compositor wrote them.
    pub fn capture_frame_pixels(&self, frame: ClientCaptureFrame) -> Option<Vec<u8>> {
        use std::os::unix::fs::FileExt as _;
        let buffer = self.events.capture.frames.get(frame.0)?.buffer.as_ref()?;
        let len = usize::try_from(buffer.file.metadata().ok()?.len()).ok()?;
        let mut bytes = vec![0; len];
        buffer.file.read_exact_at(&mut bytes, 0).ok()?;
        Some(bytes)
    }

    /// How many `ready` and `failed` events `frame` got (one at most, by the protocol).
    pub fn capture_frame_outcomes(&self, frame: ClientCaptureFrame) -> usize {
        self.events
            .capture
            .frames
            .get(frame.0)
            .map_or(0, |entry| entry.outcomes)
    }

    /// Destroys `frame` (its buffer is kept).
    pub fn destroy_capture_frame(&mut self, frame: ClientCaptureFrame) {
        if let Some(entry) = self.events.capture.frames.get(frame.0) {
            entry.object.destroy();
        }
    }

    /// Destroys `capture`'s session.
    pub fn destroy_capture(&mut self, capture: ClientCapture) {
        if let Some((session, _, _)) = self.events.capture.sessions.get(capture.0) {
            session.destroy();
        }
    }

    /// Destroys the cursor session that gave `capture` (made by [`Self::capture_cursor`]),
    /// leaving `capture` itself.
    pub fn destroy_cursor_session(&mut self, capture: ClientCapture) {
        if let Some((cursor, _, _)) = self
            .events
            .capture
            .cursor_sessions
            .iter()
            .find(|(_, of, _)| *of == capture)
        {
            cursor.destroy();
        }
    }

    /// What the cursor session that gave `capture` (made by [`Self::capture_cursor`]) was
    /// told of the cursor.
    pub fn cursor_capture_told(&self, capture: ClientCapture) -> Option<&CursorTold> {
        self.events
            .capture
            .cursor_sessions
            .iter()
            .find(|(_, of, _)| *of == capture)
            .map(|(_, _, told)| told)
    }

    /// A capture source of the `index`th toplevel the toplevel list told of.
    fn foreign_toplevel_source(
        &self,
        index: usize,
    ) -> Result<ExtImageCaptureSourceV1, ClientError> {
        let handle = self.foreign_handle(index)?;
        let manager =
            self.events
                .capture
                .toplevel_sources
                .clone()
                .ok_or(ClientError::MissingGlobal(
                    "ext_foreign_toplevel_image_capture_source_manager_v1",
                ))?;
        Ok(manager.create_source(&handle, &self.queue.handle(), ()))
    }

    fn output_source(&self, output: &str) -> Result<ExtImageCaptureSourceV1, ClientError> {
        let wl_output = self
            .events
            .outputs
            .iter()
            .find(|bound| bound.name.as_deref() == Some(output))
            .map(|bound| bound.output.clone())
            .ok_or(ClientError::UnknownOutput)?;
        let manager =
            self.events
                .capture
                .output_sources
                .clone()
                .ok_or(ClientError::MissingGlobal(
                    "ext_output_image_capture_source_manager_v1",
                ))?;
        Ok(manager.create_source(&wl_output, &self.queue.handle(), ()))
    }

    fn copy_capture_manager(&self) -> Result<ExtImageCopyCaptureManagerV1, ClientError> {
        self.events
            .capture
            .manager
            .clone()
            .ok_or(ClientError::MissingGlobal(
                "ext_image_copy_capture_manager_v1",
            ))
    }

    fn capture_source(
        &mut self,
        source: &ExtImageCaptureSourceV1,
        options: Options,
    ) -> Result<ClientCapture, ClientError> {
        let manager = self.copy_capture_manager()?;
        let key = self.events.capture.sessions.len();
        let session = manager.create_session(source, options, &self.queue.handle(), key);
        self.events.capture.sessions.push((
            session,
            CaptureConstraints::default(),
            CaptureConstraints::default(),
        ));
        Ok(ClientCapture(key))
    }
}

delegate_noop!(Events: ignore ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Events: ignore ExtForeignToplevelImageCaptureSourceManagerV1);
delegate_noop!(Events: ignore ExtImageCaptureSourceV1);
delegate_noop!(Events: ignore ExtImageCopyCaptureManagerV1);

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((_, done, pending)) = events.capture.sessions.get_mut(*key) else {
            return;
        };
        match event {
            ext_image_copy_capture_session_v1::Event::BufferSize { width, height } => {
                pending.size = Some((width, height));
            }
            ext_image_copy_capture_session_v1::Event::ShmFormat {
                format: WEnum::Value(format),
            } => pending.shm_formats.push(format),
            ext_image_copy_capture_session_v1::Event::DmabufDevice { device } => {
                pending.dmabuf_device = device.try_into().ok().map(u64::from_ne_bytes);
            }
            ext_image_copy_capture_session_v1::Event::DmabufFormat { format, .. } => {
                pending.dmabuf_formats.push(format);
            }
            ext_image_copy_capture_session_v1::Event::Done => {
                pending.dones += 1;
                *done = pending.clone();
                // The next constraints are told whole.
                pending.shm_formats.clear();
                pending.dmabuf_formats.clear();
            }
            ext_image_copy_capture_session_v1::Event::Stopped => {
                pending.stopped = true;
                done.stopped = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ExtImageCopyCaptureCursorSessionV1,
        event: ext_image_copy_capture_cursor_session_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((_, _, told)) = events
            .capture
            .cursor_sessions
            .iter_mut()
            .find(|(_, of, _)| of.0 == *key)
        else {
            return;
        };
        match event {
            ext_image_copy_capture_cursor_session_v1::Event::Enter => {
                told.on = true;
                told.events.push(CursorEvent::Enter);
            }
            ext_image_copy_capture_cursor_session_v1::Event::Leave => {
                told.on = false;
                told.position = None;
                told.events.push(CursorEvent::Leave);
            }
            ext_image_copy_capture_cursor_session_v1::Event::Position { x, y } => {
                told.position = Some((x, y));
                told.events.push(CursorEvent::Position);
            }
            ext_image_copy_capture_cursor_session_v1::Event::Hotspot { x, y } => {
                told.hotspot = Some((x, y));
                told.events.push(CursorEvent::Hotspot);
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, usize> for Events {
    fn event(
        events: &mut Self,
        _: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        key: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(entry) = events.capture.frames.get_mut(*key) else {
            return;
        };
        match event {
            ext_image_copy_capture_frame_v1::Event::Ready => {
                entry.state = CaptureFrameState::Ready;
                entry.outcomes += 1;
            }
            ext_image_copy_capture_frame_v1::Event::Failed { reason } => {
                entry.state = CaptureFrameState::Failed(reason.into());
                entry.outcomes += 1;
            }
            ext_image_copy_capture_frame_v1::Event::Damage {
                x,
                y,
                width,
                height,
            } => entry.told.damage.push((x, y, width, height)),
            ext_image_copy_capture_frame_v1::Event::Transform { transform } => {
                entry.told.transform = Some(transform.into());
            }
            ext_image_copy_capture_frame_v1::Event::PresentationTime {
                tv_sec_hi,
                tv_sec_lo,
                tv_nsec,
            } => {
                let secs = (u64::from(tv_sec_hi) << 32) | u64::from(tv_sec_lo);
                entry.told.presented = Some(std::time::Duration::new(secs, tv_nsec));
            }
            _ => {}
        }
    }
}
