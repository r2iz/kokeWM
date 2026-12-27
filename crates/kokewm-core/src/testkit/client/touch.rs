// SPDX-License-Identifier: GPL-3.0-or-later
//! What the fingers do on the surfaces of a [`TestClient`] (wl_touch), once it takes them
//! ([`TestClient::take_touch`]): a client that does not gets the pointer in their stead.

use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_touch::{self, WlTouch};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};

use super::{ClientError, ClientSurface, Events, TestClient};

/// What the fingers did, each by the number the client has for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TouchSaid {
    /// A finger came down on a surface (`None`: one the client no longer has).
    Down(i32, Option<ClientSurface>, f64, f64),
    /// It is there on that surface.
    Motion(i32, f64, f64),
    /// It went up.
    Up(i32),
    /// What was said up to now is one event.
    Frame,
    /// Every finger is taken back.
    Cancel,
}

/// What a client holds of the fingers.
#[derive(Default)]
pub(super) struct ClientTouch {
    /// It follows the seat's capability.
    takes: bool,
    touch: Option<WlTouch>,
    said: Vec<TouchSaid>,
}

impl ClientTouch {
    /// Gets the wl_touch once the seat `has` one, and lets it go when the seat loses it.
    pub(super) fn follow(&mut self, seat: &WlSeat, has: bool, qh: &QueueHandle<Events>) {
        if !has && let Some(touch) = self.touch.take() {
            if touch.version() >= 3 {
                touch.release();
            }
        } else if has && self.takes && self.touch.is_none() {
            self.touch = Some(seat.get_touch(qh, ()));
        }
    }
}

impl TestClient {
    /// Takes the seat's fingers while it has any: they go to the client itself from now on.
    pub fn take_touch(&mut self) -> Result<(), ClientError> {
        let qh = self.queue.handle();
        let seat = self.events.seat.clone();
        let seat = seat.ok_or(ClientError::MissingGlobal("wl_seat"))?;
        let capabilities = self.events.seat_capabilities.unwrap_or_default();
        let has = capabilities & wayland_client::protocol::wl_seat::Capability::Touch.bits() != 0;
        self.events.touch.takes = true;
        self.events.touch.follow(&seat, has, &qh);
        Ok(())
    }

    /// Asks the seat for a wl_touch whatever its capabilities say, as no well-behaved
    /// client does.
    pub fn get_touch_regardless(&mut self) -> Result<(), ClientError> {
        let seat = self.events.seat.clone();
        let seat = seat.ok_or(ClientError::MissingGlobal("wl_seat"))?;
        self.events.touch.touch = Some(seat.get_touch(&self.queue.handle(), ()));
        Ok(())
    }

    /// Whether the client has a wl_touch.
    pub fn has_touch(&self) -> bool {
        self.events.touch.touch.is_some()
    }

    /// Takes what the fingers did so far, in order.
    pub fn take_touch_events(&mut self) -> Vec<TouchSaid> {
        std::mem::take(&mut self.events.touch.said)
    }
}

impl Dispatch<WlTouch, ()> for Events {
    fn event(
        events: &mut Self,
        _: &WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let said = match event {
            wl_touch::Event::Down {
                serial,
                surface,
                id,
                x,
                y,
                ..
            } => {
                events.seat_devices.pressed_as(serial);
                TouchSaid::Down(id, events.surface_of(&surface), x, y)
            }
            wl_touch::Event::Motion { id, x, y, .. } => TouchSaid::Motion(id, x, y),
            wl_touch::Event::Up { id, .. } => TouchSaid::Up(id),
            wl_touch::Event::Frame => TouchSaid::Frame,
            wl_touch::Event::Cancel => TouchSaid::Cancel,
            _ => return,
        };
        events.touch.said.push(said);
    }
}
