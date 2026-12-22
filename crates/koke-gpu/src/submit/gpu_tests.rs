// SPDX-License-Identifier: GPL-3.0-or-later
//! GPU tests of the implicit synchronization with foreign dmabufs that look inside a
//! submission or call the dma-buf ioctls, so they live in the crate.

use std::time::Duration;

use super::{Input, Load, PxRect, Target};
use crate::dmabuf::sync::{
    Access, export_sync_file, import_sync_file, pending_users, write_fence_pending,
};
use crate::dmabuf::{ForeignImage, ForeignUsage};
use crate::error::{ContractError, GpuError};
use crate::format::Fourcc;
use crate::image::{Image, ImageDesc, ImageFormat, ImageUsage};
use crate::memory::MemoryCategory;
use crate::pipeline::{Blend, Geometry, Pipeline, PipelineDesc};
use crate::sync::{RenderFence, SyncFile};
use crate::testing::committed_shader;
use crate::testing::{GbmUsage, GpuTestEnv, TestBuffer};

mod mips;

const HEAVY_ITERATIONS: u32 = 350_000;

fn full(size: (u32, u32)) -> PxRect {
    PxRect {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    }
}

fn wait(fence: &RenderFence) {
    assert_eq!(
        fence.wait_blocking(crate::testing::FENCE_WAIT).ok(),
        Some(true),
        "the GPU did not finish in time"
    );
}

/// About 20 ms of GPU work on its own image, to keep a fence pending.
struct Heavy {
    pipeline: Pipeline,
    target: Image,
    iterations: u32,
}

impl Heavy {
    fn new(env: &GpuTestEnv) -> Self {
        let device = env.device();
        // Faster discrete GPUs (e.g. RTX 5070 Ti) finish 350k iterations in ~2 ms,
        // racing ahead of subsequent CPU submission checks.
        let iterations = if device.cache_identity().vendor_id == 0x10de {
            2_000_000
        } else {
            HEAVY_ITERATIONS
        };
        Self {
            pipeline: device
                .create_pipeline(&PipelineDesc {
                    vertex: committed_shader("fullscreen.vert.spv"),
                    fragment: committed_shader("heavy.frag.spv"),
                    target: ImageFormat::Rgba8Unorm,
                    blend: Blend::Replace,
                    geometry: Geometry::FullscreenTriangle,
                })
                .expect("the heavy pipeline"),
            target: device
                .create_image(&ImageDesc {
                    width: 64,
                    height: 64,
                    format: ImageFormat::Rgba8Unorm,
                    usage: ImageUsage {
                        render_target: true,
                        ..ImageUsage::default()
                    },
                    opaque: false,
                    category: MemoryCategory::SceneBuffer,
                    mip_levels: 1,
                })
                .expect("the heavy target"),
            iterations,
        }
    }

    fn submit(&self, env: &GpuTestEnv) -> RenderFence {
        self.submit_with(env, self.iterations)
    }

    fn submit_with(&self, env: &GpuTestEnv, iterations: u32) -> RenderFence {
        let mut s = env.device().begin_submission().expect("a slot");
        {
            let mut pass = s
                .render(
                    Target::Image(&self.target),
                    Load::Discard,
                    full((64, 64)),
                    &[],
                )
                .expect("the heavy pass");
            pass.draw(&self.pipeline, &iterations.to_ne_bytes(), None)
                .expect("the heavy draw");
        }
        s.submit().expect("the heavy submission")
    }
}

fn buffer(env: &GpuTestEnv) -> TestBuffer {
    env.buffers().allocate(
        64,
        64,
        Fourcc::ARGB8888,
        crate::testing::render_modifier(env.device(), Fourcc::ARGB8888),
        GbmUsage::Rendering,
    )
}

fn import(env: &GpuTestEnv, buffer: &TestBuffer, usage: ForeignUsage) -> ForeignImage {
    let planes = buffer.planes();
    env.device()
        .import_dmabuf(&buffer.desc(&planes), usage)
        .expect("an import")
}

fn import_awaited(env: &GpuTestEnv, buffer: &TestBuffer) -> ForeignImage {
    let planes = buffer.planes();
    env.device()
        .import_awaited_dmabuf(&buffer.desc(&planes))
        .expect("an awaited import")
}

fn fence_file(fence: &RenderFence) -> SyncFile {
    SyncFile::from_fd(fence.export().expect("a pending fence"))
}

/// A 64x64 device-owned image to render to.
fn image_target(env: &GpuTestEnv) -> Image {
    env.device()
        .create_image(&ImageDesc {
            width: 64,
            height: 64,
            format: ImageFormat::Rgba8Unorm,
            usage: ImageUsage {
                render_target: true,
                ..ImageUsage::default()
            },
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        })
        .expect("a target")
}

/// Records a pass that clears `target` and samples `input`.
fn sample(s: &mut super::Submission<'_>, target: &Image, input: &ForeignImage) {
    drop(
        s.render(
            Target::Image(target),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[Input::Foreign(input)],
        )
        .expect("a pass"),
    );
}

/// Waits until no fence of `images` is pending, with a bound.
fn settle_fences(images: &[&ForeignImage]) {
    for f in images {
        let fences = export_sync_file(f.dmabuf(), Access::Write).expect("export");
        assert_eq!(
            fences.wait(Some(crate::testing::FENCE_WAIT)).ok(),
            Some(true)
        );
    }
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test measures the heavy pass's wall time; there is no Clock to inject"
)]
fn heavy_pass_keeps_a_fence_pending_briefly() {
    let env = GpuTestEnv::new("heavy_pass_keeps_a_fence_pending_briefly");
    let heavy = Heavy::new(&env);
    wait(&heavy.submit(&env));
    let mut iterations = HEAVY_ITERATIONS;
    let took = loop {
        let started = std::time::Instant::now();
        let fence = heavy.submit_with(&env, iterations);
        let signaled_immediately = fence.is_signaled();
        wait(&fence);
        let took = started.elapsed();
        eprintln!("heavy pass ({iterations} iters): {took:?}");
        if (!signaled_immediately && took > Duration::from_millis(5)) || iterations >= 16_000_000 {
            assert!(!signaled_immediately);
            break took;
        }
        iterations *= 2;
    };
    // Only a lower bound: other GPU work may share the GPU and stretch the pass.
    assert!(took > Duration::from_millis(5), "{took:?}");
    drop(heavy);
    env.finish();
}

#[test]
fn foreign_target_waits_for_existing_write_fence() {
    let mut env = GpuTestEnv::new("foreign_target_waits_for_existing_write_fence");
    let heavy = Heavy::new(&env);
    let (busy_buffer, idle_buffer) = (buffer(&env), buffer(&env));
    let busy = import(&env, &busy_buffer, ForeignUsage::RenderTarget);
    let idle = import(&env, &idle_buffer, ForeignUsage::RenderTarget);
    // GBM may initialize a new buffer on the GPU (the CCS of RC_CCS_CC), and i915 fences
    // every BO that ANV lists in an execbuf: let all of that finish first.
    env.settle();
    for f in [&busy, &idle] {
        let fences = export_sync_file(f.dmabuf(), Access::Write).expect("export");
        assert_eq!(
            fences.wait(Some(crate::testing::FENCE_WAIT)).ok(),
            Some(true)
        );
    }
    {
        let mut s = env.device().begin_submission().expect("a slot");
        drop(
            s.render(
                Target::Foreign(&idle),
                Load::Clear([0.0; 4]),
                full((64, 64)),
                &[],
            )
            .expect("a pass"),
        );
        assert_eq!(s.waits.len(), 0, "an idle dmabuf needs no wait");
    }

    let other = heavy.submit(&env);
    import_sync_file(busy.dmabuf(), Access::Write, &fence_file(&other)).expect("attach");
    let mut s = env.device().begin_submission().expect("a slot");
    for _ in 0..2 {
        drop(
            s.render(
                Target::Foreign(&busy),
                Load::Clear([0.0; 4]),
                full((64, 64)),
                &[],
            )
            .expect("a pass"),
        );
    }
    assert!(!other.is_signaled(), "the heavy pass finished too early");
    assert_eq!(s.waits.len(), 1, "one wait for the pending write fence");
    let fence = s.submit().expect("submit");
    wait(&fence);
    assert!(other.is_signaled());
    drop((busy, idle, heavy));
    env.finish();
}

#[test]
fn foreign_copy_waits_for_pending_writer_once() {
    let mut env = GpuTestEnv::new("foreign_copy_waits_for_pending_writer_once");
    let heavy = Heavy::new(&env);
    let (busy_buffer, idle_buffer) = (buffer(&env), buffer(&env));
    let busy = import(&env, &busy_buffer, ForeignUsage::Sampled);
    let idle = import(&env, &idle_buffer, ForeignUsage::Sampled);
    env.settle();
    for f in [&busy, &idle] {
        let fences = export_sync_file(f.dmabuf(), Access::Write).expect("export");
        assert_eq!(
            fences.wait(Some(crate::testing::FENCE_WAIT)).ok(),
            Some(true)
        );
    }
    {
        let mut s = env.device().begin_submission().expect("a slot");
        let read = s
            .copy_to_host(Input::Foreign(&idle), full((64, 64)))
            .expect("a copy");
        assert_eq!(s.waits.len(), 0, "an idle dmabuf needs no wait");
        drop((s, read));
    }

    let other = heavy.submit(&env);
    import_sync_file(busy.dmabuf(), Access::Write, &fence_file(&other)).expect("attach");
    let mut s = env.device().begin_submission().expect("a slot");
    let reads: Vec<_> = (0..2)
        .map(|_| {
            s.copy_to_host(Input::Foreign(&busy), full((64, 64)))
                .expect("a copy")
        })
        .collect();
    assert!(!other.is_signaled(), "the heavy pass finished too early");
    assert_eq!(s.waits.len(), 1, "one wait for the pending writer");
    let fence = s.submit().expect("submit");
    wait(&fence);
    assert!(other.is_signaled());
    drop((reads, busy, idle, heavy));
    env.finish();
}

/// B1-01: a sampled foreign input's pending writer (its implicit write fence) is waited for
/// before the pass samples it, once per buffer object in a submission, whichever import
/// of it the passes read.
#[test]
fn foreign_input_waits_for_pending_writer_once() {
    let mut env = GpuTestEnv::new("foreign_input_waits_for_pending_writer_once");
    let heavy = Heavy::new(&env);
    let (busy_buffer, idle_buffer) = (buffer(&env), buffer(&env));
    let busy = import(&env, &busy_buffer, ForeignUsage::Sampled);
    let busy_again = import(&env, &busy_buffer, ForeignUsage::Sampled);
    let idle = import(&env, &idle_buffer, ForeignUsage::Sampled);
    assert!(!busy.writers_awaited(), "render passes wait by default");
    let target = image_target(&env);
    env.settle();
    settle_fences(&[&busy, &idle]);
    {
        let mut s = env.device().begin_submission().expect("a slot");
        sample(&mut s, &target, &idle);
        assert_eq!(s.waits.len(), 0, "an idle dmabuf needs no wait");
    }

    let other = heavy.submit(&env);
    import_sync_file(busy.dmabuf(), Access::Write, &fence_file(&other)).expect("attach");
    let mut s = env.device().begin_submission().expect("a slot");
    for input in [&busy, &busy, &busy_again] {
        sample(&mut s, &target, input);
    }
    assert!(!other.is_signaled(), "the heavy pass finished too early");
    assert_eq!(s.waits.len(), 1, "one wait for the pending writer");
    let fence = s.submit().expect("submit");
    wait(&fence);
    assert!(other.is_signaled());
    drop((busy, busy_again, idle, target, heavy));
    env.finish();
}

/// The writers of an awaited import are left to the caller, which waits for them before
/// every submission that samples it (kokeWM holds a client's commit until its dmabuf is
/// ready): a pass that samples it does not wait for them, while another import of the same
/// buffer object still waits once.
#[test]
fn foreign_input_awaited_by_the_caller_is_not_waited_for() {
    let mut env = GpuTestEnv::new("foreign_input_awaited_by_the_caller_is_not_waited_for");
    let heavy = Heavy::new(&env);
    let busy_buffer = buffer(&env);
    let awaited = import_awaited(&env, &busy_buffer);
    let waited = import(&env, &busy_buffer, ForeignUsage::Sampled);
    assert!(awaited.writers_awaited());
    let target = image_target(&env);
    env.settle();
    settle_fences(&[&awaited]);

    let other = heavy.submit(&env);
    import_sync_file(awaited.dmabuf(), Access::Write, &fence_file(&other)).expect("attach");
    let mut s = env.device().begin_submission().expect("a slot");
    for _ in 0..2 {
        sample(&mut s, &target, &awaited);
    }
    assert_eq!(s.waits.len(), 0, "the caller waits for the writers");
    for _ in 0..2 {
        sample(&mut s, &target, &waited);
    }
    assert!(!other.is_signaled(), "the heavy pass finished too early");
    assert_eq!(s.waits.len(), 1, "another import of the BO waits once");
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((awaited, waited, target, heavy));
    env.finish();
}

/// Only sampling in a render pass leaves an awaited import's writers to the caller: a
/// foreign target of the same pass still waits for its readers and writers, and a copy of
/// the awaited import to the host still waits for its writers.
#[test]
fn targets_and_copies_still_wait_beside_an_awaited_input() {
    let mut env = GpuTestEnv::new("targets_and_copies_still_wait_beside_an_awaited_input");
    let heavy = Heavy::new(&env);
    let (texture_buffer, target_buffer) = (buffer(&env), buffer(&env));
    let awaited = import_awaited(&env, &texture_buffer);
    let target = import(&env, &target_buffer, ForeignUsage::RenderTarget);
    env.settle();
    settle_fences(&[&awaited, &target]);

    let other = heavy.submit(&env);
    for f in [&awaited, &target] {
        import_sync_file(f.dmabuf(), Access::Write, &fence_file(&other)).expect("attach");
    }
    let mut s = env.device().begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Foreign(&target),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[Input::Foreign(&awaited)],
        )
        .expect("a pass"),
    );
    let waited_for = |s: &super::Submission<'_>, f: &ForeignImage, access: Access| {
        s.implicit_waits
            .iter()
            .any(|(i, a)| i.same_bo(f) && *a == access)
    };
    assert_eq!(s.waits.len(), 1, "the target's wait only");
    assert!(waited_for(&s, &target, Access::Write));
    assert!(!waited_for(&s, &awaited, Access::Read));

    let read = s
        .copy_to_host(Input::Foreign(&awaited), full((64, 64)))
        .expect("a copy");
    assert!(!other.is_signaled(), "the heavy pass finished too early");
    assert_eq!(s.waits.len(), 2, "the copy waits for the writers");
    assert!(waited_for(&s, &awaited, Access::Read));
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((read, awaited, target, heavy));
    env.finish();
}

/// ADR-010 decision 11 as amended by CP-M3-1b's E1-01 (2026-10-10): a target the caller
/// awaits (an image-copy frame's dmabuf, ridden only once its pending readers and writers
/// are done) is written without waiting for its implicit fences, so a client's work on it
/// cannot hold the one queue of every output; a target imported the usual way still waits
/// once for its readers and writers.
#[test]
fn a_target_awaited_by_the_caller_does_not_wait_for_its_users() {
    let mut env = GpuTestEnv::new("a_target_awaited_by_the_caller_does_not_wait_for_its_users");
    let heavy = Heavy::new(&env);
    let (awaited_buffer, waited_buffer) = (buffer(&env), buffer(&env));
    let awaited = {
        let planes = awaited_buffer.planes();
        env.device()
            .import_awaited_target(&awaited_buffer.desc(&planes))
            .expect("an awaited target")
    };
    let waited = import(&env, &waited_buffer, ForeignUsage::RenderTarget);
    assert!(awaited.users_awaited());
    assert!(!waited.users_awaited(), "render passes wait by default");
    env.settle();
    settle_fences(&[&awaited, &waited]);

    let other = heavy.submit(&env);
    for f in [&awaited, &waited] {
        import_sync_file(f.dmabuf(), Access::Read, &fence_file(&other)).expect("attach");
    }
    let mut s = env.device().begin_submission().expect("a slot");
    for _ in 0..2 {
        drop(
            s.render(
                Target::Foreign(&awaited),
                Load::Clear([0.0; 4]),
                full((64, 64)),
                &[],
            )
            .expect("a pass"),
        );
    }
    assert_eq!(s.waits.len(), 0, "the caller waits for the users");
    drop(
        s.render(
            Target::Foreign(&waited),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[],
        )
        .expect("a pass"),
    );
    assert!(!other.is_signaled(), "the heavy pass finished too early");
    assert_eq!(
        s.waits.len(),
        1,
        "a target imported the usual way waits once"
    );
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((awaited, waited, heavy));
    env.finish();
}

/// What a writer of a dma-buf waits for (`pending_users`): a reader's pending fence, until
/// it signals.
#[test]
fn pending_users_include_a_pending_reader() {
    let mut env = GpuTestEnv::new("pending_users_include_a_pending_reader");
    let heavy = Heavy::new(&env);
    let shared = buffer(&env);
    let image = import(&env, &shared, ForeignUsage::Sampled);
    env.settle();
    settle_fences(&[&image]);
    let idle = pending_users(shared.fd()).expect("the users");
    assert!(idle.is_signaled(), "nothing uses the buffer");

    let read = heavy_read(&env, &heavy, &image);
    let users = pending_users(shared.fd()).expect("the users");
    assert!(!read.is_signaled(), "the heavy pass finished too early");
    assert!(!users.is_signaled(), "the reader is pending");
    wait(&read);
    assert_eq!(
        users.wait(Some(crate::testing::FENCE_WAIT)).ok(),
        Some(true)
    );
    drop((image, heavy));
    env.finish();
}

/// CP-M3-1b's E1-02 (2026-10-10): a submission tells whether writing a foreign image
/// would alias another import of its buffer object that it uses, before a pass is refused
/// for it (`AliasedImport`): a capture whose buffer the frame also samples is refused
/// alone instead of failing the frame.
#[test]
fn a_submission_tells_which_writes_would_alias() {
    let mut env = GpuTestEnv::new("a_submission_tells_which_writes_would_alias");
    let (shared, other) = (buffer(&env), buffer(&env));
    let texture = import(&env, &shared, ForeignUsage::Sampled);
    let aliasing = import(&env, &shared, ForeignUsage::RenderTarget);
    let second = import(&env, &shared, ForeignUsage::RenderTarget);
    let unrelated = import(&env, &other, ForeignUsage::RenderTarget);
    let scene = image_target(&env);
    env.settle();
    settle_fences(&[&texture, &unrelated]);

    let mut s = env.device().begin_submission().expect("a slot");
    assert!(!s.writes_alias(&aliasing), "nothing used yet");
    sample(&mut s, &scene, &texture);
    assert!(
        s.writes_alias(&aliasing),
        "another import of the BO is read"
    );
    assert!(!s.writes_alias(&unrelated));
    assert!(matches!(
        s.render(
            Target::Foreign(&aliasing),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[],
        ),
        Err(GpuError::Contract(ContractError::AliasedImport))
    ));
    drop(
        s.render(
            Target::Foreign(&unrelated),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[],
        )
        .expect("a pass"),
    );
    assert!(!s.writes_alias(&unrelated), "writing it again is no alias");
    let fence = s.submit().expect("submit");
    wait(&fence);

    let mut s = env.device().begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Foreign(&aliasing),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[],
        )
        .expect("a pass"),
    );
    assert!(s.writes_alias(&second), "two imports of one BO written");
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((texture, aliasing, second, unrelated, scene));
    env.finish();
}

/// A submission that samples `input` in a heavy pass, so its last use stays pending.
fn heavy_read(env: &GpuTestEnv, heavy: &Heavy, input: &ForeignImage) -> RenderFence {
    let mut s = env.device().begin_submission().expect("a slot");
    {
        let mut pass = s
            .render(
                Target::Image(&heavy.target),
                Load::Discard,
                full((64, 64)),
                &[Input::Foreign(input)],
            )
            .expect("the heavy pass");
        pass.draw(&heavy.pipeline, &heavy.iterations.to_ne_bytes(), None)
            .expect("the heavy draw");
    }
    s.submit().expect("the heavy submission")
}

/// GPU-3: a sampled foreign image only gets a read fence, which a later reader does not
/// wait for, and acquires from the foreign queue family have no source scope. So a new
/// submission orders its acquire after the release of the previous use by waiting for that
/// use on the device's own timeline, whichever import of the buffer object it goes through.
#[test]
fn foreign_reuse_waits_for_its_last_use_on_the_own_timeline() {
    let mut env = GpuTestEnv::new("foreign_reuse_waits_for_its_last_use_on_the_own_timeline");
    let heavy = Heavy::new(&env);
    let texture_buffer = buffer(&env);
    let texture = import(&env, &texture_buffer, ForeignUsage::Sampled);
    let target_buffer = buffer(&env);
    let target = import(&env, &target_buffer, ForeignUsage::RenderTarget);
    env.settle();

    let first = heavy_read(&env, &heavy, &texture);
    let other_import = import(&env, &texture_buffer, ForeignUsage::Sampled);
    for input in [&texture, &other_import] {
        let mut s = env.device().begin_submission().expect("a slot");
        drop(
            s.render(
                Target::Foreign(&target),
                Load::Clear([0.0; 4]),
                full((64, 64)),
                &[Input::Foreign(input)],
            )
            .expect("a pass"),
        );
        assert!(!first.is_signaled(), "the heavy pass finished too early");
        assert_eq!(
            s.own_wait.point(),
            Some(first.point()),
            "waits for the pending last use of the buffer object"
        );
        drop(s);
    }
    wait(&first);
    let mut s = env.device().begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Foreign(&target),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[Input::Foreign(&texture)],
        )
        .expect("a pass"),
    );
    assert_eq!(
        s.own_wait.point(),
        None,
        "a completed last use needs no wait"
    );
    let fence = s.submit().expect("submit");
    wait(&fence);
    drop((texture, other_import, target, heavy));
    env.finish();
}

/// GPU-3, submitted: a submission that waits on the device's own timeline for the pending
/// last use of its input, and signals the same timeline, raises no validation message. A
/// smoke test of the submitted wait only: batches on one queue complete in order anyway, so
/// the order of the two fences proves nothing. The computed wait is checked by
/// `foreign_reuse_waits_for_its_last_use_on_the_own_timeline`, and that it reaches the
/// submitted waits by the unit test `own_timeline_wait_is_submitted`.
#[test]
fn own_timeline_wait_is_valid_when_submitted() {
    let env = GpuTestEnv::new("own_timeline_wait_is_valid_when_submitted");
    let heavy = Heavy::new(&env);
    let texture_buffer = buffer(&env);
    let texture = import(&env, &texture_buffer, ForeignUsage::Sampled);
    let target_buffer = buffer(&env);
    let target = import(&env, &target_buffer, ForeignUsage::RenderTarget);
    let first = heavy_read(&env, &heavy, &texture);
    let mut s = env.device().begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Foreign(&target),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[Input::Foreign(&texture)],
        )
        .expect("a pass"),
    );
    assert_eq!(
        s.own_wait.point(),
        Some(first.point()),
        "the wait to submit"
    );
    wait(&s.submit().expect("submit"));
    drop((texture, target, heavy));
    env.finish();
}

/// GPU-3 after every import is dropped: the device keeps the state of a BO whose last use is
/// pending, so a new import of the BO still waits for that use.
#[test]
fn a_new_import_waits_for_the_pending_use_of_a_dropped_one() {
    let env = GpuTestEnv::new("a_new_import_waits_for_the_pending_use_of_a_dropped_one");
    let heavy = Heavy::new(&env);
    let texture_buffer = buffer(&env);
    let texture = import(&env, &texture_buffer, ForeignUsage::Sampled);
    let first = heavy_read(&env, &heavy, &texture);
    drop(texture);
    env.device().maintain().expect("maintain");
    let again = import(&env, &texture_buffer, ForeignUsage::Sampled);
    let mut s = env.device().begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Image(&heavy.target),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[Input::Foreign(&again)],
        )
        .expect("a pass"),
    );
    assert!(!first.is_signaled(), "the heavy pass finished too early");
    assert_eq!(
        s.own_wait.point(),
        Some(first.point()),
        "waits for the last use through the dropped import"
    );
    assert_eq!(env.device().0.foreign_bo_count(), 1);
    drop(s);
    wait(&first);
    drop((again, heavy));
    env.finish();
}

/// GPU-5: the imports of one buffer object share the state of the BO (its last use) and
/// keep their own image state (layout and ownership), and the device forgets a buffer
/// object once no import holds it and its last use has completed.
#[test]
fn imports_of_one_bo_share_their_bo_state_until_maintained() {
    let mut env = GpuTestEnv::new("imports_of_one_bo_share_their_bo_state_until_maintained");
    let (a_buffer, b_buffer) = (buffer(&env), buffer(&env));
    let a = import(&env, &a_buffer, ForeignUsage::Sampled);
    let a_target = import(&env, &a_buffer, ForeignUsage::RenderTarget);
    let b = import(&env, &b_buffer, ForeignUsage::Sampled);
    assert!(std::rc::Rc::ptr_eq(a.bo_state(), a_target.bo_state()));
    assert!(!std::rc::Rc::ptr_eq(a.bo_state(), b.bo_state()));
    assert!(!std::rc::Rc::ptr_eq(a.state(), a_target.state()));
    assert!(a.same_bo(&a_target) && !a.same_bo(&b));
    assert_eq!(env.device().0.foreign_bo_count(), 2);
    drop((a, a_target, b));
    env.settle();
    assert_eq!(env.device().0.foreign_bo_count(), 0);
    env.finish();
}

/// GPU-6 on the render path: a target larger than the device's limit is refused.
#[test]
fn render_target_over_the_device_limit_is_refused() {
    let env = GpuTestEnv::new("render_target_over_the_device_limit_is_refused");
    let heavy = Heavy::new(&env);
    let render = |s: &mut super::Submission<'_>| {
        s.render(
            Target::Image(&heavy.target),
            Load::Discard,
            full((16, 16)),
            &[],
        )
        .map(drop)
    };
    let mut s = env.device().begin_submission().expect("a slot");
    env.device().0.limit_render_size_for_test((32, 64));
    let result = render(&mut s);
    assert!(
        matches!(
            result,
            Err(GpuError::Contract(ContractError::OutOfBounds {
                what: "render target size"
            }))
        ),
        "{result:?}"
    );
    env.device().0.limit_render_size_for_test((64, 64));
    render(&mut s).expect("a target at the limit");
    wait(&s.submit().expect("submit"));
    drop(heavy);
    env.finish();
}

/// The public write fence query sees the fence a submission attached to the target it
/// wrote, through the buffer's own fd, until the GPU is done; a read fence is no write.
#[test]
fn write_fence_pending_follows_the_submissions_that_wrote() {
    let mut env = GpuTestEnv::new("write_fence_pending_follows_the_submissions_that_wrote");
    let heavy = Heavy::new(&env);
    let (target_buffer, texture_buffer) = (buffer(&env), buffer(&env));
    let target = import(&env, &target_buffer, ForeignUsage::RenderTarget);
    let texture = import(&env, &texture_buffer, ForeignUsage::Sampled);
    let pending = |b: &TestBuffer| write_fence_pending(b.fd()).expect("a query");
    // GBM may initialize a new buffer on the GPU (the CCS of RC_CCS_CC): let it finish.
    env.settle();
    for f in [&target, &texture] {
        let fences = export_sync_file(f.dmabuf(), Access::Write).expect("export");
        assert_eq!(
            fences.wait(Some(crate::testing::FENCE_WAIT)).ok(),
            Some(true)
        );
    }
    assert!(
        !pending(&target_buffer) && !pending(&texture_buffer),
        "nothing writes the buffers"
    );

    // Queued behind the heavy pass, so the fence stays pending while the test looks.
    let busy = heavy.submit(&env);
    let mut s = env.device().begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Foreign(&target),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[Input::Foreign(&texture)],
        )
        .expect("a pass"),
    );
    let fence = s.submit().expect("submit");
    let (target_pending, texture_pending) = (pending(&target_buffer), pending(&texture_buffer));
    assert!(!busy.is_signaled(), "the heavy pass finished too early");
    assert!(
        target_pending,
        "the written target has a pending write fence"
    );
    assert!(
        !texture_pending,
        "the sampled texture has only a read fence"
    );

    env.settle();
    assert!(fence.is_signaled());
    assert!(!pending(&target_buffer), "the write fence signalled");
    drop((target, texture, heavy));
    env.finish();
}

#[test]
fn attach_write_then_export_read_round_trip() {
    let env = GpuTestEnv::new("attach_write_then_export_read_round_trip");
    let heavy = Heavy::new(&env);
    let (target_buffer, texture_buffer) = (buffer(&env), buffer(&env));
    let target = import(&env, &target_buffer, ForeignUsage::RenderTarget);
    let texture = import(&env, &texture_buffer, ForeignUsage::Sampled);

    // Queued behind the heavy pass, so the fence stays pending while the test looks.
    let busy = heavy.submit(&env);
    let mut s = env.device().begin_submission().expect("a slot");
    drop(
        s.render(
            Target::Foreign(&target),
            Load::Clear([0.0; 4]),
            full((64, 64)),
            &[Input::Foreign(&texture)],
        )
        .expect("a pass"),
    );
    let fence = s.submit().expect("submit");
    assert!(!busy.is_signaled(), "the heavy pass finished too early");

    // The target carries the fence as a write: readers and writers must wait.
    let readers_wait = export_sync_file(target.dmabuf(), Access::Read).expect("export");
    let writers_wait = export_sync_file(target.dmabuf(), Access::Write).expect("export");
    assert!(!readers_wait.is_signaled() && !writers_wait.is_signaled());
    // The texture carries it as a read: only writers must wait.
    let texture_readers = export_sync_file(texture.dmabuf(), Access::Read).expect("export");
    let texture_writers = export_sync_file(texture.dmabuf(), Access::Write).expect("export");
    assert!(
        texture_readers.is_signaled(),
        "a read fence does not block readers"
    );
    assert!(
        !texture_writers.is_signaled(),
        "a read fence blocks writers"
    );

    wait(&fence);
    for f in [readers_wait, writers_wait, texture_writers] {
        assert!(f.is_signaled());
    }
    drop((target, texture, heavy));
    env.finish();
}
