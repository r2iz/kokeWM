// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows that close (M4 N4; m4-plan 3 の 34, 37, 4.4): drawn on as ghosts of their last
//! contents while they animate out, as the rules of transitions choose (the policy's close
//! rules, then config.toml's `[animations]`).
//!
//! A window closes when its client unmaps it (a null buffer) or its toplevel goes. Smithay
//! drops a surface's buffer as it applies an unmap, so the ghost's seed is taken before
//! (`State::closing_commit`, ahead of Smithay's buffer handler): what the renderer still holds
//! of the window's surfaces' latest commits, also those no frame drew (judgment-log 141), and
//! the client buffers they show, which the seed holds (`vk_smithay::renderer::snapshots`). A
//! window with no seed closes at once, said once: at DEBUG when nothing of it was drawn yet
//! (in its current mapping: an unmap forgets what the renderer drew of a surface), at INFO
//! when its last contents could not be had (at the commit, or when the copy is queued:
//! [`State::seed_lost`]). fx starts the ghost at once
//! ([`crate::fx::Fx::close`]); the runtime queues the seed's copy on the renderer before any
//! submission and gives fx the snapshot ([`State::give_ghost_snapshot`]). A ghost whose copy
//! koke-render dropped (a submission could not record it) ends at once
//! ([`State::offscreen_dropped`]).
//!
//! No ghost under the session lock: the lock ends every ghost and its pending copy (no
//! snapshot pass runs under the lock, m4-plan 4.8), and a window that closes while locked
//! leaves none. A device loss ends every ghost: their snapshots were the lost renderer's. No
//! ghost while every output is dark either: nothing would draw it, and no frame would copy
//! its seed; once every output is dark or gone, the ghosts end and their copies are
//! cancelled (CP-M4-3 Q3-1). The ghost shows the window's surfaces where they were, and, for a
//! window kokeWM decorates, its decoration as the window's output's latest frame drew it (the
//! frame, the title, the tints and the shadow, in the same image: [`decorated`]; judgment-log
//! 139), and the decoration's glasses blur under it where it is drawn
//! ([`crate::elements::ghost::GhostGlass`], held while the ghost lasts as the window's own:
//! [`State::closing_windows`]); a ghost that cannot be dressed so shows the surfaces alone. A
//! window the user turned (wrot) leaves its ghost turned so, whatever closes it (the user's
//! decision of 2026-12-28).
//!
//! A ghost draws from a snapshot, so the close's transition is a heavy effect (ADR-027
//! decision 13): it runs only if the gate admits `Effect::Zap` (its trial marker, its GPU time
//! budget), and the closes go at once otherwise. A ghost whose snapshot's copy koke-render
//! dropped ends at once (J-1037: [`State::offscreen_dropped`]).
//!
//! A policy's own close effect that squeezes bends the ghost on squeezimize's mesh, so the
//! closing commit asks the gate for `Effect::Squeezimize` too: refused, the ghost runs the
//! rule's fallback; stopped on its way, it is drawn unbent for the rest of its time
//! ([`State::scene_ghosts`]), as is one that goes on with the squeeze its window closed in
//! (admitted as that began). How a ghost bends, turns or is shaded: `elements::scene::ghost_look`.
//!
//! An overlay panel that unmaps (or goes) fades out the same way, from a snapshot of its last
//! contents, as config.toml's `[animations]` fade the overlay panels (m4-plan E4; Wayfire's
//! `fade_enabled_for = type equals "overlay"`): its ghost is drawn among the overlay panels.
//!
//! The images fx draws from (the ghosts', grid's crossfades' old contents:
//! `app::windows::crossfade`) are [`FxImage`]s, and the seeds of their snapshots wait here
//! for the renderer.
//!
//! The closing commit freezes what the close runs ([`ClosingFreeze`]: m7-plan 4.4, CX1-13):
//! the declared effect the rule names and its revision, the fallback, and the image. fx starts
//! the ghost's effect at the commit (a declared close effect it has for a close, else the
//! frozen fallback), holding the declaration it runs: after the snapshot the close waits for
//! neither the host nor a new declaration, and a hot reload of the policy (new rules, a reset,
//! a GiveUp, a host that restarts) during the close changes nothing of it. A freeze is kept
//! while its ghost is drawn on (J-6145).

use std::rc::Rc;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size};
use koke_policy::contract::AnimationTrigger;
use koke_render::ops::MeshPart;
use smithay::backend::renderer::element::Id;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Physical, Rectangle};
use smithay::wayland::compositor::{BufferAssignment, SurfaceAttributes, with_states};

pub(in crate::app) mod decorated;
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;
#[cfg(all(test, feature = "gpu-tests"))]
pub(in crate::app) mod testing;

use super::surface_tree_origin;
use crate::app::State;
use crate::app::color::planned_colors;
use crate::app::effects::Effect;
use crate::app::policy::bridge;
use crate::app::transitions::{self, AnimationCurve, AnimationEffect};
use crate::capture::{AllNames, PictureOf};
use crate::elements::effect::Radii;
use crate::elements::ghost::{GhostGlass, GhostMask};
use crate::elements::layer::ClientClip;
use crate::elements::scene::{SceneGhost, SceneSnapshot, UnsettledMask, frame_on_pixels};
use crate::fx::{
    CrossfadeId, EffectKind, EffectParams, GhostId, GhostLook, GhostPlace, ImageAtRest, Said,
    TransitionChoice, TransitionSpec, Trigger, part_of,
};
use crate::geom_bridge::{rect_from_smithay, render_scale_to_smithay};
use crate::input::OutputId;
use crate::vk_smithay::VkRenderer;
use crate::vk_smithay::renderer::layers::LayerRenderer;
use crate::vk_smithay::renderer::snapshots::{
    LastImport, NoSeed, SeedContext, Snapshot, SnapshotSeed,
};
use crate::vk_smithay::texture::VkTexture;
use crate::wm::WindowId;
use decorated::GhostDecoration;

/// An image fx draws from: the renderer's snapshot of a surface tree's contents, the id its
/// element keeps on each output while fx draws it, the part of the snapshot it shows (in
/// the snapshot's buffer coordinates; a crossfade's old window geometry, the whole snapshot
/// for a ghost), and the glasses of the decoration it holds, blurred under it where it is
/// drawn (a closing window's dressed ghost's: judgment-log 139; none for the others), and the
/// client box a ghost of it shows through its rounded corners (UB4-7's rest). Holds no GPU
/// object.
#[derive(Debug)]
pub(crate) struct FxImage {
    pub(crate) snapshot: Snapshot,
    pub(crate) id: Id,
    pub(crate) src: smithay::utils::Rectangle<f64, smithay::utils::Buffer>,
    pub(crate) glasses: Rc<[GhostGlass]>,
    /// The masks of those glasses that a frame settled, drawing its ghost through them
    /// ([`State::draw_ghost_masks`]).
    pub(crate) masks: Vec<GhostMask<Snapshot>>,
    /// The window's client box in the image (its px, the snapshot's) and its rounded
    /// corners, for an image of its surfaces as they are: a ghost drawn from it shows that
    /// box alone, through them (`None`: the image whole).
    pub(crate) clip: Option<ClientClip>,
    /// What it was taken of: which captures it is hidden from follows (`app::capture`'s
    /// `hidden`).
    pub(crate) of: Option<PictureOf>,
}

/// What a seed's snapshot is for.
#[derive(Copy, Clone, Debug)]
pub(crate) enum ImageFor {
    /// A ghost's image (a window that closed, a panel that unmapped).
    Ghost(GhostId),
    /// A crossfade's old contents: the part of the snapshot its window's geometry covered.
    Crossfade(
        CrossfadeId,
        smithay::utils::Rectangle<f64, smithay::utils::Buffer>,
    ),
}

/// What a seed's snapshot is for, and what the seed was taken of.
#[derive(Clone, Debug)]
pub(crate) struct SeedFor {
    pub(crate) image: ImageFor,
    pub(crate) of: Option<PictureOf>,
}

/// A seed waiting for the renderer: what its snapshot is for (`W`), the decoration (of
/// textures `T`) a closing window's ghost image is dressed in (judgment-log 139; none for the
/// others), and the client box with its rounded corners an image of the seed as it is shows
/// (UB4-7's rest).
#[derive(Debug)]
pub(crate) struct WaitingSeed<W = SeedFor, T = VkTexture> {
    pub(crate) what: W,
    pub(crate) seed: SnapshotSeed,
    pub(crate) decoration: Option<GhostDecoration<T>>,
    pub(crate) clip: Option<ClientClip>,
}

/// What a closing window's ghost starts from.
pub(super) struct GhostStart {
    pub(super) seed: SnapshotSeed,
    /// The window's frame where it rests, and what the seed covers there.
    pub(super) rest: ImageAtRest,
    /// What its image is dressed in, if it is.
    pub(super) decoration: Option<GhostDecoration<VkTexture>>,
    /// The window's client box in the seed's image and its rounded corners, if it is not
    /// dressed ([`decorated::client_in_image`]).
    pub(super) clip: Option<ClientClip>,
}

/// Why a window's ghost does not start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoGhost {
    /// Its surfaces have no seed.
    Seed(NoSeed),
    /// No renderer reads seeds yet, or the window has no place or surface left.
    Gone,
}

/// What a close froze at its closing commit (m7-plan 4.4, CX1-13), as plain data for the
/// ghost's effect (no fx type): it holds whatever the policy declares after the commit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClosingFreeze {
    /// The window that closed.
    pub(crate) window: WindowId,
    /// The declared effect the close rule's chosen spec named (`AnimationSpec.user_effect`),
    /// which the close runs once the declared close effects apply (m7-plan E4; J-6134): one
    /// the policy's set holds, as E5's choice keeps it (`Chosen::Declared`, J-5950; J-6143).
    pub(crate) declared: Option<koke_policy::contract::EffectId>,
    /// The revision of the declared effect the ghost runs (kokeWM's count of its
    /// declarations, `app::effects::declared::Revisions`; J-6134); `None`: fx has no such
    /// close effect, and the fallback runs.
    pub(crate) revision: Option<u64>,
    /// What the close runs when the declared effect cannot (none, gone, refused, a fallback
    /// that loops): the rule's built-in effect, or kokeWM's configured close, or at once.
    /// `Configured` is resolved by the commit into the spec of the ghost fx runs, which holds
    /// it; the configuration read later may differ (a config.toml reload: J-6144).
    pub(crate) fallback: transitions::TransitionChoice,
    /// Where the snapshot seeded at the commit covers: the ghost's image.
    pub(crate) image: Rect<f64, GlobalLogical>,
}

/// The images whose seeds wait for the renderer, which renderer's textures seeds read, and
/// what the closes under way froze.
#[derive(Debug, Default)]
pub(crate) struct Closing {
    /// `None` until the runtime tells it (a state without a renderer takes no seed).
    context: Option<SeedContext>,
    seeds: Vec<WaitingSeed>,
    frozen: Vec<(GhostId, ClosingFreeze)>,
}

impl State {
    /// Seeds are read from the textures of the renderer of `context` from now on (the
    /// runtime's, at its start and after each device rebuild).
    pub(crate) fn set_seed_context(&mut self, context: SeedContext) {
        self.closing.context = Some(context);
    }

    /// `surface` is committed: if the commit unmaps it (a null buffer), a window that shows
    /// closes, or an overlay panel fades out, before Smithay lets go of the buffer it shows;
    /// then what the renderer drew of the surface no longer counts as drawn for its next
    /// mapping, which no frame drew yet (judgment-log 141). Call before Smithay's buffer
    /// handler.
    pub(crate) fn closing_commit(&mut self, surface: &WlSurface) {
        let unmaps = with_states(surface, |states| {
            matches!(
                states
                    .cached_state
                    .get::<SurfaceAttributes>()
                    .current()
                    .buffer,
                Some(BufferAssignment::Removed)
            )
        });
        if !unmaps {
            return;
        }
        if let Some(id) = self.window_of(surface) {
            if self.windows.is_mapped(id) {
                self.close_animated(id);
            }
        } else if self.overlay_closing(surface).is_some() {
            self.fade_out_layer(surface);
        }
        with_states(surface, LastImport::forget);
    }

    /// Window `id` closes now, its surfaces as last drawn: if it shows (or still fades out),
    /// some output is lit, the session is not locked, the rules of transitions animate its
    /// close and the gate admits a snapshot's close, fx draws its ghost. The window's own
    /// look goes either way.
    pub(super) fn close_animated(&mut self, id: WindowId) {
        let now = koke_time::Clock::now(&self.clock);
        let shows = self.windows.shown_at(id).is_some() || self.fx.vanishing(id, now);
        if !(shows && self.may_snapshot()) {
            return;
        }
        // Lifted onto an overview's card (K6, D13 of judgment-log 142.1): a ghost at an alpha
        // of 0 would spend a snapshot on nothing to see; its card goes at once.
        if self.fx.standing_alpha(id) <= 0.0 {
            tracing::debug!(
                window = %id,
                "a closing window drawn at an alpha of 0 in place has no ghost"
            );
            return;
        }
        let chosen = self.chosen_by_rules(AnimationTrigger::Close, id);
        // The declared effect the rule names, as E5's choice holds it (J-5950); exhaustive, so
        // that another way to name one is not frozen as none (J-6143).
        let declared = match &chosen {
            koke_policy::transition::Chosen::Declared(spec) => spec.user_effect,
            koke_policy::transition::Chosen::Animate(_)
            | koke_policy::transition::Chosen::AtOnce
            | koke_policy::transition::Chosen::Configured => None,
        };
        let rules = bridge::transition_choice(chosen);
        let said = said_of(rules.clone());
        let choice = TransitionChoice::choose([said], self.transition_defaults.of(Trigger::Close));
        let choice = self.through_effect_source(choice);
        let choice = self.standing_in(Trigger::Close, choice);
        let choice = self.with_start_context(id, Trigger::Close, false, choice);
        if choice == TransitionChoice::AtOnce {
            return;
        }
        let start = match self.ghost_start(id, true) {
            Ok(start) => start,
            Err(NoGhost::Seed(why)) => {
                closes_without_ghost(id, why);
                return;
            }
            Err(NoGhost::Gone) => return,
        };
        if !self.admit_heavy(Effect::Zap, now) {
            return;
        }
        let choice = self.bending_admitted(choice, now);
        let revision = match &choice {
            TransitionChoice::Declared(running) => self.fx.declared_revision(running.effect),
            TransitionChoice::AtOnce | TransitionChoice::Animate(_) => None,
        };
        let desk = self.windows.desk(id);
        if let Some(ghost) = (self.fx).close(id, desk, start.rest, &choice, now) {
            let texts =
                (start.decoration.as_ref()).map_or_else(AllNames::default, |d| d.text_names());
            let what = SeedFor {
                image: ImageFor::Ghost(ghost),
                of: self.picture_of_seed(id, texts),
            };
            self.closing.seeds.push(WaitingSeed {
                what,
                seed: start.seed,
                decoration: start.decoration,
                clip: start.clip,
            });
            // The built-in the rule says beside its declared effect (the bridge's `UserEffect`).
            let fallback = match rules {
                transitions::TransitionChoice::UserEffect { otherwise, .. } => *otherwise,
                built_in => built_in,
            };
            let freeze = ClosingFreeze {
                window: id,
                declared,
                revision,
                fallback,
                image: start.rest.area,
            };
            self.freeze_close(ghost, freeze);
            self.redraw_moved();
        }
    }

    /// `choice`, a close's; or what it says without its declared effect, if that bends the ghost
    /// and the gate does not admit squeezimize now, whose mesh a bend is drawn on (as
    /// [`State::admitted`] holds back a live window's).
    fn bending_admitted(
        &mut self,
        choice: TransitionChoice,
        now: koke_time::MonoTime,
    ) -> TransitionChoice {
        match choice {
            TransitionChoice::Declared(declared)
                if self.fx.bends_ghosts(declared.effect)
                    && !self.admit_heavy(Effect::Squeezimize, now) =>
            {
                self.bending_admitted(*declared.otherwise, now)
            }
            choice => choice,
        }
    }

    /// Ghost `ghost`'s close froze `freeze` at its commit; the freezes of the ghosts fx no
    /// longer draws go (J-6145: kept as long as their ghosts, however many close at once).
    fn freeze_close(&mut self, ghost: GhostId, freeze: ClosingFreeze) {
        let fx = &self.fx;
        self.closing.frozen.retain(|(g, _)| fx.has_ghost(*g));
        self.closing.frozen.push((ghost, freeze));
    }

    /// The windows whose ghosts fx still draws (or will, once their images come): the glasses
    /// their ghosts' images hold are kept, and told, as theirs while the ghosts last
    /// (judgment-log 139).
    pub(in crate::app) fn closing_windows(&self) -> impl Iterator<Item = WindowId> + '_ {
        self.closing
            .frozen
            .iter()
            .filter(|(ghost, _)| self.fx.has_ghost(*ghost))
            .map(|(_, freeze)| freeze.window)
    }

    /// What window `window`'s latest close froze at its commit.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn window_closing_freeze(&self, window: WindowId) -> Option<&ClosingFreeze> {
        self.closing
            .frozen
            .iter()
            .rev()
            .find(|(_, freeze)| freeze.window == window)
            .map(|(_, freeze)| freeze)
    }

    /// Overlay panel `surface` unmaps or goes, as last drawn: if some output is lit and the
    /// session is not locked, it fades out as configured, from a snapshot of its last
    /// contents, if the gate admits a snapshot's close.
    pub(in crate::app) fn fade_out_layer(&mut self, surface: &WlSurface) {
        let Some((key, output, loc)) = self.overlay_closing(surface) else {
            return;
        };
        let choice = self.layer_fade.clone();
        if choice == TransitionChoice::AtOnce || !self.may_snapshot() {
            return;
        }
        let Some(context) = self.closing.context.as_ref() else {
            return;
        };
        let scale = self.output_frame(output).map_or(1.0, |out: OutputFrame| {
            render_scale_to_smithay(out.scale()).x
        });
        let seed = match SnapshotSeed::take(context, surface, scale, &planned_colors()) {
            Ok(seed) => seed,
            Err(why) => {
                tracing::debug!(%why, "a closing overlay panel has no ghost");
                return;
            }
        };
        let Some(area) = seed_area(&seed, loc) else {
            return;
        };
        let now = koke_time::Clock::now(&self.clock);
        if !self.admit_heavy(Effect::Zap, now) {
            return;
        }
        let desk = self.outputs.desk_of(output);
        if let Some(ghost) = self.fx.fade_out(key, desk, area, &choice, now) {
            let what = SeedFor {
                image: ImageFor::Ghost(ghost),
                of: self.picture_of(surface),
            };
            self.queue_seed(what, seed, None);
            self.redraw_moved();
        }
    }

    /// Whether a snapshot may be taken now: some output is lit (else nothing would draw what
    /// it is for, nor copy its seed, whose client buffers would stay held until an output
    /// lights) and the session is not locked.
    pub(in crate::app) fn may_snapshot(&self) -> bool {
        self.outputs.lit().next().is_some() && !self.session_locked()
    }

    /// What window `id`'s ghost starts from: the seed of its snapshot at its output's scale,
    /// its surfaces alone (a crossfade's old contents), or, if `dressed` (a close), grown to
    /// the decoration its output's latest frame drew around them, with that decoration, where
    /// the ghost can be dressed so ([`decorated::dress`]; judgment-log 139); else why not
    /// ([`NoGhost`]: its surfaces have no seed, or nothing reads seeds or the window went).
    pub(super) fn ghost_start(&self, id: WindowId, dressed: bool) -> Result<GhostStart, NoGhost> {
        let context = self.closing.context.as_ref().ok_or(NoGhost::Gone)?;
        let frame = self.windows.rect(id).ok_or(NoGhost::Gone)?;
        let record = self.windows.get(id).ok_or(NoGhost::Gone)?;
        let surface = record
            .window()
            .toplevel()
            .ok_or(NoGhost::Gone)?
            .wl_surface()
            .clone();
        let output = self
            .output_of_window(id)
            .and_then(|output| Some((output, self.output_frame(output)?)));
        let scale = output.map_or(1.0, |(_, out): (OutputId, OutputFrame)| {
            render_scale_to_smithay(out.scale()).x
        });
        let colors = planned_colors();
        let seed = SnapshotSeed::take(context, &surface, scale, &colors).map_err(NoGhost::Seed)?;
        let (seed, decoration) = match output {
            Some((output, out)) if dressed => {
                let latest = self.ui_paint.latest_pieces(id, output);
                let plain = colors.tree(&surface).is_plain();
                let geometry = record.window().geometry();
                match decorated::dress::<LayerRenderer<'_>>(
                    id,
                    seed,
                    latest,
                    out.scale(),
                    plain,
                    geometry,
                ) {
                    (seed, Ok(decoration)) => (seed, Some(decoration)),
                    (seed, Err(why)) => {
                        // A window kokeWM decorates as it shows now (not a CSD or fullscreen
                        // one, which have no frame of their own).
                        let framed = record.shown_insets != crate::decor::Insets::NONE;
                        if framed && self.ui_paint.insets(id).is_some() {
                            tracing::debug!(
                                window = ?id,
                                %why,
                                "a closing window's ghost goes without its decoration"
                            );
                        }
                        (seed, None)
                    }
                }
            }
            _ => (seed, None),
        };
        // A ghost of the surfaces as they are shows their client through its corners.
        let clip = match (&decoration, output) {
            (None, Some((output, out))) => {
                let radii = self.undressed_ghost_radii(id, output, out.scale());
                decorated::client_in_image(record.window(), out.scale(), seed.bounds(), radii)
            }
            _ => None,
        };
        // Where the surface tree started: inside the decoration kokeWM drew around it.
        let insets = record.shown_insets;
        let corner = Point::new(frame.left() + insets.left, frame.top() + insets.top);
        let tree = surface_tree_origin(record.window(), corner);
        // A dressed ghost's image lies on its output's pixels as the window's last frame did.
        let area = match (&decoration, output) {
            (Some(_), Some((_, out))) => decorated::dressed_area(&seed, tree, &out),
            _ => seed_area(&seed, tree),
        }
        .ok_or(NoGhost::Gone)?;
        let mut rest = ImageAtRest::of(frame, area);
        let drawn = output.and_then(|(output, out)| {
            self.part_as_drawn(id, seed.bounds(), corner, output, out.scale())
        });
        rest.part = drawn.unwrap_or(rest.part);
        Ok(GhostStart {
            seed,
            rest,
            decoration,
            clip,
        })
    }

    /// The part of window `id`'s frame that its image over `bounds` (px from its surface tree's
    /// origin) is on a mesh, as output `output`'s frames (of `scale`) lay the window's own on it;
    /// its geometry rests at `corner`.
    fn part_as_drawn(
        &self,
        id: WindowId,
        bounds: Rectangle<i32, Physical>,
        corner: Point<f64, GlobalLogical>,
        output: OutputId,
        scale: Scale120,
    ) -> Option<MeshPart> {
        let latest = self.ui_paint.latest_pieces(id, output);
        // What the decoration rounds the client by, though a frame had no layer to round it in.
        let radii = match latest.filter(|latest| latest.scale() == scale) {
            Some(latest) => latest.client_radii(),
            None => self.undressed_ghost_radii(id, output, scale),
        };
        let (window, rest) = (self.windows.get(id)?.window(), self.windows.rect(id)?);
        let rounded = radii != Radii::SQUARE;
        let frame = frame_on_pixels(window, rounded, corner, rest, (0, 0).into(), scale).ok()?;
        Some(part_of(rect_from_smithay(bounds).ok()?.to_f64(), frame))
    }

    /// The corners a ghost of window `id`'s surfaces alone (not dressed in its decoration) on
    /// output `output` (of `scale`) shows its client through: as that output's latest frame
    /// drew the client, if it drew the window at `scale` (square where it fell back to the
    /// client's rectangle: J-12055's edge); else as the draw path rounds them now, under the
    /// window's motion.
    pub(in crate::app) fn undressed_ghost_radii(
        &self,
        id: WindowId,
        output: OutputId,
        scale: Scale120,
    ) -> Radii {
        use crate::app::ui::paint::frames::UiMotions as _;
        if let Some(latest) = self.ui_paint.latest_pieces(id, output)
            && latest.scale() == scale
        {
            return latest.input_clip().map_or(Radii::SQUARE, |clip| clip.radii);
        }
        let motions = self.ui.motions_at(koke_time::Clock::now(&self.clock));
        let motion = motions.motion(id);
        self.ui_paint.client_radii(id, scale, motion.as_deref())
    }

    /// `seed`'s snapshot is for `what` (its image shows `clip`, the window's client box in it
    /// through its rounded corners, if any): it waits for the renderer.
    pub(super) fn queue_seed(
        &mut self,
        what: SeedFor,
        seed: SnapshotSeed,
        clip: Option<ClientClip>,
    ) {
        self.closing.seeds.push(WaitingSeed {
            what,
            seed,
            decoration: None,
            clip,
        });
    }

    /// The seeds taken since the last call, for the renderer to copy before its next
    /// submission (a closing window's ghost image composed with its decoration, if dressed).
    pub(crate) fn take_snapshot_seeds(&mut self) -> Vec<WaitingSeed> {
        std::mem::take(&mut self.closing.seeds)
    }

    /// The renderer could not have what the seed for `what` shows (its surfaces' latest
    /// contents went between the seed and its copy: judgment-log 141), which ends what it
    /// was for: said once.
    pub(crate) fn seed_lost(&self, what: &SeedFor) {
        let why = NoSeed::NothingLeft;
        match what.image {
            ImageFor::Ghost(ghost) => match self.closing.frozen.iter().find(|(g, _)| *g == ghost) {
                Some((_, freeze)) => closes_without_ghost(freeze.window, why),
                None => tracing::debug!(%why, "a closing overlay panel has no ghost"),
            },
            ImageFor::Crossfade(..) => {
                tracing::debug!(%why, "a crossfade goes without its old contents");
            }
        }
    }

    /// The renderer queued the copy of the seed for `what` as `snapshot` (`None`: it could
    /// not, which ends what it was for), a ghost's holding the glasses `glasses` of its
    /// window's decoration (judgment-log 139; a crossfade's holds none) and showing `clip`,
    /// its window's client box in it through its rounded corners, if the image is the window's
    /// surfaces as they are (UB4-7's rest). The submission that records the copy runs a snapshot
    /// pass for the effect it is for.
    pub(crate) fn give_snapshot(
        &mut self,
        what: SeedFor,
        snapshot: Option<Snapshot>,
        glasses: Rc<[GhostGlass]>,
        clip: Option<ClientClip>,
    ) {
        let SeedFor { image: what, of } = what;
        let (image, effect) = match what {
            ImageFor::Ghost(_) => (
                snapshot.map(|snapshot| FxImage {
                    src: smithay::utils::Rectangle::from_size(snapshot.content().to_f64()),
                    snapshot,
                    id: Id::new(),
                    glasses,
                    masks: Vec::new(),
                    clip,
                    of,
                }),
                Effect::Zap,
            ),
            ImageFor::Crossfade(_, src) => (
                snapshot.map(|snapshot| FxImage {
                    snapshot,
                    id: Id::new(),
                    src,
                    glasses: Rc::from([]),
                    masks: Vec::new(),
                    clip,
                    of,
                }),
                Effect::Crossfade,
            ),
        };
        if image.is_some() {
            self.effect_snapshot_queued(effect);
        }
        match what {
            ImageFor::Ghost(ghost) => self.fx.give_ghost_image(ghost, image),
            ImageFor::Crossfade(crossfade, _) => self.fx.give_crossfade_image(crossfade, image),
        }
        self.redraw_moved();
    }

    /// The masks that output's frame of `scene` is the first to draw its ghosts' glasses through
    /// (after their admission: `State::paint_ui_decorations`), each drawn for the frame's
    /// submission if the frame admitted it, and given to `scene`; one past the frame's room, or
    /// that `vk` cannot draw, is settled as none, and its glass shows its tint alone. Call once
    /// the frame's other images are made: the pool's room is theirs first.
    pub(crate) fn draw_ghost_masks(&mut self, vk: &mut VkRenderer, scene: &mut SceneSnapshot) {
        for ghost in &mut scene.ghosts {
            let unsettled = std::mem::take(&mut ghost.glass.unsettled);
            if unsettled.is_empty() {
                continue;
            }
            let mut images = self.fx.ghost_images_mut();
            let Some(image) = images.find(|image| image.snapshot.key() == ghost.key) else {
                continue;
            };
            for UnsettledMask { glass, admitted } in unsettled {
                let Some(glass) = image.glasses.iter().find(|held| held.is(&glass)) else {
                    continue;
                };
                let drawn = admitted.then(|| decorated::glass_mask(vk, &image.snapshot, glass));
                let mask = GhostMask::of(glass, drawn.flatten());
                ghost.glass.masks.push(mask.named(Snapshot::key));
                image.masks.push(mask);
            }
        }
    }

    /// koke-render dropped `draws` (it could not record them, or a draw they sample): the
    /// ghosts and crossfades whose snapshots they copy show nothing known, and end at once
    /// (J-1037); a ghost that lost a mask of its glasses alone goes on without that blur.
    pub(crate) fn offscreen_dropped(&mut self, draws: &[koke_render::OffscreenDraw]) {
        if draws.is_empty() {
            return;
        }
        self.fx.lose_images(|image| {
            image
                .snapshot
                .draw()
                .is_some_and(|draw| draws.contains(&draw))
        });
        for image in self.fx.ghost_images_mut() {
            for mask in &mut image.masks {
                let draw = mask.image.as_ref().and_then(Snapshot::draw);
                if draw.is_some_and(|draw| draws.contains(&draw)) {
                    mask.image = None;
                }
            }
        }
        self.redraw_moved();
    }

    /// The draws that copy the snapshots of the ghosts that have one (tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn ghost_draws(&self) -> Vec<koke_render::OffscreenDraw> {
        self.fx
            .ghost_images()
            .filter_map(|image| image.snapshot.draw())
            .collect()
    }

    /// Every ghost and crossfade ends now, their seeds unqueued (the session locked; the
    /// device lost; every output dark or gone; the session ends): what the outputs show of
    /// them goes with their next frames.
    pub(crate) fn end_ghosts(&mut self) {
        self.closing.seeds.clear();
        self.closing.frozen.clear();
        self.fx.end_images();
    }

    /// Output `id` shows nothing of the ghosts (it went dark or away): it waits for no frame
    /// to erase them. Once no output is lit, the ghosts and crossfades end: nothing would
    /// draw them, nor copy their seeds (CP-M4-3 Q3-1; the runtime cancels the copies no
    /// submission recorded).
    pub(in crate::app) fn ghosts_output_cleared(&mut self, id: OutputId) {
        self.fx.output_cleared(id);
        if self.outputs.lit().next().is_none() {
            self.end_ghosts();
        }
    }

    /// The ghosts output `output` (whose logical area is `area`) draws at `target`, front to
    /// back: the closed windows', and the overlay panels'; a dressed ghost's glasses with the
    /// map they are made and drawn under on the output, made once for the frame
    /// (`SceneGhost::with_glasses`; judgment-log 139). fx has begun the frame.
    pub(super) fn scene_ghosts(
        &mut self,
        output: OutputId,
        area: &Rect<f64, GlobalLogical>,
        target: koke_time::MonoTime,
    ) -> (Vec<SceneGhost>, Vec<SceneGhost>) {
        let (mut windows, mut panels) = (Vec::new(), Vec::new());
        let out = self.output_frame(output);
        let desk = self.outputs.desk_of(output);
        let bends = self.effects.may_run(Effect::Squeezimize);
        let drawn = self
            .fx
            .ghosts(output, desk, area, target, bends)
            .into_iter();
        let drawn: Vec<_> = drawn
            .map(|ghost| {
                let masks = ghost.image.masks.iter();
                let masks: Vec<_> = masks.map(|mask| mask.named(Snapshot::key)).collect();
                let scene = SceneGhost {
                    key: ghost.image.snapshot.key(),
                    id: ghost.image.id.clone(),
                    content: ghost.image.snapshot.content(),
                    drawn: ghost.drawn,
                    alpha: ghost.alpha as f32,
                    decodes: ghost.image.snapshot.decodes().to_vec(),
                    glass: Default::default(),
                    clip: ghost.image.clip,
                    look: ghost.look,
                };
                (ghost.place, scene, ghost.image.glasses.clone(), masks)
            })
            .collect();
        for (place, mut scene, glasses, masks) in drawn {
            scene.look = scene
                .look
                .and_then(|look| self.drawn_ghost_look(output, look));
            let scene = match &out {
                Some(out) => scene.with_glasses(glasses, masks, out),
                None => scene,
            };
            match place {
                GhostPlace::Window => windows.push(scene),
                GhostPlace::Surface => panels.push(scene),
            }
        }
        if !windows.is_empty() || !panels.is_empty() {
            self.effect_drawn(output, Effect::Zap);
        }
        (windows, panels)
    }

    /// `look`, a ghost's, as output `output` draws it on this frame; `None` if nothing of it is
    /// left but a move, a scale and a fade ([`GhostLook::resolved`]): the gate holds back the
    /// mesh, no pipeline of its shader is ready.
    fn drawn_ghost_look(&mut self, output: OutputId, look: GhostLook) -> Option<GhostLook> {
        let visual = self.drawn_look(output, look.visual);
        if visual.squeeze.is_some() {
            self.effect_drawn(output, Effect::Squeezimize);
        }
        GhostLook { visual, ..look }.resolved()
    }
}

/// Closing window `window` has no ghost, for `why`: said at DEBUG when nothing of it was drawn
/// yet, at INFO when its last contents could not be had (judgment-log 141).
fn closes_without_ghost(window: WindowId, why: NoSeed) {
    match why {
        NoSeed::NothingDrawn => tracing::debug!(?window, %why, "a closing window has no ghost"),
        NoSeed::NothingLeft => tracing::info!(?window, %why, "a closing window has no ghost"),
    }
}

/// What `seed` covers when the origin of its tree's root surface is at `tree`.
fn seed_area(
    seed: &SnapshotSeed,
    tree: Point<f64, GlobalLogical>,
) -> Option<Rect<f64, GlobalLogical>> {
    let origin = seed.origin();
    let size = seed.logical_size();
    let size = Size::new(size.w, size.h).ok()?;
    Rect::new(Point::new(tree.x() + origin.x, tree.y() + origin.y), size).ok()
}

/// What the policy's rules say, in fx's terms. A declared spring curve says nothing
/// yet (fx's transitions take curves of a duration; the spring comes with the effects, m4-plan
/// E1–E4): kokeWM's configuration decides then.
pub(super) fn said_of(choice: transitions::TransitionChoice) -> Said {
    match choice {
        transitions::TransitionChoice::AtOnce => Said::AtOnce,
        transitions::TransitionChoice::Configured => Said::Nothing,
        // fx runs the declared close effect on the ghost where it has it, else `otherwise`.
        transitions::TransitionChoice::UserEffect {
            effect,
            otherwise,
            timing,
        } => Said::Declared {
            effect,
            otherwise: Box::new(said_of(*otherwise)),
            timing: timing.and_then(|t| Some((t.duration, curve_of(&t.curve)?))),
        },
        transitions::TransitionChoice::Declared(animation) => {
            let Some(curve) = curve_of(&animation.curve) else {
                tracing::debug!("a declared spring closes as configured");
                return Said::Nothing;
            };
            let (effect, params) = match animation.effect {
                AnimationEffect::Fade => (EffectKind::Fade, None),
                AnimationEffect::Zoom { from_scale } => (
                    EffectKind::Zoom,
                    from_scale.map(|from_scale| EffectParams::Zoom { from_scale }),
                ),
                AnimationEffect::Zap => (EffectKind::Zap, None),
                AnimationEffect::Squeezimize { target } => (
                    EffectKind::Squeezimize,
                    Some(EffectParams::Squeezimize { target }),
                ),
                AnimationEffect::Slide { gap } => (
                    EffectKind::Slide,
                    gap.map(|gap_px| EffectParams::Slide { gap_px }),
                ),
                AnimationEffect::Crossfade => (EffectKind::Crossfade, None),
            };
            Said::Animate(TransitionSpec {
                effect,
                duration: animation.duration,
                curve,
                params,
            })
        }
    }
}

/// `curve` as koke-anim's; `None` for a spring.
fn curve_of(curve: &AnimationCurve) -> Option<koke_anim::Curve> {
    match curve {
        AnimationCurve::Linear => Some(koke_anim::Curve::Linear),
        AnimationCurve::Bezier { x1, y1, x2, y2 } => {
            koke_anim::CubicBezier::new(*x1, *y1, *x2, *y2)
                .ok()
                .map(koke_anim::Curve::CubicBezier)
        }
        AnimationCurve::Lut(values) => {
            let values: Vec<f64> = values.iter().map(|v| f64::from(*v)).collect();
            koke_anim::Lut::new(&values).ok().map(koke_anim::Curve::Lut)
        }
        AnimationCurve::Spring { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{curve_of, said_of};
    use crate::app::transitions::{Animation, AnimationCurve, AnimationEffect, TransitionChoice};
    use crate::fx::{EffectKind, EffectParams, Said};

    /// The policy's close rules in fx's terms: at once stays at once, configured says
    /// nothing, a declared animation is fx's spec; a declared spring says nothing yet.
    #[test]
    fn the_close_rules_say_in_fx_terms() {
        assert_eq!(said_of(TransitionChoice::AtOnce), Said::AtOnce);
        assert_eq!(said_of(TransitionChoice::Configured), Said::Nothing);
        let declared = |effect, curve| {
            said_of(TransitionChoice::Declared(Animation {
                effect,
                duration: Duration::from_millis(250),
                curve,
            }))
        };
        let Said::Animate(spec) = declared(
            AnimationEffect::Zoom {
                from_scale: Some(0.5),
            },
            AnimationCurve::Linear,
        ) else {
            panic!("a declared zoom animates");
        };
        assert_eq!(spec.effect, EffectKind::Zoom);
        assert_eq!(spec.duration, Duration::from_millis(250));
        assert_eq!(spec.params, Some(EffectParams::Zoom { from_scale: 0.5 }));
        assert_eq!(
            declared(
                AnimationEffect::Fade,
                AnimationCurve::Spring {
                    stiffness: 300.0,
                    damping: 20.0,
                    mass: 1.0,
                },
            ),
            Said::Nothing
        );
        assert_eq!(
            curve_of(&AnimationCurve::Bezier {
                x1: 0.0,
                y1: 0.544,
                x2: 0.44,
                y2: 1.0,
            }),
            Some(koke_anim::Curve::wf_circle())
        );
    }

    /// T-K6.10 (judgment-log 142.7; D13 of 142.1): a window an overview mode draws at an alpha
    /// of 0 in place (lifted onto its card) that closes takes no snapshot for a ghost nobody
    /// would see: one DEBUG line says so; a window drawn whole closes as before (no such line).
    #[cfg(feature = "testkit")]
    #[test]
    fn a_closing_window_drawn_at_an_alpha_of_0_in_place_has_no_ghost() {
        use crate::fx::InPlace;
        use crate::testkit::fixture::Fixture;
        use crate::testkit::log_capture::capture;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let lifted = fixture.map_toplevel(&mut client).expect("a toplevel");
        let lifted_id = fixture.state().windows().focus().expect("the window");
        let whole = fixture.map_toplevel(&mut client).expect("a toplevel");
        fixture.state_mut().fx_mut().set_in_place(Some(InPlace {
            alphas: [(lifted_id, 0.0)].into(),
            front: None,
        }));
        let said = |log: &crate::testkit::log_capture::CapturedLog| {
            log.lines("a closing window drawn at an alpha of 0 in place has no ghost")
                .len()
        };
        let ((), log) = capture(|| {
            client.destroy_toplevel(lifted).expect("destroyed");
            fixture.roundtrip(&mut client).expect("a roundtrip");
        });
        assert_eq!(said(&log), 1, "the lifted window");
        let ((), log) = capture(|| {
            client.destroy_toplevel(whole).expect("destroyed");
            fixture.roundtrip(&mut client).expect("a roundtrip");
        });
        assert_eq!(said(&log), 0, "the whole one");
    }
}
