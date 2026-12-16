# CP-M4-2 の Codex の見直し(記録)

- ステータス: 記録(2026-10-11、直しの波の統合の時点)。束 K1–K4 の見直し、仕分け、直しの波(K1、K2、K3、K4 の 4 つの束と、CP-M4-1 で後に回した H3-2)、統合(M4 の波 3 と一緒に、779cace の上)と門まで。
- 範囲: ブランチ `m3` の 7d702ec..779cace(M4 の波 2 と CP-M4-1 の直し: G2、G3、G7、G8、N3、N5、V1–V3 と V6 の app の結線、V4 → V5、V7 の部分 2)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m4-2/K<n>.md`、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m4/cp2-fix/red/<ID>/`)、patch(`target/m4/cp2-fix/K<n>.patch`、`H32.patch`)、門のログ(`target/m4/cp2-fix/K<n>-logs/`、`H32-logs/`)。
- 判断: `docs/design/judgment-log.md` の 22 章(K1 は J-895–J-897、K2 は J-898–J-904、K3 は J-905–J-909、K4 は J-910–J-914、H3-2 は J-915–J-924、統合は J-1034 から)。
- 略: `core/` = `crates/kokewm-core/src/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: K1–K4 の 4 つの束。4 つとも終了コード 0 で、1 回で完了した。回し直しはない。Codex は読むだけで、ビルド、試験、GPU の操作は何もしていない。
- **指摘**: Codex は 17 件(critical 0、major 14、minor 3)と、K1 の付記 1 件(番号なし。K1-4 として数えた)。仕分けの後は major 8、minor 10。判定は 16 件が確か、2 件が重複(K2-3 は J-865、K4-5 は CP-M4-1 の H3-2)。取り下げはない。
- **確かな major**(6 件。重複の 2 件を除く): K1-1(射影の逆の特異の判定が平行移動に依る)、K2-1(retarget と即時の変化が S より前の目標の見え方を変える)、K3-03(概観を開いてもポインタの grab が残る)、K4-1(別の出力へのスナップで窓が元の群に残って隠れる)、K4-2(モニタの再接続で見せていた workspace が戻らない)、K4-3(DefaultPolicy が OVERVIEW と SWITCHER の選びを断る)。**6 件とも直した**。重複の 2 件も、同じ統合で閉じた(K2-3 は作業者 E の J-865 の直し(J-1010)、K4-5 は H3-2 の直し(J-915))。
- **minor**(10 件): K1-2、K1-3、K1-4、K2-2、K3-01、K3-02、K3-04、K3-05、K4-4、K4-6。安い minor の波は回さず、後に回した(5 章)。
- **今の製品で表に出ていたもの**: K4-2(Default のポリシーの段 2 で、抜いたモニタを挿し直すと、見せていた workspace の窓が隠れたまま)と K4-1(2 つの出力で、別の出力のスナップの区域へ落とすと窓が隠れる)。ほかは、波 3 の結線(遷移の既定を WF の値にする、概観を開くバインド、重い効果の使い手)の前には届かない形だった。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| K1 | G2、G3(koke-geom の射影、koke-render の面と形の操作、CPU の参照、plan) | gpt-6.1-sol、medium | 171,841 | 0 / 2 / 1(と付記 1) | 0 / 1 / 3 | 4 / 0 / 0 / 0 |
| K2 | N3(fx の駆動と恒等の規則、koke-anim の使い方) | gpt-6.1-sol、fast、medium | 129,933 | 0 / 3 / 0 | 0 / 2 / 1 | 2 / 0 / 0 / 1 |
| K3 | N5、G7、G8(概観のモード、予算の見張り、試用の印) | gpt-6.1-sol、medium | 159,365 | 0 / 4 / 1 | 0 / 1 / 4 | 5 / 0 / 0 / 0 |
| K4 | V1–V3、V6 の app の結線、V4 → V5、V7 の部分 2(スナップ、束、群、ポリシー、C# の SDK) | gpt-6.1-sol、medium | 208,833 | 0 / 5 / 1 | 0 / 4 / 2 | 5 / 0 / 0 / 1 |
| 計 | — | — | 669,972 | 0 / 14 / 3(と付記 1) | 0 / 8 / 10 | 16 / 0 / 0 / 2 |

## 2. 仕分けの規則

CP-M3-1b の記録(`docs/design/cp-m3-1b-review.md`)の 2 章と同じ。どの指摘も 779cace の `git show` で確かめた。計画が意図して後の波に回したもの(概観の選び、重い効果の使い手、提示の知らせ、パスの効果への帰属)と、判断の記録に開いた項として載っているもの(J-865)は、新しい指摘に数えず、重複とした。数値の主張(K1-1、K1-2、K2-1)は python で計算し直した。

## 3. 各束の仕分けの表

仕分けの表をそのまま写し、その後に直しの結果を書く。

### 3.1 K1(G2、G3)

仕分けの注: Codex は正常に終わった(exit 0、gpt-6.1-sol、effort medium、171,841 tokens、再試行なし)。major 2 件、minor 1 件、critical 0 件。ついでに、compare.rs の EDGED の doc comment がコードと食い違うことも指摘したので、K1-4 として載せた。どの主張も、ビルドせずに git show(779cace)と python の数値の検算で確かめた。docs/design/cp-m4-1-review.md の項の繰り返しはない。重さは 1 つだけ変えた: K1-2 を major から minor に下げた。

| ID | Codex | 重さ | 判定 | 要旨 | 場所 | 直し方 |
|---|---|---|---|---|---|---|
| K1-1 | major | major | 確か | `Homography::inverse` の特異判定の基準 scale³ に平行移動の成分が入るため、同じ縮小率でも位置によって逆行列が None になる。4K で中心 (3600,1000) の 0.1 倍は det 0.01 ≤ 0.034 で None、(1000,1000) では成功する。8K の 0.2 倍も None。CPU 参照は背景だけを描き、`fraction_at` も None を返す。GPU の本番経路は影響を受けない | koke-geom/src/projective.rs:203、reference/frame.rs:249、ops.rs:473 | 先に赤の試験を書く。(1) projective.rs: 0.1 倍の縮小を複数の中心で逆変換し、往復で元の点に戻る。(2) ops.rs: `fraction_at` ≈ (0.5,0.5)。(3) 参照フレーム: 面の中央が背景でない。直し方は、各列を最大の絶対値で割ってから det を取り、\|det\| ≤ 1e-12 なら特異とする(列が全部 0 なら None)。既存の flat と tilted(π/2) の試験はそのまま通ることを python で確かめた |
| K1-2 | major | minor(下げた) | 確か | 枠の幅が短辺のちょうど半分だと内側の矩形の大きさが 0 になる。シェーダは `<=` で外側だけを使うが、CPU は `from_edges` の失敗しか見ないので、内側の線上で被覆が 0.5 になる(GPU は 1)。等号でしか起きず、ずれるのはテストの参照側だけなので minor に下げた | reference/shapes.rs:102、shaders/sdf.frag:61 | `inner_rect.is_empty()` なら `outer` を返す。試験は (10.5,3.5)、幅 2.9/3.0/3.1 の三通り |
| K1-3 | minor | minor | 確か | 有限性の検査は f64 で行うが、push と clip は検査のない `as f32` で変換する。1e40·I は除算すると恒等写像なので検査を通るが、gl_Position には ±inf が渡る。クライアントから届く経路は見つからなかった | plan.rs:1225、1271、1374 | 行列を正の定数(成分の絶対値の最大)で割ってから homogeneous と clip を計算する。f32 にした後で全ての値の有限性を検査し、だめなら draw を落とす。試験は 1e40·I の面 |
| K1-4 | 付記(番号なし) | minor | 確か | `Tolerance::EDGED` の doc は「内側は ±1、縁は ±2」だが、実装はどの画素にも ±2 を 0.1% まで許す(J-842/J-843 で採用済みの仕様) | reference/compare.rs:43 | doc だけを「全画素で ±2、±2 の画素は全体の 0.1% まで(J-842/J-843)」に直す |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| K1-1 | **直した**。`Homography::inverse` は有限性の検査の後、各列をその最大の絶対値で割り(全部 0 の列は None)、正規化した \|det\| ≤ 1e-12 を特異とする。逆の有限性の検査は前のまま。逆になるかは平行移動に依らなくなり、CPU の参照の `draw_plane` と `PlanePlace::fraction_at` は、原点から遠い点のまわりに縮めた面を GPU と同じく描き、当てる(J-895)。`Affine2::inverse` は線形の部分の det だけを見るので変えていない(J-896)。ADR-027 の追記 G2 と G3 の 4、architecture.md の koke-geom の行 | L0 `a_small_scaling_far_from_the_origin_has_an_inverse`(projective.rs。中心 (0,0)、(1000,1000)、(3600,1000)、(7000,4000) で往復し、`Affine2::inverse` も)、`a_plane_shrunk_far_from_the_origin_still_tells_its_fraction`(ops.rs)、`a_plane_shrunk_far_from_the_origin_draws`(reference/frame.rs。3840x1100 の枠で部分の encode、J-897)。赤は (3600,1000) での失敗と、参照の画素 [0,0,0,0](`target/m4/cp2-fix/red/K1-1/`) |
| K1-2、K1-3、K1-4 | 後に回した(5 章) | — |

### 3.2 K2(N3)

仕分けの注: Codex(gpt-6.1-sol、medium、fast)は exit 0 で 1 回で完走した(129,933 tokens、再試行なし)。stderr の rmcp の転送の誤り(127.0.0.1:42069/mcp)は結果に響かない。読むだけの実行で、ビルドも試験もしていない。HEAD 779cace も確かめた。Codex の判定は critical 0、major 3。仕分けの後は major 1、minor 1、重複 1(J-865)。3 件とも 'git show 779cace:<path>' で確かめた。1 は確か。ADR-006 決定 8 は「S より前の目標の sample は前の状態を見る」と明記するが、fx.rs:218-251 は遷移を置き換える(即時変更では消す)。Anim::sample(anim.rs:46)は始まりより前に `from`(S での値)を返すので、Codex の数値例(期待 115/300、実際 120/300)をコードでたどれた。2 も確か。fx.rs:192-193 は最新状態の is_settled() で網を省き、fx.rs:283-284 は放して静止した網を advance ですぐ捨てる。Wobbly::sample(wobbly.rs:327)は保持している 62 状態を補うのに、その前に捨てている。このため出力の描く順で見え方が変わり、決定 7 と fx の doc の「順に依らない」に反する。ただし、静止の判定(0.25 物理 px、1 px/s)の直前の状態どうしの差なので、ずれは 1 物理 px ほどで、遅い方の出力の 1 フレームに限られる。止まったままになることも漏れもないので minor に下げた。3 は judgment-log の J-865(開いた項。「E1–E4 で既定を WF の値にする前に直す」)とまったく同じ欠陥なので、重複とした。今の製品は既定が即時(J-847)で、E5 も未配線なので届かない。docs/design/cp-m4-1-review.md の H1–H3 に重なるものはない(H3-1/H3-3 は koke-anim の傾きと速度の話で、別の欠陥)。

| ID | Codex | 判定 | 重さ | 要点 | 場所 | 直し方(試験が先) | ユーザーの判断 |
|---|---|---|---|---|---|---|---|
| K2-1 | major | 確か | major(据え置き) | retarget と即時変更が窓の遷移を 1 つだけ置き換える(即時は消す)。S より前の目標を描く出力も新しい遷移を見る。例:+120 を描いた後、+110 で hide すると、+115 の alpha は 115/300 のはずが 120/300 になる。即時の hide では遅い方の出力で 1 フレーム早く消える。ADR-006 決定 8 の「S より前は前の状態」に反する | kokewm-core/src/fx.rs:218-251, :185-210、koke-anim/src/anim.rs:46 | 赤:fx/tests.rs に retarget_keeps_the_old_look_before_its_effective_time と、AT_ONCE 版(vanishing と alpha を見る)。直し:遷移を、適用時刻つきの区切りの列(Animated / Fixed)にする。sample と vanishing は target 以前の最新の区切りを引く。即時も区切りとして積む。回収は S − MAX_SIM_ADVANCE。Jump は全部捨てる。ADR-006 の追記 N3 の 3 に一文足す | 不要 |
| K2-2 | major | 確か | minor(下げた) | wobbly の網を最新状態の is_settled() で省き、静止したら advance ですぐ捨てる。このため T を挟む目標の見え方が出力の描く順で変わる(決定 7 と doc に反する)。差は静止の判定の直前の状態どうしで、約 1 物理 px が 1 フレーム。漏れも止まりもない | kokewm-core/src/fx.rs:192-197, :283-284、koke-anim/src/wobbly.rs:305-345 | 赤:同じ手順の Fx を 2 つ作り、T の前後を A→B と B→A で描いて、VisualState と needs_frame が一致するかを見る試験(fx/tests.rs)。直し:Wobbly::rests_at(t)(保持の網が正確に休止かを答える純粋な口)を足す。mesh と moving はそれで決める。retain は grabbed か、!rests_at(S − MAX_SIM_ADVANCE) のときに残す。K2-1 と同じ直しの波で直す | 不要 |
| K2-3 | major | 重複(J-865) | major | Skipped(Unchanged)の後の animating が通常の Damage になる。flip 待ちのない VblankClock が同じ目標ですぐ描き直し、CPU が空回りする(決定 7 に合わない)。judgment-log の J-865 の開いた項とまったく同じ。今の製品は既定が即時(J-847)なので届かない | app/frame_callbacks.rs:241-256、app/tty.rs:1325-1333、app/headless.rs:665、koke-timing/src/vblank.rs:121-140 | 新しい直しは足さない。J-865 のとおり、E1–E4 で既定を WF の値にする前に直す。そのとき、L0(VblankClock の「次の vblank の求め」)と L2(ManualClock を固定し、Skipped の後に同じ目標で描き直さない)を先に赤にする | 不要 |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| K2-1 | **直した**。窓の `Transition` は区切りの短い列(`VecDeque<Step>`。各区切りは効いた sim の時刻 S、見せるか隠すか、`Motion::{Animated, AtOnce}`)。`sample` と `vanishing` は目標以前の最新の区切りを引き、retarget と即時の変化は区切りを足す(前の遷移があれば即時も消さない)。新しい動きは S での最新の区切りの値と速度から続く(J-898、J-901)。区切りは次の区切りの S から `MAX_SIM_ADVANCE` 過ぎたら落とし、最後は終わりから(J-853 の改め)。見直しで 2 つ直した: 後の区切りに置き換えられた即時の隠しは見えない(`Look::UNSEEN`。前の形で出た 1 フレームの不透明の点滅を防ぐ。J-903)、`vanishing` は最新の区切りが隠しのときだけ(J-904)。ADR-006 の追記 N3 の 3、architecture.md の fx の試験の行 | L0 `retarget_keeps_the_old_look_before_its_effective_time`、`at_once_keeps_the_old_look_before_its_effective_time`、`each_output_sees_a_change_from_its_first_target_at_or_after_its_time`(J-902)、`a_window_changed_again_and_again_keeps_only_the_steps_a_frame_can_see`。見直しの `a_window_hidden_at_once_and_shown_again_is_not_drawn_before_it_shows`、`a_window_shown_last_is_not_drawn_on_the_way_out_once_hidden_without_fx`。赤は「0.4 vs 0.3833」、「1 vs 0」、「+20 ms」(`target/m4/cp2-fix/red/K2-1/`、`K2-review/`) |
| K2-3 | **閉じた**(重複。同じ統合の作業者 E が J-865 を直した: 画面の変わらないフレームの後は、フレームの callback と同じ道で次の refresh を求める。J-1010) | 作業者 E の赤 `target/m4/wave3/red/E-j865-unchanged/` |
| K2-2 | 後に回した(5 章) | — |

### 3.3 K3(N5、G7、G8)

仕分けの注: Codex は正常に終わった(exit 0、159,365 tokens、gpt-6.1-sol、effort medium)。stderr は binary_ninja の MCP の接続の失敗と設定の警告だけで、どちらも見直しに響かない。報告は major 4 件、minor 1 件、critical 0 件。5 件とも 779cace で自分で確かめた(trial.rs、trial/dir.rs、overview.rs、input/pointer.rs、lock.rs、effects.rs、effects/budget.rs、frame_times.rs、tty.rs、ADR-027 の決定 13、波 2 の追記 6、J-885)。cp-m4-1-review.md には trial、overview、予算の見張りの所見がないので、重複はない。結果: K3-03 は確かで major のまま。K3-01 と K3-02 は確かだが major から minor に下げた。コードは書かれた規則に反するが、起きるには外からの壊れか、初めての起動での電源の喪失が要る。K3-04 も確かだが minor に下げた。標本が違う窓に入るのは、ある出力の settle が GAP(250 ms)より遅れたときだけで、余分な標本 1 つで trip が動くのは高々 1 フレーム。K3-05 は確かで minor のまま。どの直しもユーザーの決めたことを変えない。ADR-027 と J-8xx の項はエージェント(A)の決定。

| ID | Codex | 仕分け | 重さ | 要旨 | 場所 | 直し |
|---|---|---|---|---|---|---|
| K3-03 | major | 確か | major | 概観を開いたとき Out::TakeInput は follow_focus と refresh_pointer だけで、refresh_pointer はボタンが押されているときや move/resize の最中には何もしない。前からある ClickGrab、move/resize、DnD の grab が残り、クライアントにポインタが届き、窓が動く。lock_began の grab を切る段に当たるものがない。今は開くバインドがないので製品では起きないが、E9 の前に直す | app/overview.rs:172-176、input/pointer.rs refresh_pointer、lock.rs:306-320 | 赤: overview/tests.rs にボタンを押したまま開く、move の途中で開く、DnD の途中で開く、の 3 つ。直し: lock_began の「grab を切る」段を State の名のついたメソッドに出し(unset_grab、forget_snap、finish_interactive、DnD は cancel)、lock と TakeInput の両方から呼んで、そのあと follow_focus と repoint。ADR-027 の追記 13 に一文足す |
| K3-01 | major | 確か | minor(下げた) | 壊れた印(読めない、形が違う、別の効果の名)を (ファイル名, 今のビルド) にしてから proven を引くので、今のビルドで proven なら隔離せずに消すだけ。決定 13 と追記 6(J-885)は壊れた印をいつも隔離するとしている。proven の効果に admit は印を書かないので、外からの壊れか chmod でしか起きない | app/trial.rs:377-399 | 赤: trial/tests.rs で、今のビルドが proven のとき、形の壊れた印、mode 000 の印、別の効果の名の印はどれも Quarantined になる(健全な印は Proven のまま)。直し: corrupt の旗を立て、`!corrupt && proven.contains` のときだけ消す |
| K3-02 | major | 確か | minor(下げた) | trial/ を作ったあと、その親(state/)を fsync しない。POSIX では初めての起動の直後に電源が落ちると trial/ ごと消え、次の起動でもう一度試す。ext4/XFS では実際には残り、損は 1 回余分な試しだけ | app/trial/dir.rs:67-74 | FsOp::SyncParent を足し、作った祖先の親を rustix で fsync する。失敗したら OpenError::Create。試験は新しい trial/ と state/ がないときの op の順。ADR の追記 6 に一行 |
| K3-04 | major | 確か | minor(下げた) | 予算の窓を届いた順で切り、切った時刻を持たないので、出力 B の遅れて届いた古い標本が新しい窓に入る(GAP より長い遅れのときだけ)。逆に、まだ届いていない出力の分を見ないので、ないはずの隙間で切ることもある。trip がずれるのは 1 フレームまで | app/effects/budget.rs:219-260、frame_times.rs、tty.rs:590 | 範囲ごとに切った時刻を持ち、それより前の at は捨てる。赤: budget/tests.rs で、隙間の前の標本が隙間の後に届いても新しい窓に入らない。ないはずの切りは trip が遅れるだけと文書に書く。急がない |
| K3-05 | minor | 確か | minor | windows() は 2 s より古い標本を数える。そのパスが使われなくなると、effects status に古い数が残る(trip には響かない) | app/effects/budget.rs:239-258、:342-352、effects.rs:244 | windows(now) にして WINDOW 内の標本だけ数え、0 件の範囲は出さない。試験: Layer の後に Layer なしで 3 s 描く、3 s 何も描かない、のどちらも空 |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| K3-03 | **直した**。`State::end_pointer_grab()`(`app::input::pointer`、`pub(crate)`): grab があれば `unset_grab`、`interactive.forget_snap()`、`finish_interactive()`。ドラッグは Smithay の `DnDGrab::unset` が release の前に cancel する。`lock_began` はその中の同じ段の代わりにこれを呼び、`Out::TakeInput` は `end_pointer_grab`、`follow_focus`、`repoint` を呼ぶ(前の `refresh_pointer` は grab の間は何もしなかった)(J-905)。Smithay の `unset_grab` が元の位置で 1 つの Motion を送ることは受けた(lock も同じ。J-906)。モードの間に押したボタンの ClickGrab は今のまま(J-907)。見直しで ADR-027 の追記 13 の文を一つの意味にし、ADR-012 の追記 M4 の 2 に一文足した(J-909)。overview のモジュールの doc、`repoint` の doc、architecture.md の `lock_began`、lock、`app::overview` の項 | L2 `a_button_held_when_the_mode_opens_reaches_the_client_no_more`(開いた後のポインタの事象を [Motion(10,10), PointerLeave] に固定)、`a_move_in_progress_ends_when_the_mode_opens`、`a_drag_ends_when_the_mode_opens`(DRAGS が 0、`SourceEvent::Cancelled`)。赤は、ポインタのフォーカスが残る、移動が続く、DRAGS が 1(`target/m4/cp2-fix/red/K3-03/`) |
| K3-01、K3-02、K3-04、K3-05 | 後に回した(5 章) | — |

### 3.4 K4(V の app の結線、C# の SDK)

仕分けの注: Codex は exit 0 で正常に終了した(gpt-6.1-sol、effort medium、read-only、208,833 tokens)。K4.md に major 5 件と minor 1 件が出た。6 件とも 779cace を git show で読んで確かめた。読んだのは interactive.rs、snap.rs、arrange.rs、wm/groups.rs、app/policy.rs、policy/remote.rs、koke-policy の bundle.rs と session.rs、GroupWorkspaces.cs、PolicyBuilder.cs、Activation.cs、Requests.cs、WireMapping.cs、Default.cs、freeze の 7.1 と 7.2、ADR-022、cp-m4-1-review.md、judgment-log の J-729、J-736、J-893。結果: 1(別の出力へのスナップで窓が消える)、2(再接続で表示中の workspace が戻らない)、3(DefaultPolicy が OVERVIEW と SWITCHER を拒否する)は確かで、major のまま据え置いた。4 は確かだが minor に下げた。答えの時点の check::command は、群がその出力のものかまで確かめている。起きるのは、別々の 2 つの束で消して戻すことが 100 ms の期限の内に起きたときだけで、既定のホストはこの形の束を出さない。結果も、利用者が選んだ、今ある正しい群への切り替えになる。5 は cp-m4-1-review の H3-2 と同じ欠陥なので「重複」とした。(a) か (b) かのユーザーの判断がまだ出ていない(J-893)。J-893 が CP-M4-2 で確かめるとした点も確かめた。既定の GroupWorkspaces が群を消すのは、格子を縮めたときの Opening だけで、その束に Place はない。Follow は群を足すだけで、ReturnWindowsHome の Place と群の削除は同じ束に入らない。したがって既定のホストからは届かない。6 は確かで minor(ADR-022 決定 2 の受け手の側の穴。C# の TierGate(J-736)は送り手の側しか守らない)。Codex は直し方の例をコンパイルしていない。こちらでもビルドや試験は回していない(読むだけ)。

| ID | Codex | 判定 | 重さ | 要点 | 直し方(要約) | 利用者の判断 |
|---|---|---|---|---|---|---|
| K4-1 | major | 確か | major(据え置き) | 別の出力のスナップの区域に落とすと、大きさの変わる Place は configure の後まで待つ。join_dropped_group は Place の前の rect で出力を見るので、元の出力 A と同じとみなして群を変えない。後で Place が B に当たっても窓は GA のままで、B では隠れる(freeze 7.1 に反する)。client が答えても期限が切れても起きる。WindowChanged(INTERACTIVE) の info も古い群と古い出力になる | 先に赤の試験: snap/tests.rs で 2 つの出力と群、左半分の区域を用意し、大きな窓を右寄りでつかんで B の左の縁に落とす。configure に答える場合と、答えず 100 ms を過ぎる場合を試し、群が B の今の群で見えることを確かめる。直し: snap_dropped が落とした出力を決め、SetGroup を Place と同じ Batch で hold する(snap_to と maximize_on は呼び手の Batch を受ける形にする)。スナップした落としでは join_dropped_group を飛ばす。ポリシーへは当てた後の群を知らせる | 不要 |
| K4-2 | major | 確か | major(据え置き) | 段 2 の GroupWorkspaces は、各モニタが見せていた群を覚えていない。抜く前に (2,1) を見せていたモニタは、再接続で最初の群 (0,0) になる(J-729)。ReturnWindowsHome で戻った (2,1) の窓は隠れたままになる。Workspaces の doc の「見せていた workspace を見せる」に反し、段 1 からの後退でもある。Default の policy で起きる | 先に赤の試験: Tier2SdkTests で、(2,1) を見せて抜き、挿し直す。ホストの起動し直しを挟む場合と挟まない場合の両方で、ActivateGroup(A, (2,1)) が出て窓が家に戻ることを確かめる。直し: Monitor ごとに見せていた群を覚える(_shown と _connected。つながり続けたモニタだけ更新する)。戻ったモニタにはその群を ActivateGroup する。起動し直しをまたぐ分は、Home を持つ窓の札に見せていたセルを残す(段 1 の shows= と同じ) | 不要 |
| K4-3 | major | 確か | major(据え置き。表に出るのは波 3 の結線から) | Activation.FromFocused は Source を見ない。段 2 の OVERVIEW と SWITCHER は token がないので、Allow(false) になる。Rust の FloatingPolicy はこの要求を許す。doc は「FloatingPolicy の規則」と言っており、食い違う。DefaultPolicy の既定の規則でもある | 先に赤の試験: CLIENT の true と false、token のない OVERVIEW と SWITCHER の可否を、WireMapping を通す場合も含めて確かめる。直し: Source で分ける(Overview と Switcher は true、Client は Token.FromFocused、ほかは false)。doc も合わせる | 不要 |
| K4-4 | major | 確か | minor(下げた) | 待っている ActivateGroup は、群が宣言から消えても取り消されない。別の束で同じ ID の群をまた宣言すると、後で来た許しで切り替えと along が当たる(freeze 7.2 から外れる)。ただし答えの時の check::command は、群がその出力のものかまで確かめる。100 ms の内に 2 つの束が要り、既定のホストはこの形を出さない。結果も利用者が選んだ正しい群への切り替えなので、下げた | 推す(急がない)。赤の試験は tier2.rs で、求める、群を消す、群を戻す、答える、の順にし、AnswerDropped が出て along が捨てられることを確かめる。直し: 束を当てた後(最後の状態だけを見る)と follow_outputs で、switching のうち、出力がないもの、群がその出力のものでないものを外す | 不要 |
| K4-5 | major | 重複(cp-m4-1-review の H3-2) | major | bundle::check は Place を staged に当てない。そのため groups::moves は、束の前の出力で群の行き先を選ぶ。別の出力への Place と元の群の削除が同じ束にあると、窓は隠れる。Codex は、大きさの同じ Place でも起きることと、大きさの変わる Place では群の移りを同じトランザクションで当てる必要があることを足した。J-893 の宿題も確かめた: 既定の GroupWorkspaces は群を消すのが Opening(格子を縮めたとき)だけで Place を伴わず、Follow は足すだけなので、既定のホストからは届かない | H3-2 の (a) か (b) の判断を待つ(推すのは (b) で、当てた後の出力の今の群を app が決める。大きさの変わる Place では、hold した Place を当てるときに決める)。赤の試験は bundle.rs で両方の順を試すものと、tier2.rs で configure に答えないまま期限を過ぎるもの | 要: H3-2 の (a) か (b) か(J-893) |
| K4-6 | minor | 確か | minor | 段 1 のホストが送る Answer.along と、ManageReply.open と group を、kokeWM の受け手の側で版によって断っていない(ADR-022 決定 2 に反する)。C# の TierGate(J-736)が守るのは送り手の側だけ。普通の v1 のホストは送らない | version < 2 なら along を空にし、Manage の open と group を None にする。種類ごとに 1 回 WARN する(warn_not_in_version)。試験は remote/tests.rs か tier2.rs に、v1 でも配置は当たり、送られた段 2 の欄だけが剥がれることを確かめるものを足す | 不要 |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| K4-1 | **直した**。`snap_to` と `maximize_on` は呼び手の Batch を受け、`finish_interactive` が 1 つの Batch を作り、`snap_dropped` は `Snapped { zone, output }`(予告の出力)を返す。`end_drag_snapped` は落とした出力で `join_dropped_group` を呼び、その出力が見せる群への `SetGroup` は、窓がもうその出力にあればすぐ当て、なければ同じ束の `Place` と一緒に hold する(J-911)。ポリシーへの知らせのため `wm::txn::Transactions<S, O>` を束の持ち物で一般にし、app は `arrange::Held::{Op, Tell}` を渡す。`Batch::tell(change)` は操作が当たった後に知らせ、`WindowChanged{Interactive}` は束が当たったときに新しい群、出力、矩形で出る(J-910)。既存の 2 つの試験の期待が改まった(上の縁の最大化の知らせが (1280, 0)、区域 0 の知らせが configure の ack の後) | L2 `a_window_snapped_in_a_zone_on_another_output_joins_its_group`、`a_window_maximized_on_another_output_joins_its_group`(snap/tests.rs。ack する client と 100 ms の期限を過ぎる client。J-914)。赤は左 `Some(GroupId(1))`、右 `Some(GroupId(2))`(`target/m4/cp2-fix/red/K4-1/`) |
| K4-2 | **直した**。`GroupWorkspaces` は各モニタが見せていた群(`_shown`)と前に繋がっていたモニタ(`_connected`)を覚え、戻ったモニタに覚えた群がまだ宣言にあれば `ActivateGroup` する。家のモニタが去った窓には段 1 の形の札(`ws=C,R;away=C,R;shows=C,R;from=M`)を付け、Opening が付け直す前に読み戻す(ホストの起動し直しをまたぐ)(J-912)。ポリシーが離れている間にモニタが戻り FloatingPolicy が窓を置き直す段 1 の形は、段 2 では扱わない(J-912) | C# の Tier2SdkTests の theory `AMonitorThatComesBackShowsTheWorkspaceItShowed`(起動し直しあり、なし)。赤は `ActivateGroup` の `Assert.Contains` の失敗(`target/m4/cp2-fix/red/K4-2/`) |
| K4-3 | **直した**。`Activation.FromFocused` は Overview と Switcher の源を許し、ほか(Client と源なし)は token の `FromFocused` で決める(J-913。floating.rs の None の腕と同じ)。doc も合わせた | C# の `TheUsersPickInAnOverviewOrASwitcherIsAllowedByDefault`(`Decide`、`WireMapping`(token のない OVERVIEW)、直の呼び出し)。赤は Expected Allow(True)、Actual Allow(False)(`target/m4/cp2-fix/red/K4-3/`) |
| K4-5 | **閉じた**(重複。同じ統合で H3-2 を直した: `bundle::check` が照らした `Place` を写しの世界に当て、群の移りは束の後の出力で決まる。J-915。`docs/design/cp-m4-1-review.md` の 3.3 と 5 章) | H3-2 の赤(`target/m4/cp2-fix/red/H3-2/`) |
| K4-4、K4-6 | 後に回した(5 章) | — |

## 4. 統合と門

- **当てた順**: K1、K2、K3、K4、H32(CP-M4-1 の H3-2)、それから波 3 の L(G6)、G(G4、E8、E10)、S(N4)、E(E1、E4、E6、E7、E14、E15、U1)(`git apply --3way --binary`。779cace の上)。直しの 5 つの束はどれも衝突なしで当たった。判断の番号は束ごとにずらして付け直した(J-1034)。衝突の解き方は judgment-log 22.10。
- **束どうしの重なり**: K3 の `end_pointer_grab` は K4 が改めた `finish_interactive`(1 つの Batch)を呼ぶ。K2 の区切りの列の上に、波 3 の G の滑り、S の ghost、E の不透明さと fade を合わせた(J-1038)。
- **門**: 統合の門は M4 の波 3 と一緒に回した(数は統合のコミットの文と judgment-log 22.10)。作業木の深さで落ちた portal の logind の試験 2 本と e2e の `u4_session_script` の 1 本(ソケットの道の長さ)は、主の checkout の `scripts/check.sh` で回った。

## 5. 後に回したものと開いた項

| ID | 重さ | 回した先 | 理由 |
|---|---|---|---|
| K1-2 | minor | 次の安い minor の波(E 章で形の要素を足す前) | 等号でしか起きず、ずれるのは CPU の参照だけ |
| K1-3 | minor | 次の安い minor の波 | クライアントから届く道がない |
| K1-4 | minor | 次の安い minor の波(doc だけ) | 仕様は J-842、J-843 で決まっている |
| K2-2 | minor | E5(wobbly のドラッグの結線)の前 | wobbly の網はまだ配線されていない。差は 1 物理 px が 1 フレーム。**閉じた(2026-10-14、M4 の波 4 の作業者 1)**: 網は `Wobbly::rests_at(target)`、捨ては `rests_since(S − MAX_SIM_ADVANCE)`(J-1099) |
| K3-01 | minor | E 章の重い効果の使い手が印を書く前 | 外からの壊れか chmod でしか起きない |
| K3-02 | minor | 同上 | ext4、XFS では実際には残る。損は 1 回余分な試し |
| K3-04 | minor | 次の安い minor の波 | GAP より長い遅れのときだけ、trip が 1 フレームずれる |
| K3-05 | minor | 同上 | `effects status` の数だけで、trip には響かない |
| K4-4 | minor | V8(段 2 の適合の組と互換の行列) | 100 ms の内の 2 つの束が要り、既定のホストは出さない |
| K4-6 | minor | V8 | 普通の v1 のホストは送らない |

- 追記(2026-10-14、M4 の波 4 の V8): 上の 10 件を試験から直した(赤の記録は `target/m4/wave4/red/<ID>/`。判断は judgment-log 23 章)。K1-2: `reference::shapes::border` は内側の矩形が空なら外側(`a_border_of_half_the_short_side_has_no_hole`)。K1-3: `PlaneQuad::new` は押す同次の角だけを写像の成分の絶対値の最大で割った写像で作り、f32 にした値が全部有限でなければ描かない(near plane と面の外接の判定は元の写像で。`MIN_W` は絶対の値のため。`a_homography_scaled_past_f32_draws_as_itself`)。K1-4: `Tolerance::EDGED` の doc だけ(赤の試験はない)。K2-2: `Wobbly::rests_at(t)`(t 以後に読む保持の状態が全部休止と同じ)で、fx は網と動きを決め、休んだ網は S − `MAX_SIM_ADVANCE` で休んでから捨てる(`outputs_sample_a_wobbly_window_coming_to_rest_the_same_in_any_order`、koke-anim の `a_released_mesh_rests_from_where_it_settled_on`)。K3-01: 壊れた印(読めない、形が違う、別の効果の名)は proven でも隔離。K3-02: `TrialDir::open` が作ったディレクトリの親を上から fsync(`FsOp::SyncParent`)。K3-04: 予算の窓の切りは、装置全体と出力ごとに切った時刻を持ち、それより前に始まった submit を数えない。K3-05: `windows(now)` は最後の 2 秒の標本だけを数え、0 件の窓を出さない(`effects status` は kokeWM の時計で)。K4-4: 束の後と出力の変化の後に、出力が消えたか群がその出力のものでなくなった群の切り替えの求めを忘れる(`forget_gone_switches`)。K4-6: 段 1 のホストの答えの `along`、`ManageReply.open` と `group` を外し、種類ごとに 1 回 WARN(`within_version`)。ADR-022 の追記「M4 の段 2」の S1、S7.2、ADR-027 の追記「CP-M4-2 の minor の直し」。

ほかの開いた項: 作業者の報告の残り(judgment-log 22 章の各項の「変えるとき」)。K4 の J-910 の順の端(同じ窓の新しいドラッグが 100 ms の内に始まると、`InteractiveStarted` が前の終わりの知らせより先に出る)、H3-2 の J-923 と J-924(wm と koke-policy の `output_of` を 1 つの表で比べる L0。今は L2 の 1 つの場合だけが一致を見る)、J-916 の端(client が求めと違う大きさを commit すると、出力の縁で別の出力に着きうる)。作業木の深い道で portal と e2e の試験の dbus のソケットが長すぎること(sandbox の根を短くする作業は別に立てうる)。
