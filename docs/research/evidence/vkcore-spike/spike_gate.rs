// SPDX-License-Identifier: GPL-3.0-or-later
//! Gate S1 (M1a stage 0, `docs/design/m1a-plan.md` 完了条件 > ゲート > S1): headless readback of
//! Vulkan-rendered GBM dmabufs by an independent reader. Run it only through
//! `scripts/check-gpu.sh -p koke-gpu --test spike_gate`.
//!
//! This is self-contained raw ash code (the koke-gpu library is still a skeleton). It is
//! replaced in stage 2 by `frame_full_encode_matches_reference_all_modifiers`,
//! `independent_consumer_sees_encoded_frame_all_modifiers` and
//! `sample_fast_cleared_client_buffers_rc_ccs_and_cc`, and then deleted; the copy in
//! `docs/research/evidence/vkcore-spike/` stays as the evidence.
//!
//! Device A is the compositor, device B an independent reader and client on its own
//! VkInstance and VkDevice. Both run with validation including synchronization validation.
//!
//! 1. GBM dmabuf targets (LINEAR, 4_TILED, RC_CCS, RC_CCS_CC as a single BO; ARGB8888 and
//!    XRGB8888; GBM usage RENDERING and SCANOUT | RENDERING) are imported by A as render
//!    targets through an identity-swizzle view.
//! 2. A draws an FP16 scene: clear, a solid rect, a 50% blend and a dmabuf texture.
//! 3. A encodes the scene into the dmabuf in the same vkQueueSubmit2 and exports a SYNC_FD.
//! 4. A attaches that sync_file with DMA_BUF_IOCTL_IMPORT_SYNC_FILE(WRITE).
//! 5. B imports the same dmabuf fd, waits for DMA_BUF_IOCTL_EXPORT_SYNC_FILE(READ) and reads
//!    it back.
//! 6. B submits a bounded heavy pass (about 20 ms) followed by a read of the dmabuf and
//!    attaches its fence with IMPORT_SYNC_FILE(READ). A waits for EXPORT_SYNC_FILE(WRITE),
//!    which must still be pending, and redraws only the damage. B's heavy read must see
//!    frame 1, and B's next read frame 2 with the outside preserved.
//! 7. B, as a client, fast-clears RC_CCS / RC_CCS_CC buffers (full render area, loadOp
//!    CLEAR), draws an opaque rect and hands them over in GENERAL; A samples them into a
//!    LINEAR target that B reads back. A child process of this test runs the same step with
//!    `INTEL_DEBUG=perf`: its readback must match, B must report no declined fast clear, and
//!    an RC_CCS_CC clear-color plane must hold B's color. A control child (a partial render
//!    area) shows that B's declines reach us and that the plane tells a slow clear apart.
//!
//! Before the gate, a throwaway device shows that synchronization validation is live.
//!
//! Synchronization follows the plan's submit rules: every semaphore wait and signal uses
//! ALL_COMMANDS; acquire barriers from QUEUE_FAMILY_FOREIGN have NONE source masks and
//! release barriers to it NONE destination masks.
#![allow(
    unsafe_code,
    reason = "S1 is raw ash and kernel ioctl code; the safe koke-gpu API does not exist yet"
)]
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]

use std::path::PathBuf;

use ash::vk;
use koke_gpu::testing::GpuSlot;

use crate::dmabuf::{Fourcc, GbmUsage, Modifier};
use crate::gpu::Vk;

/// The render node both devices and GBM use (`KOKE_GPU_NODE`, as `GpuTestEnv` will).
fn gpu_node() -> PathBuf {
    std::env::var_os("KOKE_GPU_NODE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/dev/dri/renderD128"))
}

/// Pixel rectangles in the coordinates of an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Rect {
    const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    const fn full(width: u32, height: u32) -> Self {
        Self::new(0, 0, width, height)
    }

    fn contains(&self, x: u32, y: u32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }

    fn to_vk(self) -> vk::Rect2D {
        vk::Rect2D {
            offset: vk::Offset2D {
                x: self.x as i32,
                y: self.y as i32,
            },
            extent: vk::Extent2D {
                width: self.width,
                height: self.height,
            },
        }
    }

    /// Corners in normalized [0, 1] coordinates of an image of the given size.
    fn normalized(self, width: u32, height: u32) -> [f32; 4] {
        [
            self.x as f32 / width as f32,
            self.y as f32 / height as f32,
            (self.x + self.width) as f32 / width as f32,
            (self.y + self.height) as f32 / height as f32,
        ]
    }
}

/// Steps 1–7 on every modifier, format and GBM usage; the gate of CP1.
#[test]
fn spike_gate_all_modifiers() {
    if let Some(case) = probe::case_from_env() {
        probe::serve(&case);
        return;
    }
    let _slot = GpuSlot::acquire();
    let node = gpu_node();
    let mut failures: Vec<String> = gate::inherited_intel_debug().into_iter().collect();
    failures.extend(gate::synchronization_validation_is_live(&node));
    let a = Vk::open("A", &node);
    let b = Vk::open("B", &node);
    let diagnostics = [a.diagnostics(), b.diagnostics()];
    {
        let gbm = dmabuf::open_gbm(&node);
        let reader = reader::Reader::with_heavy_pass(&b);
        for case in gate::TargetCase::all() {
            let run = gate::run_target(&a, &reader, &gbm, &case, compositor::TargetWait::Wait);
            failures.extend(run.failures);
        }
        failures.extend(gate::fast_cleared_clients(&a, &reader, &gbm));
    }
    drop((a, b));
    for d in &diagnostics {
        println!(
            "device {}: {} validation messages",
            d.label(),
            d.validation_count()
        );
        if d.validation_count() != 0 {
            failures.push(format!(
                "device {}: {} validation (incl. synchronization) messages",
                d.label(),
                d.validation_count()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "S1 failed:\n  {}",
        failures.join("\n  ")
    );
    println!("S1: all pass conditions met");
}

/// Step 6 without A's wait: B's heavy read can then see frame 2. Non-deterministic, so it only
/// shows that the gate's frame-2 check can detect a missing wait.
#[test]
#[ignore = "non-deterministic negative control of S1 step 6; run with --run-ignored only"]
fn spike_gate_negative_control() {
    const ATTEMPTS: u32 = 10;
    let _slot = GpuSlot::acquire();
    let node = gpu_node();
    let a = Vk::open("A", &node);
    let b = Vk::open("B", &node);
    let gbm = dmabuf::open_gbm(&node);
    let reader = reader::Reader::with_heavy_pass(&b);
    let case = gate::TargetCase {
        modifier: Modifier::TILED_4,
        fourcc: Fourcc::Argb8888,
        usage: GbmUsage::Rendering,
    };
    for attempt in 1..=ATTEMPTS {
        let run = gate::run_target(&a, &reader, &gbm, &case, compositor::TargetWait::Skip);
        println!(
            "negative control attempt {attempt}: B's heavy read saw {} frame-2 pixels",
            run.heavy_read_frame2_pixels
        );
        if run.heavy_read_frame2_pixels > 0 {
            return;
        }
    }
    panic!("B's heavy read never saw frame 2 in {ATTEMPTS} attempts without A's wait");
}

/// The gate's cases and pass conditions.
mod gate {
    use ash::vk;

    use crate::Rect;
    use crate::compositor::{Compositor, Contents, Frame, TargetWait};
    use crate::dmabuf::{Access, Bo, Foreign, Fourcc, GbmUsage, Modifier, Swizzle, SyncFile};
    use crate::gpu::Vk;
    use crate::model::{self, Comparison};
    use crate::probe;
    use crate::reader::{self, Reader};
    use crate::rec::{self, Load};
    use crate::scenes;

    /// One render target of steps 1–6.
    pub(crate) struct TargetCase {
        pub(crate) modifier: Modifier,
        pub(crate) fourcc: Fourcc,
        pub(crate) usage: GbmUsage,
    }

    impl TargetCase {
        /// Every modifier, both formats and both GBM usages.
        pub(crate) fn all() -> Vec<Self> {
            let mut cases = Vec::new();
            for modifier in Modifier::ALL {
                for fourcc in [Fourcc::Argb8888, Fourcc::Xrgb8888] {
                    for usage in [GbmUsage::Rendering, GbmUsage::ScanoutRendering] {
                        cases.push(Self {
                            modifier,
                            fourcc,
                            usage,
                        });
                    }
                }
            }
            cases
        }

        fn name(&self) -> String {
            format!(
                "{}/{}/{}",
                self.modifier.name(),
                self.fourcc.name(),
                self.usage.name()
            )
        }
    }

    /// What one run of steps 1–6 found.
    pub(crate) struct TargetRun {
        pub(crate) failures: Vec<String>,
        /// Pixels of the damage that B's heavy read saw with frame 2's content.
        pub(crate) heavy_read_frame2_pixels: usize,
    }

    /// Steps 1–6 for one target: two frames on A, B's reads and heavy read, LINEAR mmap.
    pub(crate) fn run_target(
        a: &Vk,
        reader: &Reader<'_>,
        gbm: &gbm::Device<std::fs::File>,
        case: &TargetCase,
        target_wait: TargetWait,
    ) -> TargetRun {
        let name = case.name();
        let mut run = TargetRun {
            failures: Vec::new(),
            heavy_read_frame2_pixels: 0,
        };
        let (width, height) = scenes::FRAME_SIZE;
        let full = Rect::full(width, height);
        let target_bo =
            match Bo::allocate(gbm, width, height, case.fourcc, case.modifier, case.usage) {
                Ok(bo) => bo,
                Err(e) => {
                    run.failures.push(format!("{name}: {e}"));
                    return run;
                }
            };
        let texture_bo = Bo::allocate(
            gbm,
            width,
            height,
            Fourcc::Argb8888,
            Modifier::LINEAR,
            GbmUsage::Rendering,
        )
        .expect("a LINEAR client texture");
        texture_bo.cpu_write(|x, y| model::to_bgra8(scenes::texture_texel(x, y)));
        println!("case {name}: target planes {:?}", target_bo.planes());

        let imports = (
            Foreign::import(
                a,
                &target_bo,
                vk::ImageUsageFlags::COLOR_ATTACHMENT,
                Swizzle::Identity,
            ),
            Foreign::import(
                a,
                &texture_bo,
                vk::ImageUsageFlags::SAMPLED,
                Swizzle::Identity,
            ),
            Foreign::import(
                reader.vk(),
                &target_bo,
                vk::ImageUsageFlags::TRANSFER_SRC,
                Swizzle::Identity,
            ),
        );
        let (target_a, texture_a, target_b) = match imports {
            (Ok(t), Ok(x), Ok(b)) => (t, x, b),
            (t, x, b) => {
                for e in [t.err(), x.err(), b.err()].into_iter().flatten() {
                    run.failures.push(format!("{name}: {e}"));
                }
                return run;
            }
        };
        let compositor = Compositor::new(a, width, height);
        let rgb_only = case.fourcc.is_opaque();
        let expected =
            |frame: u32| move |x, y| model::to_bgra8(scenes::expected_frame(x, y, frame));

        // Steps 2–4: frame 1 in one submit, SYNC_FD attached as the dmabuf's write fence.
        let frame1 = compositor.render(
            &Frame {
                target: &target_a,
                contents: Contents::Discard,
                damage: full,
                inputs: &[&texture_a],
                scene_load: Load::Clear(scenes::CLEAR),
                opaque_target: rgb_only,
                target_wait,
            },
            |cb| scenes::draw_frame1(a, cb, &texture_a),
        );
        let pending_at_export = !frame1.submitted.fence.is_signaled();
        run.require(
            carries_write_fence(&target_a, &frame1.submitted.fence),
            || format!("{name}: the dma-buf does not carry A's frame 1 fence for its readers"),
        );

        // Step 5: the independent reader waits for EXPORT_SYNC_FILE(READ).
        let read1 = reader.read(&target_b);
        run.check(
            &name,
            "frame 1 read by B",
            model::compare(&read1, width * 4, width, height, rgb_only, expected(1)),
            &read1,
            &expected(1),
        );
        let exact = model::count_exact(
            &read1,
            width * 4,
            scenes::TEXTURE_RECT,
            None,
            rgb_only,
            expected(1),
        );
        println!(
            "case {name}: frame 1 opaque texels exact {exact}/{}",
            scenes::TEXTURE_TEXELS
        );
        run.require(exact == scenes::TEXTURE_TEXELS, || {
            format!(
                "{name}: frame 1 opaque texels exact {exact}/{}",
                scenes::TEXTURE_TEXELS
            )
        });
        a.wait(frame1.submitted.value);
        run.require(frame1.submitted.fence.is_signaled(), || {
            format!("{name}: frame 1 sync_file is not readable after GPU completion")
        });

        // Step 6: B's bounded heavy read is pending while A re-renders only the damage.
        let heavy = reader.begin_heavy_read(&target_b);
        let frame2 = compositor.render(
            &Frame {
                target: &target_a,
                contents: Contents::Preserve,
                damage: scenes::DAMAGE,
                inputs: &[],
                scene_load: Load::Preserve,
                opaque_target: rgb_only,
                target_wait,
            },
            |cb| scenes::draw_frame2(a, cb),
        );
        let frame2_pending_at_export = !frame2.submitted.fence.is_signaled();
        run.require(
            carries_write_fence(&target_a, &frame2.submitted.fence),
            || format!("{name}: the dma-buf does not carry A's frame 2 fence for its readers"),
        );
        a.wait(frame2.submitted.value);
        let heavy_done_before_frame2 = heavy.fence().is_signaled();
        let (heavy_bytes, heavy_time) = heavy.finish();
        run.require(heavy_time < reader::HEAVY_LIMIT, || {
            format!(
                "{name}: B's heavy read took {heavy_time:?}, not less than {:?}",
                reader::HEAVY_LIMIT
            )
        });
        run.heavy_read_frame2_pixels = model::count_exact(
            &heavy_bytes,
            width * 4,
            scenes::DAMAGE,
            None,
            rgb_only,
            expected(2),
        );
        if target_wait == TargetWait::Wait {
            run.require(frame2.target_fence_was_pending, || {
                format!(
                    "{name}: EXPORT_SYNC_FILE(WRITE) was already signaled before frame 2, so \
                     A's wait was not exercised (heavy read took {heavy_time:?})"
                )
            });
            run.require(heavy_done_before_frame2, || {
                format!("{name}: A completed frame 2 before B's heavy read had completed")
            });
            run.require(frame2_pending_at_export, || {
                format!(
                    "{name}: frame 2's sync_file was already signaled when A exported it, so \
                     its readability after GPU completion shows nothing"
                )
            });
            run.check(
                &name,
                "heavy read by B during frame 2",
                model::compare(
                    &heavy_bytes,
                    width * 4,
                    width,
                    height,
                    rgb_only,
                    expected(1),
                ),
                &heavy_bytes,
                &expected(1),
            );
        }
        let read2 = reader.read(&target_b);
        run.check(
            &name,
            "frame 2 read by B",
            model::compare(&read2, width * 4, width, height, rgb_only, expected(2)),
            &read2,
            &expected(2),
        );
        let exact = model::count_exact(
            &read2,
            width * 4,
            scenes::TEXTURE_RECT,
            Some(scenes::DAMAGE),
            rgb_only,
            expected(2),
        );
        println!(
            "case {name}: frame 2 opaque texels exact {exact}/{}",
            scenes::TEXTURE_TEXELS_OUTSIDE_DAMAGE
        );
        run.require(exact == scenes::TEXTURE_TEXELS_OUTSIDE_DAMAGE, || {
            format!(
                "{name}: frame 2 opaque texels exact {exact}/{}",
                scenes::TEXTURE_TEXELS_OUTSIDE_DAMAGE
            )
        });
        run.require(frame2.submitted.fence.is_signaled(), || {
            format!("{name}: frame 2 sync_file is not readable after GPU completion")
        });

        if case.modifier == Modifier::LINEAR {
            let bytes = target_bo.cpu_read();
            run.check(
                &name,
                "frame 2 CPU mmap",
                model::compare(&bytes, width * 4, width, height, rgb_only, expected(2)),
                &bytes,
                &expected(2),
            );
        }
        println!(
            "case {name}: frame 1 fence pending at export {pending_at_export}; frame 2 fence \
             pending at export {frame2_pending_at_export}; WRITE fence pending at frame 2 {}; \
             A waited for it {}; heavy read {heavy_time:?}, done before A's frame 2 completed \
             {heavy_done_before_frame2}",
            frame2.target_fence_was_pending, frame2.waited_for_target
        );
        a.idle();
        reader.vk().idle();
        run
    }

    /// Whether the dma-buf carries the writer's `fence` for its readers. What a reader waits
    /// for, EXPORT_SYNC_FILE(READ), cannot be signaled while `fence`, polled after it, is
    /// still pending. Unlike B's readback this does not depend on how fast the GPU is.
    fn carries_write_fence(target: &Foreign<'_>, fence: &SyncFile) -> bool {
        let readers_wait_for = target.export_sync_file(Access::Read);
        !readers_wait_for.is_signaled() || fence.is_signaled()
    }

    impl TargetRun {
        fn check(
            &mut self,
            case: &str,
            what: &str,
            comparison: Comparison,
            bytes: &[u8],
            expected: &dyn Fn(u32, u32) -> [u8; 4],
        ) {
            println!("case {case}: {what}: {comparison}");
            if !comparison.passes() {
                model::write_artifacts(&format!("{case}-{what}"), bytes, &comparison, expected);
                self.failures.push(format!("{case}: {what}: {comparison}"));
            }
        }

        fn require(&mut self, condition: bool, failure: impl FnOnce() -> String) {
            if !condition {
                self.failures.push(failure());
            }
        }
    }

    /// The probe child sets `INTEL_DEBUG=perf` itself. Any inherited value (`noccs`, `nofc`,
    /// ...) would change what this process's clears and samples exercise.
    pub(crate) fn inherited_intel_debug() -> Option<String> {
        let value = std::env::var_os("INTEL_DEBUG").filter(|v| !v.is_empty())?;
        Some(format!(
            "INTEL_DEBUG={value:?} is inherited; S1 runs without it (the probe child sets its own)"
        ))
    }

    /// Synchronization validation is live: on a throwaway device, two unordered fills of one
    /// buffer must be reported as exactly one SYNC-HAZARD message, and nothing else.
    pub(crate) fn synchronization_validation_is_live(node: &std::path::Path) -> Option<String> {
        let vk = Vk::open("syncval-self-test", node);
        let diagnostics = vk.diagnostics();
        {
            let buffer = vk.buffer(
                256,
                vk::BufferUsageFlags::TRANSFER_DST,
                gpu_allocator::MemoryLocation::GpuOnly,
            );
            let submitted = vk.submit(Vec::new(), |cb| {
                rec::fill(&vk, cb, buffer.handle(), 1);
                rec::fill(&vk, cb, buffer.handle(), 2);
            });
            vk.wait(submitted.value);
        }
        drop(vk);
        let (hazards, validation) = (
            diagnostics.sync_hazard_count(),
            diagnostics.validation_count(),
        );
        println!(
            "synchronization validation self-test: {hazards} SYNC-HAZARD of {validation} \
             validation messages"
        );
        (hazards != 1 || validation != 1).then(|| {
            format!(
                "synchronization validation is not live: a deliberate write-after-write gave \
                 {hazards} SYNC-HAZARD of {validation} validation messages, expected 1 of 1"
            )
        })
    }

    /// Step 7: B fast-clears client buffers and A samples them. This process samples each
    /// buffer as a cross-check; the proof is a probe child with `INTEL_DEBUG=perf` that runs
    /// the same step: its sample must match, B must report no declined fast clear and no lost
    /// aux surface, and for RC_CCS_CC the clear-color plane must hold B's color. A control
    /// child with a partial clear shows that B's declines reach us and that the clear-color
    /// check tells a slow clear apart.
    pub(crate) fn fast_cleared_clients(
        a: &Vk,
        reader: &Reader<'_>,
        gbm: &gbm::Device<std::fs::File>,
    ) -> Vec<String> {
        let mut failures = Vec::new();
        let control = probe::run(&ClientCase::control());
        println!("fast-clear control: {control}");
        if !control.completed || control.validation != 0 {
            failures.push(format!("fast-clear control: {control}"));
            return failures;
        }
        if control.declines.is_empty() || control.clear_color_stored != Some(false) {
            failures.push(format!(
                "fast-clear control: a partial clear must be declined by B and leave the \
                 clear-color plane without its color, or INTEL_DEBUG=perf and the plane cannot \
                 prove fast clears: {control}"
            ));
            return failures;
        }
        for modifier in [Modifier::RC_CCS, Modifier::RC_CCS_CC] {
            for fourcc in [Fourcc::Argb8888, Fourcc::Xrgb8888] {
                let mut fast = Vec::new();
                let mut slow = Vec::new();
                for &clear in scenes::clear_colors(modifier) {
                    let case = ClientCase::new(modifier, fourcc, clear);
                    let name = case.name();
                    let local = sample_client(a, reader, gbm, &case);
                    failures.extend(local.failures);
                    if local.clear_color_stored == Some(false) {
                        failures.push(format!(
                            "sample {name}: the clear-color plane does not hold B's color"
                        ));
                    }
                    let outcome = probe::run(&case);
                    println!("fast-clear probe {name}: {outcome}");
                    if !outcome.completed || outcome.validation != 0 || !outcome.failures.is_empty()
                    {
                        failures.push(format!("fast-clear probe {name}: {outcome}"));
                    } else if !outcome.declines.is_empty() {
                        slow.push(format!("{clear:?}: {}", outcome.declines.join(" | ")));
                    } else if outcome.clear_color_stored == Some(false) {
                        failures.push(format!(
                            "fast-clear probe {name}: B reported no decline, but the \
                             clear-color plane does not hold its color: {outcome}"
                        ));
                    } else {
                        fast.push(clear);
                    }
                }
                let what = format!("{}/{}", modifier.name(), fourcc.name());
                println!("fast clear {what}: fast for {fast:?}, slow for {slow:?}");
                if fast.is_empty() {
                    failures.push(format!(
                        "{what}: no clear color was proven fast-cleared by B: {}",
                        slow.join("; ")
                    ));
                }
            }
        }
        failures
    }

    /// One client buffer of step 7, CLIENT_SIZE square.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) struct ClientCase {
        pub(crate) modifier: Modifier,
        pub(crate) fourcc: Fourcc,
        pub(crate) clear: [f32; 4],
        /// B's clear: the whole buffer, except for the control.
        pub(crate) area: Rect,
    }

    impl ClientCase {
        pub(crate) fn new(modifier: Modifier, fourcc: Fourcc, clear: [f32; 4]) -> Self {
            Self {
                modifier,
                fourcc,
                clear,
                area: Rect::full(scenes::CLIENT_SIZE, scenes::CLIENT_SIZE),
            }
        }

        /// A clear that ANV must decline: a partial render area.
        pub(crate) fn control() -> Self {
            Self {
                area: scenes::CONTROL_AREA,
                ..Self::new(
                    Modifier::RC_CCS_CC,
                    Fourcc::Argb8888,
                    scenes::clear_colors(Modifier::RC_CCS_CC)[0],
                )
            }
        }

        fn name(&self) -> String {
            format!(
                "{}/{}/clear {:?}",
                self.modifier.name(),
                self.fourcc.name(),
                self.clear
            )
        }
    }

    /// What one run of step 7 found.
    pub(crate) struct ClientSample {
        pub(crate) failures: Vec<String>,
        /// RC_CCS_CC only: whether the clear-color plane holds B's clear color after the
        /// step. A fast clear writes it there; a slow clear does not.
        pub(crate) clear_color_stored: Option<bool>,
    }

    /// B produces one client buffer (loadOp CLEAR on `clear_area`, then an opaque rect); A
    /// samples it into a LINEAR target that B reads back. Pixels are compared only when the
    /// whole buffer was cleared: outside a partial clear they are undefined.
    pub(crate) fn sample_client(
        a: &Vk,
        reader: &Reader<'_>,
        gbm: &gbm::Device<std::fs::File>,
        case: &ClientCase,
    ) -> ClientSample {
        let ClientCase {
            modifier,
            fourcc,
            clear,
            area: clear_area,
        } = *case;
        let name = case.name();
        let size = scenes::CLIENT_SIZE;
        let full = Rect::full(size, size);
        let b = reader.vk();
        let result = (|| -> Result<ClientSample, String> {
            let client_bo = Bo::allocate(gbm, size, size, fourcc, modifier, GbmUsage::Rendering)?;
            let output_bo = Bo::allocate(
                gbm,
                size,
                size,
                Fourcc::Argb8888,
                Modifier::LINEAR,
                GbmUsage::Rendering,
            )?;
            let client_b = Foreign::import(
                b,
                &client_bo,
                vk::ImageUsageFlags::COLOR_ATTACHMENT,
                Swizzle::Identity,
            )?;
            let produced = crate::client::produce_fast_cleared(
                b,
                &client_b,
                clear,
                clear_area,
                scenes::CLIENT_RECT,
                scenes::CLIENT_RECT_COLOR,
            );
            let client_a = Foreign::import(
                a,
                &client_bo,
                vk::ImageUsageFlags::SAMPLED,
                Swizzle::for_sampling(fourcc),
            )?;
            let output_a = Foreign::import(
                a,
                &output_bo,
                vk::ImageUsageFlags::COLOR_ATTACHMENT,
                Swizzle::Identity,
            )?;
            let output_b = Foreign::import(
                b,
                &output_bo,
                vk::ImageUsageFlags::TRANSFER_SRC,
                Swizzle::Identity,
            )?;
            let compositor = Compositor::new(a, size, size);
            let encoded = compositor.render(
                &Frame {
                    target: &output_a,
                    contents: Contents::Discard,
                    damage: full,
                    inputs: &[&client_a],
                    scene_load: Load::Clear(scenes::BACKGROUND),
                    opaque_target: false,
                    target_wait: TargetWait::Wait,
                },
                |cb| scenes::draw_client(a, cb, &client_a),
            );
            let bytes = reader.read(&output_b);
            let mut failures = Vec::new();
            if clear_area == full {
                let expected = |x, y| model::to_bgra8(scenes::expected_client(x, y, clear, fourcc));
                let comparison = model::compare(&bytes, size * 4, size, size, false, expected);
                println!("sample {name}: {comparison}");
                if !comparison.passes() {
                    model::write_artifacts(
                        &format!("sample-{name}"),
                        &bytes,
                        &comparison,
                        &expected,
                    );
                    failures.push(format!("sample {name}: {comparison}"));
                }
            } else {
                println!("sample {name}: not compared (partial clear {clear_area:?})");
            }
            a.wait(encoded.submitted.value);
            b.wait(produced.value);
            a.idle();
            b.idle();
            let clear_color_stored = client_bo.clear_color().map(|stored| {
                let holds = stored.raw() == model::quantize(clear)
                    && stored.converted() == model::to_bgra8(clear);
                println!("sample {name}: clear-color plane {stored}, holds {clear:?}: {holds}");
                holds
            });
            Ok(ClientSample {
                failures,
                clear_color_stored,
            })
        })();
        result.unwrap_or_else(|e| ClientSample {
            failures: vec![format!("sample {name}: {e}")],
            clear_color_stored: None,
        })
    }
}

/// Device A: an FP16 scene encoded into a foreign dmabuf, one submit per frame.
mod compositor {
    use ash::vk;

    use crate::Rect;
    use crate::dmabuf::{Access, Foreign};
    use crate::gpu::{SceneImage, Submitted, Vk};
    use crate::rec::{self, ImageBarrier, Load};

    /// What the encode may assume about the target's current contents.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Contents {
        /// Acquired from FOREIGN in UNDEFINED: the whole damage is rewritten.
        Discard,
        /// Acquired from FOREIGN in GENERAL: pixels outside the damage are kept.
        Preserve,
    }

    /// Whether A waits for the target's EXPORT_SYNC_FILE(WRITE) fence before drawing.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum TargetWait {
        Wait,
        /// Only for the negative control.
        Skip,
    }

    /// One frame: the target, its damage and the foreign images the scene samples.
    pub(crate) struct Frame<'a, 'v> {
        pub(crate) target: &'a Foreign<'v>,
        pub(crate) contents: Contents,
        pub(crate) damage: Rect,
        pub(crate) inputs: &'a [&'a Foreign<'v>],
        pub(crate) scene_load: Load,
        /// Writes alpha = 1 (X formats).
        pub(crate) opaque_target: bool,
        pub(crate) target_wait: TargetWait,
    }

    /// A submitted frame.
    pub(crate) struct Encoded {
        pub(crate) submitted: Submitted,
        /// The target's EXPORT_SYNC_FILE(WRITE) fence was still pending when A submitted.
        pub(crate) target_fence_was_pending: bool,
        /// A's submit waited for that pending fence.
        pub(crate) waited_for_target: bool,
    }

    /// The persistent FP16 scene of one output of device A.
    pub(crate) struct Compositor<'v> {
        vk: &'v Vk,
        scene: SceneImage<'v>,
    }

    impl<'v> Compositor<'v> {
        pub(crate) fn new(vk: &'v Vk, width: u32, height: u32) -> Self {
            Self {
                vk,
                scene: vk.scene_image(width, height),
            }
        }

        /// Draws the scene within the damage (`draw` records the scene's draws) and encodes it
        /// into the target in the same vkQueueSubmit2. The submit's sync_file becomes the
        /// target's write fence and the inputs' read fence.
        pub(crate) fn render(
            &self,
            frame: &Frame<'_, 'v>,
            draw: impl FnOnce(vk::CommandBuffer),
        ) -> Encoded {
            let vk = self.vk;
            let target_fence = frame.target.export_sync_file(Access::Write);
            let target_fence_was_pending = !target_fence.is_signaled();
            let waited_for_target =
                target_fence_was_pending && frame.target_wait == TargetWait::Wait;
            let mut waits = Vec::new();
            if waited_for_target {
                waits.push(target_fence);
            }
            for input in frame.inputs {
                let fence = input.export_sync_file(Access::Read);
                if !fence.is_signaled() {
                    waits.push(fence);
                }
            }
            let scene = &self.scene;
            let (width, height) = scene.size();
            let full = Rect::full(width, height);
            let submitted = vk.submit(waits, |cb| {
                let mut acquire = vec![
                    ImageBarrier::local(
                        scene.image(),
                        scene.layout(),
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        (
                            vk::PipelineStageFlags2::FRAGMENT_SHADER,
                            vk::AccessFlags2::NONE,
                        ),
                        (
                            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                            vk::AccessFlags2::COLOR_ATTACHMENT_READ
                                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        ),
                    ),
                    ImageBarrier::acquire_foreign(
                        vk,
                        frame.target.image(),
                        match frame.contents {
                            Contents::Discard => vk::ImageLayout::UNDEFINED,
                            Contents::Preserve => vk::ImageLayout::GENERAL,
                        },
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        (
                            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                            vk::AccessFlags2::COLOR_ATTACHMENT_READ
                                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        ),
                    ),
                ];
                for input in frame.inputs {
                    acquire.push(ImageBarrier::acquire_foreign(
                        vk,
                        input.image(),
                        vk::ImageLayout::GENERAL,
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        (
                            vk::PipelineStageFlags2::FRAGMENT_SHADER,
                            vk::AccessFlags2::SHADER_SAMPLED_READ,
                        ),
                    ));
                }
                rec::barriers(vk, cb, &acquire, &[], &[]);

                rec::begin_rendering(vk, cb, scene.view(), frame.scene_load, full, full);
                rec::scissor(vk, cb, frame.damage);
                draw(cb);
                rec::end_rendering(vk, cb);
                rec::barriers(
                    vk,
                    cb,
                    &[ImageBarrier::local(
                        scene.image(),
                        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        (
                            vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                            vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        ),
                        (
                            vk::PipelineStageFlags2::FRAGMENT_SHADER,
                            vk::AccessFlags2::SHADER_SAMPLED_READ,
                        ),
                    )],
                    &[],
                    &[],
                );

                let target_load = match frame.contents {
                    Contents::Discard => Load::Discard,
                    Contents::Preserve => Load::Preserve,
                };
                rec::begin_rendering(vk, cb, frame.target.view(), target_load, frame.damage, full);
                rec::scissor(vk, cb, frame.damage);
                rec::bind(vk, cb, vk.pipelines().encode);
                rec::push_texture(vk, cb, scene.view());
                let flags = [f32::from(u8::from(frame.opaque_target)), 0.0, 0.0, 0.0];
                rec::push_quad(vk, cb, [0.0; 4], [0.0; 4], flags);
                rec::draw(vk, cb, 3);
                rec::end_rendering(vk, cb);

                let mut release = vec![ImageBarrier::release_foreign(
                    vk,
                    frame.target.image(),
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    (
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    ),
                )];
                for input in frame.inputs {
                    release.push(ImageBarrier::release_foreign(
                        vk,
                        input.image(),
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        (
                            vk::PipelineStageFlags2::FRAGMENT_SHADER,
                            vk::AccessFlags2::NONE,
                        ),
                    ));
                }
                rec::barriers(vk, cb, &release, &[], &[]);
            });
            scene.set_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            frame.target.attach(Access::Write, &submitted.fence);
            for input in frame.inputs {
                input.attach(Access::Read, &submitted.fence);
            }
            Encoded {
                submitted,
                target_fence_was_pending,
                waited_for_target,
            }
        }
    }
}

/// Device B as the independent reader: waits for the dmabuf's writers and copies it to the
/// host, optionally after a bounded heavy pass.
mod reader {
    use std::time::{Duration, Instant};

    use ash::vk;

    use crate::dmabuf::{Access, Foreign, SyncFile};
    use crate::gpu::{Buffer, Submitted, Vk};
    use crate::rec::{self, ImageBarrier};

    /// The heavy pass's target duration (the plan's "about 20 ms").
    const HEAVY_TARGET: Duration = Duration::from_millis(20);
    /// A heavy pass, or a heavy read, that takes this long fails the gate: the plan bounds the
    /// pass at about 20 ms because the GPU is shared with the desktop.
    pub(crate) const HEAVY_LIMIT: Duration = Duration::from_millis(100);
    /// `MAX_ITERATIONS` of heavy.comp: the shader never loops longer than this (about 110 ms
    /// on the A770, below i915's default preempt timeout of 640 ms).
    const MAX_ITERATIONS: u32 = 1 << 21;
    const HEAVY_GROUPS: u32 = 64;
    const HEAVY_INVOCATIONS: u64 = HEAVY_GROUPS as u64 * 64;

    pub(crate) struct Reader<'v> {
        vk: &'v Vk,
        heavy: Option<Heavy<'v>>,
    }

    /// The calibrated heavy pass.
    struct Heavy<'v> {
        output: Buffer<'v>,
        iterations: u32,
    }

    /// A read submitted after the heavy pass, not yet waited for.
    pub(crate) struct PendingRead<'v> {
        vk: &'v Vk,
        submitted: Submitted,
        buffer: Buffer<'v>,
        started: Instant,
    }

    impl<'v> Reader<'v> {
        /// A reader without a heavy pass.
        pub(crate) fn new(vk: &'v Vk) -> Self {
            Self { vk, heavy: None }
        }

        /// A reader whose heavy pass is calibrated to about 20 ms on this GPU.
        ///
        /// # Panics
        /// If the calibrated pass takes `HEAVY_LIMIT` or longer.
        pub(crate) fn with_heavy_pass(vk: &'v Vk) -> Self {
            let output = vk.buffer(
                HEAVY_INVOCATIONS * 4,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                gpu_allocator::MemoryLocation::GpuOnly,
            );
            let mut heavy = Heavy {
                output,
                iterations: 1 << 12,
            };
            heavy.calibrate(vk);
            Self {
                vk,
                heavy: Some(heavy),
            }
        }

        pub(crate) fn vk(&self) -> &'v Vk {
            self.vk
        }

        /// Waits for EXPORT_SYNC_FILE(READ), copies the image and attaches the read fence.
        pub(crate) fn read(&self, image: &Foreign<'v>) -> Vec<u8> {
            self.submit_read(image, None).finish().0
        }

        /// A bounded heavy pass, then a read of the image; the read's fence is attached with
        /// IMPORT_SYNC_FILE(READ) before this returns.
        ///
        /// # Panics
        /// If the reader was made without a heavy pass.
        pub(crate) fn begin_heavy_read(&self, image: &Foreign<'v>) -> PendingRead<'v> {
            let heavy = self.heavy.as_ref().expect("a reader with a heavy pass");
            self.submit_read(image, Some(heavy))
        }

        #[allow(
            clippy::disallowed_methods,
            reason = "the test measures the heavy read's wall time; there is no Clock to inject"
        )]
        fn submit_read(&self, image: &Foreign<'v>, heavy: Option<&Heavy<'v>>) -> PendingRead<'v> {
            let vk = self.vk;
            let (width, height) = image.size();
            let buffer = vk.buffer(
                u64::from(width) * u64::from(height) * 4,
                vk::BufferUsageFlags::TRANSFER_DST,
                gpu_allocator::MemoryLocation::GpuToCpu,
            );
            let fence = image.export_sync_file(Access::Read);
            let waits = if fence.is_signaled() {
                Vec::new()
            } else {
                vec![fence]
            };
            let started = Instant::now();
            let submitted = vk.submit(waits, |cb| {
                let mut memory = Vec::new();
                if let Some(heavy) = heavy {
                    heavy.record(vk, cb);
                    memory.push(
                        vk::MemoryBarrier2::default()
                            .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                            .dst_stage_mask(vk::PipelineStageFlags2::COPY),
                    );
                }
                let acquire = ImageBarrier::acquire_foreign(
                    vk,
                    image.image(),
                    vk::ImageLayout::GENERAL,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    (
                        vk::PipelineStageFlags2::COPY,
                        vk::AccessFlags2::TRANSFER_READ,
                    ),
                );
                rec::barriers(vk, cb, &[acquire], &memory, &[]);
                rec::copy_to_buffer(vk, cb, image.image(), width, height, buffer.handle());
                let release = ImageBarrier::release_foreign(
                    vk,
                    image.image(),
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    (vk::PipelineStageFlags2::COPY, vk::AccessFlags2::NONE),
                );
                let host = vk::BufferMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COPY)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::HOST)
                    .dst_access_mask(vk::AccessFlags2::HOST_READ)
                    .buffer(buffer.handle())
                    .size(vk::WHOLE_SIZE);
                rec::barriers(vk, cb, &[release], &[], &[host]);
            });
            image.attach(Access::Read, &submitted.fence);
            PendingRead {
                vk,
                submitted,
                buffer,
                started,
            }
        }
    }

    impl Heavy<'_> {
        /// The heavy dispatch; a leading barrier orders its writes after the previous pass's.
        fn record(&self, vk: &Vk, cb: vk::CommandBuffer) {
            let write_after_write = vk::MemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE);
            rec::barriers(vk, cb, &[], &[write_after_write], &[]);
            rec::dispatch_heavy(vk, cb, self.output.handle(), self.iterations, HEAVY_GROUPS);
        }

        #[allow(
            clippy::disallowed_methods,
            reason = "calibrating the heavy pass needs wall time; there is no Clock to inject"
        )]
        fn time(&self, vk: &Vk) -> Duration {
            let started = Instant::now();
            let submitted = vk.submit(Vec::new(), |cb| self.record(vk, cb));
            vk.wait(submitted.value);
            started.elapsed()
        }

        /// Quadruples the iterations until a pass takes a quarter of the target, then rescales
        /// a few times on the median of three passes (the GPU clock ramps up meanwhile).
        fn calibrate(&mut self, vk: &Vk) {
            let mut took = self.time(vk);
            while took < HEAVY_TARGET / 4 && self.iterations < MAX_ITERATIONS {
                self.iterations = (self.iterations * 4).min(MAX_ITERATIONS);
                took = self.time(vk);
            }
            for _ in 0..4 {
                let scale = HEAVY_TARGET.as_secs_f64() / took.as_secs_f64();
                self.iterations =
                    ((f64::from(self.iterations) * scale) as u32).clamp(1, MAX_ITERATIONS);
                let mut samples = [self.time(vk), self.time(vk), self.time(vk)];
                samples.sort();
                took = samples[1];
                if (took.as_secs_f64() / HEAVY_TARGET.as_secs_f64() - 1.0).abs() < 0.15 {
                    break;
                }
            }
            println!(
                "heavy pass: {} iterations x {HEAVY_INVOCATIONS} invocations take {took:?} \
                 (target {HEAVY_TARGET:?}, limit {HEAVY_LIMIT:?}, shader limit {MAX_ITERATIONS})",
                self.iterations
            );
            assert!(
                took < HEAVY_LIMIT,
                "the calibrated heavy pass takes {took:?}, not less than {HEAVY_LIMIT:?}"
            );
        }
    }

    impl PendingRead<'_> {
        pub(crate) fn fence(&self) -> &SyncFile {
            &self.submitted.fence
        }

        /// Waits (the test may block) and returns the bytes and the time since submission.
        pub(crate) fn finish(self) -> (Vec<u8>, Duration) {
            self.vk.wait(self.submitted.value);
            let took = self.started.elapsed();
            (self.buffer.read(), took)
        }
    }
}

/// Device B as a client: renders into its own buffer and hands it over like vkcube does.
mod client {
    use ash::vk;

    use crate::Rect;
    use crate::dmabuf::{Access, Foreign};
    use crate::gpu::{Submitted, Vk};
    use crate::rec::{self, ImageBarrier, Load};

    /// Acquires from FOREIGN in UNDEFINED, clears `clear_area` with loadOp CLEAR (ANV
    /// fast-clears only a clear of the whole image), draws an opaque rect, releases to FOREIGN
    /// in GENERAL and attaches the SYNC_FD with IMPORT_SYNC_FILE(WRITE).
    pub(crate) fn produce_fast_cleared(
        vk: &Vk,
        image: &Foreign<'_>,
        clear: [f32; 4],
        clear_area: Rect,
        rect: Rect,
        rect_color: [f32; 4],
    ) -> Submitted {
        let fence = image.export_sync_file(Access::Write);
        let waits = if fence.is_signaled() {
            Vec::new()
        } else {
            vec![fence]
        };
        let (width, height) = image.size();
        let full = Rect::full(width, height);
        let submitted = vk.submit(waits, |cb| {
            let acquire = ImageBarrier::acquire_foreign(
                vk,
                image.image(),
                vk::ImageLayout::UNDEFINED,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                (
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                ),
            );
            rec::barriers(vk, cb, &[acquire], &[], &[]);
            rec::begin_rendering(vk, cb, image.view(), Load::Clear(clear), clear_area, full);
            rec::scissor(vk, cb, clear_area);
            rec::bind(vk, cb, vk.pipelines().client_solid);
            rec::push_quad(vk, cb, rect.normalized(width, height), [0.0; 4], rect_color);
            rec::draw(vk, cb, 4);
            rec::end_rendering(vk, cb);
            let release = ImageBarrier::release_foreign(
                vk,
                image.image(),
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                (
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                ),
            );
            rec::barriers(vk, cb, &[release], &[], &[]);
        });
        image.attach(Access::Write, &submitted.fence);
        submitted
    }
}

/// The scenes the gate draws and their CPU models.
mod scenes {
    use ash::vk;

    use crate::Rect;
    use crate::dmabuf::{Foreign, Fourcc, Modifier};
    use crate::gpu::Vk;
    use crate::model::{Rgba, over, quantize, to_fp16};
    use crate::rec;

    /// Steps 1–6: the target and scene size.
    pub(crate) const FRAME_SIZE: (u32, u32) = (64, 64);
    pub(crate) const CLEAR: Rgba = [128.0 / 255.0, 64.0 / 255.0, 192.0 / 255.0, 1.0];
    const SOLID_RECT: Rect = Rect::new(0, 0, 32, 32);
    const SOLID_COLOR: Rgba = [32.0 / 255.0, 200.0 / 255.0, 100.0 / 255.0, 1.0];
    const BLEND_RECT: Rect = Rect::new(16, 16, 32, 32);
    /// 50% gray at 50% opacity, premultiplied. Its 0.25 keeps every blended channel a quarter
    /// away from an 8-bit rounding tie, so the FP16 blend cannot round either way.
    const BLEND_COLOR: Rgba = [0.25, 0.25, 0.25, 0.5];
    /// Shows the top-left 32x32 texels of the client texture 1:1.
    pub(crate) const TEXTURE_RECT: Rect = Rect::new(32, 32, 32, 32);
    pub(crate) const TEXTURE_TEXELS: usize = 32 * 32;
    /// Frame 2 redraws only this rect.
    pub(crate) const DAMAGE: Rect = Rect::new(40, 4, 16, 16);
    /// The damage does not overlap the texture, so frame 2 keeps every texel.
    pub(crate) const TEXTURE_TEXELS_OUTSIDE_DAMAGE: usize = TEXTURE_TEXELS;
    const DAMAGE_COLOR: Rgba = [1.0, 0.0, 0.0, 1.0];

    /// Step 7: client buffers are larger than 256x256, as the plan asks: on the platforms where
    /// Wa_18020603990 applies, ANV slow-clears 32 bpp surfaces of 256x256 or smaller. It does
    /// not apply to this DG2 (256x256 clears were fast), so the control uses a partial render
    /// area instead of a small surface.
    pub(crate) const CLIENT_SIZE: u32 = 512;
    /// The control clear's render area: ANV never fast-clears a partial clear rect.
    pub(crate) const CONTROL_AREA: Rect = Rect::new(8, 8, CLIENT_SIZE - 16, CLIENT_SIZE - 16);
    pub(crate) const CLIENT_RECT: Rect = Rect::new(96, 64, 128, 80);
    pub(crate) const CLIENT_RECT_COLOR: Rgba = [1.0, 0.25, 0.0, 1.0];
    pub(crate) const BACKGROUND: Rgba = [0.125, 0.25, 0.375, 1.0];
    const CLEAR_COLOR: Rgba = [0.25, 0.5, 0.75, 1.0];
    const DEFAULT_CLEAR_COLOR: Rgba = [0.0; 4];

    /// The clear colors step 7 tries per modifier: RC_CCS also tries the default value.
    pub(crate) fn clear_colors(modifier: Modifier) -> &'static [Rgba] {
        if modifier == Modifier::RC_CCS {
            &[CLEAR_COLOR, DEFAULT_CLEAR_COLOR]
        } else {
            &[CLEAR_COLOR]
        }
    }

    /// An opaque gradient that uses many 8-bit levels.
    pub(crate) fn texture_texel(x: u32, y: u32) -> Rgba {
        let level = |v: u32| (v % 256) as f32 / 255.0;
        [level(x * 8 + y), level(y * 8 + x), level(x * y), 1.0]
    }

    /// The premultiplied color of frame 1 or 2 at a pixel.
    pub(crate) fn expected_frame(x: u32, y: u32, frame: u32) -> Rgba {
        let mut c = to_fp16(CLEAR);
        if SOLID_RECT.contains(x, y) {
            c = to_fp16(over(c, SOLID_COLOR));
        }
        if BLEND_RECT.contains(x, y) {
            c = to_fp16(over(c, BLEND_COLOR));
        }
        if TEXTURE_RECT.contains(x, y) {
            c = to_fp16(over(
                c,
                texture_texel(x - TEXTURE_RECT.x, y - TEXTURE_RECT.y),
            ));
        }
        if frame == 2 && DAMAGE.contains(x, y) {
            c = to_fp16(over(c, DAMAGE_COLOR));
        }
        c
    }

    pub(crate) fn draw_frame1(vk: &Vk, cb: vk::CommandBuffer, texture: &Foreign<'_>) {
        let (w, h) = FRAME_SIZE;
        let pipelines = vk.pipelines();
        rec::bind(vk, cb, pipelines.scene_solid);
        rec::push_quad(vk, cb, SOLID_RECT.normalized(w, h), [0.0; 4], SOLID_COLOR);
        rec::draw(vk, cb, 4);
        rec::push_quad(vk, cb, BLEND_RECT.normalized(w, h), [0.0; 4], BLEND_COLOR);
        rec::draw(vk, cb, 4);
        rec::bind(vk, cb, pipelines.scene_texture);
        rec::push_texture(vk, cb, texture.view());
        let uv = Rect::new(0, 0, TEXTURE_RECT.width, TEXTURE_RECT.height).normalized(w, h);
        rec::push_quad(vk, cb, TEXTURE_RECT.normalized(w, h), uv, [1.0; 4]);
        rec::draw(vk, cb, 4);
    }

    pub(crate) fn draw_frame2(vk: &Vk, cb: vk::CommandBuffer) {
        let (w, h) = FRAME_SIZE;
        rec::bind(vk, cb, vk.pipelines().scene_solid);
        rec::push_quad(vk, cb, DAMAGE.normalized(w, h), [0.0; 4], DAMAGE_COLOR);
        rec::draw(vk, cb, 4);
    }

    /// Step 7's scene: the whole client buffer 1:1 over the background.
    pub(crate) fn draw_client(vk: &Vk, cb: vk::CommandBuffer, client: &Foreign<'_>) {
        rec::bind(vk, cb, vk.pipelines().scene_texture);
        rec::push_texture(vk, cb, client.view());
        rec::push_quad(vk, cb, [0.0, 0.0, 1.0, 1.0], [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
        rec::draw(vk, cb, 4);
    }

    /// Step 7's expected output: the client's clear color, or its rect, over the background.
    /// X formats sample with alpha = 1.
    pub(crate) fn expected_client(x: u32, y: u32, clear: Rgba, fourcc: Fourcc) -> Rgba {
        let mut texel = quantize(if CLIENT_RECT.contains(x, y) {
            CLIENT_RECT_COLOR
        } else {
            clear
        });
        if fourcc.is_opaque() {
            texel[3] = 1.0;
        }
        to_fp16(over(to_fp16(BACKGROUND), texel))
    }
}

/// CPU models of pixels and the comparison rules (plan: 許容差).
mod model {
    use std::fmt;
    use std::path::{Path, PathBuf};

    use crate::Rect;

    /// Premultiplied RGBA.
    pub(crate) type Rgba = [f32; 4];

    /// Premultiplied source-over.
    pub(crate) fn over(dst: Rgba, src: Rgba) -> Rgba {
        std::array::from_fn(|i| src[i] + dst[i] * (1.0 - src[3]))
    }

    /// What the FP16 scene stores: round to nearest even at 10 mantissa bits (normal values;
    /// the scenes have no subnormal channels).
    pub(crate) fn to_fp16(c: Rgba) -> Rgba {
        c.map(|v| {
            let bits = v.to_bits();
            let lsb = (bits >> 13) & 1;
            f32::from_bits((bits + 0xfff + lsb) & !0x1fff)
        })
    }

    fn unorm8(v: f32) -> u8 {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    }

    /// What an 8-bit UNORM image stores.
    pub(crate) fn quantize(c: Rgba) -> Rgba {
        c.map(|v| f32::from(unorm8(v)) / 255.0)
    }

    /// DRM ARGB8888 / XRGB8888 byte order (B, G, R, A).
    pub(crate) fn to_bgra8(c: Rgba) -> [u8; 4] {
        [unorm8(c[2]), unorm8(c[1]), unorm8(c[0]), unorm8(c[3])]
    }

    /// The result of comparing an image with its model: no channel may differ by more than 1,
    /// and at most 0.5% of the pixels by 1 (plan: 許容差).
    pub(crate) struct Comparison {
        width: u32,
        height: u32,
        rgb_only: bool,
        mismatched: usize,
        off_by_one: usize,
        first: Option<(u32, u32, [u8; 4], [u8; 4])>,
    }

    impl Comparison {
        pub(crate) fn passes(&self) -> bool {
            let pixels = (self.width * self.height) as usize;
            self.mismatched == 0 && self.off_by_one * 200 <= pixels
        }
    }

    impl fmt::Display for Comparison {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "{} of {} px mismatched (tolerance 1), {} off by one",
                self.mismatched,
                self.width * self.height,
                self.off_by_one
            )?;
            if let Some((x, y, got, want)) = self.first {
                write!(f, "; first at ({x}, {y}): got {got:?}, expected {want:?}")?;
            }
            Ok(())
        }
    }

    fn channels(rgb_only: bool) -> std::ops::Range<usize> {
        if rgb_only { 0..3 } else { 0..4 }
    }

    /// The largest channel difference of two pixels, the measure of the tolerance.
    fn delta(got: [u8; 4], want: [u8; 4], rgb_only: bool) -> u8 {
        channels(rgb_only)
            .map(|i| got[i].abs_diff(want[i]))
            .max()
            .unwrap_or(0)
    }

    fn pixel(bytes: &[u8], stride: u32, x: u32, y: u32) -> [u8; 4] {
        let o = (y * stride + x * 4) as usize;
        [bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]
    }

    /// Compares B8G8R8A8 rows; `rgb_only` ignores the X channel.
    pub(crate) fn compare(
        bytes: &[u8],
        stride: u32,
        width: u32,
        height: u32,
        rgb_only: bool,
        expected: impl Fn(u32, u32) -> [u8; 4],
    ) -> Comparison {
        let mut result = Comparison {
            width,
            height,
            rgb_only,
            mismatched: 0,
            off_by_one: 0,
            first: None,
        };
        for y in 0..height {
            for x in 0..width {
                let (got, want) = (pixel(bytes, stride, x, y), expected(x, y));
                match delta(got, want, rgb_only) {
                    0 => {}
                    1 => result.off_by_one += 1,
                    _ => {
                        result.mismatched += 1;
                        result.first.get_or_insert((x, y, got, want));
                    }
                }
            }
        }
        result
    }

    /// Pixels of `region` (minus `skip`) that match their model exactly.
    pub(crate) fn count_exact(
        bytes: &[u8],
        stride: u32,
        region: Rect,
        skip: Option<Rect>,
        rgb_only: bool,
        expected: impl Fn(u32, u32) -> [u8; 4],
    ) -> usize {
        let mut exact = 0;
        for y in region.y..region.y + region.height {
            for x in region.x..region.x + region.width {
                if skip.is_some_and(|s| s.contains(x, y)) {
                    continue;
                }
                let (got, want) = (pixel(bytes, stride, x, y), expected(x, y));
                if channels(rgb_only).all(|i| got[i] == want[i]) {
                    exact += 1;
                }
            }
        }
        exact
    }

    /// Writes actual, expected and diff PPMs of a failed comparison to
    /// `<target dir>/gpu-artifacts/spike_gate/`. The diff is black where the pixels match,
    /// gray where they are off by one and red beyond the tolerance.
    pub(crate) fn write_artifacts(
        name: &str,
        bytes: &[u8],
        comparison: &Comparison,
        expected: &dyn Fn(u32, u32) -> [u8; 4],
    ) {
        let dir = artifact_dir();
        let file = name.replace(['/', ' ', ',', '[', ']', '(', ')'], "_");
        let Comparison {
            width,
            height,
            rgb_only,
            ..
        } = *comparison;
        let actual = |x, y| pixel(bytes, width * 4, x, y);
        let diff = |x, y| match delta(actual(x, y), expected(x, y), rgb_only) {
            0 => [0, 0, 0, 255],
            1 => [96, 96, 96, 255],
            _ => [0, 0, 255, 255],
        };
        let ppm = |pixel: &dyn Fn(u32, u32) -> [u8; 4]| {
            let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
            for y in 0..height {
                for x in 0..width {
                    let [b, g, r, _] = pixel(x, y);
                    out.extend([r, g, b]);
                }
            }
            out
        };
        let written = std::fs::create_dir_all(&dir).and_then(|()| {
            std::fs::write(dir.join(format!("{file}-actual.ppm")), ppm(&actual))?;
            std::fs::write(dir.join(format!("{file}-expected.ppm")), ppm(expected))?;
            std::fs::write(dir.join(format!("{file}-diff.ppm")), ppm(&diff))
        });
        match written {
            Ok(()) => println!(
                "artifacts: {}/{file}-{{actual,expected,diff}}.ppm",
                dir.display()
            ),
            Err(e) => println!("artifacts for {name} not written: {e}"),
        }
    }

    /// `gpu-artifacts/spike_gate/` in the target directory this test was built in (which
    /// follows CARGO_TARGET_DIR and worktrees); CARGO_TARGET_TMPDIR is `<target dir>/tmp`.
    fn artifact_dir() -> PathBuf {
        let target_tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
        target_tmp
            .parent()
            .unwrap_or(target_tmp)
            .join("gpu-artifacts/spike_gate")
    }
}

/// Validation messages of one VkInstance.
mod diag {
    use std::ffi::{CStr, c_void};
    use std::sync::atomic::{AtomicU64, Ordering};

    use ash::vk;

    /// Counts validation warnings and errors (the gate needs 0). Every message is also
    /// printed to stderr, which is where the fast-clear probe finds ANV's performance
    /// warnings.
    pub(crate) struct Diagnostics {
        label: &'static str,
        validation: AtomicU64,
        sync_hazards: AtomicU64,
    }

    impl Diagnostics {
        pub(crate) fn new(label: &'static str) -> Self {
            Self {
                label,
                validation: AtomicU64::new(0),
                sync_hazards: AtomicU64::new(0),
            }
        }

        pub(crate) fn label(&self) -> &'static str {
            self.label
        }

        /// Validation messages of severity warning or error, including those reported while
        /// the instance and device were created or destroyed.
        pub(crate) fn validation_count(&self) -> u64 {
            self.validation.load(Ordering::SeqCst)
        }

        /// Synchronization validation's hazard reports among the validation messages.
        pub(crate) fn sync_hazard_count(&self) -> u64 {
            self.sync_hazards.load(Ordering::SeqCst)
        }

        fn record(
            &self,
            severity: vk::DebugUtilsMessageSeverityFlagsEXT,
            types: vk::DebugUtilsMessageTypeFlagsEXT,
            id: &str,
            text: &str,
        ) {
            let warning_or_worse = severity.intersects(
                vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                    | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
            );
            if types.contains(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION) && warning_or_worse {
                self.validation.fetch_add(1, Ordering::SeqCst);
                if id.starts_with("SYNC-HAZARD") {
                    self.sync_hazards.fetch_add(1, Ordering::SeqCst);
                }
            }
            eprintln!("[{} {severity:?} {types:?}] {id}: {text}", self.label);
        }
    }

    /// The debug-utils callback of both messengers of an instance.
    pub(crate) unsafe extern "system" fn callback(
        severity: vk::DebugUtilsMessageSeverityFlagsEXT,
        types: vk::DebugUtilsMessageTypeFlagsEXT,
        data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
        user: *mut c_void,
    ) -> vk::Bool32 {
        // SAFETY: `user` is the Diagnostics that `Vk` keeps alive until after
        // vkDestroyInstance, and Vulkan passes callback data valid for this call.
        let (diagnostics, id, text) = unsafe {
            let data = data.as_ref();
            let string = |s: Option<&CStr>| s.map(|s| s.to_string_lossy().into_owned());
            (
                &*user.cast::<Diagnostics>(),
                data.and_then(|d| string(d.message_id_name_as_c_str()))
                    .unwrap_or_default(),
                data.and_then(|d| string(d.message_as_c_str()))
                    .unwrap_or_default(),
            )
        };
        diagnostics.record(severity, types, &id, &text);
        vk::FALSE
    }
}

/// One VkInstance + VkDevice with validation (core and synchronization), a timeline, and
/// one vkQueueSubmit2 per submission that also exports a SYNC_FD.
mod gpu {
    use std::cell::{Cell, RefCell};
    use std::ffi::{CStr, c_char};
    use std::mem::ManuallyDrop;
    use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    use ash::{ext, khr, vk};
    use gpu_allocator::MemoryLocation;
    use gpu_allocator::vulkan::{
        Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc,
    };

    use crate::diag::{self, Diagnostics};
    use crate::dmabuf::SyncFile;
    use crate::pipelines::{self, Pipelines};

    const VALIDATION_LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";
    const DEVICE_EXTENSIONS: [&CStr; 7] = [
        khr::external_memory_fd::NAME,
        ext::external_memory_dma_buf::NAME,
        ext::image_drm_format_modifier::NAME,
        ext::queue_family_foreign::NAME,
        khr::external_semaphore_fd::NAME,
        khr::push_descriptor::NAME,
        ext::physical_device_drm::NAME,
    ];
    const WAIT_TIMEOUT: Duration = Duration::from_secs(10);

    pub(crate) struct Vk {
        label: &'static str,
        instance: ash::Instance,
        debug_utils: ext::debug_utils::Instance,
        messenger: vk::DebugUtilsMessengerEXT,
        physical: vk::PhysicalDevice,
        device: ash::Device,
        queue: vk::Queue,
        queue_family: u32,
        memory_fd: khr::external_memory_fd::Device,
        semaphore_fd: khr::external_semaphore_fd::Device,
        push_descriptor: khr::push_descriptor::Device,
        timeline: vk::Semaphore,
        last_value: Cell<u64>,
        pool: vk::CommandPool,
        in_flight: RefCell<Vec<InFlight>>,
        allocator: ManuallyDrop<RefCell<Allocator>>,
        pipelines: Pipelines,
        // Dropped after the instance: the messengers point at it.
        diagnostics: Arc<Diagnostics>,
        _entry: ash::Entry,
    }

    /// A submission whose command buffer and semaphores are destroyed once its timeline
    /// value completes.
    struct InFlight {
        value: u64,
        command_buffer: vk::CommandBuffer,
        semaphores: Vec<vk::Semaphore>,
    }

    /// One vkQueueSubmit2: its timeline value and the SYNC_FD exported from its binary
    /// semaphore (both signaled with ALL_COMMANDS).
    pub(crate) struct Submitted {
        pub(crate) value: u64,
        pub(crate) fence: SyncFile,
    }

    impl Vk {
        /// Opens the Vulkan device of the DRM node on its own instance, with the
        /// validation layer's core and synchronization validation reporting to a callback.
        pub(crate) fn open(label: &'static str, node: &Path) -> Self {
            let diagnostics = Arc::new(Diagnostics::new(label));
            // SAFETY: loads the system Vulkan loader, which stays loaded while `_entry` lives.
            let entry = unsafe { ash::Entry::load() }.expect("the Vulkan loader");
            let instance = create_instance(&entry, &diagnostics);
            let debug_utils = ext::debug_utils::Instance::new(&entry, &instance);
            // SAFETY: the create info points at the Diagnostics that outlives the instance.
            let messenger = unsafe {
                debug_utils.create_debug_utils_messenger(&messenger_info(&diagnostics), None)
            }
            .expect("vkCreateDebugUtilsMessengerEXT");
            let physical = find_physical_device(&instance, node, label);
            let queue_family = graphics_queue_family(&instance, physical);
            let device = create_device(&instance, physical, queue_family);
            // SAFETY: the queue family was created with one queue.
            let queue = unsafe { device.get_device_queue(queue_family, 0) };
            let mut timeline_info = vk::SemaphoreTypeCreateInfo::default()
                .semaphore_type(vk::SemaphoreType::TIMELINE)
                .initial_value(0);
            // SAFETY: plain object creation on a live device.
            let (timeline, pool) = unsafe {
                (
                    device.create_semaphore(
                        &vk::SemaphoreCreateInfo::default().push_next(&mut timeline_info),
                        None,
                    ),
                    device.create_command_pool(
                        &vk::CommandPoolCreateInfo::default()
                            .queue_family_index(queue_family)
                            .flags(vk::CommandPoolCreateFlags::TRANSIENT),
                        None,
                    ),
                )
            };
            let allocator = Allocator::new(&AllocatorCreateDesc {
                instance: instance.clone(),
                device: device.clone(),
                physical_device: physical,
                debug_settings: Default::default(),
                buffer_device_address: false,
                allocation_sizes: Default::default(),
            })
            .expect("gpu-allocator");
            Self {
                label,
                memory_fd: khr::external_memory_fd::Device::new(&instance, &device),
                semaphore_fd: khr::external_semaphore_fd::Device::new(&instance, &device),
                push_descriptor: khr::push_descriptor::Device::new(&instance, &device),
                pipelines: Pipelines::new(&device),
                timeline: timeline.expect("timeline semaphore"),
                pool: pool.expect("command pool"),
                last_value: Cell::new(0),
                in_flight: RefCell::new(Vec::new()),
                allocator: ManuallyDrop::new(RefCell::new(allocator)),
                instance,
                debug_utils,
                messenger,
                physical,
                device,
                queue,
                queue_family,
                diagnostics,
                _entry: entry,
            }
        }

        pub(crate) fn diagnostics(&self) -> Arc<Diagnostics> {
            Arc::clone(&self.diagnostics)
        }

        pub(crate) fn instance(&self) -> &ash::Instance {
            &self.instance
        }

        pub(crate) fn physical(&self) -> vk::PhysicalDevice {
            self.physical
        }

        pub(crate) fn device(&self) -> &ash::Device {
            &self.device
        }

        pub(crate) fn queue_family(&self) -> u32 {
            self.queue_family
        }

        pub(crate) fn memory_fd(&self) -> &khr::external_memory_fd::Device {
            &self.memory_fd
        }

        pub(crate) fn push_descriptor(&self) -> &khr::push_descriptor::Device {
            &self.push_descriptor
        }

        pub(crate) fn pipelines(&self) -> &Pipelines {
            &self.pipelines
        }

        /// Records one command buffer and submits it in one vkQueueSubmit2 that waits for
        /// `waits` and signals the timeline and an exportable binary semaphore, all with
        /// ALL_COMMANDS, then exports the SYNC_FD once.
        pub(crate) fn submit(
            &self,
            waits: Vec<SyncFile>,
            record: impl FnOnce(vk::CommandBuffer),
        ) -> Submitted {
            let device = &self.device;
            // SAFETY: the pool belongs to this device and is used only from this thread.
            let command_buffer = unsafe {
                device.allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(self.pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(1),
                )
            }
            .expect("vkAllocateCommandBuffers")[0];
            // SAFETY: a new primary command buffer of this device.
            unsafe {
                device.begin_command_buffer(
                    command_buffer,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
            }
            .expect("vkBeginCommandBuffer");
            record(command_buffer);
            // SAFETY: the command buffer is recording.
            unsafe { device.end_command_buffer(command_buffer) }.expect("vkEndCommandBuffer");

            let mut semaphores: Vec<vk::Semaphore> =
                waits.into_iter().map(|f| self.import_wait(f)).collect();
            let export = self.exportable_semaphore();
            let value = self.last_value.get() + 1;
            let wait_infos: Vec<_> = semaphores
                .iter()
                .map(|&s| {
                    vk::SemaphoreSubmitInfo::default()
                        .semaphore(s)
                        .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                })
                .collect();
            let signal_infos = [
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(self.timeline)
                    .value(value)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(export)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
            ];
            let command_infos =
                [vk::CommandBufferSubmitInfo::default().command_buffer(command_buffer)];
            let submit = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&wait_infos)
                .command_buffer_infos(&command_infos)
                .signal_semaphore_infos(&signal_infos);
            // SAFETY: every handle belongs to this device; the wait semaphores carry imported
            // payloads, the export semaphore is new, and the timeline value increases.
            unsafe { device.queue_submit2(self.queue, &[submit], vk::Fence::null()) }
                .unwrap_or_else(|e| panic!("{}: vkQueueSubmit2: {e}", self.label));
            self.last_value.set(value);
            let fence = self.export_sync_file(export);
            semaphores.push(export);
            self.in_flight.borrow_mut().push(InFlight {
                value,
                command_buffer,
                semaphores,
            });
            Submitted { value, fence }
        }

        /// Blocks until the timeline reaches `value` (tests only), then frees what completed.
        pub(crate) fn wait(&self, value: u64) {
            let semaphores = [self.timeline];
            let values = [value];
            // SAFETY: the timeline semaphore belongs to this device.
            unsafe {
                self.device.wait_semaphores(
                    &vk::SemaphoreWaitInfo::default()
                        .semaphores(&semaphores)
                        .values(&values),
                    WAIT_TIMEOUT.as_nanos() as u64,
                )
            }
            .unwrap_or_else(|e| panic!("{}: waiting for timeline {value}: {e}", self.label));
            self.retire();
        }

        /// vkDeviceWaitIdle, then frees every submission's objects.
        pub(crate) fn idle(&self) {
            // SAFETY: the device is live; waiting has no other precondition.
            unsafe { self.device.device_wait_idle() }.expect("vkDeviceWaitIdle");
            self.retire();
        }

        fn retire(&self) {
            // SAFETY: the timeline semaphore belongs to this device.
            let completed = unsafe { self.device.get_semaphore_counter_value(self.timeline) }
                .expect("vkGetSemaphoreCounterValue");
            self.in_flight.borrow_mut().retain(|f| {
                if f.value > completed {
                    return true;
                }
                // SAFETY: the submission that used these objects has completed.
                unsafe {
                    self.device
                        .free_command_buffers(self.pool, &[f.command_buffer]);
                    for &s in &f.semaphores {
                        self.device.destroy_semaphore(s, None);
                    }
                }
                false
            });
        }

        /// A binary semaphore that takes a SYNC_FD payload temporarily
        /// (VUID-VkImportSemaphoreFdInfoKHR-handleType-07307).
        fn import_wait(&self, fence: SyncFile) -> vk::Semaphore {
            // SAFETY: plain creation; on success the import takes ownership of the fd.
            unsafe {
                let semaphore = self
                    .device
                    .create_semaphore(&vk::SemaphoreCreateInfo::default(), None)
                    .expect("wait semaphore");
                self.semaphore_fd
                    .import_semaphore_fd(
                        &vk::ImportSemaphoreFdInfoKHR::default()
                            .semaphore(semaphore)
                            .flags(vk::SemaphoreImportFlags::TEMPORARY)
                            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD)
                            .fd(fence.into_fd().into_raw_fd()),
                    )
                    .expect("vkImportSemaphoreFdKHR(SYNC_FD)");
                semaphore
            }
        }

        fn exportable_semaphore(&self) -> vk::Semaphore {
            let mut export = vk::ExportSemaphoreCreateInfo::default()
                .handle_types(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
            // SAFETY: SYNC_FD export was checked when the device was opened.
            unsafe {
                self.device.create_semaphore(
                    &vk::SemaphoreCreateInfo::default().push_next(&mut export),
                    None,
                )
            }
            .expect("exportable semaphore")
        }

        /// The copy-transference export; called once per signal operation.
        fn export_sync_file(&self, semaphore: vk::Semaphore) -> SyncFile {
            // SAFETY: the semaphore has a submitted signal operation (VUID-03254).
            let fd = unsafe {
                self.semaphore_fd.get_semaphore_fd(
                    &vk::SemaphoreGetFdInfoKHR::default()
                        .semaphore(semaphore)
                        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD),
                )
            }
            .expect("vkGetSemaphoreFdKHR(SYNC_FD)");
            assert!(
                fd >= 0,
                "{}: the driver exported -1 (already signaled); the gate needs a sync_file",
                self.label
            );
            // SAFETY: vkGetSemaphoreFdKHR returned a new fd that we now own.
            SyncFile::from_fd(unsafe { OwnedFd::from_raw_fd(fd) })
        }

        fn allocate(
            &self,
            name: &str,
            requirements: vk::MemoryRequirements,
            location: MemoryLocation,
            scheme: AllocationScheme,
        ) -> Allocation {
            self.allocator
                .borrow_mut()
                .allocate(&AllocationCreateDesc {
                    name,
                    requirements,
                    location,
                    linear: !matches!(scheme, AllocationScheme::DedicatedImage(_)),
                    allocation_scheme: scheme,
                })
                .unwrap_or_else(|e| panic!("{}: allocating {name}: {e}", self.label))
        }

        fn free(&self, allocation: Allocation) {
            self.allocator
                .borrow_mut()
                .free(allocation)
                .expect("gpu-allocator free");
        }

        /// The compositor's FP16 scene (color attachment and sampled).
        pub(crate) fn scene_image(&self, width: u32, height: u32) -> SceneImage<'_> {
            let device = &self.device;
            // SAFETY: plain creation, binding and view creation on a live device.
            unsafe {
                let image = device
                    .create_image(
                        &vk::ImageCreateInfo::default()
                            .image_type(vk::ImageType::TYPE_2D)
                            .format(pipelines::SCENE_FORMAT)
                            .extent(vk::Extent3D {
                                width,
                                height,
                                depth: 1,
                            })
                            .mip_levels(1)
                            .array_layers(1)
                            .samples(vk::SampleCountFlags::TYPE_1)
                            .tiling(vk::ImageTiling::OPTIMAL)
                            .usage(
                                vk::ImageUsageFlags::COLOR_ATTACHMENT
                                    | vk::ImageUsageFlags::SAMPLED,
                            )
                            .initial_layout(vk::ImageLayout::UNDEFINED),
                        None,
                    )
                    .expect("scene image");
                let allocation = self.allocate(
                    "scene",
                    device.get_image_memory_requirements(image),
                    MemoryLocation::GpuOnly,
                    AllocationScheme::DedicatedImage(image),
                );
                device
                    .bind_image_memory(image, allocation.memory(), allocation.offset())
                    .expect("bind scene memory");
                let view = device
                    .create_image_view(
                        &vk::ImageViewCreateInfo::default()
                            .image(image)
                            .view_type(vk::ImageViewType::TYPE_2D)
                            .format(pipelines::SCENE_FORMAT)
                            .subresource_range(crate::rec::COLOR_RANGE),
                        None,
                    )
                    .expect("scene view");
                SceneImage {
                    vk: self,
                    image,
                    view,
                    allocation: Some(allocation),
                    size: (width, height),
                    layout: Cell::new(vk::ImageLayout::UNDEFINED),
                }
            }
        }

        /// A buffer from gpu-allocator (dedicated, so a host invalidate can use WHOLE_SIZE).
        pub(crate) fn buffer(
            &self,
            size: u64,
            usage: vk::BufferUsageFlags,
            location: MemoryLocation,
        ) -> Buffer<'_> {
            let device = &self.device;
            // SAFETY: plain creation and binding on a live device.
            unsafe {
                let buffer = device
                    .create_buffer(
                        &vk::BufferCreateInfo::default().size(size).usage(usage),
                        None,
                    )
                    .expect("buffer");
                let allocation = self.allocate(
                    "buffer",
                    device.get_buffer_memory_requirements(buffer),
                    location,
                    AllocationScheme::DedicatedBuffer(buffer),
                );
                device
                    .bind_buffer_memory(buffer, allocation.memory(), allocation.offset())
                    .expect("bind buffer memory");
                Buffer {
                    vk: self,
                    buffer,
                    allocation: Some(allocation),
                    size,
                }
            }
        }
    }

    impl Drop for Vk {
        fn drop(&mut self) {
            self.idle();
            self.pipelines.destroy(&self.device);
            // SAFETY: the device is idle and every object below was created from it; the
            // allocator is dropped before the device, the messenger before the instance.
            unsafe {
                self.device.destroy_command_pool(self.pool, None);
                self.device.destroy_semaphore(self.timeline, None);
                ManuallyDrop::drop(&mut self.allocator);
                self.device.destroy_device(None);
                self.debug_utils
                    .destroy_debug_utils_messenger(self.messenger, None);
                self.instance.destroy_instance(None);
            }
        }
    }

    /// An image owned by one device, with the layout its last submission left.
    pub(crate) struct SceneImage<'v> {
        vk: &'v Vk,
        image: vk::Image,
        view: vk::ImageView,
        allocation: Option<Allocation>,
        size: (u32, u32),
        layout: Cell<vk::ImageLayout>,
    }

    impl SceneImage<'_> {
        pub(crate) fn image(&self) -> vk::Image {
            self.image
        }

        pub(crate) fn view(&self) -> vk::ImageView {
            self.view
        }

        pub(crate) fn size(&self) -> (u32, u32) {
            self.size
        }

        pub(crate) fn layout(&self) -> vk::ImageLayout {
            self.layout.get()
        }

        pub(crate) fn set_layout(&self, layout: vk::ImageLayout) {
            self.layout.set(layout);
        }
    }

    impl Drop for SceneImage<'_> {
        fn drop(&mut self) {
            self.vk.idle();
            // SAFETY: the device is idle, so no submission uses the image any more.
            unsafe {
                self.vk.device.destroy_image_view(self.view, None);
                self.vk.device.destroy_image(self.image, None);
            }
            if let Some(allocation) = self.allocation.take() {
                self.vk.free(allocation);
            }
        }
    }

    /// A buffer owned by one device.
    pub(crate) struct Buffer<'v> {
        vk: &'v Vk,
        buffer: vk::Buffer,
        allocation: Option<Allocation>,
        size: u64,
    }

    impl Buffer<'_> {
        pub(crate) fn handle(&self) -> vk::Buffer {
            self.buffer
        }

        /// The host-visible contents; invalidates first when the memory is not coherent.
        pub(crate) fn read(&self) -> Vec<u8> {
            let allocation = self.allocation.as_ref().expect("live allocation");
            if !allocation
                .memory_properties()
                .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
            {
                // SAFETY: the memory is mapped, dedicated (offset 0) and no longer written.
                unsafe {
                    self.vk.device.invalidate_mapped_memory_ranges(&[
                        vk::MappedMemoryRange::default()
                            .memory(allocation.memory())
                            .size(vk::WHOLE_SIZE),
                    ])
                }
                .expect("vkInvalidateMappedMemoryRanges");
            }
            let bytes = allocation.mapped_slice().expect("a host-visible buffer");
            bytes[..self.size as usize].to_vec()
        }
    }

    impl Drop for Buffer<'_> {
        fn drop(&mut self) {
            self.vk.idle();
            // SAFETY: the device is idle, so no submission uses the buffer any more.
            unsafe { self.vk.device.destroy_buffer(self.buffer, None) };
            if let Some(allocation) = self.allocation.take() {
                self.vk.free(allocation);
            }
        }
    }

    fn messenger_info(diagnostics: &Arc<Diagnostics>) -> vk::DebugUtilsMessengerCreateInfoEXT<'_> {
        vk::DebugUtilsMessengerCreateInfoEXT::default()
            .message_severity(
                vk::DebugUtilsMessageSeverityFlagsEXT::WARNING
                    | vk::DebugUtilsMessageSeverityFlagsEXT::ERROR,
            )
            .message_type(
                vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                    | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                    | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
            )
            .pfn_user_callback(Some(diag::callback))
            .user_data(Arc::as_ptr(diagnostics).cast_mut().cast())
    }

    fn bool_setting<'a>(name: &'a CStr, value: &'a vk::Bool32) -> vk::LayerSettingEXT<'a> {
        vk::LayerSettingEXT {
            p_layer_name: VALIDATION_LAYER.as_ptr(),
            p_setting_name: name.as_ptr(),
            ty: vk::LayerSettingTypeEXT::BOOL32,
            value_count: 1,
            p_values: std::ptr::from_ref(value).cast(),
            ..Default::default()
        }
    }

    /// The instance, with the messenger in pNext (messages of instance creation and
    /// destruction) and the validation settings of `Validation::CoreAndSync`.
    fn create_instance(entry: &ash::Entry, diagnostics: &Arc<Diagnostics>) -> ash::Instance {
        // SAFETY: plain queries on a loaded entry.
        let (layers, layer_extensions) = unsafe {
            (
                entry.enumerate_instance_layer_properties(),
                entry.enumerate_instance_extension_properties(Some(VALIDATION_LAYER)),
            )
        };
        let has_layer = layers
            .expect("vkEnumerateInstanceLayerProperties")
            .iter()
            .any(|l| l.layer_name_as_c_str() == Ok(VALIDATION_LAYER));
        assert!(
            has_layer,
            "S1 needs {VALIDATION_LAYER:?} (validation is part of the gate)"
        );
        // Without VK_EXT_layer_settings the layer would ignore the settings below and run
        // without synchronization validation.
        assert!(
            layer_extensions
                .unwrap_or_default()
                .iter()
                .any(|e| e.extension_name_as_c_str() == Ok(ext::layer_settings::NAME)),
            "{VALIDATION_LAYER:?} lacks VK_EXT_layer_settings, which S1 needs to enable \
             synchronization validation"
        );
        let extensions = [
            ext::debug_utils::NAME.as_ptr(),
            ext::layer_settings::NAME.as_ptr(),
        ];
        let layers = [VALIDATION_LAYER.as_ptr()];
        let (enabled, disabled) = (vk::TRUE, vk::FALSE);
        let callback_action: [*const c_char; 1] = [c"VK_DBG_LAYER_ACTION_CALLBACK".as_ptr()];
        let settings = [
            bool_setting(c"validate_core", &enabled),
            bool_setting(c"validate_sync", &enabled),
            bool_setting(c"syncval_submit_time_validation", &enabled),
            bool_setting(c"enable_message_limit", &disabled),
            vk::LayerSettingEXT {
                p_layer_name: VALIDATION_LAYER.as_ptr(),
                p_setting_name: c"debug_action".as_ptr(),
                ty: vk::LayerSettingTypeEXT::STRING,
                value_count: 1,
                p_values: callback_action.as_ptr().cast(),
                ..Default::default()
            },
        ];
        let mut layer_settings = vk::LayerSettingsCreateInfoEXT::default().settings(&settings);
        let mut messenger = messenger_info(diagnostics);
        let app = vk::ApplicationInfo::default()
            .application_name(c"kokewm-s1-spike-gate")
            .api_version(vk::API_VERSION_1_3);
        // SAFETY: every pointer in the create info lives on this stack frame.
        unsafe {
            entry.create_instance(
                &vk::InstanceCreateInfo::default()
                    .application_info(&app)
                    .enabled_layer_names(&layers)
                    .enabled_extension_names(&extensions)
                    .push_next(&mut messenger)
                    .push_next(&mut layer_settings),
                None,
            )
        }
        .expect("vkCreateInstance with validation")
    }

    /// The physical device whose primary or render node is `node` (VK_EXT_physical_device_drm).
    fn find_physical_device(
        instance: &ash::Instance,
        node: &Path,
        label: &str,
    ) -> vk::PhysicalDevice {
        let stat = rustix::fs::stat(node)
            .unwrap_or_else(|e| panic!("cannot stat {}: {e}", node.display()));
        let wanted = (
            i64::from(rustix::fs::major(stat.st_rdev)),
            i64::from(rustix::fs::minor(stat.st_rdev)),
        );
        // SAFETY: queries on a live instance; the pNext chains live on this stack frame.
        unsafe {
            let physicals = instance
                .enumerate_physical_devices()
                .expect("vkEnumeratePhysicalDevices");
            for physical in physicals {
                let extensions = instance
                    .enumerate_device_extension_properties(physical)
                    .expect("vkEnumerateDeviceExtensionProperties");
                if !extensions
                    .iter()
                    .any(|e| e.extension_name_as_c_str() == Ok(ext::physical_device_drm::NAME))
                {
                    continue;
                }
                let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
                let mut driver = vk::PhysicalDeviceDriverProperties::default();
                let properties = {
                    let mut properties2 = vk::PhysicalDeviceProperties2::default()
                        .push_next(&mut drm)
                        .push_next(&mut driver);
                    instance.get_physical_device_properties2(physical, &mut properties2);
                    properties2.properties
                };
                let render = drm.has_render != 0 && (drm.render_major, drm.render_minor) == wanted;
                let primary =
                    drm.has_primary != 0 && (drm.primary_major, drm.primary_minor) == wanted;
                if render || primary {
                    println!(
                        "device {label}: {:?}, {:?} {:?}, Vulkan {}.{}.{}",
                        properties.device_name_as_c_str().unwrap_or_default(),
                        driver.driver_name_as_c_str().unwrap_or_default(),
                        driver.driver_info_as_c_str().unwrap_or_default(),
                        vk::api_version_major(properties.api_version),
                        vk::api_version_minor(properties.api_version),
                        vk::api_version_patch(properties.api_version),
                    );
                    return physical;
                }
            }
        }
        panic!("no Vulkan device for {}", node.display());
    }

    fn graphics_queue_family(instance: &ash::Instance, physical: vk::PhysicalDevice) -> u32 {
        // SAFETY: a query on a live instance.
        let families = unsafe { instance.get_physical_device_queue_family_properties(physical) };
        let index = families
            .iter()
            .position(|q| {
                q.queue_flags
                    .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE)
            })
            .expect("a graphics and compute queue family");
        index as u32
    }

    /// The device with the plan's 7 required extensions, timeline semaphores,
    /// synchronization2 and dynamic rendering; SYNC_FD must be importable and exportable.
    fn create_device(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        queue_family: u32,
    ) -> ash::Device {
        // SAFETY: queries on a live instance; the pNext chains live on this stack frame.
        unsafe {
            let available = instance
                .enumerate_device_extension_properties(physical)
                .expect("vkEnumerateDeviceExtensionProperties");
            for name in DEVICE_EXTENSIONS {
                assert!(
                    available
                        .iter()
                        .any(|e| e.extension_name_as_c_str() == Ok(name)),
                    "the device lacks {name:?}"
                );
            }
            let mut sync_fd = vk::ExternalSemaphoreProperties::default();
            instance.get_physical_device_external_semaphore_properties(
                physical,
                &vk::PhysicalDeviceExternalSemaphoreInfo::default()
                    .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD),
                &mut sync_fd,
            );
            assert!(
                sync_fd.external_semaphore_features.contains(
                    vk::ExternalSemaphoreFeatureFlags::EXPORTABLE
                        | vk::ExternalSemaphoreFeatureFlags::IMPORTABLE
                ),
                "SYNC_FD semaphores are not importable and exportable"
            );
            let priorities = [1.0f32];
            let queues = [vk::DeviceQueueCreateInfo::default()
                .queue_family_index(queue_family)
                .queue_priorities(&priorities)];
            let extensions: Vec<_> = DEVICE_EXTENSIONS.iter().map(|n| n.as_ptr()).collect();
            let mut vulkan12 =
                vk::PhysicalDeviceVulkan12Features::default().timeline_semaphore(true);
            let mut vulkan13 = vk::PhysicalDeviceVulkan13Features::default()
                .synchronization2(true)
                .dynamic_rendering(true);
            instance
                .create_device(
                    physical,
                    &vk::DeviceCreateInfo::default()
                        .queue_create_infos(&queues)
                        .enabled_extension_names(&extensions)
                        .push_next(&mut vulkan12)
                        .push_next(&mut vulkan13),
                    None,
                )
                .expect("vkCreateDevice")
        }
    }
}

/// The pipelines of both devices; they share one layout (push descriptor set 0 with a
/// combined image sampler at binding 0, 48 B of push constants), except the compute pass.
mod pipelines {
    use ash::vk;

    use crate::spirv;

    /// The compositor's scene format.
    pub(crate) const SCENE_FORMAT: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
    /// DRM ARGB8888 and XRGB8888 (XRGB through an identity-swizzle view).
    pub(crate) const DMABUF_FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
    pub(crate) const PUSH_BYTES: u32 = 48;

    pub(crate) struct Pipelines {
        set_layout: vk::DescriptorSetLayout,
        pub(crate) layout: vk::PipelineLayout,
        pub(crate) sampler: vk::Sampler,
        /// Premultiplied source-over into the scene.
        pub(crate) scene_solid: vk::Pipeline,
        pub(crate) scene_texture: vk::Pipeline,
        /// Scene → dmabuf (NaN scrub and clamp).
        pub(crate) encode: vk::Pipeline,
        /// A client's opaque rect (replace) into a dmabuf.
        pub(crate) client_solid: vk::Pipeline,
        heavy_set_layout: vk::DescriptorSetLayout,
        pub(crate) heavy_layout: vk::PipelineLayout,
        pub(crate) heavy: vk::Pipeline,
    }

    #[derive(Clone, Copy)]
    enum Blend {
        Replace,
        PremultipliedOver,
    }

    impl Pipelines {
        pub(crate) fn new(device: &ash::Device) -> Self {
            // SAFETY: plain object creation on a live device; every create info lives on this
            // stack frame and the shader modules are destroyed after pipeline creation.
            unsafe {
                let set_layout = descriptor_layout(
                    device,
                    vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                    vk::ShaderStageFlags::FRAGMENT,
                );
                let ranges = [vk::PushConstantRange::default()
                    .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
                    .size(PUSH_BYTES)];
                let layout = pipeline_layout(device, set_layout, &ranges);
                let heavy_set_layout = descriptor_layout(
                    device,
                    vk::DescriptorType::STORAGE_BUFFER,
                    vk::ShaderStageFlags::COMPUTE,
                );
                let heavy_ranges = [vk::PushConstantRange::default()
                    .stage_flags(vk::ShaderStageFlags::COMPUTE)
                    .size(4)];
                let heavy_layout = pipeline_layout(device, heavy_set_layout, &heavy_ranges);
                let sampler = device
                    .create_sampler(
                        &vk::SamplerCreateInfo::default()
                            .mag_filter(vk::Filter::NEAREST)
                            .min_filter(vk::Filter::NEAREST)
                            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                        None,
                    )
                    .expect("sampler");
                let module = |words: &[u32]| {
                    device
                        .create_shader_module(
                            &vk::ShaderModuleCreateInfo::default().code(words),
                            None,
                        )
                        .expect("shader module")
                };
                let quad = module(spirv::QUAD_VERT);
                let fullscreen = module(spirv::FULLSCREEN_VERT);
                let solid = module(spirv::SOLID_FRAG);
                let texture = module(spirv::TEXTURE_FRAG);
                let encode = module(spirv::ENCODE_FRAG);
                let heavy_module = module(spirv::HEAVY_COMP);
                let strip = vk::PrimitiveTopology::TRIANGLE_STRIP;
                let list = vk::PrimitiveTopology::TRIANGLE_LIST;
                let graphics = |vertex, fragment, format, blend, topology| {
                    graphics_pipeline(device, layout, vertex, fragment, format, blend, topology)
                };
                let pipelines = Self {
                    scene_solid: graphics(
                        quad,
                        solid,
                        SCENE_FORMAT,
                        Blend::PremultipliedOver,
                        strip,
                    ),
                    scene_texture: graphics(
                        quad,
                        texture,
                        SCENE_FORMAT,
                        Blend::PremultipliedOver,
                        strip,
                    ),
                    encode: graphics(fullscreen, encode, DMABUF_FORMAT, Blend::Replace, list),
                    client_solid: graphics(quad, solid, DMABUF_FORMAT, Blend::Replace, strip),
                    heavy: device
                        .create_compute_pipelines(
                            vk::PipelineCache::null(),
                            &[vk::ComputePipelineCreateInfo::default()
                                .stage(
                                    vk::PipelineShaderStageCreateInfo::default()
                                        .stage(vk::ShaderStageFlags::COMPUTE)
                                        .module(heavy_module)
                                        .name(c"main"),
                                )
                                .layout(heavy_layout)],
                            None,
                        )
                        .map_err(|(_, e)| e)
                        .expect("compute pipeline")[0],
                    set_layout,
                    layout,
                    sampler,
                    heavy_set_layout,
                    heavy_layout,
                };
                for m in [quad, fullscreen, solid, texture, encode, heavy_module] {
                    device.destroy_shader_module(m, None);
                }
                pipelines
            }
        }

        pub(crate) fn destroy(&self, device: &ash::Device) {
            // SAFETY: called on an idle device, once, from `Vk`'s Drop.
            unsafe {
                for p in [
                    self.scene_solid,
                    self.scene_texture,
                    self.encode,
                    self.client_solid,
                    self.heavy,
                ] {
                    device.destroy_pipeline(p, None);
                }
                device.destroy_pipeline_layout(self.layout, None);
                device.destroy_pipeline_layout(self.heavy_layout, None);
                device.destroy_descriptor_set_layout(self.set_layout, None);
                device.destroy_descriptor_set_layout(self.heavy_set_layout, None);
                device.destroy_sampler(self.sampler, None);
            }
        }
    }

    /// # Safety
    /// `device` must be live.
    unsafe fn descriptor_layout(
        device: &ash::Device,
        ty: vk::DescriptorType,
        stages: vk::ShaderStageFlags,
    ) -> vk::DescriptorSetLayout {
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(ty)
            .descriptor_count(1)
            .stage_flags(stages)];
        // SAFETY: the caller guarantees a live device; the create info lives on this frame.
        unsafe {
            device.create_descriptor_set_layout(
                &vk::DescriptorSetLayoutCreateInfo::default()
                    .flags(vk::DescriptorSetLayoutCreateFlags::PUSH_DESCRIPTOR_KHR)
                    .bindings(&bindings),
                None,
            )
        }
        .expect("descriptor set layout")
    }

    /// # Safety
    /// `device` must be live and own `set_layout`.
    unsafe fn pipeline_layout(
        device: &ash::Device,
        set_layout: vk::DescriptorSetLayout,
        ranges: &[vk::PushConstantRange],
    ) -> vk::PipelineLayout {
        let set_layouts = [set_layout];
        // SAFETY: the caller guarantees a live device; the create info lives on this frame.
        unsafe {
            device.create_pipeline_layout(
                &vk::PipelineLayoutCreateInfo::default()
                    .set_layouts(&set_layouts)
                    .push_constant_ranges(ranges),
                None,
            )
        }
        .expect("pipeline layout")
    }

    /// # Safety
    /// `device` must be live and own the layout and modules.
    unsafe fn graphics_pipeline(
        device: &ash::Device,
        layout: vk::PipelineLayout,
        vertex: vk::ShaderModule,
        fragment: vk::ShaderModule,
        format: vk::Format,
        blend: Blend,
        topology: vk::PrimitiveTopology,
    ) -> vk::Pipeline {
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(vertex)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(fragment)
                .name(c"main"),
        ];
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default();
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(topology);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let attachments = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(matches!(blend, Blend::PremultipliedOver))
            .src_color_blend_factor(vk::BlendFactor::ONE)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let color_blend =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&attachments);
        let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
        let formats = [format];
        let mut rendering =
            vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .color_blend_state(&color_blend)
            .dynamic_state(&dynamic)
            .layout(layout)
            .push_next(&mut rendering);
        // SAFETY: the caller guarantees a live device owning the layout and modules.
        unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) }
            .map_err(|(_, e)| e)
            .expect("graphics pipeline")[0]
    }
}

/// The command vocabulary of the gate: barriers (with the plan's FOREIGN rules), rendering,
/// draws, copies and the heavy dispatch.
mod rec {
    use ash::vk;

    use crate::Rect;
    use crate::gpu::Vk;
    use crate::pipelines::PUSH_BYTES;

    pub(crate) const COLOR_RANGE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    };

    type Scope = (vk::PipelineStageFlags2, vk::AccessFlags2);

    pub(crate) struct ImageBarrier {
        image: vk::Image,
        old: vk::ImageLayout,
        new: vk::ImageLayout,
        queues: (u32, u32),
        src: Scope,
        dst: Scope,
    }

    impl ImageBarrier {
        /// A layout transition of an image this device owns.
        pub(crate) fn local(
            image: vk::Image,
            old: vk::ImageLayout,
            new: vk::ImageLayout,
            src: Scope,
            dst: Scope,
        ) -> Self {
            Self {
                image,
                old,
                new,
                queues: (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED),
                src,
                dst,
            }
        }

        /// Acquire from QUEUE_FAMILY_FOREIGN_EXT. The source stage and access are NONE: the
        /// spec ignores them for an acquire (sync.adoc:8182-8189); the dependency on the
        /// foreign user is the semaphore wait with ALL_COMMANDS.
        pub(crate) fn acquire_foreign(
            vk: &Vk,
            image: vk::Image,
            old: vk::ImageLayout,
            new: vk::ImageLayout,
            dst: Scope,
        ) -> Self {
            Self {
                image,
                old,
                new,
                queues: (vk::QUEUE_FAMILY_FOREIGN_EXT, vk.queue_family()),
                src: (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
                dst,
            }
        }

        /// Release to QUEUE_FAMILY_FOREIGN_EXT in GENERAL. The destination stage and access
        /// are NONE (ignored for a release, sync.adoc:8130-8138); the signal with
        /// ALL_COMMANDS puts the release inside the exported fence.
        pub(crate) fn release_foreign(
            vk: &Vk,
            image: vk::Image,
            old: vk::ImageLayout,
            src: Scope,
        ) -> Self {
            Self {
                image,
                old,
                new: vk::ImageLayout::GENERAL,
                queues: (vk.queue_family(), vk::QUEUE_FAMILY_FOREIGN_EXT),
                src,
                dst: (vk::PipelineStageFlags2::NONE, vk::AccessFlags2::NONE),
            }
        }
    }

    pub(crate) fn barriers(
        vk: &Vk,
        cb: vk::CommandBuffer,
        images: &[ImageBarrier],
        memory: &[vk::MemoryBarrier2<'_>],
        buffers: &[vk::BufferMemoryBarrier2<'_>],
    ) {
        let images: Vec<_> = images
            .iter()
            .map(|b| {
                vk::ImageMemoryBarrier2::default()
                    .image(b.image)
                    .old_layout(b.old)
                    .new_layout(b.new)
                    .src_queue_family_index(b.queues.0)
                    .dst_queue_family_index(b.queues.1)
                    .src_stage_mask(b.src.0)
                    .src_access_mask(b.src.1)
                    .dst_stage_mask(b.dst.0)
                    .dst_access_mask(b.dst.1)
                    .subresource_range(COLOR_RANGE)
            })
            .collect();
        let info = vk::DependencyInfo::default()
            .image_memory_barriers(&images)
            .memory_barriers(memory)
            .buffer_memory_barriers(buffers);
        // SAFETY: `cb` is recording on this device and the barriers name its objects.
        unsafe { vk.device().cmd_pipeline_barrier2(cb, &info) };
    }

    /// The load operation of a rendering pass.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Load {
        Clear([f32; 4]),
        Preserve,
        Discard,
    }

    /// Begins dynamic rendering on `area` with the viewport covering `full`.
    pub(crate) fn begin_rendering(
        vk: &Vk,
        cb: vk::CommandBuffer,
        view: vk::ImageView,
        load: Load,
        area: Rect,
        full: Rect,
    ) {
        let (load_op, clear) = match load {
            Load::Clear(c) => (vk::AttachmentLoadOp::CLEAR, c),
            Load::Preserve => (vk::AttachmentLoadOp::LOAD, [0.0; 4]),
            Load::Discard => (vk::AttachmentLoadOp::DONT_CARE, [0.0; 4]),
        };
        let attachments = [vk::RenderingAttachmentInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(load_op)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue { float32: clear },
            })];
        let viewport = vk::Viewport {
            x: full.x as f32,
            y: full.y as f32,
            width: full.width as f32,
            height: full.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        // SAFETY: `cb` is recording and the view is in COLOR_ATTACHMENT_OPTIMAL.
        unsafe {
            vk.device().cmd_begin_rendering(
                cb,
                &vk::RenderingInfo::default()
                    .render_area(area.to_vk())
                    .layer_count(1)
                    .color_attachments(&attachments),
            );
            vk.device().cmd_set_viewport(cb, 0, &[viewport]);
        }
    }

    pub(crate) fn end_rendering(vk: &Vk, cb: vk::CommandBuffer) {
        // SAFETY: `cb` is inside a rendering pass.
        unsafe { vk.device().cmd_end_rendering(cb) };
    }

    pub(crate) fn scissor(vk: &Vk, cb: vk::CommandBuffer, rect: Rect) {
        // SAFETY: `cb` is recording.
        unsafe { vk.device().cmd_set_scissor(cb, 0, &[rect.to_vk()]) };
    }

    pub(crate) fn bind(vk: &Vk, cb: vk::CommandBuffer, pipeline: vk::Pipeline) {
        // SAFETY: `cb` is recording and the pipeline belongs to this device.
        unsafe {
            vk.device()
                .cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, pipeline)
        };
    }

    /// The push constants of quad.vert and the fragment shaders: dst, uv, color.
    pub(crate) fn push_quad(
        vk: &Vk,
        cb: vk::CommandBuffer,
        dst: [f32; 4],
        uv: [f32; 4],
        color: [f32; 4],
    ) {
        let bytes: Vec<u8> = [dst, uv, color]
            .iter()
            .flatten()
            .flat_map(|v| v.to_ne_bytes())
            .collect();
        debug_assert_eq!(bytes.len(), PUSH_BYTES as usize);
        // SAFETY: `cb` is recording; the range matches the shared layout.
        unsafe {
            vk.device().cmd_push_constants(
                cb,
                vk.pipelines().layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                &bytes,
            );
        }
    }

    /// Binds a view in SHADER_READ_ONLY_OPTIMAL as set 0, binding 0.
    pub(crate) fn push_texture(vk: &Vk, cb: vk::CommandBuffer, view: vk::ImageView) {
        let images = [vk::DescriptorImageInfo::default()
            .sampler(vk.pipelines().sampler)
            .image_view(view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let writes = [vk::WriteDescriptorSet::default()
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&images)];
        // SAFETY: `cb` is recording; the view and sampler belong to this device.
        unsafe {
            vk.push_descriptor().cmd_push_descriptor_set(
                cb,
                vk::PipelineBindPoint::GRAPHICS,
                vk.pipelines().layout,
                0,
                &writes,
            );
        }
    }

    pub(crate) fn draw(vk: &Vk, cb: vk::CommandBuffer, vertices: u32) {
        // SAFETY: `cb` is inside a rendering pass with a bound pipeline and dynamic state set.
        unsafe { vk.device().cmd_draw(cb, vertices, 1, 0, 0) };
    }

    /// Copies a whole image in TRANSFER_SRC_OPTIMAL into a tightly packed buffer.
    pub(crate) fn copy_to_buffer(
        vk: &Vk,
        cb: vk::CommandBuffer,
        image: vk::Image,
        width: u32,
        height: u32,
        buffer: vk::Buffer,
    ) {
        let region = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            });
        // SAFETY: `cb` is recording outside a rendering pass; the buffer is large enough.
        unsafe {
            vk.device().cmd_copy_image_to_buffer(
                cb,
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                buffer,
                &[region],
            );
        }
    }

    /// vkCmdFillBuffer of a whole buffer with `value`.
    pub(crate) fn fill(vk: &Vk, cb: vk::CommandBuffer, buffer: vk::Buffer, value: u32) {
        // SAFETY: `cb` is recording outside a rendering pass; the buffer belongs to this device
        // and has TRANSFER_DST usage.
        unsafe {
            vk.device()
                .cmd_fill_buffer(cb, buffer, 0, vk::WHOLE_SIZE, value)
        };
    }

    /// heavy.comp: `groups` x 64 invocations of a bounded busy loop writing to `output`.
    pub(crate) fn dispatch_heavy(
        vk: &Vk,
        cb: vk::CommandBuffer,
        output: vk::Buffer,
        iterations: u32,
        groups: u32,
    ) {
        let pipelines = vk.pipelines();
        let buffers = [vk::DescriptorBufferInfo::default()
            .buffer(output)
            .range(vk::WHOLE_SIZE)];
        let writes = [vk::WriteDescriptorSet::default()
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
            .buffer_info(&buffers)];
        // SAFETY: `cb` is recording outside a rendering pass; every object belongs to this
        // device and the output buffer holds `groups` x 64 words.
        unsafe {
            let device = vk.device();
            device.cmd_bind_pipeline(cb, vk::PipelineBindPoint::COMPUTE, pipelines.heavy);
            vk.push_descriptor().cmd_push_descriptor_set(
                cb,
                vk::PipelineBindPoint::COMPUTE,
                pipelines.heavy_layout,
                0,
                &writes,
            );
            device.cmd_push_constants(
                cb,
                pipelines.heavy_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                &iterations.to_ne_bytes(),
            );
            device.cmd_dispatch(cb, groups, 1, 1);
        }
    }
}

/// GBM buffers, dmabuf import into Vulkan, and the dma-buf sync_file ioctls.
mod dmabuf {
    use std::fs::File;
    use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, IntoRawFd, OwnedFd};
    use std::path::Path;

    use ash::vk;
    use rustix::ioctl::{Opcode, Setter, Updater, opcode};

    use crate::gpu::Vk;
    use crate::pipelines::DMABUF_FORMAT;

    /// A Linux sync_file.
    pub(crate) struct SyncFile(OwnedFd);

    impl SyncFile {
        pub(crate) fn from_fd(fd: OwnedFd) -> Self {
            Self(fd)
        }

        /// Readable (poll, timeout 0) once every fence in it has signaled.
        pub(crate) fn is_signaled(&self) -> bool {
            let mut fds = [rustix::event::PollFd::new(
                &self.0,
                rustix::event::PollFlags::IN,
            )];
            let zero = rustix::event::Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            rustix::event::poll(&mut fds, Some(&zero)).expect("poll(sync_file)") == 1
        }

        pub(crate) fn into_fd(self) -> OwnedFd {
            self.0
        }
    }

    /// Which fences of a dma-buf an ioctl concerns (`DMA_BUF_SYNC_READ` / `_WRITE`).
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Access {
        /// Export: the writers' fences (what a reader waits for). Import: a reader's fence.
        Read,
        /// Export: all fences (what a writer waits for). Import: a writer's fence.
        Write,
    }

    impl Access {
        fn flags(self) -> u32 {
            match self {
                Access::Read => 1,
                Access::Write => 2,
            }
        }
    }

    /// `struct dma_buf_export_sync_file` and `struct dma_buf_import_sync_file`
    /// (/usr/include/linux/dma-buf.h).
    #[repr(C)]
    struct DmaBufSyncFile {
        flags: u32,
        fd: i32,
    }

    const EXPORT_SYNC_FILE: Opcode = opcode::read_write::<DmaBufSyncFile>(b'b', 2);
    const IMPORT_SYNC_FILE: Opcode = opcode::write::<DmaBufSyncFile>(b'b', 3);
    /// `DMA_BUF_IOCTL_SYNC` with `struct dma_buf_sync { __u64 flags; }`.
    const CPU_SYNC: Opcode = opcode::write::<u64>(b'b', 0);
    const CPU_SYNC_END: u64 = 1 << 2;

    fn export_sync_file(dmabuf: BorrowedFd<'_>, access: Access) -> SyncFile {
        let mut arg = DmaBufSyncFile {
            flags: access.flags(),
            fd: -1,
        };
        // SAFETY: DMA_BUF_IOCTL_EXPORT_SYNC_FILE reads and writes exactly this struct; on
        // success the kernel stores a new fd that we own.
        unsafe {
            rustix::ioctl::ioctl(dmabuf, Updater::<EXPORT_SYNC_FILE, _>::new(&mut arg))
                .expect("DMA_BUF_IOCTL_EXPORT_SYNC_FILE");
            SyncFile(OwnedFd::from_raw_fd(arg.fd))
        }
    }

    fn import_sync_file(dmabuf: BorrowedFd<'_>, access: Access, fence: &SyncFile) {
        let arg = DmaBufSyncFile {
            flags: access.flags(),
            fd: fence.0.as_raw_fd(),
        };
        // SAFETY: DMA_BUF_IOCTL_IMPORT_SYNC_FILE reads exactly this struct and does not keep
        // the fd.
        unsafe { rustix::ioctl::ioctl(dmabuf, Setter::<IMPORT_SYNC_FILE, _>::new(arg)) }
            .expect("DMA_BUF_IOCTL_IMPORT_SYNC_FILE");
    }

    fn cpu_sync(dmabuf: BorrowedFd<'_>, flags: u64) {
        // SAFETY: DMA_BUF_IOCTL_SYNC reads exactly one u64.
        unsafe { rustix::ioctl::ioctl(dmabuf, Setter::<CPU_SYNC, _>::new(flags)) }
            .expect("DMA_BUF_IOCTL_SYNC");
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum Fourcc {
        Argb8888,
        Xrgb8888,
    }

    impl Fourcc {
        fn gbm(self) -> gbm::Format {
            match self {
                Fourcc::Argb8888 => gbm::Format::Argb8888,
                Fourcc::Xrgb8888 => gbm::Format::Xrgb8888,
            }
        }

        /// X formats: alpha is ignored.
        pub(crate) fn is_opaque(self) -> bool {
            self == Fourcc::Xrgb8888
        }

        pub(crate) fn name(self) -> &'static str {
            match self {
                Fourcc::Argb8888 => "ARGB8888",
                Fourcc::Xrgb8888 => "XRGB8888",
            }
        }

        pub(crate) fn from_name(name: &str) -> Option<Self> {
            [Fourcc::Argb8888, Fourcc::Xrgb8888]
                .into_iter()
                .find(|f| f.name() == name)
        }
    }

    /// A DRM format modifier.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) struct Modifier(pub(crate) u64);

    impl Modifier {
        pub(crate) const LINEAR: Self = Self(0);
        pub(crate) const TILED_4: Self = Self::intel(9);
        pub(crate) const RC_CCS: Self = Self::intel(10);
        /// Two planes: the main surface with its CCS, and the clear color.
        pub(crate) const RC_CCS_CC: Self = Self::intel(12);
        pub(crate) const ALL: [Self; 4] =
            [Self::LINEAR, Self::TILED_4, Self::RC_CCS, Self::RC_CCS_CC];

        const fn intel(value: u64) -> Self {
            Self((0x01 << 56) | value)
        }

        pub(crate) fn name(self) -> &'static str {
            match self {
                Self::LINEAR => "LINEAR",
                Self::TILED_4 => "4_TILED",
                Self::RC_CCS => "4_TILED_DG2_RC_CCS",
                Self::RC_CCS_CC => "4_TILED_DG2_RC_CCS_CC",
                _ => "other",
            }
        }
    }

    /// GBM usage flags; SCANOUT | RENDERING is what the TTY backend allocates.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub(crate) enum GbmUsage {
        Rendering,
        ScanoutRendering,
    }

    impl GbmUsage {
        fn flags(self) -> gbm::BufferObjectFlags {
            match self {
                GbmUsage::Rendering => gbm::BufferObjectFlags::RENDERING,
                GbmUsage::ScanoutRendering => {
                    gbm::BufferObjectFlags::SCANOUT | gbm::BufferObjectFlags::RENDERING
                }
            }
        }

        pub(crate) fn name(self) -> &'static str {
            match self {
                GbmUsage::Rendering => "RENDERING",
                GbmUsage::ScanoutRendering => "SCANOUT|RENDERING",
            }
        }
    }

    pub(crate) fn open_gbm(node: &Path) -> gbm::Device<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .open(node)
            .unwrap_or_else(|e| panic!("cannot open {}: {e}", node.display()));
        gbm::Device::new(file).expect("gbm_create_device")
    }

    /// A GBM buffer object in a single BO (all planes share one dma-buf).
    pub(crate) struct Bo {
        _bo: gbm::BufferObject<()>,
        fd: OwnedFd,
        width: u32,
        height: u32,
        modifier: Modifier,
        /// (offset, stride) per plane.
        planes: Vec<(u64, u64)>,
    }

    impl Bo {
        /// Allocates with exactly this modifier. LINEAR is allocated as a modifier list with
        /// the usage flags, never with GBM_BO_USE_LINEAR (that combination is EINVAL).
        pub(crate) fn allocate(
            gbm: &gbm::Device<File>,
            width: u32,
            height: u32,
            fourcc: Fourcc,
            modifier: Modifier,
            usage: GbmUsage,
        ) -> Result<Self, String> {
            let what = format!(
                "GBM {} {} {width}x{height} {}",
                modifier.name(),
                fourcc.name(),
                usage.name()
            );
            let bo = gbm
                .create_buffer_object_with_modifiers2::<()>(
                    width,
                    height,
                    fourcc.gbm(),
                    std::iter::once(gbm::Modifier::from(modifier.0)),
                    usage.flags(),
                )
                .map_err(|e| format!("{what}: allocation failed: {e}"))?;
            let got = u64::from(bo.modifier());
            if got != modifier.0 {
                return Err(format!("{what}: GBM chose modifier {got:#x}"));
            }
            let fd = bo.fd().map_err(|e| format!("{what}: no dma-buf fd: {e}"))?;
            let id = file_id(fd.as_fd());
            let mut planes = Vec::new();
            for plane in 0..bo.plane_count() as i32 {
                let plane_fd = bo
                    .fd_for_plane(plane)
                    .map_err(|e| format!("{what}: plane {plane} fd: {e}"))?;
                if file_id(plane_fd.as_fd()) != id {
                    return Err(format!("{what}: plane {plane} is in another BO"));
                }
                planes.push((
                    u64::from(bo.offset(plane)),
                    u64::from(bo.stride_for_plane(plane)),
                ));
            }
            Ok(Self {
                _bo: bo,
                fd,
                width,
                height,
                modifier,
                planes,
            })
        }

        pub(crate) fn planes(&self) -> &[(u64, u64)] {
            &self.planes
        }

        /// Runs `f` on the first `len` bytes of the dma-buf, mapped inside
        /// DMA_BUF_IOCTL_SYNC brackets.
        fn with_cpu_map<R>(&self, len: usize, write: bool, f: impl FnOnce(&mut [u8]) -> R) -> R {
            let (protection, access) = if write {
                (
                    rustix::mm::ProtFlags::READ | rustix::mm::ProtFlags::WRITE,
                    3u64,
                )
            } else {
                (rustix::mm::ProtFlags::READ, 1u64)
            };
            // SAFETY: maps `len` bytes of the dma-buf, which callers keep within the BO (plane
            // offsets and sizes from GBM); the mapping is unmapped below and not aliased.
            unsafe {
                let map = rustix::mm::mmap(
                    std::ptr::null_mut(),
                    len,
                    protection,
                    rustix::mm::MapFlags::SHARED,
                    &self.fd,
                    0,
                )
                .expect("mmap(dma-buf)");
                cpu_sync(self.fd.as_fd(), access);
                let result = f(std::slice::from_raw_parts_mut(map.cast::<u8>(), len));
                cpu_sync(self.fd.as_fd(), access | CPU_SYNC_END);
                rustix::mm::munmap(map, len).expect("munmap");
                result
            }
        }

        /// LINEAR: the bytes of plane 0 and its stride.
        fn linear_plane(&self) -> (usize, usize) {
            assert_eq!(self.modifier, Modifier::LINEAR, "CPU access needs LINEAR");
            let stride = self.planes[0].1 as usize;
            (stride * self.height as usize, stride)
        }

        /// Writes B8G8R8A8 pixels through the CPU mapping (a client's shm-like upload).
        pub(crate) fn cpu_write(&self, pixel: impl Fn(u32, u32) -> [u8; 4]) {
            let (width, height) = (self.width, self.height);
            let (len, stride) = self.linear_plane();
            self.with_cpu_map(len, true, |bytes| {
                for y in 0..height {
                    for x in 0..width {
                        let o = y as usize * stride + x as usize * 4;
                        bytes[o..o + 4].copy_from_slice(&pixel(x, y));
                    }
                }
            });
        }

        /// Reads the pixels through the CPU mapping, tightly packed.
        pub(crate) fn cpu_read(&self) -> Vec<u8> {
            let row = self.width as usize * 4;
            let height = self.height as usize;
            let (len, stride) = self.linear_plane();
            self.with_cpu_map(len, false, |bytes| {
                (0..height)
                    .flat_map(|y| bytes[y * stride..y * stride + row].iter().copied())
                    .collect()
            })
        }

        /// RC_CCS_CC: the clear-color plane (plane 1) through the CPU mapping. None for the
        /// other modifiers.
        pub(crate) fn clear_color(&self) -> Option<ClearColor> {
            if self.modifier != Modifier::RC_CCS_CC {
                return None;
            }
            let offset = self.planes[1].0 as usize;
            let len = offset + ClearColor::BYTES;
            Some(self.with_cpu_map(len, false, |bytes| {
                ClearColor(bytes[offset..].try_into().expect("the clear-color struct"))
            }))
        }
    }

    /// The clear-color plane of RC_CCS_CC (drm_fourcc.h, I915_FORMAT_MOD_4_TILED_DG2_RC_CCS_CC
    /// and I915_FORMAT_MOD_Y_TILED_GEN12_RC_CCS_CC): the raw clear color as four 32-bit
    /// channels R, G, B, A, then the converted color (the pixel in memory order) and flags.
    /// Only a fast clear writes it.
    pub(crate) struct ClearColor([u8; ClearColor::BYTES]);

    impl ClearColor {
        const BYTES: usize = 32;

        /// Float channels for a UNORM format; ANV stores the color as the format rounds it.
        pub(crate) fn raw(&self) -> [f32; 4] {
            std::array::from_fn(|i| {
                f32::from_le_bytes(self.0[i * 4..i * 4 + 4].try_into().expect("4 bytes"))
            })
        }

        /// The clear color as one pixel of the surface, in memory order.
        pub(crate) fn converted(&self) -> [u8; 4] {
            self.0[16..20].try_into().expect("4 bytes")
        }
    }

    impl std::fmt::Display for ClearColor {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "raw {:?}, then", self.raw())?;
            for byte in &self.0[16..] {
                write!(f, " {byte:02x}")?;
            }
            Ok(())
        }
    }

    fn file_id(fd: BorrowedFd<'_>) -> (u64, u64) {
        let stat = rustix::fs::fstat(fd).expect("fstat(dma-buf)");
        (stat.st_dev, stat.st_ino)
    }

    /// The view of an imported dmabuf.
    #[derive(Clone, Copy, Debug)]
    pub(crate) enum Swizzle {
        /// Render targets (VUID-VkRenderingInfo-colorAttachmentCount-09479) and A formats.
        Identity,
        /// Sampled X formats: alpha reads as one.
        OpaqueAlpha,
    }

    impl Swizzle {
        pub(crate) fn for_sampling(fourcc: Fourcc) -> Self {
            if fourcc.is_opaque() {
                Swizzle::OpaqueAlpha
            } else {
                Swizzle::Identity
            }
        }
    }

    /// A dmabuf imported into one device: DRM_FORMAT_MODIFIER tiling, explicit plane layout,
    /// a dedicated import of a dup of the fd, and a dup of the fd for the sync ioctls.
    pub(crate) struct Foreign<'v> {
        vk: &'v Vk,
        image: vk::Image,
        memory: vk::DeviceMemory,
        /// None for a copy source (VUID-VkImageViewCreateInfo-image-04441).
        view: Option<vk::ImageView>,
        dmabuf: OwnedFd,
        size: (u32, u32),
    }

    impl<'v> Foreign<'v> {
        pub(crate) fn import(
            vk: &'v Vk,
            bo: &Bo,
            usage: vk::ImageUsageFlags,
            swizzle: Swizzle,
        ) -> Result<Self, String> {
            let what = format!("import of {} for {usage:?}", bo.modifier.name());
            check_importable(vk, bo, usage).map_err(|e| format!("{what}: {e}"))?;
            let layouts: Vec<_> = bo
                .planes
                .iter()
                .map(|&(offset, row_pitch)| vk::SubresourceLayout {
                    offset,
                    size: 0,
                    row_pitch,
                    array_pitch: 0,
                    depth_pitch: 0,
                })
                .collect();
            let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
                .drm_format_modifier(bo.modifier.0)
                .plane_layouts(&layouts);
            let mut external = vk::ExternalMemoryImageCreateInfo::default()
                .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(DMABUF_FORMAT)
                .extent(vk::Extent3D {
                    width: bo.width,
                    height: bo.height,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                .usage(usage)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED)
                .push_next(&mut external)
                .push_next(&mut explicit);
            let device = vk.device();
            // SAFETY: the create info lives on this frame; the format, modifier and usage were
            // checked with vkGetPhysicalDeviceImageFormatProperties2 above.
            let image = unsafe { device.create_image(&info, None) }
                .map_err(|e| format!("{what}: vkCreateImage: {e}"))?;
            let memory = match import_memory(vk, image, bo) {
                Ok(memory) => memory,
                Err(e) => {
                    // SAFETY: the image was never used.
                    unsafe { device.destroy_image(image, None) };
                    return Err(format!("{what}: {e}"));
                }
            };
            let components = match swizzle {
                Swizzle::Identity => vk::ComponentMapping::default(),
                Swizzle::OpaqueAlpha => {
                    vk::ComponentMapping::default().a(vk::ComponentSwizzle::ONE)
                }
            };
            let view = usage
                .intersects(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED)
                .then(|| {
                    // SAFETY: the image is bound to memory; the create info lives on this frame.
                    unsafe {
                        device.create_image_view(
                            &vk::ImageViewCreateInfo::default()
                                .image(image)
                                .view_type(vk::ImageViewType::TYPE_2D)
                                .format(DMABUF_FORMAT)
                                .components(components)
                                .subresource_range(crate::rec::COLOR_RANGE),
                            None,
                        )
                    }
                })
                .transpose()
                .expect("dmabuf view");
            Ok(Self {
                vk,
                image,
                memory,
                view,
                dmabuf: bo.fd.try_clone().expect("dup(dma-buf)"),
                size: (bo.width, bo.height),
            })
        }

        pub(crate) fn image(&self) -> vk::Image {
            self.image
        }

        /// # Panics
        /// If the image was imported only as a copy source.
        pub(crate) fn view(&self) -> vk::ImageView {
            self.view
                .expect("a view: imported for rendering or sampling")
        }

        pub(crate) fn size(&self) -> (u32, u32) {
            self.size
        }

        /// DMA_BUF_IOCTL_EXPORT_SYNC_FILE on the dmabuf.
        pub(crate) fn export_sync_file(&self, access: Access) -> SyncFile {
            export_sync_file(self.dmabuf.as_fd(), access)
        }

        /// DMA_BUF_IOCTL_IMPORT_SYNC_FILE on the dmabuf.
        pub(crate) fn attach(&self, access: Access, fence: &SyncFile) {
            import_sync_file(self.dmabuf.as_fd(), access, fence);
        }
    }

    impl Drop for Foreign<'_> {
        fn drop(&mut self) {
            self.vk.idle();
            let device = self.vk.device();
            // SAFETY: the device is idle, so no submission uses these objects any more.
            unsafe {
                if let Some(view) = self.view {
                    device.destroy_image_view(view, None);
                }
                device.destroy_image(self.image, None);
                device.free_memory(self.memory, None);
            }
        }
    }

    fn format_features(usage: vk::ImageUsageFlags) -> vk::FormatFeatureFlags {
        let mut features = vk::FormatFeatureFlags::empty();
        if usage.contains(vk::ImageUsageFlags::COLOR_ATTACHMENT) {
            features |= vk::FormatFeatureFlags::COLOR_ATTACHMENT;
        }
        if usage.contains(vk::ImageUsageFlags::SAMPLED) {
            features |= vk::FormatFeatureFlags::SAMPLED_IMAGE;
        }
        if usage.contains(vk::ImageUsageFlags::TRANSFER_SRC) {
            features |= vk::FormatFeatureFlags::TRANSFER_SRC;
        }
        features
    }

    /// The modifier's plane count and features, and an import query with the same usage.
    fn check_importable(vk: &Vk, bo: &Bo, usage: vk::ImageUsageFlags) -> Result<(), String> {
        let instance = vk.instance();
        // SAFETY: queries on a live instance; the pNext chains live on this frame.
        unsafe {
            let count = {
                let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
                let mut properties = vk::FormatProperties2::default().push_next(&mut list);
                instance.get_physical_device_format_properties2(
                    vk.physical(),
                    DMABUF_FORMAT,
                    &mut properties,
                );
                list.drm_format_modifier_count as usize
            };
            let mut modifiers = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
            {
                let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
                    .drm_format_modifier_properties(&mut modifiers);
                let mut properties = vk::FormatProperties2::default().push_next(&mut list);
                instance.get_physical_device_format_properties2(
                    vk.physical(),
                    DMABUF_FORMAT,
                    &mut properties,
                );
            }
            let found = modifiers
                .iter()
                .find(|m| m.drm_format_modifier == bo.modifier.0)
                .ok_or("the modifier is not listed for B8G8R8A8_UNORM")?;
            if found.drm_format_modifier_plane_count as usize != bo.planes.len() {
                return Err(format!(
                    "Vulkan expects {} planes, GBM allocated {}",
                    found.drm_format_modifier_plane_count,
                    bo.planes.len()
                ));
            }
            let needed = format_features(usage);
            if !found.drm_format_modifier_tiling_features.contains(needed) {
                return Err(format!("the modifier lacks {needed:?}"));
            }
            let mut modifier_info = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
                .drm_format_modifier(bo.modifier.0)
                .sharing_mode(vk::SharingMode::EXCLUSIVE);
            let mut external_info = vk::PhysicalDeviceExternalImageFormatInfo::default()
                .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
            let info = vk::PhysicalDeviceImageFormatInfo2::default()
                .format(DMABUF_FORMAT)
                .ty(vk::ImageType::TYPE_2D)
                .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                .usage(usage)
                .push_next(&mut external_info)
                .push_next(&mut modifier_info);
            let mut external = vk::ExternalImageFormatProperties::default();
            let importable = {
                let mut properties = vk::ImageFormatProperties2::default().push_next(&mut external);
                instance
                    .get_physical_device_image_format_properties2(
                        vk.physical(),
                        &info,
                        &mut properties,
                    )
                    .map_err(|e| format!("vkGetPhysicalDeviceImageFormatProperties2: {e}"))?;
                external
                    .external_memory_properties
                    .external_memory_features
                    .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
            };
            if importable {
                Ok(())
            } else {
                Err("the dma-buf is not importable with this usage".into())
            }
        }
    }

    /// A dedicated import of a dup of the dma-buf fd, sized by the image's requirements so
    /// that ANV rejects a too small BO.
    fn import_memory(vk: &Vk, image: vk::Image, bo: &Bo) -> Result<vk::DeviceMemory, String> {
        let device = vk.device();
        let mut fd_properties = vk::MemoryFdPropertiesKHR::default();
        // SAFETY: queries on a live device and a valid dma-buf fd.
        let requirements = unsafe {
            vk.memory_fd()
                .get_memory_fd_properties(
                    vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
                    bo.fd.as_raw_fd(),
                    &mut fd_properties,
                )
                .map_err(|e| format!("vkGetMemoryFdPropertiesKHR: {e}"))?;
            device.get_image_memory_requirements(image)
        };
        let types = requirements.memory_type_bits & fd_properties.memory_type_bits;
        if types == 0 {
            return Err("no memory type fits both the image and the dma-buf".into());
        }
        let dup = bo.fd.try_clone().map_err(|e| format!("dup: {e}"))?;
        let mut import = vk::ImportMemoryFdInfoKHR::default()
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
            .fd(dup.as_raw_fd());
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        // SAFETY: the allocate info lives on this frame; on success Vulkan owns the fd, which
        // is then released from `dup`; the memory is bound once to a new image.
        unsafe {
            let memory = device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(requirements.size)
                        .memory_type_index(types.trailing_zeros())
                        .push_next(&mut import)
                        .push_next(&mut dedicated),
                    None,
                )
                .map_err(|e| format!("vkAllocateMemory(import): {e}"))?;
            let _owned_by_vulkan = dup.into_raw_fd();
            if let Err(e) = device.bind_image_memory(image, memory, 0) {
                device.free_memory(memory, None);
                return Err(format!("vkBindImageMemory: {e}"));
            }
            Ok(memory)
        }
    }
}

/// The fast-clear proof of step 7: a child process of this test runs one case of step 7 with
/// `INTEL_DEBUG=perf` (this process's environment is never changed) and reports B's
/// performance warnings, the comparison and the clear-color plane. ANV reports each warning
/// site once per process, so every case gets its own child.
///
/// ANV cannot slow-clear these buffers silently: vkCreateImage fails for an RC_CCS or
/// RC_CCS_CC modifier whose image has no CCS_E aux surface (`check_drm_format_mod` in
/// anv_image.c), and every path that leaves a color image without one warns ("Skipping aux",
/// "Disabling aux"). With aux, every declined fast clear warns in `anv_can_fast_clear_color`.
mod probe {
    use std::fmt;
    use std::io::{Read, Seek};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use crate::Rect;
    use crate::dmabuf::{self, Fourcc, Modifier};
    use crate::gate::{self, ClientCase};
    use crate::gpu::Vk;
    use crate::reader::Reader;

    /// Set on the child only: the case to run.
    const CASE_VAR: &str = "KOKE_S1_FAST_CLEAR_PROBE";
    const FAILURE_MARK: &str = "S1-PROBE-FAILURE ";
    const CLEAR_COLOR_MARK: &str = "S1-PROBE-CLEAR-COLOR-STORED ";
    const END_MARK: &str = "S1-PROBE-END validation=";
    /// The child labels its devices A and B; B's messages are the client's.
    const B_MESSAGE: &str = "[B ";
    /// Every way anv_can_fast_clear_color (anv_image.c) reports declining a fast clear.
    const NOT_FAST: [&str; 3] = ["Slow clearing", "Not fast clearing", "Don't fast-clear"];
    /// Every way anv_image.c reports a color image without its aux surface. B's first import
    /// in the child is the client buffer, and A imports the LINEAR target before B does, so
    /// these sites report for B's client buffer only.
    const AUX_LOST: [&str; 2] = ["Skipping aux", "Disabling aux"];
    const CHILD_TIMEOUT: Duration = Duration::from_secs(120);

    /// The case when this process is a probe child.
    pub(crate) fn case_from_env() -> Option<ClientCase> {
        let spec = std::env::var(CASE_VAR).ok()?;
        let fields: Vec<&str> = spec.split_whitespace().collect();
        let [modifier, fourcc, r, g, b, a, x, y, width, height] = fields[..] else {
            panic!("malformed {CASE_VAR}: {spec}");
        };
        let hex = |s: &str| u64::from_str_radix(s, 16).expect("hex field");
        let color = |s: &str| f32::from_bits(hex(s) as u32);
        let number = |s: &str| s.parse().expect("decimal field");
        Some(ClientCase {
            modifier: Modifier(hex(modifier)),
            fourcc: Fourcc::from_name(fourcc).expect("fourcc name"),
            clear: [color(r), color(g), color(b), color(a)],
            area: Rect::new(number(x), number(y), number(width), number(height)),
        })
    }

    fn encode(case: &ClientCase) -> String {
        let [r, g, b, a] = case.clear.map(f32::to_bits);
        let Rect {
            x,
            y,
            width,
            height,
        } = case.area;
        format!(
            "{:x} {} {r:x} {g:x} {b:x} {a:x} {x} {y} {width} {height}",
            case.modifier.0,
            case.fourcc.name(),
        )
    }

    /// In the child: step 7 for one case, on devices A and B of its own (no GpuSlot: the
    /// parent holds one and does not use the GPU while it waits for the child).
    pub(crate) fn serve(case: &ClientCase) {
        let node = crate::gpu_node();
        let a = Vk::open("A", &node);
        let b = Vk::open("B", &node);
        let diagnostics = [a.diagnostics(), b.diagnostics()];
        let sample = {
            let gbm = dmabuf::open_gbm(&node);
            let reader = Reader::new(&b);
            gate::sample_client(&a, &reader, &gbm, case)
        };
        drop((a, b));
        for failure in &sample.failures {
            println!("{FAILURE_MARK}{failure}");
        }
        if let Some(stored) = sample.clear_color_stored {
            println!("{CLEAR_COLOR_MARK}{stored}");
        }
        let validation: u64 = diagnostics.iter().map(|d| d.validation_count()).sum();
        println!("{END_MARK}{validation}");
    }

    /// What a probe child reported.
    pub(crate) struct Outcome {
        pub(crate) completed: bool,
        /// Validation messages of A and B.
        pub(crate) validation: u64,
        /// B's declined fast clears and lost aux surfaces (deduplicated).
        pub(crate) declines: Vec<String>,
        /// The child's failed comparisons.
        pub(crate) failures: Vec<String>,
        /// RC_CCS_CC: whether the clear-color plane held B's color.
        pub(crate) clear_color_stored: Option<bool>,
        /// The child's comparison of the readback.
        comparison: Option<String>,
        /// RC_CCS_CC: the child's report of the plane's contents.
        clear_color_plane: Option<String>,
        status: String,
        case: String,
    }

    impl fmt::Display for Outcome {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "child [{}] {}, completed {}, validation {}, failures {:?}, clear color stored \
                 {:?}, B's declines {:?}",
                self.case,
                self.status,
                self.completed,
                self.validation,
                self.failures,
                self.clear_color_stored,
                self.declines
            )?;
            if let Some(comparison) = &self.comparison {
                write!(f, "; readback {comparison}")?;
            }
            if let Some(plane) = &self.clear_color_plane {
                write!(f, "; {plane}")?;
            }
            Ok(())
        }
    }

    /// Runs this test binary as a child with `INTEL_DEBUG=perf` and the case.
    #[allow(
        clippy::disallowed_methods,
        reason = "the child's timeout needs wall time; there is no Clock to inject"
    )]
    pub(crate) fn run(case: &ClientCase) -> Outcome {
        let exe = std::env::current_exe().expect("the test binary");
        let mut stdout = tempfile::tempfile().expect("a temporary file in TMPDIR");
        let mut stderr = tempfile::tempfile().expect("a temporary file in TMPDIR");
        let mut child = Command::new(exe)
            .args([
                "spike_gate_all_modifiers",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CASE_VAR, encode(case))
            .env("INTEL_DEBUG", "perf")
            .stdin(Stdio::null())
            .stdout(stdout.try_clone().expect("dup"))
            .stderr(stderr.try_clone().expect("dup"))
            .spawn()
            .expect("spawning the probe child");
        let started = Instant::now();
        let (success, status) = loop {
            if let Some(status) = child.try_wait().expect("waitpid") {
                break (status.success(), status.to_string());
            }
            if started.elapsed() > CHILD_TIMEOUT {
                let _ = child.kill();
                let _ = child.wait();
                break (false, format!("killed after {CHILD_TIMEOUT:?}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut text = String::new();
        for file in [&mut stdout, &mut stderr] {
            file.rewind().expect("rewind");
            file.read_to_string(&mut text).expect("child output");
        }
        let marked = |mark: &str| {
            text.lines()
                .filter_map(|l| l.strip_prefix(mark))
                .map(|v| v.trim().to_owned())
                .collect::<Vec<_>>()
        };
        let validation = marked(END_MARK).first().and_then(|v| v.parse().ok());
        let mut declines: Vec<String> = text
            .lines()
            .filter(|l| l.starts_with(B_MESSAGE))
            .filter(|l| NOT_FAST.iter().chain(&AUX_LOST).any(|m| l.contains(m)))
            .map(|l| l.trim().to_owned())
            .collect();
        declines.sort();
        declines.dedup();
        Outcome {
            completed: success && validation.is_some(),
            validation: validation.unwrap_or(u64::MAX),
            declines,
            failures: marked(FAILURE_MARK),
            clear_color_stored: marked(CLEAR_COLOR_MARK)
                .first()
                .and_then(|v| v.parse().ok()),
            comparison: text
                .lines()
                .find(|l| l.starts_with("sample ") && l.contains(" px mismatched "))
                .and_then(|l| l.split_once("]: "))
                .map(|(_, comparison)| comparison.to_owned()),
            clear_color_plane: text
                .lines()
                .find_map(|l| l.split_once(": clear-color plane "))
                .map(|(_, plane)| format!("clear-color plane {plane}")),
            status,
            case: encode(case),
        }
    }
}

/// SPIR-V of the GLSL in docs/research/evidence/vkcore-spike/shaders/, generated by its
/// gen-spirv-module.sh (glslc --target-env=vulkan1.3 -O).
mod spirv {
    pub(crate) const QUAD_VERT: &[u32] = &[
        0x07230203, 0x00010600, 0x000d000b, 0x0000003f, 0x00000000, 0x00020011, 0x00000001,
        0x0006000b, 0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e,
        0x00000000, 0x00000001, 0x0009000f, 0x00000000, 0x00000004, 0x6e69616d, 0x00000000,
        0x0000000c, 0x00000016, 0x0000001a, 0x00000029, 0x00040047, 0x0000000c, 0x0000000b,
        0x0000002a, 0x00040047, 0x00000016, 0x0000001e, 0x00000000, 0x00030047, 0x00000018,
        0x00000002, 0x00050048, 0x00000018, 0x00000000, 0x00000023, 0x00000000, 0x00050048,
        0x00000018, 0x00000001, 0x00000023, 0x00000010, 0x00050048, 0x00000018, 0x00000002,
        0x00000023, 0x00000020, 0x00030047, 0x00000027, 0x00000002, 0x00050048, 0x00000027,
        0x00000000, 0x0000000b, 0x00000000, 0x00050048, 0x00000027, 0x00000001, 0x0000000b,
        0x00000001, 0x00050048, 0x00000027, 0x00000002, 0x0000000b, 0x00000003, 0x00050048,
        0x00000027, 0x00000003, 0x0000000b, 0x00000004, 0x00020013, 0x00000002, 0x00030021,
        0x00000003, 0x00000002, 0x00030016, 0x00000006, 0x00000020, 0x00040017, 0x00000007,
        0x00000006, 0x00000002, 0x00040015, 0x0000000a, 0x00000020, 0x00000001, 0x00040020,
        0x0000000b, 0x00000001, 0x0000000a, 0x0004003b, 0x0000000b, 0x0000000c, 0x00000001,
        0x0004002b, 0x0000000a, 0x0000000e, 0x00000001, 0x00040020, 0x00000015, 0x00000003,
        0x00000007, 0x0004003b, 0x00000015, 0x00000016, 0x00000003, 0x00040017, 0x00000017,
        0x00000006, 0x00000004, 0x0005001e, 0x00000018, 0x00000017, 0x00000017, 0x00000017,
        0x00040020, 0x00000019, 0x00000009, 0x00000018, 0x0004003b, 0x00000019, 0x0000001a,
        0x00000009, 0x00040020, 0x0000001b, 0x00000009, 0x00000017, 0x00040015, 0x00000024,
        0x00000020, 0x00000000, 0x0004002b, 0x00000024, 0x00000025, 0x00000001, 0x0004001c,
        0x00000026, 0x00000006, 0x00000025, 0x0006001e, 0x00000027, 0x00000017, 0x00000006,
        0x00000026, 0x00000026, 0x00040020, 0x00000028, 0x00000003, 0x00000027, 0x0004003b,
        0x00000028, 0x00000029, 0x00000003, 0x0004002b, 0x0000000a, 0x0000002a, 0x00000000,
        0x0004002b, 0x00000006, 0x00000033, 0x40000000, 0x0004002b, 0x00000006, 0x00000035,
        0x3f800000, 0x0004002b, 0x00000006, 0x00000038, 0x00000000, 0x00040020, 0x0000003c,
        0x00000003, 0x00000017, 0x0005002c, 0x00000007, 0x0000003e, 0x00000035, 0x00000035,
        0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005,
        0x0004003d, 0x0000000a, 0x0000000d, 0x0000000c, 0x000500c7, 0x0000000a, 0x0000000f,
        0x0000000d, 0x0000000e, 0x0004006f, 0x00000006, 0x00000010, 0x0000000f, 0x000500c3,
        0x0000000a, 0x00000012, 0x0000000d, 0x0000000e, 0x0004006f, 0x00000006, 0x00000013,
        0x00000012, 0x00050050, 0x00000007, 0x00000014, 0x00000010, 0x00000013, 0x00050041,
        0x0000001b, 0x0000001c, 0x0000001a, 0x0000000e, 0x0004003d, 0x00000017, 0x0000001d,
        0x0000001c, 0x0007004f, 0x00000007, 0x0000001e, 0x0000001d, 0x0000001d, 0x00000000,
        0x00000001, 0x0007004f, 0x00000007, 0x00000021, 0x0000001d, 0x0000001d, 0x00000002,
        0x00000003, 0x0008000c, 0x00000007, 0x00000023, 0x00000001, 0x0000002e, 0x0000001e,
        0x00000021, 0x00000014, 0x0003003e, 0x00000016, 0x00000023, 0x00050041, 0x0000001b,
        0x0000002b, 0x0000001a, 0x0000002a, 0x0004003d, 0x00000017, 0x0000002c, 0x0000002b,
        0x0007004f, 0x00000007, 0x0000002d, 0x0000002c, 0x0000002c, 0x00000000, 0x00000001,
        0x0007004f, 0x00000007, 0x00000030, 0x0000002c, 0x0000002c, 0x00000002, 0x00000003,
        0x0008000c, 0x00000007, 0x00000032, 0x00000001, 0x0000002e, 0x0000002d, 0x00000030,
        0x00000014, 0x0005008e, 0x00000007, 0x00000034, 0x00000032, 0x00000033, 0x00050083,
        0x00000007, 0x00000037, 0x00000034, 0x0000003e, 0x00050051, 0x00000006, 0x00000039,
        0x00000037, 0x00000000, 0x00050051, 0x00000006, 0x0000003a, 0x00000037, 0x00000001,
        0x00070050, 0x00000017, 0x0000003b, 0x00000039, 0x0000003a, 0x00000038, 0x00000035,
        0x00050041, 0x0000003c, 0x0000003d, 0x00000029, 0x0000002a, 0x0003003e, 0x0000003d,
        0x0000003b, 0x000100fd, 0x00010038,
    ];
    pub(crate) const SOLID_FRAG: &[u32] = &[
        0x07230203, 0x00010600, 0x000d000b, 0x00000012, 0x00000000, 0x00020011, 0x00000001,
        0x0006000b, 0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e,
        0x00000000, 0x00000001, 0x0007000f, 0x00000004, 0x00000004, 0x6e69616d, 0x00000000,
        0x00000009, 0x0000000c, 0x00030010, 0x00000004, 0x00000007, 0x00040047, 0x00000009,
        0x0000001e, 0x00000000, 0x00030047, 0x0000000a, 0x00000002, 0x00050048, 0x0000000a,
        0x00000000, 0x00000023, 0x00000000, 0x00050048, 0x0000000a, 0x00000001, 0x00000023,
        0x00000010, 0x00050048, 0x0000000a, 0x00000002, 0x00000023, 0x00000020, 0x00020013,
        0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00030016, 0x00000006, 0x00000020,
        0x00040017, 0x00000007, 0x00000006, 0x00000004, 0x00040020, 0x00000008, 0x00000003,
        0x00000007, 0x0004003b, 0x00000008, 0x00000009, 0x00000003, 0x0005001e, 0x0000000a,
        0x00000007, 0x00000007, 0x00000007, 0x00040020, 0x0000000b, 0x00000009, 0x0000000a,
        0x0004003b, 0x0000000b, 0x0000000c, 0x00000009, 0x00040015, 0x0000000d, 0x00000020,
        0x00000001, 0x0004002b, 0x0000000d, 0x0000000e, 0x00000002, 0x00040020, 0x0000000f,
        0x00000009, 0x00000007, 0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003,
        0x000200f8, 0x00000005, 0x00050041, 0x0000000f, 0x00000010, 0x0000000c, 0x0000000e,
        0x0004003d, 0x00000007, 0x00000011, 0x00000010, 0x0003003e, 0x00000009, 0x00000011,
        0x000100fd, 0x00010038,
    ];
    pub(crate) const TEXTURE_FRAG: &[u32] = &[
        0x07230203, 0x00010600, 0x000d000b, 0x0000001f, 0x00000000, 0x00020011, 0x00000001,
        0x0006000b, 0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e,
        0x00000000, 0x00000001, 0x0009000f, 0x00000004, 0x00000004, 0x6e69616d, 0x00000000,
        0x00000009, 0x0000000d, 0x00000011, 0x00000016, 0x00030010, 0x00000004, 0x00000007,
        0x00040047, 0x00000009, 0x0000001e, 0x00000000, 0x00040047, 0x0000000d, 0x00000021,
        0x00000000, 0x00040047, 0x0000000d, 0x00000022, 0x00000000, 0x00040047, 0x00000011,
        0x0000001e, 0x00000000, 0x00030047, 0x00000014, 0x00000002, 0x00050048, 0x00000014,
        0x00000000, 0x00000023, 0x00000000, 0x00050048, 0x00000014, 0x00000001, 0x00000023,
        0x00000010, 0x00050048, 0x00000014, 0x00000002, 0x00000023, 0x00000020, 0x00020013,
        0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00030016, 0x00000006, 0x00000020,
        0x00040017, 0x00000007, 0x00000006, 0x00000004, 0x00040020, 0x00000008, 0x00000003,
        0x00000007, 0x0004003b, 0x00000008, 0x00000009, 0x00000003, 0x00090019, 0x0000000a,
        0x00000006, 0x00000001, 0x00000000, 0x00000000, 0x00000000, 0x00000001, 0x00000000,
        0x0003001b, 0x0000000b, 0x0000000a, 0x00040020, 0x0000000c, 0x00000000, 0x0000000b,
        0x0004003b, 0x0000000c, 0x0000000d, 0x00000000, 0x00040017, 0x0000000f, 0x00000006,
        0x00000002, 0x00040020, 0x00000010, 0x00000001, 0x0000000f, 0x0004003b, 0x00000010,
        0x00000011, 0x00000001, 0x0005001e, 0x00000014, 0x00000007, 0x00000007, 0x00000007,
        0x00040020, 0x00000015, 0x00000009, 0x00000014, 0x0004003b, 0x00000015, 0x00000016,
        0x00000009, 0x00040015, 0x00000017, 0x00000020, 0x00000001, 0x0004002b, 0x00000017,
        0x00000018, 0x00000002, 0x00040015, 0x00000019, 0x00000020, 0x00000000, 0x0004002b,
        0x00000019, 0x0000001a, 0x00000003, 0x00040020, 0x0000001b, 0x00000009, 0x00000006,
        0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005,
        0x0004003d, 0x0000000b, 0x0000000e, 0x0000000d, 0x0004003d, 0x0000000f, 0x00000012,
        0x00000011, 0x00050057, 0x00000007, 0x00000013, 0x0000000e, 0x00000012, 0x00060041,
        0x0000001b, 0x0000001c, 0x00000016, 0x00000018, 0x0000001a, 0x0004003d, 0x00000006,
        0x0000001d, 0x0000001c, 0x0005008e, 0x00000007, 0x0000001e, 0x00000013, 0x0000001d,
        0x0003003e, 0x00000009, 0x0000001e, 0x000100fd, 0x00010038,
    ];
    pub(crate) const FULLSCREEN_VERT: &[u32] = &[
        0x07230203, 0x00010600, 0x000d000b, 0x0000002c, 0x00000000, 0x00020011, 0x00000001,
        0x0006000b, 0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e,
        0x00000000, 0x00000001, 0x0007000f, 0x00000000, 0x00000004, 0x6e69616d, 0x00000000,
        0x0000000c, 0x0000001d, 0x00040047, 0x0000000c, 0x0000000b, 0x0000002a, 0x00030047,
        0x0000001b, 0x00000002, 0x00050048, 0x0000001b, 0x00000000, 0x0000000b, 0x00000000,
        0x00050048, 0x0000001b, 0x00000001, 0x0000000b, 0x00000001, 0x00050048, 0x0000001b,
        0x00000002, 0x0000000b, 0x00000003, 0x00050048, 0x0000001b, 0x00000003, 0x0000000b,
        0x00000004, 0x00020013, 0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00030016,
        0x00000006, 0x00000020, 0x00040017, 0x00000007, 0x00000006, 0x00000002, 0x00040015,
        0x0000000a, 0x00000020, 0x00000001, 0x00040020, 0x0000000b, 0x00000001, 0x0000000a,
        0x0004003b, 0x0000000b, 0x0000000c, 0x00000001, 0x0004002b, 0x0000000a, 0x0000000e,
        0x00000001, 0x0004002b, 0x0000000a, 0x00000010, 0x00000002, 0x00040017, 0x00000017,
        0x00000006, 0x00000004, 0x00040015, 0x00000018, 0x00000020, 0x00000000, 0x0004002b,
        0x00000018, 0x00000019, 0x00000001, 0x0004001c, 0x0000001a, 0x00000006, 0x00000019,
        0x0006001e, 0x0000001b, 0x00000017, 0x00000006, 0x0000001a, 0x0000001a, 0x00040020,
        0x0000001c, 0x00000003, 0x0000001b, 0x0004003b, 0x0000001c, 0x0000001d, 0x00000003,
        0x0004002b, 0x0000000a, 0x0000001e, 0x00000000, 0x0004002b, 0x00000006, 0x00000020,
        0x40000000, 0x0004002b, 0x00000006, 0x00000022, 0x3f800000, 0x0004002b, 0x00000006,
        0x00000025, 0x00000000, 0x00040020, 0x00000029, 0x00000003, 0x00000017, 0x0005002c,
        0x00000007, 0x0000002b, 0x00000022, 0x00000022, 0x00050036, 0x00000002, 0x00000004,
        0x00000000, 0x00000003, 0x000200f8, 0x00000005, 0x0004003d, 0x0000000a, 0x0000000d,
        0x0000000c, 0x000500c4, 0x0000000a, 0x0000000f, 0x0000000d, 0x0000000e, 0x000500c7,
        0x0000000a, 0x00000011, 0x0000000f, 0x00000010, 0x0004006f, 0x00000006, 0x00000012,
        0x00000011, 0x000500c7, 0x0000000a, 0x00000014, 0x0000000d, 0x00000010, 0x0004006f,
        0x00000006, 0x00000015, 0x00000014, 0x00050050, 0x00000007, 0x00000016, 0x00000012,
        0x00000015, 0x0005008e, 0x00000007, 0x00000021, 0x00000016, 0x00000020, 0x00050083,
        0x00000007, 0x00000024, 0x00000021, 0x0000002b, 0x00050051, 0x00000006, 0x00000026,
        0x00000024, 0x00000000, 0x00050051, 0x00000006, 0x00000027, 0x00000024, 0x00000001,
        0x00070050, 0x00000017, 0x00000028, 0x00000026, 0x00000027, 0x00000025, 0x00000022,
        0x00050041, 0x00000029, 0x0000002a, 0x0000001d, 0x0000001e, 0x0003003e, 0x0000002a,
        0x00000028, 0x000100fd, 0x00010038,
    ];
    pub(crate) const ENCODE_FRAG: &[u32] = &[
        0x07230203, 0x00010600, 0x000d000b, 0x00000039, 0x00000000, 0x00020011, 0x00000001,
        0x0006000b, 0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e,
        0x00000000, 0x00000001, 0x0009000f, 0x00000004, 0x00000004, 0x6e69616d, 0x00000000,
        0x0000000d, 0x00000010, 0x00000023, 0x0000002b, 0x00030010, 0x00000004, 0x00000007,
        0x00040047, 0x0000000d, 0x00000021, 0x00000000, 0x00040047, 0x0000000d, 0x00000022,
        0x00000000, 0x00040047, 0x00000010, 0x0000000b, 0x0000000f, 0x00040047, 0x00000023,
        0x0000001e, 0x00000000, 0x00030047, 0x00000029, 0x00000002, 0x00050048, 0x00000029,
        0x00000000, 0x00000023, 0x00000000, 0x00050048, 0x00000029, 0x00000001, 0x00000023,
        0x00000010, 0x00050048, 0x00000029, 0x00000002, 0x00000023, 0x00000020, 0x00020013,
        0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00030016, 0x00000006, 0x00000020,
        0x00040017, 0x00000007, 0x00000006, 0x00000004, 0x00090019, 0x0000000a, 0x00000006,
        0x00000001, 0x00000000, 0x00000000, 0x00000000, 0x00000001, 0x00000000, 0x0003001b,
        0x0000000b, 0x0000000a, 0x00040020, 0x0000000c, 0x00000000, 0x0000000b, 0x0004003b,
        0x0000000c, 0x0000000d, 0x00000000, 0x00040020, 0x0000000f, 0x00000001, 0x00000007,
        0x0004003b, 0x0000000f, 0x00000010, 0x00000001, 0x00040017, 0x00000011, 0x00000006,
        0x00000002, 0x00040015, 0x00000014, 0x00000020, 0x00000001, 0x00040017, 0x00000015,
        0x00000014, 0x00000002, 0x0004002b, 0x00000014, 0x00000017, 0x00000000, 0x0004002b,
        0x00000006, 0x0000001b, 0x00000000, 0x0007002c, 0x00000007, 0x0000001c, 0x0000001b,
        0x0000001b, 0x0000001b, 0x0000001b, 0x00020014, 0x0000001e, 0x00040017, 0x0000001f,
        0x0000001e, 0x00000004, 0x00040020, 0x00000022, 0x00000003, 0x00000007, 0x0004003b,
        0x00000022, 0x00000023, 0x00000003, 0x0004002b, 0x00000006, 0x00000025, 0x3f800000,
        0x0005001e, 0x00000029, 0x00000007, 0x00000007, 0x00000007, 0x00040020, 0x0000002a,
        0x00000009, 0x00000029, 0x0004003b, 0x0000002a, 0x0000002b, 0x00000009, 0x0004002b,
        0x00000014, 0x0000002c, 0x00000002, 0x00040015, 0x0000002d, 0x00000020, 0x00000000,
        0x0004002b, 0x0000002d, 0x0000002e, 0x00000000, 0x00040020, 0x0000002f, 0x00000009,
        0x00000006, 0x0004002b, 0x0000002d, 0x00000035, 0x00000003, 0x00040020, 0x00000036,
        0x00000003, 0x00000006, 0x0007002c, 0x00000007, 0x00000038, 0x00000025, 0x00000025,
        0x00000025, 0x00000025, 0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003,
        0x000200f8, 0x00000005, 0x0004003d, 0x0000000b, 0x0000000e, 0x0000000d, 0x0004003d,
        0x00000007, 0x00000012, 0x00000010, 0x0007004f, 0x00000011, 0x00000013, 0x00000012,
        0x00000012, 0x00000000, 0x00000001, 0x0004006e, 0x00000015, 0x00000016, 0x00000013,
        0x00040064, 0x0000000a, 0x00000018, 0x0000000e, 0x0007005f, 0x00000007, 0x00000019,
        0x00000018, 0x00000016, 0x00000002, 0x00000017, 0x0004009c, 0x0000001f, 0x00000020,
        0x00000019, 0x000600a9, 0x00000007, 0x00000021, 0x00000020, 0x0000001c, 0x00000019,
        0x0008000c, 0x00000007, 0x00000028, 0x00000001, 0x0000002b, 0x00000021, 0x0000001c,
        0x00000038, 0x0003003e, 0x00000023, 0x00000028, 0x00060041, 0x0000002f, 0x00000030,
        0x0000002b, 0x0000002c, 0x0000002e, 0x0004003d, 0x00000006, 0x00000031, 0x00000030,
        0x000500b7, 0x0000001e, 0x00000032, 0x00000031, 0x0000001b, 0x000300f7, 0x00000034,
        0x00000000, 0x000400fa, 0x00000032, 0x00000033, 0x00000034, 0x000200f8, 0x00000033,
        0x00050041, 0x00000036, 0x00000037, 0x00000023, 0x00000035, 0x0003003e, 0x00000037,
        0x00000025, 0x000200f9, 0x00000034, 0x000200f8, 0x00000034, 0x000100fd, 0x00010038,
    ];
    pub(crate) const HEAVY_COMP: &[u32] = &[
        0x07230203, 0x00010600, 0x000d000b, 0x00000040, 0x00000000, 0x00020011, 0x00000001,
        0x0006000b, 0x00000001, 0x4c534c47, 0x6474732e, 0x3035342e, 0x00000000, 0x0003000e,
        0x00000000, 0x00000001, 0x0008000f, 0x00000005, 0x00000004, 0x6e69616d, 0x00000000,
        0x0000000b, 0x00000013, 0x00000035, 0x00060010, 0x00000004, 0x00000011, 0x00000040,
        0x00000001, 0x00000001, 0x00040047, 0x0000000b, 0x0000000b, 0x0000001c, 0x00030047,
        0x00000011, 0x00000002, 0x00050048, 0x00000011, 0x00000000, 0x00000023, 0x00000000,
        0x00040047, 0x00000032, 0x00000006, 0x00000004, 0x00030047, 0x00000033, 0x00000002,
        0x00050048, 0x00000033, 0x00000000, 0x00000023, 0x00000000, 0x00040047, 0x00000035,
        0x00000021, 0x00000000, 0x00040047, 0x00000035, 0x00000022, 0x00000000, 0x00020013,
        0x00000002, 0x00030021, 0x00000003, 0x00000002, 0x00040015, 0x00000006, 0x00000020,
        0x00000000, 0x00040017, 0x00000009, 0x00000006, 0x00000003, 0x00040020, 0x0000000a,
        0x00000001, 0x00000009, 0x0004003b, 0x0000000a, 0x0000000b, 0x00000001, 0x0004002b,
        0x00000006, 0x0000000c, 0x00000000, 0x00040020, 0x0000000d, 0x00000001, 0x00000006,
        0x0003001e, 0x00000011, 0x00000006, 0x00040020, 0x00000012, 0x00000009, 0x00000011,
        0x0004003b, 0x00000012, 0x00000013, 0x00000009, 0x00040015, 0x00000014, 0x00000020,
        0x00000001, 0x0004002b, 0x00000014, 0x00000015, 0x00000000, 0x00040020, 0x00000016,
        0x00000009, 0x00000006, 0x0004002b, 0x00000006, 0x00000019, 0x00200000, 0x00020014,
        0x00000023, 0x0004002b, 0x00000006, 0x00000026, 0x0019660d, 0x0004002b, 0x00000006,
        0x00000028, 0x3c6ef35f, 0x0004002b, 0x00000014, 0x0000002b, 0x0000000d, 0x0004002b,
        0x00000014, 0x00000030, 0x00000001, 0x0003001d, 0x00000032, 0x00000006, 0x0003001e,
        0x00000033, 0x00000032, 0x00040020, 0x00000034, 0x0000000c, 0x00000033, 0x0004003b,
        0x00000034, 0x00000035, 0x0000000c, 0x00040020, 0x00000039, 0x0000000c, 0x00000006,
        0x00050036, 0x00000002, 0x00000004, 0x00000000, 0x00000003, 0x000200f8, 0x00000005,
        0x00050041, 0x0000000d, 0x0000000e, 0x0000000b, 0x0000000c, 0x0004003d, 0x00000006,
        0x0000000f, 0x0000000e, 0x00050041, 0x00000016, 0x00000017, 0x00000013, 0x00000015,
        0x0004003d, 0x00000006, 0x00000018, 0x00000017, 0x0007000c, 0x00000006, 0x0000001a,
        0x00000001, 0x00000026, 0x00000018, 0x00000019, 0x000200f9, 0x0000001c, 0x000200f8,
        0x0000001c, 0x000700f5, 0x00000006, 0x0000003f, 0x0000000f, 0x00000005, 0x0000002e,
        0x0000001d, 0x000700f5, 0x00000006, 0x0000003e, 0x0000000c, 0x00000005, 0x00000031,
        0x0000001d, 0x000500b0, 0x00000023, 0x00000024, 0x0000003e, 0x0000001a, 0x000400f6,
        0x0000001e, 0x0000001d, 0x00000000, 0x000400fa, 0x00000024, 0x0000001d, 0x0000001e,
        0x000200f8, 0x0000001d, 0x00050084, 0x00000006, 0x00000027, 0x0000003f, 0x00000026,
        0x00050080, 0x00000006, 0x00000029, 0x00000027, 0x00000028, 0x000500c2, 0x00000006,
        0x0000002c, 0x00000029, 0x0000002b, 0x000500c6, 0x00000006, 0x0000002e, 0x00000029,
        0x0000002c, 0x00050080, 0x00000006, 0x00000031, 0x0000003e, 0x00000030, 0x000200f9,
        0x0000001c, 0x000200f8, 0x0000001e, 0x00060041, 0x00000039, 0x0000003a, 0x00000035,
        0x00000015, 0x0000000f, 0x0003003e, 0x0000003a, 0x0000003f, 0x000100fd, 0x00010038,
    ];
}
