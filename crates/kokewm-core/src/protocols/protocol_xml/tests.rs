// SPDX-License-Identifier: GPL-3.0-or-later
//! The reader reads what the tables rely on, and a version gate table is told each way it
//! disagrees with the XML.

use super::{Element, Gate, GateRow, MessageKind, ProtocolXml};

/// A protocol of two versions: a request, an event and an enum entry from 2, an enum from 2.
const TWO_VERSIONS: &str = r#"<?xml version="1.0"?>
<protocol name="p">
  <interface name="m" version="2">
    <request name="stop"/>
    <event name="done"/>
    <request name="newer" since="2"/>
  </interface>
  <interface name="h" version="2">
    <event name="state"/>
    <event name="extra" since="2"/>
    <enum name="error">
      <entry name="old" value="1"/>
      <entry name="new" value="2" since="2"/>
    </enum>
    <enum name="sync" since="2">
      <entry name="off" value="0"/>
    </enum>
  </interface>
</protocol>"#;

/// The table that agrees with [`TWO_VERSIONS`].
const AGREES: [GateRow; 7] = [
    ("m", Element::Request("stop"), Gate::Since(1)),
    ("m", Element::Event("done"), Gate::Since(1)),
    ("m", Element::Request("newer"), Gate::Since(2)),
    ("h", Element::Event("state"), Gate::Since(1)),
    ("h", Element::Event("extra"), Gate::Never),
    ("h", Element::Entry("error", "new"), Gate::Since(2)),
    ("h", Element::Enum("sync"), Gate::Since(2)),
];

/// A tag over several lines, a `>` in a value, a comment with tags in it, an enum's `since`.
#[test]
fn the_xml_reader_reads_tags_over_lines_and_skips_comments() {
    let xml = ProtocolXml::parse(
        r#"<?xml version="1.0"?>
        <protocol name="p"><!-- <interface name="no" version="9"> -->
          <interface name="i" version="2">
            <request name="r" since="2"><arg name="a" summary="a > b"/></request>
            <event name="e" deprecated-since="2"/>
            <enum name="n" since="2">
              <entry name="x" value="3"
                     summary="x > y" since="2"/>
            </enum>
          </interface>
        </protocol>"#,
    );
    assert_eq!(xml.interfaces.len(), 1);
    let interface = xml.interface("i");
    assert_eq!(interface.version, 2);
    let request = xml.message("i", MessageKind::Request, "r").versions;
    assert_eq!((request.since, request.deprecated_since), (2, None));
    let event = xml.message("i", MessageKind::Event, "e").versions;
    assert_eq!((event.since, event.deprecated_since), (1, Some(2)));
    let enumeration = xml.enumeration("i", "n");
    assert_eq!(enumeration.versions.since, 2);
    let entry = &enumeration.entries[0];
    assert_eq!((entry.name.as_str(), entry.value), ("x", 3));
    assert_eq!(entry.versions.since, 2);
}

#[test]
fn a_gate_table_that_agrees_has_no_mismatch() {
    let xml = ProtocolXml::parse(TWO_VERSIONS);
    assert_eq!(xml.gate_mismatches(2, &AGREES), Vec::<String>::new());
}

/// Each way a table can disagree is told, naming the element.
#[test]
fn a_gate_table_is_told_each_way_it_disagrees() {
    let xml = ProtocolXml::parse(TWO_VERSIONS);
    let with = |change: &dyn Fn(&mut Vec<GateRow>)| {
        let mut table = AGREES.to_vec();
        change(&mut table);
        xml.gate_mismatches(2, &table)
    };
    let cases: [(&str, Vec<String>); 7] = [
        (
            "m request newer at version 1",
            with(&|t| t[2].2 = Gate::Since(1)),
        ),
        (
            "m request stop is a request, which is always taken",
            with(&|t| t[0].2 = Gate::Never),
        ),
        (
            "h event state has no row",
            with(&|t| {
                t.remove(3);
            }),
        ),
        (
            "h entry error.new has no row",
            with(&|t| {
                t.remove(5);
            }),
        ),
        (
            "h enum sync has no row",
            with(&|t| {
                t.remove(6);
            }),
        ),
        (
            "h event gone is not in the XML",
            with(&|t| t.push(("h", Element::Event("gone"), Gate::Since(1)))),
        ),
        (
            "m event done has two rows",
            with(&|t| t.push(("m", Element::Event("done"), Gate::Since(1)))),
        ),
    ];
    for (expected, mismatches) in cases {
        assert!(
            mismatches.iter().any(|m| m.starts_with(expected)),
            "{expected}: {mismatches:?}"
        );
    }
    let older = xml.gate_mismatches(1, &AGREES);
    assert!(
        older
            .iter()
            .any(|m| m.starts_with("the global is of version 1")),
        "{older:?}"
    );
}

/// An entry is of the versions its enum has too: an entry of an enum from 2 sent from 1 is
/// a mismatch at version 1.
#[test]
fn an_entry_is_of_its_enums_versions_too() {
    let xml = ProtocolXml::parse(TWO_VERSIONS);
    let mut table = AGREES.to_vec();
    table.push(("h", Element::Entry("sync", "off"), Gate::Since(1)));
    let mismatches = xml.gate_mismatches(2, &table);
    assert!(
        mismatches
            .iter()
            .any(|m| m.starts_with("h entry sync.off at version 1")),
        "{mismatches:?}"
    );
}
