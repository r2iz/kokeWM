// SPDX-License-Identifier: GPL-3.0-or-later
//! The wire fixtures of version 5 (m8-stage5-freeze 4; the drafts of step K1): bytes that Rust
//! and C# read alike, in `proto/kokewm/policy/v1/testdata/tier5/`, in the shape of version 4's
//! (`tier4_fixtures.rs`; `"version"` absent: 5; a frame's expectation may name the `"session"`
//! it is read in, over the fixture's).
//!
//! An expectation of a frame from the policy is what koke-policy makes of its commands in a
//! batch of the session's version: `{"read": "commands", "versions": [each command's
//! version], "refused": [{"kind", "reason", "index"}], "rejected": [{"index", "why"}] (commands
//! refused whole), "ui_slots", "text_shadows": [the counts of text shadows of each style that
//! has them, after the batch, node by node depth first and each node's base, hover and pressed
//! style in that order], "cursors": [{"id", "live": its buttons or null}] (the cursors after
//! the batch), "overviews": [{"id", "drops", "sends"}] (the modes the batch declared),
//! "turning": [{"id", "chase_ms", "spin_back_ms", "us_per_degree"}] (each binding with a chase,
//! a spin back or milliseconds per degree of the cursors after the batch, depth first: the
//! cursor's id, the timed chase's milliseconds or null (a spring, none or no chase), the spin
//! back's milliseconds or null, and its milliseconds per degree in whole microseconds)}` (the last
//! five only where given), or `{"error": "BadEnum <field> <value>"}` (the reader drops the whole
//! frame). Of a frame to the policy: `{"event": {"window_changed":
//! {"reason", "overview", "to_version_4"}}}` (`to_version_4`: the mode a session of version 4
//! is told, none).
//!
//! The drafts' `.frames` were made from their JSON with protoc's descriptor and python-protobuf's
//! `json_format` (step K1, which writes no C#); the C# `Tier5FixtureTests` of step K2 read the
//! same JSON and make each `<name>.frames` with `KOKE_REGEN=1`, which must leave them as they
//! are. The final ones are F's.

use std::path::{Path, PathBuf};

use koke_policy::bundle;
use koke_policy::contract::ui::{UiAnimation, UiNode};
use koke_policy::contract::{
    ChangeReason, Command, CursorLook, DeclarationKind, DeclarationRefusal, Event, FromPolicy,
    OverviewAction, OverviewTrigger, OwnerKind, RefusedDeclaration, ToPolicy, World,
};
use koke_policy::cursor::CursorDeclarations;
use koke_policy::overview::OverviewChange;
use koke_policy::tier;
use koke_policy::ui::UiDeclarations;
use koke_policy::wire::{Decoder, MAX_FRAME, WireError};
use serde_json::{Map, Value, json};

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier5"
);

/// The fixtures of m8-stage5-freeze 4: K1's five drafts, F's sixth (the table's
/// `unknown-enum-to-policy-tier5`, made from the policy: a `UiProperty` goes no other way) and
/// the amendment's `cursor-turning` (judgment-log 132.4).
const NAMES: [&str; 7] = [
    "cursor-live",
    "cursor-turning",
    "mixed-tier4-tier5",
    "overview-send",
    "stripped-for-tier4",
    "text-shadows",
    "unknown-enum-from-policy-tier5",
];

fn json_of(name: &str) -> Value {
    let path = Path::new(DIR).join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn frames_of(name: &str) -> Vec<u8> {
    let path = Path::new(DIR).join(format!("{name}.frames"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_fixtures_are_the_ones_the_freeze_names() {
    let mut found: Vec<String> = std::fs::read_dir(DIR)
        .unwrap_or_else(|e| panic!("{DIR}: {e}"))
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .map(|path: PathBuf| {
            path.file_stem()
                .and_then(|s| s.to_str())
                .expect("a UTF-8 name")
                .to_owned()
        })
        .collect();
    found.sort();
    assert_eq!(found, NAMES);
    for name in NAMES {
        let fixture = json_of(name);
        let fields = fixture.as_object().expect("an object");
        assert!(
            fields.keys().all(|k| {
                ["about", "direction", "version", "frames", "expect"].contains(&k.as_str())
            }),
            "{name}: {fields:?}"
        );
        assert!(
            !fixture["about"].as_str().unwrap_or_default().is_empty(),
            "{name}"
        );
        assert_eq!(
            fixture["frames"].as_array().map(Vec::len),
            fixture["expect"].as_array().map(Vec::len),
            "{name}: an expectation for each frame"
        );
    }
}

fn world() -> World {
    World {
        serial: 1,
        outputs: Vec::new(),
        windows: Vec::new(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    }
}

fn kind_name(kind: DeclarationKind) -> String {
    format!("{kind:?}").to_uppercase()
}

fn reason_name(reason: Option<DeclarationRefusal>) -> Value {
    reason.map_or(Value::Null, |r| json!(format!("{r:?}").to_uppercase()))
}

fn refused_summary(refused: &RefusedDeclaration) -> Value {
    json!({
        "kind": kind_name(refused.kind),
        "reason": reason_name(refused.reason),
        "index": refused.index,
    })
}

/// The counts of `node`'s styles' text shadows (the module's head), and then its children's.
fn text_shadows_of(node: &UiNode, counts: &mut Vec<usize>) {
    for style in [&node.style, &node.hover, &node.pressed]
        .into_iter()
        .flatten()
    {
        if let Some(items) = &style.text_shadows {
            counts.push(items.len());
        }
    }
    for child in &node.children {
        text_shadows_of(child, counts);
    }
}

/// Each binding of `node` and its children with a chase, a spin back or milliseconds per
/// degree, as the cursor `id`'s (the module's head).
fn turning_of(node: &UiNode, id: u32, out: &mut Vec<Value>) {
    for binding in &node.bindings {
        if binding.chase.is_none()
            && binding.spin_back.is_none()
            && binding.spin_back_ms_per_degree == 0.0
        {
            continue;
        }
        let chase_ms = match &binding.chase {
            Some(UiAnimation::Timed(spec)) => json!(spec.duration_ms),
            _ => Value::Null,
        };
        let spin_back_ms =
            (binding.spin_back.as_ref()).map_or(Value::Null, |spin| json!(spin.duration_ms));
        let us_per_degree = (f64::from(binding.spin_back_ms_per_degree) * 1000.0).round();
        out.push(json!({
            "id": id,
            "chase_ms": chase_ms,
            "spin_back_ms": spin_back_ms,
            "us_per_degree": us_per_degree as i64,
        }));
    }
    for child in &node.children {
        turning_of(child, id, out);
    }
}

/// What koke-policy makes of `commands` in a batch of `session` (the module's head).
fn commands_summary(commands: Vec<Command>, session: u32) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("read".into(), json!("commands"));
    out.insert(
        "versions".into(),
        json!(commands.iter().map(Command::version).collect::<Vec<_>>()),
    );
    let checked = bundle::check(commands, &world(), session);
    let ui = UiDeclarations::default().apply(&checked.declared.ui, &world(), &|_: &[u8]| true, &());
    let cursors = CursorDeclarations::default().apply(&checked.declared.cursors, &|_: &[u8]| true);
    let refused: Vec<Value> = checked
        .declarations_refused()
        .iter()
        .chain(&ui.refused)
        .chain(&cursors.refused)
        .map(refused_summary)
        .collect();
    out.insert("refused".into(), json!(refused));
    let rejected: Vec<Value> = checked
        .refused
        .iter()
        .map(|(index, why)| {
            let why = format!("{why:?}");
            let name = why
                .split([' ', '(', '{'])
                .next()
                .unwrap_or_default()
                .to_owned();
            json!({"index": index, "why": name})
        })
        .collect();
    out.insert("rejected".into(), json!(rejected));
    out.insert("ui_slots".into(), json!(ui.declarations.slots().count()));
    let mut counts = Vec::new();
    for (_, _, decoration) in ui.declarations.slots() {
        text_shadows_of(&decoration.root, &mut counts);
    }
    out.insert("text_shadows".into(), json!(counts));
    let held: Vec<Value> = cursors
        .declarations
        .cursors()
        .map(|(id, cursor)| json!({"id": id.0, "live": cursor.live.map(|l| l.buttons)}))
        .collect();
    out.insert("cursors".into(), json!(held));
    let mut turning = Vec::new();
    for (id, cursor) in cursors.declarations.cursors() {
        if let CursorLook::Tree(root) = &cursor.look {
            turning_of(root, id.0, &mut turning);
        }
    }
    out.insert("turning".into(), json!(turning));
    let overviews: Vec<Value> = checked
        .declared
        .overviews
        .iter()
        .filter_map(|change| match change {
            OverviewChange::Declare { declare, .. } => {
                let body = declare.body.as_ref()?;
                let drops = (body.inputs.iter())
                    .filter(|i| matches!(i.on, OverviewTrigger::Drop(_)))
                    .count();
                let sends = (body.inputs.iter())
                    .filter(|i| matches!(i.action, Some(OverviewAction::SendWindow(_))))
                    .count();
                Some(json!({"id": declare.id.0, "drops": drops, "sends": sends}))
            }
            _ => None,
        })
        .collect();
    out.insert("overviews".into(), json!(overviews));
    out
}

/// What a frame to the policy says (the module's head).
fn to_policy_summary(read: Result<Option<ToPolicy>, WireError>) -> Value {
    match read {
        Ok(Some(msg @ ToPolicy::Event(Event::WindowChanged { .. }))) => {
            let ToPolicy::Event(Event::WindowChanged {
                reason, overview, ..
            }) = &msg
            else {
                unreachable!("a window's change");
            };
            let to_version_4 = match tier::outgoing(msg.clone(), 4) {
                Some(ToPolicy::Event(Event::WindowChanged { overview, .. })) => {
                    json!(overview.map(|m| m.0))
                }
                other => panic!("a session of version 4 is told {other:?}"),
            };
            json!({"event": {"window_changed": {
                "reason": match reason {
                    ChangeReason::Interactive => "INTERACTIVE",
                    other => panic!("{other:?}"),
                },
                "overview": overview.map(|m| m.0),
                "to_version_4": to_version_4,
            }}})
        }
        other => panic!("not a window's change: {other:?}"),
    }
}

/// `actual` holds every key of `expect` with its value.
fn assert_as_expected(at: &str, actual: &Map<String, Value>, expect: &Value) {
    for (key, want) in expect.as_object().expect("an object") {
        if key == "session" {
            continue;
        }
        assert_eq!(actual.get(key), Some(want), "{at}: {key} of {actual:?}");
    }
}

#[test]
fn the_fixtures_read_as_they_expect() {
    for name in NAMES {
        let fixture = json_of(name);
        let version = fixture["version"].as_u64().unwrap_or(5);
        let frames = fixture["frames"].as_array().expect("frames");
        let mut decoder = Decoder::new(MAX_FRAME);
        decoder.push(&frames_of(name));
        for (at, (frame, expect)) in frames
            .iter()
            .zip(fixture["expect"].as_array().expect("expect"))
            .enumerate()
        {
            let to_policy = match fixture["direction"].as_str() {
                Some("both") => frame.get("to_policy").is_some(),
                Some("to_policy") => true,
                _ => false,
            };
            let at = format!("{name} frame {at}");
            if to_policy {
                let actual = to_policy_summary(decoder.next_message::<ToPolicy>());
                assert_eq!(&actual, expect, "{at}");
                continue;
            }
            let session = expect["session"].as_u64().unwrap_or(version);
            let read = decoder.next_message::<FromPolicy>();
            if let Some(error) = expect.get("error") {
                let Err(WireError::BadEnum { field, value }) = read else {
                    panic!("{at}: {read:?}, not a BadEnum");
                };
                assert_eq!(&json!(format!("BadEnum {field} {value}")), error, "{at}");
                continue;
            }
            let Ok(Some(FromPolicy::Commands(commands))) = read else {
                panic!("{at}: a frame of commands");
            };
            let session = u32::try_from(session).expect("a version");
            assert_as_expected(&at, &commands_summary(commands, session), expect);
        }
        assert!(
            decoder
                .next_message::<FromPolicy>()
                .expect("whole")
                .is_none(),
            "{name}: no frame past the expectations"
        );
    }
}
