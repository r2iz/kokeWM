// SPDX-License-Identifier: GPL-3.0-or-later
//! KMS property blobs and color commits without hardware ([`ColorKms`]): it keeps the blobs
//! and the property values the successful commits wrote, records every commit, and refuses
//! a commit or a blob when the test says so. Blobs live as the kernel keeps them: a destroyed
//! blob that a property holds stays readable and committable until a commit replaces it
//! there; a commit naming a blob that no longer exists is refused (EINVAL), and so is
//! destroying one (ENOENT) or destroying a held blob twice (EPERM, not the file's any more).
//! A test can also change a value as another DRM master would, have the driver keep one, or
//! have it set a mode for a change of one ([`needs_modeset`](FakeColorKms::needs_modeset)).
//! While the seat has the device paused ([`set_paused`](FakeColorKms::set_paused)), the fd
//! is not to be used (libseat.h): every call made then is recorded
//! ([`calls_while_paused`](FakeColorKms::calls_while_paused)) and done all the same.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use rustix::io::Errno;

use crate::backend::tty::color::request::{
    BlobId, ColorProperties, ColorspaceProperty, LinkStatusProperty, PropertyWrite,
};
use crate::backend::tty::color::writer::{ColorKms, CommitMode};
use crate::backend::tty::edid::HdrSink;

/// The KMS ids of DP-2 and its CRTC 151 on this machine (fixture `drm_info.json` of
/// hdr-probe, 2026-09-30). Property ids are the device's, shared by its objects.
pub(crate) mod dp2 {
    pub(crate) const CONNECTOR: u32 = 521;
    pub(crate) const CRTC: u32 = 151;
    pub(crate) const COLORSPACE: u32 = 528;
    /// Colorspace "BT2020_RGB" ("Default" is 0).
    pub(crate) const BT2020_RGB: u64 = 9;
    pub(crate) const HDR_OUTPUT_METADATA: u32 = 8;
    pub(crate) const MAX_BPC: u32 = 527;
    pub(crate) const LINK_STATUS: u32 = 5;
    pub(crate) const DEGAMMA_LUT: u32 = 26;
    pub(crate) const CTM: u32 = 28;
    pub(crate) const GAMMA_LUT: u32 = 29;
    /// GAMMA_LUT_SIZE's value: the steps of the CRTC's ramps.
    pub(crate) const GAMMA_LUT_SIZE: u32 = 1024;
    pub(crate) const VRR_ENABLED: u32 = 25;
}

/// What DP-2's EDID says about HDR (S3, as hdr-probe read it): SDR, HDR gamma and PQ, with
/// 1107.1, 972.2 and 0.1064 cd/m².
pub(crate) fn dp2_sink() -> HdrSink {
    HdrSink {
        eotfs: 0b0111,
        max_luminance: Some(1107.1),
        max_frame_average: Some(972.2),
        min_luminance: Some(0.1064),
    }
}

/// The color properties of DP-2 and its CRTC ([`dp2`]).
pub(crate) fn dp2_color_properties() -> ColorProperties {
    color_properties(dp2::CONNECTOR, dp2::CRTC)
}

/// The color properties of `connector` and `crtc`, as DP-2 and its CRTC have them: KMS's
/// property ids are the device's, shared by its objects.
pub(crate) fn color_properties(connector: u32, crtc: u32) -> ColorProperties {
    ColorProperties {
        connector,
        crtc,
        colorspace: Some(ColorspaceProperty {
            id: dp2::COLORSPACE,
            default: 0,
            bt2020_rgb: Some(dp2::BT2020_RGB),
        }),
        hdr_output_metadata: Some(dp2::HDR_OUTPUT_METADATA),
        max_bpc: Some(dp2::MAX_BPC),
        gamma_lut: Some(dp2::GAMMA_LUT),
        gamma_steps: Some(dp2::GAMMA_LUT_SIZE),
        degamma_lut: Some(dp2::DEGAMMA_LUT),
        ctm: Some(dp2::CTM),
        link_status: Some(LinkStatusProperty {
            id: dp2::LINK_STATUS,
            good: 0,
            bad: 1,
        }),
        vrr_enabled: Some(dp2::VRR_ENABLED),
    }
}

/// More blobs or commits than any test makes: a loop that no longer ends then fails instead
/// of filling the memory.
const MAX_CALLS: usize = 100_000;

/// A KMS device's property blobs and color commits.
#[derive(Debug, Default)]
pub(crate) struct FakeColorKms {
    /// The properties whose values name blobs (0 for none).
    blob_properties: Vec<u32>,
    /// The blobs the kernel has: the owned ones and the ones a property holds.
    blobs: BTreeMap<BlobId, Vec<u8>>,
    /// The blobs made and not destroyed.
    owned: BTreeSet<BlobId>,
    made: usize,
    /// (object, property) → value, as the successful commits but the tests left them.
    values: BTreeMap<(u32, u32), u64>,
    /// (object, property) → value that the driver keeps whatever a commit writes.
    kept: BTreeMap<(u32, u32), u64>,
    commits: Vec<(CommitMode, Vec<PropertyWrite>)>,
    refusals: Vec<(CommitMode, Errno)>,
    /// The properties whose values change with a modeset only.
    modeset_properties: BTreeSet<u32>,
    failing_blob: Option<Errno>,
    /// The seat has the device paused.
    paused: bool,
    /// The calls made while the seat had the device paused, by name, oldest first.
    paused_calls: RefCell<Vec<&'static str>>,
}

impl FakeColorKms {
    /// A device whose properties `blob_properties` take blob ids.
    pub(crate) fn new(blob_properties: impl IntoIterator<Item = u32>) -> Self {
        Self {
            blob_properties: blob_properties.into_iter().collect(),
            ..Self::default()
        }
    }

    /// The KMS device of DP-2 ([`dp2`]).
    pub(crate) fn dp2() -> Self {
        Self::new([
            dp2::HDR_OUTPUT_METADATA,
            dp2::GAMMA_LUT,
            dp2::DEGAMMA_LUT,
            dp2::CTM,
        ])
    }

    /// `property` of `object` is now `value`, as another DRM master or the driver would set
    /// it (a desktop while kokeWM is paused, link-status after a failed link training).
    pub(crate) fn set_value(&mut self, object: u32, property: u32, value: u64) {
        self.values.insert((object, property), value);
        self.free_unheld_blobs();
    }

    /// `property` of `object` is now `value`, and the driver keeps it so whatever a commit
    /// writes (a value KMS does not take).
    pub(crate) fn keep_value(&mut self, object: u32, property: u32, value: u64) {
        self.kept.insert((object, property), value);
        self.set_value(object, property, value);
    }

    /// The driver no longer keeps `property` of `object`: its value stays until a commit
    /// writes another.
    pub(crate) fn stop_keeping(&mut self, object: u32, property: u32) {
        self.kept.remove(&(object, property));
    }

    /// The next commit made as `mode` fails with `errno`. Refusals queue up in order.
    pub(crate) fn refuse_next(&mut self, mode: CommitMode, errno: Errno) {
        self.refusals.push((mode, errno));
    }

    /// From now on the driver sets a mode for a change of `property` if `needed`: a commit
    /// that changes it, and may not, is refused (EINVAL).
    pub(crate) fn needs_modeset(&mut self, property: u32, needed: bool) {
        if needed {
            self.modeset_properties.insert(property);
        } else {
            self.modeset_properties.remove(&property);
        }
    }

    /// The next blob fails to be made, with `errno`.
    pub(crate) fn fail_next_blob(&mut self, errno: Errno) {
        self.failing_blob = Some(errno);
    }

    /// The blobs made and not destroyed, oldest first.
    pub(crate) fn owned_blobs(&self) -> Vec<BlobId> {
        self.owned.iter().copied().collect()
    }

    /// The bytes of blob `id` while the kernel has it: owned, or held by a property.
    pub(crate) fn blob(&self, id: BlobId) -> Option<&[u8]> {
        self.blobs.get(&id).map(Vec::as_slice)
    }

    /// How many blobs were made, destroyed ones included.
    pub(crate) fn blobs_made(&self) -> usize {
        self.made
    }

    /// The value of `property` of `object` that the last successful commit writing it left;
    /// `None` if none wrote it.
    pub(crate) fn value(&self, object: u32, property: u32) -> Option<u64> {
        self.values.get(&(object, property)).copied()
    }

    /// Every commit asked for, refused ones included, oldest first.
    pub(crate) fn commits(&self) -> &[(CommitMode, Vec<PropertyWrite>)] {
        &self.commits
    }

    /// The seat pauses the device (`paused`) or enables it again: while it is paused, the
    /// fd is not to be used.
    pub(crate) fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// The calls (`create_blob`, `destroy_blob`, `commit`, `read_value`) made on the fd while
    /// the seat had the device paused, oldest first.
    pub(crate) fn calls_while_paused(&self) -> Vec<&'static str> {
        self.paused_calls.borrow().clone()
    }

    /// Records `call` if the seat has the device paused.
    fn note(&self, call: &'static str) {
        if self.paused {
            self.paused_calls.borrow_mut().push(call);
        }
    }

    fn count_call(&self) {
        assert!(
            self.made + self.commits.len() < MAX_CALLS,
            "runaway: the fake KMS was called {MAX_CALLS} times without the test ending"
        );
    }

    /// Whether `write` names a blob that does not exist in a blob property.
    fn names_a_missing_blob(&self, write: &PropertyWrite) -> bool {
        self.blob_properties.contains(&write.property)
            && write.value != 0
            && u32::try_from(write.value).map_or(true, |id| !self.blobs.contains_key(&BlobId(id)))
    }

    /// Frees the destroyed blobs that no property holds any more.
    fn free_unheld_blobs(&mut self) {
        let held: BTreeSet<u64> = self
            .values
            .iter()
            .filter(|((_, property), _)| self.blob_properties.contains(property))
            .map(|(_, &value)| value)
            .collect();
        let owned = &self.owned;
        self.blobs
            .retain(|id, _| owned.contains(id) || held.contains(&u64::from(id.0)));
    }
}

impl ColorKms for FakeColorKms {
    fn create_blob(&mut self, data: &[u8]) -> io::Result<BlobId> {
        self.count_call();
        self.note("create_blob");
        if let Some(errno) = self.failing_blob.take() {
            return Err(errno.into());
        }
        self.made += 1;
        let id = BlobId(u32::try_from(self.made).expect("fewer blobs than MAX_CALLS"));
        self.blobs.insert(id, data.to_vec());
        self.owned.insert(id);
        Ok(id)
    }

    fn destroy_blob(&mut self, blob: BlobId) -> io::Result<()> {
        self.note("destroy_blob");
        if !self.blobs.contains_key(&blob) {
            return Err(Errno::NOENT.into());
        }
        if !self.owned.remove(&blob) {
            return Err(Errno::PERM.into());
        }
        self.free_unheld_blobs();
        Ok(())
    }

    fn commit(&mut self, writes: &[PropertyWrite], mode: CommitMode) -> io::Result<()> {
        self.count_call();
        self.note("commit");
        self.commits.push((mode, writes.to_vec()));
        if let Some(at) = self.refusals.iter().position(|&(m, _)| m == mode) {
            return Err(self.refusals.remove(at).1.into());
        }
        let lacks_modeset = |w: &PropertyWrite| {
            self.modeset_properties.contains(&w.property)
                && !mode.allows_modeset()
                && self.value(w.object, w.property) != Some(w.value)
        };
        if (writes.iter()).any(|w| self.names_a_missing_blob(w) || lacks_modeset(w)) {
            return Err(Errno::INVAL.into());
        }
        if !mode.is_test() {
            for w in writes {
                self.values.insert((w.object, w.property), w.value);
            }
            self.values.extend(&self.kept);
            self.free_unheld_blobs();
        }
        Ok(())
    }

    fn read_value(&self, object: u32, property: u32) -> io::Result<Option<u64>> {
        self.note("read_value");
        Ok(self.value(object, property))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONNECTOR: u32 = 521;
    const METADATA: u32 = 529;
    const MAX_BPC: u32 = 527;

    fn write(property: u32, value: u64) -> PropertyWrite {
        PropertyWrite {
            object: CONNECTOR,
            property,
            value,
        }
    }

    #[test]
    fn a_test_changes_no_value() {
        let mut kms = FakeColorKms::new([METADATA]);

        for test in [CommitMode::Test, CommitMode::TestRamp] {
            kms.commit(&[write(MAX_BPC, 10)], test).unwrap();
            assert_eq!(kms.value(CONNECTOR, MAX_BPC), None);
        }
        kms.commit(&[write(MAX_BPC, 10)], CommitMode::Blocking)
            .unwrap();
        assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(10));
        for (mode, value) in [(CommitMode::Flip, 12), (CommitMode::AtOnce, 8)] {
            kms.commit(&[write(MAX_BPC, value)], mode).unwrap();
            assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(value));
        }
        assert_eq!(kms.commits().len(), 5);
    }

    #[test]
    fn refusals_apply_to_the_next_commit_of_their_mode() {
        let mut kms = FakeColorKms::new([METADATA]);
        kms.refuse_next(CommitMode::Blocking, Errno::ACCESS);

        kms.commit(&[write(MAX_BPC, 10)], CommitMode::Test).unwrap();
        let refused = kms
            .commit(&[write(MAX_BPC, 10)], CommitMode::Blocking)
            .unwrap_err();
        kms.commit(&[write(MAX_BPC, 12)], CommitMode::Blocking)
            .unwrap();

        assert_eq!(Errno::from_io_error(&refused), Some(Errno::ACCESS));
        assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(12));
        assert_eq!(kms.commits().len(), 3, "refused commits are recorded too");
    }

    /// As a driver whose modeset would be needed refuses a commit that allows none, in a test
    /// too; what the commit leaves as it is needs none.
    #[test]
    fn a_change_that_needs_a_modeset_is_refused_where_none_is_allowed() {
        let mut kms = FakeColorKms::new([METADATA]);
        kms.needs_modeset(MAX_BPC, true);

        for mode in [CommitMode::Flip, CommitMode::AtOnce, CommitMode::TestRamp] {
            let refused = kms.commit(&[write(MAX_BPC, 10)], mode).unwrap_err();
            assert_eq!(Errno::from_io_error(&refused), Some(Errno::INVAL));
        }
        for mode in [CommitMode::Test, CommitMode::Blocking, CommitMode::Flip] {
            kms.commit(&[write(MAX_BPC, 10)], mode).unwrap();
        }
        kms.needs_modeset(MAX_BPC, false);
        kms.commit(&[write(MAX_BPC, 8)], CommitMode::Flip).unwrap();
        assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(8));
    }

    /// As the kernel refuses an unknown blob id (EINVAL): a commit naming a destroyed blob
    /// that no property holds is a use after free of the writer's.
    #[test]
    fn a_commit_naming_a_blob_that_does_not_exist_is_refused() {
        let mut kms = FakeColorKms::new([METADATA]);
        let blob = kms.create_blob(&[1; 32]).unwrap();
        assert_eq!(kms.blob(blob), Some(&[1; 32][..]));
        kms.destroy_blob(blob).unwrap();

        let refused = kms
            .commit(&[write(METADATA, u64::from(blob.0))], CommitMode::Test)
            .unwrap_err();

        assert_eq!(Errno::from_io_error(&refused), Some(Errno::INVAL));
        kms.commit(&[write(METADATA, 0)], CommitMode::Blocking)
            .unwrap();
        kms.commit(&[write(MAX_BPC, 77)], CommitMode::Blocking)
            .unwrap();
    }

    #[test]
    fn blobs_live_until_destroyed_once() {
        let mut kms = FakeColorKms::new([METADATA]);
        let first = kms.create_blob(&[1]).unwrap();
        kms.fail_next_blob(Errno::NOMEM);
        assert!(kms.create_blob(&[2]).is_err());
        let second = kms.create_blob(&[3]).unwrap();

        assert_eq!(kms.owned_blobs(), [first, second]);
        kms.destroy_blob(first).unwrap();
        let again = kms.destroy_blob(first).unwrap_err();

        assert_eq!(Errno::from_io_error(&again), Some(Errno::NOENT));
        assert_eq!(kms.owned_blobs(), [second]);
        assert_eq!(kms.blobs_made(), 2);
    }

    /// As the kernel keeps a blob a property holds (drm_mode_destroyblob_ioctl drops the
    /// file's reference only): its id stays readable and committable until it is replaced.
    #[test]
    fn a_destroyed_blob_lives_on_while_a_property_holds_it() {
        let mut kms = FakeColorKms::new([METADATA]);
        let blob = kms.create_blob(&[7; 32]).unwrap();
        let naming = [write(METADATA, u64::from(blob.0))];
        kms.commit(&naming, CommitMode::Blocking).unwrap();

        kms.destroy_blob(blob).unwrap();

        assert!(kms.owned_blobs().is_empty());
        assert_eq!(kms.blob(blob), Some(&[7; 32][..]));
        kms.commit(&naming, CommitMode::Test).unwrap();

        kms.commit(&[write(METADATA, 0)], CommitMode::Blocking)
            .unwrap();

        assert_eq!(kms.blob(blob), None);
        let refused = kms.commit(&naming, CommitMode::Test).unwrap_err();
        assert_eq!(Errno::from_io_error(&refused), Some(Errno::INVAL));
    }

    /// The kernel finds the blob but not among the file's own: EPERM, not ENOENT.
    #[test]
    fn destroying_a_held_blob_twice_is_refused_as_not_owned() {
        let mut kms = FakeColorKms::new([METADATA]);
        let blob = kms.create_blob(&[7; 32]).unwrap();
        kms.commit(&[write(METADATA, u64::from(blob.0))], CommitMode::Blocking)
            .unwrap();
        kms.destroy_blob(blob).unwrap();

        let again = kms.destroy_blob(blob).unwrap_err();

        assert_eq!(Errno::from_io_error(&again), Some(Errno::PERM));
        assert_eq!(kms.blob(blob), Some(&[7; 32][..]));
    }

    /// A value of another property that happens to equal a blob id holds nothing.
    #[test]
    fn only_a_blob_property_holds_a_blob() {
        let mut kms = FakeColorKms::new([METADATA]);
        let blob = kms.create_blob(&[7; 32]).unwrap();
        kms.commit(&[write(MAX_BPC, u64::from(blob.0))], CommitMode::Blocking)
            .unwrap();

        kms.destroy_blob(blob).unwrap();

        assert_eq!(kms.blob(blob), None);
    }

    /// Every call made while the seat has the device paused is recorded, and done.
    #[test]
    fn calls_while_the_seat_has_the_device_paused_are_recorded() {
        let mut kms = FakeColorKms::new([METADATA]);
        let blob = kms.create_blob(&[1]).unwrap();
        assert!(kms.calls_while_paused().is_empty());

        kms.set_paused(true);
        kms.read_value(CONNECTOR, MAX_BPC).unwrap();
        kms.commit(&[write(MAX_BPC, 10)], CommitMode::Test).unwrap();
        kms.destroy_blob(blob).unwrap();
        kms.create_blob(&[2]).unwrap();
        kms.set_paused(false);
        kms.read_value(CONNECTOR, MAX_BPC).unwrap();

        assert_eq!(
            kms.calls_while_paused(),
            ["read_value", "commit", "destroy_blob", "create_blob"]
        );
    }

    #[test]
    fn values_are_read_as_kms_reports_them() {
        let mut kms = FakeColorKms::new([METADATA]);
        assert_eq!(kms.read_value(CONNECTOR, MAX_BPC).unwrap(), None);

        kms.commit(&[write(MAX_BPC, 10)], CommitMode::Blocking)
            .unwrap();
        assert_eq!(kms.read_value(CONNECTOR, MAX_BPC).unwrap(), Some(10));
        kms.set_value(CONNECTOR, MAX_BPC, 12);
        assert_eq!(kms.read_value(CONNECTOR, MAX_BPC).unwrap(), Some(12));
    }

    /// A value the driver keeps survives the commits that write it.
    #[test]
    fn a_kept_value_outlasts_the_commits() {
        let mut kms = FakeColorKms::new([METADATA]);
        kms.keep_value(CONNECTOR, MAX_BPC, 8);

        kms.commit(&[write(MAX_BPC, 10), write(7, 3)], CommitMode::Blocking)
            .unwrap();

        assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(8));
        assert_eq!(kms.value(CONNECTOR, 7), Some(3));
    }

    /// A value the driver no longer keeps stays until a commit writes another (a link left
    /// bad until a modeset trains it again).
    #[test]
    fn a_value_no_longer_kept_stays_until_a_commit_writes_another() {
        let mut kms = FakeColorKms::new([METADATA]);
        kms.keep_value(CONNECTOR, MAX_BPC, 8);

        kms.stop_keeping(CONNECTOR, MAX_BPC);

        assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(8));
        kms.commit(&[write(MAX_BPC, 10)], CommitMode::Blocking)
            .unwrap();
        assert_eq!(kms.value(CONNECTOR, MAX_BPC), Some(10));
    }

    /// Another master replaced the blob the connector held: a destroyed one is then freed.
    #[test]
    fn a_value_set_from_outside_releases_the_blob_it_replaces() {
        let mut kms = FakeColorKms::new([METADATA]);
        let blob = kms.create_blob(&[7; 32]).unwrap();
        kms.commit(&[write(METADATA, u64::from(blob.0))], CommitMode::Blocking)
            .unwrap();
        kms.destroy_blob(blob).unwrap();

        kms.set_value(CONNECTOR, METADATA, 0);

        assert_eq!(kms.blob(blob), None);
    }

    /// Only a successful blocking commit releases the blob a property held.
    #[test]
    fn a_refused_or_test_commit_keeps_a_destroyed_blob_held() {
        let mut kms = FakeColorKms::new([METADATA]);
        let blob = kms.create_blob(&[7; 32]).unwrap();
        kms.commit(&[write(METADATA, u64::from(blob.0))], CommitMode::Blocking)
            .unwrap();
        kms.destroy_blob(blob).unwrap();
        kms.refuse_next(CommitMode::Blocking, Errno::INVAL);

        kms.commit(&[write(METADATA, 0)], CommitMode::Test).unwrap();
        kms.commit(&[write(METADATA, 0)], CommitMode::Blocking)
            .unwrap_err();

        assert_eq!(kms.blob(blob), Some(&[7; 32][..]));
    }
}
