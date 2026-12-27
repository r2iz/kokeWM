// SPDX-License-Identifier: GPL-3.0-or-later
//! The drags of the built-in effects' pointer bindings (ADR-027 decision 9: bindings and
//! drags that take no keyboard): wrot's turn (m4-plan E16) and annotate's line (E19). Each is kokeWM's own grab of the
//! pointer, from the press that starts it until every button is up: no client gets the
//! pointer meanwhile, not even the drag's own press and release, and the policy is not told
//! (no move or resize). The lock, an overview mode and a session pause end it as they end
//! any grab (`State::end_pointer_grab`).
//!
//! The grab's callbacks run inside Smithay's pointer: what they do (fx, a redraw) does not
//! use the pointer. Once the grab ends, [`State::finish_effect_drag`] gives the pointer back
//! to the surface under it, outside the pointer.

use koke_geom::{GlobalLogical, Point};
use smithay::input::SeatHandler;
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, Focus, GestureHoldBeginEvent, GestureHoldEndEvent,
    GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent,
    GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData, MotionEvent, PointerGrab,
    PointerInnerHandle, RelativeMotionEvent,
};
use smithay::utils::{Logical, SERIAL_COUNTER};

use super::annotate::Stroke;
use super::wrot::Turn;
use crate::app::State;
use crate::geom_bridge::global_point_f64_from_smithay;
use crate::wm::WindowId;

/// The drag of a built-in effect going on.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum EffectDrag {
    /// wrot turns a window.
    Turn(Turn),
    /// annotate draws a line.
    Stroke(Stroke),
}

/// The effects' drag of the session: the one going on, and whether its grab ended inside a
/// pointer call.
#[derive(Debug, Default)]
pub(crate) struct EffectDrags {
    going: Option<EffectDrag>,
    released: bool,
}

/// kokeWM's grab of the pointer for an effect's drag.
struct EffectGrab {
    start: GrabStartData<State>,
    delta: Option<Point<f64, GlobalLogical>>,
}

impl State {
    /// The first press of `button` (no other button down): if it is an effect's binding with
    /// the modifiers held, its drag starts and takes the pointer, and the press is the drag's
    /// (true); otherwise it is the press's own (false).
    pub(crate) fn begin_effect_drag(&mut self, button: u32) -> bool {
        if self.effect_drags.going.is_some() || self.session_locked() || self.mode_owns_pointer() {
            return false;
        }
        let Some(drag) = self
            .begin_turn(button)
            .map(EffectDrag::Turn)
            .or_else(|| self.begin_stroke(button).map(EffectDrag::Stroke))
        else {
            return false;
        };
        self.effect_drags.going = Some(drag);
        self.grab_pointer(button);
        true
    }

    /// The press of `button` (the first one down) is kokeWM's alone, with no drag: no client
    /// gets the pointer until every button is up (a built-in binding whose effect may not
    /// start: the cube's, when its trial refuses; J-1195).
    pub(crate) fn swallow_press(&mut self, button: u32) {
        if self.session_locked() {
            return;
        }
        self.grab_pointer(button);
    }

    /// kokeWM's grab of the pointer from the press of `button` until every button is up.
    fn grab_pointer(&mut self, button: u32) {
        let pointer = self.seat.pointer.clone();
        let grab = EffectGrab {
            delta: None,
            start: GrabStartData {
                focus: None,
                button,
                location: pointer.current_location(),
            },
        };
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
        // A popup's grab ends: this grab took the pointer from it.
        self.follow_focus();
    }

    /// Does what follows the pointer call before, outside the pointer: once the effect's
    /// grab ended, the pointer goes back to the surface under it.
    pub(crate) fn finish_effect_drag(&mut self) {
        if std::mem::take(&mut self.effect_drags.released) {
            self.effect_drags.going = None;
            self.refresh_pointer();
        }
    }

    /// Window `id` unmapped or went: a drag that turns it ends, and turns no later mapping of
    /// it. The grab keeps the pointer until every button is up.
    pub(in crate::app) fn end_turn_of(&mut self, id: WindowId) {
        let of_it =
            |drag: &mut EffectDrag| matches!(drag, EffectDrag::Turn(turn) if turn.is_of(id));
        self.effect_drags.going.take_if(of_it);
    }

    /// The pointer went to `at` while the effect's grab lasts (inside the pointer).
    fn effect_drag_to(
        &mut self,
        at: Point<f64, GlobalLogical>,
        delta: Option<Point<f64, GlobalLogical>>,
    ) {
        let Some(mut drag) = self.effect_drags.going else {
            return;
        };
        let goes_on = match &mut drag {
            EffectDrag::Turn(turn) => self.turn_to(turn, at, delta),
            EffectDrag::Stroke(stroke) => self.stroke_to(stroke, at),
        };
        self.effect_drags.going = goes_on.then_some(drag);
    }
}

impl PointerGrab<State> for EffectGrab {
    fn motion(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        _focus: Option<(
            <State as SeatHandler>::PointerFocus,
            smithay::utils::Point<f64, Logical>,
        )>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        data.effect_drag_to(
            global_point_f64_from_smithay(event.location),
            self.delta.take(),
        );
    }

    fn relative_motion(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        _focus: Option<(
            <State as SeatHandler>::PointerFocus,
            smithay::utils::Point<f64, Logical>,
        )>,
        event: &RelativeMotionEvent,
    ) {
        // A device motion precedes its desktop-clamped position within the same frame.
        self.delta = Some(global_point_f64_from_smithay(event.delta));
        handle.relative_motion(data, None, event);
    }

    fn button(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &ButtonEvent,
    ) {
        if handle.current_pressed().is_empty() {
            handle.unset_grab(self, data, event.serial, event.time, false);
        }
    }

    fn axis(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _details: AxisFrame,
    ) {
    }

    fn frame(&mut self, data: &mut State, handle: &mut PointerInnerHandle<'_, State>) {
        self.delta = None;
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureSwipeBeginEvent,
    ) {
    }

    fn gesture_swipe_update(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureSwipeUpdateEvent,
    ) {
    }

    fn gesture_swipe_end(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureSwipeEndEvent,
    ) {
    }

    fn gesture_pinch_begin(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GesturePinchBeginEvent,
    ) {
    }

    fn gesture_pinch_update(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GesturePinchUpdateEvent,
    ) {
    }

    fn gesture_pinch_end(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GesturePinchEndEvent,
    ) {
    }

    fn gesture_hold_begin(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureHoldBeginEvent,
    ) {
    }

    fn gesture_hold_end(
        &mut self,
        _data: &mut State,
        _handle: &mut PointerInnerHandle<'_, State>,
        _event: &GestureHoldEndEvent,
    ) {
    }

    fn start_data(&self) -> &GrabStartData<State> {
        &self.start
    }

    /// Inside the pointer: what follows waits for [`State::finish_effect_drag`].
    fn unset(&mut self, data: &mut State) {
        data.effect_drags.released = true;
    }
}
