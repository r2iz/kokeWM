// SPDX-License-Identifier: GPL-3.0-or-later
//! The seam between a frame's user draws ([`DrawOp::User`](crate::ops::DrawOp::User)) and the
//! user pipelines (m7-plan 4.7, G3/G4): the frame looks a pipeline up by its
//! [`UserDrawKey`] in what the caller gives it ([`FrameRecorder::user_pipelines`]), and
//! draws the op's fallback where none is ready. Who makes the pipelines and keeps them (a
//! generation's table, made on a worker) is the lookup's own: the frame never makes one.
//! G4's table is [`UserPipelines`](crate::UserPipelines), keyed by the fuller
//! [`UserPipelineKey`](crate::UserPipelineKey); making it answer this lookup is round 2's.
//!
//! A pipeline a lookup answers with is made as the renderer makes its own: the key's
//! vertex stage and the checked fragment stage ([`ValidatedSpirv::shaders`]), the scene's
//! format ([`UserDrawKey::TARGET`]), premultiplied-over ([`UserDrawKey::BLEND`]) and
//! the vertex stage's geometry ([`UserDrawKey::geometry`]), on the frame's device.
//!
//! [`FrameRecorder::user_pipelines`]: crate::FrameRecorder::user_pipelines
//! [`ValidatedSpirv::shaders`]: crate::ValidatedSpirv::shaders

use koke_gpu::{Blend, Geometry, ImageFormat, Pipeline};

use crate::ops::MESH_CELLS;
use crate::validated_spirv::UserVertex;

/// The most user draws of a frame: those past it draw their fallback (G0's proposal of the
/// concurrent count, J-7200; the common budget is G5's).
pub const MAX_USER_DRAWS: usize = 8;

/// Names a user pipeline: the SHA-256 of the checked shader's words (the checker's output)
/// and the vertex stage its kind draws it with. The format and the blend are the scene's.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UserDrawKey {
    /// The SHA-256 of the checked words.
    pub shader: [u8; 32],
    /// The vertex stage.
    pub vertex: UserVertex,
}

impl UserDrawKey {
    /// The format a user pipeline draws into: the scene's.
    pub const TARGET: ImageFormat = ImageFormat::Rgba16Float;
    /// How a user pipeline blends: premultiplied over the scene.
    pub const BLEND: Blend = Blend::PremultipliedOver;

    /// The geometry of its vertex stage: a plane's quad, a mesh's grid.
    pub fn geometry(self) -> Geometry {
        match self.vertex {
            UserVertex::Plane => Geometry::Quad,
            UserVertex::Mesh => Geometry::Grid {
                cols: MESH_CELLS,
                rows: MESH_CELLS,
            },
        }
    }
}

/// A user pipeline ready to draw: the pipeline, and whether its shader samples binding 0 and
/// binding 1 (`ValidatedSpirv::checked().samples_bindings`).
#[derive(Copy, Clone, Debug)]
pub struct UserPipeline<'a> {
    /// The pipeline, of the frame's device.
    pub pipeline: &'a Pipeline,
    /// Whether it samples binding 0 and binding 1.
    pub samples: [bool; 2],
    /// What its shader costs a draw besides its area (the checker's weighted instruction
    /// count and samples): what the frame's common budget counts (G5, CX2-11).
    pub cost: crate::UserShaderCost,
}

/// The user pipelines a frame may draw with.
pub trait UserPipelineLookup {
    /// The pipeline of `key`, if one is ready.
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>>;
}

impl std::fmt::Debug for dyn UserPipelineLookup + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UserPipelineLookup")
    }
}
