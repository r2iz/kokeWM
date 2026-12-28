// SPDX-License-Identifier: GPL-3.0-or-later
//! The policy's decoration slots as kokeWM lays them out (m6-plan 3.31, 4.3a the slot and the
//! rebuild; ADR-031 decisions 7, 32): in their declared order, each as a `koke-ui` tree with
//! what asks for its windows' rebuilds, the windows' diffs from them, and the slot a window
//! takes.
//!
//! | Rule | |
//! |---|---|
//! | the slot of a window | the first in order whose `match` holds of it (none: every window); none holds: none (kokeWM's own decoration) |
//! | a window's tree | its diff's, if it has one, else its slot's |
//! | a sync | slots and diffs follow the declarations; an unchanged slot or diff keeps its tree (shared); a new revision is a redeclaration, a new tree of the same revision a patch |
//! | windows with a diff | at most [`MAX_DIFF_WINDOWS`] (m6-plan 4.11); a window past them stays on its slot's tree (warned once, counted) |
//! | the names a diff goes by (`window_tree`) | those the batch that made it says, made as it was or not; a diff no window's patch made keeps its own; any, of a diff that came otherwise. None of a diff made for a slot that reads none for a rebuild |
//! | a tree koke-ui refuses | its slot or diff is left out (warned; the policy's checks make it unreachable) |
//! | a backdrop's `under_client` on a node other than the root | dropped (`convert`); warned when its tree is made, not at each sync that keeps it (J-4480) |

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use koke_policy::contract::ui::{UiDecoration, UiRebuildInputs};
use koke_policy::contract::{PolicyWindowId, UiSlotId, WindowMatch, WindowRole};
use koke_policy::ui::UiDeclarations;
use koke_ui::{Atom, Decoration, Tree, TreeError};

use super::convert;
use super::revision::{HeldTree, drop_off_loop};
use super::window_tree::WindowTree;
use crate::capture::{Names, SharedNames};

/// The most windows that draw a diff of their own (m6-plan 4.11, the rebuild's row).
pub(crate) const MAX_DIFF_WINDOWS: usize = 1024;

/// What asks for a window's rebuild (a slot's `rebuild_on`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RebuildInputs {
    /// The atoms whose values a notice carries.
    pub(crate) atoms: Vec<Atom>,
    /// The title.
    pub(crate) title: bool,
    /// The app id.
    pub(crate) app_id: bool,
}

impl RebuildInputs {
    /// Whether nothing asks for a rebuild.
    pub(crate) fn is_empty(&self) -> bool {
        self.atoms.is_empty() && !self.reads_names()
    }

    /// Whether a window's names ask for one: what the policy makes for it may hold them.
    pub(crate) fn reads_names(&self) -> bool {
        self.title || self.app_id
    }

    fn of(inputs: Option<&UiRebuildInputs>) -> Self {
        inputs.map_or_else(Self::default, |i| Self {
            atoms: i.atoms.iter().map(convert::atom).collect(),
            title: i.title,
            app_id: i.app_id,
        })
    }
}

/// One declared decoration slot.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// Its id.
    pub(crate) id: UiSlotId,
    /// The host's revision of its declaration.
    pub(crate) revision: u32,
    /// Its tree.
    pub(crate) tree: WindowTree,
    /// What asks for its windows' rebuilds.
    pub(crate) rebuild: RebuildInputs,
    window_match: Option<WindowMatch>,
}

/// What a slot's `match` reads of a window.
#[derive(Copy, Clone, Debug)]
pub(crate) struct WindowKind<'a> {
    /// Its app id.
    pub(crate) app_id: &'a str,
    /// It has a parent.
    pub(crate) dialog: bool,
}

/// What a [`Places::sync`] changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Synced {
    /// Slots declared anew (a new revision, or a new slot).
    pub(crate) redeclared: Vec<UiSlotId>,
    /// Slots of the same revision with another tree (a slot's patch) or other rebuild inputs.
    pub(crate) patched: Vec<UiSlotId>,
    /// Slots forgotten.
    pub(crate) gone: Vec<UiSlotId>,
    /// Whether the slots' order or matches may choose otherwise for some window.
    pub(crate) reordered: bool,
    /// The windows whose diff of a slot came, changed, went or goes by other names.
    pub(crate) diffs: Vec<(UiSlotId, PolicyWindowId)>,
    /// Trees koke-ui refused (left out).
    pub(crate) refused: Vec<(UiSlotId, TreeError)>,
}

impl Synced {
    /// Whether nothing changed.
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The names of the windows' diffs a batch made.
pub(crate) type DiffNames = BTreeMap<(UiSlotId, PolicyWindowId), SharedNames>;

/// The slots in order and the windows' diffs (the table of
/// [`self`](crate::app::ui::places)).
#[derive(Clone, Debug)]
pub(crate) struct Places {
    slots: Vec<Place>,
    diffs: BTreeMap<(UiSlotId, PolicyWindowId), WindowTree>,
    diff_cap: usize,
    over_cap: u64,
    warned: bool,
}

impl Default for Places {
    fn default() -> Self {
        Self::with_diff_cap(MAX_DIFF_WINDOWS)
    }
}

impl Places {
    /// No slot, and at most `cap` windows with a diff.
    pub(crate) fn with_diff_cap(cap: usize) -> Self {
        Self {
            slots: Vec::new(),
            diffs: BTreeMap::new(),
            diff_cap: cap,
            over_cap: 0,
            warned: false,
        }
    }

    /// Follows `declared`, which take the place of the last ones: a diff that differs was made
    /// under names nothing tells of.
    pub(crate) fn sync(&mut self, declared: &UiDeclarations) -> Synced {
        self.follow(declared, None)
    }

    /// Follows `declared`, the last ones after a batch that made the diffs of `made`.
    pub(crate) fn sync_batch(&mut self, declared: &UiDeclarations, made: &DiffNames) -> Synced {
        self.follow(declared, Some(made))
    }

    fn follow(&mut self, declared: &UiDeclarations, made_by: Option<&DiffNames>) -> Synced {
        let mut synced = Synced::default();
        let mut slots = Vec::new();
        for (id, revision, decoration) in declared.slots() {
            let old = self.slots.iter().find(|p| p.id == id);
            let made = convert::decoration(decoration);
            let rebuild = RebuildInputs::of(decoration.rebuild_on.as_ref());
            let tree = match old {
                Some(old) if old.revision == revision && *old.tree.decoration() == made => {
                    drop_off_loop(made);
                    if old.rebuild != rebuild {
                        synced.patched.push(id);
                    }
                    old.tree.clone()
                }
                _ => match Tree::new(warned_made(made, decoration)) {
                    Ok(tree) => {
                        match old {
                            Some(old) if old.revision == revision => synced.patched.push(id),
                            _ => synced.redeclared.push(id),
                        }
                        WindowTree::of_every_window(HeldTree::new(Arc::new(tree)))
                    }
                    Err(why) => {
                        tracing::warn!(?id, %why, "kokeWM cannot lay out a declared slot");
                        synced.refused.push((id, why));
                        continue;
                    }
                },
            };
            slots.push(Place {
                id,
                revision,
                tree,
                rebuild,
                window_match: decoration.window_match.clone(),
            });
        }
        synced.gone = self
            .slots
            .iter()
            .filter(|old| !slots.iter().any(|p| p.id == old.id))
            .map(|old| old.id)
            .collect();
        let order = |slots: &[Place]| -> Vec<(UiSlotId, Option<WindowMatch>)> {
            slots
                .iter()
                .map(|p| (p.id, p.window_match.clone()))
                .collect()
        };
        synced.reordered = order(&self.slots) != order(&slots);
        self.slots = slots;
        self.sync_diffs(declared, made_by, &mut synced);
        synced
    }

    fn sync_diffs(
        &mut self,
        declared: &UiDeclarations,
        made_by: Option<&DiffNames>,
        synced: &mut Synced,
    ) {
        let read_names: BTreeSet<UiSlotId> = (self.slots.iter())
            .filter(|p| p.rebuild.reads_names())
            .map(|p| p.id)
            .collect();
        let mut diffs = BTreeMap::new();
        let mut windows: BTreeSet<PolicyWindowId> = BTreeSet::new();
        // The windows that had a diff keep their place under the cap before new ones.
        let mut wanted: Vec<(UiSlotId, PolicyWindowId)> = self
            .slots
            .iter()
            .flat_map(|p| declared.diffs_of(p.id).map(move |w| (p.id, w)))
            .collect();
        wanted.sort_by_key(|key| !self.diffs.contains_key(key));
        for (slot, window) in wanted {
            if !windows.contains(&window) && windows.len() >= self.diff_cap {
                self.over_cap += 1;
                if !std::mem::replace(&mut self.warned, true) {
                    tracing::warn!(
                        cap = self.diff_cap,
                        "the most windows draw a diff of their own: more stay on their slots' \
                         trees"
                    );
                }
                continue;
            }
            let Some(instance) = declared.instance(slot, window) else {
                continue;
            };
            let made = convert::decoration(instance);
            let old = self.diffs.get(&(slot, window));
            let same = old.filter(|old| *old.decoration() == made);
            let made_now = made_by.and_then(|made_by| made_by.get(&(slot, window)));
            // A diff none of the batch's patches made is the one of before, on its slot's tree.
            let kept = same.or(old.filter(|_| made_by.is_some() && made_now.is_none()));
            let under = match (made_now, kept) {
                (Some(under), _) if read_names.contains(&slot) => Arc::clone(under),
                (_, Some(kept)) => Arc::clone(kept.under()),
                (None, None) if read_names.contains(&slot) => [Arc::new(Names::lost())].into(),
                _ => Arc::default(),
            };
            let tree = match same {
                Some(old) => {
                    drop_off_loop(made);
                    HeldTree::clone(old)
                }
                None => match Tree::new(warned_made(made, instance)) {
                    Ok(tree) => HeldTree::new(Arc::new(tree)),
                    Err(why) => {
                        tracing::warn!(?slot, %why, "kokeWM cannot lay out a window's diff");
                        synced.refused.push((slot, why));
                        continue;
                    }
                },
            };
            windows.insert(window);
            diffs.insert((slot, window), WindowTree::made_under(tree, under));
        }
        for (key, tree) in &diffs {
            if self.diffs.get(key).is_none_or(|old| {
                !Arc::ptr_eq(old.arc(), tree.arc()) || old.under() != tree.under()
            }) {
                synced.diffs.push(*key);
            }
        }
        for key in self.diffs.keys() {
            if !diffs.contains_key(key) {
                synced.diffs.push(*key);
            }
        }
        synced.diffs.sort();
        self.diffs = diffs;
    }

    /// The host made `window`'s diff of `slot` once more as it was, `under` these names; whether
    /// it goes by others now.
    pub(crate) fn made_again(
        &mut self,
        slot: UiSlotId,
        window: PolicyWindowId,
        under: &SharedNames,
    ) -> bool {
        if !self.get(slot).is_some_and(|p| p.rebuild.reads_names()) {
            return false;
        }
        match self.diffs.get_mut(&(slot, window)) {
            Some(diff) if diff.under() != under => {
                *diff = WindowTree::made_under(HeldTree::clone(diff), Arc::clone(under));
                true
            }
            _ => false,
        }
    }

    /// The slot `window` takes: the first whose match holds.
    pub(crate) fn choose(&self, window: &WindowKind<'_>) -> Option<&Place> {
        let role = if window.dialog {
            WindowRole::Dialog
        } else {
            WindowRole::Normal
        };
        self.slots.iter().find(|p| {
            p.window_match.as_ref().is_none_or(|m| {
                (m.app_id.is_empty() || m.app_id == window.app_id)
                    && (m.roles.is_empty() || m.roles.contains(&role))
            })
        })
    }

    /// The slot of `id`.
    pub(crate) fn get(&self, id: UiSlotId) -> Option<&Place> {
        self.slots.iter().find(|p| p.id == id)
    }

    /// The tree `window` draws of `slot`: its diff's, else the slot's.
    pub(crate) fn tree(&self, slot: UiSlotId, window: PolicyWindowId) -> Option<&WindowTree> {
        self.diff(slot, window)
            .or_else(|| self.get(slot).map(|p| &p.tree))
    }

    /// The diff `window` draws of `slot`, if it has one.
    pub(crate) fn diff(&self, slot: UiSlotId, window: PolicyWindowId) -> Option<&WindowTree> {
        self.diffs.get(&(slot, window))
    }

    /// How many times a window's diff was left out for the cap.
    pub(crate) fn over_cap(&self) -> u64 {
        self.over_cap
    }
}

/// `made`, the tree of `declared`, warned if `declared` says `under_client` where only the
/// root may (J-4480): once a tree made, not at each sync that keeps it.
fn warned_made(made: Decoration, declared: &UiDecoration) -> Decoration {
    if convert::under_client_off_root(declared) {
        tracing::warn!(
            "a decoration's backdrop says under_client on a node other than its root: dropped"
        );
    }
    made
}

#[cfg(test)]
mod tests;
