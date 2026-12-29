// SPDX-License-Identifier: GPL-3.0-or-later
//! The outputs windows are shown on. Outputs are created and removed by the backend that
//! owns them; the state keeps them in its [`Outputs`] table.
//!
//! When an output goes, the windows on it that no output left reaches move onto the nearest
//! one, where they were on the gone one (m2-plan 3.13), what they go back to from their
//! modes (a maximize's, a fullscreen's, a snap's) moving as far: each remembers where it was
//! on the monitor, at which mode (its home, `wm::Home`, which the policy takes it back to
//! when the monitor comes back), and the policy is told. The home stays while the window is
//! moved, maximized or regrouped on the output it went to, and goes once it is placed onto
//! its monitor again or onto another output (m7 dog2, the user's answers U1 and Q2). When the
//! last output goes, the windows stay where they were, in its place (3.25), each remembering
//! it as its home; the next output to come takes them, where they were on the gone one (a
//! window that was not there goes to its corner), keeping their homes.
//!
//! A backend may stage an output to draw its first frame (the TTY's modeset), and publish it
//! once that showed: only then do the windows, the policy and the clients' faces hear of it;
//! one whose first frame failed is discarded, telling no one (W9#2).
//!
//! A virtual output (`app::virtual_outputs`) takes no window by itself, neither from a monitor
//! that went nor from the place of the last one; the windows on it move onto the nearest monitor
//! when it goes, and it is no home of theirs.
//!
//! [`Outputs`]: super::outputs::Outputs

#[cfg(all(test, feature = "testkit"))]
mod staging_tests;
#[cfg(all(test, feature = "testkit"))]
mod xdg_output_tests;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Size};
use smithay::output::Output;

use super::State;
use super::outputs::{MirrorView, OutputEntry};
use super::policy::bridge::Change;
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::wm::ops::{WindowMode, WmOp};
use crate::wm::{Desk, Home, WindowId};

/// How much of a window an output must hold, each way, for the window to be on it (m2-plan
/// 3.13: 32 x 32 logical pixels, or all of a smaller window).
const REACH: f64 = 32.0;

impl State {
    /// Shows windows on `output` of `head`, in `frame`: the frame the backend shows on it
    /// (see [`output_changed`](Self::output_changed)). The first output after none takes the
    /// windows that waited in the place of the last one (see the module documentation).
    /// Returns the output's id.
    pub(crate) fn add_output(
        &mut self,
        output: Output,
        frame: OutputFrame,
        head: HeadId,
    ) -> OutputId {
        let id = self.stage_output(output, frame, head);
        let place = self.outputs.publish(id);
        self.follow_new_output(place);
        id
    }

    /// Puts `output` of `head`, in `frame`, in the outputs table so that its first frame can
    /// be drawn, and tells no one of it yet (W9#2): the windows, the layer surfaces, the
    /// policy, the session lock and the portal hear of it once it is
    /// [published](Self::publish_output) (its first frame showed); a
    /// [discarded](Self::discard_staged_output) one (its first frame failed) was never there
    /// for them. Its color is SDR on sRGB's primaries until the backend says what it shows
    /// (m5b-plan Q4). Returns the output's id.
    pub(crate) fn stage_output(
        &mut self,
        output: Output,
        frame: OutputFrame,
        head: HeadId,
    ) -> OutputId {
        let id = self.outputs.stage(output, frame, head);
        self.output_is_sdr(id);
        id
    }

    /// The color of the new output `id` is SDR on sRGB's primaries.
    fn output_is_sdr(&mut self, id: OutputId) {
        self.color.output_presented(
            id,
            crate::app::color::outputs::output_description(
                &koke_color::OutputColor::Sdr,
                koke_color::Primaries::BT709,
            ),
        );
    }

    /// Shows windows on the virtual output `output`, the `number`th there ever was, in `frame`,
    /// from now on, without waiting for its first frame (no monitor stays dark meanwhile).
    /// Returns its id; it goes as any output does ([`Self::remove_output`]).
    pub(crate) fn add_virtual_output(
        &mut self,
        number: u32,
        output: Output,
        frame: OutputFrame,
    ) -> OutputId {
        let id = self.outputs.add_virtual(number, output, frame);
        self.output_is_sdr(id);
        self.follow_new_output(None);
        self.redraw_scene();
        id
    }

    /// An id for a head the backend drives as a mirror: no output of the table ever has it.
    pub(crate) fn reserve_output_id(&mut self) -> OutputId {
        self.outputs.reserve_id()
    }

    /// What the mirror `id` (a [reserved](Self::reserve_output_id) id) shows now; `None` for
    /// one that is black.
    pub(crate) fn mirror_shows(&mut self, id: OutputId, view: Option<MirrorView>) {
        self.outputs.set_mirror(id, view);
    }

    /// The backend drives no mirror `id` any longer: the lock does not wait for it, and what
    /// its frames left goes.
    pub(crate) fn mirror_gone(&mut self, id: OutputId) {
        self.set_mirror_lit(id, false);
        self.outputs.set_mirror(id, None);
        self.frames_dropped(id);
        self.effects.output_gone(id);
    }

    /// Shows windows on the staged output `id`, whose first frame showed (see
    /// [`add_output`](Self::add_output)), and draws the scene again: that frame was drawn
    /// before the windows and the policy followed the output.
    pub(crate) fn publish_output(&mut self, id: OutputId) {
        let place = self.outputs.publish(id);
        self.follow_new_output(place);
        self.redraw_scene();
    }

    /// An output joined the outputs: the windows that waited in `place` go onto it, if it took
    /// that over, and the windows, the layer surfaces, the policy, the session lock and the
    /// portal follow the outputs.
    fn follow_new_output(&mut self, place: Option<Rect<i32, GlobalLogical>>) {
        self.sync_group_outputs();
        self.layers_follow_outputs();
        if let Some(place) = place {
            self.unpark_windows(place.to_f64());
        }
        self.follow_outputs();
        self.lock_follow_outputs();
        self.portal_monitors_changed();
    }

    /// Takes the staged output `id`, whose first frame failed, out of the table, telling no
    /// one: what its first frame left (its frames in flight, its pacing, what it drew, its
    /// animations' and effects' state, its color objects) goes as when an output is
    /// [removed](Self::remove_output); no window moves and the windows' place stays.
    pub(crate) fn discard_staged_output(&mut self, id: OutputId) {
        let Some(entry) = self.outputs.discard(id) else {
            return;
        };
        self.color.output_gone(id);
        self.effects.output_gone(id);
        self.ghosts_output_cleared(id);
        self.leave_output(&entry.output);
        entry.output.leave_all();
        self.frames_dropped(id);
        self.forget_output_pacing(id);
        self.redraw_output_gone(id);
        self.animations_output_gone(id);
        self.output_bindings.output_gone(id);
        self.declared_draw_closed(id);
        self.annotations_output_gone(id);
        self.posts_output_gone(id);
        self.power_output_gone(id, entry.head);
        self.gamma_output_gone(id);
    }

    /// Follows the backend's change of output `id` to `frame` (its position, mode, scale and
    /// transform, which the backend also shows on the Smithay `Output`): see
    /// [`outputs_changed`](Self::outputs_changed).
    pub(crate) fn output_changed(&mut self, id: OutputId, frame: OutputFrame) {
        self.outputs_changed(&[(id, frame)]);
    }

    /// Follows the backend's change of the outputs of `frames` to their frames (their
    /// positions, modes, scales and transforms, which the backend shows on their Smithay
    /// `Output`s first) as one change of the layout (m2-plan O2b, design 6.8): the layer
    /// surfaces are arranged for their outputs again (told the new scale, configured anew
    /// when their size changes) and the usable areas follow; the windows follow the outputs
    /// they were on (see [`followed`]); every surface enters or leaves the outputs and is
    /// told the scale it is drawn at, and the fullscreen and maximized windows cover their
    /// outputs again; the session lock follows; the cursor forgets the images of the sizes
    /// no output draws at; and the outputs are drawn again. An overview mode laid out on a
    /// changed output ends (`app::overview`), and so do the crossfades of the windows that were
    /// on one whose frame changed (`app::windows::crossfade`).
    pub(crate) fn outputs_changed(&mut self, frames: &[(OutputId, OutputFrame)]) {
        let before = self.window_places();
        let mut changed = Vec::new();
        let mut left = Vec::new();
        for &(id, frame) in frames {
            let was = self.output_frame(id);
            if self.outputs.set_frame(id, frame) {
                // Its frames' post-processing is timed anew (ADR-027 decision 12).
                self.effects.output_changed(id);
                changed.push(id);
                let desk = self.outputs.desk_of(id);
                left.extend(
                    (was.filter(|was| *was != frame))
                        .map(|was| (desk, was.logical_rect().to_f64())),
                );
            }
        }
        if changed.is_empty() {
            return;
        }
        // A mode laid out on a changed output ends before the windows follow it (CP-M4-4
        // R3-2).
        for &id in &changed {
            self.overview_output_changed(id);
        }
        for &(desk, area) in &left {
            self.end_crossfades_in(desk, area);
        }
        self.sync_group_outputs();
        self.layers_follow_outputs();
        self.windows_follow_outputs(&before);
        self.held_places_follow_virtual(&left);
        self.follow_outputs();
        self.lock_follow_outputs();
        self.retain_cursor_sizes();
        self.redraw_scene();
        self.portal_monitors_changed();
    }

    /// Where each placed window is, and the output it is on: on the monitors, its own (the one
    /// whose scale it is drawn at) if that holds it, else the first that does; a virtual
    /// output holds the windows of its desk wherever they lie.
    fn window_places(&self) -> Vec<WindowPlace> {
        self.windows
            .iter()
            .filter_map(|(id, _)| {
                let rect = self.windows.rect(id)?;
                let desk = self.windows.desk(id);
                let holder = |rect, own: Option<OutputId>| {
                    let holding = |output: OutputId| {
                        let area = self.outputs.get(output)?.frame.logical_rect().to_f64();
                        (desk != Desk::Monitors || reaches(rect, area)).then_some((output, area))
                    };
                    own.and_then(holding).or_else(|| {
                        let mut others = self.outputs.on_desk(desk);
                        others.find_map(|(output, _)| holding(output))
                    })
                };
                let on = holder(rect, self.window_output(id));
                // What it goes back to from its mode follows the output that holds it
                // (CXM3-1): the window's own, else the first.
                let restore = (self.windows.restore(id))
                    .map(|restore| (restore, holder(restore, on.map(|(output, _)| output))));
                Some(WindowPlace {
                    window: id,
                    on,
                    restore,
                })
            })
            .collect()
    }

    /// Moves the windows of `before` as their outputs changed ([`followed`]), their wobbly
    /// meshes with them, and what they go back to from their modes as the output holding it
    /// changed (CXM3-1). They keep their homes; the policy sees them where they are when it is
    /// told of the outputs.
    fn windows_follow_outputs(&mut self, before: &[WindowPlace]) {
        let areas: Vec<(OutputId, OutputArea)> = self
            .outputs
            .iter()
            .map(|(id, entry)| {
                let area = OutputArea {
                    area: entry.frame.logical_rect().to_f64(),
                    usable: entry.usable.to_f64(),
                };
                (id, area)
            })
            .collect();
        let outputs = self.output_areas();
        for place in before {
            let Some(rect) = self.windows.rect(place.window) else {
                continue;
            };
            let own = |on: HeldBy| {
                on.and_then(|(output, was)| {
                    let &(_, now) = areas.iter().find(|(id, _)| *id == output)?;
                    Some((was, now))
                })
            };
            let at = followed(rect, own(place.on), &outputs);
            let restore_at = (place.restore)
                .map(|(restore, on)| followed(restore, own(on), &outputs))
                .filter(|to| Some(*to) != self.windows.restore(place.window).map(|r| r.origin()));
            if (at == rect.origin() && restore_at.is_none())
                || self.windows.relocate(place.window, at, restore_at).is_err()
            {
                continue;
            }
            if at != rect.origin() {
                self.interactive.unanchor(place.window);
                self.wobble_placed(place.window);
            }
        }
    }

    /// What the batches hold for the virtual outputs of `left`, with their rectangles until now,
    /// goes with them, as their windows did, and so does the pointer, if it is on one.
    fn held_places_follow_virtual(&mut self, left: &[(Desk, Rect<f64, GlobalLogical>)]) {
        for &(desk, was) in left.iter().filter(|(desk, _)| *desk != Desk::Monitors) {
            let Some(&now) = self.output_areas_on(desk).first() else {
                continue;
            };
            let follows = |rect| followed(rect, Some((was, now)), &[]);
            self.held_places_follow(desk, |rect| {
                Rect::new(follows(rect), rect.size()).unwrap_or(rect)
            });
            self.tools_go_along(desk, follows);
            self.pointer_goes_along((desk, desk), follows);
        }
    }

    /// Follows the backend's output `id` going dark or lighting up: its session paused or
    /// was activated, or it was powered off or on (an output that is not lit shows nothing:
    /// the session lock does not wait for it, and its windows' idle inhibitors do not
    /// count).
    pub(crate) fn set_output_lit(&mut self, id: OutputId, lit: bool) {
        if self.outputs.set_lit(id, lit) && !lit {
            self.ui_paint.icons.release_output(id);
            self.lock_output_dark(id);
            self.ghosts_output_cleared(id);
        }
    }

    /// Stops showing windows on output `id`, whose monitor went: an overview mode on it ends
    /// (`app::overview`), its layer surfaces are closed or moved (`app::layers`), every surface on it leaves it, the crossfades of the
    /// windows on it end (`app::windows::crossfade`), the windows no output
    /// left reaches move onto the nearest one (see the module documentation), the
    /// fullscreen windows on it cover another output, its frames in flight never show, and
    /// what it paced goes to the fallback until their surfaces' outputs are known again, and
    /// its color objects are inert (m5b-plan Q4). The backend destroys the output's global
    /// after this. False if it is not in the
    /// table.
    pub(crate) fn remove_output(&mut self, id: OutputId) -> bool {
        let desk = self.outputs.desk_of(id);
        let Some(entry) = self.outputs.remove(id) else {
            return false;
        };
        self.color.output_gone(id);
        self.sync_group_outputs();
        self.effects.output_gone(id);
        if entry.is_virtual {
            self.fx.end_ghosts_of(desk);
        }
        self.ghosts_output_cleared(id);
        self.layers_output_gone(&entry);
        self.leave_output(&entry.output);
        entry.output.leave_all();
        self.frames_dropped(id);
        self.forget_output_pacing(id);
        self.redraw_output_gone(id);
        self.animations_output_gone(id);
        self.end_crossfades_in(desk, entry.frame.logical_rect().to_f64());
        self.output_bindings.output_gone(id);
        self.rehome_windows(id, &entry);
        self.layers_follow_outputs();
        self.follow_outputs();
        self.lock_follow_outputs();
        self.portal_monitors_changed();
        self.overview_output_gone(id);
        self.declared_draw_closed(id);
        self.screenshot_output_gone(id, entry.frame.logical_rect());
        self.annotations_output_gone(id);
        self.posts_output_gone(id);
        self.power_output_gone(id, entry.head);
        self.gamma_output_gone(id);
        true
    }

    /// Moves the windows that were on output `id`, which is `gone`, onto the monitors left: off
    /// a monitor, those that none of them reaches go onto the nearest one (see [`rehomed`]), or
    /// stay where they are when none is left; off a virtual output, all of its own, wherever
    /// they lay, those no monitor reaches to where the windows wait for one when there is none.
    /// Each remembers where it was, unless that was a virtual output or it is on its way to one,
    /// and the policy is told.
    /// What the batches hold for a virtual output goes with it, and so does a pointer on it.
    fn rehome_windows(&mut self, id: OutputId, gone: &OutputEntry) {
        let from = gone.frame.logical_rect().to_f64();
        let desk = if gone.is_virtual {
            Desk::Virtual(id)
        } else {
            Desk::Monitors
        };
        let outputs = if gone.is_virtual {
            self.areas_to_wait_in(from.size())
        } else {
            self.output_areas()
        };
        let off_virtual = |rect: Rect<f64, GlobalLogical>| {
            let seen = to_be_seen(rect);
            let from = if seen.intersects(&from) { from } else { seen };
            rehomed(seen, from, &outputs)
                .map_or((rect.origin(), None), |(at, onto)| (at, Some(onto.area)))
        };
        let ids: Vec<WindowId> = (self.windows.iter())
            .map(|(id, _)| id)
            .filter(|&id| self.windows.desk(id) == desk)
            .collect();
        for &id in &ids {
            let Some(rect) = self.windows.rect(id) else {
                continue;
            };
            let to = if gone.is_virtual {
                Some(off_virtual(rect))
            } else if outputs.is_empty() {
                rect.intersects(&from).then_some((rect.origin(), None))
            } else {
                rehomed(rect, from, &outputs).map(|(at, onto)| (at, Some(onto.area)))
            };
            let Some((at, within)) = to else {
                continue;
            };
            // One on its way to a virtual output has left the monitor already.
            let stays = self.desk_bound_for(id) == Desk::Monitors;
            let home = (!gone.is_virtual && stays).then(|| {
                Home::left(
                    gone.identity.clone(),
                    from,
                    rect,
                    self.windows.mode(id).unwrap_or(WindowMode::Normal),
                    self.windows.restore(id),
                )
            });
            if self.windows.rehome(id, at, within, home).is_ok() {
                if gone.is_virtual {
                    self.follow_to_shown_group(id);
                }
                self.moved_by_outputs(id);
            }
        }
        if gone.is_virtual {
            self.held_places_leave(desk, &ids, |rect| {
                Rect::new(off_virtual(rect).0, rect.size()).unwrap_or(rect)
            });
            self.pointer_goes_along((desk, Desk::Monitors), |rect| off_virtual(rect).0);
        }
    }

    /// The monitors; without any, where the windows wait for one: the last one's place, or, if
    /// there never was one, one of `size` at the origin.
    fn areas_to_wait_in(&self, size: Size<f64, GlobalLogical>) -> Vec<OutputArea> {
        let monitors = self.output_areas();
        if !monitors.is_empty() {
            return monitors;
        }
        let area = (self.outputs.place()).map_or_else(|| Rect::from_size(size), |p| p.to_f64());
        vec![OutputArea { area, usable: area }]
    }

    /// Where `rect`, which names no output, puts a window that is on desk `now`: the
    /// coordinates alone take none to a virtual output, so it stays on the one it is on while
    /// it is there, and is on the monitors, within reach, else.
    pub(super) fn placed_by_coordinates(
        &self,
        rect: Rect<f64, GlobalLogical>,
        now: Desk,
    ) -> (Rect<f64, GlobalLogical>, Desk) {
        let stays = now != Desk::Monitors
            && self.outputs.on_desk(now).any(|(_, entry)| {
                let area = entry.frame.logical_rect().to_f64();
                area.intersects(&rect) || area.contains_point(rect.origin())
            });
        let desk = if stays { now } else { Desk::Monitors };
        (self.within_reach(desk, rect), desk)
    }

    /// Where a window of `desk` goes to be at `rect`: there if one of the desk's outputs
    /// reaches it (its corner, while it has no size), or there is none; else into the nearest
    /// one's usable part.
    pub(super) fn within_reach(
        &self,
        desk: Desk,
        rect: Rect<f64, GlobalLogical>,
    ) -> Rect<f64, GlobalLogical> {
        let at = followed(to_be_seen(rect), None, &self.output_areas_on(desk));
        Rect::new(at, rect.size()).unwrap_or(rect)
    }

    /// Where a window that is at `rect` on virtual output desk `on` goes on desk `to`: where it
    /// was in its output, within reach.
    pub(super) fn taken_along(
        &self,
        rect: Rect<f64, GlobalLogical>,
        on: Desk,
        to: Desk,
    ) -> Rect<f64, GlobalLogical> {
        let mut own = self.outputs.on_desk(on);
        let own = own.next().map(|(_, entry)| entry.frame.logical_rect());
        let there =
            own.and_then(|own| rehomed(to_be_seen(rect), own.to_f64(), &self.output_areas_on(to)));
        let there = there.and_then(|(at, _)| Rect::new(at, rect.size()).ok());
        there.unwrap_or_else(|| self.within_reach(to, rect))
    }

    /// Window `id`, off a virtual output that went, joins the group its output shows, if that
    /// shows one: in the group of an output that is away it would show beside every one.
    fn follow_to_shown_group(&mut self, id: WindowId) {
        let on = self.windows.output_of(id);
        if let Some(group) = on.and_then(|on| self.windows.shown_group(on)) {
            let _known = self.windows.apply(WmOp::SetGroup(id, Some(group)));
        }
    }

    /// Moves the windows that no output reaches, from `place` (where the last monitor was)
    /// onto the nearest output, where they were in it; a window that was not in it goes to
    /// the output's corner. Their homes are kept (what they go back to from their modes
    /// moving with them), and the policy is told. A window on a virtual output did not wait.
    fn unpark_windows(&mut self, place: Rect<f64, GlobalLogical>) {
        let outputs = self.output_areas();
        let ids: Vec<WindowId> = (self.windows.iter())
            .map(|(id, _)| id)
            .filter(|&id| self.windows.desk(id) == Desk::Monitors)
            .collect();
        for id in ids {
            let Some(rect) = self.windows.rect(id) else {
                continue;
            };
            let seen = to_be_seen(rect);
            let from = if seen.intersects(&place) { place } else { seen };
            let Some((at, onto)) = rehomed(seen, from, &outputs) else {
                continue;
            };
            let moved = match self.windows.home(id).cloned() {
                Some(home) => self.windows.rehome(id, at, Some(onto.area), Some(home)),
                None => match Rect::new(at, rect.size()) {
                    Ok(to) => self.windows.apply(WmOp::Place(id, to)),
                    Err(_) => continue,
                },
            };
            if moved.is_ok() {
                self.moved_by_outputs(id);
            }
        }
    }

    /// What follows when kokeWM moved window `id` because the outputs changed: a drag of it
    /// lets go of its anchor, its wobbly mesh follows it, its popups are constrained again,
    /// the scene is drawn again, and the policy is told.
    fn moved_by_outputs(&mut self, id: WindowId) {
        self.interactive.unanchor(id);
        self.wobble_placed(id);
        self.reconstrain_popups(id);
        self.redraw_scene();
        self.tell_policy(Change::Rehomed(id));
    }

    /// The outputs windows may go to by themselves: the monitors.
    fn output_areas(&self) -> Vec<OutputArea> {
        self.output_areas_on(Desk::Monitors)
    }

    /// The outputs of `desk`.
    fn output_areas_on(&self, desk: Desk) -> Vec<OutputArea> {
        self.outputs
            .on_desk(desk)
            .map(|(_, entry)| OutputArea {
                area: entry.frame.logical_rect().to_f64(),
                usable: entry.usable.to_f64(),
            })
            .collect()
    }

    /// The frame of output `id`, as the backend last handed it over. None for an output
    /// the state does not show windows on.
    pub(super) fn output_frame(&self, id: OutputId) -> Option<OutputFrame> {
        self.outputs.get(id).map(|entry| entry.frame)
    }
}

/// An output windows may go to: its logical rectangle, and the part windows may use.
#[derive(Copy, Clone, Debug)]
pub(super) struct OutputArea {
    pub(super) area: Rect<f64, GlobalLogical>,
    pub(super) usable: Rect<f64, GlobalLogical>,
}

/// An output that held a rectangle before a change of the outputs, with the output's logical
/// rectangle then.
type HeldBy = Option<(OutputId, Rect<f64, GlobalLogical>)>;

/// A placed window before a change of the outputs, and the output it was on.
#[derive(Copy, Clone, Debug)]
struct WindowPlace {
    window: WindowId,
    on: HeldBy,
    /// What it goes back to from its mode, and the output that held it.
    restore: Option<(Rect<f64, GlobalLogical>, HeldBy)>,
}

/// Where a window whose frame is `rect` goes when the outputs change. On an output before
/// (`own`: that output's rectangle then, and its area now), it moves as far as the output's
/// corner moved, and is kept inside the output's usable part if the output no longer
/// reaches it (it got smaller under the window). On none before, it stays where it is if it
/// reaches one of `outputs`, and goes into the nearest one's usable part otherwise.
fn followed(
    rect: Rect<f64, GlobalLogical>,
    own: Option<(Rect<f64, GlobalLogical>, OutputArea)>,
    outputs: &[OutputArea],
) -> Point<f64, GlobalLogical> {
    if let Some((was, now)) = own {
        let moved = Point::new(
            rect.left() + now.area.left() - was.left(),
            rect.top() + now.area.top() - was.top(),
        );
        let moved = Rect::new(moved, rect.size()).unwrap_or(rect);
        return if reaches(moved, now.area) {
            moved.origin()
        } else {
            moved.kept_inside(&now.usable).origin()
        };
    }
    if outputs.iter().any(|o| reaches(rect, o.area)) {
        return rect.origin();
    }
    outputs
        .iter()
        .min_by(|a, b| gap(rect, a.area).total_cmp(&gap(rect, b.area)))
        .map_or(rect.origin(), |nearest| {
            rect.kept_inside(&nearest.usable).origin()
        })
}

/// What an output has to show of a window at `rect`: its frame, or, while it has no size yet,
/// its corner.
pub(super) fn to_be_seen(rect: Rect<f64, GlobalLogical>) -> Rect<f64, GlobalLogical> {
    if !rect.size().is_empty() {
        return rect;
    }
    let corner = Size::new(REACH, REACH).and_then(|size| Rect::new(rect.origin(), size));
    corner.unwrap_or(rect)
}

/// Where a window whose frame is `rect` goes when the output of rectangle `gone` goes:
/// nowhere (`None`) if it was not on it, or if it still reaches one of `outputs` (the
/// outputs left); else onto the nearest of them (the first of equally near ones), where it
/// was on `gone`, kept inside that output's usable part (at its corner if it is larger).
/// With the output it goes onto.
fn rehomed(
    rect: Rect<f64, GlobalLogical>,
    gone: Rect<f64, GlobalLogical>,
    outputs: &[OutputArea],
) -> Option<(Point<f64, GlobalLogical>, OutputArea)> {
    if !rect.intersects(&gone) || outputs.iter().any(|o| reaches(rect, o.area)) {
        return None;
    }
    let nearest = outputs
        .iter()
        .min_by(|a, b| gap(rect, a.area).total_cmp(&gap(rect, b.area)))?;
    let usable = nearest.usable;
    let there = Point::new(
        usable.left() + rect.left() - gone.left(),
        usable.top() + rect.top() - gone.top(),
    );
    let at = Rect::new(there, rect.size()).ok()?.kept_inside(&usable);
    Some((at.origin(), *nearest))
}

/// The place in `outputs` of the one nearest to `rect`: of those it is on, the one that holds
/// most of it. `None`: there is none.
pub(super) fn nearest(rect: Rect<f64, GlobalLogical>, outputs: &[OutputArea]) -> Option<usize> {
    let nearest = outputs.iter().enumerate().min_by(|(_, a), (_, b)| {
        let nearer = gap(rect, a.area).total_cmp(&gap(rect, b.area));
        nearer.then_with(|| held(rect, b.area).total_cmp(&held(rect, a.area)))
    });
    nearest.map(|(n, _)| n)
}

/// Where a window that comes while its output is away goes, whose frame was `rect` on that
/// output (its rectangle then: `away`): where it was if one of `outputs` reaches it there, else
/// as [`rehomed`]. With the place in `outputs` of the output it goes onto; `None`: there is
/// none.
pub(super) fn taken_in(
    rect: Rect<f64, GlobalLogical>,
    away: Rect<f64, GlobalLogical>,
    outputs: &[OutputArea],
) -> Option<(usize, Rect<f64, GlobalLogical>)> {
    let at =
        rehomed(rect, away, outputs).map_or_else(|| followed(rect, None, outputs), |(at, _)| at);
    let rect = Rect::new(at, rect.size()).unwrap_or(rect);
    nearest(rect, outputs).map(|n| (n, rect))
}

/// How much of `rect` is on the output of rectangle `area`.
fn held(rect: Rect<f64, GlobalLogical>, area: Rect<f64, GlobalLogical>) -> f64 {
    let shared = rect.intersection(&area);
    shared.map_or(0.0, |shared| shared.width() * shared.height())
}

/// Whether the window of frame `rect` is on the output of rectangle `area`: the output holds
/// [`REACH`] of it each way (or all of it, where it is smaller).
fn reaches(rect: Rect<f64, GlobalLogical>, area: Rect<f64, GlobalLogical>) -> bool {
    rect.intersection(&area).is_some_and(|shared| {
        shared.width() >= rect.width().min(REACH) && shared.height() >= rect.height().min(REACH)
    })
}

/// How far apart the two rectangles are (0 where they touch or overlap).
fn gap(a: Rect<f64, GlobalLogical>, b: Rect<f64, GlobalLogical>) -> f64 {
    let x = (b.left() - a.right()).max(a.left() - b.right()).max(0.0);
    let y = (b.top() - a.bottom()).max(a.top() - b.bottom()).max(0.0);
    x.hypot(y)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_anim::Curve;
    use koke_geom::{
        GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform, validate_layout,
    };
    use koke_policy::contract::{ChangeReason, Event};
    use koke_time::Clock as _;
    use smithay::output::{Output, PhysicalProperties, Subpixel};

    use crate::app::clock::MonotonicClock;
    use crate::app::clock::pinned::Pin;
    use crate::app::policy::bridge::{Effect, policy_window};
    use crate::app::profiles::{OutputSettings, OutputWishes, Overrides, Profiles};
    use crate::fx::{EffectKind, TransitionSpec};
    use crate::input::OutputId;
    use crate::output::configure::{Head, HeadId, HeadIdentity, Mode};
    use crate::output::render_state::show_frame;
    use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
    use crate::testkit::fixture::{Fixture, OutputSpec};
    use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
    use crate::wm::ops::{WindowMode, WmOp};
    use crate::wm::{Home, WindowId};

    fn frame(
        origin: (i32, i32),
        mode: (i32, i32),
        scale: u32,
        transform: Transform,
    ) -> OutputFrame {
        OutputFrame::new(
            Point::new(origin.0, origin.1),
            Size::new(mode.0, mode.1).expect("a valid size"),
            Scale120::from_wire(scale).expect("a valid scale"),
            transform,
        )
        .expect("a valid frame")
    }

    /// Windows are placed in the frame the backend hands over with its output, then in each
    /// frame it hands over as the output changes, whatever the Smithay `Output` says (here
    /// the fixture's 1280x800 at scale 1 throughout): the state never reads it back.
    #[test]
    fn the_output_frame_is_the_frame_the_backend_handed_over() {
        let mut fixture = Fixture::new().expect("a fixture");
        let id = fixture.output_id();
        let first = frame((0, 0), (64, 48), 120, Transform::Normal);

        fixture.state_mut().output_changed(id, first);
        assert_eq!(fixture.state().output_frame(id), Some(first));

        let second = frame((100, 50), (690, 345), 368, Transform::_90);
        fixture.state_mut().output_changed(id, second);
        assert_eq!(fixture.state().output_frame(id), Some(second));
    }

    /// An output the backend adds gets its own id; the first one stays as it was.
    #[test]
    fn an_added_output_gets_a_new_id() {
        let mut fixture = Fixture::new().expect("a fixture");
        let output = Output::new(
            "second".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "second".into(),
                serial_number: String::new(),
            },
        );
        let second = frame((1280, 0), (1920, 1080), 120, Transform::Normal);

        let id = fixture.state_mut().add_output(output, second, HeadId(1));

        assert_ne!(id, fixture.output_id());
        assert_eq!(fixture.state().output_frame(id), Some(second));
        assert_eq!(
            fixture.state().output_frame(fixture.output_id()),
            Some(frame((0, 0), (1280, 800), 120, Transform::Normal))
        );
    }

    /// The two-output fixture puts its outputs side by side in global logical space: the
    /// left one, 1920x1200 at 1.5, is 1280 wide, so the right one starts at x = 1280.
    #[test]
    fn the_two_output_fixture_puts_its_outputs_side_by_side() {
        let fixture = Fixture::two_outputs().expect("a fixture");

        let rects: Vec<Rect<i32, GlobalLogical>> = fixture
            .output_ids()
            .into_iter()
            .map(|id| {
                let frame = fixture.state().output_frame(id).expect("a frame");
                frame.logical_rect()
            })
            .collect();

        let rect = |x: i32| {
            Rect::new(Point::new(x, 0), Size::new(1280, 800).expect("a size")).expect("a rect")
        };
        assert_eq!(rects, [rect(0), rect(1280)]);
        assert_eq!(fixture.output_ids()[0], fixture.output_id(), "the first");
    }

    /// A client of a fractional output sees its scale rounded up, draws at that, and
    /// kokeWM shrinks its buffers.
    #[test]
    fn clients_see_a_fractional_output_scale_rounded_up() {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.change_output(frame((0, 0), (1280, 800), 180, Transform::Normal));

        let client = fixture.connect().expect("a client");

        assert_eq!(client.output_scale(), Some(2));
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
        Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
    }

    /// The monitor of the fixture's output `n` (from 1), as the state knows it.
    fn fixture_monitor(n: u32) -> HeadIdentity {
        HeadIdentity {
            make: "kokeWM".into(),
            model: "fixture".into(),
            serial: String::new(),
            connector: format!("fixture-{n}"),
        }
    }

    /// The fixture's only window.
    fn only_window(fixture: &Fixture) -> WindowId {
        let windows = fixture.state().windows();
        assert_eq!(windows.len(), 1, "one window");
        windows.iter().map(|(id, _)| id).next().expect("one window")
    }

    /// Where the fixture's only window's frame is.
    fn only_rect(fixture: &Fixture) -> Rect<f64, GlobalLogical> {
        fixture.state().windows().world().windows[0].rect
    }

    /// The two-output fixture (left 1.5, right 1; each 1280x800 logical) with a client whose
    /// one 64x48 window is at `at`.
    fn window_at(at: (f64, f64)) -> (Fixture, TestClient, ClientToplevel) {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Zero, |_, _| Ok(()))
            .expect("a mapped toplevel");
        let id = only_window(&fixture);
        let size = only_rect(&fixture).size();
        let place = Rect::new(Point::new(at.0, at.1), size).expect("a rect");
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, place)));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        (fixture, client, toplevel)
    }

    /// Removing an output moves the windows it held onto the remaining one (m2-plan 3.13,
    /// B1): where they were on the gone output, kept inside the remaining one; each
    /// remembers where it was (its home), and the policy is told it was moved.
    #[test]
    fn removing_an_output_moves_its_windows_onto_the_remaining_one() {
        let (mut fixture, mut client, toplevel) = window_at((1300.0, 100.0));
        assert_eq!(client.entered_output_names(toplevel), ["fixture-2"]);
        let right = fixture.output_ids()[1];

        fixture.remove_output(right);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(20.0, 100.0, 64.0, 48.0));
        assert_eq!(client.entered_output_names(toplevel), ["fixture-1"]);
        let world = fixture.state().windows().world();
        assert_eq!(
            world.windows[0].home,
            Some(Home::left(
                fixture_monitor(2),
                rect(1280.0, 0.0, 1280.0, 800.0),
                rect(1300.0, 100.0, 64.0, 48.0),
                WindowMode::Normal,
                None,
            ))
        );
        let id = policy_window(only_window(&fixture));
        assert!(
            fixture.state().policy_events().iter().any(|event| matches!(
                event,
                Event::WindowChanged { info, reason: ChangeReason::Rehomed, snap_zone: None, overview: None } if info.id == id
            )),
            "the policy is told"
        );
    }

    /// A window that would reach past the remaining output there is kept inside it.
    #[test]
    fn a_window_moved_off_a_removed_output_is_kept_inside_the_remaining_one() {
        let (mut fixture, mut client, _) = window_at((2500.0, 780.0));
        let right = fixture.output_ids()[1];

        fixture.remove_output(right);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(1216.0, 752.0, 64.0, 48.0));
    }

    /// A window that still reaches a remaining output (32 x 32 logical pixels of it) stays
    /// where it is.
    #[test]
    fn a_window_that_reaches_a_remaining_output_stays() {
        let (mut fixture, mut client, toplevel) = window_at((1240.0, 100.0));
        let right = fixture.output_ids()[1];

        fixture.remove_output(right);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(1240.0, 100.0, 64.0, 48.0));
        assert_eq!(fixture.state().windows().world().windows[0].home, None);
        assert_eq!(client.entered_output_names(toplevel), ["fixture-1"]);
    }

    /// Where windows go off a gone output: onto the nearest output left, kept inside it; a
    /// window that still reaches an output left (32 x 32 of it), or that was not on the gone
    /// output, stays.
    #[test]
    fn where_a_window_goes_off_a_gone_output() {
        let area = |x: f64| super::OutputArea {
            area: rect(x, 0.0, 1000.0, 800.0),
            usable: rect(x, 0.0, 1000.0, 800.0),
        };
        let gone = rect(1000.0, 0.0, 1000.0, 800.0);
        let left_and_right = [area(0.0), area(2000.0)];
        let at = |r| super::rehomed(r, gone, &left_and_right).map(|(at, _)| at);

        assert_eq!(
            at(rect(1100.0, 10.0, 100.0, 100.0)),
            Some(Point::new(100.0, 10.0)),
            "nearer the left one"
        );
        assert_eq!(
            at(rect(1900.0, 780.0, 60.0, 60.0)),
            Some(Point::new(2900.0, 740.0)),
            "nearer the right one, kept inside it"
        );
        assert_eq!(
            at(rect(1500.0, 10.0, 1500.0, 900.0)),
            None,
            "it reaches the right one"
        );
        assert_eq!(
            at(rect(990.0, 10.0, 40.0, 40.0)),
            Some(Point::new(0.0, 10.0)),
            "10 of a window 40 wide"
        );
        assert_eq!(
            at(rect(100.0, 900.0, 40.0, 40.0)),
            None,
            "not on the gone output"
        );
        assert_eq!(
            super::rehomed(rect(1100.0, 10.0, 1200.0, 900.0), gone, &[area(0.0)]).map(|(at, _)| at),
            Some(Point::new(0.0, 0.0)),
            "larger than the output: at its corner"
        );
    }

    /// A monitor's Smithay output as a backend makes it, showing `frame`: named after its
    /// connector `name`.
    fn monitor(name: &str, frame: &OutputFrame) -> Output {
        let output = Output::new(
            name.into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "fixture".into(),
                serial_number: String::new(),
            },
        );
        show_frame(&output, frame);
        output
    }

    /// m2-plan 3.25 (O4): when the last output goes, the windows stay in its place, each
    /// remembering it as its home, and the policy is told; the next output to come takes
    /// them, where they were on the gone one (here far from it); and the policy brings each
    /// home once the monitor of its home is back.
    #[test]
    fn without_outputs_the_windows_wait_in_the_last_ones_place() {
        let (mut fixture, mut client, toplevel) = window_at((1300.0, 100.0));
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        let right_frame = fixture.state().output_frame(right).expect("a frame");
        assert!(fixture.state_mut().remove_output(left));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(fixture.state().windows().world().windows[0].home, None);
        let told = fixture.state().policy_events().len();

        assert!(fixture.state_mut().remove_output(right));
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(
            only_rect(&fixture),
            rect(1300.0, 100.0, 64.0, 48.0),
            "it stays"
        );
        let home = Some(Home::left(
            fixture_monitor(2),
            rect(1280.0, 0.0, 1280.0, 800.0),
            rect(1300.0, 100.0, 64.0, 48.0),
            WindowMode::Normal,
            None,
        ));
        assert_eq!(fixture.state().windows().world().windows[0].home, home);
        assert!(client.entered_output_names(toplevel).is_empty());
        let id = policy_window(only_window(&fixture));
        assert!(
            fixture.state().policy_events()[told..]
                .iter()
                .any(|event| matches!(
                    event,
                    Event::WindowChanged { info, reason: ChangeReason::Rehomed, snap_zone: None, overview: None } if info.id == id
                )),
            "the policy is told"
        );

        let elsewhere = frame((5000, 0), (1920, 1080), 120, Transform::Normal);
        fixture
            .state_mut()
            .add_output(monitor("fixture-3", &elsewhere), elsewhere, HeadId(3));
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(5020.0, 100.0, 64.0, 48.0));
        assert_eq!(
            fixture.state().windows().world().windows[0].home,
            home,
            "its home is kept"
        );

        fixture
            .state_mut()
            .add_output(monitor("fixture-2", &right_frame), right_frame, HeadId(2));
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(1300.0, 100.0, 64.0, 48.0), "home");
        assert_eq!(fixture.state().windows().world().windows[0].home, None);
    }

    /// A window mapped while no output is left (the policy puts it at the origin) is taken
    /// by the next output to come too, at its corner.
    #[test]
    fn a_window_mapped_without_outputs_goes_to_the_next_output() {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        for id in fixture.output_ids() {
            assert!(fixture.state_mut().remove_output(id));
        }
        let mut client = fixture.connect().expect("a client");
        fixture
            .map_toplevel_with(&mut client, ShmContents::Zero, |_, _| Ok(()))
            .expect("a mapped toplevel");
        assert_eq!(only_rect(&fixture).origin(), Point::new(0.0, 0.0));

        let elsewhere = frame((5000, 300), (1920, 1080), 120, Transform::Normal);
        fixture
            .state_mut()
            .add_output(monitor("fixture-3", &elsewhere), elsewhere, HeadId(3));
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture).origin(), Point::new(5000.0, 300.0));
        assert_eq!(fixture.state().windows().world().windows[0].home, None);
    }

    /// When the monitor comes back, the window goes home (the policy's part, FloatingPolicy
    /// here).
    #[test]
    fn a_window_goes_home_when_its_monitor_comes_back() {
        let (mut fixture, mut client, _) = window_at((1300.0, 100.0));
        let right = fixture.output_ids()[1];
        let frame = fixture.state().output_frame(right).expect("a frame");
        fixture.remove_output(right);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let output = Output::new(
            "fixture-2".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "fixture".into(),
                serial_number: String::new(),
            },
        );
        fixture.state_mut().add_output(output, frame, HeadId(1));
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(1300.0, 100.0, 64.0, 48.0));
        assert_eq!(fixture.state().windows().world().windows[0].home, None);
    }

    /// Acknowledges the latest configure of `toplevel` and commits a buffer of its size.
    fn take_configured_size(client: &mut TestClient, toplevel: ClientToplevel) {
        let (serial, configure) = *client.configures(toplevel).last().expect("a configure");
        let (width, height) = configure.size;
        client.ack_configure(toplevel, serial).expect("acked");
        client
            .attach_shm(toplevel, ShmContents::SizedPattern { width, height })
            .expect("committed");
    }

    /// Unplugs the two-output fixture's right output (fixture-2), and returns how to plug it
    /// back: its frame.
    fn unplug_right(fixture: &mut Fixture, client: &mut TestClient) -> OutputFrame {
        let right = fixture.output_ids()[1];
        let frame = fixture.state().output_frame(right).expect("a frame");
        fixture.remove_output(right);
        fixture.roundtrip(client).expect("a roundtrip");
        frame
    }

    /// Plugs fixture-2 back, in `frame`.
    fn replug_right(fixture: &mut Fixture, client: &mut TestClient, frame: OutputFrame) {
        fixture
            .state_mut()
            .add_output(monitor("fixture-2", &frame), frame, HeadId(1));
        fixture.roundtrip(client).expect("a roundtrip");
    }

    fn home_of(fixture: &Fixture) -> Option<Home> {
        fixture.state().windows().world().windows[0].home.clone()
    }

    /// m7 dog2 (the user's wish U, 2026-11-16: back where it was, as macOS does; U1): a
    /// window moved off its monitor and moved again on the output it went to keeps its home,
    /// and goes back where it was when the monitor comes back.
    #[test]
    fn a_window_moved_while_its_monitor_is_away_goes_home() {
        let (mut fixture, mut client, _) = window_at((1300.0, 100.0));
        let frame = unplug_right(&mut fixture, &mut client);
        let id = only_window(&fixture);
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, rect(400.0, 300.0, 64.0, 48.0))));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(home_of(&fixture).is_some(), "kept on the neighbor");

        replug_right(&mut fixture, &mut client, frame);

        assert_eq!(only_rect(&fixture), rect(1300.0, 100.0, 64.0, 48.0));
        assert_eq!(home_of(&fixture), None, "home");
    }

    /// U1 and the restore: a maximized window keeps its home through the refit on the
    /// neighbor, goes back maximized, and its unmaximize puts it where it was on its monitor.
    #[test]
    fn a_maximized_window_goes_home_maximized_and_unmaximizes_on_its_monitor() {
        let (mut fixture, mut client, toplevel) = window_at((1300.0, 100.0));
        let id = only_window(&fixture);
        client.set_maximized(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(1280.0, 0.0, 1280.0, 800.0));

        let frame = unplug_right(&mut fixture, &mut client);
        assert_eq!(only_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
        assert!(home_of(&fixture).is_some(), "kept through the refit");

        replug_right(&mut fixture, &mut client, frame);
        assert_eq!(only_rect(&fixture), rect(1280.0, 0.0, 1280.0, 800.0));
        assert_eq!(
            fixture.state().windows().mode(id),
            Some(WindowMode::Maximized)
        );
        assert_eq!(home_of(&fixture), None);

        client.unset_maximized(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(1300.0, 100.0, 64.0, 48.0));
    }

    /// U1 (R4): a fullscreen window keeps its home through the cover of the neighbor, covers
    /// its monitor again when it comes back, and leaves fullscreen where it was there.
    #[test]
    fn a_fullscreen_window_keeps_its_home_and_covers_its_monitor_again() {
        let (mut fixture, mut client, toplevel) = window_at((1300.0, 100.0));
        let id = only_window(&fixture);
        client.set_fullscreen(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(1280.0, 0.0, 1280.0, 800.0));

        let frame = unplug_right(&mut fixture, &mut client);
        assert_eq!(only_rect(&fixture), rect(0.0, 0.0, 1280.0, 800.0));
        assert!(home_of(&fixture).is_some(), "kept through the cover");

        replug_right(&mut fixture, &mut client, frame);
        assert_eq!(only_rect(&fixture), rect(1280.0, 0.0, 1280.0, 800.0));
        assert_eq!(
            fixture.state().windows().mode(id),
            Some(WindowMode::Fullscreen)
        );
        assert_eq!(home_of(&fixture), None);

        client.unset_fullscreen(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(1300.0, 100.0, 64.0, 48.0));
    }

    /// The restore moves with the window it was off: unmaximized on the neighbor, the
    /// window is on the neighbor, where it was on its monitor.
    #[test]
    fn the_unmaximize_on_the_neighbor_stays_on_an_output() {
        let (mut fixture, mut client, toplevel) = window_at((1300.0, 100.0));
        client.set_maximized(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        unplug_right(&mut fixture, &mut client);

        client.unset_maximized(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(20.0, 100.0, 64.0, 48.0));
        assert!(home_of(&fixture).is_some(), "still away from home");
    }

    /// U2: a monitor that comes back at another scale (2: 640x400 logical) takes its window
    /// back inside it, as far from its corner as fits.
    #[test]
    fn a_monitor_back_at_another_scale_or_place_takes_its_windows_inside() {
        let (mut fixture, mut client, _) = window_at((2400.0, 700.0));
        unplug_right(&mut fixture, &mut client);

        let at_two = frame((1280, 0), (1280, 800), 240, Transform::Normal);
        replug_right(&mut fixture, &mut client, at_two);

        assert_eq!(only_rect(&fixture), rect(1856.0, 352.0, 64.0, 48.0));
        assert_eq!(home_of(&fixture), None);
    }

    /// A window opened while the monitor is away has no home: it stays where it is when the
    /// monitor comes back; the one moved off goes home.
    #[test]
    fn a_window_opened_while_the_monitor_is_away_stays() {
        let (mut fixture, mut client, _) = window_at((1300.0, 100.0));
        let moved = only_window(&fixture);
        let frame = unplug_right(&mut fixture, &mut client);
        fixture
            .map_toplevel_with(&mut client, ShmContents::Zero, |_, _| Ok(()))
            .expect("a mapped toplevel");
        let opened = fixture
            .state()
            .windows()
            .iter()
            .map(|(id, _)| id)
            .find(|&id| id != moved)
            .expect("the new window");
        let there = fixture.state().windows().rect(opened).expect("placed");
        assert_eq!(fixture.state().windows().home(opened), None);

        replug_right(&mut fixture, &mut client, frame);

        let windows = fixture.state().windows();
        assert_eq!(windows.rect(opened), Some(there), "it stays");
        assert_eq!(windows.rect(moved), Some(rect(1300.0, 100.0, 64.0, 48.0)));
    }

    /// Three outputs of 1280x800 at 1, fixture-1 to fixture-3, with a client whose one 64x48
    /// window is at `at`.
    fn three_outputs_window_at(at: (f64, f64)) -> (Fixture, TestClient, ClientToplevel) {
        let spec = OutputSpec {
            mode: (1280, 800),
            scale: 120,
        };
        let mut fixture = Fixture::with_outputs(&[spec; 3]).expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let toplevel = fixture
            .map_toplevel_with(&mut client, ShmContents::Zero, |_, _| Ok(()))
            .expect("a mapped toplevel");
        let id = only_window(&fixture);
        let size = only_rect(&fixture).size();
        let place = Rect::new(Point::new(at.0, at.1), size).expect("a rect");
        fixture
            .state_mut()
            .apply_effect(Effect::Wm(WmOp::Place(id, place)));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        (fixture, client, toplevel)
    }

    /// U1: a window moved off fixture-3, then off fixture-2 it went to, keeps its first
    /// home: fixture-2 coming back leaves it, fixture-3 coming back takes it home.
    #[test]
    fn a_second_unplug_keeps_the_first_home() {
        let (mut fixture, mut client, _) = three_outputs_window_at((2600.0, 100.0));
        let [_, middle, right] = fixture.output_ids()[..] else {
            panic!("three outputs");
        };
        let middle_frame = fixture.state().output_frame(middle).expect("a frame");
        let right_frame = fixture.state().output_frame(right).expect("a frame");
        fixture.remove_output(right);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(1320.0, 100.0, 64.0, 48.0));
        fixture.remove_output(middle);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(40.0, 100.0, 64.0, 48.0));

        fixture.state_mut().add_output(
            monitor("fixture-2", &middle_frame),
            middle_frame,
            HeadId(1),
        );
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            only_rect(&fixture),
            rect(40.0, 100.0, 64.0, 48.0),
            "not home"
        );
        assert_eq!(
            home_of(&fixture).map(|home| home.head().clone()),
            Some(fixture_monitor(3))
        );

        fixture
            .state_mut()
            .add_output(monitor("fixture-3", &right_frame), right_frame, HeadId(2));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(2600.0, 100.0, 64.0, 48.0), "home");
        assert_eq!(home_of(&fixture), None);
    }

    /// The user's Q2 (source U: what was moved to another monitor by hand stays): a window
    /// moved off fixture-2 onto fixture-1 and dragged by the user onto fixture-3 stays on
    /// fixture-3 when fixture-2 comes back.
    #[test]
    fn a_window_moved_by_hand_to_a_third_output_stays_there_after_the_replug() {
        let (mut fixture, mut client, _) = three_outputs_window_at((1300.0, 100.0));
        let middle = fixture.output_ids()[1];
        let middle_frame = fixture.state().output_frame(middle).expect("a frame");
        fixture.remove_output(middle);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(20.0, 100.0, 64.0, 48.0));

        fixture.key(KEY_LEFTMETA, true);
        fixture.pointer_at(40.0, 120.0);
        fixture.button(BTN_LEFT, true);
        fixture.key(KEY_LEFTMETA, false);
        fixture.pointer_at(2700.0, 300.0);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(2680.0, 280.0, 64.0, 48.0));
        assert_eq!(home_of(&fixture), None, "dropped onto another output");

        fixture.state_mut().add_output(
            monitor("fixture-2", &middle_frame),
            middle_frame,
            HeadId(1),
        );
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            only_rect(&fixture),
            rect(2680.0, 280.0, 64.0, 48.0),
            "it stays"
        );
    }

    /// Acknowledges the configure of `toplevel` that came since the `seen` ones, if one did,
    /// taking its size.
    fn take_new_configure(client: &mut TestClient, toplevel: ClientToplevel, seen: &mut usize) {
        let now = client.configures(toplevel).len();
        if now > *seen {
            *seen = now;
            take_configured_size(client, toplevel);
        }
    }

    /// m7 dog2 verify (J-8118): the neighbor slid into the place of the monitor that went
    /// (O2b packs the heads), and the monitor comes back there before the neighbor moves out
    /// of its way (tty adds the head, then lays the others out again). While the two hold the
    /// window equally, neither kokeWM's refit or cover of it on the neighbor nor the policy's
    /// place of it home settles its home; laid out, the window goes home in its mode.
    #[test]
    fn a_window_goes_home_to_its_monitor_back_where_the_neighbor_slid() {
        for (mode, home) in [
            (WindowMode::Normal, rect(100.0, 100.0, 64.0, 48.0)),
            (WindowMode::Maximized, rect(0.0, 0.0, 1280.0, 800.0)),
            (WindowMode::Fullscreen, rect(0.0, 0.0, 1280.0, 800.0)),
        ] {
            let (mut fixture, mut client, toplevel) = window_at((100.0, 100.0));
            let mut seen = client.configures(toplevel).len();
            let mut settle = |fixture: &mut Fixture, client: &mut TestClient| {
                fixture.roundtrip(client).expect("a roundtrip");
                take_new_configure(client, toplevel, &mut seen);
                fixture.roundtrip(client).expect("a roundtrip");
            };
            match mode {
                WindowMode::Maximized => client.set_maximized(toplevel).expect("a request"),
                WindowMode::Fullscreen => client.set_fullscreen(toplevel).expect("a request"),
                WindowMode::Normal => {}
            }
            settle(&mut fixture, &mut client);
            let [left, right] = fixture.output_ids()[..] else {
                panic!("two outputs");
            };
            let left_frame = fixture.state().output_frame(left).expect("a frame");
            let right_at = |x: i32| frame((x, 0), (1280, 800), 120, Transform::Normal);
            fixture.remove_output(left);
            settle(&mut fixture, &mut client);
            fixture.state_mut().outputs_changed(&[(right, right_at(0))]);
            settle(&mut fixture, &mut client);
            assert!(home_of(&fixture).is_some(), "{mode:?}: away");

            let back = fixture.state_mut().add_output(
                monitor("fixture-1", &left_frame),
                left_frame,
                HeadId(0),
            );
            settle(&mut fixture, &mut client);
            fixture
                .state_mut()
                .outputs_changed(&[(right, right_at(1280))]);
            settle(&mut fixture, &mut client);

            let id = only_window(&fixture);
            let windows = fixture.state().windows();
            assert_eq!(windows.output_of(id), Some(back), "{mode:?}");
            assert_eq!(windows.mode(id), Some(mode), "{mode:?}");
            assert_eq!(only_rect(&fixture), home, "{mode:?}");
            assert_eq!(home_of(&fixture), None, "{mode:?}");
        }
    }

    /// CXM3-1: a maximized or fullscreen window moved off the left monitor onto the
    /// right one, which the layout then moves into the left one's place (O2b packs the heads):
    /// what it goes back to from its mode moves with it, so leaving the mode puts it on the
    /// remaining output, where it was on its monitor; the first home is kept.
    #[test]
    fn leaving_a_mode_after_the_neighbor_slid_stays_on_the_remaining_output() {
        for mode in [WindowMode::Maximized, WindowMode::Fullscreen] {
            let (mut fixture, mut client, toplevel) = window_at((100.0, 100.0));
            let mut seen = client.configures(toplevel).len();
            let mut settle = |fixture: &mut Fixture, client: &mut TestClient| {
                fixture.roundtrip(client).expect("a roundtrip");
                take_new_configure(client, toplevel, &mut seen);
                fixture.roundtrip(client).expect("a roundtrip");
            };
            match mode {
                WindowMode::Maximized => client.set_maximized(toplevel).expect("a request"),
                _ => client.set_fullscreen(toplevel).expect("a request"),
            }
            settle(&mut fixture, &mut client);
            let [left, right] = fixture.output_ids()[..] else {
                panic!("two outputs");
            };
            fixture.remove_output(left);
            settle(&mut fixture, &mut client);
            let home = home_of(&fixture).expect("away from home");
            let at_zero = frame((0, 0), (1280, 800), 120, Transform::Normal);
            fixture.state_mut().outputs_changed(&[(right, at_zero)]);
            settle(&mut fixture, &mut client);
            assert_eq!(
                only_rect(&fixture),
                rect(0.0, 0.0, 1280.0, 800.0),
                "{mode:?}"
            );

            match mode {
                WindowMode::Maximized => client.unset_maximized(toplevel).expect("a request"),
                _ => client.unset_fullscreen(toplevel).expect("a request"),
            }
            settle(&mut fixture, &mut client);
            assert_eq!(
                only_rect(&fixture),
                rect(100.0, 100.0, 64.0, 48.0),
                "{mode:?}"
            );
            assert_eq!(home_of(&fixture), Some(home), "{mode:?}: the first home");
        }
    }

    /// CXM3-1: the output under a maximized window shrinks (a scale change): what it goes back
    /// to from its maximize is kept inside the output.
    #[test]
    fn a_restore_the_shrunk_output_no_longer_holds_is_kept_inside_it() {
        let (mut fixture, mut client, toplevel) = window_at((1100.0, 700.0));
        client.set_maximized(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let frames = left_at_two(&fixture);
        fixture.change_outputs(&frames);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(0.0, 0.0, 960.0, 600.0));

        client.unset_maximized(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_configured_size(&mut client, toplevel);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(896.0, 552.0, 64.0, 48.0));
    }

    /// Three outputs, fixture-3 unplugged (the window moved off it onto fixture-2, at
    /// (1320, 100)); the user Super-drags the window, held `grab` px from its left, to the top
    /// edge of an output at `x` and lets go there (a drop that maximizes: ADR-022 decision
    /// 11). Returns how to plug fixture-3 back: its frame; and the configures seen.
    fn dropped_at_the_top_edge(
        grab: f64,
        x: f64,
    ) -> (Fixture, TestClient, ClientToplevel, OutputFrame, usize) {
        let (mut fixture, mut client, toplevel) = three_outputs_window_at((2600.0, 100.0));
        let mut seen = client.configures(toplevel).len();
        let right = fixture.output_ids()[2];
        let right_frame = fixture.state().output_frame(right).expect("a frame");
        fixture.remove_output(right);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(1320.0, 100.0, 64.0, 48.0));

        fixture.key(KEY_LEFTMETA, true);
        fixture.pointer_at(1320.0 + grab, 120.0);
        fixture.button(BTN_LEFT, true);
        fixture.key(KEY_LEFTMETA, false);
        fixture.pointer_at(x - 30.0, 200.0);
        fixture.pointer_at(x, 0.0);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_new_configure(&mut client, toplevel, &mut seen);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        (fixture, client, toplevel, right_frame, seen)
    }

    /// m7 dog2 verify (Q2, J-8119): dropped at fixture-2's top edge with its body mostly over
    /// fixture-1, the window is maximized on fixture-2, the output it was on: it keeps its
    /// home, and goes home maximized when fixture-3 comes back.
    #[test]
    fn a_drop_maximizing_on_the_neighbor_keeps_the_home() {
        let (mut fixture, mut client, toplevel, right_frame, mut seen) =
            dropped_at_the_top_edge(50.0, 1290.0);
        let id = only_window(&fixture);
        let middle = fixture.output_ids()[1];
        let windows = fixture.state().windows();
        assert_eq!(windows.mode(id), Some(WindowMode::Maximized));
        assert_eq!(windows.output_of(id), Some(middle));
        assert!(
            home_of(&fixture).is_some(),
            "maximized on the output it was on"
        );

        let back = fixture.state_mut().add_output(
            monitor("fixture-3", &right_frame),
            right_frame,
            HeadId(2),
        );
        fixture.roundtrip(&mut client).expect("a roundtrip");
        take_new_configure(&mut client, toplevel, &mut seen);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let windows = fixture.state().windows();
        assert_eq!(windows.output_of(id), Some(back), "home");
        assert_eq!(windows.mode(id), Some(WindowMode::Maximized));
        assert_eq!(home_of(&fixture), None);
    }

    /// m7 dog2 verify (Q2, J-8119): dropped at fixture-1's top edge with its body mostly over
    /// fixture-2, the window is maximized on fixture-1, another output: its home goes, and it
    /// stays there when fixture-3 comes back.
    #[test]
    fn a_drop_maximizing_onto_another_output_drops_the_home() {
        let (mut fixture, mut client, _, right_frame, _) = dropped_at_the_top_edge(10.0, 1270.0);
        let id = only_window(&fixture);
        let first = fixture.output_ids()[0];
        let windows = fixture.state().windows();
        assert_eq!(windows.mode(id), Some(WindowMode::Maximized));
        assert_eq!(windows.output_of(id), Some(first));
        assert_eq!(home_of(&fixture), None, "maximized onto another output");

        fixture
            .state_mut()
            .add_output(monitor("fixture-3", &right_frame), right_frame, HeadId(2));
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(
            fixture.state().windows().output_of(id),
            Some(first),
            "it stays"
        );
    }

    /// m7 dog2 verify (J-8120): the monitor goes while the user drags a window on it; kokeWM
    /// moves the window onto the neighbor with its home, and the drop there keeps it: the
    /// output the drag began on is gone, and the user took the window to no other output.
    #[test]
    fn a_drop_after_the_monitor_went_during_the_drag_keeps_the_home() {
        let (mut fixture, mut client, _) = window_at((1300.0, 100.0));
        fixture.key(KEY_LEFTMETA, true);
        fixture.pointer_at(1320.0, 120.0);
        fixture.button(BTN_LEFT, true);
        fixture.key(KEY_LEFTMETA, false);
        fixture.pointer_at(1360.0, 150.0);
        unplug_right(&mut fixture, &mut client);
        assert!(home_of(&fixture).is_some(), "moved off");

        fixture.pointer_at(400.0, 300.0);
        fixture.button(BTN_LEFT, false);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let id = only_window(&fixture);
        let left = fixture.output_ids()[0];
        assert_eq!(fixture.state().windows().output_of(id), Some(left));
        assert!(home_of(&fixture).is_some(), "kept");
    }

    /// The two-output fixture's frames after its left output went from 1.5 to 2: 960x600
    /// logical, the right one packed against it at x = 960.
    fn left_at_two(fixture: &Fixture) -> Vec<(crate::input::OutputId, OutputFrame)> {
        let [left, right] = fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        vec![
            (left, frame((0, 0), (1920, 1200), 240, Transform::Normal)),
            (right, frame((960, 0), (1280, 800), 120, Transform::Normal)),
        ]
    }

    /// m2-plan O2b (design 6.8): a scale change that moves another output in the layout
    /// moves the windows on that output with it: each keeps its place on its output.
    #[test]
    fn windows_follow_their_output_when_the_layout_moves_it() {
        let (mut fixture, mut client, toplevel) = window_at((1300.0, 100.0));

        let frames = left_at_two(&fixture);
        fixture.change_outputs(&frames);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(980.0, 100.0, 64.0, 48.0));
        assert_eq!(client.entered_output_names(toplevel), ["fixture-2"]);
        assert_eq!(fixture.state().windows().world().windows[0].home, None);
    }

    /// A window its own output no longer reaches after the output got smaller under it is
    /// kept inside that output, though another output is where it was.
    #[test]
    fn a_window_its_output_no_longer_reaches_is_kept_inside_it() {
        let (mut fixture, mut client, toplevel) = window_at((1200.0, 700.0));

        let frames = left_at_two(&fixture);
        fixture.change_outputs(&frames);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(896.0, 552.0, 64.0, 48.0));
        assert_eq!(client.entered_output_names(toplevel), ["fixture-1"]);
    }

    /// A window on no output that still reaches none after a change of the layout goes onto
    /// the nearest output, kept inside it.
    #[test]
    fn a_window_on_no_output_goes_onto_the_nearest_after_a_change() {
        let (mut fixture, mut client, toplevel) = window_at((3000.0, 100.0));

        let frames = left_at_two(&fixture);
        fixture.change_outputs(&frames);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(2176.0, 100.0, 64.0, 48.0));
        assert_eq!(client.entered_output_names(toplevel), ["fixture-2"]);
    }

    /// A window moved off a monitor that went keeps where it was (its home) when a change of
    /// the layout moves it again.
    #[test]
    fn a_window_keeps_its_home_when_the_layout_moves_it() {
        let (mut fixture, mut client, _) = window_at((2500.0, 780.0));
        let right = fixture.output_ids()[1];
        fixture.remove_output(right);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(only_rect(&fixture), rect(1216.0, 752.0, 64.0, 48.0));
        let left = fixture.output_ids()[0];

        fixture.change_outputs(&[(left, frame((0, 0), (1920, 1200), 240, Transform::Normal))]);
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(only_rect(&fixture), rect(896.0, 552.0, 64.0, 48.0));
        assert_eq!(
            fixture.state().windows().world().windows[0].home,
            Some(Home::left(
                fixture_monitor(2),
                rect(1280.0, 0.0, 1280.0, 800.0),
                rect(2500.0, 780.0, 64.0, 48.0),
                WindowMode::Normal,
                None,
            ))
        );
    }

    /// The heads of `Fixture::two_outputs` as a backend lists them, in its outputs' order.
    fn fixture_heads() -> Vec<Head> {
        [(1920, 1200), (1280, 800)]
            .into_iter()
            .zip(1..)
            .map(|((w, h), n)| Head {
                id: HeadId(n - 1),
                identity: fixture_monitor(n),
                modes: vec![Mode {
                    size: Size::new(w, h).expect("a size"),
                    refresh_mhz: 60_000,
                }],
            })
            .collect()
    }

    /// Lays the fixture's outputs out as `wishes` want them, as a backend does once the
    /// configuration is carried out: each output in its head's frame, all at once.
    fn lay_out(fixture: &mut Fixture, heads: &[Head], wishes: &OutputWishes) {
        let desired = wishes.desired(heads);
        let frames: Vec<_> = fixture
            .output_ids()
            .into_iter()
            .zip(heads)
            .map(|(id, head)| {
                let wanted = desired.get(head.id).expect("the head is wanted");
                (id, wanted.frame().expect("a frame"))
            })
            .collect();
        fixture.change_outputs(&frames);
    }

    /// Whether an output holds 32 x 32 logical pixels of `rect` (all of a smaller one):
    /// m2-plan 3.13's reach.
    fn reachable(rect: Rect<f64, GlobalLogical>, outputs: &[Rect<i32, GlobalLogical>]) -> bool {
        outputs.iter().any(|output| {
            let o = output.to_f64();
            let w = rect.right().min(o.right()) - rect.left().max(o.left());
            let h = rect.bottom().min(o.bottom()) - rect.top().max(o.top());
            w >= rect.width().min(32.0) && h >= rect.height().min(32.0)
        })
    }

    /// m2-plan O2b (L2): 1000 scale changes of either output, laid out as the backend does
    /// (resolved and packed, all outputs at once), leave the outputs without gaps or
    /// overlaps, every window reachable and the window manager's invariants whole; at the
    /// end each window's client is told the scale of the window's output.
    #[test]
    fn a_thousand_scale_changes_leave_no_gaps_and_every_window_reachable() {
        let mut fixture = Fixture::two_outputs().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let places = [
            (0.0, 0.0),
            (1240.0, 400.0),
            (1200.0, 740.0),
            (2480.0, 760.0),
            (1300.0, 20.0),
            (600.0, 300.0),
        ];
        let mut toplevels = Vec::new();
        for at in places {
            let toplevel = fixture
                .map_toplevel_with(&mut client, ShmContents::Zero, |client, toplevel| {
                    client.create_fractional_scale(toplevel)
                })
                .expect("a mapped toplevel");
            let id = fixture
                .state()
                .windows()
                .iter()
                .map(|(id, _)| id)
                .last()
                .expect("the new window");
            let size = fixture.state().windows().rect(id).expect("placed").size();
            let place = Rect::new(Point::new(at.0, at.1), size).expect("a rect");
            fixture
                .state_mut()
                .apply_effect(Effect::Wm(WmOp::Place(id, place)));
            toplevels.push((id, toplevel));
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let heads = fixture_heads();
        let mut wishes = OutputWishes::new(None, Profiles::default(), Overrides::default());
        let scales = [120, 150, 160, 180, 210, 240, 144, 135];
        let mut seed: u64 = 0x2545_f491_4f6c_dd1d;

        for churn in 0..1000 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let head = &heads[usize::from(seed >> 63 == 1)];
            let wire = scales[(seed >> 32) as usize % scales.len()];
            let settings = OutputSettings {
                scale: Some(Scale120::from_wire(wire).expect("a scale")),
                ..OutputSettings::default()
            };
            wishes = wishes.changed(&head.identity, settings);
            lay_out(&mut fixture, &heads, &wishes);
            if churn % 10 == 0 {
                fixture.roundtrip(&mut client).expect("a roundtrip");
            }

            let outputs: Vec<Rect<i32, GlobalLogical>> = fixture
                .output_ids()
                .into_iter()
                .map(|id| {
                    fixture
                        .state()
                        .output_frame(id)
                        .expect("a frame")
                        .logical_rect()
                })
                .collect();
            validate_layout(&outputs)
                .unwrap_or_else(|e| panic!("churn {churn}: {e:?} in {outputs:?}"));
            for &(id, _) in &toplevels {
                let rect = fixture.state().windows().rect(id).expect("placed");
                assert!(
                    reachable(rect, &outputs),
                    "churn {churn}: {rect:?} is on none of {outputs:?}"
                );
            }
            fixture
                .state()
                .windows()
                .verify_invariants()
                .unwrap_or_else(|e| panic!("churn {churn}: {e:?}"));
        }

        fixture.roundtrip(&mut client).expect("a roundtrip");
        for (id, toplevel) in toplevels {
            let output = fixture.state().window_output(id).expect("on an output");
            let scale = fixture
                .state()
                .output_frame(output)
                .expect("a frame")
                .scale();
            assert_eq!(
                client.preferred_scales(toplevel).fractional,
                Some(scale.wire().get()),
                "{id:?}"
            );
        }
    }

    // M8 R C4-3: a crossfade of a window on an output that goes, or changes its frame, ends;
    // the window is drawn where the outputs put it.

    /// How far a fullscreen's crossfade is when the window's output changes.
    #[derive(Clone, Copy, Debug)]
    enum Crossfading {
        /// Its seed waits for the client's commit of the cover's size.
        Seeded,
        /// The client took the cover: the crossfade runs.
        Running,
    }

    /// The window of `window_at((1300, 100))`, on the right output, made fullscreen by its
    /// client with a 10 s crossfade (fx's own seed: `crossfade_seeded` reads the renderer's
    /// textures for the old contents, which this fixture has not), its client taking the cover
    /// if `Running`; the clock pinned while the pin lives, so that neither the seed's wait nor
    /// the simulation's step runs out between the test's steps on a busy machine.
    fn fullscreen_crossfading(how: Crossfading) -> (Fixture, TestClient, WindowId, Pin) {
        let pin = Pin::at(MonotonicClock.now());
        let (mut fixture, mut client, toplevel) = window_at((1300.0, 100.0));
        let id = only_window(&fixture);
        client.set_fullscreen(toplevel).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let from = only_rect(&fixture);
        let spec = TransitionSpec {
            effect: EffectKind::Crossfade,
            duration: Duration::from_secs(10),
            curve: Curve::wf_linear(),
            params: None,
        };
        let seeded = fixture
            .state_mut()
            .fx
            .seed_crossfade(id, from, &spec, MonotonicClock.now());
        assert!(seeded.is_some(), "seeded");
        if matches!(how, Crossfading::Running) {
            take_configured_size(&mut client, toplevel);
            fixture.roundtrip(&mut client).expect("a roundtrip");
            let right = fixture.output_ids()[1];
            assert_ne!(
                drawn(&mut fixture, right, id),
                Some(rect(1280.0, 0.0, 1280.0, 800.0)),
                "it cross-fades into the cover"
            );
        }
        (fixture, client, id, pin)
    }

    /// Where output `output`'s frame 16 ms from now draws window `id` (`None`: nowhere).
    fn drawn(
        fixture: &mut Fixture,
        output: OutputId,
        id: WindowId,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let target = MonotonicClock
            .now()
            .checked_add(Duration::from_millis(16))
            .expect("a time");
        let scene = fixture.state_mut().scene_at(output, target);
        let windows = fixture.state().windows();
        let window = windows.get(id)?.window().clone();
        let rest = windows.rect(id)?;
        scene
            .windows
            .iter()
            .find(|w| w.window == window)
            .map(|w| w.visual.as_ref().map_or(rest, |visual| visual.drawn))
    }

    /// The output of a window in its fullscreen's crossfade (`how` far) goes: the next frame
    /// draws the window where the remaining output puts it (its cover's corner, at the size its
    /// client has until it takes the cover's), not on its way from where it was on the gone one.
    fn unplugged_mid_crossfade(how: Crossfading) {
        let (mut fixture, mut client, id, _pin) = fullscreen_crossfading(how);
        unplug_right(&mut fixture, &mut client);
        let rest = only_rect(&fixture);
        assert_eq!(
            rest.origin(),
            Point::new(0.0, 0.0),
            "{how:?}: on the left output"
        );
        let left = fixture.output_ids()[0];
        assert_eq!(
            drawn(&mut fixture, left, id),
            Some(rest),
            "{how:?}: drawn where it rests"
        );
    }

    /// M8 R C4-3: [`unplugged_mid_crossfade`] while the crossfade's seed waits.
    #[test]
    fn a_fullscreen_crossfade_seeded_ends_when_its_output_goes() {
        unplugged_mid_crossfade(Crossfading::Seeded);
    }

    /// M8 R C4-3: [`unplugged_mid_crossfade`] while the crossfade runs.
    #[test]
    fn a_running_fullscreen_crossfade_ends_when_its_output_goes() {
        unplugged_mid_crossfade(Crossfading::Running);
    }

    /// M8 R C4-3: the output of a window in its fullscreen's crossfade moves: the next frame
    /// draws the window on the output's new cover.
    #[test]
    fn a_running_fullscreen_crossfade_ends_when_its_output_moves() {
        let (mut fixture, mut client, id, _pin) = fullscreen_crossfading(Crossfading::Running);
        let right = fixture.output_ids()[1];
        fixture.change_output_of(
            right,
            frame((1280, 300), (1280, 800), 120, Transform::Normal),
        );
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let cover = rect(1280.0, 300.0, 1280.0, 800.0);
        assert_eq!(only_rect(&fixture), cover, "it covers the moved output");
        assert_eq!(
            drawn(&mut fixture, right, id),
            Some(cover),
            "drawn on its cover"
        );
    }

    /// W1C-11 (a): an output told its frame again unchanged (a nested host's geometry that
    /// changed nothing inside) leaves a window's crossfade on it running.
    #[test]
    fn a_running_fullscreen_crossfade_goes_on_when_its_output_is_told_the_same_frame() {
        let (mut fixture, mut client, id, _pin) = fullscreen_crossfading(Crossfading::Running);
        let right = fixture.output_ids()[1];
        let frame = fixture.state().output_frame(right).expect("a frame");
        fixture.change_output_of(right, frame);
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_ne!(
            drawn(&mut fixture, right, id),
            Some(rect(1280.0, 0.0, 1280.0, 800.0)),
            "it still cross-fades into the cover"
        );
    }
}
