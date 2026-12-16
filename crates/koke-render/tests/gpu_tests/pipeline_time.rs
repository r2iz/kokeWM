// SPDX-License-Identifier: GPL-3.0-or-later
//! How long the renderer's pipelines take to create at start (ADR-014 addendum M4, 10): the
//! M4 effects multiply them by their target formats, and past 150 ms a pipeline cache on
//! disk is to be decided. Measured on the test device, whose validation layer makes it an
//! upper bound of a start without validation.

use std::time::Instant;

use koke_gpu::testing::GpuTestEnv;
use koke_render::Renderer;

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "the creation time is wall time, printed for the record and not asserted"
)]
fn the_renderers_pipelines_are_created_at_start() {
    let env = GpuTestEnv::new("the_renderers_pipelines_are_created_at_start");
    let started = Instant::now();
    let renderer = Renderer::new(env.device()).expect("a renderer");
    eprintln!(
        "the renderer's pipelines were created in {:?} (with validation)",
        started.elapsed()
    );
    drop(renderer);
    env.finish();
}
