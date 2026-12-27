// SPDX-License-Identifier: GPL-3.0-or-later
//! What the clients get of the fingers (wl_touch), through Smithay's touch handle.
//!
//! The handle knows a finger by its number, and has rules of its own that this module keeps:
//! - Its own grab gives every finger to the surface of the first one: [`EachItsOwn`] does not.
//! - It counts a finger's motion from where the surface was as the finger came down
//!   ([`Held::began`]), and what the surface did since is taken off here.
//! - `frame` and `cancel` want something before them, and a cancel passes over the fingers
//!   that did nothing since the last frame, while it forgets the serials of every client's: a
//!   client that then asks for another wl_touch would panic it. [`cancel`] hands it something
//!   of every finger first, and takes all of them back at once.

use koke_geom::{GlobalLogical, Point};
use smithay::backend::input::{InputTime, TouchSlot};
use smithay::input::SeatHandler;
use smithay::input::touch::{
    DownEvent, GrabStartData, MotionEvent, OrientationEvent, ShapeEvent, TouchGrab,
    TouchInnerHandle, UpEvent,
};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, SERIAL_COUNTER, Serial};

use crate::app::State;
use crate::geom_bridge::global_point_f64_to_smithay;

/// What was sent since the clients' last frame.
#[derive(Default)]
pub(super) struct Unframed {
    any: bool,
    /// The fingers that went up: Smithay forgets whom it owes the frame once another finger
    /// has the number.
    lifted: Vec<u32>,
}

impl Unframed {
    pub(super) fn lifted(&self, id: u32) -> bool {
        self.lifted.contains(&id)
    }
}

/// A finger as the client of the surface it came down on has it.
pub(super) struct Held {
    pub(super) surface: WlSurface,
    /// Where the surface's (0, 0) was as the finger came down.
    began: Point<f64, GlobalLogical>,
    /// Where it was as the finger last moved.
    origin: Point<f64, GlobalLogical>,
    at: Point<f64, GlobalLogical>,
}

impl Held {
    /// The finger as Smithay has to be told of it, for the client to hear where it is on the
    /// surface as that is now.
    fn location(&self) -> smithay::utils::Point<f64, Logical> {
        global_point_f64_to_smithay(Point::new(
            self.at.x() - self.origin.x() + self.began.x(),
            self.at.y() - self.origin.y() + self.began.y(),
        ))
    }
}

/// Gives the seat fingers, for the clients to take.
pub(super) fn offer(state: &mut State) {
    let grab = || -> Box<dyn TouchGrab<State>> { Box::new(EachItsOwn::new()) };
    state.seat.seat.add_touch_with_default_grab(grab);
}

/// Takes the seat's fingers away: none is down any more.
pub(super) fn withdraw(state: &mut State) {
    state.seat.seat.remove_touch();
    state.input.touches.unframed = Unframed::default();
}

/// Whether the client of `surface` takes the fingers itself.
pub(super) fn takes_fingers(state: &State, surface: &WlSurface) -> bool {
    let touch = state.seat.seat.get_touch();
    touch
        .zip(surface.client())
        .is_some_and(|(touch, client)| touch.client_touch(&client).next().is_some())
}

/// A surface and where its (0, 0) is, for Smithay's pointer.
pub(super) type PointerFocus = (WlSurface, smithay::utils::Point<f64, Logical>);

/// Finger `id` comes down at `at` on `surface`, whose (0, 0) is at `origin`: what the client
/// holds from now on, where that is, and the serial it has for it.
pub(super) fn down(
    state: &mut State,
    id: u32,
    (surface, origin): (WlSurface, Point<f64, GlobalLogical>),
    at: Point<f64, GlobalLogical>,
    time_us: u64,
) -> (Held, PointerFocus, Serial) {
    let serial = SERIAL_COUNTER.next_serial();
    let focus = (surface.clone(), global_point_f64_to_smithay(origin));
    if let Some(touch) = state.seat.seat.get_touch() {
        let event = DownEvent {
            slot: slot(id),
            location: global_point_f64_to_smithay(at),
            serial,
            time: InputTime::from_micros(time_us),
        };
        touch.down(state, Some(focus.clone()), &event);
        state.input.touches.unframed.any = true;
    }
    let held = Held {
        surface,
        began: origin,
        origin,
        at,
    };
    (held, focus, serial)
}

/// Finger `id` is at `at`, and the (0, 0) of its surface at `origin`.
pub(super) fn moved(
    state: &mut State,
    id: u32,
    held: &mut Held,
    at: Point<f64, GlobalLogical>,
    origin: Option<Point<f64, GlobalLogical>>,
    time_us: u64,
) {
    held.origin = origin.unwrap_or(held.origin);
    held.at = at;
    stays(state, id, held, time_us);
}

fn stays(state: &mut State, id: u32, held: &Held, time_us: u64) {
    if let Some(touch) = state.seat.seat.get_touch() {
        let event = MotionEvent {
            slot: slot(id),
            location: held.location(),
            time: InputTime::from_micros(time_us),
        };
        touch.motion(state, None, &event);
        state.input.touches.unframed.any = true;
    }
}

/// Finger `id`, which a client holds, went up.
pub(super) fn up(state: &mut State, id: u32, time_us: u64) {
    if let Some(touch) = state.seat.seat.get_touch() {
        let event = UpEvent {
            slot: slot(id),
            serial: SERIAL_COUNTER.next_serial(),
            time: InputTime::from_micros(time_us),
        };
        touch.up(state, &event);
        let unframed = &mut state.input.touches.unframed;
        unframed.any = true;
        unframed.lifted.push(id);
    }
}

/// What the clients were told since the last frame is one event.
pub(super) fn frame(state: &mut State) {
    let unframed = std::mem::take(&mut state.input.touches.unframed);
    if unframed.any
        && let Some(touch) = state.seat.seat.get_touch()
    {
        touch.frame(state);
    }
}

/// Takes `fingers` back, which have to be all that the clients hold.
pub(super) fn cancel(state: &mut State, fingers: &[(u32, Held)], time_us: u64) {
    frame(state);
    if fingers.is_empty() {
        return;
    }
    for (id, held) in fingers {
        stays(state, *id, held, time_us);
    }
    state.input.touches.unframed = Unframed::default();
    if let Some(touch) = state.seat.seat.get_touch() {
        touch.cancel(state);
    }
}

fn slot(id: u32) -> TouchSlot {
    Some(id).into()
}

type Focus = (
    <State as SeatHandler>::TouchFocus,
    smithay::utils::Point<f64, Logical>,
);
type Handle<'a, 'b> = &'a mut TouchInnerHandle<'b, State>;

/// Gives each finger to the surface it came down on.
struct EachItsOwn {
    start: GrabStartData<State>,
}

impl EachItsOwn {
    fn new() -> Self {
        Self {
            start: GrabStartData {
                focus: None,
                slot: None.into(),
                location: (0.0, 0.0).into(),
            },
        }
    }
}

impl TouchGrab<State> for EachItsOwn {
    fn down(
        &mut self,
        data: &mut State,
        handle: Handle<'_, '_>,
        focus: Option<Focus>,
        event: &DownEvent,
    ) {
        handle.down(data, focus, event);
    }

    fn up(&mut self, data: &mut State, handle: Handle<'_, '_>, event: &UpEvent) {
        handle.up(data, event);
    }

    fn motion(
        &mut self,
        data: &mut State,
        handle: Handle<'_, '_>,
        focus: Option<Focus>,
        event: &MotionEvent,
    ) {
        handle.motion(data, focus, event);
    }

    fn frame(&mut self, data: &mut State, handle: Handle<'_, '_>) {
        handle.frame(data);
    }

    fn cancel(&mut self, data: &mut State, handle: Handle<'_, '_>) {
        handle.cancel(data);
    }

    fn shape(&mut self, data: &mut State, handle: Handle<'_, '_>, event: &ShapeEvent) {
        handle.shape(data, event);
    }

    fn orientation(&mut self, data: &mut State, handle: Handle<'_, '_>, event: &OrientationEvent) {
        handle.orientation(data, event);
    }

    fn start_data(&self) -> &GrabStartData<State> {
        &self.start
    }

    fn unset(&mut self, _data: &mut State) {}
}
