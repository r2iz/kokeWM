<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# CP-M5b-4 の Codex の見直しと直し(記録)

- ステータス: 記録(2026-10-22、CP-M5b-4 の直しの統合の時点。コミット「CP-M5b-4 fixes: surfaces drawn in a window's layer get the render tranche, a covered HDR window no longer tone maps the captures, the review's triage」)。M5b の波 4 の Codex の見直しの仕分けと、確かな major の直し(K1-1、K2-1、K3-1)の記録。
- 範囲: ブランチ `m3` の 59d8c7d(M5b の波 4)。Codex は 3 つの束を読むだけで見た(m5b-plan 5 章の CP-M5b-4 の点: 恒等の規則と SDR を変えないこと、層の出力に依らないこと、キャプチャの道、color-representation の結線、dmabuf feedback の広告、直接スキャンアウトの規則)。束の中身は答えの指摘と仕分けから読める範囲で書く: **K1**(W1 と W2: 色の要素、曲線の窓の素の層、概観の縮図、効果の面と網と立方体の面、J-3007 の写し)、**K2**(W3 のキャプチャの道と遅れ、カーソルの surface、Q5 の結線の pre-commit の `pixel_format` の検べと post-commit の plan の順)、**K3**(W4 の YUV と FP16 の広告、`TRANSFER_DST`、scanout の tranche、W5 の直接スキャンアウトの規則と HDR で面を止める条件、ゴールデンの理由の名)。束を回した後に、CP-M5b-3 の次の直しの束と不安定な試験(コミット「CP-M5b-3 fix batch: non-finite samples read as 0, FP16 and HDR10 L3s, extended_target_volume, cube faces and cursors in color, test flakes: expo, starts, wobble losses, IME census, C# status, cast gaps」)が入った。仕分けは 59d8c7d で読み、直しも 59d8c7d の上で作り、統合はその束のコミットの上で行った。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5b-4/{K1,K2,K3}.md`(と `.err`、`.exit`、`.pid`)、直しの作業者の patch とログと赤 `target/m5b/cp4-fix/`(`K1.patch`、`K2.patch`、`K3.patch`、`K*-logs/`、`red/K*-1/`)、統合の門 `target/m5b/wave5/integ2/`。
- 判断: `docs/design/judgment-log.md` の 53 章(J-3064–J-3092)。53.1 が仕分け、53.2–53.4 が直しの作業者 K1、K2、K3 とその見直し手、53.5 が統合。
- 略: m5b-plan の略(`KC/`、`KCO/`、`KG/`、`KR/`、`CM`)と同じ。`K1-1` は束 K1 の 1 番目の指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 3 つの束。どれも 1 回目で終了コード 0(やり直しはない)。Codex は読むだけで、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。stderr にあるのは終わりの MCP のセッションの DELETE への HTTP 501(K1、K2)と、関わりのない MCP の接続の誤りと設定の警告(K3)だけで、見直しの中身に関わらない。
- **指摘**: 13 件(Codex の重さ: critical 0、major 12、minor 1)。束ごとに K1 6、K2 4、K3 3。
- **仕分けの後**: critical 0、**major 9**、minor 4。判定は確か 6(K1-1、K1-2、K1-3、K1-5、K2-1、K3-1)、重複 7(K1-4、K1-6、K2-2、K2-3、K2-4、K3-2、K3-3)。下げたのは major → minor 3 件(K1-2、K1-3、K1-5)。
- **確かな major で新しいもの**(3 件。**どれも閉じた**。4 章): **K1-1** と **K3-1**(同じ穴を 2 つの束が見た: 曲線の窓の素の層 `OutputElement::Layer` で描かれた surface は自分の素の id の結果がなく、dmabuf feedback が前の scanout の tranche のまま残る。J-3007 の写しが `ColorSurface` にしか効かなかった。m5a-tables 3.4、ADR-028 決定 11)、**K2-1**(前の不透明な SDR の窓にすっかり覆われた HDR の窓が、出力のキャプチャをトーンマップのままにする。ADR-029 決定 25 と m5b-plan 4.11 の「見えている間」)。
- **重複の major**(6 件。**どれも閉じた**): CP-M5b-3 の次の直しの束(作業者 FB1、FB2。judgment-log 52 章)が受け持った開いた項と同じ。K1-4 と K2-2(立方体の面の YCbCr と D-2。J-2930、J-2972)、K1-6(J-2929)、K2-3 と K3-2(カーソルの surface の色。J-2918)、K3-3(J3-2 のタグなしの FP16 の非有限の値。J-2901)。minor の重複の K2-4(J-2951 の R-1)も閉じた。
- **後に回すもの**(5 章): minor の K1-2、K1-5 は次の直しの束、K1-3 は single-pixel の global を足す作業の前提。
- **ユーザーに聞くこと**: ない。どの直しもユーザーの決めたことを変えない(goal の下の推奨の採用。出どころ A)。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| K1 | W1 と W2(`KC/elements/color.rs`、`scene.rs`、`overview.rs`、`cube.rs`、`KC/output/render_state.rs` の J-3007 の写し、`KC/app/window_layers.rs`) | gpt-6.1-sol、fast | 200,659 | 0 / 6 / 0 | 0 / 3 / 3 | 4 / 0 / 0 / 2 |
| K2 | W3(`KC/app/capture.rs`、`KC/app/color/hdr_content.rs`、`KC/app/capture/tone.rs`)、カーソルの surface、Q5 の結線(`KC/app/color/representation.rs`) | gpt-6.1-sol、fast、medium、read-only | 213,093 | 0 / 3 / 1 | 0 / 3 / 1 | 1 / 0 / 0 / 3 |
| K3 | W4 と W5(`KC/vk_smithay/formats.rs`、`KC/app/dmabuf.rs`、`KC/output/planes.rs`、`KC/app/color/scanout.rs`) | gpt-6.1-sol、medium(Codex v0.163.0) | 190,244 | 0 / 3 / 0 | 0 / 3 / 0 | 1 / 0 / 0 / 2 |

- K1 の仕分けでは、どの指摘も 59d8c7d のコードを `git show` で読んで確かめた。K1-3 は、kokeWM が wp_single_pixel_buffer_manager_v1 を広告していない(crates に `SinglePixelBufferState` がない)ので、今のクライアントからは届かない。
- K2 の残りの重点(pre-commit の `pixel_format` の検べ、post-commit の plan の順、クライアントからの crash の道)は、コードを読んで Codex と同じく問題なしと見た。
- K3 で Codex が整合と見た点(YUV と FP16 は Supported の組だけ、YUV の modifier は 3 つの候補だけ、J-2900 の `TRANSFER_DST`、scanout の tranche は RGB8 だけ、HDR で面を止める条件、ゴールデンの理由の名 Source → Ineligible(Format))は、`formats.rs` と `dmabuf.rs` で読んで確かめた。

## 2. 仕分けの規則

- どの指摘も、Codex が引いた行を 59d8c7d のコード(`git show 59d8c7d:<path>`)と記録(ADR-028、ADR-029、m5a-tables、m5b-plan、頭の記録の開いた項、judgment-log 51 章)で読んで確かめた。仕分けではビルドも試験も回していない。
- 重さは cp-m5b-3-review 2 章と同じ物差し: 製品が正しく試験や記録の覆いだけが弱いもの、普通の構成で届かないもの、一時的で自ずと直るものは minor。決めた規則を持続的に破るもの(K1-1、K3-1: m5a-tables 3.4、ADR-028 決定 11。K2-1: ADR-029 決定 25)は major。
- 重複は m5b-plan の頭の記録「M5b の波 4 の統合」の開いた項(J-3012)と、そのとき並べて走っていた CP-M5b-3 の次の直しの束の持ち場と照らした。
- 直しはどれも試験を先に書く。ユーザーが自分で決めたことを変える直しはない。

## 3. 仕分けの表

### 3.1 K1(W1 と W2: 色の要素と曲線の窓の素の層)

Codex の 6 件(critical 0 / major 6)は、仕分けの後 major 3(K1-1、K1-4、K1-6)と minor 3(K1-2、K1-3、K1-5)。確か 4、重複 2。新しい確かな major は K1-1 だけ(J-3007 の直しが Layer の道に届いていない)。

| ID | Codex の重さ | 仕分けの重さ | 判定 | 根拠 | 直しと時期 |
|---|---|---|---|---|---|
| K1-1 | major | major | 確か(新しい) | J-3007 の素の ID への写し(render_state.rs:564)は ColorSurface だけに効く。曲線で見える surface が 2 つ以上の窓は OutputElement::Layer で描かれ(scene.rs:1290)、LayerElement は元の surface の ID を持たない。そのため dmabuf::frame は shown=None になり、primary_output が主の出力を外して render の feedback を送らない。前の scanout/overlay の tranche が、窓が PQ の間ずっと残る(J-3007 と同じ仕組み)。動画の subsurface が HDR になる場面で届く。m5a-tables 3.4 を持続的に破る | 試験を先に書く: 2 つの surface の全画面の窓が恒等で scanout/overlay の tranche を受けた後に PQ にし、Layer で描かれたフレームで render の tranche だけが届くことを見る L2(output_planes/tests)。直し: LayerElement に描く surface の素の ID を持たせ、OutputElement の「見せる素の ID」の口で present が写す(Skipped は Skipped、ほかは Rendering(None))。**閉じた**(4.1) |
| K1-2 | major | minor(下げた) | 確か | Turn::Later の縮図は古い revision の画像なのに、適応は窓の今の plan から作る(overview.rs:50)。Kept と SceneThumbnail は decode を持たない。起きるのは、7 つ以上の窓が同時に変わる中で記述が変わったときだけで、最長でも ceil(n/6) フレームの一時的な色の誤り | 次の直しの束。L2: 7 窓で枠を使い切り、PQ→タグなしとタグなし→PQ で、待たされた縮図の adapt が画像の revision の decode からのものであることを見る。直し: Kept と SceneThumbnail に写した層の decode の列を持たせ、適応はそこから作る。J-2926 に注 |
| K1-3 | major | minor(下げた) | 確か | format_of は single-pixel buffer を知らないので、decode がなく、PlannedColors も None を返し、solid_in の道(J-2917)は製品では通らない。効果と cube の単色も素のまま(J-2917 の残り)。ただし kokeWM は wp_single_pixel_buffer_manager_v1 を広告していない(crates に SinglePixelBufferState がない)ので、クライアントからは届かない | 後に回す: single-pixel の global を足す作業の前提として記録する(plan の形式を「画素のバッファ」と「単色」に分け、単色は有界の UNORM の decode にし、効果と cube にも solid_in を当て、実のバッファで L2)。今は J-2917 と J-2954 に注を足すだけ |
| K1-4 | major | major | 重複(J-2930、cube の面の YCbCr の穴。J-2972、J-3003 の残り) | cube の面は surface ごとに適応し、NV12/P010 は DrawOp::Plane では描かれず消える。どちらも既知の開いた項 | 並行の直しの束が受け持つ。渡す注: cube の層は popup のない surface の木だけにする。半透明の重なりと YUV の投影は別の L3 で見る。**閉じた**(作業者 FB2: 面が描けない窓は窓の素の層の面 1 つ。層の popup は面に写る既知の差。J-3034、J-3035) |
| K1-5 | major | minor(下げた) | 確か | 網の窓で層を取れないとき、RGB の色を管理する surface は decode なしで MeshElement に渡り、適応(曲線)だけを受ける(scene.rs:1600-1660)。J-2914 の既知の振る舞いだが、WARN の文言「drawn undecoded」と食い違う。すでにある EffectElement の色の道で正しく描ける。起きるのは層の予算か確保の失敗のときだけ | 次の直しの束。L2: layer=None の網の窓(PQ、scRGB)が EffectElement で decode つきの色で描かれることを見る。直し: 逃がしの条件を YCbCr から「decode が要る色」に広げ、WARN の文言を改め、J-2914 を改める |
| K1-6 | major | major | 重複(J-2929) | 曲線の層の面の効果で、popup が窓と一緒に変形し、フェードする。ADR-027 決定 2 と食い違う。J-2929 が CP-M5b-4 で見る項として記録した | 並行の直しの束が受け持つ。推奨: 本体は surface の木だけの層にし、popup は別の root で恒等に描く(ADR-027 を保ち、ADR-029 に例外を書く)。L2 で位置、α、二重描画なしを見る。**閉じた**(作業者 FB2 は popup のある窓では層を使わない形にした: popup はそのまま前に、surface は 1 つずつ曲線。J-3037) |

### 3.2 K2(W3 のキャプチャの道、カーソル、Q5 の結線)

Codex の 4 件(critical 0 / major 3 / minor 1)は、仕分けの後も同じ(重さは変えていない)。確か 1(K2-1)、重複 3。K2-1 は J-2935 と同じ関数だが別の穴: J-2935 の比べた案(窓 / layer ほか)は遮蔽を扱っていない。

| ID | Codex の重さ | 仕分けの重さ | 判定 | 指摘 | 根拠 | 直し |
|---|---|---|---|---|---|---|
| K2-1 | major | major | 確か(新規。J-2935 と同じ関数だが別の穴) | 前面の不透明な SDR 窓に完全に隠れた HDR 窓でも、出力のキャプチャがトーンマップのまま戻らない(白が 255 でなく 243) | `drawn_windows` は出力と交わる表示中の窓を全部残し、遮蔽を除かない(遮蔽は描画の damage tracker が後で扱う)。`output_capture_color` はその全部の `HdrContent` を OR する。ADR-029 決定 25 と 4.11 は「見えていれば」で、W3 の L3 は「HDR の窓のない出力は M3 とバイトまで同じ」。J-2935 の比べた案(窓 / layer ほか)は遮蔽を扱っていない | 試験を先に(L2 の `app::capture::tests`、短い hold)。(a) 不透明領域が全面の SDR 窓の後ろの PQ 窓は、hold の後に Clip。(b) 前面が不透明領域なしか visual つきなら ToneMapped。(c) 一部だけ隠れた窓は ToneMapped。実装は前から後ろへ、窓の描かれる領域から隠された所を引き、残りがある窓だけを合わせる。隠すのは visual が None の窓の surface の不透明領域(RendererSurfaceState)だけ。効果のある窓は何も覆わない(保守側)。`hdr_content` に名前のある概念として置き、J-2935 の隣に記録する。**閉じた**(4.2) |
| K2-2 | major | major | 重複(J-2972、J-3003、J-3012。並行の直しの束) | 立方体の表示中に、広告済みの NV12/P010 の窓が消える | `cube::surface_element` は `PlaneElement::with_color` で YCbCr の decode を付けるが、`op_source` は `TextureYuv` でない操作の YCbCr テクスチャを None にする。W4 で広告したので普通の操作で起きる | 直しの束で。decode 済みの素の層を面に貼る(decode None、窓の adapt)。立方体の窓にも層を要求し、commit に層の revision と適応の鍵を入れる。試験は NV12/P010 の面の画素と、係数・range だけを変えた後の更新。**閉じた**(作業者 FB2。J-3034、J-3035) |
| K2-3 | major | major | 重複(J-2918、J-2972、J-3012。並行の直しの束) | カーソルの surface が色の plan を無視する(straight α、PQ、広色域、YUV)。カーソル単体のキャプチャも `SceneColor::default()` | カーソルの枝は `CursorPiece::Surface`(素の Smithay の描画)だけ。DND、IME、lock は `colored_element`。計画 4.2 の表はカーソルの適応と、色つきカーソルの合成を決めているので major のまま | 直しの束で: `CursorPiece::ColorSurface` を足し、`client_buffer` に入れ、storage を返さず、`CursorIdentity` に色の revision を入れ、キャプチャのクライアントの surface には `PlannedColors` を渡す。試験は半透明 straight-α RGB と NV12 のカーソル。**閉じた**(作業者 FB2。J-3038、J-3039) |
| K2-4 | minor | minor | 重複(J-2936、J-2951 R-1。並行の直しの束) | 1 秒の hold が消えた時からでなく、最後に HDR を見た時から数えられる | `ToneHold::follow` は hdr のときだけ seen を更新する。true@0 の後に false@2000 で、すぐ Clip になる | 直しの束で。`hdr \|\| self.showing` のとき seen = now。試験は true@0 → false@2000 で ToneMapped、false@3000 で Clip。**閉じた**(作業者 FB2。J-3040) |

### 3.3 K3(W4 と W5: dmabuf feedback の広告と直接スキャンアウト)

Codex の 3 件(major 3。新しい 1、既知のまだ開いた 2)は、仕分けの後も major 3。確か 1(K3-1)、重複 2。重さは変えず、取り下げもない。K3-1 は K1-1 と同じ穴を feedback の側から見た。

| ID | Codex の重さ | 仕分けの重さ | 判定 | 要点 | 直し |
|---|---|---|---|---|---|
| K3-1 | major | major(変えない) | 確か | 曲線の素の層(D-2、`OutputElement::Layer`)に移った窓の源の surface は、`render_state.rs:564` の写しが `ColorSurface` だけなので `shown` が `None` になる。`choose` は `Render` を選ぶが、`primary_output` が Smithay(element/mod.rs:369)で主の出力を外して `None` を返すので送らない。候補のままなので `let_go` も通らない。全画面の subsurface が scanout の後に PQ になると、古い scanout tranche が残る(`chosen` も古く、後から求めた feedback も古い)。ADR-028 決定 11 に反する。画素は正しい | 試験が先: dmabuf/tests.rs の単体の試験(scanout → shown なしの非候補で render だけ。別の出力が主なら送らない)と FakeKms の L2(全画面の subsurface → PQ → 層で、既存の feedback と後から求めた feedback の両方が render だけ)。実装は `OutputFeedback::frame` で `primary.is_none() && choice == Render` でも送る(Smithay の `set_feedback` は同じ feedback を送り直さない)。任意で、`LayerElement` に源の surface の id を持たせ、結果を写して、どの出力が surface を持つかを正しく保つ。**閉じた**(4.3。任意の分は K1-1 の直しが同じことをした) |
| K3-2 | major | major(変えない) | 重複 | 色のタグのあるカーソルの surface は、W5 で面から正しく外れた後、素の `SurfaceElement` と `BLEND_SPACE` で合成される(PQ は SDR として、straight α は premultiplied として読まれ、NV12/P010 は YUV の道を通らない)。J-2918 と J-3012 の開いた項 | 直しの束で。YCbCr だけでなく PQ と straight α も覆う(J-3002 で継ぎ目は `ColorSurfaceElement` だけなので、`CursorPiece::ColorSurface` を足せば両方閉じる)。L3: PQ、straight α、NV12/P010 のカーソルを SDR と HDR の出力で CPU の参照と比べる。L2: 止まったカーソルの色だけ変えて描き直されること。曲線で surface が 2 つ以上のカーソルは surface ごとに曲線を当てる(既知の差)。**閉じた**(作業者 FB2 の `CursorPiece::ColorSurface`。試験は L2。カーソルの L3 はない: 5 章) |
| K3-3 | major | major(変えない) | 重複 | 広告済みのタグなしの FP16 は素の `texture.frag` を通り、NaN と ±Inf がシーンに入ってぼかしで広がる。CP-M5b-3 の J3-2 と同じで、J-2901 で CP-M5b-4 の前に直すと決めた | 直しの束で(J3-2 / J-2901)。L3 で RGBA の各成分に NaN と ±Inf を入れ、シーンが有限のまま、周りが乱れないこと、有限の負と 1 越えは保たれることを確かめてから、`texture.frag` で非有限の成分を 0 にし、SPIR-V を作り直す。**閉じた**(作業者 FB1。sample のどの入口でも 0。J-3014) |

## 4. 直し

### 4.1 K1-1(作業者 K1。`target/m5b/cp4-fix/K1.patch`。judgment-log 53.2)

- `LayerElement` に、そのフレームで層が見せる surface の素の id(`surfaces: Vec<Id>`、`surface_ids()`)を持たせた。`plain_window_elements` が popup と木の要素(色で包む前の Smithay の `WaylandSurfaceRenderElement`)の id を集めて `layer_element` に渡す。
- 1 つの口 `OutputElement::surfaces_shown_instead()`: `ColorSurface` はその `surface_id`、`Layer` はその列、ほかは空。`OutputRenderState::draw` の J-3007 の写しはこの口を通り、`or_insert` で `Skipped` は `Skipped`、ほかは `Rendering(None)`(要素はクライアントのバッファでないので scanout の tranche を選ばない)。`ColorSurface` の値は「そのまま」から変わったが、色の要素は面の候補にならないので実際は同じ(ADR-029 決定 27)。
- 試験(L2、`app::output_planes::tests::a_surface_drawn_in_its_windows_layer_gets_the_render_tranche`): 全面の subsurface が scanout の tranche を受け、PQ/BT.2020 にした後、runtime の `attach` の形の層をシーンに置いたフレームで、層のテクスチャだけが描かれ、subsurface が判じられ、主の scanout の出力がこの出力のまま、subsurface の feedback が render の tranche だけになる。59d8c7d では「still this output's」で落ちた(`red/K1-1/red-run.log`)。testkit の `TestClient::request_surface_dmabuf_feedback`、`surface_dmabuf_feedback`、`surface_dmabuf_feedbacks` は `impl Into<ClientSurface>` を受ける(今の呼び手は変わらない)。
- 見直し手は受けた(直しなし。層は runtime の `attach` でなく `frame_with` で置く。記録の renderer ではそれでよい)。

### 4.2 K2-1(作業者 K2。`target/m5b/cp4-fix/K2.patch`。judgment-log 53.3)

- 1 つの名のある概念 `HdrContent::shown_in(scene: &SceneSnapshot, area)`(`KC/app/color/hdr_content.rs`): シーンの窓を前から後ろへ見て、窓の描く外形(`bbox_with_popups` を木の原点に、出力の論理の矩形で切り外へ丸める)から前の窓の隠す所を引き、何か残る窓の `HdrContent::of` だけを合わせる。隠すのはそのまま描く窓(fx の見た目も crossfade もない)の木の surface の、レンダラの不透明な領域(`RendererSurfaceState::opaque_regions`、view の offset で置き内へ丸める)だけ。popup は隠さない。fx が別に描く窓は隠さずいつも数える。概観か立方体の間はどの窓も数える。`capture_plan` は窓の列でなくシーンを受ける。
- 試験(L2、`app::capture::tests::tone` の 6 本): 赤を見た 2 本(覆われて hold の後に Clip、初めから覆われて Clip)と、前も後も通る守り 4 本(不透明な領域のない窓、半透明の窓、一部だけ覆われた窓、立方体の間)。赤は `red/K2-1/red.log`。
- 見直し手は文書だけ直した(`docs/architecture.md` の古い `capture_plan(id, windows)` の 2 か所、J-3075 に alpha-modifier の「変えるとき」)。
- 統合で FB2 と合わせた(4.4)。

### 4.3 K3-1(作業者 K3。`target/m5b/cp4-fix/K3.patch`。judgment-log 53.4)

- `OutputFeedback::frame`(`KC/app/dmabuf.rs`)の送りは `primary_output(..)` で分ける: この出力が主の scanout の出力なら今までどおり送る。どの出力も主でなく選びが `Render` なら、新しい `hand_over(surface)`(`let_go` の後半をそのまま分けたもの: ほかの出力が見せていればその申し出、なければ render。B2-4)。`Keep`(行 2、2a)か、ほかの出力が主なら送らない。Smithay の `set_feedback` が同じ feedback を送り直さないので、層の間の毎フレームの送りは事象を増やさない。`OutputElement::Picture`(効果)にも効く。
- 試験: L0 `a_candidate_no_longer_shown_under_its_id_gets_the_render_tranche`(この出力、ほかの出力の主、ほかの出力への渡し)と、headless の L2 `a_subsurface_drawn_in_its_windows_raw_layer_gets_the_render_tranche`(`ScanoutRig` の `layered`)。どちらも 59d8c7d で落ちた(`red/K3-1/red.log`)。m5a-tables 3.4 に日付つきの注。
- 見直し手は受けた(直しなし)。

### 4.4 統合で合わせたこと(judgment-log 53.5)

- **K1-1 と K3-1**: 同じ穴を要素の側(K1)と feedback の側(K3)から閉じた。両方を残した: K1 は層が見せる surface に結果を写すので、主の scanout の出力も正しく保つ(K3 の「任意」の (c) と同じこと)。K3 の `hand_over` は、素の id の結果のない要素(効果の `Picture`、`Effect`、`Plane`、`Mesh`)で描かれた surface にも効き、K1 の開いた項(効果の窓の feedback)を feedback の側で覆う。合わせた木で K3 の L2 の前提「subsurface は自分の結果を持たない」が K1 の写しで崩れて落ちたので(`target/m5b/wave5/red/INTEG-K1K3/`)、その行を「層の結果 `Rendering(None)` を持つ」に改めた(試験の残りの確かめは同じ)。K3 の `hand_over` の道は L0 が覆う。
- **K1 と K3 の testkit**: 2 人が同じ 3 つの方法を `impl Into<ClientSurface>` に広げていた。K1 の形を残し、doc は K3 の文にした。
- **K2-1 と FB2**: FB2(コミット「CP-M5b-3 fix batch: non-finite samples read as 0, FP16 and HDR10 L3s, extended_target_volume, cube faces and cursors in color, test flakes: expo, starts, wobble losses, IME census, C# status, cast gaps」)が同じ `capture_plan` と `output_capture_color` に layer-shell の surface を足していた(J-2935、J-3041)。K2 の `capture_plan(id, &scene)` の形を保ち、layer-shell の surface は `HdrContent::shown_in` の中で、窓の後にいつも数える(何も隠さず、隠されもしない。J-3078 の開いた項のまま)。FB2 の「キャプチャを乗せないフレームでも保持中の出力を判定する」道も同じ `shown_in` を通る。

## 5. 後に回すもの

| 項 | 何を | どこで |
|---|---|---|
| K1-2 | 待たされた縮図の適応を画像の revision の decode から(L2 の赤を先に)。J-2926 に注 | 次の直しの束。**閉じた**(2026-10-22、作業者 M5L2。J-3277) |
| K1-5 | 層のない網の窓の色を管理する RGB の surface を `EffectElement` で decode つきで描く(L2 の赤を先に)。WARN の文言、J-2914 | 次の直しの束。**閉じた**(2026-10-22、作業者 M5L2。J-3279) |
| K1-3 | single-pixel のバッファの plan の形式と単色の decode、効果と立方体の単色。J-2917、J-2954 に注 | single-pixel の global を足す作業の前提 |
| 効果の窓の feedback(K1 の J-3072) | 効果の窓の要素で描かれた surface の feedback。K3-1 の `hand_over` が覆うと読むが、L2 はない | 効果の窓の feedback の L2 を足すとき。**閉じた**(2026-10-22、作業者 M5L2: L2 `a_window_drawn_by_its_effect_gets_the_render_tranche`。5c089bc でも通る。J-3285) |
| 層の後ろの HDR の内容(K2 の J-3078) | bottom と background の layer-shell の HDR の内容は、窓にすっかり覆われても数える | 層の遮蔽を数えるとき |
| alpha-modifier(K2 の見直し手) | `opaque_rects` は α の倍率が 1 より小さい surface の不透明な領域を外す(Smithay の `WaylandSurfaceRenderElement::opaque_regions` と同じに) | wp_alpha_modifier の global を結ぶとき(J-3075 の「変えるとき」) |
| `capture_tone::capture_hdr_clip_unchanged` の覆われた場合(K2) | L3 を覆われた窓に広げる(任意) | 次の直しの束か S10 の前 |
| カーソルの色の L3(K3-2) | PQ、straight α、NV12/P010 のカーソルを SDR と HDR の出力で CPU の参照と比べる | 次の直しの束。**閉じた**(2026-10-22、作業者 M5L2: koke-render のカーソルのタイルの L3。J-3286) |

## 6. 門と記録

- 直しの作業者の赤: `target/m5b/cp4-fix/red/K1-1/red-run.log`、`red/K2-1/red.log`、`red/K3-1/red.log`。統合の赤: `target/m5b/wave5/red/INTEG-K1K3/check-red.log`。
- 作業者の門(作業木 `target/wt-m5b-cp4-fix-K*`、`target/m5b/cp4-fix/K*-logs/`): どれも `scripts/check.sh`、`scripts/check-cs.sh`、GPU の煙か kokewm-core の GPU の試験、煙の e2e が通った(J-2878 と J-2882 の flake は名指しの回し直しで通った。どちらもコミット「CP-M5b-3 fix batch: non-finite samples read as 0, FP16 and HDR10 L3s, extended_target_volume, cube faces and cursors in color, test flakes: expo, starts, wobble losses, IME census, C# status, cast gaps」の FLK で直した)。
- 統合の門(`target/m5b/wave5/integ2/`): judgment-log 53.5 と m5b-plan の頭の記録「CP-M5b-4 の直しの統合」に書いた。
- 改めた文書: この記録、m5b-plan(頭の記録、5 章の状態の行)、ADR-010 と ADR-029 の注、`docs/adr/README.md`、`docs/architecture.md`、m5a-tables 3.4 の注、judgment-log 53 章と数の行と変更の記録(J-3007)、handoff.md。
