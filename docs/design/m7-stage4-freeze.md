# 契約 v2 の段 4: 凍結の表、段ごとの送り分け、wire の見本の一覧(凍結)

m7-plan(第 1 版)の 4 章と 5 章を、段 4 の凍結の候補(F)の前に決めておく表に落とした案。M6 の `docs/design/m6-stage3-freeze.md`(段 3 の凍結の表)と同じ形で、凍結の候補で ADR-022 の追記に移す。

- 作成: 2026-11-07(M7-0 の A1。枝 `m7` の c9698c24 の上の主のチェックアウト。文書だけで、生成も試験もしていない)。判断は `judgment-log.md` の 94 章(J-5500–J-5502 と、読み手と P0 の行)。
- CP-M7-0(2026-11-07、Codex の計画の見直し。`docs/design/m7-0-plan-review.md`、judgment-log 94.8 の J-5513–J-5550): 1.2 に開始の文脈の記号、`EffectValue` の channel と動きの選び(`animation_from_trigger`、`EffectSegment`)、`EffectBinding`、`reach` の読み替え、1.3 に入口の表と速度の単位、1.4 に `depth`、動かす値、Custom の instance と求めの番号(`choose` は対象)、`ends_on_output_change` を外した、1.5 にシェーダの状態と写しの形と `ShaderFill` の溜めの鍵、1.7 に総費用、枠、検査の上限の行、2 章と 3 章に出来事ごとの行と段 4 の当て方、4 章に検べる層の列、6.2 に state の始めの行を足した。
- 抜けの確かめ(2026-11-07、judgment-log 94.9 の J-5551–J-5572): 1.1 の `RefusedDeclaration.shader` の意味を広げ、1.2 に利用者の値の数の合わせ、1.3 に `SimulationRule.enabled_by_config` と出来事の入口の費用、1.4 に設定の兄弟(`background_from_config`、`open_animation_from_config`、軸ごとの速さとその `*_from_config`、`snap_animation_from_config`)、paging の snap(`OverviewPaging`)、`pointer_chooses` と `show_under_pointer`、wheel の刻みの定め、`OverviewNode.ui` を外して 6 を予約、1.5 に UI の塗りの ABI v1 と断りの道の表、1.7 に上限の行と `DeclarationLimits` の数と大きさ、2 章に simulation の行、6.2 に既定のパッケージを宣言しない段 4 のホストの行を足した。
- 状態: **案**。CP-M7-0(Codex の計画の見直し)に出し(上の行)、各波の持ち手 K が自分の分を作るときに `protoc` 36.1 の記述子で番号、名、oneof の所属、`optional`、`reserved` を 1 つずつ照らして確定する(m6-stage3-freeze の K1 と同じ)。値、上限、名は推論か案で、P0 が測ったものだけ「測った」と書く。
- 注(2026-11-07、M7 の round 1 の作業者 E1K。judgment-log 95.4 の J-5629–J-5648): **波 E の分(効果)を作った**。`PROTO` に 1.1 の効果の行(`Command.declare_effect = 20`、`Welcome.declaration_limits = 3`、`AnimationSpec.user_effect = 7`、`RefusedDeclaration.declared_id = 7`)、1.2 の中間形と効果、1.6 の `AnimationTrigger` の 4–6、`DeclarationKind` の 7 `EFFECT`、`DeclarationRefusal` の 6 `UNKNOWN_EFFECT`、1.7 の効果の行の `DeclarationLimits` を足し、`protoc` 36.1 の記述子で番号、名、型、oneof、`optional` を照らした(`crates/koke-policy/tests/compatibility.rs` の `the_fourth_stage_s_entries_are_the_freeze_table_s`。凍った段 1–3 の試験と段 3 の見本は変えずに通る)。S、O、G の番号(`Command` の 21–24、`FromPolicy` の 7、`Event` の 14、15、`IrSymbol` の 6–8、`EffectBody` の 7、`EffectOutput` の 9、`DeclarationKind` の 8–11、`DeclarationRefusal` の 5、`RefusedDeclaration` の 8、`DeclarationLimits` の残り)は `reserved` にせず `PROTO` の注にした(後の波が足す番号で、削った物ではない)。同じ試験が、それらの番号が空か表の名であることを見る(J-5635)。表から変えた所は下の各節の注。生成した wire のコード(prost と C#)、koke-policy の段 4 の型(`contract::effect`、`contract::limits`)、上限(`limits`)、形の検べ(`effect`)、設定の記号の表(`config_symbols`)、段の門(`tier`、`session` の [2, 4]、C# の `TierGate.cs`)、4 章の見本(`testdata/tier4/`)を作った。中間形は bytes のまま(koke-policy は koke-ir に依らない)。
- 注(2026-11-14、M7 の波 G の round 1 の段 1 の作業者 KS と確かめ手。判断 J-7122–J-7153): **波 G の分(シェーダ)を作った**。`PROTO` に 1.1 のシェーダの行(`FromPolicy.declare_shader = 7`、`Event.shader_rejected = 14`、`UiFill.shader_fill = 4`、`RefusedDeclaration.shader = 8`)、1.5 のメッセージ、1.2 の `EffectShader`、`EffectSecond`、`EffectBody.shader = 7`、`EffectOutput` の 9、1.6 の `DeclarationKind` の 11 と `DeclarationRefusal` の 5、1.7 の `DeclarationLimits` の 4–6、13、14 を足し、`compatibility.rs` で番号、名、型、oneof、`optional`、メッセージのフィールドの組を照らした(凍った段 1–3 と `tier3.binpb` は変えずに通る)。生成のコード、koke-policy の型と上限と wire の形の検べ(`shader`)、段の門、C# の SDK とホスト、見本(4 章の注)を作った。表から変えた所は各節の注。
- c9698c24 で照らしたこと: `PROTO`(1645 行。段 3 は K5 で最後まで凍結)、`proto/kokewm/policy/v1/frozen/tier3.binpb`(31,014 バイト)、`crates/koke-policy/tests/compatibility.rs`(段 3 の `reserved 102 to 199` を見る)、`KP/session.rs`(`PROTOCOL_VERSIONS` = [2, 3])、`CS/Koke.Policy.Host/PolicySession.cs`(`ProtocolVersion = 3, MinProtocolVersion = 2`)、`CS/Koke.Policy.Host/TierGate.cs`、ADR-022 の追記 T0–T9、m6-stage3-freeze。
- 状態(2026-11-15、F の 2 段目の作業者 FREEZE。judgment-log 115.1): **凍結の候補**(前は案)。今の `PROTO`(edb1c816。最後の変更は 43fcd97b)から `proto/kokewm/policy/v1/frozen/tier4.binpb` を作った(45,573 バイト、SHA-256 `266dc366e8daa91c4047a325db51b9700ff65e51b0158a066b1ff96d412e1c05`。作り方は `frozen/README.md`)。**ユーザーの問い A1–A10(F の scout-plan 5 章)の答えの前に作った候補**で、答えが面か表の文を変えれば(A1 と A2 は 1.5 と 1.7 の条件、A3 は面を足す束、A5 と A6 は文、A8 と A9 は予約)R の前にこの文書と `PROTO` を直して作り直す。R の最後の凍結は今のスキーマで作り直してバイトを比べる(M6 の 89256fc3 の形)。表の行の意味はこの候補で変えていない: 4 章の表を実の見本の名に、6.1 に出荷のホストの行を、6.2 に実の試験の名を、7 章に閉じる注を足しただけ。ADR-022 の追記「M7 の段 4(凍結の候補)」がこの文書を指す。
- 状態(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの 2026-11-16 の答え A1–A12、出どころ U。judgment-log 117 章): **凍結**(前は凍結の候補)。答えのうち面か表の文を変えるものを入れた: A9 で `OverviewBody` の 6 を `reserved 6;` にし(段 4 の wire の変更はこれだけ)、`PROTO` から `proto/kokewm/policy/v1/frozen/tier4.binpb` を作り直した(45,579 バイト、SHA-256 `3a8ca5102f633c22357b03dda339c94ad90f0bc9cd10780d69f0d942f0612f7b`。2 回作って同じバイト。候補 `266dc366…412e1c05` との違いは予約の 6 バイトだけ。5 章の注)。表の文: A1 と A2 は 1.5 と 1.7 の日付つきの条件、A11 は `EffectBody.fallback` を決める 1.2 と 1.5 の行、A5 は 4 章の 1 行目、A6 は文言の束(1.3、1.4、3 章の注と `PROTO` の同じ注。意味は変えていない)、A10 は 2 章と 6.1 を出荷の [2, 4] に、7 章の開いた点は答えで閉じた。これから段 4 の面と表の意味は変えず(足すものは段 5)、`tier4.binpb` は `tier1`–`tier3` と同じく作り直さない。
- 略: `PROTO` = `proto/kokewm/policy/v1/policy.proto`、`KP/` = `crates/koke-policy/src/`、`KC/` = `crates/kokewm-core/src/`、`CS/` = `policy/`、`計画` = `docs/design/m7-plan.md`。

## 0. 概要

段 4 は M7 の波 E、S、O、G が作り、M7 のマージで凍結する。足し算だけ(ADR-022 決定 1、5)で、段 2 と段 3 の面と意味の読みは変えない(段 3 の読みは J-5358 で凍った。段 4 の接続にだけ厳しくできる)。段 4 の面は**作ったものだけ**: 削った物(12 の 5: G6 の `ShaderFill`、E3 の一部、fast-switcher の書き直し)の番号は `reserved` にして段 5 へ回す。凍結の候補の後に段 4 の面に足すものが見つかったら、足す前にユーザーに聞く。

c9698c24 で分かった、計画の第 0 版と違う所(この案で直した):

1. **番号は 200 番台に要らない**: 凍った段 3 は `Command` と `Event` の 102–199 を「UI の木の段 4」に予約し、`PROTO` の頭も 100–199 を UI の木のものとする。1–99 の空き(`Command` は 1–19 を使い 20 から、`Event` は 1–13 を使い 14 から)は段 2 と段 3 も使った(`declare_cursor = 19`、`images_evicted = 13`)。UI でない段 4 の命令と事象はそこに置く。段 4 は UI の命令と事象を足さないので、102–199 は予約のまま。
2. **`DeclareShader` は命令でない**: `DeclareImage` と同じ内容のハッシュの置き場で、世代をまたいで持つので `FromPolicy` の枝(7)にする(CS の読み手。J-5420)。SPIR-V は `Commands` の束に乗せない(1 MiB の枠を分ける)。
3. **概観に新しい cause と source を足さない**: 段 3 のホストと Rust の読みは知らない列挙の値で FromPolicy を丸ごと捨て(`BadEnum`)、既定は OVERVIEW と SWITCHER の activation だけを許す。宣言のモードは今の値のどれで聞くかを言い、モードの ID は段 4 の接続だけの任意のフィールド(OV の読み手。J-5392)。
4. **規則の trigger が足りない**: `AnimationTrigger` は CLOSE、MINIMIZE、STATE だけで、開くと群の切り替えはホストの答えでしか選べない。ホストがいない間も既定のパッケージが選べるよう OPEN、GROUP_SWITCH、RESTORE を足す(FX の読み手。J-5380)。
5. **`AnimationSpec` は `UiAnimation.timed` でもある**: そこでは `effect` と `params` を読まない規則なので、`user_effect` も読まないと書く。
6. **段 3 のホストの規則の `Effect` は既定のパッケージの効果に写す**: 組み込みの Rust の効果は関門の後に製品の道から外れる(計画 12 の 6)ので、段 3 のホストの `EFFECT_ZOOM` などは、写しの既定の段の効果のうち `stands_for` がそれのものに写す(2 章)。

## 1. 凍結の表(段 4 で足すもの)

「なければ」は、そのフィールドを送らないときの意味。凍結するのは番号、名前、型、oneof の所属、列挙の値と、この表の意味。「波」は作る波(削ったら `reserved`)。

### 1.1 契約の入口

| 場所 | 番号 | 型 | 意味(なければ) | 波 | 出どころ | 照らし(c9698c24) |
|---|---|---|---|---|---|---|
| `Command.declare_effect` | 20 | `DeclareEffect` | — | E | ADR-032 決定 4 | 空き(`Command.kind` は 1–19、100、101) |
| `Command.declare_simulation` | 21 | `DeclareSimulation` | — | S | 決定 14 | 空き |
| `Command.set_simulation_rules` | 22 | `SetSimulationRules` | — | S | 決定 4、14(J-3463) | 空き |
| `Command.declare_overview` | 23 | `DeclareOverview` | — | O | 決定 15 | 空き |
| `Command.overview` | 24 | `OverviewCommand` | — | O | 決定 15(Custom の後) | 空き |
| `FromPolicy.declare_shader` | 7 | `DeclareShader` | — | G | 決定 5 | 空き(`FromPolicy.msg` は 1–6) |
| `Event.shader_rejected` | 14 | `ShaderRejected` | — | G | 決定 5 | 空き(`Event.kind` は 1–13、100、101) |
| `Event.overview_custom` | 15 | `OverviewCustom` | — | O | 決定 15 | 空き |
| `Welcome.declaration_limits` | 3 | `DeclarationLimits` | 段 3 以下の接続。段 4 の接続ではいつもある | E | ADR-022 決定 3 の足し方、`ui_limits` と同じ | `Welcome` は 1、2 |
| `AnimationSpec.user_effect` | 7 | `EffectId` | 宣言の効果を名指さない(`effect` のまま)。`UiAnimation.timed` では読まない | E | 決定 4 | `AnimationSpec` は 1–6(`params` の oneof 4–6) |
| `Activate.mode` | 4 | `OverviewModeId` | 宣言のモードからでない | O | J-5392 | `Activate` は 1–3 |
| `ActivateGroupRequest.mode` | 4 | `OverviewModeId` | 同上 | O | J-5392 | `ActivateGroupRequest` は 1–3 |
| `UiFill.shader_fill` | 4 | `UiShaderFill` | — | G | 決定 9(J-5499) | `UiFill.kind` は 1–3 |
| `RefusedDeclaration.declared_id` | 7 | uint32 | 段 4 の ID のある宣言でない | E | 決定 16(ID ごとの断り) | `RefusedDeclaration` は 1–6 |
| `RefusedDeclaration.shader` | 8 | bytes(32) | 断った `DeclareShader` の鍵(種類 `SHADER`)か、知らない鍵(理由 `UNKNOWN_SHADER`)。ほかは空(1.5 の断りの道の表。J-5562) | G | 決定 5 | 新 |

- 段 4 で足さないもの: `Hello` と `ToPolicy` は変えない。UI の命令と事象(102–199)、`UiDeclare` の 3(ポリシーの overlay の場所。ユーザーの「デコレーションだけ」の答えのまま予約。J-5373)、`UiContent` の枝、`UiEventKind` の値、`UiInteraction` の値、`GroupSwitchCause` と `ActivationSource` の値、`Commands.continues`。
- `index` の意味は段 3 のまま。`declared_id` は `EffectId`、`SimulationId`、`OverviewModeId` の値(種類は `kind`)。
- 注(2026-11-07、E1K): 作った(効果の行)。`RefusedDeclaration.declared_id` は `optional uint32`(ないことに意味がある。J-3569 と同じ)。`AnimationSpec.user_effect` は `UiAnimation.timed` と `EffectValue.animation` の時間では読まない。`Welcome.declaration_limits` は段 4 の接続にいつも送り、段 3 以下には送らない(`tier::outgoing`)。`revision` は `DeclareEffect` に足さない(J-5633: 効果には revision を読む事象がなく、断りは `declared_id` で ID を名指し、閉じる commit で固める revision は kokeWM の中の世代で足りる。5 は空けておく。`DeclareSimulation` と `DeclareOverview` の分は S と O が決める)。
- 注(2026-11-14、G の KS): 作った(シェーダの行): `FromPolicy.declare_shader = 7`、`Event.shader_rejected = 14`、`UiFill.shader_fill = 4`(oneof `kind`)、`RefusedDeclaration.shader = 8`(bytes)。`RefusedDeclaration.shader` は鍵が 32 B のときだけ名指す(32 B でない鍵の断りは空。長い鍵を返さない。J-7126)。
- 注(2026-11-12、M7 の S3 と S4 の段 1 の作業者 WIRE。判断 J-6411–J-6433): 作った(simulation の行): `Command.declare_simulation = 21`、`Command.set_simulation_rules = 22`。`DeclareSimulation` に `revision` を足さない(指揮の選び (c)、J-6411: J-5633 と同じ理由。断りは `declared_id` が ID を名指し、kokeWM の中の revision は効果と同じ kokeWM 全体の単調な数え(J-6354)で足り、revision を読む事象がない)。`compatibility.rs` が `DeclareSimulation` のフィールドが 1–3 だけなことを見る。
- 注(2026-11-13、M7 の O1 の段 1 の作業者 KO。判断 J-6599–J-6629): 作った(概観の行): `Command.declare_overview = 23`、`Command.overview = 24`、`Event.overview_custom = 15`、`Activate.mode = 4`、`ActivateGroupRequest.mode = 4`。**`DeclareOverview` に `uint32 revision = 5` を足した**(1.7 の注の案の形。概観には revision を読む事象 `OverviewCustom.revision`(ADR-031 の revision の模型、ホストの版)があるので、効果と simulation の「足さない」(J-5633、J-6411)と理由が違う。体があれば 0 でない、体がなければ読まない。4 は空き。J-6599)。`compatibility.rs` が `DeclareOverview` のフィールドが 1、2、3、5 なことを見る。

### 1.2 新しいメッセージ(中間形と効果)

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

- `AnimationTrigger` に足す値と `AnimationSpec` の足しは 1.6 と 1.1。`SetAnimationRules` の形は変えない(段 4 の規則は段 4 の trigger と `user_effect` を持てる)。
- 縁の出力(`DRAWN_*`)は kokeWM が `Rect::from_edges` で作る前に、有限か、right ≥ left かを見て、違えばその窓を休む矩形(即時)に戻す(P0-4 の J-5476)。
- 動かす値の carry: 走っている効果の行き先が変われば、kokeWM は今の値と速度から続ける(計画 4.4)。段 2 の曲線は `Anim::continuing`、ばねは retarget、段の列は最後の段の行き先へ。引き継ぐのは同じ channel で同じ精度の値だけで、始めの形(Fresh / Carry)は速度と別に kokeWM が決める(中断なら速度 0 でも Carry。CX1-2)。
- 開始の文脈(計画 4.4 の表。CX1-1): `SHOWING`、`DURATION`、`ZOOM_FROM`、`SLIDE_GAP`、`TARGET_*`、`OLD_*` は始めの写しだけが読む。曲線は記号でなく `animation_from_trigger` で選ぶ。
- Interaction(CX1-3): `EffectBinding` の channel は同じ場合の `EffectValue` の channel のどれか(なければ `INVALID`)。放しの速度は写した速度(微分の双子は `Map`、`Clamp`、`Rubber` だけ)、lock、VT、取り消しは速度 0。
- 閉じる効果(CX1-13): 閉じる commit で revision、fallback、要る画像を固め、その後はホストも新しい宣言も待たない。fallback の輪と、なくなった資源はその効果を即時に終える。
- 注(2026-11-07、E1K): 作った。表から変えた所: (1) **`EffectBinding` は `UiBinding` を包まず**、`channel = 1`、`source = 2`(`UiInteraction`)、`component = 3`(`UiInputComponent`)、`stages = 4`(`UiStage`、4 まで)にした。`UiBinding.target`(描く的)は効果では channel が代わるので読まないのに、段 3 の読みでは UNSPECIFIED が `BadEnum` になり送り手が意味のない値を入れることになるため(J-5631)。(2) `EffectShader`、`EffectSecond`、`EffectBody.shader = 7`、`EffectOutput` の 9 `SHADER_PARAM`、`IrSymbol` の 6–8 は G、S、O が足す(注だけ)。(3) `fallback` の注は、シェーダが来るまでは CPU の見張りと同時の数の越えのときと読む。(4) 名の形(7 章の 1)は表のとおり列挙。形の検べ(`KP/effect.rs` の頭の表)は koke-policy に置いた: 種類 1–8 で重ならない、原子 8 まで重ならない、場合はちょうど 2^n で印は重ならず 2^n 未満、値 16 まで channel が重ならず利用者の channel は 1 から、段の列 1–32 で待ちと長さが 5,000 ms を越えれば `INVALID`(UI の段のように締めない。1.7 の行のとおり)、曲線と時間の動きは UI と同じ検べと締め、code 64 KiB と入力 64 まで、始めの写しは始めの記号と設定だけ、毎フレームの写しは始めの記号を読まず場合が動かさない値を名指さない、出力は 1 回ずつ、binding は 4 まで、`MOVE` の種類があるときだけ、channel が重ならず**どの場合も**その channel を動かす、源は窓の移動かリサイズ、`reach` は有限で 0–512 に締める、`stands_for` は `default_package` のときだけで UNSPECIFIED と NONE は断る(J-5632、J-5639–J-5641)。4 章の見本 2 の「app の L2 で」の照らし(場合、印、channel、binding)は koke-policy の純粋な検べになり、app(E5)は組の当て方(効果の数 64、断った ID の前の宣言の保持、参照、全体の予算)と知らせを持つ。断りは種類 `EFFECT`、`INVALID`、`index` は束の中の命令の場所、`declared_id` は効果の ID(`effect::EffectChange::told`)。
- 注(2026-11-07、E1K。E2 と E5 の前の道。J-5630): 段 4 の接続の `DeclareEffect` は、形を検べて(違えば上の断りを知らせ)束の効果の変更(`Declared::effects`)に入れるが、app はまだ当てない。最初に効果を宣言した束で kokeWM ごとに 1 回 INFO を書き(`State::effects_not_applied_yet`)、組み込みの効果がそのまま動き、規則の `user_effect` は読まずに `effect` が代わる(`bridge::animation`)。形の正しい宣言は断らない(断りではなく、まだ当てないだけ)。L2 は `app::policy::tests::tier4`。注(2026-11-07、E1 の確かめ): ユーザーがポリシーを FloatingPolicy に預けている間の束(`Decision::Held`)も同じ INFO を書く(前は黙って受けていた)。その間の効果は `Held` にも持たない(戻したときに失う)ので、E5 が写しと一緒に持つ。
- 注(2026-11-07、M7 の round 1 の作業者 E1S。judgment-log 95.5 の J-5649–J-5673): **SDK の書き方**(`policy/Koke.Policy.Sdk/Effects/`。E2 は koke-ir の `Interface` をこれに合わせて作る。J-5650、J-5651): 各 `IrProgram` は入口が 1 つで、始めの写しは `start`(`Phase::Start`)、毎フレームの写しは `frame`(`Phase::Frame`)。どちらも slot を全部 1 回ずつ書く(`Stores::EverySlot`)。slot はどれも f64 で、`start` の slot は場合の**始めの出力の場所**の順(動かす値の順にその from、to、velocity、段の行き先、その後に毎フレームの写しが要る始めの値を記録の順に。同じ値は 1 つの場所)、`frame` の slot は `outputs` の順。入力はどれも f64 で、`inputs` はプログラムが最初に読む順。bool を slot に書くときは 1 か 0、bool の入力(始めの出力の真偽、設定の真偽)は 0 でないこと(`ne`)。始めの記号は `start` だけが読み、毎フレームの写しは要る始めの値を `start_output` で読む。設定の値はどちらのプログラムも `config` で読む(設定だけと定数からの式はどちらでも計算する)。畳みは IEEE で正確な演算と恒等(x·1、1·x、x/1、x − (+0)、x + (−0)、(−0) + x、bool の恒等、定数の条件と同じ両側の select)だけで、`0 + x` も超越関数(sin、cos、tan、exp、atan2、hypot)も畳まず、結果と定数は解き手と同じに subnormal を流す(J-5652)。round 1 の使い捨ての確かめ(`target/m7/r1/E1-logs/irchk`): IR の作業者の koke-ir が見本 `effects-sdk` の 10 のプログラムを受け、解いた出力は fx の `Look::visual` の写しと 6,045 の値で bit で同じ。
- 注(2026-11-09、E2。judgment-log 102.5 の J-6148–J-6165): kokeWM が当てる(fx の `fx::declared`)。`Interface` は上の J-5650 と下の CX2-1 の注のとおり: 始めの入口の slot の数は KIR1 の頭の数で、どれも f64、`watch_slots(0..n)`。毎フレームの入口は全部の slot を 1 回ずつ書き、見張らない(fx が出力を有限か、縁が交わらないかで見て、違えば窓を即時に休む矩形へ)。入力の名は場所(`input i`)で、同じ記号を 2 度読むプログラムも受ける。設定の記号は効果の始めに解く(読み直しの後の始めは新しい値)。`EffectInput` はまだ読まない(閉じる効果の継ぎ目で E3、E4)。`AnimationSpec.user_effect` の遷移は、kokeWM がその ID の効果を持ちその trigger の種類を `kinds` に持つときだけ宣言の効果で、ほかは同じ規則か命令の `effect` のまま。
- 注(2026-11-08、CP-M7-1 の Codex の見直しの CX2-1。作業者 FXE。judgment-log 99.8 の J-5945–J-5947): **始めの入口の見張りは動かす値の場所だけ**。記録の切り分け(`EffectRecorder.Cut`)は毎フレームの写しが要る始めの類の値を、合成の式のまま始めの出力に上げるので、毎フレームの条件の `select` の取らない側にある始めの値(行き先の幅で割る式、0/0 など)も始めの写しが書き、それは ±inf や NaN でありうる(C# の参照は取った側だけを出す。4.3 の表の `select` の行)。E2 の `Interface` は始めの入口を `EntrySpec::new(…).watch_slots(0..n)` で作る: n は動かす値の場所の数(上の順で始めの slot の頭に来る。場合の `EffectValue` の from、to、velocity、段の行き先の最大 + 1)。切った値の非有限は毎フレームの写しに運ばれ、取った側だけが出力の縁の検べ(4.4、上の `DRAWN_*` の行)と毎フレームの見張りに掛かる。毎フレームの費用もゴールデンのプログラムも変わらない(切り分けを始めの葉だけにする案は毎フレームの費用が増え、ゴールデンが全部変わるので採らない)。継ぎ目の試験(`crates/koke-ir/tests/effects_grid/mod.rs`)はこの形で、グリッド(`effects-sdk-grid.txt`)は場合ごとに `driven-places <n>` を持ち、CX2-1 の見本 `untaken`、`untaken-swapped`(SDK の試験の `SampleEffects.cs`)を足した。
- 注(2026-11-11、E4 の作業者 JOIN。契約は変えていない): (1) `REST_*` は効果の始めの休む矩形のまま。効果の途中で窓が動くか大きさを変えれば、kokeWM は毎フレーム縁の出力(`DRAWN_*`)と締める包みを始めの休む矩形から今の休む矩形へ同じ拡大と移しで写し直す(J-6173。指揮の選び (b))。α、回し、`SQUEEZE`、`CROSSFADE` は矩形に依らないので写さず、`TARGET_*` と起点は始めのまま。今の休む矩形の毎フレームの記号は足さない。(2) `effect` が `UNSPECIFIED` で `duration_ms` > 0 の `AnimationSpec` が `user_effect` を名指すとき、その長さと曲線が `DURATION` と `animation_from_trigger` の時間になる(J-6172。params は config.toml のまま)。(3) `SWITCH_DX/DY` は Rust の壁が決める(升 ×(出力の大きさ + 間)、間は規則の `SlideParams` か 20)。`OLD_*` は状態の変化の放しの時に窓が描かれている矩形(crossfade の途中ならその途中の矩形)。
- 注(2026-11-11、E4 の 1 段目の統合。judgment-log 103.5 の J-6265、J-6273。契約は変えていない): (1) 上の写し直しは program が固定の場所(`TARGET_*`、起点、出力)から作った縁も同じ拡大と移しで動かす(squeeze の途中の大きさ変えで行き先がずれる。J-6256)。正確に追うには毎フレームの今の休む矩形の記号が要り、それは契約の変更なので勧めとして記録しただけ(ユーザーの番)。(2) 既定のパッケージの決まり(契約の項目ではない): `stands_for` が SLIDE の効果は見る所を利用者の値 1、2(px。`-SWITCH` から 0 へ)で動かし、壁(見せる窓 0、隠す窓 `-SWITCH`)から引いた分だけ窓を動かす。STATE の CROSSFADE は進みを利用者の値 3(割合)で動かす。Rust が途中の切り替えで見る所をずらす(PARITY。J-6206、J-6222)ときはこの決まりに拠る。
- 注(2026-11-11、E4 の PARITY。契約は変えていない): 上の決まりを fx が `DeclaredEffect::stands_for` で使う。SLIDE に立つ効果の群の切り替えは、見る所を出力で走っている slide の見る所(引き継ぐ窓も新しい窓も)から新しい `SWITCH` だけずらして始め(Carry、速度も)、kokeWM の持つ包みをその分広げる。STATE の CROSSFADE に立つ効果の途中の状態の変化は、利用者の値を引き継がず(進みは 0 から)、`OLD_*` は描いていた矩形、kokeWM は効果の `Crossfade` の出力 c を前の crossfade の混ぜ m から `m + (1 − m) c` に合わせる(組み込みの crossfade の続け方と同じ式)。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの答え A11(CXR3-1、J-7788、J-7911)、勧めの (a)+(b)。出どころ U): 上の塊の `EffectBody.fallback` の注を答えのとおりに直した(`PROTO` も同じ文。wire は変わらない): (a) 効果の始めに、その利用者のシェーダが今描けなければ(Ready でない、パイプラインがまだない、断られた、隔離された、見張りが戻した)、効果はその `EffectBody.fallback` を走らせる(なければ即時)。(b) フレームの予算越えと、走っている効果の途中の隔離は、その同じ効果をシェーダなしで描く(契約の文をそう直した。前の「over its budget」の fallback は (b) に替わる)。CPU の見張りと同時の数の越えの fallback(上の E1K の注の (3))は変えない。1.5 の「シェーダの状態」の注と 1.7 の「利用者のシェーダの描き」の行も同じ。(統合、2026-11-16。judgment-log 117.8 の J-7991)上の塊と `PROTO` の注の文を作業者 EFFECT の実装に合わせ直した: 始めの決めは 1 度、試用が許さないときも描けないと読む、`fallback` も走れなければ即時、ホットリロードでは前に名指した鍵が描けばそれで始まる(J-7229、J-7398)、走りの途中の見張りの戻しも同じ効果をシェーダなしで。`ShaderRejected` の `PROTO` の注も同じ意味に直した。「past the concurrent user effects」(1.7 の「同時の利用者の効果」の行)は前からの文のまま残す(kokeWM の側に数の門はまだない。117.7 の確かめ手の記録)。

### 1.3 新しいメッセージ(simulation)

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

- 入力の記号: `IrSymbol.simulation`(6)は simulation の入口だけが読む(効果の `start` と `frame` の類は使わない)。
- kokeWM の規則(計画 4.5): 1/240 秒の格子(Rust の中の積分の格子)、1 回の上限 61 step、持つ状態 62、静止(0.25 物理 px と 1 px/s を速度の slot で。`velocity_unit` で直す。CX1-7)、`settle_ms` で休む矩形へ飛ばす、非有限で止める、`Reach` で締める(休む矩形からの局所の距離)、CPU の見張りと追いつきの予算(窓をまたぐ上限と見張りの形は計画 4.11。見張りが止めた simulation の窓は休み、その規則は揺れないとして読む。J-5554)。費用の上限は `step` が 4,096 単位、出来事の入口(init、grab、drag、release、resize、scale、jump)がそれぞれ 8,192 単位(1.7。J-5565)。
- 規則の設定の入り(`enabled_by_config`。J-5555): 既定のパッケージの wobbly の規則は `effects.wobbly.enabled` を名指す。config.toml で切れば、ホストがいなくても(写しの既定の段でも)揺れない。
- 注(2026-11-07、M7 の 2 回目の S2、統合で足した。judgment-log 97.6 の J-5759、J-5760、J-5777): SDK の最小の面 `Koke.Policy.Sdk.Simulations` の `WindowSimulation<TState>` はこの節の 8 つの入口を持つ(init、step、grab、release はいつも出し、drag、resize、scale、jump は override したときだけ)。`SimulationInput` の欄は `SimulationSymbol` の順。状態の slot は f64 を先に、次に i32(bool は 0 か 1 の i32)で、SDK が lane の道の名を持つ。koke-ir の `tests/simulation_sdk.rs` はこの節から入口ごとの interface を作ってゴールデンを解く(製品の interface と `DeclareSimulation` は S3)。
- 注(2026-11-12、M7 の S3 と S4 の段 1 の作業者 WIRE。J-6411–J-6433): **この節を作った**(`PROTO`、prost と C# の生成、`KP/contract/simulation.rs`、`KP/simulation.rs`、`KP/wire/convert/simulation.rs`)。`IrSymbol.simulation = 6`。koke-policy の形の検べ(J-6412–J-6417): 効果の start と frame は `simulation` の記号を読まない(`NotAStartInput`、`NotAFrameInput`)。simulation のプログラムは記号と config の数か bool だけを読み、code 64 KiB、入力 64。状態は f64 と i32 で 1024 slot まで。網は position と velocity が 32 ずつ、どれも f64 の slot で 64 が互いに違う(同じ slot は `INVALID`。表の「32 slots each」を細かくした、J-6414)。`velocity_unit` の 0(なし)は 1、有限でないか負は `INVALID`。init、step、grab、release がなければ、網がなければ `INVALID`(wire の誤りでなく断り。`id` と規則の `kind` は wire で要る)。`reach` は非有限で `INVALID`、ほかは 0..=512 に締め、`settle_ms` は 3000 に締める。断りは種類 `SIMULATION`、束の中の場所、`declared_id`。`SetSimulationRules` は丸ごと検べて最初の悪い規則で全体を断る(種類 `SIMULATION_RULE`、規則の場所。256 を越える、app_id が 256 B を越える、`enabled_by_config` が知らない道か bool でないか 256 B を越える)。規則の参照(simulation と効果の ID、効果の `MOVE`、束をまたぐ 8 の数)は app(JOIN)が見る(効果の E5 と同じ、J-6416)。束は `Declared::simulations`(`SimulationChange` の順の列。Reset も入る)で app に渡す。SDK の面(J-6419–J-6422、指揮の選び (e)): 型でない基の `WindowSimulation` の init の性質 `Mesh`(`SimulationMesh(Positions, Velocities) { VelocityUnit }`。状態の欄の名で、訳し手の slot の名 `Positions[i].X` から slot を引く)、`Reach`(既定 512)、`SettleMs`。規則は `SimulationRule.Simulate`、`Effect`、`Nothing`(と `EnabledByConfig`)で、`PolicyBuilder.SimulationRules` が規則の名指す simulation を初めに名指した順に id 1 から宣言し、効果の後に `DeclareSimulation` と `SetSimulationRules` を送る。既定のパッケージの規則(`IDefaultPackage.SimulationRules`)はポリシーの規則の後(ポリシーが同じ型の simulation を名指せば足さない)。既定のパッケージの `Wobbly` は 8 つの入口(drag、release、resize、scale は空、jump は休む位置で錨を保つ)、状態は f64 64 と i32 1(P0-1 の 65 slot)、`velocity_unit` = 1/0.015。
- 注(2026-11-12、M7 の S3 の 1 段目の作業者 SIM。判断 J-6438–J-6461。**表と線は変えていない**): kokeWM の側を作った(`koke_anim::DeclaredSimulation` の検べと `IrSimulation`、fx の窓ごとの選び。m7-plan 6 章の「S3 の状態」)。この節の読み方で決めたこと: (1) 入口ごとの `IrProgram` は、その入口の名の 1 つの入口の KIR1 で、状態の slot は f64 の後に i32、入力はその program の `inputs` の順(S2 のゴールデンと同じ)。格納する f64 は全部見張る(非有限は止め)。(2) `reach` と `settle_ms` は 1.7 のとおり**締める**(断らない)。断るのは数でない `reach`(NaN)だけ。(3) 静止の位置は網の 16 点が休む矩形の 3 分の点(Bézier の面が矩形になる点)。網がそこに着かない simulation は `settle_ms` で休む。(4) 入力の意味: `ANCHOR` は掴んだ点(次の掴みまで動かない。S2 の筋書きと同じ)、`POINTER` は錨を休む矩形の動きだけ運んだ点、`POINTER_VELOCITY` は前の格子点の動きからの論理 px/s(50 ms 動かなければ 0)、`DT` は 1/240、`SCALE` は静止を見るスケール。(5) 強いた休みは状態を全部 init で作り直す(時計の飛ばしと追いつきの越えは `jump` があれば `jump`)。掴まれている窓は、`jump` が走れば掴みをそのまま保ち(錨、ポインタ、ポインタが最後に動いた時刻。`grab` は回さず、新しい蹴りはない。`Wobbly::jump` の「掴みは続く」と同じ)、`init` だけのときは今のポインタで `grab` をもう一度回す(2026-11-13 のユーザーの答え U1、J-6550 でこの言葉に改めた。前は `jump` の後も `grab` を回した)。(6) `velocity_unit` の「なし: 1」は wire の 0 を 1 に読む写し(app、JOIN)で、kokeWM の型は 0 以下を断る。
- 注(2026-11-12、S3、S4 の段 1 の統合。judgment-log 105.5 の J-6477、J-6480。**表と線は変えていない**): wire と koke-policy の側(WIRE)と kokeWM の規則の側(SIM)が両方入った。継ぎ目の試験 `app::policy::tests::tier4::a_simulation_s_caps_and_symbols_are_one_on_both_sides` が、koke-policy の知らせて検べる上限(step 4,096、出来事の入口 8,192、1,024 slot、`reach` 512、`settle_ms` 3000)と koke-anim の `DeclaredSimulation` の上限、契約の `SimulationSymbol` と koke-anim の `SimSymbol` の順が同じことを見る。2 つの検べの重なり: 無限の `reach` は koke-policy が断り(J-6415)、koke-anim の領域の型は NaN だけを断って締める(J-6440)。製品では koke-policy が先に見るので、宣言に届くのは有限の `reach` だけ。`velocity_unit` の 0 を 1 と読むのは koke-policy(J-6415)で、koke-anim は 0 以下を断る(J-6441)。写し(契約 → koke-anim)は JOIN。
- 注(2026-11-12、S3、S4 の段 2 の作業者 JOIN。judgment-log 105.6 の J-6482–J-6512。**表と線は変えていない**): 写しを作った(`KC/app/effects/simulations.rs` の `compile`: `velocity_unit` の 0 は 1、`IrSymbol.simulation` は koke-anim の記号、config の道は窓の simulation の始めに解く値)。この節の読み方で決めたこと: (1) 静止の速度は、閾を `velocity_unit` で模型の単位に直して比べる(`hypot(v) <= (1/scale) × (1/velocity_unit)`。速度の slot を px/s に直す前の形と違い、Compiz の単位で `koke_anim::Wobbly` と bit で同じ。J-6490)。(2) 静まった step で網の position の slot を休む位置に、velocity の slot を 0 に置き直し、ほかの slot(掴まれた網の錨)は保つ(J-6491、J-6426)。(3) 予算か上限を越える追いつきと時計の跳びは `jump`(あれば)、ほかの強いた休みは `init`(J-6493。J-6464 の決め)。(4) 規則の `effect` は、fx が持つ種類 MOVE の宣言の効果を動かしの始めに始める(J-6488)。規則が名指す simulation が組にないか、効果が MOVE で走らないときは断らず、選びで none(J-6483)。
- 注(2026-11-13、O2 と O3 の回の作業者 PHY。ユーザーの答え U1–U3、judgment-log 108.1 の J-6715–J-6717。判断 J-6723–J-6748): (1) **U1(J-6550)**: 注 (5) の言葉を改めた。掴まれている窓の強いた休み(追いつきの越え、時計の跳び)で宣言の `jump` が走れば、kokeWM は `grab` を回さず掴みを保つ(錨、ポインタ、止まりの入力の時刻)。網は休む矩形に置かれ、次の step から掴まれたまま進む。`jump` のない宣言は前のとおり `init` の後に今のポインタで `grab` を回す。既定のパッケージの `Wobbly` は静かな画面で引く途中に止めてから動かしても、時計の跳びや長い止まりの後も、`koke_anim::Wobbly` と bit で同じ(`app::effects::simulations::parity_tests`)。SDK の `WindowSimulation.Jump` の doc も改めた。(2) **U2(CX8-1)**: `SimulationRule` の simulation は動かしと大きさ変えの両方で走る(表と線は変えていない。規則は前から両方の始めに選ばれていた)。大きさ変えの始めに網を掴み、クライアントが取った大きさで置くたびに網へ(`resize` の入口。大きさが同じで位置だけなら `drag`)、終わり(取り消しも)で放す。(3) **U3(J-6424)**: `reach` の上限を 512 から 2,048 論理 px に上げた(この節の `SimulationBody.reach` の注、1.7 の表、koke-policy の `simulation::MAX_REACH`、SDK の `SimulationDeclaration.MaxReach`、koke-anim の `MAX_REACH`)。前の注の「0..=512」「`reach` 512」は 2,048 と読む。既定のパッケージの `Wobbly` の `Reach` は最大の 2,048 で、見本 `simulation-default` を書き直した。N2 の筋書きで締まるのは diagonal を friction 6、spring_k 4 で回したとき(2,383.9 px)だけ。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの答え A6 の文言の束の CX9-2(J-6533–J-6535)。**意味は変えていない**): 上の塊の `SimulationBody` の入口の注(と `PROTO` の同じ注)を、上の SIM の注の (5)、JOIN の注の (3)(J-6493)、PHY の注の (1)(U1、J-6550)と SDK の `WindowSimulation.Jump` の doc のとおりに言い直した: `jump` が回るのは時計の跳びと、上限か CPU の予算を越える追いつきの強いた休みだけで、状態は消さず(kokeWM は状態に何も書かない。休む矩形は変わらないこともある)、掴まれた窓は掴みを保つ(`grab` を回さない)。`jump` がなければ `init` で作り直し、掴まれた窓に `grab` をもう一度回す。ほかの強いた休み(`settle_ms`、非有限)は `init`。前の文は `jump` を強いた休みの 1 つに並べ「(or jump)」で結んでいたので、どの休みがどちらを回すかが読めなかった。

### 1.4 新しいメッセージ(概観のモード)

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

- 入力の記号: `IrSymbol.overview`(7)と `overview_value`(8)は概観の `frame` だけが読む(`OverviewValue.target` は `overview` と設定だけ)。`DeclareOverview` の revision は 1.7 の注。
- 状態機械、終わりの理由、入力の持ち方、lock と VT と pick の順は Rust(計画 4.6)。モードは段 4 の接続でだけ宣言され、写しの既定の段は段 3 のホストのときも使う(2 章)。 注(2026-11-26、judgment-log 142 章の S2。kokeWM の読みで、契約は変えない): 窓の源(`OUTPUT_WINDOWS`、`SHOWN_OUTPUT_WINDOWS`)で `AFTER_MOTION` か `AFTER_MOTION_AND_ANSWER` のモードは、閉じる動きの間にキーボードをクライアントへ返す(取り消しはすぐ、選びはポリシーの答えのとき。注(2026-12-12、judgment-log 151 章の CP3 の段 N。W8-R2#7): `AFTER_MOTION` で閉じる動きが答えより先に終われば、その終わりに、その時フォーカスのある窓へ返す。その間のキーは答えを待つ。切り替えと概観の窓の選びの答えはどのモードでも待つ)。ポインタは閉じ終わるまでモードのもの。閉じる間の自分の入口のキーは同じ開きを戻し(同じ instance ではなく新しい instance)、ほかの開きは閉じるを終えてから開く。group の源のモードは閉じ終わるまでキーを持つ。proto の文と SDK の API は変えない(SDK は `OverviewClosing` の doc だけ)。
- 出力の変化で終わるかと、試用中の印と予算の門は、kokeWM が受けたシーンから導く(view と source の組の全部の描きの道。CX2-9)。lock、VT、ロスト、出力の消えは phase によらず終わる。
- 展開した後の総費用(型紙ごとに `for_each` なら 64 × frame の費用、と `OverviewValue.target` の費用)が 1.7 の上限を越える宣言は `INVALID`(CX2-11)。
- GiveUp、手での退避、FloatingPolicy、段 2 か 3 の Welcome は、開いている宣言のモードを即時に終える(3 章。CX3-5)。
- **入力の Rust の決まり**(抜けの確かめ。計画 4.6。J-5556): paging の寄せと CHOICE(`OverviewPaging`)、hover で選ぶ(`pointer_chooses`)、ポインタの下の窓に解くクリック(`show_under_pointer`)、wheel の刻み(v120/120、なければ 15 px)は kokeWM が決まった形で行い、宣言はそれを選ぶだけ。今の 4 つのモードの入力(cube の放しの `prism.nearest(spin)` と `(shown + face) mod n`、expo の `expo_pointer_moved` と `expo_clicked`、cube の端数の wheel)はこれで言える。
- **設定の兄弟**(J-5555): `background_from_config`、`open_animation_from_config`、`OverviewDrag` の `scale_x_from_config`、`scale_y_from_config`、`snap_animation_from_config`、`OverviewWheel.step_from_config` は、kokeWM の知っている config.toml の道だけ(知らない道か型の違う道は宣言を `INVALID`)。ホストがいなくても config.toml の今の値が効く。
- CPU の見張り(計画 4.11。J-5554): 見張りが止めたモードは開いている回を予算の理由で終え、そのセッションの間は開かない(キーは WARN を 1 回)。
- 注(2026-11-13、O1 の段 1 の作業者 KO。判断 J-6599–J-6629): **この節を作った**(`PROTO`、prost と C# の生成、`KP/contract/overview.rs`、`KP/overview.rs`、`KP/wire/convert/overview.rs`、`CS/Koke.Policy.Sdk/Overview/`、`CS/Koke.Policy.Host/WireMapping.Overview.cs`、訳し手)。表から足した文(どれもなかったときの意味の明記、J-6600): `OverviewBody.drag` と `wheel` は「なければなし」、`OverviewDrag.on_release` は「なければ寄せの後に何もしない」、`snap_animation` は寄せがあるときだけ読み、そのときは要る。`DeclareOverview.revision`(上の 1.1 の注)。wire の誤りにするもの(J-6600、J-6601): モードの ID、`OverviewCommand.mode` と `kind`、`OverviewAction.kind`、`OverviewInput.on`、`OverviewEntry.kind`、`OverviewCustom.mode` と `output`、列挙の UNSPECIFIED(契約の頭の決まり)。体の部分のメッセージ(`entry`、`frame`、`open_animation`、値の `target` と `animation`、入力の `action`)がなければ形の検べの `INVALID`(simulation の J-6414 と同じ)。koke-policy の形の検べ(J-6602): 体の revision 0、入口の鍵と修飾キーと `config_action` の長さ(1–256 B)とボタン(BTN_LEFT、RIGHT、MIDDLE)、型紙 64、入力 64、クリックのノードの場所、step 0 と number 0、ドラッグと wheel の数の有限、`min_y` ≤ `max_y`、`snap` と `period` は 0 より大、寄せの動き、モードの値 8 と項目の値 4、frame は `overview`、`overview_value`(場所はモードと項目の値の数の内)、設定の数か真偽だけ、目標は `overview` と設定だけ、プログラムの code 64 KiB と入力 64、設定の兄弟の種類(背景は色、動きは時間の動き、軸の速さと wheel の刻みは数)。動きは UI の `animation_of` で締める(J-6604)。app(JOIN)が koke-ir と見るもの(J-6603): ノードの出力の場所(`transform` + 9、`tint` + 2、`depth`)がプログラムの出力の内か、frame と目標の費用 8,192、展開の総費用 65,536(SDK の数え方: ノードごとに frame の費用、`for_each` なら 64 倍、と各モードの値の目標、と 64 × 各項目の値の目標)、束をまたぐモードの数 16。frame のプログラムの interface(SCENE との継ぎ目、J-6607–J-6609): 入口 `frame` の 1 つ、出力は全部 f64 で全部を 1 回書き load しない(`Stores::EverySlot`。C# は出力 0 から)、入力は `inputs` の順。`overview_value` はモードの値を場所で、その後に項目の値。`for_each` でないノードの評価は INDEX 0、ITEM は出力の論理の矩形、項目の値 0(SDK の文書。SCENE が確かめる)。目標のプログラムは入口 `target`、出力 1 つ。深さが有限でないときは描かないので、ゴールデンは frame を見張らず目標を見張る。
- 注(2026-11-13、O1 の段 1 の確かめ手 KO-ko。判断 J-6630–J-6635。表と線は変えていない): koke-policy の形の検べに 2 つ足した。`group_cause` は EXPO か CUBE、`window_source` は OVERVIEW か SWITCHER だけ(J-5392 の「今の値のどれで聞くか」。ほかの段 3 の値は `INVALID`。J-6630)、`snap_animation_from_config` は寄せがなくても道を検べる(J-5555 の「知らない道か型の違う道は INVALID」。J-6631)。SDK は送る前に同じ cause と source、契約の列挙の値(源、閉じ方、値の精度、向き。kokeWM は知らない値で FromPolicy を丸ごと捨てる)と、wire の float で有限か(と寄せが 0 より大か)を断る(J-6632)。値の目標は `ItemLeft`–`ItemBottom` も読める(J-6633)。revision は `Curve.Lut` の値も数える(J-6634)。
- 注(2026-11-13、O1 の段 1 の作業者 SCENE。判断 J-6638–J-6658。**契約は変えていない**。Rust の側の読みで、KO と JOIN が合わせる): (1) 概観の program はどれも入口 `frame` が 1 つ(計画 4.3)で、`OverviewValue.target` も入口の名は `frame`、出力は f64 で全部を 1 回ずつ書き、target はちょうど 1 つの出力。`overview_value` は frame だけが読み(target が読めば INVALID)、範囲の外の場所も INVALID。(2) frame は「項目のない回」(`for_each` でない型紙があるとき。INDEX は −1、ITEM_* と項目の動かす値は 0)と項目ごとの回(`for_each` の型紙は 1 つの項目の回の出力を分ける)で回る。COUNT はどの回も項目の数。(3) `OverviewNode` に切りの出力はない: 切りは view から導く(GROUP は出力の矩形、WINDOW と WINDOWS_IN_PLACE は項目の中身の矩形。`for_each` でない WINDOW と WINDOWS_IN_PLACE は描かない)。homography は出力の物理の空間の上(OUTPUT_WIDTH と OUTPUT_HEIGHT が物理なので。ITEM_* は表のとおり論理)。(4) ノードの読む出力(変換、tint、depth)のどれかが非有限、角が `w ≤ ε`、面積なし、背面、写しが逆にできないノードは、そのフレームに描かず当てない。tint は [0, 1] に締める。(5) 展開した後の総費用は「型紙ごとの frame の費用(`for_each` は × 64)+ モードの動かす値の target + 項目の動かす値の target × 64」(項目の値は項目ごとに回るので 64 倍に読んだ。SDK が先に数えるなら同じ式に)。(6) ADR-032 決定 15 の「端は `Rubber`」に当たるフィールドは `OverviewDrag` になく(`min_y`、`max_y` の締めだけ。今の cube の傾き)、Rust の模型は koke-ui の `Stage` の締めと `Rubber` の両方を取れるが、wire からは締めだけ。足すなら段 4 の契約の変更でユーザーの番。
- 注(2026-11-13、O1 の段 1 の統合。judgment-log 107.5 の J-6675、J-6676。**契約は変えていない**): (1) 値の target のプログラムの入口は `target`(KO の SDK、見本、ゴールデンの名。SCENE の注の (1) の `frame` を替えた)、frame のプログラムは `frame`。`app::overview::declared::tests::seam` が koke-ir のゴールデンの 7 つのプログラム(訳した frame 4 つと SDK の target 3 つ)を Rust の検べと解き手で C# の出力に bit で縛る。(2) 項目のない回(と値の target)の INDEX と ITEM の読みは KO の注(INDEX 0、ITEM は出力の論理の矩形)と SCENE の注の (2)(INDEX −1、ITEM_* と項目の値 0)で違い、JOIN が合わせる(勧め: SDK の文書の KO の読み)。(3) 展開した後の総費用の式は両側で同じ(SCENE の注の (5)、KO の注の SDK の数え方)。(4) `Rubber`(SCENE の注の (6)、KO の J-6613)はユーザーの番(judgment-log 付録 A の「O1 の段 1 の開いた点」)。
- 注(2026-11-13、O1 の段 2 の作業者 JOIN。judgment-log 107.6 の J-6678–J-6707。**契約は変えていない**。読みを合わせた): (1) 項目のない回とモードの値の target は INDEX 0、ITEM_* は出力の論理の矩形(KO の注の読み。SCENE の注の (2) を替えた。J-6685)。ITEM_* の空間は出力の論理(原点は出力の左上。J-6686)。(2) `OverviewNode.transform` の homography はノードの単位正方形(その view の座標 0..1)から出力の物理の px へ(SDK の `Homography` の文書の読み。SCENE の注の (3) の「角は切りを homography で写したもの」を替え、kokeWM が切りを単位正方形に置く。J-6706)。`for_each` でない WINDOWS_IN_PLACE は出力の矩形を切りに 1 回描く(J-6707)。(3) **表の案からの読みの狭め**: `OverviewAction.direction` の角(`SnapEdge` の TopLeft、TopRight、BottomLeft、BottomRight)は kokeWM の模型に場所がなく `INVALID`(J-6694。ユーザーの番。勧め: この表に「辺の 4 つだけ」と書き、koke-policy と SDK も送る前に断る)。(4) 束をまたぐモードの数 16、断った体は前の体を保つ、写しの段の `DeclareOverview`(3 章の注)は app が持つ(J-6678、J-6683)。
- 注(2026-11-13、O2 と O3 の段 1 の作業者 DRAW。判断 J-6749–J-6770。**契約は変えていない**。kokeWM の描きの読み): (1) `for_each` でない GROUP(項目がない)は出力の見せている群を描く(群がなければ出力の見えている窓。J-6752)。(2) 窓の源の上の GROUP と群の源の上の WINDOW は、その項目の view がないので描かず当てない(J-6753)。(3) WINDOWS_IN_PLACE は fx の今の強調で描く: いちばん大きな alpha の窓を全部、ほかの窓は残りのいちばん大きな alpha。明るさ、選んだ窓の 1 未満の alpha、項目のないノードの alpha は描きに出ない(J-6754)。(4) GROUP は出力の矩形で、WINDOW は項目の中身(窓の枠の矩形)で切る(J-6706 の切り): 出力からはみ出す窓は群の縮図の中でも切れ、窓の枠の外の影(CSD)は WINDOW の縮図に出ない(今の expo と switcher はどちらも切らない。J-6759、J-6760)。(5) `panels` は GROUP_ROW の面にも縮図の道の GROUP にもパネルを描く(縮図の道は黒なし。今の cube の見た目は `panels = true`。J-6755)。 注(2026-11-26、judgment-log 142 章の S7(142.7)。kokeWM の読みで、契約と proto の文は変えない): (3) を替える(J-6754 を置き換えた): WINDOWS_IN_PLACE は窓ごと: 窓の項目の窓をその項目の WINDOWS_IN_PLACE のノードの一番大きいアルファで元の場所に描き(その窓の popup もそのアルファで。0 なら描かない)、項目でない窓とノードの描かれない項目の窓(ほかの出力の窓も)はそのまま。アルファが 1 の窓が 1 つだけで、ほかの項目がどれも 1 未満で(1 つ以上)、その項目の WINDOW のノードをフレームが描かないとき、その窓を窓たちの前に描く(速い切り替えの選んだ窓。1 つの窓の巡りは何も薄くせず前もない)。フレームが WINDOW のノードを描く項目の窓は、そのカードが絵を持つまで元の場所でそのまま(絵の門。前のフレームの絵で決め、このフレームで絵がなければこのフレームでもそのまま)。明るさと項目のないノードのアルファは描きに出ない(前のまま)。proto の「The live windows where they are, with an alpha each (the fast switcher)」のとおりで、(3) の「残りのいちばん大きな alpha」は J-6754 の狭めだった。(1) の兄弟: 窓の源のモードの GROUP の縮図は各窓をその窓のその場のアルファで描き、0 の窓は描かない(求めない)。 注(2026-11-27、judgment-log 142.10 の S9。kokeWM の読みで、契約と proto の文は変えない): (4) の WINDOW の切りは、描く切りを項目の中身の周りの整数の画素に丸める(1 画素まで広がる。当たりは項目の矩形のまま。142.6 の J-10799)。(3) の前の窓は、モードが WINDOW の template を宣言しないときだけ(フレームがそのカードを描くかによらない)。
- 注(2026-11-13、O3 の段 1 の作業者 INPUT。判断 J-6778–J-6810。**契約の形は変えていない**): (1) **ユーザーの答え U6(J-6694)**: `OverviewAction.direction` の角(TopLeft、TopRight、BottomLeft、BottomRight)は断らず、宣言のモードの模型で斜めに歩む(GroupGrid の枡で行と列を 1 つずつ。1 行の源では動かない)。上の JOIN の注の (3) の「INVALID」を替える。SDK の `OverviewAction.Direction` の文書も同じ。(2) 動作の読み: `step` は巡る、`number` は n 番目(数を越えれば何もしない)、`direction` は場所の隣(なければ留まる)。`show_group` は群の項で、`show_window` は窓の項で選ぶ(違う種類の項では何もしない)。`AFTER_MOTION_AND_ANSWER` の「見せているものの選びは問わない」は群に当てる。(3) Custom: 外に出る求めは 1 つ、待つ間モードは入力を受けない(Escape と開いたバインドは閉じる。保持の修飾キーを離す `release` は待つ間も行い、その選びで求めは失効する。確かめ J-6812)、答えの期限は 100 ms(`Activate` と `ActivateGroup` の問いと同じ)、`choose` は Custom の時の対象で、窓は map されていれば、群はその出力の列か格子にあれば。(4) `OverviewEntry.config_action` は config.toml の `[bindings]` の名で開く鎖に使う(ポリシー自身のモードが既定のパッケージのものより先、`-backward` は元の名にも落ちる)。`config_action` のない `key` の入口は O3 では開かない(O4 で量る)。(5) paging の COUNT は開いたときの項の数のまま(開いている間の変化。J-6800)。(6) U7(J-6613/J-6656): 端は `min_y`/`max_y` の締めだけで、この表は変わらない。
- 注(2026-11-13、O2 と O3 の段 1 の統合。judgment-log 108.1 の J-6720–J-6722。ユーザーの答え。**表は変えていない**): (1) U6(J-6694): `OverviewAction.direction` の角は斜めに歩む(上の JOIN の注の (3) の `INVALID` と「辺の 4 つだけ」の勧めを替えた。INPUT の注の (1))。(2) U7(J-6613/J-6656): `OverviewDrag` は `min_y`/`max_y` の締めだけで `Rubber` は足さない(端の感じは kokeWM の決まり)。(3) U8(J-6599): `DeclareOverview.revision = 5` はこの節の表(1–3)への足しとして保つ(1.1 の注、7 章の注)。(4) 上の DRAW の注と INPUT の注は段 1 の読み。DRAW–INPUT の継ぎ目(開いたモードのフレーム、道の門、描いたフレームの当たり)は段 2 の JOIN が結ぶ。
- 注(2026-11-14、O4 の段 1 の作業者 DEF。judgment-log 109.2 の J-6870–J-6893。**表は変えていない**): 既定のパッケージの 4 つのモード(`CS/Koke.Policy.Defaults/Overview/`、見本 `overview-default`)はこの節の形のまま宣言した。使った読み: (1) 動かす値の目標が有限でなければ値は前の目標へ向かい続ける(計画 4.6 の動かす値、`declared/values.rs`)ので、expo の焦点の目標は開ききっている間(OPEN ≥ 1)NaN にし、今の「開くときと閉じるときだけ動く焦点」を言う(閉じでは高々 1 フレーム遅れて動き出す。J-6873)。見本とゴールデンの参照は有限の目標の時刻だけを持つ。(2) 在る所だけのモード(fast-switcher)は `for_each` と明示の透明な背景(J-6835。SDK の文書。既定の値は変えない)。(3) 論理の大きさは群の項目の ITEM_* か、ITEM_* を目標にしたアニメーションなしのモードの値から読み、物理は OUTPUT_WIDTH との比(J-6883)。(4) `switcher-backward` と `fast-switcher-backward` は別のモードを宣言せず、鎖(O3)が元の名のモードに落ち、Shift+Tab と Shift+Escape の宣言のキーが 1 回入って戻る(J-6882)。(5) 言えない違いの記録(どの値がどれだけいつ)は m7-plan 6 章の O4 の段 1 の状態の (5)(段 2 の parity へ)。契約を変える提案はない。
- 注(2026-11-14、O4 の段 1 の作業者 PAR。judgment-log 109.4 の J-6906–J-6909、J-6912。**表と線は変えていない**。kokeWM の読みの足し): (1) `OVERVIEW_SOURCE_GROUP_GRID` の項の `INDEX` は枡の番号(行ごと、抜けた枡も数える: 行 × `COLUMNS` + 列)で、`CHOICE` と `CHOICE_MOTION` も同じ数(J-6687。抜けのない格子では前と同じ)。同じ枡の群は先に宣言したものが持つ。`number` n は GroupGrid では枡 n − 1(抜けた枡は何もしない)、`direction` は抜けた枡を越えて向きの先の項へ(格子の端の手前では留まる)。上の INPUT の注の (2) の「n 番目」「場所の隣」を GroupGrid について替える。(2) `OverviewPaging` の頁 k は開いたときに選んでいた項から数える(`(原点 + (reversed ? −k : k)) mod COUNT`。GroupRow の原点は項 0 で表のとおり。J-6818)。(3) ポインタの入口が合うモードが 2 つ以上なら、ポリシー自身のものが既定のパッケージのものより先、次に ID の小さい順(`config_action` の鎖と同じ。J-6816)。(4) `config_action` のない `key` の入口は開かない(上の INPUT の注の (4) の「O4 で量る」を閉じた。鍵は `config_action` の名でだけ開き、kokeWM は (id、revision) ごとに WARN 1 回。J-6796)。(5) 在る所だけのモードが出力の変化で続くとき、次に描くまで前のフレームは当たらない(J-6853)。
- 注(2026-11-14、O4 の段 2 の作業者 GRID。judgment-log 109.8 の J-6957、J-6958。**表と線は変えていない**。kokeWM の読みの足し): (1) `OVERVIEW_SYMBOL_CHOICE_MOTION` は、源が窓のモード(`OUTPUT_WINDOWS`、`SHOWN_OUTPUT_WINDOWS`)で開いている間に項が消えると、今の switcher の行(`Row::close_up`、J-1261)のとおりに詰める: 選びとそれより前で消えた項の数だけすぐ戻し、速度はそのまま、そこから開きの動きで選びへ向かい直す(消えた項がすべて選びより後でも、今と同じく新しい動きで向かい直す)。群の源は前のまま(選びが動けばすぐそこへ。群の変化は閉じの間しか会わない)。(2) 開いたバインドのキーは開いた時に 1 回入り(J-6783)、それが選びを動かせば、そこがモードの開いた所で `CHOICE_MOTION` もそこから始まる(今の switcher は巡りの一歩の先で開き、滑らない)。(3)(確かめ手 GRID-grid、judgment-log 109.9 の J-6968。CUBE の J-6983 と同じ読み)源が窓のモードは、開いている間(Opening、Active)に窓が変わる(消える、隠れる、出力を離れる)とすぐ項を集め直し、項が 1 つも残らなければ選びなしで閉じる(今の switcher と fast-switcher の巡りが空になると閉じるのと同じ。項のないモードは開かない、の続き)。 注(2026-11-26、judgment-log 142 章の S3。kokeWM の読みで、表と契約は変えない): 源が窓のモードで `AFTER_MOTION` か `AFTER_MOTION_AND_ANSWER` のものは、選びか取り消しから閉じ終わりまで項をその時の並びで集め直す(ポリシーの上げや閉じる間の上げ、新しい窓で積みが変わっても `OVERVIEW_SYMBOL_INDEX`、`CHOICE`、`COUNT` は動かない。消えた窓は抜けて (1) のとおり詰め、新しい窓は入らない。`ITEM_*` は窓に付いていく)。閉じる途中の戻しは源の並びで集め直す。
- 注(2026-11-14、O4 の段 2 の作業者 CUBE。judgment-log 109.10 の J-6980–J-6983、J-6987。**表と線は変えていない**。kokeWM の読みの足し): (1) `AFTER_MOTION` と `AFTER_MOTION_AND_ANSWER` の「断りは今の所から戻る」: 断りは閉じの動きを断りの時刻から今の所でもう一度始める。OPEN の閉じと断りの戻りは、時間の動きなら止まった所から(`OverviewDrag` の寄せと同じ。ばねは速度を保つ)。断りと取り消しで CHOICE が開いたときの項へ戻るとき、`OverviewPaging` のドラッグの最初の軸もその項の頁(今の値にいちばん近いもの)へ寄せの動きで戻り、押さえていたドラッグは放す(今の cube の断りと Escape)。(2) `OverviewWheel` は開く間と開いている間だけ刻む(閉じる間は捨てる)。(3) 窓の源(`OUTPUT_WINDOWS`、`SHOWN_OUTPUT_WINDOWS`)のモードは、開いている間に項が 1 つも残らなければ選ばずに閉じる(今の switcher の決まり)。(4) 記録: `OverviewDrag.min_y`/`max_y` と `OverviewWheel.min`/`max` は float で、今の f64 の端(π/4、wheel の 10 − 0.1)とは 1 ulp の float ほどずれる(m7-plan 6 章の O4 の段 2 の CUBE の状態の (3))。(5) 確かめ手(judgment-log 109.11 の J-7000): `AFTER_MOTION_AND_ANSWER` の「出力が見せている群は問わない」は、その選びのまま閉じる(開いたときの項へは戻らない)。(6)(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの答え A6 の文言の束の J-7086、J-7005): 閉じが寄せを待つのは表のとおり(`OverviewClosing` の「閉じの動きの後」と (1) の断りと取り消しの寄せの戻り)で、とても遅いポリシーの寄せでは、待ちは寄せの動きの上限(ばねの `MAX_SPRING` 10 秒、段の `MAX_SEGMENT_MS` 5,000 ms)で縛られる。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの答え A9): `OverviewBody` の 6(案の `ends_on_output_change`。CX2-9 で外した)を `reserved 6;` にした(上の塊と `PROTO`。7 章の 12)。段 4 の wire の変更はこれだけ。`OverviewNode` の 6(段 5 の UI のノードのため。J-5557)と違い、後の段も `OverviewBody` の 6 を使わない(`compatibility.rs` の `a_change_that_breaks_a_stage_fails_the_check` が 6 を使うフィールドを落とす)。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの答え A6 の文言の束。**意味は変えていない**): (1) `holds_modifiers`(J-7052、J-7059): 上の塊と `PROTO` の注「修飾を放すと選ぶ」は振る舞いより緩かったので、kokeWM の振る舞い(`open/keys.rs`)と SDK の `OverviewMode.HoldsModifiers` の doc に合わせた: 押さえる間はモードのキーを修飾なしで読み、放しは `OverviewInput` の `release` を宣言したモードだけの入力(switcher はそれで選ぶ)。`release` を宣言しない押さえるモード(既定の expo)は、開きのバインドのキーを自分のキーに取らない(開きの押しは開くだけ。J-7056)。上の GRID の注の (2) の「開いたバインドのキーは開いた時に 1 回入る(J-6783)」は、`release` を宣言する押さえるモードと押さえないモードの読みで、`release` を宣言しない押さえるモードには入らない(J-7059 の狭め)。(2) J-7086 の 1 行は上の CUBE の注の (6)。(3) `snap_animation`(付録 A の「O1 の段 1 の開いた点」の (7)): 前の注の「寄せはどちらか 1 つが要る」は「動きか設定の道のどちらか」とも読めたので、上の KO の注(J-6600)と KO-ko の注(J-6631)のとおりに言い直した(上の塊と `PROTO`): 動きは寄せ(`snap` か `pages`)があるときだけ読み、そのときは設定の道があっても要る。渡された設定の道は寄せがなくても検べる。

### 1.5 新しいメッセージ(シェーダ)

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

- kokeWM は鍵を app で検算する(`sha2`。koke-policy の依存は増やさない。`DeclareImage` と同じ)。
- **シェーダの状態**(CX3-2): 受けた鍵は検査の間も知っている鍵(Absent / Checking / Ready / Rejected、Ready の後にパイプライン待ち)。名指す宣言は受ける。効果が始まるとき(A11、2026-11-16)、そのシェーダが今描ければ(この世代のパイプラインがあり、隔離も見張りの戻しもなく、試用が許す)その効果を、描けなければ宣言の `fallback`(なければ即時)を走らせ、その選びは効果の終わりまで変えない。効果が今名指す鍵が検査中か断られたか隔離のときは、前に名指した鍵が描ければそれで描く(J-7229、J-7398)。断れば `ShaderRejected` を送る。走っている効果の途中の隔離、見張りの戻し、フレームの共通の予算越えは、同じ効果をシェーダなしで描く(`fallback` に替えない)。結果は(接続の世代、鍵)で照らす。
  注(2026-11-16、ユーザーの答え A11(CXR3-1、J-7788、J-7911)、勧めの (a)+(b)。最後の凍結の作業者 FREEZE の注を、統合が作業者 EFFECT と確かめ手 EFFECT-v の実装と確かめに合わせて上の行の文にした。judgment-log 117.8 の J-7991): 前の行は「名指す宣言は受け、Ready までは前の世代のそのシェーダ、なければ fallback。断れば `ShaderRejected` を送り、名指す宣言は fallback のまま」だった。fallback は `EffectBody.fallback`(なければ即時。`fallback` も走れなければ即時で、その先はたどらない)で、効果の始めに 1 度選ぶ(1.2 の塊と注)。「描けない」は始めに分かること(検査中、この世代のパイプラインなし(ロストの後も)、断り、隔離、2 ms の見張りの戻し、試用が許さない)で、フレームごとに決まること(共通の予算、効果の描き方とシェーダの種類の違い、YCbCr の面、利用者の値の数)は同じ効果をシェーダなしで描く。UI の塗りの fallback(下の FILL の注の (5): 透明、予算を越えた描き直しは前の中身)は変えない。
- **写しの形**(CX2-6、CX3-3): 写しは wire の `DeclareShader` と違う形で、元の鍵、ABI、kind、子の出した語、その語の sha256 を持つ(鍵は入力の語のハッシュなので、出力の語では検算が合わない)。読むときは出力の語の sha256、`spirv-val`、純粋な検べだけ(計画 4.7)。効果と `UiShaderFill` の参照、試用中の印、隔離は元の鍵で、出力の語のハッシュはパイプラインの表と blob の鍵だけ。
- 注(2026-11-14、G の 1 回目の段 1 の作業者 CHK と確かめ手。判断 J-7154–J-7191): 検査の側を作った(`KC/app/shaders/`、`KG/spirv_bounds.rs`、`KR/validated_spirv.rs`。app の `DeclareShader` の受けと `ShaderRejected` の送りは DRAW と JOIN)。断りの理由は kokewm-core の `Rejection`(上の `ShaderRejection` と同じ名と番号)で、鍵ごとに覚えるものは `Rejection::kept`(上の表のとおり: `FORM`、`INVALID`、`LOOP`、`LIMIT`、`INTERFACE`、`UNROLL_BUDGET` はセッション、`COMPILE_BUDGET` はディスク(記録は PIPE)、`QUARANTINED` は試用中の印、`NO_TOOLS` と `DRIVER` はセッションの間で次の起動で試し直す)。子の失敗(期限、信号、壊れた答え、返した語の hash の不一致)は `UNROLL_BUDGET` にした(子の時間かメモリの上限の行の広げ)。シェーダの状態は接続ごとの鍵と、セッションの間の検査済みの語と覚える断り(別の接続の同じ鍵はすぐ Ready か同じ断り)。写しの形は `KSHCOPY1`、元の鍵、ABI、kind の番号、出力の語の sha256、語の数、語(`ShaderCopy`。declared_copy への結びは JOIN)。
- 注(2026-11-14、G の 1 回目の段 2 の作業者 DRAW。判断 J-7220–J-7245(確かめ手 J-7246–J-7253)。**契約は変えていない**): app が段 4 の `DeclareShader` を受けるようにした(`KC/app/shaders/declared.rs`)。断りの道の表の 1–2 行目(INVALID、BUDGET)と覚えた断りへのすぐの `ShaderRejected` は表のとおり。置き場の数え(64、16 MiB)は検査中と Ready の鍵だけ(断った鍵は語を持たない)。置き場の検べは覚えた断りより先なので、置き場が満ちた接続で覚えた断りの鍵を送り直すと `BUDGET`(一時。空きのある次の世代では覚えた `ShaderRejected`)。`UNKNOWN_SHADER` は効果の名指しで、この接続で届いていない鍵だけ(検査中と断られた鍵は受ける)。UI の塗りの鍵の名指しは G6。確かめ手(J-7246): この接続で既に断りを告げた鍵の送り直しには、置き場の検べより前に同じ `ShaderRejected` をすぐもう一度送る(上の BUDGET の順は、この接続でまだ受けていない鍵のとき)。
- 注(2026-11-14、G の 2 回目の段 1 の作業者 JOIN。judgment-log 112.1 の J-7314–J-7317。**契約は変えていない**): (1) 覚えた断りは置き場の検べより先に答える(上の DRAW の注の BUDGET の順を改めた。表に書いたとおり。指揮の選び (d) の J-7222)。(2) 検査の子そのものの失敗(壁時計、壊れた答え、返した語の hash の違い)は `UNROLL_BUDGET` と告げるが、その接続の間だけ覚える(次の接続の宣言は検べ直す。J-7188)。道具の上限(`spirv-opt` か `spirv-val` の CPU か AS)はセッションのまま。(3) パイプラインの時の `COMPILE_BUDGET` と `DRIVER` は、検べを通ったシェーダに宣言した鍵の `ShaderRejected` で届く(表のとおり)。(4) 道具は検査の始めに kokeWM の `PATH` の絶対のディレクトリから 1 回解く(なければ `NO_TOOLS`)。(5) 写しの形はそのまま(`ShaderCopy`)で、置き場は写しの段のファイルの隣の `declared/shaders.bin`(4.7、4.8 の案の置き場を分けた)。
- 注(2026-11-15、G の 2 回目の段 1 の統合 1。judgment-log 112.5 の J-7367–J-7369、J-7374。**契約は変えていない**): 製品の道は宣言したシェーダを描く(指揮の選び (b))。TRIAL は契約に触れない(試用中の鍵は kokeWM の中、kokectl の `reply::Effects.shaders` は ADR-020 の面)。表の `QUARANTINED` を答えるのは段 2 の WIRE で、それまで試用中の印での隔離はない。共通の予算(4.7)は指揮の選び (c) の値で koke-render の `UserBudget::PRODUCT` にあり、越えた描きはそのフレームの fallback(契約の断りではない)。オフスクリーンの層の上の利用者の描きは、上の UI の塗りの ABI v1 の「オフスクリーンの層では透明の 1×1」の読みにまだ届かず fallback(J-7313。段 2 の FILL で層のパスに引きを結ぶ)。写しの形は同じ `ShaderCopy` で、置き場が `declared/shaders.bin`(J-7321)。
- 注(2026-11-15、G の 2 回目の段 2 の作業者 FILL。judgment-log 112.8 の J-7404–J-7425。**契約は変えていない**): G6 で案の値を決めた。(1) UI の塗りの ABI v1 は上の表のとおり(`koke_corner` は溜めのテクスチャの中のノードの物理の寸法を覆う、`koke_drawn` は (0, 0, 論理の幅, 高さ)、`koke_state.x` は 1、`p[4]` の足りない分と 192–255 は 0)。溜めは RGBA16F。(2) `animated` の時間は、そのノードの溜めが初めて描かれたフレームの目標の時刻からの秒(J-7407)。(3) `UNKNOWN_SHADER` は届いていない鍵の塗りを持つ `UiDeclare` とスロットの `UiPatch`、種類の違う鍵は `INVALID`(`UiDeclare` とスロットの `UiPatch`)。窓ごとの `UiPatch` は断らない(J-7230、J-7409)。(4) カーソルの木の塗りは受けて透明で描く(J-7149、J-7408)。(5) 1.5 が fallback の塗りを名指さないので、塗りの fallback は透明。予算を越えた描き直しは前の中身を保ち、次のフレームに回る。
- 注(2026-11-15、G の 2 回目の段 2 の FILL の確かめ手。judgment-log 112.9 の J-7426–J-7433。**契約は変えていない**): 上の FILL の注の (2) を改めた: `animated` の時間はノードが見え始めてからの秒で、ノードを最後に描いた出力のフレームがそのノードを描かなかった後にまた見えれば 0 から(4.7 の「見え始めてから」のとおり。J-7428)。溜めの内容の鍵に論理の寸法を足した(`koke_size.zw` と `v_local` はシェーダの入力。物理の寸法が同じで論理の寸法が変われば描き直す。J-7427)。溜めを捨てる 240 フレームはノードの出力のフレームだけを数える(J-7426)。
- 注(2026-11-15、G の 2 回目の段 2 の統合 2。judgment-log 112.10 の J-7434、J-7437。**契約は変えていない**): UI の塗りのシェーダは効果のシェーダと同じ試用中の印(元の鍵)と `PassKind::User` の 2 ms の見張りに従う(見張りが戻せば透明、設定の読み直しか `kokectl effects reset` で戻る)。開いた点: 溜めの鍵(窓、ノード)では尺度の違う 2 つの出力にまたがる窓の溜めがフレームごとに作り直される(J-7430。この表の鍵に触れるのでユーザーか CP-M7-5 の番)、段 4 の写しの UI の部分(J-7416、CP-M7-5)。
- **`ShaderFill` の溜め**(CX2-13): 溜めは(窓、ノードの構造 ID)に結び、内容は(シェーダの鍵、params、物理の寸法、スケール、ABI に渡す状態の語の版と bits)で見分け、時刻は 0。入力が変われば失効させ、作り終えるまで前の塗りか定めた fallback を描く。削除、unmap、ロストで GPU の資源を放す。
- **UI の塗りの ABI v1**(`SHADER_KIND_UI_FILL`。計画 4.7。J-5561。値は案で G2 と G6 が確かめる): kokeWM は塗りをノードの物理の寸法の溜めのテクスチャ(RGBA16F)に描き、Aero の塗りの順で `image_fill` の道(形、角、切り、不透明度)で合わせる(利用者のシェーダは矩形の全部を塗る)。
  - vertex: 組み込みの `plane.vert`(テクスチャの全面。Location 0 の `v_local` はノードの左上からの論理 px)。`check_pair` はこれと照らす。出力は Location 0 の vec4(前乗算)。
  - push(256 B): 0 `Plane`(corner[4]、drawn。80 B)、80 `koke_size`(vec4: 物理の幅、高さ、論理の幅、高さ)、96 `koke_tsx`(vec4: 時間(`animated` ならノードが見え始めてからの秒、でなければ 0)、スケール、0、0)、112 `koke_state`(uvec4: 状態の版 1、bits(bit n−1 = 段 3 の `UiStateAtom` n の真。1 HOVERED – 13 XWAYLAND)、0、0)、128 `p[4]`(`params` の 16 float。足りない分は 0)、192–255 予約(0)。 注(2026-11-27、judgment-log 144.4 の J-11596。**意味は変えていない**): 段 5 の `UiStateAtom` 14 `CAPTURED` は状態の語に入らない(kokeWM は `StateSet::fill_bits` で段 3 の 13 の原子だけを渡す)。
  - binding: 0 はない(あれば `INTERFACE`)。1 は任意の背景の写し(ノードの下の `BackdropEffect::Copy`。bent とオフスクリーンの層では透明の 1×1)。
- **断りの道の表**(計画 4.7。J-5562。1 つの失敗に 1 つの道):

  | 失敗 | 道 | 覚えるか |
  |---|---|---|
  | 語が 960 KiB を越える、4 の倍数でない、`abi` が 1 でない、`kind` が知らない値(koke-policy の読み)、鍵が内容の sha256 と合わない(app) | `DeclarationsRefused`(`SHADER`、`INVALID`、`shader` に鍵) | 覚えない(同じバイトはいつも同じ断り) |
  | 接続のシェーダの数(64)か置き場(16 MiB)を越える(数えるのは今の宣言が名指す鍵、ホストが前の `ResetDeclarations` の後に宣言した鍵、まだ検べている鍵だけ。2026-11-16 の A2)、接続の知る鍵(検べ中、Ready、断った、隔離した)が 1,024 あるときの新しい鍵(2026-11-16 の A1)、検査の待ち(64 件か 16 MiB)が満ちた | `DeclarationsRefused`(`SHADER`、`BUDGET`、`shader` に鍵) | 覚えない。一時の断りで、ホストは次の世代で送り直してよい |
  | 子の前の検べ、型の走査の上限 | `ShaderRejected`(`FORM`) | 鍵ごとにセッションの間 |
  | `spirv-opt` か `spirv-val`、ループ、命令と sample と id、interface | `ShaderRejected`(`INVALID`、`LOOP`、`LIMIT`、`INTERFACE`) | 鍵ごとにセッションの間 |
  | 子の時間かメモリの上限 | `ShaderRejected`(`UNROLL_BUDGET`) | 鍵ごとにセッションの間 |
  | helper の時間かメモリの上限 | `ShaderRejected`(`COMPILE_BUDGET`) | (出力の語の sha256、ドライバの ID)でディスクに(起動をまたぐ。J-5507) |
  | 実行時の SPIRV-Tools がない | `ShaderRejected`(`NO_TOOLS`) | セッションの間。次の起動で試し直す |
  | helper が信号で落ちた | `ShaderRejected`(`DRIVER`) | セッションの間。次の起動で試し直す(試用中の印が隔離にすれば `QUARANTINED`) |
  | 試用中にロストか kokeWM が落ちた | `ShaderRejected`(`QUARANTINED`) | 試用中の印(reset まで) |

  覚えた鍵の送り直しには、子を起こさずすぐ同じ `ShaderRejected` を送る。

  **条件(2026-11-16。ユーザーの答え A1 と A2、どちらも勧めのとおり入れる。出どころ U。実装は最後の凍結の作業者 SHADER と確かめ手、文は統合が実装に合わせた。judgment-log 117 章。**wire は変えていない**)**:
  - A1(CX17-1、J-7499): 1 つの接続が知る鍵(検べ中、Ready、断った、隔離した: 接続が宣言し kokeWM がその接続について覚えている鍵のすべて)は 1,024 まで。1,024 を知る接続の新しい鍵の `DeclareShader` は `DeclarationsRefused`(`SHADER`、`BUDGET`、`shader` に鍵)で、何も変えない(セッションが覚えた断りや隔離の鍵もその接続には新しい鍵)。知っている鍵の送り直しは前のとおり答える。接続が新しくなれば数え直す。
  - A2(J-7498、AU-2): 接続の置き場の 64 と 16 MiB は、今の宣言が名指す鍵(宣言の効果の鍵と、鍵の変わった効果が前に名指した鍵(4.9 の前の世代)、UI の塗りの鍵、走っている効果の鍵)、ホストが前の `ResetDeclarations` の後に宣言した鍵(世代の始めにその束の前に送ったシェーダ: 窓の patch だけが後で名指す塗りも)、まだ検べている鍵だけを数える。段 4 のホストの束の `ResetDeclarations` が通ると、ほかの鍵を接続から忘れる(状態、隔離で預かった語、写しがその接続から取る分)。セッションの検べ済みの語、覚えた断り(道具の上限の `UNROLL_BUDGET` も。J-7188)、隔離は忘れない: 忘れた鍵をまた送ればすぐ Ready か同じ `ShaderRejected`。忘れた鍵を名指す宣言は `UNKNOWN_SHADER`、窓の patch の塗りは fallback(段 4 の SDK は世代ごとに、ポリシーのシェーダを始めに、デコレーションの塗りを名指す宣言か patch の前に送る)。検査の待ち(64 件、16 MiB)は変えない。保存のホットリロードは約 64 回の編集の後に壁に当たらない。
  - どちらも既定のパッケージ(シェーダを宣言しない)に触れない。wire は変えない(`DeclarationLimits` の `shaders` と `shader_store_bytes` の値はそのまま。1,024 は知らせない)。

- 注(2026-11-14、M7 の波 G の round 1 の段 1 の作業者 KS と確かめ手。判断 J-7122–J-7153。**契約は変えていない**): 上の proto を書いたとおりに作った(フィールドの組は `compatibility.rs` が見る)。決めたこと: (1) **知らない kind**: 表の「`kind` が知らない値(koke-policy の読み)」のとおり、koke-policy の読みは `DeclareShader` の知らない `ShaderKind`(と UNSPECIFIED)を `BadEnum` で捨てず、`contract::DeclareShader.kind` に `Err(値)` として持ち、`shader::check` が `DeclarationsRefused(SHADER, INVALID)` で鍵を名指して断る(ほかの段 4 の列挙は今までどおり `BadEnum`。鍵を名指すための唯一の例外。J-7123)。(2) **鍵の検算の場所**: 断りの道の表は「鍵が内容の sha256 と合わない(app)」で、koke-policy は依存を増やさない。そこで `shader::check` は app の digest を trait `KeyDigest` で受け、wire の形の検べ(大きさ、語、ABI、kind、鍵)を 1 か所に置く(app は sha2 を渡すだけ。J-7124)。(3) **接続ごとの数と置き場**(64、16 MiB)と検査の待ちは koke-policy に置かず app(DRAW)が `BUDGET` で断る(`DeclareShader` は束の外のメッセージで、置き場は接続と世代をまたぐ。J-7125)。(4) **効果の利用者の値**: koke-policy は静的な値と場合ごとの `SHADER_PARAM` の数の最大を合わせて 16 まで見る。網の 4 はシェーダの kind を鍵で知る app(DRAW)が見る(SDK は kind を知るので作るときに 4 で断る。J-7127)。`SHADER_PARAM` の出力はシェーダのない効果では `INVALID`、`EffectSecond::Old` は入力が `OLD_AND_NEW` の効果だけ(他は `INVALID`。J-7128)。`SHADER_PARAM` は 1 つの場合で何度も出てよい(「each at most once」の例外。1.2 の注のとおり)。(5) **段 3 の接続の UI**: `UiFill.shader_fill` を持つ `UiDeclare`/`UiPatch` は版 4 の命令(`Command::version`)で、段 3 の接続では kokeWM が丸ごと段の外として断る。C# の `TierGate` は段 3 の接続へその塗りだけを外して送る(1 回ログ。J-7129)。木の見た目の `DeclareCursor`(`CursorLook.tree` も段 3 の型の UI の木)も同じ: 塗りがシェーダなら版 4 の命令で、`TierGate` は段 3 の接続へ塗りを外して送る(確かめ手の J-7149。段 4 でカーソルの木のシェーダの塗りをどう描くか(溜めは窓とノードごと、カーソルは尺度ごとに 1 度描く)は G6 が決める)。
- 注(2026-11-14、G の KS。J-5561 の案を ABI v1 として書いた。**注で、契約の変更ではない**。G6 と CHK の interface の検べが確かめる): **利用者のシェーダの ABI v1 の表**(SDK の `koke/plane.glsl`、`koke/mesh.glsl`、`koke/ui_fill.glsl` と `ShaderAbi`。offset は glslc -O0 の出力を `spirv-dis` で照らした):

  | kind | push(256 B) | binding | 値 |
  |---|---|---|---|
  | `WINDOW_PLANE` | 0 `koke_corner[4]`、64 `koke_drawn`、80 `koke_plane`、96 `koke_radii`、112 `koke_tint`、128 `koke_uv_origin`、136 `koke_uv_s`、144 `koke_uv_t`(ここまで 152 B は `plane.vert` と `plane.frag` の頭)、152–159 揃え、160 `koke_tpsx`(効果が始まってからの秒、予約 0、出力のスケール、予約 0)、176 `koke_size`(窓の層の物理の幅と高さ、論理の幅と高さ。J-7130: 1.5 は面の `koke_size` の中身を決めていなかったので UI の塗りと同じにした)、192 `p[4]` | 0 窓の層かスナップショット(combined image sampler)、1 任意(`EffectShader.second`) | 16 |
  | `WINDOW_MESH` | 0–239 `mesh.vert` の頭(`koke_points_a[4]`、`koke_ndc`、`koke_plane`、`koke_radii`、`koke_tint`、`koke_uv_*`、160 `koke_points_b[4]`、224 kind、228 t、232 margin、236 cells)、240 `p0` | 同上 | 4 |
  | `UI_FILL` | 0 `koke_corner[4]`、64 `koke_drawn`、80 `koke_size`、96 `koke_tsx`、112 `koke_state`(uvec4)、128 `p[4]`、192–255 予約 | 0 なし、1 任意(背景の写し) | 16 |

  どれも入力は location 0 の `v_local`、出力は location 0 の `vec4`(前乗算)。header の関数(`koke_uv`、`koke_time`、`koke_holds`)は R2S の `--inline-entry-points-exhaustive` で中に入る(3 つの見本を R2S に通して呼びとループが 0 なことを見た)。binding 1 は `#define KOKE_SECOND`(UI の塗りは `KOKE_BACKDROP`)のときだけ宣言する。

### 1.6 列挙の値(凍結)

| 列挙 | 足す値 | 段 | 意味 |
|---|---|---|---|
| `AnimationTrigger` | 4 `OPEN`、5 `GROUP_SWITCH`、6 `RESTORE` | 4 | 開く(マップの後の最初の commit)、群の切り替え、最小化から戻す。段 3 以下の接続の規則には現れない |
| `DeclarationKind` | 7 `EFFECT`、8 `SIMULATION`、9 `SIMULATION_RULE`、10 `OVERVIEW`、11 `SHADER` | 4 | `DeclarationsRefused` の種類 |
| `DeclarationRefusal` | 5 `UNKNOWN_SHADER`、6 `UNKNOWN_EFFECT` | 4 | 名指したシェーダか効果を kokeWM が持たない(`shader` か `declared_id`)。`UNKNOWN_SHADER` はこの接続でまだ届いていない鍵だけ(検査中の鍵は知っている。1.5)。ホストは送り直して宣言し直す |
| 新しい列挙 | `EffectSymbol`、`FrameSymbol`、`EffectKind`、`EffectAtom`、`EffectOutput`、`EffectPrecision`、`EffectLook`、`EffectInput`、`EffectSecond`、`SimulationSymbol`、`OverviewSource`、`OverviewClosing`、`OverviewView`、`OverviewSymbol`、`ShaderKind`、`ShaderRejection` | 4 | 1.2–1.5 |

- 足さない値: `GroupSwitchCause`、`ActivationSource`、`UiInteraction`、`UiEventKind`、`UiContent` と `UiDeclare` の枝(1.1 の下)。
- 注(2026-11-07、E1K): 作った: `AnimationTrigger` の 4–6、`DeclarationKind` の 7、`DeclarationRefusal` の 6 と効果の列挙(`EffectSymbol`、`FrameSymbol`、`EffectKind`、`EffectAtom`、`EffectOutput`、`EffectPrecision`、`EffectLook`、`EffectInput`)。`RESTORE` の規則は最小化と同じ組み込みの効果を取る(`transition::Kind::Minimize`)。段 3 以下の接続での段 4 の値(J-5637、J-5638): kokeWM は段 4 の trigger か `user_effect` を持つ `SetAnimationRules`、`user_effect` を持つ遷移の命令を段 4 の命令とし(`Command::version`)、段の外として丸ごと断る(種類ごとに 1 回 WARN、切らない。段 1 の遷移の規則と同じ)。答えの `ManageReply.open` と `ActivateGroupReply.transition` の `user_effect` は外して当てる(1 回 WARN)。段 3 の接続への `DeclarationsRefused` は `EFFECT` の断りを送らず、`declared_id` を外し、`UNKNOWN_EFFECT` を `INVALID` に読み替える。
- 注(2026-11-12、S3 の WIRE): 作った: `DeclarationKind` の 8 `SIMULATION`、9 `SIMULATION_RULE` と `SimulationSymbol`。段 3 以下の接続への `DeclarationsRefused` はそれらの断りを送らない(`tier::outgoing` の種類の版で。足した型だけで済んだ)。
- 注(2026-11-14、G の KS): 作った: `DeclarationKind` の 11 `SHADER`、`DeclarationRefusal` の 5 `UNKNOWN_SHADER`、`ShaderKind`、`ShaderRejection`、`EffectSecond`、`EffectOutput` の 9 `SHADER_PARAM`。段 3 以下の接続への `DeclarationsRefused` は `SHADER` の断りを送らず、鍵(`shader`)を外し、`UNKNOWN_SHADER` を `INVALID` に読み替える(種類と理由の版で。足した型だけで済んだ)。
- 注(2026-11-13、O1 の KO): 作った: `DeclarationKind` の 10 `OVERVIEW` と `OverviewSource`、`OverviewClosing`、`OverviewView`、`OverviewSymbol`。段 3 以下の接続への `DeclarationsRefused` は `OVERVIEW` の断りを送らない(種類の版で)。段 3 の列挙(`GroupSwitchCause`、`ActivationSource`)に値は足していない(J-5392)。
- 注(2026-11-09、M7 の波 E の 1 回目の作業者 E3): OPEN、GROUP_SWITCH、RESTORE の規則を使うようにした。開くは `ManageReply.open` の後、戻すは命令の後に RESTORE、次に MINIMIZE(段 3 のポリシーの MINIMIZE の規則は戻しも動かしてきた。J-6131)、群の切り替えは命令の後、`match` がないかどの app と役割にも当たる規則だけ(群の切り替えは群を丸ごと動かすので窓を絞る規則は選ばない。J-6132)。
- 段 4 の列挙の値は、段 3 の型の中でも(使い回す `UiAnimation` の中など)送り手が段で門をする(段 3 の読み手は知らない値で FromPolicy を丸ごと捨てる)。

### 1.7 上限(案。推論。P0 が測ったものは注)

| もの | 上限 | 越えたら | 出どころ |
|---|---|---|---|
| 効果の数 | 64 | `INVALID` | 推論 |
| 効果の原子 | 8(場合は 2^n) | `INVALID` | M6 の原子と同じ |
| 効果の動かす値 | 16(場合の中で channel が重ならない) | `INVALID` | 推論 |
| 効果の段の列(`EffectSegments`) | 1–32 段、待ちと長さは 5,000 ms まで | `INVALID` | 段 3 の `UiSegment` と同じ(CX1-3) |
| 続く効果の binding | 4(channel は場合の値のどれかで重ならない) | `INVALID` | 推論(CX1-3) |
| 中間形の 1 つのプログラムの code | 64 KiB | `INVALID` | P0-1: 4×4 の wobbly は 10,649 B、16×16 は 170,553 B |
| 入力の記号 | 64 | `INVALID` | 推論 |
| 効果のプログラムの費用 | 4,096 単位(1 単位 ≈ 足し 1 つ。重みは E0 で測る) | `INVALID` | P0-4: 組み込みは最大 52 op。確かめ手: 16,384 op で 31 µs–1.27 ms |
| simulation の状態 | 1024 slot | `INVALID` | 推論 |
| simulation の step の費用 | 4,096 単位 | `INVALID` | P0-1: 4×4 の step 735 命令、8×8 3,002、16×16 12,145(61 step で 1.16 ms) |
| simulation の出来事の入口の費用(init、grab、drag、release、resize、scale、jump のそれぞれ) | 8,192 単位(出来事ごとに 1 回で tick ごとでない) | `INVALID` | 案(抜けの確かめ。J-5565)。P0-1: grab は 4×4 で 463 命令、8×8 1,891、16×16 7,627 |
| simulation の数 | 8 | `INVALID` | 推論 |
| simulation の規則(`SetSimulationRules.rules`) | 256 | `INVALID` | 案(`AnimationRule` の `MAX_RULES` と同じ。J-5565) |
| 概観のモードの数 | 16 | `INVALID` | 推論 |
| 概観の入力(`OverviewBody.inputs`) | 64 | `INVALID` | 案(J-5565) |
| 鍵と設定の道の文字列(`OverviewEntry.key`、`OverviewInput.key`、`OverviewEntry.config_action`、`IrSymbol.config` と `*_from_config` の道) | 256 B(UTF-8) | `INVALID` | 案(koke-policy の `MAX_NAME` と同じ。J-5565) |
| 概観のノードの型紙 | 64、1 つの `for_each` に 64 | `INVALID`、64 を越える項は描かない | 推論(expo は 12 タイル) |
| 概観のプログラムの費用 | 8,192 単位 | `INVALID` | O1 で測る |
| 概観の展開した後の総費用 | 65,536 単位(型紙ごとに `for_each` なら 64 × frame、と動かす値の目標) | `INVALID` | 推論(CX2-11)。O1 で測る |
| 概観の動かす値 | モード 8、項目ごとに 4 | `INVALID` | 推論(CX2-8) |
| `Reach`(効果) | 512 論理 px(kokeWM の持つ始めと終わりの矩形の包みからの足し) | 締める | ADR-032 決定 14 の例。包みは計画 4.4(CX1-4) |
| `Reach`(simulation) | 2,048 論理 px(休む矩形からの局所の距離) | 締める | ADR-032 決定 14 の例。2026-11-13 のユーザーの答え U3(J-6424)で 512 から上げた。2026-11-16 の A4 でそのまま |
| `SimulationMesh.velocity_unit` | 有限で 0 より大きい | `INVALID` | CX1-7 |
| `settle_ms` | 3,000 | 締める | ADR-027 決定 8 |
| SPIR-V の語 | 960 KiB | `DeclarationsRefused`(`SHADER`、`INVALID`)。1.5 の断りの道の表(J-5562。第 1 版の `ShaderRejected(FORM)` は見本 7 と食い違っていた) | 1 MiB の枠の内。P0-2: 2048 回の開きの出力 120 KB |
| 命令(R2S の出力) | 4,096 | `LIMIT` | ADR-032 決定 7 の例。P0-2: 2048 回の fma+sin で 4,288 |
| sample | 16 | `LIMIT` | 同上 |
| id の上限 | 65,536 | `LIMIT` | P0-2(4,194,288 が spirv-val を通る) |
| シェーダの数と置き場 | 64、合わせて 16 MiB(接続ごと。今の宣言が名指す鍵、前の `ResetDeclarations` の後に宣言した鍵、まだ検べている鍵を数え、`ResetDeclarations` はほかの鍵を忘れる。2026-11-16 の A2。1.5 の条件) | `DeclarationsRefused`(`SHADER`、`BUDGET`。一時。J-5562) | 推論 |
| 接続の知るシェーダの鍵(検べ中、Ready、断った、隔離した) | 1,024 | `DeclarationsRefused`(`SHADER`、`BUDGET`)。知らせない | 2026-11-16 のユーザーの答え A1(CX17-1、J-7499) |
| interface の型の走査 | 型 ID ごとにメモ、訪問 4,096、累計の offset は `MAX_PUSH_BYTES`(256)まで | `FORM`(展開する前に) | CX2-1。子と親の両方 |
| 検査の子 | 同時 2、待ち 64 件と 16 MiB、stdout 2 MiB、正規化した語 960 KiB、子そのものの rlimit(AS 256 MiB、CPU 2 秒、core 0。stdin を読む前に。案の 512 MiB を G1 の測りで下げた)、道具には soft を下げて継がせる(AS 192 MiB、CPU 1 秒、core 0。rustix の `setrlimit` と nix の `posix_spawn`。J-5564)、壁時計 2 秒 | 待ちの満ちは `DeclarationsRefused`(`SHADER`、`BUDGET`。一時)、子と道具の上限は `ShaderRejected`(`UNROLL_BUDGET`)(J-5562) | G1 で測った: 実の子の VmPeak 68–70 MiB(debug)、並のシェーダ 1 つ 3.6–8.8 ms、9,307 語で 278 ms。100,000 回の開きは 0.44–0.46 秒で `UNROLL_BUDGET` |
| パイプラインの helper(`kokewm --make-pipeline`。名は案のまま G4 が採った) | 1 つずつ、待ち 16 件。デバイスの前に CPU(soft 10 秒、hard 11 秒)と core 0 の rlimit。AS、DATA、FSIZE の rlimit は使わず、親が 10 ms ごとに VmRSS 1 GiB、CPU 10 秒、答えの大きさ、壁時計 20 秒を見て pidfd で殺す | `ShaderRejected`(`COMPILE_BUDGET`。SIGXCPU のほかの信号の落ちは、SIGKILL も `DRIVER`) | G4 で測って決めた(J-7266–J-7268): anv は AS 1 GiB か DATA 512 MiB の下で mat800 と mat990 の作りに SIGSEGV で落ち、FSIZE でデバイスの開きが止まる。冷えて mat800 11.5 秒と 691 MB、mat990 16.3 秒と 939 MB(どちらも CPU で `COMPILE_BUDGET`。G1 の重みが先に `LIMIT` で断る)、重みの内で最も重い mat215 は 1.30 秒と 133 MB |
| SDK の GLSL の helper(ホストの子の `glslc`) | `-O0` だけ、1 度に 1 つ、`prlimit` で案 AS 512 MiB、CPU 5 秒、core 0、壁時計 10 秒 | SDK の誤り(コンパイルの誤りと同じく前の世代を保つ) | 案(J-5559)。P0-2: `-O0` は 85 MiB |
| ポリシーのホスト | `DOTNET_GCHeapHardLimit` 案 1 GiB(kokeWM の起こし手)、訳し手の構造の予算と取り消しの期限 案 10 秒 | ホストのコンパイルの誤りかホストの落ち(最後に良かった宣言が継ぐ) | 案(J-5558)。S2 で正しいコンパイルの山から決める |
| 同時の利用者の効果 | 8 | fallback | ADR-032 決定 7 の例 |
| 利用者のシェーダの描き(効果と `ShaderFill` で共通) | 描く数、物理の面積、命令 × 面積の重み(値は G0) | そのフレームは、効果は同じ効果をシェーダなしで(2026-11-16 の A11 の (b)。前は fallback)、塗りは前の塗り、作り直しは次のフレームへ | CX2-11 |
| 符号化した `Commands`(Reset と全部の宣言、UI を含む) | 1 MiB(契約の枠) | ホストが投げ、前の世代を保つ | ADR-022 決定 3、`KP/wire/frame.rs`(CX3-10)。個々の上限の和は枠を越える(7 章の 4) |
| 起動の起点の記録 | seat ごとに 32、token と同じ期限 | 古いものから捨てる | 推論(CX1-5) |
| 利用者のシェーダの値 | 効果は動かない `EffectShader.params` と動く `SHADER_PARAM` の出力を合わせて 16 float(面)、4(網)。UI の塗りは `params` の 16 | `INVALID` | ABI v1(push 256 B の `p[4]` と `p0`。J-5563) |
| 段 4 の写し(`<state>/declared/last-good.bin`) | 両方の段で 32 MiB | 既定の段を先に入れ、入らない段は書かず前の写しを保つ。(段の種類、世代)ごとに WARN 1 回 | 案(計画 4.8。J-5565) |
| `ShaderRejected.log` | 4 KiB | 切る | 推論 |

- 注(2026-11-14、G の KS。値は変えていない): `DeclarationLimits` のシェーダの行を作った: `shader_bytes = 4`(983,040)、`shader_instructions = 5`(4,096)、`shader_samples = 6`(16)、`shaders = 13`(64)、`shader_store_bytes = 14`(16,777,216)。`KP/limits.rs` の定数で `limits::announced` が知らせる。語の大きさは koke-policy(`shader::check`)、命令と sample は検査の子(CHK)、数と置き場は app(DRAW)が見る。SDK の GLSL の helper の行は SDK が作った(`glslc -O0`、`prlimit --as=512MiB --cpu=5 --core=0`、壁時計 10 秒、1 度に 1 つ。P0-2 の 100,000 回の見本は -O0 で 0.12 秒、85 MiB、開かない)。利用者のシェーダの値の行は koke-policy が面の 16 まで、SDK が kind ごとに 16 と 4、`ShaderRejected.log` の 4 KiB は `shader::rejected` が文字の境で切る。
- 注(2026-11-13、O2 と O3 の回の作業者 PHY。ユーザーの答え U3、J-6424): `Reach`(simulation)の行を 512 から 2,048 論理 px にした(締めるのは変わらない。U4、J-6440)。効果の `Reach` の行(512。包みからの足し)は変えていない(U3 は simulation の上限)。大きな `reach` は damage を広げうる(網の外接の和。網の描きは `reach` を読まず、網の制御点の外接で縛る)。速い投げで網が 512 px を越える間の damage と描く面は前より大きい(知っている点として記す。測っていない)。
- 注(2026-11-09、E3): 起動の起点の記録を作った(`app::activation::press` の `MAX_PRESSES` = 32、`PRESS_LIFETIME` = `TOKEN_LIFETIME`、seat ごとに古いものから捨てる)。照らしは seat、押しを受けた surface のクライアントと token を求めたクライアント、期限。押し(ボタンが下りた)だけを記すので、離し、キー、フォーカスの serial は何も名指さない。

- `Welcome.declaration_limits` は上の効果、simulation、概観の費用(と展開した後の総費用、simulation の出来事の入口の費用)、SPIR-V の語、命令、sample、同時の数と、**宣言の数と大きさの上限**(効果 64、simulation 8、概観のモード 16、シェーダ 64 と 16 MiB、プログラムの code 64 KiB、プログラムの入力 64、simulation の状態 1024 slot、simulation の規則 256、概観の入力 64)を知らせる(後の kokeWM は上げてよく、段 4 の最初の値より下げない。数と大きさも知らせるので「下げない」がそれらも縛り、ホストは送る前に守れる。J-5565)。原子 8、動かす値 16、段の列 32、binding 4、型紙 64 と項 64 のような形の上限は凍結の表のとおりの決まった値で、知らせない(SDK が作るときに断る)。
- 宣言ごとの費用の上限(この表)と、主のループの 1 フレームの割り当て(計画 4.11。C16 の後に測る)は別のもの(CX1-8、CX3-7)。
- 注(2026-11-13、O1 の段 1 の作業者 SCENE。値は変えていない): 概観の program の費用 8,192 と展開した後の総費用 65,536 は Rust の検べ(`app::overview::declared::check`)が見る(総費用の式は 1.4 の SCENE の注の (5))。release の測り(門でない)は m7-plan 6 章の O の注: 似せた expo、switcher、cube の 1 フレームは中央値 3–14 µs、p99 5–31 µs で、割り当て 150 µs の内。
- 注(2026-11-13、O1 の段 1 の統合。J-6671、J-6675。値は変えていない): 概観の費用 8,192、総費用 65,536、型紙 64、項目 64、値 8 と 4、入力 64 は koke-policy(知らせる値と形の検べ)と kokewm-core(`app::overview::declared::check`)の両方が持ち、`declared::tests::seam` が同じなことを見る。総費用と IR に関わる検べは kokewm-core(指揮の選び (c))、モードの数 16 は束をまたぐので app(JOIN)。
- 注(2026-11-07、E1K。J-5636): `DeclarationLimits` は効果の行だけを作った: `effect_cost = 1`(4,096)、`concurrent_user_effects = 7`(8)、`effects = 10`(64)、`program_bytes = 15`(65,536)、`program_inputs = 16`(64)。値は `KP/limits.rs` の定数で、知らせる値と検べる値は 1 つ(`limits::announced`)。2–6、8、9、11–14、17–19 は S、O、G が足す。費用(4,096)は wire では読むだけで koke-ir が検べ、効果の数(64)は組が束をまたぐので app(E5)が数え、同時の数(8)は app(E2)の fallback の門。
- 注(2026-11-12、S3 の WIRE。J-6429): `DeclarationLimits` の simulation の行を作った: `simulation_step_cost = 2`(4,096)、`simulation_event_cost = 9`(8,192)、`simulations = 11`(8)、`simulation_slots = 17`(1,024)、`simulation_rules = 18`(256)。`KP/limits.rs` の定数で `limits::announced` が知らせる。費用は koke-ir、simulation の数は組が束をまたぐので app(JOIN)、slot と規則の数は koke-policy が見る。見本 12 `welcome-declaration-limits` に足した(`.frames` は C# が書き直した)。注(J-6424): koke_anim の N2 の筋書きでは制御点が休む矩形の外へ WF の値で最大 1,531 px(diagonal)、851 px(unmaximize)出る(`crates/koke-anim/testdata/wobbly-golden.txt` の行)。`Reach` の上限 512 で締めると、この 2 つの筋書きの網は koke_anim(M6)と違って見える(SIM の締め)。上限を上げるのは段 4 の契約の変更でユーザーの番(F の前に聞く勧め)。
- 注(2026-11-13、O1 の KO。J-6602、J-6612): `DeclarationLimits` の概観の行を作った: `overview_cost = 3`(8,192)、`overview_total_cost = 8`(65,536)、`overview_modes = 12`(16)、`overview_inputs = 19`(64)。`KP/limits.rs` の定数で `limits::announced` が知らせる。費用と総費用は koke-ir と app(JOIN)、モードの数は組が束をまたぐので app、入力の数は koke-policy が見る。SDK は型紙 64、入力 64、値 8 と 4、プログラムの費用 8,192 と総費用 65,536、モード 16 を作るときに断る。見本 12 `welcome-declaration-limits` に足した(`.frames` は C# が書き直した)。
- 注(2026-11-12、S3、S4 の段 1 の統合。judgment-log 105 章の J-6424、J-6440、J-6465。**値は変えていない**): `reach` と `settle_ms` は表のとおり締める(断らない。SIM の作業の文は断るとしていたが、表が上)。既定のパッケージの `Wobbly` の `Reach` は最大の 512 で、koke_anim の網は N2 の diagonal(1,531 px)と unmaximize(851 px)でそれを越える(ゴールデン)。JOIN が製品を宣言の simulation に切り替えると、その 2 つの速い引きは M6 より切れて見える。上限を上げるのは段 4 の契約の変更でユーザーの番(付録 A の「S3、S4 の段 1 の開いた点」)。(注: U3、J-6424 で上限と既定の `Wobbly` の `Reach` は 2,048 になった。この節の PHY の注)
- 注(2026-11-12、CP-M7-2 の CX6-1。契約と表の値は変えていない): 効果の数 64 は SDK の側でポリシーの効果と既定のパッケージの効果(ポリシーが自分で渡していない `stands_for` のもの)を合わせて数える。合わせて 64 を越えると `PolicyBuilder.Build` が `EffectException`(自分の効果を減らすか `WithoutDefaultPackage()` を呼ぶよう言う)を投げ、ホストの世代は読み込めず(読み込めない世代として。源は脇に置かず、直した保存を試す: 試験 `EffectWireTests.AGenerationWithNoRoomForTheDefaultPackageDoesNotLoadAndTheOneBeforeGoesOn`)、走る世代が続く。前は既定のパッケージを足さずにログ 1 行で、外していないのに外したのと同じ結果(kokeWM の WARN、写しの既定の段)になった。外すのは `WithoutDefaultPackage()` だけ(12 の 16 の答え (c)、J-5685)。
- 注(2026-11-07、E0 の作業者 IR と確かめ手、統合で足した。judgment-log 95.3 の J-5612、J-5625): 効果、simulation、概観の費用の行の「単位」の重みは E0 が測って決めた(`crates/koke-ir/src/cost.rs`、m7-plan 4.3、`docs/research/evidence/m7-e0/`)。1 単位 ≈ 解き手の足しの鎖 1 つ(2.6–3.0 ns)、重いものは sin、cos、tan 56、rem_euclid 34、atan2 23、exp 21、hypot 10。上限の内の最悪は 4,096 単位で約 18.4 µs、8,192 単位で約 36–37 µs(温まった中央値。負荷 3–6 の下で、静かな時に測り直す)。上限の値(4,096、8,192、65,536)は変えていない。
- 注(2026-11-08、M7 の 3 回目の作業者 JF。judgment-log 98.4 の J-5830、J-5836): KIR1 の hypot は koke-ir の自前のアルゴリズムになり(m7-plan 4.3 の「組み込みの関数」の注。C# の SDK の `SimulationMath.Hypot` と bit で同じ)、その重みは測り直して **12**(前は 10。J-5612 の決まり)。上限の値と上限の内の最悪は変わらない。
- 注(2026-11-07、M7 の 2 回目、統合で足した。judgment-log 97.5 の J-5753、J-5754、97.6 の J-5763、97.8 の J-5788): SDK も同じ重み(`crates/koke-ir/data/kir1-ops.txt`。koke-ir の表と同じことを試験が見る)で費用を数え、効果のプログラムの 4,096 単位を作るときに断る(いちばん費用を使う命令を名指す)。1 単位の命令でも 64 KiB は約 8,000 命令なので、効果のプログラムは `program_bytes` に届く前に費用で断られる。simulation は訳したプログラムを SDK が流し直すときに 64 KiB、入力 64、費用(step 4,096、出来事の入口 8,192)、値の数 16,384 を見る。訳し手の構造の予算(入口ごと)とコンパイル全体の生の命令 262,144 はホストの側の上限で、この表(契約)の行ではない。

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

- revision: `DeclareEffect`、`DeclareSimulation`、`DeclareOverview` に `uint32 revision = 5`(ホストの版。0 でない)を足すかを E1 で決める(`OverviewCustom.revision` と、ID ごとの断りの照らしに使う。M6 の `UiDeclare.revision` と同じ形)。 注(2026-11-16、CP-M7-R の AU-C-4): 閉じた(7 章の 3 の注): 足したのは `DeclareOverview.revision = 5` だけ(ユーザーの J-6722)。

## 2. 段ごとの送り分け(T2 に段 4 の列を足す)

kokeWM の範囲は [2, 4]、ホストは [2, 4](出荷のホスト。J-6272。2026-11-16 のユーザーの答え A10。前の案は [3, 4]、J-5501。ADR-022 決定 4 の行)。

| もの | 段 2 | 段 3 | 段 4 |
|---|---|---|---|
| `Welcome.declaration_limits` | 送らない | 送らない | 送る |
| `Event.shader_rejected`、`Event.overview_custom` | 送らない | 送らない | 送る |
| `Activate.mode`、`ActivateGroupRequest.mode` | 送らない | 送らない | 宣言のモードからなら送る |
| `RefusedDeclaration.declared_id`、`shader`、`DeclarationKind` の 7–11、`DeclarationRefusal` の 5、6 | 送らない | 送らない | 送る |
| ホストの段 4 の命令(20–24)と `FromPolicy.declare_shader` | 送らない。kokeWM は `check::version`(命令)と FromPolicy の読み(シェーダ)で断る(種類ごとに 1 回 WARN、切らない) | 同左 | 送る |
| ホストの規則の段 4 の trigger、`user_effect`、`UiFill.shader_fill` | 送らない(SDK の門)。kokeWM は段の外の値として断る | 同左 | 送る |
| 効果の源 | 段 2 の規則の `Effect` → 写しの既定の段の `stands_for` の効果(なければ非常用の即時。12 の 15)。規則の `AnimationSpec` の長さ、曲線、params はその効果の開始の文脈に写す | 同左 | 宣言の効果。`user_effect` がなければ `effect` を同じく写す |
| 概観のモード | 写しの既定の段のモード(なければ開かない。12 の 15) | 同左 | 宣言のモード |
| simulation(動かす間の揺れ) | 写しの既定の段の `SetSimulationRules` と `DeclareSimulation`(なければ揺れない。12 の 15)。規則の `enabled_by_config` は効く(config.toml の `effects.wobbly.enabled = false` で揺れない)(J-5555) | 同左 | 宣言の規則と simulation(規則を宣言しない段 4 の束は揺れない。既定のパッケージを宣言しない段 4 のホストの扱いは 12 の 16 の答えによる。答えまで勧めの (c): SDK が既定のパッケージを宣言する) |
| Welcome での宣言の組 | 段 4 の組を写しの既定の段に戻す。走っている効果と simulation は静まるまで前のまま。**開いている宣言のモードは `Machine::end` で即時に終え、入力を返し、古い接続の `OverviewCommand` を捨てる**(Custom を段 3 に届けられない。CX3-5)。利用者のシェーダは使わない(置き場は消さない) | 同左 | 組は前のまま(ADR-022 決定 15) |

- C# の `TierGate.VersionOf` は段 4 の命令に 4、`DeclareShader` は `Image()` と同じく `FromPolicy` の読みの門。段 4 を選ばれなかった接続には段 4 の命令と `DeclareShader` を送らず、種類ごとに 1 回ログに書く。SDK の段 4 の規則は、段 3 以下の接続では `user_effect` と段 4 の trigger を外し、`effect`(段 2 の代わり)だけを送る。
- 注(2026-11-07、E1K。J-5629、J-5637): 作った(`DeclareShader` の門は G)。`TierGate.VersionOf` は `DeclareEffect` に 4、段 4 の trigger か `user_effect` を持つ `SetAnimationRules` と `user_effect` を持つ遷移(`Place`、`SetState`、`SetMinimized`、`ActivateGroup`)にも 4。段 2 と 3 の接続では `DeclareEffect` を落とし、規則は段 4 の trigger のものを外して残りの `user_effect` を消し、遷移は `user_effect` だけを消して送る(命令の種類ごとに 1 回ログ)。答え(`ManageReply.open`、`ActivateGroupReply.transition`)も `user_effect` を消す。段 1 の接続は今までどおり(規則は丸ごと落とす)。**段の範囲**: kokeWM は [2, 4](`KP/session.rs`。7 章の 5 の下限 k = 2 は変えない)。ホストは K の分では [2, 3] のまま(`PolicySession.ProtocolVersion` は SDK の分の持ち物で、SDK が効果を宣言できるようになってから 4 に上げる。下限を 3 に上げる案 [3, 4] は M4–M5b の kokeWM との互換を落とすので、F か 7 章の 5 の答えまで 2 のまま)。
- 注(2026-11-14、G の KS): 作った(シェーダの段の門): kokeWM は段 3 以下の接続の `FromPolicy.declare_shader` を `remote.rs` の FromPolicy の読みで種類ごとに 1 回 WARN して捨て(切らない)、`tier::outgoing` は段 3 以下に `ShaderRejected` を送らない。`UiFill.shader_fill` を持つ UI の命令は版 4(`Command::version`)。C# の `TierGate.Shader` は段 4 より前の接続に `DeclareShader` を送らず(1 回ログ)、`TierGate.Hears` は段 4 より前の接続の `ShaderRejected` を読まず、`VersionOf` は塗りのシェーダを持つ `UiDeclare`/`UiPatch` に 4 で、段 3 の接続へはその塗りを外して送る。SDK の `PolicyBuilder` は段 4 より前の接続でシェーダを送らない(1 回ログ)。round 1 の kokeWM は段 4 の `DeclareShader` を「まだ読まない」と 1 回 INFO して捨てる(DRAW が当てる。指揮の選び (d))。
- 注(2026-11-12、S3 の WIRE): `TierGate.VersionOf` は `DeclareSimulation` と `SetSimulationRules` に 4。段 2 と 3 の接続では落とし、種類ごとに 1 回ログ。SDK の `PolicyBuilder` は段 4 より前の接続で simulation の規則を宣言せず(1 回ログ)、既定のパッケージの `Wobbly` も段 4 の接続だけで宣言する(`TierGateTests`、`DefaultWobblyTests`)。kokeWM は段 3 以下の接続のそれらを `Command::version` で段の外として丸ごと断る(種類ごとに 1 回 WARN。`bundle::tests`)。
- 注(2026-11-08、CP-M7-1 の確かめ手 ES-es。judgment-log 99.9 の J-5964): `user_effect` を持つ zone の遷移も段 4 の部分: `TierGate.VersionOf` と kokeWM の `Command::version` は `DeclareSnapZones` の各 zone の遷移の版を数え(`user_effect` があれば 4)、`TierGate` は段 2 と 3 の接続に zone の遷移の `user_effect` を外して送り(命令の種類ごとに 1 回ログ)、kokeWM は段 3 以下の接続の `user_effect` つきの `DeclareSnapZones` を段の外として丸ごと断る(上の E1K の注の遷移の命令と同じ)。前は版 2 の命令のままで、段 3 の接続の zone の `user_effect` が kokeWM に届いていた。凍った段 3 の面(`tier3.binpb`)は変えない。
- 注(2026-11-09、M7 の波 E の 1 回目の作業者 E5): J-5964 は kokeWM の app の L2(`app::policy::tests::tier4::a_snap_zone_naming_a_declared_effect_is_version_4_s`)でも見た。段 4 の選び(J-5950): `transition::by_command` と `by_rules` は宣言の効果の組(`DeclaredEffects`)を受け、組にある ID を名指す spec を `Chosen::Declared` で選び、組にない ID の spec は `user_effect` を外して `effect` で選ぶ(上の「効果の源」の行の段 4 の列)。
- 注(2026-11-11、波 E の 1 回目の統合。judgment-log 102.8 の J-6189、J-6190): 段 4 の選び(J-5950)の `Chosen::Declared` は app で fx の宣言の効果に結んだ。規則か命令の spec が名指す ID をポリシーの組が持ち、fx がそれをコンパイルでき、その trigger の種類を `kinds` に持つときに宣言の効果が回り、ほかは同じ spec の `effect`(Unspecified は config、None は即時)。組は宣言の世代が変わるたびに fx へ渡る(revision は kokeWM が本体から数える。J-5633、J-6179)。表と線は変えていない。
- J-4630 の (1)(2): 段 4 の接続では負の明るさとカーソルの木の窓の文字を `INVALID`(段 3 の接続は凍った読みのまま。J-5502)。 注(2026-11-07、M7 の 2 回目の作業者 JN。judgment-log 97.5 の J-5755、J-5756): 作った(`KP/cursor.rs`。束が `CursorChange::Declare.version` を持つ)。負は `< 0` で、0 は未設定の 1.0、8 を越えるのはクランプのまま。

## 3. 宣言の組と写し

| 出来事 | 段 4 の組 | 写し(`<state>/declared/last-good.bin`) | 走っているもの |
|---|---|---|---|
| `ResetDeclarations` と宣言の束 | 束の後の組(世代ごとに丸ごと)。**当て方**(CX3-1): 束の前の組を持ったまま候補の組を作り、断った ID は束の前の宣言を候補に戻し、省いた ID は忘れ、体なしは明示の忘れ。参照と全体の予算を見てから一度に公開し、予算越えでは束の前の組を保つ。段 3 の UI(`shader_fill` を持つ UI を含む)の Reset は M6 のまま(断れば空) | 当たった後に今の段を書き直す。既定のパッケージの宣言で条件(計画 4.8)を満たし、組として参照が閉じているものは既定の段も。各段はそれだけで戻せる単位(UI の木、名指す画像とシェーダの全部、効果と fallback と規則と simulation の参照先。CX3-4) | 始めた世代のまま(新しい宣言は次の効果から) |
| 保存のホットリロード、短い切断 | 今の段の組 | 変えない | 開いているモードも始めた世代のまま |
| GiveUp、手での退避、FloatingPolicy、段 2 か 3 の Welcome | 既定の段の組(なければ非常用) | 書きの組を凍らせ、変えない | 開いている宣言のモードは即時に終え、入力を返し、古い接続の `OverviewCommand` を捨てる。効果と simulation は静まるまで続ける(CX3-5) |
| ホストの落ちと起動し直しの間 | 今の段の組(なければ既定の段、なければ非常用) | 変えない | 始めた世代のまま |
| kokeWM の起動 | 読む順: 段 4 のファイル → M6 の UI の写し(デコレーションだけ) → 非常用 | — | — |
| 断った宣言 | その ID だけを断り、同じ ID の前の宣言を保つ(上の当て方) | 断ったものは写さない | — |

- ADR-022 決定 15 の「組み込みの既定」は、段 4 の接続では写しの既定の段と読む(段 4 の追記で書く)。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの答え A6 の文言の束(付録 A の「CP-M7-3 の開いた点」の (5))。**意味は変えていない**): 1 行目の「走っているもの: 始めた世代のまま」は効果と開いているモードの読み。simulation は J-6494 のとおり、同じ出どころの内で組が忘れたか体を替えた simulation の窓はすぐ休む(同じ体は同じ revision で続く: 保存のホットリロード)。出どころの切り替え(GiveUp、手での退避と戻し、段 2・3 の Welcome、その後の段 4 の Welcome)とその後の新しい出どころの束では、切り替えの前から走る網は静まるまで続き、引く途中の選びも保つ(3 行目。J-6566、J-6581)。
- 注(2026-11-09、M7 の波 E の 1 回目の作業者 E5): 表の当て方と写しを作った(m7-plan 6 章の「E5 の状態」)。写しの段は `Commands` の枠の列(段ごとに `SetAnimationRules` 1 つ、`DeclareEffect` を ID の順に 1 つずつ)。断った宣言は写さない(写すのは当たった組)。読むときは段ごとに段 4 の束として世界なしでホストの検べを通し、`EffectSet::apply` と参照の閉じ(既定の段は条件も)を見直す。「段 2 か 3 の Welcome」は宣言の効果の組を kokeWM の組(空)にし、効果は写しの既定の段(なければ非常用)から。規則は段 2 の宣言なので残る(段 4 の部分の `user_effect` は組にない ID として選びで落ちる)。
- 注(2026-11-12、CP-M7-2。judgment-log 104.4 の J-6338–J-6344、J-6351、J-6352、J-6366。契約と表は変えていない): 写しの段は、組が参照だけとして持つ効果(規則と命令から選べない fallback の先。m7-plan 4.9)ごとに、効果の後に体なしの `DeclareEffect`(契約の忘れ)を 1 つずつ書く。読むときは体のある効果を 1 つの束、忘れを 2 つ目の束として当てる(形式 1 のまま)。E4 の M7 の読み手はその段を使えない(同じ束で B が UNKNOWN_EFFECT。使える M7 の写しはまだユーザーの機械にない)。写しの読みも束も koke-ir の検べ(fx の `compile`)を通し、koke-ir が断る体を持つ段は使わない(3 章、4 章の 3 の行の振る舞い)。
- 注(2026-11-12、S3、S4 の段 1 の統合。judgment-log 105.5 の J-6480): simulation と simulation の規則はまだ組にも写しにも入らない(kokeWM は形を検べて断りを知らせ、受けたものは段 1 の置き場で落とす。J-6418)。組の当て方(断った ID は束の前の宣言を候補に戻す、束をまたぐ 8 の数)、写しの段(既定の段の `Wobbly` と規則)、「段 2 か 3 の Welcome」と GiveUp の行の simulation の扱いは JOIN が作る(指揮の選び (b)、J-6472)。
- 注(2026-11-12、S3、S4 の段 2 の作業者 JOIN。judgment-log 105.6 の J-6482–J-6512。**表と契約は変えていない**): 表の当て方を simulation と規則に入れた(候補の組、断った ID は束の前の体、省いた ID は忘れ、体なしは忘れて窓は休む、束をまたぐ 8 を越えれば束の前の組と全部 INVALID、一度に公開。J-6482)。写しの段は効果の枠の後に `DeclareSimulation` を ID の順に 1 つずつと `SetSimulationRules` を 1 つ、段が simulation か規則を持つときだけ(形式 1 のまま。持たない段は前と byte で同じ)。既定の段は既定のパッケージの印の simulation と、選びが段に閉じた規則(J-6496)。選びの出どころ: 段 4 のホストが話すか組が simulation か規則を持てばポリシーの組、なければ写しの既定の段(段 2・3 の Welcome、GiveUp、手での退避、まだホストがない)、なければ揺れない。「ホストの落ちと起動し直しの間」の行のとおり、落ちた間はポリシーの最後の組(J-6485)。古い M7 の版(96a03825 まで)は simulation を持つ段を読めず、その段を使わずに WARN して落ち、次の書きで simulation のない写しに置き換える(J-6495)。
- 注(2026-11-13、O1 の段 2 の作業者 JOIN。judgment-log 107.6 の J-6678、J-6681、J-6683、J-6684、J-6697。**表と契約は変えていない**): 表の当て方を概観のモードに入れた(候補の組、断った ID は束の前の体、省いた ID は忘れ、体なしは忘れ、束をまたぐ 16 を越えれば束の前の組と全部 INVALID、一度に公開)。写しの段は simulation の枠の後に `DeclareOverview` を ID の順に 1 つずつ、段がモードを持つときだけ(形式 1 のまま。持たない段は前と byte で同じ)。既定の段は既定のパッケージの印のモードで、ポリシーの組が印のモードを持たない束は前の部分を保つ。古い M7 の版はモードを持つ段を使わない(f775641a とその前は種類のない命令、O1 の段 1 の木は段が持たないメッセージとして断り、もう片方の段か非常用で始め、次の書きでモードのない段に替える。J-6495 と同じ)。「GiveUp、手での退避、段 2 か 3 の Welcome」の行は、モードの組を kokeWM の組(空)にし、モードは写しの既定の段(なければなし)から。開いている宣言のモードを終えるのは O3。

## 4. wire の見本(`proto/kokewm/policy/v1/testdata/tier4/`。Rust と C# が同じに読む)

- 形は段 3 の見本と同じ(`<名前>.json` と、C# の試験が JSON から作る `<名前>.frames`。`KOKE_REGEN=1`。`"version": 3 | 4`、なければ 4)。読み手は Rust の `crates/koke-policy/tests/tier4_fixtures.rs` と C# の `Tier4FixtureTests`(J-5419)。中間形は bytes のまま読む(koke-ir の検べは app の L2 と koke-ir の L0)。

- 注(2026-11-15、F の 2 段目の作業者 FREEZE。凍結の候補): 表を `testdata/tier4/` の実の 17 の見本(F の 1 段目の後。`tier4_fixtures.rs` の `NAMES` と C# の `Tier4FixtureTests` の名の表と同じ)に書き直した。「#」は案の行の番号(1–13)のままで、各行の「中身」「期待」「検べる層」は案の文のまま(行の意味は変えていない)。実の見本が案の文と違う所は「実の見本」の列に書いた(どれも下の作った時の注の記録)。案の名からの対応: 7 `declare-shader` → `shader-sample`、8 `shader-rejected` → `shader-rejected-tier4`、11 `unknown-enum-tier4` → 向きごとの 2 つ(11a、11b。段 3 の見本 11 と同じ形)。14–16 は案になく、作るときに足した見本。「読み手」は edb1c816 で見本の名を読むファイル(`KC/` の下は試験か cfg(test) の読み口)。どの見本も Rust の `crates/koke-policy/tests/tier4_fixtures.rs` と C# の `policy/Koke.Policy.Tests/Tier4FixtureTests.cs` が読み、「書き手」はその `.json` を `KOKE_REGEN=1` で作る C# の試験。

| # | 名前(実のファイル) | 向き | 中身 | 期待(Rust と C#) | 検べる層 | 実の見本 | 読み手(両方の読み手の外) |
|---|---|---|---|---|---|---|---|
| 1 | `effects-default` | from_policy(版 4) | `ResetDeclarations`、既定のパッケージの 6 つの `DeclareEffect`(`stands_for`、channel、開始の文脈の記号つき)。`SetAnimationRules` は宣言しない(trigger への結びは効果の `kinds` と `stands_for`。2026-11-16 のユーザーの答え A5 で文を直した。前は「段 4 の trigger の `SetAnimationRules`」) | 読み、断りなし。C# の既定のパッケージの出力とバイトで同じ | wire(koke-policy)。中間形の検べは koke-ir の L0 | 1 つの枠: `ResetDeclarations`、空の `DeclareGroups`、6 つの `DeclareEffect`(id 1–6 は zoom、zap、squeezimize、fade、slide、crossfade)。**`SetAnimationRules` は入っていない**(J-6201、J-6270)。A5 の答え(2026-11-16、受け入れ)で「中身」の文をこれに合わせた | 書き手 `DefaultEffectsTests`。C#: `DefaultEffectGridTests`、`DefaultWobblyTests`。Rust: koke-ir の `tests/effects_default.rs`、`tests/effects_grid/`、`KC/app/effects/declared/{default_package,parity_tests,tests}.rs`、`KC/app/policy/tests/tier4.rs`、`KC/fx/both_paths.rs` |
| 2 | `effect-cases` | from_policy(版 4) | 原子 2 つと 4 つの場合の効果、2^n でない場合の効果、印の重なる効果、channel の重なる効果、どの値の channel でもない binding | wire は 1 つ目を読み、場合の数と印、channel、binding は app の L2 で `EFFECT`、`INVALID` | wire(列挙と形)、app の L2(場合、印、channel、binding の照らしと断りの知らせ) | 2 つの枠(J-5642) | — |
| 3 | `effect-limits` | from_policy(版 4) | 作り方: code 64 KiB とその +1、記号 64 と 65、動かす値 16 と 17、段の列 32 と 33(wire で見るもの)。費用 4,096 と 4,097 単位(koke-ir で見るもの) | wire: bytes の長さと繰り返しの数の内は受け、外は `INVALID`(Rust と C#)。費用は wire では読むだけで、koke-ir の L0 が 4,097 を断り、app の L2 が `INVALID` の知らせと前の宣言の保持を見る | 枠、bytes の長さ、繰り返しの数、列挙は wire(koke-policy)。KIR の型、費用、記号、slot、動かす値の参照は koke-ir の L0。断りの知らせと前の宣言の保持は app の L2(CX3-11) | `.frames` なし(作り方の `"recipe"`) | C#: `Effects/EffectRecordTests` |
| 4 | `simulation-default` | from_policy(版 4) | 既定のパッケージの `Wobbly` の `DeclareSimulation`(8 つの入口、`velocity_unit`)と `SetSimulationRules` | 読み、断りなし。バイトで同じ | wire。入口の表と中間形は koke-ir の L0 と app の L2 | 1 つの枠の 2 つの命令(id 1。規則はどの窓も、`effects.wobbly.enabled` の間。J-6427) | 書き手 `DefaultWobblyTests`。C#: `DefaultEffectsTests`。Rust: `KC/app/effects/simulations/{default_wobbly,parity_tests}.rs`、`KC/app/mod.rs`、`KC/app/policy/tests/{tier4,tier4_simulations}.rs`、`KC/app/window_layers/bent/gpu_tests.rs`、`KC/fx/meshes/measure.rs` |
| 5 | `overview-default` | from_policy(版 4) | 既定のパッケージの expo、cube、switcher、fast-switcher の `DeclareOverview`(`depth`、動かす値つき) | 読み、断りなし。バイトで同じ | wire。総費用は app の L2 | 1 つの枠と、各モードの C# の参照の値(`"reference"`) | 書き手 `Overview/DefaultOverviewFixtureTests`。C#: `DefaultOverviewFrameTests`、`DefaultEffectsTests`、`DefaultWobblyTests`。Rust: koke-ir の `tests/overview_sdk.rs`、`KC/app/overview/modes/{sample,tests}.rs`、`KC/app/overview/parity/`(expo、cube、switcher、fast-switcher、grid)、`KC/app/overview/product_tests.rs`、`KC/app/policy/tests/{tier4,tier4_overviews}.rs` |
| 6 | `overview-custom` | 両方 | to_policy: `Event.overview_custom`(instance と求めの番号)。from_policy: `OverviewCommand` の close と choose(instance と番号を返す) | 読みの要約が JSON のとおり | wire。1 回だけ当てることは app の L2 | 1 つのファイルに両向きの 4 つの枠(`"direction": "both"`、事象 2 つとそれぞれに答える close と choose。C# は SDK の `Close()`/`Choose()` が次の枠と同じ命令を書くことも見る。J-7580) | — |
| 7 | `shader-sample` | from_policy(版 4) | `declare_shader`(G1 の見本の R2S の前の語)、鍵の合わない `declare_shader`、960 KiB を越える `declare_shader` | 1 つ目を読み(鍵の検算と子は app)、2 つ目は app の L2 が `DeclarationsRefused`(`SHADER`、`INVALID`、`shader` に鍵)、3 つ目は koke-policy で断る(`SHADER`、`INVALID`)。1.7 と 1.5 の断りの道の表と同じ(J-5562) | 大きさは wire、鍵の検算と状態は app の L2 | 6 つの枠: 3 つの種類のシェーダ(SDK の helper が `policy/Koke.Policy.Tests/Shaders/Samples/` の GLSL から作った語)、面のシェーダを名指す効果、UI の塗りのデコレーション、鍵の違いと知らない kind の `DeclarationsRefused(SHADER, INVALID)`。**960 KiB を越える語は見本に入れず**、koke-policy の L0 `shader::tests` が 960 KiB ちょうどと +1 語を見る(J-7132) | 書き手 `Shaders/ShaderFixtureTests`。Rust: `crates/kokewm/tests/check_spirv.rs` |
| 8 | `shader-rejected-tier4` | to_policy | `Event.shader_rejected` を理由ごとに | ホストは SDK の型の断りとして読み、ログに書く | wire | 11 の枠(理由ごとの `ShaderRejected` と鍵つきの断り。J-7133) | — |
| 9 | `ui-shader-fill` | from_policy(版 4) | `UiFill.shader_fill` の `ui_declare`(`animated` の偽と真) | 読み、要約に塗りの種類 | wire | 1 つの枠(根は `animated` 偽で params 4、箱は真。鍵は `shader-sample` の UI_FILL。要約は `"fills"`。J-7581) | — |
| 10 | `tier3-session-tier4` | from_policy、`"version": 3` | 段 3 のセッションの `Commands`(`declare_effect` と `ui_declare`)と `declare_shader` | 段 4 のものは段の外として断り(種類ごとに 1 回 WARN、切らない)、`ui_declare` は当てる | wire(段の門) | 3 つの枠(`declare_shader` の期待は `{"read": "dropped", "needs": 4}`。J-7132) | — |
| 11a | `unknown-enum-from-policy-tier4` | from_policy(版 4) | from_policy: 段 4 の列挙の知らない値 | from_policy は `BadEnum` で丸ごと捨てる | wire | 5 つの枠(J-5642) | — |
| 11b | `unknown-enum-to-policy-tier4` | to_policy | to_policy: 知らない `ShaderRejection` | to_policy は段 3 の見本 11 の規則 | wire | 3 つの枠: 知らない 99 と UNSPECIFIED(両側が丸ごと捨てる。Rust の読みは `BadEnum`、C# のホストは SDK の事象を作らない)、その後の読める `ShaderRejected`(J-7582) | — |
| 12 | `welcome-declaration-limits` | to_policy | 段 4 の Welcome(既定の上限)、上げた上限、段 3 の Welcome(なし) | ホストは上限を読んで自分の宣言を縛る | wire | 3 つの枠(シェーダの上限を含む。J-7133) | C#: `Effects/EffectRecordTests` |
| 13 | `commands-frame-edge` | from_policy(版 4) | 符号化して 1 MiB ちょうどの `Commands` と、その +1 を作るホストの呼び(C# だけ) | 内は読み、外はホストが投げて送らない(前の世代を保つ) | C# の SDK の試験(CX3-10) | `.frames` なし(作り方)。Rust と C# が同じ作り方で同じバイトを作り(SHA-256)、1 MiB ちょうどは読んで 16 の効果を取り、+1 は Rust の encoder と decoder、C# の `FrameWriter` が断る(J-5643) | C#: `Effects/EffectWireTests`(ホストの「投げて前の世代を保つ」) |
| 14 | `declarations-refused-tier4` | to_policy | (案になく足した)`EFFECT` の `INVALID` と規則の `UNKNOWN_EFFECT` を `declared_id` つきで | 読み | wire | 1 つの枠(J-5642) | C#: `Effects/EffectWireTests` |
| 15 | `effects-sdk` | from_policy(版 4) | (案になく足した)P0-4 の 4 つの組み込みの効果(zoom、fade、zap、squeezimize。id 1–4)を SDK の `Build` が記録したもの | Rust は形を受けて断らない(束の効果の変更 4 つ)。C# は SDK の出力とバイトで同じ | wire。中間形は koke-ir の L0 | 1 つの枠(J-5666) | 書き手 `Effects/EffectSampleTests`。C#: `EffectGridTests`、`DefaultEffectGridTests`。Rust: koke-ir の `tests/{effects_sdk,effects_default}.rs`、`tests/effects_grid/`、`KC/app/effects/declared/tests.rs`、`KC/app/policy/tests/{tier4,tier4_shaders}.rs`、`KC/app/headless/gpu_tests/shader_losses.rs`、`KC/app/windows/closing/gpu_tests.rs`、`KC/fx/look/ir_join.rs` |
| 16 | `overview-sample` | from_policy(版 4) | (案になく足した)O1 の見本の 4 つのモード(源の種類に 1 つずつ。既定のパッケージの 4 つではない)と各モードの C# の参照の値(`"reference"`) | Rust は形だけを読み、koke-ir で参照と比べる | wire。frame のプログラムは koke-ir | 1 つの枠(J-6619) | 書き手 `Overview/OverviewFixtureTests`。C#: `DefaultOverviewFixtureTests`、`Samples/Overview/SampleFrames.cs`。Rust: `KC/app/overview/modes/{sample,tests}.rs`、`KC/app/overview_draw/gpu_tests.rs`、`KC/app/policy/tests/{tier4_overview_open,tier4_overviews}.rs` |

- 数(edb1c816): 17 の `.json`、15 の `.frames`(`effect-limits` と `commands-frame-edge` は作り方だけ)。既定のパッケージの開く束(見本 1、4、5 の `.frames`)は 8,270 + 13,212 + 5,566 = 27,048 バイト(1 MiB の枠の約 2.6 %。7 章の 4 の注)。

- 注(2026-11-07、E1K。J-5642、J-5643): 作った見本(7 つ。読み手は `crates/koke-policy/tests/tier4_fixtures.rs` と C# の `Tier4FixtureTests`、`.frames` は C# が `KOKE_REGEN=1` で作る): 2 `effect-cases`、3 `effect-limits`(作り方。費用の 4,096/4,097 は koke-ir の L0)、10 `tier3-session-tier4`(効果の分。`declare_shader` は G)、11 は from_policy の半分 `unknown-enum-from-policy-tier4`(to_policy の `ShaderRejection` は G。段 3 と同じく向きごとに 1 つのファイル)、12 `welcome-declaration-limits`、13 `commands-frame-edge`(Rust と C# が同じ作り方で同じバイトを作り(SHA-256)、1 MiB ちょうどは読んで 16 の効果を取り、+1 は Rust の encoder と decoder、C# の `FrameWriter` が断る。ホストの「投げて前の世代を保つ」は今の `GenerationalPolicy.Fitting` の道で、効果の束での試験は SDK の分)。足した見本: `declarations-refused-tier4`(to_policy。`EFFECT` の `INVALID` と規則の `UNKNOWN_EFFECT` を `declared_id` つきで読む)。見本 1 `effects-default` は既定のパッケージの出力とバイトで同じことを見るので E4 が作る。期待の形は `tier4_fixtures.rs` の頭(`"effects"` に束の効果の変更、`"declared_id"`)。
- 注(2026-11-07、E1S。J-5666): 見本 `effects-sdk` を足した(from_policy、版 4。持ち手 K の規則どおり別の hunk: JSON と `.frames`、`tier4_fixtures.rs` の `NAMES`、`Tier4FixtureTests` の名の表)。P0-4 の 4 つの組み込みの効果(zoom、fade、zap、squeezimize。id 1–4)を SDK の `Build` が記録したもの(`policy/Koke.Policy.Tests/Effects/SampleEffects.cs`。KIR1 の一覧は `Effects/Golden/`)。期待: Rust は形を受けて断らず(束の効果の変更 4 つ)、C# は SDK の出力とバイトで同じ(`EffectSampleTests`。`KOKE_REGEN=1` が JSON と一覧を、`Tier4FixtureTests` が `.frames` を書く)。見本 1 `effects-default`(既定のパッケージ、E4)はこれを元に書ける。見本 13 は SDK の型からも同じバイト(`EffectWireTests`)、ホストの「投げて前の世代を保つ」は効果の束で見た(15 の効果の世代は送り、17 の効果の世代は始めない)。
- 注(2026-11-11、E4 の DEF。J-6201、J-6215): 見本 1 `effects-default` を作った(from_policy、版 4。`tier4_fixtures.rs` の `NAMES` と `the_default_package_is_the_six_built_ins_within_the_contracts_caps`、`Tier4FixtureTests` の名の表)。中身は段 4 の接続が自分の宣言を持たないポリシーで開く束(`ResetDeclarations`、空の `DeclareGroups`、既定のパッケージの 6 つの `DeclareEffect`。id 1–6 は zoom、zap、squeezimize、fade、slide、crossfade)で、C# の `DefaultEffectsTests` がホストの `GenerationalPolicy` の出力から書き(`KOKE_REGEN=1`)、古ければ落ちる。**表の「段 4 の trigger の `SetAnimationRules`」は入れていない**: 既定のパッケージは規則を宣言せず、trigger への結びは効果の `kinds` と `stands_for`(config.toml の `[animations]` と段 2・3 の規則の組み込みを Rust が写す。計画 4.2、J-5381)。規則を宣言すると config.toml の選びを上書きし、ポリシー自身の規則の組とぶつかる。表と線は変えていない。
- 注(2026-11-12、S4 の WIRE。J-6427): 見本 4 `simulation-default` を作った(from_policy、版 4。`tier4_fixtures.rs` の `NAMES` と `the_default_package_s_wobbly_is_one_simulation_of_eight_entries_and_its_rule`、`Tier4FixtureTests` の名の表)。中身は段 4 の接続の開く束の `DeclareSimulation`(既定のパッケージの `Wobbly`、id 1、8 つの入口)と `SetSimulationRules`(どの窓も、`effects.wobbly.enabled` の間)の 2 つだけの `Commands`。C# の `DefaultWobblyTests` がホストの出力から書き(`KOKE_REGEN=1`)、古ければ落ちる。**`effects-default` はバイトで変えない**: その生成の試験は開く束から simulation の命令を除いたものを比べ、`TheOpeningBatchIsEffectsDefaultsCommandsThenSimulationDefaults` が開く束 = `effects-default` の命令 + `simulation-default` の命令を見る(kokeWM の試験が `effects-default` を読む所はそのまま)。Rust の読み手は `simulations` を期待が名指すときだけ比べる(前の見本の期待は変えない)。
- 注(2026-11-13、O1 の KO。J-6619): 見本 `overview-sample` を足した(from_policy、版 4。`tier4_fixtures.rs` の `NAMES` と `the_overview_sample_s_references_name_its_modes_and_their_inputs`、`Tier4FixtureTests` の名の表)。中身は O1 の見本の 4 つのモード(源の種類に 1 つずつ。閉じ方の全部、キーとポインタの入口、頁のドラッグと倍数のドラッグ、wheel、モードと項目の値、Custom、設定の兄弟)の `DeclareOverview` の束で、**既定のパッケージの 4 つ(見本 5 `overview-default`)ではない**(O4)。C# の `OverviewFixtureTests` が SDK の出力から書き(`KOKE_REGEN=1`)、古ければ落ちる。期待に `overviews`(束の概観の変更の要約)を足し、見本の頭に `"reference"`(各モードの frame のプログラムと目標の C# の参照の値。入力は記号の名、`value:N`、`config:PATH`、出力はプログラムの出力の順)を足した。Rust は形だけを読み、JOIN が koke-ir で回して比べる。見本 6 `overview-custom` は O3 の分(作っていない)。
- 注(2026-11-14、G の KS。J-7132、J-7133): 見本を足した: `shader-sample`(from_policy、版 4。見本 7 と 9 の形: 3 つの種類のシェーダを SDK の helper が `KOKE_REGEN=1` で `policy/Koke.Policy.Tests/Shaders/Samples/` の GLSL から作った語、面のシェーダを名指す効果(静的な値 1、`SHADER_PARAM` 1)、UI の塗りのシェーダのデコレーション、鍵の違いと知らない kind の 2 つの `DeclarationsRefused(SHADER, INVALID)`。C# の `ShaderFixtureTests` が書き、古ければ落ちる。2 回作って同じバイト)と `shader-rejected-tier4`(to_policy。見本 8: 理由ごとの `ShaderRejected` と鍵つきの断り)。見本 10 `tier3-session-tier4` に `declare_shader` の枠を足した(段 3 では捨てる。期待は `{"read": "dropped", "needs": 4}`)。見本 12 にシェーダの上限を足した。**見本 7 の 960 KiB を越える語は見本に入れない**(JSON で 1.3 MB になる。koke-policy の L0 `shader::tests` が 960 KiB ちょうどと +1 語を見る)。見本 11 の to_policy の知らない `ShaderRejection` も見本に入れず、C# の試験(`ToSdk` が null)と Rust の読みの `BadEnum` で見る。期待の形は `tier4_fixtures.rs` の頭。Rust の読み手は鍵を sha2 で照らすので、C# の `Shader.Key` と koke-policy の検算が同じことも見本が見る。
- 注(2026-11-11、E4 の 1 段目の統合。judgment-log 103.5 の J-6270): 見本 1 に規則を入れない DEF の判断(J-6201)を統合が受けた(確かめ手も J-6223 で同じ。出どころ A でユーザーが覆せる)。表と線は変えない。Rust が config.toml の `[animations]` の選びと段 2・3 の規則の組み込みを `stands_for` で既定の効果に写す所は PARITY(J-6260)。

## 5. 凍結と互換の試験(F)

- `proto/kokewm/policy/v1/frozen/tier4.binpb`(段 4 の凍結の候補。作り方は同じディレクトリの `README.md`)。最後の凍結までに段 4 の面を変えたときだけ作り直す。
- `crates/koke-policy/tests/compatibility.rs`: 凍った段 1–4 の全部が今のスキーマに同じ形であること、段 4 の記録が段 3 の記録を全部持つこと(`Command` と `Event` の 102–199 は予約のまま)、段 4 の入口の番号と名、段 4 の写しのスキーマで壊す変更が落ちること、互換の行列(6.1)。
- C# の `Tier4FixtureTests` と Rust の `tier4_fixtures.rs` が 4 章の見本を同じに読む。
- 注(2026-11-15、F の 2 段目の作業者 FREEZE): 作った。`tier4.binpb` は今の `PROTO` から README の作り方で作った候補(45,573 バイト、SHA-256 `266dc366…412e1c05`。2 回作って同じバイト。同じ作り方で `tier3.binpb` の元のスキーマ 89256fc3 から作り直すと `tier3.binpb` とバイトまで同じ)。ユーザーの問い A1–A10 の答えの前の候補で、答えが面を変えれば作り直す。**R の最後の凍結は今のスキーマで作り直してバイトを比べる**(M6 の 89256fc3 の形。上の「変えたときだけ作り直す」に足す手順)。`compatibility.rs`: `the_frozen_stages_are_in_the_schema_unchanged` に `tier4`、`the_fourth_stage_keeps_the_third`(段 3 の記録の全部と `Command`、`Event` の 102–199 の予約が段 4 の記録に残る)、`the_fourth_stage_holds_its_entries`(表の段 4 の入口と値(`STAGE4_FIELDS`、`STAGE4_VALUES`)がどれも記録にあり、段 3 のメッセージと列挙に段 4 が足したものは表のものだけ)、`a_change_that_breaks_a_stage_fails_the_check` に段 4 の壊す変更 3 つ(`declare_effect = 20` を消す、`SHADER_REJECTION_QUARANTINED` の番号を替える、`DeclareOverview.revision` を oneof に移す)と通る追加 1 つ(`ShaderRejection` の 11)。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。judgment-log 117 章): **最後の凍結**。A9 の `reserved 6;` で記録のバイトが変わるので、今の `PROTO` から README の作り方(`capped.sh --mem 4G --timeout 300` の下の `protoc` 36.1)で `tier4.binpb` を作り直して入れた(45,579 バイト、SHA-256 `3a8ca5102f633c22357b03dda339c94ad90f0bc9cd10780d69f0d942f0612f7b`。2 回作って同じバイト。同じ作り方で 2125750e の `PROTO` から作ると候補 `266dc366…412e1c05` とバイトまで同じなので、違いは予約だけ)。`compatibility.rs`: 凍った予約の番号を新しいフィールドが取ってよいのは、段が後の段のために取っておいた番号(`KEPT_FOR_LATER`: `Command` と `Event` の 100–199、`UiDeclare` の 3、`OverviewNode` の 6)だけになり、ほかの予約の番号は予約のまま(前は予約のどの番号もフィールドが取れば通った)。段 4 の壊す変更に `OverviewBody` の 6 を使うフィールドを足し(段 4 の記録が落とす)、`the_fourth_stage_retires_the_overview_body_s_6` が記録の予約を、`the_fourth_stage_s_entries_are_the_freeze_table_s` が今のスキーマの予約を見る。`tier1`–`tier3` と段 3 の試験は変えていない(厳しくした検べの下でも今のスキーマと段 2–4 の記録は通る)。これからは作り直さない。

## 6. 互換の行列(F。T6 に M7 の列を足す)

### 6.1 段の選び

| ホスト(Hello) \ kokeWM | M6([2, 3]) | M7([2, 4]) |
|---|---|---|
| M4–M5b(2、1) | 2 | 2 |
| M6(3、2) | 3 | 3 |
| M7 の出荷(4、2) | 3(行列の (ii)) | 4 |
| 段 4 だけ(4、4) | 断る | 4 |

- 注(2026-11-15、F の 2 段目の作業者 FREEZE): 試験した Hello は (4, 3) と出荷の (4, 2) の両方(`compatibility.rs` の `every_host_and_kokewm_of_m2_to_m7_talk_at_the_highest_stage_they_share`。J-7583)。出荷のホストは `PolicySession` の `ProtocolVersion = 4, MinProtocolVersion = 2`(J-6272)で、上の 2 つの列ではどちらの行も同じ段を選ぶ(違うのは M4–M5b の kokeWM([1, 2])とで、(4, 2) は 2、(4, 3) は断られる)。**表の (4, 3) の行と 2 章の「ホストは [3, 4]」を (4, 2) と [2, 4] にするかはユーザーの問い A10(開いたまま。7 章の 5)**。勧め: 出荷の [2, 4] のまま、表をそれに合わせる([3, 4] にすると `nested_tier3_host_on_tier2_compositor` が壊れる)。答えまで両方の行を試験で留める。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの答え A10、勧めのとおり): ホストは出荷の [2, 4] のまま。表の (4, 3) の行を外し、出荷の (4, 2) を M7 のホストの行にした(2 章も [2, 4])。試験は (4, 3) の Hello も今のまま留める(上の 2 列ではどちらも (4, 2) と同じ段を選ぶ)。

### 6.2 行列の e2e と L2

| 行 | 試験(案) | 層 | 実の試験(edb1c816 と F の 2 段目) |
|---|---|---|---|
| (i) 段 3 のホスト(M6 の SDK)× M7 の合成器 | `nested_stages::nested_tier3_host_on_tier4_compositor`(効果は写しの既定の段の `stands_for`、概観は既定の段のモード)。**state の始めごと**(CX3-8): 空、M6 の写しだけ、正常な段 4、壊れた段 4、既定の段を欠く段 4。効果の値(`VisualState`)と概観の開閉まで見る。空と M6 の写しだけの期待は 12 の 15 の答え (a)(J-5684): 効果は即時、揺れない、概観は開かない | e2e と L2 | L2: `app::policy::tests::tier4_matrix::the_matrix_on_{an_empty_state_directory, the_m6_copy_alone, a_healthy_stage_4_copy, a_broken_stage_4_copy, a_stage_4_copy_without_its_default_tier}` の段 3 の列(F の 1 段目の MATRIX)。e2e `nested_stages_tier4::nested_tier3_host_on_tier4_compositor`(F の 2 段目の E2EM。full。段 3 に抑えた出荷のホストで、state の始めは空、M6 の写しだけ、正常な段 4、壊れた段 4 の 4 つ。既定の段を欠く始めは L2 が受け持つ) |
| (ii) M7 のホスト × 段 3 の合成器(M6 の凍結の木 d9b18c3d のビルド) | `nested_stages::nested_tier4_host_on_tier3_compositor`(`scripts/tier3-subject.sh` が `git archive` でオフラインにビルド) | e2e(全部の段の `#[ignore]`) | `scripts/tier3-subject.sh` は F の 1 段目の MOVE が作った(ユーザーの m3 の c9698c24 をビルドする。d9b18c3d はその祖先)。e2e `nested_stages_tier4::nested_tier4_host_on_tier3_compositor`(F の 2 段目の E2EM。full の重い `#[ignore]`。M6 の subject は `target/e2e-tier3-subject`)。同じ M6 の合成器を使う `nested_effects_source::nested_m7_m6_m7_round_trip`(下の注)はある |
| (iii) 段 4 → 3 → 4 の差し替え | `nested_stages::nested_tier_switch_4_3_4`(段 3 の Welcome で写しの既定の段に、段 4 でまた宣言) | e2e と L2 | L2: `app::policy::tests::tier4_overview_open::a_downgrade_ends_the_mode_and_gives_the_input_back`、`tier4::a_third_stage_welcome_before_the_write_keeps_the_host_s_tiers`、`tier4_simulations::a_user_simulation_under_way_goes_on_until_it_rests_as_the_source_switches`。e2e `nested_stages_tier4::nested_tier_switch_4_3_4`(F の 2 段目の E2EM。full) |
| M6 の写しからの最初の起動 | `nested_m6_copy_first_start`(デコレーションは M6 の写し、効果は非常用の即時。段 4 のホストが宣言した後は宣言の効果) | e2e | `nested_effects_source::nested_m6_copy_first_start`(full。宣言の前は段 3 のホストで固めた: F の 1 段目の MOVE)。L2 は `tier4_matrix::the_matrix_on_the_m6_copy_alone` |
| (iv) M7 のホスト × M7 の合成器の state の始めごと | 空、M6 の写しだけ、正常な段 4、壊れた段 4、既定の段を欠く段 4 のそれぞれで、ホストの宣言の前と後の効果の値と概観の開閉(CX3-8) | L2 | `tier4_matrix::the_matrix_on_*`(5 本)の既定のパッケージの段 4 の列 |
| (v) 既定のパッケージを宣言しない段 4 のホスト × M7 の合成器の state の始めごと | 空、M6 の写しだけ、正常な段 4、壊れた段 4、既定の段を欠く段 4 のそれぞれで、M6 の skel の `Default.cs` を SDK 4 でビルドしたホストと、既定のパッケージを呼ばない自前のポリシーの宣言の前と後の効果の値、揺れ、概観の開閉、WARN の数(e2e `nested_tier4_host_without_default_package`。期待は 12 の 16 の答え (c) と (a) の WARN(J-5570、J-5685): SDK が既定のパッケージを宣言し、外したポリシーは WARN が 1 回) | e2e と L2 | L2: `tier4_matrix::the_matrix_on_*`(5 本)の `WithoutDefaultPackage()` の段 4 の列と `tier4::a_fourth_stage_batch_without_the_default_package_is_warned_of_once`。e2e: `nested_effects_source::nested_tier4_host_without_default_package`(外したポリシー)と `nested_effects_source::nested_m6_skel_policy_on_sdk4`(M6 の skel をそのまま SDK 4 で。full)。C#: `SkelTests.TheM6SkelsPolicyCompilesAndOpensAsTodaysOnSdk4` |
| 段 3 の接続に段 4 のどの命令も事象も送らない | `app::policy::tests::tier4::*` | L2 | `tier4::{a_host_of_version_3_is_refused_effects_and_told_nothing_of_them, a_host_before_the_fourth_stage_on_the_emergency_path_is_warned_of_once, a_host_before_the_fourth_stage_leaves_kokewm_s_own_effects, an_m6_file_written_from_a_stage_4_session_holds_only_stage_3_messages}`、`tier4_overviews::a_host_before_the_fourth_stage_declares_no_mode`、`tier4_shaders::a_session_of_version_3_reads_no_shader_and_a_policy_of_none_starts_no_checker`。wire の段の門は見本 10 `tier3-session-tier4` |

- 注(2026-11-15、F の 2 段目の作業者 FREEZE): 「実の試験」の列を足した(「試験(案)」の列と行の意味は変えていない)。名は edb1c816 の木のもの(`app::policy::tests::` は `KC/app/policy/tests/` の下)。F の 2 段目の作業者 E2EM が作る e2e(`nested_tier3_host_on_tier4_compositor`、`nested_tier4_host_on_tier3_compositor`、`nested_tier_switch_4_3_4`)は edb1c816 にはまだなく、2 段目の統合が名を確かめてこの列を直す。表の行の外で F の 1 段目が足した e2e: `nested_effects_source::nested_m7_m6_m7_round_trip`(M7 → M6(ユーザーの m3 の c9698c24。段 3 のホスト)→ M7 のロールバックの往復。full の重い `#[ignore]`)、`nested_user_shaders::nested_user_shader_device_lost`(full)。
- 注(2026-11-15、F の 2 段目の統合。judgment-log 115.9 の J-7772): E2EM の e2e の名を確かめ、行 (i)–(iii) の「実の試験」を `crates/kokewm/tests/e2e/nested_stages_tier4.rs` の 3 本に直した(行の意味は変えていない)。どれも段 3 のホストの行で、ホストの log に段 4 の命令を落とした行がないことも見る(確かめ手 E2EM-v、J-7758)。空と正常な写しの行は J-7744(段 4 より前のホストの束が写しの今の段になる)を今の振る舞いのまま留めており、直すときは裏返す(J-7762)。
- 注(2026-11-16、CP-M7-R。judgment-log 116.10 の J-7842、116.16 の J-7909): J-7744 を直し、(i) の空の行(写しのファイルを書かない)、正常な行(写しのバイトが変わらない)と (iii)(段 3 のホストの間に写しが変わらない)の留めを裏返した。名は変わらない。表の 1.2 の `EffectBinding` と 1.4 の `DeclareOverview` の塊を `PROTO` に合わせた(AU-C-4。E1K の注と J-6722 のとおりで、行の意味は変えていない)。

## 7. 候補の前に決めること(開いた点)

1. 記号の名の形: 列挙(この案)か、決めた語彙の文字列か(列挙は値を足すたびに段が上がる)。E1 で決める。
2. 設定の記号の語彙(`IrSymbol.config` の道)と、計画 12 の 9 の答え((a) なら設定の写しの事象を足し、`config` の記号を外す)。
3. `revision` を段 4 の 3 つの宣言に足すか(1.7 の注)。
4. `Commands.continues`(1 MiB を越える宣言の組)。今の見込みは要らない(SPIR-V は `FromPolicy` の別の枠、既定のパッケージの効果の組は約 6.5 KB、wobbly の中間形は約 10 KB)。ただし個々の上限の和は枠を越える(効果 64 × 中間形 64 KiB で 4 MiB。1.7 の `Commands` の行。CX3-10)ので、利用者の組の大きさを E と S で見て、要ると分かれば候補の前に聞く。
5. 段の範囲の下限(kokeWM の k = 2 のままか 3 か。ホストの [3, 4])。案は [2, 4] と [3, 4](J-5501)。
6. 費用の重みの表(E0 の測り)と、効果、simulation、概観の上限の値。
7. 網の上の効果の利用者の値(16 B の `p0` の 1 つ)で足りるか(G2)。
8. 「窓を群へ送る」の動作を `OverviewAction` に足すか(今のモードにない。O の関門の後)。
9. ADR-022 T8 の「ポリシーの overlay の場所は段 4」の文に、段 4 も足さなかった注を付ける(凍結の候補で)。
10. 削った物の番号の予約(12 の 5 の順で削れば `UiFill` の 4、`EffectKind` の 7 など)。
11. 計画 12 章の U に触れる問い(9、10、11、13、15、16)の答え。答えのないものに頼る面(例 12 の 9 の `IrSymbol.config` と `*_from_config` と `enabled_by_config`、12 の 10 の `OverviewDrag.snap_animation`、12 の 11 の `OverviewWheel`、12 の 15 の既定の段の種、12 の 16 の SDK の既定のパッケージの宣言)は候補で確定と見なさず、候補の前に並べる(CX3-9)。judgment-log 付録 A の GPLv3 §7 の例外の問い(計画 12 の 4)も並べる(J-5569)。 (2026-12-10)MIT にした: ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547。この章の下の C1 の行もこの答えで閉じた。
12. `OverviewBody` の 6(外した `ends_on_output_change`)を `reserved` にするか(案のうちに外したので番号を詰めてもよい。候補で決める)。`OverviewNode` の 6(外した `ui`)は予約にした(段 5 で足せるように。J-5557)。

- 注(2026-11-07、E1K): 1 は列挙に決めた(表のとおり。段 4 の凍結の後に記号を足すのは段 5)。2 は勧めの (b) の形で作った(`KP/config_symbols.rs`。下)。3 は効果について「足さない」(1.1 の注)。5 は kokeWM [2, 4]、ホストは K の分では [2, 3](2 章の注)。4 は効果の分では要らない(13 の見本の 16 の効果の 1 MiB は宣言の上限の内で、既定のパッケージは小さい。利用者の組の大きさは E5 で見る)。
- 注(2026-11-07、統合。J-5680): 6 の重みの表は E0 で測って決めた(1.7 の注)。上限の値は E2、S、O の測りで見る。2 はユーザーが 2026-11-07 に勧めの (b) と答えた(judgment-log 96.1 の J-5682)。
- 注(2026-11-07、ユーザーの答えの記録。judgment-log 96 章): 11 の U に触れる問いのうち 9、13、15、16 は答えが出た(9 は (b)、13 と 15 は (a)、16 は (c) と (a) の WARN。J-5682–J-5685)。`IrSymbol.config`、`*_from_config`、`enabled_by_config` と 12 の 16 の SDK の既定のパッケージの宣言はこれで候補に入れてよい。12 の 15 の既定の段の種は採らない。残るのは 10 と 11(波 O の前に聞く)と付録 A の §7 の問い。
- 注(2026-11-07、M7 の 2 回目、統合で足した。judgment-log 97.5 の J-5754): 4 の見込みは変わらない。SDK の費用の上限が 64 KiB より先に効くので、効果のプログラムが 64 KiB に届くことはない。1 MiB の枠の見本のポリシー(15 の効果は入り 17 は入らない)は効果ごとに 32 KiB のプログラム 2 つにして大きさを保った。利用者の組の大きさは E5 で見る。
- 注(2026-11-13、O1 の KO。J-6599): 3 は概観について「足す」(`DeclareOverview.revision = 5`。1.1 の注)。(2026-11-13: ユーザーが 1.4 への足しとして保つと答えた。judgment-log 108.1 の J-6722)
- 設定の記号の表(12 の 9 の答え (b)。J-5634、J-5682): `KP/config_symbols.rs` の `SYMBOLS`(19 の道。`animations.{open,close,minimize,group_switch}` は時間の動き、その `.duration_ms` は数。`effects.wobbly.enabled` は真偽、`friction`、`spring_k` は数。`effects.cube.zoom`、`speed_spin_horiz`、`speed_spin_vert`、`speed_zoom` は数、`light` は真偽、`opening` は時間の動きでその `.duration_ms` は数、`background` は色)。`IrSymbol.config` は数か真偽(1 か 0)、`animation_from_config` は時間の動きだけを取り、知らない道、違う種類、256 B を越える道は `INVALID`。どの道も `data/skel/config.toml` の鍵であることを試験が見る。値を解くのは app(E2)。(a) が選ばれたら、この module と `IrSymbol.config`、`animation_from_config` を外すだけで、ほかの検べは変わらない。
- 注(2026-11-15、F の 2 段目の作業者 FREEZE。凍結の候補。judgment-log 115.1): ユーザーの答えの要らない項を閉じ、答えの要る項は勧めと一緒に開いたまま残す(F の scout-plan 5 章の A1–A10 は今の `PROTO` のまま候補にし、答えが面を変えれば R の前に作り直す)。
  - 1、2: 前の注で閉じた(E1K、J-5682)。
  - 3: **閉じる**。足したのは概観の `DeclareOverview.revision = 5` だけ(J-6599、ユーザーの J-6722)。`DeclareEffect`(1.1 の注)、`DeclareSimulation`(S3 の (c))、`DeclareShader`(内容のハッシュの鍵の置き場で、版が要らない)は足さない。`compatibility.rs` が `DeclareSimulation` の 1–3 と `DeclareOverview` の 1、2、3、5 を固める。
  - 4: **閉じる(足さない)**。既定のパッケージの開く束は 27,048 バイト(4 章の数)、1 MiB の枠の見本(見本 13)は 16 の効果を持ち、越える呼びは SDK のホストが投げて前の世代を保つ(`EffectWireTests`。CX3-10)。どの波の注も分ける形が要るとは書いていない(J-5754)。要れば段 5 の候補(ADR-022 の段 3 の追記の T0 の 2 と同じ)。
  - 5: **開いたまま**: ユーザーの問い A10(6.1 の注)。勧め: 出荷の [2, 4] のまま、表と 2 章を合わせる。
  - 6: 重みの表は閉じた(E0 の測り。J-5680)。上限の値は今の `PROTO` と 1.7 の表のまま候補に入れた。**上限に触れるユーザーの問い A1(断った鍵も接続ごとに数えるか。勧め (b))、A2(ホットリロードの 64 の版の壁。勧め: 今の宣言が名指す鍵と検査中の鍵だけを数える)、A4(Reach の上限 2,048。勧め: そのまま)の答えまで開いたまま**。A1 と A2 は 1.5 と 1.7 の条件の文を足す答えになりうる。
  - 7: **閉じる**。G2 が ABI v1 で、利用者の値を面 16、網 4 の float(push 256 B の `p[4]` と `p0`)に決めた(1.7 の行。J-5563)。網の 4 つは 16 B の `p0` の 1 つそのもの。
  - 8: **閉じる(足さない)**。`OverviewAction` は 1–8(`show_group`、`show_window`、`step`、`number`、`direction`、`close`、`custom`、`show_under_pointer`)で、「窓を群へ送る」はない。足すなら段 5(凍結の候補の後に段 4 の面に足すものは、足す前にユーザーに聞く)。
  - 9: **閉じる**。ADR-022 の追記「M7 の段 4(凍結の候補)」の T8 に注を付けた(段 4 も overlay の場所を足さない。`UiDeclare` の 3 は予約のまま)。予約を保つかはユーザーの問い A8 で開いたまま(勧め: 保つ。J-5373)。
  - 10: **閉じる(足す予約はない)**。段 4 の面に削った物はない: G6 の `ShaderFill` は作った(`UiFill.shader_fill = 4`)。段 4 のメッセージの予約は `OverviewNode` の 6 だけで、削った物でなく段 5 の UI のノードのため(J-5557)。
  - 11: **閉じる**。計画 12 の 9、10、11、13、15、16 はどれも答えが出た(J-5682–J-5685、J-6106、J-6107)。残るのは judgment-log 付録 A の GPLv3 §7 の例外の問い(scout-plan 5 章の C1。マージの前に。候補のバイトも振る舞いも変えない)。
  - 12: **開いたまま**: ユーザーの問い A9。勧め: `reserved 6;`(番号の選びだが凍結の面なので聞く)。今の候補は `OverviewBody` の 6 を使わず予約もしない(`compatibility.rs` が 6 の空を固める)。予約にすると決まれば `PROTO` に `reserved 6;` を足し、`tier4.binpb` を作り直す(予約はどのフィールドも変えないので段 1–3 の検べには通る)。
  - ほかの A(A3 面を足す束、A5 見本 1 の文、A6 文言の束、A7 `STALE` を段 4 に入れない)も開いたまま。勧めはどれも面を足さない(A5 と A6 は文だけを直す)。
- 注(2026-11-16、最後の凍結の作業者 FREEZE。ユーザーの 2026-11-16 の答え、出どころ U。judgment-log 117 章): 開いていた項を答えで閉じた。
  - 5: **閉じる**(A10): ホストの範囲は出荷の [2, 4] のまま(2 章、6.1)。
  - 6: **閉じる**: A1 と A2 は 2026-11-16 にユーザーが勧めのまま答えた(1.5 の断りの道の表の下の条件と 1.7 の行。日付つき。上限の値は変えない)。A4: `Reach`(simulation)の上限 2,048 はそのまま(N2 の 7 回が締まるのは既知。J-6730、J-6747)。
  - 8: **閉じる(足さない)**(A12): 概観の「窓を群へ送る」(U の J-3454、ADR-032 決定 15)は段 4 に入れず段 5 へ。
  - 9: **閉じる**(A8): `UiDeclare` の 3 は予約のまま(J-5373)。
  - 12: **閉じる**(A9): `OverviewBody` の 6 は `reserved 6;`(1.4 の注)。`tier4.binpb` を作り直した(5 章の注)。
  - ほかの A: A3 は面を足さない(J-6256 の閉じる相、F1 の出力の尺度、S4/F1 のキーのきっかけ、S1 の背景の α は段 5 まで既知の違い)。A5 は 4 章の 1 行目の文を直した。A6 は文言の束を 1 つの回で直した(1.3、1.4、3 章の注と `PROTO` の同じ注。意味は変えていない)。A7: H4-C1 の `STALE` の印は段 4 に入れない(J-4878)。A11 は 1.2 と 1.5 の注(勧めの (a)+(b))。
  - C1(GPLv3 §7 の例外): ユーザーは「たぶん後で MIT とかにする」と書いた。今は決めず、何も変えず、マージを止めない(記録だけ)。

## 参照

- 計画 4.2–4.11、5 章、6 章、12 の 9–14
- ADR-022 決定 1–5、8、15–17 と追記「M6 の段 3(凍結の候補)」の T0–T9
- ADR-032 決定 4–9、12–16
- `docs/design/m6-stage3-freeze.md`(1–7 章)
- judgment-log 94 章(J-5372–J-5512、94.8 の J-5513–J-5550、94.9 の J-5551–J-5572)
