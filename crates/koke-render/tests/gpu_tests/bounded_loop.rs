// SPDX-License-Identifier: GPL-3.0-or-later
//! The bounded loop shader of the S7 acceptance run's GPU hang (m3-plan 7.2, Z2): before a
//! new shader runs long, it passes a small L3 (m3-plan 3 の 42). Here a pass of about a
//! millisecond ends by itself well within the fence wait, and leaves no validation message.
//! Named after the loop, not after the tool: no test is named like it (the gates refuse the
//! tool's name).

use std::time::Duration;

use koke_gpu::testing::GpuTestEnv;
use koke_render::hang::BoundedLoop;

/// How long the pass of about a millisecond may take before the test fails: a GPU a hundred
/// times slower than the measured rate still makes it.
const FENCE_WAIT: Duration = Duration::from_secs(2);

#[test]
fn the_bounded_loop_shader_ends_by_itself() {
    let env = GpuTestEnv::new("the_bounded_loop_shader_ends_by_itself");
    let pass = BoundedLoop::new(env.device()).expect("the bounded loop's pipeline and target");

    let millisecond = BoundedLoop::NOMINAL_ITERATIONS_PER_MS;
    let fence = pass.submit(millisecond).expect("a pass of about 1 ms");

    assert_eq!(
        fence.wait_blocking(FENCE_WAIT).ok(),
        Some(true),
        "a pass of {millisecond} iterations did not end within {FENCE_WAIT:?}"
    );
    let none = pass.submit(0).expect("a pass of no iterations");
    assert_eq!(none.wait_blocking(FENCE_WAIT).ok(), Some(true));
    drop(pass);
    env.finish();
}
