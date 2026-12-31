// SPDX-License-Identifier: GPL-3.0-or-later
//! The KMS device and the seat of the TTY mode without hardware: pausing, resuming, color
//! writes, the heads' chains and VT switches are recorded in a [`TtyJournal`], and fail when
//! the test says so. Neither fake produces session events: the test delivers the pauses and
//! activations itself. [`FakeSeat`] stands for libseat's session below the backend's own
//! seat and KMS code.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use koke_resource::census::Census;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::drm::DrmError;
use smithay::backend::session::Session;
use smithay::backend::session::libseat::Error as SeatError;
use smithay::reexports::rustix::fs::OFlags;
use smithay::reexports::rustix::io::Errno;

use super::fake_color_kms::{FakeColorKms, color_properties, dp2, dp2_color_properties};
use super::fake_leases::FakeLeases;
use super::tty_journal::{DeviceState, TtyEntry, TtyJournal};
use crate::app::tty::outputs::configuration::{ConfigurationKms, PrepareError, PreparedIds};
use crate::app::tty::outputs::{Drive, HeadKms, ScanoutModifiers};
use crate::backend::tty::atomic_plan::{
    AtomicPlan, ConnectorState, DeviceSnapshot, EndState, ObjectProperties, PlaneKind, PlaneState,
};
use crate::backend::tty::color::request::BlobId;
use crate::backend::tty::color::writer::ColorWriter;
use crate::backend::tty::color::{
    ColorApplyError, ConnectorColor, ConnectorColorState, ConnectorColors, ConnectorRamps,
    RampCommit, RampError, ReadBack,
};
use crate::backend::tty::device_test::{self, DeviceTestKms, TestError, Unavailable};
use crate::backend::tty::error::TtyError;
use crate::backend::tty::kms::{HeadState, KmsSession};
use crate::backend::tty::output_choice::{ConnectorFacts, ModeFacts};
use crate::backend::tty::seat::VtSwitch;
use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC};
use crate::output::correction::GammaRamp;
use crate::output::drm::{ScanoutError, ScanoutFormat};

/// More calls than any test makes of [`FakeSeat`]: a loop that no longer ends then fails
/// instead of filling the memory.
const MAX_SEAT_CALLS: usize = 100_000;

/// A seat session in place of libseat's: it hands out the files the test gives it (never a
/// device node) and records what it is asked. It is always active.
#[derive(Debug, Default)]
pub(crate) struct FakeSeat {
    devices: Vec<OwnedFd>,
    opened: Vec<PathBuf>,
    switches: Vec<i32>,
    refuse_switches: Option<Errno>,
}

impl FakeSeat {
    /// A seat that refuses to open anything (`ENOENT`) until given files to hand out.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The next `open` hands out `fd`, whatever path it is asked for.
    pub(crate) fn hand_out(&mut self, fd: OwnedFd) {
        self.devices.push(fd);
    }

    /// Every VT switch from now on fails with `errno`, as libseat fails when logind refuses.
    pub(crate) fn refuse_switches(&mut self, errno: Errno) {
        self.refuse_switches = Some(errno);
    }

    /// The paths `open` was asked for, oldest first.
    pub(crate) fn opened(&self) -> &[PathBuf] {
        &self.opened
    }

    /// The VTs `change_vt` was asked for, oldest first.
    pub(crate) fn switches(&self) -> &[i32] {
        &self.switches
    }

    fn count_call(&self) {
        assert!(
            self.opened.len() + self.switches.len() < MAX_SEAT_CALLS,
            "runaway: the fake seat was called {MAX_SEAT_CALLS} times without the test ending"
        );
    }
}

impl Session for FakeSeat {
    type Error = SeatError;

    fn open(&mut self, path: &Path, _flags: OFlags) -> Result<OwnedFd, SeatError> {
        self.count_call();
        self.opened.push(path.to_owned());
        if self.devices.is_empty() {
            return Err(SeatError::FailedToOpenDevice(Errno::NOENT));
        }
        Ok(self.devices.remove(0))
    }

    fn close(&mut self, _fd: OwnedFd) -> Result<(), SeatError> {
        Ok(())
    }

    fn change_vt(&mut self, vt: i32) -> Result<(), SeatError> {
        self.count_call();
        self.switches.push(vt);
        match self.refuse_switches {
            Some(errno) => Err(SeatError::FailedToChangeVt(errno)),
            None => Ok(()),
        }
    }

    fn is_active(&self) -> bool {
        true
    }

    fn seat(&self) -> String {
        String::from("seat0")
    }
}

/// A KMS device that is paused and resumed, writing the color of the connectors it drives:
/// DP-2 from the start, and every connector a chain is made for.
///
/// Its shared state tells whether the device can be used, so an activation told to fail
/// ([`fail_next_activations`](Self::fail_next_activations)) leaves it inactive. Under logind,
/// Smithay instead marks the real device active and KMS refuses its commits (`EACCES`) until
/// the seat hands the DRM master back: the surface's frames are refused either way, and
/// `KmsDevice::reset` deals with the mark. An activation whose color write fails leaves it
/// active, as `KmsDevice` turns Smithay's device on before it writes the color. An
/// activation after a pause and every reset turn every output off, as
/// `DrmDevice::activate(true)` does when the device was inactive (`device/mod.rs:437`) and
/// `DrmDevice::reset_state` does: the scanout fake's next commit is then a modeset.
///
/// The colors go through the real [`ColorWriter`]s (one per connector, as `KmsDevice` keeps
/// them) onto one [`FakeColorKms`] the test shares ([`color_kms`](Self::color_kms)), so the
/// blob logic is the device's own; the writers' blobs count in the census given. While it is
/// paused, the shared [`FakeColorKms`] records any call made on its fd. Dropped, it leaves
/// the blobs it holds to the fd's close, as `KmsDevice`. As a [`ConnectorColor`] it is
/// DP-2's.
///
/// As the configurator's [`HeadKms`] it has connectors (DP-2 alone unless the test sets
/// others, [`set_connectors`](Self::set_connectors)), with the EDIDs the test gives
/// ([`set_edid`](Self::set_edid)). Like the kernel, it keeps listing a connector's modes
/// when another monitor is plugged in ([`set_monitor`](Self::set_monitor)) until the DRM
/// master probes it ([`probed_connector`](Self::probed_connector)). It makes a [`FakeCrtc`]
/// for each chain, as Smithay's `DrmDevice::create_surface` and `DrmCompositor::new` make a
/// surface whose first buffer KMS tests: refused while the device is inactive, for a
/// connector that is not connected, a CRTC that cannot drive it or that another chain holds,
/// or a mode the connector lacks, and when the test refuses that connector's buffers
/// ([`refuse_chains`](Self::refuse_chains)). A head reads back (`KmsSession::head_state`)
/// the mode its chain drives while a commit lit its CRTC, and its connector's link-status;
/// the test can blank the next readings ([`show_no_mode`](Self::show_no_mode)).
pub(crate) struct FakeKms {
    journal: TtyJournal,
    device: DeviceState,
    /// The seat paused the session and has not activated it since.
    paused: bool,
    /// The session is the DRM master, as `KmsDevice` tells: not paused since the start or
    /// since the last activation (or reset) that succeeded.
    master: bool,
    /// The next this many calls of `activate` or `reset` fail.
    failing_activations: u32,
    color_kms: Rc<RefCell<FakeColorKms>>,
    /// By connector: the CRTC of its color properties, and its writer.
    writers: BTreeMap<u32, (u32, ColorWriter)>,
    /// Where the writers' blobs count.
    census: Census,
    heads: Rc<RefCell<FakeHeads>>,
    edids: BTreeMap<u32, Vec<u8>>,
    /// By connector: its vrr_capable property's value; a connector without one lacks the
    /// property (HDMI on i915).
    vrr_capable: BTreeMap<u32, bool>,
    /// The next this many readings of a head show its CRTC without a mode.
    no_mode_readings: Cell<u32>,
    /// The rules by which a configuration's TEST is refused.
    refusals: Vec<ConfigRefusal>,
    /// The mode blobs made ([`mode_blob`](Self::mode_blob)), by id.
    mode_blobs: RefCell<BTreeMap<u32, ModeFacts>>,
    /// The formats the renderer draws, as a configuration's preparation reads them.
    render_formats: FormatSet,
    /// What every primary plane takes (its IN_FORMATS).
    primary_formats: FormatSet,
    /// The first buffers configurations prepared and have not let go.
    preparations: Rc<RefCell<FakePreparations>>,
    /// The connectors whose prepared buffers get no framebuffer.
    refused_framebuffers: BTreeSet<u32>,
    /// The modifiers of which prepared buffers get no framebuffer.
    refused_framebuffer_modifiers: Vec<Modifier>,
    /// The VRR_ENABLED each CRTC was written in the last configuration's TEST.
    tested_vrr: Vec<(u32, bool)>,
    /// What clients leased (`fake_leases`).
    pub(super) leases: FakeLeases,
}

/// The first buffers prepared on a [`FakeKms`] that live (by framebuffer id), and how many
/// were made.
#[derive(Debug, Default)]
struct FakePreparations {
    live: BTreeMap<u32, Format>,
    made: u32,
}

/// What a configuration prepared for one head on a [`FakeKms`]: its first buffer's
/// framebuffer (of a format) and its HDR metadata's blob, let go when dropped.
#[derive(Debug)]
pub(crate) struct FakePrepared {
    fb: u32,
    format: Format,
    preparations: Rc<RefCell<FakePreparations>>,
}

impl Drop for FakePrepared {
    fn drop(&mut self) {
        self.preparations.borrow_mut().live.remove(&self.fb);
    }
}

/// A rule by which [`FakeKms::test_configuration`] refuses a configuration (`EINVAL`), as
/// the kernel's atomic check refuses one the display engine cannot drive, which no
/// TEST_ONLY commit of one CRTC alone sees (m5a-plan X0, ADR-019 決定 3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ConfigRefusal {
    /// The lit CRTCs' pixel rates (width × height × refresh) sum above this many megapixels
    /// a second (the bandwidth the heads share).
    PixelRate { max_mpixels: u64 },
    /// More CRTCs lit than this.
    LitCrtcs { max: usize },
    /// More CRTCs with a mode than this, lit or off.
    #[cfg_attr(
        not(feature = "gpu-tests"),
        expect(dead_code, reason = "the TTY's GPU tests of a dark desk ask it")
    )]
    DrivenCrtcs { max: usize },
    /// `connector` lit in this mode (a link that cannot carry it).
    Mode { connector: u32, mode: ModeFacts },
    /// A primary plane scanning out a prepared buffer of this modifier (a layout the display
    /// engine cannot scan out at the configuration's bandwidth, as RC_CCS_CC may be).
    Modifier(Modifier),
}

/// The connectors of a fake KMS device and the CRTCs its chains hold, shared with those
/// chains ([`FakeCrtc`]).
#[derive(Debug)]
struct FakeHeads {
    connectors: Vec<ConnectorFacts>,
    /// By CRTC: what the chain holding it drives.
    driven: BTreeMap<u32, FakeDriven>,
    /// The connectors whose chains KMS refuses, by the modifiers asked for.
    refused: BTreeSet<(u32, ScanoutModifiers)>,
    /// The connectors whose chains made of a prepared buffer do not take it.
    refused_prepared: BTreeSet<u32>,
    /// The connectors whose chains KMS refuses in a mode, however they are made.
    refused_modes: Vec<(u32, ModeFacts)>,
    /// By CRTC: the format of the prepared buffer its chain started with.
    first_buffers: BTreeMap<u32, Format>,
    /// By connector: the modes of the monitor plugged in ([`FakeKms::set_monitor`]), which
    /// the connector lists once the DRM master probes it.
    unprobed: BTreeMap<u32, Vec<ModeFacts>>,
}

/// What a chain of the fake KMS device drives on its CRTC.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct FakeDriven {
    pub(crate) connector: u32,
    pub(crate) drive: Drive,
}

impl FakeKms {
    /// A device in use, recording its calls in `journal`; `device` is the device state the
    /// scanout fake of its surface shares. Its metadata blobs count in `census`.
    pub(crate) fn new(journal: TtyJournal, device: DeviceState, census: &Census) -> Self {
        device.set_active(true);
        let dp2_writer = ColorWriter::new(dp2_color_properties(), census);
        Self {
            journal,
            device,
            paused: false,
            master: true,
            failing_activations: 0,
            color_kms: Rc::new(RefCell::new(FakeColorKms::dp2())),
            writers: BTreeMap::from([(dp2::CONNECTOR, (dp2::CRTC, dp2_writer))]),
            census: census.clone(),
            heads: Rc::new(RefCell::new(FakeHeads {
                connectors: vec![dp2_connector()],
                driven: BTreeMap::new(),
                refused: BTreeSet::new(),
                refused_prepared: BTreeSet::new(),
                refused_modes: Vec::new(),
                first_buffers: BTreeMap::new(),
                unprobed: BTreeMap::new(),
            })),
            edids: BTreeMap::new(),
            vrr_capable: BTreeMap::new(),
            no_mode_readings: Cell::new(0),
            refusals: Vec::new(),
            mode_blobs: RefCell::new(BTreeMap::new()),
            render_formats: a770_scanout_formats(),
            primary_formats: a770_scanout_formats(),
            preparations: Rc::default(),
            refused_framebuffers: BTreeSet::new(),
            refused_framebuffer_modifiers: Vec::new(),
            tested_vrr: Vec::new(),
            leases: FakeLeases::default(),
        }
    }

    /// Records `entry` among the device's calls.
    pub(super) fn record(&self, entry: TtyEntry) {
        self.journal.record(entry);
    }

    /// The device reports `connectors` from now on.
    pub(crate) fn set_connectors(&mut self, connectors: Vec<ConnectorFacts>) {
        self.heads.borrow_mut().connectors = connectors;
    }

    /// `connector` is plugged in or unplugged from now on (a hotplug, which the test then
    /// reports through the testkit's `FakeUdev`): KMS refuses chains of an unplugged one.
    pub(crate) fn set_connected(&mut self, connector: u32, connected: bool) {
        let mut heads = self.heads.borrow_mut();
        let facts = heads
            .connectors
            .iter_mut()
            .find(|c| c.id == connector)
            .expect("a connector of the device");
        facts.connected = connected;
    }

    /// `connector` lists `modes` from now on, as a probe by another DRM master may leave it
    /// while another VT is shown (S5a, 2026-10-06: more modes of the same monitor).
    pub(crate) fn set_modes(&mut self, connector: u32, modes: Vec<ModeFacts>) {
        let mut heads = self.heads.borrow_mut();
        let facts = heads
            .connectors
            .iter_mut()
            .find(|c| c.id == connector)
            .expect("a connector of the device");
        facts.modes = modes;
    }

    /// Another monitor is plugged into `connector`, whose EDID is `edid` and whose modes are
    /// `modes` (a hotplug, which the test then reports through the testkit's `FakeUdev`). As
    /// the kernel's hot-plug detection does (i915's), the connector is connected and reports
    /// the new EDID at once, but lists the modes of the monitor before until the DRM master
    /// probes it ([`probed_connector`](Self::probed_connector); drm_connector.c:3358-3366).
    pub(crate) fn set_monitor(&mut self, connector: u32, edid: Vec<u8>, modes: Vec<ModeFacts>) {
        self.set_connected(connector, true);
        self.set_edid(connector, edid);
        self.heads.borrow_mut().unprobed.insert(connector, modes);
    }

    /// What the device reports of `connector` after a probe, as `KmsDevice::probed_connector`:
    /// a probe by the DRM master ([`is_master`](Self::is_master)) lists the modes of the
    /// monitor plugged in; another client's only reads the connector. `Query` for a connector
    /// the device does not have.
    pub(crate) fn probed_connector(&self, connector: u32) -> Result<ConnectorFacts, TtyError> {
        let mut heads = self.heads.borrow_mut();
        let modes = self
            .master
            .then(|| heads.unprobed.remove(&connector))
            .flatten();
        let facts = heads
            .connectors
            .iter_mut()
            .find(|c| c.id == connector)
            .ok_or_else(|| TtyError::Query(std::io::Error::from(std::io::ErrorKind::NotFound)))?;
        if let Some(modes) = modes {
            facts.modes = modes;
        }
        Ok(facts.clone())
    }

    /// Whether the session is the DRM master as `KmsDevice::is_master` tells: not paused since
    /// the start, or since the last activation (or reset) that succeeded.
    pub(crate) fn is_master(&self) -> bool {
        self.master
    }

    /// logind takes the DRM master away, which it does before it tells kokeWM about the pause.
    pub(crate) fn lose_master(&mut self) {
        self.master = false;
    }

    /// What the device reports of `connector` now.
    pub(crate) fn connector(&self, connector: u32) -> Option<ConnectorFacts> {
        self.heads
            .borrow()
            .connectors
            .iter()
            .find(|c| c.id == connector)
            .cloned()
    }

    /// Whether `connector` is connected.
    pub(crate) fn is_connected(&self, connector: u32) -> bool {
        self.heads
            .borrow()
            .connectors
            .iter()
            .any(|c| c.id == connector && c.connected)
    }

    /// `connector` reports `edid` from now on.
    pub(crate) fn set_edid(&mut self, connector: u32, edid: Vec<u8>) {
        self.edids.insert(connector, edid);
    }

    /// The EDID `connector` reports, as `KmsDevice::edid`.
    pub(crate) fn edid(&self, connector: u32) -> Option<Vec<u8>> {
        self.edids.get(&connector).cloned()
    }

    /// `connector`'s vrr_capable property reads `capable` from now on; `None`: the connector
    /// lacks the property (as HDMI on i915), as every connector does at first.
    pub(crate) fn set_vrr_capable(&mut self, connector: u32, capable: Option<bool>) {
        match capable {
            Some(capable) => self.vrr_capable.insert(connector, capable),
            None => self.vrr_capable.remove(&connector),
        };
    }

    /// `connector`'s vrr_capable, as `KmsDevice::vrr_capable`: `None` without the property.
    pub(crate) fn vrr_capable(&self, connector: u32) -> Option<bool> {
        self.vrr_capable.get(&connector).copied()
    }

    /// From now on a configuration's TEST that `rule` matches is refused (`EINVAL`).
    pub(crate) fn refuse_configurations(&mut self, rule: ConfigRefusal) {
        self.refusals.push(rule);
    }

    /// From now on no configuration's TEST is refused by a rule.
    #[cfg_attr(
        not(feature = "gpu-tests"),
        expect(dead_code, reason = "the TTY's GPU tests of a dark desk ask it")
    )]
    pub(crate) fn accept_configurations(&mut self) {
        self.refusals.clear();
    }

    /// The MODE_ID blob of `mode` (made once per mode), as the preparation of a
    /// configuration makes it.
    pub(crate) fn mode_blob(&self, mode: ModeFacts) -> BlobId {
        let mut blobs = self.mode_blobs.borrow_mut();
        let found = blobs
            .iter()
            .find(|(_, m)| same_mode(m, &mode))
            .map(|(&id, _)| id);
        let id = found.unwrap_or_else(|| {
            let id = FIRST_MODE_BLOB + u32::try_from(blobs.len()).expect("a few blobs");
            blobs.insert(id, mode);
            id
        });
        BlobId(id)
    }

    /// What the device shows now ([`DeviceSnapshot`]), with this desk's A770 property ids
    /// (KMS's ids are the device's, shared by its objects): each connector on the CRTC of
    /// the chain driving it while that CRTC is lit, with its color (Colorspace,
    /// HDR_OUTPUT_METADATA, max bpc, link-status) as the color commits and the driver left
    /// it, each CRTC with its chain's mode while lit and its LUTs as written, and each
    /// CRTC's primary (scanning out a framebuffer while lit) and cursor plane.
    pub(crate) fn snapshot(&self) -> DeviceSnapshot {
        let heads = self.heads.borrow();
        let lit = |crtc: u32| {
            heads
                .driven
                .get(&crtc)
                .filter(|_| self.device.crtc_lit(crtc))
        };
        let color = self.color_kms.borrow();
        let connectors = heads
            .connectors
            .iter()
            .map(|facts| {
                let on = CRTCS
                    .into_iter()
                    .find(|&crtc| lit(crtc).is_some_and(|d| d.connector == facts.id));
                // As the color commits and the driver left them, SDR's defaults before any.
                let written = |property, sdr| color.value(facts.id, property).unwrap_or(sdr);
                let mut properties = ObjectProperties::new()
                    .with("CRTC_ID", prop::CRTC_ID, on.map_or(0, u64::from))
                    .with_entries(
                        "link-status",
                        dp2::LINK_STATUS,
                        written(dp2::LINK_STATUS, 0),
                        &[("Good", 0), ("Bad", 1)],
                    )
                    .with_entries(
                        "Colorspace",
                        dp2::COLORSPACE,
                        written(dp2::COLORSPACE, 0),
                        &[("Default", 0), ("BT2020_RGB", dp2::BT2020_RGB)],
                    )
                    .with("max bpc", dp2::MAX_BPC, written(dp2::MAX_BPC, 8))
                    .with(
                        "HDR_OUTPUT_METADATA",
                        dp2::HDR_OUTPUT_METADATA,
                        written(dp2::HDR_OUTPUT_METADATA, 0),
                    );
                if let Some(capable) = self.vrr_capable(facts.id) {
                    properties =
                        properties.with("vrr_capable", prop::VRR_CAPABLE, u64::from(capable));
                }
                let state = ConnectorState {
                    possible_crtcs: facts.possible_crtcs.clone(),
                    properties,
                };
                (facts.id, state)
            })
            .collect();
        let crtcs = CRTCS
            .into_iter()
            .map(|crtc| {
                let mode = lit(crtc).map_or(0, |driven| {
                    let size = driven.drive.mode.size;
                    let side = |v: i32| u16::try_from(v).expect("a mode side");
                    let mode = mode_facts(
                        side(size.w()),
                        side(size.h()),
                        driven.drive.mode.refresh_mhz,
                        false,
                    );
                    u64::from(self.mode_blob(mode).0)
                });
                let lut = |property| color.value(crtc, property).unwrap_or(0);
                let properties = ObjectProperties::new()
                    .with("ACTIVE", prop::ACTIVE, u64::from(mode != 0))
                    .with("MODE_ID", prop::MODE_ID, mode)
                    .with(
                        "VRR_ENABLED",
                        dp2::VRR_ENABLED,
                        u64::from(self.device.vrr_enabled(crtc) == Some(true)),
                    )
                    .with("DEGAMMA_LUT", dp2::DEGAMMA_LUT, lut(dp2::DEGAMMA_LUT))
                    .with("CTM", dp2::CTM, lut(dp2::CTM))
                    .with("GAMMA_LUT", dp2::GAMMA_LUT, lut(dp2::GAMMA_LUT));
                (crtc, properties)
            })
            .collect();
        let mut planes = BTreeMap::new();
        for (index, crtc) in CRTCS.into_iter().enumerate() {
            let fb = if lit(crtc).is_some() { 1000 + crtc } else { 0 };
            planes.insert(PRIMARY_PLANES[index], plane(PlaneKind::Primary, crtc, fb));
            planes.insert(CURSOR_PLANES[index], plane(PlaneKind::Cursor, crtc, 0));
        }
        self.leases.shown_on(DeviceSnapshot {
            connectors,
            crtcs,
            planes,
        })
    }

    /// A TEST_ONLY | ALLOW_MODESET commit of `plan`, recorded
    /// ([`TtyEntry::TestConfiguration`]): refused with `EACCES` unless the session is the
    /// DRM master of the active device, and with `EINVAL` if it names an object, property or
    /// mode blob the device lacks, lights a CRTC without a mode or connector, or ends in a
    /// state a [`ConfigRefusal`] rule matches. Changes nothing.
    pub(crate) fn test_configuration(&mut self, plan: &AtomicPlan) -> Result<(), Errno> {
        let refused = self.refusal(plan);
        self.tested_vrr = plan
            .writes()
            .iter()
            .filter(|w| w.property == dp2::VRR_ENABLED)
            .map(|w| (w.object, w.value != 0))
            .collect();
        self.journal.record(TtyEntry::TestConfiguration { refused });
        refused.map_or(Ok(()), Err)
    }

    /// Why KMS refuses `plan`'s TEST (see [`test_configuration`](Self::test_configuration)).
    fn refusal(&self, plan: &AtomicPlan) -> Option<Errno> {
        if !self.master || !self.device.is_active() {
            return Some(Errno::ACCESS);
        }
        let mut end = self.snapshot();
        for w in plan.writes() {
            assert!(
                !(self.leases.out.heads()).any(|h| h.objects().any(|o| o == w.object)),
                "the configuration writes object {}, which a client leased",
                w.object
            );
            let properties = if let Some(c) = end.connectors.get_mut(&w.object) {
                &mut c.properties
            } else if let Some(p) = end.planes.get_mut(&w.object) {
                &mut p.properties
            } else if let Some(crtc) = end.crtcs.get_mut(&w.object) {
                crtc
            } else {
                return Some(Errno::INVAL);
            };
            if !properties.set(w.property, w.value) {
                return Some(Errno::INVAL);
            }
        }
        let blobs = self.mode_blobs.borrow();
        let (mut lit, mut driven) = (Vec::new(), 0);
        for (&crtc, properties) in &end.crtcs {
            if self.leases.out.crtcs().contains(&crtc) {
                continue;
            }
            let blob = properties.value("MODE_ID");
            let mode = u32::try_from(blob).ok().and_then(|id| blobs.get(&id));
            if blob != 0 && mode.is_none() {
                return Some(Errno::INVAL);
            }
            driven += usize::from(blob != 0);
            if properties.value("ACTIVE") == 0 {
                continue;
            }
            let Some(mode) = mode else {
                return Some(Errno::INVAL);
            };
            let on: Vec<u32> = end
                .connectors
                .iter()
                .filter(|(_, c)| c.properties.value("CRTC_ID") == u64::from(crtc))
                .map(|(&id, c)| (id, c.possible_crtcs.contains(&crtc)))
                .map(|(id, possible)| if possible { id } else { 0 })
                .collect();
            if on.is_empty() || on.contains(&0) {
                return Some(Errno::INVAL);
            }
            lit.extend(on.into_iter().map(|connector| (connector, *mode)));
        }
        let refused = self.refusals.iter().any(|rule| match *rule {
            ConfigRefusal::PixelRate { max_mpixels } => {
                let rate: u64 = lit
                    .iter()
                    .map(|(_, m)| {
                        u64::from(m.width) * u64::from(m.height) * u64::from(m.refresh_mhz)
                    })
                    .sum();
                // Pixels times millihertz: a megapixel a second is 10^9 of them.
                rate > max_mpixels.saturating_mul(1_000_000_000)
            }
            ConfigRefusal::LitCrtcs { max } => lit.len() > max,
            ConfigRefusal::DrivenCrtcs { max } => driven > max,
            ConfigRefusal::Mode { connector, mode } => lit
                .iter()
                .any(|(c, m)| *c == connector && same_mode(m, &mode)),
            ConfigRefusal::Modifier(modifier) => {
                let preparations = self.preparations.borrow();
                end.planes.values().any(|plane| {
                    let fb = u32::try_from(plane.properties.value("FB_ID")).unwrap_or(0);
                    plane.kind == PlaneKind::Primary
                        && preparations
                            .live
                            .get(&fb)
                            .is_some_and(|f| f.modifier == modifier)
                })
            }
        });
        refused.then_some(Errno::INVAL)
    }

    /// `crtc`'s VRR_ENABLED as the commits on the shared device state left it (`None`: none
    /// wrote it).
    pub(crate) fn vrr_enabled(&self, crtc: u32) -> Option<bool> {
        self.device.vrr_enabled(crtc)
    }

    /// The values `crtc`'s VRR_ENABLED took, one per change, oldest first.
    pub(crate) fn vrr_changes(&self, crtc: u32) -> Vec<bool> {
        self.device.vrr_changes(crtc)
    }

    /// From now on KMS refuses every chain of `connector` whose buffers have `modifiers` (in
    /// the TEST_ONLY commit of their first buffer).
    pub(crate) fn refuse_chains(&mut self, connector: u32, modifiers: ScanoutModifiers) {
        self.heads
            .borrow_mut()
            .refused
            .insert((connector, modifiers));
    }

    /// From now on KMS takes the chains of `connector` again (it refused them by
    /// [`Self::refuse_chains`], [`Self::refuse_prepared_chains`] or
    /// [`Self::refuse_chains_in`]).
    #[cfg_attr(
        not(feature = "gpu-tests"),
        expect(dead_code, reason = "the TTY's GPU tests of output management ask it")
    )]
    pub(crate) fn accept_chains(&mut self, connector: u32) {
        let mut heads = self.heads.borrow_mut();
        heads.refused.retain(|&(refused, _)| refused != connector);
        heads.refused_prepared.remove(&connector);
        heads
            .refused_modes
            .retain(|&(refused, _)| refused != connector);
    }

    /// From now on a chain of `connector` made of a prepared buffer does not take it (as
    /// Smithay would not after an update changed its `test_format`): it is refused.
    pub(crate) fn refuse_prepared_chains(&mut self, connector: u32) {
        self.heads.borrow_mut().refused_prepared.insert(connector);
    }

    /// From now on KMS refuses every chain of `connector` in `mode`, whatever its buffers
    /// (made of a prepared buffer or not; the other modes are taken).
    #[cfg_attr(
        not(feature = "gpu-tests"),
        expect(dead_code, reason = "the TTY's GPU tests of output changes ask it")
    )]
    pub(crate) fn refuse_chains_in(&mut self, connector: u32, mode: ModeFacts) {
        self.heads
            .borrow_mut()
            .refused_modes
            .push((connector, mode));
    }

    /// The VRR_ENABLED each CRTC was written in the last configuration's TEST
    /// ([`Self::test_configuration`]), by CRTC as the plan wrote them.
    #[cfg_attr(
        not(feature = "gpu-tests"),
        expect(dead_code, reason = "the TTY's GPU tests of output changes ask it")
    )]
    pub(crate) fn tested_vrr(&self) -> &[(u32, bool)] {
        &self.tested_vrr
    }

    /// From now on the device cannot make the framebuffer of a buffer prepared for
    /// `connector` (`DRM_IOCTL_MODE_ADDFB2` fails): its preparation fails.
    pub(crate) fn refuse_framebuffers(&mut self, connector: u32) {
        self.refused_framebuffers.insert(connector);
    }

    /// From now on the device cannot make the framebuffer of a prepared buffer of
    /// `modifier` (`DRM_IOCTL_MODE_ADDFB2` refuses the layout): its preparation fails.
    pub(crate) fn refuse_framebuffers_of(&mut self, modifier: Modifier) {
        self.refused_framebuffer_modifiers.push(modifier);
    }

    /// Every primary plane takes `formats` from now on (its IN_FORMATS).
    pub(crate) fn set_primary_formats(&mut self, formats: FormatSet) {
        self.primary_formats = formats;
    }

    /// The prepared first buffers not let go yet.
    pub(crate) fn live_preparations(&self) -> usize {
        self.preparations.borrow().live.len()
    }

    /// By CRTC: the format of the prepared buffer the living chain there started with.
    pub(crate) fn first_buffers(&self) -> BTreeMap<u32, Format> {
        self.heads.borrow().first_buffers.clone()
    }

    /// The next `n` readings of a head ([`KmsSession::head_state`]) show its CRTC without a
    /// mode (0x0), as a CRTC the kernel has not brought back from a suspend yet.
    pub(crate) fn show_no_mode(&mut self, n: u32) {
        self.no_mode_readings.set(n);
    }

    /// What the living chains drive, by CRTC.
    pub(crate) fn driven(&self) -> BTreeMap<u32, FakeDriven> {
        self.heads.borrow().driven.clone()
    }

    /// The KMS of the color commits, shared with the test: what they left on DP-2, the
    /// blobs, and the refusals to come.
    pub(crate) fn color_kms(&self) -> Rc<RefCell<FakeColorKms>> {
        Rc::clone(&self.color_kms)
    }

    /// The next `n` calls of `activate` or `reset` fail as KMS fails when the seat has not
    /// made this process the DRM master again yet: the color commit is refused (`EACCES`),
    /// before any is made.
    pub(crate) fn fail_next_activations(&mut self, n: u32) {
        self.failing_activations = n;
    }

    /// Whether the device can be used: the last `activate` or `reset` since the last pause
    /// turned it on, whether or not its color write succeeded (or it was never paused).
    pub(crate) fn is_active(&self) -> bool {
        self.device.is_active()
    }

    /// The device is turned on, with every output off if `outputs_off`, then each of
    /// `colors` written to its connector (one without a writer is skipped), unless the
    /// activation is told to fail.
    fn turn_on(
        &mut self,
        outputs_off: bool,
        colors: &[(u32, ConnectorColorState)],
    ) -> Result<(), TtyError> {
        if self.failing_activations > 0 {
            self.failing_activations -= 1;
            return Err(TtyError::Color(ColorApplyError::NotMaster));
        }
        self.revoke_leases();
        self.device.set_active(true);
        if outputs_off {
            self.device.turn_outputs_off();
            self.leases.outputs_off();
        }
        for (connector, color) in colors {
            self.show_vrr_to_color_writes(*connector);
            let Some((_, writer)) = self.writers.get_mut(connector) else {
                continue;
            };
            writer
                .write(&mut *self.color_kms.borrow_mut(), color)
                .map_err(|source| TtyError::HeadColor {
                    connector: *connector,
                    source,
                })?;
        }
        self.master = true;
        Ok(())
    }

    /// The shared [`FakeColorKms`] shows the VRR_ENABLED that the scanout fakes' commits left
    /// on `connector`'s CRTC (if one wrote it), so that its color write reads it back.
    fn show_vrr_to_color_writes(&mut self, connector: u32) {
        let Some(&(crtc, _)) = self.writers.get(&connector) else {
            return;
        };
        if let Some(on) = self.device.vrr_enabled(crtc) {
            self.color_kms
                .borrow_mut()
                .set_value(crtc, dp2::VRR_ENABLED, u64::from(on));
        }
    }

    /// `connector`'s color is written with the properties of `crtc` from now on, as
    /// `KmsDevice` makes a connector's writer with its surface.
    fn write_color_on(&mut self, connector: u32, crtc: u32) {
        if self
            .writers
            .get(&connector)
            .is_some_and(|(on, _)| *on == crtc)
        {
            return;
        }
        if let Some((_, mut old)) = self.writers.remove(&connector) {
            old.release(&mut *self.color_kms.borrow_mut());
        }
        let writer = ColorWriter::new(color_properties(connector, crtc), &self.census);
        self.writers.insert(connector, (crtc, writer));
    }
}

impl KmsSession for FakeKms {
    fn pause(&mut self) {
        self.journal.record(TtyEntry::KmsPause);
        self.paused = true;
        self.master = false;
        self.device.set_active(false);
        self.color_kms.borrow_mut().set_paused(true);
        self.let_ramps_back();
    }

    fn activate(&mut self, colors: &[(u32, ConnectorColorState)]) -> Result<(), TtyError> {
        self.journal.record(TtyEntry::KmsActivate);
        self.paused = false;
        self.color_kms.borrow_mut().set_paused(false);
        let was_active = self.device.is_active();
        self.turn_on(!was_active, colors)
    }

    /// Refused (`DeviceInactive`) while the seat has the session paused, as `KmsDevice`
    /// refuses it.
    fn reset(&mut self, colors: &[(u32, ConnectorColorState)]) -> Result<(), TtyError> {
        self.journal.record(TtyEntry::KmsReset);
        if self.paused {
            return Err(DrmError::DeviceInactive.into());
        }
        self.turn_on(true, colors)
    }

    /// The mode a living chain drives on `crtc` while a commit lit it (none for a reading
    /// [`show_no_mode`](Self::show_no_mode) blanks), and the link-status of `connector` on the
    /// shared [`FakeColorKms`].
    fn head_state(&self, connector: u32, crtc: u32) -> Result<HeadState, TtyError> {
        let blanked = self.no_mode_readings.get();
        self.no_mode_readings.set(blanked.saturating_sub(1));
        let mode = self
            .heads
            .borrow()
            .driven
            .get(&crtc)
            .filter(|_| blanked == 0 && self.device.crtc_lit(crtc))
            .map(|driven| {
                let size = driven.drive.mode.size;
                let side = |v: i32| u16::try_from(v).expect("a mode side");
                (side(size.w()), side(size.h()))
            });
        let link_good = match self.writers.get(&connector) {
            Some((_, writer)) => writer
                .link_good(&*self.color_kms.borrow())
                .map_err(TtyError::Query)?,
            None => None,
        };
        Ok(HeadState { link_good, mode })
    }
}

/// The configuration TEST of `device_test` on the fake: its snapshot, and
/// [`FakeKms::test_configuration`].
impl DeviceTestKms for FakeKms {
    fn can_test(&self) -> Result<(), Unavailable> {
        if self.paused || !self.device.is_active() {
            return Err(Unavailable::Inactive);
        }
        if !self.master {
            return Err(Unavailable::NotMaster);
        }
        Ok(())
    }

    fn snapshot(&self) -> std::io::Result<DeviceSnapshot> {
        Ok(self.leases.out.left_of(FakeKms::snapshot(self)))
    }

    fn test_only(&mut self, plan: &AtomicPlan) -> Result<(), Errno> {
        self.test_configuration(plan)
    }
}

impl ConnectorColors for FakeKms {
    /// [`ColorApplyError::Inactive`] while paused or not activated, as `KmsDevice`.
    fn apply_to(
        &mut self,
        connector: u32,
        state: &ConnectorColorState,
    ) -> Result<ReadBack, ColorApplyError> {
        self.journal.record(TtyEntry::ColorApply(*state));
        if self.paused || !self.device.is_active() {
            return Err(ColorApplyError::Inactive);
        }
        self.show_vrr_to_color_writes(connector);
        let Some((_, writer)) = self.writers.get_mut(&connector) else {
            return Err(ColorApplyError::Refused(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "the connector is not driven",
            )));
        };
        writer.write(&mut *self.color_kms.borrow_mut(), state)
    }

    fn written_on(&self, connector: u32) -> &ConnectorColorState {
        self.writers
            .get(&connector)
            .map_or(&ConnectorColorState::SDR, |(_, writer)| writer.written())
    }

    fn colored(&self) -> Vec<u32> {
        self.writers.keys().copied().collect()
    }
}

/// The gamma ramps, through the same writers; each commit asked for is in the journal.
impl ConnectorRamps for FakeKms {
    fn ramp_steps(&self, connector: u32) -> Option<u32> {
        let (_, writer) = self.writers.get(&connector)?;
        writer.ramp_steps()
    }

    fn want_ramp(&mut self, connector: u32, ramp: Option<GammaRamp>) {
        if let Some((_, writer)) = self.writers.get_mut(&connector) {
            writer.want_ramp(ramp);
        }
    }

    fn ramp_due(&self, connector: u32) -> bool {
        self.writers
            .get(&connector)
            .is_some_and(|(_, writer)| writer.ramp_due())
    }

    fn ramp_crtc(&self, connector: u32) -> Option<u32> {
        let (crtc, writer) = self.writers.get(&connector)?;
        writer.has_ramp().then_some(*crtc)
    }

    /// [`RampError::NotNow`] while paused or not activated, as `KmsDevice`.
    fn write_ramp(&mut self, connector: u32, commit: RampCommit) -> Result<(), RampError> {
        self.journal.record(TtyEntry::Ramp { connector, commit });
        if self.paused || !self.device.is_active() {
            return Err(RampError::paused());
        }
        match self.writers.get_mut(&connector) {
            Some((_, writer)) => writer.write_ramp(&mut *self.color_kms.borrow_mut(), commit),
            None => Ok(()),
        }
    }

    fn take_ramp_refusal(&mut self, connector: u32) -> bool {
        self.writers
            .get_mut(&connector)
            .is_some_and(|(_, writer)| writer.take_ramp_refusal())
    }

    fn withdraw_ramp(&mut self, connector: u32) -> Result<(), RampError> {
        if self.paused || !self.device.is_active() {
            return Err(RampError::paused());
        }
        let Some((_, writer)) = self.writers.get_mut(&connector) else {
            return Ok(());
        };
        let mut kms = self.color_kms.borrow_mut();
        let commits = kms.commits().len();
        let withdrawn = writer.withdraw_ramp(&mut *kms);
        if kms.commits().len() > commits {
            self.journal.record(TtyEntry::RampWithdrawn { connector });
        }
        withdrawn
    }

    fn let_ramps_back(&mut self) {
        for (_, writer) in self.writers.values_mut() {
            writer.let_ramp_back();
        }
    }
}

/// DP-2's color.
impl ConnectorColor for FakeKms {
    fn apply(&mut self, state: &ConnectorColorState) -> Result<ReadBack, ColorApplyError> {
        self.apply_to(dp2::CONNECTOR, state)
    }

    fn written(&self) -> &ConnectorColorState {
        self.written_on(dp2::CONNECTOR)
    }

    fn has_ramp(&self) -> bool {
        self.ramp_crtc(dp2::CONNECTOR).is_some()
    }
}

impl Drop for FakeKms {
    fn drop(&mut self) {
        for (_, writer) in self.writers.values_mut() {
            writer.leave_to_fd_close();
        }
    }
}

impl HeadKms for FakeKms {
    type Chain = FakeCrtc;

    /// Records the call, then refuses as the type's documentation says: a lost session as
    /// `Inactive`, the rest as KMS refusals.
    fn create_chain(&mut self, connector: u32, drive: &Drive) -> Result<FakeCrtc, ScanoutError> {
        self.make_chain(connector, drive, None)
    }

    fn leased_crtcs(&self) -> BTreeSet<u32> {
        self.leases.out.crtcs()
    }

    fn drop_ramp(&mut self, connector: u32) {
        ConnectorRamps::drop_ramp(self, connector);
    }
}

impl FakeKms {
    /// A chain of `connector` as [`HeadKms::create_chain`] makes it, of the buffers
    /// `drive.modifiers` asks for, or starting with a buffer prepared in `first`'s format.
    fn make_chain(
        &mut self,
        connector: u32,
        drive: &Drive,
        first: Option<Format>,
    ) -> Result<FakeCrtc, ScanoutError> {
        let implicit = match first {
            Some(format) => format.modifier == Modifier::Invalid,
            None => drive.modifiers == ScanoutModifiers::Implicit,
        };
        self.journal.record(TtyEntry::CreateChain {
            connector,
            crtc: drive.crtc,
            implicit,
        });
        if !self.device.is_active() {
            return Err(ScanoutError::Inactive);
        }
        let mut heads = self.heads.borrow_mut();
        let refusal = |why: &str| Err(ScanoutError::Kms(why.to_owned().into()));
        let Some(facts) = heads.connectors.iter().find(|c| c.id == connector) else {
            return refusal("no such connector");
        };
        if !facts.connected {
            return refusal("the connector is not connected");
        }
        if !facts.possible_crtcs.contains(&drive.crtc) {
            return refusal("the CRTC cannot drive the connector");
        }
        if !facts.modes.iter().any(|m| is_mode(m, drive)) {
            return refusal("the connector has no such mode");
        }
        if self.leases.out.crtcs().contains(&drive.crtc) {
            return refusal("a client leased the CRTC");
        }
        if heads.driven.contains_key(&drive.crtc) {
            return refusal("another surface holds the CRTC's primary plane");
        }
        if first.is_none() && heads.refused.contains(&(connector, drive.modifiers)) {
            return refusal("injected: the TEST_ONLY commit of the first buffer failed");
        }
        if first.is_some() && heads.refused_prepared.contains(&connector) {
            return refusal("injected: Smithay did not take the prepared first buffer");
        }
        let refused_in_mode = heads
            .refused_modes
            .iter()
            .any(|(refused, mode)| *refused == connector && is_mode(mode, drive));
        if refused_in_mode {
            return refusal("injected: KMS refused the chain in its mode");
        }
        if let Some(format) = first {
            heads.first_buffers.insert(drive.crtc, format);
        }
        heads.driven.insert(
            drive.crtc,
            FakeDriven {
                connector,
                drive: *drive,
            },
        );
        drop(heads);
        self.write_color_on(connector, drive.crtc);
        Ok(FakeCrtc {
            crtc: drive.crtc,
            heads: Rc::clone(&self.heads),
            device: self.device.clone(),
            journal: self.journal.clone(),
        })
    }
}

/// A configuration on the fake: a prepared buffer is a framebuffer id of the format the
/// primary plane takes (the first of the modifiers asked that it takes, as the memfd
/// allocator labels a buffer), refused as `create_chain` refuses a head, and its framebuffer
/// for a connector the test names ([`FakeKms::refuse_framebuffers`]); the TEST is
/// `device_test::run` on [`FakeKms::test_configuration`].
impl ConfigurationKms for FakeKms {
    type Prepared = FakePrepared;

    fn render_formats(&self) -> FormatSet {
        self.render_formats.clone()
    }

    fn prepare_head(
        &mut self,
        connector: u32,
        drive: &Drive,
        format: &ScanoutFormat,
        color: &ConnectorColorState,
    ) -> Result<(FakePrepared, PreparedIds), PrepareError> {
        let index = CRTCS
            .iter()
            .position(|&crtc| crtc == drive.crtc)
            .ok_or_else(|| PrepareError::Kms("no such CRTC".into()))?;
        let heads = self.heads.borrow();
        let facts = heads
            .connectors
            .iter()
            .find(|c| c.id == connector)
            .ok_or_else(|| PrepareError::Kms("no such connector".into()))?;
        let Some(mode) = facts.modes.iter().copied().find(|m| is_mode(m, drive)) else {
            return Err(PrepareError::Kms("the connector has no such mode".into()));
        };
        drop(heads);
        let on_primary = format
            .on_primary(&self.primary_formats)
            .ok_or(PrepareError::NoPrimaryFormat { crtc: drive.crtc })?;
        let format = Format {
            code: on_primary.fourcc(),
            modifier: on_primary.modifiers()[0],
        };
        if self.refused_framebuffers.contains(&connector)
            || self
                .refused_framebuffer_modifiers
                .contains(&format.modifier)
        {
            return Err(PrepareError::Kms(
                "making the prepared buffer's framebuffer (ADDFB2): EINVAL".into(),
            ));
        }
        let mut preparations = self.preparations.borrow_mut();
        preparations.made += 1;
        let fb = FIRST_PREPARED_FB + preparations.made;
        preparations.live.insert(fb, format);
        drop(preparations);
        let ids = PreparedIds {
            primary: PRIMARY_PLANES[index],
            fb,
            format,
            mode_blob: self.mode_blob(mode),
            metadata_blob: color.hdr_metadata.map(|_| BlobId(FIRST_METADATA_BLOB + fb)),
        };
        let prepared = FakePrepared {
            fb,
            format,
            preparations: Rc::clone(&self.preparations),
        };
        Ok((prepared, ids))
    }

    fn test_end_state(&mut self, end: &EndState) -> Result<(), TestError> {
        device_test::run(self, end)
    }

    fn create_prepared_chain(
        &mut self,
        connector: u32,
        drive: &Drive,
        prepared: FakePrepared,
    ) -> Result<FakeCrtc, ScanoutError> {
        self.make_chain(connector, drive, Some(prepared.format))
    }
}

/// The first metadata blob id of the fake's prepared heads, beyond any framebuffer id.
const FIRST_METADATA_BLOB: u32 = 20_000;

/// The first framebuffer id of the fake's prepared buffers (after the snapshot's).
const FIRST_PREPARED_FB: u32 = 7000;

/// The scanout formats of this desk's A770 (P1 of M4): XR24 and XR30 with its tiled,
/// compressed and clear-color modifiers, linear and implicit, as the renderer draws them and
/// the primary planes take them.
pub(crate) fn a770_scanout_formats() -> FormatSet {
    let modifiers = [
        I915_4_TILED_DG2_RC_CCS_CC,
        I915_4_TILED_DG2_RC_CCS,
        I915_4_TILED,
        Modifier::Linear,
        Modifier::Invalid,
    ];
    [Fourcc::Xrgb8888, Fourcc::Xrgb2101010]
        .into_iter()
        .flat_map(|code| modifiers.map(|modifier| Format { code, modifier }))
        .collect()
}

/// The first id of [`FakeKms::mode_blob`]'s blobs.
const FIRST_MODE_BLOB: u32 = 9000;

/// This desk's A770's property ids (drm_info) that [`dp2`] does not name.
mod prop {
    pub(super) const SRC_X: u32 = 10;
    pub(super) const FB_ID: u32 = 18;
    pub(super) const CRTC_ID: u32 = 21;
    pub(super) const ACTIVE: u32 = 23;
    pub(super) const MODE_ID: u32 = 24;
    pub(super) const VRR_CAPABLE: u32 = 529;
    pub(super) const ROTATION: u32 = 38;
    pub(super) const ALPHA: u32 = 61;
    pub(super) const PIXEL_BLEND_MODE: u32 = 62;
}

/// A plane of `kind` that can drive only `crtc`, scanning out `fb` there (0: off).
fn plane(kind: PlaneKind, crtc: u32, fb: u32) -> PlaneState {
    let on = if fb == 0 { 0 } else { crtc };
    let mut properties = ObjectProperties::new()
        .with("FB_ID", prop::FB_ID, u64::from(fb))
        .with("CRTC_ID", prop::CRTC_ID, u64::from(on));
    let sizes = [
        "SRC_X", "SRC_Y", "SRC_W", "SRC_H", "CRTC_X", "CRTC_Y", "CRTC_W", "CRTC_H",
    ];
    for (id, name) in (prop::SRC_X..).zip(sizes) {
        properties = properties.with(name, id, 0);
    }
    if kind == PlaneKind::Primary {
        properties = properties
            .with_entries(
                "rotation",
                prop::ROTATION,
                1,
                &[("rotate-0", 0), ("rotate-180", 2)],
            )
            .with("alpha", prop::ALPHA, 0xffff)
            .with_entries(
                "pixel blend mode",
                prop::PIXEL_BLEND_MODE,
                0,
                &[("None", 2), ("Pre-multiplied", 0), ("Coverage", 1)],
            );
    }
    PlaneState {
        kind,
        possible_crtcs: vec![crtc],
        properties,
    }
}

/// Whether `a` and `b` are the same mode (size and refresh).
fn same_mode(a: &ModeFacts, b: &ModeFacts) -> bool {
    (a.width, a.height, a.refresh_mhz) == (b.width, b.height, b.refresh_mhz)
}

/// Whether `mode` is the mode `drive` asks for (its size and refresh).
fn is_mode(mode: &ModeFacts, drive: &Drive) -> bool {
    let size = drive.mode.size;
    i32::from(mode.width) == size.w()
        && i32::from(mode.height) == size.h()
        && mode.refresh_mhz == drive.mode.refresh_mhz
}

/// The CRTC of a chain of [`FakeKms`], held while the chain lives. Dropped, it lets the CRTC
/// go and, while the device is active, turns it off (`TtyEntry::CrtcOff`, and the shared
/// device state's CRTC), as Smithay's surface does.
#[derive(Debug)]
pub(crate) struct FakeCrtc {
    crtc: u32,
    heads: Rc<RefCell<FakeHeads>>,
    device: DeviceState,
    journal: TtyJournal,
}

impl FakeCrtc {
    /// The CRTC held.
    pub(crate) fn crtc(&self) -> u32 {
        self.crtc
    }
}

impl Drop for FakeCrtc {
    fn drop(&mut self) {
        let mut heads = self.heads.borrow_mut();
        heads.driven.remove(&self.crtc);
        heads.first_buffers.remove(&self.crtc);
        drop(heads);
        if self.device.is_active() {
            self.journal.record(TtyEntry::CrtcOff(self.crtc));
            self.device.turn_crtc_off(self.crtc);
        }
    }
}

/// The four CRTCs of the A770 on this machine, in resource order.
pub(crate) const CRTCS: [u32; 4] = [dp2::CRTC, 269, 387, 505];

/// The primary plane of each of [`CRTCS`] (drm_info).
pub(crate) const PRIMARY_PLANES: [u32; 4] = [35, 153, 271, 389];

/// The cursor plane of each of [`CRTCS`] (drm_info).
pub(crate) const CURSOR_PLANES: [u32; 4] = [145, 263, 381, 499];

/// DP-2 on this machine (drm_info, 2026-09-30): 4K at 60 Hz (preferred), 144 Hz and 30 Hz, on
/// the first CRTC.
pub(crate) fn dp2_connector() -> ConnectorFacts {
    ConnectorFacts {
        id: dp2::CONNECTOR,
        name: "DP-2".into(),
        connected: true,
        modes: vec![
            mode_facts(3840, 2160, 60_000, true),
            mode_facts(3840, 2160, 143_998, false),
            mode_facts(3840, 2160, 30_000, false),
        ],
        possible_crtcs: CRTCS.to_vec(),
        current_crtc: Some(dp2::CRTC),
        size_mm: (600, 340),
        non_desktop: false,
    }
}

/// HDMI-A-2 on this machine (the AV amplifier): 1080p at 60 Hz, on the second CRTC.
pub(crate) fn hdmi_a2_connector() -> ConnectorFacts {
    ConnectorFacts {
        id: 548,
        name: "HDMI-A-2".into(),
        connected: true,
        modes: vec![
            mode_facts(1920, 1080, 60_000, true),
            mode_facts(1280, 720, 60_000, false),
        ],
        possible_crtcs: CRTCS.to_vec(),
        current_crtc: Some(CRTCS[1]),
        size_mm: (1600, 900),
        non_desktop: false,
    }
}

/// DP-4 on this machine: 1080p at 60 Hz, on the third CRTC.
pub(crate) fn dp4_connector() -> ConnectorFacts {
    ConnectorFacts {
        id: 535,
        name: "DP-4".into(),
        connected: true,
        modes: vec![
            mode_facts(1920, 1080, 60_000, true),
            mode_facts(1920, 1080, 75_000, false),
        ],
        possible_crtcs: CRTCS.to_vec(),
        current_crtc: Some(CRTCS[2]),
        size_mm: (530, 300),
        non_desktop: false,
    }
}

/// A mode of `width`x`height` at `refresh_mhz`.
pub(crate) fn mode_facts(width: u16, height: u16, refresh_mhz: u32, preferred: bool) -> ModeFacts {
    ModeFacts {
        width,
        height,
        refresh_mhz,
        preferred,
    }
}

/// A seat that is asked to switch virtual terminals.
pub(crate) struct FakeVt {
    journal: TtyJournal,
    /// The next this many switches fail.
    failing_switches: u32,
}

impl FakeVt {
    /// A seat recording its calls in `journal`.
    pub(crate) fn new(journal: TtyJournal) -> Self {
        Self {
            journal,
            failing_switches: 0,
        }
    }

    /// The next `n` switches fail as libseat fails when logind refuses them.
    pub(crate) fn fail_next_switches(&mut self, n: u32) {
        self.failing_switches = n;
    }
}

impl VtSwitch for FakeVt {
    fn switch_vt(&mut self, vt: u32) -> Result<(), TtyError> {
        self.journal.record(TtyEntry::SwitchVt(vt));
        if self.failing_switches > 0 {
            self.failing_switches -= 1;
            return Err(TtyError::SwitchVt {
                vt,
                source: SeatError::FailedToChangeVt(Errno::ACCESS),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::census::Census;

    use super::*;
    use crate::assert_census_eq;
    use crate::backend::tty::color::writer::{CommitMode, PROPERTY_BLOB};
    use crate::backend::tty::color::{
        Colorspace, ConnectorColorState, HdrStaticMetadata, ReadBack,
    };
    use crate::testkit::fake_color_kms::dp2;

    const SDR: ConnectorColorState = ConnectorColorState::SDR;

    /// HDR on DP-2 with its EDID's luminance.
    fn hdr() -> ConnectorColorState {
        ConnectorColorState {
            colorspace: Colorspace::Bt2020Rgb,
            hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(1107.1, 972.2, 0.1064)),
            max_bpc: 10,
        }
    }

    /// `state` for DP-2, as an activation writes it.
    fn on_dp2(state: ConnectorColorState) -> [(u32, ConnectorColorState); 1] {
        [(dp2::CONNECTOR, state)]
    }

    fn fake(journal: &TtyJournal) -> FakeKms {
        FakeKms::new(journal.clone(), DeviceState::new(), &Census::default())
    }

    /// DP-2's color as the fake KMS reports it: Colorspace, the metadata of the blob
    /// HDR_OUTPUT_METADATA names, and max bpc.
    fn shown(kms: &FakeKms) -> (Option<u64>, Option<HdrStaticMetadata>, Option<u64>) {
        let color = kms.color_kms();
        let color = color.borrow();
        let metadata = color
            .value(dp2::CONNECTOR, dp2::HDR_OUTPUT_METADATA)
            .filter(|&blob| blob != 0)
            .map(|blob| {
                let bytes = color
                    .blob(crate::backend::tty::color::request::BlobId(
                        u32::try_from(blob).unwrap(),
                    ))
                    .expect("the blob the connector holds");
                HdrStaticMetadata::from_blob(bytes).expect("a metadata blob")
            });
        (
            color.value(dp2::CONNECTOR, dp2::COLORSPACE),
            metadata,
            color.value(dp2::CONNECTOR, dp2::MAX_BPC),
        )
    }

    #[test]
    fn an_activation_writes_the_color_state_given() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.pause();

        kms.activate(&on_dp2(hdr())).unwrap();

        assert_eq!(
            shown(&kms),
            (Some(dp2::BT2020_RGB), hdr().hdr_metadata, Some(10))
        );
        assert_eq!(*kms.written(), hdr());
        let color = kms.color_kms();
        assert_eq!(color.borrow().value(dp2::CRTC, dp2::DEGAMMA_LUT), Some(0));
        kms.pause();
        kms.activate(&on_dp2(SDR)).unwrap();
        assert_eq!(shown(&kms), (Some(0), None, Some(8)));
        assert!(color.borrow().owned_blobs().is_empty());
    }

    /// A reset retrying an activation writes the state given as well.
    #[test]
    fn a_reset_writes_the_color_state_given() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.pause();
        kms.fail_next_activations(1);
        kms.activate(&on_dp2(hdr())).unwrap_err();

        kms.reset(&on_dp2(hdr())).unwrap();

        assert_eq!(
            shown(&kms),
            (Some(dp2::BT2020_RGB), hdr().hdr_metadata, Some(10))
        );
    }

    #[test]
    fn a_color_state_is_applied_through_the_writer() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);

        let read_back = kms.apply(&hdr()).unwrap();

        assert_eq!(
            read_back,
            ReadBack {
                state: hdr(),
                vrr_enabled: None,
                link_good: Some(true),
            }
        );
        assert_eq!(*kms.written(), hdr());
        assert_eq!(journal.take(), [TtyEntry::ColorApply(hdr())]);
        let commits = kms.color_kms().borrow().commits().len();
        assert_eq!(commits, 2, "a test, then the commit");
    }

    /// logind takes the DRM master before it tells kokeWM about the pause (S3): KMS refuses
    /// the color commits with EACCES.
    #[test]
    fn a_color_commit_refused_with_eacces_is_not_master() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let color = kms.color_kms();

        color
            .borrow_mut()
            .refuse_next(CommitMode::Test, Errno::ACCESS);
        let refused = kms.apply(&hdr()).unwrap_err();
        assert!(matches!(refused, ColorApplyError::NotMaster), "{refused:?}");
        assert_eq!(*kms.written(), SDR);

        kms.pause();
        color
            .borrow_mut()
            .refuse_next(CommitMode::Blocking, Errno::ACCESS);
        let refused = kms.activate(&on_dp2(hdr())).unwrap_err();
        assert!(
            matches!(
                refused,
                TtyError::HeadColor {
                    connector: dp2::CONNECTOR,
                    source: ColorApplyError::NotMaster
                }
            ),
            "{refused:?}"
        );
        assert!(
            kms.is_active(),
            "the device is on before its color is written, as KmsDevice's"
        );
        assert!(color.borrow().owned_blobs().is_empty());
    }

    /// `KmsDevice::activate` turns Smithay's device on (which marks it active) before it
    /// writes the color: after a color write that fails there, the color can be written
    /// again, as the rollback to SDR does.
    #[test]
    fn a_color_write_that_fails_at_activation_leaves_the_device_on() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let color = kms.color_kms();
        kms.pause();
        color
            .borrow_mut()
            .refuse_next(CommitMode::Blocking, Errno::INVAL);

        let refused = kms.activate(&on_dp2(hdr())).unwrap_err();

        assert!(
            matches!(
                refused,
                TtyError::HeadColor {
                    source: ColorApplyError::Refused(_),
                    ..
                }
            ),
            "{refused:?}"
        );
        assert!(kms.is_active());
        kms.apply(&SDR).unwrap();
        assert_eq!(shown(&kms), (Some(0), None, Some(8)));
    }

    #[test]
    fn a_paused_device_applies_nothing() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.pause();

        let refused = kms.apply(&hdr()).unwrap_err();

        assert!(matches!(refused, ColorApplyError::Inactive), "{refused:?}");
        assert!(kms.color_kms().borrow().commits().is_empty());
        assert_eq!(*kms.written(), SDR);
    }

    /// A ramp for DP-2's CRTC, and its GAMMA_LUT as the fake KMS holds it.
    fn ramp() -> GammaRamp {
        GammaRamp::from_table(&vec![9; 3 * dp2::GAMMA_LUT_SIZE as usize]).expect("a ramp")
    }

    fn has_ramp(kms: &FakeKms) -> bool {
        let blob = kms.color_kms().borrow().value(dp2::CRTC, dp2::GAMMA_LUT);
        blob.is_some_and(|blob| blob != 0)
    }

    /// ADR-046 decision 7, as `KmsDevice`: withdrawn before the VT is given away, the ramp is
    /// kept off by nothing once the device was paused: the activation's color write, or that
    /// of the reset that retries it, puts it back.
    #[test]
    fn an_activation_and_a_reset_bring_the_withdrawn_ramp_back() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.want_ramp(dp2::CONNECTOR, Some(ramp()));
        kms.write_ramp(dp2::CONNECTOR, RampCommit::Flip).unwrap();
        assert!(has_ramp(&kms));

        kms.withdraw_ramp(dp2::CONNECTOR).unwrap();
        kms.apply(&SDR).unwrap();
        assert!(!has_ramp(&kms), "no color write brings it back here");
        kms.pause();
        kms.activate(&on_dp2(SDR)).unwrap();
        assert!(has_ramp(&kms));

        kms.withdraw_ramp(dp2::CONNECTOR).unwrap();
        kms.pause();
        kms.fail_next_activations(1);
        kms.activate(&on_dp2(SDR)).unwrap_err();
        assert!(!has_ramp(&kms));
        kms.reset(&on_dp2(SDR)).unwrap();
        assert!(has_ramp(&kms));
    }

    /// A paused device's fd is not used for a ramp either; the ramp stays due.
    #[test]
    fn a_paused_device_writes_no_ramp() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.pause();
        kms.want_ramp(dp2::CONNECTOR, Some(ramp()));

        for commit in [RampCommit::Flip, RampCommit::AtOnce] {
            let refused = kms.write_ramp(dp2::CONNECTOR, commit).unwrap_err();
            assert!(matches!(refused, RampError::NotNow(_)), "{refused:?}");
        }
        assert!(kms.withdraw_ramp(dp2::CONNECTOR).is_err());

        assert!(ConnectorRamps::ramp_due(&kms, dp2::CONNECTOR));
        assert!(!kms.take_ramp_refusal(dp2::CONNECTOR));
        assert!(kms.color_kms().borrow().calls_while_paused().is_empty());
    }

    /// Decision 8: the CRTC a head leaves is another head's next, without the ramp; and a
    /// connector that is not driven takes none.
    #[test]
    fn a_dropped_ramp_leaves_the_identity_on_the_crtc() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.want_ramp(dp2::CONNECTOR, Some(ramp()));
        kms.write_ramp(dp2::CONNECTOR, RampCommit::Flip).unwrap();

        ConnectorRamps::drop_ramp(&mut kms, dp2::CONNECTOR);

        assert!(!has_ramp(&kms));
        assert!(!ConnectorRamps::ramp_due(&kms, dp2::CONNECTOR));
        let undriven = dp4_connector().id;
        kms.want_ramp(undriven, Some(ramp()));
        assert_eq!(kms.ramp_steps(undriven), None);
        assert!(!ConnectorRamps::ramp_due(&kms, undriven));

        // One that KMS did not let go of when its client went (Codex G1).
        kms.want_ramp(dp2::CONNECTOR, Some(ramp()));
        kms.write_ramp(dp2::CONNECTOR, RampCommit::Flip).unwrap();
        kms.want_ramp(dp2::CONNECTOR, None);
        let color = kms.color_kms();
        color.borrow_mut().needs_modeset(dp2::GAMMA_LUT, true);
        (kms.write_ramp(dp2::CONNECTOR, RampCommit::Flip)).unwrap_err();
        color.borrow_mut().needs_modeset(dp2::GAMMA_LUT, false);
        ConnectorRamps::drop_ramp(&mut kms, dp2::CONNECTOR);
        assert!(!has_ramp(&kms));
    }

    /// The device lets its blob go when dropped, whether the guard restored the connector or
    /// could not, without an ioctl on its paused fd (B3-05, Z16): the blob is left to the
    /// fd's close, and the census returns to its baseline.
    #[test]
    fn a_device_dropped_while_showing_hdr_leaves_its_blob_to_the_fd_close() {
        let census = Census::default();
        let base = census.snapshot();
        let mut kms = FakeKms::new(TtyJournal::new(), DeviceState::new(), &census);
        let color = kms.color_kms();
        kms.apply(&hdr()).unwrap();
        kms.pause();
        assert_eq!(census.snapshot().count(PROPERTY_BLOB), 1);

        drop(kms);

        assert!(color.borrow().calls_while_paused().is_empty());
        assert_eq!(color.borrow().owned_blobs().len(), 1);
        assert_census_eq!(base, census.snapshot());
    }

    /// The scanout fake reads the same state, as Smithay's surfaces share the device's: a
    /// pause makes the device inactive and leaves the CRTC as it was; an activation of the
    /// inactive device and a reset turn every output off (`DrmDevice::activate(true)`,
    /// `DrmDevice::reset_state`), an activation of an active device does not
    /// (`device/mod.rs:437`), and one that fails before any commit changes nothing.
    #[test]
    fn the_shared_device_state_follows_pause_and_activation() {
        let device = DeviceState::new();
        let mut kms = FakeKms::new(TtyJournal::new(), device.clone(), &Census::default());
        device.light_crtc(dp2::CRTC);

        kms.pause();
        assert!(
            !device.is_active(),
            "a pause makes the device inactive for every holder"
        );
        assert!(device.crtc_lit(dp2::CRTC), "a pause commits nothing");
        kms.fail_next_activations(1);
        assert!(kms.activate(&on_dp2(SDR)).is_err());
        assert!(
            !device.is_active(),
            "a failed activation leaves it inactive"
        );
        assert!(device.crtc_lit(dp2::CRTC), "and commits nothing");
        kms.activate(&on_dp2(SDR)).unwrap();
        assert!(device.is_active());
        assert!(
            !device.crtc_lit(dp2::CRTC),
            "the activation turned the outputs off"
        );

        device.light_crtc(dp2::CRTC);
        kms.activate(&on_dp2(SDR)).unwrap();
        assert!(
            device.crtc_lit(dp2::CRTC),
            "the device was active: nothing is reset"
        );
        kms.reset(&on_dp2(SDR)).unwrap();
        assert!(
            !device.crtc_lit(dp2::CRTC),
            "a reset turns the outputs off always"
        );
    }

    #[test]
    fn kms_calls_are_recorded_in_order_and_activations_fail_when_told() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        assert!(kms.is_active(), "a device starts in use");

        kms.pause();
        assert!(!kms.is_active());
        kms.fail_next_activations(2);
        let refused = kms.activate(&on_dp2(SDR)).unwrap_err();
        assert!(
            matches!(refused, TtyError::Color(ColorApplyError::NotMaster)),
            "{refused:?}"
        );
        assert!(!kms.is_active(), "a failed activation leaves it unusable");
        assert!(kms.reset(&on_dp2(SDR)).is_err());
        kms.reset(&on_dp2(SDR)).unwrap();
        assert!(kms.is_active());
        kms.pause();
        kms.activate(&on_dp2(SDR)).unwrap();
        assert!(kms.is_active());

        assert_eq!(
            journal.take(),
            [
                TtyEntry::KmsPause,
                TtyEntry::KmsActivate,
                TtyEntry::KmsReset,
                TtyEntry::KmsReset,
                TtyEntry::KmsPause,
                TtyEntry::KmsActivate,
            ]
        );
    }

    /// As `KmsDevice` does: only the seat's activation may make a paused device usable.
    #[test]
    fn a_reset_while_the_seat_has_the_device_paused_is_refused() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);

        kms.pause();
        let refused = kms.reset(&on_dp2(SDR)).unwrap_err();
        assert!(
            matches!(refused, TtyError::Drm(DrmError::DeviceInactive)),
            "{refused:?}"
        );
        assert!(!kms.is_active(), "the refused reset leaves it paused");
        kms.fail_next_activations(1);
        assert!(kms.activate(&on_dp2(SDR)).is_err());
        kms.reset(&on_dp2(SDR)).unwrap();
        assert!(
            kms.is_active(),
            "after the seat's activation a reset retries it"
        );

        assert_eq!(
            journal.take(),
            [
                TtyEntry::KmsPause,
                TtyEntry::KmsReset,
                TtyEntry::KmsActivate,
                TtyEntry::KmsReset,
            ]
        );
    }

    fn drive(crtc: u32, mode: (i32, i32, u32), modifiers: ScanoutModifiers) -> Drive {
        Drive {
            crtc,
            mode: crate::output::configure::Mode {
                size: koke_geom::Size::new(mode.0, mode.1).unwrap(),
                refresh_mhz: mode.2,
            },
            modifiers,
        }
    }

    const UHD: (i32, i32, u32) = (3840, 2160, 60_000);

    /// As Smithay's surface holds its CRTC's primary plane: a second chain on the CRTC is
    /// refused until the first is dropped, which turns the CRTC off.
    #[test]
    fn a_chain_holds_its_crtc_until_it_is_dropped() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let on_first = drive(CRTCS[0], UHD, ScanoutModifiers::Explicit);

        let chain = kms.create_chain(dp2::CONNECTOR, &on_first).unwrap();
        let second = kms.create_chain(dp2::CONNECTOR, &on_first);
        assert_eq!(
            kms.driven(),
            BTreeMap::from([(
                CRTCS[0],
                FakeDriven {
                    connector: dp2::CONNECTOR,
                    drive: on_first
                }
            )])
        );
        drop(chain);
        let again = kms.create_chain(dp2::CONNECTOR, &on_first);

        assert!(matches!(second, Err(ScanoutError::Kms(_))), "{second:?}");
        assert!(again.is_ok(), "{again:?}");
        let created = TtyEntry::CreateChain {
            connector: dp2::CONNECTOR,
            crtc: CRTCS[0],
            implicit: false,
        };
        assert_eq!(
            journal.take(),
            [created, created, TtyEntry::CrtcOff(CRTCS[0]), created]
        );
    }

    /// M2 O6: a head reads back as KMS shows it: its CRTC's mode while a commit lit it
    /// (none while it is off, nor for the readings the test blanks), and its link as the
    /// connector's link-status says.
    #[test]
    fn a_head_reads_back_its_crtcs_mode_and_its_link() {
        let journal = TtyJournal::new();
        let device = DeviceState::new();
        let mut kms = FakeKms::new(journal, device.clone(), &Census::default());
        let _chain = kms
            .create_chain(
                dp2::CONNECTOR,
                &drive(CRTCS[0], UHD, ScanoutModifiers::Explicit),
            )
            .unwrap();
        let read = |kms: &FakeKms| kms.head_state(dp2::CONNECTOR, CRTCS[0]).unwrap();
        let link = |kms: &FakeKms, value| {
            kms.color_kms()
                .borrow_mut()
                .set_value(dp2::CONNECTOR, dp2::LINK_STATUS, value);
        };

        assert_eq!(
            read(&kms),
            HeadState {
                link_good: None,
                mode: None
            },
            "no commit lit the CRTC or wrote the link"
        );
        device.light_crtc(CRTCS[0]);
        link(&kms, 0);
        assert_eq!(
            read(&kms),
            HeadState {
                link_good: Some(true),
                mode: Some((3840, 2160))
            }
        );
        link(&kms, 1);
        kms.show_no_mode(1);
        assert_eq!(
            read(&kms),
            HeadState {
                link_good: Some(false),
                mode: None
            },
            "a blanked reading"
        );
        assert_eq!(read(&kms).mode, Some((3840, 2160)), "one reading only");
        device.turn_crtc_off(CRTCS[0]);
        assert_eq!(read(&kms).mode, None);
    }

    /// A surface dropped while the device is paused commits nothing (Smithay's
    /// `AtomicDrmSurface::drop`), but lets the CRTC go.
    #[test]
    fn a_chain_dropped_while_the_device_is_paused_turns_nothing_off() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let chain = kms
            .create_chain(
                dp2::CONNECTOR,
                &drive(CRTCS[0], UHD, ScanoutModifiers::Explicit),
            )
            .unwrap();
        kms.pause();
        journal.take();

        drop(chain);

        assert!(journal.take().is_empty());
        assert!(kms.driven().is_empty());
    }

    #[test]
    fn chains_are_refused_where_kms_would_refuse_them() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let mut disconnected = dp4_connector();
        disconnected.connected = false;
        kms.set_connectors(vec![dp2_connector(), disconnected]);
        kms.refuse_chains(dp2::CONNECTOR, ScanoutModifiers::Explicit);
        let explicit = |crtc, mode| drive(crtc, mode, ScanoutModifiers::Explicit);
        let implicit = |crtc, mode| drive(crtc, mode, ScanoutModifiers::Implicit);

        for (connector, drive) in [
            (dp2::CONNECTOR, explicit(CRTCS[0], UHD)),
            (dp2::CONNECTOR, implicit(77, UHD)),
            (dp2::CONNECTOR, implicit(CRTCS[0], (1920, 1080, 60_000))),
            (dp4_connector().id, explicit(CRTCS[1], (1920, 1080, 60_000))),
            (9, explicit(CRTCS[1], UHD)),
        ] {
            let refused = kms.create_chain(connector, &drive);
            assert!(
                matches!(refused, Err(ScanoutError::Kms(_))),
                "{connector} {drive:?}: {refused:?}"
            );
        }
        let chain = kms.create_chain(dp2::CONNECTOR, &implicit(CRTCS[0], UHD));
        assert!(chain.is_ok(), "the implicit modifiers are not refused");
        drop(chain);
        kms.pause();
        let paused = kms.create_chain(dp2::CONNECTOR, &implicit(CRTCS[0], UHD));
        assert!(matches!(paused, Err(ScanoutError::Inactive)), "{paused:?}");
    }

    /// A connector the test unplugs is refused chains until it is plugged in again.
    #[test]
    fn an_unplugged_connector_is_refused_chains() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let uhd = drive(CRTCS[0], UHD, ScanoutModifiers::Explicit);
        assert!(kms.is_connected(dp2::CONNECTOR));

        kms.set_connected(dp2::CONNECTOR, false);

        assert!(!kms.is_connected(dp2::CONNECTOR));
        let refused = kms.create_chain(dp2::CONNECTOR, &uhd);
        assert!(matches!(refused, Err(ScanoutError::Kms(_))), "{refused:?}");
        kms.set_connected(dp2::CONNECTOR, true);
        assert!(kms.create_chain(dp2::CONNECTOR, &uhd).is_ok());
    }

    /// A connector reports the modes the test lists for it from now on, and chains in a mode
    /// it no longer lists are refused.
    #[test]
    fn a_connector_lists_the_modes_it_was_given() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let modes = vec![mode_facts(1920, 1080, 60_000, true)];

        kms.set_modes(dp2::CONNECTOR, modes.clone());

        let reported = kms.connector(dp2::CONNECTOR).expect("DP-2");
        assert_eq!(reported.modes, modes);
        assert_eq!(kms.connector(1), None);
        let uhd = drive(CRTCS[0], UHD, ScanoutModifiers::Explicit);
        let refused = kms.create_chain(dp2::CONNECTOR, &uhd);
        assert!(matches!(refused, Err(ScanoutError::Kms(_))), "{refused:?}");
    }

    /// As the kernel: a monitor plugged in where another was reports its EDID at once, but
    /// the connector lists the modes of the monitor before until the DRM master probes it.
    /// While the session is paused (or its activation failed) a probe only reads it.
    #[test]
    fn a_monitor_plugged_in_lists_its_modes_once_the_master_probes_it() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        let before = dp2_connector().modes;
        let theirs = vec![mode_facts(2560, 1440, 60_000, true)];
        kms.set_connected(dp2::CONNECTOR, false);

        kms.set_monitor(dp2::CONNECTOR, vec![0, 255, 255], theirs.clone());

        let read = kms.connector(dp2::CONNECTOR).expect("DP-2");
        assert!(read.connected);
        assert_eq!(
            read.modes, before,
            "the kernel's modes of the monitor before"
        );
        assert_eq!(kms.edid(dp2::CONNECTOR), Some(vec![0, 255, 255]));
        kms.pause();
        assert!(!kms.is_master());
        let paused = kms.probed_connector(dp2::CONNECTOR).unwrap();
        assert_eq!(paused.modes, before, "another master's probe only reads");
        kms.fail_next_activations(1);
        assert!(kms.activate(&on_dp2(SDR)).is_err());
        assert!(!kms.is_master(), "the activation failed");
        kms.activate(&on_dp2(SDR)).unwrap();
        assert!(kms.is_master());
        let probed = kms.probed_connector(dp2::CONNECTOR).unwrap();
        assert_eq!(probed.modes, theirs);
        assert_eq!(kms.connector(dp2::CONNECTOR).unwrap().modes, theirs);
        assert!(kms.probed_connector(1).is_err(), "no such connector");
    }

    /// As `KmsDevice` makes a connector's writer with its surface: each driven connector's
    /// color is its own, written with the properties of its CRTC, and an activation writes
    /// every one it is given (skipping a connector without a writer).
    #[test]
    fn each_driven_connector_has_its_own_color() {
        const HDMI: u32 = 548;
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.set_connectors(vec![hdmi_a2_connector(), dp2_connector(), dp4_connector()]);
        let color = kms.color_kms();
        let colorspace = |connector| color.borrow().value(connector, dp2::COLORSPACE);
        let hdmi = drive(CRTCS[1], (1920, 1080, 60_000), ScanoutModifiers::Explicit);
        let refused = kms.apply_to(HDMI, &hdr()).unwrap_err();
        assert!(
            matches!(refused, ColorApplyError::Refused(_)),
            "{refused:?}"
        );

        let _chain = kms.create_chain(HDMI, &hdmi).unwrap();
        kms.apply_to(HDMI, &hdr()).unwrap();

        assert_eq!(kms.colored(), [dp2::CONNECTOR, HDMI]);
        assert_eq!(colorspace(HDMI), Some(dp2::BT2020_RGB));
        assert_eq!(colorspace(dp2::CONNECTOR), None, "DP-2 untouched");
        assert_eq!(
            color.borrow().value(CRTCS[1], dp2::DEGAMMA_LUT),
            Some(0),
            "HDMI-A-2's CRTC"
        );
        assert_eq!(*kms.written_on(HDMI), hdr());
        assert_eq!(*kms.written_on(dp4_connector().id), SDR, "no writer");
        kms.pause();
        kms.activate(&[
            (HDMI, SDR),
            (dp4_connector().id, hdr()),
            (dp2::CONNECTOR, hdr()),
        ])
        .unwrap();
        assert_eq!(colorspace(HDMI), Some(0));
        assert_eq!(colorspace(dp2::CONNECTOR), Some(dp2::BT2020_RGB));
        assert_eq!(*kms.written_on(dp4_connector().id), SDR, "skipped");
    }

    /// The activation's failed color write names its connector.
    #[test]
    fn an_activation_names_the_connector_whose_color_fails() {
        let journal = TtyJournal::new();
        let mut kms = fake(&journal);
        kms.pause();
        kms.color_kms()
            .borrow_mut()
            .refuse_next(CommitMode::Blocking, Errno::INVAL);

        let refused = kms.activate(&on_dp2(hdr())).unwrap_err();

        assert!(
            matches!(
                refused,
                TtyError::HeadColor {
                    connector: dp2::CONNECTOR,
                    ..
                }
            ),
            "{refused:?}"
        );
    }

    /// A chain dropped while the device is active turns its CRTC off in the device state
    /// the scanout fakes share: the next chain's first commit there is a modeset.
    #[test]
    fn a_dropped_chain_turns_its_crtc_off() {
        let device = DeviceState::new();
        let mut kms = FakeKms::new(TtyJournal::new(), device.clone(), &Census::default());
        let chain = kms
            .create_chain(
                dp2::CONNECTOR,
                &drive(CRTCS[0], UHD, ScanoutModifiers::Explicit),
            )
            .unwrap();
        device.light_crtc(CRTCS[0]);

        drop(chain);

        assert!(!device.crtc_lit(CRTCS[0]));
    }

    #[test]
    fn a_connector_reports_the_edid_it_was_given() {
        let mut kms = fake(&TtyJournal::new());
        assert_eq!(kms.edid(dp2::CONNECTOR), None);

        kms.set_edid(dp2::CONNECTOR, vec![0, 255, 255]);

        assert_eq!(kms.edid(dp2::CONNECTOR), Some(vec![0, 255, 255]));
    }

    /// This desk (drm_info): DP-2 is vrr_capable, DP-4 is not, HDMI-A-2 lacks the property.
    #[test]
    fn vrr_capable_is_read_per_connector() {
        let mut kms = fake(&TtyJournal::new());
        kms.set_connectors(vec![dp2_connector(), dp4_connector(), hdmi_a2_connector()]);
        assert_eq!(
            kms.vrr_capable(dp2::CONNECTOR),
            None,
            "no property at first"
        );

        kms.set_vrr_capable(dp2::CONNECTOR, Some(true));
        kms.set_vrr_capable(dp4_connector().id, Some(false));

        assert_eq!(kms.vrr_capable(dp2::CONNECTOR), Some(true));
        assert_eq!(kms.vrr_capable(dp4_connector().id), Some(false));
        assert_eq!(kms.vrr_capable(hdmi_a2_connector().id), None);
        kms.set_vrr_capable(dp2::CONNECTOR, None);
        assert_eq!(kms.vrr_capable(dp2::CONNECTOR), None);
    }

    /// The VRR_ENABLED values the scanout fakes' commits wrote are the device's record, and a
    /// color write reads the CRTC's back, as `ColorWriter` reads VRR_ENABLED after a commit.
    #[test]
    fn the_crtcs_vrr_is_recorded_and_read_back_by_a_color_write() {
        let device = DeviceState::new();
        let mut kms = FakeKms::new(TtyJournal::new(), device.clone(), &Census::default());
        assert_eq!(
            kms.apply(&SDR).unwrap().vrr_enabled,
            None,
            "no commit wrote it"
        );

        device.write_vrr(dp2::CRTC, true);
        assert_eq!(kms.vrr_enabled(dp2::CRTC), Some(true));
        assert_eq!(kms.apply(&hdr()).unwrap().vrr_enabled, Some(true));
        device.write_vrr(dp2::CRTC, false);
        assert_eq!(kms.apply(&SDR).unwrap().vrr_enabled, Some(false));
        assert_eq!(kms.vrr_changes(dp2::CRTC), [true, false]);
        assert_eq!(kms.vrr_enabled(CRTCS[1]), None);
    }

    /// The three heads of this desk, each on its CRTC in `modes`, as an end state planned on
    /// the fake's snapshot.
    fn desk_plan(kms: &FakeKms, modes: [ModeFacts; 3]) -> AtomicPlan {
        use crate::backend::tty::atomic_plan::{EndState, HeadColor, LitHead, plan};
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
        plan(
            &EndState {
                heads,
                kept: Vec::new(),
            },
            &kms.snapshot(),
        )
        .expect("a plan")
    }

    fn desk_kms(journal: &TtyJournal) -> FakeKms {
        let mut kms = fake(journal);
        kms.set_connectors(vec![dp2_connector(), hdmi_a2_connector(), dp4_connector()]);
        kms
    }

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
    const UHD_60: ModeFacts = ModeFacts {
        width: 3840,
        height: 2160,
        refresh_mhz: 60_000,
        preferred: true,
    };

    /// The refusal table: a configuration within every rule passes; one over the pixel rate,
    /// over the lit CRTCs, or in a refused mode is refused with EINVAL. A TEST makes no
    /// modeset and is recorded.
    #[test]
    fn a_configuration_test_follows_the_refusal_table() {
        let journal = TtyJournal::new();
        let mut kms = desk_kms(&journal);
        kms.refuse_configurations(ConfigRefusal::PixelRate { max_mpixels: 1300 });
        let fits = desk_plan(&kms, [UHD_60, FHD_60, FHD_60]);
        let too_fast = desk_plan(&kms, [UHD_144, FHD_60, FHD_60]);

        assert_eq!(kms.test_configuration(&fits), Ok(()));
        assert_eq!(kms.test_configuration(&too_fast), Err(Errno::INVAL));
        kms.refuse_configurations(ConfigRefusal::LitCrtcs { max: 2 });
        assert_eq!(kms.test_configuration(&fits), Err(Errno::INVAL));
        let mut kms = desk_kms(&TtyJournal::new());
        kms.refuse_configurations(ConfigRefusal::Mode {
            connector: dp4_connector().id,
            mode: FHD_60,
        });
        let fits = desk_plan(&kms, [UHD_60, FHD_60, FHD_60]);
        assert_eq!(kms.test_configuration(&fits), Err(Errno::INVAL));

        assert_eq!(
            journal.take(),
            [
                TtyEntry::TestConfiguration { refused: None },
                TtyEntry::TestConfiguration {
                    refused: Some(Errno::INVAL)
                },
                TtyEntry::TestConfiguration {
                    refused: Some(Errno::INVAL)
                },
            ]
        );
        assert!(kms.driven().is_empty(), "no modeset");
    }

    /// CP-M5a-1 C4-3: the pixel rate is compared with the limit undivided, so that a rate
    /// over it by less than a megapixel a second is refused: three 1080p60 heads (373.2
    /// Mpixel/s) are over 373 and within 374, and a rate right at the limit (three heads of
    /// 1000x1000 at 60 Hz, 180 Mpixel/s) passes it.
    #[test]
    fn the_pixel_rate_rule_refuses_a_rate_over_the_limit_by_a_fraction() {
        const MPIXEL_60: ModeFacts = ModeFacts {
            width: 1000,
            height: 1000,
            refresh_mhz: 60_000,
            preferred: false,
        };
        for (max_mpixels, mode, passes) in [
            (373, FHD_60, false),
            (374, FHD_60, true),
            (179, MPIXEL_60, false),
            (180, MPIXEL_60, true),
        ] {
            let mut kms = desk_kms(&TtyJournal::new());
            kms.refuse_configurations(ConfigRefusal::PixelRate { max_mpixels });
            let plan = desk_plan(&kms, [mode; 3]);

            assert_eq!(
                kms.test_configuration(&plan).is_ok(),
                passes,
                "{max_mpixels} Mpixel/s, {mode:?}"
            );
        }
    }

    /// Paused, or no longer the DRM master, the device refuses every TEST with EACCES.
    #[test]
    fn a_configuration_test_without_the_master_is_refused() {
        let journal = TtyJournal::new();
        let mut kms = desk_kms(&journal);
        let fits = desk_plan(&kms, [UHD_60, FHD_60, FHD_60]);

        kms.pause();

        assert_eq!(kms.test_configuration(&fits), Err(Errno::ACCESS));
        kms.activate(&on_dp2(SDR)).unwrap();
        assert_eq!(kms.test_configuration(&fits), Ok(()));
    }

    /// A plan that names what the device lacks, or lights a CRTC without a mode, is refused.
    #[test]
    fn a_configuration_naming_what_the_device_lacks_is_refused() {
        use crate::backend::tty::color::request::PropertyWrite;
        let mut kms = desk_kms(&TtyJournal::new());
        let fits = desk_plan(&kms, [UHD_60, FHD_60, FHD_60]);
        let with = |extra: PropertyWrite| {
            let mut writes = fits.writes().to_vec();
            writes.retain(|w| (w.object, w.property) != (extra.object, extra.property));
            writes.push(extra);
            AtomicPlan::from_writes(writes)
        };
        let write = |object, property, value| PropertyWrite {
            object,
            property,
            value,
        };

        for (name, plan) in [
            ("an unknown object", with(write(9, 21, 0))),
            ("an unknown property", with(write(CRTCS[0], 9999, 0))),
            ("an unknown blob", with(write(CRTCS[0], 24, 4242))),
            ("no mode", with(write(CRTCS[0], 24, 0))),
        ] {
            assert_eq!(kms.test_configuration(&plan), Err(Errno::INVAL), "{name}");
        }
    }

    /// The snapshot shows the chains the device drives: their connectors on their CRTCs, the
    /// CRTCs lit in their modes, the primaries scanning out; the rest off.
    #[test]
    fn the_snapshot_shows_the_driven_heads() {
        let device = DeviceState::new();
        let mut kms = FakeKms::new(TtyJournal::new(), device.clone(), &Census::default());
        kms.set_connectors(vec![dp2_connector(), dp4_connector()]);
        kms.set_vrr_capable(dp2::CONNECTOR, Some(true));
        let _chain = kms
            .create_chain(
                dp2::CONNECTOR,
                &drive(CRTCS[0], UHD, ScanoutModifiers::Explicit),
            )
            .unwrap();
        device.light_crtc(CRTCS[0]);
        device.write_vrr(CRTCS[0], true);

        let snapshot = kms.snapshot();

        let dp2 = &snapshot.connectors[&dp2::CONNECTOR].properties;
        assert_eq!(dp2.value("CRTC_ID"), u64::from(CRTCS[0]));
        assert_eq!(dp2.value("vrr_capable"), 1);
        let dp4 = &snapshot.connectors[&dp4_connector().id].properties;
        assert_eq!(dp4.value("CRTC_ID"), 0);
        assert!(dp4.get("vrr_capable").is_none());
        let crtc = &snapshot.crtcs[&CRTCS[0]];
        assert_eq!(crtc.value("ACTIVE"), 1);
        assert_eq!(
            crtc.value("MODE_ID"),
            u64::from(kms.mode_blob(mode_facts(3840, 2160, 60_000, false)).0)
        );
        assert_eq!(crtc.value("VRR_ENABLED"), 1);
        assert_eq!(snapshot.crtcs[&CRTCS[1]].value("ACTIVE"), 0);
        let primary = &snapshot.planes[&PRIMARY_PLANES[0]];
        assert_eq!(primary.kind, PlaneKind::Primary);
        assert_ne!(primary.properties.value("FB_ID"), 0);
        assert_eq!(
            snapshot.planes[&PRIMARY_PLANES[1]]
                .properties
                .value("FB_ID"),
            0
        );
        assert_eq!(
            snapshot.planes.len(),
            8,
            "a primary and a cursor plane per CRTC"
        );
    }

    /// CP-M5a-1 C4-4: the snapshot's connector color (Colorspace, HDR_OUTPUT_METADATA, max
    /// bpc, link-status) is what the color commits and the driver left, as its CRTCs' LUTs
    /// are: SDR's defaults before any, HDR's after an activation in HDR, a Bad link after
    /// failed link training, and SDR's again at the end.
    #[test]
    fn the_snapshot_shows_the_connectors_color_as_written() {
        let mut kms = fake(&TtyJournal::new());
        kms.set_connectors(vec![dp2_connector(), dp4_connector()]);
        let color = |kms: &FakeKms, connector: u32| {
            let snapshot = kms.snapshot();
            let properties = &snapshot.connectors[&connector].properties;
            [
                "Colorspace",
                "HDR_OUTPUT_METADATA",
                "max bpc",
                "link-status",
            ]
            .map(|name| properties.value(name))
        };
        assert_eq!(color(&kms, dp2::CONNECTOR), [0, 0, 8, 0], "SDR's defaults");

        kms.pause();
        kms.activate(&on_dp2(hdr())).unwrap();
        let metadata = kms
            .color_kms()
            .borrow()
            .value(dp2::CONNECTOR, dp2::HDR_OUTPUT_METADATA)
            .expect("the metadata blob");
        assert_ne!(metadata, 0);
        assert_eq!(
            color(&kms, dp2::CONNECTOR),
            [dp2::BT2020_RGB, metadata, 10, 0],
            "HDR"
        );
        assert_eq!(
            color(&kms, dp4_connector().id),
            [0, 0, 8, 0],
            "DP-4 untouched"
        );
        kms.color_kms()
            .borrow_mut()
            .set_value(dp2::CONNECTOR, dp2::LINK_STATUS, 1);
        assert_eq!(color(&kms, dp2::CONNECTOR)[3], 1, "a Bad link");

        kms.pause();
        kms.activate(&on_dp2(SDR)).unwrap();
        assert_eq!(
            color(&kms, dp2::CONNECTOR)[..3],
            [0, 0, 8],
            "SDR at the end"
        );
    }

    #[test]
    fn vt_switches_are_recorded_and_fail_when_told() {
        let journal = TtyJournal::new();
        let mut vt = FakeVt::new(journal.clone());

        vt.switch_vt(2).unwrap();
        vt.fail_next_switches(1);
        let refused = vt.switch_vt(4).unwrap_err();
        assert!(
            matches!(refused, TtyError::SwitchVt { vt: 4, .. }),
            "{refused:?}"
        );
        vt.switch_vt(2).unwrap();

        assert_eq!(
            journal.take(),
            [
                TtyEntry::SwitchVt(2),
                TtyEntry::SwitchVt(4),
                TtyEntry::SwitchVt(2)
            ]
        );
    }

    #[test]
    fn the_fake_seat_hands_out_its_files_in_order_then_refuses() {
        let mut seat = FakeSeat::new();
        let (first, second) = smithay::reexports::rustix::pipe::pipe().unwrap();
        let (first_id, second_id) = (fd_id(&first), fd_id(&second));
        seat.hand_out(first);
        seat.hand_out(second);

        let a = seat.open(Path::new("fake/card7"), OFlags::RDWR).unwrap();
        let b = seat.open(Path::new("fake/card8"), OFlags::RDWR).unwrap();
        let refused = seat.open(Path::new("fake/card9"), OFlags::RDWR);

        assert_eq!((fd_id(&a), fd_id(&b)), (first_id, second_id));
        assert!(
            matches!(refused, Err(SeatError::FailedToOpenDevice(Errno::NOENT))),
            "{refused:?}"
        );
        assert_eq!(
            seat.opened(),
            ["fake/card7", "fake/card8", "fake/card9"].map(PathBuf::from)
        );
    }

    #[test]
    fn the_fake_seat_records_vt_switches_and_refuses_when_told() {
        let mut seat = FakeSeat::new();

        seat.change_vt(2).unwrap();
        seat.refuse_switches(Errno::ACCESS);
        let refused = seat.change_vt(4);

        assert!(
            matches!(refused, Err(SeatError::FailedToChangeVt(Errno::ACCESS))),
            "{refused:?}"
        );
        assert_eq!(seat.switches(), [2, 4]);
    }

    /// The inode of `fd`, which tells the files a test handed out apart.
    fn fd_id(fd: &OwnedFd) -> u64 {
        smithay::reexports::rustix::fs::fstat(fd).unwrap().st_ino
    }
}
