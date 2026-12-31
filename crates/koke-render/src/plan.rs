// SPDX-License-Identifier: GPL-3.0-or-later
//! Plans the passes of one frame from what it recorded. Pure; the texture is a type parameter.
//!
//! A frame is a list of passes, recorded by the caller in this order into one submission:
//! - the delay pass, if the frame asked for one ([`DisplayList::add_delay`]): it draws on
//!   the scene without changing it, so every later pass waits for it;
//! - scene passes: each loads the FP16 scene and draws operations, scissored to their
//!   damage;
//! - at each capture inside the scene, an effect pass that processes the captured part of
//!   the scene into the capture's backdrop, an image of the part's size
//!   ([`EffectPass::pass`]); the scene pass after it resumes the scene ([`Load::Preserve`]);
//! - the cursor pass, if the frame draws a cursor ([`DisplayList::draw_cursor`]) whose
//!   region an encode that shows the frame's cursor writes: it copies the cursor's region
//!   of the scene into the cursor tile and draws the cursor's operations over it (ADR-010
//!   decision 7);
//! - an encode pass per target ([`EncodeSpec`], the scanout's and the captures'; ADR-010
//!   decision 8): encodes the scene 1:1 into the target, then, if the target shows the
//!   cursor ([`TileRead`]), the cursor tile over the cursor's region;
//! - after the encode of the frame's own target, the scanout pass, if the frame draws
//!   shapes or textures on its scanout ([`DisplayList::draw_on_scanout`]; m6-plan 4.6, the capture
//!   indicator): it draws them on the target where its encode wrote, in the target's
//!   encoding, so that no capture's encode shows them. A cursor recorded after some of them
//!   lies in front of those (the module `cover`): where they meet, the pass draws it from an
//!   image of the cursor alone, which the cover pass draws before the encodes.
//!
//! Without captures and delay this is M1a's frame: at most one scene pass and one encode
//! pass, with M1a's encode for the SDR plan. A frame whose encode would only copy the 8-bit
//! codes it draws may go to its target in one pass instead, without the scene
//! ([`Pass::Direct`]; the module `single_pass` has the conditions).
//!
//! The draws place their quads in normalized device coordinates of the whole target, so
//! the caller sets the viewport to the whole target (scene, backdrop or render target),
//! whatever the pass area. A plane or shape is drawn as the quad of its corners in clip
//! coordinates (their `w` carries a plane's perspective), grown by about a screen pixel so
//! that the pixels its edge coverage reaches are drawn ([`PlaneQuad`]).

use std::sync::Arc;

use koke_color::{EncodePlan, Lut3};
use koke_geom::{Buffer, Framebuffer, Homography, Point, Rect, Size};
use koke_gpu::{Blend, ContractError, Filter as GpuFilter, Geometry, Load, ShaderCode};

use crate::backdrop::{BackdropKey, Backdrops, Drawable};
use crate::blur::BlurLayout;
use crate::cursor::CursorTile;
use crate::frame::EncodeDamage;
use crate::ops::{
    BackdropEffect, CornerRadii, DrawOp, Filter, Glass, Paint, PlaneDraw, PlanePlace,
    Premultiplied, RoundedRect, Sampling, ScanoutOp, SdfShape, TextureColor, TextureDraw,
    UserSurface,
};
use crate::post::Warp;
use crate::renderer::RenderError;
use crate::scene::EncodeFormat;
use crate::user_lookup::UserDrawKey;

mod aero;
#[cfg(test)]
mod blue_noise;
mod color;
#[cfg(test)]
mod corrected;
mod cover;
mod mesh;
mod piece;
mod shaded_mask;
mod single_pass;
mod sky;
mod user;

#[cfg(any(test, feature = "testing"))]
pub(crate) use aero::f16_bits;
#[cfg(any(test, feature = "testing"))]
pub(crate) use aero::f16_value;
pub(crate) use aero::{BlendBase, BlendPass, BlurBatch, GlassPush, PaintPush};
pub(crate) use color::{AdaptPush, DecodePush};
use cover::Cover;
pub(crate) use mesh::{MeshGlassPush, MeshPush};
pub(crate) use shaded_mask::{ShadedMask, resolve_shaded_masks};
pub(crate) use single_pass::{StaleRead, single_pass};
pub(crate) use user::{UserPush, resolve_user_draws};

/// The iterations of the delay pipeline that take about a millisecond of GPU time on the
/// A770 (Mesa 26.2.3 ANV), as `measure_delay_iterations_per_ms` measured them (M1b G2:
/// 760 000 iterations took 37.2 ms at the median, 20 400 to 20 500 a millisecond in two
/// runs; short delays run slower, 100 000 took 6.1 ms). An approximation: another device,
/// driver or clock differs.
pub(crate) const DELAY_ITERATIONS_PER_MS: u32 = 20_400;

/// The largest delay of one frame, in iterations of the delay pipeline: about 40 ms on the
/// A770.
pub(crate) const MAX_DELAY_ITERATIONS: u32 = 40 * DELAY_ITERATIONS_PER_MS;

/// The delay pass draws on the scene's top-left corner of at most this many pixels square:
/// few enough fragments that the GPU runs them all at once, so its time follows the
/// iterations and not the scene size.
const DELAY_AREA: i32 = 64;

/// What a frame recorded, in order.
#[derive(Debug)]
pub(crate) struct DisplayList<T> {
    /// The operations.
    pub(crate) ops: Vec<DrawOp<T>>,
    /// The captures, in the order they were recorded.
    pub(crate) captures: Vec<Capture>,
    /// The iterations of the delay pass; 0 for none.
    pub(crate) delay: u32,
    pub(crate) blue_noise: bool,
    /// What the frame's own target shows its colors through, if it is SDR.
    pub(crate) correction: Option<Correction<T>>,
    /// Whether the frame may go to its target in a single pass ([`single_pass`]).
    pub(crate) single_pass: bool,
    /// The cursor, if the frame draws one.
    pub(crate) cursor: Option<CursorList<T>>,
    /// What the frame draws on its own target after the target's encode, in order
    /// ([`DisplayList::draw_on_scanout`]).
    pub(crate) scanout: Vec<ScanoutOp<T>>,
    /// The point of the open batch of glasses ([`DisplayList::glass`]): the number of
    /// operations its captures see.
    batch: Option<usize>,
    /// The UI fills drawn in the frame's order (they read a backdrop; G6), in the order
    /// recorded ([`crate::user_fill::LiveFill`]).
    pub(crate) fills: Vec<crate::user_fill::LiveFill<T>>,
    /// The glass masks users' shaders draw before the scene passes ([`resolve_shaded_masks`]).
    pub(crate) masks: Vec<ShadedMask<T>>,
}

/// The 3D LUT the frame's own SDR target shows its colors through (ADR-048).
#[derive(Clone, Debug)]
pub(crate) struct Correction<T> {
    /// The LUT, for the colors the plan encodes itself.
    pub(crate) lut: Arc<Lut3>,
    /// Its image, which the shaders read ([`Source::Correction`]).
    pub(crate) tex: T,
}

/// The cursor of a frame: operations drawn over a region of the scene in the cursor tile,
/// which the encode reads there instead of the scene.
#[derive(Debug)]
pub(crate) struct CursorList<T> {
    /// The cursor's region of the scene, clipped to it; `None` if it lies outside.
    pub(crate) region: Option<Rect<i32, Framebuffer>>,
    /// The cursor's operations, in the scene's coordinates.
    pub(crate) ops: Vec<DrawOp<T>>,
    /// The number of the frame's scanout operations recorded before it: it lies in front of
    /// them, and under the later ones.
    pub(crate) over: usize,
}

/// A capture of the scene between two operations.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Capture {
    /// The number of operations recorded before it: it sees what they drew.
    pub(crate) before: usize,
    /// Its backdrop.
    pub(crate) key: BackdropKey,
    /// The captured part of the scene; `None` if the capture lay outside the scene.
    pub(crate) area: Option<Rect<i32, Framebuffer>>,
    /// What it does to the captured part.
    pub(crate) effect: BackdropEffect,
    /// A blur's levels.
    pub(crate) blur: Option<BlurLayout>,
}

impl<T> DisplayList<T> {
    pub(crate) fn with_ops_capacity(ops_cap: usize) -> Self {
        Self {
            ops: Vec::with_capacity(ops_cap),
            ..Self::default()
        }
    }
}

impl<T> Default for DisplayList<T> {
    fn default() -> Self {
        Self {
            ops: Vec::new(),
            captures: Vec::new(),
            delay: 0,
            blue_noise: false,
            correction: None,
            single_pass: false,
            cursor: None,
            scanout: Vec::new(),
            batch: None,
            fills: Vec::new(),
            masks: Vec::new(),
        }
    }
}

impl<T> DisplayList<T> {
    /// Adds an operation.
    pub(crate) fn record(&mut self, op: DrawOp<T>) {
        self.ops.push(op);
    }

    /// Captures `region` of a scene of `scene` size after the operations recorded so far,
    /// processed by `effect`, into a new backdrop of `backdrops`.
    pub(crate) fn capture(
        &mut self,
        backdrops: &mut Backdrops,
        scene: Size<i32, Framebuffer>,
        region: Rect<i32, Framebuffer>,
        effect: BackdropEffect,
    ) -> BackdropKey {
        self.batch = None;
        self.capture_at(self.ops.len(), backdrops, scene, region, effect)
    }

    /// Captures `region` after the first `before` operations recorded so far.
    fn capture_at(
        &mut self,
        before: usize,
        backdrops: &mut Backdrops,
        scene: Size<i32, Framebuffer>,
        region: Rect<i32, Framebuffer>,
        effect: BackdropEffect,
    ) -> BackdropKey {
        let area = region
            .intersection(&Rect::from_size(scene))
            .filter(|r| !r.is_empty());
        let blur = match effect {
            BackdropEffect::Blur(filter) => BlurLayout::new(scene, region, &filter),
            BackdropEffect::Copy | BackdropEffect::Invert => None,
        };
        let key = backdrops.reserve(area, effect, blur.clone());
        self.captures.push(Capture {
            before,
            key: key.clone(),
            area,
            effect,
            blur,
        });
        key
    }

    /// Whether the glass `glass` would draw its previous blur in this frame ([`DisplayList::glass`]).
    pub(crate) fn glass_reusable(
        &self,
        backdrops: &Backdrops,
        scene: Size<i32, Framebuffer>,
        glass: &Glass,
        below: &[Rect<i32, Framebuffer>],
    ) -> bool {
        let Some(read) = glass.filter.read_region(glass.region, scene) else {
            return false;
        };
        backdrops
            .glasses()
            .reusable(glass, read, below, backdrops.frame(), |key| {
                backdrops.drawable_area(key).is_some()
            })
            .is_some()
    }

    /// The backdrop of the glass `glass` (m6-plan 4.12's CP-M6-1 notes (1) and (2)): its
    /// blur of an earlier frame if that still applies (the cache's rule, with `below` what
    /// changed under the glass since), else a new blur capture of the scene as drawn so
    /// far. A new capture joins the open batch of glasses (it is captured at the batch's
    /// point) when nothing recorded since that point meets what it reads; else it opens a
    /// batch at this point. Glasses must come in their drawing order.
    pub(crate) fn glass(
        &mut self,
        backdrops: &mut Backdrops,
        scene: Size<i32, Framebuffer>,
        glass: &Glass,
        below: &[Rect<i32, Framebuffer>],
    ) -> BackdropKey {
        let frame = backdrops.frame();
        let effect = BackdropEffect::Blur(glass.filter);
        let Some(read) = glass.filter.read_region(glass.region, scene) else {
            self.batch = None;
            return self.capture_at(self.ops.len(), backdrops, scene, glass.region, effect);
        };
        let reused = backdrops
            .glasses()
            .reusable(glass, read, below, frame, |key| {
                backdrops.drawable_area(key).is_some()
            });
        if let Some(key) = reused {
            backdrops.glasses_mut().reused(glass.id, frame);
            return key;
        }
        let meets = |op: &DrawOp<T>| {
            op.damage()
                .iter()
                .any(|r| r.intersection(&read).is_some_and(|i| !i.is_empty()))
        };
        let before = match self.batch {
            Some(point) if !self.ops[point..].iter().any(meets) => point,
            _ => {
                self.batch = Some(self.ops.len());
                backdrops.glasses_mut().batch_opened();
                self.ops.len()
            }
        };
        let key = self.capture_at(before, backdrops, scene, glass.region, effect);
        backdrops
            .glasses_mut()
            .computed(glass, read, key.clone(), frame);
        key
    }

    /// Draws the cursor of a frame on a scene of `scene` size: `ops` over `region` of the
    /// scene, clipped to it, after every other operation of the frame. A frame draws one
    /// cursor tile: a later call (a cursor drawn under the first, back to front, or over it)
    /// shares it, its region the hull of both and its operations after the first's. It lies in
    /// front of the scanout operations recorded so far.
    pub(crate) fn draw_cursor(
        &mut self,
        scene: Size<i32, Framebuffer>,
        region: Rect<i32, Framebuffer>,
        ops: Vec<DrawOp<T>>,
    ) {
        let region = region
            .intersection(&Rect::from_size(scene))
            .filter(|r| !r.is_empty());
        let over = self.scanout.len();
        match &mut self.cursor {
            None => self.cursor = Some(CursorList { region, ops, over }),
            Some(first) => {
                first.over = over;
                first.region = match (first.region, region) {
                    (Some(a), Some(b)) => Rect::from_edges(
                        a.left().min(b.left()),
                        a.top().min(b.top()),
                        a.right().max(b.right()),
                        a.bottom().max(b.bottom()),
                    )
                    .ok(),
                    (a, b) => a.or(b),
                };
                first.ops.extend(ops);
            }
        }
    }

    /// Draws `op` on the frame's own target after its encode (the spec that is the
    /// scanout's: [`EncodeSpec::scanout`]), over what the encode wrote there and nowhere
    /// else: no capture's encode shows it. Its premultiplied blend-space colors are written
    /// in the target's encoding (a light, α = 0, draws nothing).
    pub(crate) fn draw_on_scanout(&mut self, op: ScanoutOp<T>) {
        self.scanout.push(op);
    }

    /// Adds `iterations` to the delay. Over [`MAX_DELAY_ITERATIONS`] in total, an error that
    /// leaves the delay unchanged.
    pub(crate) fn add_delay(&mut self, iterations: u32) -> Result<(), RenderError> {
        match self.delay.checked_add(iterations) {
            Some(delay) if delay <= MAX_DELAY_ITERATIONS => {
                self.delay = delay;
                Ok(())
            }
            _ => Err(RenderError::DelayTooLong {
                max: MAX_DELAY_ITERATIONS,
            }),
        }
    }
}

/// How a frame is encoded into one of its targets.
#[derive(Copy, Clone, Debug)]
pub(crate) struct EncodeSpec<'a> {
    /// The encoded part of the scene.
    pub(crate) damage: &'a EncodeDamage,
    /// The output's encode.
    pub(crate) color: &'a EncodePlan,
    /// The target's layout.
    pub(crate) format: EncodeFormat,
    /// True for X-format targets (`FormatTable::is_opaque` of the target format); they get
    /// alpha 1.
    pub(crate) opaque: bool,
    /// Whether, and which, cursor the target shows.
    pub(crate) cursor: TileRead,
    /// The post-processing the encode shows the scene through, if any (it then reads the
    /// whole scene: [`Warp`]).
    pub(crate) warp: Option<Warp>,
    /// Whether the target is the frame's own (the output's scanout): the frame's scanout
    /// shapes ([`DisplayList::draw_on_scanout`]) are drawn on it after its encode. A
    /// capture's never is.
    pub(crate) scanout: bool,
}

impl EncodeSpec<'_> {
    /// Whether the frame's [`Correction`] applies to the target: the frame's own, where its
    /// encode writes the code values of an SDR signal.
    fn corrects(&self) -> bool {
        self.scanout && self.color.code_values_pass_through()
    }
}

/// Which cursor an encode reads from the cursor tile.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TileRead {
    /// None: the encode reads the scene only.
    None,
    /// The frame's cursor ([`DisplayList::draw_cursor`]), if it draws one in the scene:
    /// the frame's cursor pass composites it in the tile first.
    Frame,
    /// The cursor the tile already holds over this region of the scene (a frame without a
    /// cursor of its own: the tile as an earlier frame left it).
    Held(Rect<i32, Framebuffer>),
}

/// The passes of one frame, in the order they are recorded into its one submission.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FramePlan {
    /// The passes; a pass that would draw nothing is left out.
    pub(crate) passes: Vec<Pass>,
}

/// One pass of a frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pass {
    /// Keeps the GPU busy before the frame's other passes: one draw of the delay pipeline on
    /// the scene, which leaves it as it is.
    Delay(DrawPass),
    /// Draws on the scene.
    Scene(DrawPass),
    /// Processes part of the scene into a capture's backdrop.
    Effect(EffectPass),
    /// Blurs a batch of captures into their backdrops.
    Blur(BlurBatch),
    /// Composites the cursor in the cursor tile.
    Cursor(CursorPass),
    /// Draws the cursor alone in the cursor's cover, for the scanout pass.
    Cover(CursorPass),
    /// Draws the `fill`th UI fill drawn in the frame's order into its target, binding 1
    /// reading `second` (its backdrop, or the transparent image; G6).
    Fill {
        /// The index of the fill in [`DisplayList::fills`].
        fill: usize,
        /// What binding 1 reads.
        second: crate::user_fill::FillSecond,
    },
    /// Encodes the scene into the target of the `target`th [`EncodeSpec`].
    Encode {
        /// The index of the target's spec.
        target: usize,
        /// The pass.
        pass: DrawPass,
    },
    /// Draws the frame's operations on the target of the `target`th [`EncodeSpec`] (the
    /// scanout's) itself, with the pipelines of the target's format, in place of the scene's
    /// passes and the target's encode ([`single_pass`]).
    Direct {
        /// The index of the target's spec.
        target: usize,
        /// The pass.
        pass: DrawPass,
    },
    /// Draws the frame's scanout shapes on the target of the `target`th [`EncodeSpec`]
    /// (the scanout's) after its encode, with the pipelines of the target's format.
    Scanout {
        /// The index of the target's spec.
        target: usize,
        /// The pass.
        pass: DrawPass,
    },
}

/// A render pass of draws, on the scene or the target.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DrawPass {
    /// [`Load::Preserve`] or [`Load::Discard`]; [`Load::Clear`] for an offscreen pass.
    pub(crate) load: Load,
    /// The render area: the bounding box of the draws' scissors.
    pub(crate) area: Rect<i32, Framebuffer>,
    /// The draws, in order.
    pub(crate) draws: Vec<Draw>,
}

/// An effect pass: `area` of the scene, processed by `effect`, into the backdrop of the
/// frame's capture at index `capture`. The backdrop is an image of the area's size that
/// covers it 1:1 ([`EffectPass::pass`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct EffectPass {
    /// The index of the capture in [`DisplayList::captures`].
    pub(crate) capture: usize,
    /// The captured part of the scene; never empty.
    pub(crate) area: Rect<i32, Framebuffer>,
    /// The effect.
    pub(crate) effect: BackdropEffect,
}

impl EffectPass {
    /// The render pass on the backdrop, an image of the area's size, of a scene of `scene`
    /// size: one draw over the whole backdrop that samples the area of the scene 1:1
    /// (nearest) and writes it processed: `Copy` with the texture pipeline at opacity 1,
    /// `Invert` with the invert pipeline. The draw's coordinates are the backdrop's.
    pub(crate) fn pass(&self, scene: Size<i32, Framebuffer>) -> DrawPass {
        let backdrop = Rect::from_size(self.area.size());
        let (w, h) = (f64::from(scene.w()), f64::from(scene.h()));
        let area = self.area.to_f64();
        let push = QuadPush {
            dst: Ndc::new(self.area.size()).rect(backdrop),
            color: [1.0; 4],
            uv_origin: [(area.left() / w) as f32, (area.top() / h) as f32],
            uv_s: [(area.width() / w) as f32, 0.0],
            uv_t: [0.0, (area.height() / h) as f32],
        };
        let pipeline = match self.effect {
            // A blur capture is blurred by a batch's passes ([`BlurBatch`]), not by an
            // effect pass; as one it would copy.
            BackdropEffect::Copy | BackdropEffect::Blur(_) => PipelineKind::TextureReplace,
            BackdropEffect::Invert => PipelineKind::Invert,
        };
        DrawPass {
            load: Load::Discard,
            area: backdrop,
            draws: vec![Draw::quad(pipeline, backdrop, push, Some(Source::Scene))],
        }
    }
}

/// The cursor pass: a render pass on the cursor tile (or on the cursor's cover), an image of
/// `tile` size whose top-left pixel shows the scene's pixel `origin`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CursorPass {
    /// The size of the tile image ([`CursorTile::size_for`] of the cursor's region).
    pub(crate) tile: Size<i32, Framebuffer>,
    /// The scene's pixel at the tile's top-left pixel: the top-left corner of the cursor's
    /// region.
    pub(crate) origin: Point<i32, Framebuffer>,
    /// The pass, in the tile's coordinates.
    pub(crate) pass: DrawPass,
}

/// One draw of a pass.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Draw {
    /// The pipeline.
    pub(crate) pipeline: PipelineKind,
    /// The scissor; never empty and inside the pass area.
    pub(crate) scissor: Rect<i32, Framebuffer>,
    /// The push constants.
    pub(crate) push: Push,
    /// The sampled image, if the pipeline samples one (binding 0).
    pub(crate) source: Option<Source>,
    /// The second sampled image, if the pipeline samples two (binding 1: a crossfade's new
    /// texture).
    pub(crate) second: Option<Source>,
}

/// The image a draw samples.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// The scene, sampled through a warp with `filter` (a post-processed encode).
    WarpedScene {
        /// The filter.
        filter: GpuFilter,
    },
    /// The texture of the operation at this index of the planned operations (a
    /// crossfade's old texture).
    OpTexture {
        /// The operation's index.
        op: usize,
        /// The filter.
        filter: GpuFilter,
    },
    /// The new texture of the crossfade at this index of the planned operations.
    OpNewTexture {
        /// The operation's index.
        op: usize,
        /// The filter.
        filter: GpuFilter,
    },
    /// The CbCr plane of the YCbCr texture of the operation at this index (binding 1 of
    /// `texture_color.frag`), sampled bilinearly: the chroma samples lie between the luma
    /// samples, where their location puts them.
    OpChroma {
        /// The operation's index.
        op: usize,
    },
    /// The backdrop of the backdrop operation at this index of the planned operations,
    /// sampled 1:1 (nearest).
    Backdrop {
        /// The operation's index.
        op: usize,
    },
    /// The blurred backdrop of the glass or backdrop operation at this index of the planned
    /// operations: the capture's image of its last level, sampled bilinearly.
    BlurredBackdrop {
        /// The operation's index.
        op: usize,
    },
    /// Level `level` of the output's chain of halved images (0: the scene), sampled
    /// bilinearly by a halving.
    BlurLevel {
        /// The level.
        level: u32,
    },
    /// A transparent 1×1 image (binding 1 of a user's shader that reads nothing there).
    Blank,
    /// The scene, sampled 1:1 (nearest; the encode reads it with `texelFetch`).
    Scene,
    /// The cursor tile, read by the encode 1:1 with `texelFetch`.
    CursorTile,
    /// The cursor's cover, drawn 1:1 (nearest) by the scanout pass.
    CursorCover,
    /// The image of the target's 3D LUT, read with `texelFetch` ([`Correction`]).
    Correction,
}

/// The pipelines of the renderer. The scene pipelines draw into the FP16 scene, the
/// encode pipeline into the render target.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PipelineKind {
    /// Writes a color (`quad.vert` + `solid.frag`, replace).
    Clear,
    /// Blends a color (`quad.vert` + `solid.frag`, premultiplied over).
    Solid,
    /// Writes a texture (`quad.vert` + `texture.frag`, replace).
    TextureReplace,
    /// Blends a texture (`quad.vert` + `texture.frag`, premultiplied over).
    TextureOver,
    /// Encodes the scene (`fullscreen.vert` + `encode.frag`, replace).
    Encode,
    /// Encodes the scene into an SDR target through the target's 3D LUT (`fullscreen.vert` +
    /// `encode_corrected.frag`, replace; binding 1 reads the LUT).
    EncodeCorrected,
    /// Writes the scene inverted into a backdrop (`quad.vert` + `invert.frag`, replace).
    Invert,
    /// Keeps the GPU busy and leaves the scene as it is (`fullscreen.vert` + `delay.frag`,
    /// premultiplied over).
    Delay,
    /// Blends a texture over a plane (`plane.vert` + `plane.frag`, premultiplied over).
    Plane,
    /// Blends two textures into a plane (`plane.vert` + `crossfade.frag`, premultiplied
    /// over; binding 1 samples the new texture).
    Crossfade,
    /// Blends a shape by its signed distance (`plane.vert` + `sdf.frag`, premultiplied over).
    Sdf,
    /// Blends a texture over a mesh (`mesh.vert` + `plane.frag`, premultiplied over;
    /// `Geometry::Grid`).
    Mesh,
    /// Writes a decoded and adapted texture (`quad.vert` + `texture_color.frag`, replace;
    /// binding 1 samples a YCbCr texture's CbCr plane).
    TextureColorReplace,
    /// Blends a decoded and adapted texture (`quad.vert` + `texture_color.frag`,
    /// premultiplied over).
    TextureColorOver,
    /// Blends a decoded and adapted texture over a plane (`plane.vert` + `plane_color.frag`,
    /// premultiplied over).
    PlaneColor,
    /// Blends two textures into a plane and adapts the mix (`plane.vert` +
    /// `crossfade_adapt.frag`, premultiplied over; binding 1 samples the new texture).
    CrossfadeAdapt,
    /// Blends an adapted texture over a mesh (`mesh.vert` + `mesh_adapt.frag`,
    /// premultiplied over; `Geometry::Grid`).
    MeshAdapt,
    /// Keeps the GPU busy for a bounded loop, on a target of its own (`fullscreen.vert` +
    /// `hang.frag`, replace): [`crate::hang::BoundedLoop`].
    #[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
    BoundedLoop,
    /// Halves a level of a blur's chain (`quad.vert` + `blur_down.frag`, replace).
    BlurDown,
    /// Blends a blurred backdrop within a shape (`plane.vert` + `glass.frag`, premultiplied
    /// over).
    GlassOver,
    /// Writes a blurred backdrop (`plane.vert` + `glass.frag`, replace).
    GlassReplace,
    /// Blends a blurred backdrop over a mesh where a mask covers it (`mesh.vert` +
    /// `mesh_glass.frag`, premultiplied over; binding 1 samples the mask; `Geometry::Grid`).
    MeshGlass,
    /// Blends a gradient within a shape (`plane.vert` + `gradient.frag`, premultiplied
    /// over).
    GradientFill,
    /// Blends an image within a shape (`plane.vert` + `image_fill.frag`, premultiplied
    /// over).
    ImageFill,
    /// Blends a texture by the direction each pixel is seen in (`quad.vert` + `sky.frag`,
    /// premultiplied over).
    Sky,
    /// Blends a texture over an encoded target in the target's code values (`quad.vert` +
    /// `scanout_texture.frag`, premultiplied over).
    ScanoutTexture,
    /// As `ScanoutTexture`, through an SDR target's 3D LUT (`quad.vert` +
    /// `scanout_texture_corrected.frag`, premultiplied over; binding 1 reads the LUT).
    ScanoutTextureCorrected,
    /// A blending pipeline's shaders with another blend mode's blending.
    Blended {
        /// Whose shaders.
        base: BlendBase,
        /// Which blending.
        pass: BlendPass,
    },
    /// Blends a user's fragment shader over a plane or a mesh (the key's vertex stage and the
    /// checked shader, premultiplied over): the frame's lookup holds the pipeline
    /// (`crate::user_lookup`), not the renderer.
    User(UserDrawKey),
}

/// The push constants of a draw.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Push {
    /// The push constants of the quad pipelines.
    Quad(QuadPush),
    /// The push constants of the encode pipeline that reads the scene.
    Encode(EncodePush),
    /// The push constants of the encode pipeline that reads the cursor tile: the encode,
    /// and the scene's pixel at the tile's top-left pixel.
    EncodeTile {
        /// The encode.
        color: EncodePush,
        /// The scene's pixel at the tile's top-left pixel.
        origin: [i32; 2],
    },
    /// The push constants of the encode pipeline that reads the scene through a warp: the
    /// encode, and the warp (after the origin, which is 0).
    EncodeWarped {
        /// The encode.
        color: EncodePush,
        /// The warp.
        warp: WarpPush,
    },
    /// The push constant block `Delay` of `delay.frag`.
    Delay {
        /// The iterations of the hash chain of each fragment.
        iterations: u32,
    },
    /// The push constant block `Plane` of `plane.frag`.
    Plane(PlanePush),
    /// The push constant block `Plane` of `crossfade.frag`.
    Crossfade(CrossfadePush),
    /// The push constant block `Plane` of `sdf.frag`.
    Sdf(SdfPush),
    /// The push constant block `Mesh` of `mesh.vert`.
    Mesh(MeshPush),
    /// The push constant block `Quad` of `texture_color.frag`: the quad's, and from byte 64
    /// the decode (160 bytes).
    TextureColor {
        /// The quad.
        quad: QuadPush,
        /// The decode and the adaptation.
        decode: DecodePush,
    },
    /// The push constant block `Quad` of `scanout_texture.frag`: the quad's, and from byte 64
    /// the encode's up to its matrix (128 bytes).
    ScanoutTexture {
        /// The quad.
        quad: QuadPush,
        /// The target's encode.
        color: EncodePush,
    },
    /// The push constant block `Plane` of `plane_color.frag`: the plane's, and from byte 160
    /// the decode (256 bytes).
    PlaneColor {
        /// The plane.
        plane: PlanePush,
        /// The decode and the adaptation.
        decode: DecodePush,
    },
    /// The push constant block `Plane` of `crossfade_adapt.frag`: the crossfade's, and from
    /// byte 192 the adaptation (208 bytes).
    CrossfadeAdapt {
        /// The crossfade.
        crossfade: CrossfadePush,
        /// The adaptation.
        adapt: AdaptPush,
    },
    /// The push constant block `Mesh` of `mesh_adapt.frag`: `mesh.vert`'s, and from byte 240
    /// the adaptation (256 bytes).
    MeshAdapt {
        /// The mesh.
        mesh: MeshPush,
        /// The adaptation.
        adapt: AdaptPush,
    },
    /// The push constant block `Glass` of `glass.frag`.
    Glass(GlassPush),
    /// The push constant block `MeshGlass` of `mesh_glass.frag`: `mesh.vert`'s, and from byte
    /// 240 the blur's (256 bytes).
    MeshGlass(MeshGlassPush),
    /// The push constant block `Paint` of `gradient.frag` and `image_fill.frag`.
    Paint(PaintPush),
    /// The push constant block `Quad` of `sky.frag`.
    Sky(sky::SkyPush),
    /// The push constant block of a user's shader (ABI v1, 256 bytes).
    User(UserPush),
    /// The push constant block of a user's UI fill (ABI v1 of `SHADER_KIND_UI_FILL`, 256
    /// bytes; G6).
    UserFill(crate::user_fill::UserFillPush),
}

/// The prefix of the push constant blocks `Plane` that `plane.vert` reads: the drawn quad.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct PlaneQuad {
    /// Clip `x`, `y`, 0 (but for a piece) and `w` of the drawn quad's corners, in the strip's
    /// order: top-left, top-right, bottom-left, bottom-right.
    pub(crate) corners: [[f32; 4]; 4],
    /// The drawn quad in the plane's units: left, top, right, bottom. A quad that is no
    /// rectangle there (a piece: [`PlaneQuad::of_piece`]) has `y` of its first corner, `x` of
    /// the second and the third, and `y` of the fourth off by its corner's third component.
    pub(crate) drawn: [f32; 4],
}

/// The push constant block `Plane` of `plane.frag` (152 bytes).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct PlanePush {
    /// The drawn quad.
    pub(crate) quad: PlaneQuad,
    /// The plane in its units: left, top, right, bottom.
    pub(crate) plane: [f32; 4],
    /// Its corner radii (fitted): top-left, top-right, bottom-right, bottom-left.
    pub(crate) radii: [f32; 4],
    /// Multiplies the texture.
    pub(crate) tint: [f32; 4],
    /// The texture's normalized coordinates at the plane's top-left corner, and their
    /// change across its width and down its height.
    pub(crate) uv: [[f32; 2]; 3],
}

/// The push constant block `Plane` of `crossfade.frag` (180 bytes): the old texture's, then
/// the new texture's coordinates and the mix.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct CrossfadePush {
    /// The plane and the old texture's coordinates.
    pub(crate) plane: PlanePush,
    /// The new texture's coordinates.
    pub(crate) uv2: [[f32; 2]; 3],
    /// How far from the old to the new texture, in [0, 1].
    pub(crate) t: f32,
}

/// The push constant block `Plane` of `sdf.frag` (192 bytes).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SdfPush {
    /// The drawn quad: the shape's bounds.
    pub(crate) quad: PlaneQuad,
    /// The premultiplied color.
    pub(crate) color: [f32; 4],
    /// The shape's rectangle, or a segment's ends.
    pub(crate) rect: [f32; 4],
    /// The rectangle's corner radii (fitted).
    pub(crate) radii: [f32; 4],
    /// A shadow's cut-out and its radii (fitted).
    pub(crate) cut_rect: [f32; 4],
    /// The cut-out's radii.
    pub(crate) cut_radii: [f32; 4],
    /// A border's or segment's width.
    pub(crate) width: f32,
    /// A shadow's standard deviation (at least [`SdfShape::MIN_SIGMA`]).
    pub(crate) sigma: f32,
    /// The kind of shape: [`SdfPush::FILL`], [`SdfPush::BORDER`], [`SdfPush::SHADOW`] or
    /// [`SdfPush::SEGMENT`].
    pub(crate) kind: u32,
    /// 1 if a shadow has a cut-out.
    pub(crate) cut: u32,
    /// Where in its units the shape is drawn at all: left, top, right, bottom; none (an
    /// empty one, left past right: [`SdfPush::NO_CLIP`]) for anywhere.
    pub(crate) clip: [f32; 4],
}

/// The push constant block `Quad` of `quad.vert`, `solid.frag` and `texture.frag`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct QuadPush {
    /// Left, top, right, bottom in normalized device coordinates of the target.
    pub(crate) dst: [f32; 4],
    /// The premultiplied color, or for textures the opacity in every channel.
    pub(crate) color: [f32; 4],
    /// Normalized texture coordinates at the top-left corner of `dst`.
    pub(crate) uv_origin: [f32; 2],
    /// Their change across the width of `dst`.
    pub(crate) uv_s: [f32; 2],
    /// Their change across the height of `dst`.
    pub(crate) uv_t: [f32; 2],
}

/// The warp of a post-processed encode, in the block `Encode` of `encode.frag` after the
/// origin: its kind, then `a` (a zoom's factor, a lens's radius), its center, and `b` (a
/// lens's zoom).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct WarpPush {
    /// [`WarpPush::ZOOM`] or [`WarpPush::FISHEYE`].
    pub(crate) kind: u32,
    pub(crate) center: [f32; 2],
    pub(crate) a: f32,
    pub(crate) b: f32,
}

impl WarpPush {
    /// A zoom about the center by `a`.
    pub(crate) const ZOOM: u32 = 1;
    /// A fisheye lens of radius `a` and zoom `b` at the center.
    pub(crate) const FISHEYE: u32 = 2;

    /// The push constants of `warp`.
    fn new(warp: &Warp) -> Self {
        let (kind, center, a, b) = match *warp {
            Warp::Zoom { center, factor, .. } => (Self::ZOOM, center, factor, 0.0),
            Warp::Fisheye {
                center,
                radius,
                zoom,
            } => (Self::FISHEYE, center, radius, zoom),
        };
        Self {
            kind,
            center: [center.x() as f32, center.y() as f32],
            a: a as f32,
            b: b as f32,
        }
    }
}

/// The push constants of the encode (the block `Encode` of `encode.frag`): the output's
/// encode plan ([`koke_color::EncodePlan`]) and the target's alpha.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum EncodePush {
    /// M1a's encode: NaN to 0, clamped to [0, 1].
    Sdr {
        max_code: u32,
        /// 1 for targets whose alpha is ignored (X formats), which get alpha 1; 0 otherwise.
        opaque: f32,
    },
    /// The PQ encode: BT.709 to the output primaries, scaled, PQ.
    Pq {
        max_code: u32,
        /// The rows of the matrix from linear BT.709 to the output primaries; the fourth
        /// component of each row is 0.
        matrix: [[f32; 4]; 3],
        /// Reference white / 10000 cd/m².
        scale: f32,
        /// As in `Sdr`.
        opaque: f32,
    },
    /// The tone-mapped capture of an HDR output (koke-color's `OutputColor::SdrToneMapped`,
    /// ADR-029 decision 25): the whole output adapted as one opaque window by the curve
    /// toward SDR white and the gamut map into BT.709 (`tonemap.glsl`), then M1a's encode;
    /// or the gamut-mapped capture of a wide-gamut SDR window's layer (koke-color's
    /// `EncodePlan::sdr_gamut_mapped`, J-3043), by the clamp at SDR white instead of the
    /// curve. Its word that selects the encode is [`EncodePush::TONE_MAPPED`], and the
    /// adaptation's block takes the place of the matrix's first row (byte 16).
    SdrToneMapped {
        /// The adaptation.
        adapt: AdaptPush,
        /// As in `Sdr`.
        opaque: f32,
    },
}

impl EncodePush {
    /// The word of the block `Encode` that selects M1a's encode.
    pub(crate) const SDR: u32 = 0;
    /// The word that selects the PQ encode.
    pub(crate) const PQ: u32 = 1;
    /// The word that selects the tone-mapped capture's encode.
    pub(crate) const TONE_MAPPED: u32 = 2;

    /// The push constants of `color` into a target that is `opaque` (an X format) or not.
    ///
    /// Fails with [`ContractError::OutOfBounds`] for a PQ encode whose scale (reference
    /// white / 10000 cd/m²) overflows f32: the shader's 0 × ∞ would make black NaN, where
    /// [`EncodePlan::apply`] encodes PQ(0). A scale that rounds to 0 in f32 is kept: the
    /// CPU's encode of so small a scale and PQ(0) are the same 10-bit code.
    pub(crate) fn new(color: &EncodePlan, opaque: bool) -> Result<Self, ContractError> {
        let opaque = if opaque { 1.0 } else { 0.0 };
        if let Some(adapt) = color.sdr_adaptation() {
            return Ok(Self::SdrToneMapped {
                adapt: AdaptPush::new(Some(&adapt)),
                opaque,
            });
        }
        let Some(pq) = color.pq() else {
            return Ok(Self::Sdr {
                opaque,
                max_code: 0,
            });
        };
        let scale = pq.scale as f32;
        if !scale.is_finite() {
            return Err(ContractError::OutOfBounds {
                what: "the PQ encode's scale (reference white / 10000 cd/m² as f32)",
            });
        }
        Ok(Self::Pq {
            max_code: 0,
            matrix: pq
                .matrix
                .0
                .map(|r| [r[0] as f32, r[1] as f32, r[2] as f32, 0.0]),
            scale,
            opaque,
        })
    }
}

impl PipelineKind {
    /// The color blending.
    pub(crate) fn blend(self) -> Blend {
        match self {
            Self::Clear
            | Self::TextureReplace
            | Self::Encode
            | Self::EncodeCorrected
            | Self::Invert
            | Self::BlurDown
            | Self::GlassReplace => Blend::Replace,
            Self::GlassOver | Self::MeshGlass | Self::GradientFill | Self::ImageFill => {
                Blend::PremultipliedOver
            }
            Self::Blended { pass, .. } => pass.blend(),
            Self::Solid
            | Self::TextureOver
            | Self::ScanoutTexture
            | Self::ScanoutTextureCorrected
            | Self::Delay
            | Self::Plane
            | Self::Crossfade
            | Self::Sdf
            | Self::Mesh
            | Self::TextureColorOver
            | Self::PlaneColor
            | Self::CrossfadeAdapt
            | Self::MeshAdapt
            | Self::Sky => Blend::PremultipliedOver,
            Self::User(_) => UserDrawKey::BLEND,
            Self::TextureColorReplace => Blend::Replace,
            #[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
            Self::BoundedLoop => Blend::Replace,
        }
    }

    /// The geometry.
    pub(crate) fn geometry(self) -> Geometry {
        match self {
            Self::Blended { base, .. } => base.over().geometry(),
            Self::BlurDown
            | Self::GlassOver
            | Self::GlassReplace
            | Self::GradientFill
            | Self::ImageFill => Geometry::Quad,
            Self::Encode | Self::EncodeCorrected | Self::Delay => Geometry::FullscreenTriangle,
            #[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
            Self::BoundedLoop => Geometry::FullscreenTriangle,
            Self::Clear
            | Self::Solid
            | Self::TextureReplace
            | Self::TextureOver
            | Self::ScanoutTexture
            | Self::ScanoutTextureCorrected
            | Self::Invert
            | Self::Plane
            | Self::Crossfade
            | Self::Sdf
            | Self::TextureColorReplace
            | Self::TextureColorOver
            | Self::PlaneColor
            | Self::CrossfadeAdapt
            | Self::Sky => Geometry::Quad,
            Self::Mesh | Self::MeshAdapt | Self::MeshGlass => Geometry::Grid {
                cols: crate::ops::MESH_CELLS,
                rows: crate::ops::MESH_CELLS,
            },
            Self::User(key) => key.geometry(),
        }
    }

    /// The SPIR-V words of the vertex stage.
    pub(crate) fn vertex_spirv(self) -> &'static [u32] {
        match self {
            Self::Blended { base, .. } => base.over().vertex_spirv(),
            Self::BlurDown => &committed::QUAD_VERT,
            Self::GlassOver | Self::GlassReplace | Self::GradientFill | Self::ImageFill => {
                &committed::PLANE_VERT
            }
            Self::Encode | Self::EncodeCorrected | Self::Delay => &committed::FULLSCREEN_VERT,
            #[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
            Self::BoundedLoop => &committed::FULLSCREEN_VERT,
            Self::Clear
            | Self::Solid
            | Self::TextureReplace
            | Self::TextureOver
            | Self::ScanoutTexture
            | Self::ScanoutTextureCorrected
            | Self::Invert
            | Self::TextureColorReplace
            | Self::TextureColorOver
            | Self::Sky => &committed::QUAD_VERT,
            Self::Plane | Self::Crossfade | Self::Sdf | Self::PlaneColor | Self::CrossfadeAdapt => {
                &committed::PLANE_VERT
            }
            Self::Mesh | Self::MeshAdapt | Self::MeshGlass => &committed::MESH_VERT,
            Self::User(key) => key.vertex.spirv(),
        }
    }

    /// The SPIR-V words of the fragment stage.
    pub(crate) fn fragment_spirv(self) -> &'static [u32] {
        match self {
            Self::Blended { base, .. } => base.over().fragment_spirv(),
            Self::BlurDown => &committed::BLUR_DOWN_FRAG,
            Self::GlassOver | Self::GlassReplace => &committed::GLASS_FRAG,
            Self::GradientFill => &committed::GRADIENT_FRAG,
            Self::ImageFill => &committed::IMAGE_FILL_FRAG,
            Self::Clear | Self::Solid => &committed::SOLID_FRAG,
            Self::TextureReplace | Self::TextureOver => &committed::TEXTURE_FRAG,
            Self::ScanoutTexture => &committed::SCANOUT_TEXTURE_FRAG,
            Self::ScanoutTextureCorrected => &committed::SCANOUT_TEXTURE_CORRECTED_FRAG,
            Self::Encode => &committed::ENCODE_FRAG,
            Self::EncodeCorrected => &committed::ENCODE_CORRECTED_FRAG,
            Self::Invert => &committed::INVERT_FRAG,
            Self::Delay => &committed::DELAY_FRAG,
            Self::Plane | Self::Mesh => &committed::PLANE_FRAG,
            Self::Crossfade => &committed::CROSSFADE_FRAG,
            Self::Sdf => &committed::SDF_FRAG,
            Self::TextureColorReplace | Self::TextureColorOver => &committed::TEXTURE_COLOR_FRAG,
            Self::PlaneColor => &committed::PLANE_COLOR_FRAG,
            Self::CrossfadeAdapt => &committed::CROSSFADE_ADAPT_FRAG,
            Self::MeshAdapt => &committed::MESH_ADAPT_FRAG,
            Self::MeshGlass => &committed::MESH_GLASS_FRAG,
            Self::Sky => &committed::SKY_FRAG,
            #[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
            Self::BoundedLoop => &committed::HANG_FRAG,
            Self::User(_) => unreachable!(
                "a user pipeline's fragment stage is its checked shader's (ValidatedSpirv): the \
                 frame's lookup holds its pipeline"
            ),
        }
    }

    /// The vertex and fragment stages, for `GpuDevice::create_pipeline`.
    #[allow(unsafe_code, reason = "ADR-014: vouches for the committed SPIR-V")]
    pub(crate) fn shaders(self) -> (ShaderCode<'static>, ShaderCode<'static>) {
        // SAFETY: the words are committed modules of `shaders/spv`, which
        // `scripts/compile-shaders.sh` validates with `spirv-val --target-env vulkan1.3`;
        // tests/shaders.rs keeps them identical to the compiled sources.
        let vertex = unsafe { ShaderCode::from_validated_words(self.vertex_spirv()) };
        // SAFETY: as above.
        let fragment = unsafe { ShaderCode::from_validated_words(self.fragment_spirv()) };
        (vertex, fragment)
    }
}

/// The committed SPIR-V modules of `shaders/spv`, as words at compile time.
mod committed {
    macro_rules! module {
        ($name:ident, $file:literal) => {
            pub(super) static $name: [u32; include_bytes!($file).len() / 4] =
                words(include_bytes!($file));
        };
    }
    module!(QUAD_VERT, "../shaders/spv/quad.vert.spv");
    module!(FULLSCREEN_VERT, "../shaders/spv/fullscreen.vert.spv");
    module!(SOLID_FRAG, "../shaders/spv/solid.frag.spv");
    module!(TEXTURE_FRAG, "../shaders/spv/texture.frag.spv");
    module!(ENCODE_FRAG, "../shaders/spv/encode.frag.spv");
    module!(
        SCANOUT_TEXTURE_FRAG,
        "../shaders/spv/scanout_texture.frag.spv"
    );
    module!(
        ENCODE_CORRECTED_FRAG,
        "../shaders/spv/encode_corrected.frag.spv"
    );
    module!(
        SCANOUT_TEXTURE_CORRECTED_FRAG,
        "../shaders/spv/scanout_texture_corrected.frag.spv"
    );
    module!(INVERT_FRAG, "../shaders/spv/invert.frag.spv");
    module!(DELAY_FRAG, "../shaders/spv/delay.frag.spv");
    module!(PLANE_VERT, "../shaders/spv/plane.vert.spv");
    module!(PLANE_FRAG, "../shaders/spv/plane.frag.spv");
    module!(CROSSFADE_FRAG, "../shaders/spv/crossfade.frag.spv");
    module!(SDF_FRAG, "../shaders/spv/sdf.frag.spv");
    module!(MESH_VERT, "../shaders/spv/mesh.vert.spv");
    module!(TEXTURE_COLOR_FRAG, "../shaders/spv/texture_color.frag.spv");
    module!(PLANE_COLOR_FRAG, "../shaders/spv/plane_color.frag.spv");
    module!(
        CROSSFADE_ADAPT_FRAG,
        "../shaders/spv/crossfade_adapt.frag.spv"
    );
    module!(MESH_ADAPT_FRAG, "../shaders/spv/mesh_adapt.frag.spv");
    module!(BLUR_DOWN_FRAG, "../shaders/spv/blur_down.frag.spv");
    module!(GLASS_FRAG, "../shaders/spv/glass.frag.spv");
    module!(MESH_GLASS_FRAG, "../shaders/spv/mesh_glass.frag.spv");
    module!(GRADIENT_FRAG, "../shaders/spv/gradient.frag.spv");
    module!(IMAGE_FILL_FRAG, "../shaders/spv/image_fill.frag.spv");
    module!(SKY_FRAG, "../shaders/spv/sky.frag.spv");
    #[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
    module!(HANG_FRAG, "../shaders/spv/hang.frag.spv");

    /// The little-endian words of a module (as glslc writes them).
    const fn words<const N: usize>(bytes: &[u8]) -> [u32; N] {
        assert!(bytes.len() == N * 4, "SPIR-V is a whole number of words");
        let mut words = [0u32; N];
        let mut i = 0;
        while i < N {
            let b = [
                bytes[4 * i],
                bytes[4 * i + 1],
                bytes[4 * i + 2],
                bytes[4 * i + 3],
            ];
            words[i] = u32::from_le_bytes(b);
            i += 1;
        }
        words
    }
}

/// Stack-allocated push constant bytes (at most Vulkan's 256-byte push constant range),
/// avoiding per-draw heap allocations during frame recording.
#[derive(Copy, Clone, Debug)]
pub(crate) struct PushBytes {
    buf: [u8; Self::MAX],
    len: usize,
}

impl PushBytes {
    /// Maximum size of a push constant block.
    pub(crate) const MAX: usize = 256;

    pub(crate) const fn new() -> Self {
        Self {
            buf: [0; Self::MAX],
            len: 0,
        }
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }

    pub(crate) fn push_bytes(&mut self, src: &[u8]) {
        let end = self.len + src.len();
        debug_assert!(end <= Self::MAX, "push constant block exceeds 256 bytes");
        self.buf[self.len..end].copy_from_slice(src);
        self.len = end;
    }

    pub(crate) fn push_f32(&mut self, v: f32) {
        self.push_bytes(&v.to_ne_bytes());
    }

    #[inline]
    pub(crate) fn push_f32s(&mut self, values: &[f32]) {
        let end = self.len + values.len() * 4;
        debug_assert!(end <= Self::MAX, "push constant block exceeds 256 bytes");
        for (dst, &v) in self.buf[self.len..end]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(values)
        {
            *dst = v.to_ne_bytes();
        }
        self.len = end;
    }

    #[inline]
    pub(crate) fn write_u32_words<const N: usize>(&mut self, words: [u32; N]) {
        let end = self.len + N * 4;
        debug_assert!(end <= Self::MAX, "push constant block exceeds 256 bytes");
        for (dst, word) in self.buf[self.len..end]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(words)
        {
            *dst = word.to_ne_bytes();
        }
        self.len = end;
    }

    pub(crate) fn push_u32(&mut self, v: u32) {
        self.push_bytes(&v.to_ne_bytes());
    }

    pub(crate) fn push_i32(&mut self, v: i32) {
        self.push_bytes(&v.to_ne_bytes());
    }

    pub(crate) fn pad_to(&mut self, offset: usize) {
        debug_assert!(
            self.len <= offset && offset <= Self::MAX,
            "the block starts past the bytes before it"
        );
        self.buf[self.len..offset].fill(0);
        self.len = offset;
    }

    /// Byte 56 of TextureColor occupies padding before the decode matrix.
    pub(crate) fn limit_picture_rows(&mut self, rows: u32) {
        debug_assert_eq!(self.len, 160);
        self.buf[56..60].copy_from_slice(&rows.to_ne_bytes());
    }

    pub(crate) fn truncate(&mut self, len: usize) {
        if len < self.len {
            self.len = len;
        }
    }
}

impl std::ops::Deref for PushBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

impl AsRef<[u8]> for PushBytes {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl PartialEq for PushBytes {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for PushBytes {}

impl PartialEq<[u8]> for PushBytes {
    fn eq(&self, other: &[u8]) -> bool {
        &**self == other
    }
}

impl<const N: usize> PartialEq<[u8; N]> for PushBytes {
    fn eq(&self, other: &[u8; N]) -> bool {
        &**self == other.as_slice()
    }
}

impl PartialEq<Vec<u8>> for PushBytes {
    fn eq(&self, other: &Vec<u8>) -> bool {
        &**self == other.as_slice()
    }
}

impl Push {
    /// The bytes to push, in native byte order, in the layout of the shaders' blocks. The
    /// encode's block is `opaque`, a word that selects the encode ([`EncodePush::SDR`],
    /// [`EncodePush::PQ`] or [`EncodePush::TONE_MAPPED`]), the scale, the dithering maximum (zero for none), the
    /// three matrix rows (the tone map's adaptation in the first), then the origin at byte
    /// [`ENCODE_ORIGIN_OFFSET`]; undithered SDR pushes only `opaque` and the word, and the encode of the
    /// scene no origin (koke-gpu pushes zeros past the bytes given). The color variants push
    /// their block, then the decode's or the adaptation's at its byte (`plan::color`).
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> PushBytes {
        let mut out = PushBytes::new();
        self.write_into(&mut out);
        out
    }

    /// Writes the push constant bytes into `out`, starting at `out`'s current length.
    /// Callers reusing `out` should call `out.clear()` first.
    pub(crate) fn write_into(&self, out: &mut PushBytes) {
        match self {
            Push::Quad(q) => q.write_to(out),
            Push::Encode(color) => color.write_to(out),
            Push::EncodeTile { color, origin } => {
                color.write_to(out);
                out.pad_to(ENCODE_ORIGIN_OFFSET);
                out.push_i32(origin[0]);
                out.push_i32(origin[1]);
            }
            Push::EncodeWarped { color, warp } => {
                color.write_to(out);
                out.pad_to(ENCODE_ORIGIN_OFFSET + 8);
                out.push_u32(warp.kind);
                out.push_f32(warp.a);
                out.push_f32s(&warp.center);
                out.push_f32(warp.b);
            }
            Push::Delay { iterations } => out.push_u32(*iterations),
            Push::Plane(p) => p.write_to(out),
            Push::Crossfade(c) => c.write_to(out),
            Push::Sdf(p) => {
                let q = &p.quad;
                out.write_u32_words([
                    q.corners[0][0].to_bits(),
                    q.corners[0][1].to_bits(),
                    q.corners[0][2].to_bits(),
                    q.corners[0][3].to_bits(),
                    q.corners[1][0].to_bits(),
                    q.corners[1][1].to_bits(),
                    q.corners[1][2].to_bits(),
                    q.corners[1][3].to_bits(),
                    q.corners[2][0].to_bits(),
                    q.corners[2][1].to_bits(),
                    q.corners[2][2].to_bits(),
                    q.corners[2][3].to_bits(),
                    q.corners[3][0].to_bits(),
                    q.corners[3][1].to_bits(),
                    q.corners[3][2].to_bits(),
                    q.corners[3][3].to_bits(),
                    q.drawn[0].to_bits(),
                    q.drawn[1].to_bits(),
                    q.drawn[2].to_bits(),
                    q.drawn[3].to_bits(),
                    p.color[0].to_bits(),
                    p.color[1].to_bits(),
                    p.color[2].to_bits(),
                    p.color[3].to_bits(),
                    p.rect[0].to_bits(),
                    p.rect[1].to_bits(),
                    p.rect[2].to_bits(),
                    p.rect[3].to_bits(),
                    p.radii[0].to_bits(),
                    p.radii[1].to_bits(),
                    p.radii[2].to_bits(),
                    p.radii[3].to_bits(),
                    p.cut_rect[0].to_bits(),
                    p.cut_rect[1].to_bits(),
                    p.cut_rect[2].to_bits(),
                    p.cut_rect[3].to_bits(),
                    p.cut_radii[0].to_bits(),
                    p.cut_radii[1].to_bits(),
                    p.cut_radii[2].to_bits(),
                    p.cut_radii[3].to_bits(),
                    p.width.to_bits(),
                    p.sigma.to_bits(),
                    p.kind,
                    p.cut,
                    p.clip[0].to_bits(),
                    p.clip[1].to_bits(),
                    p.clip[2].to_bits(),
                    p.clip[3].to_bits(),
                ]);
            }
            Push::Mesh(p) => p.write_to(out),
            Push::TextureColor { quad, decode } => {
                quad.write_to(out);
                out.pad_to(64);
                out.push_bytes(&decode.bytes());
            }
            Push::ScanoutTexture { quad, color } => {
                quad.write_to(out);
                out.pad_to(64);
                color.write_to(out);
            }
            Push::PlaneColor { plane, decode } => {
                plane.write_to(out);
                out.pad_to(160);
                out.push_bytes(&decode.bytes());
            }
            Push::CrossfadeAdapt { crossfade, adapt } => {
                crossfade.write_to(out);
                out.pad_to(192);
                out.push_bytes(&adapt.bytes());
            }
            Push::MeshAdapt { mesh, adapt } => {
                mesh.write_to(out);
                out.pad_to(240);
                out.push_bytes(&adapt.bytes());
            }
            Push::MeshGlass(p) => p.write_to(out),
            Push::Glass(_) | Push::Paint(_) => {
                assert!(self.write_aero_to(out), "an Aero block");
            }
            Push::Sky(sky) => sky.write_to(out),
            Push::User(user) => user.write_to(out),
            Push::UserFill(fill) => fill.write_to(out),
        }
    }
}

impl QuadPush {
    /// Writes the block `Quad`: dst and color (vec4), then the three vec2 of the
    /// texture coordinates (56 bytes).
    fn write_to(&self, out: &mut PushBytes) {
        out.write_u32_words([
            self.dst[0].to_bits(),
            self.dst[1].to_bits(),
            self.dst[2].to_bits(),
            self.dst[3].to_bits(),
            self.color[0].to_bits(),
            self.color[1].to_bits(),
            self.color[2].to_bits(),
            self.color[3].to_bits(),
            self.uv_origin[0].to_bits(),
            self.uv_origin[1].to_bits(),
            self.uv_s[0].to_bits(),
            self.uv_s[1].to_bits(),
            self.uv_t[0].to_bits(),
            self.uv_t[1].to_bits(),
        ]);
    }
}

impl CrossfadePush {
    /// Writes the block: the plane's, then the new texture's coordinates (vec2 each)
    /// from byte 152 and the mix at 176 (180 bytes).
    fn write_to(&self, out: &mut PushBytes) {
        self.plane.write_to(out);
        for uv in &self.uv2 {
            out.push_f32s(uv);
        }
        out.push_f32(self.t);
    }
}

impl PlaneQuad {
    /// Writes the block's prefix: four vec4 corners, then the drawn quad (80 bytes).
    pub(super) fn write_to(&self, out: &mut PushBytes) {
        out.write_u32_words([
            self.corners[0][0].to_bits(),
            self.corners[0][1].to_bits(),
            self.corners[0][2].to_bits(),
            self.corners[0][3].to_bits(),
            self.corners[1][0].to_bits(),
            self.corners[1][1].to_bits(),
            self.corners[1][2].to_bits(),
            self.corners[1][3].to_bits(),
            self.corners[2][0].to_bits(),
            self.corners[2][1].to_bits(),
            self.corners[2][2].to_bits(),
            self.corners[2][3].to_bits(),
            self.corners[3][0].to_bits(),
            self.corners[3][1].to_bits(),
            self.corners[3][2].to_bits(),
            self.corners[3][3].to_bits(),
            self.drawn[0].to_bits(),
            self.drawn[1].to_bits(),
            self.drawn[2].to_bits(),
            self.drawn[3].to_bits(),
        ]);
    }
}

impl PlanePush {
    /// Writes the block: the quad, the plane, radii and tint (vec4 each), then the
    /// three vec2 of the texture coordinates (std430: 152 bytes).
    pub(super) fn write_to(&self, out: &mut PushBytes) {
        self.quad.write_to(out);
        out.push_f32s(&self.plane);
        out.push_f32s(&self.radii);
        out.push_f32s(&self.tint);
        for uv in &self.uv {
            out.push_f32s(uv);
        }
    }
}

impl SdfPush {
    /// A filled rounded rectangle.
    pub(crate) const FILL: u32 = 0;
    /// The border of a rounded rectangle.
    pub(crate) const BORDER: u32 = 1;
    /// The shadow of a rounded rectangle.
    pub(crate) const SHADOW: u32 = 2;
    /// A line segment.
    pub(crate) const SEGMENT: u32 = 3;

    /// No clip: left past right.
    pub(crate) const NO_CLIP: [f32; 4] = [0.0, 0.0, -1.0, -1.0];

    /// The push constants of `shape` drawn as `quad`, within `clip`.
    fn new(shape: &SdfShape, clip: Option<Rect<f64, Framebuffer>>, quad: PlaneQuad) -> Self {
        let rect4 = |r: &Rect<f64, Framebuffer>| {
            [r.left(), r.top(), r.right(), r.bottom()].map(|v| v as f32)
        };
        let fitted = |r: &RoundedRect| {
            r.radii
                .fitted(r.rect.width(), r.rect.height())
                .0
                .map(|v| v as f32)
        };
        let mut push = SdfPush {
            quad,
            color: shape.color().0,
            rect: [0.0; 4],
            radii: [0.0; 4],
            cut_rect: [0.0; 4],
            cut_radii: [0.0; 4],
            width: 0.0,
            sigma: 0.0,
            kind: Self::FILL,
            cut: 0,
            clip: clip.as_ref().map_or(Self::NO_CLIP, rect4),
        };
        match shape {
            SdfShape::Fill { shape, .. } => {
                push.rect = rect4(&shape.rect);
                push.radii = fitted(shape);
            }
            SdfShape::Border { shape, width, .. } => {
                push.kind = Self::BORDER;
                push.rect = rect4(&shape.rect);
                push.radii = fitted(shape);
                push.width = *width as f32;
            }
            SdfShape::Shadow {
                shape,
                sigma,
                cutout,
                ..
            } => {
                push.kind = Self::SHADOW;
                push.rect = rect4(&shape.rect);
                push.radii = fitted(shape);
                push.sigma = sigma.max(SdfShape::MIN_SIGMA) as f32;
                if let Some(cutout) = cutout {
                    push.cut = 1;
                    push.cut_rect = rect4(&cutout.rect);
                    push.cut_radii = fitted(cutout);
                }
            }
            SdfShape::Segment {
                from, to, width, ..
            } => {
                push.kind = Self::SEGMENT;
                push.rect = [from.x(), from.y(), to.x(), to.y()].map(|v| v as f32);
                push.width = *width as f32;
            }
        }
        push
    }
}

/// The byte offset of `origin` in the block `Encode` of `encode.frag`: after the three
/// matrix rows (std430).
const ENCODE_ORIGIN_OFFSET: usize = 64;

impl EncodePush {
    /// Writes the encode in the block `Encode`, up to the matrix rows.
    fn write_to(&self, out: &mut PushBytes) {
        match self {
            EncodePush::Sdr { opaque, max_code } => {
                out.push_f32(*opaque);
                out.push_u32(Self::SDR);
                if *max_code != 0 {
                    out.push_u32(0);
                    out.push_u32(*max_code);
                }
            }
            EncodePush::SdrToneMapped { adapt, opaque } => {
                out.push_f32(*opaque);
                out.push_u32(Self::TONE_MAPPED);
                out.push_bytes(&[0; 8]);
                out.push_bytes(&adapt.bytes());
            }
            EncodePush::Pq {
                max_code,
                matrix,
                scale,
                opaque,
            } => {
                out.push_f32(*opaque);
                out.push_u32(Self::PQ);
                out.push_f32(*scale);
                out.push_u32(*max_code);
                for row in matrix {
                    out.push_f32s(row);
                }
            }
        }
    }
}

/// Plans a frame that draws `list` on a scene of `scene` size and encodes it into each
/// target of `encodes` (of the same size) as its spec says. `drawable` gives what a backdrop
/// draws in this frame (`None`: nothing), `texture_size` the size of an operation's texture.
/// Consecutive blur captures at one point of the frame are blurred as one batch.
///
/// Fails with [`ContractError::EncodeTarget`] for a PQ encode into a target of fewer than
/// 10 bits per component, and as [`EncodePush::new`] does for a PQ encode whose scale
/// overflows f32, before any pass is planned.
pub(crate) fn plan<T>(
    list: &DisplayList<T>,
    scene: Size<i32, Framebuffer>,
    encodes: &[EncodeSpec<'_>],
    drawable: impl Fn(&BackdropKey) -> Option<Drawable>,
    texture_size: impl Fn(&T) -> Size<i32, Buffer>,
) -> Result<FramePlan, ContractError> {
    let mut colors = Vec::with_capacity(encodes.len());
    for encode in encodes {
        if encode.color.pq().is_some() && encode.format.color_bits() < 10 {
            return Err(ContractError::EncodeTarget);
        }
        let mut color = EncodePush::new(encode.color, encode.opaque)?;
        if encode.scanout && list.blue_noise {
            match &mut color {
                EncodePush::Sdr { max_code, .. } | EncodePush::Pq { max_code, .. } => {
                    *max_code = (1 << encode.format.color_bits()) - 1
                }
                EncodePush::SdrToneMapped { .. } => {}
            }
        }
        colors.push(color);
    }
    let full = Rect::from_size(scene);
    let clip = |r: &Rect<i32, Framebuffer>| r.intersection(&full).filter(|r| !r.is_empty());
    let draws = SceneDraws {
        target: Ndc::new(scene),
        full,
        drawable,
        texture_size: &texture_size,
        opaque: true,
        users: true,
    };

    let mut passes = Vec::new();
    let corner = Rect::from_edges(0, 0, DELAY_AREA, DELAY_AREA).expect("a square");
    if list.delay > 0
        && let Some(scissor) = clip(&corner)
    {
        let draw = Draw {
            pipeline: PipelineKind::Delay,
            scissor,
            push: Push::Delay {
                iterations: list.delay,
            },
            source: None,
            second: None,
        };
        passes.extend(DrawPass::new(Load::Preserve, vec![draw]).map(Pass::Delay));
    }
    // G6: a fill that reads a backdrop is drawn right after the effect pass of its capture;
    // one whose capture has none (it lies outside the scene) reads the transparent image, and
    // is drawn first.
    let fill_after = |fill: &crate::user_fill::LiveFill<T>| {
        let key = fill.backdrop.as_ref()?;
        list.captures.iter().position(|c| {
            &c.key == key && c.blur.is_none() && c.area.as_ref().and_then(clip).is_some()
        })
    };
    for (fill, _) in list
        .fills
        .iter()
        .enumerate()
        .filter(|(_, f)| fill_after(f).is_none())
    {
        passes.push(Pass::Fill {
            fill,
            second: crate::user_fill::FillSecond::Blank,
        });
    }
    let mut first = 0;
    let mut index = 0;
    while index < list.captures.len() {
        let capture = &list.captures[index];
        let Some(area) = capture.area.as_ref().and_then(clip) else {
            index += 1;
            continue;
        };
        let scene_draws = draws.of(&list.ops[first..capture.before], first);
        passes.extend(DrawPass::new(Load::Preserve, scene_draws).map(Pass::Scene));
        first = capture.before;
        if capture.blur.is_some() {
            let batch: Vec<usize> = (index..list.captures.len())
                .take_while(|&c| {
                    let other = &list.captures[c];
                    other.before == capture.before && other.blur.is_some()
                })
                .collect();
            index += batch.len();
            passes.push(Pass::Blur(BlurBatch::new(&list.captures, &batch, scene)));
        } else {
            passes.push(Pass::Effect(EffectPass {
                capture: index,
                area,
                effect: capture.effect,
            }));
            for (fill, _) in list
                .fills
                .iter()
                .enumerate()
                .filter(|(_, f)| fill_after(f) == Some(index))
            {
                passes.push(Pass::Fill {
                    fill,
                    second: crate::user_fill::FillSecond::Backdrop,
                });
            }
            index += 1;
        }
    }
    let scene_draws = draws.of(&list.ops[first..], first);
    passes.extend(DrawPass::new(Load::Preserve, scene_draws).map(Pass::Scene));

    let frame_cursor = list
        .cursor
        .as_ref()
        .and_then(|c| Some((c.region.as_ref().and_then(clip)?, c)));
    let mut cursor_pass_needed = false;
    let mut cover_pass = None;
    let mut encode_passes = Vec::with_capacity(encodes.len());
    for (target, (encode, color)) in encodes.iter().zip(colors).enumerate() {
        // A warped encode reads the whole scene: any change may show anywhere.
        let (load, rects): (Load, Vec<_>) = match (encode.damage, encode.warp) {
            (EncodeDamage::Full, _) | (_, Some(_)) => {
                (Load::Discard, clip(&full).into_iter().collect())
            }
            (EncodeDamage::Partial(rects), None) => {
                let mut clipped = Vec::with_capacity(rects.len());
                clipped.extend(rects.iter().filter_map(clip));
                (Load::Preserve, clipped)
            }
        };
        let (push, source) = match &encode.warp {
            None => (Push::Encode(color), Source::Scene),
            Some(warp) => (
                Push::EncodeWarped {
                    color,
                    warp: WarpPush::new(warp),
                },
                Source::WarpedScene {
                    filter: gpu_filter(warp.filter()),
                },
            ),
        };
        let correction = list.correction.as_ref().filter(|_| encode.corrects());
        let (pipeline, second) = match correction {
            None => (PipelineKind::Encode, None),
            Some(_) => (PipelineKind::EncodeCorrected, Some(Source::Correction)),
        };
        let tile = match encode.cursor {
            TileRead::None => None,
            TileRead::Frame => frame_cursor.map(|(region, _)| region),
            TileRead::Held(region) => clip(&region),
        };
        let cover = frame_cursor
            .filter(|_| encode.scanout && encode.cursor == TileRead::Frame)
            .and_then(|(region, cursor)| Cover::new(cursor, region, &list.scanout, &rects));
        let mut encode_draws: Vec<Draw> =
            Vec::with_capacity(rects.len() * if tile.is_some() { 2 } else { 1 });
        encode_draws.extend(rects.iter().map(|&scissor| Draw {
            pipeline,
            scissor,
            push,
            source: Some(source),
            second,
        }));
        if let Some(region) = tile {
            let push = Push::EncodeTile {
                color,
                origin: [region.left(), region.top()],
            };
            let mut tile_rects: Vec<_> = damage_scissors(&rects, region, full).collect();
            cursor_pass_needed |= encode.cursor == TileRead::Frame && !tile_rects.is_empty();
            if let Some(cover) = &cover {
                tile_rects = tile_rects
                    .into_iter()
                    .flat_map(|r| cover.outside(r))
                    .collect();
                cover_pass = Some(cover.pass(&texture_size));
            }
            encode_draws.extend(tile_rects.into_iter().map(|scissor| Draw {
                pipeline,
                scissor,
                push,
                source: Some(Source::CursorTile),
                second,
            }));
        }
        encode_passes
            .extend(DrawPass::new(load, encode_draws).map(|pass| Pass::Encode { target, pass }));
        if encode.scanout {
            let encoding = ScanoutEncoding {
                color: encode.color,
                lut: correction.map(|correction| &*correction.lut),
            };
            encode_passes.extend(
                scanout_pass(
                    &list.scanout,
                    cover.as_ref(),
                    &encoding,
                    &rects,
                    scene,
                    &texture_size,
                )?
                .map(|pass| Pass::Scanout { target, pass }),
            );
        }
    }
    if cursor_pass_needed && let Some((region, cursor)) = frame_cursor {
        let pass = cursor_pass(region, &cursor.ops, scene, &texture_size);
        passes.push(Pass::Cursor(pass));
    }
    passes.extend(cover_pass.map(Pass::Cover));
    passes.extend(encode_passes);
    Ok(FramePlan { passes })
}

/// What the encode of the frame's own target makes of a color.
struct ScanoutEncoding<'e> {
    /// The output's encode.
    color: &'e EncodePlan,
    /// The LUT its code values go through, if any.
    lut: Option<&'e Lut3>,
}

impl ScanoutEncoding<'_> {
    /// The target's code values of the blend-space color `rgb`.
    fn apply(&self, rgb: [f64; 3]) -> [f64; 3] {
        let codes = self.color.apply(rgb);
        self.lut.map_or(codes, |lut| lut.apply(codes))
    }

    /// What draws a texture's blend-space colors over `quad` in the target's code values, and
    /// the second source it reads.
    fn texture(
        &self,
        quad: QuadPush,
    ) -> Result<(PipelineKind, Push, Option<Source>), ContractError> {
        Ok(match self.lut {
            None => {
                let color = EncodePush::new(self.color, false)?;
                let push = Push::ScanoutTexture { quad, color };
                (PipelineKind::ScanoutTexture, push, None)
            }
            Some(_) => (
                PipelineKind::ScanoutTextureCorrected,
                Push::Quad(quad),
                Some(Source::Correction),
            ),
        })
    }
}

/// The scanout pass of a scene of `scene` size whose encode with `encoding` wrote `encoded`:
/// `ops` (the frame's scanout operations) in order within their damage and `encoded`, their
/// colors as `encoding` makes them (the target's code values, which the pass writes as they are): a
/// shape's here, a texture's by its shader; `None` if they draw nothing there. An operation
/// blends over each pixel once however the rectangles overlap (CP-M6-4 H2-2): its scissors
/// are made [`disjoint`]. The index of a [`Source::OpTexture`] is the operation's in `ops`.
/// The cursor is drawn from its `cover`, if it has one, after the operations it lies over.
fn scanout_pass<T>(
    ops: &[ScanoutOp<T>],
    cover: Option<&Cover<'_, T>>,
    encoding: &ScanoutEncoding<'_>,
    encoded: &[Rect<i32, Framebuffer>],
    scene: Size<i32, Framebuffer>,
    texture_size: impl Fn(&T) -> Size<i32, Buffer>,
) -> Result<Option<DrawPass>, ContractError> {
    let within = |damage: &[Rect<i32, Framebuffer>]| {
        disjoint(
            (damage.iter()).flat_map(|d| encoded.iter().filter_map(move |e| d.intersection(e))),
        )
    };
    let full = Rect::from_size(scene);
    let shapes = SceneDraws {
        target: Ndc::new(scene),
        full,
        drawable: |_: &BackdropKey| None,
        texture_size: |_: &()| Size::new(1, 1).expect("a size"),
        opaque: true,
        users: false,
    };
    let covering = (cover.map(|cover| cover.draws(&shapes.target, encoding))).transpose()?;
    let cover_after = |drawn: usize| {
        (cover.zip(covering.as_deref()).into_iter())
            .filter(move |(cover, _)| cover.over() == drawn)
            .flat_map(|(_, draws)| draws.iter().cloned())
    };
    let mut draws = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        draws.extend(cover_after(index));
        match op {
            ScanoutOp::Shape {
                shape,
                map,
                clip,
                damage,
            } => {
                let shape: DrawOp<()> = DrawOp::Sdf {
                    shape: encoded_shape(shape, encoding),
                    map: *map,
                    clip: *clip,
                    damage: within(damage),
                };
                shapes.op(index, &shape, &mut draws);
            }
            ScanoutOp::Texture {
                tex,
                dst,
                uv_transform,
                tint,
                damage,
            } => {
                let size = texture_size(tex);
                let whole = TextureDraw {
                    src: Rect::from_size(size).to_f64(),
                    dst: *dst,
                    uv_transform: *uv_transform,
                    y_invert: false,
                    added_rows: 0,
                    alpha: 1.0,
                    filter: Filter::Nearest,
                    color: TextureColor::BLEND_SPACE,
                };
                let Some(uv) = TextureMap::new(&whole, size) else {
                    continue;
                };
                let (pipeline, push, second) = encoding.texture(QuadPush {
                    dst: shapes.target.rect(*dst),
                    color: tint.0,
                    uv_origin: uv.origin,
                    uv_s: uv.s,
                    uv_t: uv.t,
                })?;
                draws.extend(
                    damage_scissors(&within(damage), *dst, full).map(|scissor| Draw {
                        pipeline,
                        scissor,
                        push,
                        source: Some(Source::OpTexture {
                            op: index,
                            filter: GpuFilter::Nearest,
                        }),
                        second,
                    }),
                );
            }
        }
    }
    draws.extend(cover_after(ops.len()));
    Ok(DrawPass::new(Load::Preserve, draws))
}

/// `shape` with its color in the code values `encoding` makes of it: the straight color
/// encoded, premultiplied by its α again (a light, α = 0, becomes transparent black).
fn encoded_shape(shape: &SdfShape, encoding: &ScanoutEncoding<'_>) -> SdfShape {
    let encode = |c: &Premultiplied| {
        let [r, g, b, a] = c.0;
        if a <= 0.0 {
            return Premultiplied([0.0; 4]);
        }
        let straight = [r, g, b].map(|v| f64::from(v / a));
        let [r, g, b] = encoding.apply(straight).map(|v| v as f32 * a);
        Premultiplied([r, g, b, a])
    };
    let mut shape = *shape;
    match &mut shape {
        SdfShape::Fill { color, .. }
        | SdfShape::Border { color, .. }
        | SdfShape::Shadow { color, .. }
        | SdfShape::Segment { color, .. } => *color = encode(color),
    }
    shape
}

/// Plans the encode of an offscreen image into each target of `encodes` (ADR-010's M4
/// addendum: a window's capture encoded from its layer), every target of `target` size and
/// its pixel (0, 0) showing the image's texel `from`: one encode pass per target, as
/// [`plan`]'s encode passes, that reads the image 1:1 (the encode's `origin` is `-from`) where
/// the target's spec asks. The target may lie partly or wholly past the image (a share of a
/// window's frame past its layer: judgment-log 144.3): a target pixel whose texel lies
/// outside the image is written transparent (opaque black in an X format, as the encode
/// writes alpha 1). No cursor is encoded. Fails with [`ContractError::OutOfBounds`] if the
/// origin or the target's far edge, so placed, is past the coordinates, and as [`plan`] does
/// for the encode's color.
pub(crate) fn offscreen_encode(
    from: Point<i32, Framebuffer>,
    target: Size<i32, Framebuffer>,
    encodes: &[EncodeSpec<'_>],
) -> Result<FramePlan, ContractError> {
    let placed =
        from.x().checked_add(target.w()).is_some() && from.y().checked_add(target.h()).is_some();
    let (Some(x), Some(y), true) = (from.x().checked_neg(), from.y().checked_neg(), placed) else {
        return Err(ContractError::OutOfBounds {
            what: "the encoded part of an offscreen image",
        });
    };
    let full = Rect::from_size(target);
    let clip = |r: &Rect<i32, Framebuffer>| r.intersection(&full).filter(|r| !r.is_empty());
    let mut passes = Vec::with_capacity(encodes.len());
    for (index, encode) in encodes.iter().enumerate() {
        if encode.color.pq().is_some() && encode.format.color_bits() < 10 {
            return Err(ContractError::EncodeTarget);
        }
        let color = EncodePush::new(encode.color, encode.opaque)?;
        let (load, rects): (Load, Vec<_>) = match encode.damage {
            EncodeDamage::Full => (Load::Discard, clip(&full).into_iter().collect()),
            EncodeDamage::Partial(rects) => {
                (Load::Preserve, rects.iter().filter_map(clip).collect())
            }
        };
        let push = Push::EncodeTile {
            color,
            origin: [x, y],
        };
        let draws = rects
            .into_iter()
            .map(|scissor| Draw {
                pipeline: PipelineKind::Encode,
                scissor,
                push,
                source: Some(Source::Scene),
                second: None,
            })
            .collect();
        passes.extend(DrawPass::new(load, draws).map(|pass| Pass::Encode {
            target: index,
            pass,
        }));
    }
    Ok(FramePlan { passes })
}

/// The pass that draws `ops` (in the image's own coordinates) on the whole offscreen image
/// of `size` (a layer; ADR-003's M4 addendum, 4): cleared to transparent first, then every
/// operation with its own damage, without any output's damage or occlusion. A backdrop
/// operation draws nothing. A user draw draws its shader if `users` (a frame's submission
/// with the frame's lookup; J-7313), binding 1 the transparent image where it reads a
/// backdrop; else its fallback.
pub(crate) fn offscreen_pass<T>(
    ops: &[DrawOp<T>],
    size: Size<i32, Framebuffer>,
    texture_size: impl Fn(&T) -> Size<i32, Buffer>,
    users: bool,
) -> DrawPass {
    let full = Rect::from_size(size);
    let draws = SceneDraws {
        target: Ndc::new(size),
        full,
        drawable: |_: &BackdropKey| None,
        texture_size,
        opaque: false,
        users,
    };
    DrawPass {
        load: Load::Clear([0.0; 4]),
        area: full,
        draws: draws.of(ops, 0),
    }
}

/// The cursor pass of a cursor over `region` (inside a scene of `scene` size) that draws
/// `ops`: one draw that copies the region of the scene 1:1 (nearest) into the tile, then
/// the draws of `ops` within the region, all in the tile's coordinates. A backdrop
/// operation draws nothing.
fn cursor_pass<T>(
    region: Rect<i32, Framebuffer>,
    ops: &[DrawOp<T>],
    scene: Size<i32, Framebuffer>,
    texture_size: impl Fn(&T) -> Size<i32, Buffer>,
) -> CursorPass {
    let tile = CursorTile::size_for(region.size());
    let origin = region.origin();
    let target = Ndc::at(tile, origin);
    let (w, h) = (f64::from(scene.w()), f64::from(scene.h()));
    let area = region.to_f64();
    let copy = QuadPush {
        dst: target.rect(region),
        color: [1.0; 4],
        uv_origin: [(area.left() / w) as f32, (area.top() / h) as f32],
        uv_s: [(area.width() / w) as f32, 0.0],
        uv_t: [0.0, (area.height() / h) as f32],
    };
    let copy = Draw::quad(
        PipelineKind::TextureReplace,
        target.local(region),
        copy,
        Some(Source::Scene),
    );
    let cursor = SceneDraws {
        target,
        full: region,
        drawable: |_: &BackdropKey| None,
        texture_size,
        opaque: true,
        users: false,
    };
    let draws = std::iter::once(copy).chain(cursor.of(ops, 0)).collect();
    CursorPass {
        tile,
        origin,
        pass: DrawPass::new(Load::Discard, draws).expect("the copy is a draw"),
    }
}

/// Turns operations into the draws of a scene pass, or of the cursor pass (whose target, the
/// cursor tile, shows the scene from an origin of its own), or of an offscreen pass.
struct SceneDraws<A, S> {
    target: Ndc,
    full: Rect<i32, Framebuffer>,
    drawable: A,
    texture_size: S,
    /// Whether the target is opaque (the scene and the cursor tile; not a layer): a
    /// multiply's second draw is left out there.
    opaque: bool,
    /// Whether a user draw draws its shader (the scene's passes, and a layer's that a frame
    /// records with its lookup); elsewhere (the cursor's, the scanout's) it draws its
    /// fallback.
    users: bool,
}

impl<A, S> SceneDraws<A, S> {
    /// The draws of `ops`, the operations of the display list from index `first` on.
    fn of<T>(&self, ops: &[DrawOp<T>], first: usize) -> Vec<Draw>
    where
        A: Fn(&BackdropKey) -> Option<Drawable>,
        S: Fn(&T) -> Size<i32, Buffer>,
    {
        // A draw for each damage rectangle, unless a shape's hole splits some.
        let mut draws = Vec::with_capacity(ops.iter().map(|op| op.damage().len()).sum());
        for (index, op) in (first..).zip(ops) {
            self.op(index, op, &mut draws);
        }
        if self.target.origin != Point::new(0, 0) {
            for draw in &mut draws {
                draw.scissor = self.target.local(draw.scissor);
            }
        }
        draws
    }

    /// Adds the draws of `op`, the operation at `index` of the display list.
    fn op<T>(&self, index: usize, op: &DrawOp<T>, draws: &mut Vec<Draw>)
    where
        A: Fn(&BackdropKey) -> Option<Drawable>,
        S: Fn(&T) -> Size<i32, Buffer>,
    {
        let (target, full) = (&self.target, self.full);
        match op {
            DrawOp::Clear { color, at } => {
                let clipped = at
                    .iter()
                    .filter_map(|r| r.intersection(&full).filter(|r| !r.is_empty()));
                for scissor in clipped {
                    let push = QuadPush::solid(target.rect(scissor), color.0);
                    draws.push(Draw::quad(PipelineKind::Clear, scissor, push, None));
                }
            }
            DrawOp::Solid { dst, damage, color } => {
                let push = QuadPush::solid(target.rect(*dst), color.0);
                for scissor in damage_scissors(damage, *dst, full) {
                    draws.push(Draw::quad(PipelineKind::Solid, scissor, push, None));
                }
            }
            DrawOp::Texture {
                tex,
                draw,
                damage,
                blend,
            } => {
                if draw.color.ycbcr().is_none() {
                    self.texture(index, draw, (self.texture_size)(tex), damage, *blend, draws);
                }
            }
            DrawOp::TextureYuv {
                tex,
                draw,
                damage,
                blend,
            } => {
                if draw.color.ycbcr().is_some() {
                    self.texture(index, draw, (self.texture_size)(tex), damage, *blend, draws);
                }
            }
            DrawOp::Backdrop { key, dst, damage } => {
                let Some(Drawable { area, blur }) = (self.drawable)(key) else {
                    return;
                };
                let Some(bounds) = dst.intersection(&area) else {
                    return;
                };
                if let Some((filter, layout)) = blur {
                    let shape = RoundedRect {
                        rect: area.to_f64(),
                        radii: CornerRadii::SQUARE,
                    };
                    let Some((quad, _)) = PlaneQuad::new(&PlanePlace::at(shape.rect), target)
                    else {
                        return;
                    };
                    let push = Push::Glass(GlassPush::new(quad, &shape, None, &filter, &layout));
                    for scissor in damage_scissors(damage, bounds, full) {
                        draws.push(Draw {
                            pipeline: PipelineKind::GlassReplace,
                            scissor,
                            push,
                            source: Some(Source::BlurredBackdrop { op: index }),
                            second: None,
                        });
                    }
                    return;
                }
                let push = QuadPush {
                    dst: target.rect(area),
                    color: [1.0; 4],
                    uv_origin: [0.0, 0.0],
                    uv_s: [1.0, 0.0],
                    uv_t: [0.0, 1.0],
                };
                let source = Source::Backdrop { op: index };
                for scissor in damage_scissors(damage, bounds, full) {
                    draws.push(Draw::quad(
                        PipelineKind::TextureReplace,
                        scissor,
                        push,
                        Some(source),
                    ));
                }
            }
            DrawOp::Plane { tex, draw, damage } => {
                self.plane(index, draw, (self.texture_size)(tex), damage, draws);
            }
            DrawOp::Crossfade {
                old,
                new,
                draw,
                damage,
            } => {
                let (Some(uv), Some(uv2)) = (
                    plane_uv(&draw.old, (self.texture_size)(old)),
                    plane_uv(&draw.new, (self.texture_size)(new)),
                ) else {
                    return;
                };
                let Some((quad, bounds)) = PlaneQuad::new(&draw.place, target) else {
                    return;
                };
                let crossfade = CrossfadePush {
                    plane: PlanePush::new(quad, &draw.place, draw.tint.0, uv),
                    uv2,
                    t: draw.t.clamp(0.0, 1.0),
                };
                let (pipeline, push) = match AdaptPush::new(draw.adapt.as_ref()) {
                    adapt if adapt.flags == 0 => {
                        (PipelineKind::Crossfade, Push::Crossfade(crossfade))
                    }
                    adapt => (
                        PipelineKind::CrossfadeAdapt,
                        Push::CrossfadeAdapt { crossfade, adapt },
                    ),
                };
                let filter = gpu_filter(draw.filter);
                for scissor in damage_scissors(damage, bounds, full) {
                    draws.push(Draw {
                        pipeline,
                        scissor,
                        push,
                        source: Some(Source::OpTexture { op: index, filter }),
                        second: Some(Source::OpNewTexture { op: index, filter }),
                    });
                }
            }
            DrawOp::Sdf {
                shape,
                map,
                clip,
                damage,
            } => {
                if damage.is_empty() {
                    return;
                }
                let Some(area) = shape.bounds() else {
                    return;
                };
                let area = match clip {
                    Some(clip) => match area.intersection(clip) {
                        Some(area) => area,
                        None => return,
                    },
                    None => area,
                };
                let quad_bounds = if *map == Homography::identity() {
                    if area.is_empty() {
                        None
                    } else {
                        (|| {
                            let grown = area.grown(PlaneQuad::MARGIN_PX).ok()?;
                            let bounds = grown.round_out().ok()?;
                            let quad = PlaneQuad {
                                corners: [
                                    target.clip([grown.left(), grown.top(), 1.0]),
                                    target.clip([grown.right(), grown.top(), 1.0]),
                                    target.clip([grown.left(), grown.bottom(), 1.0]),
                                    target.clip([grown.right(), grown.bottom(), 1.0]),
                                ],
                                drawn: [grown.left(), grown.top(), grown.right(), grown.bottom()]
                                    .map(|v| v as f32),
                            };
                            let finite = quad.corners.iter().flatten().all(|v| v.is_finite())
                                && quad.drawn.iter().all(|v| v.is_finite());
                            finite.then_some((quad, bounds))
                        })()
                    }
                } else {
                    let place = PlanePlace {
                        transform: *map,
                        ..PlanePlace::at(area)
                    };
                    PlaneQuad::new(&place, target)
                };
                let Some((quad, bounds)) = quad_bounds else {
                    return;
                };
                let mut scissors = damage_scissors(damage, bounds, full).peekable();
                if scissors.peek().is_none() {
                    return;
                }
                let push = Push::Sdf(SdfPush::new(shape, *clip, quad));
                if let Some(hole) = shape.scene_hole(map).and_then(|h| h.round_in()) {
                    for scissor in
                        scissors.flat_map(|r| outside(r, Some(&hole)).into_iter().flatten())
                    {
                        draws.push(Draw::shape(scissor, push));
                    }
                } else {
                    for scissor in scissors {
                        draws.push(Draw::shape(scissor, push));
                    }
                }
            }
            DrawOp::Mesh { tex, draw, damage } => {
                self.mesh(index, draw, (self.texture_size)(tex), damage, draws);
            }
            DrawOp::User {
                tex,
                second,
                draw,
                damage,
            } => {
                let size = (self.texture_size)(tex);
                match &draw.surface {
                    _ if self.users => self.user(index, draw, size, second, damage, draws),
                    UserSurface::Plane(plane) => self.plane(index, plane, size, damage, draws),
                    UserSurface::Mesh(mesh) => self.mesh(index, mesh, size, damage, draws),
                }
            }
            DrawOp::Glass {
                key,
                shape,
                map,
                clip,
                damage,
            } => {
                if let Some(drawn) = shape_quad(shape, map, clip.as_ref(), target) {
                    self.glass(index, key, (shape, *clip), drawn, damage, draws);
                }
            }
            // One the frame did not resolve (`shaded_mask`) draws nothing.
            DrawOp::ShadedGlass { .. } => {}
            DrawOp::MeshGlass {
                key,
                mask,
                draw,
                damage,
            } => {
                let Some(Drawable {
                    area,
                    blur: Some((filter, layout)),
                }) = (self.drawable)(key)
                else {
                    return;
                };
                let blur = (&filter, &layout, area);
                self.mesh_glass(index, draw, (self.texture_size)(mask), blur, damage, draws);
            }
            DrawOp::Paint {
                shape,
                paint,
                map,
                clip,
                damage,
            } => {
                if let Some(drawn) = shape_quad(shape, map, clip.as_ref(), target) {
                    self.paint(index, (shape, *clip, paint), map, drawn, damage, draws);
                }
            }
            DrawOp::Pieces { op, pieces } => {
                for piece in pieces {
                    if let Some(drawn) = PlaneQuad::of_piece(piece, target) {
                        self.piece(index, op, &piece.map, drawn, draws);
                    }
                }
            }
            DrawOp::Sky { draw, damage, .. } => {
                let Some(push) = sky::SkyPush::new(draw, target) else {
                    return;
                };
                let source = Source::OpTexture {
                    op: index,
                    filter: GpuFilter::Linear,
                };
                for scissor in damage_scissors(damage, draw.dst, full) {
                    draws.push(Draw {
                        pipeline: PipelineKind::Sky,
                        scissor,
                        push: Push::Sky(push),
                        source: Some(source),
                        second: None,
                    });
                }
            }
            DrawOp::Blended { blend, op } => {
                let start = draws.len();
                self.op(index, op, draws);
                match BlendPass::of(*blend, self.opaque) {
                    [] => {}
                    &[pass] => blend_from(draws, start, pass),
                    _ => {
                        let inner = draws.split_off(start);
                        draws.extend(aero::blended(inner, *blend, self.opaque));
                    }
                }
            }
        }
    }
}

/// The parts of `r` outside `hole`, as [`Rect::subtract`] gives them, in place.
fn outside(
    r: Rect<i32, Framebuffer>,
    hole: Option<&Rect<i32, Framebuffer>>,
) -> [Option<Rect<i32, Framebuffer>>; 4] {
    let Some(h) = hole.and_then(|hole| r.intersection(hole).filter(|h| !h.is_empty())) else {
        return [Some(r), None, None, None];
    };
    [
        (r.left(), r.top(), r.right(), h.top()),
        (r.left(), h.bottom(), r.right(), r.bottom()),
        (r.left(), h.top(), h.left(), h.bottom()),
        (h.right(), h.top(), r.right(), h.bottom()),
    ]
    .map(|(l, t, r, b)| Rect::from_edges(l, t, r, b).ok().filter(|r| !r.is_empty()))
}

/// Mixes the draws from `start` on by a mode of one `pass`, in place, as [`aero::blended`]
/// does.
fn blend_from(draws: &mut Vec<Draw>, start: usize, pass: BlendPass) {
    let mut kept = start;
    for at in start..draws.len() {
        if !matches!(draws[at].pipeline, PipelineKind::Blended { .. }) {
            let Some(base) = BlendBase::of(draws[at].pipeline) else {
                continue;
            };
            draws[at].pipeline = PipelineKind::Blended { base, pass };
        }
        draws.swap(kept, at);
        kept += 1;
    }
    draws.truncate(kept);
}

/// The quad that draws a filled rounded rectangle `shape` (in its units, within `clip`) mapped
/// by `map` on `target`, as an SDF fill's, and the pixels it may change.
fn shape_quad(
    shape: &RoundedRect,
    map: &Homography<Framebuffer, Framebuffer>,
    clip: Option<&Rect<f64, Framebuffer>>,
    target: &Ndc,
) -> Option<(PlaneQuad, Rect<i32, Framebuffer>)> {
    let fill = SdfShape::Fill {
        shape: *shape,
        color: crate::ops::Premultiplied([1.0; 4]),
    };
    let area = fill.bounds()?;
    let area = match clip {
        Some(clip) => area.intersection(clip)?,
        None => area,
    };
    let place = PlanePlace {
        transform: *map,
        ..PlanePlace::at(area)
    };
    PlaneQuad::new(&place, target)
}

/// The quad of a draw, and the pixels it may change.
type Drawn = (PlaneQuad, Rect<i32, Framebuffer>);

impl<A, S> SceneDraws<A, S> {
    /// Adds the draws of what `op`, the operation at `index`, shows as `drawn` under `map` in
    /// place of its own ([`DrawOp::Pieces`]).
    fn piece<T>(
        &self,
        index: usize,
        op: &DrawOp<T>,
        map: &Homography<Framebuffer, Framebuffer>,
        drawn: Drawn,
        draws: &mut Vec<Draw>,
    ) where
        A: Fn(&BackdropKey) -> Option<Drawable>,
        S: Fn(&T) -> Size<i32, Buffer>,
    {
        match op {
            DrawOp::Plane { tex, draw, damage } => {
                self.plane_on(index, draw, (self.texture_size)(tex), drawn, damage, draws);
            }
            DrawOp::Sdf {
                shape,
                clip,
                damage,
                ..
            } => {
                let (quad, bounds) = drawn;
                let push = Push::Sdf(SdfPush::new(shape, *clip, quad));
                let scissors = damage_scissors(damage, bounds, self.full);
                draws.extend(scissors.map(|scissor| Draw::shape(scissor, push)));
            }
            DrawOp::Paint {
                shape,
                paint,
                clip,
                damage,
                ..
            } => self.paint(index, (shape, *clip, paint), map, drawn, damage, draws),
            DrawOp::Glass {
                key,
                shape,
                clip,
                damage,
                ..
            } => self.glass(index, key, (shape, *clip), drawn, damage, draws),
            _ => {}
        }
    }

    /// Adds the draws of the blurred backdrop `key`, the operation at `index`'s, in a shape
    /// shown as `drawn`, limited to `damage` and to what was captured.
    fn glass(
        &self,
        index: usize,
        key: &BackdropKey,
        (shape, clip): (&RoundedRect, Option<Rect<f64, Framebuffer>>),
        (quad, bounds): Drawn,
        damage: &[Rect<i32, Framebuffer>],
        draws: &mut Vec<Draw>,
    ) where
        A: Fn(&BackdropKey) -> Option<Drawable>,
    {
        let Some(Drawable {
            area,
            blur: Some((filter, layout)),
        }) = (self.drawable)(key)
        else {
            return;
        };
        let Some(bounds) = bounds.intersection(&area) else {
            return;
        };
        let push = Push::Glass(GlassPush::new(quad, shape, clip, &filter, &layout));
        let scissors = damage_scissors(damage, bounds, self.full);
        draws.extend(scissors.map(|scissor| Draw {
            pipeline: PipelineKind::GlassOver,
            scissor,
            push,
            source: Some(Source::BlurredBackdrop { op: index }),
            second: None,
        }));
    }

    /// Adds the draws of a shape filled by a paint, the operation at `index`, mapped by `map`
    /// and shown as `drawn`, limited to `damage`.
    fn paint<T>(
        &self,
        index: usize,
        (shape, clip, paint): (&RoundedRect, Option<Rect<f64, Framebuffer>>, &Paint<T>),
        map: &Homography<Framebuffer, Framebuffer>,
        (quad, bounds): Drawn,
        damage: &[Rect<i32, Framebuffer>],
        draws: &mut Vec<Draw>,
    ) where
        S: Fn(&T) -> Size<i32, Buffer>,
    {
        let (uv, source, pipeline) = match paint {
            Paint::Gradient(_) => (None, None, PipelineKind::GradientFill),
            Paint::Image { tex, image } => {
                let Some(uv) = plane_uv(&image.sampling, (self.texture_size)(tex)) else {
                    return;
                };
                let source = Source::OpTexture {
                    op: index,
                    filter: gpu_filter(image.filter),
                };
                (Some(uv), Some(source), PipelineKind::ImageFill)
            }
        };
        let push = Push::Paint(PaintPush::new(quad, shape, map, clip, paint, uv));
        for scissor in damage_scissors(damage, bounds, self.full) {
            draws.push(Draw {
                pipeline,
                scissor,
                push,
                source,
                second: None,
            });
        }
    }

    /// Adds the draws of plane `draw` of the texture of `texture` size, the operation at
    /// `index` (a plane, or a user draw's fallback), limited to `damage`.
    fn plane(
        &self,
        index: usize,
        draw: &PlaneDraw,
        size: Size<i32, Buffer>,
        damage: &[Rect<i32, Framebuffer>],
        draws: &mut Vec<Draw>,
    ) {
        if let Some(drawn) = PlaneQuad::new(&draw.place, &self.target) {
            self.plane_on(index, draw, size, drawn, damage, draws);
        }
    }

    /// [`Self::plane`], shown as `drawn`.
    fn plane_on(
        &self,
        index: usize,
        draw: &PlaneDraw,
        size: Size<i32, Buffer>,
        (quad, bounds): Drawn,
        damage: &[Rect<i32, Framebuffer>],
        draws: &mut Vec<Draw>,
    ) {
        if draw.color.ycbcr().is_some() {
            return;
        }
        let Some(uv) = plane_uv(&draw.sampling, size) else {
            return;
        };
        let plane = PlanePush::new(quad, &draw.place, draw.tint.0, uv);
        let (pipeline, push) = if draw.color.is_blend_space() {
            (PipelineKind::Plane, Push::Plane(plane))
        } else {
            let Some(decode) = DecodePush::new(&draw.color, size, draw.sampling.y_invert, 0) else {
                return;
            };
            (PipelineKind::PlaneColor, Push::PlaneColor { plane, decode })
        };
        let source = Source::OpTexture {
            op: index,
            filter: gpu_filter(draw.filter),
        };
        for scissor in damage_scissors(damage, bounds, self.full) {
            draws.push(Draw {
                pipeline,
                scissor,
                push,
                source: Some(source),
                second: None,
            });
        }
    }
}

impl<A, S> SceneDraws<A, S> {
    /// Adds the draws of texture `draw` of `texture` size, the operation at `index` (a
    /// texture or a YCbCr texture), limited to `damage`: M1a's quad for blend-space
    /// samples, else `texture_color.frag`'s, whose binding 1 samples the CbCr plane of a
    /// YCbCr texture (and the texture again otherwise: the stage declares it).
    fn texture(
        &self,
        index: usize,
        draw: &TextureDraw,
        texture: Size<i32, Buffer>,
        damage: &[Rect<i32, Framebuffer>],
        blend: bool,
        draws: &mut Vec<Draw>,
    ) {
        let Some(uv) = TextureMap::new(draw, texture) else {
            return;
        };
        let quad = QuadPush {
            dst: self.target.rect(draw.dst),
            color: [draw.alpha; 4],
            uv_origin: uv.origin,
            uv_s: uv.s,
            uv_t: uv.t,
        };
        let source = Source::OpTexture {
            op: index,
            filter: gpu_filter(draw.filter),
        };
        let (pipeline, push, second) = if draw.color.is_blend_space() {
            let pipeline = if blend {
                PipelineKind::TextureOver
            } else {
                PipelineKind::TextureReplace
            };
            (pipeline, Push::Quad(quad), None)
        } else {
            let Some(decode) =
                DecodePush::new(&draw.color, texture, draw.y_invert, draw.added_rows)
            else {
                return;
            };
            let pipeline = if blend {
                PipelineKind::TextureColorOver
            } else {
                PipelineKind::TextureColorReplace
            };
            let second = if draw.color.ycbcr().is_some() {
                Source::OpChroma { op: index }
            } else {
                source
            };
            (pipeline, Push::TextureColor { quad, decode }, Some(second))
        };
        for scissor in damage_scissors(damage, draw.dst, self.full) {
            draws.push(Draw {
                pipeline,
                scissor,
                push,
                source: Some(source),
                second,
            });
        }
    }
}

/// The GPU's filter of `filter`.
fn gpu_filter(filter: Filter) -> GpuFilter {
    match filter {
        Filter::Nearest => GpuFilter::Nearest,
        Filter::Linear => GpuFilter::Linear,
        Filter::LinearMipmap => GpuFilter::LinearMipmap,
    }
}

/// The normalized texture coordinates of `sampling` on a texture of `texture` size at the
/// plane's top-left corner, and their change across its width and down its height; `None`
/// if the source or the texture is empty.
fn plane_uv(sampling: &Sampling, texture: Size<i32, Buffer>) -> Option<[[f32; 2]; 3]> {
    if sampling.src.is_empty() || texture.is_empty() {
        return None;
    }
    let (w, h) = (f64::from(texture.w()), f64::from(texture.h()));
    let uv = |s: f64, t: f64| {
        let p = sampling.at(s, t);
        let v = p.y() / h;
        [p.x() / w, if sampling.y_invert { 1.0 - v } else { v }]
    };
    let (origin, right, bottom) = (uv(0.0, 0.0), uv(1.0, 0.0), uv(0.0, 1.0));
    Some(
        [
            origin,
            [right[0] - origin[0], right[1] - origin[1]],
            [bottom[0] - origin[0], bottom[1] - origin[1]],
        ]
        .map(|v| v.map(|c| c as f32)),
    )
}

impl PlaneQuad {
    const MARGIN_PX: f64 = crate::ops::PLANE_MARGIN_PX;

    /// The quad that draws `place` on `target`, and the pixels it may change (the bounds of
    /// the projected plane and a pixel around them). `None` if the plane is empty or does
    /// not project (a corner on or behind the near plane, a value not finite, or seen
    /// edge-on), or its bounds lie past `i32`.
    fn new(place: &PlanePlace, target: &Ndc) -> Option<(Self, Rect<i32, Framebuffer>)> {
        let plane = place.plane;
        if plane.is_empty() {
            return None;
        }
        let h = &place.transform;
        if *h == Homography::identity() {
            let bounds = plane.grown(Self::MARGIN_PX).ok()?.round_out().ok()?;
            let drawn = plane.grown(Self::MARGIN_PX).ok().unwrap_or(plane);
            let quad = Self {
                corners: [
                    target.clip([drawn.left(), drawn.top(), 1.0]),
                    target.clip([drawn.right(), drawn.top(), 1.0]),
                    target.clip([drawn.left(), drawn.bottom(), 1.0]),
                    target.clip([drawn.right(), drawn.bottom(), 1.0]),
                ],
                drawn: [drawn.left(), drawn.top(), drawn.right(), drawn.bottom()].map(|v| v as f32),
            };
            let finite = quad.corners.iter().flatten().all(|v| v.is_finite())
                && quad.drawn.iter().all(|v| v.is_finite());
            return finite.then_some((quad, bounds));
        }
        let projected = h.project(plane).ok()?.bounds();
        let bounds = projected.grown(Self::MARGIN_PX).ok()?.round_out().ok()?;
        let drawn = plane
            .grown(Self::margin(h, &plane))
            .ok()
            .filter(|d| h.project(*d).is_ok())
            .unwrap_or(plane);
        // The same map at any scale: scaled to entries of at most 1, the homogeneous corners
        // fit `f32` however large the map's entries (CP-M4-2 K1-3).
        let rows = h.rows();
        let largest = rows.iter().flatten().fold(0.0_f64, |m, v| m.max(v.abs()));
        let scaled = Homography::<Framebuffer, Framebuffer>::from_rows(
            rows.map(|row| row.map(|v| v / largest)),
        );
        let corner = |x: f64, y: f64| target.clip(scaled.homogeneous(Point::new(x, y)));
        let quad = Self {
            corners: [
                corner(drawn.left(), drawn.top()),
                corner(drawn.right(), drawn.top()),
                corner(drawn.left(), drawn.bottom()),
                corner(drawn.right(), drawn.bottom()),
            ],
            drawn: [drawn.left(), drawn.top(), drawn.right(), drawn.bottom()].map(|v| v as f32),
        };
        let finite = quad.corners.iter().flatten().all(|v| v.is_finite())
            && quad.drawn.iter().all(|v| v.is_finite());
        finite.then_some((quad, bounds))
    }

    /// The plane units that [`PlaneQuad::MARGIN_PX`] screen pixels span at most, at the
    /// plane's corners (where a projective map shrinks it the most along its edges): the
    /// reciprocal of the smallest singular value of the map's derivative there. 0 if a
    /// corner's derivative is not finite.
    fn margin(h: &Homography<Framebuffer, Framebuffer>, plane: &Rect<f64, Framebuffer>) -> f64 {
        let corners = [
            (plane.left(), plane.top()),
            (plane.right(), plane.top()),
            (plane.left(), plane.bottom()),
            (plane.right(), plane.bottom()),
        ];
        let mut margin: f64 = 0.0;
        for (x, y) in corners {
            let Ok([[a, b], [c, d]]) = h.jacobian(Point::new(x, y)) else {
                return 0.0;
            };
            let f = a * a + b * b + c * c + d * d;
            let det = (a * d - b * c).abs();
            let smallest = ((f - (f * f - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt();
            if !(smallest.is_finite() && smallest > 0.0) {
                return 0.0;
            }
            margin = margin.max(Self::MARGIN_PX / smallest);
        }
        margin.min(1e6)
    }
}

impl PlanePush {
    /// The push constants of the quad of `place`, its texture tinted by `tint` and mapped
    /// by `uv`.
    fn new(quad: PlaneQuad, place: &PlanePlace, tint: [f32; 4], uv: [[f32; 2]; 3]) -> Self {
        let p = place.plane;
        let radii: CornerRadii = place.radii.fitted(p.width(), p.height());
        Self {
            quad,
            plane: [p.left(), p.top(), p.right(), p.bottom()].map(|v| v as f32),
            radii: radii.0.map(|v| v as f32),
            tint,
            uv,
        }
    }
}

/// The pixels of `rects` as rectangles that do not overlap: each less the ones before it.
fn disjoint(
    rects: impl IntoIterator<Item = Rect<i32, Framebuffer>>,
) -> Vec<Rect<i32, Framebuffer>> {
    let mut disjoint: Vec<Rect<i32, Framebuffer>> = Vec::new();
    let mut parts: Vec<Rect<i32, Framebuffer>> = Vec::new();
    let mut next: Vec<Rect<i32, Framebuffer>> = Vec::new();
    for r in rects.into_iter().filter(|r| !r.is_empty()) {
        parts.clear();
        parts.push(r);
        for before in &disjoint {
            next.clear();
            for p in &parts {
                next.extend(p.subtract(before));
            }
            std::mem::swap(&mut parts, &mut next);
            if parts.is_empty() {
                break;
            }
        }
        disjoint.append(&mut parts);
    }
    disjoint
}

/// The non-empty parts of `damage` inside both `dst` and the scene.
fn damage_scissors(
    damage: &[Rect<i32, Framebuffer>],
    dst: Rect<i32, Framebuffer>,
    scene: Rect<i32, Framebuffer>,
) -> impl Iterator<Item = Rect<i32, Framebuffer>> {
    damage
        .iter()
        .filter_map(move |d| d.intersection(&dst)?.intersection(&scene))
        .filter(|r| !r.is_empty())
}

impl DrawPass {
    /// A pass over the bounding box of the draws' scissors; `None` without draws.
    fn new(load: Load, draws: Vec<Draw>) -> Option<Self> {
        let area = draws.iter().map(|d| d.scissor).reduce(|a, b| {
            Rect::from_edges(
                a.left().min(b.left()),
                a.top().min(b.top()),
                a.right().max(b.right()),
                a.bottom().max(b.bottom()),
            )
            .expect("the bounding box of two rectangles is a rectangle")
        })?;
        Some(Self { load, area, draws })
    }
}

impl Draw {
    fn quad(
        pipeline: PipelineKind,
        scissor: Rect<i32, Framebuffer>,
        push: QuadPush,
        source: Option<Source>,
    ) -> Self {
        Self {
            pipeline,
            scissor,
            push: Push::Quad(push),
            source,
            second: None,
        }
    }

    /// The draw of a shape by its distance within `scissor`.
    fn shape(scissor: Rect<i32, Framebuffer>, push: Push) -> Self {
        Self {
            pipeline: PipelineKind::Sdf,
            scissor,
            push,
            source: None,
            second: None,
        }
    }
}

impl QuadPush {
    /// The push constants of an untextured quad.
    fn solid(dst: [f32; 4], color: [f32; 4]) -> Self {
        Self {
            dst,
            color,
            uv_origin: [0.0; 2],
            uv_s: [0.0; 2],
            uv_t: [0.0; 2],
        }
    }
}

/// Normalized device coordinates of a target whose viewport is the whole target, and whose
/// top-left pixel shows the scene's pixel `origin` (the scene's own origin for the scene).
struct Ndc {
    origin: Point<i32, Framebuffer>,
    width: f64,
    height: f64,
}

impl Ndc {
    /// The scene of `size`.
    fn new(size: Size<i32, Framebuffer>) -> Self {
        Self::at(size, Point::new(0, 0))
    }

    /// A target of `size` whose top-left pixel shows the scene's pixel `origin`.
    fn at(size: Size<i32, Framebuffer>, origin: Point<i32, Framebuffer>) -> Self {
        Self {
            origin,
            width: f64::from(size.w()),
            height: f64::from(size.h()),
        }
    }

    /// Left, top, right, bottom of the scene's rectangle `r` on the target.
    fn rect(&self, r: Rect<i32, Framebuffer>) -> [f32; 4] {
        let x =
            |v: i32| (2.0 * (f64::from(v) - f64::from(self.origin.x())) / self.width - 1.0) as f32;
        let y =
            |v: i32| (2.0 * (f64::from(v) - f64::from(self.origin.y())) / self.height - 1.0) as f32;
        [x(r.left()), y(r.top()), x(r.right()), y(r.bottom())]
    }

    /// Clip coordinates `x`, `y`, 0, `w` of the scene's homogeneous point `(x, y, w)`: the
    /// point `(x / w, y / w)` on the target, `w` kept for the perspective.
    fn clip(&self, [x, y, w]: [f64; 3]) -> [f32; 4] {
        let (ox, oy) = (f64::from(self.origin.x()), f64::from(self.origin.y()));
        [
            (2.0 * (x - ox * w) / self.width - w) as f32,
            (2.0 * (y - oy * w) / self.height - w) as f32,
            0.0,
            w as f32,
        ]
    }

    /// The scene's rectangle `r` in the target's pixels.
    fn local(&self, r: Rect<i32, Framebuffer>) -> Rect<i32, Framebuffer> {
        let (x, y) = (self.origin.x(), self.origin.y());
        Rect::from_edges(r.left() - x, r.top() - y, r.right() - x, r.bottom() - y)
            .expect("a moved rectangle")
    }
}

/// The normalized texture coordinates of a texture draw as an affine map of its dst:
/// `origin` at the top-left corner, changing by `s` across the width and by `t` down
/// the height.
struct TextureMap {
    origin: [f32; 2],
    s: [f32; 2],
    t: [f32; 2],
}

impl TextureMap {
    /// `None` if nothing is drawn: the src, dst or texture is empty.
    fn new(draw: &TextureDraw, texture: Size<i32, Buffer>) -> Option<Self> {
        if draw.src.is_empty() || draw.dst.is_empty() || texture.is_empty() {
            return None;
        }
        let (w, h) = (f64::from(texture.w()), f64::from(texture.h()));
        let dst = draw.dst.to_f64();
        let uv = |x: f64, y: f64| {
            let p = draw.src_point(Point::new(x, y));
            let v = p.y() / h;
            [p.x() / w, if draw.y_invert { 1.0 - v } else { v }]
        };
        let origin = uv(dst.left(), dst.top());
        let right = uv(dst.right(), dst.top());
        let bottom = uv(dst.left(), dst.bottom());
        let f32s = |v: [f64; 2]| v.map(|c| c as f32);
        Some(Self {
            origin: f32s(origin),
            s: f32s([right[0] - origin[0], right[1] - origin[1]]),
            t: f32s([bottom[0] - origin[0], bottom[1] - origin[1]]),
        })
    }
}

#[cfg(test)]
mod glass_tests;

#[cfg(test)]
mod tests {
    use koke_color::{DisplayLuminance, Nits, OutputColor};
    use koke_geom::{Affine2, Transform};
    use proptest::prelude::*;

    use super::*;
    use crate::ops::{BlendMode, CrossfadeDraw, PlaneDraw, Premultiplied};

    const RED: Premultiplied = Premultiplied([0.5, 0.0, 0.0, 0.5]);

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn scene() -> Size<i32, Framebuffer> {
        Size::new(200, 100).unwrap()
    }

    fn full() -> Rect<i32, Framebuffer> {
        Rect::from_size(scene())
    }

    fn tex_size(_: &u32) -> Size<i32, Buffer> {
        Size::new(20, 10).unwrap()
    }

    fn sdr() -> EncodePlan {
        OutputColor::Sdr.encode_plan()
    }

    pub(super) fn hdr10() -> EncodePlan {
        hdr10_white(203.0)
    }

    /// An HDR10 output's encode plan with `reference_white` cd/m².
    fn hdr10_white(reference_white: f64) -> EncodePlan {
        let nits = |v| Nits::new(v).unwrap();
        OutputColor::Hdr10 {
            reference_white: nits(reference_white),
            display: DisplayLuminance {
                peak: nits(1000.0),
                max_frame_average: nits(400.0),
                min: nits(0.005),
            },
        }
        .encode_plan()
    }

    fn list(ops: &[DrawOp<u32>]) -> DisplayList<u32> {
        DisplayList {
            ops: ops.to_vec(),
            ..DisplayList::default()
        }
    }

    /// The plan of `list` with the SDR encode into an 8-bit A-format target; every backdrop
    /// that `list` captured draws.
    fn plan_list(list: &DisplayList<u32>, encode: &EncodeDamage) -> FramePlan {
        let color = sdr();
        let spec = EncodeSpec {
            scanout: false,
            damage: encode,
            color: &color,
            format: EncodeFormat::Bgra8,
            opaque: false,
            cursor: TileRead::Frame,
            warp: None,
        };
        plan(list, scene(), &[spec], |k| captured_area(list, k), tex_size).unwrap()
    }

    /// The encode of a 40x30 target from the texel `from` of a 64x64 offscreen image with
    /// `damage` and `color` into an 8-bit A-format target.
    fn offscreen_encode_of(
        from: (i32, i32),
        damage: &EncodeDamage,
        color: &EncodePlan,
    ) -> Result<FramePlan, ContractError> {
        let spec = EncodeSpec {
            scanout: false,
            damage,
            color,
            format: EncodeFormat::Bgra8,
            opaque: false,
            cursor: TileRead::None,
            warp: None,
        };
        offscreen_encode(
            Point::new(from.0, from.1),
            Size::new(40, 30).unwrap(),
            &[spec, spec],
        )
    }

    /// A window's capture encoded from its layer: an encode pass per target that reads the
    /// image 1:1 from `from` (the encode's origin is `-from`), over the whole target or the
    /// damage within it.
    #[test]
    fn an_offscreen_image_is_encoded_from_its_texel_at_the_targets_corner() {
        let p = offscreen_encode_of((10, 20), &EncodeDamage::Full, &sdr()).unwrap();
        assert_eq!(p.passes.len(), 2, "one encode pass per target");
        for (index, pass) in p.passes.iter().enumerate() {
            let Pass::Encode { target, pass } = pass else {
                panic!("an encode pass: {pass:?}");
            };
            assert_eq!(*target, index);
            assert_eq!(pass.load, Load::Discard);
            assert_eq!(pass.area, rect(0, 0, 40, 30));
            let [draw] = &pass.draws[..] else {
                panic!("one draw: {pass:?}");
            };
            assert_eq!(draw.pipeline, PipelineKind::Encode);
            assert_eq!(draw.source, Some(Source::Scene));
            assert!(
                matches!(
                    draw.push,
                    Push::EncodeTile {
                        origin: [-10, -20],
                        ..
                    }
                ),
                "{:?}",
                draw.push
            );
        }
        let damage = EncodeDamage::Partial(vec![rect(5, 5, 10, 10), rect(30, 25, 60, 60)]);
        let p = offscreen_encode_of((24, 34), &damage, &sdr()).unwrap();
        let Pass::Encode { pass, .. } = &p.passes[0] else {
            panic!("an encode pass");
        };
        assert_eq!(pass.load, Load::Preserve);
        let scissors: Vec<_> = pass.draws.iter().map(|d| d.scissor).collect();
        assert_eq!(
            scissors,
            [rect(5, 5, 10, 10), rect(30, 25, 40, 30)],
            "clipped"
        );
    }

    /// Judgment-log 144.3 (ADR-010's G6 addendum 1 as amended): a target placed partly or
    /// wholly past the image (a window share's frame past its layer) is planned as any other,
    /// its origin `-from` and its whole scissor (the encode writes transparent where no texel
    /// lies); one whose origin or far edge is past the coordinates is refused (Codex's F4 of
    /// the plan: `-i32::MIN` overflows).
    #[test]
    fn an_offscreen_encode_past_the_image_is_planned_and_one_past_the_coordinates_is_refused() {
        for from in [(-1, 0), (0, -1), (25, 0), (0, 35), (-5, -42), (100, 100)] {
            let p = offscreen_encode_of(from, &EncodeDamage::Full, &sdr())
                .unwrap_or_else(|e| panic!("{from:?}: {e:?}"));
            for pass in &p.passes {
                let Pass::Encode { pass, .. } = pass else {
                    panic!("an encode pass: {pass:?}");
                };
                assert_eq!(pass.area, rect(0, 0, 40, 30), "{from:?}");
                let [draw] = &pass.draws[..] else {
                    panic!("one draw: {pass:?}");
                };
                assert_eq!(draw.scissor, rect(0, 0, 40, 30), "{from:?}");
                let Push::EncodeTile { origin, .. } = draw.push else {
                    panic!("an encode's push: {:?}", draw.push);
                };
                assert_eq!(origin, [-from.0, -from.1], "{from:?}");
            }
        }
        for from in [
            (i32::MAX, 0),
            (0, i32::MAX),
            (i32::MIN, 0),
            (0, i32::MIN),
            (i32::MAX - 39, 0),
        ] {
            assert!(
                matches!(
                    offscreen_encode_of(from, &EncodeDamage::Full, &sdr()),
                    Err(ContractError::OutOfBounds { .. })
                ),
                "{from:?}"
            );
        }
        assert!(offscreen_encode_of((24, 34), &EncodeDamage::Full, &sdr()).is_ok());
        assert!(matches!(
            offscreen_encode_of((0, 0), &EncodeDamage::Full, &hdr10()),
            Err(ContractError::EncodeTarget)
        ));
    }

    fn captured_area(list: &DisplayList<u32>, key: &BackdropKey) -> Option<Drawable> {
        let capture = list.captures.iter().find(|c| &c.key == key)?;
        let blur = match (capture.effect, &capture.blur) {
            (BackdropEffect::Blur(filter), Some(layout)) => Some((filter, layout.clone())),
            _ => None,
        };
        Some(Drawable {
            area: capture.area?,
            blur,
        })
    }

    fn plan_of(ops: &[DrawOp<u32>], encode: EncodeDamage) -> FramePlan {
        plan_list(&list(ops), &encode)
    }

    fn scene_passes(p: &FramePlan) -> Vec<&DrawPass> {
        p.passes
            .iter()
            .filter_map(|pass| match pass {
                Pass::Scene(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    fn encode_pass(p: &FramePlan) -> Option<&DrawPass> {
        p.passes.iter().find_map(|pass| match pass {
            Pass::Encode { pass: e, .. } => Some(e),
            _ => None,
        })
    }

    fn scene_pass(ops: &[DrawOp<u32>]) -> DrawPass {
        let p = plan_of(ops, EncodeDamage::Full);
        let [pass] = scene_passes(&p)[..] else {
            panic!("one scene pass: {p:?}");
        };
        pass.clone()
    }

    fn solid(dst: Rect<i32, Framebuffer>, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<u32> {
        DrawOp::Solid {
            dst,
            damage,
            color: RED,
        }
    }

    fn texture_draw(uv_transform: Transform, y_invert: bool) -> TextureDraw {
        TextureDraw {
            src: Rect::from_edges(2.0, 3.0, 12.0, 8.0).unwrap(),
            dst: rect(40, 20, 80, 40),
            uv_transform,
            y_invert,
            alpha: 0.75,
            filter: Filter::Linear,
            color: Default::default(),
            added_rows: 0,
        }
    }

    fn texture(tex: u32, draw: TextureDraw, blend: bool) -> DrawOp<u32> {
        DrawOp::Texture {
            tex,
            draw,
            damage: vec![draw.dst],
            blend,
        }
    }

    fn quad(draw: &Draw) -> QuadPush {
        match draw.push {
            Push::Quad(q) => q,
            _ => panic!("not a quad: {draw:?}"),
        }
    }

    /// `r` in normalized device coordinates of the 200x100 scene.
    fn ndc(r: Rect<i32, Framebuffer>) -> [f32; 4] {
        let x = |v: i32| (f64::from(v) / 100.0 - 1.0) as f32;
        let y = |v: i32| (f64::from(v) / 50.0 - 1.0) as f32;
        [x(r.left()), y(r.top()), x(r.right()), y(r.bottom())]
    }

    #[test]
    fn damage_rect_becomes_scissor_and_draw_clipped_to_dst() {
        let dst = rect(10, 10, 50, 50);
        let pass = scene_pass(&[solid(
            dst,
            vec![
                rect(0, 0, 20, 20),
                rect(40, 40, 60, 60),
                rect(100, 0, 110, 10),
            ],
        )]);
        let scissors: Vec<_> = pass.draws.iter().map(|d| d.scissor).collect();
        assert_eq!(scissors, [rect(10, 10, 20, 20), rect(40, 40, 50, 50)]);
        for draw in &pass.draws {
            assert_eq!(quad(draw).dst, ndc(dst), "the quad is the whole dst");
            assert_eq!(quad(draw).color, RED.0);
        }
    }

    #[test]
    fn damage_is_clipped_to_the_scene() {
        let pass = scene_pass(&[solid(
            rect(190, 90, 250, 150),
            vec![rect(190, 90, 250, 150)],
        )]);
        assert_eq!(pass.draws.len(), 1);
        assert_eq!(pass.draws[0].scissor, rect(190, 90, 200, 100));
    }

    #[test]
    fn scene_area_is_damage_bounding_box() {
        let pass = scene_pass(&[
            solid(rect(0, 0, 100, 100), vec![rect(10, 10, 20, 20)]),
            DrawOp::Clear {
                color: RED,
                at: vec![rect(30, 5, 40, 15), rect(150, 90, 300, 300)],
            },
        ]);
        assert_eq!(pass.load, Load::Preserve);
        assert_eq!(pass.area, rect(10, 5, 200, 100));
    }

    /// A badge of the capture indicator's shape (m6-plan 4.6): an opaque red circle of 24 px
    /// at the scene's top-right, its damage `damage`.
    fn badge(damage: Vec<Rect<i32, Framebuffer>>) -> ScanoutOp<u32> {
        fill_on_scanout(
            Rect::from_edges(164.0, 12.0, 188.0, 36.0).unwrap(),
            12.0,
            Premultiplied([1.0, 0.0, 0.0, 1.0]),
            damage,
        )
    }

    fn fill_on_scanout(
        rect: Rect<f64, Framebuffer>,
        radius: f64,
        color: Premultiplied,
        damage: Vec<Rect<i32, Framebuffer>>,
    ) -> ScanoutOp<u32> {
        ScanoutOp::Shape {
            shape: SdfShape::Fill {
                shape: RoundedRect {
                    rect,
                    radii: CornerRadii::uniform(radius),
                },
                color,
            },
            map: Homography::identity(),
            clip: None,
            damage,
        }
    }

    /// The 20x10 texture `tex` at (40, 20), tinted.
    fn raster(
        tex: u32,
        tint: Premultiplied,
        damage: Vec<Rect<i32, Framebuffer>>,
    ) -> ScanoutOp<u32> {
        ScanoutOp::Texture {
            tex,
            dst: rect(40, 20, 60, 30),
            uv_transform: Transform::Normal,
            tint,
            damage,
        }
    }

    /// A panel's textures draw between its shapes in the order recorded, each sampling its
    /// own operation 1:1, once over each pixel of its damage that the encode wrote, with the
    /// target's encode in its push constants; no capture's encode shows them.
    #[test]
    fn scanout_textures_keep_their_order_and_draw_each_pixel_once() {
        let tint = Premultiplied([0.1, 0.2, 0.3, 0.5]);
        let mut frame = list(&[solid(full(), vec![full()])]);
        frame.draw_on_scanout(raster(7, tint, vec![rect(40, 20, 50, 30)]));
        frame.draw_on_scanout(badge(vec![full()]));
        frame.draw_on_scanout(raster(8, tint, vec![full(), rect(45, 20, 60, 30)]));
        let encoded = EncodeDamage::Partial(vec![rect(30, 0, 200, 25), rect(30, 22, 200, 40)]);
        let (pq, sdr) = (hdr10(), sdr());
        let spec = |color, format, scanout| EncodeSpec {
            damage: &encoded,
            color,
            format,
            opaque: true,
            cursor: TileRead::None,
            warp: None,
            scanout,
        };
        let specs = [
            spec(&pq, EncodeFormat::A2r10g10b10, true),
            spec(&sdr, EncodeFormat::Bgra8, false),
        ];
        let p = plan(&frame, scene(), &specs, |_| None, tex_size).unwrap();
        let [(0, pass)] = scanout_passes(&p)[..] else {
            panic!("one scanout pass: {p:?}");
        };
        let mut order: Vec<_> = pass.draws.iter().map(|d| (d.pipeline, d.source)).collect();
        order.dedup();
        let texture = |op| {
            let filter = GpuFilter::Nearest;
            (
                PipelineKind::ScanoutTexture,
                Some(Source::OpTexture { op, filter }),
            )
        };
        assert_eq!(order, [texture(0), (PipelineKind::Sdf, None), texture(2)]);
        for (op, covered) in [(0, 10 * 10), (2, 20 * 10)] {
            let draws: Vec<_> = (pass.draws.iter())
                .filter(|d| (d.pipeline, d.source) == texture(op))
                .collect();
            let area: i32 = (draws.iter())
                .map(|d| d.scissor.width() * d.scissor.height())
                .sum();
            assert_eq!(area, covered, "{draws:?}");
            for (i, a) in draws.iter().enumerate() {
                for b in &draws[i + 1..] {
                    let shared = a.scissor.intersection(&b.scissor);
                    assert!(shared.is_none_or(|r| r.is_empty()), "{a:?} {b:?}");
                }
                let Push::ScanoutTexture { quad, color } = a.push else {
                    panic!("a scanout texture's push: {a:?}");
                };
                assert_eq!(quad.dst, ndc(rect(40, 20, 60, 30)));
                assert_eq!(quad.color, tint.0, "the shader encodes, not the plan");
                assert_close(uv_corners(&quad), [(0., 0.), (1., 0.), (0., 1.)], "whole");
                assert_eq!(color, EncodePush::new(&pq, false).unwrap());
            }
        }
    }

    /// The turned output's texture is turned with it.
    #[test]
    fn a_scanout_texture_turns_with_the_output() {
        let mut frame = list(&[]);
        frame.draw_on_scanout(ScanoutOp::Texture {
            tex: 1,
            dst: rect(40, 20, 50, 40),
            uv_transform: Transform::_90,
            tint: Premultiplied([1.0; 4]),
            damage: vec![full()],
        });
        let sdr = sdr();
        let specs = [EncodeSpec {
            damage: &EncodeDamage::Full,
            color: &sdr,
            format: EncodeFormat::Bgra8,
            opaque: true,
            cursor: TileRead::None,
            warp: None,
            scanout: true,
        }];
        let p = plan(&frame, scene(), &specs, |_| None, tex_size).unwrap();
        let [(0, pass)] = scanout_passes(&p)[..] else {
            panic!("one scanout pass: {p:?}");
        };
        let Push::ScanoutTexture { quad, .. } = pass.draws[0].push else {
            panic!("{pass:?}");
        };
        assert_close(uv_corners(&quad), [(0., 1.), (0., 0.), (1., 1.)], "90");
    }

    /// The block `Quad` of scanout_texture.frag: the quad, then the encode from byte 64.
    #[test]
    fn a_scanout_textures_push_puts_the_encode_after_the_quad() {
        let quad = QuadPush {
            dst: [1.0, 2.0, 3.0, 4.0],
            color: [0.5; 4],
            uv_origin: [0.0; 2],
            uv_s: [1.0, 0.0],
            uv_t: [0.0, 1.0],
        };
        for (plan, len) in [(sdr(), 72), (hdr10(), 128)] {
            let color = EncodePush::new(&plan, false).unwrap();
            let bytes = Push::ScanoutTexture { quad, color }.bytes();
            assert_eq!(bytes.len(), len);
            assert_eq!(bytes[..56], Push::Quad(quad).bytes()[..]);
            assert_eq!(bytes[64..], Push::Encode(color).bytes()[..]);
        }
        let kind = PipelineKind::ScanoutTexture;
        assert_eq!(kind.blend(), Blend::PremultipliedOver);
        assert_eq!(kind.geometry(), Geometry::Quad);
    }

    /// The scanout passes of `p`, with their targets.
    fn scanout_passes(p: &FramePlan) -> Vec<(usize, &DrawPass)> {
        p.passes
            .iter()
            .filter_map(|pass| match pass {
                Pass::Scanout { target, pass } => Some((*target, pass)),
                _ => None,
            })
            .collect()
    }

    /// m6-plan 4.6 and 3 の 41 (X5): the frame's scanout shapes are drawn on the targets
    /// whose spec is the scanout's alone, right after its encode, where that encode wrote in
    /// this frame (their damage within the encode's: a shape drawn again over itself would
    /// blend twice), with their colors in the target's encoding; a capture's encode never
    /// shows them.
    #[test]
    fn scanout_shapes_draw_on_the_scanout_after_its_encode_only() {
        let mut frame = list(&[solid(full(), vec![full()])]);
        frame.draw_on_scanout(badge(vec![rect(150, 0, 200, 50)]));
        let (sdr, pq) = (sdr(), hdr10());
        let scanout_damage = EncodeDamage::Partial(vec![rect(170, 0, 200, 20), rect(0, 0, 20, 20)]);
        let spec = |damage, color, format, scanout| EncodeSpec {
            damage,
            color,
            format,
            opaque: true,
            cursor: TileRead::None,
            warp: None,
            scanout,
        };
        let specs = [
            spec(&scanout_damage, &pq, EncodeFormat::A2r10g10b10, true),
            spec(&EncodeDamage::Full, &sdr, EncodeFormat::Bgra8, false),
        ];
        let p = plan(&frame, scene(), &specs, |_| None, tex_size).unwrap();
        let order: Vec<(&str, usize)> = p
            .passes
            .iter()
            .filter_map(|pass| match pass {
                Pass::Encode { target, .. } => Some(("encode", *target)),
                Pass::Scanout { target, .. } => Some(("scanout", *target)),
                _ => None,
            })
            .collect();
        assert_eq!(order, [("encode", 0), ("scanout", 0), ("encode", 1)]);
        let [(0, pass)] = scanout_passes(&p)[..] else {
            panic!("one scanout pass: {p:?}");
        };
        assert_eq!(pass.load, Load::Preserve);
        assert!(!pass.draws.is_empty());
        let red = pq.apply([1.0, 0.0, 0.0]).map(|v| v as f32);
        for draw in &pass.draws {
            assert_eq!(draw.pipeline, PipelineKind::Sdf);
            assert_eq!((draw.source, draw.second), (None, None));
            assert!(
                rect(170, 0, 200, 20).intersection(&draw.scissor) == Some(draw.scissor),
                "within the encode's damage and the badge's: {:?}",
                draw.scissor
            );
            let Push::Sdf(push) = draw.push else {
                panic!("a shape's push: {draw:?}");
            };
            assert_eq!(
                push.color,
                [red[0], red[1], red[2], 1.0],
                "PQ's code values"
            );
        }

        // A full encode (or a warped one) draws all of the shape's damage.
        let specs = [spec(&EncodeDamage::Full, &sdr, EncodeFormat::Bgra8, true)];
        let p = plan(&frame, scene(), &specs, |_| None, tex_size).unwrap();
        let [(0, pass)] = scanout_passes(&p)[..] else {
            panic!("one scanout pass: {p:?}");
        };
        let scissors = || pass.draws.iter().map(|d| d.scissor);
        let covered = rect(
            scissors().map(|r| r.left()).min().unwrap(),
            scissors().map(|r| r.top()).min().unwrap(),
            scissors().map(|r| r.right()).max().unwrap(),
            scissors().map(|r| r.bottom()).max().unwrap(),
        );
        assert!(
            covered.intersection(&rect(164, 12, 188, 36)) == Some(rect(164, 12, 188, 36)),
            "{covered:?}"
        );
        for draw in &pass.draws {
            let Push::Sdf(push) = draw.push else {
                panic!("a shape's push: {draw:?}");
            };
            assert_eq!(push.color, [1.0, 0.0, 0.0, 1.0], "SDR's code values");
        }

        // Without a scanout spec, or a scanout that encodes nothing, nothing is drawn.
        let specs = [spec(&EncodeDamage::Full, &sdr, EncodeFormat::Bgra8, false)];
        let p = plan(&frame, scene(), &specs, |_| None, tex_size).unwrap();
        assert!(scanout_passes(&p).is_empty());
        let none = EncodeDamage::Partial(vec![rect(0, 60, 10, 70)]);
        let specs = [spec(&none, &sdr, EncodeFormat::Bgra8, true)];
        let p = plan(&frame, scene(), &specs, |_| None, tex_size).unwrap();
        assert!(scanout_passes(&p).is_empty(), "{p:?}");
    }

    /// CP-M6-4 H2-2: the encode's rectangles may overlap (the public `EncodeDamage::Partial`
    /// does not forbid it): the scanout pass draws each pixel of a shape once all the same,
    /// its scissors disjoint and covering what one rectangle of their union would (the
    /// encode's own draws overwrite, and may overlap). With the cover's dim (α 0.4) and the
    /// magnifier's squares as well as the badge.
    #[test]
    fn overlapping_encode_rectangles_draw_the_scanout_shapes_once() {
        let dim = fill_on_scanout(
            full().to_f64(),
            0.0,
            Premultiplied([0.0, 0.0, 0.0, 0.4]),
            vec![full()],
        );
        let square = fill_on_scanout(
            Rect::from_edges(40.0, 40.0, 52.0, 52.0).unwrap(),
            0.0,
            Premultiplied([0.2, 0.3, 0.4, 1.0]),
            vec![rect(40, 40, 52, 52)],
        );
        let mut frame = list(&[solid(full(), vec![full()])]);
        frame.draw_on_scanout(dim);
        frame.draw_on_scanout(square);
        frame.draw_on_scanout(badge(vec![rect(150, 0, 200, 50)]));
        let sdr = sdr();
        // Each shape's scissors (the shapes told apart by their colors).
        type ShapeScissors = ([u32; 4], Vec<Rect<i32, Framebuffer>>);
        let scissors = |damage: EncodeDamage| {
            let specs = [EncodeSpec {
                damage: &damage,
                color: &sdr,
                format: EncodeFormat::Bgra8,
                opaque: true,
                cursor: TileRead::None,
                warp: None,
                scanout: true,
            }];
            let p = plan(&frame, scene(), &specs, |_| None, tex_size).unwrap();
            let [(0, pass)] = scanout_passes(&p)[..] else {
                panic!("one scanout pass: {p:?}");
            };
            let mut shapes: Vec<ShapeScissors> = Vec::new();
            for draw in &pass.draws {
                let Push::Sdf(push) = draw.push else {
                    panic!("a shape's push: {draw:?}");
                };
                let color = push.color.map(f32::to_bits);
                match shapes.iter_mut().find(|(c, _)| *c == color) {
                    Some((_, rects)) => rects.push(draw.scissor),
                    None => shapes.push((color, vec![draw.scissor])),
                }
            }
            shapes
        };
        let area = |rects: &[Rect<i32, Framebuffer>]| -> i64 {
            rects
                .iter()
                .map(|r| i64::from(r.width()) * i64::from(r.height()))
                .sum()
        };
        let encoded = rect(30, 20, 170, 60);
        let once = scissors(EncodeDamage::Partial(vec![encoded]));
        assert_eq!(once.len(), 3, "the dim, the square and the badge: {once:?}");
        for overlapping in [
            vec![encoded, encoded],
            vec![rect(30, 20, 120, 60), rect(80, 20, 170, 60)],
            vec![rect(30, 20, 170, 45), rect(30, 35, 170, 60), encoded],
        ] {
            let drawn = scissors(EncodeDamage::Partial(overlapping.clone()));
            assert_eq!(drawn.len(), once.len(), "{overlapping:?}");
            for ((color, rects), (once_color, once_rects)) in drawn.iter().zip(&once) {
                assert_eq!(color, once_color);
                assert_eq!(
                    area(rects),
                    area(once_rects),
                    "{overlapping:?}: each pixel once: {rects:?}"
                );
                for (i, a) in rects.iter().enumerate() {
                    for b in &rects[i + 1..] {
                        assert!(
                            a.intersection(b).is_none_or(|r| r.is_empty()),
                            "{overlapping:?}: {a:?} and {b:?} overlap"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn encode_full_discards_partial_preserves_with_scissors() {
        let ops = [solid(full(), vec![rect(0, 0, 10, 10)])];
        let full_plan = plan_of(&ops, EncodeDamage::Full);
        let full_encode = encode_pass(&full_plan).unwrap();
        assert_eq!(full_encode.load, Load::Discard);
        assert_eq!(full_encode.area, full());
        assert_eq!(full_encode.draws.len(), 1);
        assert_eq!(full_encode.draws[0].scissor, full());
        assert_eq!(full_encode.draws[0].pipeline, PipelineKind::Encode);
        assert_eq!(full_encode.draws[0].source, Some(Source::Scene));

        let partial = EncodeDamage::Partial(vec![
            rect(10, 10, 20, 20),
            rect(300, 0, 310, 10),
            rect(50, 30, 60, 40),
            rect(190, 90, 210, 110),
        ]);
        let partial_plan = plan_of(&ops, partial);
        let partial_encode = encode_pass(&partial_plan).unwrap();
        assert_eq!(partial_encode.load, Load::Preserve);
        let scissors: Vec<_> = partial_encode.draws.iter().map(|d| d.scissor).collect();
        assert_eq!(
            scissors,
            [
                rect(10, 10, 20, 20),
                rect(50, 30, 60, 40),
                rect(190, 90, 200, 100)
            ]
        );
        assert_eq!(partial_encode.area, rect(10, 10, 200, 100));
        assert!(
            partial_encode
                .draws
                .iter()
                .all(|d| d.pipeline == PipelineKind::Encode && d.source == Some(Source::Scene))
        );
    }

    #[test]
    fn no_ops_and_empty_partial_produce_no_passes() {
        let none = plan_of(&[], EncodeDamage::Partial(Vec::new()));
        assert_eq!(none, FramePlan { passes: Vec::new() });
        let outside = plan_of(
            &[solid(rect(300, 0, 400, 10), vec![rect(300, 0, 400, 10)])],
            EncodeDamage::Partial(vec![rect(300, 0, 400, 10)]),
        );
        assert_eq!(outside.passes, []);
        assert!(encode_pass(&plan_of(&[], EncodeDamage::Full)).is_some());
    }

    #[test]
    fn empty_scene_produces_no_passes() {
        let empty = Size::new(0, 100).unwrap();
        let color = sdr();
        let spec = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Full,
            color: &color,
            format: EncodeFormat::Bgra8,
            opaque: false,
            cursor: TileRead::Frame,
            warp: None,
        };
        let p = plan(
            &list(&[solid(rect(0, 0, 10, 10), vec![rect(0, 0, 10, 10)])]),
            empty,
            &[spec],
            |_| None,
            tex_size,
        )
        .unwrap();
        assert_eq!(p.passes, []);
    }

    #[test]
    fn clear_uses_replace_solid_uses_over() {
        let pass = scene_pass(&[
            DrawOp::Clear {
                color: RED,
                at: vec![rect(0, 0, 10, 10)],
            },
            solid(full(), vec![full()]),
            texture(0, texture_draw(Transform::Normal, false), false),
            texture(1, texture_draw(Transform::Normal, false), true),
        ]);
        let kinds: Vec<_> = pass.draws.iter().map(|d| d.pipeline).collect();
        assert_eq!(
            kinds,
            [
                PipelineKind::Clear,
                PipelineKind::Solid,
                PipelineKind::TextureReplace,
                PipelineKind::TextureOver
            ]
        );
        let blends: Vec<_> = kinds.iter().map(|k| k.blend()).collect();
        assert_eq!(
            blends,
            [
                Blend::Replace,
                Blend::PremultipliedOver,
                Blend::Replace,
                Blend::PremultipliedOver
            ]
        );
        assert_eq!(PipelineKind::Encode.blend(), Blend::Replace);
        assert_eq!(quad(&pass.draws[0]).dst, ndc(rect(0, 0, 10, 10)));
        assert_eq!(quad(&pass.draws[0]).color, RED.0);
    }

    /// The normalized texture coordinates at the dst corners top-left, top-right,
    /// bottom-left, for src (2, 3)-(12, 8) of a 20x10 texture.
    fn expected_uv(t: Transform) -> [(f64, f64); 3] {
        let (l, tp, r, b) = (2.0 / 20.0, 3.0 / 10.0, 12.0 / 20.0, 8.0 / 10.0);
        match t {
            Transform::Normal => [(l, tp), (r, tp), (l, b)],
            Transform::_90 => [(l, b), (l, tp), (r, b)],
            Transform::_180 => [(r, b), (l, b), (r, tp)],
            Transform::_270 => [(r, tp), (r, b), (l, tp)],
            Transform::Flipped => [(r, tp), (l, tp), (r, b)],
            Transform::Flipped90 => [(l, tp), (l, b), (r, tp)],
            Transform::Flipped180 => [(l, b), (r, b), (l, tp)],
            Transform::Flipped270 => [(r, b), (r, tp), (l, b)],
        }
    }

    fn uv_corners(q: &QuadPush) -> [(f64, f64); 3] {
        let at = |s: f64, t: f64| {
            (
                f64::from(q.uv_origin[0]) + s * f64::from(q.uv_s[0]) + t * f64::from(q.uv_t[0]),
                f64::from(q.uv_origin[1]) + s * f64::from(q.uv_s[1]) + t * f64::from(q.uv_t[1]),
            )
        };
        [at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0)]
    }

    fn assert_close(actual: [(f64, f64); 3], expected: [(f64, f64); 3], what: &str) {
        for (a, e) in actual.iter().zip(&expected) {
            assert!(
                (a.0 - e.0).abs() < 1e-6 && (a.1 - e.1).abs() < 1e-6,
                "{what}: {actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn uv_transform_maps_corners_for_all_8() {
        for t in Transform::ALL {
            for y_invert in [false, true] {
                let pass = scene_pass(&[texture(7, texture_draw(t, y_invert), true)]);
                let q = quad(&pass.draws[0]);
                let expected = expected_uv(t).map(|(u, v)| (u, if y_invert { 1.0 - v } else { v }));
                assert_close(
                    uv_corners(&q),
                    expected,
                    &format!("{t:?} y_invert {y_invert}"),
                );
                assert_eq!(q.dst, ndc(rect(40, 20, 80, 40)));
                assert_eq!(q.color, [0.75; 4]);
                assert_eq!(
                    pass.draws[0].source,
                    Some(Source::OpTexture {
                        op: 0,
                        filter: GpuFilter::Linear
                    })
                );
            }
        }
    }

    #[test]
    fn empty_src_or_texture_draws_nothing() {
        let mut draw = texture_draw(Transform::Normal, false);
        draw.src = Rect::from_edges(2.0, 3.0, 2.0, 8.0).unwrap();
        let p = plan_of(&[texture(0, draw, true)], EncodeDamage::Full);
        assert_eq!(scene_passes(&p), Vec::<&DrawPass>::new());
        let color = sdr();
        let spec = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Full,
            color: &color,
            format: EncodeFormat::Bgra8,
            opaque: false,
            cursor: TileRead::Frame,
            warp: None,
        };
        let p = plan(
            &list(&[texture(0, texture_draw(Transform::Normal, false), true)]),
            scene(),
            &[spec],
            |_| None,
            |_| Size::new(0, 10).unwrap(),
        )
        .unwrap();
        assert_eq!(scene_passes(&p), Vec::<&DrawPass>::new());
    }

    #[test]
    fn op_order_is_preserved() {
        let ops = [
            texture(5, texture_draw(Transform::Normal, false), true),
            solid(full(), vec![rect(0, 0, 10, 10), rect(20, 0, 30, 10)]),
            DrawOp::Clear {
                color: RED,
                at: vec![rect(50, 50, 60, 60)],
            },
            texture(9, texture_draw(Transform::_90, false), false),
        ];
        let pass = scene_pass(&ops);
        let order: Vec<_> = pass
            .draws
            .iter()
            .map(|d| (d.pipeline, d.scissor, d.source))
            .collect();
        let op_tex = |op| {
            Some(Source::OpTexture {
                op,
                filter: GpuFilter::Linear,
            })
        };
        assert_eq!(
            order,
            [
                (PipelineKind::TextureOver, rect(40, 20, 80, 40), op_tex(0)),
                (PipelineKind::Solid, rect(0, 0, 10, 10), None),
                (PipelineKind::Solid, rect(20, 0, 30, 10), None),
                (PipelineKind::Clear, rect(50, 50, 60, 60), None),
                (
                    PipelineKind::TextureReplace,
                    rect(40, 20, 80, 40),
                    op_tex(3)
                ),
            ]
        );
    }

    #[test]
    fn nearest_filter_is_kept() {
        let mut draw = texture_draw(Transform::Normal, false);
        draw.filter = Filter::Nearest;
        let pass = scene_pass(&[texture(0, draw, true)]);
        assert_eq!(
            pass.draws[0].source,
            Some(Source::OpTexture {
                op: 0,
                filter: GpuFilter::Nearest
            })
        );
    }

    fn any_rect() -> impl Strategy<Value = Rect<i32, Framebuffer>> {
        (-50..250, -50..150, 0..120, 0..120).prop_map(|(x, y, w, h)| rect(x, y, x + w, y + h))
    }

    fn any_op() -> impl Strategy<Value = DrawOp<u32>> {
        prop_oneof![
            prop::collection::vec(any_rect(), 0..4).prop_map(|at| DrawOp::Clear { color: RED, at }),
            (any_rect(), prop::collection::vec(any_rect(), 0..4))
                .prop_map(|(dst, damage)| solid(dst, damage)),
            (
                any_rect(),
                prop::collection::vec(any_rect(), 0..4),
                any::<bool>()
            )
                .prop_map(|(dst, damage, blend)| DrawOp::Texture {
                    tex: 0,
                    draw: TextureDraw {
                        dst,
                        ..texture_draw(Transform::Normal, false)
                    },
                    damage,
                    blend,
                }),
        ]
    }

    fn any_encode() -> impl Strategy<Value = EncodeDamage> {
        prop_oneof![
            Just(EncodeDamage::Full),
            prop::collection::vec(any_rect(), 0..4).prop_map(EncodeDamage::Partial),
        ]
    }

    /// M1a's planner (`plan.rs` at 5d229d8), kept as the oracle of the regression: its scene
    /// pass and encode pass. Only the encode push is spelled as `EncodePush::Sdr`.
    fn m1a_plan(
        ops: &[DrawOp<u32>],
        encode: &EncodeDamage,
        target_opaque: bool,
    ) -> (Option<DrawPass>, Option<DrawPass>) {
        let target = Ndc::new(scene());
        let full = full();
        let clip = |r: &Rect<i32, Framebuffer>| r.intersection(&full).filter(|r| !r.is_empty());
        let mut scene_draws = Vec::new();
        for (index, op) in ops.iter().enumerate() {
            match op {
                DrawOp::Clear { color, at } => {
                    for scissor in at.iter().filter_map(clip) {
                        let push = QuadPush::solid(target.rect(scissor), color.0);
                        scene_draws.push(Draw::quad(PipelineKind::Clear, scissor, push, None));
                    }
                }
                DrawOp::Solid { dst, damage, color } => {
                    let push = QuadPush::solid(target.rect(*dst), color.0);
                    for scissor in damage_scissors(damage, *dst, full) {
                        scene_draws.push(Draw::quad(PipelineKind::Solid, scissor, push, None));
                    }
                }
                DrawOp::Texture {
                    tex,
                    draw,
                    damage,
                    blend,
                } => {
                    let Some(uv) = TextureMap::new(draw, tex_size(tex)) else {
                        continue;
                    };
                    let pipeline = if *blend {
                        PipelineKind::TextureOver
                    } else {
                        PipelineKind::TextureReplace
                    };
                    let push = QuadPush {
                        dst: target.rect(draw.dst),
                        color: [draw.alpha; 4],
                        uv_origin: uv.origin,
                        uv_s: uv.s,
                        uv_t: uv.t,
                    };
                    let source = Source::OpTexture {
                        op: index,
                        filter: match draw.filter {
                            Filter::Nearest => GpuFilter::Nearest,
                            Filter::Linear => GpuFilter::Linear,
                            Filter::LinearMipmap => unreachable!("M1a had no mipmaps"),
                        },
                    };
                    for scissor in damage_scissors(damage, draw.dst, full) {
                        scene_draws.push(Draw::quad(pipeline, scissor, push, Some(source)));
                    }
                }
                DrawOp::Backdrop { .. } => unreachable!("M1a had no backdrops"),
                DrawOp::Plane { .. }
                | DrawOp::Crossfade { .. }
                | DrawOp::Sdf { .. }
                | DrawOp::Mesh { .. }
                | DrawOp::Glass { .. }
                | DrawOp::MeshGlass { .. }
                | DrawOp::ShadedGlass { .. }
                | DrawOp::Paint { .. }
                | DrawOp::Sky { .. }
                | DrawOp::Pieces { .. }
                | DrawOp::User { .. }
                | DrawOp::Blended { .. } => {
                    unreachable!("M1a had no planes, shapes, meshes, Aero paints nor skies")
                }
                DrawOp::TextureYuv { .. } => unreachable!("M1a had no YCbCr textures"),
            }
        }
        let (encode_load, encode_rects): (Load, Vec<_>) = match encode {
            EncodeDamage::Full => (Load::Discard, clip(&full).into_iter().collect()),
            EncodeDamage::Partial(rects) => {
                (Load::Preserve, rects.iter().filter_map(clip).collect())
            }
        };
        let encode_push = Push::Encode(EncodePush::Sdr {
            max_code: 0,
            opaque: if target_opaque { 1.0 } else { 0.0 },
        });
        let encode_draws = encode_rects
            .into_iter()
            .map(|scissor| Draw {
                pipeline: PipelineKind::Encode,
                scissor,
                push: encode_push,
                source: Some(Source::Scene),
                second: None,
            })
            .collect();
        (
            DrawPass::new(Load::Preserve, scene_draws),
            DrawPass::new(encode_load, encode_draws),
        )
    }

    /// Mixed in place by a mode of one pass, an operation's draws are those of
    /// `aero::blended`, and the draws before them stay.
    #[test]
    fn draws_blended_in_place_are_those_blended_apart() {
        let draw = |pipeline, x| Draw {
            pipeline,
            scissor: rect(x, 0, x + 1, 1),
            push: Push::Quad(QuadPush::solid([0.0; 4], RED.0)),
            source: None,
            second: None,
        };
        let blended = PipelineKind::Blended {
            base: BlendBase::Sdf,
            pass: BlendPass::Screen,
        };
        let inner = [
            draw(PipelineKind::TextureReplace, 1),
            draw(PipelineKind::Sdf, 2),
            draw(blended, 3),
            draw(PipelineKind::GlassOver, 4),
            draw(PipelineKind::GradientFill, 5),
        ];
        for (mode, opaque) in [
            (BlendMode::Add, true),
            (BlendMode::Screen, false),
            (BlendMode::Multiply, true),
        ] {
            let &[pass] = BlendPass::of(mode, opaque) else {
                panic!("{mode:?} has one pass");
            };
            for count in 0..=inner.len() {
                let before = draw(PipelineKind::Solid, 0);
                let mut draws = vec![before.clone()];
                draws.extend_from_slice(&inner[..count]);
                blend_from(&mut draws, 1, pass);
                let mut expected = vec![before];
                expected.extend(aero::blended(inner[..count].to_vec(), mode, opaque));
                assert_eq!(draws, expected, "{mode:?}, {count} draws");
            }
        }
    }

    proptest! {
        #[test]
        fn the_parts_outside_a_hole_are_those_of_subtract(
            r in any_rect(),
            hole in any_rect(),
        ) {
            let parts: Vec<_> = outside(r, Some(&hole)).into_iter().flatten().collect();
            prop_assert_eq!(parts, r.subtract(&hole));
            let whole: Vec<_> = outside(r, None).into_iter().flatten().collect();
            prop_assert_eq!(whole, [r]);
        }

        #[test]
        fn scissors_lie_in_the_pass_area_and_the_scene(
            ops in prop::collection::vec(any_op(), 0..6),
            partial in prop::collection::vec(any_rect(), 0..4),
        ) {
            let p = plan_of(&ops, EncodeDamage::Partial(partial));
            for pass in &p.passes {
                let (Pass::Scene(pass) | Pass::Encode { pass, .. }) = pass else {
                    continue;
                };
                prop_assert!(!pass.draws.is_empty());
                prop_assert_eq!(pass.area.intersection(&full()), Some(pass.area));
                for draw in &pass.draws {
                    prop_assert!(!draw.scissor.is_empty());
                    prop_assert_eq!(draw.scissor.intersection(&pass.area), Some(draw.scissor));
                }
            }
        }

        /// R1's regression: without captures and delay, the SDR plan is M1a's.
        #[test]
        fn without_captures_the_sdr_plan_is_m1as(
            ops in prop::collection::vec(any_op(), 0..6),
            encode in any_encode(),
            opaque in any::<bool>(),
        ) {
            let color = sdr();
            let spec = EncodeSpec {
                scanout: false,
                damage: &encode,
                color: &color,
                format: EncodeFormat::Rgba8,
                opaque,
                cursor: TileRead::Frame,
                warp: None,
            };
            let p = plan(&list(&ops), scene(), &[spec], |_| None, tex_size).unwrap();
            let (scene_pass, encode_pass) = m1a_plan(&ops, &encode, opaque);
            let expected: Vec<Pass> = scene_pass
                .map(Pass::Scene)
                .into_iter()
                .chain(encode_pass.map(|pass| Pass::Encode { target: 0, pass }))
                .collect();
            prop_assert_eq!(p.passes, expected);
        }
    }

    /// A display list of `before`, a capture of `region` (with backdrops `b`), `after`.
    fn captured(
        b: &mut Backdrops,
        before: &[DrawOp<u32>],
        region: Rect<i32, Framebuffer>,
        effect: BackdropEffect,
        after: impl FnOnce(&BackdropKey) -> Vec<DrawOp<u32>>,
    ) -> DisplayList<u32> {
        let mut l = list(before);
        let key = l.capture(b, scene(), region, effect);
        for op in after(&key) {
            l.record(op);
        }
        l
    }

    fn backdrop(key: &BackdropKey, dst: Rect<i32, Framebuffer>) -> DrawOp<u32> {
        DrawOp::Backdrop {
            key: key.clone(),
            dst,
            damage: vec![dst],
        }
    }

    #[test]
    fn a_capture_splits_the_scene_pass_and_the_scene_resumes() {
        let mut b = Backdrops::new();
        let below = solid(rect(0, 0, 100, 50), vec![rect(0, 0, 100, 50)]);
        let above = solid(rect(30, 30, 60, 60), vec![rect(30, 30, 60, 60)]);
        let region = rect(20, 10, 80, 40);
        let l = captured(&mut b, &[below], region, BackdropEffect::Invert, |key| {
            vec![
                backdrop(key, region),
                above.clone(),
                texture(7, texture_draw(Transform::Normal, false), true),
            ]
        });
        let p = plan_list(&l, &EncodeDamage::Full);
        assert_eq!(pass_kinds(&p), ["scene", "effect", "scene", "encode"]);
        assert_eq!(
            p.passes[1],
            Pass::Effect(EffectPass {
                capture: 0,
                area: region,
                effect: BackdropEffect::Invert,
            })
        );
        let scenes = scene_passes(&p);
        assert_eq!(scenes[0].area, rect(0, 0, 100, 50));
        assert_eq!(
            scenes[0].draws.len(),
            1,
            "only what was recorded before the capture"
        );
        assert_eq!(scenes[1].load, Load::Preserve, "the scene resumes");
        let resumed: Vec<_> = scenes[1].draws.iter().map(|d| d.pipeline).collect();
        assert_eq!(
            resumed,
            [
                PipelineKind::TextureReplace,
                PipelineKind::Solid,
                PipelineKind::TextureOver
            ]
        );
        let sources: Vec<_> = scenes[1].draws.iter().map(|d| d.source).collect();
        assert_eq!(
            sources,
            [
                Some(Source::Backdrop { op: 1 }),
                None,
                Some(Source::OpTexture {
                    op: 3,
                    filter: GpuFilter::Linear
                }),
            ],
            "sources index the whole display list, not the resumed pass"
        );
    }

    #[test]
    fn the_effect_pass_covers_the_capture_clipped_to_the_scene() {
        let mut b = Backdrops::new();
        let l = captured(
            &mut b,
            &[],
            rect(-10, 80, 50, 300),
            BackdropEffect::Copy,
            |_| Vec::new(),
        );
        let p = plan_list(&l, &EncodeDamage::Full);
        assert_eq!(
            p.passes[0],
            Pass::Effect(EffectPass {
                capture: 0,
                area: rect(0, 80, 50, 100),
                effect: BackdropEffect::Copy,
            }),
            "a capture before any operation reads the persistent scene"
        );
        assert!(matches!(p.passes[1], Pass::Encode { .. }));
    }

    fn live_fill(target: u32, backdrop: Option<BackdropKey>) -> crate::user_fill::LiveFill<u32> {
        crate::user_fill::LiveFill {
            target,
            draw: crate::user_fill::UserFillDraw {
                pipeline: crate::UserDrawKey {
                    shader: [1; 32],
                    vertex: crate::UserVertex::Plane,
                },
                size: [16.0, 16.0, 16.0, 16.0],
                time: 0.0,
                scale: 1.0,
                state: 0,
                values: crate::ops::UserValues::packed(&[], &[], crate::UserVertex::Plane).unwrap(),
            },
            backdrop,
            verdict: crate::user_fill::FillVerdict::Undecided,
        }
    }

    /// G6: a UI fill that reads its backdrop is drawn right after the effect pass of its
    /// capture (in the frame's order, before what is recorded after it), one whose capture
    /// lies outside the scene first, reading the transparent image.
    #[test]
    fn a_fill_is_drawn_right_after_its_backdrops_capture() {
        use crate::user_fill::FillSecond;
        let mut b = Backdrops::new();
        let below = solid(rect(0, 0, 100, 50), vec![rect(0, 0, 100, 50)]);
        let above = solid(rect(30, 30, 60, 60), vec![rect(30, 30, 60, 60)]);
        let region = rect(20, 10, 36, 26);
        let mut l = captured(&mut b, &[below], region, BackdropEffect::Copy, |_| {
            vec![above.clone()]
        });
        let key = l.captures[0].key.clone();
        let outside = l.capture(&mut b, scene(), rect(300, 0, 316, 16), BackdropEffect::Copy);
        l.fills.push(live_fill(1, Some(key)));
        l.fills.push(live_fill(2, Some(outside)));
        let p = plan_list(&l, &EncodeDamage::Full);
        assert_eq!(
            pass_kinds(&p),
            ["fill", "scene", "effect", "fill", "scene", "encode"]
        );
        assert_eq!(
            p.passes[0],
            Pass::Fill {
                fill: 1,
                second: FillSecond::Blank
            }
        );
        assert_eq!(
            p.passes[3],
            Pass::Fill {
                fill: 0,
                second: FillSecond::Backdrop
            }
        );
    }

    #[test]
    fn a_capture_outside_the_scene_neither_splits_nor_draws() {
        let mut b = Backdrops::new();
        let ops = [
            solid(rect(0, 0, 10, 10), vec![rect(0, 0, 10, 10)]),
            solid(rect(5, 5, 20, 20), vec![rect(5, 5, 20, 20)]),
        ];
        let region = rect(300, 0, 400, 50);
        let l = captured(&mut b, &ops[..1], region, BackdropEffect::Invert, |key| {
            vec![backdrop(key, region), ops[1].clone()]
        });
        let without = plan_of(&ops, EncodeDamage::Full);
        assert_eq!(
            plan_list(&l, &EncodeDamage::Full).passes.len(),
            without.passes.len()
        );
        let p = plan_list(&l, &EncodeDamage::Full);
        let [scene] = scene_passes(&p)[..] else {
            panic!("one scene pass: {p:?}");
        };
        let sources: Vec<_> = scene.draws.iter().map(|d| d.source).collect();
        assert_eq!(sources, [None, None], "the backdrop draws nothing");
    }

    #[test]
    fn consecutive_captures_make_consecutive_effect_passes() {
        let mut b = Backdrops::new();
        let mut l = list(&[solid(full(), vec![full()])]);
        l.capture(&mut b, scene(), rect(0, 0, 10, 10), BackdropEffect::Invert);
        l.capture(&mut b, scene(), rect(10, 0, 20, 10), BackdropEffect::Copy);
        let p = plan_list(&l, &EncodeDamage::Full);
        let effects: Vec<_> = p
            .passes
            .iter()
            .filter_map(|pass| match pass {
                Pass::Effect(e) => Some((e.capture, e.area)),
                _ => None,
            })
            .collect();
        assert_eq!(effects, [(0, rect(0, 0, 10, 10)), (1, rect(10, 0, 20, 10))]);
        assert!(matches!(
            p.passes[..],
            [
                Pass::Scene(_),
                Pass::Effect(_),
                Pass::Effect(_),
                Pass::Encode { .. }
            ]
        ));
    }

    #[test]
    fn a_backdrop_is_drawn_one_to_one_where_it_was_captured() {
        let mut b = Backdrops::new();
        let region = rect(20, 10, 80, 40);
        let l = captured(&mut b, &[], region, BackdropEffect::Invert, |key| {
            vec![DrawOp::Backdrop {
                key: key.clone(),
                dst: rect(0, 0, 60, 30),
                damage: vec![rect(10, 5, 50, 20), rect(0, 0, 200, 100)],
            }]
        });
        let p = plan_list(&l, &EncodeDamage::Full);
        let [scene] = scene_passes(&p)[..] else {
            panic!("one scene pass: {p:?}");
        };
        let scissors: Vec<_> = scene.draws.iter().map(|d| d.scissor).collect();
        assert_eq!(
            scissors,
            [rect(20, 10, 50, 20), rect(20, 10, 60, 30)],
            "damage inside dst and the captured area"
        );
        for draw in &scene.draws {
            assert_eq!(draw.pipeline, PipelineKind::TextureReplace);
            assert_eq!(draw.source, Some(Source::Backdrop { op: 0 }));
            let q = quad(draw);
            assert_eq!(q.dst, ndc(region), "the quad is the captured area");
            assert_eq!(q.color, [1.0; 4]);
            assert_eq!(uv_corners(&q), [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)]);
        }
    }

    #[test]
    fn a_backdrop_that_does_not_draw_is_left_out() {
        let mut b = Backdrops::new();
        let region = rect(20, 10, 80, 40);
        let l = captured(&mut b, &[], region, BackdropEffect::Invert, |key| {
            vec![backdrop(key, region)]
        });
        let color = sdr();
        let spec = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Full,
            color: &color,
            format: EncodeFormat::Bgra8,
            opaque: false,
            cursor: TileRead::Frame,
            warp: None,
        };
        let p = plan(&l, scene(), &[spec], |_| None, tex_size).unwrap();
        assert_eq!(scene_passes(&p), Vec::<&DrawPass>::new());
    }

    /// The delay pass of `iterations` on `area` of the scene.
    fn delay_pass(area: Rect<i32, Framebuffer>, iterations: u32) -> Pass {
        Pass::Delay(DrawPass {
            load: Load::Preserve,
            area,
            draws: vec![Draw {
                pipeline: PipelineKind::Delay,
                scissor: area,
                push: Push::Delay { iterations },
                source: None,
                second: None,
            }],
        })
    }

    #[test]
    fn the_delay_pass_comes_first_on_a_corner_of_the_scene() {
        let mut l = list(&[solid(full(), vec![full()])]);
        l.add_delay(1000).unwrap();
        l.add_delay(234).unwrap();
        let p = plan_list(&l, &EncodeDamage::Full);
        assert_eq!(p.passes[0], delay_pass(rect(0, 0, 64, 64), 1234));
        assert!(matches!(
            p.passes[1..],
            [Pass::Scene(_), Pass::Encode { .. }]
        ));
    }

    #[test]
    fn the_delay_pass_is_clipped_to_a_small_scene_and_needs_no_draws() {
        let mut l = list(&[]);
        l.add_delay(5).unwrap();
        let color = sdr();
        let spec = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Partial(Vec::new()),
            color: &color,
            format: EncodeFormat::Bgra8,
            opaque: false,
            cursor: TileRead::Frame,
            warp: None,
        };
        let small = Size::new(20, 100).unwrap();
        let p = plan(&l, small, &[spec], |_| None, tex_size).unwrap();
        assert_eq!(p.passes, [delay_pass(rect(0, 0, 20, 64), 5)]);
        let empty = Size::new(0, 0).unwrap();
        let p = plan(&l, empty, &[spec], |_| None, tex_size).unwrap();
        assert_eq!(p.passes, []);
    }

    #[test]
    fn the_delay_limit_is_40_ms_at_the_measured_rate() {
        assert_eq!(MAX_DELAY_ITERATIONS, 40 * DELAY_ITERATIONS_PER_MS);
    }

    #[test]
    fn an_effect_pass_samples_its_area_of_the_scene_one_to_one() {
        let effect = EffectPass {
            capture: 0,
            area: rect(50, 20, 150, 70),
            effect: BackdropEffect::Invert,
        };
        let pass = effect.pass(scene());
        let backdrop = rect(0, 0, 100, 50);
        assert_eq!((pass.load, pass.area), (Load::Discard, backdrop));
        let [draw] = &pass.draws[..] else {
            panic!("one draw: {pass:?}");
        };
        assert_eq!(
            (draw.pipeline, draw.scissor, draw.source),
            (PipelineKind::Invert, backdrop, Some(Source::Scene))
        );
        // The whole backdrop; its pixel (i, j) samples the scene's pixel (50 + i, 20 + j) of
        // 200x100 at its center.
        assert_eq!(
            quad(draw),
            QuadPush {
                dst: [-1.0, -1.0, 1.0, 1.0],
                color: [1.0; 4],
                uv_origin: [0.25, 0.2],
                uv_s: [0.5, 0.0],
                uv_t: [0.0, 0.5],
            }
        );
        let copy = EffectPass {
            effect: BackdropEffect::Copy,
            ..effect
        };
        let copied = copy.pass(scene());
        assert_eq!(copied.draws[0].pipeline, PipelineKind::TextureReplace);
        assert_eq!(quad(&copied.draws[0]), quad(draw), "opacity 1");
    }

    #[test]
    fn a_delay_over_the_limit_is_refused_and_leaves_the_delay() {
        let mut l = list(&[]);
        l.add_delay(MAX_DELAY_ITERATIONS - 1).unwrap();
        assert!(matches!(
            l.add_delay(2),
            Err(RenderError::DelayTooLong {
                max: MAX_DELAY_ITERATIONS
            })
        ));
        assert_eq!(l.delay, MAX_DELAY_ITERATIONS - 1);
        l.add_delay(1).unwrap();
        assert!(l.add_delay(u32::MAX).is_err(), "no overflow");
        assert_eq!(l.delay, MAX_DELAY_ITERATIONS);
    }

    #[test]
    fn a_pq_encode_into_an_8_bit_target_is_a_contract_error() {
        let color = hdr10();
        for format in [EncodeFormat::Bgra8, EncodeFormat::Rgba8] {
            let spec = EncodeSpec {
                scanout: false,
                damage: &EncodeDamage::Full,
                color: &color,
                format,
                opaque: true,
                cursor: TileRead::Frame,
                warp: None,
            };
            let p = plan(&list(&[]), scene(), &[spec], |_| None, tex_size);
            assert!(
                matches!(p, Err(ContractError::EncodeTarget)),
                "{format:?}: {p:?}"
            );
        }
    }

    /// The encode push of a full PQ frame with `color` into a 10-bit target.
    fn pq_push(color: &EncodePlan) -> Result<Push, ContractError> {
        let spec = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Full,
            color,
            format: EncodeFormat::A2r10g10b10,
            opaque: true,
            cursor: TileRead::Frame,
            warp: None,
        };
        let p = plan(&list(&[]), scene(), &[spec], |_| None, tex_size)?;
        Ok(encode_pass(&p).unwrap().draws[0].push)
    }

    /// B8-03: a reference white whose scale overflows f32 would push +∞, and the shader's
    /// 0 × ∞ is NaN where the CPU's reference encodes black as PQ(0).
    #[test]
    fn a_reference_white_beyond_f32_is_a_contract_error() {
        for white in [1e43, f64::MAX] {
            let p = pq_push(&hdr10_white(white));
            assert!(
                matches!(p, Err(ContractError::OutOfBounds { .. })),
                "{white}: {p:?}"
            );
        }
    }

    #[test]
    fn representable_reference_whites_push_their_scale() {
        for white in [0.0, 80.0, 203.0, 480.0, 10000.0] {
            let Push::Encode(EncodePush::Pq { scale, .. }) = pq_push(&hdr10_white(white)).unwrap()
            else {
                panic!("{white}: a PQ push");
            };
            assert_eq!(scale, (white / 10000.0) as f32, "{white}");
            assert!(scale.is_finite());
        }
    }

    /// A tiny reference white rounds to a scale of 0 in f32: the output is the same code as
    /// the CPU's (PQ of at most 2.7e-35 against PQ(0), well within one 10-bit step).
    #[test]
    fn a_reference_white_below_f32_pushes_a_zero_scale() {
        let Push::Encode(EncodePush::Pq { scale, .. }) = pq_push(&hdr10_white(1e-42)).unwrap()
        else {
            panic!("a PQ push");
        };
        assert_eq!(scale, 0.0);
    }

    #[test]
    fn a_pq_encode_into_a_10_bit_target_pushes_the_plan() {
        let color = hdr10();
        let params = color.pq().unwrap();
        for format in [EncodeFormat::A2r10g10b10, EncodeFormat::A2b10g10r10] {
            let spec = EncodeSpec {
                scanout: false,
                damage: &EncodeDamage::Full,
                color: &color,
                format,
                opaque: true,
                cursor: TileRead::Frame,
                warp: None,
            };
            let p = plan(&list(&[]), scene(), &[spec], |_| None, tex_size).unwrap();
            let push = encode_pass(&p).unwrap().draws[0].push;
            let row = |r: usize| {
                let m = params.matrix.0[r];
                [m[0] as f32, m[1] as f32, m[2] as f32, 0.0]
            };
            assert_eq!(
                push,
                Push::Encode(EncodePush::Pq {
                    max_code: 0,
                    matrix: [row(0), row(1), row(2)],
                    scale: (203.0f64 / 10000.0) as f32,
                    opaque: 1.0,
                }),
                "{format:?}"
            );
        }
        // BT.2087's first row, rounded to f32.
        let m = EncodePush::new(&color, false).unwrap();
        let EncodePush::Pq { matrix, opaque, .. } = m else {
            panic!("{m:?}");
        };
        assert!((matrix[0][0] - 0.6274).abs() < 1e-4 && (matrix[0][1] - 0.3293).abs() < 1e-4);
        assert_eq!(opaque, 0.0);
    }

    #[test]
    fn an_sdr_encode_into_a_10_bit_target_is_m1as_encode() {
        let color = sdr();
        let spec = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Full,
            color: &color,
            format: EncodeFormat::A2r10g10b10,
            opaque: true,
            cursor: TileRead::Frame,
            warp: None,
        };
        let p = plan(&list(&[]), scene(), &[spec], |_| None, tex_size).unwrap();
        assert_eq!(
            encode_pass(&p).unwrap().draws[0].push,
            Push::Encode(EncodePush::Sdr {
                max_code: 0,
                opaque: 1.0
            })
        );
    }

    #[test]
    fn opaque_target_encodes_alpha_one() {
        for (opaque, expected) in [(true, 1.0), (false, 0.0)] {
            let color = sdr();
            let spec = EncodeSpec {
                scanout: false,
                damage: &EncodeDamage::Full,
                color: &color,
                format: EncodeFormat::Bgra8,
                opaque,
                cursor: TileRead::Frame,
                warp: None,
            };
            let p = plan::<u32>(&list(&[]), scene(), &[spec], |_| None, tex_size).unwrap();
            assert_eq!(
                encode_pass(&p).unwrap().draws[0].push,
                Push::Encode(EncodePush::Sdr {
                    max_code: 0,
                    opaque: expected
                })
            );
        }
    }

    #[test]
    fn push_bytes_follow_the_glsl_block_layout() {
        let q = QuadPush {
            dst: [1.0, 2.0, 3.0, 4.0],
            color: [5.0, 6.0, 7.0, 8.0],
            uv_origin: [9.0, 10.0],
            uv_s: [11.0, 12.0],
            uv_t: [13.0, 14.0],
        };
        let floats = |p: Push| -> Vec<f32> {
            p.bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&c| f32::from_ne_bytes(c))
                .collect()
        };
        assert_eq!(Push::Quad(q).bytes().len(), 56);
        assert_eq!(
            floats(Push::Quad(q)),
            (1..=14).map(|v| v as f32).collect::<Vec<_>>()
        );
        // encode.frag's block: opaque, pq (a uint), scale, dither maximum, then three vec4 rows.
        let sdr = Push::Encode(EncodePush::Sdr {
            max_code: 0,
            opaque: 1.0,
        })
        .bytes();
        assert_eq!(sdr, [1.0f32.to_ne_bytes(), 0u32.to_ne_bytes()].concat());
        let pq = Push::Encode(EncodePush::Pq {
            max_code: 0,
            matrix: [
                [1.0, 2.0, 3.0, 0.0],
                [4.0, 5.0, 6.0, 0.0],
                [7.0, 8.0, 9.0, 0.0],
            ],
            scale: 10.0,
            opaque: 0.0,
        })
        .bytes();
        let words: Vec<u32> = pq
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&c| u32::from_ne_bytes(c))
            .collect();
        let f = f32::to_bits;
        assert_eq!(
            words,
            [
                f(0.0),
                1,
                f(10.0),
                0,
                f(1.0),
                f(2.0),
                f(3.0),
                0,
                f(4.0),
                f(5.0),
                f(6.0),
                0,
                f(7.0),
                f(8.0),
                f(9.0),
                0
            ]
        );
        assert_eq!(Push::Delay { iterations: 7 }.bytes(), 7u32.to_ne_bytes());
    }

    #[test]
    fn pipeline_kinds_pair_their_shaders() {
        use PipelineKind::*;
        for (kind, geometry) in [
            (Clear, Geometry::Quad),
            (Solid, Geometry::Quad),
            (TextureReplace, Geometry::Quad),
            (TextureOver, Geometry::Quad),
            (Encode, Geometry::FullscreenTriangle),
            (Invert, Geometry::Quad),
            (Delay, Geometry::FullscreenTriangle),
        ] {
            assert_eq!(kind.geometry(), geometry, "{kind:?}");
            assert_eq!(kind.vertex_spirv()[0], 0x0723_0203, "{kind:?}");
            assert_eq!(kind.fragment_spirv()[0], 0x0723_0203, "{kind:?}");
        }
        assert_eq!(Clear.fragment_spirv(), Solid.fragment_spirv());
        assert_eq!(
            TextureReplace.fragment_spirv(),
            TextureOver.fragment_spirv()
        );
        assert_ne!(Solid.fragment_spirv(), TextureOver.fragment_spirv());
        assert_ne!(Solid.vertex_spirv(), Encode.vertex_spirv());
        assert_eq!(Invert.vertex_spirv(), TextureReplace.vertex_spirv());
        assert_eq!(Delay.vertex_spirv(), Encode.vertex_spirv());
        let fragments: Vec<_> = all_pipeline_kinds()
            .iter()
            .map(|k| k.fragment_spirv())
            .collect();
        for kind in [Invert, Delay] {
            let same = fragments
                .iter()
                .filter(|&&f| f == kind.fragment_spirv())
                .count();
            assert_eq!(same, 1, "{kind:?} has a fragment stage of its own");
        }
    }

    #[test]
    fn effects_write_and_the_delay_blends_nothing_into_the_scene() {
        use PipelineKind::*;
        let blends = [Invert, TextureReplace, Delay].map(PipelineKind::blend);
        assert_eq!(
            blends,
            [Blend::Replace, Blend::Replace, Blend::PremultipliedOver]
        );
    }

    /// Every pipeline kind; the match stops compiling when a kind is added.
    fn all_pipeline_kinds() -> Vec<PipelineKind> {
        use PipelineKind::*;
        let mut all = vec![
            Clear,
            Solid,
            TextureReplace,
            TextureOver,
            Encode,
            Invert,
            Delay,
            Plane,
            Crossfade,
            Sdf,
            Mesh,
            BoundedLoop,
            TextureColorReplace,
            TextureColorOver,
            PlaneColor,
            CrossfadeAdapt,
            MeshAdapt,
            BlurDown,
            GlassOver,
            GlassReplace,
            MeshGlass,
            GradientFill,
            ImageFill,
            Sky,
            ScanoutTexture,
            EncodeCorrected,
            ScanoutTextureCorrected,
        ];
        for base in BlendBase::ALL {
            for pass in BlendPass::ALL {
                all.push(Blended { base, pass });
            }
        }
        for &kind in &all {
            match kind {
                Clear
                | Solid
                | TextureReplace
                | TextureOver
                | Encode
                | Invert
                | Delay
                | Plane
                | Crossfade
                | Sdf
                | Mesh
                | BoundedLoop
                | TextureColorReplace
                | TextureColorOver
                | PlaneColor
                | CrossfadeAdapt
                | MeshAdapt
                | BlurDown
                | GlassOver
                | GlassReplace
                | MeshGlass
                | GradientFill
                | ImageFill
                | Sky
                | ScanoutTexture
                | EncodeCorrected
                | ScanoutTextureCorrected
                | Blended { .. } => {}
                // A user pipeline is the frame's lookup's, not the renderer's.
                User(_) => {}
            }
        }
        all
    }

    /// The blend modes' pipelines draw their base's shaders with their pass's blending
    /// (m6-plan 4.3a); the Aero pipelines draw on quads and planes, the halving replaces,
    /// the glass and the paint blend over (and the glass replaces as a backdrop).
    #[test]
    fn blended_pipelines_draw_their_base_with_their_blending() {
        use PipelineKind::*;
        for base in BlendBase::ALL {
            for pass in BlendPass::ALL {
                let kind = Blended { base, pass };
                let over = base.over();
                assert_eq!(kind.vertex_spirv(), over.vertex_spirv(), "{kind:?}");
                assert_eq!(kind.fragment_spirv(), over.fragment_spirv(), "{kind:?}");
                assert_eq!(kind.geometry(), over.geometry(), "{kind:?}");
                assert_eq!(kind.blend(), pass.blend(), "{kind:?}");
                assert_eq!(over.blend(), Blend::PremultipliedOver, "{over:?}");
            }
        }
        assert_eq!(BlurDown.blend(), Blend::Replace);
        assert_eq!(GlassReplace.blend(), Blend::Replace);
        assert_eq!(GlassOver.blend(), Blend::PremultipliedOver);
        assert_eq!(GradientFill.blend(), Blend::PremultipliedOver);
        assert_eq!(ImageFill.blend(), Blend::PremultipliedOver);
        assert_eq!(GlassOver.fragment_spirv(), GlassReplace.fragment_spirv());
        assert_eq!(GlassOver.vertex_spirv(), Sdf.vertex_spirv());
        assert_eq!(GradientFill.vertex_spirv(), Sdf.vertex_spirv());
        assert_eq!(ImageFill.vertex_spirv(), Sdf.vertex_spirv());
        assert_eq!(BlurDown.vertex_spirv(), TextureReplace.vertex_spirv());
    }

    /// The bounded loop draws its loop like the delay, with a fragment stage of its own, and
    /// replaces its target (one of its own, not the scene).
    #[test]
    fn the_bounded_loop_pairs_its_shaders() {
        use PipelineKind::*;
        assert_eq!(BoundedLoop.geometry(), Geometry::FullscreenTriangle);
        assert_eq!(BoundedLoop.blend(), Blend::Replace);
        assert_eq!(BoundedLoop.vertex_spirv(), Delay.vertex_spirv());
        let same = all_pipeline_kinds()
            .iter()
            .filter(|k| k.fragment_spirv() == BoundedLoop.fragment_spirv())
            .count();
        assert_eq!(same, 1, "a fragment stage of its own");
    }

    #[test]
    fn pipeline_shader_pairs_satisfy_gpu_contract() {
        for kind in all_pipeline_kinds() {
            koke_gpu::testing::check_shader_pair(kind.vertex_spirv(), kind.fragment_spirv())
                .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            let (vertex, fragment) = kind.shaders();
            assert_eq!(vertex.words(), kind.vertex_spirv(), "{kind:?}");
            assert_eq!(fragment.words(), kind.fragment_spirv(), "{kind:?}");
        }
    }

    fn frect(l: f64, t: f64, r: f64, b: f64) -> Rect<f64, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    /// The whole 20x10 texture of `tex_size`, unturned.
    fn whole_texture() -> Sampling {
        Sampling {
            src: Rect::from_edges(0.0, 0.0, 20.0, 10.0).unwrap(),
            uv_transform: Transform::Normal,
            y_invert: false,
        }
    }

    fn plane_op(place: PlanePlace, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<u32> {
        DrawOp::Plane {
            tex: 7,
            draw: PlaneDraw {
                sampling: whole_texture(),
                place,
                tint: Premultiplied([0.5; 4]),
                filter: Filter::Linear,
                color: Default::default(),
            },
            damage,
        }
    }

    fn plane_push(draw: &Draw) -> PlanePush {
        match draw.push {
            Push::Plane(p) => p,
            Push::Crossfade(c) => c.plane,
            _ => panic!("not a plane: {draw:?}"),
        }
    }

    /// Clip coordinates of scene point (x, y) on the 200x100 scene, at w = 1.
    fn clip(x: f64, y: f64) -> [f32; 4] {
        [(x / 100.0 - 1.0) as f32, (y / 50.0 - 1.0) as f32, 0.0, 1.0]
    }

    fn assert_close4(actual: [f32; 4], expected: [f32; 4], what: &str) {
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() < 1e-5, "{what}: {actual:?} != {expected:?}");
        }
    }

    #[test]
    fn plane_and_shape_push_bytes_follow_the_glsl_block_layout() {
        let words = |bytes: &[u8]| -> Vec<u32> {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|&c| u32::from_ne_bytes(c))
                .collect()
        };
        let f = |v: u32| (v as f32).to_bits();
        let quad = PlaneQuad {
            corners: [
                [1.0, 2.0, 3.0, 4.0],
                [5.0, 6.0, 7.0, 8.0],
                [9.0, 10.0, 11.0, 12.0],
                [13.0, 14.0, 15.0, 16.0],
            ],
            drawn: [17.0, 18.0, 19.0, 20.0],
        };
        let plane = PlanePush {
            quad,
            plane: [21.0, 22.0, 23.0, 24.0],
            radii: [25.0, 26.0, 27.0, 28.0],
            tint: [29.0, 30.0, 31.0, 32.0],
            uv: [[33.0, 34.0], [35.0, 36.0], [37.0, 38.0]],
        };
        // plane.frag: four vec4 corners, the drawn quad, plane, radii, tint (vec4 each, from
        // byte 0), then uv_origin, uv_s, uv_t (vec2) from byte 128: 152 bytes.
        let bytes = Push::Plane(plane).bytes();
        assert_eq!(bytes.len(), 152);
        assert_eq!(words(&bytes), (1..=38).map(f).collect::<Vec<_>>());
        // crossfade.frag: the same, then uv2_origin, uv2_s, uv2_t from byte 152 and t at 176.
        let crossfade = Push::Crossfade(CrossfadePush {
            plane,
            uv2: [[39.0, 40.0], [41.0, 42.0], [43.0, 44.0]],
            t: 45.0,
        })
        .bytes();
        assert_eq!(crossfade.len(), 180);
        assert_eq!(words(&crossfade), (1..=45).map(f).collect::<Vec<_>>());
        // sdf.frag: the quad, color, rect, radii, cut_rect, cut_radii (vec4 each), then width
        // and sigma (float) at 160 and 164, kind and cut (uint) at 168 and 172, and the clip
        // (vec4) at 176: 192 bytes.
        let sdf = Push::Sdf(SdfPush {
            quad,
            color: [21.0, 22.0, 23.0, 24.0],
            rect: [25.0, 26.0, 27.0, 28.0],
            radii: [29.0, 30.0, 31.0, 32.0],
            cut_rect: [33.0, 34.0, 35.0, 36.0],
            cut_radii: [37.0, 38.0, 39.0, 40.0],
            width: 41.0,
            sigma: 42.0,
            kind: SdfPush::SHADOW,
            cut: 1,
            clip: [43.0, 44.0, 45.0, 46.0],
        })
        .bytes();
        assert_eq!(sdf.len(), 192);
        let mut expected: Vec<u32> = (1..=42).map(f).collect();
        expected.extend([2, 1]);
        expected.extend((43..=46).map(f));
        assert_eq!(words(&sdf), expected);
    }

    #[test]
    fn an_identity_plane_on_whole_pixels_draws_a_pixel_past_its_edge() {
        let place = PlanePlace::at(frect(10.0, 20.0, 50.0, 30.0));
        let pass = scene_pass(&[plane_op(place, vec![full()])]);
        let [draw] = &pass.draws[..] else {
            panic!("one draw: {pass:?}");
        };
        assert_eq!(draw.pipeline, PipelineKind::Plane);
        assert_eq!(draw.scissor, rect(9, 19, 51, 31));
        assert_eq!(
            draw.source,
            Some(Source::OpTexture {
                op: 0,
                filter: GpuFilter::Linear
            })
        );
        assert_eq!(draw.second, None);
        let push = plane_push(draw);
        let corners = [(9.0, 19.0), (51.0, 19.0), (9.0, 31.0), (51.0, 31.0)];
        for (c, (x, y)) in push.quad.corners.iter().zip(corners) {
            assert_close4(*c, clip(x, y), "corner");
        }
        assert_eq!(push.quad.drawn, [9.0, 19.0, 51.0, 31.0]);
        assert_eq!(push.plane, [10.0, 20.0, 50.0, 30.0]);
        assert_eq!(push.radii, [0.0; 4]);
        assert_eq!(push.tint, [0.5; 4]);
        assert_eq!(push.uv, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    }

    #[test]
    fn a_plane_is_drawn_only_within_its_damage() {
        let place = PlanePlace::at(frect(10.5, 20.0, 50.0, 30.25));
        let pass = scene_pass(&[plane_op(
            place,
            vec![rect(0, 0, 30, 100), rect(45, 25, 80, 26)],
        )]);
        let scissors: Vec<_> = pass.draws.iter().map(|d| d.scissor).collect();
        assert_eq!(scissors, [rect(9, 19, 30, 32), rect(45, 25, 51, 26)]);
    }

    #[test]
    fn plane_radii_are_fitted_to_the_plane() {
        let mut place = PlanePlace::at(frect(0.0, 0.0, 40.0, 10.0));
        place.radii = CornerRadii([3.0, 100.0, f64::NAN, -2.0]);
        let pass = scene_pass(&[plane_op(place, vec![full()])]);
        assert_eq!(plane_push(&pass.draws[0]).radii, [3.0, 5.0, 0.0, 0.0]);
    }

    #[test]
    fn a_plane_that_does_not_project_draws_nothing() {
        let plane = frect(10.0, 10.0, 50.0, 30.0);
        let behind = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.05, 0.0, 1.0]]);
        let edge_on = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 0.0, 20.0], [0.0, 0.0, 1.0]]);
        let nan = Homography::from_rows([[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
        for (what, transform) in [("near plane", behind), ("edge-on", edge_on), ("NaN", nan)] {
            let place = PlanePlace {
                plane,
                transform,
                radii: CornerRadii::SQUARE,
            };
            let p = plan_of(&[plane_op(place, vec![full()])], EncodeDamage::Full);
            assert!(scene_passes(&p).is_empty(), "{what}: {p:?}");
        }
        let empty = PlanePlace::at(frect(10.0, 10.0, 10.0, 30.0));
        let p = plan_of(&[plane_op(empty, vec![full()])], EncodeDamage::Full);
        assert!(scene_passes(&p).is_empty());
    }

    /// The plane of switcher's corner: 60 wide turned 30 degrees about its center line,
    /// seen from 300 units away.
    fn tilted_place() -> PlanePlace {
        use koke_geom::Projective;
        let transform = Projective::<Framebuffer, Framebuffer>::translation(-80.0, -50.0, 0.0)
            .then(&Projective::rotation_y(std::f64::consts::FRAC_PI_6))
            .then(&Projective::perspective(300.0))
            .then(&Projective::translation(80.0, 50.0, 0.0))
            .plane();
        PlanePlace {
            plane: frect(50.0, 30.0, 110.0, 70.0),
            transform,
            radii: CornerRadii::uniform(4.0),
        }
    }

    /// The w of the corners, up to the one factor the pushed map is scaled by.
    #[test]
    fn a_perspective_plane_pushes_the_w_of_its_corners() {
        let place = tilted_place();
        let pass = scene_pass(&[plane_op(place, vec![full()])]);
        let push = plane_push(&pass.draws[0]);
        let largest = place
            .transform
            .rows()
            .iter()
            .flatten()
            .fold(0.0_f64, |m, v| m.max(v.abs()));
        let [l, t, r, b] = push.quad.drawn.map(f64::from);
        assert!(
            l < 50.0 && r > 110.0 && t < 30.0 && b > 70.0,
            "grown: {:?}",
            push.quad.drawn
        );
        for (c, (x, y)) in push
            .quad
            .corners
            .iter()
            .zip([(l, t), (r, t), (l, b), (r, b)])
        {
            let [hx, hy, hw] = place.transform.homogeneous(Point::new(x, y));
            assert!(
                (f64::from(c[3]) - hw / largest).abs() < 1e-5,
                "w {c:?} {hw} / {largest}"
            );
            // On the scene, the corner lands where the homography maps it.
            let ndc = [
                f64::from(c[0]) / f64::from(c[3]),
                f64::from(c[1]) / f64::from(c[3]),
            ];
            let expected = clip(hx / hw, hy / hw);
            assert!(
                (ndc[0] - f64::from(expected[0])).abs() < 1e-5,
                "{ndc:?} {expected:?}"
            );
            assert!(
                (ndc[1] - f64::from(expected[1])).abs() < 1e-5,
                "{ndc:?} {expected:?}"
            );
        }
        assert!(
            push.quad.corners.iter().any(|c| c[3] != 1.0),
            "a perspective"
        );
        // The scissor holds the projected plane and a pixel.
        let projected = place.transform.project(place.plane).unwrap().bounds();
        let s = pass.draws[0].scissor.to_f64();
        assert!(s.left() <= projected.left() - 1.0 && s.right() >= projected.right() + 1.0);
        assert!(s.top() <= projected.top() - 1.0 && s.bottom() >= projected.bottom() + 1.0);
    }

    /// A homography is the same map at any scale: one whose entries pass `f32`'s range
    /// draws as its scaled-down self, with every value pushed finite (CP-M4-2 K1-3).
    #[test]
    fn a_homography_scaled_past_f32_draws_as_itself() {
        use koke_geom::Homography;
        let plane = frect(50.0, 30.0, 110.0, 70.0);
        let place = |transform| PlanePlace {
            plane,
            transform,
            radii: CornerRadii::SQUARE,
        };
        let huge = Homography::from_rows([[1e40, 0.0, 0.0], [0.0, 1e40, 0.0], [0.0, 0.0, 1e40]]);
        let pass = scene_pass(&[plane_op(place(huge), vec![full()])]);
        let push = plane_push(&pass.draws[0]);
        assert!(
            push.quad.corners.iter().flatten().all(|v| v.is_finite()),
            "{push:?}"
        );
        let identity = scene_pass(&[plane_op(place(Homography::identity()), vec![full()])]);
        assert_eq!(push, plane_push(&identity.draws[0]));
    }

    #[test]
    fn a_shrunk_plane_grows_by_a_screen_pixel_in_its_own_units() {
        let place = PlanePlace {
            plane: frect(0.0, 0.0, 100.0, 50.0),
            transform: Affine2::scaling(0.5, 0.25)
                .then(&Affine2::rotation(0.3))
                .then(&Affine2::translation(40.0, 30.0))
                .homography(),
            radii: CornerRadii::SQUARE,
        };
        let pass = scene_pass(&[plane_op(place, vec![full()])]);
        // A pixel spans 4 units down the plane, where it shrinks the most.
        let drawn = plane_push(&pass.draws[0]).quad.drawn;
        assert_close4(drawn, [-4.0, -4.0, 104.0, 54.0], "drawn");
    }

    #[test]
    fn a_crossfade_samples_the_old_texture_at_binding_0_and_the_new_at_binding_1() {
        let mut new = whole_texture();
        new.src = Rect::from_edges(10.0, 0.0, 20.0, 10.0).unwrap();
        new.y_invert = true;
        let op = DrawOp::Crossfade {
            old: 1,
            new: 2,
            draw: CrossfadeDraw {
                old: whole_texture(),
                new,
                place: PlanePlace::at(frect(10.0, 10.0, 30.0, 20.0)),
                t: 1.5,
                tint: Premultiplied([1.0; 4]),
                filter: Filter::Nearest,
                adapt: None,
            },
            damage: vec![full()],
        };
        let pass = scene_pass(&[op]);
        let [draw] = &pass.draws[..] else {
            panic!("one draw: {pass:?}");
        };
        assert_eq!(draw.pipeline, PipelineKind::Crossfade);
        let filter = GpuFilter::Nearest;
        assert_eq!(draw.source, Some(Source::OpTexture { op: 0, filter }));
        assert_eq!(draw.second, Some(Source::OpNewTexture { op: 0, filter }));
        let Push::Crossfade(push) = draw.push else {
            panic!("{draw:?}");
        };
        assert_eq!(push.t, 1.0, "clamped");
        assert_eq!(push.plane.uv, [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        assert_eq!(push.uv2, [[0.5, 1.0], [0.5, 0.0], [0.0, -1.0]]);
    }

    #[test]
    fn a_shadow_is_drawn_three_sigmas_and_a_pixel_around_its_shape() {
        let shape = RoundedRect {
            rect: frect(50.0, 40.0, 100.0, 70.0),
            radii: CornerRadii::uniform(100.0),
        };
        let op = DrawOp::Sdf {
            shape: SdfShape::Shadow {
                shape,
                sigma: 3.5,
                color: Premultiplied([0.0, 0.0, 0.0, 0.44]),
                cutout: Some(shape),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![full()],
        };
        let pass = scene_pass(&[op]);
        let [draw] = &pass.draws[..] else {
            panic!("one draw: {pass:?}");
        };
        assert_eq!(draw.pipeline, PipelineKind::Sdf);
        assert_eq!(draw.source, None);
        // 3 sigmas is 10.5, rounded up to 11, and a pixel: 12; and the quad's own pixel.
        assert_eq!(draw.scissor, rect(37, 27, 113, 83));
        let Push::Sdf(push) = draw.push else {
            panic!("{draw:?}");
        };
        assert_eq!(push.kind, SdfPush::SHADOW);
        assert_eq!(push.cut, 1);
        assert_eq!(push.sigma, 3.5);
        assert_eq!(push.rect, [50.0, 40.0, 100.0, 70.0]);
        assert_eq!(push.radii, [15.0; 4], "fitted to the shorter side");
        assert_eq!(push.cut_rect, push.rect);
        assert_eq!(push.cut_radii, push.radii);
        assert_eq!(push.color, [0.0, 0.0, 0.0, 0.44]);
        assert_eq!(push.quad.drawn, [37.0, 27.0, 113.0, 83.0]);
    }

    #[test]
    fn a_border_is_not_drawn_in_its_hole() {
        let op = DrawOp::Sdf {
            shape: SdfShape::Border {
                shape: RoundedRect {
                    rect: frect(10.0, 10.0, 110.0, 70.0),
                    radii: CornerRadii::SQUARE,
                },
                width: 3.0,
                color: Premultiplied([1.0; 4]),
            },
            map: Homography::identity(),
            clip: None,
            damage: vec![rect(0, 0, 60, 100), rect(60, 0, 200, 100)],
        };
        let pass = scene_pass(&[op]);
        let scissors: Vec<_> = pass.draws.iter().map(|d| d.scissor).collect();
        // The bounds (8, 8, 112, 72) of each damage rectangle, less the hole (14, 14, 106,
        // 66): above, below, then left or right of it.
        assert_eq!(
            scissors,
            [
                rect(8, 8, 60, 14),
                rect(8, 66, 60, 72),
                rect(8, 14, 14, 66),
                rect(60, 8, 112, 14),
                rect(60, 66, 112, 72),
                rect(106, 14, 112, 66),
            ]
        );
    }

    #[test]
    fn shapes_push_their_kind_and_widths() {
        let shape = RoundedRect {
            rect: frect(10.0, 10.0, 20.0, 20.0),
            radii: CornerRadii::SQUARE,
        };
        let color = Premultiplied([1.0; 4]);
        let cases = [
            (SdfShape::Fill { shape, color }, SdfPush::FILL, 0.0),
            (
                SdfShape::Border {
                    shape,
                    width: 3.0,
                    color,
                },
                SdfPush::BORDER,
                3.0,
            ),
            (
                SdfShape::Segment {
                    from: Point::new(10.0, 10.0),
                    to: Point::new(30.0, 15.0),
                    width: 2.0,
                    color,
                },
                SdfPush::SEGMENT,
                2.0,
            ),
        ];
        for (shape, kind, width) in cases {
            let pass = scene_pass(&[DrawOp::Sdf {
                shape,
                map: Homography::identity(),
                clip: None,
                damage: vec![full()],
            }]);
            let Push::Sdf(push) = pass.draws[0].push else {
                panic!("{pass:?}");
            };
            assert_eq!(
                (push.kind, push.width, push.cut),
                (kind, width, 0),
                "{shape:?}"
            );
        }
        let segment = SdfShape::Segment {
            from: Point::new(10.0, 10.0),
            to: Point::new(30.0, 15.0),
            width: 2.0,
            color,
        };
        let pass = scene_pass(&[DrawOp::Sdf {
            shape: segment,
            map: Homography::identity(),
            clip: None,
            damage: vec![full()],
        }]);
        let Push::Sdf(push) = pass.draws[0].push else {
            panic!("{pass:?}");
        };
        assert_eq!(push.rect, [10.0, 10.0, 30.0, 15.0]);
        assert_eq!(pass.draws[0].scissor, rect(7, 7, 33, 18));
    }

    /// m4-plan E16: a shape under a map (a window wrot turns) is drawn on its mapped quad,
    /// with its own coordinates across it, its scissor the mapped bounds; it cuts no hole.
    #[test]
    fn a_mapped_shape_draws_on_its_mapped_quad() {
        let border = SdfShape::Border {
            shape: RoundedRect {
                rect: frect(20.0, 20.0, 40.0, 40.0),
                radii: CornerRadii::SQUARE,
            },
            width: 3.0,
            color: Premultiplied([1.0; 4]),
        };
        let turn = Affine2::rotation(std::f64::consts::FRAC_PI_2)
            .about(Point::new(30.0, 30.0))
            .homography();
        let pass = scene_pass(&[DrawOp::Sdf {
            shape: border,
            map: turn,
            clip: None,
            damage: vec![full()],
        }]);
        assert_eq!(pass.draws.len(), 1, "no hole cut: {pass:?}");
        let Push::Sdf(push) = pass.draws[0].push else {
            panic!("{pass:?}");
        };
        assert_eq!(push.rect, [20.0, 20.0, 40.0, 40.0], "in its own units");
        assert_eq!(
            push.quad.drawn,
            [18.0, 18.0, 42.0, 42.0],
            "its bounds and the quad's pixel around them"
        );
        let straight = scene_pass(&[DrawOp::Sdf {
            shape: border,
            map: Homography::identity(),
            clip: None,
            damage: vec![full()],
        }]);
        let Push::Sdf(unturned) = straight.draws[0].push else {
            panic!("{straight:?}");
        };
        assert_ne!(push.quad.corners, unturned.quad.corners, "turned a quarter");
        // The pushed corners are homogeneous, scaled by the map's largest entry (CP-M4-2's
        // K1-3): compared where they land.
        let landed = |corners: [[f32; 4]; 4]| {
            let mut landed = corners
                .map(|[x, y, _, w]| [((x / w) * 1e4).round() / 1e4, ((y / w) * 1e4).round() / 1e4]);
            landed.sort_by(|a, b| a.partial_cmp(b).unwrap());
            landed
        };
        assert_eq!(
            landed(push.quad.corners),
            landed(unturned.quad.corners),
            "a square turned a quarter covers itself"
        );
        let scissor = pass.draws[0].scissor;
        assert_eq!(
            scissor.intersection(&rect(19, 19, 41, 41)),
            Some(rect(19, 19, 41, 41))
        );
    }

    /// m4-plan E12: a shape on a cube's face pushes its clip (in its own units; none is an
    /// empty one, left past right) and is drawn on its bounds' quad within the clip,
    /// projected with its perspective (the corners' `w`), its scissor the projected bounds;
    /// its block is the 176 bytes before and the clip (192).
    #[test]
    fn a_projected_shape_pushes_its_clip_and_draws_its_projected_quad() {
        let fill = SdfShape::Fill {
            shape: RoundedRect {
                rect: frect(20.0, 20.0, 60.0, 60.0),
                radii: CornerRadii::SQUARE,
            },
            color: Premultiplied([1.0; 4]),
        };
        let plain = scene_pass(&[DrawOp::Sdf {
            shape: fill,
            map: Homography::identity(),
            clip: None,
            damage: vec![full()],
        }]);
        let Push::Sdf(push) = plain.draws[0].push else {
            panic!("{plain:?}");
        };
        assert_eq!(push.clip, [0.0, 0.0, -1.0, -1.0], "no clip");
        assert_eq!(Push::Sdf(push).bytes().len(), 192);
        let tilt = Homography::from_rows([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.005, 0.0, 1.0]]);
        let clip = frect(0.0, 0.0, 40.0, 100.0);
        let pass = scene_pass(&[DrawOp::Sdf {
            shape: fill,
            map: tilt,
            clip: Some(clip),
            damage: vec![full()],
        }]);
        let [draw] = &pass.draws[..] else {
            panic!("one draw: {pass:?}");
        };
        let Push::Sdf(push) = draw.push else {
            panic!("{draw:?}");
        };
        assert_eq!(push.clip, [0.0, 0.0, 40.0, 100.0]);
        assert_eq!(push.rect, [20.0, 20.0, 60.0, 60.0], "in its own units");
        assert!(
            push.quad.drawn[2] <= 42.0,
            "within the clip: {:?}",
            push.quad.drawn
        );
        assert!(push.quad.drawn[0] <= 19.0, "{:?}", push.quad.drawn);
        let w: Vec<f32> = push.quad.corners.iter().map(|c| c[3]).collect();
        assert!(w[1] > w[0] && w[3] > w[2], "the far side is farther: {w:?}");
        // 40 / (1 + 0.2) = 33.3, and a pixel.
        assert!(draw.scissor.right() <= 35, "{:?}", draw.scissor);
        assert!(draw.scissor.right() >= 34, "{:?}", draw.scissor);
    }

    /// m4-plan E18: a warped encode (the frame's post-processing) reads the whole scene,
    /// whatever its damage, through the warp's push constants and filter; the cursor tile's
    /// draws keep their place.
    #[test]
    fn a_warped_encode_reads_the_whole_scene_through_its_warp() {
        let color = sdr();
        let damage = EncodeDamage::Partial(vec![rect(1, 1, 5, 5)]);
        let warp = Warp::Zoom {
            center: Point::new(20.0, 10.0),
            factor: 3.0,
            filter: Filter::Nearest,
        };
        let spec = EncodeSpec {
            scanout: false,
            damage: &damage,
            color: &color,
            format: EncodeFormat::Bgra8,
            opaque: false,
            cursor: TileRead::None,
            warp: Some(warp),
        };
        let p = plan(&list(&[]), scene(), &[spec], |_| None, tex_size).unwrap();
        let Some(Pass::Encode { pass, .. }) = p.passes.last() else {
            panic!("{p:?}");
        };
        assert_eq!(pass.load, Load::Discard);
        assert_eq!(pass.draws.len(), 1);
        let draw = &pass.draws[0];
        assert_eq!(draw.scissor, Rect::from_size(scene()));
        assert_eq!(
            draw.source,
            Some(Source::WarpedScene {
                filter: GpuFilter::Nearest
            })
        );
        let Push::EncodeWarped { warp: pushed, .. } = draw.push else {
            panic!("{draw:?}");
        };
        assert_eq!(
            pushed,
            WarpPush {
                kind: WarpPush::ZOOM,
                center: [20.0, 10.0],
                a: 3.0,
                b: 0.0,
            }
        );
        let bytes = draw.push.bytes();
        assert_eq!(bytes.len(), 92, "up to the lens's zoom");
        assert_eq!(&bytes[72..76], &WarpPush::ZOOM.to_ne_bytes());
        assert_eq!(&bytes[80..84], &20.0f32.to_ne_bytes());
    }

    #[test]
    fn a_shape_without_bounds_draws_nothing() {
        let shape = RoundedRect {
            rect: frect(10.0, 10.0, 20.0, 20.0),
            radii: CornerRadii::SQUARE,
        };
        let color = Premultiplied([1.0; 4]);
        for shape in [
            SdfShape::Border {
                shape,
                width: 0.0,
                color,
            },
            SdfShape::Shadow {
                shape,
                sigma: f64::NAN,
                color,
                cutout: None,
            },
            SdfShape::Fill {
                shape: RoundedRect {
                    rect: frect(10.0, 10.0, 10.0, 20.0),
                    radii: CornerRadii::SQUARE,
                },
                color,
            },
        ] {
            let p = plan_of(
                &[DrawOp::Sdf {
                    shape,
                    map: Homography::identity(),
                    clip: None,
                    damage: vec![full()],
                }],
                EncodeDamage::Full,
            );
            assert!(scene_passes(&p).is_empty(), "{shape:?}");
        }
    }

    #[test]
    fn a_mipmapped_texture_is_sampled_with_the_mipmap_filter() {
        let mut draw = texture_draw(Transform::Normal, false);
        draw.filter = Filter::LinearMipmap;
        let pass = scene_pass(&[texture(3, draw, true)]);
        assert_eq!(
            pass.draws[0].source,
            Some(Source::OpTexture {
                op: 0,
                filter: GpuFilter::LinearMipmap
            })
        );
    }

    /// `ops` of the scene, then the cursor `cursor` over `region`.
    fn with_cursor(
        ops: &[DrawOp<u32>],
        region: Rect<i32, Framebuffer>,
        cursor: Vec<DrawOp<u32>>,
    ) -> DisplayList<u32> {
        let mut list = list(ops);
        list.draw_cursor(scene(), region, cursor);
        list
    }

    fn cursor_pass(p: &FramePlan) -> Option<&CursorPass> {
        p.passes.iter().find_map(|pass| match pass {
            Pass::Cursor(c) => Some(c),
            _ => None,
        })
    }

    fn pass_kinds(p: &FramePlan) -> Vec<&'static str> {
        p.passes
            .iter()
            .map(|pass| match pass {
                Pass::Delay(_) => "delay",
                Pass::Scene(_) => "scene",
                Pass::Effect(_) => "effect",
                Pass::Blur(_) => "blur",
                Pass::Cursor(_) => "cursor",
                Pass::Cover(_) => "cover",
                Pass::Fill { .. } => "fill",
                Pass::Encode { .. } => "encode",
                Pass::Direct { .. } => "direct",
                Pass::Scanout { .. } => "scanout",
            })
            .collect()
    }

    /// The cursor's texture: 24x24 drawn 1:1 over `dst`, blended.
    fn cursor_texture(dst: Rect<i32, Framebuffer>) -> DrawOp<u32> {
        let draw = TextureDraw {
            src: Rect::from_edges(0.0, 0.0, 24.0, 24.0).unwrap(),
            dst,
            uv_transform: Transform::Normal,
            y_invert: false,
            alpha: 1.0,
            filter: Filter::Nearest,
            color: Default::default(),
            added_rows: 0,
        };
        DrawOp::Texture {
            tex: 7,
            draw,
            damage: vec![dst],
            blend: true,
        }
    }

    /// `r` in normalized device coordinates of a 64x64 tile.
    fn tile_ndc(r: Rect<i32, Framebuffer>) -> [f32; 4] {
        let c = |v: i32| (f64::from(v) / 32.0 - 1.0) as f32;
        [c(r.left()), c(r.top()), c(r.right()), c(r.bottom())]
    }

    /// The encode draws of `p` that read the cursor tile.
    fn tile_encodes(p: &FramePlan) -> Vec<&Draw> {
        encode_pass(p)
            .map(|e| e.draws.iter())
            .into_iter()
            .flatten()
            .filter(|d| d.source == Some(Source::CursorTile))
            .collect()
    }

    /// ADR-010 decision 7: after the scene, the cursor pass copies the cursor's region of
    /// the scene 1:1 into the tile and draws the cursor over it in the tile's coordinates;
    /// the encode writes the scene, then the tile over the region.
    #[test]
    fn a_cursor_is_composited_in_its_tile_and_encoded_over_the_scene() {
        let region = rect(30, 20, 54, 44);
        let list = with_cursor(
            &[solid(full(), vec![full()])],
            region,
            vec![cursor_texture(region)],
        );

        let p = plan_list(&list, &EncodeDamage::Full);

        assert_eq!(pass_kinds(&p), ["scene", "cursor", "encode"]);
        let cursor = cursor_pass(&p).unwrap();
        assert_eq!(cursor.tile, Size::new(64, 64).unwrap());
        assert_eq!(cursor.origin, Point::new(30, 20));
        let local = rect(0, 0, 24, 24);
        assert_eq!(cursor.pass.load, Load::Discard);
        assert_eq!(cursor.pass.area, local);
        let [copy, over] = &cursor.pass.draws[..] else {
            panic!("the copy and the cursor: {cursor:?}");
        };
        assert_eq!(copy.pipeline, PipelineKind::TextureReplace);
        assert_eq!(copy.source, Some(Source::Scene));
        assert_eq!(copy.scissor, local);
        assert_eq!(
            quad(copy),
            QuadPush {
                dst: tile_ndc(local),
                color: [1.0; 4],
                uv_origin: [0.15, 0.2],
                uv_s: [0.12, 0.0],
                uv_t: [0.0, 0.24],
            }
        );
        assert_eq!(over.pipeline, PipelineKind::TextureOver);
        assert_eq!(
            over.source,
            Some(Source::OpTexture {
                op: 0,
                filter: GpuFilter::Nearest
            })
        );
        assert_eq!(over.scissor, local);
        assert_eq!(quad(over).dst, tile_ndc(local));
        assert_eq!(quad(over).uv_origin, [0.0, 0.0]);

        let encode = encode_pass(&p).unwrap();
        let sources: Vec<_> = encode.draws.iter().map(|d| d.source).collect();
        assert_eq!(sources, [Some(Source::Scene), Some(Source::CursorTile)]);
        let tile = &encode.draws[1];
        assert_eq!(tile.pipeline, PipelineKind::Encode);
        assert_eq!(tile.scissor, region);
        assert_eq!(
            tile.push,
            Push::EncodeTile {
                color: EncodePush::Sdr {
                    max_code: 0,
                    opaque: 0.0
                },
                origin: [30, 20],
            }
        );
    }

    /// The scene keeps no part of the cursor: its passes draw only the scene's operations.
    #[test]
    fn the_cursor_is_not_drawn_on_the_scene() {
        let region = rect(30, 20, 54, 44);
        let scene_ops = [solid(full(), vec![rect(0, 0, 10, 10)])];
        let with = plan_list(
            &with_cursor(&scene_ops, region, vec![cursor_texture(region)]),
            &EncodeDamage::Full,
        );
        let without = plan_of(&scene_ops, EncodeDamage::Full);

        assert_eq!(scene_passes(&with), scene_passes(&without));
    }

    /// A cursor across the scene's edge: its region and its draws are clipped to the scene,
    /// and the draws keep their place relative to the region's corner.
    #[test]
    fn a_cursor_is_clipped_to_the_scene() {
        let region = rect(190, 90, 214, 114);
        let list = with_cursor(&[], region, vec![cursor_texture(region)]);

        let p = plan_list(&list, &EncodeDamage::Full);

        let cursor = cursor_pass(&p).unwrap();
        assert_eq!(cursor.tile, Size::new(64, 64).unwrap());
        assert_eq!(cursor.origin, Point::new(190, 90));
        let local = rect(0, 0, 10, 10);
        assert_eq!(cursor.pass.area, local);
        let scissors: Vec<_> = cursor.pass.draws.iter().map(|d| d.scissor).collect();
        assert_eq!(scissors, [local, local]);
        assert_eq!(
            quad(&cursor.pass.draws[1]).dst,
            tile_ndc(rect(0, 0, 24, 24))
        );
        let tiles = tile_encodes(&p);
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].scissor, rect(190, 90, 200, 100));
    }

    /// m6-plan 4.8 (C3): a frame's second cursor (a cursor of the policy's that decorates
    /// the plain one, drawn before it) shares the one tile: its region is the hull of both,
    /// clipped to the scene, and its draws come after the first's, back to front. One that
    /// lies outside the scene adds no region but keeps the other's.
    #[test]
    fn a_frames_second_cursor_shares_its_tile() {
        let decoration = rect(20, 10, 52, 42);
        let plain = rect(30, 20, 54, 44);
        let mut list = list(&[]);
        list.draw_cursor(scene(), decoration, vec![cursor_texture(decoration)]);
        list.draw_cursor(scene(), plain, vec![cursor_texture(plain)]);

        let p = plan_list(&list, &EncodeDamage::Full);

        assert_eq!(pass_kinds(&p), ["cursor", "encode"]);
        let cursor = cursor_pass(&p).unwrap();
        assert_eq!(cursor.origin, Point::new(20, 10));
        assert_eq!(cursor.pass.area, rect(0, 0, 34, 34));
        let [copy, under, over] = &cursor.pass.draws[..] else {
            panic!("the copy and the two cursors: {cursor:?}");
        };
        assert_eq!(copy.source, Some(Source::Scene));
        assert_eq!(quad(under).dst, tile_ndc(rect(0, 0, 32, 32)));
        assert_eq!(quad(over).dst, tile_ndc(rect(10, 10, 34, 34)));
        let tiles = tile_encodes(&p);
        assert_eq!(tiles.len(), 1);
        assert_eq!(tiles[0].scissor, rect(20, 10, 54, 44));

        let mut other = super::DisplayList::default();
        other.draw_cursor(scene(), plain, vec![cursor_texture(plain)]);
        let outside = rect(300, 0, 324, 24);
        other.draw_cursor(scene(), outside, vec![cursor_texture(outside)]);
        let p = plan_list(&other, &EncodeDamage::Full);
        let cursor = cursor_pass(&p).unwrap();
        assert_eq!(cursor.origin, Point::new(30, 20));
        assert_eq!(tile_encodes(&p)[0].scissor, plain);
    }

    /// The tile is drawn only where the encode writes the cursor's region: a partial encode
    /// that misses it draws no cursor pass, one that touches it encodes the tile there.
    #[test]
    fn the_tile_is_encoded_only_where_the_encode_writes() {
        let region = rect(30, 20, 54, 44);
        let list = with_cursor(&[], region, vec![cursor_texture(region)]);

        let away = plan_list(&list, &EncodeDamage::Partial(vec![rect(100, 0, 120, 20)]));
        assert_eq!(pass_kinds(&away), ["encode"]);
        assert!(tile_encodes(&away).is_empty());

        let half = plan_list(
            &list,
            &EncodeDamage::Partial(vec![rect(0, 0, 40, 30), rect(100, 0, 120, 20)]),
        );
        assert_eq!(pass_kinds(&half), ["cursor", "encode"]);
        let scissors: Vec<_> = tile_encodes(&half).iter().map(|d| d.scissor).collect();
        assert_eq!(scissors, [rect(30, 20, 40, 30)]);
        let encode = encode_pass(&half).unwrap();
        assert_eq!(encode.load, Load::Preserve);
        assert_eq!(encode.area, rect(0, 0, 120, 30));
    }

    /// A cursor outside the scene draws nothing, and nor does a frame without a cursor.
    #[test]
    fn a_cursor_outside_the_scene_draws_nothing() {
        let region = rect(300, 0, 324, 24);
        let list = with_cursor(&[], region, vec![cursor_texture(region)]);

        let p = plan_list(&list, &EncodeDamage::Full);

        assert_eq!(pass_kinds(&p), ["encode"]);
        assert!(tile_encodes(&p).is_empty());
    }

    /// The cursor draws no backdrop: a backdrop operation of the cursor is left out, and so
    /// is a cursor operation outside the region.
    #[test]
    fn a_cursor_draws_no_backdrop() {
        let region = rect(30, 20, 54, 44);
        let mut backdrops = Backdrops::new();
        let mut list = list(&[]);
        let key = list.capture(&mut backdrops, scene(), region, BackdropEffect::Copy);
        list.draw_cursor(
            scene(),
            region,
            vec![
                DrawOp::Backdrop {
                    key,
                    dst: region,
                    damage: vec![region],
                },
                solid(rect(100, 50, 120, 60), vec![rect(100, 50, 120, 60)]),
            ],
        );

        let p = plan_list(&list, &EncodeDamage::Full);

        let cursor = cursor_pass(&p).unwrap();
        let pipelines: Vec<_> = cursor.pass.draws.iter().map(|d| d.pipeline).collect();
        assert_eq!(pipelines, [PipelineKind::TextureReplace], "the copy alone");
    }

    /// CP-M3-1a D1-2: a cursor operation whose dst lies anywhere off the tile, with no
    /// damage, adds no draw; its place relative to the tile's origin does not overflow.
    #[test]
    fn a_cursor_operation_far_off_the_tile_draws_nothing() {
        let region = rect(30, 20, 54, 44);
        let far = rect(i32::MIN, i32::MIN, i32::MIN + 10, i32::MIN + 10);
        let mut texture = cursor_texture(far);
        if let DrawOp::Texture { damage, .. } = &mut texture {
            damage.clear();
        }
        let list = with_cursor(&[], region, vec![solid(far, vec![]), texture]);

        let p = plan_list(&list, &EncodeDamage::Full);

        let cursor = cursor_pass(&p).unwrap();
        let pipelines: Vec<_> = cursor.pass.draws.iter().map(|d| d.pipeline).collect();
        assert_eq!(pipelines, [PipelineKind::TextureReplace], "the copy alone");
    }

    /// The encode of the tile pushes the encode's block, then the origin after the matrix
    /// rows (byte 64), for SDR and PQ.
    #[test]
    fn the_tile_encode_pushes_the_origin_after_the_matrix() {
        let pq = EncodePush::new(&hdr10(), false).unwrap();
        for color in [
            EncodePush::Sdr {
                max_code: 0,
                opaque: 1.0,
            },
            EncodePush::Sdr {
                max_code: 255,
                opaque: 1.0,
            },
            pq,
        ] {
            let bytes = Push::EncodeTile {
                color,
                origin: [30, -2],
            }
            .bytes();
            let scene = Push::Encode(color).bytes();
            assert_eq!(bytes.len(), 72, "{color:?}");
            assert_eq!(bytes[..scene.len()], scene[..], "{color:?}");
            assert!(bytes[scene.len()..64].iter().all(|&b| b == 0), "{color:?}");
            assert_eq!(bytes[64..68], 30i32.to_ne_bytes(), "{color:?}");
            assert_eq!(bytes[68..72], (-2i32).to_ne_bytes(), "{color:?}");
        }
    }

    /// B8-03: the encode that reads the tile is refused like the scene's: a reference white
    /// whose scale overflows f32, or PQ into an 8-bit target.
    #[test]
    fn the_tile_encode_refuses_what_the_scene_encode_refuses() {
        let region = rect(30, 20, 54, 44);
        let list = with_cursor(&[], region, vec![cursor_texture(region)]);
        for (white, format) in [
            (1e43, EncodeFormat::A2r10g10b10),
            (203.0, EncodeFormat::Bgra8),
        ] {
            let color = hdr10_white(white);
            let spec = EncodeSpec {
                scanout: false,
                damage: &EncodeDamage::Full,
                color: &color,
                format,
                opaque: true,
                cursor: TileRead::Frame,
                warp: None,
            };
            let p = plan(&list, scene(), &[spec], |_| None, tex_size);
            assert!(
                matches!(
                    p,
                    Err(ContractError::OutOfBounds { .. } | ContractError::EncodeTarget)
                ),
                "{white}: {p:?}"
            );
        }
        let color = hdr10();
        let spec = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Full,
            color: &color,
            format: EncodeFormat::A2r10g10b10,
            opaque: true,
            cursor: TileRead::Frame,
            warp: None,
        };
        let p = plan(&list, scene(), &[spec], |_| None, tex_size).unwrap();
        let tiles = tile_encodes(&p);
        let Push::EncodeTile {
            color: EncodePush::Pq { scale, .. },
            ..
        } = tiles[0].push
        else {
            panic!("a PQ encode of the tile: {:?}", tiles[0]);
        };
        assert_eq!(scale, (203.0f64 / 10000.0) as f32);
    }

    /// The spec of an 8-bit capture target encoded with `color`, showing `cursor`.
    fn capture_spec<'a>(
        damage: &'a EncodeDamage,
        color: &'a EncodePlan,
        cursor: TileRead,
    ) -> EncodeSpec<'a> {
        EncodeSpec {
            scanout: false,
            damage,
            color,
            format: EncodeFormat::Bgra8,
            opaque: true,
            cursor,
            warp: None,
        }
    }

    /// The encode pass of the `target`th spec of `p`.
    fn encode_of(p: &FramePlan, target: usize) -> Option<&DrawPass> {
        p.passes.iter().find_map(|pass| match pass {
            Pass::Encode { target: t, pass } if *t == target => Some(pass),
            _ => None,
        })
    }

    /// ADR-010 decisions 2 and 8: every target of a frame gets an encode pass of its own,
    /// with its own damage and color, after the scene and cursor passes; a PQ output's
    /// capture is clipped with the SDR encode.
    #[test]
    fn each_target_is_encoded_with_its_own_damage_and_color() {
        let list = list(&[solid(full(), vec![full()])]);
        let hdr = hdr10();
        let sdr = sdr();
        let scanout = EncodeSpec {
            scanout: false,
            damage: &EncodeDamage::Full,
            color: &hdr,
            format: EncodeFormat::A2r10g10b10,
            opaque: true,
            cursor: TileRead::Frame,
            warp: None,
        };
        let part = EncodeDamage::Partial(vec![rect(10, 10, 20, 20)]);
        let capture = capture_spec(&part, &sdr, TileRead::None);
        let p = plan(&list, scene(), &[scanout, capture], |_| None, tex_size).unwrap();
        assert_eq!(pass_kinds(&p), ["scene", "encode", "encode"]);
        let first = encode_of(&p, 0).unwrap();
        let second = encode_of(&p, 1).unwrap();
        assert_eq!((first.load, first.area), (Load::Discard, full()));
        assert_eq!(
            (second.load, second.area),
            (Load::Preserve, rect(10, 10, 20, 20))
        );
        assert!(matches!(
            first.draws[0].push,
            Push::Encode(EncodePush::Pq { .. })
        ));
        assert_eq!(
            second.draws[0].push,
            Push::Encode(EncodePush::Sdr {
                max_code: 0,
                opaque: 1.0
            })
        );
    }

    /// A PQ encode into an 8-bit capture target is refused, as into the output's.
    #[test]
    fn a_pq_capture_into_an_8_bit_target_is_refused() {
        let hdr = hdr10();
        let sdr = sdr();
        let scanout = capture_spec(&EncodeDamage::Full, &sdr, TileRead::None);
        let capture = capture_spec(&EncodeDamage::Full, &hdr, TileRead::None);
        let p = plan(&list(&[]), scene(), &[scanout, capture], |_| None, tex_size);
        assert!(matches!(p, Err(ContractError::EncodeTarget)), "{p:?}");
    }

    /// ADR-010 decision 7: a capture that embeds the cursor reads the tile where it encodes
    /// the cursor's region, and makes the frame composite its cursor even where the
    /// output's own encode does not touch it; a capture that hides the cursor, or carries
    /// it as metadata, reads the scene only.
    #[test]
    fn a_capture_reads_the_tile_only_when_it_embeds_the_cursor() {
        let region = rect(30, 20, 54, 44);
        let list = with_cursor(&[], region, vec![cursor_texture(region)]);
        let sdr = sdr();
        let elsewhere = EncodeDamage::Partial(vec![rect(100, 50, 110, 60)]);
        let scanout = capture_spec(&elsewhere, &sdr, TileRead::Frame);
        let all = EncodeDamage::Full;

        let hidden = capture_spec(&all, &sdr, TileRead::None);
        let p = plan(&list, scene(), &[scanout, hidden], |_| None, tex_size).unwrap();
        assert_eq!(pass_kinds(&p), ["encode", "encode"], "no cursor pass");
        assert!(
            encode_of(&p, 1)
                .unwrap()
                .draws
                .iter()
                .all(|d| d.source == Some(Source::Scene)),
            "the hidden cursor's capture reads the scene only"
        );

        let embedded = capture_spec(&all, &sdr, TileRead::Frame);
        let p = plan(&list, scene(), &[scanout, embedded], |_| None, tex_size).unwrap();
        assert_eq!(pass_kinds(&p), ["cursor", "encode", "encode"]);
        let tile_draws: Vec<_> = encode_of(&p, 1)
            .unwrap()
            .draws
            .iter()
            .filter(|d| d.source == Some(Source::CursorTile))
            .collect();
        assert_eq!(tile_draws.len(), 1);
        assert_eq!(tile_draws[0].scissor, region);
        assert!(
            encode_of(&p, 0)
                .unwrap()
                .draws
                .iter()
                .all(|d| d.source == Some(Source::Scene)),
            "the output's encode does not reach the cursor"
        );
    }

    /// ADR-010 decision 3: an encode without a frame reads the cursor its tile holds
    /// without a cursor pass (the frames keep the tile up to date).
    #[test]
    fn a_held_cursor_is_read_from_the_tile_without_a_cursor_pass() {
        let region = rect(30, 20, 54, 44);
        let sdr = sdr();
        let all = EncodeDamage::Full;
        let held = capture_spec(&all, &sdr, TileRead::Held(region));
        let p = plan(&list(&[]), scene(), &[held], |_| None, tex_size).unwrap();
        assert_eq!(pass_kinds(&p), ["encode"]);
        let tile_draws: Vec<_> = encode_of(&p, 0)
            .unwrap()
            .draws
            .iter()
            .filter(|d| d.source == Some(Source::CursorTile))
            .collect();
        assert_eq!(tile_draws.len(), 1);
        assert_eq!(tile_draws[0].scissor, region);
        assert_eq!(
            tile_draws[0].push,
            Push::EncodeTile {
                color: EncodePush::Sdr {
                    max_code: 0,
                    opaque: 1.0
                },
                origin: [30, 20],
            }
        );
    }
}
