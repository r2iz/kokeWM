// SPDX-License-Identifier: GPL-3.0-or-later
//! A tier of the declared copy as a unit that restores on its own (m7-plan 4.8, CX3-4): the
//! rules and the effects it holds, every effect a rule or a fallback of it names held with it,
//! the simulations and their rules (S3), and the overview modes (O1).
//!
//! | Tier | What it holds |
//! |---|---|
//! | now ([`Tier::now_of`]) | the policy's rules and its whole set of effects (the set's fallbacks are closed: `EffectSet::apply`), the references alone among them; and its whole set of simulations and their rules ([`Tier::with_simulations`]) |
//! | default ([`Tier::default_of`]) | the effects of the default package's mark that hold the default tier's condition ([`DefaultCondition`]), less every one whose fallback is not among them (until none is left), each held as the set holds it (a reference alone stays one, and goes when no effect of the policy's left falls back to it), and the rules whose spec names one of the policy's; none when none of the policy's is left (the copy keeps the default tier before: an empty one would put the windows on the emergency path) |
//! | default's simulations ([`Tier::default_simulations`]) | the simulations of the default package's mark (each checked as the policy's set took it), and the policy's simulation rules, in order, whose choice the tier holds: a simulation among them, an effect the tier declares, or nothing (J-6435: the rules are not the default package's by their simulation's mark; a rule of a user's simulation is not kept). The copy makes a default tier of either part; one the policy leaves none of keeps the default tier's before (`DeclaredCopy`), the rules of a simulation part kept so held to the new tier's effects (CX8-6) |
//! | now's overview modes ([`Tier::with_overviews`]) | the policy's whole set of modes |
//! | default's overview modes | the modes of the default package's mark that hold the default tier's condition (each checked as the policy's set took it; they name nothing else of the tier). A third part: one the policy leaves none of keeps the default tier's before, as the other two do |
//!
//! The default tier's condition, per kind (m7-plan 4.8): an effect is of the default package's
//! mark, a closing one draws from the snapshot (`EffectInput::Snapshot`), and it holds what
//! the condition kokeWM is given checks past that ([`DefaultCondition::effect`]: its driven
//! values reach their ends within bounds, which fx evaluates). An overview mode is of the
//! mark, and its frame evaluated at fixed times over a reference world is finite with every
//! corner projecting (`w > ε`; [`DefaultCondition::overview`], J-6684). A default package's
//! declaration that does not hold it is not kept (it would poison the tier kokeWM falls back
//! to).
//!
//! Read back, a tier is never trusted ([`Tier::check`]): its commands go through the host's
//! checks as a batch of the copy's stage (4, or 5: `super::format`) on no world
//! (`koke_policy::bundle`), its effects through
//! [`EffectSet::apply`] (the effects, then a second batch of the forgets the file holds for
//! the references alone: J-6112, J-6116), its simulations through [`SimulationSet::apply`],
//! its overview modes through [`OverviewSet::apply`], its references must be closed, and a
//! default tier holds its condition again (its simulations and modes their mark, its
//! simulation rules' choices held by it). One refusal and the tier is not used.

use std::sync::Arc;

use koke_policy::contract::{
    AnimationRule, Command, DeclareEffect, DeclareOverview, EffectInput, EffectKind, OwnerKind,
    SimulationChoice, SimulationRule, World,
};

use koke_policy::effect::EffectChange;

use super::format::TierCommands;
use crate::app::policy::declarations::effects::{DeclaredEffects as _, EffectSet, ProgramCheck};
use crate::app::policy::declarations::overviews::{OverviewCheck, OverviewSet};
use crate::app::policy::declarations::simulations::{SimulationCheck, SimulationSet};

/// Which tier of the copy.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum TierKind {
    /// What the policy declared last.
    Now,
    /// The default package's, which kokeWM's own declarations fall back to.
    Default,
}

impl TierKind {
    /// The kind's byte in the file.
    pub(crate) fn byte(self) -> u8 {
        match self {
            Self::Now => 1,
            Self::Default => 2,
        }
    }

    /// The kind of `byte`, if it is one.
    pub(crate) fn of_byte(byte: u8) -> Option<Self> {
        match byte {
            1 => Some(Self::Now),
            2 => Some(Self::Default),
            _ => None,
        }
    }
}

impl std::fmt::Display for TierKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Now => "now",
            Self::Default => "default",
        })
    }
}

/// What the default tier's condition checks past the mark and the snapshot (fx's
/// evaluation: the driven values reach their ends within bounds; `FxSettles`), and past an
/// overview mode's mark.
pub(crate) trait DefaultCondition {
    /// `Ok` when `effect` may be in the default tier; else why not.
    fn effect(&self, effect: &DeclareEffect) -> Result<(), String>;

    /// `Ok` when overview mode `mode` may be in the default tier; else why not. kokeWM's:
    /// its frame at fixed times over a reference world is finite and every corner projects
    /// (m7-plan 4.8; `app::overview::declared::sound`), whoever checks the effects.
    fn overview(&self, mode: &DeclareOverview) -> Result<(), String> {
        crate::app::overview::modes::sound_for_default_tier(mode)
    }
}

/// No check past the mark and the snapshot (the tests' condition; kokeWM's is fx's:
/// `app::effects::declared::FxSettles`).
#[cfg(test)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct MarkAndSnapshot;

#[cfg(test)]
impl DefaultCondition for MarkAndSnapshot {
    fn effect(&self, _: &DeclareEffect) -> Result<(), String> {
        Ok(())
    }
}

/// A tier: see the module documentation.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tier {
    /// The rules.
    pub(crate) rules: Vec<AnimationRule>,
    /// The effects.
    pub(crate) effects: EffectSet,
    /// The simulations and their rules.
    pub(crate) simulations: SimulationSet,
    /// The overview modes.
    pub(crate) overviews: OverviewSet,
}

/// Why a tier read back is not used.
#[derive(Debug, thiserror::Error)]
pub(crate) enum UnusableTier {
    /// The host's checks refuse a command (the first refusal's detail).
    #[error("the host's checks refuse a command: {0}")]
    Refused(String),
    /// An effect's fallback, or a default tier's simulation rule's choice, is not in the
    /// tier.
    #[error(
        "an effect falls back to one, or a default tier's simulation rule names one, the tier does not hold"
    )]
    NotClosed,
    /// A default tier's effect does not hold the condition.
    #[error("a default tier's effect does not hold the condition: {0}")]
    NotDefault(String),
    /// A default tier's simulation is not of the default package's mark.
    #[error("a default tier's simulation is not the default package's")]
    NotDefaultSimulation,
    /// A default tier's overview mode is not of the default package's mark.
    #[error("a default tier's overview mode is not the default package's")]
    NotDefaultOverview,
    /// A default tier's overview mode does not hold the condition (m7-plan 4.8).
    #[error("a default tier's overview mode does not hold the condition: {0}")]
    NotSoundOverview(String),
}

impl Tier {
    /// The stage of the contract its commands need: 5 when an overview mode holds a part of
    /// stage 5 (a drop or a send; `DeclareOverview::version`), else 4.
    pub(crate) fn stage(&self) -> u32 {
        (self.overviews.iter())
            .map(|mode| mode.version())
            .fold(super::format::STAGE_4, u32::max)
    }

    /// The keys of the shaders its effects name.
    pub(crate) fn shader_keys(&self) -> impl Iterator<Item = [u8; 32]> + '_ {
        self.effects.iter().filter_map(|declared| {
            let shader = declared.body.as_ref()?.shader.as_ref()?;
            <[u8; 32]>::try_from(shader.key.as_slice()).ok()
        })
    }

    /// The now tier of the policy's `rules` and `effects`.
    pub(crate) fn now_of(rules: &[AnimationRule], effects: &EffectSet) -> Self {
        Self {
            rules: rules.to_vec(),
            effects: effects.clone(),
            simulations: SimulationSet::default(),
            overviews: OverviewSet::default(),
        }
    }

    /// The tier holding `simulations` too.
    pub(crate) fn with_simulations(self, simulations: SimulationSet) -> Self {
        Self {
            simulations,
            ..self
        }
    }

    /// The tier holding the overview `modes` too.
    pub(crate) fn with_overviews(self, modes: OverviewSet) -> Self {
        Self {
            overviews: modes,
            ..self
        }
    }

    /// The default tier's part of the policy's `simulations` (the module's table), with the
    /// tier's `effects`: empty when no simulation of the default package's mark is held.
    pub(crate) fn default_simulations(
        simulations: &SimulationSet,
        effects: &EffectSet,
    ) -> SimulationSet {
        let marked = simulations
            .shared()
            .filter(|declare| declare.default_package);
        let tier = SimulationSet::of(marked.cloned(), Vec::new());
        if tier.is_empty() {
            return tier;
        }
        let rules = simulations
            .rules()
            .iter()
            .filter(|rule| closed_in(rule, &tier, effects))
            .cloned()
            .collect();
        SimulationSet::of(tier.shared().cloned(), rules)
    }

    /// The default tier of the policy's `rules` and `effects` (the module's table), each
    /// effect held to `condition`; `None`: no effect of the default package's mark is left as
    /// the policy's (none declared, or none holds the condition and restores on its own, or
    /// only references alone are left). The effects of
    /// the mark `condition` refused are told by their ids.
    pub(crate) fn default_of(
        rules: &[AnimationRule],
        effects: &EffectSet,
        condition: &dyn DefaultCondition,
    ) -> Option<(Self, Vec<(u32, String)>)> {
        if !effects.has_default_package() {
            return None;
        }
        let mut refused = Vec::new();
        let mut held: Vec<Arc<DeclareEffect>> = Vec::new();
        for effect in effects.shared().filter(|e| e.default_package) {
            match holds(effect, condition) {
                Ok(()) => held.push(Arc::clone(effect)),
                Err(why) => refused.push((effect.id.0, why)),
            }
        }
        loop {
            let ids: Vec<_> = held.iter().map(|e| e.id).collect();
            let before = held.len();
            held.retain(|e| {
                e.body
                    .as_ref()
                    .and_then(|b| b.fallback)
                    .is_none_or(|f| ids.contains(&f))
            });
            if held.len() == before {
                break;
            }
        }
        let ids: Vec<_> = held.iter().map(|e| e.id).collect();
        let tier_effects = effects.kept(|e| ids.contains(&e.id));
        if !tier_effects.has_default_package() {
            return None;
        }
        let rules = rules
            .iter()
            .filter(|rule| {
                rule.spec
                    .user_effect
                    .is_some_and(|id| tier_effects.declares(id))
            })
            .cloned()
            .collect();
        Some((
            Self {
                rules,
                effects: tier_effects,
                simulations: SimulationSet::default(),
                overviews: OverviewSet::default(),
            },
            refused,
        ))
    }

    /// The tier of `commands` read back, checked (the module's last paragraph) as a tier of
    /// `kind` in a copy of `stage`; the effects' programs checked by `programs`, the
    /// simulations' by `simulations`, the overview modes' by `overviews`, and a default tier's
    /// effects held to `condition`.
    pub(crate) fn check(
        commands: TierCommands,
        kind: TierKind,
        stage: u32,
        programs: &dyn ProgramCheck,
        simulations: &dyn SimulationCheck,
        overviews: &dyn OverviewCheck,
        condition: &dyn DefaultCondition,
    ) -> Result<Self, UnusableTier> {
        let TierCommands {
            rules,
            effects,
            simulations: declared_simulations,
            simulation_rules,
            overviews: declared_overviews,
        } = commands;
        let batch: Vec<Command> = std::iter::once(Command::SetAnimationRules(rules))
            .chain(
                effects
                    .into_iter()
                    .map(|e| Command::DeclareEffect(Box::new(e))),
            )
            .chain(
                declared_simulations
                    .into_iter()
                    .map(|s| Command::DeclareSimulation(Box::new(s))),
            )
            .chain(simulation_rules.map(Command::SetSimulationRules))
            .chain(
                declared_overviews
                    .into_iter()
                    .map(|m| Command::DeclareOverview(Box::new(m))),
            )
            .collect();
        let bundle = koke_policy::bundle::check(batch, &no_world(), stage);
        if let Some((_, why)) = bundle.refused.first() {
            return Err(UnusableTier::Refused(why.to_string()));
        }
        if let Some(refused) = bundle.declarations_refused().first() {
            return Err(UnusableTier::Refused(refused.detail.clone()));
        }
        let (forgets, effects): (Vec<_>, Vec<_>) = bundle.declared.effects.into_iter().partition(
            |c| matches!(c, EffectChange::Declare { declare, .. } if declare.body.is_none()),
        );
        let applied = EffectSet::default().apply(&effects, programs);
        if let Some(refused) = applied.refused.first() {
            return Err(UnusableTier::Refused(refused.detail.clone()));
        }
        let applied = applied.set.apply(&forgets, programs);
        let held = SimulationSet::default().apply(&bundle.declared.simulations, simulations);
        if let Some(refused) = held.refused.first() {
            return Err(UnusableTier::Refused(refused.detail.clone()));
        }
        let modes = OverviewSet::default().apply(&bundle.declared.overviews, overviews);
        if let Some(refused) = modes.refused.first() {
            return Err(UnusableTier::Refused(refused.detail.clone()));
        }
        let rules = match bundle.declared.animation_rules {
            koke_policy::declarations::Setting::Declared(rules) => rules,
            _ => Vec::new(),
        };
        let tier = Self {
            rules,
            effects: applied.set,
            simulations: held.set,
            overviews: modes.set,
        };
        if !tier.effects.references_closed() {
            return Err(UnusableTier::NotClosed);
        }
        if kind == TierKind::Default {
            for effect in tier.effects.iter() {
                holds(effect, condition).map_err(UnusableTier::NotDefault)?;
            }
            if tier.simulations.iter().any(|s| !s.default_package) {
                return Err(UnusableTier::NotDefaultSimulation);
            }
            if tier.overviews.iter().any(|m| !m.default_package) {
                return Err(UnusableTier::NotDefaultOverview);
            }
            for mode in tier.overviews.iter() {
                condition
                    .overview(mode)
                    .map_err(UnusableTier::NotSoundOverview)?;
            }
            let closed = |rule: &SimulationRule| closed_in(rule, &tier.simulations, &tier.effects);
            if !tier.simulations.rules().iter().all(closed) {
                return Err(UnusableTier::NotClosed);
            }
        }
        Ok(tier)
    }
}

/// Whether `effect` holds the default tier's condition (the module's second paragraph).
fn holds(effect: &DeclareEffect, condition: &dyn DefaultCondition) -> Result<(), String> {
    if !effect.default_package {
        return Err("not of the default package's mark".into());
    }
    let Some(body) = &effect.body else {
        return Err("no body".into());
    };
    if body.kinds.contains(&EffectKind::Close) && body.input != EffectInput::Snapshot {
        return Err("a closing effect that does not draw from the snapshot".into());
    }
    condition.effect(effect)
}

/// Whether `rule`'s choice is held by a tier of `simulations` and `effects`.
fn closed_in(rule: &SimulationRule, simulations: &SimulationSet, effects: &EffectSet) -> bool {
    match &rule.choice {
        SimulationChoice::Simulation(id) => simulations.simulation(*id).is_some(),
        SimulationChoice::Effect(id) => effects.declares(*id),
        SimulationChoice::None => true,
    }
}

/// The world a tier's commands are checked against: no window.
fn no_world() -> World {
    World {
        serial: 0,
        outputs: Vec::new(),
        windows: Vec::new(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    }
}
