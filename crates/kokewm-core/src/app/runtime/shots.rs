// SPDX-License-Identifier: GPL-3.0-or-later
//! The window shots' draws in the loop (judgment-log 149.8, plan section 5 S3b): after the
//! shares' jobs, one waiting shot a loop is drawn into a layer of its own and its capture
//! encoded into the compositor's memory; the State decides which (`State::window_shot_due`)
//! and admits it (`State::window_shot_admit`).
//!
//! For each waiting shot, oldest first: the draws the renderer dropped are followed first (as
//! before each share's job); its look is made (dressed in the shot's own pieces, whose texts
//! ask the worker even while it waits, or undressed and why); the State answers whether it
//! draws now. The one that draws has its layer's extent seen without a draw; from there the
//! step has one exit, whatever ends it: refused at its admission, its layer refused or not
//! drawn, its capture not submitted, or submitted. At that exit a draw of the shot's own image
//! still pending is cancelled, and everything of the shot's layer is forgotten
//! (`WindowLayers::forget_shot`): no stream, card or other shot reads its key. A submitted
//! capture records the snapshot copies queued, as a share's first submission does.

use koke_resource::retire::GpuPoint;
use koke_time::Clock as _;
use smithay::backend::renderer::utils::Buffer;

use super::Runtime;
use crate::app::screenshot::{Due, ShotJob, ShotLook};
use crate::app::ui::paint::cards::CardPieces;
use crate::app::window_layers::WindowLayer;
use crate::app::window_layers::decorated::{LayerFailed, ShotLayer};
use crate::capture::{Audience, CaptureHistory};
use crate::elements::effect::Radii;
use crate::vk_smithay::texture::VkTexture;

/// Why a shot whose layer would show nothing fails.
const NOTHING: &str = "nothing of the window is drawn";

impl Runtime {
    /// Draws the waiting window `shots` (oldest first) the State answers due, one at most:
    /// the points of the submissions and the client buffers they sample go into `holds`.
    pub(super) fn draw_window_shots(
        &mut self,
        shots: Vec<ShotJob>,
        holds: &mut Vec<(GpuPoint, Vec<Buffer>)>,
    ) {
        self.state.window_shots_step_begins();
        let now = self.clock.now();
        for job in shots {
            self.follow_dropped_draws();
            let (look, pieces) = self.shot_look(&job);
            match self.state.window_shot_due(&job, look, now) {
                Due::Draw => self.draw_window_shot(&job, pieces.as_ref(), holds),
                Due::Wait | Due::Behind | Due::Failed => {}
            }
        }
    }

    /// How `job`'s shot looks now: dressed in its own pieces, or undressed and why.
    fn shot_look(&mut self, job: &ShotJob) -> (ShotLook, Option<CardPieces<VkTexture>>) {
        if job.raw {
            return (ShotLook::Raw, None);
        }
        let made = self
            .state
            .shot_dress(job.id, job.scale)
            .and_then(|spot| self.state.shot_pieces(job.id, job.viewer, &spot, &self.vk));
        match made {
            Ok(made) if (self.state).texts_hidden_from(made.pieces.pieces(), Audience::Shot) => {
                (ShotLook::Withheld, None)
            }
            Ok(made) => {
                let look = ShotLook::made(made.pieces.draw_in_an_image(), made.unready);
                let pieces = matches!(look, ShotLook::Dressed { .. }).then_some(made.pieces);
                (look, pieces)
            }
            Err(reason) => (ShotLook::Undressed(reason), None),
        }
    }

    /// Draws `job`'s shot, dressed in `pieces` (undressed without), and encodes its capture.
    fn draw_window_shot(
        &mut self,
        job: &ShotJob,
        pieces: Option<&CardPieces<VkTexture>>,
        holds: &mut Vec<(GpuPoint, Vec<Buffer>)>,
    ) {
        let kind = || match pieces {
            Some(pieces) => ShotLayer::Dressed(pieces.layer_decoration()),
            None => ShotLayer::Raw,
        };
        let extent = (self.layers).shot_extent(&mut self.vk, &job.window, kind(), job.scale, job.n);
        let mut layer = None;
        let submitted = match extent {
            Some(extent) => self.lease_and_encode(job, pieces, extent, kind(), &mut layer, holds),
            None => {
                self.state.window_shot_failed(job.n, NOTHING);
                false
            }
        };
        // The one exit, whatever ended the draw.
        if !submitted && let Some(layer) = &layer {
            self.vk.cancel_offscreen(&layer.image);
        }
        self.layers.forget_shot(&job.window, job.n);
    }

    /// Admits `job`'s shot of `extent`, leases and draws its layer showing `kind` (kept in
    /// `layer`) and encodes its capture: whether the capture was submitted. Each refusal or
    /// failure fails the shot.
    fn lease_and_encode(
        &mut self,
        job: &ShotJob,
        pieces: Option<&CardPieces<VkTexture>>,
        extent: smithay::utils::Size<i32, smithay::utils::Physical>,
        kind: ShotLayer<'_>,
        layer: &mut Option<WindowLayer>,
        holds: &mut Vec<(GpuPoint, Vec<Buffer>)>,
    ) -> bool {
        let reserve = self.stream_reserve();
        let client = pieces
            .filter(|pieces| pieces.client_radii() != Radii::SQUARE)
            .map(|_| client_size(&job.window, job.scale));
        let pool = self.vk.offscreen_use();
        let Some(admitted) = (self.state).window_shot_admit(job, extent, pool, reserve, client)
        else {
            return false;
        };
        match (self.layers).shot_layer(&mut self.vk, &job.window, kind, job.scale, job.n) {
            Ok(Some(drawn)) => {
                (self.state).window_shot_drawn(job.n, drawn.rect, drawn.geometry);
                *layer = Some(drawn);
            }
            Ok(None) => {
                self.state.window_shot_failed(job.n, NOTHING);
                return false;
            }
            Err(LayerFailed::Refused(e)) => {
                let why = format!("the renderer refused the shot's layer an image: {e}");
                self.state.window_shot_failed(job.n, why);
                return false;
            }
            Err(LayerFailed::Failed(e)) => {
                let why = format!("the shot's layer could not be drawn: {e}");
                self.state.window_shot_failed(job.n, why);
                return false;
            }
        }
        let Some(encode) = self.state.window_shot_encode(admitted) else {
            return false;
        };
        let Some(drawn) = layer.as_ref() else {
            return false;
        };
        let size = match koke_geom::Size::new(extent.w, extent.h) {
            Ok(size) => size,
            Err(_) => {
                self.state.window_shot_failed(job.n, NOTHING);
                return false;
            }
        };
        let origin = koke_geom::Point::new(0, 0);
        match (self.vk).capture_layer(
            &drawn.image,
            origin,
            size,
            &CaptureHistory::new(),
            vec![encode],
        ) {
            Ok(Some(point)) => {
                // The first submission records the snapshot copies queued (CP-M4-4 R2-6).
                self.state.effects_snapshots_recorded(point, None);
                holds.push((point, Vec::new()));
                true
            }
            Ok(None) => {
                self.state
                    .window_shot_failed(job.n, "the renderer drew nothing of it");
                false
            }
            Err(e) => {
                let why = format!("its capture could not be encoded: {e}");
                self.state.window_shot_failed(job.n, why);
                false
            }
        }
    }

    /// The pool bytes the live window streams' layers take, which a shot's layer leaves
    /// free (`WindowLayers::stream_bytes` of `State::window_streams`).
    pub(super) fn stream_reserve(&self) -> u64 {
        let streams: Vec<_> = (self.state.window_streams().into_iter())
            .filter_map(|(id, scale, size)| {
                let window = self.state.windows().get(id)?.window().clone();
                Some((window, scale, size))
            })
            .collect();
        self.layers.stream_bytes(&streams)
    }
}

/// The size of `window`'s client tree at `scale` in pixels (what a rounded client's own layer
/// of a shot covers, at most), rounded out.
fn client_size(window: &smithay::desktop::Window, scale: koke_geom::Scale120) -> (i32, i32) {
    let bbox = window.bbox();
    let scale = scale.as_f64();
    let side = |logical: i32| (f64::from(logical) * scale).ceil() as i32;
    (side(bbox.size.w), side(bbox.size.h))
}
