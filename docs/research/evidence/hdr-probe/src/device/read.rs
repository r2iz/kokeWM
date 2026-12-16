// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads `KmsFacts` from a DRM device: the connectors, encoders, CRTCs, planes and their
//! properties, with the bytes of each connector's EDID and HDR_OUTPUT_METADATA. The atomic
//! client capability must be set first, or the atomic properties (CRTC_ID, ACTIVE, MODE_ID,
//! FB_ID...) do not show.
//!
//! GETCONNECTOR is asked not to force a probe, but that holds only for connectors that
//! already have modes. For one with none, drm-rs 0.14.1 repeats the call with count_modes
//! 0 (the capacity of an empty Vec: drm-ffi 0.9.1 mode.rs:410, :429), and the kernel then
//! probes it whenever the caller is the DRM master (drm_connector.c:3355-3361). So the
//! read-only --dry-run never probes, and a run through the seat probes the empty ports
//! (DDC/AUX on nothing), which can update their status but not the display state.

use std::io;

use drm::control::{self, Device as ControlDevice, ResourceHandle, connector, property};

use super::mode::mode_facts;
use crate::facts::{
    Connector, Crtc, KmsFacts, Plane, PlaneKind, Properties, Property, PropertyKind,
};

/// The connector properties whose blob bytes are read along.
const BLOBS_READ: [&str; 2] = ["EDID", "HDR_OUTPUT_METADATA"];

/// The facts of `dev`.
pub(crate) fn read_facts(dev: &impl ControlDevice) -> io::Result<KmsFacts> {
    let driver = dev.get_driver()?.name().to_string_lossy().into_owned();
    let resources = dev.resource_handles()?;
    let crtc_ids: Vec<u32> = resources.crtcs().iter().map(|&h| h.into()).collect();
    let mask_of = |crtcs: Vec<control::crtc::Handle>| {
        crtcs
            .iter()
            .filter_map(|h| crtc_ids.iter().position(|&id| id == u32::from(*h)))
            .fold(0u32, |mask, i| mask | 1 << i)
    };

    let mut crtcs = Vec::new();
    for &handle in resources.crtcs() {
        crtcs.push(Crtc {
            id: handle.into(),
            properties: properties(dev, handle, &[])?,
        });
    }

    let mut connectors = Vec::new();
    for &handle in resources.connectors() {
        let info = dev.get_connector(handle, false)?;
        let mut possible = 0;
        for &encoder in info.encoders() {
            possible |= mask_of(resources.filter_crtcs(dev.get_encoder(encoder)?.possible_crtcs()));
        }
        let properties = properties(dev, handle, &BLOBS_READ)?;
        let crtc = match properties.get("CRTC_ID") {
            Some(p) => u32::try_from(p.value).ok().filter(|&id| id != 0),
            None => match info.current_encoder() {
                Some(encoder) => dev.get_encoder(encoder)?.crtc().map(u32::from),
                None => None,
            },
        };
        connectors.push(Connector {
            id: handle.into(),
            name: format!("{}-{}", info.interface().as_str(), info.interface_id()),
            connected: info.state() == connector::State::Connected,
            possible_crtcs: possible,
            crtc,
            modes: info
                .modes()
                .iter()
                .map(|&m| mode_facts(&m.into()))
                .collect(),
            properties,
        });
    }

    let mut planes = Vec::new();
    for handle in dev.plane_handles()? {
        let info = dev.get_plane(handle)?;
        let properties = properties(dev, handle, &[])?;
        let kind = match properties.get("type").and_then(|p| p.enum_name(p.value)) {
            Some("Primary") => PlaneKind::Primary,
            Some("Cursor") => PlaneKind::Cursor,
            _ => PlaneKind::Overlay,
        };
        planes.push(Plane {
            id: handle.into(),
            kind,
            possible_crtcs: mask_of(resources.filter_crtcs(info.possible_crtcs())),
            crtc: info.crtc().map(u32::from),
            properties,
        });
    }

    Ok(KmsFacts {
        driver,
        connectors,
        crtcs,
        planes,
    })
}

/// The properties of `handle`, with the bytes of the non-empty blobs named in `blobs`.
fn properties<H: ResourceHandle>(
    dev: &impl ControlDevice,
    handle: H,
    blobs: &[&str],
) -> io::Result<Properties> {
    let mut read = Vec::new();
    for (&id, &value) in dev.get_properties(handle)?.iter() {
        let info = dev.get_property(id)?;
        let name = info.name().to_string_lossy().into_owned();
        let blob = if blobs.contains(&name.as_str()) && value != 0 {
            Some(dev.get_property_blob(value)?)
        } else {
            None
        };
        read.push(Property {
            id: id.into(),
            name,
            value,
            kind: kind(info.value_type()),
            blob,
        });
    }
    Ok(Properties::new(read))
}

fn kind(value_type: property::ValueType) -> PropertyKind {
    use property::ValueType as T;
    match value_type {
        T::Boolean => PropertyKind::Range { min: 0, max: 1 },
        T::UnsignedRange(min, max) => PropertyKind::Range { min, max },
        T::SignedRange(min, max) => PropertyKind::SignedRange { min, max },
        T::Enum(values) => {
            let (_, entries) = values.values();
            PropertyKind::Enum(
                entries
                    .iter()
                    .map(|e| (e.name().to_string_lossy().into_owned(), e.value()))
                    .collect(),
            )
        }
        T::Bitmask => PropertyKind::Bitmask(Vec::new()),
        T::Blob => PropertyKind::Blob,
        T::Object
        | T::CRTC
        | T::Connector
        | T::Encoder
        | T::Framebuffer
        | T::Plane
        | T::Property => PropertyKind::Object,
        T::Unknown => PropertyKind::Unknown,
    }
}
