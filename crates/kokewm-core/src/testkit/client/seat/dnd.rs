// SPDX-License-Identifier: GPL-3.0-or-later
//! Drag and drop as a [`TestClient`] does it: a drag from one of its toplevels (with an
//! icon or without), and the drags offered to its surfaces, which it accepts in one mime
//! type (or not at all) and takes the data of when they are dropped.

use std::os::fd::{AsFd, OwnedFd};
#[cfg(all(test, feature = "gpu-tests"))]
use std::os::unix::fs::FileExt as _;

use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_data_device;
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::super::{
    BUFFER_HEIGHT, BUFFER_WIDTH, ClientError, ClientToplevel, Events, PreferredScales, ShmBuffer,
    ShmContents, TestClient, commit_buffer,
};

/// What a [`TestClient`]'s data device was told of a drag over its surfaces.
#[derive(Clone, Debug, PartialEq)]
pub enum DragEvent {
    /// A drag entered `surface` at (`x`, `y`) in its coordinates, offering `mime_types`.
    Enter {
        /// The surface.
        surface: Option<ClientToplevel>,
        /// Where, across.
        x: f64,
        /// Where, down.
        y: f64,
        /// The mime types the drag's source offers.
        mime_types: Vec<String>,
    },
    /// The drag moved to (`x`, `y`) on the surface it is over.
    Motion {
        /// Where, across.
        x: f64,
        /// Where, down.
        y: f64,
    },
    /// The drag left the surface.
    Leave,
    /// The drag was dropped on the surface.
    Drop,
}

/// What a [`TestClient`]'s drag source was told.
#[derive(Clone, Debug, PartialEq)]
pub enum SourceEvent {
    /// The surface under the drag accepts it in a mime type, or in none.
    Target(Option<String>),
    /// The action the drop would carry out (bits of `wl_data_device_manager.dnd_action`).
    Action(u32),
    /// The drag was dropped on a surface that accepts it.
    DropPerformed,
    /// The surface it was dropped on took the data.
    Finished,
    /// The drag is over without a transfer.
    Cancelled,
}

/// What a client holds of drag and drop.
#[derive(Default)]
pub(super) struct Drags {
    /// The source of the client's drag, until it ends.
    source: Option<WlDataSource>,
    /// The source made ahead for the client's next drag.
    prepared: Option<WlDataSource>,
    /// The icon of the client's latest drag and its buffer.
    icon: Option<(WlSurface, ShmBuffer)>,
    /// What the client's drag sources were told, in order.
    source_events: Vec<SourceEvent>,
    /// The mime type the client accepts the drags offered to it in.
    accepts: Option<String>,
    /// The offer of the drag over the client's surfaces, or of the drop it takes the data
    /// of.
    offer: Option<WlDataOffer>,
    /// The drag over the client's surfaces was dropped there.
    dropped: bool,
    events: Vec<DragEvent>,
    /// The frame callbacks of drag icons answered.
    icon_frames_done: usize,
}

/// The user data of a frame callback of a drag icon.
pub(super) struct IconFrame;

impl TestClient {
    /// Starts a drag of `data` in `mime_type` (copy or move) from `origin`, as a client does
    /// while the pointer's button it pressed there is down: the drag takes the serial of
    /// the latest press. With `icon`, a 64x48 surface is the drag's icon. The data device
    /// must exist ([`Self::create_data_device`]).
    pub fn start_drag(
        &mut self,
        origin: ClientToplevel,
        mime_type: &str,
        data: &[u8],
        icon: bool,
    ) -> Result<(), ClientError> {
        let serial = self.events.seat_devices.button_serial.unwrap_or(0);
        self.start_drag_with_serial(origin, mime_type, data, icon, serial)
    }

    /// As [`Self::start_drag`], on the press of `serial` (another client's, say).
    pub fn start_drag_with_serial(
        &mut self,
        origin: ClientToplevel,
        mime_type: &str,
        data: &[u8],
        icon: bool,
        serial: u32,
    ) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let events = &mut self.events;
        let device = events
            .seat_devices
            .data_device
            .clone()
            .ok_or(ClientError::MissingGlobal("a wl_data_device"))?;
        let manager = events
            .data_device_manager
            .clone()
            .ok_or(ClientError::MissingGlobal("wl_data_device_manager"))?;
        let origin = events
            .toplevel(origin)
            .ok_or(ClientError::UnknownToplevel)?
            .surface
            .clone();
        let icon = if icon {
            let surface = events.compositor()?.create_surface(&qh, ());
            let id = events.next_shm_id();
            let buffer = ShmBuffer::new(&events.shm()?, &qh, ShmContents::Zero, id)?;
            Some((surface, buffer))
        } else {
            None
        };
        let source = events
            .seat_devices
            .drags
            .prepared
            .take()
            .unwrap_or_else(|| new_source(&manager, &qh, mime_type));
        device.start_drag(
            Some(&source),
            &origin,
            icon.as_ref().map(|(surface, _)| surface),
            serial,
        );
        if let Some((surface, buffer)) = &icon {
            commit_buffer(surface, &buffer.buffer);
        }
        let devices = &mut events.seat_devices;
        devices.sources.push((source.clone(), data.to_vec()));
        devices.drags.source = Some(source);
        if let Some((surface, buffer)) = std::mem::replace(&mut devices.drags.icon, icon) {
            surface.destroy();
            buffer.destroy();
        }
        Ok(())
    }

    /// Makes the source of the client's next drag, offering `mime_type`.
    #[cfg(test)]
    pub(crate) fn prepare_drag_source(&mut self, mime_type: &str) -> Result<(), ClientError> {
        let manager = self
            .events
            .data_device_manager
            .as_ref()
            .ok_or(ClientError::MissingGlobal("wl_data_device_manager"))?;
        let source = new_source(manager, &self.queue.handle(), mime_type);
        self.events.seat_devices.drags.prepared = Some(source);
        Ok(())
    }

    /// The source of the client's next drag if it was made ahead, else of the one going on.
    #[cfg(test)]
    pub(crate) fn drag_source(&self) -> Option<WlDataSource> {
        let drags = &self.events.seat_devices.drags;
        drags.prepared.as_ref().or(drags.source.as_ref()).cloned()
    }

    /// Moves the icon of the client's latest drag by (`dx`, `dy`), with a new attach of its
    /// buffer: `wl_surface.offset` from wl_compositor v5 on, the attach's offset before.
    pub fn offset_drag_icon(&mut self, dx: i32, dy: i32) -> Result<(), ClientError> {
        let (surface, buffer) = self
            .events
            .seat_devices
            .drags
            .icon
            .as_ref()
            .ok_or(ClientError::MissingGlobal("a drag icon"))?;
        // From wl_compositor v5 on, attach takes no offset: wl_surface.offset does.
        if surface.version() >= 5 {
            surface.attach(Some(&buffer.buffer), 0, 0);
            surface.offset(dx, dy);
        } else {
            surface.attach(Some(&buffer.buffer), dx, dy);
        }
        surface.damage(0, 0, BUFFER_WIDTH, BUFFER_HEIGHT);
        surface.commit();
        Ok(())
    }

    /// Fills the icon of the client's latest drag with `pixel` (its B, G, R and A bytes) and
    /// commits it.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn fill_drag_icon(&mut self, pixel: [u8; 4]) -> Result<(), ClientError> {
        let (surface, buffer) = self
            .events
            .seat_devices
            .drags
            .icon
            .as_ref()
            .ok_or(ClientError::MissingGlobal("a drag icon"))?;
        let bytes = buffer.file.metadata().map_err(ClientError::Buffer)?.len();
        let pixels = pixel.repeat(usize::try_from(bytes / 4).unwrap_or(0));
        (buffer.file.write_all_at(&pixels, 0)).map_err(ClientError::Buffer)?;
        commit_buffer(surface, &buffer.buffer);
        Ok(())
    }

    /// Requests a frame callback on the icon of the client's latest drag and commits it
    /// (nothing else changes).
    pub fn request_drag_icon_frame(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let (surface, _) = self
            .events
            .seat_devices
            .drags
            .icon
            .as_ref()
            .ok_or(ClientError::MissingGlobal("a drag icon"))?;
        surface.frame(&qh, IconFrame);
        surface.commit();
        Ok(())
    }

    /// The frame callbacks of drag icons answered so far.
    pub fn drag_icon_frames_done(&self) -> usize {
        self.events.seat_devices.drags.icon_frames_done
    }

    /// What the icon of the client's latest drag was told to draw at.
    pub fn drag_icon_preferred_scales(&self) -> Result<PreferredScales, ClientError> {
        let (surface, _) = self
            .events
            .seat_devices
            .drags
            .icon
            .as_ref()
            .ok_or(ClientError::MissingGlobal("a drag icon"))?;
        Ok(self.events.scales.told(surface))
    }

    /// The `wl_output.name` of each output the icon of the client's latest drag is on
    /// (entered and not left), sorted.
    pub fn drag_icon_output_names(&self) -> Result<Vec<String>, ClientError> {
        let (surface, _) = self
            .events
            .seat_devices
            .drags
            .icon
            .as_ref()
            .ok_or(ClientError::MissingGlobal("a drag icon"))?;
        Ok(self.events.entered_output_names(surface))
    }

    /// Destroys the source of the client's drag, as a client does to cancel the drag.
    pub fn destroy_drag_source(&mut self) -> Result<(), ClientError> {
        let devices = &mut self.events.seat_devices;
        let source = devices
            .drags
            .source
            .take()
            .ok_or(ClientError::MissingGlobal("a drag source"))?;
        devices.sources.retain(|(s, _)| *s != source);
        source.destroy();
        Ok(())
    }

    /// Accepts the drags offered to the client from now on in `mime_type`, with the copy
    /// action.
    pub fn accept_drags(&mut self, mime_type: &str) {
        self.events.seat_devices.drags.accepts = Some(mime_type.to_owned());
    }

    /// What the data device was told of drags over the client's surfaces, in order.
    pub fn drag_events(&self) -> &[DragEvent] {
        &self.events.seat_devices.drags.events
    }

    /// What the client's drag sources were told, in order.
    pub fn source_events(&self) -> &[SourceEvent] {
        &self.events.seat_devices.drags.source_events
    }

    /// Asks for the data of the drag dropped on the client in `mime_type`: the drag's
    /// source writes it into the returned pipe (non-blocking) and closes it once the
    /// fixture pumps both clients.
    pub fn receive_drop(&mut self, mime_type: &str) -> Result<OwnedFd, ClientError> {
        let drags = &self.events.seat_devices.drags;
        let offer = drags
            .offer
            .as_ref()
            .filter(|_| drags.dropped)
            .ok_or(ClientError::MissingGlobal("a drop"))?;
        let (read, write) = rustix::pipe::pipe_with(
            rustix::pipe::PipeFlags::CLOEXEC | rustix::pipe::PipeFlags::NONBLOCK,
        )
        .map_err(|e| ClientError::Buffer(e.into()))?;
        offer.receive(mime_type.into(), write.as_fd());
        Ok(read)
    }

    /// Tells the source of the drop that the client is done with the data, and lets the
    /// drop's offer go.
    pub fn finish_drop(&mut self) -> Result<(), ClientError> {
        self.end_drop(true)
    }

    /// Lets the drop's offer go without a word: the client could not take the data.
    #[cfg(test)]
    pub(crate) fn abandon_drop(&mut self) -> Result<(), ClientError> {
        self.end_drop(false)
    }

    fn end_drop(&mut self, finished: bool) -> Result<(), ClientError> {
        let devices = &mut self.events.seat_devices;
        let drags = &mut devices.drags;
        let offer = drags
            .offer
            .take()
            .filter(|_| drags.dropped)
            .ok_or(ClientError::MissingGlobal("a drop"))?;
        drags.dropped = false;
        if finished {
            offer.finish();
        }
        offer.destroy();
        devices.offers.retain(|(o, _)| *o != offer);
        Ok(())
    }
}

/// A source of a drag in `mime_type` (copy or move).
fn new_source(
    manager: &WlDataDeviceManager,
    qh: &QueueHandle<Events>,
    mime_type: &str,
) -> WlDataSource {
    let source = manager.create_data_source(qh, ());
    source.offer(mime_type.into());
    source.set_actions(DndAction::Copy | DndAction::Move);
    source
}

impl Events {
    /// Follows the drag events of the data device: a drag that enters is accepted if the
    /// client accepts drags, and its offer is let go when it leaves without a drop.
    pub(super) fn follow_drag(&mut self, event: wl_data_device::Event) {
        let event = match event {
            wl_data_device::Event::Enter {
                serial,
                surface,
                x,
                y,
                id,
            } => {
                let devices = &mut self.seat_devices;
                let mime_types = id
                    .as_ref()
                    .and_then(|offer| devices.offers.iter().find(|(o, _)| o == offer))
                    .map(|(_, types)| types.clone())
                    .unwrap_or_default();
                if let (Some(offer), Some(mime_type)) = (&id, &devices.drags.accepts) {
                    offer.accept(serial, Some(mime_type.clone()));
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                }
                devices.drags.offer = id;
                devices.drags.dropped = false;
                DragEvent::Enter {
                    surface: self.toplevel_of(&surface),
                    x,
                    y,
                    mime_types,
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => DragEvent::Motion { x, y },
            wl_data_device::Event::Leave => {
                let devices = &mut self.seat_devices;
                if !devices.drags.dropped
                    && let Some(offer) = devices.drags.offer.take()
                {
                    devices.offers.retain(|(o, _)| *o != offer);
                    offer.destroy();
                }
                DragEvent::Leave
            }
            wl_data_device::Event::Drop => {
                self.seat_devices.drags.dropped = true;
                DragEvent::Drop
            }
            _ => return,
        };
        self.seat_devices.drags.events.push(event);
    }

    /// Records what the source of the client's drag was told. The drag ends with the
    /// finish (the client then lets the source go) or the cancel (which lets it go with
    /// the selection's sources).
    pub(super) fn follow_drag_source(
        &mut self,
        source: &WlDataSource,
        event: &wl_data_source::Event,
    ) {
        let devices = &mut self.seat_devices;
        if devices.drags.source.as_ref() != Some(source) {
            return;
        }
        let event = match event {
            wl_data_source::Event::Target { mime_type } => SourceEvent::Target(mime_type.clone()),
            wl_data_source::Event::Action { dnd_action } => SourceEvent::Action(match dnd_action {
                WEnum::Value(action) => action.bits(),
                WEnum::Unknown(bits) => *bits,
            }),
            wl_data_source::Event::DndDropPerformed => SourceEvent::DropPerformed,
            wl_data_source::Event::DndFinished => {
                devices.sources.retain(|(s, _)| s != source);
                source.destroy();
                SourceEvent::Finished
            }
            wl_data_source::Event::Cancelled => SourceEvent::Cancelled,
            _ => return,
        };
        if matches!(event, SourceEvent::Finished | SourceEvent::Cancelled) {
            devices.drags.source = None;
        }
        devices.drags.source_events.push(event);
    }
}

impl Dispatch<WlCallback, IconFrame> for Events {
    fn event(
        events: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        _: &IconFrame,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            events.seat_devices.drags.icon_frames_done += 1;
        }
    }
}
