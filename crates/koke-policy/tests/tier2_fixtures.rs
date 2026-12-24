// SPDX-License-Identifier: GPL-3.0-or-later
//! The wire fixtures of version 2 (m4-stage2-freeze 8): bytes that Rust and C# read alike, in
//! `proto/kokewm/policy/v1/testdata/tier2/`. The C# tests read them too (`Tier2FixtureTests`).
//!
//! ```json
//! {"about": "what the fixture shows",
//!  "direction": "to_policy" | "from_policy",
//!  "frames": [ToPolicy or FromPolicy, ...], // the protobuf JSON of each frame
//!  "cut": 5,                                // optional: the stream ends this many bytes early
//!  "recipe": {...},                         // instead of frames: see frame-1mib.json
//!  "expect": [Expectation, ...]}            // one for each frame
//! ```
//!
//! `<name>.frames` holds the frames as they go on the wire (each body after its length as a
//! varint), and is what both sides read: the C# tests make it from `frames` (`KOKE_REGEN=1`)
//! and check it against them. An expectation of a frame to the policy is what the host holds
//! after it: `{"follow": "held" | "resync" | "dropped" | "forgot", "refused": why (optional),
//! "world": Summary | null}`, or `{"incomplete": true}` for the frame the stream ends inside.
//! A Summary is `{"serial", "outputs": [ids], "windows": [{"id": "index.generation",
//! "title"}], "stack": [ids], "focus": id | null, "keyboard": "WINDOW"…, "groups": [ids]}`. An
//! expectation of a frame from the policy is what kokeWM reads: `{"read": "commands" |
//! "answer" | "resync", "transitions": ["unspecified" | "none" | "animate" | "refused"]}`
//! (each transition the message carries, as `transition::check` takes it), or `{"error":
//! "BadEnum <field> <value>"}`.

use std::path::{Path, PathBuf};

use koke_policy::contract::{
    AnimationSpec, Command, Effect, FromPolicy, OwnerKind, PolicyWindowId, Rect, Reply, ToPolicy,
    WindowInfo, WindowState, World,
};
use koke_policy::delta::{DeltaError, Follow, Replica, apply};
use koke_policy::transition::{self, Kind};
use koke_policy::wire::{Decoder, Encoder, MAX_FRAME, WireError};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier2"
);

/// The fixtures m4-stage2-freeze 8 names, each of them there.
const NAMES: [&str; 11] = [
    "empty-parts",
    "focus-cleared",
    "frame-1mib",
    "reconnect-serial",
    "remove-and-update",
    "resync-twice-from-policy",
    "resync-twice-to-policy",
    "stalled-reader",
    "unknown-enum-from-policy",
    "unknown-enum-to-policy",
    "unspecified-effect",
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
                ["about", "direction", "frames", "cut", "recipe", "expect"].contains(&k.as_str())
            }),
            "{name}: {fields:?}"
        );
        assert!(
            !fixture["about"].as_str().unwrap_or_default().is_empty(),
            "{name}"
        );
        if let Some(frames) = fixture["frames"].as_array() {
            assert_eq!(
                frames.len(),
                fixture["expect"].as_array().map_or(0, Vec::len),
                "{name}: an expectation for each frame"
            );
        }
    }
}

fn id_text(id: PolicyWindowId) -> String {
    format!("{}.{}", id.index, id.generation)
}

fn owner_name(kind: OwnerKind) -> &'static str {
    match kind {
        OwnerKind::None => "NONE",
        OwnerKind::Window => "WINDOW",
        OwnerKind::Popup => "POPUP",
        OwnerKind::Layer => "LAYER",
        OwnerKind::Lock => "LOCK",
    }
}

fn summary(world: Option<&World>) -> Value {
    let Some(world) = world else {
        return Value::Null;
    };
    json!({
        "serial": world.serial,
        "outputs": world.outputs.iter().map(|o| o.id.0).collect::<Vec<_>>(),
        "windows": world
            .windows
            .iter()
            .map(|w| json!({"id": id_text(w.id), "title": w.title}))
            .collect::<Vec<_>>(),
        "stack": world.stack.iter().copied().map(id_text).collect::<Vec<_>>(),
        "focus": world.window_focus.map(id_text),
        "keyboard": owner_name(world.keyboard_owner_kind),
        "groups": world.groups.iter().map(|g| g.id.0).collect::<Vec<_>>(),
    })
}

fn follow_name(follow: Follow) -> &'static str {
    match follow {
        Follow::Applied => "held",
        Follow::Resync => "resync",
        Follow::Dropped => "dropped",
    }
}

fn refusal(error: &DeltaError) -> &'static str {
    match error {
        DeltaError::Base { .. } => "Base",
        DeltaError::RemovedAndChanged(_) => "RemovedAndChanged",
        DeltaError::UnknownRemoved(_) => "UnknownRemoved",
        DeltaError::Twice(_) => "Twice",
    }
}

/// Plays a fixture to the policy as a host does (`delta::Replica`), checking each step.
fn play_to_policy(name: &str, fixture: &Value) {
    let mut decoder = Decoder::default();
    decoder.push(&frames_of(name));
    let mut replica = Replica::new();
    for (n, expect) in fixture["expect"]
        .as_array()
        .expect("expectations")
        .iter()
        .enumerate()
    {
        let at = format!("{name} frame {n}");
        if expect["incomplete"] == json!(true) {
            assert!(
                matches!(decoder.next_message::<ToPolicy>(), Ok(None)),
                "{at}: the decoder holds an incomplete frame, without an error"
            );
            continue;
        }
        let (follow, refused) = match decoder.next_message::<ToPolicy>() {
            Ok(Some(ToPolicy::Welcome { .. })) => {
                replica.welcome();
                ("forgot", None)
            }
            Ok(Some(ToPolicy::FullState(world))) => {
                replica.full(world);
                ("held", None)
            }
            Ok(Some(ToPolicy::WorldDelta(delta))) => {
                let why = replica
                    .world()
                    .and_then(|world| apply(world, &delta).err())
                    .map(|e| refusal(&e));
                let follow = follow_name(replica.delta(&delta));
                (follow, why.filter(|_| follow == "resync"))
            }
            Ok(Some(other)) => panic!("{at}: no message of the world: {other:?}"),
            Ok(None) => panic!("{at}: the stream ends before it"),
            Err(WireError::BadEnum { .. }) => (follow_name(replica.unreadable()), Some("BadEnum")),
            Err(e) => panic!("{at}: {e}"),
        };
        assert_eq!(json!(follow), expect["follow"], "{at}: what the host does");
        assert_eq!(
            refused.map_or(Value::Null, |why| json!(why)),
            expect.get("refused").cloned().unwrap_or(Value::Null),
            "{at}: why"
        );
        assert_eq!(
            summary(replica.world()),
            expect["world"],
            "{at}: the world held"
        );
    }
    assert!(
        matches!(decoder.next_message::<ToPolicy>(), Ok(None)),
        "{name}: no frame past the expectations"
    );
}

fn classify(spec: &AnimationSpec, kind: Kind) -> &'static str {
    match transition::check(spec.clone(), kind) {
        Ok(None) => "unspecified",
        Ok(Some(spec)) if spec.effect == Effect::None => "none",
        Ok(Some(_)) => "animate",
        Err(_) => "refused",
    }
}

/// Each transition `commands` carry, with the kind of change it animates, in order.
fn transitions_of(commands: &[Command], out: &mut Vec<&'static str>) {
    for command in commands {
        let found: Vec<(&AnimationSpec, Kind)> = match command {
            Command::Place { transition, .. } | Command::SetState { transition, .. } => {
                transition.iter().map(|t| (t, Kind::Resize)).collect()
            }
            Command::SetMinimized { transition, .. } => {
                transition.iter().map(|t| (t, Kind::Minimize)).collect()
            }
            Command::ActivateGroup { transition, .. } => {
                transition.iter().map(|t| (t, Kind::GroupSwitch)).collect()
            }
            Command::SetAnimationRules(rules) => rules
                .iter()
                .map(|r| (&r.spec, Kind::of(r.trigger)))
                .collect(),
            Command::DeclareSnapZones(zones) => zones
                .iter()
                .filter_map(|z| z.transition.as_ref().map(|t| (t, Kind::Resize)))
                .collect(),
            _ => Vec::new(),
        };
        out.extend(found.into_iter().map(|(spec, kind)| classify(spec, kind)));
    }
}

/// Reads a fixture from the policy as kokeWM does, checking each frame.
fn read_from_policy(name: &str, fixture: &Value) {
    let mut decoder = Decoder::default();
    decoder.push(&frames_of(name));
    for (n, expect) in fixture["expect"]
        .as_array()
        .expect("expectations")
        .iter()
        .enumerate()
    {
        let at = format!("{name} frame {n}");
        let read = decoder.next_message::<FromPolicy>();
        if let Some(error) = expect.get("error") {
            let Err(WireError::BadEnum { field, value }) = read else {
                panic!("{at}: expected {error}, read {read:?}");
            };
            assert_eq!(json!(format!("BadEnum {field} {value}")), *error, "{at}");
            continue;
        }
        let mut transitions = Vec::new();
        let kind = match read {
            Ok(Some(FromPolicy::Resync)) => "resync",
            Ok(Some(FromPolicy::Commands(commands))) => {
                transitions_of(&commands, &mut transitions);
                "commands"
            }
            Ok(Some(FromPolicy::Answer(answer))) => {
                transitions_of(&answer.along, &mut transitions);
                match &answer.reply {
                    Reply::Manage(reply) => {
                        transitions.extend(reply.open.iter().map(|t| classify(t, Kind::Open)));
                    }
                    Reply::ActivateGroup(reply) => transitions.extend(
                        reply
                            .transition
                            .iter()
                            .map(|t| classify(t, Kind::GroupSwitch)),
                    ),
                    Reply::Commands(commands) => transitions_of(commands, &mut transitions),
                    Reply::Allow(_) => {}
                }
                "answer"
            }
            other => panic!("{at}: read {other:?}"),
        };
        assert_eq!(json!(kind), expect["read"], "{at}");
        assert_eq!(
            json!(transitions),
            expect.get("transitions").cloned().unwrap_or(json!([])),
            "{at}"
        );
    }
    assert!(
        matches!(decoder.next_message::<FromPolicy>(), Ok(None)),
        "{name}: no frame past the expectations"
    );
}

#[test]
fn the_fixtures_read_as_they_expect() {
    for name in NAMES {
        let fixture = json_of(name);
        if fixture.get("recipe").is_some() {
            continue;
        }
        match fixture["direction"].as_str() {
            Some("to_policy") => play_to_policy(name, &fixture),
            Some("from_policy") => read_from_policy(name, &fixture),
            other => panic!("{name}: no direction {other:?}"),
        }
    }
}

/// The whole World of the recipe of frame-1mib.json, whose last title is `last` bytes long.
fn recipe_world(windows: u32, title: usize, last: usize) -> World {
    World {
        serial: 1,
        outputs: Vec::new(),
        windows: (1..=windows)
            .map(|index| WindowInfo {
                id: PolicyWindowId {
                    index,
                    generation: 0,
                },
                app_id: String::new(),
                title: "x".repeat(if index == windows { last } else { title }),
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 640.0,
                    height: 480.0,
                },
                output: None,
                state: WindowState::Normal,
                minimized: false,
                hidden_by_policy: false,
                parent: None,
                home: None,
                tag: String::new(),
                group: None,
                modal: false,
                toplevel_tag: String::new(),
                toplevel_description: String::new(),
            })
            .collect(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    }
}

/// A body of exactly 1 MiB is read; one byte more is refused, by the encoder and by the
/// decoder (which then ends the connection).
#[test]
fn a_frame_of_1_mib_is_read_and_one_byte_more_is_not() {
    let fixture = json_of("frame-1mib");
    let recipe = &fixture["recipe"];
    let windows = u32::try_from(recipe["windows"].as_u64().expect("windows")).expect("u32");
    let title = usize::try_from(recipe["title_bytes"].as_u64().expect("title")).expect("usize");
    let lasts = recipe["last_title_bytes"].as_array().expect("lengths");
    let expects = fixture["expect"].as_array().expect("expectations");
    assert_eq!(lasts.len(), expects.len());
    for (last, expect) in lasts.iter().zip(expects) {
        let last = usize::try_from(last.as_u64().expect("a length")).expect("usize");
        let msg = ToPolicy::FullState(recipe_world(windows, title, last));
        let frame = Encoder::new(MAX_FRAME + 1)
            .encode(msg.clone())
            .expect("the recipe fits the test's cap");
        let body_len = expect["body_bytes"].as_u64().expect("a size");
        let body = &frame[frame.len() - usize::try_from(body_len).expect("usize")..];
        assert_eq!(
            Sha256::digest(body)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            expect["sha256"].as_str().expect("a hash"),
            "{last}: the same bytes as C# makes"
        );
        let mut decoder = Decoder::default();
        decoder.push(&frame);
        let read = expect["read"].as_bool().expect("read or not");
        if read {
            assert_eq!(
                decoder.next_message::<ToPolicy>().ok().flatten(),
                Some(msg.clone())
            );
            assert!(Encoder::default().encode(msg).is_ok());
        } else {
            assert!(matches!(
                decoder.next_message::<ToPolicy>(),
                Err(WireError::TooLarge { max: MAX_FRAME })
            ));
            assert!(matches!(
                Encoder::default().encode(msg),
                Err(WireError::TooLarge { max: MAX_FRAME })
            ));
        }
    }
}
