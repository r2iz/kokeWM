// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer of an open declared mode (m7-plan 4.6; m7-stage4-freeze 1.4; O3): kokeWM's
//! fixed rules (`declared::rules`) on the drawn frame's hits ([`super::seam`]: DRAW's last frame
//! of this open).
//!
//! | Input | |
//! |---|---|
//! | a move | the drag's axes while it holds (`scale_x`, `scale_y`; the second axis clamped at `min_y..max_y`, U7); else, `pointer_chooses`, the nearest `for_each` node under it chooses its item (none keeps the choice) |
//! | a press | on a template that declares a `drop`: held ([`Press`]) with the node, its item and the window of that group under the point mapped back (none the mode carries: a window flying to its tile is in none until it lands), judged no more; else on a node a `click` names: its item chosen, then the click's action (`show_under_pointer`: the window of that group under the point mapped back, else the group; a send of the window under the pointer: the GROUP views' window under the press, as a key's send finds it); elsewhere, with a drag, the drag holds |
//! | a move of a held press | past [`LIFT_DISTANCE`] logical px from the press, its window lifts (none: the press is no click any more) |
//! | the release of a held press | not lifted: the template's click, at the release (its item chosen if it is still there, the window the press held); lifted: the drop's action (a send: [`super::send`]) where the pointer lets go on the mode's output, nothing off it; either way the window flies from where it was let go to its tile ([`super::carry`]: back to its own when nothing was sent) |
//! | the release | the drag's first axis snaps (a multiple, or a page of `period / COUNT`, COUNT the items at the open, paging from the item chosen at the open: J-6818; the page's item chosen), by the snap's motion (timed from where it is let go, or a spring from the release's velocity: 12 の 10), then `on_release` |
//! | the wheel | one notch one step (`v120 / 120`, else the value over 15 logical px; a part of a notch a part of a step: 12 の 11), within `min..max`, while it opens or is open (today's cube: not while it closes); swallowed while a mode owns the pointer |
//!
//! While a Custom action waits, the drag that holds takes no input (J-6790, CX11-2): a move
//! leaves its axes, and the release ends the hold with no choice and no `on_release` (a paging
//! drag's first axis goes to the choice's page). So it is for a held press (a declared key may
//! start a Custom action while the press is not lifted): its release clicks nothing and sends
//! nothing, and a lifted window flies back to its own tile.
//!
//! While a window is lifted, Escape and the opening binding close the mode without a send, the
//! other keys do nothing ([`super::keys`]), and the other buttons are no press (only the first
//! button down presses, and the last one up releases); the mode's end at once (the lock, the
//! VT, a rebuild, its output's going or change, its groups' change, the CPU watch's stop), its
//! closing and the lifted window's unmap drop the lift without a send (m8-plan 3.3, J-8451).
//!
//! Paging when COUNT changes while open (decided here, O3): the pages stay those of the count
//! at the open (the mode's scene was laid out for it); a page whose item is past the items
//! now chooses nothing, and the release's action has the choice it had. The group sources
//! end on a change of their groups before that (today's rules), so only the window sources
//! meet it.

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_time::{Clock as _, MonoTime};
use koke_ui::animate::Precision;

use super::super::declared::mode::{Action, ItemId, On, SendWindow, SnapTo};
use super::super::declared::rules::{
    GroupWindow, Shows, hover, notches, snap_from, snap_motion, under_pointer, wheel,
};
use super::super::declared::scene::Hit;
use super::super::machine::Phase;
use crate::app::State;
use crate::app::overview_draw::hits::on_output;
use crate::input::AxisFrame;
use crate::wm::WindowId;

/// A pointer older than this when the drag is let go releases it still (CX7-5's rule).
const STILL_AFTER: std::time::Duration = std::time::Duration::from_millis(50);

/// How far from its press, in logical px, the pointer lifts the window a press on a template
/// that declares a `drop` holds (m8-stage5-freeze 1.6; J-8414): beyond it, not at it.
pub(crate) const LIFT_DISTANCE: f64 = 8.0;

/// A press on a template that declares a `drop`, from the press to the release (the module's
/// table): what it pressed is never judged again at the release.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Press {
    /// Not moved past [`LIFT_DISTANCE`]: the release is the template's click.
    Pending(Pending),
    /// Its window lifted: the release drops it.
    Lifted(Lift),
}

/// A press that has not lifted its window.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Pending {
    pub(crate) at: Point<f64, GlobalLogical>,
    /// The window of the pressed group under the press, and where the press holds it.
    pub(crate) window: Option<(WindowId, (f64, f64))>,
    pub(crate) template: usize,
    pub(crate) item: Option<ItemId>,
}

/// A window the pointer carries.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Lift {
    pub(crate) window: WindowId,
    /// The template and the item it was lifted from.
    pub(crate) template: usize,
    pub(crate) from: Option<ItemId>,
    /// Where the press holds it: logical px from its frame's top left.
    pub(crate) grab: (f64, f64),
}

impl Press {
    /// The press once the pointer moved to `at`: a pending one past [`LIFT_DISTANCE`] lifts
    /// its window, and without one it is no press any more (`None`).
    pub(crate) fn moved(self, at: Point<f64, GlobalLogical>) -> Option<Self> {
        let Self::Pending(pending) = self else {
            return Some(self);
        };
        let (dx, dy) = (at.x() - pending.at.x(), at.y() - pending.at.y());
        if dx.hypot(dy) <= LIFT_DISTANCE {
            return Some(self);
        }
        let (window, grab) = pending.window?;
        Some(Self::Lifted(Lift {
            window,
            template: pending.template,
            from: pending.item,
            grab,
        }))
    }

    /// Its window, if it holds one.
    pub(crate) fn window(&self) -> Option<WindowId> {
        match self {
            Self::Pending(pending) => pending.window.map(|(w, _)| w),
            Self::Lifted(lift) => Some(lift.window),
        }
    }
}

/// A drag that holds: where the pointer was, when, and the first axis's velocity then.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Dragging {
    at: Point<f64, GlobalLogical>,
    when: MonoTime,
    /// The first axis's value per second at the last move.
    velocity: f64,
    /// Its press opened the mode.
    opened: bool,
}

impl State {
    /// The gesture supplies absolute axes in the cube frame's units.
    pub(in crate::app::overview) fn update_declared_pad_cube(
        &mut self,
        spin: f64,
        tilt: f64,
        zoom: f64,
    ) {
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        open.drag_x = super::DragAxis::new(spin, None);
        let edge = open.mode.drag.as_ref().and_then(|drag| drag.edge_y);
        open.drag_y = super::DragAxis::new(0.0, edge);
        open.drag_y.moved(-tilt, 1.0);
        if let Some(wheel) = &open.mode.wheel {
            open.wheel = zoom.clamp(wheel.min, wheel.max);
        }
    }

    /// The gesture already accounted for inertia when it chose the destination.
    pub(in crate::app::overview) fn snap_declared_pad_cube(&mut self, spin: f64) {
        self.declared_items_now();
        self.declared_snap(spin, 0.0);
    }

    /// The drag of the open mode holds from where the pointer is. Its press `opened` the mode,
    /// or came on the open one.
    pub(super) fn declared_drag_starts(&mut self, opened: bool) {
        let at = self.pointer_location();
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        if open.mode.drag.is_none() {
            return;
        }
        if let Some(snap) = open.snap.take() {
            let value = snap.sample(now);
            open.drag_x = super::DragAxis::new(value, None);
        }
        open.dragging = Some(Dragging {
            at,
            when: now,
            velocity: 0.0,
            opened,
        });
    }

    /// The pointer moved to `at` while the open declared mode owns it (the module's table).
    pub(in crate::app::overview) fn declared_pointer_moved(
        &mut self,
        at: Point<f64, GlobalLogical>,
    ) {
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        if let Some(press) = open.press {
            open.press = press.moved(at);
            if let Some(Press::Lifted(lift)) = open.press {
                if !matches!(press, Press::Lifted(_)) {
                    tracing::debug!(window = ?lift.window, "a window lifted in a declared mode");
                    self.declared_lift_starts(lift.window);
                }
                self.declared_lift_moved(at, now);
            }
        }
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        if open.customs.waiting(now) {
            // The drag that holds goes on from here once the wait ends, still (J-6790).
            if let Some(dragging) = &mut open.dragging {
                dragging.at = at;
                dragging.when = now;
                dragging.velocity = 0.0;
            }
            return;
        }
        if let Some(dragging) = &mut open.dragging {
            let (dx, dy) = (at.x() - dragging.at.x(), at.y() - dragging.at.y());
            let settings = open.scene.settings();
            let (sx, sy) = (settings.scale_x, settings.scale_y);
            let before = open.drag_x.value();
            open.drag_x.moved(dx, sx);
            open.drag_y.moved(dy, sy);
            let dt = now.saturating_duration_since(dragging.when).as_secs_f64();
            if dt > 0.0 {
                dragging.velocity = (open.drag_x.value() - before) / dt;
            }
            dragging.at = at;
            dragging.when = now;
            self.redraw_moved();
            return;
        }
        if !matches!(self.overview_phase(), Phase::Opening | Phase::Active) {
            return;
        }
        let hovered = self
            .declared_hovered(at)
            .and_then(|item| self.declared_item_now(item));
        if let Some(index) = hovered {
            self.declared_choose_item(index);
        }
    }

    /// The item hovering at `at` chooses in the open mode (`pointer_chooses`: the nearest
    /// `for_each` node there in the frame drawn), if one.
    pub(in crate::app::overview) fn declared_hovered(
        &self,
        at: Point<f64, GlobalLogical>,
    ) -> Option<ItemId> {
        let open = self.overview.declared.as_ref()?;
        if !open.mode.pointer_chooses {
            return None;
        }
        let frame = self.output_frame(open.output)?;
        let hits = self.declared_hits(open.output)?;
        hover(hits.frame(), on_output(at, &frame)?).map(|(_, item)| item)
    }

    /// Where `item`, an item of the frame drawn, is among the open mode's items now: its index
    /// in that frame may be another item's since they were gathered again (a key, a release).
    fn declared_item_now(&self, item: ItemId) -> Option<usize> {
        let open = self.overview.declared.as_ref()?;
        open.items.iter().position(|&now| now == item)
    }

    /// A button went down at `at` while the open declared mode owns the pointer (the module's
    /// table).
    pub(in crate::app::overview) fn declared_pressed(&mut self, at: Point<f64, GlobalLogical>) {
        let now = self.clock.now();
        let Some(open) = &self.overview.declared else {
            return;
        };
        if open.customs.waiting(now)
            || !matches!(self.overview_phase(), Phase::Opening | Phase::Active)
        {
            return;
        }
        if let Some(pending) = self.declared_held_press(at) {
            if let Some(open) = &mut self.overview.declared {
                open.press = Some(Press::Pending(pending));
            }
            return;
        }
        let Some((hit, action, under)) = self.declared_clicked(at) else {
            self.declared_drag_starts(false);
            return;
        };
        if let Some(index) = hit.item.and_then(|(_, item)| self.declared_item_now(item)) {
            self.declared_choose_item(index);
        }
        self.declared_action(action, super::ActedBy::Click(under));
    }

    /// A press at `at` on a node whose template declares a `drop`, in the open mode's frame
    /// drawn (one whose item is no longer among the items is not pressed): the node, its item
    /// and the window of that group under the point mapped back, with where the press holds it.
    fn declared_held_press(&self, at: Point<f64, GlobalLogical>) -> Option<Pending> {
        let open = self.overview.declared.as_ref()?;
        let output = open.output;
        let frame = self.output_frame(output)?;
        let hit = (self.declared_hits(output)?.hit_global(at, &frame)).filter(|hit| {
            (hit.item).is_none_or(|(_, item)| self.declared_item_now(item).is_some())
        })?;
        (open.mode.inputs.iter()).find(|input| input.on == On::Drop(hit.template))?;
        let window = match hit.item {
            Some((_, ItemId::Group(group))) => {
                let windows = self.group_windows_on(output, group);
                match under_pointer(&hit, windows) {
                    Shows::Window(w) => {
                        // The lift translates the already turned picture in the group's space.
                        self.output_point(output, hit.at)
                            .zip(self.windows.rect(w))
                            .map(|(at, rect)| (w, (at.x() - rect.left(), at.y() - rect.top())))
                    }
                    Shows::Item => None,
                }
            }
            _ => None,
        };
        Some(Pending {
            at,
            window,
            template: hit.template,
            item: hit.item.map(|(_, item)| item),
        })
    }

    /// What a press at `at` clicks in the open mode's frame drawn: the nearest node there that
    /// a `click` names (one whose item is no longer among the items is not clicked), its
    /// action, and the window under the press: for `show_under_pointer` the one of the node's
    /// group there, for a send of the window under the pointer the one of the GROUP views there
    /// (whatever node the click is on, as a key's send finds it).
    pub(in crate::app::overview) fn declared_clicked(
        &self,
        at: Point<f64, GlobalLogical>,
    ) -> Option<(Hit, super::Action, Option<WindowId>)> {
        let open = self.overview.declared.as_ref()?;
        let output = open.output;
        let frame = self.output_frame(output)?;
        let hit = (self.declared_hits(output)?.hit_global(at, &frame)).filter(|hit| {
            (hit.item).is_none_or(|(_, item)| self.declared_item_now(item).is_some())
        })?;
        let action = (open.mode.inputs.iter()).find_map(|input| match input.on {
            On::Click(place) if place == hit.template => Some(input.action),
            _ => None,
        })?;
        let under = match (action, hit.item) {
            (Action::Send(send), _) if send.window == SendWindow::UnderPointer => {
                self.declared_window_at(output, at)
            }
            (Action::ShowUnderPointer, Some((_, ItemId::Group(group)))) => {
                let windows = self.group_windows_on(output, group);
                match under_pointer(&hit, windows) {
                    Shows::Window(w) => Some(w),
                    Shows::Item => None,
                }
            }
            _ => None,
        };
        Some((hit, action, under))
    }

    /// The shown windows of `group` on `output` that the open mode draws in their tiles (none it
    /// carries: [`super::OpenDeclared::carries`]), front to back, with their rectangles on the
    /// output's physical space: what a press or the window under the pointer finds.
    pub(super) fn group_windows_on(
        &self,
        output: crate::input::OutputId,
        group: crate::wm::groups::GroupId,
    ) -> Vec<GroupWindow<WindowId>> {
        let Some(frame) = self.output_frame(output) else {
            return Vec::new();
        };
        let origin = frame.logical_rect().to_f64();
        let scale = frame.scale().as_f64();
        let carried = |id| (self.overview.declared.as_ref()).is_some_and(|open| open.carries(id));
        (self.windows.shown_with(output, group).into_iter())
            .filter(|&(id, _)| !carried(id))
            .filter_map(|(id, _)| {
                let r = self.windows.rect(id)?;
                let at = Point::new(
                    (r.left() - origin.left()) * scale,
                    (r.top() - origin.top()) * scale,
                );
                let size = Size::new(r.width() * scale, r.height() * scale).ok()?;
                Some(GroupWindow {
                    id,
                    rect: Rect::new(at, size).ok()?,
                    projection: self
                        .window_projection(id)
                        .map(|map| crate::elements::scene::physical_projection(&frame, &map)),
                })
            })
            .collect()
    }

    /// The press on the open mode's own is taken back: its release is no click, and drops nothing.
    /// A lifted window flies back to its tile, a drag goes back to the page of the choice there
    /// was, and the mode closes if the press opened it.
    pub(in crate::app::overview) fn declared_press_forgotten(&mut self) {
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        match (open.press.take(), open.dragging.take()) {
            (Some(Press::Lifted(lift)), _) => {
                let velocity = self.declared_lift_velocity();
                if let Some(from) = self.declared_lift_corners(&lift) {
                    self.declared_flies(lift.window, lift.template, from, velocity);
                }
            }
            (_, Some(drag)) if drag.opened => self.cancel_declared(),
            (_, Some(_)) => {
                let choice = open.choice;
                open.page_to(choice, now);
            }
            (_, None) => return,
        }
        self.redraw_moved();
    }

    /// Every button went up while the open declared mode owns the pointer: a drag that held
    /// snaps, then its release's action (the module's table).
    pub(in crate::app::overview) fn declared_released(&mut self) {
        let now = self.clock.now();
        self.declared_items_now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        if let Some(press) = open.press.take() {
            self.declared_press_released(press);
            return;
        }
        let Some(dragging) = open.dragging.take() else {
            return;
        };
        if open.customs.waiting(now) {
            // The hold ends and nothing is chosen (J-6790): a paging drag's first axis goes to
            // the page of the choice the Custom action is on.
            let choice = open.choice;
            open.page_to(choice, now);
            self.redraw_moved();
            return;
        }
        let velocity = if now.saturating_duration_since(dragging.when) <= STILL_AFTER {
            dragging.velocity
        } else {
            0.0
        };
        let x = open.drag_x.value();
        self.declared_snap(x, velocity);
    }

    /// Snap from the last drawn displacement to the page picked by the input.
    fn declared_snap(&mut self, target: f64, velocity: f64) {
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        let Some(drag) = open.mode.drag.clone() else {
            return;
        };
        let snapped = snap_from(target, drag.snap, open.at_open.len(), open.page_origin);
        if !matches!(drag.snap, SnapTo::Nowhere) {
            let animation = open.scene.settings().snap_animation.clone();
            open.snap = Some(snap_motion(
                &animation,
                open.drag_x.value(),
                velocity,
                snapped.to,
                now,
                Precision::Fraction,
            ));
            open.drag_x = super::DragAxis::new(snapped.to, None);
        }
        let chosen = snapped.choice.filter(|&k| k < open.items.len());
        if let Some(k) = chosen {
            self.declared_choose_item(k);
        }
        self.redraw_moved();
        if let Some(action) = drag.on_release {
            self.declared_action(action, super::ActedBy::Key);
        }
    }

    /// The release of a held press (the module's table; while a Custom action waits, J-6790).
    fn declared_press_released(&mut self, press: Press) {
        let now = self.clock.now();
        let Some(open) = &self.overview.declared else {
            return;
        };
        let output = open.output;
        let waiting = open.customs.waiting(now);
        let mode = std::rc::Rc::clone(&open.mode);
        match press {
            Press::Pending(_) if waiting => {}
            Press::Pending(pending) => {
                let Some(action) = (mode.inputs.iter()).find_map(|input| match input.on {
                    On::Click(place) if place == pending.template => Some(input.action),
                    _ => None,
                }) else {
                    return;
                };
                if let Some(index) = pending.item.and_then(|item| self.declared_item_now(item)) {
                    self.declared_choose_item(index);
                }
                let pressed = pending.window.map(|(w, _)| w);
                self.declared_action(action, super::ActedBy::Click(pressed));
            }
            Press::Lifted(lift) => {
                // Where it was let go, before a send moves it: it flies from there to its
                // tile as it is then (`carry`'s table).
                let from = self.declared_lift_corners(&lift);
                let velocity = self.declared_lift_velocity();
                let on = self
                    .output_frame(output)
                    .and_then(|frame| on_output(self.pointer_location(), &frame));
                let action = (mode.inputs.iter()).find_map(|input| match input.on {
                    On::Drop(place) if place == lift.template => Some(input.action),
                    _ => None,
                });
                match (on, action) {
                    _ if waiting => {
                        tracing::debug!(window = ?lift.window, "a lifted window let go while a Custom action waits: nothing sent");
                    }
                    (None, _) => {
                        tracing::debug!(window = ?lift.window, "a lifted window let go off its mode's output: nothing sent");
                    }
                    (Some(_), Some(Action::Send(send))) => {
                        self.declared_send(send, super::ActedBy::Drop(lift));
                    }
                    (Some(_), _) => {}
                }
                if let Some(from) = from {
                    self.declared_flies(lift.window, lift.template, from, velocity);
                }
                self.redraw_moved();
            }
        }
    }

    /// A scroll `frame` while the open declared mode owns the pointer: one notch one step of
    /// its wheel (the module's table).
    pub(in crate::app::overview) fn declared_wheel(&mut self, frame: &AxisFrame) {
        let now = self.clock.now();
        let Some(open) = &mut self.overview.declared else {
            return;
        };
        let Some(spec) = open.mode.wheel.clone() else {
            return;
        };
        if open.customs.waiting(now)
            || !matches!(
                self.overview.machine.phase(),
                Phase::Opening | Phase::Active
            )
        {
            return;
        }
        let step = open.scene.settings().wheel_step;
        let n = notches(frame.v120[1], frame.value[1]);
        let next = wheel(open.wheel, n, step, spec.min, spec.max);
        if next != open.wheel {
            open.wheel = next;
            self.redraw_moved();
        }
    }
}
