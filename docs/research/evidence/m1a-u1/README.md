# U1: Wayfire でのネスト(M1a 段階 5、2026-10-01)

ユーザーが、普段の Wayfire のデスクトップの端末から `scripts/nested-run.sh` を 4 回(`--modifiers` の all、linear、tiled、ccs を 1 回ずつ)実行した。被験体は G5 で作った `target/tty-subject/debug/kokewm`(debug ビルド)で、ビルドの ID は `8528182df5e4-e3b0c44298fc-e3b0c44298fc`(コミット 8528182。製品のコードは CP5 の候補 2 の 873ffe4 と同じで、違いは文書と、試験 `measure_shm_copy` の doc コメントだけ)。4 つの kokewm.log の `kokewm starting build=` はすべてこの ID で、`start.txt` の `tree:` と一致する。目的は計画 4.2 の U1(Wayfire で 4 つのクライアントが出て、修飾子の 4 段で崩れず、終了コード 0、ack、1:1 の画素、calloop の WARN を除く WARN / ERROR 0)と、新しい shm の写しをスケール 1.5 の実機で初めて動かすこと(計画の段階 5 の 11)。

```sh
scripts/nested-run.sh --modifiers all     # 続けて linear、tiled、ccs を 1 回ずつ
```

nested-run.sh が動かしたもの(`cmd.txt`。`<run>` は実行のディレクトリ、`<段>` は修飾子の段):

```sh
env -u DISPLAY -u WAYLAND_SOCKET WAYLAND_DISPLAY=/run/user/1000/wayland-1 RUST_BACKTRACE=1 NO_COLOR=1 \
  XDG_RUNTIME_DIR=<run>/rt DBUS_SESSION_BUS_ADDRESS=unix:path=<run>/rt/bus \
  VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json KOKEWM_LOG=debug \
  timeout --signal=TERM --kill-after=15s 1230s \
  target/tty-subject/debug/kokewm --backend nested --modifiers <段> --validation fatal --census-check \
    --stats <run>/stats.log --exit-after 1200s \
    --run "foot --config=/dev/null sh -c 'echo foot on kokeWM; exec sleep 3600'" \
    --run 'GTK_A11Y=none gtk4-demo' \
    --run 'VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland' \
    --run 'for i in $(seq 10); do weston-simple-dmabuf-feedback || { …; exit "$s"; }; done; …'
```

- デスクトップ: DP-2 は 3840x2160、スケール 1.5、約 144 Hz(VRR)。DP-4 は 2K、スケール 1、60 Hz。HDMI-A-2 もある(ドラッグの間だけ窓が enter する)。ユーザーのメモの「2k」は DP-4、「4k」は DP-2。
- 実行のディレクトリ(元は `target/nested-runs/<実行>/`。ここに入れたものは末尾の「ファイル」): `kokewm.log`(`KOKEWM_LOG=debug`。元はクライアントの標準エラーを含む)、`stats.log`(ネストの行は `host_commit` を持つ)、`steps.log`(ユーザーの操作のメモ。UTC と CLOCK_MONOTONIC の時刻)、`summary.txt`、`start.txt`、`cmd.txt`、`exit-code` など。
- 解析は、実行ごとの解析役 4 人と、統合担当の検算(`check.py`、`drag.py`、`late.py` と出力 `out-*.txt`。`runs.tar.xz` の `analysis/`)で行った。この README の数字は、統合担当がファイルから計算し直したもの。解析役の報告とスクリプト(git の外の `target/u1-analysis/`)はここに入れていない。
- この README は 2026-10-01 の解析の記録(元は git の外の `target/u1-analysis/README.md`)に、ユーザーの答えと決定(下の「ユーザーの答えと決定」)を足したもの。コードについての文はビルド 8528182 のもの。
- 時計: `start.txt` の UTC と CLOCK_MONOTONIC の組で kokewm.log の時刻を stats の時計に写した。`steps.log` の 2 つの時刻は、この写しと 2 µs 以内で一致する。ユーザーのメモは操作の 1–4 秒前に書かれている(メモを打ってから操作した)。
- 同じビルドの `target/nested-runs/20261001-1837*`〜`1840*` の 4 つは G5 の確かめ(ホストは `target/g5-verify/` の headless sway)で、U1 には数えない(linear の終了コード 137 は、その `steps.log` の「stop kokewm, then Ctrl+C twice」の回)。

## 実行

| 実行 | 段 | 長さ | 操作(`steps.log`) | 終了コード | 終わり方 |
|---|---|---|---|---|---|
| `20261001-185518-all` | all | 317.4 秒 | ドラッグ 2 回、リサイズ(大きく、小さく)、最小化、復帰、閉じる | 0 | ホストが窓を閉じた |
| `20261001-190120-linear` | linear | 78.8 秒 | ドラッグ 2 回、最小化、復帰、閉じる(**リサイズなし**) | 0 | 同じ |
| `20261001-190249-tiled` | tiled | 75.3 秒 | ドラッグ 2 回、リサイズ 2 回、最小化、復帰、閉じる | 0 | 同じ |
| `20261001-190419-ccs` | ccs | 69.3 秒 | ドラッグ 2 回、リサイズ 2 回、最小化、復帰、閉じる | 0 | 同じ |

- 4 つとも終了の要約は `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=3 device=destroyed`(`--validation fatal --census-check`)。セッションの写しは前後で同じ、`cleanup.txt` と `dbus.log` は空。
- 各段は 1 分以上(計画の逸脱 8)。ドラッグは 4 段とも 1 回目が DP-2 → DP-4、2 回目が DP-4 → DP-2(enter / leave の行から)。

## 結果

**ログで確かめたこと**(4 段とも)

| | all | linear | tiled | ccs |
|---|---|---|---|---|
| 許可リストの外の WARN / ERROR | 0 | 0 | 0 | 0 |
| calloop の WARN(許可リスト) | 5 | 0 | 0 | 1 |
| configure / それ自身の commit で ack | 212 / 212 | 16 / 16 | 121 / 121 | 95 / 95 |
| ack までの遅れ p50 / 最大 | 1.24 / 3.48 ms | 2.32 / 3.99 ms | 1.19 / 3.33 ms | 1.20 / 3.29 ms |
| 幾何の変化 / round(論理 × スケール) でないもの(.5 の丸めを含む変化) | 191 / 0(152) | 3 / 0(0) | 108 / 0(82) | 82 / 0(66) |
| 提示の試み submitted / skipped / exhausted / bufferless | 43242 / 1 / 0 / 0 | 10072 / 0 / 0 / 0 | 10073 / 1 / 0 / 0 | 9063 / 0 / 0 / 0 |
| `host_commit` | 1..43242、途切れ 0 | 1..10072、0 | 1..10073、0 | 1..9063、0 |
| 最大の in_flight | 2(3 フレーム) | 2(seq 2 だけ) | 1 | 1 |
| 古い frame done(`dropped a stale host frame done`) | 203 | 18 | 114 | 91 |
| shm: 「SIGBUS caught on access on shm pool」/ `invalid_fd` | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |

- configure と ack: どの configure も、その後の最初の commit(バッファ付きの submitted)でちょうど 1 回 ack された。serial は増えるだけで、保留は常に 1 個まで。configure にない serial の ack は 0。状態は Wayfire のフォーカスに従う(all のリサイズは `[activated]`、tiled と ccs のリサイズは `[]`)。
- 大きさ: 論理 1280x800 はスケール 1.5 で 1920x1200、1.0 で 1280x800。リサイズの論理の大きさは、all で幅 600–1501・高さ 257–1009(大きくして 1501x1009、小さくして 600x257 まで、最後は 634x301)、tiled で幅 931–1468・高さ 710–916、ccs で幅 1143–1569・高さ 778–936。幾何の変化ごとに描画の状態が無効化された(epoch の数 = 幾何の変化の数)。これは kokewm が導いたバッファの大きさの確かめで(CP3 と同じ方法)、debug のログはホストに送ったバッファの大きさを書かず、U1 は grim で撮っていない。画素の 1:1 の比較は e2e(`nested_pattern`)が持つ。
- クライアント: 4 段とも 4 つが起動した。foot は対応しないプロトコルの warn を、vkcube は「Selected GPU 0: Intel(R) Arc(tm) A770 Graphics (DG2)」を、gtk4-demo は highlight の Message を出した。weston-simple-dmabuf-feedback は 10 回とも形式の表を出し、ループは「ran 10 times」と終了 0(開始の 29.45–29.88 秒後)。閉じたとき残っていた 3 つ(foot、gtk4-demo、vkcube)に TERM を送った。「Broken pipe」4 行と「Hangup」1 行はすべて foot のもので、「the host closed the window」の後にだけ出る。protocol error の行はない。
- shm(CP5 の候補 2 の監査した写し): foot(shm のクライアント)は終了までつながり、SIGBUS の行も `invalid_fd` もない。Smithay の「SHM pool resize failed」もない。foot は既定の大きさで、5120x2880 の面は読んでいない(計画の段階 5 の 11 のとおり)。

**修飾子の段**(ホストのバッファの形式の行と、weston-simple-dmabuf-feedback が 10 回とも同じに出した表。トランシェは 1 つ、主の装置と対象の装置は renderD128、flags なし)

| 段 | ホストのバッファの候補(XR24) | クライアントへの広告(ARGB8888、XRGB8888、ABGR8888、XBGR8888 のそれぞれに) |
|---|---|---|
| all | LINEAR、4_TILED、4_TILED_DG2_RC_CCS、4_TILED_DG2_RC_CCS_CC | LINEAR、X_TILED、4_TILED、RC_CCS、RC_CCS_CC(20 組) |
| linear | LINEAR | LINEAR(4 組) |
| tiled | LINEAR、4_TILED | LINEAR、X_TILED、4_TILED(12 組) |
| ccs | LINEAR、4_TILED、4_TILED_DG2_RC_CCS | LINEAR、X_TILED、4_TILED、RC_CCS(16 組) |

- `ModifierPolicy`(`vk_smithay::formats`)のとおり: 段ごとに足され、X_TILED はサンプルだけ(描画先のホストのバッファには入らない)、MC_CCS はどの段にもない。ホストのバッファが実際にどの修飾子で確保されたかは、ログにも stats にもない。

**ペーシング**(P1–P4 は `crates/kokewm/tests/e2e/pacing_rules.rs` の定義を stats.log に当てた)

| | all | linear | tiled | ccs |
|---|---|---|---|---|
| ホストの周期 DP-2 / DP-4(frame done の間隔の中央値) | 6.948 / 16.669 ms | 6.951 / 16.671 ms | 6.943 / 16.670 ms | 6.948 / 16.665 ms |
| P1: 厳密(stats の frame done だけ)/ 飢餓も frame done に数える | 9 / 0 | 3 / 0 | 2 / 0 | 3 / 0 |
| P2'(全体を 1 つの区間、周期は全体の中央値) | 6.949 ms、43036 中 22 遅れ、**99.949 %** | 6.953 ms、10051 中 14、**99.861 %** | 6.947 ms、9956 中 6、**99.940 %** | 6.950 ms、8970 中 9、**99.900 %** |
| P2 の分け方: frame done → 描き始め p50 / 最大 | 0.245 / 5.010 ms | 0.137 / 1.553 ms | 0.170 / 2.189 ms | 0.108 / 0.982 ms |
| 描き始め → commit p50 / p99 / 最大 | 2.940 / 3.845 / 17.926 ms | 2.687 / 3.645 / 17.543 ms | 2.706 / 3.533 / 11.944 ms | 2.391 / 3.623 / 11.826 ms |
| P4: 枯渇 / in_flight > 2 | 0 / 0 | 0 / 0 | 0 / 0 | 0 / 0 |

- P1: 厳密に数えた違反は、すべて最小化の間の飢餓の commit(1.002–1.004 秒ごと)。stats.log は飢餓の「counting one」を frame done として書かない(`FrameLog` の frame done はホストの frame done だけ)。CP3 の定義(frame done と飢餓の 1 区間に、ack のない commit は 1 回まで)では 4 段とも 0。e2e は最小化しないので、この差に当たらない。
- P2': 4 段とも e2e のゲート(`P2_GATE` 99 %)を超える。P2 が測らない仕事のあった frame done(`p2_left_out`)は 0。全体の周期は DP-2 の値なので、DP-4 の上のフレームは厳しく判定される(DP-4 の周期 16.67 ms で判定すると、all の seq 35187 と tiled の seq 5826 は間に合っていて、遅れは 21 と 5)。解析役の数字の違い(linear の 9843 中 14 は e2e の両端の切り詰め、tiled の 99.969 % は定常の区間だけ)は区間の取り方による。
- 遅れた 51 フレーム(4 段の合計)は、どれも frame done から描き始めまでが 3.14 ms 以下で、描き始めから commit(kokewm 自身の提示)が 5.5–17.9 ms だった。ペーシングの待ちではない。下の「異常と説明」の 1。
- P3: 4 段とも対象の区間がない(vkcube が描き続ける。e2e の P3 は 3.5 秒のアイドル)。最小化の間は、飢餓の commit 1 回(約 1 秒)あたりの起床が 4–6 回で、P3 の上限(10 回/秒)より少なく、空回りしない。
- VRR: DP-2 の周期は 6.943–6.951 ms(143.9–144.0 Hz)で、出力の最大の頻度。kokewm の commit の遅れでホストの周期が伸びてはいない。

**最小化**(CP3 で見たとおり)

| | all | linear | tiled | ccs |
|---|---|---|---|---|
| states=[] から全出力の leave(と `visible=false`)まで | 0.511 秒 | 0.509 秒 | 0.511 秒 | 0.510 秒 |
| frame done が止まった長さ | 9.623 秒 | 3.674 秒 | 2.905 秒 | 3.022 秒 |
| 飢餓の commit(`no host frame done in time; counting one waited_ms=1000`) | 9 回、1.0023–1.0025 秒ごと | 3 回、1.0035 秒ごと | 2 回、1.0034 秒 | 3 回、1.0034–1.0042 秒ごと |
| 復帰で一度に done になった保留の callback | 10 | 4 | 3 | 4 |

- 4 段とも `hidden:` の行は 0。約 1 Hz の源は飢餓で、非表示の間引きではない(CP3 と同じ)。
- 復帰では、DP-2 への enter、`[activated]` の configure、`visible=true` が同じ dispatch で届き、ack の commit は 1.15–3.41 ms 後。保留の callback(最小化の前の最後の commit と飢餓の commit の分)は、ack の直後に一度に done になり、古い frame done として捨てられた。

**ドラッグ**(4 段で 8 回)

| | all | linear | tiled | ccs |
|---|---|---|---|---|
| 全出力に enter していた長さ(1 回目、2 回目) | 0.669、1.104 秒 | 0.616、0.654 秒 | 0.721、0.819 秒 | 0.570、0.970 秒 |
| その間の frame done | 145.0、141.4 回/秒 | 141.3、137.5 回/秒 | 142.9、140.4 回/秒 | 143.9、141.3 回/秒 |

- Wayfire はドラッグの間、窓を全出力(DP-2、DP-4、HDMI-A-2)に enter させ、preferred_scale は 1.5 になる(CP3 で既知)。そのため DP-4 の上でも、ドラッグの間はスケール 1.5 のバッファだった(上の長さ、最大 1.1 秒)。落とすと 1 つの出力だけに entered。

## 異常と説明

1. **P2' の遅れ 51 フレーム**(all 22、linear 14、tiled 6、ccs 9)。どれも kokewm の提示(描き始めから commit)が長かったもので、ふだんの p50 2.4–2.9 ms に対して 5.5–17.9 ms。debug ビルドと `--validation fatal` で、144 Hz の周期 6.95 ms に対する余裕が約 4 ms しかない(S3 では validation ありの 4 つのクライアントで中央値 2.37 ms)。分けると:

   | 分類 | all | linear | tiled | ccs | 計 |
   |---|---|---|---|---|---|
   | 開始の直後(最初のクライアントのバッファ。seq 3–5) | 1 | 0 | 0 | 1 | 2 |
   | スケールの切り替えの直後(ドラッグの始めと落とし。新しいホストのバッファ) | 3 | 2 | 3 | 2 | 10 |
   | all の約 1 秒のホストの停止(下の 2) | 3 | — | — | — | 3 |
   | kokewm の側に事象のないもの | 15 | 12 | 3 | 6 | 36 |

   - スケール 1.0 → 1.5 の切り替えは 4 段とも、その後の 2 フレームが遅れた(11.9–13.1 ms、次に 7.2–7.9 ms)。1.5 → 1.0 は all と tiled で 1 フレーム(8.0–8.5 ms。DP-4 の周期では間に合っている)、linear と ccs で 0。
   - 事象のないものは、まとまって出る: linear の 10:01:55.83–56.07 UTC(9 フレーム、最大 17.5 ms。Wayfire がフォーカスを外した `states=[]` の約 0.4 秒後)、ccs の 10:04:58.19–58.43、10:05:09.84、10:05:28.15–28.17 UTC など。いくつかはホストの frame done の間隔の乱れ(13–22 ms)と重なる。原因(CPU の順番、GPU、ホストのバッファの確保)は、このログでは分からない。
2. **all の約 1 秒のホストの停止**(09:59:46.37–47.39 UTC、「drug done」と「resize big」の間、DP-2 の上): 5 つの commit の frame done が 337、242、221、122、48 ms 後に来た(Wayfire が約 1 秒描かなかった)。同じ時に kokewm の提示も 5.4、17.9、13.2、5.5 ms に伸びた。kokewm は 09:59:44–49 に何も記録しておらず、起床も 3–5 回/試みのまま。ホストと kokewm が同時に遅れたので、デスクトップか GPU の側の出来事と読む(確かめていない)。
3. **最初の約 30 秒の提示が軽い**: 描き始めから commit の中央値は、weston-simple-dmabuf-feedback のループの間 0.56–0.60 ms、ループが終わった後 2.92–3.00 ms(4 段とも、ループの終わりの時刻で段になる。ループの間も、1 回ごとの入れ替わりの 3 秒ごとに 3–4 フレームだけ 1.5 ms を超える)。このクライアントの窓が全画面で kokeWM の窓全体を覆い(kokeWM は fullscreen の要求に応えて出力を覆わせる。`app::xdg_shell`、`app::windows`)、ほかの 3 つが描かれなかった、と読む。ログでは確かめられない(debug に窓の行がない)。
4. **weston-simple-dmabuf-feedback は操作の時にいなかった**: 4 段とも開始の 29.45–29.88 秒後に 10 回を終え、最初の操作(開始の 36.6–242.6 秒後)より前。各段で出て、段の形式の表を受け取り、終了 0 だったが、ドラッグ、リサイズ、スケールの切り替え、最小化、閉じる操作は foot、gtk4-demo、vkcube でだけ確かめた(開始時の DP-2 のスケール 1.5 は経験した)。
5. **linear の段はリサイズなし**: 幾何の変化は開始とドラッグ 2 回の 3 つだけ。リサイズは all、tiled、ccs の 3 段で行った(リサイズの幾何の変化は 188、105、79)。
6. **ドラッグの frame done は合算されなかった**: 全出力に entered の間 137.5–145.0 回/秒で、CP3 の 152–161 回/秒(144 より多い)は再現しなかった。U1 のドラッグは短い(0.57–1.10 秒。CP3 は 0.87–3.8 秒)。原因は調べていない。受け入れの条件ではない。
7. **ドラッグの途中の非アクティブ化**: 8 回とも、全出力への enter の 0.10–0.28 秒後に `states=[]` の configure が来て、落としたときに `[activated]` に戻った。どちらも普通に ack された。CP3 のログにも 6 回中 2 回ある(CP3 の README には書いていない)。Wayfire の振る舞い。
8. **calloop の WARN**(許可リスト): all で 5 行(開始の 8.44、20.44、23.44 秒)、ccs で 1 行(5.87 秒)。どれも weston-simple-dmabuf-feedback の 1 回の終わり(3 秒の周期に合う)で、計画に「調べていない」と記録済みのもの。
9. **skipped 1 つ**(all と tiled の seq 4、開始の直後。seq 3 の frame done が仕事を見つけなかった後): そのため `seq` と `host_commit` は seq 5 から 1 ずれる。linear と ccs は `host_commit` = `seq`。
10. **最初のフレームはスケール 1.0**: 最初の configure(0x0、`[]`)に 1280x800 で答えた数 ms 後に、DP-2 への enter と preferred_scale 1.5 が来て、1920x1200 に替わった。スケールを知る前のフレームで、1:1 の条件には当たらない。
11. **all のメモの名前**: 「drug to dp2」の後、窓は DP-2 → DP-4 に動き、「drug to dp4」の後に DP-4 → DP-2 に動いた。後の 3 段の「drag to 2k」「drag to 4k」と同じ向きなので、メモの「dp2」は 2K(DP-4)のことと読む。
12. **ホストのバッファの形式の行**: Intel の修飾子を `Unrecognized(72057594037927945)` のように 10 進で書く(Smithay の Debug の表示)。意味は上の表のとおりで、見た目だけの問題。

## 受け入れ(計画 4.2 の U1)

| 条件 | 判定 | 根拠 |
|---|---|---|
| Wayfire で 4 つのクライアントが出る | 満たす(ログとユーザーの目視) | 4 段とも 4 つが起動して接続し、それぞれ出力を出した。weston-simple-dmabuf-feedback は 10 回とも表を出して終了 0。ユーザー: 4 つのクライアントが出た |
| 修飾子の各段(all、linear、tiled、ccs)で崩れない | 満たす(ユーザーの目視) | 段ごとの広告は方針どおり。ログに崩れを示すもの(validation、枯渇、描画の失敗、protocol error)はない。ユーザー: 崩れはなかった |
| 終了コード 0 | 満たす | 4 段とも 0、窓を閉じて終わり、要約は `census=ok validation_errors=0 device=destroyed` |
| ack | 満たす | 444 の configure がそれぞれちょうど 1 回、その後の最初のバッファ付きの commit で ack された |
| 1:1 の画素 | 満たす(ログの方法) | 384 の幾何の変化すべてで buffer = round(論理 × スケール)。CP3 と同じく kokewm が導いた大きさの確かめで、grim の比較ではない |
| WARN / ERROR 0(calloop の WARN を除く) | 満たす | 許可リストの外は 4 段とも 0 |
| 計画 7 の操作と各段 1 分 | 満たす(linear はリサイズなし) | 各段 69–317 秒。ドラッグ(DP-2 ⇔ DP-4)、最小化、閉じるは 4 段とも |
| (参考)ペーシング P1–P4 | 満たす | P1 0(飢餓を数えて)、P2' 99.86–99.95 %、P4 違反 0、P3 は対象なし。最小化は CP3 と同じ |
| (参考)shm の写し | 満たす | SIGBUS 0、`invalid_fd` 0 |

**判定**: **U1 は合格**(2026-10-01)。ログで決められる条件は 4 段ともすべて満たし、ユーザーの目視の 2 つ(4 つの窓が出たこと、各段で崩れがないこと)もユーザーが答えた。受け入れの範囲(feedback のクライアントの操作、linear のリサイズ、ログの方法の 1:1)は、下のユーザーの決定で確定した。

## ユーザーの答えと決定(2026-10-01)

解析の後にユーザーに尋ねた 6 つの問いへの答え(元の控えは git の外の `target/m1a-completion-pending.md`):

- 問い 1(目視): 4 段とも 4 つのクライアントが出て、崩れはなかった。操作(ドラッグ、リサイズ、最小化、閉じる)は問題なかった。DP-2(スケール 1.5)の柔らかさはわずか(クライアントは ceil(1.5) = 2 で描かれて縮む。計画の段階 5 の 7 で前もって伝えたとおり)。
- 問い 2–4: **U1 の範囲を受け入れる**(ユーザーの決定 4): weston-simple-dmabuf-feedback が操作の前に終わったこと、linear の段のリサイズがないこと、1:1 の画素をログの上の大きさ(kokewm が導いたバッファの大きさ)で確かめたこと。やり直しはしない。
- 問い 5–6(任意。デスクトップのカクつきの時刻、all の段のメモの名前): 答えの記録はない。
- 尋ねた問いの元の文: 1 は 4 段それぞれの窓と崩れ(特にドラッグで出力をまたいだ直後、DP-4 の上でスケール 1.5 のバッファだった 0.6–1.1 秒、リサイズの間と後、最小化から戻した直後)、2 は feedback のクライアントを「各段で出た」とするか、3 は linear のリサイズ、4 はログの方法の 1:1、5 は 18:59:46.4–47.4(all)、19:01:55.8–56.1(linear)、19:04:58.2、19:05:09.8、19:05:28.2(ccs)にデスクトップで何かあったか、6 は all の段のメモ「drug to dp2」「drug to dp4」の意味(時刻は JST)。

## 後に回す候補(2026-10-01 の提案。決めていない)

- stats.log に飢餓の「counting one」を frame done として(または別の欄で)書く。今は最小化を含む実行で、`pacing_rules` の P1 を stats だけで当てると、飢餓の commit が違反に見える。
- ホストのバッファの実際の修飾子と大きさを debug に 1 行出す(`drm_modifiers::name` の名前で)。1:1 と修飾子の段を、ログの値で確かめられるようにする。
- 提示の 5.5–17.9 ms の裾の原因を分ける: S3b の「M1b へ」の stats の足し(run_delay、切り替えの数、描画と commit の分け方)と release ビルドでの比較が、ネストにも使える。
- ドラッグの frame done の合算が CP3 と違う理由は調べていない。

1 つ目の前提は HEAD(96b6baf)でもそのまま: stats.log は飢餓を frame done として書かない(`app::nested` が `FrameLog::frame_done` を呼ぶのは `HostEvent::FrameDone` のときだけ)。ほかは HEAD で確かめていない。

## ファイル

- `runs.tar.xz`(一覧は `tar -tJf runs.tar.xz`、1 つを読むには `tar -xJOf runs.tar.xz <パス>`): 4 つの実行のディレクトリ。それぞれ `summary.txt`(nested-run.sh の要約)、`cmd.txt`(kokewm の argv と環境の変数)、`start.txt`(開始の時刻、UTC と CLOCK_MONOTONIC の組、木の ID、ホスト、段)、`steps.log`(ユーザーの操作のメモ)、`exit-code`、`kokewm.log`、`stats.log`。ほかに `analysis/`(統合担当の検算のスクリプト `check.py`、`drag.py`、`late.py` と、その出力 `out-all.txt`(all)と `out-small.txt`(linear、tiled、ccs))。`python3 analysis/check.py <実行のディレクトリ>...` は、展開した実行に回すと同じ出力になる(linear で確かめた)。
- `kokewm.log` は kokeWM 自身の行(時刻で始まる行)だけにした。除いたのはクライアントの標準エラー(foot の warn と Broken pipe、vkcube の「Selected GPU」、gtk4-demo の Message、weston-simple-dmabuf-feedback の形式の表と、nested-run.sh の繰り返しの「ran 10 times」)。上の「修飾子の段」のクライアントへの広告の表は、その形式の表から読んだもの。「ran 10 times」は `summary.txt` にも写っている。
- 入れなかったもの: `env.txt`、`stdout.log`、`rt/`、pid、`nested-run.sh` の写し、`session-before.txt` / `session-after.txt`(前後で同じ)、空の `cleanup.txt` と `dbus.log`、G5 の確かめの 4 つの実行、解析役の報告と作業のスクリプト。
- 私的なデータ: 残した行にクリップボードの中身、URL、打った文字、窓の題はない(この 4 つの kokewm.log に窓の題の行はない)。パスはリポジトリの中と、ホストの表示のソケット(`/run/user/1000/wayland-1`)だけ。`steps.log` はこの試験のためのユーザーのメモ(操作の名前)だけ。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: ホームのディレクトリのパス(4 つの `cmd.txt`、16 か所)は `~` で始まる形にした。tar の所有者はもとから 0/0。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
