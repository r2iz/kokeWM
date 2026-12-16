# R: M1a の受け入れの重い実行(M1a 段階 5、2026-10-01)

R は段階 5 の計画(`docs/design/m1a-plan.md` の「段階 5 の実装計画(第 9 版)」の 3 の 5 とその手順、4.2、10)の重い実行の回: 開閉 50 回(2 ホスト)、4K の計測(M1)を 3 回、P2(M2)を 2 回、shm の読み(M3)を 1 回。統合担当が、CP5 の候補の木 `bdd7e79b1a40-e3b0c44298fc-e3b0c44298fc`(コミット bdd7e79 そのもの。変更も追跡外のファイルもない)で、1 つずつ単独で順に回した(1 回の許可でまとめて回す。計画の 9 の 2)。計測の間、エージェントの他の作業は動かしていない。shm の読みを切り替えた後、当たる項目(M3 と開閉 50 回)を CP5 の候補 2 の木 `873ffe4dce5f-e3b0c44298fc-e3b0c44298fc` でやり直した(下の「CP5 の候補 2 でのやり直し」。ファイルは `candidate2/`)。

- 計測の数字は、すべて下のファイルから写した(統合担当の抜き出しを、ファイルと照らして確かめた)。ほかから取ったものは、その場で出所を書いた: 環境の節の CPU の数、ヒープの大きさ、公称の帯域、load average(統合担当が見た値と公称の値。候補 2 の節の load average も統合担当が見た値)、M1 の 1 画素 40 バイトの内訳(テストのソース)、nix の版(`Cargo.toml`)、M1a のセッションの事実(DP-2 の 4K60 と取りこぼし。`tty-s3a/`、`tty-s3/`、`tty-s3b/` の README)、ceil(1.5) = 2(計画)、スケール 1.5 の 5120x2880 の読みの見積り(M3 からの計算で、測っていない)、候補 2 の節の glibc の mmap の閾値の話(`measure_shm_copy` の doc)。
- M1–M3 は計画の計測の名前。マイルストーンの M2 は「マイルストーン M2」と書く。
- 「CP5 の候補 2 でのやり直し」の節より前の R の数字(開閉 50 回、M1–M3。「M3 の決定」の節の数字と見積りを含む)はすべて bdd7e79 のもの。CP5 のゲート(候補のコミットの前の作業木)と C のプローブ(kokewm の木の外の C のプログラム)の数字は別で、出所はそれぞれの節に書いた。M3 と開閉 50 回は、shm の読みを切り替えた CP5 の候補 2(873ffe4)でやり直した(下の「M3 の決定」と「CP5 の候補 2 でのやり直し」)。M1 と M2 は shm を通らないのでやり直していない(bdd7e79 の数字のまま。候補 2 はその経路を変えない)。

## 環境

- `versions.txt`: 木の ID、コミット、記録の時刻(2026-10-01T08:25:40+09:00)、mesa と vulkan-intel 26.2.3、vulkan-icd-loader と vulkan-validation-layers 1.4.357、カーネル 7.2.2-1-cachyos-bore、rustc 1.98.1、CPU の governor は powersave。
- GPU は Intel Arc A770(DG2)。device local のヒープは 16 GB(統合担当の vulkaninfo で memoryHeaps[0] が 15.91 GiB)、公称のメモリ帯域は 560 GB/s。M1 の result.txt はドライバの Vulkan の版を 1.4.354 と書く。
- CPU は 20 で、各計測の前の 1 分の load average は 6.4–8.5(どちらも統合担当が見た値で、ファイルには残していない)。ユーザーのデスクトップは動いたまま(ユーザーのアプリと、CPU を 1 つ使い切るプロセス)で、計画の 3 の 5 の「デスクトップが静かな間に」より負荷がある。数字はこの負荷の下のもの。これは計画の手順からの逸脱で、ユーザーはこの負荷の下の数字を受け入れた(【承認済み 2026-10-01】。計画の段階 5 の 9 の 14 と 11)。

## 回したもの

| 項目 | コマンド | 被験体 | validation | 結果 |
|---|---|---|---|---|
| 開閉 50 回 | `scripts/check-gpu.sh -p kokewm --run-ignored only nested_acceptance_clients_churn_gles2`、同じ形の `_vulkan` | debug の e2e の被験体 | fatal(`Launch` の既定)、`--census-check` | `runs/churn-{gles2,vulkan}/` |
| M1(4K)× 3 | `scripts/check-gpu.sh -p koke-render --run-ignored only --cargo-profile release measure_4k_fp16_frame` | release、debug assertions off | off(`GpuTestEnv::for_timing`) | `m1/run{1,2,3}-result.txt` |
| M2(P2)× 2 | `scripts/check-gpu.sh -p kokewm --run-ignored only nested_pacing_p2_latency` | debug の `target/e2e-subject/debug/kokewm` | `--validation off`(`--census-check` は残す) | `m2/run{1,2}/{Gles2,Vulkan}/p2.txt` |
| M3(shm) | `scripts/capped.sh --mem 8G -- cargo test --offline --release -p kokewm-core --lib -- --ignored --exact vk_smithay::renderer::shm::tests::measure_proc_self_mem_read_4k --nocapture` | release、debug assertions off | GPU を使わない | `m3/measure_proc_self_mem_read_4k.txt` |

- e2e の被験体は check-gpu.sh が木の ID 付きでビルドした(H1)。開閉と P2 の kokewm.log はすべて `kokewm starting build=bdd7e79b1a40-e3b0c44298fc-e3b0c44298fc`。
- kokewm.log の時刻では、開閉は 08:25–08:33、P2 は 08:43–08:44(JST)。M1 と M3 の出力には時刻がない。

## ファイル

- `versions.txt`: 上の環境。
- `m1/run{1,2,3}-result.txt`: M1 の `target/gpu-artifacts/measure_4k_fp16_frame/result.txt` の写し(実行ごとに上書きされるので、各回の後に写した)。
- `m2/run{1,2}/{Gles2,Vulkan}/p2.txt`: M2 の p2.txt の写し(同じ)。
- `m3/measure_proc_self_mem_read_4k.txt`: M3 の標準出力の行。
- `shm-probe/`: M3 を位置づけるために、統合担当が M3 の後に書いた C のプローブ(`probe.c`)とその結果(`results.txt`)。下の M3。
- `runs.tar.xz`(一覧は `tar -tJf runs.tar.xz`、1 つを読むには `tar -xJOf runs.tar.xz <パス>`):
  - `runs/churn-{gles2,vulkan}/`: 開閉の e2e の成果物。`kokewm.log`(kokewm の info までのログと、提示部の commit の trace(target は `kokewm_core::output::nested::presenter`)と、ホストへの接続の wire のログ `->` / `<-`。debug の行は記録しない)、`stats.log`(フレームごとの stats の行)、`clients.log`(クライアントの出力。protocol error の検査が読む)、`captures.log`(ホストの画面の取り込みの記録。窓が出たこと、消えたことの判定)、`sway.log`(ホストの headless sway)、`kokewm.out`(準備の行)、空の `dbus.log`。
  - `runs/m2-run{1,2}/{Gles2,Vulkan}/`: P2 の e2e の成果物のディレクトリ全体(`kokewm.log`、`stats.log`、`vkcube.log`、`p2.txt`、`sway.log`、`kokewm.out`、空の `dbus.log`)。
  - `runs/logs/`: 各項目の check-gpu.sh / cargo の出力(`churn-{gles2,vulkan}.log`、`m1-run{1,2,3}.log`、`m2-run{1,2}.log`、`m3.log`)と、CP5 のゲートのログ(`cp5-check.log` は `scripts/check.sh`、`cp5-gpu.log` は `scripts/check-gpu.sh`)。
- `candidate2/`: CP5 の候補 2 でのやり直し(下の節)。
  - 注(2026-12-13、公開のための片付け): この `runs.tar.xz` を詰め直した。伏せたもの: ホームのディレクトリのパス(3 つのログ(`churn-gles2.log`、`cp5-check.log`、`cp5-gpu.log`)と、P2 の 4 つの `kokewm.log` と 4 つの `p2.txt`、35 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にし、メンバーを名前の順に並べた。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
- `sway.log` の [ERROR](gles2 のホストの `eglQueryDevicesEXT` の EGL_BAD_ALLOC 2 行と、両ホストの `Failed to get backend DRM FD` 1 行)はホストの sway の行で、e2e の判定は読まない(起動に失敗したときに表示するだけ)。

## 結果

**開閉 50 回**(受け入れ 1 と 6。L5)
- 2 ホストとも PASS(gles2 227.973 s、vulkan 227.672 s)。foot、vkcube、weston-simple-dmabuf-feedback、gtk4-demo を 50 回ずつ開いて閉じた(captures.log は、各クライアントで窓が出た 50 回と消えた 50 回)。
- kokewm の終了の要約は 2 つとも `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=0 device=destroyed`(`--validation fatal --census-check`)。
- clients.log の protocol error は 0。kokewm.log の WARN は許可リストの calloop の「Received an event for non-existent source」だけ(gles2 で 58、vulkan で 73)で、ほかの WARN と ERROR は 0。

**M1: 4K FP16 のフレーム**(受け入れ 7。release、validation off)

シーンは 3840x2160 の FP16(clear と、960x1080 のテクスチャ 8 枚の blend。全面ダメージ)で、ARGB8888 RC_CCS_CC に全面 encode する。30 フレームの暖機の後、(a) 1 フレームずつ 600、(b) 2 フレームを並べて 600。ms で p50 / p99 / max。

| 回 | (a) CPU(frame() から finish() の戻り) | (a) finish() から fence(GPU 時間の上限) | (a) finish() の戻りから fence(ほぼ GPU 時間) | (b) 完了の間隔 |
|---|---|---|---|---|
| 1 | 0.048 / 0.120 / 0.178 | 0.647 / 1.607 / 1.851 | 0.595 / 1.534 / 1.790 | 0.555 / 0.832 / 0.904 |
| 2 | 0.065 / 0.162 / 0.195 | 0.657 / 1.828 / 4.170 | 0.571 / 1.764 / 4.073 | 0.556 / 1.161 / 2.381 |
| 3 | 0.049 / 0.141 / 0.200 | 0.640 / 1.358 / 2.006 | 0.587 / 1.298 / 1.946 | 0.554 / 0.858 / 1.015 |

予算に占める割合(p50 / p99 の %。60 Hz は 16.667 ms、144 Hz は 6.944 ms):

| 回 | CPU 60 Hz | CPU 144 Hz | 戻りから fence 60 Hz | 戻りから fence 144 Hz | (b) 60 Hz | (b) 144 Hz |
|---|---|---|---|---|---|---|
| 1 | 0.3 / 0.7 | 0.7 / 1.7 | 3.6 / 9.2 | 8.6 / 22.1 | 3.3 / 5.0 | 8.0 / 12.0 |
| 2 | 0.4 / 1.0 | 0.9 / 2.3 | 3.4 / 10.6 | 8.2 / 25.4 | 3.3 / 7.0 | 8.0 / 16.7 |
| 3 | 0.3 / 0.8 | 0.7 / 2.0 | 3.5 / 7.8 | 8.5 / 18.7 | 3.3 / 5.1 | 8.0 / 12.4 |

- 3 回の p50 はそろう(戻りから fence 0.571–0.595 ms、(b) 0.554–0.556 ms)。p99 は回ごとに違う(戻りから fence 1.298–1.764 ms)。
- 外れ値: 2 回目は裾が広い((a) の最大 4.170 ms と 4.073 ms、(b) の最小 0.157 ms と最大 2.381 ms)。p50 は他の回と同じ。原因はこの記録では分からない。
- 帯域の見積り: 1 画素 40 バイト(1 フレーム 331.8 MB)を時間で割ったもの。内訳は clear の書き 8、テクスチャの読み 4、blend の読み 8 と書き 8、encode の読み 8 と書き 4(result.txt は合計だけを書く。内訳は `crates/koke-render/tests/gpu_tests.rs` の `FRAME_BYTES_PER_PIXEL`)。(b) の p50 で 597.9 / 597.2 / 599.1 GB/s、finish() から fence の p50 で「少なくとも」512.7 / 504.9 / 518.2 GB/s。
  - (b) の約 598 GB/s は、A770 の公称のメモリ帯域 560 GB/s を超える。したがって実際の DRAM の量は 1 画素 40 バイトより少なく、**この見積りは量の上限で、帯域を測ったものではない**(「少なくとも」も 40 バイトを前提にした値)。テストの見積りはキャッシュ、圧縮(CCS)、サンプリングの範囲を数えないが、どれで減っているかは、この計測では分からない。

**M2: P2 の遅延**(受け入れ 7。debug の被験体、`--validation off`、wire のログと commit の記録なし。vkcube を 600 フレーム)

ms で p50 / p99 / max。どの実行も 514 フレーム。

| 回 | ホスト | ホストの周期 | 最大の in_flight | frame done から commit | frame done から描き始め | 描き始めから commit |
|---|---|---|---|---|---|---|
| 1 | Gles2 | 16.025 | 1 | 0.583 / 1.237 / 2.972 | 0.268 / 0.679 / 2.410 | 0.313 / 0.663 / 2.039 |
| 1 | Vulkan | 16.037 | 1 | 0.553 / 0.730 / 0.819 | 0.257 / 0.397 / 0.476 | 0.292 / 0.379 / 0.430 |
| 2 | Gles2 | 16.022 | 1 | 0.565 / 0.909 / 1.219 | 0.265 / 0.456 / 0.531 | 0.300 / 0.512 / 0.688 |
| 2 | Vulkan | 16.022 | 1 | 0.562 / 0.742 / 0.888 | 0.262 / 0.394 / 0.576 | 0.296 / 0.377 / 0.412 |

- 外したものの行は 4 つとも「P2 measures 514 of 514 frame dones with work; after the others: 0 exhausted, 0 skipped, 0 bufferless, 0 no attempt」(仕事のあった frame done をすべて測った)。
- 外れ値: 1 回目の Gles2 だけ p99 と最大が大きい(1.237 ms と 2.972 ms。2 つの部分の最大も 2.410 ms と 2.039 ms)。2 回目の Gles2 では出なかった(0.909 ms と 1.219 ms)。原因は調べていない。
- 4 つとも kokewm の終了の要約は `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=0 device=destroyed` で、WARN / ERROR は 0。
- debug ビルドの数字(計画の手順どおり、check-gpu.sh の e2e の被験体)。

**M3: shm の読み**(ADR-014 の「追記: M1a CP2」の 1 の見直しの条件。release、debug assertions off、GPU なし)

3840x2160 の ARGB8888 の 1 面(33,177,600 バイト)を 50 回読んだ中央値。プールはテストのプロセスのヒープ。

| 読み方 | 新しいバッファ(bdd7e79 の `copy_rows` と同じ) | 使い回すバッファ |
|---|---|---|
| `PoolMemory`(`/proc/self/mem`) | 3.44 GB/s、9.635 ms | 3.57 GB/s、9.284 ms |
| `copy_from_slice`(CP2 で退けた unsafe の copy がすること) | 5.95 GB/s、5.573 ms | 14.36 GB/s、2.310 ms |

- `PoolMemory` の全面の 4K の 1 面の読み(9.284–9.635 ms)は、M1 の 4K の GPU のフレーム(戻りから fence の p50 0.571–0.595 ms)の 10 倍を超え、144 Hz の予算(6.944 ms)を超え、60 Hz の予算(16.667 ms)には入る。`copy_from_slice`(5.573 ms と 2.310 ms)は 144 Hz の予算の内。本番は損傷を覆う行だけを読む。
- 「新しいバッファ」の時間は、0 で埋めた確保(`vec![0; len]`)を計時の中に含む(bdd7e79 の `crates/kokewm-core/src/vk_smithay/renderer/shm.rs` の試験。bdd7e79 の本番の `copy_rows` も読みごとに `vec![0; …]` を作った。候補 2 の `copy_rows` は 0 で埋めない。下の「CP5 の候補 2 でのやり直し」)。「使い回すバッファ」は読みか写しだけ。

**C のプローブ**(`shm-probe/`。`gcc -O2`、`scripts/capped.sh --mem 2G` の下、2026-10-01T08:57:10+09:00、load average 3.79 4.60 5.42)

同じ 1 面を、3 つの方法で 50 回ずつ読んだ中央値(ms)。プールはヒープ(`PRIVATE=1`)と、クライアントの wl_shm のプールのような共有の memfd の写像。

| 読み方 | ヒープ: 新しい / 使い回す | 共有の memfd: 新しい / 使い回す |
|---|---|---|
| `/proc/self/mem` の pread | 6.297 / 6.234 | 6.603 / 6.535 |
| 自プロセスへの `process_vm_readv` | 3.696 / 3.325 | 5.067 / 5.624 |
| memcpy | 1.929 / 1.934 | 2.293 / 2.468 |

- 注意: glibc は大きな塊の最初の free の後に mmap の閾値を上げるので、プローブの「新しいバッファ」はほとんどが使い回しのヒープのメモリで、新しいページではない。
- 「新しいバッファ」の計時の範囲は M3 と違う: プローブの malloc(0 で埋めない)は計時の外(`probe.c`)で、M3 は `vec![0; len]` を計時の中に含む。
- プローブの `/proc/self/mem`(6.234–6.603 ms)は Rust の M3 の `PoolMemory`(9.284–9.635 ms)より速い。使い回すバッファどうしでも違う(M3 の 9.284 ms と、プローブの 6.234 / 6.535 ms)ので、上の計時の範囲の違いは、この差の説明ではない。理由は確かめていない。
- プローブは M3 と別の時刻、別の負荷で 1 回だけ回した。

**CP5 のゲート**(計画の 10。`runs/logs/cp5-*.log`)
- `cp5-check.log`(`scripts/check.sh`): テストの結果の行の合計で 828 通過、0 失敗。`check-deps: ok`。
- `cp5-gpu.log`(`scripts/check-gpu.sh`): GPU 811 通過(6 は `#[ignore]` で飛ばす)、e2e 117 通過(4 は飛ばす)。e2e の被験体のビルドの ID は `0bc6326f183c-ee7db1bac2b9-11fb3789f556`(候補のコミットの前の、0bc6326 の上の作業木)。計画の 10 のとおり、その後に変えたのは文書だけ。

## M3 の決定(2026-10-01、ユーザー)

ADR-014 の「追記: M1a CP2」の 1 は、4K の計測(と P2 の遅延の計測)で shm の経路がボトルネックになれば、監査した unsafe の copy に切り替えるとする。M1 のシーン(koke-render の GPU のテクスチャ)と P2 のクライアント(vkcube。dmabuf)は shm を通らないので、統合担当は M3 とプローブを根拠にこの条件をユーザーに尋ね、スケール 1.5 の前提を正して尋ね直した。ユーザーは**今、代替案に切り替える**と決めた(同じ日の最初の答え「マイルストーン M2 で見直す」は、スケール 1 でだけ成り立つ前提の上のもので、これに置き換えた)。

- 最初に尋ねたときの根拠: 全面の 4K の 1 面の読みは、M3 の `PoolMemory` で 9.284–9.635 ms。4K の GPU のフレームの 10 倍を超え、144 Hz の予算(6.944 ms)も超えるが、60 Hz の予算(16.667 ms)には入る(TTY は DP-2 を 4K60 で駆動する。`tty-s3a/README.md`)。プローブの `/proc/self/mem` は 6.234–6.603 ms で、10 倍は超えるが 144 Hz の予算の内。M1a のセッションで、shm のクライアントに関わる取りこぼしは見ていない(TTY の S3a、S3、S3b の取りこぼしは、S3b の vkcube だけの往復で resume の後の 2 回だけ。`tty-s3a/README.md`、`tty-s3/README.md`、`tty-s3b/README.md`)。
- 根拠の限り:
  - 60 Hz に入るのは、TTY の既定のスケール 1 で出力を覆う面(M3 の 1 面と同じ 3840x2160)について。`--tty-scale 1.5` ではクライアントは ceil(1.5) = 2 で描く(計画の段階 4 の 8.2)ので、出力を覆う面は M3 の 1 面より大きい。
  - M1a のセッションの shm のクライアント(S3a の weston-simple-shm は毎フレーム描いて取りこぼし 0、S3 の foot はアイドル)は、4K の 1 面の全面の読みに当たるものを描き続けてはいない。
- 尋ね直したときの前提(上の限りの 1 つ目を見積もった): スケール 1.5(U2 の `scale150` と、ユーザーのデスクトップの DP-2)ではクライアントは ceil(1.5) = 2 で描くので、出力を覆う面は 5120x2880(58,982,400 バイト。M3 の 1 面の約 1.78 倍)。その全面の損傷の `PoolMemory` の読みは約 17 ms と見積もる(M3 の 9.284–9.635 ms を画素の比で伸ばしたもので、測っていない): 新しいバッファ(当時の本番の `copy_rows` と同じ)へ 17.1 ms で、144 Hz に加えて 60 Hz の予算(16.667 ms)も超える。使い回すバッファへも 16.5 ms で、60 Hz の予算のほぼすべて。M1a の shm のクライアント(S3a の weston-simple-shm、S3 の foot)は、そのように描いたことがない。
- 決定: shm のプールの読みを、「追記: M1a CP2」の 1 の代替案(kokewm-core の `vk_smithay::renderer::shm` に置く、監査した unsafe の copy 1 か所)に今替える。新しい CP5 の候補として作り(計画のレビュー、テストを先に、コードのレビュー、ゲート)、当たる R の項目(M3 と、shm のクライアントの foot を動かす開閉 50 回)を、G5、U1、U2 の前にその候補の木でやり直す(やり直した: 下の「CP5 の候補 2 でのやり直し」)。
- 代替案の測った費用(尋ねたときの根拠):
  - 監査した unsafe の copy(`copy_from_slice` や memcpy がすること): 使い回すバッファへは、M3 の `copy_from_slice` で 2.310 ms、プローブの memcpy で 1.929–2.468 ms。当時の `copy_rows` のように読みごとに 0 で埋めた新しいバッファへ写すなら、M3 の `copy_from_slice` で 5.573 ms(プローブの「新しいバッファ」はほとんど使い回しなので、これに当たらない)。memcpy に近い費用は、写し先を使い回すときの値。
  - nix の safe な `process_vm_readv`(nix 0.31.3 は kokewm-core がすでに依存している(`Cargo.toml`)。今の features は signal だけで、使うには uio が要る): プローブで、クライアントの wl_shm のプールのような共有の memfd から 5.067–5.624 ms、ヒープから 3.325–3.696 ms。選ばなかった。
- マイルストーン M2 のクライアントの fractional-scale で、DP-2 のクライアントの画素も減る(今は ceil(1.5) = 2 で描く。計画の段階 5 の 7)。
- 記録: ADR-014 の「追記: M1a 段階 5」の 4、計画の段階 5 の 9 の 13 と 11。

## CP5 の候補 2 でのやり直し(2026-10-01)

上の「M3 の決定」の切り替えを実装した CP5 の候補 2 の木 `873ffe4dce5f-e3b0c44298fc-e3b0c44298fc`(コミット 873ffe4 そのもの。変更も追跡外のファイルもない)で、当たる R の項目(M3 と、shm のクライアントの foot を動かす開閉 50 回)を、統合担当がユーザーの許可(2026-10-01)を得て、1 つずつ単独で順に回した。M1 と M2 は shm を通らないのでやり直していない(上の bdd7e79 の数字のまま)。記録は計画の段階 5 の 11 と 12、ADR-014 の「追記: M1a 段階 5」の 5。

- 環境: `candidate2/versions.txt`(木の ID、コミット、記録の時刻 2026-10-01T12:04:05+09:00)。版は bdd7e79 の回と同じ(mesa と vulkan-intel 26.2.3、vulkan-icd-loader と vulkan-validation-layers 1.4.357、カーネル 7.2.2-1-cachyos-bore、rustc 1.98.1、governor は powersave)。
- 負荷: 1 分の load average は、`measure_shm_copy` の前に 4.74、release の shm のテストと gles2 の開閉の前に 8.15、vulkan の開閉の前に 7.01(どれも統合担当が見た値で、ファイルには残していない)。デスクトップの普段の負荷の下の数字で、上の回と同じ扱い(計画の 9 の 14)。
- 開閉の kokewm.log の時刻は 12:04–12:12(JST)。`measure_shm_copy` と shm のテストの出力には時刻がない。

| 項目 | コマンド | 被験体 | validation | 結果 |
|---|---|---|---|---|
| M3(shm の写し) | `scripts/capped.sh --mem 8G -- cargo test --offline --release -p kokewm-core --lib -- --ignored --exact vk_smithay::renderer::shm::tests::measure_shm_copy --nocapture` | release、debug assertions off | GPU を使わない | `candidate2/measure_shm_copy.txt` |
| shm のテスト(release) | `scripts/capped.sh --mem 8G -- cargo test --offline --release -p kokewm-core --lib -- vk_smithay::renderer::shm::tests` | release(M3 と同じテストの binary) | GPU を使わない | `candidate2/shm-tests-release.txt` |
| 開閉 50 回 | `scripts/check-gpu.sh -p kokewm --run-ignored only nested_acceptance_clients_churn_gles2`、同じ形の `_vulkan` | debug の e2e の被験体 | fatal(`Launch` の既定)、`--census-check` | `runs2/churn-{gles2,vulkan}/` |

- どれも、デスクトップの変数を外し、TMPDIR を target/ の下にして回した。
- release の shm のテストは、計画の 3 の 5 の手順(切り詰めの試験だけを `--exact` で)ではなく、`vk_smithay::renderer::shm::tests` の全体を回した(切り詰めの試験を含む)。

**ファイル**(`candidate2/`)
- `versions.txt`: 上の環境。
- `measure_shm_copy.txt`: `measure_shm_copy` の標準出力の行。
- `shm-tests-release.txt`: release の shm のテストの結果の行。
- `runs2.tar.xz`(一覧は `tar -tJf runs2.tar.xz`):
  - 注(2026-12-13、公開のための片付け): この `runs2.tar.xz` を詰め直した。伏せたもの: ホームのディレクトリのパス(5 つのログ(`churn-gles2.log`、`cp5b-check.log`、`cp5b-check2.log`、`cp5b-gpu.log`、`measure_shm_copy.log`)、24 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にし、メンバーを名前の順に並べた。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
  - `runs2/churn-{gles2,vulkan}/`: 開閉の e2e の成果物(上の `runs/churn-*` と同じ形)。
  - `runs2/logs/`: `churn-{gles2,vulkan}.log`(check-gpu.sh の出力)、`measure_shm_copy.log` と `shm-tests-release.log`(cargo の出力の全体)、候補 2 のゲートのログ(`cp5b-check.log` と `cp5b-check2.log` は `scripts/check.sh`、`cp5b-gpu.log` は `scripts/check-gpu.sh`)。
- `sway.log` の [ERROR] は上の回と同じ(gles2 の `eglQueryDevicesEXT` の 2 行と、両ホストの `Failed to get backend DRM FD` 1 行)。

**M3: shm の写し**(release、debug assertions off、GPU なし)

ARGB8888 の 1 面の全体を 50 回写した中央値。

| 写し方 | 3840x2160(33,177,600 バイト) | 5120x2880(58,982,400 バイト) |
|---|---|---|
| `copy_rows`(本番。memfd のプールから新しいバッファへ) | 7.91 GB/s、4.195 ms | 7.05 GB/s、8.368 ms |
| 目安: ヒープのプール、`copy_from_slice` で 0 で埋めた新しいバッファへ | 5.97 GB/s、5.561 ms | 7.21 GB/s、8.176 ms |
| 目安: ヒープのプール、`copy_from_slice` で使い回すバッファへ | 11.93 GB/s、2.781 ms | 12.10 GB/s、4.876 ms |
| 目安: ヒープのプール、`with_capacity` の新しいバッファへ `extend_from_slice` | 7.03 GB/s、4.718 ms | 7.84 GB/s、7.526 ms |

- 予算: 4K の `copy_rows`(4.195 ms)は 144 Hz の予算(6.944 ms)の内。5120x2880(スケール 1.5 で出力を覆う面)の `copy_rows`(8.368 ms)は、144 Hz の予算を超え、60 Hz の予算(16.667 ms)の内(TTY は DP-2 を 4K60 で駆動する)。
- bdd7e79 との比べ: 4K の `copy_rows` の 4.195 ms は、上の M3 の `PoolMemory` の新しいバッファへの 9.635 ms より短い。5120x2880 の 8.368 ms は、「M3 の決定」の見積り(`PoolMemory` で約 17 ms。測っていない)より短い。ただし次の注のとおり、読み方(`/proc/self/mem` の読みと copy)のほかにも違うので、この差を読み方の切り替えだけに帰せない。
- 同じ条件の比べではない(読み方のほかに 2 つ違う):
  - 読むプール: `copy_rows` は試験のクライアントのプール(Smithay が共有で写像する memfd。本物のクライアントのプールと同じ形)を、headless の `Fixture` で `with_buffer_contents` を通して読む。目安と、上の M3 の `PoolMemory` は、テストのプロセスのヒープのプールを読む。
  - 書き先: 上の M3 の「新しいバッファ」(当時の `copy_rows` と同じ)は、計時の中で 0 で埋めた `vec![0; len]`。候補 2 の `copy_rows` は、0 で埋めない `Vec::with_capacity` の空き容量へ写す。書き先が `copy_rows` に近い目安は、0 で埋めた新しいバッファへの `copy_from_slice`(4K で 5.561 ms、5120x2880 で 8.176 ms)ではなく、`with_capacity` の新しいバッファへの `extend_from_slice`(4.718 ms と 7.526 ms)。
- 目安の `copy_from_slice` は上の M3 と同じ写し方で、4K で新しいバッファへ 5.561 ms(bdd7e79 は 5.573 ms)、使い回すバッファへ 2.781 ms(同 2.310 ms)。別の時刻と負荷の回で、使い回すバッファの値は揃わない。
- 写し先: 同じヒープのプールの目安どうしで、新しいバッファへの写しは、どちらの大きさでも使い回すバッファへの写しより長い(4K で 5.561 ms と 4.718 ms に対して 2.781 ms、5120x2880 で 8.176 ms と 7.526 ms に対して 4.876 ms)。この差の内訳は測っていない(ページフォールトの数などは記録していない)。2 つの大きさは glibc の mmap の閾値の最大(32 MiB)の両側にあり、新しいバッファのページの取り方が違いうる(候補 2 のコミットの試験の doc は、4K はヒープのページを使い回し 5120x2880 は毎回新しいページになると言い切っていたが、文書のこのコミットで「違いうるが、計時は内訳を分けない」に直した)。しかし 4K でも同じ向きの差があり、写した量あたりの差は 4K の方が大きいので、新しいページだけではこの差を説明しきれない。`copy_rows`(4.195 ms と 8.368 ms)も新しいバッファへ写す。`copy_rows` と目安の差の内訳(プールの種類と写し先)は測り分けておらず、写し先を使い回したときに memfd のプールからの `copy_rows` がどれだけ短くなるかも測っていない。写し先の使い回しは、マイルストーン M2 に回した(計画の段階 5 の 12 の「しないこと」、ADR-014 の「追記: M1a 段階 5」の 5)。

**release の shm のテスト**
- `vk_smithay::renderer::shm::tests` の 6 本が通った: `a_truncated_pool_is_bad_map_and_the_client_is_told`、`rows_of_a_client_buffer_are_copied`、`a_buffer_is_copied_after_its_pool_grows`、`a_row_range_is_a_part_of_the_buffer`、`rows_must_lie_in_the_pool_and_fit_the_stride`、`a_read_rate_is_the_median_read`。`measure_shm_copy` は `#[ignore]` で飛んだ(上で別に回した)。
- 切り詰めの試験は、最適化した写しでも、写しの SIGBUS を Smithay の守りが受けて `BadMap` になり、クライアントが `wl_shm` の `invalid_fd` を受けることを確かめる(`scripts/check.sh` の kokewm-core は最適化なしなので、守りの前提を最適化した写しで確かめる回。ADR-014 の「追記: M1a 段階 5」の 5)。

**開閉 50 回**(受け入れ 1 と 6。L5)
- 2 ホストとも PASS(gles2 227.980 s、vulkan 226.774 s。check-gpu.sh の出力の nextest の時間)。foot、vkcube、weston-simple-dmabuf-feedback、gtk4-demo を 50 回ずつ開いて閉じた(captures.log は、各クライアントで窓が出た 50 回と消えた 50 回)。
- 2 つの kokewm.log は `kokewm starting build=873ffe4dce5f-e3b0c44298fc-e3b0c44298fc` で、終了の要約は 2 つとも `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=0 device=destroyed`(`--validation fatal --census-check`)。
- clients.log の protocol error は 0(foot のプールの写しで守りが誤って発動すれば、foot は `invalid_fd` のプロトコルエラーで切られ、ここに出る)。kokewm.log の WARN は許可リストの calloop の「Received an event for non-existent source」だけ(gles2 で 64、vulkan で 49)で、ほかの WARN と ERROR は 0。
- kokewm.log に Smithay の「SIGBUS caught on access on shm pool」の行はない。ただし e2e の kokewm.log は info(と提示部の commit の trace)までで、この debug の行は記録の範囲の外。守りの誤った発動は、上の clients.log の protocol error 0 で見る。

**候補 2 のゲート**(計画の段階 5 の 12。`runs2/logs/cp5b-*.log`)
- `cp5b-check.log`(`scripts/check.sh`): テストの結果の行の合計で 830 通過、0 失敗。`check-deps: ok`。
- `cp5b-gpu.log`(`scripts/check-gpu.sh`): GPU 813 通過(6 は `#[ignore]` で飛ばす)、e2e 117 通過(4 は飛ばす)。e2e の被験体のビルドの ID は `8b93d89d6311-4f9fb4193479-e3b0c44298fc`(候補 2 のコミットの前の、8b93d89 の上の作業木)。
- `cp5b-check2.log`(`scripts/check.sh` の回し直し): 830 通過、0 失敗、`check-deps: ok`。計画の 12 のとおり、ゲートの後に変えたのは `tty-run.sh` の既定のログのフィルタの 1 行と文書だけ。

## 回していないもの

- 任意の 1000 回の開閉: `CHURN_CYCLES` は定数(50)で、変えると木が変わる(候補の木で回すという R の条件を外れる)。
- shm の読みの、別のプロセス(本物のクライアント)のプールからの計測。M3 とプローブは自プロセスのプールを読む。候補 2 の `measure_shm_copy` の `copy_rows` は、試験のクライアントの memfd のプールを読むが、クライアントは同じプロセスの中にある。
- 候補 2 での M1 と M2(shm を通らない)。

注(2026-12-15、公開のための片付け): `m2/` の 4 つの `p2.txt` の、作者のホームのディレクトリのパス(4 か所)は `~` で始まる形にした。ほかの行は変えていない。この 4 つは、詰め直した `runs.tar.xz` の同じメンバーとバイト単位で同じ。
