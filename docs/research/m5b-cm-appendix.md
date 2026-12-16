# M5b の CM の付録の照らしの表(A3)

color-management-v1 の規範の付録(`appendix.md`。伝達関数の式)の各項を、M5b の計画の項(K1–K4、Q1、Q2)とその試験に写した表。写せない項は「仕様未確認」と書く。K1–K4 と Q2 の仕様はこの表の後に固める(`docs/design/m5b-plan.md` の 3 の 37、5 章の A3。Codex の計画の見直しの PR-24)。

- 日付: 2026-10-16(M5b の始め。作業者 MB0、ブランチ `m3` の b30f920 の上の作業木 `target/wt-m5b-start-MB0`)。
- 略: `CM` = color-management-v1.xml(行番号は下の 1 のとおり crate の写しと同じ)、`付録` = appendix.md、`KCO/` = `crates/koke-color/src/`、`4.5` などは m5b-plan の節、`3 の 5` などは m5b-plan 3 章の裁定、`12 の 12` などは m5b-plan 12 章の決めること。

## 1. 取得の記録

- **取得**: M5b の 1 回のネット(ADR-025 決定 2。Smithay の上げと同じ回)で、統合の役が 2026-10-16 に取った。clone は git の外の `target/m5b/upstream/wayland-protocols`(`origin` = `https://gitlab.freedesktop.org/wayland/wayland-protocols.git`)。HEAD は `35d9638cf0c3f0bbf0c42996580a284f3d8ce564`(2026-10-12 10:43:43 +03:00、「treewide: fix typos」)。clone の中のものは何も実行していない(読んで写すだけ)。
- **sha256**:

| ファイル(clone の中) | sha256 |
|---|---|
| `staging/color-management/appendix.md`(144 行) | `3303f31b6d5862968db3e24f61dbbfa855413df0ba601f9b80bb6a44303ce169` |
| `staging/color-management/color-management-v1.xml`(1756 行) | `afa46ce15b135cce09cb46e0fbe9469914f5f9819cb938662c3cea370bd825ca` |
| `COPYING` | `f1a2b233e8a9a71c40f4aa885be08a0842ac85bb8588703c1dd7e6e6502e3124` |

- **ライセンスと写し**: 付録は頭の SPDX が `MIT`(`SPDX-FileCopyrightText: 2025 Collabora, Ltd.`)、リポジトリの `COPYING` も MIT(X.org の Expat の形)。MIT は写しに許諾の文を添えることを求めるので、付録をバイトのまま `docs/research/evidence/m5b-cm/appendix.md` に、`COPYING` を `docs/research/evidence/m5b-cm/COPYING.wayland-protocols` に写した(sha256 は上と同じ)。`docs/research/evidence/` は SPDX の検査の外(`scripts/check-spdx.sh`)。GPL のコードでないので ADR-001 決定 2 に当たらない。
- **XML と crate の写し**: 計画の `CM:` の行は crate の wayland-protocols 0.32.13 の XML(sha256 `18a2678e3352c3be3fbeed20005d48852b7235d0d78f08b9c987a0b8e91449f9`)を指す。取った XML との差は 3 行の綴りの直しだけ(:41 の文書の URL、:852「parameric」、:891「client client」)で、行の数は同じ 1756 行。だから計画の `CM:` の行番号はそのまま読める。バインディング(要求、事象、列挙の値、`since`、`deprecated-since`)は同じ。
- 付録が手に入らなかったときの止める点(m5b-plan 2.3)には当たらない。

## 2. 照らしの表

付録の節の順。「照らし」の列: **一致** は計画の文と同じ、**足す** は計画の試験に行を足す、**差** は計画の式と付録が違う(3 章で扱い、K の項で決める)、**仕様未確認** は付録に式がない。式そのものは写し(`docs/research/evidence/m5b-cm/appendix.md`)を読む。試験の名は案(K と Q の作業者が TDD で書く)。

| ID | 付録の項 | 中身(要約) | 計画の項 | 試験(層: 名の案) | 照らし |
|---|---|---|---|---|---|
| AP-1 | 「Transfer functions (normative)」 | 伝達関数の式は規範。`transfer_function` の列挙の名の付いた関数を、正規化した electrical の `E` と optical の `L` の間で定める(CM:267-268 は付録へ送る) | K1(CPU の参照が仕様。3 の 2) | L0: K1 の試験の各行が付録の節を名指す | 一致 |
| AP-2 | 記号 `L` | 想定の視聴環境での画面の輝度(cd/m²)。基準の輝度(reference)を環境の代わりにするので、その基準の文脈で読む | K3 の `SignalLuminance` と基準の白の錨(3 の 5、4.5) | L0: `signal_luminance_is_read_against_the_reference_white`(4.5 の表の基準 80 / 100 / 203) | 一致 |
| AP-3 | 記号 `L_W`、`L_B` | `L_W` = 主の色の量の最大(ピークの白)、`L_B` = 最小(黒)。`set_luminances` の `max_lum`、`min_lum`(CM:1216-1240。この値は表示の最小の発光を含む)と既定の表 | K3(`black_nits` = `L_B`、`unit_nits` = `L_W`)、Q2(`set_luminances` と名の伝達関数の既定の補い) | L0: K3 の既定の表(一般 0.2/80/80、bt1886 0.01/100/100、PQ 0.005/10000/203)。L2: `set_luminances_reach_the_description`(Q2。PQ は max = min + 10000) | 一致 |
| AP-4 | `bt1886` の式 | `L = a·max(E + b, 0)^γ`、`γ = 2.4`、`a = (L_W^(1/γ) − L_B^(1/γ))^γ`、`b = L_B^(1/γ) / (L_W^(1/γ) − L_B^(1/γ))`(ITU-R BT.1886) | K1(bt1886。Lw、Lb つき)、4.5 の表 | L0: `bt1886_is_the_appendix_formula`: 既定で E = 0 → `L_B`(0.01)、E = 1 → `L_W`(100)、ほかの組(Lb 0.1、Lw 200)で同じ 2 点と E = 0.5 の手の値 | 一致 |
| AP-5 | `bt1886` の注 | limited range の量子化では `E < 0` と `E > 1` がありうる(ITU-R BT.814 の校正) | K1(`sanitize` の規則、PR-08) | L0: `bt1886_keeps_signals_beyond_the_unit_range`: 既定(Lb 0.01、Lw 100。b ≈ 0.02202)で E = −0.1(−b より下)は `max(E + b, 0)` が 0 で L = 0、E = −0.01 は 0 < L < `L_B`、E = 1.1 は `L_W` を越える。NaN と ±∞ は 0 | 足す(計画は PQ の定義域のほか clamp しないとだけ書く。bt1886 の範囲外の行を K1 の表に足す) |
| AP-6 | `compound_power_2_4` の式 | IEC 61966-2-1 の区分の式(`E < 0.04045` で `E/12.92`、それ以上で `((E + 0.055)/1.055)^2.4`)。Khronos Data Format 1.4.0 の 13.3 のとおりで、**単位の範囲 [0, 1] に限る** | K1、3 の 4、12 の 12(推論の (a) を付録で確かめる) | L0: `compound_power_2_4_is_the_iec_piecewise_function`: 4.5 の手の値(0.04045 → 0.0031308、0.5 → 0.21404)、区切りの両側の連続、E < 0 と E > 1 の扱い(下の差 2) | 一致(3 の 4 の推論は付録で確かめた: 規格の区分の sRGB で decode する)。定義域は差 2 |
| AP-7 | `compound_power_2_4` の光 | `L = (L_W − L_B)·O + L_B` | K3、K4(4.5 の手順の 4) | L0: 下の差 1 の表 | 差 1 |
| AP-8 | `gamma22` の式 | `O = E^2.2`、**0 ≤ E ≤ 1** | K1、K4、3 の 4(タグのない内容と v1 の `srgb` も gamma 2.2) | L0: `gamma22_decodes_the_unit_range_as_the_appendix`(E = 0.5 → 0.21764)。範囲外は差 2 | 一致(単位の範囲の中)。範囲外は差 2 |
| AP-9 | `gamma22` の光 | `L = (L_W − L_B)·O + L_B` | K3、K4 | 差 1 の表 | 差 1 |
| AP-10 | `gamma28` | `O = E^2.8`(0 ≤ E ≤ 1)、`L = (L_W − L_B)·O + L_B` | Q1(4.4: 広告しない)、Q2(広告しない名は `invalid_tf`。CM:1126-1137) | L0: `gamma28_is_not_advertised`(Q1 の版の表)。L2: `an_unadvertised_tf_is_invalid_tf`(Q2。gamma28 と下の仕様未確認の名で) | 一致(使わない。式は付録にあるので、後で広告するなら K1 に足すだけ) |
| AP-11 | `ext_linear` の式 | `O = E`、**すべての実数** | K1(有限の負と 1 越えを保つ。PR-08)、4.5 | L0: `ext_linear_keeps_every_finite_value`(4.5 の V = −0.5 → −0.5、V = 1 → 1.0、大きな値) | 一致 |
| AP-12 | `ext_linear` の光 | `L = (L_W − L_B)·O + L_B` | K3、K4。Windows-scRGB は XML の別の記述(CM:484-502: 0.0 = 0 cd/m²、1.0 = 80 cd/m²、基準の白 2.5375 = 203)で、`L_B` = 0 なので差 1 に当たらない | 差 1 の表。L0: `windows_scrgb_is_not_the_general_ext_linear`(K3。1.0 → 0.3941、2.5375 → 1.0) | 差 1(一般の ext_linear)。scRGB は一致 |
| AP-13 | `st2084_pq` の定数 | `m1 = 2610/16384`、`m2 = 128·2523/4096 = 78.84375`、`c1 = c3 − c2 + 1 = 3424/4096`、`c2 = 32·2413/4096`、`c3 = 32·2392/4096` | K1(既にある `KCO/transfer.rs:5-9` の定数と同じ値。2 進で正確) | L0: `the_pq_constants_are_the_appendix_values`(付録の小数の値と完全一致) | 一致 |
| AP-14 | `st2084_pq` の EOTF | `O = (max(E^(1/m2) − c1, 0) / (c2 − c3·E^(1/m2)))^(1/m1)`、0 ≤ E ≤ 1 | K1(`TransferFunction::Pq::decode` は [0, 1] に clamp してこの式。`KCO/transfer.rs:43-49`) | L0: 今の PQ の試験と、ST 2084 の表の値の行(K1) | 一致 |
| AP-15 | `st2084_pq` の逆 | `E = ((c1 + c2·O^m1)/(1 + c3·O^m1))^m2`、0 ≤ O ≤ 1 | 出力の encode(今の `EncodePlan` の PQ。`KCO/transfer.rs:31-37`)、D2 | L0: 今の encode の試験(4.5 の手の値: `sdr_white` 80 / 203 / 300 で 1.0 → 0.48586 / 0.58069 / 0.62186) | 一致 |
| AP-16 | `st2084_pq` の光 | `L = 10000 cd/m²·O + L_B`。XML は min と max の差がおよそ 10000 であることを求め(CM:352-366)、`set_luminances` の PQ は `max_lum` を無視して `min_lum + 10000`(CM:1230-1232) | K3(3 の 5 の `set_luminances` の PQ は max = min + 10000)、4.5 の PQ の行 | 差 1 の表。L0: `pq_luminance_is_offset_by_the_minimum` | 差 1(4.5 の行は「EOTF × 10000」で `+ L_B` がない) |
| AP-17 | 参照 | ITU-R BT.1886、BT.814、BT.2100、Khronos Data Format 1.4.0、glossary の electrical と optical | K1 の手の値の出どころ | — | 一致(K1 の L0 は規格の値と手で計算した値で別に確かめる。3 の 2、PR-23) |

### 付録にないもの(XML の列挙にだけある名)

付録は 6 つの関数(bt1886、compound_power_2_4、gamma22、gamma28、ext_linear、st2084_pq)だけを定める。XML の列挙(CM:261-394)のほかの名は、付録に式がない。

| 名 | XML | 計画での扱い | 照らし |
|---|---|---|---|
| `srgb`(deprecated-since 2) | IEC 61966-2-1 sRGB。曖昧さの注(映像と CG は gamma22、ICC の印刷は compound_power_2_4) | v1 でだけ広告し、純粋な gamma 2.2 で decode する(3 の 4、4.4、12 の 13、設計書 §6.6) | **仕様未確認**(付録に式がない。XML の目安の文に沿う kokeWM の選び。S10 の s10-mpv で見る) |
| `ext_srgb`(deprecated-since 2) | IEC 61966-2-1 sYCC | 広告しない(4.4) | 仕様未確認(使わない) |
| `st240`、`log_100`、`log_316`、`xvycc`、`st428` | 規格の名だけ | 広告しない(4.4。設計書 §6.6 の一覧にない) | 仕様未確認(使わない。Q2 の `invalid_tf` の試験に入れる) |
| `hlg` | ARIB STD-B67、BT.2100 の HLG。既定の輝度 0.005 / 1000 / 203 | 広告しない(v1 の外。1.2 の 7) | 仕様未確認(使わない) |
| `windows_scrgb`、`windows_bt2100`(作り手の名) | XML の作り手の説明(CM:474-502、:601-620)が定める | K3 の決まった組(4.5 の表) | 付録の外。XML のとおり(AP-12 の注) |

## 3. 計画との差

- 統合の注(2026-10-16、M5b の始めの統合。judgment-log 39.2 の J-2337): この表は b30f920 の上で、波 0 の ADR-029 の草案(決定 5、6)と m5b-tables 4.5.1 を見ずに書いた。差 1 の推奨は m5b-tables 4.5.1 の読み B(J-2290)と同じ形で、ADR-029 決定 5(`L_B = 0` で評価、J-2267)と違う。差 2 の推奨(タグの gamma22 と gamma28 を clamp)は ADR-029 決定 6(gamma22 を符号つきで延ばす、J-2268)と違い、compound_power_2_4 の clamp は同じ。どちらも消さず、ADR-029 の頭書きの統合の注 (1)、(4)、(5) として CP-M5b-0 で決める(下の 4 章の「K3、K1 の最初の項目で決める」より前)。
- **CP-M5b-0 の注(2026-10-16。計画の確定。judgment-log 40 章、`docs/design/cp-m5b-0-review.md`)**: **差 1 は推奨のとおり決めた**(J-2346): 付録の `L` をそのまま使い、`rel = (L − L_B)/(L_ref − L_B)`(m5b-tables 4.5.1 の読み B。ADR-029 決定 5 を改めた)。黒点の補償は perceptual の合成の方針として明記する。出力の側は「今の encode のまま」で、それが B の逆になるよう HDR の出力の記述の主の輝度を 0 / 10000 / `sdr_white` にした(パネルの min は target。J-2347)。SDR の出力(gamma22、0.2 / 基準 / 基準)は `L_W = L_ref` なのでそのまま逆。**差 2 は推奨を採らなかった**(J-2348): 付録の定義域は範囲の外を「未定義」と言うだけで clamp を求めない(CM:752-754)。タグの gamma22 と v1 の srgb は符号つきの延ばしを実装の選びとして保つ。下の「差が出るのは FP16 のバッファだけ」は誤りで、UNORM でも electrical の premultiplied の `rgb / a` は 1 を越えうる(`rgb = 0.8、a = 0.5` で 1.6)ので、clamp するとタグの UNORM の恒等も崩れる。gamma28 は広告しないので `invalid_tf`。compound_power_2_4 と PQ は clamp、bt1886 は `E` を先に clamp せず `max(E + b, 0)` を評価する(AP-5 の行の試験はそのまま。読み B で `E` = −0.01 の rel は −7.66e-05)。非有限は新しい色の変換の入口で 0。

### 差 1: 光の式の黒の水準(AP-7、AP-9、AP-12、AP-16)

- 付録は、bt1886 のほかの伝達関数でも、光を `L = (L_W − L_B)·O + L_B`(PQ は `10000·O + L_B`)と、黒の水準 `L_B` を足して定める。XML の `set_luminances` も「値は表示の最小の発光を含む」と言う。
- 計画の 4.5 の表は、gamma22、compound_power_2_4、一般の ext_linear を `O × max / ref`、PQ を「EOTF × 10000 / ref」と書き、`L_B` を落とす(3 の 5「v1 は黒の水準を合わせない」、11 章「黒の水準の適応」)。ところが bt1886 の行だけは付録の式のまま(`L(0) = L_B` で、V = 0 → 1e-4)で、**計画の中で黒の扱いがそろっていない**。
- 付録の `L` をそのまま基準の白で割ると、既定の gamma22(0.2 / 80 / 80)の黒が 0.0025(ブレンド空間の gamma 2.2 で 0.066、8 ビットで約 17)に浮き、恒等の規則(タグのある既定の gamma22 は恒等。2.1 の 4、3 の 15)が崩れる。
- **K3 への推奨**(推論。K3 と CP-M5b-1 で決める): 付録の `L` を使い、ブレンド空間の値を `rel = (L − L_B) / (L_ref − L_B)`(`L_ref` は記述の基準の白)にする。これは黒の点の補償で、どの伝達関数でも黒が 0、基準の白が 1.0 になり、既定の gamma22 では `rel = O`(恒等のまま)。4.5 の手の値への影響: gamma22 の `set_luminances(0.2, 400, 200)` で V = 1 → 2.001(計画の 2.0)、bt1886 の V = 0 → 0(計画の 1e-4)、PQ の 203 cd/m² → 1.0(変わらない)、ext_linear の V = −0.5 → −0.5(変わらない)。K3 はこの式か計画の式かを決め、4.5 の表と ADR-029 に付録との関係を書く。決め方の試験: L0 `black_is_zero_and_reference_white_is_one_for_every_tf`(伝達関数ごとの表)。
- 出力の側(encode)は今のまま(SDR は符号つき gamma 2.2、HDR はブレンドの 1.0 = `sdr_white` で PQ)。出力の記述の `L_B`(4.3 の表の SDR の min 0.2、HDR の PQ の 0.005)を encode に入れるかも同じ K3 の決めに含める。

### 差 2: gamma22、gamma28、compound_power_2_4 の定義域(AP-6、AP-8、AP-10)

- 付録は 3 つを単位の範囲 [0, 1] だけで定める(ext_linear はすべての実数、bt1886 は範囲外がありうる、PQ は [0, 1])。
- 計画の 4.5 の表は、タグの gamma22 の decode を「符号つき `V^2.2`」と書く(ブレンド空間の gamma 2.2 と同じ形)。8 ビットと 10 ビットの UNORM のバッファでは E が [0, 1] の外に出ないので差はない。差が出るのは FP16 のバッファ(D4)に gamma22 か compound_power_2_4 のタグを付けたときだけ。
- **K1 への推奨**(推論): タグの gamma22、gamma28、compound_power_2_4 の decode は E を [0, 1] に clamp する(付録の定義域。`sanitize` の後)。タグのない内容(ブレンド空間の符号つき gamma 2.2。ADR-004)はこの規則の外。恒等の判定(4.5)は UNORM の形式のときだけ gamma22 を恒等にし、FP16 の gamma22 のタグは decode を通す(K4 の恒等の表に行を足す)。

### 差の外で確かめたこと

- 3 の 4 の推論(compound_power_2_4 は規格の区分の sRGB で decode し、ブレンド空間の gamma 2.2 に encode し直す)は、付録が compound_power_2_4 を IEC 61966-2-1 の区分の式と定めるので確かめられた(12 の 12 の (a))。暗部の (b) との差は S10 の s10-mpv で見る(計画のまま)。
- PQ の定数と式は koke-color の今の実装(`KCO/transfer.rs`)と同じ。PQ の `set_luminances` の max = min + 10000(3 の 5)は付録の `10000·O + L_B` と XML の文に合う。
- 計画の 4.5 の手の値(compound の 0.04045 → 0.0031308、0.5 → 0.21404、bt1886 の V = 0 → 1e-4(付録の `L` の割り算で)、V = 1 → 1.0)は付録の式で計算し直して合った。

## 4. この表の使い方

- K1–K4、Q2 の作業者は、自分の項の行の試験を TDD で書き、試験の注に AP の ID を書く。
- 差 1 と差 2 は K3、K1 の最初の項目で決め、決めたものを m5b-plan 4.5 の表に日付つきの注で書き、judgment-log に記録する(CP-M5b-1 の観点「記述の検査と輝度の表と付録の照らし」)。注(2026-10-16、CP-M5b-0): どちらも CP-M5b-0 で決めた(3 章の CP-M5b-0 の注)。K1 と K3 はその決めを試験にする(規範の EOTF の絶対の光と、読み B の相対の値を別々に固める)。
- 注(2026-10-16、M5b の波 1 の作業者 K123。K1–K3): 表の行の試験を `crates/koke-color/tests/` に書いた(試験の注に AP の ID)。AP-1、AP-17 は `transfer.rs` の K1 の節の頭と `goldens.py` の出どころ、AP-2 `signal_luminance_is_read_against_the_reference_white`、AP-3 `description.rs` の `defaults_follow_the_named_tf`(L2 の `set_luminances_reach_the_description` は Q2)、AP-4 `bt1886_is_the_appendix_formula` と `goldens.rs` の `bt1886_reference_values`、AP-5 `bt1886_keeps_signals_beyond_the_unit_range`、AP-6、AP-7 `compound_power_2_4_is_the_iec_piecewise_function` と `compound_power_2_4_reference_values`、AP-8、AP-9 `gamma22_decodes_the_unit_range_as_the_appendix` と `gamma22_reference_values`、AP-11、AP-12 `ext_linear_keeps_every_finite_value`、`ext_linear_reference_values`、`description.rs` の `windows_scrgb_is_not_the_general_ext_linear`、AP-13 `src/transfer.rs` の単体の試験 `the_pq_constants_are_the_appendix_values`、AP-14、AP-16 `pq_luminance_is_offset_by_the_minimum` と `pq_light_reference_values`、差 1 `black_is_zero_and_reference_white_is_one_for_every_tf`。AP-10(gamma28)は `Tf` に入れず(広告しない)、`invalid_tf` の試験は Q1、Q2。AP-15(出力の encode)は今の `goldens.rs` と `description.rs` の `the_hdr_output_encode_inverts_reading_b`(80 / 203 / 300 cd/m² の白が読み B で 1.0)。判断は judgment-log 42.1。
- 付録の新しい版(wayland-protocols の後のコミット)を取ったときは、この表の 1 の sha256 と比べ、変わった節だけを照らし直す。
