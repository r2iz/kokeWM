# M5b の表(色の管理、HDR のクライアント、YUV)

`m5b-plan.md` の 4.4–4.8 の表を、実装と試験の表として詰めた案。M5b の波 0 の 2 人の作業者が書いた(2026-10-16)。統合(2026-10-16)で 1 つの文書に組んだ。

- 構成と番号: 1–3 章は計画 4.4 の版ごとの広告の表と、2.1 の 2 と 9、4.3、4.8 の誤りの表(作業者 B0A)、4.5–4.7 の節は計画の節の番号のまま(作業者 B0B)、5 章は 1–3 章の開いた点(作業者 B0A が書いた「4 章」を統合で 5 章に改めた。4.5–4.7 の節と紛れないため)。4.5–4.7 の開いた点は各節の中にある。
- 判断の記録: `docs/design/judgment-log.md` の 38 章(M5b の波 0)。作業者 B0A は 38.1(J-2266–J-2289)、作業者 B0B は 38.2(J-2290–J-2302)、統合は 38.3。
- **CP-M5b-0 の注(2026-10-16。計画の確定。judgment-log 40 章、`docs/design/cp-m5b-0-review.md`)**: 案のうち次を決め、表を改めた(各節に同じ日付の注)。4.5.1 の読み B を採った(ADR-029 決定 5)。1.4 の HDR の出力の主の輝度を 0 / 10000 / `sdr_white` にした。2.2 と 2.4 の 3 の v1 の範囲の検べを、補った mastering の範囲に改めた。2.3 と 2.7 に記述の予算を書いた。2.4 の 6 の定義域を ADR-029 決定 6 の改めに合わせた。4.5.2 の PQ の `E = 1` の行を直した。4.5.6 の 96 B の塊を採り、ABI と固定の変種を書いた。4.6.4 の色域の写像を全域で定め、窓の適応の段に移した。4.7 の 4:2:0 を偶数の寸法に限り、import の誤りの名を `BufferTooSmall` に決め、検べを広げた。4.7.6 の T9 を「丸め前、格納コード、格納コードから戻した値」に分けて作り直した。4.7.7 の Y0a の記録の列を改めた。この文書はもう案でなく、計画の確定版の表(実装で改めるときは日付つきの注)。
- **CP-M5b-1 の注(2026-10-16。Y0 の決め。judgment-log 43 章、`docs/design/cp-m5b-1-review.md`)**: 1.2 の feature `extended_target_volume` の行を `ColorSupport` の別の欄に結んだ(J-2535)。2.4 の 4 に注。4.5.6.1 の YUV の表の番号を 1–12 に広げた(7–12 は 10 ビット。offset と型は変えない。J-2532)。4.7.1 と 4.7.6 の P010 の view を R16 / R16G16 と補正に決めた(J-2531)。4.7.2 の YUV の広告の候補(J-2534)、4.7.3 の BO は 1 つで `PlaneLayout` の負の試験と iHD の layout の境界(J-2533)、4.7.4 の道は shader の道(J-2530)、4.7.7 に決めの注、5 章の 4 を閉じた(J-2536)。
- **CP-M5b-3 の次の直しの束の注(2026-10-22。作業者 FB1。judgment-log 52.1)**: 1.2 の feature `extended_target_volume` を「出す」にした(J-3027)。4.5.6.1 の `B+64` の `w` を decode の範囲にした(J1-4。J-3025)。4.6.6 に混ざった色の漏れとチャネルごとの上限の注を足した(J1-1。J-3019)。

### 頭書き(1–3 章。作業者 B0A)

m5b-plan 4.4 の版ごとの広告の表と、2.1 の 2 と 9、4.3、4.8 の誤りの扱いを、XML の 1 つ 1 つの値まで詰めた案。Q1(版ごとの広告と L0 の表の試験)、Q2(作り手と記述と誤り)、Q3(surface と feedback)、Q4(出力の記述)、Q5(color-representation)が、これを仕様として作り、作りながら改める。ADR-029 は規則と境界を書き、表はここを指す(`表 1.2` はこの文書の 1.2 の表)。

- 作成: 2026-10-16(M5b の波 0 の作業者 B0A。m5b-plan 5 章の波 0 の作業者 2 の分)。ブランチ `m3`、b30f920 の上の作業木 `target/wt-m5b-wave0-B0A`。製品のコードは変えない。判断は `judgment-log.md` の 38.1(J-2266–J-2289)。
- 下敷き: CM の XML と付録は M5b の 1 回の取得(2026-10-16)の `target/m5b/upstream/wayland-protocols`(35d9638)の `staging/color-management/color-management-v1.xml`(sha256 `afa46ce1…`、1756 行)と `appendix.md`(sha256 `3303f31b…`)。CR は同じ木の `staging/color-representation/color-representation-v1.xml`(sha256 `b824688e…`、433 行)。lock にある wayland-protocols 0.32.13 の写しとの差は CM の 3 行の綴りの直し(41、852、891 行)だけで、行の番号は同じ。CR は同じ。だから m5b-plan の `CM:NNN` と `CR:NNN` はどちらの写しでも同じ行を指す。比べに wlroots(MIT)の `types/wlr_color_management_v1.c`(`~/git/wlroots`、4477ca7)を読んだ(KWin は読まない。m5b-plan 1.2 の 3)。
- 状態: 案。A3(付録の照らしの表 `docs/research/m5b-cm-appendix.md`)、Y0c(Mesa の WSI の求めるもの。CP-M5b-1)、Q1–Q5 の実装で改める。改めた所は日付つきの注で書く。
- 略: `CM` = 上の CM の XML、`CR` = 上の CR の XML、`付録` = 上の appendix.md、計画 = `docs/design/m5b-plan.md`(`3 の 9` は 3 章の 9 項、`12 の 8` は 12 章の決めることの 8)。「出す」は kokeWM が bind したクライアントに広告する、「出さない」は広告しない。

### 頭書き(4.5–4.7。作業者 B0B)

`m5b-plan.md` の 4.4–4.7 の表を、実装と試験の表として詰めた案。M5b の波 0(M5a の間。文書と git の外だけ)の作業者が書いた(2026-10-16)。4.4(版ごとの広告の表と誤りの表)は作業者 B0A、4.5–4.7 は作業者 B0B が持つ。節の名で分け、互いの節に触れない。

- ステータス: 案(2026-10-16、M5b の波 0)。m5b-plan 第 1 版と、ブランチ `m3` の b30f920(M5a の波 4 の後の木)のコードに基づく。CP-M5b-0 で m5b-plan と照らし、A4(M5a が閉じた木での照らし直し)と Y0(成立の確認)の結果で改める。改めるときは日付つきの注を足し、行を消さない。
- 計画の本文との関係: m5b-plan 4.5–4.7 の表と手の値は、この文書の表の要約として読む。食い違い(各節の頭に書いた)は、この文書の側を案として CP-M5b-0 で決める(m5b-plan の 4.5、4.6、4.7 の頭の 2026-10-16 の注)。
- 判断の記録: `docs/design/judgment-log.md` の 38 章(M5b の波 0)。作業者 B0B は 38.2 の J-2290–J-2301、その見直しは J-2302。
- 数の出どころ: 4.5 と 4.6 の数と 4.7 の YCbCr の数は、koke-color の `crates/koke-color/tests/goldens.py`(b30f920、sha256 `daf53c09…`)の写しを git の外の `target/m5b/curves/` に置き、その横の `m5b_tables.py` が `decimal` の 50 桁で計算した(python3 だけ。依存なし。`m5b_tables.py` の sha256 `927441ed…`、出力 `target/m5b/curves/out.md` の sha256 `799b6843…`)。表の数はその出力をそのまま写した(手で丸めていない)。計画の 4.5 と 4.6 の手の値を先に照らした記録は `target/m5b/curves/check_plan.py` と `target/m5b/wave0/red/B0B-plan-hand-values/`(26 行のうち 2 行が付録の読みで落ちる。4.5.1)。
- 規範: CM の付録 `appendix.md`(wayland-protocols 35d9638、sha256 `3303f31b…`。M5b の 1 回の取得、`target/m5b/upstream/`)。CM の XML は取得した版と lock の 0.32.13 で行の番号が同じ(違いは綴りの直し 3 行だけ)なので、`CM:行` はどちらでも読める。CR の XML は 2 つで同じ。
- 規格の本文が手元にないもの(ネットなし): BT.2390 の EETF(5.4.1)は覚えている式で書いた。DCI-P3(RP 431-2)と Display P3(EG 432-1)の色度、Bradford の行列(Lam 1985)は広く公表された値。どれも K2 と K5 で本文と照らす(照らすまで「推論」)。
- wlroots(MIT)の `render/vulkan/`(手元の 0.20.0-rc1、4477ca7d)は事実の参考に読んだだけで、コードは写していない。

略: m5b-plan の略(`KCO/`、`KG/`、`KR/`、`KC/`、`CM`、`CR`)のまま。`A` と `B` は 4.5.1 の 2 つの読み。`rel` は「基準の白を 1.0 にした線形の光」(ブレンド空間の符号つき gamma 2.2 で encode する前の値)。

## 1. 版ごとの広告の表(計画 4.4 の詳細)

### 1.1 読み方と表の試験の形

- 表の正は XML。広告は bind した版(`wp_color_manager_v1` の版)で決まる。manager から作る object(output、surface、feedback、作り手、記述、情報)は親の版を継ぐ(wayland の new_id の規則)ので、`ready` と `ready2` などの選びは、その object の版、つまり manager を bind した版で決まる。
- XML の規則: 「bind した版で deprecated のものを広告してはならない」(CM:531-532 の intent、:544-545 の feature、:558-559 の tf、:572-573 の primaries)。版で足された値(`since`)はその版より前に出さない。
- **feature の列挙には `since` がない**(CM:137-169)。`windows_bt2100`(8)は列挙の値に `since` がなく、要求 `create_windows_bt2100` が `since="3"`(CM:601)。だから feature の版は「その feature が許す要求の版」で決める(下の表 1.2 の「feature の要求」の列)。Q1 の試験はこの写しを表として持ち、XML の要求の `since` と照らす。
- Q1 の L0 の表の試験(計画 4.4 の注、2.1 の 2):
  1. 試験の中で XML を読み(build.rs でなく)、列挙ごとの値、`since`、`deprecated-since` と、要求と事象の `since`、`deprecated-since` の表を作る。
  2. この文書の表 1.2 の「v1 / v2 / v3」の列(kokeWM の広告の選び)を Rust の表として持ち、(a) 選びの表の値の集合が XML の列挙と同じ(足りない値も余る値もない)、(b) 出す値が bind した版で `since` より前でなく `deprecated-since` 以後でない、(c) feature の版が「feature の要求」の `since` 以後、を見る。
  3. 本物の wayland の client で v1、v2、v3 を bind し、受けた事象の列が表と同じことを見る(L2。`nested_color_manager_versions` は e2e の煙)。
- XML の置き場(開いた点。5 章の 1): 試験が読む XML は、取得した 35d9638 の写しをリポジトリの試験のデータに置く案(MIT。REUSE の注を足す)を推す。lock の crate の写しは cargo の registry の道に依り、試験から確かな道で読めない。

### 1.2 manager が bind で送る広告(`supported_intent`、`supported_feature`、`supported_tf_named`、`supported_primaries_named`、`done`)

| 事象 | 値(番号) | XML の版 | v1 | v2 | v3 | 理由 | CM |
|---|---|---|---|---|---|---|---|
| intent | perceptual(0) | — | 出す | 出す | 出す | 合成器は必ず持つ(CM:113-114)。設計書 §6.6 は perceptual だけ | :117 |
| intent | relative(1)、saturation(2)、absolute(3)、relative_bpc(4) | — | 出さない | 出さない | 出さない | 設計書 §6.6(v1 の範囲) | :119-126 |
| intent | absolute_no_adaptation(5) | since 2 | 出さない | 出さない | 出さない | 同上 | :127 |
| feature | icc_v2_v4(0) | — | 出さない | 出さない | 出さない | ICC は v1 の外(設計書 §6.6) | :140 |
| feature | parametric(1) | — | 出す | 出す | 出す | 計画 4.4 | :142 |
| feature | set_primaries(2) | — | 出す | 出す | 出す | 任意の xy(3 の 6、7) | :144 |
| feature | set_tf_power(3) | — | 出さない | 出さない | 出さない | 冪の tf を描けるか確かめていない(計画 4.4。推論) | :146 |
| feature | set_luminances(4) | — | 出す | 出す | 出す | 伝達関数ごとの輝度の表(3 の 5) | :148 |
| feature | set_mastering_display_primaries(5) | — | 出す | 出す | 出す | HDR10 のメタデータ(mpv、Proton)。`set_mastering_luminance` もこの feature で許す(CM:1359-1360) | :150 |
| feature | extended_target_volume(6) | — | `ColorSupport::extended_target_volume` のとき出す(下の注) | 同じ | 同じ | CP-M5b-1(J-2535): app の層の別の欄で、FP16 の形式が起動の確かめを通り、範囲の外の値の道の試験(K4 の L0、D4 と W1 の L3)が入ったコミットから真。それまで出さない(前の「出さない」)。feature 5 なしに出さない(CM:161-162)。出さないときの target の扱いは表 2.4 の 4。注(2026-10-22、CP-M5b-3 の次の直しの束。J-3027): **真**(出す)。W1 の層と適応の段の試験は koke-render の FP16 の decode の L3(直接と窓の層、適応あり・なし) | :156 |
| feature | windows_scrgb(7) | —(要求 `create_windows_scrgb` は v1) | 出す | 出す | 出す | 12 の 8 で FP16 を入れたとき。入れないときは全部の版で出さない | :165、:474 |
| feature | windows_bt2100(8) | —(要求 `create_windows_bt2100` は since 3) | 出さない | 出さない | 出す | v1、v2 のクライアントは要求を送れない | :167、:601 |
| tf_named | bt1886(1) | — | 出す | 出す | 出す | 計画 4.4 | :271 |
| tf_named | gamma22(2) | — | 出す | 出す | 出す | タグなしと同じ(3 の 4) | :284 |
| tf_named | gamma28(3)、st240(4)、log_100(6)、log_316(7)、xvycc(8)、st428(12) | — | 出さない | 出さない | 出さない | 要るクライアントがない(推論)。設計書 §6.6 の一覧にない | :296、:302、:314、:319、:324、:364 |
| tf_named | ext_linear(5) | — | 出す | 出す | 出す | scRGB と FP16(12 の 8) | :308 |
| tf_named | srgb(9) | deprecated 2 | 出す | 出さない | 出さない | v1 だけ(12 の 13)。decode は gamma22(3 の 4) | :330 |
| tf_named | ext_srgb(10) | deprecated 2 | 出さない | 出さない | 出さない | 設計書 §6.6 の一覧にない | :340 |
| tf_named | st2084_pq(11) | — | 出す | 出す | 出す | HDR10 | :346 |
| tf_named | hlg(13) | — | 出さない | 出さない | 出さない | HLG は v1 の外(設計書 §6.6) | :370 |
| tf_named | compound_power_2_4(14) | since 2 | 出さない | 出す | 出す | v2 で srgb を置き換えたもの(12 の 12) | :391 |
| primaries_named | srgb(1)、bt2020(6)、dci_p3(8)、display_p3(9) | — | 出す | 出す | 出す | 3 の 6(dci_p3 の白は D65 でなく Bradford で合わせる) | :178、:226、:241、:247 |
| primaries_named | pal_m(2)、pal(3)、ntsc(4)、generic_film(5)、cie1931_xyz(7)、adobe_rgb(10) | — | 出さない | 出さない | 出さない | 要るクライアントは `set_primaries` の xy で表せる(feature set_primaries を出す)。計画 4.4 の一覧にない | :190–:258 |
| done | — | — | 送る | 送る | 送る | 広告の終わり | :580 |

- Y0c(Mesa の WSI が求めるもの)で足りないものが分かれば、CP-M5b-1 でこの表と計画 4.4 を改める(計画 4.4 の注。PR-17)。
- 注(2026-10-16、CP-M5b-1。J-2535、J-2536): Y0c の結果で、Mesa 26.2.4 の WSI は v3 の global にも版 1 で bind し、v1 の列で HDR10 の道に足りない広告はない(表はそのまま。v2 以上に srgb を出さない)。足りないのは `extended_target_volume` だけで(Mesa の `EXTENDED_SRGB_LINEAR` は srgb の primaries、ext_linear、feature 6 が揃うときだけ出る)、上の行を `ColorSupport` に結んだ。Q2 の作業者が欄を偽で足し、L0 に「feature 6 は feature 5 なしに出ない」を足す。Y0c の v2/v3 の `base` の結果は仮の manager が版の列を取り違えたもので本物を写さない(H4-4。`docs/research/evidence/m5b-y0/wsi.md` の注)。版ごとの確かめは e2e の煙 `nested_color_manager_versions`(CP-M5b-1 の直し)。
- 注(2026-10-16、M5b の波 1 の Q1): この表を `KC/protocols/color_management/advertisement.rs` の表(`INTENTS`、`features(ColorSupport)`、`TRANSFER_FUNCTIONS`、`PRIMARIES`。値ごとの `Offer`: `Never`、`Always`、`Since(v)`、`Before(v)`)に写した。windows_scrgb は app の層の `ColorSupport`(`KC/app/globals/color.rs`。12 の 8 の (a)、J-286)で決まる。L0 は XML と、L2 は v1、v2、v3 の bind で受けた事象の列とこの表の写しを照らす。事象の順は intent、feature、tf、primaries の各々値の小さい順、最後に `done`(XML は順を決めない)。Y0c の結果はまだ入っていない(`advertisement.rs` の頭と `KC/app/globals/color.rs` の頭の「Y0c:」の注が口)。research/04:42 の「srgb をどの版でも出す」は採らない(12 の 13)。

### 1.3 要求と事象の版(kokeWM が送るもの、受けるもの)

| interface | 要求 / 事象 | XML の版 | kokeWM の扱い | CM |
|---|---|---|---|---|
| `wp_color_manager_v1` | `get_image_description`(参照から) | since 2 | 受ける。ただし M5b の kokeWM には `wp_image_description_reference_v1` を作るプロトコルがなく、引数に渡せる object がない(届かない道。表 2.2 の注) | :587 |
| `wp_color_manager_v1` | `create_windows_bt2100` | since 3 | 受ける(v3 だけ)。PQ、BT.2020、基準の白 203 の記述(CM:614-616)。`get_information` を許さない | :601 |
| `wp_color_manager_v1` | ほかの要求(`get_output`、`get_surface`、`get_surface_feedback`、`create_icc_creator`、`create_parametric_creator`、`create_windows_scrgb`) | v1 | 受ける。`create_icc_creator` はいつも `unsupported_feature`(表 2.2) | :399–:474 |
| `wp_color_management_surface_feedback_v1` | `preferred_changed`(32 ビット) | deprecated 2 | v1 の object にだけ送る | :815 |
| `wp_color_management_surface_feedback_v1` | `preferred_changed2`(64 ビット) | since 2 | v2、v3 の object にだけ送る | :882 |
| `wp_image_description_v1` | `ready`(32 ビット) | deprecated 2 | v1 の object にだけ送る。identity は 1.5 の 32 ビットの割り当て | :1477 |
| `wp_image_description_v1` | `ready2`(64 ビット) | since 2 | v2、v3 の object にだけ送る | :1512 |
| `wp_color_management_output_v1` | `image_description_changed` の後の `wl_output.done` | v1 | presented の状態が変わった後に、その出力の全部の object に送り、続けて `wl_output.done` を 1 回(4.3、ADR-029 決定 34) | :652-660 |
| `wp_image_description_info_v1` | 全部の事象 | v1 | 版で変わらない(表 1.4) | :1547– |
| `wp_image_description_reference_v1` | `destroy` | v1(frozen) | 作る道がない(上の行) | :1739 |

- 版の外の要求(v1、v2 の object に since 3 の `create_windows_bt2100`、v1 の object に since 2 の `get_image_description`)は、kokeWM の handler に届く前に wayland-backend が断る(推論。Q1 で本物の client の試験で確かめる)。kokeWM はこれに自分の誤りを足さない(表 2.7)。
  - 注(2026-10-16、M5b の波 1 の Q1): 確かめた。wayland-backend 0.3.17 の `process_request`(`rs/server_impl/client.rs:580`)は要求の `since` が object の版より新しいと `wl_display.error`(`invalid_method`、1)で接続を終え、handler を呼ばない。L2 `app::globals::color::tests::a_request_newer_than_the_managers_version_never_reaches_kokewm` が v1 と v2 の `create_windows_bt2100` で見る(wayland-client は送る側で版を検べない)。`get_image_description` は引数の `wp_image_description_reference_v1` を作る道がないので、本物の client から送れない(同じ backend の検べに当たる)。

### 1.4 `get_information` で送るもの(出力の記述と preferred の記述)

`get_information` を許すのは、出力の `get_image_description` と feedback の `get_preferred`、`get_preferred_parametric` で作った記述だけ(CM:684、:846)。作り手(params、scRGB、BT.2100)の記述は許さない(CM:518、:625、:1118。表 2.2 の `no_information`)。parametric の記述は primaries、named_primaries(あれば)、tf_named、luminances、target_primaries、target_luminance を必ず送り、target_max_cll と target_max_fall は値があるときだけ(CM:1552-1562)。

| 記述 | `primaries_named` / `primaries`(xy) | `tf_named` | `luminances`(min × 10000、max、基準) | `target_primaries` | `target_luminance` | `target_max_cll` / `target_max_fall` |
|---|---|---|---|---|---|---|
| SDR の出力 | srgb / BT.709 の xy | gamma22 | 2000、基準、基準(基準は `reference_white`、既定 203。min 0.2 と max = 基準は計画 4.3 の推論) | EDID の基本ブロックの色度(読めなければ BT.709。3 の 27) | 0.2、基準 | 送らない |
| HDR10 の出力 | bt2020 / BT.2020 の xy | st2084_pq | 0、10000(min + 10000。CM:1233-1234)、`sdr_white`(CP-M5b-0 で 50 から改めた。今の PQ の encode が読み B の decode の逆になる値。J-2347) | EDID の色度(読めなければ BT.2020) | `DisplayLuminance` の min、peak(上書きと ADR-008 の clamp の後。パネルの黒はここ) | peak、frame-average |
| preferred | その surface の主の出力の記述と同じ(3 の 11) | 同 | 同 | 同 | 同 | 同 |

- どの行も v1 で表せる値だけ(tf は gamma22 と st2084_pq、primaries は名前と xy)なので、M5b では `failed(low_version)` を送る場合がない(表 2.3 の 1)。
- 注(2026-10-16、M5b の波 2 の作業者 Q23): Q4 が出力ごとの記述を presented の色から作るまで、どの出力も SDR の行(gamma22、srgb、2000 / 203 / 203、target は BT.709 の xy と 2000 / 203。EDID の色度はまだ結ばない)で、preferred も同じ記録。事象は primaries、primaries_named、tf_named、luminances、target_primaries、target_luminance、target_max_cll、target_max_fall(値があるとき)、done の順。`done` は info の object を壊す destructor の事象で、wayland-backend は要求の中で作った child の data を要求が返った後に置くので、要求の中では送れない。kokeWM はその前の事象を要求の中で、`done` をループの 1 回の終わり(クライアントへ送る直前)に送る。
- 注(2026-10-16、Q23 の軽い見直し。J-2638): この遅れで、`get_information` に続けて同じ束で送った `wl_display.sync` の callback の `done` は info の `done` より先に出る(sync の「前の要求とその事象は先に済む」の約束から外れる)。両方は同じ flush に載るので、受けたものを全部 dispatch する libwayland と wayland-client の roundtrip では普通は見えないが、送りの buffer が途中で溢れて書き込みが分かれると、roundtrip が返った時に info がまだ終わっていないことがありうる(推論)。testkit の `Fixture::roundtrip` も受けたものを全部 dispatch するので、この順を見ない。直すには wayland-backend の、要求の後に child の data を置く所(`common_poll.rs` の `unwrap`)の patch(ADR-002 の形)か upstream の直しが要る。

### 1.5 identity の事象

| 事象 | 値 | 割り当て | 規則 |
|---|---|---|---|
| `ready2`、`preferred_changed2` | 64 ビット(hi、lo) | 台帳の記録ごとに、プロセスで単調な数(1 から。0 を使わない) | 使い回さない(CM:1533)。同じ時に生きる 2 つの記録は同じ数を持たない(CM:1523-1525) |
| `ready`、`preferred_changed` | 32 ビット | 64 ビットと別の割り当て。非 0、生きている記録の間で一意。記録を最初に v1 のクライアントに見せるとき(`ready` か `preferred_changed`)に割り当て、記録が消えるまで持つ | XML は「v1 の protocol object が全部消えたら使い回してよい」(CM:1485-1488)。kokeWM はもっと狭く、記録が生きている間は使い回さない(計画 4.3)。64 ビットの下位の切り出しにしない |

- 試験(計画 4.3): 32 ビットの代わりに 8 ビットの割り当てを差し込み、一巡、衝突のなさ、記録が消えた番号の再利用を確かめる。proptest は作り直し、出力の抜き差し、クライアントの切断を混ぜる。
- 注(2026-10-16、M5b の波 2 の作業者 H1Q4。judgment-log 45.6): 出力の記述(Q4)の identity は、Q2 の台帳がまだない波 2 の間、64 ビットは `1 << 63` から、32 ビットは `1 << 31` から単調に数え、使い回さない(見せる記述が変わるたびに新しい記録、同じ記述なら今の記録)。クライアントの記述は下から数えるので重ならない。統合で Q2 の台帳に結んでよい。統合で結んだ(2026-10-16、J-2686): 出力の記述は台帳の記録で、上の 1.5 の数え方のまま(同じ記述は、記録が生きている間、クライアントの記述と同じ identity)。台帳の上限は出力の記録を断らない(J-2687)。

## 2. 誤りの表

### 2.1 読み方

- 3 つの分け: **protocol の誤り**(`post_error`。クライアントは切られる)、**`failed` の事象**(記述の object が `failed(cause)` を受け、ほかは続く。CM:1457-1469)、**誤りにしない**(XML が実装に任せたもの。kokeWM の選びを表 2.4 に書く)。
- 計画 2.1 の 2 の「誤りの値の全部を覆う試験」: 試験は XML の `<enum name="error">` を全部の interface で読み、値ごとに (a) 赤の試験が 1 つ以上ある、か (b) この文書の「届かない」の列に理由つきで載っている、のどちらかでなければ落ちる。届かない値を黙って抜かない(J-2273)。
- 検べる順(1 つの要求に 2 つの誤りが当たるとき): 「inert」→「feature がない(`unsupported_feature`)」→「もう設定した(`already_set`)」→「値が広告の外(`invalid_*`)」。wlroots と同じ順(XML は順を言わない。J-2272)。
- 「試験の筋」の列は Q の L2 の赤の筋。名は作る作業者が決める。
- 注(2026-10-16、M5b の波 2 の作業者 Q23): `set_image_description` は inert → ready でない記述(`image_description`)→ 広告の外の intent(`render_intent`)の順に検べる(ready でないのは「設定済み」と同じ状態の類と読んだ)。L2 は `KC/app/color/tests/`(作り手は `creators.rs`、surface と feedback は `surfaces.rs`、info は `information.rs`、予算は `budgets.rs`)、覆いの試験は `coverage.rs`(XML の `error` と `cause` の全部の値を読み、行ごとに赤の試験の `fn` が L2 の源にあるか、届かない理由を見る)。

### 2.2 color-management-v1 の protocol の誤り

| interface | 誤り(値) | 要求 | 条件 | 版 | 届くか | 試験の筋 | CM |
|---|---|---|---|---|---|---|---|
| `wp_color_manager_v1` | unsupported_feature(0) | `create_icc_creator` | いつも(icc_v2_v4 を出さない) | 全部 | 届く | v1、v2、v3 で `create_icc_creator` → 誤り | :98-100、:440-450 |
| 同 | 同 | `create_windows_scrgb` | windows_scrgb を出さないとき(12 の 8 で FP16 を入れないとき) | 全部 | 12 の 8 の (a) では届かない(上の行が値を覆う) | — | :514-516 |
| 同 | 同 | `create_parametric_creator`、`create_windows_bt2100` | feature を出さないとき | — | 届かない(parametric はいつも出す。bt2100 は v3 で出し、v1、v2 は要求を送れない) | — | :464-466、:621-623 |
| 同 | surface_exists(1) | `get_surface` | その `wl_surface` に生きた `wp_color_management_surface_v1` がある(destroy の後はまた作れる) | 全部 | 届く | 2 回目の `get_surface` → 誤り。destroy の後の 3 回目は通る | :101-102、:413-414 |
| `wp_color_management_surface_v1` | render_intent(0) | `set_image_description` | intent が広告の外(perceptual 以外。列挙の外の値も) | 全部 | 届く | relative(1)と 99 → 誤り | :722、:756-760 |
| 同 | image_description(1) | `set_image_description` | 記述が ready でない。kokeWM の作り手は `create` の処理の中で `ready` か `failed` を送るので、ready でないのは `failed` を受けた記述だけ(`create` の直後に続けて送った set は ready の後に処理される) | 全部 | 届く | `failed(unsupported)` の記述を set → 誤り。`create` に続けて送った set は通る | :724、:743-745 |
| 同 | inert(2) | `set_image_description`、`unset_image_description` | `wl_surface` が消えた | 全部 | 届く | surface を消して set と unset → 誤り。destroy は通る | :726、:732、:782 |
| `wp_color_management_surface_feedback_v1` | inert(0) | `get_preferred`、`get_preferred_parametric` | `wl_surface` が消えた | 全部 | 届く | surface を消して `get_preferred` → 誤り | :809、:827 |
| 同 | unsupported_feature(1) | `get_preferred_parametric` | parametric を出さないとき | 全部 | 届かない(parametric はいつも出す) | — | :811、:872-873 |
| `wp_image_description_creator_icc_v1` | incomplete_set(0)、already_set(1)、bad_fd(2)、bad_size(3)、out_of_file(4) | ICC の作り手の要求 | — | 全部 | 届かない(作り手を作る `create_icc_creator` がいつも誤り) | — | :932-945 |
| `wp_image_description_creator_params_v1` | incomplete_set(0) | `create` | tf(`set_tf_named` か `set_tf_power`)か primaries(`set_primaries_named` か `set_primaries`)がない | 全部 | 届く | tf だけ、primaries だけで `create` → 誤り | :1074、:1093-1095 |
| 同 | already_set(1) | `set_tf_named`、`set_primaries_named`、`set_primaries`、`set_luminances`、`set_mastering_display_primaries`、`set_mastering_luminance` | 同じ性質(tf、primaries、輝度、mastering の primaries、mastering の輝度)が設定済み。tf の 2 つの要求、primaries の 2 つの要求はそれぞれ 1 つの性質 | 全部 | 届く | `set_tf_named` を 2 回、`set_primaries_named` の後に `set_primaries` → 誤り。`set_max_cll` と `set_max_fall` の 2 回目は誤りにしない(表 2.4 の 2) | :1076、:1138、:1181、:1198、:1260、:1309 |
| 同 | unsupported_feature(2) | `set_tf_power` | いつも(set_tf_power を出さない)。`set_primaries`、`set_luminances`、`set_mastering_display_primaries`、`set_mastering_luminance` は feature を出すので届かない | 全部 | 届く(`set_tf_power` で) | `set_tf_power(22000)` → 誤り(冪の範囲の検べより先) | :1078、:1163-1165 |
| 同 | invalid_tf(3) | `set_tf_named` | その版で広告していない tf(表 1.2)。列挙の外の値も | 全部(値が版で変わる) | 届く | v1 で compound_power_2_4、v2 で srgb、どの版でも hlg と 99 → 誤り。v1 の srgb は通る | :1080、:1135-1136 |
| 同 | invalid_primaries_named(4) | `set_primaries_named` | 広告していない名(表 1.2)。列挙の外の値も | 全部 | 届く | pal と 99 → 誤り | :1082、:1177-1179 |
| 同 | invalid_luminance(5) | `set_luminances` | `reference_lum` ≤ `min_lum`(要求の時に)。`max_lum` ≤ `min_lum` は非 PQ の tf が決まっていれば要求の時に、まだなら `create` の時に見て(I3-03)、tf が st2084_pq なら見ない(max は min + 10000 に替わる。表 2.4 の 1) | 全部 | 届く | 基準 ≤ min → set で誤り。gamma22 で max ≤ min → create で誤り。PQ で max = 0 → 通る | :1084、:1233-1234、:1253-1254 |
| 同 | 同 | `set_mastering_luminance` | max ≤ min | 全部 | 届く | max = min → 誤り | :1353-1354 |
| 同 | 同 | `create` | max_cll と max_fall の両方があり max_fall > max_cll(0 は「ない」。表 2.4 の 3) | 全部 | 届く | cll 400、fall 1000 → 誤り | :1097-1098 |
| 同 | 同 | `create` | 輝度(主の min、max(st2084_pq は min + 10000)、基準、mastering の min と max、max_cll、max_fall)が鍵(1e-4 cd/m² の整数)に収まらない(2^63 × 1e-4 ≈ 9.22e14 cd/m² 以上。koke-color の `DescriptionError::KeyValueOutOfRange`。CP-M5b-1 の H2-3 で足した) | 全部 | 届かない(Wayland の uint は最大 4.29e9 cd/m²。koke-color の公開の API からだけ届く) | koke-color の L0 `a_luminance_beyond_the_keys_range_is_refused` | — |
| 同 | 同 | `create` | **v1 だけ**: max_cll(か max_fall)が 0 でなく設定されていて、既定を補った後の有効な mastering の輝度の範囲(設定しなければ primary の範囲。CM:1349-1351)の min 以下か max を越える(CP-M5b-0 で改めた。J-2356) | v1(v2、v3 は見ない) | 届く | 同じ要求の列を 3 つの版で: gamma22 の既定(max 80)に cll 100 → v1 だけ誤り、v2 と v3 は通る。mastering 0.005–1000 に cll 4000 → v1 だけ誤り。cll 0 は「ない」で通る(表 2.4 の 3) | :1100-1106 |
| `wp_image_description_v1` | not_ready(0) | `get_information` | ready でない(kokeWM では `failed` を受けた記述) | 全部 | 届く | `failed` の記述に `get_information` → 誤り | :1415-1417、:1438 |
| 同 | no_information(1) | `get_information` | 作った要求が許さない(params、scRGB、BT.2100、参照から作った記述は参照を作った要求に従う) | 全部 | 届く | params の記述に `get_information` → 誤り。出力の記述は通る | :1440、:1500-1503 |

- `wp_color_management_output_v1` は誤りの列挙を持たない。inert の object の要求は `failed(no_output)`(表 2.3)で、誤りにしない。
- `get_image_description`(参照から)の誤りは XML にない(参照を作る要求が許すかを決める。CM:591-592)。M5b の kokeWM には参照を作るプロトコルがないので、届かない(表 1.3)。

### 2.3 `wp_image_description_v1.failed` の cause(CM:1444-1455)

| cause(値) | どの要求の記述 | 条件 | 届くか | 試験の筋 |
|---|---|---|---|---|
| low_version(0) | 出力の `get_image_description`、feedback の `get_preferred`、`get_preferred_parametric` | その版の事象で記述を伝えられない(CM:690-694、:854-858) | M5b では届かない(表 1.4 の注。出力と preferred の記述は v1 で表せる)。道は残す | 試験の中だけで v2 の tf(compound_power_2_4)を持つ出力の記述を差し込み、v1 の object の `get_image_description` → `failed(low_version)`、v2 は ready2 |
| unsupported(1) | params の `create` | protocol の誤りでない組を koke-color の検査(`ImageDescription::parametric`、3 の 7)が断る: `set_primaries` の三角が退化する(面積が 0 に近い)、白色点が三角の外、どれかの y ≤ 0、xy が [0, 1] の外(CIE の xy の範囲) | 届く | 退化した三角と三角の外の白 → `failed(unsupported)`、クライアントは続く |
| operating_system(2) | params、scRGB、BT.2100 の記述 | 全体の台帳の記録 65536 を越える(CP-M5b-0 で改めた。J-2363。クライアントごとの object 4096 と作り手 4096(137 章で 64 から)は `failed` でなく接続の終わり。2.7)。記述の object はクライアントの予算の中で作る。接続に 1 回 WARN、`color.image_descriptions_rejected` を数える | 届く | 試験用の小さな台帳の上限で越え → `failed(operating_system)`、記録が消えると通る |
| no_output(3) | 出力の `get_image_description` | 出力の object が inert(出力のグローバルが消えた。ADR-019 の 5 秒の消し) | 届く | 出力を抜いて消しの後に `get_image_description` → `failed(no_output)` |

- `failed` の `msg` は人が読む短い英語(例 `the white point is outside the primaries`)。クライアントの接続ごとに `color` の target で DEBUG を 1 回(計画 2.3 の Proton の行)。

### 2.4 誤りにしないもの(XML が実装に任せた所の kokeWM の選び)

| # | 場面 | XML | kokeWM の選び | 判断 |
|---|---|---|---|---|
| 1 | `set_luminances` の `max_lum` ≤ `min_lum` で、tf が st2084_pq | 要求の文は誤りと言い(CM:1253-1254)、PQ では max を無視すると言う(CM:1233-1234)。tf は後で設定されうる | max の検べを `create` に回し、PQ なら見ない。基準 ≤ min は要求の時に誤り | J-2274 |
| 2 | `set_max_cll`、`set_max_fall` の 2 回目 | 要求の文に already_set がない(CM:1378-1396)。interface の説明は「set の要求は設定済みを検べる」(CM:1046-1048)が、2 つは「必須の性質」でない | 後の値で上書き(誤りにしない)。wlroots と同じ | J-2275 |
| 3 | max_cll、max_fall の 0。v1 の範囲の検べの「mastering の範囲」 | 既定は「定めない」(CM:1382、:1393)。v1 の検べは「mastering の輝度の範囲」と言い、未設定の既定は primary の範囲(CM:1349-1351) | 0 は「ない」(CTA-861-H の 0 = 不明。XML の v1 の文字どおりなら 0 は min L 以下で誤りだが、不明の値で接続を落とさない。別の決め J-2357)。v1 の検べは既定を補った後の有効な mastering の範囲で(CP-M5b-0 で改めた。J-2356。前の「明に設定したときだけ」は XML に例外の文がない。v1 で primary の範囲を越える max_cll を送るのは v1 の規則の違反) | J-2275、J-2356、J-2357 |
| 4 | target の色域が primary の色域を越える(extended_target_volume を出さない) | 「実装に任せる。断るのを勧めるが、色の乱れでもよい」(CM:1318-1324、:1367-1371) | 受ける。mastering の primaries は kokeWM の decode に使わない(メタデータ。色域の写像は出力の primaries へ)。退化した mastering の primaries は未設定と同じに扱う。どちらも接続に 1 回 DEBUG。`extended_target_volume` を出す間(1.2 の注)は越えるのが正しい使い方なので DEBUG を出さない(退化の DEBUG は残す。CP-M5b-1。J-2535)。 注(2026-10-22、M5b の残りの直しの作業者 M5L2): 実装に合わせて改めた。kokeWM は `extended_target_volume` をいつも出す(`app::globals::color`)ので越えの DEBUG はない。退化した mastering の primaries は `create` で未設定と読み、作った記述ごとに 1 行の DEBUG(`a description's mastering display primaries are no gamut: read as unset`。接続ごとの状態は持たない。`protocols::color_management::creator` の `mastering_primaries_that_are_no_gamut_are_unset_and_told_at_debug`) | J-2276、J-2535、J-3284 |
| 5 | タグのない surface | 「実装に任せる。sRGB として扱うのを勧める」(CM:762-766) | ブレンド空間の恒等(BT.709、gamma 2.2、1.0 = 基準の白。ADR-004、3 の 4) | 計画 3 の 4 |
| 6 | 非有限の値と伝達関数の定義域の外の画素 | 色は未定義(CM:752-754、:1060-1065)。clamp を求める文ではない | 実装の選び(ADR-029 決定 6。CP-M5b-0 で改めた。J-2348): NaN と ±∞ は新しい色の変換の入口で 0。gamma22 と v1 の srgb は符号つきで延ばす、gamma28 は広告しない(`invalid_tf`)、compound_power_2_4 と PQ は `sanitize` の後に [0, 1] に clamp、bt1886 は `E` を先に clamp せず `max(E + b, 0)` を評価して読み B(−b < E < 0 は小さな負、1 越えはそのまま)、ext_linear と scRGB は有限の値を全部保つ | J-2268、J-2348 |
| 7 | set の後で commit の前に記述の object を destroy | 副作用なし(CM:1429-1431)。set は写しの意味(CM:768-770) | 記録の参照で生きる(計画 4.2) | 計画 4.2 |
| 8 | 1 つの surface に複数の feedback の object | 制限の文がない | 許す。どれにも同じ `preferred_changed2` を送る | — |
| 9 | クライアントが `wl_output` を destroy | 色の object に影響しない(CM:639-642) | 出力のグローバルが消えるまで生きる | — |
| 10 | ready の記述の set | 「必ず受ける」(CM:747-748) | どの ready の記述も受ける(3 の 10)。描けない組は 4 の扱い | 計画 3 の 10 |

### 2.5 color-representation-v1 の protocol の誤り(計画 4.8 の詳細)

| interface | 誤り(値) | 時 | 要求 | 条件 | 届くか | 試験の筋 | CR |
|---|---|---|---|---|---|---|---|
| `wp_color_representation_manager_v1` | surface_exists(1) | 要求 | `get_surface` | その `wl_surface` に生きた object がある | 届く | 2 回目 → 誤り。destroy の後は通る | :56-59、:72-73 |
| `wp_color_representation_surface_v1` | alpha_mode(1) | 要求 | `set_alpha_mode` | 広告の外。3 つ全部を出すので、列挙の外の値(3 以上)だけ | 届く | 3 → 誤り | :140、:363-365 |
| 同 | coefficients(2) | 要求 | `set_coefficients_and_range` | 広告の外の組(identity と limited、smpte240、fcc、bt2020_cl、ictcp、列挙の外の値と範囲) | 届く | (identity, limited)、(fcc, full)、(99, full)、(bt709, 9) → 誤り | :142、:384-386 |
| 同 | chroma_location(5) | 要求 | `set_chroma_location` | 列挙の外(0 か 7 以上)。type_0–type_5 はどれも受ける(広告の口がない。3 の 13) | 届く | 0 と 7 → 誤り、1–6 は通る | :148、:416-417 |
| 同 | inert(4) | 要求 | 3 つの setter | `wl_surface` が消えた(destroy は通る) | 届く | surface を消して setter → 誤り | :146、:358、:376、:411 |
| 同 | pixel_format(3) | commit | `wl_surface.commit` | 内容がある(下の注)ときだけ: RGB の形式に identity 以外の係数、YCbCr の形式に identity の係数、chroma の位置を 4:2:0 の YCbCr でない形式(RGB を含む)に付けた | 届く | XR24 に (bt709, limited) → commit で誤り。NV12 に (identity, full) → 誤り。XR24 に type_2 → 誤り。バッファを外した commit は検べない | :144、:387-394、:419-424 |

- **内容**(J-2277): この commit の後に surface が見せるバッファ。この commit で attach したバッファ、なければ今のバッファ(metadata だけの commit は今のバッファと照らす)。null の attach の commit と、まだ何も attach していない surface は「内容がない」で検べない。同期の subsurface の commit は、その commit の要求の時に pending の組(と、attach がなければ親の commit を待つ cache の中の最後のバッファか今のバッファ)と照らす(Q5 で筋を詰める。計画 4.2 の commit の筋書き)。
- α の形は形式と照らさない(XML の pixel_format の文は係数と範囲、chroma の位置だけ。CR:384-394、:419-424)。α のない形式の α の形は使わない。
- 注(2026-10-16、M5b の波 2 の作業者 Q5P。J-2642–J-2645): 実装(`KC/protocols/color_representation/`)の読み。内容の決め(attach したバッファ、なければ今見せているバッファ)は app が行い、形式の族を `verify_commit(surface, Option<PixelFamily>)` に渡す(kokeWM は今のバッファを `SurfaceAttributes` から renderer の状態に移すので、プロトコルのモジュールからは見えない。波 4)。形式の族は RGB、4:2:0 の YCbCr(NV12、NV21、NV15、P010、P012、P016、YUV420、YVU420、YUV420_8BIT、YUV420_10BIT、X0L0、Y0L0)、ほかの YCbCr(4:2:2、4:4:4、4:1:1、4:1:0 と packed の YUV)の 3 つで、YUV の fourcc の外は RGB。1 つの commit で係数と chroma の位置の両方が合わないときの文は係数のもの(誤りの値は同じ `pixel_format`)。α を明に premultiplied_electrical にした surface も metadata ありとする(直接スキャンアウトの条件 `is_unset` は偽)。L0 の覆いの試験(2.1)は XML の写し `docs/research/evidence/m5b-cm/color-representation-v1.xml` の 2 つの interface の誤りの値 6 つを、L2 の試験の名と照らす。
- 注(2026-10-21、M5b の波 4 の作業者 Q5W。judgment-log 51.3 の J-2953、J-2954): 内容の決めの実装(`KC/app/color/representation.rs`)。pre-commit のフックが commit の要求ごとに attach の形式の族を surface に覚え(null の attach は「なし」)、attach のない commit はその値と照らす。commit は来た順に当たるので、これはその commit が当たった後に見せるもの: 上の同期の subsurface の筋も、暗黙の同期の blocker や commit timer で待つ commit の後の metadata だけの commit も同じ規則(どちらも L2 で照らした)。dmabuf でも shm でもないバッファ(single-pixel buffer)は RGB の族。
- 注(2026-10-21、M5b の波 4 の作業者 W5H3。W5): 直接スキャンアウトの門(`app::color::scanout_eligibility`)は koke-color の `ScanoutEligibility`(`ColorRepresentation::decoded` で写す。統合で Q5W の写しの 1 つにした。J-3005)に、上の注の読みを足す: koke-color の `Representation` は α を既定と区別しないので、koke-color が `Eligible` でも `is_unset` が偽(α を明に premultiplied_electrical にしただけの surface を含む)なら `Ineligible(Representation)`(J-2645 のとおり。安全の側)。
- 広告(計画 4.8): `supported_alpha_mode` は 3 つ全部、`supported_coefficients_and_ranges` は (identity, full)、(bt601, full)、(bt601, limited)、(bt709, full)、(bt709, limited)、(bt2020, full)、(bt2020, limited) の 7 組、続けて `done`。

### 2.6 color-representation で誤りにしないもの

| 場面 | XML | kokeWM の選び |
|---|---|---|
| metadata のない YCbCr の surface | 実装に任せる(CR:127-130) | bt709 limited、chroma の位置 type_0(推論。H.273 の既定。計画 4.8) |
| α の形がない | premultiplied_electrical と見なす(CR:129-130) | 同じ |
| object の destroy | 全部を unset、次の commit で効く(CR:152-160) | 同じ(double-buffer) |
| 形式と合わない α の形 | 文がない | 誤りにしない(上の注) |

### 2.7 XML の外で決まるもの

- **列挙の外の値**: wayland-rs は `enum` 属性の uint を `WEnum::Unknown` で渡すので、kokeWM の handler が列挙の外の値を受ける。表 2.2 と 2.5 のとおり、その要求の「広告の外」の誤り(`render_intent`、`invalid_tf`、`invalid_primaries_named`、`alpha_mode`、`coefficients`、`chroma_location`)にする。
- **版の外の要求**: wayland-backend が kokeWM の handler の前に断る(推論。表 1.3 の注)。
- **inert の出力の object の要求**: `get_image_description` は `failed(no_output)`、destroy は通る。
- **切断と破棄**: クライアントの切断と surface の破棄で、台帳の参照、終わっていない作り手、保持のバッファが漏れない(計画 4.2 の commit の筋書き)。誤りの事象はない。
- 注(2026-10-16、M5b の波 2 の作業者 Q23): 予算と台帳の上限を入れた(`KC/app/color/descriptions.rs` の `Limits`、`Budgets`)。`no_memory` は wl_display の object(protocol の id 1)への `wl_display.error`(code 2)で、WARN を 1 回。`failed(operating_system)` の WARN は接続の予算が生きている間に 1 回。台帳 `color.image_descriptions_rejected` は数の台帳でなく `Descriptions::rejected` の数(IPC や stats へは出していない)。
- **クライアントごとの予算**(CP-M5b-0 で足した。J-2363。ADR-029 決定 15): 記述の protocol object(Pending、Ready、Failed の全部。作り手の `create`、出力の `get_image_description`、feedback の `get_preferred`、`get_preferred_parametric`)4096 と、終わっていない作り手 4096(2026-11-25 に 64 から上げた。judgment-log 137 の J-10282。64 に届いたクライアントに WARN を 1 回)を、object を作る要求の入口で予約し、記述の object は destroy と切断で、作り手は `create`(destructor)と切断で返す(作り手に destroy はない)。越える要求は object を作れない資源の不足として、接続を `wl_display.error(no_memory)` で終える(wayland の資源の不足。最後の手段。WARN を 1 回)。CM の誤りの列挙の外なので、表 2.2 の覆いの試験の対象ではない。試験(Q2 の L2): `create` しない作り手を予算より 1 つ多く(4097 個。256 個ごとに往復)、Failed の記述を持ち続けて 4097 個、出力と preferred の記述を取り続けて 4097 個で、どれも接続が終わり、台帳(`color.image_description_objects`、`color.creators`)が 0 に戻る。

## 3. 表の数(試験の目安)

| 表 | 行 | 覆う試験 |
|---|---|---|
| 1.2 広告 | intent 6、feature 9、tf 14、primaries 10 の値(XML の全部) × 3 版 | Q1 の L0(XML と照らす)と L2(本物の client の bind) |
| 1.3 要求と事象の版 | 10 行 | Q1、Q2、Q3 の L2 |
| 1.5 identity | 2 行 | Q2 の proptest と 8 ビットの一巡 |
| 2.2 CM の誤り | 誤りの値 20(6 つの interface。届く 14、届かない 6: ICC の作り手の 5 と feedback の unsupported_feature。manager の unsupported_feature の届かない道は、届く道が同じ値を覆う) | Q2、Q3 の L2 と XML から作る覆いの試験 |
| 2.3 failed | 4 | Q2、Q4 の L2 |
| 2.5 CR の誤り | 6 | Q5 の L0(組の表)と L2 |

## 4.5 surface の decode、輝度の表、push(作業者 B0B)

### 4.5.1 付録の読み: 黒の扱い(計画の表との違い)

> 2026-10-16 の統合の注(J-2305): ADR-029 の草案の決定 5(作業者 B0A、J-2267)は、下の読み A と B のどちらでもなく、付録の式を `L_B = 0` で評価する読み(`rel = L_W·O/ref`、PQ は `10000·O/ref`、bt1886 は `L_W·E^2.4/ref`)を採っている。`L_W = ref` の記述と bt1886 の黒では B と同じ値で、`L_B > 0` の記述のほかの所で違う(gamma 系で `L_W ≠ ref` のときと PQ は倍率 `ref/(ref − L_B)`。bt1886 は `a`、`b` の形のため暗部の曲線も違う)。どちらを採るかは CP-M5b-0(A3 の照らしと一緒)で決め、決めた側に合わせて下の表か ADR を改める。
>
> 2026-10-16 の CP-M5b-0 の注(J-2346、J-2347): **読み B を採った**(ADR-029 決定 5 を B に改めた)。付録の EOTF、基準の白の錨、恒等の 3 つを全部守るのは B だけ(`L_B = 0` の読みは `set_luminances(0.2, 400, 200)` の基準の白の信号が 0.9995 で錨を外し、bt1886 の暗部の曲線を変える)。B の弱みとされた「PQ の出力の encode の逆にならない(2.5e-5)」は、HDR の出力の記述の主の輝度を 0 / 10000 / `sdr_white` にして消した(1.4)。下の表の列「計画の式」は前の `L_B = 0` の読みの値で、記録として残す(試験の期待は B の列)。黒点の補償は perceptual の合成の方針(下の理由の (3))として ADR-029 に書いた。

付録(規範)は伝達関数の光を `L = (L_W − L_B)·O + L_B`(gamma22、gamma28、compound_power_2_4、ext_linear)、`L = 10000·O + L_B`(st2084_pq)、BT.1886 の `L = a·max(E + b, 0)^2.4`(`a`、`b` は `L_W`、`L_B` から)と書く。つまり信号 0 は 0 cd/m² でなく `L_B` になる(gamma22 の既定なら 0.2 cd/m²)。

m5b-plan 4.5 の表は、gamma22、compound_power_2_4、ext_linear の行を `V^2.2 × max / ref`(`L_B` を無視)、bt1886 の行を `L / ref`(`L_B` を含む)で書いており、2 つの読みが混ざっている。`L_B > 0` のとき、計画の式では `reference_lum` の信号が 1.0 にならない(下の表の set_luminances(0.2, 400, 200) の行で 0.9995)。CM の `set_luminances`(CM:1243-1246)は「どの記述でも `reference_lum` の信号は同じ出力の水準になる」(錨)を求める。

| 読み | rel | 信号 0 の rel(gamma22 既定) | 錨(ref → 1.0) | 恒等の不変条件(タグなし = gamma22 既定) | SDR 8 ビットの黒(gamma22 既定) |
|---|---|---|---|---|---|
| A(絶対。付録の L をそのまま基準で割る) | `L / ref` | 0.0025 | 守る | 破る(黒が浮く) | 17(タグなしは 0) |
| B(記述の黒をブレンド空間の 0 に。黒点の合わせ) | `(L − L_B) / (ref − L_B)` | 0 | 守る | 守る(gamma22 で `L_W = ref` なら `O` そのもの) | 0 |
| 計画の表(混ざり) | gamma 系 `O·L_W/ref`、bt1886 `L/ref` | 0 | `L_B > 0` で外れる | gamma 系は守る、bt1886 は黒が 1e-4 | 0(bt1886 の黒は 4) |

- **案: 読み B を採る**(J-2290)。理由: (1) 恒等の不変条件(m5b-plan 2.1 の 4。SDR だけの場面の絵は 1 ビットも変わらない)は、タグのない surface と gamma22 の既定の記述の surface が同じ絵になることを要る。A では gamma22 の既定の記述を付けただけで黒が 8 ビットで 17 に浮く。(2) 錨は A と B の両方が守り、計画の式だけが外す。(3) kokeWM が広告する intent は perceptual だけ(4.4)で、知覚の intent は記述の黒を目標の黒へ写してよい。ブレンド空間の 0 は SDR の出力でコード 0(パネルの黒)、HDR の出力で PQ のコード 0 で、出力の記述(m5b-plan 4.3)の黒もそれに当たる。(4) A と B の差は `L_B` の数倍より暗い所と、`ref` の近くの 0.05 % 未満(set_luminances(0.2, 400, 200) の信号 1 が A で 2.0、B で 2.001)だけ。
- B の下の `SignalLuminance` の使い方(K3 への案): `rel = (L(E) − L_B) / (ref − L_B)`。gamma 系は `rel = O·(L_W − L_B)/(ref − L_B)`、PQ は `rel = 10000·O/(ref − L_B)`、bt1886 は `rel = (L(E) − L_B)/(ref − L_B)`。恒等の判定(m5b-plan 4.5)の「`unit_nits == reference_white_nits`」は B の下で `L_W == ref` と読めば今のまま使える(gamma22 で `L_W = ref` なら `L_B` に依らず `rel = O`)。
- headroom も同じ読みで: `(content_peak − L_B)/(ref − L_B)`(4.5.3)。
- m5b-plan 4.5 の表の列「ブレンド空間の値」は `rel`(符号つき gamma 2.2 で encode する前の線形の光)で、ブレンド空間の値(encode した後)ではない(J-2291)。下の表は両方を出す。

### 4.5.2 伝達関数ごとの手の値(T1)

列: `E` は信号、`O` は付録の正規化の光(bt1886 は `O` を使わない)、`L` は付録の光、`A` と `B` は 4.5.1 の読みの rel、「計画の式」は m5b-plan 4.5 の表の式の値、「B のブレンド値」は B の rel をブレンド空間(符号つき gamma 2.2)に encode した値、最後の列は SDR の出力の 8 ビットのコード(A / B)。PQ の行は光から書いた(`E = PQ⁻¹((L − L_B)/10000)`)。

| 記述(black / max / ref) | 信号 E | O(正規化の光) | L(cd/m²) | A: L/ref | B: (L−Lb)/(ref−Lb) | 計画の式 | B のブレンド値 | SDR 8 ビット(A / B) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| gamma22(0.2 / 80 / 80) | 0 | 0 | 0.2 | 0.0025 | 0 | 0 | 0 | 17 / 0 |
| gamma22(0.2 / 80 / 80) | 0.5 | 0.217638 | 17.5675 | 0.219594 | 0.217638 | 0.217638 | 0.5 | 128 / 128 |
| gamma22(0.2 / 80 / 80) | 1 | 1 | 80 | 1 | 1 | 1 | 1 | 255 / 255 |
| gamma22 set_luminances(0.2 / 400 / 200) | 0 | 0 | 0.2 | 0.001 | 0 | 0 | 0 | 11 / 0 |
| gamma22 set_luminances(0.2 / 400 / 200) | 0.5 | 0.217638 | 87.2115 | 0.436058 | 0.435493 | 0.435275 | 0.685331 | 175 / 175 |
| gamma22 set_luminances(0.2 / 400 / 200) | 0.7295741 | 0.49975 | 200 | 1 | 1 | 0.9995 | 1 | 255 / 255 |
| gamma22 set_luminances(0.2 / 400 / 200) | 1 | 1 | 400 | 2 | 2.001 | 2 | 1.37066 | 255 / 255 |
| compound_power_2_4(0.2 / 80 / 80) | 0 | 0 | 0.2 | 0.0025 | 0 | 0 | 0 | 17 / 0 |
| compound_power_2_4(0.2 / 80 / 80) | 0.04045 | 0.00313081 | 0.449838 | 0.00562298 | 0.00313081 | 0.00313081 | 0.0727214 | 24 / 19 |
| compound_power_2_4(0.2 / 80 / 80) | 0.5 | 0.214041 | 17.2805 | 0.216006 | 0.214041 | 0.214041 | 0.496227 | 127 / 127 |
| compound_power_2_4(0.2 / 80 / 80) | 1 | 1 | 80 | 1 | 1 | 1 | 1 | 255 / 255 |
| bt1886(0.01 / 100 / 100) | 0 | — | 0.01 | 0.0001 | 0 | 0.0001 | 0 | 4 / 0 |
| bt1886(0.01 / 100 / 100) | 0.5 | — | 19.9409 | 0.199409 | 0.199329 | 0.199409 | 0.480422 | 123 / 123 |
| bt1886(0.01 / 100 / 100) | 1 | — | 100 | 1 | 1 | 1 | 1 | 255 / 255 |
| ext_linear(0.2 / 80 / 80) | -0.5 | -0.5 | -39.7 | -0.49625 | -0.5 | -0.5 | -0.72974 | 0 / 0 |
| ext_linear(0.2 / 80 / 80) | 0 | 0 | 0.2 | 0.0025 | 0 | 0 | 0 | 17 / 0 |
| ext_linear(0.2 / 80 / 80) | 1 | 1 | 80 | 1 | 1 | 1 | 1 | 255 / 255 |
| ext_linear(0.2 / 80 / 80) | 2 | 2 | 159.8 | 1.9975 | 2 | 2 | 1.37035 | 255 / 255 |
| windows_scrgb(0 / 80 / 203) | -0.5 | -0.5 | -40 | -0.197044 | -0.197044 | -0.197044 | -0.477911 | 0 / 0 |
| windows_scrgb(0 / 80 / 203) | 1 | 1 | 80 | 0.394089 | 0.394089 | 0.394089 | 0.654906 | 167 / 167 |
| windows_scrgb(0 / 80 / 203) | 2.5375 | 2.5375 | 203 | 1 | 1 | 1 | 1 | 255 / 255 |
| windows_scrgb(0 / 80 / 203) | 125 | 125 | 10000 | 49.2611 | 49.2611 | 49.2611 | 5.87922 | 255 / 255 |
| st2084_pq(0.005 / 10000.005 / 203) | 7.309559e-07 | 0 | 0.005 | 2.46305e-05 | 0 | 0 | 0 | — |
| st2084_pq(0.005 / 10000.005 / 203) | 0.5806863 | 0.0202995 | 203 | 1 | 1 | 0.999975 | 1 | — |
| st2084_pq(0.005 / 10000.005 / 203) | 0.7518266 | 0.0999995 | 1000 | 4.92611 | 4.92621 | 4.92608 | 2.06433 | — |
| st2084_pq(0.005 / 10000.005 / 203) | 1 | 1 | 10000.005 | 49.2611 | 49.2623 | 49.2611 | 5.87929 | — |

- bt1886 の定数(`L_W` 100、`L_B` 0.01): `a` = 94.90711071、`b` = 0.02201872597。
- set_luminances(0.2, 400, 200) の基準の白の信号は `E` = 0.7295741(A でも B でも rel 1.0。計画の式では 0.9995)。
- compound_power_2_4 は付録が [0, 1] に限る。kokeWM の負の値の扱い(符号を写す拡張、または clamp)は K1 で決める(この表は符号を写した)。
- PQ の基準の白 203 cd/m² の信号は、付録の `L_B` を入れると 0.5806863(入れないと 0.5806889)。10 ビットの全範囲のコードではどちらも 594(4.5.5)。
- 2026-10-16 の CP-M5b-0 の注(J-2362。Codex の見直しの D-13): PQ の `E = 1` の行の L は、付録の `10000·O + L_B` で 10000.005(前は 10000 と書いていた。A と B と計画の式の相対の値は 6 桁で変わらない: A = 10000.005/203 = 49.26111、B = 10000/202.995 = 49.26229)。列 A、B、計画の式の採否は 4.5.1 の注(B を採った)。bt1886 の B の係数(4.5.6 の ABI の `p0`–`p2`): 既定(0.01 / 100 / 100)で `b` = 0.02201872597、`c = a/(ref − L_B)` = 0.9491660237、`d = L_B/(ref − L_B)` = 1.00010001e-4。`E` = −0.01 → rel −7.66215e-05、`E` = −0.1(−b より下)→ −1.0001e-4(= −d)、`E` = 1.1 → 1.25115(`target/m5b/cp0/cp0_values.py`)。

### 4.5.3 headroom(T2)

`H_w` = 内容のいちばん明るい光 / 基準の白(m5b-plan 4.5)。content peak は max_cll、mastering の max、`set_luminances` の max の順に、なければ伝達関数の既定。列 A は `peak / ref`、列 B は 4.5.1 の読み `(peak − L_B)/(ref − L_B)`。

| 記述 | content peak の出どころ | peak | Lb | ref | A | B |
| --- | --- | --- | --- | --- | --- | --- |
| gamma22 既定 | max(TF の既定) | 80 | 0.2 | 80 | 1 | 1 |
| gamma22 set_luminances(0.2, 400, 200) | set_luminances の max | 400 | 0.2 | 200 | 2 | 2.001 |
| bt1886 既定 | max | 100 | 0.01 | 100 | 1 | 1 |
| windows_scrgb | 既定(125 × 80) | 10000 | 0 | 203 | 49.2611 | 49.2611 |
| st2084_pq 既定 | max = min + 10000 | 10000.005 | 0.005 | 203 | 49.2611 | 49.2623 |
| st2084_pq + mastering max 1000 | mastering の max | 1000 | 0.005 | 203 | 4.92611 | 4.92621 |
| st2084_pq + max_cll 4000 | max_cll | 4000 | 0.005 | 203 | 19.7044 | 19.7049 |
| st2084_pq + set_luminances(0.005, —, 100) | min + 10000 | 10000.005 | 0.005 | 100 | 100 | 100.005 |

- PQ の既定と windows_scrgb の既定は、どちらも 10000 cd/m² を 203 cd/m² の基準で見て 49.26(m5b-plan 4.5 の「PQ は 10000、scRGB は 125 × 80」と同じ)。
- 2026-10-16 の CP-M5b-0 の注(J-2346): 列 B を採った(ADR-029 決定 9 の headroom)。

### 4.5.4 名のある primaries → BT.709 の行列(T3。K2 の手の値)

`rgb_to_xyz` は goldens.py の RP 177。白色点が D65 と違う dci_p3 だけ Bradford で D65 に適応した(`M_709⁻¹ · Bradford(DCI 白 → D65) · M_DCI`)。srgb の行は単位行列(50 桁で 1e-50 の丸めは 0 と書いた)。

| primaries(名前) | 白 | 行 1 | 行 2 | 行 3 | (1,1,1) の写り |
| --- | --- | --- | --- | --- | --- |
| srgb | (0.3127, 0.3290) | [1, 0, 0] | [0, 1, 0] | [0, 0, 1] | (1, 1, 1) |
| bt2020 | (0.3127, 0.3290) | [1.660491, -0.5876411, -0.07284986] | [-0.1245505, 1.1329, -0.008349423] | [-0.01815076, -0.1005789, 1.11873] | (1, 1, 1) |
| display_p3 | (0.3127, 0.3290) | [1.22494, -0.2249402, 0] | [-0.04205695, 1.042057, 0] | [-0.01963755, -0.07863605, 1.098274] | (1, 1, 1) |
| dci_p3 | (0.314, 0.351) | [1.157516, -0.1549624, -0.002554028] | [-0.04150007, 1.045568, -0.004067852] | [-0.01805004, -0.07857827, 1.096628] | (1, 1, 1) |

- Bradford(DCI の白 (0.314, 0.351) → D65): `[1.0244967, 0.015163541, 0.019688522]`、`[0.025612193, 0.97258631, 0.0047163523]`、`[0.0063842307, −0.012268083, 1.1479424]`。
- bt2020 の行は goldens.py の `M2020_709`(koke-color の今のゴールデン)と同じ値。どの行列も (1, 1, 1) を (1, 1, 1) に写す(dci_p3 は適応の後)。
- dci_p3 の白の扱い(Bradford で D65 に寄せる)は perceptual の intent の下の計画のまま(m5b-plan 0 章の K2)。absolute の intent は広告しない(4.4)。
- 2026-10-16 の注(M5b の波 1 の作業者 K123。K2): 上の表の 4 行は `rgb_to_rgb_adapted` が出し、`crates/koke-color/tests/goldens.rs` の `named_primaries_matrix_goldens` が 1e-12 で固める(goldens.py に同じ定義の計算を足した)。Bradford の行列と DCI-P3、Display P3 の色度は広く公表された値のままで、規格の本文との照らしはまだ(ネットなし。上の頭書きの「推論」のまま)。srgb → Display P3 は覚えている 7 桁の値と 1e-6 で合う(出どころは未確認と試験の注に書いた。judgment-log 42.1)。

### 4.5.5 出力の encode(T4。今のまま)

| sdr_white | PQ(白) | 10 ビットの全範囲の符号 | PQ((白 − 0.005)/10000)(読み B の出力の記述) | 符号 |
| --- | --- | --- | --- | --- |
| 80 | 0.4858568 | 497 | 0.4858506 | 497 |
| 203 | 0.5806889 | 594 | 0.5806863 | 594 |
| 300 | 0.6218628 | 636 | 0.6218611 | 636 |

- 計画の手の値(80 / 203 / 300 → 0.48586 / 0.58069 / 0.62186、コード 497 / 594 / 636)は合う。読み B で出力の記述の `L_B` 0.005 を入れても 10 ビットのコードは変わらない(右の 2 列)。今の `EncodePlan::apply`(`KCO/output.rs`)は `L_B` を入れない形のまま(変えない)。
- 2026-10-16 の CP-M5b-0 の注(J-2347): HDR の出力の記述の主の黒を 0 にした(1.4)ので、出力の記述の `L_B` は 0 で、右の 2 列は使わない(記録として残す)。encode はバイトまで変えない。

### 4.5.6 push の割り当て(b30f920 の push の大きさで。計画の 104 B は古い)

m5b-plan 4.5 は「M4 の広げた四角 104 B の上に 144 B、計 248 B」と見積もった。b30f920 の push の大きさ(`KR/plan.rs` と `KR/plan/mesh.rs` の型の注。共有の上限は `KG/spirv_iface.rs` の `MAX_PUSH_BYTES` = 256)は次のとおりで、104 B は M4 の計画の推論の値(m4-plan 4.3)だった(J-2292)。

| 描画(`DrawOp`) | push の型(b30f920) | 大きさ | 次の vec4 の位置 | + decode の塊 96 B(下) | + YUV の行列そのもの 48 B | + 適応だけ 16 B(層を sample するとき) | sampler の binding |
|---|---|---|---|---|---|---|---|
| `Texture`(`texture.frag`) | `QuadPush` | 56 | 64 | 160(入る) | 208(入る) | 80 | 0 |
| `Plane`(`plane.frag`。効果が surface の要素を包む `PlaneElement`) | `PlanePush` | 152 | 160 | 256(ちょうど入る) | 304(入らない) | 176 | 0 |
| `Crossfade`(`crossfade.frag`) | `CrossfadePush` | 180 | 192 | 2 つの texture の decode は入らない | — | 208(入る) | 0 と 1(もう空きがない) |
| `Mesh`(`mesh.vert` + `plane.frag`) | `MeshPush` | 240 | 240 | 336(入らない) | — | 256(ちょうど入る) | 0 |
| `Sdf` | `SdfPush` | 192 | — | texture なし | — | — | — |

- **decode の塊の案(96 B)**: 色の行列 3 × vec4 = 48、ivec4 = 16(tf、α の形、YUV の係数と範囲の表の番号、旗)、vec4 = 16(倍率、`Lt` の clamp、適応の膝、適応の旗)、vec4 = 16(chroma の UV のアフィン: 横と縦の倍率とずれ。4.7.5)。YUV の行列とずれは shader の定数の表(CR の広告の YUV の組: bt601、bt709、bt2020 × full、limited の 6 組。4.8)の番号にする(計画の「入らなければ」の道をはじめから採る。J-2292)。
- **Crossfade と Mesh は decode を持てない**(push も、YUV の 2 つ目の plane の binding も足りない)。恒等でない色の surface(と YUV の surface)に crossfade か mesh の効果がかかるときは、窓の層(M4 の G6)に decode して描き、層を sample するときに適応だけを当てる(案。J-2292)。D1 と W1 の要素の規則に入れる。
- `Plane` に decode を載せると 256 B ちょうどで、後で `PlanePush` に 1 つでも足すと入らない。D1 でバイトの見本を試験にし、`PlanePush` を広げる変更が decode の塊とぶつかることを型の照合(M4 の G0)で落とす。
- **`plane.frag` は `Plane` と `Mesh` の 2 つのパイプラインが共有する**(2026-10-16 の見直しで足した。`KR/plan.rs` の `PipelineKind::Mesh` は `mesh.vert` + `plane.frag`)。G0 の照合(`KG/spirv_iface.rs` の `push_blocks_match`)は 2 つの段の push の塊の共通の頭が同じ offset と形であることを求め、`mesh.vert` は `uv_t` の後(160 B から)に `points_b`、`kind`、`t`、`margin`、`cells` を置く。だから `plane.frag` そのものに decode の塊(160 B から)を足すと mesh のパイプラインが G0 で落ち、上の表の `Plane` の列(decode 256、適応 176)と `Mesh` の列(適応 256)は 1 つの `plane.frag` では両立しない。案: decode を読むのは別の fragment shader(`Plane` の色の surface だけが使う)にし、`plane.frag` は今の塊のまま mesh と共有する。mesh で層を sample するときの適応(16 B)も mesh のための fragment shader に 240 B から置く。どちらの形かは D1 で決める(J-2302)。

#### 4.5.6.1 CP-M5b-0 で凍った ABI(2026-10-16。J-2349。ADR-029 決定 24)

上の 96 B の塊の案を採り、計画の 104 B と 248 B の割り当ては廃した。Codex の見直し(D-7)の「読み B の bt1886 に要る `b` と倍率と黒の引き算の置き場がない」を、行列の行の `w` に置いて閉じた(大きさは増えない)。`B` は塊の頭の offset(`texture_color.frag` は 64、`plane_color.frag` は 160)。

| offset | 型 | 中身 |
|---|---|---|
| `B+0` | `vec4` | `xyz`: 元の primaries → BT.709 の行列の 1 行目(Bradford 込み)。`w`: tf の係数 `p0` |
| `B+16` | `vec4` | `xyz`: 2 行目。`w`: `p1` |
| `B+32` | `vec4` | `xyz`: 3 行目。`w`: `p2` |
| `B+48` | `ivec4` | `x`: tf の番号(koke-color の `Tf` と 1 対 1)。`y`: α の形(0 electrical、1 optical、2 straight)。`z`: YUV の表の番号(0 は RGB。1–6 は 8 ビットの (bt601, bt709, bt2020) × (limited, full)、7–12 は同じ順の 10 ビット。CP-M5b-1 で広げた。下の注)。`w`: 適応の旗(下位 2 ビット 0 なし、1 `ClampOnly`、2 `Curve`。ビット 2 は目標が HDR(BT.2020。立っていなければ BT.709)、ビット 3 は色域の写像) |
| `B+64` | `vec4` | `x`: 倍率 `s`。`y`: `Lt`。`z`: 膝 `k`(`0.8·Lt`)。`w`: decode の範囲(ブレンド空間の ±65504 の線形の光 `65504^2.2`。本当の decode の線形の光を適応の前にこの範囲に clamp する。層の恒等の塊は 0 で clamp しない。CP-M5b-3 の J1-4、2026-10-22 に 0 から改めた) |
| `B+80` | `vec4` | chroma の UV のアフィン(横の倍率、縦の倍率、横のずれ、縦のずれ。4.7.5。RGB は 1、1、0、0) |

| tf | 式(読み B) | `s` | `(p0, p1, p2)` |
|---|---|---|---|
| gamma22、v1 の srgb | `rel = s·sign(E)·abs(E)^2.2` | `(L_W − L_B)/(L_ref − L_B)` | 0, 0, 0 |
| compound_power_2_4 | `rel = s·IEC(clamp(E, 0, 1))` | 同上 | 0, 0, 0 |
| ext_linear | `rel = s·E` | 同上 | 0, 0, 0 |
| windows_scrgb | `rel = s·E` | 80/203 | 0, 0, 0 |
| st2084_pq、windows_bt2100 | `rel = s·PQ_EOTF(clamp(E, 0, 1))`(`PQ_EOTF` は 0–1 に正規化) | `10000/(L_ref − L_B)` | 0, 0, 0 |
| bt1886 | `rel = c·max(E + b, 0)^2.4 − d` | 1 | `b`, `c = a/(L_ref − L_B)`, `d = L_B/(L_ref − L_B)` |

- **適応だけの塊 16 B**: `B'+0` `vec2`(`Lt`、`k`)、`B'+8` `uint`(上の適応の旗)、`B'+12` `uint` 0。`crossfade_adapt.frag` は `B'` = 192(計 208 B)、`mesh_adapt.frag` は `B'` = 240(計 256 B)。
- **固定の変種は 4 つ**(どれもブレンド × 目標の形式。tf の組ごとに増やさない): `texture_color.frag`(Quad + decode。計 160 B)、`plane_color.frag`(Plane + decode。計 256 B。`plane.frag` は触らない)、`crossfade_adapt.frag`(Crossfade + 適応。計 208 B)、`mesh_adapt.frag`(`mesh.vert` の Mesh + 適応。計 256 B)。層を sample する適応は、decode の塊を恒等の値(tf はブレンド空間の gamma22、`s` 1、行列は単位、α は electrical、YUV なし)にした `texture_color.frag` か `plane_color.frag` で当てる。
- D1 の L0: 全部の変種のバイトの見本(各欄の offset、型、最後のバイト)と、vertex と fragment の push の塊の照合(G0 の `push_blocks_match`)。bt1886 のほかの tf で `p0`–`p2` が 0 であることも見る。Rust の構造体の `size_of` で判定しない(push はバイト列に組む)。
- 注(2026-10-16、M5b の波 3 の作業者 D1): 上の ABI のとおりに作った(`KR/plan/color.rs` の `DecodePush` と `AdaptPush`、4 つの変種の `Push`)。4.5.6 の J-2302 の 2 つの形は「decode は別の fragment shader」に決めた: `plane_color.frag` は `plane.frag` の block の後に decode の塊を置き、`plane.frag` は網と共有のまま変えない。網の適応は `mesh_adapt.frag`(`mesh.vert` の block の後、240 B から)。`crossfade_adapt.frag` の適応の塊は std430 では 184 B に来るので `layout(offset = 192)` で置いた。YUV の表の番号は `1 + 6·(10 ビット) + 2·係数 + 範囲`(係数は bt601、bt709、bt2020 の順、範囲は limited、full の順。「(bt601, bt709, bt2020) × (limited, full)」を係数が外の順と読んだ)で、10 ビットの行は K6 の `YcbcrModel::decode(Bits10)` の行列の列に R16 の補正 `65535/65472` を掛けたもの(ずれは変えない。上の注の `(raw − o/c)·(k·c)` と同じ)。表と BT.709 / BT.2020 の行列と輝度の行は `decode.glsl` と `tonemap.glsl` の定数で、L0 が GLSL を読んで koke-color の値と f32 で同じことを見る。L0 の試験: `plan::color::tests`(塊と 4 つの変種のバイト、tf ごとの値、旗、YUV の番号と chroma のアフィン、キャプチャの encode)、`tests/shaders.rs` の `color_blocks_sit_where_the_frozen_abi_puts_them`(SPIR-V の member の offset と型)。
- 注(2026-10-17、M5b の波 3 の作業者 D2): キャプチャの encode(`encode.frag` の block `Encode`。この表の外の block)は、選びの語(byte 4)が 2 のとき、上の「適応だけの塊 16 B」を byte 16(PQ の行列の 1 行目の場所)から読む(`rows[0].xy` が `Lt` と膝、旗は `floatBitsToUint(rows[0].z)`)。block の member の offset と型は変えない(`tests/shaders.rs` の `the_encode_block_keeps_its_layout`)。キャプチャの値は旗 10(曲線と色域の写像、BT.709)、`Lt` 1、膝 0.8(D1 の `AdaptPush::tone_mapped_capture`)。
- 注(2026-10-16、CP-M5b-1。J-2532): `z` の値の範囲を 1–6 から 1–12 に広げた(offset、型、大きさ、固定の変種は変えない)。shader は UNORM の plane の view を sample するので、NV12(8 ビット)と P010(10 ビット)の区別は番号に入れるほかない。深さのない 1 行は 1 つの深さの定数しか持てず、P010 を 8 ビットの定数で解くと T9 の 48 色の全部が ±2 を越え、最大 6.44 コード(limited)、2.8 コード(full)ずれる(`target/m5b/cp1/cp1_values.py check --table6` が exit 1。赤 `target/m5b/cp1/red/YUV-table-depth/`)。10 ビットの行(7–12)は H.273 の 10 ビットの定数(limited の 64、876、512、896)に P010 の R16 の補正 `c = 65535/65472` を畳む: `(raw − o/c)·(k·c)`、`raw` は R16 の標本 `64v/65535`、間に clamp なし(4.7.6 の注)。12 行は H.273 と 1e-6 コード以内で合う(`check` が exit 0)。D1 のバイトの見本と D3 の表の L0 が K6 の `YcbcrModel::decode(CodeDepth)` と行ごとに照らす。

## 4.6 出力への適応、トーンマップの曲線、色域の写像(作業者 B0B)

> 2026-10-16 の注(M5b の波 2 の作業者 K45。K5): 4.6.1–4.6.4 の表は koke-color の `ToneCurve`、`TargetGamut::map_into`、`OutputAdapt` で全部合う(`crates/koke-color/tests/goldens.rs` の `k4_k5` が `goldens.py` の節「M5b K5」の 50 桁の値と 1e-12–1e-8 で固める。4.6.2 の BT.2390 の EETF は試験の中の写し)。K5 で足したのは 4.6.5(ColorChecker の 24 色を曲線と色域の写像の全体に通した表)、4.6.6(FP16 の漏れの実の数)、4.6.7(ADR-004 の G-B3 の見直し)。色相の閾値(J-2295 の案)は次のとおり測って凍った(CP-M5b-2 で見直す): **目標 1000 の HDR は 4000 cd/m² までの色で ≤ 2°**(4.6.3 の曲線だけの表。4.6.5 の全体では ≤ 0.4°)、**SDR の目標は曲線だけで ≤ 6°**、**全体(曲線 + 色域の写像)で ≤ 14°**。SDR の全体の大きな値は曲線でなく色域の写像から来る(下の 4.6.5 の読み)。窓の headroom が limit を「越える」は千分の 1 の余裕で比べる(読み B の黒で、出力のピークちょうどに mastering した内容が 2e-5 だけ上に出るため。4.6.2 の読み (3) の恒等を保つ。J-2580)。

### 4.6.1 閉じた式の手の値と性質(T5)

`T(m) = m (m ≤ k)`、`k + h·(m − k)/(h + m − k) (m > k)`、`k = 0.8·Lt`、`h = Lt − k`(m5b-plan 4.6)。`m` は窓ごとの比の値(BT.2020 の線形の maxRGB、1.0 = 基準の白)。右の列は基準の白 203 cd/m² で光に戻した値。

| Lt(出力) | k | m | T(m) | cd/m²(基準 203 で) |
| --- | --- | --- | --- | --- |
| 1.0(SDR とキャプチャ) | 0.8 | 0.5 | 0.5 | 101.5 |
| 1.0(SDR とキャプチャ) | 0.8 | 0.8 | 0.8 | 162.4 |
| 1.0(SDR とキャプチャ) | 0.8 | 1 | 0.9 | 182.7 |
| 1.0(SDR とキャプチャ) | 0.8 | 2 | 0.9714286 | 197.2 |
| 1.0(SDR とキャプチャ) | 0.8 | 4.92611 | 0.9907538 | 201.123 |
| 1.0(SDR とキャプチャ) | 0.8 | 19.7044 | 0.9979062 | 202.575 |
| 1.0(SDR とキャプチャ) | 0.8 | 49.2611 | 0.999178 | 202.833 |
| 1.0(SDR とキャプチャ) | 0.8 | 65504 | 0.9999994 | 203 |
| 1000/203 | 3.94089 | 0.5 | 0.5 | 101.5 |
| 1000/203 | 3.94089 | 3.94089 | 3.940887 | 800 |
| 1000/203 | 3.94089 | 4.92611 | 4.433498 | 900 |
| 1000/203 | 3.94089 | 9.85222 | 4.785362 | 971.429 |
| 1000/203 | 3.94089 | 19.7044 | 4.868154 | 988.235 |
| 1000/203 | 3.94089 | 49.2611 | 4.905146 | 995.745 |
| 1000/203 | 3.94089 | 65504 | 4.926094 | 999.997 |
| 600/203 | 2.36453 | 0.5 | 0.5 | 101.5 |
| 600/203 | 2.36453 | 2.36453 | 2.364532 | 480 |
| 600/203 | 2.36453 | 2.95567 | 2.660099 | 540 |
| 600/203 | 2.36453 | 5.91133 | 2.871217 | 582.857 |
| 600/203 | 2.36453 | 4.92611 | 2.844828 | 577.5 |
| 600/203 | 2.36453 | 19.7044 | 2.936177 | 596.044 |
| 600/203 | 2.36453 | 49.2611 | 2.948307 | 598.506 |
| 600/203 | 2.36453 | 65504 | 2.95566 | 599.999 |
| 400/203 | 1.57635 | 0.5 | 0.5 | 101.5 |
| 400/203 | 1.57635 | 1.57635 | 1.576355 | 320 |
| 400/203 | 1.57635 | 1.97044 | 1.773399 | 360 |
| 400/203 | 1.57635 | 3.94089 | 1.914145 | 388.571 |
| 400/203 | 1.57635 | 4.92611 | 1.92896 | 391.579 |
| 400/203 | 1.57635 | 19.7044 | 1.962058 | 398.298 |
| 400/203 | 1.57635 | 49.2611 | 1.967213 | 399.344 |
| 400/203 | 1.57635 | 65504 | 1.970441 | 400 |

- 計画の手の値(`Lt` = 1 で T(0.8) = 0.8、T(1.0) = 0.9、T(2.0) = 0.9714、T(4.926) = 0.9908。`Lt` = 1000/203 で 800 → 800、1000 → 900、4000 → 988.2、10000 → 995.7)は全部合う(`check_plan.py`)。
- キャプチャの SDR の白(m5b-plan 0 章): T(1) = 0.9 → ブレンド値 0.9532375 → 8 ビット 243.076 → **243**(計画の「243 に下がる」と合う)。
- 性質(L0 の proptest の手がかり): `T'(k+)` = 1(幅 1e-20 の数値の微分。C1)、[0, 40·Lt] で単調、FP16 の上限 65504 でも `Lt` 未満(`Lt` − T(65504) は `Lt` = 1 で 6.1e-7、`Lt` = 4.926 で 1.5e-5)。f32 の GPU では 65504 で `Lt` との差が f32 の丸め(`Lt` = 1 で 6e-8 の桁)に近いので、L0 の性質「有限の `m` で `T(m) < Lt`」は f64 の参照にだけ求め、GPU には「`T(m) ≤ Lt`」を求める(案。J-2293)。

### 4.6.2 BT.2390 の EETF との比べ(輝度。T6)

BT.2390 の EETF(PQ の領域の Hermite。覚えている式。モジュールの注)を、黒 0(`L_B` = 0、目標の min 0)で、内容の上限(source)ごとに当てた。閉じた式は source に依らない(メタデータは曲線を使うかだけを決める。m5b-plan 4.6)。セルは「閉じた式 / BT.2390」の出力の cd/m²。基準の白 203。

| 入力 cd/m² | 出力 1000: 閉 / 2390(src 10000) | 出力 1000: 閉 / 2390(src 4000) | 出力 1000: 閉 / 2390(src 1000) | 出力 600: 閉 / 2390(src 10000) | 出力 400: 閉 / 2390(src 10000) | 出力 203: 閉 / 2390(src 10000) | 出力 203: 閉 / 2390(src 1000) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 100 | 100 / 100 | 100 / 100 | 100 / 100 | 100 / 100 | 100 / 98.41 | 100 / 75.68 | 100 / 99.36 |
| 203 | 203 / 203 | 203 / 203 | 203 / 203 | 203 / 197.6 | 203 / 169.8 | 182.7 / 111 | 182.7 / 159 |
| 300 | 300 / 300 | 300 / 300 | 300 / 300 | 300 / 266.9 | 300 / 214 | 193.7 / 130.6 | 193.7 / 182.5 |
| 400 | 400 / 394 | 400 / 400 | 400 / 400 | 400 / 320.6 | 360 / 246.6 | 197.1 / 144.3 | 197.1 / 193.6 |
| 500 | 500 / 472.4 | 500 / 500 | 500 / 500 | 497.1 / 362.2 | 375.4 / 270.9 | 198.6 / 154.3 | 198.6 / 198.9 |
| 600 | 600 / 537.8 | 600 / 590.7 | 600 / 600 | 540 / 395.3 | 382.2 / 289.8 | 199.6 / 161.8 | 199.6 / 201.3 |
| 800 | 800 / 639.3 | 800 / 725.2 | 800 / 800 | 567.3 / 444.1 | 388.6 / 317.1 | 200.6 / 172.3 | 200.6 / 202.9 |
| 1000 | 900 / 713.3 | 900 / 814.6 | 900 / 1000 | 577.5 / 478 | 391.6 / 335.7 | 201.1 / 179.4 | 201.1 / 203 |
| 2000 | 971.4 / 892.7 | 971.4 / 974.9 | 971.4 / (src 外) | 591.2 / 555.9 | 396.4 / 377.1 | 202.1 / 194.8 | 202.1 / (src 外) |
| 4000 | 988.2 / 979.8 | 988.2 / 1000 | 988.2 / (src 外) | 596 / 591.8 | 398.3 / 395.8 | 202.6 / 201.5 | 202.6 / (src 外) |
| 10000 | 995.7 / 1000 | 995.7 / (src 外) | 995.7 / (src 外) | 598.5 / 600 | 399.3 / 400 | 202.8 / 203 | 202.8 / (src 外) |

- BT.2390 の膝(`KS` を光に戻した値)は、目標 1000 で source 10000 なら 317 cd/m²、source 4000 なら 499 cd/m²。目標 203(SDR とキャプチャ)で source 10000 なら 23 cd/m²。閉じた式の膝はいつも 0.8·`Lt`(目標 1000 で 800、203 で 162.4)。
- 読み: (1) 閉じた式は基準の白と SDR の内容を目標に依らずそのまま残す(目標 1000 で 800 cd/m² まで恒等)。BT.2390 は source 10000 の記述(PQ の既定)だと目標 1000 で 317 cd/m² から下げ始め、SDR の目標では基準の白 203 を 111 に下げる(SDR の UI が暗くなる)。(2) ハイライトは 2 つとも上限の近くに寄る。差は 4000 cd/m² 以上で目標の 1 % 以内、2000 で 8 %(目標 1000、source 10000)。(3) 内容が目標に収まる(source 1000、目標 1000)とき、BT.2390 は恒等で、閉じた式は 800–1000 を丸める。m5b-plan 4.6 の「`H_w ≤ Lt` なら曲線を使わず clamp だけ」がこの場合を恒等にする(閉じた式の欠点を規則が覆う)。
- 結論: 計画の閉じた式(12 の 21)を変える理由は見つからなかった(J-2294)。質の判断は計画どおり K5 の色の表と S10 の目。BT.2390 の式は K5 で規格の本文と照らす。

### 4.6.3 色の比べ(ΔE_ITP と色相。T7)

色は BT.2020 の線形の cd/m²。2 つの曲線とも maxRGB(BT.2020)で比を保って当てた(`s = T(m)/m` を全部のチャネルに)。ΔE(元, 曲線)は意図した変化(誤差ではない。PR-23)、ΔE(閉, 2390)は 2 つの曲線の差。色相は ICtCp の `atan2(Cp, Ct)`(度)、Δ色相は元との差。灰は色相がない。「暖色(作った値)」は ColorChecker の値ではない(ColorChecker の HDR の値と 24 色の表は K5 で、出どころの値を手に入れてから)。

目標 peak 1000(`Lt` = 4.926)、BT.2390 の source 10000:

| 色 | ΔE(元, 閉) | ΔE(元, 2390) | ΔE(閉, 2390) | 色相 元 | Δ色相 閉 | Δ色相 2390 |
| --- | --- | --- | --- | --- | --- | --- |
| 灰 203 | 0 | 0 | 0 | — | — | — |
| 灰 1000 | 8.266 | 26.47 | 18.21 | — | — | — |
| 灰 4000 | 109.5 | 110.1 | 0.6728 | — | — | — |
| 灰 10000 | 179 | 178.7 | 0.3347 | — | — | — |
| BT.2020 赤 max 4000 | 109.1 | 109.8 | 0.6637 | 112.31 | -1.9 | -1.92 |
| BT.2020 緑 max 4000 | 109.7 | 110.4 | 0.671 | -165.9 | 0.52 | 0.524 |
| BT.2020 青 max 4000 | 104.9 | 105.5 | 0.6227 | -45.642 | 1.69 | 1.7 |
| BT.2020 黄 max 4000 | 109.6 | 110.3 | 0.6739 | 171.85 | -0.141 | -0.142 |
| BT.2020 シアン max 4000 | 109.6 | 110.3 | 0.6701 | -100.76 | 0.0762 | 0.0768 |
| BT.2020 マゼンタ max 4000 | 109.1 | 109.8 | 0.6614 | 36.857 | -0.231 | -0.232 |
| BT.709 赤 1000(BT.2020 で) | 0 | 9.506 | 9.506 | 114.48 | 0 | -0.142 |
| BT.709 緑 1000 | 3.898 | 22.84 | 18.94 | -170.41 | 0.011 | 0.0655 |
| BT.709 青 1000 | 2.55 | 20.11 | 17.56 | -32.432 | 0.0311 | 0.25 |
| 暖色(作った値)2000 | 36.42 | 47.27 | 10.84 | 137.22 | -0.087 | -0.114 |
| BT.2020 赤 max 10000 | 180.1 | 179.8 | 0.3302 | 113.43 | -3.01 | -3.01 |
| BT.2020 緑 max 800 | 0 | 17.46 | 17.46 | -165.29 | 0 | 0.0938 |

目標 peak 203(`Lt` = 1。SDR の出力とキャプチャ)、BT.2390 の source 10000:

| 色 | ΔE(元, 閉) | ΔE(元, 2390) | ΔE(閉, 2390) | 色相 元 | Δ色相 閉 | Δ色相 2390 |
| --- | --- | --- | --- | --- | --- | --- |
| 灰 203 | 7.909 | 44.73 | 36.82 | — | — | — |
| 灰 1000 | 123.9 | 132.5 | 8.574 | — | — | — |
| 灰 4000 | 231.9 | 232.3 | 0.4033 | — | — | — |
| 灰 10000 | 302 | 301.9 | 0.06189 | — | — | — |
| BT.2020 赤 max 4000 | 228.4 | 228.8 | 0.3957 | 112.31 | -4.33 | -4.34 |
| BT.2020 緑 max 4000 | 231.1 | 231.5 | 0.3995 | -165.9 | 1.22 | 1.22 |
| BT.2020 青 max 4000 | 213.5 | 213.9 | 0.3468 | -45.642 | 3.9 | 3.91 |
| BT.2020 黄 max 4000 | 232.3 | 232.7 | 0.4057 | 171.85 | -0.336 | -0.336 |
| BT.2020 シアン max 4000 | 230.8 | 231.2 | 0.3973 | -100.76 | 0.18 | 0.18 |
| BT.2020 マゼンタ max 4000 | 227.5 | 227.9 | 0.3859 | 36.857 | -0.544 | -0.545 |
| BT.709 赤 1000(BT.2020 で) | 85.28 | 99.68 | 14.42 | 114.48 | -1.36 | -1.62 |
| BT.709 緑 1000 | 116.6 | 126 | 9.461 | -170.41 | 0.365 | 0.399 |
| BT.709 青 1000 | 102.9 | 111.3 | 8.46 | -32.432 | 1.4 | 1.54 |
| 暖色(作った値)2000 | 155.8 | 160.4 | 4.539 | 137.22 | -0.415 | -0.429 |
| BT.2020 赤 max 10000 | 299 | 298.9 | 0.06071 | 113.43 | -5.44 | -5.44 |
| BT.2020 緑 max 800 | 105.8 | 117.1 | 11.26 | -165.29 | 0.616 | 0.689 |

- **色相の閾値(m5b-plan 4.6 の「意図した変化の閾値 ≤ 3°」)は、BT.2020 の飽和した赤のハイライトで越える**: 目標 1000 で 10000 cd/m² の赤が −3.01°、目標 203 で 4000 の赤が −4.33°、10000 の赤が −5.44°(青も 3.9°)。2 つの曲線で同じ値なので、原因は曲線の形でなく「比を保つ縮め」と ICtCp の色相が明るさで変わること(LMS ごとの PQ の非線形)。比を保つ縮めは CIE の色度(xy)を正確に保つ(線形の RGB の倍は XYZ の倍)。
- 案(J-2295): 比を保つことの試験は色度(xy)で行い(f64 の丸めの範囲で同じ)、ICtCp の色相の閾値は目標ごとにこの表から決める(目標 1000 で 4000 cd/m² までの色は 2°、目標 203 は 6°。推論)。決めるのは K5 と CP-M5b-2(この表を K5 の色の表の始めにする)。
- 2 つの曲線の差(ΔE(閉, 2390))は、目標 1000 でハイライト(4000 以上)が 1 未満、中間(800–2000)が 9–19(BT.2390 が早く下げる分)。目標 203 では基準の白の灰で 36.8(BT.2390 が 203 を 111 に下げる分)。

### 4.6.4 色域の写像の手の値(T8。m5b-plan 3 の 20)

目標の primaries の線形の値で、目標の輝度の行の `Y` を保ち、(Y, Y, Y) へ向けて全部のチャネルが [0, 上限] に入る最小の量だけ動かす(`out = Y + t·(c − Y)`、`t` は負のチャネルの `Y/(Y − c)` と上限を越えるチャネルの `(上限 − Y)/(c − Y)` の最小)。`Y < 0` は黒。域の中は `t` = 1(恒等)。

> 2026-10-16 の CP-M5b-0 の注(J-2359。ADR-029 決定 11。Codex の見直しの D-10): 写像を**全部の入力で**定める。`sanitize` の後、`Y ≤ 0` は黒、`Y ≥ 上限` は白 (上限, 上限, 上限)(`Y` を保つ解がない)、その間だけ上の最小の動き。上限は `Lt`。置き場は出力の encode でなく**窓の適応の段**(曲線か clamp の後)に移した。出力の encode の計画(`Plan::Sdr` の M1a の clamp、`Plan::Pq`)はバイトまで変えず、`koke-color/tests/encode.rs` の `sdr_plan_is_m1a_encode`(負と 1 越えの組のチャネルごとの clamp)はそのまま通る。キャプチャの `SdrToneMapped` は新しい計画で、この写像を BT.709 へ当てる。下の表に `Y ≥ 上限` の 2 行を足した。

| 入力 | 目標 | 上限 | 目標の線形 RGB(写す前) | Y | t | 写した後 |
| --- | --- | --- | --- | --- | --- | --- |
| BT.2020 (1, 0, 0) | BT.709 | 1 | (1.6605, -0.12455, -0.018151) | 0.2627 | 0.52748 | (1, 0.058435, 0.11456) |
| BT.2020 (0, 1, 0) | BT.709 | 1 | (-0.58764, 1.1329, -0.10058) | 0.678 | 0.5357 | (0, 0.92169, 0.26092) |
| BT.2020 (0, 0, 1) | BT.709 | 1 | (-0.07285, -0.0083494, 1.1187) | 0.059302 | 0.44874 | (0, 0.028944, 0.53471) |
| BT.2020 (0.5, 0, 0) | BT.709 | 1 | (0.83025, -0.062275, -0.0090754) | 0.13135 | 0.67837 | (0.60546, 0, 0.036089) |
| BT.709 (0.5, 0.4, 0.3)(域の中) | BT.709 | 1 | (0.5, 0.4, 0.3) | 0.41404 | 1 | (0.5, 0.4, 0.3) |
| scRGB (−0.6, 1.3, −0.2) | BT.2020(HDR、Lt 4.926) | 4.926 | (0.042963, 1.1517, -0.074537) | 0.7877 | 0.91355 | (0.10734, 1.1202, 0) |
| scRGB (−0.6, 1.3, −0.2) | BT.709 | 1 | (-0.6, 1.3, -0.2) | 0.7877 | 0.41441 | (0.21262, 1, 0.37839) |
| scRGB (−0.1, −0.1, −0.1)(Y < 0) | BT.709 | 1 | (-0.1, -0.1, -0.1) | -0.1 | 0 | (0, 0, 0) |
| BT.709 (2, 2, 0.5)(Y ≥ 上限。CP-M5b-0) | BT.709 | 1 | (2, 2, 0.5) | 1.89171 | —(白) | (1, 1, 1) |
| BT.709 (3, 0.9, 0.9)(Y ≥ 上限。CP-M5b-0) | BT.709 | 1 | (3, 0.9, 0.9) | 1.34654 | —(白) | (1, 1, 1) |

- 輝度の行: BT.709 `Y` = [0.212639, 0.7151687, 0.07219232]、BT.2020 `Y` = [0.2627002, 0.6779981, 0.05930172]。
- BT.2020 の赤(1, 0, 0)は SDR(BT.709、上限 1)で、負の緑(`t` = 0.678)より上限を越える赤(`t` = 0.527)が先に効く。上限を入れない(負だけを見る)と赤が 1.21 のまま encode の clamp に任され、色相が変わる。計画の「全部のチャネルが [0, 目標の上限] に入る」のとおり、上限も `t` に入れる(J-2296)。
- 適応の後の `Y` は上限を越えない(BT.2020 の maxRGB < `Lt` で、負でないチャネルの重みつきの平均)が、BT.2020 → BT.709 の写しで赤のチャネルは `Lt` を越えうる(1.66 倍)。だから SDR の出力では上限の側の写しが実際に効く。

### 4.6.5 ColorChecker の 24 色を適応の全体に通した表(K5、作業者 K45)

ColorChecker Classic の 24 色の sRGB の 8 ビットのコード(広く引かれる値を覚えたもの。X-Rite の資料と照らしていない。ネットなし。規格の値でなく自然な色の回帰の見張りとして使う。`goldens.py` の `COLORCHECKER`)を compound_power_2_4 で decode し、線形の 1.0 を 1000 と 4000 cd/m² に露出した HDR の内容(基準の白 203 のブレンド空間)として、`OutputAdapt`(曲線。目標 1000 は BT.2020、SDR は BT.709 の色域の写像まで)に通した。セルは「ΔE_ITP(元, 出力) / ICtCp の色相のずれ(度)」。19–24 は中立で色相がない。試験は `goldens.rs` の `colorchecker_through_the_adaptation_golden`。

| # | パッチ | 1000 → 目標 1000 | 1000 → SDR | 4000 → 目標 1000 | 4000 → SDR |
|---|---|---|---|---|---|
| 1 | dark skin | 0 / 0 | 0 / 0 | 0 / 0 | 80.8 / -4.35 |
| 2 | light skin | 0 / 0 | 64.4 / -3.29 | 48.5 / -0.109 | 170 / -3.88 |
| 3 | blue sky | 0 / 0 | 37.1 / 0.194 | 24.2 / 0.053 | 141 / 0.882 |
| 4 | foliage | 0 / 0 | 0 / 0 | 0 / 0 | 81.8 / 0.363 |
| 5 | blue flower | 0 / 0 | 55.8 / 0.115 | 42.9 / 0.0234 | 162 / 0.243 |
| 6 | bluish green | 0 / 0 | 67.8 / -0.0496 | 53.9 / -0.00388 | 175 / -0.082 |
| 7 | orange | 0 / 0 | 91.9 / -12.5 | 55.3 / -0.388 | 187 / -13.8 |
| 8 | purplish blue | 0 / 0 | 42.7 / 0.542 | 30.4 / 0.0909 | 146 / 1.12 |
| 9 | moderate red | 0 / 0 | 65.9 / -1.97 | 34.9 / -0.0521 | 162 / -2.26 |
| 10 | purple | 0 / 0 | 0 / 0 | 0 / 0 | 77.6 / -0.381 |
| 11 | yellow green | 0 / 0 | 69.4 / 0.175 | 54.6 / 0.0204 | 177 / 0.429 |
| 12 | orange yellow | 0 / 0 | 101 / -8.81 | 69.1 / -0.302 | 200 / -9.7 |
| 13 | blue | 0 / 0 | 26.3 / 0.496 | 14.2 / 0.0618 | 126 / 1.36 |
| 14 | green | 0 / 0 | 27.8 / 0.42 | 14.5 / 0.0246 | 132 / 1.82 |
| 15 | red | 0 / 0 | 70 / -5.14 | 15.7 / -0.0677 | 152 / -6.01 |
| 16 | yellow | 0 / 0 | 113 / -5.1 | 81.2 / -0.191 | 213 / -5.69 |
| 17 | magenta | 0 / 0 | 58.6 / -0.722 | 31.4 / -0.0176 | 156 / -0.847 |
| 18 | cyan | 0 / 0 | 41.1 / 0.37 | 28.2 / 0.0981 | 146 / 1.39 |
| 19 | white 9.5 | 2.78 / — | 115 / — | 101 / — | 223 / — |
| 20 | neutral 8 | 0 / — | 81.6 / — | 67.6 / — | 189 / — |
| 21 | neutral 6.5 | 0 / — | 44.5 / — | 30.8 / — | 150 / — |
| 22 | neutral 5 | 0 / — | 5.69 / — | 0 / — | 105 / — |
| 23 | neutral 3.5 | 0 / — | 0 / — | 0 / — | 46.9 / — |
| 24 | black 2 | 0 / — | 0 / — | 0 / — | 0 / — |

- 読み: (1) 目標 1000 では、膝(800 cd/m²)より下の色は 0 で、4000 の露出でも色相のずれは ≤ 0.39°(橙)。(2) **SDR の目標では明るい橙と黄が大きく回る**(橙 −12.5° / −13.8°、橙黄 −8.8° / −9.7°、赤 −5.1° / −6.0°、黄 −5.1° / −5.7°)。曲線だけなら橙は −0.59°(試験の外の計算)で、原因は色域の写像: maxRGB を BT.2020 で取って `T` を当てた後、BT.709 では赤のチャネルが 1 を越え(橙は 1.34)、写像が (Y, Y, Y) へ寄せる。写像は xy の白のまわりの色相を保つ(`the_adaptation_lands_in_the_target_and_keeps_the_hue`)が、ICtCp の色相はその線の上で回る。計画の式(3 の 20、ADR-029 決定 10、11)のままで、変えるかは CP-M5b-2 と S10 の s10-mpv の目で(案: SDR の目標では maxRGB を BT.709 で取る、または写像を知覚の空間で行う。J-2581)。

### 4.6.6 FP16 の漏れの実の数(K5、計画 3 の 21、ADR-004 の G-B2)

クライアントの値: BT.2020 の原色を st2084_pq の 10 ビットの全範囲のコードに置いた surface(既定の輝度 0.005 / 10000.005 / 203)を K4 の `SurfaceDecode` でブレンド空間(BT.709 の符号つき gamma 2.2)に decode し、FP16 に丸めて(IEEE の binary16、偶数への丸め)、HDR10 の出力(SDR の白 203)の今の encode で出した光のうち、BT.2020 で 0 のチャネルに出た最大(cd/m²)とその 10 ビットの PQ のコード。FP16 に丸めなければ 0(1e-47 以下)。試験は `goldens.rs` の `fp16_leak_golden`(値は `goldens.py` の struct の 'e')。

| 原色 | 光(cd/m²) | コード | 漏れ(cd/m²) | 漏れのコード |
| --- | --- | --- | --- | --- |
| 赤 | 100 / 203 / 1000 / 4000 / 10000 | 520 / 594 / 769 / 923 / 1023 | 0 / 0 / 0.0107 / 0.0090 / 0 | 0 / 0 / 23 / 21 / 0 |
| 緑 | 同上 | 同上 | 0.0147 / 0.0731 / 0.0788 / 0 / 0.292 | 27 / 56 / 58 / 0 / 98 |
| 青 | 同上 | 同上 | 0.0028 / 0 / 0.0094 / 0.124 / 0.308 | 11 / 0 / 21 / 70 / 100 |

- 読み: 漏れは最大 0.31 cd/m²(青と緑の 10000 cd/m²)で、ADR-004 の M1b の記録(最大で約 1 cd/m²、6309 cd/m² の緑。64 の水準の掃引)より小さい(実のコードの水準は丸めの当たり外れで 0 にもなる)。PQ は黒の近くの傾きが急なので、コードでは最大 100 になる(M1b の記録は最大 155.9)。ブレンド空間は変えない(3 の 21)。ADR-004 の追記「M5b の K5」。
- 注(2026-10-22、CP-M5b-3 の J1-1 の直し。J-3019): 上の表は原色だけ。混ざった色では正しい漏れが 4.6 cd/m² に届く(J1 の模型の最大は緑 9281 cd/m² の画素の赤。理論の上限は約 8)。GPU の L3 の許容はチャネルごとの上限 `steps·2.2·2^-10·Σ_j |M709→2020[c][j]|·|lin709_j|` + 1 コード(`steps` は FP16 に保存する回数。1 段は RTE か RTZ の丸めの 1 ulp。koke-render の `reference::compare_pq`)。測った漏れは上限の 0.61 まで、許容に頼るチャネルは最大 9.9 %。

### 4.6.7 G-B3 の見直し(K5、計画 12 の 4 の (a)、ADR-004 の G-B3)

ADR-004 の G-B3 の列(中立の半透明 黒、灰 50 %、白 を α 0.25、0.5、0.75 で BT.2020 の飽和した赤と緑の 1000 と 4000 cd/m² に重ねる。12 の列)を、ブレンド空間で合成した後に窓の適応(曲線。決定 10 のとおり合成の後に 1 回)を当てて見直した。色相のずれは α = 0(下の色に同じ適応を当てたもの)から。試験は `tests/adapt.rs` の `g_b3_with_the_adaptation`(回帰の見張り。記録より悪くならない)。

| 道 | 単調でない列(12 のうち) | 最大の \|Δh\| | 例: 白を赤 1000 に |
| --- | --- | --- | --- |
| M1b の HDR10 の出力(適応なし。ADR-004 の記録を再現) | 8 | 26.66° | 0、+1.39、−6.31、−26.66° |
| HDR の出力 1000 cd/m²(曲線) | 7 | 26.50° | 0、+1.54、−6.15、−26.50° |
| SDR の出力(曲線と BT.709 の色域の写像) | 4 | 12.56° | 0、+5.31、+3.59、−6.74° |

- 読み: 合成の後の適応は G-B3 の弱点(符号つき gamma 2.2 の BT.709 で負のチャネルを正の半透明と混ぜる)を直さない。HDR 1000 の出力では 4000 cd/m² の黒の列と白を緑 4000 に重ねる列が単調になり 1 つ減るだけ。SDR では曲線が色を [0, 1] に寄せるので単調でない列は 4 に減るが、灰と白を緑に重ねる列が色域の写像で −8.5° から −12.6° 回る(4.6.5 と同じ原因)。linear のブレンドの設定は M6 の後に回す(12 の 4 の (a)。ADR-004 の追記「M5b の K5」)。

## 4.7 YUV の modifier、形式、plane の模型(案、作業者 B0B)

読むだけで作った案。A770 の実の値(Vulkan の modifier の props、memory plane の数、機能)は Y0a が測って埋める(4.7.7)。出どころ: kokeWM のコード(b30f920)、libdrm の `drm_fourcc.h`(システムの `/usr/include/libdrm/`)、i915 の源(手元の 6.17.9。表示の側の事実だけ)、CR の XML、wlroots の `render/vulkan/`(MIT。事実の参考だけ)。

### 4.7.1 形式の表

| DRM | Vulkan(多面) | 色の plane | plane 0(Y) | plane 1(CbCr) | plane の view の形式(shader の道) | 1 texel のバイト(plane 0 / 1) | 出どころ |
|---|---|---|---|---|---|---|---|
| NV12(`NV12`) | `G8_B8R8_2PLANE_420_UNORM` | 2(Y、交互の CbCr) | `W × H` | `ceil(W/2) × ceil(H/2)` | `R8_UNORM` / `R8G8_UNORM`(`.r` = Cb、`.g` = Cr) | 1 / 2 | `drm_fourcc.h` の NV12「2x2 subsampled Cr:Cb plane」(リトルエンディアンの 16 ビットで下位が Cb、メモリで Cb が先)。Vulkan の `B8R8` の plane は B = Cb が先。wlroots `pixel_format.c` の対応と同じ |
| P010(`P010`) | `G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16` | 2 | `W × H` | `ceil(W/2) × ceil(H/2)` | **`R16_UNORM` / `R16G16_UNORM`**(`MUTABLE_FORMAT` で。4.7.6 の補正。CP-M5b-1 で決めた。J-2531)。`R10X6_UNORM_PACK16` / `R10X6G10X6_UNORM_2PACK16`(Vulkan の plane の互換の形式)は使わない(ANV が R16 と同じ値を返す。4.7.7) | 2 / 4 | `drm_fourcc.h` の P010「10 bits per channel」(16 ビットの上位 10 ビット)。wlroots は同じ Vulkan の形式(「3PACK16 はチャネルの順が逆」の注) |

- 今(b30f920): `KG/format.rs` の `FORMATS` は RGB の 8 つだけで、`vk_format(NV12) == None` を試験が確かめる(`KG/format.rs:276`)。`KR/reference/image.rs:292` の `Layout::of(NV12)` は panic、`KR/scene.rs:182` の `EncodeFormat::of(NV12)` は `None`。D3 で `FORMATS` に YUV の項を足すとき、`pixel_bytes`(1 つの値)は plane ごとの値に広げる(コピーの大きさに使う。`format.rs` の `pixel_bytes_match_the_vulkan_format`)。
- 範囲の外: NV16、YUV420(3 面)、P012、P016、Q410 など wlroots が持つ他の YUV。M5b は NV12 と P010 だけ(m5b-plan 付録 A)。
- 2026-10-16 の CP-M5b-0 の注(J-2352。Codex の見直しの D-1): 上の表の `ceil(W/2) × ceil(H/2)` は奇数の寸法の模型で、多面の画像としては作れない。Vulkan の `VUID-VkImageCreateInfo-format-04712`、`-04713`(手元の `validusage.json` で確かめた)は `_420` の形式の幅と高さを 2 の倍数に限る。M5b の多面の画像の import は偶数の寸法だけで、chroma の plane は `W/2 × H/2`。奇数の寸法のバッファは Vulkan を呼ぶ前に `SubsampledExtent { width, height }` で断る(4.7.3)。奇数の表示の領域は偶数のバッファの viewporter の crop。
- 2026-11-19 の注(M7 の普段使いの直し 3。judgment-log 120 の J-8168): 奇数の寸法のバッファは断らず、偶数に切り上げた画像(chroma の plane は `ceil(W/2) × ceil(H/2)` と同じ)で import し、宣言の寸法の crop を描く。各 plane の pitch と BO がその画像を収めない時だけ `SubsampledExtent`(4.7.3。使えないもので、クライアントは切らない)。

### 4.7.2 modifier の表(A770、DG2)

「memory plane」は modifier の plane(dmabuf の plane の数として client が送る数)。DG2 の CCS は BO の外の専用の領域にあり(flat CCS)、補助の plane を持たない。

| modifier(値) | NV12 / P010 の memory plane(推論の出どころ) | kokeWM の方針(`KC/vk_smithay/formats.rs`) | 表示の面(i915 6.17.9) | Y0a で測るもの |
|---|---|---|---|---|
| LINEAR(0) | 2(Y、CbCr) | 段 `Linear` から | 全部の世代 | props、機能、`DISJOINT` |
| I915_X_TILED(`0x0100000000000001`) | 2 | 段 `Tiled` から、sample だけ | 全部の世代 | 同上(ANV が YUV で出すか) |
| I915_Y_TILED(`…0002`) | — | 方針にない(`allows` が偽) | DG2 は Tile 4 だけ(`HAS_4TILE`、`skl_universal_plane.c:2780`) | ANV が出さないことの確かめ(推論: Gfx12.5 は Tile Y を使わない) |
| I915_4_TILED(`…0009`) | 2 | 段 `Tiled` から | DG2 から | props、機能 |
| 4_TILED_DG2_RC_CCS(`…000a`) | 不明(libdrm は「main surface が plane 0」と RGB の形だけを書く) | 段 `Ccs` から | DG2(表示の形式の上書きなし) | ANV が YUV で出すか、出すなら plane の数 |
| 4_TILED_DG2_MC_CCS(`…000b`) | 2(libdrm: 「NV12 の Y と UV が plane 0 と 1、CCS は BO の外」) | **いつも外す**(`formats.rs:15`。広告しない) | DG2 | 数と機能を記録だけ(Y0b で VA-API が何に落ちるかを見る) |
| 4_TILED_DG2_RC_CCS_CC(`…000c`) | 該当なし(表示の側は 8888 の RGB だけ: `intel_fb.c` の `gen12_flat_ccs_cc_formats`) | 段 `CcsCc` から | DG2、RGB だけ | ANV が YUV で出さないことの確かめ |

- 今の GPU の試験の事実(A770 で通っている): ARGB8888 で LINEAR、4_TILED、RC_CCS は memory plane 1、RC_CCS_CC は 2(`crates/koke-gpu/tests/gpu_tests.rs:35-40` の `DG2_MODIFIERS`)。YUV の数はない。
- 2026-10-16 の Y0a の注(作業者 Y0AB): A770(Mesa 26.2.4)の ANV が NV12 と P010 に出す modifier は LINEAR、X_TILED、4_TILED だけで、どれも memory plane 2、`DISJOINT` なし。Y_TILED、RC_CCS、MC_CCS、RC_CCS_CC は YUV に出ない(上の表の「不明」と「推論」の答え。4.7.7)。iHD の VA-API の書き出しは 4_TILED、BO 1 つ(Y0b)。
- 表示の側(直接スキャンアウト)は M5b で YUV を出さない(m5b-plan の W4: YUV の広告は主の tranche だけ)。表示の列は参考。
- 注(2026-10-16、CP-M5b-1。J-2534): YUV の広告の候補は NV12 と P010 × {LINEAR、X_TILED、4_TILED}(ANV が YUV に出す全部)で、起動の確かめ(`(fourcc, modifier, 道)` ごと)が通った組だけを主の tranche に出す。4_TILED は要る(iHD は VA の surface の modifier の一覧を見ず 4_TILED を書き出し、mpv も 4_TILED を送る。Y0b)。MC_CCS を外す方針は変えない(YUV には出ないので実際には効かない)。

### 4.7.3 色の plane、memory plane、BO の模型と import の検査

| 概念 | 意味 | 数(NV12、P010) | b30f920 の型と検査 | M5b(D3)の案 |
|---|---|---|---|---|
| 色の plane | Y と CbCr(Vulkan の `PLANE_0`、`PLANE_1` の aspect。sample の view の単位) | 2 | なし(RGB は 1 つ) | 形式の表(4.7.1)が持つ。view は plane ごと |
| memory plane | modifier の plane(`drmFormatModifierPlaneCount`。Vulkan の `MEMORY_PLANE_i_EXT` の aspect は layout の問い合わせと DISJOINT の bind で使う) | 2(LINEAR、X、4、MC_CCS) | `DmabufDesc.planes`(`KG/dmabuf.rs`)。数 = `ModifierInfo.planes` を `import` が照らす(`dmabuf.rs:268-279`。計画の `:254-266` は古い) | 今のまま。色の plane と memory plane の対応は modifier ごとの表(CCS の補助の plane を持つ modifier は DG2 にない) |
| BO | dma-buf の object(fd の `(st_dev, st_ino)`) | 1(Y0b で確かめた。iHD の書き出しも mpv の dmabuf も 1。CP-M5b-1) | `BoId`。全部の plane が 1 つの BO でなければ `PlaneLayout`(`plane_bo`)。`DISJOINT` は使わない(`dmabuf.rs:1-12`、`dmabuf/sync.rs:1-6`) | 1 つの BO のまま。複数の BO は D5(12 の 20) |

import の検査の表(案。上から順に。型つきの誤りは今の `ImportError` の名で、足すものは「新」):

| 検査 | 条件 | 誤り | b30f920 |
|---|---|---|---|
| 形式と modifier | 表(`FormatTable`)にその用途で載る | `UnsupportedModifier` | ある |
| plane の数 | `planes.len()` = memory plane の数 | `PlaneCount { expected, got }` | ある |
| 大きさ | 0 でなく、`max_extent` 以下 | 契約の誤り / `TooLarge` | ある |
| 4:2:0 の寸法(CP-M5b-0) | NV12 と P010 の幅と高さが偶数(Vulkan の `format-04712`、`-04713`) | 新 `SubsampledExtent { width, height }`(Vulkan を呼ぶ前) | ない(今は 0 と最大だけを見る。`dmabuf.rs:279`) |
| fd | 全部が dma-buf で 1 つの BO | `NotDmabuf` / `PlaneLayout` | ある |
| plane ごとの範囲 | 色の plane ごとに `offset + stride × rows ≤ BO の大きさ`。`rows` は Y が `H`、CbCr が `ceil(H/2)`、tiled なら tile の高さに切り上げ(X 8 行、Tile 4 は 32 行。libdrm の Tile 4「128B × 32」。X は推論) | `BufferTooSmall { size, needed }` | **一部**: 今は 1 つ目の plane の行と、ほかの plane の始め(offset)だけを見る(`plane_bo`)。CbCr の plane の行は Vulkan の要求の大きさ(`import_memory`)に任せている |
| stride | 1 texel のバイトの倍数、tiled なら tile の幅の倍数(Tile 4 は 128 B。CCS は 4 tile の幅の倍数: libdrm)。加えて幅を収める最小の stride: `stride ≥ plane の幅(texel)× texel のバイト`(tiled はそれを tile の幅に切り上げた値。CP-M5b-0 で足した。Codex の見直しの D-14) | 新 `Stride { plane }` | ない |
| offset | plane 1 が plane 0 の範囲と重ならない(同じ BO) | 新 `Offset { plane }` | ない |
| 途中の失敗 | image、memory、view(plane ごと)の作りの途中で失敗したら作った物を全部片付ける | 新 `ImportFailedAt { plane }`(Vulkan の誤りを包む) | `PartialImport` が 1 つの view まで片付ける。plane ごとの view に広げる |

- 計画の「`BoTooSmall`」は今の `BufferTooSmall` を使う(名を足さない。J-2297)。CP-M5b-0 で決めた(J-2350。ADR-029 決定 29 を改めた)。名と検べの広げは別の項目: D3 は色の plane ごとの範囲(短い UV の plane)、整列していても短すぎる stride、境界ちょうどの BO(通る)と 1 バイト足りない BO を負の試験にする。
- 注(2026-10-16、CP-M5b-1。J-2533): DISJOINT は要らず D5 は後に回した。上の「fd」の行の負の試験に、色の plane が別の BO の NV12 と P010 が Vulkan を呼ぶ前に `PlaneLayout` で断られること、mpv の形(plane ごとに別の fd、同じ BO、offset 0 と 2088960)が 1 つの BO として受けられることを足す。Y0b の iHD の 3 つの layout は上の検査を全部通り、3 つとも plane 1 の offset が plane 0 の範囲(Tile 4 の 32 行に切り上げた行の数 × pitch)の終わりにちょうど重なる(`target/m5b/cp1/cp1_values.py check` の `ihd-layouts`): H.264 の NV12 1920 × 1080(VA の寸法 1088)は plane の終わり 2088960 / 3133440、BO 3145728。HEVC の P010 1920 × 1080 は 4317184 / 6475776、BO 7340032。AV1 の P010 1280 × 720 は 1978368 / 3010560、BO 3145728。D3 の「境界ちょうどの BO(通る)」の実例にする。

- 注(2026-10-16、M5b の波 2 の作業者 D03。J-2562–J-2565): 上の表を `KG/dmabuf/layout.rs` と `KG/dmabuf.rs` の `import` に実装した。順は表と 1 つ違う: 範囲は stride で計算するので `Stride` を `BufferTooSmall` の前に見る(4:2:0 の寸法は fd の検べの前)。tile は X が 512 B × 8 行(推論)、Y と Tile 4 が 128 B × 32 行、DG2 の CCS は pitch が 512 B の倍数。`ImportFailedAt` は plane の view の作りの失敗だけ(image と memory は今の `ImportError::Gpu`)。YUV の import の usage は `SAMPLED` だけ(view に `TRANSFER_SRC` がない)。

### 4.7.4 2 つの道(shader の道と sampler の道)

| 項目 | shader の道(推奨。12 の 2) | sampler の道(wlroots の形) |
|---|---|---|
| image の作り | `MUTABLE_FORMAT` + `EXTENDED_USAGE` + `VkImageFormatListCreateInfo`(多面の形式と plane の view の形式)。問い合わせと本番で flags、usage、形式の一覧を同じに(PR-13) | 多面の形式のまま。`MUTABLE` は要らない |
| view | plane ごとに 1 つ(aspect `PLANE_0` / `PLANE_1`、4.7.1 の形式) | 1 つ(`VkSamplerYcbcrConversionInfo` つき) |
| descriptor | binding 0 に Y、binding 1 に CbCr(共有のレイアウトの 2 つの sampler。`KG/spirv_iface.rs` の `SAMPLER_BINDINGS` = 2) | immutable sampler(conversion つき)を set の layout に置く。conversion(形式 × 係数 × 範囲 × chroma の位置)ごとに layout とパイプライン(wlroots は `pipeline_layout` を `(形式, encoding, range)` の鍵で持つ) |
| 行列と範囲 | push の表の番号(4.5.6)、shader で | conversion の `ycbcrModel`、`ycbcrRange`(601、709、2020 だけ) |
| chroma の位置 | 6 つ全部(4.7.5 のアフィン) | `VkChromaLocation` は cosited_even と midpoint だけ。type_4、type_5(縦 1)は表せない(CR:344-353)。wlroots は位置を受けず、いつも midpoint |
| 要る機能 | plane の view の形式の `SAMPLED_IMAGE` と `FILTER_LINEAR`(modifier ごと) | `samplerYcbcrConversion`、`YCBCR_CONVERSION_LINEAR_FILTER`、`MIDPOINT_CHROMA_SAMPLES`(wlroots の `ycbcr_tex_features`)、`COSITED_CHROMA_SAMPLES` |
| ADR-014 | 例外なし | 共有のレイアウトに例外が 1 つ(m5b-plan 4.7 の決め) |
| 色を管理しないときの既定 | 4.8: bt709 limited、type_0(下の注) | wlroots 0.20 は BT.601 limited(`pass.c:825-831`) |
| DISJOINT | 使わない(D5 まで) | wlroots は fd の inode を比べ、違えば `DISJOINT` の image と plane ごとの memory(`MEMORY_PLANE_i` の aspect で bind。`texture.c:478-500`、`:573-708`)。`DISJOINT_BIT` の機能がなければ断る |

- 注(2026-10-16、CP-M5b-1。J-2530): **道は NV12 も P010 も shader の道**に決めた(左の列)。A770 で shader の道は 3 つの modifier の全部で T9、6 つの位置、crop が ±1 以内、sampler の道は P010 で作れない(4.7.7)。ADR-014 の例外は要らず、`YcbcrSampling` は作らない。右の列は比べの記録として残す。

- 4.8 の「YUV に係数が付かないとき: 既定は bt709 limited、type_0(推論。H.273 の既定)」の出どころ: H.273 の MatrixCoefficients に既定はない(2 は「指定なし」)。type_0 の推定は H.264 と H.265 の VUI(chroma_loc_info がないときの推定)。CR は「合成器の実装が決める」(CR:129-132)。値(bt709 limited、type_0)はそのままでよく、注の「H.273 の既定」を「CR は実装に任せる。kokeWM は HD の動画の慣習で bt709 limited、type_0 は H.264/H.265 の VUI の推定」に改める(J-2298。Q5 の L0 の表の注)。

### 4.7.5 chroma の位置(T10)

CR の chroma の位置(H.273 の Chroma420SampleLocType)は、chroma の標本 `k` が luma の標本 `2k + off` の上にあると言う(`off` は luma の標本の単位。横: type_0、2、4 が 0、type_1、3、5 が 0.5。縦: type_2、3 が 0、type_0、1 が 0.5、type_4、5 が 1。CR:308-353)。texel の中心を `j + 0.5` に置くと、luma の座標 `p`(texel の単位)の chroma の座標は

```text
c = p/2 + 0.25 − off/2      (chroma の texel の単位。中心は k + 0.5)
u_c = c / Wc = u · W/(2·Wc) + (0.25 − off/2)/Wc     (正規化。u = p/W は luma の正規化の座標)
```

- luma と同じ正規化の `u` で chroma を sample すると、偶数の幅では `off` = 0.5(midpoint)と同じになる。ずれは `off` = 0 で +0.25、0.5 で 0、1 で −0.25(chroma の texel の単位)。m5b-plan 4.7 の「横は cosited なら 0、midpoint なら半 texel、縦は 0 / 半 texel / 1 texel」は luma の標本での位置で、shader が足すずれではない(J-2299)。
- 奇数の幅(`Wc = ceil(W/2)`)では倍率 `W/(2·Wc)` が 1 でなく、「同じ `u` にずれを足す」は外れる(下の W = 5 の行)。push には軸ごとの倍率とずれ(4 つの float。4.5.6)を入れる。
- 2026-10-16 の CP-M5b-0 の注(J-2352): M5b の多面の画像は偶数の寸法だけ(4.7.1 の注)なので、実のバッファでは倍率はいつも 1。奇数の表示の領域は buffer の座標の前の crop で、`W` と `Wc` はバッファの寸法(偶数)。下の W = 5 の行は式の導きの記録として残し、試験の期待にしない。push の倍率の欄は式の形のまま(奇数の実バッファを後で別の道で受けるとき用)。
- 端は clamp(sampler の clamp to edge)。`off` = 1 の最初の行は `c` = 0(texel 0 の中心より半 texel 外)で、clamp で texel 0 の値になる。crop と buffer transform の前の buffer の座標で計算する(m5b-plan 4.7)。

| luma の幅 | chroma の幅 | オフセット(luma 単位) | luma の中心 p | chroma の座標 c | 正規化 u_c = c / Wc | luma と同じ正規化の u で sample したときの c(= p·Wc/W) |
| --- | --- | --- | --- | --- | --- | --- |
| 4 | 2 | 0 | 0.5 | 0.5 | 0.25 | 0.25 |
| 4 | 2 | 0 | 1.5 | 1 | 0.5 | 0.75 |
| 4 | 2 | 0 | 2.5 | 1.5 | 0.75 | 1.25 |
| 4 | 2 | 0 | 3.5 | 2 | 1 | 1.75 |
| 4 | 2 | 0.5 | 0.5 | 0.25 | 0.125 | 0.25 |
| 4 | 2 | 0.5 | 1.5 | 0.75 | 0.375 | 0.75 |
| 4 | 2 | 0.5 | 2.5 | 1.25 | 0.625 | 1.25 |
| 4 | 2 | 0.5 | 3.5 | 1.75 | 0.875 | 1.75 |
| 4 | 2 | 1 | 0.5 | 0 | 0 | 0.25 |
| 4 | 2 | 1 | 1.5 | 0.5 | 0.25 | 0.75 |
| 4 | 2 | 1 | 2.5 | 1 | 0.5 | 1.25 |
| 4 | 2 | 1 | 3.5 | 1.5 | 0.75 | 1.75 |
| 5 | 3 | 0 | 0.5 | 0.5 | 0.166667 | 0.3 |
| 5 | 3 | 0 | 1.5 | 1 | 0.333333 | 0.9 |
| 5 | 3 | 0 | 2.5 | 1.5 | 0.5 | 1.5 |
| 5 | 3 | 0 | 3.5 | 2 | 0.666667 | 2.1 |
| 5 | 3 | 0 | 4.5 | 2.5 | 0.833333 | 2.7 |
| 5 | 3 | 0.5 | 0.5 | 0.25 | 0.0833333 | 0.3 |
| 5 | 3 | 0.5 | 1.5 | 0.75 | 0.25 | 0.9 |
| 5 | 3 | 0.5 | 2.5 | 1.25 | 0.416667 | 1.5 |
| 5 | 3 | 0.5 | 3.5 | 1.75 | 0.583333 | 2.1 |
| 5 | 3 | 0.5 | 4.5 | 2.25 | 0.75 | 2.7 |
| 5 | 3 | 1 | 0.5 | 0 | 0 | 0.3 |
| 5 | 3 | 1 | 1.5 | 0.5 | 0.166667 | 0.9 |
| 5 | 3 | 1 | 2.5 | 1 | 0.333333 | 1.5 |
| 5 | 3 | 1 | 3.5 | 1.5 | 0.5 | 2.1 |
| 5 | 3 | 1 | 4.5 | 2 | 0.666667 | 2.7 |

### 4.7.6 YCbCr の手の値(T9。K6 の参照の始め)

H.273 の式(`Kr`、`Kb`: BT.601 0.299、0.114、BT.709 0.2126、0.0722、BT.2020 0.2627、0.0593)。limited は `Y' = (D − 16·2^(n−8))/(219·2^(n−8))`、`Cb = (D − 128·2^(n−8))/(224·2^(n−8))`、full は `Y' = D/(2^n − 1)`、`Cb = (D − 2^(n−1))/(2^n − 1)`。R'G'B' を丸めたコードにして戻した。

> 2026-10-16 の CP-M5b-0 の注(J-2362。Codex の見直しの D-13): 前の表は full range の飽和の行で、8 ビットに入らない 256 と 10 ビットに入らない 1024 から RGB を戻していた(格納した画素の期待値でない)。表を「丸め前のコード」「格納コード」(H.273 の `Round` で丸め、`[0, 2^n − 1]` に clamp)「格納コードから戻した R'G'B'」に分け、GPU の比べは最後の列を使う。全部の係数(601、709、2020)× 両方の範囲 × 8 と 10 ビットで、黒、白、原色、Cr の下の端(シアン)、Cb の下の端(黄)、75 % の灰を作り直した(`target/m5b/cp0/cp0_values.py`。前の表の飽和しない 26 行は同じ値を出すことを確かめた)。※ は丸めた値が `2^n − 1` を越えて clamp した(飽和した)コード。


| 係数 / 範囲 / ビット | 色 | R'G'B'(元) | 丸め前のコード(Y, Cb, Cr) | 格納コード | 格納コードから戻した R'G'B' |
| --- | --- | --- | --- | --- | --- |
| bt601 / limited / 8 | 黒 | (0, 0, 0) | (16, 128, 128) | (16, 128, 128) | (0, 0, 0) |
| bt601 / limited / 8 | 白 | (1, 1, 1) | (235, 128, 128) | (235, 128, 128) | (1, 1, 1) |
| bt601 / limited / 8 | 赤 | (1, 0, 0) | (81.481, 90.2032, 240) | (81, 90, 240) | (0.997804, -0.00188423, -0.00380349) |
| bt601 / limited / 8 | 緑 | (0, 1, 0) | (144.553, 53.7968, 34.214) | (145, 54, 34) | (0.00070181, 1.00241, 0.00364824) |
| bt601 / limited / 8 | 青 | (0, 0, 1) | (40.966, 240, 109.786) | (41, 240, 110) | (0.00149454, -0.00052694, 1.00016) |
| bt601 / limited / 8 | シアン | (0, 1, 1) | (169.519, 165.797, 16) | (170, 166, 16) | (0.00219635, 1.00188, 1.0038) |
| bt601 / limited / 8 | 黄 | (1, 1, 0) | (210.034, 16, 146.214) | (210, 16, 146) | (0.998505, 1.00053, -0.000155251) |
| bt601 / limited / 8 | 灰 75 % | (0.75, 0.75, 0.75) | (180.25, 128, 128) | (180, 128, 128) | (0.748858, 0.748858, 0.748858) |
| bt601 / limited / 10 | 黒 | (0, 0, 0) | (64, 512, 512) | (64, 512, 512) | (0, 0, 0) |
| bt601 / limited / 10 | 白 | (1, 1, 1) | (940, 512, 512) | (940, 512, 512) | (1, 1, 1) |
| bt601 / limited / 10 | 赤 | (1, 0, 0) | (325.924, 360.813, 960) | (326, 361, 960) | (1.00009, 1.47971e-05, 0.000457294) |
| bt601 / limited / 10 | 緑 | (0, 1, 0) | (578.212, 215.187, 136.856) | (578, 215, 137) | (-1.65627e-05, 0.999715, -0.000612545) |
| bt601 / limited / 10 | 青 | (0, 0, 1) | (163.864, 960, 439.144) | (164, 960, 439) | (-7.01953e-05, 0.000270087, 1.00016) |
| bt601 / limited / 10 | シアン | (0, 1, 1) | (678.076, 663.187, 64) | (678, 663, 64) | (-8.6758e-05, 0.999985, 0.999543) |
| bt601 / limited / 10 | 黄 | (1, 1, 0) | (840.136, 64, 584.856) | (840, 64, 585) | (1.00007, 0.99973, -0.000155251) |
| bt601 / limited / 10 | 灰 75 % | (0.75, 0.75, 0.75) | (721, 512, 512) | (721, 512, 512) | (0.75, 0.75, 0.75) |
| bt601 / full / 8 | 黒 | (0, 0, 0) | (0, 128, 128) | (0, 128, 128) | (0, 0, 0) |
| bt601 / full / 8 | 白 | (1, 1, 1) | (255, 128, 128) | (255, 128, 128) | (1, 1, 1) |
| bt601 / full / 8 | 赤 | (1, 0, 0) | (76.245, 84.9723, 255.5) | (76, 85, 255) ※ | (0.99629, 0.000402165, -0.000768627) |
| bt601 / full / 8 | 緑 | (0, 1, 0) | (149.685, 43.5277, 21.2347) | (150, 44, 21) | (-5.4902e-05, 1.00126, 0.00451765) |
| bt601 / full / 8 | 青 | (0, 0, 1) | (29.07, 255.5, 107.265) | (29, 255, 107) ※ | (-0.00173333, 0.00114335, 0.996251) |
| bt601 / full / 8 | シアン | (0, 1, 1) | (178.755, 171.028, 0.5) | (179, 171, 1) | (0.0037098, 0.999598, 1.00077) |
| bt601 / full / 8 | 黄 | (1, 1, 0) | (225.93, 0.5, 148.735) | (226, 1, 149) | (1.00173, 0.998857, 0.00374902) |
| bt601 / full / 8 | 灰 75 % | (0.75, 0.75, 0.75) | (191.25, 128, 128) | (191, 128, 128) | (0.74902, 0.74902, 0.74902) |
| bt601 / full / 10 | 黒 | (0, 0, 0) | (0, 512, 512) | (0, 512, 512) | (0, 0, 0) |
| bt601 / full / 10 | 白 | (1, 1, 1) | (1023, 512, 512) | (1023, 512, 512) | (1, 1, 1) |
| bt601 / full / 10 | 赤 | (1, 0, 0) | (305.877, 339.383, 1023.5) | (306, 339, 1023) ※ | (0.999435, 0.000598177, -0.0005435) |
| bt601 / full / 10 | 緑 | (0, 1, 0) | (600.501, 173.117, 83.6826) | (601, 173, 84) | (0.000922776, 1.00031, 0.000285435) |
| bt601 / full / 10 | 青 | (0, 0, 1) | (116.622, 1023.5, 428.817) | (117, 1023, 429) ※ | (0.000619746, 0.000410234, 0.999503) |
| bt601 / full / 10 | シアン | (0, 1, 1) | (717.123, 684.617, 0.5) | (717, 685, 1) | (0.000565005, 0.999402, 1.00054) |
| bt601 / full / 10 | 黄 | (1, 1, 0) | (906.378, 0.5, 595.183) | (906, 1, 595) | (0.99938, 0.99959, 0.000496579) |
| bt601 / full / 10 | 灰 75 % | (0.75, 0.75, 0.75) | (767.25, 512, 512) | (767, 512, 512) | (0.749756, 0.749756, 0.749756) |
| bt709 / limited / 8 | 黒 | (0, 0, 0) | (16, 128, 128) | (16, 128, 128) | (0, 0, 0) |
| bt709 / limited / 8 | 白 | (1, 1, 1) | (235, 128, 128) | (235, 128, 128) | (1, 1, 1) |
| bt709 / limited / 8 | 赤 | (1, 0, 0) | (62.5594, 102.336, 240) | (63, 102, 240) | (1.00201, 0.00229273, -0.000770271) |
| bt709 / limited / 8 | 緑 | (0, 1, 0) | (172.629, 41.6642, 26.2697) | (173, 42, 26) | (-0.000201451, 1.00198, 0.00447712) |
| bt709 / limited / 8 | 青 | (0, 0, 1) | (31.8118, 240, 117.73) | (32, 240, 118) | (0.00275579, 0.000295629, 1.00086) |
| bt709 / limited / 8 | シアン | (0, 1, 1) | (188.441, 153.664, 16) | (188, 154, 16) | (-0.00201187, 0.997707, 1.00077) |
| bt709 / limited / 8 | 黄 | (1, 1, 0) | (219.188, 16, 138.27) | (219, 16, 138) | (0.997244, 0.999704, -0.000859361) |
| bt709 / limited / 8 | 灰 75 % | (0.75, 0.75, 0.75) | (180.25, 128, 128) | (180, 128, 128) | (0.748858, 0.748858, 0.748858) |
| bt709 / limited / 10 | 黒 | (0, 0, 0) | (64, 512, 512) | (64, 512, 512) | (0, 0, 0) |
| bt709 / limited / 10 | 白 | (1, 1, 1) | (940, 512, 512) | (940, 512, 512) | (1, 1, 1) |
| bt709 / limited / 10 | 赤 | (1, 0, 0) | (250.238, 409.343, 960) | (250, 409, 960) | (0.999729, -0.000199441, -0.000982394) |
| bt709 / limited / 10 | 緑 | (0, 1, 0) | (690.515, 166.657, 105.079) | (691, 167, 105) | (0.000414585, 1.00052, 0.00126459) |
| bt709 / limited / 10 | 青 | (0, 0, 1) | (127.247, 960, 470.921) | (127, 960, 471) | (-0.000143352, -0.000323463, 0.999718) |
| bt709 / limited / 10 | シアン | (0, 1, 1) | (753.762, 614.657, 64) | (754, 615, 64) | (0.000271233, 1.0002, 1.00098) |
| bt709 / limited / 10 | 黄 | (1, 1, 0) | (876.753, 64, 553.079) | (877, 64, 553) | (1.00014, 1.00032, 0.000282192) |
| bt709 / limited / 10 | 灰 75 % | (0.75, 0.75, 0.75) | (721, 512, 512) | (721, 512, 512) | (0.75, 0.75, 0.75) |
| bt709 / full / 8 | 黒 | (0, 0, 0) | (0, 128, 128) | (0, 128, 128) | (0, 0, 0) |
| bt709 / full / 8 | 白 | (1, 1, 1) | (255, 128, 128) | (255, 128, 128) | (1, 1, 1) |
| bt709 / full / 8 | 赤 | (1, 0, 0) | (54.213, 98.7841, 255.5) | (54, 99, 255) ※ | (0.996077, -7.59951e-05, 0.000735686) |
| bt709 / full / 8 | 緑 | (0, 1, 0) | (182.376, 29.7159, 12.191) | (182, 30, 12) | (-0.00265412, 0.998667, 0.000592941) |
| bt709 / full / 8 | 青 | (0, 0, 1) | (18.411, 255.5, 116.309) | (18, 255, 116) ※ | (-0.00352, -0.000677221, 0.99475) |
| bt709 / full / 8 | シアン | (0, 1, 1) | (200.787, 157.216, 0.5) | (201, 157, 1) | (0.00392314, 1.00008, 0.999264) |
| bt709 / full / 8 | 黄 | (1, 1, 0) | (236.589, 0.5, 139.691) | (237, 1, 140) | (1.00352, 1.00068, 0.0052502) |
| bt709 / full / 8 | 灰 75 % | (0.75, 0.75, 0.75) | (191.25, 128, 128) | (191, 128, 128) | (0.74902, 0.74902, 0.74902) |
| bt709 / full / 10 | 黒 | (0, 0, 0) | (0, 512, 512) | (0, 512, 512) | (0, 0, 0) |
| bt709 / full / 10 | 白 | (1, 1, 1) | (1023, 512, 512) | (1023, 512, 512) | (1, 1, 1) |
| bt709 / full / 10 | 赤 | (1, 0, 0) | (217.49, 394.793, 1023.5) | (217, 395, 1023) ※ | (0.998752, -0.000287941, -0.000102835) |
| bt709 / full / 10 | 緑 | (0, 1, 0) | (731.65, 117.707, 47.4016) | (732, 118, 47) | (-0.00027566, 1.00047, 0.000873509) |
| bt709 / full / 10 | 青 | (0, 0, 1) | (73.8606, 1023.5, 465.098) | (74, 1023, 465) ※ | (-1.52493e-05, 0.000272862, 0.999229) |
| bt709 / full / 10 | シアン | (0, 1, 1) | (805.51, 629.207, 0.5) | (806, 629, 1) | (0.00124848, 1.00029, 1.0001) |
| bt709 / full / 10 | 黄 | (1, 1, 0) | (949.139, 0.5, 558.902) | (949, 1, 559) | (1.00002, 0.999727, 0.000770674) |
| bt709 / full / 10 | 灰 75 % | (0.75, 0.75, 0.75) | (767.25, 512, 512) | (767, 512, 512) | (0.749756, 0.749756, 0.749756) |
| bt2020 / limited / 8 | 黒 | (0, 0, 0) | (16, 128, 128) | (16, 128, 128) | (0, 0, 0) |
| bt2020 / limited / 8 | 白 | (1, 1, 1) | (235, 128, 128) | (235, 128, 128) | (1, 1, 1) |
| bt2020 / limited / 8 | 赤 | (1, 0, 0) | (73.5313, 96.7229, 240) | (74, 97, 240) | (1.00214, 0.0019366, 0.00446786) |
| bt2020 / limited / 8 | 緑 | (0, 1, 0) | (164.482, 47.2771, 25.008) | (164, 47, 25) | (-0.00225359, 0.998023, -0.00452859) |
| bt2020 / limited / 8 | 青 | (0, 0, 1) | (28.9867, 240, 118.992) | (29, 240, 119) | (0.000113409, 4.03196e-05, 1.00006) |
| bt2020 / limited / 8 | シアン | (0, 1, 1) | (177.469, 159.277, 16) | (177, 159, 16) | (-0.00214018, 0.998063, 0.995532) |
| bt2020 / limited / 8 | 黄 | (1, 1, 0) | (222.013, 16, 137.008) | (222, 16, 137) | (0.999887, 0.99996, -6.07306e-05) |
| bt2020 / limited / 8 | 灰 75 % | (0.75, 0.75, 0.75) | (180.25, 128, 128) | (180, 128, 128) | (0.748858, 0.748858, 0.748858) |
| bt2020 / limited / 10 | 黒 | (0, 0, 0) | (64, 512, 512) | (64, 512, 512) | (0, 0, 0) |
| bt2020 / limited / 10 | 白 | (1, 1, 1) | (940, 512, 512) | (940, 512, 512) | (1, 1, 1) |
| bt2020 / limited / 10 | 赤 | (1, 0, 0) | (294.125, 386.891, 960) | (294, 387, 960) | (0.999857, -0.000162855, 8.49794e-05) |
| bt2020 / limited / 10 | 緑 | (0, 1, 0) | (657.928, 189.109, 100.032) | (658, 189, 100) | (2.95132e-05, 1.00012, -0.00014571) |
| bt2020 / limited / 10 | 青 | (0, 0, 1) | (115.947, 960, 475.968) | (116, 960, 476) | (0.000113409, 4.03196e-05, 1.00006) |
| bt2020 / limited / 10 | シアン | (0, 1, 1) | (709.875, 637.109, 64) | (710, 637, 64) | (0.000142922, 1.00016, 0.999915) |
| bt2020 / limited / 10 | 黄 | (1, 1, 0) | (888.053, 64, 548.032) | (888, 64, 548) | (0.999887, 0.99996, -6.07306e-05) |
| bt2020 / limited / 10 | 灰 75 % | (0.75, 0.75, 0.75) | (721, 512, 512) | (721, 512, 512) | (0.75, 0.75, 0.75) |
| bt2020 / full / 8 | 黒 | (0, 0, 0) | (0, 128, 128) | (0, 128, 128) | (0, 0, 0) |
| bt2020 / full / 8 | 白 | (1, 1, 1) | (255, 128, 128) | (255, 128, 128) | (1, 1, 1) |
| bt2020 / full / 8 | 赤 | (1, 0, 0) | (66.9885, 92.3943, 255.5) | (67, 92, 255) ※ | (0.997154, 0.00141986, -0.00286431) |
| bt2020 / full / 8 | 緑 | (0, 1, 0) | (172.89, 36.1057, 10.7546) | (173, 36, 11) | (0.0018502, 0.99995, -0.000348235) |
| bt2020 / full / 8 | 青 | (0, 0, 1) | (15.1215, 255.5, 117.745) | (15, 255, 118) ※ | (0.000996078, -0.000724376, 0.995835) |
| bt2020 / full / 8 | シアン | (0, 1, 1) | (188.012, 163.606, 0.5) | (188, 164, 1) | (0.00284627, 0.99858, 1.00286) |
| bt2020 / full / 8 | 黄 | (1, 1, 0) | (239.879, 0.5, 138.255) | (240, 1, 138) | (0.999004, 1.00072, 0.00416549) |
| bt2020 / full / 8 | 灰 75 % | (0.75, 0.75, 0.75) | (191.25, 128, 128) | (191, 128, 128) | (0.74902, 0.74902, 0.74902) |
| bt2020 / full / 10 | 黒 | (0, 0, 0) | (0, 512, 512) | (0, 512, 512) | (0, 0, 0) |
| bt2020 / full / 10 | 白 | (1, 1, 1) | (1023, 512, 512) | (1023, 512, 512) | (1, 1, 1) |
| bt2020 / full / 10 | 赤 | (1, 0, 0) | (268.742, 369.158, 1023.5) | (269, 369, 1023) ※ | (0.999531, 0.000556842, -3.92962e-05) |
| bt2020 / full / 10 | 緑 | (0, 1, 0) | (693.594, 143.342, 41.6392) | (694, 143, 42) | (0.000916911, 1.00025, -0.000231281) |
| bt2020 / full / 10 | 青 | (0, 0, 1) | (60.6639, 1023.5, 470.861) | (61, 1023, 471) ※ | (0.000529228, 0.000331212, 0.999409) |
| bt2020 / full / 10 | シアン | (0, 1, 1) | (754.258, 654.842, 0.5) | (754, 655, 1) | (0.000468622, 0.999443, 1.00004) |
| bt2020 / full / 10 | 黄 | (1, 1, 0) | (962.336, 0.5, 553.139) | (962, 1, 553) | (0.999471, 0.999669, 0.000591007) |
| bt2020 / full / 10 | 灰 75 % | (0.75, 0.75, 0.75) | (767.25, 512, 512) | (767, 512, 512) | (0.749756, 0.749756, 0.749756) |

- 公称の範囲の外のコード(limited 8 ビット、bt709): (4, 128, 128) → −0.0547945(灰)、(254, 128, 128) → 1.08676、(235, 16, 240) → (1.7874, 0.8596, 0.0722)。decode は clamp しない(計画の拡張の値。負と 1 越えは伝達関数の decode が受ける。gamma22 は符号を写す)。clamp するかは K6 で決める。
- full range の赤の Cr と青の Cb は丸める前に `2^n − 0.5`(8 ビットで 255.5、10 ビットで 1023.5)で、丸めると端を越える。full の式の `2^n − 1` の割りで ±0.5 が端を越えるため。格納コードは `2^n − 1` に clamp した(表の ※)。下の端(シアンの Cr、黄の Cb)は丸める前に 0.5 で、H.273 の `Round` で 1 になる(飽和しない)。K6 の参照はこの丸めを有理数か整数の計算で行う(f64 では 0.5 が 0.4999… になり 0 に丸まる行がある。例: bt2020 / full / 10 の黄の Cb)。
- 2026-10-16 の注(M5b の波 1 の K6。judgment-log 42.2): K6 の参照は `koke_color::ycbcr`。decode は clamp しない(上の「clamp するかは K6 で決める」。J-2447)。格納コードは入力を 2^−64 の格子に取り整数で丸める(J-2446)。`crates/koke-color/tests/ycbcr.rs` はこの表の全部の行を全部の桁で持ち(H.273 の式を有理数で計算した生成器、git の外)、identity(GBR。limited は 3 つとも 219 と 16。推論。J-2445)とマゼンタと格子の外の 2 色を足した。
- P010 の sample の値(10 ビットのコード `v`、メモリは `v << 6`): `R10X6` の view は `v/1023`、`R16` の view は `64v/65535`、`× 65535/65472`(= 1.000962243)で `v/1023` に戻る。v = 64、512、940、1023 で 0.062561095、0.50048876、0.91886608、1(m5b-plan 4.7 の「P010 の値」と同じ)。
- 2026-10-16 の Y0a の注(作業者 Y0AB): A770 の ANV では `R10X6` の view も `64v/65535` を返す(T9 と段差の差が R16 の読みと合い、`R10X6` の view のままでは T9 の bt601 limited のシアンで 3 コード)。R16 の view に `65535/65472` を掛けると全部の場合で差 0(4.7.7)。
- 2026-10-16 の CP-M5b-1 の注(J-2531、J-2532): P010 は R16 / R16G16 の view と `65535/65472` の補正に決めた。補正は範囲の変換の前に当て、間で limited に clamp しない(上の K6 の「decode は clamp しない」と同じ)。GPU では 4.5.6.1 の YUV の表の 10 ビットの行(7–12)の定数に畳む。上の「`R10X6` の view は `v/1023`」は Vulkan の定めで、ANV はそう読まない。

### 4.7.7 Y0a の記録の表(枠。Y0a が埋める)

| 形式 | modifier | memory plane | `SAMPLED_IMAGE` / `FILTER_LINEAR` | `DISJOINT` | `MIDPOINT` / `COSITED` / `YCBCR_LINEAR_FILTER` | shader の道: image の作り(問い合わせ = 本番) | 16 × 16 の import と sample / 15 × 9 の実バッファを Vulkan の前に断る / 16 × 10 のバッファの 15 × 9 の crop の描画 | sampler の道: conversion と immutable sampler | 参照との差(6 つの chroma の位置の段差と 1 px の線) |
|---|---|---|---|---|---|---|---|---|---|
| NV12 | LINEAR | 2 | あり / あり | なし | あり / あり / あり | 通る(`MUTABLE_FORMAT`、`EXTENDED_USAGE`、一覧 [多面, R8, R8G8]) | 通る / 試しは作らない(`SubsampledExtent` の役) / 通る(6 つの位置で 0 コード) | conversion と immutable sampler(push descriptor の set の layout)を作れる | shader の道 ≤ 1(T9 0)。sampler の道 type 0–3 ≤ 1、type 4、5 は 21(MIDPOINT に寄せた)。sampler-exact ≤ 1 |
| NV12 | X_TILED | 2 | あり / あり | なし | あり / あり / あり | 通る | 同上 | 同上 | 同上 |
| NV12 | 4_TILED | 2 | あり / あり | なし | あり / あり / あり | 通る | 同上(iHD の VA-API の書き出し 1920 × 1080 の import も通る。Y0b) | 同上 | 同上 |
| NV12 | RC_CCS | — | ANV が NV12 に出さない | — | — | — | — | — | — |
| NV12 | MC_CCS(記録だけ) | — | ANV が NV12 に出さない | — | — | — | — | — | — |
| P010 | LINEAR | 2 | あり / あり | なし | **なし / なし / なし** | 通る(R10X6 の一覧も R16 の一覧も) | 通る / 同上 / 通る | **作れない**(chroma の offset の機能がない) | R16 の view と補正で 0(T9 も)。R10X6 の view は 2–3(R16 と同じ読み) |
| P010 | X_TILED | 2 | あり / あり | なし | なし / なし / なし | 通る | 同上 | 作れない | 同上 |
| P010 | 4_TILED | 2 | あり / あり | なし | なし / なし / なし | 通る | 同上(iHD の VA-API の書き出しも。Y0b) | 作れない | 同上 |
| P010 | RC_CCS | — | ANV が P010 に出さない | — | — | — | — | — | — |
| P010 | MC_CCS(記録だけ) | — | ANV が P010 に出さない | — | — | — | — | — | — |

- 2026-10-16 の Y0a の注(M5b の波 1、作業者 Y0AB。J-2491–J-2505。記録は `docs/research/evidence/m5b-y0/README.md`): 上の行は A770(Mesa 26.2.4 の ANV)で測った値。差はコード(8 ビットは 255、10 ビットは 1023 の段)の最大で、参照は H.273 の式(K6 はまだないので試しが自分で計算した)と 4.7.6 の T9(試験が表を読んだ)。段差と線の絵は、別の位置の参照と比べると 8 ビットで 11、10 ビットで 46 コード離れる(位置の誤りを見分ける)。GBM(iris)は NV12 も P010 も作れない(EINVAL)ので、試しの dmabuf は ANV の書き出しと iHD の VA-API の書き出し。`samplerYcbcrConversion` = 1、`combinedImageSamplerDescriptorCount` = 2。P010 の plane 0 の view は R10X6 でも R16 でも作れるが、ANV は R10X6 を R16 と同じ値(`v·64/65535`)で sample する(4.7.6 の「`R10X6` の view は `v/1023`」は ANV で成り立たない)。決めは CP-M5b-1。

- 加えて: `samplerYcbcrConversion` の機能、`combinedImageSamplerDescriptorCount`、push descriptor の set の layout に immutable sampler を置けるか(m5b-plan 4.7 の Y0a の 3)、P010 の plane 0 の view を `R10X6` と `R16` のどちらで作れるか(4.7.6)。
- 2026-10-16 の CP-M5b-1 の注(J-2530–J-2534、J-2537): 上の表で決めた。道は shader の道、P010 は R16 の view と補正、DISJOINT は要らない、広告の候補は 3 つの modifier。この表の値は D3 の合格に数えない: D3 の L3 で偶数のバッファの奇数の crop(隅と中央)、6 つの位置の均一でない模様、90° の回転と拡大縮小、縦方向と Type2–5 の chroma の線を見てから合格とする。GBM が YUV を作れないので、`nested_yuv_nv12` は ANV の書き出し、iHD の layout は `ext_mpv_vaapi_dmabuf` と D3 の L3 の「1920 × 1088 の書き出しを 1920 × 1080 として import」で見る。
- 2026-10-17 の注(M5b の波 3 の作業者 D3R。judgment-log 48.2): D3 の L3 を足した(`koke-render` の `gpu_tests::yuv`。この表の値でなく)。NV12 と P010 × 3 の係数 × 2 の範囲 × 6 つの位置 × LINEAR、X_TILED、4_TILED(横と縦の chroma の段差と 1 px の線、均一でない Y)、16 × 10 の 15 × 9 の crop(隅)、端数の crop(中央寄り)、8 つの buffer transform(90° を含む)、y_invert、0.5 倍、2 倍、1.5 倍、1920 × 1088 の書き出しを 1080 行で import した最後の 64 × 64。YUV の値は ANV の書き出しをデバイスが満たした物(`GpuDevice::export_filled_ycbcr`)。全部が許容差の中(1:1 は NV12 ±1、P010 ±2。線形の縁は judgment-log の J-2790)。
- 2026-10-16 の CP-M5b-0 の注(J-2352、J-2360。Codex の見直しの D-1、D-11): 前の列「15 × 9」は奇数の寸法の多面の画像を作る試しで、Vulkan の有効な使い方(`format-04712`、`-04713`)に反するので、3 つに分けた。参照との差の材料は定数のパッチでなく、位置の差が最大になる chroma の段差と 1 px の線。sampler の道だけが成立したときは、6 つの位置を正確に作り直す道(`YCBCR_RGB_IDENTITY` で生の Y と CbCr を取り、luma と chroma を別の座標で sample する形など)の結果も記録する(ADR-029 決定 29)。

### 4.7.8 b30f920 での照らし(m5b-plan 4.7 と 1.1 の行の番号)

| 計画の言い | b30f920 | 違い |
|---|---|---|
| `KG/dmabuf.rs:1-12` 全部の plane が 1 つの BO、`DISJOINT` なし | 2–12 行のモジュールの注 | 同じ |
| plane の数を照らす `:254-266` | `dmabuf.rs:268-279`(`if got != info.planes` は 273) | 行が動いた |
| `bo_state` は BO ごと | `ForeignImage::bo_state`、`DeviceShared::foreign_bo_state` | 同じ |
| GPU の試験は NV12 が `UnsupportedModifier`(`gpu_tests.rs:904`) | `crates/koke-gpu/tests/gpu_tests.rs:905–909`(905 で形式を NV12 にし、906–909 が assert) | 行が動いた |
| MC_CCS をいつも外す(`KC/vk_smithay/formats.rs:15`) | 15 行の `ModifierPolicy` の注 | 同じ |
| `KG/dmabuf/sync.rs:1-6` | 1–6 行の注 | 同じ |
| `RendererFormats` は 10 ビットを render の目標にだけ | `formats.rs:70-77` の `RGB10_FORMATS` | 同じ |
| 共有のレイアウトの push 256 B、binding 1(M4 の G0) | `MAX_PUSH_BYTES` = 256、`SAMPLER_BINDINGS` = 2(`KG/spirv_iface.rs:23`、`:34`) | 同じ。push の大きさは 4.5.6 |

## 5. 開いた点(1–3 章)

1. **試験が読む XML の置き場**(Q1): 35d9638 の CM と CR の XML をリポジトリの試験のデータに写す案(MIT、REUSE の注)と、lock の crate の写しを読む案。前者を推す(1.1)。A3 と一緒に決める。
   - 注(2026-10-16、M5b の波 1 の Q1。J-2464): 前者を採った。CM の XML(sha256 `afa46ce1…`)を付録の写しと同じ `docs/research/evidence/m5b-cm/color-management-v1.xml` に置いた(MIT の許諾は同じ所の `COPYING.wayland-protocols`。`docs/research/evidence/` は `check-spdx.sh` の外なので REUSE.toml の注は要らない)。試験は sha256 を照らしてから読む。CR の XML は Q5 が同じ所に置く。
2. **表 2.4 の 1 の時の違い**: `max_lum` ≤ `min_lum` を `create` で断るのは、XML の「要求の時に」より遅い。Q2 で weston の扱い(読めるとき)と比べ、違えば改める。
   - 注(2026-10-21、作業者 FX0。CP-M5b-2 の I3-03。J-2874): 閉じた。非 PQ の tf がもう決まっていれば `set_luminances` の時に `invalid_luminance`。`set_luminances` が tf より先なら今までどおり `create` で(そのとき tf はまだ分からない)。
3. **表 2.5 の「内容」**: 同期の subsurface の cache の中の組の照らしは Q5 で筋を詰める。
4. **Y0c の結果**: Mesa の WSI が求める features、tf、primaries(例えば `ext_srgb` や `set_tf_power`)が分かれば 1.2 を改める。
   - 注(2026-10-16、CP-M5b-1。J-2535、J-2536): 閉じた。足りないのは `extended_target_volume` だけで、1.2 の行を `ColorSupport` に結んだ。`ext_srgb` と `set_tf_power` は Mesa の一覧に効かない(1 つずつ抜く回)。
5. **届かない値の扱い**: 試験の「届かない」の表(2.2)は、12 の 8 の (b)(FP16 を入れない)を選んだら `create_windows_scrgb` の行が「届く」に変わる。
