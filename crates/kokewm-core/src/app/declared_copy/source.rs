// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the effects come from (m7-plan 4.8, ADR-032 decision 13, ADR-031 decision 42): the
//! policy's declared set, else the copy's default tier, else the emergency path.
//!
//! | Source | When | A transition |
//! |---|---|---|
//! | [`EffectSource::Declared`] | the policy's set holds an effect (a host's batch, the now tier at the start, the host away) | as the rules of transitions choose (`koke_policy::transition`) |
//! | [`EffectSource::DefaultTier`] | the policy's set is kokeWM's own (none: a reset, GiveUp, the user's handover, a host before the fourth stage) and the copy holds a default tier | as the rules choose with the default tier's set |
//! | [`EffectSource::Emergency`] | neither: nothing copied yet (the first start, a broken copy) | at once, whatever config.toml enables (J-5683: the emergency path, a known difference from M6) |
//!
//! The emergency path is Rust's alone: no wobble, no overview mode opens (its key is warned
//! of once; Alt+Tab is the policy's order, `State::on_the_emergency_path`), no user shader. Its instant transitions apply once kokeWM's built-in effects no
//! longer stand in for the default package's ([`BuiltIns`]; m7-plan 12 の 6: the visual
//! parity gate, E4's PARITY, retires them): until then a transition that names no declared
//! effect runs the built-in one, on every path.
//!
//! The default tier's rules and effects are the ones a transition is chosen with while
//! kokeWM's own declarations apply and no host speaks for the policy (none connected, given
//! up, handed over: `State::transition_declarations`); a host that speaks, of any stage, has
//! its own rules chosen with its own set (a host of the third stage: none, its built-in
//! effects).

use crate::app::policy::declarations::effects::EffectSet;

/// Whether kokeWM's built-ins stand in for the default package's (m7-plan 12 の 6): its
/// effects, and its Rust overview modes (O4's stage 3). They do until the visual parity gates
/// show the default package draws the same (E4's PARITY for the effects, O4's for the modes);
/// once retired, the emergency path's transitions are at once (J-5683) and an overview action
/// no declared mode answers opens nothing (m7-plan 4.8). The tests' fixtures keep them: today's
/// Rust modes are the parity tool's reference side.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum BuiltIns {
    /// A transition that names no declared effect runs the built-in one, on every path, and
    /// an overview action no declared mode answers opens today's Rust mode.
    #[default]
    StandIn,
    /// The default package is the product's path: with no source of effects, the
    /// transitions are at once; with no declared mode, no overview mode opens.
    Retired,
}

/// Where the effects come from: see the module documentation.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum EffectSource<'a> {
    /// The policy's declared set.
    Declared(&'a EffectSet),
    /// The copy's default tier's set.
    DefaultTier(&'a EffectSet),
    /// The emergency path: transitions at once.
    Emergency,
}

impl<'a> EffectSource<'a> {
    /// The source of the policy's set `declared` and the copy's default tier's set `default`.
    pub(crate) fn of(declared: &'a EffectSet, default: Option<&'a EffectSet>) -> Self {
        if !declared.is_empty() {
            return Self::Declared(declared);
        }
        match default {
            Some(default) if !default.is_empty() => Self::DefaultTier(default),
            _ => Self::Emergency,
        }
    }

    /// The set the choice of transitions asks; `None` on the emergency path.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "E4 asks it once the default package is the product's path"
        )
    )]
    pub(crate) fn set(self) -> Option<&'a EffectSet> {
        match self {
            Self::Declared(set) | Self::DefaultTier(set) => Some(set),
            Self::Emergency => None,
        }
    }

    /// Whether every window's transition is at once from this source while the built-ins
    /// are `built_ins`: on the emergency path once they are retired (J-5683).
    pub(crate) fn at_once(self, built_ins: BuiltIns) -> bool {
        self == Self::Emergency && built_ins == BuiltIns::Retired
    }

    /// The source's name in the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Declared(_) => "declared",
            Self::DefaultTier(_) => "default",
            Self::Emergency => "emergency",
        }
    }
}
