// SPDX-License-Identifier: GPL-3.0-or-later
//! The gamma ramp of one CRTC (ADR-046): the ramp its output is to show, the ramp its
//! GAMMA_LUT holds as kokeWM wrote it, and the property blob of that one. The CRTC's
//! [`ColorWriter`](super::writer::ColorWriter) makes the commits; this keeps what they are to
//! write and what they left.
//!
//! The blob lives exactly while kokeWM's ramp is on the CRTC: made for the commit that puts
//! the ramp there, and destroyed once a commit puts another one or none there, or fails. A
//! ramp held back (the output shows HDR, or kokeWM gave the VT away) keeps no blob. The
//! census counts the blobs under [`GAMMA_BLOB`].

use std::io;
use std::mem;

use koke_resource::census::{Census, CensusKey, Tracked};

use super::request::BlobId;
use super::writer::ColorKms;
use crate::output::correction::GammaRamp;

/// The census key of the blobs of the ramps on the CRTCs.
pub(crate) const GAMMA_BLOB: CensusKey = CensusKey::new("kms.gamma_blob");

/// How a ramp is put on its CRTC in a commit of its own. Neither way allows a modeset.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RampCommit {
    /// At the next vblank, without waiting, with a page-flip event: for a lit CRTC with no
    /// flip pending.
    Flip,
    /// At once, waiting for what is pending on the CRTC, without an event: for a CRTC that is
    /// off (KMS gives no event of one), and before the device is let go.
    AtOnce,
}

/// Why a CRTC did not take its ramp.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RampError {
    /// Not now, which says nothing of the ramp: the device is paused, this process is not
    /// the DRM master, or the CRTC is busy with an earlier commit. The ramp stays due.
    #[error("the CRTC takes no gamma ramp now: {0}")]
    NotNow(#[source] io::Error),
    /// KMS does not take this ramp: it is given up until another one is wanted
    /// ([`CrtcRamp::take_refusal`]).
    #[error("KMS refused the gamma ramp: {0}")]
    Refused(#[source] io::Error),
}

impl RampError {
    /// The device is paused: its fd is not to be used.
    pub(crate) fn paused() -> Self {
        Self::NotNow(io::Error::other("the DRM device is paused"))
    }
}

/// A ramp and the blob that holds it, counted.
struct RampBlob {
    id: BlobId,
    ramp: GammaRamp,
    counted: Tracked,
}

/// What a commit writes to GAMMA_LUT: a ramp's blob, or none for the identity.
#[derive(Default)]
pub(super) struct RampWrite {
    /// The blob to name.
    blob: Option<BlobId>,
    /// The blob made for this write; `None` if the CRTC's own is named, or none.
    made: Option<RampBlob>,
}

impl RampWrite {
    /// The value for GAMMA_LUT.
    pub(super) fn blob(&self) -> Option<BlobId> {
        self.blob
    }

    /// Whether it names a blob no CRTC has yet.
    pub(super) fn is_new(&self) -> bool {
        self.made.is_some()
    }
}

/// The gamma ramp of one CRTC.
pub(super) struct CrtcRamp {
    census: Census,
    wanted: Option<GammaRamp>,
    /// What is on the CRTC; `None` for the identity.
    shown: Option<RampBlob>,
    /// KMS does not take the wanted ramp.
    given_up: bool,
    /// ... which nobody was told yet.
    refusal: bool,
    /// The ramp stays off the CRTC: kokeWM is giving the device away.
    withheld: bool,
    /// KMS did not take the identity in place of what is on the CRTC: no commit is due for it
    /// alone.
    stuck: bool,
    /// The commits in a row that KMS refused although it took their test.
    odd_refusals: u32,
}

/// The commits of a ramp that KMS may refuse in a row while it takes their test.
const ODD_REFUSALS: u32 = 10;

impl CrtcRamp {
    /// No ramp wanted, and the identity on the CRTC.
    pub(super) fn new(census: &Census) -> Self {
        Self {
            census: census.clone(),
            wanted: None,
            shown: None,
            given_up: false,
            refusal: false,
            withheld: false,
            stuck: false,
            odd_refusals: 0,
        }
    }

    /// The output is to show `ramp` from now on, whenever it can.
    pub(super) fn want(&mut self, ramp: Option<GammaRamp>) {
        if self.wanted != ramp {
            self.wanted = ramp;
            self.given_up = false;
            self.refusal = false;
            self.stuck = false;
            self.odd_refusals = 0;
        }
    }

    /// Whether the wanted ramp is to stay off the CRTC from now on (its output shows no
    /// ramp then) or not.
    pub(super) fn withhold(&mut self, withheld: bool) {
        self.withheld = withheld;
    }

    /// What the CRTC is to hold now: the wanted ramp, but the identity while the output shows
    /// `pq`, and while the ramp is withheld or given up.
    fn target(&self, pq: bool) -> Option<&GammaRamp> {
        let kept_off = pq || self.withheld || self.given_up;
        self.wanted.as_ref().filter(|_| !kept_off)
    }

    /// Whether the CRTC holds another ramp than it is to hold now, and KMS may take that one.
    pub(super) fn is_due(&self, pq: bool) -> bool {
        let target = self.target(pq);
        target != self.shown.as_ref().map(|shown| &shown.ramp) && (target.is_some() || !self.stuck)
    }

    /// Whether a ramp is on the CRTC.
    pub(super) fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// The write that puts on the CRTC what it is to hold now, for one commit, which ends in
    /// [`written`](Self::written) or [`dropped`](Self::dropped). A ramp whose blob cannot be
    /// made is given up, for the identity.
    pub(super) fn prepare(&mut self, kms: &mut impl ColorKms, pq: bool) -> RampWrite {
        let Some(ramp) = self.target(pq).cloned() else {
            return RampWrite::default();
        };
        if let Some(shown) = self.shown.as_ref().filter(|shown| shown.ramp == ramp) {
            return RampWrite {
                blob: Some(shown.id),
                made: None,
            };
        }
        match kms.create_blob(&color_lut(&ramp)) {
            Ok(id) => RampWrite {
                blob: Some(id),
                made: Some(RampBlob {
                    id,
                    ramp,
                    counted: self.census.track(GAMMA_BLOB),
                }),
            },
            Err(e) => {
                tracing::warn!(%e, "KMS made no blob for a gamma ramp");
                self.give_up();
                RampWrite::default()
            }
        }
    }

    /// The commit of `write` went through.
    pub(super) fn written(&mut self, kms: &mut impl ColorKms, write: RampWrite) {
        if write.made.is_some() || write.blob.is_none() {
            let replaced = mem::replace(&mut self.shown, write.made);
            destroy(kms, replaced);
        }
        self.stuck = false;
        self.odd_refusals = 0;
    }

    /// The commit of `write` was not made, or failed: the CRTC keeps what it held.
    pub(super) fn dropped(&mut self, kms: &mut impl ColorKms, write: RampWrite) {
        destroy(kms, write.made);
    }

    /// KMS does not take the wanted ramp: the CRTC is to hold the identity until another is
    /// wanted.
    pub(super) fn give_up(&mut self) {
        self.given_up = true;
        self.refusal = self.wanted.is_some();
        self.odd_refusals = 0;
    }

    /// KMS does not take even the identity: what is on the CRTC stays there for now, and no
    /// commit is due for it. It goes with the next commit that is made anyway.
    pub(super) fn give_up_the_identity(&mut self) {
        self.stuck = true;
        self.odd_refusals = 0;
    }

    /// KMS refused a commit whose test it took. Whether to try again, which ends some day.
    pub(super) fn try_again(&mut self) -> bool {
        self.odd_refusals += 1;
        self.odd_refusals < ODD_REFUSALS
    }

    /// Whether the wanted ramp was given up since this was asked last.
    pub(super) fn take_refusal(&mut self) -> bool {
        mem::take(&mut self.refusal)
    }

    /// Destroys the blob on the CRTC, for a writer that is replaced: the CRTC keeps the ramp
    /// until another commit.
    pub(super) fn release(&mut self, kms: &mut impl ColorKms) {
        destroy(kms, self.shown.take());
    }

    /// Lets the blob on the CRTC go without an ioctl, for a writer let go with its device.
    pub(super) fn leave_to_fd_close(&mut self) {
        self.shown = None;
    }

    /// Counts the blob on the CRTC for good: its writer went without a
    /// [`release`](Self::release), and the kernel keeps it until the fd closes.
    pub(super) fn leak(&mut self) {
        if let Some(shown) = self.shown.take() {
            tracing::warn!(
                blob = shown.id.0,
                "a color writer is dropped without a release: its gamma blob lives until the fd closes"
            );
            mem::forget(shown.counted);
        }
    }
}

/// Destroys `blob` if there is one. A blob KMS cannot destroy is only logged: the kernel
/// destroys it with the fd at the latest.
fn destroy(kms: &mut impl ColorKms, blob: Option<RampBlob>) {
    if let Some(blob) = blob
        && let Err(e) = kms.destroy_blob(blob.id)
    {
        tracing::warn!(blob = blob.id.0, "cannot destroy a gamma ramp's blob: {e}");
    }
}

/// `ramp` as GAMMA_LUT's blob holds it: a `struct drm_color_lut` (red, green, blue and a
/// reserved 0, each 16 bits) for each step.
fn color_lut(ramp: &GammaRamp) -> Vec<u8> {
    ramp.entries()
        .flat_map(|[red, green, blue]| [red, green, blue, 0])
        .flat_map(u16::to_ne_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ramp_is_a_drm_color_lut_for_each_step() {
        let ramp = GammaRamp::from_table(&[1, 2, 3, 4, 5, 6]).expect("a ramp of two steps");

        let bytes = color_lut(&ramp);

        let (values, _) = bytes.as_chunks::<2>();
        let values: Vec<u16> = values.iter().map(|v| u16::from_ne_bytes(*v)).collect();
        assert_eq!(values, [1, 3, 5, 0, 2, 4, 6, 0]);
    }
}
