// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys of an open declared mode (m7-plan 4.6; O3): the mode's declared keys first, in
//! their order (a holding mode's held modifiers aside, so that its `Tab` is Alt+Tab while Alt
//! holds it), then Escape and the opening binding again, which close it (a holding mode without
//! a release input, the expo, takes its opening binding before its keys). The release of the
//! held modifiers (but Shift) is the mode's `release` input, once, a Custom action waiting
//! or not (a choice it makes lapses the request). While a Custom action waits for the
//! policy, of the other keys only Escape (and the opening binding) acts: it closes the mode
//! and the request lapses. So it is while a window is lifted (m8-plan 3.3, J-8451): Escape and
//! the opening binding close the mode without a send, the declared keys do nothing. A key no declaration parses is left out (koke-policy checked the
//! form; a key name xkb does not know is the user's to see in the log, once for the mode's
//! revision).

use super::super::ModeKey;
use super::super::declared::check::DeclaredMode;
use super::super::declared::mode::{Action, On};
use super::super::machine::Phase;
use super::pointer::Press;
use crate::app::State;
use crate::input::binding::{BindingError, BindingSpec, ModKey, Mods};
use crate::input::table::matches;
use koke_time::Clock as _;
use smithay::input::keyboard::Keysym;

/// A declared key and its action.
#[derive(Clone, Debug)]
pub(crate) struct DeclaredKey {
    spec: BindingSpec,
    action: Action,
}

/// `mode`'s keys, parsed with `mod_key` for `Mod`, and the errors of those kokeWM cannot read.
pub(super) fn parse(mode: &DeclaredMode, mod_key: ModKey) -> (Vec<DeclaredKey>, Vec<BindingError>) {
    let mut unreadable = Vec::new();
    let keys = (mode.inputs.iter())
        .filter_map(|input| match &input.on {
            On::Key(key) => match BindingSpec::parse(key, mod_key) {
                Ok(spec) => Some(DeclaredKey {
                    spec,
                    action: input.action,
                }),
                Err(error) => {
                    unreadable.push(error);
                    None
                }
            },
            On::Click(_) | On::Release | On::Drop(_) => None,
        })
        .collect();
    (keys, unreadable)
}

/// `mods` without `held`.
fn without(mods: Mods, held: Option<Mods>) -> Mods {
    let Some(held) = held else {
        return mods;
    };
    Mods {
        ctrl: mods.ctrl && !held.ctrl,
        alt: mods.alt && !held.alt,
        shift: mods.shift,
        logo: mods.logo && !held.logo,
    }
}

/// Whether any of `held` is down in `mods`.
fn holds(held: Mods, mods: Mods) -> bool {
    (held.alt && mods.alt) || (held.ctrl && mods.ctrl) || (held.logo && mods.logo)
}

impl State {
    /// `mode`'s keys as [`parse`] reads them; those kokeWM cannot read are warned of once for
    /// the mode's revision, not on each open (AU-11).
    pub(super) fn declared_keys(&mut self, mode: &DeclaredMode) -> Vec<DeclaredKey> {
        let (keys, unreadable) = parse(mode, self.config_bindings().table.mod_key());
        if !unreadable.is_empty()
            && self
                .overview
                .unreadable_keys
                .insert((mode.id, mode.revision))
        {
            for error in unreadable {
                tracing::warn!(id = mode.id, %error, "a declared mode's key kokeWM cannot read");
            }
        }
        keys
    }

    /// A key the open declared mode owns (the module's rules).
    pub(in crate::app::overview) fn declared_key(&mut self, key: &ModeKey) {
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        let waiting = open.customs.waiting(now);
        if let Some(held) = open.held
            && !holds(held, key.mods)
        {
            open.held = None;
            let release = (open.mode.inputs.iter())
                .find(|input| input.on == On::Release)
                .map(|input| input.action);
            // The release is the user's last word on a holding mode: it acts while a Custom
            // action waits too (its choice lapses the request), or the mode would stay open
            // with the modifiers up.
            if let Some(action) = release {
                self.declared_action(action, super::ActedBy::Key);
            }
            return;
        }
        if !key.pressed || !matches!(self.overview_phase(), Phase::Opening | Phase::Active) {
            return;
        }
        let lifted = (self.overview.declared.as_ref())
            .is_some_and(|open| matches!(open.press, Some(Press::Lifted(_))));
        if !waiting && !lifted && self.declared_key_taken(key) {
            return;
        }
        let escape = key.syms.contains(&Keysym::Escape);
        let again =
            (self.overview.toggle.as_ref()).is_some_and(|toggle| matches(toggle, &key.input()));
        if escape || again {
            self.cancel_overview();
        }
    }

    /// The open mode's declared key for `key`, if one: its action is carried out (nothing
    /// while a Custom action waits). Whether the mode declares the key.
    pub(super) fn declared_key_taken(&mut self, key: &ModeKey) -> bool {
        let now = self.clock.now();
        let Some(open) = &self.overview.declared else {
            return false;
        };
        // A mode that holds the modifiers only to read its keys without them (no release
        // input: the expo) takes its opening binding before its keys, as today's expo does:
        // the opening press only opens it, a second one closes it (AU-1's verifier).
        let only_reads_held =
            open.held.is_some() && !open.mode.inputs.iter().any(|i| i.on == On::Release);
        if only_reads_held
            && (self.overview.toggle.as_ref()).is_some_and(|toggle| matches(toggle, &key.input()))
        {
            return false;
        }
        let mut input = key.input();
        input.mods = without(key.mods, open.held);
        let Some(action) = (open.keys.iter())
            .find(|k| matches(&k.spec, &input))
            .map(|k| k.action)
        else {
            return false;
        };
        if open.customs.waiting(now) {
            return true;
        }
        self.declared_action(action, super::ActedBy::Key);
        true
    }
}
