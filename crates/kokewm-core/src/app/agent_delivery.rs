// SPDX-License-Identifier: GPL-3.0-or-later
//! Each grant owns its input state. Separate seats recycle only idle globals.
//! Existing-seat routes never install a second focus on the physical handles.

mod compound;
mod cursor;
mod existing;
mod target;
#[cfg(all(test, feature = "testkit"))]
mod tests;
mod text;

use std::collections::{BTreeSet, HashMap};

use koke_geom::{GlobalLogical, Point};
use koke_time::Clock as _;
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime, KeyState};
use smithay::input::keyboard::{FilterResult, KeyboardHandle, KeyboardSource, Keycode, Keysym};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, PointerHandle};
use smithay::input::{Seat, SeatHandler};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::SERIAL_COUNTER;

use super::State;
use super::agent::{Action, Scope};
use crate::geom_bridge::global_point_f64_to_smithay;
use crate::wm::WindowId;

pub(super) use target::protected;

type Position = Point<f64, GlobalLogical>;
type Delivery = Result<(), &'static str>;

const KEY_MAX: u32 = 0x2ff;
const MAX_TEXT_CHARS: usize = 247;

#[derive(Default)]
pub(crate) struct AgentSeats {
    live: HashMap<u64, Devices>,
    keymap: Option<std::rc::Rc<str>>,
    existing: HashMap<u64, existing::Existing>,
    idle: Vec<Seat<State>>,
}

struct Devices {
    seat: Seat<State>,
    scope: Scope,
    pointer: PointerHandle<State>,
    keyboard: KeyboardHandle<State>,
    position: Option<Position>,
    pointer_window: Option<WindowId>,
    pointer_origin: Option<Position>,
    keyboard_window: Option<WindowId>,
    buttons: BTreeSet<u32>,
}

impl State {
    pub(super) fn agent_keymap_changed(&mut self) {
        self.agent_seats.keymap = None;
        let mut routes = std::mem::take(&mut self.agent_seats.existing);
        for route in routes.values_mut() {
            route.keymap_changed(self);
        }
        self.agent_seats.existing = routes;
    }

    // A mode may keep the next key-up from reaching us. Cancel on entry,
    // even when no further commands arrive on the agent connection.
    pub(super) fn agent_pause_input(&mut self) {
        let mut pointed = false;
        for route in self.agent_seats.existing.values_mut() {
            pointed |= route.pointed().is_some();
            route.clear();
        }
        let mut live = std::mem::take(&mut self.agent_seats.live);
        for devices in live.values_mut() {
            pointed |= devices.pointed().is_some();
            devices.clear(self);
        }
        self.agent_seats.live = live;
        if pointed {
            self.redraw_scanout();
        }
    }

    /// Advertise devices before the first event to allow clients time to bind.
    pub(crate) fn agent_prepare(&mut self, grant: u64, scope: Scope) -> Delivery {
        if self.session_locked() || matches!(scope, Scope::Window(id) if !self.agent_eligible(id)) {
            return Err("ineligible target");
        }
        self.agent_release(grant);
        let mut seat = self.agent_seats.idle.pop().unwrap_or_else(|| {
            let display = self.display.clone();
            let name = format!("koke-agent-{}", self.agent_seats.live.len() + 1);
            self.seat_state().new_wl_seat(&display, name)
        });
        let Ok(keyboard) = seat.add_keyboard(super::seat::us_layout(), 0, 0) else {
            self.agent_seats.idle.push(seat);
            return Err("agent keyboard unavailable");
        };
        let pointer = seat.add_pointer();
        self.agent_seats.live.insert(
            grant,
            Devices {
                seat,
                scope,
                pointer,
                keyboard,
                position: None,
                pointer_window: None,
                pointer_origin: None,
                keyboard_window: None,
                buttons: BTreeSet::new(),
            },
        );
        Ok(())
    }

    /// A seat binding alone is insufficient. Both devices must be live for this client.
    pub(crate) fn agent_devices_ready(&self, grant: u64, window: WindowId) -> bool {
        if let Some(route) = self.agent_seats.existing.get(&grant) {
            return route.ready(self, window);
        }
        let Some(devices) = self.agent_seats.live.get(&grant) else {
            return false;
        };
        if matches!(devices.scope, Scope::Window(id) if id != window) {
            return false;
        }
        let Some(client) = self.agent_root(window).and_then(|surface| surface.client()) else {
            return false;
        };
        devices.bound_by(&client)
    }

    pub(crate) fn agent_deliver(&mut self, grant: u64, scope: Scope, action: Action) -> Delivery {
        let before = self.agent_pointed(grant);
        let clicks = matches!(action, Action::Click { .. });
        let result = self.route_agent_action(grant, scope, action);
        let after = self.agent_pointed(grant);
        // A refused action can also have ended the pointer's place.
        let changed = after != before;
        let let_go = result.is_ok()
            && (clicks || before.is_some_and(|p| p.held.is_some()))
            && after.is_some_and(|p| p.held.is_none());
        let fades = let_go && self.agent_ui.agent_released(grant, self.clock.now());
        if changed && !let_go {
            self.agent_ui.agent_went_on(grant);
        }
        if changed || fades {
            self.redraw_scanout();
        }
        result
    }

    fn route_agent_action(&mut self, grant: u64, scope: Scope, action: Action) -> Delivery {
        if self.session_locked() || self.mode_owns_keyboard() || self.mode_owns_pointer() {
            self.agent_pause_input();
            return Err("protected input");
        }
        if let Some(mut route) = self.agent_seats.existing.remove(&grant) {
            let result = if route.scope() == scope {
                compound::deliver(&mut route, self, action)
            } else {
                Err("wrong scope")
            };
            self.agent_seats.existing.insert(grant, route);
            return result;
        }
        let mut devices = self
            .agent_seats
            .live
            .remove(&grant)
            .ok_or("no agent seat")?;
        let result = if devices.scope == scope {
            compound::deliver(&mut devices, self, action)
        } else {
            Err("wrong scope")
        };
        self.agent_seats.live.insert(grant, devices);
        result
    }

    pub(crate) fn agent_release(&mut self, grant: u64) {
        if self.agent_pointed(grant).is_some() {
            self.redraw_scanout();
        }
        if let Some(mut route) = self.agent_seats.existing.remove(&grant) {
            route.clear();
        }
        if let Some(mut devices) = self.agent_seats.live.remove(&grant) {
            devices.clear(self);
            devices.seat.remove_pointer();
            devices.seat.remove_keyboard();
            self.agent_seats.idle.push(devices.seat);
        }
    }
}

impl Devices {
    fn pointed(&self) -> Option<cursor::Pointed> {
        let held = if self.buttons.is_empty() {
            None
        } else {
            Some(self.pointer.grab_start_data()?.focus?.0)
        };
        Some(cursor::Pointed {
            scope: self.scope,
            position: self.position?,
            window: self.pointer_window?,
            held,
        })
    }

    fn bound_by(&self, client: &Client) -> bool {
        self.pointer.client_pointers(client).next().is_some()
            && self.keyboard.client_keyboards(client).next().is_some()
    }

    fn deliver(&mut self, state: &mut State, action: Action) -> Delivery {
        if !self.holds_valid(state) {
            self.clear(state);
            return Err("held target unavailable");
        }
        match action {
            Action::Key { code, pressed } => {
                if !(1..=KEY_MAX).contains(&code) {
                    return Err("invalid key");
                }
                let key = Keycode::new(code + 8);
                if self.keyboard.pressed_keys().contains(&key) == pressed {
                    return Err("invalid key transition");
                }
                self.focus_keyboard(state)?;
                let direction = if pressed {
                    KeyState::Pressed
                } else {
                    KeyState::Released
                };
                self.keyboard.input::<(), _>(
                    state,
                    key,
                    direction,
                    SERIAL_COUNTER.next_serial(),
                    InputTime::now(),
                    |_, _, _| FilterResult::Forward,
                );
            }
            Action::Text(text) => {
                if text.chars().nth(MAX_TEXT_CHARS).is_some() {
                    return Err("text too long");
                }
                if !self.keyboard.pressed_keys().is_empty() {
                    return Err("keys held");
                }
                if text.is_empty() || text.contains('\0') {
                    return Err("invalid text");
                }
                let symbols: Vec<_> = text.chars().map(Keysym::from_char).collect();
                if symbols.iter().any(|s| s.raw() == 0) {
                    return Err("unsupported character");
                }
                self.focus_keyboard(state)?;
                self.type_text(state, &symbols)?;
            }
            Action::Move { x, y } => {
                if !valid_delta(x, y) {
                    return Err("invalid coordinates");
                }
                let previous = self.position.replace(Point::new(x, y));
                if let Err(error) = self.focus_pointer(state, true) {
                    // A drag still needs a place to be released at.
                    self.position = previous.filter(|_| !self.buttons.is_empty());
                    return Err(error);
                }
                self.pointer.frame(state);
            }
            Action::Button { button, pressed } => {
                if !(0x110..=0x11f).contains(&button) || self.buttons.contains(&button) == pressed {
                    return Err("invalid button transition");
                }
                self.focus_pointer(state, false)?;
                if pressed {
                    self.buttons.insert(button);
                } else {
                    self.buttons.remove(&button);
                }
                self.button(state, button, pressed);
                self.pointer.frame(state);
            }
            Action::Scroll { x, y } => {
                if !valid_delta(x, y) || (x == 0. && y == 0.) {
                    return Err("invalid scroll");
                }
                self.focus_pointer(state, false)?;
                let axis = AxisFrame::new(InputTime::now())
                    .source(AxisSource::Continuous)
                    .value(Axis::Horizontal, x)
                    .value(Axis::Vertical, y);
                self.pointer.axis(state, axis);
                self.pointer.frame(state);
            }
            Action::Click { .. } | Action::ScrollAt { .. } | Action::Chord(_) => {
                return Err("not a single event");
            }
        }
        Ok(())
    }

    fn can_reach(&self, surface: &WlSurface) -> Delivery {
        let client = surface.client().ok_or("target gone")?;
        if !self.bound_by(&client) {
            return Err("agent devices not bound");
        }
        Ok(())
    }

    fn keyboard_target(&self, state: &State) -> Result<(WindowId, WlSurface), &'static str> {
        Ok(if !self.keyboard.pressed_keys().is_empty() {
            let focus = self.keyboard.current_focus().ok_or("lost keyboard focus")?;
            (self.keyboard_window.ok_or("lost keyboard target")?, focus)
        } else {
            match self.scope {
                Scope::Window(id) => {
                    state.windows.shown_at(id).ok_or("window not shown")?;
                    (id, state.agent_root(id).ok_or("ineligible target")?)
                }
                Scope::Desktop => {
                    let hit = self.pointer_target(state, self.position)?;
                    (hit.id, super::windows::root_surface(&hit.surface))
                }
            }
        })
    }

    fn focus_keyboard(&mut self, state: &mut State) -> Delivery {
        let (id, surface) = self.keyboard_target(state)?;
        self.can_reach(&surface)?;
        self.keyboard_window = Some(id);
        if self.keyboard.current_focus().as_ref() != Some(&surface) {
            self.keyboard
                .set_focus(state, Some(surface), SERIAL_COUNTER.next_serial());
        }
        Ok(())
    }

    fn focus_pointer(&mut self, state: &mut State, moving: bool) -> Delivery {
        let hit = self.pointer_target(state, self.position)?;
        self.can_reach(&hit.surface)?;
        self.pointer_window = Some(hit.id);
        if moving
            || self.pointer_origin != Some(hit.origin)
            || self.pointer.current_focus().as_ref() != Some(&hit.surface)
            || self.pointer.current_location() != global_point_f64_to_smithay(hit.at)
        {
            self.pointer_origin = Some(hit.origin);
            self.pointer.motion(
                state,
                Some((hit.surface, global_point_f64_to_smithay(hit.origin))),
                &MotionEvent {
                    location: global_point_f64_to_smithay(hit.at),
                    serial: SERIAL_COUNTER.next_serial(),
                    time: InputTime::now(),
                },
            );
        }
        Ok(())
    }

    fn button(&self, state: &mut State, button: u32, pressed: bool) {
        self.pointer.button(
            state,
            &ButtonEvent {
                button,
                state: if pressed {
                    ButtonState::Pressed
                } else {
                    ButtonState::Released
                },
                serial: SERIAL_COUNTER.next_serial(),
                time: InputTime::now(),
            },
        );
    }

    fn clear(&mut self, state: &mut State) {
        // wl_keyboard.leave resets all client-side keys, including modifiers.
        self.keyboard
            .set_focus(state, None, SERIAL_COUNTER.next_serial());
        self.keyboard.release_source(state, KeyboardSource::MAIN);

        // Smithay restores pending focus on unset_grab. Clear it first so the
        // grab ends with a leave and no client can receive a button release.
        self.pointer.motion(
            state,
            None,
            &MotionEvent {
                location: self.pointer.current_location(),
                serial: SERIAL_COUNTER.next_serial(),
                time: InputTime::now(),
            },
        );
        if self.pointer.is_grabbed() {
            self.pointer
                .unset_grab(state, SERIAL_COUNTER.next_serial(), InputTime::now());
        }
        for &button in &self.buttons {
            self.button(state, button, false);
        }
        self.pointer.frame(state);
        self.buttons.clear();
        self.position = None;
        self.pointer_window = None;
        self.pointer_origin = None;
        self.keyboard_window = None;
    }
}

// wl_fixed has 24 signed integer bits. Leave room for a surface offset.
fn valid_delta(x: f64, y: f64) -> bool {
    x.abs() < 4_194_304. && y.abs() < 4_194_304.
}
