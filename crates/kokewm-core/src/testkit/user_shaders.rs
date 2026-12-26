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

/// The shader [`cutting`] the window on its mesh.
const CUT_KEY: UserDrawKey = UserDrawKey {
    shader: [11; 32],
    vertex: UserVertex::Mesh,
};

/// The pipelines a frame finds.
struct TestShaders(Vec<(UserDrawKey, Pipeline)>);

impl TestShaders {
    /// The pipeline of `spirv` under `key`, made on `env`'s device.
    fn pipeline(env: &GpuTestEnv, key: UserDrawKey, spirv: &[u8]) -> (UserDrawKey, Pipeline) {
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
        (key, pipeline.expect("the test shader's pipeline"))
    }
}

impl UserPipelineLookup for TestShaders {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        let (_, pipeline) = self.0.iter().find(|(k, _)| k == key)?;
        Some(UserPipeline {
            pipeline,
            samples: [true, false],
            cost: UserShaderCost {
                instructions: 30,
                samples: 1,
            },
        })
    }
}

/// The frames of `gpu` find the test shaders' pipelines from now on.
pub(crate) fn install(gpu: &mut GpuFixture) {
    let shaders = TestShaders(vec![TestShaders::pipeline(gpu.env(), CUT_KEY, CUT)]);
    let renderer = gpu.renderer();
    let mut renderer = renderer.borrow_mut();
    renderer.set_user_pipelines(Some(Rc::new(shaders)));
}

/// The look of a window drawn on its mesh by the shader that keeps it left of `left` of its
/// width, at an opacity of `opacity`, where its red is at least `red`.
pub(crate) fn cutting(left: f32, opacity: f32, red: f32) -> ShaderLook {
    let values = UserValues::packed(&[left, opacity, red], &[], CUT_KEY.vertex);
    ShaderLook {
        key: CUT_KEY.shader,
        effect: 1,
        values: Vec::new(),
        time: 0.0,
        second: None,
        drawn: Some(ShaderDrawn {
            pipeline: CUT_KEY,
            values: values.expect("three values"),
        }),
    }
}
