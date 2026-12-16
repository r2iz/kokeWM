# CP-M4-1 の Codex の見直し(記録)

- ステータス: 記録(2026-10-11、直しの波の統合の時点)。束 H1–H3 の見直し、仕分け、直しの波(H1、H2、H3 の 3 つの束)、統合(M4 の波 2 と一緒に、7d702ec の上)と門まで。
- 範囲: ブランチ `m3` の d16e787..7d702ec(M4 の波 1: G0、G1、G5、N1、N2、V1–V6 の型、V7 の部分 1)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m4-1/H<n>.md`、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m4/cp1-fix/red/<ID>/`)、patch(`target/m4/cp1-fix/H<n>.patch`)、門のログ(`target/m4/cp1-fix/H<n>-logs/`)。
- 判断: `docs/design/judgment-log.md` の 21 章(H1 は J-762–J-769、H2 は J-770–J-776、H3 は J-777–J-780、統合は J-887 から)。H3-2 の直しは 22 章(J-915 から)。
- 追記(2026-10-11、CP-M4-2 の直しの波): 後に回した H3-2 を、ユーザーの goal の下で、Codex の答えの推す向き(束の `Place` を写しの世界に当ててから群の移りを出す。仕分けの (a) の中身を、トレイトなしで)で直した(作業者 H32。J-915)。仕分けの推した (b) は、大きさの変わる `Place` が commit まで待つ間に移りを当てるので元の出力の群を選び、直らない(J-923)。3 章の H3 の結果の表と 5 章を書き換えた。赤は `target/m4/cp2-fix/red/H3-2/`、patch は `target/m4/cp2-fix/H32.patch`、門のログは `target/m4/cp2-fix/H32-logs/`(どれも git の外)。
- 略: `core/` = `crates/kokewm-core/src/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: H1–H3 の 3 つの束。3 つとも終了コード 0 で、1 回で完了した。回し直しはない。Codex は読むだけで、ビルド、試験、GPU の操作は何もしていない。
- **指摘**: Codex は 10 件(critical 0、major 8、minor 2)。仕分けの後は major 5、minor 5。判定は 10 件とも確か(重複と取り下げはない)。
- **確かな major**(5 件): H1-1(生成した直後のミップを読む道を L3 が通らない)、H2-1(予算を下げた後の超過が続く)、H2-2(記録に失敗した層の描画を sample する描画が残る)、H3-1(Bézier の端の傾き)、H3-2(束の Place と群の削除)。**4 件を直した**(H1-1、H2-1、H2-2、H3-1)。H3-2 はユーザーの判断((a) か (b))が要るので直さずに後に回し、CP-M4-2 の直しの波で直した(追記。J-915)。
- **minor**(5 件): H1-2、H2-3、H3-3、H3-4、H3-5。安い minor の波は回さず、後に回した(5 章)。
- **今の製品で表に出ていたもの**: なし。koke-anim の使い手、層の描画の使い手、束を当てる配線は波 1 の時点ではまだなく、どれも N3、N4、G6、V の配線で表に出る欠陥だった。H3-2 は同じ統合で入った波 2 の V の配線(`app::policy` の `declare_groups`)で、段 2 のホストが同じ束で窓を別の出力へ置き、元の群を消したときに届きうる(J-893)。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| H1 | G0、G1(koke-gpu の共有のレイアウト、push、binding 1、ミップと `generate_mips`、`LinearMipmap` の sampler) | gpt-6.1-sol、fast、medium | 176,739 | 0 / 2 / 0 | 0 / 1 / 1 | 2 / 0 / 0 / 0 |
| H2 | G5(koke-resource の `SizeClassPool`、koke-render の offscreen のプールと待ちの層の描画、vk_smithay の保持) | gpt-6.1-sol、medium | 154,726 | 0 / 3 / 0 | 0 / 2 / 1 | 3 / 0 / 0 / 0 |
| H3 | N1、N2(koke-anim)、V1–V6 の型(koke-policy の `bundle`、`groups`)、V7 の部分 1(C# の `WorldReplica`) | gpt-6.1-sol、medium | 177,774 | 0 / 3 / 2 | 0 / 2 / 3 | 5 / 0 / 0 / 0 |
| 計 | — | — | 509,239 | 0 / 8 / 2 | 0 / 5 / 5 | 10 / 0 / 0 / 0 |

## 2. 仕分けの規則

CP-M3-1b の記録(`docs/design/cp-m3-1b-review.md`)の 2 章と同じ。どの指摘も 7d702ec の `git show` で確かめた。計画が意図して後に回したもの(ADR-014 の追記 M4 の 11 と m4-plan 3 の 16、PR-11 の LOD と異方性の見た目のゴールデン)と、判断の記録に開いた項として載っているもの(J-720、J-721、submit ごとの入力の保持への移し)は、指摘に数えない。数値の主張(H3-5)は IEEE の double で計算し直した。

## 3. 各束の仕分けの表

仕分けの表をそのまま写し、その後に直しの結果を書く。

### 3.1 H1(G0、G1)

仕分けの注: Codex(gpt-6.1-sol、medium、fast)は終了コード 0 で、major 2 件を出した。どちらも G1 の試験の不足で、今のコードの欠陥ではない。読むだけで、ビルド、試験、GPU はない。stderr の MCP の転送の誤りは結果に響かない。2 件とも 7d702ec で確かめた。1 は major のまま。2 は minor に下げた: ADR-014 の追記 M4 の 11 と m4-plan 3 の 16 と sampler の行(PR-11)が、LOD と異方性の見た目のゴールデンをミップの内容の試験から分けて後に回している。足りないのは sampler の設定(ADR の 8)の L0 だけ。Codex が健全とした所(push 256 B、`spirv_iface`、src_access NONE の WAR、ミップの状態は成功だけで確定)にも同意し、`mip_end` の barrier(src BLIT、access NONE / TRANSFER_WRITE → Sampled の stage、access、layout)が正しいことも確かめた。

| ID | Codex | 判定 | 重さ | 要点 | 直し方 |
|---|---|---|---|---|---|
| H1-1 | major | 確か | major(据え置き) | sampler 試験は generate_mips の直後に copy_level_to_host を呼ぶ。このため画像全体が CopySrc に移ってから Sampled に戻り、生成直後に追加の barrier なしで読む経路(縮図が使う経路)を L3 で一度も通らない。a_generated_chain_is_sampled_after_its_submission のコメントは描画を試すように読めるが、確かめているのは状態だけ。mip_end の barrier そのものは正しく、L0 で検査済み。 | 先に試験を直す: level 3 の読み戻しを描画の後へ移す。sampled 試験に、次の submit での LinearMipmap の描画と画素の照合(128±1)を足す。複製した木で mip_end を壊し、検出できることを確かめる(capped.sh)。直すのは mips.rs だけ。 |
| H1-2 | major | 確か | minor(下げた) | 64→8 は LOD がちょうど 3 なので、mipmap の LINEAR と NEAREST を区別できず、異方性の有無も見えない。ADR 8 の sampler の設定を確かめる L0 試験がない。ただし、LOD と異方性の見た目のゴールデンは、計画(PR-11)で縮図に分けて後に回してある。 | pipeline.rs に純粋な sampler_info(filter, limit) を作り、L0 試験 mip_sampler_matches_the_contract を先に書く(limit 1/8/16/32、Nearest と Linear の max_lod 0 も含める)。非整数の LOD と縦横で異なる縮小の描画は PR-11 に入れる。 |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| H1-1 | **直した**(試験だけ。製品のコードは変えていない)。`the_mip_sampler_reads_the_level_of_the_scale` は level 3 の読み戻しを両方の描画と写しの後に移し、`LinearMipmap` の描画が `generate_mips` の直後の鎖を同じ submit で barrier を足さずに読む。`a_generated_chain_is_sampled_after_its_submission` は状態を見た後、生成の fence を待たない次の submit で鎖を 8×8 に描き、全部のバイトが 128 ±1 かを見る(J-762)。ADR-014 に日付つきの追記(J-765)。見直しで、新しい doc comment の validation の言い過ぎを直した(J-768) | 赤は製品のコードを壊す変異で取った(J-763)。写しの木で `mip_end` を 4 通りに壊すと、M3(dst_access NONE)と M4(最後の level の barrier が BLIT で TRANSFER_READ を待つ)は新しい同じ submit の試験だけが SYNC-HAZARD-READ-AFTER-WRITE で落とし、古い順の 2 本は通った。M1 は 4 本とも、M2 は新しい次の submit の試験が落とした。CoreAndSync は submit をまたぐ道で M3 と M4 を報告しない(J-764) |
| H1-2 | 後に回した(5 章) | — |

### 3.2 H2(G5)

仕分けの注: Codex は終了コード 0 で完走した(gpt-6.1-sol、154,726 トークン、再試行なし)。major 3 件、critical 0 件。3 件とも 7d702ec のコミット済みのコードで確かめた。1 は確か(major のまま)。2 は確か(major のまま)で、Codex の指摘より広い。失敗した A 自身の持ち主にも、A が記録されたのか落とされたのかを見分ける手段がない。3 も確か。ただし実装は正しく、試験の検出力の穴なので minor に下げた。参考: kokewm-core の製品の道はまだ queue_layer_draw / layer_view を呼んでいない(gpu_tests だけ)。そのため 2 は今の製品では起きないが、koke-render の pub の API(Renderer::draw_layer)と ADR-003 の規則の穴であり、G5 を層の描画へつなぐ前に直す必要がある。

| ID | Codex | 判定 | 重さ | 要点 | 場所 | 直し(テストが先) |
|---|---|---|---|---|---|---|
| H2-1 | major | 確か | major | 予算を下げた後、返しから戻った画像を maintain が予算を見ずに空きへ入れる。lease の空きの再利用も予算を見ないので、予算 0 でも同じ鍵を借りられ、超過が続く(ADR-005 の追記の 4 が認めるのは、借りと返しの途中による一時的な超過だけ) | koke-resource/src/pool.rs:282, :309-345, :359 | 赤: tests/pool.rs の a_lower_budget_holds_once_the_returns_complete(借りの最中と返しの途中で下げる → 完了後の maintain で予算内に戻る → 同じ鍵で OverBudget)と、proptest に SetBudget を足す。直し: maintain の最後で `while total > budget && release_oldest_idle() {}`。ADR-005 の追記の 4 に一文足す |
| H2-2 | major | 確か | major | 記録に失敗した層の描画 A だけを外すので、A を sample する B と C が残り、次の submit で未定義または古い A の画素を読む。is_draw_pending が false でも記録と破棄を区別できず、A の持ち主も B の持ち主も気づけない(製品の道はまだ未配線だが pub の API) | koke-render/src/offscreen.rs:137-152(:146)、renderer.rs:522、ADR-003 :155, :222 | 赤: offscreen.rs の tests に A←B←C と独立した D を置き、A の失敗で B と C が落ち、D が残り、次の記録が [d] だけになることを確かめる試験を足す。直し: remove(i) を推移的な invalidate_draw にする。落とした id を持ち主に知らせる形(誤りに dropped を添える等)は判断として記録する。ADR-003 と文書を直す |
| H2-3 | major | 確か | minor(下げた) | Capture と Flush の分岐の後の確認が show() の後にあり、show のフレームが pending を代わりに記録するため、capture-only や flush が記録しなかった場合を検出できない。実装は正しく、試験の穴にとどまる | koke-render/tests/gpu_tests/offscreen.rs:173-182 | show() の前に、is_draw_pending == false、pending_draw == None、flush_uploads が None であることを確かめる。赤の確認は写しで変異を入れて行う |

Codex が既知の先送りとして挙げたもの(J-720: 置き換えた待ちの描画の入力を今放すか、J-721: flush と capture の層の描画に pending_waits を当てるか、submit ごとの入力の保持への移しと終了時の扱い)は、判断記録に開いた項として載っているので、所見には数えない。どれも G5 を層の描画へつなぐ前に片づける。

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| H2-1 | **直した**。`SizeClassPool::maintain` の終わりで `while self.total() > self.budget && self.release_oldest_idle() {}`。返しの途中は完了の前に放さない(今の条件のまま)。これで「予算を越えている間は空きがない」が成り立ち、`take_idle` は使い回せず、借りは `make_room` の `OverBudget` になる(J-770)。proptest の不変条件を 3 つにした(J-771)。ADR-005 の追記「M4 の G5 の汎用の部分」の 4(日付つき)、`set_budget` と `PoolStats.budget` の文書、architecture.md。見直しで、koke-render と kokewm-core の `maintain_offscreen`、`OffscreenPool::maintain` の文書を合わせた(J-776) | L0 `a_lower_budget_holds_once_the_returns_complete`(借りの途中、返しの途中で下げる)。proptest に `SetBudget` を足し、見つけた種を `tests/pool.proptest-regressions` に残した。赤は `target/m4/cp1-fix/red/H2-1/` |
| H2-2 | **直した**。`PendingLayers::record` の `remove(i)` を `drop_with_samplers(i)` にし、落とした描画の描き先を直接か間接に sample する描画も落とす。関係は `order()` と同じ `samples_texture`(J-773)。落とした描画を持ち主に知らせる口は作らず、文書と ADR-003 に「依存する描画も落ちる。`is_draw_pending` の false は記録を意味しない」と書き、G6 に回した(J-772)。取り消した描画を sample する描画は今のまま(J-774)。見直しで `take_submitted_inputs` の文書を合わせた(J-776) | L0 `a_failed_draw_takes_the_draws_that_sample_it_with_it`(c → b → a の鎖と独立の d。a だけ失敗させると、a、b、c が待ちでなく、次の記録は d だけ)。赤は `target/m4/cp1-fix/red/H2-2/` |
| H2-3 | 後に回した(5 章) | — |

判断の記録の J-699(予算に当たったとき)と J-713(依る層の記録の順)は、「変更の記録」の行で改めた。

### 3.3 H3(N1、N2、V の型、V7 の部分 1)

仕分けの注: Codex は exit 0 で終了し(1 回目、gpt-6.1-sol、effort medium、read-only)、H3.md(10,626 B)に major 3 件と minor 2 件を出した。5 件ともコミット 7d702ec の git show で確かめた。koke-anim を使うクレートは、このコミットにはまだ無い(koke-anim の外から Anim や Spring の velocity を呼ぶ箇所は無い)。Bundle をアプリが当てる配線もまだ無い。そのため 1、3、5 は今は表に出ない欠陥で、N3/N4 の配線と同時に表に出る。2 は V の配線(波 2)で表に出る。4 は kokeWM が実際には送らない入力での、Rust と C# の振る舞いの差。数値の主張は Python の IEEE double で再計算した。(1e308,1e308,1e308) は under で decay 0、(1,2e8,1) は slow が 0 になる。さらに Codex が書いていない (1e-200,1e-200,1e-200) で slow が NaN になることも確かめた。

| ID | Codex | 判定 | 重さ | 要点 | 直し方(要約) | 利用者の判断 |
|---|---|---|---|---|---|---|
| H3-1 | major | 確か | major(据え置き) | Bézier の端点で dx=dy=0 のとき傾きを 0 にする。ease-out (0,0,0.58,1) や (0,0,1,1) で、retarget の直後に速度が跳ぶ(例: 1 が 2 になる)。velocity も同じ誤りを使い、生成器が x1>=0.05 なので試験では見えない | 先に赤のテスト: curve.rs で端点の極限の傾き、anim.rs で x1 の範囲を 0 まで広げ、retarget の後の sample の差分と前の速度が合うことを見る。そのあと slope の s=0 と s=1 を、制御点の最初の非零の差から求める | 不要 |
| H3-2 | major | 確か | major(据え置き) | bundle::check は Place を staged に当てない。そのため groups::moves は、消えた群の窓の行き先を束の前の出力で選ぶ。別の出力への Place と元の群の削除が同じ束にあると、窓は移り先の出力にいて元の出力の群に入り、見えなくなる(7.5 に反する。配線はまだで、今は表に出ない) | (a) StagedWorld トレイトを渡す、(b) 推す案: GroupMove::Window の行き先を「当てた後の出力の今の群」にして app が決める。bundle.rs で、別の出力への Place と群の削除を両方の順で試す赤のテストを書く | 要: (a) と (b) のどちらにするか |
| H3-3 | major | 確か | minor(下げた) | circle の Point の水平や垂直の移動で、velocity(start) の 0 の成分が 0·∞=NaN になる。出るのは u=0 の 1 点だけで、∞ は doc の約束どおり。retarget は ZERO にするので sample には入らない。使い手もまだいない | anim.rs に水平、垂直、0 の移動のテストを足し、along を成分ごとに 0 に保つ。N3/N4 の前に入れる | 不要 |
| H3-4 | minor | 確か | minor | C# の WorldReplica の Full には検査がなく、resync も解く。Delta の検査も一部だけ(OutputInfo、GroupDecl、Home、enum 0 を見ない)。kokeWM は実際には送らないので、差は fixture の上だけ | Full と Delta に Rust と同じ構造の検査を足す。壊れた Full は Resync か Dropped にして前の世界を保つ。wire の見本を足す。Effect 0 と ActivationSource 0 は例外として残す | 不要 |
| H3-5 | minor | 確か | minor | sqrt(k·m) が overflow すると減衰しないばねになり、1e308 では 3600 s 揺れる。Codex が書いていない 1e-200 の underflow では、slow=NaN で sample が NaN になる。過減衰の slow=0 は物理としても動かないのと変わらない | k/m、c/m で正規化し、slow=w0/(zeta+root) とする。派生した係数を検査し、SpringError で断る。spring.rs の試験を足し、契約の文言をそろえる | 不要 |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| H3-1 | **直した**。`CubicBezier` に非公開の `direction(s)` を足し、s = 0 と s = 1 で x′ と y′ がどちらも 0 なら、その端から数えて長さのある最初の制御多角形の辺の向きを使う。辺は足すと (1, 1) なので全部 0 にはならない。`slope` は前のとおり dy / dx(垂直なら無限)。`Anim::retarget` の始めの傾きと u = 0 の `velocity` も、anim.rs を変えずに正しくなる。内側の尖点((1, 1, 0, 0) の s = 0.5 など)は 0 のままで、doc に限りとして書いた(J-777) | L0 `a_bezier_with_a_control_on_its_end_takes_the_limit_slope_there`(curve.rs)と proptest `a_retarget_keeps_the_sampled_velocity`(anim.rs。生成器は J-778)。`finite_start_curves` と `smooth_curves` の x1 を [0, 1) に広げ、垂直な始まりは除いた(J-779)。赤は ease-out で −7362 対 0(`target/m4/cp1-fix/red/H3-1/red-final.log`)。PROPTEST_CASES = 20000 を 3 回と 1,000,000 の soak で通った |
| H3-2 | **直した**(2026-10-11、CP-M4-2 の直しの波。J-893 で後に回したもの)。`bundle::check` は照らした `Place` を写しの世界に当て(矩形、出力、home を外す)、`groups::moves` は束の後の出力で行き先を決める。出力は新しい `groups::output_of`(いちばん重なる出力、同じなら後の出力。wm と SDK と同じ規則)。`GroupMove` と app の結線は変えていない(J-915)。写しの矩形は照らした後の `Place` の矩形(J-916) | L0 `a_window_placed_away_from_a_group_declared_away_goes_where_it_is_placed`(bundle.rs。`Place` と群の削除を両方の順で)、`a_window_placed_past_the_outputs_goes_where_the_check_keeps_it`(照らして寄せた矩形を使う。前から緑の守り)、`a_window_is_on_the_output_it_overlaps_most`(groups.rs。赤はコンパイルの誤り)。L2 `a_window_placed_on_another_output_as_its_group_goes_is_shown_there`(tier2.rs。2 つの出力、大きさの変わる `Place` と群の削除の束)。赤は L0 で窓の群が 11 対 20、L2 で 2 対 3、L2 の群の照合を外した試しで commit の後の窓が見えない([false]。`target/m4/cp2-fix/red/H3-2/`) |
| H3-3、H3-4、H3-5 | 後に回した(5 章) | — |

## 4. 統合と門

- **当てた順**: H1、H2、H3、VW、GO、FX、OV(`git apply --3way --binary`。7d702ec の上)。CP-M4-1 の直しの 3 つの束はどれも衝突なしで当たった。判断の番号は束ごとにずらして付け直した(J-887)。
- **門**: 統合の門は M4 の波 2 と一緒に回した(数は統合のコミットの文と judgment-log 21 章の統合の項)。作業木の深さで落ちた portal の logind の試験(dbus のソケットの道の長さ。J-767、J-775、J-780、J-820)は、主の checkout の `scripts/check.sh` で回った。

## 5. 後に回したものと開いた項

| ID | 重さ | 回した先 | 理由 |
|---|---|---|---|
| H3-2 | major | (済み)CP-M4-2 の直しの波で、Codex の答えの推す向き(束の `Place` を写しに当てる。(a) の中身をトレイトなしで)を入れた(追記。J-915、J-923)。段 2 のホストが避ける組み合わせはもうない | ユーザーの判断が要るとして後に回した(J-893)。波 2 の V の配線で、`declare_groups` が束の前の世界で群の移りを決めるので、表に出うるようになっていた |
| H1-2 | minor | G6 / E9 の縮図(PR-11)の前に、`sampler_info` の L0 | 見た目のゴールデンは計画どおり後。足りないのは設定の L0 だけ |
| H2-3 | minor | G6 で層の描画を結ぶとき | 実装は正しく、試験の検出力の穴 |
| H3-3 | minor | N4 と E5 で koke-anim の `velocity` を使う前 | u = 0 の 1 点だけで、retarget は 0 にする |
| H3-4 | minor | V8(段 2 の適合の組と互換の行列) | kokeWM が送らない入力での C# と Rust の差 |
| H3-5 | minor | E1–E4 で config.toml のばねを読む前 | 極端な値でだけ起き、設定の検査の前に入れる |

ほかの開いた項: 落とした層の描画を持ち主に知らせる口(J-772、G6)、取り消した描画を sample する描画(J-774、G6)、Bézier の内側の尖点の傾き(J-777)、CoreAndSync が submit をまたぐ同期の誤りを報告しないこと(J-764。記録だけ)、作業木の深い道で portal の試験の dbus のソケットが長すぎること(sandbox の根を短くする作業は別に立てうる)。
