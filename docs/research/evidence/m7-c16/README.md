<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M7 C16 の関門の記録(m7-plan 6 章の C16-6 と関門、4.11)

C16 の関門の `#[ignore]` の release の測りを名で回した記録(木、日時、負荷、結果)。中身は名、版、結果、数だけ(題、パス、環境の値は入れない)。

| ファイル | 付録 C | 何 |
|---|---|---|
| `release-measurements-2026-11-08.txt` | C-16 | **静かな時の C16 の関門**(M7 の 3 回目の測りの係。judgment-log 98.7 の J-5873–J-5883。木 a8914cbf、release、J-5277 の静かな時の決まりで 5 回とも静か(1 分の負荷 2.59–3.35)): 5 つの名の測り(868 µs、6,944 µs、870 µs)と、UI の時計の道具 6–8(500 µs)、記録の 9 と 10 をそれぞれ 5 回。**関門は赤**: 合わせた UI の時計の、ループの組む 256 ノードの木の 8 窓の組が 5 回とも越えた(例外でないループで p99 662.5–748.9 µs、最長 692.4–804.7 µs。J-5816)。worker の木の Bare の 1 窓の組も 5 回のうち 2 回で最長が越えた(549.0 µs と 585.9 µs。p99 は内)。ほかの線は 5 回とも内。S2 の予算の Release の見直し(コンパイルの時間、期限、悪い見本、GC の上限。Debug と同じで、変える値はない) |
| `release-measurements-2026-11-08-cp1.txt` | C-16 | **静かな時の C16 の関門の 2 回目と M6 との A/B**(CP-M7-1 の前半の測りの係。judgment-log 99.11 の J-5982–J-5992。木 997ae13f(CP-M7-1 の直しの後)、release、J-5277 の静かな時の決まりで 5 回(75 の測りのうち 71 が静か。1 分の負荷 1.34–3.49)。5 つの名の測りはそれぞれ M6 の終わりの木 c9698c24(消した作業木)の同じ測りと同じ回で続けて回した): 5 つの名の測り(868 µs、6,944 µs、870 µs)、道具 6–8(500 µs)、記録の 9 と 10。**関門は赤**: 本物の測りの道具 8 のループの組む 256 ノードの木の 1 窓が静かな 4 回のうち 3 回で最長が越えた(503.9、504.8、589.4 µs。p99 は内)、8 窓が 2 回(757.6 µs(例外を含む)と 530.9 µs)、Cased の 8 窓が 1 回(582.1 µs、例外の 1 ループ)。UI の時計の道具 7 のループの木の 1 窓が 1 回(521.5 µs: 最初の単位のレイアウト 468.3 と公開 44.3。J-5904 の形)。J-5816(ループの木の 8 窓)と J-5878(Bare の 1 窓)は 5 回とも内。ほかの線も内。A/B: 大きな木の道は M6 の 4–140 分の 1、256 ノードのレイアウトは同じ(M7/M6 0.92–1.20)。J-5612 の重みの静かな時の測り(hypot 12 と sqrt 3 はそのまま。i32 の rem は規則で 6) |
| `loop-bound-and-tools-2026-11-08-cp1b.txt` | C-16 | **ループで組む木の費用の上限の当て直しと、CP-M7-1 の最後の直しの後の道具 6–10**(CP-M7-1 の後半の作業者 FX2。judgment-log 100.1 の J-5993–J-6010。関門の静かな時の回ではない: それは統合の後): koke-ui の layout の溜めの鍵(J-4260 の鎖の形は中央値 579 → 414 µs)、上限の内の最も重い 6 つの形の主のループのレイアウトと公開の掃き(256–768)、上限 384 の選び(最も重い形の最長が静かな時に 400 µs の内の 416 から、窓の 2 つの lane の単位(J-5925)と 2 窓の詰めの余りのため 384)、道具 6–8 と記録の 9、10 の 4 回(r1–r4。r4 が最後の code: ループの木 134 ノード費用 383 の 1 窓 p99 365.6 µs、最長 386.0 µs、8 窓 p99 370.5 µs、最長 377.6 µs、道具 8 は 305.9 µs まで、どの組も例外 0、Crowded ×8 の 4.4–4.7 ms の公開の単位はなくなった)、144 Hz の L2 の数 |
| `release-measurements-2026-11-08-cp1b.txt` | C-16 | **静かな時の C16 の関門の 3 回目**(CP-M7-1 の後半の測りの係。judgment-log 100.6 の J-6043–J-6052。木 22cbf7d3(CP-M7-1 の最後の直しの後: ループで組む木の費用の上限 384、worker の木の公開の retarget と FLIP を worker で、道具 8 も例外でないループで読む)、release、J-5277 の静かな時の決まりで 5 回、各測りの前に J-5984 の settle。55 の測りが全部静か(1 分の負荷 2.13–3.44)): 5 つの名の測り(868 µs、6,944 µs、870 µs)、道具 6–8(500 µs)、記録の 9 と 10、新しい `loop_bound`(上限 384 の 6 つの形、500 µs。256–768 の掃きは出すだけ)。**関門は緑**: 線の 146 の行がどれも 5 回とも内。道具 7 のループの木(134 ノード、費用 383)の最長 ≤ 408.6 µs、道具 8 ≤ 417.6 µs、測ったループの UI の時計の例外 0、`loop_bound` の上限での最長 ≤ 319.6 µs。出すだけ: 最初の組みの例外(Crowded ×8 で 2.15–3.42 ms。J-6004、J-6014)、記録 9(200 のうち 0–6 が 500 µs 越え)、記録 10(Crowded の中央値 4.16–4.32 ms)。付録 C の C-16 を閉じた |
| `release-measurements-2026-11-15-f.txt` | — | **F の release の測りの C16 の道具と記録**(F の 2 段目の後の測りの手。judgment-log 115.10 の J-7777–J-7785。木 619605d9、release、名ごとに 1 回(J-5277 の静かな時の 5 回の回でない。1 分の負荷 2.18–4.45)。記録だけ、J-6105): 5 つの名の測り、道具 6–8、`loop_bound`、記録 9 と 10(`drop_cost`)。どの線も内。道具 8 の 7 段の鎖の 8 窓に UI の時計の例外 1(1 単位 501.8 µs、400 ループのうち 1)、記録 9 は 200 のうち 2–7 が 500 µs 越え(下の「F の release の測り」) |

## C-16 の名の測りの結果(M7 の門の記録。m7-plan 6 章の C16-6、J-5553)

2026-11-08、木 22cbf7d3、release、静かな時に 5 回(J-5277。55 の測りが全部静か)。線は試験の中の値(J-5187)。数は 5 回の幅(µs)。記録は `release-measurements-2026-11-08-cp1b.txt`(judgment-log 100.6 の J-6043–J-6052)。**緑: 付録 C の C-16 の行を閉じた**(M6 の `pre_accept` の `deferred=C-16` も閉じる)。閉じたのは関門の組(動きを宣言しない木、定まった後のループ)についてで、残る穴は m6-plan 付録 C の C-16 の注(2026-11-08、監査の直し): ばねを始める公開(J-6013)、記録 9(J-5743)、`UiDeclarations` の主の落とし(J-5901)。最初の組みと再宣言の公開(J-6004、J-6014)は監査の直し(judgment-log 100.8)で道具 7 の線に入った。閉じは上限 384 に拠り、ユーザーの J-4253 の下の確かめ(J-6041)を待つ: ユーザーが 384 を退ければ開き直す(監査 L1-4)。監査の直しの確かめの後の静かな時の道具 7、8 は 12 回のうち 6 回が線を越え(7 段の鎖の 1 単位 504–555 µs)、閉じの拠り所の強さは CP-M7-1 の締めの前の開いた点(judgment-log 100.9 の J-6086、J-6087、100.10 の J-6089)。 **CP-M7-1 の締め(2026-11-09、judgment-log 100.11 の J-6095–J-6098)で閉じなかったので、C-16 の閉じは保留**: 下の表は 22cbf7d3 の木の記録で、今の木(705150ec)の門の記録ではない。次の回の静かな時の関門(下の名の測りの全部と f75479fe との A/B)が緑なら閉じ直す。

| 名の測り(`scripts/m6-conditions.txt` の C-16) | 線 | 結果(5 回) |
|---|---|---|
| koke-ui `tests/largest_tree_budget.rs::a_largest_tree_layout_stays_within_the_loop_budget` | 868 µs(p99 と最長) | 5/5 内。p99 15.8–61.5、最長 ≤ 84.5 |
| kokewm-core `app::ui::windows::tests::install_budget::a_largest_tree_relayout_and_its_install_stay_within_the_loop_budget` | 868 µs(p99 と最長) | 5/5 内。8 窓 p99 63.5–99.9、最長 ≤ 182.2 |
| kokewm-core `app::ui::last_good::tests::the_poll_s_sets_cost_on_the_main_loop` | 868 µs(書かない poll)、6,944 µs(書く poll と 4 回目) | 5/5 内。書かない ≤ 7.8、書く・4 回目 ≤ 3,329.7 |
| koke-ui `tests/layout.rs::deep_nesting_lays_out_within_the_frames_share`(layout だけ。4 x 63 の木は費用が上限 384 を越え、製品では worker で組む: 主のループの測りではない。J-6049) | 870 µs(p99) | 5/5 内。4 x 63 の p99 712.5–767.9 |
| kokewm-core `app::ui::layouts::tests::a_tree_of_256_nodes_lays_out_in_the_loop_within_its_share`(U5。layout だけ。`wrapped` と `texts` は費用 638 で上限を越え、製品では worker で組む: 名に反して主のループの測りではない。J-5995、J-6049) | 870 µs(p99) | 5/5 内。`wrapped` p99 692.7–820.8、`skewed` ≤ 367.8、`texts` ≤ 268.6 |
| kokewm-core `app::ui::windows::tests::publish_budget::a_largest_tree_publication_stays_within_the_loop_s_ui_share`(道具 6) | 500 µs(p99 と最長) | 5/5 内。p99 ≤ 23.5、最長 ≤ 29.8 |
| kokewm-core `app::ui::drive::tests::ui_clock_budget::the_loop_s_ui_work_stays_within_its_share_on_the_ui_clock`(道具 7) | 500 µs(例外でないループの p99 と最長) | 13 の組と温めの最初の組みが 5/5 内。ループの木 1 窓 最長 ≤ 408.6、8 窓 ≤ 372.5。例外 0。装った 4096 ノードの worker の木の 8 窓の行は 400 ループに入れと公開が 1–3 回で(J-6006)、「装いの 8 窓が内」の拠り所は `install_budget`(868 µs)と道具 6 で、道具 7 ではない(監査 L1-7) |
| kokewm-core `app::ui::windows::tests::real_measure_budget::installs_and_publications_on_real_measures_stay_within_the_loop_s_ui_share`(道具 8) | 500 µs(例外でないループの p99 と最長) | 12 の組が 5/5 内。ループの木 1 窓 最長 ≤ 417.6、8 窓 ≤ 323.0。例外 0 |
| kokewm-core `app::ui::windows::tests::loop_bound::the_heaviest_shapes_of_the_loop_s_bound_lay_out_and_publish_within_its_share` | 500 µs(上限 384 の p99 と最長) | 6 つの形が 5/5 内。最長 ≤ 319.6 |
| kokewm-core `app::ui::windows::tests::publish_budget::a_switch_from_the_largest_tree_to_a_frame_tree_is_measured_on_the_ui_clock`(記録 9) | 記録(J-5743) | 中央値 382.7–403.6、200 のうち 0–6 が 500 µs 越え |

## F の release の測り(2026-11-15。F の 2 段目の後。記録だけ、関門の回でない)

木 619605d9(F の 2 段目を統合した最後のコミット)、release(`target/meas-m7`)、名ごとに 1 回、`scripts/capped.sh --mem 4G --timeout 1800` の下で、各回の前にユーザーのセッションの待ちが 0 を返した。機械は Intel Core i9-10850K、Linux 7.3.4、rustc 1.98.1、ユーザーのデスクトップのセッションが横で動く(始めの 1 分の負荷 2.18–4.45)。J-5277 の静かな時の 5 回の回ではないので、C-16 の閉じ(上の注の保留)を閉じも開きもしない(J-7784)。記録は `release-measurements-2026-11-15-f.txt`(要約の行。生のログは git の外の `target/m7/f2/meas/`)。合わせた release の測りと E、S、O の測りは `../m7-meas/`。

| 名の測り | 線 | 結果(1 回、µs) | 前(22cbf7d3 の 5 回) |
|---|---|---|---|
| koke-ui `largest_tree_budget::a_largest_tree_layout_stays_within_the_loop_budget`(道具 1) | 868(p99 と最長) | 内。8 つの組の p99 ≤ 51.2、最長 ≤ 53.2 | p99 15.8–61.5、最長 ≤ 84.5 |
| kokewm-core `install_budget::a_largest_tree_relayout_and_its_install_stay_within_the_loop_budget` | 868(p99 と最長) | 内。1 窓 p99 ≤ 39.2、最長 ≤ 56.6。8 窓 p99 72.4–77.3、最長 ≤ 83.0。例外 0 | 8 窓 p99 63.5–99.9、最長 ≤ 182.2 |
| kokewm-core `last_good::the_poll_s_sets_cost_on_the_main_loop` | 868(書かない poll)、6,944(書く poll と 4 回目) | 内。書かない ≤ 7.1。書く・4 回目 ≤ 3,207.0(8 つのスロットの 4 回目 2,670.2) | 書かない ≤ 7.8、書く・4 回目 ≤ 3,329.7 |
| koke-ui `layout::deep_nesting_lays_out_within_the_frames_share`(道具 4。worker の木の layout だけ) | 870(p99) | 内。4 x 63 の p99 704.3(最長 731.1)、ほかは ≤ 200.5 | 4 x 63 の p99 712.5–767.9 |
| kokewm-core `layouts::a_tree_of_256_nodes_lays_out_in_the_loop_within_its_share`(U5。worker の木の layout だけ) | 870(p99) | 内。`wrapped` p99 775.8(最長 849.7)、`skewed` 338.3、`texts` 283.9 | `wrapped` 692.7–820.8、`skewed` ≤ 367.8、`texts` ≤ 268.6 |
| kokewm-core `publish_budget::a_largest_tree_publication_stays_within_the_loop_s_ui_share`(道具 6) | 500(p99 と最長) | 内。p99 ≤ 7.9、最長 ≤ 33.3 | p99 ≤ 23.5、最長 ≤ 29.8 |
| kokewm-core `ui_clock_budget::the_loop_s_ui_work_stays_within_its_share_on_the_ui_clock`(道具 7) | 500(例外でないループの p99 と最長) | 内。13 の組と温めと再宣言の 4 つ。ループの木 1 窓 p99 339.9、最長 356.8。8 窓 365.2 / 383.6。7 段の鎖 8 窓の最長 404.5。例外 0。最初の組みも例外 0(最長 274.3、Crowded の 8 窓) | ループの木 1 窓 最長 ≤ 408.6、8 窓 ≤ 372.5。例外 0 |
| kokewm-core `real_measure_budget::installs_and_publications_on_real_measures_stay_within_the_loop_s_ui_share`(道具 8) | 500(例外でないループの p99 と最長) | 内。ループの木 1 窓 p99 327.7、最長 345.2。8 窓 294.4 / 353.6。7 段の鎖 8 窓は例外でないループで p99 446.2、最長 459.9、**UI の時計の例外 1**(ループ 328: 1 単位 501.8、レイアウト 473.1 と公開 23.5、ループ 528.8)。ほかの組の例外 0 | 12 の組の最長 ≤ 417.6、例外 0 |
| kokewm-core `loop_bound::the_heaviest_shapes_of_the_loop_s_bound_lay_out_and_publish_within_its_share` | 500(上限 384 の p99 と最長) | 内。6 つの形の最長 ≤ 383.5(7 段の鎖。p99 336.8)。上限の外の掃き(出すだけ): 416 の 7 段の鎖 p99 464.4、448 の 7 段の鎖 最長 528.4 | 最長 ≤ 319.6 |
| kokewm-core `publish_budget::a_switch_from_the_largest_tree_to_a_frame_tree_is_measured_on_the_ui_clock`(記録 9) | 記録(J-5743) | 中央値 393.3–412.6、200 のうち 2–7 が 500 越え(Crowded が 7、最長 664.7) | 中央値 382.7–403.6、0–6 が越え |
| kokewm-core `drop_cost::the_largest_tree_s_last_drop_on_the_main_thread_is_measured`(記録 10。11 番目の道具) | 記録(J-5801) | 最後の落としの中央値 Bare 132.7、Styled 207.7、Cased 380.4、Crowded 4,034.9(最長 5,796.0)。revision の部品の中央値 193.0–309.3、最長 ≤ 651.5 | Crowded の中央値 4,160–4,320 |

- 読み: どの線も内。道具 8 の例外 1 は 7 段の鎖の 1 単位が見積もりより重かった形(J-5904、CP-M7-1 の後の確かめの 504–555 µs と同じ形。J-6086、J-6087)で、その例外のループも 868 µs の内(528.8)。記録 9 の越えは前と同じ幅。記録 10 は再宣言の道の 1 回の止まりで、前と同じ。
