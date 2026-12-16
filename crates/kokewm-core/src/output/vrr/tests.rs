// SPDX-License-Identifier: GPL-3.0-or-later
//! The VRR switch of the fake scanout chain, as Smithay's patched surface makes it (L2): what
//! each try records and what the next queued frame carries, also when nothing else changed
//! (a redraw without damage). That an output without damage asks for that frame at all is the
//! presenter's rule (`DrmPresenter::try_vrr`, `output/drm/tests/vrr.rs`).

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Rectangle, Transform};

use super::{ModesetVrr, VrrTry};
use crate::output::PlaneFlags;
use crate::output::drm::{ScanoutChain, ScanoutError};
use crate::testkit::fake_scanout::{CommitFailure, FakeScanout};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

type Chain = FakeScanout<MemfdAllocator>;

/// A fake chain on a 64x48 output, its renderer and journal, and a part that changes on
/// every frame drawn by [`frame`](Rig::frame) or [`draw`](Rig::draw).
struct Rig {
    chain: Chain,
    device: DeviceState,
    /// The chain draws the mode of this output, which it follows weakly.
    _output: Output,
    renderer: RecordingRenderer,
    journal: TtyJournal,
    part: Id,
    commit: CommitCounter,
}

impl Rig {
    fn new() -> Self {
        let output = Output::new(
            "vrr-test".into(),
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
                size: (64, 48).into(),
                refresh: 60_000,
            }),
            Some(Transform::Normal),
            Some(Scale::Integer(1)),
            Some((0, 0).into()),
        );
        let formats: FormatSet = [Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]
        .into_iter()
        .collect();
        let journal = TtyJournal::new();
        let device = DeviceState::new();
        let chain = FakeScanout::new(
            &output,
            MemfdAllocator::new(),
            formats,
            journal.clone(),
            device.clone(),
        );
        Self {
            chain,
            device,
            _output: output,
            renderer: RecordingRenderer::new(),
            journal,
            part: Id::new(),
            commit: CommitCounter::default(),
        }
    }

    /// A rig whose CRTC is lit: its first frame (a modeset) was queued and flipped.
    fn lit() -> Self {
        let mut rig = Self::new();
        rig.frame().expect("the first frame is queued");
        rig.journal.take();
        rig
    }

    /// Draws a changed frame, queues it and flips it.
    fn frame(&mut self) -> Result<(), ScanoutError> {
        self.draw();
        self.chain.queue()?;
        self.chain.flipped()?;
        Ok(())
    }

    /// Draws the part changed.
    fn draw(&mut self) {
        self.commit.increment();
        self.redraw();
    }

    /// Draws the part as it is, and says whether the draw gave a frame to queue.
    fn redraw(&mut self) -> bool {
        let part = SolidColorRenderElement::new(
            self.part.clone(),
            Rectangle::new((8, 8).into(), (16, 16).into()),
            self.commit,
            Color32F::new(1.0, 0.0, 0.0, 1.0),
            Kind::Unspecified,
        );
        self.chain
            .draw(&mut self.renderer, &[part], PlaneFlags::COMPOSITE)
            .expect("a frame is drawn")
            .changed
    }

    /// Redraws the unchanged part, queueing and flipping, until a redraw has nothing to show
    /// (every swapchain buffer holds the part).
    ///
    /// # Panics
    /// If a redraw still shows something after a few: a bound, so that a regression fails
    /// the test instead of spinning.
    fn settle(&mut self) {
        for _ in 0..8 {
            if !self.redraw() {
                self.journal.take();
                return;
            }
            self.chain.queue().expect("queued");
            self.chain.flipped().expect("flipped");
        }
        panic!("the chain did not settle");
    }

    /// The journal's VRR tries since it was last taken.
    fn tries(&self) -> Vec<TtyEntry> {
        self.journal
            .take()
            .into_iter()
            .filter(|entry| matches!(entry, TtyEntry::TryVrr { .. }))
            .collect()
    }
}

fn tried(on: bool, outcome: Option<VrrTry>) -> TtyEntry {
    TtyEntry::TryVrr { on, outcome }
}

#[test]
fn a_value_kms_takes_without_a_modeset_rides_on_the_next_page_flip() {
    let mut rig = Rig::lit();

    assert_eq!(rig.chain.try_vrr(true).unwrap(), VrrTry::Prepared);
    assert!(!rig.chain.vrr_enabled(), "nothing is committed by the try");
    rig.frame().unwrap();

    assert_eq!(rig.tries(), [tried(true, Some(VrrTry::Prepared))]);
    let queued = rig.chain.queued();
    assert!(!queued[queued.len() - 1].modeset);
    assert_eq!(rig.chain.queued_vrr(), [false, true]);
    assert!(rig.chain.vrr_enabled());
}

#[test]
fn a_value_rides_on_a_page_flip_of_its_own_when_nothing_else_changed() {
    let mut rig = Rig::lit();
    rig.settle();
    let before = rig.chain.queued_vrr().len();

    for on in [true, false] {
        assert_eq!(rig.chain.try_vrr(on).unwrap(), VrrTry::Prepared);
        assert!(rig.redraw(), "a frame carrying VRR alone is not empty");
        let queued = rig.chain.queue().expect("the VRR-only frame is queued");
        assert!(rig.chain.flipped().unwrap());

        assert!(!queued.modeset);
        assert_eq!(rig.chain.vrr_enabled(), on);
        assert!(
            !rig.redraw(),
            "once carried, an unchanged frame is empty again"
        );
    }
    assert_eq!(rig.chain.queued_vrr()[before..], [true, false]);
}

#[test]
fn a_value_refused_without_a_modeset_changes_nothing_and_reserves_no_modeset() {
    let mut rig = Rig::lit();
    rig.chain.set_vrr_needs_modeset(true);

    assert_eq!(rig.chain.try_vrr(true).unwrap(), VrrTry::Refused);
    rig.frame().unwrap();

    assert_eq!(rig.tries(), [tried(true, Some(VrrTry::Refused))]);
    assert!(rig.chain.queued().iter().skip(1).all(|q| !q.modeset));
    assert_eq!(rig.chain.queued_vrr(), [false, false]);
    assert!(!rig.chain.vrr_enabled());
}

#[test]
fn a_try_before_the_first_modeset_is_busy() {
    let mut rig = Rig::new();

    assert_eq!(rig.chain.try_vrr(true).unwrap(), VrrTry::Busy);
    rig.frame().unwrap();

    assert_eq!(rig.tries(), [tried(true, Some(VrrTry::Busy))]);
    assert_eq!(rig.chain.queued_vrr(), [false]);
}

#[test]
fn a_refused_queue_puts_the_prepared_value_back() {
    let mut rig = Rig::lit();
    rig.chain.try_vrr(true).unwrap();
    rig.draw();
    rig.chain.fail_next_queue(CommitFailure::Kms);

    assert!(rig.chain.queue().is_err());
    rig.frame().unwrap();

    assert_eq!(rig.chain.queued_vrr(), [false, false]);
    assert!(!rig.chain.vrr_enabled());
}

#[test]
fn a_resume_or_dpms_off_drops_a_value_no_flip_carried() {
    let mut rig = Rig::lit();
    rig.chain.try_vrr(true).unwrap();
    rig.chain.resume().unwrap();
    rig.frame().unwrap();
    assert!(!rig.chain.vrr_enabled());

    rig.chain.try_vrr(true).unwrap();
    rig.chain.turn_off().unwrap();
    rig.frame().unwrap();

    assert_eq!(rig.chain.queued_vrr(), [false, false, false]);
    assert!(!rig.chain.vrr_enabled());
}

#[test]
fn asking_for_the_pending_or_the_current_value_again_needs_no_test() {
    let mut rig = Rig::lit();
    rig.chain.set_vrr_needs_modeset(true);

    assert_eq!(rig.chain.try_vrr(false).unwrap(), VrrTry::Prepared);
    rig.chain.set_vrr_needs_modeset(false);
    rig.chain.try_vrr(true).unwrap();
    rig.chain.set_vrr_needs_modeset(true);
    assert_eq!(rig.chain.try_vrr(true).unwrap(), VrrTry::Prepared);
    assert_eq!(rig.chain.try_vrr(false).unwrap(), VrrTry::Prepared);
    rig.frame().unwrap();

    assert_eq!(rig.chain.queued_vrr(), [false, false]);
}

#[test]
fn the_next_value_is_the_prepared_one_until_a_commit_settles_it() {
    let mut rig = Rig::lit();
    assert!(!rig.chain.next_vrr());

    rig.chain.try_vrr(true).unwrap();
    assert!(rig.chain.next_vrr());
    rig.chain.resume().unwrap();
    assert!(!rig.chain.next_vrr(), "put back");

    rig.chain.try_vrr(true).unwrap();
    rig.frame().unwrap();
    assert!(rig.chain.next_vrr());
    rig.chain.try_vrr(false).unwrap();
    assert!(!rig.chain.next_vrr());
    rig.chain.try_vrr(true).unwrap();
    assert!(rig.chain.next_vrr(), "back to the CRTC's value");
}

#[test]
fn an_inactive_device_refuses_the_try_and_keeps_the_value() {
    let mut rig = Rig::lit();
    rig.chain.try_vrr(true).unwrap();
    rig.chain.set_active(false);

    assert!(matches!(
        rig.chain.try_vrr(false),
        Err(ScanoutError::Inactive)
    ));
    assert_eq!(
        rig.tries(),
        [tried(true, Some(VrrTry::Prepared)), tried(false, None)]
    );
    rig.chain.set_active(true);
    rig.frame().unwrap();
    assert!(rig.chain.vrr_enabled());
}

/// The device records what each commit wrote (Smithay writes VRR_ENABLED in every commit and
/// page flip): the CRTC's value changes only with the commits that carried a new one.
#[test]
fn each_queued_commit_writes_its_value_to_the_device() {
    let mut rig = Rig::lit();
    let crtc = crate::testkit::fake_color_kms::dp2::CRTC;
    assert_eq!(
        rig.device.vrr_enabled(crtc),
        Some(false),
        "the first modeset wrote it"
    );

    rig.chain.try_vrr(true).unwrap();
    rig.frame().unwrap();
    rig.frame().unwrap();
    rig.chain.try_vrr(false).unwrap();
    rig.frame().unwrap();

    assert_eq!(rig.device.vrr_changes(crtc), [false, true, false]);
}

/// A value set for a modeset rides on the next commit only while that commit is a modeset
/// anyway (the first one, after DPMS off): on a lit CRTC nothing is set or tested.
#[test]
fn a_value_set_for_a_modeset_rides_only_on_a_modeset_made_anyway() {
    let mut rig = Rig::new();

    assert_eq!(rig.chain.vrr_in_modeset(true).unwrap(), ModesetVrr::Set);
    assert!(rig.chain.next_vrr());
    assert!(!rig.chain.vrr_change_pending(), "no flip is waited for");
    rig.frame().unwrap();
    assert!(rig.chain.queued()[0].modeset);
    assert!(rig.chain.vrr_enabled());

    assert_eq!(
        rig.chain.vrr_in_modeset(false).unwrap(),
        ModesetVrr::NoModeset
    );
    assert!(rig.chain.next_vrr(), "nothing set on a lit CRTC");
    rig.chain.turn_off().unwrap();
    assert_eq!(rig.chain.vrr_in_modeset(false).unwrap(), ModesetVrr::Set);
    rig.frame().unwrap();

    assert_eq!(rig.chain.queued_vrr(), [true, false]);
    assert!(
        rig.chain.queued().iter().all(|q| q.modeset),
        "no modeset of its own"
    );
    assert_eq!(
        rig.journal
            .take()
            .into_iter()
            .filter(|e| matches!(e, TtyEntry::ModesetVrr { .. }))
            .collect::<Vec<_>>(),
        [
            TtyEntry::ModesetVrr {
                on: true,
                outcome: Some(ModesetVrr::Set)
            },
            TtyEntry::ModesetVrr {
                on: false,
                outcome: Some(ModesetVrr::Set)
            },
        ]
    );
}

/// A value set for a modeset waits for it: a try meanwhile is busy, and a modeset KMS
/// refused leaves it for the next.
#[test]
fn a_value_set_for_a_modeset_outlives_a_refused_modeset() {
    let mut rig = Rig::new();
    rig.chain.vrr_in_modeset(true).unwrap();
    assert_eq!(rig.chain.try_vrr(false).unwrap(), VrrTry::Busy);
    rig.draw();
    rig.chain.fail_next_queue(CommitFailure::Kms);
    assert!(rig.chain.queue().is_err());

    rig.frame().unwrap();

    assert_eq!(rig.chain.queued_vrr(), [true]);
    assert!(rig.chain.vrr_enabled());
}

/// DPMS off clears the CRTC (Smithay's `clear`), and the modeset that lights it again writes
/// the value the next commit holds; within the session a resume reads the CRTC back and
/// flips with its value.
#[test]
fn a_resume_reads_the_crtcs_value_back() {
    let mut rig = Rig::lit();
    rig.chain.try_vrr(true).unwrap();
    rig.frame().unwrap();

    rig.chain.resume().unwrap();
    rig.frame().unwrap();
    rig.chain.turn_off().unwrap();
    rig.frame().unwrap();

    let queued = rig.chain.queued();
    assert!(!queued[2].modeset, "the resume within the session flips");
    assert!(queued[3].modeset, "lit again after DPMS off");
    assert_eq!(rig.chain.queued_vrr(), [false, true, true, true]);
    assert!(rig.chain.vrr_enabled());
}

/// cp-m5a-p-review P3-4: a value prepared before the session paused is not put back by a
/// queue the inactive device refuses (it fails before taking the frame), but by the resume;
/// the frame after the activation writes the CRTC's value.
#[test]
fn a_value_prepared_before_a_pause_is_put_back_by_the_resume() {
    let mut rig = Rig::lit();
    rig.chain.try_vrr(true).unwrap();
    rig.draw();
    rig.chain.set_active(false);

    assert!(matches!(rig.chain.queue(), Err(ScanoutError::Inactive)));
    assert!(rig.chain.next_vrr(), "still prepared while paused");
    rig.chain.set_active(true);
    rig.chain.turn_outputs_off();
    rig.chain.resume().unwrap();
    assert!(!rig.chain.next_vrr(), "put back by the resume");
    rig.frame().unwrap();

    assert_eq!(rig.chain.queued_vrr(), [false, false]);
    assert!(rig.chain.queued()[1].modeset);
    assert!(!rig.chain.vrr_enabled());
}

/// cp-m5a-p-review P3-1: a kernel that refuses the value only together with a frame that
/// changes what the CRTC shows. The frame of a change is refused and the value put back; a
/// frame that only shows the one on screen again carries it.
#[test]
fn a_device_that_refuses_the_value_with_other_changes_takes_it_alone() {
    let mut rig = Rig::lit();
    rig.settle();
    rig.chain.refuse_vrr_with_changes(true);

    rig.chain.try_vrr(true).unwrap();
    rig.draw();
    assert!(matches!(rig.chain.queue(), Err(ScanoutError::Kms(_))));
    assert!(!rig.chain.next_vrr(), "put back");
    rig.settle();
    rig.chain.try_vrr(true).unwrap();
    assert!(rig.redraw(), "a frame of its own");
    rig.chain.queue().expect("the value alone is taken");
    rig.chain.flipped().unwrap();

    assert!(rig.chain.vrr_enabled());
}
