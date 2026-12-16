// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5b-plan Q1, m5b-tables 1.1): the version tables against the protocol's XML, read in
//! the test from the copy of M5b's fetch (wayland-protocols 35d9638,
//! `docs/research/evidence/m5b-cm/`). The XML is the source of truth: a table that copied a
//! `since` or a `deprecated-since` wrong fails here.

use std::collections::BTreeSet;

use smithay::reexports::wayland_server::Resource;
use wayland_protocols::wp::color_management::v1::server::wp_color_manager_v1::{
    Feature, WpColorManagerV1,
};

use super::{
    Advertisement, ColorSupport, INTENTS, IdentityEvents, Offer, PRIMARIES, TRANSFER_FUNCTIONS,
    VERSION, features,
};
use crate::protocols::protocol_xml::{COLOR_MANAGEMENT, MessageKind, ProtocolXml};

/// The interface of the manager.
const MANAGER: &str = "wp_color_manager_v1";

/// Every support the application layer may decide.
const ALL_SUPPORTS: [ColorSupport; 4] = [
    ColorSupport {
        windows_scrgb: true,
        extended_target_volume: false,
    },
    ColorSupport {
        windows_scrgb: false,
        extended_target_volume: false,
    },
    ColorSupport {
        windows_scrgb: true,
        extended_target_volume: true,
    },
    ColorSupport {
        windows_scrgb: false,
        extended_target_volume: true,
    },
];

/// The request each feature allows (m5b-tables 1.1: the feature enum has no `since`, the
/// request's decides), by the feature's name in the XML: none for a feature that allows no
/// request of its own.
const FEATURE_REQUESTS: [(&str, Option<(&str, &str)>); 9] = [
    ("icc_v2_v4", Some((MANAGER, "create_icc_creator"))),
    ("parametric", Some((MANAGER, "create_parametric_creator"))),
    (
        "set_primaries",
        Some(("wp_image_description_creator_params_v1", "set_primaries")),
    ),
    (
        "set_tf_power",
        Some(("wp_image_description_creator_params_v1", "set_tf_power")),
    ),
    (
        "set_luminances",
        Some(("wp_image_description_creator_params_v1", "set_luminances")),
    ),
    (
        "set_mastering_display_primaries",
        Some((
            "wp_image_description_creator_params_v1",
            "set_mastering_display_primaries",
        )),
    ),
    ("extended_target_volume", None),
    ("windows_scrgb", Some((MANAGER, "create_windows_scrgb"))),
    ("windows_bt2100", Some((MANAGER, "create_windows_bt2100"))),
];

/// A table's rows as (the value's number, its offer).
fn rows<T: Copy + Into<u32>>(table: &[(T, Offer)]) -> Vec<(u32, Offer)> {
    table.iter().map(|&(v, offer)| (v.into(), offer)).collect()
}

/// Every table and the XML enum it covers.
fn tables(support: ColorSupport) -> [(&'static str, Vec<(u32, Offer)>); 4] {
    [
        ("render_intent", rows(&INTENTS)),
        ("feature", rows(&features(support))),
        ("transfer_function", rows(&TRANSFER_FUNCTIONS)),
        ("primaries", rows(&PRIMARIES)),
    ]
}

/// m5b-tables 1.1 (a): each table has one row for each value of its enum, no more.
#[test]
fn every_value_of_the_xml_has_exactly_one_row() {
    let xml = ProtocolXml::read(&COLOR_MANAGEMENT);
    for support in ALL_SUPPORTS {
        for (name, rows) in tables(support) {
            let values: Vec<u32> = rows.iter().map(|&(v, _)| v).collect();
            let unique: BTreeSet<u32> = values.iter().copied().collect();
            assert_eq!(unique.len(), values.len(), "{name}: a value has two rows");
            let in_xml: BTreeSet<u32> = xml
                .enumeration(MANAGER, name)
                .entries
                .iter()
                .map(|e| e.value)
                .collect();
            assert_eq!(unique, in_xml, "{name}");
        }
    }
}

/// m5b-tables 1.1 (b), CM:531-532, :544-545, :558-559, :572-573: no version is offered a
/// value before its `since` or from its `deprecated-since`.
#[test]
fn no_version_is_offered_a_value_outside_the_xmls_versions() {
    let xml = ProtocolXml::read(&COLOR_MANAGEMENT);
    for support in ALL_SUPPORTS {
        for (name, rows) in tables(support) {
            let entries = &xml.enumeration(MANAGER, name).entries;
            for (value, offer) in rows {
                let entry = entries.iter().find(|e| e.value == value).expect("a value");
                for version in 1..=VERSION {
                    if offer.at(version) {
                        assert!(
                            entry.versions.includes(version),
                            "{name}.{} offered at version {version}: {:?}",
                            entry.name,
                            entry.versions
                        );
                    }
                }
            }
        }
    }
}

/// m5b-tables 1.1 (c): a feature is offered only at the versions that have the request it
/// allows (`windows_bt2100` from 3: CM:601).
#[test]
fn a_feature_is_offered_only_where_its_request_is() {
    let xml = ProtocolXml::read(&COLOR_MANAGEMENT);
    let entries = &xml.enumeration(MANAGER, "feature").entries;
    let named: BTreeSet<&str> = FEATURE_REQUESTS.iter().map(|&(n, _)| n).collect();
    let in_xml: BTreeSet<&str> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        named, in_xml,
        "each feature of the XML has its request here"
    );
    for support in ALL_SUPPORTS {
        for (feature, offer) in features(support) {
            let value = u32::from(feature);
            let entry = entries.iter().find(|e| e.value == value).expect("a value");
            let (_, request) = FEATURE_REQUESTS
                .iter()
                .find(|&&(n, _)| n == entry.name)
                .expect("a row");
            let Some((interface, request)) = request else {
                continue;
            };
            let message = xml.message(interface, MessageKind::Request, request);
            for version in 1..=VERSION {
                if offer.at(version) {
                    assert!(
                        message.versions.includes(version),
                        "feature {} offered at version {version}, {interface}.{request} is \
                         {:?}",
                        entry.name,
                        message.versions
                    );
                }
            }
        }
    }
}

/// The global serves the newest version of the XML, which is the one the crate generated.
#[test]
fn the_global_is_of_the_xmls_version() {
    let xml = ProtocolXml::read(&COLOR_MANAGEMENT);
    assert_eq!(xml.interface(MANAGER).version, VERSION);
    assert_eq!(WpColorManagerV1::interface().version, VERSION);
}

/// m5b-tables 1.3: each version tells identities with the events it has: `ready` and
/// `preferred_changed` up to their deprecation, `ready2` and `preferred_changed2` from their
/// `since`.
#[test]
fn the_identity_events_are_the_ones_each_version_has() {
    let xml = ProtocolXml::read(&COLOR_MANAGEMENT);
    let narrow = [
        ("wp_image_description_v1", "ready"),
        (
            "wp_color_management_surface_feedback_v1",
            "preferred_changed",
        ),
    ];
    let wide = [
        ("wp_image_description_v1", "ready2"),
        (
            "wp_color_management_surface_feedback_v1",
            "preferred_changed2",
        ),
    ];
    for version in 1..=VERSION {
        let (used, unused) = match IdentityEvents::of(version) {
            IdentityEvents::Narrow => (narrow, wide),
            IdentityEvents::Wide => (wide, narrow),
        };
        for (interface, event) in used {
            let versions = xml.message(interface, MessageKind::Event, event).versions;
            assert!(
                versions.includes(version),
                "{interface}.{event} at {version}"
            );
        }
        for (interface, event) in unused {
            let versions = xml.message(interface, MessageKind::Event, event).versions;
            assert!(
                !versions.includes(version),
                "{interface}.{event} is left unused at {version}, which has it"
            );
        }
    }
}

/// m5b-plan 12 の 8 and 2.3: without scRGB, no version offers its feature, and nothing else
/// changes.
#[test]
fn without_scrgb_no_version_offers_its_feature() {
    let with = ColorSupport {
        windows_scrgb: true,
        extended_target_volume: false,
    };
    let without = ColorSupport {
        windows_scrgb: false,
        ..with
    };
    for version in 1..=VERSION {
        assert!(Advertisement::new(with, version).offers_feature(Feature::WindowsScrgb));
        assert!(!Advertisement::new(without, version).offers_feature(Feature::WindowsScrgb));
        for (feature, _) in features(with) {
            if feature != Feature::WindowsScrgb {
                assert_eq!(
                    Advertisement::new(with, version).offers_feature(feature),
                    Advertisement::new(without, version).offers_feature(feature),
                    "{feature:?} at {version}"
                );
            }
        }
    }
}

/// CP-M5b-1 (J-2535) and CM:161-162: `extended_target_volume` is offered at every version
/// with the support for it, never without it, and never without
/// `set_mastering_display_primaries`, which it extends.
#[test]
fn the_extended_target_volume_is_offered_with_its_support_and_feature_5_only() {
    for support in ALL_SUPPORTS {
        for version in 1..=VERSION {
            let offers = Advertisement::new(support, version);
            assert_eq!(
                offers.offers_feature(Feature::ExtendedTargetVolume),
                support.extended_target_volume,
                "{support:?} at {version}"
            );
            if offers.offers_feature(Feature::ExtendedTargetVolume) {
                assert!(
                    offers.offers_feature(Feature::SetMasteringDisplayPrimaries),
                    "{support:?} at {version}: feature 6 without feature 5"
                );
            }
        }
    }
}
