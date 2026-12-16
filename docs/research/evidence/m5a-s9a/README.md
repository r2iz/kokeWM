<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# S9a の記録(M5a の始めの TTY の確かめ、2026-10-22)

m5a-plan 7.1 の S9a。ユーザーが VT3 で回し、エージェントは始めから終わりまで何も回していない。手順書は `target/m5a/s9a/procedure.md`(git の外。2026-10-16 の版)。

## 回した環境

| 項 | 値 |
|---|---|
| 日時 | 2026-10-22 22:20(s9a-info)–22:26(s9a-probe の終わり)JST |
| kernel | 7.3.0-2-cachyos-bore(2026-10-19 の更新と再起動の後。S8、S9 の門の記録の kernel と違う) |
| mesa / vulkan-intel | 26.2.5-1 |
| 探り | `target/m5a/s9a/bin/kms-probe`、sha256 `003616abd2eaed009a57299dea70b34434f58f19202d3ff080059373c9c8eb40`(K0R の直しの後の版。手順書と一致) |
| SysRq | `/proc/sys/kernel/sysrq` = 1 |
| s9a-baseline | 回していない(エージェントが「要る」と言わなかった) |

## ファイル

- `drm_info.json`: s9a-info(`drm_info -j`。読むだけ)。
- `k0/k0.json`、`k0/summary.txt`、`k0/k0.log`: s9a-probe の結果(探りが書いたまま)。

## 結果

**K0 の合格の線: PASS**(seat、止めた間の呼び出しなし、戻った、戻した、何も残らない)。終わりは `end: completed`。

| 段 | 結果 | ユーザーが見たこと |
|---|---|---|
| target | DP-2(connector 526、CRTC 272)。始めのモードは **1920×1080@120**、始めの VRR_ENABLED は 1 | Wayfire は 4K。VT を切り替えたときにコンソールがこのモードにしたとみられる(下の 1) |
| vrr | capable、非 modeset の TEST 可、modeset の TEST 可、本物の切り替えは 6 回とも非 modeset で通った。vrr=1 の区間はフリップの 100 % が 16.67 ms ± 1 ms(内容の 60 fps)、vrr=0 の区間は 82–90 %(120 Hz の格子)。切り替えの隙間は 16.7 / 8.3 ms、黒の印なし | 青緑(VRR 入り)で OSD 60 Hz、灰(切り)で 120 Hz。切り替えで黒くならない |
| cursor | プレーン 265、SIZE_HINTS 64 / 128 / 256。3 つとも TEST と本物の commit が通った | 3 つの大きさで枠と 4 色の並びが正しい。OSD 48 Hz |
| primary | XR24 と XR30 の linear と tiled の非 modeset の TEST が通った | — |
| overlay | プレーン 185、215、245、255 で XR24 と AR24(等倍と 2 倍)は全部通った。NV12(能力の記録だけ)は 185 と 215 で通り、245 と 255 は EINVAL | — |
| device | 3 出力の装置全体の TEST: linear、tiled、tiled+CCS が通った | — |
| vt-roundtrip | 1 回止めた。止めた間の KMS の呼び出しは 0、戻った | Wayfire へ行けて、紫に戻れた |
| done / 戻し | 戻しの要求は先の TEST が通り、読み戻しも一致。FB 34 / 34、blob 7 / 7 を消し、残りなし | OSD 48 Hz。終わった後に VT3 の文字の画面と Wayfire の画面が正常に戻った |

## 読み取ったこと(M5a の R と S9 へ)

1. **始めの状態は Wayfire のでなくコンソールのもの**: VT3 へ切り替えると、kernel のコンソールが DP-2 を 1920×1080@120 にした(ユーザーによれば Wayfire は 4K)。VRR_ENABLED は Wayfire の 1 のまま残った。そのため探りの VRR の段は始めの区間が vrr=1(青緑)で始まり、手順書の「始めの灰 10 秒」は当たらなかった(手順書の書き方の誤り。結果には効かない)。cursor と done の段の 48 Hz は、VRR が入ったままの静止の絵でパネルが下限まで下がったため。**4K 144 Hz の構成は S9a では試していない**。kokeWM が自分のモードを決める S7a と S9-1 の s9-check で確かめる。
2. **VRR**: DP-2 の VRR は非 modeset で切り替えられる(P2 と V2 の前提が実機で成り立った。1080p120 の上で)。範囲の下限は 48 Hz。
3. **カーソルプレーン**: 64、128、256 の ARGB8888 が載る(C1 の前提)。
4. **overlay の NV12**: 4 枚の overlay のうち NV12 を受けるのは 185 と 215 だけ。D5 と M5b の W5 の overlay の候補は、Smithay の TEST で断られて合成に戻るので正しさには効かないが、NV12 の窓はこの 2 枚にしか載らない(S9-1 の s9-scanout と S10 の s10-yuv で数を見る)。
5. **10 ビットの primary と CCS**: XR30 の primary と tiled+CCS の装置全体の TEST が通る。
6. **K0R-4、K0R-5、K0R-7、K0R-8**(cp-m5a-2-review。S9a の結果しだいとしていた): どれも起きなかった(始めの FB は往復を越えて残り、戻しは読み戻しまで一致し、止めた間の呼び出しは 0)。探りは使い終わったので直さない(judgment-log 57 章)。
