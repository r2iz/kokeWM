// SPDX-License-Identifier: GPL-3.0-or-later
//! grid's crossfade (m4-plan E11; ruling 3 の 8, 4.4; ADR-027 decision 3): a window the policy
//! places (or puts in a size state) with a crossfade is drawn from its old place to its new
//! one, its old contents fading into its new ones.
//!
//! - **The seed**, when the command applies, before the configure goes out: the snapshot seed
//!   of the window's surfaces as they show (`app::windows::closing`), whose copy the next
//!   submission records before its uploads, so that a commit of the same size into the same
//!   texture does not change it; the client buffers it reads are held until the copy
//!   completes. The crossfade is a heavy effect: it runs only if the gate admits
//!   `Effect::Crossfade`.
//! - **The start**, when the window's transaction lets its new place go (`wm::txn`: the commit
//!   of the new size, or its timeout): [`State::crossfade_placed`]. A place that goes at once
//!   (no crossfade chosen for it, or one that cannot run) ends the crossfade on its way then
//!   (CP-M4-4 R2-2). An output that goes or changes its frame ends the crossfades of the
//!   windows on it at once, seeded or on their way ([`State::end_crossfades_in`]; M8 R C4-3).
//! - **The choice**: the policy's command (its transition, else kokeWM's configuration, which
//!   has none for a size state), or for the client's request for a size state (and a
//!   taskbar's, and the maximize button of kokeWM's decoration) the policy's rules of trigger
//!   `STATE` (`State::client_set_mode`; ADR-022's table of transitions). A
//!   snap, and a change kokeWM makes on its own, go at once. A choice that names a declared
//!   state effect fx has runs it through the same seed and start (m7-plan 4.4; E4: its old
//!   rectangle the frame's place at the start, its mix the effect's); one fx does not have is
//!   what the choice says without it.
//! - **The drawing**: the frame of each output samples the window's raw layer
//!   (`app::window_layers`) as the new contents, and the snapshot as the old, and blends them
//!   in one operation (`old · (1 − t) + new · t`, the renderer's `draw_crossfade`), over the
//!   window's geometry where fx draws it. Without its layer (a frame not drawn through the
//!   runtime), the window is drawn moving as it is.

use koke_geom::{GlobalLogical, OutputFrame, Rect, Scale120};
use smithay::utils::{Buffer, Rectangle};

use super::closing::{ImageFor, NoGhost, SeedFor, said_of};
use crate::app::State;
use crate::app::effects::Effect;
use crate::app::transitions::TransitionTarget;
use crate::app::window_layers::{WindowLayers, revision_count};
use crate::capture::AllNames;
use crate::elements::effect::Radii;
use crate::elements::scene::{SceneSample, SceneSnapshot};
use crate::fx::{EffectKind, TransitionChoice, Trigger};
use crate::input::OutputId;
use crate::vk_smithay::VkRenderer;
use crate::vk_smithay::renderer::snapshots::Snapshot;
use crate::wm::{Desk, WindowId};

impl State {
    /// The policy's command (or a snap, or the client's request for a size state) puts
    /// window `id` elsewhere now, before its configure: if the rules of transitions chose
    /// grid's crossfade for it, the window shows, a snapshot may be taken and the gate admits
    /// the crossfade, its seed is taken and waits for the window's transaction. The choice is
    /// taken either way: it was this change's. Otherwise the place goes at once: the seed
    /// that waits goes, and the crossfade on its way ends with the transaction (CP-M4-4
    /// R2-2).
    pub(in crate::app) fn seed_crossfade(&mut self, id: WindowId) {
        let now = koke_time::Clock::now(&self.clock);
        if !self.crossfade_seeded(id, now) {
            self.fx.place_at_once(id, now);
        }
    }

    /// The change of window `id` (a size state that puts it in no place of its own: the
    /// middle of its output, or none) goes at once: the transition chosen for it is taken,
    /// without a seed, and the crossfade on its way ends with the window's transaction
    /// (J-1228; judgment-log 129).
    pub(in crate::app) fn place_without_crossfade(&mut self, id: WindowId) {
        let now = koke_time::Clock::now(&self.clock);
        let _chosen = self.transitions.take(TransitionTarget::Resize(id));
        self.fx.place_at_once(id, now);
    }

    /// [`Self::seed_crossfade`]: whether window `id`'s change at `now` cross-fades (seeded
    /// now, or by the change before it in the same transaction).
    fn crossfade_seeded(&mut self, id: WindowId, now: koke_time::MonoTime) -> bool {
        let Some(chosen) = self.transitions.take(TransitionTarget::Resize(id)) else {
            return false;
        };
        let said = said_of(chosen);
        let choice = TransitionChoice::choose([said], self.transition_defaults.of(Trigger::State));
        let choice = self.through_effect_source(choice);
        let choice = self.standing_in(Trigger::State, choice);
        // A declared state effect fx has goes through the crossfade's seam (E4); one it does
        // not have is what the choice says without it.
        let choice = self.with_start_context(id, Trigger::State, true, choice);
        let choice = self.admitted(choice);
        let cross_fades = match &choice {
            TransitionChoice::Declared(_) => true,
            TransitionChoice::Animate(spec) => spec.effect == EffectKind::Crossfade,
            TransitionChoice::AtOnce => false,
        };
        if !cross_fades || self.windows.shown_at(id).is_none() || !self.may_snapshot() {
            return false;
        }
        let start = match self.ghost_start(id, false) {
            Ok(start) => start,
            Err(NoGhost::Seed(why)) => {
                tracing::debug!(%why, "a crossfade goes without its old contents");
                return false;
            }
            Err(NoGhost::Gone) => return false,
        };
        let Some(src) =
            self.old_geometry(id, &start.rest.frame, &start.rest.area, start.seed.scale())
        else {
            return false;
        };
        if !self.admit_heavy(Effect::Crossfade, now) {
            return false;
        }
        let crossfade = match &choice {
            TransitionChoice::Declared(declared) => {
                self.fx
                    .seed_declared_crossfade(id, start.rest.frame, declared, now)
            }
            TransitionChoice::Animate(spec) => {
                self.fx.seed_crossfade(id, start.rest.frame, spec, now)
            }
            TransitionChoice::AtOnce => None,
        };
        // A declared effect's crossfade may be drawn by a user's shader that does not read
        // the radii: its old contents are drawn through the client's corners (UB4-2's rest).
        let clip = match &choice {
            TransitionChoice::Declared(_) => start.clip,
            TransitionChoice::Animate(_) | TransitionChoice::AtOnce => None,
        };
        if let Some(crossfade) = crossfade {
            let what = SeedFor {
                image: ImageFor::Crossfade(crossfade, src),
                // Its surfaces alone: the decoration is drawn live.
                of: self.picture_of_seed(id, AllNames::default()),
            };
            self.queue_seed(what, start.seed, clip);
        }
        true
    }

    /// The crossfades of the windows of `desk` in `area` (an output's of the desk that went, or
    /// before its frame changed) end now, seeded or on their way, as the user's move ends one: the outputs put
    /// the windows elsewhere at once, and a crossfade would bring them in from where no output
    /// is any more (M8 R C4-3). Called before the windows follow the outputs.
    pub(in crate::app) fn end_crossfades_in(&mut self, desk: Desk, area: Rect<f64, GlobalLogical>) {
        let now = koke_time::Clock::now(&self.clock);
        let inside: Vec<WindowId> = (self.windows.iter().map(|(id, _)| id))
            .filter(|&id| self.windows.desk(id) == desk)
            .filter(|&id| (self.windows.rect(id)).is_some_and(|rect| rect.intersects(&area)))
            .collect();
        for id in inside {
            self.fx.end_crossfade(id, now);
        }
    }

    /// Window `id`'s transaction let its new place, `rect`, go: its seeded crossfade starts.
    pub(in crate::app) fn crossfade_placed(
        &mut self,
        id: WindowId,
        rect: Rect<f64, GlobalLogical>,
    ) {
        let now = koke_time::Clock::now(&self.clock);
        self.fx.start_crossfade(id, rect, now);
    }

    /// Where window `id`'s geometry is in a snapshot of its surfaces covering `area` (taken at
    /// `scale`) while its frame rests at `frame`, in the snapshot's buffer coordinates.
    fn old_geometry(
        &self,
        id: WindowId,
        frame: &Rect<f64, GlobalLogical>,
        area: &Rect<f64, GlobalLogical>,
        scale: f64,
    ) -> Option<Rectangle<f64, Buffer>> {
        let insets = self.windows.get(id)?.shown_insets;
        let (w, h) = (
            frame.width() - insets.left - insets.right,
            frame.height() - insets.top - insets.bottom,
        );
        (w > 0.0 && h > 0.0).then(|| {
            Rectangle::new(
                (
                    (frame.left() + insets.left - area.left()) * scale,
                    (frame.top() + insets.top - area.top()) * scale,
                )
                    .into(),
                (w * scale, h * scale).into(),
            )
        })
    }
}

/// The windows' layers that output `id`'s frame (`scene`, at `scale`) samples as its
/// crossfades' new contents: each drawn (again, if what its window shows changed) and named
/// for the frame. The names are kept in `names` until the output's next frame; the scene's
/// state hears which effects the layers are for.
pub(crate) fn sample_crossfade_layers(
    state: &mut State,
    vk: &mut VkRenderer,
    layers: &mut WindowLayers,
    names: &mut Vec<Snapshot>,
    id: OutputId,
    scene: &mut SceneSnapshot,
) {
    names.clear();
    let Some(scale) = state.output_frame(id).map(|out: OutputFrame| out.scale()) else {
        return;
    };
    let mut sampled = false;
    for window in scene.windows.iter_mut() {
        let radii = window.client_radii();
        // Under a user's shader, which may not read the radii, a rounded window's new
        // contents are its client through its corners (UB4-2's rest).
        let shaded = radii != Radii::SQUARE && window.shaded_crossfade();
        let Some(crossfade) = window.crossfade.as_mut() else {
            continue;
        };
        match sampled_layer(vk, layers, &window.window, scale, radii, shaded) {
            Ok(Some((name, sample))) => {
                names.push(name);
                crossfade.new = Some(sample);
                sampled = true;
            }
            Ok(None) => {}
            Err(e) => tracing::debug!(%e, "a crossfade's window has no layer; it moves as it is"),
        }
    }
    if sampled {
        state.effect_layer_used(id, Effect::Crossfade);
    }
}

/// `window`'s raw layer at `scale` (its client's, if its corners are rounded by `radii`;
/// through them, if `shaded`), named, and the part of it its geometry covers.
fn sampled_layer(
    vk: &mut VkRenderer,
    layers: &mut WindowLayers,
    window: &smithay::desktop::Window,
    scale: Scale120,
    radii: Radii,
    shaded: bool,
) -> Result<Option<(Snapshot, SceneSample)>, crate::vk_smithay::VkSmithayError> {
    let rounded = radii != Radii::SQUARE;
    let layer = if shaded {
        layers.shaded_client_layer(vk, window, radii, scale)
    } else if rounded {
        layers.client_layer(vk, window, scale)
    } else {
        layers.layer(vk, window, scale)
    };
    let Some(layer) = layer? else {
        return Ok(None);
    };
    let geometry = if shaded {
        let Ok(client) = crate::elements::layer::client_geometry(window, (0, 0).into(), scale)
        else {
            return Ok(None);
        };
        client
    } else {
        layer.geometry
    };
    let name = vk.name_offscreen(&layer.image);
    let at = geometry.loc - layer.rect.loc;
    let src = Rectangle::new(
        (f64::from(at.x), f64::from(at.y)).into(),
        (f64::from(geometry.size.w), f64::from(geometry.size.h)).into(),
    );
    // The layer's surfaces' decodes are the window's now, which its element reads.
    let sample = SceneSample {
        key: name.key(),
        src,
        revision: if rounded {
            revision_count(&layer.revision)
        } else {
            layer.revision.content
        },
        decodes: Vec::new(),
    };
    Ok(Some((name, sample)))
}
