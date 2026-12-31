// SPDX-License-Identifier: GPL-3.0-or-later
//! Opens the render device of each generation (m3-plan 4.2, ADR-021): the start-up's, and the
//! next one at every device-loss rebuild. Every generation is opened alike: on the same render
//! node, counted in the same census, with the same validation, whose messages go to one sink
//! shared by all of them, so that the exit checks and the tests' validation gates see the
//! messages of the earlier generations too.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use koke_gpu::{
    CapabilityTable, CheckOutcome, DeviceEpoch, DeviceOptions, Diagnostics, DrmNodeId, GpuDevice,
    OpenError,
};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use koke_time::Clock;

use super::cli::LaunchConfig;
use super::clock::MonotonicClock;
use super::entry::{LaunchError, LaunchErrorKind};
use super::recovery::{RecoveryError, RenderDeviceFactory};
use crate::vk_smithay::{
    ModifierPolicy, VkRenderer, VkSmithayError, client_check_verdict, client_format_candidates,
    settled_by_session,
};

/// How many submissions the renderer keeps in flight at most; past it one is refused
/// (`GpuError::Busy`). An output of the desktop has one, a mirror two (the image it composes and
/// its frame: ADR-041), and a captured window its own: this is room for three outputs with two
/// mirrors and a captured window. The slots are made as they are needed.
const MAX_IN_FLIGHT: u32 = 8;

/// The time each GPU wait of the start-up check of the client formats has (ADR-029 decision
/// 30, J-2859): the check takes about 0.1 s on an idle A770 and stays well under this with
/// the GPU tests' load beside it (measured: FX0, J-2860); a pair whose check does not finish
/// in it is not advertised, and the start goes on.
const CLIENT_FORMAT_CHECK_DEADLINE: Duration = Duration::from_secs(1);

/// A fault the tests arm in the start-up check of the next generation a factory of this
/// thread opens (m5b-plan 4.10, E2): consumed by that opening.
#[cfg(all(test, feature = "gpu-tests"))]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CheckFault {
    /// The device is lost at the check's first submission (the RGB pairs' round trips).
    LoseAtFirstSubmission,
    /// The device is lost at a YCbCr pair's import, after its first plane view.
    LoseAtYcbcrImport,
    /// The check refuses every YCbCr pair (`Unsupported`), as a device whose YCbCr path
    /// broke would.
    RefuseYcbcr,
}

#[cfg(all(test, feature = "gpu-tests"))]
thread_local! {
    static NEXT_CHECK_FAULT: std::cell::Cell<Option<CheckFault>> =
        const { std::cell::Cell::new(None) };
}

/// Arms `fault` in the start-up check of the next generation a factory of this thread opens.
#[cfg(all(test, feature = "gpu-tests"))]
pub(crate) fn fault_next_check(fault: CheckFault) {
    NEXT_CHECK_FAULT.with(|next| next.set(Some(fault)));
}

/// Arms the injected loss of the armed fault on `gpu`, before its check; the fault the check
/// itself must carry out, if any.
#[cfg(all(test, feature = "gpu-tests"))]
fn arm_check_fault(gpu: &GpuDevice) -> Option<CheckFault> {
    use koke_gpu::testing::{LossStage, inject_loss_at, inject_loss_at_submission};
    let fault = NEXT_CHECK_FAULT.with(std::cell::Cell::take)?;
    match fault {
        CheckFault::LoseAtFirstSubmission => inject_loss_at_submission(gpu, 1),
        CheckFault::LoseAtYcbcrImport => inject_loss_at(gpu, LossStage::ImportPlaneView(0)),
        CheckFault::RefuseYcbcr => return Some(fault),
    }
    None
}

/// `table` with every YCbCr pair refused.
#[cfg(all(test, feature = "gpu-tests"))]
fn refuse_ycbcr(table: &CapabilityTable) -> CapabilityTable {
    CapabilityTable::new(
        table
            .entries()
            .iter()
            .map(|&(format, outcome)| {
                let ycbcr = matches!(
                    crate::vk_smithay::formats::fourcc_from_gpu(format.fourcc),
                    Some(smithay::backend::allocator::Fourcc::Nv12)
                        | Some(smithay::backend::allocator::Fourcc::P010)
                );
                (
                    format,
                    if ycbcr {
                        CheckOutcome::Unsupported
                    } else {
                        outcome
                    },
                )
            })
            .collect(),
    )
}

/// `table` as a check that had no time leaves it: nothing it passed was done in time. Some of it
/// may have been, all the same, when the thread was put off between a submission and its wait.
#[cfg(all(test, feature = "gpu-tests"))]
fn none_in_time(table: &CapabilityTable) -> CapabilityTable {
    let late = |outcome| match outcome {
        CheckOutcome::Supported => CheckOutcome::Timeout,
        failed => failed,
    };
    CapabilityTable::new(
        (table.entries().iter())
            .map(|&(format, outcome)| (format, late(outcome)))
            .collect(),
    )
}

/// Why a render device could not be opened.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RenderDeviceError {
    #[error(transparent)]
    Open(#[from] OpenError),
    #[error(transparent)]
    Renderer(#[from] VkSmithayError),
}

/// Opens the Vulkan renderer of each generation on one render node.
pub(crate) struct VkRenderDeviceFactory {
    node: DrmNodeId,
    pub(super) display_node: Option<DrmNodeId>,
    census: Census,
    validation: koke_gpu::Validation,
    modifiers: ModifierPolicy,
    gpu_delay: Option<Duration>,
    diagnostics: Arc<Diagnostics>,
    check_deadline: Duration,
    /// The first generation's check, settled once: what the dmabuf global was made from.
    session: Option<CapabilityTable>,
}

impl VkRenderDeviceFactory {
    /// The factory of the renderers on `node`, counted in `census`, as `cfg` asks
    /// (`--validation`, `--modifiers`, `--debug-gpu-delay`).
    pub(crate) fn new(node: DrmNodeId, census: &Census, cfg: &LaunchConfig) -> Self {
        Self {
            node,
            display_node: None,
            census: census.clone(),
            validation: cfg.validation.device_validation(),
            modifiers: cfg.modifiers,
            gpu_delay: cfg.debug.gpu_delay,
            diagnostics: Arc::new(Diagnostics::default()),
            check_deadline: CLIENT_FORMAT_CHECK_DEADLINE,
            session: None,
        }
    }

    /// Gives the GPU work of the next generations' start-up checks `deadline`; none finishes in
    /// a deadline of zero, however long the thread takes to look ([`none_in_time`]).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn set_check_deadline(&mut self, deadline: Duration) {
        self.check_deadline = deadline;
    }

    /// The renderer of the session's start: the first generation.
    pub(crate) fn open_first(&mut self) -> Result<VkRenderer, LaunchError> {
        self.open(DeviceEpoch::FIRST, GpuPoint::ZERO)
            .map_err(|e| match e {
                RenderDeviceError::Open(e) => LaunchErrorKind::Gpu(e),
                RenderDeviceError::Renderer(e) => LaunchErrorKind::Renderer(e),
            })
            .map_err(LaunchError::from)
    }

    /// The renderer of generation `epoch`, whose timeline starts at `timeline_from`.
    pub(crate) fn open(
        &mut self,
        epoch: DeviceEpoch,
        timeline_from: GpuPoint,
    ) -> Result<VkRenderer, RenderDeviceError> {
        let gpu = GpuDevice::open_with_diagnostics(
            DeviceOptions {
                node: self.node,
                census: self.census.clone(),
                validation: self.validation,
                max_in_flight: NonZeroU32::new(MAX_IN_FLIGHT).expect("not zero"),
                epoch,
                timeline_from,
            },
            Arc::clone(&self.diagnostics),
        )?;
        let clock = MonotonicClock;
        let started = clock.now();
        let mut render = koke_render::Renderer::new(&gpu).map_err(VkSmithayError::from)?;
        // Every pipeline, the color paths' among them, is made with the renderer: the first
        // frame of a color path creates none (m5b-plan E3, 6.4).
        tracing::info!(
            rebuild = epoch != DeviceEpoch::FIRST,
            elapsed = ?clock.now().saturating_duration_since(started),
            "the renderer's pipelines were created"
        );
        #[cfg(all(test, feature = "gpu-tests"))]
        let fault = arm_check_fault(&gpu);
        let checked = check_client_formats(&gpu, &mut render, self.modifiers, self.check_deadline);
        #[cfg(all(test, feature = "gpu-tests"))]
        let checked = match fault {
            Some(CheckFault::RefuseYcbcr) => refuse_ycbcr(&checked),
            _ if self.check_deadline.is_zero() => none_in_time(&checked),
            _ => checked,
        };
        let client = match &self.session {
            Some(session) => settled_by_session(&checked, session),
            None => checked,
        };
        tell_left_out(&client)?;
        self.session.get_or_insert_with(|| client.clone());
        let mut vk = VkRenderer::with_client_formats(render, self.modifiers, client);
        if self.display_node.is_some() && self.display_node != gpu.info().primary_node {
            vk.use_peer_scanout();
        }
        if let Some(delay) = self.gpu_delay {
            vk.set_gpu_delay(delay)?;
        }
        Ok(vk)
    }
}

/// The start-up check of the client formats of `gpu` that `policy` would advertise
/// (ADR-029 decision 30): koke-gpu's import and RGB round trip, then `render`'s draws of the
/// YCbCr pairs against its reference (each stage's GPU waits have `deadline`).
fn check_client_formats(
    gpu: &GpuDevice,
    render: &mut koke_render::Renderer,
    policy: ModifierPolicy,
    deadline: Duration,
) -> CapabilityTable {
    let candidates = client_format_candidates(gpu.formats(), policy);
    let clock = MonotonicClock;
    let started = clock.now();
    let imported = gpu.check_client_formats(&candidates, deadline);
    let table = render.check_ycbcr_formats(&imported, deadline);
    let elapsed = clock.now().saturating_duration_since(started);
    tracing::info!(
        pairs = table.entries().len(),
        ?elapsed,
        "the client formats were checked"
    );
    table
}

/// The start-up check of the client formats of `gpu` as a started kokeWM runs it (with its
/// deadline), for the GPU tests' renderers that sample what it supports.
#[cfg(all(test, feature = "gpu-tests"))]
pub(crate) fn startup_client_check(
    gpu: &GpuDevice,
    render: &mut koke_render::Renderer,
    policy: ModifierPolicy,
) -> CapabilityTable {
    check_client_formats(gpu, render, policy, CLIENT_FORMAT_CHECK_DEADLINE)
}

/// Tells each pair `table` leaves out once: at WARN the unchecked ones, whose check did not
/// finish (J-2859: kokectl's `output status` lists them), at INFO the others; running out of
/// memory or a device loss fails the opening (ADR-029 decision 30).
fn tell_left_out(table: &CapabilityTable) -> Result<(), VkSmithayError> {
    for (format, outcome) in client_check_verdict(table)? {
        if outcome == CheckOutcome::Timeout {
            tracing::warn!(
                fourcc = ?format.fourcc,
                modifier = ?format.modifier,
                "a client format is not advertised: its start-up check did not finish in \
                 time (unchecked)"
            );
        } else {
            tracing::info!(
                fourcc = ?format.fourcc,
                modifier = ?format.modifier,
                ?outcome,
                "a client format is not advertised: its start-up check did not pass"
            );
        }
    }
    Ok(())
}

impl RenderDeviceFactory for VkRenderDeviceFactory {
    type Renderer = VkRenderer;

    fn create(
        &mut self,
        epoch: DeviceEpoch,
        timeline_from: GpuPoint,
    ) -> Result<VkRenderer, RecoveryError> {
        self.open(epoch, timeline_from)
            .map_err(|e| RecoveryError::Create(Box::new(e)))
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::ffi::OsString;
    use std::time::Duration;

    use koke_gpu::testing::GpuTestEnv;
    use koke_gpu::{CheckOutcome, DeviceEpoch, census_keys};
    use koke_resource::census::Census;
    use koke_resource::retire::GpuPoint;
    use smithay::backend::allocator::{Format, Fourcc, Modifier};

    use crate::vk_smithay::formats;

    use super::VkRenderDeviceFactory;
    use crate::app::cli::LaunchConfig;
    use crate::app::recovery::RenderDeviceFactory;
    use crate::testkit::validation_gate::ValidationGate;

    /// Every generation is opened on the node, at its epoch and timeline, counted in the
    /// census, and its validation messages go to the first generation's sink.
    #[test]
    fn generations_open_on_one_node_and_share_one_diagnostics_sink() {
        let env = GpuTestEnv::new("generations_open_on_one_node_and_share_one_diagnostics_sink");
        let cfg = LaunchConfig::parse(
            ["kokewm", "--backend", "nested", "--validation", "fatal"].map(OsString::from),
        )
        .expect("a valid command line");
        let census = Census::default();
        let node = env.device().info().render_node;
        let mut factory = VkRenderDeviceFactory::new(node, &census, &cfg);
        let first = factory.open_first().expect("the first generation");
        let gate = ValidationGate::new(first.gpu());
        let from = GpuPoint::ZERO.next().next();

        let next = factory
            .create(first.gpu().epoch().next(), from)
            .expect("the next generation");

        assert_eq!(next.gpu().epoch(), DeviceEpoch::FIRST.next());
        // The timeline starts at `from`; the start-up check of the client formats then
        // submits on it.
        assert!(next.gpu().last_submitted() > from);
        assert!(next.gpu().completed().expect("not lost") >= from);
        assert_eq!(next.gpu().info().render_node, node);
        assert_eq!(census.snapshot().count(census_keys::DEVICES), 2);
        assert!(
            std::sync::Arc::ptr_eq(&next.gpu().diagnostics(), &first.gpu().diagnostics()),
            "one sink"
        );
        drop((first, next, factory));
        drop(gate);
        env.finish();
    }

    /// m5b-plan E3 (6.4): each generation tells how long its renderer's pipelines took to
    /// create, the color pipelines among them (all are made with the renderer, so the first
    /// frame of a color path creates none): the start's, and a rebuild's as such.
    #[test]
    fn each_generation_tells_how_long_its_pipelines_took() {
        use crate::testkit::log_capture::capture;

        let env = GpuTestEnv::new("each_generation_tells_how_long_its_pipelines_took");
        let cfg = LaunchConfig::parse(
            ["kokewm", "--backend", "nested", "--validation", "fatal"].map(OsString::from),
        )
        .expect("a valid command line");
        let census = Census::default();
        let mut factory =
            VkRenderDeviceFactory::new(env.device().info().render_node, &census, &cfg);
        let (first, log) = capture(|| factory.open_first().expect("the first generation"));
        let gate = ValidationGate::new(first.gpu());
        let (next, next_log) = capture(|| {
            factory
                .create(first.gpu().epoch().next(), GpuPoint::ZERO.next().next())
                .expect("the next generation")
        });
        for (log, rebuild) in [(&log, "false"), (&next_log, "true")] {
            let lines = log.lines("the renderer's pipelines were created");
            assert_eq!(lines.len(), 1, "{log:?}");
            assert_eq!(lines[0].field("rebuild"), Some(rebuild), "{lines:?}");
            assert!(lines[0].field("elapsed").is_some(), "{lines:?}");
        }
        drop((first, next, factory));
        drop(gate);
        env.finish();
    }

    /// The launch configuration of these tests: nested, fatal validation, every modifier.
    fn every_modifier() -> LaunchConfig {
        LaunchConfig::parse(
            [
                "kokewm",
                "--backend",
                "nested",
                "--validation",
                "fatal",
                "--modifiers",
                "all",
            ]
            .map(OsString::from),
        )
        .expect("a valid command line")
    }

    /// The checked RGB formats (10-bit and half-float) a renderer samples.
    fn checked_rgb_sampled(vk: &crate::vk_smithay::VkRenderer) -> Vec<Format> {
        vk.dmabuf_formats()
            .into_iter()
            .filter(|f| {
                matches!(
                    f.code,
                    Fourcc::Argb2101010
                        | Fourcc::Xrgb2101010
                        | Fourcc::Abgr2101010
                        | Fourcc::Xbgr2101010
                        | Fourcc::Abgr16161616f
                        | Fourcc::Xbgr16161616f
                )
            })
            .collect()
    }

    /// J-2859 (revises J-2559): a start-up check whose GPU work does not finish in its
    /// deadline (one of zero) does not fail the start: the generation opens, samples the
    /// 8-bit pairs, and none of the pairs whose check did not finish, which its table keeps as
    /// `Timeout`.
    #[test]
    fn a_check_that_does_not_finish_starts_without_its_formats() {
        let env = GpuTestEnv::new("a_check_that_does_not_finish_starts_without_its_formats");
        let census = Census::default();
        let mut factory =
            VkRenderDeviceFactory::new(env.device().info().render_node, &census, &every_modifier());
        factory.set_check_deadline(Duration::ZERO);
        let first = factory
            .open_first()
            .expect("a check that does not finish is no start failure");
        let gate = ValidationGate::new(first.gpu());
        let sampled = first.dmabuf_formats();
        assert!(sampled.contains(&Format {
            code: Fourcc::Argb8888,
            modifier: Modifier::Linear
        }));
        assert_eq!(
            checked_rgb_sampled(&first),
            [],
            "unchecked pairs are not advertised"
        );
        let outcome = first.client_formats().outcome(
            formats::fourcc_to_gpu(Fourcc::Xrgb2101010),
            formats::modifier_to_gpu(Modifier::Linear),
        );
        assert_eq!(outcome, Some(CheckOutcome::Timeout));
        let xr30 = Format {
            code: Fourcc::Xrgb2101010,
            modifier: Modifier::Linear,
        };
        assert!(
            first.unchecked_client_formats().contains(&xr30),
            "output status lists it"
        );
        drop((first, factory));
        drop(gate);
        env.finish();
    }

    /// J-2859, ADR-029 decision 38: a rebuild whose check does not finish keeps the
    /// session's table (the earlier generation's outcomes), so the rebuilt renderer keeps the
    /// formats; a session that started with pairs unchecked keeps them unchecked after a
    /// rebuild whose check passes them (its dmabuf global was made without them).
    #[test]
    fn a_rebuild_keeps_the_sessions_formats_whatever_its_check_finishes() {
        let env =
            GpuTestEnv::new("a_rebuild_keeps_the_sessions_formats_whatever_its_check_finishes");
        let census = Census::default();
        let node = env.device().info().render_node;
        let cfg = every_modifier();

        let mut checked = VkRenderDeviceFactory::new(node, &census, &cfg);
        let first = checked.open_first().expect("the first generation");
        let gate = ValidationGate::new(first.gpu());
        assert!(!checked_rgb_sampled(&first).is_empty());
        checked.set_check_deadline(Duration::ZERO);
        let busy = checked
            .create(first.gpu().epoch().next(), GpuPoint::ZERO.next())
            .expect("a busy GPU does not fail the rebuild");
        assert!(
            busy.formats().same_as(first.formats()),
            "the formats are kept: {:?} then {:?}",
            first.client_formats().entries(),
            busy.client_formats().entries()
        );

        let mut unchecked = VkRenderDeviceFactory::new(node, &census, &cfg);
        unchecked.set_check_deadline(Duration::ZERO);
        let late = unchecked.open_first().expect("the first generation");
        unchecked.set_check_deadline(super::CLIENT_FORMAT_CHECK_DEADLINE);
        let rebuilt = unchecked
            .create(late.gpu().epoch().next(), GpuPoint::ZERO.next())
            .expect("the next generation");
        assert_eq!(checked_rgb_sampled(&rebuilt), []);
        assert!(
            rebuilt.formats().same_as(late.formats()),
            "the formats are kept"
        );
        drop((first, busy, checked, late, rebuilt, unchecked));
        drop(gate);
        env.finish();
    }

    /// How many frames of about 40 ms load the GPU: [`super::CLIENT_FORMAT_CHECK_DEADLINE`] was
    /// measured beside these (J-2860).
    const LOAD_FRAMES: u32 = 4;

    /// [`LOAD_FRAMES`] frames of `renderer` that keep its device busy: each holds the GPU for the
    /// delay pass's largest delay (about 40 ms on the A770), as a session of the GPU tests with
    /// `--debug-gpu-delay 40` does.
    fn busy_frames(
        renderer: &mut koke_render::Renderer,
        scene: &mut koke_render::SceneBuffer,
        capture: &koke_render::CaptureImage,
    ) -> Vec<koke_render::Encoded> {
        let plan = koke_color::OutputColor::Sdr.encode_plan();
        let mut backdrops = koke_render::Backdrops::new();
        (0..LOAD_FRAMES)
            .map(|_| {
                let mut frame = renderer.offscreen_frame(scene, &mut backdrops);
                frame
                    .delay(koke_render::FrameRecorder::MAX_DELAY_ITERATIONS)
                    .expect("the largest delay");
                frame
                    .finish_with(
                        koke_render::EncodeDamage::Full,
                        &plan,
                        &[koke_render::EncodeTarget {
                            dest: koke_render::EncodeDest::Image(capture),
                            damage: koke_render::EncodeDamage::Full,
                            color: plan,
                            cursor: None,
                            readback: None,
                        }],
                    )
                    .expect("a busy frame")
            })
            .collect()
    }

    /// J-2860: the real check, its deadline as kokeWM's start has it, while another device's
    /// frames keep the GPU busy (four frames of about 40 ms in flight before each check),
    /// finishes every pair: none is unchecked, and the table is the one of a check on an idle
    /// GPU. Prints each check's time, the measurement behind the deadline.
    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "the check's time is wall time on the GPU; there is no Clock to inject"
    )]
    fn the_real_check_under_load_finishes_every_pair() {
        use std::num::NonZeroU32;
        use std::sync::Arc;
        use std::time::Instant;

        use koke_gpu::{DeviceOptions, Diagnostics, GpuDevice, Validation};

        use crate::vk_smithay::ModifierPolicy;

        let env = GpuTestEnv::new("the_real_check_under_load_finishes_every_pair");
        let deadline = super::CLIENT_FORMAT_CHECK_DEADLINE;
        let mut render = koke_render::Renderer::new(env.device()).expect("a renderer");
        let idle =
            super::check_client_formats(env.device(), &mut render, ModifierPolicy::CcsCc, deadline);
        assert!(
            idle.entries()
                .iter()
                .all(|(_, o)| *o != CheckOutcome::Timeout),
            "{:?}",
            idle.entries()
        );

        let load = GpuDevice::open_with_diagnostics(
            DeviceOptions {
                node: env.device().info().render_node,
                census: Census::default(),
                validation: Validation::Off,
                max_in_flight: NonZeroU32::new(LOAD_FRAMES).expect("not zero"),
                epoch: DeviceEpoch::FIRST,
                timeline_from: GpuPoint::ZERO,
            },
            Arc::new(Diagnostics::default()),
        )
        .expect("the load's device");
        let mut busy = koke_render::Renderer::new(&load).expect("the load's renderer");
        let size = koke_geom::Size::<i32, koke_geom::Framebuffer>::new(256, 256).expect("a size");
        let mut scene = busy.create_scene(size).expect("a scene");
        let capture = busy
            .create_capture_image(size, formats::fourcc_to_gpu(Fourcc::Abgr8888))
            .expect("a capture image");
        let mut times = Vec::new();
        for _ in 0..8 {
            let frames = busy_frames(&mut busy, &mut scene, &capture);
            let started = Instant::now();
            let loaded = super::check_client_formats(
                env.device(),
                &mut render,
                ModifierPolicy::CcsCc,
                deadline,
            );
            times.push(started.elapsed());
            assert!(
                loaded.same_capabilities(&idle),
                "under load: {:?}",
                loaded.entries()
            );
            for frame in frames {
                assert!(
                    frame
                        .fence
                        .wait_blocking(Duration::from_secs(5))
                        .expect("a wait"),
                    "a load frame finishes"
                );
            }
        }
        eprintln!("client format check under load: {times:?} (deadline {deadline:?} each wait)");
        drop((capture, scene, busy, load, render));
        env.finish();
    }

    /// D0, D3 and W4: a generation the factory opens samples the 10-bit client formats its
    /// start-up check supports (the dmabuf feedback), every modifier the policy allows, and
    /// the YUV candidates (NV12 and P010 of LINEAR, X_TILED and 4_TILED) once its check has
    /// drawn them (koke-render's `check_ycbcr_formats`); the next generation's check gives
    /// the same table (ADR-029 decision 38).
    #[test]
    fn generations_sample_the_checked_client_formats() {
        let env = GpuTestEnv::new("generations_sample_the_checked_client_formats");
        let cfg = LaunchConfig::parse(
            [
                "kokewm",
                "--backend",
                "nested",
                "--validation",
                "fatal",
                "--modifiers",
                "all",
            ]
            .map(OsString::from),
        )
        .expect("a valid command line");
        let census = Census::default();
        let mut factory =
            VkRenderDeviceFactory::new(env.device().info().render_node, &census, &cfg);
        let first = factory.open_first().expect("the first generation");
        let gate = ValidationGate::new(first.gpu());
        let sampled = first.dmabuf_formats();
        let tile4 = Modifier::from(0x0100_0000_0000_0009);
        for code in [
            Fourcc::Argb2101010,
            Fourcc::Xrgb2101010,
            Fourcc::Abgr2101010,
            Fourcc::Xbgr2101010,
        ] {
            let gpu_code = formats::fourcc_to_gpu(code);
            let render_mods: Vec<Modifier> = env
                .device()
                .formats()
                .render_modifiers(gpu_code)
                .iter()
                .map(|m| formats::modifier_from_gpu(m.modifier))
                .collect();
            let expected: Vec<Modifier> =
                if render_mods.contains(&Modifier::Linear) && render_mods.contains(&tile4) {
                    vec![Modifier::Linear, tile4]
                } else {
                    let mut mods = render_mods;
                    if !mods.contains(&Modifier::Linear)
                        && env
                            .device()
                            .formats()
                            .sample_modifiers(gpu_code)
                            .iter()
                            .any(|m| m.modifier == koke_gpu::Modifier::LINEAR)
                    {
                        mods.push(Modifier::Linear);
                    }
                    mods
                };
            assert!(!expected.is_empty(), "{code}: no expected modifiers");
            for modifier in expected {
                assert!(
                    sampled.contains(&Format { code, modifier }),
                    "{code} {modifier:?}: {:?}",
                    first.client_formats().entries()
                );
            }
        }
        let sampled_yuv: Vec<Format> = sampled
            .iter()
            .filter(|f| matches!(f.code, Fourcc::Nv12 | Fourcc::P010))
            .copied()
            .collect();
        let yuv_entries: Vec<_> = first
            .client_formats()
            .entries()
            .iter()
            .filter(|(f, _)| {
                matches!(
                    formats::fourcc_from_gpu(f.fourcc),
                    Some(Fourcc::Nv12 | Fourcc::P010)
                )
            })
            .collect();
        let expected_yuv: Vec<Format> = yuv_entries
            .iter()
            .filter(|(_, o)| *o == koke_gpu::CheckOutcome::Supported)
            .map(|(f, _)| Format {
                code: formats::fourcc_from_gpu(f.fourcc).expect("YUV"),
                modifier: formats::modifier_from_gpu(f.modifier),
            })
            .collect();
        assert_eq!(sampled_yuv, expected_yuv);
        assert!(
            sampled_yuv.contains(&Format {
                code: Fourcc::Nv12,
                modifier: Modifier::Linear,
            }) && sampled_yuv.contains(&Format {
                code: Fourcc::P010,
                modifier: Modifier::Linear,
            }),
            "{yuv_entries:?}"
        );

        let next = factory
            .create(first.gpu().epoch().next(), GpuPoint::ZERO.next())
            .expect("the next generation");
        assert!(
            next.client_formats()
                .same_capabilities(first.client_formats())
        );
        let set = |formats: smithay::backend::allocator::format::FormatSet| {
            formats
                .into_iter()
                .collect::<std::collections::HashSet<_>>()
        };
        assert_eq!(set(next.dmabuf_formats()), set(sampled));
        drop((first, next, factory));
        drop(gate);
        env.finish();
    }

    /// m5b-plan E2 (4.10's start-up check row): a loss in a generation's start-up check (at
    /// its first submission, at a YCbCr pair's import) fails its opening with the loss: the
    /// first generation's start (a renderer error of the loss, no device left), and a later
    /// one's create (`Create`, the device gone), which the next create without a fault opens
    /// with the session's formats.
    #[test]
    fn a_loss_in_the_check_fails_the_opening_with_the_loss() {
        use super::{CheckFault, fault_next_check};
        use crate::app::recovery::RecoveryError;

        let env = GpuTestEnv::new("a_loss_in_the_check_fails_the_opening_with_the_loss");
        let census = Census::default();
        let devices = || census.snapshot().count(census_keys::DEVICES);
        let mut factory =
            VkRenderDeviceFactory::new(env.device().info().render_node, &census, &every_modifier());
        for fault in [
            CheckFault::LoseAtFirstSubmission,
            CheckFault::LoseAtYcbcrImport,
        ] {
            fault_next_check(fault);
            let failed = factory.open_first().map(drop).expect_err("the start fails");
            assert!(
                format!("{failed:?}").contains("DeviceLost"),
                "{fault:?}: {failed:?}"
            );
            assert_eq!(devices(), 0, "{fault:?}");
        }
        let first = factory.open_first().expect("the first generation");
        let gate = ValidationGate::new(first.gpu());
        for fault in [
            CheckFault::LoseAtFirstSubmission,
            CheckFault::LoseAtYcbcrImport,
        ] {
            fault_next_check(fault);
            let failed = factory
                .create(first.gpu().epoch().next(), GpuPoint::ZERO.next())
                .map(drop);
            assert!(
                matches!(&failed, Err(RecoveryError::Create(e)) if format!("{e:?}").contains("DeviceLost")),
                "{fault:?}: {failed:?}"
            );
            assert_eq!(devices(), 1, "{fault:?}: the new device is gone");
        }
        let next = factory
            .create(first.gpu().epoch().next(), GpuPoint::ZERO.next())
            .expect("the next generation");
        assert!(next.formats().same_as(first.formats()));

        fault_next_check(CheckFault::RefuseYcbcr);
        let refused = factory
            .create(next.gpu().epoch().next(), GpuPoint::ZERO.next())
            .expect("a generation that refuses the YCbCr pairs");
        assert!(
            !refused.formats().same_as(first.formats()),
            "its formats differ"
        );
        drop((first, next, refused, factory));
        drop(gate);
        env.finish();
    }
}
