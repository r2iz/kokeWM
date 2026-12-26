// SPDX-License-Identifier: GPL-3.0-or-later
//! The wire fixtures of version 3 (m6-stage3-freeze 4): bytes that Rust and C# read alike, in
//! `proto/kokewm/policy/v1/testdata/tier3/`, in the shape of version 2's
//! (`tier2_fixtures.rs`), with two keys more: `"version"` (the session's; absent: 3) and
//! `"world"` (`{"windows": ["index.generation", ...]}`, the windows the world kokeWM checks
//! against holds; absent: none).
//!
//! An expectation of a frame from the policy is what kokeWM makes of it:
//! `{"read": "commands" | "answer" | "image", "refused": [{"kind", "reason", "index", "slot"}],
//! "rejected": [{"index", "why"}] (commands refused whole, as `bundle::check` refuses them;
//! for an image of a lower version, "NotInVersion"), "dropped": [{"index", "why"}] (windows'
//! patches), "answers": [{"slot", "window", "rebuild_id", "applied"}], "ui": {"slots":
//! [{"slot", "revision", "nodes", "depth", "client_areas", "insets", "atoms", "combinations",
//! "insets_cases", "default_package"}], "windows": [{"slot", "window", "nodes"}]}}` (the
//! declarations after the frame; a key left out of the lists is empty), and of an answer
//! `"reply"` and `"along"` (how many). Optional checks: `"applied"` (commands that are no
//! declaration, taken), `"opacity"` (the base opacities of the first slot's nodes, depth
//! first), `"spring"` (the first slot's first spring: response, damping fraction), `"cursors"`
//! (the decoration cursors after the frame: `[{"id", "look", "scope", "form", "brightness"}]`). Or
//! `{"error": "BadEnum <field> <value>"}`. Of a frame to the policy: `{"welcome", "max_nodes"}`
//! (`max_nodes` only when the Welcome announces the UI's caps),
//! `{"world": {"windows", "outputs"}}`, `{"request": {"seq", "kind": "toplevel", "window",
//! "action", "value", "output"}}`, `{"event": {"ui" | "ui_state" | "images_evicted" |
//! "declarations_refused": ...}}`, or an error. The C# tests read them too
//! (`Tier3FixtureTests`, K3) and make each `<name>.frames` from its JSON (`KOKE_REGEN=1`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use koke_policy::bundle;
use koke_policy::contract::ui::{UiAnimation, UiContent, UiDecoration, UiNode};
use koke_policy::contract::{
    Command, DeclarationKind, DeclarationRefusal, Event, FromPolicy, OwnerKind, PolicyWindowId,
    Rect, RefusedDeclaration, Reply, RequestKind, ToPolicy, ToplevelAction, WindowInfo,
    WindowState, World,
};
use koke_policy::contract::{CursorForm, CursorLook, CursorScope};
use koke_policy::cursor::CursorDeclarations;
use koke_policy::ui::{UiDeclarations, check_image};
use koke_policy::wire::{Decoder, Encoder, MAX_FRAME, WireError};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier3"
);

/// The fixtures m6-stage3-freeze 4 names (sample 14, the decoration cursor's, since the bonus
/// is built: J-4532; samples 11 and 16 are a file a direction), each of them there.
const NAMES: [&str; 25] = [
    "declare-cursor",
    "declare-image",
    "tier2-session-tier3",
    "toplevel-answers",
    "toplevel-requests",
    "ui-animation",
    "ui-declare-default",
    "ui-depth",
    "ui-events",
    "ui-frame-1mib",
    "ui-limits",
    "ui-non-finite",
    "ui-patch-atomic",
    "ui-patch-ops",
    "ui-rebuild-answer",
    "ui-rebuild-from-policy",
    "ui-rebuild-to-policy",
    "ui-redeclare",
    "ui-rich-paint",
    "ui-state-revision",
    "ui-state-space",
    "ui-update-node",
    "unknown-enum-from-policy-tier3",
    "unknown-enum-to-policy-tier3",
    "welcome-ui-limits",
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
                [
                    "about",
                    "direction",
                    "version",
                    "world",
                    "frames",
                    "cut",
                    "recipe",
                    "expect",
                ]
                .contains(&k.as_str())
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

fn window_of(text: &str) -> PolicyWindowId {
    let (index, generation) = text.split_once('.').expect("index.generation");
    PolicyWindowId {
        index: index.parse().expect("an index"),
        generation: generation.parse().expect("a generation"),
    }
}

fn world_of(fixture: &Value) -> World {
    let windows = fixture["world"]["windows"]
        .as_array()
        .map(|ids| {
            ids.iter()
                .map(|id| WindowInfo {
                    id: window_of(id.as_str().expect("an id")),
                    app_id: "foot".into(),
                    title: "a title".into(),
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
                .collect()
        })
        .unwrap_or_default();
    World {
        serial: 1,
        outputs: Vec::new(),
        windows,
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    }
}

fn kind_name(kind: DeclarationKind) -> &'static str {
    match kind {
        DeclarationKind::AnimationRule => "ANIMATION_RULE",
        DeclarationKind::SnapZone => "SNAP_ZONE",
        DeclarationKind::Group => "GROUP",
        DeclarationKind::Image => "IMAGE",
        DeclarationKind::Ui => "UI",
        DeclarationKind::Cursor => "CURSOR",
        DeclarationKind::Effect => "EFFECT",
        DeclarationKind::Simulation => "SIMULATION",
        DeclarationKind::SimulationRule => "SIMULATION_RULE",
        DeclarationKind::Overview => "OVERVIEW",
        DeclarationKind::Shader => "SHADER",
        DeclarationKind::Overlay => "OVERLAY",
    }
}

fn reason_name(reason: Option<DeclarationRefusal>) -> Value {
    match reason {
        None => Value::Null,
        Some(DeclarationRefusal::Invalid) => json!("INVALID"),
        Some(DeclarationRefusal::Budget) => json!("BUDGET"),
        Some(DeclarationRefusal::UnknownImage) => json!("UNKNOWN_IMAGE"),
        Some(DeclarationRefusal::Stale) => json!("STALE"),
        Some(DeclarationRefusal::UnknownEffect) => json!("UNKNOWN_EFFECT"),
        Some(DeclarationRefusal::UnknownShader) => json!("UNKNOWN_SHADER"),
    }
}

fn refused_summary(refused: &RefusedDeclaration) -> Value {
    json!({
        "kind": kind_name(refused.kind),
        "reason": reason_name(refused.reason),
        "index": refused.index,
        "slot": refused.slot.map(|s| s.0),
    })
}

fn depth(node: &UiNode) -> usize {
    1 + node.children.iter().map(depth).max().unwrap_or(0)
}

fn nodes(node: &UiNode) -> Vec<&UiNode> {
    let mut out = vec![node];
    for child in &node.children {
        out.extend(nodes(child));
    }
    out
}

fn tree_summary(slot: u32, revision: u32, tree: &UiDecoration) -> Value {
    let all = nodes(&tree.root);
    let atoms = tree.space.as_ref().map_or(0, |s| s.atoms.len());
    json!({
        "slot": slot,
        "revision": revision,
        "nodes": all.len(),
        "depth": depth(&tree.root),
        "client_areas": all.iter().filter(|n| n.content == UiContent::ClientArea).count(),
        "insets": tree.insets.map(|i| json!([i.top, i.right, i.bottom, i.left])),
        "atoms": atoms,
        "combinations": 1 << atoms,
        "insets_cases": tree.insets_cases.len(),
        "default_package": tree.default_package,
    })
}

fn ui_summary(declarations: &UiDeclarations) -> Value {
    let slots: Vec<Value> = declarations
        .slots()
        .map(|(slot, revision, tree)| tree_summary(slot.0, revision, tree))
        .collect();
    let windows: Vec<Value> = declarations
        .slots()
        .flat_map(|(slot, _, _)| {
            declarations.diffs_of(slot).map(move |window| {
                let tree = declarations.instance(slot, window).expect("its tree");
                json!({"slot": slot.0, "window": id_text(window), "nodes": nodes(&tree.root).len()})
            })
        })
        .collect();
    json!({"slots": slots, "windows": windows})
}

/// The cursors kokeWM holds, in their order.
fn cursor_summary(cursors: &CursorDeclarations) -> Value {
    json!(
        cursors
            .cursors()
            .map(|(id, cursor)| json!({
                "id": id.0,
                "look": match cursor.look {
                    CursorLook::Image(_) => "image",
                    CursorLook::Tree(_) => "tree",
                },
                "scope": match cursor.scope {
                    CursorScope::Everywhere => "everywhere",
                    CursorScope::Windows(_) => "windows",
                    CursorScope::Hover(_) => "hover",
                },
                "form": match cursor.form {
                    CursorForm::Replace => "REPLACE",
                    CursorForm::Decorate => "DECORATE",
                },
                "brightness": cursor.brightness,
            }))
            .collect::<Vec<_>>()
    )
}

/// What kokeWM holds while it reads a stream from the policy.
struct Reader {
    version: u32,
    world: World,
    declarations: UiDeclarations,
    cursors: CursorDeclarations,
    images: BTreeSet<Vec<u8>>,
}

impl Reader {
    fn new(fixture: &Value) -> Self {
        Self {
            version: fixture["version"]
                .as_u64()
                .map_or(3, |v| u32::try_from(v).expect("a version")),
            world: world_of(fixture),
            declarations: UiDeclarations::default(),
            cursors: CursorDeclarations::default(),
            images: BTreeSet::new(),
        }
    }

    /// What kokeWM makes of `read`, as an expectation says it.
    fn read(&mut self, read: Result<Option<FromPolicy>, WireError>) -> Map<String, Value> {
        let mut out = Map::new();
        match read {
            Err(WireError::BadEnum { field, value }) => {
                out.insert("error".into(), json!(format!("BadEnum {field} {value}")));
            }
            Err(WireError::TooLarge { .. }) => {
                out.insert("error".into(), json!("TooLarge"));
            }
            Ok(Some(FromPolicy::Commands(commands))) => {
                out.insert("read".into(), json!("commands"));
                self.commands(commands, &mut out);
            }
            Ok(Some(FromPolicy::Answer(answer))) => {
                out.insert("read".into(), json!("answer"));
                let reply = match answer.reply {
                    Reply::Allow(allow) => format!("allow {allow}"),
                    Reply::Manage(_) => "manage".into(),
                    Reply::Commands(_) => "commands".into(),
                    Reply::ActivateGroup(_) => "activate_group".into(),
                };
                out.insert("reply".into(), json!(reply));
                out.insert("along".into(), json!(answer.along.len()));
            }
            Ok(Some(message @ FromPolicy::DeclareImage(_))) => {
                out.insert("read".into(), json!("image"));
                if message.version() > self.version {
                    out.insert("rejected".into(), json!("NotInVersion"));
                    return out;
                }
                let FromPolicy::DeclareImage(image) = message else {
                    unreachable!("matched above");
                };
                match check_image(&image) {
                    Ok(()) => {
                        self.images.insert(image.key);
                    }
                    Err(why) => {
                        out.insert("refused".into(), json!([refused_summary(&why.told())]));
                    }
                }
            }
            other => panic!("no message of the fixtures: {other:?}"),
        }
        out
    }

    fn commands(&mut self, commands: Vec<Command>, out: &mut Map<String, Value>) {
        let checked = bundle::check(commands, &self.world, self.version);
        let images = &self.images;
        let applied =
            self.declarations
                .apply(&checked.declared.ui, &self.world, &|key: &[u8]| {
                    images.contains(key)
                });
        let cursors = self
            .cursors
            .apply(&checked.declared.cursors, &|key: &[u8]| {
                images.contains(key)
            });
        let mut refused: Vec<Value> = checked
            .declarations_refused()
            .iter()
            .chain(&applied.refused)
            .chain(&cursors.refused)
            .map(refused_summary)
            .collect();
        refused.sort_by_key(|r| r["index"].as_u64());
        out.insert("refused".into(), json!(refused));
        out.insert(
            "rejected".into(),
            json!(
                checked
                    .refused
                    .iter()
                    .map(|(index, why)| {
                        let why = format!("{why:?}");
                        let name = why.split([' ', '(', '{']).next().unwrap_or_default();
                        json!({"index": index, "why": name})
                    })
                    .collect::<Vec<_>>()
            ),
        );
        out.insert("applied".into(), json!(checked.commands.len()));
        out.insert(
            "dropped".into(),
            json!(
                applied
                    .dropped
                    .iter()
                    .map(|d| json!({"index": d.index, "why": format!("{:?}", d.why)}))
                    .collect::<Vec<_>>()
            ),
        );
        out.insert(
            "answers".into(),
            json!(
                applied
                    .answers
                    .iter()
                    .map(|a| json!({
                        "slot": a.slot.0,
                        "window": id_text(a.window),
                        "rebuild_id": a.rebuild_id,
                        "applied": a.applied,
                    }))
                    .collect::<Vec<_>>()
            ),
        );
        self.declarations = applied.declarations;
        self.cursors = cursors.declarations;
        out.insert("ui".into(), ui_summary(&self.declarations));
        out.insert("cursors".into(), cursor_summary(&self.cursors));
        let first = self.declarations.slots().next().map(|(_, _, tree)| tree);
        let all = first.map(|tree| nodes(&tree.root)).unwrap_or_default();
        out.insert(
            "opacity".into(),
            json!(
                all.iter()
                    .filter_map(|n| n.style.as_ref().and_then(|s| s.opacity))
                    .collect::<Vec<_>>()
            ),
        );
        let spring = all.iter().find_map(|n| match n.animation {
            Some(UiAnimation::Spring(spring)) => {
                Some(json!([spring.response, spring.damping_fraction]))
            }
            _ => None,
        });
        out.insert("spring".into(), spring.unwrap_or(Value::Null));
    }
}

/// `actual` against `expect`: the lists are compared whole (left out: empty), the rest only
/// where `expect` has them.
fn assert_as_expected(at: &str, actual: &Map<String, Value>, expect: &Value) {
    let expect = expect.as_object().expect("an expectation");
    for key in ["refused", "rejected", "dropped", "answers"] {
        if let Some(value) = actual.get(key)
            && value.is_array()
        {
            let want = expect.get(key).cloned().unwrap_or(json!([]));
            assert_eq!(*value, want, "{at}: {key}");
        }
    }
    for (key, want) in expect {
        match key.as_str() {
            "refused" | "rejected" | "dropped" | "answers"
                if actual.get(key).is_some_and(Value::is_array) => {}
            "opacity" | "spring" => {
                let floats = |v: &Value| -> Vec<f32> {
                    v.as_array()
                        .expect("numbers")
                        .iter()
                        .map(|n| n.as_f64().expect("a number") as f32)
                        .collect()
                };
                let got = actual.get(key).unwrap_or(&Value::Null);
                assert_eq!(floats(got), floats(want), "{at}: {key}");
            }
            _ => assert_eq!(actual.get(key).unwrap_or(&Value::Null), want, "{at}: {key}"),
        }
    }
}

fn read_from_policy(name: &str, fixture: &Value, frames: &[u8]) {
    let mut decoder = Decoder::default();
    decoder.push(frames);
    let mut reader = Reader::new(fixture);
    for (n, expect) in fixture["expect"]
        .as_array()
        .expect("expectations")
        .iter()
        .enumerate()
    {
        let at = format!("{name} frame {n}");
        let actual = reader.read(decoder.next_message::<FromPolicy>());
        assert_as_expected(&at, &actual, expect);
    }
    assert!(
        matches!(decoder.next_message::<FromPolicy>(), Ok(None)),
        "{name}: no frame past the expectations"
    );
}

fn action_of(action: ToplevelAction) -> (&'static str, Value, Value) {
    match action {
        ToplevelAction::Activate => ("activate", Value::Null, Value::Null),
        ToplevelAction::Close => ("close", Value::Null, Value::Null),
        ToplevelAction::SetMinimized(v) => ("set_minimized", json!(v), Value::Null),
        ToplevelAction::SetMaximized(v) => ("set_maximized", json!(v), Value::Null),
        ToplevelAction::SetFullscreen(f) => (
            "set_fullscreen",
            json!(f.fullscreen),
            f.output.map_or(Value::Null, |o| json!(o.0)),
        ),
    }
}

fn to_policy_summary(read: Result<Option<ToPolicy>, WireError>) -> Value {
    match read {
        Err(WireError::BadEnum { field, value }) => {
            json!({"error": format!("BadEnum {field} {value}")})
        }
        Ok(Some(ToPolicy::Welcome {
            protocol_version,
            ui_limits,
            declaration_limits: None,
        })) => match ui_limits {
            Some(limits) => json!({"welcome": protocol_version, "max_nodes": limits.max_nodes}),
            None => json!({"welcome": protocol_version}),
        },
        Ok(Some(ToPolicy::FullState(world))) => {
            json!({"world": {"windows": world.windows.len(), "outputs": world.outputs.len()}})
        }
        Ok(Some(ToPolicy::Request(request))) => {
            let RequestKind::Toplevel(toplevel) = request.kind else {
                panic!("no request of the fixtures: {request:?}");
            };
            let (action, value, output) = action_of(toplevel.action);
            json!({"request": {
                "seq": request.seq,
                "kind": "toplevel",
                "window": id_text(toplevel.id),
                "action": action,
                "value": value,
                "output": output,
            }})
        }
        Ok(Some(ToPolicy::Event(event))) => json!({"event": match event {
            Event::Ui(ui) => json!({"ui": {
                "slot": ui.slot.0,
                "window": id_text(ui.window),
                "node": ui.node.0,
                "button": ui.button,
                "revision": ui.revision,
            }}),
            Event::UiState(notice) => json!({"ui_state": {
                "slot": notice.slot.0,
                "window": id_text(notice.window),
                "atoms": notice.atoms,
                "revision": notice.revision,
                "rebuild_id": notice.rebuild_id,
            }}),
            Event::ImagesEvicted { keys } => json!({"images_evicted": keys.len()}),
            Event::DeclarationsRefused(refused) => json!({"declarations_refused": refused
                .iter()
                .map(|r| {
                    let mut summary = refused_summary(r);
                    summary["image"] = json!(!r.image.is_empty());
                    summary
                })
                .collect::<Vec<_>>()}),
            other => panic!("no event of the fixtures: {other:?}"),
        }}),
        other => panic!("no message of the fixtures: {other:?}"),
    }
}

fn play_to_policy(name: &str, fixture: &Value) {
    let mut decoder = Decoder::default();
    decoder.push(&frames_of(name));
    for (n, expect) in fixture["expect"]
        .as_array()
        .expect("expectations")
        .iter()
        .enumerate()
    {
        let actual = to_policy_summary(decoder.next_message::<ToPolicy>());
        assert_eq!(actual, *expect, "{name} frame {n}");
    }
    assert!(
        matches!(decoder.next_message::<ToPolicy>(), Ok(None)),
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
            Some("from_policy") => read_from_policy(name, &fixture, &frames_of(name)),
            other => panic!("{name}: no direction {other:?}"),
        }
    }
}

// --- The recipes (samples 6, 7, 9). ---

mod recipes {
    use koke_policy::contract::ui::{
        UiCase, UiContent, UiDecoration, UiMask, UiNode, UiNodeId, UiOp, UiSlotKind, UiStyle,
        UiText,
    };
    use koke_policy::contract::{Command, FromPolicy, UiDeclare, UiPatch, UiSlotId};
    use serde_json::Value;

    pub fn node(id: u32) -> UiNode {
        UiNode::new(UiNodeId(id))
    }

    pub fn client(id: u32) -> UiNode {
        UiNode {
            content: UiContent::ClientArea,
            ..node(id)
        }
    }

    pub fn text(id: u32, literal: String) -> UiNode {
        UiNode {
            content: UiContent::Text(UiText::Literal(literal)),
            ..node(id)
        }
    }

    pub fn declaring(revision: u32, root: UiNode) -> FromPolicy {
        FromPolicy::Commands(vec![Command::UiDeclare(Box::new(UiDeclare {
            slot: UiSlotId(1),
            kind: Some(UiSlotKind::Decoration(UiDecoration {
                window_match: None,
                insets: None,
                root,
                space: None,
                insets_cases: Vec::new(),
                default_package: false,
                rebuild_on: None,
            })),
            revision,
        }))])
    }

    /// ui-depth.json: a chain of `depth` nodes, the last the client area.
    pub fn chain(revision: u32, depth: u32) -> FromPolicy {
        let mut root = client(depth);
        for id in (1..depth).rev() {
            root = UiNode {
                children: vec![root],
                ..node(id)
            };
        }
        declaring(revision, root)
    }

    /// One step of ui-limits.json; `current` is the slot's revision now.
    pub fn limit(step: &Value, revision: u32, current: u32) -> FromPolicy {
        let count = |key: &str| step[key].as_u64().map(|n| n as u32);
        if let Some(removes) = count("removes") {
            return FromPolicy::Commands(vec![Command::UiPatch(UiPatch {
                slot: UiSlotId(1),
                ops: (0..removes)
                    .map(|_| UiOp::Remove(UiNodeId(999_999)))
                    .collect(),
                window: None,
                revision: current,
                rebuild_id: None,
            })]);
        }
        let mut children: Vec<UiNode> = (0..count("client_areas").unwrap_or(1))
            .map(|n| client(if n == 0 { 2 } else { 1_000_000 + n }))
            .collect();
        let boxes = count("boxes").unwrap_or(0);
        children.extend((0..boxes).map(|n| node(3 + n)));
        let texts = step["texts"].as_array().cloned().unwrap_or_default();
        children.extend(texts.iter().enumerate().map(|(n, bytes)| {
            let bytes = bytes.as_u64().expect("a length") as usize;
            text(3 + boxes + n as u32, "a".repeat(bytes))
        }));
        if step["duplicate_id"] == Value::Bool(true) {
            children.push(node(2));
        }
        if step["zero_id"] == Value::Bool(true) {
            children.push(node(0));
        }
        let present = (step["present_on_root"] == Value::Bool(true)).then(|| UiMask::of([0]));
        declaring(
            revision,
            UiNode {
                children,
                present,
                ..node(1)
            },
        )
    }

    /// ui-frame-1mib.json's declaration of a text of `text_bytes`.
    pub fn megabyte(recipe: &Value, text_bytes: usize) -> FromPolicy {
        let number = |key: &str| recipe[key].as_u64().expect("a number") as u32;
        let (boxes, cases, extra) = (number("boxes"), number("cases"), number("extra_cases"));
        let case = UiCase {
            when: UiMask::of([0]),
            style: UiStyle {
                border_color: Some(0x1122_3344),
                opacity: Some(0.5),
                ..UiStyle::default()
            },
        };
        let mut children = vec![client(2)];
        children.extend((0..boxes).map(|n| UiNode {
            cases: vec![case.clone(); (cases + u32::from(n < extra)) as usize],
            ..node(3 + n)
        }));
        children.push(text(3 + boxes, "x".repeat(text_bytes)));
        declaring(
            1,
            UiNode {
                children,
                ..node(1)
            },
        )
    }
}

fn frame(message: FromPolicy) -> Vec<u8> {
    Encoder::new(MAX_FRAME + 1)
        .encode(message)
        .expect("a recipe fits the test's cap")
}

#[test]
fn a_tree_of_64_deep_is_taken_and_65_refused() {
    let fixture = json_of("ui-depth");
    let frames: Vec<u8> = fixture["recipe"]["depths"]
        .as_array()
        .expect("depths")
        .iter()
        .enumerate()
        .flat_map(|(n, depth)| {
            let depth = u32::try_from(depth.as_u64().expect("a depth")).expect("u32");
            frame(recipes::chain(n as u32 + 1, depth))
        })
        .collect();
    read_from_policy("ui-depth", &fixture, &frames);
}

#[test]
fn the_caps_of_a_slot_take_their_bounds_and_refuse_past_them() {
    let fixture = json_of("ui-limits");
    let steps = fixture["recipe"]["steps"].as_array().expect("steps");
    let expects = fixture["expect"].as_array().expect("expectations");
    assert_eq!(steps.len(), expects.len());
    let mut reader = Reader::new(&fixture);
    for (n, (step, expect)) in steps.iter().zip(expects).enumerate() {
        let current = reader
            .declarations
            .slots()
            .next()
            .map_or(0, |(_, revision, _)| revision);
        let message = recipes::limit(step, n as u32 + 1, current);
        let mut decoder = Decoder::default();
        decoder.push(&frame(message));
        let actual = reader.read(decoder.next_message());
        assert_as_expected(&format!("ui-limits step {n}"), &actual, expect);
    }
}

/// A body of exactly 1 MiB is read and taken; one byte more is refused, by the encoder and
/// by the decoder (version 2's sample 7).
#[test]
fn a_declaration_of_1_mib_is_read_and_one_byte_more_is_not() {
    let fixture = json_of("ui-frame-1mib");
    let recipe = &fixture["recipe"];
    let lengths = recipe["text_bytes"].as_array().expect("lengths");
    let expects = fixture["expect"].as_array().expect("expectations");
    assert_eq!(lengths.len(), expects.len());
    for (length, expect) in lengths.iter().zip(expects) {
        let length = usize::try_from(length.as_u64().expect("a length")).expect("usize");
        let message = recipes::megabyte(recipe, length);
        let bytes = frame(message.clone());
        let body_len =
            usize::try_from(expect["body_bytes"].as_u64().expect("a size")).expect("usize");
        let body = &bytes[bytes.len() - body_len..];
        assert_eq!(
            Sha256::digest(body)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            expect["sha256"].as_str().expect("a hash"),
            "{length}: the same bytes as protobuf's and C#'s"
        );
        let mut decoder = Decoder::default();
        decoder.push(&bytes);
        let read = decoder.next_message::<FromPolicy>();
        if expect["read"].as_bool().expect("read or not") {
            assert_eq!(read.as_ref().ok().cloned().flatten(), Some(message.clone()));
            let mut reader = Reader::new(&fixture);
            let actual = reader.read(read);
            assert_eq!(actual["refused"], json!([]), "inside every cap");
            assert_eq!(actual["ui"]["slots"][0]["nodes"], json!(4096));
            assert!(Encoder::default().encode(message).is_ok());
        } else {
            assert!(matches!(read, Err(WireError::TooLarge { max: MAX_FRAME })));
            assert!(matches!(
                Encoder::default().encode(message),
                Err(WireError::TooLarge { max: MAX_FRAME })
            ));
        }
    }
}
