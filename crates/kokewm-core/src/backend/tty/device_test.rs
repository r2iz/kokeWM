// SPDX-License-Identifier: GPL-3.0-or-later
//! The TEST of a configuration on a whole KMS device (m5a-plan 4.8, ADR-028 決定 19): the
//! configuration's end state ([`EndState`]) planned over what the device shows now
//! ([`atomic_plan::plan`]) and committed TEST_ONLY | ALLOW_MODESET in one atomic request,
//! which changes nothing. KMS says no reason, only an errno, so a refusal names no head.
//!
//! A device the session cannot drive (paused, or no longer the DRM master) is not tested: it
//! is [`TestError::Unavailable`], told apart from a refusal. Each TEST logs `config test` at
//! INFO with its `result` (`ok`, `refused:<errno>`, `unavailable:<why>`; m5a-s9 3.2 (e), the
//! s9-config reader in `tty_report`).

use std::io;
use std::os::fd::AsFd as _;

use rustix::io::Errno;
use smithay::backend::drm::DrmDeviceFd;
use smithay::reexports::drm::control::{AtomicCommitFlags, Device as _, crtc, encoder};

use super::atomic_plan::{
    self, AtomicPlan, ConnectorState, DeviceSnapshot, EndState, ObjectProperties, PlanError,
    PlaneKind, PlaneState,
};
use super::card::ConnectorReading;
use super::kms::{KmsDevice, atomic_request};

/// What a configuration's TEST needs of a KMS device.
pub(crate) trait DeviceTestKms {
    /// Whether the session can commit to the device now: why not if it cannot.
    fn can_test(&self) -> Result<(), Unavailable>;

    /// What the device shows now, without what clients leased (`super::lease`): that is not
    /// the session's to write.
    fn snapshot(&self) -> io::Result<DeviceSnapshot>;

    /// Commits `plan` TEST_ONLY | ALLOW_MODESET (it changes nothing); the errno KMS refused
    /// it with.
    fn test_only(&mut self, plan: &AtomicPlan) -> Result<(), Errno>;
}

/// Why a device cannot be tested now.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Unavailable {
    /// The seat paused the session.
    #[error("the session is paused")]
    Inactive,
    /// The session is not the DRM master (another one took the device).
    #[error("this process is not the DRM master")]
    NotMaster,
}

impl Unavailable {
    /// The reason as the `config test` log line names it.
    fn name(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::NotMaster => "not-master",
        }
    }
}

/// Why a configuration did not pass its TEST.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TestError {
    /// KMS refused the end state.
    #[error("KMS refused the configuration ({errno})")]
    Refused { errno: Errno },
    /// The device could not be tested.
    #[error("the configuration cannot be tested now: {0}")]
    Unavailable(#[from] Unavailable),
    /// The device changed since the configuration was prepared (its generation went on, see
    /// `app::tty::kms_order`): it is to be prepared again.
    #[error("the configuration was prepared before the outputs changed")]
    Stale,
    /// The end state cannot be planned on the device (refused before any TEST).
    #[error("the configuration cannot be planned: {0}")]
    Plan(#[from] PlanError),
    /// Reading what the device shows failed.
    #[error("reading the KMS device: {0}")]
    Read(#[source] io::Error),
}

/// TESTs `end` on `kms` (see the module documentation).
pub(crate) fn run(kms: &mut impl DeviceTestKms, end: &EndState) -> Result<(), TestError> {
    let tested = test(kms, end);
    let result = match &tested {
        Ok(()) => "ok".to_owned(),
        Err(TestError::Refused { errno }) => format!("refused:{}", errno_name(*errno)),
        Err(TestError::Unavailable(why)) => format!("unavailable:{}", why.name()),
        Err(TestError::Plan(_)) => "unplanned".to_owned(),
        Err(TestError::Read(_)) => "unread".to_owned(),
        Err(TestError::Stale) => "stale".to_owned(),
    };
    match &tested {
        Ok(()) | Err(TestError::Refused { .. } | TestError::Unavailable(_)) => {
            tracing::info!(%result, lit = end.heads.len(), kept = end.kept.len(), "config test");
        }
        Err(e) => {
            tracing::warn!(%result, error = %e, "config test");
        }
    }
    tested
}

fn test(kms: &mut impl DeviceTestKms, end: &EndState) -> Result<(), TestError> {
    kms.can_test()?;
    let now = kms.snapshot().map_err(TestError::Read)?;
    let plan = atomic_plan::plan(end, &now)?;
    match kms.test_only(&plan) {
        Ok(()) => Ok(()),
        Err(Errno::ACCESS | Errno::PERM) => Err(Unavailable::NotMaster.into()),
        Err(errno) => Err(TestError::Refused { errno }),
    }
}

/// The errno's C name (`EINVAL`), as the `config test` log line names a refusal.
fn errno_name(errno: Errno) -> String {
    let named = [
        (Errno::INVAL, "EINVAL"),
        (Errno::RANGE, "ERANGE"),
        (Errno::NOSPC, "ENOSPC"),
        (Errno::NOMEM, "ENOMEM"),
        (Errno::BUSY, "EBUSY"),
        (Errno::NOENT, "ENOENT"),
    ];
    named.iter().find(|(e, _)| *e == errno).map_or_else(
        || format!("errno{}", errno.raw_os_error()),
        |(_, n)| (*n).to_owned(),
    )
}

/// The KMS device of the TTY mode: its objects read through its fd, the TEST an atomic
/// commit on it.
impl DeviceTestKms for KmsDevice {
    fn can_test(&self) -> Result<(), Unavailable> {
        if self.is_paused() {
            return Err(Unavailable::Inactive);
        }
        if !self.is_master() {
            return Err(Unavailable::NotMaster);
        }
        Ok(())
    }

    fn snapshot(&self) -> io::Result<DeviceSnapshot> {
        read_snapshot(self.device_fd()).map(|snapshot| self.not_leased(snapshot))
    }

    fn test_only(&mut self, plan: &AtomicPlan) -> Result<(), Errno> {
        let request = atomic_request(plan.writes()).map_err(|_| Errno::INVAL)?;
        self.device_fd()
            .atomic_commit(
                AtomicCommitFlags::TEST_ONLY | AtomicCommitFlags::ALLOW_MODESET,
                request,
            )
            .map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))
    }
}

/// What `dev` shows now: every connector (with the CRTCs its encoders can drive, read
/// without a probe), CRTC and plane, with their properties.
pub(super) fn read_snapshot(dev: &DrmDeviceFd) -> io::Result<DeviceSnapshot> {
    let resources = dev.resource_handles()?;
    let mut snapshot = DeviceSnapshot::default();
    for &connector in resources.connectors() {
        let state = connector_state(
            &ConnectorReading::read(dev, connector, false)?,
            resources.crtcs(),
            |encoder| Ok(resources.filter_crtcs(dev.get_encoder(encoder)?.possible_crtcs())),
            object_properties(dev, connector.into())?,
        )?;
        snapshot.connectors.insert(connector.into(), state);
    }
    for &crtc in resources.crtcs() {
        let properties = object_properties(dev, crtc.into())?;
        snapshot.crtcs.insert(crtc.into(), properties);
    }
    for plane in dev.plane_handles()? {
        let info = dev.get_plane(plane)?;
        let properties = object_properties(dev, plane.into())?;
        let kind = properties.get("type").and_then(|kind| {
            [
                ("Primary", PlaneKind::Primary),
                ("Overlay", PlaneKind::Overlay),
                ("Cursor", PlaneKind::Cursor),
            ]
            .into_iter()
            .find(|(name, _)| kind.entry(name) == Some(kind.value))
            .map(|(_, kind)| kind)
        });
        let Some(kind) = kind else {
            continue;
        };
        let possible_crtcs = resources
            .filter_crtcs(info.possible_crtcs())
            .into_iter()
            .map(u32::from)
            .collect();
        let state = PlaneState {
            kind,
            possible_crtcs,
            properties,
        };
        snapshot.planes.insert(plane.into(), state);
    }
    Ok(snapshot)
}

/// A connector as the snapshot holds it: the CRTCs of `crtcs` (in that order) that its
/// encoders can drive, each encoder's as `encoder_crtcs` reads them, and its `properties`.
///
/// It takes the connector as [`ConnectorReading`] read it (`read_snapshot` reads without a
/// probe), not as drm-rs's `get_connector` does: that has the kernel probe every connector
/// that lists no modes (an empty port), about 0.7 s of the master's loop at each TEST
/// (ADR-019 決定 6, CP-M5a-3 E3-1).
pub(super) fn connector_state(
    reading: &ConnectorReading,
    crtcs: &[crtc::Handle],
    mut encoder_crtcs: impl FnMut(encoder::Handle) -> io::Result<Vec<crtc::Handle>>,
    properties: ObjectProperties,
) -> io::Result<ConnectorState> {
    let mut possible = Vec::new();
    for &encoder in reading.encoders() {
        possible.extend(encoder_crtcs(encoder)?);
    }
    let possible_crtcs = crtcs
        .iter()
        .filter(|crtc| possible.contains(crtc))
        .map(|&crtc| u32::from(crtc))
        .collect();
    Ok(ConnectorState {
        possible_crtcs,
        properties,
    })
}

/// The properties of the KMS object `object` with their values, and the entries of its
/// enum and bitmask properties.
fn object_properties(dev: &DrmDeviceFd, object: u32) -> io::Result<ObjectProperties> {
    let (mut ids, mut values) = (Vec::new(), Vec::new());
    drm_ffi::mode::get_properties(
        dev.as_fd(),
        object,
        drm_ffi::DRM_MODE_OBJECT_ANY,
        Some(&mut ids),
        Some(&mut values),
    )?;
    let mut properties = ObjectProperties::new();
    for (id, value) in ids.into_iter().zip(values) {
        // Both lists are asked for: the kernel writes the values (a range's bounds, an
        // enum's entries) to the pointer it is given whenever their count is not zero, and
        // drm-ffi keeps the count of its first call with a null pointer (EFAULT).
        let (mut bounds, mut entries) = (Vec::new(), Vec::new());
        let info =
            drm_ffi::mode::get_property(dev.as_fd(), id, Some(&mut bounds), Some(&mut entries))?;
        let name = c_name(&info.name);
        let entries: Vec<(String, u64)> = entries
            .iter()
            .map(|entry| (c_name(&entry.name), entry.value))
            .collect();
        let entries: Vec<(&str, u64)> = entries.iter().map(|(n, v)| (n.as_str(), *v)).collect();
        properties = properties.with_entries(&name, id, value, &entries);
    }
    Ok(properties)
}

/// A NUL-padded name of the KMS uapi.
fn c_name(name: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = name
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| u8::from_ne_bytes(c.to_ne_bytes()))
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(all(test, feature = "testkit"))]
mod tests {
    use koke_resource::census::Census;
    use rustix::io::Errno;

    use super::{DeviceTestKms, TestError, Unavailable, run};
    use crate::backend::tty::atomic_plan::{
        AtomicPlan, DeviceSnapshot, EndState, HeadColor, KeptHead, LitHead, PlanError,
    };
    use crate::backend::tty::kms::KmsSession as _;
    use crate::backend::tty::output_choice::ModeFacts;
    use crate::testkit::fake_color_kms::dp2;
    use crate::testkit::fake_tty::{
        CRTCS, ConfigRefusal, FakeKms, PRIMARY_PLANES, dp2_connector, dp4_connector,
        hdmi_a2_connector,
    };
    use crate::testkit::log_capture::capture;
    use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

    const UHD_60: ModeFacts = ModeFacts {
        width: 3840,
        height: 2160,
        refresh_mhz: 60_000,
        preferred: true,
    };
    const UHD_144: ModeFacts = ModeFacts {
        width: 3840,
        height: 2160,
        refresh_mhz: 143_998,
        preferred: false,
    };
    const FHD_60: ModeFacts = ModeFacts {
        width: 1920,
        height: 1080,
        refresh_mhz: 60_000,
        preferred: true,
    };

    fn desk(journal: &TtyJournal) -> FakeKms {
        let mut kms = FakeKms::new(journal.clone(), DeviceState::new(), &Census::default());
        kms.set_connectors(vec![dp2_connector(), hdmi_a2_connector(), dp4_connector()]);
        kms
    }

    /// This desk's three heads lit in `modes`, each on its CRTC with a prepared FB.
    fn three(kms: &FakeKms, modes: [ModeFacts; 3]) -> EndState {
        let connectors = [dp2::CONNECTOR, hdmi_a2_connector().id, dp4_connector().id];
        let heads = (0..3)
            .map(|i| LitHead {
                connector: connectors[i],
                crtc: CRTCS[i],
                primary: PRIMARY_PLANES[i],
                fb: 700 + u32::try_from(i).unwrap(),
                mode_blob: kms.mode_blob(modes[i]),
                size: (u32::from(modes[i].width), u32::from(modes[i].height)),
                color: HeadColor::SDR,
                vrr: false,
            })
            .collect();
        EndState {
            heads,
            kept: Vec::new(),
        }
    }

    fn tests_in(journal: &TtyJournal) -> Vec<TtyEntry> {
        journal
            .take()
            .into_iter()
            .filter(|e| matches!(e, TtyEntry::TestConfiguration { .. }))
            .collect()
    }

    #[test]
    fn a_configuration_kms_takes_passes_one_test_that_changes_nothing() {
        let journal = TtyJournal::new();
        let mut kms = desk(&journal);
        kms.refuse_configurations(ConfigRefusal::PixelRate { max_mpixels: 1300 });
        let end = three(&kms, [UHD_60, FHD_60, FHD_60]);

        let (passed, log) = capture(|| run(&mut kms, &end));

        passed.expect("KMS takes it");
        assert_eq!(
            journal.take(),
            [TtyEntry::TestConfiguration { refused: None }],
            "one TEST, no modeset"
        );
        assert!(kms.driven().is_empty());
        let logged = log.lines("config test");
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].field("result"), Some("ok"));
    }

    #[test]
    fn a_configuration_kms_refuses_is_refused_with_its_errno() {
        let journal = TtyJournal::new();
        let mut kms = desk(&journal);
        kms.refuse_configurations(ConfigRefusal::PixelRate { max_mpixels: 1300 });
        let end = three(&kms, [UHD_144, FHD_60, FHD_60]);

        let (refused, log) = capture(|| run(&mut kms, &end));

        assert!(
            matches!(
                refused,
                Err(TestError::Refused {
                    errno: Errno::INVAL
                })
            ),
            "{refused:?}"
        );
        assert_eq!(tests_in(&journal).len(), 1);
        assert!(kms.driven().is_empty(), "no modeset");
        let logged = log.lines("config test");
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].field("result"), Some("refused:EINVAL"));
    }

    /// The S9 log's `config test` lines (m5a-s9 3.3; cp-m5a-3-review E4-3): a TEST KMS
    /// takes and one it refuses, as kokewm's log format writes them, are the lines of the
    /// shared fixture `tests/fixtures/s9-log.txt` logged here (the time only by its shape),
    /// which the e2e's `tty_report::names` reads as S9's report reads kokewm.log.
    #[test]
    fn the_config_test_writes_the_pinned_lines() {
        use crate::testkit::log_capture::written;

        const PINNED: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/s9-log.txt"
        ));
        let journal = TtyJournal::new();
        let mut kms = desk(&journal);
        kms.refuse_configurations(ConfigRefusal::PixelRate { max_mpixels: 1300 });
        let (passes, refused) = (
            three(&kms, [UHD_60, FHD_60, FHD_60]),
            three(&kms, [UHD_144, FHD_60, FHD_60]),
        );

        let ((), text) = written(|| {
            run(&mut kms, &passes).expect("KMS takes it");
            run(&mut kms, &refused).expect_err("KMS refuses it");
        });

        // A line's time (up to the first space) by its shape: its digits as 0.
        let shape = |line: &str| {
            let (time, rest) = line.split_once(' ').unwrap_or((line, ""));
            (
                time.replace(|c: char| c.is_ascii_digit(), "0"),
                rest.to_owned(),
            )
        };
        let here = |line: &&str| line.contains(" kokewm_core::backend::tty::device_test");
        assert_eq!(
            text.lines().filter(here).map(shape).collect::<Vec<_>>(),
            PINNED.lines().filter(here).map(shape).collect::<Vec<_>>(),
            "written:\n{text}"
        );
    }

    /// m5a-tables 5.3 (2): a device the session cannot drive is not tested, and that is no
    /// refusal.
    #[test]
    fn a_paused_device_is_not_tested() {
        let journal = TtyJournal::new();
        let mut kms = desk(&journal);
        let end = three(&kms, [UHD_60, FHD_60, FHD_60]);
        kms.pause();

        let (unavailable, log) = capture(|| run(&mut kms, &end));

        assert!(
            matches!(
                unavailable,
                Err(TestError::Unavailable(Unavailable::Inactive))
            ),
            "{unavailable:?}"
        );
        assert!(tests_in(&journal).is_empty(), "not tested");
        assert_eq!(
            log.lines("config test")[0].field("result"),
            Some("unavailable:inactive")
        );
    }

    /// The master lost between the check and the commit: KMS refuses with EACCES.
    #[test]
    fn a_test_refused_for_the_master_is_unavailable() {
        struct LostMaster;
        impl DeviceTestKms for LostMaster {
            fn can_test(&self) -> Result<(), Unavailable> {
                Ok(())
            }
            fn snapshot(&self) -> std::io::Result<DeviceSnapshot> {
                Ok(DeviceSnapshot::default())
            }
            fn test_only(&mut self, _: &AtomicPlan) -> Result<(), Errno> {
                Err(Errno::ACCESS)
            }
        }

        let tested = run(&mut LostMaster, &EndState::default());

        assert!(
            matches!(tested, Err(TestError::Unavailable(Unavailable::NotMaster))),
            "{tested:?}"
        );
    }

    #[test]
    fn a_configuration_that_cannot_be_planned_is_not_tested() {
        let journal = TtyJournal::new();
        let mut kms = desk(&journal);
        let mut end = three(&kms, [UHD_60, FHD_60, FHD_60]);
        end.kept.push(KeptHead {
            connector: dp2::CONNECTOR,
            crtc: CRTCS[3],
        });

        let unplanned = run(&mut kms, &end);

        assert!(
            matches!(unplanned, Err(TestError::Plan(PlanError::Shared(_)))),
            "{unplanned:?}"
        );
        assert!(tests_in(&journal).is_empty());
    }
}
