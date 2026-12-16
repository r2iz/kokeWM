// SPDX-License-Identifier: GPL-3.0-or-later
//! A second VkDevice whose bounded busy pass stands in for a slow foreign reader of a dmabuf.
//!
//! Its sync_file is attached to a released buffer with IMPORT_SYNC_FILE(READ), so the spike's
//! next EXPORT_SYNC_FILE(WRITE) of that buffer is guaranteed to be pending. Being another device
//! (another GPU context), it shares no queue ordering with the spike's own submissions: only the
//! imported wait semaphore can make the spike's reuse finish after it.

use crate::gpu::{Gpu, Scene};
use std::os::fd::{AsFd, OwnedFd};
use std::time::Duration;

const EDGE: u32 = 1024;
const CALIBRATION_DRAWS: u32 = 64;
const MAX_DRAWS: u32 = 20_000;

pub struct SlowReader {
    gpu: Gpu,
    scene: Option<Scene>,
    draws: u32,
}

impl SlowReader {
    /// Opens the device and sizes the busy pass to roughly `target` (bounded by `MAX_DRAWS`).
    pub fn new(render_dev: u64, validation: bool, target: Duration) -> Result<Self, String> {
        let gpu = Gpu::new(render_dev, validation)?;
        let scene = gpu.create_scene(EDGE, EDGE)?;
        let mut r = Self {
            gpu,
            scene: Some(scene),
            draws: CALIBRATION_DRAWS,
        };
        // Pass 0 carries one-time costs; passes 1 and 2 rescale the draw count towards `target`.
        let mut took = Duration::ZERO;
        for i in 0..3 {
            let start = std::time::Instant::now();
            let f = r.pass()?;
            crate::dmabuf_sync::signal_times(&[f.as_fd()], Duration::from_secs(5))
                .map_err(|e| format!("calibration pass: {e}"))?;
            took = start.elapsed().max(Duration::from_micros(100));
            if i > 0 {
                let scaled = r.draws as f64 * target.as_secs_f64() / took.as_secs_f64();
                r.draws = (scaled as u32).clamp(CALIBRATION_DRAWS, MAX_DRAWS);
            }
        }
        println!(
            "slow reader: last calibration pass took {:.2} ms -> {} draws per pass",
            took.as_secs_f64() * 1e3,
            r.draws
        );
        Ok(r)
    }

    /// Submits one busy pass and returns its sync_file (pending while the pass runs).
    pub fn pass(&mut self) -> Result<OwnedFd, String> {
        let draws = self.draws;
        let scene = self.scene.as_ref().expect("scene lives until drop");
        self.gpu
            .busy_pass(scene, draws)?
            .fence
            .ok_or_else(|| "busy pass reported complete at submit".to_string())
    }
}

impl Drop for SlowReader {
    fn drop(&mut self) {
        self.gpu.wait_idle();
        if let Some(s) = self.scene.take() {
            self.gpu.destroy_scene(s);
        }
    }
}
