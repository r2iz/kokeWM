// SPDX-License-Identifier: GPL-3.0-or-later
//! What the scanout pass draws, as pixels without a GPU: scanout items through
//! [`FrameSpace`]'s own conversion, painted by koke-render's CPU reference.

use koke_geom::{Framebuffer, Rect};
use koke_render::EncodeDamage;
use koke_render::ops::{DrawOp, Filter, Premultiplied, ScanoutOp, TextureColor, TextureDraw};
use koke_render::reference::{Image8, RefFrame, RefTexture};
use smithay::backend::allocator::Fourcc as DrmFourcc;
use smithay::utils::{Physical, Rectangle, Transform};

use super::formats::fourcc_to_gpu;
use super::frame_ops::FrameSpace;
use crate::elements::scanout::ScanoutItem;

/// Red, green, blue and alpha bytes in memory, as a text's raster has them.
const RGBA: DrmFourcc = DrmFourcc::Abgr8888;

/// The scanout items of an upright output, ready to be painted on any thread.
pub(crate) struct ScanoutPicture {
    size: (u32, u32),
    ops: Vec<ScanoutOp<RefTexture>>,
}

impl ScanoutPicture {
    /// `layers`, back to front, on an output of `size` physical px; `None` if an item draws
    /// nothing.
    pub(crate) fn new(size: (u32, u32), layers: &[Vec<ScanoutItem>]) -> Option<Self> {
        let (w, h) = size;
        let output = Rectangle::<i32, Physical>::from_size((w as i32, h as i32).into());
        let space = FrameSpace {
            output_size: output.size,
            render_transform: Transform::Normal,
        };
        let op = |item: &ScanoutItem| match item {
            ScanoutItem::Shape(shape) => space.shape_on_scanout(shape, output, &[output]),
            ScanoutItem::Texture { texture, at, tint } => {
                let raster = texture.raster();
                let (width, height) = raster.size_px();
                let place = Rectangle::new(*at, (width as i32, height as i32).into());
                let image = Image8 {
                    width,
                    height,
                    stride: width * 4,
                    format: fourcc_to_gpu(RGBA),
                    bytes: raster.pixels().to_vec(),
                };
                space.texture_on_scanout(RefTexture { image }, place, *tint, output, &[output])
            }
        };
        let ops = layers.iter().flatten().map(op).collect::<Option<_>>()?;
        Some(Self { size, ops })
    }

    /// The output's width and height.
    pub(crate) fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The items over `areas`, back to front, on `backdrop`: rows of red, green, blue and
    /// alpha bytes. The colors are premultiplied.
    pub(crate) fn paint_over(
        &self,
        backdrop: [f32; 4],
        areas: &[(Rect<i32, Framebuffer>, [f32; 4])],
    ) -> Vec<u8> {
        let (width, height) = self.size;
        let whole = Rect::from_edges(0, 0, width as i32, height as i32).unwrap();
        let mut frame = RefFrame::new(width, height, fourcc_to_gpu(RGBA));
        frame.record(DrawOp::Clear {
            color: Premultiplied(backdrop),
            at: vec![whole],
        });
        for &(dst, color) in areas {
            frame.record(DrawOp::Solid {
                dst,
                damage: vec![whole],
                color: Premultiplied(color),
            });
        }
        for op in &self.ops {
            frame.record(on_scene(op.clone()));
        }
        frame.finish(&EncodeDamage::Full, None).bytes
    }
}

/// `op` as the same draw on the scene, which an SDR encode leaves alone.
fn on_scene(op: ScanoutOp<RefTexture>) -> DrawOp<RefTexture> {
    match op {
        ScanoutOp::Shape {
            shape,
            map,
            clip,
            damage,
        } => DrawOp::Sdf {
            shape,
            map,
            clip,
            damage,
        },
        ScanoutOp::Texture {
            mut tex,
            dst,
            uv_transform,
            tint,
            damage,
        } => {
            // The scene's texture draw has an opacity only.
            for pixel in tex.image.bytes.as_chunks_mut::<4>().0 {
                for (value, tint) in pixel.iter_mut().zip(tint.0) {
                    *value = (f32::from(*value) * tint).round() as u8;
                }
            }
            let (w, h) = (tex.image.width.into(), tex.image.height.into());
            DrawOp::Texture {
                draw: TextureDraw {
                    src: Rect::from_edges(0., 0., w, h).unwrap(),
                    dst,
                    uv_transform,
                    y_invert: false,
                    added_rows: 0,
                    alpha: 1.,
                    filter: Filter::Nearest,
                    color: TextureColor::BLEND_SPACE,
                },
                tex,
                damage,
                blend: true,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::renderer::Color32F;

    use super::*;
    use crate::elements::effect::{Radii, RoundedArea, SdfShape};

    fn red(left: f64, top: f64, right: f64, bottom: f64) -> ScanoutItem {
        ScanoutItem::Shape(SdfShape::Fill {
            area: RoundedArea {
                rect: Rect::from_edges(left, top, right, bottom).unwrap(),
                radii: Radii([0.; 4]),
            },
            color: Color32F::new(1., 0., 0., 1.),
        })
    }

    #[test]
    fn items_are_painted_over_the_areas_and_the_backdrop() {
        let layers = [vec![red(2., 2., 6., 6.)]];
        let picture = ScanoutPicture::new((8, 4), &layers).unwrap();
        assert_eq!(picture.size(), (8, 4));
        let area = Rect::from_edges(4, 0, 8, 4).unwrap();
        let pixels = picture.paint_over([0., 0., 0., 1.], &[(area, [0., 0., 1., 1.])]);
        assert_eq!(pixels.len(), 8 * 4 * 4);
        let at = |x: usize, y: usize| &pixels[(y * 8 + x) * 4..][..4];
        assert_eq!(at(0, 0), [0, 0, 0, 255]);
        assert_eq!(at(7, 0), [0, 0, 255, 255]);
        assert_eq!(at(3, 3), [255, 0, 0, 255]);
        assert_eq!(at(5, 3), [255, 0, 0, 255]);
    }

    #[test]
    fn an_item_that_draws_nothing_refuses_the_picture() {
        let layers = [vec![red(0., 0., 4., 4.), red(6., 0., 6., 4.)]];
        assert!(ScanoutPicture::new((8, 8), &layers).is_none());
    }
}
