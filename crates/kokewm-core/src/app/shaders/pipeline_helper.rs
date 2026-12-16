// SPDX-License-Identifier: GPL-3.0-or-later
//! The pipeline helper, `kokewm --make-pipeline` (m7-plan 4.7, J-5560): kokeWM starts it
//! from `/proc/self/exe` for one pipeline of a checked shader, hands it the request on its
//! standard input ([`super::pipeline_protocol`]) and reads the answer, with the
//! `VkPipelineCache` blob, from the temporary file on its fd 3. Before it opens the device
//! it limits its own CPU time and forbids core files; its memory, its CPU time, its wall
//! time and the size of its answer are watched by kokeWM ([`super::pipeline_run`]), which kills it past the limits:
//! a cold compile of a heavy shader may take tens of seconds and GB (P0-3), never in
//! kokeWM's process. It opens the render node with the device features kokeWM's device has
//! (the blob then fits that device) and compiles cold: Mesa's disk cache is off for it
//! (kokeWM starts it so), and its pipeline cache starts empty.

use std::io::{Read as _, Write as _};
use std::num::NonZeroU32;
use std::time::Duration;

use koke_gpu::{BuildError, DeviceEpoch, DeviceOptions, DrmNodeId, GpuDevice, Validation};
use koke_render::{UserPipelineKey, ValidatedSpirv};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use rustix::process::{Resource, Rlimit, setrlimit};

use super::pipeline_protocol::{self, Answer, MAX_REQUEST_BYTES, Outcome, PipelineRequest};
use super::reason::Rejection;
use super::source::{ABI_V1, ShaderKind};

/// The first argument that makes `kokewm` the pipeline helper.
pub const FLAG: &str = "--make-pipeline";

/// The fd of the answer's temporary file (kokeWM puts it there).
const ANSWER_FD: &str = "/proc/self/fd/3";
/// What fd 3 links to when kokeWM put its answer's memfd there (`pipeline_run`).
pub(super) const ANSWER_MEMFD: &str = "kokewm-pipeline-answer";

/// Whether fd 3 is the answer's memfd kokeWM made: a helper started otherwise (fd 3 another
/// process's pipe, say) writes nothing into it.
fn answer_file_is_kokewms() -> bool {
    std::fs::read_link(ANSWER_FD).is_ok_and(|target| {
        target
            .to_str()
            .is_some_and(|t| t.starts_with(&format!("/memfd:{ANSWER_MEMFD}")))
    })
}

/// The helper's limits (m7-plan 4.7: proposed RSS 1 GiB, CPU 10 s, wall 20 s; G4 measured
/// them on anv, judgment-log 112). The helper sets its CPU time, core and file size limits
/// itself; kokeWM watches its resident memory, CPU time and wall time and kills it past them.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HelperLimits {
    /// Its resident memory (`VmRSS`), in bytes.
    pub(crate) rss_bytes: u64,
    /// Its CPU time, all threads, in seconds.
    pub(crate) cpu_seconds: u64,
    /// Its wall time, from the start to the answer.
    pub(crate) wall: Duration,
}

/// kokeWM's.
pub(crate) const HELPER: HelperLimits = HelperLimits {
    rss_bytes: 1 << 30,
    cpu_seconds: 10,
    wall: Duration::from_secs(20),
};

/// `VkResult`s of the driver running out of memory (`VK_ERROR_OUT_OF_HOST_MEMORY`,
/// `VK_ERROR_OUT_OF_DEVICE_MEMORY`).
const OUT_OF_MEMORY: [i32; 2] = [-1, -2];

/// Sets the helper's own limits: its CPU time (soft at the limit, so that the kernel's
/// SIGXCPU ends it, hard a second later) and no core file. Not RLIMIT_FSIZE: anv's device
/// creation stops at it (SIGXFSZ; G4 measured it), so kokeWM watches the answer's size.
fn apply_own(limits: HelperLimits) -> std::io::Result<()> {
    let limit = |soft: u64, hard: u64| Rlimit {
        current: Some(soft),
        maximum: Some(hard),
    };
    setrlimit(Resource::Core, limit(0, 0))?;
    setrlimit(
        Resource::Cpu,
        limit(limits.cpu_seconds, limits.cpu_seconds + 1),
    )?;
    Ok(())
}

/// The helper's whole run: returns the process's exit status, 0 once it answered. It never
/// logs (no subscriber is set up) and writes nothing but its answer.
/// First it ties its life to kokeWM's (4: kokeWM is gone already; `spawned`).
pub fn main() -> i32 {
    if !super::spawned::die_with_parent() {
        return 4;
    }
    if apply_own(HELPER).is_err() {
        return 3;
    }
    let mut input = Vec::new();
    let read = std::io::stdin()
        .lock()
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut input);
    if read.is_err() {
        return 2;
    }
    let (outcome, identity, log) = match pipeline_protocol::decode_request(&input) {
        Ok(request) => make(&request),
        Err(e) => (Outcome::Failed, None, e.to_string()),
    };
    let answer = Answer {
        outcome,
        peak_kib: peak_rss_kib(),
        identity: identity.unwrap_or(koke_gpu::CacheIdentity {
            vendor_id: 0,
            device_id: 0,
            driver_version: 0,
            uuid: [0; 16],
        }),
        log,
    };
    if !answer_file_is_kokewms() {
        return 2;
    }
    let written = std::fs::OpenOptions::new()
        .write(true)
        .open(ANSWER_FD)
        .and_then(|mut file| {
            file.write_all(&pipeline_protocol::encode_answer(&answer))?;
            file.flush()
        });
    match written {
        Ok(()) => 0,
        Err(_) => 2,
    }
}

/// Compiles the pipeline of `request`: what came of it, the driver's identity once the
/// device opened, and a log.
pub(super) fn make(
    request: &PipelineRequest,
) -> (Outcome, Option<koke_gpu::CacheIdentity>, String) {
    let refused = |reason: Rejection, log: String| (Outcome::Refused(reason.number()), None, log);
    let Some(kind) = ShaderKind::from_number(request.kind) else {
        return refused(Rejection::Form, "an unknown kind".into());
    };
    if request.abi != ABI_V1 {
        return refused(Rejection::Form, "an ABI other than 1".into());
    }
    let shader = match ValidatedSpirv::new(
        request.words.clone().into(),
        kind.vertex(),
        kind.allowance(),
        kind.window_image(),
    ) {
        Ok(shader) => shader,
        Err(e) => return refused(Rejection::from(&e), e.to_string()),
    };
    let device = match GpuDevice::open(DeviceOptions {
        node: DrmNodeId::from_dev(request.node),
        census: Census::default(),
        validation: Validation::Off,
        max_in_flight: NonZeroU32::MIN,
        epoch: DeviceEpoch::FIRST,
        timeline_from: GpuPoint::ZERO,
    }) {
        Ok(device) => device,
        Err(e) => {
            return (
                Outcome::Failed,
                None,
                format!("cannot open the device: {e}"),
            );
        }
    };
    let identity = device.cache_identity();
    let key = UserPipelineKey {
        abi: request.abi,
        words: [0; 32],
        vertex: kind.vertex(),
        target: request.target,
        blend: request.blend,
    };
    let compiled = device.pipeline_builder().compile(&key.desc(&shader));
    let outcome = match compiled {
        Ok(blob) => (Outcome::Blob(blob), Some(identity), String::new()),
        Err(BuildError::Vulkan { code, .. }) if OUT_OF_MEMORY.contains(&code) => (
            Outcome::OutOfMemory,
            Some(identity),
            "the driver ran out of memory".into(),
        ),
        Err(e) => (Outcome::Failed, Some(identity), e.to_string()),
    };
    drop(device);
    outcome
}

/// The process's peak resident memory (`VmHWM`), in KiB; 0 if it cannot be read.
fn peak_rss_kib() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|l| l.strip_prefix("VmHWM:"))
                .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        })
        .unwrap_or(0)
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;

#[cfg(test)]
mod tests {
    use koke_gpu::{Blend, ImageFormat};

    use super::make;
    use crate::app::shaders::pipeline_protocol::{Outcome, PipelineRequest};
    use crate::app::shaders::reason::Rejection;

    fn request(kind: u32, abi: u32, words: Vec<u32>) -> PipelineRequest {
        PipelineRequest {
            node: 0,
            abi,
            kind,
            target: ImageFormat::Rgba16Float,
            blend: Blend::PremultipliedOver,
            words,
        }
    }

    /// The helper checks again what it builds (the words kokeWM checked), before it opens
    /// any device.
    #[test]
    fn a_request_out_of_bounds_is_refused_before_the_device_opens() {
        let form = Outcome::Refused(Rejection::Form.number());
        assert_eq!(make(&request(9, 1, vec![])).0, form, "an unknown kind");
        assert_eq!(make(&request(1, 2, vec![])).0, form, "another ABI");
        let (outcome, identity, _) = make(&request(1, 1, vec![0x0723_0203, 0, 0, 0, 0]));
        assert!(matches!(outcome, Outcome::Refused(_)), "{outcome:?}");
        assert_eq!(identity, None);
    }
}
