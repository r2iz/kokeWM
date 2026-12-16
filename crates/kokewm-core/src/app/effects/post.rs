// SPDX-License-Identifier: GPL-3.0-or-later
//! The post-processing of the outputs' frames (ADR-027 decisions 12 and 13; m4-plan E17,
//! E18): an output's screen zoom (`zoom`) or fisheye lens (`fisheye`) makes its frames'
//! encodes show the scene through a warp ([`PostWarp`]) about the pointer. Their levels ease
//! in fx (`fx::OutputLevel`); the lens wins over the zoom while it shows (they do not
//! compose: J-1180).
//!
//! Both are heavy effects: each starts only through the gate (`Effects::admit`: its trial
//! marker), its frames that settle (done on the GPU, shown) use and prove it, their
//! post-processing time goes to the budget's Post window of the output, and once the budget
//! sends it back (or a device loss during its trial quarantines it) the output is as it is
//! again. A post-processed frame is never a candidate for direct scanout (M5a): its
//! encodes read the whole scene. They rewrite every pixel of the output too, so each frame
//! drawn through a warp damages all of it (its marker's commit changes with every such
//! scene): the display target takes the whole frame, not only what its elements changed
//! (a nested host shows only what is damaged).

use std::collections::BTreeMap;

use koke_geom::{OutputLogical, Point};
use koke_time::MonoTime;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::CommitCounter;

use koke_anim::Curve;

use super::{Effect, PassKind};
use crate::app::State;
use crate::elements::commit::commit_of;
use crate::elements::scene::{PostWarp, ScenePost};
use crate::fx::{EffectKind, OutputLevel, TransitionSpec};
use crate::input::OutputId;

/// How long an output keeps its post-processing's marker over all of it once its warp
/// ended: the frames of that time repaint every buffer a warped frame left; then the marker
/// goes (its going damages the output once more).
const ENDING: std::time::Duration = std::time::Duration::from_secs(1);

/// The outputs post-processed lately: their markers, where their warps center, the effect
/// their latest frame drew, and when their warps ended.
#[derive(Debug, Default)]
pub(crate) struct Posts {
    outputs: BTreeMap<OutputId, PostOutput>,
}

#[derive(Debug)]
struct PostOutput {
    marker: Id,
    /// Where the warp centers, relative to the output's logical origin (it stays at its
    /// place on the output while the output moves: CP-M4-4 R4-4): the pointer, while it is
    /// on the output.
    center: Point<f64, OutputLogical>,
    /// The target of the first frame without a warp, once the warp ended.
    ended: Option<MonoTime>,
    /// The scenes built through a warp so far: each damages all of the output.
    warped: u64,
}

impl State {
    /// The post-processing of output `output`'s frame for `target` (after fx began it): its
    /// warp while it has one, then its marker alone for [`ENDING`].
    pub(crate) fn scene_post(&mut self, output: OutputId, target: MonoTime) -> Option<ScenePost> {
        let lens = self.fx.level(output, OutputLevel::Lens, target);
        let zoom = self.fx.level(output, OutputLevel::Zoom, target);
        let effect = if lens > 0.0 {
            Some(Effect::Fisheye)
        } else if zoom > 1.0 {
            Some(Effect::ScreenZoom)
        } else {
            None
        };
        // The budget sent it back, or a device loss quarantined it: the output is as it is
        // again (ADR-027 decisions 12 and 13).
        if let Some(effect) = effect
            && self.effects.is_withdrawn(effect)
        {
            self.fx
                .set_level(output, OutputLevel::Lens, 0.0, None, target);
            self.fx
                .set_level(output, OutputLevel::Zoom, 1.0, None, target);
            return self.scene_post(output, target);
        }
        if effect.is_none() && !self.posts.outputs.contains_key(&output) {
            return None;
        }
        let area = self
            .output_frame(output)
            .map(|frame| frame.logical_rect().to_f64());
        let pointer = self
            .pointer_output()
            .filter(|&on| on == output)
            .map(|_| self.pointer_location())
            .zip(area)
            .map(|(at, area)| Point::new(at.x() - area.left(), at.y() - area.top()));
        let middle = area.map(|r| Point::new(r.width() / 2.0, r.height() / 2.0));
        let entry = self
            .posts
            .outputs
            .entry(output)
            .or_insert_with(|| PostOutput {
                marker: Id::new(),
                center: pointer.or(middle).unwrap_or(Point::new(0.0, 0.0)),
                ended: None,
                warped: 0,
            });
        if let Some(pointer) = pointer {
            entry.center = pointer;
        }
        // On the output as it is now: where it is, and within it if it shrank.
        let center = area.map_or(Point::new(0.0, 0.0), |r| {
            Point::new(
                r.left() + entry.center.x().clamp(0.0, r.width()),
                r.top() + entry.center.y().clamp(0.0, r.height()),
            )
        });
        if effect.is_some() {
            entry.ended = None;
        } else {
            let ended = *entry.ended.get_or_insert(target);
            if ended.checked_add(ENDING).is_some_and(|gone| target >= gone) {
                self.posts.outputs.remove(&output);
                return None;
            }
        }
        if effect.is_some() {
            entry.warped += 1;
        }
        let marker = entry.marker.clone();
        let warped = entry.warped;
        // The frame's encode warps for the effect: its Post pass is the effect's, and its
        // submission uses its trial (J-1210).
        if let Some(effect) = effect {
            self.effect_pass_used(output, PassKind::Post, effect);
        }
        let warp = match effect {
            Some(Effect::Fisheye) => {
                let lens_look = self.config().effects.fisheye;
                Some(PostWarp::Fisheye {
                    center,
                    radius: lens_look.radius,
                    zoom: 1.0 + (lens_look.zoom - 1.0) * lens.min(1.0),
                })
            }
            Some(_) => Some(PostWarp::Zoom {
                center,
                factor: zoom,
                nearest: self.config().effects.zoom.nearest,
            }),
            None => None,
        };
        Some(ScenePost {
            warp,
            marker,
            commit: post_commit(warp, warped),
        })
    }

    /// The smoothing of the levels of the outputs' post-processing: the zoom's.
    pub(super) fn post_smoothing(&self) -> Option<TransitionSpec> {
        let smoothing = self.config().effects.zoom.smoothing;
        (!smoothing.is_zero()).then(|| TransitionSpec {
            effect: EffectKind::Fade,
            duration: smoothing,
            curve: Curve::wf_circle(),
            params: None,
        })
    }

    /// `output` went: its post-processing with it.
    pub(crate) fn posts_output_gone(&mut self, output: OutputId) {
        self.posts.outputs.remove(&output);
        self.fx.output_gone(output);
    }
}

/// A commit that changes with `warp` and with the count of the scenes built through a warp,
/// `warped`.
fn post_commit(warp: Option<PostWarp>, warped: u64) -> CommitCounter {
    commit_of(&(warp, warped))
}

#[cfg(test)]
mod tests;
