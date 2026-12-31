// SPDX-License-Identifier: GPL-3.0-or-later
//! The input path while an input capture is possible or goes on (ADR-042).
//!
//! - The user's own relative pointer leaving the desktop over a barrier starts a capture
//!   ([`crossed`]), once the motion took the pointer to the edge. Nothing starts while the
//!   pointer or the keyboard is somebody's: a button is down, a grab, a drag, a pointer
//!   constraint, a gesture or a mode has it, an answer of the policy is awaited, an agent
//!   acts, or the screen is locked.
//! - While it goes on, the user's keys, buttons, motions and scrolls go to its client and
//!   nowhere else ([`intercept`]). What programs inject goes nowhere: it is not the user's
//!   to send away, and two programs that capture and inject would feed each other. The user's
//!   pens and fingers do nothing meanwhile: the protocol of the capture has none.
//! - Ctrl+Alt+F1 to F12 end it and switch the VT; Mod+Shift+F12 ends it
//!   (`super::remote::take_back`). The other emergency combinations are the client's.

use std::collections::HashSet;

use koke_geom::{GlobalLogical, Point};
use koke_time::Clock as _;
use smithay::input::keyboard::Keycode;

use super::{Origin, State, physical_mods, tablet};
use crate::app::input_capture::{CaptureEnd, Captured};
use crate::ei::Scroll;
use crate::input::binding::{Action, EmergencyAction};
use crate::input::{AxisFrame, InputEvent, KeySource};
use crate::wm::Desk;

/// What the user's own devices hold down, wherever each press went.
#[derive(Default)]
pub(super) struct UserDown {
    pub(super) keys: Vec<Keycode>,
    buttons: HashSet<u32>,
}

impl UserDown {
    pub(super) fn follow(&mut self, event: &InputEvent, origin: Origin) {
        match event {
            InputEvent::Key {
                code,
                pressed,
                source: KeySource::Physical,
                ..
            } => {
                self.keys.retain(|down| down != code);
                if *pressed {
                    self.keys.push(*code);
                }
            }
            InputEvent::KeyboardReset { held } => self.keys.clone_from(held),
            InputEvent::PointerButton {
                button, pressed, ..
            } if origin == Origin::Backend => {
                if *pressed {
                    self.buttons.insert(*button);
                } else {
                    self.buttons.remove(button);
                }
            }
            InputEvent::PointerReset | InputEvent::PointerLeft => self.buttons.clear(),
            _ => {}
        }
    }
}

/// A motion of the user's with which a capture may start.
pub(super) struct Crossing {
    from: Point<f64, GlobalLogical>,
    to: Point<f64, GlobalLogical>,
}

/// The way `event` is about to push the pointer, if a capture may start with it.
pub(super) fn crossed(state: &State, event: &InputEvent, origin: Origin) -> Option<Crossing> {
    let InputEvent::PointerMotion { delta, .. } = *event else {
        return None;
    };
    if origin != Origin::Backend || !state.captures_wait() || !free(state) {
        return None;
    }
    let from = state.pointer_location();
    let to = Point::new(from.x() + delta.x(), from.y() + delta.y());
    Some(Crossing { from, to })
}

/// Whether the pointer and the keyboard are nobody's.
fn free(state: &State) -> bool {
    let input = &state.input;
    !state.session_locked()
        && !state.input_waits()
        && input.held.is_empty()
        && input.buttons.is_empty()
        && input.button_sources.is_empty()
        && input.user_down.buttons.is_empty()
        && input.gesture.is_none()
        && !input.tablets.touches()
        && !input.touches.touches()
        && !state.seat.pointer.is_grabbed()
        && !state.pointer_constrained()
        && state.drag.is_none()
        && !state.interactive.is_active()
        && !state.mode_owns_pointer()
        && !state.mode_owns_keyboard()
        && !state.agent_controls()
        && !state.sleep_holds_input(state.clock.now())
}

/// Starts a capture if `crossing`, now that its motion is done, pushed over a barrier.
pub(super) fn start(state: &mut State, crossing: Crossing) {
    let landed = state.pointer_location();
    if free(state)
        && let Some(over) = state.barrier_crossed(crossing.from, crossing.to, landed)
    {
        // The capture takes the pens' events and tells its client none of them.
        tablet::forget(state);
        state.start_capture(over, crossing.to);
    }
}

/// The input is the desktop's again. What the user still holds is no press there: its release
/// is waited for, and only the combinations that never leave the user count it.
pub(in crate::app) fn give_back(state: &mut State) {
    for code in state.input.user_down.keys.clone() {
        state.input.control.withhold(code);
    }
}

/// Hands `event` to the client of the capture that goes on; returns whether it is taken.
pub(super) fn intercept(state: &mut State, event: &InputEvent, origin: Origin) -> bool {
    if !state.captures_input() {
        return false;
    }
    match *event {
        InputEvent::Key {
            code,
            pressed,
            time_us,
            source: KeySource::Physical,
        } => {
            if pressed && let Some(action) = switches_vt(state, code) {
                state.end_capture(CaptureEnd::Interrupted);
                super::run(state, action);
            } else {
                if !pressed {
                    state.input.control.forget(code);
                }
                state.capture(Captured::Key { code, pressed }, time_us);
            }
        }
        // The input method hands back a key of before the capture.
        InputEvent::Key {
            source: KeySource::Auxiliary(_),
            ..
        } => return false,
        InputEvent::PointerMotion { delta, time_us, .. }
        | InputEvent::PointerRelative { delta, time_us, .. }
            if origin == Origin::Backend =>
        {
            state.capture(Captured::Motion(delta), time_us);
        }
        InputEvent::PointerButton {
            button,
            pressed,
            time_us,
        } => state.capture(Captured::Button { button, pressed }, time_us),
        InputEvent::PointerAxis(frame) if origin == Origin::Backend => {
            state.capture(Captured::Scroll(scroll(&frame)), frame.time_us);
        }
        // The backend starts over: no key or button is known to be down.
        InputEvent::KeyboardReset { .. } | InputEvent::PointerReset | InputEvent::PointerLeft => {
            state.end_capture(CaptureEnd::Interrupted);
            return false;
        }
        InputEvent::DeviceAdded(_) | InputEvent::DeviceRemoved(_) | InputEvent::Switch(_) => {
            return false;
        }
        _ => {}
    }
    true
}

/// The VT switch that a press of `code` asks for with the keys the user holds.
fn switches_vt(state: &mut State, code: Keycode) -> Option<Action> {
    let down = state.input.user_down.keys.clone();
    let mods = physical_mods(state, &down)?;
    match state.input.router.emergency(code, mods)? {
        action @ EmergencyAction::SwitchVt(_) => Some(Action::Emergency(action)),
        _ => None,
    }
}

/// What the client is told of `frame`.
fn scroll(frame: &AxisFrame) -> Scroll {
    Scroll {
        smooth: frame.value,
        v120: frame.v120,
        stop: frame.stop,
    }
}

impl State {
    /// The pointer goes to `at`, or the nearest point a monitor shows: the program that had
    /// the input says where the user comes back. The user's own hand did not put it there: it
    /// confirms nothing to an agent until it moves again.
    pub(in crate::app) fn warp_after_capture(&mut self, at: Point<f64, GlobalLogical>) {
        if let Some(motion) = self.motion_to(at, &self.areas_of(Desk::Monitors)) {
            super::handle_from(self, motion, Origin::Backend);
            self.input.control.synthetic_motion();
        }
    }
}
