// SPDX-License-Identifier: GPL-3.0-or-later
//! The device of one GPU test, with leak checks and, unless it is for timing, validation.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use koke_resource::census::{Census, CensusSnapshot};
use koke_resource::retire::GpuPoint;

use super::buffers::TestBuffers;
use super::fd::FdHistogram;
use super::second::SecondDevice;
use super::slot::GpuSlot;
use crate::device::{DeviceOptions, DrmNodeId, GpuDevice, Validation};
use crate::diagnostics::Diagnostics;

/// The environment variable naming the device node of GPU tests.
const NODE_VAR: &str = "KOKE_GPU_NODE";
const DEFAULT_NODE: &str = "/dev/dri/renderD128";
/// How long a GPU test waits for a fence before it fails (m3-plan 3 の 42): a hang fails the
/// test instead of waiting for the GPU's reset (7.5 s on this A770, the whole screen frozen
/// meanwhile). Every wait of the test support and of the GPU tests uses it.
pub const FENCE_WAIT: Duration = Duration::from_secs(2);

/// The environment of one GPU test.
#[derive(Debug)]
pub struct GpuTestEnv {
    test: String,
    node: DrmNodeId,
    device: Option<GpuDevice>,
    census: Census,
    buffers: TestBuffers,
    // Must stay the last field: fields drop in declaration order, and the slot may only be
    // released after the device and instance are destroyed.
    _slot: GpuSlot,
}

impl GpuTestEnv {
    /// Takes a [`GpuSlot`] first (panics if `KOKEWM_LOCK_DIR` is unset), then opens the
    /// device of `KOKE_GPU_NODE` (default `/dev/dri/renderD128`) with `CoreAndSync`
    /// validation and a census of its own.
    ///
    /// # Panics
    /// If there is no suitable device, with the reason.
    pub fn new(test: &str) -> Self {
        Self::open(test, Validation::CoreAndSync)
    }

    /// Like [`GpuTestEnv::new`], with the driver's shader disk cache off for the whole test
    /// process (Mesa's `MESA_SHADER_CACHE_DISABLE`), so that what a pipeline build finds comes
    /// only from the pipeline cache it is given: for tests of a build without the pipeline.
    ///
    /// # Panics
    /// Unless the test runs alone in its process (nextest's process-per-test mode, as
    /// `scripts/check-gpu.sh` runs it), or as [`GpuTestEnv::new`].
    pub fn without_driver_disk_cache(test: &str) -> Self {
        crate::pipeline::build::turn_off_driver_disk_cache(test);
        Self::new(test)
    }

    /// Like [`GpuTestEnv::new`], but without validation, whose CPU time would swamp the
    /// numbers: only for timing measurements (`#[ignore]`d ones, or ones that print their
    /// numbers for the record and fail only on a gross overrun). The census and fd checks
    /// stay; the correctness of a measured scene is left to a validated test.
    ///
    /// # Panics
    /// If there is no suitable device, with the reason.
    pub fn for_timing(test: &str) -> Self {
        Self::open(test, Validation::Off)
    }

    fn open(test: &str, validation: Validation) -> Self {
        let slot = GpuSlot::acquire();
        let path = test_node();
        let node = DrmNodeId::from_path(&path)
            .unwrap_or_else(|e| panic!("{test}: cannot stat {}: {e}", path.display()));
        let census = Census::default();
        let device = GpuDevice::open(test_options(node, census.clone(), validation))
            .unwrap_or_else(|e| panic!("{test}: cannot open the GPU of {}: {e}", path.display()));
        Self {
            test: test.to_owned(),
            node,
            device: Some(device),
            census,
            buffers: TestBuffers::open(&path),
            _slot: slot,
        }
    }

    /// The device under test.
    pub fn device(&self) -> &GpuDevice {
        self.device.as_ref().expect("the device lives until finish")
    }

    /// The census of the device.
    pub fn census(&self) -> &Census {
        &self.census
    }

    /// GBM buffers on the same render node.
    pub fn buffers(&self) -> &TestBuffers {
        &self.buffers
    }

    /// An independent Vulkan instance and device, as a reader or a client.
    pub fn second_device(&self) -> SecondDevice {
        SecondDevice::open(self.node)
    }

    /// Opens an independent DMA-BUF consumer on another physical render node.
    ///
    /// # Panics
    /// If the peer is the current render node or cannot be opened.
    pub fn peer_device(&self, node: DrmNodeId) -> SecondDevice {
        assert_ne!(node, self.device().info().render_node);
        assert_ne!(Some(node), self.device().info().primary_node);
        SecondDevice::open(node)
    }

    /// Waits for the latest fence and maintains until nothing waits for retirement.
    ///
    /// # Panics
    /// If the GPU does not finish in time or the device is lost.
    pub fn settle(&mut self) {
        settle(self.device());
    }

    /// Settles and records the census and fd counts. Take it after a warm-up: gpu-allocator
    /// keeps one empty block.
    pub fn baseline(&mut self) -> GpuBaseline {
        self.settle();
        GpuBaseline {
            census: self.census.snapshot(),
            fds: FdHistogram::capture(),
        }
    }

    /// Settles and asserts that the census and fd counts are back to `b`.
    ///
    /// # Panics
    /// If a count differs, with the difference.
    pub fn assert_back_to(&mut self, b: &GpuBaseline) {
        self.settle();
        let census = self.census.snapshot();
        let fds = FdHistogram::capture();
        assert!(
            census == b.census && fds == b.fds,
            "{}: not back to the baseline\ncensus: {}\nfds: {:?} -> {fds:?}",
            self.test,
            b.census.diff(&census),
            b.fds,
        );
    }

    /// `target/gpu-artifacts/<test>/`, for images of failed comparisons.
    pub fn artifact_dir(&self) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/gpu-artifacts")
            .join(&self.test);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("{}: cannot create {}: {e}", self.test, dir.display());
        }
        dir
    }

    /// Destroys the device and asserts zero validation errors, including the messages
    /// emitted during destruction.
    ///
    /// # Panics
    /// If an object of the device outlives the test's device handle, or on any validation
    /// error, with the messages.
    pub fn finish(self) {
        let test = self.test.clone();
        let diagnostics = self.destroy_device();
        let count = diagnostics.error_count();
        if count > 0 {
            let messages: Vec<String> = diagnostics
                .messages()
                .into_iter()
                .filter(|m| m.severity >= crate::diagnostics::Severity::Warning)
                .filter(|m| m.id_name != "Loader Message")
                .map(|m| format!("[{:?}] {}: {}", m.severity, m.id_name, m.text))
                .collect();
            panic!(
                "{test}: {count} validation errors:\n{}",
                messages.join("\n")
            );
        }
    }

    /// Settles, destroys the device and returns its diagnostics without checking them.
    ///
    /// # Panics
    /// If an object of the device outlives the test's device handle.
    pub(crate) fn destroy_device(mut self) -> Arc<Diagnostics> {
        self.settle();
        let device = self.device.take().expect("the device lives until finish");
        let diagnostics = device.diagnostics();
        if device.destroy().is_err() {
            panic!(
                "{}: GPU objects of the test device are still alive at finish",
                self.test
            );
        }
        diagnostics
    }
}

/// The census and fd counts at a point of a test.
#[derive(Clone, Debug)]
pub struct GpuBaseline {
    census: CensusSnapshot,
    fds: FdHistogram,
}

/// The node of GPU tests: `KOKE_GPU_NODE` or the first render node.
pub(crate) fn test_node() -> PathBuf {
    std::env::var_os(NODE_VAR).map_or_else(|| PathBuf::from(DEFAULT_NODE), PathBuf::from)
}

/// A device for tests: `CoreAndSync` validation and 4 submit slots.
pub(crate) fn open_device(
    node: DrmNodeId,
    census: Census,
) -> Result<GpuDevice, crate::error::OpenError> {
    GpuDevice::open(test_options(node, census, Validation::CoreAndSync))
}

/// How a test device is opened: with `validation` and 4 submit slots.
fn test_options(node: DrmNodeId, census: Census, validation: Validation) -> DeviceOptions {
    DeviceOptions {
        node,
        census,
        validation,
        max_in_flight: NonZeroU32::new(4).expect("4 is not zero"),
        epoch: crate::DeviceEpoch::FIRST,
        timeline_from: koke_resource::retire::GpuPoint::ZERO,
    }
}

/// Waits up to [`FENCE_WAIT`] for `point` of `device`, which a test needs done (`what`).
///
/// # Panics
/// If it is not done by then, or the wait fails.
pub(crate) fn wait_for(device: &GpuDevice, point: GpuPoint, what: &str) {
    let reached = device
        .0
        .wait_for_point(point, FENCE_WAIT)
        .unwrap_or_else(|e| panic!("waiting for {what} failed: {e}"));
    assert!(reached, "{what} did not finish within {FENCE_WAIT:?}");
}

/// Waits for the device's latest submission and destroys everything retired.
pub(crate) fn settle(device: &GpuDevice) {
    wait_for(device, device.last_submitted(), "the GPU");
    for _ in 0..8 {
        let maintained = device
            .maintain()
            .unwrap_or_else(|e| panic!("maintain failed: {e}"));
        if maintained.pending == 0 {
            return;
        }
    }
    panic!("objects stay deferred after the GPU finished");
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::time::{Duration, Instant};

    use koke_resource::retire::GpuPoint;

    use super::{GpuTestEnv, wait_for};

    /// m3-plan 3 の 42: a fence that never signals fails the test within about 2 s instead
    /// of waiting for the GPU's reset. A timeline value that nothing will signal stands for
    /// a hung submission (a host wait on it times out; no GPU work hangs).
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "the test measures how long the wait took; there is no Clock to inject"
    )]
    fn a_fence_that_never_signals_fails_the_test_within_2_s() {
        let mut env = GpuTestEnv::new("a_fence_that_never_signals_fails_the_test_within_2_s");
        let never = GpuPoint::new(env.device().last_submitted().get() + 1_000);

        let start = Instant::now();
        let waited = catch_unwind(AssertUnwindSafe(|| wait_for(env.device(), never, "never")));
        let took = start.elapsed();

        assert!(waited.is_err(), "the wait gave up");
        assert!(
            (Duration::from_secs(2)..Duration::from_millis(2_500)).contains(&took),
            "{took:?}"
        );
        env.settle();
        env.finish();
    }

    #[test]
    fn for_timing_opens_the_device_without_validation() {
        let mut env = GpuTestEnv::for_timing("for_timing_opens_the_device_without_validation");
        assert!(
            env.device().0.vk_instance.debug_utils.is_none(),
            "a timing device has no validation messenger"
        );
        let baseline = env.baseline();
        env.assert_back_to(&baseline);
        env.finish();
    }
}
