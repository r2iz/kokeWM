<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# CP-M5b-2 の Codex の見直しと直し(記録)

- ステータス: 記録(2026-10-21、CP-M5b-2 の直しの統合の時点。コミット「CP-M5b-2 fixes and CP-M5b-1 minors」)。M5b の波 2 の Codex の見直しの仕分け、確かな major の直し、CP-M5b-1 の minor の直し(作業者 MIN)の記録。
- 範囲: ブランチ `m3` の 56163de(M5b の波 2)。Codex は 4 つの束を読むだけで見た(どれも `30feb93..56163de` と周りのコードと記録): **I1**(D0 と D3 の形式の表と起動の確かめ: koke-gpu の `check_client_formats`、`CapabilityTable`、書き出し、plane の view、vk_smithay の候補と扱い)、**I2**(`crates/koke-color` の K4 と K5: `SurfaceDecode`、`OutputAdapt`、`ToneCurve`、色域の写像、`goldens.py`)、**I3**(Q2–Q4: color-management の作り手と記述と台帳、surface と feedback、出力の object と 3 つの状態)、**I4**(H1a の HDR の切り替えの計画、Q5 の純粋な部分の color-representation、CP-M5b-1 の直しの H4-3)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5b-2/{I1,I2,I3,I4}.md`(と `.err`、`.exit`、`.pid`。I3 の 2026-10-16 の前の回は `I3.prev.md`)、直しの作業者の patch とログと赤 `target/m5b/cp2-fix/`(`I2.patch`、`I4.patch`、`I2-logs/`、`I4-logs/`、`I4-review/`、`red/I2-1/`、`red/I4-01/`)、CP-M5b-1 の minor の作業者 MIN の `target/m5b/wave3/`(`MIN.patch`、`MIN-logs/`、`MIN-review/`、`red/{H1-1,H4-1,H4-2,H4-5,keeps_formats}/`)、統合の門 `target/m5b/wave3/integ2/`。
- 判断: `docs/design/judgment-log.md` の 47 章(J-2707–J-2752)。47.1 が仕分けと決め、47.2–47.4 が直しの作業者と見直し手、47.5 が統合。
- 略: m5b-plan の略(`KC/`、`KCO/`、`KG/`、`KR/`、`CM`)と同じ。`I2-1` は束 I2 の 1 番目の指摘(I3 と I4 は `I3-01`、`I4-01` の形)。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 4 つの束。どれも終了コード 0(I1 は回し直しで完了。ほかは 1 回)。Codex は読むだけで(sandbox は read-only)、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。I3 の stderr の rmcp の HTTP 501 は MCP のセッションの DELETE への答えで、見直しに関わらない。
- **指摘**: 12 件(Codex の重さ: critical 0、major 9、minor 3。I3-03 は I3 の前の回の minor で、比べるために仕分けた)。束ごとに I1 4、I2 2、I3 3、I4 3。
- **仕分けの後**: critical 0、**major 3**、minor 9。判定は確か 8(I1-2、I1-3、I2-1、I2-2、I3-02、I4-01、I4-02、I4-03)、重複 4(I1-1、I1-4、I3-01、I3-03)。major から minor に下げたのは 6 件(I1-1〜I1-4、I4-02、I4-03)。
- **確かな major で新しいもの**(2 件。**どちらも閉じた**。5 章): **I2-1**(`OutputAdapt::for_window` が恒等の surface の宣言の headroom を窓の最大に数え、恒等と色を管理する surface の混ざった窓で SDR の白が 255 から 243 に下がる。J-2584 と食い違う)、**I4-01**(起動と抜き差しで HDR の色が断られると、HDR のために選んだ 60 Hz の SDR に残り、望みは HDR のまま)。
- **重複の major**(1 件。開いたまま): **I3-01**(`get_information` の `done` を要求の後に送るので、続けた `wl_display.sync` の callback が先に出る。J-2638 の開いた項と同じ)。直すには wayland-backend を `third_party/` に写して patch を当てる要があり、承認待ちの Smithay の patch 9–13 と一緒にユーザーに見せる(ADR-002 決定 4)。J-2638 の「実のクライアントで見えるのは送りの buffer が溢れたときだけ」は狭すぎた(callback の中で確かめるクライアントには溢れなくても見える)ので、記録を改めた(47.1 の J-2710、J-2638 の注)。
- **この CP で決めたもの**(4 章): I1-4 の J-2560(RGB8 は確かめない)を保ち、ADR-029 決定 30 の範囲を「新しく広告する RGB10 と YUV(と波 3 の FP16)の候補」と記録で直した。I2 の所見から、J-2597 の SDR 全体の色相 ≤ 14° は決めた素材と露出の回帰の閾値としてだけ扱い、画質の判断は J-2581 のまま S10 に回す。期限 250 ms(J-2559)は今の値を保ち、測るのは確かめの GPU の待ちだけで後始末は i915/xe の hangcheck が上限(I1-3)と記録で直した。値は E3 か S10 の時間の測りで見直す。
- **CP-M5b-1 の minor**(作業者 MIN。5.3): H1-1(`t_gpu_done` の配線の試験)、H4-1、H4-2、H4-5(`tty-run.sh` の drm.debug の hold と release と出す root のコマンド)と、CP-M5b-2 で見る `Runtime::keeps_formats` の単体の試験が入った。CP-M5b-1 の開いた項(J-2554)はこれで閉じた。
- **統合で直したもの**: `scripts/check-cs.sh` が 2026-10-19 の dotnet の更新から restore で NU1101 になっていた(リポジトリの根で `dotnet` が SDK 11 の rc を選び、10.0.12 の targeting pack を探す。入っているのは 10.0.13)。根に `policy/global.json` と同じ `global.json` を置き、門と scripts の `dotnet` が固定した SDK 10.0.11x を使うようにした(47.5 の J-2747)。
- **ユーザーに聞くこと**: I3-01 の wayland-backend の写しと patch(ADR-002 決定 4。承認待ちの Smithay の patch 9–13 と一緒に)。ほかの決めはユーザーの決めたことを変えない(goal の下の推奨の採用。出どころ A)。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| I1 | 30feb93..56163de の D0 と D3 の形式の表と起動の確かめ(`KG/device/capabilities.rs`、`KG/export.rs`、`KG/dmabuf.rs` の view、`KC/vk_smithay/formats.rs`、`KC/app/render_device.rs`) | gpt-6.1-sol、medium(回し直し) | 158,820 | 0 / 4 / 0 | 0 / 0 / 4 | 2 / 0 / 0 / 2 |
| I2 | 同じ範囲の `crates/koke-color`(K4、K5、`tests/goldens.py`) | gpt-6.1-sol、fast | 155,752 | 0 / 1 / 1 | 0 / 1 / 1 | 2 / 0 / 0 / 0 |
| I3 | 同じ範囲の Q2–Q4(`KC/protocols/color_management/`、`KC/app/color/`) | gpt-6.1-sol、medium | 154,808 | 0 / 1 / 1(と前の回の minor 1) | 0 / 1 / 2 | 1 / 0 / 0 / 2 |
| I4 | 同じ範囲の H1a(`KC/app/output_config.rs`、`KC/app/tty.rs`、`KC/app/tty/hdr.rs`)、Q5 の純粋な部分、H4-3 | gpt-6.1-sol、fast | 193,217 | 0 / 3 / 0 | 0 / 1 / 2 | 3 / 0 / 0 / 0 |

## 2. 仕分けの規則

- どの指摘も、Codex が引いた行を 56163de のコード(`git show 56163de:<path>`)と記録(ADR-029、m5b-plan、頭の記録、judgment-log 43–45 章、cp-m5b-0/1-review)で読んで確かめた。I3-01 は wayland-backend 0.3.17 の `common_poll.rs:279-285`(要求が返った後の child の data の設定の `unwrap()`)も読んだ。仕分けではビルドも試験も回していない。
- 重さは cp-m5a-4-review 2 章と同じ物差し: 製品が正しく試験や記録の覆いだけが弱いもの、失敗の道の中の失敗の道で次の操作で直るもの、まれで意図した操作が要り元に戻せるものは minor。誤った振る舞いが普通の構成で見えるもの(I4-01: mode 144 と `hdr = true` の保存は普通の構成。J-2658)、決めた不変条件を破るもの(I2-1: J-2584)は major。
- 重複は cp-m5b-0/1-review、m5b-plan の頭の記録の開いた項(波 3、CP-M5b-2 で見るもの)、judgment-log 45 章と照らした。重複でも、この CP で決める項目(I1-4)は決めを書いた。
- 直しはどれも試験を先に書く。ユーザーが自分で決めたことを変える直しはない(J-2584、J-2657、J-2659、J-2660 はエージェントの判断で、直しはそれに合わせる向き)。

## 3. 仕分けの表

### 3.1 I1(D0 と D3 の形式の表と起動の確かめ)

| ID | Codex | 判定 | 重さ | 要点 | 直し |
|---|---|---|---|---|---|
| I1-1 | major | 重複(J-2557 の見直しの条件「波 3 で RGB も描画で比べるか決める」、m5b-plan の頭の記録の開いた項「起動の確かめの値の比べは波 3」) | minor(下げた) | RGB10 の確かめは copy で読み戻すだけで sample を通らない。copy でも Sampled の import の layout、tiling、圧縮は通り、X の形式の α は装置に依らない swizzle で、L3 が sample を見ている | 今はコードを直さない。波 3 の D3 の描画が入ったら RGB10 も sample → FP16 → 読み戻しで比べる(先に赤: copy は合うが sample が違うと `InvalidResult`、X の α が 1 でないと `InvalidResult`)。J-2557 の見直しの条件に I1-1 を足す(6 章) |
| I1-2 | major | 確か | minor(下げた) | plane の view(`dmabuf.rs:441`)と RGB の view(`:454`)が `shared.error` を使い、書き出しの問い合わせ(`export.rs:183`)が `result.is_ok()` で理由を捨てる。そのため OOM が `Unsupported` になり、起動の失敗をすり抜ける。結果は「広告しない」か `FormatsChanged` で、穏やかに終わる | 試験を先に: 書き出しの問い合わせを `Result<bool, ExportError>` にし、L1 で OOM の 2 つの code は `Gpu(OutOfMemory)`、`FORMAT_NOT_SUPPORTED` は `Ok(false)` を赤に。view の 2 か所は `allocation_error` にし、`of_import` で `OutOfMemory` になる試験を足す。`dmabuf.rs:781` の `import_extent` は前からある行で束の外(6 章) |
| I1-3 | major | 確か | minor(下げた) | `Timeout` で open が `?` で抜けると `GpuDevice` が drop され、`DeviceShared::drop` の `device_wait_idle` が期限なしで待つ。i915/xe の hangcheck が `DEVICE_LOST` で終わらせるので、ふつうは数秒の遅れで、起動の失敗という結果は同じ。試験は重い仕事を待ってから drop するので、この道を通らない | 記録を直した(統合。J-2559 の注と m5b-plan の頭の記録): 期限が測るのは確かめの待ちだけで後始末は hangcheck が上限。S10 か E3 の時間の測りで見直す。コードで直すときは、偽の装置で idle 待ちを呼ばないことを赤にしてから、装置を保ったまま致命の終了に進む明示の操作を足す。`mem::forget` の案は採らない |
| I1-4 | major | 重複(頭の記録の開いた項と ADR-029 の注の「CP-M5b-2 で見る: J-2560 と決定 30」) | minor(下げた) | RGB8 は確かめずに無条件に広告される。J-2560 で決めた例外で、この CP で決める項目 | 決め(4 章): J-2560 を保ち、ADR-029 決定 30 に範囲を書いて頭の記録の項を閉じた(統合)。L1 で「確かめが全部 false でも RGB8 は残り、RGB10 は消える」を固める試験は後(6 章) |

確かな critical / major はない。ユーザーの決めを変える直しはない。

### 3.2 I2(K4 と K5)

| ID | Codex の重さ | 判定の重さ | 判定 | 何が問題か | 場所 | 直し(試験から書く) |
|---|---|---|---|---|---|---|
| I2-1 | major | major(同じ) | 確か | `for_window` は恒等の surface を managed から外すのに、宣言の headroom は数えている。gamma22 sRGB UNORM8 に max_cll 400 の恒等の A(headroom 5.013)と、既定の compound の B を SDR に並べると `Curve` になり、白が 255 から 243 に下がる。B だけなら `ClampOnly`。J-2584 の「恒等の宣言の headroom は数えない」と食い違う。配線は W1 なのでまだ画面には出ない | `KCO/adapt.rs:158` | **閉じた**(5.1): 窓の表に「max_cll 400 の恒等 + compound を SDR で → `ClampOnly`」と「恒等だけ → `None`」の 2 行、「恒等の max_cll を変えても kind と白が同じ」の性質の試験(赤を見た)。直しは、タグなしと恒等の実効の headroom を 1 にする。`!managed → None` は保つ。doc コメントと J-2584 の実装の欄も改めた |
| I2-2 | minor | minor(同じ) | 確か | タグなしの FP16 は `is_identity() == false` なので、`apply` が unpremultiply、gamma の往復、±65504 の clamp を当てる。[65504, 0, 0, 0.5] の赤は 65504 でなく 32752 になる。素の要素の契約(決定 22、J-2587、J-2588)と CPU の参照がずれる。今の描画の道では見えない | `KCO/decode.rs:227`、`:248` | 後(6 章): 「タグなしの FP16 の `apply` と `apply_covered` は標本をそのまま、または一律の倍率」の試験を先に書き赤を見る。直しは `is_untagged() \|\| is_identity()` なら素通し。タグのある FP16 はこれまでどおり。D1 と W1 には「タグなしの FP16 は decode の係数を使わない」と申し送る |
| 所見 | — | — | 指摘の外 | ColorChecker の 24 組は BabelColor/Pascale の Table 2 の「sRGB (GMB)」列と合う(cyan の (8, 133, 161))。BT.2390-6 §5.4.1 と、黒 0 で正規化の項が消える同値変形は EETF の注に残すとよい。SDR 全体の ≤ 14° は回帰の閾値として扱い、画質の判断は J-2581 のまま S10 に回す。ToneCurve の性質、EETF の同値変形、ΔE_ITP の係数、SDR と PQ の encode が変わっていないことは問題なし | `tests/goldens.py`、J-2596、J-2597 | 記録だけ直した(統合: J-2596 に使った列の名を書き「照らしていない」を閉じた。J-2597 の扱いは 4 章)。`goldens.py` の EETF の注は任意で後 |

### 3.3 I3(Q2–Q4)

| ID | Codex | 仕分け | 判定 | 要旨 | 扱い |
|---|---|---|---|---|---|
| I3-01 | major | major(変えない) | 重複(J-2638、m5b-tables 1.4 の注、m5b-plan の頭の記録の開いた項) | `get_information` の `info.done` をループの終わりに送るので、続けた `wl_display.sync` の `callback.done` が先に出る。延期の理由(wayland-backend 0.3.17 の `common_poll.rs:283` の `unwrap`)も確かめた。Codex が足した点は正しく、callback の中で確かめるクライアントには buffer が溢れなくても見える。J-2638 の理由は狭すぎる | 後(6 章、ユーザーの承認が要る): 試験を先に(時系列の記録で `InfoDone < SyncDone` の赤)→ wayland-backend を `third_party/` に写して patch(消えた child を許し、data に destroyed を知らせる。写しの L0 も)→ 要求の中で `info.done()` を送り、延期の道を消す → 文書を改める。新しい写しは承認待ちの patch 9–13 と一緒にユーザーに見せる。J-2638 の理由は統合で注を足した |
| I3-02 | minor | minor(変えない) | 確か | 出力の color の object に destroyed がない。壊した object や切断したクライアントの object が、次の follow か記述の変化まで followers に残る。J-2683 の「生きている数 + 1」は、全部を壊した後と切断の後には当たらない | 後(6 章): 赤の L2 を 2 つ(全部を壊した後、切断の後に followers == 0)→ `color_output_destroyed` と `OutputColors::unfollow` → J-2683 を改める |
| I3-03 | minor(前の回) | minor(変えない) | 重複(m5b-tables 5 章の 2、J-2274) | 非 PQ の tf がもう決まっていても、max_lum ≤ min_lum を setter で断らない | 後(6 章): 5 章の 2 を閉じる狭い直し(tf が非 PQ で決まっているときだけ setter で `invalid_luminance`)。赤の L2 を先に |

Codex が指摘でない注として書いた「台帳の 65536 は J-2687 の `insert_own` の例外があるので絶対の上限ではない」は J-2687 に書いてあるとおりで、新しい欠陥ではない。

### 3.4 I4(H1a、Q5 の純粋な部分、H4-3)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| I4-01 | 起動時と抜き差しの時に HDR の色が断られると、HDR 用に選んだ 60 Hz の SDR に残る。`configure_wanted` は refused と unfinished を捨て、新しい head では `hdr_mode_plan` が `None` になる。wishes は HDR のままで、次の無関係な変更が HDR を求め直す | major → major | 確か(`tty.rs:403` → adopt の `write_start_color` → `set_color` の `take_refused_color` → configure が `Ok` → `tty.rs:511` が shown だけを取る、の道を確かめた。J-2658 により、mode 144 と `hdr = true` の保存は普通の構成) | 試験を先に: 起動時と挿した時の両方で、HDR の blob を断らせて 143.998 Hz の SDR、desired == shown、以後に色の段が出ないことを見る。`configure_wanted` で `unwish_refused` を呼び、HDR の色を断られた head のうち desired の mode が変わったものだけを構成し直す | **閉じた**(5.2) |
| I4-02 | activate のときの色の拒否と、resume の深さの拒否による SDR への fallback が、driver の色しか変えない。`reapply_desired` は shown == desired なので何もせず、次の出力の操作まで 60 Hz SDR のまま | major → minor | 確か(失敗の道の中の失敗の道で、次の kokectl の操作か電源の操作で `follow_driven_colors` → `want` が 144 Hz に戻すため下げた) | 試験を先に: activate のときの拒否と resume の深さの拒否を別々に作り、IPC なしで 144 Hz SDR に戻ることを見る。Driven の `fell_back_to_sdr` か app の印を、flip と resume が終わった後に消費して `follow_driven_colors` → `want` で戻す | 後(6 章。I4-01 の作業者の J-2723 の「活性の同じ穴」も同じ所) |
| I4-03 | HDR のモードを自動で選んだ head(asked 144 Hz、shown 60/120 Hz HDR)では J-2659 の「上限を下げても見せている HDR は残す」が効かず、次の変更で勝手に modeset するか、`HdrRefresh` で全出力の変更と電源が断られる | major → minor | 確か(`shows_it` が `s.mode == asked.mode`。実行中に上限を自動で選んだモードより下げる、まれで意図した操作が要り、`hdr off` で直るため下げた) | 試験を先に: 上限 120 で 120 Hz HDR を見せてから 60 に下げ、電源の往復で modeset がないことを見る。候補のない上限では、他の出力の変更が `Ok` になることを見る。`HdrModeSelection { requested, selected }`(か前の wishes の mode と `self.desired`)を前の状態として持ち、残す条件に加える | 後(6 章) |

color-representation(Q5 の純粋な部分)と H4-3 には指摘がない。

## 4. この CP で決めたもの

- **I1-4、J-2560 と決定 30**(47.1 の J-2708): J-2560 を保つ。RGB8 は M1a からの実績があり、確かめると描画の修飾子がない組の広告が消え、shm に落ちる危険がある。ADR-029 決定 30 の「広告したい組ごとに」の範囲は「新しく広告する RGB10 と YUV の候補(と波 3 の D4 の FP16)」で、RGB8 は確かめずに出すと決定 30 の注に書いた。m5b-plan の頭の記録の「J-2560 と決定 30」の項は閉じた。L1 の試験(確かめが全部 false でも RGB8 は残り、RGB10 は消える)は後(6 章)。
- **J-2597 と J-2581**(J-2709): SDR 全体の色相 ≤ 14° は決めた素材(ColorChecker の 24 組と飽和したハイライト)と露出についての回帰の閾値として凍り、画質の保証にはしない。画質の判断は J-2581 のまま S10 で見る。
- **期限 250 ms**(J-2559、J-2712。2026-10-21 の波 3 の統合の注: 統合の門の `--tier full` の 2 回とも、並んだ GPU の試験の負荷の下で headless の試験が起動の確かめの `Timeout` で落ち、回し直しで通った。judgment-log 48.6 の J-2856。CP-M5b-3 で決める): 値は保つ。期限が測るのは確かめの GPU の待ちだけで、`Timeout` の後の後始末(`device_wait_idle`)は i915/xe の hangcheck が上限(I1-3)。波 3 の作業者の門で、ほかの作業者の GPU の試験と重なった時に headless の試験が起動の確かめの `Timeout` で落ちた(MIN の J-2742、D4、D2)。製品でも、起動の時に GPU が混んでいると起動が落ちうる。値を変えるのは E3 か S10 の時間の測りの後(CP-M5b-3 で波 3 の D3R の YUV の確かめと D4 の FP16 の組の足しを含めて見る)。
- **J-2463 の clamp**: この CP の束は指摘しなかった。そのまま(Q4 か S10 が `Lt < 1` を断るか clamp すると決めたときに改める)。
- **`Runtime::keeps_formats` の単体の試験**: 作業者 MIN が入れた(5.3)。閉じた。

## 5. 直し

### 5.1 I2-1(作業者 I2。`target/m5b/cp2-fix/I2.patch`。judgment-log 47.2)

- `KCO/adapt.rs` の `OutputAdapt::for_window` は、タグなしか恒等の surface を実効の headroom `1.0`、ほかを `surface.headroom()` として最大を取る。`managed` の判定(タグなしでも恒等でもない surface があること)と、managed の surface のない窓は `None` は変えない。doc コメントに J-2584 の規則を書いた。
- 試験(`crates/koke-color/tests/adapt.rs`): `the_window_kind_table` に 2 行(max_cll 400 の恒等の surface と compound_power_2_4 を SDR で → `ClampOnly`、恒等だけ → `None`)、性質の試験 `an_identity_surfaces_declared_peak_is_not_counted`(max_cll None を基準に 400、10000 で kind と `apply([1,1,1,1])` が同じ。恒等だけと compound の横の 2 つ)。赤: 両方とも混ざった窓で `Curve` を出して落ちた(`red/I2-1/adapt.log`)。「恒等だけ → `None`」の行は前から通る見張り。
- 文書: J-2584 の実装の欄、ADR-029 決定 10 の K5 の注、m5b-plan 4.2 の手順 3(W1 が窓の headroom を集めるときに従う)、`docs/architecture.md` の koke-color の段(見直し手)。

### 5.2 I4-01(作業者 I4。`target/m5b/cp2-fix/I4.patch`。judgment-log 47.3)

- `TtyApp::configure_wanted`(`KC/app/tty.rs`)の `Ok` の枝: 断られた段のうち HDR の色(`Step::Color(DesiredColor::Hdr(_))`)の head を集め、`unwish_refused(configured.refused)`(`KC/app/tty/changes.rs`、`pub(super)` に)で望みを SDR にして `self.desired` を計算し直す。その head の計算し直した mode が繰り返しの desired と違えば、それに替えて(WARN `HDR_PLAN_UNDONE`、`to_refresh_mhz` つき)もう 1 度回す。2 回目は HDR を求めないので止まる。断られた電源の段も望まなくした(`want` と同じ意味。J-2719)。
- 試験(GPU L2、`KC/app/tty/gpu_tests/hdr_changes/plans.rs`。`hdr_changes.rs` に `fast_desk()` と `FAST_HDR_DESK`): `an_hdr_color_refused_at_the_start_leaves_144_hz_in_sdr`、`an_hdr_color_refused_as_a_head_comes_leaves_144_hz_in_sdr`。DP-2 が 143_998 の SDR、`desired == shown`、望みが HDR を求めないこと、DP-4 の電源の往復で DP-2 の modeset も HDR の色も書かないことを見る。赤: 直しの前はどちらも 60000 対 143998 で落ちた(`red/I4-01/`)。挿し直しでなく初めて挿す head で試した(J-2721。抜いてもコネクタの色が HDR のまま残り、挿し直しの色の書き込みが起きない)。
- 文書: architecture(H1a の行と `configure_at_start`)、ADR-029 決定 35 の実装の注、m5b-plan の H1a の状態の行の注(始めと抜き差しは閉じ、活性は開いたまま。J-2723)。

### 5.3 CP-M5b-1 の minor(作業者 MIN。`target/m5b/wave3/MIN.patch`。judgment-log 47.4)

- **H1-1**: TTY と headless の `gpu_tests/starts.rs` に `a_flip_tells_the_completion_seen_to_the_estimate_and_the_stats_line`。`gpu_done=1` の提出の stats の行(5 つ以上)が `t_gpu_done` を持ち `t_commit <= t_gpu_done` で、フリップが同じ commit の完了の時刻を head の starts に渡したことを、試験だけの記録 `RenderStarts::completions_told()`(`cfg(all(test, feature = "gpu-tests"))`)で ns まで照らす。赤は写しの作業木で 4 つの配線を 2 回に分けて切った(`red/H1-1/mutA.log`、`mutB.log`)。
- **`Runtime::keeps_formats`**: 起動の確かめの表を `RendererFormats` に入れ、比べを `RendererFormats::same_as`(render と sample の組を順に依らず、表を `CapabilityTable::same_capabilities` で)にした。単体の試験 `formats_are_kept_with_the_same_pairs_and_check_alone`。赤は 3 つの比べを 1 つずつ落とした写し(`red/keeps_formats/`)。
- **H4-1**: `drm_debug_release` は `cp --` に失敗すると WARNING を出して 1 を返す(試験 `a_release_that_cannot_keep_the_guards_log_fails`)。
- **H4-2**: `drm_debug_hold VALUE DIR`。失敗のときガードのログを run の dir に写し、drm.debug が戻ったと言えなければ WARNING。元の値が分からないとき summary は `echo 0` を勧めず、`sudo cat` で読むよう促す(試験 `a_hold_its_guard_never_answers_keeps_its_log_and_warns`、`the_summary_recommends_no_value_it_does_not_know`)。
- **H4-5**: 出す root のコマンドは `mkdir -p -- %q && sudo -b %q %q %q >%q 2>&1`(試験 `the_guards_command_makes_the_runs_directory_and_quotes_its_paths`。`sudo` は引数を書く shell の関数で影にし、PATH の先頭に偽の `sudo`。本物の sudo は走らない)。
- H2-1、H2-2、H2-3 は波 2(56163de)に入っていたことを確かめた(J-2728)。
- 文書: architecture、ADR-021 の段 3、`docs/design/m5b-s10.md` の始めの 1 行、cp-m5b-1-review 6.1 の注、m5b-plan の頭の追記、`scripts/drm-debug-guard.sh` の頭の注。

## 6. 後に回すもの

| 項 | 何を | どこで |
|---|---|---|
| I1-1 | RGB10 も sample → FP16 → 読み戻しで比べる(赤を先に)。波 3 の作業者 D3R は「RGB は描いて比べない」と決めた(judgment-log 48.2 の J-2796)ので、CP-M5b-3 でどちらにするか決める | CP-M5b-3 |
| I1-2 | 書き出しの問い合わせを `Result<bool, ExportError>` に、view の誤りを `allocation_error` に(L1 の赤を先に)。`dmabuf.rs:781` の `import_extent` も見る | 済んだ(FX0。J-2870)。`dmabuf.rs` の `import_extent` は開いたまま(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| I1-3 | `Timeout` の後の `device_wait_idle` を呼ばない明示の操作(偽の装置の赤を先に)。期限の値 | 期限の値は 1 秒に決めた(FX0。J-2860)。明示の操作は E3 か S10 の時間の測りの後(CP-M5b-3 で見る)(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| I1-4 | L1 の試験(確かめが全部 false でも RGB8 は残り、RGB10 は消える) | 済んだ(FX0。守りの試験。J-2871)(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| I2-2 | タグなしの FP16 の `apply` と `apply_covered` を素通しに(赤を先に)。D1 と W1 への申し送り | 済んだ(FX0。J-2872。W1 への申し送りは m5b-plan の頭の追記)(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| I3-01 | wayland-backend の写しと patch、要求の中で `info.done()` | ユーザーの承認の後(ADR-002 決定 4。Smithay の patch 9–13 と一緒に) |
| I3-02 | `color_output_destroyed` と `OutputColors::unfollow`(赤の L2 を 2 つ先に)、J-2683 を改める | 済んだ(FX0。J-2873)(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| I3-03 | 非 PQ の tf が決まっているときだけ setter で `invalid_luminance`(赤の L2 を先に)。m5b-tables 5 章の 2 を閉じる | 済んだ(FX0。J-2874)(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| I4-02 | activate と resume の拒否の後に 144 Hz の SDR へ戻す(赤を先に。I4 の作業者の J-2723 の活性の穴と同じ所) | 済んだ(FX0。J-2875、J-2876)(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| I4-03 | 自動で選んだ HDR のモードを前の状態として持つ(赤を先に) | 済んだ(FX0。J-2877)(2026-10-21。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」) |
| 所見 | `goldens.py` の EETF の注(BT.2390-6 §5.4.1 と同値変形) | 任意 |

- 注(2026-10-21、波 4 の前の直しの作業者 FX0。judgment-log 49 章。m5b-plan の頭の追記。コミット「Start-up format check never fails the start on a timeout, nested_effects_device_lost race, CP-M5b-2 minors」): I1-2(`dmabuf.rs` の `import_extent` は開いたまま)、I1-4 の L1、I2-2、I3-02、I3-03、I4-02、I4-03 は試験を先に閉じた(赤は `target/m5b/fx0/red/`)。I1-3 の期限の値は 1 秒に上げ、`Timeout` は起動の失敗でなくなった(J-2859、J-2860)ので、`Timeout` の後の `device_wait_idle` の道(I1-3 の本体)はもう起動の失敗の後始末でない(`OutOfMemory` と `DeviceLost` の道には残る)。I4-02 の resume の深さの拒否は driver の単体の試験で見て、app の取り方は activate の拒否の GPU の L2 と同じ道(J-2876)。

## 7. 門と記録

- 直しの作業者の赤: `target/m5b/cp2-fix/red/I2-1/adapt.log`(混ざった窓で `Curve`)、`target/m5b/cp2-fix/red/I4-01/`(60000 対 143998)、`target/m5b/wave3/red/{H1-1,H4-1,H4-2,H4-5,keeps_formats}/`(`README.txt`)。
- 作業者と見直し手の門(作業木): I2 は `scripts/check.sh`(試験 4870)と煙の e2e 22 本、I4 は `scripts/check.sh`(4869)、hdr_changes などの GPU の L2 190 本、kokewm-core の GPU の試験(見直し手の回し直しで 3561 本が全部通った)、煙の e2e 22 本、MIN は `scripts/check.sh`(4874。見直し手が新しい target で回し直した)、kokewm-core の GPU の試験 3562 本、煙の e2e 22 本。どの GPU の回も前後の指紋は `unchanged`。
- 統合の門(`target/m5b/wave3/integ2/`): judgment-log 47.5 の J-2750 と m5b-plan の頭の記録「CP-M5b-2 と直しの統合」に書いた。`--tier full` の重い e2e `fixture_xdp_gnome_contract` は 2026-10-19 のシステムの更新(xdg-desktop-portal-gnome 51.0)で記録の契約の 1 行が変わって落ち、記録を改めた(J-2751。kokeWM の面に頼むものは変わらない)。
- 改めた文書: この記録、m5b-plan(頭の記録と本文の注)、ADR-029(頭書きの注、決定 10、30、35 の注)、ADR-021、ADR-001 の追記の行、`docs/adr/README.md`、`docs/architecture.md`、cp-m5b-1-review 6.1 の注、`docs/design/m5b-s10.md`、`README.md`、`REUSE.toml`、`global.json`、`docs/research/evidence/m3-x5/`(契約の 1 行と README の注)、judgment-log 47 章と数の行と変更の記録(J-2554、J-2559、J-2560、J-2584、J-2596、J-2638 ほか)、handoff.md。
