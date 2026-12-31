// SPDX-License-Identifier: GPL-3.0-or-later
//! A send of a window into a group of the open mode's output's grid (m8-plan 3.3,
//! m8-stage5-freeze 1.2; J-8413): kokeWM applies it by its fixed rules, asks the policy
//! nothing, and tells it as `WindowChanged{INTERACTIVE}` with the mode
//! ([`Change::OverviewSent`]).
//!
//! | Step | Rule |
//! |---|---|
//! | the window | the lifted one (a drop's), the topmost shown one under the pointer in a GROUP view (as `show_under_pointer` finds it in its tile: a click's, the one under its press on the GROUP views, whatever node the click is on, judged no more at the release; one drawn flying to its tile is under no pointer until a frame drew it landed), or the chosen item |
//! | the group | the GROUP view's item under the pointer (where a drop lets go), the chosen item, the grid's cell of a number (row by row, holes counted), or the cell next to the window's own group's that way (on past holes); the grid is the output's, as a group grid's mode shows it |
//! | again, just before | the window is mapped, still on the mode's output, and the group in its grid: else nothing is sent, and one DEBUG line says the window's id and why (no title, no app_id) |
//! | the family | the window's parent and their transient children (`facts.parent`) on the same output go too (the user's Q11, recommendation (a): J-8450) |
//! | the place | a drop of a window at its own size (neither maximized nor fullscreen nor snapped) keeps the point the press held it by at the release's point mapped back through the group's tile, inside the output, and its family moves by as much; any other send keeps every place (the user's Q9, recommendation (a): J-8440). A place that would put a window on another output (one wider than its output, at the output's top left; or one whose size the batches hold a place for, at that size) is not taken: the window keeps its place and changes its group alone, and so does the family of the window held (the user's Q1 of M8 R, (a)) |
//! | applied | at once, as one reassignment no transition animates (no minimize or restore: J-8449), each window whose group changes taken off a switch's slide under way, and a place (where the window is, too) over the places batches hold for the window's new size, which go there at the sizes they hold, as does where the window goes back to from its mode; a window whose group and place do not change is not told, and a send that changes nothing tells nothing (J-8444); what changed is raised, the family's order kept |
//! | the focus | a focused window sent into a group its output does not show leaves the focus to that output's front shown window, else to none, before the policy is told of the send; with `follow`, it takes the focus back once the policy let its output show that group (the user's Q10, recommendation (a): J-8448; the focus is never on a window that does not show) |
//! | follow | the group is then asked for and shown as `show_group` does, and the mode closes; a mode of windows holds the input for the answer, as for its choice of a window, and gives the keyboard back after the switch (M8 R2 F1-2) |
//! | the flights | while the mode stays open, each window that went flies from where it was drawn to its new tile (`super::carry`) |
//!
//! A window stays on its output and keeps its home (J-8096): a group's change and a place on
//! the same output keep it.

use koke_geom::{GlobalLogical, OutputPhysical, Point, Rect, Size};
use koke_time::Clock as _;

use super::super::Choice;
use super::super::declared::choice::{Move, Place, moved, numbered};
use super::super::declared::mode::{ItemId, Send, SendTo, SendWindow, View};
use super::super::declared::rules::{Shows, under_pointer};
use super::super::declared::scene::Hit;
use super::ActedBy;
use crate::app::State;
use crate::app::overview_draw::hits::on_output;
use crate::app::policy::bridge::{Change, Effect, window};
use crate::input::OutputId;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;
use crate::wm::ops::{WindowMode, WmOp};

/// Why a send resolved was not sent (the DEBUG line's reason).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum NotSent {
    WindowWent,
    OtherOutput,
    GroupNotInGrid,
}

impl NotSent {
    fn reason(self) -> &'static str {
        match self {
            Self::WindowWent => "the window went",
            Self::OtherOutput => "the window is on another output than the mode's",
            Self::GroupNotInGrid => "the group is not in the output's grid",
        }
    }
}

/// The sends of the session, as `kokectl effects status` tells them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SendCounts {
    /// Sends that changed a window's group or place.
    pub(crate) sent: u64,
    /// Sends the check just before found the window gone, on another output, or the group
    /// out of the grid.
    pub(crate) not_sent: u64,
}

/// Where a window of `size` goes when the press held it `grab` logical px from its top left
/// and lets go at `at`: that point stays under `at`, the window inside `output` (its top left
/// one, when it is larger).
pub(crate) fn placed(
    grab: (f64, f64),
    at: Point<f64, GlobalLogical>,
    size: Size<f64, GlobalLogical>,
    output: Rect<f64, GlobalLogical>,
) -> Point<f64, GlobalLogical> {
    let inside =
        |start: f64, length: f64, from: f64, room: f64| start.min(from + room - length).max(from);
    Point::new(
        inside(at.x() - grab.0, size.w(), output.left(), output.width()),
        inside(at.y() - grab.1, size.h(), output.top(), output.height()),
    )
}

/// Where a send that moves a window at `rect` by `by` puts it: inside `area` (its top left when
/// it is larger), where it is included; or nowhere, where `stays` (on the mode's output) refuses
/// that place, which the window does not take (the module's table).
pub(crate) fn sent_place(
    rect: Rect<f64, GlobalLogical>,
    by: (f64, f64),
    area: Rect<f64, GlobalLogical>,
    stays: impl Fn(Rect<f64, GlobalLogical>) -> bool,
) -> Option<Rect<f64, GlobalLogical>> {
    let at = Point::new(rect.left() + by.0, rect.top() + by.1);
    let at = placed((0.0, 0.0), at, rect.size(), area);
    Rect::new(at, rect.size()).ok().filter(|next| stays(*next))
}

/// `of`'s family among `windows` (front to back): the window at the end of its parents
/// (`parent`), and every one whose parents lead there, in `windows`' order.
pub(crate) fn family(
    of: WindowId,
    windows: &[WindowId],
    parent: impl Fn(WindowId) -> Option<WindowId>,
) -> Vec<WindowId> {
    let bound = windows.len() + 1;
    let root = |id: WindowId| {
        std::iter::successors(Some(id), |&w| parent(w))
            .take(bound)
            .last()
            .unwrap_or(id)
    };
    let head = root(of);
    let mut family: Vec<WindowId> = (windows.iter().copied())
        .filter(|&w| root(w) == head)
        .collect();
    if !family.contains(&of) {
        family.push(of);
    }
    family
}

/// A send with `follow` of the focused window: once its output shows the group it went into,
/// the window takes the focus back (the user's Q10, recommendation (a): J-8448).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Followed {
    output: OutputId,
    group: GroupId,
    window: WindowId,
}

/// Whether a send places a window of `mode` (`snapped` by a move's drop): a drop's of a window
/// at its own size alone (the module's table).
pub(crate) fn places(dropped: bool, mode: WindowMode, snapped: bool) -> bool {
    dropped && mode == WindowMode::Normal && !snapped
}

/// A window of the send and where it goes: into the send's group or not, and the place the send
/// gives it, if any (where it is, too).
#[derive(Copy, Clone, Debug)]
struct Goes {
    id: WindowId,
    group: bool,
    place: Option<Rect<f64, GlobalLogical>>,
}

impl State {
    /// The open mode's send `send`, carried out `by` a key, a click or a drop: the module's
    /// table.
    pub(super) fn declared_send(&mut self, send: Send, by: ActedBy) {
        let Some(open) = &self.overview.declared else {
            return;
        };
        let (mode, output) = (open.id, open.output);
        let chosen = open.chosen();
        let Some((groups, places)) = self.grid_of(output) else {
            return;
        };
        let pointer = self.pointer_location();
        let under = self.declared_group_at(output, pointer);
        let lift = match by {
            ActedBy::Drop(lift) => Some(lift),
            ActedBy::Key | ActedBy::Click(_) => None,
        };
        let id = match (send.window, by) {
            (SendWindow::Dragged, ActedBy::Drop(lift)) => Some(lift.window),
            (SendWindow::Dragged, _) => None,
            (SendWindow::UnderPointer, ActedBy::Click(pressed)) => pressed,
            (SendWindow::UnderPointer, _) => self.declared_window_at(output, pointer),
            (SendWindow::Chosen, _) => match chosen {
                Some(ItemId::Window(w)) => Some(window(w)),
                _ => None,
            },
        };
        let Some(id) = id else {
            tracing::debug!("an overview send with no window under it: nothing sent");
            return;
        };
        let from = self.windows.group(id);
        let to = match send.to {
            SendTo::UnderPointer => under.map(|(group, _)| group),
            SendTo::Chosen => match chosen {
                Some(ItemId::Group(g)) => Some(g),
                _ => None,
            },
            SendTo::Number(n) => numbered(&places, n).map(|at| groups[at]),
            SendTo::Direction(direction) => (from
                .and_then(|g| groups.iter().position(|&x| x == g)))
            .and_then(|at| moved(at, Move::Direction(direction), &places))
            .map(|at| groups[at]),
        };
        let Some(to) = to else {
            tracing::debug!(window = ?id, "an overview send with no group to go to: nothing sent");
            return;
        };
        if let Err(why) = self.send_checked(id, output, to, &groups) {
            self.overview.sends.not_sent = self.overview.sends.not_sent.saturating_add(1);
            tracing::debug!(window = ?id, reason = why.reason(), "an overview send not sent");
            return;
        }
        let drop_at = (lift.zip(under)).and_then(|(lift, (group, hit))| {
            (group == to)
                .then(|| self.output_point(output, hit.at))
                .flatten()
                .map(|at| (lift.grab, at))
        });
        let goes = self.send_goes(id, output, to, drop_at);
        // Where the others that go are drawn before they go: they fly from there (a drop's
        // window flies from its release: `pointer`).
        let departures: Vec<_> = (goes.iter())
            .filter(|g| lift.is_none_or(|lift| lift.window != g.id))
            .filter_map(|g| Some((g.id, self.declared_drawn_at(g.id)?)))
            .collect();
        if !goes.is_empty() {
            let told = |id| Change::OverviewSent(id, mode);
            self.send_applied(&goes, to, output, told, send.follow);
            self.overview.sends.sent = self.overview.sends.sent.saturating_add(1);
        }
        for (window, (template, from)) in departures {
            self.declared_flies(window, template, from, [0.0; 2]);
        }
        if send.follow {
            self.declared_ask(Choice::Group { output, group: to });
        }
    }

    /// Sends windows `family` ([`Self::sent_with`]) into `to` on their own output `output`, as
    /// a mode's send that is no drop does (the module's table: every place kept, raised, the
    /// focus handed on, the group not switched to), and tells the policy `told` of each window
    /// whose group changed: kokectl's `toplevel send` (`app::policy::window_requests`), which
    /// checked that `output` may show `to`.
    pub(in crate::app) fn send_to_group(
        &mut self,
        family: &[WindowId],
        output: OutputId,
        to: GroupId,
        told: impl Fn(WindowId) -> Change,
    ) {
        let goes: Vec<_> = (family.iter())
            .filter(|&&id| self.windows.group(id) != Some(to))
            .map(|&id| Goes {
                id,
                group: true,
                place: None,
            })
            .collect();
        if !goes.is_empty() {
            self.send_applied(&goes, to, output, told, false);
        }
    }

    /// The windows of `on` (an output's, front to back) that go with window `id` when it is
    /// sent, itself among them: its family there (the module's table).
    pub(in crate::app) fn sent_with(&self, id: WindowId, on: &[WindowId]) -> Vec<WindowId> {
        family(id, on, |w| {
            self.windows.parent(w).filter(|p| on.contains(p))
        })
    }

    /// The check just before a send of window `id` into `to` from the mode open on `output`
    /// (the module's table).
    fn send_checked(
        &self,
        id: WindowId,
        output: OutputId,
        to: GroupId,
        grid: &[GroupId],
    ) -> Result<(), NotSent> {
        if !self.windows.is_mapped(id) {
            return Err(NotSent::WindowWent);
        }
        if self.windows.output_of(id) != Some(output) {
            return Err(NotSent::OtherOutput);
        }
        if !grid.contains(&to) {
            return Err(NotSent::GroupNotInGrid);
        }
        Ok(())
    }

    /// The windows a send of `id` into `to` on `output` changes, front to back, and where each
    /// goes: its family, each into `to`, and placed by as much as `drop_at` (the press's hold
    /// and the release's point) places `id` (the module's table).
    fn send_goes(
        &self,
        id: WindowId,
        output: OutputId,
        to: GroupId,
        drop_at: Option<((f64, f64), Point<f64, GlobalLogical>)>,
    ) -> Vec<Goes> {
        let members = self.sent_with(id, &self.windows.on_output(output));
        let area = self
            .output_frame(output)
            .map(|frame| frame.logical_rect().to_f64());
        let placeable = |w: WindowId| {
            places(
                drop_at.is_some(),
                self.windows.mode(w).unwrap_or(WindowMode::Normal),
                self.windows.is_snapped(w),
            )
        };
        // A place stays on the mode's output at the window's size, and at the size of the place
        // the batches hold for it (the size it is about to take).
        let desk = self.outputs.desk_of(output);
        let on_its_output = |rect| self.windows.output_at(desk, rect) == Some(output);
        let stays = |w: WindowId, next: Rect<f64, GlobalLogical>| {
            on_its_output(next)
                && (self.held_place(w)).is_none_or(|held| {
                    Rect::new(next.origin(), held.size()).is_ok_and(on_its_output)
                })
        };
        let by = match (drop_at, area, self.windows.rect(id)) {
            (Some((grab, at)), Some(area), Some(rect)) if placeable(id) => {
                let to = placed(grab, at, rect.size(), area);
                (Rect::new(to, rect.size()).ok())
                    .filter(|next| stays(id, *next))
                    .map(|_| (to.x() - rect.left(), to.y() - rect.top()))
            }
            _ => None,
        };
        (members.into_iter())
            .filter_map(|w| {
                let rect = self.windows.rect(w);
                let place = match (by, area, rect) {
                    (Some(by), Some(area), Some(rect)) if placeable(w) => {
                        sent_place(rect, by, area, |next| stays(w, next))
                    }
                    _ => None,
                };
                let group = self.windows.group(w) != Some(to);
                let moves = place.is_some_and(|place| Some(place) != rect);
                (group || moves).then_some(Goes {
                    id: w,
                    group,
                    place,
                })
            })
            .collect()
    }

    /// Applies `goes` (front to back) into `to` as one reassignment, raises them in their order,
    /// settles the focus, then tells the policy `told` of each window (the module's table).
    fn send_applied(
        &mut self,
        goes: &[Goes],
        to: GroupId,
        output: OutputId,
        told: impl Fn(WindowId) -> Change,
        follow: bool,
    ) {
        let before = self.windows.focus();
        let now = self.clock.now();
        for g in goes.iter().filter(|g| g.group) {
            self.fx.detach_slide(g.id, now);
        }
        let desk = self.outputs.desk_of(output);
        let mut ops = Vec::new();
        for g in goes {
            if g.group {
                ops.push(WmOp::SetGroup(g.id, Some(to)));
            }
            if let Some(rect) = g.place {
                ops.push(WmOp::PlaceOn(g.id, rect, desk));
            }
        }
        ops.extend(goes.iter().rev().map(|g| WmOp::Raise(g.id)));
        self.reassign(ops);
        let held = before.filter(|&f| goes.iter().any(|g| g.id == f && g.group));
        let shown = self.windows.shown_group(output);
        if let Some(window) = held
            && shown != Some(to)
        {
            let front = shown
                .and_then(|group| self.windows.shown_with(output, group).first().copied())
                .map(|(w, _)| w);
            self.apply_effect(Effect::Wm(WmOp::Focus(front)));
            self.overview.followed = follow.then_some(Followed {
                output,
                group: to,
                window,
            });
        }
        self.tell_focus_change(before);
        for g in goes {
            self.tell_policy(told(g.id));
        }
    }

    /// The policy answered whether `output` may show `group` (`allowed`): a window a send with
    /// `follow` took from the focus takes it back once its group shows (the module's table).
    /// Once only: the first call for the follow takes it (an allowed switch calls it before
    /// the mode gives the keyboard back, `app::policy`, then again with the cube's answer).
    pub(in crate::app) fn declared_follow_answered(
        &mut self,
        output: OutputId,
        group: GroupId,
        allowed: bool,
    ) {
        let Some(followed) = self.overview.followed.filter(|f| f.output == output) else {
            return;
        };
        self.overview.followed = None;
        let shows = self.windows.shown_group(output) == Some(group)
            && self.windows.is_shown(followed.window);
        if allowed && followed.group == group && shows {
            let before = self.windows.focus();
            self.apply_effect(Effect::Wm(WmOp::Focus(Some(followed.window))));
            self.tell_focus_change(before);
        }
    }

    /// The grid of groups of `output` as a group grid's mode shows it: its groups and their
    /// cells.
    fn grid_of(&self, output: OutputId) -> Option<(Vec<GroupId>, Vec<Place>)> {
        let (items, places) = self.group_grid_items(output)?;
        let groups = (items.iter())
            .filter_map(|item| match item {
                ItemId::Group(g) => Some(*g),
                ItemId::Window(_) => None,
            })
            .collect::<Vec<_>>();
        (groups.len() == places.len()).then_some((groups, places))
    }

    /// The nearest GROUP view's group at `at` in the frame drawn last of the mode open on
    /// `output`, with the hit: past the other nodes in front, which draw no group.
    fn declared_group_at(
        &self,
        output: OutputId,
        at: Point<f64, GlobalLogical>,
    ) -> Option<(GroupId, Hit)> {
        let frame = self.output_frame(output)?;
        let p = on_output(at, &frame)?;
        let hit = (self.declared_hits(output)?.frame()).hit_where(p, |node| {
            node.view == View::Group && matches!(node.item, Some((_, ItemId::Group(_))))
        })?;
        match hit.item {
            Some((_, ItemId::Group(group))) => Some((group, hit)),
            _ => None,
        }
    }

    /// The topmost shown window at `at` in a GROUP view of the mode open on `output` (as
    /// `show_under_pointer` finds it in its tile).
    pub(super) fn declared_window_at(
        &self,
        output: OutputId,
        at: Point<f64, GlobalLogical>,
    ) -> Option<WindowId> {
        let (group, hit) = self.declared_group_at(output, at)?;
        match under_pointer(&hit, self.group_windows_on(output, group)) {
            Shows::Window(w) => Some(w),
            Shows::Item => None,
        }
    }

    /// Output `output`'s physical point `at` (from its top left) as a global logical point.
    pub(super) fn output_point(
        &self,
        output: OutputId,
        at: Point<f64, OutputPhysical>,
    ) -> Option<Point<f64, GlobalLogical>> {
        let frame = self.output_frame(output)?;
        let origin = frame.logical_rect().to_f64();
        let scale = frame.scale().as_f64();
        Some(Point::new(
            origin.left() + at.x() / scale,
            origin.top() + at.y() / scale,
        ))
    }
}

#[cfg(test)]
mod tests;
