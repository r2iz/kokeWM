# 契約 v2 の `.proto` の案(ADR-022 の付録)

`proto/kokewm/policy/v1/policy.proto`(以下 `PROTO`。ブランチ `m2` の 9e9a2dc、430 行。M2 を入れた main の b357d02 でも同じ)に足すものの案。[ADR-022](../adr/0022-policy-contract-v2.md)(同じ波の草案)の決定を、フィールド番号と段とマイルストーンに落とした。M3-0 の波 0 の下書き(CPU だけ)で、2026-10-09 に ADR-022 と一緒にブランチ `m3` で `docs/` に入れた(M3-0 の波 1。b357d02 と照らし直し、動いた行番号を直した)。

- 作成: 2026-10-08。生成も試験もしていない(波 0 はビルドしない)。番号は Z7b、M4、M6 で `protoc` に通して確かめ、変えたらここと ADR-022 の追記を直す。
- 「段」は契約の版の番号(ADR-022 決定 2): 1 = M2(今の `PROTO` の全部)、2 = M4、3 = M6。handshake の `min_version` は段でなく、M3 の Z7b で入れる凍結した形の一部。
- `.proto` の注は今の `PROTO` と同じく英語で書く(コードのコメントの規則)。この文書の地の文は日本語。

## 1. 番号の規則

1. 同じパッケージ `kokewm.policy.v1`、同じ `option csharp_namespace = "Koke.Policy.Wire.V1"` に足す。`v2/` は作らない(ADR-022 決定 1)。
2. 番号は使い回さない。消すフィールドは `[deprecated = true]` を付けて残し、`reserved` にしない(ADR-022 決定 5)。
3. `Event` と `Command` の 100–199 は UI の木だけ(`PROTO:225, 382`)。段 3 で `Event` の 100、`Command` の 100 と 101 を使い、`reserved` を `Event` は `101 to 199`、`Command` は `102 to 199` に縮める。ほかの足し算は 100 より下の、今のいちばん大きい番号の次から。
4. 列挙の 0 は `*_UNSPECIFIED` で送らない(今の規則)。列挙の値を足すのも段に属する(kokeWM は知らない値を `BadEnum` にし、その FromPolicy を丸ごと捨てる。`crates/koke-policy/src/wire/convert.rs:257-263`、`crates/kokewm-core/src/app/policy/remote/channel.rs:111-117`)。
5. 「なければ変わらない」を表すフィールドは包みのメッセージにする(proto3 の repeated と列挙は「空」「0」と「送らない」を分けられない)。今の規則「メッセージのフィールドは、注が意味を書かない限り必須」はそのまま。
6. 段の中身は、その段を出すマイルストーンが main に入ったときに凍る。その後の足し算は次の段。例外は handshake の `Hello.min_version`(段なし。3 章)。
7. 段 3 の番号も先に取ってある(`Command` の 19、`Request` の 6、`FromPolicy` の 6)。M4 の計画で段 2 に足すものは、その次の空き(`Command` は 20、`FromPolicy` は 7)から取る。番号の並びと段の並びは揃わなくてよい。

## 2. 一覧

今の空いた番号(9e9a2dc。b357d02 でも同じ): `Hello` 3、`Welcome` 2、`World` 8、`WindowInfo` 12、`OutputInfo` 7、`Manage` 3、`Binding` 2、`InteractiveStarted` 3、`WindowChanged` 3、`ManageReply` 7、`Place` 3、`SetState` 3、`SetMinimized` 3、`Request.kind` 6、`Reply.kind` 4、`Answer` 3、`Event.kind` 11、`Command.kind` 13、`ToPolicy.msg` 6、`FromPolicy.msg` 5。

| 場所 | 番号 | 型 | 段 | いつ | ADR-022 |
|---|---|---|---|---|---|
| `Hello.min_version` | 3 | uint32 | (凍結。段なし) | M3 Z7b | 決定 3、4 |
| `World.pointer` | 7 | 既存。`[deprecated = true]` を付ける | 段 1 だけで送る | M4(印と、段 2 で送らない) | 決定 5、7 |
| `World.groups` | 8 | repeated GroupDecl | 2 | M4 | 決定 10 |
| `WindowInfo.group` | 12 | GroupId | 2 | M4 | 決定 10 |
| `OutputInfo.active_group` | 7 | GroupId | 2 | M4 | 決定 10 |
| `Manage.pointer` | 3 | Point | 2 | M4 | 決定 7 |
| `Binding.pointer` | 2 | Point | 2 | M4 | 決定 7 |
| `InteractiveStarted.pointer` | 3 | Point | 2 | M4 | 決定 7 |
| `WindowChanged.snap_zone` | 3 | SnapZoneId | 2(案) | M4 | 決定 11 |
| `ManageReply.open` | 7 | AnimationSpec | 2 | M4 | 決定 8 |
| `ManageReply.group` | 8 | GroupId | 2 | M4 | 決定 10 |
| `Place.transition` | 3 | AnimationSpec | 2 | M4 | 決定 8 |
| `SetState.transition` | 3 | AnimationSpec | 2 | M4 | 決定 8 |
| `SetMinimized.transition` | 3 | AnimationSpec | 2 | M4 | 決定 8 |
| `Event.declarations_refused` | 11 | DeclarationsRefused | 2(案) | M4 | 決定 17 |
| `Event.answer_dropped` | 12 | AnswerDropped | 2(案) | M4 | 決定 20 |
| `Answer.along` | 3 | Commands | 2 | M4 | 決定 20 |
| `Command.reset_declarations` | 13 | Empty | 2 | M4 | 決定 15 |
| `Command.set_animation_rules` | 14 | SetAnimationRules | 2 | M4 | 決定 9 |
| `Command.declare_snap_zones` | 15 | DeclareSnapZones | 2 | M4 | 決定 11 |
| `Command.declare_groups` | 16 | DeclareGroups | 2 | M4 | 決定 10 |
| `Command.set_group` | 17 | SetGroup | 2 | M4 | 決定 10 |
| `Command.activate_group` | 18 | ActivateGroup | 2 | M4 | 決定 10 |
| `ToPolicy.world_delta` | 6 | WorldDelta | 2 | M4 | 決定 6 |
| `FromPolicy.resync` | 5 | Empty | 2 | M4 | 決定 6 |
| `Request.toplevel` | 6 | ToplevelRequest | 3 | M6 | 決定 13 |
| `Command.declare_cursor` | 19 | DeclareCursor | 3 | M6 | 決定 14 |
| `FromPolicy.declare_image` | 6 | DeclareImage | 3 | M6 | 決定 14 |
| `Command.ui_declare` | 100 | UiDeclare | 3 | M6 | 決定 12 |
| `Command.ui_patch` | 101 | UiPatch | 3 | M6 | 決定 12 |
| `Event.ui` | 100 | UiEvent | 3 | M6 | 決定 12 |
| `DeclarationKind` の CURSOR、IMAGE、UI | 4–6 | 列挙の値 | 3 | M6 | 決定 17 |

新しいメッセージと列挙(段 2): `WorldDelta`、`OutputsUpdate`、`StackUpdate`、`FocusUpdate`、`KeyboardOwnerUpdate`、`GroupsUpdate`、`AnimationSpec`、`Curve`、`Spring`、`CubicBezier`、`Lut`、`Effect`、`WindowRole`、`WindowMatch`、`AnimationTrigger`、`AnimationRule`、`SetAnimationRules`、`GroupId`、`GridCell`、`GroupDecl`、`DeclareGroups`、`SetGroup`、`ActivateGroup`、`SnapZoneId`、`SnapEdge`、`OutputSelector`、`SnapTrigger`、`FractionRect`、`SnapResult`、`SnapZone`、`DeclareSnapZones`、`DeclarationKind`、`RefusedDeclaration`、`DeclarationsRefused`、`AnswerDropped`。段 3: `ToplevelAction`、`FullscreenAction`、`ToplevelRequest`、`CursorId`、`CursorLook`、`CursorScope`、`CursorForm`、`DeclareCursor`、`DeclareImage`、`UiNodeId`、`UiSlot`、`UiNodeRef`、`UiRole`、`UiNode`、`UiTree`、`UiDeclare`、`UiPatch`、`UiEventKind`、`UiEvent`(UI の木の形は M6 の計画で決める骨だけ)。

## 3. handshake(M3 の Z7b。凍結)

(2026-10-10、Z7b で入れた。番号と注と選び方はこの案のとおり。ADR-022 の追記 M3 の Z7b)

```proto
// The policy host is ready: the first message of a session. Frozen in every version
// (ADR-022 decision 3): its fields' numbers and meanings never change.
message Hello {
  // The highest version of the contract the host speaks (a version 1 host's only one).
  uint32 protocol_version = 1;
  string host_name = 2;
  // The lowest version the host speaks; 0 (not sent): the same as protocol_version.
  uint32 min_version = 3;
}

// kokeWM accepts the session; the whole World follows. Frozen in every version.
message Welcome {
  // The version kokeWM chose: the highest in both its range and the host's.
  uint32 protocol_version = 1;
}
```

- 選び方(ADR-022 決定 4): kokeWM の `[MIN, MAX]` とホストの `[min_version || protocol_version, protocol_version]` の重なりの最大。重ならないか、`protocol_version` が 0 か、`min_version > protocol_version` なら切る。
- 段 1 のホスト(`Hello { 1, name }`)は `min_version` を送らないので `[1, 1]`。`min_version` を知らない kokeWM(M2)は field 3 を読み飛ばすが、完全一致(`crates/koke-policy/src/session.rs:147`)なので、最大が 1 のホストとしか話せない。

## 4. 段 2(M4)

### 4.1 世界の差分とポインタ

```proto
message OutputInfo {
  // ... fields 1-6 as now ...
  // The group this output shows (ActivateGroup). Absent: no group is declared for it.
  // Version 2.
  GroupId active_group = 7;
}

message WindowInfo {
  // ... fields 1-11 as now ...
  // The window's group (SetGroup, ManageReply.group). Absent: none; it shows with every
  // group of its output. Version 2.
  GroupId group = 12;
}

message World {
  uint64 serial = 1;
  repeated OutputInfo outputs = 2;
  repeated WindowInfo windows = 3;
  // Front to back.
  repeated PolicyWindowId stack = 4;
  // Absent: no window has the focus.
  PolicyWindowId window_focus = 5;
  OwnerKind keyboard_owner_kind = 6;
  // Where the pointer is. Version 1 only: from version 2 it is not sent (absent), and the
  // requests and events that need it carry it (Manage, Binding, InteractiveStarted).
  Point pointer = 7 [deprecated = true];
  // The groups the policy declared (DeclareGroups), in its order. Version 2.
  repeated GroupDecl groups = 8;
}

// What changed in the world since the one whose serial is `base` (version 2). kokeWM sends
// it, instead of the whole World, before a request or an event whose world changed; the host
// applies it to the world it holds. A part that is absent did not change.
message WorldDelta {
  uint64 serial = 1;
  // The serial of the world (whole, or after a delta) this applies to. A host that holds
  // another sends Resync.
  uint64 base = 2;
  // The windows mapped or changed since, whole.
  repeated WindowInfo windows = 3;
  // The windows unmapped since.
  repeated PolicyWindowId removed = 4;
  // Absent: the outputs did not change.
  OutputsUpdate outputs = 5;
  // Absent: the stack did not change.
  StackUpdate stack = 6;
  // Absent: the focus did not change.
  FocusUpdate window_focus = 7;
  // Absent: the keyboard's owner did not change.
  KeyboardOwnerUpdate keyboard_owner = 8;
  // Absent: the declared groups did not change.
  GroupsUpdate groups = 9;
}

// All the outputs, as World.outputs.
message OutputsUpdate {
  repeated OutputInfo outputs = 1;
}

// The whole stack, front to back, as World.stack.
message StackUpdate {
  repeated PolicyWindowId stack = 1;
}

message FocusUpdate {
  // Absent: no window has the focus.
  PolicyWindowId window_focus = 1;
}

message KeyboardOwnerUpdate {
  OwnerKind kind = 1;
}

// All the declared groups, as World.groups.
message GroupsUpdate {
  repeated GroupDecl groups = 1;
}

message Manage {
  PolicyWindowId id = 1;
  ManageHints hints = 2;
  // Where the pointer is. Version 2 (absent in version 1, where World.pointer holds it).
  Point pointer = 3;
}

message Binding {
  CallbackId callback = 1;
  // Where the pointer is. Version 2.
  Point pointer = 2;
}

message InteractiveStarted {
  PolicyWindowId id = 1;
  InteractiveKind kind = 2;
  // Where the pointer is. Version 2.
  Point pointer = 3;
}

message ToPolicy {
  oneof msg {
    Welcome welcome = 1;
    Request request = 2;
    Ping ping = 3;
    // The whole world: after Welcome on every (re)connection; in version 1 also before a
    // request or an event whose world changed; from version 2 also in answer to Resync.
    World full_state = 4;
    Event event = 5;
    // From version 2, before a request or an event whose world changed.
    WorldDelta world_delta = 6;
  }
}

message FromPolicy {
  oneof msg {
    Hello hello = 1;
    Answer answer = 2;
    Pong pong = 3;
    Commands commands = 4;
    // The host holds no world a WorldDelta applies to: kokeWM sends the whole World next.
    // Version 2.
    Empty resync = 5;
    // An image the host's declarations name by its hash, one per message. Version 3.
    DeclareImage declare_image = 6;
  }
}
```

- Rust: `contract::World.pointer` は `Option<Point>`(`convert.rs:546` の `required` をやめる)。差分の計算と当て方は koke-policy の純粋な関数(往復の proptest)。`Remote::send_with`(`crates/kokewm-core/src/app/policy/remote.rs:263-280`)が段 2 の接続で `WorldDelta` を選ぶ。`same_world`(`:349-365`)は段 2 でポインタを比べない。
- C#: SDK が `WorldDelta` を当てる。`base` が違えば `Resync`。

### 4.2 アニメーションと閉じる規則

```proto
// A built-in effect (version 2; the list is settled by the M4 plan from the user's Wayfire
// effects, and frozen when version 2 ships). User shaders are not in the contract.
enum Effect {
  EFFECT_UNSPECIFIED = 0;
  // No animation: at once.
  EFFECT_NONE = 1;
  EFFECT_FADE = 2;
  // Wayfire's zoom (open).
  EFFECT_ZOOM = 3;
  // Wayfire's zap (close).
  EFFECT_ZAP = 4;
  // Wayfire's squeezimize (minimize).
  EFFECT_SQUEEZIMIZE = 5;
  // A workspace switch that slides (vswitch).
  EFFECT_SLIDE = 6;
  // The old and the new contents cross-fade (grid).
  EFFECT_CROSSFADE = 7;
}

message Spring {
  double stiffness = 1;
  double damping = 2;
  double mass = 3;
}

// From (0, 0) to (1, 1) through (x1, y1) and (x2, y2), as CSS's cubic-bezier.
message CubicBezier {
  double x1 = 1;
  double y1 = 2;
  double x2 = 3;
  double y2 = 4;
}

// The progress at evenly spaced times from start to end: 2 to 64 values.
message Lut {
  repeated float values = 1;
}

message Curve {
  oneof kind {
    Spring spring = 1;
    CubicBezier bezier = 2;
    Lut lut = 3;
  }
}

// How kokeWM animates a change, every frame on its own (version 2).
message AnimationSpec {
  Effect effect = 1;
  // Clamped to kokeWM's cap. For a spring, the longest it may take.
  uint32 duration_ms = 2;
  // Absent: linear.
  Curve curve = 3;
}

message ManageReply {
  // ... fields 1-6 as now ...
  // How the window opens. Absent: at once. Version 2.
  AnimationSpec open = 7;
  // The window's group. Absent: the group its output shows. Version 2.
  GroupId group = 8;
}

message Place {
  PolicyWindowId id = 1;
  Rect rect = 2;
  // Absent: at once. Version 2.
  AnimationSpec transition = 3;
}

message SetState {
  PolicyWindowId id = 1;
  WindowState state = 2;
  // Absent: at once. Version 2.
  AnimationSpec transition = 3;
}

message SetMinimized {
  PolicyWindowId id = 1;
  bool minimized = 2;
  // Absent: at once. Version 2.
  AnimationSpec transition = 3;
}

enum WindowRole {
  WINDOW_ROLE_UNSPECIFIED = 0;
  WINDOW_ROLE_NORMAL = 1;
  // A window with a parent (WindowInfo.parent).
  WINDOW_ROLE_DIALOG = 2;
}

// Which windows a rule is for: those that match every part given.
message WindowMatch {
  // Empty: any app id.
  string app_id = 1;
  // Empty: any role.
  repeated WindowRole roles = 2;
}

// What kokeWM animates on its own, without asking the policy (version 2: closing only).
enum AnimationTrigger {
  ANIMATION_TRIGGER_UNSPECIFIED = 0;
  // The window's surface went: kokeWM animates its last picture.
  ANIMATION_TRIGGER_CLOSE = 1;
}

message AnimationRule {
  AnimationTrigger trigger = 1;
  // Absent: every window.
  WindowMatch match = 2;
  AnimationSpec spec = 3;
}

// The policy's animation rules instead of the ones kokeWM has; the first rule that matches
// applies, and none: no animation. A declaration (ResetDeclarations). Version 2.
message SetAnimationRules {
  repeated AnimationRule rules = 1;
}
```

### 4.3 workspace の群

```proto
// Identifies a group the policy declared; the policy numbers them.
message GroupId {
  uint32 value = 1;
}

// A place on a grid of groups (Wayfire's workspaces), (0, 0) at the top left.
message GridCell {
  uint32 column = 1;
  uint32 row = 2;
}

message GroupDecl {
  GroupId id = 1;
  // For the user (ext-workspace, M6). Empty: none.
  string name = 2;
  // The monitor whose group it is. Absent: any output may show it.
  HeadIdentity output = 3;
  // Absent: on no grid.
  GridCell cell = 4;
}

// The policy's groups instead of the ones kokeWM has. A window of a group that is no
// longer declared goes into the group its output shows. A declaration (ResetDeclarations
// keeps the groups). Version 2.
message DeclareGroups {
  repeated GroupDecl groups = 1;
}

message SetGroup {
  PolicyWindowId id = 1;
  // Absent: no group (the window shows with every group of its output).
  GroupId group = 2;
}

message ActivateGroup {
  PolicyOutputId output = 1;
  GroupId group = 2;
  // Absent: at once.
  AnimationSpec transition = 3;
}
```

- 見せる規則(ADR-022 決定 10): 最小化でなく、`hidden_by_policy` でなく、群がないか窓の出力の今の群と同じ。kokeWM が自分で窓の出力を変えるとき(移動の落とし、rehome)の群は M4 の計画の L0 の表。
- 段 1 のホストが接続したら、群で隠れた窓を `hidden_by_policy` に移してから群を消す(案)。

### 4.4 スナップの区域

```proto
message SnapZoneId {
  uint32 value = 1;
}

enum SnapEdge {
  SNAP_EDGE_UNSPECIFIED = 0;
  SNAP_EDGE_TOP = 1;
  SNAP_EDGE_BOTTOM = 2;
  SNAP_EDGE_LEFT = 3;
  SNAP_EDGE_RIGHT = 4;
  SNAP_EDGE_TOP_LEFT = 5;
  SNAP_EDGE_TOP_RIGHT = 6;
  SNAP_EDGE_BOTTOM_LEFT = 7;
  SNAP_EDGE_BOTTOM_RIGHT = 8;
}

// Outputs by monitor: a head matches on the fields given (non-empty).
message OutputSelector {
  // Empty: every output.
  repeated HeadIdentity heads = 1;
}

// Where a move's pointer snaps: a band along an edge (or two, at a corner) of an output's
// usable area. No zone snaps where another output lies past that edge at the pointer.
message SnapTrigger {
  SnapEdge edge = 1;
  // Logical pixels into the usable area from the edge; the part of the output outside the
  // usable area (a panel) counts too.
  double depth = 2;
  // At a corner: how far along each edge.
  double corner = 3;
}

// A rectangle as parts (0 to 1) of an output's usable area.
message FractionRect {
  double x = 1;
  double y = 2;
  double width = 3;
  double height = 4;
}

message SnapResult {
  oneof kind {
    // The window is maximized on that output.
    Empty maximize = 1;
    // The window goes there (normal state), and back to its size when moved again.
    FractionRect rect = 2;
  }
}

message SnapZone {
  SnapZoneId id = 1;
  // Absent: every output.
  OutputSelector outputs = 2;
  SnapTrigger trigger = 3;
  SnapResult result = 4;
}

// The policy's snap zones instead of the ones kokeWM has; none: no snapping. kokeWM's own
// (without a policy, and after ResetDeclarations): the top edge of every output, 10 px,
// maximizes. kokeWM tells the policy a move's start and end only, as before. A declaration.
// Version 2.
message DeclareSnapZones {
  repeated SnapZone zones = 1;
}

message WindowChanged {
  WindowInfo info = 1;
  ChangeReason reason = 2;
  // The zone a move's drop snapped the window to (reason INTERACTIVE). Absent: none.
  // Version 2 (proposal).
  SnapZoneId snap_zone = 3;
}
```

### 4.5 宣言の組と断り

```proto
message Command {
  oneof kind {
    // ... 1-12 as now ...
    // kokeWM's own declarations instead of the policy's: its key bindings (FloatingPolicy's),
    // no animation rules, its snap zone, the plain cursor, its UI tree; the groups stay. A
    // host sends it first in one Commands with its declarations, on connecting and on every
    // new generation. Version 2.
    Empty reset_declarations = 13;
    SetAnimationRules set_animation_rules = 14;
    DeclareSnapZones declare_snap_zones = 15;
    DeclareGroups declare_groups = 16;
    SetGroup set_group = 17;
    ActivateGroup activate_group = 18;
    // Version 3.
    DeclareCursor declare_cursor = 19;
    // The UI tree (version 3).
    UiDeclare ui_declare = 100;
    UiPatch ui_patch = 101;
  }
  // Kept for the UI tree.
  reserved 102 to 199;
}

// Which declaration kokeWM refused part of.
enum DeclarationKind {
  DECLARATION_KIND_UNSPECIFIED = 0;
  DECLARATION_KIND_ANIMATION_RULE = 1;
  DECLARATION_KIND_SNAP_ZONE = 2;
  DECLARATION_KIND_GROUP = 3;
  // Version 3.
  DECLARATION_KIND_CURSOR = 4;
  DECLARATION_KIND_IMAGE = 5;
  DECLARATION_KIND_UI = 6;
}

message RefusedDeclaration {
  DeclarationKind kind = 1;
  // Its place in the declaration's list.
  uint32 index = 2;
  // kokeWM's words for why, for the log.
  string detail = 3;
}

// kokeWM read a declaration of the policy and refused these parts of it (it took the
// others). Version 2 (proposal; BindingsRefused for the other declarations).
message DeclarationsRefused {
  repeated RefusedDeclaration declarations = 1;
}

message Event {
  oneof kind {
    // ... 1-10 as now ...
    // Version 2 (proposal).
    DeclarationsRefused declarations_refused = 11;
    // Version 2 (proposal; 4.6).
    AnswerDropped answer_dropped = 12;
    // What the user did on the policy's UI: a Custom node's events only. Version 3.
    UiEvent ui = 100;
  }
  // Kept for the UI tree.
  reserved 101 to 199;
}
```

### 4.6 答えと一緒に決めた命令(ADR-022 決定 20)

```proto
message Answer {
  uint64 seq = 1;
  Reply reply = 2;
  // The commands the host decided along with this answer: kokeWM applies them just before
  // the answer, in the same batch, and drops them whenever it drops the answer (late, of
  // another kind, handed over, or an activation its own rules hold off). A version 1 host
  // sends them as Commands of its own just before the Answer instead. Version 2.
  Commands along = 3;
}

// kokeWM dropped the answer to request `seq` (and the commands along with it): the host may
// rebuild what it decided for it from the world. Not sent while the user has handed the
// policy over. Version 2 (proposal).
message AnswerDropped {
  uint64 seq = 1;
}
```

- Rust: `Decision::Reply` が `along` を持ち、`Failover` は答えと一緒に持つか捨てる(`crates/kokewm-core/src/app/policy/failover.rs:189-221`)。activation の門(`crates/kokewm-core/src/app/activation.rs:342-343`)が止めたら、`along` も当てない。
- C#: 段 2 の SDK は `TakeCommands` の命令を `Answer.along` に入れ、別の `Commands` を送らない(`policy/Koke.Policy.Host/PolicySession.cs:62-64` の段 1 の形は段 1 の接続だけ)。

## 5. 段 3(M6)

### 5.1 toplevel の要求

```proto
message FullscreenAction {
  bool fullscreen = 1;
  // Absent: the output the window is on.
  PolicyOutputId output = 2;
}

// What a taskbar (wlr-foreign-toplevel-management) asks of a window.
message ToplevelAction {
  oneof kind {
    Empty activate = 1;
    Empty close = 2;
    bool set_minimized = 3;
    bool set_maximized = 4;
    FullscreenAction set_fullscreen = 5;
    // Where the taskbar shows the window (a minimize goes there), in global logical pixels.
    Rect set_rectangle = 6;
  }
}

message ToplevelRequest {
  PolicyWindowId id = 1;
  ToplevelAction action = 2;
}

message Request {
  uint64 seq = 1;
  uint32 budget_ms = 2;
  oneof kind {
    Manage manage = 3;
    Binding binding = 4;
    Activate activate = 5;
    // Answered as Activate is: allow (kokeWM carries it out), after the commands decided
    // along with it. 100 ms; FloatingPolicy allows. Version 3.
    ToplevelRequest toplevel = 6;
  }
}
```

### 5.2 デコレーションカーソルと画像

```proto
message CursorId {
  uint32 value = 1;
}

message CursorLook {
  oneof kind {
    // The SHA-256 of an image the host declared (DeclareImage).
    bytes image = 1;
    // A small UI tree.
    UiTree tree = 2;
  }
}

message UiNodeRef {
  UiSlot slot = 1;
  UiNodeId node = 2;
}

// Where a cursor applies; where several do: a node's hover over a window's over everywhere.
message CursorScope {
  oneof kind {
    Empty everywhere = 1;
    WindowMatch windows = 2;
    UiNodeRef hover = 3;
  }
}

enum CursorForm {
  CURSOR_FORM_UNSPECIFIED = 0;
  // Instead of the plain cursor.
  CURSOR_FORM_REPLACE = 1;
  // Over the plain cursor (which stays on the cursor plane where it is on one).
  CURSOR_FORM_DECORATE = 2;
}

// A cursor of the policy, drawn by kokeWM (composited, on the cursor tile). The same id
// declared again replaces it. A declaration (ResetDeclarations, GiveUp: the plain cursor).
message DeclareCursor {
  CursorId id = 1;
  // Absent: the cursor is forgotten.
  CursorLook look = 2;
  // In the look's logical pixels; for DECORATE, from the plain cursor's hotspot.
  Point hotspot = 3;
  CursorScope scope = 4;
  CursorForm form = 5;
  // A factor on the look's (SDR) colors on an HDR output. 0: 1.0.
  double brightness = 6;
}

// An image the policy's declarations name by hash, sent once per connection before its
// first use (one image a message; the whole message under 1 MiB). kokeWM checks the hash
// and keeps the image across generations and the host's restarts.
message DeclareImage {
  // SHA-256 of rgba.
  bytes sha256 = 1;
  uint32 width = 2;
  uint32 height = 3;
  // The output scale the pixels are for.
  double scale = 4;
  // Premultiplied RGBA8, rows top to bottom, SDR colors (1.0 is the reference white).
  bytes rgba = 5;
}
```

- `DeclareImage` は `Commands` に入れず `FromPolicy` の枝にする(1 枚 1 メッセージ。ADR-022 決定 14)。
- sha256 の検算は app(kokewm-core の `sha2`。M3 で入る)。koke-policy は長さと上限だけを見る。

### 5.3 UI の木(骨だけ。形は M6 の計画)

```proto
message UiNodeId {
  uint32 value = 1;
}

// Where a tree goes.
message UiSlot {
  oneof kind {
    // The decoration of the windows that match (server-side decorations).
    WindowMatch decoration = 1;
    // A UI over an output, by the policy's number (M6: the interactive screenshot's).
    uint32 overlay = 2;
  }
}

// What kokeWM does with a node on its own; only CUSTOM nodes' events go to the policy.
enum UiRole {
  UI_ROLE_UNSPECIFIED = 0;
  UI_ROLE_CLOSE = 1;
  UI_ROLE_MAXIMIZE = 2;
  UI_ROLE_MINIMIZE = 3;
  UI_ROLE_MOVE = 4;
  UI_ROLE_RESIZE_EDGE = 5;
  UI_ROLE_TITLE = 6;
  UI_ROLE_CUSTOM = 7;
}

message UiNode {
  UiNodeId id = 1;
  UiRole role = 2;
  // UI_ROLE_RESIZE_EDGE: which edges.
  ResizeEdges edges = 3;
  repeated UiNode children = 4;
  // The style (a subset of CSS), text, images: the M6 plan.
}

message UiTree {
  UiNode root = 1;
}

// The whole tree of a slot, instead of the one it has.
message UiDeclare {
  UiSlot slot = 1;
  UiTree tree = 2;
}

// Changes to a slot's tree (the operations: the M6 plan). A change of the insets reconfigures
// every window in one transaction.
message UiPatch {
  UiSlot slot = 1;
}

enum UiEventKind {
  UI_EVENT_KIND_UNSPECIFIED = 0;
  UI_EVENT_KIND_PRESSED = 1;
}

message UiEvent {
  UiSlot slot = 1;
  // The window whose decoration it was. Absent: an overlay.
  PolicyWindowId window = 2;
  UiNodeId node = 3;
  UiEventKind kind = 4;
}
```

- ノードの ID は SDK が振り、上位 16 ビットに世代を入れる(`CallbackId` と同じ。m3-plan 3 の 29)。

## 6. 段ごとの送り分け

| もの | 段 1 | 段 2 | 段 3 |
|---|---|---|---|
| `Welcome` の後の丸ごとの `World` | 送る | 送る | 送る |
| 変わった世界(要求と事象の前) | 丸ごとの `World` | `WorldDelta` | `WorldDelta` |
| `World.pointer` | 送る | 送らない | 送らない |
| `Manage`、`Binding`、`InteractiveStarted` の `pointer` | 送らない | 送る | 送る |
| `World.groups`、`WindowInfo.group`、`OutputInfo.active_group` | 送らない | 送る | 送る |
| `Event.declarations_refused`(案) | 送らない | 送る | 送る |
| `Event.answer_dropped`(案) | 送らない | 送る | 送る |
| ホストの `Answer.along`(段 1 は答えの前の別の `Commands`) | 送らない | 送る | 送る |
| `WindowChanged.snap_zone`(案) | 送らない | 送る | 送る |
| `Request.toplevel`、`Event.ui` | 送らない | 送らない | 送る |
| ホストの `Resync` と段 2 の命令 | 送らない | 送る | 送る |
| ホストの `declare_image`、段 3 の命令 | 送らない | 送らない | 送る |

- 送り手は選んだ段の列だけを送る。kokeWM は、解けても選んだ段の外の命令と宣言を `check` で断る(種類ごとに 1 回 WARN。切らない)。
- 段 1 の接続では、`SetBindings` が組(バインド)を置き換え、ホストは世代の差し替えのたびに `SetBindings` を送る(空でも)。段 2 以降は `ResetDeclarations` から始まる 1 つの `Commands`。

## 7. 上限の案(ADR-022 決定 17。M4 と M6 の計画で決める)

| もの | 上限 | 越えたら |
|---|---|---|
| `AnimationSpec.duration_ms` | 5000 | クランプ |
| `Lut.values` | 2–64 個、有限 | その指定を断る(動かさない) |
| `CubicBezier` | x1、x2 は 0–1、y は有限 | x はクランプ、無限は断る |
| `Spring` | 正で有限 | 断る |
| `SetAnimationRules.rules` | 256 | 後ろを断る |
| `WindowMatch.app_id`、`GroupDecl.name` | 256 バイト(`MAX_TAG` と同じ) | その項目を断る |
| `DeclareSnapZones.zones` | 64 | 後ろを断る |
| `SnapTrigger.depth`、`corner` | 0–1000、0–4000 論理 px | クランプ |
| `FractionRect` | 各 0–1、幅と高さが 0 より大きい | クランプ、幅か高さが 0 ならその区域を断る |
| `DeclareGroups.groups` | 256 | 後ろを断る |
| `GridCell` | 列と行 64 まで | その群を断る |
| カーソル(id の数) | 64 | 断る |
| `DeclareCursor.brightness` | 0–8(0 は 1.0) | クランプ |
| `DeclareImage` | 幅と高さ 1–256、scale 1–4、`rgba` の長さ = 幅 × 高さ × 4、sha256 が合う、本体 1 MiB 未満(越えたら接続が切れるので SDK が先に断る) | 断る |
| 画像の置き場 | 使われない画像は 16 MiB を越えたら古いものから捨てる | — |
| UI の木 | 1 つの場所に 4096 ノード、文字 4 KiB(M6 の計画) | 断る |

- どの数も NaN と無限は断る。未知の ID(窓、出力、群、区域、カーソル、ノード、ハッシュ)は無視する(ADR-018 決定 8 と同じ原則)。

## 8. ヘッダの注の書き換えの案(`PROTO:3-19`。1 行目の SPDX の行と 2 行目は残す)

```proto
// The window-management policy contract between kokeWM and a policy process (ADR-018,
// ADR-022). This file is the only schema: koke-policy's `contract` module has the same
// messages and fields (its wire module converts without defaults, so a field added here
// alone fails to compile there), and the C# SDK is generated from it.
//
// Versions (ADR-022): one package, grown by adding. A version is a tier of features
// (1: M2, 2: M4, 3: M6); each addition belongs to one, and a side sends only what the
// version the session chose has. Nothing is removed: a field no longer sent is deprecated.
//
// Positions and sizes are global logical pixels. The ids kokeWM gives (windows, outputs) are
// never reused while kokeWM runs; the ids a policy gives (callbacks, groups, snap zones,
// cursors, UI nodes) are that policy's. Enum value 0 is UNSPECIFIED and never sent; a
// message that holds it is refused. A message field is required unless its comment says what
// its absence means.
//
// The session (frozen in every version): every message is one `ToPolicy` or `FromPolicy`,
// framed by its length as a varint; a body is at most 1 MiB. The policy host speaks first
// with `Hello` (the range of versions it speaks); kokeWM answers `Welcome` (the highest
// version in both ranges) and the whole `World`, then sends requests, events and pings.
// Before a request or an event whose world differs (but for its serial) from the last one
// it sent, kokeWM sends the whole `World` (version 1) or a `WorldDelta` (from version 2).
// Field numbers 100 to 199 of `Event` and `Command` are the UI tree's (M6).
```

## 9. 互換の検査の案(Z7b)

- 段を出すたびに `protoc --include_imports --descriptor_set_out=proto/kokewm/policy/v1/frozen/tier<N>.binpb` をコミットする(段 1 は Z7b で M2 の形。main の b357d02 で、9e9a2dc から変わっていない)。
- 試験(`scripts/check-cs.sh` は protoc 36.x を既に使う。Rust の試験にするなら、`crates/koke-policy/tests/generated.rs` が既に `file_descriptor_set_path` で今のスキーマの記録を書くので、それを読む。koke-policy の dev-dependency に prost-types を足す。prost-types 0.14.4 は prost-build の依存として `Cargo.lock` に既にある)が、凍った記録の全部のメッセージ、フィールド(番号、名前、型、ラベル、oneof の所属)、列挙の値が今のスキーマにあり、同じであることを見る。足したものは通り、消した、名前や番号や型を変えたものは落ちる。`reserved` は、範囲が縮むのをその番号に新しいフィールドが入ったときだけ通す(段 3 の UI の木の 100、101。1 章の 3)。見本の違反(写しのスキーマでフィールドを消す)で落ちることを確かめる。
- 生成の型の deprecated: prost 0.14.4 は `#[deprecated]`(`prost-build-0.14.4/src/code_generator.rs:436-438`)、C# は `Obsolete`。Rust の `-D warnings`(`scripts/check.sh:24, 27`)と C# の `TreatWarningsAsErrors`(`policy/Directory.Build.props:7`)の下で、段 1 を話す変換の所だけで許す。prost-derive 0.14.4 は deprecated の列挙の値と oneof の枝にだけ `#[allow(deprecated)]` を足す(`prost-derive-0.14.4/src/lib.rs:293-295, 413-415`)ので、deprecated のフィールドで派生の `Message` の実装が警告を出さないかを、M4 で印を付けるときに生成し直して確かめる。

## 10. 決めていないこと(各マイルストーンの計画で)

- `Effect` の値の最終の一覧と、効果ごとのパラメータ(M4)。
- 閉じる規則の trigger を CLOSE のほかに足すか(クライアントの求めの最小化など。M4)。
- kokeWM が自分で窓の出力を変えるとき(移動の落とし、rehome)の群の扱い(M4 の L0 の表)。
- `WindowChanged.snap_zone` と `DeclarationsRefused` を採るか(ADR-022 の案。M4)。
- `AnswerDropped` を採るか、lock の解除と map を待つ activation の `along` を一緒に待たせるか(ADR-022 決定 20 の案。M4)。
- UI の木のノードのスタイル、文字、画像、差分の操作の形(M6)。
- `ToplevelAction.set_rectangle` を答えを待つ要求にするか(ADR-022 決定 13 は、ほかの toplevel の要求と同じく答えを待つ `Request::Toplevel` に入れている。M6 の計画で見直す)。
- 上限の値(7 章)。
