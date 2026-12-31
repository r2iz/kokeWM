// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows kokeWM manages and what the window manager knows of them (m2-plan 3.10,
//! 3.12, 3.13, 3.15): where each is, whether it is mapped, minimized or hidden by the
//! policy, the order they are drawn in ([`Stack`]), the policy's window focus ([`Focus`])
//! and the policy's tag of each (kept for the window's life, whichever policy decides). It
//! changes only through the calls below and [`WmOp`]s, and tells what it knows as a
//! [`Snapshot`], in kokeWM's own terms (the policy contract is converted in
//! `app::policy::bridge`).
//!
//! The policy's workspace groups are kept here too ([`Groups`]): each window's group, the
//! group each output shows, and the outputs. A window is shown when it is mapped, neither
//! minimized nor hidden by the policy, and its group does not hide it ([`Groups::hides`]);
//! a window the user drags is never hidden by its group, so that it does not vanish on its
//! way to another output, nor is one a drop is bringing to an output ([`Arrivals`]) while
//! it is still elsewhere and that output still shows the group it arrives in: its focus
//! stays with it through the drop ([`Self::drop_onto`]).
//!
//! A window kokeWM moved off a monitor that went keeps where it was there ([`Home`]) until
//! it is placed onto that monitor again or onto another output than the one it is on (the
//! user took it elsewhere), or goes: moves, snaps, size modes, groups and kokeWM's own moves
//! on the output it is on keep it ([`Self::apply`]).
//!
//! Which outputs a window can be on is its [`Desk`], not its place: a place, a size or a
//! virtual output that comes takes no window onto another desk; only [`WmOp::PlaceOn`] does,
//! and the end of its virtual output ([`Self::rehome`]).
//!
//! What always holds (`verify_invariants`): no window is on the desk of a virtual output that
//! is gone; the focus is a mapped, shown window or none,
//! or the focused window its own new size hid ([`Self::resize`]: it took a size that put it
//! on an output whose group hides it; a change of its frame's size, the client's or its
//! decoration's insets) until the focus is next settled or set, nothing else hiding it
//! meanwhile (judgment-log J-12670);
//! the stack holds the mapped windows, each once, a dialog right in front of its parent
//! ([`Stack`]); every mapped window is placed, so that it is drawn or (minimized or hidden)
//! the Alt+Tab cycle reaches it through the stack; no focus, stack, history or parent names
//! a window that is gone.

use std::collections::{BTreeMap, BTreeSet};

use koke_geom::{GlobalLogical, Point, Rect, Size};

use super::arrivals::{Arrival, ArrivalTicket, Arrivals};
use super::focus::Focus;
use super::groups::{GroupId, GroupSpec, Groups, OutputSlot};
use super::home::Home;
use super::ops::{TiledEdges, WindowMode, WmOp};
use super::stack::Stack;
use super::{Desk, WindowId, WindowRegistry};
use crate::input::OutputId;

/// What a client says about its window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClientFacts {
    pub(crate) app_id: String,
    pub(crate) title: String,
    /// The window it is a dialog of.
    pub(crate) parent: Option<WindowId>,
    /// It says it is modal (xdg-dialog), which counts only while it is a dialog of a window.
    pub(crate) modal: bool,
    /// Its client is the portal's dialogs' (`ClientCaps::PORTAL_DIALOG`): it stays in front
    /// of the other windows, with its family ([`Stack`]).
    pub(crate) above: bool,
}

/// What a client tagged its toplevel with (xdg-toplevel-tag; empty: nothing), until it
/// unmaps. The policy's own tag of a window is another thing ([`WindowView::tag`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ToplevelTag {
    /// The same in every run of the client and every language.
    pub(crate) tag: String,
    /// For the user to read.
    pub(crate) description: String,
}

/// One mapped window, as the window manager sees it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindowView {
    pub(crate) id: WindowId,
    pub(crate) facts: ClientFacts,
    /// Where its frame is (its geometry, with kokeWM's decoration if it has one): where it
    /// was placed, at the size its client last took.
    pub(crate) rect: Rect<f64, GlobalLogical>,
    pub(crate) mode: WindowMode,
    pub(crate) minimized: bool,
    /// Hidden by the policy.
    pub(crate) hidden: bool,
    pub(crate) home: Option<Home>,
    /// The policy's tag (empty: none).
    pub(crate) tag: String,
    /// Its client's.
    pub(crate) toplevel_tag: ToplevelTag,
    /// Its group, if any.
    pub(crate) group: Option<GroupId>,
    /// The output it is on ([`Windows::output_of`]), if any.
    pub(crate) output: Option<OutputId>,
}

/// The mapped windows, as the window manager sees them now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Snapshot {
    /// By id.
    pub(crate) windows: Vec<WindowView>,
    /// Front to back.
    pub(crate) stack: Vec<WindowId>,
    pub(crate) focus: Option<WindowId>,
    /// The groups the policy declared, in its order.
    pub(crate) groups: Vec<GroupSpec>,
    /// The group each output shows, of the outputs that show one.
    pub(crate) shown_groups: Vec<(OutputId, GroupId)>,
}

/// Why the window manager did not do something.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum WmError {
    #[error("no window {0:?}")]
    Unknown(WindowId),
    #[error("window {0:?} is not mapped")]
    NotMapped(WindowId),
    #[error("window {0:?} has no place to map at")]
    NotPlaced(WindowId),
    #[error("window {0:?} is minimized or hidden")]
    NotShown(WindowId),
}

/// A broken rule of the window manager (a bug), as `verify_invariants` found it.
#[cfg(test)]
#[derive(Debug, thiserror::Error)]
#[error("broken window-manager invariant: {0}")]
pub(crate) struct InvariantViolation(String);

/// The focused window its own new size hid, as it was then: what `verify_invariants` allows
/// of a focus on a hidden window (J-12670). A test-only record: the window manager keeps no
/// reason why a window is hidden.
#[cfg(test)]
#[derive(Debug, PartialEq)]
struct HiddenByOwnSize {
    id: WindowId,
    rect: Rect<f64, GlobalLogical>,
    group: Option<GroupId>,
    shown_groups: Vec<(OutputId, GroupId)>,
}

/// What the window manager keeps of one window.
#[derive(Debug)]
struct Managed {
    facts: ClientFacts,
    /// The last window it was a dialog of since it first showed: it is on a virtual output for that
    /// one, unless the user took it to one itself since.
    came_with: Option<WindowId>,
    position: Option<Point<f64, GlobalLogical>>,
    /// The outputs it can be on, whatever its position.
    desk: Desk,
    /// The size its client last took.
    size: Size<f64, GlobalLogical>,
    mapped: bool,
    mode: WindowMode,
    /// The mode it leaves fullscreen to (normal or maximized): normal unless it is
    /// fullscreen.
    after_fullscreen: WindowMode,
    minimized: bool,
    hidden: bool,
    home: Option<Home>,
    /// Where it was before it left its own size (maximized or fullscreen), to go back to.
    restore: Option<Rect<f64, GlobalLogical>>,
    /// Where it goes back to now, until that place applies: what it is to remember if it
    /// leaves its own size again before its client took the size (CXM2-2). One of no size of
    /// its own (its client chooses, and the window may be centered at that size) lasts until
    /// any place applies.
    going_back: Option<Rect<f64, GlobalLogical>>,
    /// The policy's tag, kept for the window's life whichever policy decides.
    tag: String,
    toplevel_tag: ToplevelTag,
    group: Option<GroupId>,
    /// A move's drop snapped it to a part of an output (a zone that does not maximize), at
    /// the edges of the output its part touches: a move takes it back to its own size, as
    /// from a maximize.
    snapped: Option<TiledEdges>,
    /// The edges the policy says it is tiled at (its `SetTiled`).
    tiled: TiledEdges,
}

impl Managed {
    /// Its parent may be another one from now on, or none.
    fn remember_parent(&mut self) {
        if !self.size.is_empty() {
            self.came_with = self.facts.parent.or(self.came_with);
        }
    }
}

struct Entry<P> {
    payload: P,
    managed: Managed,
}

/// The windows, each with the app's payload `P` (the protocol objects): see the module
/// documentation.
pub struct Windows<P> {
    registry: WindowRegistry<Entry<P>>,
    stack: Stack,
    focus: Focus,
    groups: Groups,
    /// The window the user drags, which its group never hides.
    dragged: Option<WindowId>,
    /// The output the dragged window was on when the drag started.
    drag_from: Option<OutputId>,
    /// A window the user dropped where the drop's batch places it, with the output it lands
    /// on ([`Self::drop_onto`]): the output that place takes it from.
    landing: Option<(WindowId, OutputId)>,
    /// The windows drops are bringing to outputs ([`Self::drop_onto`]).
    arrivals: Arrivals,
    /// Bumped on every mutation to windows, stack, focus, groups, or payloads.
    generation: u64,
    /// Bumped only when group declarations, shown groups, or output slots change.
    groups_generation: u64,
    #[cfg(test)]
    hidden_by_own_size: Option<HiddenByOwnSize>,
}

impl<P> Default for Windows<P> {
    fn default() -> Self {
        Self {
            registry: WindowRegistry::new(),
            stack: Stack::default(),
            focus: Focus::default(),
            groups: Groups::default(),
            dragged: None,
            drag_from: None,
            landing: None,
            arrivals: Arrivals::default(),
            generation: 0,
            groups_generation: 0,
            #[cfg(test)]
            hidden_by_own_size: None,
        }
    }
}

impl<P> Windows<P> {
    /// Monotonic generation bumped on every mutation to windows or their state.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    /// Monotonic generation bumped only when declared groups, shown groups, or outputs change.
    pub(crate) fn groups_generation(&self) -> u64 {
        self.groups_generation
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn bump_groups(&mut self) {
        self.groups_generation = self.groups_generation.wrapping_add(1);
    }

    /// Adds a window, not mapped and not placed yet, and returns its new id.
    pub(crate) fn insert(&mut self, payload: P) -> WindowId {
        self.bump();
        self.registry.insert(Entry {
            payload,
            managed: Managed {
                facts: ClientFacts::default(),
                came_with: None,
                position: None,
                desk: Desk::default(),
                size: Size::new(0.0, 0.0).expect("a zero size is valid"),
                mapped: false,
                mode: WindowMode::Normal,
                after_fullscreen: WindowMode::Normal,
                minimized: false,
                hidden: false,
                home: None,
                restore: None,
                going_back: None,
                tag: String::new(),
                toplevel_tag: ToplevelTag::default(),
                group: None,
                snapped: None,
                tiled: TiledEdges::NONE,
            },
        })
    }

    /// Removes window `id` (unmapping it first) and returns its payload, or `None` if `id`
    /// is gone. Its dialogs become dialogs of its parent if it was mapped, else of none (see
    /// [`Self::hand_dialogs_up`]). Those that came with it came with the one it came with.
    pub(crate) fn remove(&mut self, id: WindowId) -> Option<P> {
        let managed = self.managed(id).ok()?;
        let to = managed.facts.parent.filter(|_| managed.mapped);
        self.hand_dialogs_up(id, to);
        if let Some(up) = self.company(id) {
            let came =
                |(w, entry): (_, &Entry<P>)| (entry.managed.came_with == Some(id)).then_some(w);
            for w in self.registry.iter().filter_map(came).collect::<Vec<_>>() {
                self.managed_mut(w).expect("a live window").came_with = Some(up);
            }
        }
        self.unmap(id).ok()?;
        let entry = self.registry.remove(id)?;
        self.bump();
        Some(entry.payload)
    }

    /// Window `id` unmapped or goes: as xdg-shell's `set_parent` says, its dialogs become
    /// dialogs of `to` (the parent `id` had while it was mapped, or none), all in one step.
    /// Returns them.
    pub(crate) fn hand_dialogs_up(&mut self, id: WindowId, to: Option<WindowId>) -> Vec<WindowId> {
        let to = to.filter(|&to| to != id && self.registry.get(to).is_some());
        let dialogs: Vec<WindowId> = self
            .registry
            .iter()
            .filter(|(_, entry)| entry.managed.facts.parent == Some(id))
            .map(|(w, _)| w)
            .collect();
        for &w in &dialogs {
            let managed = self.managed_mut(w).expect("a live window");
            managed.remember_parent();
            // No window is its own dialog (a loop of parents, which no client can make).
            managed.facts.parent = to.filter(|&to| to != w);
        }
        if !dialogs.is_empty() {
            self.stack.regroup(parent_in(&self.registry));
            self.bump();
        }
        dialogs
    }

    /// The payload of window `id`, or `None` if `id` is gone.
    pub(crate) fn get(&self, id: WindowId) -> Option<&P> {
        self.registry.get(id).map(|entry| &entry.payload)
    }

    /// The payload of window `id` to change, or `None` if `id` is gone.
    pub(crate) fn get_mut(&mut self, id: WindowId) -> Option<&mut P> {
        let entry = self.registry.get_mut(id)?;
        self.generation = self.generation.wrapping_add(1);
        Some(&mut entry.payload)
    }

    /// Updates the payload of window `id`, bumping [`Self::generation`] only when `f` reports
    /// that observable state changed.
    pub(crate) fn modify_payload<R>(
        &mut self,
        id: WindowId,
        f: impl FnOnce(&mut P) -> (bool, R),
    ) -> Option<R> {
        let entry = self.registry.get_mut(id)?;
        let (changed, result) = f(&mut entry.payload);
        if changed {
            self.bump();
        }
        Some(result)
    }

    /// The client's `app_id` recorded for window `id`, if `id` is live.
    pub(crate) fn app_id(&self, id: WindowId) -> Option<&str> {
        self.registry
            .get(id)
            .map(|entry| entry.managed.facts.app_id.as_str())
    }

    /// Every window (mapped or not) and its payload, by id.
    pub fn iter(&self) -> impl Iterator<Item = (WindowId, &P)> + '_ {
        self.registry.iter().map(|(id, entry)| (id, &entry.payload))
    }

    /// How many windows there are (mapped or not).
    pub fn len(&self) -> usize {
        self.registry.len()
    }

    /// True if there is no window.
    pub fn is_empty(&self) -> bool {
        self.registry.is_empty()
    }

    /// Records what the client says about window `id`. Returns whether it changed.
    pub(crate) fn set_facts(&mut self, id: WindowId, facts: ClientFacts) -> Result<bool, WmError> {
        let parent_gone = facts.parent.is_some_and(|p| self.registry.get(p).is_none());
        let managed = self.managed_mut(id)?;
        let facts = ClientFacts {
            parent: facts.parent.filter(|_| !parent_gone),
            ..facts
        };
        let changed = managed.facts != facts;
        let new_parent = managed.facts.parent != facts.parent;
        managed.remember_parent();
        managed.facts = facts;
        if new_parent {
            self.stack.regroup(parent_in(&self.registry));
        }
        if changed {
            self.bump();
        }
        Ok(changed)
    }

    /// Maps window `id`, which its client shows at `size` from now: it goes in front. A
    /// window is placed before it maps. Mapping a mapped window only takes its size.
    pub(crate) fn map(
        &mut self,
        id: WindowId,
        size: Size<f64, GlobalLogical>,
    ) -> Result<(), WmError> {
        let managed = self.managed_mut(id)?;
        if managed.position.is_none() {
            return Err(WmError::NotPlaced(id));
        }
        managed.size = size;
        if !managed.mapped {
            managed.mapped = true;
            if managed.facts.above {
                self.stack.keep_above(id);
            }
            self.stack.push_front(id, parent_in(&self.registry));
        }
        self.bump();
        Ok(())
    }

    /// Unmaps window `id`: it leaves the stack, and the focus if it had it, and loses its
    /// client's tag. It keeps its place for when it maps again.
    pub(crate) fn unmap(&mut self, id: WindowId) -> Result<(), WmError> {
        let managed = self.managed_mut(id)?;
        if !managed.mapped {
            return Ok(());
        }
        managed.mapped = false;
        managed.toplevel_tag = ToplevelTag::default();
        self.stack.remove(id, parent_in(&self.registry));
        self.arrivals.forget(id);
        let shows = shows_in(&self.registry, &self.groups, self.dragged, &self.arrivals);
        self.focus.forget(id, shows);
        self.bump();
        Ok(())
    }

    /// Window `id`'s frame is `size` now (its client took a size, or its decoration's insets
    /// changed: `app::ui::drive`). Returns whether the size changed. The focus
    /// stays on a window its new size hides (it is on an output whose group hides it now),
    /// until it is next settled ([`Self::settle_focus`]): the policy, told, may take it into
    /// the group shown there.
    pub(crate) fn resize(
        &mut self,
        id: WindowId,
        size: Size<f64, GlobalLogical>,
    ) -> Result<bool, WmError> {
        let managed = self.managed_mut(id)?;
        let changed = managed.size != size;
        managed.size = size;
        #[cfg(test)]
        if changed && self.focus.current() == Some(id) {
            self.hidden_by_own_size = (!self.is_shown(id))
                .then(|| self.hidden_as_now(id))
                .flatten();
        }
        if changed {
            self.bump();
        }
        Ok(changed)
    }

    /// Applies `op`. A `Place` moves the window (its size is the client's to take), onto
    /// another desk where it says so (the monitors' if that virtual output is gone), and
    /// drops its home where it puts the window on its home's monitor, or on another output
    /// than the one it was on (each the output the window overlaps more than any other: none
    /// while two overlap it equally; the user's answers U1 and Q2): a window put back on its
    /// monitor goes back from a maximize or a fullscreen to its own size's place there
    /// ([`Home::own_on`]). A place of the window the user drags leaves the home to the drop
    /// ([`Self::set_dragged`]), and the place a drop's batch puts it at is taken from the
    /// output the drop landed it on ([`Self::drop_onto`]). Focus, raise and lower are for
    /// mapped windows, and the focus for shown ones. A window a place or a group's switch no
    /// longer shows keeps the focus until [`Self::settle_focus`] (the end of the batch: a
    /// batch that switches an output to a group and puts windows in it decides the focus as
    /// it leaves them). A `SetMode` into
    /// fullscreen remembers the mode the window had, to leave fullscreen to
    /// ([`Self::after_fullscreen`]).
    pub(crate) fn apply(&mut self, op: WmOp) -> Result<(), WmError> {
        match op {
            WmOp::Place(id, rect) => self.place(id, rect, self.desk(id))?,
            WmOp::PlaceOn(id, rect, desk) => self.place(id, rect, desk)?,
            WmOp::Focus(None) => {
                self.focus.set(None);
                #[cfg(test)]
                self.forget_hidden_by_own_size(None);
            }
            WmOp::Focus(Some(id)) => {
                self.mapped(id)?;
                if !self.is_shown(id) {
                    return Err(WmError::NotShown(id));
                }
                self.focus.set(Some(id));
                #[cfg(test)]
                self.forget_hidden_by_own_size(None);
            }
            WmOp::FocusFront(id) => {
                self.mapped(id)?;
                if !self.is_shown(id) {
                    return Err(WmError::NotShown(id));
                }
                let dialogs = self.modal_dialogs(id);
                if let Some(&front) = dialogs.last() {
                    self.stack.raise(front, parent_in(&self.registry));
                }
                // The focus goes back along them as they close.
                let mut chain = self.modal_parents(id);
                chain.reverse();
                chain.push(id);
                chain.extend(dialogs);
                self.focus.set_last_of(&chain);
                #[cfg(test)]
                self.forget_hidden_by_own_size(None);
            }
            WmOp::Raise(id) => {
                self.mapped(id)?;
                self.stack.raise(id, parent_in(&self.registry));
            }
            WmOp::Lower(id) => {
                self.mapped(id)?;
                self.stack.lower(id, parent_in(&self.registry));
            }
            WmOp::SetHidden(id, hidden) => {
                self.managed_mut(id)?.hidden = hidden;
                self.step_aside_if_not_shown(id);
            }
            WmOp::SetMinimized(id, minimized) => {
                self.managed_mut(id)?.minimized = minimized;
                self.step_aside_if_not_shown(id);
            }
            WmOp::SetMode(id, mode) => {
                let managed = self.managed_mut(id)?;
                managed.after_fullscreen = match (managed.mode, mode) {
                    (WindowMode::Fullscreen, WindowMode::Fullscreen) => managed.after_fullscreen,
                    (before, WindowMode::Fullscreen) => before,
                    _ => WindowMode::Normal,
                };
                managed.mode = mode;
            }
            WmOp::SetGroup(id, group) => {
                let managed = self.managed_mut(id)?;
                if std::mem::replace(&mut managed.group, group) != group {
                    self.arrivals.forget(id);
                }
            }
            WmOp::ShowGroup(output, group) => self.show_group(output, group),
            WmOp::ShowGroupOf(id) => {
                if self.hidden_by_group(id)
                    && let Some(output) = self.output_of(id)
                {
                    let group = self.managed(id)?.group;
                    if group.is_some_and(|group| !self.groups.may_show(output, group)) {
                        self.managed_mut(id)?.group = self.groups.shown_on(output);
                        self.arrivals.forget(id);
                    } else {
                        self.show_group(output, group);
                    }
                }
            }
        }
        self.bump();
        Ok(())
    }

    /// Puts window `id` at `rect` on `desk` ([`Self::apply`]).
    fn place(
        &mut self,
        id: WindowId,
        rect: Rect<f64, GlobalLogical>,
        desk: Desk,
    ) -> Result<(), WmError> {
        let from = match self.landing {
            Some((landed, on)) if landed == id => {
                self.landing = None;
                Some(on)
            }
            _ => self.home_output_of(id),
        };
        let desk = match desk {
            Desk::Virtual(output) if self.groups.slot(output).is_none() => Desk::Monitors,
            desk => desk,
        };
        if self.dragged == Some(id) && self.desk(id) != desk {
            self.forget_company(id);
        }
        let managed = self.managed_mut(id)?;
        managed.position = Some(rect.origin());
        managed.desk = desk;
        if (managed.going_back).is_some_and(|back| back == rect || back.size().is_empty()) {
            managed.going_back = None;
        }
        if self.dragged != Some(id) {
            let on = self.groups.sole_output_of(desk, rect);
            self.settle_home(id, from, on);
        }
        Ok(())
    }

    /// Output `output` shows `group`: the arrivals the switch concerns end
    /// ([`Arrivals::end_switched`]).
    fn show_group(&mut self, output: OutputId, group: Option<GroupId>) {
        let switched = self.groups.shown_on(output) != group;
        self.groups.show(output, group);
        if switched {
            self.bump_groups();
        }
        let groups = &self.groups;
        self.arrivals
            .end_switched(switched, |output| groups.shown_on(output));
    }

    /// The policy declared `groups` instead of the ones before: the windows and outputs keep
    /// theirs (the caller moves them, `koke_policy::groups::moves`).
    pub(crate) fn declare_groups(&mut self, groups: Vec<GroupSpec>) {
        self.groups.declare(groups);
        self.settle_focus();
        self.bump_groups();
        self.bump();
    }

    /// The outputs are `outputs` now (one that went shows no group any more).
    pub(crate) fn set_outputs(&mut self, outputs: Vec<OutputSlot>) {
        self.groups.set_outputs(outputs);
        self.settle_focus();
        self.bump_groups();
        self.bump();
    }

    /// The window the user drags ([`Self::set_dragged`]).
    #[cfg(test)]
    pub(crate) fn dragged(&self) -> Option<WindowId> {
        self.dragged
    }

    /// The user drags window `id` (or none): its group does not hide it meanwhile, and the
    /// places of the drag keep its home; the drop (none, or another window) settles the home
    /// of the window dragged until then, from the output it was on when the drag started to
    /// the one it lands on: where it is, or where the drop's batch puts it
    /// ([`Self::drop_onto`]; see [`Self::apply`]). A drag of a window an earlier drop is still
    /// bringing to an output ends that arrival.
    pub(crate) fn set_dragged(&mut self, id: Option<WindowId>) {
        let changed = id != self.dragged;
        if let Some(id) = id
            && self.arrivals.forget(id)
        {
            self.bump();
        }
        if changed {
            if let Some(dropped) = self.dragged {
                let on = match self.landing {
                    Some((landed, on)) if landed == dropped => Some(on),
                    _ => self.home_output_of(dropped),
                };
                self.settle_home(dropped, self.drag_from, on);
            }
            self.drag_from = id.and_then(|id| self.home_output_of(id));
        }
        self.dragged = id;
        self.settle_focus();
        if changed {
            self.bump();
        }
    }

    /// The drop of the window the user drags puts it on output `on` through the drop's batch
    /// (a snap zone's part of it, or a maximize at its top edge, wherever the window's body
    /// was at the drop): the drop lands it there, and that place takes it from there.
    ///
    /// The window (if mapped) arrives on `on` in the group `on` shows now ([`Arrivals`]):
    /// until the drop's batch hands back the ticket returned here ([`Self::arrived`]), its
    /// group does not hide it while it is still on another output, provided it is in that
    /// group and `on` has shown it since the drop (a switch of `on`'s group, even back, or
    /// the window put in another group, hides it as usual; so does its group once it is on
    /// `on`). A switch does not end the arrival: the group the window joins with it is still
    /// the one `on` showed at the drop.
    pub(crate) fn drop_onto(&mut self, on: OutputId) -> Option<ArrivalTicket> {
        let id = self.dragged.filter(|&id| self.is_mapped(id))?;
        self.landing = Some((id, on));
        let arrival = Arrival::On {
            output: on,
            group: self.groups.shown_on(on),
        };
        self.expect(id, arrival)
    }

    /// The user dropped mapped window `id`, which left output `from`, before it went back to
    /// its own size from a maximize: it arrives wherever the place that takes it back to that
    /// size lands it, at the size its client takes ([`Arrival::Landing`]). Its group does not
    /// change how it shows meanwhile; a switch of any output's group ends the arrival.
    pub(crate) fn expect_landing(
        &mut self,
        id: WindowId,
        from: Option<OutputId>,
    ) -> Option<ArrivalTicket> {
        self.expect(id, Arrival::Landing { from })
    }

    /// A request places mapped window `id`, which is on output `from`: it arrives wherever that
    /// place lands it, at the size its client takes ([`Arrival::Placed`]).
    pub(crate) fn expect_placed(
        &mut self,
        id: WindowId,
        from: Option<OutputId>,
    ) -> Option<ArrivalTicket> {
        self.expect(id, Arrival::Placed { from })
    }

    /// A request sends mapped window `id` from output `from` to `output`, into `group`, which
    /// that output need not show ([`Arrival::Sent`]).
    pub(crate) fn expect_sent(
        &mut self,
        id: WindowId,
        output: OutputId,
        group: Option<GroupId>,
        from: Option<OutputId>,
    ) -> Option<ArrivalTicket> {
        let sent = Arrival::Sent {
            output,
            group,
            from,
        };
        self.expect(id, sent)
    }

    fn expect(&mut self, id: WindowId, arrival: Arrival) -> Option<ArrivalTicket> {
        if !self.is_mapped(id) {
            return None;
        }
        self.bump();
        Some(self.arrivals.expect(id, arrival))
    }

    /// Where the drop of `ticket` brings its window, while its arrival goes on.
    pub(crate) fn arrival(&self, ticket: ArrivalTicket) -> Option<Arrival> {
        self.arrivals.of(ticket)
    }

    /// Where a drop or a request is bringing window `id`, while its arrival goes on.
    pub(crate) fn arriving(&self, id: WindowId) -> Option<Arrival> {
        self.arrivals.of_window(id)
    }

    /// The batch of the drop of `ticket` applied ([`Self::drop_onto`]): the window's arrival
    /// ends, unless a later drop of it superseded that one. The caller settles the focus.
    pub(crate) fn arrived(&mut self, ticket: ArrivalTicket) {
        if self.arrivals.arrived(ticket) {
            self.bump();
        }
    }

    /// The output window `id` is on for its home ([`Groups::sole_output_of`]).
    fn home_output_of(&self, id: WindowId) -> Option<OutputId> {
        self.groups.sole_output_of(self.desk(id), self.rect(id)?)
    }

    /// Window `id` was put on output `on` (none: on no output, or on two equally), off
    /// output `from`: it loses its home on its home's monitor (going back from its mode to
    /// its own size's place there) or on another output than `from`, if `from` is still
    /// there (see [`Self::apply`]).
    fn settle_home(&mut self, id: WindowId, from: Option<OutputId>, on: Option<OutputId>) {
        let Some(slot) = on.and_then(|on| self.groups.slot(on)).cloned() else {
            return;
        };
        let from = from.filter(|&from| self.groups.slot(from).is_some());
        let Ok(managed) = self.managed_mut(id) else {
            return;
        };
        let Some(home) = managed.home.as_ref() else {
            return;
        };
        if home.is_on(&slot.head) {
            let own = home.own_on(slot.rect);
            managed.home = None;
            if managed.mode != WindowMode::Normal && own.is_some() {
                managed.restore = own;
            }
        } else if from.is_some_and(|from| from != slot.id) {
            managed.home = None;
        }
    }

    /// Notes whether a move's drop snapped window `id` to a part of an output, and at which
    /// of the output's edges (`None`: not snapped).
    pub(crate) fn set_snapped(&mut self, id: WindowId, snapped: Option<TiledEdges>) {
        if let Ok(managed) = self.managed_mut(id)
            && managed.snapped != snapped
        {
            managed.snapped = snapped;
            self.bump();
        }
    }

    /// Whether a move's drop snapped window `id` to a part of an output (and nothing placed
    /// it since).
    pub(crate) fn is_snapped(&self, id: WindowId) -> bool {
        self.snapped(id).is_some()
    }

    /// The output's edges window `id`'s snap touches, if it is snapped.
    pub(crate) fn snapped(&self, id: WindowId) -> Option<TiledEdges> {
        self.managed(id).ok()?.snapped
    }

    /// Notes the edges the policy says window `id` is tiled at.
    pub(crate) fn set_tiled(&mut self, id: WindowId, edges: TiledEdges) {
        if let Ok(managed) = self.managed_mut(id)
            && managed.tiled != edges
        {
            managed.tiled = edges;
            self.bump();
        }
    }

    /// The edges the policy says window `id` is tiled at (none for a window it never said).
    pub(crate) fn tiled(&self, id: WindowId) -> TiledEdges {
        self.managed(id)
            .map_or(TiledEdges::NONE, |managed| managed.tiled)
    }

    /// Window `id`'s group, if it has one.
    pub(crate) fn group(&self, id: WindowId) -> Option<GroupId> {
        self.managed(id).ok()?.group
    }

    /// The group output `output` shows, if any.
    pub(crate) fn shown_group(&self, output: OutputId) -> Option<GroupId> {
        self.groups.shown_on(output)
    }

    /// The groups the policy declared, in its order.
    pub(crate) fn declared_groups(&self) -> &[GroupSpec] {
        self.groups.declared()
    }

    /// Whether output `output` may show `group` ([`Groups::may_show`]).
    pub(crate) fn may_show(&self, output: OutputId, group: GroupId) -> bool {
        self.groups.may_show(output, group)
    }

    /// The desk of window `id`: the outputs it can be on.
    pub(crate) fn desk(&self, id: WindowId) -> Desk {
        self.managed(id).map(|m| m.desk).unwrap_or_default()
    }

    /// The output window `id` is on (the one its group is shown on), if any: its own virtual
    /// output, or the monitor it overlaps most.
    pub(crate) fn output_of(&self, id: WindowId) -> Option<OutputId> {
        self.output_at(self.desk(id), self.rect(id)?)
    }

    /// The output a window of `desk` at `rect` would be on (as [`Self::output_of`] judges a
    /// window's).
    pub(crate) fn output_at(&self, desk: Desk, rect: Rect<f64, GlobalLogical>) -> Option<OutputId> {
        self.groups.output_of(desk, rect)
    }

    /// The groups output `output` may show that have a cell on the grid of groups, with
    /// their cells (column, row): the grid of its overview (m4-plan E9).
    pub(crate) fn group_cells(&self, output: OutputId) -> Vec<(GroupId, (u32, u32))> {
        self.groups.cells_for(output)
    }

    /// Whether output `output` may show `group`.
    pub(crate) fn may_show_group(&self, output: OutputId, group: GroupId) -> bool {
        self.groups.may_show(output, group)
    }

    /// Whether `group` hides a window of it that will be on `output`.
    pub(crate) fn group_hides_on(&self, group: GroupId, output: OutputId) -> bool {
        self.groups.hides_on(group, output)
    }

    /// The windows output `output` would show were it to show `group` (an overview's tile
    /// of the group: m4-plan E9), front to back: mapped, neither minimized nor hidden by the
    /// policy, on the output ([`Self::output_of`]), and not hidden by their group
    /// then, with their positions.
    pub(crate) fn shown_with(
        &self,
        output: OutputId,
        group: GroupId,
    ) -> Vec<(WindowId, Point<f64, GlobalLogical>)> {
        self.shown_if(output, group)
            .into_iter()
            .map(|(id, _, at)| (id, at))
            .collect()
    }

    /// The mapped windows on output `output` ([`Self::output_of`]), front to back,
    /// shown or not (minimized, hidden by the policy or by their group): the windows a
    /// switcher goes through (m4-plan E13).
    pub(crate) fn on_output(&self, output: OutputId) -> Vec<WindowId> {
        self.stack
            .front_to_back()
            .iter()
            .copied()
            .filter(|&id| self.is_mapped(id) && self.output_of(id) == Some(output))
            .collect()
    }

    /// Whether window `id`'s group hides it now (it is neither dragged nor arriving from a
    /// drop: [`Self::drop_onto`]).
    pub(crate) fn hidden_by_group(&self, id: WindowId) -> bool {
        self.managed(id).is_ok_and(|managed| {
            group_hides(&self.groups, self.dragged, &self.arrivals, id, managed)
        })
    }

    /// Gives window `id` the policy's `tag` (empty: none). Returns whether it changed.
    pub(crate) fn set_tag(&mut self, id: WindowId, tag: String) -> Result<bool, WmError> {
        let managed = self.managed_mut(id)?;
        let changed = managed.tag != tag;
        managed.tag = tag;
        if changed {
            self.bump();
        }
        Ok(changed)
    }

    /// The client of window `id` tagged it with `toplevel_tag`. Returns whether that changed.
    pub(crate) fn set_toplevel_tag(
        &mut self,
        id: WindowId,
        toplevel_tag: ToplevelTag,
    ) -> Result<bool, WmError> {
        let managed = self.managed_mut(id)?;
        let changed = managed.toplevel_tag != toplevel_tag;
        managed.toplevel_tag = toplevel_tag;
        if changed {
            self.bump();
        }
        Ok(changed)
    }

    /// What the client of window `id` tagged it with, if `id` is live.
    pub(crate) fn toplevel_tag(&self, id: WindowId) -> Option<&ToplevelTag> {
        self.managed(id).ok().map(|managed| &managed.toplevel_tag)
    }

    /// Moves window `id` to `at` on the monitors' desk, off an output that went away, and
    /// remembers `home` (where it was, if on a monitor) unless it keeps one from a monitor that went before. What it goes
    /// back to from its mode moves as far, kept inside `within` (the output it goes to) if
    /// given.
    pub(crate) fn rehome(
        &mut self,
        id: WindowId,
        at: Point<f64, GlobalLogical>,
        within: Option<Rect<f64, GlobalLogical>>,
        home: Option<Home>,
    ) -> Result<(), WmError> {
        let managed = self.managed_mut(id)?;
        let (dx, dy) = managed
            .position
            .map_or((0.0, 0.0), |was| (at.x() - was.x(), at.y() - was.y()));
        managed.restore = managed.restore.map(|restore| {
            let moved = Point::new(restore.left() + dx, restore.top() + dy);
            let moved = Rect::new(moved, restore.size()).unwrap_or(restore);
            within.map_or(moved, |within| moved.kept_inside(&within))
        });
        managed.position = Some(at);
        managed.desk = Desk::Monitors;
        managed.home = managed.home.take().or(home);
        self.bump();
        Ok(())
    }

    /// Moves window `id` to `at`, and what it goes back to from its mode to `restore_at` if
    /// given, as the outputs under them moved or shrank: unlike a `Place`, it keeps its home
    /// (CXM3-1: the restore follows its output as the window does).
    pub(crate) fn relocate(
        &mut self,
        id: WindowId,
        at: Point<f64, GlobalLogical>,
        restore_at: Option<Point<f64, GlobalLogical>>,
    ) -> Result<(), WmError> {
        let managed = self.managed_mut(id)?;
        managed.position = Some(at);
        if let (Some(restore), Some(to)) = (managed.restore, restore_at) {
            managed.restore = Some(Rect::new(to, restore.size()).unwrap_or(restore));
        }
        self.bump();
        Ok(())
    }

    /// Remembers where window `id` is (its place, at the size its client last took) to go
    /// back to, unless it remembers a place already. A window not placed has none. One going
    /// back to its place ([`Self::take_restore`]) that its client did not take yet remembers
    /// that place: where it is now is still the size it leaves (CXM2-2).
    pub(crate) fn keep_restore(&mut self, id: WindowId) {
        let going_back = self.managed_mut(id).ok().and_then(|m| m.going_back.take());
        if let Some(rect) = going_back.or_else(|| self.rect(id)) {
            self.remember_restore(id, rect);
        }
    }

    /// Remembers `rect` as where window `id` goes back to, unless it remembers a place
    /// already.
    pub(crate) fn remember_restore(&mut self, id: WindowId, rect: Rect<f64, GlobalLogical>) {
        if let Ok(managed) = self.managed_mut(id) {
            managed.restore.get_or_insert(rect);
        }
    }

    /// Where window `id` goes back to from its mode, if it remembers a place.
    pub(crate) fn restore(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        self.managed(id).ok()?.restore
    }

    /// Where window `id` was when it was told to remember it ([`Self::keep_restore`]),
    /// which it then forgets: the window goes back there, which it is until a `Place` there
    /// applies.
    pub(crate) fn take_restore(&mut self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        let managed = self.managed_mut(id).ok()?;
        managed.going_back = managed.restore.take();
        managed.going_back
    }

    /// Window `id`, going back to its place ([`Self::take_restore`]) before its client took
    /// that place's size, goes back to `at` instead, at that size: a place that wins over the
    /// one it was going back to (an overview's drop).
    pub(crate) fn move_going_back(&mut self, id: WindowId, at: Point<f64, GlobalLogical>) {
        if let Ok(managed) = self.managed_mut(id) {
            managed.going_back =
                (managed.going_back).map(|back| Rect::new(at, back.size()).unwrap_or(back));
        }
    }

    /// Window `id`, going back to its place ([`Self::take_restore`]) before its client took
    /// that place's size, goes to `to` instead, whatever its size: until it is there, that is
    /// what it remembers ([`Self::keep_restore`]).
    pub(crate) fn redirect_going_back(&mut self, id: WindowId, to: Rect<f64, GlobalLogical>) {
        if let Ok(managed) = self.managed_mut(id) {
            managed.going_back = managed.going_back.map(|_| to);
        }
    }

    /// Forgets where window `id` was to go back to, without going there.
    pub(crate) fn forget_restore(&mut self, id: WindowId) {
        if let Ok(managed) = self.managed_mut(id) {
            managed.restore = None;
        }
    }

    /// Where window `id`'s frame is: its place (the frame's corner, as `WindowView::rect`), at
    /// the size its client last took with the decoration around it.
    pub(crate) fn rect(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        let managed = self.managed(id).ok()?;
        Rect::new(managed.position?, managed.size).ok()
    }

    /// Whether window `id` is mapped.
    pub(crate) fn is_mapped(&self, id: WindowId) -> bool {
        self.mapped(id).is_ok()
    }

    /// Whether window `id` is mapped, or was before its client unmapped it: it has a size.
    pub(crate) fn was_mapped(&self, id: WindowId) -> bool {
        self.managed(id).is_ok_and(|m| !m.size.is_empty())
    }

    /// Where window `id` is placed, if it is.
    pub(crate) fn position(&self, id: WindowId) -> Option<Point<f64, GlobalLogical>> {
        self.managed(id).ok()?.position
    }

    /// Where window `id` was before kokeWM moved it off a monitor that went, if it was.
    pub(crate) fn home(&self, id: WindowId) -> Option<&Home> {
        self.managed(id).ok()?.home.as_ref()
    }

    /// The size mode of window `id`.
    pub(crate) fn mode(&self, id: WindowId) -> Option<WindowMode> {
        self.managed(id).ok().map(|managed| managed.mode)
    }

    /// Whether window `id` is minimized.
    pub(crate) fn is_minimized(&self, id: WindowId) -> bool {
        self.managed(id).is_ok_and(|managed| managed.minimized)
    }

    /// The size mode window `id` leaves fullscreen to: the one it had when it became
    /// fullscreen, or the one its client asked for since (normal for a window that is not
    /// fullscreen).
    pub(crate) fn after_fullscreen(&self, id: WindowId) -> Option<WindowMode> {
        self.managed(id)
            .ok()
            .map(|managed| managed.after_fullscreen)
    }

    /// Window `id`, if it is fullscreen, is to leave fullscreen to `mode` (normal or
    /// maximized; fullscreen is none).
    pub(crate) fn set_after_fullscreen(&mut self, id: WindowId, mode: WindowMode) {
        if let Ok(managed) = self.managed_mut(id)
            && managed.mode == WindowMode::Fullscreen
            && mode != WindowMode::Fullscreen
            && managed.after_fullscreen != mode
        {
            managed.after_fullscreen = mode;
            self.bump();
        }
    }

    /// What the client of window `id` says about it.
    pub(crate) fn facts(&self, id: WindowId) -> Option<&ClientFacts> {
        self.managed(id).ok().map(|managed| &managed.facts)
    }

    /// The window the policy focused.
    pub(crate) fn focus(&self) -> Option<WindowId> {
        self.focus.current()
    }

    /// The window focused most recently of those shown on one of `outputs` (the focused one
    /// if it is).
    pub(crate) fn recent_focus_on(&self, outputs: &[OutputId]) -> Option<WindowId> {
        self.focus.recent(|id| {
            self.is_shown(id)
                && self
                    .output_of(id)
                    .is_some_and(|output| outputs.contains(&output))
        })
    }

    /// The window that window `id` is a dialog of: the one its client named its parent, or
    /// the one it was handed to when that one unmapped or went ([`Self::hand_dialogs_up`]).
    pub(crate) fn parent(&self, id: WindowId) -> Option<WindowId> {
        self.managed(id).ok()?.facts.parent
    }

    /// The window that window `id` is on a virtual output for, if it is there for one: its parent,
    /// or, without one, the last it had since it first showed.
    pub(crate) fn company(&self, id: WindowId) -> Option<WindowId> {
        let managed = self.managed(id).ok()?;
        managed.facts.parent.or(managed.came_with)
    }

    /// The user takes window `id` to another desk itself: it is there for no parent it had before.
    pub(crate) fn forget_company(&mut self, id: WindowId) {
        let _known = self.managed_mut(id).map(|managed| managed.came_with = None);
    }

    /// Whether window `id` is a dialog of window `of`: its client named `of` its parent, or
    /// named a dialog of `of`.
    pub(crate) fn is_dialog_of(&self, id: WindowId, of: WindowId) -> bool {
        let parent = parent_in(&self.registry);
        std::iter::successors(parent(id), |&p| parent(p))
            .take(self.registry.len())
            .any(|p| p == of)
    }

    /// The window to focus when the user activates window `id`: the last of
    /// [`Self::modal_dialogs`], or `id` itself without one.
    pub(crate) fn modal_front(&self, id: WindowId) -> WindowId {
        self.modal_dialogs(id).last().copied().unwrap_or(id)
    }

    /// The modal dialogs in front of window `id` while it is shown: the frontmost of its own
    /// that are shown, then that dialog's, and so on. One pass over the stack: a client may
    /// chain thousands.
    fn modal_dialogs(&self, id: WindowId) -> Vec<WindowId> {
        if !self.is_shown(id) {
            return Vec::new();
        }
        let mut frontmost = self.frontmost_dialogs();
        // Each link is taken once, so that a loop of dialogs ends.
        std::iter::successors(frontmost.remove(&id), |of| frontmost.remove(of))
            .take_while(|&dialog| dialog != id)
            .collect()
    }

    /// The [`Self::modal_front`] of every shown window that has a modal dialog in front of it,
    /// each link between them followed once.
    pub(crate) fn modal_fronts(&self) -> BTreeMap<WindowId, WindowId> {
        let mut dialogs = self.frontmost_dialogs();
        dialogs.retain(|&parent, _| self.is_shown(parent));
        let mut fronts = BTreeMap::new();
        for &id in dialogs.keys() {
            let mut way = BTreeSet::new();
            let mut at = id;
            while !fronts.contains_key(&at)
                && let Some(&dialog) = dialogs.get(&at)
                && way.insert(at)
            {
                at = dialog;
            }
            let front = fronts.get(&at).copied().unwrap_or(at);
            fronts.extend(way.into_iter().map(|id| (id, front)));
        }
        fronts
    }

    /// Of each window with shown modal dialogs, the frontmost of its own.
    fn frontmost_dialogs(&self) -> BTreeMap<WindowId, WindowId> {
        let mut frontmost = BTreeMap::new();
        for &dialog in self.stack.front_to_back() {
            if let Some(parent) = self.modal_parent(dialog)
                && self.is_shown(dialog)
            {
                frontmost.entry(parent).or_insert(dialog);
            }
        }
        frontmost
    }

    /// The focus does not go back to window `id` until it is focused again.
    pub(crate) fn focus_passes_over(&mut self, id: WindowId) {
        self.focus.pass_over(id);
    }

    /// The shown windows window `id` is a modal dialog of: its parent, then that one's if it is
    /// a modal dialog too, and so on.
    pub(crate) fn modal_parents(&self, id: WindowId) -> Vec<WindowId> {
        let shown = |id| {
            self.modal_parent(id)
                .filter(|&parent| self.is_shown(parent))
        };
        let mut seen = BTreeSet::from([id]);
        std::iter::successors(shown(id), |&parent| shown(parent))
            .take_while(|&parent| seen.insert(parent))
            .collect()
    }

    /// The window that window `id` says it is a modal dialog of.
    fn modal_parent(&self, id: WindowId) -> Option<WindowId> {
        self.facts(id).filter(|facts| facts.modal)?.parent
    }

    /// Where window `id` is drawn: its position while it is shown (see the module
    /// documentation).
    pub(crate) fn shown_at(&self, id: WindowId) -> Option<Point<f64, GlobalLogical>> {
        self.position(id).filter(|_| self.is_shown(id))
    }

    /// The windows that are drawn (shown: see the module documentation), front to back,
    /// with their payloads and positions.
    pub(crate) fn shown(
        &self,
    ) -> impl Iterator<Item = (WindowId, &P, Point<f64, GlobalLogical>)> + '_ {
        self.stacked()
            .filter_map(|(id, payload, position, shown)| shown.then_some((id, payload, position)))
    }

    /// The stacked windows that have a position, front to back, with their payloads,
    /// positions and whether they are shown (as [`Self::shown`] has them): those hidden are
    /// where an animation that hides them draws them.
    pub(crate) fn stacked(
        &self,
    ) -> impl Iterator<Item = (WindowId, &P, Point<f64, GlobalLogical>, bool)> + '_ {
        self.stack.front_to_back().iter().filter_map(|&id| {
            let entry = self.registry.get(id)?;
            let shown = self.is_shown(id);
            Some((id, &entry.payload, entry.managed.position?, shown))
        })
    }

    /// The windows on output `output` that would show if it showed `group` (the other
    /// outputs as they are), front to back, with their payloads and positions: what a cube's
    /// face of `group` shows (m4-plan E12).
    pub(crate) fn shown_if(
        &self,
        output: OutputId,
        group: GroupId,
    ) -> Vec<(WindowId, &P, Point<f64, GlobalLogical>)> {
        self.stack
            .front_to_back()
            .iter()
            .filter_map(|&id| {
                let entry = self.registry.get(id)?;
                let m = &entry.managed;
                let on = self.output_of(id).filter(|&on| on == output)?;
                let shows = m.mapped
                    && !m.minimized
                    && !m.hidden
                    && !(self.groups).hides_while(m.group, Some(on), (output, group));
                shows.then_some((id, &entry.payload, m.position?))
            })
            .collect()
    }

    /// The groups of the cube's faces on output `output` and the place among them of the
    /// one it shows (`Groups::row_of`).
    pub(crate) fn group_row(&self, output: OutputId) -> Option<(Vec<GroupId>, usize)> {
        self.groups.row_of(output)
    }

    /// Whether window `id` is shown (see the module documentation).
    pub(crate) fn is_shown(&self, id: WindowId) -> bool {
        self.shows()(id)
    }

    /// The mapped windows as they are now.
    pub(crate) fn world(&self) -> Snapshot {
        let windows = self
            .registry
            .iter()
            .filter_map(|(id, entry)| {
                let m = &entry.managed;
                let rect = Rect::new(m.position?, m.size).ok()?;
                m.mapped.then(|| WindowView {
                    id,
                    facts: m.facts.clone(),
                    rect,
                    mode: m.mode,
                    minimized: m.minimized,
                    hidden: m.hidden,
                    home: m.home.clone(),
                    tag: m.tag.clone(),
                    toplevel_tag: m.toplevel_tag.clone(),
                    group: m.group,
                    output: self.groups.output_of(m.desk, rect),
                })
            })
            .collect();
        Snapshot {
            windows,
            stack: self.stack.front_to_back().to_vec(),
            focus: self.focus.current(),
            groups: self.groups.declared().to_vec(),
            shown_groups: self.groups.shown(),
        }
    }

    /// Checks the rules of the module documentation.
    #[cfg(test)]
    pub(crate) fn verify_invariants(&self) -> Result<(), InvariantViolation> {
        let broken = |what: String| Err(InvariantViolation(what));
        let mapped: Vec<WindowId> = self
            .registry
            .iter()
            .filter(|(_, entry)| entry.managed.mapped)
            .map(|(id, _)| id)
            .collect();
        let mut stacked = self.stack.front_to_back().to_vec();
        stacked.sort();
        if stacked != mapped {
            return broken(format!(
                "the stack {stacked:?} is not the mapped windows {mapped:?}"
            ));
        }
        for &id in &mapped {
            if self.position(id).is_none() {
                return broken(format!("{id:?} is mapped without a place"));
            }
        }
        if let Some(id) = self.focus.current()
            && !self.is_shown(id)
            && !self.is_hidden_by_own_size(id)
        {
            return broken(format!("the focus {id:?} is not a mapped, shown window"));
        }
        let history = self.focus.history();
        if let Some(id) = history.iter().find(|&&id| !mapped.contains(&id)) {
            return broken(format!(
                "the focus history names {id:?}, which is not mapped"
            ));
        }
        let mut distinct = history.to_vec();
        distinct.sort();
        distinct.dedup();
        if distinct.len() != history.len() {
            return broken(format!("the focus history {history:?} repeats a window"));
        }
        if self.focus.current().is_some() && history.last() != self.focus.current().as_ref() {
            return broken("the focused window is not the most recent in the history".into());
        }
        for (id, entry) in self.registry.iter() {
            if let Some(parent) = entry.managed.facts.parent
                && self.registry.get(parent).is_none()
            {
                return broken(format!("{id:?} names its gone parent {parent:?}"));
            }
        }
        for (id, entry) in self.registry.iter() {
            if let Desk::Virtual(output) = entry.managed.desk
                && self.groups.slot(output).is_none()
            {
                return broken(format!("{id:?} is on {output:?}, which is gone"));
            }
        }
        if !self.stack.is_grouped(parent_in(&self.registry)) {
            return broken(format!(
                "a dialog in the stack {:?} is not right in front of its parent",
                self.stack.front_to_back()
            ));
        }
        Ok(())
    }

    /// Whether mapped window `id` is hidden by its group only, as [`Self::resize`] noted its
    /// own new size hid it while it had the focus, and as it was then: in the same place, at
    /// the same size, in the same group, with the outputs showing the same groups.
    #[cfg(test)]
    fn is_hidden_by_own_size(&self, id: WindowId) -> bool {
        self.mapped(id)
            .is_ok_and(|m| !m.minimized && !m.hidden && !self.is_shown(id))
            && self
                .hidden_by_own_size
                .as_ref()
                .is_some_and(|noted| Some(noted) == self.hidden_as_now(id).as_ref())
    }

    /// Window `id` as [`HiddenByOwnSize`] records it, if it is placed.
    #[cfg(test)]
    fn hidden_as_now(&self, id: WindowId) -> Option<HiddenByOwnSize> {
        Some(HiddenByOwnSize {
            id,
            rect: self.rect(id)?,
            group: self.group(id),
            shown_groups: self.groups.shown(),
        })
    }

    /// Forgets that the focus was hidden by its own size: the focus was settled or set
    /// (`None`), or window `id` stepped aside (the focus may come back to it from the
    /// history; a window that unmaps leaves the history).
    #[cfg(test)]
    fn forget_hidden_by_own_size(&mut self, id: Option<WindowId>) {
        if id.is_none_or(|id| self.hidden_by_own_size.as_ref().is_some_and(|h| h.id == id)) {
            self.hidden_by_own_size = None;
        }
    }

    fn managed(&self, id: WindowId) -> Result<&Managed, WmError> {
        self.registry
            .get(id)
            .map(|entry| &entry.managed)
            .ok_or(WmError::Unknown(id))
    }

    fn managed_mut(&mut self, id: WindowId) -> Result<&mut Managed, WmError> {
        self.registry
            .get_mut(id)
            .map(|entry| &mut entry.managed)
            .ok_or(WmError::Unknown(id))
    }

    fn mapped(&self, id: WindowId) -> Result<&Managed, WmError> {
        let managed = self.managed(id)?;
        if managed.mapped {
            Ok(managed)
        } else {
            Err(WmError::NotMapped(id))
        }
    }

    /// If window `id` is minimized or hidden now, the focus leaves it.
    fn step_aside_if_not_shown(&mut self, id: WindowId) {
        if !self.is_shown(id) {
            let shows = shows_in(&self.registry, &self.groups, self.dragged, &self.arrivals);
            self.focus.step_aside(id, shows);
            #[cfg(test)]
            self.forget_hidden_by_own_size(Some(id));
        }
    }

    /// If the focused window is not shown any more (its group was switched away, or its own
    /// new size hid it, say), the focus leaves it.
    pub(crate) fn settle_focus(&mut self) {
        let before = self.focus.current();
        if let Some(id) = before {
            self.step_aside_if_not_shown(id);
        }
        if self.focus.current() != before {
            self.bump();
        }
        #[cfg(test)]
        self.forget_hidden_by_own_size(None);
    }

    /// [`shows_in`] of the windows as they are.
    fn shows(&self) -> impl Fn(WindowId) -> bool + use<'_, P> {
        shows_in(&self.registry, &self.groups, self.dragged, &self.arrivals)
    }
}

/// Whether a window is shown: mapped, neither minimized nor hidden by the policy, and not
/// hidden by its group ([`group_hides`]).
fn shows_in<'a, P>(
    registry: &'a WindowRegistry<Entry<P>>,
    groups: &'a Groups,
    dragged: Option<WindowId>,
    arrivals: &'a Arrivals,
) -> impl Fn(WindowId) -> bool + 'a {
    move |id| {
        registry.get(id).is_some_and(|entry| {
            let m = &entry.managed;
            m.mapped && !m.minimized && !m.hidden && !group_hides(groups, dragged, arrivals, id, m)
        })
    }
}

/// Whether window `id`'s group hides it where it is ([`Groups::hides`]): never while it is
/// the one `dragged`, nor while a drop is bringing it to another output that still shows the
/// group it is in and arrives in ([`Windows::drop_onto`]), nor while a request sends it to
/// another output and the one it left still shows its group ([`Windows::expect_sent`]).
fn group_hides(
    groups: &Groups,
    dragged: Option<WindowId>,
    arrivals: &Arrivals,
    id: WindowId,
    m: &Managed,
) -> bool {
    let Some(rect) = m.position.and_then(|at| Rect::new(at, m.size).ok()) else {
        return false;
    };
    let on = groups.output_of(m.desk, rect);
    let arriving = arrivals.showing(id).is_some_and(|arrival| match arrival {
        Arrival::On { output, group } => {
            group == m.group && groups.shown_on(output) == group && on != Some(output)
        }
        Arrival::Sent { output, from, .. } => {
            from.is_some_and(|from| groups.shown_on(from) == m.group) && on != Some(output)
        }
        Arrival::Landing { .. } | Arrival::Placed { .. } => false,
    });
    dragged != Some(id) && !arriving && groups.hides(m.group, on)
}

/// The window each window's client named its parent.
fn parent_in<P>(registry: &WindowRegistry<Entry<P>>) -> impl Fn(WindowId) -> Option<WindowId> + '_ {
    |id| registry.get(id)?.managed.facts.parent
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod home_places_tests;
