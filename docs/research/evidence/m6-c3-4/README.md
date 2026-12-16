<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M6 C3-4: 深い入れ子の木の layout の直しと安全網(2026-10-28–29。波 3b の作業者 TL)

- 元: ユーザーの答え J-4253(judgment-log 75 章。(b)+(a): koke-ui の taffy の使い方を直し、深さか費用の大きい木は 256 ノード以下でも worker へ)、U5E の測り(74.2 の J-4120、赤の記録 `target/m6/wave3a/red/U5E/c3-4/`)。作業木 `target/wt-m6-wave3b-TL`(595c668 の上)、判断は judgment-log 76.1 の J-4256–J-4263。

## 1. 原因

- taffy 0.12.1 の `TaffyTree` の溜めはノードに 9 つの枠(大きさの分かる軸の数と min-content か否かで決まる)で、1 つの枠には最後の 1 つだけが入る。大きさの求めの照らしは親の幅も比べる。
- 列の箱は子の大きさを、親の幅が分かる求め(flex の基の大きさ、自動の最小)と分からない求め(子の高さが分かったときの交差の軸の測り)で聞く。2 つは同じ枠を取り合い、互いを追い出すので、どの段も上の段の約 2 倍の回数だけ子を計算した。
- 計数(taffy の写しに数えを入れた実験。`target/m6/wave3b/TL-exp/exp`): 同じ向きの 10 段の鎖で、ノードごとの計算の回数は 1、4、10、22、46、94、190、382、766、1534、3070。行と列を交互にすると 14 前後で止まる(U5E の「交互ならほぼ線形」と合う)。

## 2. 直し

- `crates/koke-ui/src/layout/flex.rs` の `FlexTree`: taffy の低い層の trait(`TraversePartialTree`、`LayoutPartialTree`、`LayoutFlexboxContainer`、`CacheTree`)の上の自分の木で、`compute_flexbox_layout`、`compute_leaf_layout`、`compute_cached_layout`、`compute_root_layout` を回す。taffy は `=0.12.1` のまま。
- 溜め: ノードは 1 回の layout の間に求められた大きさを全部持つ。鍵は求めのうちそのノードの layout が読むものだけ(親の大きさは自分のスタイルに割合があるとき、大きさの決め方は大きさを持つとき(葉は min、max、縦横比も)、min-content と max-content の違いは部分木に文字か min・max の子か折り返しがあるとき)。各行は taffy 0.12.1 の flexbox と葉の算法から読んだ。最後の layout(子を置く)は taffy と同じく最新の 1 つだけ。
- 溜めは箱を変えない: 乱数の木 600(24 ノードまで、深さ 9 まで、割合、min・max、grow・shrink、揃え、文字)と深い鎖で、溜めなしの計算と箱ごとに等しい(`layout::flex::tests`)。`TaffyTree` は 600 のうち 149 で溜めなしの計算と違った(親の高さ、軸、大きさの決め方の違う求めで大きさを使い回す)。koke-ui の今までの試験(WF の木のゴールデンを含む)は変わらず通った。

## 3. 安全網

- `LayoutInput::cost` = ノードごとの深さ(root が 1)を 8(`LAYOUT_COST_DEPTH`)で頭打ちにした和。`LayoutInput::place` はノード 256 以下(`SYNC_LAYOUT_NODES`)で費用 768 以下(`SYNC_LAYOUT_COST`)のときだけフレームで、越えれば worker(FLIP でつなぐ)。app の条件(`app::ui::windows` の `laid.place() == Place::Frame`)は変えない。書ける木(4096 ノード、深さ 64)は狭めない。
- 深さだけの上限にしない理由(測り、release、load 4–6): 行と列を交互にし grow のある箱の鎖の足に文字を置いた形は、約 256 ノードで鎖の深さ 7 から 62 までほぼ同じ時間(32 本 × 7 で中央値 1.08 ms、16 × 15 で 1.26 ms、4 × 62 で 1.40 ms。64 × 3 で 0.68 ms、126 × 1 で 0.23 ms)。費用はノードの数と浅いところの深さで増え、深さ 8 から先は増えない。
- 768 の理由: 256 ノードで 3 段の木(765)は入る。安全網の内の一番高い形(上の文字の鎖 7 段を入るだけ。138 ノード、費用 734)は p99 0.58 ms(load 3)。1024 では同じ形(186 ノード、費用 992)が p99 0.92 ms(load 5)で 0.87 ms を越えた。

## 4. 測り(release)

- `deep-nesting-release.log`(koke-ui の `deep_nesting_lays_out_within_the_frames_share`、500 回の p99、load 3.1): 同じ向きの 16 段 20 µs(前 68.6 ms)、grow のある 63 段 81 µs(前は 120 秒で終わらない)、交互で grow のある 63 段 4 本(254 ノード)672 µs(前 9.0–9.9 ms)、安全網の際の形 584 µs。どれも 0.87 ms の内。同じ回の前の走り(load 5–8.5)で 4 × 63 は 672–729 µs。
- `c3-4-release.log`(U5E の `app::ui::layouts::tests::a_tree_of_256_nodes_lays_out_in_the_loop_within_its_share` を U5E と同じ形で。load 9.4): 偏った 64 段 256 µs(前 0.57–0.72 ms)、深い入れ子 744 µs(前 9.0–9.9 ms)、文字 254 ノード 346 µs(前 0.40 ms)。1 本の鎖は 4 つの組のどれも深さに比例(60 段で 70–157 µs。前は同じ向きで 16 段 67 ms)。通った。
- 偏った木と深い入れ子は、今は安全網で worker に回る(費用 2014 と 1935)。U5E の試験は「フレームの中」の確かめを外し、時間だけを測る。

## 5. 残り

- 交互の箱に文字のある形は 1 単位 0.8–0.95 µs で、これより下げるには taffy の中を変える要がある(推論)。負荷がもっと高い機械では 4 × 63 が 0.87 ms に近づきうる(安全網が worker に回すので主のループは止めない)。
- J-4253 の「変えるとき」: 直しの後の測りで安全網が普通の宣言を worker に回しすぎるとき。既定のデコレーションの費用は 32 未満(WF の木)。
