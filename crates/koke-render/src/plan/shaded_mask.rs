// SPDX-License-Identifier: GPL-3.0-or-later
//! The masks of a frame's glasses that a user's shader draws ([`DrawOp::ShadedGlass`]):
//! the shader draws the mask on the glass's surface into an image of the framebuffer's pixels
//! under the surface, before the frame's scene passes, and the glass then reads its coverage
//! there, pixel for pixel. The shader so decides where the glass shows as it decides where the
//! window over it does (same surface, same values).
//!
//! | Rule | Why |
//! |---|---|
//! | the masks are counted in the frame's common budget after all its other user draws | a mask never takes the place of a window's own draw |
//! | a mask counts all it may shade, whatever the damage | a glass within the budget in one frame and past it in the next would show in the damaged parts alone |
//! | a mask that is refused, has no ready pipeline or gets no image leaves no glass | the mask as it lies would blur where the shader cleared the window |

use koke_geom::{Affine2, Buffer, Framebuffer, Rect, Size, Transform};

use super::user::drawn_area;
use crate::ops::{
    CornerRadii, DrawOp, Filter, MeshDraw, MeshSurface, PlaneDraw, PlanePlace, Premultiplied,
    Sampling, UserDraw, UserSecond, UserSurface,
};
use crate::user_budget::{UserBudget, UserShaderCost, UserVerdict};
use crate::user_lookup::UserDrawKey;

/// A mask that a user's shader draws in this frame, at its image's top-left corner.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShadedMask<T> {
    /// The image it is drawn in, cleared before.
    pub(crate) image: T,
    /// Its draw, in the image's coordinates.
    pub(crate) op: DrawOp<T>,
}

/// Turns each glass of `ops` whose mask a user's shader draws ([`DrawOp::ShadedGlass`]) into one
/// of a plain mask ([`DrawOp::MeshGlass`]): the image, of `image`, that the shader draws in first
/// (the draws returned, in order); an image of `image` holds at least the size it asks for. A
/// glass `budget` refuses its mask, whose pipeline `ready` does not hold (it gives a ready one's
/// cost), whose surface lies off `scene`, or for whose mask there is no image draws nothing. An
/// error of `image` ends it.
pub(crate) fn resolve_shaded_masks<T: Clone, E>(
    ops: &mut [DrawOp<T>],
    scene: Size<i32, Framebuffer>,
    budget: &mut UserBudget,
    ready: impl Fn(&UserDrawKey) -> Option<UserShaderCost>,
    mut image: impl FnMut(Size<i32, Buffer>) -> Result<Option<T>, E>,
) -> Result<Vec<ShadedMask<T>>, E> {
    let scene = Rect::from_size(scene);
    let mut masks = Vec::new();
    for op in ops {
        let DrawOp::ShadedGlass {
            key,
            mask,
            draw,
            damage,
        } = op
        else {
            continue;
        };
        let place = MaskPlace::of(&draw.surface, damage, scene).filter(|_| {
            let area = drawn_area(&draw.surface, &[scene], scene);
            ready(&draw.pipeline).is_some_and(|cost| budget.admit(area, cost) == UserVerdict::Draw)
        });
        let leased = match &place {
            Some(place) => image(place.size())?,
            None => None,
        };
        let (Some(place), Some(image)) = (place, leased) else {
            damage.clear();
            continue;
        };
        let glass = DrawOp::MeshGlass {
            key: key.clone(),
            mask: image.clone(),
            draw: place.read(),
            damage: std::mem::take(damage),
        };
        masks.push(ShadedMask {
            image,
            op: place.drawn(mask.clone(), draw),
        });
        *op = glass;
    }
    Ok(masks)
}

/// Where a mask is drawn: the scene's pixels under its surface, and those of them its glass
/// draws in this frame.
struct MaskPlace {
    on_scene: Rect<i32, Framebuffer>,
    damage: Vec<Rect<i32, Framebuffer>>,
}

impl MaskPlace {
    /// The place of the mask of a glass on `surface` within `damage`; `None` if it draws no
    /// pixel of `scene`.
    fn of(
        surface: &UserSurface,
        damage: &[Rect<i32, Framebuffer>],
        scene: Rect<i32, Framebuffer>,
    ) -> Option<Self> {
        let on_scene = surface.reach()?.intersection(&scene)?;
        let damage: Vec<_> = damage
            .iter()
            .filter_map(|d| d.intersection(&on_scene))
            .collect();
        (!damage.is_empty()).then_some(Self { on_scene, damage })
    }

    /// The size of its image.
    fn size(&self) -> Size<i32, Buffer> {
        Size::new(self.on_scene.width(), self.on_scene.height())
            .expect("an intersection is not empty")
    }

    /// `draw` of the mask `lying`, in its image.
    fn drawn<T>(&self, lying: T, draw: &UserDraw) -> DrawOp<T> {
        let (left, top) = (self.on_scene.left(), self.on_scene.top());
        let into_image = Affine2::translation(-f64::from(left), -f64::from(top));
        let moved = |r: &Rect<i32, Framebuffer>| {
            Rect::from_edges(
                r.left() - left,
                r.top() - top,
                r.right() - left,
                r.bottom() - top,
            )
            .expect("a part of the place, moved to its corner")
        };
        let surface = match draw.surface {
            UserSurface::Mesh(mesh) => UserSurface::Mesh(MeshDraw {
                surface: mesh.surface.mapped(&into_image),
                ..mesh
            }),
            UserSurface::Plane(plane) => UserSurface::Plane(PlaneDraw {
                place: PlanePlace {
                    transform: plane.place.transform.then(&into_image.homography()),
                    ..plane.place
                },
                ..plane
            }),
        };
        DrawOp::User {
            tex: lying,
            second: UserSecond::Clear,
            draw: UserDraw { surface, ..*draw },
            damage: self.damage.iter().map(moved).collect(),
        }
    }

    /// The surface through which its glass reads its image, pixel for pixel.
    fn read(&self) -> MeshDraw {
        let on_scene = self.on_scene.to_f64();
        let (w, h) = (on_scene.width(), on_scene.height());
        MeshDraw {
            sampling: Sampling {
                src: Rect::from_edges(0.0, 0.0, w, h).expect("a size that is not empty"),
                uv_transform: Transform::Normal,
                y_invert: false,
            },
            surface: MeshSurface::flat(on_scene),
            size: Size::new(w, h).expect("a size that is not empty"),
            radii: CornerRadii::SQUARE,
            tint: Premultiplied([1.0; 4]),
            filter: Filter::Nearest,
            adapt: None,
        }
    }
}

#[cfg(test)]
mod tests;
