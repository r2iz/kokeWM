// SPDX-License-Identifier: GPL-3.0-or-later
//! L0 (m5b-plan Q5, m5b-tables 2.1 and 2.5): the tables against the protocol's XML, read in
//! the test from the copy of M5b's fetch (wayland-protocols 35d9638,
//! `docs/research/evidence/m5b-cm/`): every value of the enums has a row, the offers are
//! m5b-tables 2.5's, the setters take what was offered and refuse the rest, and every error
//! value of the XML has a red L2 test (m5b-tables 2.1: none is left out silently).

use std::collections::BTreeSet;

use koke_color::ycbcr::{ChromaLocation, YcbcrCoefficients, YcbcrModel, YcbcrRange};
use smithay::reexports::wayland_server::WEnum;

use super::{
    ALPHA_MODES, CHROMA_LOCATIONS, COEFFICIENTS_AND_RANGES, VERSION, alpha_mode, chroma_location,
    coefficients_and_range,
};
use crate::protocols::color_representation::AlphaMode;
use crate::protocols::protocol_xml::{COLOR_REPRESENTATION, ProtocolXml};

const MANAGER: &str = "wp_color_representation_manager_v1";
const SURFACE: &str = "wp_color_representation_surface_v1";

/// The red L2 test of each error value of the XML (`protocols::color_representation::tests`),
/// by interface and the error's name.
const ERROR_TESTS: [(&str, &str, &str); 6] = [
    (
        MANAGER,
        "surface_exists",
        "a_second_object_for_a_surface_is_the_surface_exists_error",
    ),
    (
        SURFACE,
        "alpha_mode",
        "an_alpha_mode_outside_the_enum_is_the_alpha_mode_error",
    ),
    (
        SURFACE,
        "coefficients",
        "a_pair_not_offered_is_the_coefficients_error",
    ),
    (
        SURFACE,
        "pixel_format",
        "a_commit_whose_contents_do_not_fit_is_the_pixel_format_error",
    ),
    (
        SURFACE,
        "inert",
        "a_setter_after_the_surface_is_gone_is_the_inert_error",
    ),
    (
        SURFACE,
        "chroma_location",
        "a_chroma_location_outside_the_enum_is_the_chroma_location_error",
    ),
];

/// The L2 tests' source, where each of [`ERROR_TESTS`] must be.
const L2_SOURCE: &str = include_str!("../tests.rs");

/// The values of enum `name` of `interface`.
fn values(xml: &ProtocolXml, interface: &str, name: &str) -> BTreeSet<u32> {
    xml.enumeration(interface, name)
        .entries
        .iter()
        .map(|entry| entry.value)
        .collect()
}

#[test]
fn the_global_is_offered_at_the_xmls_version() {
    let xml = ProtocolXml::read(&COLOR_REPRESENTATION);
    for interface in &xml.interfaces {
        assert_eq!(interface.version, VERSION, "{}", interface.name);
    }
}

#[test]
fn every_alpha_mode_of_the_xml_has_a_row() {
    let xml = ProtocolXml::read(&COLOR_REPRESENTATION);
    let rows: BTreeSet<u32> = ALPHA_MODES.iter().map(|&(m, _)| m.into()).collect();
    assert_eq!(rows, values(&xml, SURFACE, "alpha_mode"));
    assert_eq!(ALPHA_MODES.len(), rows.len(), "a row twice");
}

#[test]
fn every_pair_of_coefficients_and_range_of_the_xml_has_a_row() {
    let xml = ProtocolXml::read(&COLOR_REPRESENTATION);
    let rows: BTreeSet<(u32, u32)> = COEFFICIENTS_AND_RANGES
        .iter()
        .map(|&(c, r, _)| (c.into(), r.into()))
        .collect();
    let mut pairs = BTreeSet::new();
    for c in values(&xml, SURFACE, "coefficients") {
        for r in values(&xml, SURFACE, "range") {
            pairs.insert((c, r));
        }
    }
    assert_eq!(rows, pairs);
    assert_eq!(COEFFICIENTS_AND_RANGES.len(), rows.len(), "a row twice");
}

/// Each chroma location is H.273's of the same number (the XML's value is one more).
#[test]
fn every_chroma_location_of_the_xml_has_its_h273_row() {
    let xml = ProtocolXml::read(&COLOR_REPRESENTATION);
    let rows: BTreeSet<u32> = CHROMA_LOCATIONS.iter().map(|&(l, _)| l.into()).collect();
    assert_eq!(rows, values(&xml, SURFACE, "chroma_location"));
    for (wire, location) in CHROMA_LOCATIONS {
        let h273 = ChromaLocation::ALL
            .iter()
            .position(|&l| l == location)
            .expect("one of H.273's");
        assert_eq!(u32::from(wire), h273 as u32 + 1, "{location:?}");
    }
}

/// m5b-tables 2.5: every alpha mode, and seven pairs: the identity in full range, BT.601,
/// BT.709 and BT.2020 in both ranges.
#[test]
fn the_offers_are_m5b_tables_2_5s() {
    use YcbcrCoefficients as C;
    use YcbcrRange as R;
    let xml = ProtocolXml::read(&COLOR_REPRESENTATION);
    let offered: Vec<(&str, &str, YcbcrModel)> = COEFFICIENTS_AND_RANGES
        .iter()
        .filter_map(|&(c, r, model)| {
            let name = |enum_name, value: u32| {
                xml.enumeration(SURFACE, enum_name)
                    .entries
                    .iter()
                    .find(|entry| entry.value == value)
                    .map(|entry| entry.name.as_str())
                    .expect("in the XML")
            };
            Some((
                name("coefficients", c.into()),
                name("range", r.into()),
                model?,
            ))
        })
        .collect();
    assert_eq!(
        offered,
        [
            ("identity", "full", YcbcrModel::new(C::Identity, R::Full)),
            ("bt709", "full", YcbcrModel::new(C::Bt709, R::Full)),
            ("bt709", "limited", YcbcrModel::new(C::Bt709, R::Limited)),
            ("bt601", "full", YcbcrModel::new(C::Bt601, R::Full)),
            ("bt601", "limited", YcbcrModel::new(C::Bt601, R::Limited)),
            ("bt2020", "full", YcbcrModel::new(C::Bt2020, R::Full)),
            ("bt2020", "limited", YcbcrModel::new(C::Bt2020, R::Limited)),
        ]
    );
    assert_eq!(
        ALPHA_MODES.map(|(_, mode)| mode),
        [
            AlphaMode::PremultipliedElectrical,
            AlphaMode::PremultipliedOptical,
            AlphaMode::Straight,
        ]
    );
}

/// m5b-tables 2.5 and 2.7: each setter takes the values offered, and refuses the others and
/// those outside the enum (wayland-rs hands them over as unknown).
#[test]
fn the_setters_take_what_was_offered_and_refuse_the_rest() {
    let xml = ProtocolXml::read(&COLOR_REPRESENTATION);
    for value in 0..8 {
        let known = values(&xml, SURFACE, "alpha_mode").contains(&value);
        assert_eq!(
            alpha_mode(WEnum::from(value)).is_some(),
            known,
            "alpha {value}"
        );
    }
    let offered: BTreeSet<(u32, u32)> = COEFFICIENTS_AND_RANGES
        .iter()
        .filter(|(_, _, model)| model.is_some())
        .map(|&(c, r, _)| (c.into(), r.into()))
        .collect();
    for c in 0..12 {
        for r in 0..5 {
            assert_eq!(
                coefficients_and_range(WEnum::from(c), WEnum::from(r)).is_some(),
                offered.contains(&(c, r)),
                "coefficients {c} range {r}"
            );
        }
    }
    for value in 0..10 {
        let known = values(&xml, SURFACE, "chroma_location").contains(&value);
        assert_eq!(
            chroma_location(WEnum::from(value)).is_some(),
            known,
            "chroma {value}"
        );
    }
}

/// m5b-tables 2.1: every error value of the XML has its red L2 test, and the list names
/// nothing the XML does not have.
#[test]
fn every_error_value_has_a_red_test() {
    let xml = ProtocolXml::read(&COLOR_REPRESENTATION);
    let mut errors = BTreeSet::new();
    for interface in [MANAGER, SURFACE] {
        for entry in &xml.enumeration(interface, "error").entries {
            errors.insert((interface, entry.name.as_str()));
        }
    }
    let listed: BTreeSet<(&str, &str)> = ERROR_TESTS.iter().map(|&(i, e, _)| (i, e)).collect();
    assert_eq!(listed, errors);
    for (interface, error, test) in ERROR_TESTS {
        assert!(
            L2_SOURCE.contains(&format!("fn {test}()")),
            "{interface}.{error}: no test {test}"
        );
    }
}
