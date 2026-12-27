// SPDX-License-Identifier: GPL-3.0-or-later
//! The KMS device of the display GPU, opened through the seat: its connectors and their
//! EDIDs, the surfaces of the driven heads, their connectors' color states, and pausing and
//! resuming it with the session. Runs on real hardware only; the TTY app sees it through
//! [`KmsSession`] and [`ConnectorColors`].

mod lease;

use std::collections::BTreeMap;
use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};

use koke_resource::census::Census;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::gbm::GbmDevice;
use smithay::backend::drm::{
    DrmDevice, DrmDeviceFd, DrmDeviceNotifier, DrmError, DrmSurface, PlaneClaim,
};
use smithay::backend::session::Session;
use smithay::backend::session::libseat::Error as SeatError;
use smithay::reexports::drm::control::atomic::AtomicModeReq;
use smithay::reexports::drm::control::{
    self, AtomicCommitFlags, Device as ControlDevice, Mode as DrmMode, RawResourceHandle,
    connector, crtc, plane, property,
};
use smithay::reexports::rustix::fs::OFlags;
use smithay::utils::{Buffer as BufferCoords, DeviceFd, Size};

use super::atomic_plan::DeviceSnapshot;
use super::card::{
    ConnectorScan, Properties, connector_facts, in_fence_supported, primary_plane,
    primary_plane_formats, probed_connector_facts,
};
use super::color::request::{
    BlobId, ColorProperties, ColorspaceProperty, LinkStatusProperty, PropertyWrite,
};
use super::color::writer::{ColorKms, ColorWriter, CommitMode};
use super::color::{
    ColorApplyError, ConnectorColorState, ConnectorColors, ConnectorRamps, HdrStaticMetadata,
    RampCommit, RampError, ReadBack,
};
use super::dp_link::{DpLink, hdr_shortfall};

use super::error::TtyError;
use super::lease::{LeaseKms, LeasedOut};
use super::output_choice::{ConnectorFacts, ModeFacts, OutputChoice};
use crate::output::correction::GammaRamp;

/// What the TTY app needs of the display device while the seat pauses and resumes it, and
/// what it reads of the heads after a suspend. The device holds no color policy: the app
/// says which color state to write to which connector.
pub(crate) trait KmsSession: LeaseKms {
    /// The session was paused: stop using the device (`DrmDevice::pause`).
    fn pause(&mut self);
    /// The session is active again: revoke every lease (`super::lease`), turn every output
    /// off (`DrmDevice::activate(true)`), then write each of `colors` (a connector and its
    /// state) to its connector, in order, unless KMS reports it already (another DRM master
    /// may have changed it while the session was paused). A connector without a writer is
    /// skipped; the first write that fails is [`TtyError::HeadColor`].
    fn activate(&mut self, colors: &[(u32, ConnectorColorState)]) -> Result<(), TtyError>;
    /// After a failed [`activate`](Self::activate): revoke every lease and turn every output
    /// off again (`DrmDevice::reset_state`), then write `colors` as `activate` does.
    fn reset(&mut self, colors: &[(u32, ConnectorColorState)]) -> Result<(), TtyError>;
    /// What KMS shows now of the head of `connector` on `crtc` (reads only; M2 O6, the way
    /// back from a suspend).
    fn head_state(&self, connector: u32, crtc: u32) -> Result<HeadState, TtyError>;
}

/// What KMS shows of a driven head.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeadState {
    /// Whether the connector's link is good: `None` without link-status (or a value of it).
    pub(crate) link_good: Option<bool>,
    /// The width and height of the CRTC's mode; `None` while the CRTC is off or has no mode
    /// (0x0).
    pub(crate) mode: Option<(u16, u16)>,
}

/// Whether opening turns every output off (a session) or changes nothing (`--tty-check`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum StartState {
    AllOff,
    Unchanged,
}

/// The primary node of the display GPU, opened through the seat, with a GBM device on the
/// same fd, and the color writers of the connectors it drives (one per connector, made with
/// the connector's first surface and made again when its CRTC changes).
///
/// Dropping it issues no ioctl of its own: it leaves the metadata blobs it holds to the fd's
/// close, as the seat may have paused the device (the kernel destroys a file's blobs then;
/// the connectors keep showing them until another DRM master replaces them). Smithay's device state
/// is shared by the `DrmDevice` here, its surfaces and the DRM notifier: a surface dropped
/// while active turns its CRTC off, and when the last of them is dropped while the device
/// is active, Smithay commits every property it recorded at [`open`](Self::open), immutable
/// ones included, which the kernel refuses (an ERROR in the log).
/// [`pause`](KmsSession::pause) first keeps both from committing; the console comes back
/// when the seat closes (logind and fbcon).
pub(crate) struct KmsDevice {
    drm: DrmDevice,
    gbm: GbmDevice<DrmDeviceFd>,
    facts: Vec<ConnectorFacts>,
    path: PathBuf,
    /// The seat paused the session and has not activated it since (Smithay's own mark
    /// cannot tell: a failed activation may leave it either way).
    paused: bool,
    /// The session is the DRM master, as far as the device can tell: the seat has not paused
    /// it since the open, or since the last activation (or reset) that succeeded.
    master: bool,
    /// Where the metadata blobs count (`kms.property_blob`).
    census: Census,
    /// The color writer of each connector a surface was made for, with the CRTC whose
    /// color properties it writes.
    colors: BTreeMap<u32, (u32, ColorWriter)>,
    /// What clients leased, with the claims that keep its planes from the device's surfaces.
    leases: LeasedOut<Vec<PlaneClaim>>,
}

impl KmsDevice {
    /// Opens `path` with `Session::open`, probes connected outputs for their current modes,
    /// then creates the GBM device and last the DRM device (`DrmDevice::new(fd, start ==
    /// AllOff)`), so that nothing can fail once the outputs are off. The metadata blobs it
    /// makes count in `census`.
    pub(crate) fn open<S: Session<Error = SeatError>>(
        session: &mut S,
        path: &Path,
        start: StartState,
        census: &Census,
    ) -> Result<(Self, DrmDeviceNotifier), TtyError> {
        let fd = session
            .open(
                path,
                OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
            )
            .map_err(|source| TtyError::Open {
                path: path.to_owned(),
                source,
            })?;
        let fd = DrmDeviceFd::new(DeviceFd::from(fd));
        let facts = connector_facts(&fd, ConnectorScan::Startup).map_err(TtyError::Query)?;
        // GBM first: once DrmDevice::new has committed the AllOff reset, nothing may fail
        // before the device is held by someone who pauses it on drop.
        let gbm = GbmDevice::new(fd.clone()).map_err(TtyError::Gbm)?;
        let (drm, notifier) = DrmDevice::new(fd, start == StartState::AllOff)?;
        let device = Self {
            drm,
            gbm,
            facts,
            path: path.to_owned(),
            paused: false,
            master: true,
            census: census.clone(),
            colors: BTreeMap::new(),
            leases: LeasedOut::default(),
        };
        Ok((device, notifier))
    }

    /// The connectors as they were when the device was opened.
    pub(crate) fn connectors(&self) -> &[ConnectorFacts] {
        &self.facts
    }

    /// The connectors as the kernel knows them now (after a hotplug): only one that lists no
    /// modes and that the kernel does not know disconnected is probed
    /// (`card::connector_facts`). A connector where another monitor was plugged in lists the
    /// modes of the monitor before until it is probed
    /// ([`probed_connector`](Self::probed_connector)). Commits nothing.
    pub(crate) fn connectors_now(&self) -> Result<Vec<ConnectorFacts>, TtyError> {
        connector_facts(&self.drm, ConnectorScan::Rescan).map_err(TtyError::Query)
    }

    /// The facts of `connector` after the kernel probed it (`card::probed_connector_facts`):
    /// a detect over DDC or AUX, which may hold the loop for a while, and the modes of the
    /// monitor it shows listed anew. The probe takes effect only while the session is the
    /// DRM master ([`is_master`](Self::is_master)); otherwise the kernel only reads the
    /// connector. Commits nothing.
    pub(crate) fn probed_connector(&self, connector: u32) -> Result<ConnectorFacts, TtyError> {
        probed_connector_facts(&self.drm, connector).map_err(TtyError::Query)
    }

    /// The device's fd, for reads and commits of the device as a whole (the configuration's
    /// TEST, `device_test`).
    pub(super) fn device_fd(&self) -> &DrmDeviceFd {
        self.drm.device_fd()
    }

    /// `snapshot` of the device without what clients leased.
    pub(super) fn not_leased(&self, snapshot: DeviceSnapshot) -> DeviceSnapshot {
        self.leases.left_of(snapshot)
    }

    /// Whether the seat has the session paused (and has not activated it since).
    pub(super) fn is_paused(&self) -> bool {
        self.paused
    }

    /// Whether the session is the DRM master of the device, as far as it can tell: the seat
    /// has not paused it since the open, or since the last activation (or reset) that
    /// succeeded. Under logind the seat makes it the master before it activates the session.
    pub(crate) fn is_master(&self) -> bool {
        self.master
    }

    /// Smithay's conditions for IN_FENCE (atomic, DRM_CAP_SYNCOBJ, IN_FENCE_FD on the
    /// primary plane of `choice`'s CRTC), for the log.
    pub(crate) fn fencing_supported(&self, choice: &OutputChoice) -> Result<bool, TtyError> {
        self.fencing_supported_on(choice.crtc)
    }

    /// Smithay's conditions for IN_FENCE on `crtc` (see
    /// [`fencing_supported`](Self::fencing_supported)), for the log of a head on it.
    pub(crate) fn fencing_supported_on(&self, crtc: u32) -> Result<bool, TtyError> {
        if !self.drm.is_atomic() {
            return Ok(false);
        }
        in_fence_supported(&self.drm, crtc).map_err(TtyError::Query)
    }

    /// The EDID of `connector` as KMS reports it now (its EDID property's blob): `None`
    /// without one. Reads only.
    pub(crate) fn edid(&self, connector: u32) -> Result<Option<Vec<u8>>, TtyError> {
        let connector: connector::Handle = handle(connector)?;
        let properties = Properties::of(&self.drm, connector).map_err(TtyError::Query)?;
        let blob = match properties.get("EDID") {
            Some((_, blob)) if blob != 0 => blob,
            _ => return Ok(None),
        };
        self.drm
            .get_property_blob(blob)
            .map(Some)
            .map_err(TtyError::Query)
    }

    /// Whether KMS can drive `connector` with a variable refresh (its vrr_capable property,
    /// which i915 sets from the sink's DPCD and its EDID's range): `None` for a connector
    /// without the property (HDMI on i915). Reads only. The testkit's `FakeKms` answers the
    /// same.
    pub(crate) fn vrr_capable(&self, connector: u32) -> Result<Option<bool>, TtyError> {
        let connector: connector::Handle = handle(connector)?;
        let properties = Properties::of(&self.drm, connector).map_err(TtyError::Query)?;
        Ok(properties.get("vrr_capable").map(|(_, value)| value != 0))
    }

    /// The surface of `choice` and its mode; the device then writes the connector's color.
    /// The surface is on the first primary plane of the CRTC, the one
    /// [`fencing_supported`](Self::fencing_supported) looks at; any other is refused before
    /// the surface exists. The color properties are read before it too. On a device that is
    /// not atomic, the output's color is left as it is.
    pub(crate) fn create_surface(
        &mut self,
        choice: &OutputChoice,
    ) -> Result<(DrmSurface, DrmMode), TtyError> {
        let connector: connector::Handle = handle(choice.connector)?;
        let crtc: crtc::Handle = handle(choice.crtc)?;
        let info = self
            .drm
            .get_connector(connector, false)
            .map_err(TtyError::Query)?;
        let mode = chosen_mode(info.modes(), &self.facts, choice).ok_or_else(|| {
            TtyError::Query(io::Error::other(format!(
                "connector {} no longer reports the mode chosen for it",
                choice.name
            )))
        })?;
        let fenced = primary_plane(&self.drm, crtc).map_err(TtyError::Query)?;
        let smithay = self.drm.planes(&crtc)?.primary.first().map(|p| p.handle);
        surface_plane_is_fenced(crtc, fenced, smithay)?;
        let properties = self.color_properties_of(choice.connector, choice.crtc)?;
        let surface = self.drm.create_surface(crtc, mode, &[connector])?;
        tracing::debug!(crtc = choice.crtc, plane = ?surface.plane(), "kms surface created");
        self.write_color_with(choice.connector, choice.crtc, properties);
        Ok((surface, mode))
    }

    /// A surface of `connector` on `crtc` in the first mode KMS reports for the connector now
    /// of `mode`'s size and refresh, on the first primary plane of the CRTC (the one
    /// [`fencing_supported`](Self::fencing_supported) looks at; any other is refused before
    /// the surface exists): an output configurator's head (`app::tty::outputs`). The device
    /// then writes the connector's color, with the color properties of the connector and
    /// `crtc` (read before the surface is made).
    pub(crate) fn head_surface(
        &mut self,
        connector: u32,
        crtc: u32,
        mode: &ModeFacts,
    ) -> Result<DrmSurface, TtyError> {
        let connector_handle: connector::Handle = handle(connector)?;
        let crtc_handle: crtc::Handle = handle(crtc)?;
        let info = self
            .drm
            .get_connector(connector_handle, false)
            .map_err(TtyError::Query)?;
        let drm_mode = mode_like(info.modes(), mode).ok_or_else(|| {
            TtyError::Query(io::Error::other(format!(
                "connector {connector} reports no mode {}x{}@{}",
                mode.width, mode.height, mode.refresh_mhz
            )))
        })?;
        let fenced = primary_plane(&self.drm, crtc_handle).map_err(TtyError::Query)?;
        let smithay = self
            .drm
            .planes(&crtc_handle)?
            .primary
            .first()
            .map(|p| p.handle);
        surface_plane_is_fenced(crtc_handle, fenced, smithay)?;
        let properties = self.color_properties_of(connector, crtc)?;
        let surface = self
            .drm
            .create_surface(crtc_handle, drm_mode, &[connector_handle])?;
        tracing::debug!(connector, crtc, plane = ?surface.plane(), "kms head surface created");
        self.write_color_with(connector, crtc, properties);
        Ok(surface)
    }

    /// The color properties of `connector` and `crtc` by name, or none on a device that is
    /// not atomic (whose connectors' color is left as it is).
    fn color_properties_of(&self, connector: u32, crtc: u32) -> Result<ColorProperties, TtyError> {
        if !self.drm.is_atomic() {
            tracing::warn!("KMS is not atomic: the output's color is left as it is");
            return Ok(ColorProperties::none(connector, crtc));
        }
        color_properties(&self.drm, handle(connector)?, handle(crtc)?).map_err(TtyError::Query)
    }

    /// `connector`'s color is written with `properties` (of `crtc`) from now on: a writer
    /// for another CRTC lets its blobs go first (its ramp left that CRTC with the head that
    /// showed it, `app::tty::ramps`); one for `crtc` is kept.
    fn write_color_with(&mut self, connector: u32, crtc: u32, properties: ColorProperties) {
        if self
            .colors
            .get(&connector)
            .is_some_and(|(on, _)| *on == crtc)
        {
            return;
        }
        if let Some((_, mut old)) = self.colors.remove(&connector) {
            old.release(&mut DeviceColorKms(self.drm.device_fd()));
        }
        let writer = ColorWriter::new(properties, &self.census);
        self.colors.insert(connector, (crtc, writer));
    }

    /// A MODE_ID blob of the mode KMS reports now for `connector` like `mode` (its size and
    /// refresh, as [`head_surface`](Self::head_surface) finds it), for a configuration's
    /// TEST (m5a-plan 4.8).
    pub(crate) fn mode_blob(&self, connector: u32, mode: &ModeFacts) -> Result<KmsBlob, TtyError> {
        let info = self
            .drm
            .get_connector(handle(connector)?, false)
            .map_err(TtyError::Query)?;
        let drm_mode = mode_like(info.modes(), mode).ok_or_else(|| {
            TtyError::Query(io::Error::other(format!(
                "connector {connector} reports no mode {}x{}@{}",
                mode.width, mode.height, mode.refresh_mhz
            )))
        })?;
        let blob = self
            .drm
            .create_property_blob(&drm_mode)
            .map_err(TtyError::Query)?;
        let id = u32::try_from(u64::from(blob))
            .map_err(|_| TtyError::Query(io::Error::other("a blob id beyond 32 bits")))?;
        Ok(KmsBlob::new(self.drm.device_fd(), id))
    }

    /// A HDR_OUTPUT_METADATA blob of `metadata`, for a configuration's TEST.
    pub(crate) fn metadata_blob(&self, metadata: &HdrStaticMetadata) -> Result<KmsBlob, TtyError> {
        let id = DeviceColorKms(self.drm.device_fd())
            .create_blob(&metadata.to_blob())
            .map_err(TtyError::Query)?;
        Ok(KmsBlob::new(self.drm.device_fd(), id.0))
    }

    /// The primary plane `crtc`'s surface scans out from (the one
    /// [`head_surface`](Self::head_surface) takes) and the formats it takes (its
    /// IN_FORMATS).
    pub(crate) fn primary_plane(&self, crtc: u32) -> Result<(u32, FormatSet), TtyError> {
        let plane = primary_plane(&self.drm, handle(crtc)?)
            .map_err(TtyError::Query)?
            .ok_or_else(|| {
                TtyError::Query(io::Error::other(format!(
                    "CRTC {crtc} has no primary plane"
                )))
            })?;
        let formats = primary_plane_formats(&self.drm, crtc).map_err(TtyError::Query)?;
        Ok((plane.into(), formats))
    }

    /// The GBM device on the KMS fd (scanout buffers).
    pub(crate) fn gbm(&self) -> &GbmDevice<DrmDeviceFd> {
        &self.gbm
    }

    /// The cursor plane size KMS reports.
    pub(crate) fn cursor_size(&self) -> Size<u32, BufferCoords> {
        self.drm.cursor_size()
    }

    /// Writes `color` to `connector`, if it has a writer, and logs what KMS reports.
    fn write_color(
        &mut self,
        connector: u32,
        color: &ConnectorColorState,
    ) -> Result<ReadBack, ColorApplyError> {
        let Some((crtc, writer)) = self.colors.get_mut(&connector) else {
            return Err(ColorApplyError::Refused(io::Error::new(
                io::ErrorKind::NotFound,
                "the connector is not driven",
            )));
        };
        let (crtc, was_hdr) = (*crtc, writer.written().hdr_metadata.is_some());
        let read_back = writer.write(&mut DeviceColorKms(self.drm.device_fd()), color)?;
        tracing::info!(
            colorspace = ?read_back.state.colorspace,
            hdr_metadata = read_back.state.hdr_metadata.map(|m| m.to_string()).as_deref(),
            max_bpc = read_back.state.max_bpc,
            vrr_enabled = read_back.vrr_enabled,
            connector,
            "connector color"
        );
        if !was_hdr && read_back.state.hdr_metadata.is_some() {
            self.warn_of_the_hdr_link(connector, crtc);
        }
        Ok(read_back)
    }

    /// Does `write` with `connector`'s writer, if it has one, while the device is in use.
    fn with_ramp_writer(
        &mut self,
        connector: u32,
        write: impl FnOnce(&mut ColorWriter, &mut DeviceColorKms<'_>) -> Result<(), RampError>,
    ) -> Result<(), RampError> {
        if self.paused || !self.drm.is_active() {
            return Err(RampError::paused());
        }
        match self.colors.get_mut(&connector) {
            Some((_, writer)) => write(writer, &mut DeviceColorKms(self.drm.device_fd())),
            None => Ok(()),
        }
    }

    /// WARNs once a connector turns to HDR in a mode whose 10 bits per channel do not fit a
    /// DisplayPort HBR3 x 4 link uncompressed (m5b-plan 3 の 29, an estimate): the driver
    /// then lowers the pipe's depth or compresses, which userspace cannot read back.
    fn warn_of_the_hdr_link(&self, connector: u32, crtc: u32) {
        let mode = handle(crtc)
            .ok()
            .and_then(|crtc| self.drm.get_crtc(crtc).ok())
            .and_then(|info| info.mode());
        let Some(mode) = mode else {
            return;
        };
        if let Some(short) = hdr_shortfall(mode.clock(), DpLink::HBR3_X4) {
            tracing::warn!(
                connector,
                clock_khz = mode.clock(),
                needed_kbps = short.needed_kbps,
                available_kbps = short.available_kbps,
                "HDR in this mode needs more than a DisplayPort HBR3 x 4 link carries at 10 bits \
                 per channel (an estimate): the driver may show it at fewer bits or compressed; \
                 hdr_max_refresh_hz in config.toml's [outputs] keeps HDR at 60 Hz"
            );
        }
    }

    /// After an activation (or a reset retrying one): writes each of `colors` to its
    /// connector, if it has a writer yet.
    fn write_activated_colors(
        &mut self,
        colors: &[(u32, ConnectorColorState)],
    ) -> Result<(), TtyError> {
        for (connector, color) in colors {
            if !self.colors.contains_key(connector) {
                continue;
            }
            self.write_color(*connector, color)
                .map_err(|source| TtyError::HeadColor {
                    connector: *connector,
                    source,
                })?;
        }
        Ok(())
    }
}

impl KmsSession for KmsDevice {
    fn pause(&mut self) {
        self.paused = true;
        self.master = false;
        self.drm.pause();
        // The way back writes each color with its ramp.
        self.let_ramps_back();
    }

    fn activate(&mut self, colors: &[(u32, ConnectorColorState)]) -> Result<(), TtyError> {
        self.paused = false;
        self.revoke_leases();
        self.drm.activate(true)?;
        tracing::debug!(path = %self.path.display(), after = "activation", "kms state reset");
        self.write_activated_colors(colors)?;
        self.master = true;
        Ok(())
    }

    /// Resets the state `activate` could not (see [`Retry`]). While the seat has the
    /// session paused it touches nothing and fails with `DeviceInactive`.
    fn reset(&mut self, colors: &[(u32, ConnectorColorState)]) -> Result<(), TtyError> {
        let retry = Retry::after_failed_activation(self.paused, self.drm.is_active());
        if retry.is_some() {
            self.revoke_leases();
        }
        match retry {
            None => return Err(DrmError::DeviceInactive.into()),
            Some(Retry::ResetState) => self.drm.reset_state()?,
            Some(Retry::Activate) => self.drm.activate(true)?,
        }
        tracing::debug!(path = %self.path.display(), after = "a failed activation", "kms state reset");
        self.write_activated_colors(colors)?;
        self.master = true;
        Ok(())
    }

    /// The CRTC's mode while its ACTIVE property (on an atomic device) says it is on, and
    /// the link-status of a connector the device writes the color of.
    fn head_state(&self, connector: u32, crtc: u32) -> Result<HeadState, TtyError> {
        let crtc: crtc::Handle = handle(crtc)?;
        let info = self.drm.get_crtc(crtc).map_err(TtyError::Query)?;
        let active = !self.drm.is_atomic()
            || Properties::of(&self.drm, crtc)
                .map_err(TtyError::Query)?
                .get("ACTIVE")
                .is_none_or(|(_, active)| active != 0);
        let mode = info
            .mode()
            .filter(|_| active)
            .map(|mode| mode.size())
            .filter(|&(w, h)| w > 0 && h > 0);
        let link_good = match self.colors.get(&connector) {
            Some((_, writer)) => writer
                .link_good(&DeviceColorKms(self.drm.device_fd()))
                .map_err(TtyError::Query)?,
            None => None,
        };
        Ok(HeadState { link_good, mode })
    }
}

impl ConnectorColors for KmsDevice {
    /// [`ColorApplyError::Inactive`] while the seat has the session paused or the device is
    /// not active.
    fn apply_to(
        &mut self,
        connector: u32,
        state: &ConnectorColorState,
    ) -> Result<ReadBack, ColorApplyError> {
        if self.paused || !self.drm.is_active() {
            return Err(ColorApplyError::Inactive);
        }
        self.write_color(connector, state)
    }

    fn written_on(&self, connector: u32) -> &ConnectorColorState {
        self.colors
            .get(&connector)
            .map_or(&ConnectorColorState::SDR, |(_, writer)| writer.written())
    }

    fn colored(&self) -> Vec<u32> {
        self.colors.keys().copied().collect()
    }
}

impl ConnectorRamps for KmsDevice {
    fn ramp_steps(&self, connector: u32) -> Option<u32> {
        let (_, writer) = self.colors.get(&connector)?;
        writer.ramp_steps()
    }

    fn want_ramp(&mut self, connector: u32, ramp: Option<GammaRamp>) {
        if let Some((_, writer)) = self.colors.get_mut(&connector) {
            writer.want_ramp(ramp);
        }
    }

    fn ramp_due(&self, connector: u32) -> bool {
        self.colors
            .get(&connector)
            .is_some_and(|(_, writer)| writer.ramp_due())
    }

    fn ramp_crtc(&self, connector: u32) -> Option<u32> {
        let (crtc, writer) = self.colors.get(&connector)?;
        writer.has_ramp().then_some(*crtc)
    }

    /// [`RampError::NotNow`] while the seat has the session paused or the device is not
    /// active: Smithay, which refuses its own commits then, does not see this one.
    fn write_ramp(&mut self, connector: u32, commit: RampCommit) -> Result<(), RampError> {
        self.with_ramp_writer(connector, |writer, kms| writer.write_ramp(kms, commit))
    }

    fn take_ramp_refusal(&mut self, connector: u32) -> bool {
        self.colors
            .get_mut(&connector)
            .is_some_and(|(_, writer)| writer.take_ramp_refusal())
    }

    /// As [`write_ramp`](Self::write_ramp).
    fn withdraw_ramp(&mut self, connector: u32) -> Result<(), RampError> {
        self.with_ramp_writer(connector, |writer, kms| writer.withdraw_ramp(kms))
    }

    fn let_ramps_back(&mut self) {
        for (_, writer) in self.colors.values_mut() {
            writer.let_ramp_back();
        }
    }
}

impl Drop for KmsDevice {
    fn drop(&mut self) {
        // No ioctl (B3-05): the seat may have paused the device, which is then not to be
        // used; the kernel destroys the blobs with the fd.
        for (_, writer) in self.colors.values_mut() {
            writer.leave_to_fd_close();
        }
    }
}

/// A property blob made on the KMS device (a configuration's MODE_ID or HDR metadata); the
/// blob is destroyed when this is dropped. Destroying a blob needs no DRM master.
#[derive(Debug)]
pub(crate) struct KmsBlob {
    fd: DrmDeviceFd,
    id: BlobId,
}

impl KmsBlob {
    fn new(fd: &DrmDeviceFd, id: u32) -> Self {
        Self {
            fd: fd.clone(),
            id: BlobId(id),
        }
    }

    pub(crate) fn id(&self) -> BlobId {
        self.id
    }
}

impl Drop for KmsBlob {
    fn drop(&mut self) {
        if let Err(e) = DeviceColorKms(&self.fd).destroy_blob(self.id) {
            tracing::warn!(blob = self.id.0, %e, "cannot destroy a configuration's blob");
        }
    }
}

/// The color commits of the driven connectors, on the KMS device's fd.
struct DeviceColorKms<'a>(&'a DrmDeviceFd);

impl ColorKms for DeviceColorKms<'_> {
    fn create_blob(&mut self, data: &[u8]) -> io::Result<BlobId> {
        let blob = drm_ffi::mode::create_property_blob(self.0.as_fd(), &mut data.to_vec())?;
        Ok(BlobId(blob.blob_id))
    }

    fn destroy_blob(&mut self, blob: BlobId) -> io::Result<()> {
        drm_ffi::mode::destroy_property_blob(self.0.as_fd(), blob.0).map(drop)
    }

    fn commit(&mut self, writes: &[PropertyWrite], mode: CommitMode) -> io::Result<()> {
        self.0
            .atomic_commit(commit_flags(mode), atomic_request(writes)?)
    }

    fn read_value(&self, object: u32, property: u32) -> io::Result<Option<u64>> {
        let (mut properties, mut values) = (Vec::new(), Vec::new());
        drm_ffi::mode::get_properties(
            self.0.as_fd(),
            object,
            drm_ffi::DRM_MODE_OBJECT_ANY,
            Some(&mut properties),
            Some(&mut values),
        )?;
        Ok(properties
            .iter()
            .zip(values)
            .find_map(|(&id, value)| (id == property).then_some(value)))
    }
}

/// The flags of a commit made as `mode`. A color's allows a modeset (i915 modesets for every
/// change of a connector's color state), and blocks without an event, which Smithay would
/// take for its own flip. A gamma ramp's allows none, nor does its test; its flip's event is
/// the app's to expect (the clock and the presenter count it as one of theirs).
fn commit_flags(mode: CommitMode) -> AtomicCommitFlags {
    let mut flags = match mode {
        CommitMode::Flip => AtomicCommitFlags::NONBLOCK | AtomicCommitFlags::PAGE_FLIP_EVENT,
        CommitMode::Test | CommitMode::Blocking | CommitMode::AtOnce | CommitMode::TestRamp => {
            AtomicCommitFlags::empty()
        }
    };
    flags.set(AtomicCommitFlags::TEST_ONLY, mode.is_test());
    flags.set(AtomicCommitFlags::ALLOW_MODESET, mode.allows_modeset());
    flags
}

/// The atomic request of `writes` (drm-rs groups them by object); `InvalidInput` for an
/// object or property id 0, which KMS never hands out.
pub(super) fn atomic_request(writes: &[PropertyWrite]) -> io::Result<AtomicModeReq> {
    let id = |id| -> io::Result<RawResourceHandle> {
        control::from_u32(id).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))
    };
    let mut request = AtomicModeReq::new();
    for w in writes {
        let property: property::Handle = id(w.property)?.into();
        request.add_raw_property(id(w.object)?, property, w.value);
    }
    Ok(request)
}

/// The color properties of `connector` and `crtc`, by name, as KMS shows them; logs them
/// with the connector's Broadcast RGB and max bpc.
fn color_properties(
    dev: &impl ControlDevice,
    connector: connector::Handle,
    crtc: crtc::Handle,
) -> io::Result<ColorProperties> {
    let on_connector = Properties::of(dev, connector)?;
    let on_crtc = Properties::of(dev, crtc)?;
    let id = |properties: &Properties, name| {
        properties
            .get(name)
            .map(|(info, _)| u32::from(info.handle()))
    };
    let enum_of = |name| {
        on_connector
            .get(name)
            .map(|(info, value)| (u32::from(info.handle()), enum_entries(info), value))
    };
    let colorspace = enum_of("Colorspace").and_then(|(id, entries, _)| {
        ColorspaceProperty::from_enum(id, entries.iter().map(|(n, v)| (n.as_slice(), *v)))
    });
    let link_status = enum_of("link-status").and_then(|(id, entries, _)| {
        LinkStatusProperty::from_enum(id, entries.iter().map(|(n, v)| (n.as_slice(), *v)))
    });
    let broadcast_rgb = enum_of("Broadcast RGB").and_then(|(_, entries, value)| {
        entries
            .into_iter()
            .find(|&(_, v)| v == value)
            .map(|(name, _)| String::from_utf8_lossy(&name).into_owned())
    });
    let properties = ColorProperties {
        connector: connector.into(),
        crtc: crtc.into(),
        colorspace,
        hdr_output_metadata: id(&on_connector, "HDR_OUTPUT_METADATA"),
        max_bpc: id(&on_connector, "max bpc"),
        gamma_lut: id(&on_crtc, "GAMMA_LUT"),
        gamma_steps: on_crtc
            .get("GAMMA_LUT_SIZE")
            .and_then(|(_, steps)| u32::try_from(steps).ok())
            .filter(|&steps| steps > 0),
        degamma_lut: id(&on_crtc, "DEGAMMA_LUT"),
        ctm: id(&on_crtc, "CTM"),
        link_status,
        vrr_enabled: id(&on_crtc, "VRR_ENABLED"),
    };
    tracing::info!(
        colorspace = properties.colorspace.is_some(),
        bt2020_rgb = properties
            .colorspace
            .is_some_and(|c| c.bt2020_rgb.is_some()),
        hdr_output_metadata = properties.hdr_output_metadata.is_some(),
        max_bpc = on_connector.get("max bpc").map(|(_, value)| value),
        gamma_steps = properties.gamma_steps,
        broadcast_rgb = broadcast_rgb.as_deref(),
        "color properties"
    );
    Ok(properties)
}

/// The entries (name, value) of an enum property; none for a property of another type.
fn enum_entries(info: &property::Info) -> Vec<(Vec<u8>, u64)> {
    match info.value_type() {
        property::ValueType::Enum(values) => values
            .values()
            .1
            .iter()
            .map(|entry| (entry.name().to_bytes().to_vec(), entry.value()))
            .collect(),
        _ => Vec::new(),
    }
}

/// How [`KmsSession::reset`] retries a failed activation.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Retry {
    /// The device is marked active but was not reset (under logind: the seat had not made
    /// this process the DRM master again): `DrmDevice::reset_state` again.
    ResetState,
    /// The device is not marked active (a privileged fd whose activation could not take
    /// the DRM master): `DrmDevice::activate(true)` again, which resets it.
    Activate,
}

impl Retry {
    /// The retry for a device Smithay marks `device_active`; none while the seat has the
    /// session paused (`seat_paused`), since activating the device then would mark it
    /// active and the seat's next activation would not turn the other outputs off.
    fn after_failed_activation(seat_paused: bool, device_active: bool) -> Option<Self> {
        match (seat_paused, device_active) {
            (true, _) => None,
            (false, true) => Some(Self::ResetState),
            (false, false) => Some(Self::Activate),
        }
    }
}

/// Whether a new surface on `crtc` would take the plane
/// [`fencing_supported`](KmsDevice::fencing_supported) reads (`fenced`): Smithay takes the
/// first of its primary planes for the CRTC (`smithay`) that no other surface has claimed,
/// and a `KmsDevice` makes one surface.
fn surface_plane_is_fenced(
    crtc: crtc::Handle,
    fenced: Option<plane::Handle>,
    smithay: Option<plane::Handle>,
) -> Result<(), DrmError> {
    match smithay {
        None => Err(DrmError::NoPlane),
        Some(plane) if Some(plane) == fenced => Ok(()),
        Some(plane) => Err(DrmError::PlaneNotCompatible(crtc, plane)),
    }
}

/// The KMS handle with the id `id` (the facts carry ids as `u32`).
fn handle<H: From<RawResourceHandle>>(id: u32) -> Result<H, TtyError> {
    control::from_u32(id)
        .ok_or_else(|| TtyError::Query(io::Error::from(io::ErrorKind::InvalidInput)))
}

/// The first of `modes` (a connector's modes as KMS reports them now) with the size and the
/// refresh of `wanted` (whether either is preferred does not matter).
fn mode_like(modes: &[DrmMode], wanted: &ModeFacts) -> Option<DrmMode> {
    let key = |m: &ModeFacts| (m.width, m.height, m.refresh_mhz);
    modes
        .iter()
        .copied()
        .find(|&mode| key(&ModeFacts::from(mode)) == key(wanted))
}

/// The mode `choice` drives among `modes` (its connector's modes as KMS reports them now),
/// if it is still the mode chosen from `facts` (the connectors when the device was opened).
fn chosen_mode(
    modes: &[DrmMode],
    facts: &[ConnectorFacts],
    choice: &OutputChoice,
) -> Option<DrmMode> {
    let chosen = facts
        .iter()
        .find(|c| c.id == choice.connector)?
        .modes
        .get(choice.mode)?;
    modes
        .get(choice.mode)
        .copied()
        .filter(|&mode| ModeFacts::from(mode) == *chosen)
}

#[cfg(test)]
mod tests {
    use rustix::fs::{MemfdFlags, memfd_create};
    use smithay::reexports::drm::control::ModeTypeFlags;
    use smithay::reexports::rustix::io::Errno;

    use super::*;
    use crate::testkit::fake_tty::FakeSeat;

    #[test]
    fn a_device_the_seat_refuses_is_an_open_error_naming_the_path() {
        let mut seat = FakeSeat::new();

        let refused = KmsDevice::open(
            &mut seat,
            Path::new("fake/card1"),
            StartState::AllOff,
            &Census::default(),
        )
        .err()
        .expect("the seat has nothing to hand out");

        assert!(
            matches!(
                &refused,
                TtyError::Open { path, source: SeatError::FailedToOpenDevice(Errno::NOENT) }
                    if path == Path::new("fake/card1")
            ),
            "{refused:?}"
        );
        assert!(
            refused
                .to_string()
                .starts_with("cannot open fake/card1 through the seat: "),
            "{refused}"
        );
    }

    /// A file that is no KMS device fails where the connectors are read, which is before
    /// `DrmDevice::new` (it would fail with a Smithay error) turns every output off.
    #[test]
    fn the_connectors_are_read_before_the_drm_device_is_made() {
        for start in [StartState::AllOff, StartState::Unchanged] {
            let mut seat = FakeSeat::new();
            seat.hand_out(memfd_create("not-a-kms-device", MemfdFlags::CLOEXEC).unwrap());

            let refused = KmsDevice::open(
                &mut seat,
                Path::new("fake/card1"),
                start,
                &Census::default(),
            )
            .err()
            .expect("a memfd is no KMS device");

            assert!(
                matches!(refused, TtyError::Query(_)),
                "{start:?}: {refused:?}"
            );
            assert_eq!(seat.opened(), [PathBuf::from("fake/card1")]);
        }
    }

    /// A drm-rs mode of `width`x`height` with the timings of `(clock kHz, htotal, vtotal)`.
    fn mode(
        (width, height): (u16, u16),
        (clock, htotal, vtotal): (u32, u16, u16),
        preferred: bool,
    ) -> DrmMode {
        let type_ = if preferred {
            drm_ffi::DRM_MODE_TYPE_PREFERRED | drm_ffi::DRM_MODE_TYPE_DRIVER
        } else {
            drm_ffi::DRM_MODE_TYPE_DRIVER
        };
        DrmMode::from(drm_ffi::drm_mode_modeinfo {
            clock,
            hdisplay: width,
            htotal,
            vdisplay: height,
            vtotal,
            type_,
            ..Default::default()
        })
    }

    /// DP-2's modes on this machine (drm_info, 2026-09-30): 4K at 60 Hz (preferred), 144 Hz
    /// and 30 Hz.
    fn dp2_modes() -> Vec<DrmMode> {
        vec![
            mode((3840, 2160), (594_000, 4400, 2250), true),
            mode((3840, 2160), (1_281_580, 4000, 2225), false),
            mode((3840, 2160), (297_000, 4400, 2250), false),
        ]
    }

    fn dp2_facts(modes: &[DrmMode]) -> ConnectorFacts {
        ConnectorFacts {
            id: 521,
            name: "DP-2".into(),
            connected: true,
            modes: modes.iter().map(|&m| ModeFacts::from(m)).collect(),
            possible_crtcs: vec![151, 269, 387, 505],
            current_crtc: Some(151),
            size_mm: (0, 0),
            non_desktop: false,
        }
    }

    fn dp2_choice(mode: usize) -> OutputChoice {
        OutputChoice {
            connector: 521,
            name: "DP-2".into(),
            mode,
            crtc: 151,
            crtc_was_current: true,
            left_off: vec![],
        }
    }

    #[test]
    fn the_chosen_mode_is_driven_while_kms_still_reports_it() {
        let modes = dp2_modes();
        let facts = [dp2_facts(&modes)];

        let driven = chosen_mode(&modes, &facts, &dp2_choice(1)).expect("the 144 Hz mode");

        assert_eq!(ModeFacts::from(driven), facts[0].modes[1]);
        assert!(!driven.mode_type().contains(ModeTypeFlags::PREFERRED));
    }

    #[test]
    fn a_mode_kms_no_longer_reports_where_it_was_chosen_is_not_driven() {
        let modes = dp2_modes();
        let facts = [dp2_facts(&modes)];
        let reordered = [modes[1], modes[0], modes[2]];

        assert_eq!(chosen_mode(&reordered, &facts, &dp2_choice(0)), None);
        assert_eq!(chosen_mode(&modes[..1], &facts, &dp2_choice(2)), None);
    }

    #[test]
    fn a_choice_outside_the_facts_has_no_mode() {
        let modes = dp2_modes();
        let facts = [dp2_facts(&modes)];
        let elsewhere = OutputChoice {
            connector: 544,
            ..dp2_choice(0)
        };

        assert_eq!(chosen_mode(&modes, &facts, &elsewhere), None);
        assert_eq!(chosen_mode(&modes, &facts, &dp2_choice(3)), None);
    }

    /// A head is driven in the first mode KMS reports of its size and refresh, wherever KMS
    /// lists it now and whichever is preferred.
    #[test]
    fn a_heads_mode_is_the_first_of_its_size_and_refresh() {
        let modes = dp2_modes();
        let fast = ModeFacts {
            preferred: true,
            ..ModeFacts::from(modes[1])
        };
        let reordered = [modes[2], modes[1], modes[0], modes[1]];
        let elsewhere = ModeFacts {
            refresh_mhz: fast.refresh_mhz + 1,
            ..fast
        };

        assert_eq!(mode_like(&modes, &fast), Some(modes[1]));
        assert_eq!(mode_like(&reordered, &fast), Some(modes[1]));
        assert_eq!(
            mode_like(&reordered, &ModeFacts::from(modes[0])),
            Some(modes[0])
        );
        assert_eq!(mode_like(&modes, &elsewhere), None);
        assert_eq!(mode_like(&[], &fast), None);
    }

    /// Under logind an activation marks the device active even when its reset fails.
    #[test]
    fn a_device_marked_active_is_reset_again() {
        assert_eq!(
            Retry::after_failed_activation(false, true),
            Some(Retry::ResetState)
        );
    }

    /// With a privileged fd an activation that cannot take the DRM master leaves the
    /// device inactive, and `reset_state` would refuse it.
    #[test]
    fn a_device_left_inactive_is_activated_again() {
        assert_eq!(
            Retry::after_failed_activation(false, false),
            Some(Retry::Activate)
        );
    }

    /// Activating a paused device would mark it active, and the seat's next activation
    /// would then not turn the other outputs off.
    #[test]
    fn nothing_is_retried_while_the_seat_has_the_session_paused() {
        for device_active in [false, true] {
            assert_eq!(
                Retry::after_failed_activation(true, device_active),
                None,
                "{device_active}"
            );
        }
    }

    fn plane(id: u32) -> plane::Handle {
        control::from_u32(id).unwrap()
    }

    #[test]
    fn a_surface_is_made_on_the_plane_whose_fencing_was_read() {
        let crtc = control::from_u32(CRTC).unwrap();

        assert!(surface_plane_is_fenced(crtc, Some(plane(35)), Some(plane(35))).is_ok());
    }

    /// Checked before the surface exists: a surface dropped while the device is active
    /// turns its CRTC off, which `--tty-check` must not.
    #[test]
    fn no_surface_is_made_on_a_plane_other_than_the_fenced_one() {
        let crtc = control::from_u32(CRTC).unwrap();

        for fenced in [Some(plane(35)), None] {
            let refused = surface_plane_is_fenced(crtc, fenced, Some(plane(36))).unwrap_err();

            assert!(
                matches!(refused, DrmError::PlaneNotCompatible(c, p) if c == crtc && p == plane(36)),
                "{fenced:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn no_surface_is_made_on_a_crtc_without_a_primary_plane() {
        let crtc = control::from_u32(CRTC).unwrap();

        for fenced in [Some(plane(35)), None] {
            let refused = surface_plane_is_fenced(crtc, fenced, None).unwrap_err();

            assert!(
                matches!(refused, DrmError::NoPlane),
                "{fenced:?}: {refused:?}"
            );
        }
    }

    #[test]
    fn a_color_test_is_a_test_only_modeset_and_a_write_a_blocking_modeset_without_event() {
        assert_eq!(
            commit_flags(CommitMode::Test),
            AtomicCommitFlags::TEST_ONLY | AtomicCommitFlags::ALLOW_MODESET
        );
        assert_eq!(
            commit_flags(CommitMode::Blocking),
            AtomicCommitFlags::ALLOW_MODESET
        );
    }

    /// A ramp never modesets: KMS refuses one that would need it.
    #[test]
    fn a_ramps_commit_allows_no_modeset() {
        assert_eq!(
            commit_flags(CommitMode::Flip),
            AtomicCommitFlags::NONBLOCK | AtomicCommitFlags::PAGE_FLIP_EVENT
        );
        assert_eq!(commit_flags(CommitMode::AtOnce), AtomicCommitFlags::empty());
        assert_eq!(
            commit_flags(CommitMode::TestRamp),
            AtomicCommitFlags::TEST_ONLY
        );
    }

    const CONNECTOR: u32 = 521;
    const CRTC: u32 = 151;

    #[test]
    fn the_request_holds_every_write() {
        let writes = [
            PropertyWrite {
                object: CONNECTOR,
                property: 528,
                value: 9,
            },
            PropertyWrite {
                object: CONNECTOR,
                property: 8,
                value: 77,
            },
            PropertyWrite {
                object: CRTC,
                property: 29,
                value: 0,
            },
        ];

        let request = atomic_request(&writes).unwrap();

        let mut expected = AtomicModeReq::new();
        for w in writes {
            expected.add_raw_property(
                control::from_u32(w.object).unwrap(),
                control::from_u32(w.property).unwrap(),
                w.value,
            );
        }
        assert_eq!(format!("{request:?}"), format!("{expected:?}"));
    }

    /// KMS ids are never 0: such a write is refused before any ioctl.
    #[test]
    fn a_write_to_object_or_property_0_is_refused() {
        for (object, property) in [(0, 528), (CONNECTOR, 0)] {
            let refused = atomic_request(&[PropertyWrite {
                object,
                property,
                value: 0,
            }])
            .unwrap_err();

            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput);
        }
    }
}
