# S2 スパイク: Vulkan で描いた GBM の dmabuf をホストの Wayland に渡す(2026-09-29)

計画 `docs/design/m1a-plan.md` の段階 0 の 5(S2 のスパイク、host 担当)の出典。
S2 のうちエージェントの確認(非表示の headless sway)をここで行った。ユーザーの確認(Wayfire)は、末尾のコマンドで 1 回行ってもらう。

- スパイクの本体: `target/scratch-nested-spike`(ワークスペース外の単独の cargo プロジェクト)。この節のファイルはその写し。
- 環境: Intel Arc A770(DG2、`/dev/dri/renderD128`)、sway 1.12(headless、wlroots)、rustc 1.98、ash 0.38.0、wayland-client 0.31.15、wayland-protocols 0.32.13、gbm 0.18.0。
- 見え方の正解(headless sway の grim がバッファと 1:1 に一致すること)は `../nested-oracle/` で確かめ済み。

## スパイクがすること(`src/`)

| 手順 | 実装 | 計画の該当箇所 |
|---|---|---|
| 接続と bind | `host.rs` `Host::connect`。wl_compositor v4、xdg_wm_base、zwp_linux_dmabuf_v1 v4、wp_fractional_scale_manager_v1、wp_viewporter が必須(ないと終了コード 5)。zxdg_decoration_manager_v1 はあれば SERVER_SIDE を要求。wl_output は起動時のものも後から来るものも min(host, 4) で bind し、global_remove で入っていた出力の leave を合成する | 「ホストに求めるもの」 |
| 形式 | 既定の feedback の形式表を pread で読み、main device を対象にする tranche だけを使う(`formats.rs`、INVALID を除く)。Vulkan で B8G8R8A8_UNORM を COLOR_ATTACHMENT にできる修飾子と交わし、XRGB8888、ARGB8888 の順に選ぶ | 「形式と import の検査」 |
| 受理の確認 | 候補ごとに 64x64 の GBM バッファを確保し、非同期の `create`(flags 0)と roundtrip で確かめる。`created` の wl_buffer は `event_created_child!` で受けてすぐ destroy する。4 修飾子 × 2 形式をすべて試し、受理された組だけで `create_immed` する | `HostConnection::probe_imports` |
| 確保 | GBM(`RENDERING`)で修飾子を 1 つだけ指定して確保し、返った修飾子が違えば失敗にする(暗黙の修飾子への退避を防ぐ) | Smithay の `GbmAllocator` の落とし穴 |
| 描画 | `gpu.rs`(`target/scratch-m1a-vkcore-r2` の ash コードを流用)。FP16 のシーンに模様(`pattern.rs`)を描き、dmabuf に encode する。1 フレーム 1 回の `vkQueueSubmit2` で timeline と SYNC_FD の binary semaphore を signal する。dmabuf は毎フレーム FOREIGN から取得し、FOREIGN(`GENERAL`)に返す | 1 フレームの流れ |
| implicit sync | submit の直後に SYNC_FD をエクスポートし、`DMA_BUF_IOCTL_IMPORT_SYNC_FILE(WRITE)` で dmabuf に付けてから attach する(CPU は待たない)。`wl_buffer.release` 後にスロットを再利用する前に、`EXPORT_SYNC_FILE(WRITE)` の sync_file を一時的な semaphore として import し、ALL_COMMANDS で GPU 側で待つ(`gpu.rs` `Gpu::submit`) | 同期、バッファの寿命 |
| 待ちの対照(`--force-pending-reuse`) | `slow_reader.rs`。別の VkInstance / VkDevice(別の GPU コンテキスト。キューの順序を共有しない)で、上限付きの重いパス(1024x1024 の全面描画を数百回。起動時に約 20 ms へ合わせる。GPU のクロックで実測 4–29 ms に揺れる)を出す。最初のアニメーションの最後のフレームが再利用になるとき、その sync_file を `IMPORT_SYNC_FILE(READ)` で解放済みの dmabuf に付けてから `EXPORT_SYNC_FILE(WRITE)` を取る。両方の sync_file を poll し、再利用の submit の完了が重いパスの完了より後であることを記録する(`forced_pending_reuse ... reuse_after_busy=`)。`--skip-forced-wait` はその 1 回だけ待ちを外す負の対照 | S2「再利用の前に EXPORT_SYNC_FILE(WRITE) を待つ」 |
| 提示 | attach → damage_buffer(全面)→ viewport の destination(論理サイズ)→ frame → ack(あれば)→ commit。`buffer_scale` は 1 のまま。バッファの大きさは fractional-scale の preferred_scale から round half away from zero(`geometry.rs`) | 大きさとスケール |
| 大きさ・修飾子の変更 | `vkDeviceWaitIdle` の後、ホストが持っていない(release 済みの)スロットはすぐ破棄し、持っているスロットは退役リストへ移して、その `wl_buffer.release` で破棄する(製品の release 駆動の寿命と同じ順序) | バッファの寿命 |
| CPU からのテクスチャの書き込み | クライアント役のテクスチャ(LINEAR の GBM)は mmap で書く。書く前後を `DMA_BUF_IOCTL_SYNC(START\|WRITE)` と `(END\|WRITE)` で囲む(dma-buf の uAPI の決まり) | — |
| configure と ack | `window.rs` の `AckQueue`。configure では ack せず、論理サイズが一致するバッファの commit に最新の一致 serial を載せる。最初のバッファには最新の serial を載せる。状態だけの configure は、描くものがなければバッファなしの commit で ack する。ack した serial 以前は到着順で捨てる | configure と ack |
| ペーシング | 最新の commit の frame callback の done だけを受ける(古い callback は捨てる)。configure では待たずに描く。非表示(どの出力にも入っていない)ときは約 1 Hz。1 秒 done が来なければ来たものとして扱う。ping には即 pong | ペーシング |
| 正解 | 模様は不透明で画素に揃った描画だけからなる。同じ操作列(`pattern::scene`)を CPU で塗り(`pattern::rasterize`)、表示が静止したら(アニメーションの終了後の frame done)`STATIC` の行と expected の PPM を書く | grim を正解にした比較 |

純粋な部品には単体テストがある(`cargo test --offline`: 22 件。ack の reducer、形式表、スケールの丸め、模様、dma-buf の ioctl 番号、sync_file の完了時刻の観測)。
ログの ack の検査 `check_acks.py` には `check_acks_test.py`(9 件)がある。
`cargo clippy --offline --all-targets -- -D warnings` と `cargo fmt --check` も通る。

## headless sway での確認(`run.sh` → `run.log`)

`run.sh` は、各組ごとに専用の `XDG_RUNTIME_DIR` で headless sway を起動する(`env -i`、`WLR_BACKENDS=headless`)。
ユーザーのデスクトップの `WAYLAND_DISPLAY` / D-Bus には触れない。スパイクは Vulkan の validation(core と同期検証 `VK_LAYER_VALIDATE_SYNC=1`)を有効にして動かす。
機械全体の上限は、`target/locks/e2e.lock` と `gpu-{0,1}.lock` の片方を `flock(1)` で取って守る。

組み合わせは `WLR_RENDERER` {gles2, vulkan} × 出力スケール {1, 1.5} × 修飾子 {LINEAR, 4_TILED, 4_TILED_DG2_RC_CCS, 4_TILED_DG2_RC_CCS_CC} の 16 通り。各組で次を行う。

1. 起動(論理 1280x800 から、sway のタイルで 1920x1080 の出力いっぱいへ)→ 静止 → grim と完全比較。
   最初のアニメーションの最後のフレームで、待ちの対照(上の表)を 1 回行う。ログに `pending=true` と `reuse_after_busy=true` がなければ失敗。
2. `fullscreen toggle` を 2 回(大きさの変わらない状態だけの configure)→ バッファなしの commit で ack が 2 回出ること → grim と完全比較
3. 出力を 1440x900 にする(リサイズの configure。ack はその大きさのバッファの commit に載る)→ grim と完全比較
4. 出力を 1920x1080 に戻し、スケールを 1 ⇔ 1.5 に変える(preferred_scale と configure)→ grim と完全比較
5. **スパイクを `SIGSTOP` で止めて**、解像度を 3 回変え、fullscreen を切り替え、1920x1080 に戻す(sway のトランザクションの期限 200 ms より長く間を空ける)→ `SIGCONT` → grim と完全比較。
   configure が 2 つ以上たまった状態で ack した commit が 1 つ以上なければ失敗。続けて fullscreen を戻す(状態だけの configure)。
6. ワークスペースを移って戻る(activated の変化。状態だけの configure)→ grim と完全比較
7. `swaymsg kill`(xdg_toplevel.close)→ 終了コード 0
8. `check_acks.py` で spike.log の ack の順序を機械的に確かめる。
   - バッファ付きの ack は、pending の serial で、その target がその commit の viewport の destination と等しく、同じ target のより新しい serial が pending にないこと。
   - ack のないバッファの commit の後に、その大きさの serial が pending に残らないこと(ack の取りこぼし)。
   - バッファなしの ack は、target が今の surface の大きさと等しい、最新の一致する serial であること。
   - 終了時に pending の serial が残っていないこと。
   - どれかが崩れれば失敗。e2e のフィクスチャも同じ検査を使う予定(open issue)。

結果(`run.log`)
- **16 組すべてで、6 回の grim 比較(計 96 回)が完全一致**(最大差 0。1920x1080 と 1440x900、ホストのスケール 1 と 1.5、gles2 と vulkan、4 修飾子)。失敗 0。
- **待ちの対照(16/16)**: 強制した再利用では `EXPORT_SYNC_FILE(WRITE)` が `pending=true` で、再利用の submit は重いパスの完了の 0.27–5.41 ms 後に完了した(重いパスは再利用の submit の 4.4–22.3 ms 後に完了)。その直後の静止画も grim と完全一致した。
  - 負の対照(`neg-control.log`、`--skip-forced-wait`、4 組): 待ちを外すと、再利用は submit の 1.8–3.2 ms 後に完了し、重いパス(6.4–16.4 ms 後)より先に終わった(4/4 で `reuse_after_busy=false`、run.sh が失敗にする)。**それでも grim は 4/4 で完全一致した**。つまり grim の比較だけでは待ちの有無を区別できず、区別しているのはこの時刻の検査である。
  - 重いパスは dmabuf を読まない(fence だけを付ける)。確かめているのは「付いた fence を import した semaphore で本当に待つこと」。別のデバイスが実際に読む内容が保たれることは S1 の手順 6(`spike_gate`)で確かめる。
- ack の順序(`check_acks.py`): 16/16 で失敗 0。止めている間に sway は configure を 5 つ送り(どの組でも serial 12, 14, 16, 17, 19。大きさは 1066x600 → 853x682 → 1120x700 → fullscreen → 最終)、スパイクは再開後の最初の commit で最新の一致する 19 だけを ack した(pending 5)。古い 4 つは捨てた。sway は接続を切らなかった(知らない serial への ack は wlroots では致命的)。
- fullscreen の切り替え 2 回で、どの組でもバッファなしの ack が 2 回。fullscreen を戻して 1 回。ワークスペースの往復でも 2 回。
- 終了コード 0(16/16)。validation のメッセージ 0 件(16/16。2 つ目のデバイスも含む)。sway のログに `Failed to upload` などの import の失敗なし。
- 16 組の合計(`SUMMARY` の和): commit 3856、バッファ付きの ack 80、バッファなしの ack 80、release 3840、再利用 3744、swapchain の枯渇 0、飢餓による疑似 done 0、確保し直し 64、退役リストから release で破棄 48。
- **implicit sync**: attach の時点で描画の fence が未完了だった commit は 3856 / 3856。描画は本当に非同期で、fence は attach の時点で未完了だった。静止した後の結果は正しかった。
  ただし grim はどれも静止の後(静止したフレームの frame done の後)に撮るので、この一致は「ホストが implicit fence を待ってから読んだ」ことの証拠にはならない。IMPORT_SYNC_FILE を外しても一致した可能性が高い。IMPORT の効果は、S1 の独立した読み手(`EXPORT_SYNC_FILE(READ)` を待って読む)で確かめる。
- 再利用の前の `EXPORT_SYNC_FILE(WRITE)` が未完了だった回は 31。強制した 16 回に加えて、自然に 15 回あった。15 回はどれも、止めていたスパイクを再開した直後の 2 回目の描画だった(止めている間ホストが持っていたスロット。未完了の fence がどれかは特定していない)。
- 非同期の `create` の検査は、両形式 × 4 修飾子のすべてが `created`(計画の予想どおり、wlroots の既定の検査はほぼ必ず受理する)。

## Wayfire のモードの予行(`cycle.sh` → `cycle.log`)

ユーザーに渡すコマンドと同じモード(`--modifier all`、アニメーションを止めない)を headless sway(gles2、スケール 1.5)で 14 秒動かした。
- 3 秒ごとに LINEAR → 4_TILED → RC_CCS → RC_CCS_CC → LINEAR と切り替え、そのたびにバッファを確保し直した。途中でスケールを 1 に変えた。
- commit 876 回 / 約 14 秒(frame callback で 62.5 Hz にそろう。wlroots の headless の出力は 16 ms の整数のタイマで frame を出す: `backend/headless/output.c` の frame_delay。2026-09-30 に 60 Hz から直した)、枯渇 0、validation 0 件、終了コード 0。
- 確保し直し 6 回のうち 5 回で、ホストが持っていたスロットを退役リストへ移し、5 回とも後の release で破棄した(`retired_on_release=5`)。

## 気づいたこと

- sway はワークスペースを移っても `wl_surface.leave` を送らなかった(enter は起動時の 1 回だけ。activated の変化の configure は来る)。非表示の間引きは sway では試せていない。Wayfire の最小化で確かめてもらう。
- sway はタイルした窓の configure に `maximized` の状態を付ける。
- sway の IPC ソケットのパス(`$XDG_RUNTIME_DIR/sway-ipc.<uid>.<pid>.sock`)が `sun_path`(108 バイト)に収まらないと、sway は起動に失敗する。最初の版の run.sh は長いディレクトリ名でこれを踏み、該当の組が「接続できない」で失敗した。e2e のフィクスチャ(`target/e2e-rt/<pid>-<n>`)は短いので問題ないが、名前を長くしないこと。
- **説明のつかない 1 回(既知のフレーク)**: 開発中の最初の試行(gles2、スケール 1、LINEAR)で、最初の grim が左上の 1280x800(最初のバッファの大きさ)の範囲だけ黒く、残りは模様と一致した(直後にもう一度撮っても同じ)。その後の手順の比較はすべて一致した。画像とログは上書きされて残っていない。
  - 起きたのは最初の確保し直し(1280x800 → 1920x1080)の直後。当時のスパイクは、ホストがまだ持っているスロット(attach 中のバッファを含む。sway がトランザクションのために保存していたかもしれない)の wl_buffer と GBM の BO をその場で破棄していた。プロトコル上は合法だが、製品の release 駆動の寿命とは違い、この瞬間に特有のスパイクの動きだった。
  - そこで、ホストが持っているスロットは退役リストへ移し、release で破棄するようにした(上の表)。
  - この版で、最初の手順だけを g1-linear で 50 回繰り返した(`INITIAL_ONLY=1 REPEAT=50`、`loop50.log`): 50/50 が完全一致、待ちの対照も 50/50。50 回とも、最初の確保し直しで 1 スロットが退役し、その release で破棄された。
  - 前の版でも、同じ起動の手順だけを 11 回、行列全体をのべ 130 組以上繰り返して再現しなかった。原因は特定できていないので、既知のフレークとして残す。
  - run.sh は不一致のとき、1 秒後に撮り直し、両方の画像と expected、sway.log、spike.log を `mismatch-*` に残す。e2e のフィクスチャも、不一致のときは grim、expected、sway.log を残すこと。

## 計画からの逸脱(スパイクであるため)

- 毎フレーム全面を描き直す(buffer age と部分的なダメージは使わない)。damage_buffer も全面。
- 大きさや修飾子が変わったときは `vkDeviceWaitIdle` の後でバッファとシーンを作り直す(製品は CPU で待たない)。ホストが持っているスロットの破棄は release まで遅らせる(製品と同じ)。
- 修飾子は段階(LINEAR → +4_TILED → …)ではなく 1 つずつ指定する(`--modifier <名前>`)。4 つを個別に確かめるため。`--modifier all` は一定時間ごとに切り替える。
- バッファなしの commit は ack だけを載せ、frame callback は要求しない(計画の `commit_without_buffer` は frame の要求も載せうる)。
- ペーシングは `HostFrameClock` の最小限の写し(描くのは damage があり frame done を待っていないとき、configure では待たない、非表示は 1 Hz、飢餓 1 秒)。
- GPU のロックは `GpuTestEnv` ではなく、run.sh と cycle.sh が `flock(1)` で同じファイルを取る(計画の「段階 0 の S2 のスパイクは flock(1) で」のとおり)。e2e と同じく e2e.lock と GPU スロット 1 つを取る。10 分で取れなければ、どちらも終了コード 1 で終わる。
  待ちの対照の 2 つ目の VkDevice は同じプロセスの中なので、同じスロットの中で動く(計画の `SecondDevice` と同じ扱い)。重いパスは描画回数で上限を付け、1 回あたり約 20 ms。
- 待ちの対照のために、スパイクは最後のフレームの前に CPU で重いパスの完了を poll で待つ(1 組に 1 回、数十 ms)。製品は CPU で待たない。
- スパイクは壁時計(`Instant::now`)を直接読む(リポジトリの clippy.toml の禁止を crate 単位で外した)。

## 再現

```sh
cd ~/git/kokeWM/target/scratch-nested-spike
export CARGO_BUILD_JOBS=4 TMPDIR=~/git/kokeWM/target/tmp-s2
# SPIR-V(コミットした .spv はこれで作ったものとバイト単位で一致する)
for s in quad.vert solid.frag texture.frag fullscreen.vert encode.frag; do glslc --target-env=vulkan1.3 -O shaders/$s -o shaders/$s.spv; done
cargo build --offline
cargo test --offline && python3 check_acks_test.py
./run.sh > run.log      # 16 組、約 3 分。RENDERERS / SCALES / MODS で絞れる
./cycle.sh > cycle.log  # Wayfire のモードの予行
RENDERERS=gles2 SCALES=1 MODS=linear INITIAL_ONLY=1 REPEAT=50 OUT=$PWD/loop50 ./run.sh > loop50.log     # フレークの再現の試み(約 1.5 分)
SPIKE_ARGS=--skip-forced-wait RENDERERS="gles2 vulkan" SCALES=1 MODS="linear rc_ccs_cc" INITIAL_ONLY=1 OUT=$PWD/neg ./run.sh > neg-control.log  # 負の対照(失敗するのが正しい)
```

## ユーザーの確認(Wayfire。エージェントは実行しない)

普段の Wayfire のターミナルで 1 回実行する(約 90 秒で自動で終わる。窓の閉じるボタンでも終わる)。

```sh
VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json ~/git/kokeWM/target/scratch-nested-spike/target/debug/nested-spike --modifier all --cycle-secs 15 --anim-frames 0 --exit-after 90 --validation 2>&1 | tee ~/git/kokeWM/target/scratch-nested-spike/wayfire-run.log
```

(2026-09-30 の注: このコマンドには `VK_LAYER_VALIDATE_SYNC=1` がない(run.sh と cycle.sh にはある)ので、同期検証は無効だった。また tee で終了コードが残らない。次に実ホストで動かすときは、`VK_LAYER_VALIDATE_SYNC=1` を足し、出力はファイルに書いて終了コードも残す。)

- 窓のタイトルに今の形式と修飾子が出る(`kokeWM nested spike [XR24 linear]` など)。15 秒ごとに linear → 4tiled → rc_ccs → rc_ccs_cc と変わる。
- 見てほしいこと
  - どの修飾子でも、模様(256 画素ごとのタイル、四隅の赤・緑・青・白、1 画素の黄色の枠、左右に動くマゼンタの四角)が崩れず、黒くも古くもならないこと。
  - DP-4(1.0)と DP-2(1.5)の間をドラッグしても、どちらでもぼやけずにくっきり表示されること(スパイクはホストの物理画素と 1:1 のバッファを渡す)。
  - リサイズに追従すること、閉じるボタンで終わること。最小化も 1 回試してほしい(最小化の間の enter / leave と commit の頻度は、後でログの `t_ms` から調べる。
    スパイクは leave を受けたときだけ 1 Hz に間引くので、Wayfire が最小化で leave を送らなければ空回りしうる。それ自体が M1a のペーシングの設計の入力になる)。
- 終わったら `wayfire-run.log` の場所を教えてほしい(`validation messages counted: 0` と、`SUMMARY` の行を確かめる)。

## ユーザーの確認の結果(Wayfire、2026-09-30)

ユーザーが上のコマンドを 1 回実行した(報告は「動作しているようです」)。ログは `wayfire-run.log.xz`(元は `target/scratch-nested-spike/wayfire-run.log`、26044 行)。エージェントがログを解析し(protocol / buffers / pacing の 3 観点と、主要な主張を検算した批評役)、Wayfire のソース(`~/git/wayfire` 4c34a7bf)と突き合わせた。

**ログで確かめられたこと**
- プロトコル: configure は 7 つ(すべて大きさ 0x0。状態は [] と activated だけ)で、どれもちょうど 1 回 ack された。3 つはバッファに載せ、4 つはバッファなしの commit。ack の時点で保留は常に 1 つ、serial は真に増え、終わりに保留は残らない。`check_acks.py` は ok。最初のバッファが最初の configure に ack した。接続は最後まで切れず、exit-after で終わった。SSD は許可された。
- probe: 8/8 が created(XR24 / AR24 × linear、4tiled、rc_ccs、rc_ccs_cc)。XR24 を使い、15 秒ごとに linear → 4tiled → rc_ccs → rc_ccs_cc → linear → 4tiled と切り替えた(commit はそれぞれ約 2160)。
- 大きさ: 全 12987 commit で buffer = round_half_away(1280x800 × preferred_scale)、viewport の destination は 1280x800。DP-2(1.5)で 1920x1200 @ 180、DP-4(1.0)で 1280x800 @ 120。最初のフレームは 120 で描き(t=3)、enter と preferred_scale 180 の後に 1.5 で描き直した(t=6)。
- ペーシング: ホストの frame done 1 回に commit 1 回。DP-2(VRR、モードは 143.998 Hz)だけの間は 143.92/s の一定の格子(12559 間隔のうち 12557 が 1 フレーム)、DP-4 だけの間は 60.0/s。frame done を待たずに commit したのは、preferred_scale の変化の直後の 3 回だけ(スパイクの `dirty` の経路)で、その古い done は次のホストのフレームで新しい done と一緒に届き、無視された。飢餓 0、枯渇 0。
- バッファの寿命: 確保し直し 9 回で、ホストが持っていたスロットの合計 9 つを退役リストに移し、9 つとも release で破棄した(新しい世代の最初の commit の直後)。定常では 2 スロットを交互に使い、同時に生きていたバッファは最大 3(ホストが 2 つ持つ瞬間があった)。release の後の `EXPORT_SYNC_FILE(WRITE)` が未完了だったことが実ホストで 1 回あり(3 出力の区間、直前の commit から 1 ms)、GPU で待った。attach の時点で描画の fence が未完了の commit は 12987/12987。
- core の validation のメッセージは 0(同期検証は無効だった。上の注)。

**ログで確かめられないこと**
- 画素の正しさとホスト側の import の成否(Wayfire のログがなく、`--anim-frames 0` なので grim もない)。根拠はユーザーの目視だけ。DP-4 に単独でいたのは約 1 秒(4tiled だけ)。
- ユーザーの目視の報告(2026-09-30 の質問への回答): どの修飾子でも模様の崩れも黒い画面もなかった。リサイズ・最小化・閉じるボタンは試していない。残りは CP3 の kokewm の確認にまとめる(ユーザーの決定)。
- 残りは CP3 の kokewm の Wayfire での確認(`../cp3-wayfire/README.md`)で確かめた。下の「frame done の合算」は、そこで move-drag の間だけのことと分かった(Wayfire の `remove_output_limits = false` では、落とした窓は 1 つの出力に属する)。最小化の間は frame done が来ず、約 1 Hz は飢餓による。

**この実行で試されなかったこと**
- リサイズ(configure はすべて 0x0)、最小化(入っている出力の集合は一度も空にならなかった)、閉じるボタン(exit-after で終了)、ワークスペースの移動、別の窓で覆うこと、2 出力にまたがせて静止させること、configure がたまる場合、出力の抜き差し。
- したがって「非表示のサーフェスの frame callback に Wayfire がどう答えるか」は未確認のまま。

**実ホストで分かったこと(設計への入力)**
- **2 出力に見えている窓の frame done は、両出力の合算になる。** ドラッグで DP-2 と DP-4 にまたがった間は 205–211/s(間隔 1–9 ms、一部は DP-4 の vsync に揃う)。Wayfire は面が見えている出力ごとに render instance を作り、各出力のフレームで frame done を送る(`src/view/wlr-surface-node.cpp`)。P1(frame done 1 回に commit 1 回まで)は保たれるが、どの出力が表示できるより多く描き、クライアントの frame callback も不規則になる。
- **enter は「画面に出ている」証拠にならない。** ドラッグの間、窓と重ならない HDMI-A-2 にも enter した(Wayfire の move-drag は面を全出力で見えるものとして扱う。render instance のコンストラクタが enter を送る)。
- **preferred_scale は、入っている出力のうち最大のスケール**(`guess_primary_output`)。ドラッグの間は 1.5 のままで、スケールが下がるのは 1.5 の出力を離れたときだけ。スケールの違う出力へ落とすたびに、バッファ全体を確保し直す。
- enter / leave、preferred_scale、configure は同じ dispatch で届く(同じ t_ms)。まとめて適用してから 1 回描く製品の構造が要る。
- ドラッグのたびに activated の configure が 2 往復する(途中で外れ、落とすと戻る)。状態だけの ack はよく通る経路。
- Wayfire は xdg_shell を v6 で作るが `set_suspended` を呼ばないので、`suspended` による非表示の検出は Wayfire では役に立たない。
- ソースを読む限り、Wayfire が見えない面にその場で frame done を送るのは configure のトランザクションの間だけで、ふだんの frame done は面が重なる出力のフレームにだけ届く。最小化の間は恐らく frame done が来ず、1 秒の飢餓で約 1 Hz になる(ログでは未確認)。
- 実ホストの frame の頻度は 60 Hz ではない(DP-2 143.92 Hz、DP-4 60 Hz、またいだ間は約 205 Hz)。headless sway の e2e のホストは 62.5 Hz。

注(2026-12-15、公開のための片付け): この README の手順と 2 つのスクリプトの、作者のホームのディレクトリのパス(6 か所)は `~` で始まる形にした。ほかの行は変えていない。
