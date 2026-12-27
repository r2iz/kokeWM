// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes connector color states through KMS and owns the HDR_OUTPUT_METADATA blobs they
//! need. A state KMS reports already is not committed again; a committed one is read back.
//! A blob lives while the connector may hold it: the blob made for a commit that is
//! refused is destroyed at once, the blob a commit replaced right after the commit, and the
//! held blob when the writer is released, or left to the fd's close when the writer is let
//! go with its device. The census counts the blobs under [`PROPERTY_BLOB`], the blob of a
//! writer dropped without either for good.
//!
//! The writer is also the only one that writes its CRTC's GAMMA_LUT (ADR-046): the output's
//! gamma ramp ([`CrtcRamp`]) goes with each color write, and in commits of its own while the
//! color stays. It is held back while the connector shows HDR.

use std::{io, mem};

use koke_resource::census::{Census, CensusKey, Tracked};
use rustix::io::Errno;

use super::ramp::{CrtcRamp, RampCommit, RampError, RampWrite};
use super::request::{self, BlobId, ColorProperties, PropertyWrite};
use super::{ColorApplyError, ConnectorColorState, HdrStaticMetadata, ReadBack};
use crate::output::correction::GammaRamp;

#[cfg(test)]
mod ramp_tests;

/// The census key of the property blobs the writer holds.
pub(crate) const PROPERTY_BLOB: CensusKey = CensusKey::new("kms.property_blob");

/// How a commit is made. The color's ([`Test`](Self::Test), [`Blocking`](Self::Blocking))
/// allow a modeset: i915 modesets for every change of the connector's color state (S3), and
/// refuses it otherwise. The gamma ramp's own ([`RampCommit`]) and their test allow none.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommitMode {
    /// TEST_ONLY.
    Test,
    /// A blocking commit without events (Smithay would take a page-flip event for its own).
    Blocking,
    /// [`RampCommit::Flip`].
    Flip,
    /// [`RampCommit::AtOnce`].
    AtOnce,
    /// TEST_ONLY, of a ramp's own commit.
    TestRamp,
}

impl CommitMode {
    /// Whether the commit changes nothing.
    pub(crate) fn is_test(self) -> bool {
        matches!(self, Self::Test | Self::TestRamp)
    }

    /// Whether KMS may set a mode for the commit.
    pub(crate) fn allows_modeset(self) -> bool {
        matches!(self, Self::Test | Self::Blocking)
    }
}

impl From<RampCommit> for CommitMode {
    fn from(commit: RampCommit) -> Self {
        match commit {
            RampCommit::Flip => Self::Flip,
            RampCommit::AtOnce => Self::AtOnce,
        }
    }
}

/// The KMS operations of a color commit.
pub(crate) trait ColorKms {
    /// Makes a property blob holding `data`.
    fn create_blob(&mut self, data: &[u8]) -> io::Result<BlobId>;
    /// Destroys a blob that [`create_blob`](Self::create_blob) made. A connector that holds
    /// it keeps it until it is replaced there.
    fn destroy_blob(&mut self, blob: BlobId) -> io::Result<()>;
    /// One atomic commit of `writes`, made as `mode` says.
    fn commit(&mut self, writes: &[PropertyWrite], mode: CommitMode) -> io::Result<()>;
    /// The value KMS reports for `property` of the connector or CRTC `object`; `None` if
    /// the object has no such property.
    fn read_value(&self, object: u32, property: u32) -> io::Result<Option<u64>>;
}

/// Writes the color states of one connector and holds the metadata blob of the state the
/// connector was last given. [`release`](Self::release) it, or
/// [`leave_to_fd_close`](Self::leave_to_fd_close) it with its device, before it is dropped:
/// a dropped writer leaves its blob to the kernel, which destroys it with the fd, and keeps
/// it in the census, where a census check finds it.
pub(crate) struct ColorWriter {
    properties: ColorProperties,
    census: Census,
    held: Option<HeldBlob>,
    written: ConnectorColorState,
    ramp: CrtcRamp,
}

/// A blob the writer made, with the metadata it holds.
struct HeldBlob {
    id: BlobId,
    metadata: HdrStaticMetadata,
    counted: Tracked,
}

impl ColorWriter {
    /// A writer for the connector and CRTC of `properties`, holding no blob, counting its
    /// blobs in `census`.
    pub(crate) fn new(properties: ColorProperties, census: &Census) -> Self {
        Self {
            properties,
            census: census.clone(),
            held: None,
            written: ConnectorColorState::SDR,
            ramp: CrtcRamp::new(census),
        }
    }

    /// The state last written, or found on the connector by a write
    /// ([`ConnectorColorState::SDR`] before any).
    pub(crate) fn written(&self) -> &ConnectorColorState {
        &self.written
    }

    /// Writes `state`: makes the blob of its metadata unless the held blob holds it, then
    /// tests and commits the request ([`color_request`](super::request::color_request))
    /// unless KMS reports every value of it already (every color commit is a modeset on
    /// i915; a link gone bad is never reported as the request's good one, so it is trained
    /// again), then reads back the link status, what it wrote and VRR_ENABLED. KMS refusing
    /// the blob, the test or the commit for want of the DRM master (EACCES, EPERM) is
    /// [`ColorApplyError::NotMaster`], any other refusal [`ColorApplyError::Refused`]; then
    /// nothing changed. A read-back that differs, or a bad link, fails once the state is
    /// written: [`written`](Self::written) is `state` all the same.
    ///
    /// The commit brings the wanted ramp, or the identity for a state with HDR metadata. A
    /// state KMS takes only without the ramp is written without it, and the ramp is given up
    /// ([`take_ramp_refusal`](Self::take_ramp_refusal)).
    pub(crate) fn write(
        &mut self,
        kms: &mut impl ColorKms,
        state: &ConnectorColorState,
    ) -> Result<ReadBack, ColorApplyError> {
        let made = match state.hdr_metadata {
            Some(metadata) if self.held.as_ref().is_none_or(|h| h.metadata != metadata) => {
                let id = kms.create_blob(&metadata.to_blob()).map_err(refused)?;
                Some(HeldBlob {
                    id,
                    metadata,
                    counted: self.census.track(PROPERTY_BLOB),
                })
            }
            _ => None,
        };
        let blob = match (&made, &self.held) {
            (Some(new), _) => Some(new.id),
            (None, Some(held)) if state.hdr_metadata.is_some() => Some(held.id),
            (None, _) => None,
        };
        let ramp = self.ramp.prepare(kms, state.hdr_metadata.is_some());
        let committed = self
            .commit_color(kms, state, blob, made.is_some(), &ramp)
            .map(|writes| (writes, false))
            .or_else(|e| match e {
                ColorApplyError::Refused(_) if ramp.blob().is_some() => {
                    let without = RampWrite::default();
                    let writes = self.commit_color(kms, state, blob, made.is_some(), &without)?;
                    tracing::warn!(%e, "KMS takes the color state only without the gamma ramp");
                    Ok((writes, true))
                }
                e => Err(e),
            });
        let (writes, ramp) = match committed {
            Ok((writes, false)) => (writes, ramp),
            Ok((writes, true)) => {
                self.ramp.dropped(kms, ramp);
                self.ramp.give_up();
                (writes, RampWrite::default())
            }
            Err(e) => {
                self.ramp.dropped(kms, ramp);
                destroy(kms, made);
                return Err(e);
            }
        };
        self.ramp.written(kms, ramp);
        // The connector holds the new blob, or none for a state without metadata.
        if made.is_some() || state.hdr_metadata.is_none() {
            let replaced = mem::replace(&mut self.held, made);
            destroy(kms, replaced);
        }
        self.written = *state;
        self.read_back(kms, &writes)
    }

    /// Tests and commits the request of `state`, with the metadata's `blob` (`new` if it is on
    /// no connector yet) and `ramp`, unless KMS reports every value of it already. Returns the
    /// request.
    fn commit_color(
        &self,
        kms: &mut impl ColorKms,
        state: &ConnectorColorState,
        blob: Option<BlobId>,
        new: bool,
        ramp: &RampWrite,
    ) -> Result<Vec<PropertyWrite>, ColorApplyError> {
        let writes = request::color_request(
            &self.properties,
            state.colorspace,
            blob,
            ramp.blob(),
            state.max_bpc,
        )?;
        // A new blob is on no object yet: its state is never reported already.
        let reported = !new
            && !ramp.is_new()
            && writes
                .iter()
                .all(|w| kms.read_value(w.object, w.property).ok().flatten() == Some(w.value));
        if reported {
            tracing::debug!("KMS reports the color state already; nothing is committed");
        } else {
            kms.commit(&writes, CommitMode::Test)
                .and_then(|()| kms.commit(&writes, CommitMode::Blocking))
                .map_err(refused)?;
        }
        Ok(writes)
    }

    /// The steps of the ramps the CRTC takes; `None` if it takes none.
    pub(crate) fn ramp_steps(&self) -> Option<u32> {
        self.properties.gamma_lut.and(self.properties.gamma_steps)
    }

    /// The output is to show `ramp` from now on, or none. Commits nothing: the ramp is
    /// [due](Self::ramp_due) then. Ignored for a CRTC that takes no ramp.
    pub(crate) fn want_ramp(&mut self, ramp: Option<GammaRamp>) {
        if self.ramp_steps().is_some() {
            self.ramp.want(ramp);
        }
    }

    /// Whether the CRTC holds another ramp than it is to hold now: the wanted one, or the
    /// identity while the connector shows HDR and while the ramp is withdrawn or given up. An
    /// identity that KMS refused is not due again until another ramp is wanted.
    pub(crate) fn ramp_due(&self) -> bool {
        self.ramp.is_due(self.written.hdr_metadata.is_some())
    }

    /// Whether a ramp is on the CRTC, due to go or not.
    pub(crate) fn has_ramp(&self) -> bool {
        self.ramp.is_shown()
    }

    /// Whether KMS refused the wanted ramp since this was asked last. The ramp is given up
    /// until another one is wanted.
    pub(crate) fn take_ramp_refusal(&mut self) -> bool {
        self.ramp.take_refusal()
    }

    /// Puts on the CRTC the ramp it is to hold now, in a commit of its own.
    pub(crate) fn write_ramp(
        &mut self,
        kms: &mut impl ColorKms,
        commit: RampCommit,
    ) -> Result<(), RampError> {
        let ramp = self.ramp.prepare(kms, self.written.hdr_metadata.is_some());
        let Some(gamma) = request::gamma_request(&self.properties, ramp.blob()) else {
            return Ok(());
        };
        let Err(e) = kms.commit(&[gamma], commit.into()) else {
            self.ramp.written(kms, ramp);
            return Ok(());
        };
        // An error of the moment (the CRTC is busy, say) is not the ramp's: KMS then still takes
        // the ramp in a test, and the ramp is tried again. Were it refused for something else
        // that no test tells, that would not end by itself.
        let not_now = of_the_moment(&e)
            || match kms.commit(&[gamma], CommitMode::TestRamp) {
                Ok(()) => self.ramp.try_again(),
                Err(e) => of_the_moment(&e),
            };
        let identity = ramp.blob().is_none();
        self.ramp.dropped(kms, ramp);
        if not_now {
            return Err(RampError::NotNow(e));
        }
        if identity {
            self.ramp.give_up_the_identity();
        } else {
            self.ramp.give_up();
        }
        Err(RampError::Refused(e))
    }

    /// Takes the ramp off the CRTC at once, and keeps it off until
    /// [`let_ramp_back`](Self::let_ramp_back): kokeWM is about to give the device away. The
    /// ramp stays wanted. Commits nothing if none is on the CRTC.
    pub(crate) fn withdraw_ramp(&mut self, kms: &mut impl ColorKms) -> Result<(), RampError> {
        self.ramp.withhold(true);
        if self.ramp.is_shown() {
            self.write_ramp(kms, RampCommit::AtOnce)
        } else {
            Ok(())
        }
    }

    /// Lets a [withdrawn](Self::withdraw_ramp) ramp back: it is due again, and goes with the
    /// next color write.
    pub(crate) fn let_ramp_back(&mut self) {
        self.ramp.withhold(false);
    }

    /// What KMS reports once [`written`](Self::written) is on the connector by `writes`:
    /// the link status (a bad link is the training of the commit failing, not a mismatch of
    /// the good link written), each of them and VRR_ENABLED.
    fn read_back(
        &self,
        kms: &impl ColorKms,
        writes: &[PropertyWrite],
    ) -> Result<ReadBack, ColorApplyError> {
        let read = |object, property| kms.read_value(object, property).map_err(refused);
        let link = match self.properties.link_status {
            Some(link) => read(self.properties.connector, link.id)?.map(|value| (link, value)),
            None => None,
        };
        if link.is_some_and(|(link, value)| value == link.bad) {
            return Err(ColorApplyError::LinkBad);
        }
        for w in writes {
            let value = read(w.object, w.property)?;
            if value != Some(w.value) {
                return Err(ColorApplyError::ReadBackMismatch {
                    object: w.object,
                    property: w.property,
                    wrote: w.value,
                    read: value,
                });
            }
        }
        let vrr_enabled = match self.properties.vrr_enabled {
            Some(id) => read(self.properties.crtc, id)?.map(|value| value != 0),
            None => None,
        };
        Ok(ReadBack {
            state: self.written,
            vrr_enabled,
            link_good: link.map(|(link, value)| value == link.good),
        })
    }

    /// Whether the connector's link is good now, as KMS reports its link-status (M2 O6, after
    /// a suspend); `None` without link-status, or without a value of it.
    pub(crate) fn link_good(&self, kms: &impl ColorKms) -> io::Result<Option<bool>> {
        let Some(link) = self.properties.link_status else {
            return Ok(None);
        };
        Ok(kms
            .read_value(self.properties.connector, link.id)?
            .map(|value| value == link.good))
    }

    /// Destroys the held blobs, for a writer replaced while its device is in use (its
    /// connector moved to another CRTC): the connector may still show its metadata (the
    /// kernel keeps a blob a connector holds), but the writer holds nothing more.
    pub(crate) fn release(&mut self, kms: &mut impl ColorKms) {
        destroy(kms, self.held.take());
        self.ramp.release(kms);
    }

    /// Lets the held blobs go without an ioctl, for a writer let go with its device, which
    /// the seat may have paused (a paused device is not to be used, libseat.h): the kernel
    /// destroys the blobs of a file when its fd closes, so the census stops counting it now.
    /// The connector may still show its metadata until another DRM master replaces it.
    pub(crate) fn leave_to_fd_close(&mut self) {
        self.held = None;
        self.ramp.leave_to_fd_close();
    }
}

impl Drop for ColorWriter {
    fn drop(&mut self) {
        if let Some(held) = self.held.take() {
            tracing::warn!(
                blob = held.id.0,
                "a color writer is dropped without a release: its metadata blob lives until the fd closes"
            );
            // Counted for good: the kernel keeps the blob until the fd closes.
            mem::forget(held.counted);
        }
        self.ramp.leak();
    }
}

/// Destroys `blob` if there is one. A blob KMS cannot destroy is only logged: the kernel
/// destroys it with the fd at the latest.
fn destroy(kms: &mut impl ColorKms, blob: Option<HeldBlob>) {
    if let Some(blob) = blob
        && let Err(e) = kms.destroy_blob(blob.id)
    {
        tracing::warn!(blob = blob.id.0, "cannot destroy a property blob: {e}");
    }
}

/// Whether `e` says nothing of what was committed: this process is not the DRM master, or the
/// CRTC is busy.
fn of_the_moment(e: &io::Error) -> bool {
    matches!(
        Errno::from_io_error(e),
        Some(Errno::ACCESS | Errno::PERM | Errno::BUSY)
    )
}

/// The error of a blob or commit that KMS refused.
fn refused(e: io::Error) -> ColorApplyError {
    match Errno::from_io_error(&e) {
        Some(Errno::ACCESS | Errno::PERM) => ColorApplyError::NotMaster,
        _ => ColorApplyError::Refused(e),
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::census::Census;
    use rustix::io::Errno;

    use super::*;
    use crate::assert_census_eq;
    use crate::backend::tty::color::request::{
        ColorspaceProperty, LinkStatusProperty, color_request,
    };
    use crate::backend::tty::color::{ColorRequestError, Colorspace};
    use crate::testkit::fake_color_kms::FakeColorKms;

    const CONNECTOR: u32 = 521;
    const CRTC: u32 = 151;
    const COLORSPACE: u32 = 528;
    const HDR_OUTPUT_METADATA: u32 = 529;
    const MAX_BPC: u32 = 527;
    const GAMMA_LUT: u32 = 160;
    const DEGAMMA_LUT: u32 = 158;
    const CTM: u32 = 159;
    const LINK_STATUS: u32 = 5;
    const VRR_ENABLED: u32 = 25;

    fn dp2() -> ColorProperties {
        ColorProperties {
            connector: CONNECTOR,
            crtc: CRTC,
            colorspace: Some(ColorspaceProperty {
                id: COLORSPACE,
                default: 0,
                bt2020_rgb: Some(9),
            }),
            hdr_output_metadata: Some(HDR_OUTPUT_METADATA),
            max_bpc: Some(MAX_BPC),
            gamma_lut: Some(GAMMA_LUT),
            gamma_steps: Some(1024),
            degamma_lut: Some(DEGAMMA_LUT),
            ctm: Some(CTM),
            link_status: Some(LinkStatusProperty {
                id: LINK_STATUS,
                good: 0,
                bad: 1,
            }),
            vrr_enabled: Some(VRR_ENABLED),
        }
    }

    /// The KMS fake with DP-2's blob properties.
    fn kms() -> FakeColorKms {
        FakeColorKms::new([HDR_OUTPUT_METADATA, GAMMA_LUT, DEGAMMA_LUT, CTM])
    }

    /// HDR with a peak of `peak` cd/m²: a different blob for every peak.
    fn hdr(peak: f64) -> ConnectorColorState {
        ConnectorColorState {
            colorspace: Colorspace::Bt2020Rgb,
            hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(peak, 400.0, 0.005)),
            max_bpc: 10,
        }
    }

    const SDR: ConnectorColorState = ConnectorColorState::SDR;

    fn blobs(census: &Census) -> u64 {
        census.snapshot().count(PROPERTY_BLOB)
    }

    /// The metadata of the blob the connector's HDR_OUTPUT_METADATA names, if any.
    fn connector_metadata(kms: &FakeColorKms) -> Option<HdrStaticMetadata> {
        let blob = kms.value(CONNECTOR, HDR_OUTPUT_METADATA)?;
        let bytes = kms.blob(BlobId(u32::try_from(blob).ok()?))?;
        Some(HdrStaticMetadata::from_blob(bytes).expect("a metadata blob"))
    }

    #[test]
    fn hdr_is_tested_then_committed_with_a_new_blob_of_its_metadata() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);

        writer.write(&mut kms, &hdr(1107.0)).unwrap();

        let blob = kms.owned_blobs()[0];
        let writes = color_request(&dp2(), Colorspace::Bt2020Rgb, Some(blob), None, 10).unwrap();
        assert_eq!(
            kms.commits(),
            [
                (CommitMode::Test, writes.clone()),
                (CommitMode::Blocking, writes)
            ]
        );
        assert_eq!(connector_metadata(&kms), hdr(1107.0).hdr_metadata);
        assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(10));
        assert_eq!(blobs(&census), 1);
    }

    #[test]
    fn the_sdr_default_needs_no_blob() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);

        writer.write(&mut kms, &SDR).unwrap();

        assert_eq!(kms.blobs_made(), 0);
        assert_eq!(kms.value(CONNECTOR, HDR_OUTPUT_METADATA), Some(0));
        assert_eq!(kms.value(CRTC, DEGAMMA_LUT), Some(0));
        assert_eq!(kms.commits().len(), 2);
        assert_eq!(blobs(&census), 0);
    }

    #[test]
    fn a_refused_test_destroys_the_new_blob_and_commits_nothing() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        kms.refuse_next(CommitMode::Test, Errno::INVAL);

        let refused = writer.write(&mut kms, &hdr(1107.0)).unwrap_err();

        assert!(
            matches!(&refused, ColorApplyError::Refused(e) if e.raw_os_error() == Some(Errno::INVAL.raw_os_error())),
            "{refused:?}"
        );
        assert_eq!(kms.blobs_made(), 1);
        assert!(kms.owned_blobs().is_empty());
        assert_eq!(kms.commits().len(), 1, "the test only");
        assert_eq!(kms.value(CONNECTOR, HDR_OUTPUT_METADATA), None);
        assert_eq!(blobs(&census), 0);
    }

    #[test]
    fn a_refused_commit_destroys_the_new_blob_and_keeps_the_held_one() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        let held = kms.owned_blobs();
        kms.refuse_next(CommitMode::Blocking, Errno::INVAL);

        writer.write(&mut kms, &hdr(600.0)).unwrap_err();

        assert_eq!(kms.blobs_made(), 2);
        assert_eq!(kms.owned_blobs(), held);
        assert_eq!(connector_metadata(&kms), hdr(1107.0).hdr_metadata);
        assert_eq!(blobs(&census), 1);
        writer.write(&mut kms, &SDR).unwrap();
        assert!(
            kms.owned_blobs().is_empty(),
            "the held blob is still the one the connector holds"
        );
    }

    #[test]
    fn a_successful_replacement_destroys_the_old_blob() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        let first = kms.owned_blobs();

        writer.write(&mut kms, &hdr(600.0)).unwrap();

        let second = kms.owned_blobs();
        assert_eq!(second.len(), 1);
        assert_ne!(second, first);
        assert_eq!(connector_metadata(&kms), hdr(600.0).hdr_metadata);
        assert_eq!(blobs(&census), 1);

        writer.write(&mut kms, &SDR).unwrap();

        assert!(kms.owned_blobs().is_empty());
        assert_eq!(kms.value(CONNECTOR, HDR_OUTPUT_METADATA), Some(0));
        assert_eq!(blobs(&census), 0);
    }

    /// A resume writes the desired state again over what a desktop left while kokeWM was
    /// paused: the blob of the same metadata is kept.
    #[test]
    fn the_same_metadata_is_committed_with_the_held_blob() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        let held = kms.owned_blobs();
        kms.set_value(CONNECTOR, COLORSPACE, 0);
        kms.set_value(CONNECTOR, HDR_OUTPUT_METADATA, 0);

        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        assert_eq!(connector_metadata(&kms), hdr(1107.0).hdr_metadata);
        assert_eq!(kms.value(CONNECTOR, COLORSPACE), Some(9));
        kms.set_value(CONNECTOR, HDR_OUTPUT_METADATA, 0);
        kms.refuse_next(CommitMode::Test, Errno::INVAL);
        writer.write(&mut kms, &hdr(1107.0)).unwrap_err();

        assert_eq!(kms.blobs_made(), 1);
        assert_eq!(kms.owned_blobs(), held);
        assert_eq!(blobs(&census), 1);
    }

    /// Every color commit is a modeset on i915 (S3: about 3 s of a dark monitor): a state
    /// KMS reports already is only read back.
    #[test]
    fn a_state_kms_reports_already_is_not_committed_again() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        let commits = kms.commits().len();

        let read_back = writer.write(&mut kms, &hdr(1107.0)).unwrap();

        assert_eq!(kms.commits().len(), commits, "nothing committed");
        assert_eq!(kms.blobs_made(), 1, "the held blob is used");
        assert_eq!(read_back.state, hdr(1107.0));
        writer.write(&mut kms, &SDR).unwrap();
        let commits = kms.commits().len();
        writer.write(&mut kms, &SDR).unwrap();
        assert_eq!(kms.commits().len(), commits);
        assert_eq!(blobs(&census), 0);
    }

    /// The desktop put the SDR default back while kokeWM was paused: the blob kokeWM held is
    /// no longer on the connector and goes, although nothing is committed.
    #[test]
    fn an_sdr_state_found_on_the_connector_lets_the_held_blob_go() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        kms.set_value(CONNECTOR, COLORSPACE, 0);
        kms.set_value(CONNECTOR, HDR_OUTPUT_METADATA, 0);
        kms.set_value(CONNECTOR, MAX_BPC, 8);
        let commits = kms.commits().len();

        writer.write(&mut kms, &SDR).unwrap();

        assert_eq!(kms.commits().len(), commits, "nothing committed");
        assert!(kms.owned_blobs().is_empty());
        assert_eq!(blobs(&census), 0);
        assert_eq!(*writer.written(), SDR);
    }

    #[test]
    fn a_written_state_is_read_back_with_the_link_status_and_vrr_enabled() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        kms.set_value(CRTC, VRR_ENABLED, 1);

        let read_back = writer.write(&mut kms, &hdr(1107.0)).unwrap();

        assert_eq!(
            read_back,
            ReadBack {
                state: hdr(1107.0),
                vrr_enabled: Some(true),
                link_good: Some(true),
            }
        );
        kms.set_value(CRTC, VRR_ENABLED, 0);
        assert_eq!(
            writer.write(&mut kms, &SDR).unwrap().vrr_enabled,
            Some(false)
        );
        let without_vrr = ColorProperties {
            vrr_enabled: None,
            ..dp2()
        };
        let mut writer = ColorWriter::new(without_vrr, &census);
        assert_eq!(writer.write(&mut kms, &SDR).unwrap().vrr_enabled, None);
        writer.release(&mut kms);
        let without_link_status = ColorProperties {
            link_status: None,
            ..dp2()
        };
        let mut writer = ColorWriter::new(without_link_status, &census);
        assert_eq!(
            writer.write(&mut kms, &hdr(1107.0)).unwrap().link_good,
            None
        );
        writer.release(&mut kms);
    }

    /// A value the driver did not take (here max bpc stays 8): the commit went through, so
    /// the state counts as written and its blob as held.
    #[test]
    fn a_value_kms_reports_otherwise_after_the_commit_is_a_read_back_mismatch() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        kms.keep_value(CONNECTOR, MAX_BPC, 8);

        let refused = writer.write(&mut kms, &hdr(1107.0)).unwrap_err();

        assert!(
            matches!(
                refused,
                ColorApplyError::ReadBackMismatch {
                    object: CONNECTOR,
                    property: MAX_BPC,
                    wrote: 10,
                    read: Some(8),
                }
            ),
            "{refused:?}"
        );
        assert_eq!(*writer.written(), hdr(1107.0));
        assert_eq!(blobs(&census), 1);
        writer.write(&mut kms, &SDR).unwrap();
        assert_eq!(blobs(&census), 0);
    }

    /// The link fails to train again after the commit that asked for a good one.
    #[test]
    fn a_link_that_failed_to_train_is_link_bad() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        kms.keep_value(CONNECTOR, LINK_STATUS, 1);

        let refused = writer.write(&mut kms, &hdr(1107.0)).unwrap_err();

        assert!(matches!(refused, ColorApplyError::LinkBad), "{refused:?}");
        assert_eq!(*writer.written(), hdr(1107.0));
        kms.keep_value(CONNECTOR, LINK_STATUS, 0);
        writer.write(&mut kms, &SDR).unwrap();
    }

    /// M2 O6: the link status is read as KMS reports it now (after a suspend): good, bad, or
    /// none without link-status or a value.
    #[test]
    fn the_link_is_read_as_kms_reports_it_now() {
        let census = Census::default();
        let mut kms = kms();
        let writer = ColorWriter::new(dp2(), &census);
        assert_eq!(writer.link_good(&kms).unwrap(), None, "no value yet");

        kms.set_value(CONNECTOR, LINK_STATUS, 0);
        assert_eq!(writer.link_good(&kms).unwrap(), Some(true));
        kms.set_value(CONNECTOR, LINK_STATUS, 1);
        assert_eq!(writer.link_good(&kms).unwrap(), Some(false));
        let without = ColorWriter::new(
            ColorProperties {
                link_status: None,
                ..dp2()
            },
            &census,
        );
        assert_eq!(without.link_good(&kms).unwrap(), None);
    }

    /// i915 sets link-status to Bad when the link fails to train, and only a modeset that
    /// writes Good trains it again: a state KMS reports already is committed again while the
    /// link is bad, and the write succeeds once the link is good.
    #[test]
    fn a_link_gone_bad_is_trained_again_by_the_next_write() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        let good_link = PropertyWrite {
            object: CONNECTOR,
            property: LINK_STATUS,
            value: 0,
        };
        writer.write(&mut kms, &SDR).unwrap();
        kms.set_value(CONNECTOR, LINK_STATUS, 1);
        let commits = kms.commits().len();

        let read_back = writer.write(&mut kms, &SDR).unwrap();

        assert_eq!(kms.commits().len(), commits + 2, "a test, then the commit");
        assert!(
            kms.commits().iter().all(|(_, w)| w.contains(&good_link)),
            "{:?}",
            kms.commits()
        );
        assert_eq!(kms.value(CONNECTOR, LINK_STATUS), Some(0));
        assert_eq!(read_back.state, SDR);

        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        kms.set_value(CONNECTOR, LINK_STATUS, 1);
        let commits = kms.commits().len();
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        assert_eq!(kms.commits().len(), commits + 2);
        assert_eq!(kms.value(CONNECTOR, LINK_STATUS), Some(0));
        assert_eq!(kms.blobs_made(), 1, "the held blob is used");
        writer.release(&mut kms);
    }

    #[test]
    fn written_follows_the_states_kms_took() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        assert_eq!(*writer.written(), SDR, "before any write");

        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        assert_eq!(*writer.written(), hdr(1107.0));
        kms.refuse_next(CommitMode::Blocking, Errno::INVAL);
        writer.write(&mut kms, &SDR).unwrap_err();
        assert_eq!(
            *writer.written(),
            hdr(1107.0),
            "a refused write changes nothing"
        );
        writer.write(&mut kms, &SDR).unwrap();
        assert_eq!(*writer.written(), SDR);
    }

    #[test]
    fn a_release_destroys_the_held_blob_once() {
        let census = Census::default();
        let base = census.snapshot();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();

        writer.release(&mut kms);
        writer.release(&mut kms);

        assert!(kms.owned_blobs().is_empty());
        assert_eq!(kms.commits().len(), 2, "a release commits nothing");
        assert_eq!(
            connector_metadata(&kms),
            hdr(1107.0).hdr_metadata,
            "the connector keeps the blob it holds"
        );
        drop(writer);
        assert_census_eq!(base, census.snapshot());
    }

    /// B3-05 (M3-0 Z16): a writer let go with its device touches no KMS: the blob is left
    /// to the fd's close, and the census stops counting it.
    #[test]
    fn a_writer_let_go_leaves_its_blob_to_the_fd_close() {
        let census = Census::default();
        let base = census.snapshot();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        let held = kms.owned_blobs();
        let commits = kms.commits().len();
        kms.set_paused(true);

        writer.leave_to_fd_close();
        drop(writer);

        assert!(
            kms.calls_while_paused().is_empty(),
            "{:?}",
            kms.calls_while_paused()
        );
        assert_eq!(kms.owned_blobs(), held, "the fd's close destroys it");
        assert_eq!(kms.commits().len(), commits);
        assert_census_eq!(base, census.snapshot());
    }

    /// The kernel keeps the blob of a writer dropped without a release until the fd closes:
    /// the census keeps counting it, so a census check finds the missing release.
    #[test]
    fn a_writer_dropped_without_a_release_leaves_its_blob_counted() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();

        drop(writer);

        assert_eq!(kms.owned_blobs().len(), 1);
        assert_eq!(blobs(&census), 1);
    }

    #[test]
    fn a_writer_that_holds_no_blob_drops_cleanly() {
        let census = Census::default();
        let base = census.snapshot();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        writer.write(&mut kms, &hdr(1107.0)).unwrap();
        writer.write(&mut kms, &SDR).unwrap();

        drop(writer);

        assert_census_eq!(base, census.snapshot());
    }

    /// logind takes the DRM master before it tells kokeWM about the pause (S3): not a
    /// refusal of the state.
    #[test]
    fn a_refusal_for_want_of_the_drm_master_is_not_master() {
        for (mode, errno) in [
            (CommitMode::Test, Errno::ACCESS),
            (CommitMode::Blocking, Errno::ACCESS),
            (CommitMode::Test, Errno::PERM),
        ] {
            let census = Census::default();
            let mut kms = kms();
            let mut writer = ColorWriter::new(dp2(), &census);
            kms.refuse_next(mode, errno);

            let refused = writer.write(&mut kms, &hdr(1107.0)).unwrap_err();

            assert!(
                matches!(refused, ColorApplyError::NotMaster),
                "{mode:?} {errno:?}: {refused:?}"
            );
            assert!(kms.owned_blobs().is_empty(), "{mode:?} {errno:?}");
            assert_eq!(blobs(&census), 0);
        }
    }

    #[test]
    fn a_blob_kms_cannot_make_fails_the_write_before_any_commit() {
        let census = Census::default();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        kms.fail_next_blob(Errno::NOMEM);

        let refused = writer.write(&mut kms, &hdr(1107.0)).unwrap_err();

        assert!(
            matches!(refused, ColorApplyError::Refused(_)),
            "{refused:?}"
        );
        assert!(kms.commits().is_empty());
        assert_eq!(blobs(&census), 0);
    }

    #[test]
    fn a_state_the_connector_cannot_take_leaves_no_blob_and_commits_nothing() {
        let census = Census::default();
        let mut kms = kms();
        let properties = ColorProperties {
            hdr_output_metadata: None,
            ..dp2()
        };
        let mut writer = ColorWriter::new(properties, &census);

        let refused = writer.write(&mut kms, &hdr(1107.0)).unwrap_err();

        assert!(
            matches!(
                refused,
                ColorApplyError::Unsupported(ColorRequestError::Missing("HDR_OUTPUT_METADATA"))
            ),
            "{refused:?}"
        );
        assert!(kms.commits().is_empty());
        assert!(kms.owned_blobs().is_empty());
        assert_eq!(blobs(&census), 0);
    }

    /// The churn of a session's switches, refused ones included: the census counts the one
    /// blob the connector holds while it shows HDR, and none after the release.
    #[test]
    fn the_blob_census_returns_to_its_baseline_after_many_switches() {
        let census = Census::default();
        let base = census.snapshot();
        let mut kms = kms();
        let mut writer = ColorWriter::new(dp2(), &census);
        let mut shown = SDR;

        for i in 0..60u32 {
            let state = if i % 2 == 0 {
                hdr(500.0 + f64::from(i % 7) * 100.0)
            } else {
                SDR
            };
            if i % 3 == 0 {
                kms.refuse_next(CommitMode::Test, Errno::INVAL);
            } else if i % 5 == 0 {
                kms.refuse_next(CommitMode::Blocking, Errno::INVAL);
            }

            if writer.write(&mut kms, &state).is_ok() {
                shown = state;
            }

            let held = u64::from(shown.hdr_metadata.is_some());
            assert_eq!(blobs(&census), held, "switch {i}");
            assert_eq!(kms.owned_blobs().len() as u64, held, "switch {i}");
            assert_eq!(connector_metadata(&kms), shown.hdr_metadata, "switch {i}");
        }
        writer.release(&mut kms);

        assert!(kms.blobs_made() > 10, "{}", kms.blobs_made());
        assert!(kms.owned_blobs().is_empty());
        assert_census_eq!(base, census.snapshot());
    }
}
