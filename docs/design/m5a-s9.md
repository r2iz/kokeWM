# M5a の S9 の手順書の案と `tty_report` の期待の一覧(波 0)

m5a-plan 7 章の S9(S9-1、S9-2、S9-3、S9-4 と、直しの後の S9-R)を、`scripts/tty-run.sh` の実行と `tty_report` の検査に落とすための案。S の前半(波 2。`tty-run.sh` の `s9-*` と `tty_report` の期待)と後半(波 3。ユーザー向けの手順書、ADR と文書)が、これを仕様として作り、作りながら改める。ユーザー向けの手順書(スマートフォンで読む日本語。S7a の `target/m3-0/s7a/procedure.md` の形)は、各セッションの前にここから `target/m5a/s9/` に書く。

- 作成: 2026-10-14(M5a の波 0 の作業者 4 の分。K0 の作業者が書いた)。下敷き: m5a-plan の 2.1、3 の 25 と 33、4.3a と 4.3b の理由の名、6.1、6.5、7.0–7.6、12 の 14 と 15、m4-plan 7.0、`scripts/tty-run.sh` と `crates/kokewm/tests/e2e/tty_report.rs` の `Expectations`(bdf5e81)。判断は `judgment-log.md` の 25.2(J-1351–J-1368)。
- 状態: 案。S9a(K0 の結果と各段の実の時間)の後と、P1–P3 のスパイクの後(CP-M5a-P)に見直す。ログの印と stats の欄の名(3.5)は、それを出す作業者(D1、C1、V2–V4、T1–T3、X1)が決めて、ここを改める。
- 追記(2026-10-15、M5a の波 2 の作業者 S1。5 章の S の前半。ブランチ `m3`、1bfaa85 の上の作業木 `target/wt-m5a-wave2-S1`。コミットは統合): `scripts/tty-run.sh` に S9a と S9 の実行を、`tty_report` に S9 の期待を入れた(dry run と script と report の試験だけ。どれも実機で回していない)。この文書の案から決めたこと、改めたことは各節の 2026-10-15 の注。要点: (1) **S9a** は `s9a`(`s9a-info` → `s9a-probe`)と、名で回す `s9a-baseline`(s7a-baseline と同じ。セッションは `s9a`)。`s9a-probe` は主の作業木の `target/m5a/s9a/bin/kms-probe` を、隣の `kms-probe.sha256` と照らして回し(前の検査は「作った」「記録と同じ」「dry run が通る」)、`artifacts.txt` に探りの sha256 を残す。s9a-timing は各実行の `start.txt` と `end.txt`。(2) **S9** は `s9-1`、`s9-2`、`s9-3`、`s9-4`。どの実行も S8-1 と同じくステージの木で回し、`artifacts.txt` に S8 の欄と kokectl の sha256 と Smithay の rev と `kokewm.patch` の sha256 を書く(1.3)。前の検査は、この木のステージ、主の作業木の `target/m5a/s9/gate-<ID>.txt`(段ごとの `STAGE RESULT TIME`。`e2e` と `headless_scheduler_ab` が passed)、`pacman-q-<ID>.txt`(`--held-packages` の形)。(3) 行の区間は helper `s9.sh` の印(`marks.log`)で切る。(4) `tty_report` は `Expectations.s9: Option<S9Row>` と `tty_report/s9.rs`(面の結果の要約、VRR の段とフリップの間隔の表、A/B の遅れの分布の表、census、構成の TEST、ロストの後の最初のフレーム、行の証拠の `debug frames`)、S9a の `RunKind::DrmInfo` と `RunKind::K0`、セッションをまたいだ `session_summary`。判断は judgment-log の 32 章(J-1763–J-1802)。
- 追記(2026-10-15、M5a の波 3 の作業者 S2。5 章の S の後半と S1 の渡し。ブランチ `m3`、2a77d24 の上の作業木 `target/wt-m5a-wave3-S2`。コミットは統合): (1) **ユーザー向けの手順書**を git の外の `target/m5a/s9/` に書いた: 共通の `procedure.md`(一度だけすること、門の記録、更新を止める、回し方の形、S9-R、抜け方、証拠)と `s9-1.md`、`s9-2.md`、`s9-3.md`、`s9-4.md`(S8 の `target/m4/s8/procedure.md` の形。各行の操作、合格の線、記入表)。作業木は `target/session-s9`(後の統合が作ってビルドし、手順書のビルドの ID とコミットの欄を書き込む)。(2) **s9-sched**(2.2、3.2 の (c)): 判定を新しい `tty_report::sched_ab` に寄せ、遅れを kokeWM の commit(stats の `t_commit`)でなくクライアントの commit(`t_client_commit=`。T2 が書く)から測る(J-1801 の渡し)。入力 → 見え(`t_input=`)は note。各設定でフリップが 10000 に届かない head は、判定なしで行を FAIL にした(4 の 2 と J-1774、J-1800 を改めた)。その代わり s9-sched の実行は動く窓を 3 つ起こし(vkcube と試験の絵 2 つ)、手順書と実行の文が warm-up の間に 3 つの出力に 1 つずつ置くよう頼む。(3) **読み手と書き手の名の照らし**(3.3、J-1770 の渡し): `tty_report::names` の表と試験(下の 3.3 の注)。(4) **headless の A/B**(`headless_scheduler::headless_scheduler_ab`、1.2 の 3 の門の段): 計画 6.3 の形で作った(`#[ignore]`。T2 の前は最初の切り替えで落ちる)。`scripts/e2e-tiers.sh` の `E2E_S9_GATE` と `check-gpu.sh --tier s9`(全部の段の後にこれを回す)。(5) 3.4 の s9-use の率の比べと、門の記録(`gate-<ID>.txt`、`pacman-q-<ID>.txt`)の書き手は残した(下の 3.4 と 1.2 の注)。判断は judgment-log 34.6 の波 3 の S2(J-2012–J-2032)。
- 略: 計画 = `docs/design/m5a-plan.md`。`7.2 の s9-cursor` などは計画の表の行。`Expectations`、`RunKind`、`Missed`、`Exercise`、`ExpectedLosses`、`DESK_144_HZ` は `tty_report.rs` の今の型と値。

## 1. 共通の形

### 1.1 セッションと実行の名

| セッション | `tty-run.sh` の名(scenario) | 実行(run。この順で、落ちた所で止まる) | 長さの見込み |
|---|---|---|---|
| S9-1 面と同期 | `s9-1` | `s9-check`、`s9-cursor`、`s9-scanout`、`s9-holds`、`s9-feedback`、`s9-capture`、`s9-effects`、`s9-hygiene` | 約 60 分 |
| S9-2 VRR と時間 | `s9-2` | `s9-check`、`s9-vrr`、`s9-vrr-toggle`、`s9-vrr-cursor`、`s9-sched`、`s9-hygiene` | 約 60 分(`s9-sched` が 17 分) |
| S9-3 色とセッションと復帰 | `s9-3` | `s9-check`、`s9-hdr`、`s9-edges`、`s9-config`、`s9-lost`、`s9-hygiene` | 約 60 分 |
| S9-4 続けての使用(乗り換えていないとき) | `s9-4` | `s9-check`、`s9-use`(2 時間。1 回か 2 回に分けてよい) | 2 時間 + 確かめ |
| S9-R 再関門 | 名を並べる(例: `s9-check s9-scanout s9-holds`) | 新しいビルドの ID の `s9-check` を先頭に、7.6 の表が挙げる行 | 30–45 分 |

- 長さは S9a の s9a-timing(実の時間)で決め直す。3 つのセッションは別の日でよい(12 の 14)。
- 注(2026-10-15、S1): 表の行を 2 つ改めた。`s9-cursor` の「大きさ 48 の 2 回目の起動」は別の実行 `s9-cursor-48`(同じ行の期待)にした(1 つの実行の中で kokewm を 2 回起こす形を足さないため)。`s9-vrr-cursor` の HDR の半分は `s9-hdr` に移した(HDR は `hdr_max_refresh_hz` で 60 Hz だけなので、DP-2 を 60 Hz で起こす `s9-hdr` の中で `sh s9.sh still` を回す)。`s9-4` の `s9-use` は TTY のスクリプトで回す形(乗り換えていないとき)だけを入れた。
- 各セッションは S7a と同じく、固定した作業木(`target/session-s9`。凍結の候補のコミット)と、その中の被験体(`target/tty-subject/session/`、session の profile)で回す。被験体は VT の上でビルドしない。
- **Wayfire はログアウトしなくてよい**(S7a と同じ)。VT3 にログインして `scripts/tty-run.sh s9-1` などと打つ。`s9-edges` の VT の往復は Wayfire の VT へ行って戻る。S8 で乗り換えていれば、S9-4 は凍結の候補を日常の kokeWM として 1 日使う(TTY のスクリプトは使わない。終わりに `kokectl debug census` と `tty_report` の `s9-use` の検査だけ)。
- どの実行も S7a までと同じく、セッションのディレクトリ(`target/tty-sessions/<日時>-s9-1/`)の `config/`、`state/`、`cache/` を `--config-dir` などに渡し、ユーザーの `~/.config/kokewm` も WF の設定も読まない。設定はスクリプトが書く(3 出力、DP-2 は 3840x2160@144 の SDR、スケール 1.5。DP-4 と HDMI-A-2 は 1920x1080@60、1.0。`vrr = "on-demand"` は DP-2 だけが求める)。
- 抜け方は M2 と同じ(Mod+Shift+E を 2 秒以内に 2 回。固まったら SysRq+R → Ctrl+Alt+F<W>)。

### 1.2 関門(各セッションの前。7.0)

スクリプトの事前の検査が、どれか 1 つでも欠ければ始めさせない(`--dry-run` は検査だけを回して 1 で終わる):

1. 被験体の埋め込んだビルドの ID が `tty-run.sh --build-id`(固定した作業木)と同じ。
2. `kokewm --check-config` がセッションの設定で通る。
3. 全部の e2e と `headless_scheduler_ab` の記録が同じビルドの ID のもので、合格(`target/m5a/s9/gate-<ID>.txt` に統合の門が書く。中身は段ごとの合否と時刻)。
4. 更新の保留(12 の 15): `pacman -Q` の mesa、vulkan-intel、linux、xdg-desktop-portal*、pipewire、wireplumber、obs-studio が、全部の e2e のときの写し(`target/m5a/s9/pacman-q-<ID>.txt`)と同じ。
5. S7a までの事前の検査(本物のプロファイルの firefox などが動いていない、VR の runtime がない、実行の道具が入っている)。S9 で足す道具: `vrrtest`(手順書の写しのパス)、`weston-simple-dmabuf-egl`、`weston-simple-dmabuf-feedback`、`vkcube`、`obs`、`grim`、`swaylock`。

- 注(2026-10-15、S1): 1 と 2 は今の形のまま(`--build-id` の照らしと `--check-config`)。3 は `gate-<ID>.txt` の 1 行 1 段の `STAGE RESULT TIME` にした(`e2e` と `headless_scheduler_ab` が `passed` で、ほかの段も `passed` 以外がない。書くのは統合の門)。4 の写しは `--held-packages` の出力の形(S8 と同じ一覧と走っているカーネル)。5 の道具は実行ごとの `programs` で、`obs` は使わない(下の 2.1 の注)。`vrrtest` はこの机に入っている(`/usr/bin/vrrtest`。4 章の 3)。
- 注(2026-10-15、S2): 3 の門の記録は、統合が `scripts/check-gpu.sh --tier s9`(全部の段と `headless_scheduler_ab`)をそのビルドで回し、通った段を `gate-<ID>.txt` に `e2e passed <UTC>` と `headless_scheduler_ab passed <UTC>` の 2 行で、`scripts/tty-run.sh --held-packages` の出力を `pacman-q-<ID>.txt` に書く(書き手の script は作っていない。統合の手で 2 行)。

### 1.3 成果物の結び(7.0、3 の 33)

- `tty_report` の**最初の行**: `build <コミット> kokewm=<sha256> kokectl=<sha256> config=<sha256> smithay=<rev>`。`config=` はセッションの `config/` の写しの sha256(ファイル名で並べた中身の連結)。
  - 注(2026-10-15、S1): 実の行は `artifacts (m5a-plan 7.0): build <ID> commit <コミット> kokewm=<sha256> kokectl=<sha256> config=<sha256> smithay=<rev> patch sha256 <sha256> (host build <ID>)`。元は `artifacts.txt`(S8 の 6 欄に `kokectl sha256` と `smithay: <rev> patch sha256 <sha256>`)。ビルドの ID が実行のものと違う、ホストが別のビルド、hash の形が違う、Smithay が書けていないと FAIL。`config=` は S8 と同じ `config_digest`(道の名と中身)。S9a の探りの実行は `build`、`probe sha256`、`probe recorded sha256`。
- 行の合格は、その行の実行のディレクトリのビルドの ID のものだけを数える。(2026-10-15、S1: `tty_run_report` に複数のディレクトリを渡すと、S9 の実行があれば `session_summary` の表を出し、最後の実行のディレクトリの隣に `s9-summary.txt` を書く。最後の ID は渡した順で最後の S9 の実行のもの。)直しの後の新しい ID では、最初に `s9-check` を回し、回し直した行だけがその ID の証拠になる。**最後の候補の合格は 1 つのビルドの ID の行で揃える**(7.6)。`tty_report` に `--session-summary` の形(下の 3.6)で、セッションをまたいだ「行 × ビルドの ID」の表を出し、揃っていない行を `Failed` にする。
- 証拠は `docs/research/evidence/m5a-s9/` に、m3-plan 7.3 の規則で(録画、PNG、窓の題を入れない。数、大きさ、sha256 だけ)。各機能の行の証拠は `debug frames` の**取れた面の列**を含む。

## 2. 実行ごとの案

列: 実行 / スクリプトが用意するもの(設定、起動するクライアント、run の `bin/kokectl`)/ ユーザーがすること / 終わり / 計画の行。`kokectl` は S6 からの形(run の `bin/kokectl` が被験体のものを回し、`kokectl.log` に命令と答えを残す)。

### 2.1 S9-1 面と同期

| 実行 | 用意 | ユーザー | 終わり | 計画 |
|---|---|---|---|---|
| `s9-check` | 3 出力の設定。起動して `kokectl output status` を 1 回(スクリプトが) | 何もしない(2026-10-15、S1 の見直し: ポインタを HDMI-A-2、DP-2、DP-4 の上に順に動かすだけ。3 つともカーソルがプレーンに取れた、という合格の条件はポインタがその出力にいなければ満たせない) | 自分で(10 秒。S1 で 30 秒) | 7.2 の s9-check |
| `s9-cursor` | foot(DP-2)、使い捨てのプロファイルの firefox(DP-4。リンクのある `page.html`)。2 回目の起動はカーソルの大きさ 48 の設定 | 3 枚の上と境でカーソルを動かす、foot の上(テキストのカーソル)、firefox のリンクの上(手)。foot で `kokectl debug frames` を 1 回。Mod+Shift+E を 2 回で 1 回目が終わり、スクリプトが大きさ 48 で 2 回目を起動し、同じことをする | 束縛 | 7.2 の s9-cursor |
| `s9-scanout` | DP-4 に `mpv --fs av://lavfi:testsrc2`、DP-2 に `vkcube` と `weston-simple-dmabuf-egl`(全画面の鍵は手順書に)、終わりに mpv を窓で(overlay) | 手順書の順で全画面にし、各 20 秒見る。窓の mpv を DP-2 の上で 30 秒。手元の動画ファイルは任意(パスを手順書に書く欄) | 束縛 | 7.2 の s9-scanout |
| `s9-holds` | DP-2 に `mpv --fs`(試験の絵)、foot | mpv の全画面の出入り(Alt+Mod+F)を 50 回、終わりに foot で `kokectl debug census` | 束縛 | 7.2 の s9-holds |
| `s9-feedback` | `weston-simple-dmabuf-feedback` を DP-2 と DP-4 で(標準出力を run のディレクトリに) | 窓 → 全画面 → 窓、を DP-2 と DP-4 で 1 回ずつ | 束縛 | 7.2 の s9-feedback |
| `s9-capture` | s9-scanout の全画面(DP-2 の vkcube)、OBS(使い捨てのプロファイル。S7 の経路)、grim | OBS の画面共有を埋め込みのカーソルとメタデータのカーソルで 1 回ずつ(各 20 秒)、grim を 1 回 | 束縛 | 7.2 の s9-capture |
| `s9-effects` | 全画面の窓(vkcube)、M4 の効果の設定(wobbly、alpha、expo、backdrop の Invert の試験の窓) | wobbly で掴む、alpha を 0.9 に、expo を開いて閉じる、Invert の窓を重ねる、popup を開く(手順書の鍵) | 束縛 | 7.2 の s9-effects |
| `s9-hygiene` | — | 何もしない | 自分で | 7.2 の s9-hygiene |

- 注(2026-10-15、S1): 各実行の helper は `s9.sh`(`s9_helper`)の一つで、`sh s9.sh 段` が段を踏み、`marks.log` に UTC の時刻つきで印を残す(続く段は `名 start` と `名 end`)。段: `census`、`frames`(`debug frames`。区間の段の終わりにも自分で呼ぶ)、`capture [cursor]`(grim で DP-2 を 1 秒に 1 回、20 回。`cursor` は `grim -c`、埋め込みのカーソル)、`video`、`still`、`hdr` / `sdr`、`lock`、`dpms`、`output-off`、`unplug`、`notify`、`config`、`lost [dpms]`、`sched [WARMUP SECTION]`。`s9-capture` の OBS は外した: TTY の実行は自分のバスで portal を持たず、OBS の画面共有の道がない。キャプチャは wlr-screencopy の grim で、メタデータのカーソルの行(埋め込みでないキャプチャでプレーンのまま)は `grim`(`-c` なし)で見る。OBS の portal の道は e2e と S9-4 / 日常の使用で見る。`s9-effects` のフレームバッファの効果は `--debug-invert`(HDMI-A-2 の左半分)で、全画面の窓を HDMI-A-2 へ動かして見る。行ごとの起動するクライアントは `tty-run.sh` の `spec_s9`。

### 2.2 S9-2 VRR と時間

| 実行 | 用意 | ユーザー | 終わり | 計画 |
|---|---|---|---|---|
| `s9-check` | 7.2 と同じ(ビルドの ID が S9-1 と同じなら、起動と status だけ) | — | 自分で | 7.3 の s9-check |
| `s9-vrr` | DP-2 に `vrrtest` を全画面、次に `mpv --fs` で 60 fps の試験の動画(`av://lavfi:testsrc2=rate=60`)を 1 分。任意で Steam のゲーム(手順書に名を書く欄) | vrrtest で OSD の rate を読む、mpv で揺れを見る、各々の全画面を抜けて 2 秒見る | 束縛 | 7.3 の s9-vrr |
| `s9-vrr-toggle` | mpv(窓)、swaylock の鍵、`notify-send` の helper | mpv の全画面の出入りを 30 回(Alt+Mod+F)、その間に lock と解除を 1 回、helper で通知を 1 回 | 束縛 | 7.3 の s9-vrr-toggle |
| `s9-vrr-cursor` | vrrtest(止めた絵)、helper `hdr.sh`(`kokectl output color DP-2 hdr` と `sdr`) | 中身が静かな間に 10 秒カーソルを動かす。helper で HDR(60 Hz)にして同じ。helper で SDR に戻す | 束縛 | 7.3 の s9-vrr-cursor |
| `s9-sched` | foot、firefox、mpv(窓)。スクリプトが warm-up 60 秒の後、`kokectl debug scheduler predictive on|off` を 120 秒ずつ 8 回(on, off, …)切り替え、各切り替えを `kokectl.log` に残す | 普段の作業(端末、ブラウザ、動画の窓)。手順書は「何をしてもよいが、全画面にしない」 | スクリプトが 17 分で TERM でなく、最後の区間の後に「Mod+Shift+E を 2 回」と出す | 7.3 の s9-sched |
| `s9-hygiene` | — | — | 自分で | 7.3 |

- 注(2026-10-15、S1): `s9-sched` の切り替えは実行の中のクライアント `sh s9.sh sched` が回す(warm-up 60 秒、120 秒ずつ 8 区間、印 `sched on|off`、終わりに `sched end`)。背景の driver を足さない。`s9-vrr` の 60 fps の区間は `sh s9.sh video`(`mpv --fs --length=60`)の印。`s9-vrr-cursor` の静けさは `sh s9.sh still`(10 秒)。
- 注(2026-10-15、S2): `s9-sched` は動く窓を 3 つ起こす(vkcube、試験の絵 2 つ。`$S9_VIDEO` を 2 回)。ユーザーは warm-up の 60 秒の間に、vkcube を DP-2、絵の 1 つを DP-4、もう 1 つを HDMI-A-2 に置いて終わりまで残す(窓のまま)。各設定と head が 10000 フリップ(`SCHED_MIN_FLIPS`。報告の `sched_ab::MIN_FLIPS` と同じ値)に届かないと行が落ちるため。

### 2.3 S9-3 色とセッションと復帰

| 実行 | 用意 | ユーザー | 終わり | 計画 |
|---|---|---|---|---|
| `s9-check` | 7.2 と同じ | — | 自分で | 7.4 |
| `s9-hdr` | helper `hdr.sh`、s9-scanout の全画面(vkcube)と foot | HDR に替え、全画面を 20 秒、カーソルを動かす、SDR に戻して同じ | 束縛 | 7.4 の s9-hdr |
| `s9-edges` | DP-2 に vrrtest の全画面(VRR が確か、スキャンアウト、プレーンのカーソル)、swaylock、helper `dpms.sh`、`output-off.sh`(`kokectl` で DP-4 を切って戻す) | lock して解く、VT を往復(Ctrl+Alt+F<W> → Ctrl+Alt+F3)、helper で DPMS を切って点ける、DP-4 のケーブルを抜いて 5 秒後に挿す(できなければ helper `output-off.sh`) | 束縛 | 7.4 の s9-edges |
| `s9-config` | helper `config-test.sh`: `kokectl output test` で (1) 今の構成、(2) DP-2 の 4K144 の HDR(規則で断られる)、(3) DP-2 と DP-4 の mode を入れ替えた構成を試し、通った (1) を当てて戻す | helper を 1 回走らせ、画面が戻るのを見る。前後に `drm.debug` の probe の確かめ(3.2 の (e) の注。CP-M5a-3 の E3-1) | 束縛 | 7.4 の s9-config |
| `s9-lost` | `--debug-allow-gpu-lost`。スクリプトが背で 3 回の `kokectl debug gpu-lost` を入れる(S7a の s7a-lost の形): (1) vrrtest の全画面で VRR が確かな間、(2) 合図の後にユーザーがカーソルだけを動かしている間、(3) helper で DP-4 を DPMS で消した間 | 合図の窓(`lost.log` を見せる foot)の言うとおりにカーソルを動かす、見るだけ | 窓が `done` と出したら束縛 | 7.4 の s9-lost |
| `s9-hygiene` | — | — | 自分で | 7.4 |

- 注(2026-10-15、S1): `s9-hdr` は DP-2 を 60 Hz で起こし(`outputs=60hz`)、`sh s9.sh hdr`、`still`、`sdr` を回す。`s9-config` の `kokectl output test` の引数は X2 が決める(今は引数なしで今の構成を試す形で呼ぶ。X2 が形を決めたら helper の `config` の段と表の (2)(3) をそこで足す)。`s9-lost` の注入は helper の `lost`(1 回ずつ。前のロストの `gpu recovered n=N` を待つ)で、(3) は `lost dpms`。`s9-edges` の抜き差しは `unplug`(物理)か `output-off`(`kokectl output DP-4 power off/on`。「hotplug は未検証」の note)。

### 2.4 S9-4 と S9-R

- `s9-use`(乗り換えていないとき): 3 出力、普段のアプリ(使い捨てでなく、ユーザーが選ぶ。プロファイルの検査はこの実行だけ「警告」に落とす。12 の 14 の普段に近い使い)。2 時間で終わるか、途中で束縛で終えて 2 回目を回す。終わりに `kokectl debug census` を 2 回(スクリプト)。手順書に「気づいたことは notes の窓に 1 行ずつ」(S7a の s7a-ime の notes と同じ)。
- S9-R: 7.6 の表で「変えた所」から行を選び、`s9-check` と並べて 1 回の `tty-run.sh` に渡す。手順書はその回の行だけを並べ直す。

- 注(2026-10-15、S1): `s9-use` は `s9-4`(`s9-check` → `s9-use`、7800 秒)にした。本物のプロファイルの検査は警告に落とさず今のまま(使い捨てでない普段のアプリは、デスクトップで閉じてから VT の上で起こす)。3.4 の S9-1 と S9-2 の率との比べは後半に残した(下の 3.4 の注)。

## 3. `tty_report` の期待の一覧

### 3.1 型の足し

`Expectations` に足すもの(名は案。`RunKind::Session` の上に):

| 欄 | 意味 | 使う実行 |
|---|---|---|
| `heads: Some(DESK_144_HZ)` | 今のまま(3 出力、DP-2 は 144 Hz) | S9 の全部 |
| `planes: PlaneExpectations` | 面の結果の要約の条件(3.2 の (a)) | s9-check、s9-cursor、s9-scanout、s9-holds、s9-feedback、s9-capture、s9-effects、s9-hdr、s9-edges、s9-lost、s9-use |
| `vrr: VrrExpectations` | VRR の 4 段と flip の間隔の条件(3.2 の (b)) | s9-check、s9-vrr、s9-vrr-toggle、s9-vrr-cursor、s9-edges、s9-lost |
| `scheduler: Option<SchedulerAb>` | 予測あり・なしの区間と遅れの分布(3.2 の (c)) | s9-sched |
| `census: CensusExpectation` | `Unchanged`(始めと終わりが同じ)/ `Plateau`(n 回の後に増えない)/ `Noted` | s9-holds、s9-edges、s9-lost、s9-hygiene、s9-use |
| `config_test: bool` | 構成の TEST の順と結果(3.2 の (e)) | s9-config |
| `losses: ExpectedLosses::Injected(3)` | 今の型のまま(S7a の s7a-lost の 5 を 3 に) | s9-lost |
| `exercise` | 今の `Exercise` に `Capture`、`Effects`、`Feedback` を足す | s9-capture、s9-effects、s9-feedback |

- 注(2026-10-15、S1): 型は案の欄を並べず、`Expectations.s9: Option<S9Row>`(行の列挙。`tty_report/s9.rs`)の 1 つにした。行ごとの検査は `Report::check_s9_row` が持ち、`heads` と `losses` と `hdr` と `round_trips` は今の欄で書く(`s9-hdr` は `DESK_60_HZ` と `HdrSteps`、`s9-edges` は `RoundTrips::AtLeast(1)` と `Modesets::AtEvents`、`s9-lost` は `ExpectedLosses::ByHand(3)`)。census の `Unchanged` は `app.scanout_holds` と `gpu.`、`kms.`、`tty.` で始まる種類を比べる(`HOLD_KINDS`)。`Plateau` は入れていない(s9-use の census は note)。S9a は `RunKind::DrmInfo`(`drm_info.json` が `"/dev/dri/card…"` の項を持つ object)と `RunKind::K0`(`k0/summary.txt` の最後の `K0 pass line: PASS`、`k0/k0.json`、記録と同じ探り)。`s9a-baseline` は `s7a-baseline` と同じ期待。
- 注(2026-10-15、CP-M5a-2 の直しの束 B4): 探りの合格の線は `K0 pass line: PASS (seat Pass, no call while paused Pass, resumed Pass, restored Pass, nothing left Pass)` か `K0 pass line: NOT PASSED (…)` の形(探りの `report.rs`)。読み手は `K0 pass line: ` の後の最初の語が `PASS` のときだけ合格にする(前は行の全体を `K0 pass line: PASS` と比べ、本物の行をいつも FAIL にしていた)。

### 3.2 行ごとの期待

どの S9 の実行にも共通: 束縛で終わる(`RunEnd::Binding`。`s9-check` と `s9-hygiene` は `Exits`)、終わりの要約がある、ログの許す一覧(allowlist)の外の WARN と ERROR がない、`desktop-fingerprint` の前後(`s9-hygiene`)、最初の行のビルドの ID(1.3)。取りこぼしは `Missed::Noted`(分け方は T3 の新しい基準。VRR の間は目標 + 最も短い間)。

(a) **面の結果の要約**(出力ごとの表。`debug frames` の取れた面の列と stats の欄から):

```text
planes DP-2: frames 8640 | primary composited 8020, scanout 620 (surfaces 2) | overlay taken 0/0 | cursor plane 8600, composited 40 (HdrOutput 0, TooLarge 40), not-taken 0 (bo 0, fb 0, copy 0, claim 0, test 0)
```

| 実行 | 合格(`require`) | 書き添え(`note`) |
|---|---|---|
| `s9-check` | 3 出力とも `cursor plane` が 1 回以上(取れた) | status の要約(`kokectl.log` から)、`NotTaken` の数 |
| `s9-cursor` | 3 出力とも、プレーンを望んだフレームの過半で `cursor plane`(取れた)、大きさ 48 の回も同じ | `NotTaken` の点ごとの数と続けての落ちの休み(4.4)、合成になった理由の内訳 |
| `s9-scanout` | DP-4 と DP-2 で `primary scanout` が 1 回以上、`overlay taken` が 1 回以上(12 の 8)、`ZERO_COPY` の feedback は取れた surface だけ(presentation の行) | overlay の TEST の断りの数(理由つき) |
| `s9-holds` | 全画面の出入りが 50 回以上(ログの印)、`app.scanout_holds` と FB の数が始めと終わりで同じ(census) | — |
| `s9-feedback` | クライアントの写しに、全画面で scanout の tranche、窓で render だけ。その後に取れた面の列が scanout | 形式の替わりの時刻 |
| `s9-capture` | キャプチャの間は `primary scanout` が 0 で、終わると戻る(区間で数える)。埋め込みのカーソルの間はその出力のカーソルが合成(理由 `EmbeddedCapture`)、メタデータの間はプレーン | 録った PNG の sha256(中身は入れない) |
| `s9-effects` | 効果の区間は `primary scanout` が 0、効果が終わって 1 秒の内に戻る(止まったままでない) | 区間ごとの理由 |
| `s9-hdr` | HDR の区間はスキャンアウト 0(理由 `Encode`)、カーソルは合成(`HdrOutput`)、SDR に戻すとどちらも戻る | — |
| `s9-edges` | lock の区間と DPMS の切りの区間にスキャンアウト 0、戻った後に 3 つ(VRR、プレーン、スキャンアウト)とも戻る、DP-4 と HDMI-A-2 は VRR を求めない、census が始めと同じ | 物理の抜き差しか `kokectl` の代わりか(代わりなら「hotplug は未検証」の `note`。合格の代わりにしない) |
| `s9-lost` | 今の s7a-lost の検査(`gpu recovered`、`gpu.devices` 1、head ごとの黒い時間)に加え、各 head の作り直しの後の最初のフレームが合成、その後に VRR とプレーンのカーソルとスキャンアウトが戻る、modeset の数がロストなしの同じ操作と同じ、census が頭打ち | head ごとの黒い時間 |
| `s9-use` | 落ちない、census が頭打ち、`NotTaken` の率と取りこぼしの率が S9-1 と S9-2 の数から外れない(数の幅は 3.4) | ユーザーの notes の数 |

- 注(2026-10-15、CP-M5a-2 の直しの束 B4): `s9-capture` は区間で数えない。grim は 1 枚撮ると終わり、撮りの合間にはキャプチャがない(screenshot はそれを撮るフレームだけに乗り、image-copy のセッションは生きる間だけ面を止める。`State::capture_on_output`)ので、合間の DP-2 は作りどおりスキャンアウトに戻る。上の表は続けて流す OBS の screencast を前に書いたもので、grim に替えたとき(2.1 の注)に直していなかった。helper は撮りごとに `capture-shot start` と `capture-shot end ok|failed <i>`(カーソルつきは `capture-cursor-shot`)を印し、読み手は成功した撮りの区間ごとに合成の DP-2 のフレーム(カーソルつきはカーソルも `EmbeddedCapture` で合成)が 1 つ以上あることと、成功が 20 回(`CAPTURE_SHOTS`。`tty-run.sh` の `CAPTURE_SECS`)あることを求める。撮りの区間には grim の起動と終わりも入り、その間の DP-2 はスキャンアウトしてよいので、区間の全部のフレームに合成は求めない。フレームごとのキャプチャの ID の欄は足していない(要るなら J-1770 の形で書き手に渡す)。メタデータのカーソル(`-c` なし)の撮りでカーソルがプレーンのままかは、まだ見ていない。

(b) **VRR**(DP-2 の表。stats の VRR の欄とログの 4 段の印から):

```text
vrr DP-2: requested 31, prepared 31, queued 31, applied 31, refused 0, modesets 0 | applied 63.2 s: intervals 3790, p50 16.67 ms, p95 16.91 ms, within 16.67±1 ms 97.4 % | exits 31 (debounce 500 ms: 29, forbidden 2), cooldown re-entries 1
```

| 実行 | 合格 | 書き添え |
|---|---|---|
| `s9-check` | `kokectl output status` が `vrr: on-demand (range … from …)`(DP-2)、DP-4 と HDMI-A-2 が VRR なし | 範囲と出所 |
| `s9-vrr` | 全画面の区間で `applied` になる、抜けて 500 ± 100 ms で抜ける、`refused` 0、VRR の切り替えによる modeset 0、mpv の区間の確かな間の間隔の 95 % 以上が 16.67 ± 1 ms(2.1 の 6) | ユーザーの判定(揺れ)と OSD の rate は手順書の表から |
| `s9-vrr-toggle` | `refused` 0、modeset が増えない、cooldown の中の再入りがログの印と同じ数、lock の区間は `applied: off` | — |
| `s9-vrr-cursor` | 中身が静かな 10 秒のフリップの数が `範囲の下の Hz × 10 + 1` 以下、どのカーソルの動きも最大の待ちの中で見えた(動きの時刻 → 見えた時刻の最大)。HDR の区間は合成のカーソルの描き直しが同じ上限以下 | OSD の rate の跳ね(手順書の表) |
| `s9-edges`、`s9-lost` | (a) の表の VRR の戻り | — |

- 注(2026-10-15、CP-M5a-2 の直しの束 B4): `s9-vrr-cursor`(と `s9-hdr` の静けさの区間)は、フリップの数の上の限りに加えて、フリップが 1 回以上あり、区間の始め → 最初のフリップ、続くフリップの間、最後のフリップ → 区間の終わりの待ちのどれもが範囲の下の Hz の 1 周期とその余裕(もう 1 周期。48 Hz で合わせて 41.67 ms。`STILL_WAIT_ALLOWANCE_NS`)以下であることを求める(カーソルは遅れても固まらない)。helper の `still` は 5 秒数える間に動かし始めさせ、終わりの印の後に止めさせる(区間の端の待ちも数えるため)。動きごとの待ち(動きを受けた時刻 → 見えた時刻)は V4 の欄が stats に入るまで note「per-movement latency not verified (V4)」で、入ったら require に上げる(m5a-plan 5 章の S の後半)。

(c) **予測の描き始め**(`s9-sched`。T3 が出す 2 つの表。2.1 の 8):

```text
scheduler DP-2 predictive=on  (4 x 120 s): commit->shown p50 4.1 p95 6.8 p99 7.4 ms | input->shown p50 … | target->shown p50 … | misses 0.04 % (kokeWM cpu 3, gpu 1, late-commit 12, unknown 0 of 69120 flips)
scheduler DP-2 predictive=off (4 x 120 s): …
```

| 合格(3 出力のどれでも) | 書き添え |
|---|---|
| 60 Hz の出力で commit → 見えの p50 が off より 5 ms 以上短い、DP-2 で off より長くない、p99 が off より 1 refresh を超えて長くない、kokeWM の取りこぼしの率(CPU + GPU ÷ 測ったフリップ)が off の率 + 0.1 % 以下(off の 4 区間のばらつきの 2 倍が 0.1 % を超えればその 2 倍。6.3 の較正) | 区間ごとの率、`start_reason` の内訳、`replan` の数 |

区間は `kokectl.log` の `debug scheduler predictive` の命令の時刻で切り、warm-up の 60 秒と各区間の最初の 2 秒(計画の切り替わり)を数えない。

- 注(2026-10-15、S2): 判定は `tty_report::sched_ab`(`HeadAb`、`latency_verdicts`)。commit → 見えは stats の `t_client_commit=`(そのフレームが初めて見せるクライアントの commit のうち最も早いものの時刻。T2 が書く)から `t_frame_done` まで、入力 → 見えは `t_input=`(同じく最も早い入力)から。kokeWM の `t_commit` は使わない(予測は kokeWM の commit を遅らせるので、そこから測ると条件が甘くなる。J-1801)。「60 Hz の出力」は refresh が 10 ms より長い head(headless の A/B の出力にも同じ規則)。クライアントの commit のない設定と、10000 フリップに届かない head は FAIL。
- 注(2026-10-16、CP-M5a-3 の直しの束 E4。E4-2): 判定に入る数は**フリップと標本の両方**: 各設定と head で、フリップ(期待のフリップ)が 10000(`sched_ab::MIN_FLIPS`)以上、かつそのうち 90 %(`sched_ab::MIN_COMMIT_SHARE`)以上のフレームがクライアントの commit の時刻(`t_client_commit=`)を持つこと。満たさない head は判定なし(判定の行は note)で `too few samples` の行が FAIL(フリップが 1 万でも遅れの標本が 1 つでは分布にならない。書き手が一部のフレームにしか書かない場合も同じ)。s9-sched の動く窓(vkcube、60 fps の試験の絵)はどの head でもほぼ毎フレーム commit するので、この割合に届く(推論)。headless の A/B は加えて、クライアントの feedback が測る区間で全部告げられ(pending 0)、捨てられたものが 0.1 % 以下、見えたものがフリップの 90 % 以上であることを求める(`headless_scheduler::ClientHalf`)。
- 注(2026-10-16、CP-M5a-4 の直しの束 G4。G4-2): 上の 90 % は**期待のフリップ自身のフレーム**の割合: 期待のフリップ(前のフレームのフリップが仕事を見つけたもの。`flips::Flips::due` がそのフレームの `seq`)のうち、そのフレームが `t_client_commit=` を持つものの数(`sched_ab::Half::covered_due`)をフリップの数で割る。期待でないフレーム(休みの後の最初のフレーム)の commit は、commit のない期待のフリップ(kokeWM 自身のダメージだけで描いたフレーム)の代わりにならない(前は全部の標本の数を割り、期待でない 9000 の標本が期待の 10000 のフリップの 90 % として通った)。実機のクライアントでは両方が起きる。commit → 見えの分布は今までどおり全部の標本で、`scheduler HEAD predictive=…` の行は `(N frames; on M of F flips due)`、`too few samples` の行は `M with a client commit (x %), N in all` と両方を書く。

(d) **census**: `kokectl debug census` の答え(`kokectl.log`)を始めと終わり(と途中)で比べる。`Unchanged` は `app.scanout_holds`、FB の数、カーソルの BO、`gpu.*` の全部が始めと同じ。`Plateau` は 2 回目以降の作り直しの後に増えない。

(e) **構成の TEST**(`s9-config`): ログの順で、各 `output test` の TEST が modeset より前、規則の断り(`hdr_max_refresh_hz`)が TEST の前、通った構成の当てたチェーンの形式と修飾子が TEST の準備と同じ(ログの印の値が等しい)。本物の KMS の断りが出なければ `note`(FakeKms の L2 で覆う。合格は妨げない)。

- 注(2026-10-16、CP-M5a-3 の E3-1): **TEST は probe しない**。装置の写し(`device_test::read_snapshot`)はコネクタを ADR-019 決定 6 の `card::ConnectorReading` で読む。直す前は drm-rs の `get_connector` で読み、mode のない空き端子をマスターの fd でカーネルに probe させていた(DDC と AUX の検出。S6a の約 0.7 秒の止まりが TEST ごとに戻る)。fd の ioctl には L2 の継ぎ目がないので、実機の確かめを s9-config に足す(ユーザーの手。root が要るので `tty_report` は読まない): (1) s9-config の前に、空き端子が 1 つ以上あること(S9a の `drm_info.json` か `kokectl output status` に出ない端子)を確かめ、`echo 0x4 | sudo tee /sys/module/drm/parameters/debug`(KMS の debug)。(2) helper の `config-test.sh` を回す前の時刻を書き、終わったら `journalctl -k --since "<時刻>" | grep -c drm_helper_probe_single_connector_modes` が `0`。(3) `echo 0 | sudo tee /sys/module/drm/parameters/debug` で戻す。0 でなければ s9-config の行は FAIL(行の `[CONNECTOR:<id>:<名>]` の端子を手順書に書く)。この区間に抜き差しをしない(kokeWM は来たばかりのモニタを probe する。B3-07)。X2 が `configure_outputs` に TEST を結んだ後の S9-3 で初めて回る。
- 注(2026-10-16、M5a の波 4 の作業者 LEF。cp-m5a-2-review の B4-6): 読み手は区間ごとに見る。各区間に TEST が 1 つ以上あり、その区間の modeset はその区間の最初の TEST より前にない(前は全部の区間をいちばん早い TEST と比べ、2 つ目の区間の TEST の抜けとその前の modeset を見逃した)。行の文は `the configuration tests (4.8): N logged in K section(s), sections without one U, modesets before their section's first M`。

### 3.3 ログの印と stats の欄(作る作業者に渡す期待)

`tty_report` は次を読む。名は案で、作る作業者が決めたら、この表と `tty_report` を同じコミットで改める。

| 出どころ | 期待するもの | 作る項目 |
|---|---|---|
| stats の TTY の行 | `frame_id=`(出力ごと。GPU の仕事のないフレームを含む)、`gpu_work=0/1`、`primary=composited|scanout`、`overlays=<取れた>/<望んだ>`、`cursor=plane|composited:<理由>|not-taken:<点>`、`class=composite|cursor-only|scanout`、`estimate=`、`target=`、`start_offset=`、`start_reason=`、`vrr=<望み>/<準備>/<queue>/<確か>`、`refresh=fixed|variable` | P0、D1、C1、T1、V3、V4 |

- 注(2026-10-15、M5a の波 1 の T13): T1 と T3 の欄の名を決めた(`app::stats::StartRecord`。`tty_report` の `stats_log::Plan` が読む): `target=`(ns)、`class=composite|cursor-only|scanout`、`estimate=`(ns。推定がなければ書かない)、`start_reason=planned|disabled|vrr|untrusted|cold|after-miss|new-path-kind|no-headroom|not-later`、`start_offset=`(ns。`planned` のときだけ)、`overload=1`(過負荷のときだけ)、`refresh=fixed|variable` と `interval=`(ns。固定の refresh か VRR の最も短い間)。`target=` のある行はこれらを揃える(`class`、`start_reason`、`refresh`、`interval` がなければ誤り)。M4 のパスは `gpu_snapshot=`、`gpu_layer=`、`gpu_mip_gen=`、`gpu_post=`(記録したときだけ)。`replan=` は T2 が決める。`tty_report` は計画の推定で取りこぼしを分け、VRR の計画は目標 + `interval` で取りこぼしを決める(3.5 の `misses_split_by_the_clock_target_under_vrr` を入れた)。目標 → 見えと commit → 見えの p50/p95/p99 は `baseline` の 3 つ目の note(3.2 の (c) の `target->shown` と `commit->shown` の元)。
| kokewm のログ | `vrr requested|prepared|queued|applied|refused output=… value=…`、`vrr exit reason=debounce|forbidden:<理由>`、`scanout holds retired reason=ReplacedBy|Disabled`、`cursor plane not-taken point=…`、`config test result=… modeset_after=…`、`chain prepared format=… modifier=…` | V2–V4、H1、C1、X1 |
| `kokectl.log` | `output status` の `vrr:` と `cursor:` の行、`debug frames` の面の列、`debug census` の `app.scanout_holds` と FB の数 | 3 の 25 |
| クライアントの写し | `weston-simple-dmabuf-feedback` の標準出力(tranche の旗と形式) | D4(書く形はクライアントのまま) |

- 注(2026-10-15、S1、決めたこと): stats の TTY の行の面の欄は次の形にした(読み手は `tty_report/s9.rs` の `plane_frames`。書き手の D3、C1、V2–V4 が名を変えるなら同じコミットで読み手と試験を改める): `primary=composited|scanout`、`overlays=<取れた>/<望んだ>`、`cursor=plane|composited:<理由>|not-taken:<点>|hidden`(理由と点は D2 の列挙の名。試験は `HdrOutput`、`EmbeddedCapture`、`Transform`)、`vrr=<望み>/<準備>/<queue>/<確か>`(各 `on|off`)。どれもない行は「面の欄なし」に数え、面を見る行は欄のない stats で FAIL にする。GPU の仕事の有無は D1 の `debug frames` の `no_work` と P0 の `frame=` があるので、欄を足さなかった。kokewm のログの VRR の印は `vrr requested|prepared|queued|applied|refused output=… value=…`、`vrr exit output=… reason=…`、`vrr cooldown …`(モジュールは問わず `kokewm_core`)。構成の TEST は `config test result=…`(`result` が `refused` で始まれば断り)。`scanout holds retired`、`cursor plane not-taken`、`chain prepared` の行は読み手に要らなかったので読まない(census と stats の欄で足りる)。`kokectl output status` の VRR は、出力名で始まる行から次の出力名の行までの `vrr: …` の行(DP-2 は `on-demand` で始まる。V3 が形を決めるとき合わせる)。
- 注(2026-10-15、S2、照らし): 読み手の名と製品の書く名を `tty_report::names` の表 `NAMES` が照らす(試験 `the_names_s9_reads_are_the_names_kokewm_writes`)。2a77d24 で書かれているのは stats の `output`、`t_render`、`t_commit`、`t_frame_done`、`modeset`、`target`、`interval`、ログの `gpu recovered`、kokectl の `output NAME hdr|power`、`debug gpu-lost|frames|census`、census の `app.scanout_holds`。待つもの(書き手): stats の `primary=`、`overlays=`(D3、D5)、`cursor=`(C1 と D3 の結線)、`vrr=`(V2–V4)、`t_client_commit=`、`t_input=`(T2)、ログの `vrr requested|prepared|queued|applied|refused`(V3、V4。V2 は `VRR asked of the head`、`VRR applied frame=… vrr=…` と別の文を書く)、`vrr exit`、`vrr cooldown`(V3)、`config test`(X1)、kokectl の `output status`(V3。ADR-028 決定 21。今の kokectl は `outputs` だけで、`output status` は使い方の誤りになる)と `vrr:` の文(V3)、`output test`(X2)、`debug scheduler predictive`(T2)。書き手が書き始めると表の試験が落ちるので、その書き手が表を `Yes` にし、名が違えば読み手と試験を同じコミットで改める。
- 注(2026-10-16、T2、照らし): T2 が stats の `primary=`、`overlays=`、`cursor=`(TTY の queue したフレームの行。`cursor=` の理由と点は D2 の列挙の名で、`Misfit` は `MisfitTooLarge` の形、許されなかったフレームは `composited:NotAllowed`)、`t_client_commit=`、`t_input=`(どの行も、その試みが初めて見せるもの)と kokectl の `debug scheduler predictive on|off`(答えは `predictive start on|off`)を書き、`tty_report::names` の表を `Yes` にした。名は読み手と同じで、読み手と試験は変えていない。待つのは kokectl の `output test`(X2)だけ。

### 3.4 数の幅(s9-use)

`s9-use` の「外れない」は、S9-1 と S9-2 の同じビルドの ID の数から: `NotTaken` の率(取れなかった数 ÷ カーソルのプレーンを望んだフレーム)が S9-1 の s9-cursor の率の 2 倍 + 0.1 % 以下、取りこぼしの率が S9-2 の s9-sched の predictive=on の率の 2 倍 + 0.1 % 以下。比べる相手のディレクトリは `KOKEWM_TTY_RUN` で並べて渡す(同じ ID でなければ `Failed`)。

- 注(2026-10-15、S1): この比べは S の後半(波 3)に残した。今の `s9-use` は面の要約と census の数を note に出すだけ。
- 注(2026-10-15、S2): 波 3 の S の後半でも入れていない(手順書、照らし、A/B、F2 を先にした)。S9-4 の前(R か波 4)に入れる。それまで s9-use の率はエージェントが S9-1 と S9-2 の報告と並べて読む。

### 3.5 `tty_report` の e2e の試験(6.1。見本の stats とログで)

- `s9_check_needs_the_cursor_plane_on_every_head`、`s9_scanout_needs_an_overlay_taken_at_least_once`、`s9_capture_stops_scanout_for_the_capture_and_resumes_after`、`s9_effects_needs_scanout_back_after_the_effect`
- `s9_vrr_needs_95_percent_of_applied_intervals_near_the_content_rate`、`s9_vrr_toggle_needs_no_refusal_and_no_modeset`、`s9_vrr_cursor_needs_at_most_the_low_rate_flips`
- `s9_sched_compares_the_predictive_halves_by_the_plan`(遅れの分布の表と、off のばらつきの較正)、`s9_sched_drops_the_warm_up_and_the_switch_edges`
- `misses_split_by_the_clock_target_under_vrr`(T3。固定 rate の分け方は今の試験のまま)
- `the_first_line_binds_the_build_and_the_config`、`a_row_passed_on_another_build_id_does_not_count`
- `s9_use_is_held_to_the_rates_of_s9_1_and_s9_2`
- `e2e-tiers.sh` に名を足し、`gate_scripts` が実在を見る。

- 注(2026-10-15、S1、入れた試験): `tty_report::s9::tests` に `the_s9_runs_expect_their_rows`、`the_first_line_binds_the_build_and_the_config`、`a_clean_s9_scanout_passes_with_its_plane_summary`(`s9_scanout_needs_an_overlay_taken_at_least_once` を含む)、`s9_check_needs_the_cursor_plane_on_every_head`、`s9_capture_stops_scanout_for_the_capture_and_resumes_after`、`s9_effects_needs_scanout_back_after_the_effect`、`s9_vrr_needs_95_percent_of_applied_intervals_near_the_content_rate`(VRR の抜けの 500 ± 100 ms と断りを含む)、`s9_vrr_toggle_needs_vrr_off_while_locked`、`s9_vrr_cursor_needs_at_most_the_low_rate_flips`、`s9_sched_compares_the_predictive_halves_by_the_plan`、`s9_sched_drops_the_warm_up_and_asks_for_more_flips`、`s9_edges_and_holds_need_the_holds_back`、`s9_lost_needs_a_composited_first_frame_after_each_rebuild`、`s9_config_needs_the_test_before_any_modeset`、`s9_hdr_needs_no_scanout_and_the_cursor_composited_in_hdr`、`s9_hygiene_needs_the_desktop_as_at_the_start`、`the_s9a_runs_are_held_to_their_dump_and_the_probes_pass_line`、`a_row_passed_on_another_build_id_does_not_count`、`the_plane_columns_parse_and_refuse_bad_values`。`tty_run_script::s9` に dry run、前の検査、成果物、helper、routing の門と allowlist、`--list`、探りの次の手順の試験。`s9_use_is_held_to_the_rates_of_s9_1_and_s9_2` は後半。どれも `check.sh` の e2e の crate の単体の試験で回るので、`e2e-tiers.sh` には足さない(段の一覧は GPU とセッションの試験の名)。
- 注(2026-10-15、S2、入れた試験): `tty_report::s9::tests` の `s9_sched_judges_from_the_clients_commit`、`s9_sched_fails_a_head_short_of_flips`(`s9_sched_drops_the_warm_up_and_asks_for_more_flips` を改めた)、`tty_report::sched_ab::tests::the_latency_verdicts_ask_the_slow_heads_for_a_gain`、`tty_report::names::the_names_s9_reads_are_the_names_kokewm_writes`、`stats_log::tests::tty_lines_carry_the_client_commit_and_the_input`、`tty_run_script::s9` の s9-sched の 3 つの動く窓。`e2e-tiers.sh` には `E2E_S9_GATE` に `headless_scheduler::headless_scheduler_ab` を足し(J-1787 の「足さない」は単体の試験のこと。A/B は GPU の段)、`gate_scripts` がその実在と `#[ignore]` と `--tier s9` の呼び出しを見る。

### 3.6 セッションをまたいだ要約

`tty_report` に、複数の実行のディレクトリ(`KOKEWM_TTY_RUN=a:b:…`)から「計画の行 × ビルドの ID × 合否」の表を出す形を足す(`summary.txt`)。7.2–7.5 の必須の行(`s9-sched`、`s9-edges`、`s9-config`、`s9-lost` と各機能の行)が最後の ID で全部合格のときだけ「S9 合格」。足りない行は名で挙げる。

## 4. 開いた点

1. `s9-holds` と `s9-vrr-toggle` の「手順書のキー 1 つ」: ユーザーが Alt+Mod+F を 50 回(30 回)押す案にした。数はログの全画面の出入りの印で数え、足りなければ `Failed` でなく `note`(押す数の違いで落とさない)にするか、S の前半で決める。スクリプトが `kokectl` で出入りを駆動できる命令が足されれば、そちらに替える。
2. `s9-sched` の 17 分の中の「普段の作業」は再現できないので、合否は 4 区間の交互の比べ(各設定の同じ時間帯)だけで見る。比べの数が少なければ(フリップが各設定で DP-2 の 10000 未満)、`Failed` でなく延長を求める `note`。
3. `vrrtest` の入手(ネットなし): ユーザーのマシンにあるか、S の前半で `pacman -Q` で確かめる。なければ mpv の `av://lavfi:testsrc2=rate=48` などで代える。
4. 物理の抜き差しをしない回の `s9-edges` の扱いは 7.0 のとおり(`note`)。
- 注(2026-10-15、S1): 1 は `note` にした(`s9-holds` は stats で全画面に入った回数を数えて note。`s9-vrr-toggle` は数えない)。2 は各設定のどれかの head のフリップが 10000 未満なら、判定の行を note に落とし「長く回す」と書く。3 は入っている。4 は `output-off` の印で note。
- 注(2026-10-15、S2): 2 を改めた。フリップが足りない head は FAIL(判定は note に残す)。足りるように実行と手順書が 3 つの出力に動く窓を置く(2.2 の注)。
- 注(2026-10-16、CP-M5a-3 の E4-2): 2 のフリップの数(`MIN_FLIPS` 10000)の横に、標本の割合を足した: そのフリップの 90 %(`MIN_COMMIT_SHARE`)以上がクライアントの commit の遅れを持たなければ、同じく `too few samples` で FAIL(3.2 (c) の注)。
- 注(2026-10-16、CP-M5a-4 の G4-2): その割合は期待のフリップ自身のフレームが持つクライアントの commit で数える(期待でないフレームの commit は数えない。3.2 (c) の注)。
- 注(2026-10-16、M5a の締めの AB。J-2186、J-2195): `MIN_COMMIT_SHARE`(90 %)と headless の A/B の `OFF_PLANNED_SHARE`(90 %)、`DISCARD_ALLOWANCE`(0.1 %)は、A/B と S9-2 の最初の回の測った値で較正する(値はまだ変えない)。headless の A/B の最初の session の回(`target/m5a/close/AB-logs/ab-run-3/verdict.txt`)の測った値(stats の割合は CP-M5a-4 の G4-2 の前の数え方で、期待でないフレームの commit も数えた): stats の commit の遅れを持つフレームはフリップの入 99.5 % / 切 100.0 %(DP-2)、入 99.9 % / 切 100.0 %(60 Hz)。切の区間の計画の割合はどの区間も 100.0 %。クライアントの捨ては切 0.009 % / 0.022 %、入 0.602 % / 0.101 %(入の捨ては kokeWM の取りこぼしと同じ数)。S9-2 の s9-sched の割合は、その `scheduler HEAD predictive=…` の行の commit → 見えのフレームの数と期待のフリップの数から読める(足りなければ `too few samples` の行が割合を書く)ので、最初の回で実機の割合を読み、ここと ADR-006 の追記「M5a の締めの AB」の 3 に書き足す。
