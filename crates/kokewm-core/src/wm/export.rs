// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows as kokeWM shows them to other programs (m3-plan 3.12, ADR-010 decision 16,
//! ADR-030 decisions 6–8): one list of the mapped toplevels, each under an [`ExportId`] that
//! is never used again, and the changes from one list to the next. ext-foreign-toplevel-list,
//! Shell.Introspect, `kokectl debug toplevels`, the capture of a toplevel and (later)
//! wlr-foreign-toplevel and the IPC events all read this list, so that they agree on the ids
//! and on how long a toplevel lives.
//!
//! A toplevel lives here from its window's mapping to its unmapping: a window that maps
//! again is a new toplevel with a new id (as ext-foreign-toplevel-list's identifier asks).
//! Windows minimized or hidden by their group or the policy stay listed.

use std::collections::{BTreeMap, BTreeSet};

use super::ops::WindowMode;
use super::{Snapshot, WindowId};
use crate::input::OutputId;

/// Identifies one toplevel (one mapping of a window) to other programs. An [`Export`] never
/// hands out the same id twice.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ExportId(u64);

impl ExportId {
    /// The id as a number.
    pub(crate) fn get(self) -> u64 {
        self.0
    }

    /// Id `n`, for the tests of what reads the list.
    #[cfg(test)]
    pub(crate) const fn for_tests(n: u64) -> Self {
        Self(n)
    }
}

/// What other programs are told of a toplevel's state.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ToplevelState {
    /// It has the policy's window focus (wlr-foreign-toplevel's `activated`).
    pub(crate) focused: bool,
    pub(crate) minimized: bool,
    pub(crate) maximized: bool,
    pub(crate) fullscreen: bool,
    /// Hidden by the policy: not a minimize.
    pub(crate) hidden_by_policy: bool,
}

/// Where a window is, as the app knows it: what [`Export::update`] makes a toplevel's
/// outputs of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowOutputs {
    /// Its primary output: the one it was on when it was last placed or shown, kept while
    /// it is hidden.
    pub(crate) primary: Option<OutputId>,
    /// The outputs it is drawn on (those its surfaces entered): none while it is minimized
    /// or hidden by its group or the policy.
    pub(crate) drawn_on: BTreeSet<OutputId>,
}

impl WindowOutputs {
    /// The outputs a taskbar shows the window on (m6-plan 3 の 6): the ones it is drawn
    /// on, so that a window dragged across an edge is on both; else (hidden, or drawn on no
    /// output) its primary output alone, the one it belongs to, so that a minimized window
    /// stays on the taskbar it can be restored from.
    fn shell_outputs(&self) -> BTreeSet<OutputId> {
        if self.drawn_on.is_empty() {
            self.primary.into_iter().collect()
        } else {
            self.drawn_on.clone()
        }
    }
}

/// One toplevel as other programs see it. Its `Debug` form names no title (m3-plan 3.51).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ToplevelInfo {
    pub(crate) id: ExportId,
    pub(crate) title: String,
    pub(crate) app_id: String,
    pub(crate) state: ToplevelState,
    /// The toplevel it is a dialog of, while that one is listed.
    pub(crate) parent: Option<ExportId>,
    /// Its primary output, if it is on one: what ext-foreign-toplevel-list's and
    /// Introspect's readers take as its output.
    pub(crate) output: Option<OutputId>,
    /// The outputs a taskbar shows it on (wlr-foreign-toplevel's `output_enter`).
    pub(crate) shell_outputs: BTreeSet<OutputId>,
}

impl std::fmt::Debug for ToplevelInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToplevelInfo")
            .field("id", &self.id)
            .field("title", &format_args!("<{} bytes>", self.title.len()))
            .field("app_id", &self.app_id)
            .field("state", &self.state)
            .field("parent", &self.parent)
            .field("output", &self.output)
            .field("shell_outputs", &self.shell_outputs)
            .finish()
    }
}

/// How a list of toplevels changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ToplevelChange {
    Added(ToplevelInfo),
    /// Something of it changed; this is what it is now.
    Changed(ToplevelInfo),
    Removed(ExportId),
}

/// The changes from `prev` to `now` (each a list by id, as [`Export::list`] gives it): the
/// removals first (in `prev`'s order), then the additions, then the changes (in `now`'s
/// order). An addition comes after the addition of its parent, so no change names a parent
/// it has not been told of: a client that comes later is told `diff(&[], list)`.
pub(crate) fn diff(prev: &[ToplevelInfo], now: &[ToplevelInfo]) -> Vec<ToplevelChange> {
    let before: BTreeMap<ExportId, &ToplevelInfo> = prev.iter().map(|t| (t.id, t)).collect();
    let after: BTreeSet<ExportId> = now.iter().map(|t| t.id).collect();
    let removed = prev
        .iter()
        .filter(|t| !after.contains(&t.id))
        .map(|t| ToplevelChange::Removed(t.id));
    let added = parents_first(now.iter().filter(|t| !before.contains_key(&t.id)).collect());
    let changed = now
        .iter()
        .filter(|t| before.get(&t.id).is_some_and(|&was| was != *t));
    removed
        .chain(added.into_iter().cloned().map(ToplevelChange::Added))
        .chain(changed.cloned().map(ToplevelChange::Changed))
        .collect()
}

/// `added` in its order, but for each one after its parent when that is added too (and its
/// parent's parent, and so on): a loop of parents is cut where it closes.
fn parents_first(added: Vec<&ToplevelInfo>) -> Vec<&ToplevelInfo> {
    let by_id: BTreeMap<ExportId, &ToplevelInfo> = added.iter().map(|t| (t.id, *t)).collect();
    let mut placed = BTreeSet::new();
    let mut order = Vec::with_capacity(added.len());
    for &toplevel in &added {
        let mut ancestry: Vec<&ToplevelInfo> = Vec::new();
        let mut next = Some(toplevel);
        while let Some(each) = next {
            if placed.contains(&each.id) || ancestry.iter().any(|t| t.id == each.id) {
                break;
            }
            ancestry.push(each);
            next = each.parent.and_then(|parent| by_id.get(&parent).copied());
        }
        for each in ancestry.into_iter().rev() {
            placed.insert(each.id);
            order.push(each);
        }
    }
    order
}

/// The toplevel list, kept up to date with the window manager's snapshots.
#[derive(Debug, Default)]
pub(crate) struct Export {
    /// The last id handed out (0: none yet).
    last: u64,
    /// The id of each listed window.
    ids: BTreeMap<WindowId, ExportId>,
    /// By id.
    list: Vec<ToplevelInfo>,
}

impl Export {
    /// Brings the list up to `world` (the window manager's snapshot), where `outputs_of`
    /// says where a window is, and returns how it changed.
    pub(crate) fn update(
        &mut self,
        world: &Snapshot,
        outputs_of: impl Fn(WindowId) -> WindowOutputs,
    ) -> Vec<ToplevelChange> {
        self.ids
            .retain(|window, _| world.windows.iter().any(|w| w.id == *window));
        for w in &world.windows {
            self.ids.entry(w.id).or_insert_with(|| {
                self.last = self.last.checked_add(1).expect("fewer than 2^64 mappings");
                ExportId(self.last)
            });
        }
        let mut list: Vec<ToplevelInfo> = world
            .windows
            .iter()
            .map(|w| {
                let at = outputs_of(w.id);
                ToplevelInfo {
                    id: self.ids[&w.id],
                    title: w.facts.title.clone(),
                    app_id: w.facts.app_id.clone(),
                    state: ToplevelState {
                        focused: world.focus == Some(w.id),
                        minimized: w.minimized,
                        maximized: w.mode == WindowMode::Maximized,
                        fullscreen: w.mode == WindowMode::Fullscreen,
                        hidden_by_policy: w.hidden,
                    },
                    parent: w
                        .facts
                        .parent
                        .and_then(|parent| self.ids.get(&parent).copied()),
                    output: at.primary,
                    shell_outputs: at.shell_outputs(),
                }
            })
            .collect();
        list.sort_by_key(|t| t.id);
        let changes = diff(&self.list, &list);
        self.list = list;
        changes
    }

    /// The toplevels, by id.
    pub(crate) fn list(&self) -> &[ToplevelInfo] {
        &self.list
    }

    /// The window of toplevel `id`, or `None` once it unmapped.
    pub(crate) fn window(&self, id: ExportId) -> Option<WindowId> {
        self.ids
            .iter()
            .find(|&(_, &listed)| listed == id)
            .map(|(&window, _)| window)
    }

    /// The id of window `window`, while it is mapped.
    pub(crate) fn id_of(&self, window: WindowId) -> Option<ExportId> {
        self.ids.get(&window).copied()
    }
}

#[cfg(test)]
mod tests;
