# S3a: kokeWM の TTY での最初の実行(M1a 段階 4、2026-09-30)

ユーザーが VT3 のログインから `scripts/tty-run.sh s3a` を実行した(Wayfire は VT2 のまま)。被験体は debug ビルド `target/tty-subject/debug/kokewm`、ビルドの ID は `7b513039a978-1eaf456b39f2-b14af4aecb28`(CP3 のコミット 7b51303 に、段階 4 の未コミットの変更を足した木)。機械: Intel Arc A770(card1)、DP-2 を 3840x2160@60 で駆動、logind と libseat。

| 実行 | 内容 | 終了コード | tty_report |
|---|---|---|---|
| `20260930-232426-check` | `--tty-check`(TEST_ONLY、表示しない 1 枚) | 0 | PASS |
| `20260930-232530-smoke` | weston-simple-shm、20 秒 | 0 | PASS |
| `20260930-232718-pattern-linear` | vkcube、`--modifiers linear`、25 秒 | 0 | PASS |
| `20260930-232800-pattern-tiled` | 同じく `tiled` | 0 | PASS |
| `20260930-232835-pattern-ccs` | 同じく `ccs` | 0 | PASS |
| `20260930-232907-pattern-all` | 同じく `all` | 0 | PASS |

- `runs.tar.xz`: 6 つの実行のディレクトリ(`kokewm.log`、`stats.log`、`summary.txt`、`report.txt`、`kernel.log`、状態とセッションの写し、`cmd.txt`、`start.txt`、`stdout.log`、`exit-code`)。ユーザーの環境変数を含む `env.txt`、スクリプトの写し、`rt/`、pid、空の `dbus.log` と `cleanup.txt` は入れていない。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: journal の行の頭のホスト名(check の `kernel.log`、12 か所)は `host` に、ホームのディレクトリのパス(6 つの `cmd.txt`、24 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にし、メンバーを名前の順に並べた。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
- `summary.txt` と `report.txt` は S3a の時点のスクリプトが書いた。その後に 2 か所の表示を直した(下の「S3a の後に直したこと」)。
- 解析は 3 観点(フレームの時刻、kokewm のログ、系の状態)と、観点ごとに数値をすべて計算し直した検算役で行った。

## 結果

**ユーザーの目視**: 全部ちゃんと動いていて、フレーム落ちもない(8.1 の (i)–(iii) への一括の答え)。

**判定**(計画 7.4 の S3a の条件): すべて満たした。
- 6 回とも終了コード 0、終了の要約は `gpu=idle census=ok validation_errors=0`。止まった理由は、フレームの 5 回が「exiting after the requested time」(要求の時刻から 16 µs 以内)、check は自分で終わった。信号で終わった実行はない。
- 許可リストの外の WARN と ERROR は 0。WARN は Smithay のマスターの WARN が各 1 回と、modeset の blob の WARN が各フレームの実行で 1 回だけ。ERROR は 0(Smithay の書き戻しの ERROR も出ていない。G4a で直した終了の pause が効いている)。
- `fencing supported=true`(6/6)。IN_FENCE は、5 つの stats の 7170 行で pending 7169、signaled 1(pattern-all の seq 1441)、implicit 0。needs_sync の ERROR は 0。
- 修飾子: linear → LINEAR、tiled → I915_4_TILED、ccs → I915_4_TILED_DG2_RC_CCS、all(と smoke、check)→ I915_4_TILED_DG2_RC_CCS_CC。どれも見込みどおりで、目視の崩れはない。
- `kernel.log` に i915 と DRM の行はない。

**フレームの時刻**(debug ビルド)
- 2 枚目から終わりまで、どの vblank でもフリップした。取りこぼしは、待たれていたフリップ 7155 回(smoke 1194、各 vkcube 1490–1491)で 0(95 % の上限: vkcube の 1 回あたり 0.20 %、合わせて 0.042 %)。vblank_seq の差が 1 を超えるのは各実行の 2 行目だけで、直前が modeset(work_at_done=0。クライアントの最初のバッファを待っていた間)なので取りこぼしではない。
- 測った refresh は 59.9959 Hz(16.66779 ms、5 回とも同じ。ゆらぎの標準偏差は約 1.2 µs)。mode の名目(594 MHz、4400x2250)は 60.000 Hz なので、表示の時計は CLOCK_MONOTONIC より約 68 ppm 遅い。
- present の CPU 時間(`t_commit - t_render`。シーン、記録、submit、atomic の commit の ioctl)は、中央値 0.39 ms(vkcube)と 0.57 ms(shm)、最大 1.43 ms。描き始めは vblank の始まりの 80–450 µs 後。commit から次の vblank までの余りは最小 15.07 ms で、GPU はいつも間に合った(フリップのある全行で gpu_done=1、全行で in_flight=1)。
- commit からフリップまで(`t_frame_done - t_commit`、modeset 以外)は中央値 16.60–16.78 ms、2 refresh を超えるものは 0。27–90 % が 1 refresh を少し超えるが、`t_frame_done` がスキャンアウトの始まり(vblank の約 0.667 ms 後)の時刻だからで、遅れではない。tty_report の「the slowest flip after its commit 16.97 ms」は、最も早い commit を指している。
- 4 つの修飾子で、時刻に測れる差はない(中央値と p99 の差は約 15 µs 以内)。
- 結論(計画 9): debug ビルドは 4K@60 を大きな余裕で保つ。S3 も debug ビルドのままでよい。ただし S3a は軽いクライアント 1 つだけだったので、S3 の clients、validation、scale150 で余裕を見直す。

**起動と終了**
- seat は開いたときに active(waited_ms=0、6/6)。
- 起動から最初の画像(modeset のフリップ)まで 0.89–0.90 秒。うち 676 ms は、DRM の fd を開いてから Smithay の `DrmDevice` の初期化までで、接続されていない 4 つのポートの強制のプローブ(マスターの fd での GETCONNECTOR。計画 1.3 の訂正のとおり)。AllOff の commit は 130–153 ms(check の Unchanged では 14 ms)。 **S3 での訂正**: 676 ms のほぼすべては DP-3 の AUX C のタイムアウト(0.666–0.674 秒)。DP-3 は HDMI-A-2 と同じポート(DDI C)にあり、AV アンプが共有の HPD を上げているので、DP-3 の強制のプローブが AUX を待ち切る(`docs/research/evidence/tty-s3/README.md`)。
- 最初の modeset はブロックする commit で、「Setting new mode」から 57–60 ms でフリップし、ioctl が戻ったのはそのフリップの約 18 ms 後。
- 停止から終了の要約まで 81–82 ms(check は描画から 7.5 ms)。要約の後、プロセスが消えるまで約 1.0 秒(check は 0.1 秒)。ログはないが、seat を閉じたときの fbcon の同期の復元と考えられる。
- 終了の後の sysfs の写しは、6 回とも開始前と同じ(tty0 は tty3、DP-2、DP-4、HDMI-A-2 は接続されて enabled)。コンソールは logind と fbcon で戻った(Smithay の書き戻しは試みていない)。

**系の状態**
- セッションの写し(doc と gvfs のマウント、portal と gvfs のプロセス)は 12 個とも同じ。残ったクライアントはない(`cleanup.txt` は空)。私用のバスへの起動の試みの記録はない(サービスのディレクトリがないので、試みがあっても ServiceUnknown で記録されない)。
- check の `kernel.log` の 12 行は、ユーザーの SD カードの読み取り機(sdd)の I/O エラーで、この実行とは関係ない(同じものが 48 分前にもある。`kernel.log` は開始の秒の頭からなので、開始の約 0.5 秒前の行が入った)。
- ジャーナル(実行のディレクトリの外): smoke と pattern-linear の終了の 0.151 秒後に、wireplumber が「Object activation aborted: proxy destroyed」を 1 回ずつ出した。kokewm が出力を切り、fbcon が点け直すので、HDMI / DP の音声(HDMI-A-2 の AV アンプを含む)が一度消えて戻ったためと考えられる。残る変化はない。VT2 に戻ったとき、gdm が GLib の警告を 1 回出した(この起動で初めて)。Wayfire の復帰(DP-2 は 3840x2160@143.998)は、S3a の前の復帰と同じくらいの時間だった(3.08 秒、前は 3.16 秒)。
- VT3 のログインは開いたまま残っている。

**計画 5.7 で S3a が確かめたもの**
- 確かめた: logind と libseat(開いた直後に active、SET_MASTER は EACCES で Smithay のマスターの WARN が 1 回、ATOMIC の commit は通る)、AllOff による消灯(間接)、DP-2 の modeset、終了時のコンソールの復元(logind と fbcon)、i915 が IN_FENCE_FD を受けること、`in_fence` の内訳と gpu_done と時刻、表示エンジンが ANV の 4_TILED、RC_CCS、RC_CCS_CC を読むこと(目視)、4K@60 の vblank と debug ビルドの余裕、実際のクライアントの表示(weston-simple-shm、vkcube)、`open_seat` の waited_ms、KmsDevice::open(コネクタの事実、プローブ、GBM)、`fencing supported`、`create_surface` が CRTC 151 のプレーン 35 に載ること、`--tty-check` が画面を変えないこと。
- S3a では見えない(S3 で見る): pause と activate と reset、`switch_vt`、Wayfire との VT 往復、HDR、4 つのクライアント、validation、アイドルで描かないこと(クライアントが毎フレーム動いたため)。
- i915 が fence を本当に待ったかは、GPU の時間が 1 refresh を超えるフレームがないと見えない(M1b の遅延のスイッチ)。
- `reset_color` の ALLOW_MODESET の commit は、どの色のプロパティも既定か存在しなかったので、走らなかった(試験の偽物でだけ確かめたまま)。ログは broadcast_rgb="Automatic" と max_bpc=8 を記録した。max bpc の 8 は Wayfire が残した値で(カーネルの既定は 12)、8 ビットの XR24 には害がない。

## S3a の後に直したこと

- `tty-run.sh` の要約の「largest vblank_seq step between flips」は、modeset の直後のクライアントを待つ間の差(2、6、5、6、6)を数えていて、取りこぼしに見えた。tty_report と同じ定義(直前が work_at_done=1 で、どちらも modeset でない対)にし、「missed vblanks: M of N due flips」と出すようにした(S3a のデータで tty_report の数と一致することを確かめた)。
- tty_report の「ok ended by a signal」は、信号で終わったように読めた。「not ended by a signal」に改めた。
- S3 の VT 往復のために、`KOKEWM_LOG` に `smithay::backend::session=debug`(libseat の Enable と Disable)を足し、実行ごとに `desktop.log`(logind と、Wayfire の DRM、seat、出力の行だけ)を書くようにした。
- 終了の出力の後に DEBUG の行を 1 つ足した(出力を捨てた時点が分かるように)。

## 後で見ること

- 起動の 676 ms(接続されていないポートのプローブ)。起動や resume の速さが要るようになったら、modes の入れ物を空にしないで読み、プローブを避ける。
- 測った refresh(59.9959 Hz)は mode の値と違う。presentation-time や refresh を知らせるときは、測った周期を使う。
- クライアントの終了はログに出ず、クライアントの stderr が kokewm.log に混ざる(vkcube の「Selected GPU」)。
