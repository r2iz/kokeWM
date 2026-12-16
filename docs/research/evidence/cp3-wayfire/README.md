# CP3 の Wayfire での確認(M1a 段階 3、2026-09-30)

ユーザーが CP3 のコミット(06391ef)の kokewm を、普段の Wayfire でネストモードで動かした(約 118 秒、終了コード 0)。S2 のスパイクで残った操作(リサイズ、最小化、閉じるボタン、ワークスペースの移動、覆うこと、静止してまたぐこと)と、kokewm 自身の表示を確かめた。

```sh
KOKEWM_LOG='debug,kokewm_core::backend::nested::host=trace' VK_LAYER_VALIDATE_SYNC=1 \
  VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json \
  target/debug/kokewm --backend nested --validation on --census-check \
  --stats target/cp3-wayfire/stats.log --run foot --run 'vkcube --wsi wayland'
```

- `kokewm.log.xz`: ログ(色の制御文字を除いたもの。26452 行)。`stats.log.xz`: `--stats`(11242 行)。
- 注(2026-12-13、公開のための片付け): `kokewm.log.xz` を詰め直した。伏せたもの: ホームのディレクトリのパス(1 行、1 か所)は `~` で始まる形にした。行の数は変わらない。xz の設定(プリセットと CRC64)はもとと同じ。`stats.log.xz` は変えていない。
- 解析は 3 観点(操作の区間、ペーシングと非表示、資源と終了)と、主要な数値を検算した批評役で行った。スクリプトはコミットしない `target/tmp-cp3wf/`。
- stats の `seq` とホストの `commit=N` は、seq 3 の skipped のため、N ≥ 3 で 1 ずれる(seq = N + 1)。時計は、`host frame done commit=N` の行と stats の `t_frame_done` を 10040 組すべて対応させて揃えた(ずれ −0.91〜+0.013 ms)。

## 結果

**ログで確かめられたこと**
- 終了: 閉じる操作(xdg_toplevel.close)で終わり、終了コード 0。`--census-check` の成否と GPU の完了は終了コードから言える(失敗すれば 3 と 1)。WARN と ERROR の行は 0(`--validation on` は終了コードを変えないので、validation のメッセージが 0 であることは ERROR の行がないことから言える。対象は kokewm 自身の Vulkan だけ)。foot と vkcube のプロセスは後で残っていなかった。
- configure と ack: configure 1304 個(1292 個は [activated]、11 個は []、1 個は [maximized, activated])が、それぞれちょうど 1 回、バッファ付きの commit で ack された。遅れは p50 1.04 ms、p99 1.86 ms、最大 3.63 ms。保留は常に 1 個までで、ack の前にホストのフレームを待ったことは 0 回。
- 大きさ: 幾何の変化 1288 回すべてで buffer = round(論理サイズ × スケール)。最大化(1914x1001)は 1.38 ms、戻しは 1.48 ms で ack された。対話的なリサイズは入力の間隔(80–138 configure/秒)に、144 Hz の DP-2 でも 60 Hz の DP-4 でも追従した。
- ペーシング: P1(frame done と飢餓の 1 区間に、ack のない commit は 1 回まで)は 10052 区間すべてで守られた。提示 11241 回はすべて submitted(枯渇、再試行、失敗は 0)。同時に描画中のフレームは最大 2。DP-2 だけの間は約 143.7 回/秒、DP-4 だけの間は約 59.7 回/秒。
- 表示(ユーザーの目視): リサイズ(ゆっくり、速く)、最大化と戻し、最小化からの復帰、画面の間のドラッグで、崩れはなかった。

**S2 の問いへの答え**
- **最小化**: Wayfire は、まず states=[] の configure を送り、squeezimize のアニメーション(500 ms)の後に全出力の leave を送る(3 回とも、0.52–0.53 秒後)。最小化の間の frame done は 0(10.76 秒)。kokewm は飢餓(1 秒)で 1.002 秒ごとに commit し(10 回)、1 回あたりの起床は 5–6 で、空回りしなかった。復帰では enter と [activated] が同じ dispatch で届き、Wayfire は保留していた callback を一度にすべて done にした(11 個。最新だけを数える host.rs の規則が要る)。復帰の ack の commit は enter の 2.1 ms 後。
- **約 1 Hz の源は飢餓で、非表示の間引きではない。** `hidden:` の行は 0。`HostFrameClock` の間引きは frame done を待っていない間だけ働き、Wayfire は非表示の面の callback を done にしないので、飢餓(1 秒)が先に来る。どちらも 1 秒なので結果は同じ。
- **ワークスペースの移動**(ユーザーは行ったと回答): leave は来ない。frame done は止まり(候補の区間で 3.70 秒)、飢餓で約 1 Hz になった。窓は entered のまま。
- **覆うこと**(ユーザーは行ったと回答): ログでは判別できない。この Wayfire は `enable_opaque_region_damage_optimizations = false` なので、覆われた面にも出力の頻度で frame done が来る。kokewm とそのクライアントは、覆われていても 60–144 Hz で描く(減らす信号がない)。
- **フォーカスの移動**(ユーザーは行ったと回答): states=[] の configure だけで、frame done は続く。
- **静止してまたぐこと**: この Wayfire(`remove_output_limits = false`)ではできない。窓は 1 つの出力に属し、境界で切れて見えた(ユーザーの回答)。落とした後は毎回 1 つの出力だけに entered。
- **frame done の合算**: move-drag の間だけ(Wayfire はドラッグの間、窓と重ならない HDMI-A-2 も含めて全出力に enter する)。6 回のドラッグで 152–161 回/秒(DP-2 だけの約 144 より多い)。S2 の 205–211 回/秒もドラッグの間の値だった。

**リスクと設計への入力**(計画の「CP3 の Wayfire の確認の結果」)
- リサイズの間、configure に 1 つずつすぐバッファで答えるので、1 ホストフレームに最大 6 回 commit し、ホストのバッファを 2232 個確保した(最大 232 個/秒、1 つ最大 2271x1442)。古い frame done は 1200 個。枯渇はなく、同時に未 release は最大 3、終了時の台帳は 0。遅い GPU や大きな窓では確保の負荷になりうる。
- Wayfire はドラッグのたびに全出力に enter するので、preferred_scale が 1.5 に上がり、DP-4 から DP-4 へのドラッグでもバッファを 2 回確保し直す。
- 終了時に成功の要約の行がなく、クライアントの終了の行もない。正常な終了は終了コードと ERROR の行がないことからしか言えない。
