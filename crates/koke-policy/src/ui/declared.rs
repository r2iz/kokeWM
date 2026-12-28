// SPDX-License-Identifier: GPL-3.0-or-later
//! The slots the policy declared and the windows' diffs from them, and what a batch's UI
//! commands make of them (the table of [`super`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use super::check::{self, CheckedDecoration};
use super::limits::{BUDGET, MAX_SLOTS, UiCounts};
use super::patch::{self, Target};
use super::{InvalidUi, KnownImages, ToldNotices, UiChange, UiRefusal};
use crate::contract::ui::{UiDecoration, UiOp, UiSlotKind};
use crate::contract::{PolicyWindowId, RefusedDeclaration, UiDeclare, UiPatch, UiSlotId, World};

/// The UI the policy declared: its slots in their order, and the windows' diffs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiDeclarations {
    slots: Vec<Slot>,
    windows: BTreeMap<(UiSlotId, PolicyWindowId), WindowDiff>,
}

#[derive(Clone, Debug, PartialEq)]
struct Slot {
    id: UiSlotId,
    revision: u32,
    /// Shared with what is taken of it (the last good copy's sets), and with the next
    /// declarations while no batch changes it.
    decoration: Arc<UiDecoration>,
    counts: UiCounts,
    /// The keys of the images `decoration` names, as its check found them.
    images: Vec<Vec<u8>>,
}

/// A window's diff from its slot's tree, and the tree it makes.
#[derive(Clone, Debug, PartialEq)]
struct WindowDiff {
    ops: Vec<UiOp>,
    instance: UiDecoration,
}

/// A window's patch kokeWM dropped without refusing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DroppedPatch {
    /// The place in the batch of the patch dropped, or of the slot's patch after which a
    /// window's diff no longer applies.
    pub index: u32,
    /// The slot.
    pub slot: UiSlotId,
    /// The window.
    pub window: PolicyWindowId,
    /// Why.
    pub why: DroppedWhy,
}

/// Why kokeWM dropped a window's patch.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DroppedWhy {
    /// The slot is not declared, or declared with another revision.
    Stale,
    /// The window is not in the world.
    UnknownWindow,
    /// It answers a notice told before the last one whose answer the window took.
    Superseded,
    /// A slot's patch changed the tree and the window's diff no longer applies to it.
    NoLongerApplies,
}

/// A window's patch that answers a notice (its `rebuild_id`, of the slot's revision).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct RebuildAnswer {
    /// The slot.
    pub slot: UiSlotId,
    /// The window.
    pub window: PolicyWindowId,
    /// The notice it answers.
    pub rebuild_id: u32,
    /// Whether kokeWM applied it (else the window keeps what it had).
    pub applied: bool,
}

/// A window's patch kokeWM applied: the window's diff is of it until the next one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PatchedWindow {
    /// The slot.
    pub slot: UiSlotId,
    /// The window.
    pub window: PolicyWindowId,
    /// The notice it answers; `None`: the policy made it on its own.
    pub rebuild_id: Option<u32>,
}

/// What a batch's UI commands make of the declarations.
#[derive(Clone, Debug, PartialEq)]
pub struct UiApplied {
    /// The declarations after the batch.
    pub declarations: UiDeclarations,
    /// The commands refused, by their place in the batch, as kokeWM tells the policy of
    /// them.
    pub refused: Vec<RefusedDeclaration>,
    /// The windows' patches dropped.
    pub dropped: Vec<DroppedPatch>,
    /// The windows' patches that answer notices.
    pub answers: Vec<RebuildAnswer>,
    /// The windows' patches applied, in their order, one that changed nothing too.
    pub patched: Vec<PatchedWindow>,
}

/// What one batch did so far.
#[derive(Default)]
struct Report {
    refused: Vec<RefusedDeclaration>,
    dropped: Vec<DroppedPatch>,
    answers: Vec<RebuildAnswer>,
    patched: Vec<PatchedWindow>,
    /// The place of the last notice whose answer the batch applied ([`ToldNotices`]).
    answered: BTreeMap<(UiSlotId, PolicyWindowId), u64>,
    /// The commands applied, by their place and slot.
    taken: Vec<(u32, UiSlotId)>,
}

impl UiDeclarations {
    /// The slots, in their order: each one's id, revision and decoration.
    pub fn slots(&self) -> impl Iterator<Item = (UiSlotId, u32, &UiDecoration)> {
        self.slots
            .iter()
            .map(|s| (s.id, s.revision, &*s.decoration))
    }

    /// [`Self::slots`], each tree shared: a batch leaves the tree of a slot it does not
    /// declare or patch the same `Arc` (what took it is told it is the same by
    /// [`Arc::ptr_eq`]), and gives one it changes a new one.
    pub fn shared_slots(&self) -> impl Iterator<Item = (UiSlotId, u32, &Arc<UiDecoration>)> {
        self.slots.iter().map(|s| (s.id, s.revision, &s.decoration))
    }

    /// The tree `window` draws of `slot`: the slot's, with the window's diff if it has one.
    pub fn instance(&self, slot: UiSlotId, window: PolicyWindowId) -> Option<&UiDecoration> {
        let declared = self.slots.iter().find(|s| s.id == slot)?;
        Some(
            self.windows
                .get(&(slot, window))
                .map_or(&*declared.decoration, |diff| &diff.instance),
        )
    }

    /// The keys of the images `slot`'s tree names (empty for a slot not declared), each as
    /// often as it is named, in the order its check finds them.
    pub fn images_of(&self, slot: UiSlotId) -> &[Vec<u8>] {
        self.slots
            .iter()
            .find(|s| s.id == slot)
            .map_or(&[], |s| s.images.as_slice())
    }

    /// The windows that have a diff from `slot`.
    pub fn diffs_of(&self, slot: UiSlotId) -> impl Iterator<Item = PolicyWindowId> + '_ {
        self.windows
            .keys()
            .filter(move |(s, _)| *s == slot)
            .map(|(_, w)| *w)
    }

    /// How much of each kind the slots hold, against [`BUDGET`].
    pub fn counts(&self) -> UiCounts {
        self.slots
            .iter()
            .fold(UiCounts::default(), |all, slot| UiCounts {
                nodes: all.nodes + slot.counts.nodes,
                text: all.text + slot.counts.text,
                tracks: all.tracks + slot.counts.tracks,
                segments: all.segments + slot.counts.segments,
                cases: all.cases + slot.counts.cases,
                bindings: all.bindings + slot.counts.bindings,
                aero_nodes: all.aero_nodes + slot.counts.aero_nodes,
            })
    }

    /// The declarations without `window`'s diffs (it unmapped).
    pub fn without_window(&self, window: PolicyWindowId) -> Self {
        let mut out = self.clone();
        out.forget_window(window);
        out
    }

    /// Forgets `window`'s diffs (it unmapped).
    pub fn forget_window(&mut self, window: PolicyWindowId) {
        self.windows.retain(|(_, w), _| *w != window);
    }

    /// What `changes`, a batch's UI commands in its order, make of these declarations, with
    /// `world` as kokeWM shows it, the images `images` holds and the notices `notices` told.
    pub fn apply(
        &self,
        changes: &[UiChange],
        world: &World,
        images: &impl KnownImages,
        notices: &impl ToldNotices,
    ) -> UiApplied {
        let mut next = self.clone();
        let mut report = Report::default();
        for change in changes {
            match change {
                UiChange::Reset => {
                    next.slots.clear();
                    next.windows.clear();
                }
                UiChange::Declare { index, declare } => {
                    let slot = declare.slot;
                    match next.declare(UiDeclare::clone(declare), images) {
                        Ok(()) => report.taken.push((*index, slot)),
                        Err(why) => report.refused.push(why.told(*index, slot)),
                    }
                }
                UiChange::Patch { index, patch } => match patch.window {
                    None => {
                        let slot = patch.slot;
                        match next.patch_slot(*index, patch.clone(), images, &mut report.dropped) {
                            Ok(()) => report.taken.push((*index, slot)),
                            Err(why) => report.refused.push(why.told(*index, slot)),
                        }
                    }
                    Some(window) => {
                        let patch = patch.clone();
                        let known = (world, images, notices);
                        next.patch_window(*index, patch, window, known, &mut report)
                    }
                },
            }
        }
        report.refused.sort_by_key(|r| r.index);
        match over_budget(&next.counts()) {
            None => UiApplied {
                declarations: next,
                refused: report.refused,
                dropped: report.dropped,
                answers: report.answers,
                patched: report.patched,
            },
            Some(what) => {
                let mut refused = report.refused;
                refused.extend(
                    report
                        .taken
                        .iter()
                        .map(|&(index, slot)| UiRefusal::Budget(what).told(index, slot)),
                );
                refused.sort_by_key(|r| r.index);
                // A reset is never refused: the batch keeps it, and only its UI commands go.
                let kept = if changes.contains(&UiChange::Reset) {
                    Self::default()
                } else {
                    self.clone()
                };
                UiApplied {
                    declarations: kept,
                    refused,
                    dropped: report
                        .dropped
                        .into_iter()
                        .filter(|d| d.why != DroppedWhy::NoLongerApplies)
                        .collect(),
                    answers: report
                        .answers
                        .into_iter()
                        .map(|answer| RebuildAnswer {
                            applied: false,
                            ..answer
                        })
                        .collect(),
                    patched: Vec::new(),
                }
            }
        }
    }

    fn declare(&mut self, declare: UiDeclare, images: &impl KnownImages) -> Result<(), UiRefusal> {
        let UiDeclare {
            slot,
            kind,
            revision,
        } = declare;
        if revision == 0 {
            return Err(InvalidUi::ZeroRevision.into());
        }
        let at = self.slots.iter().position(|s| s.id == slot);
        let Some(UiSlotKind::Decoration(decoration)) = kind else {
            if let Some(at) = at {
                self.slots.remove(at);
            }
            self.windows.retain(|(s, _), _| *s != slot);
            return Ok(());
        };
        let checked = checked(decoration, images)?;
        if checked.decoration.default_package
            && self
                .slots
                .iter()
                .any(|s| s.id != slot && s.decoration.default_package)
        {
            return Err(InvalidUi::TwoDefaultPackages.into());
        }
        let declared = Slot {
            id: slot,
            revision,
            decoration: Arc::new(checked.decoration),
            counts: checked.counts,
            images: checked.images,
        };
        match at {
            Some(at) => self.slots[at] = declared,
            None if self.slots.len() >= MAX_SLOTS => return Err(InvalidUi::TooManySlots.into()),
            None => self.slots.push(declared),
        }
        self.windows.retain(|(s, _), _| *s != slot);
        Ok(())
    }

    fn patch_slot(
        &mut self,
        index: u32,
        patch: UiPatch,
        images: &impl KnownImages,
        dropped: &mut Vec<DroppedPatch>,
    ) -> Result<(), UiRefusal> {
        let slot = patch.slot;
        let Some(declared) = self
            .slots
            .iter_mut()
            .find(|s| s.id == slot && s.revision == patch.revision)
        else {
            return Err(UiRefusal::Stale(slot));
        };
        let tree = patch::apply(&declared.decoration, &patch.ops, Target::Slot)?;
        let checked = checked(tree, images)?;
        declared.decoration = Arc::new(checked.decoration);
        declared.counts = checked.counts;
        declared.images = checked.images;
        let tree = &declared.decoration;
        self.windows.retain(|&(s, window), diff| {
            if s != slot {
                return true;
            }
            match window_tree(tree, &diff.ops, images) {
                Ok(instance) => {
                    diff.instance = instance;
                    true
                }
                Err(_) => {
                    dropped.push(DroppedPatch {
                        index,
                        slot,
                        window,
                        why: DroppedWhy::NoLongerApplies,
                    });
                    false
                }
            }
        });
        Ok(())
    }

    fn patch_window(
        &mut self,
        index: u32,
        patch: UiPatch,
        window: PolicyWindowId,
        (world, images, notices): (&World, &impl KnownImages, &impl ToldNotices),
        report: &mut Report,
    ) {
        let UiPatch {
            slot,
            ops,
            revision,
            rebuild_id,
            ..
        } = patch;
        let dropped = |why| DroppedPatch {
            index,
            slot,
            window,
            why,
        };
        let Some(declared) = self
            .slots
            .iter()
            .find(|s| s.id == slot && s.revision == revision)
        else {
            report.dropped.push(dropped(DroppedWhy::Stale));
            return;
        };
        if !world.windows.iter().any(|w| w.id == window) {
            report.dropped.push(dropped(DroppedWhy::UnknownWindow));
            return;
        }
        let key = (slot, window);
        let place = rebuild_id.and_then(|id| notices.place_of(slot, window, id));
        let answered = report.answered.get(&key).copied();
        let answered = answered.or_else(|| notices.answered(slot, window));
        // A notice kokeWM knows of no more was told before the ones it does.
        let superseded = rebuild_id.is_some() && place < answered;
        let applied = if superseded {
            report.dropped.push(dropped(DroppedWhy::Superseded));
            false
        } else {
            match window_tree(&declared.decoration, &ops, images) {
                Ok(instance) => {
                    if ops.is_empty() {
                        self.windows.remove(&key);
                    } else {
                        self.windows.insert(key, WindowDiff { ops, instance });
                    }
                    report.taken.push((index, slot));
                    report.patched.push(PatchedWindow {
                        slot,
                        window,
                        rebuild_id,
                    });
                    if let Some(place) = place {
                        report.answered.insert(key, place);
                    }
                    true
                }
                Err(why) => {
                    report.refused.push(why.told(index, slot));
                    false
                }
            }
        };
        if let Some(rebuild_id) = rebuild_id {
            report.answers.push(RebuildAnswer {
                slot,
                window,
                rebuild_id,
                applied,
            });
        }
    }
}

/// `decoration` checked, with every image it names held.
fn checked(
    decoration: UiDecoration,
    images: &impl KnownImages,
) -> Result<CheckedDecoration, UiRefusal> {
    let checked = check::decoration(decoration)?;
    if let Some(key) = checked.images.iter().find(|key| !images.knows(key)) {
        return Err(UiRefusal::UnknownImage(key.clone()));
    }
    Ok(checked)
}

/// The tree of a window's diff `ops` from its slot's `tree`.
fn window_tree(
    tree: &UiDecoration,
    ops: &[UiOp],
    images: &impl KnownImages,
) -> Result<UiDecoration, UiRefusal> {
    let tree = patch::apply(tree, ops, Target::Window)?;
    Ok(checked(tree, images)?.decoration)
}

/// The first of kokeWM's whole budget that `counts` is past.
fn over_budget(counts: &UiCounts) -> Option<&'static str> {
    [
        (counts.nodes, BUDGET.nodes, "nodes"),
        (counts.text, BUDGET.text, "text"),
        (counts.tracks, BUDGET.tracks, "tracks"),
        (counts.segments, BUDGET.segments, "segments"),
        (counts.cases, BUDGET.cases, "cases"),
        (counts.bindings, BUDGET.bindings, "bindings"),
        (
            counts.aero_nodes,
            BUDGET.aero_nodes,
            "nodes with rich paint",
        ),
    ]
    .into_iter()
    .find(|(count, most, _)| count > most)
    .map(|(_, _, what)| what)
}
