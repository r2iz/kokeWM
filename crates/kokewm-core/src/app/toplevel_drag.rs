// SPDX-License-Identifier: GPL-3.0-or-later
//! The window a client attached to its drag (`protocols::xdg_toplevel_drag`): a tab taken out
//! of its window, or a window with one tab. While the drag goes on, the window goes with the
//! pointer as in the user's move (`app::interactive::carry`), and the drag's target is the
//! surface behind it.
//!
//! - A window may be attached before the drag or during it, before it maps or after, and
//!   another one once it unmaps or goes: [`State::follow_toplevel_drag`] looks at what is
//!   attached now after each of these.
//! - One attached before its first commit maps under the pointer at its client's size, takes the
//!   focus and does not open with an animation, whatever place, size, size mode and group the
//!   policy gives it (which is asked all the same, and still says who decorates it). One
//!   attached after the policy answered, or mapped again, keeps its size mode, and is put under
//!   the pointer if it has its own size and in the group shown there. If the drag ends before
//!   the window maps, it maps where the drag ended, if it does so soon.
//! - The user's release drops the window as a move's does (`dropped`), into a snap zone too,
//!   whether a client takes the drop or not: the source hears of a drop
//!   (`dnd_drop_performed`) even where nothing takes the drag, since the window's place is
//!   final (a cancel alone tells the client to put its tab back).
//! - Anything else that ends the drag cancels it, and the window stays where it went for its
//!   client to close: Escape (which no client gets then), the source, the toplevel drag or the
//!   client going, the lock, an overview mode, the session's pause.
//! - A window whose carrying ended by itself (the policy's command, a maximize by its client)
//!   stays attached, thus no target, and is not carried again.
//!
//! A window an agent controls, or that is not shown, is not carried.

#[cfg(all(test, feature = "testkit"))]
mod tests;

use std::time::Duration;

use koke_geom::{GlobalLogical, Point};
use koke_time::{Clock, MonoTime};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::utils::{Logical, Point as SmithayPoint};

use super::State;
use super::input::micros;
use super::interactive::CarryEnd;
use super::policy::bridge::Placement;
use super::transitions::{TransitionChoice, TransitionTarget};
use crate::protocols::xdg_toplevel_drag::{ToplevelDragHandler, ToplevelDrags};
use crate::wm::ops::{TiledEdges, WindowMode, WmOp};
use crate::wm::{Desk, WindowId};

/// How long after its drag ended a new window is placed where that was: its client made it for
/// the drag. One placed later is a window like any other.
const LANDS_WITHIN: Duration = Duration::from_secs(2);

/// The toplevel drags, and how far kokeWM is with the window attached to the drag in progress.
#[derive(Debug, Default)]
pub(super) struct ToplevelDrag {
    drags: ToplevelDrags,
    /// The attached window, once it was mapped: it is carried, unless it was not to be.
    taken_up: Option<WindowId>,
    /// The new window the drag placed instead of the policy, until it maps.
    placed: Option<WindowId>,
    landing: Option<Landing>,
}

/// The window whose drag ended before it mapped.
#[derive(Copy, Clone, Debug)]
struct Landing {
    held: Held,
    /// Where the pointer was then, and whose outputs it was among.
    at: Point<f64, GlobalLogical>,
    desk: Desk,
    /// When it is too late to go there, unless the drag placed it before.
    until: MonoTime,
}

/// A window, and where in its window geometry the pointer holds it.
#[derive(Copy, Clone, Debug)]
struct Held {
    window: WindowId,
    offset: SmithayPoint<i32, Logical>,
}

impl ToplevelDragHandler for State {
    fn toplevel_drags(&mut self) -> &mut ToplevelDrags {
        &mut self.toplevel_drag.drags
    }

    /// Outside the pointer.
    fn toplevel_drag_let_go(&mut self, source: &WlDataSource) {
        if source.is_alive() && self.dragged_source() == Some(source) {
            tracing::debug!("a client let the toplevel drag of its drag go, which ends the drag");
            self.cancel_toplevel_drag();
        }
    }

    fn attachment_changed(&mut self) {
        self.follow_toplevel_drag();
    }
}

impl State {
    /// Whether the client that drags may attach windows to its drag.
    pub(super) fn drags_toplevels(&self) -> bool {
        self.dragged_source()
            .is_some_and(|source| self.toplevel_drag.drags.has(source))
    }

    /// The window attached to the drag in progress, mapped or not: no target of the drag.
    /// Inside the pointer too, as all that asks for it.
    pub(super) fn dragged_window(&self) -> Option<WindowId> {
        self.held_by_drag().map(|held| held.window)
    }

    fn held_by_drag(&self) -> Option<Held> {
        let attached = self.toplevel_drag.drags.attached(self.dragged_source()?)?;
        let toplevel = self
            .globals
            .shell
            .xdg_shell
            .get_toplevel(&attached.toplevel)?;
        Some(Held {
            window: self.window_of(toplevel.wl_surface())?,
            offset: attached.offset,
        })
    }

    /// Makes the drag in progress carry the window attached to it, once it is mapped, and no
    /// other: a drag started, or a window was attached, mapped or detached. Each window is
    /// taken up once.
    pub(super) fn follow_toplevel_drag(&mut self) {
        let held = self
            .held_by_drag()
            .filter(|held| self.windows.is_mapped(held.window));
        let window = held.map(|held| held.window);
        if self.toplevel_drag.taken_up == window {
            return;
        }
        if let Some(former) = std::mem::replace(&mut self.toplevel_drag.taken_up, window)
            && self.interactive.carried() == Some(former)
        {
            // Its group may hide it now.
            let focus = self.windows.focus();
            self.cancel_interactive(former);
            self.tell_focus_change(focus);
            self.poll_policy();
        }
        if let Some(Held { window, offset }) = held
            && self.may_carry(window)
        {
            self.focus_and_raise(window);
            // The pointer went to what is under it with that, which ends the drag if the
            // surface it was pressed on is gone.
            if self.toplevel_drag.taken_up == Some(window) {
                self.carry(window, offset);
            }
        }
    }

    /// Window `id` is unmapped or goes: it is attached to no drag any more, and the drag goes
    /// on without it.
    pub(super) fn detach_from_drag(&mut self, id: WindowId) {
        if let Some(toplevel) = self.windows.get(id).and_then(|r| r.window().toplevel()) {
            self.toplevel_drag
                .drags
                .toplevel_unmapped(toplevel.xdg_toplevel());
        }
        let ToplevelDrag {
            taken_up,
            placed,
            landing,
            ..
        } = &mut self.toplevel_drag;
        placed.take_if(|placed| *placed == id);
        landing.take_if(|landing| landing.held.window == id);
        if taken_up.take_if(|taken| *taken == id).is_some() {
            self.forget_interactive(id);
        }
    }

    /// The drag in progress ended with the pointer at `at`: how, for the window attached to
    /// it. Inside the pointer.
    pub(super) fn toplevel_drag_ended(&mut self, end: CarryEnd, at: Point<f64, GlobalLogical>) {
        self.toplevel_drag.taken_up = None;
        let now = self.clock.now();
        if let Some(held) = self.held_by_drag() {
            let desk = self.pointer_desk();
            if !self.windows.is_mapped(held.window) && self.may_go_along(held.window, desk) {
                let until = now.checked_add(LANDS_WITHIN).unwrap_or(now);
                self.toplevel_drag.landing = Some(Landing {
                    held,
                    at,
                    desk,
                    until,
                });
            }
            // It may have the pointer again.
            self.mark_pointer_stale();
        }
        self.interactive.let_carried_go(end, micros(now));
    }

    /// Where new window `id` goes, which the policy decided as `placement`: under the pointer
    /// if a drag has it, or had it as it ended.
    pub(super) fn placed_by_drag(&mut self, id: WindowId, placement: Placement) -> Placement {
        let Some((held, pointer, _)) = self.held_unmapped(id) else {
            return placement;
        };
        let Some(rect) = self.held_at(id, held.offset, pointer) else {
            return placement;
        };
        // Its client may have asked for a maximize besides a fullscreen.
        self.windows.set_after_fullscreen(id, WindowMode::Normal);
        self.toplevel_drag.placed = Some(id);
        Placement {
            at: rect.origin(),
            size: None,
            mode: WindowMode::Normal,
            focus: true,
            open: TransitionChoice::AtOnce,
            group: None,
            tiled: TiledEdges::NONE,
            ..placement
        }
    }

    /// Window `id` is about to map: places it as [`Self::placed_by_drag`] did, now that it has
    /// its size (or was attached since), in the workspace shown there. Returns whether a drag has
    /// it: nothing else says where it goes then.
    pub(super) fn map_where_dragged(&mut self, id: WindowId) -> bool {
        let held = self.held_unmapped(id);
        let drag = &mut self.toplevel_drag;
        drag.placed.take_if(|placed| *placed == id);
        drag.landing.take_if(|landing| landing.held.window == id);
        let Some((held, pointer, desk)) = held else {
            return false;
        };
        self.forget_restored(id);
        self.windows.forget_company(id);
        let _known = self.windows.apply(WmOp::SetMinimized(id, false));
        self.transitions
            .choose(TransitionTarget::Open(id), TransitionChoice::AtOnce);
        if self.windows.mode(id) == Some(WindowMode::Normal)
            && let Some(rect) = self.held_at(id, held.offset, pointer)
        {
            let rect = self.in_sight(desk, rect);
            self.held_places_go_to(id, rect.origin(), desk);
            let _known = self.windows.apply(WmOp::PlaceOn(id, rect, desk));
        }
        // The one the policy named, or it was in before it unmapped, may hide it. A window
        // that maps in none joins the one shown.
        let _known = self.windows.apply(WmOp::SetGroup(id, None));
        true
    }

    /// Whether a drag has window `id`, which has not mapped, or had it as it ended.
    pub(super) fn is_held_unmapped(&self, id: WindowId) -> bool {
        self.held_unmapped(id).is_some()
    }

    /// How the pointer holds window `id`, which has not mapped, where, and among whose outputs:
    /// with the drag in progress, if it [may go](Self::may_go_along) there, or as its drag ended
    /// (if it is not too late, and an output of those is there still).
    fn held_unmapped(&self, id: WindowId) -> Option<(Held, Point<f64, GlobalLogical>, Desk)> {
        let ToplevelDrag {
            placed, landing, ..
        } = &self.toplevel_drag;
        let landing = landing.filter(|landing| {
            let Landing {
                held,
                at,
                desk,
                until,
            } = landing;
            let mut outputs = self.outputs.on_desk(*desk);
            (*placed == Some(held.window) || self.clock.now() < *until)
                && outputs.any(|(_, entry)| entry.frame.logical_rect().to_f64().contains_point(*at))
        });
        let dragged = self.held_by_drag();
        let dragged = dragged.map(|held| (held, self.pointer_location(), self.pointer_desk()));
        let dragged = dragged.filter(|&(_, _, desk)| self.may_go_along(id, desk));
        let landed = landing.map(|landing| (landing.held, landing.at, landing.desk));
        (dragged.into_iter().chain(landed)).find(|(held, ..)| held.window == id)
    }
}
