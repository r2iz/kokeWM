# S4: M1b の実機のセッション(M1b 段階 4、2026-10-03)

ユーザーが VT3 のログインから `scripts/tty-run.sh s4-sdr` と `s4-hdr` を実行した(Wayfire は VT2 のまま。00:49–01:01 JST)。被験体は debug ビルド、ビルドの ID は `7fea22bf5c75-e3b0c44298fc-e3b0c44298fc`(コミット 7fea22b = CP-M1b の候補そのもの。G6 で `target/tty-subject` を作り、S4 が終わるまで木を変えなかった)。目的は計画(`docs/design/m1b-plan.md`)7 章の 8 つの実行で、2.2 の G-R4 と、2.1 の完了条件 1(分割描画)と 3(HDR の実機)を実機で確かめること。判定は計画の 14 章。

| 実行 | 内容 | 終了コード | tty_report | 主な数 |
|---|---|---|---|---|
| `20261003-004921-split` | vkcube、静止の反転(300,200 の 600x400)と動く反転(256x256)、`--validation fatal`、60 秒 | 0 | **FAIL**(取りこぼしの 1 行だけ) | 取りこぼし 42 / 3552、`validation_errors=0` |
| `20261003-005027-delay` | vkcube、`--debug-gpu-delay 25`、20 秒(判定に入らない) | 0 | PASS | commit からフリップまで 32.9–37.1 ms、`gpu_done=0` は 0 |
| `20261003-005112-hdr-pattern` | HDR で起動、模様、カーソル、vkcube、180 秒 | 0 | PASS | 取りこぼし 0 / 10793、XR30 |
| `20261003-005419-hdr-toggle` | SDR で起動、模様、20・40・60 秒で切り替え、80 秒 | 0 | PASS | 切り替え 3 回(141–185 ms)、最初のフレームはどれもふつうのフリップ |
| `20261003-005548-hdr-rollback` | 10・25 秒で切り替え、2 回目の最初のフレームとそのやり直しを注入で断る、40 秒 | 0 | PASS(S4 の直後の tty_report では FAIL。下の「hdr-rollback」) | ロールバックして HDR に戻った(271 ms) |
| `20261003-005651-hdr-roundtrip` | HDR で起動、Wayfire との VT 往復 3 回 | 0 | PASS | resume ごとに HDR を書き直し、`census after resume` は 3 回とも `[]` |
| `20261003-010018-leftover-make` | HDR で起動、10 秒で KILL | 137 | PASS | 戻しの行なし(設計どおり) |
| `20261003-010037-leftover-start` | SDR で 10 秒 | 0 | PASS | 開始が max bpc 10 の残骸を見つけ、SDR を書いた |

- tty_report: S4 の直後(7fea22b の tty_report)は 6 PASS、2 FAIL(split と hdr-rollback。`logs/s4-report.log`)。hdr-rollback の FAIL は tty_report の期待の誤りだった(下)。直した tty_report(統合前の作業者の worktree。7fea22b に `crates/kokewm/tests/e2e/tty_report.rs` と `tty_report/color.rs` の変更)で 8 つを読み直すと 7 PASS、1 FAIL(split の取りこぼしだけ。`logs/s4-report-oracle-fix.log`)。変わったのは hdr-rollback の判定と modeset の行だけ。各実行の `report.txt` はこの読み直しの出力(2026-10-03 15:22)。
- 解析: 統合担当が tty_report を回し、作業者 2 人(split の取りこぼしの調べ、tty_report の直し)に任せ、レビュー役 1 人が両方を確かめた。この README の数字は、ファイルから写したか、`stats.log` から計算し直したもの。`stats.log` からの p50 / p99 は modeset のフレームを除き、線形補間で求めた(tty_report や作業者の数と、小数の末尾が違うことがある)。
- `kokewm.log` の時刻は UTC(15:49Z = 00:49 JST)。「最初のフリップから」の秒は `stats.log` の seq 1 の `t_frame_done` から数えた。

## ファイル

- `runs.tar.xz`(一覧は `tar -tJf runs.tar.xz`、1 つを読むには `tar -xJOf runs.tar.xz <パス>`)
  - `20261003-*/`: 8 つの実行のディレクトリ。`cmd.txt`(kokewm の argv と環境の変数)、`start.txt`、`kokewm.log`、`stats.log`(フレームごとの行)、`summary.txt`(tty-run.sh の要約)、`report.txt`(上の読み直し)、`hotplug.log`(カーネルの DRM の uevent)、`kernel.log`、`desktop.log`(VT2 のデスクトップのログ。hdr-roundtrip のほかは空)、`state-before.txt` / `state-after.txt` / `state-after-first.txt`(VT とコネクタ)、`session-*.txt`(portal と gvfs)、`stdout.log`、`exit-code`。`env.txt`、スクリプトの写し、`rt/`、pid、空の `dbus.log` と `cleanup.txt` は除いた。
  - `logs/s4-report.log`: S4 の直後の tty_report(7fea22b)の出力。
  - `logs/s4-report-oracle-fix.log`: 直した tty_report での読み直し。
  - `logs/handoff-read.txt`: S4 の後の DP-2 の読み(下の「Wayfire への引き継ぎ」)。
  - `logs/g6-measure-split.log`: G6 の G-R3 の計測(`measure_split_4k`)。
  - `logs/split-measure.log`: S4 の後の split の L3 の計測(`measure_split_render_to_commit_4k`。下)。
- 私的なデータは確かめた: パスのユーザー名(`user`)、ホスト名、モニタの名前とシリアル(hdr-roundtrip の `desktop.log`)は、すでにコミットした S3b の証拠(`tty-s3b/runs.tar.xz`)にあるものと同じで、ほかにはない。
  2026-12-13 から、どちらのアーカイブでもホスト名とシリアルは伏せ、パスのホームは `~` にした(下の注)。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: journal の行の頭のホスト名(hdr-roundtrip の `desktop.log`、474 か所)は `host` に、モニタのシリアル(同じ `desktop.log`、3 か所)は EDID の fixtures と同じ形(`MASKEDSERIAL4`)に、ホームのディレクトリのパス(8 つの `cmd.txt` と 3 つのログ(`s4-report.log`、`s4-report-oracle-fix.log`、`g6-measure-split.log`)、39 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にした(メンバーの並びはもとから名前の順)。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。

## ユーザーの目視(2026-10-03、S4 の後に聞いた)

- s4-hdr の始めのモニタの HDR 設定の問いに yes と答えた(答えなければ組は始まらない)。
- HDR のどの実行でも、モニタの OSD が HDR を示した。
- hdr-roundtrip の 3 回の往復で、Wayfire の DP-2 は普通の SDR だった。
- split の反転は正しく見えた。split の 12 秒ごろのカクつきに気づいた(下の 40 回続けての取りこぼし)。
- おかしなことはなかった: 長い「信号なし」、広い所が強く光ること、hdr-restore の要る場面はなかった。
- 記録がないもの: G-B4 の表(ユーザーは覚えていない)。手順書の問い (ii)–(v)(PQ の段、203 の白、BT.2020 のパッチ、カーソルの縁)の個別の答え。

## 結果

**共通**(8 つとも)
- ビルドの ID は被験体と同じ。許可リストの外の WARN / ERROR 0、panic 0、needs_sync 0、IN_FENCE の implicit 0、`gpu_done=0` 0、カーネルの flip_done timed out / FIFO underrun / *ERROR* 0。実行の後の VT とコネクタ、portal と gvfs は前と同じ(leftover の 2 つは HDMI-A-2 の揺れを 4.7 秒と 3.1 秒待って同じになった)。
- 許可した WARN: Smithay の「Unable to become drm master」(実行ごとに 1)と「Failed to destroy old mode property blob」(消えた CRTC からの modeset ごとに 1。計 11)、hdr-rollback の kokeWM の「a step of the color switch failed; rolling back step="first_frame"」(1)、hdr-roundtrip の「activating the KMS device failed; retrying」(1。U2 と同じ EACCES のやり直し)。Smithay の「Mode-setting failed with buffer format」と「New screen configuration invalid!」、RC_CCS_CC を除いた求め直しの INFO は出なかった(`set_format` は毎回 RC_CCS_CC で通った)。
- スキャンアウトは SDR で XR24、HDR で XR30、どちらも `4_TILED_DG2_RC_CCS_CC`。
- 書いた HDR の色(INFO「hdr choice」と、書いた後の読み直しの「connector color」): Colorspace BT2020_RGB、HDR_OUTPUT_METADATA は EOTF ST2084、BT.2020 の原色、白 D65、マスタリング 1107 / 0.1064 cd/m²、MaxCLL 1107、MaxFALL 972、max bpc 10(計画 3 の EDID の値)。SDR は Default、メタデータなし、max bpc 8。どの切り替えも `link_status="good"`。
- VRR_ENABLED の読みは、Wayfire の直後(split の開始、hdr-roundtrip の resume)で true、kokeWM の後では false(Smithay が modeset で false を書く。計画 1.2)。
- hotplug: HDMI-A-2(コネクタ 544)の uevent が、最初のフリップの +8.2、+10.1–10.3、+10.8、+12.9–13.0 秒に 4 つ(hdr-roundtrip は resume のたびにまた 4 つで計 16)。S3b と同じ揺れ。

**split**(G-R4)
- FAIL は取りこぼしの 1 行だけ: 待たれていたフリップ 3552 回のうち 42 回が vblank を 1 つ飛ばした(1.18 %、目標 0、最大の歩み 2)。
- ほかは合格: `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=1 device=destroyed`(`--validation fatal` は core と同期の検証)、IN_FENCE は pending 3533、signaled 22、implicit 0、needs_sync 0、modeset は開始の 1 つ。
- 描画(描き始めから commit の戻り。modeset を除く 3553 フレーム): p50 7.9 ms、p99 17.2 ms、最大 19.3 ms。比べ: M1a の U2 の validation の実行(`20261001-193848-validation`。4 つのクライアント、validation fatal)は p50 2.29 ms、U2 の clients(validation なし)は 0.53 ms、S4 の hdr-pattern(validation なし)は 1.03 ms。
- 取りこぼしの場所: seq 698–737 の 40 回続けて(最初のフリップから 11.65–12.95 秒。描画はどれも 16.5–19.3 ms)と、1 回ずつの seq 2047(34.80 秒)、seq 3413(57.59 秒)。下の「split の取りこぼしの解析」。

**delay**(判定に入らない)
- 全フリップで `gpu_done=1`。IN_FENCE は pending 597、signaled 0、implicit 0。commit からフリップまで最小 32.9 ms、p50 33.3 ms、最大 37.1 ms(遅延の 25 ms 以上)。描画は p50 0.47 ms。
- 待たれていたフリップ 594 回のすべてが vblank を 1 つ飛ばした(30 fps。tty_report は注記)。VRR_ENABLED は false。崩れはなかった(ユーザー)。

**hdr-pattern**(G-R4、完了条件 3)
- 開始で最初の commit の前に HDR の色を書き、スキャンアウトは XR30。180 秒で submitted 10796。
- 取りこぼし 0 / 10793、needs_sync 0、IN_FENCE は pending 10223、signaled 573、implicit 0。`validation_errors=0`(validation の層のない実行で、数えるのは koke-gpu 自身の誤りだけ。計画 14 章の G6)。描画は p50 1.03 ms、p99 1.29 ms、最大 6.47 ms。commit の後の最も遅いフリップ 16.248 ms。
- 終了の戻し: `color restore ok`。読み直しは Default、メタデータなし、max bpc 8、VRR false、link good。
- 目視: OSD は HDR。

**hdr-toggle**(完了条件 3。ms は INFO「color switch done」から)

| 切り替え | 黒 | Apply | set_format | 最初のフレーム | 合計 |
|---|---|---|---|---|---|
| 1 SDR → HDR | 14.8 | 138.9 | 0.26 | flip、31.3 | 185.2 |
| 2 HDR → SDR | 3.3 | 123.5 | 0.24 | flip、14.7 | 141.7 |
| 3 SDR → HDR | 9.7 | 140.0 | 0.24 | flip、31.2 | 181.2 |

- どれも `rolled_back=false`、link good、VRR false。最初のフレームはどれもふつうのフリップで、KMS は断らなかった(全状態のやり直しの経路は通っていない)。
- 80 秒で HDR のまま終わり、終了でブロックする HDR → SDR の戻し(実機で初めて)が `color restore ok`(Default、メタデータなし、8、link good)。
- 模様は静止なので submitted 7(変わったときだけ描く)。目視: OSD は HDR を示した。

**hdr-rollback**(完了条件 3)

| 切り替え | 黒 | Apply | set_format | 最初のフレーム | ロールバックの Apply | 合計 |
|---|---|---|---|---|---|---|
| 1 SDR → HDR | 7.7 | 405.9 | 0.25 | flip、31.1 | — | 445.0 |
| 2 HDR → SDR | 12.7 | 124.1 | 0.22 | refused(注入) | 118.4 | 271.3 |

- 2 回目: SDR の Apply の後、最初のフレームを注入が断り(INFO「--debug-fail-hdr-first-frame: …」)、INFO「the first frame of the color switch was refused; presenting it again with the whole state」の後のやり直しも断り、WARN「rolling back step="first_frame"」。HDR の Apply(118.4 ms)、XR30、全面の順で、ロールバックのフレーム(seq 5)がふつうにフリップした。`shows="hdr" rolled_back=true rollback_failed=false`。終了コード 0、終了の戻し ok。
- 1 回目の Apply は 405.9 ms で、ほかの Apply(118–140 ms)の約 3 倍。原因はこのログでは分からない(ブロックする commit の中)。この切り替えでメインスレッドは 445 ms 止まった。
- S4 の直後の FAIL「modesets 1 (seq 1), 1 flipped; expected 2 for 0 resumes and 1 switches flipped by a commit of the whole state」は tty_report の誤り。2 回目の切り替えはやり直しも断られてロールバックしたので、全状態のやり直しでフリップしたフレームはない。tty_report は、最初のフレームをやり直した切り替えを、ロールバックが失敗しない限り数えていた。直した tty_report は、最後のやり直しが後で断られなかった(hdr の WARN「rolling back」もロールバックの失敗もない)切り替えだけを数え、「modesets 1 (seq 1), 1 flipped; expected 1 for 0 resumes」で通る。直しに残る問題は下の「全状態のやり直し」。

**hdr-roundtrip**(G-R4、完了条件 3)
- HDR で起動。kokeWM が 20 秒ごとに VT2 へ切り替え、ユーザーが VT3 に戻した(VT2 に居たのは 19.6、6.3、8.0 秒)。往復は CLI の 3 回(計画 7 章は 2 回。13 章の T5)。
- 3 回とも pause、resume、`census after resume n=… changes=[] color_changed=false`。resume ごとに HDR を書き直した(「connector color」が BT2020_RGB、メタデータ、10 bpc。読み直しの VRR は Wayfire の true)。modeset は開始と resume の 4 つ。
- 1 回目の resume は activate が EACCES で断られ、reset のやり直しで通った(U2 と同じ)。終了の戻し ok。
- 目視: Wayfire の DP-2 は 3 回とも普通の SDR、戻ると OSD は HDR。

**leftover-make と leftover-start**(完了条件 3)
- leftover-make: HDR で起動、10 秒で KILL(137)、戻しの行なし。DP-2 は、leftover-start が開始で SDR を書くまで約 13 秒 HDR のままだった(KILL 16:00:30Z ごろ、書き込み 16:00:43.455Z)。
- leftover-start: 開始が max bpc 10 の残骸を見つけ(INFO「color properties … max_bpc=10」。tty_report「the start found max bpc 10」)、SDR(Default、メタデータなし、8)を書いて読み直した(VRR false)。XR24、終了コード 0。終わりは SDR なので戻しの行はない。
- 目視: OSD は leftover-make で HDR、ほかに異常なし。

## Wayfire への引き継ぎ(S4 の後の読み)

- 統合担当が S4 の後、tty2(Wayfire)が見えている間に、hdr-probe の dry run(`/dev/dri/card1` を seat なしの読み取りで開くだけ。マスター、blob、commit なし)で DP-2 を読んだ(`logs/handoff-read.txt`。ファイルの時刻 2026-10-03 15:08 JST)。
- DP-2(コネクタ 521、CRTC 151): Colorspace Default、HDR_OUTPUT_METADATA なし、max bpc 8(範囲 6–12)、Broadcast RGB Automatic。CRTC の GAMMA_LUT、DEGAMMA_LUT、CTM なし、VRR_ENABLED 1(Wayfire 自身の値)。EDID の HDR 静的メタデータは S3 と同じ(PQ、1107.1 / 972.2 / 0.1064)。
- これは最後の kokeWM(leftover-start。SDR を書いて終わった)の後の Wayfire の状態。HDR を残したまま Wayfire に渡した場面(hdr-roundtrip の 3 回)で Wayfire が直したことは、ユーザーの目視(普通の SDR)で見た。

## G-R3(G6、2026-10-03、S4 の前)

- `measure_split_4k`(koke-render、release、debug assertions off、validation なし。ユーザーの許可を得て単独で、load average 4.2。`logs/g6-measure-split.log`): 4K の FP16 シーン(clear と 960x1080 の 8 枚の blend、全面のダメージ)を、plain と split(シーン全体を反転で捕まえて描き戻す)で、暖機 30 の後 300 フレームずつ交互に。どちらも ARGB8888 RC_CCS_CC に全面を encode する。
- finish の戻りから fence(ほぼ GPU 時間)の p50: plain 0.621 ms、split 1.329 ms。finish から fence では 0.679 ms と 1.391 ms。
- split p50 − plain p50 = 0.708 ms で、+1 ms 以下の規則を満たした。M1a の 0.57 ms(M1a の M1 の p50 0.571–0.595 ms)と比べても +0.76 ms。

## split の取りこぼしの解析

結論: 42 回の取りこぼしは、Vulkan の validation(core と同期の検証)の CPU の費用に、kokeWM の外の遅れが重なったもの。分割の経路そのものは、validation なしで安い。

**validation の費用は描画パスの行の数で決まる**
- 描画の時間は、動く矩形の画面の高さにつれて変わった: 経路の上の辺(中心 y = 270)で約 6 ms、下の辺(y = 1890)で約 13.5 ms、左右の辺は直線の坂。経路は 2880x1620 の矩形を 400 px/s で回り、1 周 22.5 秒ごとに同じ形を繰り返す。
- 描画パスの範囲はダメージの外接矩形(koke-render の `plan.rs` の `DrawPass::new`)。vkcube は (0,0) の 500x500 の窓を毎フレーム描き直すので、外接矩形は 0 行目から動く矩形の下の辺まで伸びる。
- 費用は外接矩形の行の数につれて増え、幅にはよらない(上の辺で幅が約 900 から 3488 px に広がっても平ら)。validation の層の同期の検証がパスの行ごとに仕事をしていると推す【推論。層の中は調べていない】。
- 下の L3 の計測で、validation なしと、validation ありで窓なし(外接矩形が 0 行目まで伸びない)では、経路のどこでも平らだった。

**40 回続けての取りこぼし(11.65–12.95 秒)**
- このとき動く矩形は x 2532–3316、y 1762–2018(下の辺)で、静止の矩形(300..900 x 200..600)とも vkcube(0..500 x 0..500)とも重ならない。1 フレームに捕捉 2 つと効果のパス 2 つで、下の辺のほかのフレームと同じ。静止の矩形は、その下の vkcube のダメージのため毎フレーム捕まえ直す。
- 同じ経路の位置の描画の時間(0.5 秒の幅の中央値、ms。2 周目と 3 周目は +22.5 秒と +45 秒):

| 経路の位置(秒) | 1 周目 | 2 周目 | 3 周目 |
|---|---|---|---|
| 1.5(上の辺) | 6.65 | 5.81 | 5.99 |
| 3.0(上の辺) | 6.37 | 5.68 | 5.83 |
| 7.0(上の辺) | 6.55 | 5.73 | 6.15 |
| 11.75(下の辺) | 17.53 | 13.87 | 15.06 |
| 12.0(下の辺) | 17.53 | 13.96 | 15.19 |
| 12.5(下の辺) | 17.58 | 13.90 | 14.18 |
| 14.0(下の辺) | 13.54 | 14.22 | 14.13 |

- 11.75–12.5 秒の 1 周目は 2 周目の約 1.26 倍。下の辺の約 13.9 ms × 1.26 ≈ 17.5 ms が 16.67 ms の周期を超え、毎フレーム vblank を 1 つ飛ばした。
- 1 周目は上の辺(0–8.5 秒)でも 2 周目より 3–16 %(平均約 9 %)遅い。1 周目のその前の水準から見ると、11.75–12.5 秒の窓の上乗せは約 15 %。早い時間の約 9 % の遅れは説明がない(hdr-pattern にはない)。

**外の遅れの窓と hotplug**
- 同じ窓の遅れは S4 のほかの実行と M1a の実行にも出る。hdr-pattern(validation なし)の描画の中央値は 1.03 ms から、9.0–10.0 秒に 1.32–1.36 ms、11.5–13.0 秒に 1.21–1.25 ms へ上がる。delay は 0.47 ms から 0.55 ms。M1a の U2 の validation の実行(`20261001-193848`)も同じ窓で上がる。
- split、hdr-pattern、delay、193848-validation では、遅れは HDMI-A-2 の uevent の 1 つ目か 3 つ目の約 0.6–0.7 秒後から、2 つ目か 4 つ目まで続く(split の 40 回の最後のフリップは 12.95 秒、4 つ目の uevent は 12.98 秒)。
- どの実行にも同じ形ではない: M1a の pattern-linear(`20260930-232718`)は 9.0–10.0 秒に上がらず、11.0–11.5 秒の短い盛り上がりだけ。`20261001-193742-clients` の uevent は +10.48 と +12.61 秒で、2 つ目の窓はほとんど見えない。
- 揺れは、kokeWM が開始で HDMI-A-2 を消すこと(`start="all_off"`、`left_off=["HDMI-A-2", "DP-4"]`)に続く AV アンプの HPD の揺れ(S3b)。往復の実行では resume のたびに約 8.3–8.5 秒後に同じ 4 つが来る(`20261001-194219-roundtrip` の 31.6 秒ごろの resume の後は 40.17、42.16、42.36、44.53 秒)。kokeWM は揺れを引き起こすが hotplug を聞いていない(udev の源がない)ので、遅れそのものは kokeWM のプロセスの外で起きている。何が遅らせるかは分かっていない。

**1 回ずつの 2 回**
- seq 2047(34.80 秒、2 周目): 描き始めが前のフリップより 6.19 ms 遅れ(ふだんは約 0.5 ms 前)、描画 13.96 ms。
- seq 3413(57.59 秒、3 周目の下の辺): 描画 17.15 ms。3 周目の 56.5–57.5 秒は 2 周目より 6–9 % 遅く、そこに hotplug はない。validation の実行は、hotplug の窓の外でも下の辺でときどき取りこぼす。

**L3 の計測**(S4 の後、作業者。`logs/split-measure.log`)
- `#[ignore]` のテスト `split_cost::measure_split_render_to_commit_4k`(作業者の worktree。統合していない)を 1 回: TTY の app を FakeScanout(3840x2160、LINEAR XRGB8888。S4 のスキャンアウトは RC_CCS_CC)の上で split の旗で動かし、経路の 1 周(23.5 秒)ずつ 3 つの設定。vkcube の代わりに、原点の 500x500 の shm の窓が frame callback ごとに全体を描き直す。debug ビルド(S4 と同じ)。

| 設定 | フレーム | p50 | p99 | 最大 | 周期(16.67 ms)を超えたフレーム |
|---|---|---|---|---|---|
| validation fatal、窓あり | 1951 | 6.55 | 15.41 | 18.50 | 4 |
| validation なし、窓あり | 4672 | 0.82 | 2.55 | 3.89 | 0 |
| validation fatal、窓なし | 7506 | 1.41 | 1.89 | 3.25 | 0 |

- validation fatal、窓ありの p50: 上の辺 5.45 ms、下の辺 13.03 ms(S4 は約 6 と 13.5)。中心 y の 4 つの帯で上から 5.62、7.25、9.26、12.56 ms。
- validation なしは経路のどこでも平らで最大 3.89 ms。validation ありで窓なし(外接矩形は約 263 行)も平らで p50 1.41 ms。外接矩形が 0 行目まで伸びることが validation の費用を決めることを、これで確かめた。
- 限り: FakeScanout は vblank で歩調を取らない(23.5 秒に 1951、4672、7506 フレームで、83、199、319 fps)。窓は 1951 フレームのうち 977 回だけ描き直した。CPU の使い方とダメージが S4 と違うので、絶対値は比べない(S4 の窓の位置で 14.13 ms と S4 の 17.5 ms の差を外の遅れとは読まない)。成り立つのは、y につれての傾きと、validation なし・窓なしで平らなこと。作業者の「下地約 2.5 ms は M1a の 2.29 ms に近い」は偶然で、窓なしは全部で 1.41 ms なので、その 2.5 ms は窓から来る。
- 分割の経路は、validation なしで 4K の debug ビルドで最大 3.89 ms で、最適化は要らない。描画パスをダメージの塊ごとに分ける案は、validation を速くするだけで GPU の仕事を増やすので採らない。

**結論**
- 取りこぼしは validation の費用(下の辺で約 13–14 ms、周期への余裕は約 3 ms)と、外の遅れ(+6–35 %)から来た。分割の経路の不具合ではない。
- validation 付きの 4K の split で「取りこぼし 0」は、この条件では届かない。G-R4 は定義どおりには不合格で、扱いは計画 14 章(凍結した規則の変更なのでユーザーが決める)。
- validation なしの split を実機で回した記録はない(validation なしの S4 の実行の hdr-pattern に反転はない)。

## 全状態のやり直し(レビューの指摘。S4 の判定は変えない)

- 計画 3 の「切り替えの最初のフレーム」と ADR-008(提案)は、KMS が最初のフレームを断ったら `reset_state` で次の commit を全状態の ALLOW_MODESET にしてやり直すとする。S4 は、そうならないことを示した:
  - hdr-rollback の 2 回目で、やり直しの `DrmPresenter::resume`(Smithay の `reset_state`)は本物の chain で走った(注入の `Failing` は `resume` をそのまま通し、`queue` だけを Smithay の前で断る。`app/tty/hdr/failing.rs`)。その後に Smithay に届いた最初の queue はロールバックのフレーム(seq 5)で、`modeset=1` がない。間のロールバックの Apply はコネクタのプロパティを fd に直接書くだけ。
  - Smithay 928d4a9 の `AtomicDrmSurface::reset_state` は `state` をカーネルから読み直し、`pending` にはモードの blob を作り直すだけ。kokeWM の `Queued.modeset` は `commit_pending()`(`pending != state`。`output/drm/kms.rs` の `queue`)で、`State` の比較は active、mode、vrr、connectors だけ(blob は比べない)。セッションの中ではカーネルが kokeWM の commit したものを持つので、`reset_state` の後も false のままで、やり直しは全面のダメージとプレーンの状態のリセットを持つふつうのページフリップになる。目標の切り替えのやり直しも、`present_first` が `resume` の後すぐに出すので同じ。
- 影響:
  - 本物の i915 が最初のフレームを一度断ってやり直しが通ると、直した tty_report も modeset を 1 つ多く期待して落ちる(レビューの読み。S4 にその場面はない)。
  - 同じ前提がほかにもある: `FakeScanout::resume` は無条件に `commit_pending = true` にし、`app/tty/hdr/tests.rs` はやり直しのフレームとロールバックのフレームに `Queue { modeset: true }` を期待する(後者は S4 の seq 5 と食い違う)。Smithay の WARN「New screen configuration invalid!」は modeset の経路にしか出ないので、tty_report の `InjectedRollbackRetried` と、許可リストの「Smithay の WARN の後のやり直しの INFO」は、セッションの中では起きない。
  - やり直しは同じ種類のノンブロッキングのフリップを送り直すだけなので、本物の拒否から立ち直れないかもしれない。
- 扱いは計画 14 章(ADR-008 を承認する前に決める)。
