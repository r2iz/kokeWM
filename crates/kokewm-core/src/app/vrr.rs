// SPDX-License-Identifier: GPL-3.0-or-later
//! The VRR policy (m5a-plan V3, 4.6; m5a-tables 4.1–4.3; ADR-028 decision 16): what each
//! output's content asks of its VRR, under its mode, and the value wanted of it after the
//! debounce and cooldown (`output::vrr::VrrDebounce`).
//!
//! - **What is read** ([`VrrFacts`], [`State::vrr_facts`]): whether the output is stopped
//!   (powered off, or its session inactive), the lock, a color switch of its head (the
//!   backend's), an overview mode shown on it, whether the front-most window shown there is
//!   fullscreen, and the focused window where it is shown there: the `[[vrr.rule]]` it
//!   matches, whether its client says it shows a game (wp_content_type_v1, whose global
//!   `app::globals` serves) and whether it fills the output (fullscreen or maximized).
//! - **The table** ([`content_ask`], m5a-tables 4.2, the first row that holds wins): the
//!   output stopped, the lock, a color switch and an overview forbid VRR (it is left at
//!   once); a focused rule `off` leaves it; the front-most window fullscreen, a focused rule
//!   `on` and a focused game filling the output enter it; anything else leaves it.
//! - **The modes** ([`mode_ask`], m5a-tables 4.1): `off` forbids it; `always` enters it but
//!   where the first four rows forbid it; `on-demand` follows the table. A head whose monitor
//!   needs a modeset to switch VRR (the backend found out) runs as `always` without the
//!   forbids (m5a-plan 12 の 4: its value changes only with the modesets made anyway, so it
//!   is kept on rather than left off by a forbid that has ended by the next one).
//! - **The debounce** ([`OutputVrrPolicy`]): entering is at once, leaving after the ask to
//!   leave held 500 ms or at once under a forbid, and no entry within a second of an exit.
//!
//! The backend applies the value wanted (the TTY: `app::tty::vrr`); an output that cannot
//! run at a variable refresh runs without it whatever is wanted.

#[cfg(test)]
mod tests;

use koke_time::MonoTime;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::with_states;
use smithay::wayland::content_type::ContentTypeSurfaceCachedState;
use wayland_protocols::wp::content_type::v1::server::wp_content_type_v1::Type as ContentType;

use super::State;
use crate::config::RuleVrr;
use crate::input::OutputId;
use crate::output::vrr::{DebounceStep, VrrAsk, VrrDebounce, VrrMode};
use crate::wm::WindowId;
use crate::wm::ops::WindowMode;

/// Why an output's VRR is asked as it is: a row of m5a-tables 4.2, or its mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrReason {
    /// The output is powered off, or not there.
    Stopped,
    /// Its session is not active (another VT is shown).
    Inactive,
    /// The session is locked.
    Locked,
    /// Its head switches its color.
    ColorSwitch,
    /// An overview mode is shown on it.
    Overview,
    /// The focused window shown there matches a `[[vrr.rule]]` `off`.
    RuleOff,
    /// The front-most window shown there is fullscreen.
    Fullscreen,
    /// The focused window shown there matches a `[[vrr.rule]]` `on`.
    RuleOn,
    /// The focused window shown there is a game (its content type) and fills the output.
    Game,
    /// Nothing asks for VRR.
    NoTrigger,
    /// Its mode is `off`.
    ModeOff,
    /// Its mode is `always` (or its monitor switches VRR only with a modeset).
    Always,
    /// Opt-in flicker stability policy temporarily holds fixed refresh without a modeset.
    FlickerHold,
}

impl VrrReason {
    /// Its name in the log and in `kokectl output status`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Inactive => "inactive",
            Self::Locked => "lock",
            Self::ColorSwitch => "color-switch",
            Self::Overview => "overview",
            Self::RuleOff => "rule-off",
            Self::Fullscreen => "fullscreen",
            Self::RuleOn => "rule-on",
            Self::Game => "game",
            Self::NoTrigger => "no-trigger",
            Self::ModeOff => "mode-off",
            Self::Always => "always",
            Self::FlickerHold => "flicker-hold",
        }
    }

    /// How `vrr exit` tells an exit for this reason (m5a-s9 3.3): `forbidden:<reason>` for an
    /// exit at once (a forbid, or the mode `off`), `debounce` for one after the ask to leave
    /// held.
    pub(crate) fn exit_name(self) -> String {
        match self {
            Self::Stopped
            | Self::Inactive
            | Self::Locked
            | Self::ColorSwitch
            | Self::Overview
            | Self::ModeOff
            | Self::FlickerHold => format!("forbidden:{}", self.name()),
            Self::RuleOff
            | Self::NoTrigger
            | Self::Fullscreen
            | Self::RuleOn
            | Self::Game
            | Self::Always => "debounce".to_owned(),
        }
    }
}

/// The focused window, where it is shown on the output the facts are of.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FocusedWindow {
    /// What the first `[[vrr.rule]]` it matches asks, if one does.
    pub(crate) rule: Option<RuleVrr>,
    /// Its client says it shows a game (wp_content_type_v1).
    pub(crate) game: bool,
    /// It is fullscreen or maximized.
    pub(crate) fills: bool,
}

/// What the VRR policy reads of one output at one time (m5a-tables 4.2's conditions).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct VrrFacts {
    /// The output is powered off, or not there.
    pub(crate) stopped: bool,
    /// Its session is not active.
    pub(crate) inactive: bool,
    pub(crate) locked: bool,
    /// Its head switches its color (the backend's to tell).
    pub(crate) color_switch: bool,
    /// An overview mode is shown on it.
    pub(crate) overview: bool,
    /// The front-most window shown on it is fullscreen.
    pub(crate) front_fullscreen: bool,
    /// The focused window, if it is shown on it.
    pub(crate) focused: Option<FocusedWindow>,
}

impl VrrFacts {
    /// The forbidding row of m5a-tables 4.2 that holds (rows 1–4), if one does.
    fn forbids(&self) -> Option<VrrReason> {
        if self.stopped {
            Some(VrrReason::Stopped)
        } else if self.inactive {
            Some(VrrReason::Inactive)
        } else if self.locked {
            Some(VrrReason::Locked)
        } else if self.color_switch {
            Some(VrrReason::ColorSwitch)
        } else if self.overview {
            Some(VrrReason::Overview)
        } else {
            None
        }
    }
}

/// What the content of an output asks of its VRR (m5a-tables 4.2: the first row that holds).
pub(crate) fn content_ask(facts: &VrrFacts) -> (VrrAsk, VrrReason) {
    if let Some(reason) = facts.forbids() {
        return (VrrAsk::Forbidden, reason);
    }
    let focused = facts.focused.unwrap_or_default();
    if focused.rule == Some(RuleVrr::Off) {
        (VrrAsk::Leave, VrrReason::RuleOff)
    } else if facts.front_fullscreen {
        (VrrAsk::Enter, VrrReason::Fullscreen)
    } else if focused.rule == Some(RuleVrr::On) {
        (VrrAsk::Enter, VrrReason::RuleOn)
    } else if focused.game && focused.fills {
        (VrrAsk::Enter, VrrReason::Game)
    } else {
        (VrrAsk::Leave, VrrReason::NoTrigger)
    }
}

/// What an output in `mode` asks of its VRR with `facts` (m5a-tables 4.1); `pinned`: its
/// monitor switches VRR only with a modeset, and it runs as `always` without the forbids.
pub(crate) fn mode_ask(mode: VrrMode, pinned: bool, facts: &VrrFacts) -> (VrrAsk, VrrReason) {
    match mode {
        VrrMode::Off => (VrrAsk::Forbidden, VrrReason::ModeOff),
        VrrMode::OnDemand | VrrMode::Always if pinned => (VrrAsk::Enter, VrrReason::Always),
        VrrMode::Always => facts
            .forbids()
            .map_or((VrrAsk::Enter, VrrReason::Always), |reason| {
                (VrrAsk::Forbidden, reason)
            }),
        VrrMode::OnDemand => content_ask(facts),
    }
}

/// What a step of an output's policy did to the value wanted of it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum VrrPolicyStep {
    /// VRR is wanted from now on, for `reason`.
    Entered(VrrReason),
    /// VRR is no longer wanted, for `reason` (the ask that left it).
    Exited(VrrReason),
    /// VRR is asked for (for `reason`) within the cooldown of the last exit: it is entered
    /// at `until` if it is still asked for then.
    Waits { reason: VrrReason, until: MonoTime },
    /// The value wanted stays.
    Held,
}

/// One output's VRR policy: the value wanted of it after the debounce and cooldown, and why
/// it is wanted.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct OutputVrrPolicy {
    debounce: VrrDebounce,
    /// Why VRR was entered, while it is wanted.
    engaged: Option<VrrReason>,
    /// Why it is asked to leave, while it is wanted and so asked (told by the exit).
    leaving: Option<VrrReason>,
}

impl OutputVrrPolicy {
    /// Follows what the output asks (`ask`, for `reason`) at `now`.
    pub(crate) fn follow(
        &mut self,
        (ask, reason): (VrrAsk, VrrReason),
        now: MonoTime,
    ) -> VrrPolicyStep {
        match self.debounce.follow(ask, now) {
            DebounceStep::Entered => {
                self.engaged = Some(reason);
                self.leaving = None;
                VrrPolicyStep::Entered(reason)
            }
            // The exit the ask to leave came to: its reason, whatever is asked now.
            DebounceStep::Left => {
                self.engaged = None;
                VrrPolicyStep::Exited(self.leaving.take().unwrap_or(reason))
            }
            DebounceStep::LeftAtOnce => {
                self.engaged = None;
                self.leaving = None;
                VrrPolicyStep::Exited(reason)
            }
            DebounceStep::Waits { until } => VrrPolicyStep::Waits { reason, until },
            DebounceStep::Held => {
                if self.wanted() {
                    match ask {
                        // What keeps it wanted now (a rule on may follow the fullscreen).
                        VrrAsk::Enter => {
                            self.engaged = Some(reason);
                            self.leaving = None;
                        }
                        VrrAsk::Leave => {
                            self.leaving.get_or_insert(reason);
                        }
                        VrrAsk::Forbidden => {}
                    }
                }
                VrrPolicyStep::Held
            }
        }
    }

    /// Whether VRR is wanted of the output now.
    pub(crate) fn wanted(&self) -> bool {
        self.debounce.wanted()
    }

    /// Why VRR is wanted, while it is.
    pub(crate) fn engaged(&self) -> Option<VrrReason> {
        self.engaged
    }

    /// When the policy is to be stepped again without a change of what the output asks.
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.debounce.deadline()
    }
}

impl State {
    /// What the VRR policy reads of output `id` now (but a color switch, which only the
    /// backend knows): see the module documentation. An output that is not there is
    /// stopped.
    pub(crate) fn vrr_facts(&self, id: OutputId) -> VrrFacts {
        let Some(entry) = self.outputs.get(id) else {
            return VrrFacts {
                stopped: true,
                ..VrrFacts::default()
            };
        };
        let area = entry.frame.logical_rect().to_f64();
        VrrFacts {
            stopped: !entry.powered,
            inactive: !entry.lit,
            locked: self.session_locked(),
            color_switch: false,
            overview: self
                .overview_shown()
                .is_some_and(|(_, output)| output == id),
            front_fullscreen: !self.front_fullscreen(&area).is_empty(),
            focused: self.focused_for_vrr(id),
        }
    }

    pub(super) fn forces_tearing(&self, surface: &WlSurface) -> bool {
        let config = &self.config().vrr;
        config.has_tearing_overrides()
            && self
                .window_of(&super::windows::root_surface(surface))
                .and_then(|window| self.windows.facts(window))
                .is_some_and(|facts| config.forces_tearing(&facts.app_id))
    }

    pub(crate) fn pacing_focus(&self, id: OutputId) -> Option<WindowId> {
        self.windows.focus().filter(|&window| {
            self.windows.is_shown(window) && self.windows.output_of(window) == Some(id)
        })
    }

    /// The focused window as the VRR policy reads it, if it is shown on output `id`.
    fn focused_for_vrr(&self, id: OutputId) -> Option<FocusedWindow> {
        let window = self.windows.focus()?;
        if !self.windows.is_shown(window) || self.windows.output_of(window) != Some(id) {
            return None;
        }
        let facts = self.windows.facts(window)?;
        let surface = self
            .windows
            .get(window)?
            .window()
            .toplevel()?
            .wl_surface()
            .clone();
        Some(FocusedWindow {
            rule: self.config().vrr.rule_for(&facts.app_id, &facts.title),
            game: shows_a_game(&surface),
            fills: matches!(
                self.windows.mode(window),
                Some(WindowMode::Fullscreen | WindowMode::Maximized)
            ),
        })
    }
}

/// What the client of `surface` says it shows (its committed content type).
fn content_type(surface: &WlSurface) -> ContentType {
    with_states(surface, |states| {
        *states
            .cached_state
            .get::<ContentTypeSurfaceCachedState>()
            .current()
            .content_type()
    })
}

/// Whether the client of `surface` says it shows a game.
fn shows_a_game(surface: &WlSurface) -> bool {
    content_type(surface) == ContentType::Game
}

impl State {
    /// What the client of `window` says it shows, by wp_content_type_v1's name (`none`,
    /// `photo`, `video` or `game`; `none` for a window without a Wayland toplevel).
    pub(crate) fn content_type_name(&self, window: WindowId) -> &'static str {
        let Some(toplevel) = self
            .windows
            .get(window)
            .and_then(|record| record.window().toplevel().cloned())
        else {
            return "none";
        };
        match content_type(toplevel.wl_surface()) {
            ContentType::Photo => "photo",
            ContentType::Video => "video",
            ContentType::Game => "game",
            _ => "none",
        }
    }
}

/// What `kokectl output status` tells of an output's VRR (m5a-plan 4.6), as its backend
/// drives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VrrReport {
    pub(crate) mode: VrrMode,
    /// Why the output never runs at a variable refresh, if it cannot.
    pub(crate) unsupported: Option<String>,
    /// Its range and where it was read.
    pub(crate) range: Option<String>,
    /// VRR is wanted of it now.
    pub(crate) wanted: bool,
    /// Whether its screen runs at a variable refresh (its last flip's value).
    pub(crate) applied: Option<bool>,
    /// Why VRR is wanted, while it is.
    pub(crate) engaged: Option<VrrReason>,
    /// Its monitor switches VRR only with a modeset: it runs as `always`.
    pub(crate) needs_modeset: bool,
}
