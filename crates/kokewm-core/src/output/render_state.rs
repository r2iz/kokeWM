// SPDX-License-Identifier: GPL-3.0-or-later
//! The render state of one output: its Smithay output, frame geometry, scene, render epoch
//! and presenter, and the rest of its cursor plane.
//!
//! A present's commit says whether the frame offers the cursor to the cursor plane
//! ([`CursorPlaneOffer`]: the plane policy's wish, carried by the DRM presenter's
//! [`PlaneFlags`]). An offered cursor is a `Kind::Cursor` element that the frame does not show
//! undrawn (P1): a cursor on the plane is not in the frame's tile, so an encode never reads it
//! there, and a cursor the plane refuses is drawn into the tile by the same frame. A frame
//! whose captures embed the cursor never offers it, whatever its commit (m5a-plan 12 の 7):
//! their encode reads the tile.

mod cursor_rest;

use std::convert::Infallible;

use koke_color::{AdaptTarget, OutputColor};
use koke_geom::{Framebuffer, OutputFrame, Size};
use koke_resource::retire::GpuPoint;
use smithay::backend::renderer::element::{Element as _, RenderElement as _};
use smithay::backend::renderer::utils::Buffer;
use smithay::backend::renderer::{ImportAll, Texture};
use smithay::output::{Mode, Output};

use super::capture::CaptureView as _;
use super::presenter::{FrameId, OutputPresenter, PresentError, PresentOutcome, PresentedFrame};
use super::scanout_planes::{ElementOutcome, NotTakenAt, PlaneFlags, PlaneOutcome};
use super::view::{EncodePlan, OutputSceneOps, OutputViewSource, PostView as _, UserDrawView as _};
use crate::backend::nested::window::CommitPlan;
use crate::elements::effect::EffectRenderer;
use crate::elements::overlay::{OverlayCache, output_elements_at};
use crate::elements::scene::{OutputElement, SceneSnapshot};
use crate::geom_bridge::{
    global_point_to_smithay, mode_size_to_smithay, scale_to_smithay, transform_to_smithay,
};

pub(crate) use cursor_rest::CursorRest;

/// What a present's commit says of the cursor plane: whether the frame offers the cursor to
/// it (m5a-plan 4.4, ADR-028 decision 8). A presenter without planes offers nothing.
pub(crate) trait CursorPlaneOffer {
    /// The frame offers the cursor to the cursor plane.
    fn offers_cursor_plane(&self) -> bool;
}

/// The DRM presenter's flags: the cursor is offered where they allow the cursor plane.
impl CursorPlaneOffer for PlaneFlags {
    fn offers_cursor_plane(&self) -> bool {
        self.cursor
    }
}

/// The nested presenter's commit: the host window has no planes.
impl CursorPlaneOffer for CommitPlan {
    fn offers_cursor_plane(&self) -> bool {
        false
    }
}

/// The headless presenter's commit: no planes.
impl CursorPlaneOffer for () {
    fn offers_cursor_plane(&self) -> bool {
        false
    }
}

/// The refresh of a mode set by [`OutputRenderState`] when the output had none (mHz).
const DEFAULT_REFRESH: i32 = 60_000;
/// After the first frame that leaves a window or an overlay out, one warning per this many
/// such frames.
const UNPLACED_WARNING_INTERVAL: u64 = 300;

/// What the callers of [`OutputRenderState::present`] log for a [`PresentError::Render`], with
/// the error's causes ([`PresentError::with_causes`]): at WARN, but the TTY's at DEBUG while
/// kokeWM is out of fds (judgment-log J-10122; H1-7), whose run of failures is told once.
pub(crate) const RENDER_FAILED: &str =
    "rendering a frame failed; the next frame is composited and redrawn in full";

/// The result of presenting one frame of an output.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "one a frame, moved to its backend at once: boxing the queued frame buys nothing"
)]
pub(crate) enum FrameOutcome {
    /// A frame was queued for display. The client buffers it samples must stay alive until
    /// its GPU point; a frame without GPU work has none to hold (the GPU reads nothing, and
    /// what its planes show is held by the display side).
    Queued {
        frame: PresentedFrame,
        client_buffers: Vec<Buffer>,
        /// The submission that encoded the captures the frame did not carry (a frame without
        /// GPU work carries none), from the scene as it is (ADR-010 decision 3).
        captures: Option<GpuPoint>,
        /// What the frame's planes showed (ADR-028 decision 7): the client buffers they scan
        /// out stay on screen until a later frame's flip replaces them.
        planes: PlaneOutcome,
        /// The pipelines of the users' draws the frame drew, as its common budget let them
        /// (empty for a frame without GPU work): what the trials and the user watch count
        /// (J-7397).
        user_drawn: Vec<koke_render::UserDrawKey>,
    },
    /// Nothing was damaged.
    Skipped,
    /// Nothing was damaged, and the captures that waited for the frame were encoded from
    /// the scene as it is (ADR-010 decision 3): their submission completes at `point`.
    Captured { point: GpuPoint },
}

/// A present that failed, and the client buffers the frame's elements sample.
///
/// A failure can come after the frame was submitted to the GPU: with its point
/// ([`PresentError::Undelivered`]), or without it (a render error in the export or attach
/// of the frame's fence, a fence that cannot be exported, KMS refusing the frame). The
/// caller keeps `client_buffers` until [`FrameError::hold_point`].
#[derive(Debug)]
pub(crate) struct FrameError {
    pub(crate) error: PresentError,
    pub(crate) client_buffers: Vec<Buffer>,
}

impl FrameError {
    /// Until when the frame's client buffers must stay alive, given `latest`, the point of
    /// the device's latest submission: the frame's own point if known, `latest` if the frame
    /// may have been submitted without it, `None` if nothing was submitted.
    pub(crate) fn hold_point(&self, latest: GpuPoint) -> Option<GpuPoint> {
        match self.error {
            PresentError::Undelivered { point, .. } => Some(point),
            PresentError::Render(_)
            | PresentError::NonExportableRenderFence
            | PresentError::Kms(_) => Some(latest),
            PresentError::SwapchainExhausted
            | PresentError::Allocate(_)
            | PresentError::Host(_) => None,
        }
    }
}

/// Identifies the render state generation: each invalidation starts a new one.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RenderEpoch(u64);

impl RenderEpoch {
    /// Moves to the next epoch.
    pub(crate) fn advance(&mut self) {
        self.0 += 1;
    }

    /// The epoch number.
    pub(crate) fn get(self) -> u64 {
        self.0
    }
}

/// The epoch of the color an output's frames are drawn in: it goes on each time the drawing
/// color changes, before the first frame of the new color is drawn (ADR-029 decisions 34 and
/// 39): what the output's frames adapt to and are encoded for is that epoch's. A frame
/// carries the epoch it was drawn at. The HDR driver moves it (`app::color::outputs`); an
/// output whose color never changes draws at the first one.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct OutputColorEpoch(u64);

impl OutputColorEpoch {
    /// The epoch after this one.
    pub(crate) fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Why an output's render state is invalidated (logged, never passed to the renderer).
///
/// Every render failure is a `RenderError`, whatever its cause (including an incomplete
/// scene repair): `present` does not classify failures.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum InvalidateReason {
    Resized,
    ScaleChanged,
    /// The output moved in the layout, its mode, scale and transform kept (m2-plan O2b: the
    /// outputs packed again around another one's new scale).
    Moved,
    /// The host window's geometry changed but the output did not (only the host's logical
    /// size moved): the next frame is drawn in full so that its commit acks the configure.
    HostGeometry,
    RenderError,
    SessionResumed,
    /// The output's color changed: the scene is encoded with a new plan.
    ColorChanged,
    /// A color switch draws its black frame over the whole output, so that it flips, or
    /// presents the first frame of its new color again in full (one that failed for want of
    /// fds: `HdrDriver::retry_step`).
    ColorSwitch,
    /// The output was powered on again (DPMS): its CRTC was off.
    PowerOn,
    /// The machine woke from a suspend: what the CRTC shows is not known.
    Woke,
    /// The GPU device was rebuilt after a loss (ADR-021): the scene is the new device's,
    /// and the images of the old one are gone.
    DeviceRebuilt,
    /// The planes took another path than the frame before (a client buffer on the primary
    /// plane or on overlays, or none): the scene is stale where the primary plane showed a
    /// client buffer instead of it, and is redrawn in full; under an opaque client buffer on
    /// an overlay, Smithay's stand-in clears it (transparent black) in that redraw and in the
    /// frames' damage after it, so that each frame repairs the scene (ADR-028 decision 12,
    /// m5a-plan 4.12; judgment-log 143.3). No capture reads it there: a capture stops the
    /// overlays first.
    PlanePath,
    /// Frames went to their target in a single pass, past the scene, which is stale where they
    /// drew ([`OutputSceneOps::is_stale`]), and the frame about to be drawn reads the scene (a
    /// capture, a warp, a backdrop, a glass's blur, a cursor in the tile): it draws all of the
    /// scene. The render state invalidates itself, right before that frame's elements are made.
    SinglePass,
}

/// How many frames that read nothing of the scene go in two passes after one that read it, or
/// that failed, before the next may go in a single pass: what reads the scene in turns with
/// what does not (a cursor that blinks, a capture every few frames) does not draw all of the
/// scene again each time.
const SINGLE_PASS_COOLDOWN: u8 = 8;

/// The render state of one output.
///
/// It owns the output's one Smithay `Output` handle: the presenter is built from that
/// handle, so both follow the same mode, scale and transform.
#[derive(Debug)]
pub(crate) struct OutputRenderState<S, P> {
    output: Output,
    frame: OutputFrame,
    scene: S,
    /// The plan `scene` encodes with: the SDR plan until [`set_color`](Self::set_color).
    encode: EncodePlan,
    /// What the frames ask of the windows they show (their adaptation's target): SDR's
    /// until `set_color`.
    target: AdaptTarget,
    /// The color epoch the frames are drawn at: the first one until `set_color`.
    color_epoch: OutputColorEpoch,
    epoch: RenderEpoch,
    /// The epoch the glasses' kept blurs are drawn under ([`Self::blur_epoch`]).
    blur_epoch: RenderEpoch,
    presenter: P,
    /// The element ids and textures of the snapshots' cursor and overlays.
    overlays: OverlayCache,
    /// Frames that left a window or an overlay out because it could not be placed.
    unplaced_frames: u64,
    /// The frame the presenter queued last.
    last_frame: Option<FrameId>,
    cursor_rest: CursorRest,
    /// The frames that read nothing of the scene may go in a single pass
    /// ([`Self::enable_single_pass`]).
    single_pass_enabled: bool,
    /// How many more such frames go in two passes ([`SINGLE_PASS_COOLDOWN`]).
    single_pass_cooldown: u8,
    /// The stale scene was invalidated for a frame that reads it
    /// ([`InvalidateReason::SinglePass`]), and the GPU has drawn no frame since (the planes
    /// showed them): the next one draws all of the scene without another invalidation.
    single_pass_repair: bool,
}

impl<S: OutputSceneOps, P: OutputPresenter> OutputRenderState<S, P> {
    /// The render state of `output`, which is set to `frame`'s mode, scale, transform and
    /// position, with the presenter that `presenter` builds from `output`. `scene` has the
    /// mode size (checked in debug builds: a scene of another size fails every frame), and
    /// the presenter follows `output` (checked in debug builds).
    pub(crate) fn new(
        output: Output,
        frame: OutputFrame,
        scene: S,
        presenter: impl FnOnce(&Output) -> P,
    ) -> Self {
        let Ok(state) = Self::try_new(output, frame, scene, |output| {
            Ok::<_, Infallible>(presenter(output))
        });
        state
    }

    /// As [`new`](Self::new), with a presenter that can fail to be built. The presenter is
    /// built after `output` shows `frame`; on failure its error is returned and `output` is
    /// dropped, but its clones (a global created before) still show `frame`. `scene` is given
    /// the SDR plan: the render state's plan is the one its scene encodes with.
    pub(crate) fn try_new<E>(
        output: Output,
        frame: OutputFrame,
        mut scene: S,
        presenter: impl FnOnce(&Output) -> Result<P, E>,
    ) -> Result<Self, E> {
        debug_assert_eq!(
            scene.size(),
            frame.mode_size(),
            "the scene has the mode size"
        );
        show_frame(&output, &frame);
        let presenter = presenter(&output)?;
        debug_assert!(
            presenter.follows(&output),
            "the presenter follows the render state's output"
        );
        let encode = OutputColor::Sdr.encode_plan();
        scene.set_encode(&encode);
        Ok(Self {
            output,
            frame,
            scene,
            encode,
            target: AdaptTarget::sdr(),
            color_epoch: OutputColorEpoch::default(),
            epoch: RenderEpoch::default(),
            blur_epoch: RenderEpoch::default(),
            presenter,
            overlays: OverlayCache::new(),
            unplaced_frames: 0,
            last_frame: None,
            cursor_rest: CursorRest::default(),
            single_pass_enabled: false,
            single_pass_cooldown: 0,
            single_pass_repair: false,
        })
    }

    /// From now on a frame that reads nothing of the scene may go to its target in a single
    /// pass, past the scene ([`OutputSceneOps::set_single_pass`]), which is stale until a frame
    /// draws it. Off at first; a new scene of the output keeps it. A frame that reads the scene
    /// (it carries a capture, is shown through a warp, captures a backdrop, blurs a glass, or
    /// draws a cursor into the scene's tile) goes in two passes, after an invalidation if the
    /// scene is stale ([`InvalidateReason::SinglePass`]), and so do the next
    /// [`SINGLE_PASS_COOLDOWN`] frames, as after a frame that failed.
    pub(crate) fn enable_single_pass(&mut self) {
        self.single_pass_enabled = true;
    }

    /// Makes the view with `src.view(&mut self.scene)`, builds the element list with
    /// `elements::overlay` (the snapshot's cursor, its overlays, then its windows; once more
    /// if the frame reads the scene after single passes: [`Self::enable_single_pass`]) and
    /// presents it. Collects copies of the elements' client buffers (the windows') for a
    /// submitted frame, and for a failed one (which may have been submitted).
    ///
    /// A window or an overlay that cannot be placed on the output is left out of the frame,
    /// with a rate-limited warning. An overlay image that cannot be imported fails the frame
    /// with [`PresentError::Render`]. On any [`PresentError::Render`] the render state is
    /// invalidated ([`InvalidateReason::RenderError`]), so the next frame redraws everything,
    /// and the
    /// next frame queued is composited ([`OutputPresenter::composite_next`]): a frame that
    /// failed for what the planes took (as an opaque client buffer on an overlay did before
    /// Smithay patch 17, its stand-in leaving the unknown scene unrepaired: judgment-log
    /// 143.2 and 143.3) is drawn without them next, so that the same failure does not repeat
    /// until the session ends. A failure the composited frame does not repair fails it too,
    /// and counts towards the session's end as any failure in a row. The caller logs the
    /// failure ([`RENDER_FAILED`]): the TTY tells a failure for want of fds at DEBUG
    /// (judgment-log J-10122; H1-7).
    ///
    /// The cursor is offered to the cursor plane where `commit` offers it and no capture of
    /// `scene` embeds it ([`CursorPlaneOffer`]); where the queued frame showed it counts
    /// towards the plane's rest ([`Self::cursor_rest`]).
    pub(crate) fn present<V: OutputViewSource<S>>(
        &mut self,
        src: &mut V,
        scene: &SceneSnapshot,
        commit: P::Commit,
    ) -> Result<FrameOutcome, FrameError>
    where
        P::Commit: CursorPlaneOffer,
    {
        let result = self.draw(src, scene, commit);
        if let Ok(FrameOutcome::Queued { frame, planes, .. }) = &result {
            self.last_frame = Some(frame.id);
            let rested = self.cursor_rest.resting();
            self.cursor_rest.queued(planes.cursor);
            if rested.is_none()
                && let Some(at) = self.cursor_rest.resting()
            {
                tracing::debug!(
                    output = self.output.name(),
                    ?at,
                    "the cursor plane did not take the cursor twice in ten frames; it rests \
                     for ten frames"
                );
            }
        }
        match &result {
            Ok(FrameOutcome::Queued { frame, .. }) if frame.gpu_work.is_some() => {
                self.single_pass_repair = false;
            }
            Ok(_) => {}
            Err(_) => {
                self.single_pass_repair = false;
                self.single_pass_cooldown = SINGLE_PASS_COOLDOWN;
            }
        }
        if let Err(FrameError {
            error: PresentError::Render(_),
            ..
        }) = &result
        {
            self.invalidate_render_state(InvalidateReason::RenderError);
            self.presenter.composite_next();
        }
        result
    }

    /// Changes the output's mode, scale and transform, replaces the scene (of the new mode
    /// size, as in [`new`](Self::new)) and invalidates. The new scene encodes with the plan
    /// of the old one, through its LUT. The presenter follows the output's mode on the next
    /// present.
    pub(crate) fn reconfigure(
        &mut self,
        frame: OutputFrame,
        mut scene: S,
        reason: InvalidateReason,
    ) {
        debug_assert_eq!(
            scene.size(),
            frame.mode_size(),
            "the scene has the mode size"
        );
        show_frame(&self.output, &frame);
        scene.set_encode(&self.encode);
        scene.correct_as(&self.scene);
        self.frame = frame;
        self.scene = scene;
        self.cursor_rest = CursorRest::default();
        self.invalidate_render_state(reason);
    }

    /// The renderer was rebuilt on a new device (ADR-021): `scene`, of the mode size and of
    /// the new device, replaces the scene and encodes with the output's plan, through its LUT;
    /// the overlays' images are imported again; the render state is invalidated
    /// ([`InvalidateReason::DeviceRebuilt`]), and the next frame queued is composited by the
    /// new device ([`OutputPresenter::composite_next`]: its flip proves the new device, ADR-028
    /// decision 2). The presenter (the KMS chain or the host's buffers) is kept, a flip it
    /// waits for included.
    pub(crate) fn rebuild_device(&mut self, mut scene: S) {
        debug_assert_eq!(
            scene.size(),
            self.frame.mode_size(),
            "the scene has the mode size"
        );
        scene.set_encode(&self.encode);
        scene.correct_as(&self.scene);
        self.scene = scene;
        self.overlays.forget_images();
        self.invalidate_render_state(InvalidateReason::DeviceRebuilt);
        self.presenter.composite_next();
    }

    /// `scene.invalidate()`, `epoch.advance()` (the blur epoch's too, but on a new plane path
    /// and after single passes: [`Self::blur_epoch`]), `presenter.reset_buffer_ages()` and new
    /// element ids for the backdrop overlays (so that they are captured again), always together
    /// (ADR-011 decision 6). An output whose CRTC KMS drives anew (the session's
    /// activation, a power-on, a wake) ends a rest from the cursor plane: the plane is tried
    /// again from its first frame (m5a-tables 5.3 (3)).
    pub(crate) fn invalidate_render_state(&mut self, reason: InvalidateReason) {
        self.scene.invalidate();
        self.epoch.advance();
        if !matches!(
            reason,
            InvalidateReason::PlanePath | InvalidateReason::SinglePass
        ) {
            self.blur_epoch.advance();
        }
        self.presenter.reset_buffer_ages();
        self.overlays.invalidate();
        if matches!(
            reason,
            InvalidateReason::SessionResumed | InvalidateReason::PowerOn | InvalidateReason::Woke
        ) {
            self.cursor_rest = CursorRest::default();
        }
        tracing::debug!(
            output = self.output.name(),
            ?reason,
            epoch = self.epoch.get(),
            "invalidated the render state"
        );
    }

    /// Draws the next frames in `color` at the color epoch `epoch` (its windows adapted to
    /// its target, encoded with its plan), and invalidates the render state
    /// ([`InvalidateReason::ColorChanged`]): one operation, with no render epoch of its own
    /// (ADR-011 decisions 5 and 6), and the only one that moves the color epoch, so that a
    /// frame of a new color epoch never draws over the scene of another (ADR-029 decision
    /// 39: the scene's history, the captures' histories and the framebuffer-effect elements
    /// start over with it). A color whose target is not one (a peak or a reference white of
    /// 0, which the configuration's clamps keep out) adapts to SDR's, told once.
    pub(crate) fn set_color(&mut self, color: &OutputColor, epoch: OutputColorEpoch) {
        let plan = color.encode_plan();
        self.target = color.adapt_target().unwrap_or_else(|e| {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| tracing::warn!(%e, "an output color without a target (told once)"));
            AdaptTarget::sdr()
        });
        self.encode = plan;
        self.color_epoch = epoch;
        self.scene.set_encode(&plan);
        self.invalidate_render_state(InvalidateReason::ColorChanged);
    }

    /// The plan the scene encodes with.
    pub(crate) fn encode(&self) -> &EncodePlan {
        &self.encode
    }

    /// What the frames ask of the windows they show ([`set_color`](Self::set_color)): the
    /// drawing color's target, which the elements adapt to (CP-M5b-0's D-4).
    pub(crate) fn adapt_target(&self) -> AdaptTarget {
        self.target
    }

    /// The color epoch the frames are drawn at ([`set_color`](Self::set_color)).
    pub(crate) fn color_epoch(&self) -> OutputColorEpoch {
        self.color_epoch
    }

    /// The frame the presenter queued last, if any.
    pub(crate) fn last_frame(&self) -> Option<FrameId> {
        self.last_frame
    }

    /// The point of the last refusal while the output rests from the cursor plane (the plane
    /// policy's `OutputFacts::cursor_rest`): two refusals within ten queued frames rest it
    /// for the next ten ([`CursorRest`]). A new mode, scale or transform ends a rest, and so
    /// does the CRTC driven anew ([`Self::invalidate_render_state`]).
    pub(crate) fn cursor_rest(&self) -> Option<NotTakenAt> {
        self.cursor_rest.resting()
    }

    /// The presenter, to read.
    pub(crate) fn presenter(&self) -> &P {
        &self.presenter
    }

    /// The presenter.
    pub(crate) fn presenter_mut(&mut self) -> &mut P {
        &mut self.presenter
    }

    /// The Smithay output.
    pub(crate) fn output(&self) -> &Output {
        &self.output
    }

    /// Where the output is, its mode, scale and transform: what its frames are drawn for.
    pub(crate) fn frame(&self) -> &OutputFrame {
        &self.frame
    }

    /// The size of the output's mode: the size of its scene.
    pub(crate) fn mode_size(&self) -> Size<i32, Framebuffer> {
        self.frame.mode_size()
    }

    /// The render epoch (each glass's commit carries it: `app::effects::OutputGlasses`).
    pub(crate) fn epoch(&self) -> RenderEpoch {
        self.epoch
    }

    /// The blur epoch: the render epoch's moves but a new plane path's
    /// ([`InvalidateReason::PlanePath`]) and a single pass's ([`InvalidateReason::SinglePass`]).
    /// The blurs an output keeps of its glasses are kept
    /// under it (`app::effects::OutputGlasses`; judgment-log 134, J-10098): a new plane path
    /// changes the scene only where a plane showed a client buffer (stale under the primary
    /// plane's, cleared under an overlay's by Smithay's stand-in: judgment-log 143.3), and no
    /// glass reads there (what lies under a glass stays off the overlay planes), so they stay
    /// right. Frames in a single pass draw no glass, and the frame that then draws all of the
    /// scene blurs its glasses anew, as all under them is damaged.
    pub(crate) fn blur_epoch(&self) -> RenderEpoch {
        self.blur_epoch
    }

    /// The id of the cursor's element, for GPU tests that find it among the elements a
    /// frame drew.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn cursor_element_id(&self) -> &smithay::backend::renderer::element::Id {
        self.overlays.cursor_id()
    }

    /// The scene: before a frame, the render path reads the table its glasses draw with
    /// (`app::effects::OutputGlasses::backdrop_table`).
    pub(crate) fn scene(&self) -> &S {
        &self.scene
    }

    /// The scene: after a frame, the render path hands its glasses to the app
    /// (`State::aero_frame_done`); tests break its history on purpose.
    pub(crate) fn scene_mut(&mut self) -> &mut S {
        &mut self.scene
    }

    /// The scene and the presenter at once, for GPU tests that present elements of their
    /// own (effects that count their captures).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn scene_and_presenter_mut(&mut self) -> (&mut S, &mut P) {
        (&mut self.scene, &mut self.presenter)
    }

    fn draw<V: OutputViewSource<S>>(
        &mut self,
        src: &mut V,
        scene: &SceneSnapshot,
        commit: P::Commit,
    ) -> Result<FrameOutcome, FrameError>
    where
        P::Commit: CursorPlaneOffer,
    {
        let offer =
            commit.offers_cursor_plane() && !scene.captures.iter().any(|capture| capture.cursor);
        self.overlays.offer_cursor_plane(offer);
        let warp = scene
            .post
            .as_ref()
            .and_then(|post| post.warp)
            .and_then(|warp| warp.on(&self.frame));
        let mut reads =
            !scene.captures.is_empty() || warp.is_some() || self.scene.has_held_cursor();
        // The elements borrow the scene through the view: a frame whose elements turn out to
        // read it is told so, and a stale scene invalidated (new ids for the backdrops), before
        // its elements are made again.
        let (mut view, placed) = loop {
            let to_repair = self.scene.is_stale() && !self.single_pass_repair;
            if reads && to_repair {
                self.invalidate_render_state(InvalidateReason::SinglePass);
                self.single_pass_repair = true;
            }
            let single_pass = self.single_pass_enabled && self.single_pass_cooldown == 0 && !reads;
            self.scene.set_single_pass(single_pass);
            let mut view = src.view(&mut self.scene);
            let placed = output_elements_at(
                &mut view,
                scene,
                &self.frame,
                &mut self.overlays,
                self.target,
            )
            .map_err(|e| FrameError {
                error: PresentError::Render(Box::new(e)),
                client_buffers: Vec::new(),
            })?;
            if !reads && placed.elements.iter().any(|e| reads_scene(e, &mut view)) {
                reads = true;
                if to_repair || single_pass {
                    continue;
                }
            }
            break (view, placed);
        };
        self.single_pass_cooldown = if reads {
            SINGLE_PASS_COOLDOWN
        } else {
            self.single_pass_cooldown.saturating_sub(1)
        };
        if let Some(first) = placed.unplaced.first() {
            self.unplaced_frames += 1;
            if self.unplaced_frames % UNPLACED_WARNING_INTERVAL == 1 {
                tracing::warn!(
                    output = self.output.name(),
                    left_out = placed.unplaced.len(),
                    frames = self.unplaced_frames,
                    error = %first,
                    "windows or overlays that cannot be placed on the output are left out of \
                     the frame"
                );
            }
        }
        let elements = placed.elements;
        let client_buffers = elements
            .iter()
            .flat_map(OutputElement::client_buffers)
            .cloned()
            .collect();
        // An offered cursor shows in the tile only where the frame draws it (P1); a cursor
        // of the policy's, never offered, shares the tile with the plain one (m6-plan 4.8).
        let cursor = elements
            .iter()
            .filter_map(OutputElement::tile_region)
            .reduce(|a, b| a.merge(b));
        view.show_cursor(cursor);
        view.post_process(warp);
        if !scene.captures.is_empty() {
            view.ride(scene.captures.clone());
        }
        self.presenter.resolve_async_owner(|owner| {
            elements.iter().find_map(|element| match element {
                OutputElement::ColorSurface(color) if color.surface_id() == owner => {
                    Some(element.id().clone())
                }
                _ => None,
            })
        });
        let presented = self.presenter.present(&mut view, &elements, commit);
        let user_drawn = view.take_user_drawn();
        // The captures no frame carried: from the scene as it is (ADR-010 decision 3); after a
        // failed frame, none (H1-1): it may have failed before it drew the scene.
        let captured = if presented.is_ok() {
            view.capture_rest()
        } else {
            view.abandon_rest();
            Ok(None)
        };
        match presented {
            Ok(PresentOutcome::Queued(frame, mut planes)) => {
                // A surface drawn in its color or in its window's layer is under another id:
                // its plain element's id tells how it was shown too, to what follows a surface
                // by it (its dmabuf feedback and its primary scan-out output). A color surface
                // can expose its own buffer to KMS. A window layer is always composited.
                for element in &elements {
                    let Some(&shown) = planes.elements.get(element.id()) else {
                        continue;
                    };
                    let shown = match shown {
                        ElementOutcome::Skipped => ElementOutcome::Skipped,
                        _ if matches!(
                            element,
                            crate::elements::scene::OutputElement::ColorSurface(_)
                        ) =>
                        {
                            shown
                        }
                        _ => ElementOutcome::Rendering(None),
                    };
                    for surface in element.surfaces_shown_instead() {
                        planes.elements.entry(surface.clone()).or_insert(shown);
                    }
                }
                let captures = captured.unwrap_or_else(|e| {
                    tracing::warn!(
                        output = self.output.name(),
                        error = %e,
                        "encoding the captures a frame did not carry failed"
                    );
                    None
                });
                let (client_buffers, user_drawn) = if frame.gpu_work.is_some() {
                    (client_buffers, user_drawn)
                } else {
                    (Vec::new(), Vec::new())
                };
                Ok(FrameOutcome::Queued {
                    frame,
                    client_buffers,
                    captures,
                    planes,
                    user_drawn,
                })
            }
            Ok(PresentOutcome::Skipped) => match captured {
                Ok(Some(point)) => Ok(FrameOutcome::Captured { point }),
                Ok(None) => Ok(FrameOutcome::Skipped),
                Err(e) => Err(FrameError {
                    error: PresentError::Render(Box::new(e)),
                    client_buffers: Vec::new(),
                }),
            },
            Err(error) => Err(FrameError {
                error,
                client_buffers,
            }),
        }
    }
}

/// Whether a frame that draws `element` reads the scene: the element captures what lies under
/// it, or it is a cursor drawn into the scene's tile. A cursor offered to the cursor plane is
/// taken to be on it if it has the pixels that the plane copies (P1). Where the plane refuses it
/// all the same, the frame that draws it draws what lies under it too: the cursor is new to
/// Smithay's damage tracker then (one that was in the tile before is a held one), so all of its
/// place is damaged, and the tile reads no stale pixel there.
fn reads_scene<R>(element: &OutputElement<R>, renderer: &mut R) -> bool
where
    R: EffectRenderer + ImportAll,
    R::TextureId: Texture + 'static,
{
    match element {
        OutputElement::Cursor(cursor) => {
            !cursor.offered() || cursor.underlying_storage(renderer).is_none()
        }
        _ => element.reads_scene(),
    }
}

/// Sets `output`'s current mode, transform, scale and position to `frame`'s. The mode is
/// the only one advertised (and preferred): the previous one is removed, so resizes do not
/// pile up modes that new `wl_output` clients would be told about. The refresh is kept, or
/// 60 Hz for an output without a mode. The render state shows its frames with it; the
/// testkit's headless output uses it too, so both show frames the same way.
pub(crate) fn show_frame(output: &Output, frame: &OutputFrame) {
    let (size, origin) = (frame.mode_size(), frame.origin());
    let old = output.current_mode();
    let mode = Mode {
        size: mode_size_to_smithay(size),
        refresh: old.map_or(DEFAULT_REFRESH, |mode| mode.refresh),
    };
    output.change_current_state(
        Some(mode),
        Some(transform_to_smithay(frame.transform())),
        Some(scale_to_smithay(frame.scale())),
        Some(global_point_to_smithay(origin)),
    );
    if let Some(old) = old.filter(|&old| old != mode) {
        output.delete_mode(old);
    }
    output.set_preferred(mode);
}

#[cfg(all(test, feature = "testkit"))]
mod cursor_plane_tests;
#[cfg(all(test, feature = "testkit"))]
mod tests;
