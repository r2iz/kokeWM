// SPDX-License-Identifier: GPL-3.0-or-later
//! The effects the policy declared, as kokeWM holds them (version 4; m7-plan 4.9, E5;
//! m7-stage4-freeze 3): koke-policy checks each `DeclareEffect`'s shape and keeps a batch's
//! effect commands in their order (`koke_policy::effect`); this applies them to the set the
//! batch found (CX3-1), and answers what the rest of kokeWM asks of the set
//! ([`DeclaredEffectSet`], [`DeclaredEffects`]).
//!
//! | A batch's command | The candidate set (made from the set before the batch) |
//! |---|---|
//! | `ResetDeclarations` | empty: an id the batch does not declare again is forgotten |
//! | a `DeclareEffect` of a body, whose programs [`ProgramCheck`] takes | the declaration, in place of the id's |
//! | one whose programs it refuses | the id's declaration before the batch back (refused: INVALID, its id) |
//! | a `DeclareEffect` of a wrong shape (koke-policy refused it, and told it) | the id's declaration before the batch back |
//! | a `DeclareEffect` without a body | the id forgotten |
//!
//! Then, before anything is published: an effect the batch declared whose fallback names an
//! effect the candidate does not hold as the policy's (forgotten, refused, never declared) is
//! refused (UNKNOWN_EFFECT, its id), its declaration before the batch back. Any other effect
//! (one the batch did not touch, or one a refusal brought back) whose fallback the candidate
//! no longer holds keeps that fallback as it was before the batch, as a **reference alone**:
//! held, so that what falls back to it runs as it did, but no rule or command chooses it
//! ([`DeclaredEffects::declares`] is false: the choice of transitions takes the built-in
//! `effect`). So "the B before and its references stay; the forgotten C cannot be chosen"
//! (CX3-1, J-6112), and a batch that forgets the fallback of an effect it leaves drops nothing
//! (J-6116). A reference alone goes once nothing the policy holds falls back to it, and is the
//! policy's again once a batch declares it. A candidate over [`MAX_EFFECTS`] effects held
//! (references alone among them) keeps the whole set before the batch (each effect the batch
//! declared refused: INVALID, m7-stage4-freeze 1.7). The set is published at once
//! ([`EffectApplied::set`]).
//!
//! An effect that names a shader is checked against the shaders the connection declared
//! ([`WithShaders`], m7-plan 4.7): a key it never declared is refused (UNKNOWN_SHADER, the key;
//! a key being checked or refused is known, and the effect draws its fallback until the shader
//! is ready), as is a UI fill's key (INVALID) or more user values than a mesh shader's
//! [`MAX_MESH_SHADER_PARAMS`] (INVALID). The copy's tiers know no shader: they are checked as
//! their programs alone.
//!
//! A rule or a transition that names an id the set does not hold as the policy's is no
//! refusal: the choice of transitions takes its built-in `effect` (`koke_policy::transition`,
//! J-5950).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use koke_policy::contract::{
    DeclarationKind, DeclarationRefusal, DeclareEffect, Effect, EffectId, EffectOutput,
    RefusedDeclaration, ShaderKind,
};
use koke_policy::effect::EffectChange;
use koke_policy::limits::{MAX_EFFECTS, MAX_MESH_SHADER_PARAMS};
pub(crate) use koke_policy::transition::DeclaredEffects;

/// What kokeWM checks of an effect's programs past their shape before it holds the effect: the
/// intermediate form's types, slots and weighted cost (koke-ir as fx compiles them:
/// `app::effects::declared::FxCompiles`, CX5-2).
pub(crate) trait ProgramCheck {
    /// `Ok` when kokeWM may run `declare`'s programs; else why not.
    fn check(&self, declare: &DeclareEffect) -> Result<(), ProgramRefusal>;
}

/// Why kokeWM does not hold an effect past its shape: INVALID with a detail (a program it
/// would not run), or UNKNOWN_SHADER naming a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProgramRefusal {
    reason: DeclarationRefusal,
    detail: String,
    shader: Vec<u8>,
}

impl From<String> for ProgramRefusal {
    /// INVALID, for `detail`.
    fn from(detail: String) -> Self {
        Self {
            reason: DeclarationRefusal::Invalid,
            detail,
            shader: Vec::new(),
        }
    }
}

impl From<&str> for ProgramRefusal {
    fn from(detail: &str) -> Self {
        Self::from(detail.to_owned())
    }
}

/// What kokeWM knows of the shaders the connection declared (`app::shaders`), for the effects
/// that name them.
pub(crate) trait KnownShaders {
    /// The kind of the shader of `key` if the connection declared it (being checked, ready
    /// or refused); `None` for a key it never declared.
    fn kind_of(&self, key: &[u8]) -> Option<ShaderKind>;
}

/// `programs`, after the check of the shader an effect names against `shaders` (the module
/// documentation).
pub(crate) struct WithShaders<'a> {
    pub(crate) programs: &'a dyn ProgramCheck,
    pub(crate) shaders: &'a dyn KnownShaders,
}

impl ProgramCheck for WithShaders<'_> {
    fn check(&self, declare: &DeclareEffect) -> Result<(), ProgramRefusal> {
        let Some(body) = &declare.body else {
            return self.programs.check(declare);
        };
        if let Some(shader) = &body.shader {
            match self.shaders.kind_of(&shader.key) {
                None => {
                    return Err(ProgramRefusal {
                        reason: DeclarationRefusal::UnknownShader,
                        detail: "its shader is not declared on this connection".to_owned(),
                        shader: shader.key.clone(),
                    });
                }
                Some(ShaderKind::UiFill) => {
                    return Err("its shader is a UI fill's, not a window effect's".into());
                }
                Some(ShaderKind::WindowMesh) => {
                    let animated = body
                        .cases
                        .iter()
                        .map(|c| {
                            c.outputs
                                .iter()
                                .filter(|o| **o == EffectOutput::ShaderParam)
                                .count()
                        })
                        .max()
                        .unwrap_or(0);
                    let values = shader.params.len() + animated;
                    if values > MAX_MESH_SHADER_PARAMS {
                        return Err(format!(
                            "{values} user values of its mesh shader, over \
                             {MAX_MESH_SHADER_PARAMS}"
                        )
                        .into());
                    }
                }
                Some(ShaderKind::WindowPlane) => {}
            }
        }
        self.programs.check(declare)
    }
}

/// Takes every program whose shape koke-policy took (the tests' sets of programs fx would not
/// run).
#[cfg(test)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct ShapeOnly;

#[cfg(test)]
impl ProgramCheck for ShapeOnly {
    fn check(&self, _: &DeclareEffect) -> Result<(), ProgramRefusal> {
        Ok(())
    }
}

/// What the rest of kokeWM asks of the declared effects (fx's seam: it reads the set through
/// this, never the set's insides).
pub(crate) trait DeclaredEffectSet {
    /// The effect `id`, if the set holds it as the policy's (not as a reference alone).
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the app asks the set by the default package's built-ins"
        )
    )]
    fn effect(&self, id: EffectId) -> Option<&DeclareEffect>;
    /// The default package's effect that stands for the built-in `effect`, if the set holds
    /// one as the policy's (a rule of the second stage's `Effect` runs it: m7-stage4-freeze 2).
    fn standing_for(&self, effect: Effect) -> Option<&DeclareEffect>;
}

/// The policy's declared effects: see the module documentation.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct EffectSet {
    /// Every effect held, the references alone among them.
    effects: BTreeMap<EffectId, Arc<DeclareEffect>>,
    /// The ids held as a fallback alone (the module documentation): no rule chooses them.
    references: BTreeSet<EffectId>,
}

/// What a batch's effect commands did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct EffectApplied {
    /// The set after the batch.
    pub(crate) set: EffectSet,
    /// What the app refused past koke-policy's shapes, as the policy is told of it.
    pub(crate) refused: Vec<RefusedDeclaration>,
}

impl EffectSet {
    /// The set of `effects` (each once, the last of an id winning), each the policy's,
    /// unchecked (the tests' sets; a batch's are [`Self::apply`]'s).
    #[cfg(test)]
    pub(crate) fn of(effects: impl IntoIterator<Item = DeclareEffect>) -> Self {
        Self {
            effects: effects
                .into_iter()
                .filter(|declare| declare.body.is_some())
                .map(|declare| (declare.id, Arc::new(declare)))
                .collect(),
            references: BTreeSet::new(),
        }
    }

    /// The number of effects held (the references alone among them).
    pub(crate) fn len(&self) -> usize {
        self.effects.len()
    }

    /// Whether the set holds no effect.
    pub(crate) fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }

    /// The effects held, by id: the references alone among them (fx runs every one, a
    /// reference where an effect falls back to it).
    pub(crate) fn iter(&self) -> impl Iterator<Item = &DeclareEffect> {
        self.effects.values().map(Arc::as_ref)
    }

    /// The effects held, shared, by id.
    pub(crate) fn shared(&self) -> impl Iterator<Item = &Arc<DeclareEffect>> {
        self.effects.values()
    }

    /// The ids of the effects held as a fallback alone, which no rule or command chooses.
    pub(crate) fn references(&self) -> impl Iterator<Item = EffectId> + '_ {
        self.references.iter().copied()
    }

    /// Whether the policy's effects (the references alone aside) hold one of the default
    /// package's mark.
    pub(crate) fn has_default_package(&self) -> bool {
        self.chosen().any(|declare| declare.default_package)
    }

    /// The set of those of its effects `keep` takes, each held as this set holds it, less
    /// the references alone that nothing it holds as the policy's falls back to any more.
    pub(crate) fn kept(&self, keep: impl Fn(&DeclareEffect) -> bool) -> Self {
        let effects: BTreeMap<EffectId, Arc<DeclareEffect>> = self
            .effects
            .iter()
            .filter(|(_, declare)| keep(declare))
            .map(|(id, declare)| (*id, Arc::clone(declare)))
            .collect();
        let references = self
            .references
            .iter()
            .filter(|id| effects.contains_key(id))
            .copied()
            .collect();
        let mut set = Self {
            effects,
            references,
        };
        set.drop_unreached_references();
        set
    }

    /// Whether every effect's fallback names an effect the set holds.
    pub(crate) fn references_closed(&self) -> bool {
        self.iter().all(|declare| self.fallback_held(declare))
    }

    /// What `changes` (a batch's, in its order) do to the set, each program checked by
    /// `programs` (the module's table).
    pub(crate) fn apply(
        &self,
        changes: &[EffectChange],
        programs: &dyn ProgramCheck,
    ) -> EffectApplied {
        let mut candidate = self.clone();
        let mut refused = Vec::new();
        // The ids the batch declared, by the place of their last declaration.
        let mut declared: BTreeMap<EffectId, u32> = BTreeMap::new();
        for change in changes {
            match change {
                EffectChange::Reset => {
                    candidate.effects.clear();
                    candidate.references.clear();
                    declared.clear();
                }
                EffectChange::Refused { id, .. } => {
                    declared.remove(id);
                    candidate.restore(self, *id);
                }
                EffectChange::Declare { index, declare } => {
                    let id = declare.id;
                    if declare.body.is_none() {
                        declared.remove(&id);
                        candidate.effects.remove(&id);
                        candidate.references.remove(&id);
                        continue;
                    }
                    match programs.check(declare) {
                        Ok(()) => {
                            declared.insert(id, *index);
                            candidate.effects.insert(id, Arc::new((**declare).clone()));
                            candidate.references.remove(&id);
                        }
                        Err(why) => {
                            declared.remove(&id);
                            let mut told = refusal(*index, id, why.reason, why.detail);
                            told.shader = why.shader;
                            refused.push(told);
                            candidate.restore(self, id);
                        }
                    }
                }
            }
        }
        // Each refusal, and each reference brought back, may leave another fallback unheld:
        // until every one is.
        loop {
            let unresolved: Vec<(EffectId, EffectId)> = candidate
                .iter()
                .filter_map(|declare| {
                    let fallback = declare.body.as_ref()?.fallback?;
                    let resolved = if declared.contains_key(&declare.id) {
                        candidate.declares(fallback)
                    } else {
                        candidate.effects.contains_key(&fallback)
                    };
                    (!resolved).then_some((declare.id, fallback))
                })
                .collect();
            if unresolved.is_empty() {
                break;
            }
            for (id, fallback) in unresolved {
                if let Some(index) = declared.remove(&id) {
                    refused.push(refusal(
                        index,
                        id,
                        DeclarationRefusal::UnknownEffect,
                        format!("its fallback {} is not declared", fallback.0),
                    ));
                    candidate.restore(self, id);
                    continue;
                }
                // An earlier step of this round may have brought it back already.
                let Entry::Vacant(held) = candidate.effects.entry(fallback) else {
                    continue;
                };
                if let Some(before) = self.effects.get(&fallback) {
                    held.insert(Arc::clone(before));
                    candidate.references.insert(fallback);
                } else {
                    // A set made unchecked (`Self::of`) whose fallback was never held: the
                    // set holds no effect that falls back to nothing.
                    candidate.effects.remove(&id);
                    candidate.references.remove(&id);
                }
            }
        }
        candidate.drop_unreached_references();
        if candidate.len() > MAX_EFFECTS {
            let detail = format!("{} effects, over {MAX_EFFECTS}", candidate.len());
            let mut over: Vec<RefusedDeclaration> = changes
                .iter()
                .filter_map(|change| match change {
                    EffectChange::Declare { index, declare } if declare.body.is_some() => {
                        Some(refusal(
                            *index,
                            declare.id,
                            DeclarationRefusal::Invalid,
                            detail.clone(),
                        ))
                    }
                    _ => None,
                })
                .collect();
            over.sort_by_key(|r| r.index);
            return EffectApplied {
                set: self.clone(),
                refused: over,
            };
        }
        refused.sort_by_key(|r| r.index);
        EffectApplied {
            set: candidate,
            refused,
        }
    }

    /// The effect `id` as `before` held it (none: not held; a reference alone: one again).
    fn restore(&mut self, before: &Self, id: EffectId) {
        match before.effects.get(&id) {
            Some(declare) => self.effects.insert(id, Arc::clone(declare)),
            None => self.effects.remove(&id),
        };
        if before.references.contains(&id) {
            self.references.insert(id);
        } else {
            self.references.remove(&id);
        }
    }

    /// The effects the policy holds (the references alone aside).
    fn chosen(&self) -> impl Iterator<Item = &DeclareEffect> {
        self.iter()
            .filter(|declare| !self.references.contains(&declare.id))
    }

    /// Forgets each reference alone that no fallback chain from an effect of the policy's
    /// reaches.
    fn drop_unreached_references(&mut self) {
        let mut reached: BTreeSet<EffectId> = BTreeSet::new();
        let mut next: Vec<EffectId> = self.chosen().map(|declare| declare.id).collect();
        while let Some(id) = next.pop() {
            let fallback = self
                .effects
                .get(&id)
                .and_then(|declare| declare.body.as_ref()?.fallback);
            if let Some(fallback) = fallback
                && reached.insert(fallback)
            {
                next.push(fallback);
            }
        }
        let unreached: Vec<EffectId> = self.references.difference(&reached).copied().collect();
        for id in unreached {
            self.references.remove(&id);
            self.effects.remove(&id);
        }
    }

    fn fallback_held(&self, declare: &DeclareEffect) -> bool {
        declare
            .body
            .as_ref()
            .and_then(|body| body.fallback)
            .is_none_or(|fallback| self.effects.contains_key(&fallback))
    }
}

impl DeclaredEffects for EffectSet {
    fn declares(&self, id: EffectId) -> bool {
        self.effects.contains_key(&id) && !self.references.contains(&id)
    }
}

impl DeclaredEffectSet for EffectSet {
    fn effect(&self, id: EffectId) -> Option<&DeclareEffect> {
        self.effects
            .get(&id)
            .filter(|_| !self.references.contains(&id))
            .map(Arc::as_ref)
    }

    fn standing_for(&self, effect: Effect) -> Option<&DeclareEffect> {
        self.chosen()
            .find(|declare| declare.default_package && declare.stands_for == Some(effect))
    }
}

/// The refusal of the effect `id` declared at `index`, for `reason`.
fn refusal(
    index: u32,
    id: EffectId,
    reason: DeclarationRefusal,
    detail: String,
) -> RefusedDeclaration {
    RefusedDeclaration {
        kind: DeclarationKind::Effect,
        index,
        detail,
        reason: Some(reason),
        image: Vec::new(),
        slot: None,
        declared_id: Some(id.0),
        shader: Vec::new(),
    }
}

#[cfg(test)]
pub(crate) mod tests;
