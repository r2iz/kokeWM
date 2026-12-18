// SPDX-License-Identifier: GPL-3.0-or-later
//! The entry binding chain of the declared modes (J-5398; m7-plan 4.6; O3).
//!
//! | Entry | Opens |
//! |---|---|
//! | config.toml's `[bindings]` action (`expo`, `switcher`, `switcher-backward`, `fast-switcher`, `fast-switcher-backward`, and their yielding defaults Mod+E, Alt+Tab, Alt+Shift+Tab, Alt+Escape, Alt+Shift+Escape) | the mode whose entry names the action (a `-backward` action, else the mode naming the action without it: its key then steps back), a mode of the policy's own before the default package's (the default package declares one for each action: O4); none: nothing on the product path (m7-plan 4.8's emergency path: the action's key is warned of once a session), today's Rust mode only while kokeWM's built-ins stand in (the tests' fixtures: the parity tool's reference side) |
//! | the pointer's entry (modifiers held exactly, a button) | after wrot's drag (`begin_effect_drag`): a mode of that entry, a mode of the policy's own before the default package's (J-6816); a press its gate refuses is swallowed; one whose mode the CPU watch stopped is as none (J-7036). None: the press is the window's on the product path, today's cube while the built-ins stand in |
//! | a declared key entry with no `config_action` | nothing: kokeWM opens a mode by config.toml's `[bindings]` name its `config_action` gives, never by the entry's keys alone (warned of once a revision as the modes are taken: J-6796) |
//! | the switcher's default keys | the switcher's while the mode that `switcher` names (or, while the built-ins stand in, today's switcher) may run: its paths' trials and budgets and the CPU watch let it; else the policy's order (`SwitcherKeys::Policy`), as on the emergency path |
//!
//! The configured keys keep their tiers, refusals (`BINDING_REFUSAL_CONFIGURED`) and the
//! shortcuts inhibitor as today: the chain only changes what the action opens. A declared
//! entry key with no `config_action` opens nothing (the default package names one for each of
//! its key modes; a tier of the declared keys of their own is left for later: J-6796).

use koke_policy::contract::{OverviewEntry, OverviewModeId, OverviewOpener};

use super::super::declared::facts::{DrawPath, draw_paths};
use super::super::declared::mode::{Action, GroupCause, Paging, SnapTo};
use super::{Opening, State};
use crate::input::binding::{BindingSpec, Mods};

/// The mode a config action names in `entries` (the module's table), if any.
fn named(
    entries: &[(OverviewModeId, OverviewEntry, bool)],
    action: &str,
) -> Option<OverviewModeId> {
    let names = |id: &(OverviewModeId, OverviewEntry, bool), wanted: &str| {
        id.1.config_action.as_deref() == Some(wanted)
    };
    let pick = |wanted: &str| {
        let mut named: Vec<&(OverviewModeId, OverviewEntry, bool)> =
            entries.iter().filter(|e| names(e, wanted)).collect();
        named.sort_by_key(|(id, _, default_package)| (*default_package, *id));
        named.first().map(|(id, ..)| *id)
    };
    pick(action).or_else(|| action.strip_suffix("-backward").and_then(pick))
}

impl State {
    /// The entries of the modes kokeWM holds of the set the modes come from, as it took them
    /// last: (id, entry, whether the default package's).
    fn declared_entries(&self) -> Vec<(OverviewModeId, OverviewEntry, bool)> {
        let held: Vec<OverviewModeId> = self.declared_overviews.held_ids();
        let (set, _) = self.overview_declarations();
        held.into_iter()
            .filter_map(|id| {
                let declare = set.mode(id)?;
                let entry = declare.body.as_ref()?.entry.clone()?;
                Some((id, entry, declare.default_package))
            })
            .collect()
    }

    /// The declared mode config action `action` opens, if one (the module's table).
    pub(crate) fn declared_for_action(&self, action: &str) -> Option<OverviewModeId> {
        named(&self.declared_entries(), action)
    }

    /// A pointer cube that pages through groups, in the entry chain's priority order.
    pub(in crate::app::overview) fn declared_pad_cube(
        &mut self,
    ) -> Option<(OverviewModeId, Paging)> {
        self.follow_declared_overviews();
        self.declared_entries()
            .into_iter()
            .filter_map(|(id, entry, default)| {
                let mode = self.declared_overviews.held(id)?;
                let drag = mode.drag.as_ref()?;
                let SnapTo::Pages(paging) = drag.snap else {
                    return None;
                };
                (matches!(entry.kind, OverviewOpener::Pointer(_))
                    && mode.properties.group_cause == GroupCause::Cube
                    && drag.on_release == Some(Action::ShowGroup)
                    && draw_paths(mode.properties.source, &mode.templates)
                        .contains(&DrawPath::Cube))
                .then_some((default, id, paging))
            })
            .min_by_key(|&(default, id, _)| (default, id))
            .map(|(_, id, paging)| (id, paging))
    }

    /// Config action `action` was set off (by `opening`'s key): the declared mode it names
    /// opens on the output under the pointer (else the focused window's). Whether a declared
    /// mode answers the action (opened or not: then today's Rust mode does not open).
    pub(crate) fn open_declared_by_action(&mut self, action: &str, opening: Opening) -> bool {
        self.follow_declared_overviews();
        let Some(id) = self.declared_for_action(action) else {
            return false;
        };
        let output = self.pointer_output().or_else(|| {
            self.windows
                .focus()
                .and_then(|id| self.windows.output_of(id))
        });
        if let Some(output) = output {
            self.open_declared_mode(id, output, opening);
        }
        true
    }

    /// The first press of `button` (no other button down): a declared mode whose pointer
    /// entry it is (its modifiers held exactly) opens on the output under the pointer and
    /// the press is the mode's (true), whether its gate lets it open or not; otherwise, when
    /// its source has no item there (today's cube with no groups on its row) or the CPU watch
    /// stopped it (as if no mode were bound: m7-plan 4.8, 4.11; J-7036), it is the press's
    /// own (false).
    pub(crate) fn begin_declared_pointer(&mut self, button: u32) -> bool {
        if self.session_locked() || self.mode_owns_pointer() {
            return false;
        }
        self.follow_declared_overviews();
        let held = self.held_modifiers();
        let mod_key = self.config_bindings().table.mod_key();
        let Some(id) = pointer_entry(&self.declared_entries(), button, held, mod_key) else {
            return false;
        };
        let stopped = (self.declared_overviews.held(id))
            .is_some_and(|mode| !self.declared_overviews.may_open(mode));
        if stopped {
            tracing::debug!(
                id = id.0,
                "a press on the pointer entry of a mode the CPU watch stopped is the window's"
            );
            return false;
        }
        let Some(output) = self.pointer_output() else {
            return false;
        };
        if !self.declared_mode_has_items(id, output) {
            return false;
        }
        let opening = Opening {
            pointer: true,
            ..Opening::default()
        };
        if !self.open_declared_mode(id, output, opening) {
            self.swallow_press(button);
        }
        true
    }

    /// Overview action `action` opened no declared mode: whether today's Rust mode opens for
    /// it, as while kokeWM's built-ins stand in (the module's table). Once they are retired
    /// none opens, and the action's key is warned of once a session (m7-plan 4.8).
    pub(crate) fn built_in_mode_opens(&mut self, action: &'static str) -> bool {
        if self.built_in_modes_stand_in() {
            return true;
        }
        if self.overview.unanswered.insert(action) {
            tracing::warn!(
                action,
                source = self.overview_source_name(),
                "no overview mode opens for this config action: no declared mode names it (no \
                 copy of the default package's modes yet, or a policy without them); warned \
                 once a session"
            );
        }
        false
    }

    /// Whether today's Rust modes stand in for the declared ones: only while kokeWM's
    /// built-ins do (`BuiltIns::StandIn`, the tests' fixtures).
    pub(crate) fn built_in_modes_stand_in(&self) -> bool {
        self.policy.built_ins == crate::app::declared_copy::source::BuiltIns::StandIn
    }

    /// Whether the declared mode the `switcher` action opens may run now (its paths' gates and
    /// the CPU watch), if one is named: whom the switcher's default keys are for.
    pub(crate) fn declared_switcher_may_run(&self) -> Option<bool> {
        let id = self.declared_for_action("switcher")?;
        let mode = std::rc::Rc::clone(self.declared_overviews.held(id)?);
        let paths = draw_paths(mode.properties.source, &mode.templates);
        Some(self.overview_paths_may_run(&paths) && self.declared_overviews.may_open(&mode))
    }
}

/// The mode in `entries` whose pointer entry a press of `button` with `held` is (its
/// modifiers, read with `mod_key`, held exactly), if any: a mode of the policy's own before
/// the default package's, then the smaller id (J-6816; the config actions' order, J-6795).
fn pointer_entry(
    entries: &[(OverviewModeId, OverviewEntry, bool)],
    button: u32,
    held: Mods,
    mod_key: crate::input::binding::ModKey,
) -> Option<OverviewModeId> {
    entries
        .iter()
        .filter(|(_, entry, _)| {
            matches!(&entry.kind, OverviewOpener::Pointer(p)
                if p.button == button && pointer_mods(&p.modifiers, mod_key) == Some(held))
        })
        .min_by_key(|(id, _, default_package)| (*default_package, *id))
        .map(|(id, ..)| *id)
}

/// The modifiers `spec` names ("Alt+Ctrl"), if it reads.
fn pointer_mods(spec: &str, mod_key: crate::input::binding::ModKey) -> Option<Mods> {
    BindingSpec::parse(&format!("{spec}+a"), mod_key)
        .ok()
        .map(|parsed| parsed.mods)
}

#[cfg(test)]
mod tests {
    use koke_policy::contract::{BindingFlags, OverviewEntry, OverviewModeId, OverviewOpener};

    use super::named;

    fn entry(
        id: u32,
        action: Option<&str>,
        default_package: bool,
    ) -> (OverviewModeId, OverviewEntry, bool) {
        (
            OverviewModeId(id),
            OverviewEntry {
                kind: OverviewOpener::Key("Super+E".into()),
                flags: BindingFlags::default(),
                config_action: action.map(str::to_owned),
            },
            default_package,
        )
    }

    /// A mode of the policy's own before the default package's; a `-backward` action falls
    /// back to the mode naming the action without it; an action no mode names is none.
    #[test]
    fn an_action_names_the_policy_s_mode_first_then_the_default_package_s() {
        let entries = [
            entry(1, Some("expo"), true),
            entry(2, Some("expo"), false),
            entry(3, Some("switcher"), true),
            entry(4, None, false),
        ];
        assert_eq!(named(&entries, "expo"), Some(OverviewModeId(2)));
        assert_eq!(named(&entries, "switcher"), Some(OverviewModeId(3)));
        assert_eq!(
            named(&entries, "switcher-backward"),
            Some(OverviewModeId(3))
        );
        assert_eq!(named(&entries, "fast-switcher"), None);
        assert_eq!(named(&entries[..1], "expo"), Some(OverviewModeId(1)));
    }
}

/// The tests of the pointer's entry (J-6816).
#[cfg(test)]
mod pointer_tests {
    use koke_policy::contract::{
        BindingFlags, OverviewEntry, OverviewModeId, OverviewOpener, OverviewPointerEntry,
    };

    use super::pointer_entry;
    use crate::input::binding::{ModKey, Mods};

    fn pointer(
        id: u32,
        modifiers: &str,
        button: u32,
        default_package: bool,
    ) -> (OverviewModeId, OverviewEntry, bool) {
        (
            OverviewModeId(id),
            OverviewEntry {
                kind: OverviewOpener::Pointer(OverviewPointerEntry {
                    modifiers: modifiers.into(),
                    button,
                }),
                flags: BindingFlags::default(),
                config_action: None,
            },
            default_package,
        )
    }

    const LEFT: u32 = 0x110;
    const RIGHT: u32 = 0x111;

    fn alt_ctrl() -> Mods {
        Mods {
            alt: true,
            ctrl: true,
            ..Mods::default()
        }
    }

    /// J-6816: of the modes whose pointer entry the press is (its modifiers held exactly, its
    /// button), a mode of the policy's own goes before the default package's (as the config
    /// actions' chain: J-6795), then the smaller id; other modifiers or buttons are none.
    #[test]
    fn a_pointer_entry_opens_the_policy_s_mode_before_the_default_package_s() {
        let entries = [
            pointer(1, "Alt+Ctrl", LEFT, true),
            pointer(5, "Alt+Ctrl", LEFT, false),
            pointer(3, "Alt+Ctrl", LEFT, false),
            pointer(2, "Alt", LEFT, false),
            pointer(4, "Alt+Ctrl", RIGHT, false),
        ];
        let held = alt_ctrl();
        assert_eq!(
            pointer_entry(&entries, LEFT, held, ModKey::Super),
            Some(OverviewModeId(3))
        );
        assert_eq!(
            pointer_entry(&entries[..1], LEFT, held, ModKey::Super),
            Some(OverviewModeId(1)),
            "the default package's when it is the only one"
        );
        assert_eq!(
            pointer_entry(&entries, RIGHT, held, ModKey::Super),
            Some(OverviewModeId(4))
        );
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        assert_eq!(
            pointer_entry(&entries, LEFT, alt, ModKey::Super),
            Some(OverviewModeId(2)),
            "held exactly"
        );
        assert_eq!(
            pointer_entry(&entries, LEFT, Mods::default(), ModKey::Super),
            None
        );
    }
}
