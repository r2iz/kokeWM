<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ポリシー契約 v2・Tier 5 の凍結候補

テキストの影、アニメーションカーソル、オーバービューからのウィンドウ移動などを扱う。Tier 2〜4 の通信仕様は変えない。凍結候補に機能を追加する前にユーザーの承認を得る。

バージョンの交渉は [ADR-022](../adr/0022-policy-contract-v2.md)、フィールドの定義は [policy.proto](../../proto/kokewm/policy/v1/policy.proto) を参照。

## 0. 概要

Tier 5 は 2026-11-21 に凍結候補となった。現在の候補は 2026-12-06 の `ActivationToken.from_press` までを含む。機能の追加には事前にユーザーの承認が必要で、最終凍結は互換性の再確認とユーザーの判断を待つ。

## 1. Tier 5 の追加フィールドとメッセージ

### 1.1 既存メッセージの拡張

| フィールド | 番号 | 型 |
| --- | --- | --- |
| `UiStyle.text_shadows` | 36 | `UiTextShadows` |
| `DeclareCursor.live` | 7 | `CursorLive` |
| `OverviewAction.send_window` | 9(oneof `kind`) | `OverviewSend` |
| `OverviewInput.on.drop` | 5(oneof `on`) | uint32 |
| `WindowChanged.overview` | 4 | `OverviewModeId` |
| `UiBinding.chase` | 6 | `UiAnimation` |
| `UiBinding.spin_back` | 7 | `AnimationSpec` |
| `UiBinding.spin_back_ms_per_degree` | 8 | float |
| `UiContent.window_app_icon` | 6(oneof `kind`) | `Empty` |
| `Event.pointer_hover` | 16(oneof `kind`) | `PointerHover` |
| `ActivationToken.from_press` | 2 | bool |

`UiContent.window_app_icon` は装飾のリーフノードで、kokeWM が解決したアイコンを出力のスケールに合わせて描く。ホストが画像データを持つ必要はない。

`ActivationToken.from_press` は、クライアントが自分の surface 上で受けた押下イベントをもとにトークンを作成したことを示す。押下から作成までの時間は 30 秒未満で、その間に同じ seat で別の押下やキー入力がないことが条件となる。SDK は `ActivationToken.FromPress` でこの情報を公開する。

### 1.2 メッセージと処理

#### テキストの影

```proto
// At most 4, drawn back to front under the node's text. Version 5.
message UiTextShadows { repeated UiTextShadow items = 1; }

// A shadow, a glow or an outline of a text's glyphs: their coverage grown by spread, then
// blurred. Its color, offsets and blend move without kokeWM drawing it again; its radius and
// spread make it draw again. Version 5.
message UiTextShadow {
  fixed32 color = 1;
  // How far the blur reaches, logical px 0..=64 (a Gaussian of a third of it, as UiShadow's
  // radius). 0: a hard edge.
  float radius = 2;
  // Logical px, -64..=64 each.
  float offset_x = 3;
  float offset_y = 4;
  // How far the glyphs' outline grows before the blur, logical px 0..=16 (with radius 0: an
  // outline of this width).
  float spread = 5;
  // Absent: NORMAL.
  optional UiBlend blend = 6;
}
```

`text_shadows` を省略すると親のスタイルを継承する。空のリストを明示すると影を消す。影の数と数値の範囲は 1.6 を参照。

#### ライブカーソル

```proto
// A cursor that plays its tree's motion against the pointer and the buttons held anywhere.
// Version 5. Only with a tree look.
message CursorLive {
  // The buttons whose press counts: bit 0 BTN_LEFT, 1 BTN_RIGHT, 2 BTN_MIDDLE, 3 BTN_SIDE,
  // 4 BTN_EXTRA. 0: all of them. Other bits: refused.
  uint32 buttons = 1;
}
```

`buttons` の下位 5 ビットは順に LEFT、RIGHT、MIDDLE、SIDE、EXTRA に対応する。0 はすべてのボタンを対象とする。`live` がなければ従来どおり静止状態をスケールごとに描く。

#### オーバービューからのウィンドウ移動

```proto
// A window sent into a group of the mode's output's grid of groups. Version 5.
message OverviewSend {
  oneof window {
    // The window a `drop` input lifted (only with `drop`).
    Empty dragged = 1;
    // The topmost shown window under the pointer in a GROUP view (as show_under_pointer finds it).
    Empty under_pointer = 2;
    // The chosen item, a window (window sources only).
    Empty chosen = 3;
  }
  oneof to {
    // The GROUP view's item under the pointer (a drop's release, or a key's time).
    Empty to_under_pointer = 4;
    // The chosen item, a group (group sources only).
    Empty to_chosen = 5;
    // The output's grid's cell of this number, row by row (1..=64; holes count, as INDEX).
    uint32 to_number = 6;
    // The cell next to the window's own group that way (UNSPECIFIED refuses the message, as
    // OverviewAction.direction's; K1).
    SnapEdge to_direction = 7;
  }
  // After it: show that group as show_group does, and close. False: the mode stays open.
  bool follow = 8;
}
```

移動対象には、ドラッグ中のウィンドウ、ポインタの下にあるウィンドウ、選択中の項目のいずれかを指定する。移動先はポインタの下、選択中の項目、番号、方向から選べる。`follow` を指定した場合は移動先を表示する。

`drop` は `GROUP_GRID` を使う GROUP の `for_each` テンプレートに限る。移動操作は `OverviewDrag.on_release` には指定できない。kokeWM はポリシーの応答を待たずに移動する。フォーカスが変わる場合は `FocusChanged` を先に送り、位置またはワークスペースが変わった場合に `WindowChanged{INTERACTIVE}` でモードを通知する。

#### ポインタの下のウィンドウ

```proto
// Why kokeWM told a PointerHover. Version 5.
enum HoverCause {
  HOVER_CAUSE_UNSPECIFIED = 0;
  // The pointer moved onto another window than the last one told, or off every window.
  HOVER_CAUSE_MOTION = 1;
  // The window under a still pointer is another than the last one told (a window was raised,
  // lowered, hidden, shown, moved, mapped or unmapped), or a hold ended over another window;
  // and after each Welcome and each time the user gives the policy back, the window under the
  // pointer, even the same one or none.
  HOVER_CAUSE_SCENE = 2;
  // The pointer moved within the window last told, which does not have the window focus: told
  // only for the first motion after a change of the focus or a SCENE notice.
  HOVER_CAUSE_MOTION_UNFOCUSED = 3;
}

// The window under the pointer (a policy may give it the focus: the focus follows the mouse).
// A window is its surfaces, subsurfaces, popups and decoration (its resize margins too, and a
// fullscreen window); the desktop, layer surfaces and their popups, the input method's popup,
// the lock screen, a mode that owns the pointer and the outside of the outputs are no window.
// Nothing is told while the pointer is held (a button is down, a window is moved or resized,
// a popup grab holds); when the hold ends, the window under the pointer is told as SCENE if
// it is another than the last one told. Of one batch of the policy's commands, only the
// window under the pointer at its end is told. kokeWM does not wait for the policy: keys
// typed before its answer go where the focus was. A session of a lower version is not sent
// it. Version 5.
message PointerHover {
  // Absent: no window is under the pointer.
  PolicyWindowId window = 1;
  HoverCause cause = 2;
  // Where the pointer is.
  Point pointer = 3;
}
```

`pointer` はグローバル論理座標で、`cause` とともに必須。`window` はポップアップや装飾、リサイズ境界も含めて判定する。対象がなければ省略する。SDK は位置を `World.Pointer` に反映する。

| `HoverCause` | 通知のタイミング |
|---|---|
| `HOVER_CAUSE_MOTION`（1） | ポインタが別のウィンドウに移るか、ウィンドウの外に出たとき |
| `HOVER_CAUSE_SCENE`（2） | ポインタの下にあるウィンドウが配置変更などで変わったとき、グラブ終了後に対象が変わったとき、接続や復帰時に再通知するとき |
| `HOVER_CAUSE_MOTION_UNFOCUSED`（3） | フォーカスのない同じウィンドウ内で、フォーカスの変更または SCENE 通知後に初めてポインタが動いたとき |

### 1.3 列挙値

| 型 | 追加する値 |
| --- | --- |
| `UiProperty` | 10 `UI_PROPERTY_TEXT_SHADOWS` |
| `UiBindTarget` | 11 `UI_BIND_TARGET_TEXT_SHADOW_MIX` |
| `UiInputComponent` | 7 `UI_INPUT_COMPONENT_ANGLE` |
| `UiStateAtom` | 14 `UI_STATE_ATOM_CAPTURED` |
| `UiStateAtom` | 15 `UI_STATE_ATOM_HAS_ICON` |

`HoverCause` の値は 1.2 を参照。`CAPTURED` は共有中、`HAS_ICON` はアイコンを解決できた状態を表す。

### 1.4 ライブカーソルの評価

- 対象ボタンが 1 つでも押されていれば全ノードを押下状態にする。表示を開始すると `APPEAR`、最初の押下で `PRESS`、通常の解放で `RELEASE` と `CLICK` を各 1 回発火する。
- `POINTER` は速度の各成分、速度の大きさ、向きだけに使える。`PRESS` は押下位置を起点にし、出力をまたいでもグローバル論理座標で計算する。
- `ANGLE` は不感帯の内側で直前の角度を保ち、角速度を 0 とする。`chase` は最も近い角度へ追従し、`spin_back` は回転数を保って元に戻す。
- ルートの基本スタイルで画像のサイズを決める。非表示中もボタンの状態は追跡するが、評価、描画、次フレームの要求は止める。テキスト、アイコン、影、グラデーションは描かない。

### 1.5 宣言の検証と拒否

| 条件 | 結果 |
|---|---|
| 影が 5 個以上、または非有限値を含む | `UI, INVALID` |
| 装飾、静的カーソル、エフェクトで `ANGLE` を使う | 対象の宣言を `INVALID` で拒否 |
| 画像カーソルの `live`、未知のボタン、ホバースタイル、フォーカストラック、ウィンドウの移動やリサイズへのバインディング | `CURSOR, INVALID` |
| `chase` や `spin_back` がライブカーソルの `ANGLE` 以外にある、または `spin_back` なしで 1 度あたりの時間が 0 以外 | `UI` または `CURSOR` を `INVALID` で拒否 |
| `drop` の対象や `send_window` の指定が不正 | `OVERVIEW, INVALID` |
| `to_direction` や `PointerHover.cause` が未指定または未知の値 | Rust は `BadEnum` でフレームを破棄 |
| `CAPTURED` を再構築の入力に使う、または `CAPTURED` や `HAS_ICON` でインセットを変更する | `UI, INVALID` |
| `window_app_icon` に子がある、またはカーソルで使う | `ChildrenOfLeaf` または `CURSOR, INVALID` |
| Tier 4 以下で Tier 5 の機能を受信 | `NotInVersion` |

### 1.6 上限と操作のしきい値

| 項目 | 値 |
|---|---|
| テキストの影 | 最大 4 個。半径 0〜64、spread 0〜16、オフセット −64〜64 論理 px |
| ライブカーソル | 最大 64 ノード |
| `ANGLE` の不感帯 | `POINTER` は 60 px/s、`PRESS` は 4 論理 px |
| 角度の補正 | ±3,240 度を超えたら、範囲を制限する前に 360 度の倍数だけ戻す |
| `chase` | ばねの response は 0.05〜5 秒、damping fraction は 0.1〜2。時間指定は最大 5,000 ms |
| `spin_back` | `duration_ms` に復帰角度と `spin_back_ms_per_degree`（0〜10）の積を加え、四捨五入して最大 5,000 ms に制限 |
| ドラッグ開始距離 | 8 論理 px |

不感帯とドラッグ開始距離は記述子に含まれない。操作感を確認してから最終値を決める。

## 2. バージョン別の送信内容

[TierGate](../../policy/Koke.Policy.Host/TierGate.cs) は新しいバージョンの機能から順に取り除いた後、送信できるか判定し直す。次の例はその順序を示す。

  ```csharp
  W.Command? c = command;
  if (version < 5 && VersionOf(c) >= 5) c = WithoutVersion5(c);
  if (c is not null && version < 4 && VersionOf(c) >= 4) c = version >= 2 ? WithoutVersion4(c) : null;
  if (c is not null && VersionOf(c) <= version) sent.Add(c);
  else { /* 今の Place、SetState、SetMinimized の版 1 の枝と、種類ごとに 1 回の WARN */ }
  ```

Tier 4 以下ではテキストの影、カーソルの動き、`drop`、`send_window` を外す。Tier 4 のオーバービューは移動操作なしで使用できる。Tier 3 ではシェーダの塗りも外し、Tier 2 には UI 宣言を送らない。`PointerHover` と `WindowChanged.overview` は Tier 5 にだけ送り、旧バージョンでは `from_press` を `false` とする。

## 3. 宣言セットとスナップショット

- `<state>/declared/last-good.bin` は `KOKEDCLG`、`FORMAT = 1`。`drop` または `send_window` がある場合だけ `STAGE = 5` とし、ほかは 4 のまま保存する。M7 は 5 を読み込めないため、UI スナップショットと非常用の構成で起動する。
- `<state>/ui/last-good.bin` は `KOKEUILG`、`STAGE = 3` のまま静的な影を保存する。`TEXT_SHADOWS` のアニメーションと `TEXT_SHADOW_MIX` のバインディングは除く。M6 と M7 はフィールド 36 を読み飛ばす。
- カーソルはどちらにも保存しない。

## 4. Rust と C# の共通テストデータ

[Tier 5 のテストデータ](../../proto/kokewm/policy/v1/testdata/tier5/) は、入力と期待値を記した `.json` と、C# 側で生成した `.frames` を対にする。[Rust のテスト](../../crates/koke-policy/tests/tier5_fixtures.rs) でも同じデータを読む。

`text-shadows`、`cursor-live`、`cursor-turning`、`overview-send` で各機能を検証する。`mixed-tier4-tier5`、`stripped-for-tier4` は旧バージョンと混在する場合を扱う。

## 5. スキーマの凍結と互換性テスト

[互換性テスト](../../crates/koke-policy/tests/compatibility.rs) で [Tier 5 の記述子](../../proto/kokewm/policy/v1/frozen/tier5.binpb) と現行スキーマを比較する。既存のフィールド番号、名前、型、ラベル、oneof への所属、optional の指定、列挙値を維持する。生成手順は[記述子の管理方法](../../proto/kokewm/policy/v1/frozen/README.md)を参照。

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
| 5 のみ | 拒否 | 拒否 | 拒否 | 5 |

### 6.2 接続テスト

Tier 4 への切り替えでは影やドラッグ操作が外れても残りの宣言が有効なことを確認する。再接続後は、選択したバージョンに合わせて宣言とイベントの送信を再開する。
