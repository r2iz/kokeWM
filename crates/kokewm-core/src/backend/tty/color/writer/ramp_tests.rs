// SPDX-License-Identifier: GPL-3.0-or-later
//! The gamma ramp a color writer keeps on its CRTC (ADR-046 decisions 4 to 7), on the
//! KMS fake of DP-2: with the color writes, in commits of its own, held back by HDR and by a
//! withdrawal, and refused.

use koke_resource::census::Census;
use rustix::io::Errno;

use super::{ColorWriter, CommitMode, PROPERTY_BLOB};
use crate::assert_census_eq;
use crate::backend::tty::color::ramp::{GAMMA_BLOB, RampCommit, RampError};
use crate::backend::tty::color::request::{BlobId, ColorProperties, PropertyWrite};
use crate::backend::tty::color::{
    ColorApplyError, Colorspace, ConnectorColorState, HdrStaticMetadata,
};
use crate::output::correction::GammaRamp;
use crate::testkit::fake_color_kms::{FakeColorKms, dp2, dp2_color_properties};

const SDR: ConnectorColorState = ConnectorColorState::SDR;

fn hdr() -> ConnectorColorState {
    ConnectorColorState {
        colorspace: Colorspace::Bt2020Rgb,
        hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(1107.0, 400.0, 0.005)),
        max_bpc: 10,
    }
}

/// A ramp whose blue ends at `blue`.
fn ramp(blue: u16) -> GammaRamp {
    let steps = usize::try_from(dp2::GAMMA_LUT_SIZE).expect("a size");
    let channel = |full: u16| {
        (0..steps).map(move |i| {
            u16::try_from(usize::from(full) * i / (steps - 1)).expect("no more than full")
        })
    };
    let table: Vec<u16> = channel(u16::MAX)
        .chain(channel(u16::MAX))
        .chain(channel(blue))
        .collect();
    GammaRamp::from_table(&table).expect("a ramp")
}

/// A writer of DP-2 on the fake, which wrote `state` and wants `wanted`.
struct Rig {
    census: Census,
    kms: FakeColorKms,
    writer: ColorWriter,
}

impl Rig {
    fn new(state: ConnectorColorState, wanted: Option<GammaRamp>) -> Self {
        let census = Census::default();
        let mut kms = FakeColorKms::dp2();
        let mut writer = ColorWriter::new(dp2_color_properties(), &census);
        writer.write(&mut kms, &state).expect("the first color");
        writer.want_ramp(wanted);
        Self {
            census,
            kms,
            writer,
        }
    }

    fn write(&mut self, state: &ConnectorColorState) -> Result<(), ColorApplyError> {
        self.writer.write(&mut self.kms, state).map(drop)
    }

    fn write_ramp(&mut self, commit: RampCommit) -> Result<(), RampError> {
        self.writer.write_ramp(&mut self.kms, commit)
    }

    /// The blue of the CRTC's ramp at full, as KMS holds it; `None` for the identity.
    fn blue(&self) -> Option<u16> {
        let blob = self.kms.value(dp2::CRTC, dp2::GAMMA_LUT)?;
        let bytes = self.kms.blob(BlobId(u32::try_from(blob).ok()?))?;
        assert_eq!(
            bytes.len() as u64,
            u64::from(dp2::GAMMA_LUT_SIZE) * 8,
            "a drm_color_lut for each step"
        );
        let full = &bytes[bytes.len() - 8..];
        Some(u16::from_ne_bytes([full[4], full[5]]))
    }

    fn gamma_blobs(&self) -> u64 {
        self.census.snapshot().count(GAMMA_BLOB)
    }

    /// The commits made since the first color's test and commit.
    fn commits(&self) -> &[(CommitMode, Vec<PropertyWrite>)] {
        &self.kms.commits()[2..]
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.writer.leave_to_fd_close();
    }
}

#[test]
fn a_wanted_ramp_is_due_until_a_commit_of_its_own_puts_it_on_the_crtc() {
    for (commit, mode) in [
        (RampCommit::Flip, CommitMode::Flip),
        (RampCommit::AtOnce, CommitMode::AtOnce),
    ] {
        let mut rig = Rig::new(SDR, None);
        assert!(!rig.writer.ramp_due(), "none is wanted");
        rig.writer.want_ramp(Some(ramp(40_000)));
        assert!(rig.writer.ramp_due());
        assert!(rig.commits().is_empty(), "wanting commits nothing");

        rig.write_ramp(commit).expect("the ramp");

        let blob = rig.kms.owned_blobs()[0];
        let gamma = PropertyWrite {
            object: dp2::CRTC,
            property: dp2::GAMMA_LUT,
            value: u64::from(blob.0),
        };
        assert_eq!(
            rig.commits(),
            [(mode, vec![gamma])],
            "GAMMA_LUT alone, not tested first"
        );
        assert_eq!(rig.blue(), Some(40_000));
        assert!(!rig.writer.ramp_due());
        assert_eq!(rig.gamma_blobs(), 1);
        assert_eq!(rig.census.snapshot().count(PROPERTY_BLOB), 0);
    }
}

#[test]
fn a_new_ramp_replaces_the_blob_and_none_puts_the_identity_back() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));
    rig.write_ramp(RampCommit::Flip).expect("the ramp");
    let first = rig.kms.owned_blobs();

    rig.writer.want_ramp(Some(ramp(20_000)));
    assert!(rig.writer.ramp_due());
    rig.write_ramp(RampCommit::Flip).expect("the next ramp");
    assert_eq!(rig.blue(), Some(20_000));
    assert_eq!(rig.kms.owned_blobs().len(), 1);
    assert_ne!(rig.kms.owned_blobs(), first);

    rig.writer.want_ramp(None);
    assert!(rig.writer.ramp_due());
    rig.write_ramp(RampCommit::Flip).expect("the identity");
    assert_eq!(rig.kms.value(dp2::CRTC, dp2::GAMMA_LUT), Some(0));
    assert!(rig.kms.owned_blobs().is_empty());
    assert_eq!(rig.gamma_blobs(), 0);
}

/// gammastep sends the same ramp every few seconds.
#[test]
fn an_equal_ramp_is_not_due_again() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));
    rig.write_ramp(RampCommit::Flip).expect("the ramp");

    rig.writer.want_ramp(Some(ramp(40_000)));

    assert!(!rig.writer.ramp_due());
}

/// ADR-046 decision 6: PQ carries no SDR ramp. It is held back while the output shows HDR,
/// and comes with the commit that puts SDR back.
#[test]
fn hdr_holds_the_ramp_back_and_sdr_brings_it_in_the_same_commit() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));
    rig.write_ramp(RampCommit::Flip).expect("the ramp");

    rig.write(&hdr()).expect("HDR");
    assert_eq!(rig.blue(), None, "the identity comes with the metadata");
    assert_eq!(rig.gamma_blobs(), 0);
    assert!(!rig.writer.ramp_due(), "held back, not due");

    rig.writer.want_ramp(Some(ramp(20_000)));
    assert!(!rig.writer.ramp_due(), "a ramp set during HDR waits too");
    let commits = rig.commits().len();
    rig.write(&SDR).expect("SDR");
    assert_eq!(
        rig.commits().len(),
        commits + 2,
        "the switch's test and commit only"
    );
    assert_eq!(rig.blue(), Some(20_000));
    assert!(!rig.writer.ramp_due());
}

/// 10-bit SDR is SDR: its signal is what the ramp is for.
#[test]
fn ten_bit_sdr_shows_the_ramp() {
    let mut rig = Rig::new(ConnectorColorState::SDR_10BPC, Some(ramp(40_000)));
    assert!(rig.writer.ramp_due());

    rig.write(&ConnectorColorState::SDR_10BPC).expect("SDR");

    assert_eq!(rig.blue(), Some(40_000));
}

/// The device was turned off and on (a VT switch, a resume): the color each head is given
/// brings its ramp, whatever another DRM master left.
#[test]
fn a_color_write_brings_the_ramp_over_what_another_master_left() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));
    rig.write_ramp(RampCommit::Flip).expect("the ramp");
    rig.kms.set_value(dp2::CRTC, dp2::GAMMA_LUT, 0);

    rig.write(&SDR).expect("SDR");

    assert_eq!(rig.blue(), Some(40_000));
    let commits = rig.commits().len();
    rig.write(&SDR).expect("SDR");
    assert_eq!(rig.commits().len(), commits, "KMS reports it all already");
}

/// ADR-046 decision 7: before kokeWM gives the VT away nothing of its ramp is left, and no
/// color write brings it back until the way back; it stays wanted all the while.
#[test]
fn a_withdrawn_ramp_leaves_the_identity_until_it_is_let_back() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));
    rig.write_ramp(RampCommit::Flip).expect("the ramp");

    rig.writer
        .withdraw_ramp(&mut rig.kms)
        .expect("the identity");

    let (mode, writes) = rig.commits().last().expect("a commit");
    assert_eq!(*mode, CommitMode::AtOnce);
    assert_eq!(writes.len(), 1);
    assert_eq!(rig.blue(), None);
    assert!(rig.kms.owned_blobs().is_empty());
    assert!(!rig.writer.ramp_due());
    rig.write(&ConnectorColorState::SDR_10BPC).expect("SDR");
    assert_eq!(rig.blue(), None, "kokeWM is still leaving");

    rig.writer.let_ramp_back();
    assert!(rig.writer.ramp_due());
    rig.write(&SDR).expect("the activation's color");
    assert_eq!(rig.blue(), Some(40_000));
}

#[test]
fn withdrawing_no_ramp_commits_nothing() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));

    rig.writer.withdraw_ramp(&mut rig.kms).expect("nothing");

    assert!(rig.commits().is_empty());
    assert!(
        !rig.writer.ramp_due(),
        "nor does it come before the way back"
    );
}

/// A ramp KMS does not take, in a test either, is given up, once, until the client sets
/// another.
#[test]
fn a_ramp_kms_refuses_is_given_up_until_another_is_wanted() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));
    rig.kms.refuse_next(CommitMode::Flip, Errno::INVAL);
    rig.kms.refuse_next(CommitMode::TestRamp, Errno::INVAL);

    let refused = rig.write_ramp(RampCommit::Flip).unwrap_err();

    assert!(matches!(refused, RampError::Refused(_)), "{refused:?}");
    assert!(rig.kms.owned_blobs().is_empty());
    assert_eq!(rig.gamma_blobs(), 0);
    assert!(!rig.writer.ramp_due(), "not tried again");
    assert!(rig.writer.take_ramp_refusal());
    assert!(!rig.writer.take_ramp_refusal(), "told once");
    rig.write(&SDR).expect("SDR");
    assert_eq!(rig.blue(), None, "nor with a color write");

    rig.writer.want_ramp(Some(ramp(20_000)));
    assert!(rig.writer.ramp_due());
    rig.write_ramp(RampCommit::Flip).expect("the next ramp");
    assert_eq!(rig.blue(), Some(20_000));
}

/// A flip still pending (EBUSY), a DRM master taken away before the pause is told (EACCES,
/// EPERM) and a flip refused though a test passes (a CRTC that went off: EINVAL) say nothing
/// of the ramp: it stays due.
#[test]
fn a_ramp_kms_takes_not_now_stays_due() {
    for errno in [Errno::BUSY, Errno::ACCESS, Errno::PERM, Errno::INVAL] {
        let mut rig = Rig::new(SDR, Some(ramp(40_000)));
        rig.kms.refuse_next(CommitMode::Flip, errno);

        let refused = rig.write_ramp(RampCommit::Flip).unwrap_err();

        assert!(matches!(refused, RampError::NotNow(_)), "{refused:?}");
        assert!(rig.kms.owned_blobs().is_empty(), "{errno:?}");
        assert!(rig.writer.ramp_due(), "{errno:?}");
        assert!(!rig.writer.take_ramp_refusal(), "{errno:?}");
    }
}

/// The test that tells a ramp KMS does not take from a bad moment allows no more than the
/// commit it is made for: with a modeset it would pass every time, and the ramp would be tried
/// for ever (Codex G2).
#[test]
fn a_ramp_that_needs_a_modeset_is_given_up() {
    for commit in [RampCommit::Flip, RampCommit::AtOnce] {
        let mut rig = Rig::new(SDR, Some(ramp(40_000)));
        rig.kms.needs_modeset(dp2::GAMMA_LUT, true);

        let refused = rig.write_ramp(commit).unwrap_err();

        assert!(matches!(refused, RampError::Refused(_)), "{refused:?}");
        assert!(rig.writer.take_ramp_refusal(), "{commit:?}");
        assert!(!rig.writer.ramp_due(), "{commit:?}");
        assert!(rig.kms.owned_blobs().is_empty(), "{commit:?}");
    }
}

/// A refusal that no test repeats is taken for one of the moment, but not for ever; another
/// ramp has as many tries again (Codex G2).
#[test]
fn a_ramp_refused_again_and_again_is_given_up_although_its_tests_pass() {
    let mut rig = Rig::new(SDR, Some(ramp(40_000)));
    for blue in [40_000, 20_000] {
        rig.writer.want_ramp(Some(ramp(blue)));
        let mut tries = 0;
        while rig.writer.ramp_due() {
            rig.kms.refuse_next(CommitMode::Flip, Errno::INVAL);
            rig.write_ramp(RampCommit::Flip).unwrap_err();
            tries += 1;
            assert!(tries <= 100, "it is tried for ever");
        }
        assert!(tries >= 5, "{tries} tries only");
        assert!(rig.writer.take_ramp_refusal());
    }
    // A busy CRTC and a master taken away say nothing of the ramp, however often.
    rig.writer.want_ramp(Some(ramp(30_000)));
    for errno in [Errno::BUSY, Errno::ACCESS].repeat(50) {
        rig.kms.refuse_next(CommitMode::Flip, errno);
        rig.write_ramp(RampCommit::Flip).unwrap_err();
        assert!(rig.writer.ramp_due());
    }
    rig.write_ramp(RampCommit::Flip).expect("the ramp");
    assert_eq!(rig.blue(), Some(30_000));
}

/// The identity that KMS refuses is not tried again and again, but the ramp is still there
/// (Codex G1): it goes with the next color, before the VT is given away, or as the device is.
#[test]
fn a_ramp_that_could_not_be_taken_off_still_goes_at_the_next_chance() {
    let stuck = || {
        let mut rig = Rig::new(SDR, Some(ramp(40_000)));
        rig.write_ramp(RampCommit::Flip).expect("the ramp");
        rig.writer.want_ramp(None);
        rig.kms.needs_modeset(dp2::GAMMA_LUT, true);
        rig.write_ramp(RampCommit::Flip).unwrap_err();
        assert!(!rig.writer.ramp_due(), "not tried again");
        assert!(!rig.writer.take_ramp_refusal(), "no ramp was refused");
        assert_eq!(rig.blue(), Some(40_000), "what the CRTC shows");
        assert_eq!(rig.gamma_blobs(), 1, "it is counted as long");
        rig.kms.needs_modeset(dp2::GAMMA_LUT, false);
        rig
    };

    let mut rig = stuck();
    (rig.writer.withdraw_ramp(&mut rig.kms)).expect("the identity");
    assert_eq!(rig.kms.value(dp2::CRTC, dp2::GAMMA_LUT), Some(0));
    assert_eq!(rig.gamma_blobs(), 0);

    let mut rig = stuck();
    rig.write(&SDR).expect("the same color");
    assert_eq!(rig.kms.value(dp2::CRTC, dp2::GAMMA_LUT), Some(0));
    assert_eq!(rig.gamma_blobs(), 0);

    // The ramp that is there is wanted again, or another one.
    let mut rig = stuck();
    rig.writer.want_ramp(Some(ramp(40_000)));
    assert!(!rig.writer.ramp_due());
    rig.writer.want_ramp(Some(ramp(20_000)));
    rig.write_ramp(RampCommit::Flip).expect("the next ramp");
    assert_eq!(rig.blue(), Some(20_000));
    rig.writer.want_ramp(None);
    assert!(rig.writer.ramp_due(), "the identity is tried anew");
}

/// Night light keeps no output dark: a color KMS takes only without the ramp is written
/// without it, and the ramp is given up.
#[test]
fn a_color_refused_with_the_ramp_is_written_without_it() {
    for mode in [CommitMode::Test, CommitMode::Blocking] {
        let mut rig = Rig::new(ConnectorColorState::SDR_10BPC, Some(ramp(40_000)));
        rig.kms.refuse_next(mode, Errno::INVAL);

        rig.write(&SDR).expect("SDR without the ramp");

        assert_eq!(rig.kms.value(dp2::CONNECTOR, dp2::MAX_BPC), Some(8));
        assert_eq!(rig.blue(), None);
        assert!(rig.kms.owned_blobs().is_empty());
        assert!(rig.writer.take_ramp_refusal(), "{mode:?}");
        assert!(!rig.writer.ramp_due());
    }
}

/// A color KMS refuses with the ramp and without it says nothing of the ramp.
#[test]
fn a_color_refused_with_and_without_the_ramp_keeps_the_ramp_due() {
    let mut rig = Rig::new(ConnectorColorState::SDR_10BPC, Some(ramp(40_000)));
    rig.kms.refuse_next(CommitMode::Test, Errno::INVAL);
    rig.kms.refuse_next(CommitMode::Test, Errno::INVAL);

    let refused = rig.write(&SDR).unwrap_err();

    assert!(
        matches!(refused, ColorApplyError::Refused(_)),
        "{refused:?}"
    );
    assert_eq!(*rig.writer.written(), ConnectorColorState::SDR_10BPC);
    assert!(rig.kms.owned_blobs().is_empty());
    assert!(!rig.writer.take_ramp_refusal());
    assert!(rig.writer.ramp_due());
}

/// logind took the DRM master: the color is not tried without the ramp.
#[test]
fn a_color_refused_for_want_of_the_master_keeps_the_ramp() {
    let mut rig = Rig::new(ConnectorColorState::SDR_10BPC, Some(ramp(40_000)));
    rig.kms.refuse_next(CommitMode::Test, Errno::ACCESS);

    let refused = rig.write(&SDR).unwrap_err();

    assert!(matches!(refused, ColorApplyError::NotMaster), "{refused:?}");
    assert_eq!(rig.commits().len(), 1);
    assert!(rig.writer.ramp_due());
}

#[test]
fn a_ramp_whose_blob_cannot_be_made_is_given_up_and_the_color_written() {
    let mut rig = Rig::new(ConnectorColorState::SDR_10BPC, Some(ramp(40_000)));
    rig.kms.fail_next_blob(Errno::NOMEM);

    rig.write(&SDR).expect("SDR without the ramp");

    assert_eq!(rig.blue(), None);
    assert!(rig.writer.take_ramp_refusal());
}

/// A CRTC without GAMMA_LUT, or whose GAMMA_LUT_SIZE is missing or 0, takes no ramp.
#[test]
fn a_crtc_without_a_gamma_ramp_takes_none() {
    let full = dp2_color_properties();
    assert_eq!(
        ColorWriter::new(full.clone(), &Census::default()).ramp_steps(),
        Some(dp2::GAMMA_LUT_SIZE)
    );
    for (properties, writes_identity) in [
        (
            ColorProperties {
                gamma_lut: None,
                ..full.clone()
            },
            false,
        ),
        (
            ColorProperties {
                gamma_steps: None,
                ..full
            },
            true,
        ),
    ] {
        let census = Census::default();
        let mut kms = FakeColorKms::dp2();
        let mut writer = ColorWriter::new(properties, &census);
        assert_eq!(writer.ramp_steps(), None);

        writer.want_ramp(Some(ramp(40_000)));

        assert!(!writer.ramp_due());
        writer.write(&mut kms, &SDR).expect("SDR");
        assert_eq!(kms.blobs_made(), 0);
        let identity = kms.value(dp2::CRTC, dp2::GAMMA_LUT);
        assert_eq!(identity, writes_identity.then_some(0));
    }
}

#[test]
fn a_released_writer_leaves_no_blob_and_a_dropped_one_is_counted() {
    let census = Census::default();
    let base = census.snapshot();
    let mut kms = FakeColorKms::dp2();
    let shown = |kms: &mut FakeColorKms| {
        let mut writer = ColorWriter::new(dp2_color_properties(), &census);
        writer.want_ramp(Some(ramp(40_000)));
        writer.write(kms, &SDR).expect("SDR");
        assert_eq!(census.snapshot().count(GAMMA_BLOB), 1);
        writer
    };

    let mut released = shown(&mut kms);
    released.release(&mut kms);
    drop(released);
    assert!(kms.owned_blobs().is_empty());
    assert_census_eq!(base, census.snapshot());

    let mut left = shown(&mut kms);
    kms.set_paused(true);
    left.leave_to_fd_close();
    drop(left);
    assert!(kms.calls_while_paused().is_empty());
    assert_census_eq!(base, census.snapshot());
    kms.set_paused(false);

    drop(shown(&mut kms));
    assert_eq!(
        census.snapshot().count(GAMMA_BLOB),
        1,
        "the kernel keeps it until the fd closes"
    );
}
