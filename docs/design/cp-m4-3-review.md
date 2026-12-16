# CP-M4-3 の Codex の見直し(記録)

- ステータス: 記録(2026-10-14、直しの波の統合の時点。7 章は M4 の波 5 の minor の波)。束 Q1–Q3 の見直し、仕分け、直しの波(Q1、Q2、Q3 の 3 つの束)、統合(M4 の波 4 と一緒に、0b1b046 の上)と門まで。
- 範囲: ブランチ `m3` の 779cace..0b1b046(M4 の波 3 と CP-M4-2 の直し: G4、G6、N4、E1、E4、E6–E8、E10、E14、E15、U1)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m4-3/Q<n>.md`、その仕分け(統合の指示に写したもの)、直しの作業者と見直しの報告(統合の指示)、赤の記録(`target/m4/cp3-fix/red/<ID>/`)、patch(`target/m4/cp3-fix/Q<n>.patch`)、門のログ(`target/m4/cp3-fix/Q<n>-logs/`)。
- 判断: `docs/design/judgment-log.md` の 23 章(Q1 は 23.1 の J-1044–J-1047、Q2 は 23.2 の J-1048–J-1052、Q3 は 23.3 の J-1053、統合は 23.9 の J-1203 から)。
- 略: `core/` = `crates/kokewm-core/src/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: Q1–Q3 の 3 つの束。3 つとも終了コード 0 で、1 回で完了した。Codex は読むだけで、ビルド、試験、GPU の操作は何もしていない。
- **指摘**: Codex は 13 件(critical 0、major 10、minor 3)。仕分けの後は major 3、minor 9、取り下げ 1。判定は 12 件が確か、1 件が取り下げ(Q2-4)。重複はない。
- **確かな major**(3 件): Q1-1(記録に失敗したスナップショットも解け、ghost が未定義の画素を sample する。中身は J-1037)、Q2-1(滑りの途中の滑らない切り替えで古い滑りが残る)、Q3-2(α を下げた窓と fast-switcher で暗い窓が閉じる瞬間に α 1 の ghost になる)。**3 件とも直した**。Q1-1 の直しと一緒でないと ghost が消える Q1-3(minor)も一緒に直した。
- **minor**(8 件。Q1-3 を除く): Q1-2、Q1-4、Q2-2、Q2-3、Q3-1、Q3-3、Q3-4、Q3-5。どれも今の製品では届かないか、起きる時間の窓が狭く一時的なので、後に回した(6 章)。M4 の波 5 で全部直した(7 章)。
- **今の製品で表に出ていたもの**: Q3-2(Alt+Super+ホイールで薄くした窓を閉じると一瞬不透明になる)と Q2-1(群の切り替えの滑りの途中で fade か即時に切り替えると、窓がずれたまま残る)。Q1-1 は記録の失敗(装置のロストの手前など)でしか起きない。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| Q1 | G6、N4(窓の素の層、段つきの待ちの表、スナップショットと ghost) | gpt-6.1-sol | 189,156 | 0 / 2 / 2 | 0 / 1 / 3 | 4 / 0 / 0 / 0 |
| Q2 | E8、E10(群の切り替えの滑り、スナップの予告と群) | gpt-6.1-sol、medium | 約 156,000 | 0 / 4 / 0 | 0 / 1 / 2(取り下げ 1) | 3 / 0 / 1 / 0 |
| Q3 | E1、E4、E6、E7、E14、E15、U1(遷移の結線、ghost、fast-switcher、alpha) | gpt-6.1-sol | 192,556 | 0 / 4 / 1 | 0 / 1 / 4 | 5 / 0 / 0 / 0 |
| 計 | — | — | 約 537,700 | 0 / 10 / 3 | 0 / 3 / 9(取り下げ 1) | 12 / 0 / 1 / 0 |

## 2. 仕分けの規則

CP-M4-2 の記録(`docs/design/cp-m4-2-review.md`)の 2 章と同じ。どの指摘も 0b1b046 のコードで機構を確かめた。重さは今の製品で届くか、起きる時間の窓と見え方で決め、計画が意図して後の波に回したもの(J-1037 は波 4 の E2 に回してあった)も、確かなら新しい指摘として数えた(Q1-1)。cp-m4-1(H1–H3)、cp-m4-2(K1–K4)の見直しと重なる指摘はなく、ユーザーが決めたことを変える直しもない(user_decision に当たるものはない)。

## 3. 各束の仕分けの表

### 3.1 Q1(G6、N4)

Codex は exit 0 で終了した(gpt-6.1-sol、189,156 トークン)。指摘は major 2 件、minor 2 件。4 件とも 0b1b046 のコードと照合した。

- Q1-1: 確か。重さは major のまま。中身は J-1037 と同じ(波 4 の E2 に回してあった)で、ここで閉じた。
- Q1-2: 確か。重さは major から minor に下げた。今の製品では、スナップショットを sample する層がないため。
- Q1-3: 確か、minor。Q1-1 の直しと一緒に入れないと、Q1-1 の直しで ghost が消える場合がある。
- Q1-4: 確か、minor。alpha-modifier の global がまだ配線されていないので、今は届かない。

| ID | Codex | 判定 | 重さ | 要点 | 直し(試験を先に) | ユーザー判断 |
|---|---|---|---|---|---|---|
| Q1-1 | major | 確か | major | 記録に失敗したスナップショットも snapshot_texture で解かれる。その結果、ghost が未定義の画素かプールの前の用途の画素を sample する。中身は J-1037 と同じで、波 4 の E2 に回してあった | 赤の試験は 3 つ。(1) 取り消し後に snapshot_texture が None になる(GPU 試験。失敗の注入は要らない)。(2) 2 台目のデバイスのテクスチャで記録を失敗させ、落としが知らされる(koke-render の GPU 試験)。(3) 落としを知らされた ghost が終わる(L0)。直しは、has_contents か待ちのどちらかがなければ None を返すことと、Snapshot に描画の id を持たせて落としを ghost にも配ること。Q1-3 と同時に入れる | 不要(J-1037 はエージェントの判断) |
| Q1-2 | major | 確か | minor(下げた) | cancel と cancel_phase が、取り消した画像を sample する層を残す。記録失敗の経路はその層も一緒に落とすので、つじつまが合わない。今の製品の層は surface しか sample しないので届かない | L0 で S→L→L2 と独立の U を積み、S を取り消すと U だけが記録されることを確かめる。直しは drop_with_samplers の閉包に揃え、巻き込まれた描画を dropped で知らせること。知らせ方を 1 つに決め、doc と既存の試験を改める | 不要 |
| Q1-3 | minor | 確か | minor | キューが受け付けた後の FenceExport/FenceAttach で filled を付けないため、has_contents が偽のまま残る | L0 で settle の各結果(Ok、FenceExport、FenceAttach、DeviceLost、Gpu)ごとに filled を確かめる。直しは Ok と同じ分岐にすること | 不要 |
| Q1-4 | minor | 確か | minor | 素の層の ElementState と changed_area が α を見ない。alpha-modifier の global がまだないので、今は届かない | L0 で α だけが違う要素を比べる。直しは alpha_bits を足し、「同じ場所に留まった」分岐の条件に入れること | 不要 |

### 3.2 Q2(E8、E10)

Codex exit 0(gpt-6.1-sol、medium、read-only、約 156k トークン)。指摘は major 4 件で、critical と minor はなし。4 件とも 0b1b046 のコードで機構を確かめた。1 は確か(major のまま)。2 と 3 も機構は確かだが、現実に起きる範囲と見え方から minor に下げた。4 は取り下げた: drop 時点の群へ入るのは freeze 7.1 の「落とした出力の今の群(WF と同じ)」に合い、即時配置した場合とも同じ結果になる。直すのは試験の docstring の言い回しだけでよい。4 は K4-1 の修正の後続にあたるが、重複ではない。1 と 2 は、出力ごとの slide を、効く時刻つきの step 列(fx の Transition と同じ形)にすると一緒に直せる。

| # | Codex | 判定 | 重さ | 要旨 | 対応 |
|---|---|---|---|---|---|
| Q2-1 | major | 確か | major(そのまま) | slide の最中に NONE、fade、その他の効果で切り替えても旧 slide が残る。表示中の A の窓が滑り出し、end の後は -1300 px ずれたまま次の再描画まで残る。隠れた B の窓も描かれ続ける | 試験を先に書く: NONE と fade を slide の途中で切り替える試験(end の前後で drawn==rest、隠れた窓は None)。修正: Fx::end_slide(output, now) を足し、Slide 以外のすべての経路で呼ぶ |
| Q2-2 | major | 確か | minor(下げた) | retarget が旧 Slide を置き換えるので、S より前の目標が前の状態を見ない(ADR-006 決定 8)。実際の差は 1 refresh 未満で、遅れた出力の 1 フレームが S の位置を先に見せるだけ | Q2-1 と一緒に直す: slide を効く時刻つきの step 列にする(Transition と同じ形)。試験: retarget の前後で、t<S の sample が同じ位置になること |
| Q2-3 | major | 確か | minor(下げた) | Slides::offset が全出力から WindowId で探すので、slide の最中に別出力へ移った窓に移動元の offset が付く。移動元で再び切り替えると、wall が移って end の後もずれたまま残る | 試験を先に書く: 二出力で、slide の最中に右へ移した窓が rest にあり、左の再切り替えでも動かないこと。修正: Fx::detach_slide(id, now) を足し、窓の出力の変化が確定したとき(即時の場合と束を当てた後の場合)に呼ぶ |
| Q2-4 | major | 取り下げ | minor 相当 | 待ちの間に右が C に切り替わると、窓は drop 時点の B に入って隠れる。これは freeze 7.1「落とした出力の今の群(WF と同じ)」と即時配置した場合と同じ結果で、正しい | コードは変えない。試験の docstring を「drop 時点の群」に直し、judgment-log に記録する |

### 3.3 Q3(E1、E4、E6、E7、E14、E15、U1)

codex exit 0(gpt-6.1-sol、192,556 トークン。答えは 120 行)。Codex の指摘は major 4 件、minor 1 件。5 件とも 0b1b046 のコードで確かめ、すべて「確か」とした。ただし重さの見直しで major のまま残るのは Q3-2(α を下げた窓が閉じる瞬間に不透明になる)だけで、Q3-1、Q3-3、Q3-4 は minor に下げた。どれも起きる時間の窓が狭く(約 300 ms の遷移の途中か、閉じた直後の 1 フレーム)、影響も一時的(出力が点くか次の fx の変化で解ける)だから。Q3-1 は「無期限に保持」とあるが、正しくは「出力が点くか、fx の次の変化まで」。同じ CP の Q1(J-1037)、Q2(滑りの別の問題)とは別の指摘。J-883 と J-1027 はどちらもエージェントの判断(A)。

| ID | Codex の重さ | 重さ | 判定 | 指摘 | 直し(試験を先に) |
|---|---|---|---|---|---|
| Q3-1 | major | minor(下げた) | 確か | ghost を作った後に全出力が暗くなるか外れると、ghost の画像と、未記録の写しが持つクライアントのバッファが残る。`output_cleared` は足跡しか消さない。`queue_ghost_snapshots` が写しを取り消すのはロック中だけ。flush も保守も写しを記録しないし、fx を進めない。ただし「無期限」ではなく、出力が点くか fx の次の変化で解ける。起きるのは遷移の約 300 ms の間だけ | L2: 提出の前に全出力 off、最初のフレームの後に全出力 off、最後の出力を外す。`queue_ghost_snapshots` の条件に「lit な出力がない」を足し、`end_ghosts` と `cancel_snapshots` を呼ぶ。`set_output_lit(false)` と `remove_output` でも全出力が暗ければ `end_ghosts` |
| Q3-2 | major | major | 確か | Alt+Super+ホイールで α を下げた窓と、fast-switcher で 0.7 にした候補が、閉じる瞬間に α 1.0 の ghost になる。`Fx::close` は Look だけから始め、`opacity` と `Emphasis` を引き継がない。スナップショットにも fx の α は入っていない | L0: opacity 0.1 で閉じると、同じ時刻の窓と ghost の α が等しい。Emphasis 0.7 の場合も見る。`Ghost` に `base_alpha` を足し、閉じるときに保存して `Fx::ghosts` で掛ける |
| Q3-3 | major | minor(下げた) | 確か | 群の切り替えの滑りの途中で閉じた窓の ghost が、滑りのずらしを失って休む位置に跳ぶ。滑り出ていく古い群の窓なら、新しい群の上に現れる。起きるのは滑りの間だけ | L0: 滑りの途中で閉じると、同じ時刻の窓と ghost の描画の矩形が等しい。`Fx::close` で `slides.offset(id, now)` を frame と area に当て、`slides.forget(id)` で外す(速さを続けるのは後) |
| Q3-4 | major | minor(下げた) | 確か | fast-switcher の `Round.order` が固定のままで、消えた候補を巡り、選ぶ。選んだ窓が消えると全部が 0.7 になり、離すと死んだ id で `Activate` が出る(`policy.rs:276` が外すので崩れはしない) | L2: 選んでいる窓の破棄、候補の unmap、全候補の消滅、離す直前の消滅。`Round::retain` を足し、窓の変化のフックと修飾キーの離しの前に、開いた時と同じ条件で絞る。空になれば cancel |
| Q3-5 | minor | minor | 確か | fast-switcher を結び直すと、Escape でモードを閉じられない。J-883 の「Escape はモードを閉じる」と食い違う。既定の Alt+Escape では起きない | L2: Alt+Tab に結び直し、Escape で閉じて `Activate` が出ない。既定では巡るまま。巡りのキーを先に見て、そうでない Escape は `cancel_overview` |

## 4. 直し(試験を先に)

どれも 0b1b046 の上の作業木で、赤を先に見てから直し、見直しの作業者が受け入れた。

- **Q1-1 と Q1-3**(束 Q1。J-1044–J-1047): スナップショットは自分を写す描画を知り(統合で GH の `Option<OffscreenDraw>` の形に合わせた。J-1205)、`VkRenderer::snapshot_texture` は中身も待ちの描画もない画像を解かない。`Runtime::draw_offscreen_captures` は koke-render の落とした描画を窓の層と `State::offscreen_dropped` に渡し、`Fx::lose_images` が該当の ghost を終える(足跡は次のフレームで消える)。`PendingOffscreen::settle` と `PendingUploads::settle` は FenceExport と FenceAttach をキューが受け付けた後の誤りとして `Ok` と同じに扱う(描き先と上げ先に中身の印)。試験: L0 `offscreen::tests::a_submission_queued_without_its_fence_fills_its_targets`、L0 `fx::ghost::tests::a_ghost_whose_image_was_dropped_ends`、GPU `snapshots::a_snapshot_belongs_to_its_renderer` に取り消しの後に解けないことを足した、L2 GPU `ghosts::a_ghost_whose_copy_was_dropped_ends`、koke-render GPU `a_snapshot_draw_that_cannot_be_recorded_is_dropped_and_told`(最初から緑: 穴は kokewm-core の側だけだった)。赤は `target/m4/cp3-fix/red/Q1-*`。
- **Q2-1**(束 Q2。J-1048–J-1052): `Fx::end_slide(output, now)`(sim を `now` まで進めてからその出力の滑りを外す)を足し、`show_group_switch` は大きさの分かる出力の animate の Slide だけを滑らせ、ほかのすべての道(即時、fade、ほかの効果、大きさのない Slide)で `end_slide` と `redraw_moved` を呼ぶ。試験: L2 `an_explicit_none_during_a_slide_ends_it`、`a_fade_during_a_slide_ends_the_slide`、L0 `a_switch_at_once_ends_the_slide`。赤は `target/m4/cp3-fix/red/Q2-1/`。
- **Q3-2**(束 Q3。J-1053): `Fx::standing_alpha(id)`(窓の不透明さ × emphasis の暗さ。`Fx::sample` と共用)を、`Fx::close` が遷移を外す前に読んで `Ghost` に持たせ、`Fx::ghosts` で look の α に掛ける。試験: L0 `a_ghost_starts_at_its_window_opacity`、`a_ghost_starts_at_the_emphasis_of_its_window`、既存の `a_ghost_goes_on_from_the_window_running_transition` に opacity 0.1 を足した。赤は `target/m4/cp3-fix/red/Q3-2/`。統合で GH の `add_ghost` に素の α の引数を足した(overlay の fade-out は 1。J-1207)。
- **統合で見つけた組み合わせの穴**(J-1211): V8 の K4-4(群か出力が変わった切り替えの待ちを忘れる)と、MO と LT の概観のモードの選びが出会うと、忘れた切り替えを待つ expo は選んだ群へ閉じきり、cube は答えを待ち続けた。`forget_gone_switches` が忘れた切り替えを断りとしてモードに知らせる。赤: L2 `an_overviews_switch_forgotten_with_its_group_turns_the_mode_back`(`target/m4/wave4/integ/red/I-forgotten-switch/`)。

## 5. 統合と門

M4 の波 4(V8、ME、GH、MO、LT)と同じ統合で、0b1b046 の上に当てた(当てた順と衝突の解き方は judgment-log 23.9 と m4-plan の追記)。門の結果は m4-plan の 2026-10-14 の統合の追記にまとめた。

## 6. 後に回したものと開いた項

- **minor**(直さずに後に回した。CP-M4-4 の前の安い minor の波か、使い手が来た時): Q1-2(取り消しが巻き込まれた描画を落とさない。今の層は surface しか sample しない)、Q1-4(素の層の要素の状態が α を見ない。alpha-modifier の global が来たとき)、Q2-2(retarget の前の目標の見え方。出力ごとの slide を step 列にする)、Q2-3(滑りの途中で別の出力へ移った窓のずらし。`Fx::detach_slide`)、Q2-4(取り下げ。試験の docstring の言い回しだけ)、Q3-1(全出力が暗い間の ghost と写しの保持)、Q3-3(滑りの途中で閉じた窓の ghost のずらし)、Q3-4(fast-switcher の候補が消えたとき)、Q3-5(結び直した fast-switcher の Escape)。
- **試験の届かない所**: Q1 の ghost 自身の写しの記録の失敗を注入する試験はない(製品に口がない。J-1046)。`Runtime` の 1 行の受け渡し(`offscreen_dropped`)は読んで確かめた。`PendingUploads::settle` の FenceExport と FenceAttach の分岐は、試験した offscreen の分岐と同じ match(J-1044)。
- **flaky**: `app::activation::tests::a_token_activates_until_its_deadline_only`(実時計で 1 ms の余裕。cp-m3-1a-review)と `app::policy::tests::while_the_host_is_away_its_keys_do_what_floating_policy_binds_them_to` が作業木の負荷の下で 1 回ずつ落ちた。どちらも単独では通る。

## 7. M4 の波 5 の minor の波(2026-10-14、作業者 MIN)

6 章の minor 9 件(Q2-4 は取り下げのまま、言い回しだけ)と 2 つの時々の落ちを、bdf5e81 の上の作業木 `target/wt-m4-wave5-MIN` で、どれも赤を先に見てから直した(赤は `target/m4/wave5/red/MIN-*`、ログは `target/m4/wave5/MIN-logs/`)。判断は judgment-log 24.6(J-1249–J-1262)。

- **Q1-2**: `PendingOffscreen` の取り消し(`cancel`、`cancel_phase`)は記録の失敗の落としと同じ閉包を取り、巻き込んだ描画を落として `take_dropped` で知らせる(取り消した描画は知らせない)。L0 `a_cancelled_draw_takes_the_draws_that_sample_it_with_it`(S → L → L2 → 縮図 T と独立の U。U だけが残る)。
- **Q1-4**: 素の層の `ElementState` に `alpha_bits` を足し、`changed_area` の「同じ所に留まった」の条件に入れた。L0 `an_element_whose_alpha_changed_changed_where_it_is`。
- **Q2-2**: 出力ごとの滑りを、効いた sim の時刻つきの変化の列(`Timeline`、`Step { effective_at, slide: Option<Slide> }`)にした。`end_slide` は外さず「滑りなし」の変化を積む(J-1048 を改めた)。L0 `a_frame_before_a_switch_sees_the_slide_before_it`(Codex の例: t=50 の B の窓は retarget の後も +1083.3)。
- **Q2-3**: `Fx::detach_slide(id, now)` を足し、`apply_now` の `Place` が窓の出力を変えたとき(即時と束を当てた後)に呼ぶ。`Fx::output_gone` は出力の滑りも捨てる。L0 `a_window_detached_from_a_slide_rests_from_then_on`、`an_output_gone_takes_its_slide_with_it`、L2 `a_window_moved_to_another_output_during_a_slide_rests_there`(二出力)。
- **Q2-4**(取り下げ): 試験 `a_window_snapped_on_another_output_joins_its_group` の docstring と `join_dropped_group` の doc を「drop 時点の群」に直した。コードは変えない。
- **Q3-1**: `queue_snapshots` は lock の間に加えて全部の出力が暗い間(`may_snapshot` が偽)も ghost と crossfade を終えて待ちの写しを取り消し、`ghosts_output_cleared`(`set_output_lit(false)`、`remove_output`)は点いた出力が残らなければ ghost を終える。L2(GPU)`a_ghost_ends_once_every_output_is_dark_or_gone_on_the_gpu`(写しを積む前、積んだ後、フレームの後、最後の出力の消滅。バッファが放されること)。
- **Q3-3**: `Fx::close` は閉じた時の滑りのずらしを ghost の frame と area に当て、窓を滑りから外す(速さは続けない)。L0 `a_window_closed_during_a_slide_leaves_its_ghost_where_it_was_drawn`。
- **Q3-4**: `Round::retain` を足し、`fast_switcher_follow_windows` が開いた時と同じ条件(見える、その出力)で絞る(`apply_now` の後、toplevel の破棄、unmap、モードのキーの前)。選んでいた窓が外れたらその次へ、空なら選ばずに閉じる。L2 `the_fast_switcher_leaves_out_the_windows_that_went`、`the_fast_switcher_chooses_a_window_that_is_there`。switcher(E13)は同じ `Round` を使うが、この波では変えていない(J-1261)。
- **Q3-5**: fast-switcher のキーは巡りのキーを先に見て、そうでない Escape は `cancel_overview`。L2 `escape_closes_a_fast_switcher_bound_to_other_keys`。
- **時々の落ち 1**(`a_token_activates_until_its_deadline_only`): 原因は試験の activation の時計が実時計で、トークンを作ってから要求までに 1 ms を越えて止められると期限を越えたこと(`app::activation::tests` を `--test-threads=64` で 300 回: 8 回落ちた)。試験の activation の時計を最初の読みで止め、`age_activation` だけで進むようにした。赤は 2 ms の sleep を入れた同じ試験(決まって落ちる)。
- **時々の落ち 2**(`while_the_host_is_away_its_keys_do_what_floating_policy_binds_them_to`): 原因は、同じプロセスで子を起こす試験(`app::launch`、`app::ime_service`、`app::xwayland::sockets`)の fork が、exec までの間ホストの socket の写しを持ち、`FakePolicy` の drop(close)が切断にならないこと(kokeWM の側は `WouldBlock` を読み、`readable()` が真)。policy の試験だけを 300 回では 0 回、子を起こす試験と一緒に 300 回では 182 回落ちた(同じ形の兄弟の試験 7 本も)。`FakePolicy` の `Drop` で `shutdown(Both)` するようにした。赤は socket の写しを持ったまま drop する L0 `a_host_dropped_hangs_up_while_a_copy_of_its_socket_lives`。
- 直した後に同じ条件でそれぞれ 300 回、落ちなし(`target/m4/wave5/MIN-logs/clean-*.log`)。
