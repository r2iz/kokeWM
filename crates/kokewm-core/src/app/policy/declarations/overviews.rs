// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview modes the policy declared, as kokeWM holds them (version 4; m7-plan 4.6, 4.9;
//! m7-stage4-freeze 1.4, 3): koke-policy checks each `DeclareOverview`'s shape and keeps a
//! batch's overview commands in their order (`koke_policy::overview`); this applies them to
//! the set the batch found, as the effects' and the simulations' sets do (`super::effects`,
//! `super::simulations`).
//!
//! | A batch's command | The candidate set (made from the set before the batch) |
//! |---|---|
//! | `ResetDeclarations` | no mode: an id the batch does not declare again is forgotten |
//! | a `DeclareOverview` of a body [`OverviewCheck`] takes | the declaration, in place of the id's |
//! | one whose body it refuses | the id's declaration before the batch back (refused: INVALID, its id; J-6351) |
//! | a `DeclareOverview` of a wrong shape (koke-policy refused it, and told it) | the id's declaration before the batch back |
//! | a `DeclareOverview` without a body | the id forgotten |
//!
//! A candidate of more than [`MAX_OVERVIEW_MODES`] modes keeps the whole set before the batch
//! (each mode the batch declared refused: INVALID). The set is published at once
//! ([`OverviewApplied::set`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareOverview, OverviewModeId, RefusedDeclaration,
};
use koke_policy::overview::{MAX_OVERVIEW_MODES, OverviewChange};

/// What kokeWM checks of an overview mode's body past its shape before it holds it: its
/// programs against their places' interfaces, their costs and the mode's expanded cost
/// (`app::overview::declared::check`; the app's: `app::overview::modes::SceneChecks`).
pub(crate) trait OverviewCheck {
    /// `Ok` when kokeWM may run `declare`'s body; else why not (the refusal's detail).
    fn check(&self, declare: &DeclareOverview) -> Result<(), String>;
}

/// Takes every body whose shape koke-policy took (the tests' sets).
#[cfg(test)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct ShapeOnly;

#[cfg(test)]
impl OverviewCheck for ShapeOnly {
    fn check(&self, _: &DeclareOverview) -> Result<(), String> {
        Ok(())
    }
}

/// The policy's overview modes: see the module documentation.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct OverviewSet {
    modes: BTreeMap<OverviewModeId, Arc<DeclareOverview>>,
}

/// What a batch's overview commands did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct OverviewApplied {
    /// The set after the batch.
    pub(crate) set: OverviewSet,
    /// What the app refused past koke-policy's shapes, as the policy is told of it.
    pub(crate) refused: Vec<RefusedDeclaration>,
}

impl OverviewSet {
    /// The set of `modes` (each with a body, the last of an id winning), unchecked (a tier read
    /// back and checked, the tests' sets).
    pub(crate) fn of(modes: impl IntoIterator<Item = Arc<DeclareOverview>>) -> Self {
        Self {
            modes: modes
                .into_iter()
                .filter(|declare| declare.body.is_some())
                .map(|declare| (declare.id, declare))
                .collect(),
        }
    }

    /// How many modes it holds.
    pub(crate) fn len(&self) -> usize {
        self.modes.len()
    }

    /// Whether it holds no mode.
    pub(crate) fn is_empty(&self) -> bool {
        self.modes.is_empty()
    }

    /// The mode `id`, if the set holds it.
    pub(crate) fn mode(&self, id: OverviewModeId) -> Option<&DeclareOverview> {
        self.modes.get(&id).map(Arc::as_ref)
    }

    /// The modes, by id.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &DeclareOverview> {
        self.modes.values().map(Arc::as_ref)
    }

    /// The modes, shared, by id.
    pub(crate) fn shared(&self) -> impl Iterator<Item = &Arc<DeclareOverview>> {
        self.modes.values()
    }

    /// Whether it holds a mode of the default package's mark.
    pub(crate) fn has_default_package(&self) -> bool {
        self.iter().any(|declare| declare.default_package)
    }

    /// The modes of the default package's mark alone.
    pub(crate) fn default_package(&self) -> Self {
        Self::of(self.shared().filter(|d| d.default_package).cloned())
    }

    /// What `changes` (a batch's, in its order) do to the set, each body checked by `check`
    /// (the module's table).
    pub(crate) fn apply(
        &self,
        changes: &[OverviewChange],
        check: &dyn OverviewCheck,
    ) -> OverviewApplied {
        let mut candidate = self.clone();
        let mut refused = Vec::new();
        for change in changes {
            match change {
                OverviewChange::Reset => candidate = Self::default(),
                OverviewChange::Refused { id, .. } => candidate.restore(self, *id),
                OverviewChange::Declare { index, declare } => {
                    let id = declare.id;
                    if declare.body.is_none() {
                        candidate.modes.remove(&id);
                        continue;
                    }
                    match check.check(declare) {
                        Ok(()) => {
                            candidate.modes.insert(id, Arc::new((**declare).clone()));
                        }
                        Err(detail) => {
                            refused.push(refusal(*index, id, detail));
                            candidate.restore(self, id);
                        }
                    }
                }
            }
        }
        if candidate.len() > MAX_OVERVIEW_MODES {
            let detail = format!(
                "{} overview modes, over {MAX_OVERVIEW_MODES}",
                candidate.len()
            );
            let mut over: Vec<RefusedDeclaration> = changes
                .iter()
                .filter_map(|change| match change {
                    OverviewChange::Declare { index, declare } if declare.body.is_some() => {
                        Some(refusal(*index, declare.id, detail.clone()))
                    }
                    _ => None,
                })
                .collect();
            over.sort_by_key(|r| r.index);
            return OverviewApplied {
                set: self.clone(),
                refused: over,
            };
        }
        refused.sort_by_key(|r| r.index);
        OverviewApplied {
            set: candidate,
            refused,
        }
    }

    /// The mode `id` as `before` held it (none: not held).
    fn restore(&mut self, before: &Self, id: OverviewModeId) {
        match before.modes.get(&id) {
            Some(declare) => self.modes.insert(id, Arc::clone(declare)),
            None => self.modes.remove(&id),
        };
    }
}

/// The refusal of the mode `id` declared at `index`.
fn refusal(index: u32, id: OverviewModeId, detail: String) -> RefusedDeclaration {
    RefusedDeclaration {
        kind: DeclarationKind::Overview,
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
