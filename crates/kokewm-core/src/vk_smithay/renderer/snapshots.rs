// SPDX-License-Identifier: GPL-3.0-or-later
//! Snapshots of windows' surface trees (M4 N4; ADR-003's M4 addendum, 4 and 5): what a
//! closed window's ghost shows while it animates out.
//!
//! A snapshot is taken in two steps. Its **seed** ([`SnapshotSeed::take`]) is read from the
//! surface tree when the window goes (before Smithay drops the surface's buffer at an
//! unmap): what this renderer still holds of each surface's latest commit, where each
//! surface was, and the client buffers they show, which the seed holds from then on. Taking
//! it needs no renderer, only which renderer's textures to read ([`SeedContext`]), and
//! imports nothing: an import would stage an upload that the submission records after the
//! snapshot, which would then copy undefined pixels. The **copy**
//! ([`VkRenderer::queue_snapshot`]) is queued on koke-render for the next submission, which
//! records it before its uploads, so that it copies what the window showed, though the same
//! submission uploads a newer commit into the same persistent texture. The seed's buffers
//! stay held until that submission completes (the renderer's offscreen inputs, then the
//! app's holds).
//!
//! What a seed holds of a surface (judgment-log 141; [`Source`]): Smithay drops a surface's
//! textures at every attach and only a frame that draws the surface imports again, so a
//! client that committed after the last frame (most do while a window opens) has no texture
//! of its latest commit. Its seed then holds what the renderer still has without an upload:
//! a client dmabuf, whose import the copy finds in the cache or makes for itself (an import
//! stages no upload, and the commit was applied only once the buffer was ready:
//! `app::implicit_sync`); for an shm buffer of the size and format last drawn, the surface's
//! persistent texture, which still holds the commit the last frame drew (a frame behind,
//! usually one commit; drawn through the latest commit's view: a change of the view's source,
//! the buffer scale or transform at the same size, the decode or a subsurface's offset in that
//! commit is not followed). The surface's [`LastImport`] says what the renderer last imported
//! of it in its current mapping (an unmap forgets it): one it never imported is left out
//! (nothing of it was drawn yet, J-987), and so is one whose latest shm commit is of another
//! size or format.
//!
//! The snapshot ([`Snapshot`]) is a handle that holds no GPU object: the renderer's table
//! resolves its key while a handle lives, and in no later renderer (ADR-021). Once every
//! handle is gone, the next sweep gives its image back to the pool, which reuses it only
//! once its last use completed. It knows the draw that copies it ([`Snapshot::draw`]): if
//! koke-render drops that draw, the snapshot shows nothing known (J-1037). It resolves only
//! while its copy is pending or once a submission recorded it; a copy cancelled or dropped
//! leaves it showing nothing. A window's layer is named the same way for a frame that
//! samples it beside a snapshot ([`VkRenderer::name_offscreen`]: grid's crossfade, m4-plan
//! E11).
//!
//! The copy draws each surface in its decode as the seed read it (the colors its last
//! commits applied: m5b-plan 4.2's table of roots), so that the snapshot is the same on every
//! output; the snapshot keeps those decodes ([`Snapshot::decodes`]), which what draws it
//! adapts it from.
//!
//! A snapshot may cover more than its surfaces (judgment-log 139): a closing window's seed is
//! grown to its decoration's box ([`SnapshotSeed::grown`]), its surfaces where they were and
//! the rest transparent (an offscreen draw clears its image first), and a layer drawn from
//! the snapshot and the decoration's pieces is named as a snapshot that knows its draw
//! ([`VkRenderer::name_drawn`]): the ghost's image, dropped with the copy it samples.

use std::rc::{Rc, Weak};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use koke_render::ops::TextureColor;
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::utils::{Buffer as ClientBuffer, RendererSurfaceStateUserData};
use smithay::backend::renderer::{Color32F, ContextId, Texture as _};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Size, Transform};
use smithay::wayland::alpha_modifier::AlphaModifierSurfaceCachedState;
use smithay::wayland::compositor::{SurfaceData, TraversalAction, with_surface_tree_downward};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::single_pixel_buffer::get_single_pixel_buffer;

use koke_color::SurfaceDecode;

use super::VkRenderer;
use super::generation::OffscreenImage;
use super::shm::ShmBuffer;
use crate::elements::color::SceneColor;
use crate::elements::effect::SnapshotKey;
use crate::vk_smithay::cache::SurfaceTextureToken;
use crate::vk_smithay::error::VkSmithayError;
use crate::vk_smithay::frame_ops::{FrameCall, FrameSpace, TextureInfo};
use crate::vk_smithay::texture::VkTexture;

/// Which renderer's textures a seed reads: the context its views import into. Holds no GPU
/// object; a renderer retired since resolves none of what a seed read through it.
#[derive(Clone, Debug)]
pub(crate) struct SeedContext(ContextId<VkTexture>);

/// What a snapshot copies, read from a surface tree without importing anything (see the
/// module documentation). Holds the client buffers it shows until it is dropped or its copy
/// is queued, which hands them to the renderer.
#[derive(Debug)]
pub(crate) struct SnapshotSeed {
    /// Front to back, in the snapshot's own physical pixels.
    pieces: Vec<Piece>,
    /// The client buffers the pieces show, one per piece.
    buffers: Vec<ClientBuffer>,
    /// Where the snapshot's corner is, from the tree's origin.
    bounds: Rectangle<i32, Physical>,
    scale: f64,
    /// The decodes of the surfaces it shows in color.
    decodes: Vec<SurfaceDecode>,
    /// The renderer whose textures it read.
    context: SeedContext,
}

/// Why a surface tree has no seed (judgment-log 141).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoSeed {
    /// Nothing of it was drawn yet: the renderer imported none of its surfaces with a buffer
    /// of their own in their current mapping (J-987).
    NothingDrawn,
    /// A frame drew it, but nothing of its latest commits can be had without an import (an
    /// shm commit of another size or format that no frame drew, a buffer of another kind), or
    /// its surfaces lie past the seed's reach ([`REACH`]): nothing is left of it but its
    /// single-pixel surfaces, if any.
    NothingLeft,
}

impl NoSeed {
    /// Why a surface tree has no seed whose surfaces with a buffer of their own gave `kept`
    /// pieces, were drawn but left out (`lost`: nothing of their latest commits can be had,
    /// or past the seed's reach) or were never drawn (`undrawn`, its root among them if
    /// `root_undrawn`), its pieces (single-pixel ones too) covering something or not
    /// (`covers`); `None` if it has one. A tree whose root was never drawn in its current
    /// mapping has none, whatever its subsurfaces kept: they keep their buffers and textures
    /// through the root's unmap, so their pieces are of its previous mapping (judgment-log
    /// 145; J-987). Its single-pixel pieces alone are a seed only if no other surface of it
    /// was left out: else they would show a solid rectangle in place of a window whose
    /// contents went (J-10564), or that was never seen (J-987).
    fn of(
        kept: usize,
        lost: usize,
        undrawn: usize,
        covers: bool,
        root_undrawn: bool,
    ) -> Option<Self> {
        if root_undrawn {
            Some(Self::NothingDrawn)
        } else if covers && (kept > 0 || (lost == 0 && undrawn == 0)) {
            None
        } else if lost > 0 {
            Some(Self::NothingLeft)
        } else {
            Some(Self::NothingDrawn)
        }
    }
}

impl std::fmt::Display for NoSeed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NothingDrawn => "nothing of it was drawn yet",
            Self::NothingLeft => "its last contents could not be had",
        })
    }
}

/// What a renderer last imported of a surface in its current mapping, kept in the surface's
/// data map (judgment-log 141): which renderer, and, for an shm buffer, the size (buffer
/// pixels) and format its persistent texture was filled at; for a dmabuf, none. A seed reads
/// it to tell a surface that no frame drew from one whose latest commit no frame drew; an
/// unmap forgets it ([`LastImport::forget`]).
#[derive(Debug, Default)]
pub(crate) struct LastImport(Mutex<Option<Imported>>);

#[derive(Clone, Debug, PartialEq)]
struct Imported {
    context: ContextId<VkTexture>,
    shm: Option<(Size<i32, Buffer>, DrmFourcc)>,
}

impl LastImport {
    /// `surface` was imported by the renderer of `context`: an shm buffer of `shm`'s size
    /// and format into its persistent texture, or (`None`) a dmabuf.
    pub(super) fn note(
        surface: &SurfaceData,
        context: ContextId<VkTexture>,
        shm: Option<(Size<i32, Buffer>, DrmFourcc)>,
    ) {
        let last = surface
            .data_map
            .get_or_insert_threadsafe(LastImport::default);
        if let Ok(mut last) = last.0.lock() {
            *last = Some(Imported { context, shm });
        }
    }

    /// `surface`'s mapping ended (a commit removed its buffer): what a renderer drew of it
    /// says nothing of its next mapping, which no frame drew yet (J-987). Its persistent
    /// texture stays: the next import of the same size and format fills it again.
    pub(crate) fn forget(surface: &SurfaceData) {
        if let Some(last) = surface.data_map.get::<LastImport>()
            && let Ok(mut last) = last.0.lock()
        {
            *last = None;
        }
    }

    /// Whether frames drew `surface` in its current mapping, but none its latest commit: a
    /// seed taken now may show the one last drawn ([`Source::KeptShm`]), and its window's
    /// decoration is the one drawn around that.
    pub(crate) fn is_behind(surface: &SurfaceData) -> bool {
        let Some(last) = Self::of(surface) else {
            return false;
        };
        let state = surface.data_map.get::<RendererSurfaceStateUserData>();
        (state.and_then(|state| state.lock().ok()))
            .is_some_and(|state| state.texture(last.context).is_none())
    }

    /// What was last imported of `surface`, if anything.
    fn of(surface: &SurfaceData) -> Option<Imported> {
        let last = surface.data_map.get::<LastImport>()?;
        last.0.lock().ok()?.clone()
    }
}

/// The kind of a surface's latest buffer, as a seed reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BufferKind {
    Dmabuf,
    /// An shm buffer of a memory format: its size in buffer pixels and its format.
    Shm {
        size: Size<i32, Buffer>,
        format: DrmFourcc,
    },
    Other,
}

impl BufferKind {
    fn of(buffer: &WlBuffer) -> Self {
        if get_dmabuf(buffer).is_ok() {
            return Self::Dmabuf;
        }
        match ShmBuffer::of(buffer) {
            Ok(shm) => Self::Shm {
                size: shm.size,
                format: shm.format,
            },
            Err(_) => Self::Other,
        }
    }
}

/// Where a seed takes the pixels of a surface with no texture of its latest commit from
/// (judgment-log 141): what the renderer still holds of that commit, without importing
/// anything. A surface whose latest commit a frame imported takes that texture, its buffer
/// unread ([`SnapshotSeed::take`]; judgment-log 145: an shm buffer's kind is read through its
/// pool's guard).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// Its latest commit's dmabuf, whose import the copy finds or makes (no upload).
    Dmabuf,
    /// Its persistent shm texture, which holds the commit last drawn, of the latest's size
    /// (buffer pixels) and format.
    KeptShm {
        size: Size<i32, Buffer>,
        format: DrmFourcc,
    },
    /// The renderer drew it, but nothing of its latest commit can be had.
    Lost,
    /// The renderer imported nothing of it in its current mapping: nothing of it was drawn
    /// yet.
    Undrawn,
}

impl Source {
    /// For a surface whose latest commit the renderer of `context` did not import, of a
    /// buffer of `kind`, of which it last imported `last`.
    fn of(kind: BufferKind, last: Option<&Imported>, context: &ContextId<VkTexture>) -> Self {
        let Some(last) = last.filter(|last| last.context == *context) else {
            return Self::Undrawn;
        };
        match kind {
            BufferKind::Dmabuf => Self::Dmabuf,
            BufferKind::Shm { size, format } if last.shm == Some((size, format)) => {
                Self::KeptShm { size, format }
            }
            BufferKind::Shm { .. } | BufferKind::Other => Self::Lost,
        }
    }
}

/// One surface of a seed.
#[derive(Debug)]
struct Piece {
    content: PieceContent,
    src: Rectangle<f64, Buffer>,
    /// In the tree's physical pixels (its origin at (0, 0)) until the seed is complete, then
    /// in the snapshot's.
    dst: Rectangle<i32, Physical>,
    transform: Transform,
    alpha: f32,
    /// The surface's decode (none: its samples are blend-space values).
    color: TextureColor,
}

/// How far from its tree's origin a seed places a piece, each of its edges, in physical px
/// (judgment-log 145): a client places its subsurfaces anywhere (`i32` offsets, nested, a
/// viewport's destination, times the scale) and Smithay's rectangles saturate past `i32`, so a
/// piece past it is left out. Within it a seed's boxes and moves fit `i32` (the pieces' box at
/// most twice as wide, a decoration's box around it); no pool takes an image so large anyway.
const REACH: f64 = (1 << 24) as f64;

/// Where a surface at `location` (physical px from its tree's origin) whose view's destination
/// is `dst` (physical px) lies: its corner rounded and its size its rounded far edge minus
/// that, as Smithay's surface elements place it; `None` if an edge lies past [`REACH`] (or is
/// not a number).
fn placed(
    location: Point<f64, Physical>,
    dst: Size<f64, Physical>,
) -> Option<Rectangle<i32, Physical>> {
    let edges = [
        location.x,
        location.y,
        location.x + dst.w,
        location.y + dst.h,
    ]
    .map(f64::round);
    if !edges.iter().all(|edge| edge.abs() <= REACH) {
        return None;
    }
    let [left, top, right, bottom] = edges.map(|edge| edge as i32);
    Some(Rectangle::new(
        (left, top).into(),
        (right - left, bottom - top).into(),
    ))
}

#[derive(Debug)]
enum PieceContent {
    Texture(VkTexture),
    /// A single-pixel buffer's color (premultiplied).
    Solid(Color32F),
    /// A client dmabuf whose commit no frame drew: the copy finds or makes its import,
    /// which stages no upload.
    Dmabuf(Dmabuf),
    /// An shm commit that no frame drew, of the size (`size`, buffer pixels) and `format` of
    /// the commit last drawn: the surface's persistent texture, which still holds that one.
    KeptShm {
        token: SurfaceTextureToken,
        size: Size<i32, Buffer>,
        format: DrmFourcc,
    },
}

/// What a snapshot's copy draws of a piece.
enum Copied {
    Texture {
        texture: koke_render::Texture,
        info: TextureInfo,
    },
    Solid(Color32F),
}

impl SnapshotSeed {
    /// The seed of the surface tree of `surface` (its subsurfaces included, its popups not)
    /// at `scale`: what `context`'s renderer still holds of each mapped surface's latest
    /// commit (the texture a frame imported of it, else [`Source`]), each in its decode as
    /// `colors` has it (a single-pixel buffer's color decoded). A surface that renderer never
    /// imported in its current mapping is left out (nothing of it was drawn yet), and so is
    /// one whose latest commit cannot be had without an import, or that lies past the seed's
    /// reach ([`REACH`]). Why there is none ([`NoSeed`]) if nothing is left, nothing but
    /// single-pixel surfaces once another surface was left out, or if the root is one that
    /// renderer never imported in its current mapping.
    pub(crate) fn take(
        context: &SeedContext,
        surface: &WlSurface,
        scale: f64,
        colors: &SceneColor,
    ) -> Result<Self, NoSeed> {
        let root = colors.tree(surface);
        let root_surface = surface.clone();
        let decodes: Vec<SurfaceDecode> = root.decodes().copied().collect();
        let mut pieces = Vec::new();
        let mut buffers = Vec::new();
        // The surfaces with a buffer of their own that are kept, those left out though the
        // renderer drew them, and those it never drew (the root among them or not).
        let (mut kept, mut lost, mut undrawn) = (0usize, 0usize, 0usize);
        let mut root_undrawn = false;
        with_surface_tree_downward(
            surface,
            Point::<f64, Physical>::from((0.0, 0.0)),
            |_, states, location| {
                let data = states.data_map.get::<RendererSurfaceStateUserData>();
                match data.and_then(|data| data.lock().ok()?.view()) {
                    Some(view) => TraversalAction::DoChildren(
                        *location + view.offset.to_f64().to_physical(scale),
                    ),
                    None => TraversalAction::SkipChildren,
                }
            },
            |surface, states, location| {
                let Some(data) = states.data_map.get::<RendererSurfaceStateUserData>() else {
                    return;
                };
                let color = root
                    .layer_draw(
                        &smithay::backend::renderer::element::Id::from_wayland_resource(surface),
                    )
                    .map_or(TextureColor::BLEND_SPACE, |(_, color)| color);
                let Ok(data) = data.lock() else {
                    return;
                };
                let (Some(view), Some(buffer), Some(logical)) =
                    (data.view(), data.buffer(), data.buffer_size())
                else {
                    return;
                };
                let content = match get_single_pixel_buffer(buffer) {
                    Ok(spb) => {
                        let rgba = Color32F::from(spb.rgba32f()).components().map(f64::from);
                        let [r, g, b, a] = match color.decode {
                            Some(decode) => decode.apply(rgba),
                            None => rgba,
                        }
                        .map(|v| v as f32);
                        PieceContent::Solid(Color32F::new(r, g, b, a))
                    }
                    Err(_) => match data.texture(context.0.clone()) {
                        Some(texture) => PieceContent::Texture(texture.clone()),
                        None => {
                            let kind = BufferKind::of(buffer);
                            let last = LastImport::of(states);
                            let source = Source::of(kind, last.as_ref(), &context.0);
                            let content = match source {
                                Source::Dmabuf => {
                                    get_dmabuf(buffer).ok().cloned().map(PieceContent::Dmabuf)
                                }
                                Source::KeptShm { size, format } => states
                                    .data_map
                                    .get::<SurfaceTextureToken>()
                                    .map(|token| PieceContent::KeptShm {
                                        token: token.held(),
                                        size,
                                        format,
                                    }),
                                Source::Lost | Source::Undrawn => None,
                            };
                            match (content, source) {
                                (Some(content), _) => content,
                                (None, Source::Undrawn) => {
                                    undrawn += 1;
                                    root_undrawn |= *surface == root_surface;
                                    return;
                                }
                                (None, _) => {
                                    lost += 1;
                                    return;
                                }
                            }
                        }
                    },
                };
                let real = usize::from(!matches!(content, PieceContent::Solid(_)));
                let location = *location + view.offset.to_f64().to_physical(scale);
                let Some(dst) = placed(location, view.dst.to_f64().to_physical(scale)) else {
                    lost += real;
                    return;
                };
                kept += real;
                let alpha = states
                    .cached_state
                    .get::<AlphaModifierSurfaceCachedState>()
                    .current()
                    .multiplier_f32()
                    .unwrap_or(1.0);
                pieces.push(Piece {
                    content,
                    src: view.src.to_buffer(
                        f64::from(data.buffer_scale()),
                        data.buffer_transform(),
                        &logical.to_f64(),
                    ),
                    dst,
                    transform: data.buffer_transform(),
                    alpha,
                    color,
                });
                buffers.push(buffer.clone());
            },
            |_, _, _| true,
        );
        // Within the reach: the box and the moves into it are exact.
        let bounds = pieces
            .iter()
            .map(|p| p.dst)
            .filter(|r| !r.is_empty())
            .reduce(|a, b| a.merge(b));
        if let Some(why) = NoSeed::of(kept, lost, undrawn, bounds.is_some(), root_undrawn) {
            return Err(why);
        }
        let Some(bounds) = bounds else {
            return Err(NoSeed::NothingDrawn);
        };
        for piece in &mut pieces {
            piece.dst.loc -= bounds.loc;
        }
        Ok(Self {
            pieces,
            buffers,
            bounds,
            scale,
            decodes,
            context: context.clone(),
        })
    }

    /// The same seed covering `rect` too (physical pixels from the tree's origin, at the
    /// seed's scale): its surfaces where they were in the tree, the rest of the snapshot
    /// transparent (judgment-log 139: a closing window's ghost grown to its decoration's box).
    /// Exact for a `rect` that holds the seed's bounds, as a dressed ghost's box does.
    pub(crate) fn grown(mut self, rect: Rectangle<i32, Physical>) -> Self {
        if rect.is_empty() {
            return self;
        }
        let bounds = self.bounds.merge(rect);
        let by = self.bounds.loc - bounds.loc;
        for piece in &mut self.pieces {
            piece.dst.loc += by;
        }
        self.bounds = bounds;
        self
    }

    /// What the snapshot covers, in physical pixels from the tree's origin at the seed's
    /// scale.
    pub(crate) fn bounds(&self) -> Rectangle<i32, Physical> {
        self.bounds
    }

    /// The size of the snapshot, in physical pixels at the seed's scale.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn size(&self) -> Size<i32, Physical> {
        self.bounds.size
    }

    /// Where the snapshot's top-left corner is, from the origin of the tree's root surface,
    /// in logical coordinates.
    pub(crate) fn origin(&self) -> Point<f64, Logical> {
        self.bounds.loc.to_f64().to_logical(self.scale)
    }

    /// The snapshot's size in logical coordinates.
    pub(crate) fn logical_size(&self) -> Size<f64, Logical> {
        self.bounds.size.to_f64().to_logical(self.scale)
    }

    /// The scale it is taken at: physical pixels per logical one.
    pub(crate) fn scale(&self) -> f64 {
        self.scale
    }

    /// How many client buffers it holds.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn buffers(&self) -> usize {
        self.buffers.len()
    }
}

/// A snapshot of the renderer's generation: holds no GPU object (see the module
/// documentation). Clones are the same snapshot.
#[derive(Clone, Debug)]
pub(crate) struct Snapshot(Rc<SnapshotInner>);

#[derive(Debug)]
struct SnapshotInner {
    key: SnapshotKey,
    image: OffscreenImage,
    /// The draw that copies (or composes) its contents; `None` for an image named as it is.
    draw: Option<koke_render::OffscreenDraw>,
    /// The decodes of the surfaces it shows in color (none for an image named as it is).
    decodes: Vec<SurfaceDecode>,
}

impl Snapshot {
    /// What a scene names it by ([`VkRenderer::snapshot_texture`]).
    pub(crate) fn key(&self) -> SnapshotKey {
        self.0.key
    }

    /// The size of its contents, in the top-left corner of its texture.
    pub(crate) fn content(&self) -> Size<i32, Buffer> {
        self.0.image.size()
    }

    /// The draw that copies its contents, or composes them ([`VkRenderer::name_drawn`]; none
    /// for an image named as it is): if koke-render drops it, the snapshot shows nothing known.
    pub(crate) fn draw(&self) -> Option<koke_render::OffscreenDraw> {
        self.0.draw
    }

    /// The decodes of the surfaces it shows in color, as its seed read them: what draws it
    /// adapts it from (CP-M5b-0's D-3). None for an image named as it is.
    pub(crate) fn decodes(&self) -> &[SurfaceDecode] {
        &self.0.decodes
    }

    /// Its texture: the whole image of its size class.
    pub(crate) fn texture(&self) -> &VkTexture {
        self.0.image.texture()
    }
}

/// The snapshots of a renderer by key: weak, so that the handles alone keep them.
#[derive(Debug, Default)]
pub(crate) struct SnapshotTable {
    entries: Vec<(SnapshotKey, Weak<SnapshotInner>)>,
}

impl SnapshotTable {
    /// Forgets the snapshots whose handles are all gone.
    pub(super) fn sweep(&mut self) {
        self.entries.retain(|(_, entry)| entry.strong_count() > 0);
    }
}

/// The keys of every renderer of the process: a key names one snapshot only, so that a
/// stale one resolves in no later renderer even by chance.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

impl VkRenderer {
    /// Which renderer's textures a seed reads: this one's.
    pub(crate) fn seed_context(&self) -> SeedContext {
        SeedContext(self.context_id())
    }

    /// Whether a frame of this renderer imported the latest commit of `surface` (tests only).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn holds_latest(&self, surface: &WlSurface) -> bool {
        smithay::wayland::compositor::with_states(surface, |states| {
            states
                .data_map
                .get::<RendererSurfaceStateUserData>()
                .and_then(|data| {
                    data.lock()
                        .ok()?
                        .texture::<VkTexture>(self.context_id())
                        .cloned()
                })
                .is_some()
        })
    }

    /// Queues the copy of `seed` on koke-render, for the next submission, before its
    /// uploads; the seed's client buffers are held until a submission records it, then
    /// handed over with [`VkRenderer::take_submitted_inputs`]. A surface whose texture is
    /// another renderer's, or whose first upload is not submitted yet, is left out with its
    /// buffer (it has nothing to copy), and so is one whose dmabuf cannot be imported or
    /// whose persistent texture went or changed (judgment-log 141). `None`, with every
    /// buffer let go, if nothing is left, or nothing but single-pixel surfaces once another
    /// surface was left out (the rule of [`SnapshotSeed::take`]), or if the seed is another
    /// renderer's. Fails if the pool refuses an image of the snapshot's size (over
    /// its budget, past the device's largest image): the caller then goes without the
    /// snapshot.
    pub(crate) fn queue_snapshot(
        &mut self,
        seed: SnapshotSeed,
    ) -> Result<Option<Snapshot>, VkSmithayError> {
        let SnapshotSeed {
            pieces,
            buffers,
            bounds,
            decodes,
            context,
            ..
        } = seed;
        if context.0 != self.context_id() {
            return Ok(None);
        }
        let size = bounds.size;
        let mut kept = Vec::with_capacity(pieces.len());
        let mut inputs = Vec::with_capacity(buffers.len());
        let (mut real, mut lost) = (0usize, 0usize);
        for (piece, buffer) in pieces.into_iter().zip(buffers) {
            let copied = match &piece.content {
                PieceContent::Texture(texture) => self.copied_texture(texture),
                PieceContent::Solid(color) => Some(Copied::Solid(*color)),
                PieceContent::Dmabuf(dmabuf) => self.copied_dmabuf(dmabuf),
                PieceContent::KeptShm {
                    token,
                    size,
                    format,
                } => self.copied_kept_shm(token, *size, *format),
            };
            let Some(copied) = copied else {
                lost += 1;
                continue;
            };
            real += usize::from(!matches!(piece.content, PieceContent::Solid(_)));
            kept.push((piece, copied));
            inputs.push(buffer);
        }
        if NoSeed::of(real, lost, 0, !kept.is_empty(), false).is_some() {
            return Ok(None);
        }
        let image = self.create_offscreen(
            koke_render::OffscreenKind::Snapshot,
            (size.w, size.h).into(),
        )?;
        let space = FrameSpace {
            output_size: size,
            render_transform: Transform::Normal,
        };
        let filters = *self.filters_mut();
        let mut ops = Vec::new();
        for (piece, copied) in kept.iter().rev() {
            // Relative to the piece, as Smithay's frames take it.
            let damage = [Rectangle::from_size(piece.dst.size)];
            let call = match copied {
                Copied::Texture { texture, info } => FrameCall::Texture {
                    tex: texture.clone(),
                    info: *info,
                    src: piece.src,
                    dst: piece.dst,
                    damage: &damage,
                    opaque: &[],
                    src_transform: piece.transform,
                    alpha: piece.alpha,
                    color: piece.color,
                },
                Copied::Solid(color) => FrameCall::Solid {
                    dst: piece.dst,
                    damage: &damage,
                    color: *color * piece.alpha,
                },
            };
            ops.extend(space.ops(call, filters));
        }
        let draw = self.queue_snapshot_draw(&image, ops, inputs)?;
        Ok(Some(self.named(image, Some(draw), decodes)))
    }

    /// What a copy draws of `texture`, a texture this renderer issued whose first upload is
    /// submitted (the stand-in of a dmabuf it cannot draw: black, as frames draw it); `None`
    /// if it is not.
    fn copied_texture(&self, texture: &VkTexture) -> Option<Copied> {
        match self.textures.resolve(texture) {
            Ok(_) if texture.is_blank() => Some(Copied::Solid(Color32F::BLACK)),
            Ok(resolved) if resolved.has_contents() => Some(Copied::Texture {
                texture: resolved.clone(),
                info: texture.info(),
            }),
            Ok(_) | Err(_) => None,
        }
    }

    /// What a copy draws of the client dmabuf `dmabuf`, whose commit no frame drew: its
    /// import ([`VkRenderer::snapshot_dmabuf`]), or black for a buffer this renderer cannot
    /// draw, as every frame draws it; `None` (said at DEBUG) if its import fails otherwise (a
    /// malformed buffer, a lost device: the loop then rebuilds; a resource ran out, which
    /// frames would draw black only until a next commit).
    fn copied_dmabuf(&mut self, dmabuf: &Dmabuf) -> Option<Copied> {
        match self.snapshot_dmabuf(dmabuf) {
            Ok(Some(texture)) => self.copied_texture(&texture),
            Ok(None) => Some(Copied::Solid(Color32F::BLACK)),
            Err(e) => {
                tracing::debug!(%e, "a closing surface's latest dmabuf cannot be copied");
                None
            }
        }
    }

    /// What a copy draws of the persistent shm texture of `token`, which held a commit of
    /// `size` and `format` when the seed was taken: `None` if it went or was made again of
    /// another size or format since (a crossfade's window a frame drew in between). The
    /// piece's client buffer, which the copy does not read, is held with the others until
    /// the copy's submission completes (its release comes about a frame later).
    fn copied_kept_shm(
        &self,
        token: &SurfaceTextureToken,
        size: Size<i32, Buffer>,
        format: DrmFourcc,
    ) -> Option<Copied> {
        let texture = self
            .surface_textures
            .get(token)
            .filter(|texture| texture.info().size == size && texture.format() == Some(format))?;
        self.copied_texture(texture)
    }

    /// Names `image` (a window's layer of this renderer) for scenes as a snapshot is named, as
    /// it is drawn: a frame resolves the name while the handle lives
    /// ([`VkRenderer::snapshot_texture`]).
    pub(crate) fn name_offscreen(&mut self, image: &OffscreenImage) -> Snapshot {
        self.named(image.clone(), None, Vec::new())
    }

    /// Names `image` (a layer of this renderer drawn by `draw`, showing surfaces of
    /// `decodes`) as a snapshot is named: a closing window's ghost image composed from its
    /// snapshot and its decoration (judgment-log 139). If koke-render drops `draw` (or the
    /// copy it samples), it shows nothing known, as a snapshot whose copy was dropped.
    pub(crate) fn name_drawn(
        &mut self,
        image: OffscreenImage,
        draw: koke_render::OffscreenDraw,
        decodes: Vec<SurfaceDecode>,
    ) -> Snapshot {
        self.named(image, Some(draw), decodes)
    }

    /// `image`, copied by `draw`, showing surfaces of `decodes`, under a key of its own.
    fn named(
        &mut self,
        image: OffscreenImage,
        draw: Option<koke_render::OffscreenDraw>,
        decodes: Vec<SurfaceDecode>,
    ) -> Snapshot {
        let key = SnapshotKey(NEXT_KEY.fetch_add(1, Ordering::Relaxed));
        let inner = Rc::new(SnapshotInner {
            key,
            image,
            draw,
            decodes,
        });
        self.snapshots.entries.push((key, Rc::downgrade(&inner)));
        Snapshot(inner)
    }

    /// The texture of snapshot `key`, while a handle of it lives, if this renderer made it,
    /// and while its copy is pending or once a submission recorded it: a copy cancelled
    /// (the lock) or dropped (a submission could not record it: J-1037) leaves its image
    /// without contents, and the snapshot then shows nothing.
    pub(crate) fn snapshot_texture(&self, key: SnapshotKey) -> Option<VkTexture> {
        let (_, entry) = self.snapshots.entries.iter().find(|(k, _)| *k == key)?;
        let inner = entry.upgrade()?;
        let texture = inner.image.texture();
        let resolved = self.textures.resolve(texture).ok()?;
        if !resolved.has_contents() && self.renderer.pending_draw(resolved).is_none() {
            return None;
        }
        Some(texture.clone())
    }

    /// Cancels the copies of every snapshot that no submission recorded yet, and lets go of
    /// the client buffers they read (the session locked: no snapshot pass runs under the
    /// lock, m4-plan 4.8). Their snapshots stay undefined: drop them. Returns how many were
    /// cancelled.
    pub(crate) fn cancel_snapshots(&mut self) -> usize {
        let cancelled = self.renderer.cancel_snapshots();
        for draw in &cancelled {
            self.offscreen_inputs.cancel(*draw);
        }
        cancelled.len()
    }
}

#[cfg(test)]
impl SnapshotSeed {
    /// A seed of `solids` (front to back: each a rectangle in physical pixels from the tree's
    /// origin, and its premultiplied color) at `scale`, holding no client buffer: the CPU
    /// tests' seeds, never queued. `None` if they cover nothing.
    pub(crate) fn of_solids(
        solids: &[(Rectangle<i32, Physical>, Color32F)],
        scale: f64,
    ) -> Option<Self> {
        let bounds = solids
            .iter()
            .map(|(dst, _)| *dst)
            .filter(|r| !r.is_empty())
            .reduce(|a, b| a.merge(b))?;
        let pieces = solids
            .iter()
            .map(|(dst, color)| Piece {
                content: PieceContent::Solid(*color),
                src: Rectangle::from_size((1.0, 1.0).into()),
                dst: Rectangle::new(dst.loc - bounds.loc, dst.size),
                transform: Transform::Normal,
                alpha: 1.0,
                color: TextureColor::BLEND_SPACE,
            })
            .collect();
        Some(Self {
            pieces,
            buffers: Vec::new(),
            bounds,
            scale,
            decodes: Vec::new(),
            context: SeedContext(ContextId::new()),
        })
    }

    /// A seed of one piece covering `dst` (physical pixels from the tree's origin) at
    /// `scale`: a persistent shm texture (of no renderer) holding the commit last drawn, its
    /// latest commit no frame drew. A CPU test's seed, never queued.
    pub(crate) fn of_kept_shm(dst: Rectangle<i32, Physical>, scale: f64) -> Self {
        let piece = Piece {
            content: PieceContent::KeptShm {
                token: SurfaceTextureToken::new(),
                size: (dst.size.w, dst.size.h).into(),
                format: DrmFourcc::Xrgb8888,
            },
            src: Rectangle::from_size((f64::from(dst.size.w), f64::from(dst.size.h)).into()),
            dst: Rectangle::from_size(dst.size),
            transform: Transform::Normal,
            alpha: 1.0,
            color: TextureColor::BLEND_SPACE,
        };
        Self {
            pieces: vec![piece],
            buffers: Vec::new(),
            bounds: dst,
            scale,
            decodes: Vec::new(),
            context: SeedContext(ContextId::new()),
        }
    }

    /// Where its surfaces are in the snapshot, front to back (physical pixels).
    pub(crate) fn surfaces(&self) -> Vec<Rectangle<i32, Physical>> {
        self.pieces.iter().map(|p| p.dst).collect()
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::Fourcc as DrmFourcc;
    use smithay::backend::renderer::{Color32F, ContextId};
    use smithay::utils::{Physical, Rectangle, Size};

    use super::{BufferKind, Imported, NoSeed, REACH, SnapshotSeed, Source, placed};
    use crate::vk_smithay::texture::VkTexture;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// Judgment-log 139 (D3): a closing window's seed grown to its decoration's box covers
    /// the box and its surfaces, which stay where they were in the tree (moved in the
    /// snapshot by its old corner); its origin and size follow. A rectangle of nothing leaves
    /// it as it was.
    #[test]
    fn a_grown_seed_covers_the_rect_and_keeps_its_surfaces_where_they_were() {
        let white = Color32F::new(1.0, 1.0, 1.0, 1.0);
        // A subsurface below the client, front to back.
        let (sub, client) = (rect(10, 80, 20, 6), rect(0, 0, 96, 72));
        let seed = SnapshotSeed::of_solids(&[(sub, white), (client, white)], 1.5).expect("a seed");
        assert_eq!(seed.bounds(), rect(0, 0, 96, 86));
        assert_eq!(seed.surfaces(), [rect(10, 80, 20, 6), rect(0, 0, 96, 72)]);

        // A box around them all.
        let grown = seed.grown(rect(-20, -60, 140, 160));
        assert_eq!(grown.bounds(), rect(-20, -60, 140, 160));
        assert_eq!(
            grown.surfaces(),
            [rect(30, 140, 20, 6), rect(20, 60, 96, 72)],
            "where they were in the tree"
        );
        let origin = grown.origin();
        assert!((origin.x + 20.0 / 1.5).abs() < 1e-9 && (origin.y + 40.0).abs() < 1e-9);
        let size = grown.logical_size();
        assert!((size.w - 140.0 / 1.5).abs() < 1e-9 && (size.h - 160.0 / 1.5).abs() < 1e-9);
        assert!((grown.scale() - 1.5).abs() < f64::EPSILON);

        // A box that leaves a surface out: the union.
        let seed = SnapshotSeed::of_solids(&[(sub, white), (client, white)], 1.0).expect("a seed");
        let grown = seed.grown(rect(-20, -60, 100, 100));
        assert_eq!(grown.bounds(), rect(-20, -60, 116, 146));
        assert_eq!(
            grown.surfaces(),
            [rect(30, 140, 20, 6), rect(20, 60, 96, 72)]
        );

        let seed = SnapshotSeed::of_solids(&[(client, white)], 1.0).expect("a seed");
        let same = seed.grown(rect(-5, -5, 0, 0));
        assert_eq!(same.bounds(), client);
        assert_eq!(same.surfaces(), [rect(0, 0, 96, 72)]);
    }

    /// Judgment-log 141 (T-W1): where a seed takes the pixels of a surface whose latest commit
    /// no frame imported from (one a frame imported takes that texture: judgment-log 145, its
    /// buffer unread), importing nothing: for a surface the same renderer imported before,
    /// its latest dmabuf, or its persistent shm texture when the latest shm commit is of the
    /// size and format that texture was last filled at; else nothing of it can be had (lost).
    /// A surface that renderer never imported (or that only another renderer did) was not
    /// drawn yet.
    #[test]
    fn a_surface_without_an_import_takes_its_dmabuf_or_its_kept_shm_texture() {
        let context = ContextId::<VkTexture>::new();
        let size = Size::from((64, 48));
        let xrgb = DrmFourcc::Xrgb8888;
        let shm = |size, format| BufferKind::Shm { size, format };
        let drawn_shm = Imported {
            context: context.clone(),
            shm: Some((size, xrgb)),
        };
        let drawn_dmabuf = Imported {
            context: context.clone(),
            shm: None,
        };
        let elsewhere = Imported {
            context: ContextId::new(),
            shm: Some((size, xrgb)),
        };
        let larger = Size::from((80, 60));
        let kept = Source::KeptShm { size, format: xrgb };
        let cases = [
            ((BufferKind::Dmabuf, Some(&drawn_dmabuf)), Source::Dmabuf),
            ((BufferKind::Dmabuf, Some(&drawn_shm)), Source::Dmabuf),
            ((shm(size, xrgb), Some(&drawn_shm)), kept),
            ((shm(larger, xrgb), Some(&drawn_shm)), Source::Lost),
            (
                (shm(size, DrmFourcc::Argb8888), Some(&drawn_shm)),
                Source::Lost,
            ),
            ((shm(size, xrgb), Some(&drawn_dmabuf)), Source::Lost),
            ((BufferKind::Other, Some(&drawn_shm)), Source::Lost),
            ((BufferKind::Dmabuf, None), Source::Undrawn),
            ((shm(size, xrgb), None), Source::Undrawn),
            ((shm(size, xrgb), Some(&elsewhere)), Source::Undrawn),
            ((BufferKind::Dmabuf, Some(&elsewhere)), Source::Undrawn),
        ];
        for ((kind, last), want) in cases {
            assert_eq!(
                Source::of(kind, last, &context),
                want,
                "{kind:?}, last {last:?}"
            );
        }
    }

    /// Judgment-log 141 (m4 of the fixup's review; J-10564): a tree has a seed if it keeps a
    /// surface with a buffer of its own, or if it shows single-pixel pieces alone and lost or
    /// left undrawn none of its other surfaces; else none: nothing left of what a frame drew
    /// (its single-pixel pieces would show a solid rectangle in place of the window), or
    /// nothing of it drawn yet (single-pixel pieces over surfaces no frame drew: the window
    /// was never seen). Pieces that cover nothing are no seed either.
    #[test]
    fn a_tree_of_single_pixel_pieces_has_a_seed_only_if_nothing_else_of_it_went_undrawn_or_lost() {
        use NoSeed::{NothingDrawn, NothingLeft};
        // (kept, lost, undrawn, covers)
        let cases = [
            ((1, 0, 0, true), None),
            ((1, 1, 1, true), None),
            ((0, 0, 0, true), None),
            ((0, 0, 1, true), Some(NothingDrawn)),
            ((0, 1, 0, true), Some(NothingLeft)),
            ((0, 1, 1, true), Some(NothingLeft)),
            ((0, 0, 0, false), Some(NothingDrawn)),
            ((0, 0, 1, false), Some(NothingDrawn)),
            ((1, 0, 0, false), Some(NothingDrawn)),
            ((0, 1, 0, false), Some(NothingLeft)),
        ];
        for ((kept, lost, undrawn, covers), want) in cases {
            assert_eq!(
                NoSeed::of(kept, lost, undrawn, covers, false),
                want,
                "kept {kept}, lost {lost}, undrawn {undrawn}, covers {covers}"
            );
        }
    }

    /// Judgment-log 145 (C8-2 of the M8 review): a tree whose root no frame drew in its
    /// current mapping (unmapped by a null buffer, mapped again, closed before any frame) has
    /// no seed, whatever its subsurfaces kept of the root's previous mapping (their buffers and
    /// textures stay through the root's unmap): nothing of this mapping was drawn yet (J-987).
    /// The root counts among the undrawn surfaces; a root of a single-pixel buffer is never
    /// undrawn (J-10607's rule stays).
    #[test]
    fn a_tree_whose_root_no_frame_drew_in_its_mapping_has_no_seed_whatever_its_subsurfaces_kept() {
        use NoSeed::NothingDrawn;
        // (kept, lost, undrawn, covers): the root undrawn among them.
        let cases = [
            (1, 0, 1, true),
            (2, 0, 1, true),
            (1, 1, 1, true),
            (0, 1, 1, true),
            (0, 0, 1, true),
            (1, 0, 2, true),
        ];
        for (kept, lost, undrawn, covers) in cases {
            assert_eq!(
                NoSeed::of(kept, lost, undrawn, covers, true),
                Some(NothingDrawn),
                "kept {kept}, lost {lost}, undrawn {undrawn} (the root among them), covers \
                 {covers}"
            );
        }
        assert_eq!(
            NoSeed::of(1, 0, 1, true, false),
            None,
            "an undrawn subsurface under a drawn root: the root's piece is kept"
        );
    }

    /// Judgment-log 145 (C8-1 of the M8 review): a piece lies where Smithay's surface elements
    /// round it (its corner rounded, its size the rounded far edge minus that), from its
    /// tree's origin; one whose edges lie past [`REACH`] of the origin (a client places its
    /// subsurfaces anywhere: near `i32::MIN`, or past `i32` with nesting, a viewport's
    /// destination or the scale) is left out, so that the seed's boxes and moves fit `i32`
    /// (no pool takes an image that large anyway).
    #[test]
    fn a_piece_past_the_seeds_reach_is_left_out() {
        use smithay::utils::Point;

        let at = |x: f64, y: f64| Point::<f64, Physical>::from((x, y));
        let size = |w: f64, h: f64| Size::<f64, Physical>::from((w, h));
        let reach = 1 << 24;
        let cases = [
            (at(0.0, 0.0), size(64.0, 48.0), Some(rect(0, 0, 64, 48))),
            (at(10.4, 20.6), size(30.0, 30.0), Some(rect(10, 21, 30, 30))),
            (at(-REACH, 0.0), size(1.0, 1.0), Some(rect(-reach, 0, 1, 1))),
            (
                at(REACH - 1.0, REACH - 1.0),
                size(1.0, 1.0),
                Some(rect(reach - 1, reach - 1, 1, 1)),
            ),
            (
                at(-REACH, -REACH),
                size(2.0 * REACH, 2.0 * REACH),
                Some(rect(-reach, -reach, 2 * reach, 2 * reach)),
            ),
            (at(f64::from(i32::MIN) + 10.0, 0.0), size(20.0, 20.0), None),
            (at(0.0, f64::from(i32::MIN) + 65.0), size(64.0, 48.0), None),
            (at(-REACH - 1.0, 0.0), size(1.0, 1.0), None),
            (at(REACH, 0.0), size(1.0, 1.0), None),
            (at(0.0, 0.0), size(REACH + 1.0, 1.0), None),
            (at(-3.0e9, 0.0), size(5.0e9, 10.0), None),
            (at(0.0, 0.0), size(f64::from(i32::MAX) * 2.0, 10.0), None),
            (at(f64::NAN, 0.0), size(1.0, 1.0), None),
        ];
        for (location, dst, want) in cases {
            assert_eq!(placed(location, dst), want, "at {location:?}, {dst:?}");
        }
    }
}
