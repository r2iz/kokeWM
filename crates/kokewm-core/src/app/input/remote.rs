// SPDX-License-Identifier: GPL-3.0-or-later
//! The senders of a remote desktop's input (ADR-042): each session's D-Bus calls and each
//! of its EI connections is one. What a sender does enters the input path as a virtual
//! keyboard's keys and a virtual pointer's motion do, so that the lock, the agents'
//! control, the idleness and the policy's hold treat it as theirs. A sender's keys and
//! buttons are its own: they go up when it goes, whatever others hold.
//!
//! A keysym goes as the seat's key that types it under the modifiers held now, so that
//! shortcuts work; text no key types then is typed as it is (`State::type_keysym`), and
//! what is no text goes as the key that types it without modifiers. A release may name its
//! key by another keysym than the press did (`Sender::pressed_by_another_name`).

use std::collections::{BTreeMap, HashSet, VecDeque};

use koke_geom::{GlobalLogical, Point, Rect};
use koke_time::Clock;
use smithay::backend::input::AxisRelativeDirection;
use smithay::input::keyboard::{Keycode, Keysym, xkb};

use super::{Origin, State, handle_from, micros, physical_mods, release_remote_keys};
use crate::app::agent::Decision;
use crate::app::ime::virtual_keyboard::Read;
use crate::app::input_capture::CaptureEnd;
use crate::input::binding::Mods;
use crate::input::constraint::{Motion, onto_desktop};
use crate::input::own_keymap::SeatKeymap;
use crate::input::{AxisFrame, AxisSource, InputEvent, KeySource, emergency};

/// Set in the number of every sender: a virtual keyboard's or pointer's never has it.
const SENDER: u64 = 1 << 63;
/// The last evdev code there is (Linux's `KEY_MAX`).
const LAST_CODE: u32 = 0x2ff;
/// The first evdev code of a button (Linux's `BTN_MISC`).
const FIRST_BUTTON: u32 = 0x100;
/// What xkb adds to an evdev code to make its keycode.
const XKB_OFFSET: u32 = 8;
/// How many keys a sender may hold: more than fingers, less than a flood of keysyms.
const HELD_KEYS: usize = 64;

/// A sender of remote input: never the same for two of them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::app) struct SenderId(u64);

/// One thing a sender does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) enum SenderInput {
    /// A key, by its evdev code.
    Key {
        code: u32,
        pressed: bool,
    },
    /// The key that types this keysym.
    Keysym {
        keysym: u32,
        pressed: bool,
    },
    /// A button, by its evdev code.
    Button {
        code: u32,
        pressed: bool,
    },
    /// By this much, in logical pixels.
    Motion {
        dx: f64,
        dy: f64,
    },
    /// To this point, or the nearest one an output shows; while a button is down or a window is
    /// dragged, the nearest one of the monitors, or of the virtual output the pointer is on
    /// (`State::pointer_may_hold_a_window`).
    MotionTo(Point<f64, GlobalLogical>),
    Scroll(SenderScroll),
}

/// One scroll, horizontal first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::app) struct SenderScroll {
    pub(in crate::app) source: AxisSource,
    /// In logical pixels.
    pub(in crate::app) value: [f64; 2],
    /// In 120ths of a wheel's step.
    pub(in crate::app) v120: [i32; 2],
    pub(in crate::app) stop: [bool; 2],
}

/// The live senders.
#[derive(Default)]
pub(super) struct Senders {
    opened: u64,
    live: BTreeMap<SenderId, Sender>,
    /// The seat's keymap, as keysyms are looked up in it.
    keymap: Option<SeatKeymap>,
}

#[derive(Default)]
struct Sender {
    /// The seat's key that each key it holds presses, in the order of the presses.
    keys: Vec<(SentKey, Keycode)>,
    /// The latest keysyms whose press was no key of the seat's: nor are their releases.
    keyless: VecDeque<Keysym>,
    buttons: HashSet<u32>,
    /// The axes whose smooth scroll it has not stopped.
    scrolling: [bool; 2],
}

/// A key as a sender names it.
#[derive(Copy, Clone, PartialEq, Eq)]
enum SentKey {
    Code(u32),
    Keysym(Keysym),
}

impl Senders {
    pub(super) fn lives(&self, sender: u64) -> bool {
        self.live.contains_key(&SenderId(sender))
    }

    /// The keys down are let go already: their own releases are nothing.
    pub(super) fn forget_presses(&mut self) {
        for sender in self.live.values_mut() {
            sender.keys.clear();
        }
    }

    pub(super) fn keys_down(&self) -> bool {
        self.live.values().any(|sender| !sender.keys.is_empty())
    }
}

impl State {
    /// A new sender, which holds nothing.
    pub(in crate::app) fn open_sender(&mut self) -> SenderId {
        let senders = &mut self.input.senders;
        senders.opened += 1;
        let id = SenderId(SENDER | senders.opened);
        senders.live.insert(id, Sender::default());
        id
    }

    /// Sender `id` goes: what it holds goes up, and its scroll stops.
    pub(in crate::app) fn close_sender(&mut self, id: SenderId) {
        let Some(sender) = self.input.senders.live.get_mut(&id) else {
            return;
        };
        let buttons = std::mem::take(&mut sender.buttons);
        let stop = sender.scrolling;
        for code in buttons {
            self.sender_button(id, code, false);
        }
        self.sender_acts(
            id,
            SenderInput::Scroll(SenderScroll {
                source: AxisSource::Finger,
                value: [0.0; 2],
                v120: [0; 2],
                stop,
            }),
        );
        self.input.senders.live.remove(&id);
        self.input.control_keyboard_gone(id.0);
        release_remote_keys(self, Some(id.0));
        self.settle_pointer();
    }

    /// Sender `id` does `input`; one that went does nothing.
    pub(in crate::app) fn sender_acts(&mut self, id: SenderId, input: SenderInput) {
        let Some(sender) = self.input.senders.live.get_mut(&id) else {
            return;
        };
        match input {
            SenderInput::Key { code, .. } if code > LAST_CODE => {}
            SenderInput::Key { code, pressed } => {
                self.sender_key(id, SentKey::Code(code), pressed);
            }
            SenderInput::Keysym { keysym, pressed } => {
                self.sender_key(id, SentKey::Keysym(in_a_keymap(keysym)), pressed);
            }
            SenderInput::Button { code, .. } if !(FIRST_BUTTON..=LAST_CODE).contains(&code) => {}
            SenderInput::Button { code, pressed } => {
                let changed = if pressed {
                    sender.buttons.insert(code)
                } else {
                    sender.buttons.remove(&code)
                };
                if changed {
                    self.sender_button(id, code, pressed);
                }
            }
            SenderInput::Motion { dx, dy } => {
                if dx.is_finite() && dy.is_finite() {
                    let delta = Point::new(dx, dy);
                    let time_us = micros(self.clock.now());
                    self.sender_event(InputEvent::PointerMotion {
                        delta,
                        unaccel: delta,
                        time_us,
                    });
                }
            }
            SenderInput::MotionTo(at) => {
                let desktop = self.desktop_for(self.pointer_location(), Motion::To(at));
                if let Some(motion) = self.motion_to(at, &desktop) {
                    self.sender_event(motion);
                }
            }
            SenderInput::Scroll(scroll) => {
                if let Some(frame) = sender.scroll(scroll, micros(self.clock.now())) {
                    self.sender_event(InputEvent::PointerAxis(frame));
                }
            }
        }
    }

    fn sender_event(&mut self, event: InputEvent) {
        handle_from(self, event, Origin::VirtualPointer);
    }

    fn sender_button(&mut self, id: SenderId, button: u32, pressed: bool) {
        let time_us = micros(self.clock.now());
        self.sender_event(InputEvent::VirtualButton {
            pointer: id.0,
            button,
            pressed,
            time_us,
        });
    }

    fn sender_key(&mut self, id: SenderId, key: SentKey, pressed: bool) {
        let code = if pressed {
            self.sent_press(id, key)
        } else {
            let senders = &mut self.input.senders;
            let sender = senders.live.get_mut(&id);
            sender.and_then(|sender| sender.release(key, senders.keymap.as_ref()))
        };
        if let Some(code) = code {
            let time_us = micros(self.clock.now());
            self.sender_event(InputEvent::Key {
                code,
                pressed,
                time_us,
                source: KeySource::Remote(id.0),
            });
        }
    }

    /// The seat's key that goes down as sender `id` presses `key`. Text is typed here: that
    /// leaves nothing down, and each further press types it again.
    fn sent_press(&mut self, id: SenderId, key: SentKey) -> Option<Keycode> {
        let keys = &self.input.senders.live.get(&id)?.keys;
        if keys.iter().any(|(sent, _)| *sent == key) {
            return None;
        }
        let code = match key {
            SentKey::Code(code) => Some(Keycode::new(code + XKB_OFFSET)),
            SentKey::Keysym(keysym) => self.read_sent_keysym(keysym).seat_key(),
        };
        self.input.senders.live.get_mut(&id)?.press(key, code)
    }

    /// How a press of `keysym` is read (see the module documentation).
    fn read_sent_keysym(&mut self, keysym: Keysym) -> Read {
        let modifiers = self.seat.keyboard.modifier_state();
        let senders = &mut self.input.senders;
        if let Some(text) = self.ime.keymap_text()
            && senders
                .keymap
                .as_ref()
                .is_none_or(|keymap| !keymap.is(text))
        {
            senders.keymap = SeatKeymap::new(text);
        }
        let now = senders
            .keymap
            .as_mut()
            .and_then(|keymap| keymap.key_typing(keysym, &modifiers.serialized));
        if let Some(code) = now {
            return Read::Seat(code);
        }
        let types_text = keysym.key_char().is_some_and(|c| !c.is_control());
        if types_text && !(modifiers.ctrl || modifiers.alt || modifiers.logo) {
            return self.type_keysym(keysym);
        }
        self.read_own_press(Some(keysym))
    }

    /// The motion of a pointer to `at`, or to the nearest point of `desktop`.
    pub(super) fn motion_to(
        &self,
        at: Point<f64, GlobalLogical>,
        desktop: &[Rect<f64, GlobalLogical>],
    ) -> Option<InputEvent> {
        if !(at.x().is_finite() && at.y().is_finite()) {
            return None;
        }
        let area = |frame: &koke_geom::OutputFrame| frame.logical_rect().to_f64();
        let at = onto_desktop(at, desktop)?;
        let (output, entry) = self
            .outputs
            .iter()
            .find(|(_, entry)| area(&entry.frame).contains_point(at))?;
        let origin = entry.frame.origin().to_f64();
        Some(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(at.x() - origin.x(), at.y() - origin.y()),
            time_us: micros(self.clock.now()),
        })
    }
}

/// The keysym as a keymap has it: clients name a character by its Unicode keysym too, which
/// no keymap has for those that have an older name.
fn in_a_keymap(keysym: u32) -> Keysym {
    match keysym {
        0x0100_0000..=0x0110_ffff => xkb::utf32_to_keysym(keysym & 0x00ff_ffff),
        _ => Keysym::new(keysym),
    }
}

impl Sender {
    /// Its `key` presses the seat's key `code`, if any; returns the one that goes down with
    /// it. One key more than it may hold is none.
    fn press(&mut self, key: SentKey, code: Option<Keycode>) -> Option<Keycode> {
        let full = self.keys.len() >= HELD_KEYS;
        let code = code.filter(|code| !full || self.holds(*code));
        if let SentKey::Keysym(keysym) = key {
            self.keyless.retain(|known| *known != keysym);
            if code.is_none() {
                self.keyless.push_back(keysym);
                let over = self.keyless.len().saturating_sub(HELD_KEYS);
                self.keyless.drain(..over);
            }
        }
        let code = code?;
        let down = self.holds(code);
        if matches!(key, SentKey::Keysym(_)) {
            // The key repeats, and types another keysym by now.
            self.keys
                .retain(|(sent, held)| matches!(sent, SentKey::Code(_)) || *held != code);
        }
        self.keys.push((key, code));
        (!down).then_some(code)
    }

    /// The seat's key that goes up with its `key`: with the last of those that press it.
    fn release(&mut self, key: SentKey, keymap: Option<&SeatKeymap>) -> Option<Keycode> {
        let at = match (self.keys.iter().position(|(sent, _)| *sent == key), key) {
            (Some(at), _) => at,
            (None, SentKey::Keysym(keysym)) => self.pressed_by_another_name(keysym, keymap)?,
            (None, SentKey::Code(_)) => return None,
        };
        let (_, code) = self.keys.remove(at);
        (!self.holds(code)).then_some(code)
    }

    fn holds(&self, code: Keycode) -> bool {
        self.keys.iter().any(|(_, held)| *held == code)
    }

    /// Which of `keys` a release names as `by`, which no press did. The modifiers may have
    /// changed since: clients name a key by what it types at its release. One that types both
    /// names in one layout is meant before others.
    ///
    /// The client's layout may be another than the seat's, so that nothing tells which key is
    /// meant: the first pressed goes up then. It may go early, but none stays down once each
    /// press has had its release. Modifiers are let go of without a press, and mean none.
    fn pressed_by_another_name(
        &mut self,
        by: Keysym,
        keymap: Option<&SeatKeymap>,
    ) -> Option<usize> {
        if let Some(at) = self.keyless.iter().position(|keysym| *keysym == by) {
            self.keyless.remove(at);
            return None;
        }
        let keysyms = || {
            let keys = self.keys.iter().enumerate();
            keys.filter_map(|(at, (sent, code))| match sent {
                SentKey::Keysym(pressed) => Some((at, *pressed, *code)),
                SentKey::Code(_) => None,
            })
        };
        let typing = keymap.and_then(|keymap| {
            let named = keysyms().filter_map(|(at, pressed, code)| {
                let layouts = keymap.layouts_typing(code, by);
                let both = layouts & keymap.layouts_typing(code, pressed);
                (layouts != 0).then_some((both == 0, at))
            });
            named.min().map(|(_, at)| at)
        });
        if typing.is_some() || by.is_modifier_key() {
            return typing;
        }
        let first = keysyms().find(|(_, pressed, _)| !pressed.is_modifier_key());
        if first.is_none() {
            self.keyless.pop_front();
        }
        first.map(|(at, ..)| at)
    }

    /// The frame of `scroll`, if it says anything: a stop only of an axis that scrolled.
    fn scroll(&mut self, scroll: SenderScroll, time_us: u64) -> Option<AxisFrame> {
        let SenderScroll {
            source,
            value,
            v120,
            stop,
        } = scroll;
        if !value.iter().all(|v| v.is_finite()) {
            return None;
        }
        let wheel = source == AxisSource::Wheel;
        let stops = [0, 1].map(|i| {
            let scrolling = self.scrolling[i] || (value[i] != 0.0 && !wheel);
            self.scrolling[i] = scrolling && !stop[i];
            scrolling && stop[i]
        });
        let says = value != [0.0; 2] || v120 != [0; 2] || stops != [false; 2];
        says.then_some(AxisFrame {
            source,
            relative_direction: [AxisRelativeDirection::Identical; 2],
            value,
            v120,
            stop: stops,
            time_us,
        })
    }
}

/// Mod+Shift+F12 on the seat's own keyboard ends every remote desktop session and the input
/// capture that goes on, and the agents' control with them (`control`'s take-back); returns
/// whether `event` did. The press is nobody else's, nor is another one of F12 while the
/// modifiers of the last are held: no client would see them with it.
pub(super) fn take_back(state: &mut State, event: &InputEvent) -> bool {
    let InputEvent::Key {
        code,
        pressed: true,
        source: KeySource::Physical,
        ..
    } = *event
    else {
        return false;
    };
    if !emergency::reclaim_code(code) {
        return false;
    }
    let taken = state.captures_input() || state.remotely_controlled();
    if !taken {
        let withheld: Vec<_> = state.input.control.physical_keys().collect();
        let modifiers = physical_mods(state, &withheld).unwrap_or_default();
        if state.agent_controls() || modifiers == Mods::default() {
            return false;
        }
    }
    let down = state.input.user_down.keys.clone();
    let mods = physical_mods(state, &down).unwrap_or_default();
    if mods != state.input.router.reclaim_mods() {
        return false;
    }
    state.input.control.withhold(code);
    state.end_capture(CaptureEnd::Disabled);
    state.end_remote_desktops();
    if state.agent_controls() {
        state.agent_decide(state.agent_revision(), Decision::TakeAll);
    }
    true
}
