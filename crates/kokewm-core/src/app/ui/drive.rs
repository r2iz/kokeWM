// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows' decorations as the app drives them (m6-plan U5's wiring, 4.2, 4.3a, 4.11,
//! 4.12; judgment-log J-4249): what `State` tells [`UiWindows`] of its windows, what each
//! loop runs, and what goes back to the clients, the policy, the hit path and the draw path.
//!
//! | `State` | Tells the decorations |
//! |---|---|
//! | a toplevel's first commit (and the first after an unmap), before its placement | the window maps ([`UiWindows::map`]): its title, app id and parent; its states and mode come with its configures |
//! | its commits | its title and app id, the configure it committed, its size |
//! | its unmap, its role going | it unmaps |
//! | the policy's focus, a refused activation, an interactive move or resize | the atoms |
//! | a configure's size | the insets of the states it asks for ([`UiWindows::insets_for`]) |
//! | a batch that changed the policy's UI, a welcome of a host without one, a handover, GiveUp | the declarations; the answers to the rebuild notices |
//! | the host's connection closed | the host is gone |
//! | the pointer on a decoration, a button | hover, press, the drag or the click |
//!
//! | Once a loop ([`State::run_decorations`]) | |
//! |---|---|
//! | the pointer | given to what is under it, if a commit since may have changed that (`State::settle_pointer`) |
//! | the configures sent since | each window's newest ([`UiWindows::configure`]): its states, mode, size and serial |
//! | the loop's UI clock (`ui_clock`) | started with the loop's decoration work: the main thread's CPU time its installs, layouts and publication share, each unit after the first started only if its estimate fits, by the rates the loops before learned (kept with the CPU) |
//! | the layout worker (`layouts::worker`) | sent what the text worker's polls learned since, in order (its copy of the measures); started at the loop after a tree first asked for it, started anew if its thread ended (the windows then ask again for what they waited for), its copy restarted if it missed a note (the windows then laid out again) |
//! | [`UiWindows::run_on`] | with the layout worker (if it cannot run, the trees it would build draw the emergency frame), the texts of the trees the loop builds measured by the draw path's measure; the runs the worker's results estimated asked for as the loop's are |
//! | [`Ran::configures`] | a configure of the frame's size inside the new insets goes out, then [`UiWindows::configured`] with its serial |
//! | [`Ran::published`] | one unit of the UI clock, after the installs and layouts that made it (their revisions are the hit path's already: it does not wait): the motion moves from the revision before (`playback`), as the worker prepared it over that revision for a tree too large for the loop ([`UiWindows::take_prepared`]: the loop walks only what changed); the images its trees name are pinned (read again only of a tree not pinned before), the draw path keeps the nodes it still has (looked for only when its trees changed), the frame follows the new insets, the pointer is hit again |
//! | the emergency frames | each window that shows one is laid out again if what it shows changed (`emergency::frames`), and published as a tree's revision is |
//! | then | the rebuild notices (after the loop's world updates), the motion settles: the windows whose nodes faded out let go of what they held (their part of the budget, the pins of the images only those nodes named, the draw path's ids and texts); the revisions released on the loop's thread go to the layout worker to be dropped there (`revision::DeferredDrops`) |
//! | the log | the tallies the run closed ([`Ran::declared`], [`Ran::settled`], [`Ran::switched`]: `app::ui::tally`), as S11's report reads them; a loop where one unit alone took more than the UI share (`ui_clock::Spent::overran`) is counted and told at debug |
//!
//! kokewm's log tells, for S11's report (m6-s11 2.1), what the decorations took and what it
//! cost: a declaration that changed the policy's UI (its slots' revisions, the windows whose
//! slot reads the title), each tally the run closed, each rebuild notice (what it tells anew)
//! and each answer (whether it ended its notice). A window is named by its id (`WindowId`'s
//! `Display`: slot and generation), never by its title or app id. The answers come one line
//! each from the host's messages, so a window writes at most `app::policy::HOST_LINES` of
//! them a period; the rest are counted and told in one line at the window's next answer after
//! the period, or as the window unmaps or the host goes (J-5088 (1); S11's report fails its
//! count of them if any were held back).
//!
//! Where a window shows the emergency frame (no tree of a slot or of kokeWM's own, or past
//! the budget), its frame is laid out from `app::ui::emergency`'s tree for what the window
//! shows (`emergency::frames`: its size, focus, maximize, title and the pointer's nodes), once
//! a loop and before each frame (the pointer then hit again against the new boxes before it
//! is drawn), and the draw and hit paths read it as they read a tree's (m6-plan U6); it has no
//! motion of the playback's.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use koke_policy::ui::{PatchedWindow, RebuildAnswer, ToldNotices, UiDeclarations};
use koke_time::{Clock, MonoTime};
use koke_ui::{Edges, Tree, UiPoint, WindowSize};
use smithay::desktop::Window;
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as XdgMode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::Resource;
use smithay::utils::Serial;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{ToplevelState, ToplevelSurface, XdgToplevelSurfaceData};

use super::atoms::WindowStates;
use super::emergency::frames::{EmergencyFrames, FrameFacts};
use super::entity::Shown;
use super::last_good::{DefaultStage, LastGood, LastGoodCounts, Limits};
use super::layouts::LayoutRunner;
use super::layouts::worker::{MeasureSource, WorkerRunner};
use super::paint::decorations::{UiPaint, UiShows};
#[cfg(test)]
use super::playback::Animated;
use super::playback::{PlayCounts, Playback};
use super::pointer::{Clicked, Drag, HitPoint};
use super::revision::{DeferredDrops, HeldTree, UiSceneRevision};
use super::tally::DeclarationSettled;
use super::ui_clock::{CpuTime, Spent, UI_SHARE, UiClock, UnitKind, UnitRates};
use super::windows::{Configure, Mapped, PointerAction, Ran, UiCounts, UiWindows};
use crate::app::State;
use crate::app::client::ClientCaps;
use crate::app::line_budget::{Held, LineBudget};
use crate::app::policy::images::ImagePins;
use crate::app::policy::{HOST_LINES, HOST_LINES_PERIOD};
use crate::capture::Names;
use crate::decor::{Insets, Part};
use crate::wm::WindowId;
use crate::wm::interactive::{Interaction, ResizeEdges};

/// How long a loop with work left waits for the next (the layout worker's results, the
/// notices past a loop's; inferred).
const BUSY_WAIT: std::time::Duration = std::time::Duration::from_millis(4);

/// Every window's decoration as `State` drives it (the tables of
/// [`self`](crate::app::ui::drive)).
#[derive(Default)]
pub(crate) struct UiDrive {
    windows: UiWindows<Serial>,
    runner: WorkerRunner,
    play: Playback,
    /// The newest configure of each window the decorations were told of, with the states
    /// and the mode it asked for.
    told: BTreeMap<WindowId, Told>,
    /// The images each window's live trees name.
    pins: BTreeMap<WindowId, WindowPins>,
    /// The images kokeWM's own tree (the copy's default stage) names, while it is its own: a
    /// window may draw it whenever no slot matches it, with no host to name them again
    /// (CP-M6-R R2-1).
    own_pins: Option<ImagePins>,
    /// The window whose decoration the pointer is on.
    hovered: Option<WindowId>,
    /// The window a button was pressed on the decoration of, until its release.
    pressed: Option<WindowId>,
    /// The windows in an interactive move, and in an interactive resize.
    moving: BTreeSet<WindowId>,
    resizing: BTreeSet<WindowId>,
    /// Work was left for later loops.
    busy: bool,
    /// An atom changed since the decorations last ran (a shared window's look, in the flush).
    behind: bool,
    /// kokeWM's copy of the policy's UI (none: the session keeps none).
    last_good: Option<LastGood>,
    /// The emergency frames of the windows that show one, laid out.
    emergency: EmergencyFrames,
    /// The lines of the host's answers, a budget a window (J-5088 (1)).
    answer_lines: AnswerLines,
    /// The CPU the loop's UI clock reads, and what its units take on it.
    cpu: UiCpu,
    /// The loops where one unit alone took more than the UI share.
    clock_exceptions: u64,
    /// What the last loop's UI work took (the measurements read it).
    #[cfg(test)]
    last_spent: Option<Spent>,
    /// What each loop's UI work took, while the measurements record it.
    #[cfg(test)]
    spent_log: Option<Vec<Spent>>,
    /// The revisions released on the loop's thread, for the layout worker to drop.
    released: LoopDrops,
}

/// The revisions released on the loop's thread (the thread that made the drive), until a loop
/// hands them to the layout worker.
struct LoopDrops(DeferredDrops);

impl Default for LoopDrops {
    fn default() -> Self {
        Self(DeferredDrops::begin())
    }
}

/// The images a window's live trees name, pinned, and the trees they were read of (each with
/// its keys): a publication reads only the trees not read before. A tree may outlive here
/// every other holder (a lane's proposal pinned, then let go of): it is let go of off the loop,
/// as a declaration's is (`revision::HeldTree`).
#[derive(Debug, Default)]
struct WindowPins {
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "held only: the pins keep the images in the store while they live"
        )
    )]
    pins: Option<ImagePins>,
    trees: Vec<HeldTree>,
}

/// The CPU the loop's UI clock reads: the main thread's; in this crate's unit tests, one
/// that stands still unless the test sets one (their loops are a debug build's, and the
/// fixture's settle does not wait for work left to later loops).
struct UiCpu {
    cpu: Rc<dyn CpuTime>,
    /// What the loops' units taught of their time on it (J-5816 (a)).
    rates: UnitRates,
}

impl UiCpu {
    /// The loop's UI clock, from now.
    fn clock(&self) -> UiClock {
        UiClock::with_rates(Rc::clone(&self.cpu), self.rates)
    }
}

impl Default for UiCpu {
    /// The calling thread's CPU on the seeds (in the unit tests, a CPU that stands still and
    /// rates on which nothing takes time).
    fn default() -> Self {
        #[cfg(test)]
        let (cpu, rates) = (
            Rc::new(super::ui_clock::fake::ManualCpu::default()),
            UnitRates::free(),
        );
        #[cfg(not(test))]
        let (cpu, rates) = (Rc::new(super::ui_clock::ThreadCpu), UnitRates::default());
        Self { cpu, rates }
    }
}

/// The lines of the host's answers to the rebuild notices: [`HOST_LINES`] a window a
/// [`HOST_LINES_PERIOD`], the rest counted by whether they ended their notice and told in
/// one line as the window or the host goes, or at the window's next line after the period.
#[derive(Debug)]
struct AnswerLines(LineBudget<WindowId, bool>);

impl Default for AnswerLines {
    fn default() -> Self {
        Self(LineBudget::new(HOST_LINES, HOST_LINES_PERIOD))
    }
}

/// Logs what `window`'s answers' lines held back.
fn tell_answers_held(window: WindowId, held: &Held<bool>) {
    tracing::info!(
        window = %window,
        taken = held.of(true),
        not_taken = held.of(false),
        "kokeWM held back lines of the policy's answers of a window's rebuilds"
    );
}

impl std::fmt::Debug for UiDrive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiDrive")
            .field("counts", &self.windows.counts())
            .field("clock_exceptions", &self.clock_exceptions)
            .finish_non_exhaustive()
    }
}

/// A configure the decorations were told of.
#[derive(Copy, Clone, Debug)]
struct Told {
    serial: Serial,
    states: WindowStates,
    decorated: bool,
}

impl Told {
    fn of(sent: &Configure<Serial>) -> Self {
        Self {
            serial: sent.serial,
            states: sent.states,
            decorated: sent.decorated,
        }
    }

    /// Whether `sent` asks for the window states and mode this one asked for.
    fn asks_as(&self, sent: &Configure<Serial>) -> bool {
        self.states == sent.states && self.decorated == sent.decorated
    }
}

/// The draw path's text measures, as the layout worker's copy follows them.
impl<T: Clone> MeasureSource for UiPaint<T> {
    fn take_notes(&mut self) -> Vec<super::text_cache::measure::MeasureNote> {
        self.take_measure_notes()
    }

    fn copy(&self) -> super::text_cache::measure::MeasureCopy {
        self.measure_copy()
    }
}

/// What the draw path draws of a window's decoration at a frame's target presentation time
/// (the tests' view of what [`MotionsAt`] hands the draw path).
#[cfg(test)]
pub(crate) struct DecorationDrawn<'a> {
    /// The revision shown (the hit path's too).
    pub(crate) revision: &'a UiSceneRevision,
    /// Its draw-only motion (`None`: at rest: its scene as published).
    pub(crate) motion: Option<Animated<'a>>,
    /// The revisions that nodes left, each with what draws those nodes alone as they fade,
    /// over the shown revision.
    pub(crate) fading: Vec<(&'a UiSceneRevision, Animated<'a>)>,
}

/// The playback's motion of the windows' decorations at a frame's target time, as the draw
/// path takes it.
pub(crate) struct MotionsAt<'a> {
    play: &'a Playback,
    t: MonoTime,
}

impl crate::app::ui::paint::frames::UiMotions for MotionsAt<'_> {
    fn motion(&self, window: WindowId) -> Option<Box<dyn koke_ui::Animator + '_>> {
        self.play
            .animator(window, self.t)
            .map(|a| Box::new(a) as Box<dyn koke_ui::Animator + '_>)
    }

    fn scene(
        &self,
        window: WindowId,
        revision: &UiSceneRevision,
    ) -> Option<std::sync::Arc<koke_ui::UiScene>> {
        self.play.scene(window, revision, self.t)
    }

    fn fading(&self, window: WindowId) -> Vec<(&UiSceneRevision, Box<dyn koke_ui::Animator + '_>)> {
        self.play
            .fading(window, self.t)
            .into_iter()
            .map(|(revision, a)| (revision, Box::new(a) as Box<dyn koke_ui::Animator + '_>))
            .collect()
    }
}

impl UiDrive {
    /// The rebuild notices the host was told of.
    pub(crate) fn notices(&self) -> &impl ToldNotices {
        &self.windows
    }

    /// How many revisions released on the loop's thread wait for a loop to let go of them.
    #[cfg(test)]
    pub(crate) fn released_kept(&self) -> usize {
        self.released.0.kept()
    }

    /// Whether window `id`'s decoration pins images.
    #[cfg(test)]
    pub(crate) fn pins_images(&self, id: WindowId) -> bool {
        self.pins.get(&id).is_some_and(|p| p.pins.is_some())
    }

    /// The motion of the decorations at `t` (a frame's target presentation time).
    pub(crate) fn motions_at(&self, t: MonoTime) -> MotionsAt<'_> {
        MotionsAt {
            play: &self.play,
            t,
        }
    }
}

/// The counts `kokectl debug ui` shows of the decorations.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DecorationCounts {
    /// The entities' holdings and refusals.
    pub(crate) windows: UiCounts,
    /// The motion's.
    pub(crate) motion: PlayCounts,
    /// The decorations' pieces the draw path left out of frames for their draw operations.
    pub(crate) cut: u64,
    /// The text shadows' masks not made for one raster's bounds (m8-plan 3.1).
    pub(crate) text_shadows_dropped: u64,
    /// The last good copy's (`None`: the session keeps none).
    pub(crate) last_good: Option<LastGoodCounts>,
}

impl State {
    /// Window `id` maps (its first commit, or the first after an unmap): its decoration's
    /// entity starts, before its first configure's size asks for its insets.
    pub(crate) fn decoration_mapped(&mut self, id: WindowId, toplevel: &ToplevelSurface) {
        let facts = self.client_facts(toplevel);
        let xwayland = Resource::client(toplevel.wl_surface())
            .is_some_and(|client| ClientCaps::of(&client).contains(ClientCaps::XWAYLAND));
        let (states, decorated, size) = toplevel
            .with_pending_state(|s| (window_states(s), server_side(s), window_size(s.size)));
        self.ui.told.remove(&id);
        self.ui.windows.map(
            id,
            &Mapped {
                app_id: &facts.app_id,
                title: &facts.title,
                dialog: facts.parent.is_some(),
                // The satellite's connection is marked as its (J-4280).
                xwayland,
                decorated,
                size,
                states,
                insets: koke_ui::Insets::default(),
            },
        );
        self.ui.play.unmapped(id);
    }

    /// Window `id`'s decoration atoms now, if it is mapped.
    #[cfg(test)]
    pub(crate) fn decoration_atoms(&self, id: WindowId) -> Option<koke_ui::StateSet> {
        self.ui.windows.atoms_now(id)
    }

    /// Window `id` mapped in the window manager (the policy's world shows it from now on):
    /// its rebuild notices go out.
    pub(crate) fn decoration_seen(&mut self, id: WindowId) {
        self.ui.windows.policy_sees(id);
    }

    /// Window `id` unmapped, or its role went: its decoration goes, and the lines the host's
    /// answers and patches of it held back are told (its next mapping starts afresh).
    pub(crate) fn decoration_unmapped(&mut self, id: WindowId) {
        if let Some(held) = self.ui.answer_lines.0.forget(&id) {
            tell_answers_held(id, &held);
        }
        self.policy_window_unmapped(id);
        self.ui.windows.unmap(id, &self.ui.runner);
        self.ui_paint.forget_window(id);
        self.ui.play.unmapped(id);
        self.ui.told.remove(&id);
        self.ui.pins.remove(&id);
        self.ui.moving.remove(&id);
        self.ui.resizing.remove(&id);
        if self.ui.hovered == Some(id) {
            self.ui.hovered = None;
        }
        if self.ui.pressed == Some(id) {
            self.ui.pressed = None;
        }
    }

    /// The window manager knows what window `id`'s client calls it now: so does its decoration.
    pub(crate) fn decoration_follows_names(&mut self, id: WindowId) {
        if let Some(facts) = self.windows.facts(id) {
            (self.ui.windows).set_names(id, &facts.app_id, &facts.title);
        }
    }

    /// Window `id` committed, and the window manager knows what its client says about it: its
    /// title and app id, the configure it took, its size.
    pub(crate) fn decoration_follows_commit(&mut self, id: WindowId, toplevel: &ToplevelSurface) {
        self.decoration_follows_names(id);
        self.follow_sent_configure(id, toplevel);
        let acked = toplevel.with_cached_state(|s| s.last_acked.as_ref().map(|c| c.serial));
        if let Some(acked) = acked {
            self.ui.windows.committed(id, acked);
        }
        if let Some(record) = self.windows.get(id) {
            let size = crate::app::windows::geometry_size(record.window());
            self.ui.windows.resized(
                id,
                WindowSize {
                    width: round(size.w()),
                    height: round(size.h()),
                },
            );
        }
    }

    /// The policy's focus moved from `before` to `now`.
    pub(crate) fn decoration_focus(&mut self, before: Option<WindowId>, now: Option<WindowId>) {
        let t = self.clock.now();
        for (id, focused) in [(before, false), (now, true)] {
            if let Some(id) = id {
                self.ui.windows.focus(id, focused);
                self.ui.play.focus(id, focused, t);
            }
        }
    }

    /// kokeWM refused an activation of window `id`.
    pub(crate) fn decoration_activation_refused(&mut self, id: WindowId) {
        self.ui.windows.activation_refused(id);
    }

    /// Window `id`'s interactive move or resize started (`on`) or ended.
    pub(crate) fn decoration_interactive(
        &mut self,
        id: WindowId,
        interaction: Interaction,
        on: bool,
    ) {
        let now = self.clock.now();
        match interaction {
            Interaction::Move => {
                self.ui.windows.set_moving(id, on);
                if on {
                    self.ui.moving.insert(id);
                } else {
                    self.ui.moving.remove(&id);
                    self.ui.play.dragged(id, None, now);
                }
            }
            Interaction::Resize(_) => {
                self.ui.windows.set_resizing(id, on);
                if on {
                    self.ui.resizing.insert(id);
                } else {
                    self.ui.resizing.remove(&id);
                    self.ui.play.resized(id, None, now);
                }
            }
        }
    }

    /// Window `id` wears (`on`) or no longer wears its decoration's Captured look
    /// (`app::capture`'s shared windows): an atom no configure carries, told to no host. It
    /// turns in the loop's flush, after the decorations ran: they are behind until they run
    /// again ([`Self::decorations_behind`]).
    pub(crate) fn decoration_captured(&mut self, id: WindowId, on: bool) {
        if self.ui.windows.set_captured(id, on) {
            self.ui.behind = true;
        }
    }

    pub(in crate::app) fn poll_window_icons(&mut self) -> bool {
        let (completed, availability) = self.ui_paint.icons.poll();
        for (id, has_icon) in availability {
            self.ui.behind |= self.ui.windows.set_has_icon(id, has_icon);
        }
        completed
    }

    /// Whether a decoration's atom changed since the decorations last ran (a shared window's
    /// look, which turns in the flush): the loop owner then iterates again, whose decorations
    /// lay the window out, as the capture indicator's badge does (`app::capture::indicator`).
    pub(crate) fn decorations_behind(&self) -> bool {
        self.ui.behind
    }

    /// The interactions on the decorations are cancelled (the session locked, the VT left):
    /// their bindings go back still.
    pub(crate) fn decorations_cancelled(&mut self) {
        let now = self.clock.now();
        self.ui.play.cancelled(now);
    }

    /// The insets a configure of `window` (to the states and mode it is configured with
    /// next) carries, if the decorations know it.
    pub(crate) fn decoration_insets_for(&self, window: &Window) -> Option<Insets> {
        let id = self.window_of_window(window)?;
        let toplevel = window.toplevel()?;
        let (states, decorated) =
            toplevel.with_pending_state(|s| (window_states(s), server_side(s)));
        self.ui.windows.shown(id)?;
        Some(Insets::from(
            self.ui.windows.insets_for(id, states, decorated),
        ))
    }

    /// The insets around window `id` as its decoration shows now, if it shows a tree's
    /// (`None`: no decoration of the policy's or kokeWM's own tree: the emergency frame's are
    /// `app::decoration`'s).
    pub(crate) fn decoration_shown_insets(&self, id: WindowId) -> Option<Insets> {
        self.ui
            .windows
            .revision(id)
            .map(|r| Insets::from(r.insets()))
    }

    /// Whether window `id` shows a laid-out decoration: a tree's or its emergency frame
    /// (the draw and hit paths are the UI's).
    pub(crate) fn decoration_is_ui(&self, id: WindowId) -> bool {
        self.decoration_revision(id).is_some()
    }

    /// The revision the hit path reads of window `id`'s decoration: its tree's, or its
    /// emergency frame's once laid out.
    pub(crate) fn decoration_revision(&self, id: WindowId) -> Option<&UiSceneRevision> {
        match self.ui.windows.shown(id)? {
            Shown::Emergency => self.ui.emergency.revision(id),
            shown => shown.revision(),
        }
    }

    /// Whether window `id` shows the emergency frame.
    pub(crate) fn shows_emergency_frame(&self, id: WindowId) -> bool {
        matches!(self.ui.windows.shown(id), Some(Shown::Emergency))
    }

    /// The policy's decoration of window `id` at `at` on the desktop: its slot and the nodes
    /// there, from the topmost to the root (none off a decoration the policy declared, or
    /// over its client area). A cursor's hover scope reads it from what is under the pointer
    /// now, not from the hover its last motion left (m6-plan 4.8, `app::cursor::declared`;
    /// CP-M6-4 H3-2).
    pub(crate) fn policy_nodes_hovered_at(
        &self,
        id: WindowId,
        at: koke_geom::Point<f64, koke_geom::GlobalLogical>,
    ) -> Option<(
        koke_policy::contract::UiSlotId,
        Vec<koke_policy::contract::ui::UiNodeId>,
    )> {
        let Some(Shown::Decorated {
            declared: Some(declared),
            ..
        }) = self.ui.windows.shown(id)
        else {
            return None;
        };
        let p = self.decoration_hit_point(id, at)?;
        let hovered = p.hovered(self.decoration_revision(id)?.hits());
        (!hovered.is_empty()).then(|| {
            let nodes = hovered.into_iter().rev().map(super::convert::ui_node_id);
            (declared.slot, nodes.collect())
        })
    }

    /// kokeWM's own tree for the windows no slot matches, as the copy's default stage gives
    /// it (none: the emergency frame), for the GPU tests and the measurements.
    #[cfg(test)]
    pub(crate) fn set_own_decoration(&mut self, tree: Option<std::sync::Arc<Tree>>) {
        self.ui.windows.set_own(tree);
    }

    /// The policy's UI changed but for a batch (a welcome, a handover, GiveUp, kokeWM's copy
    /// read): logged when the windows take something new of it.
    pub(crate) fn decorations_declared(&mut self) {
        let now = self.clock.now();
        let declared = self.policy_ui().clone();
        if self.ui.windows.declarations(&declared, now) {
            self.log_declared(&declared);
        }
    }

    /// [`Self::decorations_declared`] of a batch that applied the windows' patches `patched`, in
    /// this order.
    pub(crate) fn decorations_batch(&mut self, patched: &[PatchedWindow]) {
        let now = self.clock.now();
        let declared = self.policy_ui().clone();
        if self.ui.windows.batch(&declared, patched, now) {
            self.log_declared(&declared);
        }
    }

    /// A batch applied the windows' patches `patched`, in this order, and the policy's UI is as
    /// it was.
    pub(crate) fn decorations_made_again(&mut self, patched: &[PatchedWindow]) {
        self.ui.windows.made_again(patched);
    }

    fn log_declared(&self, declared: &UiDeclarations) {
        let slots: Vec<String> = declared
            .slots()
            .map(|(slot, revision, _)| format!("{}@{revision}", slot.0))
            .collect();
        let revisions = if slots.is_empty() {
            "none".to_owned()
        } else {
            slots.join(",")
        };
        tracing::info!(
            slots = slots.len(),
            %revisions,
            title_windows = self.ui.windows.title_readers(),
            "the decorations take the policy's UI"
        );
    }

    /// kokeWM's own UI applies for `cause` (the policy's declarations are its own, none):
    /// the stage its windows draw is logged, if the session keeps a copy.
    pub(crate) fn decorations_own_apply(&self, cause: super::last_good::OwnCause) {
        if self.ui.last_good.is_some() {
            LastGood::own_applies(cause, self.ui.windows.has_own());
        }
    }

    /// The session starts with its state directory `state`: kokeWM's copy of the policy's UI
    /// is read (its now stage is the policy's declarations until a host declares, its default
    /// stage kokeWM's own tree) and kept from now on (`app::ui::last_good`). A session without
    /// one (a test's, `--config-dir` alone) keeps no copy.
    pub(crate) fn start_last_good(&mut self, state: Option<&std::path::Path>) {
        let Some(state) = state else {
            tracing::info!("no state directory: kokeWM keeps no copy of the policy's UI");
            return;
        };
        self.start_declared_copy(state);
        let (last_good, restored) = LastGood::open(Some(state), &self.census, Limits::PLAN);
        let images: Vec<_> = restored
            .now
            .iter()
            .flat_map(|stage| stage.images.iter().cloned())
            .collect();
        let ui = restored.start();
        self.restore_policy_ui(images, ui);
        if let Some(stage) = &restored.default {
            self.take_default_stage(stage);
        }
        self.ui.last_good = Some(last_good);
        self.decorations_declared();
    }

    /// A batch of the policy's changed its UI: kokeWM's copy of it is written a second later.
    pub(crate) fn decorations_batch_changed(&mut self) {
        let now = self.clock.now();
        if let Some(last_good) = &mut self.ui.last_good {
            last_good.changed(now);
        }
    }

    /// The policy's UI is about to become kokeWM's own without a batch of the host's (a
    /// handover, GiveUp, a welcome of a host without a UI): a write of the copy still due
    /// keeps the host's sets of this moment (`LastGood::freeze`; J-4366).
    pub(crate) fn freeze_last_good(&mut self) {
        let Some(mut last_good) = self.ui.last_good.take() else {
            return;
        };
        last_good.freeze(&self.policy_copy_source());
        self.ui.last_good = Some(last_good);
    }

    /// Once a loop: the copy's writes (a due one goes, an ended one's default stage is
    /// kokeWM's own tree from now on).
    fn follow_last_good(&mut self, now: MonoTime) {
        let Some(mut last_good) = self.ui.last_good.take() else {
            return;
        };
        let taken = last_good.poll(now, &self.policy_copy_source());
        self.ui.last_good = Some(last_good);
        if let Some(stage) = taken {
            self.take_default_stage(&stage);
        }
    }

    /// kokeWM's own tree is `stage`'s from now on: its images are declared and pinned while
    /// it is (in place of the stage's before). A stage whose images the store does not take
    /// leaves the tree and the pins before (at the start: the emergency frame), with a WARN.
    fn take_default_stage(&mut self, stage: &DefaultStage) {
        self.restore_policy_images(stage.checked.images.iter().cloned());
        let keys = stage.tree.image_keys();
        let Some(pins) = self.pin_policy_images(keys.iter().map(Vec::as_slice)) else {
            tracing::warn!(
                images = keys.len(),
                "kokeWM keeps its own decoration before: the store does not hold the images of its copy's default stage"
            );
            return;
        };
        self.ui.own_pins = Some(pins);
        self.ui
            .windows
            .set_own(Some(std::sync::Arc::clone(&stage.tree)));
    }

    /// The windows' decorations as `kokectl debug ui` shows them.
    pub(crate) fn decoration_windows(&self) -> &UiWindows<Serial> {
        &self.ui.windows
    }

    /// The policy answered rebuild notices: each logged with whether it ended its notice,
    /// within a window's budget of lines (`AnswerLines`).
    pub(crate) fn decorations_answered(&mut self, answers: &[RebuildAnswer]) {
        let now = self.clock.now();
        for answer in answers {
            if let Some(window) = self.window_of_policy(answer.window) {
                let taken =
                    (self.ui.windows).rebuild_answered(answer.slot, window, answer.rebuild_id);
                let line = self.ui.answer_lines.0.line(window, taken, now);
                if let Some(held) = &line.held {
                    tell_answers_held(window, held);
                }
                if !line.write {
                    continue;
                }
                tracing::info!(
                    slot = answer.slot.0,
                    window = %window,
                    rebuild_id = answer.rebuild_id,
                    taken,
                    "the policy answered a rebuild of a window's decoration"
                );
            }
        }
    }

    /// The policy host's connection closed: the answers' lines it held back are told.
    pub(crate) fn decorations_host_gone(&mut self) {
        self.ui.windows.host_gone();
        for (window, held) in self.ui.answer_lines.0.forget_all() {
            tell_answers_held(window, &held);
        }
    }

    /// A policy host was welcomed: the trees it makes are of what it reads from now on.
    pub(crate) fn decorations_host_welcomed(&mut self) {
        self.ui.windows.host_welcomed();
    }

    /// The policy host was sent the whole world after it may have lost changes: the trees it made
    /// meanwhile may be of what it held before.
    pub(crate) fn decorations_host_resynced(&mut self) {
        self.ui.windows.host_resynced();
    }

    /// What the rules hide from the captures changed ([`UiWindows::hide_rules_changed`]).
    pub(crate) fn decorations_follow_hide_rules(&mut self) {
        self.ui.windows.hide_rules_changed();
    }

    /// A policy host declared its UI, the same as kokeWM held: after a host's going, the
    /// windows are told again.
    pub(crate) fn decorations_host_declared(&mut self) {
        self.ui.windows.host_declared();
    }

    /// When the decorations need the loop next: a configure's timeout, a hand-over's end,
    /// a notice's wait, or soon while work is left (the draw path's uploads left for the
    /// next loop among it: CP-M6-3 G3-2).
    pub(crate) fn decorations_deadline(&self) -> Option<MonoTime> {
        let busy = (self.ui.busy || self.ui_paint.uploads_left())
            .then(|| self.clock.now().checked_add(BUSY_WAIT))
            .flatten();
        let copy = self.ui.last_good.as_ref().and_then(LastGood::deadline);
        [self.ui.windows.deadline(), busy, copy]
            .into_iter()
            .flatten()
            .min()
    }

    /// Once a loop, before its frames: the decorations' work (the table of
    /// [`self`](crate::app::ui::drive)), their texts measured by the draw path's text
    /// worker (`UiPaint::measure`: a run it has no shape of yet is estimated, its shape asked
    /// for, and the windows are laid out again once it came).
    pub(crate) fn run_decorations(&mut self) {
        // A commit applied apart from the clients' requests (a frame's answers let it go) may
        // have put something else under the pointer, whose hover the decorations follow.
        self.settle_pointer();
        let mut ui = self.ui.cpu.clock();
        self.ui.behind = false;
        let remeasure = self.ui_paint.take_remeasure();
        self.follow_layout_worker(remeasure);
        let now = self.clock.now();
        self.follow_sent_configures();
        self.follow_interactions(now);
        let measure = self.ui_paint.measure();
        let ran = self
            .ui
            .windows
            .run_on(&self.clock, &mut ui, &self.ui.runner, &measure);
        let estimated = measure.into_inexact();
        self.ui_paint.estimated(estimated);
        let estimated = self.ui.windows.take_estimated();
        self.ui_paint.estimated(estimated);
        let shown = self.emergency_shown();
        let measure = self.ui_paint.measure();
        let laid = self.ui.emergency.follow(shown, &measure);
        let estimated = measure.into_inexact();
        self.ui_paint.estimated(estimated);
        self.decorations_ran(ran, laid, now, &mut ui);
        self.ui.cpu.rates = ui.rates();
        self.decorations_spent(ui.finish());
        self.run_overlays();
        self.let_go_of_released();
    }

    /// At the loop's start: the layout worker followed (`WorkerRunner::follow`: started, started
    /// anew, sent the measures' notes); the windows that waited for an ended worker ask again,
    /// and every window and emergency frame is laid out again when its copy missed a note or
    /// the measures changed (`remeasure`).
    fn follow_layout_worker(&mut self, remeasure: bool) {
        let followed = self.ui.runner.follow(&mut self.ui_paint);
        if followed.restarted {
            self.ui.windows.worker_restarted();
        }
        if remeasure || followed.remeasure {
            let windows: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
            for id in windows {
                self.ui.windows.remeasure(id);
            }
            self.ui.emergency.remeasure();
            self.remeasure_overlays();
        }
    }

    /// The revisions released on the loop's thread go to the layout worker, to be dropped
    /// there (none runs: here).
    fn let_go_of_released(&mut self) {
        let released = self.ui.released.0.take();
        if !released.is_empty() {
            self.ui.runner.let_go(Box::new(released));
        }
    }

    /// [`Self::run_decorations`] with the texts measured by `measure` (a loop without the
    /// draw path's: the headless fixture's, by an estimate).
    #[cfg(feature = "testkit")]
    pub(crate) fn run_decorations_with(&mut self, measure: &dyn koke_ui::TextMeasure) {
        self.settle_pointer();
        let mut ui = self.ui.cpu.clock();
        self.ui.behind = false;
        self.follow_layout_worker(false);
        let now = self.clock.now();
        self.follow_sent_configures();
        self.follow_interactions(now);
        let ran = self
            .ui
            .windows
            .run_on(&self.clock, &mut ui, &self.ui.runner, measure);
        let estimated = self.ui.windows.take_estimated();
        self.ui_paint.estimated(estimated);
        let shown = self.emergency_shown();
        let laid = self.ui.emergency.follow(shown, measure);
        self.decorations_ran(ran, laid, now, &mut ui);
        self.ui.cpu.rates = ui.rates();
        self.decorations_spent(ui.finish());
        self.run_overlays();
        self.let_go_of_released();
    }

    /// A loop's UI work took `spent`: a loop where one unit alone took more than the UI
    /// share is counted (the main loop's measurements read it) and told at debug.
    fn decorations_spent(&mut self, spent: Spent) {
        #[cfg(test)]
        {
            self.ui.last_spent = Some(spent);
            if let Some(log) = &mut self.ui.spent_log {
                log.push(spent);
            }
        }
        let Some(unit) = spent.overran else {
            return;
        };
        self.ui.clock_exceptions += 1;
        tracing::debug!(
            unit_us = u64::try_from(unit.as_micros()).unwrap_or(u64::MAX),
            used_us = u64::try_from(spent.used.as_micros()).unwrap_or(u64::MAX),
            units = spent.units,
            share_us = u64::try_from(UI_SHARE.as_micros()).unwrap_or(u64::MAX),
            exceptions = self.ui.clock_exceptions,
            "one unit of the decorations' work alone took more than the loop's UI share"
        );
    }

    /// The loops where one unit of the decorations' work alone took more than the loop's UI
    /// share (`ui_clock`'s exception).
    #[cfg(test)]
    pub(crate) fn decoration_clock_exceptions(&self) -> u64 {
        self.ui.clock_exceptions
    }

    /// The loop's UI clock reads `cpu` from now on, its units estimated on the seeds until
    /// they learn.
    #[cfg(test)]
    pub(crate) fn set_decoration_cpu(&mut self, cpu: Rc<dyn CpuTime>) {
        self.ui.cpu = UiCpu {
            cpu,
            rates: UnitRates::default(),
        };
    }

    /// What the last loop's decoration work took on its UI clock (none: no loop ran), as the
    /// measurements of the main loop read it with [`Self::decoration_clock_exceptions`].
    #[cfg(test)]
    pub(crate) fn decoration_clock_last(&self) -> Option<Spent> {
        self.ui.last_spent
    }

    /// Records what each loop's decoration work takes on its UI clock from now on, for
    /// [`Self::take_decoration_loops`] (the measurements' first loops).
    #[cfg(test)]
    pub(crate) fn record_decoration_loops(&mut self) {
        self.ui.spent_log = Some(Vec::new());
    }

    /// What each loop's decoration work took since the last call (or since
    /// [`Self::record_decoration_loops`]), in order.
    #[cfg(test)]
    pub(crate) fn take_decoration_loops(&mut self) -> Vec<Spent> {
        self.ui
            .spent_log
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// The draw path's exchange with the text worker (`UiPaint::run`'s first step), for the
    /// measurements that drive the fixture's loops (no frame is drawn): the shapes asked for
    /// come, and the windows are laid out again with them, as `Self::run_decorations` would.
    #[cfg(test)]
    pub(crate) fn exchange_decoration_texts(&mut self) {
        if self.ui_paint.exchange_texts() {
            let windows: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
            for id in windows {
                self.ui.windows.remeasure(id);
            }
            self.ui.emergency.remeasure();
        }
    }

    /// The pointer at `p` on window `id`'s decoration (none: off it), as the pointer's path
    /// tells it, wherever the pointer is (the measurements' hover).
    #[cfg(test)]
    pub(crate) fn hover_decoration_at(&mut self, id: WindowId, p: Option<UiPoint>) {
        let now = self.clock.now();
        self.ui.hovered = p.map(|_| id);
        if self.decoration_pointer_motion(id, p.map(HitPoint::from)) {
            self.redraw_scene();
        }
        self.pointer_to_playback(id, p, now);
    }

    /// Before an output's frame: the emergency frames laid out again for what changed since
    /// the loop (a focus, say), drawn in this frame.
    /// The pointer is hit again against a frame laid out anew, and the frame laid out again
    /// if that changed what it is on (J-4480: no hover stale until the pointer's next move).
    pub(crate) fn follow_emergency_frames(&mut self) {
        let laid = self.lay_emergency_frames();
        let mut hit = false;
        for id in laid {
            self.publish_emergency_frame(id);
            // Only where the pointer is: a press held on a frame the pointer left keeps the
            // hover of the frame it is on.
            if self.ui.hovered == Some(id) {
                self.decoration_pointer_moved(Some(id));
                hit = true;
            }
        }
        if hit {
            for id in self.lay_emergency_frames() {
                self.publish_emergency_frame(id);
            }
        }
    }

    /// The emergency frames laid out for what changed: the windows whose frame is new.
    fn lay_emergency_frames(&mut self) -> Vec<WindowId> {
        let focus = self.windows.focus();
        let mut count = 0usize;
        let mut all_fresh = true;
        for (id, record) in self.windows.iter() {
            if !self.shows_emergency_frame(id) {
                continue;
            }
            let Some(toplevel) = record.window().toplevel() else {
                continue;
            };
            count += 1;
            let size = crate::app::windows::geometry_size(record.window());
            let win_size = WindowSize {
                width: round(size.w()),
                height: round(size.h()),
            };
            let focused = focus == Some(id);
            let maximized = toplevel.with_committed_state(|s| {
                s.is_some_and(|s| s.states.contains(xdg_toplevel::State::Maximized))
            });
            let fresh =
                smithay::wayland::compositor::with_states(toplevel.wl_surface(), |states| {
                    let data = states
                        .data_map
                        .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                        .and_then(|d| d.lock().ok());
                    let title = data
                        .as_ref()
                        .and_then(|d| d.title.as_deref())
                        .unwrap_or_default();
                    self.ui
                        .emergency
                        .is_fresh(id, win_size, focused, maximized, title)
                });
            if !fresh {
                all_fresh = false;
                break;
            }
        }
        if all_fresh && count == self.ui.emergency.len() {
            return Vec::new();
        }
        let shown = self.emergency_shown();
        let measure = self.ui_paint.measure();
        let laid = self.ui.emergency.follow(shown, &measure);
        let estimated = measure.into_inexact();
        self.ui_paint.estimated(estimated);
        laid
    }

    /// The windows that show the emergency frame, with what it is laid out for: the size
    /// inside the frame, the focus, the maximize the client committed, and the title.
    fn emergency_shown(&self) -> Vec<(WindowId, FrameFacts)> {
        let focus = self.windows.focus();
        self.windows
            .iter()
            .filter(|(id, _)| self.shows_emergency_frame(*id))
            .filter_map(|(id, record)| {
                let toplevel = record.window().toplevel()?;
                let size = crate::app::windows::geometry_size(record.window());
                let maximized = toplevel.with_committed_state(|s| {
                    s.is_some_and(|s| s.states.contains(xdg_toplevel::State::Maximized))
                });
                let said = self.client_facts(toplevel);
                Some((
                    id,
                    FrameFacts {
                        size: WindowSize {
                            width: round(size.w()),
                            height: round(size.h()),
                        },
                        focused: focus == Some(id),
                        maximized,
                        title: said.title,
                        app_id: said.app_id,
                    },
                ))
            })
            .collect()
    }

    /// Window `id`'s emergency frame, newly laid out, goes to the draw path.
    fn publish_emergency_frame(&mut self, id: WindowId) {
        let shows = self
            .ui
            .emergency
            .revision(id)
            .cloned()
            .map(UiShows::Emergency);
        self.ui_paint.published_over(id, shows, &[]);
    }

    /// What goes back once the decorations ran at `now`, the emergency frames of `laid`
    /// newly laid out, the publication a unit of the loop's UI clock `ui`.
    fn decorations_ran(&mut self, ran: Ran, laid: Vec<WindowId>, now: MonoTime, ui: &mut UiClock) {
        let Ran {
            published,
            configures,
            busy,
            declared,
            settled,
            switched,
        } = ran;
        for id in configures {
            self.send_decoration_configure(id);
        }
        // An emergency frame the draw path let go of (its outputs went) goes to it again.
        let unpainted: Vec<WindowId> = if self.ui.emergency.is_empty() {
            Vec::new()
        } else {
            self.windows
                .iter()
                .map(|(id, _)| id)
                .filter(|id| {
                    self.ui.emergency.revision(*id).is_some() && self.ui_paint.insets(*id).is_none()
                })
                .collect()
        };
        let mut changed = published;
        for id in laid.into_iter().chain(unpainted) {
            if !changed.contains(&id) {
                changed.push(id);
            }
        }
        if !changed.is_empty() {
            // It does not wait for a later loop: the revisions are the hit path's and the
            // frame's insets already (m7-plan C16-1; C16-5 moves its work off the loop).
            let work = changed
                .iter()
                .map(|id| self.ui.windows.publication_work(*id))
                .sum();
            ui.unit(UnitKind::Publication, work, || {
                for id in changed {
                    self.decoration_published(id, now);
                }
            });
        }
        for s in settled {
            tracing::info!(
                window = %s.window,
                states = s.states,
                configures = s.configures,
                timed_out = s.timed_out,
                "a window's decoration settled with its configures"
            );
        }
        for s in switched {
            tracing::info!(
                window = %s.window,
                from = s.from,
                to = s.to,
                "a window's decoration switched its state set"
            );
        }
        if let Some(declared) = declared {
            log_declaration(&declared);
        }
        let mut windows = std::mem::take(&mut self.ui.windows);
        let _sent = windows.flush_notices(now, &mut HostNotices(self));
        self.ui.windows = windows;
        self.follow_last_good(now);
        self.decorations_settled(now);
        let windows = &self.ui.windows;
        self.policy.follow_handed_back_ui(|id| windows.at_rest(id));
        self.ui.busy = busy;
    }

    /// The motion settles at `now` (once a loop): what the windows' faded nodes held goes
    /// (CP-M6-3 G2-05, G3-4).
    fn decorations_settled(&mut self, now: MonoTime) {
        for id in self.ui.play.settle(now) {
            self.follow_decoration_fades(id, now);
        }
    }

    /// Whether window `id`'s decoration moves at `now`, shown or not (a share of its frame then
    /// has something new to draw: judgment-log 144.7).
    pub(crate) fn decoration_moves(&self, id: WindowId, now: MonoTime) -> bool {
        self.ui.play.moves(id, now)
    }

    /// [`Self::decorations_animating_at`] now.
    #[cfg(test)]
    pub(crate) fn decorations_animating(&self, output: crate::input::OutputId) -> bool {
        self.decorations_animating_at(output, self.clock.now())
    }

    /// Whether a decoration drawn on output `output` moves at `t` (its next frame is asked
    /// for): that of a window whose rest meets the output, by its frame, its shadow's reach or
    /// its surfaces ([`Self::outputs_drawing`], not only where its surfaces are: GX-01,
    /// judgment-log 146.8), or that the output's frames are known to draw (one fx turned onto
    /// it: GR-01, judgment-log 145.6). None while the session is locked: no output draws a
    /// window then (GR-03).
    pub(crate) fn decorations_animating_at(
        &self,
        output: crate::input::OutputId,
        t: MonoTime,
    ) -> bool {
        if self.session_locked() {
            return false;
        }
        self.windows.shown().any(|(id, _, _)| {
            self.ui.play.moves(id, t)
                && (self.drawn_roots.drew(output, id)
                    || self.outputs_drawing(id).any(|on| on == output))
        })
    }

    /// What the draw path draws of window `id`'s decoration at `t` (a frame's target
    /// presentation time); `None`: no tree's decoration.
    #[cfg(test)]
    pub(crate) fn decoration_drawn(
        &self,
        id: WindowId,
        t: MonoTime,
    ) -> Option<DecorationDrawn<'_>> {
        let revision = self.ui.windows.revision(id)?;
        Some(DecorationDrawn {
            revision,
            motion: self.ui.play.animator(id, t),
            fading: self.ui.play.fading(id, t),
        })
    }

    /// The nodes of window `id`'s tree decoration the pointer hovers (none: off it, or no
    /// tree's decoration).
    #[cfg(test)]
    pub(crate) fn decoration_hovered(&self, id: WindowId) -> Vec<koke_ui::NodeId> {
        self.ui
            .windows
            .pointer_state(id)
            .map(|state| state.hovered)
            .unwrap_or_default()
    }

    /// The counts `kokectl debug ui` shows.
    pub(crate) fn decoration_counts(&self) -> DecorationCounts {
        DecorationCounts {
            windows: self.ui.windows.counts(),
            motion: self.ui.play.counts(),
            cut: self.ui_paint.cut(),
            text_shadows_dropped: self.ui_paint.text_shadows_dropped(),
            last_good: self.ui.last_good.as_ref().map(LastGood::counts),
        }
    }

    /// The part of window `id`'s tree decoration at `p`, as the hit path names it (its
    /// cursor); its hover, presses and releases take the same hit ([`HitPoint`]).
    pub(crate) fn decoration_part_at(&self, id: WindowId, p: HitPoint) -> Option<Part> {
        Part::of(p.hit(self.decoration_revision(id)?.hits())?)
    }

    /// `at` on the desktop as the seat hits window `id`'s decoration: the point in it
    /// ([`Self::decoration_point`]), cut where the window's drawn client leaves it out although
    /// the tree's client area has it (`State::client_cutout_at`: a corner radius on its way).
    pub(crate) fn decoration_hit_point(
        &self,
        id: WindowId,
        at: koke_geom::Point<f64, koke_geom::GlobalLogical>,
    ) -> Option<HitPoint> {
        let window = self.windows.get(id)?.window();
        Some(HitPoint {
            at: self.decoration_point(id, at)?,
            client_cut: self.client_cutout_at(id, window, at),
        })
    }

    /// The pointer moved; `on` is the window whose tree decoration it is on, if any (the
    /// one it was on before is left).
    pub(crate) fn decoration_pointer_moved(&mut self, on: Option<WindowId>) {
        let on = on.filter(|id| self.decoration_is_ui(*id));
        let at = self.pointer_location();
        let now = self.clock.now();
        if let Some(before) = self.ui.hovered.filter(|b| Some(*b) != on) {
            if self.decoration_pointer_motion(before, None) {
                self.redraw_scene();
            }
            self.pointer_to_playback(before, None, now);
        }
        self.ui.hovered = on;
        if let Some(id) = on {
            let p = self.decoration_hit_point(id, at);
            if self.decoration_pointer_motion(id, p) || self.ui.play.follows_input(id) {
                self.redraw_scene();
            }
            self.pointer_to_playback(id, p.map(|p| p.at), now);
        }
    }

    /// The pointer is at `p` on window `id`'s decoration (none: off it): its tree's or its
    /// emergency frame's; whether the nodes it is on changed.
    fn decoration_pointer_motion(&mut self, id: WindowId, p: Option<HitPoint>) -> bool {
        if self.shows_emergency_frame(id) {
            self.ui.emergency.pointer_motion(id, p)
        } else {
            self.ui.windows.pointer_motion(id, p)
        }
    }

    /// A button went down or up with the pointer on window `on`'s decoration (or off any):
    /// the UI's when `on` shows a tree's decoration, or when its press was on one. Whether it
    /// was the UI's.
    pub(crate) fn decoration_ui_button(
        &mut self,
        on: Option<WindowId>,
        button: u32,
        pressed: bool,
    ) -> bool {
        let on = on.filter(|id| self.decoration_is_ui(*id));
        let target = if pressed { on } else { self.ui.pressed.or(on) };
        let Some(id) = target else {
            return false;
        };
        let at = self.pointer_location();
        let p = (on == Some(id))
            .then(|| self.decoration_hit_point(id, at))
            .flatten();
        let (action, held) = if self.shows_emergency_frame(id) {
            let action = self.ui.emergency.pointer_button(id, p, button, pressed);
            (action, self.ui.emergency.pressed(id))
        } else {
            let action = self.ui.windows.pointer_button(id, p, button, pressed);
            let held = self
                .ui
                .windows
                .pointer_state(id)
                .is_some_and(|s| !s.pressed.is_empty());
            (action, held)
        };
        self.ui.pressed = held.then_some(id);
        self.redraw_scene();
        let now = self.clock.now();
        self.pointer_to_playback(id, p.map(|p| p.at), now);
        match action {
            Some(PointerAction::Drag(Drag::Move)) => {
                let _started = self.begin_interactive(id, Interaction::Move, button);
            }
            Some(PointerAction::Drag(Drag::Resize(edges))) => {
                let _started =
                    self.begin_interactive(id, Interaction::Resize(resize_edges(edges)), button);
            }
            Some(PointerAction::Click(Clicked::Button(b))) => self.decoration_clicked(id, b),
            Some(PointerAction::Click(Clicked::Custom(click))) => {
                self.tell_ui_click(
                    click.declared.slot,
                    id,
                    super::convert::ui_node_id(click.node),
                    click.button,
                    click.declared.revision,
                );
                self.poll_policy();
            }
            None => {}
        }
        true
    }

    /// `at` on the desktop in window `id`'s decoration (its frame's corner at 0, 0).
    pub(crate) fn decoration_point(
        &self,
        id: WindowId,
        at: koke_geom::Point<f64, koke_geom::GlobalLogical>,
    ) -> Option<UiPoint> {
        let frame = self.windows.shown_at(id)?;
        let at = self.window_input_point(id, at)?;
        Some(UiPoint::new(at.x() - frame.x(), at.y() - frame.y()))
    }

    /// Tells the playback where the pointer is on window `id`'s tree (an emergency frame has
    /// no motion).
    fn pointer_to_playback(&mut self, id: WindowId, at: Option<UiPoint>, now: MonoTime) {
        if self.shows_emergency_frame(id) {
            return;
        }
        if let Some(state) = self.ui.windows.pointer_state(id) {
            self.ui.play.pointer(id, at, &state, now);
        }
    }

    /// Tells the decorations of every window's configure sent since they were told last.
    fn follow_sent_configures(&mut self) {
        let mut changed = Vec::new();
        for (id, record) in self.windows.iter() {
            if self.ui.windows.shown(id).is_none() {
                continue;
            }
            let Some(toplevel) = record.window().toplevel() else {
                continue;
            };
            let Some(sent) = newest_configure(toplevel) else {
                continue;
            };
            if self
                .ui
                .told
                .get(&id)
                .is_some_and(|told| told.serial >= sent.serial)
            {
                continue;
            }
            changed.push((id, sent));
        }
        for (id, sent) in changed {
            let before = self.ui.told.insert(id, Told::of(&sent));
            // A configure of the same states and mode (the focus's `activated`, a size alone)
            // is no configure of the window's own states: the revision does not wait for it.
            if before.is_some_and(|told| told.asks_as(&sent)) {
                continue;
            }
            let now = self.clock.now();
            self.ui.windows.configure(id, sent, now);
        }
    }

    /// Tells the decorations of window `id`'s newest configure, if it was not told yet.
    fn follow_sent_configure(&mut self, id: WindowId, toplevel: &ToplevelSurface) {
        let Some(sent) = newest_configure(toplevel) else {
            return;
        };
        let before = self.ui.told.get(&id).copied();
        if before.is_some_and(|told| told.serial >= sent.serial) {
            return;
        }
        self.ui.told.insert(id, Told::of(&sent));
        // A configure of the same states and mode (the focus's `activated`, a size alone)
        // is no configure of the window's own states: the revision does not wait for it.
        if before.is_some_and(|told| told.asks_as(&sent)) {
            return;
        }
        let now = self.clock.now();
        self.ui.windows.configure(id, sent, now);
    }

    /// The moves and resizes going on, as the bindings read them.
    fn follow_interactions(&mut self, now: MonoTime) {
        if !self.ui.moving.is_empty() {
            for id in self.ui.moving.clone() {
                if let Some(rect) = self.windows.rect(id) {
                    self.ui
                        .play
                        .dragged(id, Some([rect.left(), rect.top()]), now);
                }
            }
        }
        if !self.ui.resizing.is_empty() {
            for id in self.ui.resizing.clone() {
                if let Some(rect) = self.windows.rect(id) {
                    self.ui
                        .play
                        .resized(id, Some([rect.width(), rect.height()]), now);
                }
            }
        }
    }

    /// Sends window `id` the configure its new insets ask for: its frame's size inside them.
    fn send_decoration_configure(&mut self, id: WindowId) {
        let Some(record) = self.windows.get(id) else {
            return;
        };
        let window = record.window().clone();
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        if !toplevel.is_initial_configure_sent() {
            // Its initial configure carries the insets (`insets_for`).
            return;
        }
        if self.windows.is_mapped(id) {
            let frame = self.frame_size(&window);
            let inside = self.client_size(&window, frame);
            toplevel.with_pending_state(|s| s.size = Some(inside));
        }
        let serial = toplevel
            .send_pending_configure()
            .unwrap_or_else(|| toplevel.send_configure());
        let now = self.clock.now();
        // It sent what the window's pending state held: the configure told is the one sent
        // (J-4284), and one of other states or another mode than told before is a configure
        // of the window's own states, which the revision waits for.
        let sent = newest_configure(&toplevel).filter(|sent| sent.serial == serial);
        if let (Some(sent), Some(before)) = (sent, self.ui.told.get(&id).copied()) {
            self.ui.told.insert(id, Told::of(&sent));
            if !before.asks_as(&sent) {
                self.ui.windows.configure(id, sent, now);
                return;
            }
        }
        self.ui.windows.configured(id, serial, now);
    }

    /// Window `id`'s shown decoration changed at `now`.
    fn decoration_published(&mut self, id: WindowId, now: MonoTime) {
        let revision = self.ui.windows.revision(id).cloned();
        let prepared = self.ui.windows.take_prepared(id);
        let room = self.ui.windows.fading_room(id);
        self.ui
            .play
            .published_prepared(id, revision.as_ref(), prepared, now, room);
        // The draw path draws it from now on.
        self.follow_decoration_fades(id, now);
        if self.ui.play.moves(id, now) {
            tracing::debug!(window = ?id, "a window's decoration moves to its new revision");
        }
        self.follow_decoration_insets(id);
        self.redraw_scene();
        if self.ui.hovered == Some(id) {
            // The pointer is hit again against the new boxes (a press held on a decoration the
            // pointer left does not take the hover from the one it is on).
            self.decoration_pointer_moved(Some(id));
        } else {
            self.refresh_pointer();
        }
    }

    /// What window `id` shows and fades out at `now`, to the draw path (the ids and texts of
    /// the nodes it no longer draws go), the budget (its fading nodes) and the images' pins.
    fn follow_decoration_fades(&mut self, id: WindowId, now: MonoTime) {
        let shows = self
            .ui
            .windows
            .shown(id)
            .and_then(|shown| UiShows::of(shown, self.ui.emergency.revision(id)));
        let fading = self.ui.play.fading(id, now);
        let fading: Vec<&UiSceneRevision> = fading.iter().map(|(r, _)| *r).collect();
        self.ui_paint.published_over(id, shows, &fading);
        self.ui
            .windows
            .set_fading(id, self.ui.play.fading_holding(id));
        self.pin_decoration_images(id);
    }

    /// Pins the images window `id`'s live trees name (the policy's store keeps them): each
    /// tree names its keys once, as it is checked (`koke_ui::Tree::image_keys`; L1-1), and the
    /// same trees pin nothing anew.
    fn pin_decoration_images(&mut self, id: WindowId) {
        let mut live: Vec<std::sync::Arc<Tree>> = Vec::new();
        let fading = self.ui.play.fading(id, self.clock.now());
        let trees = self
            .ui
            .windows
            .live_trees(id)
            .into_iter()
            .chain(fading.iter().map(|(r, _)| r.tree_arc()));
        for tree in trees {
            if !live.iter().any(|t| std::sync::Arc::ptr_eq(t, tree)) {
                live.push(std::sync::Arc::clone(tree));
            }
        }
        drop(fading);
        let same = self.ui.pins.get(&id).is_some_and(|p| {
            p.trees.len() == live.len()
                && live.iter().all(|t| {
                    p.trees
                        .iter()
                        .any(|held| std::sync::Arc::ptr_eq(held.arc(), t))
                })
        });
        if same {
            return;
        }
        let keys: BTreeSet<&[u8]> = live
            .iter()
            .flat_map(|t| t.image_keys().iter().map(Vec::as_slice))
            .collect();
        let pins = if keys.is_empty() {
            None
        } else {
            match self.pin_policy_images(keys) {
                Some(pins) => Some(pins),
                None => {
                    tracing::debug!(window = ?id, "a decoration names an image kokeWM does not hold");
                    return;
                }
            }
        };
        let trees = live.into_iter().map(HeldTree::new).collect();
        self.ui.pins.insert(id, WindowPins { pins, trees });
    }

    /// Window `id`'s frame grows or shrinks with its decoration's new insets.
    fn follow_decoration_insets(&mut self, id: WindowId) {
        let Some(record) = self.windows.get(id) else {
            return;
        };
        if !self.windows.is_mapped(id) {
            return;
        }
        let window = record.window().clone();
        let size = self.frame_size(&window);
        let insets = self.shown_insets(&window);
        self.windows.modify_payload(id, |record| {
            let changed = record.shown_insets() != insets;
            record.set_shown_insets(insets);
            (changed, ())
        });
        if self.windows.resize(id, size) == Ok(true) {
            self.show_on_outputs(id);
            self.tell_policy(crate::app::policy::bridge::Change::Resized(id));
        }
    }

    fn window_of_policy(&self, window: koke_policy::contract::PolicyWindowId) -> Option<WindowId> {
        self.windows
            .iter()
            .map(|(id, _)| id)
            .find(|id| crate::app::policy::bridge::policy_window(*id) == window)
    }
}

/// The policy host, as the notices of the rebuilds reach it.
struct HostNotices<'a>(&'a mut State);

impl super::rebuild::Notices for HostNotices<'_> {
    fn tell(
        &mut self,
        slot: koke_policy::contract::UiSlotId,
        window: WindowId,
        atoms: Vec<bool>,
        cause: super::rebuild::NoticeCause,
    ) -> Option<u32> {
        let told = self.0.tell_ui_state(slot, window, atoms);
        if let Some(rebuild_id) = told {
            tracing::info!(
                slot = slot.0,
                window = %window,
                rebuild_id,
                %cause,
                "kokeWM asks the policy to rebuild a window's decoration"
            );
        }
        told
    }

    fn hides(&self, names: &[Arc<Names>]) -> bool {
        self.0.config().capture.hides_contents(names).is_some()
    }
}

/// Logs a declaration's tally as it closed.
fn log_declaration(d: &DeclarationSettled) {
    tracing::info!(
        declarations = d.declarations,
        windows = d.windows,
        insets_changed = d.insets_changed,
        configures = d.configures,
        settled = d.settled,
        timed_out = d.timed_out,
        "the decorations settled a declaration of the policy's UI"
    );
}

/// The window states of a toplevel's `state`.
fn window_states(state: &ToplevelState) -> WindowStates {
    let s = &state.states;
    WindowStates {
        maximized: s.contains(xdg_toplevel::State::Maximized),
        fullscreen: s.contains(xdg_toplevel::State::Fullscreen),
        snapped_left: s.contains(xdg_toplevel::State::TiledLeft),
        snapped_right: s.contains(xdg_toplevel::State::TiledRight),
        snapped_top: s.contains(xdg_toplevel::State::TiledTop),
        snapped_bottom: s.contains(xdg_toplevel::State::TiledBottom),
    }
}

/// The newest configure sent to `toplevel` that it has not acked yet.
fn newest_configure(toplevel: &ToplevelSurface) -> Option<Configure<Serial>> {
    with_states(toplevel.wl_surface(), |states| {
        let data = states.data_map.get::<XdgToplevelSurfaceData>()?;
        let role = data.lock().ok()?;
        role.pending_configures().last().map(|c| Configure {
            states: window_states(&c.state),
            decorated: server_side(&c.state),
            size: window_size(c.state.size),
            serial: c.serial,
        })
    })
}

/// Whether kokeWM decorates a toplevel in `state` (fullscreen is one of its states).
fn server_side(state: &ToplevelState) -> bool {
    state.decoration_mode == Some(XdgMode::ServerSide)
}

fn window_size(size: Option<smithay::utils::Size<i32, smithay::utils::Logical>>) -> WindowSize {
    let size = size.unwrap_or_default();
    WindowSize {
        width: u32::try_from(size.w).unwrap_or(0),
        height: u32::try_from(size.h).unwrap_or(0),
    }
}

fn round(v: f64) -> u32 {
    if v.is_finite() && v > 0.0 {
        v.round().min(f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

fn resize_edges(edges: Edges) -> ResizeEdges {
    ResizeEdges {
        left: edges.left,
        right: edges.right,
        top: edges.top,
        bottom: edges.bottom,
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
