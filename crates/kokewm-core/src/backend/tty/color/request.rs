// SPDX-License-Identifier: GPL-3.0-or-later
//! The property writes that put a connector color state on the driven output: the
//! connector's Colorspace, HDR_OUTPUT_METADATA and max bpc, and in the same request its
//! link-status at Good, its CRTC's GAMMA_LUT at the output's gamma ramp or at identity (no
//! blob), and its DEGAMMA_LUT and CTM at identity, for SDR and HDR alike: no one else resets
//! DEGAMMA_LUT and CTM (wlroots 0.20 never writes them). Pure: KMS ids and values in, writes
//! out.

use super::{Colorspace, ConnectorColorState};

/// The id of a KMS property blob.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct BlobId(pub(crate) u32);

/// One property write of an atomic request, by KMS ids.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PropertyWrite {
    /// The connector or CRTC.
    pub(crate) object: u32,
    pub(crate) property: u32,
    pub(crate) value: u64,
}

/// The connector's Colorspace enum property: its id and the values of the names kokeWM
/// writes ("Default", and "BT2020_RGB" if the driver offers it).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct ColorspaceProperty {
    pub(crate) id: u32,
    pub(crate) default: u64,
    pub(crate) bt2020_rgb: Option<u64>,
}

impl ColorspaceProperty {
    /// The Colorspace property `id` whose enum has `entries` (name, value); `None` without a
    /// "Default" entry, which kokeWM could not write back.
    pub(crate) fn from_enum<'a>(
        id: u32,
        entries: impl IntoIterator<Item = (&'a [u8], u64)> + Clone,
    ) -> Option<Self> {
        Some(Self {
            id,
            default: enum_value(entries.clone(), "Default")?,
            bt2020_rgb: enum_value(entries, "BT2020_RGB"),
        })
    }
}

/// The connector's link-status enum property: its id, the value of "Bad", which KMS sets
/// when the link fails to train after a modeset, and of "Good", which a modeset writes to
/// train it again (the kernel never puts it back by itself on an atomic commit, and ignores
/// a write of Bad).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkStatusProperty {
    pub(crate) id: u32,
    pub(crate) good: u64,
    pub(crate) bad: u64,
}

impl LinkStatusProperty {
    /// The link-status property `id` whose enum has `entries` (name, value); `None` without a
    /// "Good" or a "Bad" entry.
    pub(crate) fn from_enum<'a>(
        id: u32,
        entries: impl IntoIterator<Item = (&'a [u8], u64)> + Clone,
    ) -> Option<Self> {
        Some(Self {
            id,
            good: enum_value(entries.clone(), "Good")?,
            bad: enum_value(entries, "Bad")?,
        })
    }
}

/// The value of the entry `name` among an enum property's `entries` (name, value).
fn enum_value<'a>(entries: impl IntoIterator<Item = (&'a [u8], u64)>, name: &str) -> Option<u64> {
    entries
        .into_iter()
        .find_map(|(entry, value)| (entry == name.as_bytes()).then_some(value))
}

/// The color properties of the driven connector and its CRTC, by id; `None` for a property
/// the driver lacks (a Colorspace without "Default" counts as lacking). The CRTC's
/// VRR_ENABLED is not written, only read back after a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ColorProperties {
    pub(crate) connector: u32,
    pub(crate) crtc: u32,
    pub(crate) colorspace: Option<ColorspaceProperty>,
    pub(crate) hdr_output_metadata: Option<u32>,
    pub(crate) max_bpc: Option<u32>,
    pub(crate) gamma_lut: Option<u32>,
    /// The steps of the ramps GAMMA_LUT takes (the CRTC's GAMMA_LUT_SIZE): `None` for a CRTC
    /// that takes no ramp, whose GAMMA_LUT is only ever written as the identity.
    pub(crate) gamma_steps: Option<u32>,
    pub(crate) degamma_lut: Option<u32>,
    pub(crate) ctm: Option<u32>,
    pub(crate) link_status: Option<LinkStatusProperty>,
    /// Smithay writes it; kokeWM reads it for the log.
    pub(crate) vrr_enabled: Option<u32>,
}

impl ColorProperties {
    /// The connector and CRTC without any color property (a device that is not atomic): only
    /// the SDR default can be written, as nothing.
    pub(crate) fn none(connector: u32, crtc: u32) -> Self {
        Self {
            connector,
            crtc,
            colorspace: None,
            hdr_output_metadata: None,
            max_bpc: None,
            gamma_lut: None,
            gamma_steps: None,
            degamma_lut: None,
            ctm: None,
            link_status: None,
            vrr_enabled: None,
        }
    }
}

/// The connector cannot take a color state.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ColorRequestError {
    /// The state needs a connector property the driver lacks.
    #[error("the connector has no {0} property")]
    Missing(&'static str),
    /// The connector's Colorspace offers no BT2020_RGB.
    #[error("the connector's Colorspace has no BT2020_RGB")]
    NoBt2020Rgb,
}

/// The writes that put a connector color state on the connector of `properties`: its
/// `colorspace`, its HDR metadata as the blob `metadata_blob` holds it (`None` for no
/// metadata), its CRTC's gamma ramp as the blob `gamma_blob` holds it (`None` for the
/// identity), its `max_bpc` and link-status Good (KMS trains a link gone bad again only on a
/// modeset with it; while the link is good, KMS ignores the write). A connector property the
/// driver lacks is left out while the value asked for is the SDR default's
/// ([`ConnectorColorState::SDR`], no blob), so the SDR default can always be written; any
/// other value of it fails. A link-status or CRTC property the driver lacks is left out.
pub(crate) fn color_request(
    properties: &ColorProperties,
    colorspace: Colorspace,
    metadata_blob: Option<BlobId>,
    gamma_blob: Option<BlobId>,
    max_bpc: u8,
) -> Result<Vec<PropertyWrite>, ColorRequestError> {
    /// No write for a property the driver lacks, unless the state asks for another value
    /// than the SDR default's.
    fn lacking(name: &'static str, sdr: bool) -> Result<Option<PropertyWrite>, ColorRequestError> {
        if sdr {
            Ok(None)
        } else {
            Err(ColorRequestError::Missing(name))
        }
    }
    let sdr = ConnectorColorState::SDR;
    let on_connector = |property, value| {
        Some(PropertyWrite {
            object: properties.connector,
            property,
            value,
        })
    };
    let colorspace_write = match properties.colorspace {
        Some(p) => on_connector(
            p.id,
            match colorspace {
                Colorspace::Default => p.default,
                Colorspace::Bt2020Rgb => p.bt2020_rgb.ok_or(ColorRequestError::NoBt2020Rgb)?,
            },
        ),
        None => lacking("Colorspace", colorspace == sdr.colorspace)?,
    };
    let metadata_write = match properties.hdr_output_metadata {
        Some(id) => on_connector(id, metadata_blob.map_or(0, |blob| u64::from(blob.0))),
        None => lacking("HDR_OUTPUT_METADATA", metadata_blob.is_none())?,
    };
    let max_bpc_write = match properties.max_bpc {
        Some(id) => on_connector(id, u64::from(max_bpc)),
        None => lacking("max bpc", max_bpc == sdr.max_bpc)?,
    };
    let link_write = properties
        .link_status
        .and_then(|link| on_connector(link.id, link.good));
    let gamma_write = gamma_request(properties, gamma_blob);
    let identity = [properties.degamma_lut, properties.ctm]
        .into_iter()
        .flatten()
        .map(|property| PropertyWrite {
            object: properties.crtc,
            property,
            value: 0,
        });
    let connector_writes = [colorspace_write, metadata_write, max_bpc_write, link_write];
    Ok(connector_writes
        .into_iter()
        .flatten()
        .chain(gamma_write)
        .chain(identity)
        .collect())
}

/// The write that puts the gamma ramp of the blob `gamma_blob` (`None` for the identity) on
/// the CRTC of `properties`; `None` if the driver has no GAMMA_LUT.
pub(crate) fn gamma_request(
    properties: &ColorProperties,
    gamma_blob: Option<BlobId>,
) -> Option<PropertyWrite> {
    properties.gamma_lut.map(|property| PropertyWrite {
        object: properties.crtc,
        property,
        value: gamma_blob.map_or(0, |blob| u64::from(blob.0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONNECTOR: u32 = 521;
    const CRTC: u32 = 151;
    const COLORSPACE: u32 = 528;
    const HDR_OUTPUT_METADATA: u32 = 529;
    const MAX_BPC: u32 = 527;
    const GAMMA_LUT: u32 = 160;
    const DEGAMMA_LUT: u32 = 158;
    const CTM: u32 = 159;
    const LINK_STATUS: u32 = 5;
    /// Colorspace on DP-2 (fixture `drm_info.json`): "Default" is 0, "BT2020_RGB" is 9.
    const BT2020_RGB: u64 = 9;

    /// DP-2 and CRTC 151 with every color property.
    fn dp2() -> ColorProperties {
        ColorProperties {
            connector: CONNECTOR,
            crtc: CRTC,
            colorspace: Some(ColorspaceProperty {
                id: COLORSPACE,
                default: 0,
                bt2020_rgb: Some(BT2020_RGB),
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
            vrr_enabled: Some(25),
        }
    }

    /// DP-2's Colorspace enum (fixture `drm_info.json`).
    const DP2_COLORSPACES: [(&str, u64); 14] = [
        ("Default", 0),
        ("BT709_YCC", 2),
        ("XVYCC_601", 3),
        ("XVYCC_709", 4),
        ("SYCC_601", 5),
        ("opYCC_601", 6),
        ("opRGB", 7),
        ("BT2020_CYCC", 8),
        ("BT2020_RGB", 9),
        ("BT2020_YCC", 10),
        ("DCI-P3_RGB_D65", 11),
        ("RGB_WIDE_FIXED", 13),
        ("RGB_WIDE_FLOAT", 14),
        ("BT601_YCC", 15),
    ];

    fn entries<'a>(
        entries: &'a [(&'a str, u64)],
    ) -> impl Iterator<Item = (&'a [u8], u64)> + Clone + 'a {
        entries
            .iter()
            .map(|&(name, value)| (name.as_bytes(), value))
    }

    #[test]
    fn the_colorspace_of_this_monitor_has_default_and_bt2020_rgb() {
        assert_eq!(
            ColorspaceProperty::from_enum(COLORSPACE, entries(&DP2_COLORSPACES)),
            Some(ColorspaceProperty {
                id: COLORSPACE,
                default: 0,
                bt2020_rgb: Some(BT2020_RGB),
            })
        );
    }

    #[test]
    fn a_colorspace_without_bt2020_rgb_can_only_be_written_back() {
        let sdr_only = [("BT709_YCC", 2), ("Default", 4)];

        assert_eq!(
            ColorspaceProperty::from_enum(COLORSPACE, entries(&sdr_only)),
            Some(ColorspaceProperty {
                id: COLORSPACE,
                default: 4,
                bt2020_rgb: None,
            })
        );
    }

    /// kokeWM could not put such a Colorspace back to the SDR default.
    #[test]
    fn a_colorspace_without_default_counts_as_lacking() {
        let without_default = [("BT2020_RGB", 9), ("opRGB", 7)];

        assert_eq!(
            ColorspaceProperty::from_enum(COLORSPACE, entries(&without_default)),
            None
        );
    }

    /// Names are matched whole: "BT2020_RGB" is not "BT2020_RGB_FOO" nor "bt2020_rgb".
    #[test]
    fn enum_names_are_matched_exactly() {
        let near = [("Default", 0), ("BT2020_RGB_FOO", 9), ("bt2020_rgb", 10)];

        let property = ColorspaceProperty::from_enum(COLORSPACE, entries(&near)).unwrap();

        assert_eq!(property.bt2020_rgb, None);
    }

    #[test]
    fn link_status_reads_the_values_of_good_and_bad() {
        let dp2 = [("Good", 0), ("Bad", 1)];

        assert_eq!(
            LinkStatusProperty::from_enum(LINK_STATUS, entries(&dp2)),
            Some(LinkStatusProperty {
                id: LINK_STATUS,
                good: 0,
                bad: 1,
            })
        );
        assert_eq!(
            LinkStatusProperty::from_enum(LINK_STATUS, entries(&dp2[..1])),
            None,
            "no Bad"
        );
        assert_eq!(
            LinkStatusProperty::from_enum(LINK_STATUS, entries(&dp2[1..])),
            None,
            "no Good"
        );
    }

    fn write(object: u32, property: u32, value: u64) -> PropertyWrite {
        PropertyWrite {
            object,
            property,
            value,
        }
    }

    /// The CRTC's color pipeline at identity, which every request writes.
    fn identity_pipeline() -> [PropertyWrite; 3] {
        [
            write(CRTC, GAMMA_LUT, 0),
            write(CRTC, DEGAMMA_LUT, 0),
            write(CRTC, CTM, 0),
        ]
    }

    /// Every request also asks for a good link: KMS sets link-status to Bad when the link
    /// fails to train, and only a modeset that writes Good trains it again (drm_connector.c;
    /// wlroots writes it on every modeset).
    #[test]
    fn the_sdr_default_writes_the_connector_properties_a_good_link_and_an_identity_pipeline() {
        let writes = color_request(&dp2(), Colorspace::Default, None, None, 8).unwrap();

        let mut expected = vec![
            write(CONNECTOR, COLORSPACE, 0),
            write(CONNECTOR, HDR_OUTPUT_METADATA, 0),
            write(CONNECTOR, MAX_BPC, 8),
            write(CONNECTOR, LINK_STATUS, 0),
        ];
        expected.extend(identity_pipeline());
        assert_eq!(writes, expected);
    }

    #[test]
    fn hdr_writes_bt2020_its_metadata_blob_10_bpc_and_a_good_link_with_an_identity_pipeline() {
        let writes =
            color_request(&dp2(), Colorspace::Bt2020Rgb, Some(BlobId(77)), None, 10).unwrap();

        let mut expected = vec![
            write(CONNECTOR, COLORSPACE, BT2020_RGB),
            write(CONNECTOR, HDR_OUTPUT_METADATA, 77),
            write(CONNECTOR, MAX_BPC, 10),
            write(CONNECTOR, LINK_STATUS, 0),
        ];
        expected.extend(identity_pipeline());
        assert_eq!(writes, expected);
    }

    #[test]
    fn a_colorspace_whose_default_is_not_zero_is_written_as_that_value() {
        let mut properties = dp2();
        properties.colorspace = Some(ColorspaceProperty {
            id: COLORSPACE,
            default: 3,
            bt2020_rgb: Some(BT2020_RGB),
        });

        let writes = color_request(&properties, Colorspace::Default, None, None, 8).unwrap();

        assert_eq!(writes[0], write(CONNECTOR, COLORSPACE, 3));
    }

    /// ADR-046: the ramp goes with the color, and the rest of the CRTC's pipeline stays at
    /// identity.
    #[test]
    fn a_gamma_blob_is_named_by_gamma_lut_alone() {
        let writes = color_request(&dp2(), Colorspace::Default, None, Some(BlobId(88)), 8).unwrap();

        assert_eq!(
            writes[4..],
            [
                write(CRTC, GAMMA_LUT, 88),
                write(CRTC, DEGAMMA_LUT, 0),
                write(CRTC, CTM, 0),
            ]
        );
        let without = ColorProperties {
            gamma_lut: None,
            ..dp2()
        };
        assert_eq!(gamma_request(&without, Some(BlobId(88))), None);
    }

    /// The guard's restore must work on any connector: properties the driver lacks are left
    /// alone, as the M1a color reset left them.
    #[test]
    fn the_sdr_default_leaves_out_the_properties_the_driver_lacks() {
        let bare = ColorProperties {
            colorspace: None,
            hdr_output_metadata: None,
            max_bpc: None,
            degamma_lut: None,
            ctm: None,
            link_status: None,
            ..dp2()
        };

        let writes = color_request(&bare, Colorspace::Default, None, None, 8).unwrap();

        assert_eq!(writes, [write(CRTC, GAMMA_LUT, 0)]);
    }

    #[test]
    fn hdr_on_a_connector_that_lacks_a_property_for_it_fails() {
        let without = |change: fn(&mut ColorProperties)| {
            let mut properties = dp2();
            change(&mut properties);
            color_request(
                &properties,
                Colorspace::Bt2020Rgb,
                Some(BlobId(77)),
                None,
                10,
            )
            .unwrap_err()
        };

        assert_eq!(
            without(|p| p.colorspace = None),
            ColorRequestError::Missing("Colorspace")
        );
        assert_eq!(
            without(|p| p.colorspace.as_mut().unwrap().bt2020_rgb = None),
            ColorRequestError::NoBt2020Rgb
        );
        assert_eq!(
            without(|p| p.hdr_output_metadata = None),
            ColorRequestError::Missing("HDR_OUTPUT_METADATA")
        );
        assert_eq!(
            without(|p| p.max_bpc = None),
            ColorRequestError::Missing("max bpc")
        );
    }

    /// A CRTC without a color pipeline has nothing left to reset.
    #[test]
    fn hdr_on_a_crtc_without_luts_or_ctm_writes_the_connector_only() {
        let properties = ColorProperties {
            gamma_lut: None,
            degamma_lut: None,
            ctm: None,
            ..dp2()
        };

        let writes = color_request(
            &properties,
            Colorspace::Bt2020Rgb,
            Some(BlobId(77)),
            None,
            10,
        )
        .unwrap();

        assert_eq!(writes.len(), 4);
        assert!(writes.iter().all(|w| w.object == CONNECTOR), "{writes:?}");
    }

    /// HDR_OUTPUT_METADATA holds the blob given, or none, whatever the colorimetry.
    #[test]
    fn the_metadata_property_holds_the_blob_given_or_none() {
        let metadata =
            |colorspace, blob| color_request(&dp2(), colorspace, blob, None, 10).unwrap()[1];

        assert_eq!(metadata(Colorspace::Bt2020Rgb, Some(BlobId(5))).value, 5);
        assert_eq!(metadata(Colorspace::Default, None).value, 0);
        assert_eq!(metadata(Colorspace::Bt2020Rgb, None).value, 0);
    }

    /// No blob asks for no metadata, which a connector without HDR_OUTPUT_METADATA has.
    #[test]
    fn no_blob_needs_no_metadata_property() {
        let properties = ColorProperties {
            hdr_output_metadata: None,
            ..dp2()
        };

        let writes = color_request(&properties, Colorspace::Bt2020Rgb, None, None, 10).unwrap();

        assert!(
            writes.iter().all(|w| w.property != HDR_OUTPUT_METADATA),
            "{writes:?}"
        );
        assert_eq!(writes[0], write(CONNECTOR, COLORSPACE, BT2020_RGB));
    }

    #[test]
    fn a_bpc_other_than_8_needs_the_max_bpc_property() {
        let properties = ColorProperties {
            max_bpc: None,
            ..dp2()
        };
        let sdr_at = |max_bpc| color_request(&properties, Colorspace::Default, None, None, max_bpc);

        assert!(sdr_at(8).is_ok());
        assert_eq!(
            sdr_at(10).unwrap_err(),
            ColorRequestError::Missing("max bpc")
        );
    }
}
