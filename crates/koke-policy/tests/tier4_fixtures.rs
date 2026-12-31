// SPDX-License-Identifier: GPL-3.0-or-later
//! The wire fixtures of version 4 (m7-stage4-freeze 4): bytes that Rust and C# read alike, in
//! `proto/kokewm/policy/v1/testdata/tier4/`, in the shape of version 3's (`tier3_fixtures.rs`;
//! `"version"` absent: 4). The intermediate form stays bytes here: koke-ir checks programs, and
//! the app applies a batch's effects (E2, E5).
//!
//! An expectation of a frame from the policy is what koke-policy makes of it: `{"read":
//! "commands", "refused": [{"kind", "reason", "index", "slot", "declared_id"}], "rejected":
//! [{"index", "why"}] (commands refused whole), "effects": ["reset" | {"declare", "kinds",
//! "atoms", "cases", "reach", "default_package", "stands_for"} | {"forget"} | {"refused"}] (the
//! batch's effect changes, in order), "simulations": ["reset" | {"declare", "f64_slots",
//! "i32_slots", "entries", "velocity_unit", "reach", "settle_ms", "default_package"} | {"forget"} |
//! {"refused"} | {"rules"} | {"rules_refused"}] (its simulation changes, in order), "overviews":
//! ["reset" | {"declare", "revision", "source", "closing", "nodes", "for_each", "inputs",
//! "mode_values", "item_values", "frame_inputs", "drag", "wheel", "default_package"} |
//! {"forget"} | {"refused"}] (its overview changes, in order), "ui_slots"}`
//! (a key left out of the first three lists is empty; `simulations`, `overviews` and `ui_slots`
//! only where given, so that the fixtures before them keep their expectations), or `{"error": "BadEnum <field> <value>"}`. Of a frame to the policy:
//! `{"welcome", "max_nodes", "declaration_limits": {...}}` (each cap only when the Welcome
//! announces it) or `{"event": {"declarations_refused": [...]}}`. The C# tests read them too
//! (`Tier4FixtureTests`) and make each `<name>.frames` from its JSON (`KOKE_REGEN=1`).
//! A `DeclareShader` reads as `{"read": "declare_shader", "kind", "words", "refused": [{"kind",
//! "reason", "shader"}]}` (koke-policy's check of its wire form, the hash the app's sha2), a
//! message of a later version than the session's as `{"read": "dropped", "needs"}` (the app drops
//! it), an effect with a shader adds `"shader_params"` to its summary, a refusal to the policy that
//! names a shader adds `"shader": true`, and `{"event": {"shader_rejected": {"reason", "key",
//! "log"}}}` is a refusal of kokeWM's checks. A fixture
//! may hold `"reference"`: the C# reference values of its programs for fixed inputs, which
//! kokeWM's tests (O1's JOIN) evaluate through koke-ir; here only their shape is read.
//!
//! F stage 1 (sample 6, 9 and 11's to_policy half): a fixture of `"direction": "both"` holds
//! frames of either direction in a session's order, each `{"to_policy": ToPolicy}` or
//! `{"from_policy": FromPolicy}` (its `.frames` in that order); a batch's `OverviewCommand`s
//! read as `"overview_commands": [{"mode", "kind", "instance", "request"}]`, the fills of its
//! UI declarations' trees, depth first, as `"fills": ["SOLID" | "GRADIENT" | "IMAGE" |
//! "SHADER" | "SHADER_ANIMATED"]` (both only where the expectation names them), and
//! `{"event": {"overview_custom": {"mode", "action", "window", "group", "output", "revision",
//! "instance", "request"}}}` is a Custom action to the policy.
//!
//! Regenerating (`KOKE_REGEN=1` on the C# tests overwrites every `.frames` of tiers 2–4, the
//! JSON the SDK and default-package tests write, and their other goldens: koke-ir's
//! `testdata/*-sdk*.txt` and `*-default*.txt`, the tests' `Effects/Golden/` and
//! `SdkApi/records-<version>.txt`) is only for a commit whose fixture JSON, SDK or default
//! package changed, or, before the final freeze and with the user's approval, a stage-4 surface
//! change that also remakes `frozen/tier4.binpb`; review that every changed `.frames` has its
//! JSON, SDK or default-package change in the same commit, that `tier2/` and `tier3/` are
//! unchanged, that each other golden it rewrote changed only with its own cause in that commit,
//! and never commit a `.frames` whose JSON and generator did not change (that is a wire change).

use std::path::{Path, PathBuf};

use koke_policy::bundle;
use koke_policy::contract::ui::{UiAnimation, UiFill, UiNode, UiSlotKind};
use koke_policy::contract::{
    Command, DeclarationKind, DeclarationLimits, DeclarationRefusal, DeclareEffect, Effect,
    EffectBody, EffectCase, EffectChannel, EffectId, EffectInput, EffectKind, EffectLook,
    EffectMotion, EffectOutput, EffectPrecision, EffectSegment, EffectSymbol, EffectValue, Event,
    FromPolicy, IrProgram, IrSymbol, OwnerKind, RefusedDeclaration, ToPolicy, World,
};
use koke_policy::contract::{
    DeclareOverview, OverviewClosing, OverviewCommandKind, OverviewCustom, OverviewSnap,
    OverviewSource, OverviewSymbol,
};
use koke_policy::contract::{DeclareShader, ShaderKind};
use koke_policy::contract::{
    DeclareSimulation, SimulationChoice, SimulationRule, SimulationSymbol,
};
use koke_policy::effect::EffectChange;
use koke_policy::overview::OverviewChange;
use koke_policy::shader::{self, KeyDigest};
use koke_policy::simulation::{MESH_SLOTS, SimulationChange};
use koke_policy::ui::{UiChange, UiDeclarations};
use koke_policy::wire::{Decoder, Encoder, MAX_FRAME, WireError};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};

/// The app's digest (sha2), as kokeWM gives koke-policy's shader check.
struct Sha2;

impl KeyDigest for Sha2 {
    fn sha256(&self, parts: &[&[u8]]) -> [u8; 32] {
        let mut hash = Sha256::new();
        for part in parts {
            hash.update(part);
        }
        hash.finalize().into()
    }
}

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/testdata/tier4"
);

/// The effects' fixtures of m7-stage4-freeze 4 (wave E, round 1: samples 2, 3, 10's effect
/// part, 11's from_policy half, 12 and 13; the refusals of version 4 to the policy; the SDK's
/// four sample effects, `effects-sdk`; E4: sample 1, the default package, `effects-default`; S3's
/// WIRE: sample 4, the default package's Wobbly, `simulation-default`; O1's KO: the overview
/// sample, `overview-sample`; O4's DEF: the default package's overview modes, `overview-default`;
/// G's KS: samples 7–9's shaders as the SDK's helper compiles them, `shader-sample`, and sample
/// 8's refusals of them to the policy, `shader-rejected-tier4`; F stage 1's CONTRACT: sample 6,
/// `overview-custom`, sample 9's animated fill, `ui-shader-fill`, and sample 11's to_policy half,
/// `unknown-enum-to-policy-tier4`).
const NAMES: [&str; 17] = [
    "commands-frame-edge",
    "declarations-refused-tier4",
    "effect-cases",
    "effect-limits",
    "effects-default",
    "effects-sdk",
    "overview-custom",
    "overview-default",
    "overview-sample",
    "shader-rejected-tier4",
    "shader-sample",
    "simulation-default",
    "tier3-session-tier4",
    "ui-shader-fill",
    "unknown-enum-from-policy-tier4",
    "unknown-enum-to-policy-tier4",
    "welcome-declaration-limits",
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
                    "frames",
                    "recipe",
                    "expect",
                    "reference",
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
        "declared_id": refused.declared_id,
    })
}

fn effect_name(effect: Effect) -> &'static str {
    match effect {
        Effect::Unspecified => "UNSPECIFIED",
        Effect::None => "NONE",
        Effect::Fade => "FADE",
        Effect::Zoom => "ZOOM",
        Effect::Zap => "ZAP",
        Effect::Squeezimize => "SQUEEZIMIZE",
        Effect::Slide => "SLIDE",
        Effect::Crossfade => "CROSSFADE",
    }
}

fn change_summary(change: &EffectChange) -> Value {
    match change {
        EffectChange::Reset => json!("reset"),
        EffectChange::Declare { declare, .. } => match &declare.body {
            None => json!({"forget": declare.id.0}),
            Some(body) => {
                let mut summary = json!({
                    "declare": declare.id.0,
                    "kinds": body.kinds.len(),
                    "atoms": body.atoms.len(),
                    "cases": body.cases.len(),
                    "reach": body.reach,
                    "default_package": declare.default_package,
                    "stands_for": declare.stands_for.map(effect_name),
                });
                if let Some(shader) = &body.shader {
                    summary["shader_params"] = json!(shader.params.len());
                }
                summary
            }
        },
        EffectChange::Refused { id, .. } => json!({"refused": id.0}),
    }
}

fn simulation_summary(change: &SimulationChange) -> Value {
    match change {
        SimulationChange::Reset => json!("reset"),
        SimulationChange::Declare { declare, .. } => match &declare.body {
            None => json!({"forget": declare.id.0}),
            Some(body) => json!({
                "declare": declare.id.0,
                "f64_slots": body.f64_slots,
                "i32_slots": body.i32_slots,
                "entries": body.entries().map(|(name, _)| name).collect::<Vec<_>>(),
                "velocity_unit": body.mesh.as_ref().map(|m| m.velocity_unit),
                "reach": body.reach,
                "settle_ms": body.settle_ms,
                "default_package": declare.default_package,
            }),
        },
        SimulationChange::Refused { id, .. } => json!({"refused": id.0}),
        SimulationChange::Rules { rules, .. } => json!({"rules": rules.len()}),
        SimulationChange::RulesRefused { why, .. } => json!({"rules_refused": why.rule}),
    }
}

fn overview_summary(change: &OverviewChange) -> Value {
    match change {
        OverviewChange::Reset => json!("reset"),
        OverviewChange::Declare { declare, .. } => overview_declared(declare),
        OverviewChange::Refused { id, .. } => json!({"refused": id.0}),
    }
}

fn overview_declared(declare: &DeclareOverview) -> Value {
    let Some(body) = &declare.body else {
        return json!({"forget": declare.id.0});
    };
    let source = match body.source {
        OverviewSource::GroupGrid => "GROUP_GRID",
        OverviewSource::GroupRow => "GROUP_ROW",
        OverviewSource::OutputWindows => "OUTPUT_WINDOWS",
        OverviewSource::ShownOutputWindows => "SHOWN_OUTPUT_WINDOWS",
    };
    let closing = match body.closing {
        OverviewClosing::AtOnce => "AT_ONCE",
        OverviewClosing::AfterMotion => "AFTER_MOTION",
        OverviewClosing::AfterMotionAndAnswer => "AFTER_MOTION_AND_ANSWER",
    };
    let frame_inputs: Vec<String> = body
        .frame
        .iter()
        .flat_map(|p| &p.inputs)
        .map(input_name)
        .collect();
    let drag = body.drag.as_ref().map(|d| match d.snap_to {
        None => "free",
        Some(OverviewSnap::Multiple(_)) => "snap",
        Some(OverviewSnap::Pages(_)) => "pages",
    });
    json!({
        "declare": declare.id.0,
        "revision": declare.revision,
        "source": source,
        "closing": closing,
        "nodes": body.nodes.len(),
        "for_each": body.nodes.iter().filter(|n| n.for_each).count(),
        "inputs": body.inputs.len(),
        "mode_values": body.mode_values.len(),
        "item_values": body.item_values.len(),
        "frame_inputs": frame_inputs,
        "drag": drag,
        "wheel": body.wheel.is_some(),
        "default_package": declare.default_package,
    })
}

/// An overview program's input as the fixtures name it: the symbol's name, `value:<place>` or
/// `config:<path>`.
fn input_name(symbol: &IrSymbol) -> String {
    match symbol {
        IrSymbol::Overview(s) => overview_symbol_name(*s).to_owned(),
        IrSymbol::OverviewValue(at) => format!("value:{at}"),
        IrSymbol::Config(path) => format!("config:{path}"),
        other => panic!("no overview input: {other:?}"),
    }
}

fn overview_symbol_name(symbol: OverviewSymbol) -> &'static str {
    const NAMES: [&str; 16] = [
        "open",
        "index",
        "count",
        "choice",
        "choice_motion",
        "drag_x",
        "drag_y",
        "wheel",
        "output_width",
        "output_height",
        "item_left",
        "item_top",
        "item_right",
        "item_bottom",
        "rows",
        "columns",
    ];
    let at = OverviewSymbol::ALL
        .iter()
        .position(|s| *s == symbol)
        .expect("a symbol of the table");
    NAMES[at]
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

/// What kokeWM holds while it reads a stream from the policy.
struct Reader {
    version: u32,
    ui: UiDeclarations,
}

impl Reader {
    fn new(fixture: &Value) -> Self {
        Self {
            version: fixture["version"]
                .as_u64()
                .map_or(4, |v| u32::try_from(v).expect("a version")),
            ui: UiDeclarations::default(),
        }
    }

    fn read(&mut self, read: Result<Option<FromPolicy>, WireError>) -> Map<String, Value> {
        let mut out = Map::new();
        match read {
            Err(WireError::BadEnum { field, value }) => {
                out.insert("error".into(), json!(format!("BadEnum {field} {value}")));
            }
            Err(WireError::TooLarge { .. }) => {
                out.insert("error".into(), json!("TooLarge"));
            }
            Ok(Some(message)) if message.version() > self.version => {
                // The app drops a message of a later version than the session's (warned once).
                out.insert("read".into(), json!("dropped"));
                out.insert("needs".into(), json!(message.version()));
            }
            Ok(Some(FromPolicy::Commands(commands))) => {
                out.insert("read".into(), json!("commands"));
                self.commands(commands, &mut out);
            }
            Ok(Some(FromPolicy::DeclareShader(shader))) => {
                out.insert("read".into(), json!("declare_shader"));
                Self::shader(shader, &mut out);
            }
            other => panic!("no message of the fixtures: {other:?}"),
        }
        out
    }

    /// A `DeclareShader` as koke-policy's check takes it (the hash is the app's sha2): its kind
    /// and words, or its refusal (kind, reason and whether it names the key).
    fn shader(shader: DeclareShader, out: &mut Map<String, Value>) {
        match shader::check(shader, &Sha2) {
            Ok(checked) => {
                let kind = match checked.kind {
                    ShaderKind::WindowPlane => "WINDOW_PLANE",
                    ShaderKind::WindowMesh => "WINDOW_MESH",
                    ShaderKind::UiFill => "UI_FILL",
                };
                out.insert("kind".into(), json!(kind));
                out.insert("words".into(), json!(checked.words.len()));
                out.insert("refused".into(), json!([]));
            }
            Err(refused) => {
                let told = refused.told();
                out.insert(
                    "refused".into(),
                    json!([{
                        "kind": kind_name(told.kind),
                        "reason": reason_name(told.reason),
                        "shader": !told.shader.is_empty(),
                    }]),
                );
            }
        }
    }

    fn commands(&mut self, commands: Vec<Command>, out: &mut Map<String, Value>) {
        let checked = bundle::check(commands, &world(), self.version);
        let applied = self
            .ui
            .apply(&checked.declared.ui, &world(), &|_: &[u8]| false, &());
        let refused: Vec<Value> = checked
            .declarations_refused()
            .iter()
            .chain(&applied.refused)
            .map(refused_summary)
            .collect();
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
        out.insert(
            "effects".into(),
            json!(
                checked
                    .declared
                    .effects
                    .iter()
                    .map(change_summary)
                    .collect::<Vec<_>>()
            ),
        );
        out.insert(
            "simulations".into(),
            json!(
                checked
                    .declared
                    .simulations
                    .iter()
                    .map(simulation_summary)
                    .collect::<Vec<_>>()
            ),
        );
        out.insert(
            "overviews".into(),
            json!(
                checked
                    .declared
                    .overviews
                    .iter()
                    .map(overview_summary)
                    .collect::<Vec<_>>()
            ),
        );
        self.ui = applied.declarations;
        out.insert("ui_slots".into(), json!(self.ui.slots().count()));
        let answers: Vec<Value> = checked
            .commands
            .iter()
            .filter_map(|c| match c.get() {
                Command::Overview(answer) => Some(json!({
                    "mode": answer.mode.0,
                    "kind": match answer.kind {
                        OverviewCommandKind::Close => "CLOSE",
                        OverviewCommandKind::Choose => "CHOOSE",
                    },
                    "instance": answer.instance,
                    "request": answer.request,
                })),
                _ => None,
            })
            .collect();
        out.insert("overview_commands".into(), json!(answers));
        let mut fills = Vec::new();
        for change in &checked.declared.ui {
            if let UiChange::Declare { declare, .. } = change
                && let Some(UiSlotKind::Decoration(decoration)) = &declare.kind
            {
                fills_of(&decoration.root, &mut fills);
            }
        }
        out.insert("fills".into(), json!(fills));
    }
}

/// The fills of `node`'s styles (base, hover, pressed, cases) and then of its children's, by
/// kind.
fn fills_of(node: &UiNode, fills: &mut Vec<&'static str>) {
    let styles = [&node.style, &node.hover, &node.pressed]
        .into_iter()
        .flatten()
        .chain(node.cases.iter().map(|c| &c.style));
    for fill in styles.filter_map(|style| style.fill.as_ref()) {
        fills.push(match fill {
            UiFill::Solid(_) => "SOLID",
            UiFill::Gradient(_) => "GRADIENT",
            UiFill::Image(_) => "IMAGE",
            UiFill::Shader(shader) if shader.animated => "SHADER_ANIMATED",
            UiFill::Shader(_) => "SHADER",
        });
    }
    for child in &node.children {
        fills_of(child, fills);
    }
}

/// `actual` against `expect`: the lists of the refusals and the effects are compared whole (left
/// out: empty), the rest (the simulations' changes too) only where `expect` has them.
fn assert_as_expected(at: &str, actual: &Map<String, Value>, expect: &Value) {
    let expect = expect.as_object().expect("an expectation");
    for key in ["refused", "rejected", "effects"] {
        if let Some(value) = actual.get(key) {
            let want = expect.get(key).cloned().unwrap_or(json!([]));
            assert_eq!(*value, want, "{at}: {key}");
        }
    }
    for (key, want) in expect {
        if !["refused", "rejected", "effects"].contains(&key.as_str()) {
            assert_eq!(actual.get(key).unwrap_or(&Value::Null), want, "{at}: {key}");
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
        let actual = reader.read(decoder.next_message::<FromPolicy>());
        assert_as_expected(&format!("{name} frame {n}"), &actual, expect);
    }
    assert!(
        matches!(decoder.next_message::<FromPolicy>(), Ok(None)),
        "{name}: no frame past the expectations"
    );
}

fn limits_summary(limits: &DeclarationLimits) -> Value {
    let DeclarationLimits {
        effect_cost,
        concurrent_user_effects,
        effects,
        program_bytes,
        program_inputs,
        simulation_step_cost,
        simulation_event_cost,
        simulations,
        simulation_slots,
        simulation_rules,
        overview_cost,
        overview_total_cost,
        overview_modes,
        overview_inputs,
        shader_bytes,
        shader_instructions,
        shader_samples,
        shaders,
        shader_store_bytes,
    } = *limits;
    json!({
        "effect_cost": effect_cost,
        "concurrent_user_effects": concurrent_user_effects,
        "effects": effects,
        "program_bytes": program_bytes,
        "program_inputs": program_inputs,
        "simulation_step_cost": simulation_step_cost,
        "simulation_event_cost": simulation_event_cost,
        "simulations": simulations,
        "simulation_slots": simulation_slots,
        "simulation_rules": simulation_rules,
        "overview_cost": overview_cost,
        "overview_total_cost": overview_total_cost,
        "overview_modes": overview_modes,
        "overview_inputs": overview_inputs,
        "shader_bytes": shader_bytes,
        "shader_instructions": shader_instructions,
        "shader_samples": shader_samples,
        "shaders": shaders,
        "shader_store_bytes": shader_store_bytes,
    })
}

fn to_policy_summary(read: Result<Option<ToPolicy>, WireError>) -> Value {
    match read {
        Err(WireError::BadEnum { field, value }) => {
            json!({"error": format!("BadEnum {field} {value}")})
        }
        Ok(Some(ToPolicy::Welcome {
            protocol_version,
            ui_limits,
            declaration_limits,
        })) => {
            let mut welcome = Map::new();
            welcome.insert("welcome".into(), json!(protocol_version));
            if let Some(ui) = ui_limits {
                welcome.insert("max_nodes".into(), json!(ui.max_nodes));
            }
            if let Some(limits) = &declaration_limits {
                welcome.insert("declaration_limits".into(), limits_summary(limits));
            }
            Value::Object(welcome)
        }
        Ok(Some(ToPolicy::Event(Event::DeclarationsRefused(refused)))) => {
            json!({"event": {"declarations_refused": refused
                .iter()
                .map(|r| {
                    let mut summary = refused_summary(r);
                    summary["image"] = json!(!r.image.is_empty());
                    if !r.shader.is_empty() {
                        summary["shader"] = json!(true);
                    }
                    summary
                })
                .collect::<Vec<_>>()}})
        }
        Ok(Some(ToPolicy::Event(Event::OverviewCustom(custom)))) => {
            let OverviewCustom {
                mode,
                action,
                window,
                group,
                output,
                revision,
                instance,
                request,
            } = custom;
            json!({"event": {"overview_custom": {
                "mode": mode.0,
                "action": action,
                "window": window.map(|w| format!("{}.{}", w.index, w.generation)),
                "group": group.map(|g| g.0),
                "output": output.0,
                "revision": revision,
                "instance": instance,
                "request": request,
            }}})
        }
        Ok(Some(ToPolicy::Event(Event::ShaderRejected(rejected)))) => {
            let reason = format!("{:?}", rejected.reason);
            let screaming: String = reason
                .chars()
                .enumerate()
                .flat_map(|(i, c)| {
                    let under = (i > 0 && c.is_uppercase()).then_some('_');
                    under.into_iter().chain(c.to_uppercase())
                })
                .collect();
            json!({"event": {"shader_rejected": {
                "reason": screaming,
                "key": rejected.key.len() == 32,
                "log": rejected.log,
            }}})
        }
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

/// A fixture of both directions: each frame read as its key says, the ones to the policy as
/// [`play_to_policy`] reads them, the ones from it as [`read_from_policy`] does (one reader for
/// the session).
fn play_both(name: &str, fixture: &Value) {
    let mut decoder = Decoder::default();
    decoder.push(&frames_of(name));
    let mut reader = Reader::new(fixture);
    let frames = fixture["frames"].as_array().expect("frames");
    let expects = fixture["expect"].as_array().expect("expectations");
    assert_eq!(
        frames.len(),
        expects.len(),
        "{name}: an expectation per frame"
    );
    for (n, (frame, expect)) in frames.iter().zip(expects).enumerate() {
        let at = format!("{name} frame {n}");
        if frame.get("to_policy").is_some() {
            assert_eq!(to_policy_summary(decoder.next_message()), *expect, "{at}");
        } else {
            assert!(frame.get("from_policy").is_some(), "{at}: a direction");
            let actual = reader.read(decoder.next_message());
            assert_as_expected(&at, &actual, expect);
        }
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
            Some("from_policy") => read_from_policy(name, &fixture, &frames_of(name)),
            Some("both") => play_both(name, &fixture),
            other => panic!("{name}: no direction {other:?}"),
        }
    }
}

/// Sample 1 (E4, the seam of DEF and JOIN): the default package as a connection of stage 4
/// opens with it is one frame within the contract's 1 MiB, taken whole: the six effects of the
/// default package's mark, one standing for each built-in, every program within the
/// contract's code and input caps, every case driving fx's four `Look` channels (J-6170), a
/// closing one drawing from the snapshot (the default tier's condition, m7-plan 4.8), and no
/// rule (the rules and config.toml choose the built-ins they stand for).
#[test]
fn the_default_package_is_the_six_built_ins_within_the_contracts_caps() {
    let name = "effects-default";
    let bytes = frames_of(name);
    let mut decoder = Decoder::default();
    decoder.push(&bytes);
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("{name}: one frame of commands");
    };
    assert!(matches!(decoder.next_message::<FromPolicy>(), Ok(None)));
    assert!(bytes.len() <= MAX_FRAME + 8, "{name}: within the frame");
    let checked = bundle::check(commands.clone(), &world(), 4);
    assert!(checked.refused.is_empty() && checked.declarations_refused().is_empty());
    assert!(
        !commands
            .iter()
            .any(|c| matches!(c, Command::SetAnimationRules(_))),
        "{name}: no rule of its own"
    );
    let declared: Vec<&DeclareEffect> = commands
        .iter()
        .filter_map(|c| match c {
            Command::DeclareEffect(d) => Some(d.as_ref()),
            _ => None,
        })
        .collect();
    let standing: Vec<Option<Effect>> = declared.iter().map(|d| d.stands_for).collect();
    assert_eq!(
        standing,
        [
            Effect::Zoom,
            Effect::Zap,
            Effect::Squeezimize,
            Effect::Fade,
            Effect::Slide,
            Effect::Crossfade
        ]
        .map(Some)
    );
    let looks = [
        EffectLook::Scale,
        EffectLook::Alpha,
        EffectLook::Squeeze,
        EffectLook::Zap,
    ];
    for d in declared {
        assert!(d.default_package, "{:?}", d.stands_for);
        let body = d.body.as_ref().expect("a body");
        if body.kinds.contains(&EffectKind::Close) {
            assert_eq!(body.input, EffectInput::Snapshot, "{:?}", d.stands_for);
        }
        for case in &body.cases {
            for program in [&case.start, &case.frame] {
                assert!(program.code.len() <= 65_536 && program.inputs.len() <= 64);
            }
            let channels: Vec<EffectChannel> = case.values.iter().map(|v| v.channel).collect();
            for look in looks {
                assert!(
                    channels.contains(&EffectChannel::Look(look)),
                    "{:?}: {look:?}",
                    d.stands_for
                );
            }
        }
    }
}

// --- The recipes (samples 3 and 13). ---

fn program(code: Vec<u8>, inputs: Vec<IrSymbol>) -> IrProgram {
    IrProgram { code, inputs }
}

fn alpha() -> EffectValue {
    EffectValue {
        channel: EffectChannel::Look(EffectLook::Alpha),
        from: 0,
        to: 1,
        velocity: None,
        motion: EffectMotion::FromTrigger(UiAnimation::None),
        precision: EffectPrecision::Fraction,
    }
}

fn opening(id: u32, case: EffectCase) -> Command {
    Command::DeclareEffect(Box::new(DeclareEffect {
        id: EffectId(id),
        body: Some(EffectBody {
            kinds: vec![EffectKind::Open],
            atoms: Vec::new(),
            cases: vec![case],
            input: EffectInput::Window,
            reach: 0.0,
            fallback: None,
            shader: None,
            bindings: Vec::new(),
        }),
        default_package: false,
        stands_for: None,
    }))
}

/// One step of effect-limits.json.
fn limit(step: &Value) -> FromPolicy {
    let count = |key: &str| {
        step[key]
            .as_u64()
            .map(|n| usize::try_from(n).expect("usize"))
    };
    let mut case = EffectCase {
        mask: 0,
        start: program(Vec::new(), Vec::new()),
        values: vec![alpha()],
        frame: program(Vec::new(), Vec::new()),
        outputs: vec![EffectOutput::Alpha],
    };
    if let Some(bytes) = count("code_bytes") {
        case.frame.code = vec![0; bytes];
    }
    if let Some(n) = count("inputs") {
        case.start.inputs = vec![IrSymbol::Start(EffectSymbol::Scale); n];
    }
    if let Some(n) = count("values") {
        case.values = (1..=n)
            .map(|k| EffectValue {
                channel: EffectChannel::User(u32::try_from(k).expect("u32")),
                ..alpha()
            })
            .collect();
    }
    if let Some(n) = count("segments") {
        let segment = EffectSegment {
            delay_ms: 0,
            duration_ms: 0,
            to: 1,
            curve: None,
        };
        case.values[0].motion = EffectMotion::Segments(vec![segment; n]);
    }
    FromPolicy::Commands(vec![opening(1, case)])
}

fn frame(message: FromPolicy) -> Vec<u8> {
    Encoder::new(MAX_FRAME + 1)
        .encode(message)
        .expect("a recipe fits the test's cap")
}

#[test]
fn the_caps_of_an_effect_s_shape_take_their_bounds_and_refuse_past_them() {
    let fixture = json_of("effect-limits");
    let steps = fixture["recipe"]["steps"].as_array().expect("steps");
    let expects = fixture["expect"].as_array().expect("expectations");
    assert_eq!(steps.len(), expects.len());
    let mut reader = Reader::new(&fixture);
    for (n, (step, expect)) in steps.iter().zip(expects).enumerate() {
        let mut decoder = Decoder::default();
        decoder.push(&frame(limit(step)));
        let actual = reader.read(decoder.next_message());
        let refused = expect["refused"].clone();
        assert_eq!(actual["refused"], refused, "effect-limits step {n}: {step}");
    }
}

/// commands-frame-edge.json's batch, whose last effect's code is `last` bytes long.
fn edge(recipe: &Value, last: usize) -> FromPolicy {
    let number =
        |key: &str| usize::try_from(recipe[key].as_u64().expect("a number")).expect("usize");
    let (effects, code) = (number("effects"), number("code_bytes"));
    FromPolicy::Commands(
        (1..=effects)
            .map(|n| {
                let bytes = if n == effects { last } else { code };
                opening(
                    u32::try_from(n).expect("u32"),
                    EffectCase {
                        mask: 0,
                        start: program(Vec::new(), Vec::new()),
                        values: Vec::new(),
                        frame: program(vec![0; bytes], Vec::new()),
                        outputs: Vec::new(),
                    },
                )
            })
            .collect(),
    )
}

/// CX3-10: a Commands of effects of exactly 1 MiB is read and taken; one byte more is
/// refused, by the encoder and by the decoder (the C# host does not send it).
#[test]
fn a_batch_of_effects_of_1_mib_is_read_and_one_byte_more_is_not() {
    let fixture = json_of("commands-frame-edge");
    let recipe = &fixture["recipe"];
    let lengths = recipe["last_code_bytes"].as_array().expect("lengths");
    let expects = fixture["expect"].as_array().expect("expectations");
    assert_eq!(lengths.len(), expects.len());
    for (length, expect) in lengths.iter().zip(expects) {
        let length = usize::try_from(length.as_u64().expect("a length")).expect("usize");
        let message = edge(recipe, length);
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
            let actual = Reader::new(&fixture).read(read);
            assert_eq!(actual["refused"], json!([]), "inside every cap");
            assert_eq!(
                actual["effects"].as_array().map(Vec::len),
                Some(16),
                "every effect taken"
            );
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

/// Sample 4 (S3 and S4, the seam of WIRE and JOIN): the default package's Wobbly as a connection
/// of stage 4 sends it is one frame, taken whole: one simulation of the default package's mark
/// with all eight entries within the contract's code and input caps, reading the simulation's
/// symbols and config.toml's `[effects.wobbly]` numbers alone, its mesh 32 position and 32
/// velocity slots of its f64 slots in Compiz's unit (px per 15 ms step), the most reach, no
/// settle time of its own; and one rule: every window runs it while `effects.wobbly.enabled`
/// holds (J-5555).
#[test]
fn the_default_package_s_wobbly_is_one_simulation_of_eight_entries_and_its_rule() {
    let name = "simulation-default";
    let bytes = frames_of(name);
    let mut decoder = Decoder::default();
    decoder.push(&bytes);
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("{name}: one frame of commands");
    };
    assert!(matches!(decoder.next_message::<FromPolicy>(), Ok(None)));
    let checked = bundle::check(commands.clone(), &world(), 4);
    assert!(checked.refused.is_empty() && checked.declarations_refused().is_empty());
    let [
        Command::DeclareSimulation(declared),
        Command::SetSimulationRules(rules),
    ] = commands.as_slice()
    else {
        panic!("{name}: a simulation and its rules: {commands:?}");
    };
    let DeclareSimulation {
        id,
        body: Some(body),
        default_package: true,
    } = declared.as_ref()
    else {
        panic!("{name}: the default package's simulation");
    };
    let entries: Vec<&str> = body.entries().map(|(name, _)| name).collect();
    assert_eq!(
        entries,
        [
            "init", "step", "grab", "drag", "release", "resize", "scale", "jump"
        ]
    );
    for (entry, program) in body.entries() {
        assert!(
            program.code.len() <= koke_policy::limits::MAX_PROGRAM_BYTES
                && program.inputs.len() <= koke_policy::limits::MAX_PROGRAM_INPUTS,
            "{entry}"
        );
        for input in &program.inputs {
            assert!(
                matches!(input, IrSymbol::Simulation(_))
                    || matches!(input, IrSymbol::Config(path)
                        if ["effects.wobbly.friction", "effects.wobbly.spring_k"].contains(&path.as_str())),
                "{entry} reads {input:?}"
            );
        }
    }
    let grab = body.grab.as_ref().expect("a grab");
    assert!(
        grab.inputs
            .contains(&IrSymbol::Simulation(SimulationSymbol::AnchorX)),
        "the grab reads where the window is grabbed"
    );
    let mesh = body.mesh.as_ref().expect("a mesh");
    assert_eq!(
        (mesh.position.len(), mesh.velocity.len()),
        (MESH_SLOTS, MESH_SLOTS)
    );
    assert!(
        mesh.position
            .iter()
            .chain(&mesh.velocity)
            .all(|&slot| slot < body.f64_slots)
    );
    assert_eq!(mesh.velocity_unit, 1.0 / 0.015);
    assert_eq!(
        (body.reach, body.settle_ms),
        (koke_policy::simulation::MAX_REACH, None)
    );
    assert_eq!(
        rules.as_slice(),
        [SimulationRule {
            window_match: None,
            choice: SimulationChoice::Simulation(*id),
            enabled_by_config: Some("effects.wobbly.enabled".into()),
        }]
    );
}

/// O1's overview sample: its modes are taken as they are (nothing refused), one per source kind,
/// and its C# reference values (`"reference"`) name the sample's modes, give a value for every
/// input their frame programs read, and give finite outputs (for kokeWM's tests to evaluate the
/// programs through koke-ir and compare).
#[test]
fn the_overview_sample_s_references_name_its_modes_and_their_inputs() {
    let modes = overview_references_name_their_modes("overview-sample");
    assert!(modes.iter().all(|m| !m.default_package));
}

/// O4's default package: its four modes (expo, cube, switcher, fast-switcher: one per source kind,
/// the default package's mark) are taken as they are, and its references are read as the
/// sample's.
#[test]
fn the_default_overview_modes_references_name_them_and_their_inputs() {
    let modes = overview_references_name_their_modes("overview-default");
    assert_eq!(modes.len(), 4);
    assert!(modes.iter().all(|m| m.default_package));
    let actions: Vec<Option<&str>> = modes
        .iter()
        .map(|m| {
            let entry = m.body.as_ref().and_then(|b| b.entry.as_ref());
            entry.and_then(|e| e.config_action.as_deref())
        })
        .collect();
    assert_eq!(
        actions,
        [Some("expo"), None, Some("switcher"), Some("fast-switcher")]
    );
}

/// The modes of overview fixture `name`, after checking that they are taken as they are (one
/// per source kind, in the contract's order) and that its C# reference values (`"reference"`)
/// name its modes, give a value for every input their frame programs read, and give finite
/// outputs.
fn overview_references_name_their_modes(name: &str) -> Vec<DeclareOverview> {
    let fixture = json_of(name);
    let mut decoder = Decoder::default();
    decoder.push(&frames_of(name));
    let Ok(Some(FromPolicy::Commands(commands))) = decoder.next_message::<FromPolicy>() else {
        panic!("the sample is one batch");
    };
    let checked = bundle::check(commands, &world(), 4);
    assert!(checked.declarations_refused().is_empty());
    let modes: Vec<&DeclareOverview> = checked
        .declared
        .overviews
        .iter()
        .filter_map(|change| match change {
            OverviewChange::Declare { declare, .. } => Some(&**declare),
            _ => None,
        })
        .collect();
    let mut sources: Vec<OverviewSource> = modes
        .iter()
        .filter_map(|m| m.body.as_ref().map(|b| b.source))
        .collect();
    sources.dedup();
    assert_eq!(
        sources,
        [
            OverviewSource::GroupGrid,
            OverviewSource::GroupRow,
            OverviewSource::OutputWindows,
            OverviewSource::ShownOutputWindows
        ]
    );
    let references = fixture["reference"].as_array().expect("reference values");
    assert!(references.len() >= modes.len());
    for (n, reference) in references.iter().enumerate() {
        let id = reference["mode"].as_u64().expect("a mode");
        let mode = modes
            .iter()
            .find(|m| u64::from(m.id.0) == id)
            .unwrap_or_else(|| panic!("reference {n}: no mode {id}"));
        let body = mode.body.as_ref().expect("a body");
        let frame = body.frame.as_ref().expect("a frame program");
        let inputs = reference["inputs"].as_object().expect("inputs");
        for symbol in &frame.inputs {
            let name = input_name(symbol);
            assert!(
                inputs.get(&name).is_some_and(Value::is_number),
                "reference {n}: no value of {name}"
            );
        }
        let outputs = reference["outputs"].as_array().expect("outputs");
        assert!(!outputs.is_empty(), "reference {n}");
        assert!(
            outputs
                .iter()
                .all(|v| v.as_f64().is_some_and(f64::is_finite)),
            "reference {n}: {outputs:?}"
        );
    }
    modes.into_iter().cloned().collect()
}
