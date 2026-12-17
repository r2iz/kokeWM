<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# color-management-v1 の伝達関数とテスト

[Wayland の仕様付録](evidence/m5b-cm/appendix.md)と [koke-color の実装](../../crates/koke-color/src/transfer.rs)を照合する。表の AP 番号は [Rust のテスト](../../crates/koke-color/tests/)からも参照している。

## 1. 参照した仕様

2026-10-16 に `https://gitlab.freedesktop.org/wayland/wayland-protocols.git` のコミット `35d9638cf0c3f0bbf0c42996580a284f3d8ce564` から取得した。

| リポジトリ内のファイル | sha256 |
|---|---|
| `staging/color-management/appendix.md`(144 行) | `3303f31b6d5862968db3e24f61dbbfa855413df0ba601f9b80bb6a44303ce169` |
| `staging/color-management/color-management-v1.xml`(1756 行) | `afa46ce15b135cce09cb46e0fbe9469914f5f9819cb938662c3cea370bd825ca` |
| `COPYING` | `f1a2b233e8a9a71c40f4aa885be08a0842ac85bb8588703c1dd7e6e6502e3124` |

付録のライセンスは MIT。著作権表示は `SPDX-FileCopyrightText: 2025 Collabora, Ltd.`。付録の原文と[ライセンス全文](evidence/m5b-cm/COPYING.wayland-protocols)を一緒に収録している。

`CM:` の行番号は wayland-protocols 0.32.13 の XML を指す。SHA-256 は `18a2678e3352c3be3fbeed20005d48852b7235d0d78f08b9c987a0b8e91449f9`。上の XML との違いは 41、852、891 行目の表記だけで、行番号とバインディングは共通。

## 2. 仕様とテストの対応

テスト名は計画時のものを含む。表の「差 1」「差 2」は 3 章にまとめた。

| ID | 付録の項 | 定義 | 計画 | テスト | 照合結果 |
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
| AP-10 | `gamma28` | `O = E^2.8`(0 ≤ E ≤ 1)、`L = (L_W − L_B)·O + L_B` | Q1(4.4: クライアントに通知しない)、Q2(クライアントに通知しない名は `invalid_tf`。CM:1126-1137) | L0: `gamma28_is_not_advertised`(Q1 の版の表)。L2: `an_unadvertised_tf_is_invalid_tf`(Q2。gamma28 と下の仕様未確認の名で) | 一致(使わない。式は付録にあるので、後で広告するなら K1 に足すだけ) |
| AP-11 | `ext_linear` の式 | `O = E`、**すべての実数** | K1(有限の負と 1 越えを保つ。PR-08)、4.5 | L0: `ext_linear_keeps_every_finite_value`(4.5 の V = −0.5 → −0.5、V = 1 → 1.0、大きな値) | 一致 |
| AP-12 | `ext_linear` の光 | `L = (L_W − L_B)·O + L_B` | K3、K4。Windows-scRGB は XML の別の記述(CM:484-502: 0.0 = 0 cd/m²、1.0 = 80 cd/m²、基準の白 2.5375 = 203)で、`L_B` = 0 なので差 1 に当たらない | 差 1 の表。L0: `windows_scrgb_is_not_the_general_ext_linear`(K3。1.0 → 0.3941、2.5375 → 1.0) | 差 1(一般の ext_linear)。scRGB は一致 |
| AP-13 | `st2084_pq` の定数 | `m1 = 2610/16384`、`m2 = 128·2523/4096 = 78.84375`、`c1 = c3 − c2 + 1 = 3424/4096`、`c2 = 32·2413/4096`、`c3 = 32·2392/4096` | K1(既にある `KCO/transfer.rs:5-9` の定数と同じ値。2 進で正確) | L0: `the_pq_constants_are_the_appendix_values`(付録の小数の値と完全一致) | 一致 |
| AP-14 | `st2084_pq` の EOTF | `O = (max(E^(1/m2) − c1, 0) / (c2 − c3·E^(1/m2)))^(1/m1)`、0 ≤ E ≤ 1 | K1(`TransferFunction::Pq::decode` は [0, 1] に clamp してこの式。`KCO/transfer.rs:43-49`) | L0: 今の PQ の試験と、ST 2084 の表の値の行(K1) | 一致 |
| AP-15 | `st2084_pq` の逆 | `E = ((c1 + c2·O^m1)/(1 + c3·O^m1))^m2`、0 ≤ O ≤ 1 | 出力の encode(今の `EncodePlan` の PQ。`KCO/transfer.rs:31-37`)、D2 | L0: 今の encode の試験(4.5 の手の値: `sdr_white` 80 / 203 / 300 で 1.0 → 0.48586 / 0.58069 / 0.62186) | 一致 |
| AP-16 | `st2084_pq` の光 | `L = 10000 cd/m²·O + L_B`。XML は min と max の差がおよそ 10000 であることを求め(CM:352-366)、`set_luminances` の PQ は `max_lum` を無視して `min_lum + 10000`(CM:1230-1232) | K3(3 の 5 の `set_luminances` の PQ は max = min + 10000)、4.5 の PQ の行 | 差 1 の表。L0: `pq_luminance_is_offset_by_the_minimum` | 差 1(4.5 の行は「EOTF × 10000」で `+ L_B` がない) |
| AP-17 | 参照 | ITU-R BT.1886、BT.814、BT.2100、Khronos Data Format 1.4.0、glossary の electrical と optical | K1 の手の値の出どころ | — | 一致(K1 の L0 は規格の値と手で計算した値で別に確かめる。3 の 2、PR-23) |

### XML だけに定義がある項目

付録は 6 つの関数(bt1886、compound_power_2_4、gamma22、gamma28、ext_linear、st2084_pq)だけを定める。XML の列挙(CM:261-394)のほかの名は、付録に式がない。

| 名 | XML | 計画での扱い | 照合結果 |
|---|---|---|---|
| `srgb`(deprecated-since 2) | IEC 61966-2-1 sRGB。曖昧さの注(映像と CG は gamma22、ICC の印刷は compound_power_2_4) | v1 でだけ広告し、純粋な gamma 2.2 で decode する(3 の 4、4.4、12 の 13、設計書 §6.6) | **仕様未確認**(付録に式がない。XML の目安の文に沿う kokeWM の選び。S10 の s10-mpv で見る) |
| `ext_srgb`(deprecated-since 2) | IEC 61966-2-1 sYCC | クライアントに通知しない(4.4) | 仕様未確認(使わない) |
| `st240`、`log_100`、`log_316`、`xvycc`、`st428` | 規格の名だけ | クライアントに通知しない(4.4。設計書 §6.6 の一覧にない) | 仕様未確認(使わない。Q2 の `invalid_tf` の試験に入れる) |
| `hlg` | ARIB STD-B67、BT.2100 の HLG。既定の輝度 0.005 / 1000 / 203 | クライアントに通知しない(v1 の外。1.2 の 7) | 仕様未確認(使わない) |
| `windows_scrgb`、`windows_bt2100`(作り手の名) | XML の作り手の説明(CM:474-502、:601-620)が定める | K3 の決まった組(4.5 の表) | 付録の外。XML のとおり(AP-12 の注) |


## 3. 仕様に対する実装上の判断

### 差 1　黒点補正

AP-7、AP-9、AP-12、AP-16 では付録の輝度 `L` を使い、合成前に `rel = (L − L_B)/(L_ref − L_B)` で正規化する。黒が 0、基準白が 1.0 になる。[ADR-029](../adr/0029-color-management-and-hdr-clients.md) の決定 5 と J-2346 を参照。

HDR 出力の記述では最小輝度を 0、最大輝度を 10000、基準白を `sdr_white` とする。パネルの最小輝度はターゲット側の値として扱う。SDR 出力では `L_W = L_ref` のためエンコード処理を変える必要はない。

### 差 2　信号が定義域を外れた場合

付録は範囲外の値を未定義とし、クランプを要求しない。UNORM でもアルファ乗算済みの色を元に戻すと 1 を超えることがある。たとえば `rgb = 0.8`、`a = 0.5` では `rgb / a = 1.6` になる。

- タグ付きの `gamma22` と v1 の `srgb` は符号を保って範囲外へ拡張する。
- `gamma28` はサポート対象外で、指定すると `invalid_tf` になる。
- `compound_power_2_4` と PQ は入力を [0, 1] にクランプする。
- `bt1886` は入力をクランプせずに `max(E + b, 0)` を評価する。
- 非有限値は色変換の入口で 0 に置き換える。

## 4. 仕様を更新するとき

1 章の SHA-256 と比較し、変更があった節を再確認する。対応するテストを探すには [伝達関数のテスト](../../crates/koke-color/tests/transfer.rs) と [参照値の生成コード](../../crates/koke-color/tests/goldens.py) で AP 番号を検索する。
