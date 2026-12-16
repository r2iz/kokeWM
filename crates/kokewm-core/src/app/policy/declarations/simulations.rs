// SPDX-License-Identifier: GPL-3.0-or-later
//! The simulations the policy declared and the rules that choose them, as kokeWM holds them
//! (version 4; m7-plan 4.5, 4.9; m7-stage4-freeze 1.3, 3): koke-policy checks each command's
//! shape and keeps a batch's simulation commands in their order
//! (`koke_policy::simulation`); this applies them to the set the batch found, as the effects'
//! set does (`super::effects`).
//!
//! | A batch's command | The candidate set (made from the set before the batch) |
//! |---|---|
//! | `ResetDeclarations` | no simulation and no rule: an id the batch does not declare again is forgotten |
//! | a `DeclareSimulation` of a body [`SimulationCheck`] takes | the declaration, in place of the id's |
//! | one whose body it refuses | the id's declaration before the batch back (refused: INVALID, its id) |
//! | a `DeclareSimulation` of a wrong shape (koke-policy refused it, and told it) | the id's declaration before the batch back |
//! | a `DeclareSimulation` without a body | the id forgotten (the windows that run it rest: the app's) |
//! | a `SetSimulationRules` | the rules, whole |
//! | one of a wrong shape (koke-policy refused it) | the rules as they were |
//!
//! A candidate of more than [`MAX_SIMULATIONS`] simulations keeps the whole set before the
//! batch (each simulation the batch declared refused: INVALID). The set is published at once
//! ([`SimulationApplied::set`]).
//!
//! A rule that names a simulation the set does not hold, or an effect, is no refusal: when a
//! window moves, the rule reads as none (`app::effects::simulations`), as a stopped
//! simulation's rule does.

use std::collections::BTreeMap;
use std::sync::Arc;

use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareSimulation, RefusedDeclaration, SimulationId,
    SimulationRule,
};
use koke_policy::limits::MAX_SIMULATIONS;
use koke_policy::simulation::SimulationChange;

/// What kokeWM checks of a simulation's body past its shape before it holds it: its programs'
/// types, slots and weighted cost against the entries' interfaces (koke-anim's
/// `DeclaredSimulation::check`: `app::effects::simulations::FxSimulates`).
pub(crate) trait SimulationCheck {
    /// `Ok` when kokeWM may run `declare`'s body; else why not (the refusal's detail).
    fn check(&self, declare: &DeclareSimulation) -> Result<(), String>;
}

/// Takes every body whose shape koke-policy took (the tests' sets).
#[cfg(test)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct ShapeOnly;

#[cfg(test)]
impl SimulationCheck for ShapeOnly {
    fn check(&self, _: &DeclareSimulation) -> Result<(), String> {
        Ok(())
    }
}

/// The policy's simulations and rules: see the module documentation.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SimulationSet {
    simulations: BTreeMap<SimulationId, Arc<DeclareSimulation>>,
    rules: Vec<SimulationRule>,
}

/// What a batch's simulation commands did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SimulationApplied {
    /// The set after the batch.
    pub(crate) set: SimulationSet,
    /// What the app refused past koke-policy's shapes, as the policy is told of it.
    pub(crate) refused: Vec<RefusedDeclaration>,
}

impl SimulationSet {
    /// The set of `simulations` (each with a body, the last of an id winning) and `rules`,
    /// unchecked (a tier read back and checked, the tests' sets).
    pub(crate) fn of(
        simulations: impl IntoIterator<Item = Arc<DeclareSimulation>>,
        rules: Vec<SimulationRule>,
    ) -> Self {
        Self {
            simulations: simulations
                .into_iter()
                .filter(|declare| declare.body.is_some())
                .map(|declare| (declare.id, declare))
                .collect(),
            rules,
        }
    }

    /// How many simulations it holds.
    pub(crate) fn len(&self) -> usize {
        self.simulations.len()
    }

    /// Whether it holds neither a simulation nor a rule.
    pub(crate) fn is_empty(&self) -> bool {
        self.simulations.is_empty() && self.rules.is_empty()
    }

    /// The simulation `id`, if the set holds it.
    pub(crate) fn simulation(&self, id: SimulationId) -> Option<&DeclareSimulation> {
        self.simulations.get(&id).map(Arc::as_ref)
    }

    /// The simulations, by id.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &DeclareSimulation> {
        self.simulations.values().map(Arc::as_ref)
    }

    /// The simulations, shared, by id.
    pub(crate) fn shared(&self) -> impl Iterator<Item = &Arc<DeclareSimulation>> {
        self.simulations.values()
    }

    /// The rules: the first that matches a window holds.
    pub(crate) fn rules(&self) -> &[SimulationRule] {
        &self.rules
    }

    /// Whether one of its simulations is of the default package's mark.
    pub(crate) fn has_default_package(&self) -> bool {
        self.iter().any(|declare| declare.default_package)
    }

    /// What `changes` (a batch's, in its order) do to the set, each body checked by `check`
    /// (the module's table).
    pub(crate) fn apply(
        &self,
        changes: &[SimulationChange],
        check: &dyn SimulationCheck,
    ) -> SimulationApplied {
        let mut candidate = self.clone();
        let mut refused = Vec::new();
        for change in changes {
            match change {
                SimulationChange::Reset => {
                    candidate = Self::default();
                }
                SimulationChange::Refused { id, .. } => candidate.restore(self, *id),
                SimulationChange::Declare { index, declare } => {
                    let id = declare.id;
                    if declare.body.is_none() {
                        candidate.simulations.remove(&id);
                        continue;
                    }
                    match check.check(declare) {
                        Ok(()) => {
                            candidate
                                .simulations
                                .insert(id, Arc::new((**declare).clone()));
                        }
                        Err(detail) => {
                            refused.push(refusal(*index, id, detail));
                            candidate.restore(self, id);
                        }
                    }
                }
                SimulationChange::Rules { rules, .. } => candidate.rules.clone_from(rules),
                SimulationChange::RulesRefused { .. } => {}
            }
        }
        if candidate.len() > MAX_SIMULATIONS {
            let detail = format!("{} simulations, over {MAX_SIMULATIONS}", candidate.len());
            let mut over: Vec<RefusedDeclaration> = changes
                .iter()
                .filter_map(|change| match change {
                    SimulationChange::Declare { index, declare } if declare.body.is_some() => {
                        Some(refusal(*index, declare.id, detail.clone()))
                    }
                    _ => None,
                })
                .collect();
            over.sort_by_key(|r| r.index);
            return SimulationApplied {
                set: self.clone(),
                refused: over,
            };
        }
        refused.sort_by_key(|r| r.index);
        SimulationApplied {
            set: candidate,
            refused,
        }
    }

    /// The simulation `id` as `before` held it (none: not held).
    fn restore(&mut self, before: &Self, id: SimulationId) {
        match before.simulations.get(&id) {
            Some(declare) => self.simulations.insert(id, Arc::clone(declare)),
            None => self.simulations.remove(&id),
        };
    }
}

/// The refusal of the simulation `id` declared at `index`.
fn refusal(index: u32, id: SimulationId, detail: String) -> RefusedDeclaration {
    RefusedDeclaration {
        kind: DeclarationKind::Simulation,
        index,
        detail,
        reason: Some(DeclarationRefusal::Invalid),
        image: Vec::new(),
        slot: None,
        declared_id: Some(id.0),
        shader: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests;
