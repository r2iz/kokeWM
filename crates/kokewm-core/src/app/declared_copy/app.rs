// SPDX-License-Identifier: GPL-3.0-or-later
//! The app's side of the declared copy: it is read as the session starts (its now tier is the
//! policy's rules and effects until a host declares), written a second after a batch changes
//! them, frozen when kokeWM's own declarations apply without a host's batch, held while a host
//! before the fourth stage speaks (J-7744), and asked where
//! the effects come from (`source`): the rules and set a transition is chosen with, and
//! whether the emergency path's transitions are at once.

use std::path::Path;

use koke_policy::contract::AnimationRule;
use koke_policy::declarations::Setting;
use koke_time::MonoTime;

use super::source::{BuiltIns, EffectSource};
use super::{Checks, CopyCounts, DeclaredCopy, DeclaredSource, Limits};
use crate::app::State;
use crate::app::effects::declared::{FxCompiles, FxSettles, config_table};
use crate::app::effects::simulations::FxSimulates;
use crate::app::overview::modes::contract::SceneChecks;
use crate::app::policy::declarations::effects::EffectSet;
use crate::app::shaders::copy::ShaderCopy;
use crate::fx::TransitionChoice;

impl State {
    /// The session starts with its state directory `state`: kokeWM's declared copy is read
    /// (its now tier is the policy's rules and effects until a host declares, its default
    /// tier what kokeWM's own declarations fall back to) and kept from now on.
    pub(crate) fn start_declared_copy(&mut self, state: &Path) {
        // The default tier holds the effects fx runs and that come to rest (m7-plan 4.8).
        let condition = FxSettles::new(config_table(self.config()));
        let (copy, restored) = DeclaredCopy::open(
            Some(state),
            Limits::PLAN,
            &FxCompiles,
            Checks {
                simulations: &FxSimulates,
                overviews: &SceneChecks,
            },
            Box::new(condition),
        );
        // The copy's shaders are re-read on the checker's worker; its effects draw them once
        // they are ready (m7-plan 4.7, J-7227).
        self.policy.shaders.reread_copies(&restored.shaders);
        self.copied_shaders_were_built(&restored.shaders);
        if let Some(now) = restored.now {
            let declarations = self.policy.declarations_mut();
            declarations.take(Setting::Declared(now.rules), Setting::Kept);
            declarations.declare_effects(now.effects);
            declarations.declare_simulations(now.simulations);
            declarations.declare_overviews(now.overviews);
        }
        self.policy.declared_copy = Some(copy);
        self.follow_declared_effects();
        self.follow_declared_simulations();
        self.follow_declared_overviews();
        tracing::info!(
            effects = self.effect_source().name(),
            "kokeWM's effects come from a source of its declarations"
        );
    }

    /// A batch changed the policy's rules or effects: the copy is written a second later,
    /// with the default tier the batches of that second made (J-6365 (a)).
    pub(crate) fn declared_copy_changed(&mut self) {
        let now = self.policy.now();
        let Some(mut copy) = self.policy.declared_copy.take() else {
            return;
        };
        copy.changed(now);
        if copy.sees(self.policy.declarations().generation()) {
            let shaders = self.copy_shaders();
            copy.see(self.declared_source(&shaders));
        }
        self.policy.declared_copy = Some(copy);
    }

    /// kokeWM's own declarations are about to apply without a host's batch: a write still due
    /// keeps the host's tiers of this moment.
    pub(crate) fn freeze_declared_copy(&mut self) {
        let Some(mut copy) = self.policy.declared_copy.take() else {
            return;
        };
        let shaders = self.copy_shaders();
        copy.freeze(self.declared_source(&shaders));
        self.policy.declared_copy = Some(copy);
    }

    /// A policy host of `version` was welcomed: while one before the fourth stage speaks, the
    /// copy keeps what the last host of the fourth stage left (a write still due keeps that
    /// host's tiers of this moment: J-7744); one of the fourth stage's batches are copied again.
    pub(crate) fn declared_copy_welcomed(&mut self, version: u32) {
        let before_the_fourth = version < 4;
        if before_the_fourth {
            self.freeze_declared_copy();
        }
        if let Some(copy) = self.policy.declared_copy.as_mut() {
            copy.hold(before_the_fourth);
        }
    }

    /// When the copy's writes need the loop next.
    pub(crate) fn declared_copy_deadline(&self) -> Option<MonoTime> {
        self.policy.declared_copy.as_ref()?.deadline()
    }

    /// The copy's writes: a due one goes, an ended one's default tier is the copy's from now
    /// on.
    pub(crate) fn follow_declared_copy(&mut self) {
        let Some(mut copy) = self.policy.declared_copy.take() else {
            return;
        };
        let now = self.policy.now();
        // The ready shaders' words are copied only for a write that reads them (AU-6).
        let read = copy.reads_source(now);
        let shaders = if read {
            self.copy_shaders()
        } else {
            Vec::new()
        };
        let taken = copy.poll(now, self.declared_source(&shaders));
        self.policy.declared_copy = Some(copy);
        if let Some(tier) = taken {
            tracing::debug!(
                effects = tier.effects.len(),
                "kokeWM's copy holds a new default tier of the policy's declarations"
            );
            self.copy_took_tier();
        }
    }

    /// A batch of a host of the fourth stage reset the declarations: warned once a kokeWM when
    /// it left no effect, or no overview mode, of the default package's mark and the copy holds
    /// no default tier.
    pub(crate) fn warn_without_default_package(&mut self) {
        let Some(mut copy) = self.policy.declared_copy.take() else {
            return;
        };
        let declarations = self.policy.declarations();
        copy.warn_no_default_tier(declarations.effects(), declarations.overviews());
        self.policy.declared_copy = Some(copy);
    }

    /// The declared copy's counts, if the session keeps one.
    pub(crate) fn declared_copy_counts(&self) -> Option<CopyCounts> {
        self.policy.declared_copy.as_ref().map(DeclaredCopy::counts)
    }

    /// Where the effects come from now: the policy's set, else the copy's default tier, else
    /// the emergency path (`source`'s table).
    pub(crate) fn effect_source(&self) -> EffectSource<'_> {
        EffectSource::of(
            self.policy.declarations().effects(),
            self.policy
                .declared_copy
                .as_ref()
                .and_then(DeclaredCopy::default_tier)
                .map(|tier| &tier.effects),
        )
    }

    /// The rules and the effects a transition is chosen with now (`source`'s table): the
    /// policy's; while the policy's set holds no effect, the copy's default tier's effects, if
    /// it holds one, with the rules of the host that speaks (one of the second or third
    /// stage, or of the fourth without the default package: its rules' built-in effects run
    /// the default ones standing for them, ADR-032 decision 13, m7-plan 4.8; J-6260), or the
    /// default tier's rules with no host speaking for the policy (none connected, given up,
    /// handed over).
    pub(crate) fn transition_declarations(&self) -> (&[AnimationRule], &EffectSet) {
        let declarations = self.policy.declarations();
        let default = self
            .policy
            .declared_copy
            .as_ref()
            .and_then(DeclaredCopy::default_tier);
        match (self.effect_source(), default) {
            (EffectSource::DefaultTier(_), Some(tier)) if self.policy_host_speaks() => {
                (declarations.animation_rules(), &tier.effects)
            }
            (EffectSource::DefaultTier(_), Some(tier)) => (&tier.rules, &tier.effects),
            _ => (declarations.animation_rules(), declarations.effects()),
        }
    }

    /// Which set [`Self::transition_declarations`] gives, for fx to follow when it changes:
    /// 0 for the policy's, else the default tier's own address.
    pub(crate) fn transition_set_key(&self) -> usize {
        let (_, set) = self.transition_declarations();
        if std::ptr::eq(set, self.policy.declarations().effects()) {
            0
        } else {
            std::ptr::from_ref(set).addr()
        }
    }

    /// `choice` as the source of the effects lets it run: at once on the emergency path once
    /// the built-ins no longer stand in (J-5683), else as chosen.
    pub(crate) fn through_effect_source(&self, choice: TransitionChoice) -> TransitionChoice {
        if self.on_the_emergency_path() {
            TransitionChoice::AtOnce
        } else {
            choice
        }
    }

    /// Whether kokeWM runs on the emergency path now (`source`'s table): no source of effects
    /// once the built-ins no longer stand in. Its transitions are at once and no overview mode
    /// opens (Alt+Tab is the policy's: m7-plan 4.8).
    pub(crate) fn on_the_emergency_path(&self) -> bool {
        self.effect_source().at_once(self.policy.built_ins)
    }

    /// Whether kokeWM's built-in effects and its Rust overview modes stand in for the default
    /// package's from now on: a session's backend retires them as it starts (the visual
    /// parity gates showed the default package draws the same: E4 for the effects, O4 for the
    /// modes); the tests' fixtures keep them, or take either.
    pub(crate) fn set_built_ins(&mut self, built_ins: BuiltIns) {
        self.policy.built_ins = built_ins;
        self.follow_switcher_keys();
    }

    fn declared_source<'a>(&'a self, shaders: &'a [ShaderCopy]) -> DeclaredSource<'a> {
        let declarations = self.policy.declarations();
        DeclaredSource {
            rules: declarations.animation_rules(),
            effects: declarations.effects(),
            simulations: declarations.simulations(),
            overviews: declarations.overviews(),
            generation: declarations.generation(),
            shaders,
            ui_shaders: declarations.ui(),
        }
    }
}
