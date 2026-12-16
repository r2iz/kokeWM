// SPDX-License-Identifier: GPL-3.0-or-later
//! A user's fragment shader that kokeWM checked (m7-plan 4.7; ADR-014's M7 G1 addendum):
//! words that `spirv-val` accepted in the checking child, checked once here against the
//! bounds and the interface of their kind, then handed to pipelines as often as the device
//! is rebuilt without being checked again.

use std::sync::Arc;

use koke_gpu::ShaderCode;
use koke_gpu::spirv_bounds::{self, Allowance, BoundsError, Checked, Interface};

use crate::plan::PipelineKind;

/// The built-in vertex stage a user's shader is drawn with, which its kind chooses.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UserVertex {
    /// `plane.vert`: a window effect on a plane, and a UI node's fill.
    Plane,
    /// `mesh.vert`: a window effect on a mesh.
    Mesh,
}

impl UserVertex {
    /// The vertex stage's committed words.
    pub fn spirv(self) -> &'static [u32] {
        match self {
            Self::Plane => PipelineKind::Plane.vertex_spirv(),
            Self::Mesh => PipelineKind::Mesh.vertex_spirv(),
        }
    }
}

/// A user's fragment shader within its bounds, with what the post checks found in it.
/// Cheap to clone: the words are shared.
#[derive(Clone, Debug)]
pub struct ValidatedSpirv {
    words: Arc<[u32]>,
    vertex: UserVertex,
    checked: Checked,
}

impl ValidatedSpirv {
    /// Checks `words` against the bounds (`spirv_bounds::post`) and against `vertex` with
    /// binding 0 there or not (`window_image`), and keeps them.
    ///
    /// The words must be ones the checking child's `spirv-val --target-env vulkan1.3`
    /// accepted (its verdict, matched by the words' SHA-256; m7-plan 4.7): the rest of
    /// SPIR-V validity cannot be checked in this process. kokeWM's callers are its checker's
    /// re-check of a child's answer, the checking child itself after `spirv-val`, and the
    /// pipeline helper on words that re-check produced.
    pub fn new(
        words: Arc<[u32]>,
        vertex: UserVertex,
        allowance: Allowance,
        window_image: bool,
    ) -> Result<Self, BoundsError> {
        let interface = Interface {
            vertex: vertex.spirv(),
            window_image,
        };
        let checked = spirv_bounds::post(&words, allowance, &interface)?;
        Ok(Self {
            words,
            vertex,
            checked,
        })
    }

    /// The words.
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// The vertex stage it is drawn with.
    pub fn vertex(&self) -> UserVertex {
        self.vertex
    }

    /// What the post checks found: the instructions, samples, bindings and the device
    /// features its pipelines need.
    pub fn checked(&self) -> &Checked {
        &self.checked
    }

    /// The vertex and fragment stages, for `GpuDevice::create_pipeline`.
    #[allow(
        unsafe_code,
        reason = "ADR-014: vouches for SPIR-V the checking child validated"
    )]
    pub fn shaders(&self) -> (ShaderCode<'_>, ShaderCode<'_>) {
        // SAFETY: the vertex stage is a committed module of `shaders/spv`, which
        // `scripts/compile-shaders.sh` validates with `spirv-val --target-env vulkan1.3`.
        let vertex = unsafe { ShaderCode::from_validated_words(self.vertex.spirv()) };
        // SAFETY: `new` takes only words that the checking child's `spirv-val --target-env
        // vulkan1.3` accepted (kokeWM's checker matches them by their SHA-256), and the
        // pure post checks held on them here.
        let fragment = unsafe { ShaderCode::from_validated_words(&self.words) };
        (vertex, fragment)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use koke_gpu::spirv_bounds::{Allowance, BoundsError};

    use super::{UserVertex, ValidatedSpirv};
    use crate::plan::PipelineKind;

    const NO_DISCARD: Allowance = Allowance { demote: false };

    fn plane_frag() -> Arc<[u32]> {
        PipelineKind::Plane.fragment_spirv().into()
    }

    #[test]
    fn a_window_shader_is_checked_once_and_hands_out_its_stages() {
        let shader = ValidatedSpirv::new(plane_frag(), UserVertex::Plane, NO_DISCARD, true)
            .expect("plane.frag is within the bounds");
        assert_eq!(shader.checked().samples_bindings, [true, false]);
        let (vertex, fragment) = shader.shaders();
        assert_eq!(vertex.words(), UserVertex::Plane.spirv());
        assert_eq!(fragment.words(), &plane_frag()[..]);
        assert_eq!(shader.clone().words(), shader.words());
    }

    #[test]
    fn a_ui_fill_may_not_sample_binding_0() {
        let refused = ValidatedSpirv::new(plane_frag(), UserVertex::Plane, NO_DISCARD, false);
        assert!(
            matches!(refused, Err(BoundsError::Interface(_))),
            "{refused:?}"
        );
    }

    #[test]
    fn a_shader_whose_inputs_the_vertex_stage_lacks_is_refused() {
        let refused = ValidatedSpirv::new(
            PipelineKind::Encode.fragment_spirv().into(),
            UserVertex::Mesh,
            NO_DISCARD,
            true,
        );
        assert!(refused.is_err(), "{refused:?}");
    }
}
