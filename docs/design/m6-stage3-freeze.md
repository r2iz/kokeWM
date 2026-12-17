<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ポリシー契約 v2・Tier 3

UI の宣言とシェル操作の仕様。3 章に `Request::Toplevel` の状態遷移、4 章に Rust と C# が共用するテストデータをまとめた。

バージョンの交渉は [ADR-022](../adr/0022-policy-contract-v2.md)、フィールドの定義は [policy.proto](../../proto/kokewm/policy/v1/policy.proto) を参照。

## 0. 概要

2026-11-07 に凍結した。M6 では Tier 2 と Tier 3 をサポートする。Tier 3 で追加したのはタスクバーからの操作、UI ツリー、画像とカーソルの宣言、宣言を拒否した理由を返すフィールド。C# SDK での扱いは [ADR-031](../adr/0031-ui-tree-and-text.md) を参照。

## 1. Tier 3 の追加フィールドとメッセージ

### 1.1 既存メッセージの拡張

| フィールド | 番号 | 型 |
| --- | --- | --- |
| `Request.toplevel` | 6 | `ToplevelRequest` |
| `Reply.allow` | 3 | bool（既存） |
| `FromPolicy.declare_image` | 6 | `DeclareImage` |
| `Event.images_evicted` | 13 | `ImagesEvicted` |
| `Welcome.ui_limits` | 2 | `UiLimits` |
| `Event.ui` | 100 | `UiEvent` |
| `Event.ui_state` | 101 | `UiStateNotice` |
| `Command.ui_declare` | 100 | `UiDeclare` |
| `Command.ui_patch` | 101 | `UiPatch` |
| `Command.declare_cursor` | 19 | `DeclareCursor` |
| `RefusedDeclaration.reason` | 4 | `DeclarationRefusal` |
| `RefusedDeclaration.image` | 5 | bytes(32) |
| `RefusedDeclaration.slot` | 6 | `UiSlotId` |

`Request.toplevel` への回答には既存の `Reply.allow` を使う。`RefusedDeclaration` には SDK が再送を判断できるように、理由と対象のキーまたはスロットを含める。

### 1.2 タスクバーからの操作

```proto
// Where a taskbar wants a window fullscreen. Version 3.
message FullscreenAction {
  bool fullscreen = 1;
  // Absent: the output the window is on. Not sent when `fullscreen` is false.
  PolicyOutputId output = 2;
}

// What a taskbar (wlr-foreign-toplevel-management) asks of a window. Version 3.
message ToplevelAction {
  oneof kind {
    Empty activate = 1;
    Empty close = 2;
    bool set_minimized = 3;
    bool set_maximized = 4;
    FullscreenAction set_fullscreen = 5;
  }
  // 6: set_rectangle, a hint kokeWM keeps itself (m6-plan 12.6): never a request.
  reserved 6;
}

// Answered as Activate is: `Reply.allow`, after the commands decided along with it.
// 100 ms; FloatingPolicy allows. Version 3.
message ToplevelRequest {
  PolicyWindowId id = 1;
  ToplevelAction action = 2;
}
```

最大化や最小化の解除には `false` を指定する。`set_rectangle` 用に検討した番号 6 は予約済み。最小化を解除するときのフォーカスの扱いは 3 章を参照。

### 1.3 画像の宣言と破棄

```proto
// An image the policy's declarations name by its key, sent once per connection before its
// first use (one image a message). kokeWM checks the key and keeps the image across
// generations and the host's restarts. Version 3.
message DeclareImage {
  // SHA-256 of "kokewm-image-v1", width, height and scale120 (each a little-endian u32),
  // then rgba.
  bytes key = 1;
  uint32 width = 2;
  uint32 height = 3;
  // The output scale the pixels are for, in 120ths (120 to 480).
  uint32 scale120 = 4;
  // Premultiplied RGBA8, rows top to bottom, SDR colors (1.0 is the reference white).
  bytes rgba = 5;
}

// kokeWM no longer holds these images: the host sends them again before it uses them.
// Version 3.
message ImagesEvicted {
  repeated bytes keys = 1;
}
```

画像は内容から計算したキーで参照する。`UNKNOWN_IMAGE` を受けた SDK は不足した画像を再送できる。`FromPolicy.declare_image` は `Command` の外にあるので、受信時に個別にバージョンを確認する。

### 1.4 UI ツリーとカーソル

| メッセージ | フィールドと番号 |
| --- | --- |
| `UiNodeId` | `value` 1(uint32) |
| `UiSlotId` | `value` 1(uint32) |
| `UiDeclare` | `slot` 1、oneof `kind` { `decoration` 2 }、`reserved 3`、`revision` 4(uint32) |
| `UiDecoration` | `match` 1(Tier 2 の `WindowMatch`)、`insets` 2、`root` 3、`space` 4、`insets_cases` 5、`default_package` 6、`rebuild_on` 7 |
| `UiInsets` | `top` 1、`right` 2、`bottom` 3、`left` 4(uint32) |
| `UiNode` | `id` 1、`role` 2(optional)、`edges` 3(既存の `ResizeEdges`)、`children` 4、`content` 5、`style` 6、`hover` 7、`pressed` 8、`edge_band` 11(optional)、`motion` 12、`cases` 13、`present` 14、`animation` 15、`animations` 16、`bindings` 17。`reserved 9, 10` に加え、フィールド名 `inactive` と `transition` も予約済み |
| `UiContent`(oneof `kind`) | `box` 1、`text` 2、`image_key` 3、`client_area` 4、`icon` 5 |
| `UiText`(oneof `kind`) | `literal` 1、`window_title` 2、`window_app_id` 3 |
| `UiStyle` | レイアウト 1–14、`border_width` 21、`border_color` 22、`corner_radius` 23、`opacity` 25、文字 30–35、`offset` 40、`scale` 41、`rotation` 42、`origin` 43、`fill` 44、`backdrop` 45、`shadows` 46、`blend` 47。`reserved 20, 24` に加え、フィールド名 `background` と `shadow` も予約済み |
| `UiEdges`、`UiVec2`、`UiOrigin` | `top` 1 … `left` 4 / `x` 1、`y` 2 |
| `UiLength`(oneof `kind`) | `auto` 1、`px` 2、`fraction` 3 |
| `UiFontFamily`(oneof `kind`) | `generic` 1、`name` 2 |
| `UiFill`(oneof `kind`) | `solid` 1、`gradient` 2、`image` 3 |
| `UiGradient` | oneof `shape` { `linear_degrees` 1、`radial` 2 }、`stops` 3 |
| `UiRadial`、`UiStop` | `center` 1、`radius` 2 / `offset` 1、`color` 2 |
| `UiImageFill` | `image_key` 1、`anchor` 2(optional)、`fit` 3(optional)、`opacity` 4(optional) |
| `UiBackdrop` | `blur_radius` 1、`saturation` 2(optional)、`tint` 3、`under_client` 4(optional) |
| `UiShadows`、`UiShadow` | `items` 1 / `color` 1、`radius` 2、`offset_x` 3、`offset_y` 4、`spread` 5、`blend` 6(optional) |
| `UiPatch` | `slot` 1、`ops` 2、`window` 3、`revision` 4(uint32)、`rebuild_id` 5(optional uint32) |
| `UiOp`(oneof `kind`) | `replace` 1、`insert` 2、`remove` 3、`set_style` 4、`set_text` 5、`set_insets` 6、`set_motion` 7、`update_node` 8 |
| `UiInsert`、`UiSetStyle`、`UiSetText`、`UiSetInsets`、`UiSetMotion` | `parent` 1、`index` 2、`node` 3 / `id` 1、`state` 2、`style` 3 / `id` 1、`text` 2 / `insets` 1、`cases` 2 / `id` 1、`motion` 2 |
| `UiEvent` | `slot` 1、`window` 2(必須)、`node` 3、`kind` 4、`button` 5、`revision` 6 |
| `UiMotion` | `tracks` 1、`reserved 2`。`origin` は `UiStyle.origin` に移動 |
| `UiTrack`、`UiSegment` | `trigger` 1、`segments` 2、`repeat` 3(optional) / `delay_ms` 1、`duration_ms` 2、`value` 3、`curve` 4(Tier 2 の `Curve`) |
| `UiMotionValue`(oneof `kind`) | `offset` 1、`scale` 2、`rotation` 3、`opacity` 4、`tint` 5 |
| `UiStateSpace`、`UiAtom`(oneof `kind`) | `atoms` 1 / `state` 1、`matcher` 2 |
| `UiMatcher` | `field` 1、`kind` 2、`pattern` 3 |
| `UiMask`、`UiCase`、`UiInsetsCase` | `bits` 1 / `when` 1、`style` 2 / `when` 1、`insets` 2 |
| `UiRebuildInputs`、`UiStateNotice` | `atoms` 1、`title` 2、`app_id` 3 / `slot` 1、`window` 2、`atoms` 3、`revision` 4、`rebuild_id` 5 |
| `UiAnimation`(oneof `kind`) | `none` 1、`spring` 2、`timed` 3(Tier 2 の `AnimationSpec`) |
| `UiSpring`、`UiPropertyAnimation` | `response` 1、`damping_fraction` 2 / `property` 1、`animation` 2 |
| `UiBinding` | `target` 1、`source` 2、`component` 3、`stages` 4、`mix_to` 5 |
| `UiStage`(oneof `kind`)、`UiMap`、`UiClamp`、`UiRubber` | `map` 1、`clamp` 2、`rubber` 3 / `in0` 1 … `out1` 4 / `min` 1、`max` 2 / `min` 1、`max` 2、`range` 3 |
| `UiLimits` | `max_nodes` 1(uint32) |

`UiDeclare` でスロットを宣言するたびに、`revision` には 0 以外の新しい値を指定する。`kind` を省略するとスロットを削除する。`UiPatch` は全操作を検証してから一括で適用する。

`DeclareCursor` のフィールドは `id` 1、`look` 2、`hotspot` 3、`scope` 4、`form` 5、`brightness` 6。`look` がなければ宣言を削除する。指定する場合は `hotspot`、`scope`、0 以外の `form` が必要で、`brightness` の 0 は 1.0 と解釈する。画像のキーは 32 バイト。カーソルの ID は 64 個、静的なツリーは 64 ノードまで。

### 1.5 列挙値

| 型 | 値 |
| --- | --- |
| `DeclarationKind` | 4 `CURSOR`、5 `IMAGE`(`DeclareImage` の拒否)、6 `UI`(`ui_declare`、`ui_patch` の拒否) |
| `DeclarationRefusal` | 0 UNSPECIFIED、1 `INVALID`、2 `BUDGET`、3 `UNKNOWN_IMAGE`、4 `STALE` |
| `UiRole` | 0 UNSPECIFIED、1 `CLOSE`、2 `MAXIMIZE`、3 `MINIMIZE`、4 `MOVE`、5 `RESIZE_EDGE`、6 `TITLE`、7 `CUSTOM` |
| `UiIcon` | 0 UNSPECIFIED、1 `CLOSE`、2 `MAXIMIZE`、3 `RESTORE`、4 `MINIMIZE` |
| `UiEventKind` | 0 UNSPECIFIED、1 `CLICK`（ノード上で左・右・中ボタンを押して離す） |
| `UiStyleState` | 0 UNSPECIFIED、1 `BASE`、2 `HOVER`、3 `PRESSED`、`reserved 4`(`INACTIVE`) |
| `UiDirection`、`UiAlign`、`UiJustify`、`UiGenericFamily`、`UiTextAlign`、`UiOverflow` | 各型の 0 は UNSPECIFIED。その他の値は `policy.proto` を参照 |
| `UiAnchor`、`UiFit`、`UiBlend` | `NODE` 1、`WINDOW` 2、`SCREEN` 3 / `STRETCH` 1、`TILE` 2、`COVER` 3 / `NORMAL` 1、`ADD` 2、`SCREEN` 3、`MULTIPLY` 4 |
| `UiTrigger` | 1 `APPEAR`、2 `HOVER_ENTER`、3 `HOVER_LEAVE`、4 `PRESS`、5 `RELEASE`、6 `FOCUS_GAIN`、7 `FOCUS_LOSS`、8 `CLICK` |
| `UiStateAtom` | 1 `HOVERED`、2 `PRESSED`、3 `FOCUSED`、4 `MAXIMIZED`、5 `FULLSCREEN`、6–9 `SNAPPED_{LEFT, RIGHT, TOP, BOTTOM}`、10 `MOVING`、11 `RESIZING`、12 `URGENT`、13 `XWAYLAND` |
| `UiMatchField`、`UiMatchKind` | `TITLE` 1、`APP_ID` 2 / `EXACT` 1、`PREFIX` 2、`GLOB` 3 |
| `UiProperty` | 1 `FILL`、2 `BORDER`、3 `COLOR`、4 `OPACITY`、5 `CORNER_RADIUS`、6 `SHADOWS`、7 `TRANSFORM`、8 `BACKDROP`、9 `LAYOUT` |
| `UiBindTarget` | 1 `OFFSET_X`、2 `OFFSET_Y`、3 `SCALE`、4 `SCALE_X`、5 `SCALE_Y`、6 `ROTATION`、7 `OPACITY`、8 `FILL_MIX`、9 `COLOR_MIX`、10 `SHADOW_MIX` |
| `UiInteraction`、`UiInputComponent` | `POINTER` 1、`PRESS` 2、`WINDOW_DRAG` 3、`WINDOW_RESIZE` 4 / `X` 1、`Y` 2、`LENGTH` 3、`VELOCITY_X` 4、`VELOCITY_Y` 5、`SPEED` 6 |
| `CursorForm` | 0 UNSPECIFIED、1 `REPLACE`、2 `DECORATE` |

`INVALID` と `BUDGET` では `detail` に違反した条件を示す。`UNKNOWN_IMAGE` は `image` に画像キーを返す。`STALE` はパッチの `revision` と対象スロットの宣言が一致しない場合に返す。SDK は `slot` を見て再宣言する。

### 1.6 メッセージの確認方法

フィールド番号を確認するときは 1.1〜1.5 を、各型の全フィールドと予約番号を調べるときは `policy.proto` を参照する。

## 2. バージョン別の送信内容

Tier 2 には `Welcome.ui_limits`、UI イベント、画像の破棄通知、拡張した拒否理由を送らない。UI とカーソルの宣言は送信対象から外す。誤って受信した場合は種類ごとに 1 回警告し、接続を維持する。`Request.toplevel` は生成せず、直ちに `FloatingPolicy` で処理する。

## 3. `Request::Toplevel` の状態遷移

同じウィンドウに対する同種の要求は最新の 1 件だけを残す。種類は activate、close、minimized、maximized、fullscreen の 5 つ。異なる種類の要求は並行して待てる。

| 行 | 条件 | 処理 |
|---|---|---|
| 0a | ハンドルが閉じたか破棄済み | Wayland 側で無視する |
| 0b | `ExportId` の対象がない | 何もしない |
| 0c | すでに要求どおりの状態 | 同種の古い要求を取り消し、問い合わせを省く。`activate` と `close` は常に処理する |
| 0d | `FloatingPolicy` が有効 | 即座に許可する |
| 0e | Tier 2 の接続 | 問い合わせずに許可する |
| 0f | ロック中の `activate` | 解除時の状態で問い合わせる。ほかの操作はロック中でも問い合わせる |
| 1 | 期限内に許可 | `along` を先に適用し、対象が残っていれば操作する。消えた場合は `AnswerDropped` |
| 2 | 期限内に拒否 | `along` だけを適用する |
| 3 | 100 ms 経過 | `FloatingPolicy` で許可する。遅れた応答には `AnswerDropped` を返す |
| 4 | 応答の種類が違う | `along` を破棄し、即座に代替の判断を適用する |
| 5 | 応答前に対象が消滅 | 操作と `along` を破棄し、応答には `AnswerDropped` を返す |
| 6 | 同種の新しい要求 | 古い要求を取り消す。行 0c、0f、9 の場合も同様 |
| 7 | 手動でポリシーを切り替えて退避 | 即座に許可する。退避中の応答は通知せずに破棄する |
| 8 | 切断または `GiveUp` | 保留中の要求に `FloatingPolicy` が応答する |
| 9 | 許可されたアクティブ化の適用時にロック中 | `along` と一緒に解除まで保留する。対象が消えたら両方とも破棄する |

`set_minimized(false)` が許可され、対象のウィンドウがマップ済みなら、`activate` と同様にウィンドウを前面に出してフォーカスを移す。ロック中は行 9 に従い、解除時にマップ状態を再確認する。アンマップ済みなら最小化だけを解除する。これは Tier 3 以降に共通の動作で、通信形式は変わらない。

xdg-activation で入力中のフォーカス移動を制限するルールは、タスクバーからの操作には適用しない。`set_fullscreen` で指定された出力がすでに存在しない場合は出力の指定を省く。

## 4. Rust と C# の共通テストデータ

[Tier 3 のテストデータ](../../proto/kokewm/policy/v1/testdata/tier3/) は、入力と期待値を記した `.json` と、C# 側で生成した `.frames` を対にする。[Rust のテスト](../../crates/koke-policy/tests/tier3_fixtures.rs) でも同じデータを読む。

`toplevel-requests` と `toplevel-answers` で要求と応答を、`ui-patch-atomic` で部分適用の防止を確認する。画像とカーソルは `declare-image`、`declare-cursor` を使う。UI には深さ、ノード数、非有限値、1 MiB の境界、再構築と revision のテストもある。

## 5. スキーマの凍結と互換性テスト

[互換性テスト](../../crates/koke-policy/tests/compatibility.rs) で [Tier 3 の記述子](../../proto/kokewm/policy/v1/frozen/tier3.binpb) と現行スキーマを比較する。既存のフィールド番号、名前、型、ラベル、oneof への所属、optional の指定、列挙値を維持する。生成手順は[記述子の管理方法](../../proto/kokewm/policy/v1/frozen/README.md)を参照。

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
| 3 のみ | 拒否 | 3 | 3 | 3 |

### 6.2 接続テスト

`tier2-session-tier3` で旧バージョンへの送信内容を確認する。アプリケーション側では、3 章の許可、拒否、期限切れ、切断、画面ロック、対象の消滅を検証する。

## 公開時のテストデータの改名

- 注(2026-12-16、公開の前の名前の付け替え。ADR-031 の節「名前の付け替え」、judgment-log 152.9): 見本 18 のファイルは `testdata/tier3/ui-rich-paint.json` と `ui-rich-paint.frames` になった(`.frames` はバイトまで同じ。JSON は about の頭の語だけ)。表の `ui-aero` はこの日の前の名。xunit と koke-policy の見本の一覧も新しい名で、並びの位置が `ui-redeclare` の後に移った。
