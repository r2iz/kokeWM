<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# プレーン割り当てと VRR の判定表

[ADR-028](../adr/0028-planes-scanout-and-vrr.md) に対応する。スキャンアウト、カーソル、バッファ保持、VRR の条件を 1〜4 章で、組み合わせと状態遷移を 5 章で確認できる。

## 0. 読み方

画面に表示するまでに、プレーンの割り当てを二度確認する。まず [`output::planes::decide`](../../crates/kokewm-core/src/output/planes.rs) が、出力とフレームの条件から Smithay に試してもらうプレーンを選ぶ（`PlaneWish`）。その後、Smithay が実際に割り当てたプレーンと各要素の表示方法を [`PlaneOutcome`](../../crates/kokewm-core/src/output/scanout_planes.rs) から読む。

判定表は列ごとに上から順に読む。最初に一致した条件の理由を `kokectl debug frames` で確認できる。たとえば、キャプチャ中の HDR 出力では primary を合成する理由が `Capture` になり、カーソルを合成する理由は埋め込みの有無によって変わる。

`core/` は `crates/kokewm-core/src/`、`SU/` は `third_party/smithay/src/` を指す。設計の根拠は ADR-028 と[判断の記録](judgment-log.md)の J-1330〜J-1350 にある。

## 1. スキャンアウト

### 1.1 判定の入力

| フィールド | 値 | 取得方法 |
|---|---|---|
| `OutputFacts.encode.code_values_pass_through` | bool | `EncodePlan::code_values_pass_through()`。SDR の clamp では真、PQ と BT.2020 への変換では偽 |
| `OutputFacts.encode.blends_in_code_space` | bool | `EncodePlan::blends_in_code_space()`。SDR の clamp では真 |
| `OutputFacts.lut` | `Option<Arc<Lut3>>` | `OutputScene::corrected_by()`。出力のフレームにかけている 3D LUT（ADR-048）。HDR の間は `None` |
| `OutputFacts.depth` | `Bits8` / `Bits10` | `ScanoutChain::depth()` |
| `OutputFacts.transform` | Wayland の 8 種類の変換 | 出力の変換 |
| `OutputFacts.capture` | `None` / `NoCursor` / `Embedded` | 出力や領域を取得するキャプチャの `CursorMode`。専用レイヤーから取得するウィンドウ共有は除く（J-1333） |
| `OutputFacts.indicator` | bool | 画面にだけ描くものが出力に見えるか。キャプチャのバッジ、対象選択時の覆い、エージェントのパネル、ポリシーのオーバーレイ（ADR-047）。パネルが見える間は `cursor_plane` も `None` にする |
| `OutputFacts.locked` | bool | `app::lock` |
| `OutputFacts.cursor_plane` | `Option<Size<i32, OutputPhysical>>` | `ScanoutChain::cursor_plane()` が返す最大寸法。プレーンがなければ `None` |
| `OutputFacts.cursor_rest` | `Option<NotTakenAt>` | `CursorRest` が記録した休止中の失敗箇所（2.1） |
| `OutputFacts.cursor_throttled` | bool | VRR 適用後の時計の `holds_cursor()`（4.5） |
| `OutputFacts.settings` | `PlaneSettings` | `[scanout] direct`、`[scanout] overlay`、`[cursor] plane`。デフォルトではすべて有効。再読み込みの次のフレームから反映する（J-2163、J-2164） |
| `FrameFacts.framebuffer_effect` | bool | 背景を読み取る要素の `is_framebuffer_effect()` |
| `FrameFacts.post_pass` | bool | `elements::scene::ScenePost` によるズームや魚眼効果 |
| `FrameFacts.cursor` | `Hidden` / `Theme` / `Surface` / `Policy`（ポリシーの置き換え画像か、通常のカーソルが別の出力にあり装飾だけが見えるときのその画像） | `app::cursor::facts::scene_cursor_facts`（2.2） |
| `FrameFacts.cursor_corrected` | bool | カーソルプレーン用の画素に出力の LUT をかけ終えたか（`app::cursor::encoded`） |
| `FrameFacts.cursor_decoration` | `DecorationFacts { joined_size }`（なければ `None`） | ポリシーが、この出力に見える通常のカーソルに付けた装飾と、2 つを 1 枚にまとめた画像の大きさ。まとめられない装飾では `joined_size` が `None` |
| `FrameFacts.primary_candidate` | `Option<SourceFacts>` | 全画面の候補（1.3） |
| `FrameFacts.overlay_candidates` | `Vec<SourceFacts>` | 動画の候補。面積の大きい順に並べる（1.3） |
| `SourceFacts.buffer` | `NotDmabuf` / `Dmabuf(ScanoutEligibility)` | fourcc、色の表現、α、デコードの条件 |
| `SourceFacts.visual_identity` | bool | `VisualState` が恒等で通常の描画経路を使うか |
| `SourceFacts.uses_layer` | bool | `app::window_layers` がウィンドウのレイヤーを描くか |
| `SourceFacts.lock_surface` | bool | ロック画面のサーフェスか |

`Hidden` と `Metadata` のキャプチャは通常 `NoCursor` になる。ただし `[capture] policy_cursor = "embed"` で、最後に `Encode` を返した処理がポリシーのカーソルを埋め込んだ場合は `Embedded` とする。埋め込まずに `Encode` を返すと通常の判定に戻る。

### 1.2 出力ごとに許可するプレーン

| 順 | 条件 | primary | overlay | 理由 |
|---|---|---|---|---|
| 1 | `[scanout] direct = false` | 無効 | 無効 | `Disabled` |
| 2 | `capture` が `None` でない | 無効 | 無効 | `Capture` |
| 2' | `indicator` | 無効 | 無効 | `Indicator` |
| 3 | `locked` | ロック画面だけを候補に残して次の行へ | 無効 | `Locked` |
| 4 | `code_values_pass_through` が偽(HDR) | 無効 | 無効 | `Encode(Hdr)` |
| 4a | `lut` がある（ADR-048） | 無効 | 無効 | `Encode(Corrected)` |
| 5 | `depth` が `Bits10` | 無効 | 無効 | `Encode(Depth10)` |
| 6 | `framebuffer_effect` | 無効 | 無効 | `FramebufferEffect` |
| 7 | `post_pass` | 無効 | 無効 | `PostPass` |
| 7a | `cursor_decoration` があり通常のカーソルとまとめない（2.1 の後）、または `cursor` が `Policy` でカーソルを合成する | 無効 | 次の行へ | `CursorDecoration`（primary のみ） |
| 7b | `[scanout] overlay = false` | 次の行へ | 無効 | `OverlayDisabled`（overlay のみ） |
| 8 | そのプレーンの候補がない | 無効 | `ALLOW_OVERLAY_PLANE_SCANOUT` | `NoCandidate` |
| 9 | その他 | 候補が `Try` の場合のみ `ALLOW_PRIMARY_PLANE_SCANOUT` | `ALLOW_OVERLAY_PLANE_SCANOUT` | `Allowed` |

ロック画面も行 4〜7a の制約を受ける。制約に該当しなければ primary の理由は `Locked` で、ロック画面の候補が `Try` の場合だけフラグを立てる。`ALLOW_PRIMARY_PLANE_SCANOUT_ANY` と underlay は使わない。overlay は primary より下のプレーンを除外し、pixel blend mode が Pre-multiplied か属性のないものだけを使う。

### 1.3 サーフェスの選択と候補の判定

アプリは行 5、6 の条件でサーフェスを集める。`decide` は集めた候補に行 1〜4 を順に適用し、ロック中の通常ウィンドウを `Locked`、1.2 で禁止されたプレーンの候補を `PlaneBlocked` とする。最後に overlay で実際に試す件数を制限する。

| 順 | 条件 | 理由 |
|---|---|---|
| 1 | バッファが dmabuf でない(shm、単色) | `NotDmabuf` |
| 2 | `visual_identity` が偽（Wobbly、α、変形、メッシュなど） | `Effect` |
| 3 | `uses_layer`（レイヤーを使うウィンドウ） | `Layer` |
| 4 | `ScanoutEligibility::Ineligible(block)`。形式、色、α、representation のいずれかが不適合 | `Ineligible(ScanoutBlock)` |
| 5 | primary の候補が、出力全体を覆う最前面の全画面ウィンドウにもロック画面にも該当しない | `NotFullscreenTop`（収集時） |
| 6 | overlay の候補が直近 1 秒に新しいバッファを 20 回以上コミットしていない、または試せる候補のうち面積順で 5 番目以降 | `NotVideo`（収集時） / `OverlayLimit` |

primary の候補はツリー内の最も手前に見えるサーフェスで、不透明部分が出力全体を覆い、カーソル以外に手前の要素がないものに限る。サブサーフェスも対象になる。ツリー内のほかの dmabuf が色の制約に違反する場合も候補から外す（J-1854）。overlay には primary の候補を含めない。

`Rgb8` は `XRGB8888`、`ARGB8888`、`XBGR8888`、`ABGR8888` を指す。`Rgb10`、`Yuv`、`Other` は `Ineligible(Format)` になる。修飾子はここで制限せず、Smithay の `FormatUnsupported` を 3.4 で使う。

`Try` なら `Kind::ScanoutCandidate`、それ以外は `Kind::Unspecified` とする。Smithay は残った最後の要素を `Kind` にかかわらず primary に試すので、primary では 1.2 のフラグも必要になる。

### 1.4 L0 テストで確認する不変条件

| ID | 不変条件 |
|---|---|
| I1 | `capture != None` ⇒ primary と overlay のフラグは無効 |
| I2 | `locked` ⇒ ウィンドウのサーフェスは候補から除外する（ロック画面は対象）、overlay のフラグは無効 |
| I3 | `code_values_pass_through` が偽か、`lut` があるか、`depth == Bits10` ⇒ primary と overlay のフラグは無効 |
| I4 | `ScanoutEligibility::Ineligible(_)` ⇒ その候補は `Kind::Unspecified` |
| I5 | `blends_in_code_space` が偽 ⇒ カーソルはプレーンを要求しない |
| I6 | `framebuffer_effect` か `post_pass` ⇒ カーソル以外のフラグは無効 |
| I7 | `SKIP_CURSOR_ONLY_UPDATES` ⇒ カーソルがプレーンを使う設定で、`cursor_throttled` |
| I8 | どの決定にも理由が 1 つある(primary、overlay、カーソルのそれぞれ) |
| I9 | 通常のカーソルとまとめない装飾か、合成する置き換え画像が見える ⇒ primary のフラグは無効(行 1–7 に当たらなければ理由は `CursorDecoration`)。まとめた装飾か置き換え画像がプレーンを要求する ⇒ primary の判定は通常のカーソルと同じ |
| I10 | デコレーションカーソルは overlay の決定と候補の判定を変えない |
| I11 | 装飾（DECORATE）はカーソルの判定に影響しない。置き換え画像（REPLACE）の判定は、同じ大きさのテーマ画像と SDR では同じ。HDR ではプレーンを要求しない |

I8 では理由とフラグの組み合わせも検査する。primary が有効になる条件は `primary_candidate == Some(Candidate::Try)`、overlay が有効になる条件は `Allowed` または `NoCandidate` である。装飾の有無で 1.2 の判定が変わるのは primary だけである（J-4351）。

## 2. カーソル

### 2.1 出力ごとの判定

カーソルプレーンの判定は 1.2 から独立している。ズームや魚眼効果でもタイルのカーソルは歪めないため、通常どおりプレーンを試せる。10 ビット SDR でも使用できる。

| 順 | 条件 | 要求 | タイル | 理由 |
|---|---|---|---|---|
| 1 | カーソルが隠れている | なし | 描かない | `Hidden` |
| 2 | `[cursor] plane = false` | 合成 | 描く | `Disabled` |
| 3 | `capture == Embedded` | 合成 | 描く | `EmbeddedCapture` |
| 4 | `blends_in_code_space` が偽(HDR)。例外は [10 ビットの直接表示と HDR カーソル](deep-scanout.md) の条件を満たす通常のカーソルだけで、ポリシーの置き換え画像には例外がない | 合成 | 描く | `HdrOutput` |
| 5 | `transform != Normal` | 合成 | 描く | `Transform` |
| 6 | `cursor_plane` がない | 合成 | 描く | `NoPlane` |
| 7 | 直近 10 フレームのうち 2 回 `NotTaken` になった後の 10 フレーム | 合成 | 描く | `Resting(点)` |
| 8 | 2.2 の条件を満たさない | 合成 | 描く | `Misfit` に 2.2 の理由を入れる |
| 8a | 出力に LUT があり、補正した画素がない（ADR-048） | 合成 | 描く | `Corrected` |
| 9 | ほか | `ALLOW_CURSOR_PLANE_SCANOUT` を指定し、`cursor_throttled` なら `SKIP_CURSOR_ONLY_UPDATES` も指定する | 割り当てに失敗した場合だけ同じフレームで描画する | `Plane` / `NotTaken(点)` |

休止期間はキューに入ったフレームで数え、失敗箇所が同じかどうかは問わない。`SessionResumed`、`PowerOn`、`Woke`、モードやスケール、変換の変更で休止を解除する。描画エラー、再構築、色やプレーンの切り替えだけでは解除しない。装飾（DECORATE）を加えても、この表の判定は変わらない。装飾をまとめるか（`PlaneWish.joined`）は、判定の後で決める。カーソルがプレーンを要求し、`blends_in_code_space` が真で、`joined_size` がプレーンの最大寸法に収まるときにまとめる。

### 2.2 カーソル画像の適合条件

`app::cursor::facts::cursor_facts` が画像の寸法と形式を読み、`output::planes::misfit` が上から順に判定する。

| 入力 | 条件 | 結果 |
|---|---|---|
| テーマの画像 | 出力ごとに 1 テクセルを 1 物理画素に対応させた画像がプレーンの最大寸法に収まる（ADR-009 決定 1） | `Memory` の ARGB8888 として使用可能 |
| テーマの画像 | プレーンの上限を超える。`[cursor] size` の上限は 256 だが、DP-2 のスケール 1.5 では 171 でも 256 物理画素を超える | `TooLarge` |
| ポリシーの置き換え画像 | 絵の画素数と、出力で見せる物理画素数が異なる（宣言したスケールが違う画像、256 px で止めたツリー） | `Scaled` |
| ポリシーの置き換え画像 | プレーンの最大寸法を超える | `TooLarge` |
| ポリシーの置き換え画像 | ほか | `Memory` の ARGB8888 として使用可能 |
| クライアントのサーフェス | subsurface がある | `SurfaceTree` |
| クライアントのサーフェス | dmabuf | `Dmabuf` |
| クライアントのサーフェス | shm で ARGB8888 でない(XRGB8888 を含む) | `Format` |
| クライアントのサーフェス | `ScanoutEligibility` が `Eligible` でない。色管理の対象、α が straight か optical、representation のメタデータがある場合など | `Ineligible(ScanoutBlock)` |
| クライアントのサーフェス | `buffer_scale` や viewporter による拡大で、バッファと要素の物理サイズが異なる | `Scaled` |
| クライアントのサーフェス | プレーンの最大寸法を超える | `TooLarge` |
| クライアントのサーフェス | ほか | 通る(`Wayland(buffer)`) |

`CursorElement::underlying_storage` が `Wayland(buffer)` を渡す条件は、さらに切り抜きや回転がなく、stride が幅 × 4 バイトであること。Smithay の `copy_element_to_cursor_bo` が余白を画素としてコピーするのを防ぐ。条件を満たさなければ合成に戻す。

### 2.3 プレーンに割り当てられなかった箇所（`NotTaken`）

| 点 | Smithay の処理（`SU/backend/drm/compositor/mod.rs`） | 注入(FakeScanout) |
|---|---|---|
| `Claim` | プレーンの占有に失敗 | あり |
| `Allocate` | GBM の BO の確保 | あり |
| `Export` | FB の export | あり |
| `Copy` | CPU によるコピー | あり |
| `Test` | TEST_ONLY の commit | あり |
| `Unknown` | 結果とトレースから原因を特定できない | なし（L2 で別途検査） |

`try_assign_cursor_plane` が返すのは `Option` だけなので、実機の失敗箇所は `Unknown` になる。原因の特定だけを目的とする Smithay パッチは追加しない（J-1726）。`FakeScanout` では 5 か所の失敗を個別に再現する。

## 3. 表示結果とバッファの寿命

### 3.1 Smithay の結果を `PlaneOutcome` に変換する

`KmsScanout` が `RenderFrameResult` を次のように変換する。`allowed` には実際の描画時に許可された `PlaneFlags` を記録し、復旧直後の強制合成と割り当て失敗を区別する（J-1585、J-1592）。

| Smithay | `PlaneOutcome` |
|---|---|
| `primary_element` が `Swapchain` | `primary: Composited` |
| `primary_element` が `Element` | `primary: Scanout(ScannedOut { id, buffer })` |
| overlay の要素 | `overlays: Vec<ScannedOut>`。手前から順に並べる |
| カーソルプレーンに載った | `cursor: OnPlane` |
| overlay に載ったカーソル | `cursor: OnOverlay` |
| プレーンを許可したが primary に描いた | `cursor: NotTaken(点)`（2.3） |
| 見える `Kind::Cursor` があるがフラグで禁止された | `cursor: Composited` |
| 見える `Kind::Cursor` がない | `cursor: NotOffered` |
| `RenderElementPresentationState::ZeroCopy` | `elements[id] = ZeroCopy` |
| `Rendering { reason: None }` | `elements[id] = Rendering(None)` |
| `Rendering { reason: Some(FormatUnsupported) }` | `elements[id] = Rendering(FormatUnsupported)` |
| `Rendering { reason: Some(ScanoutFailed) }` | `elements[id] = Rendering(ScanoutFailed)` |
| `Skipped` | `elements[id] = Skipped` |

### 3.2 バッファの保持と解放（`app::scanout_holds`）

`ScanoutHolds` は出力ごとに 1 つあり、各項目にプレーンとフレーム ID を記録する。`Prep` は `Preparing`、`無` は参照がない状態、— はその遷移が起きないことを示す。KMS に渡した後の解放には、表示が置き換わった証拠 `ReplacedBy(FrameId)` か消灯の証拠 `Disabled` が必要になる。

| 事象 | `Prep` から | `Queued(n)` から | `OnScreen(k)` から | `Unknown(k)` から |
|---|---|---|---|---|
| H-E1 フレーム n の描画で割り当てに成功 | 前の `Prep` を解放して新しい `Prep` に置き換える | — フリップ待ちの間は `DrmPresenter` が draw を拒否する | そのまま | そのまま |
| H-E2 フレーム n のキュー登録に成功 | `Queued(n)` | — | そのまま | そのまま |
| H-E3 キュー登録に失敗（EACCES、EBUSY、`Inactive`）、または描画後にキュー登録せず破棄 | `無`(KMS に届いていない) | — | そのまま | そのまま |
| H-E4 n のフリップ(同じプレーン) | — | `OnScreen(n)` | k < n なら `無`(`ReplacedBy(n)`) | `無`(`ReplacedBy(n)`) |
| H-E5 n のフリップで、そのプレーンを使わなかった(合成に戻った、プレーンを消した) | — | — | `無`(`ReplacedBy(n)`) | `無`(`ReplacedBy(n)`) |
| H-E6 abandon 前のタイムスタンプを持つフリップイベントが遅れて届く | そのまま | そのまま | そのまま | そのまま(`core/app/tty/wake.rs` の規則で無視) |
| H-E7 復帰時に 3 リフレッシュ分待ってから `abandon_flip` を実行、またはサスペンドと復帰 | — | `Unknown(n)` | `Unknown(k)` | そのまま |
| H-E8 DPMS の消灯コミットが完了(`turn_off`) | `無` | — `turn_off` はフリップ待ちでないときだけ実行する | `無`(`Disabled`) | `無`(`Disabled`) |
| H-E9 取り外し時の消灯コミットに成功、または全出力を消灯 | `無` | — | `無`(`Disabled`) | `無`(`Disabled`) |
| H-E10 取り外し時の消灯コミットに失敗、または KMS がコネクタを検出できない | `無` | `Unknown(n)` | そのまま(`Unproven`) | そのまま(`Unproven`) |
| H-E11 H-E10 の後に該当 CRTC を含む構成のコミットに成功、またはデバイスを閉じた | — | — | `無`(`Disabled`) | `無`(`Disabled`) |
| H-E12 VT の pause | — | そのまま(`Unproven`) | そのまま(`Unproven`) | そのまま(`Unproven`) |
| H-E13 VT の activate と resume 後の最初のフリップ m | — | `無`(`ReplacedBy(m)`) | `無`(`ReplacedBy(m)`) | `無`(`ReplacedBy(m)`) |
| H-E14 色変更のコミット（modeset、ADR-008）または復帰時の色設定が完了 | `無` | — | 維持（解放条件を満たさない） | 維持（解放条件を満たさない） |
| H-E15 GPU の再構築(`LostRetired`) | そのまま | そのまま | そのまま | そのまま(KMS の側。ADR-021 決定 6) |
| H-E16 `LostUnproven` | そのまま | そのまま | そのまま | そのまま(何も解放しない。ADR-021 決定 11) |
| H-E17 正常終了 | `無` | `無`(`Disabled`) | `無`(`Disabled`) | `無`(`Disabled`。すべての CRTC を無効にするか fd を閉じた後) |
| H-E18 `Stop::Fatal` | fd を閉じるときに解放する | 同じ | 同じ | 同じ |
| H-E19 surface の破棄、client の切断 | そのまま | そのまま | そのまま | `Buffer` への参照を維持し、スキャンアウトでの使用が終わってから最後の参照を解放する |

同じバッファを次のフレームでも使うと、古い項目を外しても新しい項目が参照を持つ。`wl_buffer.release` と release point の通知は最後の `Buffer` の参照がなくなったときに限る。H-E14 の色変更はプレーンの FB を変更しないので、解放の根拠にはならない。

H-E10 では `disable_unproven` として `DrivenHeads` に参照を残し、チェーン自体は捨てる。チェーンが primary を占有したままだと H-E11 の再構成ができない。フリップ待ちで `turn_off` を呼べない場合もこの扱いにする。

### 3.3 バッファの寿命を検査する 13 ケース

| ケース | 対応する遷移 |
|---|---|
| (1) 全画面のクライアントが次のバッファを commit した直後に前のバッファを使い直す | H-E1、H-E2、H-E4 |
| (2) スキャンアウトから合成へ | H-E5 |
| (3) 合成からスキャンアウトへ | H-E1、H-E2、H-E4(`Queued` から) |
| (4) commit の失敗と `abandon_flip` | H-E3、H-E7、次のフリップで H-E4 / H-E5 |
| (5) 明示的同期の release point | H-E4。最後の参照がなくなった時点で release point を通知 |
| (6) テストで発生させたデバイスロストと `LostUnproven` | H-E15、H-E16 |
| (7) 同じバッファを 2 つの出力でスキャンアウトと合成 | 出力ごとの H-E4 と `ClientBuffersInFlight` |
| (8) 同じ出力でスキャンアウトとキャプチャ用の GPU 読み出しが重なる | キャプチャの始まりで H-E5(1.2 の行 2) |
| (9) 同じ `wl_buffer` の再 commit と違う release point | H-E1 と H-E4。通知は最後の参照がなくなった時点 |
| (10) surface の破棄と client の切断 | H-E19 |
| (11) overlay から合成に切り替えたフリップの後も GPU がバッファを読み続ける | H-E5 と `ClientBuffersInFlight` |
| (12) DPMS で消灯し、 `Disabled` で回収(census が 0) | H-E8 |
| (13) 取り外し時に消灯コミットが失敗したためバッファを保持し、次の構成で回収 | H-E10、H-E11 |

H-E6、H-E9、H-E12〜H-E14、H-E17 は個別のテストでも確認する。`core/app/output_planes/tests.rs` では実際の `wl_buffer.release` まで検査する。ケース 13 は TTY の出力を取り外して再接続する H08 も参照。

### 3.4 サーフェスごとの dmabuf feedback

`update_surface_primary_scanout_output` で主出力を選び、[`app::dmabuf::choose`](../../crates/kokewm-core/src/app/dmabuf.rs) がその出力での表示結果を判定する。

| 順 | 主出力でのサーフェスの状態 | 送る feedback |
|---|---|---|
| 1 | primary の出力がない(どの出力にも見えていない、出力が消えた) | render だけ |
| 2 | `Skipped`(見えていない) | 前のまま |
| 2a | `Try` だが `PlaneOutcome.allowed` がそのプレーンを許さなかった | 前のまま（J-1761） |
| 3 | プレーンが禁止されているか、サーフェスが対象外（1.2 の行 1〜7b、1.3 の行 2〜4） | render だけ |
| 4 | 候補でない(1.3 の行 1、5、6) | render だけ |
| 5 | `ZeroCopy` | scanout の tranche、render の tranche の順 |
| 6 | `Rendering(FormatUnsupported)`、`Rendering(ScanoutFailed)` | scanout の tranche、render の tranche の順 |
| 6a | `Rendering(None)` で dmabuf の形式または修飾子が primary のスワップチェーンと異なる | scanout の tranche、render の tranche の順 |
| 7 | `Rendering(None)` | render だけ |

`TrancheFlags::Scanout` の対象は primary ノードとする。primary の `IN_FORMATS` とレンダラーが読める形式の共通部分から、`primary_framebuffer_format` で不透明にした fourcc と修飾子がスワップチェーンに一致するものだけを選ぶ。overlay 固有の形式と暗黙の修飾子 `INVALID` は除く。overlay の候補にも同じ表を使う。ネストでは render だけを送る（J-1866〜J-1873、J-2034）。

`SurfaceFeedback` は出力ごとの候補と最後の通知を保持する。レンダラーの再構築後も、選択が変わったときだけ通知する。遅れて要求したクライアントには最新の選択を返す（J-2167、J-2168）。

出力が消えたときや、複数のサーフェスを 1 枚のレイヤーに描いたため個々の ID が見えなくなったときは、`OutputFeedback::hand_over` で別の出力の通知に切り替える。主出力が残らなければ render に戻し、古い scanout の通知を残さない（J-3081〜J-3083）。

## 4. VRR

### 4.1 出力ごとのモード

`OutputWishes::vrr_mode` は実行中の指定、セッション、`outputs.toml` のプロファイル、デフォルト値の順に選ぶ。`kokectl output NAME vrr off|on-demand|always [--save]` で変更する。

| `outputs.toml` の `vrr` | vrr_capable と範囲 | 要求 |
|---|---|---|
| どれでも | vrr_capable が 0、prop がない(HDMI)、範囲が読めない | 要求しない(INFO 1 回。範囲が読めないのは WARN 1 回) |
| `off` | 読めた | 要求しない |
| `on-demand` または `always` で `NeedsModeset` | 読めた | 有効に固定し、もともと必要な modeset で反映する |
| `on-demand`(デフォルト) | 読めた | 4.2 の開始条件を満たすときに要求する |
| `always` | 読めた | 4.2 の行 1–4 の禁止条件に該当しない限り常に要求する |

`NeedsModeset` は同じモニターを使う間だけ記憶する。禁止条件で一度無効にすると次の modeset まで戻せないため、この場合だけ禁止条件を適用しない。`off` の指定は常に優先する。

### 4.2 OnDemand の開始条件と禁止条件（`app::vrr`）

出力ごとに `State::vrr_facts` で条件を集め、`content_ask` が判定する。`[[vrr.rule]]` は `app_id` と `title` 全体を照合し、最初に一致した規則を使う。`*` は任意の文字列を表す。

| 順 | 条件 | 画面内容による要求(`content_requests_vrr`) | 種類 |
|---|---|---|---|
| 1 | DPMS で消灯中、head がない、またはセッションが非アクティブ | 偽 | 禁止（即時） |
| 2 | 画面ロック中 | 偽 | 禁止（即時） |
| 3 | 色変更(HDR の切り替えの途中) | 偽 | 即時に禁止。切り替え時の modeset に希望値を含める |
| 4 | オーバービュー（expo、switcher、cube）の表示中 | 偽 | 禁止（即時） |
| 5 | フォーカス中のウィンドウが `[[vrr.rule]]` の `vrr = "off"` に合う | 偽 | 普通(500 ms) |
| 6 | 最前面のウィンドウが全画面表示 | 真 | 普通 |
| 7 | フォーカス中のウィンドウが `[[vrr.rule]]` の `vrr = "on"` に合い、その出力に見えている | 真 | 普通 |
| 8 | フォーカス中のウィンドウが content-type `game` で、その出力で全画面か最大化 | 真 | 普通 |
| 9 | ほか | 偽 | 普通 |

### 4.3 開始と終了の待ち時間（`output::vrr::VrrDebounce`）

`In` と `Leaving(since)` では VRR を要求し、`Out` と `Cooldown(until)` では要求しない。通常の終了は 500 ms 待つ。禁止条件が成立したら直ちに終了する。

| 事象 | `Out` | `In` | `Leaving(s)` | `Cooldown(u)` |
|---|---|---|---|---|
| 要求が真になった(普通) | `In` | — | `In` | そのまま(u に `In` へ) |
| 要求が偽になった(普通) | — | `Leaving(now)` | — | — |
| 要求が偽のまま時刻 ≥ s + 500 ms | — | — | `Cooldown(now + 1 s)` へ移行し VRR を終了 | — |
| 時刻 ≥ u | — | — | — | 要求が真なら `In`、偽なら `Out` |
| 禁止が始まった | `Out` | `Cooldown(now + 1 s)` に移行して VRR を即時終了 | `Cooldown(now + 1 s)` | そのまま |
| 禁止が外れた | 現在の要求に従う | — | — | そのまま(cooldown に従う) |

終了時刻が予定より遅れても、実際の終了から 1 秒間は再開しない。500 ms の期限を過ぎたらまず終了処理を行い、次の処理で要求を再評価する。VT や DPMS から復帰した場合も同じ規則を使う。L0 ではロック、解除、200 ms のポップアップ、オーバービュー、色変更を 100 ms 刻みで進め、呼び出し順と回数を検査する。

### 4.4 VRR の 4 段階とフリップ

`HeadVrr` が希望値 `D`（`desired_vrr`）を管理する。`DrmPresenter::vrr()` は次のコミットの値 `P`（`prepared`）、キューにある値と `FrameId` の組 `Q`（`queued`）、最後のフリップで確認した値 `A`（`applied`）を返す。時計、presentation、カーソルの更新間隔に効くのは `A` だけである。

| 事象 | 変わるもの | 注 |
|---|---|---|
| V-E1 `D` が x に変化 | `D = x`。`D ≠ P` なら `KmsOrder` に TEST を要求 | `Q` があれば V-E2 |
| V-E2 その CRTC に保留中のフリップがある | フリップ後まで待つ | `Busy` |
| V-E3 Smithay の `current ≠ pending` | 次にフレームをキューに入れるまで待つ | `Busy`。次の modeset で `D` を反映 |
| V-E4 デバイスが非アクティブ | 再有効化後に改めて要求する | 古い世代は `Stale` |
| V-E5 modeset なしの TEST_ONLY に成功 | `P = x` | Smithay patch 13。modeset を予約しない |
| V-E6 TEST が `Refused` | 値は変えず `NeedsModeset` を記録 | 4.1 を適用 |
| V-E7 `P` を運ぶフレーム n をキューに入れた | `Q = (x, n)` | 画面に変化がなくても `crtc_change` でフリップする |
| V-E8 そのフレームを拒否された | `P = A` に戻し `Q` を消す | 次の機会に再試行。2 回続いたら希望値の変更か出力の再取得まで休止 |
| V-E9 n のフリップ | `A = x`、`Q` を消す | 値が変わった場合に推定と時計の履歴をリセット |
| V-E10 n の `abandon_flip` | `A` を変えない | 次のフリップで値を確認 |
| V-E11 DPMS で消灯 | `A` を維持 | 点灯時の modeset に `D` を含め、フリップで確認 |
| V-E12 VT の pause / activate | 停止中は試さない | 再開時の modeset に `D` を含め、フリップで確認 |
| V-E13 色の切り替え | 変更中は 4.2 の行 3 を適用。完了時に `ReadBack.vrr_enabled` と `A` を照合 | 不一致なら警告し全面合成する。変更完了で世代を進める |
| V-E14 構成の modeset | 最終状態に `D` を含める | フリップ後に `A = D` |
| V-E15 GPU の再構築 | すべて保持 | `try_vrr` を追加で呼ばない |

V-E7 では同じプレーンを使って GPU 処理なしでフリップできるため、VRR のために全面合成を強制しない（J-1565）。`Inactive` と `NotMaster` 以外の一時的な TEST エラーでは合成フレームを要求し、フリップ後に再試行する。連続 2 回（`REST_AFTER`）で休止し、希望値、出力の再取得、構成世代のいずれかに変化があれば再開する（J-2165）。

### 4.5 カーソルだけの更新を待たせる条件

| `A` | 画面の更新 | `cursor_throttled` | カーソルだけの更新 |
|---|---|---|---|
| 偽 | どれでも | 偽 | すぐ |
| 真 | `content_requests_vrr` が真 | 真 | 次に画面内容が変わるか、最後のフリップから最大待ち時間が経過するまで待つ。最大待ち時間はデフォルトで VRR 範囲内の最長間隔とし、`[vrr] cursor_max_interval_ms` で短縮できる |
| 真 | モードが `always` で直近 1 秒に画面内容を更新するフレームがある | 真 | 同じ |
| 真 | モードが `always` で画面内容が変化しない | 偽 | すぐ（デスクトップでは更新頻度が上がってもよい） |

`RedrawRequests::only_cursor` はポインターだけの移動を `ClockEvent::CursorMoved` として渡す。ドラッグアイコンの移動は画面内容の変更に含める。`holds_cursor()` が真の間だけ `SKIP_CURSOR_ONLY_UPDATES` を使い、期限が来たら解除する。別の出力の damage による描画は止めない。

## 5. 組み合わせと状態遷移

### 5.1 L0 で全通りを比較する 10 軸

| 軸 | 水準 | 写す先 |
|---|---|---|
| キャプチャ | なし / メタデータか隠す / 埋め込み | `OutputFacts.capture`: `None` / `NoCursor` / `Embedded` |
| 候補 | なし / 全画面の dmabuf / 動画の overlay | `primary_candidate` / `overlay_candidates` |
| 出力の色 | SDR 8 ビット / SDR 10 ビット / HDR | `encode` の 2 つの性質と `depth` |
| VRR | 非対応 / 対応しているが無効 / 適用済み・更新を制限 | 適用状態と `cursor_throttled` |
| フレームバッファの効果 | なし / あり(backdrop の Invert) | `framebuffer_effect` |
| カーソル画像の提供元 | テーマ / クライアント等倍 / クライアント拡大 / 隠れている | `FrameFacts.cursor` |
| 変換 | Normal / 90 | `transform` |
| 候補ウィンドウに適用する M4 のエフェクト | 恒等 / 恒等でない | `visual_identity` |
| lock | なし / あり | `locked` |
| 候補のバッファ形式 | Rgb8 / Yuv か Rgb10 | `SourceFacts.buffer` の色と形式の判定 |

3 × 3 × 3 × 3 × 2 × 4 × 2 × 2 × 2 × 2 = 10,368 通りについて 1.4 を検査し、[期待値](../../crates/kokewm-core/tests/golden/planes.txt) と比較する。各行は入力、`=>`、フラグ（`P`、`O`、`C`、`C+skip`）、3 つの理由、候補ごとの結果を示す。更新には `KOKE_REGEN=1` を使う。

テーマ画像は 24 × 1.5 = 36 px、クライアント画像は 32 px の shm ARGB8888（拡大時 64 px）、プレーンは 256 px とする。NV12 と Rgb10 の判断が一致することも検査する。VRR 非対応と無効はともに `cursor_throttled` が偽になる。後処理、設定による無効化、カーソルプレーンなしのケースは 1.2 と 2.1 の個別テストで扱う。

### 5.2 L2 の組み合わせ（FakeKms と FakeScanout）

5.1 に出力、割り当ての失敗、デバイスロストの発生箇所を加えた 13 軸を使う。P01〜P32 は以下の条件で成立する値の対 680 組をすべて含む。H01〜H08 を加えて計 40 ケースとする。

- DP-2 は 4K 144 Hz、スケール 1.5、VRR 対応。DP-4 と HDMI-A-2 は 1080p 60 Hz。HDR と VRR は DP-2 だけで試す。
- 候補がなければ入力は Rgb8 とする。primary の拒否は全画面、overlay の拒否は動画、カーソルの拒否は表示中のカーソルに限る。
- 各ケースでフラグ、実際の割り当て、保持、`ZERO_COPY`、VRR、タイルの描画を比較する。復旧後は `gpu.devices == 1` とし、障害のない場合から modeset が増えないことを確かめる。

| # | 出力 | キャプチャ | 候補 | 色 | VRR | カーソル | 変換 | ウィンドウの効果 | fb の効果 | lock | 入力 | プレーン割り当て時に注入する障害 | デバイスロストの発生箇所 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| P01 | DP-2 | なし | なし | SDR8 | 無効 | テーマ | Normal | 恒等 | なし | なし | Rgb8 | なし | 準備の前 |
| P02 | DP-2 | メタデータ/隠す | 全画面の dmabuf | SDR10 | 適用済み・更新を制限 | クライアント等倍 | 90 | 恒等でない | Invert | あり | Yuv/Rgb10 | primary の割り当て失敗 | queue の前 |
| P03 | DP-2 | 埋め込み | 動画の overlay | HDR | 無効 | クライアント拡大 | 90 | 恒等 | Invert | なし | Yuv/Rgb10 | カーソル NotTaken | queue の後 |
| P04 | DP-2 | なし | 全画面の dmabuf | HDR | 適用済み・更新を制限 | 隠れている | Normal | 恒等でない | なし | あり | Rgb8 | なし | 置き換えの前 |
| P05 | DP-2 | なし | 動画の overlay | SDR10 | 無効 | クライアント等倍 | Normal | 恒等 | なし | あり | Rgb8 | すべての overlay で割り当て失敗 | pause の間 |
| P06 | DP-2 | なし | なし | SDR10 | 適用済み・更新を制限 | クライアント拡大 | 90 | 恒等でない | なし | なし | Rgb8 | カーソル NotTaken | DPMS の消灯処理中 |
| P07 | DP-4 | なし | なし | SDR8 | 非対応 | クライアント等倍 | 90 | 恒等でない | Invert | あり | Rgb8 | なし | queue の後 |
| P08 | DP-4 | メタデータ/隠す | 動画の overlay | SDR8 | 非対応 | 隠れている | Normal | 恒等 | なし | なし | Yuv/Rgb10 | すべての overlay で割り当て失敗 | queue の前 |
| P09 | DP-4 | 埋め込み | 全画面の dmabuf | SDR8 | 非対応 | テーマ | Normal | 恒等でない | Invert | あり | Rgb8 | primary の割り当て失敗 | DPMS の消灯処理中 |
| P10 | DP-4 | 埋め込み | なし | SDR10 | 非対応 | 隠れている | 90 | 恒等 | なし | なし | Rgb8 | なし | 置き換えの前 |
| P11 | DP-4 | メタデータ/隠す | なし | SDR8 | 非対応 | クライアント拡大 | Normal | 恒等 | なし | あり | Rgb8 | カーソル NotTaken | pause の間 |
| P12 | DP-4 | メタデータ/隠す | 全画面の dmabuf | SDR10 | 非対応 | テーマ | 90 | 恒等 | Invert | なし | Yuv/Rgb10 | primary の割り当て失敗 | 準備の前 |
| P13 | HDMI-A-2 | なし | なし | SDR8 | 非対応 | テーマ | Normal | 恒等 | なし | なし | Rgb8 | カーソル NotTaken | queue の前 |
| P14 | HDMI-A-2 | メタデータ/隠す | 全画面の dmabuf | SDR10 | 非対応 | クライアント拡大 | 90 | 恒等でない | Invert | あり | Yuv/Rgb10 | なし | pause の間 |
| P15 | HDMI-A-2 | 埋め込み | 動画の overlay | SDR8 | 非対応 | クライアント等倍 | Normal | 恒等でない | なし | なし | Rgb8 | すべての overlay で割り当て失敗 | 準備の前 |
| P16 | HDMI-A-2 | なし | なし | SDR8 | 非対応 | 隠れている | Normal | 恒等 | Invert | なし | Rgb8 | なし | DPMS の消灯処理中 |
| P17 | HDMI-A-2 | なし | 全画面の dmabuf | SDR8 | 非対応 | クライアント拡大 | Normal | 恒等 | なし | なし | Yuv/Rgb10 | primary の割り当て失敗 | queue の後 |
| P18 | HDMI-A-2 | メタデータ/隠す | 動画の overlay | SDR8 | 非対応 | テーマ | Normal | 恒等 | Invert | なし | Yuv/Rgb10 | すべての overlay で割り当て失敗 | 置き換えの前 |
| P19 | DP-2 | メタデータ/隠す | なし | HDR | 無効 | テーマ | Normal | 恒等でない | なし | なし | Rgb8 | なし | queue の前 |
| P20 | DP-2 | メタデータ/隠す | なし | SDR10 | 適用済み・更新を制限 | テーマ | Normal | 恒等 | なし | なし | Rgb8 | なし | queue の後 |
| P21 | DP-2 | メタデータ/隠す | 動画の overlay | HDR | 無効 | クライアント等倍 | Normal | 恒等 | なし | なし | Yuv/Rgb10 | すべての overlay で割り当て失敗 | DPMS の消灯処理中 |
| P22 | DP-2 | 埋め込み | 動画の overlay | SDR8 | 適用済み・更新を制限 | テーマ | Normal | 恒等 | なし | なし | Rgb8 | なし | pause の間 |
| P23 | DP-2 | 埋め込み | なし | SDR8 | 無効 | クライアント拡大 | Normal | 恒等 | なし | なし | Rgb8 | なし | queue の前 |
| P24 | DP-2 | なし | 全画面の dmabuf | SDR8 | 無効 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | primary の割り当て失敗 | 置き換えの前 |
| P25 | DP-2 | なし | 全画面の dmabuf | SDR8 | 無効 | クライアント等倍 | Normal | 恒等 | なし | なし | Rgb8 | カーソル NotTaken | 置き換えの前 |
| P26 | DP-2 | なし | 全画面の dmabuf | HDR | 無効 | テーマ | Normal | 恒等 | なし | なし | Rgb8 | primary の割り当て失敗 | pause の間 |
| P27 | DP-2 | なし | なし | HDR | 適用済み・更新を制限 | クライアント拡大 | Normal | 恒等 | なし | あり | Rgb8 | カーソル NotTaken | 準備の前 |
| P28 | DP-2 | なし | 動画の overlay | SDR8 | 適用済み・更新を制限 | クライアント拡大 | 90 | 恒等 | なし | なし | Rgb8 | すべての overlay で割り当て失敗 | queue の後 |
| P29 | DP-2 | なし | なし | SDR8 | 無効 | クライアント拡大 | Normal | 恒等 | なし | なし | Rgb8 | なし | 置き換えの前 |
| P30 | DP-2 | なし | なし | SDR8 | 無効 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | なし | 準備の前 |
| P31 | DP-2 | なし | なし | SDR8 | 無効 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | なし | queue の後 |
| P32 | DP-2 | なし | なし | SDR8 | 無効 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | なし | pause の間 |

`testkit::combinations` と `app::tty::gpu_tests::combinations` は、キャプチャに image-copy クライアント、動画に 64 × 48 のサブサーフェス 24 枚、ウィンドウの効果に不透明度 0.5、背景の効果に `--debug-invert` を使う。スケール 1.5 の等倍は物理 48 px を論理 32 px に対応させる。

TTY の SDR 出力は 8 ビットなので、SDR10 の 7 ケースはほかの条件でも直接表示が止まることを確認し、8 ビットで実行する。深度だけを 10 ビットに変えたテストでは、色との不一致で黒く合成し、8 ビットに戻すと直接表示を再開する。`Encode(Depth10)` 自体は L0 と `app::output_planes` の L2 で確認する。

Yuv/Rgb10 の組み合わせは直接表示できない shm で代用する。別のテストで 10 ビットの RGB をインポートできても直接表示はしないことを確認する（`a_client_dmabuf_of_10_bit_rgb_is_imported_and_leaves_the_scanout_alone`、J-2576）。NV12 は GPU のアロケーターが LINEAR で作れないためこのテストには含めない。

3 条件以上が同時に変わるケースは次の表で確認する。

| # | 画面の更新 | 見るもの |
|---|---|---|
| H01 | DP-2 の SDR8 で VRR を適用し、カーソルプレーンを使用。全画面スキャンアウト中にメタデータ方式のキャプチャを開始し、終了する | 開始直後のフレームで全面合成に切り替え、終了後にスキャンアウトに戻る。capture-only の submit では古いシーンをエンコードしない（ADR-028 決定 12） |
| H02 | 同じバッファを DP-2 でスキャンアウト、DP-4 で合成 | 出力ごとのバッファ保持と `ClientBuffersInFlight` を確認。両方の処理が終わってから release する |
| H03 | スケール 1.5 の DP-2 と 1.0 の DP-4 の境界をカーソルがまたぐ。両方でカーソルプレーンを使用 | 画像サイズが各出力に合い、見える部分がそれぞれ 1 回だけ表示される |
| H04 | ロック画面を全画面でスキャンアウトし、テーマのカーソルを表示 | 通常のウィンドウを候補から外し、ロック画面のサーフェスを候補に残す。overlay は使わず、VRR は直ちに解除する |
| H05 | VRR を適用した全画面スキャンアウト中に SDR から HDR へ切り替える | スキャンアウトは `Encode` で停止し、カーソルは `HdrOutput` で合成する。切り替え中は VRR を禁止し、modeset に希望値を含める。完了時に適用値と読み戻した値を照合する |
| H06 | 全画面のスキャンアウト中に DPMS で消灯して再点灯する | H-E8 の `Disabled`、census が 0、再点灯後にスキャンアウトを再開 |
| H07 | VRR を適用した全画面スキャンアウト中に VT を往復 | H-E12、H-E13、V-E12 |
| H08 | スキャンアウト中の head を取り外す際に消灯コミットが拒否される | H-E10、次の構成で H-E11 |

H01 ではスクリーンショットにも古いシーンを使わず、全面を描き直す。H08 は DPMS と物理的な取り外しの両方で試す。DP-2 の消灯を拒否した状態で出力を外し、GPU を再構築しても参照が残ること、再接続して同じ CRTC を設定すると参照が外れることを確認する。

### 5.3 L2 の状態遷移と障害の注入

#### (1) KMS の操作順

保持は 3.2、VRR は 4.4 の全事象を対象にする。`KmsOrder` はデバイス単位で次の順序を守る。

| 操作 | 対象の CRTC がフリップ待ち | 保留なし | デバイスが非アクティブ | 世代が古い(`Prepared`、`VrrTry`) |
|---|---|---|---|---|
| `present(head)` | `DrmPresenter` が拒否 | 実行 | 断る(`Inactive`) | —(世代を持たない) |
| `try_vrr(head, on)` | フリップの後に回す(`Busy`) | 実行 | activate の後に回す | 捨てて試し直す(`Stale`) |
| `switch_color(head, …)` | フリップの後に回す(`when_idle`) | 実行 | `Inactive`（再開時に反映、ADR-008） | — |
| `turn_off(head)` | フリップの後に回す | 実行 | 断る | — |
| `test(prepared)` | すべての CRTC でフリップが完了するまで待つ | 実行 | 試さない(`Unavailable`) | `Stale` |
| `apply(prepared)` | `test` に続けて、間に別の操作を入れない | 実行 | `Unavailable` を返し、適用しない | `Stale` |

`test` と `apply` は `KmsOp::Configure` として一続きで実行する。hotplug、VT の停止と再開、色変更の確定、構成の適用で世代を進める。`KmsOrder::before_apply` が `Stale` か `Inactive` を返せば何も適用しない。待機中の要求が古くなればフリップを待たずに `Ready::Stale` で返す。

同期の `configure_now` はフリップ待ちでも実行できる（J-1981）。このときは消灯を証明できないため H-E10 として参照を残す。古いフリップでは外さず、新しい構成が同じ CRTC を使うときに H-E11 として回収する。`H-never-queued` が禁止するのは draw、queue、`turn_off`、色のコミットである。

#### (2) 障害の注入箇所と期待する結果

| 点 | 注入 | 期待 |
|---|---|---|
| prepare: 形式がない | FakeKms でプレーンの対応形式を空にする | `PrepareError`、どの出力も消灯しない、modeset 0 |
| prepare で FB をエクスポートできない | FakeKms の `refuse_framebuffers` | `PrepareError`。出力は消灯しない |
| TEST の拒否 | FakeKms の拒否ルール | `Refused { errno }`、modeset 0、前の構成のまま |
| TEST: `Inactive`、`NotMaster` | テスト用デバイスの状態 | `Unavailable` として拒否と区別する |
| queue: EACCES、EBUSY、`Inactive` | FakeScanout | H-E3、`Prep` を落とす、presentation は discarded、VRR は V-E8 |
| フリップが届かない | テスト用の vblank を止める | 復帰時に 3 リフレッシュ分待ってから `abandon_flip`(H-E7、V-E10) |
| flip: 遅れて来る | 古い時刻の事象 | H-E6、無視 |
| flip: `abandon_flip` の後に来る | 古い時刻の事象 | 状態は変えず、次の queue を誤って完了扱いにしない |
| カーソルの `NotTaken` | 2.3 の 5 か所 | 同じフレームで一度だけ合成。直近 10 フレームに 2 回なら次の 10 フレームは休止 |
| すべての overlay で割り当てに失敗 | FakeScanout | 合成、プレーンの切り替え（ADR-028 決定 12）、overlay の保持は H-E5 |
| 適用途中の失敗 | 2 台目の `refuse_prepared_chains` または最初のフレームを拒否 | `ApplyError::Failed` に出力と `Chain` / `FirstFrame` を記録し復元 |
| 復元の失敗 | `refuse_chains` | `ApplyError::RollbackFailed { off }` をログと `kokectl` に報告 |

`set_primary_formats` で形式を空にすると `PrepareError::NoPrimaryFormat` になる。TEST の拒否では修飾子の候補をすべて試した後に `Refused { errno: EINVAL }` を返す。復元失敗時は IPC の `failed`、ERROR ログ、消灯した出力とほかの出力の状態まで照合する。

#### (3) 複数の状態が同時に変わる場合

| 事象 | primary のスキャンアウト | overlay | プレーンのカーソル | 適用済みの VRR |
|---|---|---|---|---|
| キャプチャの始まり / 終わり | 開始直後のフレームで全面合成に切り替え、終了直後のフレームでスキャンアウトを再開 | 同じ | 1.1 で `Embedded` なら合成、ほかはプレーンを許可 | 変わらない(キャプチャは禁止でない) |
| lock / 解除 | ロック中は通常のウィンドウを候補から外し、ロック画面のサーフェスを候補に残す。解除後は元に戻す | 止まる / 戻る | テーマのカーソルはプレーンを使い続ける | ロック時は直ちに終了。解除後は開始条件とクールダウンに従う |
| 色の切り替え(SDR → HDR → SDR) | `Encode` で止まる / 戻る | 同じ | `HdrOutput` で合成 / 戻る | 切り替え中は禁止。切り替え時の modeset に希望値を含め、完了時に V-E13 の照合を行う |
| GPU の再構築 | バッファの保持状態は変えない。最初のフレームは合成し、次からは通常の条件で判定する | 同じ | 最初のフレームは合成、次からプレーン | 値は変わらず、`try_vrr` の呼び出しも増えない |
| VT の往復 | H-E12、H-E13 | 同じ | activate の後の最初のフレームからまた試す | 非アクティブ時は禁止。activate の後は V-E12 |
| DPMS による消灯と再点灯 | H-E8 / 再点灯後に再開 | 同じ | 再点灯後に試す | 消灯中の出力では禁止。再点灯時の modeset に希望値を含める |
| hotplug(ほかの head) | その head は H-E9 か H-E10。ほかの head はそのまま | 同じ | ほかの head はそのまま | 世代が進み、待っていた `VrrTry` は `Stale` で試し直す |

#### (4) 複数の出力

H02 では同じバッファを別の出力で直接表示と合成に使い、両方の処理が終わるまで保持する。出力をまたぐウィンドウは、ウィンドウが画面全体を覆う出力でのみ primary の候補になる。H03 では各出力に合う大きさのカーソルを用意し、境界で重複や欠落がないことを確かめる。

#### (5) IPC から障害を注入する 6 か所とリソース数

| 点 | その時の状態 | 期待 |
|---|---|---|
| 準備の前 | 構成の `prepare` の前 | 新しいレンダラーの対応形式を使って準備する。試行結果には依存しない |
| queue の前 | draw した後 | `Prep` を解放し（H-E3）、次のフレームは全面合成する |
| queue の後(フリップ待ち) | `Queued(n)` | H-E15 のまま、n のフリップで `OnScreen` |
| 置き換えの前 | `OnScreen(k)` で次のフレームが置き換える前 | フリップで置き換わるまでバッファを解放しない |
| pause の間 | VT の pause | H-E12 と H-E15、activate 後の最初のフリップで解放する |
| DPMS の消灯処理中 | `turn_off` の途中 | 消灯が完了すれば H-E8、それまでは保持を続ける |

IPC は draw と queue の間には届かないため、queue 前の障害はウィンドウのコミット後、提示前に注入する。P01、P12、P15、P27、P30 では再構築が構成の準備より先に完了したことを `recovery.rebuilds() >= 1` で確認する。`app.scanout_holds`、FB、カーソル BO、DRM と dmabuf の fd を数え、20 回の再構築で増加が止まることを確認する。

[`testkit::state_tables`](../../crates/kokewm-core/src/testkit/state_tables.rs) の 98 行は `Row { proofs }` で検査と対応付ける。V-E9 は VRR が変わったフリップで推定履歴が切れること、F-prepare-export は FB 作成の失敗、F-rollback は復元できなかった出力の特定、I-before-prepare は構成前の再構築を検査する（J-2187）。
