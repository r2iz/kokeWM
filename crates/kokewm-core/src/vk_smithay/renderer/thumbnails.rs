// SPDX-License-Identifier: GPL-3.0-or-later
//! Thumbnails of windows (m4-plan E9, E13; ADR-027 decision 2's fifth exception): a copy of a
//! window's raw layer at half its size into an image with a mip chain, which the next
//! submission draws after its layers and then fills the chain of
//! (`koke_render::Renderer::draw_thumbnail`). An overview mode draws the window small from it,
//! sampled through its mips, so that its text does not alias.
//!
//! A thumbnail fills its whole image (the copy is stretched over the size class), so that no
//! margin of the pool's size class bleeds into its smaller levels; the copy samples nothing
//! past the layer's contents ([`copy_ops`]). It is a handle that holds
//! no GPU object, as a snapshot is (`renderer::snapshots`): the renderer's table resolves its
//! key while a handle lives, and in no later renderer (ADR-021); once every handle is gone,
//! the next sweep gives its image back to the pool.

use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};

use koke_geom::{Homography, OutputPhysical, Rect};
use koke_render::ops::{DrawOp, TextureColor};
use smithay::backend::renderer::Texture as _;
use smithay::utils::{Buffer, Physical, Rectangle, Size, Transform};

use super::VkRenderer;
use super::generation::OffscreenImage;
use crate::elements::effect::{PlaneEffect, Radii, RoundedArea, ThumbnailKey};
use crate::vk_smithay::error::VkSmithayError;
use crate::vk_smithay::frame_ops::{FrameSpace, PlaneSource, TextureFilters, TextureInfo};
use crate::vk_smithay::texture::VkTexture;

/// A thumbnail of the renderer's generation: holds no GPU object (see the module
/// documentation). Clones are the same thumbnail.
#[derive(Clone, Debug)]
pub(crate) struct Thumbnail(Rc<ThumbnailInner>);

#[derive(Debug)]
struct ThumbnailInner {
    key: ThumbnailKey,
    image: OffscreenImage,
}

impl Thumbnail {
    /// What a scene names it by ([`VkRenderer::thumbnail_texture`]).
    pub(crate) fn key(&self) -> ThumbnailKey {
        self.0.key
    }
}

/// The image a thumbnail is copied into ([`VkRenderer::thumbnail_target`]): the thumbnail and
/// its texture, of the size class needed.
#[derive(Debug)]
pub(crate) struct ThumbnailTarget {
    thumbnail: Thumbnail,
    texture: VkTexture,
}

/// The thumbnails of a renderer by key: weak, so that the handles alone keep them.
#[derive(Debug, Default)]
pub(crate) struct ThumbnailTable {
    entries: Vec<(ThumbnailKey, Weak<ThumbnailInner>)>,
}

impl ThumbnailTable {
    /// Forgets the thumbnails whose handles are all gone.
    pub(super) fn sweep(&mut self) {
        self.entries.retain(|(_, entry)| entry.strong_count() > 0);
    }
}

/// The keys of every renderer of the process: a key names one thumbnail only, so that a
/// stale one resolves in no later renderer even by chance.
static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

/// The size of a thumbnail of `content`: half of it, at least a pixel each way.
fn half(content: Size<i32, Buffer>) -> Size<i32, Buffer> {
    Size::from(((content.w / 2).max(1), (content.h / 2).max(1)))
}

/// The draw that copies the top-left `content` of a layer (`layer`, of `info`) stretched over
/// the whole of a thumbnail's `image`: a plane, whose sampling keeps half a texel inside
/// `content`, so that what lies past it in the layer's size class (cleared) never bleeds into
/// the thumbnail's edges, as it would where a layer under the size class of its thumbnail is
/// magnified into it (F2b-a-5 of the m8 R2 review). A copy of a decoded layer: what draws the
/// thumbnail adapts it. Nothing if the sizes are empty.
fn copy_ops<T>(
    layer: T,
    info: TextureInfo,
    content: Size<i32, Buffer>,
    image: Size<i32, Physical>,
    filters: TextureFilters,
) -> Vec<DrawOp<T>> {
    let Ok(size) = koke_geom::Size::new(f64::from(image.w), f64::from(image.h)) else {
        return Vec::new();
    };
    let space = FrameSpace {
        output_size: image,
        render_transform: Transform::Normal,
    };
    let plane = PlaneEffect {
        area: RoundedArea {
            rect: Rect::<f64, OutputPhysical>::from_size(size),
            radii: Radii::SQUARE,
        },
        transform: Homography::identity(),
        tint: [1.0; 4],
        color: TextureColor::BLEND_SPACE,
    };
    let source = PlaneSource {
        tex: layer,
        info,
        src: Rectangle::from_size(content.to_f64()),
        src_transform: Transform::Normal,
    };
    let whole = Rectangle::from_size(image);
    space.plane(source, &plane, whole, &[whole], filters)
}

impl VkRenderer {
    /// The image a thumbnail of a layer's top-left `content` is copied into: `into`'s if it
    /// is one of this renderer of the size class needed (the same thumbnail, drawn again),
    /// else a new image of the pool. Fails if the pool refuses an image (over its budget): the
    /// caller then goes without the thumbnail, before it asks for the layer (judgment-log
    /// 142.10: a refusal keeps no layer).
    pub(crate) fn thumbnail_target(
        &mut self,
        content: Size<i32, Buffer>,
        into: Option<&Thumbnail>,
    ) -> Result<ThumbnailTarget, VkSmithayError> {
        let size = half(content);
        let kept = into.filter(|t| self.holds(&t.0.image)).and_then(|t| {
            (t.0.image.resized(size)).map(|image| ThumbnailTarget {
                thumbnail: t.clone(),
                texture: image.texture().clone(),
            })
        });
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let image = self.create_offscreen(koke_render::OffscreenKind::Thumbnail, size)?;
        let texture = image.texture().clone();
        let key = ThumbnailKey(NEXT_KEY.fetch_add(1, Ordering::Relaxed));
        let inner = Rc::new(ThumbnailInner { key, image });
        self.thumbnails.entries.push((key, Rc::downgrade(&inner)));
        Ok(ThumbnailTarget {
            thumbnail: Thumbnail(inner),
            texture,
        })
    }

    /// Queues the copy of the top-left `content` of the layer `layer` into `target`'s
    /// thumbnail (stretched over its whole image), for the next submission. Returns the
    /// thumbnail and its queued draw.
    pub(crate) fn queue_thumbnail(
        &mut self,
        layer: &OffscreenImage,
        content: Size<i32, Buffer>,
        target: ThumbnailTarget,
    ) -> Result<(Thumbnail, koke_render::OffscreenDraw), VkSmithayError> {
        let source = self.textures.resolve(layer.texture())?.clone();
        let ThumbnailTarget { thumbnail, texture } = target;
        let whole: Size<i32, Physical> = (texture.width() as i32, texture.height() as i32).into();
        let info = layer.texture().info();
        let ops = copy_ops(source, info, content, whole, *self.filters_mut());
        let target = self.textures.resolve(&texture)?;
        let draw = self.renderer.draw_thumbnail(target, ops)?;
        Ok((thumbnail, draw))
    }

    /// The texture of thumbnail `key` (its contents fill all of it), while a handle of it
    /// lives and if this renderer made it.
    pub(crate) fn thumbnail_texture(&self, key: ThumbnailKey) -> Option<VkTexture> {
        let (_, entry) = self.thumbnails.entries.iter().find(|(k, _)| *k == key)?;
        let inner = entry.upgrade()?;
        let texture = inner.image.texture();
        self.textures.resolve(texture).ok()?;
        Some(texture.clone())
    }
}

#[cfg(test)]
mod tests {
    use smithay::utils::Size;

    use super::{copy_ops, half};
    use crate::vk_smithay::frame_ops::{TextureFilters, TextureInfo};

    /// A thumbnail is half its window's layer, at least a pixel each way.
    #[test]
    fn a_thumbnail_is_half_its_layer() {
        assert_eq!(half(Size::from((1920, 1080))), Size::from((960, 540)));
        assert_eq!(half(Size::from((25, 1))), Size::from((12, 1)));
    }

    /// F2b-a-5 of the m8 R2 review: a 16 × 16 opaque layer (cleared past it in its 64 × 64
    /// size class) is magnified 4:1 into its thumbnail's 64 × 64 image, and the copy keeps its
    /// edges: every pixel of the image, its last row and column too, is the layer's color
    /// within a code, as the CPU reference of the renderer's passes draws the copy (the GPU's
    /// own: `vk_smithay::gpu_tests::offscreen::a_small_layer_keeps_its_edges_in_its_thumbnail`).
    #[test]
    fn a_small_layer_copied_into_its_thumbnail_keeps_its_edges() {
        use koke_render::EncodeDamage;
        use koke_render::reference::{Image8, RefFrame, RefTexture};

        let color = [200, 120, 40, 255];
        let layer = RefTexture {
            image: Image8::from_fn(64, 64, koke_gpu::Fourcc::ARGB8888, |x, y| {
                if x < 16 && y < 16 { color } else { [0; 4] }
            }),
        };
        let info = TextureInfo {
            size: (64, 64).into(),
            image: (64, 64).into(),
            y_invert: false,
            opaque: false,
            mip_chain: false,
        };
        let ops = copy_ops(
            layer,
            info,
            Size::from((16, 16)),
            Size::from((64, 64)),
            TextureFilters::default(),
        );
        let mut frame = RefFrame::new(64, 64, koke_gpu::Fourcc::ARGB8888);
        for op in ops {
            frame.record(op);
        }
        let image = frame.finish(&EncodeDamage::Full, None);
        let off: Vec<_> = (0..64u32)
            .flat_map(|y| (0..64u32).map(move |x| (x, y)))
            .map(|(x, y)| (x, y, image.rgba(x, y)))
            .filter(|(_, _, p)| p.iter().zip(color).any(|(a, b)| a.abs_diff(b) > 1))
            .collect();
        assert!(
            off.is_empty(),
            "{} px off the layer's color {color:?}, the first (x, y, pixel): {:?}",
            off.len(),
            &off[..off.len().min(6)]
        );
    }
}
