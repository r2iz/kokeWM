// SPDX-License-Identifier: GPL-3.0-or-later
//! The session lock (m2-plan 3.7, 4.6): ext-session-lock-v1 for the clients that hold the
//! session_lock cap, and what a lock does to the rest of the compositor.
//!
//! From a client's request to lock until its unlock, every output shows its lock surface
//! over an opaque cover instead of the desktop (`SceneSnapshot::lock`), the keyboard goes to
//! a lock surface or nowhere (`app::focus::effective`'s lock tier), the pointer to the lock
//! surface under it or nowhere, the cursor to the default shape (until the lock client sets
//! its own), and the keys see a locked `RouteContext` (no bindings but those flagged
//! `when_locked`, no input method). The client is told it locked (`state::LockState`) once
//! every lit output has shown the lock: the backend tells the state of each frame of a
//! locked scene that reached the screen ([`State::lock_frame_shown`]), and of each output
//! that goes dark ([`State::set_output_lit`]). A lit mirror (ADR-041) holds the lock back in
//! the same way, though it is no output here ([`State::set_mirror_lit`]).
//!
//! The input held for the answer to a policy's binding (`app::input`) goes on at the lock
//! and at the unlock, before either: what was made on the desktop goes to the desktop, and
//! what was made on the lock to the lock. The keys held at the unlock go up on the lock
//! before it, so that the desktop's enter lists none of them (their own releases, later,
//! are nothing).
//!
//! The policy goes on deciding while the screen is locked: what it focuses is recorded in
//! the window manager and gets the keyboard at the unlock, and no window gets the keyboard
//! or the pointer before. A lock client that goes without unlocking leaves the session
//! locked under a cover of its own color; another lock client may take it over.
//!
//! The client is told it locked as soon as the desktop is hidden, by the cover if its lock
//! surface is not drawn yet. Whether the lock screen itself is on the screen is known apart
//! ([`State::lock_presented`]): the machine's sleep waits for that (`app::sleep`).

mod state;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use koke_geom::{GlobalLogical, OutputFrame, Point};
use koke_policy::contract::SessionEvent;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::input::pointer::CursorImageStatus;
use smithay::output::Output;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::session_lock::{
    LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
};
use wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1;

use super::focus::{FocusTarget, Hit, LockFocus};
use super::input;
use super::input_capture::CaptureEnd;
use super::overview::End;
use super::policy::bridge::Change;
use super::screenshot::Abort;
use super::{State, preferred_scale};
use crate::elements::scene::{SceneCover, SceneLock, SceneSurface};
use crate::geom_bridge::global_size_to_smithay;
use crate::input::OutputId;
use state::{LockRequest, LockState};

/// The cover of a locked output: opaque black.
const COVER: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);
/// The cover once the lock client went without unlocking: opaque dark red, so that the user
/// sees why no lock screen answers.
const ABANDONED_COVER: Color32F = Color32F::new(0.1, 0.0, 0.0, 1.0);

/// The session lock and the lock surfaces of its client.
#[derive(Debug, Default)]
pub(super) struct SessionLock {
    state: LockState<OutputId, ExtSessionLockV1>,
    /// The confirmation of the lock that waits for the outputs to show it (dropping it
    /// tells the client `finished`).
    locker: Option<SessionLocker>,
    /// The lock surfaces of the lock, by output.
    surfaces: BTreeMap<OutputId, LockSurface>,
    /// The outputs whose latest scene draws a lock surface with contents, not the cover
    /// alone.
    drawn: BTreeSet<OutputId>,
    /// Those of them whose frame reached the screen.
    presented: BTreeSet<OutputId>,
    covers: Covers,
    /// The mirrors that are lit: their backend shows an output's image on them, and they are
    /// not in the outputs table.
    mirrors: BTreeSet<OutputId>,
}

/// The element ids of the two covers, kept across frames.
#[derive(Debug)]
struct Covers {
    locked: Id,
    abandoned: Id,
}

impl Default for Covers {
    fn default() -> Self {
        Self {
            locked: Id::new(),
            abandoned: Id::new(),
        }
    }
}

impl SessionLock {
    /// Whether the desktop is hidden: from a request to lock until the unlock.
    pub(super) fn hides_desktop(&self) -> bool {
        self.state.hides_desktop()
    }

    /// The lock surfaces of a lock whose object lives, in output order.
    fn live_surfaces(&self) -> impl Iterator<Item = (OutputId, &LockSurface)> {
        let live = self.state.lock().is_some_and(Resource::is_alive);
        self.surfaces
            .iter()
            .filter(move |(_, surface)| live && surface.alive())
            .map(|(id, surface)| (*id, surface))
    }
}

impl State {
    /// What output `id` shows of the lock (`SceneSnapshot::lock`), if the session is locked:
    /// its lock surface, if it has one, over the cover (the cover alone on an output the state
    /// does not know). A lock whose client went is let go of here first (the destruction of
    /// its surfaces asks for this frame).
    pub(crate) fn scene_lock(&mut self, id: OutputId) -> Option<SceneLock> {
        self.settle_lock();
        if !self.lock.hides_desktop() {
            return None;
        }
        let origin = self
            .outputs
            .get(id)
            .map(|entry| entry.frame.origin().to_f64());
        let surface = self
            .lock
            .live_surfaces()
            .find(|(output, _)| *output == id)
            .zip(origin)
            .map(|((_, surface), origin)| SceneSurface {
                surface: surface.wl_surface().clone(),
                loc: origin,
            });
        let has_contents = surface.as_ref().is_some_and(|scene| {
            with_renderer_surface_state(&scene.surface, |state| state.buffer().is_some())
                == Some(true)
        });
        if has_contents {
            self.lock.drawn.insert(id);
        } else {
            self.lock.drawn.remove(&id);
        }
        let cover = if self.lock.state.lock().is_some() {
            SceneCover {
                id: self.lock.covers.locked.clone(),
                color: COVER,
            }
        } else {
            SceneCover {
                id: self.lock.covers.abandoned.clone(),
                color: ABANDONED_COVER,
            }
        };
        Some(SceneLock { surface, cover })
    }

    /// A frame of output `id` whose scene was locked ([`Self::scene_lock`] gave it a lock)
    /// reached the screen, or was not drawn because the screen already showed the same.
    pub(crate) fn lock_frame_shown(&mut self, id: OutputId) {
        if self.lock.drawn.contains(&id) {
            self.lock.presented.insert(id);
        } else {
            self.lock.presented.remove(&id);
        }
        self.lock_covered(id);
    }

    /// Whether the lock screen is up: a lock client was told it locked, and every lit output
    /// shows its lock surface (with every output dark, the lock alone counts: whatever lights
    /// up shows it first).
    pub(super) fn lock_presented(&mut self) -> bool {
        self.settle_lock();
        matches!(self.lock.state, LockState::Locked { .. })
            && self
                .outputs
                .lit()
                .all(|(id, _)| self.lock.presented.contains(&id))
    }

    /// Whether a live lock client locks or locked the session: not while it is unlocked, nor
    /// once its lock client went without unlocking.
    pub(super) fn lock_held(&mut self) -> bool {
        self.settle_lock();
        self.lock.state.lock().is_some()
    }

    /// Whether the session is locked as other programs are told: from the time a lock client
    /// was told it locked until the unlock, also once that client went. `None` while a client
    /// is locking it: what held before still does (a locked session that another client takes
    /// over never opened).
    pub(super) fn lock_holds(&self) -> Option<bool> {
        match self.lock.state {
            LockState::Unlocked => Some(false),
            LockState::Locking { .. } => None,
            LockState::Locked { .. } | LockState::Abandoned => Some(true),
        }
    }

    /// Whether the desktop is hidden by the session lock.
    pub(super) fn session_locked(&self) -> bool {
        self.lock.hides_desktop()
    }

    /// Whether `surface` may be drawn over the lock: any surface while unlocked, else only
    /// the lock client's (none once it went without unlocking).
    pub(super) fn drawn_over_lock(&self, surface: &WlSurface) -> bool {
        if !self.lock.hides_desktop() {
            return true;
        }
        let owner = self.lock.state.lock().and_then(|lock| lock.client());
        owner.is_some_and(|owner| surface.client() == Some(owner))
    }

    /// The lock's hold on the keyboard: the first lock surface of the lock, in output order,
    /// or none while only covers show.
    pub(super) fn lock_focus(&self) -> LockFocus<WlSurface> {
        if !self.lock.hides_desktop() {
            return LockFocus::Unlocked;
        }
        LockFocus::Locked(
            self.lock
                .live_surfaces()
                .next()
                .map(|(_, surface)| surface.wl_surface().clone()),
        )
    }

    /// What `at` is on while the session is locked: the lock surface of the output there,
    /// else the cover (also off the outputs). None while unlocked.
    pub(super) fn lock_hit(&self, at: Point<f64, GlobalLogical>) -> Option<Hit<WlSurface>> {
        if !self.lock.hides_desktop() {
            return None;
        }
        let surface = self.lock.live_surfaces().find_map(|(id, surface)| {
            let frame = self.outputs.get(id)?.frame;
            frame
                .logical_rect()
                .to_f64()
                .contains_point(at)
                .then(|| (surface.wl_surface().clone(), frame.origin().to_f64()))
        });
        Some(match surface {
            Some((surface, origin)) => Hit::Surface {
                target: FocusTarget::Lock(surface.clone()),
                surface,
                origin,
            },
            None => Hit::Cover,
        })
    }

    /// The output whose lock surface `surface` is, if it is one of the lock's.
    pub(super) fn lock_surface_output(&self, surface: &WlSurface) -> Option<OutputId> {
        self.lock
            .live_surfaces()
            .find_map(|(id, lock)| (lock.wl_surface() == surface).then_some(id))
    }

    /// The lock surfaces of a live lock, with their outputs: their output's frames answer
    /// their frame callbacks (`app::frame_callbacks`), as a window's output does its.
    pub(super) fn lock_surfaces(&self) -> Vec<(OutputId, WlSurface)> {
        self.lock
            .live_surfaces()
            .map(|(id, surface)| (id, surface.wl_surface().clone()))
            .collect()
    }

    /// Follows a change of the outputs: each lock surface is configured with its output's
    /// size again, an output that went no longer holds the lock back, and the keyboard and
    /// the pointer leave the lock surface of an output that went (for one of an output left).
    pub(super) fn lock_follow_outputs(&mut self) {
        let gone: Vec<OutputId> = self
            .lock
            .surfaces
            .keys()
            .copied()
            .filter(|id| self.outputs.get(*id).is_none())
            .collect();
        for id in &gone {
            self.lock.surfaces.remove(id);
        }
        if !gone.is_empty() {
            self.follow_focus();
            self.refresh_pointer();
        }
        let waiting: Vec<OutputId> = match &self.lock.state {
            LockState::Locking { waiting, .. } => waiting
                .iter()
                .copied()
                .filter(|id| !self.lock.mirrors.contains(id))
                .filter(|id| self.outputs.get(*id).is_none_or(|entry| !entry.lit))
                .collect(),
            _ => Vec::new(),
        };
        for id in waiting {
            self.lock_covered(id);
        }
        for (id, surface) in &self.lock.surfaces {
            if let Some(entry) = self.outputs.get(*id) {
                configure(surface, entry.frame);
                surface.send_configure();
            }
        }
    }

    /// Output `id` went dark: it shows no lock surface any more, and hides the desktop.
    pub(super) fn lock_output_dark(&mut self, id: OutputId) {
        self.lock.presented.remove(&id);
        self.lock_covered(id);
    }

    /// The screen of the mirror `id` (a [reserved](Self::reserve_output_id) id) is on from now on,
    /// or not (it went dark or away). What it shows once it is on, [`Self::mirror_shows`] tells.
    pub(crate) fn set_mirror_lit(&mut self, id: OutputId, lit: bool) {
        if lit {
            self.lock.mirrors.insert(id);
            return;
        }
        self.outputs.mirror_went_dark(id);
        if self.lock.mirrors.remove(&id) {
            self.lock_covered(id);
        }
    }

    /// Output `id` shows the lock, or no longer has to: the client is told it locked once
    /// no output holds it back.
    fn lock_covered(&mut self, id: OutputId) {
        if self.lock.state.covered(&id)
            && let Some(locker) = self.lock.locker.take()
        {
            tracing::info!("session locked");
            locker.lock();
        }
    }

    /// Forgets `surface` if it is a lock surface (it is being destroyed): the keyboard and
    /// the pointer go where they go without it.
    pub(super) fn forget_lock_surface(&mut self, surface: &WlSurface) {
        let before = self.lock.surfaces.len();
        self.lock
            .surfaces
            .retain(|_, lock| lock.wl_surface() != surface);
        if self.lock.surfaces.len() < before {
            self.follow_focus();
            self.refresh_pointer();
        }
    }

    /// Lets a lock go whose client went (or destroyed it) without unlocking: the session
    /// stays locked under the abandoned cover.
    fn settle_lock(&mut self) {
        let Some(lock) = self.lock.state.lock().cloned() else {
            return;
        };
        if lock.is_alive() {
            return;
        }
        tracing::warn!("the lock client went without unlocking; the session stays locked");
        self.lock.state.abandon(&lock);
        self.lock.locker = None;
        self.lock.surfaces.clear();
        self.lock.presented.clear();
        self.follow_focus();
        self.refresh_pointer();
        self.redraw_scene();
    }

    /// The desktop was just hidden: an overview mode ends at once (ADR-027 decision 9), as
    /// does a pick (m6-plan 4.6), the captures' frames under way are withdrawn (ADR-010
    /// decision 20) and the shots not read back fail (judgment-log 149.8), the closed windows'
    /// ghosts end (m4-plan 4.8), the
    /// policy is told, activations wait for the unlock, a first press of the exit binding is
    /// forgotten, the pointer's grab (a click, a move or resize, a popup's, a drag) ends (a
    /// move's snap is no drop), the keyboard and the pointer leave the desktop for the lock,
    /// and the cursor a client set is the default shape again.
    fn lock_began(&mut self) {
        self.end_capture(CaptureEnd::Interrupted);
        input::cancel_gesture(self);
        tracing::info!("session locking");
        self.end_overview(End::Lock);
        self.end_pick(Abort::Lock);
        self.withdraw_captures();
        self.end_ghosts();
        self.tell_policy(Change::Session(SessionEvent::Locked));
        self.activation_lock_changed(true);
        self.workspace_lock_changed(true);
        self.input.forget_exit_press();
        self.release_global_shortcuts();
        self.end_pointer_grab();
        // The decorations' bindings go back still (m6-plan 4.3a: a lock cancels them), and so
        // does a live cursor's press (RELEASE, no CLICK: m8-plan 3.2).
        self.decorations_cancelled();
        self.live_cursors_cancelled();
        self.follow_focus();
        self.repoint();
        // Smithay resets a client's cursor only when the pointer leaves its surface: one set
        // with no pointer focus (as a drag's source, under a popup's grab) would stay over
        // the lock. No lock surface exists yet: the default shape.
        self.cursor_requested(CursorImageStatus::default_named());
        self.redraw_scene();
        self.poll_policy();
    }

    /// The session was unlocked: the keyboard goes to what the policy focused meanwhile,
    /// the pointer to what is under it, and the activations that waited go on.
    fn lock_ended(&mut self) {
        input::cancel_gesture(self);
        input::cancel_touches(self);
        tracing::info!("session unlocked");
        self.lock.surfaces.clear();
        self.lock.presented.clear();
        self.tell_policy(Change::Session(SessionEvent::Unlocked));
        self.follow_focus();
        self.refresh_pointer();
        self.redraw_scene();
        self.poll_policy();
        self.activation_lock_changed(false);
        self.workspace_lock_changed(false);
    }

    /// The output of `output`, the client's wl_output, in the outputs table.
    fn output_of(&self, output: &WlOutput) -> Option<OutputId> {
        let output = Output::from_resource(output)?;
        self.outputs
            .iter()
            .find_map(|(id, entry)| (entry.output == output).then_some(id))
    }
}

impl SessionLockHandler for State {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.globals.session.lock
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        self.agent_display_failed();
        self.settle_lock();
        let hidden = self.lock.hides_desktop();
        if !hidden {
            // The input held for the policy's answer was made on the desktop.
            input::let_held_go(self);
            input::release_remote_keys(self, None);
        }
        let mirrors = self.lock.mirrors.iter().copied();
        let lit: Vec<OutputId> = (self.outputs.lit().map(|(id, _)| id))
            .chain(mirrors)
            .collect();
        let lock = confirmation.ext_session_lock().clone();
        match self.lock.state.request(lock, lit) {
            LockRequest::Refused => {
                tracing::info!("refusing a session lock while another one holds");
                return;
            }
            LockRequest::Waiting => self.lock.locker = Some(confirmation),
            LockRequest::Locked => {
                tracing::info!("session locked (no output is lit)");
                confirmation.lock();
            }
        }
        if hidden {
            // A new client took an abandoned session over.
            self.redraw_scene();
        } else {
            self.lock_began();
        }
    }

    fn unlock(&mut self) {
        // Smithay lets only the lock that holds unlock.
        let Some(lock) = self.lock.state.lock().cloned() else {
            return;
        };
        // The input held for the policy's answer was made on the lock, and so were the
        // presses of the keys held now: they go up there.
        input::let_held_go(self);
        input::release_keys(self);
        if self.lock.state.unlock(&lock) {
            self.lock_ended();
        }
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        if self.lock.state.lock() != Some(surface.ext_session_lock()) {
            return;
        }
        let Some(id) = self.output_of(&output) else {
            tracing::debug!("a lock surface of an output that went");
            return;
        };
        if let Some(entry) = self.outputs.get(id) {
            // Smithay sends the first configure once this returns.
            configure(&surface, entry.frame);
            entry.output.enter(surface.wl_surface());
        }
        self.lock.surfaces.insert(id, surface);
        self.follow_focus();
        self.refresh_pointer();
    }
}

/// Sizes `surface`'s next configure as its output, shown in `frame` (Smithay sends one
/// only when the size changed), and tells it the scale it is drawn at.
fn configure(surface: &LockSurface, frame: OutputFrame) {
    let size = global_size_to_smithay(frame.logical_rect().size());
    let size = (
        u32::try_from(size.w).unwrap_or(0),
        u32::try_from(size.h).unwrap_or(0),
    );
    surface.with_pending_state(|state| state.size = Some(size.into()));
    preferred_scale::tell_tree(surface.wl_surface(), &frame);
}
