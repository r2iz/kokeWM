// SPDX-License-Identifier: GPL-3.0-or-later
//! The scene of one output: the FP16 scene buffer, its backdrops, its history, its encode
//! plan and the LUT its own frames are shown through, what changed in it frame by frame (for its captures) and the captures its next frame
//! carries.

use std::sync::Arc;

use koke_color::{Lut3, OutputColor};
use koke_geom::{Framebuffer, Size};
use koke_render::history::{SceneContents, SceneHistory};
use koke_render::{Backdrops, RenderError, Renderer, SceneBuffer};
use smithay::utils::{Physical, Rectangle};

use self::correction::Correction;
use super::renderer::capture::Riding;
use crate::capture::CaptureHistory;
use crate::output::{EncodePlan, OutputSceneOps};

mod correction;

/// What a frame of a scene borrows of it.
pub(crate) struct FrameParts<'a> {
    pub(crate) buffer: &'a mut SceneBuffer,
    pub(crate) backdrops: &'a mut Backdrops,
    pub(crate) history: &'a mut SceneHistory,
    pub(crate) changes: &'a mut CaptureHistory,
    pub(crate) riding: Vec<Riding>,
    pub(super) correction: Option<&'a mut Correction>,
}

/// The scene of one output, lent to its view for each frame.
#[derive(Debug)]
pub(crate) struct OutputScene {
    buffer: SceneBuffer,
    backdrops: Backdrops,
    history: SceneHistory,
    encode: EncodePlan,
    blue_noise: bool,
    correction: Option<Correction>,
    /// What each frame changed, for the captures (ADR-010 decision 9).
    changes: CaptureHistory,
    /// The captures the next frame carries (`CaptureView::ride`).
    riding: Vec<Riding>,
    /// Where the next frame shows the cursor, drawn or not (`CaptureView::show_cursor`).
    cursor: Option<Rectangle<i32, Physical>>,
    /// What the next frame shows the scene through (`PostView::post_process`).
    warp: Option<koke_render::Warp>,
    /// The next frame may go in a single pass (`OutputSceneOps::set_single_pass`).
    single_pass: bool,
    /// The next frame clears it whole first ([`OutputScene::clear_first`]).
    clear: bool,
}

impl OutputScene {
    /// The scene of `buffer`, whose contents are unknown until a frame redraws all of it,
    /// encoded with the SDR plan.
    pub(crate) fn new(buffer: SceneBuffer) -> Self {
        Self {
            buffer,
            backdrops: Backdrops::new(),
            history: SceneHistory::new(),
            encode: OutputColor::Sdr.encode_plan(),
            blue_noise: false,
            correction: None,
            changes: CaptureHistory::new(),
            riding: Vec::new(),
            cursor: None,
            warp: None,
            single_pass: false,
            clear: false,
        }
    }

    pub(crate) fn blue_noise(&self) -> bool {
        self.blue_noise
    }

    pub(crate) fn set_blue_noise(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.blue_noise, enabled) != enabled
    }

    /// Shows the next frames through `lut`, or as they are. Returns whether that is another LUT
    /// than before: the presented buffers then hold stale encodings, and the caller invalidates.
    pub(crate) fn correct(&mut self, lut: Option<Arc<Lut3>>) -> bool {
        let same = self.correction.as_ref().map(Correction::lut) == lut.as_ref();
        if !same {
            self.correction = lut.map(Correction::new);
        }
        !same
    }

    /// Forgets a LUT that the GPU did not take: the next [`correct`](Self::correct) with it is
    /// a change, and it is tried again.
    pub(crate) fn forget_refused_correction(&mut self) {
        self.correction.take_if(|c| c.is_refused());
    }

    /// As if the GPU had not taken the LUT.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn refuse_correction(&mut self) {
        self.correction.as_mut().expect("a LUT").refuse();
    }

    /// The GPU will not take the LUT when the next frame asks it to.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn refuse_correction_once_asked(&mut self) {
        (self.correction.as_mut().expect("a LUT")).refuse_once_asked();
    }

    /// The LUT the frames are shown through now. An HDR encode shows its colors as they are:
    /// the scene keeps its LUT for a later SDR one.
    pub(crate) fn corrected_by(&self) -> Option<&Arc<Lut3>> {
        self.correction
            .as_ref()
            .filter(|c| self.encode.code_values_pass_through() && !c.is_refused())
            .map(Correction::lut)
    }

    /// Makes what the frame about to start needs to show the scene through its LUT. An error
    /// is a lost device's.
    pub(crate) fn prepare_correction(
        &mut self,
        renderer: &mut Renderer,
    ) -> Result<(), RenderError> {
        match &mut self.correction {
            Some(correction) if self.encode.code_values_pass_through() => {
                correction.prepare(renderer)
            }
            _ => Ok(()),
        }
    }

    /// The next frame shows the scene through `warp` (`None`: as it is).
    pub(crate) fn post_process(&mut self, warp: Option<koke_render::Warp>) {
        self.warp = warp;
    }

    /// What the frame about to start shows the scene through, taken: a frame that was not
    /// told shows it as it is.
    pub(crate) fn take_warp(&mut self) -> Option<koke_render::Warp> {
        self.warp.take()
    }

    /// Whether the frame about to start may go in a single pass, taken: a frame that was not
    /// told may not.
    pub(crate) fn take_single_pass(&mut self) -> bool {
        std::mem::take(&mut self.single_pass)
    }

    /// The next frame clears all of the scene before it draws: whatever its memory held is read
    /// by none of its elements, those that read under what is opaque included (a user's
    /// shader), where the frame draws nothing.
    pub(crate) fn clear_first(&mut self) {
        self.clear = true;
    }

    /// Whether the frame about to start clears the scene first, taken: a frame that was not
    /// told need not.
    pub(crate) fn take_clear(&mut self) -> bool {
        std::mem::take(&mut self.clear)
    }

    /// The next frame shows the cursor over `region` (`None`: no cursor), drawn or not.
    pub(crate) fn show_cursor(&mut self, region: Option<Rectangle<i32, Physical>>) {
        self.cursor = region;
    }

    /// Where the frame about to start shows the cursor, taken: a frame that was not told
    /// shows none unless it draws one.
    pub(crate) fn take_shown_cursor(&mut self) -> Option<Rectangle<i32, Physical>> {
        self.cursor.take()
    }

    /// Its backdrops (its glasses' blurs among them).
    pub(crate) fn backdrops(&self) -> &Backdrops {
        &self.backdrops
    }

    /// Its backdrops, to change (a glass forgotten).
    pub(crate) fn backdrops_mut(&mut self) -> &mut Backdrops {
        &mut self.backdrops
    }

    /// The plan the frames of this scene encode with.
    pub(crate) fn encode_plan(&self) -> EncodePlan {
        self.encode
    }

    /// The buffer, which a frame records into, its backdrops, which the frame captures into
    /// and draws, and the history, which the same frame begins and commits.
    #[cfg(test)]
    pub(crate) fn parts_mut(&mut self) -> (&mut SceneBuffer, &mut Backdrops, &mut SceneHistory) {
        (&mut self.buffer, &mut self.backdrops, &mut self.history)
    }

    /// [`OutputScene::parts_mut`], and what the frames changed, which the frame adds to, and
    /// the captures it carries, which it takes.
    pub(crate) fn frame_parts_mut(&mut self) -> FrameParts<'_> {
        FrameParts {
            buffer: &mut self.buffer,
            backdrops: &mut self.backdrops,
            history: &mut self.history,
            changes: &mut self.changes,
            riding: std::mem::take(&mut self.riding),
            correction: self.correction.as_mut(),
        }
    }

    /// Gives the next frame `riding` to carry, after those it carries already.
    pub(crate) fn ride(&mut self, riding: impl IntoIterator<Item = Riding>) {
        self.riding.extend(riding);
    }

    /// The captures no frame carried, taken; the buffer, and what the frames changed in it,
    /// for an encode without a frame.
    pub(crate) fn capture_only_parts_mut(
        &mut self,
    ) -> (Vec<Riding>, &mut SceneBuffer, &CaptureHistory) {
        (
            std::mem::take(&mut self.riding),
            &mut self.buffer,
            &self.changes,
        )
    }

    /// The scene as a texture the frames of other scenes draw.
    pub(crate) fn texture(&self) -> koke_render::Texture {
        self.buffer.texture()
    }

    /// Whether the buffer holds the latest frame (a frame must redraw it all otherwise).
    pub(crate) fn is_known(&self) -> bool {
        self.history.contents() == SceneContents::Known
    }
}

impl OutputSceneOps for OutputScene {
    fn invalidate(&mut self) {
        self.history.invalidate();
    }

    fn size(&self) -> Size<i32, Framebuffer> {
        self.buffer.size()
    }

    fn set_encode(&mut self, plan: &EncodePlan) {
        self.encode = *plan;
    }

    fn correct_as(&mut self, replaced: &Self) {
        let lut = replaced.correction.as_ref().map(Correction::lut);
        self.correction = lut.cloned().map(Correction::new);
    }

    fn is_stale(&self) -> bool {
        self.buffer.is_stale()
    }

    fn has_held_cursor(&self) -> bool {
        self.buffer.cursor().is_some()
    }

    fn set_single_pass(&mut self, allow: bool) {
        self.single_pass = allow;
    }
}
