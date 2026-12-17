<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ポリシー契約 v2・Tier 4

C# ポリシーで定義するエフェクトとシェーダの仕様。2026-11-16 に凍結した。[ADR-032](../adr/0032-csharp-effects-and-shaders.md) に設計の背景がある。

バージョンの交渉は [ADR-022](../adr/0022-policy-contract-v2.md)、フィールドの定義は [policy.proto](../../proto/kokewm/policy/v1/policy.proto) を参照。

## 0. 概要

Tier 4 は Tier 2〜3 と同じ接続で交渉できる。`Welcome.declaration_limits` で受け付ける宣言の上限を通知し、ホストは宣言を 1 MiB 以内の `Commands` にまとめる。シェーダのバイナリは `FromPolicy` で先に送る。

## 1. Tier 4 の追加フィールドとメッセージ

### 1.1 既存メッセージの拡張

| フィールド | 番号 | 型 |
| --- | --- | --- |
| `Command.declare_effect` | 20 | `DeclareEffect` |
| `Command.declare_simulation` | 21 | `DeclareSimulation` |
| `Command.set_simulation_rules` | 22 | `SetSimulationRules` |
| `Command.declare_overview` | 23 | `DeclareOverview` |
| `Command.overview` | 24 | `OverviewCommand` |
| `FromPolicy.declare_shader` | 7 | `DeclareShader` |
| `Event.shader_rejected` | 14 | `ShaderRejected` |
| `Event.overview_custom` | 15 | `OverviewCustom` |
| `Welcome.declaration_limits` | 3 | `DeclarationLimits` |
| `AnimationSpec.user_effect` | 7 | `EffectId` |
| `Activate.mode` | 4 | `OverviewModeId` |
| `ActivateGroupRequest.mode` | 4 | `OverviewModeId` |
| `UiFill.shader_fill` | 4 | `UiShaderFill` |
| `RefusedDeclaration.declared_id` | 7 | uint32 |
| `RefusedDeclaration.shader` | 8 | bytes(32) |

### 1.2 中間表現とエフェクト

ホストは開始時の状態、変化するプロパティ、入力に応じた式を宣言する。kokeWM は式の型、参照先、計算量を検証してから実行する。エフェクトを削除するときは ID だけを指定する。

```proto
// Identifies an effect the policy declared; the policy numbers them. Version 4.
message EffectId { uint32 value = 1; }

// A program of kokeWM's intermediate form (KIR1; m7-plan 4.3): straight-line SSA code
// with no branch back and no call. kokeWM checks it again (types, operands before use,
// slots, the weighted cost) and evaluates it itself. Version 4.
message IrProgram {
  // KIR1: header, constant table (i64 bits), instructions (8 bytes each). At most 64 KiB.
  bytes code = 1;
  // What the program's inputs are, in order: at most 64. An unknown one refuses it.
  repeated IrSymbol inputs = 2;
}

// One input of a program. Version 4.
message IrSymbol {
  oneof kind {
    // A value kokeWM resolves once, when the effect starts.
    EffectSymbol start = 1;
    // A value kokeWM gives every frame.
    FrameSymbol frame = 2;
    // A driven value of the effect, by its place in `EffectCase.values`.
    uint32 driven = 3;
    // A config.toml value by its path ("animations.open.duration_ms"); kokeWM refuses a
    // path it does not know (m7-plan 12.9).
    string config = 4;
    // A start output of the same case, by its place.
    uint32 start_output = 5;
    // A simulation entry's input (1.3).
    SimulationSymbol simulation = 6;
    // An overview mode's frame input (1.4).
    OverviewSymbol overview = 7;
    // An overview mode's driven value (1.4): its mode values by place, then the item's.
    uint32 overview_value = 8;
  }
}

// The symbols an effect reads when it starts (m7-plan 4.4). Version 4.
enum EffectSymbol {
  EFFECT_SYMBOL_UNSPECIFIED = 0;
  // The window's rest rectangle, global logical px: its edges.
  EFFECT_SYMBOL_REST_LEFT = 1;
  EFFECT_SYMBOL_REST_TOP = 2;
  EFFECT_SYMBOL_REST_RIGHT = 3;
  EFFECT_SYMBOL_REST_BOTTOM = 4;
  // The output's logical rectangle: its edges.
  EFFECT_SYMBOL_OUTPUT_LEFT = 5;
  EFFECT_SYMBOL_OUTPUT_TOP = 6;
  EFFECT_SYMBOL_OUTPUT_RIGHT = 7;
  EFFECT_SYMBOL_OUTPUT_BOTTOM = 8;
  // The launch origin (m7-plan 4.4) and the pointer's velocity at the press, px and px/s.
  EFFECT_SYMBOL_ORIGIN_X = 9;
  EFFECT_SYMBOL_ORIGIN_Y = 10;
  EFFECT_SYMBOL_ORIGIN_VELOCITY_X = 11;
  EFFECT_SYMBOL_ORIGIN_VELOCITY_Y = 12;
  EFFECT_SYMBOL_POINTER_X = 13;
  EFFECT_SYMBOL_POINTER_Y = 14;
  // Where a minimize goes (and where a squeeze ends; the frame output is its progress only):
  // the rule's SqueezimizeParams.target, else the set_rectangle hint, else the output's
  // bottom middle.
  EFFECT_SYMBOL_TARGET_LEFT = 15;
  EFFECT_SYMBOL_TARGET_TOP = 16;
  EFFECT_SYMBOL_TARGET_RIGHT = 17;
  EFFECT_SYMBOL_TARGET_BOTTOM = 18;
  // A group switch: cells times (the output's size plus the gap), logical px.
  EFFECT_SYMBOL_SWITCH_DX = 19;
  EFFECT_SYMBOL_SWITCH_DY = 20;
  // The output's scale.
  EFFECT_SYMBOL_SCALE = 21;
  // The start context (m7-plan 4.4): 1 when the effect runs toward shown (OPEN, RESTORE, a
  // state's new look), 0 toward hidden (CLOSE, MINIMIZE). The running kind is the one of
  // `kinds` the trigger matched.
  EFFECT_SYMBOL_SHOWING = 22;
  // Seconds: the trigger's resolved duration (the rule's AnimationSpec, then config.toml,
  // then the declaration's own).
  EFFECT_SYMBOL_DURATION = 23;
  // Zoom's from_scale (the rule's ZoomParams, then config.toml).
  EFFECT_SYMBOL_ZOOM_FROM = 24;
  // Slide's gap between outputs, logical px (the rule's SlideParams, then config.toml).
  EFFECT_SYMBOL_SLIDE_GAP = 25;
  // The rest rectangle before a state change (the crossfade's old one): its edges. Absent
  // (no state change): the rest rectangle's.
  EFFECT_SYMBOL_OLD_LEFT = 26;
  EFFECT_SYMBOL_OLD_TOP = 27;
  EFFECT_SYMBOL_OLD_RIGHT = 28;
  EFFECT_SYMBOL_OLD_BOTTOM = 29;
}

// The symbols an effect reads every frame. Version 4.
enum FrameSymbol {
  FRAME_SYMBOL_UNSPECIFIED = 0;
  // Seconds since the effect started (sim clock).
  FRAME_SYMBOL_TIME = 1;
  // The interaction's reading (UiBinding's components) while the window moves or resizes:
  // the mapped reading of the bound channel (EffectBinding), held or returning.
  FRAME_SYMBOL_DRAG_X = 2;
  FRAME_SYMBOL_DRAG_Y = 3;
  FRAME_SYMBOL_DRAG_VELOCITY_X = 4;
  FRAME_SYMBOL_DRAG_VELOCITY_Y = 5;
}

// What triggers an effect (ADR-032 decision 4's Kinds). Version 4.
enum EffectKind {
  EFFECT_KIND_UNSPECIFIED = 0;
  EFFECT_KIND_OPEN = 1;
  EFFECT_KIND_CLOSE = 2;
  EFFECT_KIND_MINIMIZE = 3;
  // Back from minimized.
  EFFECT_KIND_RESTORE = 4;
  // Maximize, fullscreen, tiled and back; with the old content's crossfade.
  EFFECT_KIND_STATE = 5;
  EFFECT_KIND_GROUP_SWITCH = 6;
  // While the window is moved or resized (a continuing effect; SetSimulationRules picks it).
  EFFECT_KIND_MOVE = 7;
}

// A discrete fact an effect may branch on (M6's atoms; m7-plan 4.2). Version 4.
enum EffectAtom {
  EFFECT_ATOM_UNSPECIFIED = 0;
  // A minimize target hint is there.
  EFFECT_ATOM_HAS_TARGET = 1;
  EFFECT_ATOM_MAXIMIZED = 2;
  EFFECT_ATOM_FULLSCREEN = 3;
  // The window has a parent (a dialog).
  EFFECT_ATOM_DIALOG = 4;
}

// A field of the window's look the frame program gives (VisualState; m7-plan 4.4). Version 4.
enum EffectOutput {
  EFFECT_OUTPUT_UNSPECIFIED = 0;
  // The drawn rectangle's edges, global logical px (koke-geom's rect is edge-authoritative).
  EFFECT_OUTPUT_DRAWN_LEFT = 1;
  EFFECT_OUTPUT_DRAWN_TOP = 2;
  EFFECT_OUTPUT_DRAWN_RIGHT = 3;
  EFFECT_OUTPUT_DRAWN_BOTTOM = 4;
  EFFECT_OUTPUT_ALPHA = 5;
  // Radians, added to the window's own rotation.
  EFFECT_OUTPUT_ROTATION = 6;
  // The squeeze mesh toward the target (EFFECT_SYMBOL_TARGET_*): 0 none, 1 all the way.
  EFFECT_OUTPUT_SQUEEZE = 7;
  // The crossfade from the old content: 0 old, 1 new.
  EFFECT_OUTPUT_CROSSFADE = 8;
  // A shader's animated values, by place, after EffectShader.params: the two together at
  // most 16 (WINDOW_PLANE) or 4 (WINDOW_MESH); more is INVALID (J-5563).
  EFFECT_OUTPUT_SHADER_PARAM = 9;
}

// One driven value: kokeWM animates it from its start to its end (spring, timed or
// segments, keeping value and velocity when a running effect is retargeted). Version 4.
message EffectValue {
  // What it is, so that an interruption carries it: a later effect takes over the value and
  // its velocity only on the same channel with the same precision; others start fresh.
  // Distinct within a case.
  EffectChannel channel = 7;
  // Places of the case's start outputs: from, to, and the starting velocity per second.
  uint32 from = 1;
  uint32 to = 2;
  // Absent: 0. Whether an interruption carries (koke-ui's Transition) does not depend on it.
  optional uint32 velocity = 3;
  // How it moves: exactly one.
  oneof motion {
    // Version 3's type (spring, timed, none). For timed, effect and params are unread.
    UiAnimation animation = 4;
    // A config.toml animation ("animations.open"): its duration and curve.
    string animation_from_config = 5;
    // The trigger's resolved duration and curve (the rule's AnimationSpec, then config.toml);
    // this when neither gives one.
    UiAnimation animation_from_trigger = 8;
    // Segments in order (ADR-032 decision 4's Delay and Then).
    EffectSegments segments = 9;
  }
  // How it lands: PX, FRACTION, DEGREES or SCALE (koke-ui's Precision steps); also the
  // channel's unit.
  EffectPrecision precision = 6;
}

// A driven value's channel (m7-plan 4.4). Version 4.
message EffectChannel {
  oneof kind {
    // One of the window's look channels (the default package's effects use these).
    EffectLook look = 1;
    // The user's key, 1.. (with EffectValue.precision as its unit).
    uint32 user = 2;
  }
}

enum EffectLook {
  EFFECT_LOOK_UNSPECIFIED = 0;
  EFFECT_LOOK_SCALE = 1;
  EFFECT_LOOK_ALPHA = 2;
  EFFECT_LOOK_SQUEEZE = 3;
  EFFECT_LOOK_ZAP = 4;
}

// Version 3's UiSegment's shape and caps, with a start output as each one's target.
message EffectSegments {
  // 1..=32. Each waits `delay_ms` after the one before ends and moves to its own target; an
  // interruption retargets to the last one's.
  repeated EffectSegment segments = 1;
}

message EffectSegment {
  // At most 5000.
  uint32 delay_ms = 1;
  // At most 5000; 0: a jump.
  uint32 duration_ms = 2;
  // A start output's place.
  uint32 to = 3;
  // Absent: linear.
  Curve curve = 4;
}

// A continuing effect's binding: the channel the interaction drives while it is held. Version 4.
message EffectBinding {
  EffectChannel channel = 1;
  // WINDOW_DRAG or WINDOW_RESIZE.
  UiInteraction source = 2;
  UiInputComponent component = 3;
  // At most 4, in order.
  repeated UiStage stages = 4;
}

enum EffectPrecision {
  EFFECT_PRECISION_UNSPECIFIED = 0;
  EFFECT_PRECISION_PX = 1;
  EFFECT_PRECISION_FRACTION = 2;
  EFFECT_PRECISION_DEGREES = 3;
  EFFECT_PRECISION_SCALE = 4;
}

// One combination of the effect's atoms (bit i: atoms[i] holds). Version 4.
message EffectCase {
  uint32 mask = 1;
  // Reads start symbols and config values only; its outputs are named by EffectValue.
  IrProgram start = 2;
  // At most 16.
  repeated EffectValue values = 3;
  // Reads driven values, frame symbols, start outputs and config values.
  IrProgram frame = 4;
  // What each frame output is, in order: each at most once (SHADER_PARAM in order).
  repeated EffectOutput outputs = 5;
}

// What an effect draws from (ADR-032 decision 4's Inputs). Version 4.
enum EffectInput {
  EFFECT_INPUT_UNSPECIFIED = 0;
  // The live window (and its decoration as one layer while a mesh bends it).
  EFFECT_INPUT_WINDOW = 1;
  // The last picture (close).
  EFFECT_INPUT_SNAPSHOT = 2;
  // The old content and the new (state changes).
  EFFECT_INPUT_OLD_AND_NEW = 3;
}

// A shader an effect draws with (wave G). Version 4.
message EffectShader {
  // A DeclareShader's key.
  bytes key = 1;
  // The user values that do not move, in order, first in the push block's p[] (p0 on a
  // mesh); the case's SHADER_PARAM outputs follow them. Together at most 16 floats (plane),
  // 4 (mesh).
  repeated float params = 2;
  // binding 1: the old content (OLD_AND_NEW) or the background copy. Absent: none.
  optional EffectSecond second = 3;
}

enum EffectSecond {
  EFFECT_SECOND_UNSPECIFIED = 0;
  EFFECT_SECOND_OLD = 1;
  EFFECT_SECOND_BACKDROP = 2;
}

message EffectBody {
  // At least one; at most 8.
  repeated EffectKind kinds = 1;
  // At most 8; 2^n cases.
  repeated EffectAtom atoms = 2;
  // Exactly 2^atoms cases with distinct masks below 2^atoms.
  repeated EffectCase cases = 3;
  EffectInput input = 4;
  // How far the drawn rectangle may go past the hull of the rectangles kokeWM holds for the
  // effect (the rest one, the launch origin, the minimize target, the slide wall's base
  // transform, the old rectangle), logical px 0..=512. kokeWM clamps to that and derives
  // damage and bounds from it. Absent: 0.
  float reach = 5;
  // Used when kokeWM cannot run this one as a change starts: over its CPU budget, past the
  // concurrent user effects, or its shader cannot draw then (not ready, no pipeline built in
  // this generation, refused, quarantined, sent back by the user watch, or not admitted to
  // its trial; after a hot reload, the shader the effect named before draws while it can).
  // kokeWM chooses once, at the start; a fallback that cannot run either is at once. A frame
  // over the shared shader budget, a quarantine or a send-back while it runs draws this same
  // effect without its shader. Absent: at once.
  EffectId fallback = 6;
  // Absent: no shader (a built-in path).
  EffectShader shader = 7;
  // The bindings of a continuing effect (MOVE), each to one of a case's channels (at most 4,
  // distinct channels). kokeWM runs held -> returning -> done per channel; the effect does
  // not end while one is held (m7-plan 4.4).
  repeated EffectBinding bindings = 8;
}

// One effect, whole (a declaration; another of the same id replaces it). No body: the id is
// forgotten, and rules that name it take their `effect`. Version 4.
message DeclareEffect {
  EffectId id = 1;
  EffectBody body = 2;
  // The default package's (m7-plan 4.8: its copy's default stage).
  bool default_package = 3;
  // The default package's effect for a version 2 built-in: version 3 hosts' rules that name
  // that Effect use it (m7-stage4-freeze 2), and their AnimationSpec's duration, curve and
  // params go into its start context (DURATION, animation_from_trigger, ZOOM_FROM,
  // SLIDE_GAP, TARGET_*), not dropped. Absent: none. Only with default_package.
  optional Effect stands_for = 4;
}
```

### 1.3 物理シミュレーション

制御点の位置と速度を固定長の状態として保持する。イベント時の処理と 240 Hz で実行する更新処理には別の上限がある。`SetSimulationRules` でウィンドウに適用するシミュレーションを選ぶ。

```proto
message SimulationId { uint32 value = 1; }

// Where the mesh is in a simulation's state: 16 control points of a bicubic Bézier patch,
// row by row (koke-render's mesh), each as an f64 slot for x and y, and their velocities'
// slots (kokeWM's rest rule reads them). Version 4.
message SimulationMesh {
  // 32 slots each: x0, y0, x1, y1, ...
  repeated uint32 position = 1;
  repeated uint32 velocity = 2;
  // Logical px/s per unit of a velocity slot (Compiz's model: px per 15 ms step, 1/0.015).
  // kokeWM converts its rest threshold with it; the state stays in the model's units.
  // Absent: 1. Finite and above 0.
  double velocity_unit = 3;
}

// The inputs a simulation's entries read (ADR-032 decision 14). Version 4.
enum SimulationSymbol {
  SIMULATION_SYMBOL_UNSPECIFIED = 0;
  SIMULATION_SYMBOL_REST_LEFT = 1;
  SIMULATION_SYMBOL_REST_TOP = 2;
  SIMULATION_SYMBOL_REST_RIGHT = 3;
  SIMULATION_SYMBOL_REST_BOTTOM = 4;
  // The grab point and the pointer, global logical px; its velocity, px/s.
  SIMULATION_SYMBOL_ANCHOR_X = 5;
  SIMULATION_SYMBOL_ANCHOR_Y = 6;
  SIMULATION_SYMBOL_POINTER_X = 7;
  SIMULATION_SYMBOL_POINTER_Y = 8;
  SIMULATION_SYMBOL_POINTER_VELOCITY_X = 9;
  SIMULATION_SYMBOL_POINTER_VELOCITY_Y = 10;
  // 1/240 s.
  SIMULATION_SYMBOL_DT = 11;
  SIMULATION_SYMBOL_SCALE = 12;
}

message SimulationBody {
  // State: f64 and i32 slots, at most 1024 in all.
  uint32 f64_slots = 1;
  uint32 i32_slots = 2;
  SimulationMesh mesh = 3;
  // Entries (each reads IrSymbol's simulation and config inputs only; m7-plan 4.5's table).
  // init, step, grab and release are required. drag, resize and scale may be left out:
  // kokeWM then only updates their inputs (the rest rectangle, the anchor, the scale).
  // A forced rest after a jump of the simulation clock, or a catch-up past kokeWM's step cap
  // or CPU budget, runs jump on the state as it is, with the inputs now (the rest rectangle
  // may be unchanged); kokeWM writes nothing of the state, and a window held stays grabbed
  // (grab is not run again). jump may be left out: kokeWM then resets the state through init
  // on the rest rectangle and runs grab again for a window held. Every other forced rest
  // (settle_ms, a value not finite) resets the state through init.
  IrProgram init = 4;
  IrProgram step = 5;
  IrProgram grab = 6;
  IrProgram drag = 7;
  IrProgram release = 8;
  IrProgram resize = 9;
  IrProgram scale = 10;
  IrProgram jump = 11;
  // How far control points may leave the rest rectangle, logical px 0..=2048.
  float reach = 12;
  // Most sim time from release to rest, ms; at most (and absent:) 3000.
  optional uint32 settle_ms = 13;
}

// One simulation, whole. No body: forgotten (windows that use it stop wobbling at rest).
// Version 4.
message DeclareSimulation {
  SimulationId id = 1;
  SimulationBody body = 2;
  bool default_package = 3;
}

// What a window does while it is moved or resized: the first rule that matches. None: no
// wobble. A declaration (ResetDeclarations: none). Version 4.
message SimulationRule {
  // Absent: every window.
  WindowMatch match = 1;
  oneof kind {
    SimulationId simulation = 2;
    // A continuing effect (EffectKind MOVE).
    EffectId effect = 3;
    // Nothing (a rule that keeps later rules from matching).
    Empty none = 4;
  }
  // A config.toml bool by its path ("effects.wobbly.enabled"): while it reads false, the
  // rule is skipped (later rules may match). A path kokeWM does not know, or not a bool,
  // refuses the rules. Absent: always on (J-5555).
  string enabled_by_config = 5;
}

message SetSimulationRules {
  repeated SimulationRule rules = 1;
}
```

### 1.4 オーバービュー

シーンの配置と入力に対応する操作を宣言する。kokeWM がヒットテストと選択状態を管理し、`custom` の操作を `OverviewCustom` でホストに通知する。ウィンドウを別のワークスペースへ送る操作は [Tier 5](m8-stage5-freeze.md) から使える。

```proto
message OverviewModeId { uint32 value = 1; }

// Where a mode's nodes come from (m7-plan 4.6). Version 4.
enum OverviewSource {
  OVERVIEW_SOURCE_UNSPECIFIED = 0;
  // The policy's grid of groups (DeclareGroups' cells); a change of the grid ends the mode.
  OVERVIEW_SOURCE_GROUP_GRID = 1;
  // The output's row of groups, from the one shown when it opened.
  OVERVIEW_SOURCE_GROUP_ROW = 2;
  // The output's windows, minimized and hidden ones too.
  OVERVIEW_SOURCE_OUTPUT_WINDOWS = 3;
  // The output's shown windows.
  OVERVIEW_SOURCE_SHOWN_OUTPUT_WINDOWS = 4;
}

// When a choice closes the mode. Version 4.
enum OverviewClosing {
  OVERVIEW_CLOSING_UNSPECIFIED = 0;
  OVERVIEW_CLOSING_AT_ONCE = 1;
  // After its closing motion; a refusal moves back from where it is.
  OVERVIEW_CLOSING_AFTER_MOTION = 2;
  // After its closing motion and the policy's answer; a choice of what already shows asks
  // nothing.
  OVERVIEW_CLOSING_AFTER_MOTION_AND_ANSWER = 3;
}

// What a node shows. Version 4.
enum OverviewView {
  OVERVIEW_VIEW_UNSPECIFIED = 0;
  // A group composited at the output's size (a miniature or a face).
  OVERVIEW_VIEW_GROUP = 1;
  // One window's miniature.
  OVERVIEW_VIEW_WINDOW = 2;
  // The live windows where they are, with an alpha each (the fast switcher).
  OVERVIEW_VIEW_WINDOWS_IN_PLACE = 3;
}

// A node of the scene: a template kokeWM repeats once per item of the source when
// `for_each`. Version 4.
message OverviewNode {
  OverviewView view = 1;
  bool for_each = 2;
  // The frame program's outputs that hold this node's transform: 9 (a 3x3 homography to
  // the output, row by row) from this place.
  uint32 transform = 3;
  // Outputs for its tint (a brightness, then an alpha): the cube's facing light too is the
  // program's (kokeWM adds none). Absent: 1 and 1.
  optional uint32 tint = 4;
  // GROUP: the output's bottom and background layer-shell panels under its windows.
  bool panels = 5;
  // 6 is reserved: text and boxes over a node (a UI node) are not in version 4 (m7-plan 1.3,
  // 11; J-5557). A later version may add them with their caps after expansion, the item's
  // context, the layout on the worker, and hits and UiEvents.
  reserved 6;
  // The output that holds its depth: eye-space z, larger is farther. kokeWM draws far to near
  // (ties in declaration order; a painter's algorithm, faces that cross are not handled, no
  // depth buffer) and hit-tests near to far from the same frame. A depth not finite: the
  // node is not drawn that frame. Absent: 0.
  optional uint32 depth = 7;
}

// A value an open mode drives (expo's zoom and focus, a cell's light; m7-plan 4.6). kokeWM
// keeps its value and velocity and retargets it when the target changes. Version 4.
message OverviewValue {
  // Reads OverviewSymbol and config inputs; one output, the target.
  IrProgram target = 1;
  UiAnimation animation = 2;
  EffectPrecision precision = 3;
}

// What an input does (ADR-032 decision 15). Version 4.
message OverviewAction {
  oneof kind {
    // Show the chosen group (ActivateGroupRequest with the mode's group cause).
    Empty show_group = 1;
    // Show the chosen window (Activate with the mode's window source).
    Empty show_window = 2;
    // Move the choice: by a step (-1, +1), to a number (1..), or in a direction.
    int32 step = 3;
    uint32 number = 4;
    SnapEdge direction = 5;
    // Close without choosing.
    Empty close = 6;
    // Ask the policy (Event.overview_custom); the scene stays as it is meanwhile.
    uint32 custom = 7;
    // A click on a GROUP view: kokeWM maps the point back to the output (the last drawn
    // frame's homography) and shows the topmost shown window of that group on that output
    // that holds it (show_window), else the item's group (show_group). Today's expo click.
    // On another view: as show_group or show_window by the view (J-5556).
    Empty show_under_pointer = 8;
  }
}

// A key, a click or a release the mode takes while it is open. Version 4.
message OverviewInput {
  oneof on {
    // A key in BindingDecl.spec's form ("Return", "Shift+Tab").
    string key = 1;
    // A click on a node: the node's place.
    uint32 click = 2;
    // The release of the opening binding's held modifiers (but Shift).
    Empty release = 3;
  }
  OverviewAction action = 4;
}

// A value the pointer drags while a button is held, and where it snaps. Version 4.
message OverviewDrag {
  // The frame program's inputs it drives (OverviewSymbol DRAG_X and DRAG_Y read it), per
  // logical px of the pointer: the first axis's, and the second's (absent: as the first's).
  // A config number path over each when given (the cube's speed_spin_horiz and
  // speed_spin_vert; J-5555).
  float scale_x = 1;
  optional float scale_y = 7;
  string scale_x_from_config = 8;
  string scale_y_from_config = 9;
  // Clamps of the second axis (the cube's tilt), radians. Absent: none.
  optional float min_y = 2;
  optional float max_y = 3;
  // How the first axis snaps on release: exactly one of the two, or neither (no snap).
  oneof snap_to {
    // To multiples of this.
    float snap = 4;
    // To pages that depend on the item count (J-5556).
    OverviewPaging pages = 11;
  }
  // The snap's motion (timed or spring; m7-plan 12.10); a config animation path over it when
  // given (the cube's "effects.cube.opening"). The motion is read only with a snap (snap or
  // pages), which needs it, the path given or not; a path given is checked with or without
  // a snap.
  UiAnimation snap_animation = 5;
  string snap_animation_from_config = 10;
  OverviewAction on_release = 6;
}

// Paging (the cube's turn to a face): a page is `period / COUNT` wide (COUNT: the source's
// items when the mode opened). On release kokeWM moves the first axis's value x to the
// nearest page k = round(x / width), at k * width, and sets CHOICE to item
// (reversed ? -k : k) mod COUNT before on_release (today's prism.nearest(spin) and
// (shown + face) mod n: GROUP_ROW's items count from the group shown at the open). Version 4.
message OverviewPaging {
  // Finite and above 0 (the cube: 2π).
  double period = 1;
  bool reversed = 2;
}

// A wheel notch steps a value (m7-plan 12.11; overview modes only). A notch is v120 / 120
// when the axis frame carries v120, else its value / 15 logical px (today's cube); a part
// of a notch steps a part (J-5556). Version 4.
message OverviewWheel {
  // Per notch; a config path over it when given.
  float step = 1;
  string step_from_config = 2;
  float min = 3;
  float max = 4;
}

// How a mode opens. Version 4.
message OverviewEntry {
  oneof kind {
    // Keys in BindingDecl.spec's form ("Super+E"); with BindingDecl's flags.
    string key = 1;
    // Modifiers and a button held, then a drag (the cube's Alt+Ctrl+BTN_LEFT).
    OverviewPointerEntry pointer = 2;
  }
  // Absent: no flags.
  BindingFlags flags = 4;
  // config.toml's [bindings] action that names this mode ("expo", "switcher",
  // "fast-switcher"): the configured keys open it. Absent: none.
  string config_action = 3;
}

message OverviewPointerEntry {
  // Modifiers in BindingDecl.spec's form ("Alt+Ctrl"); held exactly (no Super, no Shift).
  string modifiers = 1;
  // BTN_LEFT, BTN_RIGHT or BTN_MIDDLE.
  uint32 button = 2;
}

message OverviewBody {
  OverviewEntry entry = 1;
  OverviewSource source = 2;
  OverviewClosing closing = 3;
  // While the opening binding's modifiers (but Shift) stay held, the mode's keys are read
  // without them; their release is its OverviewInput release, if it declares one (the
  // switcher chooses with it). A mode that declares none does not take the opening
  // binding's key as one of its own keys: the opening press only opens it.
  bool holds_modifiers = 4;
  // While it is open on an output, that output's group switch does not slide.
  bool shows_group_switch = 5;
  // 6: ends_on_output_change (a draft): whether an output change ends the mode is kokeWM's,
  // from the accepted scene (a mode whose views are all WINDOWS_IN_PLACE goes on; others
  // end. CX2-9).
  reserved 6;
  // What it asks the policy with (existing values only; J-5392).
  GroupSwitchCause group_cause = 7;
  ActivationSource window_source = 8;
  // RGBA8 behind the nodes; a config color path over it when given (18).
  fixed32 background = 9;
  // At most 64 templates; at most 64 items for each `for_each`.
  repeated OverviewNode nodes = 10;
  // Reads OverviewSymbol and config inputs; outputs the nodes' transforms and tints.
  IrProgram frame = 11;
  repeated OverviewInput inputs = 12;
  OverviewDrag drag = 13;
  OverviewWheel wheel = 14;
  // Opening and closing motions (the frame program reads OverviewSymbol OPEN).
  UiAnimation open_animation = 15;
  // At most 8: the mode's own driven values.
  repeated OverviewValue mode_values = 16;
  // At most 4: each item's driven values (per item of a `for_each`, kept by the item's
  // stable id: PolicyWindowId or GroupId).
  repeated OverviewValue item_values = 17;
  // Config paths over `background` (a color: "effects.cube.background") and over
  // `open_animation` (an animation: "effects.cube.opening"). Absent: the constants (J-5555).
  string background_from_config = 18;
  string open_animation_from_config = 19;
  // Hovering a `for_each` node (the last drawn frame's hits, near to far) sets CHOICE to its
  // item; nothing under the pointer keeps CHOICE. Today's expo (J-5556).
  bool pointer_chooses = 20;
}

// The values a mode's frame program reads. Version 4.
enum OverviewSymbol {
  OVERVIEW_SYMBOL_UNSPECIFIED = 0;
  // 0 closed .. 1 open.
  OVERVIEW_SYMBOL_OPEN = 1;
  // The item's index and the count (for_each).
  OVERVIEW_SYMBOL_INDEX = 2;
  OVERVIEW_SYMBOL_COUNT = 3;
  // The chosen item's index, and its motion's value (a scroll).
  OVERVIEW_SYMBOL_CHOICE = 4;
  OVERVIEW_SYMBOL_CHOICE_MOTION = 5;
  OVERVIEW_SYMBOL_DRAG_X = 6;
  OVERVIEW_SYMBOL_DRAG_Y = 7;
  OVERVIEW_SYMBOL_WHEEL = 8;
  // The output's physical size, the item's logical rectangle edges, the grid's rows and
  // columns.
  OVERVIEW_SYMBOL_OUTPUT_WIDTH = 9;
  OVERVIEW_SYMBOL_OUTPUT_HEIGHT = 10;
  OVERVIEW_SYMBOL_ITEM_LEFT = 11;
  OVERVIEW_SYMBOL_ITEM_TOP = 12;
  OVERVIEW_SYMBOL_ITEM_RIGHT = 13;
  OVERVIEW_SYMBOL_ITEM_BOTTOM = 14;
  OVERVIEW_SYMBOL_ROWS = 15;
  OVERVIEW_SYMBOL_COLUMNS = 16;
}

// One overview mode, whole. No body: forgotten (an open one closes first). Version 4.
message DeclareOverview {
  OverviewModeId id = 1;
  OverviewBody body = 2;
  bool default_package = 3;
  // The host's revision of this declaration, not 0 with a body (OverviewCustom.revision
  // carries it back). 4 is not used.
  uint32 revision = 5;
}

// The policy closes or moves an open mode after a Custom action: the answer to one
// OverviewCustom. kokeWM applies it once, when the connection, instance and request match
// one it has not answered yet; it drops the others. Version 4.
message OverviewCommand {
  OverviewModeId mode = 1;
  oneof kind {
    Empty close = 2;
    // Choose what the Custom action was on (its window or group); no index.
    Empty choose = 3;
  }
  // The OverviewCustom's.
  uint32 instance = 4;
  uint32 request = 5;
}

// A Custom action of an open mode (kokeWM -> host). Version 4.
message OverviewCustom {
  OverviewModeId mode = 1;
  uint32 action = 2;
  // What is chosen: one of the two, or neither.
  PolicyWindowId window = 3;
  GroupId group = 4;
  PolicyOutputId output = 5;
  // The mode's declaration it was on (ADR-031's revision model).
  uint32 revision = 6;
  // kokeWM's, new each time a mode opens (not 0).
  uint32 instance = 7;
  // kokeWM's, new for each Custom action within an instance (not 0). It lapses when the mode
  // ends, the connection changes or its answer deadline passes.
  uint32 request = 8;
}
```

### 1.5 シェーダ

`DeclareShader` のキーはバイナリの SHA-256 と照合する。サイズ、ABI、種類、キーなど宣言の形式に問題があれば `DeclarationsRefused` を返す。検証や実行に失敗した場合には `ShaderRejected` で理由を通知する。

```proto
// What a shader is for: which built-in vertex stage it is checked against. Version 4.
enum ShaderKind {
  SHADER_KIND_UNSPECIFIED = 0;
  // A window effect on a plane (plane.vert; push 152 + 104 bytes).
  SHADER_KIND_WINDOW_PLANE = 1;
  // A window effect on a mesh (mesh.vert; push 240 + 16 bytes).
  SHADER_KIND_WINDOW_MESH = 2;
  // A UI node's fill (UiShaderFill): plane.vert over the node's cache texture; push 256 bytes
  // of the UI fill ABI v1 (below); binding 1 only (J-5561).
  SHADER_KIND_UI_FILL = 3;
}

// A fragment shader the declarations name by its key, sent once per connection before its
// first use (one shader a message). kokeWM checks it in a child (m7-plan 4.7) and keeps the
// checked words across generations and the host's restarts. Version 4.
message DeclareShader {
  // SHA-256 of "kokewm-shader-v1", abi and kind (little-endian u32 each), then spirv.
  bytes key = 1;
  // ABI version: 1.
  uint32 abi = 2;
  ShaderKind kind = 3;
  // SPIR-V words, little-endian: at most 960 KiB (more, or not whole words:
  // DeclarationsRefused(SHADER, INVALID); the refusal table below).
  bytes spirv = 4;
}

// Why kokeWM refused a shader. Version 4.
enum ShaderRejection {
  SHADER_REJECTION_UNSPECIFIED = 0;
  // Its form before the tools: version, capabilities, extensions, imports, execution modes,
  // specialization constants, entry point, and the type walk's caps. (Size, ABI, kind and a
  // key that does not match are refused on the wire: DeclarationsRefused(SHADER, INVALID).)
  SHADER_REJECTION_FORM = 1;
  // spirv-opt or spirv-val refused it.
  SHADER_REJECTION_INVALID = 2;
  // A loop, a branch back or a call is left.
  SHADER_REJECTION_LOOP = 3;
  // Past the instructions, samples or id bound.
  SHADER_REJECTION_LIMIT = 4;
  // Its push block, bindings, input or output do not match the ABI.
  SHADER_REJECTION_INTERFACE = 5;
  // The checking child ran out of its time or memory (an unroll too large).
  SHADER_REJECTION_UNROLL_BUDGET = 6;
  // Making its pipeline ran out of the helper's time or memory.
  SHADER_REJECTION_COMPILE_BUDGET = 7;
  // The runtime SPIRV-Tools are not there (m7-plan 12.3).
  SHADER_REJECTION_NO_TOOLS = 8;
  // The helper that makes its pipeline died.
  SHADER_REJECTION_DRIVER = 9;
  // It was on trial when the device was lost or kokeWM went down.
  SHADER_REJECTION_QUARANTINED = 10;
}

// kokeWM -> host. Version 4.
message ShaderRejected {
  bytes key = 1;
  ShaderRejection reason = 2;
  // The child's words for why, cut to 4 KiB, for the log and the editor.
  string log = 3;
}

// A UI node's fill drawn by a shader (UiFill.shader_fill; ADR-032 decision 9). Version 4.
message UiShaderFill {
  // A DeclareShader's key, of kind UI_FILL.
  bytes key = 1;
  // At most 16 floats.
  repeated float params = 2;
  // false: not drawn again while its inputs stay the same (the cache is per window and node,
  // its content keyed by the shader's key, params, physical size, scale and the state word
  // the ABI passes, its version and bits; time is 0). true: every frame while the node shows
  // (needs_frame stays on: the one exception to version 3's "motions end"). A shader that
  // declares binding 1 (the backdrop) is not cached: drawn again in each frame that draws
  // its node.
  bool animated = 3;
}
```

| エラー | 原因と再試行の条件 |
|---|---|
| `FORM` | 事前検証に失敗したか、型の走査が上限を超えた。セッション中は同じキーを拒否する |
| `INVALID`、`LOOP`、`LIMIT`、`INTERFACE` | バイナリ、制御フロー、命令数、入出力の検証に失敗した。セッション中は同じキーを拒否する |
| `UNROLL_BUDGET` | 検証プロセスの時間またはメモリが上限に達した |
| `COMPILE_BUDGET` | パイプラインの作成中に時間またはメモリが上限に達した。検証済みバイナリのハッシュとドライバ ID をディスクに記録する |
| `NO_TOOLS`、`DRIVER` | SPIRV-Tools がない、または子プロセスが異常終了した。次回起動時に再試行する |
| `QUARANTINED` | 試用中のデバイスロストや異常終了で隔離した。同じビルドでは解除するまで拒否する |

ABI v1 のプッシュ定数は 256 B まで。入力は location 0 の `v_local`、出力は location 0 のアルファ乗算済み `vec4` とする。

| kind | プッシュ定数のオフセット（バイト） | binding | パラメータ数 |
|---|---|---|---|
| `WINDOW_PLANE` | 0 `koke_corner[4]`、64 `koke_drawn`、80 `koke_plane`、96 `koke_radii`、112 `koke_tint`、128 `koke_uv_origin`、136 `koke_uv_s`、144 `koke_uv_t`。ここまでの 152 B は `plane.vert` と `plane.frag` の先頭部分と共通。152–159 はパディング。160 `koke_tpsx` にはエフェクト開始からの秒数、予約値 0、出力のスケール、予約値 0 を順に格納。176 `koke_size` にはウィンドウレイヤーの物理幅・高さ、論理幅・高さを順に格納。192 `p[4]` | 0 はウィンドウレイヤーまたはスナップショットを読み取る combined image sampler。1 は任意で `EffectShader.second` を指定 | 16 |
| `WINDOW_MESH` | 0–239 は `mesh.vert` の先頭部分と共通（`koke_points_a[4]`、`koke_ndc`、`koke_plane`、`koke_radii`、`koke_tint`、`koke_uv_*`、160 `koke_points_b[4]`、224 kind、228 t、232 margin、236 cells）、240 `p0` | 同上 | 4 |
| `UI_FILL` | 0 `koke_corner[4]`、64 `koke_drawn`、80 `koke_size`、96 `koke_tsx`、112 `koke_state`(uvec4)、128 `p[4]`、192–255 予約 | 0 なし、1 任意(背景のコピー) | 16 |

1.5 では平面用シェーダの `koke_size` に何を格納するか決めていなかったため、J-7130 で UI の塗りと同じ形式にした。

[シェーダの書き方](../writing-shaders.md)に検証方法、フレームごとの描画上限、試用と隔離の解除手順をまとめた。

### 1.6 列挙値

| 型 | 追加する値 |
| --- | --- |
| `AnimationTrigger` | 4 `OPEN`、5 `GROUP_SWITCH`、6 `RESTORE` |
| `DeclarationKind` | 7 `EFFECT`、8 `SIMULATION`、9 `SIMULATION_RULE`、10 `OVERVIEW`、11 `SHADER` |
| `DeclarationRefusal` | 5 `UNKNOWN_SHADER`、6 `UNKNOWN_EFFECT` |
| 新しい列挙 | `EffectSymbol`、`FrameSymbol`、`EffectKind`、`EffectAtom`、`EffectOutput`、`EffectPrecision`、`EffectLook`、`EffectInput`、`EffectSecond`、`SimulationSymbol`、`OverviewSource`、`OverviewClosing`、`OverviewView`、`OverviewSymbol`、`ShaderKind`、`ShaderRejection` |

### 1.7 宣言と計算量の上限

```proto
// The caps of version 4's declarations kokeWM announces at the handshake (as UiLimits).
// A declaration past one is refused. Version 4.
message DeclarationLimits {
  uint32 effect_cost = 1;
  uint32 simulation_step_cost = 2;
  uint32 overview_cost = 3;
  uint32 shader_bytes = 4;
  uint32 shader_instructions = 5;
  uint32 shader_samples = 6;
  uint32 concurrent_user_effects = 7;
  uint32 overview_total_cost = 8;
  // The counts and sizes (J-5565).
  uint32 simulation_event_cost = 9;
  uint32 effects = 10;
  uint32 simulations = 11;
  uint32 overview_modes = 12;
  uint32 shaders = 13;
  uint32 shader_store_bytes = 14;
  uint32 program_bytes = 15;
  uint32 program_inputs = 16;
  uint32 simulation_slots = 17;
  uint32 simulation_rules = 18;
  uint32 overview_inputs = 19;
}
```

| 項目 | 上限または条件 |
|---|---|
| エフェクト | 64 件。条件に使うアトム 8 個、変化する値 16 個、継続中のバインディング 4 個 |
| `EffectSegments` | 1〜32 区間。待ち時間と長さは 5,000 ms まで |
| 中間表現 | プログラムごとに 64 KiB、入力シンボル 64 個 |
| エフェクトの計算量 | 4,096 単位 |
| シミュレーション | 8 件、状態 1,024 スロット、ルール 256 件 |
| シミュレーションの計算量 | 1 ステップ 4,096 単位、イベントごとに 8,192 単位 |
| オーバービュー | 16 モード、入力 64 件、キーと設定パスは UTF-8 で 256 B |
| ノードのテンプレート | 64 個。各 `for_each` で最大 64 個に展開 |
| オーバービューの計算量 | プログラムごとに 8,192 単位、展開後の合計 65,536 単位 |
| オーバービューの動的な値 | モード全体で 8 個、項目ごとに 4 個 |
| `Reach` | エフェクトは 512 論理 px、シミュレーションは 2,048 論理 px |
| `SimulationMesh.velocity_unit` と `settle_ms` | 速度の単位は正の有限値、静止までの時間は 3,000 ms まで |
| SPIR-V | 960 KiB。重み付き命令数 4,096、サンプル数 16、ID の上限値 65,536 |
| シェーダの保存 | 1 接続で 64 件、合計 16 MiB。検証中、拒否済み、隔離済みも含むキーの管理上限は 1,024 個 |
| カスタムエフェクト | 同時に 8 件 |
| 起動位置の記録 | seat ごとに 32 件。トークンと同じ期限 |
| 宣言スナップショット | 32 MiB |
| `ShaderRejected.log` | 4 KiB |

## 2. バージョン別の送信内容

Tier 2〜3 には 1.1 のフィールドを送らない。`AnimationSpec.user_effect` を使えない接続では組み込みの `effect` を使う。Tier 3 では UI ツリーと画像、カーソルを引き続き送信できる。Tier 2 には [Tier 3](m6-stage3-freeze.md) の拡張も送らない。

## 3. 宣言セットとスナップショット

| 状態 | 適用する宣言 |
|---|---|
| 新しい世代 | `ResetDeclarations` から始まる宣言を検証し、適用後のセットを保存する |
| 一部の ID を拒否 | 該当する ID は直前の宣言を残す。拒否した内容は保存しない |
| 再コンパイル中、短い切断、ホストの再起動中 | 現在のセットを維持する。実行中のエフェクトとシミュレーションは開始時の世代を使う |
| `GiveUp`、手動の退避、`FloatingPolicy`、Tier 2〜3 の `Welcome` | デフォルトの宣言に戻す。開いているオーバービューを終了し、入力を解放する。古い接続の命令は破棄する |
| kokeWM の起動時 | `<state>/declared/last-good.bin`、M6 の UI スナップショット、非常用の構成の順で復元を試す |

`fallback` の参照を維持するためだけに残したエフェクトは、ルールや `user_effect` から直接選べない。参照元がなくなれば削除する。

## 4. Rust と C# の共通テストデータ

[Tier 4 のテストデータ](../../proto/kokewm/policy/v1/testdata/tier4/) は、入力と期待値を記した `.json` と、C# 側で生成した `.frames` を対にする。[Rust のテスト](../../crates/koke-policy/tests/tier4_fixtures.rs) でも同じデータを読む。

`effects-default`、`simulation-default`、`overview-default` でデフォルトの宣言を確認する。`shader-sample`、`shader-rejected-tier4`、`ui-shader-fill` はシェーダの送受信を、`commands-frame-edge` と `welcome-declaration-limits` は上限の扱いを検証する。

## 5. スキーマの凍結と互換性テスト

[互換性テスト](../../crates/koke-policy/tests/compatibility.rs) で [Tier 4 の記述子](../../proto/kokewm/policy/v1/frozen/tier4.binpb) と現行スキーマを比較する。既存のフィールド番号、名前、型、ラベル、oneof への所属、optional の指定、列挙値を維持する。生成手順は[記述子の管理方法](../../proto/kokewm/policy/v1/frozen/README.md)を参照。

## 6. バージョン間の互換性

### 6.1 バージョンの選択

両者がサポートする範囲のうち、最も新しいバージョンを選ぶ。共通のバージョンがなければ接続を拒否する。

| ホストの対応範囲 | M4〜M5b（1〜2） | M6（2〜3） | M7（2〜4） | M8（2〜5） |
|---|---|---|---|---|
| 1 のみ | 1 | 拒否 | 拒否 | 拒否 |
| 1〜2 | 2 | 2 | 2 | 2 |
| 2〜3 | 2 | 3 | 3 | 3 |
| 2〜4 | 2 | 3 | 4 | 4 |
| 2〜5 | 2 | 3 | 4 | 5 |
| 4 のみ | 拒否 | 拒否 | 4 | 4 |

### 6.2 接続テスト

`tier3-session-tier4` で Tier 3 の接続に新しいフィールドが流れないことを確認する。切断と再接続では宣言の復元に加え、以前の接続から届いた操作が実行されないことを検証する。
