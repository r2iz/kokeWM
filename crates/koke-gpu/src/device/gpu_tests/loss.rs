// SPDX-License-Identifier: GPL-3.0-or-later
//! Device loss (ADR-021): the generations of a recovery share one diagnostics sink, and
//! `discard_deferred` says what it could prove about the lost device's submissions. The
//! driver-reported outcomes are reached on a healthy device through the testing hooks
//! (`simulate_idle_wait`, `replace_latest_fence`); only S7 reaches a real loss.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ash::vk;
use koke_resource::retire::GpuPoint;

use super::super::{DeviceEpoch, DeviceOptions, GpuDevice, QuiesceOutcome, Validation};
use crate::error::{GpuError, SubmitError};
use crate::image::{Image, ImageDesc, ImageFormat, ImageUsage};
use crate::memory::{MemoryCategory, census_keys};
use crate::submit::{Load, PxRect, Target};
use crate::sync::{RenderFence, SyncFile};
use crate::testing::{
    FENCE_WAIT, GpuTestEnv, SimulatedIdleWait, inject_loss_at_submission, replace_latest_fence,
    simulate_idle_wait,
};

const SIZE: u32 = 16;

fn options(env: &GpuTestEnv, epoch: DeviceEpoch, timeline_from: GpuPoint) -> DeviceOptions {
    DeviceOptions {
        node: env.device().info().render_node,
        census: env.census().clone(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(2).expect("2 is not zero"),
        epoch,
        timeline_from,
    }
}

/// A device of the test's own, which the test may mark lost and destroy.
fn open(env: &GpuTestEnv) -> GpuDevice {
    GpuDevice::open(options(env, DeviceEpoch::FIRST, GpuPoint::ZERO)).expect("a device to lose")
}

/// An image cleared by a submission of `device`: work for the device's latest fence.
fn submit_a_clear(device: &GpuDevice) -> (Image, RenderFence) {
    let image = device
        .create_image(&ImageDesc {
            width: SIZE,
            height: SIZE,
            format: ImageFormat::Bgra8Unorm,
            usage: ImageUsage {
                sampled: true,
                render_target: true,
                upload_dst: false,
                copy_src: false,
            },
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        })
        .expect("an image");
    let mut s = device.begin_submission().expect("a slot");
    s.render(
        Target::Image(&image),
        Load::Clear([0.25, 0.5, 0.75, 1.0]),
        PxRect {
            x: 0,
            y: 0,
            width: SIZE,
            height: SIZE,
        },
        &[],
    )
    .map(drop)
    .expect("a pass");
    let fence = s.submit().expect("a submission");
    (image, fence)
}

fn pending(env: &GpuTestEnv) -> u64 {
    env.census().snapshot().count(census_keys::RETIRE_PENDING)
}

/// Destroys `device` (it may be marked lost) and requires zero validation errors.
fn destroy(device: GpuDevice) {
    let diagnostics = device.diagnostics();
    assert!(device.destroy().is_ok(), "the test holds the only handle");
    assert_eq!(diagnostics.error_count(), 0, "{:?}", diagnostics.messages());
}

/// A1 (finding 1.4 of the rebuild plan): the next generation opened with the lost one's
/// sink reports into it, so the gates that watch the first device's diagnostics see every
/// generation's messages.
#[test]
fn generations_share_one_diagnostics_sink() {
    let env = GpuTestEnv::new("generations_share_one_diagnostics_sink");
    let first = open(&env);
    let sink = first.diagnostics();
    let next = GpuDevice::open_with_diagnostics(
        options(&env, first.epoch().next(), first.last_submitted()),
        Arc::clone(&sink),
    )
    .expect("the next generation");
    assert!(Arc::ptr_eq(&sink, &next.diagnostics()));

    let (debug_utils, _) = next
        .0
        .vk_instance
        .debug_utils
        .as_ref()
        .expect("a validated device has a messenger");
    let data = vk::DebugUtilsMessengerCallbackDataEXT::default()
        .message_id_name(c"koke-gpu-test-next-generation")
        .message(c"a validation message of the next generation");
    // SAFETY: the callback data and its strings live on this frame; the instance is live.
    unsafe {
        debug_utils.submit_debug_utils_message(
            vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
            vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION,
            &data,
        );
    }
    assert_eq!(sink.error_count(), 1, "{:?}", sink.messages());
    assert!(
        sink.messages()
            .iter()
            .any(|m| m.id_name == "koke-gpu-test-next-generation"),
        "{:?}",
        sink.messages()
    );

    assert!(next.destroy().is_ok(), "the test holds the only handle");
    assert!(first.destroy().is_ok(), "the test holds the only handle");
    assert_eq!(sink.error_count(), 1, "{:?}", sink.messages());
    env.finish();
}

/// A9: an injected loss leaves the driver fine, so the idle wait returns: every submission
/// completed, and the garbage is destroyed.
#[test]
fn an_injected_loss_quiesces_idle() {
    let env = GpuTestEnv::new("an_injected_loss_quiesces_idle");
    let device = open(&env);
    let before = pending(&env);
    let (image, fence) = submit_a_clear(&device);
    inject_loss_at_submission(&device, 1);
    let refused = device.begin_submission().expect("a slot").submit();
    assert!(
        matches!(refused, Err(SubmitError::DeviceLost)),
        "{refused:?}"
    );
    drop(image);
    assert!(
        pending(&env) > before,
        "the dropped image waits for retirement"
    );

    let outcome = device.discard_deferred(FENCE_WAIT);
    assert!(matches!(outcome, Ok(QuiesceOutcome::Idle)), "{outcome:?}");
    assert!(fence.is_signaled(), "the idle wait waited for the clear");
    assert_eq!(pending(&env), before, "the garbage was destroyed");
    drop(fence);
    destroy(device);
    env.finish();
}

/// A9: the driver reports the loss, and the latest submission's sync_file has signalled:
/// the kernel is done with every submission of the device.
#[test]
fn a_driver_loss_with_a_signalled_latest_fence_is_retired() {
    let env = GpuTestEnv::new("a_driver_loss_with_a_signalled_latest_fence_is_retired");
    let device = open(&env);
    let before = pending(&env);
    let (image, fence) = submit_a_clear(&device);
    assert_eq!(fence.wait_blocking(FENCE_WAIT).ok(), Some(true));
    simulate_idle_wait(&device, SimulatedIdleWait::DeviceLost);
    device.mark_lost();
    drop(image);

    let outcome = device.discard_deferred(FENCE_WAIT);
    assert!(
        matches!(outcome, Ok(QuiesceOutcome::LostRetired)),
        "{outcome:?}"
    );
    assert_eq!(pending(&env), before, "the garbage was destroyed");
    drop(fence);
    destroy(device);
    env.finish();
}

/// A9: the driver reports the loss, and the latest sync_file (here a pipe nobody writes)
/// does not signal within the wait: nothing proves the kernel is done. The wait is bounded;
/// the garbage is still destroyed (valid on a lost device).
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures how long the wait took; there is no Clock to inject"
)]
fn a_driver_loss_whose_latest_fence_never_signals_is_unproven() {
    let env = GpuTestEnv::new("a_driver_loss_whose_latest_fence_never_signals_is_unproven");
    let device = open(&env);
    let before = pending(&env);
    let (image, fence) = submit_a_clear(&device);
    assert_eq!(fence.wait_blocking(FENCE_WAIT).ok(), Some(true));
    let (reader, writer) = std::io::pipe().expect("a pipe");
    replace_latest_fence(&device, SyncFile::from_fd(reader.into()));
    simulate_idle_wait(&device, SimulatedIdleWait::DeviceLost);
    device.mark_lost();
    drop(image);

    let started = Instant::now();
    let outcome = device.discard_deferred(Duration::from_millis(100));
    let took = started.elapsed();
    assert!(
        matches!(outcome, Ok(QuiesceOutcome::LostUnproven)),
        "{outcome:?}"
    );
    assert!(
        (Duration::from_millis(100)..Duration::from_secs(1)).contains(&took),
        "{took:?}"
    );
    assert_eq!(pending(&env), before, "the garbage was destroyed");
    drop((fence, writer));
    destroy(device);
    env.finish();
}

/// A9: an idle wait that fails otherwise is an error, and nothing is destroyed; the
/// device's drop destroys the garbage later.
#[test]
fn a_failed_idle_wait_is_an_error_and_destroys_nothing() {
    let env = GpuTestEnv::new("a_failed_idle_wait_is_an_error_and_destroys_nothing");
    let device = open(&env);
    let before = pending(&env);
    let (image, fence) = submit_a_clear(&device);
    simulate_idle_wait(&device, SimulatedIdleWait::OtherError);
    device.mark_lost();
    drop(image);
    let kept = pending(&env);
    assert!(kept > before, "the dropped image waits for retirement");

    let outcome = device.discard_deferred(FENCE_WAIT);
    assert!(
        matches!(
            outcome,
            Err(GpuError::Vulkan {
                op: "vkDeviceWaitIdle",
                ..
            })
        ),
        "{outcome:?}"
    );
    assert_eq!(pending(&env), kept, "nothing was destroyed");
    drop(fence);
    destroy(device);
    assert_eq!(
        pending(&env),
        before,
        "the device's drop destroyed the garbage"
    );
    env.finish();
}

/// The census count of `key`.
fn count(env: &GpuTestEnv, key: koke_resource::census::CensusKey) -> u64 {
    env.census().snapshot().count(key)
}

/// An NV12 LINEAR dmabuf of 16x16 that the test's environment device exports, for another
/// device to import.
fn nv12(env: &GpuTestEnv) -> crate::ExportedDmabuf {
    crate::testing::export_dmabuf(
        env.device(),
        crate::Fourcc::NV12,
        crate::Modifier::LINEAR,
        2,
        (SIZE, SIZE),
    )
}

/// m5b-plan 4.10's failure stages of a YCbCr import (E2; CP-M5b-1's J-2546: the shader path,
/// so after the memory import and after each of the two plane views): a loss after the memory
/// import or after the first plane view fails the import with the loss, and the import
/// destroys what it made (no plane view, no imported memory left); a loss after the last
/// view leaves an import of the lost device, gone with its handle. Either way the device
/// reports the loss, quiesces idle and is destroyed without a validation message.
#[test]
fn a_loss_in_a_ycbcr_import_leaves_nothing_of_it() {
    use crate::ImportError;
    use crate::testing::{LossStage, inject_loss_at};

    let env = GpuTestEnv::new("a_loss_in_a_ycbcr_import_leaves_nothing_of_it");
    let buffer = nv12(&env);
    let planes = buffer.planes();
    for stage in [
        LossStage::ImportMemory,
        LossStage::ImportPlaneView(0),
        LossStage::ImportPlaneView(1),
    ] {
        let device = open(&env);
        inject_loss_at(&device, stage);
        let imported = device.import_awaited_dmabuf(&buffer.desc(&planes));
        match stage {
            LossStage::ImportPlaneView(1) => {
                let image = imported.unwrap_or_else(|e| panic!("{stage:?}: {e}"));
                assert_eq!(count(&env, census_keys::IMAGE_PLANE_VIEWS), 2, "{stage:?}");
                drop(image);
            }
            _ => assert!(
                matches!(imported, Err(ImportError::Gpu(GpuError::DeviceLost))),
                "{stage:?}: {imported:?}"
            ),
        }
        assert!(
            matches!(device.completed(), Err(GpuError::DeviceLost)),
            "{stage:?}: the device reports the loss"
        );
        let outcome = device.discard_deferred(FENCE_WAIT);
        assert!(
            matches!(outcome, Ok(QuiesceOutcome::Idle)),
            "{stage:?}: {outcome:?}"
        );
        assert_eq!(count(&env, census_keys::IMAGE_PLANE_VIEWS), 0, "{stage:?}");
        assert_eq!(
            count(&env, census_keys::IMAGE_IMPORTED_DMABUF),
            0,
            "{stage:?}: no imported memory"
        );
        destroy(device);
    }
    drop(planes);
    drop(buffer);
    env.finish();
}

/// A render target of 16x16 XRGB8888 LINEAR that the environment device exports, imported by
/// `device` without its fences awaited: each pass waits for them (the scanout's import).
fn foreign_target(
    env: &GpuTestEnv,
    device: &GpuDevice,
) -> (crate::ExportedDmabuf, crate::ForeignImage) {
    let modifier = crate::testing::render_modifier(env.device(), crate::Fourcc::XRGB8888);
    let buffer = crate::testing::export_dmabuf(
        env.device(),
        crate::Fourcc::XRGB8888,
        modifier,
        1,
        (SIZE, SIZE),
    );
    let planes = buffer.planes();
    let image = device
        .import_dmabuf(&buffer.desc(&planes), crate::ForeignUsage::RenderTarget)
        .expect("a render target");
    drop(planes);
    (buffer, image)
}

/// A clear of `target` by a submission of `device`.
fn clear_foreign(
    device: &GpuDevice,
    target: &crate::ForeignImage,
) -> Result<RenderFence, SubmitError> {
    let mut s = device.begin_submission().expect("a slot");
    s.render(
        Target::Foreign(target),
        Load::Clear([0.25, 0.5, 0.75, 1.0]),
        PxRect {
            x: 0,
            y: 0,
            width: SIZE,
            height: SIZE,
        },
        &[],
    )
    .map(drop)
    .expect("a pass");
    s.submit()
}

/// m5b-plan 4.10's failure stages of the implicit synchronization (E2): a loss at the wait
/// for a dmabuf's implicit fences (after their export, before the submission is queued)
/// refuses the submission as a lost device's, with no point; a loss at the attach of the
/// completion fence (after the submission is queued) keeps the submission, whose work still
/// completes, and the device reports the loss after it. Either way it quiesces idle.
#[test]
fn a_loss_in_the_implicit_synchronization_is_seen_at_its_stage() {
    use crate::testing::{LossStage, inject_loss_at};

    let env = GpuTestEnv::new("a_loss_in_the_implicit_synchronization_is_seen_at_its_stage");
    for stage in [LossStage::FenceWait, LossStage::FenceAttach] {
        let device = open(&env);
        let (buffer, target) = foreign_target(&env, &device);
        clear_foreign(&device, &target).expect("a first clear");
        let last = device.last_submitted();
        inject_loss_at(&device, stage);

        let submitted = clear_foreign(&device, &target);

        match stage {
            LossStage::FenceWait => {
                assert!(
                    matches!(submitted, Err(SubmitError::DeviceLost)),
                    "{stage:?}: {submitted:?}"
                );
                assert_eq!(device.last_submitted(), last, "{stage:?}: no point");
            }
            _ => {
                let fence = submitted.unwrap_or_else(|e| panic!("{stage:?}: {e}"));
                assert!(fence.point() > last, "{stage:?}: queued");
                assert_eq!(
                    fence.wait_blocking(FENCE_WAIT).ok(),
                    Some(true),
                    "{stage:?}"
                );
            }
        }
        assert!(
            matches!(device.completed(), Err(GpuError::DeviceLost)),
            "{stage:?}: the device reports the loss"
        );
        let outcome = device.discard_deferred(FENCE_WAIT);
        assert!(
            matches!(outcome, Ok(QuiesceOutcome::Idle)),
            "{stage:?}: {outcome:?}"
        );
        drop(target);
        destroy(device);
        drop(buffer);
    }
    env.finish();
}
