# CP-M5b-1 の Codex の見直しと Y0 の決め(記録)

- ステータス: 記録(2026-10-16、CP-M5b-1 の作業の時点)。M5b の成立の確認(Y0)の決め、波 1 の Codex の見直しの仕分け、m5b-plan 9 章の見積り直し。文書だけの作業で、コードは変えていない。コミットは統合。
- 範囲: ブランチ `m3` の e241e31(M5b の波 1 の後)。Codex は 4 つの束を読むだけで見た: **H1**(4515929..61ddb5c。M5a の J-2201 の queue の待ちと CP-M5a-4 の minor の直し)、**H2**(61ddb5c..e241e31 の `crates/koke-color`。K1–K3、K6)、**H3**(同じ範囲の Q1 と W6。color-management の manager と版ごとの広告、ClientCaps、EDID の色度、上書き)、**H4**(同じ範囲の H2 の道具(drm.debug のガード、`tty-run.sh`、`tty_report::drm_debug`、帯域の見積り)と Y0 の記録、m5b-plan の頭の記録の問い (a)–(g))。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5b-1/{H1,H2,H3,H4}.md`(と `.err`、`.exit`、`.pid`)、値の照らし `target/m5b/cp1/cp1_values.py`、赤 `target/m5b/cp1/red/YUV-table-depth/`、門のログ `target/m5b/cp1/logs/`、patch `target/m5b/cp1/CP1.patch`。Y0 の生の記録は `target/m5b/y0/`(要約は `docs/research/evidence/m5b-y0/`)。
- 判断: `docs/design/judgment-log.md` の 43 章(J-2526–J-2548。仮の番号の J-2526–J-2548 は統合でそのまま確かな番号にした)。
- 略: m5b-plan の略(`KC/`、`KCO/`、`KG/`、`KR/`、`CM`)と同じ。`H1-1` は束 H1 の 1 番目の指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。(a)–(g) は m5b-plan の頭の記録「M5b の波 1 の統合」の「CP-M5b-1 で決めるもの」。

## 0. 要約

- **回した**: 4 つの束。どれも終了コード 0 で 1 回で完了した(再試行なし)。Codex は読むだけで(sandbox は read-only)、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。
- **指摘**: 10 件(Codex の重さ: critical 0、major 6、minor 4)。束ごとに H1 1、H2 3、H3 1、H4 5。
- **仕分けの後**: critical 0、**major 1**、minor 9。判定は確か 9、重複 1(H3-1。J-2476、J-2520 の開いた項)、推測のまま 0、取り下げ 0。major から minor に下げたのは 5 件(H1-1、H2-1、H4-1、H4-2、H4-4。どれも製品の振る舞いは正しく、試験か記録の覆いだけが弱い。cp-m5a-4-review 2 章の物差し)。
- **確かな major**(1 件。**閉じた**(2026-10-16、CP-M5b-1 の直し。コミット「CP-M5b-1 fixes」。6.1 の注、judgment-log 44 章)。この CP の時点では開いていた): **H4-3**(`tty_report::drm_debug` の解析器が、失敗した DP の計算の connector と pixel clock を次の計算に持ち越し、6.17.9 の i915 の文言 `Limiting display bpp to` を読まない。S10-1c の s10-144 の記録で測る出力を取り違えうる)。この CP で自分でも確かめた(`drm_debug.rs:84-115` の `next` は `DP lane count` でしか空にならない。`~/git/linux-6.17.9` の `intel_display.c:4318` の文言は `Limiting display bpp to` で、`pipe_bpp` を下げるときだけ出る)。
- **(a)–(g) の決め**(4 章。どれも Y0 の測った値を先に、推論は推論と書いた): (a) YUV は NV12 も P010 も shader の道、共有のレイアウトのまま。(b) P010 は R16 / R16G16 の view と `65535/65472` の補正を範囲の変換の前に(先に clamp しない)。**決めの中で見つけた不足**: CP-M5b-0 で凍った push の `z`(YUV の表の番号 1–6)は code の深さを持たず、P010 を 8 ビットの定数で解くと最大 6.4 コードずれる(赤)。番号を 1–12 に広げ、7–12 を 10 ビットの行にする(offset と型は変えない)。(c) DISJOINT は要らず D5 は後に回す。本当に複数の BO の YUV は Vulkan の前に `PlaneLayout` で断る負の試験を D3 に。(d) W4 の候補は NV12 と P010 × {LINEAR、X_TILED、4_TILED}、能力の確かめが通った組だけ、scanout の tranche に YUV を入れない。(e) `extended_target_volume` は M5b で作り、`ColorSupport` の別の欄で、FP16 の能力と範囲の外の値の道の試験が入るまで偽。(f) 4.4 の表はそのまま、feature 6 の行だけ (e) に。(g) `nested_yuv_nv12` の主は ANV の書き出し(既知の画素)、外の作り手の確かめは VA-API(`ext_mpv_vaapi_dmabuf`)と、ANV だけで作れる「1088 行の割り当てを 1080 行として import」の L3。
- **見積り直し**(7 章): 集中作業は 21.4–33.35 週 + 予備 1–2.5 週(前は 20.25–31.7 週 + CP-M5b-0 の +0.5–0.9 週 + 予備 1.5–3 週)。済んだのは 5.05–8.2 週、残りは 16.35–25.15 週。**暦の較正を M4、M5a と M5b の今までの実の時間で直した**: 壁時計で集中作業 1 週あたり 1.15–2.34 時間(前の仮説は 4–5 時間と最長の道の 1 週 0.6–0.8 日)。残りのエージェントの作業は約 19–59 時間(推論。波と CP の周期 4–7 時間 × 4 回と CP と R の分で 27–49 時間とも合う)。S9、S10 とユーザーの待ちは別で、暦は確約しない。
- **ユーザーに聞くこと**: ない。どの決めもユーザーの決めたことを変えない(goal の下の推奨の採用。出どころ A)。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| H1 | 4515929..61ddb5c(J-2201: 推定の GPU の費用に queue の待ち、`CompletionWatch`、stats の `t_gpu_done`。CP-M5a-4 の G2-3、G3-1〜3、G4-3) | gpt-6.1-sol、medium | 152,871 | 0 / 1 / 0 | 0 / 0 / 1 | 1 / 0 / 0 / 0 |
| H2 | 61ddb5c..e241e31 の `crates/koke-color`(K1–K3 の `Tf`、`SignalLuminance`、`Primaries::validated`、`ImageDescription`、K6 の `ycbcr`) | gpt-6.1-sol、medium | 149,698 | 0 / 1 / 2 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |
| H3 | 同じ範囲の Q1(`wp_color_manager_v1` の v3 の global、版ごとの広告、ClientCaps、仮の `unserved.rs`)と W6(EDID の色度、上書きの clamp) | gpt-6.1-sol、medium | 149,062 | 0 / 0 / 1 | 0 / 0 / 1 | 0 / 0 / 0 / 1 |
| H4 | 同じ範囲の H2(`drm-debug-guard.sh`、`tty-run.sh` の drm.debug、`tty_report::drm_debug`、`dp_link.rs` の WARN)、Y0a–Y0c の記録、問い (a)–(g) | gpt-6.1-sol、fast、medium | 169,732 | 0 / 4 / 1 | 0 / 1 / 4 | 5 / 0 / 0 / 0 |
| 計 | — | — | 621,363 | 0 / 6 / 4 | 0 / 1 / 9 | 9 / 0 / 0 / 1 |

## 2. 仕分けの規則

- どの指摘も、Codex が引いた行を e241e31 のコードと文書で読み、規範(CM の XML、付録、i915 の 6.17.9 の源)と git の外の生の記録(`target/m5b/y0/wsi/results/`)で道筋を確かめた。数の主張は python3 で計算し直した(H2-1 の `c1^m2`、H2-2 の逆の減り、H2-3 の鍵の張りつき、帯域の表)。
- 重さは cp-m5a-4-review 2 章と同じ物差し: 製品が正しく試験や記録の覆いだけが弱いものは minor。誤った振る舞いが受け入れの判定(S10 の行)を誤らせうるものは major。H4-3 は s10-144(12 の 6 の 144 Hz の HDR の判定の材料)で別の connector と mode の組を作れるので major のまま。H4-1 と H4-2 は異常の道の記録の捨てで、drm.debug の戻しそのものはガードが行う(J-2482)ので minor。H4-4 は捨てる枝の記録の注の問題で、結論(Mesa は v1 の列を受ける)と本番の Q1(`manager.version()` で列を選ぶ)は正しいので minor。
- 重複は cp-m5b-0-review、cp-m5a-4-review、judgment-log 40–42 章、m5b-plan の頭の記録の開いた項と照らした。H3-1 は J-2476、J-2520 の開いた項と同じ。H4-1 と H4-4 は一部が J-2488(s10-144 の定義は S)と J-2520(版ごとの煙)に重なるが、新しい点があるので確かにした。
- Codex が欠陥なしとした所見(H1 の 3 つ、H3 の焦点の 5 点、H4 の帯域の見積り)は数えず、記録だけにした。

## 3. 仕分けの表

### 3.1 H1(J-2201 と CP-M5a-4 の minor)

Codex は終了コード 0 で、再試行なしの 1 回目で完了した。読むだけの確かめで、ビルド、試験、GPU には触れていない。製品コードの誤りは挙げていない。確かめは e241e31 のコードでたどった: TTY のフリップの処理は `seen_done` の前に必ず `runtime.completed()`(look)を呼ぶので、`gpu_done=1` の行には必ず `t_gpu_done` が書かれる(この不変条件は決定的な試験にできる)。

| ID | Codex の重さ | 判定 | 重さ | 指摘 | 場所 | 根拠 | 直し |
|---|---|---|---|---|---|---|---|
| H1-1 | major | 確か | minor(下げた) | queue の待ちの配線(`Runtime::seen_done` から `RenderStarts::flipped` と `FrameLog::gpu_done_seen` へ。TTY と headless の両方)を、決定的な試験がどれも見ていない。配線が `None` に切れても、パスの合計に戻って全部の試験が通る | `tty.rs:640-649`、`headless.rs:509-519`。`tty/gpu_tests/starts.rs:88-104` と `headless/gpu_tests/starts.rs:154-220` は `t_gpu_done` を見ない。`render_starts/tests.rs:214, 294` は `Some(flight.ready)` を直接渡す。`stats.rs:1179` は `gpu_done_seen` を直接呼ぶ。`headless_scheduler.rs:153, 215-238` は注記だけ | e241e31 で grep した。`t_gpu_done` と `seen_done` を読むのは L0/L2 の単体試験、e2e の構文解析、A/B の注記だけで、バックエンドの GPU 試験には 1 本もない。`GpuSample::measured` は seen が `None` のときパスの合計に戻るので、配線が切れても赤が出ない。製品の誤りではないので minor。修正前の A/B は (iii) で再現して落ちていたので、退行は非決定的に拾われる。開いた項には載っていない(重複ではない) | 試験を先に。TTY の `a_warm_head_…` と headless の stats 試験で、`outcome=submitted` かつ `gpu_done=1` の行が空でないこと、各行に `t_gpu_done` があり `t_commit <= t_gpu_done` であることを assert する(`t_frame_done` との大小は求めない)。写しで `gpu_done_seen` を `\|_\| None` に替えて赤を確かめる。推定への取り込みをバックエンドで見るのは任意で、偽の時計の注入はこの束では求めない |
| (所見) | — | 記録だけ | — | 観測の遅れは費用を上に偏らせ、最大値方式なので窓に残る。144 Hz では NoHeadroom から即時描画に戻りうる | `completion.rs` の look、`estimate.rs:63` | J-2371 で承認済みの選択。見直す条件(S9-2 の stats で待ちが伸びすぎるとき)は記録にある。S9-2 の replay で確かめる(handoff の 1) | なし(S9-2 の後の較正で見る) |
| (所見) | — | 記録だけ | — | A/B の `note gpu` の分布は生の `t_gpu_done − t_commit` で、推定の `max(passes, …)` とは違う | `headless_scheduler.rs:215-238` | 注記で判定には使わない。較正では区別が要る | なし(較正の時に区別を書く) |
| (所見) | — | 記録だけ | — | G2-3、G3-1〜3、G4-3 の minor の直しは妥当 | `arbitration.rs:158-176` ほか | Codex は欠陥を挙げていない | なし |

### 3.2 H2(色の模型 K1–K3、K6)

Codex は exit 0 で終わった。読んだのはコードだけ。3 件とも e241e31 のコードで道筋を追い、数値は python3 で確かめた: PQ の `c1^m2` = 7.309559025783966e-07、256 回で引く確率は約 1.9e-4。compound の逆: inv(O0) = 0.04045、inv(O0 + 1e-12) = 0.0404499704 で値が下がる。鍵: 1e-4 で割ると 9.22e14 cd/m² 以上で `i64::MAX` に張りつく。

| ID | Codex の重さ | 仕分けの後 | 判定 | 中身 | 直し(試験を先に) | ユーザーの決め |
|---|---|---|---|---|---|---|
| H2-1 | major | minor(下げた) | 確か | `every_tf_round_trips_the_unit_range` が PQ にも `signal(relative(E)) ≈ E`(1e-9)を求める。PQ は `0 ≤ E ≤ c1^m2 = 7.309559025783966e-7` をすべて光の 0 に写すので、そこでは `signal(0) = 7.31e-7` が返る。256 回で引いて落ちる確率は約 1.9e-4。goldens の黒の信号の 7.31e-7 とも食い違う。実装と doc は正しく、偽なのは試験の性質 | PQ のときは期待を `e.max(PQ_BLACK_SIGNAL)` にする。固定の試験として E = 0、黒の信号/2、黒の信号で rel = 0、`signal(0)` = 黒の信号を足す。PQ の式は変えない | いいえ |
| H2-2 | minor | minor(変えず) | 確か | compound_power_2_4 の逆(`Tf::electrical`)は区切り `O0 = 0.04045/12.92` の直後で下がる。前向きの 2.3e-9 の段差の隙間で、べき乗の枝を使うため。今の呼び手は試験だけで、効きは 3e-8 の信号の幅 | 赤: O0、O0 + 1e-12、0.0031308072830676823 で出力が減らないこと。直し: べき乗の枝に `.max(IEC_BREAK)` を付け、単調な一般化逆関数にする。J-2421 に、隙間は値域の外で厳密な往復を求めないことを追記する | いいえ(J-2421 と J-2442 は作業者と見直し手の決め) |
| H2-3 | minor | minor(変えず) | 確か | 輝度の鍵 `step(n, 1e-4) as i64` は 9.22e14 cd/m² 以上で `i64::MAX` に張りつく。`Nits::new` は上限を検べないので、max_cll 1e15 と 2e15 が同じ鍵になる。`step()` の注「i64 に十分収まる」は事実と違う。Wayland の uint からは届かず、公開の API からだけ届く。台帳はまだない | 赤: 上の 2 値で鍵が違うこと。直し: `DescriptionError::KeyValueOutOfRange` を足し、`parametric()` で主・mastering の輝度と MaxCLL/MaxFALL が鍵の範囲 [0, 2^63) に入ることを検べ、`key()` は失敗しないまま保つ。誤りは `invalid_luminance` に写す(Q2 の表に 1 行) | いいえ |

- 重複の照らし: cp-m5b-0-review(D-1〜D-17、定義域の J-2348、T9 の J-2362)、cp-m5a-4-review、judgment-log 42.1(J-2421、J-2442)、m5b-plan 4.3。同じ項はない。J-2442 は J-2421 の区切りを受けたが、隙間の中の単調性は見ていない。
- Codex が決めと合うとしたもの(読み B、関数ごとの定義域、`Primaries::validated`、0 を未設定とする扱い、v1 の mastering の範囲、PQ の基準の白、Windows の 2 つの固定の記述、Bradford の積の順、YCbCr の係数と量子化(H.273 の表 4、式 27–38)、T9 の格納コード)には反論しない。
- 付記(指摘として数えない): chroma の線を実際にサンプリングする固定の試験(`the_locations_move_a_chroma_line_between_luma_pixels`)は横方向の Type0 と Type1 だけ。座標の式は `chroma_coordinates_are_t10s` が 6 位置すべてを固めている。縦方向と Type2–5 のサンプリングの試験は、D3(GPU の YUV の表)と比べる時に足す(6.2)。

### 3.3 H3(Q1、W6)

Codex は正常に終わった(`H3.exit` は `codex exit 0`、`.err` の末尾は結論の文で、使用の上限やモデルの誤りはない。再試行なし)。読み取りのコマンドだけを走らせた(cargo も kokewm も走らせていない)。静的な読みで新しい機能の誤りは見つからず、クライアントの要求で合成器が panic する道もないとした。

| ID | Codex の重さ | 重さ | 判定 | 指摘 | 場所 | 根拠 | 直し | ユーザーの決め |
|---|---|---|---|---|---|---|---|---|
| H3-1 | minor | minor(変えていない) | 重複(J-2476、J-2520。m5b-plan の頭の記録の「開いた項」) | e2e の煙 `nested_color_manager_versions` がなく、本物の起動の道で global が出なくなっても CP の煙では捕まらない | `crates/kokewm/tests/e2e/`(ない)、`scripts/e2e-tiers.sh:20`、`KC/app/globals/color/tests.rs:98` | e241e31 で git grep すると、名前が当たるのは文書だけで、e2e の crate と `E2E_SMOKE` にはない。L2 は Fixture の上で `table_1_2` と列の全体を比べている。testkit の `bind_color_manager` はもうある | CP-M5b-1 の直し(J-2520)で足す。`nested_without_kms` の harness で v1–v3 を bind し、m5b-tables 1.2 から独立に書いた期待の列と比べる。`E2E_SMOKE` にも足す。写しで global の登録を外して赤を確かめる | いいえ |

焦点の点(Codex は欠陥なしとした。新しい指摘に数えない):

- 広告と版: `advertisement.rs:71` の表は XML と合う(srgb は v1 だけ、compound_power_2_4 は v2 から、windows_bt2100 は v3 だけ)。順序は intent → feature → tf → primaries → done。
- ClientCaps と拒む道: cap で global を絞らないのは ADR-029 決定 20 のとおり。束ねた版を越える要求は handler の前に `invalid_method` で落ちる。
- EDID: `edid.rs:109` の上位 8 ビットと下位 2 ビットの読みと /1024 は正しく、添字の前に長さを確かめている。`color.rs:182` は `Primaries::validated` を通る。
- 上書きの clamp: `color.rs:151` はピークを先に当て、平均と最小をそのピーク以下に抑える。非有限と負の値は捨てる。
- 既知の点: Unserved が `failed(unsupported)` を返すのは暫定の J-2477(Q2–Q4 で消す)。extended_target_volume を広告しないのは CP-M5b-1 の問い (e)(J-2481。4 章の (e) で決めた)。どちらも開いた項なので数えない。

### 3.4 H4(H2 の道具、Y0 の記録、(a)–(g))

Codex は 1 回目で正常に終わった。コードは読んだが、ビルド、試験、実行はしていない。e241e31 の `git show`、`~/git/linux-6.17.9` の i915 の源、git の外の Y0c の生の wire(`target/m5b/y0/wsi/results/v3/base.wire`)と照らした。5 件とも主張は確か。重さは H4-3 だけ major のまま。H4-1、H4-2、H4-4 は major から minor に下げた(きっかけが狭い、または捨てる枝の記録だけの問題で、結論はすでに正しい列を使っている)。帯域の見積りに誤りはない(`dp_link.rs` と `kms.rs:424` の WARN は設計どおり)。S10 で 5 つを別々に記録せよという勧めは、計画の PR-26 と s10-144 の行にすでにある(重複)。

| ID | Codex の重さ | 判定の重さ | 判定 | 何か | 場所 | 直し(試験を先に) | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| H4-1 | major | minor(下げた) | 確か(期待の口は S の s10-144 の定義と一部重複、J-2488) | release が cp の失敗を捨て、共有の log だけで合格にする。report は log がないと drm.debug の検べを飛ばす | `tty-run.sh:2947`、`:4140`、`tty_report/drm_debug.rs:177` | 書けない run dir で release が偽になる試験 → `cp -- ... \|\| return 1`。S が s10-144 の Expectations に drm_debug を持たせ、log がなければ FAIL | なし |
| H4-2 | major | minor(下げた) | 確か | hold の失敗の道で、戻しの失敗と log が捨てられ、EXIT の trap も黙る。saved が分からないとき `echo 0` を勧める | `tty-run.sh:2909-2940`、`:2973`、`:2980` | 書いた直後にガードを KILL する試験(失敗、log が残る、警告)→ release に run dir を渡し、失敗なら警告と summary。saved が分からないときは確かめを促す | なし |
| H4-3 | major | **major** | 確か(この CP でも確かめた) | 解析器の `next` が lane count でしか空にならず、失敗した計算の connector と clock が次に混ざる。fixture の「6.17.9」の文言が実の源(`Limiting display bpp to`、`pipe_bpp` を下げるときだけ出る)と違う | `tty_report/drm_debug.rs:82-115`、`:250-257` | 3 つの試験(失敗の後の別の出力、途中の行の欠け、6.17.9 の文言)→ connector の行で作り直し、config failure で捨て、2 つの文言を受ける。fixture か注を直す。**閉じた**(2026-10-16、CP-M5b-1 の直し。6.1 の注) | なし |
| H4-4 | major | minor(下げた) | 確か(版ごとの確かめは `nested_color_manager_versions` と重複、J-2520) | Y0c の仮の manager がグローバルの版の列を v1 の object に送った。v2/v3 の base の行は本物を写さない。結論(v1 の列)と本番の Q1(`manager.version()`)は正しい | `m5b-y0/wsi/driver.sh:16`、`y0c_cm.rs:91`、`table.txt:13` | `wsi.md` と `table.txt` に注を足す(この CP で足した。J-2542)。v1/v2/v3 の bind の確かめは `nested_color_manager_versions` で | なし |
| H4-5 | minor | minor | 確か | 出す root のコマンドが runs dir のないときに失敗し、道を引用符で囲まない | `tty-run.sh:2888`、`:4290` | runs dir のない写しと空白の道の試験 → `printf 'mkdir -p -- %q && sudo -b %q ...'` | なし |
| 帯域 | — | — | 誤りなし(勧めは PR-26 と s10-144 の行と重複) | HBR3 × 4 で 25.92 Gb/s。4K144 は 30 bpp で 38.45 Gb/s、18 bpp で 23.07 Gb/s。u64 の掛け算と `kms.rs:424` の WARN は正しい。数は「圧縮しない 30 bpp は入らない」だけを示し、6 bpc や DSC の証明ではない。TEST_ONLY の計算を含むので、commit した状態の証明でもない | `backend/tty/dp_link.rs:30` | 既定は 60 Hz のまま。S10-1c で framebuffer、max bpc、bpp input、圧縮の bpp、link の速さとレーンを別々に記録する(計画どおり) | なし |

(a)–(g) の Codex の勧めと判定(決めの中身と理由は 4 章):

| 問い | Codex の勧め | 判定 | 根拠と申し送り | ユーザーの決め |
|---|---|---|---|---|
| (a) YUV の道 | NV12 も P010 も shader の道。共有のレイアウトを保つ | 採る | README 2: shader の道は 3 つの modifier、6 つの位置、crop で 0–1。sampler の道は P010 で作れず、NV12 の type_4/5 は作り直しが要る。12 の 2 の推奨 (c) の結果 | なし(12 の 2 の推奨の通り) |
| (b) P010 の view | plane 0 は R16、plane 1 は R16G16、標本に `65535/65472` を掛ける。範囲の変換の前に掛け、先に limited へ clamp しない | 採る | README 28: ANV の R10X6 は `64v/65535` で、`v/1023` にならない。補正すれば 0。ADR-029 決定 29 と m5b-tables 4.7 の R10X6 の前提を改める | なし |
| (c) DISJOINT と D5 | 対象の装置では D5 を後に回す。D3 に負の試験を残す(同じ BO を指す別の fd は 1 つとまとめる、本当に複数の BO なら Vulkan の前に型つきの誤り) | 採る(まとめの部分は 4.7 の「同じ BO の fd の重なり」と重複) | README 39: iHD も mpv も BO は 1 つ。12 の 20 の推奨 (a) の結果。複数の BO を断る型つきの誤りを D3 の入口の検査に明に足す | なし |
| (d) W4 の広告 | 候補は NV12 と P010 × {LINEAR、X_TILED、4_TILED}。実機の能力の確かめが通った組だけを出す。YUV を scanout の tranche に入れない | 採る(能力の濾過は 2.1 の 8 / 3 の 25 と重複) | README 40: 4_TILED がないと VA-API の動画が dmabuf で届かない(推論)。M5a と ADR-029 の規則を保つ | なし |
| (e) extended_target_volume | M5b に入れる計画にし、対応を確かめてから広告する。feature 5 と一緒に出す。範囲の外、負、1 越えが decode、層、適応を通る試験 | 採る | wsi.md 4: Mesa の `EXTENDED_SRGB_LINEAR` は feature 6 を見る。12 の 8 の推奨 (a)(FP16 と Mesa の `EXTENDED_SRGB_LINEAR` の道を開く)を果たすのに要る。`ColorSupport` に windows_scrgb と並べて extended_target_volume を持たせ、確かめが通るまで偽にする。4.4 と Q1 の表、ADR-029 に注を足す | なし(12 の 8 の推奨の中身を満たす。明示の決めは変えない) |
| (f) 4.4 の表 | HDR10 の tf、primaries、版の分けはそのまま。(e) を採るなら feature 6 の行だけ変える。v2/v3 の object に deprecated の srgb を送らない。H4-4 の後に global の版 1–3 で確かめる | 採る | Mesa は v1 で bind するので v1 の列を受ける。版ごとの確かめは `nested_color_manager_versions`(J-2520) | なし |
| (g) `nested_yuv_nv12` の作り | 主の試験は ANV の書き出し(既知の画素)。外の producer の試験は VA-API(iHD の pitch と offset、1080 行の画像で chroma の offset が 1088 行の位置)。memory plane の offset と pitch はそのまま Wayland に渡し、producer の書き込みを同期してから commit。D3 を全部通ったとみなすのは、奇数の crop、6 つの位置の均一でない模様、90° の回転と倍率を見てから | 採る(D3 の確かめの部分は D3 の L3 と開いた項と重複) | README 16: GBM(iris)は NV12/P010 を作れない。J-2493 の推奨の通り。6.1 の e2e の行を「ANV の書き出し」に改め、VA-API は `ext_mpv_vaapi_dmabuf` の側に | なし |

## 4. (a)–(g) の決め

どれも A770(DG2)、Mesa 26.2.4(ANV)、iHD 26.3.5、libva 2.24.1、mpv 0.41.0 の Y0 の測った値(`docs/research/evidence/m5b-y0/`、生の記録 `target/m5b/y0/`)を先にした。推論のまま残るものは 5 章にまとめた。

1. **(a) YUV の道は NV12 も P010 も shader の道**(12 の 2 の (c) の結果。J-2530)。
   - 道: 多面の形式の DRM modifier の画像を `MUTABLE_FORMAT | EXTENDED_USAGE` と `VkImageFormatListCreateInfo`(多面、plane 0 の view、plane 1 の view)で作り(問い合わせと本番で flags、usage、一覧を同じに)、`PLANE_0` の view を binding 0、`PLANE_1` の view を M4 の binding 1 に置く。行列と範囲は push の表の番号(下の (b) の 1–12)、chroma の位置は push の chroma のアフィン(m5b-tables 4.5.6.1 の `B+80`)。共有のレイアウト(ADR-014)は変えない。immutable sampler、`VkSamplerYcbcrConversion`、conversion ごとの layout とパイプライン(ADR-029 決定 37 の `YcbcrSampling` の単位)は作らない。
   - 理由(測った値): shader の道は NV12 と P010 の LINEAR、X_TILED、4_TILED の全部で、T9 の 48 行、6 つの chroma の位置の段差と 1 px の線、16 × 10 のバッファの 15 × 9 の crop が参照と ±1 コード以内(P010 は (b) の形で 0)。iHD の書き出し(1920 × 1080、4_TILED)の import と描画も 0。段差と線の絵は位置の誤りを 8 ビットで 11、10 ビットで 46 コードの差にする(±2 の許容差より十分に大きい)。sampler の道は P010 で作れない(どの modifier も MIDPOINT と COSITED の機能を持たず、conversion の chroma の offset に許される値がない)。NV12 でも type_4、type_5 は MIDPOINT に寄せると 21 コードで、6 つの位置を正確にするには `RGB_IDENTITY` と 2 回の sample で作り直し、範囲と行列を shader に置くことになる(J-2360 の条件)。つまり sampler の道は P010 に使えず、NV12 でも shader の道の式を持つので、2 つの道を持つ利点がない。
   - 結果: ADR-014 の追記に「sampler の道の layout の例外」は要らない。m5b-plan 9 章の予備の枝「sampler の道に替わる(+0.5 週)」は消える。ADR-029 決定 37 の `YcbcrSampling` と `gpu.ycbcr_conversions`、m5b-plan 4.10 の `YcbcrSampling` の行と失敗の段は作らない(D3 の見積りから −0.1–0.25 週)。
   - 試していない(5 章): 90° の回転と拡大縮小(D3 の L3)、偶数のバッファの中央と隅でない奇数の crop の位置。Y0 の結果は D3 の合格に数えない((g))。
2. **(b) P010 は R16 / R16G16 の view と `65535/65472` の補正**(J-2531)。
   - 形: plane 0 の view は `R16_UNORM`、plane 1 は `R16G16_UNORM`(多面の画像の形式の一覧に入れる)。shader は plane の標本(`64v/65535`)に `65535/65472` を掛けて 10 ビットの信号 `v/1023` に戻し、その後に H.273 の 10 ビットの範囲の変換(limited の 64、876、512、896)と行列を当てる。補正と範囲の変換の間で clamp しない(limited の外の super-white と sub-black は K6 の参照と同じく R'G'B' の clamp まで保つ)。K6 の参照は 10 ビットの信号の値のまま(`P010View::R16::signal`)。
   - 理由(測った値): ANV は `R10X6` の view を `R16` と同じ `64v/65535` で sample する(格納コード 940 で 0.917982757。`v/1023` は 0.918866080)。Vulkan の `R10X6_UNORM_PACK16` の定め(上位 10 ビットの UNORM)と違う。R10X6 の view のままでは T9 の 1 行(bt601 limited のシアン)が 3 コードで ±2 を越える。R16 の view と補正は 6 つの位置、crop、T9、iHD の書き出しの全部で 0(`v/1023` に 2e-8 以内)。R16 の UNORM の読みは Vulkan が定める形なので、R10X6 の読みの違いに依らず、ほかの装置でも同じ式が成り立つ(推論。ほかの装置は試していない。起動の確かめが装置ごとに見る。ADR-029 決定 30)。
   - **決めの中で見つけた不足**(J-2532。この CP の赤): CP-M5b-0 で凍った push の decode の塊(m5b-tables 4.5.6.1)の `B+48.z` は「YUV の表の番号(0 は RGB。1–6 は (bt601, bt709, bt2020) × (limited, full))」で、code の深さを持たない。shader は UNORM の view を sample するので、NV12(8 ビット)と P010(10 ビット)の区別は番号に入れるほかない。深さを持たない表の 1 行は 1 つの深さの定数しか持てず、P010 を 8 ビットの定数で解くと T9 の 48 色で最大 6.44 コード(limited)、2.8 コード(full)ずれる(`cp1_values.py check --table6` が exit 1。`target/m5b/cp1/red/YUV-table-depth/`)。決め: `z` の値の範囲を 1–12 に広げ、1–6 を 8 ビット、7–12 を 10 ビット(同じ係数と範囲の順)とし、10 ビットの行は R16 の補正を定数に畳む(`(raw − o/c)·(k·c)`、`c = 65535/65472`。間に clamp なし)。offset、型、大きさ、固定の変種は変えない(凍った ABI のバイトの並びは同じ)。12 行の表は H.273 と 1e-6 コード以内で合う(`cp1_values.py check` が exit 0)。D1 のバイトの見本の L0 と D3 の表の L0 が K6 の `YcbcrModel::decode(CodeDepth)` と行ごとに照らす。
   - 古くなったもの: m5b-plan 4.7 の「P010 の値」、ADR-029 決定 29 の「R10X6 の view なら v/1023」、m5b-tables 4.7.1 の R10X6 の列、K6 の `P010View::R10x6` の doc(「the sample is the 10-bit signal」は Vulkan の定めで、ANV 26.2.4 はそう読まない。コードはこの CP で変えない。波 2 の作業者 1 が D3 の形式の表と一緒に doc を直す。J-2543)。
3. **(c) DISJOINT は要らず、D5 は後に回す**(12 の 20 の (a) の結果。J-2533)。
   - 理由(測った値): iHD の書き出しは composed も separate も BO 1 つ(全部の plane が object 0、`fstat` の `(st_dev, st_ino)` も 1 つ)、mpv 0.41 が送った dmabuf も plane ごとに別の fd だが同じ BO。ANV はどの YUV の modifier にも `DISJOINT` の機能を出さない。2.3 の Y0 の止める点(VA-API が DISJOINT か MC_CCS だけ)に当たらない。
   - D3 の入口の検査に足す負の試験: (1) 色の plane が別の BO を指す NV12 と P010 は、Vulkan を呼ぶ前に今の `ImportError::PlaneLayout`(全部の plane が 1 つの BO でない)で断る(型つきの誤り。新しい名は足さない)、(2) mpv の形(plane ごとに別の fd、同じ BO、offset 0 と 2088960)は 1 つの BO として受ける(今の `BoId` の照らし。4.7 の「同じ BO の fd の重なり」と重複)。
   - 確かめた数(`cp1_values.py check`): iHD と mpv の 3 つの layout(H.264 の NV12 1920 × 1080 で VA の寸法 1088、HEVC と AV1 の P010)は m5b-tables 4.7.3 の import の検査(Tile 4 の 32 行に切り上げた色の plane ごとの範囲、128 B の倍数で幅を収める最小の stride、重なりなし、BO の中)を全部通り、3 つとも plane 1 の offset が plane 0 の範囲の終わりに**ちょうど**重なる(境界ちょうどの BO の負の試験の実例)。
   - 推論のまま: ほかの作り手(gstreamer、Chromium の VA-API、ffmpeg の hwmap)の BO の数は見ていない。今の道では型つきの誤りで断るだけ(落ちない)。12 の 16 の更新の保留(intel-media-driver を S10-R まで上げない)が iHD の版を固める。
4. **(d) W4 の広告は NV12 と P010 × {LINEAR、X_TILED、4_TILED} の候補から、能力の確かめが通った組だけ**(J-2534)。
   - 形: 候補は ANV が YUV に出す modifier の全部(Y_TILED、RC_CCS、MC_CCS、RC_CCS_CC は ANV が YUV に出さない)。起動の確かめ(ADR-029 決定 30。`(fourcc, modifier, 道)` ごとの import、描画、参照との比べ。LINEAR の成功で 4_TILED を通さない)が `Supported` の組だけを主の tranche に出し、M5a の surface ごとの scanout の tranche には YUV を入れない(直接スキャンアウトしない。3 の 22)。MC_CCS をいつも外す方針(`KC/vk_smithay/formats.rs`)は変えない(ANV が YUV に出さないので実際には効かない)。
   - 4_TILED は要る(測った値): iHD は VA の surface の作りに渡した modifier の一覧を見ない(どの一覧でも 4_TILED)、mpv が送るのも 4_TILED。kokeWM の X_TILED は「sample だけ」の段で広告できる。
   - 推論のまま: 4_TILED を広告しないときに VA-API の動画が dmabuf で届かないこと(試していない)。広告するので決めには効かない。4_TILED の確かめが落ちる装置では YUV の動画は mpv の別の道に落ちる(推論)。`ext_mpv_vaapi_dmabuf` と s10-yuv が選ばれた modifier を記録する。
5. **(e) `extended_target_volume` は M5b で作り、確かめが通るまで広告しない**(12 の 8 の推奨 (a) の中身。J-2535)。
   - 理由(測った値): Mesa 26.2.4 の WSI の `EXTENDED_SRGB_LINEAR` は、srgb の primaries、ext_linear、feature `extended_target_volume`(6)の 3 つが揃うときだけ出る(1 つずつ抜く回で、feature 6 を抜いた回だけ消えた。`windows_scrgb` を抜いても消えない)。12 の 8 の (a) の理由「Proton / DXVK の scRGB と Mesa の `EXTENDED_SRGB_LINEAR` の道が開く」は、FP16 を入れても今の 4.4 の表では満たされない。
   - XML の条件: feature 6 は「target の色の量が primary の色の量の外に出るのを受ける」で、`set_mastering_display_primaries`(5)と一緒にしか広告できない(CM:156-163)。`reference_lum > max_lum` の記述で基準の白に届くのもこの feature を要る(CM:1249-1251)。kokeWM の道は既にその形: target が primary を越えても受け(J-2276)、mastering の primaries は decode に使わず、ext_linear と scRGB は有限の値を保ち(決定 6)、gamma22 は符号つきで延び、色域の写像は全域で窓の適応の段にある(決定 11)。範囲の外の三刺激値を運べるのは FP16(と UNORM の premultiplied の rgb > a)だけ。
   - 形: koke-color の型でなく、app の層の `ColorSupport`(`KC/protocols/color_management/advertisement.rs`)に `extended_target_volume: bool` を `windows_scrgb` と並べて足す(別の欄。Codex の勧め)。広告の表は feature 6 を `support.extended_target_volume` で `Always` / `Never` にする。app の層は (1) FP16 の形式が起動の確かめを通った(windows_scrgb と同じ条件)、かつ (2) 範囲の外の値の道の試験(K4 の L0: 負と 1 越えと primary の外の色が `SurfaceDecode::apply` で保たれる。D4 の L3: FP16 の負と 1 越えのパッチがブレンド空間に届く。W1 の L3: 層(FP16)と適応の段を通る)が入ったコミットから真にする。それまでは偽(波 2 の Q2 の作業者が欄を偽で足す)。L0: feature 6 が feature 5 なしに出ない(XML の文の照らし)。真にしたら表 2.4 の 4 の DEBUG(target が primary を越える記述)は出さない。
   - 確かめ: E1 の `ext_wsi_scrgb_pattern`(Mesa が `EXTENDED_SRGB_LINEAR` の swapchain を作り、負と 1 越えの模様が読み戻しで参照と合う)と s10-wsi。推論のまま: Mesa がその色空間で作る記述の形(windows_scrgb か parametric か、mastering を送るか)は E1 で見る。
   - 見積り: +0.2 週(K4、D4、W1 の試験、`ColorSupport` の欄と L0)。12 の 8 の (b)(FP16 を入れない)を後で選べば、この欄も偽のまま。
6. **(f) 4.4 の表はそのまま。feature 6 の行だけ (e) に**(J-2536)。
   - 理由(測った値): Mesa は v3 の global にも版 1 で bind し(問い合わせのたびに bind と destroy だけ)、色空間は広告の primaries と tf の組で決まる。v1 の列(tf の srgb を含む)で `BT709_{NONLINEAR,LINEAR}`、`DISPLAY_P3_{LINEAR,NONLINEAR}`、`BT2020_LINEAR`、`HDR10_ST2084` が出て、HDR10 の道に足りない広告はない。v2 と v3 の object に deprecated の srgb を送る理由はない(仕様に反する。12 の 13)。
   - H4-4 の読み: Y0c の v2/v3 の `base` の行(`DISPLAY_P3_NONLINEAR` が消えた)は、仮の manager がグローバルの版の列を v1 の object に送った結果で、本物の Q1(`manager.version()` で列を選ぶ)の下では Mesa は v1 の列を受ける。v1 の `base` の行と「Mesa は v1 で bind する」は有効。証拠の文書に注を足した(J-2542)。「全部から 1 つ抜く」の回の `all-without-feature-5` は feature 6 を feature 5 なしに出した(XML の前提の外)が、何も消えていないので結論はそれに依らない。
   - 確かめ: `nested_color_manager_versions`(CP-M5b-1 の直し。J-2520): 本物の起動の道で v3 の global に v1、v2、v3 で bind し、m5b-tables 1.2 から独立に書いた期待の列と比べる。E1 が本物の Q1 の下の Mesa の色空間を見る。
   - 波 2 へ(Y0c の 2 の 3): Mesa は形式と色空間を組にしないので、8 ビットの形式でも `HDR10_ST2084` を出す。kokeWM は 8 ビットの PQ の surface を受けうる。K4 の L0 に UNORM8 の st2084_pq(恒等でない、PQ の decode)の行を、Q3 に形式で記述を断らないことを足す(J-2544)。
7. **(g) `nested_yuv_nv12` の主は ANV の書き出し、外の作り手の確かめは VA-API と「1088 行の割り当て」の L3**(J-2537)。
   - 理由(測った値): GBM(iris)は NV12 も P010 も作れない(`gbm_device_is_format_supported` が偽、`gbm_bo_create*` は全部の flags と modifier で EINVAL)。6.1 の「GBM で作った NV12」は作れない。
   - 主の e2e(`nested_yuv_nv12`、煙): 試験のクライアントが render node の ANV で DRM modifier の NV12 の画像(LINEAR と 4_TILED)を作って DMA_BUF で書き出し、既知の画素(6 つの位置を見分ける段差と線の模様)を Vulkan の copy で書き、**その copy の完了を待ってから** `create_immed` と commit をする(producer の書き込みの同期。クライアントの側は書き出した BO の暗黙の fence に頼らず、完了を待ってから送る。kokeWM の側の import は ADR-015 のまま)。`zwp_linux_buffer_params_v1.add` には `vkGetImageSubresourceLayout(MEMORY_PLANE_i)` の offset と pitch をそのまま渡す。kokeWM の読み戻しを K6 の参照と比べる。道具は D3 の残り(波 3)が試験のためだけに書く(koke-gpu の公開の API を広げない。J-2492 と同じ考え)。e2e は W4 の広告の後(波 4 か 5)。
   - 外の作り手: (1) `ext_mpv_vaapi_dmabuf`(`#[ignore]`、`--tier full`)が iHD の本物の layout(pitch 1920 / 3968 / 2688、1080 行の画像で plane 1 の offset が 1088 行の位置)、BO の数、modifier、color-representation の組を記録し、描いた絵を CPU の参照と ±2 で比べる。(2) D3 の L3 に ANV だけで作れる同じ形の試験を足す: 1920 × 1088 の NV12(4_TILED)を書き出し、1920 × 1080 として同じ offset と pitch で import して描く(iHD の形の写し。libva を試験の依存にしない。ANV がその layout を受けることは Y0a の 5 の iHD の import で確かめた)。
   - D3 の合格: Y0 の結果を D3 の合格に数えない。D3 の L3 で、偶数のバッファの奇数の crop(隅と中央)、6 つの位置の均一でない模様(段差と線)、90° の回転と拡大縮小を見てから全部通ったとみなす。付記: 縦方向と Type2–5 の chroma の線の sample の試験(H2 の付記)も D3 の比べに足す。

## 5. 推論のまま残るものと、確かめる所

| 何 | なぜ推論か | 確かめる試験 / S10 の行 |
|---|---|---|
| 4_TILED を広告しないと VA-API の動画が dmabuf で届かない | 試していない(iHD が一覧を見ないことは測った) | 決めに効かない(広告する)。`ext_mpv_vaapi_dmabuf`、s10-yuv が選ばれた modifier を記録 |
| mpv が送る color-representation の組(bt709 / limited / type_0、bt2020 / limited / type_2、bt2020 / limited / 位置なし) | kokeWM はまだ CR を広告しない。フレームの色の記述からの写し | Q5 の L0 の表にこの 3 つの行を置く(J-2545)。Q5 の後の `ext_mpv_vaapi_dmabuf` の wire、s10-yuv |
| chroma の座標の 90° の回転と拡大縮小、偶数のバッファの任意の奇数の crop | Y0a で試していない | D3 の L3(2.1 の 8) |
| ほかの作り手が DISJOINT を出さない | iHD と mpv だけを見た | D3 の負の試験(断るだけ)。s10-chromium(best effort)。12 の 16 の保留 |
| iHD が MC_CCS を出さない | この版(26.3.5)の事実 | 12 の 16 の保留。s10-yuv の modifier の記録 |
| Mesa の色空間と広告の対応(1 つずつ抜いた回から読んだ) | 2 つを同時に抜く回はしていない | E1(`ext_wsi_hdr10_pattern`、`ext_wsi_scrgb_pattern`)、s10-wsi |
| Mesa が `EXTENDED_SRGB_LINEAR` と `HDR10_ST2084` の swapchain で送る要求(記述の形、`VK_EXT_hdr_metadata` の写し、`ready` の待ち) | Y0c は問い合わせだけ(swapchain を作らない) | E1、s10-wsi、s10-game |
| 8 ビットの PQ の swapchain をアプリが作る | Mesa は全部の形式に全部の色空間を組むが、作った例は見ていない | K4 の L0 と Q3 の行(J-2544)、E1 |
| R16 の view と補正がほかの装置でも 0 | A770 だけで測った(R16 の読みは Vulkan の定め) | 起動の確かめ(装置ごとの参照との比べ。ADR-029 決定 30)、復旧の能力の照らし(決定 38) |
| 受け入れの VA-API の書き出しは偶数の寸法 | libx264 は奇数の 4:2:0 を符号化しない。VA の surface は切り上がる | D3 の `SubsampledExtent` の試験、s10-yuv |

## 6. 波 2 と直しへの渡し

### 6.1 CP-M5b-1 の直し(`target/m5b/cp1-fix/`。確かな major と J-2520)

1. **H4-3**(major。必ず直す): 試験を先に 3 つ(失敗の後の別の出力、途中の行の欠け、6.17.9 の文言 `Limiting display bpp to`)。`next` を connector の行で作り直し、config failure の行で捨て、2 つの文言を受ける。fixture の「6.17.9」の行を源の文言に直すか、注を「S3 の記録の文言」に直す。connector と結べない計算は connector を `None` にする(s10-144 の測り終わりに数えない)。
2. 同じファイルの minor(同じ作業者が持つ。S10-1c の drm.debug の戻しの記録を守る): **H4-1**(release が `cp` の失敗を返す。report の「ガードが要った」の期待は S の s10-144。J-2488)、**H4-2**(hold の失敗の道で run dir に log を残し、戻しが確かめられなければ警告と summary。saved が分からないときは `echo 0` を勧めない)、**H4-5**(runs dir の `mkdir -p` と `%q`)。
3. **H1-1**(minor。試験だけ。S9-2 の再生の道を守る): TTY と headless の GPU の試験で `t_gpu_done` の行の不変条件。写しで配線を切って赤。
4. J-2520 の 2 つ: **`nested_color_manager_versions`**(H3-1)と CP-M5b-0 の **S-1**(上げの守りの L2 を 6 つの順に)。

- 注(2026-10-16、CP-M5b-1 の直しの統合。コミット「CP-M5b-1 fixes」。judgment-log 44 章): **1 の H4-3 は閉じた**(作業者 H4、30feb93 の上。試験を先に)。`tty_report::drm_debug` の `link_computations` は connector の行(6.17.9 の `Limiting display bpp to` と S3 の kernel の `Limiting target display pipe bpp to` の両方)で `next` を作り直し、`] config failure: ` の行で捨て、まだ選ばれていない上限の後の `DP link limits` は `[ENCODER:…][CRTC:…]` が前の上限と違うときだけ pixel clock 以外を空にする(仕分けの「いつも空に」は DSC と 4:2:0 の試し直しの計算の connector を `?` にするので狭めた。J-2549、見直し手の J-2553)。connector と CRTC の照合はしない。fixture `UHD_144_HDR`、`UHD_144_DSC` は 6.17.9 の文言に。試験 5 本を足し、持ち越しの試験は 2 つの文言で回す(赤は `target/m5b/cp1-fix/red/H4-3/`: 前の解析器で 7 本、仕分けのままの規則で DSC の試し直しの 1 本が落ちる)。分かっている限り: 6.17.9 は connector の行を `pipe_bpp` を下げるときだけ出すので、max bpc が平台の最大以上なら connector は `?`(設計どおり。ユーザーの kernel は 7.x で S3 の文言)。**2 の H4-1、H4-2、H4-5 と 3 の H1-1 はこの回に作業者がなく、開いたまま**(H4-1、H4-2、H4-5 は S10-1c の前、H1-1 は S9-2 の再生の前。J-2554)。**4 の 2 つ**は波 2 の作業者 Q23(`nested_color_manager_versions`)と Q5P(S-1)が作り、次のコミット「M5b wave 2」で入る。
- 注(2026-10-16、M5b の波 3 の作業者 MIN。56163de の上。試験を先に。judgment-log 47.4 の J-2728–J-2742): **2 の H4-1、H4-2、H4-5 と 3 の H1-1 を閉じた**。H4-1: `drm_debug_release` は `cp --` の失敗で WARNING を出して 1 を返す(report の期待は S のまま。J-2488)。H4-2: `drm_debug_hold VALUE DIR` は失敗の道で log を run dir に写し、戻ったと言えなければ WARNING。summary は元の値が分からないとき `echo 0` を勧めず `sudo cat` で読むよう促す。H4-5: 出す 1 行は `mkdir -p -- … && sudo -b …`(道は `%q`)。試験 4 本と pre-check の試験の期待(赤は `target/m5b/wave3/red/H4-*/`)。H1-1: TTY と headless の GPU の試験 `a_flip_tells_the_completion_seen_to_the_estimate_and_the_stats_line` が、`gpu_done=1` の提出の行の `t_gpu_done`(`t_commit` 以上)と、試験だけの記録 `RenderStarts::completions_told` の同じ commit の `seen_done` が同じことを見る。写しで 4 つの配線を 2 回に分けて `None` にし、毎回両方が落ちた(`red/H1-1/`)。ほかに CP-M5b-2 の項の `Runtime::keeps_formats` の単体の試験(`RendererFormats::same_as`。J-2733)。6.3 の H2-1、H2-2、H2-3 は波 2 で入っていた(J-2728)。
- 注(2026-10-16、M5b の波 2 の統合。コミット「M5b wave 2」。judgment-log 45 章): **4 の 2 つは入った**(J-2520 を閉じた)。`nested_color_manager_versions`(`crates/kokewm/tests/e2e/nested_color.rs`、`E2E_SMOKE`。v1–v3 で bind し、m5b-tables 1.2 の数から独立に書いた期待の列と比べる。赤は global の登録を外した写しで見た。J-2632、J-2633)と S-1(`app/toplevel_list/tests.rs` の守りの L2 を、3 つの toplevel から 2 つを外す 6 つの順に。今のコードで通り赤はない。J-2651)。S-1 は 1 つだけ(CP-M5b-1 の直しの patch は同じファイルに触らない。J-2656)。6.2 の波 2 の改めも入った: 作業者 1 の形式の表と `P010View::R10x6` の doc(J-2572)、作業者 2 の範囲の外と 8 ビットの PQ の行と H2-1、H2-2(J-2600)、作業者 3 の `extended_target_volume`(偽)と H2-3、作業者 4 の mpv の 3 つの組。

### 6.2 波 2 の項目の改め(J-2539)

| 作業者 | 項目 | この CP で変わること |
|---|---|---|
| 1 | D0 → D3 の形式の表と plane の模型 | 形式の表は NV12(R8 / R8G8 の view)と P010(R16 / R16G16 の view と補正)、modifier の候補は LINEAR、X_TILED、4_TILED。道は shader だけ(`YcbcrSampling` を作らない)。能力の表の鍵は `(fourcc, modifier, 道)` と P010 の view の形。import の検査の負の試験に、別の BO の YUV(`PlaneLayout`)、mpv の形(別の fd、同じ BO)の成功、iHD の 3 つの layout の境界ちょうどの成功と 1 バイト足りない BO の失敗。K6 の `P010View::R10x6` の doc を ANV の読みに直す(J-2543)。push の YUV の表の番号 1–12(J-2532)は D1(波 3)が凍った表の見本に入れ、D3 の表がその番号を出す |
| 2 | K4 → K5 | K4 の L0 に範囲の外の値(ext_linear、scRGB、FP16 の gamma22 の負と 1 越え、primary の色域の外の色)が `SurfaceDecode::apply` で保たれる行((e))と、UNORM8 の st2084_pq の行(J-2544)。K5 の色域の写像は全域なのでそのまま。H2-1、H2-2(`KCO/transfer.rs` とその試験。試験を先に) |
| 3 | Q2 → Q3 | `ColorSupport::extended_target_volume`(偽)と L0(feature 6 は feature 5 なしに出ない)。H2-3(`KCO/description.rs` の鍵の範囲の検べと `KeyValueOutOfRange`、Q2 の誤りの表に `invalid_luminance` の 1 行)。Q3 は形式で記述を断らない(8 ビットの PQ) |
| 4 | Q5 の純粋な部分 | L0 の組の表に mpv が送ると推論した 3 つの組(J-2545)。位置なしの P010 は既定の type_0(4.8) |
| 5 | H1a → Q4 | 変わらない |

### 6.3 後に回す minor と所見

| 項 | 持ち主 | 時 |
|---|---|---|
| H2-1、H2-2 | 波 2 の作業者 2(K45) | 波 2 |
| H2-3 | 波 2 の作業者 3(Q23) | 波 2 |
| H2 の付記(縦と Type2–5 の chroma の線の sample) | D3 の残り | 波 3 |
| H4-1 の report の期待(s10-144 の Expectations の drm_debug) | S(J-2488) | 波 5 |
| H1 の所見 1(観測の遅れと 144 Hz の即時) | S9-2 の再生の後の較正 | S9-2 の後 |
| H1 の所見 2(A/B の note gpu と推定の違い) | 較正の記録を書くとき | S9-2 の後 |
| K6 の `P010View::R10x6` の doc | 波 2 の作業者 1(D03) | 波 2 |

## 7. 見積り直し(m5b-plan 9 章の日付つきの注。J-2540、J-2541)

### 7.1 集中作業(週。1 週 = 40 人時の換算。推論)

数は `cp1_values.py check` の `estimate` が足した(手で足さない)。

| 段階 | 9 章の表 | CP-M5b-0 の注 | CP-M5b-1 の改め | 状態と残り |
|---|---|---|---|---|
| M5b-0(A0–A4) | 1.05–1.7 | — | — | 済み |
| Y(Y0a–Y0c) | 1–1.75 | — | — | 済み |
| K | 4–5.75 | K2 +0.05–0.1(済) | K4 の範囲の外の行 +0.05、8 ビットの PQ +0–0.05、H2-1/2 +0.05 | K1–K3、K6 は済み(2–3)。残り K4、K5 で 2.1–2.9 |
| D | 3.75–6 | D1 +0.15–0.25、D3 +0.05–0.1、D2 −0.1 | D3 の shader の道だけ −0.1–0.25、1088 行の L3 +0.05、ANV の書き出しの試験のクライアント +0.1–0.25、D4 の範囲の外 +0.05 | 残り 3.95–6.35 |
| Q | 3.75–5.25 | Q2 +0.1 | `ColorSupport` +0.05、H2-3 +0.05 | Q1 は済み。残り Q2–Q5 で 3.45–4.7 |
| W | 2.85–5 | W1 +0.25–0.4 | W1 の層の範囲の外 +0.05 | W6 は済み。残り 2.9–4.95 |
| H | 0.85–1.5 | H1a +0.05 | H4-1/2/3/5 +0.15–0.25、H1-1 +0.05 | H2 は済み。残り 0.85–1.35 |
| CP-M5b-1 の直し | — | — | J-2520 の煙と S-1 +0.1–0.15 | 残り 0.1–0.15 |
| E | 1.25–2 | — | — | 残り 1.25–2 |
| S と R | 1.75–2.75 | — | — | 残り 1.75–2.75 |
| 計 | 20.25–31.7 + 予備 1.5–3 | +0.5–0.9 | — | **21.4–33.35 + 予備 1–2.5**(済み 5.05–8.2、残り 16.35–25.15) |

- 予備: 「sampler の道に替わる(+0.5)」の枝は (a) で消えた。残る枝は Proton の不正なメタデータ、S10-R の 2 回目、Mesa の WSI の要求(E1)。1–2.5 週。
- 計の外: D5 は (c) で M5b の外(11 章のまま。+1–1.5 週は要るときの値として残す)。H1b + H1c は変わらない。A0 をしないときの行は済んだので消えた。FP16 を入れないとき(12 の 8 の (b))は −0.3–0.55 週((e) の D4 と K4 の分を含む)。
- 残りの最長の依存の道: K4(1–1.25)→ K5(1–1.5)→ D1(1.4–2)→ W1(1.3–1.95)→ E(1.25–2)→ S(1–1.5)→ R(0.75–1.25)= 7.7–11.45 週。YUV の道(D3 → YUV の要素 → E2)は D5 がないので最長の道に入らない。

### 7.2 時間の較正(M4 と M5a と M5b の今までの実の時間。推論)

| マイルストーン | 壁時計(コミットの時刻) | 済んだ集中作業 | 1 週あたり |
|---|---|---|---|
| M4 | 40.7 時間(10-10 08:25 → 10-11 07:06 と 10-14 14:03 → 10-15 08:01。間の約 86 時間は作業の記録がなく止まりとして除いた) | 26.95–35.35 週(S8 の回のほか全部) | 1.15–1.51 時間 |
| M5a | 37.6 時間(10-14 20:42 の A0 → 10-16 10:21 の締め。M4 の波 5 と重なる) | 16.1–22.6 週(S9 と R のほか) | 1.67–2.34 時間 |
| M5b(ここまで) | 11.4 時間(10-16 05:38 の波 0 → 17:05 の波 1。M5a の締めと J-2201 と重なる) | 5.05–8.2 週 | 1.40–2.27 時間 |

- 前の仮説(m4-plan 9 章からの「集中作業 1 週あたり 4–5 時間」と、最長の道の 1 週を暦 0.6–0.8 日)は、作業者 5 人の並びと CP の周期を入れた実の壁時計の 2–4 倍だった。波と CP の 1 周期は M4 で 3.5–7 時間、M5a で 4.7–5.8 時間、M5b の波 1 で 4.4 時間。
- 残りのエージェントの作業(壁時計。S9、S10、ユーザーの待ち、利用の上限による止まりを除く): 16.35–25.15 週 × 1.15–2.34 時間 = **約 19–59 時間**。波と CP の周期での照らし: 波 2–5 の 4 回 × 4–7 時間 + CP-M5b-1 とその直し 3–6 時間 + CP-M5b-5 と全部の e2e 3–5 時間 + R と CP-M5b-R 4–8 時間 + 受け入れ 1–2 時間 = 27–49 時間。GPU の試験の直列(CP ごとに 2–4 時間、全部の e2e で 6–10 時間)はどちらにも入っている(実の周期が含む)。
- **暦**(確約しない): エージェントの分は約 1–2.5 日の連続の作業。止まり(M4 の 86 時間のような)は数えない。ユーザーの分は S9(S9a、S9-1–S9-4、S9-R。S10 は S9 の後)と S10(1a 60 分、1b 60 分、1c 30 分、2 60 分、3 15 分を 1.5–3 日に分ける)と S10-R で、日はユーザーが決める。前の「約 9.5–18.9 日(S10 とユーザーの待ちを除いて 8–15.9 日)」は使わない。
- **知らせの線**(2.3 の「期限」を改めた): CP-M5b-1 の後のエージェントの作業(上の数え方)が 60 時間を越える見込みになったら、CP ごとに知らせる(上の端 59 時間)。
- 律速: ユーザーのセッション(S9 → S10)、最長の道(K4 → K5 → D1 → W1)、Codex の見直しの周期、GPU の直列。成立の確認の結果は律速から外れた(D5 なし、WSI の不足は (e) の 0.2 週)。

## 8. 門と記録

- 赤: `target/m5b/cp1/cp1_values.py check --table6`(凍った ABI の「1–6」の表で P010 を解く)が exit 1(48 色の全部が ±2 を越え、最大 6.44 コード。`target/m5b/cp1/red/YUV-table-depth/check-red.txt`)を先に見た。12 行の表で `check` が exit 0(最大 0 コード。iHD の 3 つの layout の検査と見積りの足し算も。`target/m5b/cp1/logs/check-green.txt`)。
- 確かめ: H4-3 は `crates/kokewm/tests/e2e/tty_report/drm_debug.rs` と `~/git/linux-6.17.9/drivers/gpu/drm/i915/display/intel_display.c:4318`、H4-4 は `docs/research/evidence/m5b-y0/wsi/driver.sh:16-20` と `y0c_cm.rs:74-93`、(e) は CM の XML の 156-163、1249-1251、1313-1324 行、(b) は K6 の `ycbcr.rs` の `CodeDepth` と `P010View` と m5b-tables 4.5.6.1。
- 門: `scripts/check-spdx.sh`、`scripts/check-forbidden.sh`、`git diff --cached --check`(`target/m5b/cp1/logs/`)。文書だけなので cargo、GPU、外のアプリはなし。Codex の 4 つの束はこの CP の前に回した(1 章)。
- patch: 作業木の `git add -A` の後の `git diff --cached --binary e241e31` を `target/m5b/cp1/CP1.patch` に。
- 改めた文書: m5b-plan(頭の記録「CP-M5b-1」と本文の注)、ADR-029(頭書きの注、決定 1、2、14、16、24、29、30、31、37、38、代替案、結果、参照)、ADR-005 の追記 M4 の 3 の注、`docs/adr/README.md` の行、m5b-tables(頭、1.2、2.4、4.5.6.1、4.7.1–4.7.4、4.7.6、4.7.7、5 章)、`docs/design/m5b-s10.md` の頭の注、Y0 の証拠(`docs/research/evidence/m5b-y0/README.md`、`wsi.md`、`wsi/table.txt`。H4-4 の注)、judgment-log 43 章と数の行と変更の記録。コードと `docs/architecture.md`(コードの今の形)は変えない。
- handoff.md は統合が改める(作業者は触らない)。
