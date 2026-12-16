// SPDX-License-Identifier: GPL-3.0-or-later
//! Users' fragment shaders: their checking (m7-plan 4.7, G1).
//!
//! A declared shader is checked out of kokeWM's process, on a worker thread: the checking
//! child (`kokewm --check-spirv`, [`child`]) sets its own limits, runs the pre checks,
//! normalizes the words with `spirv-opt` (R2S) and validates them with `spirv-val`, both
//! under lowered limits, runs the post checks and answers with the words, their SHA-256 and
//! a verdict. The parent ([`checker`]) runs at most two children, queues a bounded number of
//! shaders, re-checks the answer ([`recheck`]) and trusts the child only for `spirv-val`'s
//! verdict. What becomes of each key is the pure [`state`] model; what is remembered of a
//! refusal is [`reason`]'s rule; the checked words are copied in the form of [`copy`].
//!
//! The connection's table of the shaders the policy declared, which hands them to the
//! checker and answers for their keys, is [`declared`] (G3).
//!
//! A checked shader's pipelines (G4) are compiled out of kokeWM's process too: the pipeline
//! helper (`kokewm --make-pipeline`, [`pipeline_helper`]) compiles one cold under limits
//! that kokeWM watches ([`pipeline_run`]) and returns its `VkPipelineCache` blob, one helper
//! at a time ([`pipeline_maker`]); the blobs are kept behind kokeWM's header
//! ([`pipeline_blob`], [`pipeline_store`]), and shaders past the helper's budget are
//! recorded by driver ([`compile_budget`]). The renderer's worker builds the pipelines from
//! the blobs (`koke_render::UserPipelines`). Children and helpers alike are followed, and
//! die with kokeWM, as [`spawned`] says.
//!
//! Wave G's JOIN draws them: [`pipelines`] follows the pipelines the declared effects' ready
//! shaders need (blobs by message from the helper's thread, builds in the generation's table,
//! the helper's refusals back to the original keys), [`lookup`] is what a generation's frames
//! look them up in, and [`tool_paths`] finds SPIRV-Tools for the checking children once.
//!
//! The seam between the checking (G1, with G3's table) and the pipelines (G4, with JOIN's
//! chain; CX3-13) runs one way: the pipeline side speaks the checking side's vocabulary —
//! keys and kinds ([`source`]), refusals ([`reason`]), checked shaders
//! ([`recheck::CheckedShader`], whose words alone a pipeline is made of) — and the loop's
//! [`Wake`]; the checking side knows nothing of pipelines. A pipeline's refusal comes back to
//! the table only through [`declared::DeclaredShaders::refuse_pipeline`], which the app calls.

use std::sync::Arc;

/// The loop's wake, which a worker (the checker's, the pipeline helper's) calls once it
/// delivered a result.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

pub(crate) mod checker;
pub mod child;
pub(crate) mod compile_budget;
pub(crate) mod copy;
pub(crate) mod declared;
mod limits;
pub(crate) mod lookup;
pub(crate) mod pipeline_blob;
pub mod pipeline_helper;
pub(crate) mod pipeline_maker;
mod pipeline_protocol;
pub(crate) mod pipeline_run;
pub(crate) mod pipeline_store;
pub(crate) mod pipelines;
mod protocol;
pub(crate) mod reason;
pub(crate) mod recheck;
#[cfg(test)]
mod refusal_table;
pub(crate) mod run_child;
pub(crate) mod source;
mod spawned;
pub(crate) mod state;
mod tool_paths;
mod tools;

#[cfg(test)]
pub(crate) mod testdata;
