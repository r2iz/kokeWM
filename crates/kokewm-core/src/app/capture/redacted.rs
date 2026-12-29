// SPDX-License-Identifier: GPL-3.0-or-later
//! The scenes the captures of an output are encoded from while they are not shown all that
//! its display shows (ADR-045 decisions 3 and 6).
//!
//! The output's own scene, which its display and its other captures show, is left as it is.
//! What it drew is drawn once more into an FP16 scene like it (the same pixels, transform and
//! color), with the withheld windows and panels black ([`Withheld`]), and the captures ride on
//! that draw: they get the same picture otherwise, the cursor and the warp of the output
//! included. What only the scanout shows (the capture indicator, a pick's cover) is in no
//! capture, and not in such a scene either.
//!
//! A scene is made as the first capture asks for it, one for each audience of an output, and
//! let go once none did for [`KEPT`]. Smithay's damage tracker draws what changed in it. Its
//! history is its own: a capture that moves from the output's scene to it, or back, is encoded
//! whole (`crate::capture::ScenePoint`). When more is withheld than before, a new one takes its
//! place: neither its pixels nor the blurs it kept show what they did.
//!
//! Captures whose scene could not be drawn wait for [`TRY_AGAIN`] ([`RedactedWaits`]): what
//! refused it (no memory for a scene, say) seldom goes with the next frame. A cast's own
//! deadline does not wake the outputs meanwhile. New rules end the wait.
//!
//! A decoration's live shader fill draws nothing here (its fallback, as on an overview's card):
//! it writes what lies under it into a texture that the display's scene draws too.

use std::time::Duration;

use koke_color::{AdaptTarget, EncodePlan};
use koke_geom::OutputFrame;
use koke_resource::census::{Census, Tracked};
use koke_time::{Clock as _, MonoTime};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::utils::Buffer;

use super::offscreen::{OffscreenWork, render_error};
use super::{Paced, SourceKey};
use crate::app::State;
use crate::app::census_keys::CAPTURE_REDACTED_SCENES;
use crate::app::effects::{SceneGlasses as _, out_of_blur_images};
use crate::capture::Audience;
use crate::elements::overlay::{OverlayCache, redacted_elements};
use crate::elements::scene::{OutputElement, SceneSnapshot};
use crate::elements::withheld::{RedactedCaptures, Withheld};
use crate::geom_bridge::{mode_size_to_smithay, render_scale_to_smithay, transform_to_smithay};
use crate::input::OutputId;
use crate::output::capture::CaptureView as _;
use crate::output::render_state::{FrameError, OutputRenderState};
use crate::output::view::PostView as _;
use crate::output::{
    OutputPresenter, OutputSceneOps, OutputViewSource as _, PresentError, PresentRenderer as _,
};
use crate::vk_smithay::texture::VkFramebuffer;
use crate::vk_smithay::view::OutputRenderer;
use crate::vk_smithay::{OutputScene, VkRenderer};

/// How long a scene is kept after the last capture encoded from it: past the pauses of a share
/// of a still desktop, whose next change is then drawn and told alone (a clock's, say).
pub(crate) const KEPT: Duration = Duration::from_secs(10);

/// How long captures wait after a draw of their scene that failed.
const TRY_AGAIN: Duration = Duration::from_secs(1);

/// The bytes of a pixel of a scene: FP16 RGBA, as an output's.
const BYTES_PER_PIXEL: u64 = 8;

/// How an output draws its frames: what a scene of its captures has in common with its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DrawnAs {
    pub(crate) frame: OutputFrame,
    pub(crate) encode: EncodePlan,
    pub(crate) target: AdaptTarget,
}

impl DrawnAs {
    /// How `output` draws its frames now.
    pub(crate) fn of<S: OutputSceneOps, P: OutputPresenter>(
        output: &OutputRenderState<S, P>,
    ) -> Self {
        Self {
            frame: *output.frame(),
            encode: *output.encode(),
            target: output.adapt_target(),
        }
    }
}

/// The captures whose scene could not be drawn, by output and audience.
#[derive(Debug, Default)]
pub(super) struct RedactedWaits(Vec<Failing>);

#[derive(Debug)]
struct Failing {
    of: (OutputId, Audience),
    /// When they are drawn again; `None` once that came.
    until: Option<MonoTime>,
}

impl RedactedWaits {
    /// A draw of the captures `of` failed at `now`. Returns whether the one before did not.
    fn failed(&mut self, of: (OutputId, Audience), now: MonoTime) -> bool {
        let first = !self.0.iter().any(|failing| failing.of == of);
        self.drawn(of);
        self.0.push(Failing {
            of,
            until: Some(now.checked_add(TRY_AGAIN).unwrap_or(now)),
        });
        first
    }

    /// What is hidden changed: whatever failed may do now.
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    /// The captures `of` were drawn.
    fn drawn(&mut self, of: (OutputId, Audience)) {
        self.0.retain(|failing| failing.of != of);
    }

    /// Whether the captures `of` are not to be drawn yet.
    pub(super) fn wait(&self, of: (OutputId, Audience)) -> bool {
        (self.0.iter()).any(|failing| failing.of == of && failing.until.is_some())
    }

    /// Those whose wait is over at `now` may be drawn.
    fn passed(&mut self, now: MonoTime) {
        for failing in &mut self.0 {
            failing.until = failing.until.filter(|until| *until > now);
        }
    }

    fn deadline(&self) -> Option<MonoTime> {
        self.0.iter().filter_map(|failing| failing.until).min()
    }
}

impl State {
    /// The captures of output `id` for `audience` could not be drawn without what is hidden
    /// from them: they wait. Returns whether they had been until now.
    pub(in crate::app) fn redacted_captures_failed(
        &mut self,
        id: OutputId,
        audience: Audience,
    ) -> bool {
        let now = self.clock.now();
        self.capture.redacted_waits.failed((id, audience), now)
    }

    /// The captures of output `id` for `audience` were drawn without what is hidden from them.
    pub(in crate::app) fn redacted_captures_drawn(&mut self, id: OutputId, audience: Audience) {
        self.capture.redacted_waits.drawn((id, audience));
    }

    /// When captures that wait since a draw that failed are next drawn.
    pub(in crate::app) fn redacted_captures_deadline(&self) -> Option<MonoTime> {
        self.capture.redacted_waits.deadline()
    }

    /// Whether the paced sinks of `key` wait, an output's, since a draw that failed.
    pub(in crate::app) fn shares_wait(&self, key: Paced) -> bool {
        match key {
            Paced::Frames(SourceKey::Output(id)) => {
                self.capture.redacted_waits.wait((id, Audience::Share))
            }
            Paced::Frames(SourceKey::Toplevel(_)) | Paced::Cursor(_) | Paced::Nothing => false,
        }
    }

    /// The captures whose wait is over at `now` are drawn with their outputs' next frames.
    pub(in crate::app) fn redacted_captures_due(&mut self, now: MonoTime) {
        self.capture.redacted_waits.passed(now);
    }
}

/// The scenes kept.
#[derive(Debug)]
pub(crate) struct RedactedScenes {
    scenes: Vec<RedactedScene>,
    census: Census,
}

#[derive(Debug)]
struct RedactedScene {
    of: (OutputId, Audience),
    drawn_as: DrawnAs,
    scene: OutputScene,
    damage: OutputDamageTracker,
    overlays: OverlayCache,
    /// What the latest draw withheld.
    withheld: Withheld,
    /// Its glasses are blurred; their tint alone shows once a blur's images could not be
    /// allocated.
    blurs: bool,
    /// The latest draw did not end well: the next one draws all of it.
    torn: bool,
    used: MonoTime,
    _tracked: Tracked,
}

impl RedactedScenes {
    /// None yet; each is counted in `census` (`capture.redacted_scenes`).
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            scenes: Vec::new(),
            census: census.clone(),
        }
    }

    /// Lets go of the scenes no capture was encoded from lately.
    pub(crate) fn sweep(&mut self, now: MonoTime) {
        self.scenes
            .retain(|scene| now.saturating_duration_since(scene.used) < KEPT);
    }

    /// Lets go of every scene (the device is lost: they are of the old one).
    pub(crate) fn clear(&mut self) {
        self.scenes.clear();
    }

    /// Draws `snapshot`, which output `id` drew as `drawn_as` says, without what `redacted`
    /// withholds, and its captures from it. `None` when nothing was submitted. After a failure
    /// the captures are not drawn, and ask again.
    pub(crate) fn draw(
        &mut self,
        vk: &mut VkRenderer,
        (id, drawn_as): (OutputId, DrawnAs),
        snapshot: &SceneSnapshot,
        redacted: &RedactedCaptures,
        now: MonoTime,
    ) -> Result<Option<OffscreenWork>, FrameError> {
        let of = (id, redacted.audience);
        let kept = self.scenes.iter().position(|s| {
            s.of == of && s.drawn_as == drawn_as && !redacted.withheld.exceeds(&s.withheld)
        });
        let index = match kept {
            Some(index) => index,
            None => {
                self.scenes.retain(|s| s.of != of);
                self.scenes
                    .push(RedactedScene::new(vk, &self.census, of, drawn_as, now)?);
                self.scenes.len() - 1
            }
        };
        let scene = &mut self.scenes[index];
        scene.used = now;
        scene.withheld = redacted.withheld.clone();
        let drawn = scene.draw(vk, snapshot, redacted);
        if (drawn.as_ref().err()).is_some_and(out_of_blur_images) {
            scene.blurs = false;
        }
        drawn
    }
}

impl RedactedScene {
    fn new(
        vk: &mut VkRenderer,
        census: &Census,
        of: (OutputId, Audience),
        drawn_as: DrawnAs,
        now: MonoTime,
    ) -> Result<Self, FrameError> {
        let DrawnAs { frame, encode, .. } = drawn_as;
        let size = frame.mode_size();
        let mut scene = vk.create_output_scene(size).map_err(render_error)?;
        scene.set_encode(&encode);
        let pixels = u64::from(size.w().unsigned_abs()) * u64::from(size.h().unsigned_abs());
        Ok(Self {
            of,
            drawn_as,
            scene,
            damage: OutputDamageTracker::new(
                mode_size_to_smithay(size),
                render_scale_to_smithay(frame.scale()),
                transform_to_smithay(frame.transform()),
            ),
            overlays: OverlayCache::new(),
            withheld: Withheld::default(),
            blurs: true,
            torn: false,
            used: now,
            _tracked: census.track_bytes(CAPTURE_REDACTED_SCENES, pixels * BYTES_PER_PIXEL),
        })
    }

    fn draw(
        &mut self,
        vk: &mut VkRenderer,
        snapshot: &SceneSnapshot,
        redacted: &RedactedCaptures,
    ) -> Result<Option<OffscreenWork>, FrameError> {
        let DrawnAs { frame, target, .. } = self.drawn_as;
        // What the display's frames marked stale of its glasses is not this scene's.
        self.scene.retain_stale(&|_| false);
        if !self.scene.is_known() {
            // Its memory may be a scene's that showed what is withheld now.
            self.scene.clear_first();
        }
        let torn = std::mem::replace(&mut self.torn, true);
        let age = usize::from(self.scene.is_known() && !torn);
        let warp = (snapshot.post.as_ref())
            .and_then(|post| post.warp)
            .and_then(|warp| warp.on(&frame));
        let mut view = vk.view(&mut self.scene);
        let placed = redacted_elements(
            &mut view,
            snapshot,
            &redacted.withheld,
            &frame,
            &mut self.overlays,
            target,
        )
        .map_err(render_error)?;
        let mut elements = placed.elements;
        if !self.blurs {
            elements.retain(|element| !element.is_glass());
        }
        let client_buffers: Vec<Buffer> = elements
            .iter()
            .flat_map(OutputElement::client_buffers)
            .cloned()
            .collect();
        let cursor = elements
            .iter()
            .filter_map(OutputElement::tile_region)
            .reduce(|a, b| a.merge(b));
        view.show_cursor(cursor);
        view.post_process(warp);
        view.ride(redacted.captures.clone());
        let rendered = self.damage.render_output(
            &mut view,
            &mut VkFramebuffer::offscreen(frame.mode_size()),
            age,
            &elements,
            Color32F::BLACK,
        );
        match rendered {
            Ok(result) => {
                // The captures no frame carried: from the scene as it is.
                let rest = view.capture_rest();
                self.torn = false;
                if result.damage.is_none() {
                    return rest
                        .map(|point| point.map(OffscreenWork::captures))
                        .map_err(render_error);
                }
                match OutputRenderer::completion_point(&result.sync) {
                    Some(point) => Ok(Some(OffscreenWork {
                        point,
                        client_buffers,
                    })),
                    None => Err(FrameError {
                        error: PresentError::NonExportableRenderFence,
                        client_buffers,
                    }),
                }
            }
            Err(e) => {
                view.abandon_rest();
                Err(FrameError {
                    error: PresentError::Render(Box::new(e)),
                    client_buffers,
                })
            }
        }
    }
}
