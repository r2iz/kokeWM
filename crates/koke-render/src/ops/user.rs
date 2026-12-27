// SPDX-License-Identifier: GPL-3.0-or-later
//! A window's effect drawn by a user's fragment shader ([`DrawOp::User`]; m7-plan 4.7, ABI v1):
//! the plane or mesh the built-in draw of the window would cover, its layer (or snapshot) at
//! binding 0, an optional second image at binding 1, and the values ABI v1 passes.

use crate::backdrop::BackdropKey;
use crate::user_lookup::UserDrawKey;
use crate::validated_spirv::UserVertex;

use super::{DrawOp, Framebuffer, MeshDraw, PLANE_MARGIN_PX, PlaneDraw, Rect};

/// The most user values of a shader on a plane (`p[4]`; ABI v1).
pub const MAX_PLANE_VALUES: usize = 16;
/// The most user values of a shader on a mesh (`p0`; ABI v1).
pub const MAX_MESH_VALUES: usize = 4;

/// What a user's shader draws on, as the window's built-in draw would: a plane or a mesh. Its
/// own units are what `v_local` (location 0) reads.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum UserSurface {
    /// A plane (`plane.vert`).
    Plane(PlaneDraw),
    /// A bent surface (`mesh.vert`).
    Mesh(MeshDraw),
}

impl UserSurface {
    /// The vertex stage it is drawn with.
    pub fn vertex(&self) -> UserVertex {
        match self {
            Self::Plane(_) => UserVertex::Plane,
            Self::Mesh(_) => UserVertex::Mesh,
        }
    }

    /// The pixels a draw on it may shade: a plane's projected bounds with the pixel its quad
    /// reaches past them, a mesh's bounds. `None` if it draws nothing.
    pub fn reach(&self) -> Option<Rect<i32, Framebuffer>> {
        let bounds = match self {
            Self::Plane(PlaneDraw { place, .. }) if !place.plane.is_empty() => {
                let seen = place.transform.project(place.plane).ok()?;
                seen.bounds().grown(PLANE_MARGIN_PX).ok()?
            }
            Self::Plane(_) => return None,
            Self::Mesh(mesh) => mesh.bounds()?,
        };
        bounds.round_out().ok()
    }
}

/// What binding 1 of a user's shader reads ([`DrawOp::User`]).
#[derive(Clone, Debug, PartialEq)]
pub enum UserSecond<T> {
    /// Nothing: a transparent 1×1 image (also on bent and offscreen layers, which have no
    /// backdrop).
    Clear,
    /// A texture: the window's old content (an effect of the old and the new).
    Texture(T),
    /// The capture of what lies behind the window (`BackdropEffect::Copy`); transparent where
    /// the frame does not draw it, and on a bent surface (which has no backdrop).
    Backdrop(BackdropKey),
}

/// The user values of a shader, the static ones first and the animated ones after them
/// (ABI v1's `p[4]` on a plane, `p0` on a mesh); the rest are 0.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UserValues([f32; MAX_PLANE_VALUES]);

impl UserValues {
    /// `statics`, then `animated`, for a shader drawn with `vertex`; `None` past its count
    /// ([`MAX_PLANE_VALUES`], [`MAX_MESH_VALUES`]).
    pub fn packed(statics: &[f32], animated: &[f32], vertex: UserVertex) -> Option<Self> {
        let most = match vertex {
            UserVertex::Plane => MAX_PLANE_VALUES,
            UserVertex::Mesh => MAX_MESH_VALUES,
        };
        if statics.len() + animated.len() > most {
            return None;
        }
        let mut values = [0.0; MAX_PLANE_VALUES];
        for (slot, value) in values.iter_mut().zip(statics.iter().chain(animated)) {
            *slot = *value;
        }
        Some(Self(values))
    }

    /// The values in the push block's order.
    pub fn get(&self) -> &[f32; MAX_PLANE_VALUES] {
        &self.0
    }
}

/// How a user's shader draws a window's effect ([`DrawOp::User`]).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UserDraw {
    /// Its pipeline (the frame's lookup holds it, or the op draws its fallback).
    pub pipeline: UserDrawKey,
    /// What it covers, as the window's built-in draw would (its fallback).
    pub surface: UserSurface,
    /// Seconds since the effect began (`koke_tpsx.x`; a plane's alone).
    pub time: f32,
    /// The output's scale (`koke_tpsx.z`; a plane's alone).
    pub scale: f32,
    /// The window's layer: physical width and height, logical width and height
    /// (`koke_size`; a plane's alone).
    pub size: [f32; 4],
    /// Its user values.
    pub values: UserValues,
}

impl UserDraw {
    /// What draws instead of it, of `tex` limited to `damage`: the window's built-in draw of
    /// the same surface (no user pipeline ready, past the frame's user draws, or a pass that
    /// draws no user shader).
    pub fn fallback<T>(self, tex: T, damage: Vec<Rect<i32, Framebuffer>>) -> DrawOp<T> {
        match self.surface {
            UserSurface::Plane(draw) => DrawOp::Plane { tex, draw, damage },
            UserSurface::Mesh(draw) => DrawOp::Mesh { tex, draw, damage },
        }
    }
}
