// SPDX-License-Identifier: GPL-3.0-or-later
//! The tests' reader of the protocols' XML (J-2474; ADR-030 decision 2): the copies of the
//! XML kokeWM's protocol modules are generated from (each checked against its sha256 before
//! it is read), read for their interfaces' versions, the `since` and `deprecated-since` of
//! their requests, events, enums and entries; and a protocol module's version gate table
//! against them ([`ProtocolXml::gate_mismatches`]). It belongs to no protocol: the modules'
//! L0 tables and the app's coverage tests read it.

use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

/// A copy of a protocol's XML the repository keeps: its path from the workspace's top and
/// its sha256.
pub(crate) struct XmlCopy {
    path: &'static str,
    sha256: &'static str,
}

/// color-management-v1 of M5b's fetch (wayland-protocols 35d9638; m5b-cm-appendix).
pub(crate) const COLOR_MANAGEMENT: XmlCopy = XmlCopy {
    path: "docs/research/evidence/m5b-cm/color-management-v1.xml",
    sha256: "afa46ce15b135cce09cb46e0fbe9469914f5f9819cb938662c3cea370bd825ca",
};

/// color-representation-v1 of the same fetch (the same bytes as wayland-protocols 0.32.13's).
pub(crate) const COLOR_REPRESENTATION: XmlCopy = XmlCopy {
    path: "docs/research/evidence/m5b-cm/color-representation-v1.xml",
    sha256: "b824688e0e5c1d01e12afe1d3f82503092ec7599affcd6471fda6d296d4f7e3b",
};

/// wlr-foreign-toplevel-management-unstable-v1 of wayland-protocols-wlr 0.3.12 (ADR-030's
/// references; `docs/research/evidence/m6-protocols/`).
pub(crate) const FOREIGN_TOPLEVEL_MANAGEMENT: XmlCopy = XmlCopy {
    path: "docs/research/evidence/m6-protocols/wlr-foreign-toplevel-management-unstable-v1.xml",
    sha256: "4ecc4588858e29fe680a33521e1f22bcf22071d66d1553fe96b4ddec03d591d2",
};

/// wlr-output-management-unstable-v1 of wayland-protocols-wlr 0.3.12.
pub(crate) const OUTPUT_MANAGEMENT: XmlCopy = XmlCopy {
    path: "docs/research/evidence/m6-protocols/wlr-output-management-unstable-v1.xml",
    sha256: "65b0f82a6cf129bf1a1c31a2428795abd33886c15ddd5f3ad97e5922d7bdc3a7",
};

/// wlr-output-power-management-unstable-v1 of wayland-protocols-wlr 0.3.12.
pub(crate) const OUTPUT_POWER_MANAGEMENT: XmlCopy = XmlCopy {
    path: "docs/research/evidence/m6-protocols/wlr-output-power-management-unstable-v1.xml",
    sha256: "7ebd98f3449d246a57829e4b4dd9fbc3ef98e3dd42fa94ea102f14f490eb20de",
};

/// ext-workspace-v1 of wayland-protocols 0.32.13 (staging).
pub(crate) const EXT_WORKSPACE: XmlCopy = XmlCopy {
    path: "docs/research/evidence/m6-protocols/ext-workspace-v1.xml",
    sha256: "9b449d9d5d40f6032eba9813d18093b84f249a2cf38d6755dec7bca7eb96b0f3",
};

/// drm-lease-v1 of wayland-protocols 0.32.13 (staging).
pub(crate) const DRM_LEASE: XmlCopy = XmlCopy {
    path: "docs/research/evidence/drm-lease/drm-lease-v1.xml",
    sha256: "18f325e92285473eca0567ea1038abb16849b8638b36e458ff551f3ca68ef80c",
};

/// wlr-gamma-control-unstable-v1 of wayland-protocols-wlr 0.3.12.
pub(crate) const GAMMA_CONTROL: XmlCopy = XmlCopy {
    path: "docs/research/evidence/gamma-control/wlr-gamma-control-unstable-v1.xml",
    sha256: "4065cbc291a80348b7ef311168fbfb5cf245efe977a6dc32211291ef1a9529a1",
};

/// xdg-session-management-v1 of wayland-protocols 0.32.13 (staging), which its module's
/// bindings are generated from (ADR-038).
pub(crate) const XDG_SESSION_MANAGEMENT: XmlCopy = XmlCopy {
    path: "crates/kokewm-core/protocols/xdg-session-management-v1.xml",
    sha256: "3674591ca8e68f76297c535e8edd6783d84b59086c38ebe08ff5ff1f2dec5bae",
};

/// A version range of a protocol element: `since` (1 when the XML gives none) and
/// `deprecated-since`.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Versions {
    pub(crate) since: u32,
    pub(crate) deprecated_since: Option<u32>,
}

impl Versions {
    /// Whether an object of `version` may use the element.
    pub(crate) fn includes(self, version: u32) -> bool {
        self.since <= version && self.deprecated_since.is_none_or(|d| version < d)
    }
}

#[derive(Debug)]
pub(crate) struct XmlEntry {
    pub(crate) name: String,
    pub(crate) value: u32,
    pub(crate) versions: Versions,
}

#[derive(Debug)]
pub(crate) struct XmlEnum {
    pub(crate) name: String,
    pub(crate) versions: Versions,
    pub(crate) entries: Vec<XmlEntry>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum MessageKind {
    Request,
    Event,
}

#[derive(Debug)]
pub(crate) struct XmlMessage {
    pub(crate) kind: MessageKind,
    pub(crate) name: String,
    pub(crate) versions: Versions,
}

#[derive(Debug)]
pub(crate) struct XmlInterface {
    pub(crate) name: String,
    pub(crate) version: u32,
    pub(crate) messages: Vec<XmlMessage>,
    pub(crate) enums: Vec<XmlEnum>,
}

/// An element of an interface a version gate table has a row for.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Element<'a> {
    Request(&'a str),
    Event(&'a str),
    Enum(&'a str),
    /// An entry of an enum: (the enum, the entry).
    Entry(&'a str, &'a str),
}

/// What a protocol module does with an element, by the version of the object.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// From this version on: an event, an enum or an entry the module sends (or posts), or a
    /// request it takes (the backend refuses one older objects do not have).
    Since(u32),
    /// An event or an entry the module never sends.
    Never,
}

/// A row of a module's version gate table: the interface, the element, the module's gate.
pub(crate) type GateRow = (&'static str, Element<'static>, Gate);

/// What these tests read of a Wayland protocol's XML: its interfaces' versions, the
/// `since` and `deprecated-since` of their requests, events, enums and entries.
pub(crate) struct ProtocolXml {
    pub(crate) interfaces: Vec<XmlInterface>,
}

impl ProtocolXml {
    /// Reads `copy`, once it is the copy its sha256 says.
    pub(crate) fn read(copy: &XmlCopy) -> Self {
        let path = format!("{}/../../{}", env!("CARGO_MANIFEST_DIR"), copy.path);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("the XML copy {path}: {e}"));
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            digest, copy.sha256,
            "{path} is not the copy its sha256 names"
        );
        Self::parse(&String::from_utf8(bytes).expect("UTF-8"))
    }

    /// Reads the tags of `text` in order: an `interface` opens an interface, a `request` or
    /// an `event` adds a message to it, an `enum` opens an enum of it and an `entry` adds to
    /// that. Comments and the declaration are skipped; text between tags is ignored.
    pub(crate) fn parse(text: &str) -> Self {
        let mut interfaces: Vec<XmlInterface> = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find('<') {
            rest = &rest[start..];
            if let Some(comment) = rest.strip_prefix("<!--") {
                let end = comment.find("-->").expect("a closed comment");
                rest = &comment[end + 3..];
                continue;
            }
            let end = tag_end(rest);
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            if tag.starts_with('/') || tag.starts_with('?') {
                continue;
            }
            let name = tag
                .split(|c: char| c.is_whitespace() || c == '/')
                .next()
                .unwrap_or_default();
            let attribute = |key: &str| attribute(tag, key);
            let versions = || Versions {
                since: attribute("since").map_or(1, |s| s.parse().expect("a since")),
                deprecated_since: attribute("deprecated-since")
                    .map(|s| s.parse().expect("a deprecated-since")),
            };
            match name {
                "interface" => interfaces.push(XmlInterface {
                    name: attribute("name").expect("a name").to_owned(),
                    version: attribute("version")
                        .expect("a version")
                        .parse()
                        .expect("a number"),
                    messages: Vec::new(),
                    enums: Vec::new(),
                }),
                "request" | "event" => {
                    let interface = interfaces.last_mut().expect("in an interface");
                    interface.messages.push(XmlMessage {
                        kind: if name == "request" {
                            MessageKind::Request
                        } else {
                            MessageKind::Event
                        },
                        name: attribute("name").expect("a name").to_owned(),
                        versions: versions(),
                    });
                }
                "enum" => {
                    let interface = interfaces.last_mut().expect("in an interface");
                    interface.enums.push(XmlEnum {
                        name: attribute("name").expect("a name").to_owned(),
                        versions: versions(),
                        entries: Vec::new(),
                    });
                }
                "entry" => {
                    let interface = interfaces.last_mut().expect("in an interface");
                    let entries = &mut interface.enums.last_mut().expect("in an enum").entries;
                    entries.push(XmlEntry {
                        name: attribute("name").expect("a name").to_owned(),
                        value: attribute("value")
                            .expect("a value")
                            .parse()
                            .expect("a number"),
                        versions: versions(),
                    });
                }
                _ => {}
            }
        }
        Self { interfaces }
    }

    pub(crate) fn interface(&self, name: &str) -> &XmlInterface {
        self.interfaces
            .iter()
            .find(|i| i.name == name)
            .unwrap_or_else(|| panic!("no interface {name}"))
    }

    /// Enum `name` of `interface`.
    pub(crate) fn enumeration(&self, interface: &str, name: &str) -> &XmlEnum {
        self.interface(interface)
            .enums
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("no enum {interface}.{name}"))
    }

    pub(crate) fn message(&self, interface: &str, kind: MessageKind, name: &str) -> &XmlMessage {
        self.interface(interface)
            .messages
            .iter()
            .find(|m| m.kind == kind && m.name == name)
            .unwrap_or_else(|| panic!("no {kind:?} {interface}.{name}"))
    }

    /// How a protocol module's version gate table, for a global of version `global`,
    /// disagrees with the XML (nothing when it agrees). The table agrees when:
    /// - `global` is the newest version of the XML's interfaces;
    /// - it has one row for each request and event of the XML, and for each enum and entry
    ///   newer than version 1, and no row for an element the XML does not have;
    /// - a request is taken (`Gate::Since`), never `Gate::Never`;
    /// - at each version from 1 to `global`, an element is sent or taken exactly when the
    ///   XML has it at that version (an entry: when its enum has it too).
    pub(crate) fn gate_mismatches(&self, global: u32, table: &[GateRow]) -> Vec<String> {
        let mut mismatches = Vec::new();
        let newest = self.interfaces.iter().map(|i| i.version).max();
        if newest != Some(global) {
            mismatches.push(format!(
                "the global is of version {global}, the XML's newest is {newest:?}"
            ));
        }
        let mut seen = BTreeSet::new();
        for &(interface, element, gate) in table {
            if !seen.insert((interface, element)) {
                mismatches.push(format!("{interface} {} has two rows", describe(element)));
            }
            let Some(versions) = self.versions_of(interface, element) else {
                mismatches.push(format!(
                    "{interface} {} is not in the XML",
                    describe(element)
                ));
                continue;
            };
            let since = match gate {
                Gate::Since(since) => since,
                Gate::Never if matches!(element, Element::Request(_)) => {
                    mismatches.push(format!(
                        "{interface} {} is a request, which is always taken",
                        describe(element)
                    ));
                    continue;
                }
                Gate::Never => continue,
            };
            for version in 1..=global {
                let ours = since <= version;
                if ours != versions.includes(version) {
                    mismatches.push(format!(
                        "{interface} {} at version {version}: the module's gate is from \
                         {since}, the XML's {versions:?}",
                        describe(element)
                    ));
                }
            }
        }
        let rows: BTreeSet<(&str, String)> = table
            .iter()
            .map(|&(interface, element, _)| (interface, describe(element)))
            .collect();
        for interface in &self.interfaces {
            let messages = interface
                .messages
                .iter()
                .map(|m| (m.kind, m.name.as_str()))
                .map(|(kind, name)| match kind {
                    MessageKind::Request => Element::Request(name),
                    MessageKind::Event => Element::Event(name),
                });
            let enums = interface.enums.iter().flat_map(|e| {
                let entries = e.entries.iter().filter(|entry| entry.versions.since > 1);
                (e.versions.since > 1)
                    .then_some(Element::Enum(&e.name))
                    .into_iter()
                    .chain(entries.map(|entry| Element::Entry(&e.name, &entry.name)))
            });
            for element in messages.chain(enums) {
                if !rows.contains(&(interface.name.as_str(), describe(element))) {
                    mismatches.push(format!(
                        "{} {} has no row",
                        interface.name,
                        describe(element)
                    ));
                }
            }
        }
        mismatches
    }

    /// The versions of `element` of `interface` (of an entry, the part its enum has too).
    fn versions_of(&self, interface: &str, element: Element<'_>) -> Option<Versions> {
        let interface = self.interfaces.iter().find(|i| i.name == interface)?;
        let message = |kind: MessageKind, name: &str| {
            interface
                .messages
                .iter()
                .find(|m| m.kind == kind && m.name == name)
                .map(|m| m.versions)
        };
        let enumeration = |name: &str| interface.enums.iter().find(|e| e.name == name);
        match element {
            Element::Request(name) => message(MessageKind::Request, name),
            Element::Event(name) => message(MessageKind::Event, name),
            Element::Enum(name) => enumeration(name).map(|e| e.versions),
            Element::Entry(enum_name, name) => {
                let enumeration = enumeration(enum_name)?;
                let entry = enumeration.entries.iter().find(|e| e.name == name)?;
                Some(Versions {
                    since: entry.versions.since.max(enumeration.versions.since),
                    deprecated_since: match (
                        entry.versions.deprecated_since,
                        enumeration.versions.deprecated_since,
                    ) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    },
                })
            }
        }
    }
}

/// An element as the mismatches name it.
fn describe(element: Element<'_>) -> String {
    match element {
        Element::Request(name) => format!("request {name}"),
        Element::Event(name) => format!("event {name}"),
        Element::Enum(name) => format!("enum {name}"),
        Element::Entry(enumeration, name) => format!("entry {enumeration}.{name}"),
    }
}

/// The index of the `>` that ends the tag `text` starts with (not one in a quoted value).
fn tag_end(text: &str) -> usize {
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '>' if !quoted => return i,
            _ => {}
        }
    }
    panic!("an unclosed tag");
}

/// The value of attribute `key` of `tag`.
fn attribute<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(at) = rest.find('=') {
        let before = rest[..at].trim_end();
        let name_start = before
            .rfind(|c: char| c.is_whitespace())
            .map_or(0, |i| i + 1);
        let after = rest[at + 1..].trim_start().strip_prefix('"')?;
        let close = after.find('"')?;
        if &before[name_start..] == key {
            return Some(&after[..close]);
        }
        rest = &after[close + 1..];
    }
    None
}

mod tests;
