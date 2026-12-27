// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer's grab while a client's own tool, or finger, touches one of its surfaces.
//!
//! The client gets the press from its tool, not from the pointer, but asks for what follows
//! a press (a move or resize of its window, a drag, a popup's grab) by the press's serial,
//! which Smithay and kokeWM look for on the pointer. This grab stands for the press there:
//! it has its serial and its surface, and gives no client anything. It touches neither the
//! tool nor the pointer when it ends or is replaced: `super::check_hold` sees that it went, and
//! `touch::hand` for a finger.

use smithay::input::SeatHandler;
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent,
    GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
    GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab, PointerInnerHandle,
    RelativeMotionEvent,
};
use smithay::utils::{Logical, Point};

use crate::app::State;

/// Stands for the press of a tool or a finger on a surface until the pointer's buttons are all
/// up.
pub(in crate::app::input) struct ToolGrab {
    pub(in crate::app::input) start: GrabStartData<State>,
}

type Focus = (<State as SeatHandler>::PointerFocus, Point<f64, Logical>);
type Handle<'a, 'b> = &'a mut PointerInnerHandle<'b, State>;

impl PointerGrab<State> for ToolGrab {
    fn motion(
        &mut self,
        data: &mut State,
        handle: Handle<'_, '_>,
        _focus: Option<Focus>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
    }

    fn relative_motion(
        &mut self,
        data: &mut State,
        handle: Handle<'_, '_>,
        _focus: Option<Focus>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, None, event);
    }

    fn button(&mut self, data: &mut State, handle: Handle<'_, '_>, event: &ButtonEvent) {
        if handle.current_pressed().is_empty() {
            handle.unset_grab(self, data, event.serial, event.time, false);
        }
    }

    fn axis(&mut self, _data: &mut State, _handle: Handle<'_, '_>, _details: AxisFrame) {}

    fn frame(&mut self, data: &mut State, handle: Handle<'_, '_>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GestureSwipeBeginEvent,
    ) {
    }

    fn gesture_swipe_update(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GestureSwipeUpdateEvent,
    ) {
    }

    fn gesture_swipe_end(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GestureSwipeEndEvent,
    ) {
    }

    fn gesture_pinch_begin(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GesturePinchBeginEvent,
    ) {
    }

    fn gesture_pinch_update(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GesturePinchUpdateEvent,
    ) {
    }

    fn gesture_pinch_end(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GesturePinchEndEvent,
    ) {
    }

    fn gesture_hold_begin(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GestureHoldBeginEvent,
    ) {
    }

    fn gesture_hold_end(
        &mut self,
        _data: &mut State,
        _handle: Handle<'_, '_>,
        _event: &GestureHoldEndEvent,
    ) {
    }

    fn start_data(&self) -> &GrabStartData<State> {
        &self.start
    }

    fn unset(&mut self, _data: &mut State) {}
}
