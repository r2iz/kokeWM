// SPDX-License-Identifier: GPL-3.0-or-later
//! The conformance vectors: one JSON file per scenario in `proto/kokewm/policy/v1/conformance/`,
//! which the C# test suite reads too.
//!
//! ```json
//! {"about": "what the scenario shows",
//!  "stage": 2,                                  // the contract's stage: 2 (k = 2)
//!  "steps": [
//!    {"world": World},                          // kokeWM's world from here on
//!    {"manage": Manage, "expect": ManageReply}, // a new window; "expect" is optional
//!    {"press": "Alt+Tab"},                      // keys the policy bound to a callback
//!    {"activate": Activate},
//!    {"activateGroup": ActivateGroupRequest},   // stage 2
//!    {"event": Event},
//!    {"reconnect": {}}                          // the session ends; the next starts anew
//!  ]}
//! ```
//!
//! `World`, `Manage`, `ManageReply`, `Activate`, `ActivateGroupRequest` and `Event` are the
//! `.proto` messages in the protobuf JSON mapping (lowerCamelCase field names, enums by name,
//! an absent scalar at its default). They are read into the contract as the wire reads them:
//! a message field the `.proto` does not say may be absent, and an enum, must be there; an
//! unknown field is a mistake in the vector. Any step may say `"why"`. Only a `manage` step
//! may `expect`: what both of kokeWM's policies answer (m2-plan W5).
//!
//! A vector is played in the second stage (m4-plan V8; kokeWM speaks versions 2 and 3 since
//! m6-plan K5, k = 2, so the vectors written for the first stage are played in the second,
//! their world's pointer moved into the requests: J-3747): its worlds have no pointer, which a
//! `press` step gives (`"pointer": Point`) as a `manage` step's message does; kokeWM sends the
//! world's changes. A `press` step may say
//! `"ifBound": true`: a policy that bound the keys to no callback skips it (the default
//! host's workspace keys and grid, which FloatingPolicy has not).

use std::path::{Path, PathBuf};

use koke_policy::contract::{
    ActivationSource, ActivationToken, BindingRefusal, ChangeReason, DecorationMode, Event,
    GridCell, GroupDecl, GroupId, GroupSwitchCause, HeadIdentity, Home, InteractiveKind,
    ManageHints, ManageReply, OutputInfo, OwnerKind, Point, PolicyOutputId, PolicyWindowId, Rect,
    RefusedBinding, ResizeEdges, SessionEvent, Size, WindowInfo, WindowState, World,
};
use serde_json::{Map, Value};

const DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../proto/kokewm/policy/v1/conformance"
);

/// One scenario.
pub(crate) struct Vector {
    /// Its file's name, without `.json`.
    pub(crate) name: String,
    /// The contract's stage (version) it is played in.
    pub(crate) stage: u32,
    pub(crate) steps: Vec<Step>,
}

pub(crate) enum Step {
    /// kokeWM's world from this step on.
    World(World),
    /// kokeWM asks where a new window goes; with `expect`, what both policies answer.
    Manage {
        id: PolicyWindowId,
        hints: ManageHints,
        /// Where the pointer is: the second stage's.
        pointer: Option<Point>,
        expect: Option<ManageReply>,
    },
    /// The user presses keys the policy bound to a callback; with `if_bound`, a policy that
    /// bound them to none skips the step.
    Press {
        keys: String,
        /// Where the pointer is: the second stage's.
        pointer: Option<Point>,
        if_bound: bool,
    },
    /// A client asks to activate a window.
    Activate {
        id: PolicyWindowId,
        token: ActivationToken,
        /// Who asks: the second stage's.
        source: Option<ActivationSource>,
    },
    /// kokeWM asks whether an output may show a group (the second stage).
    ActivateGroup {
        output: PolicyOutputId,
        group: GroupId,
        cause: GroupSwitchCause,
    },
    /// kokeWM tells the policy what happened.
    Event(Event),
    /// The session ends; the next step starts another, from the world as it is then.
    Reconnect,
}

/// Every vector, by name.
pub(crate) fn all() -> Vec<Vector> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(DIR)
        .unwrap_or_else(|e| panic!("{DIR}: {e}"))
        .map(|entry| entry.unwrap_or_else(|e| panic!("{DIR}: {e}")).path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no vectors in {DIR}");
    paths.iter().map(|path| read(path)).collect()
}

fn read(path: &Path) -> Vector {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_else(|| panic!("{}: not a UTF-8 name", path.display()))
        .to_owned();
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let value: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    let top = Fields::new(&value, &name, &["about", "stage", "steps"]);
    assert!(
        !top.string("about").is_empty(),
        "{name}: says nothing about itself"
    );
    let stage = top.u32("stage");
    assert_eq!(stage, 2, "{name}: no stage {stage} (kokeWM speaks 2 and 3)");
    let steps = top.required("steps", |v, at| list(v, at, step));
    for (n, step) in steps.iter().enumerate() {
        let at = format!("{name} step {n}");
        stage_has(stage, step, &at);
    }
    Vector { name, stage, steps }
}

/// Checks that `step` (at `at`) is of `stage`: the pointer in the world in the first stage,
/// in the requests in the second, and the requests of the second stage only there.
fn stage_has(stage: u32, step: &Step, at: &str) {
    let pointer_in_request = match step {
        Step::World(world) => {
            assert_eq!(
                world.pointer.is_some(),
                stage == 1,
                "{at}: a world of stage {stage} {} a pointer",
                if stage == 1 { "has" } else { "has no" }
            );
            assert!(
                stage >= 2 || world.groups.is_empty(),
                "{at}: groups are the second stage's"
            );
            None
        }
        Step::Manage { pointer, .. } | Step::Press { pointer, .. } => Some(pointer.is_some()),
        Step::Activate { source, .. } => Some(source.is_some()),
        Step::ActivateGroup { .. } => {
            assert_eq!(stage, 2, "{at}: kokeWM asks this from the second stage");
            None
        }
        Step::Event(_) | Step::Reconnect => None,
    };
    if let Some(present) = pointer_in_request {
        assert!(
            !present || stage >= 2,
            "{at}: a request's pointer and source are the second stage's"
        );
    }
}

fn step(value: &Value, at: &str) -> Step {
    const ACTIONS: [&str; 7] = [
        "world",
        "manage",
        "press",
        "activate",
        "activateGroup",
        "event",
        "reconnect",
    ];
    let m = Fields::new(
        value,
        at,
        &[&ACTIONS[..], &["expect", "why", "pointer", "ifBound"]].concat(),
    );
    m.string("why");
    let (action, body) = m.oneof(&ACTIONS);
    let at = m.at(action);
    if action != "manage" {
        assert!(
            m.get("expect").is_none(),
            "{at}: only a manage step may expect"
        );
    }
    if action != "press" {
        assert!(
            m.get("pointer").is_none() && m.get("ifBound").is_none(),
            "{at}: only a press step has a pointer of its own and ifBound"
        );
    }
    match action {
        "world" => Step::World(world(body, &at)),
        "manage" => {
            let manage = Fields::new(body, &at, &["id", "hints", "pointer"]);
            Step::Manage {
                id: manage.required("id", window_id),
                hints: manage.required("hints", hints),
                pointer: manage.optional("pointer", point),
                expect: m.optional("expect", manage_reply),
            }
        }
        "press" => match body {
            Value::String(keys) if !keys.trim().is_empty() => Step::Press {
                keys: keys.trim().to_owned(),
                pointer: m.optional("pointer", point),
                if_bound: m.bool("ifBound"),
            },
            other => panic!("{at}: not keys: {other}"),
        },
        "activate" => {
            let activate = Fields::new(body, &at, &["id", "token", "source"]);
            Step::Activate {
                id: activate.required("id", window_id),
                token: activate.required("token", |v, at| ActivationToken {
                    from_focused: Fields::new(v, at, &["fromFocused"]).bool("fromFocused"),
                    from_press: false,
                }),
                source: activate.optional("source", |v, at| enum_value(v, at, ACTIVATION_SOURCES)),
            }
        }
        "activateGroup" => {
            let asked = Fields::new(body, &at, &["output", "group", "cause"]);
            Step::ActivateGroup {
                output: asked.required("output", output_id),
                group: asked.required("group", group_id),
                cause: asked.enumeration("cause", GROUP_SWITCH_CAUSES),
            }
        }
        "event" => Step::Event(event(body, &at)),
        "reconnect" => {
            Fields::new(body, &at, &[]);
            Step::Reconnect
        }
        _ => unreachable!("one of ACTIONS"),
    }
}

// --- The messages of the `.proto`, in its JSON mapping. ---

fn window_id(value: &Value, at: &str) -> PolicyWindowId {
    let m = Fields::new(value, at, &["index", "generation"]);
    PolicyWindowId {
        index: m.u32("index"),
        generation: m.u32("generation"),
    }
}

fn output_id(value: &Value, at: &str) -> PolicyOutputId {
    PolicyOutputId(Fields::new(value, at, &["value"]).u32("value"))
}

fn group_id(value: &Value, at: &str) -> GroupId {
    GroupId(Fields::new(value, at, &["value"]).u32("value"))
}

fn group(value: &Value, at: &str) -> GroupDecl {
    let m = Fields::new(value, at, &["id", "name", "output", "cell"]);
    GroupDecl {
        id: m.required("id", group_id),
        name: m.string("name"),
        output: m.optional("output", head),
        cell: m.optional("cell", |v, at| {
            let cell = Fields::new(v, at, &["column", "row"]);
            GridCell {
                column: cell.u32("column"),
                row: cell.u32("row"),
            }
        }),
    }
}

fn rect(value: &Value, at: &str) -> Rect {
    let m = Fields::new(value, at, &["x", "y", "width", "height"]);
    Rect {
        x: m.f64("x"),
        y: m.f64("y"),
        width: m.f64("width"),
        height: m.f64("height"),
    }
}

fn size(value: &Value, at: &str) -> Size {
    let m = Fields::new(value, at, &["width", "height"]);
    Size {
        width: m.f64("width"),
        height: m.f64("height"),
    }
}

fn point(value: &Value, at: &str) -> Point {
    let m = Fields::new(value, at, &["x", "y"]);
    Point {
        x: m.f64("x"),
        y: m.f64("y"),
    }
}

fn head(value: &Value, at: &str) -> HeadIdentity {
    let m = Fields::new(value, at, &["make", "model", "serial", "connector"]);
    HeadIdentity {
        make: m.string("make"),
        model: m.string("model"),
        serial: m.string("serial"),
        connector: m.string("connector"),
    }
}

fn output(value: &Value, at: &str) -> OutputInfo {
    let m = Fields::new(
        value,
        at,
        &[
            "id",
            "identity",
            "rect",
            "usable",
            "scale",
            "powered",
            "activeGroup",
        ],
    );
    OutputInfo {
        id: m.required("id", output_id),
        identity: m.required("identity", head),
        rect: m.required("rect", rect),
        usable: m.required("usable", rect),
        scale: m.f64("scale"),
        powered: m.bool("powered"),
        active_group: m.optional("activeGroup", group_id),
    }
}

fn window(value: &Value, at: &str) -> WindowInfo {
    let m = Fields::new(
        value,
        at,
        &[
            "id",
            "appId",
            "title",
            "rect",
            "output",
            "state",
            "minimized",
            "hiddenByPolicy",
            "parent",
            "home",
            "tag",
            "group",
        ],
    );
    WindowInfo {
        id: m.required("id", window_id),
        app_id: m.string("appId"),
        title: m.string("title"),
        rect: m.required("rect", rect),
        output: m.optional("output", output_id),
        state: m.enumeration("state", WINDOW_STATES),
        minimized: m.bool("minimized"),
        hidden_by_policy: m.bool("hiddenByPolicy"),
        parent: m.optional("parent", window_id),
        home: m.optional("home", |v, at| {
            let home = Fields::new(v, at, &["head", "rect"]);
            Home {
                head: home.required("head", head),
                rect: home.required("rect", rect),
            }
        }),
        tag: m.string("tag"),
        group: m.optional("group", group_id),
        modal: false,
        toplevel_tag: String::new(),
        toplevel_description: String::new(),
    }
}

fn world(value: &Value, at: &str) -> World {
    let m = Fields::new(
        value,
        at,
        &[
            "serial",
            "outputs",
            "windows",
            "stack",
            "windowFocus",
            "keyboardOwnerKind",
            "pointer",
            "groups",
        ],
    );
    World {
        serial: m.u64("serial"),
        outputs: m.repeated("outputs", output),
        windows: m.repeated("windows", window),
        stack: m.repeated("stack", window_id),
        window_focus: m.optional("windowFocus", window_id),
        keyboard_owner_kind: m.enumeration("keyboardOwnerKind", OWNER_KINDS),
        pointer: m.optional("pointer", point),
        groups: m.repeated("groups", group),
    }
}

fn hints(value: &Value, at: &str) -> ManageHints {
    let m = Fields::new(
        value,
        at,
        &[
            "appId",
            "title",
            "parent",
            "size",
            "minSize",
            "maxSize",
            "requested",
        ],
    );
    ManageHints {
        app_id: m.string("appId"),
        title: m.string("title"),
        parent: m.optional("parent", window_id),
        size: m.optional("size", size),
        min_size: m.optional("minSize", size),
        max_size: m.optional("maxSize", size),
        requested: m.enumeration("requested", WINDOW_STATES),
        modal: false,
        toplevel_tag: String::new(),
        toplevel_description: String::new(),
    }
}

fn manage_reply(value: &Value, at: &str) -> ManageReply {
    let m = Fields::new(
        value,
        at,
        &["x", "y", "size", "state", "focus", "decoration", "group"],
    );
    ManageReply {
        x: m.f64("x"),
        y: m.f64("y"),
        size: m.optional("size", size),
        state: m.enumeration("state", WINDOW_STATES),
        focus: m.bool("focus"),
        decoration: m.enumeration("decoration", DECORATION_MODES),
        open: None,
        group: m.optional("group", group_id),
        tiled: koke_policy::contract::TiledEdges::NONE,
    }
}

fn event(value: &Value, at: &str) -> Event {
    const KINDS: [&str; 10] = [
        "windowMapped",
        "windowUnmapped",
        "windowChanged",
        "geometryTaken",
        "focusChanged",
        "outputsChanged",
        "interactiveStarted",
        "modifiersReleased",
        "session",
        "bindingsRefused",
    ];
    let m = Fields::new(value, at, &KINDS);
    let (kind, body) = m.oneof(&KINDS);
    let at = m.at(kind);
    match kind {
        "windowMapped" => Event::WindowMapped(window(body, &at)),
        "windowUnmapped" => Event::WindowUnmapped(window_id(body, &at)),
        "windowChanged" => {
            let changed = Fields::new(body, &at, &["info", "reason"]);
            Event::WindowChanged {
                info: changed.required("info", window),
                reason: changed.enumeration("reason", CHANGE_REASONS),
                snap_zone: None,
                overview: None,
            }
        }
        "geometryTaken" => {
            let taken = Fields::new(body, &at, &["id", "rect"]);
            Event::GeometryTaken {
                id: taken.required("id", window_id),
                rect: taken.required("rect", rect),
            }
        }
        "focusChanged" => {
            Event::FocusChanged(Fields::new(body, &at, &["id"]).optional("id", window_id))
        }
        "outputsChanged" => {
            Event::OutputsChanged(Fields::new(body, &at, &["outputs"]).repeated("outputs", output))
        }
        "interactiveStarted" => {
            let started = Fields::new(body, &at, &["id", "kind"]);
            Event::InteractiveStarted {
                id: started.required("id", window_id),
                kind: started.required("kind", interactive_kind),
                pointer: None,
            }
        }
        "modifiersReleased" => {
            Fields::new(body, &at, &[]);
            Event::ModifiersReleased
        }
        "session" => Event::Session(enum_value(body, &at, SESSION_EVENTS)),
        "bindingsRefused" => Event::BindingsRefused(
            Fields::new(body, &at, &["bindings"]).repeated("bindings", |v, at| {
                let refused = Fields::new(v, at, &["spec", "reason", "detail"]);
                RefusedBinding {
                    spec: refused.string("spec"),
                    reason: refused.enumeration("reason", BINDING_REFUSALS),
                    detail: refused.string("detail"),
                }
            }),
        ),
        _ => unreachable!("one of KINDS"),
    }
}

fn interactive_kind(value: &Value, at: &str) -> InteractiveKind {
    let m = Fields::new(value, at, &["move", "resize"]);
    let (kind, body) = m.oneof(&["move", "resize"]);
    let at = m.at(kind);
    if kind == "move" {
        Fields::new(body, &at, &[]);
        return InteractiveKind::Move;
    }
    let edges = Fields::new(body, &at, &["top", "bottom", "left", "right"]);
    InteractiveKind::Resize(ResizeEdges {
        top: edges.bool("top"),
        bottom: edges.bool("bottom"),
        left: edges.bool("left"),
        right: edges.bool("right"),
    })
}

const WINDOW_STATES: &[(&str, WindowState)] = &[
    ("WINDOW_STATE_NORMAL", WindowState::Normal),
    ("WINDOW_STATE_MAXIMIZED", WindowState::Maximized),
    ("WINDOW_STATE_FULLSCREEN", WindowState::Fullscreen),
];

const OWNER_KINDS: &[(&str, OwnerKind)] = &[
    ("OWNER_KIND_NONE", OwnerKind::None),
    ("OWNER_KIND_WINDOW", OwnerKind::Window),
    ("OWNER_KIND_POPUP", OwnerKind::Popup),
    ("OWNER_KIND_LAYER", OwnerKind::Layer),
    ("OWNER_KIND_LOCK", OwnerKind::Lock),
];

const CHANGE_REASONS: &[(&str, ChangeReason)] = &[
    ("CHANGE_REASON_CLIENT", ChangeReason::Client),
    ("CHANGE_REASON_POLICY", ChangeReason::Policy),
    ("CHANGE_REASON_INTERACTIVE", ChangeReason::Interactive),
    ("CHANGE_REASON_REHOMED", ChangeReason::Rehomed),
];

const ACTIVATION_SOURCES: &[(&str, ActivationSource)] = &[
    ("ACTIVATION_SOURCE_CLIENT", ActivationSource::Client),
    ("ACTIVATION_SOURCE_OVERVIEW", ActivationSource::Overview),
    ("ACTIVATION_SOURCE_SWITCHER", ActivationSource::Switcher),
];

const GROUP_SWITCH_CAUSES: &[(&str, GroupSwitchCause)] = &[
    ("GROUP_SWITCH_CAUSE_EXPO", GroupSwitchCause::Expo),
    ("GROUP_SWITCH_CAUSE_CUBE", GroupSwitchCause::Cube),
    (
        "GROUP_SWITCH_CAUSE_EXT_WORKSPACE",
        GroupSwitchCause::ExtWorkspace,
    ),
    ("GROUP_SWITCH_CAUSE_BUILTIN", GroupSwitchCause::Builtin),
];

const SESSION_EVENTS: &[(&str, SessionEvent)] = &[
    ("SESSION_EVENT_LOCKED", SessionEvent::Locked),
    ("SESSION_EVENT_UNLOCKED", SessionEvent::Unlocked),
];

const BINDING_REFUSALS: &[(&str, BindingRefusal)] = &[
    ("BINDING_REFUSAL_UNREADABLE", BindingRefusal::Unreadable),
    ("BINDING_REFUSAL_EMERGENCY", BindingRefusal::Emergency),
    ("BINDING_REFUSAL_CONFIGURED", BindingRefusal::Configured),
    ("BINDING_REFUSAL_DUPLICATE", BindingRefusal::Duplicate),
    (
        "BINDING_REFUSAL_INPUT_METHOD_KEY",
        BindingRefusal::InputMethodKey,
    ),
];

const DECORATION_MODES: &[(&str, DecorationMode)] = &[
    ("DECORATION_MODE_CLIENT", DecorationMode::Client),
    ("DECORATION_MODE_SERVER", DecorationMode::Server),
];

/// An enum value by its name; UNSPECIFIED (never sent) is no value.
fn enum_value<T: Copy>(value: &Value, at: &str, values: &[(&str, T)]) -> T {
    let name = value
        .as_str()
        .unwrap_or_else(|| panic!("{at}: an enum value by its name, not {value}"));
    values
        .iter()
        .find(|(known, _)| *known == name)
        .map(|&(_, v)| v)
        .unwrap_or_else(|| panic!("{at}: {name} is none of {values:?}", values = names(values)))
}

fn names<T>(values: &[(&str, T)]) -> Vec<String> {
    values.iter().map(|(name, _)| (*name).to_owned()).collect()
}

fn list<T>(value: &Value, at: &str, read: impl Fn(&Value, &str) -> T) -> Vec<T> {
    let Value::Array(items) = value else {
        panic!("{at}: not a list: {value}");
    };
    items
        .iter()
        .enumerate()
        .map(|(n, item)| read(item, &format!("{at}[{n}]")))
        .collect()
}

/// A JSON object read as a message of the `.proto`: the fields it may have, each read once by
/// its kind; `null` counts as absent.
struct Fields<'a> {
    map: &'a Map<String, Value>,
    at: String,
}

impl<'a> Fields<'a> {
    fn new(value: &'a Value, at: &str, known: &[&str]) -> Self {
        let Value::Object(map) = value else {
            panic!("{at}: not an object: {value}");
        };
        if let Some(unknown) = map.keys().find(|key| !known.contains(&key.as_str())) {
            panic!("{at}: no field {unknown:?} (it has {known:?})");
        }
        Self {
            map,
            at: at.to_owned(),
        }
    }

    fn at(&self, field: &str) -> String {
        format!("{}.{field}", self.at)
    }

    fn get(&self, field: &str) -> Option<&'a Value> {
        self.map.get(field).filter(|v| !v.is_null())
    }

    /// The one of `among` that is there.
    fn oneof(&self, among: &[&'static str]) -> (&'static str, &'a Value) {
        let present: Vec<(&'static str, &'a Value)> = among
            .iter()
            .filter_map(|&name| self.get(name).map(|v| (name, v)))
            .collect();
        match present.as_slice() {
            [one] => *one,
            _ => panic!("{}: needs exactly one of {among:?}", self.at),
        }
    }

    fn required<T>(&self, field: &str, read: impl Fn(&Value, &str) -> T) -> T {
        let value = self
            .get(field)
            .unwrap_or_else(|| panic!("{}: {field} is required", self.at));
        read(value, &self.at(field))
    }

    fn optional<T>(&self, field: &str, read: impl Fn(&Value, &str) -> T) -> Option<T> {
        self.get(field).map(|value| read(value, &self.at(field)))
    }

    fn repeated<T>(&self, field: &str, read: impl Fn(&Value, &str) -> T) -> Vec<T> {
        self.get(field)
            .map_or_else(Vec::new, |value| list(value, &self.at(field), read))
    }

    fn enumeration<T: Copy>(&self, field: &str, values: &[(&str, T)]) -> T {
        self.required(field, |value, at| enum_value(value, at, values))
    }

    fn f64(&self, field: &str) -> f64 {
        match self.get(field) {
            None => 0.0,
            Some(Value::Number(n)) => n.as_f64().expect("a JSON number is an f64"),
            Some(other) => panic!("{}: not a number: {other}", self.at(field)),
        }
    }

    /// An integer: a JSON number, or the decimal string the mapping writes 64-bit ones as.
    fn u64(&self, field: &str) -> u64 {
        match self.get(field) {
            None => Some(0),
            Some(Value::Number(n)) => n.as_u64(),
            Some(Value::String(s)) => s.parse().ok(),
            Some(_) => None,
        }
        .unwrap_or_else(|| panic!("{}: not an unsigned integer", self.at(field)))
    }

    fn u32(&self, field: &str) -> u32 {
        u32::try_from(self.u64(field))
            .unwrap_or_else(|_| panic!("{}: over 32 bits", self.at(field)))
    }

    fn bool(&self, field: &str) -> bool {
        match self.get(field) {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(other) => panic!("{}: not a bool: {other}", self.at(field)),
        }
    }

    fn string(&self, field: &str) -> String {
        match self.get(field) {
            None => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(other) => panic!("{}: not a string: {other}", self.at(field)),
        }
    }
}
