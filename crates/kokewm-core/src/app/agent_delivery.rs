// SPDX-License-Identifier: GPL-3.0-or-later
//! Each grant owns its input state. Separate seats are made as grants need them and stay.
//! Existing-seat routes never install a second focus on the physical handles.

mod compound;
mod cursor;
mod existing;
mod scroll;
mod target;
#[cfg(all(test, feature = "testkit"))]
mod tests;
mod text;

use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use koke_geom::{GlobalLogical, Point};
use koke_time::Clock as _;
use smithay::backend::input::{Axis, AxisSource, ButtonState, InputTime, KeyState};
use smithay::input::keyboard::{FilterResult, KeyboardHandle, KeyboardSource, Keycode, Keysym};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, PointerHandle};
use smithay::input::{Seat, SeatHandler};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource};
use smithay::utils::SERIAL_COUNTER;

use super::State;
use super::agent::{Action, Scope, ScrollUnit};
use super::client::ClientCaps;
use super::seat::{repeat_args, us_layout};
use crate::geom_bridge::global_point_f64_to_smithay;
use crate::input::repeat::RepeatInfo;
use crate::wm::WindowId;

use scroll::Step;
pub(super) use target::protected;

type Position = Point<f64, GlobalLogical>;
type Delivery = Result<(), &'static str>;

const KEY_MAX: u32 = 0x2ff;
const MAX_TEXT_CHARS: usize = 247;
const MAX_SEATS: usize = 4;

#[derive(Default)]
pub(crate) struct AgentSeats {
    /// Every one so far, in the order of their names. They and their devices stay: some
    /// clients have one keyboard and pointer for all seats, and let go of the user's when any
    /// seat loses its own.
    made: Vec<AgentSeat>,
    live: HashMap<u64, Devices>,
    /// The user's keymap as text, once something needed it.
    keymap: Option<Rc<str>>,
    /// The repeat of the user's keyboard.
    repeat: RepeatInfo,
    existing: HashMap<u64, existing::Existing>,
}

#[derive(Clone)]
struct AgentSeat {
    seat: Seat<State>,
    pointer: PointerHandle<State>,
    keyboard: KeyboardHandle<State>,
}

impl AgentSeats {
    /// The seats no grant uses once those that `ends` selects are gone.
    fn free(&self, ends: impl Fn(u64) -> bool) -> impl Iterator<Item = &AgentSeat> {
        let used = move |seat: &AgentSeat| {
            (self.live.iter()).any(|(&grant, devices)| !ends(grant) && devices.seat == seat.seat)
        };
        self.made.iter().filter(move |seat| !used(seat))
    }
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
    /// The user's keyboard repeats as `repeat` says from now on, and has another keymap if
    /// `keymap_changed`. So do the agents' keyboards.
    pub(super) fn agent_keyboard_configured(&mut self, repeat: RepeatInfo, keymap_changed: bool) {
        self.agent_seats.repeat = repeat;
        let (delay, rate) = repeat_args(repeat);
        let keyboards = self.agent_seats.made.iter().map(|made| &made.keyboard);
        let keyboards: Vec<_> = keyboards.cloned().collect();
        for keyboard in &keyboards {
            keyboard.change_repeat_info(rate, delay);
        }
        if !keymap_changed {
            return;
        }
        self.agent_seats.keymap = None;
        for keyboard in &keyboards {
            let _ = self.agent_reset_keymap(keyboard);
        }
        let mut routes = std::mem::take(&mut self.agent_seats.existing);
        for route in routes.values_mut() {
            route.keymap_changed(self);
        }
        self.agent_seats.existing = routes;
    }

    /// The keymap of the user's keyboard as text.
    fn agent_user_keymap(&mut self) -> Result<Rc<str>, &'static str> {
        if let Some(keymap) = &self.agent_seats.keymap {
            return Ok(keymap.clone());
        }
        let keyboard = self.seat.keyboard.clone();
        let keymap = keyboard.with_xkb_state(self, |ctx| {
            let xkb = ctx.xkb().lock().ok()?;
            Some(Rc::<str>::from(xkb.keymap_as_string()))
        });
        self.agent_seats.keymap.clone_from(&keymap);
        keymap.ok_or("keyboard unavailable")
    }

    /// Gives `keyboard`, an agent's, the user's keymap with nothing locked. Another keymap
    /// would reach the user too: some clients (swaylock) read the keys of every seat with the
    /// last keymap they were sent.
    fn agent_reset_keymap(&mut self, keyboard: &KeyboardHandle<Self>) -> Delivery {
        let keymap = self.agent_user_keymap()?;
        keyboard
            .set_keymap_from_string(self, keymap.to_string())
            .map_err(|_| "cannot compile keymap")
            .inspect_err(|error| tracing::warn!(error, "an agent's seat keeps another keymap"))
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

    /// Whether a grant on `scope` could have a separate seat once the grants `ends` selects are
    /// gone: a free one its app has the devices of, or one still to be made.
    pub(super) fn agent_seat_possible(&self, scope: Scope, ends: impl Fn(u64) -> bool) -> bool {
        let mut free = self.agent_seats.free(ends).peekable();
        match (free.peek(), self.agent_target_client(scope)) {
            (None, _) => self.agent_seats.made.len() < MAX_SEATS,
            (Some(_), None) => true,
            (Some(_), Some(client)) => free.any(|seat| seat.bound_by(&client)),
        }
    }

    /// Whether `client`'s virtual keyboard or pointer on `seat` acts as on the user's. Some
    /// clients name the newest seat they saw, so one on an agent seat does. The input method
    /// serves the user's seat alone.
    pub(super) fn takes_virtual_devices(&self, seat: &WlSeat, client: &Client) -> bool {
        self.seat.seat.owns(seat)
            || (self.is_agent_seat(seat)
                && !ClientCaps::of(client).contains(ClientCaps::INPUT_METHOD))
    }

    pub(super) fn is_agent_seat(&self, seat: &WlSeat) -> bool {
        self.agent_seats
            .made
            .iter()
            .any(|made| made.seat.owns(seat))
    }

    /// Whether an agent with a seat of its own is on a surface of `client`.
    pub(super) fn agent_seat_on(&self, client: &ClientId) -> bool {
        self.agent_seats.live.values().any(|devices| {
            [
                devices.keyboard.current_focus(),
                devices.pointer.current_focus(),
            ]
            .into_iter()
            .flatten()
            .any(|surface| surface.client().is_some_and(|c| c.id() == *client))
        })
    }

    /// The one client a grant on `scope` drives, if it is there.
    fn agent_target_client(&self, scope: Scope) -> Option<Client> {
        match scope {
            Scope::Desktop => None,
            Scope::Window(id) => self.agent_root(id)?.client(),
        }
    }

    fn agent_make_seat(&mut self) -> Result<AgentSeat, &'static str> {
        let n = self.agent_seats.made.len() + 1;
        if n > MAX_SEATS {
            return Err("no agent seat");
        }
        let display = self.display.clone();
        let name = format!("koke-agent-{n}");
        // xwayland-satellite takes the newest seat's clipboard for X11's.
        let mut seat = (self.seat_state()).new_wl_seat_with_filter(&display, name, |client| {
            !ClientCaps::of(client).contains(ClientCaps::XWAYLAND)
        });
        let (delay, rate) = repeat_args(self.agent_seats.repeat);
        let keyboard = (seat.add_keyboard(us_layout(), delay, rate).ok())
            .filter(|keyboard| self.agent_reset_keymap(keyboard).is_ok());
        let Some(keyboard) = keyboard else {
            if let Some(global) = seat.global() {
                display.remove_global::<Self>(global);
            }
            return Err("agent keyboard unavailable");
        };
        let pointer = seat.add_pointer();
        let made = AgentSeat {
            seat,
            pointer,
            keyboard,
        };
        self.agent_seats.made.push(made.clone());
        Ok(made)
    }

    /// Advertise devices before the first event to allow clients time to bind.
    pub(crate) fn agent_prepare(&mut self, grant: u64, scope: Scope) -> Delivery {
        if self.session_locked() || matches!(scope, Scope::Window(id) if !self.agent_eligible(id)) {
            return Err("ineligible target");
        }
        self.agent_release(grant);
        let client = self.agent_target_client(scope);
        let free = || self.agent_seats.free(|_| false);
        let bound = client.and_then(|client| free().find(|seat| seat.bound_by(&client)));
        let AgentSeat {
            seat,
            pointer,
            keyboard,
        } = match bound.or_else(|| free().next()).cloned() {
            Some(free) => free,
            None => self.agent_make_seat()?,
        };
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
            // Nor does a locked modifier outlive the grant.
            let _ = self.agent_reset_keymap(&devices.keyboard);
        }
    }
}

impl AgentSeat {
    fn bound_by(&self, client: &Client) -> bool {
        bound_by(&self.pointer, &self.keyboard, client)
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
        bound_by(&self.pointer, &self.keyboard, client)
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
            Action::Scroll(by) => {
                by.check()?;
                self.focus_pointer(state, false)?;
                let source = match by.unit {
                    ScrollUnit::Pixel => AxisSource::Continuous,
                    ScrollUnit::Notch => AxisSource::Wheel,
                };
                let time = InputTime::now();
                for Step { value, notches } in by.steps() {
                    let mut axis = AxisFrame::new(time)
                        .source(source)
                        .value(Axis::Horizontal, value[0])
                        .value(Axis::Vertical, value[1]);
                    if notches != [0; 2] {
                        axis = axis
                            .v120(Axis::Horizontal, notches[0] * 120)
                            .v120(Axis::Vertical, notches[1] * 120);
                    }
                    self.pointer.axis(state, axis);
                    self.pointer.frame(state);
                }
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

/// Whether `client` has both devices of a seat.
fn bound_by(
    pointer: &PointerHandle<State>,
    keyboard: &KeyboardHandle<State>,
    client: &Client,
) -> bool {
    pointer.client_pointers(client).next().is_some()
        && keyboard.client_keyboards(client).next().is_some()
}

// wl_fixed has 24 signed integer bits. Leave room for a surface offset.
fn valid_delta(x: f64, y: f64) -> bool {
    x.abs() < 4_194_304. && y.abs() < 4_194_304.
}
