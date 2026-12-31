// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording one frame and turning it into one submission.

use std::borrow::Cow;

use koke_color::EncodePlan;
use koke_geom::{Buffer, Framebuffer, Point, Rect, Size};
use koke_gpu::{
    ContractError, Filter, GpuError, ImageFormat, Input, PxRect, RenderFence, Submission, SyncFile,
    Target,
};

use crate::backdrop::{BackdropKey, Backdrops};
use crate::correction::ScanoutLut;
use crate::encode::{CursorDraw, EncodeDest, EncodeTarget, Encoded};
use crate::offscreen::Phase;
use crate::ops::{BackdropEffect, ColorPaths, DrawOp, Glass, ScanoutOp, UserSecond};
use crate::pass_times::{Pass, timed_runs};
use crate::plan::{self, DisplayList, DrawPass, EncodeSpec, PipelineKind, Source, TileRead};
use crate::pool::OffscreenKind;
use crate::post::Warp;
use crate::renderer::{RenderError, Renderer, drawn_color_paths};
use crate::scene::{EncodeFormat, RenderTarget, SceneBuffer};
use crate::texture::{ShmFormat, Texture};
use crate::user_lookup::{MAX_USER_DRAWS, UserPipelineLookup};

/// Which part of the scene is encoded into the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EncodeDamage {
    /// The whole target; its previous contents are discarded.
    Full,
    /// These rectangles; the rest of the target is preserved.
    Partial(Vec<Rect<i32, Framebuffer>>),
}

/// A frame being recorded. Only records data; dropping it without
/// [`FrameRecorder::finish`] records nothing on the GPU, and its captures never draw.
#[derive(Debug)]
pub struct FrameRecorder<'a> {
    renderer: &'a mut Renderer,
    scene: &'a mut SceneBuffer,
    backdrops: &'a mut Backdrops,
    /// The output's buffer; `None` for an offscreen scene, which only captures show.
    target: Option<&'a RenderTarget>,
    list: DisplayList<Texture>,
    waits: Vec<SyncFile>,
    /// Where the frame shows its cursor without drawing it ([`FrameRecorder::show_cursor`]).
    shown_cursor: Option<Rect<i32, Framebuffer>>,
    /// What the frame's encodes show the scene through ([`FrameRecorder::post_process`]).
    warp: Option<Warp>,
    /// The user pipelines its user draws draw with ([`FrameRecorder::user_pipelines`]).
    users: Option<&'a dyn UserPipelineLookup>,
}

impl<'a> FrameRecorder<'a> {
    pub(crate) fn new(
        renderer: &'a mut Renderer,
        scene: &'a mut SceneBuffer,
        backdrops: &'a mut Backdrops,
        target: Option<&'a RenderTarget>,
    ) -> Self {
        backdrops.begin_frame();
        let ops_cap = scene.last_ops_len();
        Self {
            renderer,
            scene,
            backdrops,
            target,
            list: DisplayList::with_ops_capacity(ops_cap),
            waits: Vec::new(),
            shown_cursor: None,
            warp: None,
            users: None,
        }
    }

    /// The frame's user draws ([`DrawOp::User`]) draw with the pipelines `users` holds (m7-plan
    /// 4.7: a generation's table that the main loop only looks up); one whose pipeline it does
    /// not hold, and each past [`MAX_USER_DRAWS`](crate::MAX_USER_DRAWS), draws its fallback.
    /// Without a lookup every user draw draws its fallback.
    pub fn user_pipelines(&mut self, users: &'a dyn UserPipelineLookup) {
        self.users = Some(users);
    }
}

impl FrameRecorder<'_> {
    /// Fills `target` (an offscreen image) with the user's UI fill `draw` at this point of
    /// the frame's order (G6: a fill that reads the backdrop), binding 1 reading `backdrop`
    /// (a capture of this frame: `BackdropEffect::Copy` under the node), else the transparent
    /// image. It is a candidate of the frame's common budget after the queued fills
    /// ([`Renderer::queue_user_fill`]) and before the frame's other user draws; one that does
    /// not draw keeps the target's content (or clears a target that has none). Refused:
    /// a target that is not an offscreen image (`MissingUsage`).
    pub fn draw_user_fill(
        &mut self,
        target: &Texture,
        draw: crate::UserFillDraw,
        backdrop: Option<BackdropKey>,
    ) -> Result<(), RenderError> {
        if !target.is_offscreen() {
            return Err(GpuError::from(ContractError::MissingUsage {
                needed: "render_target (an offscreen image)",
            })
            .into());
        }
        self.list.fills.push(crate::user_fill::LiveFill {
            target: target.clone(),
            draw,
            backdrop,
            verdict: crate::user_fill::FillVerdict::Undecided,
        });
        Ok(())
    }
}

impl FrameRecorder<'_> {
    /// The largest delay of one frame ([`FrameRecorder::delay`]), in iterations of the
    /// delay pipeline: about 40 ms on the A770.
    pub const MAX_DELAY_ITERATIONS: u32 = plan::MAX_DELAY_ITERATIONS;

    /// The iterations of the delay pipeline that take about a millisecond of GPU time on the
    /// A770 (measured in M1b G2; an approximation for another device or clock). A delay of
    /// `ms` milliseconds is `ms` times this.
    pub const DELAY_ITERATIONS_PER_MS: u32 = plan::DELAY_ITERATIONS_PER_MS;

    /// Post-processes the frame (ADR-027 decision 12): its encodes, the target's and its
    /// captures', show the scene through `warp`, reading all of it (whatever their damage),
    /// and the target's encode is timed as the frame's post-processing
    /// ([`PassTimes::post`](crate::PassTimes::post)) instead of its encode. The cursor the
    /// encodes show from the cursor tile is not warped. A second call replaces the first.
    pub fn post_process(&mut self, warp: Warp) {
        self.warp = Some(warp);
    }

    /// Dither RGB at final scanout quantization. Captures retain their own encode.
    pub fn dither_scanout(&mut self, enabled: bool) {
        self.list.blue_noise = enabled;
    }

    /// Shows the frame's own target through `lut` (ADR-048): the code values of its encode, of
    /// what [`FrameRecorder::draw_on_scanout`] draws on it and of its cursor, before the
    /// dither. An HDR target shows its colors as they are, and so does every capture. The
    /// frame encodes what its damage says: a caller whose LUT changed encodes the whole
    /// target. `lut` is of the frame's renderer. An error if the pipelines, made for the first
    /// corrected target of its format, cannot be: the frame is then not corrected.
    pub fn correct_scanout(&mut self, lut: &ScanoutLut) -> Result<(), RenderError> {
        if let Some(target) = self.target {
            self.renderer.prepare_correction(target.encode_format())?;
            self.list.correction = Some(lut.correction());
        }
        Ok(())
    }

    /// Lets the frame go to its target in a single pass where that writes the same bytes: its
    /// operations are then drawn on the target itself, and the FP16 scene is neither drawn nor
    /// read (a third of the traffic of an 8-bit texture). Off by default. Such a frame draws
    /// nothing but 8-bit textures 1:1 and opaque 8-bit colors, all without blending, on an
    /// 8-bit SDR target that is not dithered; it has no capture, backdrop, glass, UI fill,
    /// post-processing, scanout operation, delay or cursor in the cursor tile; and it draws
    /// all of what it encodes. Any other frame is drawn in the scene and encoded as ever.
    ///
    /// What a single pass draws is missing from the scene, which is then stale there
    /// ([`SceneBuffer::is_stale`]) until a later frame draws it in the scene. A submission
    /// that reads a stale part fails before it records anything
    /// ([`ContractError::OutOfBounds`]): a capture ([`Renderer::encode_scene`] too), a
    /// backdrop or a glass's blur, a cursor, a post-processing. So a caller that allows single
    /// passes:
    /// - asks [`SceneBuffer::is_stale`] before a frame that reads the scene, and if it is,
    ///   draws the whole scene in that frame, and does not encode the scene without a frame;
    /// - draws what a frame draws from scratch, on every frame of the scene: the frame's
    ///   operations give the pixels of its damage whatever was there (Smithay's damage
    ///   tracker does), since a stale scene has older pixels under a blended operation.
    ///
    /// The pass is timed as the target's encode; the frame has no scene time then
    /// ([`PassTimes`](crate::PassTimes)).
    pub fn allow_single_pass(&mut self, allowed: bool) {
        self.list.single_pass = allowed;
    }

    /// Adds an operation to the frame.
    pub fn record(&mut self, op: DrawOp<Texture>) {
        self.list.record(op);
    }

    /// Captures `region` of the scene as drawn by the operations recorded so far, processed
    /// by `effect`, and returns its backdrop for [`DrawOp::Backdrop`]. `region` may extend
    /// past the scene; the capture is clipped to it. The backdrop draws in this frame after
    /// the capture, and in later frames once this frame was submitted.
    pub fn capture(
        &mut self,
        region: Rect<i32, Framebuffer>,
        effect: BackdropEffect,
    ) -> BackdropKey {
        self.list
            .capture(self.backdrops, self.scene.size(), region, effect)
    }

    /// The backdrop of the glass `glass` (m6-plan 4.12's CP-M6-1 notes; the user's answer
    /// J-3649): the blur this output's [`Backdrops`] keep of an earlier frame when it still
    /// applies (the same id, context, region and filter; its backdrop still draws; the glass
    /// is not stale ([`FrameRecorder::glass_kept`]); none of `below` meets what it reads;
    /// and no glass blurred anew earlier in this frame lies there), else a new blur capture
    /// ([`BackdropEffect::Blur`]) of the scene as drawn so far, which the output's backdrops
    /// then keep (and the glass is no longer stale). `below` is what changed under the glass
    /// since the frame that last drew it, as far as the caller knows (the damage of what it
    /// draws below the glass).
    ///
    /// A new capture shares its blur's passes with the glasses captured before it that
    /// nothing recorded since meets where it reads (it is captured at their point; m6-plan
    /// 4.12's CP-M6-1 note (1)): a frame's glasses are blurred in batches of the drawing
    /// order, never all at once. Glasses come in their drawing order (the lower first).
    ///
    /// A new capture reads the scene within [`BlurFilter::read_region`]: whatever lies under
    /// the glass there must be recorded before the call ([`FrameRecorder::glass_reusable`]
    /// tells beforehand whether it will be read).
    ///
    /// [`BlurFilter::read_region`]: crate::ops::BlurFilter::read_region
    pub fn glass(&mut self, glass: &Glass, below: &[Rect<i32, Framebuffer>]) -> BackdropKey {
        self.list
            .glass(self.backdrops, self.scene.size(), glass, below)
    }

    /// The glass whose blur `key` is (a [`FrameRecorder::glass`]'s or a
    /// [`FrameRecorder::glass_kept`]'s of this frame or an earlier one) is drawn in this
    /// frame: it is counted once a frame, as kept if this frame's
    /// [`FrameRecorder::glass_kept`] served it, else as a reuse, and it stays in the output's
    /// content cache as recently drawn ([`GlassStats`](crate::GlassStats)).
    pub fn glass_drawn(&mut self, key: &BackdropKey) {
        self.backdrops.glass_drawn(key);
    }

    /// The blur this output's [`Backdrops`] keep of the glass `glass`, to draw in place of a
    /// capture whatever changed under the glass since (for a glass its caller does not let
    /// blur anew in this frame): an earlier blur of the same id, context, region and filter
    /// whose backdrop still draws, as [`FrameRecorder::glass`] reuses, but neither what
    /// changed below, a glass blurred anew under it, nor staleness counts. `None` if there is
    /// none (a new or moved glass, another filter, context or table, one the cache let go).
    /// Nothing of the scene is read and nothing is captured.
    ///
    /// `changed_below` tells that what lies under the glass changed since the frame that
    /// last drew it (its kept blur, if any, is then drawn stale). A glass with
    /// `changed_below`, and one with no kept blur, is marked stale
    /// ([`Backdrops::stale_glasses`]) until a [`FrameRecorder::glass`] blurs it anew, and its
    /// blur is not reused before; a glass that lies outside the scene is not marked.
    ///
    /// The caller draws the backdrop with [`DrawOp::Glass`] and tells it drawn
    /// ([`FrameRecorder::glass_drawn`]), which counts it as kept
    /// ([`GlassStats::kept`](crate::GlassStats::kept)). The output's backdrops hold the key no
    /// longer than the caller does: once nothing holds it after its frame, the kept blur may
    /// go to make room for other blurs ([`BLUR_BYTES`](crate::BLUR_BYTES)).
    pub fn glass_kept(&mut self, glass: &Glass, changed_below: bool) -> Option<BackdropKey> {
        self.backdrops
            .glass_kept(glass, self.scene.size(), changed_below)
    }

    /// Whether [`FrameRecorder::glass`] with these arguments would draw an earlier blur
    /// (and read nothing of the scene).
    pub fn glass_reusable(&self, glass: &Glass, below: &[Rect<i32, Framebuffer>]) -> bool {
        self.list
            .glass_reusable(self.backdrops, self.scene.size(), glass, below)
    }

    /// Whether `key` is a key of the [`Backdrops`] this frame draws with: a key of another
    /// output's, or of the backdrops an output had before its scene was replaced or its
    /// device rebuilt, is not (it draws nothing in this frame).
    pub fn holds(&self, key: &BackdropKey) -> bool {
        self.backdrops.holds(key)
    }

    /// The part of the scene that a [`DrawOp::Backdrop`] of `key` would draw in this frame
    /// (within its `dst` and damage): where the backdrop was captured, if it draws now (see
    /// [`Backdrops`]); `None` if it draws nothing.
    pub fn backdrop_area(&self, key: &BackdropKey) -> Option<Rect<i32, Framebuffer>> {
        self.backdrops.drawable_area(key)
    }

    /// Draws the frame's cursor: `ops` (in the scene's coordinates) over `region` of the
    /// scene, after every other operation of the frame, in the scene's cursor tile and not
    /// in the scene (ADR-010 decision 7). The encode reads the tile in `region` (clipped to
    /// the scene) wherever it encodes there. The operations are drawn whole, within
    /// `region`; a backdrop operation draws nothing. A frame draws one cursor tile: a later
    /// call shares it (back to front: its operations over the earlier ones, its region the
    /// hull of theirs), as a cursor of the policy's under the pointer's (m6-plan 4.8).
    ///
    /// On the frame's own target it lies in front of the scanout operations recorded before
    /// it ([`FrameRecorder::draw_on_scanout`]) and under the later ones: where it meets an
    /// earlier one, its colors blend with the target's code values, as those of the operation.
    pub fn draw_cursor(&mut self, region: Rect<i32, Framebuffer>, ops: Vec<DrawOp<Texture>>) {
        self.list.draw_cursor(self.scene.size(), region, ops);
    }

    /// The frame shows its cursor over `region` of the scene but does not draw it: nothing
    /// in the region changed since the frame that drew it there (Smithay draws no element
    /// without damage). The scene's tile still holds it if it holds that region, and the
    /// frame keeps it there for its captures ([`FrameRecorder::cursor`]) and for later
    /// encodes without a frame ([`SceneBuffer::cursor`]). A frame that neither draws nor
    /// shows a cursor shows none, and the tile no longer holds one. A cursor the frame
    /// draws ([`FrameRecorder::draw_cursor`]) wins.
    pub fn show_cursor(&mut self, region: Rect<i32, Framebuffer>) {
        self.shown_cursor = region
            .intersection(&Rect::from_size(self.scene.size()))
            .filter(|r| !r.is_empty());
    }

    /// Draws `op` on the frame's own target after its encode, over what the encode wrote
    /// there in this frame and nowhere else (m6-plan 4.6: the capture indicator, ADR-010's
    /// M6 addendum): none of the frame's captures shows it, whether it rides on the frame
    /// ([`FrameRecorder::finish_with`]) or not, nor does an encode without a frame
    /// ([`Renderer::encode_scene`]); an offscreen frame draws it nowhere. Its premultiplied
    /// blend-space colors are written in the target's encoding (an edge's coverage and a
    /// texture's alpha blend with the target's code values). An operation drawn only where
    /// the encode wrote is never blended over itself: a caller that keeps showing it draws it
    /// again in each frame, and one that stops encodes its place again (its damage). A
    /// texture whose upload is pending shows its new pixels. The frame's cursor lies in front
    /// of the operations recorded before it ([`FrameRecorder::draw_cursor`]). The pass is timed
    /// with the target's encode.
    pub fn draw_on_scanout(&mut self, op: ScanoutOp<Texture>) {
        let undrawable = matches!(&op, ScanoutOp::Texture { tex, .. } if tex.is_ycbcr());
        debug_assert!(!undrawable, "a scanout texture is RGB");
        if !undrawable {
            self.list.draw_on_scanout(op);
        }
    }

    /// Keeps the GPU busy for `iterations` of the delay pipeline before the frame draws (a
    /// debugging aid). The delays of a frame add up; an error past
    /// [`FrameRecorder::MAX_DELAY_ITERATIONS`], which leaves the delay unchanged.
    pub fn delay(&mut self, iterations: u32) -> Result<(), RenderError> {
        self.list.add_delay(iterations)
    }

    /// Creates a texture from the compositor's own pixels for what the frame draws next
    /// ([`Renderer::compositor_texture`]).
    pub fn compositor_texture(
        &mut self,
        f: ShmFormat,
        size: Size<i32, Buffer>,
        stride: u32,
        bytes: &[u8],
    ) -> Result<Texture, RenderError> {
        self.renderer.compositor_texture(f, size, stride, bytes)
    }

    /// Makes the frame's submission wait for `f`.
    pub fn wait_for(&mut self, f: SyncFile) {
        self.waits.push(f);
    }

    /// The size of the frame's scene, which every target has.
    pub fn scene_size(&self) -> koke_geom::Size<i32, Framebuffer> {
        self.scene.size()
    }

    /// The frame's cursor for an encode that shows it ([`EncodeTarget::cursor`]): the one
    /// it draws ([`FrameRecorder::draw_cursor`]), or the one it shows without drawing
    /// ([`FrameRecorder::show_cursor`]) if the scene's tile holds it; `None` while the frame
    /// shows no cursor in the scene.
    pub fn cursor(&self) -> Option<CursorDraw> {
        match &self.list.cursor {
            Some(drawn) => drawn.region.map(CursorDraw::new),
            None => self
                .shown_cursor
                .filter(|r| self.scene.held_cursor() == Some(*r))
                .map(CursorDraw::new),
        }
    }

    /// Plans the frame and submits it once: uploads, the delay pass, the scene passes (load,
    /// scissored to the damage) split by an effect pass at each capture, the cursor pass
    /// ([`FrameRecorder::draw_cursor`]; timed with the scene passes), the encode pass with
    /// `color` (the scene, then the cursor tile in the cursor's region), the scanout shapes
    /// ([`FrameRecorder::draw_on_scanout`]), the release, one submit. A successful
    /// submission lets later frames draw this frame's captures. A timestamp after the
    /// uploads and after each pass gives the GPU time of each pass
    /// ([`Renderer::frame_times`]).
    ///
    /// Before recording, the backdrops that can no longer draw are retired, and each capture
    /// inside the scene gets an image (one of a retired backdrop of the same size, or a new
    /// one); so does a cursor that the encode shows, unless the scene's tile has the size it
    /// needs. A frame refused by its plan allocates none.
    ///
    /// The scene and the target must have the same size, and a PQ `color` needs a 10-bit
    /// target ([`ContractError::EncodeTarget`]) and a reference white below about
    /// 3.4e42 cd/m², whose scale (÷ 10000 cd/m²) f32 holds ([`ContractError::OutOfBounds`]).
    /// The pending uploads are recorded first; they stay pending on any error before the
    /// queue accepts the submission (including a [`FrameRecorder::wait_for`] fence that
    /// cannot be imported), and are recorded again by the next submission, unless the device
    /// was lost.
    pub fn finish(
        self,
        encode: EncodeDamage,
        color: &EncodePlan,
    ) -> Result<RenderFence, RenderError> {
        Ok(self.finish_with(encode, color, &[])?.fence)
    }

    /// As [`FrameRecorder::finish`], also encoding the frame's scene into each of
    /// `captures` after the target (ADR-010 decision 2: a capture of the output rides on
    /// its frame), then copying their readbacks to host memory, in the same submission. A
    /// capture's encode is timed apart from the target's ([`PassTimes::capture`]), as are
    /// the readbacks. A capture shows the frame's cursor only if given
    /// [`FrameRecorder::cursor`] (the frame then composites its cursor even where the
    /// target's encode does not need it), or the cursor the scene's tile holds while the
    /// frame draws none. Every capture must have the scene's size, and obeys the same
    /// contract on its color as the target.
    ///
    /// A frame of an offscreen scene ([`Renderer::offscreen_frame`]) has no target: it
    /// draws its scene and encodes into `captures` only, and `encode` and `color` are
    /// unused.
    ///
    /// [`PassTimes::capture`]: crate::PassTimes::capture
    pub fn finish_with(
        self,
        encode: EncodeDamage,
        color: &EncodePlan,
        captures: &[EncodeTarget<'_>],
    ) -> Result<Encoded, RenderError> {
        let Self {
            renderer,
            scene,
            backdrops,
            target,
            mut list,
            waits,
            shown_cursor,
            warp,
            users,
        } = self;
        // G5 (CX2-11): the frame's user draws within the common budget of its scene's area.
        let area = Rect::from_size(scene.size());
        let pixels =
            u64::from(area.width().unsigned_abs()) * u64::from(area.height().unsigned_abs());
        let mut budget = crate::UserBudget::new(pixels);
        let ready = |key: &crate::UserDrawKey| {
            users
                .and_then(|users| users.pipeline(key))
                .map(|user| user.cost)
        };
        // G6: the queued fills first (they are submitted first), then the user draws of the
        // layers the submission records (J-7313), then the fills drawn in the frame's order,
        // then the effects' user draws.
        renderer.fills.admit(&mut budget, &ready);
        let drawn_layers = renderer.resolve_layer_user_draws(&mut budget, &ready);
        for fill in &mut list.fills {
            let filled = fill.target.has_contents();
            fill.verdict = crate::user_fill::verdict(&fill.draw, filled, &mut budget, &ready);
        }
        let drawn_effects = plan::resolve_user_draws(&mut list.ops, area, &mut budget, ready);
        // After every window's own draw: a glass's mask takes only what they leave.
        let of_scene = scene.size();
        let images = scene.mask_images();
        list.masks =
            plan::resolve_shaded_masks(&mut list.ops, of_scene, &mut budget, ready, |size| {
                images.next(size, |size| mask_image(renderer, size))
            })?;
        images.end_frame();
        let drawn_masks = list.masks.iter().filter_map(|mask| match &mask.op {
            DrawOp::User { draw, .. } => Some(draw.pipeline),
            _ => None,
        });
        // J-7397: what the budget let draw, for the trials and the watch of the app.
        let mut user_drawn: Vec<crate::UserDrawKey> = Vec::new();
        let drawn_fills = renderer
            .fills
            .recorded()
            .map(|fill| (&fill.draw, fill.verdict))
            .chain(list.fills.iter().map(|fill| (&fill.draw, fill.verdict)))
            .filter(|(_, verdict)| *verdict == crate::user_fill::FillVerdict::Draw)
            .map(|(draw, _)| draw.pipeline);
        for key in drawn_fills
            .chain(drawn_layers)
            .chain(drawn_effects)
            .chain(drawn_masks)
        {
            if !user_drawn.contains(&key) {
                user_drawn.push(key);
            }
        }
        let scanout = target.map(|target| EncodeTarget {
            dest: EncodeDest::Target(target),
            damage: encode,
            color: *color,
            cursor: None,
            readback: None,
        });
        let mut encodes = Vec::with_capacity(captures.len() + 1);
        encodes.extend(scanout.as_ref().map(|scanout| Encode {
            target: scanout,
            cursor: TileRead::Frame,
            pass: if warp.is_some() {
                Pass::Post
            } else {
                Pass::Encode
            },
            refusable: false,
            warp,
            scanout: true,
        }));
        let frame_cursor = list.cursor.as_ref().map(|c| c.region);
        let held = scene.held_cursor();
        encodes.extend(captures.iter().map(|capture| Encode {
            target: capture,
            cursor: tile_read(capture.cursor, frame_cursor, held),
            pass: capture_pass(&capture.color),
            refusable: true,
            warp,
            scanout: false,
        }));
        // The cursor the frame shows: the one it draws, else the one it shows undrawn.
        let shown = frame_cursor.or(shown_cursor.map(Some));
        let frame = OfFrame {
            backdrops,
            cursor: shown,
        };
        let mut encoded = submit(renderer, scene, Some(frame), &list, waits, &encodes, users)?;
        encoded.user_drawn = user_drawn;
        // The target's own slot (it asks for no readback): the captures' follow it.
        if scanout.is_some() {
            encoded.readbacks.remove(0);
            encoded.refused.remove(0);
        }
        Ok(encoded)
    }
}

/// What a frame brings to its submission: its backdrops, and the cursor region it shows
/// (`Some(None)`: one outside the scene; `None`: no cursor).
struct OfFrame<'b> {
    backdrops: &'b mut Backdrops,
    cursor: Option<Option<Rect<i32, Framebuffer>>>,
}

/// One target of a submission: the target, how it shows the cursor, the pass it is timed
/// as, and whether it is left out alone when it would alias (a capture's) rather than
/// failing the submission (the output's own).
struct Encode<'t, 'a> {
    target: &'t EncodeTarget<'a>,
    cursor: TileRead,
    pass: Pass,
    /// What it shows the scene through ([`FrameRecorder::post_process`]).
    warp: Option<Warp>,
    refusable: bool,
    /// Whether it is the frame's own target, which shows the frame's scanout shapes
    /// ([`FrameRecorder::draw_on_scanout`]).
    scanout: bool,
}

/// How an encode given `cursor` reads the tile, in a frame whose own cursor is
/// `frame_cursor` (`Some(None)`: a cursor outside the scene; `None`: no cursor) on a scene
/// whose tile holds `held`.
fn tile_read(
    cursor: Option<CursorDraw>,
    frame_cursor: Option<Option<Rect<i32, Framebuffer>>>,
    held: Option<Rect<i32, Framebuffer>>,
) -> TileRead {
    let Some(cursor) = cursor else {
        return TileRead::None;
    };
    match frame_cursor {
        Some(region) if region == Some(cursor.region()) => TileRead::Frame,
        None if held == Some(cursor.region()) => TileRead::Held(cursor.region()),
        Some(_) | None => TileRead::None,
    }
}

impl Renderer {
    /// Encodes `scene` as it is into each of `targets` in one submission, after the pending
    /// uploads, then copies their readbacks to host memory (ADR-010 decision 3: a capture
    /// that no frame of its output carries). Nothing is drawn on the scene. A target shows
    /// the cursor its tile holds ([`SceneBuffer::cursor`]) if given it; no cursor pass runs.
    /// Every target must have the scene's size; an error otherwise, or as
    /// [`FrameRecorder::finish`] fails, with the uploads kept pending likewise.
    pub fn encode_scene(
        &mut self,
        scene: &mut SceneBuffer,
        targets: &[EncodeTarget<'_>],
    ) -> Result<Encoded, RenderError> {
        let held = scene.held_cursor();
        let encodes: Vec<Encode<'_, '_>> = targets
            .iter()
            .map(|target| Encode {
                target,
                cursor: tile_read(target.cursor, None, held),
                pass: capture_pass(&target.color),
                refusable: true,
                // Without a frame, no post-processing (J-1178).
                warp: None,
                scanout: false,
            })
            .collect();
        submit(
            self,
            scene,
            None,
            &DisplayList::default(),
            Vec::new(),
            &encodes,
            None,
        )
    }
}

impl Renderer {
    /// Encodes the offscreen image `image` (a layer) into each of `targets` in one
    /// submission, after the pending snapshots, uploads and layer draws (a pending draw of
    /// `image` among them, which it then shows), each target's pixel (0, 0) showing the
    /// image's texel `from`, then copies their readbacks to host memory (ADR-010's M4
    /// addendum: a window's capture encoded from its layer). A target may lie partly or
    /// wholly past the image (a share of a window's frame past its layer): where no texel of
    /// it lies, the target is written transparent (opaque black in an X format). The texels of
    /// the image past the size its contents were drawn at and inside its size class are
    /// transparent too, since [`Renderer::draw_layer`] clears the whole image first. No cursor
    /// is encoded. A target whose imported buffer the submission uses through another import
    /// is left out ([`Encoded::refused`]). Every target must have the same size, and its
    /// origin and far edge placed at `from` must lie within the coordinates
    /// ([`ContractError::OutOfBounds`]), and `image` must show something drawn: a draw of it
    /// recorded since its lease, or one pending ([`RenderError::UndrawnOffscreen`]: its draw was
    /// dropped, its pixels are undefined); it obeys the contract of [`FrameRecorder::finish`] on
    /// its color; the pending uploads and draws stay pending on an error as there.
    pub fn encode_offscreen(
        &mut self,
        image: &Texture,
        from: Point<i32, Framebuffer>,
        targets: &[EncodeTarget<'_>],
    ) -> Result<Encoded, RenderError> {
        if !image.is_offscreen() {
            return Err(GpuError::from(ContractError::MissingUsage {
                needed: "render_target (an offscreen image)",
            })
            .into());
        }
        if !self.shows_contents(image) {
            return Err(RenderError::UndrawnOffscreen);
        }
        let Some(size) = targets.first().map(|t| t.dest.size()) else {
            return Err(RenderError::EmptyTarget);
        };
        if targets.iter().any(|t| t.dest.size() != size) {
            return Err(GpuError::from(ContractError::OutOfBounds {
                what: "the render target (its size differs from the others')",
            })
            .into());
        }
        let specs: Vec<EncodeSpec<'_>> = targets
            .iter()
            .map(|t| EncodeSpec {
                damage: &t.damage,
                color: &t.color,
                format: t.dest.encode_format(),
                opaque: t.dest.opaque(),
                cursor: TileRead::None,
                warp: None,
                scanout: false,
            })
            .collect();
        let plan = plan::offscreen_encode(from, size, &specs).map_err(GpuError::from)?;

        let gpu = self.gpu().clone();
        let mut s = gpu.begin_submission()?;
        let paths = self.record_prologue(&mut s, None)?;
        let renderer: &Renderer = self;
        let mut refused = vec![false; targets.len()];
        for pass in &plan.passes {
            let plan::Pass::Encode { target, pass } = pass else {
                unreachable!("an offscreen encode plans encode passes only")
            };
            let dest = targets[*target].dest;
            if let Some(foreign) = dest.foreign()
                && s.writes_alias(foreign)
            {
                refused[*target] = true;
                continue;
            }
            record_pass(
                &mut s,
                dest.target(),
                pass,
                &[image.input(None)],
                |kind| renderer.pipeline(kind, Some(dest.encode_format())),
                |source| (source == Source::Scene).then_some((0, Filter::Nearest)),
            )?;
            s.mark_time(capture_pass(&targets[*target].color).tag());
        }
        let full = Rect::from_size(size);
        let mut readbacks = Vec::with_capacity(targets.len());
        for (target, refused) in targets.iter().zip(&refused) {
            let rect = target
                .readback
                .and_then(|r| r.intersection(&full))
                .filter(|r| !r.is_empty() && !refused);
            readbacks.push(match rect {
                Some(rect) => Some(s.copy_to_host(target.dest.input(), px_rect(rect))?),
                None => None,
            });
        }
        if readbacks.iter().any(Option::is_some) {
            s.mark_time(Pass::Capture.tag());
        }
        let submitted = s.submit();
        self.settle_uploads(&submitted);
        self.note_color_paths(&submitted, paths);
        Ok(Encoded {
            fence: submitted?,
            readbacks,
            refused,
            user_drawn: Vec::new(),
        })
    }
}

/// The pass a capture's encode into a target of `color` is timed as: a capture tone-mapped
/// to SDR apart from the plain ones (m5b-plan E3).
fn capture_pass(color: &EncodePlan) -> Pass {
    if color.tone_curve().is_some() {
        Pass::ToneMap
    } else {
        Pass::Capture
    }
}

/// Records the whole redraw of the offscreen image `target` by `ops`, in a pass marked
/// before the submission's uploads for a snapshot (ADR-014's M4 addendum, 4). With a frame's
/// lookup in `users` its user draws draw their shaders (the frame's budget resolved them),
/// binding 1 the transparent image where it reads nothing else, each run of them timed apart
/// if the lookup's frame asks for that ([`Pass::User`], the layer's draws before it
/// [`Pass::Layer`]; J-7313); without one, their fallbacks.
pub(crate) fn record_offscreen<'p>(
    s: &mut Submission<'_>,
    target: &Texture,
    ops: &[DrawOp<Texture>],
    phase: Phase,
    users: Option<&crate::renderer::FrameUsers<'p>>,
    pipeline: impl Fn(PipelineKind) -> &'p koke_gpu::Pipeline,
) -> Result<(), GpuError> {
    let image = target
        .offscreen_image()
        .expect("only offscreen images are queued");
    let size = target.size();
    let size = koke_geom::Size::<i32, Framebuffer>::new(size.w(), size.h())
        .expect("a texture's size is valid");
    let lookup = users.and_then(|users| users.users);
    let planned = plan::offscreen_pass(ops, size, Texture::sampled_size, lookup.is_some());
    let pass = bindable(ops, &planned);
    let pass = &*users_bound(&pass, lookup);
    let textures = pass_textures(ops, pass);
    let blank = users
        .and_then(|users| users.blank)
        .filter(|_| pass.draws.iter().any(|d| d.second == Some(Source::Blank)));
    let inputs: Vec<Input<'_>> = textures
        .iter()
        .map(PassTexture::input)
        .chain(blank.map(|blank| blank.input(None)))
        .collect();
    let pipeline = |kind| match kind {
        PipelineKind::User(key) => {
            lookup
                .and_then(|users| users.pipeline(&key))
                .expect("users_bound keeps the user draws whose pipeline is ready")
                .pipeline
        }
        kind => pipeline(kind),
    };
    let texture = |source| match source {
        Source::Blank => blank.map(|_| (textures.len(), Filter::Nearest)),
        _ => {
            let (tex, filter) = op_source(ops, source)?;
            let index = textures.iter().position(|t| *t == tex);
            Some((index.expect("every sampled texture is an input"), filter))
        }
    };
    let timed_apart = users.is_some_and(|users| users.timed_apart);
    for run in timed_runs(pass) {
        let area = px_rect(run.area);
        let apart = timed_apart && run.timed == Pass::User;
        let render = match phase {
            Phase::Snapshot => {
                s.render_before_uploads(Target::Image(image), run.load, area, &inputs)?
            }
            Phase::Layer | Phase::Thumbnail => {
                if apart {
                    s.mark_time(Pass::Layer.tag());
                    s.begin_exact_section();
                }
                s.render(Target::Image(image), run.load, area, &inputs)?
            }
        };
        record_draws(render, run.draws, &inputs, pipeline, texture)?;
        if apart {
            s.end_exact_section(Pass::User.tag());
        }
    }
    Ok(())
}

/// Plans `list` on `scene` with `encodes` and submits it once (see
/// [`FrameRecorder::finish`]); a submission without a frame has no `frame`. A refusable encode whose imported buffer the submission uses through
/// another import is left out ([`Encoded::refused`]).
fn submit(
    renderer: &mut Renderer,
    scene: &mut SceneBuffer,
    frame: Option<OfFrame<'_>>,
    list: &DisplayList<Texture>,
    waits: Vec<SyncFile>,
    encodes: &[Encode<'_, '_>],
    users: Option<&dyn UserPipelineLookup>,
) -> Result<Encoded, RenderError> {
    if encodes.iter().any(|e| e.target.dest.size() != scene.size()) {
        return Err(GpuError::from(ContractError::OutOfBounds {
            what: "the render target (its size differs from the scene's)",
        })
        .into());
    }
    let (mut backdrops, shown_cursor) = match frame {
        Some(OfFrame { backdrops, cursor }) => (Some(backdrops), cursor),
        None => (None, None),
    };
    let specs: Vec<EncodeSpec<'_>> = encodes
        .iter()
        .map(|e| EncodeSpec {
            damage: &e.target.damage,
            color: &e.target.color,
            format: e.target.dest.encode_format(),
            opaque: e.target.dest.opaque(),
            cursor: e.cursor,
            warp: e.warp,
            scanout: e.scanout,
        })
        .collect();
    let plan = match plan::single_pass(list, scene.size(), &specs, codes_size) {
        Ok(plan) => plan,
        Err(why) => {
            if list.single_pass {
                tracing::trace!(?why, "a frame in two passes");
            }
            plan::plan(
                list,
                scene.size(),
                &specs,
                |key| backdrops.as_ref().and_then(|b| b.drawable(key)),
                Texture::sampled_size,
            )
            .map_err(GpuError::from)?
        }
    };
    let stale = plan
        .stale_after(&list.captures, scene.size(), scene.stale())
        .map_err(|plan::StaleRead| {
            GpuError::from(ContractError::OutOfBounds {
                what: "the part of the scene it reads (stale since a single-pass frame)",
            })
        })?;
    if let Some(backdrops) = backdrops.as_deref_mut() {
        backdrops.prepare_images(list.captures.iter().map(|c| &c.key), |size| {
            renderer.create_backdrop(size)
        })?;
        let chain = plan
            .passes
            .iter()
            .filter_map(|pass| match pass {
                plan::Pass::Blur(batch) => Some(batch.chain_levels()),
                _ => None,
            })
            .max();
        if let Some(levels) = chain {
            backdrops.prepare_chain(scene.size(), levels, |size| renderer.create_backdrop(size))?;
        }
    }
    for pass in &plan.passes {
        let (image, size) = match pass {
            plan::Pass::Cursor(cursor) => (scene.cursor_tile_mut(), cursor.tile),
            plan::Pass::Cover(cover) => (scene.cursor_cover_mut(), cover.tile),
            _ => continue,
        };
        image.prepare(size, |size| renderer.create_cursor_tile(size))?;
    }
    // The tile is an input only of a submission that draws the cursor in it or reads it.
    let reads_tile = plan.passes.iter().any(|pass| match pass {
        plan::Pass::Cursor(_) => true,
        plan::Pass::Encode { pass, .. } => pass
            .draws
            .iter()
            .any(|d| d.source == Some(Source::CursorTile)),
        _ => false,
    });
    // Only a frame (it has backdrops) draws users' shaders outside its scene.
    let of_frame = backdrops.is_some();
    let blank = if list.ops.iter().any(|op| matches!(op, DrawOp::User { .. }))
        || !list.fills.is_empty()
        || !list.masks.is_empty()
        || of_frame
            && (renderer.fills.recorded().next().is_some() || renderer.layers_have_user_draws())
    {
        Some(blank_texture(renderer, scene)?)
    } else {
        None
    };
    let tile = reads_tile.then(|| scene.cursor_tile().image()).flatten();

    let gpu = renderer.gpu().clone();
    let mut s = gpu.begin_submission()?;
    for f in waits {
        s.wait_for(f);
    }
    // A submission that may draw users' shaders keeps marks for each run of them, before and
    // after, and for its end, however many glass passes it marks (CX15-3).
    if blank.is_some() {
        s.reserve_marks(2 * MAX_USER_DRAWS as u32 + 1);
    }
    let frame_users = of_frame.then_some(crate::renderer::FrameUsers {
        users,
        blank: blank.as_ref(),
        timed_apart: true,
    });
    let paths = renderer.record_prologue(&mut s, frame_users)?
        | drawn_color_paths(&list.ops)
        | list
            .cursor
            .as_ref()
            .map_or(ColorPaths::NONE, |cursor| drawn_color_paths(&cursor.ops));
    let pipelines: &Renderer = renderer;
    let pipeline = |kind, format| pipelines.pipeline(kind, format);
    let scene_format = None;
    // The glasses' masks, timed with the scene passes, as the glasses that read them are.
    let mask_users = crate::renderer::FrameUsers {
        users,
        blank: blank.as_ref(),
        timed_apart: false,
    };
    for mask in &list.masks {
        let ops = std::slice::from_ref(&mask.op);
        record_offscreen(
            &mut s,
            &mask.image,
            ops,
            Phase::Layer,
            Some(&mask_users),
            |kind| pipeline(kind, scene_format),
        )?;
    }
    if !list.masks.is_empty() {
        s.mark_time(Pass::Scene.tag());
    }
    let scene_input = |source| match source {
        Source::Scene => Some((0, Filter::Nearest)),
        Source::WarpedScene { filter } => Some((0, filter)),
        Source::CursorTile => Some((1, Filter::Nearest)),
        Source::OpTexture { .. }
        | Source::OpNewTexture { .. }
        | Source::OpChroma { .. }
        | Source::Backdrop { .. }
        | Source::BlurredBackdrop { .. }
        | Source::BlurLevel { .. }
        | Source::CursorCover
        | Source::Correction
        | Source::Blank => None,
    };
    let lut = list.correction.as_ref().map(|correction| &correction.tex);
    let mut cursor_drawn = None;
    let mut refused = vec![false; encodes.len()];
    for pass in &plan.passes {
        match pass {
            plan::Pass::Delay(pass) => {
                record_pass(
                    &mut s,
                    Target::Image(scene.image()),
                    pass,
                    &[],
                    |kind| pipeline(kind, scene_format),
                    |_| None,
                )?;
                s.mark_time(Pass::Scene.tag());
            }
            plan::Pass::Scene(pass) => {
                let backdrops = backdrops
                    .as_deref()
                    .expect("only a frame with backdrops draws on the scene");
                let of_frame = SceneInputs {
                    backdrops,
                    users,
                    blank: blank.as_ref(),
                };
                record_scene_pass(&mut s, scene, &of_frame, &list.ops, pass, |kind| {
                    pipeline(kind, scene_format)
                })?;
                s.mark_time(Pass::Scene.tag());
            }
            plan::Pass::Effect(effect) => {
                let backdrops = backdrops
                    .as_deref()
                    .expect("only a frame with backdrops captures them");
                let key = &list.captures[effect.capture].key;
                let backdrop = backdrops
                    .image(key)
                    .expect("finish gave each capture inside the scene an image");
                record_pass(
                    &mut s,
                    Target::Image(backdrop),
                    &effect.pass(scene.size()),
                    &[Input::Image(scene.image())],
                    |kind| pipeline(kind, scene_format),
                    scene_input,
                )?;
                s.mark_time(Pass::Backdrop.tag());
            }
            plan::Pass::Blur(batch) => {
                let backdrops = backdrops
                    .as_deref()
                    .expect("only a frame with backdrops blurs them");
                record_blur(&mut s, scene, backdrops, &list.captures, batch, |kind| {
                    pipeline(kind, scene_format)
                })?;
                s.mark_time(Pass::Blur.tag());
            }
            plan::Pass::Cursor(cursor) => {
                let tile = tile.expect("finish gave the cursor pass a tile");
                let frame_cursor = list.cursor.as_ref().expect("a cursor pass has a cursor");
                record_cursor_pass(
                    &mut s,
                    scene,
                    tile,
                    &frame_cursor.ops,
                    &cursor.pass,
                    |kind| pipeline(kind, scene_format),
                )?;
                cursor_drawn = frame_cursor.region;
                s.mark_time(Pass::Scene.tag());
            }
            plan::Pass::Cover(cover) => {
                let image = scene.cursor_cover().image();
                let frame_cursor = list.cursor.as_ref().expect("a cover is of a cursor");
                record_cursor_pass(
                    &mut s,
                    scene,
                    image.expect("the cover's image was prepared"),
                    &frame_cursor.ops,
                    &cover.pass,
                    |kind| pipeline(kind, scene_format),
                )?;
                s.mark_time(Pass::Scene.tag());
            }
            plan::Pass::Fill { fill, second } => {
                let fill = &list.fills[*fill];
                let image = match second {
                    crate::user_fill::FillSecond::Backdrop => fill
                        .backdrop
                        .as_ref()
                        .and_then(|key| backdrops.as_deref().and_then(|b| b.image(key))),
                    crate::user_fill::FillSecond::Blank => None,
                };
                let second = match image {
                    Some(image) => Some(Input::Image(image)),
                    None => blank.as_ref().map(|blank| blank.input(None)),
                };
                let exact = matches!(fill.verdict, crate::user_fill::FillVerdict::Draw);
                if exact {
                    s.begin_exact_section();
                }
                if record_fill(
                    &mut s,
                    &fill.target,
                    &fill.draw,
                    fill.verdict,
                    second,
                    users,
                )? {
                    if exact {
                        s.end_exact_section(Pass::User.tag());
                    } else {
                        s.mark_time(Pass::User.tag());
                    }
                }
            }
            plan::Pass::Encode { target, pass } => {
                let encode = &encodes[*target];
                let dest = encode.target.dest;
                if refused[*target] {
                    continue;
                }
                if encode.refusable
                    && let Some(image) = dest.foreign()
                    && s.writes_alias(image)
                {
                    refused[*target] = true;
                    continue;
                }
                let lut = lut.filter(|_| reads_correction(pass));
                let inputs: Vec<Input<'_>> = std::iter::once(scene.image())
                    .chain(tile)
                    .map(Input::Image)
                    .chain(lut.map(|lut| lut.input(None)))
                    .collect();
                let last = inputs.len() - 1;
                record_pass(
                    &mut s,
                    dest.target(),
                    pass,
                    &inputs,
                    |kind| pipeline(kind, Some(dest.encode_format())),
                    |source| match source {
                        Source::Correction => Some((last, Filter::Nearest)),
                        source => scene_input(source),
                    },
                )?;
                s.mark_time(encode.pass.tag());
            }
            plan::Pass::Direct { target, pass } => {
                let encode = &encodes[*target];
                let dest = encode.target.dest;
                let textures = pass_textures(&list.ops, pass);
                let inputs: Vec<Input<'_>> = textures.iter().map(PassTexture::input).collect();
                record_pass(
                    &mut s,
                    dest.target(),
                    pass,
                    &inputs,
                    |kind| pipeline(kind, Some(dest.encode_format())),
                    |source| {
                        let (tex, filter) = op_source(&list.ops, source)?;
                        let index = textures.iter().position(|t| *t == tex);
                        Some((index.expect("every sampled texture is an input"), filter))
                    },
                )?;
                s.mark_time(encode.pass.tag());
            }
            plan::Pass::Scanout { target, pass } => {
                let encode = &encodes[*target];
                let dest = encode.target.dest;
                let textures = scanout_textures(&list.scanout, pass);
                let mut inputs: Vec<Input<'_>> = textures.iter().map(|t| t.input(None)).collect();
                let cover = inputs.len();
                if (pass.draws.iter()).any(|d| d.source == Some(Source::CursorCover)) {
                    let image = scene.cursor_cover().image();
                    inputs.push(Input::Image(image.expect("the cover pass drew it")));
                }
                let correction = inputs.len();
                let lut = lut.filter(|_| reads_correction(pass));
                inputs.extend(lut.map(|lut| lut.input(None)));
                record_pass(
                    &mut s,
                    dest.target(),
                    pass,
                    &inputs,
                    |kind| pipeline(kind, Some(dest.encode_format())),
                    |source| {
                        match source {
                            Source::CursorCover => return Some((cover, Filter::Nearest)),
                            Source::Correction => return Some((correction, Filter::Nearest)),
                            _ => {}
                        }
                        let (tex, filter) = scanout_source(&list.scanout, source)?;
                        let index = textures.iter().position(|t| t.same(tex));
                        Some((index.expect("every sampled texture is an input"), filter))
                    },
                )?;
                s.mark_time(encode.pass.tag());
            }
        }
    }
    let mut readbacks = Vec::with_capacity(encodes.len());
    let full = Rect::from_size(scene.size());
    for (encode, refused) in encodes.iter().zip(&refused) {
        let rect = encode
            .target
            .readback
            .and_then(|r| r.intersection(&full))
            .filter(|r| !r.is_empty() && !refused);
        let readback = match rect {
            Some(rect) => Some(s.copy_to_host(encode.target.dest.input(), px_rect(rect))?),
            None => None,
        };
        readbacks.push(readback);
    }
    if readbacks.iter().any(Option::is_some) {
        s.mark_time(Pass::Capture.tag());
    }
    let submitted = s.submit();
    renderer.settle_uploads(&submitted);
    renderer.note_color_paths(&submitted, paths);
    let fence = submitted?;
    scene.set_stale(stale);
    scene.set_last_ops_len(list.ops.len());
    for fill in &list.fills {
        if matches!(
            fill.verdict,
            crate::user_fill::FillVerdict::Draw | crate::user_fill::FillVerdict::Clear
        ) {
            fill.target.mark_filled();
        }
    }
    // Only a frame (it has backdrops) changes what the tile holds.
    if let Some(backdrops) = backdrops {
        backdrops.commit_frame();
        scene.cursor_shown(shown_cursor, cursor_drawn);
    }
    Ok(Encoded {
        fence,
        readbacks,
        refused,
        user_drawn: Vec::new(),
    })
}

/// Whether a draw of `pass` reads the image of the target's 3D LUT.
fn reads_correction(pass: &DrawPass) -> bool {
    pass.draws
        .iter()
        .any(|d| d.second == Some(Source::Correction))
}

/// The size of `tex` if its texels are 8-bit codes, which a target of 8 bits can hold as they
/// are; `None` for one of 10 bits, FP16 (a window's layer) or YCbCr.
fn codes_size(tex: &Texture) -> Option<Size<i32, Buffer>> {
    let codes = match tex.input(None) {
        Input::Image(image) => matches!(
            image.format(),
            ImageFormat::Bgra8Unorm | ImageFormat::Rgba8Unorm
        ),
        Input::Foreign(image) => {
            EncodeFormat::of(image.format()).is_some_and(|f| f.color_bits() == 8)
        }
        Input::Plane(..) => false,
    };
    codes.then(|| tex.sampled_size())
}

/// What a scene pass samples besides its operations' textures: the frame's backdrops, the
/// user pipelines its user draws draw with, and the transparent 1×1 texture.
struct SceneInputs<'f> {
    backdrops: &'f Backdrops,
    users: Option<&'f dyn UserPipelineLookup>,
    blank: Option<&'f Texture>,
}

/// Records the scene pass `pass` of the operations `ops`, sampling their textures, the
/// images of their backdrops and the transparent texture; a user draw with its user
/// pipeline, binding only what its shader samples.
fn record_scene_pass<'p>(
    s: &mut Submission<'_>,
    scene: &SceneBuffer,
    of_frame: &SceneInputs<'p>,
    ops: &[DrawOp<Texture>],
    pass: &DrawPass,
    pipeline: impl Fn(PipelineKind) -> &'p koke_gpu::Pipeline,
) -> Result<(), GpuError> {
    let mut needs_bindable = false;
    let mut has_user = false;
    for draw in &pass.draws {
        if matches!(draw.pipeline, PipelineKind::User(_)) {
            has_user = true;
        }
        if !needs_bindable && (draw.source.is_some() || draw.second.is_some()) {
            for source in [draw.source, draw.second].into_iter().flatten() {
                if matches!(
                    source,
                    Source::OpTexture { .. }
                        | Source::OpNewTexture { .. }
                        | Source::OpChroma { .. }
                ) && op_source(ops, source).is_none()
                {
                    needs_bindable = true;
                    break;
                }
            }
        }
    }
    let pass = if needs_bindable {
        bindable(ops, pass)
    } else {
        Cow::Borrowed(pass)
    };
    let pass = if has_user {
        users_bound(&pass, of_frame.users)
    } else {
        pass
    };
    let pass = &*pass;

    // Single pass to collect distinct textures, backdrops, blank usage, and O(1) lookup tables.
    let mut textures: Vec<PassTexture<'_>> = Vec::with_capacity(16);
    let mut images: Vec<(&BackdropKey, &koke_gpu::Image)> = Vec::new();
    let mut uses_blank = false;
    const LUT_CAP: usize = 512;
    const LUT_NONE: u16 = u16::MAX;
    let use_lut = ops.len() <= LUT_CAP;
    let mut op_tex_lut = [LUT_NONE; LUT_CAP];
    let mut op_new_lut = [LUT_NONE; LUT_CAP];
    let mut op_chroma_lut = [LUT_NONE; LUT_CAP];
    let mut op_bg_lut = [LUT_NONE; LUT_CAP];
    for draw in &pass.draws {
        if draw.source.is_none() && draw.second.is_none() {
            continue;
        }
        if draw.second == Some(Source::Blank) {
            uses_blank = true;
        }
        for source in [draw.source, draw.second].into_iter().flatten() {
            match source {
                Source::OpTexture { op, .. }
                | Source::OpNewTexture { op, .. }
                | Source::OpChroma { op } => {
                    let slot = if use_lut {
                        match source {
                            Source::OpTexture { .. } => Some(&mut op_tex_lut[op]),
                            Source::OpNewTexture { .. } => Some(&mut op_new_lut[op]),
                            Source::OpChroma { .. } => Some(&mut op_chroma_lut[op]),
                            _ => None,
                        }
                    } else {
                        None
                    };
                    if let Some(&v) = slot.as_deref()
                        && v != LUT_NONE
                    {
                        continue;
                    }
                    if let Some((tex, _)) = op_source(ops, source) {
                        let idx = match textures.iter().position(|t| *t == tex) {
                            Some(idx) => idx,
                            None => {
                                let idx = textures.len();
                                textures.push(tex);
                                idx
                            }
                        };
                        if let Some(slot) = slot {
                            *slot = u16::try_from(idx).expect("LUT_CAP guarantees idx < u16::MAX");
                        }
                    }
                }
                Source::Backdrop { op } | Source::BlurredBackdrop { op } => {
                    if use_lut && op_bg_lut[op] != LUT_NONE {
                        continue;
                    }
                    let key = backdrop_key(ops, op);
                    let idx = match images.iter().position(|(k, _)| *k == key) {
                        Some(idx) => idx,
                        None => {
                            let image = of_frame
                                .backdrops
                                .image(key)
                                .expect("the plan draws only the backdrops that have an image");
                            let idx = images.len();
                            images.push((key, image));
                            idx
                        }
                    };
                    if use_lut {
                        op_bg_lut[op] =
                            u16::try_from(idx).expect("LUT_CAP guarantees idx < u16::MAX");
                    }
                }
                _ => {}
            }
        }
    }
    let blank = of_frame.blank.filter(|_| uses_blank);
    let tex_count = textures.len();
    let img_count = images.len();
    let mut inputs: Vec<Input<'_>> =
        Vec::with_capacity(tex_count + img_count + usize::from(blank.is_some()));
    inputs.extend(
        textures
            .iter()
            .map(PassTexture::input)
            .chain(images.iter().map(|(_, image)| Input::Image(image)))
            .chain(blank.map(|blank| blank.input(None))),
    );
    let users = of_frame.users;
    let pipeline = |kind| match kind {
        PipelineKind::User(key) => {
            users
                .and_then(|users| users.pipeline(&key))
                .expect("users_bound keeps the user draws whose pipeline is ready")
                .pipeline
        }
        kind => pipeline(kind),
    };
    let texture = |source| match source {
        Source::Backdrop { op } | Source::BlurredBackdrop { op } => {
            let index = if use_lut {
                let v = op_bg_lut[op];
                debug_assert!(v != LUT_NONE, "every drawn backdrop is an input");
                usize::from(v)
            } else {
                let key = backdrop_key(ops, op);
                images
                    .iter()
                    .position(|(k, _)| *k == key)
                    .expect("every drawn backdrop is an input")
            };
            let filter = match source {
                Source::BlurredBackdrop { .. } => Filter::Linear,
                _ => Filter::Nearest,
            };
            Some((tex_count + index, filter))
        }
        Source::Blank => blank.map(|_| (tex_count + img_count, Filter::Nearest)),
        Source::OpTexture { op, filter } if use_lut => {
            let v = op_tex_lut[op];
            debug_assert!(v != LUT_NONE, "every sampled texture is an input");
            Some((usize::from(v), filter))
        }
        Source::OpNewTexture { op, filter } if use_lut => {
            let v = op_new_lut[op];
            debug_assert!(v != LUT_NONE, "every sampled texture is an input");
            Some((usize::from(v), filter))
        }
        Source::OpChroma { op } if use_lut => {
            let v = op_chroma_lut[op];
            debug_assert!(v != LUT_NONE, "every sampled texture is an input");
            Some((usize::from(v), Filter::Linear))
        }
        _ => {
            let (tex, filter) = op_source(ops, source)?;
            let index = textures.iter().position(|t| *t == tex);
            Some((index.expect("every sampled texture is an input"), filter))
        }
    };
    // M7 (J-7198): the user draws are timed apart, each run of them an exact section (CX15-3);
    // the caller's mark ends the last run of the scene's own draws.
    if !has_user {
        if !pass.draws.is_empty() {
            let render = s.render(
                Target::Image(scene.image()),
                pass.load,
                px_rect(pass.area),
                &inputs,
            )?;
            record_draws(render, &pass.draws, &inputs, pipeline, texture)?;
        }
        return Ok(());
    }
    let mut runs = timed_runs(pass).peekable();
    while let Some(run) = runs.next() {
        if run.timed == Pass::User {
            s.begin_exact_section();
        }
        let render = s.render(
            Target::Image(scene.image()),
            run.load,
            px_rect(run.area),
            &inputs,
        )?;
        record_draws(render, run.draws, &inputs, pipeline, texture)?;
        if run.timed == Pass::User {
            s.end_exact_section(run.timed.tag());
        } else if runs.peek().is_some() {
            s.mark_time(run.timed.tag());
        }
    }
    Ok(())
}

/// `pass` with each user draw bound as its pipeline in `users` samples (binding 0, binding
/// 1: what its shader does not sample is not bound), and without one whose pipeline `users`
/// does not hold (the frame resolved those to their fallbacks: none is left).
fn users_bound<'p>(
    pass: &'p DrawPass,
    users: Option<&dyn UserPipelineLookup>,
) -> Cow<'p, DrawPass> {
    if !pass
        .draws
        .iter()
        .any(|d| matches!(d.pipeline, PipelineKind::User(_)))
    {
        return Cow::Borrowed(pass);
    }
    let mut bound = pass.clone();
    bound.draws.retain_mut(|draw| {
        let PipelineKind::User(key) = draw.pipeline else {
            return true;
        };
        let Some(user) = users.and_then(|users| users.pipeline(&key)) else {
            return false;
        };
        draw.source = draw.source.filter(|_| user.samples[0]);
        draw.second = draw.second.filter(|_| user.samples[1]);
        true
    });
    Cow::Owned(bound)
}

/// An image of `renderer`'s pool to draw a glass's mask of `size` in; `None` if the pool or the
/// device has no room for it (warned of once: the glass then draws nothing). A lost device is
/// an error.
fn mask_image(
    renderer: &mut Renderer,
    size: Size<i32, Buffer>,
) -> Result<Option<Texture>, RenderError> {
    match renderer.lease_offscreen(OffscreenKind::Layer, size) {
        Ok(image) => Ok(Some(image)),
        Err(e @ RenderError::Gpu(GpuError::DeviceLost)) => Err(e),
        Err(e) => {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| {
                tracing::warn!(
                    %e,
                    "no image for the mask a user's shader draws of a glass: the glass shows no \
                     blur (told once)"
                );
            });
            Ok(None)
        }
    }
}

/// The scene's transparent 1×1 texture (binding 1 of a user's shader that reads nothing
/// there), made once a scene (a rebuilt device's scene makes its own).
fn blank_texture(renderer: &mut Renderer, scene: &mut SceneBuffer) -> Result<Texture, RenderError> {
    if let Some(blank) = scene.blank() {
        return Ok(blank.clone());
    }
    let size = koke_geom::Size::new(1, 1).expect("a pixel");
    let blank = renderer.compositor_texture(ShmFormat::Argb8888, size, 4, &[0; 4])?;
    scene.set_blank(blank.clone());
    Ok(blank)
}

/// Records the cursor pass `pass` of the cursor's operations `ops` on the cursor tile
/// `tile` (or its cover), sampling the scene (the copy) and the operations' textures.
fn record_cursor_pass<'p>(
    s: &mut Submission<'_>,
    scene: &SceneBuffer,
    tile: &koke_gpu::Image,
    ops: &[DrawOp<Texture>],
    pass: &DrawPass,
    pipeline: impl Fn(PipelineKind) -> &'p koke_gpu::Pipeline,
) -> Result<(), GpuError> {
    let pass = &*bindable(ops, pass);
    let textures = pass_textures(ops, pass);
    let inputs: Vec<Input<'_>> = std::iter::once(Input::Image(scene.image()))
        .chain(textures.iter().map(PassTexture::input))
        .collect();
    record_pass(
        s,
        Target::Image(tile),
        pass,
        &inputs,
        pipeline,
        |source| match source {
            Source::Scene => Some((0, Filter::Nearest)),
            _ => {
                let (tex, filter) = op_source(ops, source)?;
                let index = textures.iter().position(|t| *t == tex);
                Some((
                    1 + index.expect("every sampled texture is an input"),
                    filter,
                ))
            }
        },
    )
}

/// Records the UI fill `draw` of `target` as `verdict` says (G6): its pass with its user
/// pipeline in `users`, binding 1 reading `second` where its shader samples it; or the
/// target cleared; or nothing. True if it recorded a pass.
pub(crate) fn record_fill(
    s: &mut Submission<'_>,
    target: &Texture,
    draw: &crate::UserFillDraw,
    verdict: crate::user_fill::FillVerdict,
    second: Option<Input<'_>>,
    users: Option<&dyn UserPipelineLookup>,
) -> Result<bool, GpuError> {
    use crate::user_fill::FillVerdict;
    let Some(image) = target.offscreen_image() else {
        return Ok(false);
    };
    let size = target.size();
    let user = users.and_then(|users| users.pipeline(&draw.pipeline));
    let pass = match (verdict, user) {
        (FillVerdict::Draw, Some(_)) => crate::user_fill::fill_pass(draw, size, Source::Blank),
        (FillVerdict::Draw | FillVerdict::Clear, _) => None,
        (FillVerdict::Keep | FillVerdict::Undecided, _) => return Ok(false),
    };
    let full = Rect::from_size(
        Size::<i32, Framebuffer>::new(size.w(), size.h()).expect("a texture's size is valid"),
    );
    let Some((mut pass, user)) = pass.zip(user) else {
        let cleared = DrawPass {
            load: koke_gpu::Load::Clear([0.0; 4]),
            area: full,
            draws: Vec::new(),
        };
        record_pass(
            s,
            Target::Image(image),
            &cleared,
            &[],
            |_| unreachable!(),
            |_| None,
        )?;
        return Ok(true);
    };
    for d in &mut pass.draws {
        d.second = d.second.filter(|_| user.samples[1] && second.is_some());
    }
    let inputs: Vec<Input<'_>> = second.filter(|_| user.samples[1]).into_iter().collect();
    record_pass(
        s,
        Target::Image(image),
        &pass,
        &inputs,
        |_| user.pipeline,
        |source| (source == Source::Blank).then_some((0, Filter::Nearest)),
    )?;
    Ok(true)
}

/// Records `pass` on `target`: its draws with their scissors, pipelines and push
/// constants. `texture` gives the input index and filter a draw's source samples.
fn record_pass<'s, 'p>(
    s: &'s mut Submission<'_>,
    target: Target<'s>,
    pass: &DrawPass,
    inputs: &[Input<'s>],
    pipeline: impl Fn(PipelineKind) -> &'p koke_gpu::Pipeline,
    texture: impl Fn(Source) -> Option<(usize, Filter)>,
) -> Result<(), GpuError> {
    let render = s.render(target, pass.load, px_rect(pass.area), inputs)?;
    record_draws(render, &pass.draws, inputs, pipeline, texture)
}

/// Records `draws` into `render`, the pass begun: their scissors, pipelines and push
/// constants. `texture` gives the input index and filter a draw's source samples.
fn record_draws<'p>(
    mut render: koke_gpu::RenderPass<'_>,
    draws: &[plan::Draw],
    inputs: &[Input<'_>],
    pipeline: impl Fn(PipelineKind) -> &'p koke_gpu::Pipeline,
    texture: impl Fn(Source) -> Option<(usize, Filter)>,
) -> Result<(), GpuError> {
    let mut push = plan::PushBytes::new();
    for draw in draws {
        render.scissor(px_rect(draw.scissor));
        let p = pipeline(draw.pipeline);
        push.clear();
        draw.push.write_into(&mut push);
        if matches!(draw.pipeline, PipelineKind::User(_)) {
            // A user's shader may declare a shorter block than ABI v1's 256 bytes: the push
            // holds what its stages read, the rest is not read.
            push.truncate(p.push_bytes() as usize);
        }
        let bindings = if draw.source.is_none() && draw.second.is_none() {
            [None, None]
        } else {
            let bindings = [
                draw.source.and_then(&texture),
                draw.second.and_then(&texture),
            ];
            if let Some((index, _)) = bindings[1]
                && matches!(draw.push, plan::Push::TextureColor { .. })
                && let Some(Input::Plane(image, 1)) = inputs.get(index)
                && image.size().1.div_ceil(2) < image.extent().1 / 2
            {
                push.limit_picture_rows(image.size().1);
            }
            bindings
        };
        render.draw_textures(p, &push, bindings)?;
    }
    Ok(())
}

/// `pass` without the draws that sample an operation's texture the operation cannot sample
/// ([`op_source`]: a YCbCr texture outside [`DrawOp::TextureYuv`], or that operation of an
/// RGB texture): those draw nothing, and the frame draws the rest.
fn bindable<'p>(ops: &[DrawOp<Texture>], pass: &'p DrawPass) -> Cow<'p, DrawPass> {
    let unbindable = |source: Source| {
        matches!(
            source,
            Source::OpTexture { .. } | Source::OpNewTexture { .. } | Source::OpChroma { .. }
        ) && op_source(ops, source).is_none()
    };
    let drawable = |draw: &plan::Draw| {
        [draw.source, draw.second]
            .into_iter()
            .flatten()
            .all(|s| !unbindable(s))
    };
    if pass.draws.iter().all(drawable) {
        return Cow::Borrowed(pass);
    }
    let mut kept = pass.clone();
    kept.draws.retain(drawable);
    Cow::Owned(kept)
}

/// A pass input of an operation's texture: the whole texture, or one color plane of a
/// YCbCr texture ([`DrawOp::TextureYuv`]).
#[derive(Copy, Clone, Debug)]
struct PassTexture<'o> {
    tex: &'o Texture,
    plane: Option<u32>,
}

impl PartialEq for PassTexture<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.tex.same(other.tex) && self.plane == other.plane
    }
}

impl PassTexture<'_> {
    fn input(&self) -> Input<'_> {
        self.tex.input(self.plane)
    }
}

/// The distinct textures (and color planes) that the draws of `pass` sample, in order of
/// first use.
fn pass_textures<'o>(ops: &'o [DrawOp<Texture>], pass: &DrawPass) -> Vec<PassTexture<'o>> {
    let mut textures: Vec<PassTexture<'o>> = Vec::new();
    for draw in &pass.draws {
        for source in [draw.source, draw.second].into_iter().flatten() {
            if let Some((tex, _)) = op_source(ops, source)
                && !textures.contains(&tex)
            {
                textures.push(tex);
            }
        }
    }
    textures
}

/// The texture that a draw of the scanout pass samples, one of the frame's scanout
/// operations' `ops`, and its filter.
fn scanout_source(ops: &[ScanoutOp<Texture>], source: Source) -> Option<(&Texture, Filter)> {
    match source {
        Source::OpTexture { op, filter } => match &ops[op] {
            ScanoutOp::Texture { tex, .. } => Some((tex, filter)),
            ScanoutOp::Shape { .. } => None,
        },
        _ => None,
    }
}

/// The distinct textures that the draws of the scanout pass `pass` sample, in order of first
/// use.
fn scanout_textures<'o>(ops: &'o [ScanoutOp<Texture>], pass: &DrawPass) -> Vec<&'o Texture> {
    let mut textures: Vec<&Texture> = Vec::new();
    for source in pass.draws.iter().filter_map(|d| d.source) {
        if let Some((tex, _)) = scanout_source(ops, source)
            && !textures.iter().any(|t| t.same(tex))
        {
            textures.push(tex);
        }
    }
    textures
}

/// The key of the backdrop operation at `op`, which the plan samples.
fn backdrop_key(ops: &[DrawOp<Texture>], op: usize) -> &BackdropKey {
    backdrop_key_of(&ops[op])
}

fn backdrop_key_of(op: &DrawOp<Texture>) -> &BackdropKey {
    match op {
        DrawOp::Backdrop { key, .. }
        | DrawOp::Glass { key, .. }
        | DrawOp::MeshGlass { key, .. } => key,
        DrawOp::Pieces { op, .. } => backdrop_key_of(op),
        DrawOp::User {
            second: UserSecond::Backdrop(key),
            ..
        } => key,
        _ => unreachable!(
            "the plan samples only the backdrops of backdrop, glass and user operations"
        ),
    }
}

/// Records the blur of `batch` (of `captures`): the chain's halvings, level by level, each
/// reading the level below (the scene first), then each capture's last halving into its
/// backdrop's image.
fn record_blur<'p>(
    s: &mut Submission<'_>,
    scene: &SceneBuffer,
    backdrops: &Backdrops,
    captures: &[plan::Capture],
    batch: &plan::BlurBatch,
    pipeline: impl Fn(PipelineKind) -> &'p koke_gpu::Pipeline,
) -> Result<(), GpuError> {
    let level = |j: u32| match j {
        0 => scene.image(),
        j => backdrops
            .chain_level(j)
            .expect("finish gave the chain its levels"),
    };
    let linear = |source| match source {
        Source::BlurLevel { .. } => Some((0, Filter::Linear)),
        _ => None,
    };
    for (j, pass) in (1..).zip(&batch.levels) {
        record_pass(
            s,
            Target::Image(level(j)),
            pass,
            &[Input::Image(level(j - 1))],
            &pipeline,
            linear,
        )?;
    }
    for (capture, pass) in &batch.finals {
        let capture = &captures[*capture];
        let k = capture.blur.as_ref().expect("a blur capture").level();
        let image = backdrops
            .image(&capture.key)
            .expect("finish gave each capture inside the scene an image");
        record_pass(
            s,
            Target::Image(image),
            pass,
            &[Input::Image(level(k - 1))],
            &pipeline,
            linear,
        )?;
    }
    Ok(())
}

/// The texture (or color plane) an operation's texture source samples, and its filter;
/// `None` for another source, and for a texture the operation cannot sample: a YCbCr
/// texture is sampled by [`DrawOp::TextureYuv`] only, its Y plane as the operation's texture
/// and its CbCr plane as its chroma, and that operation samples nothing else (its draws then
/// draw nothing, as a YCbCr decode on another operation does).
fn op_source(ops: &[DrawOp<Texture>], source: Source) -> Option<(PassTexture<'_>, Filter)> {
    let (op, filter, nth, plane) = match source {
        Source::OpTexture { op, filter } => (op, filter, 0, 0),
        Source::OpNewTexture { op, filter } => (op, filter, 1, 0),
        Source::OpChroma { op } => (op, Filter::Linear, 0, 1),
        Source::Backdrop { .. }
        | Source::BlurredBackdrop { .. }
        | Source::BlurLevel { .. }
        | Source::Scene
        | Source::WarpedScene { .. }
        | Source::CursorTile
        | Source::CursorCover
        | Source::Correction
        | Source::Blank => return None,
    };
    let tex = ops[op]
        .textures()
        .nth(nth)
        .expect("the plan samples only the textures of an operation");
    let ycbcr = matches!(ops[op], DrawOp::TextureYuv { .. });
    let plane = match (ycbcr, tex.is_ycbcr()) {
        (true, true) => Some(plane),
        (false, false) if !matches!(source, Source::OpChroma { .. }) => None,
        _ => return None,
    };
    Some((PassTexture { tex, plane }, filter))
}

/// `r` as pixels of the target. A valid rectangle has non-negative width and height.
fn px_rect(r: Rect<i32, Framebuffer>) -> PxRect {
    PxRect {
        x: r.left(),
        y: r.top(),
        width: r.width().unsigned_abs(),
        height: r.height().unsigned_abs(),
    }
}

#[cfg(test)]
mod tests {
    use koke_gpu::{GpuError, MemoryCategory};

    use super::*;
    use crate::backdrop::blur_images_error;

    /// Running out of memory for the blur's images is told apart; a loss is not hidden.
    #[test]
    fn a_blur_out_of_memory_is_told_apart_and_a_loss_is_not() {
        let oom = GpuError::OutOfMemory {
            category: MemoryCategory::EffectCache,
        };
        assert!(matches!(blur_images_error(oom), RenderError::BlurImages(_)));
        assert!(matches!(
            blur_images_error(GpuError::DeviceLost),
            RenderError::Gpu(GpuError::DeviceLost)
        ));
    }
}
