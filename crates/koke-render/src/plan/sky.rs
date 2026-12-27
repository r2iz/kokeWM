// SPDX-License-Identifier: GPL-3.0-or-later
//! The draws of a sky ([`DrawOp::Sky`](crate::ops::DrawOp::Sky)): a quad whose texture
//! coordinates are the scene's points, which `sky.frag` turns into the directions they are
//! seen in.

use super::{Ndc, PushBytes, QuadPush};
use crate::ops::{SkyDraw, SkyWrap};

/// The push constant block `Quad` of `sky.frag` (116 bytes): the quad's, and from byte 64 the
/// sky's.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct SkyPush {
    /// The drawn quad; its texture coordinates are scene points.
    quad: QuadPush,
    /// The direction's change (right, down, ahead) a scene pixel right.
    along_x: [f32; 3],
    /// Its change a scene pixel down.
    along_y: [f32; 3],
    /// The direction at the scene's origin.
    origin: [f32; 3],
    /// Whether the image goes round the whole turn.
    around: bool,
}

impl SkyPush {
    /// The push constants of `draw` on `target`; `None` for a view that is not finite or
    /// takes every point to nothing.
    pub(super) fn new(draw: &SkyDraw, target: &Ndc) -> Option<Self> {
        // The shader normalizes the directions; their scale is brought near one before the
        // f64 values become f32.
        let largest = draw
            .view
            .iter()
            .flatten()
            .fold(0.0, |m: f64, v| m.max(v.abs()));
        if !draw.view.iter().flatten().all(|v| v.is_finite()) || largest <= 0.0 {
            return None;
        }
        let column = |i: usize| draw.view.map(|row| (row[i] / largest) as f32);
        let dst = draw.dst.to_f64();
        Some(Self {
            quad: QuadPush {
                dst: target.rect(draw.dst),
                color: [draw.alpha; 4],
                uv_origin: [dst.left() as f32, dst.top() as f32],
                uv_s: [dst.width() as f32, 0.0],
                uv_t: [0.0, dst.height() as f32],
            },
            along_x: column(0),
            along_y: column(1),
            origin: column(2),
            around: draw.wrap == SkyWrap::Around,
        })
    }

    /// Writes the block.
    pub(super) fn write_to(&self, out: &mut PushBytes) {
        self.quad.write_to(out);
        out.pad_to(64);
        for column in [self.along_x, self.along_y, self.origin] {
            out.push_f32s(&column);
            out.push_f32(0.0);
        }
        out.push_u32(u32::from(self.around));
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Framebuffer, Rect, Size};

    use super::super::{Draw, PipelineKind, Push, SceneDraws, Source};
    use super::*;
    use crate::BackdropKey;
    use crate::ops::DrawOp;

    fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect<i32, Framebuffer> {
        Rect::from_edges(l, t, r, b).unwrap()
    }

    fn sky(view: [[f64; 3]; 3]) -> DrawOp<u32> {
        DrawOp::Sky {
            tex: 3,
            draw: SkyDraw {
                dst: rect(20, 10, 180, 90),
                view,
                wrap: SkyWrap::Around,
                alpha: 0.5,
            },
            damage: vec![rect(0, 0, 100, 100), rect(100, 0, 200, 40)],
        }
    }

    fn draws_of(op: &DrawOp<u32>) -> Vec<Draw> {
        let scene = Size::new(200, 100).unwrap();
        let draws = SceneDraws {
            target: Ndc::new(scene),
            full: Rect::from_size(scene),
            drawable: |_: &BackdropKey| None,
            texture_size: |_: &u32| Size::new(65, 32).unwrap(),
            opaque: true,
            users: false,
        };
        draws.of(std::slice::from_ref(op), 0)
    }

    /// A sky blends its quad within each damage rectangle, sampling its texture linearly; its
    /// block has the quad's prefix, then the view's columns.
    #[test]
    fn a_sky_draws_a_quad_that_knows_its_scene_points() {
        let view = [[0.5, 0.0, -50.0], [0.0, 0.25, -12.5], [0.0, 0.0, 100.0]];
        let draws = draws_of(&sky(view));
        let scissors: Vec<_> = draws.iter().map(|d| d.scissor).collect();
        assert_eq!(scissors, [rect(20, 10, 100, 90), rect(100, 10, 180, 40)]);
        for draw in &draws {
            assert_eq!(draw.pipeline, PipelineKind::Sky);
            assert_eq!(
                draw.source,
                Some(Source::OpTexture {
                    op: 0,
                    filter: koke_gpu::Filter::Linear
                })
            );
            assert!(matches!(draw.push, Push::Sky(_)));
        }
        let floats: Vec<f32> = draws[0]
            .push
            .bytes()
            .as_chunks()
            .0
            .iter()
            .map(|b| f32::from_ne_bytes(*b))
            .collect();
        assert_eq!(floats[4..8], [0.5; 4], "the opacity");
        assert_eq!(floats[8..14], [20.0, 10.0, 160.0, 0.0, 0.0, 80.0]);
        assert_eq!(
            floats[16..28],
            [
                0.005, 0.0, 0.0, 0.0, 0.0, 0.0025, 0.0, 0.0, -0.5, -0.125, 1.0, 0.0
            ]
        );
        assert_eq!(floats[28].to_bits(), 1, "around the whole turn");
        assert_eq!(floats.len(), 29);
    }

    #[test]
    fn a_view_of_nothing_draws_nothing() {
        for view in [[[0.0; 3]; 3], [[f64::NAN; 3]; 3]] {
            assert!(draws_of(&sky(view)).is_empty());
        }
    }
}
