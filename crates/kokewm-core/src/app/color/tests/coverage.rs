// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan 2.1 の 2 and ADR-029 decision 16 (J-2273; m5b-tables 2.1, 2.2, 2.3): every
//! value of every `error` enum of color-management-v1 and every `failed` cause has a red
//! test, or is in the table of what cannot be reached with why. The values are read from the
//! XML of M5b's fetch; a value with neither, or a row the XML does not have, fails here.

use std::collections::BTreeSet;

use crate::protocols::protocol_xml::{COLOR_MANAGEMENT, ProtocolXml};

/// The L2 tests' sources, which the named tests must be in.
const SOURCES: [&str; 8] = [
    include_str!("budgets.rs"),
    include_str!("commits.rs"),
    include_str!("creators.rs"),
    include_str!("information.rs"),
    include_str!("preferred.rs"),
    include_str!("surfaces.rs"),
    include_str!("../../globals/color/tests.rs"),
    include_str!("coverage.rs"),
];

/// How a value is covered.
enum Covered {
    /// By this red test (a `fn` of [`SOURCES`]).
    Test(&'static str),
    /// By nothing: no request reaches it, for this reason (m5b-tables 2.2's "届かない").
    Unreachable(&'static str),
}

use Covered::{Test, Unreachable};

const NO_ICC: &str = "create_icc_creator is always unsupported_feature: no ICC creator is made";

/// Each (interface, enum, value's name) and how it is covered.
const TABLE: [(&str, &str, &str, Covered); 24] = [
    (
        "wp_color_manager_v1",
        "error",
        "unsupported_feature",
        Test("an_icc_creator_is_an_unsupported_feature_at_every_version"),
    ),
    (
        "wp_color_manager_v1",
        "error",
        "surface_exists",
        Test("a_second_color_surface_of_a_surface_is_surface_exists"),
    ),
    (
        "wp_color_management_surface_v1",
        "error",
        "render_intent",
        Test("an_intent_not_offered_is_render_intent"),
    ),
    (
        "wp_color_management_surface_v1",
        "error",
        "image_description",
        Test("setting_a_failed_description_is_image_description"),
    ),
    (
        "wp_color_management_surface_v1",
        "error",
        "inert",
        Test("an_inert_color_surface_refuses_set_and_unset_with_inert"),
    ),
    (
        "wp_color_management_surface_feedback_v1",
        "error",
        "inert",
        Test("an_inert_feedback_refuses_get_preferred_with_inert"),
    ),
    (
        "wp_color_management_surface_feedback_v1",
        "error",
        "unsupported_feature",
        Unreachable("the parametric feature is always offered"),
    ),
    (
        "wp_image_description_creator_icc_v1",
        "error",
        "incomplete_set",
        Unreachable(NO_ICC),
    ),
    (
        "wp_image_description_creator_icc_v1",
        "error",
        "already_set",
        Unreachable(NO_ICC),
    ),
    (
        "wp_image_description_creator_icc_v1",
        "error",
        "bad_fd",
        Unreachable(NO_ICC),
    ),
    (
        "wp_image_description_creator_icc_v1",
        "error",
        "bad_size",
        Unreachable(NO_ICC),
    ),
    (
        "wp_image_description_creator_icc_v1",
        "error",
        "out_of_file",
        Unreachable(NO_ICC),
    ),
    (
        "wp_image_description_creator_params_v1",
        "error",
        "incomplete_set",
        Test("a_set_without_tf_or_primaries_is_incomplete_set"),
    ),
    (
        "wp_image_description_creator_params_v1",
        "error",
        "already_set",
        Test("setting_a_property_twice_is_already_set"),
    ),
    (
        "wp_image_description_creator_params_v1",
        "error",
        "unsupported_feature",
        Test("set_tf_power_is_an_unsupported_feature"),
    ),
    (
        "wp_image_description_creator_params_v1",
        "error",
        "invalid_tf",
        Test("a_tf_its_version_was_not_offered_is_invalid_tf"),
    ),
    (
        "wp_image_description_creator_params_v1",
        "error",
        "invalid_primaries_named",
        Test("primaries_not_offered_are_invalid_primaries_named"),
    ),
    (
        "wp_image_description_creator_params_v1",
        "error",
        "invalid_luminance",
        Test("light_levels_outside_the_mastering_range_are_invalid_luminance_at_v1_only"),
    ),
    (
        "wp_image_description_v1",
        "error",
        "not_ready",
        Test("get_information_of_a_failed_description_is_not_ready"),
    ),
    (
        "wp_image_description_v1",
        "error",
        "no_information",
        Test("get_information_of_a_created_description_is_no_information"),
    ),
    (
        "wp_image_description_v1",
        "cause",
        "low_version",
        Test("a_description_a_version_cannot_tell_fails_low_version"),
    ),
    (
        "wp_image_description_v1",
        "cause",
        "unsupported",
        Test("primaries_that_are_no_gamut_fail_unsupported"),
    ),
    (
        "wp_image_description_v1",
        "cause",
        "operating_system",
        Test("a_full_ledger_fails_operating_system_until_records_go"),
    ),
    (
        "wp_image_description_v1",
        "cause",
        "no_output",
        Test("an_outputs_description_fails_no_output_once_the_output_is_gone"),
    ),
];

/// m5b-tables 2.1: the table has one row for each error and cause of the XML, no more.
#[test]
fn every_error_and_cause_of_the_xml_has_one_row() {
    let xml = ProtocolXml::read(&COLOR_MANAGEMENT);
    let in_xml: BTreeSet<(String, String, String)> = xml
        .interfaces
        .iter()
        .flat_map(|interface| {
            interface
                .enums
                .iter()
                .filter(|e| e.name == "error" || e.name == "cause")
                .flat_map(move |e| {
                    e.entries.iter().map(move |entry| {
                        (interface.name.clone(), e.name.clone(), entry.name.clone())
                    })
                })
        })
        .collect();
    let rows: Vec<(String, String, String)> = TABLE
        .iter()
        .map(|(i, e, v, _)| ((*i).to_owned(), (*e).to_owned(), (*v).to_owned()))
        .collect();
    let unique: BTreeSet<_> = rows.iter().cloned().collect();
    assert_eq!(unique.len(), rows.len(), "a value has two rows");
    assert_eq!(unique, in_xml);
}

/// m5b-tables 2.1 (J-2273): each covered value names a test that is there, and each
/// unreachable one says why.
#[test]
fn every_row_names_a_test_that_is_there_or_why_none_can_be() {
    for (interface, enumeration, value, covered) in &TABLE {
        match covered {
            Test(name) => assert!(
                SOURCES
                    .iter()
                    .any(|source| source.contains(&format!("fn {name}()"))),
                "{interface}.{enumeration}.{value}: no test {name}"
            ),
            Unreachable(why) => assert!(
                !why.is_empty(),
                "{interface}.{enumeration}.{value}: no reason"
            ),
        }
    }
}
