// SPDX-License-Identifier: GPL-3.0-or-later
//! The size modes a move changes (the user's request of 2026-10-07; ADR-022 decision 11; the
//! geometry is `wm::snap`'s):
//!
//! - A drop with the pointer in a snap zone of an output (the policy's, or kokeWM's own: the
//!   top edge where no other output lies above it; the pointer 10 px or more from where the
//!   move began) maximizes the window on that output, or puts it on the zone's part of the
//!   output's usable area (snapped: tiled at the edges of the usable area it touches),
//!   whichever output the window is on, through the size modes' batch (`app::arrange`); from
//!   there it goes back to where it was at its own size before the move. While the pointer
//!   is in the zone, that output shows a translucent preview of where the window would go,
//!   above the windows, with a border inside its edge, as config.toml's
//!   `[effects.snap_preview]` says when it shows (Wayfire's by default; m4-plan E10). The
//!   policy is told the zone the drop snapped to once the window is there (the batch
//!   applied), and the zone's transition is chosen for the change.
//! - A maximized or snapped window that the pointer takes 10 px from the press goes back to
//!   its own size (normal, through the same batch). It stays where it is until it is placed: once
//!   its client took the size (or the batch's 100 ms passed), it goes under the pointer, held
//!   as far across and as far down as the pointer held the maximized window, and follows the
//!   pointer from there; whenever it takes another size or is placed by other means during
//!   the move (its client answered late, or left the maximize itself), it goes under the
//!   pointer again. Dropped before that, it comes where the pointer left the maximize.
//!
//! The grab's callbacks only note where the pointer is and choose the preview (which reads
//! the outputs); the size modes change in `State::finish_interactive`, outside the pointer.

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::Id;

use super::{Dragging, Stage};
use crate::app::State;
use crate::app::arrange::{Batch, same_size};
use crate::app::policy::bridge;
use crate::app::transitions::TransitionTarget;
use crate::config::{Rgba8, SnapPreviewConfig};
use crate::elements::scene::SceneSnapPreview;
use crate::input::OutputId;
use crate::wm::interactive::Drag;
use crate::wm::ops::{WindowMode, WmOp};
use crate::wm::snap::{Grip, SnapArea, SnapTo, Zone, far_enough, zone_at};
use crate::wm::{ArrivalTicket, WindowId};

/// Where a drop now would put the moving window: `area` of `output` (its usable area for a
/// maximize), as zone `zone` says.
#[derive(Debug)]
pub(super) struct SnapPreview {
    output: OutputId,
    area: Rect<f64, GlobalLogical>,
    zone: u32,
    to: SnapTo,
    /// How it looks: the configuration's when it was shown.
    look: SnapPreviewConfig,
    /// Its elements' identities while it stays: the fill's and the border's.
    ids: [Id; 2],
}

/// Where a drop snapped the moving window: by zone `zone`, on output `output`, where it
/// arrives with the ticket `arrival` (`wm::Windows::drop_onto`).
#[derive(Copy, Clone, Debug)]
pub(super) struct Snapped {
    pub(super) zone: u32,
    pub(super) output: OutputId,
    pub(super) arrival: Option<ArrivalTicket>,
}

impl State {
    /// The snap preview output `output` shows, if any.
    pub(crate) fn scene_snap_preview(&self, output: OutputId) -> Option<SceneSnapPreview> {
        let preview = self
            .interactive
            .preview
            .as_ref()
            .filter(|preview| preview.output == output)?;
        let [id, border_id] = preview.ids.clone();
        let color = |c: Rgba8| {
            let [r, g, b, a] = c.premultiplied();
            Color32F::new(r, g, b, a)
        };
        Some(SceneSnapPreview {
            id,
            border_id,
            rect: preview.area,
            color: color(preview.look.color),
            border: color(preview.look.border),
            border_width: preview.look.border_width,
        })
    }

    /// The pointer took the window `drag` moves to `at`: the preview shows where a drop
    /// there would put it, if anywhere. Inside the pointer: this reads the outputs and the
    /// zones only (the caller draws the scene again).
    pub(super) fn preview_snap(&mut self, drag: Drag, at: Point<f64, GlobalLogical>) {
        let target = if far_enough(drag.pointer(), at) {
            let areas: Vec<SnapArea<OutputId>> = self
                .outputs
                .on_desk(self.pointer_desk())
                .map(|(output, entry)| SnapArea {
                    output,
                    frame: entry.frame.logical_rect().to_f64(),
                    usable: entry.usable.to_f64(),
                })
                .collect();
            let zones = self.snap_zones();
            zone_at(at, &areas, &zones)
                .map(|snap| (snap.area.output, snap.rect, zones[snap.zone].clone()))
        } else {
            None
        };
        let look = self.config().effects.snap_preview;
        let same = match (&self.interactive.preview, &target) {
            (Some(shown), Some((output, area, zone))) => {
                shown.output == *output
                    && shown.area == *area
                    && shown.zone == zone.id
                    && shown.look == look
            }
            (shown, target) => shown.is_none() && target.is_none(),
        };
        if !same {
            self.interactive.preview = target.map(|(output, area, zone)| SnapPreview {
                output,
                area,
                zone: zone.id,
                to: zone.to,
                look,
                ids: [Id::new(), Id::new()],
            });
        }
    }

    /// The snap zones as the geometry sees them: the policy's (kokeWM's own until it
    /// declares any; none: no snapping), on the outputs they name.
    fn snap_zones(&self) -> Vec<Zone<OutputId>> {
        bridge::snap_zones(self.policy.declarations().snap_zones(), self.outputs.iter())
    }

    /// The user dropped the window of `dragging`: with the preview showing, it is maximized
    /// on the preview's output, or snapped to the preview's part of it, within `batch`, to go
    /// back to where it was at its own size before the move (a window that came out of a
    /// maximize with no such place: where it came out). Returns where it snapped. The drop
    /// lands the window on the preview's output before the snap's place is made
    /// (`wm::Windows::drop_onto`), so that a place that applies at once (at the size the
    /// window has) takes it from there as one that waits for the window's size does; the
    /// window's arrival there ends with `batch` (`Batch::arrive`).
    pub(super) fn snap_dropped(
        &mut self,
        dragging: &Dragging,
        batch: &mut Batch,
    ) -> Option<Snapped> {
        let preview = self.interactive.preview.take()?;
        let usable = self.outputs.get(preview.output)?.usable.to_f64();
        let id = dragging.window;
        let restore = dragging.restore.unwrap_or(dragging.drag.start());
        let declarations = self.policy.declarations();
        let choice = bridge::snap_transition(
            declarations.snap_zones(),
            preview.zone,
            declarations.effects(),
        );
        self.transitions
            .choose(TransitionTarget::Resize(id), choice);
        let arrival = self.windows.drop_onto(preview.output);
        match preview.to {
            SnapTo::Maximize => {
                self.windows.remember_restore(id, restore);
                self.maximize_on(id, preview.output, batch);
            }
            SnapTo::Part { .. } => {
                let on = (preview.output, usable);
                self.snap_to(id, preview.area, on, restore, batch);
            }
        }
        if let Some(arrival) = arrival {
            batch.arrive(arrival);
        }
        Some(Snapped {
            zone: preview.zone,
            output: preview.output,
            arrival,
        })
    }

    /// The pointer took a maximized window far enough ([`Stage::Leaving`]): it is asked for
    /// its own size, and waits to be placed ([`Stage::Restoring`]). The place it goes back
    /// to from a maximize at the drop is the one it had before its maximize; dropped before
    /// it is placed, it comes under the pointer as it is now. A window that left its
    /// maximize meanwhile (its client asked) goes under the pointer at once.
    pub(super) fn leave_maximize(&mut self) {
        let Some(dragging) = self.interactive.drag.as_mut() else {
            return;
        };
        let Stage::Leaving(grip) = dragging.stage else {
            return;
        };
        dragging.stage = Stage::Restoring(grip);
        let (id, at) = (dragging.window, dragging.pointer);
        let snapped = self.windows.is_snapped(id);
        // A fullscreen window (a drag carries it) goes to its own size too, not to the
        // maximize it may have come from.
        self.windows.set_after_fullscreen(id, WindowMode::Normal);
        if self.windows.mode(id) == Some(WindowMode::Normal) && !snapped {
            if self.follow_restored(id) {
                if let Some(at) = self.windows.position(id) {
                    self.held_places_go_to(id, at, self.pointer_desk());
                }
                self.interactive.moved = true;
                self.redraw_scene();
            }
            return;
        }
        let restore = self.windows.take_restore(id);
        dragging.restore = restore;
        // Empty: its client chooses its size.
        let size = restore.map_or_else(
            || Size::new(0.0, 0.0).expect("an empty size"),
            |restore| restore.size(),
        );
        if let Ok(here) = Rect::new(grip.origin_for(size, at), size) {
            self.windows.remember_restore(id, here);
        }
        let mut batch = Batch::default();
        if snapped {
            self.unsnap(id, &mut batch);
        } else {
            self.set_mode(id, WindowMode::Normal, &mut batch);
        }
        self.commit_batch(batch);
        self.restored_goes_along(id, grip, at);
    }

    /// The pointer went to `at` with window `id`, which waits to go back to its own size
    /// ([`Stage::Restoring`]). Where it is, or was to go, on another desk than the pointer, it goes
    /// to the pointer instead; without a place to go to any more (its output went), it follows the
    /// pointer from now on.
    pub(super) fn restored_goes_along(
        &mut self,
        id: WindowId,
        grip: Grip,
        at: Point<f64, GlobalLogical>,
    ) {
        let desk = self.pointer_desk();
        let Some(held) = self.held_place(id) else {
            self.interactive.moved |= self.follow_restored(id);
            return;
        };
        if self.windows.desk(id) != desk || self.desk_bound_for(id) != desk {
            self.held_places_go_to(id, grip.origin_for(held.size(), at), desk);
        }
    }

    /// Whether the pointer took window `id` out of its size mode and waits to have it at its
    /// own size: it goes there then, wherever a mode's end would put it.
    pub(in crate::app) fn restores_under_pointer(&self, id: WindowId) -> bool {
        self.interactive
            .drag
            .is_some_and(|d| d.window == id && matches!(d.stage, Stage::Restoring(_)))
    }

    /// Window `id` committed: if it came out of its maximize and follows the pointer at
    /// another size than the one it took now ([`Stage::Held`]: its client took its own size
    /// after the batch's deadline, or after it left the maximize itself), it goes under the
    /// pointer at that size (the caller tells its surfaces).
    pub(in crate::app) fn follow_held_size(&mut self, id: WindowId) {
        let Some(dragging) = self.interactive.drag.filter(|d| d.window == id) else {
            return;
        };
        let (Stage::Held(_), Some(record)) = (dragging.stage, self.windows.get(id)) else {
            return;
        };
        if !same_size(
            self.frame_size(record.window()),
            dragging.drag.start().size(),
        ) && self.follow_restored(id)
        {
            self.reconstrain_popups(id);
            self.redraw_scene();
        }
    }

    /// Window `id` was placed by other means: if it waits to go back to its own size under
    /// the pointer ([`Stage::Restoring`]) or the pointer holds it ([`Stage::Held`]), it goes
    /// there now, at the size it has, and follows the pointer from there. Returns whether it
    /// went (the caller tells its surfaces).
    pub(super) fn follow_restored(&mut self, id: WindowId) -> bool {
        let Some(dragging) = self.interactive.drag.filter(|d| d.window == id) else {
            return false;
        };
        let (Stage::Restoring(grip) | Stage::Held(grip)) = dragging.stage else {
            return false;
        };
        let Some(record) = self.windows.get(id) else {
            return false;
        };
        let size = self.frame_size(record.window());
        let at = dragging.pointer;
        let Ok(rect) = Rect::new(grip.origin_for(size, at), size) else {
            return false;
        };
        let desk = self.pointer_desk();
        if (self.windows.apply(WmOp::PlaceOn(id, rect, desk))).is_err() {
            return false;
        }
        self.interactive.drag = Some(Dragging {
            drag: dragging.drag.rebased(rect, at),
            stage: Stage::Held(grip),
            ..dragging
        });
        self.wobble(id, rect);
        true
    }
}
