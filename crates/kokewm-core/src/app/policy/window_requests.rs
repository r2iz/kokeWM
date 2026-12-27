// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokectl asks of a window's place: `toplevel move`, `toplevel resize` and `toplevel
//! send` (ADR-020 decision 15). A taskbar has no such request (`super::toplevel` has those of
//! the states), so there is nothing to ask the policy: the user's command is carried out as the
//! user's own drag is, and the policy is told where the windows went
//! (`WindowChanged{INTERACTIVE}`), from which it may place them again.
//!
//! | What | How |
//! |---|---|
//! | the checks | nothing while the session is locked, for a window the user drags (or sends the family of), to an output that is off while another is on, or, for a move or a resize, for a maximized or fullscreen one |
//! | the place | checked and applied as the policy's own `Place` (`koke_policy::check`: enough of the window stays on an output; a snapped window leaves its snap; a new size waits for the client's commit). A size stays within the client's limits and the outputs' together |
//! | another output | a window that lands on another output than it was on, at the size its client takes, joins the group that output shows, as a drop there does |
//! | a send on its output | the overview's send that is no drop (`State::send_to_group`): the family goes too, keeps its places and is raised, the focus is handed on, and the group is not switched to |
//! | a send to another output | the family goes to the same offset from that output's top left, inside its usable part, each window into the group with its place, however late its client takes the size it has there; the focus of one that is out of sight there goes to the front window left on the output it came from; a snapped window goes at its own size; a maximized or fullscreen one fills that output, and goes back to its own size there |
//! | a window on its way | one that waits for its client's size counts as where that puts it: a request right after another goes on from there |
//! | nothing changes | nobody is told |

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::check::{self, Rejected};
use koke_policy::contract::{self, Command};

use super::bridge::{self, Change, Effect, policy_window};
use crate::app::State;
use crate::app::arrange::Batch;
use crate::input::OutputId;
use crate::wm::groups::GroupId;
use crate::wm::ops::{WindowMode, WmOp};
use crate::wm::{Arrival, WindowId};

/// Why a window is not moved, resized or sent.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum WindowRequestError {
    #[error("the session is locked")]
    Locked,
    #[error("the user is moving or resizing the window")]
    Dragged,
    #[error("the window is maximized: take it out of that first (toplevel maximize WINDOW off)")]
    Maximized,
    #[error("the window is fullscreen: take it out of that first (toplevel fullscreen WINDOW off)")]
    Fullscreen,
    #[error("the window has no place yet")]
    NotPlaced,
    #[error("the window's application has not chosen its size yet: ask again")]
    NotSized,
    #[error("no output is named {0:?}")]
    UnknownOutput(String),
    #[error("output {0:?} is off: turn it on first (output NAME power on)")]
    OutputOff(String),
    #[error("the policy declared no workspace {0}")]
    UnknownWorkspace(u32),
    #[error("the monitor of workspace {0} is away")]
    MonitorAway(u32),
    #[error("workspace {workspace} is another output's than {output:?}")]
    NotForOutput { workspace: u32, output: String },
    #[error("a window at its size would not be on output {0:?}: resize it first")]
    TooLarge(String),
    #[error("the send names neither a workspace nor an output")]
    Nowhere,
    #[error(transparent)]
    Place(#[from] Rejected),
}

/// Where a send takes a window.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Destination {
    output: OutputId,
    /// `None`: the output shows no group (the policy declared none).
    group: Option<GroupId>,
}

impl State {
    /// Puts the top left of window `id`'s frame at `at`, counted from the top left of the
    /// output named `on` if given (the module's table). A virtual output takes it only named,
    /// and as long as the window is on it there.
    pub(crate) fn move_window(
        &mut self,
        id: WindowId,
        at: (f64, f64),
        on: Option<&str>,
    ) -> Result<(), WindowRequestError> {
        let frame = self.placeable_frame(id)?;
        let on = on.map(|name| self.output_and_area(name)).transpose()?;
        let from = on.map_or(Point::new(0.0, 0.0), |(_, area)| area.origin());
        let at = Point::new(from.x() + at.0, from.y() + at.1);
        self.place_on_request(id, at, frame.size(), on.map(|(output, _)| output))?;
        self.restored_window_dropped(id);
        self.poll_policy();
        Ok(())
    }

    /// Gives window `id`'s frame the size nearest `size` that its client allows, its top left
    /// where it is (the module's table).
    pub(crate) fn resize_window(
        &mut self,
        id: WindowId,
        size: (f64, f64),
    ) -> Result<(), WindowRequestError> {
        let frame = self.placeable_frame(id)?;
        let size = Size::new(size.0, size.1)
            .ok()
            .filter(|size| !size.is_empty())
            .ok_or(Rejected::EmptySize)?;
        let size = (self.desktop_size())
            .and_then(|all| Size::new(size.w().min(all.w()), size.h().min(all.h())).ok())
            .unwrap_or(size);
        let size = self
            .frame_limits(id)
            .map_or(size, |limits| limits.nearest(size));
        self.place_on_request(id, frame.origin(), size, None)?;
        self.poll_policy();
        Ok(())
    }

    /// Sends window `id`, with its family, into group `workspace` (without one, the group its
    /// new output shows) on the output named `on` (without one, the group's own, or the window's
    /// for a group any output may show): the module's table.
    pub(crate) fn send_window(
        &mut self,
        id: WindowId,
        workspace: Option<GroupId>,
        on: Option<&str>,
    ) -> Result<(), WindowRequestError> {
        if self.session_locked() {
            return Err(WindowRequestError::Locked);
        }
        let here = self.going_output(id).ok_or(WindowRequestError::NotPlaced)?;
        let to = self.send_destination(here, workspace, on)?;
        let mut on_here = self.windows.world().stack;
        on_here.retain(|&w| self.going_output(w) == Some(here));
        let family = self.sent_with(id, &on_here);
        if (self.interactive.window()).is_some_and(|dragged| family.contains(&dragged)) {
            return Err(WindowRequestError::Dragged);
        }
        // The overview's send is of windows on the output, whether or not they wait for a new
        // size there; not of one on its way into a workspace, which this send replaces.
        let there = |&w: &WindowId| {
            let arriving = self.windows.arriving(w);
            self.windows.output_of(w) == Some(here)
                && matches!(arriving, None | Some(Arrival::Placed { .. }))
        };
        if to.output != here || !family.iter().all(there) {
            self.send_to_output(&family, here, to)?;
        } else if let Some(group) = to.group {
            self.send_to_group(&family, here, group, |id| Change::Interactive(id, None));
        }
        for &id in &family {
            self.restored_window_dropped(id);
        }
        self.poll_policy();
        Ok(())
    }

    /// The frame of window `id` a move or a resize starts from: where a batch that waits for
    /// its client's size puts it, else where it is.
    fn placeable_frame(
        &self,
        id: WindowId,
    ) -> Result<Rect<f64, GlobalLogical>, WindowRequestError> {
        if self.session_locked() {
            return Err(WindowRequestError::Locked);
        }
        if self.interactive.window() == Some(id) {
            return Err(WindowRequestError::Dragged);
        }
        match self.windows.mode(id) {
            Some(WindowMode::Maximized) => Err(WindowRequestError::Maximized),
            Some(WindowMode::Fullscreen) => Err(WindowRequestError::Fullscreen),
            Some(WindowMode::Normal) | None if self.awaits_own_size(id) => {
                Err(WindowRequestError::NotSized)
            }
            Some(WindowMode::Normal) | None => {
                self.going_frame(id).ok_or(WindowRequestError::NotPlaced)
            }
        }
    }

    /// The output window `id` is on, or goes to with the size it waits for: the one whose
    /// group hides it (`wm::Windows::output_of`).
    pub(in crate::app) fn going_output(&self, id: WindowId) -> Option<OutputId> {
        (self.windows).output_at(self.desk_bound_for(id), self.going_frame(id)?)
    }

    /// Places window `id`'s frame of `size` at `at` as the policy's `Place` would of one on
    /// output `on` (`None`: the one it goes to), into the group the output it lands on shows if
    /// that is another one, and tells the policy.
    fn place_on_request(
        &mut self,
        id: WindowId,
        at: Point<f64, GlobalLogical>,
        size: Size<f64, GlobalLogical>,
        on: Option<OutputId>,
    ) -> Result<(), WindowRequestError> {
        let mut world = self.policy_world();
        let going = self.desk_bound_for(id);
        let now = on.map_or(going, |on| self.outputs.desk_of(on));
        let from = on.or_else(|| self.going_output(id));
        if let Some(window) = (world.windows.iter_mut()).find(|w| w.id == policy_window(id)) {
            window.output = from.map(bridge::policy_output);
        }
        let place = check::command(
            Command::Place {
                id: policy_window(id),
                rect: contract::Rect {
                    x: at.x(),
                    y: at.y(),
                    width: size.w(),
                    height: size.h(),
                },
                transition: None,
            },
            &world,
        )?;
        let mut effects = bridge::effects(place, self.policy.declarations.effects())
            .map_err(|_| Rejected::NotFinite)?;
        let mut to = None;
        for effect in &mut effects {
            if let Effect::Wm(op) = effect
                && let WmOp::Place(id, rect) = *op
            {
                let (rect, desk) = self.placed_by_coordinates(rect, now);
                *op = WmOp::PlaceOn(id, rect, desk);
                to = Some((rect, desk));
            }
        }
        if to.map(|(rect, _)| rect) == self.going_frame(id)
            && to.is_none_or(|(_, desk)| desk == going)
        {
            return Ok(());
        }
        let here = self.windows.output_of(id);
        // One on its way joins as that says: the place takes its arrival along.
        let joins = match self.windows.arriving(id) {
            Some(Arrival::Landing { .. } | Arrival::Placed { .. }) => false,
            Some(Arrival::On { output, .. } | Arrival::Sent { output, .. }) => {
                to.and_then(|(to, desk)| self.windows.output_at(desk, to)) != Some(output)
            }
            None => true,
        };
        self.request_batch(|state, batch| {
            if let Some((to, _)) = to {
                state.windows.redirect_going_back(id, to);
            }
            for effect in effects {
                state.batch_effect(effect, batch);
            }
            if let Some((to, _)) = to {
                state.recall_size(id, to.size());
            }
            if joins && let Some(ticket) = state.windows.expect_placed(id, here) {
                batch.join(ticket, None);
            }
            batch.tell_once(Change::Interactive(id, None));
        });
        Ok(())
    }

    /// Applies what `fill` puts in a batch of its own, with the one look at what is under the
    /// pointer and the one tell of the focus a policy's batch has (`State::apply_batch`).
    fn request_batch(&mut self, fill: impl FnOnce(&mut Self, &mut Batch)) {
        let before = self.windows.focus();
        self.one_hover_look(|state| {
            let mut batch = Batch::default();
            fill(state, &mut batch);
            state.commit_batch(batch);
        });
        self.tell_focus_change(before);
    }

    /// The output named `name`, and its logical rectangle.
    fn output_and_area(
        &self,
        name: &str,
    ) -> Result<(OutputId, Rect<f64, GlobalLogical>), WindowRequestError> {
        let output = self.output_with_connector(name)?;
        self.output_frame(output)
            .map(|frame| (output, frame.logical_rect().to_f64()))
            .ok_or_else(|| WindowRequestError::UnknownOutput(name.to_owned()))
    }

    /// The size of the outputs together, gaps between them too.
    fn desktop_size(&self) -> Option<Size<f64, GlobalLogical>> {
        (self.outputs.monitors())
            .map(|(_, entry)| entry.frame.logical_rect().to_f64())
            .reduce(|all, next| {
                let (left, top) = (all.left().min(next.left()), all.top().min(next.top()));
                let (right, bottom) = (
                    all.right().max(next.right()),
                    all.bottom().max(next.bottom()),
                );
                Rect::from_edges(left, top, right, bottom).unwrap_or(all)
            })
            .map(|all| all.size())
    }

    fn output_with_connector(&self, name: &str) -> Result<OutputId, WindowRequestError> {
        self.outputs
            .iter()
            .find(|(_, entry)| entry.identity.connector == name)
            .map(|(id, _)| id)
            .ok_or_else(|| WindowRequestError::UnknownOutput(name.to_owned()))
            .and_then(|id| self.lit(id))
    }

    /// Output `id`, unless it is off while another is on: a window there is out of reach
    /// (`koke_policy::check` puts none there either).
    fn lit(&self, id: OutputId) -> Result<OutputId, WindowRequestError> {
        let off = (self.outputs.get(id)).is_some_and(|entry| !entry.powered);
        if off && self.outputs.monitors().any(|(_, entry)| entry.powered) {
            return Err(WindowRequestError::OutputOff(self.connector_of(id)));
        }
        Ok(id)
    }

    /// Where a send of a window on output `here` into `workspace` on the output named `on`
    /// takes it ([`Self::send_window`]).
    fn send_destination(
        &self,
        here: OutputId,
        workspace: Option<GroupId>,
        on: Option<&str>,
    ) -> Result<Destination, WindowRequestError> {
        let named = on
            .map(|name| self.output_with_connector(name))
            .transpose()?;
        let Some(group) = workspace else {
            let output = named.ok_or(WindowRequestError::Nowhere)?;
            let group = self.windows.shown_group(output);
            return Ok(Destination { output, group });
        };
        let of_a_monitor = (self.windows.declared_groups().iter())
            .find(|spec| spec.id == group)
            .ok_or(WindowRequestError::UnknownWorkspace(group.0))?
            .head
            .is_some();
        let own = (self.workspace_list().into_iter())
            .find(|w| w.id == group)
            .and_then(|w| w.group);
        if of_a_monitor && own.is_none() {
            return Err(WindowRequestError::MonitorAway(group.0));
        }
        let output = match named.or(own) {
            Some(output) if output != here => self.lit(output)?,
            output => output.unwrap_or(here),
        };
        if !self.windows.may_show(output, group) {
            return Err(WindowRequestError::NotForOutput {
                workspace: group.0,
                output: self.connector_of(output),
            });
        }
        Ok(Destination {
            output,
            group: Some(group),
        })
    }

    fn connector_of(&self, output: OutputId) -> String {
        self.outputs
            .get(output)
            .map(|entry| entry.identity.connector.clone())
            .unwrap_or_default()
    }

    /// Takes the windows `family` (front to back) from output `from` to `to`, another one (or
    /// the one they are on their way to): the module's table. Nothing moves if one of them
    /// would not be on that output.
    fn send_to_output(
        &mut self,
        family: &[WindowId],
        from: OutputId,
        to: Destination,
    ) -> Result<(), WindowRequestError> {
        let crossing = self
            .crossing(from, to.output)
            .ok_or_else(|| WindowRequestError::UnknownOutput(self.connector_of(to.output)))?;
        let desk = self.outputs.desk_of(to.output);
        let mut goes = Vec::new();
        for &id in family {
            // One still on its way shows where the send before this one found it.
            let left = match self.windows.arriving(id) {
                Some(Arrival::Sent { from, .. }) => from,
                _ => self.windows.output_of(id),
            };
            goes.push((id, self.sent_place(id, &crossing, to.output)?, left));
        }
        self.request_batch(|state, batch| {
            for &(id, place, left) in &goes {
                match place {
                    SentPlace::At(there) => {
                        state.windows.redirect_going_back(id, there);
                        let place = WmOp::PlaceOn(id, there, desk);
                        if crossing.stays {
                            // Where it goes already, in a snap too: the place ends none.
                            state.batch_op(place, batch);
                        } else {
                            state.batch_effect(Effect::Wm(place), batch);
                        }
                    }
                    SentPlace::Fills(mode, back) => {
                        if let Some(back) = back {
                            state.windows.forget_restore(id);
                            state.windows.remember_restore(id, back);
                        }
                        state.set_mode_on(id, mode, Some(to.output), batch);
                    }
                }
                state.join_sent(id, to.output, to.group, left, batch);
            }
            for &(id, ..) in goes.iter().rev() {
                state.batch_op(WmOp::Raise(id), batch);
            }
            for &(id, ..) in &goes {
                batch.tell_once(Change::Interactive(id, None));
            }
        });
        Ok(())
    }

    /// What `crossing` makes of window `id`'s place, on output `to`.
    fn sent_place(
        &self,
        id: WindowId,
        crossing: &Crossing,
        to: OutputId,
    ) -> Result<SentPlace, WindowRequestError> {
        match self.windows.mode(id) {
            Some(mode @ (WindowMode::Maximized | WindowMode::Fullscreen)) => {
                let back = self.windows.restore(id).map(|own| crossing.back(own));
                Ok(SentPlace::Fills(mode, back))
            }
            Some(WindowMode::Normal) | None if self.awaits_own_size(id) => {
                Err(WindowRequestError::NotSized)
            }
            Some(WindowMode::Normal) | None => {
                let frame = self.going_frame(id).ok_or(WindowRequestError::NotPlaced)?;
                let leaves_snap = self.windows.is_snapped(id) && !crossing.stays;
                let own = (self.windows.restore(id))
                    .filter(|own| leaves_snap && !own.size().is_empty())
                    .map_or(frame.size(), |own| own.size());
                let there = crossing.place(Rect::new(frame.origin(), own).unwrap_or(frame));
                let desk = self.outputs.desk_of(to);
                if self.windows.output_at(desk, there) != Some(to) {
                    return Err(WindowRequestError::TooLarge(self.connector_of(to)));
                }
                Ok(SentPlace::At(there))
            }
        }
    }

    fn crossing(&self, from: OutputId, to: OutputId) -> Option<Crossing> {
        let top_left = |id| Some(self.output_frame(id)?.logical_rect().to_f64().origin());
        Some(Crossing {
            from: top_left(from)?,
            to: top_left(to)?,
            usable: self.outputs.get(to)?.usable.to_f64(),
            stays: from == to,
        })
    }
}

/// Where a send puts a window on another output.
#[derive(Copy, Clone, Debug, PartialEq)]
enum SentPlace {
    At(Rect<f64, GlobalLogical>),
    /// It fills the output in its mode, and goes back to the place from there if it has one of
    /// its own.
    Fills(WindowMode, Option<Rect<f64, GlobalLogical>>),
}

/// The way of a send between two outputs: the same offset from the top left of `to` as from
/// that of `from`, inside the `usable` part of the new one. A send that `stays` on the output
/// keeps every place.
#[derive(Copy, Clone, Debug)]
struct Crossing {
    from: Point<f64, GlobalLogical>,
    to: Point<f64, GlobalLogical>,
    usable: Rect<f64, GlobalLogical>,
    stays: bool,
}

impl Crossing {
    fn place(&self, frame: Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
        if self.stays {
            return frame;
        }
        let at = Point::new(
            frame.left() - self.from.x() + self.to.x(),
            frame.top() - self.from.y() + self.to.y(),
        );
        Rect::new(at, frame.size()).map_or(frame, |there| there.kept_inside(&self.usable))
    }

    /// The place there a maximized or fullscreen window goes back to instead of `own`: no
    /// larger than the usable part, so that it is on that output. One that started so has no
    /// size: it goes to the top left quarter, where a size its client chooses has room.
    fn back(&self, own: Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
        if self.stays {
            return own;
        }
        let area = self.usable.size();
        let sized = |w: f64, h: f64| {
            let size = Size::new(w, h).unwrap_or(area);
            self.place(Rect::new(own.origin(), size).unwrap_or(own))
        };
        if own.size().is_empty() {
            let quarter = sized(area.w() / 2.0, area.h() / 2.0);
            return Rect::new(quarter.origin(), own.size()).unwrap_or(own);
        }
        sized(own.width().min(area.w()), own.height().min(area.h()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rectangle")
    }

    /// From an output at (100, 0) to one at (2000, 500), 1000x700 with a bar of 40 at its top.
    fn crossing(stays: bool) -> Crossing {
        Crossing {
            from: Point::new(100.0, 0.0),
            to: Point::new(2000.0, 500.0),
            usable: rect(2000.0, 540.0, 1000.0, 660.0),
            stays,
        }
    }

    #[test]
    fn a_frame_keeps_its_offset_inside_the_usable_part() {
        let place = |frame| crossing(false).place(frame);
        let there = place(rect(150.0, 90.0, 400.0, 300.0));
        assert_eq!(there, rect(2050.0, 590.0, 400.0, 300.0));
        let there = place(rect(1500.0, 0.0, 400.0, 300.0));
        assert_eq!(there, rect(2600.0, 540.0, 400.0, 300.0));
        // One too large starts at its top left, at the size it has.
        let there = place(rect(150.0, 90.0, 1500.0, 300.0));
        assert_eq!(there, rect(2000.0, 590.0, 1500.0, 300.0));
        let frame = rect(1500.0, 0.0, 400.0, 300.0);
        assert_eq!(crossing(true).place(frame), frame);
    }

    #[test]
    fn what_a_window_goes_back_to_has_room_on_the_other_output() {
        let back = |own| crossing(false).back(own);
        let small = back(rect(150.0, 90.0, 400.0, 300.0));
        assert_eq!(small, rect(2050.0, 590.0, 400.0, 300.0));
        let large = back(rect(150.0, 90.0, 1500.0, 300.0));
        assert_eq!(large, rect(2000.0, 590.0, 1000.0, 300.0));
        // One without a size keeps none.
        let none = back(rect(1500.0, 650.0, 0.0, 0.0));
        assert_eq!(none, rect(2500.0, 870.0, 0.0, 0.0));
        let own = rect(1500.0, 0.0, 4000.0, 300.0);
        assert_eq!(crossing(true).back(own), own);
    }
}
