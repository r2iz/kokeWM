// SPDX-License-Identifier: GPL-3.0-or-later
//! The windows of the applications' sessions: what kokeWM reads of them into the store, once a
//! loop iteration after they changed, and how it puts a restored one back (ADR-038 decisions
//! 6 to 9).
//!
//! A window its client restores is placed on its first commit, as every new window is: the
//! policy is asked (`Manage`), and its answer gives who decorates the window and how it opens;
//! the place, the size, the size mode, the snap and the workspace are the remembered ones, and
//! the policy hears of the window as it maps (`Mapped`), where it is. What the client asked for
//! itself before that commit gives way, but for a fullscreen.
//!
//! How much comes back is the [`Scope`]'s: a window the user just opened is where they are, on the
//! workspace shown and not minimized.
//!
//! A window that comes back to a workspace that is not shown, or minimized, takes no focus, and
//! nothing its client was started with brings the user there: the activations made before it was
//! placed are refused (`app::activation`).
//!
//! A window's workspace may not be there yet: [`super::workspaces`] takes the window there.

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;

use super::remembered::{Place, Remembered, There};
use super::workspaces::Awaiting;
use crate::app::State;
use crate::app::clock::seconds_since_epoch;
use crate::app::output::OutputArea;
use crate::app::policy::bridge::Placement;
use crate::app::transitions::TransitionChoice;
use crate::decor;
use crate::input::OutputId;
use crate::protocols::xdg_session_management::SessionId;
use crate::wm::ops::{TiledEdges, WindowMode, WmOp};
use crate::wm::{Desk, Home, WindowId};

/// How much of what is remembered comes back.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    /// All of it: its application, or the user's session, starts again.
    Whole,
    /// Its place and size mode, on the workspace shown, and not minimized: the user opens it.
    Shown,
}

/// A window its client restores, before its first commit.
#[derive(Debug)]
struct Coming {
    session: SessionId,
    window: Remembered,
    scope: Scope,
}

/// The windows being restored.
#[derive(Debug, Default)]
pub(super) struct Restoring {
    coming: BTreeMap<WindowId, Coming>,
    /// The outputs those still to map were placed on: they have no size yet to tell.
    placed_on: BTreeMap<WindowId, OutputId>,
    /// Those that are to go into a workspace.
    pub(super) awaiting: Awaiting,
    /// The generations of the windows, their groups and the outputs as the windows were read
    /// last.
    seen: Option<(u64, u64, u64)>,
}

impl Restoring {
    /// The sessions' toplevels changed: the windows are read again though none changed.
    pub(super) fn look_again(&mut self) {
        self.seen = None;
    }

    /// Window `id` is not to be restored.
    pub(super) fn forget(&mut self, id: WindowId) {
        self.coming.remove(&id);
    }
}

impl State {
    /// Remembers the windows of the sessions in use, and has their file follow. One the user
    /// moves or resizes is remembered where they leave it.
    pub(in crate::app) fn remember_windows(&mut self) {
        if !self.interactive.is_active() {
            self.follow_windows();
        }
        self.session_restore.save();
    }

    /// Remembers the windows of the sessions in use as they are, if anything changed since the
    /// last time.
    pub(super) fn follow_windows(&mut self) {
        let as_they_are = Some((
            self.windows.generation(),
            self.windows.groups_generation(),
            self.outputs.generation(),
        ));
        let restore = &self.session_restore;
        if !restore.is_on() || restore.windows.seen == as_they_are {
            return;
        }
        self.read_windows();
        self.session_restore.windows.seen = as_they_are;
    }

    /// Remembers the windows of the sessions in use as they are.
    fn read_windows(&mut self) {
        let mut open: BTreeMap<SessionId, Vec<(String, Option<Remembered>)>> = BTreeMap::new();
        for (session, name, toplevel) in self.session_restore.sessions.toplevels() {
            let window = self
                .window_of_toplevel(toplevel)
                .and_then(|window| self.window_now(window, (session, name)));
            let windows = open.entry(session.clone()).or_default();
            windows.push((name.to_owned(), window));
        }
        let now = seconds_since_epoch();
        for (session, windows) in open {
            let store = &mut self.session_restore.store;
            store.remember_all(&session, windows, now);
        }
    }

    /// The window of `toplevel`, window `id`, goes: it is remembered as it was last, and its
    /// name is free.
    pub(in crate::app) fn restored_window_gone(&mut self, id: WindowId, toplevel: &XdgToplevel) {
        let restore = &self.session_restore;
        let named = restore
            .sessions
            .name_of(toplevel)
            .filter(|_| restore.is_on())
            .map(|(session, name)| (session.clone(), name.to_owned()));
        if let Some((session, name)) = named
            && let Some(window) = self.window_now(id, (&session, &name))
        {
            let now = seconds_since_epoch();
            let store = &mut self.session_restore.store;
            // One never read before takes no other's place.
            store.remember(&session, &name, window, now, |_| true);
        }
        let restore = &mut self.session_restore;
        restore.sessions.toplevel_gone(toplevel);
        restore.windows.coming.remove(&id);
        restore.windows.placed_on.remove(&id);
        restore.windows.awaiting.forget(id);
    }

    /// What is to be remembered of window `id`, the one `(session, name)`; `None`: it is not
    /// mapped, or on no monitor, and what is remembered stays.
    fn window_now(&self, id: WindowId, (session, name): (&SessionId, &str)) -> Option<Remembered> {
        let has_size = |rect: &Rect<f64, GlobalLogical>| !rect.size().is_empty();
        // Where it goes, while its client is still to take the size there.
        let rect = self.held_place(id).filter(has_size);
        let rect = rect.or_else(|| self.windows.rect(id).filter(has_size))?;
        if !self.windows.is_mapped(id) {
            return None;
        }
        let output = self
            .windows
            .output_of(id)
            .or_else(|| self.window_output(id))?;
        let entry = self.outputs.get(output).filter(|entry| !entry.is_virtual)?;
        let mode = self.windows.mode(id)?;
        let snapped = self.windows.snapped(id);
        let own = self
            .windows
            .restore(id)
            .filter(|own| (mode != WindowMode::Normal || snapped.is_some()) && has_size(own));
        // The workspaces are the policy's: with none declared (its host is not up yet), the
        // window is still in the one it is remembered in.
        let awaited = self.awaited_workspace(id).cloned();
        let workspace = awaited.or_else(|| {
            if self.windows.declared_groups().is_empty() {
                let before = self.session_restore.store.window(session, name)?;
                return before.workspace.clone();
            }
            self.workspace_of(self.windows.group(id)?, &entry.identity)
        });
        Some(Remembered {
            place: Home::left(
                entry.identity.clone(),
                entry.frame.logical_rect().to_f64(),
                rect,
                mode,
                own,
            ),
            home: self.windows.home(id).cloned(),
            after_fullscreen: self.windows.after_fullscreen(id)?,
            snapped,
            tiled: self.windows.tiled(id),
            minimized: self.windows.is_minimized(id),
            workspace,
        })
    }

    /// The client of window `id` asks for what is remembered of `(session, name)`: its first
    /// commit brings back what there is of it, as `scope` says.
    pub(super) fn expect_restored(
        &mut self,
        id: WindowId,
        (session, name): (&SessionId, &str),
        scope: Scope,
    ) {
        let restore = &mut self.session_restore;
        if let Some(remembered) = restore.store.window(session, name) {
            let coming = Coming {
                session: session.clone(),
                window: remembered.clone(),
                scope,
            };
            restore.windows.coming.insert(id, coming);
        }
    }

    /// Window `id` does not come back where it was: something else says where it goes.
    pub(in crate::app) fn forget_coming(&mut self, id: WindowId) {
        self.session_restore.windows.coming.remove(&id);
    }

    /// Window `id`, which was put back but did not map yet, goes elsewhere after all: nothing of
    /// where it was counts any more.
    pub(in crate::app) fn forget_restored(&mut self, id: WindowId) {
        let windows = &mut self.session_restore.windows;
        windows.placed_on.remove(&id);
        windows.awaiting.forget(id);
    }

    /// What window `id`, whose first commit it is, comes back as, if its client asked for that
    /// in a session it is still in.
    fn take_coming(&mut self, id: WindowId) -> Option<(Remembered, Scope)> {
        let restore = &mut self.session_restore;
        let Coming {
            session,
            window,
            scope,
        } = restore.windows.coming.remove(&id)?;
        let toplevel = self.windows.get(id)?.window().toplevel()?;
        let (is_in, _) = restore.sessions.name_of(toplevel.xdg_toplevel())?;
        (*is_in == session).then_some((window, scope))
    }

    /// Places new window `id`, which the policy placed as `answer` (`None`: its answer cannot be
    /// used), where it was, if its client asked for that and it is remembered: see the module
    /// documentation. Returns the answer if the window is not restored.
    pub(in crate::app) fn place_restored(
        &mut self,
        id: WindowId,
        answer: Option<Placement>,
    ) -> Option<Placement> {
        let Some((remembered, scope)) = self.take_coming(id) else {
            return answer;
        };
        let there: Vec<There<'_>> = self
            .outputs
            .monitors()
            .map(|(id, entry)| There {
                id,
                head: &entry.identity,
                area: OutputArea {
                    area: entry.frame.logical_rect().to_f64(),
                    usable: entry.usable.to_f64(),
                },
            })
            .collect();
        let place = remembered.place_on(&there);
        let usable = there
            .iter()
            .find(|output| Some(output.id) == place.output)
            .map(|output| output.area.usable);
        let asked_output = self.asked_output(id);
        let output = asked_output.or(place.output);
        let workspace = remembered
            .workspace
            .filter(|_| scope == Scope::Whole && output == place.output);
        let its_own = workspace
            .as_ref()
            .and_then(|workspace| self.group_of(workspace, output));
        // The policy's own choice, if it is for the output the window goes onto; else the one
        // shown there.
        let group = its_own.or_else(|| {
            let answer = answer.as_ref()?;
            let is_for_it = self.output_of_answer(answer) == output;
            let group = answer.group.filter(|_| is_for_it)?;
            self.windows.may_show_group(output?, group).then_some(group)
        });
        if let Some(workspace) = workspace {
            self.await_workspace(id, workspace, its_own);
        }
        if let Some(output) = output {
            let placed_on = &mut self.session_restore.windows.placed_on;
            placed_on.insert(id, output);
        }
        let minimized = scope == Scope::Whole && remembered.minimized;
        let is_hidden = |group| output.is_some_and(|on| self.windows.group_hides_on(group, on));
        let away = minimized || its_own.is_some_and(is_hidden);
        let mode = self.begin_restored(id, &place, remembered.after_fullscreen);
        let own = place.frame.filter(|_| mode == WindowMode::Normal);
        let (decoration, open, focus, at) = match answer {
            Some(answer) => (answer.decoration, answer.open, answer.focus, answer.at),
            None => {
                let origin = usable.or(place.frame).map(|rect| rect.origin());
                (
                    decor::Mode::Client,
                    TransitionChoice::Configured,
                    true,
                    origin.unwrap_or(Point::new(0.0, 0.0)),
                )
            }
        };
        let placement = Placement {
            // A window that fills its output only says which one with its corner.
            at: own
                .or(usable)
                .or(place.frame)
                .map_or(at, |rect| rect.origin()),
            size: own.map(|rect| rect.size()),
            mode,
            // Decided as it maps: a window that is not shown then does not take it.
            focus,
            decoration,
            open,
            group,
            tiled: place.tiled.unwrap_or(TiledEdges::NONE),
        };
        self.place_new(id, placement);
        self.end_restored(id, place.home, minimized);
        if away {
            self.refuse_earlier_activations(id);
        }
        None
    }

    /// The output window `id` is on (the one that holds most of it, as its group sees it), or
    /// was placed on if it was restored and is still to map.
    pub(in crate::app) fn output_of_restored(&self, id: WindowId) -> Option<OutputId> {
        let placed_on = self.session_restore.windows.placed_on.get(&id).copied();
        placed_on
            .filter(|&output| self.outputs.get(output).is_some())
            .or_else(|| self.windows.output_of(id))
            .or_else(|| self.output_of_window(id))
    }

    /// Window `id` is about to map at `size`. If it has its home on a monitor that is there now
    /// (it came since the window was placed: the policy, which brings windows home, knows of
    /// mapped ones alone), it goes onto that monitor and into its workspace; if that is not
    /// there, into no group, to join the one shown as it maps. Returns its frame there.
    pub(in crate::app) fn take_home_before_map(
        &mut self,
        id: WindowId,
        size: Size<f64, GlobalLogical>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        self.session_restore.windows.placed_on.remove(&id);
        let home = self.windows.home(id)?;
        let mode = self.windows.mode(id)?;
        let (output, entry) =
            (self.outputs.monitors()).find(|(_, entry)| home.is_on(&entry.identity))?;
        let area = entry.frame.logical_rect().to_f64();
        let frame = home.place_on(area, entry.usable.to_f64(), mode);
        let there = Rect::new(frame.origin(), size).ok()?;
        let group = self
            .awaited_workspace(id)
            .and_then(|workspace| self.group_of(workspace, Some(output)));
        let place = WmOp::PlaceOn(id, there, Desk::Monitors);
        self.windows.apply(place).ok()?;
        let _known = self.windows.apply(WmOp::SetGroup(id, group));
        if group.is_some_and(|group| self.windows.group_hides_on(group, output)) {
            self.refuse_earlier_activations(id);
        }
        Some(frame)
    }

    /// The monitor the policy's `answer` puts its window on.
    fn output_of_answer(&self, answer: &Placement) -> Option<OutputId> {
        let least = Size::new(1.0, 1.0).ok();
        let size = answer.size.filter(|size| !size.is_empty()).or(least)?;
        let rect = Rect::new(answer.at, size).ok()?;
        self.windows.output_at(Desk::Monitors, rect)
    }

    /// The output the client of window `id` asked it to be fullscreen on.
    fn asked_output(&self, id: WindowId) -> Option<OutputId> {
        let asked = self.windows.get(id)?.fullscreen_output()?;
        let is_fullscreen = self.windows.mode(id) == Some(WindowMode::Fullscreen);
        (is_fullscreen && self.outputs.get(asked).is_some()).then_some(asked)
    }

    /// Window `id` is about to be placed at `place`: takes back what its client asked for (but
    /// for a fullscreen), and notes what the window goes back to from its size mode or its snap.
    /// Returns the size mode it is to take.
    fn begin_restored(
        &mut self,
        id: WindowId,
        place: &Place,
        after_fullscreen: WindowMode,
    ) -> WindowMode {
        let asked_fullscreen = self.windows.mode(id) == Some(WindowMode::Fullscreen);
        if asked_fullscreen {
            let after = match place.mode {
                WindowMode::Fullscreen => after_fullscreen,
                mode => mode,
            };
            self.windows.set_after_fullscreen(id, after);
        } else {
            let before = match place.mode {
                WindowMode::Fullscreen => after_fullscreen,
                _ => WindowMode::Normal,
            };
            let _known = self.windows.apply(WmOp::SetMode(id, before));
        }
        let mode = if asked_fullscreen {
            WindowMode::Fullscreen
        } else {
            place.mode
        };
        if mode == WindowMode::Normal {
            if let Some((edges, own)) = place.snapped {
                self.windows.remember_restore(id, own);
                self.windows.set_snapped(id, Some(edges));
            }
        } else if let Some(frame) = own_size(place) {
            self.windows.remember_restore(id, frame);
        }
        mode
    }

    /// Window `id` was placed where it was: it has its `home` on a monitor that is away, is
    /// `minimized` as it was, and its client is told, before the configure that asks for it.
    fn end_restored(&mut self, id: WindowId, home: Option<Home>, minimized: bool) {
        if let Some(home) = home
            && let Some(at) = self.windows.position(id)
        {
            let _known = self.windows.rehome(id, at, None, Some(home));
        }
        if minimized {
            let _known = self.windows.apply(WmOp::SetMinimized(id, true));
        }
        let toplevel = self.windows.get(id).and_then(|r| r.window().toplevel());
        if let Some(toplevel) = toplevel {
            let sessions = &self.session_restore.sessions;
            sessions.tell_restored(toplevel.xdg_toplevel());
        }
    }
}

/// The frame a window placed at `place` has at its own size, snapped or not.
fn own_size(place: &Place) -> Option<Rect<f64, GlobalLogical>> {
    place.snapped.map(|(_, own)| own).or(place.frame)
}
