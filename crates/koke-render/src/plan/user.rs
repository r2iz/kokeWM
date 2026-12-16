// SPDX-License-Identifier: GPL-3.0-or-later
//! The draws of a user's shader ([`DrawOp::User`](crate::ops::DrawOp::User); m7-plan 4.7,
//! ABI v1): the plane's or mesh's draw of the built-in path with the user pipeline and its
//! 256-byte block, the window's texture at binding 0 and the op's second image at binding 1
//! (a transparent 1×1 image where it has none, its backdrop is not drawn, or it is a bent
//! surface's backdrop). Before a frame is planned, [`resolve_user_draws`] turns each user
//! draw without a ready pipeline, each of a YCbCr plane, and each the frame's common budget
//! refuses ([`UserBudget`]), into its fallback.

use koke_geom::{Buffer, Framebuffer, Rect, Size};

use super::mesh::MeshPush;
use super::{
    Draw, PipelineKind, PlanePush, PlaneQuad, Push, Source, damage_scissors, floats, gpu_filter,
    plane_uv,
};
use crate::backdrop::{BackdropKey, Drawable};
use crate::ops::{DrawOp, Premultiplied, UserDraw, UserSecond, UserSurface};
use crate::user_budget::{UserBudget, UserShaderCost, UserVerdict};
use crate::user_lookup::UserDrawKey;

/// The block of a user's shader (ABI v1: 256 bytes).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum UserPush {
    /// On a plane: `plane.frag`'s block (152 bytes), 8 bytes of alignment, `koke_tpsx`
    /// (time, 0, scale, 0), `koke_size`, `p[4]`.
    Plane {
        plane: PlanePush,
        tpsx: [f32; 4],
        size: [f32; 4],
        p: [f32; 16],
    },
    /// On a mesh: `mesh.vert`'s block (240 bytes), then `p0`.
    Mesh { mesh: MeshPush, p0: [f32; 4] },
}

impl UserPush {
    /// The block's bytes (std430).
    pub(super) fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Plane {
                plane,
                tpsx,
                size,
                p,
            } => {
                let mut bytes = plane.bytes();
                bytes.resize(160, 0);
                bytes.extend(floats(&[tpsx.as_slice(), size, p].concat()));
                bytes
            }
            Self::Mesh { mesh, p0 } => {
                let mut bytes = mesh.bytes();
                bytes.extend(floats(p0));
                bytes
            }
        }
    }
}

impl<A, S> super::SceneDraws<A, S> {
    /// Adds the draws of user draw `draw` of the texture of `texture` size and `second`, the
    /// operation at `index`, limited to `damage`.
    pub(super) fn user<T>(
        &self,
        index: usize,
        draw: &UserDraw,
        texture: Size<i32, Buffer>,
        second: &UserSecond<T>,
        damage: &[Rect<i32, Framebuffer>],
        draws: &mut Vec<Draw>,
    ) where
        A: Fn(&BackdropKey) -> Option<Drawable>,
    {
        let values = *draw.values.get();
        let (push, bounds, filter) = match &draw.surface {
            UserSurface::Plane(plane) => {
                let Some(uv) = plane_uv(&plane.sampling, texture) else {
                    return;
                };
                let Some((quad, bounds)) = PlaneQuad::new(&plane.place, &self.target) else {
                    return;
                };
                let push = UserPush::Plane {
                    plane: PlanePush::new(quad, &plane.place, plane.tint.0, uv),
                    tpsx: [draw.time, 0.0, draw.scale, 0.0],
                    size: draw.size,
                    p: values,
                };
                (push, bounds, plane.filter)
            }
            UserSurface::Mesh(mesh) => {
                let Some(uv) = plane_uv(&mesh.sampling, texture) else {
                    return;
                };
                let Some(bounds) = mesh.bounds().and_then(|b| b.round_out().ok()) else {
                    return;
                };
                let push = UserPush::Mesh {
                    mesh: MeshPush::new(mesh, &self.target, uv),
                    p0: [values[0], values[1], values[2], values[3]],
                };
                (push, bounds, mesh.filter)
            }
        };
        let source = Source::OpTexture {
            op: index,
            filter: gpu_filter(filter),
        };
        let second = match second {
            UserSecond::Clear => Source::Blank,
            UserSecond::Texture(_) => Source::OpNewTexture {
                op: index,
                filter: gpu_filter(filter),
            },
            // A bent surface has no backdrop (m7-plan 4.7).
            UserSecond::Backdrop(key) => match (&draw.surface, (self.drawable)(key)) {
                (UserSurface::Plane(_), Some(_)) => Source::Backdrop { op: index },
                _ => Source::Blank,
            },
        };
        for scissor in damage_scissors(damage, bounds, self.full) {
            draws.push(Draw {
                pipeline: PipelineKind::User(draw.pipeline),
                scissor,
                push: Push::User(push),
                source: Some(source),
                second: Some(second),
            });
        }
    }
}

/// Turns each user draw of `ops` whose pipeline `ready` does not hold (it gives a ready one's
/// cost), each of a YCbCr plane (which only the YCbCr pipelines' immutable sampler reads, not
/// a user pipeline's), and each `budget` refuses, in order, into its fallback (the window's
/// built-in draw). The budget counts a draw's physical area within its damage and `scene`.
/// The pipelines of the draws left, those that shade a pixel (J-7397).
pub(crate) fn resolve_user_draws<T>(
    ops: &mut [DrawOp<T>],
    scene: Rect<i32, Framebuffer>,
    budget: &mut UserBudget,
    ready: impl Fn(&UserDrawKey) -> Option<UserShaderCost>,
) -> Vec<UserDrawKey> {
    let mut drawn = Vec::new();
    for op in ops {
        let DrawOp::User { draw, damage, .. } = op else {
            continue;
        };
        let ycbcr =
            matches!(&draw.surface, UserSurface::Plane(plane) if plane.color.ycbcr().is_some());
        let area = drawn_area(&draw.surface, damage, scene);
        let admitted = !ycbcr
            && ready(&draw.pipeline)
                .is_some_and(|cost| budget.admit(area, cost) == UserVerdict::Draw);
        if admitted {
            if area > 0 {
                drawn.push(draw.pipeline);
            }
            continue;
        }
        let placeholder = DrawOp::Clear {
            color: Premultiplied([0.0; 4]),
            at: Vec::new(),
        };
        if let DrawOp::User {
            tex, draw, damage, ..
        } = std::mem::replace(op, placeholder)
        {
            *op = draw.fallback(tex, damage);
        }
    }
    drawn
}

/// The physical pixels a user draw of `surface` may shade within `damage` and `scene`: its
/// bounds (a plane's projected with a pixel around it, as its quad is drawn; a mesh's) in each
/// damage rectangle, overlaps counted again (an upper bound). A mesh counts at least the cells
/// of its grid in each damage rectangle, a cell as often as it may shade a pixel, so that a
/// mesh folded over itself counts each layer of its fold (CX15-2). None for one that draws
/// nothing.
fn drawn_area(
    surface: &UserSurface,
    damage: &[Rect<i32, Framebuffer>],
    scene: Rect<i32, Framebuffer>,
) -> u64 {
    let bounds = match surface {
        UserSurface::Plane(plane) => {
            let place = &plane.place;
            (!place.plane.is_empty())
                .then(|| place.transform.project(place.plane).ok())
                .flatten()
                .and_then(|p| p.bounds().grown(PlaneQuad::MARGIN_PX).ok())
        }
        UserSurface::Mesh(mesh) => mesh.bounds(),
    };
    let Some(bounds) = bounds.and_then(|b| b.round_out().ok()) else {
        return 0;
    };
    let in_bounds: u64 = damage
        .iter()
        .filter_map(|d| d.intersection(&bounds)?.intersection(&scene))
        .map(|r| u64::from(r.width().unsigned_abs()) * u64::from(r.height().unsigned_abs()))
        .sum();
    let UserSurface::Mesh(mesh) = surface else {
        return in_bounds;
    };
    let scene = scene.to_f64();
    let cells: f64 = mesh
        .surface
        .cell_bounds()
        .flat_map(|cell| {
            damage
                .iter()
                .filter_map(move |d| d.to_f64().intersection(&cell)?.intersection(&scene))
        })
        .map(|r| r.width() * r.height())
        .sum();
    // Within the scene: far below u64's range.
    in_bounds.max(cells.ceil() as u64)
}

#[cfg(test)]
mod tests;
