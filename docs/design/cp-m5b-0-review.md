# CP-M5b-0 の Codex の見直し(記録)

- ステータス: 記録(2026-10-16、CP-M5b-0 の作業の時点)。M5b の計画の確定(m5b-plan の第 1 版 → 確定版)。文書だけの作業で、コードは変えていない。コミットは統合。
- 範囲: ブランチ `m3` の dcdff68(M5b の始めの A0–A4 の後)。Codex は 2 つの束を読むだけで見た: **D**(設計: m5b-plan 第 1 版、ADR-029 の草案、m5b-tables、m5b-cm-appendix、m5b-s10 と、関わるコード)と **S**(Smithay の 8a27023 → 023b78b の上げ。A0)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5b-0/{D,S}.md`(と `.err`、`.exit`、`.pid`)、値の生成と照らし `target/m5b/cp0/cp0_values.py`(出力 `values.md`)、赤 `target/m5b/cp0/red/T9-stored-codes/`、門のログ `target/m5b/cp0/logs/`、patch `target/m5b/cp0/CP0.patch`。
- 判断: `docs/design/judgment-log.md` の 40 章(J-2343–J-2368。作業者の仮の番号が記録の最後の J-2342 に続いていたので、統合で割り直さずにそのまま確かな番号にした)。
- 略: `CM` は M5b の取得の color-management-v1.xml(35d9638)、`付録` は appendix.md、`KC/`、`KCO/`、`KG/`、`KR/` は m5b-plan の略。`D-n` は D の n 番目の指摘、`S-1` は S の指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: D と S の 2 つの束。どちらも終了コード 0 で 1 回で完了した(再試行なし)。Codex は読むだけで、ビルド、試験、スクリプト、アプリ、ほかのモデルは何も動かしていない(D の stderr の binary_ninja の MCP の接続の誤りは害がない)。
- **指摘**: D は 17 件(Codex の重さ: critical 1、major 13、minor 3)、S は 1 件(minor)。
- **仕分けの後**: D は 17 件とも**確か**(critical 1、major 12、minor 4。D-13 を major から minor に下げた)。S は確か(minor)。推測のまま、取り下げ、重複は 0(D-14 と D-15 は波 0 と A4 の案 J-2297、J-2338 に重なる所を含むが、新しい点があるので重複にしない)。
- **確かな critical**(1 件。**閉じた**): D-1(奇数の寸法の NV12 と P010 を多面の Vulkan の画像として作る計画は、Vulkan の有効な使い方 `VUID-VkImageCreateInfo-format-04712`、`-04713` に反する)。偶数の寸法だけにし、奇数は Vulkan の前に型つきの誤りで断る(J-2352)。
- **確かな major**(12 件。**どれもこの CP の決めで閉じた**): D-2(適応と合成の順)、D-3(crossfade の適応)、D-4(最初のフレームの epoch)、D-5(黒)、D-7(push の ABI)、D-8(v1 の範囲の検べ)、D-9(安全の clamp と恒等)、D-10(色域の写像)、D-11(chroma の 6 つの位置)、D-12(S10 のパターンのメタデータ)、D-16(記述と作り手の予算)、D-17(EDID の退避と primaries の検べ)。
- **minor**(5 件): D-6(定義域)、D-13(手の値の表)、D-14(誤りの名と検べ)、D-15(世代の資源)はこの CP で決めて文書を直した。S-1(上げの守りの L2 の名と覆い)は製品のコードの問題でなく、波 1 で kokewm-core を触る作業者が試験を広げる(J-2345)。
- **開いた 5 点**(J-2305 の 3 点、A3 の差 1 と差 2、`GenerationResources`): 黒は読み B、定義域は伝達関数ごとの実装の選び(gamma22 の符号つきの延ばしを保つ)、push は 96 B の塊と凍った ABI、誤りの名は `BufferTooSmall`、世代の資源は実在の持ち主へ(4 章)。
- **コードの問題**(S の束で確かな critical / major): ない。S-1 は試験の覆いだけ。
- **ユーザーに聞くこと**: ない。どの決めもユーザーが決めたことを変えない(goal の下の推奨の採用。出どころ A)。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| D | m5b-plan 第 1 版、ADR-029 の草案、m5b-tables、m5b-cm-appendix、m5b-s10、関わるコード(`KG/dmabuf.rs`、`KR/plan.rs`、`crossfade.frag`、`KCO/primaries.rs`、`KCO/transfer.rs` ほか) | gpt-6.1-sol、medium、fast | 240,254 | 1 / 13 / 3 | 1 / 12 / 4 | 17 / 0 / 0 / 0 |
| S | Smithay の 023b78b の上げ、`kokewm.patch`、`scripts/test-smithay.sh`、`app::toplevel_list` と守りの L2、ADR-002 の追記 | gpt-6.1-sol、medium | 78,283 | 0 / 0 / 1 | 0 / 0 / 1 | 1 / 0 / 0 / 0 |
| 計 | — | — | 318,537 | 1 / 13 / 4 | 1 / 12 / 5 | 18 / 0 / 0 / 0 |

## 2. 仕分けの規則

- どの指摘も、Codex が引いた行を dcdff68 の文書とコードで読み、規範(CM の XML、付録、Vulkan の `validusage.json`)で道筋を確かめた。数の主張は git の外の `cp0_values.py` で計算し直した(D-2 の 127 と 243、D-5 の 0.9995、D-13 の格納できない値)。
- 重さは「計画どおりに実装したら何が起きるか」で決めた。API の前提を破るもの(D-1)は critical。仕様と合わない、見える色や明るさが大きく違う、資源の上限にならない、完了条件と食い違うものは major。表の数や名の揃え、注の誤りは minor。D-13 は L0 の手の値の表の 4 行と 1 行で、使う試験がまだなく、使えば最初の回に赤で出て誤りを隠さないので minor に下げた。
- 決めは計画の不変条件を守る読みを先にした: sRGB の上の sRGB の恒等(タグの既定 gamma22 はタグなしと 1 ビットも違わない)、CM の錨(基準の白の信号が 1.0)、付録の式。名は 1 つ、push の割り当ては 256 B に入る 1 つの形。

## 3. 仕分けの表

### 3.1 D(設計の見直し)

| ID | Codex の重さ | 判定 | 重さ(変更) | 要旨と確かめた根拠 | 決め(判断) |
|---|---|---|---|---|---|
| D-1 | critical | 確か | critical | 計画は奇数の寸法の 4:2:0 を `ceil(w/2)` の多面の画像で作り、Y0a で 15 × 9 の成功を試す。`validusage.json`(手元)の `VUID-VkImageCreateInfo-format-04712` / `-04713` は `_420` の幅と高さを 2 の倍数に限る。今の import の寸法の検べは 0 と最大だけ(`KG/dmabuf.rs:279`) | 偶数の寸法だけ。奇数は `SubsampledExtent` で Vulkan の前に断る。奇数の表示は偶数のバッファの crop。Y0a を 3 つの試しに(J-2352) |
| D-2 | major | 確か | major | ADR-029 決定 10、23 は直接の道で surface ごとに曲線、層の道で合成の後に曲線を当て、差を縁の許容差とした。非線形の適応と合成は可換でない: ブレンド空間の灰 2.0 を α = 0.5 で黒の上に、SDR の曲線で、先に適応すると 8 ビットで 126.9、先に合成すると 243.1(計算し直した) | 曲線は窓の合成の後に 1 回。surface が 1 つの窓は直接(同値)、2 つ以上は通常の表示でも素の層(M4 の mesh の窓と同じ形)。clamp と色域は surface ごとを許す(J-2353) |
| D-3 | major | 確か | major | `crossfade.frag:71` は decode した旧と新を `mix` する。適応を 1 つ足しても順が決まらず、新が SDR に戻った時に今の headroom だけを使うと旧の HDR が clamp される | 混ぜてから 1 回、headroom は旧と新の最大、スナップショットは headroom を持つ、opacity と coverage は後(J-2354) |
| D-4 | major | 確か | major | 計画は `OutputAdapt` を presented の epoch で作り、epoch は最初のフレームの提示で進む。`HdrDriver` の `UseColor`(`KC/app/tty/hdr.rs:757`)は最初のフレームの前に encode の計画を替えるので、HDR → SDR の最初の 1 枚が古い `Lt` で描かれる | 描画の色(epoch は最初のフレームを描く前に進む)と広告の色(presented)を分ける(J-2355) |
| D-5 | major | 確か | major | 開いた点 1。`L_B = 0` の読み(決定 5)は `set_luminances(0.2, 400, 200)` の基準の白の信号を 0.9995 にし(錨を外す)、bt1886 の暗部の曲線を変える。B は付録の EOTF、錨、恒等を全部守る。HDR の出力の記述の min 0.005 と「encode はそのまま」は B の逆でない | 読み B。HDR の出力の主の輝度は 0 / 10000 / `sdr_white`、パネルの min は target(J-2346、J-2347) |
| D-6 | minor | 確か | minor | 開いた点 2。付録の定義域は clamp の義務でない。A3 の「差が出るのは FP16 だけ」は誤り(UNORM の `rgb / a` は 1.6 になりうる) | 伝達関数ごとの実装の選び。gamma22 の延ばしを保ち、bt1886 は `max(E + b, 0)` を評価(J-2348) |
| D-7 | major | 確か | major | 開いた点 3。96 B の塊の案(J-2292)には、読み B の bt1886 に要る `b`、倍率、黒の引き算の置き場がない。Quad 64 + 96 = 160、Plane 160 + 96 = 256 は `KR/plan.rs` の大きさで確かめた。push はバイト列に組む | 96 B に bt1886 の `b`、`c`、`d` を行列の行の `w` に、固定の変種 4 つの ABI を凍る(J-2349) |
| D-8 | major | 確か | major | 表 2.4 の 3 は v1 の範囲の検べを mastering を明に設定したときだけにした。CM:1349-1351 は未設定の範囲を primary の範囲と定め、CM:1100-1106 の v1 の条件に例外の文がない | 補った有効な範囲で検べる。0 は「ない」は別の決め(J-2356、J-2357) |
| D-9 | major | 確か | major | 決定 10 は `H_w ≤ Lt` でも clamp を必ず当てるとし、決定 22 は decode と適応が恒等なら素の要素にする。宣言の headroom は画素の上限の証明でなく、恒等に見える gamma22 の FP16 は clamp を飛ばす | 「曲線が要るか」と「画素の演算が要るか」を分け、恒等は UNORM の RGB だけ(J-2358) |
| D-10 | major | 確か | major | 色域の写像は `Y > 上限` で解がない。`koke-color/tests/encode.rs` の `sdr_plan_is_m1a_encode` は負と 1 越えの組でチャネルごとの clamp との一致を求めるので、「域の中は恒等だから今の試験は全部変わらない」は成り立たない | 全域で定め(`Y ≥ 上限` は白)、窓の適応の段に移し、出力の encode の計画はバイトまで変えない(J-2359) |
| D-11 | major | 確か | major | 計画 4.7 は sampler の道で type_4、type_5 を近似し既知の差にする。2.1 の 8 の ±2 コードと決定 21 の「6 つ全部、削れない」に合わない | 6 つの位置を正確に作り直す道を条件にし、なければ止める。材料は段差と 1 px の線(J-2360) |
| D-12 | major | 確か | major | m5b-s10 3.1 の共通のメタデータ(P3-D65、1000、MaxCLL 1000)は `pq-steps`(10000 まで)と `bt2020-primaries`(P3 の外)で target の量を越え、CM:1061-1064 で色が未定義 | 素材ごとのメタデータ。わざと合わないのは `hdr10-over-metadata` だけ(J-2361) |
| D-13 | major | 確か | minor(下げた) | T9 の full range の行が 8 ビットの 256、10 ビットの 1024 から RGB を戻していた。PQ の `E = 1` の行の L は付録で 10000.005 | 表を丸め前、格納コード、格納コードからの戻しに分けて作り直した(96 行)。赤は前の表で 5 行が落ちる(J-2362) |
| D-14 | minor | 確か | minor | 新しい名 `BoTooSmall` は要らない(今の `ImportError::BufferTooSmall { size, needed }`)。今の `plane_bo`(`KG/dmabuf.rs:393-415`)は 1 つ目の plane の行とほかの始めだけを見て、最小の stride を見ない | `BufferTooSmall`。plane ごとの範囲と最小の stride を D3 で(J-2350) |
| D-15 | minor | 確か | minor | `Generation`(`rebuild.rs:120`)は記録で、`OffscreenImage` はハンドル。どちらも持ち主でない。復旧の照らし(`Runtime::keeps_formats`、`runtime.rs:1074`)は形式の集合だけ | 実在の持ち主へ写し、ADR-005 に注、能力の表全部を照らす(J-2351) |
| D-16 | major | 確か | major | 作り手の上限を将来の `create` で断るだけでは `create` しないクライアントを止められず、上限を越えるたびに Failed の object を作れば object は増え続ける | 3 つの数を入口で予約し、object と作り手は越えたら `no_memory`(J-2363) |
| D-17 | major | 確か | major | 決定 32 は退化と白の外を `Primaries::new` が断るとするが、今の `new`(`KCO/primaries.rs:34-53`)は有限と `y > 0` しか見ない | `Primaries::validated` を K3 と W6 が共有。`new` は変えない(J-2364) |

### 3.2 S(Smithay の上げ)

| ID | Codex の重さ | 判定 | 重さ(変更) | 要旨と確かめた根拠 | 扱い |
|---|---|---|---|---|---|
| S-1 | minor | 確か | minor | 守りの L2 `a_client_binding_later_is_told_the_toplevels_left_whichever_went_first`(`KC/app/toplevel_list/tests.rs:155-189`)の名と注は「どの順でも」と言うが、a → c を外して b を残す 1 つの順しか試さない。製品のコードは正しい: kokeWM は外す前のハンドルを `handles.remove` で受けてから `remove_toplevel(&handle)` を呼ぶ(`KC/app/toplevel_list.rs:97-98`)。upstream の試験(`SU/src/wayland/foreign_toplevel_list/mod.rs`)が直しを直接見る | 波 1 で kokewm-core を触る作業者が、3 つから 2 つを外す 6 つの順(各々新しい `Fixture`)に広げる。この CP は文書だけ(J-2345) |

- S の束で Codex が確かめたこと(要旨): kokeWM の使い方は直しの前も安全(ADR-002:262 の説明は正しい)、upstream の試験は直しの前の誤りを区別する、patch 1–13 は 8a27023..023b78b の差(CHANGELOG と `foreign_toplevel_list/mod.rs` だけ)とぶつからない(13 の patch そのものの正しさを証し直したのではない)、`scripts/test-smithay.sh` の `wayland_frontend` と絞りの OR は正しい。過去の回の結果と数は回し直していない。

## 4. 開いた 5 点の決め

1. **黒**(J-2305 の (1)、A3 の差 1。J-2346、J-2347): **読み B** `L = EOTF(E; L_B, L_W)`、`rel = (L − L_B)/(L_ref − L_B)`。headroom も `(peak − L_B)/(L_ref − L_B)`。
   - 理由: 付録の EOTF(bt1886 の暗部の曲線)、CM の錨(`set_luminances(0.2, 400, 200)` の基準の白の信号が `L_B = 0` の読みで 0.9995、B でちょうど 1)、恒等(gamma 系で `L_W = L_ref` なら `L_B` に依らず `rel = O`)を全部守るのは B だけ。既存の手の値を保つことより、付録と錨を先にした。
   - 黒点の補償は perceptual の intent の下の合成の方針として ADR-029 に明記し、「黒の水準を一切使わない」は撤回した。後に回すのは出力の target の黒(パネルの min)への適応だけ。
   - 出力の今の PQ の encode を変えないため、HDR の出力の記述の主の輝度を 0 / 10000 / `sdr_white` にし、パネルの min は target の輝度に置いた(m5b-tables 1.4)。SDR の出力(0.2 / 基準 / 基準)は `L_W = L_ref` なので B の逆のまま。
   - 試験: 規範の EOTF の絶対の光と、B の相対の値を別々に固める(BT.1886 の黒、暗部、白、PQ の 0 でない黒、任意の基準の白)。
2. **定義域**(J-2305 には入らない A3 の差 2。J-2348): 範囲の外は付録で「未定義」で、clamp の義務でない。実装の選びとして、gamma22 と v1 の srgb は符号つきで延ばす(A3 の clamp の推奨は採らない。UNORM でも `rgb / a` が 1 を越えるので、clamp するとタグの UNORM の恒等も崩れる)、gamma28 は広告しないので `invalid_tf`、compound_power_2_4 と PQ は `sanitize` の後に clamp、bt1886 は `E` を先に clamp せず `max(E + b, 0)` を評価して B、ext_linear と scRGB は有限の値を保つ、非有限は新しい色の変換の入口で 0(今の SDR の encode の契約は別)。
3. **push**(J-2305 の (2)。J-2349): 96 B の decode の塊(YUV の行列は定数の表の番号)を採り、計画の 104 B と 248 B を廃した。読み B の bt1886 の `b`、`c = a/(L_ref − L_B)`、`d = L_B/(L_ref − L_B)` は行列の 3 行の `w` に置く(大きさは増えない)。適応だけの塊は 16 B。固定の変種は `texture_color`(160 B)、`plane_color`(256 B)、`crossfade_adapt`(208 B)、`mesh_adapt`(256 B)の 4 つで、「パイプラインを増やさない」は「tf の組ごとに増やさない」に改めた。ABI の表は m5b-tables 4.5.6.1。D1 が全部の変種のバイトの見本と vertex / fragment の照合を L0 にする(Rust の構造体の `size_of` で判定しない)。
4. **import の誤りの名**(J-2305 の (3)。J-2350): 今の `BufferTooSmall { size, needed }`(J-2297)。名と別の項目として、D3 が色の plane ごとの範囲、整列と幅を収める最小の stride(`Stride { plane }`)、`Offset`、`ImportFailedAt`、4:2:0 の寸法(`SubsampledExtent`)を検べる。負の試験は短い UV の plane、整列しているが短すぎる stride、境界ちょうどの BO。
5. **世代の資源**(J-2338。J-2351): `GenerationResources` は M4 の案の名で実在しない。GPU の画像は `VkRenderer` の `TextureTable` と koke-render の `Renderer`(`OffscreenPool`)、`WindowLayers` は app の論理の表(世代をまたぎうるが古いハンドルは解けない)、`SnapshotTable` は `VkRenderer`。`Generation`(作り直しの記録)と `OffscreenImage`(ハンドル)は持ち主でない(B0A の J-2289 の写しの誤りを直した)。`YcbcrSampling` の表は `VkRenderer`、GPU の依存は koke-gpu の単位に閉じる。ADR-005 の追記 M4 の 3、ADR-029 の背景、計画 4.10 に揃えた。復旧の照らしは形式の集合でなく `(fourcc, modifier, 道)` の能力の表全部(選んだ YUV の道、P010 の view の形、6 つの位置を作り直せること)。

## 5. 設計の指摘の決め

- **D-1 奇数の寸法**(J-2352): M5b の 4:2:0 の多面の画像は偶数の寸法だけ。奇数の実バッファは Vulkan を呼ぶ前に `SubsampledExtent` で断る(import の失敗の道。宣言の寸法を偶数に切り上げない。実バッファの外を読むため)。奇数の表示の領域は偶数のバッファの viewporter の crop で試す。Y0a と起動の確かめは「16 × 16 の import」「15 × 9 の実バッファの事前の拒否」「16 × 10 のバッファの 15 × 9 の crop の描画」。奇数の実バッファを受ける plane ごとの別の import の道は後に回す(能力、所有、同期の設計が要る)。
- **D-2 適応と合成の順**(J-2353): 曲線は窓の surface を合成した後に 1 回。窓が見せる surface が 1 つなら decode と同じ push(1 つの surface を透明の上に合成するのは恒等なので同値)、2 つ以上なら通常の表示でも M4 の素の層に decode だけで描き、層を sample する四角で 1 回当てる。層の予算の不足で順を変えない。層を作れない誤りと、窓でない root の 2 つ以上の surface は surface ごとに当てて数える(既知の差、まれ)。`ClampOnly` と色域の写像は上限と域への写しで、2 つの順の差は範囲の外の値が半透明に覆われる画素だけ(どちらも範囲に入る)なので、直接の道では surface ごとを許す(YUV の動画と OSD の subsurface の窓に毎フレーム 4K の層を足さないため)。Codex の推奨(適応の要る窓はいつも層)より狭くした所で、K4 と D1 の比べで差が目に見えたら、そちらに広げる。試験: α = 0.5 で重なる subsurface、HDR の背景の上の半透明の OSD、層への出入り。
- **D-3 crossfade**(J-2354): 出力に依らない旧と新を混ぜてから適応を 1 回、遷移の間の headroom は旧と新の最大、スナップショットは画像と headroom を持つ、opacity と coverage は適応の後。試験は HDR → SDR、SDR → HDR、違うピークを `t = 0、0.5、1`。
- **D-4 最初のフレーム**(J-2355): `OutputColorEpoch` は描画の色の epoch で、`UseColor` と同じ時、最初のフレームを描く前に進む。フレームは描いた epoch を持ち、その epoch の最初のフレームの提示で presented にして広告する(広告は提示の後のまま)。ロールバックは epoch をもう一度進めて前の色で描き直す。FakeKms の試験は事象の順に加えて、最初のフレームの encode、`Lt`、epoch と失敗の戻りを見る。
- **D-8 v1 の範囲**(J-2356、J-2357): 既定を補った後の有効な mastering の範囲で検べ、v2 と v3 は見ない。同じ要求の列を 3 つの版で送り、v1 だけが断られる試験。0 を「ない」とすること(CTA-861-H の不明。v1 の文字どおりなら誤り)と 2 回目の上書きは別の決めとして記録した。
- **D-9 安全の clamp と恒等**(J-2358): 「曲線が要るか」(`H_w > Lt`)と「画素の演算が要るか」を分ける。新しい色の管理の道の `ClampOnly` は恒等でなく、省けるのは形式と α と変換から上限と色域が保証できるとき(UNORM の RGB、正しい premultiplied、`Lt ≥ 1`、目標の色域の中)だけ。恒等の判定に「形式が UNORM の RGB」を足した。タグのない今の SDR の道と、UNORM の rgb > a の画素は今の契約のまま。試験: `H_w = 1` と宣言して上限を越える画素を、RGB10(`set_luminances` で `L_W > L_ref`)、FP16、半透明で。
- **D-10 色域の写像**(J-2359): 全部の入力で定めた(`Y ≤ 0` は黒、`Y ≥ 上限` は白、その間は輝度を保つ最小の動き)。置き場を出力の encode から窓の適応の段に移し、`Plan::Sdr` と `Plan::Pq` はバイトまで変えない(`sdr_plan_is_m1a_encode` はそのまま通る)。互換の約束は「今の encode の道のバイトの一致」と「新しい道(窓の適応、キャプチャの `SdrToneMapped`)の域の中の恒等」に分けた。Codex の「既存の SDR の clip の計画と、写像をする計画を分ける」を、出力ごとの計画の切り替えでなく段の分けで満たした(出力の計画を場面で切り替えると、範囲の外のタグなしの値が窓の出入りで跳ぶため)。
- **D-11 chroma の 6 つの位置**(J-2360): sampler の道だけが成立したときも、6 つの位置を正確に作り直す道(`YCBCR_RGB_IDENTITY` で生の Y と CbCr を取り、luma と chroma を別の座標で sample するなど)を条件にし、なければその段の YUV は未達として止める。Y0a の材料は chroma の段差と 1 px の線。
- **D-12 S10 のパターン**(J-2361): 素材ごとに中身を含む mastering の primaries、ピーク、MaxCLL(`pq-steps` と `gray-ramps` は BT.2020 と 10000、ほかは BT.2020 と 1000)。わざと合わないのは `hdr10-over-metadata` だけで、そこでは安全の上限、落ちないこと、単調さを見る。mpv の適応を止めたことは、届いた記述と読み戻しで確かめる。生成器の直しは S(波 5)。
- **D-13 手の値の表**(J-2362): T9 を「丸め前のコード」「格納コード」「格納コードから戻した値」に分け、係数 3 × 範囲 2 × 8 と 10 ビット × 8 色の 96 行を作り直した(飽和に ※。GPU の比べは最後の列)。丸めは H.273 の `Round` を有理数で(f64 では 0.5 が 0.4999… になり 0 に丸まる行がある)。PQ の `E = 1` の行の L を 10000.005 に直した。
- **D-16 予算**(J-2363): クライアントごとの記述の object(Pending、Ready、Failed の全部。作り手、出力、preferred から作るもの)4096 と終わっていない作り手 64 を、object を作る要求の入口で予約し、destroy と切断で返す。越えたら `wl_display.error(no_memory)` で接続を終える(最後の手段)。全体の台帳の記録 65536 を越えたときだけ `failed(operating_system)`。試験は `create` しない作り手の大量の作り、Failed の object の保持、出力と preferred の記述の取り続け。
- **D-17 primaries の検べ**(J-2364): `Primaries::validated`(有限、xy の範囲、退化しない三角、白が真の内側、行列とその逆が有限)を足し、K3 の `set_primaries`、mastering の primaries、W6 の EDID が共有する。`Primaries::new` は変えない(今の試験が共線の primaries を受けて行列で落ちる契約に依る)。試験は生の EDID の fixture から広告する記述まで通す。

## 6. 残りと渡すもの

- **波 1 へ**: Y0a は 3 つの試しと 6 つの位置の段差と線、K1 は定義域の表と EOTF と読み B の 2 つの試験、K2 は `Primaries::validated`、K6 は格納コードの T9、S-1 は kokewm-core の作業者。
- **後の波へ**(各項目の試験): D1 の ABI のバイトの見本と crossfade の適応、W1 の曲線の窓の層の道と予算の優先、Q2 の 3 つの予算、Q4 と H1a の描画の epoch、D3 の `SubsampledExtent` と plane ごとの検べ、S のパターンの生成器(git の外)。
- **触らなかった古い言い**: ADR-027 の決定 1 と 14 と m6-plan(31、91、203、253、272、490、522、642 行あたり)は `GenerationResources` を名指す。この CP が古くしたものではないので変えず、ADR-005 の注の読みを使う。M6 の始めの照らし(m6-plan の A4 にあたる項目)で写す。
- **handoff.md**: 統合が改める(作業者は触らない)。
- **見積り**: 確定で足した仕事は約 +0.6–1.0 週(推論)、D2 は −0.1 週。暦は m5b-plan 9 章のまま、CP-M5b-1 で見積り直す。

## 7. 門と記録

- 赤: `target/m5b/cp0/cp0_values.py check` を先に書き、dcdff68 の m5b-tables で T9 の 4 行と PQ の 1 行が落ちる(exit 1。`target/m5b/cp0/red/T9-stored-codes/check-red.txt`)のを見た。前の表の飽和しない 26 行は同じ値を出すことを見た(作りの確かめ)。表を作り直した後は 96 行が通る(exit 0。`target/m5b/cp0/logs/check-green.txt`)。
- 門: `scripts/check-spdx.sh`、`scripts/check-forbidden.sh`、`git diff --cached --check`(`target/m5b/cp0/logs/`)。文書だけなので cargo、GPU、外のアプリ、Codex はなし。
- patch: 作業木の `git add -A` の後の `git diff --cached --binary dcdff68` を `target/m5b/cp0/CP0.patch` に。
