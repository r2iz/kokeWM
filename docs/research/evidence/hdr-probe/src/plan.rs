// SPDX-License-Identifier: GPL-3.0-or-later
//! The probe's requests (plan 4, steps 5–9), built from the facts alone so that --dry-run
//! prints exactly what a run sends:
//!
//! - the baseline: the mode on the CRTC with VRR off (when the CRTC has VRR_ENABLED: on a
//!   static image a VRR pipe runs at the panel's lowest refresh, which can flicker and
//!   confound the blanking to be observed; the restore leaves VRR to the desktop, which
//!   writes it on every commit), test image 1 on the primary plane, and the connector in
//!   SDR (Colorspace Default, no HDR_OUTPUT_METADATA, the initial max bpc);
//! - the variants (a) max bpc 10, (b) Colorspace BT2020_RGB, (c) the HDR metadata blob,
//!   (d) b + c and (e) a + b + c, each writing only connector properties;
//! - the flips to test images 2 and 3 (the primary plane's FB_ID only);
//! - the restore of the initial Colorspace, HDR_OUTPUT_METADATA and max bpc;
//! - for --restore-sdr, Colorspace Default and no HDR_OUTPUT_METADATA.

use std::fmt;

use crate::atomic::{AtomicRequest, Object, Value, Write};
use crate::facts::{Connector, KmsFacts, Properties, Property, PropertyKind};
use crate::hdr_metadata::StaticMetadata;
use crate::restore::RESTORE_HINT;
use crate::target::Target;

/// The connector's colorimetry when the probe starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Initial {
    pub(crate) colorspace: u64,
    pub(crate) colorspace_name: String,
    /// The HDR_OUTPUT_METADATA blob id, 0 for none.
    pub(crate) hdr_metadata: u64,
    pub(crate) max_bpc: u64,
    pub(crate) max_bpc_range: (u64, u64),
}

/// One of the five TEST_ONLY variants (a)–(e).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Variant {
    MaxBpc10,
    Bt2020,
    Metadata,
    Bt2020Metadata,
    All,
}

impl Variant {
    pub(crate) const ALL: [Variant; 5] = [
        Variant::MaxBpc10,
        Variant::Bt2020,
        Variant::Metadata,
        Variant::Bt2020Metadata,
        Variant::All,
    ];

    pub(crate) fn letter(self) -> char {
        match self {
            Variant::MaxBpc10 => 'a',
            Variant::Bt2020 => 'b',
            Variant::Metadata => 'c',
            Variant::Bt2020Metadata => 'd',
            Variant::All => 'e',
        }
    }

    pub(crate) fn describe(self) -> &'static str {
        match self {
            Variant::MaxBpc10 => "max bpc 10",
            Variant::Bt2020 => "Colorspace BT2020_RGB",
            Variant::Metadata => "HDR_OUTPUT_METADATA blob",
            Variant::Bt2020Metadata => "BT2020_RGB + metadata",
            Variant::All => "max bpc 10 + BT2020_RGB + metadata",
        }
    }
}

impl fmt::Display for Variant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}) {}", self.letter(), self.describe())
    }
}

/// Everything the probe sends for one target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProbePlan {
    pub(crate) target: Target,
    pub(crate) initial: Initial,
    pub(crate) baseline: AtomicRequest,
    pub(crate) variants: Vec<(Variant, AtomicRequest)>,
    pub(crate) restore: AtomicRequest,
    /// What the HDR_OUTPUT_METADATA blob holds.
    pub(crate) metadata: StaticMetadata,
    /// The primary plane's FB_ID, for the flips.
    fb_id: Write,
}

impl ProbePlan {
    pub(crate) fn variant(&self, variant: Variant) -> &AtomicRequest {
        let index = Variant::ALL.iter().position(|&v| v == variant).unwrap_or(0);
        &self.variants[index].1
    }

    /// A flip of the primary plane to test image `step`.
    pub(crate) fn flip_to(&self, step: u8) -> AtomicRequest {
        let mut flip = AtomicRequest::default();
        flip.set(Write {
            value: Value::Image(step),
            ..self.fb_id.clone()
        });
        flip
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum PlanError {
    #[error("{object} has no property {property}")]
    MissingProperty { object: String, property: String },
    #[error("the facts have no {0}")]
    UnknownObject(String),
    #[error("{property} has no value named {name}")]
    MissingEnumValue { property: String, name: String },
    #[error("{property} cannot be {value} (its range is {min}..={max})")]
    OutOfRange {
        property: String,
        value: u64,
        min: u64,
        max: u64,
    },
    #[error(
        "{connector} does not start in SDR (Colorspace {colorspace}, HDR_OUTPUT_METADATA {metadata}); run {hint} first",
        hint = RESTORE_HINT
    )]
    NotSdr {
        connector: String,
        colorspace: String,
        metadata: String,
    },
}

/// The colorimetry of `connector` now; the probe only starts from SDR.
pub(crate) fn initial_colorimetry(connector: &Connector) -> Result<Initial, PlanError> {
    let label = label(connector);
    let colorspace = property(&label, &connector.properties, "Colorspace")?;
    let metadata = property(&label, &connector.properties, "HDR_OUTPUT_METADATA")?;
    let max_bpc = property(&label, &connector.properties, "max bpc")?;
    let default = enum_value(colorspace, "Default")?;
    if colorspace.value != default || metadata.value != 0 {
        return Err(PlanError::NotSdr {
            connector: connector.name.clone(),
            colorspace: colorspace.shown(),
            metadata: metadata.shown(),
        });
    }
    let max_bpc_range = match max_bpc.kind {
        PropertyKind::Range { min, max } => (min, max),
        _ => (max_bpc.value, max_bpc.value),
    };
    Ok(Initial {
        colorspace: colorspace.value,
        colorspace_name: colorspace
            .enum_name(colorspace.value)
            .unwrap_or_default()
            .to_owned(),
        hdr_metadata: metadata.value,
        max_bpc: max_bpc.value,
        max_bpc_range,
    })
}

/// The requests of a probe of `target`.
pub(crate) fn probe_plan(facts: &KmsFacts, target: Target) -> Result<ProbePlan, PlanError> {
    let connector = facts
        .connectors
        .iter()
        .find(|c| c.id == target.connector)
        .ok_or_else(|| PlanError::UnknownObject(format!("connector {}", target.connector)))?;
    let crtc = facts
        .crtc(target.crtc)
        .ok_or_else(|| PlanError::UnknownObject(format!("crtc {}", target.crtc)))?;
    let plane = facts
        .planes
        .iter()
        .find(|p| p.id == target.plane)
        .ok_or_else(|| PlanError::UnknownObject(format!("plane {}", target.plane)))?;
    let initial = initial_colorimetry(connector)?;

    let on_connector = Setter::new(
        Object::Connector(connector.id),
        label(connector),
        &connector.properties,
    );
    let on_crtc = Setter::new(
        Object::Crtc(crtc.id),
        format!("crtc {}", crtc.id),
        &crtc.properties,
    );
    let on_plane = Setter::new(
        Object::Plane(plane.id),
        format!("plane {}", plane.id),
        &plane.properties,
    );
    let colorspace = property(&on_connector.label, &connector.properties, "Colorspace")?;
    let (width, height) = (
        u64::from(target.mode.hdisplay),
        u64::from(target.mode.vdisplay),
    );
    let crtc_id = u64::from(crtc.id);

    let mut baseline = AtomicRequest::default();
    baseline.set(on_crtc.write("ACTIVE", Value::Raw(1), None)?);
    baseline.set(on_crtc.write("MODE_ID", Value::ModeBlob, Some(target.mode.to_string()))?);
    if crtc.properties.get("VRR_ENABLED").is_some() {
        baseline.set(on_crtc.write("VRR_ENABLED", Value::Raw(0), Some("off".to_owned()))?);
    }
    baseline.set(on_connector.write("CRTC_ID", Value::Raw(crtc_id), None)?);
    baseline.set(on_plane.write("FB_ID", Value::Image(1), None)?);
    baseline.set(on_plane.write("CRTC_ID", Value::Raw(crtc_id), None)?);
    for (name, value, meaning) in [
        ("SRC_X", 0, None),
        ("SRC_Y", 0, None),
        ("SRC_W", width << 16, Some(format!("{width}.0"))),
        ("SRC_H", height << 16, Some(format!("{height}.0"))),
        ("CRTC_X", 0, None),
        ("CRTC_Y", 0, None),
        ("CRTC_W", width, None),
        ("CRTC_H", height, None),
    ] {
        baseline.set(on_plane.write(name, Value::Raw(value), meaning)?);
    }
    let sdr = sdr_default(connector)?;
    let restore = sdr.with(&single(on_connector.write(
        "max bpc",
        Value::Raw(initial.max_bpc),
        None,
    )?));
    let baseline = baseline.with(&restore);

    let max_bpc = property(&on_connector.label, &connector.properties, "max bpc")?;
    if let PropertyKind::Range { min, max } = max_bpc.kind
        && !(min..=max).contains(&MAX_BPC_HDR)
    {
        return Err(PlanError::OutOfRange {
            property: max_bpc.name.clone(),
            value: MAX_BPC_HDR,
            min,
            max,
        });
    }
    let a = single(on_connector.write("max bpc", Value::Raw(MAX_BPC_HDR), None)?);
    let b = single(on_connector.write(
        "Colorspace",
        Value::Raw(enum_value(colorspace, "BT2020_RGB")?),
        Some("BT2020_RGB".to_owned()),
    )?);
    let c = single(on_connector.write("HDR_OUTPUT_METADATA", Value::HdrBlob, None)?);
    let variants = vec![
        (Variant::MaxBpc10, a.clone()),
        (Variant::Bt2020, b.clone()),
        (Variant::Metadata, c.clone()),
        (Variant::Bt2020Metadata, b.with(&c)),
        (Variant::All, a.with(&b).with(&c)),
    ];
    let fb_id = on_plane.write("FB_ID", Value::Image(1), None)?;
    Ok(ProbePlan {
        target,
        initial,
        baseline,
        variants,
        restore,
        metadata: StaticMetadata::probe(),
        fb_id,
    })
}

/// The request of --restore-sdr: Colorspace Default and no HDR_OUTPUT_METADATA.
pub(crate) fn sdr_default(connector: &Connector) -> Result<AtomicRequest, PlanError> {
    let on_connector = Setter::new(
        Object::Connector(connector.id),
        label(connector),
        &connector.properties,
    );
    let colorspace = property(&on_connector.label, &connector.properties, "Colorspace")?;
    let mut request = AtomicRequest::default();
    request.set(on_connector.write(
        "Colorspace",
        Value::Raw(enum_value(colorspace, "Default")?),
        Some("Default".to_owned()),
    )?);
    request.set(on_connector.write(
        "HDR_OUTPUT_METADATA",
        Value::Raw(0),
        Some("none".to_owned()),
    )?);
    Ok(request)
}

/// The max bpc of variants (a) and (e).
const MAX_BPC_HDR: u64 = 10;

fn label(connector: &Connector) -> String {
    format!("connector {} ({})", connector.id, connector.name)
}

fn property<'p>(
    label: &str,
    properties: &'p Properties,
    name: &str,
) -> Result<&'p Property, PlanError> {
    properties
        .get(name)
        .ok_or_else(|| PlanError::MissingProperty {
            object: label.to_owned(),
            property: name.to_owned(),
        })
}

fn enum_value(property: &Property, name: &str) -> Result<u64, PlanError> {
    property
        .enum_value(name)
        .ok_or_else(|| PlanError::MissingEnumValue {
            property: property.name.clone(),
            name: name.to_owned(),
        })
}

fn single(write: Write) -> AtomicRequest {
    let mut request = AtomicRequest::default();
    request.set(write);
    request
}

/// Writes to the properties of one object, found by name.
struct Setter<'p> {
    object: Object,
    label: String,
    properties: &'p Properties,
}

impl<'p> Setter<'p> {
    fn new(object: Object, label: String, properties: &'p Properties) -> Self {
        Self {
            object,
            label,
            properties,
        }
    }

    fn write(&self, name: &str, value: Value, meaning: Option<String>) -> Result<Write, PlanError> {
        let property = property(&self.label, self.properties, name)?;
        Ok(Write {
            object: self.object,
            property: property.name.clone(),
            property_id: property.id,
            value,
            meaning,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::choose_target;
    use crate::testing::recorded_card1;

    fn plan_of(facts: &KmsFacts) -> Result<ProbePlan, PlanError> {
        probe_plan(facts, choose_target(facts, Some("DP-2")).unwrap())
    }

    fn dp2_mut(facts: &mut KmsFacts) -> &mut Connector {
        facts
            .connectors
            .iter_mut()
            .find(|c| c.name == "DP-2")
            .unwrap()
    }

    /// (object, property, value) of each write, in order.
    fn writes(request: &AtomicRequest) -> Vec<(Object, &str, u32, Value)> {
        request
            .writes()
            .iter()
            .map(|w| (w.object, w.property.as_str(), w.property_id, w.value))
            .collect()
    }

    const DP2: Object = Object::Connector(521);
    const CRTC: Object = Object::Crtc(151);
    const PLANE: Object = Object::Plane(35);

    #[test]
    fn the_initial_colorimetry_is_read_from_the_connector() {
        let facts = recorded_card1();
        let dp2 = facts.connectors.iter().find(|c| c.name == "DP-2").unwrap();
        assert_eq!(
            initial_colorimetry(dp2),
            Ok(Initial {
                colorspace: 0,
                colorspace_name: "Default".into(),
                hdr_metadata: 0,
                max_bpc: 8,
                max_bpc_range: (6, 12),
            })
        );
    }

    #[test]
    fn a_connector_that_does_not_start_in_sdr_is_refused() {
        let mut facts = recorded_card1();
        dp2_mut(&mut facts)
            .properties
            .get_mut("Colorspace")
            .unwrap()
            .value = 9;
        assert_eq!(
            plan_of(&facts),
            Err(PlanError::NotSdr {
                connector: "DP-2".into(),
                colorspace: "BT2020_RGB (9)".into(),
                metadata: "none".into()
            })
        );
        let mut facts = recorded_card1();
        dp2_mut(&mut facts)
            .properties
            .get_mut("HDR_OUTPUT_METADATA")
            .unwrap()
            .value = 600;
        assert!(
            matches!(plan_of(&facts), Err(PlanError::NotSdr { metadata, .. }) if metadata == "blob 600")
        );
    }

    #[test]
    fn the_baseline_shows_image_1_in_the_mode_in_sdr_with_the_initial_max_bpc() {
        let plan = plan_of(&recorded_card1()).unwrap();
        assert_eq!(
            writes(&plan.baseline),
            [
                (CRTC, "ACTIVE", 23, Value::Raw(1)),
                (CRTC, "MODE_ID", 24, Value::ModeBlob),
                (CRTC, "VRR_ENABLED", 25, Value::Raw(0)),
                (DP2, "CRTC_ID", 21, Value::Raw(151)),
                (PLANE, "FB_ID", 18, Value::Image(1)),
                (PLANE, "CRTC_ID", 21, Value::Raw(151)),
                (PLANE, "SRC_X", 10, Value::Raw(0)),
                (PLANE, "SRC_Y", 11, Value::Raw(0)),
                (PLANE, "SRC_W", 12, Value::Raw(3840 << 16)),
                (PLANE, "SRC_H", 13, Value::Raw(2160 << 16)),
                (PLANE, "CRTC_X", 14, Value::Raw(0)),
                (PLANE, "CRTC_Y", 15, Value::Raw(0)),
                (PLANE, "CRTC_W", 16, Value::Raw(3840)),
                (PLANE, "CRTC_H", 17, Value::Raw(2160)),
                (DP2, "Colorspace", 528, Value::Raw(0)),
                (DP2, "HDR_OUTPUT_METADATA", 8, Value::Raw(0)),
                (DP2, "max bpc", 527, Value::Raw(8)),
            ]
        );
        let colorspace = plan
            .baseline
            .writes()
            .iter()
            .find(|w| w.property == "Colorspace")
            .unwrap();
        assert_eq!(colorspace.meaning.as_deref(), Some("Default"));
        let mode = plan
            .baseline
            .writes()
            .iter()
            .find(|w| w.property == "MODE_ID")
            .unwrap();
        assert_eq!(mode.meaning.as_deref(), Some("3840x2160@60.000"));
    }

    #[test]
    fn a_crtc_without_vrr_enabled_gets_no_vrr_write() {
        let mut facts = recorded_card1();
        let crtc = facts.crtcs.iter_mut().find(|c| c.id == 151).unwrap();
        crtc.properties.get_mut("VRR_ENABLED").unwrap().name = "gone".into();
        let plan = plan_of(&facts).unwrap();
        assert!(
            plan.baseline.writes().iter().all(|w| w.property_id != 25),
            "{:?}",
            writes(&plan.baseline)
        );
    }

    #[test]
    fn the_variants_a_to_e_write_only_the_connectors_color_properties() {
        let plan = plan_of(&recorded_card1()).unwrap();
        let letters: Vec<char> = plan.variants.iter().map(|(v, _)| v.letter()).collect();
        assert_eq!(letters, ['a', 'b', 'c', 'd', 'e']);
        let bpc = (DP2, "max bpc", 527, Value::Raw(10));
        let bt2020 = (DP2, "Colorspace", 528, Value::Raw(9));
        let metadata = (DP2, "HDR_OUTPUT_METADATA", 8, Value::HdrBlob);
        assert_eq!(writes(plan.variant(Variant::MaxBpc10)), [bpc]);
        assert_eq!(writes(plan.variant(Variant::Bt2020)), [bt2020]);
        assert_eq!(writes(plan.variant(Variant::Metadata)), [metadata]);
        assert_eq!(
            writes(plan.variant(Variant::Bt2020Metadata)),
            [bt2020, metadata]
        );
        assert_eq!(writes(plan.variant(Variant::All)), [bpc, bt2020, metadata]);
    }

    #[test]
    fn bt2020_rgb_is_looked_up_by_name() {
        let mut facts = recorded_card1();
        let colorspace = dp2_mut(&mut facts)
            .properties
            .get_mut("Colorspace")
            .unwrap();
        if let PropertyKind::Enum(entries) = &mut colorspace.kind {
            entries
                .iter_mut()
                .filter(|(n, _)| n == "BT2020_RGB")
                .for_each(|(_, v)| *v = 12);
        }
        let plan = plan_of(&facts).unwrap();
        assert_eq!(
            writes(plan.variant(Variant::Bt2020)),
            [(DP2, "Colorspace", 528, Value::Raw(12))]
        );

        let colorspace = dp2_mut(&mut facts)
            .properties
            .get_mut("Colorspace")
            .unwrap();
        colorspace.kind = PropertyKind::Enum(vec![("Default".into(), 0)]);
        assert_eq!(
            plan_of(&facts),
            Err(PlanError::MissingEnumValue {
                property: "Colorspace".into(),
                name: "BT2020_RGB".into()
            })
        );
    }

    #[test]
    fn max_bpc_10_outside_the_range_is_an_error() {
        let mut facts = recorded_card1();
        dp2_mut(&mut facts)
            .properties
            .get_mut("max bpc")
            .unwrap()
            .kind = PropertyKind::Range { min: 6, max: 8 };
        assert_eq!(
            plan_of(&facts),
            Err(PlanError::OutOfRange {
                property: "max bpc".into(),
                value: 10,
                min: 6,
                max: 8
            })
        );
    }

    #[test]
    fn a_missing_property_names_its_object() {
        let mut facts = recorded_card1();
        dp2_mut(&mut facts).properties = crate::facts::Properties::default();
        assert_eq!(
            plan_of(&facts),
            Err(PlanError::MissingProperty {
                object: "connector 521 (DP-2)".into(),
                property: "Colorspace".into()
            })
        );
    }

    #[test]
    fn the_restore_writes_the_initial_values() {
        let plan = plan_of(&recorded_card1()).unwrap();
        assert_eq!(
            writes(&plan.restore),
            [
                (DP2, "Colorspace", 528, Value::Raw(0)),
                (DP2, "HDR_OUTPUT_METADATA", 8, Value::Raw(0)),
                (DP2, "max bpc", 527, Value::Raw(8)),
            ]
        );
    }

    #[test]
    fn a_flip_changes_only_the_primary_planes_framebuffer() {
        let plan = plan_of(&recorded_card1()).unwrap();
        assert_eq!(
            writes(&plan.flip_to(2)),
            [(PLANE, "FB_ID", 18, Value::Image(2))]
        );
    }

    #[test]
    fn restore_sdr_writes_default_colorspace_and_no_metadata() {
        let facts = recorded_card1();
        let dp2 = facts.connectors.iter().find(|c| c.name == "DP-2").unwrap();
        assert_eq!(
            writes(&sdr_default(dp2).unwrap()),
            [
                (DP2, "Colorspace", 528, Value::Raw(0)),
                (DP2, "HDR_OUTPUT_METADATA", 8, Value::Raw(0))
            ]
        );
    }
}
