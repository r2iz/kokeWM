// SPDX-License-Identifier: GPL-3.0-or-later
//! The end state of a prepared output configuration as one atomic request (m5a-plan 4.8,
//! ADR-028 決定 19): which property of which KMS object to write, by the property table
//! below, so that one TEST_ONLY | ALLOW_MODESET commit tests the whole device. Pure: KMS
//! ids and values in ([`DeviceSnapshot`], [`EndState`]), writes out ([`AtomicPlan`]).
//!
//! The table (m5a-plan 4.8; "required" fails with [`PlanError::MissingProperty`] where the
//! object lacks it):
//!
//! | object | property | in the plan |
//! |---|---|---|
//! | connector lit | CRTC_ID | its CRTC (required) |
//! | connector lit | Colorspace, HDR_OUTPUT_METADATA, max bpc, link-status | the head's color, as the color writer writes it (`color::request::color_request`: a lacking property only for the SDR default; link-status Good) |
//! | connector not lit, on a CRTC now (off, or a clone's leftover) | CRTC_ID | 0 |
//! | connector | anything else (content type, scaling mode, Broadcast RGB, ...) | not written: kept |
//! | CRTC lit | ACTIVE, MODE_ID | 1 and the prepared mode blob (required) |
//! | CRTC lit | VRR_ENABLED | the head's desired VRR; lacking it, only VRR off |
//! | CRTC lit | GAMMA_LUT, DEGAMMA_LUT, CTM | 0 (no blob), as the color writer leaves them |
//! | CRTC not lit, active or with a mode now | ACTIVE, MODE_ID | 0 |
//! | primary lit | FB_ID, CRTC_ID, SRC_*, CRTC_* | the prepared FB over the whole mode (required) |
//! | primary lit | rotation, alpha, pixel blend mode | rotate-0, opaque, Pre-multiplied (where it has them) |
//! | primary lit | zpos, FB_DAMAGE_CLIPS, IN_FENCE_FD | not written |
//! | any other plane enabled now (cursor, overlay, another CRTC's primary) | FB_ID, CRTC_ID | 0 (required) |
//! | a kept head's connector, CRTC and the planes on that CRTC now | anything | not written: kept |
//! | an object leased to a client (`super::lease`) | anything | not written: the snapshot leaves it out |
//!
//! [`cleared`] is the request that clears what is leased, before a client gets it and once it
//! gave it back.
//!
//! A connector or primary plane that cannot drive its CRTC (`possible_crtcs`), a plane that
//! is no primary, and two heads (lit or kept) on one connector, CRTC or plane are refused
//! before any TEST.

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the configuration TEST (m5a-plan X1) plans with it"
    )
)]

use std::collections::BTreeMap;

use super::color::Colorspace;
use super::color::request::{
    BlobId, ColorProperties, ColorRequestError, ColorspaceProperty, LinkStatusProperty,
    PropertyWrite, color_request,
};
use super::lease::LeasedHead;

/// One property of a KMS object as KMS shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Property {
    pub(crate) id: u32,
    pub(crate) value: u64,
    /// An enum property's entries (name, value), or a bitmask property's (name, bit).
    pub(crate) entries: Vec<(String, u64)>,
}

impl Property {
    /// The value (or bit) of the entry `name`.
    pub(crate) fn entry(&self, name: &str) -> Option<u64> {
        self.entries
            .iter()
            .find_map(|(entry, value)| (entry == name).then_some(*value))
    }
}

/// A KMS object's properties, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ObjectProperties(BTreeMap<String, Property>);

impl ObjectProperties {
    /// No property.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// These properties and `name` (id `id`) at `value`.
    pub(crate) fn with(self, name: &str, id: u32, value: u64) -> Self {
        self.with_entries(name, id, value, &[])
    }

    /// These properties and the enum or bitmask property `name` with `entries`.
    pub(crate) fn with_entries(
        mut self,
        name: &str,
        id: u32,
        value: u64,
        entries: &[(&str, u64)],
    ) -> Self {
        let entries = entries.iter().map(|&(n, v)| (n.to_owned(), v)).collect();
        self.0
            .insert(name.to_owned(), Property { id, value, entries });
        self
    }

    /// The property `name`.
    pub(crate) fn get(&self, name: &str) -> Option<&Property> {
        self.0.get(name)
    }

    /// The current value of `name`; 0 for a property the object lacks.
    pub(crate) fn value(&self, name: &str) -> u64 {
        self.get(name).map_or(0, |p| p.value)
    }

    /// Sets the property of id `id` to `value`; false if the object has none of that id.
    pub(crate) fn set(&mut self, id: u32, value: u64) -> bool {
        match self.0.values_mut().find(|p| p.id == id) {
            Some(property) => {
                property.value = value;
                true
            }
            None => false,
        }
    }
}

/// A plane's type property.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlaneKind {
    Primary,
    Overlay,
    Cursor,
}

/// A connector as KMS shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConnectorState {
    /// The CRTCs its encoders can drive.
    pub(crate) possible_crtcs: Vec<u32>,
    pub(crate) properties: ObjectProperties,
}

/// A plane as KMS shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlaneState {
    pub(crate) kind: PlaneKind,
    pub(crate) possible_crtcs: Vec<u32>,
    pub(crate) properties: ObjectProperties,
}

/// What a KMS device shows now: its connectors, CRTCs and planes with their properties'
/// ids and current values (m5a-plan 4.8's property map and device state), by object id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeviceSnapshot {
    pub(crate) connectors: BTreeMap<u32, ConnectorState>,
    pub(crate) crtcs: BTreeMap<u32, ObjectProperties>,
    pub(crate) planes: BTreeMap<u32, PlaneState>,
}

/// A connector color state as the plan writes it: the metadata as its prepared blob.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeadColor {
    pub(crate) colorspace: Colorspace,
    pub(crate) metadata_blob: Option<BlobId>,
    pub(crate) max_bpc: u8,
}

impl HeadColor {
    /// The SDR default (`ConnectorColorState::SDR`).
    pub(crate) const SDR: Self = Self {
        colorspace: Colorspace::Default,
        metadata_blob: None,
        max_bpc: 8,
    };
}

/// A head lit in a configuration's end state, with what its preparation made.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LitHead {
    pub(crate) connector: u32,
    pub(crate) crtc: u32,
    /// The primary plane the head's chain scans out from.
    pub(crate) primary: u32,
    /// The prepared first buffer's framebuffer.
    pub(crate) fb: u32,
    pub(crate) mode_blob: BlobId,
    /// The mode's size, which the framebuffer covers.
    pub(crate) size: (u32, u32),
    pub(crate) color: HeadColor,
    /// The desired VRR (m5a-plan V-E14).
    pub(crate) vrr: bool,
}

/// A head a configuration leaves as it is: driven on its CRTC as now, by a chain that goes on
/// (its mode, color, VRR and planes are what the device shows).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct KeptHead {
    pub(crate) connector: u32,
    pub(crate) crtc: u32,
}

/// A configuration's end state: the heads lit and the heads kept as they are; every other
/// connector, CRTC and plane off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct EndState {
    pub(crate) heads: Vec<LitHead>,
    pub(crate) kept: Vec<KeptHead>,
}

/// The writes of one atomic request, ordered by object and property, each once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AtomicPlan(Vec<PropertyWrite>);

impl AtomicPlan {
    /// The writes, ordered by object, then property.
    pub(crate) fn writes(&self) -> &[PropertyWrite] {
        &self.0
    }

    /// A plan of `writes` as they are, for tests that hand a fake device a request no
    /// end state plans.
    #[cfg(test)]
    pub(crate) fn from_writes(writes: Vec<PropertyWrite>) -> Self {
        Self(writes)
    }
}

/// Why an end state cannot be planned (before any TEST).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PlanError {
    /// The device has no such connector, CRTC or plane.
    #[error("the device has no object {0}")]
    UnknownObject(u32),
    /// The object lacks a property the plan has to write.
    #[error("object {object} has no {property} property")]
    MissingProperty { object: u32, property: &'static str },
    /// The connector or plane cannot drive the CRTC.
    #[error("object {object} cannot drive CRTC {crtc}")]
    Incompatible { object: u32, crtc: u32 },
    /// The plane is not a primary plane.
    #[error("plane {0} is not a primary plane")]
    NotPrimary(u32),
    /// Two heads take one connector, CRTC or plane.
    #[error("two heads take object {0}")]
    Shared(u32),
    /// The connector cannot take the head's color.
    #[error("connector {connector}: {source}")]
    Color {
        connector: u32,
        source: ColorRequestError,
    },
}

/// The atomic request that puts `end` on the device `now` shows (see the module
/// documentation).
pub(crate) fn plan(end: &EndState, now: &DeviceSnapshot) -> Result<AtomicPlan, PlanError> {
    let mut writes = Vec::new();
    let mut taken = std::collections::BTreeSet::new();
    for head in &end.heads {
        for object in [head.connector, head.crtc, head.primary] {
            if !taken.insert(object) {
                return Err(PlanError::Shared(object));
            }
        }
        writes.extend(light(head, now)?);
    }
    for kept in &end.kept {
        if !now.connectors.contains_key(&kept.connector) {
            return Err(PlanError::UnknownObject(kept.connector));
        }
        if !now.crtcs.contains_key(&kept.crtc) {
            return Err(PlanError::UnknownObject(kept.crtc));
        }
        let crtc = u64::from(kept.crtc);
        let on_it = now
            .planes
            .iter()
            .filter(|(_, plane)| plane.properties.value("CRTC_ID") == crtc)
            .map(|(&id, _)| id);
        for object in [kept.connector, kept.crtc].into_iter().chain(on_it) {
            if !taken.insert(object) {
                return Err(PlanError::Shared(object));
            }
        }
    }
    let lit = |object: u32| taken.contains(&object);
    for (&id, connector) in &now.connectors {
        if !lit(id) && connector.properties.value("CRTC_ID") != 0 {
            writes.push(write(id, &connector.properties, "CRTC_ID", 0)?);
        }
    }
    for (&id, crtc) in &now.crtcs {
        if !lit(id) && (crtc.value("ACTIVE") != 0 || crtc.value("MODE_ID") != 0) {
            writes.push(write(id, crtc, "ACTIVE", 0)?);
            writes.push(write(id, crtc, "MODE_ID", 0)?);
        }
    }
    for (&id, plane) in &now.planes {
        let on = plane.properties.value("FB_ID") != 0 || plane.properties.value("CRTC_ID") != 0;
        if !lit(id) && on {
            writes.push(write(id, &plane.properties, "FB_ID", 0)?);
            writes.push(write(id, &plane.properties, "CRTC_ID", 0)?);
        }
    }
    writes.sort_by_key(|w| (w.object, w.property));
    writes.dedup();
    Ok(AtomicPlan(writes))
}

/// The atomic request that leaves nothing on `heads`, about to be leased, of what the device
/// `now` shows there: the connectors off their CRTCs with the default colorimetry and no HDR
/// metadata, the CRTCs off without LUTs, CTM and VRR, the planes off. A connector's max bpc
/// stays: it is a limit alone, whose default is the driver's own. None if nothing is left. An
/// object that is gone (the connector of a dock) needs nothing.
pub(crate) fn cleared(heads: &[LeasedHead], now: &DeviceSnapshot) -> Option<AtomicPlan> {
    cleared_objects(heads.iter().flat_map(LeasedHead::objects), now)
}

/// [`cleared`] for `heads` whose lease is over. A connector the desktop drives again, with a
/// CRTC of its own, is left alone: only the lease's CRTCs are still to be turned off.
pub(crate) fn cleared_after_lease(
    heads: &[LeasedHead],
    now: &DeviceSnapshot,
) -> Option<AtomicPlan> {
    let driven_again = |object: u32| {
        let connector = now.connectors.get(&object);
        let crtc = connector.map_or(0, |c| c.properties.value("CRTC_ID"));
        crtc != 0 && heads.iter().all(|head| u64::from(head.crtc) != crtc)
    };
    let objects = heads.iter().flat_map(LeasedHead::objects);
    cleared_objects(objects.filter(|&object| !driven_again(object)), now)
}

/// The part of [`cleared`] that takes the planes of `heads` off, which needs no modeset.
pub(crate) fn planes_off(heads: &[LeasedHead], now: &DeviceSnapshot) -> Option<AtomicPlan> {
    let planes = heads
        .iter()
        .flat_map(|head| [head.primary].into_iter().chain(head.cursor));
    cleared_objects(planes, now)
}

fn cleared_objects(objects: impl Iterator<Item = u32>, now: &DeviceSnapshot) -> Option<AtomicPlan> {
    const OF_CONNECTOR: &[&str] = &["CRTC_ID", "HDR_OUTPUT_METADATA", COLORSPACE];
    const COLORSPACE: &str = "Colorspace";
    const OF_CRTC: &[&str] = &[
        "ACTIVE",
        "MODE_ID",
        "VRR_ENABLED",
        "GAMMA_LUT",
        "DEGAMMA_LUT",
        "CTM",
    ];
    const OF_PLANE: &[&str] = &["FB_ID", "CRTC_ID"];
    let mut writes = Vec::new();
    for object in objects {
        let (properties, set) = if let Some(connector) = now.connectors.get(&object) {
            (&connector.properties, OF_CONNECTOR)
        } else if let Some(crtc) = now.crtcs.get(&object) {
            (crtc, OF_CRTC)
        } else if let Some(plane) = now.planes.get(&object) {
            (&plane.properties, OF_PLANE)
        } else {
            continue;
        };
        writes.extend(set.iter().filter_map(|&name| {
            let property = properties.get(name)?;
            let value = if name == COLORSPACE {
                property.entry("Default")?
            } else {
                0
            };
            (property.value != value).then_some(PropertyWrite {
                object,
                property: property.id,
                value,
            })
        }));
    }
    writes.sort_by_key(|w| (w.object, w.property));
    (!writes.is_empty()).then_some(AtomicPlan(writes))
}

/// The writes that light `head` on its connector, CRTC and primary plane.
fn light(head: &LitHead, now: &DeviceSnapshot) -> Result<Vec<PropertyWrite>, PlanError> {
    let connector = now
        .connectors
        .get(&head.connector)
        .ok_or(PlanError::UnknownObject(head.connector))?;
    let crtc = now
        .crtcs
        .get(&head.crtc)
        .ok_or(PlanError::UnknownObject(head.crtc))?;
    let primary = now
        .planes
        .get(&head.primary)
        .ok_or(PlanError::UnknownObject(head.primary))?;
    if !connector.possible_crtcs.contains(&head.crtc) {
        return Err(PlanError::Incompatible {
            object: head.connector,
            crtc: head.crtc,
        });
    }
    if primary.kind != PlaneKind::Primary {
        return Err(PlanError::NotPrimary(head.primary));
    }
    if !primary.possible_crtcs.contains(&head.crtc) {
        return Err(PlanError::Incompatible {
            object: head.primary,
            crtc: head.crtc,
        });
    }

    let (on_connector, on_crtc, on_primary) = (&connector.properties, crtc, &primary.properties);
    let crtc_id = u64::from(head.crtc);
    let mut writes = vec![write(head.connector, on_connector, "CRTC_ID", crtc_id)?];
    let color = color_request(
        &color_properties(head, on_connector, on_crtc),
        head.color.colorspace,
        head.color.metadata_blob,
        head.color.max_bpc,
    )
    .map_err(|source| PlanError::Color {
        connector: head.connector,
        source,
    })?;
    writes.extend(color);

    writes.push(write(head.crtc, on_crtc, "ACTIVE", 1)?);
    writes.push(write(
        head.crtc,
        on_crtc,
        "MODE_ID",
        u64::from(head.mode_blob.0),
    )?);
    match on_crtc.get("VRR_ENABLED") {
        Some(vrr) => writes.push(PropertyWrite {
            object: head.crtc,
            property: vrr.id,
            value: u64::from(head.vrr),
        }),
        None if head.vrr => {
            return Err(PlanError::MissingProperty {
                object: head.crtc,
                property: "VRR_ENABLED",
            });
        }
        None => {}
    }

    let (width, height) = (u64::from(head.size.0), u64::from(head.size.1));
    for (name, value) in [
        ("FB_ID", u64::from(head.fb)),
        ("CRTC_ID", crtc_id),
        ("SRC_X", 0),
        ("SRC_Y", 0),
        ("SRC_W", width << 16),
        ("SRC_H", height << 16),
        ("CRTC_X", 0),
        ("CRTC_Y", 0),
        ("CRTC_W", width),
        ("CRTC_H", height),
    ] {
        writes.push(write(head.primary, on_primary, name, value)?);
    }
    let optional = [
        on_primary.get("rotation").and_then(|p| {
            Some((
                p.id,
                1u64.checked_shl(u32::try_from(p.entry("rotate-0")?).ok()?)?,
            ))
        }),
        on_primary.get("alpha").map(|p| (p.id, OPAQUE)),
        on_primary
            .get("pixel blend mode")
            .and_then(|p| Some((p.id, p.entry("Pre-multiplied")?))),
    ];
    writes.extend(
        optional
            .into_iter()
            .flatten()
            .map(|(property, value)| PropertyWrite {
                object: head.primary,
                property,
                value,
            }),
    );
    Ok(writes)
}

/// A plane's alpha property at opaque (its range's maximum, drm_blend.c).
const OPAQUE: u64 = 0xffff;

/// The color properties of `head`'s connector and CRTC, as the color writer has them.
fn color_properties(
    head: &LitHead,
    on_connector: &ObjectProperties,
    on_crtc: &ObjectProperties,
) -> ColorProperties {
    let id = |properties: &ObjectProperties, name| properties.get(name).map(|p| p.id);
    fn entries(p: &Property) -> Vec<(&[u8], u64)> {
        p.entries
            .iter()
            .map(|(name, value)| (name.as_bytes(), *value))
            .collect()
    }
    ColorProperties {
        connector: head.connector,
        crtc: head.crtc,
        colorspace: on_connector
            .get("Colorspace")
            .and_then(|p| ColorspaceProperty::from_enum(p.id, entries(p))),
        hdr_output_metadata: id(on_connector, "HDR_OUTPUT_METADATA"),
        max_bpc: id(on_connector, "max bpc"),
        dcp_panel: on_connector.get("notch").is_some()
            && on_connector.value("PQ_REFERENCE_LUMINANCE") > 0,
        gamma_lut: id(on_crtc, "GAMMA_LUT"),
        degamma_lut: id(on_crtc, "DEGAMMA_LUT"),
        ctm: id(on_crtc, "CTM"),
        link_status: on_connector
            .get("link-status")
            .and_then(|p| LinkStatusProperty::from_enum(p.id, entries(p))),
        vrr_enabled: id(on_crtc, "VRR_ENABLED"),
    }
}

/// The write of `value` to the property `name` of `object`, which has to have it.
fn write(
    object: u32,
    properties: &ObjectProperties,
    name: &'static str,
    value: u64,
) -> Result<PropertyWrite, PlanError> {
    let property = properties.get(name).ok_or(PlanError::MissingProperty {
        object,
        property: name,
    })?;
    Ok(PropertyWrite {
        object,
        property: property.id,
        value,
    })
}

#[cfg(test)]
mod tests;
