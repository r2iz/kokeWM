// SPDX-License-Identifier: GPL-3.0-or-later
//! What a renderer generation's frames look their user pipelines up in (m7-plan 4.7; J-7292):
//! the built pipelines of the wanted shaders, by the frame's [`UserDrawKey`], with what the
//! post checks found of each shader (the bindings it samples; the checker's weighted
//! instruction count N and sample count S, which the common budget reads: J-7199).
//!
//! The app makes one from its [`ShaderPipelines`] and the generation's table whenever a
//! pipeline lands or leaves, and hands it to that generation's renderer alone
//! (`VkRenderer::set_user_pipelines`): its pipelines are that table's, so a rebuilt renderer,
//! which starts without one, holds none of the old device's (ADR-021).

use std::collections::HashMap;

use koke_gpu::Pipeline;
use koke_render::{UserDrawKey, UserPipeline, UserPipelineKey, UserPipelineLookup, UserShaderCost};

use super::pipelines::ShaderPipelines;

/// A built pipeline and what the frame and the budget read of its shader.
#[derive(Clone, Debug)]
pub(crate) struct ReadyEntry<P> {
    pub(crate) pipeline: P,
    /// Whether the shader samples binding 0 and binding 1.
    pub(crate) samples: [bool; 2],
    /// The checker's weighted instruction count (N).
    pub(crate) instructions: u32,
    /// The checker's sample count (S).
    pub(crate) sample_count: u32,
}

impl<P> ReadyEntry<P> {
    /// What the frame's common budget counts of its shader besides the area: N and S (J-7199).
    pub(crate) fn cost(&self) -> UserShaderCost {
        UserShaderCost {
            instructions: self.instructions,
            samples: self.sample_count,
        }
    }
}

/// The ready user pipelines of one generation, by the frame's key.
#[derive(Clone, Debug)]
pub(crate) struct ReadyPipelines<P = Pipeline> {
    entries: HashMap<UserDrawKey, ReadyEntry<P>>,
}

impl<P: Clone> ReadyPipelines<P> {
    /// The wanted pipelines of `pipelines` that `built` (the generation's table) holds.
    pub(crate) fn of(
        pipelines: &ShaderPipelines,
        built: impl Fn(&UserPipelineKey) -> Option<P>,
    ) -> Self {
        let entries = pipelines
            .wanted_keys()
            .filter_map(|(key, wanted)| {
                let pipeline = built(key)?;
                let draw = UserDrawKey {
                    shader: key.words,
                    vertex: key.vertex,
                };
                let entry = ReadyEntry {
                    pipeline,
                    samples: wanted.shader.checked().samples_bindings,
                    instructions: wanted.instructions,
                    sample_count: wanted.samples,
                };
                Some((draw, entry))
            })
            .collect();
        Self { entries }
    }

    /// Whether none is ready.
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry of `key`, if its pipeline is ready.
    pub(crate) fn entry(&self, key: &UserDrawKey) -> Option<&ReadyEntry<P>> {
        self.entries.get(key)
    }

    /// The keys of the ready pipelines.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &UserDrawKey> {
        self.entries.keys()
    }
}

impl UserPipelineLookup for ReadyPipelines<Pipeline> {
    fn pipeline(&self, key: &UserDrawKey) -> Option<UserPipeline<'_>> {
        self.entries.get(key).map(|entry| UserPipeline {
            pipeline: &entry.pipeline,
            samples: entry.samples,
            cost: entry.cost(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use koke_render::{UserDrawKey, UserShaderCost, UserVertex, ValidatedSpirv};
    use sha2::{Digest as _, Sha256};

    use super::ReadyPipelines;
    use crate::app::shaders::child::words_bytes;
    use crate::app::shaders::pipelines::{Need, ShaderPipelines, pipeline_key};
    use crate::app::shaders::recheck::CheckedShader;
    use crate::app::shaders::source::{ShaderKey, ShaderKind};
    use crate::app::shaders::testdata;

    /// J-7292: the frame's key (the checked words' SHA-256, the vertex stage) finds the
    /// table's pipeline of the scene's format and blend, with the shader's N and S (J-7199).
    #[test]
    fn the_frames_key_finds_the_built_pipeline_with_its_shaders_counts() {
        let words = testdata::plain();
        let kind = ShaderKind::WindowPlane;
        let shader =
            ValidatedSpirv::new(words.clone().into(), kind.vertex(), kind.allowance(), true)
                .unwrap();
        let sha: [u8; 32] = Sha256::digest(words_bytes(&words)).into();
        let (instructions, samples) = (shader.checked().instructions, shader.checked().samples);
        let mut pipelines = ShaderPipelines::never();
        pipelines.set_wanted([Need {
            key: ShaderKey([1; 32]),
            kind,
            shader: Arc::new(CheckedShader {
                shader,
                output_sha256: sha,
            }),
        }]);
        let built = pipeline_key(sha, kind);
        let ready = ReadyPipelines::of(&pipelines, |key| (*key == built).then_some(7_u32));
        let draw = UserDrawKey {
            shader: sha,
            vertex: UserVertex::Plane,
        };
        let entry = ready.entry(&draw).expect("ready");
        assert_eq!(entry.pipeline, 7);
        assert_eq!(entry.samples, [true, false]);
        assert_eq!(
            (entry.instructions, entry.sample_count),
            (instructions, samples)
        );
        let mesh = UserDrawKey {
            vertex: UserVertex::Mesh,
            ..draw
        };
        assert!(ready.entry(&mesh).is_none(), "another vertex stage");
        let none = ReadyPipelines::of(&pipelines, |_| None::<u32>);
        assert!(none.is_empty());
    }

    /// The integration's seam of wave G round 2: what the lookup answers the frame carries
    /// the checker's N and S of the shader, so the common budget (G5) reads real counts, not
    /// the zero cost that would never reach its weight limit.
    #[test]
    fn the_lookups_answer_costs_what_the_checker_counted() {
        let words = testdata::plain();
        let kind = ShaderKind::WindowPlane;
        let shader =
            ValidatedSpirv::new(words.clone().into(), kind.vertex(), kind.allowance(), true)
                .unwrap();
        let sha: [u8; 32] = Sha256::digest(words_bytes(&words)).into();
        let counted = UserShaderCost {
            instructions: shader.checked().instructions,
            samples: shader.checked().samples,
        };
        assert!(
            counted.instructions > 0 && counted.samples > 0,
            "{counted:?}"
        );
        let mut pipelines = ShaderPipelines::never();
        pipelines.set_wanted([Need {
            key: ShaderKey([2; 32]),
            kind,
            shader: Arc::new(CheckedShader {
                shader,
                output_sha256: sha,
            }),
        }]);
        let built = pipeline_key(sha, kind);
        let ready = ReadyPipelines::of(&pipelines, |key| (*key == built).then_some(1_u32));
        let draw = UserDrawKey {
            shader: sha,
            vertex: UserVertex::Plane,
        };
        assert_eq!(ready.entry(&draw).expect("ready").cost(), counted);
    }
}
