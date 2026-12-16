// SPDX-License-Identifier: GPL-3.0-or-later
//! The tests' overview modes: KO's sample (the wire fixture `overview-sample`: four modes, one
//! per source, as a stage-4 connection sends them, with the C# reference values of their
//! programs), O4's default package's four modes (`overview-default`, the same format), and any
//! tier-4 fixture's modes by its name (which the parity tool runs), as koke-policy takes them.

use std::collections::BTreeMap;
use std::path::Path;

use koke_ipc::Value;
use koke_policy::contract::{Command, DeclareOverview, FromPolicy};
use koke_policy::wire::Decoder;

/// Where the wire's tier-4 fixtures are.
const TIER4: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier4"
);

/// KO's sample.
const SAMPLE: &str = "overview-sample";

/// O4's default package's four modes.
const DEFAULTS: &str = "overview-default";

/// The commands of the tier-4 fixture `name` (its `.frames`'s first batch), as the wire
/// carries them.
fn commands_of(name: &str) -> Vec<Command> {
    let path = format!("{TIER4}/{name}.frames");
    let mut decoder = Decoder::default();
    decoder.push(&std::fs::read(Path::new(&path)).expect("the fixture"));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the fixture's commands");
    };
    commands
}

/// The sample's modes, in order, as koke-policy takes their shape.
pub(crate) fn modes() -> Vec<DeclareOverview> {
    tier4_modes(SAMPLE)
}

/// The default package's modes, in order, as koke-policy takes their shape.
pub(crate) fn default_modes() -> Vec<DeclareOverview> {
    tier4_modes(DEFAULTS)
}

/// The overview modes of the tier-4 fixture `name` (`overview-sample`, the default package's
/// `overview-default`), in order, as koke-policy takes their shape: what the parity tool
/// declares on its side of the declared modes (`app::overview::parity::run`).
pub(crate) fn tier4_modes(name: &str) -> Vec<DeclareOverview> {
    commands_of(name)
        .into_iter()
        .filter_map(|command| match command {
            Command::DeclareOverview(declare) => {
                Some(koke_policy::overview::check(*declare).expect("the fixture's shape"))
            }
            _ => None,
        })
        .collect()
}

/// One of the fixture's C# reference values: a mode's frame program and its values' targets
/// on fixed inputs, by name (the fixture's `about`).
#[derive(Clone, Debug)]
pub(crate) struct Reference {
    pub(crate) mode: u32,
    pub(crate) inputs: BTreeMap<String, f64>,
    /// The frame program's outputs, in its output order.
    pub(crate) outputs: Vec<f64>,
    /// The mode's values' targets, then the item's.
    pub(crate) targets: Vec<f64>,
}

impl Reference {
    /// The input of `name` (an `OverviewSymbol`'s, `value:N` or `config:PATH`).
    pub(crate) fn input(&self, name: &str) -> f64 {
        *self
            .inputs
            .get(name)
            .unwrap_or_else(|| panic!("no input {name}"))
    }
}

/// The sample's C# reference values (its `reference`).
pub(crate) fn references() -> Vec<Reference> {
    references_of(SAMPLE)
}

/// The default package's C# reference values (`overview-default`'s `reference`).
pub(crate) fn default_references() -> Vec<Reference> {
    references_of(DEFAULTS)
}

/// The C# reference values of the tier-4 fixture `name` (its JSON's `reference`), each number
/// read from its text with Rust's correctly rounded parse (the JSON reader's own can be an ulp
/// off past 15 digits).
fn references_of(name: &str) -> Vec<Reference> {
    let path = format!("{TIER4}/{name}.json");
    let text = std::fs::read_to_string(&path).expect("the fixture's JSON");
    let json: Value = text.parse().expect("JSON");
    let modes: Vec<u32> = json["reference"]
        .as_array()
        .expect("the reference values")
        .iter()
        .map(|r| u32::try_from(r["mode"].as_u64().expect("a mode")).expect("a mode's id"))
        .collect();
    let at = text.find("\"reference\"").expect("the reference values");
    let body = &text[at..];
    let outputs = runs(body, "\"outputs\": [", ']');
    let targets = runs(body, "\"targets\": [", ']');
    let inputs = runs(body, "\"inputs\": {", '}');
    assert_eq!(
        (outputs.len(), targets.len(), inputs.len()),
        (modes.len(), modes.len(), modes.len())
    );
    let numbers = |run: &str| -> Vec<f64> {
        run.split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.parse().unwrap_or_else(|_| panic!("no number: {t}")))
            .collect()
    };
    (modes.into_iter().enumerate())
        .map(|(n, mode)| Reference {
            mode,
            inputs: (inputs[n].split(','))
                .filter(|t| !t.trim().is_empty())
                .map(|pair| {
                    let (key, value) = pair.rsplit_once(':').expect("a key and its value");
                    let key = key.trim().trim_matches('"').to_owned();
                    (key, value.trim().parse().expect("a number"))
                })
                .collect(),
            outputs: numbers(outputs[n]),
            targets: numbers(targets[n]),
        })
        .collect()
}

/// The text of each run in `body` that starts after `open` and ends at `close`.
fn runs<'a>(body: &'a str, open: &str, close: char) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find(open) {
        let from = &rest[start + open.len()..];
        let end = from.find(close).expect("the run's end");
        out.push(&from[..end]);
        rest = &from[end..];
    }
    out
}
