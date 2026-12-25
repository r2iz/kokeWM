// SPDX-License-Identifier: GPL-3.0-or-later
//! The HDR driver on the fakes (L2): a 64x48 output on the fake scanout chain (memfd
//! buffers of XR24 and XR30) behind the injecting decorator, the recording renderer and
//! the fake scene, and DP-2's fake KMS device, sharing one journal and one device state.
//! The tests deliver the flips, pauses and resumes as the app does.

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::Duration;

use koke_color::{Nits, OutputColor};
use koke_geom::{OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_resource::census::Census;
use koke_time::{Clock, MonoTime};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
use smithay::reexports::rustix::io::Errno;
use tracing::Level;

use super::{
    BUSY_FOR, ColorSchedule, DISAGREE, Driven, DrivenFrame, FIRST_FRAME_RETRY, FRAME_WAITS,
    Failing, Faults, HdrDriver, INJECTED_FIRST_FRAME, PEAK_BELOW_SDR_WHITE, RESUME_FAILED,
    RESUME_FALLBACK, ROLLBACK_FAILED, STEP_FAILED, SWITCH_ABANDONED, SWITCH_COMPLETED_ON_RESUME,
    SWITCH_DONE, SWITCH_STARTED, SwitchRecord, Target, applied, scanout_step,
};
use crate::app::color::outputs::OutputColorEpoch;
use crate::app::tty::ReleasedOnDrop;
use crate::app::tty::color::{ColorChoiceError, HdrMode, OutputColorChoice, choose};
use crate::app::tty::hdr_toggle::HdrSchedule;
use crate::backend::tty::color::request::ColorRequestError;
use crate::backend::tty::color::writer::CommitMode;
use crate::backend::tty::color::{ColorApplyError, ConnectorColor, ConnectorColorState, ReadBack};
use crate::backend::tty::edid::HdrSink;
use crate::backend::tty::kms::KmsSession as _;
use crate::elements::scene::{OverlayKey, SceneOverlay, SceneSnapshot, SceneSolid};
use crate::output::color_switch::StepResult;
use crate::output::configure::{ColorOverrides, DesiredColor};
use crate::output::drm::{DrmPresenter, ScanoutDepth, ScanoutError};
use crate::output::render_state::FrameOutcome;
use crate::output::{InvalidateReason, OutputRenderState, PlaneFlags};
use crate::testkit::fake_color_kms::{FakeColorKms, dp2, dp2_sink};
use crate::testkit::fake_scanout::{CommitFailure, DrawFailure, FakeScanout};
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::fake_tty::FakeKms;
use crate::testkit::log_capture::{CapturedLog, LoggedEvent, capture};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

const W: i32 = 64;
const H: i32 = 48;

type Chain = Failing<FakeScanout<MemfdAllocator>>;
type Out = OutputRenderState<FakeOutputScene, DrmPresenter<Chain>>;

use TtyEntry::{ChainResume, ColorApply, Draw, Flip, KmsActivate, Queue, SetFormat};

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

fn sdr() -> OutputColorChoice {
    choose(HdrMode::Off, None, ColorOverrides::default()).expect("SDR")
}

/// DP-2's HDR10, with SDR white at 203 cd/m².
fn hdr() -> OutputColorChoice {
    choose(HdrMode::On, Some(&dp2_sink()), ColorOverrides::default()).expect("DP-2 takes PQ")
}

fn schedule(initial: HdrMode, toggles: &[u64]) -> HdrSchedule {
    HdrSchedule::new(initial, toggles.iter().map(|&s| secs(s)).collect()).expect("a schedule")
}

/// The colors of DP-2 from `initial`, toggled at `toggles` seconds.
fn colors(initial: HdrMode, toggles: &[u64]) -> ColorSchedule {
    ColorSchedule::new(
        schedule(initial, toggles),
        Some(&dp2_sink()),
        ColorOverrides::default(),
    )
    .expect("DP-2 takes PQ")
}

/// A clock that moves one millisecond every time it is read, so that every step of a
/// switch takes a known, positive time.
#[derive(Debug, Default)]
struct Ticking(Cell<u64>);

impl Clock for Ticking {
    fn now(&self) -> MonoTime {
        let ms = self.0.get() + 1;
        self.0.set(ms);
        MonoTime::from_since_origin(Duration::from_millis(ms))
    }
}

fn output() -> Output {
    let output = Output::new(
        "hdr-test".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    );
    output.change_current_state(
        Some(Mode {
            size: (W, H).into(),
            refresh: 60_000,
        }),
        None,
        None,
        None,
    );
    output
}

/// What the fake chain's renderer draws: XR24 and XR30, LINEAR.
fn render_formats() -> FormatSet {
    [Fourcc::Xrgb8888, Fourcc::Xrgb2101010]
        .into_iter()
        .map(|code| Format {
            code,
            modifier: Modifier::Linear,
        })
        .collect()
}

/// What the driver acts on. The output is declared before the KMS device, so that it goes
/// first, as in the app.
struct Display {
    output: Out,
    renderer: RecordingRenderer,
    kms: ReleasedOnDrop<FakeKms>,
    clock: Ticking,
    journal: TtyJournal,
    color: Rc<RefCell<FakeColorKms>>,
    /// The scene's one solid is drawn in this shade.
    shade: f32,
    /// Whether kokeWM's open fds are at its limit ([`Target::at_fd_limit`]).
    at_fd_limit: fn() -> bool,
    /// Whether a part of the device is leased ([`Target::leased`]).
    leased: bool,
}

impl Display {
    fn new(faults: &Faults) -> Self {
        let journal = TtyJournal::new();
        let device = DeviceState::new();
        let frame = OutputFrame::new(
            Point::new(0, 0),
            Size::new(W, H).expect("a valid size"),
            Scale120::ONE,
            Transform::Normal,
        )
        .expect("a valid output frame");
        let output = OutputRenderState::new(
            output(),
            frame,
            FakeOutputScene::new(Size::new(W, H).expect("a valid size")),
            |output| {
                DrmPresenter::new(Failing::new(
                    FakeScanout::new(
                        output,
                        MemfdAllocator::new(),
                        render_formats(),
                        journal.clone(),
                        device.clone(),
                    ),
                    faults.clone(),
                ))
            },
        );
        let kms = FakeKms::new(journal.clone(), device, &Census::default());
        let color = kms.color_kms();
        Self {
            output,
            renderer: RecordingRenderer::new(),
            kms: ReleasedOnDrop::new(kms),
            clock: Ticking::default(),
            journal,
            color,
            shade: 1.0,
            at_fd_limit: || false,
            leased: false,
        }
    }

    /// The output's scene: one solid square.
    fn scene(&self) -> SceneSnapshot {
        let square =
            Rect::new(Point::new(8, 8), Size::new(16, 16).expect("a size")).expect("a rectangle");
        SceneSnapshot {
            overlays: vec![SceneOverlay::Solid(SceneSolid {
                key: OverlayKey(1),
                rect: square.to_f64(),
                color: Color32F::new(self.shade, self.shade, self.shade, 1.0),
            })],
            ..SceneSnapshot::default()
        }
    }

    fn target<'a>(
        &'a mut self,
        scene: &'a SceneSnapshot,
    ) -> Target<'a, FakeOutputScene, Chain, RecordingRenderer, FakeKms> {
        Target {
            output: &mut self.output,
            renderer: &mut self.renderer,
            kms: &mut *self.kms,
            scene,
            client_commit: None,
            planes: PlaneFlags::COMPOSITE,
            clock: &self.clock,
            at_fd_limit: self.at_fd_limit,
            leased: self.leased,
        }
    }
}

/// DP-2's color on the fake device, whose commits wait while `open` is false (the device's
/// order keeps them: `ConnectorColor::may_commit`).
struct Gated<'a> {
    kms: &'a mut FakeKms,
    open: bool,
}

impl ConnectorColor for Gated<'_> {
    fn apply(&mut self, state: &ConnectorColorState) -> Result<ReadBack, ColorApplyError> {
        self.kms.apply(state)
    }

    fn written(&self) -> &ConnectorColorState {
        self.kms.written()
    }

    fn may_commit(&mut self) -> bool {
        self.open
    }
}

/// The driver and what it acts on.
struct Rig {
    driver: HdrDriver,
    d: Display,
    faults: Faults,
}

impl Rig {
    fn new(colors: ColorSchedule, fail_first_frame: Option<u32>) -> Self {
        let faults = Faults::new();
        Self {
            driver: HdrDriver::new(
                colors,
                fail_first_frame.and_then(NonZeroU32::new),
                faults.clone(),
            ),
            d: Display::new(&faults),
            faults,
        }
    }

    /// A rig whose output started as the driver says, its first frame flipped; the journal
    /// is then empty and no flip is pending.
    fn started(initial: HdrMode, toggles: &[u64]) -> Self {
        Self::started_with(colors(initial, toggles), None)
    }

    fn started_with(colors: ColorSchedule, fail_first_frame: Option<u32>) -> Self {
        let mut rig = Self::new(colors, fail_first_frame);
        rig.start();
        let first = rig.present();
        assert!(queued(&first), "{first:?}");
        rig.flip();
        rig.d.journal.take();
        rig
    }

    /// `f` on the driver and a target whose color commits wait while `open` is false.
    fn gated<T>(
        &mut self,
        open: bool,
        f: impl FnOnce(
            &mut HdrDriver,
            &mut Target<'_, FakeOutputScene, Chain, RecordingRenderer, Gated<'_>>,
        ) -> T,
    ) -> T {
        let scene = self.d.scene();
        let Display {
            output,
            renderer,
            kms,
            clock,
            at_fd_limit,
            leased,
            ..
        } = &mut self.d;
        let mut gated = Gated { kms, open };
        let mut target = Target {
            output,
            renderer,
            kms: &mut gated,
            scene: &scene,
            client_commit: None,
            planes: PlaneFlags::COMPOSITE,
            clock,
            at_fd_limit: *at_fd_limit,
            leased: *leased,
        };
        f(&mut self.driver, &mut target)
    }

    fn start(&mut self) {
        self.driver
            .write_start_color(&mut *self.d.kms)
            .expect("the start color is written");
        self.driver
            .start_output(&mut self.d.output)
            .expect("the output takes the start depth and plan");
    }

    /// A frame of the scene, as the app renders one.
    fn present(&mut self) -> DrivenFrame {
        let scene = self.d.scene();
        self.driver.present(&mut self.d.target(&scene))
    }

    /// The scene changes, and a frame of it is queued.
    fn change(&mut self) {
        self.d.shade = if self.d.shade > 0.5 { 0.25 } else { 1.0 };
        let frame = self.present();
        assert!(queued(&frame), "{frame:?}");
    }

    fn toggle(&mut self, at: u64) -> Driven {
        let scene = self.d.scene();
        self.driver
            .follow_schedule(secs(at), &mut self.d.target(&scene))
    }

    /// A color step of the configuration.
    fn ask(&mut self, color: DesiredColor) -> Result<Driven, ColorChoiceError> {
        let scene = self.d.scene();
        self.driver.ask(color, &mut self.d.target(&scene))
    }

    /// The app retries the first frame that failed for want of fds (its clock's retry
    /// delay passed).
    fn retry_step(&mut self) -> Driven {
        let scene = self.d.scene();
        self.driver.retry_step(&mut self.d.target(&scene))
    }

    /// The pending flip happens: the presenter takes it, then the driver.
    fn flip(&mut self) -> Driven {
        let flipped = self
            .d
            .output
            .presenter_mut()
            .flipped()
            .expect("the flip is taken");
        assert!(flipped.is_some(), "a flip was pending");
        let scene = self.d.scene();
        self.driver.flipped(&mut self.d.target(&scene))
    }

    fn pause(&mut self) -> Driven {
        self.d.kms.pause();
        let scene = self.d.scene();
        self.driver.paused(&mut self.d.target(&scene))
    }

    /// The device is activated with the desired connector state, as the app activates it.
    fn activate(&mut self) {
        let color = *self.driver.desired().connector();
        self.d
            .kms
            .activate(&[(dp2::CONNECTOR, color)])
            .expect("activated");
    }

    /// The output resumes after its activation, as the app resumes it.
    fn resumed(&mut self) -> Driven {
        self.d
            .output
            .presenter_mut()
            .resume()
            .expect("the presenter resumes");
        self.d
            .output
            .invalidate_render_state(InvalidateReason::SessionResumed);
        let scene = self.d.scene();
        self.driver.resumed(&mut self.d.target(&scene))
    }

    fn resume(&mut self) -> Driven {
        self.activate();
        self.resumed()
    }

    fn chain(&mut self) -> &mut FakeScanout<MemfdAllocator> {
        self.d.output.presenter_mut().chain_mut().inner_mut()
    }

    fn flip_pending(&mut self) -> bool {
        self.d.output.presenter_mut().flip_pending()
    }

    /// The connector's written state, the scanout depth and the encode plan are `choice`'s.
    #[track_caller]
    fn assert_shows(&mut self, choice: &OutputColorChoice) {
        assert_eq!(self.d.kms.written(), choice.connector(), "the connector");
        assert_eq!(
            self.d.output.presenter_mut().depth(),
            choice.depth(),
            "the scanout depth"
        );
        assert_eq!(
            *self.d.output.encode(),
            choice.color().encode_plan(),
            "the encode plan"
        );
    }

    /// The last frame drawn was black: cleared, and nothing else.
    fn last_frame_is_black(&self) -> bool {
        let frame = self.d.renderer.frames().last().expect("a drawn frame");
        frame
            .ops
            .iter()
            .all(|op| matches!(op, RecordedOp::Clear { color, .. } if *color == Color32F::new(0.0, 0.0, 0.0, 1.0)))
    }

    /// The last frame drawn drew the scene's solid.
    fn last_frame_draws_the_scene(&self) -> bool {
        let frame = self.d.renderer.frames().last().expect("a drawn frame");
        frame
            .ops
            .iter()
            .any(|op| matches!(op, RecordedOp::Solid { .. }))
    }

    /// The last buffer drawn into has `fourcc`.
    fn last_bound(&self) -> Option<Fourcc> {
        self.d
            .renderer
            .resource_ops()
            .iter()
            .rev()
            .find_map(|op| match op {
                RecordedOp::Bind { format, .. } => Some(format.code),
                _ => None,
            })
    }

    /// The blocking color commits that wrote BT2020_RGB.
    fn hdr_commits(&self) -> usize {
        self.d
            .color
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
}

fn queued(frame: &DrivenFrame) -> bool {
    matches!(frame.result, Ok(FrameOutcome::Queued { .. }))
}

/// The one line logged with `message`.
#[track_caller]
fn one_line<'a>(log: &'a CapturedLog, message: &str) -> &'a LoggedEvent {
    let lines = log.lines(message);
    assert_eq!(lines.len(), 1, "{message:?} in {log:?}");
    lines[0]
}

/// The field `name` of `line` as milliseconds.
#[track_caller]
fn ms(line: &LoggedEvent, name: &str) -> f64 {
    line.field(name)
        .unwrap_or_else(|| panic!("{name} in {line:?}"))
        .parse()
        .unwrap_or_else(|e| panic!("{name} in {line:?}: {e}"))
}

// The colors over time.

#[test]
fn both_choices_are_made_up_front_and_follow_the_schedule() {
    let colors = colors(HdrMode::Off, &[20, 40]);

    assert_eq!(*colors.sdr(), sdr());
    assert_eq!(colors.hdr(), Some(&hdr()));
    assert_eq!(*colors.at(Duration::ZERO), sdr());
    assert_eq!(*colors.at(secs(19)), sdr());
    assert_eq!(*colors.at(secs(20)), hdr(), "a toggle counts at its time");
    assert_eq!(*colors.at(secs(40)), sdr());
    assert_eq!(colors.next_toggle(Duration::ZERO), Some(secs(20)));
    assert_eq!(colors.next_toggle(secs(20)), Some(secs(40)));
    assert_eq!(colors.next_toggle(secs(40)), None);
}

#[test]
fn hdr_is_chosen_with_the_users_sdr_white() {
    let white = Nits::new(100.0).expect("a luminance");
    let colors = ColorSchedule::new(
        schedule(HdrMode::On, &[]),
        Some(&dp2_sink()),
        ColorOverrides {
            reference_white: Some(white),
            ..ColorOverrides::default()
        },
    )
    .expect("DP-2 takes PQ");

    let expected = choose(
        HdrMode::On,
        Some(&dp2_sink()),
        ColorOverrides {
            reference_white: Some(white),
            ..ColorOverrides::default()
        },
    )
    .expect("HDR");
    assert_eq!(*colors.at(Duration::ZERO), expected);
}

/// A start that would ask for HDR at any time on a sink that cannot show it fails before
/// anything is written; SDR alone needs no EDID.
#[test]
fn a_schedule_that_asks_for_hdr_needs_a_sink_that_takes_it() {
    let no_pq = HdrSink {
        eotfs: 0b1011,
        ..dp2_sink()
    };
    let sdr_only = ColorSchedule::new(schedule(HdrMode::Off, &[]), None, ColorOverrides::default())
        .expect("SDR needs no EDID");
    assert_eq!(sdr_only.hdr(), None);
    assert_eq!(*sdr_only.at(secs(100)), sdr());

    let at_start = ColorSchedule::new(schedule(HdrMode::On, &[]), None, ColorOverrides::default());
    assert_eq!(at_start.err(), Some(ColorChoiceError::NoHdrSink));
    let toggled = ColorSchedule::new(
        schedule(HdrMode::Off, &[20]),
        Some(&no_pq),
        ColorOverrides::default(),
    );
    assert_eq!(toggled.err(), Some(ColorChoiceError::NoPq(no_pq)));
}

// How the steps end.

#[test]
fn a_color_state_kms_refuses_or_that_does_not_take_fails_the_step() {
    let failures = [
        ColorApplyError::Refused(std::io::Error::from_raw_os_error(22)),
        ColorApplyError::Unsupported(ColorRequestError::NoBt2020Rgb),
        ColorApplyError::ReadBackMismatch {
            object: dp2::CONNECTOR,
            property: dp2::MAX_BPC,
            wrote: 10,
            read: Some(8),
        },
        ColorApplyError::LinkBad,
    ];
    for e in failures {
        let label = format!("{e:?}");
        assert_eq!(applied(&Err(e)), StepResult::Failed, "{label}");
    }
    for e in [ColorApplyError::NotMaster, ColorApplyError::Inactive] {
        let label = format!("{e:?}");
        assert_eq!(applied(&Err(e)), StepResult::SessionGone, "{label}");
    }
}

#[test]
fn a_refused_format_fails_the_step_and_a_pending_flip_makes_it_wait() {
    assert_eq!(scanout_step(&ScanoutError::FlipPending), None);
    for e in [ScanoutError::Inactive, ScanoutError::NotMaster] {
        assert_eq!(scanout_step(&e), Some(StepResult::SessionGone), "{e:?}");
    }
    for e in [
        ScanoutError::NoRenderFormat(Fourcc::Xrgb2101010),
        ScanoutError::Kms("refused".into()),
        ScanoutError::Render("failed".into()),
        ScanoutError::Exhausted,
    ] {
        assert_eq!(scanout_step(&e), Some(StepResult::Failed), "{e:?}");
    }
}

// The start.

/// An HDR start writes the connector's HDR state, then makes the chain 10-bit and the plan
/// PQ, all before the first commit, which is the modeset of a 10-bit frame.
#[test]
fn an_hdr_start_writes_its_color_before_the_first_commit_and_draws_10_bits() {
    let mut rig = Rig::new(colors(HdrMode::On, &[]), None);

    rig.start();
    let first = rig.present();

    assert!(queued(&first), "{first:?}");
    assert_eq!(
        rig.d.journal.take(),
        [
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            Draw { full: true },
            Queue { modeset: true },
        ]
    );
    rig.assert_shows(&hdr());
    assert_eq!(rig.last_bound(), Some(Fourcc::Xrgb2101010));
    assert!(rig.last_frame_draws_the_scene());
    let color = rig.d.color.borrow();
    assert_eq!(
        color.value(dp2::CONNECTOR, dp2::COLORSPACE),
        Some(dp2::BT2020_RGB)
    );
    assert_eq!(color.value(dp2::CONNECTOR, dp2::MAX_BPC), Some(10));
}

/// An HDR probe killed on the VT left BT2020 at 10 bpc: an SDR start writes the SDR
/// default, and keeps the 8-bit chain and the SDR plan.
#[test]
fn an_sdr_start_writes_the_sdr_default_over_what_hdr_left() {
    let mut rig = Rig::new(colors(HdrMode::Off, &[]), None);
    rig.d
        .color
        .borrow_mut()
        .set_value(dp2::CONNECTOR, dp2::COLORSPACE, dp2::BT2020_RGB);
    rig.d
        .color
        .borrow_mut()
        .set_value(dp2::CONNECTOR, dp2::MAX_BPC, 10);

    rig.start();

    assert_eq!(rig.d.journal.take(), [ColorApply(ConnectorColorState::SDR)]);
    rig.assert_shows(&sdr());
    let color = rig.d.color.borrow();
    assert_eq!(color.value(dp2::CONNECTOR, dp2::COLORSPACE), Some(0));
    assert_eq!(color.value(dp2::CONNECTOR, dp2::MAX_BPC), Some(8));
}

#[test]
fn a_start_color_kms_refuses_fails_the_start() {
    let rig = Rig::new(colors(HdrMode::On, &[]), None);
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    let mut kms = rig.d.kms;

    let refused = rig.driver.write_start_color(&mut *kms).unwrap_err();

    assert!(
        matches!(refused, ColorApplyError::Refused(_)),
        "{refused:?}"
    );
}

// A switch.

/// The order of a switch: hold (a pending flip first), black, the connector's state applied
/// once no flip is pending, the format, the color and a full frame, then the release once
/// that frame is on the screen. Back to SDR the same way, which lets the metadata blob go.
#[test]
fn a_switch_holds_shows_black_applies_sets_the_format_and_color_then_releases() {
    let mut rig = Rig::started(HdrMode::Off, &[20, 40]);
    rig.change();
    rig.d.journal.take();

    let held = rig.toggle(20);
    assert!(held.frames.is_empty(), "the pending flip comes first");
    assert!(rig.driver.held());
    assert!(rig.d.journal.take().is_empty());

    let black = rig.flip();
    assert_eq!(black.frames.len(), 1);
    assert!(queued(&black.frames[0]));
    assert!(rig.last_frame_is_black());
    assert_eq!(
        rig.d.journal.take(),
        [Flip, Draw { full: true }, Queue { modeset: false }]
    );
    rig.assert_shows(&sdr());

    let first = rig.flip();
    assert_eq!(first.frames.len(), 1);
    assert!(queued(&first.frames[0]));
    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            Draw { full: true },
            Queue { modeset: false },
        ]
    );
    rig.assert_shows(&hdr());
    assert!(rig.last_frame_draws_the_scene());
    assert_eq!(rig.last_bound(), Some(Fourcc::Xrgb2101010));
    assert_eq!(
        rig.d.output.scene_mut().encodes(),
        [OutputColor::Sdr.encode_plan(), hdr().color().encode_plan()]
    );
    assert!(rig.driver.held(), "until the first frame is on the screen");

    let released = rig.flip();
    assert!(released.frames.is_empty());
    assert!(!rig.driver.held());
    assert_eq!(rig.d.journal.take(), [Flip]);
    assert_eq!(*rig.driver.desired(), hdr());

    let black = rig.toggle(40);
    assert_eq!(black.frames.len(), 1, "no flip is pending: black at once");
    rig.flip();
    rig.flip();
    assert!(!rig.driver.held());
    assert_eq!(
        rig.d.journal.take(),
        [
            Draw { full: true },
            Queue { modeset: false },
            Flip,
            ColorApply(ConnectorColorState::SDR),
            SetFormat(ScanoutDepth::Bits8),
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    rig.assert_shows(&sdr());
    assert!(rig.d.color.borrow().owned_blobs().is_empty());
}

/// A request during a switch waits for it, then starts from its result.
#[test]
fn a_request_during_a_switch_starts_once_it_ends() {
    let mut rig = Rig::started(HdrMode::Off, &[20, 21]);
    rig.toggle(20);
    let waiting = rig.toggle(21);
    assert!(waiting.frames.is_empty());

    rig.flip();
    let next = rig.flip();

    assert_eq!(next.frames.len(), 1, "the next switch's black frame");
    assert!(rig.driver.held());
    rig.flip();
    rig.flip();
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
}

#[test]
fn the_same_choice_asks_for_nothing() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);

    let nothing = rig.toggle(10);

    assert!(nothing.frames.is_empty());
    assert!(!rig.driver.held());
    assert!(rig.d.journal.take().is_empty());
}

/// The display refused the black frame: nothing was applied, the switch ends on the original
/// choice and the output is drawn again.
#[test]
fn a_refused_black_frame_ends_the_switch_on_the_original_choice() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.chain().fail_next_queue(CommitFailure::Kms);

    let (driven, log) = capture(|| rig.toggle(20));

    assert_eq!(driven.frames.len(), 1);
    assert!(driven.frames[0].result.is_err());
    assert!(!rig.driver.held());
    assert_eq!(one_line(&log, SWITCH_ABANDONED).level, Level::WARN);
    rig.assert_shows(&sdr());
    assert_eq!(*rig.driver.desired(), sdr());
    rig.change();
    assert!(rig.last_frame_draws_the_scene());
}

/// KMS refuses the HDR state: the switch rolls back to SDR (its state and color; the chain
/// still has SDR's depth) and shows a full frame of it.
#[test]
fn a_refused_apply_rolls_back() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    rig.d.journal.take();

    let (rollback, log) = capture(|| rig.flip());
    assert_eq!(rollback.frames.len(), 1);
    let (_, done) = capture(|| rig.flip());

    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(*hdr().connector()),
            ColorApply(ConnectorColorState::SDR),
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    let failed = one_line(&log, STEP_FAILED);
    assert_eq!(failed.level, Level::WARN);
    assert_eq!(failed.field("step"), Some("apply"));
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("shows"), Some("sdr"));
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
    assert_eq!(*rig.driver.desired(), sdr());
}

#[test]
fn a_refused_format_rolls_back_and_lets_the_blob_go() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.chain().fail_next_set_format(CommitFailure::Kms);
    rig.d.journal.take();

    let (_, log) = capture(|| rig.flip());
    rig.flip();

    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            ColorApply(ConnectorColorState::SDR),
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    assert_eq!(
        one_line(&log, STEP_FAILED).field("step"),
        Some("set_format")
    );
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
    assert!(rig.d.color.borrow().owned_blobs().is_empty());
    assert_eq!(
        rig.d.color.borrow().value(dp2::CONNECTOR, dp2::COLORSPACE),
        Some(0)
    );
}

/// A refused Apply leaves the chain with the original depth, so the rollback sets no format:
/// a format failure armed for it is never reached (the fake journals every `set_format` it
/// is asked for), and the switch rolls back to SDR instead of ending the session.
#[test]
fn a_rollback_to_the_depth_the_chain_has_sets_no_format() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    rig.chain().fail_next_set_format(CommitFailure::Kms);
    rig.d.journal.take();

    let (rollback, log) = capture(|| rig.flip());
    assert!(!rollback.fatal, "{log:?}");
    assert!(log.lines(ROLLBACK_FAILED).is_empty(), "{log:?}");
    let (released, done) = capture(|| rig.flip());

    assert!(!released.fatal);
    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(*hdr().connector()),
            ColorApply(ConnectorColorState::SDR),
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("shows"), Some("sdr"));
    assert!(done.field("set_format_ms").is_none(), "{done:?}");
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
    assert_eq!(rig.last_bound(), Some(Fourcc::Xrgb8888));
}

/// The display refused the first frame of the new color once: it is presented again after
/// `reset_state`, in full and as a page flip (within the session `reset_state` reads back
/// the CRTC Smithay committed, so no modeset is due), and the switch completes.
#[test]
fn a_first_frame_refused_once_is_presented_again_with_the_whole_state() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.chain().fail_next_queue(CommitFailure::Kms);
    rig.d.journal.take();

    let (first, log) = capture(|| rig.flip());
    assert_eq!(first.frames.len(), 2, "refused, then presented again");
    assert!(first.frames[0].result.is_err());
    assert!(queued(&first.frames[1]));
    let (_, done) = capture(|| rig.flip());

    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            Draw { full: true },
            Queue { modeset: false },
            ChainResume,
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    // Plan 3 expects i915 to refuse it at times: the retry is a designed path.
    assert_eq!(one_line(&log, FIRST_FRAME_RETRY).level, Level::INFO);
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("first_frame"), Some("reset_state"));
    assert_eq!(done.field("rolled_back"), Some("false"));
    rig.assert_shows(&hdr());
}

/// `--debug-fail-hdr-first-frame 2`: the second switch's first frame and its retry are
/// refused, and the switch rolls back (here to HDR, as in S4's `hdr-rollback`); the first
/// switch and the rollback's own first frame are not refused, and the rollback's frame is
/// a page flip (the retry's `reset_state` made no modeset due).
#[test]
fn the_nth_switchs_first_frame_is_refused_with_its_retry_and_the_switch_rolls_back() {
    let mut rig = Rig::started_with(colors(HdrMode::Off, &[20, 40]), Some(2));
    let (_, first_switch) = capture(|| {
        rig.toggle(20);
        rig.flip();
        rig.flip();
    });
    assert!(first_switch.lines(INJECTED_FIRST_FRAME).is_empty());
    rig.assert_shows(&hdr());
    rig.toggle(40);
    rig.d.journal.take();

    let (rollback, log) = capture(|| rig.flip());
    let (_, done) = capture(|| rig.flip());

    assert_eq!(
        rollback.frames.len(),
        3,
        "refused twice, then the rollback's"
    );
    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(ConnectorColorState::SDR),
            SetFormat(ScanoutDepth::Bits8),
            Draw { full: true },
            ChainResume,
            Draw { full: true },
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    assert_eq!(one_line(&log, INJECTED_FIRST_FRAME).level, Level::INFO);
    assert_eq!(
        one_line(&log, STEP_FAILED).field("step"),
        Some("first_frame")
    );
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("first_frame"), Some("refused"));
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("shows"), Some("hdr"));
    assert!(!rig.driver.held());
    rig.assert_shows(&hdr());
}

/// H1-5 (J-10122): the first frame of the new color failing to render for want of fds
/// (EMFILE in the error; four times here, which rolled back and failed the rollback before)
/// keeps the switch at its step: no retry with the whole state, no rollback, no end of the
/// session; the app's retries present it again in full, and the switch completes once one
/// is queued.
#[test]
fn a_first_frame_failing_for_want_of_fds_waits_and_the_switch_completes() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.chain().fail_draws(Some(DrawFailure::OutOfFds));
    rig.d.journal.take();

    let (first, log) = capture(|| rig.flip());

    assert!(!first.fatal, "{log:?}");
    assert_eq!(first.frames.len(), 1, "refused once, not again at once");
    assert!(first.frames[0].result.is_err());
    assert!(rig.driver.step_waits());
    assert!(rig.driver.held());
    assert_eq!(one_line(&log, FRAME_WAITS).level, Level::DEBUG);
    assert!(log.lines(FIRST_FRAME_RETRY).is_empty(), "{log:?}");
    assert!(log.lines(STEP_FAILED).is_empty(), "{log:?}");
    for n in 1..=3 {
        let (retried, log) = capture(|| rig.retry_step());
        assert!(!retried.fatal, "retry {n}: {log:?}");
        assert_eq!(retried.frames.len(), 1, "retry {n}");
        assert!(retried.frames[0].result.is_err(), "retry {n}");
        assert!(rig.driver.step_waits(), "retry {n}");
    }
    rig.chain().fail_draws(None);
    let retried = rig.retry_step();
    assert!(queued(&retried.frames[0]), "{retried:?}");
    assert!(!rig.driver.step_waits());
    let (_, done) = capture(|| rig.flip());

    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            Draw { full: false },
            Draw { full: false },
            Draw { full: false },
            Draw { full: false },
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("false"));
    assert_eq!(done.field("first_frame"), Some("flip"));
    assert!(!rig.driver.held());
    rig.assert_shows(&hdr());
}

/// H1-5: the first frame of a rollback (KMS refused the forward Apply) refused for want of
/// fds waits too: the rollback is not failed, the session goes on, and the rollback completes
/// once a retry is queued.
#[test]
fn a_rollbacks_first_frame_refused_for_want_of_fds_waits_and_the_rollback_completes() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    rig.d.at_fd_limit = || true;
    rig.faults.refuse_queues(2);

    let (rollback, log) = capture(|| rig.flip());
    let (retried, retry_log) = capture(|| rig.retry_step());

    assert!(!rollback.fatal && !retried.fatal, "{log:?} {retry_log:?}");
    assert!(log.lines(ROLLBACK_FAILED).is_empty(), "{log:?}");
    assert!(rig.driver.step_waits());
    rig.d.at_fd_limit = || false;
    let retried = rig.retry_step();
    assert!(queued(&retried.frames[0]), "{retried:?}");
    let (_, done) = capture(|| rig.flip());
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("shows"), Some("sdr"));
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
}

/// What a frame of a switch finds busy.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Busy {
    /// Every submission slot of the GPU is in flight.
    Gpu,
    /// KMS, with a commit of a lessee's while a part of the device is leased.
    LeasedKms,
}

/// The frame of a switch that finds it busy.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum BusyAt {
    Black,
    First,
    /// The first frame of the rollback after KMS refused the new color.
    RollbacksFirst,
}

const BUSY_CASES: [(Busy, BusyAt); 6] = [
    (Busy::Gpu, BusyAt::Black),
    (Busy::Gpu, BusyAt::First),
    (Busy::Gpu, BusyAt::RollbacksFirst),
    (Busy::LeasedKms, BusyAt::Black),
    (Busy::LeasedKms, BusyAt::First),
    (Busy::LeasedKms, BusyAt::RollbacksFirst),
];

impl Rig {
    /// The next frame finds `busy`.
    fn find_busy(&mut self, busy: Busy) {
        match busy {
            Busy::Gpu => self.chain().fail_next_draw(DrawFailure::GpuBusy),
            Busy::LeasedKms => {
                self.d.leased = true;
                self.chain()
                    .fail_queues([CommitFailure::Errno(Errno::BUSY)]);
            }
        }
    }

    /// A switch from `initial` to the other color, up to its frame `at`, which finds `busy`.
    fn switched_until_busy(initial: HdrMode, busy: Busy, at: BusyAt) -> (Self, Driven) {
        let mut rig = Self::started(initial, &[20]);
        if at == BusyAt::Black {
            rig.find_busy(busy);
            let driven = rig.toggle(20);
            return (rig, driven);
        }
        rig.toggle(20);
        if at == BusyAt::RollbacksFirst {
            rig.d
                .color
                .borrow_mut()
                .refuse_next(CommitMode::Test, Errno::INVAL);
        }
        rig.find_busy(busy);
        let driven = rig.flip();
        (rig, driven)
    }

    /// `d` passes.
    fn pass(&mut self, d: Duration) {
        let ms = u64::try_from(d.as_millis()).expect("a short time");
        self.d.clock.0.set(self.d.clock.0.get() + ms);
    }
}

/// The colors of a switch from `initial`: before it and after it.
fn colors_of(initial: HdrMode) -> [OutputColorChoice; 2] {
    match initial {
        HdrMode::Off => [sdr(), hdr()],
        HdrMode::On => [hdr(), sdr()],
    }
}

/// A frame of a switch, either way, that finds the GPU busy, or KMS while a part of the device
/// is leased, keeps the switch at its step: nothing is refused, given up or rolled back for it,
/// the app's retries present it again, and the switch (or its rollback) completes once one is
/// queued.
#[test]
fn a_switchs_frame_that_finds_the_gpu_or_a_leased_kms_busy_waits_and_the_switch_completes() {
    for initial in [HdrMode::Off, HdrMode::On] {
        for (busy, at) in BUSY_CASES {
            let case = format!("from {initial:?}, {busy:?} at {at:?}");
            let ((mut rig, found), log) = capture(|| Rig::switched_until_busy(initial, busy, at));

            assert!(!found.fatal, "{case}: {log:?}");
            assert_eq!(found.frames.len(), 1, "{case}: not again at once");
            assert!(rig.driver.step_waits(), "{case}: {log:?}");
            assert!(rig.driver.held(), "{case}");
            assert_eq!(one_line(&log, FRAME_WAITS).level, Level::DEBUG, "{case}");
            for n in 1..=3 {
                rig.find_busy(busy);
                let retried = rig.retry_step();
                assert!(!retried.fatal, "{case}, retry {n}");
                assert_eq!(retried.frames.len(), 1, "{case}, retry {n}");
                assert!(rig.driver.step_waits(), "{case}, retry {n}");
            }
            let ((), log) = capture(|| {
                let retried = rig.retry_step();
                assert!(queued(&retried.frames[0]), "{case}: {retried:?}");
                assert!(!rig.driver.step_waits(), "{case}");
                while rig.driver.held() {
                    assert!(!rig.flip().fatal, "{case}");
                }
            });

            let [from, to] = colors_of(initial);
            let rolled_back = at == BusyAt::RollbacksFirst;
            let done = one_line(&log, SWITCH_DONE);
            let told = done.field("rolled_back").map(str::to_owned);
            assert_eq!(told, Some(rolled_back.to_string()), "{case}");
            rig.assert_shows(if rolled_back { &from } else { &to });
        }
    }
}

/// KMS busy with nothing leased refuses a frame of the switch as any errno does: the black
/// frame ends the switch, the first frame rolls it back, and the rollback's ends the session.
#[test]
fn a_busy_kms_without_a_lease_refuses_a_switchs_frame() {
    let busy = |n: usize| vec![CommitFailure::Errno(Errno::BUSY); n];
    for initial in [HdrMode::Off, HdrMode::On] {
        let [from, _] = colors_of(initial);

        let mut black = Rig::started(initial, &[20]);
        black.chain().fail_queues(busy(1));
        let (given_up, log) = capture(|| black.toggle(20));
        assert!(!given_up.fatal && !black.driver.held(), "{log:?}");
        assert_eq!(log.lines(SWITCH_ABANDONED).len(), 1, "{log:?}");
        black.assert_shows(&from);

        let mut first = Rig::started(initial, &[20]);
        first.toggle(20);
        first.chain().fail_queues(busy(2));
        let (rolled_back, log) = capture(|| first.flip());
        assert!(!rolled_back.fatal, "{log:?}");
        assert!(!first.driver.step_waits(), "{log:?}");
        first.flip();
        first.assert_shows(&from);

        let mut both = Rig::started(initial, &[20]);
        both.toggle(20);
        both.chain().fail_queues(busy(4));
        assert!(both.flip().fatal);
    }
}

/// A GPU or a KMS that stays busy, and a lease that goes while its KMS is busy, end the wait: the
/// frame is refused then, and the switch ends as after any refusal. The switch does not stay
/// black, and the rollback's first frame waits for its own time.
#[test]
fn a_switchs_frame_waits_only_so_long_for_a_busy_gpu_or_kms() {
    for initial in [HdrMode::Off, HdrMode::On] {
        for (busy, at) in BUSY_CASES {
            let ends: &[bool] = match busy {
                Busy::Gpu => &[false],
                Busy::LeasedKms => &[false, true],
            };
            for &lease_goes in ends {
                let case = format!("from {initial:?}, {busy:?} at {at:?}, lease {lease_goes}");
                let (mut rig, _) = Rig::switched_until_busy(initial, busy, at);
                rig.pass(BUSY_FOR / 2);
                rig.find_busy(busy);
                rig.retry_step();
                assert!(rig.driver.step_waits(), "{case}: not yet");

                if !lease_goes {
                    rig.pass(BUSY_FOR / 2);
                }
                // The retry, and its own with the whole state.
                for _ in 0..if at == BusyAt::Black { 1 } else { 2 } {
                    rig.find_busy(busy);
                }
                if busy == Busy::Gpu {
                    rig.chain().fail_draws(Some(DrawFailure::GpuBusy));
                }
                rig.d.leased = !lease_goes && busy == Busy::LeasedKms;
                let (ended, log) = capture(|| rig.retry_step());
                rig.chain().fail_draws(None);

                let [from, _] = colors_of(initial);
                match at {
                    BusyAt::Black => {
                        assert_eq!(log.lines(SWITCH_ABANDONED).len(), 1, "{case}: {log:?}");
                        assert!(!rig.driver.held() && !ended.fatal, "{case}");
                    }
                    BusyAt::First => {
                        one_line(&log, STEP_FAILED);
                        assert!(!ended.fatal, "{case}: {log:?}");
                        // The GPU, busy still, has the rollback's first frame wait anew.
                        if busy == Busy::Gpu {
                            assert!(rig.driver.step_waits(), "{case}: {log:?}");
                            rig.retry_step();
                        }
                        rig.flip();
                        assert!(!rig.driver.held(), "{case}");
                    }
                    BusyAt::RollbacksFirst => {
                        assert!(ended.fatal, "{case}: {log:?}");
                        assert_eq!(one_line(&log, ROLLBACK_FAILED).level, Level::ERROR);
                        continue;
                    }
                }
                rig.assert_shows(&from);
            }
        }
    }
}

/// While kokeWM's fds are at its limit, a busy GPU is a busy GPU still, not a want of fds: the
/// first frame waits for it only so long.
#[test]
fn a_switchs_first_frame_waits_only_so_long_for_a_busy_gpu_at_the_fd_limit() {
    let (mut rig, _) = Rig::switched_until_busy(HdrMode::Off, Busy::Gpu, BusyAt::First);
    rig.d.at_fd_limit = || true;
    rig.chain().fail_draws(Some(DrawFailure::GpuBusy));
    rig.retry_step();
    assert!(rig.driver.step_waits(), "not yet");

    rig.pass(BUSY_FOR);
    let (_, log) = capture(|| rig.retry_step());

    one_line(&log, STEP_FAILED);
}

/// A frame that finds the GPU busy again, after it failed for another reason in between, waits
/// anew.
#[test]
fn a_switchs_frame_counts_only_the_busy_since_it_last_failed_otherwise() {
    let (mut rig, _) = Rig::switched_until_busy(HdrMode::Off, Busy::Gpu, BusyAt::First);
    rig.chain().fail_next_draw(DrawFailure::OutOfFds);
    rig.retry_step();
    rig.pass(BUSY_FOR);
    rig.find_busy(Busy::Gpu);

    let (_, log) = capture(|| rig.retry_step());

    assert!(rig.driver.step_waits(), "{log:?}");
    assert!(log.lines(FIRST_FRAME_RETRY).is_empty(), "{log:?}");
}

/// A pause while a frame of the switch waits for the GPU ends the wait: nothing is presented
/// again for it, and the resume completes the switch.
#[test]
fn a_pause_ends_the_wait_of_a_switchs_frame() {
    for at in [BusyAt::Black, BusyAt::First, BusyAt::RollbacksFirst] {
        let (mut rig, _) = Rig::switched_until_busy(HdrMode::Off, Busy::Gpu, at);
        assert!(rig.driver.step_waits(), "{at:?}");

        rig.pause();

        assert!(!rig.driver.step_waits(), "{at:?}");
        assert!(rig.retry_step().frames.is_empty(), "{at:?}");
        rig.resume();
        let goal = if at == BusyAt::RollbacksFirst {
            sdr()
        } else {
            hdr()
        };
        assert!(!rig.driver.held(), "{at:?}");
        rig.assert_shows(&goal);
    }
}

/// W8-R3#2: KMS refuses the first frame of the new color and its retry with EINVAL while
/// kokeWM's fds are at its limit: the errno tells that it was not for want of fds, so the
/// switch does not wait for fds, and rolls back.
#[test]
fn an_einval_first_frame_refusal_at_the_fd_limit_rolls_back() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.d.at_fd_limit = || true;
    rig.chain()
        .fail_queues([CommitFailure::Errno(Errno::INVAL); 2]);

    let (rollback, log) = capture(|| rig.flip());

    assert!(!rollback.fatal, "{log:?}");
    assert!(
        !rig.driver.step_waits(),
        "refused, not waiting for fds: {log:?}"
    );
    assert!(log.lines(FRAME_WAITS).is_empty(), "{log:?}");
    assert_eq!(
        one_line(&log, STEP_FAILED).field("step"),
        Some("first_frame")
    );
    let (_, done) = capture(|| rig.flip());
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("shows"), Some("sdr"));
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
}

/// W8-R3#3(b) (J-11489): the first frame of the new color is refused twice (not for want of
/// fds), the rollback's Apply goes through, and its SetFormat fails for want of fds (EMFILE in
/// the KMS failure's chain): the rollback keeps its step instead of ending the session, the
/// app is told to count it as a present that failed for want of fds, and the app's retry sets
/// the format, so that the switch ends rolled back.
#[test]
fn a_rollback_setformat_out_of_fds_is_retried_not_fatal() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.faults.refuse_queues(2);
    rig.chain()
        .script_set_formats([None, Some(CommitFailure::Errno(Errno::MFILE))]);
    rig.d.journal.take();

    let (rollback, log) = capture(|| rig.flip());

    assert!(
        !rollback.fatal,
        "the rollback's SetFormat out of fds is not fatal: {log:?}"
    );
    assert!(
        log.lines(ROLLBACK_FAILED).is_empty(),
        "no failed rollback is logged: {log:?}"
    );
    assert!(rig.driver.step_waits(), "the rollback's SetFormat waits");
    assert!(rollback.waits_for_fds, "{rollback:?}");
    assert!(rig.driver.held());
    let (retried, retry_log) = capture(|| rig.retry_step());
    assert!(!retried.fatal, "{retry_log:?}");
    assert!(!retried.waits_for_fds);
    assert!(queued(&retried.frames[0]), "{retried:?}");
    assert!(!rig.driver.step_waits());
    let (_, done) = capture(|| rig.flip());

    assert_eq!(
        rig.d.journal.take(),
        [
            Flip,
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            Draw { full: true },
            ChainResume,
            Draw { full: true },
            ColorApply(ConnectorColorState::SDR),
            SetFormat(ScanoutDepth::Bits8),
            SetFormat(ScanoutDepth::Bits8),
            Draw { full: true },
            Queue { modeset: false },
            Flip,
        ]
    );
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("shows"), Some("sdr"));
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
}

/// W8-R3#3(b): the forward SetFormat failing for want of fds still rolls back (the rollback's
/// SetFormat is then nothing: the chain kept its depth), and a rollback's SetFormat KMS refuses
/// with another errno still ends the session.
#[test]
fn a_forward_setformat_out_of_fds_rolls_back_and_a_refused_rollback_setformat_is_fatal() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.chain()
        .fail_next_set_format(CommitFailure::Errno(Errno::MFILE));
    rig.flip();
    let (_, done) = capture(|| rig.flip());
    let done = one_line(&done, SWITCH_DONE);
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert!(!rig.driver.step_waits());
    rig.assert_shows(&sdr());

    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.faults.refuse_queues(2);
    rig.chain()
        .script_set_formats([None, Some(CommitFailure::Errno(Errno::INVAL))]);
    let (rollback, log) = capture(|| rig.flip());
    assert!(
        rollback.fatal,
        "a rollback's SetFormat refused for another reason is fatal: {log:?}"
    );
    assert!(!rig.driver.step_waits());
    assert_eq!(one_line(&log, ROLLBACK_FAILED).level, Level::ERROR);
}

/// The rollback of an HDR → SDR switch fails too (every first frame refused): the output's
/// color is unknown, so the session ends (`fatal`) with the output still held, and the guard
/// writes the SDR default back as it lets the device go.
#[test]
fn a_failed_rollback_is_fatal_and_the_guard_restores_sdr() {
    let mut rig = Rig::started(HdrMode::On, &[20]);
    rig.toggle(20);
    rig.faults.refuse_queues(4);

    let (driven, log) = capture(|| rig.flip());

    assert!(driven.fatal);
    assert!(rig.driver.held(), "the hold stays");
    assert_eq!(one_line(&log, ROLLBACK_FAILED).level, Level::ERROR);
    assert_eq!(*rig.d.kms.written(), *hdr().connector(), "the rollback's");
    let color = Rc::clone(&rig.d.color);
    let ((), released) = capture(|| drop(rig));
    assert_eq!(one_line(&released, "color restore ok").level, Level::INFO);
    assert_eq!(
        color.borrow().value(dp2::CONNECTOR, dp2::COLORSPACE),
        Some(0)
    );
    assert!(color.borrow().owned_blobs().is_empty());
}

// The steps of a switch in the log.

#[test]
fn a_switch_logs_its_steps_the_apply_time_the_first_frame_and_what_kms_read_back() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.d
        .color
        .borrow_mut()
        .set_value(dp2::CRTC, dp2::VRR_ENABLED, 0);

    let (_, log) = capture(|| {
        rig.toggle(20);
        rig.flip();
        rig.flip();
    });

    let started = one_line(&log, SWITCH_STARTED);
    assert_eq!(started.level, Level::INFO);
    assert_eq!(started.field("n"), Some("1"));
    assert_eq!(started.field("from"), Some("sdr"));
    assert_eq!(started.field("to"), Some("hdr"));
    let done = one_line(&log, SWITCH_DONE);
    assert_eq!(done.level, Level::INFO);
    assert_eq!(done.field("n"), Some("1"));
    assert_eq!(done.field("shows"), Some("hdr"));
    assert_eq!(done.field("rolled_back"), Some("false"));
    assert_eq!(done.field("first_frame"), Some("flip"));
    assert_eq!(done.field("link_status"), Some("good"));
    assert_eq!(done.field("vrr_enabled"), Some("false"));
    let black = ms(done, "black_ms");
    let apply = ms(done, "apply_ms");
    let set_format = ms(done, "set_format_ms");
    let first_frame = ms(done, "first_frame_ms");
    let total = ms(done, "total_ms");
    for step in [black, apply, set_format, first_frame] {
        assert!(step > 0.0 && step < total, "{done:?}");
    }
    assert!(done.field("rollback_apply_ms").is_none());
}

/// m5a-tables V-E13: the CRTC's VRR_ENABLED a switch's Apply read back is handed to the app
/// once, at the end of that switch: a later end of a hold without a color commit (a resume)
/// finds none, so that it is not checked against a VRR applied since.
#[test]
fn the_vrr_a_switch_read_back_is_taken_once() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    assert_eq!(rig.driver.take_read_back_vrr(), None, "no switch yet");

    rig.toggle(20);
    rig.flip();
    rig.flip();

    assert!(!rig.driver.held());
    assert_eq!(
        rig.driver.take_read_back_vrr(),
        Some(false),
        "what the chain's first frame wrote"
    );
    assert_eq!(rig.driver.take_read_back_vrr(), None, "taken");
}

/// A link that fails to train after the HDR commit fails the Apply, and stays bad for the
/// rollback: the switch ends as fatal, and its line says so.
#[test]
fn a_link_that_stays_bad_fails_the_apply_and_the_rollback() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.toggle(20);
    rig.d
        .color
        .borrow_mut()
        .keep_value(dp2::CONNECTOR, dp2::LINK_STATUS, 1);

    let (driven, log) = capture(|| rig.flip());

    assert!(driven.fatal);
    assert_eq!(one_line(&log, STEP_FAILED).field("step"), Some("apply"));
    assert_eq!(one_line(&log, ROLLBACK_FAILED).level, Level::ERROR);
    let done = one_line(&log, SWITCH_DONE);
    assert_eq!(done.field("link_status"), Some("bad"));
    assert_eq!(done.field("rolled_back"), Some("true"));
    assert_eq!(done.field("rollback_failed"), Some("true"));
    assert!(done.field("rollback_apply_ms").is_some());
}

/// The link status is logged as KMS read it back: not at all for a connector without
/// link-status.
#[test]
fn the_link_status_is_logged_only_where_it_was_read_back() {
    let read_back = |link_good| {
        Ok(ReadBack {
            state: *hdr().connector(),
            vrr_enabled: None,
            link_good,
        })
    };
    let mut record = SwitchRecord::new(1, sdr(), hdr(), MonoTime::from_since_origin(secs(1)));

    record.applied(&hdr(), Duration::ZERO, &read_back(None));
    assert_eq!(record.link_status, None);
    record.applied(&hdr(), Duration::ZERO, &read_back(Some(true)));
    assert_eq!(record.link_status, Some("good"));
}

// The check before every frame.

/// The connector shows HDR while the chain and the plan are SDR's: black is drawn in their
/// place, with one ERROR until they agree again.
#[test]
fn a_disagreement_draws_black_with_one_error() {
    let mut rig = Rig::started(HdrMode::Off, &[]);
    rig.d.kms.apply(hdr().connector()).expect("HDR is written");

    rig.d.shade = 0.25;
    let (frame, log) = capture(|| rig.present());
    assert!(queued(&frame), "{frame:?}");
    assert!(rig.last_frame_is_black());
    assert_eq!(one_line(&log, DISAGREE).level, Level::ERROR);
    rig.flip();
    rig.d.shade = 1.0;
    let (_, again) = capture(|| rig.present());
    assert!(again.lines(DISAGREE).is_empty(), "logged once");

    rig.d.kms.apply(sdr().connector()).expect("SDR is written");
    rig.flip();
    rig.change();
    assert!(rig.last_frame_draws_the_scene());
}

// Color steps of the configuration (m2-plan O1, 3.24).

/// A color step switches as a toggle does: HDR on DP-2 (which the schedule never asks for),
/// then SDR again.
#[test]
fn a_color_step_switches_as_a_toggle_does() {
    let mut rig = Rig::started(HdrMode::Off, &[]);

    let black = rig.ask(DesiredColor::Hdr(ColorOverrides::default()));
    let black = black.expect("DP-2 takes PQ");
    assert_eq!(black.frames.len(), 1, "no flip is pending: black at once");
    assert!(rig.driver.held());
    rig.flip();
    rig.flip();
    assert!(!rig.driver.held());
    rig.assert_shows(&hdr());
    assert_eq!(*rig.driver.desired(), hdr());

    rig.ask(DesiredColor::Sdr).expect("SDR");
    rig.flip();
    rig.flip();
    rig.assert_shows(&sdr());
    assert_eq!(rig.hdr_commits(), 1);
}

/// A color step's SDR white is its own, or the user's without one; the driver draws the
/// scene in it, as in any choice it made.
#[test]
fn a_color_step_is_shown_with_its_sdr_white() {
    let user = Nits::new(100.0).expect("a luminance");
    let own = Nits::new(300.0).expect("a luminance");
    let colors = ColorSchedule::new(
        schedule(HdrMode::Off, &[]),
        Some(&dp2_sink()),
        ColorOverrides {
            reference_white: Some(user),
            ..ColorOverrides::default()
        },
    )
    .expect("DP-2 takes PQ");
    let choice = |white| {
        choose(
            HdrMode::On,
            Some(&dp2_sink()),
            ColorOverrides {
                reference_white: Some(white),
                ..ColorOverrides::default()
            },
        )
        .expect("HDR")
    };
    let mut rig = Rig::started_with(colors, None);

    for (asked, white) in [(Some(own), own), (None, user)] {
        rig.ask(DesiredColor::Hdr(ColorOverrides {
            reference_white: asked,
            ..ColorOverrides::default()
        }))
        .expect("DP-2 takes PQ");
        rig.flip();
        rig.flip();
        rig.assert_shows(&choice(white));
        let (_, log) = capture(|| rig.change());
        assert!(rig.last_frame_draws_the_scene(), "{asked:?}");
        assert!(log.lines(DISAGREE).is_empty(), "{asked:?}");
        rig.flip();
    }
}

/// m5b-plan W6: a color step's peak and minimum are its own, field by field over the
/// user's: the display and the metadata the driver shows take them (ADR-008's clamp
/// included).
#[test]
fn a_color_step_is_shown_with_its_peak_and_minimum() {
    let nits = |cd| Nits::new(cd).expect("a luminance");
    let user = ColorOverrides {
        peak: Some(nits(800.0)),
        min: Some(nits(0.0)),
        ..ColorOverrides::default()
    };
    let colors = ColorSchedule::new(schedule(HdrMode::Off, &[]), Some(&dp2_sink()), user)
        .expect("DP-2 takes PQ");
    let mut rig = Rig::started_with(colors, None);
    let step = ColorOverrides {
        peak: Some(nits(600.0)),
        ..ColorOverrides::default()
    };

    rig.ask(DesiredColor::Hdr(step)).expect("DP-2 takes PQ");
    rig.flip();
    rig.flip();

    let expected = choose(HdrMode::On, Some(&dp2_sink()), step.over(user)).expect("HDR");
    rig.assert_shows(&expected);
    match expected.color() {
        OutputColor::Hdr10 { display, .. } => {
            assert_eq!((display.peak.get(), display.min.get()), (600.0, 0.0));
        }
        OutputColor::Sdr | OutputColor::SdrToneMapped { .. } => panic!("HDR was asked"),
    }
}

/// HDR asked of a sink that cannot show it is refused, and nothing changes.
#[test]
fn a_color_step_the_sink_cannot_show_is_refused() {
    let colors = ColorSchedule::new(schedule(HdrMode::Off, &[]), None, ColorOverrides::default())
        .expect("SDR needs no EDID");
    let mut rig = Rig::started_with(colors, None);

    let refused = rig.ask(DesiredColor::Hdr(ColorOverrides::default()));

    assert!(
        matches!(refused, Err(ColorChoiceError::NoHdrSink)),
        "{refused:?}"
    );
    assert!(!rig.driver.held());
    assert!(rig.d.journal.take().is_empty());
    rig.assert_shows(&sdr());
}

// Pauses and resumes.

/// Where a switch to HDR is when the session is paused.
#[derive(Copy, Clone, Debug)]
enum Stage {
    /// Held, a frame of the scene still pending.
    Holding,
    /// The black frame pending.
    WaitingFlip,
    /// The Apply found the device gone (EACCES).
    Applying,
    /// The format found the device gone.
    SettingFormat,
    /// The first frame pending.
    ShowingFirst,
}

/// A pause at any step: the resume completes the switch with what the activation wrote
/// (HDR, applied once), the scanout depth and the plan; the output is held until then (after
/// a flip still pending, for a depth or plan to change), and its next frame is the 10-bit
/// modeset of the scene.
#[test]
fn a_pause_at_any_step_completes_the_switch_on_resume() {
    for stage in [
        Stage::Holding,
        Stage::WaitingFlip,
        Stage::Applying,
        Stage::SettingFormat,
        Stage::ShowingFirst,
    ] {
        let mut rig = Rig::started(HdrMode::Off, &[20]);
        let ((), log) = capture(|| {
            match stage {
                Stage::Holding => {
                    rig.change();
                    rig.toggle(20);
                }
                Stage::WaitingFlip => {
                    rig.toggle(20);
                }
                Stage::Applying => {
                    rig.toggle(20);
                    rig.d
                        .color
                        .borrow_mut()
                        .refuse_next(CommitMode::Test, Errno::ACCESS);
                    let gone = rig.flip();
                    assert!(gone.frames.is_empty(), "{stage:?}");
                }
                Stage::SettingFormat => {
                    rig.toggle(20);
                    rig.chain().fail_next_set_format(CommitFailure::NotMaster);
                    let gone = rig.flip();
                    assert!(gone.frames.is_empty(), "{stage:?}");
                }
                Stage::ShowingFirst => {
                    rig.toggle(20);
                    rig.flip();
                }
            }
            assert!(rig.driver.held(), "{stage:?}");
            rig.pause();
        });

        assert_eq!(
            log.lines(SWITCH_COMPLETED_ON_RESUME)
                .iter()
                .map(|line| line.field("to"))
                .collect::<Vec<_>>(),
            [Some("hdr")],
            "{stage:?}"
        );
        assert!(log.lines(STEP_FAILED).is_empty(), "{stage:?}: no rollback");
        assert_eq!(*rig.driver.desired(), hdr(), "{stage:?}");
        rig.d.journal.take();
        rig.resume();
        if rig.flip_pending() {
            if matches!(stage, Stage::ShowingFirst) {
                assert!(
                    !rig.driver.held(),
                    "{stage:?}: the depth and plan are HDR's"
                );
            } else {
                assert!(rig.driver.held(), "{stage:?}: until the flip");
                assert_eq!(
                    rig.d.journal.take(),
                    [KmsActivate, ChainResume],
                    "{stage:?}: nothing is drawn"
                );
            }
            rig.flip();
        }
        assert!(!rig.driver.held(), "{stage:?}");
        rig.d.journal.take();
        let first = rig.present();

        assert!(queued(&first), "{stage:?}: {first:?}");
        assert_eq!(
            rig.d.journal.take(),
            [Draw { full: true }, Queue { modeset: true }],
            "{stage:?}"
        );
        rig.assert_shows(&hdr());
        assert!(rig.last_frame_draws_the_scene(), "{stage:?}");
        assert_eq!(rig.hdr_commits(), 1, "{stage:?}: HDR is applied once");
    }
}

/// A toggle while the session is paused is shown once it resumes.
#[test]
fn a_toggle_while_paused_is_shown_on_resume() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.pause();

    let paused = rig.toggle(20);

    assert!(paused.frames.is_empty());
    assert!(rig.driver.held());
    assert_eq!(*rig.driver.desired(), hdr());
    rig.resume();
    assert!(!rig.driver.held());
    rig.present();
    rig.assert_shows(&hdr());
    assert_eq!(rig.hdr_commits(), 1);
}

/// A toggle while the resume waits for a flip from before the pause comes after the
/// activation wrote the desired choice: it waits for the resume, then is an ordinary switch
/// (with its black frame), and the connector, the depth and the plan never disagree.
#[test]
fn a_toggle_while_the_resume_waits_for_a_flip_switches_once_the_resume_is_complete() {
    let mut rig = Rig::started(HdrMode::Off, &[20, 21]);
    rig.change();
    rig.pause();
    rig.toggle(20);
    rig.resume();
    assert!(rig.flip_pending(), "the flip from before the pause");
    assert!(rig.driver.held(), "the resume waits for the flip");
    assert_eq!(*rig.d.kms.written(), *hdr().connector(), "the activation's");

    let ((), log) = capture(|| {
        let waiting = rig.toggle(21);
        assert!(waiting.frames.is_empty());
        assert_eq!(*rig.driver.desired(), hdr(), "what the activation wrote");
        let resumed = rig.flip();
        assert_eq!(resumed.frames.len(), 1, "the switch's black frame");
        assert!(rig.last_frame_is_black());
        rig.flip();
        rig.flip();
    });

    assert!(log.lines(DISAGREE).is_empty(), "{log:?}");
    let done: Vec<_> = log
        .lines(SWITCH_DONE)
        .iter()
        .map(|line| (line.field("to"), line.field("shows")))
        .collect();
    assert_eq!(
        done,
        [(Some("hdr"), Some("hdr")), (Some("sdr"), Some("sdr"))],
        "the switch the pause interrupted, then the toggle's"
    );
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
    rig.change();
    assert!(rig.last_frame_draws_the_scene());
}

/// A toggle while the resume waits for that flip, then a pause before the flip: the toggle's
/// choice becomes the desired one, which the next activation writes.
#[test]
fn a_toggle_while_the_resume_waits_then_a_pause_is_shown_on_the_next_resume() {
    let mut rig = Rig::started(HdrMode::Off, &[20, 21]);
    rig.change();
    rig.pause();
    rig.toggle(20);
    rig.resume();
    assert!(rig.driver.held(), "the resume waits for the flip");
    rig.toggle(21);

    rig.pause();

    assert_eq!(*rig.driver.desired(), sdr());
    rig.resume();
    assert!(!rig.driver.held(), "SDR's depth and plan are the output's");
    rig.flip();
    rig.present();
    rig.assert_shows(&sdr());
    assert_eq!(rig.hdr_commits(), 1, "the first activation's");
}

/// The resume cannot make the chain 10-bit: SDR is written and shown instead.
#[test]
fn a_resume_that_cannot_show_the_desired_color_falls_back_to_sdr() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.pause();
    rig.toggle(20);
    rig.activate();
    rig.chain().fail_next_set_format(CommitFailure::Kms);

    let (driven, log) = capture(|| rig.resumed());

    assert!(!driven.fatal);
    assert!(driven.fell_back_to_sdr, "the app is told (CP-M5b-2 I4-02)");
    assert_eq!(one_line(&log, RESUME_FALLBACK).level, Level::WARN);
    assert!(!rig.driver.held());
    assert_eq!(*rig.driver.desired(), sdr());
    rig.assert_shows(&sdr());
    rig.present();
    assert_eq!(rig.last_bound(), Some(Fourcc::Xrgb8888));
}

/// The SDR fallback finds the master gone: no failure of the output, the next pause and
/// resume start over (the output stays held meanwhile).
#[test]
fn a_resume_whose_sdr_fallback_finds_the_master_gone_waits_for_the_pause() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.pause();
    rig.toggle(20);
    rig.activate();
    rig.chain().fail_next_set_format(CommitFailure::Kms);
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::ACCESS);

    let (driven, log) = capture(|| rig.resumed());

    assert!(!driven.fatal);
    assert!(log.lines(RESUME_FAILED).is_empty());
    assert!(rig.driver.held(), "until the next pause and resume");
    rig.pause();
    rig.resume();
    assert!(!rig.driver.held());
    rig.present();
    rig.assert_shows(&hdr());
}

#[test]
fn a_resume_whose_sdr_fallback_fails_too_is_fatal() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    rig.pause();
    rig.toggle(20);
    rig.activate();
    rig.chain().fail_next_set_format(CommitFailure::Kms);
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);

    let (driven, log) = capture(|| rig.resumed());

    assert!(driven.fatal);
    assert_eq!(one_line(&log, RESUME_FAILED).level, Level::ERROR);
}

/// An activation whose HDR state KMS refuses retries with SDR.
#[test]
fn the_activation_falls_back_to_sdr_once() {
    let mut rig = Rig::new(colors(HdrMode::On, &[]), None);
    assert_eq!(*rig.driver.desired(), hdr());

    assert!(rig.driver.fall_back_to_sdr());
    assert_eq!(*rig.driver.desired(), sdr());
    assert!(!rig.driver.fall_back_to_sdr(), "SDR already");
}

/// A pause while idle changes nothing: the resume shows what was shown.
#[test]
fn a_pause_while_idle_resumes_the_same_color() {
    let mut rig = Rig::started(HdrMode::On, &[]);
    rig.pause();
    rig.d.journal.take();

    let resumed = rig.resume();

    assert!(resumed.frames.is_empty());
    assert!(!rig.driver.held());
    assert_eq!(rig.d.journal.take(), [KmsActivate, ChainResume]);
    rig.present();
    rig.assert_shows(&hdr());
    assert_eq!(
        rig.d.journal.take(),
        [Draw { full: true }, Queue { modeset: true }]
    );
}

/// m5a-plan 4.11 (X2, J-1985): the device's order keeps the switch's color commit (an
/// operation waits on the CRTC before it): the driver writes nothing and waits; once the
/// order hands the commit back (`admitted`), it writes it, and the switch goes on as it
/// would have.
#[test]
fn a_color_commit_the_order_keeps_waits_until_it_is_admitted() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    let black = rig.toggle(20);
    assert_eq!(black.frames.len(), 1, "black at once");
    rig.d.journal.take();

    rig.d
        .output
        .presenter_mut()
        .flipped()
        .expect("the flip is taken");
    let kept = rig.gated(false, |driver, t| driver.flipped(t));
    let kept_journal = rig.d.journal.take();
    let admitted = rig.gated(false, |driver, t| driver.admitted(t));
    let admitted_journal = rig.d.journal.take();

    assert!(kept.frames.is_empty());
    assert_eq!(kept_journal, [Flip]);
    assert!(rig.driver.held());
    assert_eq!(admitted.frames.len(), 1, "the first frame of HDR");
    assert_eq!(
        admitted_journal,
        [
            ColorApply(*hdr().connector()),
            SetFormat(ScanoutDepth::Bits10),
            Draw { full: true },
            Queue { modeset: false },
        ]
    );
    rig.flip();
    assert!(!rig.driver.held());
    rig.assert_shows(&hdr());
}

// The drawing epoch and the presented color (m5b-plan Q4, 4.3; ADR-029 decision 34).

/// The epochs of the frames of `driven` that were queued.
fn queued_epochs(driven: &Driven) -> Vec<OutputColorEpoch> {
    driven
        .frames
        .iter()
        .filter(|frame| queued(frame))
        .map(|frame| frame.epoch)
        .collect()
}

/// CP-M5b-0 D-4 (J-2355): a switch's black frame is drawn at the old color's epoch, its
/// first frame at a new one with the new color's encode, before anything of it is shown;
/// the new color is presented once that frame was shown, and an older frame shown presents
/// nothing.
#[test]
fn a_switch_draws_its_first_frame_at_a_new_epoch_and_presents_it_once_shown() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    let before = rig.driver.epoch();

    let black = rig.toggle(20);
    assert_eq!(queued_epochs(&black), [before], "black in the old color");
    let first = rig.flip();
    let [drawn] = queued_epochs(&first)[..] else {
        panic!("one first frame: {first:?}");
    };

    assert!(drawn > before);
    assert_eq!(drawn, rig.driver.epoch());
    assert_eq!(
        rig.d.output.scene_mut().encodes().last(),
        Some(&hdr().color().encode_plan()),
        "the first frame is drawn for HDR"
    );
    assert_eq!(*rig.driver.presented(), sdr(), "nothing of HDR shown yet");
    assert_eq!(rig.driver.shown(before), None, "the black frame");
    rig.flip();
    assert_eq!(rig.driver.shown(drawn), Some(hdr()));
    assert_eq!(*rig.driver.presented(), hdr());
    assert_eq!(rig.driver.shown(drawn), None, "once");
}

/// ADR-029 decision 39 (m5b-plan 4.2's table of invalidations): the output's render state
/// draws at the driver's epoch from every step on (the start, a switch's black and first
/// frames, a resume), and a new epoch invalidated it, also one whose encode stays: HDR asked
/// with another peak while paused (the same SDR white, so the same PQ encode) is drawn at a
/// new epoch after the resume.
#[test]
fn the_render_state_draws_at_the_drivers_epoch() {
    let nits = |cd| Nits::new(cd).expect("a luminance");
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    assert_eq!(rig.d.output.color_epoch(), rig.driver.epoch(), "the start");

    rig.toggle(20);
    assert_eq!(rig.d.output.color_epoch(), rig.driver.epoch(), "black");
    rig.flip();
    assert_eq!(
        rig.d.output.color_epoch(),
        rig.driver.epoch(),
        "the first frame"
    );
    rig.flip();
    rig.assert_shows(&hdr());
    let before = rig.driver.epoch();

    rig.pause();
    let step = ColorOverrides {
        peak: Some(nits(600.0)),
        ..ColorOverrides::default()
    };
    rig.ask(DesiredColor::Hdr(step)).expect("DP-2 takes PQ");
    let asked = *rig.driver.desired();
    assert_eq!(
        asked.color().encode_plan(),
        hdr().color().encode_plan(),
        "the same encode"
    );
    let invalidations = rig.d.output.scene_mut().invalidations();
    rig.resume();
    rig.present();

    assert!(rig.driver.epoch() > before, "another color: a new epoch");
    assert_eq!(rig.d.output.color_epoch(), rig.driver.epoch(), "the resume");
    assert!(rig.d.output.scene_mut().invalidations() > invalidations);
    rig.assert_shows(&asked);
}

/// CP-M5b-0's D-4 (J-2355): the frames of a new color adapt their windows to it from the
/// first one on: the render state draws at the new color's target (with its epoch and
/// encode) before that color is presented, while the color advertised is still the old one;
/// the frame of the black before it is the old color's.
#[test]
fn the_first_frame_of_a_new_color_adapts_to_it_before_it_is_presented() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    let sdr_target = koke_color::AdaptTarget::sdr();
    let hdr_target = hdr().color().adapt_target().expect("a target");
    assert_ne!(sdr_target, hdr_target);
    assert_eq!(rig.d.output.adapt_target(), sdr_target, "the start");

    rig.toggle(20);
    assert_eq!(rig.d.output.adapt_target(), sdr_target, "black");
    rig.flip();
    assert_eq!(
        rig.d.output.adapt_target(),
        hdr_target,
        "the first frame of the new color"
    );
    assert_eq!(rig.d.output.color_epoch(), rig.driver.epoch());
    assert_eq!(*rig.driver.presented(), sdr(), "not presented yet");
    rig.flip();
    rig.assert_shows(&hdr());
    assert_eq!(rig.d.output.adapt_target(), hdr_target);
}

/// m5b-plan 4.3 (failure injection): a switch whose Apply KMS refuses (its TEST, a state that
/// does not read back) or whose format is refused rolls back before anything of the new
/// color is drawn: no frame of a new epoch, nothing new presented; one whose first frame is
/// refused twice draws its rollback at another new epoch, with the old color's encode, and
/// presents nothing new either.
#[test]
fn a_failed_step_of_a_switch_presents_nothing_new() {
    enum Failure {
        TestRefused,
        ReadBack,
        Format,
        FirstFrame,
    }
    for (name, failure) in [
        ("TEST refused", Failure::TestRefused),
        ("read-back mismatch", Failure::ReadBack),
        ("format refused", Failure::Format),
        ("first frame refused twice", Failure::FirstFrame),
    ] {
        let mut rig = Rig::started(HdrMode::Off, &[20]);
        let before = rig.driver.epoch();
        rig.toggle(20);
        match failure {
            Failure::TestRefused => rig
                .d
                .color
                .borrow_mut()
                .refuse_next(CommitMode::Test, Errno::INVAL),
            Failure::ReadBack => {
                rig.d
                    .color
                    .borrow_mut()
                    .keep_value(dp2::CONNECTOR, dp2::MAX_BPC, 8);
            }
            Failure::Format => rig.chain().fail_next_set_format(CommitFailure::Kms),
            Failure::FirstFrame => rig.faults.refuse_queues(2),
        }
        let mut epochs = queued_epochs(&rig.flip());
        while rig.driver.held() {
            epochs.extend(queued_epochs(&rig.flip()));
        }
        if rig.flip_pending() {
            rig.flip();
        }

        let presented: Vec<_> = epochs.iter().filter_map(|&e| rig.driver.shown(e)).collect();
        assert!(presented.is_empty(), "{name}: {presented:?}");
        assert_eq!(*rig.driver.presented(), sdr(), "{name}");
        rig.assert_shows(&sdr());
        let after = rig.driver.epoch();
        match failure {
            Failure::FirstFrame => {
                assert!(after > before, "{name}: drawn again in SDR at a new epoch");
                assert_eq!(epochs.last(), Some(&after), "{name}: the rollback's frame");
                assert_eq!(
                    rig.d.output.scene_mut().encodes().last(),
                    Some(&sdr().color().encode_plan()),
                    "{name}"
                );
            }
            _ => assert_eq!(after, before, "{name}: nothing of HDR was drawn"),
        }
    }
}

/// m5b-plan 4.3: a pause during a switch completes it on resume; the first frame after the
/// resume is drawn at the new color's epoch, and its showing presents it.
#[test]
fn a_switch_completed_on_resume_is_presented_by_its_first_frame_after_the_resume() {
    let mut rig = Rig::started(HdrMode::Off, &[20]);
    let before = rig.driver.epoch();
    rig.toggle(20);
    rig.pause();
    rig.resume();
    if rig.flip_pending() {
        rig.flip();
    }
    assert_eq!(*rig.driver.presented(), sdr(), "not shown yet");

    let first = rig.present();

    assert!(queued(&first), "{first:?}");
    assert!(first.epoch > before);
    assert_eq!(rig.driver.shown(first.epoch), Some(hdr()));
}

/// A failed rollback presents nothing: the output's color is unknown.
#[test]
fn a_failed_rollback_presents_nothing() {
    let mut rig = Rig::started(HdrMode::On, &[20]);
    rig.toggle(20);
    rig.faults.refuse_queues(4);

    let driven = rig.flip();

    assert!(driven.fatal);
    let presented: Vec<_> = queued_epochs(&driven)
        .into_iter()
        .filter_map(|e| rig.driver.shown(e))
        .collect();
    assert!(presented.is_empty(), "{presented:?}");
    assert_eq!(*rig.driver.presented(), hdr());
}

/// J-2463 (m5b-plan Q4): HDR whose display peak is below its SDR white (`--peak 100` with SDR
/// white at 203) is shown as asked, with one WARN that says both; a peak at or above the
/// white says nothing.
#[test]
fn hdr_whose_peak_is_below_its_sdr_white_is_shown_with_a_warning() {
    let nits = |cd| Nits::new(cd).expect("a luminance");
    let dim = ColorOverrides {
        peak: Some(nits(100.0)),
        ..ColorOverrides::default()
    };
    let mut rig = Rig::started(HdrMode::Off, &[]);

    let (asked, log) = capture(|| rig.ask(DesiredColor::Hdr(dim)));

    asked.expect("DP-2 takes PQ");
    let warned = one_line(&log, PEAK_BELOW_SDR_WHITE);
    assert_eq!(warned.level, Level::WARN);
    assert_eq!(
        (warned.field("peak"), warned.field("sdr_white")),
        (Some("100.0"), Some("203.0"))
    );
    rig.flip();
    rig.flip();
    let bright = ColorOverrides {
        peak: Some(nits(203.0)),
        ..ColorOverrides::default()
    };
    let (_, log) = capture(|| rig.ask(DesiredColor::Hdr(bright)));
    assert!(log.lines(PEAK_BELOW_SDR_WHITE).is_empty(), "{log:?}");
}

#[test]
fn auto_hdr_refused_on_the_fake_connector_rolls_back_without_repeated_switches() {
    use crate::app::tty::auto_hdr::Debounce;
    let mut rig = Rig::started(HdrMode::Off, &[]);
    let mut policy = Debounce::default();
    let owner = Some(crate::wm::WindowId::from_parts(1, 1));
    let at = |ms| MonoTime::from_since_origin(Duration::from_millis(ms));
    assert_eq!(policy.step(at(0), owner, false, false), None);
    assert_eq!(policy.step(at(500), owner, false, false), Some(true));
    rig.ask(DesiredColor::Hdr(ColorOverrides::default()))
        .unwrap();
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    rig.flip();
    rig.flip();
    rig.assert_shows(&sdr());
    assert_eq!(
        policy.step(at(2000), owner, rig.driver.desired() != &sdr(), false),
        None
    );
}

#[test]
fn driven_frame_records_the_scene_commit_and_present_return() {
    let mut rig = Rig::new(colors(HdrMode::Off, &[]), None);
    rig.start();
    let scene = rig.d.scene();
    let mut target = rig.d.target(&scene);
    target.client_commit = Some(MonoTime::ORIGIN);
    let first = rig.driver.present(&mut target);
    assert!(queued(&first));
    assert_eq!(first.client_commit, Some(MonoTime::ORIGIN));
    assert_eq!(
        first.t_submit.checked_duration_since(first.t_render),
        Some(Duration::from_millis(1))
    );
}

#[test]
fn deep_scanout_sdr10_start_and_hdr_round_trip() {
    let mut rig = Rig::started_with(colors(HdrMode::Off, &[1, 2]).with_sdr10(true), None);
    rig.assert_shows(&OutputColorChoice::sdr10());
    rig.toggle(1);
    rig.flip();
    rig.flip();
    rig.assert_shows(&hdr());
    rig.toggle(2);
    rig.flip();
    rig.flip();
    rig.assert_shows(&OutputColorChoice::sdr10());
}

#[test]
fn deep_scanout_refused_sdr10_format_restores_sdr8() {
    let mut rig = Rig::started(HdrMode::Off, &[]);
    rig.ask(DesiredColor::Sdr10).unwrap();
    rig.chain().fail_next_set_format(CommitFailure::Kms);
    rig.flip();
    rig.flip();
    assert!(!rig.driver.held());
    rig.assert_shows(&sdr());
}

#[test]
fn deep_scanout_manual_hdr_exit_reports_rollback_and_retries_at_the_same_mode() {
    let overrides = ColorOverrides {
        reference_white: Some(Nits::new(280.).unwrap()),
        ..Default::default()
    };
    let previous = DesiredColor::Hdr(overrides);
    let mut rig = Rig::started(HdrMode::Off, &[]);
    rig.ask(previous).unwrap();
    rig.flip();
    rig.flip();
    let old = *rig.driver.desired();
    for refuse in [true, false] {
        rig.ask(DesiredColor::Sdr10).unwrap();
        assert_eq!(rig.driver.hdr_to_keep(), Some(previous));
        if refuse {
            rig.d
                .color
                .borrow_mut()
                .refuse_next(CommitMode::Test, Errno::INVAL);
        }
        rig.flip();
        rig.flip();
        assert!(!rig.driver.held());
        assert_eq!(rig.driver.hdr_to_keep(), refuse.then_some(previous));
        rig.assert_shows(&if refuse {
            old
        } else {
            OutputColorChoice::sdr10()
        });
    }
}

#[test]
fn deep_scanout_queued_hdr_exit_recovers_the_entered_profile_and_retries() {
    let profile = DesiredColor::Hdr(ColorOverrides {
        reference_white: Some(Nits::new(280.).unwrap()),
        peak: Some(Nits::new(900.).unwrap()),
        ..Default::default()
    });
    let sdr = DesiredColor::Sdr10;
    for refuse_entry in [false, true] {
        let mut rig = Rig::started_with(colors(HdrMode::Off, &[1]).with_sdr10(true), None);
        let hdr = rig.driver.colors().choice(profile).unwrap();
        rig.ask(profile).unwrap();
        assert!(rig.last_frame_is_black());
        assert!(rig.ask(sdr).unwrap().frames.is_empty());
        assert_eq!(rig.driver.hdr_to_keep(), None, "still entering HDR");
        if refuse_entry {
            rig.d
                .color
                .borrow_mut()
                .refuse_next(CommitMode::Test, Errno::INVAL);
        }
        rig.flip();
        let next = rig.flip();
        if refuse_entry {
            assert!(!rig.driver.held());
            rig.assert_shows(&OutputColorChoice::sdr10());
            assert_eq!(rig.driver.hdr_to_keep(), None, "HDR never entered");
            rig.toggle(1);
            rig.flip();
            rig.flip();
            assert_eq!(rig.driver.hdr_to_keep(), None, "a fresh scheduled entry");
            rig.ask(sdr).unwrap();
            assert_eq!(
                rig.driver.hdr_to_keep(),
                Some(DesiredColor::Hdr(ColorOverrides::default()))
            );
            continue;
        }
        assert_eq!(next.frames.len(), 1, "the queued exit's black frame");
        assert!(rig.last_frame_is_black());
        rig.assert_shows(&hdr);
        assert_eq!(rig.driver.shown(rig.driver.epoch()), Some(hdr));
        assert_eq!(rig.driver.hdr_to_keep(), Some(profile));
        rig.d
            .color
            .borrow_mut()
            .refuse_next(CommitMode::Test, Errno::INVAL);
        rig.flip();
        rig.flip();
        assert!(!rig.driver.held());
        rig.assert_shows(&hdr);
        let reported = rig.driver.hdr_to_keep().unwrap_or(sdr);
        assert_eq!(reported, profile, "IPC and the next change must see HDR");
        assert_eq!(rig.ask(sdr).unwrap().frames.len(), 1);
        rig.flip();
        assert_eq!(rig.driver.hdr_to_keep(), Some(profile), "SDR flip pending");
        rig.flip();
        assert!(!rig.driver.held());
        rig.assert_shows(&OutputColorChoice::sdr10());
        assert_eq!(rig.driver.hdr_to_keep(), None);
    }
}

#[test]
fn deep_scanout_superseded_hdr_wish_does_not_replace_the_rollback_profile() {
    use crate::app::profiles::{OutputWishes, Overrides, Profiles};
    use crate::app::tty::changes::color_after_switch;
    use crate::output::configure::{self, DesiredOutput, DesiredOutputs, HeadId, Power, Rules};

    let profile = |white| {
        DesiredColor::Hdr(ColorOverrides {
            reference_white: Some(Nits::new(white).unwrap()),
            ..Default::default()
        })
    };
    let entered = profile(203.);
    let superseded = profile(280.);
    let sdr = DesiredColor::Sdr10;
    let mut rig = Rig::started_with(colors(HdrMode::Off, &[]).with_sdr10(true), None);
    let entered_choice = rig.driver.colors().choice(entered).unwrap();
    let retry_choice = rig.driver.colors().choice(superseded).unwrap();
    assert_eq!(rig.ask(entered).unwrap().frames.len(), 1);
    assert!(rig.ask(superseded).unwrap().frames.is_empty());
    assert!(rig.ask(sdr).unwrap().frames.is_empty());
    assert_eq!(rig.driver.hdr_to_keep(), None);
    rig.flip();
    assert_eq!(
        rig.driver.hdr_to_keep(),
        None,
        "entry still awaits its first frame"
    );
    rig.flip();
    rig.assert_shows(&entered_choice);
    assert!(rig.last_frame_is_black(), "the queued exit started");
    rig.d
        .color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    rig.flip();
    rig.flip();
    assert!(!rig.driver.held());
    rig.assert_shows(&entered_choice);
    let wishes = OutputWishes::new(None, Profiles::default(), Overrides::default());
    let reported = color_after_switch(&rig.driver, sdr, &wishes, None).unwrap();
    assert_eq!(rig.driver.hdr_to_keep(), Some(reported));
    assert_eq!(
        color_after_switch(&rig.driver, reported, &wishes, None),
        None
    );
    let head = HeadId(1);
    let configuration = |color| {
        let mut outputs = DesiredOutputs::default();
        outputs.set(
            head,
            DesiredOutput {
                enabled: true,
                mode: configure::Mode {
                    size: Size::new(W, H).unwrap(),
                    refresh_mhz: 60_000,
                },
                position: Point::new(0, 0),
                scale: Scale120::ONE,
                transform: Transform::Normal,
                color,
                power: Power::On,
                shows: crate::output::configure::Shows::Desktop,
            },
        );
        outputs
    };
    let retry = configure::plan(
        &configuration(reported),
        &configuration(superseded),
        &Rules {
            hdr_max_refresh_mhz: 60_000,
        },
    )
    .unwrap();
    assert_eq!(
        retry.color.len(),
        1,
        "the 280-nit retry must reach the driver"
    );
    assert_eq!(
        reported, entered,
        "only the 203-nit profile reached the output"
    );
    assert_eq!(rig.ask(retry.color[0].color).unwrap().frames.len(), 1);
    rig.flip();
    rig.flip();
    rig.assert_shows(&retry_choice);
}

#[test]
fn deep_scanout_queued_exit_uses_the_hdr_change_that_actually_finished() {
    let first = DesiredColor::Hdr(ColorOverrides::default());
    let second = DesiredColor::Hdr(ColorOverrides {
        reference_white: Some(Nits::new(280.).unwrap()),
        peak: Some(Nits::new(900.).unwrap()),
        min: Some(Nits::new(0.01).unwrap()),
    });
    for refuse_change in [true, false] {
        let mut rig = Rig::started(HdrMode::On, &[]);
        rig.ask(second).unwrap();
        assert!(rig.ask(DesiredColor::Sdr10).unwrap().frames.is_empty());
        if refuse_change {
            rig.d
                .color
                .borrow_mut()
                .refuse_next(CommitMode::Test, Errno::INVAL);
        }
        rig.flip();
        rig.flip();
        assert!(rig.last_frame_is_black());
        let actual = if refuse_change { first } else { second };
        assert_eq!(rig.driver.hdr_to_keep(), Some(actual));
        rig.d
            .color
            .borrow_mut()
            .refuse_next(CommitMode::Test, Errno::INVAL);
        rig.flip();
        rig.flip();
        assert!(!rig.driver.held());
        rig.assert_shows(&rig.driver.colors().choice(actual).unwrap());
        assert_eq!(rig.driver.hdr_to_keep(), Some(actual));
    }
}

#[test]
fn deep_scanout_interrupted_switch_resumes_with_the_latest_profile_and_clears_it_on_exit() {
    let latest = DesiredColor::Hdr(ColorOverrides {
        reference_white: Some(Nits::new(280.).unwrap()),
        ..Default::default()
    });
    let mut rig = Rig::started(HdrMode::Off, &[]);
    rig.ask(DesiredColor::Hdr(ColorOverrides::default()))
        .unwrap();
    rig.ask(latest).unwrap();
    rig.pause();
    rig.resume();
    rig.flip();
    assert!(!rig.driver.held());
    rig.assert_shows(&rig.driver.colors().choice(latest).unwrap());
    rig.ask(DesiredColor::Sdr10).unwrap();
    rig.pause();
    assert_eq!(rig.driver.hdr_to_keep(), Some(latest));
    rig.resume();
    rig.flip();
    assert!(!rig.driver.held());
    rig.assert_shows(&OutputColorChoice::sdr10());
    assert_eq!(rig.driver.hdr_to_keep(), None);
}

#[test]
fn deep_scanout_refused_hdr_white_change_keeps_the_actual_profile_and_retries() {
    use crate::app::profiles::OutputWishes;
    use crate::app::tty::changes::color_after_switch;

    let white = |cd| {
        DesiredColor::Hdr(ColorOverrides {
            reference_white: Some(Nits::new(cd).unwrap()),
            ..Default::default()
        })
    };
    let old = white(203.);
    let wishes = OutputWishes::default();
    for initial in [HdrMode::Off, HdrMode::On] {
        let new = if initial == HdrMode::On {
            DesiredColor::Hdr(ColorOverrides {
                reference_white: Some(Nits::new(280.).unwrap()),
                peak: Some(Nits::new(900.).unwrap()),
                ..Default::default()
            })
        } else {
            white(280.)
        };
        let mut rig = Rig::started(initial, &[]);
        if initial == HdrMode::Off {
            rig.ask(DesiredColor::Hdr(ColorOverrides::default()))
                .unwrap();
        }
        assert!(
            rig.ask(old).unwrap().frames.is_empty(),
            "equivalent 203-nit choice"
        );
        if rig.driver.held() {
            rig.flip();
            rig.flip();
        }
        rig.assert_shows(&hdr());
        assert_eq!(color_after_switch(&rig.driver, old, &wishes, None), None);
        rig.ask(new).unwrap();
        if initial == HdrMode::On {
            rig.d
                .color
                .borrow_mut()
                .refuse_next(CommitMode::Test, Errno::INVAL);
        } else {
            // White alone changes the encode plan, leaving the connector metadata intact.
            rig.chain().fail_queues([CommitFailure::Kms; 2]);
        }
        rig.flip();
        rig.flip();
        rig.assert_shows(&hdr());
        assert!(!rig.driver.held());
        assert_eq!(
            color_after_switch(&rig.driver, new, &wishes, None),
            Some(old)
        );
        assert_eq!(rig.driver.hdr_to_keep(), Some(old));
        assert_eq!(rig.ask(new).unwrap().frames.len(), 1);
        rig.flip();
        rig.flip();
        rig.assert_shows(&rig.driver.colors().choice(new).unwrap());
        assert_eq!(color_after_switch(&rig.driver, new, &wishes, None), None);
        assert_eq!(rig.driver.hdr_to_keep(), None);
    }
}

#[test]
fn deep_scanout_repeated_sdr_requests_keep_the_active_hdr_profile_until_exit() {
    let active = DesiredColor::Hdr(ColorOverrides::default());
    for (next, attempts) in [(DesiredColor::Sdr10, 1), (DesiredColor::Sdr, 2)] {
        let mut rig = Rig::started(HdrMode::On, &[]);
        rig.ask(DesiredColor::Sdr10).unwrap();
        assert!(rig.ask(next).unwrap().frames.is_empty());
        for _ in 0..attempts {
            assert!(rig.last_frame_is_black());
            assert_eq!(rig.driver.hdr_to_keep(), Some(active));
            rig.d
                .color
                .borrow_mut()
                .refuse_next(CommitMode::Test, Errno::INVAL);
            rig.flip();
            rig.flip();
        }
        assert!(!rig.driver.held());
        rig.assert_shows(&hdr());
        assert_eq!(rig.driver.hdr_to_keep(), Some(active));
        rig.ask(next).unwrap();
        rig.flip();
        rig.flip();
        rig.assert_shows(&rig.driver.colors().choice(next).unwrap());
        assert_eq!(rig.driver.hdr_to_keep(), None);
    }
}

#[test]
fn deep_scanout_sdr_fallback_updates_the_shown_color_without_a_monitor_identity() {
    use crate::app::profiles::{OutputWishes, Overrides, Profiles};
    use crate::app::tty::changes::color_after_switch;

    let wishes = OutputWishes::new(None, Profiles::default(), Overrides::default());
    for sdr10 in [false, true] {
        let mut rig = Rig::started_with(colors(HdrMode::Off, &[]).with_sdr10(sdr10), None);
        let requested = DesiredColor::Hdr(ColorOverrides::default());
        rig.ask(requested).unwrap();
        rig.d
            .color
            .borrow_mut()
            .refuse_next(CommitMode::Test, Errno::INVAL);
        rig.flip();
        rig.flip();
        let actual = if sdr10 {
            DesiredColor::Sdr10
        } else {
            DesiredColor::Sdr
        };
        assert_eq!(
            color_after_switch(&rig.driver, requested, &wishes, None),
            Some(actual)
        );
        assert_eq!(color_after_switch(&rig.driver, actual, &wishes, None), None);
    }
}
