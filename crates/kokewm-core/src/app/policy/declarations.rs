// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's declarations as kokeWM holds them (ADR-022 decision 15, m4-stage2-freeze
//! 7.6, m6-stage3-freeze 2): its key bindings ([`PolicyBindings`]), its animation rules, its
//! snap zones and its UI (version 3: the decorations' slots and the windows' diffs,
//! [`UiDeclarations`]), and the policy host's own while the user handed the policy over to
//! FloatingPolicy. The groups it declared are the window manager's (`wm::Windows`), which
//! keeps them through every scene below (kokeWM refuses a host of the first stage alone:
//! k = 2). The images its UI names are the image store's
//! (`super::images`), which keeps them through every scene.
//!
//! | Scene | The sets |
//! |---|---|
//! | kokeWM starts | kokeWM's own |
//! | a host's batch | as it declares them (`ResetDeclarations` puts kokeWM's own back first) |
//! | a host of the second stage says Hello | as they were, but for the UI: kokeWM's own (that host can neither declare nor reset one), the windows' diffs gone, the one kept by a handover too |
//! | the host is away | the last ones it declared (its callbacks do what FloatingPolicy binds the same keys to) |
//! | GiveUp | kokeWM's own |
//! | the user hands the policy over | kokeWM's own; the host's are kept ([`Held`]), with what it declares meanwhile, and declared again when it is handed back |
//!
//! kokeWM's own: FloatingPolicy's bindings, no animation rules, the snap zone at the top
//! edge (`koke_policy::declarations::builtin_snap_zones`), the groups as they are, and no UI
//! of the policy's (the app's default stage draws the decorations: the copy of the default
//! package's last good declaration, else the emergency frame; m6-plan 3.63) and no cursor of
//! the policy's (the plain cursor; m6-plan 4.8, the bonus). The cursors are kept as the UI is
//! (a host of the second stage can neither declare nor reset one: its Welcome forgets them),
//! and the app draws the set that applies (`app::cursor`'s `follow_policy_cursors`; J-4653).

use koke_policy::FloatingPolicy;
use koke_policy::contract::{
    AnimationRule, BindingDecl, GroupDecl, PolicyWindowId, RefusedDeclaration, SnapZone, World,
};
use koke_policy::cursor::{CursorApplied, CursorChange, CursorDeclarations};
use koke_policy::declarations::{Declared, Setting, builtin_snap_zones};
use koke_policy::effect::EffectChange;
use koke_policy::ui::{
    DroppedWhy, KnownImages, PatchedWindow, ToldNotices, UiApplied, UiChange, UiDeclarations,
};
use koke_time::MonoTime;

use crate::app::line_budget::{Held as LineHeld, LineBudget};

use super::bindings::{Declarer, PolicyBindings};

pub(crate) mod effects;
pub(crate) mod overviews;
pub(crate) mod simulations;
pub(crate) mod ui;

use self::effects::{EffectSet, ProgramCheck};
use self::overviews::{OverviewCheck, OverviewSet};
use self::simulations::{SimulationCheck, SimulationSet};

/// The policy host's sets, kept while the user handed the policy over.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    /// `None`: FloatingPolicy's.
    pub(crate) bindings: Option<Vec<BindingDecl>>,
    pub(crate) animation_rules: Vec<AnimationRule>,
    pub(crate) snap_zones: Vec<SnapZone>,
    /// `None`: the groups as they are.
    pub(crate) groups: Option<Vec<GroupDecl>>,
    pub(crate) ui: UiDeclarations,
    pub(crate) cursors: CursorDeclarations,
    pub(crate) effects: EffectSet,
    pub(crate) simulations: SimulationSet,
    pub(crate) overviews: OverviewSet,
}

/// What kokeWM checks of a batch's programs past their shapes: the effects', the
/// simulations' (koke-ir as fx runs them) and the overview modes' (as the scene runs them).
#[derive(Copy, Clone)]
pub(crate) struct Programs<'a> {
    /// The effects'.
    pub(crate) effects: &'a dyn ProgramCheck,
    /// The simulations'.
    pub(crate) simulations: &'a dyn SimulationCheck,
    /// The overview modes'.
    pub(crate) overviews: &'a dyn OverviewCheck,
}

impl Held {
    /// What a batch the host sent meanwhile does to the sets, its UI checked against `world`
    /// and the images held, its effects' and simulations' programs by `programs` (what is
    /// refused is not told: the host is told nothing while it is handed over).
    fn take(
        &mut self,
        declared: Declared,
        world: &World,
        images: &impl KnownImages,
        programs: Programs<'_>,
    ) {
        let Declared {
            bindings,
            animation_rules,
            snap_zones,
            groups,
            ui,
            cursors,
            effects,
            simulations,
            overviews,
        } = declared;
        if !effects.is_empty() {
            let applied = self.effects.apply(&effects, programs.effects);
            if !applied.refused.is_empty() {
                tracing::debug!(
                    refused = applied.refused.len(),
                    "refusing effects the host declared while it was handed over"
                );
            }
            self.effects = applied.set;
        }
        if !simulations.is_empty() {
            let applied = self.simulations.apply(&simulations, programs.simulations);
            if !applied.refused.is_empty() {
                tracing::debug!(
                    refused = applied.refused.len(),
                    "refusing simulations the host declared while it was handed over"
                );
            }
            self.simulations = applied.set;
        }
        if !overviews.is_empty() {
            let applied = self.overviews.apply(&overviews, programs.overviews);
            if !applied.refused.is_empty() {
                tracing::debug!(
                    refused = applied.refused.len(),
                    "refusing overview modes the host declared while it was handed over"
                );
            }
            self.overviews = applied.set;
        }
        if !cursors.is_empty() {
            let applied = self.cursors.apply(&cursors, images);
            if !applied.refused.is_empty() {
                tracing::debug!(
                    refused = applied.refused.len(),
                    "refusing cursors the host declared while it was handed over"
                );
            }
            self.cursors = applied.declarations;
        }
        if !ui.is_empty() {
            // The windows draw none of it, and none is asked for.
            let applied = self.ui.apply(&ui, world, images, &());
            if !applied.refused.is_empty() {
                tracing::debug!(
                    refused = applied.refused.len(),
                    "refusing UI declarations the host sent while it was handed over"
                );
            }
            self.ui = applied.declarations;
        }
        match bindings {
            Setting::Kept => {}
            Setting::Builtin => self.bindings = None,
            Setting::Declared(bindings) => self.bindings = Some(bindings),
        }
        settle(&mut self.animation_rules, animation_rules, Vec::new);
        settle(&mut self.snap_zones, snap_zones, builtin_snap_zones);
        if groups.is_some() {
            self.groups = groups;
        }
    }
}

/// The kind of a patch dropped, as the line of those held back names it.
fn why_named(why: DroppedWhy) -> &'static str {
    match why {
        DroppedWhy::Stale => "stale",
        DroppedWhy::UnknownWindow => "unknown_window",
        DroppedWhy::Superseded => "superseded",
        DroppedWhy::NoLongerApplies => "no_longer_applies",
    }
}

/// Logs what the lines of `window`'s patches dropped held back (`None`: of the windows not
/// in the world).
fn tell_drops_held(window: Option<PolicyWindowId>, held: &LineHeld<&'static str>) {
    tracing::info!(
        window = %window.map_or_else(|| "none".to_owned(), |w| super::bridge::window(w).to_string()),
        stale = held.of(why_named(DroppedWhy::Stale)),
        unknown_window = held.of(why_named(DroppedWhy::UnknownWindow)),
        superseded = held.of(why_named(DroppedWhy::Superseded)),
        no_longer_applies = held.of(why_named(DroppedWhy::NoLongerApplies)),
        "kokeWM held back lines of dropping a window's UI patch"
    );
}

/// `set` as `setting` leaves it; kokeWM's own is `builtin`'s.
fn settle<T>(set: &mut T, setting: Setting<T>, builtin: impl FnOnce() -> T) {
    match setting {
        Setting::Kept => {}
        Setting::Builtin => *set = builtin(),
        Setting::Declared(declared) => *set = declared,
    }
}

/// The policy's declarations: see the module documentation.
#[derive(Debug)]
pub(crate) struct Declarations {
    pub(super) bindings: PolicyBindings,
    animation_rules: Vec<AnimationRule>,
    snap_zones: Vec<SnapZone>,
    ui: UiDeclarations,
    cursors: CursorDeclarations,
    effects: EffectSet,
    simulations: SimulationSet,
    /// A host of the fourth stage declared the simulations (its batch's reset or simulation
    /// commands), and kokeWM has not made them its own since (GiveUp, a host before the
    /// fourth stage): the set is the policy's even empty (J-6485; CX8-4).
    fourth_stage_simulations: bool,
    overviews: OverviewSet,
    /// As `fourth_stage_simulations`, of the overview modes (its batch's reset or overview
    /// commands).
    fourth_stage_overviews: bool,
    /// How many times the rules, the effects, the simulations or the overview modes changed
    /// since kokeWM started (the copy's generations: `app::declared_copy`).
    generation: u64,
    held: Option<Held>,
    /// The lines of the windows' patches dropped, a budget a window (`None`: those not in
    /// the world, together; J-5088 (1)).
    dropped_lines: LineBudget<Option<PolicyWindowId>, &'static str>,
}

/// What a batch's UI commands did, as the app tells the policy and the drawing of them.
#[derive(Debug, Default)]
pub(crate) struct UiTaken {
    /// The commands refused, as the policy is told of them.
    pub(crate) refused: Vec<RefusedDeclaration>,
    /// Whether the declarations changed.
    pub(crate) changed: bool,
    /// The windows' patches that answer rebuild notices.
    pub(crate) answers: Vec<koke_policy::ui::RebuildAnswer>,
    /// The windows' patches applied, in their order.
    pub(crate) patched: Vec<PatchedWindow>,
}

/// What a batch's effect commands did, as the app tells the policy and the copy.
#[derive(Debug, Default)]
pub(crate) struct EffectsTaken {
    /// The effects refused past their shapes, as the policy is told of them.
    pub(crate) refused: Vec<RefusedDeclaration>,
    /// Whether the set changed.
    pub(crate) changed: bool,
}

/// What a batch's simulation commands did, as the app tells the policy and the copy.
#[derive(Debug, Default)]
pub(crate) struct SimulationsTaken {
    /// The simulations refused past their shapes, as the policy is told of them.
    pub(crate) refused: Vec<RefusedDeclaration>,
    /// Whether the set changed.
    pub(crate) changed: bool,
}

/// What a batch's overview commands did, as the app tells the policy and the copy.
#[derive(Debug, Default)]
pub(crate) struct OverviewsTaken {
    /// The modes refused past their shapes, as the policy is told of them.
    pub(crate) refused: Vec<RefusedDeclaration>,
    /// Whether the set changed.
    pub(crate) changed: bool,
}

/// What a batch's cursor commands did, as the app tells the policy and draws them.
#[derive(Debug, Default)]
pub(crate) struct CursorsTaken {
    /// The commands refused, as the policy is told of them.
    pub(crate) refused: Vec<RefusedDeclaration>,
    /// Whether the cursors changed.
    pub(crate) changed: bool,
}

impl Declarations {
    /// kokeWM's own sets, the bindings read on `bindings`.
    pub(crate) fn new(bindings: PolicyBindings) -> Self {
        Self {
            bindings,
            animation_rules: Vec::new(),
            snap_zones: builtin_snap_zones(),
            ui: UiDeclarations::default(),
            cursors: CursorDeclarations::default(),
            effects: EffectSet::default(),
            simulations: SimulationSet::default(),
            fourth_stage_simulations: false,
            overviews: OverviewSet::default(),
            fourth_stage_overviews: false,
            generation: 0,
            held: None,
            dropped_lines: LineBudget::new(super::HOST_LINES, super::HOST_LINES_PERIOD),
        }
    }

    /// The policy's declared effects: none is kokeWM's own (the copy's default tier, else the
    /// emergency path: `app::declared_copy`).
    pub(crate) fn effects(&self) -> &EffectSet {
        &self.effects
    }

    /// The policy's declared simulations and their rules: none is kokeWM's own (the copy's
    /// default tier, else no wobble: `app::effects::simulations`).
    pub(crate) fn simulations(&self) -> &SimulationSet {
        &self.simulations
    }

    /// Takes what a batch's simulation commands (`changes`, in its order, with its resets)
    /// do to the simulations, each body checked by `check` (`simulations`'s table).
    pub(crate) fn take_simulations(
        &mut self,
        changes: &[koke_policy::simulation::SimulationChange],
        check: &dyn SimulationCheck,
    ) -> SimulationsTaken {
        if changes.is_empty() {
            return SimulationsTaken::default();
        }
        let applied = self.simulations.apply(changes, check);
        let changed = applied.set != self.simulations;
        self.declare_simulations(applied.set);
        SimulationsTaken {
            refused: applied.refused,
            changed,
        }
    }

    /// A batch of a host of the fourth stage declared the simulations (`take_simulations`, or
    /// [`Self::hold`] while the policy is handed over): from now on the set is the policy's,
    /// empty too, until kokeWM's own declarations apply.
    pub(crate) fn fourth_stage_declared(&mut self) {
        self.fourth_stage_simulations = true;
    }

    /// Whether the simulation set is one a host of the fourth stage declared and the policy's
    /// now ([`Self::fourth_stage_declared`]; not while it is handed over).
    pub(crate) fn fourth_stage_declared_simulations(&self) -> bool {
        self.fourth_stage_simulations && self.held.is_none()
    }

    /// The simulations are `simulations` from now on (a copy's tier at the start, the set
    /// kept while the policy was handed over).
    pub(crate) fn declare_simulations(&mut self, simulations: SimulationSet) {
        if simulations != self.simulations {
            self.simulations = simulations;
            self.generation += 1;
        }
    }

    /// No simulation of the policy's, nor one kept while it is handed over: a host of a
    /// version without them was welcomed. Returns whether either changed.
    pub(crate) fn builtin_simulations(&mut self) -> bool {
        let held = self
            .held
            .as_mut()
            .is_some_and(|held| !std::mem::take(&mut held.simulations).is_empty());
        let own = !self.simulations.is_empty() || self.fourth_stage_simulations;
        self.fourth_stage_simulations = false;
        self.declare_simulations(SimulationSet::default());
        held || own
    }

    /// The policy's declared overview modes: none is kokeWM's own (the copy's default tier,
    /// else no declared mode opens: `app::overview::modes`).
    pub(crate) fn overviews(&self) -> &OverviewSet {
        &self.overviews
    }

    /// Takes what a batch's overview commands (`changes`, in its order, with its resets) do
    /// to the modes, each body checked by `check` (`overviews`'s table).
    pub(crate) fn take_overviews(
        &mut self,
        changes: &[koke_policy::overview::OverviewChange],
        check: &dyn OverviewCheck,
    ) -> OverviewsTaken {
        if changes.is_empty() {
            return OverviewsTaken::default();
        }
        let applied = self.overviews.apply(changes, check);
        let changed = applied.set != self.overviews;
        self.declare_overviews(applied.set);
        OverviewsTaken {
            refused: applied.refused,
            changed,
        }
    }

    /// A batch of a host of the fourth stage declared the overview modes (`take_overviews`,
    /// or [`Self::hold`] while the policy is handed over): from now on the set is the
    /// policy's, empty too, until kokeWM's own declarations apply.
    pub(crate) fn fourth_stage_declared_overview_modes(&mut self) {
        self.fourth_stage_overviews = true;
    }

    /// Whether the overview set is one a host of the fourth stage declared and the policy's
    /// now (not while it is handed over).
    pub(crate) fn fourth_stage_declared_overviews(&self) -> bool {
        self.fourth_stage_overviews && self.held.is_none()
    }

    /// The overview modes are `overviews` from now on (a copy's tier at the start, the set
    /// kept while the policy was handed over).
    pub(crate) fn declare_overviews(&mut self, overviews: OverviewSet) {
        if overviews != self.overviews {
            self.overviews = overviews;
            self.generation += 1;
        }
    }

    /// No overview mode of the policy's, nor one kept while it is handed over: a host of a
    /// version without them was welcomed. Returns whether either changed.
    pub(crate) fn builtin_overviews(&mut self) -> bool {
        let held = self
            .held
            .as_mut()
            .is_some_and(|held| !std::mem::take(&mut held.overviews).is_empty());
        let own = !self.overviews.is_empty() || self.fourth_stage_overviews;
        self.fourth_stage_overviews = false;
        self.declare_overviews(OverviewSet::default());
        held || own
    }

    /// How many times the rules, the effects, the simulations or the overview modes changed
    /// since kokeWM started.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Takes what a batch's effect commands (`changes`, in its order, with its resets) do to
    /// the effects, each program checked by `programs` (`effects`'s table).
    pub(crate) fn take_effects(
        &mut self,
        changes: &[EffectChange],
        programs: &dyn ProgramCheck,
    ) -> EffectsTaken {
        if changes.is_empty() {
            return EffectsTaken::default();
        }
        let applied = self.effects.apply(changes, programs);
        let changed = applied.set != self.effects;
        self.declare_effects(applied.set);
        EffectsTaken {
            refused: applied.refused,
            changed,
        }
    }

    /// The effects are `effects` from now on (a copy's tier at the start, the set kept while
    /// the policy was handed over).
    pub(crate) fn declare_effects(&mut self, effects: EffectSet) {
        if effects != self.effects {
            self.effects = effects;
            self.generation += 1;
        }
    }

    /// No effect of the policy's, nor one kept while it is handed over: a host of a version
    /// without them was welcomed. Returns whether either changed.
    pub(crate) fn builtin_effects(&mut self) -> bool {
        let held = self
            .held
            .as_mut()
            .is_some_and(|held| !std::mem::take(&mut held.effects).is_empty());
        let own = !self.effects.is_empty();
        self.declare_effects(EffectSet::default());
        held || own
    }

    /// The policy's cursors: none is the plain cursor (kokeWM's own).
    pub(crate) fn cursors(&self) -> &CursorDeclarations {
        &self.cursors
    }

    /// Takes what a batch's cursor commands (`changes`, in its order, with its resets) do to
    /// the cursors, checked against the images held (`koke_policy::cursor`'s table).
    pub(crate) fn take_cursors(
        &mut self,
        changes: &[CursorChange],
        images: &impl KnownImages,
    ) -> CursorsTaken {
        if changes.is_empty() {
            return CursorsTaken::default();
        }
        let CursorApplied {
            declarations,
            refused,
        } = self.cursors.apply(changes, images);
        let changed = declarations != self.cursors;
        self.cursors = declarations;
        CursorsTaken { refused, changed }
    }

    /// No cursor of the policy's, nor one kept while it is handed over: a host of a version
    /// without them was welcomed (it can neither declare nor reset one). Returns whether
    /// either changed.
    pub(crate) fn builtin_cursors(&mut self) -> bool {
        let held = self
            .held
            .as_mut()
            .is_some_and(|held| !std::mem::take(&mut held.cursors).is_empty());
        let own = !std::mem::take(&mut self.cursors).is_empty();
        held || own
    }

    /// The policy's cursors kept while it is handed over (`None`: it is not).
    pub(crate) fn held_cursors(&self) -> Option<&CursorDeclarations> {
        self.held.as_ref().map(|held| &held.cursors)
    }

    /// The cursors kept while the policy was handed over are the policy's again.
    pub(crate) fn declare_cursors(&mut self, cursors: CursorDeclarations) {
        self.cursors = cursors;
    }

    /// The policy's UI: none is kokeWM's own (the app's default stage).
    pub(crate) fn ui(&self) -> &UiDeclarations {
        &self.ui
    }

    /// Takes what a batch's UI commands (`changes`, in its order) do to the UI, checked
    /// against `world`, the images held and the rebuild notices told (`koke_policy::ui`'s
    /// table), at `now`: each window's patch dropped is logged within the window's budget of
    /// lines.
    pub(crate) fn take_ui(
        &mut self,
        changes: &[UiChange],
        world: &World,
        images: &impl KnownImages,
        notices: &impl ToldNotices,
        now: MonoTime,
    ) -> UiTaken {
        if changes.is_empty() {
            return UiTaken::default();
        }
        let UiApplied {
            declarations,
            refused,
            dropped,
            answers,
            patched,
        } = self.ui.apply(changes, world, images, notices);
        // INFO: a stale answer among them is S11's s11-glass's (m6-s11 2.1). One line each
        // comes from the host's messages: a window writes HOST_LINES of them a period.
        for dropped in &dropped {
            let known = world.windows.iter().any(|w| w.id == dropped.window);
            let line = self.dropped_lines.line(
                known.then_some(dropped.window),
                why_named(dropped.why),
                now,
            );
            if let Some(held) = &line.held {
                tell_drops_held(known.then_some(dropped.window), held);
            }
            if !line.write {
                continue;
            }
            tracing::info!(
                slot = dropped.slot.0,
                window = %super::bridge::window(dropped.window),
                why = ?dropped.why,
                "dropping a window's UI patch"
            );
        }
        if !answers.is_empty() {
            tracing::debug!(answers = answers.len(), "the policy answered UI notices");
        }
        let changed = declarations != self.ui;
        self.ui = declarations;
        UiTaken {
            refused,
            changed,
            answers,
            patched,
        }
    }

    /// Window `window`'s lines end (it unmapped, or went): the lines of its patches dropped
    /// held back are told, and its next mapping starts on a fresh budget (J-5159). Its diffs
    /// stay.
    pub(crate) fn window_lines_ended(&mut self, window: PolicyWindowId) {
        if let Some(held) = self.dropped_lines.forget(&Some(window)) {
            tell_drops_held(Some(window), &held);
        }
    }

    /// Window `window` went: its lines end ([`Self::window_lines_ended`]) and its diffs from
    /// the slots go.
    pub(crate) fn window_went(&mut self, window: PolicyWindowId) {
        self.window_lines_ended(window);
        self.ui.forget_window(window);
        if let Some(held) = &mut self.held {
            held.ui.forget_window(window);
        }
    }

    /// kokeWM's own UI (none of the policy's), the one kept while the policy is handed over
    /// too: a host of a version without the UI was welcomed (it cannot reset the earlier
    /// host's, m6-plan 3.45). Returns whether either changed.
    pub(crate) fn builtin_ui(&mut self) -> bool {
        let held = self.held.as_mut().map(|held| std::mem::take(&mut held.ui));
        let changed = held.is_some_and(|ui| ui != UiDeclarations::default())
            || self.ui != UiDeclarations::default();
        self.ui = UiDeclarations::default();
        changed
    }

    /// The animation rules: the first that matches applies.
    pub(crate) fn animation_rules(&self) -> &[AnimationRule] {
        &self.animation_rules
    }

    /// The snap zones; none: no snapping.
    pub(crate) fn snap_zones(&self) -> &[SnapZone] {
        &self.snap_zones
    }

    /// Takes what a batch does to the animation rules and the snap zones (the bindings and
    /// the groups are the caller's to apply).
    pub(crate) fn take(
        &mut self,
        animation_rules: Setting<Vec<AnimationRule>>,
        snap_zones: Setting<Vec<SnapZone>>,
    ) {
        let rules_before =
            (!matches!(animation_rules, Setting::Kept)).then(|| self.animation_rules.clone());
        settle(&mut self.animation_rules, animation_rules, Vec::new);
        settle(&mut self.snap_zones, snap_zones, builtin_snap_zones);
        if rules_before.is_some_and(|before| before != self.animation_rules) {
            self.generation += 1;
        }
    }

    /// kokeWM's own animation rules and snap zones (the bindings are the caller's): kokeWM
    /// gave up on the host.
    pub(crate) fn builtin_but_bindings(&mut self) {
        self.take(Setting::Builtin, Setting::Builtin);
        let _changed = self.builtin_ui();
        self.cursors = CursorDeclarations::default();
        self.declare_effects(EffectSet::default());
        self.declare_simulations(SimulationSet::default());
        self.fourth_stage_simulations = false;
        self.declare_overviews(OverviewSet::default());
        self.fourth_stage_overviews = false;
    }

    /// The user hands the policy over: the host's sets are kept, and kokeWM's own animation
    /// rules and snap zones apply (the caller declares FloatingPolicy's bindings).
    pub(crate) fn hand_over(&mut self) {
        let bindings = (self.bindings.declarer() == Declarer::Policy)
            .then(|| self.bindings.declared().to_vec());
        self.held = Some(Held {
            bindings,
            animation_rules: std::mem::take(&mut self.animation_rules),
            snap_zones: std::mem::replace(&mut self.snap_zones, builtin_snap_zones()),
            groups: None,
            ui: std::mem::take(&mut self.ui),
            cursors: std::mem::take(&mut self.cursors),
            effects: self.effects.clone(),
            simulations: self.simulations.clone(),
            overviews: self.overviews.clone(),
        });
        self.declare_effects(EffectSet::default());
        self.declare_simulations(SimulationSet::default());
        self.declare_overviews(OverviewSet::default());
    }

    /// The host sent a batch while the policy was handed over: what it declares is kept for
    /// when it is handed back (its UI checked against `world` and the images held, its
    /// effects', simulations' and overview modes' programs by `programs`).
    pub(crate) fn hold(
        &mut self,
        declared: Declared,
        world: &World,
        images: &impl KnownImages,
        programs: Programs<'_>,
    ) {
        if let Some(held) = &mut self.held {
            held.take(declared, world, images, programs);
        }
    }

    /// The policy's UI kept while it is handed over (`None`: it is not).
    pub(crate) fn held_ui(&self) -> Option<&UiDeclarations> {
        self.held.as_ref().map(|held| &held.ui)
    }

    /// The UI kept while the policy was handed over is the policy's again.
    pub(crate) fn declare_ui(&mut self, ui: UiDeclarations) {
        self.ui = ui;
    }

    /// The policy is handed back to the host: its kept sets, if it was handed over (the
    /// caller declares them).
    pub(crate) fn hand_back(&mut self) -> Option<Held> {
        self.held.take()
    }

    /// kokeWM gave up on the host: kokeWM's own sets (the caller declares FloatingPolicy's
    /// bindings), and none of the host's are kept.
    pub(crate) fn give_up(&mut self) {
        self.held = None;
        self.builtin_but_bindings();
    }

    /// The host's connection ended: the lines of the windows' patches dropped held back are
    /// told.
    pub(crate) fn host_gone(&mut self) {
        for (window, held) in self.dropped_lines.forget_all() {
            tell_drops_held(window, &held);
        }
    }

    /// FloatingPolicy's bindings.
    pub(crate) fn builtin_bindings() -> Vec<BindingDecl> {
        FloatingPolicy::bindings()
    }
}

#[cfg(test)]
mod tests {
    use koke_policy::contract::ui::{UiContent, UiDecoration, UiNode, UiNodeId, UiSlotKind};
    use koke_policy::contract::{
        AnimationRule, AnimationSpec, AnimationTrigger, BindingAction, BindingDecl, BindingFlags,
        CallbackId, Effect, GroupDecl, GroupId, OwnerKind, PolicyWindowId, SnapZone, UiDeclare,
        UiPatch, UiSlotId, World,
    };
    use koke_policy::declarations::{Declared, Setting, builtin_snap_zones};
    use koke_policy::ui::{UiChange, UiDeclarations};
    use koke_time::MonoTime;

    use super::{Declarations, Held};
    use crate::app::policy::bindings::{Declarer, PolicyBindings};
    use crate::input::binding::ModKey;
    use crate::input::table::BindingTable;

    fn rule() -> AnimationRule {
        AnimationRule {
            trigger: AnimationTrigger::Close,
            window_match: None,
            spec: AnimationSpec {
                effect: Effect::Fade,
                duration_ms: 100,
                curve: None,
                params: None,
                user_effect: None,
            },
        }
    }

    fn binding(spec: &str) -> BindingDecl {
        BindingDecl {
            spec: spec.into(),
            action: BindingAction::Callback(CallbackId(4)),
            flags: BindingFlags::default(),
        }
    }

    fn group(n: u32) -> GroupDecl {
        GroupDecl {
            id: GroupId(n),
            name: String::new(),
            output: None,
            cell: None,
        }
    }

    /// A decoration of a root box holding the client area.
    fn decoration() -> UiDecoration {
        UiDecoration {
            window_match: None,
            insets: None,
            root: UiNode {
                children: vec![UiNode {
                    content: UiContent::ClientArea,
                    ..UiNode::new(UiNodeId(2))
                }],
                ..UiNode::new(UiNodeId(1))
            },
            space: None,
            insets_cases: Vec::new(),
            default_package: false,
            rebuild_on: None,
        }
    }

    fn declare_slot(index: u32, slot: u32, revision: u32) -> UiChange {
        UiChange::Declare {
            index,
            declare: Box::new(UiDeclare {
                slot: UiSlotId(slot),
                kind: Some(UiSlotKind::Decoration(decoration())),
                revision,
            }),
        }
    }

    /// An empty diff of window 1 from `slot`: it keeps no diff.
    fn window_patch(slot: u32, revision: u32) -> UiChange {
        UiChange::Patch {
            index: 0,
            patch: UiPatch {
                slot: UiSlotId(slot),
                ops: vec![koke_policy::contract::ui::UiOp::Remove(UiNodeId(99))],
                window: Some(WINDOW),
                revision,
                rebuild_id: None,
            },
        }
    }

    const WINDOW: PolicyWindowId = PolicyWindowId {
        index: 1,
        generation: 1,
    };

    fn world() -> World {
        let bridge_window = koke_policy::contract::WindowInfo {
            id: WINDOW,
            app_id: String::new(),
            title: String::new(),
            rect: koke_policy::contract::Rect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            output: None,
            state: koke_policy::contract::WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: None,
            tag: String::new(),
            group: None,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        };
        World {
            serial: 1,
            outputs: Vec::new(),
            windows: vec![bridge_window],
            stack: Vec::new(),
            window_focus: None,
            keyboard_owner_kind: OwnerKind::None,
            pointer: None,
            groups: Vec::new(),
        }
    }

    fn every_image(_: &[u8]) -> bool {
        true
    }

    fn slots(ui: &UiDeclarations) -> Vec<(u32, u32)> {
        ui.slots()
            .map(|(slot, revision, _)| (slot.0, revision))
            .collect()
    }

    fn declarations() -> Declarations {
        let mut bindings = PolicyBindings::new(BindingTable::new(ModKey::Super));
        let _ = bindings.declare(vec![binding("Mod+B")], Declarer::Policy);
        let mut declarations = Declarations::new(bindings);
        declarations.take(
            Setting::Declared(vec![rule()]),
            Setting::Declared(Vec::new()),
        );
        declarations
    }

    /// kokeWM starts with its own: no rules, the top edge's zone.
    #[test]
    fn kokewm_starts_with_its_own_sets() {
        let declarations = Declarations::new(PolicyBindings::new(BindingTable::new(ModKey::Super)));
        assert_eq!(declarations.animation_rules(), []);
        assert_eq!(declarations.snap_zones(), builtin_snap_zones());
    }

    /// A batch's sets replace the earlier ones; kept ones stay; Reset's are kokeWM's own.
    #[test]
    fn a_batch_replaces_the_sets_it_declares() {
        let mut declarations = declarations();
        assert_eq!(declarations.animation_rules(), [rule()]);
        assert_eq!(
            declarations.snap_zones(),
            Vec::<SnapZone>::new(),
            "none: no snapping"
        );
        declarations.take(Setting::Kept, Setting::Builtin);
        assert_eq!(declarations.animation_rules(), [rule()]);
        assert_eq!(declarations.snap_zones(), builtin_snap_zones());
        declarations.builtin_but_bindings();
        assert_eq!(declarations.animation_rules(), []);
    }

    /// ADR-022 decision 15: the host's sets are kept while the user handed the policy over,
    /// with what it declares meanwhile (a hot reload's Reset and declarations), and given
    /// back whole.
    #[test]
    fn a_handover_keeps_the_hosts_sets_and_what_it_declares_meanwhile() {
        let mut declarations = declarations();
        declarations.hand_over();
        assert_eq!(declarations.animation_rules(), [], "kokeWM's own meanwhile");
        assert_eq!(declarations.snap_zones(), builtin_snap_zones());

        declarations.hold(
            Declared {
                bindings: Setting::Builtin,
                animation_rules: Setting::Builtin,
                snap_zones: Setting::Builtin,
                groups: None,
                ui: vec![UiChange::Reset],
                cursors: Vec::new(),
                effects: Vec::new(),
                simulations: Vec::new(),
                overviews: Vec::new(),
            },
            &world(),
            &every_image,
            super::Programs {
                effects: &super::effects::ShapeOnly,
                simulations: &super::simulations::ShapeOnly,
                overviews: &super::overviews::ShapeOnly,
            },
        );
        declarations.hold(
            Declared {
                bindings: Setting::Declared(vec![binding("Mod+C")]),
                groups: Some(vec![group(3)]),
                ui: vec![declare_slot(0, 5, 1)],
                ..Declared::default()
            },
            &world(),
            &every_image,
            super::Programs {
                effects: &super::effects::ShapeOnly,
                simulations: &super::simulations::ShapeOnly,
                overviews: &super::overviews::ShapeOnly,
            },
        );

        let held = declarations.hand_back().expect("held");
        assert_eq!(slots(&held.ui), [(5, 1)]);
        assert_eq!(
            held,
            Held {
                bindings: Some(vec![binding("Mod+C")]),
                animation_rules: Vec::new(),
                snap_zones: builtin_snap_zones(),
                groups: Some(vec![group(3)]),
                ui: held.ui.clone(),
                cursors: Default::default(),
                effects: Default::default(),
                simulations: Default::default(),
                overviews: Default::default(),
            }
        );
        assert_eq!(declarations.hand_back(), None, "once");
    }

    /// A handover's held sets name the host's bindings only when the host declared them.
    #[test]
    fn a_handover_of_floating_policys_bindings_keeps_none() {
        let mut declarations =
            Declarations::new(PolicyBindings::new(BindingTable::new(ModKey::Super)));
        declarations.hand_over();
        let held = declarations.hand_back().expect("held");
        assert_eq!(held.bindings, None);
        assert_eq!(held.snap_zones, builtin_snap_zones());
    }

    /// GiveUp is kokeWM's own, and nothing of the host's is given back after it.
    #[test]
    fn give_up_drops_the_held_sets() {
        let mut declarations = declarations();
        declarations.hand_over();
        declarations.give_up();
        assert_eq!(declarations.hand_back(), None);
        assert_eq!(declarations.animation_rules(), []);
        assert_eq!(declarations.snap_zones(), builtin_snap_zones());
    }

    /// A batch's UI commands replace the UI as `koke_policy::ui` takes them, and what it
    /// refuses is told.
    #[test]
    fn a_batch_s_ui_is_taken_and_its_refusals_told() {
        let mut declarations = declarations();
        let taken = declarations.take_ui(
            &[declare_slot(0, 7, 1), declare_slot(1, 8, 0)],
            &world(),
            &every_image,
            &(),
            MonoTime::ORIGIN,
        );
        assert!(taken.changed);
        assert_eq!(taken.refused.len(), 1, "revision 0 is refused");
        assert_eq!(taken.refused[0].index, 1);
        assert_eq!(slots(declarations.ui()), [(7, 1)]);
        let unchanged = declarations.take_ui(&[], &world(), &every_image, &(), MonoTime::ORIGIN);
        assert!(!unchanged.changed && unchanged.refused.is_empty());
    }

    /// m6-stage3-freeze 2: a host of version 2 cannot declare a UI nor reset one, so its
    /// welcome puts kokeWM's own back; a window that went loses its diffs.
    #[test]
    fn a_welcome_of_version_2_puts_kokewm_s_own_ui_back() {
        let mut declarations = declarations();
        let _ = declarations.take_ui(
            &[declare_slot(0, 7, 1), window_patch(7, 1)],
            &world(),
            &every_image,
            &(),
            MonoTime::ORIGIN,
        );
        assert_eq!(declarations.ui().diffs_of(UiSlotId(7)).count(), 1);
        declarations.window_went(WINDOW);
        assert_eq!(declarations.ui().diffs_of(UiSlotId(7)).count(), 0);
        assert!(declarations.builtin_ui());
        assert_eq!(*declarations.ui(), UiDeclarations::default());
        assert!(!declarations.builtin_ui(), "once");
    }

    /// m6-plan 3.45: kokeWM's own UI applies to the host's kept one too (a host of version 2
    /// welcomed while the policy is handed over cannot reset it).
    #[test]
    fn kokewm_s_own_ui_replaces_the_held_one_too() {
        let mut declarations = declarations();
        let _ = declarations.take_ui(
            &[declare_slot(0, 7, 1)],
            &world(),
            &every_image,
            &(),
            MonoTime::ORIGIN,
        );
        declarations.hand_over();
        assert!(declarations.builtin_ui(), "the held UI changed");
        let held = declarations.hand_back().expect("held");
        assert_eq!(held.ui, UiDeclarations::default());
    }

    /// The host's UI is kept while it is handed over (kokeWM's own meanwhile), and gone
    /// after GiveUp.
    #[test]
    fn a_handover_keeps_the_host_s_ui_and_give_up_drops_it() {
        let mut declarations = declarations();
        let _ = declarations.take_ui(
            &[declare_slot(0, 7, 1)],
            &world(),
            &every_image,
            &(),
            MonoTime::ORIGIN,
        );
        declarations.hand_over();
        assert_eq!(*declarations.ui(), UiDeclarations::default());
        assert_eq!(declarations.held_ui().map(slots), Some(vec![(7, 1)]));
        let held = declarations.hand_back().expect("held");
        declarations.declare_ui(held.ui);
        assert_eq!(slots(declarations.ui()), [(7, 1)]);
        declarations.give_up();
        assert_eq!(*declarations.ui(), UiDeclarations::default());
    }

    /// CP-M6-R B1-1 (J-5159): a window's lines end (it unmapped) without its diffs going:
    /// the lines of its patches dropped held back are told in one line, and its budget
    /// starts afresh; the window's going after tells nothing more.
    #[test]
    fn a_window_s_lines_end_without_its_diffs_going() {
        use crate::app::policy::HOST_LINES;
        use crate::testkit::log_capture::capture;
        const HELD_BACK: &str = "kokeWM held back lines of dropping a window's UI patch";
        const DROPPED: &str = "dropping a window's UI patch";
        let mut declarations = declarations();
        let _ = declarations.take_ui(
            &[declare_slot(0, 7, 1), window_patch(7, 1)],
            &world(),
            &every_image,
            &(),
            MonoTime::ORIGIN,
        );
        let stale = |declarations: &mut Declarations, n: u32| {
            for _ in 0..n {
                let _ = declarations.take_ui(
                    &[window_patch(7, 5)],
                    &world(),
                    &every_image,
                    &(),
                    MonoTime::ORIGIN,
                );
            }
        };
        stale(&mut declarations, HOST_LINES + 3);

        let ((), log) = capture(|| declarations.window_lines_ended(WINDOW));
        let [held] = &log.lines(HELD_BACK)[..] else {
            panic!("one line of those held back: {log:?}");
        };
        assert_eq!(held.field("stale"), Some("3"));
        assert_eq!(
            declarations.ui().diffs_of(UiSlotId(7)).count(),
            1,
            "its diff stays"
        );

        let ((), log) = capture(|| stale(&mut declarations, HOST_LINES));
        assert_eq!(
            log.lines(DROPPED).len(),
            HOST_LINES as usize,
            "a fresh budget"
        );
        let ((), log) = capture(|| declarations.window_went(WINDOW));
        assert!(
            log.lines(HELD_BACK).is_empty(),
            "nothing held back: {log:?}"
        );
        assert_eq!(declarations.ui().diffs_of(UiSlotId(7)).count(), 0);
    }
}
