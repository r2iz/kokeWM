// SPDX-License-Identifier: GPL-3.0-or-later
//! Facts from a recorded `drm_info -j` dump, such as the one the agent recorded read-only
//! while the desktop was the DRM master (`target/tmp-stage4-plan/drm_info.json`).
//!
//! The dump has no connector type ids, so a connector's name counts the connectors of its
//! type in resource order ("DP-2" is the second DisplayPort connector). That is how the
//! kernel numbers the connectors a driver registers at probe time; connectors added later
//! (DP MST) could break it, and a device read names them from the kernel's own ids.

use serde_json::Value as Json;

use super::{
    Connector, Crtc, KmsFacts, ModeFacts, Plane, PlaneKind, Properties, Property, PropertyKind,
};

#[derive(Debug, thiserror::Error)]
pub(crate) enum RecordedError {
    #[error("the dump is not JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the dump has no node {wanted} (it has {found:?})")]
    NoNode { wanted: String, found: Vec<String> },
    #[error("the dump lacks {0}")]
    Missing(String),
}

/// The facts of `node` (such as "/dev/dri/card1") in the `drm_info -j` output `json`.
pub(crate) fn parse_drm_info(json: &str, node: &str) -> Result<KmsFacts, RecordedError> {
    let root: Json = serde_json::from_str(json)?;
    let Some(dump) = root.get(node) else {
        let found = root
            .as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default();
        return Err(RecordedError::NoNode {
            wanted: node.to_owned(),
            found,
        });
    };
    let driver = text(
        field(field(dump, "driver", node)?, "name", "driver")?,
        "driver.name",
    )?;
    let encoders = array(dump, "encoders", node)?;
    let crtcs = array(dump, "crtcs", node)?
        .iter()
        .map(|c| {
            Ok(Crtc {
                id: number(c, "id", "crtc")?,
                properties: properties(c, "crtc")?,
            })
        })
        .collect::<Result<Vec<_>, RecordedError>>()?;

    let mut seen_of_type: Vec<(u64, u32)> = Vec::new();
    let mut connectors = Vec::new();
    for c in array(dump, "connectors", node)? {
        let kind: u64 = number(c, "type", "connector")?;
        let index = match seen_of_type.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => {
                *n += 1;
                *n
            }
            None => {
                seen_of_type.push((kind, 1));
                1
            }
        };
        let interface = u32::try_from(kind)
            .map(drm::control::connector::Interface::from)
            .map_err(|_| RecordedError::Missing(format!("a valid connector type (got {kind})")))?;
        let mut possible_crtcs = 0;
        for encoder_id in array(c, "encoders", "connector")? {
            let id = encoder_id
                .as_u64()
                .ok_or_else(|| RecordedError::Missing("connector.encoders ids".into()))?;
            if let Some(encoder) = encoders
                .iter()
                .find(|e| e.get("id").and_then(Json::as_u64) == Some(id))
            {
                possible_crtcs |= number::<u32>(encoder, "possible_crtcs", "encoder")?;
            }
        }
        let properties = properties(c, "connector")?;
        let crtc = match properties.get("CRTC_ID") {
            Some(p) => u32::try_from(p.value).ok().filter(|&id| id != 0),
            None => {
                let encoder_id: u64 = number(c, "encoder_id", "connector")?;
                encoders
                    .iter()
                    .find(|e| e.get("id").and_then(Json::as_u64) == Some(encoder_id))
                    .and_then(|e| e.get("crtc_id").and_then(Json::as_u64))
                    .and_then(|id| u32::try_from(id).ok())
                    .filter(|&id| id != 0)
            }
        };
        connectors.push(Connector {
            id: number(c, "id", "connector")?,
            name: format!("{}-{index}", interface.as_str()),
            connected: number::<u64>(c, "status", "connector")? == 1,
            possible_crtcs,
            crtc,
            modes: array(c, "modes", "connector")?
                .iter()
                .map(mode)
                .collect::<Result<_, _>>()?,
            properties,
        });
    }

    let planes = array(dump, "planes", node)?
        .iter()
        .map(|p| {
            let properties = properties(p, "plane")?;
            let kind = match properties.get("type").and_then(|t| t.enum_name(t.value)) {
                Some("Primary") => PlaneKind::Primary,
                Some("Cursor") => PlaneKind::Cursor,
                _ => PlaneKind::Overlay,
            };
            let crtc: u32 = number(p, "crtc_id", "plane")?;
            Ok(Plane {
                id: number(p, "id", "plane")?,
                kind,
                possible_crtcs: number(p, "possible_crtcs", "plane")?,
                crtc: (crtc != 0).then_some(crtc),
                properties,
            })
        })
        .collect::<Result<Vec<_>, RecordedError>>()?;

    Ok(KmsFacts {
        driver,
        connectors,
        crtcs,
        planes,
    })
}

fn field<'j>(object: &'j Json, key: &str, context: &str) -> Result<&'j Json, RecordedError> {
    object
        .get(key)
        .ok_or_else(|| RecordedError::Missing(format!("{context}.{key}")))
}

fn array<'j>(object: &'j Json, key: &str, context: &str) -> Result<&'j Vec<Json>, RecordedError> {
    field(object, key, context)?
        .as_array()
        .ok_or_else(|| RecordedError::Missing(format!("{context}.{key} as a list")))
}

fn number<T: TryFrom<u64>>(object: &Json, key: &str, context: &str) -> Result<T, RecordedError> {
    field(object, key, context)?
        .as_u64()
        .and_then(|n| T::try_from(n).ok())
        .ok_or_else(|| RecordedError::Missing(format!("{context}.{key} as a number in range")))
}

fn text(value: &Json, context: &str) -> Result<String, RecordedError> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| RecordedError::Missing(format!("{context} as text")))
}

fn mode(m: &Json) -> Result<ModeFacts, RecordedError> {
    Ok(ModeFacts {
        name: text(field(m, "name", "mode")?, "mode.name")?,
        clock: number(m, "clock", "mode")?,
        hdisplay: number(m, "hdisplay", "mode")?,
        hsync_start: number(m, "hsync_start", "mode")?,
        hsync_end: number(m, "hsync_end", "mode")?,
        htotal: number(m, "htotal", "mode")?,
        hskew: number(m, "hskew", "mode")?,
        vdisplay: number(m, "vdisplay", "mode")?,
        vsync_start: number(m, "vsync_start", "mode")?,
        vsync_end: number(m, "vsync_end", "mode")?,
        vtotal: number(m, "vtotal", "mode")?,
        vscan: number(m, "vscan", "mode")?,
        vrefresh: number(m, "vrefresh", "mode")?,
        flags: number(m, "flags", "mode")?,
        kind: number(m, "type", "mode")?,
    })
}

/// drm_info's "type" of a property: DRM_MODE_PROP_RANGE, ENUM, BLOB, BITMASK, and the
/// extended OBJECT and SIGNED_RANGE.
const RANGE: u64 = 1 << 1;
const ENUM: u64 = 1 << 3;
const BLOB: u64 = 1 << 4;
const BITMASK: u64 = 1 << 5;
const OBJECT: u64 = 1 << 6;
const SIGNED_RANGE: u64 = 2 << 6;

fn properties(object: &Json, context: &str) -> Result<Properties, RecordedError> {
    let map = field(object, "properties", context)?
        .as_object()
        .ok_or_else(|| RecordedError::Missing(format!("{context}.properties as a map")))?;
    let mut read = Vec::new();
    for (name, p) in map {
        let spec = p.get("spec");
        let entries = || -> Result<Vec<(String, u64)>, RecordedError> {
            spec.and_then(Json::as_array)
                .ok_or_else(|| RecordedError::Missing(format!("{context}.{name}.spec")))?
                .iter()
                .map(|e| {
                    Ok((
                        text(field(e, "name", name)?, name)?,
                        number(e, "value", name)?,
                    ))
                })
                .collect()
        };
        let bound = |key: &str| spec.and_then(|s| s.get(key));
        let kind = match number::<u64>(p, "type", name)? {
            RANGE => PropertyKind::Range {
                min: bound("min").and_then(Json::as_u64).unwrap_or(0),
                max: bound("max").and_then(Json::as_u64).unwrap_or(u64::MAX),
            },
            SIGNED_RANGE => PropertyKind::SignedRange {
                min: bound("min").and_then(Json::as_i64).unwrap_or(i64::MIN),
                max: bound("max").and_then(Json::as_i64).unwrap_or(i64::MAX),
            },
            ENUM => PropertyKind::Enum(entries()?),
            BITMASK => PropertyKind::Bitmask(entries()?),
            BLOB => PropertyKind::Blob,
            OBJECT => PropertyKind::Object,
            _ => PropertyKind::Unknown,
        };
        read.push(Property {
            id: number(p, "id", name)?,
            name: name.clone(),
            value: number(p, "raw_value", name)?,
            kind,
            blob: None,
        });
    }
    Ok(Properties::new(read))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::recorded_card1;

    fn connector<'f>(facts: &'f KmsFacts, name: &str) -> &'f Connector {
        facts
            .connectors
            .iter()
            .find(|c| c.name == name)
            .expect(name)
    }

    #[test]
    fn the_dump_names_dp2_hdmi_a_2_and_dp4_as_the_connected_connectors() {
        let facts = recorded_card1();
        assert_eq!(facts.driver, "i915");
        let names: Vec<_> = facts
            .connectors
            .iter()
            .map(|c| (c.id, c.name.as_str(), c.connected))
            .collect();
        assert_eq!(
            names,
            [
                (508, "DP-1", false),
                (521, "DP-2", true),
                (530, "HDMI-A-1", false),
                (536, "DP-3", false),
                (544, "HDMI-A-2", true),
                (548, "DP-4", true),
                (556, "HDMI-A-3", false),
            ]
        );
    }

    #[test]
    fn dp2_carries_its_crtc_modes_and_color_properties() {
        let facts = recorded_card1();
        let dp2 = connector(&facts, "DP-2");
        assert_eq!(dp2.crtc, Some(151));
        assert_eq!(dp2.possible_crtcs, 0b1111);
        assert_eq!(dp2.modes.len(), 36);
        assert!(dp2.modes[0].preferred());
        assert_eq!(dp2.modes[0].to_string(), "3840x2160@60.000");
        assert_eq!(dp2.modes[0].htotal, 4400);

        let colorspace = dp2.properties.get("Colorspace").unwrap();
        assert_eq!((colorspace.id, colorspace.value), (528, 0));
        assert_eq!(colorspace.enum_value("BT2020_RGB"), Some(9));
        let metadata = dp2.properties.get("HDR_OUTPUT_METADATA").unwrap();
        assert_eq!(
            (metadata.id, metadata.value, &metadata.kind),
            (8, 0, &PropertyKind::Blob)
        );
        let bpc = dp2.properties.get("max bpc").unwrap();
        assert_eq!(
            (bpc.id, bpc.value, &bpc.kind),
            (527, 8, &PropertyKind::Range { min: 6, max: 12 })
        );
        assert_eq!(dp2.properties.get("CRTC_ID").unwrap().id, 21);
        assert_eq!(
            dp2.properties.get("Broadcast RGB").unwrap().enum_name(0),
            Some("Automatic")
        );
        assert_eq!(dp2.properties.get("EDID").unwrap().blob, None);
    }

    #[test]
    fn crtcs_and_planes_keep_resource_order_and_masks() {
        let facts = recorded_card1();
        let crtcs: Vec<_> = facts.crtcs.iter().map(|c| c.id).collect();
        assert_eq!(crtcs, [151, 269, 387, 505]);
        assert_eq!(
            facts
                .crtc(151)
                .unwrap()
                .properties
                .get("MODE_ID")
                .unwrap()
                .id,
            24
        );
        assert_eq!(
            facts
                .crtc(151)
                .unwrap()
                .properties
                .get("ACTIVE")
                .unwrap()
                .value,
            1
        );
        assert_eq!(facts.planes.len(), 24);
        let p35 = facts.planes.iter().find(|p| p.id == 35).unwrap();
        assert_eq!(
            (p35.kind, p35.possible_crtcs, p35.crtc),
            (PlaneKind::Primary, 1, Some(151))
        );
        assert_eq!(p35.properties.get("FB_ID").unwrap().id, 18);
        assert_eq!(
            p35.properties.get("CRTC_X").unwrap().kind,
            PropertyKind::SignedRange {
                min: i64::from(i32::MIN),
                max: i64::from(i32::MAX)
            }
        );
        let p145 = facts.planes.iter().find(|p| p.id == 145).unwrap();
        assert_eq!(p145.kind, PlaneKind::Cursor);
        let p389 = facts.planes.iter().find(|p| p.id == 389).unwrap();
        assert_eq!(
            (p389.kind, p389.possible_crtcs, p389.crtc),
            (PlaneKind::Primary, 8, None)
        );
    }

    #[test]
    fn a_node_the_dump_lacks_lists_the_recorded_ones() {
        let json = include_str!("../../fixtures/drm_info.json");
        match parse_drm_info(json, "/dev/dri/card0") {
            Err(RecordedError::NoNode { wanted, found }) => {
                assert_eq!(wanted, "/dev/dri/card0");
                assert_eq!(found, ["/dev/dri/card1"]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_dump_without_connectors_names_what_it_lacks() {
        let json =
            r#"{"/dev/dri/card1": {"driver": {"name": "i915"}, "encoders": [], "crtcs": []}}"#;
        match parse_drm_info(json, "/dev/dri/card1") {
            Err(RecordedError::Missing(what)) => assert!(what.contains("connectors"), "{what}"),
            other => panic!("{other:?}"),
        }
    }
}
