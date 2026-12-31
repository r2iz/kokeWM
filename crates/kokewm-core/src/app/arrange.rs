// SPDX-License-Identifier: GPL-3.0-or-later
//! How windows change place, size and size mode (m2-plan 3.13, 3.14).
//!
//! The operations of one batch (the policy's commands of one decision, a client's request)
//! that change a window's size wait for it (`wm::txn`): the window is configured with its
//! new size at once, and its new position and the batch's stacking apply in the dispatch of
//! the commit that brings the size, or after 100 ms. So the window is never drawn at its
//! new position with its old size, nor the other way round. A move that keeps the size, and
//! everything else, applies at once. A window kokectl sends to another output changes its group
//! only there: if its old size still puts it on the output it left after those 100 ms, the group
//! waits on for the commit ([`State::join_arrival`]).
//!
//! The size modes: maximized is the usable part of the window's output (the one it is on,
//! `State::output_of_window`, or the one the user dropped it at: `State::maximize_on`), and
//! normal goes back to where the window was before it was maximized, at that size;
//! fullscreen covers the window's output (or the one its client named), waiting for the new
//! size as a maximize does. Normal for a fullscreen window (the client's unfullscreen, the
//! policy's normal state) is the mode it had before (`wm::Windows::after_fullscreen`):
//! maximized again, or where it was at its size (a window that started fullscreen, which
//! has no such place: the middle of its output's usable part, at the size its client
//! chooses). A client's maximize or unmaximize request while its window is fullscreen only
//! changes that mode, as xdg-shell says (2026-11-16). A client's requests for a mode or to
//! be minimized go the way of the policy's commands, and the policy is told.
//!
//! The tiled edges a window's client is told (xdg-shell's `tiled_*`, [`State::retile`]):
//! none in a maximize or fullscreen; a snap's while a move's drop snaps the window (an unmap
//! keeps them); else the policy's (`SetTiled`, a manage reply's), which the window keeps until
//! the policy says others. A batch notes the policy's edges before its other operations and
//! stages them only with a configure: they go out with the configure of a place or a size
//! mode of the same window, or in one of their own at the batch's end (as do the policy's
//! edges back when the batch ends a snap), and none when they do not change. A configure asks
//! for the frame inside the decoration's insets of the edges it tells: a change of edges that
//! changes the insets keeps the frame the window was asked for.

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::AnimationTrigger;
use koke_time::{Clock, MonoTime};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::Serial;
use smithay::wayland::compositor::with_states;
use smithay::wayland::shell::xdg::{ToplevelSurface, XdgToplevelSurfaceData};

use super::State;
use super::output::to_be_seen;
use super::policy::bridge::{Change, Effect};
use super::transitions::TransitionTarget;
use crate::input::OutputId;
use crate::wm::groups::GroupId;
use crate::wm::ops::{TiledEdges, WindowMode, WmOp};
use crate::wm::{Arrival, ArrivalTicket, Desk, WindowId};

/// The window operations of one batch that wait for new sizes: the configures the windows
/// are to commit first, and what applies then. Other code that changes a window's size and
/// place together waits the same way: it configures the window, then [`Batch::wait`]s for
/// the configure and [`Batch::hold`]s what goes with the new size. (A decoration switched
/// on or off needs neither: the client keeps its size, and the frame grows or shrinks from
/// its corner with the commit that takes the new mode.)
#[derive(Debug, Default)]
pub(crate) struct Batch {
    waiting: Vec<(WindowId, Serial)>,
    held: Vec<WmOp>,
    /// Windows that go to the middle of an area (an output's usable part, on its desk) at the
    /// sizes they take: they go with the held operations.
    centered: Vec<(WindowId, Rect<f64, GlobalLogical>, Desk)>,
    /// Raises and lowers: they apply with the held operations, or at the end of the batch.
    stacking: Vec<WmOp>,
    /// What the policy is told once the batch's operations applied.
    told: Vec<Change>,
    /// The drops whose windows join the groups they bring them into once the batch's
    /// operations put them there ([`State::join_arrival`]), each with where a newer place of
    /// the window puts it instead of the drop, if one does.
    joins: Vec<(ArrivalTicket, Option<Rect<f64, GlobalLogical>>)>,
    /// The drops whose windows arrive with the batch's operations
    /// (`wm::Windows::drop_onto`): their arrivals end once those applied.
    arrivals: Vec<ArrivalTicket>,
    /// Applied once, without waiting for client configures.
    warp: Option<Point<f64, GlobalLogical>>,
    /// Windows whose tiled edges the batch set or ended a snap of: a configure goes out at
    /// its end for those whose edges no configure of the batch told yet.
    retiled: Vec<WindowId>,
}

/// What a batch holds while it waits (`wm::txn`): its operations, then what the policy is
/// told of them.
#[derive(Debug)]
pub(super) enum Held {
    Op(WmOp),
    /// The window goes to the middle of the area, on the desk, at the size it took then.
    Centered(WindowId, Rect<f64, GlobalLogical>, Desk),
    /// A drop's window is where the drop puts it (`wm::Windows::arrived`).
    Arrived(ArrivalTicket),
    /// A drop's window joins the group the drop brings it into ([`State::join_arrival`]), if
    /// it lands where the drop brings it: the place of the drop does; a newer place that took
    /// the place of the drop's (at the rectangle) does if it is on the drop's output. With the
    /// configure the batch waited for the window to commit, if it did.
    Join(
        ArrivalTicket,
        Option<Rect<f64, GlobalLogical>>,
        Option<Serial>,
    ),
    Tell(Change),
}

impl Held {
    /// Whether it places window `id`.
    pub(super) fn places(&self, id: WindowId) -> bool {
        matches!(self, Self::Op(op) if op.places(id))
    }

    /// The desk it puts window `id` on, if it puts it anywhere.
    fn desk_for(&self, id: WindowId) -> Option<Desk> {
        match *self {
            Self::Op(WmOp::PlaceOn(w, _, desk)) | Self::Centered(w, _, desk) if w == id => {
                Some(desk)
            }
            _ => None,
        }
    }

    /// What becomes of it once a newer place of window `id` takes the place of where it puts
    /// the window.
    fn superseded_for(self, id: WindowId) -> Superseded {
        match self {
            Self::Op(op) if op.places(id) => Superseded::Goes,
            Self::Centered(w, ..) if w == id => Superseded::Goes,
            Self::Arrived(ticket) | Self::Join(ticket, ..) if ticket.window() == id => {
                Superseded::Follows(self)
            }
            Self::Tell(Change::Interactive(w, _)) if w == id => Superseded::Follows(self),
            held => Superseded::Stays(held),
        }
    }

    /// What it is once a place at `at` on `desk` wins over where it puts window `id` once the
    /// window took its new size: a place of the window goes to `at` at the size it holds, and a
    /// place in the middle of an area goes; anything else stays as it is.
    fn placed_over(self, id: WindowId, at: Point<f64, GlobalLogical>, desk: Desk) -> Option<Self> {
        match self {
            Self::Op(WmOp::Place(w, rect) | WmOp::PlaceOn(w, rect, _)) if w == id => {
                let moved = Rect::new(at, rect.size()).unwrap_or(rect);
                Some(Self::Op(WmOp::PlaceOn(w, moved, desk)))
            }
            Self::Centered(w, ..) if w == id => None,
            held => Some(held),
        }
    }
}

/// What becomes of what a batch holds once a newer place of a window takes the place of where
/// the batch puts it.
enum Superseded {
    Stays(Held),
    /// A place of the window, or one in the middle of an area.
    Goes,
    /// What ends where the window is put (a drop's arrival of it, its join of a group, the
    /// end of its move) goes with the newer place.
    Follows(Held),
}

/// Where a change of size mode puts a window once its client took the new size.
enum Goes {
    To(Rect<f64, GlobalLogical>),
    /// To the middle of the area (a window that has no place of its own to go back to).
    Centered(Rect<f64, GlobalLogical>),
}

impl Batch {
    /// Whether the batch waits for window `id` to commit a configure.
    fn waits_for(&self, id: WindowId) -> bool {
        self.waiting.iter().any(|&(w, _)| w == id)
    }

    /// The place the batch has for window `id`, and its desk, once the client took its size.
    fn place_of(&self, id: WindowId) -> Option<(Rect<f64, GlobalLogical>, Desk)> {
        self.held.iter().rev().find_map(|op| match *op {
            WmOp::PlaceOn(w, rect, desk) if w == id => Some((rect, desk)),
            _ => None,
        })
    }

    /// Where the batch takes window `id`: to its place, or to the middle of the area.
    fn takes(&self, id: WindowId) -> Option<(Rect<f64, GlobalLogical>, Desk)> {
        let centered = || self.centered.iter().rev().find(|&&(w, ..)| w == id);
        self.place_of(id)
            .or_else(|| centered().map(|&(_, area, desk)| (area, desk)))
    }

    /// A newer place of window `id` at `to` takes the place of the batch's own: the batch no
    /// longer puts the window anywhere, and its drops' joins of the window go by `to`.
    fn superseded(&mut self, id: WindowId, to: Rect<f64, GlobalLogical>) {
        self.held.retain(|op| !op.places(id));
        self.centered.retain(|&(w, ..)| w != id);
        for (ticket, at) in &mut self.joins {
            if ticket.window() == id {
                *at = Some(to);
            }
        }
    }

    /// The batch waits until window `id` has committed the configure of `serial` (or a
    /// newer one).
    pub(crate) fn wait(&mut self, id: WindowId, serial: Serial) {
        self.waiting.push((id, serial));
    }

    /// `op` applies once the batch no longer waits.
    pub(crate) fn hold(&mut self, op: WmOp) {
        self.held.push(op);
    }

    /// Window `id`'s tiled edges go out at the batch's end, if none of its configures told
    /// them before.
    pub(super) fn retile(&mut self, id: WindowId) {
        self.retiled.push(id);
    }

    /// Only the last warp applies, after immediate window changes and before the hover look.
    pub(super) fn warp_cursor(&mut self, at: Point<f64, GlobalLogical>) {
        self.warp = Some(at);
    }

    /// The policy is told `change` once the batch's operations applied (so that it sees
    /// the windows where they went).
    pub(crate) fn tell(&mut self, change: Change) {
        self.told.push(change);
    }

    /// [`Self::tell`], unless the batch tells `change` already (one an older place of the
    /// window left it: [`State::supersede_places`]).
    pub(super) fn tell_once(&mut self, change: Change) {
        if !self.told.contains(&change) {
            self.tell(change);
        }
    }

    /// The window of the drop of `ticket` arrives with the batch's operations: its arrival
    /// ends once they applied (`wm::Windows::arrived`).
    pub(crate) fn arrive(&mut self, ticket: ArrivalTicket) {
        self.arrivals.push(ticket);
    }

    /// The window of the drop of `ticket` joins the group the drop brings it into once the
    /// batch's operations put it there ([`State::join_arrival`]), which ends its arrival
    /// instead of the batch; `to`: where a newer place puts it instead of the drop, if one
    /// does ([`Held::Join`]).
    pub(crate) fn join(&mut self, ticket: ArrivalTicket, to: Option<Rect<f64, GlobalLogical>>) {
        self.arrivals.retain(|&arriving| arriving != ticket);
        self.joins.push((ticket, to));
    }
}

/// What the batches applied leave to do once the window whose commit applied them took its
/// new size ([`State::follow_configure`]): the focus is settled, and the policy told.
#[must_use]
pub(super) struct Applied {
    any: bool,
    told: Vec<Change>,
}

impl State {
    /// Applies `effects` as one batch (see the module documentation), telling the policy
    /// of the focus as each changes it, and of the window under the pointer once, at the end
    /// (`app::input::hover`); the switches of the outputs' groups it made show as the rules
    /// of transitions choose (`app::windows::group_switch`).
    pub(crate) fn apply_batch(&mut self, effects: Vec<Effect>) {
        let before = self.groups_before();
        let focus = self.one_hover_look(|state| {
            let mut batch = Batch::default();
            // Tiled edges change only what the windows' next configures tell: noted first,
            // they go out with the batch's places and size modes of the same windows.
            let (tiles, rest): (Vec<_>, Vec<_>) = effects
                .into_iter()
                .partition(|effect| matches!(effect, Effect::Tiled(..)));
            for effect in tiles.into_iter().chain(rest) {
                let focus = state.windows.focus();
                let effect = state.placed_by_policy(effect, &batch);
                state.batch_effect(effect, &mut batch);
                state.tell_focus_change(focus);
            }
            let focus = state.windows.focus();
            state.commit_batch(batch);
            focus
        });
        self.tell_focus_change(focus);
        self.group_switches_applied(before);
    }

    /// `effect` of the policy's, a place with the desk its coordinates leave the window on
    /// ([`Self::placed_by_coordinates`]).
    fn placed_by_policy(&self, effect: Effect, batch: &Batch) -> Effect {
        let Effect::Wm(WmOp::Place(id, rect)) = effect else {
            return effect;
        };
        let (rect, desk) = self.placed_by_coordinates(rect, self.going_desk(id, batch));
        Effect::Wm(WmOp::PlaceOn(id, rect, desk))
    }

    /// The desk window `id` goes to: where `batch`, else the batches that wait, put it last,
    /// or the one it is on.
    fn going_desk(&self, id: WindowId, batch: &Batch) -> Desk {
        (batch.takes(id)).map_or_else(|| self.desk_bound_for(id), |(_, desk)| desk)
    }

    /// The output window `id` is on for its size modes: where `batch` put it last, if it did,
    /// else as [`Self::output_bound_for`] says.
    fn output_bound_in(&self, id: WindowId, batch: &Batch) -> Option<OutputId> {
        match batch.takes(id) {
            Some((there, desk)) => self.output_toward(desk, there),
            None => self.output_bound_for(id),
        }
    }

    /// Window `id` is to go to `desk`, as `batch` decides now: if that is another one than it went
    /// to, a press on it before has it no more, and it goes there for no parent it had before.
    fn sent_to(&mut self, id: WindowId, desk: Desk, batch: &Batch) {
        if desk != self.going_desk(id, batch) {
            self.press_lets_go(id);
            self.windows.forget_company(id);
        }
    }

    /// The desk window `id` goes to: where the batches that wait put it last, or the one it is
    /// on.
    pub(super) fn desk_bound_for(&self, id: WindowId) -> Desk {
        (self.txns.held())
            .filter_map(|held| held.desk_for(id))
            .last()
            .unwrap_or_else(|| self.windows.desk(id))
    }

    /// The virtual output of `desk` is gone, and the windows `were_on` it are on the monitors:
    /// what the batches that wait hold for them there puts them where `to` says on the
    /// monitors, or in the middle of the monitor they are on now; a window that was only on its
    /// way there stays where it is.
    pub(super) fn held_places_leave(
        &mut self,
        desk: Desk,
        were_on: &[WindowId],
        to: impl Fn(Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical>,
    ) {
        let middle: BTreeMap<WindowId, Rect<f64, GlobalLogical>> = were_on
            .iter()
            .filter_map(|&id| Some((id, self.usable_area(self.output_of_window(id)?)?)))
            .collect();
        let mut went = Vec::new();
        self.txns.rework(|held| match held {
            Held::Op(WmOp::PlaceOn(id, rect, on)) if on == desk => {
                were_on.contains(&id).then(|| {
                    let rect = to(rect);
                    went.push((id, rect));
                    Held::Op(WmOp::PlaceOn(id, rect, Desk::Monitors))
                })
            }
            Held::Centered(id, _, on) if on == desk => middle
                .get(&id)
                .map(|&area| Held::Centered(id, area, Desk::Monitors)),
            held => Some(held),
        });
        for (id, rect) in went {
            self.windows.redirect_going_back(id, rect);
        }
    }

    /// The virtual output of `desk` moved: what the batches that wait hold for windows there puts
    /// them where `to` says.
    pub(super) fn held_places_follow(
        &mut self,
        desk: Desk,
        to: impl Fn(Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical>,
    ) {
        let mut went = Vec::new();
        self.txns.rework(|held| {
            Some(match held {
                Held::Op(WmOp::PlaceOn(id, rect, on)) if on == desk => {
                    let rect = to(rect);
                    went.push((id, rect));
                    Held::Op(WmOp::PlaceOn(id, rect, on))
                }
                Held::Centered(id, area, on) if on == desk => Held::Centered(id, to(area), on),
                held => held,
            })
        });
        for (id, rect) in went {
            self.windows.redirect_going_back(id, rect);
        }
    }

    /// Ends `batch`: what it holds applies once the windows it waits for have committed
    /// their configures, or now if it waits for none.
    pub(crate) fn commit_batch(&mut self, batch: Batch) {
        let Batch {
            waiting,
            held,
            centered,
            stacking,
            told,
            joins,
            arrivals,
            warp,
            retiled,
        } = batch;
        for id in retiled {
            self.retile(id, self.windows.mode(id).unwrap_or(WindowMode::Normal));
            if let Some(toplevel) = self.windows.get(id).and_then(|r| r.window().toplevel())
                && toplevel.is_initial_configure_sent()
            {
                // It keeps the frame it has: nothing waits for it.
                let _sent = toplevel.send_pending_configure();
            }
        }
        let configure = |id| {
            (waiting.iter().rev())
                .find(|&&(w, _)| w == id)
                .map(|&(_, serial)| serial)
        };
        let joins: Vec<_> = (joins.into_iter())
            .map(|(ticket, to)| Held::Join(ticket, to, configure(ticket.window())))
            .collect();
        let held = held
            .into_iter()
            .map(Held::Op)
            .chain(
                centered
                    .into_iter()
                    .map(|(id, area, desk)| Held::Centered(id, area, desk)),
            )
            .chain(stacking.into_iter().map(Held::Op))
            .chain(joins)
            .chain(arrivals.into_iter().map(Held::Arrived))
            .chain(told.into_iter().map(Held::Tell))
            .collect();
        let now = self.clock.now();
        let ready = self.txns.begin(held, waiting, now);
        self.apply_held(ready);
        self.windows.settle_focus();
        if let Some(at) = warp {
            self.warp_cursor(at);
        }
    }

    /// When the batch that waits longest applies without its windows' sizes: the loop's
    /// timer for [`Self::apply_due_batches`].
    pub(crate) fn txn_deadline(&self) -> Option<MonoTime> {
        self.txns.deadline()
    }

    /// Applies the batches whose windows did not commit their sizes by their deadline, and
    /// tells the focus they moved as [`Self::apply_batch`] does (HOVER#4 of chapter 151).
    pub(crate) fn apply_due_batches(&mut self, now: MonoTime) {
        let focus = self.windows.focus();
        let ready = self.txns.due(now);
        let due = !ready.is_empty();
        self.apply_held(ready);
        if due {
            self.tell_focus_change(focus);
        }
    }

    /// Adds window operation `op` to `batch`: a place with a new size and a mode that
    /// changes the size wait for it, raises and lowers go with the batch, the rest applies
    /// now.
    pub(super) fn batch_op(&mut self, op: WmOp, batch: &mut Batch) {
        match op {
            WmOp::SetMode(id, mode) => {
                self.set_mode(id, mode, batch);
            }
            WmOp::Raise(id) | WmOp::Lower(id) if self.windows.is_mapped(id) => {
                batch.stacking.push(op);
            }
            // On hold, it keeps the desk the window goes to now, whatever takes the window to
            // another one before it applies.
            WmOp::Place(id, rect) => {
                let desk = self.going_desk(id, batch);
                self.batch_op(WmOp::PlaceOn(id, rect, desk), batch);
            }
            WmOp::PlaceOn(id, rect, desk) => {
                self.sent_to(id, desk, batch);
                self.seed_crossfade(id);
                self.supersede_places(id, rect, batch);
                match self.resize_to(id, rect.size(), batch) {
                    Some(serial) => {
                        batch.wait(id, serial);
                        batch.hold(op);
                    }
                    // The batch already waits for the size the window is asked for.
                    None if batch.waits_for(id) => batch.hold(op),
                    None => self.apply_now(op),
                }
            }
            op => self.apply_now(op),
        }
    }

    /// A newer place of window `id` at `to` (in `batch`) takes the place of where the batches
    /// that wait, and `batch` itself, put it: an older batch that applies later, when another
    /// of its windows commits or it times out, does not take the window back. What ended
    /// with the older place goes with `batch`: a drop's arrival of the window, its join of a
    /// group (which goes by `to` when it applies: [`Held::Join`]), and the end of its move.
    fn supersede_places(&mut self, id: WindowId, to: Rect<f64, GlobalLogical>, batch: &mut Batch) {
        let mut follows = Vec::new();
        self.txns.rework(|held| match held.superseded_for(id) {
            Superseded::Stays(held) => Some(held),
            Superseded::Goes => None,
            Superseded::Follows(held) => {
                follows.push(held);
                None
            }
        });
        batch.superseded(id, to);
        for held in follows {
            match held {
                Held::Join(ticket, ..) => batch.join(ticket, Some(to)),
                Held::Arrived(ticket) => batch.arrive(ticket),
                Held::Tell(change) => batch.tell(change),
                Held::Op(_) | Held::Centered(..) => {}
            }
        }
    }

    /// Puts window `id` in size mode `mode` within `batch` (see the module documentation).
    /// Returns whether a configure went out: before the initial configure, none does (that
    /// one carries the mode), and a window already so is left as it is.
    pub(super) fn set_mode(&mut self, id: WindowId, mode: WindowMode, batch: &mut Batch) -> bool {
        self.set_mode_on(id, mode, None, batch)
    }

    /// Maximizes window `id` on output `output` (its usable area) within `batch`, whichever
    /// output the window is on: the user dropped it at that output's top edge
    /// (`app::interactive`).
    pub(super) fn maximize_on(
        &mut self,
        id: WindowId,
        output: OutputId,
        batch: &mut Batch,
    ) -> bool {
        self.set_mode_on(id, WindowMode::Maximized, Some(output), batch)
    }

    /// [`Self::set_mode`], with a maximize or fullscreen filling `output` if given, else the
    /// window's own (or, fullscreen, the one its client or a taskbar asked for).
    /// Normal for a fullscreen window is the mode it leaves fullscreen to
    /// (`wm::Windows::after_fullscreen`).
    pub(super) fn set_mode_on(
        &mut self,
        id: WindowId,
        mode: WindowMode,
        output: Option<OutputId>,
        batch: &mut Batch,
    ) -> bool {
        let Some(window) = self.windows.get(id).map(|r| r.window().clone()) else {
            return false;
        };
        let Some(toplevel) = window.toplevel().cloned() else {
            return false;
        };
        let before = self.windows.mode(id).unwrap_or(WindowMode::Normal);
        let mode = self.mode_taken(id, mode);
        if mode != WindowMode::Normal {
            // Only a window at its own size is moved or resized (`app::interactive`).
            self.cancel_interactive(id);
            self.forget_snapped(id);
        }
        self.retile(id, mode);
        let mut desk = self.going_desk(id, batch);
        let on = self.output_bound_in(id, batch);
        let place = match (mode, before) {
            (WindowMode::Fullscreen, _) => {
                // For a maximize from fullscreen, and its end, to go back to the window's own
                // place.
                self.keep_restore(id, batch);
                toplevel.with_pending_state(|state| {
                    state.states.unset(xdg_toplevel::State::Maximized);
                    state.states.set(xdg_toplevel::State::Fullscreen);
                });
                self.fullscreen_cover(id, (output, on), desk)
                    .map(|(output, cover)| {
                        desk = self.outputs.desk_of(output);
                        Goes::To(cover)
                    })
            }
            (WindowMode::Maximized, _) => {
                self.keep_restore(id, batch);
                let output = output.or(on);
                let area = output.and_then(|output| self.usable_area(output));
                desk = output.map_or(desk, |output| self.outputs.desk_of(output));
                toplevel.with_pending_state(|state| {
                    state.states.unset(xdg_toplevel::State::Fullscreen);
                    state.states.set(xdg_toplevel::State::Maximized);
                });
                let size = area.map(|area| self.client_size(&window, area.size()));
                toplevel.with_pending_state(|state| state.size = size);
                area.map(Goes::To)
            }
            (WindowMode::Normal, WindowMode::Maximized | WindowMode::Fullscreen) => {
                let restore = self.take_restore_on(id, desk);
                let own = restore.filter(|r| !r.size().is_empty());
                toplevel.with_pending_state(|state| {
                    state.states.unset(xdg_toplevel::State::Fullscreen);
                    state.states.unset(xdg_toplevel::State::Maximized);
                });
                let size = own.map(|r| self.client_size(&window, r.size()));
                toplevel.with_pending_state(|state| state.size = size);
                match (own, before) {
                    // A window that started fullscreen has no place of its own (the one it
                    // mapped at was chosen without its size).
                    (None, WindowMode::Fullscreen) if !self.restores_under_pointer(id) => {
                        let area = on.and_then(|output| self.usable_area(output));
                        area.map(Goes::Centered)
                    }
                    _ => restore.map(Goes::To),
                }
            }
            (WindowMode::Normal, WindowMode::Normal) => {
                self.place_without_crossfade(id);
                return false;
            }
        };
        self.sent_to(id, desk, batch);
        // The change cross-fades to the place it puts the window in (a maximize, a restore, a
        // fullscreen's cover); a place the window's new size decides (the middle of its
        // output) takes no seed of the crossfade it was chosen for (J-1228; judgment-log 129).
        // Either way the choice was this change's.
        if matches!(place, Some(Goes::To(_))) {
            self.seed_crossfade(id);
        } else {
            self.place_without_crossfade(id);
        }
        let _known = self.windows.apply(WmOp::SetMode(id, mode));
        // While the client has not answered a configure, or a batch still waits for this
        // window (a configure acked but not yet committed), a place waits on a configure of
        // its own though the state asked for is the one sent last (a second fullscreen on
        // another output of the same size): batches apply oldest first, so a place held for
        // the earlier configure cannot come after it (CXM2-1, CXMR-1).
        let unanswered = place.is_some() && (awaits_answer(&toplevel) || self.txns.waits_for(id));
        let serial = toplevel
            .is_initial_configure_sent()
            .then(|| match toplevel.send_pending_configure() {
                None if unanswered => Some(toplevel.send_configure()),
                sent => sent,
            })
            .flatten();
        if let Some(Goes::To(to) | Goes::Centered(to)) = place {
            self.supersede_places(id, to, batch);
        }
        match (place, serial) {
            (Some(goes), Some(serial)) => {
                batch.wait(id, serial);
                match goes {
                    Goes::To(rect) => batch.hold(WmOp::PlaceOn(id, rect, desk)),
                    Goes::Centered(area) => batch.centered.push((id, area, desk)),
                }
            }
            (Some(Goes::To(rect)), None) => self.apply_now(WmOp::PlaceOn(id, rect, desk)),
            // Before the initial configure the window has no size to be centered at: it stays
            // where the policy put it.
            (Some(Goes::Centered(_)), None) | (None, _) => {}
        }
        serial.is_some()
    }

    /// The size mode window `id` takes when `mode` is asked for: normal for a fullscreen
    /// window is the mode it leaves fullscreen to (`wm::Windows::after_fullscreen`), before its
    /// initial configure as after it (CXM2-3).
    pub(super) fn mode_taken(&self, id: WindowId, mode: WindowMode) -> WindowMode {
        match (mode, self.windows.mode(id)) {
            (WindowMode::Normal, Some(WindowMode::Fullscreen)) => self
                .windows
                .after_fullscreen(id)
                .unwrap_or(WindowMode::Normal),
            _ => mode,
        }
    }

    /// Snaps window `id` to `rect`, a part of the `usable` area of output `on`, within `batch`
    /// (a move's drop in a snap zone, `app::interactive`): at its own size mode, tiled at the
    /// edges of the usable area it touches (xdg-shell's `tiled_*`), to go back to `restore`
    /// when it is moved again.
    pub(super) fn snap_to(
        &mut self,
        id: WindowId,
        rect: Rect<f64, GlobalLogical>,
        (on, usable): (OutputId, Rect<f64, GlobalLogical>),
        restore: Rect<f64, GlobalLogical>,
        batch: &mut Batch,
    ) {
        let desk = self.outputs.desk_of(on);
        let Some(toplevel) = self
            .windows
            .get(id)
            .and_then(|r| r.window().toplevel().cloned())
        else {
            return;
        };
        self.windows.remember_restore(id, restore);
        let near = |a: f64, b: f64| (a - b).abs() < 0.5;
        let edges = TiledEdges {
            left: near(rect.left(), usable.left()),
            right: near(rect.right(), usable.right()),
            top: near(rect.top(), usable.top()),
            bottom: near(rect.bottom(), usable.bottom()),
        };
        self.windows.set_snapped(id, Some(edges));
        self.retile(id, WindowMode::Normal);
        self.batch_op(WmOp::PlaceOn(id, rect, desk), batch);
        if toplevel.is_initial_configure_sent() {
            // The tiles go out even when the size stays.
            let _sent = toplevel.send_pending_configure();
        }
    }

    /// Takes window `id` out of its snap within `batch`: it goes back to its own size, where
    /// it remembered to go (`app::interactive` puts it under the pointer), tiled at the
    /// policy's edges (none unless the policy said some).
    pub(super) fn unsnap(&mut self, id: WindowId, batch: &mut Batch) {
        let Some(window) = self.windows.get(id).map(|r| r.window().clone()) else {
            return;
        };
        let Some(toplevel) = window.toplevel().cloned() else {
            return;
        };
        self.windows.set_snapped(id, None);
        self.retile(id, WindowMode::Normal);
        let desk = self.going_desk(id, batch);
        let restore = self.take_restore_on(id, desk);
        let size = restore
            .map(|r| r.size())
            .filter(|size| !size.is_empty())
            .map(|size| self.client_size(&window, size));
        toplevel.with_pending_state(|state| state.size = size);
        let serial = toplevel
            .is_initial_configure_sent()
            .then(|| toplevel.send_pending_configure())
            .flatten();
        if let Some(to) = restore {
            self.supersede_places(id, to, batch);
        }
        match (restore.map(|r| WmOp::PlaceOn(id, r, desk)), serial) {
            (Some(place), Some(serial)) => {
                batch.wait(id, serial);
                batch.hold(place);
            }
            (Some(place), None) => self.apply_now(place),
            (None, _) => {}
        }
    }

    /// Takes where window `id` goes back to from its mode or snap
    /// (`wm::Windows::take_restore`), to go there on `desk`: inside the desk's nearest output if
    /// none of them reaches it, as the window came from another desk.
    fn take_restore_on(&mut self, id: WindowId, desk: Desk) -> Option<Rect<f64, GlobalLogical>> {
        let restore = self.windows.take_restore(id)?;
        let reached = self.within_reach(desk, restore);
        if reached != restore {
            self.windows.redirect_going_back(id, reached);
        }
        Some(reached)
    }

    /// Window `id` is placed or sized by other means than its snap (the policy's command, a
    /// resize): it is no longer snapped, and tiled at the policy's edges from its next
    /// configure (none unless the policy said some). Returns whether it was snapped: a batch
    /// that ends a snap tells the edges at its end if nothing else of it configures the
    /// window.
    pub(super) fn forget_snapped(&mut self, id: WindowId) -> bool {
        if !self.windows.is_snapped(id) {
            return false;
        }
        self.windows.set_snapped(id, None);
        self.windows.forget_restore(id);
        let mode = self.windows.mode(id).unwrap_or(WindowMode::Normal);
        self.retile(id, mode);
        true
    }

    /// The policy says window `id` is tiled at `edges` (a `SetTiled`) within `batch`: its
    /// client is told them as [`Self::retile`] says, with the batch's next configure of the
    /// window that stages them (a place, a size mode) or at the batch's end. Nothing stages
    /// them now: a resize the batch's maximize cancels does not tell them on the way.
    pub(super) fn set_tiled(&mut self, id: WindowId, edges: TiledEdges, batch: &mut Batch) {
        self.windows.set_tiled(id, edges);
        batch.retile(id);
    }

    /// Stages the tiled edges window `id`'s next configure tells in size mode `mode`: none in
    /// a maximize or fullscreen; else its snap's if it is snapped, the policy's if not. When
    /// the decoration's insets of the edges are others, the size the configure asks for is of
    /// the same frame inside the new insets (the frame asked for, else the one held or shown).
    pub(super) fn retile(&self, id: WindowId, mode: WindowMode) {
        let Some(window) = self.windows.get(id).map(|r| r.window().clone()) else {
            return;
        };
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        let edges = match mode {
            WindowMode::Normal => self
                .windows
                .snapped(id)
                .unwrap_or_else(|| self.windows.tiled(id)),
            WindowMode::Maximized | WindowMode::Fullscreen => TiledEdges::NONE,
        };
        if toplevel.with_pending_state(|state| tiled_at(&state.states)) == edges {
            return;
        }
        let before = self.configured_insets(&window);
        toplevel.with_pending_state(|state| tile(&mut state.states, edges));
        if self.configured_insets(&window) == before {
            return;
        }
        let (w, h) = before.extent();
        // The frame the pending size asks for, else (its client chose its size) the one the
        // window manager holds it to or it shows.
        let frame = toplevel
            .with_pending_state(|state| state.size)
            .filter(|size| size.w > 0 && size.h > 0)
            .and_then(|size| Size::new(f64::from(size.w) + w, f64::from(size.h) + h).ok())
            .or_else(|| self.held_place(id).map(|place| place.size()))
            .or_else(|| self.windows.is_mapped(id).then(|| self.frame_size(&window)));
        if let Some(frame) = frame {
            let inside = self.client_size(&window, frame);
            toplevel.with_pending_state(|state| state.size = Some(inside));
        }
    }

    /// Puts window `id` in size mode `mode` now, as a batch of its own.
    pub(super) fn change_mode(&mut self, id: WindowId, mode: WindowMode) -> bool {
        let mut batch = Batch::default();
        let configured = self.set_mode(id, mode, &mut batch);
        self.commit_batch(batch);
        configured
    }

    /// The client of `toplevel` asked for size mode `mode`: it goes the policy's way (as
    /// [`Self::set_mode`] does for a command), animated as the policy's rules of trigger
    /// `STATE` choose (`koke_policy::transition`), the policy is told, and the request is
    /// answered with a configure, as xdg-shell requires. Before the initial configure, the
    /// policy decides from the request (the mode it asked for) on the first commit.
    pub(super) fn client_set_mode(&mut self, toplevel: &ToplevelSurface, mode: WindowMode) {
        let Some(id) = self.window_of(toplevel.wl_surface()) else {
            return;
        };
        if mode == WindowMode::Maximized && self.leaves_fullscreen_to(id, toplevel, mode) {
            return;
        }
        if !toplevel.is_initial_configure_sent() {
            let mode = self.mode_taken(id, mode);
            let _known = self.windows.apply(WmOp::SetMode(id, mode));
            return;
        }
        let choice = self.transition_by_rules(AnimationTrigger::State, id);
        self.transitions
            .choose(TransitionTarget::Resize(id), choice);
        let focus = self.windows.focus();
        if !self.change_mode(id, mode) {
            toplevel.send_configure();
        }
        if self.windows.is_mapped(id) {
            self.tell_policy(Change::ClientChanged(id));
        }
        self.tell_focus_change(focus);
        self.poll_policy();
    }

    /// The client of `toplevel` asked to leave size mode `mode`: back to normal if it is in
    /// that mode (a fullscreen window: to the mode it leaves fullscreen to), else only
    /// answered (a fullscreen window asked to unmaximize stays, to leave fullscreen to
    /// normal).
    pub(super) fn client_leave_mode(&mut self, toplevel: &ToplevelSurface, mode: WindowMode) {
        let id = self.window_of(toplevel.wl_surface());
        if mode == WindowMode::Maximized
            && let Some(id) = id
            && self.leaves_fullscreen_to(id, toplevel, WindowMode::Normal)
        {
            return;
        }
        let current = id.and_then(|id| self.windows.mode(id));
        if current == Some(mode) {
            self.client_set_mode(toplevel, WindowMode::Normal);
        } else if toplevel.is_initial_configure_sent() {
            toplevel.send_configure();
        }
    }

    /// If window `id` is fullscreen, its client's maximize or unmaximize request (`mode`:
    /// maximized or normal) only makes it leave fullscreen to `mode` later, as xdg-shell
    /// says, and is answered. Returns whether the window was fullscreen.
    fn leaves_fullscreen_to(
        &mut self,
        id: WindowId,
        toplevel: &ToplevelSurface,
        mode: WindowMode,
    ) -> bool {
        if self.windows.mode(id) != Some(WindowMode::Fullscreen) {
            return false;
        }
        self.windows.set_after_fullscreen(id, mode);
        if toplevel.is_initial_configure_sent() {
            toplevel.send_configure();
        }
        true
    }

    /// The client of window `surface` asked to minimize it: it goes the policy's way, and
    /// the policy is told. A window that is not mapped stays as it is.
    pub(super) fn client_minimize(&mut self, surface: &WlSurface) {
        let Some(id) = self.window_of(surface) else {
            return;
        };
        if !self.windows.is_mapped(id) {
            return;
        }
        let focus = self.windows.focus();
        self.apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
        self.tell_policy(Change::ClientChanged(id));
        self.tell_focus_change(focus);
        self.poll_policy();
    }

    /// Places window `id` as the commit it applied asks, before the window manager takes
    /// its new size: where the edges a resize keeps put it, what the batches that waited
    /// for its size hold, and under the pointer for a window the user drags out of its
    /// maximize (`app::interactive`).
    ///
    /// What the batches leave to do waits until the window manager took the window's new
    /// size ([`Self::end_applied`], from `follow_mapping`): the focus is settled with the
    /// size the commit gives the window, not the size it had.
    pub(super) fn follow_configure(&mut self, id: WindowId, toplevel: &ToplevelSurface) -> Applied {
        let acked = committed_configure(toplevel);
        self.anchor_resized(id, acked);
        let ready = self.txns.committed(id, acked);
        let applied = self.apply_held_ops(ready);
        self.follow_held_size(id);
        applied
    }

    /// Applies `ops` at once and in their order as one reassignment no transition animates (an
    /// overview's send: groups, places at the windows' sizes, raises; m8-plan 3.3, J-8449), and
    /// gives the pointer to what is under it. A place wins over the places batches hold for the
    /// window ([`Self::held_places_go_to`]). Unlike a batch's end, it leaves the focus where it is
    /// and tells the policy nothing: the caller settles the focus, then tells.
    pub(super) fn reassign(&mut self, ops: Vec<WmOp>) {
        for op in ops {
            if let Some((id, rect)) = op.placed() {
                let at = rect.origin();
                let desk = match op {
                    WmOp::PlaceOn(.., desk) => desk,
                    _ => self.windows.desk(id),
                };
                self.held_places_go_to(id, at, desk);
                self.place_without_crossfade(id);
            }
            self.apply_now(op);
        }
        self.refresh_pointer();
        self.fail_hidden_window_shots();
    }

    /// Window `id` is put at `at` on `desk` at once, by the user's hand or a reassignment, which
    /// wins over the places decided before that batches hold until it takes a new size (the
    /// policy's, a maximize's end): they move there at the sizes they hold, a place in the middle
    /// of an area goes, and the batches still wait for the size. So does where the window goes
    /// back to from its mode, and a resize that its client has yet to answer places it no more.
    pub(super) fn held_places_go_to(
        &mut self,
        id: WindowId,
        at: Point<f64, GlobalLogical>,
        desk: Desk,
    ) {
        self.txns.rework(|held| held.placed_over(id, at, desk));
        self.windows.move_going_back(id, at);
        self.interactive.unanchor(id);
    }

    /// The frame the window manager holds window `id` to, whatever its client draws: where
    /// a batch that waits for its client puts it, else, maximized, its output's usable area,
    /// or, snapped, where it is. `None` for a window at its own size (or fullscreen, which is
    /// never decorated).
    pub(super) fn held_frame(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        match self.windows.mode(id)? {
            WindowMode::Maximized => self
                .held_place(id)
                .or_else(|| self.usable_area(self.output_bound_for(id)?)),
            WindowMode::Normal if self.windows.is_snapped(id) => {
                self.held_place(id).or_else(|| self.windows.rect(id))
            }
            WindowMode::Normal | WindowMode::Fullscreen => None,
        }
    }

    /// The place the batches hold for window `id` until it takes a new size, the one that
    /// applies last: where the window goes, at that size, once its client took it.
    pub(super) fn held_place(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        (self.txns.held())
            .filter_map(|held| match held {
                Held::Op(op) => op.placed(),
                _ => None,
            })
            .filter_map(|(w, rect)| (w == id).then_some(rect))
            .last()
    }

    /// The frame of window `id`, at the place and size it waits for its client to take if it
    /// waits: also once the batch with its place applied without the size.
    pub(super) fn going_frame(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        let placed = |frame: Rect<f64, GlobalLogical>| match self.asked_size(id) {
            Some(size) => Rect::new(frame.origin(), size).unwrap_or(frame),
            None => frame,
        };
        self.held_place(id)
            .filter(|held| !held.size().is_empty())
            .or_else(|| self.windows.rect(id).map(placed))
    }

    /// The size window `id`'s frame takes once its client commits the newest configure it was
    /// sent, if that asks for another size than the one it committed last; `None` also if the
    /// client chooses.
    fn asked_size(&self, id: WindowId) -> Option<Size<f64, GlobalLogical>> {
        let window = self.windows.get(id)?.window();
        let toplevel = window.toplevel()?;
        let taken = toplevel
            .with_cached_state(|state| state.last_acked.as_ref().map(|c| (c.serial, c.state.size)));
        let asked = with_states(toplevel.wl_surface(), |states| {
            let role = states.data_map.get::<XdgToplevelSurfaceData>()?;
            let role = role.lock().ok()?;
            let newest = (role.pending_configures().last()).or(role.last_acked.as_ref())?;
            Some((newest.serial, newest.state.size))
        })?;
        let (_, size) = Some(asked).filter(|&(serial, size)| {
            taken.is_none_or(|(before, had)| serial > before && size != had)
        })?;
        let (w, h) = self.configured_insets(window).extent();
        size.filter(|size| size.w > 0 && size.h > 0)
            .and_then(|size| Size::new(f64::from(size.w) + w, f64::from(size.h) + h).ok())
    }

    /// Asks the client of window `id` for the size inside a frame of `size` if it has yet to take
    /// another one it was asked for, also if its frame has `size` still ([`Self::resize_to`] asks
    /// for none then). Nothing waits for it.
    pub(super) fn recall_size(&self, id: WindowId, size: Size<f64, GlobalLogical>) {
        if self.asked_size(id).is_none_or(|asked| asked == size) {
            return;
        }
        if let Some(window) = self.windows.get(id).map(|record| record.window())
            && let Some(toplevel) = window.toplevel()
        {
            let inside = self.client_size(window, size);
            toplevel.with_pending_state(|state| state.size = Some(inside));
            let _sent = toplevel.send_pending_configure();
        }
    }

    /// The output window `id` is on, for its size modes ([`Self::output_of_window`]); while a
    /// request brings it somewhere, the one it goes to; on its way to another desk, one of that
    /// desk's, the nearest if the one it was to go to went.
    pub(super) fn output_bound_for(&self, id: WindowId) -> Option<OutputId> {
        let desk = self.desk_bound_for(id);
        if desk != self.windows.desk(id) {
            let there = self.held_place(id).or_else(|| self.windows.rect(id))?;
            return self.output_toward(desk, there);
        }
        (self.requested_frame(id))
            .and_then(|frame| self.windows.output_at(desk, frame))
            .or_else(|| self.output_of_window(id))
    }

    /// The output of `desk` that a window which goes to `there` on it is on; the nearest, if it
    /// is on none.
    fn output_toward(&self, desk: Desk, there: Rect<f64, GlobalLogical>) -> Option<OutputId> {
        let there = to_be_seen(self.within_reach(desk, there));
        let on = self.windows.output_at(desk, there);
        on.or_else(|| self.outputs.on_desk(desk).next().map(|(first, _)| first))
    }

    /// Where a request takes window `id` (`app::policy::window_requests`), until it arrives.
    fn requested_frame(&self, id: WindowId) -> Option<Rect<f64, GlobalLogical>> {
        (self.windows.arriving(id))
            .filter(|arrival| matches!(arrival, Arrival::Sent { .. } | Arrival::Placed { .. }))
            .filter(|_| !self.awaits_own_size(id))
            .and_then(|_| self.going_frame(id))
    }

    /// Remembers where window `id` goes back to from a size mode (`wm::Windows::keep_restore`):
    /// for one that `batch` places, or a request takes somewhere, that place.
    fn keep_restore(&mut self, id: WindowId, batch: &Batch) {
        let placed = batch.place_of(id).map(|(there, _)| there);
        if let Some(there) = placed.or_else(|| self.requested_frame(id)) {
            self.windows.remember_restore(id, there);
        }
        self.windows.keep_restore(id);
    }

    /// Whether the batches put window `id` back to a size only its client knows: one that
    /// started maximized or fullscreen has none of its own until it commits one.
    pub(super) fn awaits_own_size(&self, id: WindowId) -> bool {
        self.txns.held().any(|held| match held {
            Held::Op(op) => op
                .placed()
                .is_some_and(|(w, rect)| w == id && rect.size().is_empty()),
            Held::Centered(w, ..) => *w == id,
            _ => false,
        })
    }

    /// Window `id`, which `batch` put on `output`, `from` another one, goes into `group` with
    /// that place: now if the place applied, else once its client took the size that goes with
    /// it ([`Self::join_arrival`]). So its group hides it on neither output meanwhile, and a
    /// newer place off `output`, or another group given to it, wins. An older arrival of the
    /// window ends.
    pub(super) fn join_sent(
        &mut self,
        id: WindowId,
        output: OutputId,
        group: Option<GroupId>,
        from: Option<OutputId>,
        batch: &mut Batch,
    ) {
        let Some(ticket) = self.windows.expect_sent(id, output, group, from) else {
            return;
        };
        if batch.waits_for(id) {
            batch.join(ticket, None);
        } else {
            self.join_sent_group(id, output, group, from);
            self.arrived(ticket);
        }
    }

    /// Window `id`, sent from output `from`, is on `output`: it goes into `group`. If `output`
    /// does not show that, the focus the window had goes to the front window left on `from`, as
    /// a send on one output leaves it (`app::overview`), if there is one.
    fn join_sent_group(
        &mut self,
        id: WindowId,
        output: OutputId,
        group: Option<GroupId>,
        from: Option<OutputId>,
    ) {
        if self.windows.group(id) != group {
            self.apply_now(WmOp::SetGroup(id, group));
        }
        if self.windows.focus() != Some(id) || self.windows.shown_group(output) == group {
            return;
        }
        let front = from
            .and_then(|from| Some((from, self.windows.shown_group(from)?)))
            .and_then(|(from, shown)| self.windows.shown_with(from, shown).first().copied())
            .map(|(front, _)| front)
            .filter(|&front| front != id);
        if front.is_some() {
            self.apply_now(WmOp::Focus(front));
        }
    }

    /// Applies now what the batches that wait for fullscreen windows hold (the covers their
    /// clients did not take yet): the outputs changed, and each covers its output again from
    /// where it was going, not from where it waited to leave (`app::windows::follow_outputs`).
    pub(super) fn apply_held_fullscreen(&mut self) {
        let fullscreen: Vec<WindowId> = self
            .windows
            .iter()
            .map(|(id, _)| id)
            .filter(|&id| self.windows.mode(id) == Some(WindowMode::Fullscreen))
            .collect();
        for id in fullscreen {
            let ready = self.txns.forget(id);
            self.apply_held(ready);
        }
    }

    /// Window `id` went: the batches stop waiting for it.
    pub(super) fn forget_batched(&mut self, id: WindowId) {
        let ready = self.txns.forget(id);
        self.apply_held(ready);
    }

    /// Keeps every mapped maximized window on the usable part of its output, after the
    /// outputs changed.
    pub(super) fn refit_maximized(&mut self) {
        let maximized: Vec<WindowId> = self
            .windows
            .iter()
            .map(|(id, _)| id)
            .filter(|&id| {
                self.windows.is_mapped(id) && self.windows.mode(id) == Some(WindowMode::Maximized)
            })
            .collect();
        let mut batch = Batch::default();
        for id in maximized {
            self.set_mode(id, WindowMode::Maximized, &mut batch);
        }
        self.commit_batch(batch);
    }

    /// Applies the operations batches held and, if there were any, gives the pointer to what
    /// is under it now; a batch's application ends here (its end, or its held part's), and a
    /// shot whose window it left hidden fails (`app::screenshot`). Then tells the policy what
    /// the batches had for it.
    fn apply_held(&mut self, held: Vec<Held>) {
        let applied = self.apply_held_ops(held);
        self.end_applied(applied);
    }

    /// Applies the operations batches held; what is left to do is the caller's
    /// ([`Self::end_applied`]).
    fn apply_held_ops(&mut self, held: Vec<Held>) -> Applied {
        let mut told = Vec::new();
        let mut applied = false;
        for held in held {
            match held {
                Held::Op(op) => {
                    let op = match op {
                        WmOp::PlaceOn(id, rect, desk) => self.placed_now(id, rect, desk),
                        op => op,
                    };
                    self.apply_now(op);
                    applied = true;
                }
                Held::Centered(id, area, desk) => {
                    self.center_in(id, area, desk);
                    applied = true;
                }
                Held::Arrived(ticket) => {
                    self.arrived(ticket);
                    applied = true;
                }
                Held::Join(ticket, to, configure) => {
                    // The policy learns the group a sent window joined before the size it took:
                    // the size alone would show it on an output in the group of another. A join
                    // that waited on applies after its batch told of the place.
                    let change = Change::Interactive(ticket.window(), None);
                    if self.join_arrival(ticket, to, configure) && !told.contains(&change) {
                        told.push(change);
                    }
                    applied = true;
                }
                Held::Tell(change) if told.contains(&change) => {}
                Held::Tell(change) => told.push(change),
            }
        }
        Applied { any: applied, told }
    }

    /// Ends what applied batches left to do: if they applied anything, the focus is settled
    /// and the pointer given to what is under it now; a shot whose window they left hidden
    /// fails (`app::screenshot`), and the policy is told what the batches had for it.
    pub(super) fn end_applied(&mut self, Applied { any: applied, told }: Applied) {
        if applied {
            self.windows.settle_focus();
            self.refresh_pointer();
        }
        self.fail_hidden_window_shots();
        for change in told {
            self.tell_policy(change);
        }
    }

    /// Applies `op` now; a place or a window shown or hidden (by a switch of a group too)
    /// tells the window's surfaces
    /// which outputs they are on, a place puts the window's reactive popups again and wins
    /// over a resize that still places the window (or puts a window the user drags out of
    /// its maximize under the pointer: `app::interactive`), and a place on another output
    /// takes the window off a slide of the output it left (CP-M4-3 Q2-3). The switchers'
    /// rounds follow the windows (CP-M4-3 Q3-4, J-1261). What is drawn changes without a
    /// commit.
    fn apply_now(&mut self, mut op: WmOp) {
        // The windows the focus passes on its way to a dialog, whose input an agent holds.
        let mut held = Vec::new();
        if let WmOp::FocusFront(id) = op {
            // Looked at only now, as an op before it may have shown the window. The focus goes,
            // and goes back, only where the user's keys have an effect.
            let front = self.windows.modal_front(id);
            if front != id && self.agent_blocked(front) {
                op = WmOp::Focus(Some(id));
            } else {
                held = self.windows.modal_parents(front);
                held.retain(|&parent| self.agent_blocked(parent));
            }
        }
        let shown_before = match op {
            WmOp::SetMinimized(id, _) => Some(self.windows.shown_at(id).is_some()),
            _ => None,
        };
        let output_before = match op {
            WmOp::Place(id, _) | WmOp::PlaceOn(id, ..) => self.windows.output_of(id),
            _ => None,
        };
        if let Err(e) = self.windows.apply(op) {
            tracing::debug!(%e, "not applying a window operation");
            return;
        }
        for parent in held {
            self.windows.focus_passes_over(parent);
        }
        if let Some((id, _)) = op.placed() {
            self.placed_elsewhere(id);
            if self.windows.output_of(id) != output_before {
                self.fx.detach_slide(id, self.clock.now());
            }
        }
        match op {
            WmOp::Place(id, rect) | WmOp::PlaceOn(id, rect, _) => {
                self.crossfade_placed(id, rect);
                self.reconstrain_popups(id);
                self.show_on_outputs(id);
                self.redraw_scene();
            }
            WmOp::SetHidden(id, _) | WmOp::SetMinimized(id, _) | WmOp::SetGroup(id, _) => {
                self.show_on_outputs(id);
                if let Some(before) = shown_before {
                    self.minimize_animated(id, before);
                }
                // The taskbar that asked for this minimize or restore has had its rectangle.
                self.taskbar_minimize_started(id);
                self.redraw_scene();
            }
            WmOp::ShowGroup(..) | WmOp::ShowGroupOf(_) => {
                let ids: Vec<WindowId> = self.windows.iter().map(|(id, _)| id).collect();
                for id in ids {
                    self.show_on_outputs(id);
                }
                self.redraw_scene();
            }
            WmOp::Raise(_) | WmOp::Lower(_) | WmOp::FocusFront(_) => self.redraw_scene(),
            WmOp::Focus(_) | WmOp::SetMode(..) => {}
        }
        self.switchers_follow_windows();
    }

    /// The window of the drop of `ticket` joins the group the drop brings it into: a snap's,
    /// the group its output showed at the drop (`wm::Arrival::On`; whatever that output shows
    /// now, and wherever the size the window has puts it: the snap's place puts it there),
    /// unless a newer place took the place of the drop's at `to` off the drop's output (the
    /// window stays in its group); back from a maximize, the group the output it lands on shows, at the size its client
    /// took (which the window manager may not have taken yet: a commit's batches apply first;
    /// at a batch's deadline, the size it still has), unless that is the output it left
    /// (`wm::Arrival::Landing`), and so for the place a request gave it
    /// (`wm::Arrival::Placed`). The arrival ends. A window put in another group, moved by the
    /// user or unmapped since, or whose landing a switch of groups ended, stays as it is.
    ///
    /// A window a request sent (`wm::Arrival::Sent`) goes into its new group only where it is
    /// on its new output at the size it has. If the batch's deadline passed before its client
    /// committed `configure`, and the old size still puts it elsewhere, it stays in the group it
    /// was in, and the join alone waits on for that commit. Returns whether a sent window joined.
    fn join_arrival(
        &mut self,
        ticket: ArrivalTicket,
        to: Option<Rect<f64, GlobalLogical>>,
        configure: Option<Serial>,
    ) -> bool {
        let id = ticket.window();
        let Some(arrival) = self.windows.arrival(ticket) else {
            return false;
        };
        let desk = self.windows.desk(id);
        let lands_on = || {
            let record = self.windows.get(id)?;
            let size = self.frame_size(record.window());
            let rect = Rect::new(self.windows.position(id)?, size).ok()?;
            self.windows.output_at(desk, rect)
        };
        let mut sent = false;
        let group = match arrival {
            Arrival::Sent {
                output,
                group,
                from,
            } => {
                let goes = to.is_none_or(|to| self.windows.output_at(desk, to) == Some(output));
                if goes && lands_on() == Some(output) {
                    self.join_sent_group(id, output, group, from);
                    sent = true;
                } else if goes
                    && let Some(serial) = configure
                    && self.committed_before(id, serial)
                {
                    let join = Held::Join(ticket, to, configure);
                    self.txns.hold_until(join, id, serial);
                    return false;
                }
                None
            }
            Arrival::On { output, group } => to
                .is_none_or(|to| self.windows.output_at(desk, to) == Some(output))
                .then_some(group),
            Arrival::Landing { from } | Arrival::Placed { from } => lands_on()
                .filter(|&on| Some(on) != from)
                .map(|on| self.windows.shown_group(on)),
        };
        if let Some(group) = group
            && self.windows.group(id) != group
        {
            self.apply_now(WmOp::SetGroup(id, group));
        }
        self.arrived(ticket);
        sent
    }

    /// Whether window `id` is mapped and its client has yet to commit the configure of `serial`
    /// (or a newer one).
    fn committed_before(&self, id: WindowId, serial: Serial) -> bool {
        self.windows.is_mapped(id)
            && (self.windows.get(id))
                .and_then(|record| record.window().toplevel())
                .is_some_and(|toplevel| committed_configure(toplevel) < Some(serial))
    }

    /// A drop's batch applied: the window's arrival ends, and with it the group may hide the
    /// window (its surfaces leave the outputs, the switchers follow).
    fn arrived(&mut self, ticket: ArrivalTicket) {
        let id = ticket.window();
        let shown_before = self.windows.is_shown(id);
        self.windows.arrived(ticket);
        if self.windows.is_shown(id) != shown_before {
            self.show_on_outputs(id);
            self.redraw_scene();
            self.switchers_follow_windows();
        }
    }

    /// Places window `id` in the middle of `area`, on `desk`, at the size its frame has now (its
    /// top left corner in `area` if it is larger).
    fn center_in(&mut self, id: WindowId, area: Rect<f64, GlobalLogical>, desk: Desk) {
        let Some(size) = self.windows.get(id).map(|r| self.frame_size(r.window())) else {
            return;
        };
        let middle = |start: f64, room: f64, length: f64| start + ((room - length) / 2.0).max(0.0);
        let at = Point::new(
            middle(area.left(), area.width(), size.w()),
            middle(area.top(), area.height(), size.h()),
        );
        if let Ok(rect) = Rect::new(at, size) {
            self.apply_now(self.placed_now(id, rect, desk));
        }
    }

    /// The place of window `id` at `rect` on `desk`, decided when the outputs may have been
    /// others: there if one of the desk's shows the window at the size it has now, else where the
    /// window is, which went along as the outputs changed.
    fn placed_now(&self, id: WindowId, rect: Rect<f64, GlobalLogical>, desk: Desk) -> WmOp {
        let desk = self.outputs.still(desk);
        let window = self.windows.get(id).map(|record| record.window());
        let size = window.map_or(rect.size(), |window| self.frame_size(window));
        let sized = |at, size| Rect::new(at, size).unwrap_or(rect);
        let there = sized(rect.origin(), size);
        let at = match self.windows.position(id) {
            Some(at) if self.within_reach(desk, there) != there => {
                self.within_reach(desk, sized(at, size)).origin()
            }
            _ => rect.origin(),
        };
        WmOp::PlaceOn(id, sized(at, rect.size()), desk)
    }

    /// Asks the client of window `id` for the size inside a frame of `size` if its frame has
    /// another, its next configure's decoration insets are others than those it shows (new
    /// tiled edges), a batch still waits for it, or `batch` asked it for a size already.
    /// Returns the serial of the configure that asks, if one went out (none before the initial
    /// configure).
    fn resize_to(
        &mut self,
        id: WindowId,
        size: Size<f64, GlobalLogical>,
        batch: &Batch,
    ) -> Option<Serial> {
        let record = self.windows.get(id)?;
        let toplevel = record.window().toplevel()?;
        let window = record.window();
        // A place an older batch holds applies once the window commits its configure: this
        // one waits on a configure of its own though the state asked for is the one sent last
        // (batches apply oldest first), so the older place cannot come after it (CXM2-1).
        let behind = self.txns.waits_for(id);
        if !toplevel.is_initial_configure_sent()
            || (same_size(self.frame_size(window), size)
                && self.configured_insets(window) == self.shown_insets(window)
                && !behind
                && !batch.waits_for(id))
        {
            return None;
        }
        let inside = self.client_size(record.window(), size);
        toplevel.with_pending_state(|state| state.size = Some(inside));
        match toplevel.send_pending_configure() {
            None if behind => Some(toplevel.send_configure()),
            sent => sent,
        }
    }

    /// The usable part of `output`.
    fn usable_area(&self, output: OutputId) -> Option<Rect<f64, GlobalLogical>> {
        Some(self.outputs.get(output)?.usable.to_f64())
    }
}

/// Whether two frames are of one size. A rectangle has its size from its edges, which round it
/// at a fractional place ([`Rect::new`]) by far less than the whole px a client is asked for.
pub(super) fn same_size(a: Size<f64, GlobalLogical>, b: Size<f64, GlobalLogical>) -> bool {
    const ROUNDING: f64 = 1e-6;
    (a.w() - b.w()).abs() < ROUNDING && (a.h() - b.h()).abs() < ROUNDING
}

/// The edges `states` tell the window is tiled at.
fn tiled_at(states: &smithay::wayland::shell::xdg::ToplevelStateSet) -> TiledEdges {
    TiledEdges {
        left: states.contains(xdg_toplevel::State::TiledLeft),
        right: states.contains(xdg_toplevel::State::TiledRight),
        top: states.contains(xdg_toplevel::State::TiledTop),
        bottom: states.contains(xdg_toplevel::State::TiledBottom),
    }
}

/// `states` tiled at `edges` alone.
fn tile(states: &mut smithay::wayland::shell::xdg::ToplevelStateSet, edges: TiledEdges) {
    for (state, on) in [
        (xdg_toplevel::State::TiledLeft, edges.left),
        (xdg_toplevel::State::TiledRight, edges.right),
        (xdg_toplevel::State::TiledTop, edges.top),
        (xdg_toplevel::State::TiledBottom, edges.bottom),
    ] {
        if on {
            states.set(state);
        } else {
            states.unset(state);
        }
    }
}

/// The newest configure whose state the client of `toplevel` committed, if any since it mapped.
fn committed_configure(toplevel: &ToplevelSurface) -> Option<Serial> {
    toplevel.with_cached_state(|state| state.last_acked.as_ref().map(|c| c.serial))
}

/// Whether `toplevel` was sent a configure it has not acked yet.
fn awaits_answer(toplevel: &ToplevelSurface) -> bool {
    with_states(toplevel.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .and_then(|data| data.lock().ok())
            .is_some_and(|role| !role.pending_configures().is_empty())
    })
}

#[cfg(all(test, feature = "testkit"))]
mod tests;
#[cfg(all(test, feature = "testkit"))]
mod tiled_tests;
