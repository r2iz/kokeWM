// SPDX-License-Identifier: GPL-3.0-or-later
//! The input method's keyboard grab (m2-plan 3.2, 3.3, 14.4): kokeWM's own, not Smithay's
//! grab slot. While the seat's input method holds a grab and is active for a text input,
//! the screen is unlocked and the user does not bypass it, the key router's stage 4 takes
//! the keys for it (`app::input`), and they are sent here.
//!
//! - At its start a grab is sent the seat keyboard's real keymap (never `no_keymap`: fcitx5
//!   would wait for one), the key repeat and the modifiers, the held ones included. After
//!   that it is sent the keymap and the repeat again when the configuration changes them,
//!   and the modifiers whenever they change, whatever key changed them.
//! - When the grab stops taking keys (the input method is deactivated, the grab is released
//!   or replaced, the input method goes, the screen locks, the user bypasses it), the
//!   router gives up the presses it took: a grab that is still there gets their releases
//!   now, and their own releases are swallowed when they come.
//! - At a deactivation they are given up before the input method hears of it, also when it
//!   is activated again at once for another text input: the input method lets go of its
//!   grab at the deactivation (fcitx5 at its `done`), would discard the releases that come
//!   after, and would go on repeating a key it never heard released (m2-plan I8). A key held
//!   while a grab starts was not the grab's: its release goes where its press went.
//! - Mod+Ctrl+Shift+I bypasses the input method: the keys go to the client until it is
//!   pressed again.
//!
//! Smithay keeps the keyboard's keymap file to itself, so the grab is sent a keymap of its
//! own compiled from the same names (`GrabKeymap`), when a grab first needs it.

use koke_resource::census::Tracked;
use koke_time::{Clock, MonoTime};
use smithay::backend::input::InputTime;
use smithay::input::keyboard::{
    Keycode, KeymapFile, ModifiersState, SerializedMods, XkbConfig, xkb,
};
use smithay::utils::{SERIAL_COUNTER, Serial};

use super::super::State;
use super::super::census_keys::IME_KEYBOARD_GRABS;
use super::super::input::micros;
use super::super::seat::{repeat_args, us_layout};
use crate::config::KeyboardConfig;
use crate::ime::relay::InputMethodId;
use crate::input::repeat::RepeatInfo;
use crate::protocols::input_method_v2::{KeyboardGrab, KeyboardGrabId};

/// The input method's keyboard grab and what it is sent.
#[derive(Default)]
pub(super) struct ImeGrab {
    held: Option<HeldGrab>,
    /// The grab that took the keys when it was last looked at.
    taking: Option<KeyboardGrabId>,
    /// The user bypasses the input method.
    bypassed: bool,
    keymap: GrabKeymap,
    /// The key repeat of the seat's keyboard.
    repeat: RepeatInfo,
}

impl ImeGrab {
    /// The text of the keymap the seat's keyboard reads keys with (as the clients and the
    /// grab are sent it), if it compiles.
    pub(super) fn keymap_text(&mut self) -> Option<&str> {
        self.keymap.get().map(|keymap| keymap.text.as_str())
    }
}

/// The seat's input method's grab and what it was last sent.
struct HeldGrab {
    input_method: InputMethodId,
    grab: KeyboardGrab,
    /// The text of the keymap.
    keymap: Option<String>,
    repeat: Option<RepeatInfo>,
    modifiers: Option<SerializedMods>,
    _tracked: Tracked,
}

/// The keymap the seat's keyboard reads keys with, as the grab is sent it.
#[derive(Default)]
struct GrabKeymap {
    /// What the keyboard's keymap was last made from (xkbcommon's default at first, as the
    /// seat's keyboard starts with).
    names: KeyboardConfig,
    /// The keymap of `names`, once a grab needed it.
    compiled: Option<CompiledKeymap>,
}

struct CompiledKeymap {
    text: String,
    file: KeymapFile,
}

impl GrabKeymap {
    /// The keyboard's keymap is made from `names` from now on.
    fn configure(&mut self, names: &KeyboardConfig) {
        self.names = names.clone();
        self.compiled = None;
    }

    /// The keymap, compiled as the seat's keyboard compiled it: from the names, else (at
    /// the start, as `app::seat` falls back) the us layout. None if neither compiles.
    fn get(&mut self) -> Option<&CompiledKeymap> {
        if self.compiled.is_none() {
            self.compiled = compile(self.names.xkb()).or_else(|| compile(us_layout()));
        }
        self.compiled.as_ref()
    }
}

fn compile(names: XkbConfig<'_>) -> Option<CompiledKeymap> {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let keymap = xkb::Keymap::new_from_names(
        &context,
        names.rules,
        names.model,
        names.layout,
        names.variant,
        names.options,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )?;
    Some(CompiledKeymap {
        text: keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1),
        file: KeymapFile::new(&keymap),
    })
}

impl State {
    /// Whether the input method's grab takes the keys now (the router's stage 4).
    pub(crate) fn input_method_grabs_keys(&self) -> bool {
        self.grab_taking_keys().is_some()
    }

    /// Sends key `code` to the grab, which took it, pressed or released at `time_us`.
    pub(crate) fn send_grab_key(&self, serial: Serial, time_us: u64, code: Keycode, pressed: bool) {
        if let Some(held) = &self.ime.grab.held {
            let time = InputTime::from_micros(time_us).millis();
            held.grab.key(serial, time, code, pressed);
        }
    }

    /// Tells the grab of the modifiers `mods`, if they changed since it was last told.
    pub(crate) fn send_grab_modifiers(&mut self, mods: &ModifiersState) {
        if let Some(held) = &mut self.ime.grab.held
            && held.modifiers != Some(mods.serialized)
        {
            held.modifiers = Some(mods.serialized);
            held.grab
                .modifiers(SERIAL_COUNTER.next_serial(), mods.serialized);
        }
    }

    /// The seat's keyboard repeats keys as `settings` says from now on, and reads them with
    /// its keymap if it was `applied`: the grab is sent what changed of them.
    pub(crate) fn grab_keyboard_configured(&mut self, settings: &KeyboardConfig, applied: bool) {
        if applied {
            self.ime.grab.keymap.configure(settings);
        }
        self.ime.grab.repeat = settings.repeat;
        if self.ime.grab.held.is_some() {
            self.update_grab();
            let mods = self.seat.keyboard.modifier_state();
            self.send_grab_modifiers(&mods);
        }
    }

    /// Turns the bypass of the input method on, or off again (Mod+Ctrl+Shift+I).
    pub(crate) fn toggle_ime_bypass(&mut self) {
        let bypassed = !self.ime.grab.bypassed;
        self.ime.grab.bypassed = bypassed;
        if bypassed {
            tracing::info!("bypassing the input method: the keys go to the focus");
        } else {
            tracing::info!("the input method gets the keys again");
        }
        self.follow_grab(None);
    }

    /// Input method `input_method` grabbed the keyboard with `grab`: it is sent the keymap,
    /// the repeat and the modifiers, and takes the keys from now on if the input method is
    /// active. A grab it had before ends.
    pub(super) fn start_grab(&mut self, input_method: InputMethodId, grab: KeyboardGrab) {
        tracing::debug!("the input method grabbed the keyboard");
        if let Some(old) = self.ime.grab.held.take() {
            self.follow_grab(Some(&old.grab));
        }
        let mods = self.seat.keyboard.modifier_state();
        self.ime.grab.held = Some(HeldGrab {
            input_method,
            grab,
            keymap: None,
            repeat: None,
            modifiers: None,
            _tracked: self.census.track(IME_KEYBOARD_GRABS),
        });
        self.update_grab();
        self.send_grab_modifiers(&mods);
        self.follow_grab(None);
    }

    /// Keyboard grab `id` is released.
    pub(super) fn end_grab(&mut self, id: KeyboardGrabId) {
        if self
            .ime
            .grab
            .held
            .as_ref()
            .is_some_and(|held| held.grab.id() == id)
        {
            self.ime.grab.held = None;
            self.follow_grab(None);
        }
    }

    /// Input method `input_method` is gone, and its grab with it: nothing is sent to it.
    pub(super) fn forget_grab_of(&mut self, input_method: InputMethodId) {
        if self
            .ime
            .grab
            .held
            .as_ref()
            .is_some_and(|held| held.input_method == input_method)
        {
            self.ime.grab.held = None;
            self.follow_grab(None);
        }
    }

    /// Follows whether the grab takes the keys: when the grab that took them stops, the
    /// router gives up the presses it took, and that grab, if it is still there (`ending`
    /// is the one being replaced), gets their releases. This may run inside Smithay's change
    /// of the keyboard focus: it does not use the seat's keyboard.
    pub(super) fn follow_grab(&mut self, ending: Option<&KeyboardGrab>) {
        let now = self.grab_taking_keys();
        let before = std::mem::replace(&mut self.ime.grab.taking, now);
        let Some(before) = before.filter(|&before| Some(before) != now) else {
            return;
        };
        let released = self.input.im_released();
        let held = self.ime.grab.held.as_ref().map(|held| &held.grab);
        if let Some(grab) = ending
            .into_iter()
            .chain(held)
            .find(|grab| grab.id() == before)
        {
            release_on(grab, released, self.clock.now());
        }
    }

    /// The input method is about to hear it is deactivated, and lets go of its grab then
    /// (fcitx5 at once, at the deactivation's `done`): the router gives up the presses the
    /// grab took, and the grab gets their releases now, before the deactivation. Also when
    /// the input method is activated again at once (for another text input), with the same
    /// grab. This may run inside Smithay's change of the keyboard focus: it does not use the
    /// seat's keyboard.
    pub(super) fn release_grab_keys(&mut self) {
        if self.ime.grab.held.is_none() {
            return;
        }
        let released = self.input.im_released();
        if let Some(held) = &self.ime.grab.held {
            release_on(&held.grab, released, self.clock.now());
        }
    }

    /// The grab that takes the keys now, if one does.
    fn grab_taking_keys(&self) -> Option<KeyboardGrabId> {
        let held = self.ime.grab.held.as_ref()?;
        let takes = self.ime.relay.im_active() && !self.ime.grab.bypassed && !self.session_locked();
        takes.then(|| held.grab.id())
    }

    /// Sends the grab the keymap and the repeat, where they are not what it was sent.
    fn update_grab(&mut self) {
        let ime = &mut self.ime.grab;
        let Some(held) = &mut ime.held else {
            return;
        };
        if let Some(keymap) = ime.keymap.get()
            && held.keymap.as_deref() != Some(keymap.text.as_str())
        {
            match held.grab.keymap(&keymap.file) {
                Ok(()) => held.keymap = Some(keymap.text.clone()),
                Err(e) => tracing::warn!(%e, "cannot send the keymap to the input method"),
            }
        }
        if held.repeat != Some(ime.repeat) {
            held.repeat = Some(ime.repeat);
            let (delay, rate) = repeat_args(ime.repeat);
            held.grab.repeat_info(rate, delay);
        }
    }
}

/// Sends `grab` the releases of `keys`, at `now`.
fn release_on(grab: &KeyboardGrab, keys: Vec<Keycode>, now: MonoTime) {
    let time = InputTime::from_micros(micros(now)).millis();
    for code in keys {
        grab.key(SERIAL_COUNTER.next_serial(), time, code, false);
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
