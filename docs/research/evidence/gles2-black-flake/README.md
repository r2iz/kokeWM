# gles2 のホストでときどき画面が黒いままになる(M1a 段階 3、2026-09-30)

M1a 段階 3 の e2e(`crates/kokewm/tests/e2e/`)で、gles2(Mesa iris の GL)の headless sway のホストだけ、ネストした kokewm の画面全体がときどき 10 秒間黒いままになった。この文書は、その調査(4 本の独立した調べ、反対の立場からの 2 つの検証、統合)の結果と証拠をまとめる。S2 のスパイクの「説明のつかない 1 回」(`../nested-spike/README.md` の「気づいたこと」)も、恐らく同じ種類。

## 症状

- 模様の窓がマップされていて、kokewm は frame を commit しているのに、grim の画像が全面 0(黒)。`max diff 255, 3072 pixels differ, first at (0, 0): [0, 0, 0] instead of [38, 31, 24]; drawn pixels span None`。
- 2026-09-30 00:24–00:44 の作業者のループで、gles2 のセッションの約 12%(修飾子の行列 40 回中 10 回。linear、tiled、ccs のどの段階でも)。その後 155 回のループでは 0。長いループ(負荷を入れない、sway -d)では 150 回中 7 回、60 回中 2 回、20 回中 1 回。Vulkan のホストでは一度も起きていない。

## 分かったこと

**証明済み: 10 秒続くのは、1 回の悪いホストの合成がフィクスチャで固定されるため。**
- sway の swapchain のバッファは 1 枚だけ(どの sway.log にも `Allocating new swapchain buffer` が 1 回)。
- wlroots の damage ring(sway 1.12 がリンクするのは wlroots 0.20.x。`ldd $(which sway)`。0.19.3 ではない)は、そのバッファを最後に描いてから溜まったダメージしか返さず、シーンはダメージが空なら描かない。
- kokewm は frame 4 の後に何も commit しない。grim の撮影は render lock を切り替えるだけで、ダメージを足さない。したがって、最初の撮影で起きた 1 回の GL 合成の結果が、その後の撮影でずっと写る。
- kokeWM に見えない全面の再合成(`swaymsg output HEADLESS-1 render_bit_depth 10`。その間の kokewm の commit は 0)では、模様が出た(3/3、`vx-fullrecomp`)。`WLR_SCENE_DEBUG_DAMAGE=rerender` では 0/40。

**再現できた範囲では、kokeWM は implicit sync の約束を守っている。**
- 失敗したセッションと成功したセッションで、kokewm のホストのプロトコル、buffer age、damage、stats の形はまったく同じ(frame 2: @13 全面、frame 3: @14 全面、frame 4: @13 に age 2 で 64x48)。
- 計装した実行では、すべての commit の時点で、バッファの dma-resv に未完了の WRITE の fence があった(`EXPORT_SYNC_FILE(READ)` の非ブロッキングの照会)。
- fence の完了直後に CPU で覗いた @13 には模様があった。
- kokewm 自身のフレームに GPU の遅延(commit の後 109–146 ms まで描画が続く)を入れても、両方のホストは待ち、画面は正しかった(gles2 20/20、Vulkan 20/20)。`IMPORT_SYNC_FILE` を外した負の対照は、両方のホストで 5/5 失敗した(`vn-*`)。この試験は implicit sync の退行を捕まえられる。

**最有力の説明(kokeWM より下にあることの確度は中、機構の確度は低): gles2 のホストの異常。**
- 別の GPU コンテキストが仕事を抱えているとき(2 つ目の VkDevice から present ごとに約 30 ms の負荷を掛けた `contender`)、gles2 の行列は 10/10 で同じメッセージで失敗した。同じ kokewm のバッファでも Vulkan のホストは 10/10 で通った。
- その失敗の大半で、frame 4 の fence は commit の 9.8–23.6 ms 後に完了していて、sway の合成はさらに後(+27–31 ms)だった。「ホストが描画の完了前に読んだ」では説明できない。
- 窓の角に、フレームごとに違う色の印(frame 2 は r=40、frame 4 は r=80)を描いた実験では、黒い画像の角は (0,0,0) で、kokewm が @13 に書いたどの版とも違った。後の全面の再合成では frame 4 の印が出た。
- 壁紙(swaybg)を置くと、負荷を掛けても 0/21 で起きなかった。
- 下位の機構の候補(未検証): sway の 1 枚の RC_CCS_CC の swapchain バッファへの描画かその読み戻しが失われ、fast clear の黒が残る。iris が import したバッファから 0 を読む。優先度やプリエンプションの影響(ファイルケーパビリティのない sway でも起きたので弱い)。

**残る疑い(低)**: 最初の 7 件には fence の時刻の記録がない。kokeWM の側で観測していない経路は、`koke-gpu` の `export_semaphore` が fd < 0 を返して `attach` が何もせずに戻る場合(`sync.rs` / `submit.rs`)だけ。この経路は semaphore が完了済みのときにしか通らないので、早読みの原因にはならない。

**否定したこと**: kokeWM のプロトコル・age・damage・内容、kokeWM のバッファの修飾子、`sway -d`、direct scan-out(無効にしても 10/10 で失敗)、記録に残る GPU のハング、Wayfire でのスパイクの実行との時刻の一致。

## 結論と扱い

- kokeWM の同期の経路は変えない(ADR-015 はそのまま)。「fence の完了後に commit する」(cpuwait。失敗 0/20: `vb-gles2-cpuwait` 10/10、`vx-matrix-gles2-cpuwait` 10/10)は、負荷が present と同期していたので結果が交絡していて、失敗の大半は fence の完了後に起きていたので、修正として採らない。
- 次に起きたときに自分で分類できるように、診断を足す(計画の「段階 3 の gles2 の黒い画面」)。
- ユーザーの Wayfire(同じ iris の GL)への影響は、あり得るが確立していない。起きても 1 回の合成で、見た目だけで、次のダメージで直る(実機の DRM の swapchain は複数枚で、デスクトップはよく描き直す)。kokeWM の fence では防げない。確かめるなら、ユーザーの承認を得て、非公開の headless Wayfire のフィクスチャで同じ負荷を掛ける。

## 次の調べ(ホスト側。診断だけ)

- 負荷を掛けて、sway にだけ `INTEL_DEBUG=noccs` と `INTEL_DEBUG=nofc` を与え、A/B を交互に回す。失敗が消えれば、iris の swapchain バッファの aux / fast clear の経路が疑わしい(Mesa に報告する)。
- `scripts/sway-shim.c` の LD_PRELOAD の shim を広げ、lock の合成の直後に swapchain バッファを読み戻す。@13 のテクスチャを LINEAR の FBO に描いて読む。これで「描画が失われた」と「0 を読んだ」を分けられる。
- i915 の request / dma_fence の tracepoint は root が要る(ユーザーに頼む)。

## 追記: 一部だけ欠ける形(M1b G4、2026-10-02)

- G4 のレビューのゲートで、`nested_debug_invert_gles2` の最初の段(黒の上の 64x48 の白い反転の矩形)が 10 秒間 partial のままだった。許すようにした後の繰り返しでは、gles2 の `nested_debug` の 2 つの試験の 100 回中 8 回で、どれも最初の段(`gpu_delay` の模様の窓では、窓の 64x48 のうち対角線の右上の 1152 画素だけが出た)。診断はホストの合成の異常(再合成は 3072 画素を正しく出し、その間の kokewm の commit は 0、最後の commit は WRITE の fence が未完了)。
- 画面には矩形の右上の三角形だけがあった。縁は出力の左上と右下を結ぶ対角線(y ≈ 0.5625·x)で、行 4–37 に 1042 画素。kokeWM の encode のパスは全面の 1 つの三角形(`fullscreen.vert`)なので、kokeWM の描画の途中を読んでもこの縁にはならない。wlroots の gles2 のレンダラは面を 2 つの三角形の strip で描き、右上の三角形が先なので、sway の合成が後の三角形を失った形に合う。全面が黒くなる上の症状と同じ種類で、形だけが違う。
- 扱いは同じ(`nested_debug` もテストごとに 1 回だけ許す。`docs/architecture.md` の e2e の節)。許した後の bit depth を戻す合成と、その後の段は 8 回とも正しかった。その 1 回の生の成果物(撮影 `screen-clear.ppm`、再合成 `screen-recomposited.ppm`、`expected-clear.ppm`、`captures.log`、`kokewm.log`、`stats.log`)は `g4-invert-partial.tar.xz` にある。

## ファイル

- `results.txt`: 変種ごとの成否(`done pass=N fail=M`)。主なもの: `vx-matrix-gles2`(負荷あり、gles2)0/10、`vx-matrix-vulkan` 10/10、`vx-matrix-gles2-cpuwait` 10/10(交絡)、`vx-matrix-gles2-noscanout` 0/10、`vx-matrix-gles2-rerender` 10/10、`vx-swaybg*` 21/21、`vn-*-noimport` 0/10、`v0-long-matrix-swayd`(負荷なし)143/150。
- `scratch-instrumentation.patch`: 調査用の計装(製品には入れない)。CP3 の途中のツリー(削除した worktree `target/wt-flake`)に対する差分で、その後の診断(`write_fence_pending`、`attach_fence`、提示部の trace の行)と e2e の変更に置き換わった `koke-gpu` の `dmabuf/sync.rs`・`submit.rs`、提示部、e2e の `kokewm.rs`・`nested_pattern.rs`・`sway.rs` には、もう当たらない。環境変数 `KOKEWM_FLAKE_*` で、kokewm のフレームの中の重いパス、CPU の待ち、`IMPORT_SYNC_FILE` の省略、2 つ目のデバイスの負荷、角の印、sway の -d / rerender / direct scan-out の無効化 / swaybg、撮影の遅延と撮影ごとのログを切り替える。
- `scripts/`: 実行と解析の台本(`run.sh`、`drive*.sh`、`align.py` は kokewm と sway の時計を buffer の import で揃えて frame 4 の commit・fence・合成の時刻を並べる、`frames.py`、`failinfo.sh`、`sway-shim.c`)。パスは作業時の `target/tmp-flake`、`target/wt-flake`、`target/worker-flake` を指す。
- `g4-invert-partial.tar.xz`: 上の追記の、一部だけ欠けた 1 回(G4 のレビューの `nested_debug_invert_gles2`)の成果物のディレクトリそのまま(展開すると約 12 MB。画像は 1920x1080 の PPM)。
- 生のログと画像(約 1 GB)は、コミットしない `target/tmp-flake/<変種>/` と `target/e2e-work/mm-fail-*/` にある。

注(2026-12-15、公開のための片付け): 7 つのスクリプトの、作者のホームのディレクトリのパス(10 か所)は `~` で始まる形にした。ほかの行は変えていない。代入とコマンドの語の頭なので、シェルがそのまま展開する。
