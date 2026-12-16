# U2: TTY のセッション 3(`s3final`、M1a 段階 5、2026-10-01)

ユーザーが VT3 のログインから `scripts/tty-run.sh s3final` を実行した(Wayfire は VT2 のまま)。`s3final` は check、flips600、clients、validation、scale150、roundtrip の 6 つの実行で、HDR プローブは回さない(m1a-plan の段階 5 の 7 と、決めること 5 の B)。被験体は G5 で作った debug ビルド `target/tty-subject/debug/kokewm`、ビルドの ID は `8528182df5e4-e3b0c44298fc-e3b0c44298fc`(U1 と同じ。製品のコードは CP5 の候補 2 の 873ffe4 と同じ)。6 つの kokewm.log の `kokewm starting build=` はすべてこの ID で、`start.txt` の `tree:` と一致する。どの実行も `--connector DP-2`(3840x2160@60)で、ほかのモニタは消した(M1a の TTY は 1 出力)。

| 実行 | 内容 | 終了コード | 当時の tty_report | 主な数(`summary.txt`) |
|---|---|---|---|---|
| `20261001-193711-check` | `--tty-check`(TEST_ONLY、表示しない 1 枚) | 0 | PASS | 修飾子 `I915_4_TILED_DG2_RC_CCS_CC`、`fencing supported=true` |
| `20261001-193716-flips600` | vkcube を 600 フレーム | 0 | PASS | submitted 601、IN_FENCE は pending 601 / implicit 0、取りこぼし 0 / 598 |
| `20261001-193742-clients` | foot、gtk4-demo、vkcube、weston-simple-dmabuf-feedback を 60 秒 | 0 | PASS | submitted 3597、取りこぼし 0 / 3593、`clients_terminated=3` |
| `20261001-193848-validation` | `clients` に `--validation fatal` | 0 | PASS | submitted 3597、取りこぼし 0 / 3593、`validation_errors=0` |
| `20261001-194142-scale150` | `clients` に `--tty-scale 1.5`、30 秒 | 0 | PASS | submitted 1797、取りこぼし 0 / 1793 |
| `20261001-194219-roundtrip` | vkcube、`--tty-vt-roundtrip 2:20s`(Wayfire との VT 往復 3 回) | 0 | **FAIL**(下の WARN 1 行) | submitted 4785、IN_FENCE は pending 4767 / signaled 18 / implicit 0、modeset 4(1 + resume 3)、取りこぼし 0 / 4775、`census after resume` は 3 回とも `[]` |

- 6 回とも終了の要約は `exit status=0 gpu=idle census=ok validation_errors=0 … device=destroyed`。信号で終わった実行はない。needs_sync の誤り 0、panic 0、カーネルの `flip_done timed out` / FIFO underrun / `*ERROR*` の行 0。表示の状態(有効な VT、コネクタ)とユーザーのセッションの portal と gvfs は、どの実行も前後で同じ。
- shm: Smithay の debug の「SIGBUS caught on access on shm pool」と「SHM pool resize failed」はどの kokewm.log にもない(`tty-run.sh` の既定のログのフィルタは `smithay::wayland::shm=debug` を含む。CP5 の候補 2 の監査した写しを、TTY のスケール 1.5 で初めて動かした回。foot は既定の大きさで、5120x2880 の面は読んでいない)。
- 許可リストの WARN: Smithay のマスターの WARN が各実行に 1 行、modeset の blob の WARN が modeset ごと(roundtrip は 4 行)。
- hotplug: カーネルの DRM の uevent は flips600、clients、validation、scale150 で 4 つずつ、roundtrip で 16(S3b で分かった HDMI-A-2 の AV アンプの HPD の揺れ。M1a に hotplug の源はなく、kokeWM に影響しない)。flips600 の終了の後の最初の写しで HDMI-A-2 が `disconnected` / `disabled` と読め、2.6 秒で前と同じになった(tty_report の注。S3b と同じ揺れ)。
- 一番遅いフリップ(commit から、modeset を除く)は 16.508–16.971 ms(注。1 refresh を少し超えるのは、`t_frame_done` がスキャンアウトの始まりの時刻だから。S3a の README)。
- Wayfire への引き継ぎ: roundtrip の 3 回の往復とも、Wayfire は seat を受け取って出力を作り直した(`desktop.log`。ここには入れていない)。Wayfire の EE の行は、seat を失うときの「disabling output」と「Failed to disable CRTC」、NOOP-1 の adaptive sync の行だけで(どの往復の記録にもある Wayfire のいつもの行)、atomic commit の失敗はない。

## roundtrip の WARN

```
2026-10-01T10:43:27.663363Z  WARN kokewm_core::app::tty: activating the KMS device failed; retrying e=DRM access error: Failed to disable connectors on device `Some("/dev/dri/card1")` (Permission denied (os error 13)) retry_in_ms=100
```

- 2 回目の resume で、KMS の装置の有効化(Smithay が全コネクタを切る commit)が EACCES で 1 回断られ、kokeWM は 100 ms 後に reset でやり直して成功した(10:43:27.870 の `session activated n=2`、2.1 秒後の `census after resume n=2 changes=[]`)。logind が DRM のマスターを kokeWM の fd に戻す前に有効化が走ったと読める。段階 4 で作ったやり直しの経路のとおりの振る舞い。
- 当時の tty_report と `tty-run.sh` の要約は、この WARN を許可リストの外に数えたので、roundtrip は FAIL(`u2-report.log`)。

## ユーザーの目視と決定(2026-10-01)

- 目視: 6 つとも問題なし。
- 決定 5: roundtrip のやり直しの WARN は設計どおりとして受け入れる。条件つきの許可を tty_report と `tty-run.sh` に足す。
  - 入れた所(5d229d8。HEAD でも同じ): tty_report の許可リストの `kokewm_core::app::tty` の「activating the KMS device failed; retrying」の項(`Only::PausedBeforeAResume`。`crates/kokewm/tests/e2e/tty_report/allowlist.rs`)と、`scripts/tty-run.sh` の `ALLOWED_BEFORE_A_RESUME`。どちらも、セッションが止まっている間に出て、kokeWM の次のセッションの行がその停止を終える `session activated` のときだけ許す(別の停止、終了の間の有効化、「giving up」の ERROR では許さない。ERROR そのものは許さない)。
  - 許可を入れた木で 6 つの実行に tty_report を当て直すと、6 つとも PASS(実行ごとの `report.txt`。roundtrip は「note allowed: 1x WARN kokewm_core::app::tty: activating the KMS device failed; retrying」)。
- これで U2(受け入れのセッション 3)は合格。受け入れ 2(TTY)の「同じ 4 つのクライアントが IN_FENCE 付きのフリップで表示される」「needs_sync による提示失敗が 0」「VT 往復 3 回の後も台帳が基準線に戻る」と、受け入れ 5 の「TTY でも validation を有効にした実行を 1 回以上」を、CP5 の候補 2 のビルドでもう一度満たした。

## ファイル

- `runs.tar.xz`(一覧は `tar -tJf runs.tar.xz`、1 つを読むには `tar -xJOf runs.tar.xz <パス>`): 6 つの実行のディレクトリ。それぞれ `summary.txt`(当時の tty-run.sh の要約)、`report.txt`(許可を入れた後に当て直した tty_report)、`cmd.txt`(kokewm の argv と環境の変数)、`start.txt`、`exit-code`、`kokewm.log`、`hotplug.log`(カーネルの DRM の uevent)、`state-before.txt` と `state-after.txt`(と flips600 の `state-after-first.txt`。tty0 の VT とコネクタの sysfs の写し)、check のほかは `stats.log`。根に `u2-report.log`(U2 の直後に回した tty_report の e2e の出力。roundtrip が FAIL の版)。
- `kokewm.log` は kokeWM 自身の行(時刻で始まる行)だけにした。除いたのはクライアントの標準エラー(vkcube の「Selected GPU」、foot の Broken pipe、weston-simple-dmabuf-feedback の形式の表)。
- 入れなかったもの: `env.txt`、`stdout.log`、`kernel.log`、`desktop.log`(logind と Wayfire の行)、`session-before.txt` / `session-after.txt`、`rt/`、pid、`tty-run.sh` の写し、空の `cleanup.txt` と `dbus.log`。
- 私的なデータ: 残した行にクリップボードの中身、URL、打った文字、窓の題はない。パスはリポジトリの中だけ。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: ホームのディレクトリのパス(6 つの `cmd.txt` と `u2-report.log`、27 か所)は `~` で始まる形にした。tar の所有者はもとから 0/0。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
