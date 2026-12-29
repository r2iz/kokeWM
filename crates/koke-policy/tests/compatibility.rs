// SPDX-License-Identifier: GPL-3.0-or-later
//! The contract's compatibility across its stages (ADR-022 decisions 1–4 and its addenda of
//! M4's stage 2, M6's stage 3, M7's stage 4 and M8's stage 5; m4-plan V8, m7-stage4-freeze 5,
//! m8-stage5-freeze 5):
//!
//! - the frozen descriptors (`proto/kokewm/policy/v1/frozen/`): every message, field (its
//!   number, name, type, label and oneof) and enum value of a frozen stage is in the schema
//!   now, unchanged; what was added after passes. A copy of the schema with a field taken
//!   away, renumbered, retyped, renamed or moved into a oneof, or an enum value taken away
//!   or renumbered, fails the check; a message's `reserved` range shrinks only where new
//!   fields take numbers a stage kept for a later one ([`KEPT_FOR_LATER`]), and a number a
//!   stage retired stays reserved (ADR-022 decision 1; CP-M4-4 R5-5; A9 of stage 4), an
//!   enum's reserved numbers and every reserved name too (J-7932: stage 5's step K);
//! - `World.pointer` stays in the schema, deprecated, and the committed prost code marks it
//!   `#[deprecated]`;
//! - the matrix of versions: which stage each pair of a host and a kokeWM speaks.
//!
//! The frozen descriptors are `protoc --include_imports --descriptor_set_out` of the schema
//! each stage froze (`frozen/README.md`); they are never regenerated once a stage's final
//! freeze is made (stage 4's final freeze: 2026-11-16, after the user's answers; stage 5's
//! record is its freeze candidate until R).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use koke_policy::contract::{Hello, OwnerKind, World};
use koke_policy::session::{Arbiter, PROTOCOL_VERSIONS, SessionError, Versions};
use prost::Message as _;
use prost_types::field_descriptor_proto::{Label, Type};
use prost_types::{DescriptorProto, EnumDescriptorProto, FileDescriptorSet};

const PROTO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../proto");
const SCHEMA: &str = "kokewm/policy/v1/policy.proto";

/// One field as the freeze keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct FieldShape {
    name: String,
    kind: Option<Type>,
    type_name: String,
    label: Option<Label>,
    oneof: Option<String>,
    proto3_optional: bool,
}

/// What the freeze keeps of a schema: each message's fields by number and the numbers and
/// names it reserves, each enum's values by number and the numbers and names it reserves, by
/// full name.
#[derive(Debug, Default, PartialEq, Eq)]
struct Shapes {
    messages: BTreeMap<String, BTreeMap<i32, FieldShape>>,
    /// Each message's reserved ranges, `[start, end)`.
    reserved: BTreeMap<String, Vec<(i32, i32)>>,
    enums: BTreeMap<String, BTreeMap<i32, String>>,
    /// Each enum's reserved ranges, `[start, end)` (the descriptor's end is inclusive).
    enum_reserved: BTreeMap<String, Vec<(i32, i32)>>,
    /// Each message's and enum's reserved names.
    reserved_names: BTreeMap<String, Vec<String>>,
}

impl Shapes {
    fn of(set: &FileDescriptorSet) -> Self {
        let mut shapes = Self::default();
        for file in &set.file {
            let package = file.package();
            for message in &file.message_type {
                shapes.message(package, message);
            }
            for e in &file.enum_type {
                shapes.enumeration(package, e);
            }
        }
        shapes
    }

    fn message(&mut self, scope: &str, message: &DescriptorProto) {
        let name = format!("{scope}.{}", message.name());
        let oneofs: Vec<&str> = message.oneof_decl.iter().map(|o| o.name()).collect();
        let fields = message
            .field
            .iter()
            .map(|f| {
                let shape = FieldShape {
                    name: f.name().to_owned(),
                    kind: Type::try_from(f.r#type.unwrap_or_default()).ok(),
                    type_name: f.type_name().to_owned(),
                    label: Label::try_from(f.label.unwrap_or_default()).ok(),
                    oneof: f
                        .oneof_index
                        .and_then(|i| usize::try_from(i).ok())
                        .and_then(|i| oneofs.get(i))
                        .map(|o| (*o).to_owned()),
                    proto3_optional: f.proto3_optional(),
                };
                (f.number(), shape)
            })
            .collect();
        for nested in &message.nested_type {
            self.message(&name, nested);
        }
        for e in &message.enum_type {
            self.enumeration(&name, e);
        }
        let reserved = message
            .reserved_range
            .iter()
            .map(|r| (r.start(), r.end()))
            .collect();
        self.reserved.insert(name.clone(), reserved);
        self.reserved_names
            .insert(name.clone(), message.reserved_name.clone());
        self.messages.insert(name, fields);
    }

    fn enumeration(&mut self, scope: &str, e: &EnumDescriptorProto) {
        let name = format!("{scope}.{}", e.name());
        let values = e
            .value
            .iter()
            .map(|v| (v.number(), v.name().to_owned()))
            .collect();
        let reserved = e
            .reserved_range
            .iter()
            .map(|r| (r.start(), r.end() + 1))
            .collect();
        self.enum_reserved.insert(name.clone(), reserved);
        self.reserved_names
            .insert(name.clone(), e.reserved_name.clone());
        self.enums.insert(name, values);
    }

    /// What of `frozen` is missing from these shapes or differs here.
    fn breaks(&self, frozen: &Shapes) -> Vec<String> {
        let mut breaks = Vec::new();
        for (message, fields) in &frozen.messages {
            let Some(now) = self.messages.get(message) else {
                breaks.push(format!("message {message} went"));
                continue;
            };
            for (number, field) in fields {
                match now.get(number) {
                    None => breaks.push(format!("{message} field {number} ({}) went", field.name)),
                    Some(now) if now != field => {
                        breaks.push(format!("{message} field {number}: {field:?} is {now:?}"));
                    }
                    Some(_) => {}
                }
            }
        }
        for (message, ranges) in &frozen.reserved {
            let fields = self.messages.get(message);
            let reserved = self.reserved.get(message);
            for &(start, end) in ranges {
                let given_up: Vec<i32> = (start..end)
                    .filter(|n| {
                        let still = reserved
                            .is_some_and(|now| now.iter().any(|&(s, e)| (s..e).contains(n)));
                        let taken = fields.is_some_and(|f| f.contains_key(n))
                            && kept_for_later(message, *n);
                        !still && !taken
                    })
                    .collect();
                if let (Some(first), Some(last)) = (given_up.first(), given_up.last()) {
                    breaks.push(format!(
                        "{message} reserved {start}..{end}: {} number(s) from {first} to {last} \
                         are neither reserved nor taken by a field where a stage kept them",
                        given_up.len()
                    ));
                }
            }
        }
        for (e, values) in &frozen.enums {
            let Some(now) = self.enums.get(e) else {
                breaks.push(format!("enum {e} went"));
                continue;
            };
            for (number, name) in values {
                if now.get(number) != Some(name) {
                    breaks.push(format!(
                        "{e} value {number} ({name}) is {:?}",
                        now.get(number)
                    ));
                }
            }
        }
        for (e, ranges) in &frozen.enum_reserved {
            let reserved = self.enum_reserved.get(e);
            for &(start, end) in ranges {
                let given_up = (start..end).filter(|n| {
                    !reserved.is_some_and(|now| now.iter().any(|&(s, e)| (s..e).contains(n)))
                });
                if let Some(first) = given_up.min() {
                    breaks.push(format!(
                        "{e} reserved {start}..{end}: {first} is no longer reserved"
                    ));
                }
            }
        }
        for (scope, names) in &frozen.reserved_names {
            let now = self.reserved_names.get(scope);
            for name in names {
                if !now.is_some_and(|now| now.contains(name)) {
                    breaks.push(format!("{scope} no longer reserves the name {name:?}"));
                }
            }
        }
        breaks
    }
}

/// The reserved numbers a frozen stage keeps for a later stage's fields, `[start, end)` by
/// message: a new field may take one of them. Every other reserved number is retired and
/// stays reserved. Stages 1 and 2 kept `Command`'s and `Event`'s 100 to 199 for the UI tree
/// (stage 3 took 100 and 101), stage 3 `UiDeclare`'s 3 for a policy's overlay slot (J-5373; A8 kept it
/// reserved), stage 4 `OverviewNode`'s 6 for a UI node (J-5557).
const KEPT_FOR_LATER: &[(&str, i32, i32)] = &[
    ("kokewm.policy.v1.Command", 100, 200),
    ("kokewm.policy.v1.Event", 100, 200),
    ("kokewm.policy.v1.UiDeclare", 3, 4),
    ("kokewm.policy.v1.OverviewNode", 6, 7),
];

fn kept_for_later(message: &str, number: i32) -> bool {
    KEPT_FOR_LATER
        .iter()
        .any(|&(m, start, end)| m == message && (start..end).contains(&number))
}

fn frozen(stage: &str) -> Shapes {
    let path = Path::new(PROTO_ROOT).join(format!("kokewm/policy/v1/frozen/{stage}.binpb"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    Shapes::of(&FileDescriptorSet::decode(bytes.as_slice()).expect("a descriptor set"))
}

/// The descriptors of the schema under `root`, as protoc makes them (with prost-build's
/// protoc, as tests/generated.rs uses it).
fn compiled(root: &Path, dir: &Path) -> Shapes {
    let out = dir.join("schema.binpb");
    let status = Command::new(prost_build::protoc_from_env())
        .arg("--include_imports")
        .arg(format!("--proto_path={}", root.display()))
        .arg(format!("--descriptor_set_out={}", out.display()))
        .arg(SCHEMA)
        .status()
        .expect("protoc runs");
    assert!(
        status.success(),
        "protoc compiles the schema under {}",
        root.display()
    );
    let bytes = std::fs::read(&out).expect("protoc wrote the descriptors");
    Shapes::of(&FileDescriptorSet::decode(bytes.as_slice()).expect("a descriptor set"))
}

fn temporary() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).expect("a temporary directory under target/")
}

/// The schema now, with `from` replaced by `to` (once, where it is).
fn edited(from: &str, to: &str) -> (tempfile::TempDir, PathBuf) {
    let schema = std::fs::read_to_string(Path::new(PROTO_ROOT).join(SCHEMA)).expect("the schema");
    assert_eq!(
        schema.matches(from).count(),
        1,
        "{from:?} is in the schema once"
    );
    let dir = temporary();
    let root = dir.path().join("proto");
    let file = root.join(SCHEMA);
    std::fs::create_dir_all(file.parent().expect("a directory")).expect("the copy's directory");
    std::fs::write(&file, schema.replace(from, to)).expect("the edited copy");
    (dir, root)
}

/// The freeze table's entries of stage 4 (m7-stage4-freeze 1.1–1.5): every field stage 4 adds
/// to a message of stage 3, and the fields of its new messages the table names, each by its
/// message, number, name and type (empty for a scalar). Waves E, S, O and G made them; the
/// whole shape of the new messages is the frozen record's (`tier4.binpb`).
const STAGE4_FIELDS: &[(&str, i32, &str, &str)] = &[
    (
        "Command",
        20,
        "declare_effect",
        ".kokewm.policy.v1.DeclareEffect",
    ),
    (
        "Welcome",
        3,
        "declaration_limits",
        ".kokewm.policy.v1.DeclarationLimits",
    ),
    (
        "AnimationSpec",
        7,
        "user_effect",
        ".kokewm.policy.v1.EffectId",
    ),
    ("RefusedDeclaration", 7, "declared_id", ""),
    // Wave S (S3): the simulations and their rules.
    (
        "Command",
        21,
        "declare_simulation",
        ".kokewm.policy.v1.DeclareSimulation",
    ),
    (
        "Command",
        22,
        "set_simulation_rules",
        ".kokewm.policy.v1.SetSimulationRules",
    ),
    (
        "IrSymbol",
        6,
        "simulation",
        ".kokewm.policy.v1.SimulationSymbol",
    ),
    ("DeclarationLimits", 2, "simulation_step_cost", ""),
    ("DeclarationLimits", 9, "simulation_event_cost", ""),
    ("DeclarationLimits", 11, "simulations", ""),
    ("DeclarationLimits", 17, "simulation_slots", ""),
    ("DeclarationLimits", 18, "simulation_rules", ""),
    ("SimulationBody", 13, "settle_ms", ""),
    ("SimulationRule", 4, "none", ".kokewm.policy.v1.Empty"),
    // Wave O (O1): the overview modes.
    (
        "Command",
        23,
        "declare_overview",
        ".kokewm.policy.v1.DeclareOverview",
    ),
    (
        "Command",
        24,
        "overview",
        ".kokewm.policy.v1.OverviewCommand",
    ),
    (
        "Event",
        15,
        "overview_custom",
        ".kokewm.policy.v1.OverviewCustom",
    ),
    ("Activate", 4, "mode", ".kokewm.policy.v1.OverviewModeId"),
    (
        "ActivateGroupRequest",
        4,
        "mode",
        ".kokewm.policy.v1.OverviewModeId",
    ),
    (
        "IrSymbol",
        7,
        "overview",
        ".kokewm.policy.v1.OverviewSymbol",
    ),
    ("IrSymbol", 8, "overview_value", ""),
    ("DeclarationLimits", 3, "overview_cost", ""),
    ("DeclarationLimits", 8, "overview_total_cost", ""),
    ("DeclarationLimits", 12, "overview_modes", ""),
    ("DeclarationLimits", 19, "overview_inputs", ""),
    ("OverviewNode", 7, "depth", ""),
    (
        "OverviewDrag",
        11,
        "pages",
        ".kokewm.policy.v1.OverviewPaging",
    ),
    ("OverviewDrag", 10, "snap_animation_from_config", ""),
    ("OverviewWheel", 2, "step_from_config", ""),
    (
        "OverviewAction",
        8,
        "show_under_pointer",
        ".kokewm.policy.v1.Empty",
    ),
    (
        "OverviewBody",
        17,
        "item_values",
        ".kokewm.policy.v1.OverviewValue",
    ),
    ("OverviewBody", 20, "pointer_chooses", ""),
    ("OverviewCustom", 8, "request", ""),
    ("OverviewCommand", 5, "request", ""),
    ("DeclareOverview", 5, "revision", ""),
    // Wave G (round 1's KS): the shaders.
    (
        "FromPolicy",
        7,
        "declare_shader",
        ".kokewm.policy.v1.DeclareShader",
    ),
    (
        "Event",
        14,
        "shader_rejected",
        ".kokewm.policy.v1.ShaderRejected",
    ),
    ("UiFill", 4, "shader_fill", ".kokewm.policy.v1.UiShaderFill"),
    ("RefusedDeclaration", 8, "shader", ""),
    ("EffectBody", 7, "shader", ".kokewm.policy.v1.EffectShader"),
    ("DeclarationLimits", 4, "shader_bytes", ""),
    ("DeclarationLimits", 5, "shader_instructions", ""),
    ("DeclarationLimits", 6, "shader_samples", ""),
    ("DeclarationLimits", 13, "shaders", ""),
    ("DeclarationLimits", 14, "shader_store_bytes", ""),
    ("DeclareShader", 1, "key", ""),
    ("DeclareShader", 2, "abi", ""),
    ("DeclareShader", 3, "kind", ".kokewm.policy.v1.ShaderKind"),
    ("DeclareShader", 4, "spirv", ""),
    ("ShaderRejected", 1, "key", ""),
    (
        "ShaderRejected",
        2,
        "reason",
        ".kokewm.policy.v1.ShaderRejection",
    ),
    ("ShaderRejected", 3, "log", ""),
    ("UiShaderFill", 1, "key", ""),
    ("UiShaderFill", 2, "params", ""),
    ("UiShaderFill", 3, "animated", ""),
    ("EffectShader", 1, "key", ""),
    ("EffectShader", 2, "params", ""),
    (
        "EffectShader",
        3,
        "second",
        ".kokewm.policy.v1.EffectSecond",
    ),
];

/// The freeze table's enum values of stage 4 (m7-stage4-freeze 1.6).
const STAGE4_VALUES: &[(&str, i32, &str)] = &[
    ("AnimationTrigger", 4, "ANIMATION_TRIGGER_OPEN"),
    ("AnimationTrigger", 5, "ANIMATION_TRIGGER_GROUP_SWITCH"),
    ("AnimationTrigger", 6, "ANIMATION_TRIGGER_RESTORE"),
    ("DeclarationKind", 7, "DECLARATION_KIND_EFFECT"),
    ("DeclarationKind", 8, "DECLARATION_KIND_SIMULATION"),
    ("DeclarationKind", 9, "DECLARATION_KIND_SIMULATION_RULE"),
    ("DeclarationKind", 10, "DECLARATION_KIND_OVERVIEW"),
    ("SimulationSymbol", 12, "SIMULATION_SYMBOL_SCALE"),
    (
        "DeclarationRefusal",
        6,
        "DECLARATION_REFUSAL_UNKNOWN_EFFECT",
    ),
    ("DeclarationKind", 11, "DECLARATION_KIND_SHADER"),
    (
        "DeclarationRefusal",
        5,
        "DECLARATION_REFUSAL_UNKNOWN_SHADER",
    ),
    ("EffectOutput", 9, "EFFECT_OUTPUT_SHADER_PARAM"),
    ("ShaderKind", 1, "SHADER_KIND_WINDOW_PLANE"),
    ("ShaderKind", 2, "SHADER_KIND_WINDOW_MESH"),
    ("ShaderKind", 3, "SHADER_KIND_UI_FILL"),
    ("ShaderRejection", 1, "SHADER_REJECTION_FORM"),
    ("ShaderRejection", 2, "SHADER_REJECTION_INVALID"),
    ("ShaderRejection", 3, "SHADER_REJECTION_LOOP"),
    ("ShaderRejection", 4, "SHADER_REJECTION_LIMIT"),
    ("ShaderRejection", 5, "SHADER_REJECTION_INTERFACE"),
    ("ShaderRejection", 6, "SHADER_REJECTION_UNROLL_BUDGET"),
    ("ShaderRejection", 7, "SHADER_REJECTION_COMPILE_BUDGET"),
    ("ShaderRejection", 8, "SHADER_REJECTION_NO_TOOLS"),
    ("ShaderRejection", 9, "SHADER_REJECTION_DRIVER"),
    ("ShaderRejection", 10, "SHADER_REJECTION_QUARANTINED"),
    ("EffectSecond", 1, "EFFECT_SECOND_OLD"),
    ("EffectSecond", 2, "EFFECT_SECOND_BACKDROP"),
];

/// The freeze table's entries of stage 5 (m8-stage5-freeze 1.1, 1.2; the draft): every field
/// stage 5 adds to a message of stage 4, and every field of its five new messages, each by
/// its message, number, name and type (empty for a scalar). Step K made them; F's freeze
/// candidate (`tier5.binpb`) holds them.
const STAGE5_FIELDS: &[(&str, i32, &str, &str)] = &[
    (
        "UiStyle",
        36,
        "text_shadows",
        ".kokewm.policy.v1.UiTextShadows",
    ),
    ("DeclareCursor", 7, "live", ".kokewm.policy.v1.CursorLive"),
    (
        "OverviewAction",
        9,
        "send_window",
        ".kokewm.policy.v1.OverviewSend",
    ),
    ("OverviewInput", 5, "drop", ""),
    (
        "WindowChanged",
        4,
        "overview",
        ".kokewm.policy.v1.OverviewModeId",
    ),
    (
        "UiTextShadows",
        1,
        "items",
        ".kokewm.policy.v1.UiTextShadow",
    ),
    ("UiTextShadow", 1, "color", ""),
    ("UiTextShadow", 2, "radius", ""),
    ("UiTextShadow", 3, "offset_x", ""),
    ("UiTextShadow", 4, "offset_y", ""),
    ("UiTextShadow", 5, "spread", ""),
    ("UiTextShadow", 6, "blend", ".kokewm.policy.v1.UiBlend"),
    ("CursorLive", 1, "buttons", ""),
    ("OverviewSend", 1, "dragged", ".kokewm.policy.v1.Empty"),
    (
        "OverviewSend",
        2,
        "under_pointer",
        ".kokewm.policy.v1.Empty",
    ),
    ("OverviewSend", 3, "chosen", ".kokewm.policy.v1.Empty"),
    (
        "OverviewSend",
        4,
        "to_under_pointer",
        ".kokewm.policy.v1.Empty",
    ),
    ("OverviewSend", 5, "to_chosen", ".kokewm.policy.v1.Empty"),
    ("OverviewSend", 6, "to_number", ""),
    (
        "OverviewSend",
        7,
        "to_direction",
        ".kokewm.policy.v1.SnapEdge",
    ),
    ("OverviewSend", 8, "follow", ""),
    // The live angle's chase and spin back (judgment-log 132.2, the user's J-9039).
    ("UiBinding", 6, "chase", ".kokewm.policy.v1.UiAnimation"),
    (
        "UiBinding",
        7,
        "spin_back",
        ".kokewm.policy.v1.AnimationSpec",
    ),
    ("UiBinding", 8, "spin_back_ms_per_degree", ""),
    ("UiContent", 6, "window_app_icon", ".kokewm.policy.v1.Empty"),
    // The window under the pointer told to the policy (the fourth amendment, judgment-log 147).
    (
        "Event",
        16,
        "pointer_hover",
        ".kokewm.policy.v1.PointerHover",
    ),
    (
        "PointerHover",
        1,
        "window",
        ".kokewm.policy.v1.PolicyWindowId",
    ),
    ("PointerHover", 2, "cause", ".kokewm.policy.v1.HoverCause"),
    ("PointerHover", 3, "pointer", ".kokewm.policy.v1.Point"),
    // Whether an activation's token was made with a click, a field of a message of stage 1
    // (the fifth amendment, judgment-log 148).
    ("ActivationToken", 2, "from_press", ""),
];

/// The freeze table's enum values of stage 5 (m8-stage5-freeze 1.2, 1.3): the values it adds
/// to enums of stage 4, and every value of its new enums ([`STAGE5_ENUMS`]).
const STAGE5_VALUES: &[(&str, i32, &str)] = &[
    ("UiProperty", 10, "UI_PROPERTY_TEXT_SHADOWS"),
    ("UiBindTarget", 11, "UI_BIND_TARGET_TEXT_SHADOW_MIX"),
    ("UiInputComponent", 7, "UI_INPUT_COMPONENT_ANGLE"),
    // The window shared (judgment-log 144, the user's J-11504).
    ("UiStateAtom", 14, "UI_STATE_ATOM_CAPTURED"),
    ("UiStateAtom", 15, "UI_STATE_ATOM_HAS_ICON"),
    // Why kokeWM told a PointerHover (the fourth amendment, judgment-log 147).
    ("HoverCause", 0, "HOVER_CAUSE_UNSPECIFIED"),
    ("HoverCause", 1, "HOVER_CAUSE_MOTION"),
    ("HoverCause", 2, "HOVER_CAUSE_SCENE"),
    ("HoverCause", 3, "HOVER_CAUSE_MOTION_UNFOCUSED"),
];

/// The messages stage 5 adds (m8-stage5-freeze 1.2): no other.
const STAGE5_MESSAGES: [&str; 5] = [
    "CursorLive",
    "OverviewSend",
    "PointerHover",
    "UiTextShadow",
    "UiTextShadows",
];

/// The enums stage 5 adds (m8-stage5-freeze 1.2; the fourth amendment): no other.
const STAGE5_ENUMS: [&str; 1] = ["HoverCause"];

#[test]
fn the_frozen_stages_are_in_the_schema_unchanged() {
    let dir = temporary();
    let now = compiled(Path::new(PROTO_ROOT), dir.path());
    for stage in [
        "tier1", "tier2", "tier3", "tier4", "tier5", "tier6", "tier7", "tier8",
    ] {
        let frozen = frozen(stage);
        assert!(!frozen.messages.is_empty(), "{stage} has messages");
        assert_eq!(now.breaks(&frozen), Vec::<String>::new(), "{stage}");
    }
}

/// Stage 2 adds to stage 1: everything stage 1 froze is in stage 2's record too.
#[test]
fn the_second_stage_keeps_the_first() {
    assert_eq!(
        frozen("tier2").breaks(&frozen("tier1")),
        Vec::<String>::new()
    );
}

/// Stage 3 adds to stage 2 (m6-stage3-freeze 5): everything stage 2 froze is in stage 3's
/// record, but the numbers of `Command`'s and `Event`'s reserved range that stage 3 took (100
/// and 101 of each), which a field of stage 3 holds there now.
#[test]
fn the_third_stage_keeps_the_second() {
    assert_eq!(
        frozen("tier3").breaks(&frozen("tier2")),
        Vec::<String>::new()
    );
}

/// The record of stage 3 holds what K5's candidate froze: the taskbar's request, the images,
/// the UI tree's entries and the decoration cursor (the bonus kept: J-4532), and no stage 4.
#[test]
fn the_third_stage_holds_its_entries() {
    let tier3 = frozen("tier3");
    let field = |message: &str, number: i32| {
        tier3.messages[&format!("kokewm.policy.v1.{message}")]
            .get(&number)
            .map(|f| f.name.clone())
    };
    assert_eq!(field("Request", 6).as_deref(), Some("toplevel"));
    assert_eq!(field("FromPolicy", 6).as_deref(), Some("declare_image"));
    assert_eq!(field("Event", 13).as_deref(), Some("images_evicted"));
    assert_eq!(field("Event", 100).as_deref(), Some("ui"));
    assert_eq!(field("Event", 101).as_deref(), Some("ui_state"));
    assert_eq!(field("Command", 19).as_deref(), Some("declare_cursor"));
    assert_eq!(field("Command", 100).as_deref(), Some("ui_declare"));
    assert_eq!(field("Command", 101).as_deref(), Some("ui_patch"));
    assert_eq!(field("Welcome", 2).as_deref(), Some("ui_limits"));
    assert_eq!(
        tier3.enums["kokewm.policy.v1.DeclarationKind"]
            .get(&4)
            .map(String::as_str),
        Some("DECLARATION_KIND_CURSOR")
    );
    for message in ["Command", "Event"] {
        assert_eq!(
            tier3.reserved[&format!("kokewm.policy.v1.{message}")],
            [(102, 200)],
            "{message} keeps 102 to 199 for the UI tree's stage 4"
        );
    }
}

/// m7-stage4-freeze 1.1–1.6: the schema now holds every entry of version 4 the table names
/// ([`STAGE4_FIELDS`], [`STAGE4_VALUES`]; waves E, S, O and G) at its number and name, a
/// missing one fails, and the new messages have the table's shape; `Command` and `Event` keep
/// 102 to 199 for the UI tree.
#[test]
fn the_fourth_stage_s_entries_are_the_freeze_table_s() {
    let dir = temporary();
    let now = compiled(Path::new(PROTO_ROOT), dir.path());
    let field = |message: &str, number: i32| {
        now.messages[&format!("kokewm.policy.v1.{message}")]
            .get(&number)
            .cloned()
    };
    let value = |e: &str, number: i32| {
        now.enums[&format!("kokewm.policy.v1.{e}")]
            .get(&number)
            .cloned()
    };
    for &(message, number, name, type_name) in STAGE4_FIELDS {
        let shape = field(message, number).unwrap_or_else(|| panic!("{message} {number}"));
        assert_eq!(
            (shape.name.as_str(), shape.type_name.as_str()),
            (name, type_name),
            "{message} {number}"
        );
    }
    assert!(
        field("RefusedDeclaration", 7).is_some_and(|f| f.proto3_optional),
        "declared_id says whether it is there"
    );
    assert!(
        field("SimulationBody", 13).is_some_and(|f| f.proto3_optional),
        "settle_ms says whether it is there"
    );
    // The freeze table's 1.5 as it is: the shader messages have only their fields, the fill is
    // of UiFill's oneof, and EffectShader.second says whether it is there.
    for (message, numbers) in [
        ("DeclareShader", &[1, 2, 3, 4][..]),
        ("ShaderRejected", &[1, 2, 3][..]),
        ("UiShaderFill", &[1, 2, 3][..]),
        ("EffectShader", &[1, 2, 3][..]),
    ] {
        assert_eq!(
            now.messages[&format!("kokewm.policy.v1.{message}")]
                .keys()
                .copied()
                .collect::<Vec<_>>(),
            numbers,
            "{message} has the table's fields"
        );
    }
    assert_eq!(
        field("UiFill", 4).and_then(|f| f.oneof),
        Some("kind".to_owned())
    );
    assert!(
        field("EffectShader", 3).is_some_and(|f| f.proto3_optional),
        "second says whether it is there"
    );
    // The freeze table's 1.3 as it is: SimulationRule's choice is one oneof of three, and
    // DeclareSimulation has no revision (J-5633's reasoning for DeclareEffect; S3's choice (c)).
    for number in [2, 3, 4] {
        assert_eq!(
            field("SimulationRule", number).and_then(|f| f.oneof),
            Some("kind".to_owned()),
            "SimulationRule {number} is of its oneof"
        );
    }
    assert_eq!(
        now.messages["kokewm.policy.v1.DeclareSimulation"]
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    // The freeze table's 1.4 as it is: OverviewNode keeps 6 reserved (J-5557), OverviewBody
    // retires 6 (the draft's ends_on_output_change, CX2-9; the user's answer A9 of
    // 2026-11-16), the optional outputs say whether they are there, and DeclareOverview has
    // the host's revision at 5 (the 1.7 note's draft; O1's J-6599).
    assert_eq!(
        now.reserved["kokewm.policy.v1.OverviewNode"],
        [(6, 7)],
        "OverviewNode keeps 6 for a later version's UI node"
    );
    assert!(field("OverviewBody", 6).is_none());
    assert_eq!(
        now.reserved["kokewm.policy.v1.OverviewBody"],
        [(6, 7)],
        "OverviewBody retires 6 (A9)"
    );
    for (message, number) in [
        ("OverviewNode", 4),
        ("OverviewNode", 7),
        ("OverviewDrag", 2),
        ("OverviewDrag", 3),
        ("OverviewDrag", 7),
    ] {
        assert!(
            field(message, number).is_some_and(|f| f.proto3_optional),
            "{message} {number} says whether it is there"
        );
    }
    for (message, numbers, oneof) in [
        ("OverviewDrag", &[4, 11][..], "snap_to"),
        ("OverviewAction", &[1, 2, 3, 4, 5, 6, 7, 8][..], "kind"),
        ("OverviewInput", &[1, 2, 3][..], "on"),
        ("OverviewEntry", &[1, 2][..], "kind"),
        ("OverviewCommand", &[2, 3][..], "kind"),
    ] {
        for &number in numbers {
            assert_eq!(
                field(message, number).and_then(|f| f.oneof),
                Some(oneof.to_owned()),
                "{message} {number} is of its oneof"
            );
        }
    }
    assert_eq!(
        now.messages["kokewm.policy.v1.DeclareOverview"]
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        [1, 2, 3, 5]
    );
    assert_eq!(
        now.messages["kokewm.policy.v1.OverviewBody"]
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        (1..=20).filter(|n| *n != 6).collect::<Vec<_>>()
    );
    for (e, last) in [
        ("OverviewSource", "OVERVIEW_SOURCE_SHOWN_OUTPUT_WINDOWS"),
        (
            "OverviewClosing",
            "OVERVIEW_CLOSING_AFTER_MOTION_AND_ANSWER",
        ),
        ("OverviewView", "OVERVIEW_VIEW_WINDOWS_IN_PLACE"),
        ("OverviewSymbol", "OVERVIEW_SYMBOL_COLUMNS"),
    ] {
        let values = &now.enums[&format!("kokewm.policy.v1.{e}")];
        assert_eq!(
            values.values().last().map(String::as_str),
            Some(last),
            "{e} ends at the table's last value"
        );
    }
    assert_eq!(now.enums["kokewm.policy.v1.OverviewSymbol"].len(), 17);
    for (e, len) in [
        ("ShaderKind", 4),
        ("ShaderRejection", 11),
        ("EffectSecond", 3),
    ] {
        assert_eq!(
            now.enums[&format!("kokewm.policy.v1.{e}")].len(),
            len,
            "{e} has the table's values"
        );
    }
    for &(e, number, name) in STAGE4_VALUES {
        assert_eq!(value(e, number).as_deref(), Some(name), "{e} {number}");
    }
    for message in ["Command", "Event"] {
        assert_eq!(
            now.reserved[&format!("kokewm.policy.v1.{message}")],
            [(102, 200)],
            "{message} keeps 102 to 199 for the UI tree"
        );
    }
}

/// Stage 4 adds to stage 3 (m7-stage4-freeze 5): everything stage 3 froze is in stage 4's
/// record, and `Command` and `Event` keep 102 to 199 for the UI tree (stage 4 adds no UI
/// command or event).
#[test]
fn the_fourth_stage_keeps_the_third() {
    let tier4 = frozen("tier4");
    assert_eq!(tier4.breaks(&frozen("tier3")), Vec::<String>::new());
    for message in ["Command", "Event"] {
        assert_eq!(
            tier4.reserved[&format!("kokewm.policy.v1.{message}")],
            [(102, 200)],
            "{message} keeps 102 to 199 for the UI tree"
        );
    }
}

/// The final record of stage 4 retires `OverviewBody`'s 6 (the user's answer A9 of
/// 2026-11-16): reserved, and no field there.
#[test]
fn the_fourth_stage_retires_the_overview_body_s_6() {
    let tier4 = frozen("tier4");
    let body = "kokewm.policy.v1.OverviewBody";
    assert_eq!(tier4.reserved[body], [(6, 7)]);
    assert!(!tier4.messages[body].contains_key(&6));
}

/// The record of stage 4 holds the freeze table's entries, every one of them, and what it
/// adds to the messages and enums of stage 3 is the table's and nothing else.
#[test]
fn the_fourth_stage_holds_its_entries() {
    let tier3 = frozen("tier3");
    let tier4 = frozen("tier4");
    for &(message, number, name, type_name) in STAGE4_FIELDS {
        let shape = tier4.messages[&format!("kokewm.policy.v1.{message}")]
            .get(&number)
            .unwrap_or_else(|| panic!("{message} {number} ({name}) is in the record"));
        assert_eq!(
            (shape.name.as_str(), shape.type_name.as_str()),
            (name, type_name),
            "{message} {number}"
        );
    }
    for &(e, number, name) in STAGE4_VALUES {
        assert_eq!(
            tier4.enums[&format!("kokewm.policy.v1.{e}")]
                .get(&number)
                .map(String::as_str),
            Some(name),
            "{e} {number}"
        );
    }
    let mut added_fields = Vec::new();
    for (message, fields) in &tier3.messages {
        for number in tier4.messages[message].keys() {
            if !fields.contains_key(number) {
                added_fields.push((message.clone(), *number));
            }
        }
    }
    let mut table_fields: Vec<(String, i32)> = STAGE4_FIELDS
        .iter()
        .map(|&(message, number, ..)| (format!("kokewm.policy.v1.{message}"), number))
        .filter(|(message, _)| tier3.messages.contains_key(message))
        .collect();
    table_fields.sort();
    assert_eq!(
        added_fields, table_fields,
        "the fields stage 4 adds to stage 3's messages"
    );
    let mut added_values = Vec::new();
    for (e, values) in &tier3.enums {
        for number in tier4.enums[e].keys() {
            if !values.contains_key(number) {
                added_values.push((e.clone(), *number));
            }
        }
    }
    let mut table_values: Vec<(String, i32)> = STAGE4_VALUES
        .iter()
        .map(|&(e, number, _)| (format!("kokewm.policy.v1.{e}"), number))
        .filter(|(e, _)| tier3.enums.contains_key(e))
        .collect();
    table_values.sort();
    table_values.dedup();
    assert_eq!(
        added_values, table_values,
        "the values stage 4 adds to stage 3's enums"
    );
}

/// Stage 5 adds to stage 4 (m8-stage5-freeze 0, 5): everything stage 4 froze is in stage 5's
/// record, `Command` and `Event` keep 102 to 199 (stage 5 adds no command, and its one event,
/// `pointer_hover`, takes 16 below 100), and the numbers stages kept for a later one stay
/// kept: [`KEPT_FOR_LATER`] is unchanged and stage 5 takes none of its numbers (`UiDeclare`'s
/// 3 and `OverviewNode`'s 6 stay reserved).
#[test]
fn the_fifth_stage_keeps_the_fourth() {
    let tier5 = frozen("tier5");
    assert_eq!(tier5.breaks(&frozen("tier4")), Vec::<String>::new());
    assert_eq!(
        KEPT_FOR_LATER,
        [
            ("kokewm.policy.v1.Command", 100, 200),
            ("kokewm.policy.v1.Event", 100, 200),
            ("kokewm.policy.v1.UiDeclare", 3, 4),
            ("kokewm.policy.v1.OverviewNode", 6, 7),
        ]
    );
    for (message, reserved) in [
        ("Command", (102, 200)),
        ("Event", (102, 200)),
        ("UiDeclare", (3, 4)),
        ("OverviewNode", (6, 7)),
    ] {
        assert_eq!(
            tier5.reserved[&format!("kokewm.policy.v1.{message}")],
            [reserved],
            "{message} keeps what a stage kept for a later one"
        );
    }
}

/// One field of the shape the freeze keeps: a message (`type_name`), a bool, in a oneof or not.
fn field(name: &str, type_name: Option<&str>, oneof: Option<&str>) -> FieldShape {
    FieldShape {
        name: name.into(),
        kind: Some(if type_name.is_some() {
            Type::Message
        } else {
            Type::Bool
        }),
        type_name: type_name.map_or_else(String::new, |t| format!(".kokewm.policy.v1.{t}")),
        label: Some(Label::Optional),
        oneof: oneof.map(Into::into),
        proto3_optional: false,
    }
}

/// Stage 6 adds to stage 5's record two commands (`warp_cursor`, `set_tiled`), one field of a
/// manage reply (`tiled`) and two messages (`SetTiled`, `TiledEdges`), and nothing else.
#[test]
fn stage_six_adds_only_its_commands_and_tiled_edges_to_stage_five() {
    let mut expected = frozen("tier5");
    let commands = expected
        .messages
        .get_mut("kokewm.policy.v1.Command")
        .unwrap();
    for (number, name, message) in [(25, "warp_cursor", "Point"), (26, "set_tiled", "SetTiled")] {
        let added = commands.insert(number, field(name, Some(message), Some("kind")));
        assert!(added.is_none(), "{name}");
    }
    let manage = expected
        .messages
        .get_mut("kokewm.policy.v1.ManageReply")
        .unwrap();
    assert!(
        manage
            .insert(9, field("tiled", Some("TiledEdges"), None))
            .is_none()
    );
    let messages = [
        (
            "SetTiled",
            vec![
                (1, field("id", Some("PolicyWindowId"), None)),
                (2, field("edges", Some("TiledEdges"), None)),
            ],
        ),
        (
            "TiledEdges",
            vec![
                (1, field("top", None, None)),
                (2, field("bottom", None, None)),
                (3, field("left", None, None)),
                (4, field("right", None, None)),
            ],
        ),
    ];
    for (name, fields) in messages {
        let name = format!("kokewm.policy.v1.{name}");
        assert!(expected.reserved.insert(name.clone(), Vec::new()).is_none());
        assert!(
            expected
                .reserved_names
                .insert(name.clone(), Vec::new())
                .is_none()
        );
        assert!(
            expected
                .messages
                .insert(name, fields.into_iter().collect())
                .is_none()
        );
    }
    assert_eq!(frozen("tier6"), expected);
}

/// Stage 7 adds to stage 6's record what a client says of its toplevel (three fields of
/// `WindowInfo` and the same of `ManageHints`), one event (`bell`) and its message (`Bell`),
/// and nothing else.
#[test]
fn stage_seven_adds_only_what_clients_say_of_toplevels_and_the_bell_to_stage_six() {
    let mut expected = frozen("tier6");
    let mut add = |message: &str, number, shape: FieldShape| {
        let fields = expected
            .messages
            .get_mut(&format!("kokewm.policy.v1.{message}"))
            .unwrap();
        let name = shape.name.clone();
        assert!(fields.insert(number, shape).is_none(), "{message}.{name}");
    };
    let text = |name| FieldShape {
        kind: Some(Type::String),
        ..field(name, None, None)
    };
    for (message, first) in [("WindowInfo", 13), ("ManageHints", 8)] {
        add(message, first, field("modal", None, None));
        add(message, first + 1, text("toplevel_tag"));
        add(message, first + 2, text("toplevel_description"));
    }
    add("Event", 17, field("bell", Some("Bell"), Some("kind")));
    let bell = "kokewm.policy.v1.Bell".to_owned();
    expected.reserved.insert(bell.clone(), Vec::new());
    expected.reserved_names.insert(bell.clone(), Vec::new());
    expected.messages.insert(
        bell,
        [(1, field("window", Some("PolicyWindowId"), None))].into(),
    );
    assert_eq!(frozen("tier7"), expected);
}

/// Stage 8 adds to stage 7's record one event (`message`) and its message (`PolicyMessage`), one
/// command (`show_overlay`) with its two messages (`ShowOverlay`, `OverlayId`) and its enum
/// (`OverlayAnchor`), a value of `DeclarationKind`, and nothing else (ADR-047).
#[test]
fn stage_eight_adds_only_the_user_s_messages_and_the_overlays_to_stage_seven() {
    let mut expected = frozen("tier7");
    let of_type = |name, kind| FieldShape {
        kind: Some(kind),
        ..field(name, None, None)
    };
    for (message, number, shape) in [
        (
            "Event",
            18,
            field("message", Some("PolicyMessage"), Some("kind")),
        ),
        (
            "Command",
            27,
            field("show_overlay", Some("ShowOverlay"), Some("kind")),
        ),
    ] {
        let fields = expected
            .messages
            .get_mut(&format!("kokewm.policy.v1.{message}"))
            .unwrap();
        assert!(fields.insert(number, shape).is_none(), "{message}");
    }
    let messages = [
        (
            "PolicyMessage",
            vec![
                (1, of_type("name", Type::String)),
                (2, of_type("body", Type::String)),
            ],
        ),
        ("OverlayId", vec![(1, of_type("value", Type::Uint32))]),
        (
            "ShowOverlay",
            vec![
                (1, field("id", Some("OverlayId"), None)),
                (2, field("tree", Some("UiNode"), None)),
                (3, field("output", Some("PolicyOutputId"), None)),
                (
                    4,
                    FieldShape {
                        kind: Some(Type::Enum),
                        ..field("anchor", Some("OverlayAnchor"), None)
                    },
                ),
                (5, field("margin", Some("UiVec2"), None)),
                (6, of_type("duration_ms", Type::Uint32)),
            ],
        ),
    ];
    for (name, fields) in messages {
        let name = format!("kokewm.policy.v1.{name}");
        expected.reserved.insert(name.clone(), Vec::new());
        expected.reserved_names.insert(name.clone(), Vec::new());
        let fields = fields.into_iter().collect();
        assert!(expected.messages.insert(name, fields).is_none());
    }
    let kinds = expected
        .enums
        .get_mut("kokewm.policy.v1.DeclarationKind")
        .unwrap();
    assert!(
        kinds
            .insert(12, "DECLARATION_KIND_OVERLAY".into())
            .is_none()
    );
    let anchors = [
        "UNSPECIFIED",
        "CENTER",
        "TOP",
        "BOTTOM",
        "LEFT",
        "RIGHT",
        "TOP_LEFT",
        "TOP_RIGHT",
        "BOTTOM_LEFT",
        "BOTTOM_RIGHT",
    ];
    let anchor = "kokewm.policy.v1.OverlayAnchor".to_owned();
    expected.enum_reserved.insert(anchor.clone(), Vec::new());
    expected.reserved_names.insert(anchor.clone(), Vec::new());
    expected.enums.insert(
        anchor,
        (0..)
            .zip(anchors.map(|name| format!("OVERLAY_ANCHOR_{name}")))
            .collect(),
    );
    assert_eq!(frozen("tier8"), expected);
    let dir = temporary();
    assert_eq!(compiled(Path::new(PROTO_ROOT), dir.path()), expected);
}

/// The record of stage 5 adds only the entries from its freeze table.
#[test]
fn the_fifth_stage_holds_its_entries() {
    assert_adds_the_fifth_stage_s_table(&frozen("tier5"), &frozen("tier4"), "the record");
}

/// That `shapes` (`of`: the schema or the record of stage 5) adds to stage 4's record exactly
/// the freeze table's entries of stage 5 (m8-stage5-freeze 1.1–1.3), with the table's oneofs
/// and presence, its five new messages and its one new enum.
fn assert_adds_the_fifth_stage_s_table(shapes: &Shapes, tier4: &Shapes, of: &str) {
    let field = |message: &str, number: i32| {
        shapes
            .messages
            .get(&format!("kokewm.policy.v1.{message}"))
            .and_then(|fields| fields.get(&number))
            .cloned()
    };
    for &(message, number, name, type_name) in STAGE5_FIELDS {
        let shape = field(message, number)
            .unwrap_or_else(|| panic!("{of}: {message} {number} ({name}) is there"));
        assert_eq!(
            (shape.name.as_str(), shape.type_name.as_str()),
            (name, type_name),
            "{of}: {message} {number}"
        );
    }
    for &(e, number, name) in STAGE5_VALUES {
        assert_eq!(
            shapes
                .enums
                .get(&format!("kokewm.policy.v1.{e}"))
                .and_then(|values| values.get(&number))
                .map(String::as_str),
            Some(name),
            "{of}: {e} {number}"
        );
    }
    let mut added_fields = Vec::new();
    for (message, fields) in &tier4.messages {
        for number in shapes.messages[message].keys() {
            if !fields.contains_key(number) {
                added_fields.push((message.clone(), *number));
            }
        }
    }
    let mut table_fields: Vec<(String, i32)> = STAGE5_FIELDS
        .iter()
        .map(|&(message, number, ..)| (format!("kokewm.policy.v1.{message}"), number))
        .filter(|(message, _)| tier4.messages.contains_key(message))
        .collect();
    table_fields.sort();
    assert_eq!(
        added_fields, table_fields,
        "{of}: the fields stage 5 adds to stage 4's messages"
    );
    let mut added_values = Vec::new();
    for (e, values) in &tier4.enums {
        for number in shapes.enums[e].keys() {
            if !values.contains_key(number) {
                added_values.push((e.clone(), *number));
            }
        }
    }
    let mut table_values: Vec<(String, i32)> = STAGE5_VALUES
        .iter()
        .map(|&(e, number, _)| (format!("kokewm.policy.v1.{e}"), number))
        .filter(|(e, _)| tier4.enums.contains_key(e))
        .collect();
    table_values.sort();
    assert_eq!(
        added_values, table_values,
        "{of}: the values stage 5 adds to stage 4's enums"
    );
    let new_messages: Vec<&str> = shapes
        .messages
        .keys()
        .filter(|m| !tier4.messages.contains_key(*m))
        .map(|m| m.trim_start_matches("kokewm.policy.v1."))
        .collect();
    assert_eq!(
        new_messages, STAGE5_MESSAGES,
        "{of}: the messages stage 5 adds"
    );
    for message in STAGE5_MESSAGES {
        let mut numbers: Vec<i32> = shapes.messages[&format!("kokewm.policy.v1.{message}")]
            .keys()
            .copied()
            .collect();
        let mut table: Vec<i32> = STAGE5_FIELDS
            .iter()
            .filter(|(m, ..)| *m == message)
            .map(|&(_, number, ..)| number)
            .collect();
        numbers.sort_unstable();
        table.sort_unstable();
        assert_eq!(numbers, table, "{of}: {message} has the table's fields");
    }
    let new_enums: Vec<&str> = shapes
        .enums
        .keys()
        .filter(|e| !tier4.enums.contains_key(*e))
        .map(|e| e.trim_start_matches("kokewm.policy.v1."))
        .collect();
    assert_eq!(new_enums, STAGE5_ENUMS, "{of}: the enums stage 5 adds");
    for e in STAGE5_ENUMS {
        let mut numbers: Vec<i32> = shapes.enums[&format!("kokewm.policy.v1.{e}")]
            .keys()
            .copied()
            .collect();
        let mut table: Vec<i32> = STAGE5_VALUES
            .iter()
            .filter(|(t, ..)| *t == e)
            .map(|&(_, number, _)| number)
            .collect();
        numbers.sort_unstable();
        table.sort_unstable();
        assert_eq!(numbers, table, "{of}: {e} has the table's values");
    }
    for (message, number, oneof) in [
        ("OverviewAction", 9, Some("kind")),
        ("OverviewInput", 5, Some("on")),
        ("OverviewSend", 1, Some("window")),
        ("OverviewSend", 2, Some("window")),
        ("OverviewSend", 3, Some("window")),
        ("OverviewSend", 4, Some("to")),
        ("OverviewSend", 5, Some("to")),
        ("OverviewSend", 6, Some("to")),
        ("OverviewSend", 7, Some("to")),
        ("OverviewSend", 8, None),
        ("UiStyle", 36, None),
        ("DeclareCursor", 7, None),
        ("WindowChanged", 4, None),
        ("UiBinding", 6, None),
        ("UiBinding", 7, None),
        ("UiBinding", 8, None),
        ("UiContent", 6, Some("kind")),
        ("Event", 16, Some("kind")),
        ("PointerHover", 1, None),
        ("PointerHover", 2, None),
        ("PointerHover", 3, None),
        ("ActivationToken", 2, None),
    ] {
        assert_eq!(
            field(message, number).and_then(|f| f.oneof).as_deref(),
            oneof,
            "{of}: {message} {number}'s oneof"
        );
    }
    assert!(
        field("UiTextShadow", 6).is_some_and(|f| f.proto3_optional),
        "{of}: a text shadow's blend says whether it is there"
    );
    assert_eq!(
        field("UiTextShadows", 1).and_then(|f| f.label),
        Some(Label::Repeated),
        "{of}"
    );
}

/// The check fails on each kind of change that breaks a frozen stage, and passes an addition.
#[test]
fn a_change_that_breaks_a_stage_fails_the_check() {
    let tier1 = frozen("tier1");
    let tier2 = frozen("tier2");
    let tier3 = frozen("tier3");
    let tier4 = frozen("tier4");
    let tier5 = frozen("tier5");
    let breaking = [
        // Stage 1: a field taken away, renumbered, retyped, renamed.
        ("  uint32 min_version = 3;\n", "", &tier1),
        (
            "  uint32 min_version = 3;\n",
            "  uint32 min_version = 9;\n",
            &tier1,
        ),
        (
            "  uint32 min_version = 3;\n",
            "  uint64 min_version = 3;\n",
            &tier1,
        ),
        (
            "  uint32 min_version = 3;\n",
            "  uint32 lowest_version = 3;\n",
            &tier1,
        ),
        // Stage 2: a field taken away, renumbered, moved into a oneof; an enum value taken
        // away and renumbered.
        ("  GroupId group = 12;\n", "", &tier2),
        ("  uint32 gap_px = 1;\n", "  uint32 gap_px = 2;\n", &tier2),
        (
            "  uint32 gap_px = 1;\n",
            "  oneof gap {\n    uint32 gap_px = 1;\n  }\n",
            &tier2,
        ),
        ("  EFFECT_SLIDE = 6;\n", "", &tier2),
        ("  EFFECT_SLIDE = 6;\n", "  EFFECT_SLIDE = 16;\n", &tier2),
        // Stage 3: a field taken away, renumbered, retyped, made optional; an enum value
        // taken away; a field renamed.
        ("  double brightness = 6;\n", "", &tier3),
        (
            "  double brightness = 6;\n",
            "  double brightness = 8;\n",
            &tier3,
        ),
        (
            "  double brightness = 6;\n",
            "  float brightness = 6;\n",
            &tier3,
        ),
        (
            "  double brightness = 6;\n",
            "  optional double brightness = 6;\n",
            &tier3,
        ),
        ("  CURSOR_FORM_DECORATE = 2;\n", "", &tier3),
        (
            "  UiLimits ui_limits = 2;\n",
            "  UiLimits limits = 2;\n",
            &tier3,
        ),
        // Stage 4: a command taken away, an enum value renumbered, a field moved into a oneof.
        ("    DeclareEffect declare_effect = 20;\n", "", &tier4),
        (
            "  SHADER_REJECTION_QUARANTINED = 10;\n",
            "  SHADER_REJECTION_QUARANTINED = 12;\n",
            &tier4,
        ),
        (
            "  uint32 revision = 5;\n",
            "  oneof revised {\n    uint32 revision = 5;\n  }\n",
            &tier4,
        ),
        // Stage 4's final freeze: a field takes the number OverviewBody retired (A9).
        (
            "  reserved 6;\n  // What it asks the policy with",
            "  bool ends_on_output_change = 6;\n  // What it asks the policy with",
            &tier4,
        ),
        // J-7932: a value takes the number an enum of stage 3 retired; a message of stage 3
        // gives up a name it reserved (UiNode's and UiStyle's).
        (
            "  // INACTIVE (a draft): a FOCUSED case now.\n  reserved 4;\n",
            "  UI_STYLE_STATE_INACTIVE = 4;\n",
            &tier3,
        ),
        ("  reserved \"inactive\", \"transition\";\n", "", &tier3),
        (
            "  reserved \"background\", \"shadow\";\n",
            "  reserved \"background\";\n",
            &tier3,
        ),
    ];
    for (from, to, stage) in breaking {
        let (dir, root) = edited(from, to);
        let breaks = compiled(&root, dir.path()).breaks(stage);
        assert!(!breaks.is_empty(), "{from:?} → {to:?} passed the check");
    }
    // Stage 5: an action taken away, an enum value renumbered, a field moved into a oneof,
    // retyped, renamed; its event taken away, a value of its new enum renumbered; the press of
    // an activation's token retyped. Its record alone catches them: stage 4's does not hold
    // what they change.
    let stage5_breaking = [
        ("    OverviewSend send_window = 9;\n", ""),
        (
            "  UI_INPUT_COMPONENT_ANGLE = 7;\n",
            "  UI_INPUT_COMPONENT_ANGLE = 8;\n",
        ),
        (
            "  bool follow = 8;\n",
            "  oneof then {\n    bool follow = 8;\n  }\n",
        ),
        ("  uint32 buttons = 1;\n", "  uint64 buttons = 1;\n"),
        ("  CursorLive live = 7;\n", "  CursorLive playing = 7;\n"),
        (
            "  float spin_back_ms_per_degree = 8;\n",
            "  double spin_back_ms_per_degree = 8;\n",
        ),
        ("    Empty window_app_icon = 6;\n", ""),
        (
            "  UI_STATE_ATOM_HAS_ICON = 15;\n",
            "  UI_STATE_ATOM_HAS_ICON = 16;\n",
        ),
        ("    PointerHover pointer_hover = 16;\n", ""),
        (
            "  HOVER_CAUSE_MOTION_UNFOCUSED = 3;\n",
            "  HOVER_CAUSE_MOTION_UNFOCUSED = 4;\n",
        ),
        ("  bool from_press = 2;\n", "  uint32 from_press = 2;\n"),
    ];
    for (from, to) in stage5_breaking {
        let (dir, root) = edited(from, to);
        let now = compiled(&root, dir.path());
        assert!(
            !now.breaks(&tier5).is_empty(),
            "{from:?} → {to:?} passed the check"
        );
        assert_eq!(
            now.breaks(&tier4),
            Vec::<String>::new(),
            "{from:?} → {to:?} changes stage 5 alone"
        );
    }

    let (dir, root) = edited(
        "  uint32 gap_px = 1;\n",
        "  uint32 gap_px = 1;\n  // Added after the freeze.\n  uint32 later = 2;\n",
    );
    let added = compiled(&root, dir.path());
    assert_eq!(added.breaks(&tier1), Vec::<String>::new());
    assert_eq!(added.breaks(&tier2), Vec::<String>::new());
    assert_eq!(added.breaks(&tier3), Vec::<String>::new());
    assert_eq!(added.breaks(&tier4), Vec::<String>::new());
    assert_eq!(added.breaks(&tier5), Vec::<String>::new());

    let (dir, root) = edited(
        "  SHADER_REJECTION_QUARANTINED = 10;\n",
        "  SHADER_REJECTION_QUARANTINED = 10;\n  // Added after the freeze.\n  \
         SHADER_REJECTION_LATER = 11;\n",
    );
    let added = compiled(&root, dir.path());
    for stage in [&tier1, &tier2, &tier3, &tier4, &tier5] {
        assert_eq!(added.breaks(stage), Vec::<String>::new());
    }

    let (dir, root) = edited(
        "  bool follow = 8;\n",
        "  bool follow = 8;\n  // Added after the freeze.\n  uint32 later = 9;\n",
    );
    let added = compiled(&root, dir.path());
    for stage in [&tier1, &tier2, &tier3, &tier4, &tier5] {
        assert_eq!(added.breaks(stage), Vec::<String>::new());
    }
}

/// CP-M4-4 R5-5 (ADR-022 decision 1, S12): a frozen stage's `reserved` range shrinks only
/// where new fields take numbers it kept for a later stage ([`KEPT_FOR_LATER`]). Version 3
/// (M6) shrinks `Command`'s 100 to 199 to 102 to 199 where `ui_declare` and `ui_patch` take 100
/// and 101 (the schema now passes: `the_frozen_stages_are_in_the_schema_unchanged`); taking
/// the range away, or one of those fields with its number left empty, fails the check.
#[test]
fn a_reserved_range_shrinks_only_for_new_fields() {
    let tier2 = frozen("tier2");
    let breaking = [
        (
            "  // The UI tree's commands to come: the UI the policy declares and kokeWM draws.\n  \
             reserved 102 to 199;\n",
            "",
        ),
        (
            "    // One slot of the UI, whole (a declaration). Version 3.\n    \
             UiDeclare ui_declare = 100;\n",
            "",
        ),
    ];
    for (from, to) in breaking {
        let (dir, root) = edited(from, to);
        let breaks = compiled(&root, dir.path()).breaks(&tier2);
        assert!(!breaks.is_empty(), "{from:?} → {to:?} passed the check");
    }
}

/// ADR-022 decision 5: `World.pointer` is deprecated in the schema, and prost marks the field
/// so (`-D warnings` lets only the conversions of stage 1 name it).
#[test]
fn the_worlds_pointer_is_deprecated() {
    let schema = std::fs::read_to_string(Path::new(PROTO_ROOT).join(SCHEMA)).expect("the schema");
    assert!(schema.contains("  Point pointer = 7 [deprecated = true];\n"));
    let wire = include_str!("../src/wire/kokewm.policy.v1.rs");
    let world = wire
        .split("pub struct World {")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("the wire's World");
    let pointer = world
        .split("pub pointer:")
        .next()
        .and_then(|before| before.rsplit("pub ").next())
        .expect("World's pointer");
    assert!(pointer.contains("#[deprecated]"), "{pointer}");
}

/// A host's hello: the highest version and the lowest (0: the host does not send it).
fn hello(highest: u32, lowest: u32) -> Hello {
    Hello {
        protocol_version: highest,
        host_name: "a host".into(),
        min_version: lowest,
    }
}

/// The stage `kokewm` speaks with a host that says `hello`, or why they cannot talk.
fn chosen(kokewm: Versions, hello: &Hello) -> Result<u32, SessionError> {
    let mut arbiter = Arbiter::speaking(kokewm);
    arbiter.connect().expect("a connection");
    let world = World {
        serial: 1,
        outputs: Vec::new(),
        windows: Vec::new(),
        stack: Vec::new(),
        window_focus: None,
        keyboard_owner_kind: OwnerKind::None,
        pointer: None,
        groups: Vec::new(),
    };
    arbiter.hello(hello, world)?;
    Ok(arbiter.version().expect("a version once welcomed"))
}

/// The matrix of ADR-022's addenda of M4's stage 2 and M6's stage 3 (m6-stage3-freeze 6.1),
/// of M7's stage 4 (m7-stage4-freeze 6.1) and of M8's stage 5 (m8-stage5-freeze 6.1, the
/// draft): hosts of M2 and M3-0 (who send no lowest version), of M3 (stage 1, with Z7b's
/// range), of M4 to M5b (stages 1 and 2), of M6 (stages 2 and 3: K5 dropped the first, k = 2),
/// of stage 3 alone, of M7 (stages 3 and 4, the proposal), of stage 4 alone, of M8 (stages 2 to
/// 5) and of stage 5 alone, and kokeWMs of M3 (stage 1), M4 to M5b (stages 1 and 2), M6
/// (stages 2 and 3), M7 (stages 2 to 4) and M8 (stages 2 to 5). A pair talks at the highest
/// stage both speak; M6's, M7's and M8's kokeWM refuse a host of stage 1 alone
/// (`SessionError::Version`: FloatingPolicy decides, as without a host), M3's and M5b's a host
/// of stage 3 alone, M6's a host of stage 4 alone, and M6's and M7's a host of stage 5 alone.
/// The M7 host as it ships says (4, 2) (`PolicySession`'s `MinProtocolVersion = 2`, J-6272),
/// the freeze table 6.1's row since the user's answer A10 of 2026-11-16; the earlier
/// proposal's (4, 3) left the table but its row stays held here. The M8 host as it ships says
/// (5, 2) (m8-plan 4).
#[test]
fn every_host_and_kokewm_talk_at_the_highest_stage_they_share() {
    let m3 = Versions::new(1, 1).expect("stage 1");
    let m4 = Versions::new(1, 2).expect("stages 1 and 2");
    let m6 = Versions::new(2, 3).expect("stages 2 and 3");
    let m7 = Versions::new(2, 4).expect("stages 2 to 4");
    let m8 = Versions::new(2, 5).unwrap();
    let six = Versions::new(2, 6).unwrap();
    let seven = Versions::new(2, 7).unwrap();
    assert_eq!(PROTOCOL_VERSIONS, Versions::new(2, 8).unwrap());
    let hosts = [
        ("M2 and M3-0", hello(1, 0)),
        ("M3", hello(1, 1)),
        ("M4 to M5b", hello(2, 1)),
        ("M6", hello(3, 2)),
        ("stage 3 alone", hello(3, 3)),
        ("M7", hello(4, 3)),
        ("M7 as shipped", hello(4, 2)),
        ("stage 4 alone", hello(4, 4)),
        ("M8 as shipped", hello(5, 2)),
        ("stage 5 alone", hello(5, 5)),
        ("stage 6 as shipped", hello(6, 2)),
        ("stage 6 alone", hello(6, 6)),
        ("stage 7 as shipped", hello(7, 2)),
        ("stage 7 alone", hello(7, 7)),
        ("current", hello(8, 2)),
        ("stage 8 alone", hello(8, 8)),
    ];
    let expected = [
        [Some(1), Some(1), None, None, None, None, None, None],
        [Some(1), Some(1), None, None, None, None, None, None],
        [
            Some(1),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
            Some(2),
        ],
        [
            None,
            Some(2),
            Some(3),
            Some(3),
            Some(3),
            Some(3),
            Some(3),
            Some(3),
        ],
        [
            None,
            None,
            Some(3),
            Some(3),
            Some(3),
            Some(3),
            Some(3),
            Some(3),
        ],
        [
            None,
            None,
            Some(3),
            Some(4),
            Some(4),
            Some(4),
            Some(4),
            Some(4),
        ],
        [
            None,
            Some(2),
            Some(3),
            Some(4),
            Some(4),
            Some(4),
            Some(4),
            Some(4),
        ],
        [
            None,
            None,
            None,
            Some(4),
            Some(4),
            Some(4),
            Some(4),
            Some(4),
        ],
        [
            None,
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(5),
            Some(5),
            Some(5),
        ],
        [None, None, None, None, Some(5), Some(5), Some(5), Some(5)],
        [
            None,
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(6),
            Some(6),
            Some(6),
        ],
        [None, None, None, None, None, Some(6), Some(6), Some(6)],
        [
            None,
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(6),
            Some(7),
            Some(7),
        ],
        [None, None, None, None, None, None, Some(7), Some(7)],
        [
            None,
            Some(2),
            Some(3),
            Some(4),
            Some(5),
            Some(6),
            Some(7),
            Some(8),
        ],
        [None, None, None, None, None, None, None, Some(8)],
    ];
    assert_eq!(hosts.len(), expected.len(), "a row for each host");
    for ((name, hello), want) in hosts.iter().zip(expected) {
        let got = [
            chosen(m3, hello),
            chosen(m4, hello),
            chosen(m6, hello),
            chosen(m7, hello),
            chosen(m8, hello),
            chosen(six, hello),
            chosen(seven, hello),
            chosen(PROTOCOL_VERSIONS, hello),
        ]
        .map(|r| match r {
            Ok(version) => Some(version),
            Err(SessionError::Version { .. }) => None,
            Err(other) => panic!("the host of {name}: {other:?}"),
        });
        assert_eq!(
            got, want,
            "the host of {name}: with M3's kokeWM, with M4's to M5b's, with M6's, with M7's, \
             with M8's, with stage 6's, with stage 7's and with the current version"
        );
    }
}
