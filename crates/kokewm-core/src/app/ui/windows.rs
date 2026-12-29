// SPDX-License-Identifier: GPL-3.0-or-later
//! Every window's decoration as kokeWM holds it (m6-plan U5; 3.27, 3.30, 3.59–3.61, 4.3a,
//! 4.11, 4.12; ADR-031 decisions 4, 9, 30–33, 44): the slot each window takes, its atoms,
//! its pointer and its entity; the layouts, within the loop's budget or on the worker; the
//! configures new insets ask for; the rebuilds the host is asked for; and the hand-over
//! after a slot's redeclaration.
//!
//! | The app tells | |
//! |---|---|
//! | [`UiWindows::declarations`] (after a batch's UI) | the slots and diffs follow (`places`); every window takes its first matching slot again; the windows whose tree changed are laid out again; a redeclared slot's windows that drew a diff of their own keep drawing it until the answer to their new notice or [`HOLD`] (when the new declaration asks for rebuilds at all) |
//! | [`UiWindows::map`], [`UiWindows::unmap`] | a new mapping (generation) and entity; the unmap drops it, its layouts on the worker and its notices |
//! | [`UiWindows::policy_sees`] (the window's map in the window manager) | its rebuild notices go out from now on (the host's answer names a window of its world) |
//! | a title, an app id, the focus, a refused activation, a move, a resize | the atoms (`atoms`); laid out again; the host told when the slot's `rebuild_on` reads it |
//! | [`UiWindows::insets_for`] then [`UiWindows::configure`] (a window state's or a decoration mode's configure) | the insets the configure's size carries, and the revision that waits for its commit ([`UiWindows::committed`]) or its timeout (`wm::txn::TIMEOUT`); no configure of its own |
//! | the pointer | hover and press (`pointer`) change the nodes' styles and the `hovered` and `pressed` atoms; a press may start a drag, a release click a role ([`PointerAction`]) |
//!
//! | [`UiWindows::run_on`] (once a loop, on the loop's UI clock: `ui_clock`) | |
//! |---|---|
//! | the worker's results | the runs they estimated taken to be asked for, at most `layouts::job::MAX_ESTIMATED_RUNS` a loop (the rest let go on the worker: J-5878); installed when their token is the one waited for (`layouts`) and they were prepared over the revision the window shows (else its lane asks again: m7-plan C16-5, CX1-10), while the clock is within `layouts::INSTALL_SHARE` and each one's estimate fits (its present nodes, with the work of the publication after it: J-5918 (i)): the configured lane's first, then the hovered window's, then as they came (`installs`); the rest next loop ([`Ran::busy`]); one that measured runs by an estimate at an older epoch of the measures than the worker's now is laid out again; what is not installed is let go on the worker |
//! | deadlines | configures past `wm::txn::TIMEOUT`, hand-overs past [`HOLD`], notices past their wait; a decorated window that shows nothing while its tree is laid out shows the emergency frame from `wm::txn::TIMEOUT` after its wait began, until the tree comes (a safe revision by the configure's deadline) |
//! | the windows to lay out | at most `layouts::MAX_LOOP_LAYOUTS`, while the clock is within `layouts::LOOP_LAYOUT_TIME` and each one's estimate fits (`ui_clock::UiClock::fits`: what it lays out in the loop, `koke_ui::Presence::cost`, with the work of the publication after it); a window whose result waits to be installed is laid out after it, and a lane whose request of the same tree is on the worker is laid out again (another size, pointer or combination) once its result came, so that a window changing faster than its job runs still shows each result (CX1-2; a new configure or tree asks at once); one laid out again to what its lanes saw costs no unit; the rest next loop ([`Ran::busy`]), the first of them the next loop's first unit (that loop's installs wait, unless they waited the loop before) |
//! | a tree too large for the loop | of more than `koke_ui::limits::SYNC_LAYOUT_NODES` nodes whatever its combination holds (its selection resolves every node: CX1-4), or whose present nodes' layout is past the frame's bounds: counted and placed from its `present` markers alone, built whole (selection, layout, scene, hits) on the worker only (`layouts::job`), which keeps the lane's selection: a full queue asks again next loop (the window's newest request), and with no worker running the window draws the emergency frame, its insets asking for their configure as past the budget |
//! | the selections kept | the loop's for the trees it builds (`kept`), the worker's for each lane it builds; a window that draws no tree (bare, the emergency frame) or whose tree the budget refused lets them go, the worker's by a release sent in order with the lane's requests; a window's end (unmap, a new mapping) cancels its lanes on the worker, and the results it left waiting to be installed are dropped there |
//! | a window's lanes | a change that keeps the insets the window is sized for is the now lane's; one that changes them asks for a configure ([`Ran::configures`], answered by [`UiWindows::configured`]) on the configured lane; while a configure waits, the now lane takes only changes of the insets it shows |
//! | the budget | a lane's proposal is first checked against the whole budget (`budget`); past it, a window that never showed a decoration and a configure's revision draw the emergency frame, another keeps what it shows |
//! | publication | [`Ran::published`]: the windows whose shown decoration changed, each with what its publication moves if the worker prepared it ([`UiWindows::take_prepared`]); a configure's revision prepared over another revision than the one shown when it would be published is asked for again |
//! | the tallies (`tally`) | [`Ran::declared`]: a declaration's, once none of its windows has work left; [`Ran::settled`]: the windows whose configures' revisions were shown; [`Ran::switched`]: the windows whose shown tree switched its combination |

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use koke_policy::contract::{PolicyWindowId, UiSlotId};
use koke_policy::ui::{PatchedWindow, ToldNotices, UiDeclarations};
use koke_text::TextRequest;
use koke_time::{Clock, MonoTime};
use koke_ui::{
    Combination, Insets, LayoutDone, NodeId, Place, StateAtom, StateSet, TextMeasure, Tree,
    WindowSize,
};

use self::installs::Installs;
use self::kept::KeptSelections;
use self::precount::KeptPresences;
use super::atoms::{MatchCache, WindowAtoms, WindowStates};
use super::budget::{Holding, UiBudget};
use super::entity::{
    EMERGENCY_INSETS, Install, OwnedFacts, Proposal, Proposed, Settle, Shown, UiEntity,
};
use super::layouts::job::{BuiltRevision, MAX_ESTIMATED_RUNS, RevisionJob};
use super::layouts::{
    EntityKey, INSTALL_SHARE, LOOP_LAYOUT_TIME, Lane, LayoutRunner, LayoutToken, MAX_LOOP_LAYOUTS,
};
use super::places::{DiffNames, Places, Synced, WindowKind};
use super::playback::{Prepared, publication_work};
use super::pointer::{Clicked, Declared, DecorationPointer, Drag, HitPoint};
use super::rebuild::{ANSWER_WAIT, Notices, RebuildValues, Rebuilds};
use super::revision::{HeldTree, UiRevisionId, UiSceneRevision};
use super::tally::{ConfigureSettled, Configures, Declaration, DeclarationSettled, Switched};
use super::ui_clock::{UiClock, UnitKind};
use super::window_tree::WindowTree;
use crate::app::policy::bridge;
use crate::capture::SharedNames;
use crate::wm::WindowId;

/// How long a redeclared slot's window keeps drawing its previous tree for the answer to
/// its new notice (m6-plan 4.3a, the redeclaration; inferred).
pub(crate) const HOLD: Duration = ANSWER_WAIT;

/// A window as it maps.
#[derive(Clone, Debug)]
pub(crate) struct Mapped<'a> {
    /// Its app id.
    pub(crate) app_id: &'a str,
    /// Its title.
    pub(crate) title: &'a str,
    /// It has a parent.
    pub(crate) dialog: bool,
    /// It is xwayland-satellite's.
    pub(crate) xwayland: bool,
    /// kokeWM decorates it (server-side).
    pub(crate) decorated: bool,
    /// Its size.
    pub(crate) size: WindowSize,
    /// Its window states.
    pub(crate) states: WindowStates,
    /// The insets its size was asked for with ([`UiWindows::insets_for`] before its first
    /// configure).
    pub(crate) insets: Insets,
}

/// A configure of a window's own states that the app sends.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Configure<S> {
    /// The window states it asks for.
    pub(crate) states: WindowStates,
    /// Whether kokeWM decorates the window after it.
    pub(crate) decorated: bool,
    /// The window's size it asks for.
    pub(crate) size: WindowSize,
    /// Its serial.
    pub(crate) serial: S,
}

/// What a pointer button did on a decoration.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PointerAction {
    /// Starts an interactive move or resize.
    Drag(Drag),
    /// A click on a role.
    Click(Clicked),
}

/// What a loop of [`UiWindows::run`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ran {
    /// The windows whose shown decoration changed.
    pub(crate) published: Vec<WindowId>,
    /// The windows whose new insets ask for a configure (each then [`UiWindows::configured`]).
    pub(crate) configures: Vec<WindowId>,
    /// Whether work is left for later loops (windows to lay out, layouts on the worker or
    /// waiting to be installed, notices to send).
    pub(crate) busy: bool,
    /// The tally of the declarations that closed (`tally`'s first row).
    pub(crate) declared: Option<DeclarationSettled>,
    /// The windows' configures whose revisions settled (`tally`'s second row).
    pub(crate) settled: Vec<ConfigureSettled>,
    /// The windows whose shown tree switched its combination.
    pub(crate) switched: Vec<Switched>,
}

/// The counts `kokectl debug ui` shows.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UiCounts {
    /// What all windows' live revisions hold.
    pub(crate) held: Holding,
    /// Holdings refused for the budget.
    pub(crate) refused: u64,
    /// Windows' diffs left out for the cap.
    pub(crate) diffs_over_cap: u64,
}

#[derive(Clone, Debug)]
struct Hold {
    tree: WindowTree,
    declared: Declared,
    until: MonoTime,
}

/// What a lane's proposal was of, to know when nothing changed.
#[derive(Clone, Debug, PartialEq)]
enum Seen {
    Bare,
    Emergency,
    Laid {
        tree: usize,
        combination: u8,
        hovered: Vec<NodeId>,
        pressed: Vec<NodeId>,
        facts: OwnedFacts,
        under: SharedNames,
        size: WindowSize,
        declared: Option<Declared>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShownId {
    Bare,
    Emergency,
    Revision(UiRevisionId),
}

fn shown_id(shown: &Shown) -> ShownId {
    match shown {
        Shown::Bare => ShownId::Bare,
        Shown::Emergency => ShownId::Emergency,
        Shown::Decorated { revision, .. } => ShownId::Revision(revision.id()),
    }
}

#[derive(Clone, Debug)]
struct UiWindow<S> {
    atoms: WindowAtoms,
    matches: MatchCache,
    pointer: DecorationPointer,
    entity: UiEntity<S>,
    dialog: bool,
    decorated: bool,
    size: WindowSize,
    configured: Option<(bool, WindowSize)>,
    slot: Option<UiSlotId>,
    hold: Option<Hold>,
    holding: Holding,
    /// What its nodes fading out (FLIP) hold of the budget (`app::ui::playback`).
    fading: Holding,
    /// The policy's world shows it ([`UiWindows::policy_sees`]).
    seen: bool,
    /// Its configures since its revision last settled (`tally`).
    configures: Configures,
    ever_decorated: bool,
    seen_now: Option<Seen>,
    seen_configured: Option<Seen>,
    dirty: bool,
    /// Its last selections of the trees the loop builds, for its next relayouts (`kept`).
    kept: KeptSelections,
    /// Its last pre-counts of the trees it draws, for its next relayouts (`precount`).
    precount: KeptPresences,
    /// What the layout worker has of its lanes.
    worker: WorkerLanes,
    /// When it shows the emergency frame in place of nothing while its tree is laid out.
    stand_in: Option<MonoTime>,
}

/// What the layout worker has of a window's lanes.
#[derive(Clone, Copy, Debug, Default)]
struct WorkerLanes {
    now: WorkerLane,
    configured: WorkerLane,
}

/// What the layout worker has of one lane of a window.
#[derive(Clone, Copy, Debug, Default)]
struct WorkerLane {
    /// It may keep a selection of the lane: a request was sent since the lane was last released.
    keeps: bool,
    /// The request sent whose result has not come back.
    sent: Option<LayoutToken>,
}

impl WorkerLanes {
    fn lane(&mut self, lane: Lane) -> &mut WorkerLane {
        match lane {
            Lane::Now => &mut self.now,
            Lane::Configured => &mut self.configured,
        }
    }

    fn of(&self, lane: Lane) -> WorkerLane {
        match lane {
            Lane::Now => self.now,
            Lane::Configured => self.configured,
        }
    }
}

impl WorkerLane {
    /// The result of the lane's request `request` came back: an older request's is not the one
    /// sent last.
    fn came(&mut self, request: u64) {
        if self.sent.is_some_and(|sent| sent.request <= request) {
            self.sent = None;
        }
    }
}

impl<S: PartialOrd + Copy> UiWindow<S> {
    /// What its `lane` asked the layout worker for and still waits for the result of (one asked
    /// again before it comes would take that result as stale: CX1-2).
    fn on_worker(&self, lane: Lane) -> Option<&Proposal> {
        self.entity.awaited(self.worker.of(lane).sent?)
    }

    /// Whether `proposal` for its `lane` waits for the result of the request on the worker: a
    /// proposal of the same tree and declaration (another size, pointer or combination of it)
    /// for the worker, which that result shows first.
    fn holds_for_worker(&self, lane: Lane, proposal: &Proposal) -> bool {
        let Proposal::Laid {
            tree,
            presence,
            declared,
            ..
        } = proposal
        else {
            return false;
        };
        presence.place == Place::Worker
            && matches!(
                self.on_worker(lane),
                Some(Proposal::Laid { tree: sent, declared: of, .. })
                    if Arc::ptr_eq(sent.arc(), tree.arc()) && of == declared
            )
    }

    /// Whether it shows what it takes of the declarations: nothing to lay out, and no
    /// layout, configure or hand-over's answer to wait for.
    fn at_rest(&self) -> bool {
        !(self.dirty
            || self.hold.is_some()
            || self.entity.waits_for_layout()
            || self.entity.waits_for_configure())
    }
}

/// Every window's decoration (the tables of [`self`](crate::app::ui::windows)).
#[derive(Debug)]
pub(crate) struct UiWindows<S> {
    places: Places,
    own: Option<WindowTree>,
    windows: BTreeMap<WindowId, UiWindow<S>>,
    rebuilds: Rebuilds,
    budget: UiBudget,
    dirty: VecDeque<WindowId>,
    configures: Vec<WindowId>,
    generations: u64,
    /// The tally of the declaration open (`tally`).
    declaration: Option<Declaration>,
    /// The worker's results that wait to be installed.
    installs: Installs,
    /// The windows whose request the worker's full queue refused this loop: laid out again
    /// next loop.
    refused: Vec<WindowId>,
    /// The lanes on the worker of the mappings that ended without an unmap (a new mapping of
    /// the window): cancelled at the next loop.
    ended: Vec<EntityKey>,
    /// The results those mappings left waiting to be installed: dropped on the worker at the
    /// next loop.
    ended_results: Vec<LayoutDone<EntityKey, BuiltRevision>>,
    /// The runs the worker's results measured by an estimate, until the app takes them.
    estimated: Vec<TextRequest>,
    /// The results dropped because another revision was published over their base.
    rebased: u64,
    /// A layout waited for its estimate last loop (J-5816 (a)) and the installs did not wait
    /// for one then: this loop's installs wait, so that it is the loop's first unit.
    layout_first: bool,
}

impl<S> Default for UiWindows<S> {
    fn default() -> Self {
        Self::new(Places::default(), UiBudget::default())
    }
}

impl<S> UiWindows<S> {
    /// No window, the slots of `places` and the budget `budget`.
    pub(crate) fn new(places: Places, budget: UiBudget) -> Self {
        Self {
            places,
            own: None,
            windows: BTreeMap::new(),
            rebuilds: Rebuilds::default(),
            budget,
            dirty: VecDeque::new(),
            configures: Vec::new(),
            generations: 0,
            declaration: None,
            installs: Installs::default(),
            refused: Vec::new(),
            ended: Vec::new(),
            ended_results: Vec::new(),
            estimated: Vec::new(),
            rebased: 0,
            layout_first: false,
        }
    }
}

impl<S> ToldNotices for UiWindows<S> {
    fn place_of(&self, slot: UiSlotId, window: PolicyWindowId, rebuild_id: u32) -> Option<u64> {
        self.rebuilds
            .place_of(slot, bridge::window(window), rebuild_id)
    }

    fn answered(&self, slot: UiSlotId, window: PolicyWindowId) -> Option<u64> {
        self.rebuilds.last_answered(slot, bridge::window(window))
    }
}

impl<S: PartialOrd + Copy> UiWindows<S> {
    /// kokeWM's own decoration for the windows no slot matches (the last good declaration's
    /// default stage, U10); none: the emergency frame.
    pub(crate) fn set_own(&mut self, tree: Option<Arc<Tree>>) {
        self.own = tree.map(|tree| WindowTree::of_every_window(HeldTree::new(tree)));
        let unslotted: Vec<WindowId> = self
            .windows
            .iter()
            .filter(|(_, w)| w.slot.is_none())
            .map(|(id, _)| *id)
            .collect();
        for id in unslotted {
            self.touch(id);
        }
    }

    /// Whether kokeWM has its own decoration ([`Self::set_own`]; not: the emergency frame).
    pub(crate) fn has_own(&self) -> bool {
        self.own.is_some()
    }

    /// The policy's UI is `declared` from `now` on, other declarations than a batch made of the
    /// last ones ([`Self::batch`]); whether that changed what the windows take (a declaration's
    /// tally opens, or the open one takes it: `tally`).
    pub(crate) fn declarations(&mut self, declared: &UiDeclarations, now: MonoTime) -> bool {
        self.follow(now, |places| places.sync(declared))
    }

    /// [`Self::declarations`] of what a batch made of the last ones, the windows' patches
    /// `patched` applied in this order.
    pub(crate) fn batch(
        &mut self,
        declared: &UiDeclarations,
        patched: &[PatchedWindow],
        now: MonoTime,
    ) -> bool {
        let made = self.taken(patched);
        self.follow(now, |places| places.sync_batch(declared, &made))
    }

    /// A batch applied the windows' patches `patched`, in this order, and the policy's UI is the
    /// same: the windows' trees go by the names they were made under this time.
    pub(crate) fn made_again(&mut self, patched: &[PatchedWindow]) {
        for ((slot, window), under) in self.taken(patched) {
            if self.places.made_again(slot, window, &under) {
                let window = bridge::window(window);
                self.touch(window);
                self.note_inputs(window);
            }
        }
    }

    /// The names each window's last patch of `patched` was made under.
    fn taken(&mut self, patched: &[PatchedWindow]) -> DiffNames {
        let mut made = DiffNames::new();
        for of in patched {
            let window = bridge::window(of.window);
            let under = self.rebuilds.taken(of.slot, window, of.rebuild_id);
            made.insert((of.slot, of.window), under);
        }
        made
    }

    fn follow(&mut self, now: MonoTime, sync: impl FnOnce(&mut Places) -> Synced) -> bool {
        let before: BTreeMap<WindowId, (WindowTree, Declared)> = self
            .windows
            .iter()
            .filter_map(|(id, w)| {
                let slot = w.slot?;
                let tree = self.places.diff(slot, bridge::policy_window(*id))?;
                let declared = Declared {
                    slot,
                    revision: self.places.get(slot)?.revision,
                };
                Some((*id, (tree.clone(), declared)))
            })
            .collect();
        let synced = sync(&mut self.places);
        self.rebuilds.host_declared();
        if synced.is_empty() {
            return false;
        }
        match &mut self.declaration {
            Some(open) => open.again(),
            None => {
                let shown = self
                    .windows
                    .iter()
                    .map(|(id, w)| (*id, w.entity.current().insets()));
                self.declaration = Some(Declaration::open(shown));
            }
        }
        let ids: Vec<WindowId> = self.windows.keys().copied().collect();
        for id in ids {
            let window = bridge::policy_window(id);
            let old = self.windows.get(&id).and_then(|w| w.slot);
            let new = self.choose(id);
            let mut touched = old != new;
            if old != new {
                if let (Some(old), Some(w)) = (old, self.windows.get_mut(&id)) {
                    self.rebuilds.forget(old, id);
                    w.hold = None;
                }
                if let Some(w) = self.windows.get_mut(&id) {
                    w.slot = new;
                }
            } else if let Some(slot) = new {
                if synced.redeclared.contains(&slot) {
                    touched = true;
                    let asks = self.places.get(slot).is_some_and(|p| !p.rebuild.is_empty());
                    if let (Some((tree, declared)), true, Some(w)) =
                        (before.get(&id), asks, self.windows.get_mut(&id))
                    {
                        w.hold = Some(Hold {
                            tree: tree.clone(),
                            declared: *declared,
                            until: now.checked_add(HOLD).unwrap_or(now),
                        });
                    }
                }
                touched |= synced.patched.contains(&slot) || synced.diffs.contains(&(slot, window));
            }
            if touched {
                self.touch(id);
            }
            self.note_inputs(id);
        }
        true
    }

    /// How many windows' slots read their title for a rebuild (`rebuild_on`).
    pub(crate) fn title_readers(&self) -> usize {
        self.windows
            .values()
            .filter_map(|w| w.slot.and_then(|slot| self.places.get(slot)))
            .filter(|place| place.rebuild.title)
            .count()
    }

    /// `window` mapped as `mapped` says.
    pub(crate) fn map(&mut self, window: WindowId, mapped: &Mapped<'_>) {
        self.generations += 1;
        let mut atoms = WindowAtoms::new(mapped.xwayland);
        atoms.set_title(mapped.title);
        atoms.set_app_id(mapped.app_id);
        atoms.configure(mapped.states);
        atoms.commit();
        let w = UiWindow {
            atoms,
            matches: MatchCache::default(),
            pointer: DecorationPointer::default(),
            entity: UiEntity::new(self.generations, mapped.insets),
            dialog: mapped.dialog,
            decorated: mapped.decorated,
            size: mapped.size,
            configured: None,
            slot: None,
            hold: None,
            holding: Holding::default(),
            fading: Holding::default(),
            seen: false,
            configures: Configures::default(),
            ever_decorated: false,
            seen_now: None,
            seen_configured: None,
            dirty: false,
            kept: KeptSelections::default(),
            precount: KeptPresences::default(),
            worker: WorkerLanes::default(),
            stand_in: None,
        };
        if let Some(old) = self.windows.insert(window, w) {
            self.budget.release(old.holding.plus(old.fading));
            self.ended
                .extend(lane_keys(window, old.entity.generation()));
            let gone = self.installs.forget(window);
            self.ended_results.extend(gone);
        }
        let slot = self.choose(window);
        if let Some(w) = self.windows.get_mut(&window) {
            w.slot = slot;
        }
        self.touch(window);
        self.note_inputs(window);
    }

    /// `window` unmapped: its entity, its layouts and its notices go.
    pub(crate) fn unmap(&mut self, window: WindowId, runner: &dyn LayoutRunner) {
        let Some(w) = self.windows.remove(&window) else {
            return;
        };
        for key in lane_keys(window, w.entity.generation()) {
            runner.cancel(&key);
        }
        self.rebuilds.forget_window(window);
        self.budget.release(w.holding.plus(w.fading));
        self.dirty.retain(|id| *id != window);
        for done in self.installs.forget(window) {
            runner.discard(done);
        }
        self.refused.retain(|id| *id != window);
        if let Some(open) = &mut self.declaration {
            open.unmapped(window);
        }
    }

    /// `window` is called `app_id` and `title` (it may take another slot).
    pub(crate) fn set_names(&mut self, window: WindowId, app_id: &str, title: &str) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        let titled = w.atoms.set_title(title);
        if !w.atoms.set_app_id(app_id) && !titled {
            return;
        }
        w.matches.forget();
        let old = w.slot;
        let new = self.choose(window);
        if old != new {
            if let Some(old) = old {
                self.rebuilds.forget(old, window);
            }
            if let Some(w) = self.windows.get_mut(&window) {
                w.slot = new;
                w.hold = None;
            }
        }
        self.touch(window);
        self.note_inputs(window);
    }

    /// `window` gained or lost the policy's focus.
    pub(crate) fn focus(&mut self, window: WindowId, focused: bool) {
        self.atoms_changed(window, |atoms| atoms.focus(focused));
    }

    /// kokeWM refused an activation of `window`.
    pub(crate) fn activation_refused(&mut self, window: WindowId) {
        self.atoms_changed(window, WindowAtoms::activation_refused);
    }

    /// `window` is (or is no longer) in an interactive move.
    pub(crate) fn set_moving(&mut self, window: WindowId, moving: bool) {
        self.atoms_changed(window, |atoms| atoms.set(StateAtom::Moving, moving));
    }

    /// `window` is (or is no longer) in an interactive resize.
    pub(crate) fn set_resizing(&mut self, window: WindowId, resizing: bool) {
        self.atoms_changed(window, |atoms| atoms.set(StateAtom::Resizing, resizing));
    }

    /// `window` wears (or no longer wears) its decoration's Captured look: like `moving`, an
    /// atom no configure carries; the rebuild is never told it (no slot rebuilds on it). True
    /// if its atoms changed (false for a window it does not know, or one that already wore the
    /// look so).
    pub(crate) fn set_captured(&mut self, window: WindowId, captured: bool) -> bool {
        self.atoms_changed(window, |atoms| atoms.set(StateAtom::Captured, captured))
    }

    /// Publishes whether the window's app icon resolved.
    pub(crate) fn set_has_icon(&mut self, window: WindowId, has_icon: bool) -> bool {
        self.atoms_changed(window, |atoms| atoms.set(StateAtom::HasIcon, has_icon))
    }

    /// `change`s `window`'s atoms; true if they changed (it is then laid out again).
    fn atoms_changed(
        &mut self,
        window: WindowId,
        change: impl FnOnce(&mut WindowAtoms) -> bool,
    ) -> bool {
        let Some(w) = self.windows.get_mut(&window) else {
            return false;
        };
        let changed = change(&mut w.atoms);
        if changed {
            self.touch(window);
            self.note_inputs(window);
        }
        changed
    }

    /// The insets a configure of `window` to `states` (decorated or not) carries: what its
    /// size is to be asked for with.
    pub(crate) fn insets_for(
        &self,
        window: WindowId,
        states: WindowStates,
        decorated: bool,
    ) -> Insets {
        let Some(w) = self.windows.get(&window) else {
            return Insets::default();
        };
        let states = states.over(w.atoms.now());
        // The matchers' values it runs are not kept (a configure's insets are asked for
        // rarely; its relayout keeps them), and nothing is selected: the insets are the tree's
        // in the combination.
        let mut matches = w.matches.clone();
        aim(
            &self.places,
            self.own.as_ref(),
            window,
            w,
            &mut matches,
            states,
            decorated,
        )
        .insets()
    }

    /// The app sent `window` a configure of its own states at `now`: the decoration it asks
    /// for waits for its commit, in place of what an older one waited with.
    pub(crate) fn configure(&mut self, window: WindowId, configure: Configure<S>, now: MonoTime) {
        let insets = self.insets_for(window, configure.states, configure.decorated);
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        w.atoms.configure(configure.states);
        w.configures.of_states();
        w.configured = Some((configure.decorated, configure.size));
        w.entity
            .window_configured(configure.serial, insets, deadline(now));
        self.touch(window);
    }

    /// The app sent `window` the configure [`Ran::configures`] asked for, of `serial`, at
    /// `now`.
    pub(crate) fn configured(&mut self, window: WindowId, serial: S, now: MonoTime) {
        if let Some(w) = self.windows.get_mut(&window) {
            w.entity.configure_sent(serial, deadline(now));
            w.configures.of_insets();
            if let Some(open) = &mut self.declaration {
                open.configured(window);
            }
        }
    }

    /// `window` committed the configure of `acked` (or a newer one).
    pub(crate) fn committed(&mut self, window: WindowId, acked: S) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        if w.entity.committed(acked) {
            configure_done(w);
            self.touch(window);
            self.note_inputs(window);
        }
    }

    /// `window`'s size is `size` (its commit).
    pub(crate) fn resized(&mut self, window: WindowId, size: WindowSize) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        if w.size != size {
            w.size = size;
            self.touch(window);
        }
    }

    /// The pointer is at `at` on `window`'s decoration (none: off it); whether the nodes it
    /// is on changed.
    pub(crate) fn pointer_motion(&mut self, window: WindowId, at: Option<HitPoint>) -> bool {
        let Some(w) = self.windows.get_mut(&window) else {
            return false;
        };
        let changed = match w.entity.current().revision() {
            Some(revision) => w.pointer.moved(revision.hits(), at),
            None => w.pointer.clear(),
        };
        if changed {
            sync_pointer_atoms(w);
            self.touch(window);
            self.note_inputs(window);
        }
        changed
    }

    /// `button` went down or up at `at` on `window`'s decoration (none: off it): the drag
    /// or the click it makes.
    pub(crate) fn pointer_button(
        &mut self,
        window: WindowId,
        at: Option<HitPoint>,
        button: u32,
        pressed: bool,
    ) -> Option<PointerAction> {
        let w = self.windows.get_mut(&window)?;
        let (revision, declared) = match w.entity.current() {
            Shown::Decorated { revision, declared } => (revision, *declared),
            _ => return None,
        };
        let held = w.pointer.pressed();
        let action = if pressed {
            at.and_then(|at| w.pointer.press(revision.hits(), at, button, declared))
                .map(PointerAction::Drag)
        } else {
            w.pointer
                .release(revision.hits(), at, button)
                .map(PointerAction::Click)
        };
        if w.pointer.pressed() != held {
            sync_pointer_atoms(w);
            self.touch(window);
            self.note_inputs(window);
        }
        action
    }

    /// The host answered `window`'s notice `rebuild_id` of `slot`, its diff applied or not;
    /// whether that ended the notice in flight (else the answer is stale: of another notice, or
    /// of one that ended).
    pub(crate) fn rebuild_answered(
        &mut self,
        slot: UiSlotId,
        window: WindowId,
        rebuild_id: u32,
    ) -> bool {
        if !self.rebuilds.answered(slot, window, rebuild_id) {
            return false;
        }
        if let Some(w) = self.windows.get_mut(&window)
            && w.hold.as_ref().is_some_and(|h| h.declared.slot == slot)
        {
            w.hold = None;
            self.touch(window);
        }
        true
    }

    /// Sends the notices that wait (at most `rebuild::MAX_NOTICES_PER_LOOP`) of the windows
    /// the policy sees ([`Self::policy_sees`]); after the world updates of the loop, so that
    /// a title's notice follows its update.
    pub(crate) fn flush_notices(&mut self, now: MonoTime, notices: &mut dyn Notices) -> usize {
        let windows = &self.windows;
        self.rebuilds
            .flush_ready(now, notices, &|w| windows.get(&w).is_some_and(|w| w.seen))
    }

    /// A policy host declared its UI and nothing of it changed: after a host's going, the
    /// windows are told again (as [`Self::declarations`] tells them of a change).
    pub(crate) fn host_declared(&mut self) {
        self.rebuilds.host_declared();
    }

    /// Another policy host was welcomed, after the last one went or for the first time.
    pub(crate) fn host_welcomed(&mut self) {
        self.rebuilds.host_welcomed();
    }

    /// What the rules hide from the captures changed: what each window draws may be of a name they
    /// hide now.
    pub(crate) fn hide_rules_changed(&mut self) {
        let windows: Vec<WindowId> = self.windows.keys().copied().collect();
        for window in windows {
            self.note_inputs(window);
        }
    }

    /// The policy host was sent the whole world after it may have lost changes: every window it
    /// was told of is told again.
    pub(crate) fn host_resynced(&mut self) {
        self.rebuilds.host_resynced();
    }

    /// The policy host went: its notices end, the windows keep what they draw, and the
    /// hand-overs that waited for its answers end.
    pub(crate) fn host_gone(&mut self) {
        self.rebuilds.host_gone();
        let held: Vec<WindowId> = self
            .windows
            .iter_mut()
            .filter_map(|(id, w)| w.hold.take().map(|_| *id))
            .collect();
        for id in held {
            self.touch(id);
        }
    }

    /// [`Self::run_on`] on a UI clock that stands still: the loop lays out as many windows
    /// as `layouts::MAX_LOOP_LAYOUTS` lets it and installs every result (the unit tests'
    /// loops, whose CPU time is a debug build's).
    #[cfg(test)]
    pub(crate) fn run(
        &mut self,
        clock: &dyn Clock,
        runner: &dyn LayoutRunner,
        measure: &dyn TextMeasure,
    ) -> Ran {
        let cpu = std::rc::Rc::new(super::ui_clock::fake::ManualCpu::default());
        let mut ui = UiClock::with_rates(cpu, super::ui_clock::UnitRates::free());
        self.run_on(clock, &mut ui, runner, measure)
    }

    /// One loop's work at `clock`'s time, its installs and layouts on the loop's UI clock
    /// `ui` (the second table of [`self`](crate::app::ui::windows)).
    pub(crate) fn run_on(
        &mut self,
        clock: &dyn Clock,
        ui: &mut UiClock,
        runner: &dyn LayoutRunner,
        measure: &dyn TextMeasure,
    ) -> Ran {
        let now = clock.now();
        if !self.ended.is_empty() {
            for key in std::mem::take(&mut self.ended) {
                runner.cancel(&key);
            }
        }
        if !self.ended_results.is_empty() {
            for done in std::mem::take(&mut self.ended_results) {
                runner.discard(done);
            }
        }
        let mut polled = runner.poll();
        self.rebuilds.due(now);
        // Fast path when all decorations are at rest: avoid allocating `before` and
        // `combinations` BTreeMaps on every event-loop iteration.
        if polled.is_empty()
            && self.installs.is_empty()
            && self.dirty.is_empty()
            && self.refused.is_empty()
            && self.configures.is_empty()
            && self.declaration.is_none()
            && !self.windows.values().any(|w| {
                w.entity.waits_for_configure()
                    || w.hold.is_some()
                    || w.stand_in.is_some()
                    || w.entity.waits_bare()
            })
        {
            self.layout_first = false;
            return Ran {
                published: Vec::new(),
                configures: Vec::new(),
                busy: self.notices_wait() || self.layouts_wait(),
                declared: None,
                settled: Vec::new(),
                switched: Vec::new(),
            };
        }
        // What each window shows as the loop starts: the visible revision, which the last
        // loop published and the playback moves from.
        let before: BTreeMap<WindowId, ShownId> = self
            .windows
            .iter()
            .map(|(id, w)| (*id, shown_id(w.entity.current())))
            .collect();
        let visible = |id: &WindowId| match before.get(id) {
            Some(ShownId::Revision(r)) => Some(*r),
            _ => None,
        };
        let mut rebase: Vec<(WindowId, Lane)> = Vec::new();
        let mut remeasured: Vec<WindowId> = Vec::new();
        let combinations: BTreeMap<WindowId, (usize, u8)> = self
            .windows
            .iter()
            .filter_map(|(id, w)| Some((*id, tree_combination(w.entity.current().revision()?))))
            .collect();
        let mut settled = Vec::new();
        let mut touched: BTreeSet<WindowId> = BTreeSet::new();
        // At most MAX_ESTIMATED_RUNS of the results' estimated runs a loop (J-5878): the
        // rest go back to the worker, and the results after their shapes came estimate them
        // again.
        let mut room = MAX_ESTIMATED_RUNS.saturating_sub(self.estimated.len());
        for done in &mut polled {
            if let Some(w) = self
                .windows
                .get_mut(&done.key.window)
                .filter(|w| w.entity.generation() == done.key.generation)
            {
                w.worker.lane(done.key.lane).came(done.revision);
            }
            let inexact = &mut done.result.inexact;
            if inexact.len() > room {
                runner.let_go(Box::new(inexact.split_off(room)));
            }
            room -= inexact.len();
            self.estimated.append(inexact);
        }
        for replaced in self.installs.take(polled) {
            runner.discard(replaced);
        }
        // A layout that waited for its estimate last loop is this loop's first unit.
        let layout_first = std::mem::take(&mut self.layout_first);
        let mut installs_waited = false;
        while ui.may_start(INSTALL_SHARE) {
            if layout_first {
                installs_waited = !self.installs.is_empty();
                break;
            }
            let windows = &self.windows;
            let Some(done) = self
                .installs
                .next(|id| windows.get(&id).is_some_and(|w| w.pointer.hovered()))
            else {
                break;
            };
            let key = done.key;
            let token = key.token(done.revision);
            // A stale result (of an earlier mapping or request) costs no unit.
            let fresh = self.windows.get(&key.window).is_some_and(|w| {
                w.entity.generation() == key.generation && w.entity.awaited(token).is_some()
            });
            if !fresh {
                runner.discard(done);
                continue;
            }
            let size = done.result.decoration.built.selection.present();
            // The configured lane's result waits for its configure, unpublished, unless the
            // configure ends this loop (committed, or timed out by now).
            let publishes = key.lane == Lane::Now
                || self
                    .windows
                    .get(&key.window)
                    .is_some_and(|w| w.entity.configure_ends_by(now));
            let publication = self.publication_of(&touched, &before, now, key.window, || {
                if publishes {
                    publication_work(
                        done.result.decoration.prepared.as_ref(),
                        done.result.decoration.built.looks.len(),
                    )
                } else {
                    0
                }
            });
            if !ui.fits(INSTALL_SHARE, UnitKind::Install, size, publication) {
                self.installs.put_back(done);
                break;
            }
            let Some(w) = self.windows.get_mut(&key.window) else {
                unreachable!("a fresh result's window");
            };
            let LayoutDone { result, .. } = done;
            let BuiltRevision {
                decoration,
                estimated,
                measured_at,
                ..
            } = result;
            let measured_before = runner.measure_epoch().is_some_and(|now| measured_at < now);
            match ui.unit(UnitKind::Install, size, || {
                w.entity.install(token, decoration, visible(&key.window))
            }) {
                Install::Installed => {
                    touched.insert(key.window);
                    if estimated && measured_before {
                        remeasured.push(key.window);
                    }
                }
                Install::Stale(decoration) => runner.let_go(Box::new(decoration)),
                Install::Rebase(decoration) => {
                    runner.let_go(Box::new(decoration));
                    rebase.push((key.window, key.lane));
                }
            }
        }
        // Its estimated runs may be known since: it is laid out with the measures now.
        for id in remeasured {
            self.remeasure(id);
        }
        let mut due = Vec::new();
        for (id, w) in &mut self.windows {
            if w.entity.due(now) {
                configure_done(w);
                w.configures.timed_out();
                due.push(*id);
            }
            if w.hold.as_ref().is_some_and(|h| h.until <= now) {
                w.hold = None;
                due.push(*id);
            }
            if w.stand_in.is_some_and(|at| at <= now) && w.entity.stand_in() {
                w.stand_in = None;
                touched.insert(*id);
            }
        }
        for id in due {
            touched.insert(id);
            self.touch(id);
            self.note_inputs(id);
        }
        // A configure's revision that is ready is published before the windows are laid out
        // again: a change since its commit is then measured against the insets it was sized
        // with, not lost into the lane that waited for it.
        for (id, w) in &mut self.windows {
            match w.entity.settle(visible(id)) {
                Settle::Published => {
                    w.seen_now = w.seen_configured.take();
                    touched.insert(*id);
                    settled.extend(w.configures.settle(*id));
                }
                Settle::Rebase => rebase.push((*id, Lane::Configured)),
                Settle::Waits => {}
            }
        }
        self.ask_again(std::mem::take(&mut rebase));
        let mut layouts = 0;
        let mut later = Vec::new();
        let mut layout_waits = false;
        while layouts < MAX_LOOP_LAYOUTS {
            if !ui.may_start(LOOP_LAYOUT_TIME) {
                // The windows left wait, as one that waits for its estimate does.
                layout_waits = self.dirty.iter().any(|id| !self.waits_for_worker(*id));
                break;
            }
            let Some(id) = self.dirty.pop_front() else {
                break;
            };
            // Laid out again before its result is installed, the window would take the
            // result as stale and wait anew (a window that keeps changing would starve).
            if self.installs.waits(id) {
                later.push(id);
                continue;
            }
            let Some(plan) = self.plan(id) else {
                continue;
            };
            let (plan, held) = self.hold_for_worker(id, plan);
            // Each lane is its own unit (L1-2, J-5925): a configure's lane that does not fit
            // after the now lane's waits for the next loop as a later unit.
            let mut waits = false;
            let mut laid = false;
            for part in by_lane(plan) {
                if !self.changes(id, &part) {
                    // Nothing changed of what it shows (an input came back, say): no unit, as
                    // a stale result costs none.
                    self.relayout(id, part, runner, measure);
                    continue;
                }
                let cost = self.loop_cost(id, &part);
                let nodes = self.loop_nodes(&part);
                let publication = self
                    .publication_of(&touched, &before, now, id, || publication_work(None, nodes));
                if !ui.fits(LOOP_LAYOUT_TIME, UnitKind::Layout, cost, publication) {
                    waits = true;
                    break;
                }
                ui.unit(UnitKind::Layout, cost, || {
                    self.relayout(id, part, runner, measure);
                });
                laid = true;
                touched.insert(id);
            }
            if laid {
                layouts += 1;
            }
            if waits {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.dirty = true;
                }
                self.dirty.push_front(id);
                layout_waits = true;
                break;
            }
            if held && let Some(w) = self.windows.get_mut(&id) {
                // Laid out again for the lanes held once their results came.
                w.dirty = true;
                later.push(id);
            }
        }
        for id in later.into_iter().rev() {
            self.dirty.push_front(id);
        }
        // The installs that waited for it go first next loop: neither job waits two loops in
        // a row for the other.
        self.layout_first = layout_waits && !installs_waited;
        for id in std::mem::take(&mut self.refused) {
            self.touch(id);
        }
        for w in self.windows.values_mut() {
            w.stand_in = if w.entity.waits_bare() {
                w.stand_in.or_else(|| Some(deadline(now)))
            } else {
                None
            };
        }
        let mut published = Vec::new();
        let mut switched = Vec::new();
        for id in touched {
            let Some(w) = self.windows.get_mut(&id) else {
                continue;
            };
            match w.entity.settle(visible(&id)) {
                Settle::Published => {
                    // What shows now is what the configured lane saw last.
                    w.seen_now = w.seen_configured.take();
                    settled.extend(w.configures.settle(id));
                }
                Settle::Rebase => rebase.push((id, Lane::Configured)),
                Settle::Waits => {}
            }
            let to = w.entity.holding();
            if self
                .budget
                .exchange(w.holding.plus(w.fading), to.plus(w.fading))
                .is_ok()
            {
                w.holding = to;
            }
            let shown = shown_id(w.entity.current());
            if before.get(&id) != Some(&shown) {
                if matches!(shown, ShownId::Revision(_)) {
                    w.ever_decorated = true;
                } else {
                    w.pointer.clear();
                    sync_pointer_atoms(w);
                }
                let shows = w.entity.current().revision().map(tree_combination);
                if let (Some((tree, from)), Some((same, to))) = (combinations.get(&id), shows)
                    && *tree == same
                    && *from != to
                {
                    switched.push(Switched {
                        window: id,
                        from: *from,
                        to,
                    });
                }
                published.push(id);
            }
        }
        self.ask_again(rebase);
        if let Some(open) = &mut self.declaration {
            for done in &settled {
                open.settled(done);
            }
        }
        Ran {
            published,
            configures: std::mem::take(&mut self.configures),
            busy: !self.dirty.is_empty()
                || !self.installs.is_empty()
                || self.notices_wait()
                || self.layouts_wait(),
            declared: self.close_declaration(),
            settled,
            switched,
        }
    }

    /// The declaration's tally, closed if none of its windows has work left: to lay out, a
    /// layout, a configure or a hand-over's answer to wait for.
    fn close_declaration(&mut self) -> Option<DeclarationSettled> {
        let open = self.declaration.as_ref()?;
        let busy = open.windows().any(|id| !self.at_rest(id));
        if busy {
            return None;
        }
        let windows = &self.windows;
        self.declaration
            .take()
            .map(|open| open.close(|id| windows.get(&id).map(|w| w.entity.current().insets())))
    }

    /// The lanes whose result was prepared over a revision another publication replaced ask
    /// again, over the one shown now (never built in the loop: CX1-10).
    fn ask_again(&mut self, lanes: Vec<(WindowId, Lane)>) {
        for (id, lane) in lanes {
            let Some(w) = self.windows.get_mut(&id) else {
                continue;
            };
            match lane {
                Lane::Now => w.seen_now = None,
                Lane::Configured => w.seen_configured = None,
            }
            self.rebased += 1;
            tracing::debug!(
                window = %id,
                ?lane,
                rebased = self.rebased,
                "a large decoration was prepared over a revision since replaced: it is asked for again"
            );
            self.touch(id);
        }
    }

    fn notices_wait(&self) -> bool {
        let windows = &self.windows;
        self.rebuilds
            .waiting_ready(&|w| windows.get(&w).is_some_and(|w| w.seen))
    }

    fn layouts_wait(&self) -> bool {
        self.windows.values().any(|w| w.entity.waits_for_layout())
    }

    /// Whether `window` shows what it takes of the declarations: nothing to lay out, and no
    /// layout, configure or hand-over's answer to wait for (a window not mapped has none).
    pub(crate) fn at_rest(&self, window: WindowId) -> bool {
        self.windows.get(&window).is_none_or(UiWindow::at_rest)
    }

    /// What `window` shows.
    pub(crate) fn shown(&self, window: WindowId) -> Option<&Shown> {
        self.windows.get(&window).map(|w| w.entity.current())
    }

    /// The revision the draw and hit paths read for `window`.
    pub(crate) fn revision(&self, window: WindowId) -> Option<&UiSceneRevision> {
        self.shown(window).and_then(Shown::revision)
    }

    /// What the publication of `window`'s revision moves, if the worker prepared it (taken
    /// once, by the publication: `playback`).
    pub(crate) fn take_prepared(&mut self, window: WindowId) -> Option<Prepared> {
        self.windows.get_mut(&window)?.entity.take_prepared()
    }

    /// How many results were dropped because another revision was published over their base
    /// (each lane asked again).
    #[cfg(test)]
    pub(crate) fn rebased(&self) -> u64 {
        self.rebased
    }

    /// The nodes `window`'s pointer is on and holds a button on.
    pub(crate) fn pointer_state(&self, window: WindowId) -> Option<koke_ui::PointerState> {
        self.windows.get(&window).map(|w| w.pointer.state())
    }

    /// What `window`'s fades (FLIP) may hold of the budget (what they hold now and the
    /// budget's room): a fade past it is not started (CP-M6-3 G2-04; a fade holds the
    /// revision it left whole: CP-M6-4 H5-P1).
    pub(crate) fn fading_room(&self, window: WindowId) -> Holding {
        self.windows
            .get(&window)
            .map_or_else(Holding::default, |w| {
                let room = self.budget.room();
                Holding {
                    nodes: w.fading.nodes.saturating_add(room.nodes),
                    regions: w.fading.regions.saturating_add(room.regions),
                }
            })
    }

    /// `window`'s fades (FLIP) hold `to` of the budget from now on (in place of what they
    /// held), if the budget has room (within [`Self::fading_room`] it has; refused: they
    /// are not counted).
    pub(crate) fn set_fading(&mut self, window: WindowId, to: Holding) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        if self
            .budget
            .exchange(w.holding.plus(w.fading), w.holding.plus(to))
            .is_ok()
        {
            w.fading = to;
        }
    }

    /// The trees `window` draws or may draw: its current and its pending revisions' (and
    /// what they wait to lay out), and its hand-over's.
    pub(crate) fn live_trees(&self, window: WindowId) -> Vec<&Arc<Tree>> {
        let Some(w) = self.windows.get(&window) else {
            return Vec::new();
        };
        let mut trees = w.entity.trees();
        if let Some(hold) = &w.hold {
            trees.push(hold.tree.arc());
        }
        trees
    }

    /// `window`'s texts were measured anew (the shapes its layout estimated came): it is
    /// laid out again.
    pub(crate) fn remeasure(&mut self, window: WindowId) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        w.seen_now = None;
        w.seen_configured = None;
        self.touch(window);
    }

    /// The layout worker started anew (its thread had ended) or stopped: the windows that
    /// waited for its results ask again, and it keeps no selection of theirs.
    pub(crate) fn worker_restarted(&mut self) {
        let waiting: Vec<WindowId> = self
            .windows
            .iter_mut()
            .filter_map(|(id, w)| {
                w.worker = WorkerLanes::default();
                w.entity.waits_for_layout().then(|| {
                    w.seen_now = None;
                    w.seen_configured = None;
                    *id
                })
            })
            .collect();
        for id in waiting {
            self.touch(id);
        }
    }

    /// The runs the worker's results measured by an estimate since the last call: their shapes
    /// are to be asked for (`TextService::estimated`).
    pub(crate) fn take_estimated(&mut self) -> Vec<TextRequest> {
        std::mem::take(&mut self.estimated)
    }

    /// The policy's world shows `window` from now on (it mapped): its rebuild notices go
    /// out (before, the host's answer would name a window it does not know).
    pub(crate) fn policy_sees(&mut self, window: WindowId) {
        if let Some(w) = self.windows.get_mut(&window) {
            w.seen = true;
        }
    }

    /// How many selections `window`'s relayouts made (`kept`), if it is mapped.
    #[cfg(test)]
    pub(crate) fn selections_made(&self, window: WindowId) -> Option<usize> {
        self.windows.get(&window).map(|w| w.kept.made())
    }

    /// How many selections `window` keeps for its relayouts (`kept`), if it is mapped.
    #[cfg(test)]
    pub(crate) fn selections_kept(&self, window: WindowId) -> Option<usize> {
        self.windows.get(&window).map(|w| w.kept.kept())
    }

    /// `window`'s atoms now, if it is mapped.
    #[cfg(test)]
    pub(crate) fn atoms_now(&self, window: WindowId) -> Option<koke_ui::StateSet> {
        self.windows.get(&window).map(|w| w.atoms.now())
    }

    /// The insets around `window` as it shows now.
    #[cfg(test)]
    pub(crate) fn insets(&self, window: WindowId) -> Insets {
        self.shown(window)
            .map_or_else(Insets::default, Shown::insets)
    }

    /// When the next deadline is (a configure's timeout, a hand-over's end, a notice's
    /// wait, a stand-in's).
    pub(crate) fn deadline(&self) -> Option<MonoTime> {
        self.windows
            .values()
            .flat_map(|w| {
                [
                    w.entity.deadline(),
                    w.hold.as_ref().map(|h| h.until),
                    // One waiting for its configure stands in once that ends: at its commit
                    // (which wakes the loop) or its timeout (the entity's deadline).
                    w.stand_in.filter(|_| w.entity.may_stand_in()),
                ]
            })
            .flatten()
            .chain(self.rebuilds.deadline())
            .min()
    }

    /// The counts `kokectl debug ui` shows.
    pub(crate) fn counts(&self) -> UiCounts {
        UiCounts {
            held: self.budget.held(),
            refused: self.budget.refused(),
            diffs_over_cap: self.places.over_cap(),
        }
    }

    fn choose(&self, window: WindowId) -> Option<UiSlotId> {
        let w = self.windows.get(&window)?;
        self.places
            .choose(&WindowKind {
                app_id: w.atoms.app_id(),
                dialog: w.dialog,
            })
            .map(|p| p.id)
    }

    fn touch(&mut self, window: WindowId) {
        if let Some(w) = self.windows.get_mut(&window)
            && !std::mem::replace(&mut w.dirty, true)
        {
            self.dirty.push_back(window);
        }
    }

    /// Tells the rebuild what `window`'s slot reads of it now.
    fn note_inputs(&mut self, window: WindowId) {
        let Some(w) = self.windows.get_mut(&window) else {
            return;
        };
        let Some(place) = w.slot.and_then(|slot| self.places.get(slot)) else {
            return;
        };
        if place.rebuild.is_empty() {
            // A declaration that rebuilds nothing ends the notices of the one before: else a
            // later declaration of its revision's number (a next host's) is taken for it. No
            // answer comes that the window would keep its previous tree for.
            self.rebuilds.forget(place.id, window);
            if w.hold.take().is_some() {
                self.touch(window);
            }
            return;
        }
        let facts = w.atoms.facts(w.atoms.now());
        let values = RebuildValues {
            atoms: place
                .rebuild
                .atoms
                .iter()
                .map(|atom| w.matches.holds(atom, &facts))
                .collect(),
            title: place.rebuild.title.then(|| facts.title().to_owned()),
            app_id: place.rebuild.app_id.then(|| facts.app_id.to_owned()),
        };
        let called = (facts.app_id, facts.title);
        self.rebuilds
            .want(place.id, window, place.revision, values, called);
        if let Some(diff) = self.places.diff(place.id, bridge::policy_window(window)) {
            self.rebuilds.drawn(place.id, window, diff.under());
        }
    }

    /// What laying `id` out again does, in order, on the lanes its change is for (the second
    /// table of [`self`](crate::app::ui::windows)); none: no such window.
    fn plan(&mut self, id: WindowId) -> Option<Vec<Step>> {
        let w = self.windows.get_mut(&id)?;
        let now_states = w.atoms.now();
        let now_target = target(
            &self.places,
            self.own.as_ref(),
            id,
            w,
            now_states,
            w.decorated,
        );
        let size = w.size;
        if !w.entity.waits_for_configure() {
            let lane = if now_target.insets() == w.entity.sized() {
                Lane::Now
            } else {
                Lane::Configured
            };
            let let_go = (!now_target.is_laid()).then_some(Step::LetGo);
            return Some(
                let_go
                    .into_iter()
                    .chain([Step::Submit(lane, now_target, size)])
                    .collect(),
            );
        }
        let mut steps = Vec::with_capacity(3);
        let done = w.entity.configure_done();
        let now_laid = now_target.is_laid();
        if !done && now_target.insets() == w.entity.current().insets() {
            steps.push(Step::Submit(Lane::Now, now_target, size));
        }
        let (states, decorated, size) = match (done, w.atoms.configured(), w.configured) {
            (false, Some(states), Some((decorated, size))) => (states, decorated, size),
            _ => (now_states, w.decorated, w.size),
        };
        let configured = target(&self.places, self.own.as_ref(), id, w, states, decorated);
        // The now lane draws its tree until the configure ends: its selection is let go only
        // when neither lane draws one.
        if !now_laid && !configured.is_laid() {
            steps.push(Step::LetGo);
        }
        steps.push(Step::Submit(Lane::Configured, configured, size));
        Some(steps)
    }

    /// What `plan` (window `id`'s) lays out in the loop: the `koke_ui::presence` cost of each
    /// lane's tree laid out in the loop whose inputs changed (none: it lays nothing out in the
    /// loop, or only asks the worker).
    fn loop_cost(&self, id: WindowId, plan: &[Step]) -> usize {
        let Some(w) = self.windows.get(&id) else {
            return 0;
        };
        plan.iter()
            .map(|step| match step {
                Step::Submit(lane, proposal @ Proposal::Laid { presence, .. }, size)
                    if presence.place == Place::Frame && !unchanged(w, *lane, proposal, *size) =>
                {
                    presence.cost
                }
                _ => 0,
            })
            .sum()
    }

    /// The present nodes of the trees `plan` lays out in the loop (what their publication walks).
    fn loop_nodes(&self, plan: &[Step]) -> usize {
        plan.iter()
            .map(|step| match step {
                Step::Submit(_, Proposal::Laid { presence, .. }, _)
                    if presence.place == Place::Frame =>
                {
                    presence.present
                }
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }

    /// What the loop's publication applies (J-5918 (i): `playback::publication_work`): that of
    /// the windows `touched` so far that it publishes (L2-4: [`Self::pending_publication`]),
    /// and of `window` after the unit about to run, `after` (or what it publishes already, if
    /// more).
    fn publication_of(
        &self,
        touched: &BTreeSet<WindowId>,
        before: &BTreeMap<WindowId, ShownId>,
        now: MonoTime,
        window: WindowId,
        after: impl FnOnce() -> usize,
    ) -> usize {
        let others: usize = touched
            .iter()
            .filter(|id| **id != window)
            .filter_map(|id| self.pending_publication(*id, before, now))
            .sum();
        let own = touched
            .contains(&window)
            .then(|| self.pending_publication(window, before, now))
            .flatten()
            .unwrap_or(0);
        others + own.max(after())
    }

    /// What window `id`'s publication applies this loop if the loop publishes it: it shows
    /// another revision than `before` (as the loop started), or its configured lane's revision
    /// settles in the loop at `now`; none: nothing of it is published.
    fn pending_publication(
        &self,
        id: WindowId,
        before: &BTreeMap<WindowId, ShownId>,
        now: MonoTime,
    ) -> Option<usize> {
        let w = self.windows.get(&id)?;
        if before.get(&id) == Some(&shown_id(w.entity.current())) {
            w.entity.settling_work(now)
        } else {
            Some(w.entity.publication_work())
        }
    }

    /// What window `id`'s publication applies on the main loop (`playback::publication_work`).
    pub(crate) fn publication_work(&self, id: WindowId) -> usize {
        self.windows.get(&id).map_or_else(
            || publication_work(None, 0),
            |w| w.entity.publication_work(),
        )
    }

    /// `plan` (window `id`'s) less the steps that would ask the layout worker again, for a lane
    /// whose request of the same tree is still on it, with another size, pointer or combination
    /// (CX1-2: asked again first, the lane would take that result as stale, and a window
    /// changing faster than its job runs would show none); whether any was held back. A held
    /// lane is laid out again once its result came, to the window's inputs then. A new
    /// configure (what its lane awaited is gone), a new tree or a proposal shown without the
    /// worker is not held: it asks at once, the result on the worker stale.
    fn hold_for_worker(&self, id: WindowId, plan: Vec<Step>) -> (Vec<Step>, bool) {
        let Some(w) = self.windows.get(&id) else {
            return (plan, false);
        };
        let mut held = false;
        let plan = plan
            .into_iter()
            .filter(|step| {
                let holds = matches!(
                    step,
                    Step::Submit(lane, proposal, size)
                        if w.holds_for_worker(*lane, proposal)
                            && !unchanged(w, *lane, proposal, *size)
                );
                held |= holds;
                !holds
            })
            .collect();
        (plan, held)
    }

    /// Whether `window` waits for the layout worker before it is laid out again: a result of
    /// its waits to be installed, or a lane of its waits for its request's result.
    fn waits_for_worker(&self, window: WindowId) -> bool {
        self.installs.waits(window)
            || self.windows.get(&window).is_some_and(|w| {
                w.on_worker(Lane::Now).is_some() || w.on_worker(Lane::Configured).is_some()
            })
    }

    /// Whether `plan` (window `id`'s) puts on any lane what the lane did not see last.
    fn changes(&self, id: WindowId, plan: &[Step]) -> bool {
        let Some(w) = self.windows.get(&id) else {
            return false;
        };
        plan.iter().any(|step| match step {
            Step::Submit(lane, proposal, size) => !unchanged(w, *lane, proposal, *size),
            Step::LetGo => false,
        })
    }

    /// Lays `id` out again by its `plan`.
    fn relayout(
        &mut self,
        id: WindowId,
        plan: Vec<Step>,
        runner: &dyn LayoutRunner,
        measure: &dyn TextMeasure,
    ) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.dirty = false;
        }
        for step in plan {
            match step {
                Step::LetGo => {
                    if let Some(w) = self.windows.get_mut(&id) {
                        let_go(w, id, runner);
                    }
                }
                Step::Submit(lane, proposal, size) => {
                    self.submit(id, lane, proposal, size, runner, measure);
                }
            }
        }
    }

    /// Puts `proposal` on `window`'s `lane`, within the budget, and lays it out in the loop
    /// or on the worker. On the configured lane, committed or not, a revision whose insets are
    /// not the configure's would show on a size asked with other insets: it asks for a
    /// configure of its own. Past the budget the emergency frame takes its place, its insets
    /// asking for theirs (CP-M6-3 G2-03); so it does for a tree too large for the loop when
    /// no worker runs (m7-plan C16-1).
    fn submit(
        &mut self,
        id: WindowId,
        lane: Lane,
        proposal: Proposal,
        size: WindowSize,
        runner: &dyn LayoutRunner,
        measure: &dyn TextMeasure,
    ) {
        let Some(w) = self.windows.get_mut(&id) else {
            return;
        };
        if unchanged(w, lane, &proposal, size) {
            return;
        }
        let pointer = w.pointer.state();
        let seen = seen(&proposal, size, &pointer);
        let (proposal, seen) = match &proposal {
            Proposal::Laid { presence, .. }
                if presence.place == Place::Worker && !runner.running() =>
            {
                let_go(w, id, runner);
                (Proposal::Emergency, Seen::Emergency)
            }
            _ => (proposal, seen),
        };
        let to = w.entity.holding_with(Some((lane, &proposal)));
        let (proposal, seen) = match self
            .budget
            .exchange(w.holding.plus(w.fading), to.plus(w.fading))
        {
            Ok(()) => {
                w.holding = to;
                (proposal, seen)
            }
            // A window that never showed a decoration, and a configure's revision (which must
            // come for the configure to end), draw the emergency frame (outside the budget);
            // another keeps what it shows (J-4104). What the lane saw is the frame: once the
            // budget has room, a change lays the tree out again.
            Err(_) if !w.ever_decorated || lane == Lane::Configured => {
                let_go(w, id, runner);
                (Proposal::Emergency, Seen::Emergency)
            }
            Err(_) => {
                let_go(w, id, runner);
                return;
            }
        };
        // The frame in place of a tree whose insets asked for the configured lane, on a window
        // already sized within the frame's and waiting on no configure, shows on the now lane:
        // asked again, the same configure would follow each commit.
        let lane = if lane == Lane::Configured
            && !w.entity.waits_for_configure()
            && proposal.insets() == w.entity.sized()
        {
            Lane::Now
        } else {
            lane
        };
        match lane {
            Lane::Now => w.seen_now = Some(seen.clone()),
            Lane::Configured => w.seen_configured = Some(seen.clone()),
        }
        let asks = match lane {
            Lane::Configured => Some(proposal.insets()) != w.entity.configured_insets(),
            // The frame shown at once on a size asked with other insets: a configure of its
            // insets follows on the configured lane, unless one is waited on already (that
            // lane then takes its own).
            Lane::Now => {
                matches!(proposal, Proposal::Emergency)
                    && proposal.insets() != w.entity.sized()
                    && !w.entity.waits_for_configure()
            }
        };
        if asks {
            w.entity.ask_configure(proposal.insets());
            self.configures.push(id);
            if lane == Lane::Now {
                w.seen_configured = Some(seen);
                w.entity.propose(Lane::Configured, Proposal::Emergency);
            }
        }
        let job = match &proposal {
            Proposal::Laid {
                tree,
                combination,
                presence,
                facts,
                ..
            } => Some((
                presence.place,
                RevisionJob::new(
                    Arc::clone(tree.arc()),
                    *combination,
                    pointer,
                    facts.clone(),
                    size,
                    w.entity.current().revision().cloned(),
                ),
            )),
            _ => None,
        };
        let Proposed::Waits(token) = w.entity.propose(lane, proposal) else {
            return;
        };
        let Some((place, job)) = job else {
            return;
        };
        let key = EntityKey {
            window: id,
            generation: token.generation,
            lane,
        };
        if place == Place::Frame {
            // The worker builds this lane no more: what it kept of it goes.
            if std::mem::take(&mut w.worker.lane(lane).keeps) {
                runner.release(&key);
            }
            let built = job.build(measure, &mut w.kept);
            // Built in the loop, it is not prepared: its publication is worked out there.
            let _installed = w.entity.install(token, built, None);
            return;
        }
        match runner.request(key, token.request, job) {
            Ok(()) => {
                *w.worker.lane(lane) = WorkerLane {
                    keeps: true,
                    sent: Some(token),
                };
            }
            Err(why) => {
                // Never built in the loop (4.25–13.98 ms): the lane waits on with what it
                // shows, and the window is laid out again next loop, its newest request asked
                // for.
                tracing::debug!(%why, window = %id, "a large decoration asks the layout worker again next loop");
                match lane {
                    Lane::Now => w.seen_now = None,
                    Lane::Configured => w.seen_configured = None,
                }
                self.refused.push(id);
            }
        }
    }
}

/// A step of laying a window out again.
enum Step {
    /// Its selections are let go (it draws no tree).
    LetGo,
    /// A lane's proposal for a window of a size.
    Submit(Lane, Proposal, WindowSize),
}

/// `plan` in its lanes' parts, in order: each part ends with its lane's submit (a let-go goes
/// with the submit after it), so that each lane is laid out as a unit of its own.
fn by_lane(plan: Vec<Step>) -> Vec<Vec<Step>> {
    let mut parts = Vec::new();
    let mut part = Vec::new();
    for step in plan {
        let submits = matches!(step, Step::Submit(..));
        part.push(step);
        if submits {
            parts.push(std::mem::take(&mut part));
        }
    }
    if !part.is_empty() {
        parts.push(part);
    }
    parts
}

/// Whether `w`'s `lane` saw `proposal` for `size` last (with the pointer where it is now): put
/// on it again, it changes nothing.
fn unchanged<S: PartialOrd + Copy>(
    w: &UiWindow<S>,
    lane: Lane,
    proposal: &Proposal,
    size: WindowSize,
) -> bool {
    let seen = seen(proposal, size, &w.pointer.state());
    match lane {
        Lane::Now => w.seen_now.as_ref() == Some(&seen),
        Lane::Configured => {
            w.seen_configured.as_ref() == Some(&seen) && w.entity.configured_has_work()
        }
    }
}

/// The keys of `window`'s lanes on the layout worker in its mapping `generation`.
fn lane_keys(window: WindowId, generation: u64) -> [EntityKey; 2] {
    [Lane::Now, Lane::Configured].map(|lane| EntityKey {
        window,
        generation,
        lane,
    })
}

/// Lets go of every selection kept for `w` (window `id`), while it draws none of a tree or its
/// tree is refused: the loop's, and those the worker keeps of its lanes (released in order
/// with the lanes' requests).
fn let_go<S: PartialOrd + Copy>(w: &mut UiWindow<S>, id: WindowId, runner: &dyn LayoutRunner) {
    w.kept.let_go();
    for key in lane_keys(id, w.entity.generation()) {
        if std::mem::take(&mut w.worker.lane(key.lane).keeps) {
            runner.release(&key);
        }
    }
}

/// The configure `w` waited on is committed (or timed out): its states and mode hold now.
fn configure_done<S: PartialOrd + Copy>(w: &mut UiWindow<S>) {
    w.atoms.commit();
    if let Some((decorated, size)) = w.configured.take() {
        w.decorated = decorated;
        w.size = size;
    }
}

/// A configure's deadline from `now`.
fn deadline(now: MonoTime) -> MonoTime {
    now.checked_add(crate::wm::txn::TIMEOUT).unwrap_or(now)
}

fn sync_pointer_atoms<S>(w: &mut UiWindow<S>) {
    let (hovered, pressed) = (w.pointer.hovered(), w.pointer.pressed());
    w.atoms.set(StateAtom::Hovered, hovered);
    w.atoms.set(StateAtom::Pressed, pressed);
}

/// What a lane of `w` aims at with `states`, before its tree is selected.
enum Aim {
    /// No decoration.
    Bare,
    /// The emergency frame.
    Emergency,
    /// A tree in a combination.
    Tree {
        tree: WindowTree,
        declared: Option<Declared>,
        facts: OwnedFacts,
        combination: Combination,
    },
}

impl Aim {
    /// The insets it shows with.
    fn insets(&self) -> Insets {
        match self {
            Self::Bare => Insets::default(),
            Self::Emergency => EMERGENCY_INSETS,
            Self::Tree {
                tree, combination, ..
            } => tree.insets(*combination),
        }
    }
}

/// What `w` aims at with `states`, decorated or not: no decoration (its client's, or
/// fullscreen), the tree it draws (its hand-over's, its slot's, kokeWM's own) in the
/// combination of `states` (its matchers' values in `matches`), or the emergency frame.
fn aim<S>(
    places: &Places,
    own: Option<&WindowTree>,
    id: WindowId,
    w: &UiWindow<S>,
    matches: &mut MatchCache,
    states: StateSet,
    decorated: bool,
) -> Aim {
    if !decorated || states.contains(StateAtom::Fullscreen) {
        return Aim::Bare;
    }
    let (tree, declared) = if let Some(hold) = &w.hold {
        (&hold.tree, Some(hold.declared))
    } else if let Some(place) = w.slot.and_then(|slot| places.get(slot)) {
        let tree = places
            .tree(place.id, bridge::policy_window(id))
            .unwrap_or(&place.tree);
        (
            tree,
            Some(Declared {
                slot: place.id,
                revision: place.revision,
            }),
        )
    } else if let Some(own) = own {
        (own, None)
    } else {
        return Aim::Emergency;
    };
    let facts = w.atoms.facts(states);
    let combination = matches.combination(tree.space(), &facts);
    Aim::Tree {
        tree: tree.clone(),
        declared,
        facts: OwnedFacts::of(&facts),
        combination,
    }
}

/// What `w` would show with `states`, decorated or not ([`aim`]): its tree in the combination,
/// counted from its `present` markers alone (not selected: a large tree is selected by the
/// worker; a kept count of the same tree and combination: `precount`).
fn target<S>(
    places: &Places,
    own: Option<&WindowTree>,
    id: WindowId,
    w: &mut UiWindow<S>,
    states: StateSet,
    decorated: bool,
) -> Proposal {
    let mut matches = std::mem::take(&mut w.matches);
    let aim = aim(places, own, id, w, &mut matches, states, decorated);
    w.matches = matches;
    match aim {
        Aim::Bare => Proposal::Bare,
        Aim::Emergency => Proposal::Emergency,
        Aim::Tree {
            tree,
            declared,
            facts,
            combination,
        } => Proposal::Laid {
            presence: w.precount.of(&tree, combination),
            tree,
            combination,
            facts,
            declared,
        },
    }
}

/// The tree a revision is of (by its address) and the combination it shows.
fn tree_combination(revision: &UiSceneRevision) -> (usize, u8) {
    (
        std::ptr::from_ref(revision.tree()) as usize,
        revision.combination(),
    )
}

/// What `proposal` is of, for a window of `size` with the pointer on `pointer`'s nodes.
fn seen(proposal: &Proposal, size: WindowSize, pointer: &koke_ui::PointerState) -> Seen {
    match proposal {
        Proposal::Bare => Seen::Bare,
        Proposal::Emergency => Seen::Emergency,
        Proposal::Laid {
            tree,
            combination,
            facts,
            declared,
            ..
        } => Seen::Laid {
            tree: Arc::as_ptr(tree.arc()) as usize,
            combination: combination.0,
            hovered: pointer.hovered.clone(),
            pressed: pointer.pressed.clone(),
            facts: facts.clone(),
            under: Arc::clone(tree.under()),
            size,
            declared: *declared,
        },
    }
}

mod installs;
pub(crate) mod kept;
mod precount;

#[cfg(test)]
mod tests;
