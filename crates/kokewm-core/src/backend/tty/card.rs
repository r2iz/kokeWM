// SPDX-License-Identifier: GPL-3.0-or-later
//! Read-only facts of a primary node: its connectors, the CRTC each is on, and whether KMS
//! takes an IN_FENCE_FD for a CRTC's frames. `kms` reads them through the seat's device;
//! the agent's probe reads them from a card opened without the seat while the desktop is
//! the DRM master. Nothing here commits KMS state or changes what an output shows.

use std::io;

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::output::Mode as OutputMode;
use smithay::reexports::drm::DriverCapability;
use smithay::reexports::drm::control::{
    self, Device as ControlDevice, Mode as DrmMode, ModeTypeFlags, PlaneType, ResourceHandle,
    ResourceHandles, connector, crtc, encoder, plane, property,
};

use super::output_choice::{ConnectorFacts, ModeFacts, connector_name};

/// A primary node opened read-only without the seat: no Smithay DRM type, so no SET_MASTER
/// and no restore on drop. Only the agent's probe opens one.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Card(std::fs::File);

#[cfg(test)]
impl std::os::fd::AsFd for Card {
    fn as_fd(&self) -> std::os::fd::BorrowedFd<'_> {
        self.0.as_fd()
    }
}

#[cfg(test)]
impl smithay::reexports::drm::Device for Card {}

#[cfg(test)]
impl ControlDevice for Card {}

/// A mode as the output uses it: the refresh is Smithay's (`Output`'s mode, from which the
/// pacing takes it), so the log names the rate the output runs at.
impl From<DrmMode> for ModeFacts {
    fn from(mode: DrmMode) -> Self {
        let (width, height) = mode.size();
        Self {
            width,
            height,
            refresh_mhz: u32::try_from(OutputMode::from(mode).refresh).unwrap_or(0),
            preferred: mode.mode_type().contains(ModeTypeFlags::PREFERRED),
        }
    }
}

/// When the device's connectors are being read.
#[derive(Debug, Clone, Copy)]
pub(super) enum ConnectorScan {
    Startup,
    Rescan,
}

impl ConnectorScan {
    fn read(
        self,
        mut read: impl FnMut(bool) -> io::Result<ConnectorReading>,
    ) -> io::Result<ConnectorReading> {
        let cached = read(false)?;
        if cached.wants_probe(self) {
            read(true)
        } else {
            Ok(cached)
        }
    }
}

/// The connectors of `dev` as facts, in resource order, with the CRTC each is on.
pub(super) fn connector_facts(
    dev: &impl ControlDevice,
    scan: ConnectorScan,
) -> io::Result<Vec<ConnectorFacts>> {
    let resources = dev.resource_handles()?;
    resources
        .connectors()
        .iter()
        .map(|&handle| {
            let reading = scan.read(|probe| ConnectorReading::read(dev, handle, probe))?;
            reading.facts(dev, handle, &resources)
        })
        .collect()
}

/// The facts of `connector` of `dev` after the kernel probed it: a detect over DDC or AUX,
/// which may block for a while, and the modes of the monitor it shows listed anew. Only the
/// DRM master's probe takes effect; for another client the kernel only reads the connector
/// (drm_connector.c:3358-3366). `InvalidInput` for the id 0, which KMS never hands out.
pub(crate) fn probed_connector_facts(
    dev: &impl ControlDevice,
    connector: u32,
) -> io::Result<ConnectorFacts> {
    let handle =
        control::from_u32(connector).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let resources = dev.resource_handles()?;
    ConnectorReading::read(dev, handle, true)?.facts(dev, handle, &resources)
}

/// One connector as GETCONNECTOR read it.
///
/// The kernel probes a connector (a detect over DDC or AUX, and its modes listed anew) when
/// the DRM master asks for its modes with a zero count, and only reads it for other clients
/// (drm_connector.c:3355-3366). drm-rs's `get_connector` asks a connector that lists no
/// modes that way even without `force_probe`, so it probed every disconnected connector at
/// every read: about 0.7 s of the master's loop at each hotplug, wake and activation while
/// the AV amplifier was connected (S6a, 2026-10-07), and 10 ms while it was not. A reading
/// asks with room for a mode, and probes only when told to. Every GETCONNECTOR of the TTY
/// backend that reads all connectors goes through it: these facts, and the snapshot of the
/// configuration TEST (`device_test`).
pub(super) struct ConnectorReading {
    info: drm_ffi::drm_mode_get_connector,
    modes: Vec<DrmMode>,
    encoders: Vec<encoder::Handle>,
}

impl ConnectorReading {
    /// Reads `handle` as the kernel knows it, or after the kernel probed it (`probe`; only
    /// for the DRM master).
    pub(super) fn read(
        dev: &impl ControlDevice,
        handle: connector::Handle,
        probe: bool,
    ) -> io::Result<Self> {
        let mut modes = Vec::with_capacity(1);
        let mut encoders = Vec::new();
        let info = drm_ffi::mode::get_connector(
            dev.as_fd(),
            handle.into(),
            None,
            None,
            Some(&mut modes),
            Some(&mut encoders),
            probe,
        )?;
        Ok(Self {
            info,
            modes: modes.into_iter().map(DrmMode::from).collect(),
            encoders: encoders.into_iter().filter_map(control::from_u32).collect(),
        })
    }

    /// The encoders the connector can use.
    pub(super) fn encoders(&self) -> &[encoder::Handle] {
        &self.encoders
    }

    fn state(&self) -> connector::State {
        connector::State::from(self.info.connection)
    }

    fn connected(&self) -> bool {
        self.state() == connector::State::Connected
    }

    /// Hot-plug detection can update the EDID and size while leaving the previous modes
    /// cached. At startup there is no earlier monitor to compare with. On later scans the
    /// TTY app probes changed monitors separately (`KnownMonitors`, B3-07).
    fn wants_probe(&self, scan: ConnectorScan) -> bool {
        match self.state() {
            connector::State::Connected => {
                matches!(scan, ConnectorScan::Startup) || self.modes.is_empty()
            }
            connector::State::Unknown => self.modes.is_empty(),
            connector::State::Disconnected => false,
        }
    }

    /// The facts of the connector `handle` of `dev` as read, with the CRTCs it can be
    /// on (of `resources`, in resource order) and the one it is on.
    fn facts(
        &self,
        dev: &impl ControlDevice,
        handle: connector::Handle,
        resources: &ResourceHandles,
    ) -> io::Result<ConnectorFacts> {
        let encoders = self
            .encoders
            .iter()
            .map(|&encoder| dev.get_encoder(encoder))
            .collect::<io::Result<Vec<_>>>()?;
        let possible: Vec<crtc::Handle> = encoders
            .iter()
            .flat_map(|encoder| resources.filter_crtcs(encoder.possible_crtcs()))
            .collect();
        let current_crtc = match control::from_u32::<encoder::Handle>(self.info.encoder_id) {
            Some(current) => dev.get_encoder(current)?.crtc(),
            None => None,
        };
        let interface = connector::Interface::from(self.info.connector_type);
        let non_desktop = self.connected()
            && Properties::of(dev, handle)?
                .get("non-desktop")
                .is_some_and(|(_, value)| value != 0);
        Ok(ConnectorFacts {
            id: handle.into(),
            name: connector_name(interface.as_str(), self.info.connector_type_id),
            connected: self.connected(),
            modes: self.modes.iter().map(|&mode| mode.into()).collect(),
            possible_crtcs: resources
                .crtcs()
                .iter()
                .filter(|crtc| possible.contains(crtc))
                .map(|&crtc| crtc.into())
                .collect(),
            current_crtc: current_crtc.map(u32::from),
            size_mm: (self.info.mm_width, self.info.mm_height),
            non_desktop,
        })
    }
}

/// Whether KMS takes an IN_FENCE_FD for the frames of `crtc`: the driver has
/// DRM_CAP_SYNCOBJ and the CRTC's primary plane has the IN_FENCE_FD property. These are
/// Smithay's conditions for fencing besides atomic modesetting
/// (`DrmCompositor::new`, compositor/mod.rs:1194-1206), which the caller knows. `dev` needs
/// the atomic client cap (Smithay's atomic `DrmDevice` sets it): KMS hides IN_FENCE_FD from
/// other clients.
pub(crate) fn in_fence_supported(dev: &impl ControlDevice, crtc: u32) -> io::Result<bool> {
    let crtc =
        control::from_u32(crtc).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    if dev.get_driver_capability(DriverCapability::SyncObj)? == 0 {
        return Ok(false);
    }
    let Some(plane) = primary_plane(dev, crtc)? else {
        return Ok(false);
    };
    Ok(Properties::of(dev, plane)?.get("IN_FENCE_FD").is_some())
}

/// The (fourcc, modifier) pairs the primary plane of `crtc` takes (m5a-plan D4: an output's
/// scanout tranche), from its IN_FORMATS; without the property, its formats with the
/// implicit modifier (as Smithay reads a plane, `DrmSurface::plane_info`). None without a
/// primary plane.
pub(crate) fn primary_plane_formats(dev: &impl ControlDevice, crtc: u32) -> io::Result<FormatSet> {
    let crtc =
        control::from_u32(crtc).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let Some(plane) = primary_plane(dev, crtc)? else {
        return Ok(FormatSet::default());
    };
    let blob = Properties::of(dev, plane)?
        .get("IN_FORMATS")
        .map(|(_, value)| value);
    let pairs = match blob {
        Some(id) if id != 0 => in_formats(&dev.get_property_blob(id)?)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "a malformed IN_FORMATS"))?,
        _ => dev
            .get_plane(plane)?
            .formats()
            .iter()
            .map(|&code| (code, u64::from(Modifier::Invalid)))
            .collect(),
    };
    Ok(pairs
        .into_iter()
        .filter_map(|(code, modifier)| {
            Some(Format {
                code: Fourcc::try_from(code).ok()?,
                modifier: Modifier::from(modifier),
            })
        })
        .collect())
}

/// The (fourcc, modifier) pairs an IN_FORMATS or IN_FORMATS_ASYNC blob (`drm_format_modifier_blob`,
/// include/uapi/drm/drm_mode.h) lists: each modifier with each format of its 64-format
/// window its mask names. `None` if the blob is malformed.
pub(crate) fn in_formats(blob: &[u8]) -> Option<Vec<(u32, u64)>> {
    let bytes = |at: usize, n: usize| blob.get(at..at.checked_add(n)?);
    let u32_at = |at| Some(u32::from_ne_bytes(bytes(at, 4)?.try_into().ok()?));
    let u64_at = |at| Some(u64::from_ne_bytes(bytes(at, 8)?.try_into().ok()?));
    let index_at = |at| usize::try_from(u32_at(at)?).ok();
    if u32_at(0)? != 1 || u32_at(4)? != 0 {
        return None;
    }
    let (count_formats, formats_offset) = (index_at(8)?, index_at(12)?);
    let (count_modifiers, modifiers_offset) = (index_at(16)?, index_at(20)?);
    let formats_end = formats_offset.checked_add(count_formats.checked_mul(4)?)?;
    let modifiers_end = modifiers_offset.checked_add(count_modifiers.checked_mul(24)?)?;
    if formats_offset < 24
        || !formats_offset.is_multiple_of(4)
        || modifiers_offset < 24
        || !modifiers_offset.is_multiple_of(8)
        || formats_end > blob.len()
        || modifiers_end > blob.len()
        || (formats_end > modifiers_offset && modifiers_end > formats_offset)
    {
        return None;
    }
    let formats = blob[formats_offset..formats_end].as_chunks::<4>().0;
    let mut pairs = Vec::new();
    for at in (modifiers_offset..modifiers_end).step_by(24) {
        // struct drm_format_modifier { u64 formats; u32 offset; u32 pad; u64 modifier; }
        let mut mask = u64_at(at)?;
        let offset = index_at(at + 8)?;
        if offset > count_formats || u32_at(at + 12)? != 0 {
            return None;
        }
        let modifier = u64_at(at + 16)?;
        while mask != 0 {
            let index = offset.checked_add(mask.trailing_zeros() as usize)?;
            pairs.push((u32::from_ne_bytes(*formats.get(index)?), modifier));
            mask &= mask - 1;
        }
    }
    Some(pairs)
}

/// The first primary plane that can scan out `crtc`, the one Smithay's `DrmSurface` takes
/// when no other surface has claimed it (`DrmDevice::create_surface`, drm/mod.rs:152-217
/// and drm/device/mod.rs).
pub(super) fn primary_plane(
    dev: &impl ControlDevice,
    crtc: crtc::Handle,
) -> io::Result<Option<plane::Handle>> {
    let resources = dev.resource_handles()?;
    for plane in dev.plane_handles()? {
        let info = dev.get_plane(plane)?;
        if !resources
            .filter_crtcs(info.possible_crtcs())
            .contains(&crtc)
        {
            continue;
        }
        let kind = Properties::of(dev, plane)?
            .get("type")
            .map(|(_, value)| value);
        if kind == Some(PlaneType::Primary as property::RawValue) {
            return Ok(Some(plane));
        }
    }
    Ok(None)
}

/// The properties of a KMS object that KMS shows to this client, with their values.
pub(super) struct Properties(Vec<(property::Info, property::RawValue)>);

impl Properties {
    /// Reads the properties of the KMS object `handle`.
    pub(super) fn of(dev: &impl ControlDevice, handle: impl ResourceHandle) -> io::Result<Self> {
        let values = dev.get_properties(handle)?;
        values
            .iter()
            .map(|(&id, &value)| Ok((dev.get_property(id)?, value)))
            .collect::<io::Result<_>>()
            .map(Self)
    }

    /// The property `name` and its value, if the object has it.
    pub(super) fn get(&self, name: &str) -> Option<(&property::Info, property::RawValue)> {
        self.0
            .iter()
            .find(|(info, _)| info.name().to_bytes() == name.as_bytes())
            .map(|(info, value)| (info, *value))
    }
}

#[cfg(test)]
pub(crate) use tests::in_formats_blob;

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs::{self, File};
    use std::os::fd::AsFd;

    use smithay::backend::allocator::Modifier;
    use smithay::reexports::drm::{ClientCapability, Device as _};
    use smithay::reexports::rustix::io::Errno;

    use super::*;
    use crate::backend::tty::output_choice::choose_output;
    use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC};

    /// The modifiers that `in_formats` (an IN_FORMATS blob, `drm_format_modifier_blob` in
    /// include/uapi/drm/drm_mode.h) lists for `format`; `None` if the blob is malformed.
    fn in_formats_modifiers(blob: &[u8], format: u32) -> Option<Vec<u64>> {
        Some(
            in_formats(blob)?
                .into_iter()
                .filter_map(|(code, modifier)| (code == format).then_some(modifier))
                .collect(),
        )
    }

    /// A `drm_format_modifier_blob` (include/uapi/drm/drm_mode.h) with `formats` and, for
    /// each modifier, the formats (indices) it applies to, all within one 64-format window
    /// that starts at `offset`.
    pub(crate) fn in_formats_blob(formats: &[u32], modifiers: &[(u64, u32, &[u32])]) -> Vec<u8> {
        const HEADER: u32 = 24;
        const MODIFIER: u32 = 24;
        let formats_offset = HEADER;
        let modifiers_offset =
            (formats_offset + 4 * u32::try_from(formats.len()).unwrap()).next_multiple_of(8);
        let mut blob = Vec::new();
        for field in [
            1,
            0,
            u32::try_from(formats.len()).unwrap(),
            formats_offset,
            u32::try_from(modifiers.len()).unwrap(),
            modifiers_offset,
        ] {
            blob.extend(field.to_ne_bytes());
        }
        for format in formats {
            blob.extend(format.to_ne_bytes());
        }
        blob.resize(modifiers_offset as usize, 0);
        for &(modifier, offset, indices) in modifiers {
            let mask = indices.iter().fold(0u64, |m, &i| m | 1 << (i - offset));
            blob.extend(mask.to_ne_bytes());
            blob.extend(offset.to_ne_bytes());
            blob.extend(0u32.to_ne_bytes());
            blob.extend(modifier.to_ne_bytes());
        }
        assert_eq!(
            blob.len(),
            usize::try_from(modifiers_offset + MODIFIER * u32::try_from(modifiers.len()).unwrap())
                .unwrap()
        );
        blob
    }

    const XR24: u32 = u32::from_le_bytes(*b"XR24");
    const AR24: u32 = u32::from_le_bytes(*b"AR24");
    const NV12: u32 = u32::from_le_bytes(*b"NV12");

    /// m5a-plan D4: the pairs of an IN_FORMATS blob, each modifier with the formats its
    /// window's mask names (the window counted from its offset); a malformed blob is none.
    #[test]
    fn in_formats_lists_every_pair_of_the_blob() {
        let blob = in_formats_blob(&[XR24, AR24, NV12], &[(0, 0, &[0, 1, 2]), (9, 0, &[0])]);
        let mut pairs = in_formats(&blob).expect("a blob");
        pairs.sort();
        let mut expected = vec![(XR24, 0), (AR24, 0), (NV12, 0), (XR24, 9)];
        expected.sort();
        assert_eq!(pairs, expected);

        let windowed = in_formats_blob(&[XR24, AR24], &[(9, 1, &[1])]);
        assert_eq!(in_formats(&windowed), Some(vec![(AR24, 9)]));
        assert_eq!(in_formats(&blob[..blob.len() - 1]), None);
        assert_eq!(in_formats(&[]), None);
    }

    #[test]
    fn in_formats_rejects_invalid_headers_tables_and_windows() {
        let blob = in_formats_blob(&[XR24, AR24], &[(0, 0, &[0]), (9, 0, &[1])]);
        for (at, value) in [
            (0, 2u32),      // unknown version
            (4, 1),         // unknown flags
            (8, u32::MAX),  // format count
            (12, 20),       // formats in the header
            (12, 25),       // misaligned formats
            (16, u32::MAX), // modifier count
            (20, 24),       // overlapping tables
            (20, 36),       // misaligned modifiers
            (20, u32::MAX), // out of bounds
            (56, 4),        // bit beyond the last format
            (64, u32::MAX), // second window offset
            (68, 1),        // reserved padding
        ] {
            let mut bad = blob.clone();
            bad.extend([0; 8]);
            bad[at..at + 4].copy_from_slice(&value.to_ne_bytes());
            assert_eq!(in_formats(&bad), None, "field at {at}, value {value}");
        }
        for len in 0..blob.len() {
            assert_eq!(in_formats(&blob[..len]), None, "length {len}");
        }
    }

    #[test]
    fn in_formats_reads_high_bits_and_later_windows_after_padding() {
        let mut formats = [NV12; 67];
        formats[63] = XR24;
        formats[66] = AR24;
        let blob = in_formats_blob(&formats, &[(0, 0, &[63]), (9, 64, &[66])]);
        assert_eq!(in_formats(&blob), Some(vec![(XR24, 0), (AR24, 9)]));
    }

    #[test]
    fn in_formats_lists_the_modifiers_of_a_format() {
        let blob = in_formats_blob(
            &[AR24, XR24, NV12],
            &[
                (0, 0, &[0, 1, 2]),
                (9, 0, &[1]),
                (10, 0, &[0, 1]),
                (12, 0, &[2]),
            ],
        );

        assert_eq!(in_formats_modifiers(&blob, XR24), Some(vec![0, 9, 10]));
        assert_eq!(in_formats_modifiers(&blob, NV12), Some(vec![0, 12]));
        assert_eq!(
            in_formats_modifiers(&blob, u32::from_le_bytes(*b"RG16")),
            Some(vec![])
        );
    }

    #[test]
    fn in_formats_counts_the_window_from_its_offset() {
        let mut formats: Vec<u32> = (0..70).map(|i| 0x1000 + i).collect();
        formats[66] = XR24;
        let blob = in_formats_blob(&formats, &[(9, 64, &[66]), (10, 0, &[2])]);

        assert_eq!(in_formats_modifiers(&blob, XR24), Some(vec![9]));
    }

    #[test]
    fn a_truncated_in_formats_blob_is_rejected() {
        let blob = in_formats_blob(&[XR24], &[(0, 0, &[0])]);

        assert_eq!(in_formats_modifiers(&blob[..blob.len() - 1], XR24), None);
        assert_eq!(in_formats_modifiers(&blob[..10], XR24), None);
        assert_eq!(in_formats_modifiers(&[], XR24), None);
    }

    /// A drm-rs mode with the timings of `(clock kHz, htotal, vtotal, vscan, flags, type)`.
    fn drm_mode(
        (width, height): (u16, u16),
        (clock, htotal, vtotal, vscan, flags, type_): (u32, u16, u16, u16, u32, u32),
    ) -> DrmMode {
        DrmMode::from(drm_ffi::drm_mode_modeinfo {
            clock,
            hdisplay: width,
            htotal,
            vdisplay: height,
            vtotal,
            vscan,
            flags,
            type_,
            ..Default::default()
        })
    }

    /// A reading of a connector in the state `connection` (1 connected, 2 disconnected, 3
    /// unknown) that lists `modes` modes.
    fn reading(connection: u32, modes: usize) -> ConnectorReading {
        ConnectorReading {
            info: drm_ffi::drm_mode_get_connector {
                connection,
                ..Default::default()
            },
            modes: vec![drm_mode((1920, 1080), (148_500, 2200, 1125, 0, 0, 0)); modes],
            encoders: Vec::new(),
        }
    }

    #[test]
    fn startup_replaces_a_cached_mode_list_even_when_the_mode_count_is_unchanged() {
        let fresh = drm_mode((3840, 2160), (594_000, 4400, 2250, 0, 0, 0));
        let result = ConnectorScan::Startup
            .read(|probe| {
                let mut monitor = reading(1, 1);
                if probe {
                    monitor.modes[0] = fresh;
                }
                Ok(monitor)
            })
            .unwrap();

        assert_eq!(result.modes, [fresh]);
    }

    #[test]
    fn startup_uses_the_state_observed_during_the_probe() {
        let result = ConnectorScan::Startup
            .read(|probe| Ok(if probe { reading(2, 0) } else { reading(1, 2) }))
            .unwrap();

        assert!(!result.connected());
        assert!(result.modes.is_empty());
    }

    #[test]
    fn startup_propagates_a_failed_probe_instead_of_using_stale_modes() {
        let result = ConnectorScan::Startup.read(|probe| {
            if probe {
                Err(io::Error::from(io::ErrorKind::NotFound))
            } else {
                Ok(reading(1, 1))
            }
        });
        assert_eq!(result.err().unwrap().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn only_startup_probes_connected_ports_that_already_list_modes() {
        use ConnectorScan::{Rescan, Startup};
        use connector::State::{Connected, Disconnected, Unknown};
        let cached: &[bool] = &[false];
        let probed: &[bool] = &[false, true];
        for (state, modes, startup, rescan) in [
            (Connected, 1, probed, cached),
            (Connected, 0, probed, probed),
            (Disconnected, 0, cached, cached),
            (Disconnected, 1, cached, cached),
            (Unknown, 0, probed, probed),
            (Unknown, 1, cached, cached),
        ] {
            for (scan, expected) in [(Startup, startup), (Rescan, rescan)] {
                let mut calls = Vec::new();
                scan.read(|probe| {
                    calls.push(probe);
                    Ok(reading(state.into(), modes))
                })
                .unwrap();
                assert_eq!(calls, expected, "{scan:?}, {state:?}, {modes} modes");
            }
        }
    }

    /// CP-M5a-3 E3-1: the configuration TEST's snapshot (`device_test`) takes a connector as
    /// its [`ConnectorReading`], never as drm-rs's `get_connector` reads it (which has the
    /// kernel probe one that lists no modes: about 0.7 s at each TEST, ADR-019 決定 6). A
    /// disconnected connector without modes is held with the CRTCs its encoders can drive,
    /// once each and in resource order; an encoder that cannot be read fails the snapshot.
    #[test]
    fn a_snapshot_holds_a_connector_as_its_reading() {
        use crate::backend::tty::atomic_plan::ObjectProperties;
        use crate::backend::tty::device_test::connector_state;

        let crtc = |id: u32| control::from_u32::<crtc::Handle>(id).unwrap();
        let encoder = |id: u32| control::from_u32::<encoder::Handle>(id).unwrap();
        let crtcs = [crtc(31), crtc(32), crtc(33)];
        let mut empty_port = reading(2, 0);
        empty_port.encoders = vec![encoder(41), encoder(42)];
        let encoder_crtcs = |e: encoder::Handle| match u32::from(e) {
            41 => Ok(vec![crtc(33)]),
            42 => Ok(vec![crtc(33), crtc(31)]),
            _ => Err(io::Error::from(io::ErrorKind::NotFound)),
        };

        let state =
            connector_state(&empty_port, &crtcs, encoder_crtcs, ObjectProperties::new()).unwrap();
        assert_eq!(state.possible_crtcs, vec![31, 33]);

        empty_port.encoders.push(encoder(43));
        let unread = connector_state(&empty_port, &crtcs, encoder_crtcs, ObjectProperties::new());
        assert_eq!(unread.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn mode_facts_refresh_matches_smithay_output_mode() {
        const PREFERRED: u32 = drm_ffi::DRM_MODE_TYPE_PREFERRED | drm_ffi::DRM_MODE_TYPE_DRIVER;
        const DRIVER: u32 = drm_ffi::DRM_MODE_TYPE_DRIVER;
        let interlace = drm_ffi::DRM_MODE_FLAG_INTERLACE;
        let dblscan = drm_ffi::DRM_MODE_FLAG_DBLSCAN;
        // (size, timings, the refresh in mHz, preferred): this machine's DP-2 modes (drm_info,
        // 2026-09-30), and interlaced, doublescan and vscan modes.
        let cases = [
            (
                (3840, 2160),
                (594_000, 4400, 2250, 0, 0, PREFERRED),
                60_000,
                true,
            ),
            (
                (3840, 2160),
                (593_407, 4400, 2250, 0, 0, DRIVER),
                59_940,
                false,
            ),
            (
                (3840, 2160),
                (1_398_400, 4000, 2185, 0, 0, DRIVER),
                160_000,
                false,
            ),
            (
                (3840, 2160),
                (1_281_580, 4000, 2225, 0, 0, DRIVER),
                143_998,
                false,
            ),
            (
                (1920, 1080),
                (74_250, 2200, 1125, 0, interlace, DRIVER),
                60_000,
                false,
            ),
            (
                (640, 480),
                (25_175, 800, 525, 0, dblscan, DRIVER),
                29_970,
                false,
            ),
            ((640, 480), (25_175, 800, 525, 2, 0, DRIVER), 29_970, false),
        ];
        for (size, timings, refresh_mhz, preferred) in cases {
            let mode = drm_mode(size, timings);

            let facts = ModeFacts::from(mode);

            let smithay = OutputMode::from(mode);
            assert_eq!(
                i64::from(facts.refresh_mhz),
                i64::from(smithay.refresh),
                "{mode:?}"
            );
            assert_eq!(
                facts,
                ModeFacts {
                    width: size.0,
                    height: size.1,
                    refresh_mhz,
                    preferred
                },
                "{mode:?}"
            );
        }
    }

    /// The agent's read-only check of this machine's card1 (plan 5.4). Run it only while
    /// Wayfire is on screen (VT2): Wayfire is then the DRM master, so opening the card makes
    /// no one master and changes nothing. Never during a user's TTY session.
    /// `KOKEWM_CARD_PROBE=1 cargo test -p kokewm-core --lib -- --ignored --exact
    /// backend::tty::card::tests::card1_facts_choose_dp2_on_its_crtc_with_fencing_and_the_policy_modifiers`
    #[test]
    #[ignore = "opens /dev/dri/card1: only the agent runs it (KOKEWM_CARD_PROBE=1) while Wayfire is on VT2"]
    fn card1_facts_choose_dp2_on_its_crtc_with_fencing_and_the_policy_modifiers() {
        if std::env::var_os("KOKEWM_CARD_PROBE").as_deref() != Some(OsStr::new("1")) {
            eprintln!("skipped: KOKEWM_CARD_PROBE=1 is not set");
            return;
        }
        let active = fs::read_to_string("/sys/class/tty/tty0/active").expect("the active VT");
        assert_eq!(
            active.trim(),
            "tty2",
            "card1 is opened only while Wayfire (VT2) is on screen and the DRM master"
        );
        let card = Card(File::open("/dev/dri/card1").expect("card1 opens read-only"));
        // AUTH_MAGIC is for the DRM master only: EACCES shows that opening made this process
        // no master (a master would get EINVAL: no client has the token 0).
        let auth = drm_ffi::auth::auth_magic_token(card.as_fd(), 0);
        if !matches!(&auth, Err(e) if e.raw_os_error() == Some(Errno::ACCESS.raw_os_error())) {
            drop(card);
            panic!(
                "AUTH_MAGIC was not refused ({auth:?}): this process may have been the DRM master; card1 is closed"
            );
        }
        card.set_client_capability(ClientCapability::Atomic, true)
            .expect("the atomic client cap (IN_FENCE_FD is an atomic property)");

        let facts = connector_facts(&card, ConnectorScan::Rescan).expect("the connector facts");
        let choice = choose_output(&facts, None).expect("an output to drive");
        assert_eq!(choice.name, "DP-2", "{facts:#?}");
        assert!(
            choice.crtc_was_current,
            "DP-2 stays on its CRTC: {choice:?}"
        );
        let dp2 = facts.iter().find(|c| c.id == choice.connector).unwrap();
        assert_eq!(
            dp2.modes[choice.mode],
            ModeFacts {
                width: 3840,
                height: 2160,
                refresh_mhz: 60_000,
                preferred: true
            }
        );
        assert_ne!(
            card.get_driver_capability(DriverCapability::SyncObj)
                .unwrap(),
            0,
            "DRM_CAP_SYNCOBJ"
        );
        assert!(
            in_fence_supported(&card, choice.crtc).unwrap(),
            "IN_FENCE_FD on the primary plane of CRTC {}",
            choice.crtc
        );
        let crtc = control::from_u32(choice.crtc).unwrap();
        let plane = primary_plane(&card, crtc)
            .unwrap()
            .expect("a primary plane");
        let (_, in_formats) = Properties::of(&card, plane)
            .unwrap()
            .get("IN_FORMATS")
            .expect("IN_FORMATS on the primary plane");
        let blob = card.get_property_blob(in_formats).unwrap();
        let xr24 = in_formats_modifiers(&blob, u32::from_le_bytes(*b"XR24"))
            .expect("a well-formed IN_FORMATS blob");
        for (name, modifier) in [
            ("LINEAR", Modifier::Linear),
            ("4_TILED", I915_4_TILED),
            ("RC_CCS", I915_4_TILED_DG2_RC_CCS),
            ("RC_CCS_CC", I915_4_TILED_DG2_RC_CCS_CC),
        ] {
            assert!(
                xr24.contains(&u64::from(modifier)),
                "XR24 {name} on the primary plane: {xr24:#x?}"
            );
        }
    }
}
