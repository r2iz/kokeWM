// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY mode on the real GPU with fakes of the display target (feature `gpu-tests`): the
//! heads' scanout chains (`FakeScanout`s on GBM buffers of the render node, each holding its
//! head's CRTC of the KMS device), the KMS device (`FakeKms`) and the seat (`FakeVt`) record
//! their calls in one journal and share one device state. The tests deliver the vblanks
//! and the seat's pauses and activations themselves. Most sessions drive one head (DP-2, in
//! a small mode); `heads` drives this machine's three. Run through `scripts/check-gpu.sh`.
//!
//! Every session runs with `--validation fatal` unless its test chooses otherwise, and the
//! [`ValidationGate`] that comes with its parts fails the test, once the device is gone, on
//! any validation message, whether the test ends with an exit or not (ADR-014 decision 9).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use calloop::EventLoop;
use calloop::channel::{Event as ChannelEvent, channel};
use calloop::signals::{Signal, Signals};
use koke_color::OutputColor;
use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_gpu::DrmNodeId;
use koke_gpu::testing::GpuSlot;
use koke_ipc::reply::Asks;
use koke_resource::census::{Census, CensusKey};
use koke_time::{Clock, MonoTime};
use koke_timing::FlipLimits;
use nix::sys::signal::raise;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
use smithay::backend::drm::{DrmError, DrmEventMetadata, DrmEventTime};
use smithay::backend::renderer::element::RenderElement;
use smithay::backend::session::Event as SessionEvent;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::rustix::io::Errno;
use tracing::Level;

use super::hdr::{
    FIRST_FRAME_RETRY, INJECTED_FIRST_FRAME, ROLLBACK_FAILED, SET_FORMAT_WAITS, STEP_FAILED,
    SWITCH_DONE,
};
use super::heads::{ChainMaker, HeadChains, PreparedChain, TtyHead};
use super::hotplug::{HeadScanner, HotplugParts};
use super::outputs::configuration::{ConfigurationKms as _, PrepareError, PreparedIds};
use super::outputs::{Drive, HeadFacts, HeadKms as _, KnownMonitors};
use super::{
    ChainBuilder, CheckParts, ReleasedOnDrop, TtyApp, TtyParts, check_scanout, open_renderer,
    refresh_interval,
};
use crate::app::census_keys::{
    DMABUF_ATTACHED_UNRELEASED, DMABUF_BUFFERS, DMABUF_NEVER_ATTACHED, DMABUF_RELEASED_IDLE,
};
use crate::app::cli::{LaunchConfig, ValidationMode};
use crate::app::clock::MonotonicClock;
use crate::app::control::{BackendControl, ConfigureMode, ControlError};
use crate::app::debug_scene::DebugScene;
use crate::app::entry::{LaunchError, LaunchErrorKind};
use crate::app::nested::{HostAllocator, host_allocator, host_allocator_on};
use crate::app::selfcheck::ExitStatus;
use crate::app::stop::{SessionSignals, Stop};
use crate::backend::tty::atomic_plan::EndState;
use crate::backend::tty::color::writer::CommitMode;
use crate::backend::tty::color::{
    Colorspace, ConnectorColor as _, ConnectorColorState, HdrStaticMetadata,
};
use crate::backend::tty::device_test::TestError;
use crate::backend::tty::output_choice::ConnectorFacts;
use crate::output::configure::{ColorOverrides, ConfigureError, DesiredColor, HeadId, Power};
use crate::output::drm::{
    DrawnFrame, Queued, ScanoutChain, ScanoutDepth, ScanoutError, ScanoutFormat,
};
use crate::output::hotplug::Settle;
use crate::output::vrr::{ModesetVrr, VrrTry};
use crate::output::{PlaneFlags, PresentRenderer};
use crate::testkit::client::{
    ClientSurface, ClientToplevel, FeedbackEvent, IdleEvent, ShmContents, TestClient,
};
use crate::testkit::fake_color_kms::{dp2, dp2_sink};
use crate::testkit::fake_scanout::{CommitFailure, DrawFailure, FakeScanout};
use crate::testkit::fake_sleep::FakeSleep;
use crate::testkit::fake_tty::{FakeCrtc, FakeKms, FakeVt, dp2_connector, mode_facts};
use crate::testkit::fake_udev::FakeUdev;
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::testkit::resume_cycles::{CYCLES, ResumeCycles};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};
use crate::testkit::validation_gate::ValidationGate;

mod arbitration;
mod baseline;
mod brightness;
mod capture_tone;
mod changes;
mod combinations;
mod correction;
mod counts;
mod cursor_cost;
mod device_lost;
mod driven_after_rollback;
mod frame_times;
mod hdr_changes;
mod hdr_window;
mod heads;
mod hotplug;
mod input;
mod kms_order;
mod leases;
mod lid;
mod logind_sleep;
mod mirror;
mod output_change;
mod output_management;
mod power;
mod ramps;
mod scanout;
mod scene_replaced;
mod seams;
mod split_cost;
mod starts;
mod state_tables;
mod timing;
mod virtual_monitors;
mod vrr;
mod vrr_pacing;
mod wake;

type TestApp = TtyApp<FakeScanout<HostAllocator>, FakeKms, FakeVt>;

const SDR: ConnectorColorState = ConnectorColorState::SDR;

/// HDR on DP-2 with its EDID's luminance.
fn hdr() -> ConnectorColorState {
    ConnectorColorState {
        colorspace: Colorspace::Bt2020Rgb,
        hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(1107.1, 972.2, 0.1064)),
        max_bpc: 10,
    }
}

/// The most loop iterations any wait may take.
const MAX_ITERATIONS: usize = 5_000;
/// The longest any wait may take.
const MAX_WAIT: Duration = Duration::from_secs(10);
/// How long one iteration waits for an event.
const DISPATCH: Duration = Duration::from_millis(2);
/// How many times the GPU is looked at, a millisecond apart, before a flip is delivered.
const GPU_LOOKS: usize = 5_000;
/// Limits no test reaches unless it waits for them.
const LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_secs(20),
    lost: Duration::from_secs(40),
};
/// The fake output's mode.
const MODE: (i32, i32) = (320, 240);
/// The vblank sequence number of the first flip a session delivers.
const FIRST_VBLANK: u32 = 1_000;
/// How many frames a test that waits for a `needs_sync` refusal draws at most (the GPU may
/// finish a frame before the presenter looks at its fence, which then queues it).
const NEEDS_SYNC_ATTEMPTS: usize = 10;
/// How many refusals each side of a pause makes: together more than the eight failures
/// in a row that end a session.
const REFUSALS: usize = 6;
/// How long a session's hotplug changes wait (short, so that the tests settle many).
const SETTLE: Settle = Settle {
    connect: Duration::from_millis(20),
    disconnect: Duration::from_millis(40),
};
/// How long a session keeps the global of a head that went.
const GLOBAL_LINGER: Duration = Duration::from_millis(200);

/// The TTY mode and its loop, on the fakes.
struct Session {
    event_loop: EventLoop<'static, TestApp>,
    app: TestApp,
    journal: TtyJournal,
    /// The hotplug events of the fake KMS device, which the loop delivers.
    udev: FakeUdev,
    vblank_seq: u32,
    started: MonoTime,
    /// Each iteration first flips a pending frame the GPU has finished, as a display
    /// would; off for a test that delivers its vblanks itself ([`Session::flip`]).
    auto_flip: bool,
    /// Declared last, so that it checks once the app has dropped the device. A test that
    /// takes the session apart leaves it in the session (`..`), so it takes a variable apart
    /// (which drops the gate at its end), not a temporary (which drops it at once).
    _validation: ValidationGate,
}

/// How long ago `t` was.
fn since(t: MonoTime) -> Duration {
    MonotonicClock.now().saturating_duration_since(t)
}

/// The command line of a TTY session with `args`, with `--validation fatal` unless `args`
/// choose the validation.
fn config(args: &[&str]) -> LaunchConfig {
    let validation: &[&str] = if args.contains(&"--validation") {
        &[]
    } else {
        &["--validation", "fatal"]
    };
    let args = ["kokewm", "--backend", "tty", "--exit-after", "60s"]
        .iter()
        .chain(validation)
        .chain(args)
        .map(OsString::from);
    LaunchConfig::parse(args).expect("a valid command line")
}

/// The head of most sessions: DP-2 (its EDID's HDR block) in one mode of `mode` at 60 Hz.
fn test_head(mode: (i32, i32)) -> HeadFacts {
    test_head_at(mode, 60_000)
}

/// [`test_head`] at `refresh_mhz`.
fn test_head_at(mode: (i32, i32), refresh_mhz: u32) -> HeadFacts {
    let side = |v: i32| u16::try_from(v).expect("a mode side");
    let connector = ConnectorFacts {
        modes: vec![mode_facts(side(mode.0), side(mode.1), refresh_mhz, true)],
        size_mm: (0, 0),
        non_desktop: false,
        ..dp2_connector()
    };
    let mut facts = HeadFacts::read(connector, None);
    facts.sink = Some(dp2_sink());
    facts
}

/// What the fake chains' renderer draws: XRGB8888, XRGB2101010 and (when needed as a
/// fallback) ARGB2101010, preferring LINEAR when the device renders into it.
fn scanout_formats_for(
    gpu: &koke_gpu::GpuDevice,
) -> smithay::backend::allocator::format::FormatSet {
    [Fourcc::Xrgb8888, Fourcc::Xrgb2101010, Fourcc::Argb2101010]
        .into_iter()
        .flat_map(|code| {
            let gpu_code = crate::vk_smithay::formats::fourcc_to_gpu(code);
            let mods = gpu.formats().render_modifiers(gpu_code);
            if mods.is_empty() {
                None
            } else {
                Some(Format {
                    code,
                    modifier: Modifier::from(koke_gpu::testing::render_modifier(gpu, gpu_code).0),
                })
            }
        })
        .collect()
}

/// The chain of the TTY mode on a `FakeKms`.
type FakeChain = FakeScanout<HostAllocator>;

/// The chains of the heads of a `FakeKms`: a `FakeScanout` of GBM buffers of a render node
/// (XRGB8888, and XRGB2101010/ARGB2101010 for HDR) holding the head's CRTC, recording in
/// `journal` and sharing `device`. A configuration prepares and TESTs on the fake device of
/// those formats ([`ConfigurationKms`] of `FakeKms`), whose prepared buffer the chain
/// starts with in name only (`FakeKms::first_buffers`): its buffers are its own.
struct FakeChains {
    /// The node, not the device: the chains outlive a device rebuild.
    node: DrmNodeId,
    formats: FormatSet,
    journal: TtyJournal,
    device: DeviceState,
}

impl FakeChains {
    /// The chain on `crtc` in `drive`'s mode.
    fn on_crtc(
        node: DrmNodeId,
        formats: FormatSet,
        journal: &TtyJournal,
        device: &DeviceState,
        crtc: FakeCrtc,
        drive: &Drive,
    ) -> Result<FakeChain, ScanoutError> {
        let allocator =
            host_allocator_on(node).map_err(|e| ScanoutError::Kms(e.to_string().into()))?;
        // Vulkan may render XR30 even when GBM cannot allocate it. Only
        // narrow the fake chain's storage choices, not the client formats.
        let gbm = allocator.0.as_ref();
        let usage = smithay::backend::allocator::gbm::GbmBufferFlags::RENDERING;
        let prefer_alpha = !gbm.is_format_supported(Fourcc::Xrgb2101010, usage)
            && gbm.is_format_supported(Fourcc::Argb2101010, usage)
            && formats.iter().any(|f| f.code == Fourcc::Argb2101010);
        let formats = formats
            .iter()
            .copied()
            .filter(|f| !prefer_alpha || f.code != Fourcc::Xrgb2101010)
            .collect();
        let size = drive.mode.size;
        Ok(FakeScanout::on_crtc(
            crtc,
            (size.w(), size.h()).into(),
            allocator,
            formats,
            journal.clone(),
            device.clone(),
        ))
    }
}

impl HeadChains<FakeKms, FakeChain> for FakeChains {
    fn create(
        &mut self,
        kms: &mut FakeKms,
        connector: u32,
        drive: &Drive,
    ) -> Result<FakeChain, ScanoutError> {
        let crtc = kms.create_chain(connector, drive)?;
        Self::on_crtc(
            self.node,
            self.formats.clone(),
            &self.journal,
            &self.device,
            crtc,
            drive,
        )
    }

    fn render_formats(&self, _kms: &FakeKms) -> FormatSet {
        self.formats.clone()
    }

    fn prepare(
        &mut self,
        kms: &mut FakeKms,
        connector: u32,
        drive: &Drive,
        format: &ScanoutFormat,
        color: &ConnectorColorState,
    ) -> Result<(PreparedChain<FakeKms, FakeChain>, PreparedIds), PrepareError> {
        let (prepared, ids) = kms.prepare_head(connector, drive, format, color)?;
        let (node, formats, journal, device) = (
            self.node,
            self.formats.clone(),
            self.journal.clone(),
            self.device.clone(),
        );
        let chain = PreparedChain::new(move |kms: &mut FakeKms, connector, drive: &Drive| {
            let crtc = kms.create_prepared_chain(connector, drive, prepared)?;
            Self::on_crtc(node, formats, &journal, &device, crtc, drive)
        });
        Ok((chain, ids))
    }

    fn test(&mut self, kms: &mut FakeKms, end: &EndState) -> Result<(), TestError> {
        kms.test_end_state(end)
    }
}

/// The chains of a `FakeKms` (see [`FakeChains`]) of `gpu`'s render node.
fn fake_chains(
    gpu: &koke_gpu::GpuDevice,
    journal: &TtyJournal,
    device: &DeviceState,
) -> ChainMaker<FakeKms, FakeChain> {
    Box::new(FakeChains {
        node: gpu.info().render_node,
        formats: scanout_formats_for(gpu),
        journal: journal.clone(),
        device: device.clone(),
    })
}

/// `chains`, each chain they make (by the configurator or of a prepared buffer) passed
/// through `then` with its connector: a test's fault injected into it, or its refusal.
fn chains_then(
    chains: ChainMaker<FakeKms, FakeChain>,
    then: impl FnMut(u32, FakeChain) -> Result<FakeChain, ScanoutError> + 'static,
) -> ChainMaker<FakeKms, FakeChain> {
    /// The chains of `chains` through `then`.
    struct Then {
        chains: ChainMaker<FakeKms, FakeChain>,
        #[expect(clippy::type_complexity, reason = "a test's hook, shared")]
        then: Rc<std::cell::RefCell<dyn FnMut(u32, FakeChain) -> Result<FakeChain, ScanoutError>>>,
    }
    impl HeadChains<FakeKms, FakeChain> for Then {
        fn create(
            &mut self,
            kms: &mut FakeKms,
            connector: u32,
            drive: &Drive,
        ) -> Result<FakeChain, ScanoutError> {
            let chain = self.chains.create(kms, connector, drive)?;
            (self.then.borrow_mut())(connector, chain)
        }

        fn render_formats(&self, kms: &FakeKms) -> FormatSet {
            self.chains.render_formats(kms)
        }

        fn prepare(
            &mut self,
            kms: &mut FakeKms,
            connector: u32,
            drive: &Drive,
            format: &ScanoutFormat,
            color: &ConnectorColorState,
        ) -> Result<(PreparedChain<FakeKms, FakeChain>, PreparedIds), PrepareError> {
            let (prepared, ids) = self.chains.prepare(kms, connector, drive, format, color)?;
            let then = Rc::clone(&self.then);
            let chain = PreparedChain::new(move |kms: &mut FakeKms, connector, drive: &Drive| {
                let chain = prepared.make(kms, connector, drive)?;
                (then.borrow_mut())(connector, chain)
            });
            Ok((chain, ids))
        }

        fn test(&mut self, kms: &mut FakeKms, end: &EndState) -> Result<(), TestError> {
            self.chains.test(kms, end)
        }
    }
    Box::new(Then {
        chains,
        then: Rc::new(std::cell::RefCell::new(then)),
    })
}

/// The parts of the TTY mode on the render node with one head ([`test_head`] in a 320x240
/// mode), a `FakeKms` and a `FakeVt`; and the validation gate of their device, for the test
/// to drop after them.
fn parts(
    cfg: &LaunchConfig,
    limits: FlipLimits,
    journal: &TtyJournal,
) -> (
    TtyParts<FakeScanout<HostAllocator>, FakeKms, FakeVt>,
    ValidationGate,
) {
    parts_on(
        cfg,
        limits,
        journal,
        DeviceState::new(),
        vec![test_head(MODE)],
    )
}

/// The parts of the TTY mode on the render node whose chains and KMS device share
/// `device`, with the connectors of `heads`.
fn parts_on(
    cfg: &LaunchConfig,
    limits: FlipLimits,
    journal: &TtyJournal,
    device: DeviceState,
    heads: Vec<HeadFacts>,
) -> (
    TtyParts<FakeScanout<HostAllocator>, FakeKms, FakeVt>,
    ValidationGate,
) {
    let census = Census::default();
    let (devices, vk, _) = open_renderer(&census, cfg).expect("the renderer on the render node");
    let validation = ValidationGate::new(vk.gpu());
    let chains = fake_chains(vk.gpu(), journal, &device);
    let mut kms = FakeKms::new(journal.clone(), device, &census);
    let formats = scanout_formats_for(vk.gpu());
    if !formats.contains(&Format {
        code: Fourcc::Xrgb8888,
        modifier: Modifier::Linear,
    }) {
        kms.set_primary_formats(formats);
    }
    kms.set_connectors(heads.iter().map(|h| h.connector.clone()).collect());
    let hotplug = HotplugParts {
        scan: fake_scan(heads.clone()),
        settle: SETTLE,
        global_linger: GLOBAL_LINGER,
    };
    let parts = TtyParts {
        vk,
        devices: Box::new(devices),
        census,
        heads,
        chains,
        kms: ReleasedOnDrop::new(kms),
        vt: FakeVt::new(journal.clone()),
        limits,
        hotplug,
        sleep: Box::new(FakeSleep::default()),
        scanout_planes: super::ScanoutPlanes::default(),
    };
    (parts, validation)
}

/// Reads the connectors of a `FakeKms` as the device would: those of `heads`, each as the
/// fake reports it now (connected or not, its modes), with the monitor of the EDID the fake
/// reports for it, or else of `heads`. A connector that shows another monitor than it did is
/// probed for its modes, as on hardware (`KnownMonitors`).
fn fake_scan(heads: Vec<HeadFacts>) -> HeadScanner<FakeKms> {
    let mut monitors = KnownMonitors::new(&heads);
    Box::new(move |kms: &mut FakeKms| {
        let read = heads
            .iter()
            .map(|head| {
                let connector = kms
                    .connector(head.connector.id)
                    .expect("a connector of the device");
                fake_head(kms, head, connector)
            })
            .collect();
        monitors.refreshed(read, kms.is_master(), |head| {
            let probed = kms.probed_connector(head.connector.id)?;
            Ok(fake_head(kms, head, probed))
        })
    })
}

/// The head of `connector` of a `FakeKms`: with the monitor of the EDID the fake reports
/// for it, or else of `like`.
fn fake_head(kms: &FakeKms, like: &HeadFacts, connector: ConnectorFacts) -> HeadFacts {
    let vrr_capable = kms.vrr_capable(connector.id);
    match kms.edid(connector.id) {
        Some(edid) => HeadFacts::read(connector, Some(&edid)),
        None => HeadFacts {
            connector,
            ..like.clone()
        },
    }
    .with_vrr_capable(vrr_capable)
}

/// What `--tty-check` checks on the render node: a 320x240@60 output on DP-2 whose chain is
/// a `FakeScanout` of LINEAR GBM buffers, with a `FakeKms` sharing `device`.
fn check_parts(
    cfg: &LaunchConfig,
    journal: &TtyJournal,
    device: DeviceState,
) -> (
    CheckParts<FakeScanout<HostAllocator>, FakeKms>,
    ValidationGate,
) {
    let census = Census::default();
    let (_, vk, _) = open_renderer(&census, cfg).expect("the renderer on the render node");
    let validation = ValidationGate::new(vk.gpu());
    let allocator = host_allocator(vk.gpu()).expect("GBM on the render node");
    let output = Output::new(
        "TEST-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Unknown".into(),
            model: "TEST-1".into(),
            serial_number: String::new(),
        },
    );
    output.change_current_state(
        Some(Mode {
            size: MODE.into(),
            refresh: 60_000,
        }),
        None,
        None,
        None,
    );
    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(MODE.0, MODE.1).expect("a valid size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("a valid output frame");
    let formats = scanout_formats_for(vk.gpu());
    let chain: ChainBuilder<FakeScanout<HostAllocator>> = {
        let (journal, device) = (journal.clone(), device.clone());
        Box::new(move |output| {
            Ok(FakeScanout::new(
                output, allocator, formats, journal, device,
            ))
        })
    };
    let kms = ReleasedOnDrop::new(FakeKms::new(journal.clone(), device, &census));
    let parts = CheckParts {
        vk,
        census,
        output,
        frame,
        chain,
        kms,
    };
    (parts, validation)
}

impl Session {
    fn start(args: &[&str]) -> Self {
        Self::start_with(args, LIMITS)
    }

    fn start_with(args: &[&str], limits: FlipLimits) -> Self {
        Self::start_on(args, limits, MODE)
    }

    /// [`Session::start_with`] on an output of `mode` (width and height, at scale 1).
    fn start_on(args: &[&str], limits: FlipLimits, mode: (i32, i32)) -> Self {
        Self::start_heads(args, limits, vec![test_head(mode)])
    }

    /// [`Session::start_with`] on the connectors of `heads`.
    fn start_heads(args: &[&str], limits: FlipLimits, heads: Vec<HeadFacts>) -> Self {
        let cfg = config(args);
        let journal = TtyJournal::new();
        let (parts, validation) = parts_on(&cfg, limits, &journal, DeviceState::new(), heads);
        Self::from_parts(&cfg, parts, journal, validation)
    }

    /// The TTY mode started with `cfg` on `parts`, whose fakes record in `journal`.
    fn from_parts(
        cfg: &LaunchConfig,
        parts: TtyParts<FakeScanout<HostAllocator>, FakeKms, FakeVt>,
        journal: TtyJournal,
        validation: ValidationGate,
    ) -> Self {
        let event_loop: EventLoop<'static, TestApp> = EventLoop::try_new().expect("a loop");
        let started = MonotonicClock.now();
        let app = TtyApp::start(cfg, parts, event_loop.handle(), event_loop.get_signal())
            .expect("the TTY mode starts");
        let (udev, events) = FakeUdev::new();
        event_loop
            .handle()
            .insert_source(events, |event, (), app: &mut TestApp| {
                if let ChannelEvent::Msg(_) = event {
                    app.on_connectors_changed();
                }
            })
            .expect("the fake udev's events");
        Self {
            event_loop,
            app,
            journal,
            udev,
            vblank_seq: FIRST_VBLANK,
            started,
            auto_flip: true,
            _validation: validation,
        }
    }

    /// One loop iteration, as `EventLoop::run` does (after the vblank of a finished frame,
    /// with `auto_flip`), then the client reads its events.
    fn iterate(&mut self, client: Option<&mut TestClient>) {
        self.iterate_for(client, DISPATCH);
    }

    /// [`Session::iterate`], waiting at most `wait` for an event.
    fn iterate_for(&mut self, client: Option<&mut TestClient>, wait: Duration) {
        if self.auto_flip {
            self.flip_each_done();
        }
        if let Some(client) = &client {
            client.flush().expect("the client flushes");
        }
        self.event_loop
            .dispatch(Some(wait), &mut self.app)
            .expect("the loop dispatches");
        self.app.after_iteration();
        if let Some(client) = client {
            client.read_and_dispatch().expect("the client reads");
        }
    }

    /// Iterates until `done` holds.
    fn until(
        &mut self,
        client: &mut TestClient,
        what: &str,
        mut done: impl FnMut(&mut Session, &TestClient) -> bool,
    ) {
        let start = MonotonicClock.now();
        for _ in 0..MAX_ITERATIONS {
            if done(self, client) {
                return;
            }
            assert!(since(start) < MAX_WAIT, "{what}: not within {MAX_WAIT:?}");
            self.iterate(Some(client));
        }
        panic!("{what}: not within {MAX_ITERATIONS} iterations");
    }

    /// Iterates without a client until `done` holds.
    fn until_app(&mut self, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
        let start = MonotonicClock.now();
        for _ in 0..MAX_ITERATIONS {
            if done(self) {
                return;
            }
            assert!(since(start) < MAX_WAIT, "{what}: not within {MAX_WAIT:?}");
            self.iterate(None);
        }
        panic!("{what}: not within {MAX_ITERATIONS} iterations");
    }

    /// Iterates without a client for `d` at least.
    fn run_for(&mut self, d: Duration) {
        let start = MonotonicClock.now();
        self.until_app("time passes", |_| since(start) >= d);
    }

    /// The commits the chain was asked for (whether they succeeded or not) since the journal
    /// was last taken.
    fn queue_attempts(&self) -> usize {
        self.journal
            .entries()
            .iter()
            .filter(|e| matches!(e, TtyEntry::Queue { .. }))
            .count()
    }

    /// The one driven head of a session with one.
    fn head(&mut self) -> &mut TtyHead<FakeScanout<HostAllocator>> {
        let ids = self.app.heads.ids();
        let [head] = ids[..] else {
            panic!("one head is driven, not {ids:?}");
        };
        self.app.heads.get_mut(head).expect("the head")
    }

    /// The fake scanout chain of the one head.
    fn chain(&mut self) -> &mut FakeScanout<HostAllocator> {
        self.head().output.presenter_mut().chain_mut().inner_mut()
    }

    /// The format of the buffer on the screen (not kept: a buffer the test holds would
    /// outlive the exit, and fail its census check).
    fn screen_format(&mut self) -> Fourcc {
        self.chain()
            .on_screen()
            .expect("a frame on the screen")
            .format()
            .code
    }

    /// The frames the chain queued so far.
    fn queued(&mut self) -> usize {
        self.chain().queued().len()
    }

    fn flip_pending(&mut self) -> bool {
        self.head().output.presenter_mut().flip_pending()
    }

    /// Whether the GPU has finished the frame queued last (one without GPU work is done).
    fn gpu_done(&mut self) -> bool {
        let point = self
            .head()
            .output
            .presenter_mut()
            .last_queued()
            .expect("a queued frame")
            .frame
            .gpu_work;
        point.is_none_or(|point| self.app.runtime.completed().expect("the GPU") >= point)
    }

    /// Delivers the vblank of each head's pending flip whose frame the GPU has finished (the
    /// display waits for the frame's fence).
    fn flip_each_done(&mut self) {
        for head in self.app.heads.ids() {
            // A lost device completes nothing until it is rebuilt: no flip comes.
            let Ok(completed) = self.app.runtime.completed() else {
                return;
            };
            let Some(h) = self.app.heads.get_mut(head) else {
                continue;
            };
            let presenter = h.output.presenter_mut();
            let done = presenter.flip_pending()
                && presenter.last_queued().is_some_and(|queued| {
                    queued.frame.gpu_work.is_none_or(|point| completed >= point)
                });
            if done {
                let crtc = h.crtc;
                let now = self.monotonic_vblank_time();
                self.deliver_vblank_on(crtc, now);
            }
        }
    }

    /// Delivers the vblank of the pending flip, once the GPU has finished its frame.
    fn flip(&mut self) {
        self.wait_for_the_gpu();
        let now = self.monotonic_vblank_time();
        self.deliver_vblank(now);
    }

    /// Waits until the GPU has finished the frame whose flip is pending.
    fn wait_for_the_gpu(&mut self) {
        assert!(self.flip_pending(), "a flip is pending");
        for _ in 0..GPU_LOOKS {
            if self.gpu_done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the GPU did not finish the queued frame");
    }

    /// A vblank timestamp of now, as the kernel gives it (from the monotonic clock).
    fn monotonic_vblank_time(&self) -> DrmEventTime {
        DrmEventTime::Monotonic(self.app.runtime.now().since_origin())
    }

    /// Delivers the vblank of the one head's pending flip, with the timestamp `time`.
    fn deliver_vblank(&mut self, time: DrmEventTime) {
        let crtc = self.head().crtc;
        self.deliver_vblank_on(crtc, time);
    }

    /// Delivers a vblank of `crtc`, with the timestamp `time`.
    fn deliver_vblank_on(&mut self, crtc: u32, time: DrmEventTime) {
        let meta = DrmEventMetadata {
            time,
            sequence: self.vblank_seq,
        };
        self.vblank_seq += 1;
        self.app.on_vblank(crtc, Some(meta));
    }

    /// Iterates until what `client` asked for is applied, no flip is pending and nothing is left
    /// to draw or answer.
    fn settle(&mut self, client: &mut TestClient) {
        let asked = client.sync();
        self.until(client, "the output is idle", |s, client| {
            client.is_synced(asked) && !s.flip_pending() && !s.head().clock.has_work()
        });
    }

    /// Waits until the first frame (a modeset) is flipped, and empties the journal.
    fn first_frame(&mut self) {
        assert!(self.auto_flip);
        self.until_app("the first frame is flipped", |s| {
            s.journal.entries().contains(&TtyEntry::Flip)
        });
        self.journal.take();
    }

    /// The first frame is flipped, and with it the one that follows it by design: the output
    /// is published at the first frame, its windows and policy follow it only then, and the
    /// scene is redrawn for them (`publish_output`). The journal begins with what comes next.
    fn first_frame_alone(&mut self) {
        self.first_frame();
        self.until_app("no flip is pending", |s| !s.flip_pending());
        self.journal.take();
    }

    /// The HDR schedule comes to its toggle at `toggle` now, however long the session has run:
    /// its timer fires within a millisecond.
    fn come_to_toggle(&mut self, toggle: Duration) {
        let now = self.app.runtime.now();
        let just_before = toggle - Duration::from_millis(1);
        self.app.started = MonoTime::from_since_origin(now.since_origin() - just_before);
        self.app.arm_hdr_toggle(now);
    }

    fn pause(&mut self) {
        self.app.on_session(SessionEvent::PauseSession);
    }

    fn activate(&mut self) {
        self.app.on_session(SessionEvent::ActivateSession);
    }

    /// A client connected over a socket pair, with its globals bound.
    fn connect(&mut self) -> TestClient {
        let (server, client) = UnixStream::pair().expect("a socket pair");
        self.app
            .runtime
            .insert_client(server)
            .expect("the client is accepted");
        let mut client = TestClient::new(client).expect("a client");
        self.until(&mut client, "the client binds the globals", |_, c| {
            c.global_version("wl_compositor").is_some()
        });
        let token = client.sync();
        self.until(&mut client, "the binds are processed", |_, c| {
            c.is_synced(token)
        });
        client
    }

    /// A window of `client` with an shm buffer, drawn and flipped (with `auto_flip`).
    fn map_window(&mut self, client: &mut TestClient) -> ClientToplevel {
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        let queued = self.queued();
        client
            .ack_configure_and_attach_shm(toplevel, ShmContents::Pattern)
            .expect("the buffer commit");
        self.until(client, "the window's frame is queued", |s, _| {
            s.queued() > queued
        });
        self.settle(client);
        toplevel
    }

    /// A round trip to another VT with `client` connected and idle: the pause, the resume,
    /// the resume's frame flipped, and the census comparison two seconds later.
    fn round_trip(&mut self, client: &mut TestClient) {
        self.pause();
        for _ in 0..5 {
            self.iterate(Some(client));
        }
        self.resume_and_compare(client);
    }

    /// The paused session is activated: the resume's frame is flipped (with `auto_flip`),
    /// and two seconds later the census compared, with `client` connected.
    fn resume_and_compare(&mut self, client: &mut TestClient) {
        self.resume_until_flipped(client);
        assert!(
            self.app.session.deadline().is_some(),
            "the comparison is due"
        );
        self.until(client, "the census is compared", |s, _| {
            s.app.session.deadline().is_none()
        });
    }

    /// The paused session is activated, and the resume's frame is flipped (with
    /// `auto_flip`), with `client` connected.
    fn resume_until_flipped(&mut self, client: &mut TestClient) {
        let queued = self.queued();
        self.activate();
        self.until(client, "the resume's frame is queued", |s, _| {
            s.queued() > queued
        });
        self.until(client, "the resume's frame is flipped", |s, _| {
            !s.flip_pending()
        });
    }

    /// Makes the next `n` commits fail with `failure`, each after the damage left by the
    /// previous one is retried.
    fn fail_queues(&mut self, client: &mut TestClient, failure: CommitFailure, n: usize) {
        for _ in 0..n {
            self.chain().fail_next_queue(failure);
            let attempts = self.queue_attempts();
            self.until(client, "the refused commit", |s, _| {
                s.queue_attempts() > attempts
            });
        }
    }

    /// Ends the session as kokewm does: a requested stop, then the exit (without the census
    /// check), which must be clean. A test whose client still has a surface with a texture
    /// ends so: only the exit cleans the clients up, and the surfaces of a client that is
    /// not cleaned up outlive the display (Smithay's surface data holds its own surface),
    /// with their textures and so the device, which the validation gate does not allow.
    fn end(mut self) {
        self.app.stop.stop(Stop::Requested);
        let status = self.exit(false, ValidationMode::Fatal);
        assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    }

    fn exit(
        self,
        census_check: bool,
        validation: ValidationMode,
    ) -> Result<ExitStatus, LaunchError> {
        let Self {
            mut event_loop,
            app,
            ..
        } = self;
        app.exit(&mut event_loop, census_check, validation)
    }
}

/// The one line of `log` with `message`.
fn one_line<'a>(
    log: &'a CapturedLog,
    message: &str,
) -> &'a crate::testkit::log_capture::LoggedEvent {
    let lines = log.lines(message);
    let [line] = lines[..] else {
        panic!("one line {message:?}, not {lines:?}");
    };
    line
}

/// A signal source of no signal, for `--tty-check`.
fn no_signals() -> SessionSignals {
    SessionSignals::new(Signals::new(&[]).expect("a signal source"))
}

/// The fields of each line of a stats file.
fn stats_lines(path: &Path) -> Vec<BTreeMap<String, String>> {
    std::fs::read_to_string(path)
        .expect("the stats file")
        .lines()
        .map(|line| {
            line.split(' ')
                .map(|field| {
                    let (key, value) = field.split_once('=').expect("key=value");
                    (key.to_owned(), value.to_owned())
                })
                .collect()
        })
        .collect()
}

#[test]
fn tty_mode_presents_on_a_fake_scanout_and_exits_cleanly() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.until_app("the first frame is queued", |s| s.queued() == 1);
    assert_eq!(
        s.journal.take(),
        [
            // The start's configuration is TESTed first (m5a-plan X2).
            TtyEntry::TestConfiguration { refused: None },
            TtyEntry::CreateChain {
                connector: dp2::CONNECTOR,
                crtc: dp2::CRTC,
                implicit: false
            },
            TtyEntry::ColorApply(SDR),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true }
        ],
        "the head's chain is made, the SDR default written, then the first frame draws the \
         whole output and is a modeset"
    );
    let mut client = s.connect();
    s.map_window(&mut client);
    assert!(s.queued() >= 2);

    s.app.stop.stop(Stop::Requested);
    drop(client);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "no validation message, and the census is back"
    );
    let exit = one_line(&log, "exit");
    assert_eq!(exit.level, Level::INFO);
    assert_eq!(exit.field("status"), Some("0"));
    assert_eq!(exit.field("gpu"), Some("idle"));
    assert_eq!(exit.field("census"), Some("ok"));
    assert_eq!(exit.field("validation_errors"), Some("0"));
}

/// The validation gate fails a test that drops it while the device lives: it would miss the
/// messages of the device's destruction.
#[test]
#[should_panic(expected = "outlives its validation gate")]
fn a_validation_gate_dropped_before_the_device_fails_the_test() {
    let _slot = GpuSlot::acquire();
    let (_parts, validation) = parts(&config(&[]), LIMITS, &TtyJournal::new());
    drop(validation);
}

/// A client's frame callback is answered by the vblank of the flip that shows its commit,
/// not before; one whose commit changes nothing is answered too (a refresh later, or by the
/// flip of a frame drawn into a buffer of unknown contents).
#[test]
fn client_frame_callbacks_follow_vblanks() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.auto_flip = false;

    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the frame is queued", |s, _| {
        s.queued() > queued
    });
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(client.frames_done(toplevel), 0, "the flip is pending");
    s.flip();
    s.until(&mut client, "the callback is done", |_, c| {
        c.frames_done(toplevel) == 1
    });

    s.auto_flip = true;
    client.request_frame(toplevel).expect("a frame request");
    s.until(
        &mut client,
        "the callback of a commit without changes",
        |_, c| c.frames_done(toplevel) == 2,
    );
    s.end();
}

/// ADR-006 (Z5b): a vblank's time goes to the head's clock, and the frame it lets the damage
/// left be drawn in targets the next vblank, one refresh after it.
#[test]
fn the_frame_after_a_vblank_targets_the_next_vblank() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.settle(&mut client);
    s.auto_flip = false;

    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(&mut client, "the frame is queued", |s, _| {
        s.queued() > queued
    });
    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("a buffer commit");
    s.until(&mut client, "the damage behind the flip", |s, _| {
        s.head().clock.has_work()
    });
    assert_eq!(s.head().render_target, None, "the flip is pending");

    s.wait_for_the_gpu();
    let refresh = refresh_interval(s.head().output.output());
    let DrmEventTime::Monotonic(at) = s.monotonic_vblank_time() else {
        unreachable!("a monotonic timestamp");
    };
    s.deliver_vblank(DrmEventTime::Monotonic(at));
    let at = MonoTime::from_since_origin(at);
    assert_eq!(s.head().render_target, at.checked_add(refresh));
    s.end();
}

/// While the session is paused no vblank comes: the fallback answers the clients' frame
/// callbacks, about once a second, and nothing is drawn (B1).
#[test]
fn a_paused_session_answers_frame_callbacks_about_once_a_second() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pause();
    s.journal.take();

    let done = client.frames_done(toplevel);
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the fallback answers", |_, c| {
        c.frames_done(toplevel) > done
    });
    let answered = MonotonicClock.now();
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the fallback answers again", |_, c| {
        c.frames_done(toplevel) > done + 1
    });

    assert!(
        since(answered) >= Duration::from_millis(900),
        "about a second later: {:?}",
        since(answered)
    );
    assert_eq!(s.journal.entries(), [], "nothing is drawn while paused");
    s.end();
}

/// D3 in the TTY loop: a lock client is told it locked only once the frame that shows the
/// lock flipped, and a VT round trip leaves the session locked.
#[test]
fn the_lock_holds_once_the_locked_frame_flipped_and_across_a_vt_round_trip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);
    let mut locker = s.connect();
    s.auto_flip = false;

    let queued = s.queued();
    locker.lock_session().expect("a lock");
    s.until(&mut locker, "the locked frame is queued", |s, _| {
        s.queued() > queued
    });
    for _ in 0..20 {
        s.iterate(Some(&mut locker));
    }
    assert!(!locker.is_locked(), "its flip is pending");
    s.flip();
    s.until(&mut locker, "the lock holds", |_, c| c.is_locked());

    s.auto_flip = true;
    s.round_trip(&mut locker);
    assert!(s.app.runtime.state().session_locked());
    assert!(!locker.is_lock_finished());
    s.end();
}

/// m6-plan 4.6 (X1) in the TTY loop: leaving kokeWM's VT (the seat's pause) cancels an open
/// pick at once, and the input it owned is the clients' again (wave 4a audit: the pick's
/// L2 calls `State::end_pick` itself).
#[test]
fn leaving_the_vt_cancels_an_open_pick() {
    use koke_dbus::mutter::{PickError, PickId, PickKind, PickRequest};
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);
    let (answer, reply) = koke_dbus::Reply::channel();
    s.app.runtime.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(1),
            kind: PickKind::Screenshot,
        },
        answer,
    );
    s.until(&mut client, "the pick is open", |s, _| {
        s.app.runtime.state().screenshot_owns_input()
    });

    s.pause();
    assert!(
        !s.app.runtime.state().screenshot_owns_input(),
        "the pick ended at the pause"
    );
    assert_eq!(
        reply.wait_blocking(Duration::ZERO),
        Ok(Err(PickError::Cancelled))
    );
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    s.resume_until_flipped(&mut client);
    s.end();
}

/// D4 in the TTY loop: the loop's idle timer sends an idle notification that falls due
/// without anything else waking the loop.
#[test]
fn the_tty_loop_sends_idle_notifications_when_due() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();

    let notification = client
        .idle_notification(30, false)
        .expect("an idle notification");
    s.until(&mut client, "the seat is idle", |_, c| {
        c.idle_events(notification) == [IdleEvent::Idled]
    });
    s.end();
}

#[test]
fn a_pause_stops_presenting_and_the_resume_redraws_in_full() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.journal.take();

    s.pause();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(
        s.journal.entries(),
        [TtyEntry::KmsPause],
        "nothing is drawn while paused"
    );

    let queued = s.queued();
    s.activate();
    s.until(&mut client, "the resume's frame is queued", |s, _| {
        s.queued() > queued
    });
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
        ]
    );
    s.end();
}

/// A failed activation is retried by resets 100, 200 and 400 ms later; once they are spent,
/// the session ends with the error (exit code 1).
#[test]
fn a_failed_activation_is_retried_then_ends_the_session() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let queued = s.queued();

    s.pause();
    s.app.kms.fail_next_activations(2);
    s.activate();
    s.until_app("the resume's frame is queued", |s| s.queued() > queued);
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::KmsReset,
            TtyEntry::KmsReset,
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
        ],
        "the second retry succeeded"
    );
    s.until_app("the resume's frame is flipped", |s| !s.flip_pending());

    s.pause();
    s.app.kms.fail_next_activations(4);
    let activated = MonotonicClock.now();
    s.activate();
    s.until_app("the session gives up", |s| s.app.stop.is_stopping());
    assert!(
        since(activated) >= Duration::from_millis(700),
        "retried 100, 300 and 700 ms after the activation"
    );
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::Flip,
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::KmsReset,
            TtyEntry::KmsReset,
            TtyEntry::KmsReset,
        ]
    );
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// The seat activates the session again while a failed activation waits for its retry: the
/// device is reset, as the retry would, and not activated again (Smithay keeps a device
/// whose activation failed marked active, so activating it again would skip the reset).
#[test]
fn an_activation_while_a_retry_is_due_resets_the_device() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let queued = s.queued();

    s.pause();
    s.app.kms.fail_next_activations(1);
    s.activate();
    assert!(s.app.session.deadline().is_some(), "a retry is due");
    s.activate();
    s.until_app("the resume's frame is queued", |s| s.queued() > queued);
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::KmsReset,
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
        ]
    );
    s.run_for(Duration::from_millis(300));
    assert!(
        !s.journal.entries().contains(&TtyEntry::KmsReset),
        "the retry was cancelled"
    );
}

/// Two seconds after the first flip of a resume, the census is compared with the one taken
/// at the pause: a round trip with a client connected changes nothing that stays.
#[test]
fn the_census_after_a_round_trip_matches_the_one_at_the_pause() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);

    let ((), log) = capture(|| s.round_trip(&mut client));

    let compared = one_line(&log, "census after resume");
    assert_eq!(compared.level, Level::INFO);
    assert_eq!(compared.field("n"), Some("1"));
    assert_eq!(compared.field("changes"), Some("[]"));
    s.end();
}

/// A client that connects while the session is paused, and stays, is a change the
/// comparison after the resume names: it compares with the census taken at the pause.
#[test]
fn a_client_that_connected_while_paused_is_a_change_after_the_resume() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();

    let ((), log) = capture(|| {
        s.pause();
        let mut client = s.connect();
        s.resume_and_compare(&mut client);
    });

    let compared = one_line(&log, "census after resume");
    let changes = compared.field("changes").expect("the changes");
    assert!(changes.contains("clients: count 0 -> 1"), "{changes}");
}

/// A round trip on an output that stays static is no change, whichever scanout buffer was
/// on screen at the pause. The resume's full redraw may free the one on screen (Smithay's
/// swapchain replaces a slot it cannot take back when it forgets the buffer ages): fewer
/// scanout buffers is no leak. One more frame between the two round trips puts the other
/// buffer on screen.
#[test]
fn a_static_round_trip_is_no_change_whichever_scanout_buffer_is_on_screen() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);

    let ((), log) = capture(|| {
        s.round_trip(&mut client);
        let queued = s.queued();
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit");
        s.until(&mut client, "one more frame is queued", |s, _| {
            s.queued() > queued
        });
        s.settle(&mut client);
        s.round_trip(&mut client);
    });

    let compared = log.lines("census after resume");
    assert_eq!(compared.len(), 2);
    for line in compared {
        assert_eq!(line.field("changes"), Some("[]"), "{line:?}");
    }
    s.end();
}

/// A window closed while a flip is pending, just before a pause, so that no frame drew
/// without it: its texture is let go of (evicted, and destroyed once the GPU is done with
/// it) before the census is taken at the pause, as before the comparison after the resume.
/// The round trip is no change.
#[test]
fn a_window_closed_just_before_a_pause_is_no_change_after_the_resume() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.auto_flip = false;
    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a commit");
    s.until(&mut client, "a frame is queued", |s, _| s.queued() > queued);
    s.wait_for_the_gpu();

    let ((), log) = capture(|| {
        client
            .destroy_toplevel(toplevel)
            .expect("the window is closed");
        let token = client.sync();
        s.until(&mut client, "the window is gone", |_, c| c.is_synced(token));
        assert!(s.flip_pending(), "no frame drew without the window");
        s.pause();
        s.flip();
        s.auto_flip = true;
        s.resume_and_compare(&mut client);
    });

    let compared = one_line(&log, "census after resume");
    assert_eq!(compared.field("changes"), Some("[]"));
}

/// The settled census splits the clients' dmabufs by where they stand when it is taken, not
/// at the last idle maintenance (up to a second before): one shown since then counts as
/// attached and unreleased, and the count of all is the same.
#[test]
fn the_settled_census_tells_a_dmabuf_shown_since_the_last_maintenance_as_attached() {
    const SPLIT: [CensusKey; 4] = [
        DMABUF_BUFFERS,
        DMABUF_NEVER_ATTACHED,
        DMABUF_ATTACHED_UNRELEASED,
        DMABUF_RELEASED_IDLE,
    ];
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let buffer = s.fullscreen_dmabuf(&mut client);
    let queued = s.queued();
    client
        .ack_configure_and_attach_buffer(toplevel, buffer)
        .expect("the buffer commit");
    s.until(&mut client, "the window's frame is queued", |s, _| {
        s.queued() > queued
    });
    s.settle(&mut client);

    let census = s.app.settled_census();

    assert_eq!(SPLIT.map(|key| census.count(key)), [1, 0, 1, 0]);
    s.end();
}

/// m2-plan 2.1 (3), O7: a hundred VT round trips with a client's window shown leave the
/// census at its baseline (compared as after one); each activation is timed until the
/// resume's frame is flipped.
#[test]
fn a_hundred_vt_round_trips_leave_the_census_at_its_baseline() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);
    s.pause();
    s.resume_until_flipped(&mut client);
    s.settle(&mut client);
    let mut cycles = ResumeCycles::new("VT round trips", MonotonicClock, s.app.settled_census());

    for _ in 0..CYCLES {
        s.pause();
        s.iterate(Some(&mut client));
        cycles.resume(|| s.resume_until_flipped(&mut client));
    }
    s.settle(&mut client);

    cycles.finish(&s.app.settled_census());
    s.end();
}

/// `--tty-vt-roundtrip 2:200ms`: 200 ms into each active period (the start's and each
/// return's) kokewm asks to switch to VT 2, three times; 200 ms after the third return it
/// stops. A pause in that last active period puts the stop off to the next one. A period draws
/// its own frames alone, before its switch or after, by how busy the GPU is: the start's two
/// (`first_frame_alone`), a return's one.
#[test]
fn a_vt_round_trip_is_asked_after_the_delay_rearmed_on_resume_and_stops_after_the_third() {
    const AFTER: Duration = Duration::from_millis(200);
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--tty-vt-roundtrip", "2:200ms"]);
    let mut active_since = s.started;
    let drawing = |entry: &TtyEntry| {
        matches!(
            entry,
            TtyEntry::Draw { .. } | TtyEntry::Queue { .. } | TtyEntry::Flip
        )
    };
    for switch in 1..=3 {
        // No iteration ran since the period began: it asked nothing yet.
        let begun = s.journal.take();
        assert!(!begun.contains(&TtyEntry::SwitchVt(2)), "switch {switch}");
        s.until_app("the switch", |s| {
            s.journal.entries().contains(&TtyEntry::SwitchVt(2))
        });
        assert!(since(active_since) >= AFTER, "switch {switch}");
        let mut asked = s.journal.take();
        let queued = begun
            .iter()
            .chain(&asked)
            .filter(|entry| matches!(entry, TtyEntry::Queue { .. }))
            .count();
        let own = if switch == 1 { 2 } else { 1 };
        assert!(queued <= own, "switch {switch}: {queued} frames, {own} due");
        asked.retain(|entry| !drawing(entry));
        assert_eq!(asked, [TtyEntry::SwitchVt(2)], "switch {switch}");
        // The fake seat does not switch: the test pauses and resumes as the seat would.
        s.pause();
        active_since = MonotonicClock.now();
        s.activate();
    }
    assert!(!s.app.stop.is_stopping());
    // No iteration ran since the third return: this pause is in the last active period.
    s.pause();
    s.run_for(AFTER * 2);
    assert!(!s.app.stop.is_stopping(), "paused: no stop");

    // Taken before the activation, as above: the activation times the stop before it draws
    // the resume's frame.
    let returned = MonotonicClock.now();
    s.activate();
    s.until_app("the stop", |s| s.app.stop.is_stopping());
    assert!(since(returned) >= AFTER);
    assert!(
        matches!(s.app.stop.reason(), Some(Stop::Requested)),
        "{:?}",
        s.app.stop.reason()
    );
    assert!(
        !s.journal.entries().contains(&TtyEntry::SwitchVt(2)),
        "three switches only"
    );
    assert_eq!(
        s.exit(false, ValidationMode::On).expect("a clean exit"),
        ExitStatus::Success
    );
}

/// A VT switch that falls due once the session is stopping (here in the exit's own
/// dispatch) is not asked: the session ends on its own VT.
#[test]
fn no_vt_switch_is_asked_once_the_session_is_stopping() {
    const AFTER: Duration = Duration::from_secs(1);
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--tty-vt-roundtrip", "2:1s"]);
    s.until_app("the first frame is flipped", |s| {
        s.journal.entries().contains(&TtyEntry::Flip)
    });
    assert!(
        !s.journal.take().contains(&TtyEntry::SwitchVt(2)),
        "the switch fell due before the stop"
    );

    s.app.stop.stop(Stop::Requested);
    // The switch was armed before the first flip: it is due once this has passed.
    std::thread::sleep(AFTER + Duration::from_millis(50));
    let journal = s.journal.clone();
    assert_eq!(
        s.exit(false, ValidationMode::On).expect("a clean exit"),
        ExitStatus::Success
    );
    assert!(
        !journal.entries().contains(&TtyEntry::SwitchVt(2)),
        "{:?}",
        journal.entries()
    );
}

/// The flip event of a frame queued before the pause arrives while paused: it completes
/// the flip without drawing, and the resume draws at once.
#[test]
fn a_flip_event_delivered_while_paused_is_consumed() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.auto_flip = false;
    s.until_app("the first frame is queued", |s| s.queued() == 1);
    s.journal.take();

    s.pause();
    s.flip();
    for _ in 0..10 {
        s.iterate(None);
    }
    assert_eq!(s.journal.take(), [TtyEntry::KmsPause, TtyEntry::Flip]);

    s.activate();
    s.until_app("the resume's frame is queued", |s| s.queued() == 2);
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsActivate,
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
        ]
    );
}

/// A flip queued before the pause and still pending after the resume is waited for (a
/// warning), never completed early: the resume draws after its vblank.
#[test]
fn a_flip_pending_across_a_resume_is_waited_for() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.auto_flip = false;
    s.until_app("the first frame is queued", |s| s.queued() == 1);
    s.journal.take();

    let ((), log) = capture(|| {
        s.pause();
        s.activate();
        for _ in 0..10 {
            s.iterate(None);
        }
    });
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::ChainResume
        ],
        "nothing is drawn while the flip is pending"
    );
    let warned = one_line(&log, "a flip queued before the pause is still pending");
    assert_eq!(warned.level, Level::WARN);

    s.flip();
    s.until_app("the resume's frame is queued", |s| s.queued() == 2);
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::Flip,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
        ]
    );
}

#[test]
fn an_overdue_flip_warns_then_ends_the_session_with_present_failed() {
    let _slot = GpuSlot::acquire();
    let limits = FlipLimits {
        late: Duration::from_millis(100),
        lost: Duration::from_millis(300),
    };
    let mut s = Session::start_with(&[], limits);
    s.auto_flip = false;
    let ((), log) = capture(|| {
        s.until_app("the first frame is queued", |s| s.queued() == 1);
        s.until_app("the session ends", |s| s.app.stop.is_stopping());
    });

    assert_eq!(one_line(&log, "flip pending for 100ms").level, Level::WARN);
    assert_eq!(
        one_line(&log, "a flip did not complete within 300ms").level,
        Level::ERROR
    );
    assert_eq!(
        s.exit(false, ValidationMode::On).expect("no fatal error"),
        ExitStatus::PresentFailed
    );
}

/// KMS takes no fence (Smithay's `needs_sync`) and the frame's is pending: the session
/// ends with exit code 4.
#[test]
fn needs_sync_ends_the_session_with_present_failed() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.chain().set_fencing(false);

    let ((), log) = capture(|| {
        for attempt in 0..NEEDS_SYNC_ATTEMPTS {
            let contents = if attempt % 2 == 0 {
                ShmContents::Zero
            } else {
                ShmContents::Pattern
            };
            client.attach_shm(toplevel, contents).expect("a commit");
            let queued = s.queued();
            s.until(&mut client, "the frame is refused or queued", |s, _| {
                s.app.stop.is_stopping() || s.queued() > queued
            });
            if s.app.stop.is_stopping() {
                break;
            }
            s.settle(&mut client);
        }
    });

    assert!(
        matches!(s.app.stop.reason(), Some(Stop::PresentFailed)),
        "{:?}",
        s.app.stop.reason()
    );
    let refused = log.lines("needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD");
    assert_eq!(refused.len(), 1, "the first refusal ends the session");
    drop(client);
    assert_eq!(
        s.exit(false, ValidationMode::On).expect("no fatal error"),
        ExitStatus::PresentFailed
    );
}

/// KMS refuses commits (EACCES) once logind has taken the DRM master away, before the pause
/// arrives, and again after an activation: each run of refusals is retried and counted from
/// the pause, so twelve in all do not end the session.
#[test]
fn refusals_before_a_pause_do_not_end_the_session() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);

    let ((), log) = capture(|| {
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit");
        s.fail_queues(&mut client, CommitFailure::NotMaster, REFUSALS);
        s.pause();
        s.activate();
        s.fail_queues(&mut client, CommitFailure::NotMaster, REFUSALS);
        let queued = s.queued();
        s.until(&mut client, "a commit succeeds", |s, _| s.queued() > queued);
    });

    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    let refused = log.lines("KMS refused a frame while the session goes away");
    assert_eq!(refused.len(), 2 * REFUSALS);
    assert!(refused.iter().all(|line| line.level == Level::INFO));
    s.end();
}

/// Presents that fail more than eight times in a row end the session with exit code 4;
/// eight do not.
#[test]
fn presents_failing_more_than_eight_times_in_a_row_end_the_session() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    let limit =
        usize::try_from(crate::app::present_failures::MAX_OTHER_FAILURES).expect("a small limit");

    let ((), log) = capture(|| {
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit");
        s.fail_queues(&mut client, CommitFailure::Kms, limit);
        assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
        s.fail_queues(&mut client, CommitFailure::Kms, 1);
    });

    assert!(
        matches!(s.app.stop.reason(), Some(Stop::PresentFailed)),
        "{:?}",
        s.app.stop.reason()
    );
    assert_eq!(log.lines("KMS refused a frame; retrying").len(), limit + 1);
    assert_eq!(
        one_line(&log, "presenting keeps failing").level,
        Level::ERROR
    );
    drop(client);
    assert_eq!(
        s.exit(false, ValidationMode::On).expect("no fatal error"),
        ExitStatus::PresentFailed
    );
}

/// A failure of the DRM device (other than an interrupted read of its events) ends the
/// session with it: exit code 1.
#[test]
fn a_failure_of_the_drm_device_ends_the_session_with_exit_code_1() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();

    let ((), log) = capture(|| s.app.on_drm_error(DrmError::DeviceInactive));

    assert_eq!(one_line(&log, "the DRM device failed").level, Level::ERROR);
    assert!(
        matches!(s.app.stop.reason(), Some(Stop::Fatal(_))),
        "{:?}",
        s.app.stop.reason()
    );
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// No scanout buffer is free (never the case with one flip pending at most): the session
/// ends at once, with exit code 4.
#[test]
fn scanout_exhaustion_ends_the_session_with_present_failed() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.journal.take();
    s.chain().fail_next_draw(DrawFailure::Exhausted);

    let ((), log) = capture(|| {
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit");
        s.until(&mut client, "the session ends", |s, _| {
            s.app.stop.is_stopping()
        });
    });

    assert_eq!(
        one_line(&log, "no scanout buffer is free").level,
        Level::ERROR
    );
    assert_eq!(
        s.journal.take(),
        [TtyEntry::Draw { full: false }],
        "one attempt, nothing queued"
    );
    assert!(
        matches!(s.app.stop.reason(), Some(Stop::PresentFailed)),
        "{:?}",
        s.app.stop.reason()
    );
    drop(client);
    let status = s.exit(false, ValidationMode::On).expect("no fatal error");
    assert_eq!(status, ExitStatus::PresentFailed);
    assert_eq!(status.code(), 4);
}

/// A frame whose rendering fails is warned about, and the output is drawn again in full
/// after a back-off; the session goes on.
#[test]
fn a_render_failure_is_warned_and_retried() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.journal.take();
    s.chain().fail_next_draw(DrawFailure::Render);

    let queued = s.queued();
    let ((), log) = capture(|| {
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit");
        s.until(&mut client, "the retried frame is queued", |s, _| {
            s.queued() > queued
        });
    });

    assert_eq!(
        one_line(&log, "presenting a frame failed; retrying").level,
        Level::WARN
    );
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::Draw { full: false },
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false },
        ]
    );
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.end();
}

/// H1-7 (J-10122; W8): presents that fail to render for want of fds (EMFILE in the error)
/// are told once for their run (the breakdown WARN), each at DEBUG, none with the render
/// failure's WARN; the session goes on, and the next frame that renders is queued.
#[test]
fn render_failures_for_want_of_fds_are_told_once_for_their_run() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    let drawn = s.chain().drawn_flags().len();
    s.chain().fail_draws(Some(DrawFailure::OutOfFds));

    let ((), log) = capture(|| {
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit");
        s.until(&mut client, "five presents failed", |s, _| {
            s.chain().drawn_flags().len() >= drawn + 5
        });
        s.chain().fail_draws(None);
        let queued = s.queued();
        s.until(&mut client, "a frame is queued again", |s, _| {
            s.queued() > queued
        });
    });

    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    assert_eq!(
        log.lines(crate::output::render_state::RENDER_FAILED),
        Vec::<&crate::testkit::log_capture::LoggedEvent>::new()
    );
    assert_eq!(log.lines("presenting a frame failed; retrying").len(), 0);
    let each = log.lines("presenting a frame failed for now; retrying");
    assert!(each.len() >= 5, "{each:?}");
    assert!(each.iter().all(|line| line.level == Level::DEBUG));
    let told = log.lines("presenting fails: kokeWM is out of open files; retrying");
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].level, Level::WARN);
    s.end();
}

/// judgment-log 143.2 (J-11012) through the session's own count (the hwfix review's m2,
/// 143.7): a render failure that every draw repeats fails the composited retries of the
/// safety net too, and the session counts each as a failure in a row: the ninth ends it
/// with exit code 4 as since M1 (J-214). The first try is drawn with the planes allowed,
/// every retry composited, each failure warned.
#[test]
fn render_failures_through_the_composited_retries_end_the_session_at_the_ninth() {
    /// The failure in a row that ends the session (J-214).
    const NINTH: usize = 9;
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    let drawn = s.chain().drawn_flags().len();
    s.chain().fail_draws(Some(DrawFailure::Render));

    let ((), log) = capture(|| {
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a commit");
        s.until(&mut client, "the session ends", |s, _| {
            s.app.stop.is_stopping()
        });
    });

    assert!(
        matches!(s.app.stop.reason(), Some(Stop::PresentFailed)),
        "{:?}",
        s.app.stop.reason()
    );
    let tries = s.chain().drawn_flags()[drawn..].to_vec();
    assert_eq!(tries.len(), NINTH, "{tries:?}");
    assert_ne!(tries[0], PlaneFlags::COMPOSITE, "the first try: {tries:?}");
    assert!(
        tries[1..]
            .iter()
            .all(|&flags| flags == PlaneFlags::COMPOSITE),
        "every retry composited: {tries:?}"
    );
    let warned =
        log.lines("rendering a frame failed; the next frame is composited and redrawn in full");
    assert_eq!(warned.len(), NINTH);
    assert!(warned.iter().all(|line| line.level == Level::WARN));
    assert_eq!(
        one_line(&log, "presenting keeps failing").level,
        Level::ERROR
    );
    s.chain().fail_draws(None);
    drop(client);
    assert_eq!(
        s.exit(false, ValidationMode::On).expect("no fatal error"),
        ExitStatus::PresentFailed
    );
}

/// The output cannot take frames again after the session came back (Smithay's
/// `reset_state` fails): nothing is drawn, and the session ends with the error, exit code 1.
#[test]
fn a_failed_resume_ends_the_session_with_exit_code_1() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    s.pause();
    s.chain().fail_next_resume();

    let ((), log) = capture(|| {
        s.activate();
        for _ in 0..10 {
            s.iterate(None);
        }
    });

    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::ChainResume
        ],
        "nothing is drawn"
    );
    assert_eq!(
        one_line(&log, "the output cannot be resumed").level,
        Level::ERROR
    );
    assert!(
        matches!(
            s.app.stop.reason(),
            Some(Stop::Fatal(e)) if e.to_string().starts_with("cannot resume the output")
        ),
        "{:?}",
        s.app.stop.reason()
    );
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// The seat activates a session that is active already (libseat might send Enable twice):
/// nothing is activated, resumed or drawn. After a pause, the first activation counts
/// alone.
#[test]
fn a_second_activation_while_active_changes_nothing() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();

    s.activate();
    for _ in 0..10 {
        s.iterate(None);
    }
    let journal = s.journal.take();
    assert!(journal.is_empty(), "{journal:?}");
    assert_eq!(s.app.session.resumes(), 0);

    s.pause();
    s.activate();
    s.activate();
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::ChainResume
        ]
    );
    assert_eq!(s.app.session.resumes(), 1);
}

/// The TTY backend switches the VT through its seat and ends the session as asked; it sets
/// the heads' modes through the configurator (`heads`) and their power (`power`), and
/// refuses a head it does not drive.
#[test]
fn the_tty_backend_switches_the_vt_and_exits_as_asked() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.journal.take();

    s.app.switch_vt(3).expect("the seat switches");
    s.app.vt.fail_next_switches(1);
    let refused = s.app.switch_vt(4);

    assert_eq!(
        s.journal.take(),
        [TtyEntry::SwitchVt(3), TtyEntry::SwitchVt(4)]
    );
    assert!(
        matches!(refused, Err(ControlError::Refused(_))),
        "{refused:?}"
    );
    assert!(
        s.app.configure_outputs(ConfigureMode::Apply, &[]).is_ok(),
        "no step changes nothing"
    );
    assert!(matches!(
        s.app
            .set_power(HeadId(7), crate::output::configure::Power::Off),
        Err(ControlError::Configure(ConfigureError::UnknownHead(
            HeadId(7)
        )))
    ));
    assert!(!s.app.stop.is_stopping());

    s.app.request_exit();

    assert!(matches!(s.app.stop.reason(), Some(Stop::Requested)));
    s.end();
}

/// m2-plan O1: a color step reaches the output's HDR driver, which switches its color; one
/// for another head, or one the sink cannot show, is refused and changes nothing.
#[test]
fn the_tty_backend_sets_its_heads_color_through_the_hdr_driver() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();
    let hdr10 = DesiredColor::Hdr(ColorOverrides::default());

    let elsewhere = s.app.set_color(HeadId(7), hdr10);
    s.app
        .set_color(HeadId(dp2::CONNECTOR), hdr10)
        .expect("DP-2 takes PQ");
    s.until_app("the switch to HDR ends", |s| !s.head().hdr.held());

    assert!(
        matches!(
            elsewhere,
            Err(ControlError::Configure(ConfigureError::UnknownHead(
                HeadId(7)
            )))
        ),
        "{elsewhere:?}"
    );
    assert_eq!(*s.app.kms.written(), hdr());
    assert!(matches!(
        s.screen_format(),
        Fourcc::Xrgb2101010 | Fourcc::Argb2101010
    ));
    s.app
        .set_color(HeadId(dp2::CONNECTOR), DesiredColor::Sdr)
        .expect("SDR");
    s.until_app("the switch to SDR ends", |s| {
        !s.head().hdr.held() && *s.app.kms.written() == SDR
    });
    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{log:?}"
    );
}

/// `--tty-vt-roundtrip 2:200ms` whose switch the seat refuses: a warning, the switch is
/// not asked again, and the session goes on.
#[test]
fn a_failed_vt_switch_is_warned_and_not_asked_again() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--tty-vt-roundtrip", "2:200ms"]);
    s.app.vt.fail_next_switches(1);

    let ((), log) = capture(|| {
        s.until_app("the switch", |s| {
            s.journal.entries().contains(&TtyEntry::SwitchVt(2))
        });
        s.run_for(Duration::from_millis(600));
    });

    let switches = s
        .journal
        .take()
        .into_iter()
        .filter(|e| matches!(e, TtyEntry::SwitchVt(_)))
        .count();
    assert_eq!(switches, 1);
    assert_eq!(one_line(&log, "the VT switch failed").level, Level::WARN);
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
}

/// Vblank timestamps of the realtime clock (a driver without monotonic ones): one warning,
/// and each flip is timed by the session's monotonic clock when its event is handled.
#[test]
fn realtime_vblank_timestamps_are_warned_once_and_replaced_by_the_monotonic_clock() {
    const REALTIME: Duration = Duration::from_secs(1_800_000_000);
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let mut s = Session::start(&["--stats", path.to_str().expect("a UTF-8 path")]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.auto_flip = false;

    let mut handled = Vec::new();
    let ((), log) = capture(|| {
        for contents in [ShmContents::Zero, ShmContents::Pattern] {
            let queued = s.queued();
            client.attach_shm(toplevel, contents).expect("a commit");
            s.until(&mut client, "the frame is queued", |s, _| {
                s.queued() > queued
            });
            s.wait_for_the_gpu();
            let before = s.app.runtime.now();
            s.deliver_vblank(DrmEventTime::Realtime(SystemTime::UNIX_EPOCH + REALTIME));
            handled.push((before, s.app.runtime.now()));
        }
    });
    s.app.stop.stop(Stop::Requested);
    drop(client);
    s.exit(false, ValidationMode::On).expect("a clean exit");

    assert_eq!(
        one_line(&log, "vblank timestamps are not monotonic").level,
        Level::WARN
    );
    let lines = stats_lines(&path);
    let submitted: Vec<_> = lines
        .iter()
        .filter(|l| l.get("outcome").map(String::as_str) == Some("submitted"))
        .collect();
    let [.., first, second] = submitted[..] else {
        panic!("two flips at least: {lines:?}");
    };
    for (line, (before, after)) in [first, second].into_iter().zip(handled) {
        let t_frame_done: u128 = line["t_frame_done"].parse().expect("a time");
        let (before, after) = (
            before.since_origin().as_nanos(),
            after.since_origin().as_nanos(),
        );
        assert!(
            (before..=after).contains(&t_frame_done),
            "{t_frame_done} not in {before}..={after}: {line:?}"
        );
    }
}

/// The AMD machine (judgment-log 143.5, target/amd-tty's records): the start turns every
/// plane off, so each head's first frame is a modeset from planes without a framebuffer, and
/// amdgpu sends its event at once without a time (and sequence 0). That event flips the
/// first frame, which is timed by the session's clock when the event is handled (said once
/// at INFO); its stats line has no vblank sequence. The frames after it keep theirs.
#[test]
fn the_first_flip_completes_by_an_event_without_a_time() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let mut s = Session::start(&["--stats", path.to_str().expect("a UTF-8 path")]);
    s.auto_flip = false;
    assert!(s.flip_pending(), "the first frame, queued by the start");
    s.wait_for_the_gpu();

    let before = s.app.runtime.now();
    let ((), log) = capture(|| s.deliver_vblank(DrmEventTime::Monotonic(Duration::ZERO)));
    let after = s.app.runtime.now();

    assert!(!s.flip_pending(), "the first frame is flipped");
    assert!(s.journal.entries().contains(&TtyEntry::Flip));
    assert_eq!(
        one_line(&log, "a vblank without a timestamp; it is timed by now").level,
        Level::INFO
    );
    s.auto_flip = true;
    let mut client = s.connect();
    s.map_window(&mut client);
    s.app.stop.stop(Stop::Requested);
    drop(client);
    s.exit(false, ValidationMode::On).expect("a clean exit");

    let lines = stats_lines(&path);
    let submitted: Vec<_> = lines
        .iter()
        .filter(|l| l.get("outcome").map(String::as_str) == Some("submitted"))
        .collect();
    let [first, second, ..] = submitted[..] else {
        panic!("two flips at least: {lines:?}");
    };
    assert_eq!(first.get("modeset").map(String::as_str), Some("1"));
    assert_eq!(first.get("vblank_seq"), None, "{first:?}");
    let t_frame_done: u128 = first["t_frame_done"].parse().expect("a time");
    let (before, after) = (
        before.since_origin().as_nanos(),
        after.since_origin().as_nanos(),
    );
    assert!(
        (before..=after).contains(&t_frame_done),
        "{t_frame_done} not in {before}..={after}: {first:?}"
    );
    assert!(second.contains_key("vblank_seq"), "{second:?}");
}

/// A flip event without a time (judgment-log 143.5) tells the presentation feedback of the
/// frame it flips the time it is handled at, sequence 0 and no hardware clock (vsync and the
/// hardware's completion still).
#[test]
fn a_flip_event_without_a_time_presents_at_the_time_it_is_handled_without_the_hardware_clock() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.auto_flip = false;
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("a buffer commit");
    s.until(&mut client, "the frame is queued", |s, _| {
        s.queued() > queued
    });
    s.wait_for_the_gpu();

    let before = s.app.runtime.now().since_origin();
    s.deliver_vblank(DrmEventTime::Monotonic(Duration::ZERO));
    let after = s.app.runtime.now().since_origin();

    assert!(!s.flip_pending(), "the frame is flipped");
    s.until(&mut client, "the feedback is told", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    let Some(FeedbackEvent::Presented(presented)) = client.feedback_event(feedback) else {
        panic!("presented: {:?}", client.feedback_event(feedback));
    };
    assert_eq!(
        (presented.seq, presented.flags),
        (0, 0b101),
        "{presented:?}"
    );
    assert!(
        (before..=after).contains(&presented.time),
        "{presented:?} not in {before:?}..={after:?}"
    );
    s.auto_flip = true;
    s.end();
}

/// The AMD machine (judgment-log 143.5): the activation after a VT switch resets every plane,
/// so the resume's frame is a modeset from planes without a framebuffer, whose event comes at
/// once without a time: it flips the resume's frame (each VT switch back would otherwise end
/// the session 12 s later).
#[test]
fn the_resumes_flip_completes_by_an_event_without_a_time() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.pause();
    for _ in 0..5 {
        s.iterate(None);
    }
    s.auto_flip = false;

    let queued = s.queued();
    s.activate();
    s.until_app("the resume's frame is queued", |s| s.queued() > queued);
    assert!(
        s.journal
            .take()
            .contains(&TtyEntry::Queue { modeset: true }),
        "a modeset"
    );
    s.wait_for_the_gpu();
    s.deliver_vblank(DrmEventTime::Monotonic(Duration::ZERO));

    assert!(!s.flip_pending(), "the resume's frame is flipped");
    s.auto_flip = true;
    s.end();
}

#[test]
fn exit_while_paused_passes_the_census_check() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.auto_flip = false;
    let queued = s.queued();
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a commit");
    s.until(&mut client, "a frame is queued", |s, _| s.queued() > queued);

    s.pause();
    client
        .attach_shm(toplevel, ShmContents::Pattern)
        .expect("a commit while paused");
    for _ in 0..5 {
        s.iterate(Some(&mut client));
    }
    s.app.stop.stop(Stop::Requested);
    drop(client);
    assert_eq!(
        s.exit(true, ValidationMode::Fatal).expect("a clean exit"),
        ExitStatus::Success
    );
}

/// s6-media: a client still connected at the exit (the exit ends it, as it did mpv) whose
/// window inhibits idleness and whose commits wait for a fifo barrier passes the census
/// check, with the head on and a flip pending (the barrier waits for its vblank).
#[test]
fn an_inhibitor_and_held_commits_at_exit_pass_the_census_check() {
    inhibitor_and_held_commits_at_exit(true);
}

/// As [`an_inhibitor_and_held_commits_at_exit_pass_the_census_check`] with the head off (the
/// barrier waits for the fallback's tick).
#[test]
fn an_inhibitor_and_held_commits_at_exit_with_the_head_off_pass_the_census_check() {
    inhibitor_and_held_commits_at_exit(false);
}

fn inhibitor_and_held_commits_at_exit(head_on: bool) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    client.create_fifo(toplevel).expect("a fifo");
    client
        .inhibit_idle(ClientSurface::Toplevel(toplevel))
        .expect("an inhibitor");
    s.settle(&mut client);
    if head_on {
        s.auto_flip = false;
    } else {
        s.app
            .set_power(HeadId(dp2::CONNECTOR), Power::Off)
            .expect("powered off");
    }
    // The first commit sets a barrier, the second waits for it, the third behind it.
    for contents in [ShmContents::Zero, ShmContents::Pattern, ShmContents::Zero] {
        client.fifo(toplevel, true, true).expect("fifo requests");
        client.attach_shm(toplevel, contents).expect("a commit");
        s.iterate(Some(&mut client));
    }

    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{:?}",
        log.at_or_above(Level::ERROR)
    );
    drop(client);
}

/// The seat activates the session again while kokewm exits (the exit's dispatch): the
/// device is activated, nothing is resumed or drawn, and the exit pauses the device.
#[test]
fn a_session_event_during_exit_does_not_render() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();
    s.pause();
    let (seat, events) = channel::<SessionEvent>();
    s.event_loop
        .handle()
        .insert_source(events, |event, (), app: &mut TestApp| {
            if let ChannelEvent::Msg(event) = event {
                app.on_session(event);
            }
        })
        .expect("the seat's source");
    seat.send(SessionEvent::ActivateSession)
        .expect("the activation is sent");
    s.app.stop.stop(Stop::Requested);
    s.journal.take();

    let journal = s.journal.clone();
    assert_eq!(
        s.exit(true, ValidationMode::On).expect("a clean exit"),
        ExitStatus::Success
    );
    assert_eq!(
        journal.take(),
        [
            TtyEntry::KmsActivate,
            TtyEntry::CrtcOff(dp2::CRTC),
            TtyEntry::KmsPause
        ]
    );
}

#[test]
fn stats_lines_carry_vblank_seq_in_fence_modeset_and_gpu_done() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let mut s = Session::start(&["--stats", path.to_str().expect("a UTF-8 path")]);
    s.first_frame();
    let mut client = s.connect();
    s.map_window(&mut client);
    s.app.stop.stop(Stop::Requested);
    drop(client);
    s.exit(false, ValidationMode::On).expect("a clean exit");

    let lines = stats_lines(&path);
    let submitted: Vec<_> = lines
        .iter()
        .filter(|l| l.get("outcome").map(String::as_str) == Some("submitted"))
        .collect();
    assert!(submitted.len() >= 2, "{lines:?}");
    for (n, line) in submitted.iter().enumerate() {
        let seq = FIRST_VBLANK + u32::try_from(n).expect("few frames");
        assert_eq!(line.get("vblank_seq"), Some(&seq.to_string()), "{line:?}");
        assert_eq!(
            line.get("gpu_done").map(String::as_str),
            Some("1"),
            "{line:?}"
        );
        assert!(
            matches!(
                line.get("in_fence").map(String::as_str),
                Some("pending" | "signaled")
            ),
            "{line:?}"
        );
        let t_commit: u64 = line["t_commit"].parse().expect("a time");
        let t_frame_done: u64 = line["t_frame_done"].parse().expect("a time");
        assert!(t_frame_done >= t_commit, "{line:?}");
        let modeset = line.get("modeset").map(String::as_str);
        if n == 0 {
            assert_eq!(modeset, Some("1"), "the first commit is a modeset");
        } else {
            assert_eq!(modeset, None, "{line:?}");
        }
    }
}

/// A scanout chain that records, when it is dropped, whether the device was active then:
/// dropping Smithay's surface on an active device turns its CRTC off.
struct DropWatch<C> {
    chain: C,
    device: DeviceState,
    dropped_while_active: Rc<Cell<Option<bool>>>,
}

impl<C: ScanoutChain> ScanoutChain for DropWatch<C> {
    fn draw<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        flags: PlaneFlags,
    ) -> Result<DrawnFrame, ScanoutError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        self.chain.draw(r, elements, flags)
    }

    fn queue(&mut self) -> Result<Queued, ScanoutError> {
        self.chain.queue()
    }

    fn supports_async_page_flip(&self) -> bool {
        self.chain.supports_async_page_flip()
    }

    fn queue_with_async(&mut self, request_async: bool) -> Result<(Queued, bool), ScanoutError> {
        self.chain.queue_with_async(request_async)
    }

    fn flipped(&mut self) -> Result<bool, ScanoutError> {
        self.chain.flipped()
    }

    fn forget_contents(&mut self) {
        self.chain.forget_contents();
    }

    fn resume(&mut self) -> Result<(), ScanoutError> {
        self.chain.resume()
    }

    fn turn_off(&mut self) -> Result<(), ScanoutError> {
        self.chain.turn_off()
    }

    fn abandon_flip(&mut self) -> Result<(), ScanoutError> {
        self.chain.abandon_flip()
    }

    fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError> {
        self.chain.set_format(depth)
    }

    fn depth(&self) -> ScanoutDepth {
        self.chain.depth()
    }

    fn swapchain_format(&self) -> Option<Format> {
        self.chain.swapchain_format()
    }

    fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>> {
        self.chain.cursor_plane()
    }

    fn follow(&mut self, output: &Output) {
        self.chain.follow(output);
    }

    fn follows(&self, output: &Output) -> bool {
        self.chain.follows(output)
    }

    fn try_vrr(&mut self, on: bool) -> Result<VrrTry, ScanoutError> {
        self.chain.try_vrr(on)
    }

    fn next_vrr(&self) -> bool {
        self.chain.next_vrr()
    }

    fn vrr_change_pending(&self) -> bool {
        self.chain.vrr_change_pending()
    }

    fn vrr_in_modeset(&mut self, on: bool) -> Result<ModesetVrr, ScanoutError> {
        self.chain.vrr_in_modeset(on)
    }
}

impl<C> Drop for DropWatch<C> {
    fn drop(&mut self) {
        self.dropped_while_active.set(Some(self.device.is_active()));
    }
}

/// `--tty-check`'s `parts` whose chain is watched: the cell tells whether it was dropped
/// while the device (`device`, shared with the parts' chain and KMS device) was active.
#[expect(
    clippy::type_complexity,
    reason = "the parts of the check, and the watch"
)]
fn watch_chain_drop(
    parts: CheckParts<FakeScanout<HostAllocator>, FakeKms>,
    device: DeviceState,
) -> (
    CheckParts<DropWatch<FakeScanout<HostAllocator>>, FakeKms>,
    Rc<Cell<Option<bool>>>,
) {
    let dropped_while_active = Rc::new(Cell::new(None));
    let chain = parts.chain;
    let watched: ChainBuilder<DropWatch<FakeScanout<HostAllocator>>> = {
        let dropped_while_active = Rc::clone(&dropped_while_active);
        Box::new(move |output| {
            Ok(DropWatch {
                chain: chain(output)?,
                device,
                dropped_while_active,
            })
        })
    };
    let parts = CheckParts {
        chain: watched,
        vk: parts.vk,
        census: parts.census,
        output: parts.output,
        frame: parts.frame,
        kms: parts.kms,
    };
    (parts, dropped_while_active)
}

/// A session's exit drops the heads while the device is active (each DRM compositor turns
/// its CRTC off), then pauses the device, so that Smithay's drop of the device attempts no
/// write-back: it would commit every property read at the start, immutable ones included,
/// which the kernel refuses. The console comes back when the seat closes (logind).
#[test]
fn a_session_exit_turns_the_output_off_then_pauses_the_device() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&["--census-check"]);
    let journal = TtyJournal::new();
    let device = DeviceState::new();
    let (parts, _validation) = parts_on(
        &cfg,
        LIMITS,
        &journal,
        device.clone(),
        vec![test_head(MODE)],
    );
    let mut event_loop = EventLoop::try_new().expect("a loop");
    let mut app = TtyApp::start(&cfg, parts, event_loop.handle(), event_loop.get_signal())
        .expect("the TTY mode starts");
    app.stop.stop(Stop::Requested);
    journal.take();

    let status = app.exit(&mut event_loop, true, ValidationMode::Off);

    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    assert_eq!(
        journal.take(),
        [TtyEntry::CrtcOff(dp2::CRTC), TtyEntry::KmsPause],
        "the head's CRTC is turned off while the device is active, then the device paused"
    );
    assert!(!device.is_active(), "the device is left paused");
}

/// A start whose only head cannot be driven (here its scanout chain's TEST_ONLY commit
/// fails, also with implicit modifiers) drives no output and fails, and leaves the device
/// paused, so that Smithay's drop of the device attempts no write-back.
#[test]
fn a_start_whose_chain_fails_pauses_the_device() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&[]);
    let journal = TtyJournal::new();
    let device = DeviceState::new();
    let (mut parts, _validation) = parts_on(
        &cfg,
        LIMITS,
        &journal,
        device.clone(),
        vec![test_head(MODE)],
    );
    parts.chains = chains_then(parts.chains, |_, _| {
        Err(ScanoutError::Kms("the TEST_ONLY commit failed".into()))
    });
    let event_loop: EventLoop<'static, TestApp> = EventLoop::try_new().expect("a loop");

    let started = TtyApp::start(&cfg, parts, event_loop.handle(), event_loop.get_signal());

    let Err(error) = started else {
        panic!("the start fails");
    };
    assert_eq!(error.exit_code(), 1);
    assert!(
        error.to_string().starts_with("no output can be driven"),
        "{error}"
    );
    let create = |implicit| TtyEntry::CreateChain {
        connector: dp2::CONNECTOR,
        crtc: dp2::CRTC,
        implicit,
    };
    let off = TtyEntry::CrtcOff(dp2::CRTC);
    assert_eq!(
        journal.take(),
        [
            // The TEST passes; the chain of the prepared buffer is refused, and so is the
            // head one at a time, also with implicit modifiers (m5a-plan X2).
            TtyEntry::TestConfiguration { refused: None },
            create(false),
            off,
            create(false),
            off,
            create(true),
            off,
            TtyEntry::KmsPause,
        ]
    );
    assert!(!device.is_active(), "the device is left paused");
}

/// An HDR start that fails once the HDR state is written (KMS refuses every first frame, also
/// with implicit modifiers, and those of the last head in SDR) leaves the SDR default written
/// as it pauses the device.
#[test]
fn a_start_that_fails_after_writing_hdr_restores_the_sdr_default_before_the_pause() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&["--tty-hdr", "on"]);
    let journal = TtyJournal::new();
    let device = DeviceState::new();
    let (mut parts, _validation) = parts_on(
        &cfg,
        LIMITS,
        &journal,
        device.clone(),
        vec![test_head(MODE)],
    );
    let color = parts.kms.color_kms();
    parts.chains = chains_then(parts.chains, |_, mut chain| {
        chain.fail_next_queue(CommitFailure::Kms);
        Ok(chain)
    });
    let event_loop: EventLoop<'static, TestApp> = EventLoop::try_new().expect("a loop");

    let started = TtyApp::start(&cfg, parts, event_loop.handle(), event_loop.get_signal());

    let Err(error) = started else {
        panic!("the start fails");
    };
    assert_eq!(error.exit_code(), 1);
    let entries = journal.take();
    // After the start's TEST and its chain (m5a-plan X2).
    assert_eq!(entries[2], TtyEntry::ColorApply(hdr()), "{entries:?}");
    let last = entries.iter().rev().find_map(|entry| match entry {
        TtyEntry::ColorApply(color) => Some(color),
        _ => None,
    });
    assert_eq!(last, Some(&SDR), "{entries:?}");
    assert_eq!(entries.last(), Some(&TtyEntry::KmsPause), "{entries:?}");
    assert!(!device.is_active(), "the device is left paused");
    let color = color.borrow();
    assert_eq!(color.value(dp2::CONNECTOR, dp2::COLORSPACE), Some(0));
    assert_eq!(color.value(dp2::CONNECTOR, dp2::MAX_BPC), Some(8));
    assert!(color.owned_blobs().is_empty());
}

/// A session showing HDR that ends by its exit turns the output off, writes the SDR
/// default back, then pauses the device; the metadata blob is gone before the census check
/// (which counts it).
#[test]
fn a_session_exit_while_showing_hdr_restores_the_sdr_default_then_pauses() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();
    let color = s.app.kms.color_kms();
    s.app.kms.apply(&hdr()).expect("HDR is written");
    s.app.stop.stop(Stop::Requested);
    let journal = s.journal.clone();
    journal.take();

    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));

    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    assert_eq!(
        journal.take(),
        [
            TtyEntry::CrtcOff(dp2::CRTC),
            TtyEntry::ColorApply(SDR),
            TtyEntry::KmsPause
        ]
    );
    assert_eq!(one_line(&log, "color restore ok").level, Level::INFO);
    let color = color.borrow();
    assert_eq!(color.value(dp2::CONNECTOR, dp2::COLORSPACE), Some(0));
    assert!(color.owned_blobs().is_empty());
}

/// The seat paused the session (logind took the DRM master) while HDR was shown, and the
/// session ends: no color commit is attempted, the lost session is logged, and nothing
/// touches the paused fd (B3-05, M3-0 Z16): the blob is left to the fd's close, uncounted,
/// so the census check passes.
#[test]
fn an_exit_while_paused_after_hdr_commits_no_color_and_passes_the_census_check() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();
    let color = s.app.kms.color_kms();
    s.app.kms.apply(&hdr()).expect("HDR is written");
    s.pause();
    let commits = color.borrow().commits().len();
    s.app.stop.stop(Stop::Requested);

    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));

    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    assert_eq!(color.borrow().commits().len(), commits, "no color commit");
    assert_eq!(
        one_line(&log, "color restore skipped: session paused").level,
        Level::INFO
    );
    assert!(
        color.borrow().calls_while_paused().is_empty(),
        "{:?}",
        color.borrow().calls_while_paused()
    );
    assert_eq!(
        color.borrow().owned_blobs().len(),
        1,
        "left to the fd's close"
    );
}

/// The display target's event sources cannot be added to the loop once the session has
/// started: the session ends through the exit (the summary line, exit code 1), which pauses
/// the device.
#[test]
fn a_failure_to_add_the_event_sources_ends_the_session_through_the_exit() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&[]);
    let s = Session::start(&[]);
    let Session {
        mut event_loop,
        app,
        journal,
        ..
    } = s;

    let (status, log) = capture(|| {
        app.run_session(&mut event_loop, &cfg, no_signals(), |_| {
            Err(
                LaunchErrorKind::EventLoop(calloop::Error::IoError(io::Error::other(
                    "no room for another source",
                )))
                .into(),
            )
        })
    });

    let error = status.expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
    assert_eq!(one_line(&log, "the session failed").level, Level::ERROR);
    assert_eq!(one_line(&log, "exit").field("status"), Some("1"));
    assert_eq!(
        journal.take(),
        [
            // The start's configuration is TESTed first (m5a-plan X2).
            TtyEntry::TestConfiguration { refused: None },
            TtyEntry::CreateChain {
                connector: dp2::CONNECTOR,
                crtc: dp2::CRTC,
                implicit: false
            },
            TtyEntry::ColorApply(SDR),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::CrtcOff(dp2::CRTC),
            TtyEntry::KmsPause
        ],
        "the start's head and first frame, then the exit's head turned off and pause"
    );
}

/// A stop signal that came before the display target's event sources failed to be added is
/// handled by the exit, instead of ending kokewm with the signal's default action before
/// the exit: the stop's sources are in the loop before anything else can fail. SIGWINCH
/// stands in for SIGTERM: its default action is harmless should the exit miss it.
#[test]
fn a_signal_before_a_failure_to_add_the_event_sources_is_handled_by_the_exit() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&[]);
    let s = Session::start(&[]);
    let Session {
        mut event_loop,
        app,
        journal,
        ..
    } = s;
    let signals = SessionSignals::new(Signals::new(&[Signal::SIGWINCH]).expect("a signal source"));
    raise(nix::sys::signal::Signal::SIGWINCH).expect("the signal is raised on this thread");

    let (status, log) = capture(|| {
        app.run_session(&mut event_loop, &cfg, signals, |_| {
            Err(
                LaunchErrorKind::EventLoop(calloop::Error::IoError(io::Error::other(
                    "no room for another source",
                )))
                .into(),
            )
        })
    });

    assert_eq!(status.expect_err("the session failed").exit_code(), 1);
    assert_eq!(one_line(&log, "exiting on a signal").level, Level::INFO);
    assert_eq!(one_line(&log, "exit").field("status"), Some("1"));
    assert_eq!(
        journal.take(),
        [
            // The start's configuration is TESTed first (m5a-plan X2).
            TtyEntry::TestConfiguration { refused: None },
            TtyEntry::CreateChain {
                connector: dp2::CONNECTOR,
                crtc: dp2::CRTC,
                implicit: false
            },
            TtyEntry::ColorApply(SDR),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::CrtcOff(dp2::CRTC),
            TtyEntry::KmsPause
        ],
        "the start's head and first frame, then the exit's head turned off and pause"
    );
}

/// The socket cannot be bound (its directory does not exist) once the session has started:
/// the session ends through the exit, which pauses the device.
#[test]
fn a_failed_listen_ends_the_session_through_the_exit() {
    let _slot = GpuSlot::acquire();
    let args = ["--socket", "kokewm-no-such-directory/wayland-tty-test"];
    let cfg = config(&args);
    let s = Session::start(&args);
    let Session {
        mut event_loop,
        app,
        journal,
        ..
    } = s;

    let (status, log) =
        capture(|| app.run_session(&mut event_loop, &cfg, no_signals(), |_| Ok(())));

    let error = status.expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
    assert_eq!(one_line(&log, "the session failed").level, Level::ERROR);
    assert_eq!(one_line(&log, "exit").field("status"), Some("1"));
    assert_eq!(
        journal.take(),
        [
            // The start's configuration is TESTed first (m5a-plan X2).
            TtyEntry::TestConfiguration { refused: None },
            TtyEntry::CreateChain {
                connector: dp2::CONNECTOR,
                crtc: dp2::CRTC,
                implicit: false
            },
            TtyEntry::ColorApply(SDR),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::CrtcOff(dp2::CRTC),
            TtyEntry::KmsPause
        ],
        "the start's head and first frame, then the exit's head turned off and pause"
    );
}

/// `--tty-check` draws one frame into the scanout chain, queues nothing, and pauses the
/// device before dropping what it drew with, then passes the exit checks.
#[test]
fn tty_check_draws_one_frame_without_queueing_and_pauses_the_device() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&["--tty-check", "--census-check"]);
    let journal = TtyJournal::new();
    let device = DeviceState::new();
    let (parts, _validation) = check_parts(&cfg, &journal, device.clone());
    let color = parts.kms.color_kms();
    let (parts, dropped_while_active) = watch_chain_drop(parts, device);

    let (status, log) = capture(|| check_scanout(&cfg, parts, no_signals()));

    assert_eq!(status.expect("a clean check"), ExitStatus::Success);
    assert_eq!(
        journal.take(),
        [TtyEntry::Draw { full: true }, TtyEntry::KmsPause]
    );
    assert!(color.borrow().commits().is_empty(), "no color is written");
    assert_eq!(
        dropped_while_active.get(),
        Some(false),
        "the chain is dropped once the device is paused"
    );
    let exit = one_line(&log, "exit");
    assert_eq!(exit.field("status"), Some("0"));
    assert_eq!(exit.field("census"), Some("ok"));
}

/// `--tty-check` whose TEST_ONLY commit fails: Smithay dropped the surface while the device
/// was active, which turned its CRTC off. The device is paused all the same (its drop would
/// only attempt a write-back the kernel refuses; the console comes back when the seat
/// closes). The check fails (exit code 1).
#[test]
fn a_tty_check_whose_test_commit_fails_pauses_the_device() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&["--tty-check"]);
    let journal = TtyJournal::new();
    let (mut parts, _validation) = check_parts(&cfg, &journal, DeviceState::new());
    parts.chain = Box::new(|_| Err(ScanoutError::Kms("the TEST_ONLY commit failed".into())));

    let error = check_scanout(&cfg, parts, no_signals()).expect_err("the check fails");

    assert_eq!(error.exit_code(), 1);
    assert_eq!(journal.take(), [TtyEntry::KmsPause]);
}

/// A stop signal that came during `--tty-check` (blocked since the start) is handled by the
/// check's exit, as a session's would be, instead of ending kokewm with the signal's default
/// action once its source is dropped. SIGWINCH stands in for SIGTERM: its default action is
/// harmless should the check miss it.
#[test]
fn a_signal_during_the_tty_check_is_handled_by_its_exit() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&["--tty-check"]);
    let journal = TtyJournal::new();
    let (parts, _validation) = check_parts(&cfg, &journal, DeviceState::new());
    let signals = SessionSignals::new(Signals::new(&[Signal::SIGWINCH]).expect("a signal source"));
    raise(nix::sys::signal::Signal::SIGWINCH).expect("the signal is raised on this thread");

    let (status, log) = capture(|| check_scanout(&cfg, parts, signals));

    assert_eq!(status.expect("a clean check"), ExitStatus::Success);
    assert_eq!(one_line(&log, "exiting on a signal").level, Level::INFO);
    assert_eq!(one_line(&log, "exit").field("status"), Some("0"));
    assert_eq!(
        journal.take(),
        [TtyEntry::Draw { full: true }, TtyEntry::KmsPause]
    );
}

/// M1b G3b, without `--debug-*` flags: an idle output draws its first frame and the redraw
/// its publishing asks for (`first_frame_alone`), and then nothing more: no frame is queued,
/// drawn or asked for.
#[test]
fn without_debug_flags_an_idle_output_draws_nothing_more() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let (queued, counts) = (s.queued(), debug_frames_counts(&mut s));
    let once = Asks {
        damaged: 1,
        scene: 1,
        ..Asks::default()
    };
    assert_eq!(counts.asks, once, "the published output's redraw alone");
    assert_eq!(queued, 2, "the first frame and that redraw");

    s.run_for(Duration::from_millis(150));

    let now = debug_frames_counts(&mut s);
    assert_eq!((now.asks, now.attempts), (counts.asks, counts.attempts));
    assert_eq!(s.queued(), queued, "nothing more");
    assert!(s.journal.take().is_empty());
    s.end();
}

/// M1b G3b: a debug scene that moves (the moving inverted rectangle, over a still one and
/// the HDR pattern, with a GPU delay) is drawn every refresh without any client, and the
/// session still exits cleanly: the census is back (the overlays' textures and backdrops
/// are freed) and the validation is silent.
#[test]
fn a_moving_debug_scene_is_drawn_every_refresh_and_exits_cleanly() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[
        "--census-check",
        "--debug-invert-moving",
        "64,48",
        "--debug-invert",
        "8,8,40,30",
        "--debug-hdr-pattern",
        "--debug-gpu-delay",
        "1",
    ]);
    s.first_frame();
    let queued = s.queued();

    s.run_for(Duration::from_millis(300));

    assert!(
        s.queued() >= queued + 5,
        "{} frames in 300 ms",
        s.queued() - queued
    );
    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    assert_eq!(one_line(&log, "exit").field("census"), Some("ok"));
}

/// M1b G3b: a moving debug scene does not wake the loop while the session is paused (its
/// timer is let go once it fires), and moves again once the session is active.
#[test]
fn a_moving_debug_scene_sleeps_while_the_session_is_paused() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--debug-invert-moving", "64,48"]);
    s.first_frame();
    assert!(s.app.animation_timer.is_armed(), "the scene moves");

    s.pause();
    s.run_for(DebugScene::TICK * 3);
    assert!(!s.app.animation_timer.is_armed(), "no wakeups while paused");

    let queued = s.queued();
    s.activate();
    assert!(s.app.animation_timer.is_armed(), "moving again");
    s.until_app("the scene is drawn again", |s| s.queued() >= queued + 3);
    s.end();
}

/// M1b G3b: `--debug-gpu-delay 40` holds every frame back on the GPU. A moving scene draws
/// a frame every refresh; from just before the loop iteration that draws one to the GPU's
/// completion of it takes at least half of the 40 ms (the GPU may be faster than G2's
/// measured rate, never twice as fast, as in koke-render's delay test), where such an
/// iteration and its frame alone take a few milliseconds.
#[test]
fn a_gpu_delay_holds_every_frame_back() {
    const FRAMES: usize = 3;
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--debug-invert-moving", "64,48", "--debug-gpu-delay", "40"]);
    s.first_frame();
    s.auto_flip = false;

    let mut took = Vec::new();
    for _ in 0..FRAMES {
        if s.flip_pending() {
            s.flip();
        }
        let queued = s.queued();
        let started = (0..MAX_ITERATIONS)
            .find_map(|_| {
                let before = MonotonicClock.now();
                s.iterate(None);
                (s.queued() > queued).then_some(before)
            })
            .expect("the next frame is queued");
        s.wait_for_the_gpu();
        took.push(since(started));
    }

    assert!(
        took.iter().all(|t| *t >= Duration::from_millis(2)),
        "from the drawing iteration to the GPU's completion: {took:?}"
    );
    s.end();
}

/// M1b G4, the L3 part (what S4's `delay` run checks on the display): with every frame held
/// back on the GPU (`--debug-gpu-delay 25`, the moving rectangle drawn every refresh), each
/// frame goes to KMS with its fence still pending, and the display, which waits for that
/// fence as KMS waits for an IN_FENCE_FD, flips it once the GPU is done. Every flipped
/// frame's stats line says so: `in_fence=pending`, `gpu_done=1`, and its flip at least half
/// the delay after its commit (the GPU may be faster than G2's measured rate, never twice
/// as fast).
#[test]
fn a_delayed_frame_is_done_on_the_gpu_before_its_flip() {
    const FRAMES: usize = 4;
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let stats = path.to_str().expect("a UTF-8 path");
    let mut s = Session::start(&[
        "--debug-invert-moving",
        "64,48",
        "--debug-gpu-delay",
        "25",
        "--stats",
        stats,
    ]);
    s.first_frame();
    let queued = s.queued();
    s.until_app("delayed frames are drawn and flipped", |s| {
        s.queued() > queued + FRAMES
    });
    s.end();

    let flipped: Vec<_> = stats_lines(&path)
        .into_iter()
        .filter(|line| line.contains_key("vblank_seq"))
        .collect();
    assert!(flipped.len() > FRAMES, "{flipped:?}");
    let mut commit_to_flip = Vec::new();
    for line in &flipped {
        assert_eq!(
            line.get("in_fence").map(String::as_str),
            Some("pending"),
            "{line:?}"
        );
        assert_eq!(
            line.get("gpu_done").map(String::as_str),
            Some("1"),
            "{line:?}"
        );
        let t_commit: u64 = line["t_commit"].parse().expect("a time");
        let t_frame_done: u64 = line["t_frame_done"].parse().expect("a time");
        let took = Duration::from_nanos(t_frame_done.saturating_sub(t_commit));
        assert!(took >= Duration::from_millis(2), "{line:?}");
        commit_to_flip.push(took);
    }
    // What a 25 ms delay takes on this GPU (seen with `--no-capture`): the flip comes at the
    // first loop iteration after the GPU is done, up to a 2 ms dispatch later.
    eprintln!("commit to flip with --debug-gpu-delay 25: {commit_to_flip:?}");
}

/// The blocking color commits of `color` that wrote BT2020_RGB.
fn hdr_commits(color: &std::cell::RefCell<crate::testkit::fake_color_kms::FakeColorKms>) -> usize {
    color
        .borrow()
        .commits()
        .iter()
        .filter(|(mode, writes)| {
            *mode == CommitMode::Blocking
                && writes
                    .iter()
                    .any(|w| w.property == dp2::COLORSPACE && w.value == dp2::BT2020_RGB)
        })
        .count()
}

/// M1b T3: `--tty-hdr on` writes the connector's HDR state before anything else, makes the
/// chain 10-bit, and the first commit is the modeset of a 10-bit frame drawn with the PQ
/// encode (validated). The exit writes the SDR default back.
#[test]
fn an_hdr_session_writes_its_color_first_and_scans_out_10_bits() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--tty-hdr", "on", "--census-check"]);
    s.until_app("the first frame is flipped", |s| {
        s.journal.entries().contains(&TtyEntry::Flip)
    });

    let entries = s.journal.take();
    assert_eq!(
        entries[..7],
        [
            // The start's configuration is TESTed first (m5a-plan X2).
            TtyEntry::TestConfiguration { refused: None },
            TtyEntry::CreateChain {
                connector: dp2::CONNECTOR,
                crtc: dp2::CRTC,
                implicit: false
            },
            TtyEntry::ColorApply(hdr()),
            TtyEntry::SetFormat(ScanoutDepth::Bits10),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip,
        ]
    );
    assert!(matches!(
        s.screen_format(),
        Fourcc::Xrgb2101010 | Fourcc::Argb2101010
    ));
    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{log:?}"
    );
    assert_eq!(one_line(&log, "color restore ok").level, Level::INFO);
    assert_eq!(one_line(&log, "exit").field("census"), Some("ok"));
}

/// M1b T3: the schedule switches to HDR and back on the real GPU; the second switch's first
/// frame and its retry are refused (`--debug-fail-hdr-first-frame 2`), so it rolls back to
/// HDR, which the session goes on drawing (S4's `hdr-rollback`), and it exits cleanly.
#[test]
fn toggles_switch_the_color_and_a_refused_first_frame_rolls_back() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("stats.log");
    let stats = path.to_str().expect("a UTF-8 path");
    let mut s = Session::start(&[
        "--tty-hdr-toggle",
        "20s,40s",
        "--debug-fail-hdr-first-frame",
        "2",
        "--stats",
        stats,
        "--census-check",
    ]);
    s.first_frame_alone();
    let (counted, queued) = (debug_frames_counts(&mut s), s.queued());

    let ((), log) = capture(|| {
        s.come_to_toggle(Duration::from_secs(20));
        s.until_app("the switch to HDR is done", |s| {
            *s.app.kms.written() == hdr() && !s.head().hdr.held() && !s.flip_pending()
        });
        assert!(s.app.hdr_timer.is_armed(), "for the next toggle");
        s.come_to_toggle(Duration::from_secs(40));
        s.until_app("the refused switch is rolled back", |s| {
            debug_frames_counts(s).attempts.failed == counted.attempts.failed + 2
                && !s.head().hdr.held()
                && !s.flip_pending()
        });
    });

    // Judgment-log 146.3: the head counts the two refused frames (the second switch's first
    // frame and its retry) as failed attempts, and each frame the chain queued as submitted.
    let now = debug_frames_counts(&mut s);
    assert_eq!(now.output_id, counted.output_id, "the same head");
    assert_eq!(now.attempts.failed - counted.attempts.failed, 2);
    assert_eq!(
        now.attempts.submitted - counted.attempts.submitted,
        (s.queued() - queued) as u64
    );
    let done = log.lines(SWITCH_DONE);
    assert_eq!(done.len(), 2, "{log:?}");
    // The driver answers and logs the refusals of its frames: the run's one WARN is the
    // rollback's (what S4's `hdr-rollback` allows), and the retry is a designed path.
    let warned: Vec<_> = log
        .at_or_above(Level::WARN)
        .iter()
        .map(|e| (e.message.as_str(), e.field("step")))
        .collect();
    assert_eq!(
        warned,
        [(STEP_FAILED, Some("first_frame"))],
        "{:?}",
        log.at_or_above(Level::WARN)
    );
    assert_eq!(one_line(&log, FIRST_FRAME_RETRY).level, Level::INFO);
    assert_eq!(done[0].field("shows"), Some("hdr"));
    assert_eq!(done[0].field("first_frame"), Some("flip"));
    assert_eq!(done[1].field("to"), Some("sdr"));
    assert_eq!(done[1].field("first_frame"), Some("refused"));
    assert_eq!(done[1].field("rolled_back"), Some("true"));
    assert_eq!(done[1].field("shows"), Some("hdr"));
    assert_eq!(one_line(&log, INJECTED_FIRST_FRAME).field("n"), Some("2"));
    assert!(!s.head().hdr.held());
    assert_eq!(*s.app.kms.written(), hdr());
    assert!(matches!(
        s.screen_format(),
        Fourcc::Xrgb2101010 | Fourcc::Argb2101010
    ));
    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{log:?}"
    );
    assert_eq!(one_line(&log, "color restore ok").level, Level::INFO);
    let modesets = stats_lines(&path)
        .iter()
        .filter(|line| line.get("modeset").map(String::as_str) == Some("1"))
        .count();
    assert_eq!(
        modesets, 1,
        "the first frame only: within the session the retry's reset_state makes no modeset \
         due, and the rollback's frame flips as any frame (S4's hdr-rollback)"
    );
}

/// The one head's counts as `debug frames` tells them (judgment-log 146.3).
fn debug_frames_counts(s: &mut Session) -> koke_ipc::reply::OutputCounts {
    let koke_ipc::Response::Ok(payload) =
        crate::app::ipc::answer(&mut s.app, koke_ipc::Request::DebugFrames)
    else {
        panic!("debug frames answers");
    };
    let frames: koke_ipc::reply::Frames =
        koke_ipc::reply::decode(payload).expect("the documented reply");
    let [output] = &frames.outputs[..] else {
        panic!("one output: {frames:?}");
    };
    output.counts.expect("the head's counts")
}

/// M1b T3: the switch's Apply finds the DRM master gone (EACCES), then the seat pauses the
/// session; the resume completes the switch, with HDR applied once (by the activation),
/// and the census after the resume does not count the metadata blob the switch made.
#[test]
fn an_apply_without_the_master_completes_on_resume_with_hdr_applied_once() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--tty-hdr-toggle", "100ms", "--census-check"]);
    s.first_frame();
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::ACCESS);
    s.until_app("the switch finds the master gone", |s| {
        s.journal.entries().contains(&TtyEntry::ColorApply(hdr()))
    });
    assert!(s.head().hdr.held());
    s.pause();
    for _ in 0..5 {
        s.iterate(None);
    }

    let ((), log) = capture(|| {
        let queued = s.queued();
        s.activate();
        s.until_app("the resume's frame is queued", |s| s.queued() > queued);
        s.until_app("the resume's frame is flipped", |s| !s.flip_pending());
        s.until_app("the census is compared", |s| {
            s.app.session.deadline().is_none()
        });
    });

    assert_eq!(hdr_commits(&color), 1, "HDR is applied once");
    assert!(!s.head().hdr.held());
    assert_eq!(*s.app.kms.written(), hdr());
    let census = one_line(&log, "census after resume");
    assert_eq!(census.field("changes"), Some("[]"));
    assert_eq!(census.field("color_changed"), Some("true"));
    assert!(matches!(
        s.screen_format(),
        Fourcc::Xrgb2101010 | Fourcc::Argb2101010
    ));
    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{log:?}"
    );
}

/// H1-5 (J-10122; W8): the first frame of a switch to HDR fails to render for want of fds,
/// and so do the retries the head's pacing makes of it: the switch keeps its step (no retry
/// with the whole state, no rollback) and the session goes on; once a retry renders, the
/// switch completes, HDR applied once.
#[test]
fn a_switchs_first_frame_failing_for_want_of_fds_is_retried_until_it_shows() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();
    let color = s.app.kms.color_kms();

    let ((), log) = capture(|| {
        let queued = s.queued();
        s.app
            .set_color(
                HeadId(dp2::CONNECTOR),
                DesiredColor::Hdr(ColorOverrides::default()),
            )
            .expect("DP-2 takes PQ");
        s.until_app("the black frame is queued", |s| {
            s.head().hdr.held() && s.queued() > queued && s.flip_pending()
        });
        let drawn = s.chain().drawn_flags().len();
        s.chain().fail_draws(Some(DrawFailure::OutOfFds));
        s.until_app("the first frame and two retries failed", |s| {
            s.chain().drawn_flags().len() >= drawn + 3
        });
        assert!(s.head().hdr.step_waits());
        s.chain().fail_draws(None);
        s.until_app("the switch to HDR ends", |s| !s.head().hdr.held());
    });

    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    assert!(log.lines(FIRST_FRAME_RETRY).is_empty(), "{log:?}");
    assert!(log.lines(STEP_FAILED).is_empty(), "{log:?}");
    assert!(log.lines(ROLLBACK_FAILED).is_empty(), "{log:?}");
    let waits = log.lines(super::hdr::FRAME_WAITS);
    assert!(waits.len() >= 3, "{waits:?}");
    assert_eq!(
        one_line(
            &log,
            "presenting fails: kokeWM is out of open files; retrying"
        )
        .level,
        Level::WARN
    );
    let done = one_line(&log, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("false"));
    assert_eq!(*s.app.kms.written(), hdr());
    assert_eq!(hdr_commits(&color), 1, "HDR is applied once");
    assert!(matches!(
        s.screen_format(),
        Fourcc::Xrgb2101010 | Fourcc::Argb2101010
    ));
    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{log:?}"
    );
}

/// The black frame of a switch and the first frame of its new color find every submission slot
/// of the GPU in flight, to HDR and back: each is presented again until the GPU has room, and
/// the switch completes, without a refusal or a rollback.
#[test]
fn a_switchs_frames_that_find_the_gpu_busy_are_retried_until_they_show() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--census-check"]);
    s.first_frame();

    let ((), log) = capture(|| {
        for color in [
            DesiredColor::Hdr(ColorOverrides::default()),
            DesiredColor::Sdr,
        ] {
            for frame in ["the black frame", "the first frame"] {
                let drawn = s.chain().drawn_flags().len();
                s.chain().fail_draws(Some(DrawFailure::GpuBusy));
                if frame == "the black frame" {
                    s.app
                        .set_color(HeadId(dp2::CONNECTOR), color)
                        .expect("DP-2 takes the color");
                }
                s.until_app(frame, |s| s.chain().drawn_flags().len() >= drawn + 3);
                assert!(s.head().hdr.step_waits(), "{frame} of {color:?}");
                let queued = s.queued();
                s.chain().fail_draws(None);
                s.until_app("the frame is queued", |s| s.queued() > queued);
            }
            s.until_app("the switch ends", |s| !s.head().hdr.held());
        }
    });

    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    for refused in [FIRST_FRAME_RETRY, STEP_FAILED, ROLLBACK_FAILED] {
        assert!(log.lines(refused).is_empty(), "{refused}: {log:?}");
    }
    let done = log.lines(SWITCH_DONE);
    assert_eq!(done.len(), 2, "{done:?}");
    assert!(
        done.iter()
            .all(|line| line.field("rolled_back") == Some("false")),
        "{done:?}"
    );
    assert_eq!(s.screen_format(), Fourcc::Xrgb8888);
    s.end();
}

/// W8-R3#3(b) (J-11489): the first switch's first frame and its retry are refused, and the
/// rollback's SetFormat fails once for want of fds (EMFILE): the rollback keeps its step, the
/// head's pacing retries it as a present that failed for want of fds, and the switch ends
/// rolled back with the session going on (it ended with exit code 4 before).
#[test]
fn a_rollbacks_setformat_failing_for_want_of_fds_is_retried_by_the_pacing() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[
        "--tty-hdr-toggle",
        "100ms",
        "--debug-fail-hdr-first-frame",
        "1",
        "--census-check",
    ]);
    s.first_frame();
    s.chain()
        .script_set_formats([None, Some(CommitFailure::Errno(Errno::MFILE))]);

    let ((), log) = capture(|| {
        s.until_app("the switch starts", |s| s.head().hdr.held());
        s.until_app("the switch ends", |s| !s.head().hdr.held());
    });

    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    assert!(log.lines(ROLLBACK_FAILED).is_empty(), "{log:?}");
    assert_eq!(one_line(&log, SET_FORMAT_WAITS).level, Level::DEBUG);
    assert_eq!(
        one_line(
            &log,
            "presenting fails: kokeWM is out of open files; retrying"
        )
        .level,
        Level::WARN
    );
    let done = one_line(&log, SWITCH_DONE);
    assert_eq!(done.field("first_frame"), Some("refused"));
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("shows"), Some("sdr"));
    assert_eq!(s.screen_format(), Fourcc::Xrgb8888);
    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{log:?}"
    );
}

/// M1b T3: an HDR → SDR switch whose scanout format KMS refuses, and whose rollback to HDR
/// does not take (KMS keeps max bpc at 8): the session ends with exit code 4, and the guard
/// writes the SDR default as it lets the device go.
#[test]
fn a_failed_rollback_ends_the_session_with_exit_code_4_and_restores_sdr() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--tty-hdr", "on", "--tty-hdr-toggle", "100ms"]);
    s.first_frame();
    let color = s.app.kms.color_kms();
    s.chain().fail_next_set_format(CommitFailure::Kms);
    color
        .borrow_mut()
        .keep_value(dp2::CONNECTOR, dp2::MAX_BPC, 8);

    let ((), log) = capture(|| {
        s.until_app("the session stops", |s| s.app.stop.is_stopping());
    });
    let (status, released) = capture(|| s.exit(false, ValidationMode::Fatal));

    assert_eq!(one_line(&log, ROLLBACK_FAILED).level, Level::ERROR);
    let status = status.expect("an exit");
    assert_eq!(status, ExitStatus::PresentFailed);
    assert_eq!(status.code(), 4);
    assert_eq!(one_line(&released, "color restore ok").level, Level::INFO);
    let color = color.borrow();
    assert_eq!(color.value(dp2::CONNECTOR, dp2::COLORSPACE), Some(0));
    assert!(color.owned_blobs().is_empty());
}

/// M1b T3: once the switch's Apply found the DRM master gone, the output stays held until
/// the pause: a scene that moves (drawn every refresh otherwise) draws nothing.
#[test]
fn nothing_is_drawn_between_a_lost_apply_and_the_pause() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[
        "--debug-invert-moving",
        "64,48",
        "--tty-hdr-toggle",
        "100ms",
    ]);
    s.first_frame();
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::ACCESS);
    s.until_app("the switch finds the master gone", |s| {
        s.journal.entries().contains(&TtyEntry::ColorApply(hdr()))
    });
    s.journal.take();

    s.run_for(Duration::from_millis(100));

    let entries = s.journal.take();
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, TtyEntry::Draw { .. } | TtyEntry::Queue { .. })),
        "{entries:?}"
    );
    assert!(s.head().hdr.held());
    s.pause();
    s.end();
}

/// M1b T3: KMS refuses the HDR state an activation writes (another session left the
/// connector SDR, so it is committed again): the activation is retried with SDR, and the
/// output resumes in SDR (8 bits, the SDR plan) without a disagreement.
#[test]
fn an_activation_whose_hdr_state_kms_refuses_is_retried_with_sdr() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&["--tty-hdr", "on"]);
    s.first_frame_alone();
    s.pause();
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .set_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);

    let ((), log) = capture(|| {
        let queued = s.queued();
        s.activate();
        s.until_app("the resume's frame is queued", |s| s.queued() > queued);
        s.until_app("the resume's frame is flipped", |s| !s.flip_pending());
    });

    assert_eq!(
        one_line(
            &log,
            "the desired color cannot be written; activating with SDR"
        )
        .level,
        Level::WARN
    );
    assert!(
        log.at_or_above(Level::ERROR).is_empty(),
        "{:?}",
        log.at_or_above(Level::ERROR)
    );
    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::KmsReset,
            TtyEntry::ChainResume,
            TtyEntry::SetFormat(ScanoutDepth::Bits8),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip,
        ]
    );
    assert_eq!(*s.app.kms.written(), SDR);
    assert_eq!(color.borrow().value(dp2::CONNECTOR, dp2::MAX_BPC), Some(8));
    assert_eq!(s.screen_format(), Fourcc::Xrgb8888);
    assert_eq!(*s.head().output.encode(), OutputColor::Sdr.encode_plan());
    s.end();
}
