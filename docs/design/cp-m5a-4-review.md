# CP-M5a-4 の Codex の見直し(記録)

- ステータス: 記録(2026-10-16、直しの波と統合の時点)。束 G1–G4 の見直し、仕分け、直しの波(束 G1、G2、G4 の作業者と見直し手)と、M5a の締めの作業者 AB と FM と一緒の統合(コミット「M5a close」。b30f920 の上)と門まで。
- 範囲: ブランチ `m3` の 2fd8106..6d1c283(CP-M5a-3 の直しのコミット 4c913a8 と、M5a の波 4 のコミット 6d1c283)。Codex は HEAD 6d1c283 を読むだけで見た。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5a-4/<束>.md`(と `.err`、`.exit`)、その仕分け(統合の指示に写したもの。3 章の表)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m5a/cp4-fix/red/{G1-1,G1-2,G1-3,G1-4,G1-review,G2-1,G2-2,G4-2-due-coverage}/`)、patch(`target/m5a/cp4-fix/{G1,G2,G4}.patch`)、門のログ(`target/m5a/cp4-fix/{G1,G2,G4}-logs/`、統合は `target/m5a/close/integ/`)。
- 判断: `docs/design/judgment-log.md` の 37 章(束 G1 は 37.3 の J-2227–J-2237、束 G2 は 37.4 の J-2238–J-2248、束 G4 は 37.5 の J-2249–J-2256、統合は 37.6 の J-2257–J-2265。同じ章の 37.1 と 37.2 は M5a の締めの作業者 AB と FM)。
- 略: `core/` = `crates/kokewm-core/src/`、`e2e/` = `crates/kokewm/tests/e2e/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。束の名は Codex に渡した束の名で、作業者の名とは別(束 G1 は主に T2 の描き始めと stats の欄、束 G2 は X2 の構成の調停と `kokectl output test`、束 G3 は F1 の組の枠、F2 の状態の表と LEF の面の設定、束 G4 は S の読み手と headless の A/B、CP-M5a-3 の E4 の直し、K0R と `tty-run.sh` の B4-1 を見た)。

## 0. 要約

- **回した**: G1、G2、G3、G4 の 4 つの束。4 つとも終了コード 0 で、1 回で完了した(再試行なし)。Codex は読むだけで、ビルド、試験、スクリプト、GPU と KMS の操作は何もしていない。
- **指摘**: Codex は 15 件(critical 0、major 12、minor 3)。仕分けの後は major 8、minor 7(G2-3、G3-1、G3-2、G4-3 を major から minor に下げた)。判定は確か 12、重複 3(G4-1 は波 4 の統合の開いた項 (1) の J-2188、G4-4 と G4-5 は開いた項 (3) の CP-M5a-3 の E4-5 と E4-3。どれも M5a の締めの作業者が同じ時に直した)。
- **確かな critical**: ない。
- **確かな major**(新しいもの 7 件。**閉じた**): G1-1(別の出力の描画中に過ぎた始まりがタイマから消える)、G1-2(推定の sample がシーンの準備を数えない)、G1-3(カーソルだけの計画が中身の damage の後も使い回される)、G1-4(要求を取った後に放された commit の統計が次のフレームに付く)、G2-1(断りの後に次のバッファを準備できないと断りが失われる)、G2-2(`output test NAME=hdr` が HDR を出せない head で SDR を TEST して通る)、G4-2(stats の標本の割合が期待でないフレームの commit で期待のフリップの欠けを埋める)。どれも試験を先に、この直しの波で直した(4 章)。
- **重複の major**(1 件): G4-1(= J-2188。headless の A/B の 60 Hz で正しい予測の得が測れない)は、M5a の締めの作業者 AB が負荷の窓を別の surface にして閉じた(judgment-log 37.1 の J-2193)。
- **minor**(7 件): 重複の G4-4(= E4-5)と G4-5(= E4-3)は M5a の締めの作業者 FM が閉じた(37.2)。G2-3、G3-1、G3-2、G3-3、G4-3 は R(7.6)の直しの波へ送り(7 章。J-2262)、M5a の R の作業者 M5M が試験を先に閉じた(7 章の注。judgment-log 41.2)。
- **今の製品で表に出るもの**: G1-1 から G1-4 は予測の描き始め(既定で入)の取りこぼしと遅れと S9 の stats の読み。G2-1 は KMS が断る構成を `Refuse` の求め手でも head ごとに当てうる穴。G2-2 は `kokectl output test` の答え。G4-2 は S9-2 の s9-sched の判定の読み手。
- **ユーザーに聞くこと**: ない。どの指摘もユーザーが決めたことを変えない(J-1972、J-2150、J-2155、J-2156、J-2162、J-2066、J-2186、J-2188、J-2017 はどれもエージェントの判断)。
- **S9 の門**: 直しの後も `headless_scheduler_ab` は取りこぼしの判定 (iii) で落ちたまま(作業者 AB の 3 回目の回。J-2201)。CP-M5a-4 の直しとは別の開いた項で、S9 の前に T の持ち主が決める(J-2263。m5a-plan の 2026-10-16 の追記「M5a の締めの統合」)。(2026-10-16 の注: J-2201 は決めた。推定の GPU の費用に queue の待ちを足し(submit から CPU が完了を見た時刻まで)、余裕は 1 ms のまま。A/B は session の主題で 2 回とも通った。コミット「M5a J-2201」。judgment-log 41.1、m5a-plan の頭の追記「J-2201 の決め」と「J-2201 と CP-M5a-4 の minor の統合」)

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| G1 | 予測の描き始め(T2): `render_due` と始まりのタイマ、推定の sample、計画の類、stats の `t_client_commit=` と `t_input=` | gpt-6.1-sol、medium | 185,937 | 0 / 4 / 0 | 0 / 4 / 0 | 4 / 0 / 0 / 0 |
| G2 | 構成の調停(X2): `prepare_tested` と `arbitrate`、`kokectl output test`、色の段 | gpt-6.1-sol、medium | 171,781 | 0 / 3 / 0 | 0 / 2 / 1 | 3 / 0 / 0 / 0 |
| G3 | F1 の組の枠、F2 の状態の表、LEF の面の設定(`[scanout]`、`[cursor] plane`) | gpt-6.1-sol、medium、fast | 198,233 | 0 / 2 / 1 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |
| G4 | S の読み手(`sched_ab`、`flips`)、headless の A/B、CP-M5a-3 の E4 の直し、K0R と `tty-run.sh` の `k0_next_step`(B4-1) | gpt-6.1-sol、medium | 191,713 | 0 / 3 / 2 | 0 / 2 / 3 | 2 / 0 / 0 / 3 |
| 計 | — | — | 747,664 | 0 / 12 / 3 | 0 / 8 / 7 | 12 / 0 / 0 / 3 |

## 2. 仕分けの規則

CP-M5a-3 の記録(`docs/design/cp-m5a-3-review.md`)の 2 章と同じ。どの指摘も 6d1c283 のコード(`git show 6d1c283`)で道筋を確かめ、G4 の K0 の指摘は git の外の K0 の探り(`target/m5a/kms-probe/src` の `main.rs` と `report.rs`)でも確かめた。cp-m5a-p/1/2/3 の見直し、m5a-plan の波 4 の統合の開いた項 (1)–(8) と T2 の開いた項 (1)–(3) と照らした(T2 の (2)「効果の最初のフレームは求めが立つ前の計画で描かれる」は G1-3 と別の道なので重複にしない)。重さは今の製品で届くか、起きる時間の窓と見え方で決めた。異常系を前提にし、何も変えず次の本当の変更で揃い直すもの(G2-3)、製品の振る舞いは正しく試験の覆いや表の文だけが弱いもの(G3-1、G3-2)、exit 0 の道が書き込みの失敗に限られ、s9a の組では探りが最後の回のもの(G4-3)は minor に下げた。M5a の締めの作業者がすでに直しているもの(J-2188、E4-3、E4-5)は重複とし、直しの作業者は重複を確かめてから飛ばした(G4 の J-2249)。Codex のコードの案は狭めて使った(G2-2 は全部の head でなく `plan.color` の HDR の段の head だけ。G1-3 は `Early::ContentChanged` でなく決め直し)。

## 3. 各束の仕分けの表

### 3.1 G1(予測の描き始め)

| ID | Codex の重さ | 判定 | 重さ(変更) | 要旨 | 直し(試験先行) |
|---|---|---|---|---|---|
| G1-1 | major | 確か | major(変えず) | `render_due` は走査の時刻で描く出力を選ぶが、終わりの `arm_starts` は新しい now で `waits_until` を見る。別の出力の描画中に過ぎた始まりは、描画にもタイマにも入らない(`set(None)` がタイマを外す)。次の起床まで描かれず、取りこぼす。headless も同じ | 赤: 2 出力で、片方の描画の間に時計がもう一方の始まりを越え、始まりのタイマが残ること。直し: `arm_starts_after(scanned_at)` を設け、`render_due` の末尾は走査の時刻で置く(過ぎた時刻は次の dispatch で発火)。J-2101 の空回りの防ぎは保つ |
| G1-2 | major | 確か | major(変えず) | 推定の started が `present_scene` の `t_render` なので、`scene_at`(層、概観のサムネイル)、デバッグの重ね、面の判定の前処理が sample から抜ける。前処理が余裕 1.5 ms を超える場面(概観、クロスフェード)で取りこぼしと即時を繰り返す | 赤: シーンの準備に既知の時間をかけ、推定に入ること。直し: `starts.start` の時刻を保ち `starts.queued` に渡す(TTY と headless)。stats の `t_render` の意味は変えない |
| G1-3 | major | 確か | major(変えず) | `CursorOnly` で計画した待ちの間に中身の commit が来ても、`ask` は同じ目標なら古い計画を返し、合成がカーソル用の遅い始まりで描かれる。マウスとホバーで日常的に起きる | 赤(L2): カーソルの待ちの後に中身の damage で `ask` し、類が `Composite` になり始まりが前に動くこと。直し: 類がカーソルから上がったら決め直す |
| G1-4 | major | 確か | major(変えず) | `take_redraw` の後の `apply`(frame callback の答えから blockers_cleared)で放された commit は今のフレームに見えるが、`t_client_commit=` と `t_input=` は次の行に付く。A/B と s9-sched の commit → 見えが歪む | 赤: 放された commit を見せたフレームの行が `t_client_commit=` を持つこと(TTY と headless)。直し: 出力ごとの commit を `State` に分け、シーンを取る直前に `take_client_commit(output)` で取る |

### 3.2 G2(構成の調停)

| ID | Codex の重さ | 仕分けの重さ | 判定 | 要点 | 直し(試験を先に) |
|---|---|---|---|---|---|
| G2-1 | major | major | 確か | TEST が一度断られた後、代わりのバッファを準備できないと(BO/FB の失敗)、`?` が断りを捨てて `NotPrepared::Prepare` になる。`arbitrate` は「TEST できない」(J-2150)として扱い、`Refuse` の求め手(kokectl、再読込)でも head ごとの当てに進む。`output test` の答えも refused でなく failed | L2: 断りの後の準備の失敗で `Refuse` が `TestRefused`、modeset 0、手放し 0、前の構成のまま、準備 0。`HeadByHead` は断りの WARN の道。直し: 断りの後の準備や TEST の失敗は WARN にして最後の断りを返す |
| G2-2 | major | major | 確か | `output test X=hdr` は、HDR を出せない head でも `start_of` の SDR の救いで 8 ビットの SDR を TEST して通る。本当の変更は色の段で断られるので、J-2162 の「その変更が当たるか」と逆の答え。Codex の案(全部の head)は広すぎる | L3: HDR のない head への `hdr` は TEST も準備もせず refused、HDR のある head は 10 ビットで通る、`change_output` と同じ答え。直し: `try_start_of` を足し、`plan.color` の HDR の段の head にだけ当てる |
| G2-3 | major | minor(下げた) | 確か | HDR の戻しや activate の SDR 落ちの後、`change_output` は `follow_driven_colors` で SDR に揃えるが、`test_outputs` は揃えず、古い HDR の望みで戻った head を HDR で TEST する。下げた理由: 異常系が前提で、何も変えず、次の本当の変更で揃い直す | L3: HDR の切り替えを途中で戻してから別の head の変更を TEST し、その head が SDR の 8 ビットで TEST されること。直し: 状態を変えない `colors_as_driven` を切り出し、両方から使う(7 章。G2-2 の確かめもその値の上に移す) |

### 3.3 G3(F1、F2、LEF)

| ID | Codex | 判定 | 重さ | 要点 | 直し |
|---|---|---|---|---|---|
| G3-1 | major | 確か | minor(下げた) | F1 の `Shown::cursor_tile` は `scene_cursor && !cursor_plane` から出すだけで、落ち着いた head の「タイルを描いた」を測っていない。本番がカーソルの要素を落としても組の試験は通る(Codex の挙げた偽物の筋は偽物の作りの上で起きない。同じフレームで 1 回だけ描くことは L1 の `cursor_plane_tests` が見ている) | `QueuedPlanes` に描いた Id とカーソルを描いた数を持たせ、`cursor_tile` をそれから出す。`check_fault` で、カーソルなら 1 回描いたこと、primary と overlay なら候補が `Rendering(Some(ScanoutFailed))` であることを見る。赤は写しでカーソルの要素を落とす変異 |
| G3-2 | major | 確か | minor(下げた) | `[scanout]` と `[cursor] plane` の TTY の試験は窓を出す前の `use_config` だけを通る。スキャンアウト中の ON → OFF、本物の `reload_config`、overlay と cursor.plane の往復はない(`reload_config` は `use_config` と同じ `apply_config` を通り、L0 が鍵を見る。J-2184 の文は試験より少し強い) | 設定の dir で始め、保持してから `auto_flip=false` でファイルを書き換え `reload_config`、次のフレームが合成で前のバッファはフリップまで保持。鍵の省略で既定、不正な値で今の値。overlay と cursor.plane の ON → OFF → ON。J-2184 の文を直す |
| G3-3 | minor | 確か | minor | 状態の表の行 `H-never-queued` は「フリップ待ちの間に構成は起きない」と書き、待つ型の `KmsOrder` の試験を証にしている。同期の `configure_now` はフリップ待ちでも走り、`let_go` は FlipPending のとき駐車する(H-E10)。表の — は正しく、文と証の対応が誤り | TTY の試験: フリップ待ちで Disable すると保持は駐車され、古いフリップの事象では退かず、同じ CRTC を設定する構成が通ると release される。表の case から構成を外し、H-E10 と H-E11 の行の証に新しい試験を足す |

重複: なし(cp-m5a-p/1/2/3 の見直しと、波 4 の開いた項 (1)–(8) と照らした)。F2 の表の 4 行(J-2187、開いた項 (2))を Codex は新しい指摘に数えておらず、正しい(作業者 FM が閉じた)。

### 3.4 G4(S の読み手、headless の A/B、K0)

| ID | Codex の重さ | 判定 | 重さ(仕分け) | 要点 | 直し(試験を先に) |
|---|---|---|---|---|---|
| G4-1 | major | 重複(開いた項 (1)、J-2188) | major(そのまま) | headless の A/B の 60 Hz では、測るクライアントが callback の 1 ms 後に commit し callback はフリップで答えるので、予測が入でも切でも commit → 見えが約 15.7 ms で同じになり、「p50 が 5 ms 短い」は正しい予測でも出ない。計画 6.3 の別の合成の負荷の窓もない | 作業者 AB が閉じた: 各出力の overlay の OSD が自分の callback ですぐ全面を描き直す負荷の窓(judgment-log J-2193)。仕分けの別の手段(callback から離した周期の commit、位相のずれの判定、「悪くならない」の判定)は作っていない(J-2249) |
| G4-2 | major | 確か(新しい。E4-2 の直しの穴) | major(そのまま) | `MIN_COMMIT_SHARE` の分子(`t_client_commit` を持つ全部のフレーム)と分母(期待のフリップ)が別の集合で、期待外のフレームの commit で期待のフリップの欠けを埋められる。S9-2 の s9-sched の本物のクライアントで起きる | 赤: 20,000 行で期待外の 9,000 行だけに commit を付けると `too_few_samples` が出ること(と鏡の合格)。直し: `Flips::due` を期待のフリップの `seq` の列にし、`Half::covered_due` を instance ごとに数える。`commit_share = covered_due / flips` |
| G4-3 | major | 確か(新しい。B4-1 の直しの穴) | minor(下げた) | `k0_next_step` の 1 を呼び手が捨てる。exit 0 で summary.txt がないと next: stop と出るのに、`run_all` は後ろの回へ進む。下げた理由: exit 0 には restored の Pass が要り、残る道は summary.txt の書き込みの失敗だけで、s9a の組では探りが最後の回 | `tty_run_script` の試験にスタブを置き、exit 0 で summary を書かない探りの後に `run_all` が 0 でない値を返し後ろの回が始まらないこと(今は赤)。直し: `k0_next_step "$rc" "$dir" \|\| passed=false`。exit 3/4 の文も揃える(7 章) |
| G4-4 | minor | 重複(CP-M5a-3 の E4-5。開いた項 (3)) | minor(そのまま) | A/B のクライアントが `now` を round trip の前に 1 回だけ採るので、round trip が 1 ms を超えると callback を見てから 1 ms たたずに commit する | 作業者 FM が閉じた: `CommitDeadline` が round trip の後の時刻から数え、遅れを notes に出す(J-2221) |
| G4-5 | minor | 重複(CP-M5a-3 の E4-3。J-2017 の後継) | minor(そのまま) | 名の照らしのログ、kokectl の文は `contains` だけで、ログの欄を照らさない | 作業者 FM が閉じた: 本物の書き手の行を fixture `tests/fixtures/s9-log.txt` に固定し、読み手と同じに読む。VRR の行の `value="off"` が読み手の `value=off` に当たらない本物の食い違いも見つけて直した(J-2218、J-2219) |

## 4. 直し(試験を先に)

どれも赤を先に見た。赤の記録は下の場所。どの直しも、作業者の後に別の見直し手が読み、門を確かめた。

- **G1-1–G1-4**(束 G1 の作業者。作業木 `target/wt-m5a-cp4-fix-G1`。判断 37.3 の J-2227–J-2237):
  - **G1-1**: TTY と headless に `arm_starts_after(scanned_at)`。`arm_starts()` は今の時刻で、`render_due` の終わりは走査の時刻で呼ぶ。走査の後に過ぎた始まりは過ぎた時刻で `DeadlineTimer::set` に渡り次の dispatch で描かれ、走査のときにもう来ていて持たれた始まり(`KmsOrder`、回復)はタイマを置かない(J-2101)。赤: `headless::gpu_tests::starts::a_start_that_passes_while_another_output_draws_arms_the_start_timer` と `tty::gpu_tests::starts::a_start_that_passes_while_another_head_draws_arms_the_start_timer`(合成の sample で暖めた出力の待つ計画、もう一方を cold で即時、シーンに 25 ms をかけて `render_due` を直に呼び、`start_timer.is_armed()`)。
  - **G1-2**: `FrameStart::started`(`RenderStarts::start(now)` の時刻)。`presented` は `start.map_or(t_render, |s| s.started)` を `starts.queued` に渡す。試験の継ぎ目 `Runtime::set_scene_cost`(`cfg(all(test, feature = "gpu-tests"))` だけ。`scene_at` の中で sleep)。赤: `the_estimate_counts_the_making_of_the_scene`(headless と TTY。前は 25 ms のシーンで推定が 8–11 ms、後は 25 ms 以上)。既存の `a_warm_head_starts_its_frames_as_planned_and_its_stats_tell_it` は `ESTIMATE_WINDOW` + 15 フレームにした(窓の開くフレームのシーンの準備も費用に入るため。原因は見込みで確かめていない。J-2236)。
  - **G1-3**: `RenderStarts::ask` は、待つ `CursorOnly` の計画(`Start::At`)の類が上がったら(`outgrown`)同じ時計の目標で決め直す。即時の計画と、効果やキャプチャの始まりで前倒しになった計画(`pending.early`)はそのまま(見直し手が足した。J-2237)。赤(L2): `content_damage_while_a_cursor_frame_waits_plans_it_again_as_a_composite` と、見直しの `content_damage_after_an_early_start_keeps_the_frame_drawn_at_once`(`red/G1-review/`)。
  - **G1-4**: `client_commits` と待つ入力を `RedrawRequests` から新しい `redraw::ShownFirst`(`State` が出力ごとに持つ)に移した。`State::take_client_commit(output)` を TTY の `drive_for` と headless の `render` がシーンを取る直前に呼び、出力が消えたら `redraw_output_gone`。`redraw_pending` は commit の項を外した(commit は damage でもある)。赤: `a_commit_let_go_during_the_iteration_is_told_by_the_frame_that_shows_it`(headless と TTY。前はフレーム 4 が描いたのに欄がなく、フレーム 5 が持った)。
- **見直し**(束 G1): 通す。直し 1 つ(G1-3 の前倒しの計画。上)。GPU の門の 1 回目の wobbly のゴールデンの 2 画素は既知の負荷の揺れ(J-1277、J-1990)で、回し直しで 3370 本が通った。
- **G2-1、G2-2**(束 G2 の作業者。作業木 `target/wt-m5a-cp4-fix-G2`。判断 37.4 の J-2238–J-2248。J-1972、J-2150、J-2156 を細かくした):
  - **G2-1**: `prepare_tested` は、最初の準備や TEST の失敗はそのまま返し、一度断られた後の準備の失敗や断り以外の TEST の失敗(Stale、Unavailable を含む)は WARN「cannot prepare or TEST an alternative after KMS refused the configuration」にして最後の断りを返す。仕分けの赤の作り(primary を RC_CCS_CC だけにする)は再現しない(`ScanoutFormat::on_primary` は fourcc があれば暗黙の修飾子を残す)ので、FakeKms に `refuse_framebuffers_of(modifier)` を足した。赤(L2): `a_refusal_stays_when_the_next_buffers_cannot_be_prepared`、`a_refused_configuration_stays_refused_when_the_next_buffers_cannot_be_prepared`。断りの後の断り以外の TEST の失敗の試験はない(注入の口がない。J-2241)。
  - **G2-2**: `DrivenHeads::try_start_of(head, color, refresh)`(色の予定の失敗をそのまま返す。`start_of` はその上に SDR の救い、共通は私的な `start_in`)。`test_outputs` は `plan` の返りを保ち、`plan.color` が `DesiredColor::Hdr` を求める head にだけ当て、出せなければ規則の後、`configure_now` の前に `Refused(Modes(ControlError::Refused(HdrUnshown)))`(「NAME's HDR: …」、kokectl は `refused`)。赤(L3): `output_test_refuses_hdr_a_head_cannot_show`。緑の対: `output_test_tests_hdr_a_head_can_show`。
- **見直し**(束 G2): 通す。直しはない(J-2248)。
- **G4-2**(束 G4 の作業者。作業木 `target/wt-m5a-cp4-fix-G4`。判断 37.5 の J-2249–J-2256。J-2067 を細かくした): `flips::Flips::due` を期待のフリップのフレームの `seq` の列(`Vec<u64>`)にし、呼び手は `.due.len()`。`sched_ab::Half` に `covered_due`、`Half::add` は head の instance ごとに `head_flips` を呼んで照らす(seq は head が駆動し直されると 1 から)。`commit_share()` は `covered_due / flips`。`line()` は `(N frames; on M of F flips due)`、`too_few_samples()` は `M with a client commit (x %), N in all`。s9-sched も同じ道。赤: `the_client_commits_counted_are_on_the_flips_due`(`red/G4-2-due-coverage/`)。守りの試験 `the_due_flips_are_matched_within_their_instance` は赤なし(まとめて照らす形は書いていない。見直し手が道筋で確かめた)。G4-1 は作業者 AB の重複として飛ばした(J-2249)。
- **見直し**(束 G4): 通す。直しはない(J-2256)。

## 5. M5a の締めの作業者との重なり

- 作業者 AB(headless の A/B の形、主題、閾値の較正、6.1 のネストの e2e。judgment-log 37.1)は G4-1 を閉じた。AB の新しい試験 `an_overlay_redrawn_in_front_of_a_fullscreen_window_is_its_outputs_damage` は G1-4 で消えた `RedrawRequests::client_commits` を読んでいたので、統合で `State::take_client_commit` に合わせた(J-2259)。
- 作業者 FM(F2 の表の残り、F1 の残り、CP-M5a-3 の minor。judgment-log 37.2)は G4-4(E4-5)と G4-5(E4-3)を閉じた。FM の E3-2 は `TtyApp::render` を `render_asked` と `render_admitted` に分け、G1 の直しは隣の `render_due`、`presented`、`drive_for` にあるが、衝突なく入った。`headless_scheduler.rs` は AB と FM の両方が変え、統合で 1 つの `Pacer::step` にした(J-2258)。
- AB が記録した最初の A/B の stats の割合は G4-2 の前の数え方で測ったので、ADR-006 の追記「M5a の締めの AB」の 3 と m5a-s9 4 の注に注を足した(J-2261)。

## 6. 統合と門

当てた順は AB、FM、G1、G2、G4(どれも b30f920 の上の patch を `git apply --3way --binary`。judgment-log は外して当て、37 章を手で組んだ。番号は AB の J-2193–J-2203 をそのまま、FM は 37.2 の J-2204–J-2226、G1 は 37.3 の J-2227–J-2237、G2 は 37.4 の J-2238–J-2248、G4 は 37.5 の J-2249–J-2256、統合は 37.6 の J-2257–J-2265。J-2257)。衝突は `headless_scheduler.rs`(AB と FM。J-2258)、`gpu_tests/arbitration.rs` の頭と末尾(FM と G2)と文書(m5a-plan、architecture.md、m5a-s9。J-2260)で、どれも両方を残した。試しの作業木 `target/wt-m5a-close-integ` で組み、`fmt --check` と試験の features の clippy を通してから主の作業木に移した。

門(主の作業木、`target/m5a/close/integ/`。37.6 の J-2265): 試しの木 `target/wt-m5a-close-integ` で `cargo fmt --all --check` と試験の features の clippy(`-D warnings`)が通り、AB の layers の試験の赤(コンパイルの落ち)と合わせた後の `app::layers`、`app::render_starts`、`app::redraw` の 42 本を見た。主の作業木の `check.sh` は 1 回目で全部の段が通った(試験 4546、失敗 0、無視 17。b30f920 の 4527 に AB の 4、FM の 8、G1 の 3、G2 の 2、G4 の 2。fmt、clippy の 2 つの形、deps、forbidden、spdx、Smithay の写しの試験、patch の逆当て、shellcheck)。`check-cs.sh` は通った(C# 379)。`check-gpu.sh --tier full --no-fail-fast` は 1 回目で全部通った(GPU の試験 3993(飛ばし 23)、e2e 544(飛ばし 20)、重い e2e 10。揺れなし)。指紋は前後で変わらない(試験の runtime の外し 0)。GPU の回の前に `target/locks/no-gpu` と `s9-records-running` がなく、ユーザーの kokewm が走っていないことを確かめた。`headless_scheduler_ab` は回していない(J-2263)。門の後の変更は文書だけで、`check-forbidden.sh`、`check-spdx.sh`、`git diff --cached --check` を回し直した。

## 7. 後に回したものと開いた項

- **R(7.6)の直しの波へ**(minor。試験を先に。J-2262): G2-3(`test_outputs` も `follow_driven_colors` と同じ色の揃えを状態を変えずに使う。`colors_as_driven`。G2-2 の HDR の確かめもその値の上に移す。G2 の J-2246)、G3-1(組の枠がカーソルのタイルを描いたことを測る)、G3-2(`[scanout]` と `[cursor] plane` の実行中の切り替えと本物の `reload_config` の TTY の試験。J-2184 の文)、G3-3(`H-never-queued` の文と証、フリップ待ちの手放しの TTY の試験)、G4-3(`run_all` が `k0_next_step` の 1 を落ちにする。exit 3/4 の文)。どれも S9 の行の合否を変えない(J-2262)。
  - 注(2026-10-16、M5a の R の作業者 M5M。作業木 `target/wt-m5a-j2201-M5M`、dcdff68 の上。コミットは統合): 5 件とも試験を先に直した(赤は `target/m5a/j2201/red/M5M-*/`。判断は judgment-log 41.2 の J-2382–J-2398)。G4-4 と G4-5 は FM が閉じた重複のまま(上の表)。**G2-3**: `TtyApp::colors_as_driven`(状態を変えない。望み、`desired`、`shown` を HDR の駆動が見せる色に揃えた値)を切り出し、`follow_driven_colors` はそれを取り、`test_outputs` はその値から変更を足し、`refused_kept_off` と `plan`(G2-2 の HDR の段の確かめも)をその上で作る。赤(L3): `hdr_changes::output_test_after_a_rolled_back_switch_tests_the_head_in_sdr`(前は戻した DP-2 を `hdr: true`、XR30 で TEST した)。**G3-1**: `FakeScanout` の `QueuedPlanes` に描いた要素の id の列 `drawn`、組の枠の `Shown::cursor_tiles` はその中のカーソルの要素(試験だけの `OutputRenderState::cursor_element_id`)の数、`check_fault` は primary と overlay の故障で前のフレームの候補が `Rendering(Some(ScanoutFailed))` で描かれたこと(primary の候補は Smithay と同じく overlay が取ることがある: P24)、カーソルの故障で 1 回描いたことを見る。赤は写し(`target/wt-m5a-j2201-M5M-mut`)で、面に出さないカーソルの要素を落とす変異: 前の枠は通り、新しい枠は落ちる。**G3-2**: `gpu_tests::scanout` の 2 本(設定の dir で始め、`config reload` の答えで切り替える。スキャンアウト中の `direct` の切りで次のフレームは合成、前のバッファはフリップまで保持、不正な値は `refused` で今の値、鍵の省略は既定。overlay と `[cursor] plane` の切りと入りを 2 回)。赤は写しで、`drive_for` が `direct` だけを渡す変異。J-2184 の文を直した。**G3-3**: TTY の GPU の試験 `state_tables::a_head_let_go_while_its_flip_is_pending_keeps_its_holds_until_a_configuration_sets_its_crtc`、表の行 `H-never-queued` の文と証、H-E10 と H-E11 の証(m5a-tables 5.3 の注)。赤は写しで、フリップ待ちの手放しで保持を放す変異。**G4-3**: `run_one` は `k0_next_step` の失敗でその回を通さない(`|| passed=false`)。`k0_next_step` を S9a の手順書 5 の表に揃えた(戻した後の 4、124、137、101 は stop、何も変えずに止まった印は 4 のときだけ次へ、要約のない 1 は `stderr.log` に探りの理由の行があり `is still running` でなければ次へ、`still running` は stop)。赤: `tty_run_script::s9::a_probe_run_without_evidence_stops_the_runs_after_it`(本物の `run_one` と立て替えの探り。前は `started s9a-baseline` と `run_all 0`)と、改めた `the_summary_of_the_probe_run_follows_its_pass_line`。S9 の手順書 `target/m5a/s9/procedure.md` 1.0 の食い違いの表は、凍った被験体(d8eb21d)のスクリプトの話なので変えていない(被験体を作り直すときに消す)。
- **作業者の残したもの**: J-2236 の原因(窓の開くフレームのシーンの準備)は確かめていない。負荷の下で定常のフレームにも 1 refresh 近い sample が出るなら、`a_warm_head_starts_its_frames_as_planned_and_its_stats_tell_it` は揺れうる。断りの後の断り以外の TEST の失敗の試験はない(J-2241)。G4-1 の仕分けの別の手段(callback から離した周期の commit と位相の記録、「悪くならない」の判定)は、S9-2 の実機の回で予測なしの位相が AB の形と違うときに考え直す(J-2249)。
- **S9 の門**: `headless_scheduler_ab` の取りこぼしの判定 (iii) の落ち(J-2201)は CP-M5a-4 と別の開いた項で、S9 の前に T の持ち主が決め、session の主題で回し直す(J-2263)。
  - 注(2026-10-16、コミット「M5a J-2201」): 決めた(作業者 TJ。judgment-log 41.1)。A/B は session の主題で 2 回とも通った。残るのは S9 の被験体をこのコミットで作り直し、`--tier s9`(か A/B)を回し直して `target/m5a/s9/gate-<ID>.txt`、`pacman-q-<ID>.txt` と手順書の build の段落を書き直すこと。5 件の minor(上)も同じコミットで入り、7 章のこの表で後に回したものは残っていない。
- **Codex の見直し**: この直しの差分(G1、G2、G4)と M5a の締めの作業者 AB、FM の差分は Codex に見せていない(作業と統合の指示が Codex とほかのモデルを禁じる)。CP-M5a-R の見直しに含める。作業者 TJ(J-2201)と M5M(5 件の minor)の差分も同じ(Codex に見せていない。CP-M5a-R に含める)。
