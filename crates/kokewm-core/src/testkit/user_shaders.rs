// SPDX-License-Identifier: GPL-3.0-or-later
//! Users' shaders for GPU tests: pipelines of committed test SPIR-V made on the test's device
//! and looked up as a frame looks up the app's ([`UserPipelineLookup`]), so that a test draws
//! with a shader without the policy that declares it, its checker or its pipeline's process.

use std::rc::Rc;

use koke_gpu::spirv_bounds::Allowance;
use koke_gpu::testing::GpuTestEnv;
use koke_gpu::{Pipeline, PipelineDesc};
use koke_render::ops::UserValues;
use koke_render::{
    UserDrawKey, UserPipeline, UserPipelineLookup, UserShaderCost, UserVertex, ValidatedSpirv,
};

use super::gpu_fixture::GpuFixture;
use crate::fx::{ShaderDrawn, ShaderLook};

/// A window mesh's shader that keeps the window left of `p0.x` of its width, at an opacity of
/// `p0.y`, where the window's red is at least `p0.z` (koke-render's test data).
pub(crate) const CUT: &[u8] =
    include_bytes!("../../../koke-render/tests/gpu_tests/user/cut.frag.spv");

/// A window plane's shader that draws the window times `p[0]` (koke-render's test data).
const MIX: &[u8] = include_bytes!("../../../koke-render/tests/gpu_tests/user/mix.frag.spv");

/// The shader [`cutting`] the window on its mesh.
const CUT_KEY: UserDrawKey = UserDrawKey {
    shader: [11; 32],
    vertex: UserVertex::Mesh,
};
/// The shader [`thinning`] the window on its plane.
const MIX_KEY: UserDrawKey = UserDrawKey {
    shader: [12; 32],
    vertex: UserVertex::Plane,
};

/// The pipelines a frame finds, each with the bindings its shader samples.
struct TestShaders(Vec<(UserDrawKey, Pipeline, [bool; 2])>);

impl TestShaders {
    /// The pipeline of `spirv` under `key`, made on `env`'s device.
    fn pipeline(
        env: &GpuTestEnv,
        key: UserDrawKey,
        spirv: &[u8],
    ) -> (UserDrawKey, Pipeline, [bool; 2]) {
        let words = (spirv.as_chunks::<4>().0.iter())
            .map(|word| u32::from_le_bytes(*word))
            .collect();
        let shader = ValidatedSpirv::new(words, key.vertex, Allowance { demote: false }, true)
            .expect("a committed shader within the bounds");
        let (vertex, fragment) = shader.shaders();
        let desc = PipelineDesc {
            vertex,
            fragment,
            target: UserDrawKey::TARGET,
            blend: UserDrawKey::BLEND,
            geometry: key.geometry(),
        };
        let pipeline = env.device().create_pipeline(&desc);
        let samples = shader.checked().samples_bindings;
        (key, pipeline.expect("the test shader's pipeline"), samples)
    }
}

impl UserPipelineLookup for TestShaders {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        let (_, pipeline, samples) = self.0.iter().find(|(k, ..)| k == key)?;
        Some(UserPipeline {
            pipeline,
            samples: *samples,
            cost: UserShaderCost {
                instructions: 30,
                samples: 1,
            },
        })
    }
}

/// The frames of `gpu` find the test shaders' pipelines from now on.
pub(crate) fn install(gpu: &mut GpuFixture) {
    let shaders = [(CUT_KEY, CUT), (MIX_KEY, MIX)];
    let shaders = shaders.map(|(key, spirv)| TestShaders::pipeline(gpu.env(), key, spirv));
    let renderer = gpu.renderer();
    let mut renderer = renderer.borrow_mut();
    renderer.set_user_pipelines(Some(Rc::new(TestShaders(shaders.into()))));
}

/// The look of a window drawn on its mesh by the shader that keeps it left of `left` of its
/// width, at an opacity of `opacity`, where its red is at least `red`.
pub(crate) fn cutting(left: f32, opacity: f32, red: f32) -> ShaderLook {
    look(CUT_KEY, &[left, opacity, red])
}

/// The look of a window drawn on its plane by the shader that draws it at an opacity of
/// `opacity`.
pub(crate) fn thinning(opacity: f32) -> ShaderLook {
    look(MIX_KEY, &[opacity; 4])
}

fn look(pipeline: UserDrawKey, values: &[f32]) -> ShaderLook {
    let values = UserValues::packed(values, &[], pipeline.vertex);
    ShaderLook {
        key: pipeline.shader,
        effect: 1,
        values: Vec::new(),
        time: 0.0,
        second: None,
        drawn: Some(ShaderDrawn {
            pipeline,
            values: values.expect("few values"),
        }),
    }
}
