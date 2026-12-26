<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 失敗することが分かっている GPU テスト

2026-12-25 に Intel Arc A770 で `app::tty::gpu_tests` の全件に加え、ガラス、ミラー、閉じるアニメーション、カーソル、デバイスのテストを実行した。全 524 件中 15 件が失敗した。このうち 14 件は、2026-12-24 の機能を追加する前の `bf53e7a1` でも失敗した。以下はその中でまだ直っていないものだ。修正したテストは一覧から削除する。

## 最初のフレームの次に、もう 1 枚のフレームが並ぶ

テストでは、最初のフレームの後に保留中のフリップがないと仮定して記録を比較する。実際にはもう 1 枚がキューに入ることがある。

電源とスリープ復帰のテストは、`first_frame_alone` で最初のフレームだけの状態にしてから始めるように修正した。次の 8 件も同じ方法で修正できる見込みだ。

`app::tty::gpu_tests` の 7 件:

- `a_failed_activation_is_retried_then_ends_the_session`
- `a_failed_resume_ends_the_session_with_exit_code_1`
- `a_second_activation_while_active_changes_nothing`
- `a_vt_round_trip_is_asked_after_the_delay_rearmed_on_resume_and_stops_after_the_third`
- `an_activation_while_a_retry_is_due_resets_the_device`
- `an_activation_whose_hdr_state_kms_refuses_is_retried_with_sdr`
- `without_debug_flags_an_idle_output_draws_nothing_more`

`app::tty::gpu_tests::state_tables` の 1 件:

- `a_hotplug_of_another_head_changes_nothing_of_this_heads_overlay_and_cursor_planes`

## 原因が分かっていないもの

| テスト | 症状 |
|---|---|
| `device_lost::a_live_cursor_in_motion_goes_on_across_a_loss` | 作り直したデバイスの最初のフレームで、波紋を塗りつぶす色が合わない。10 秒でタイムアウトすることもある |
| `device_lost::color::ten_losses_with_color_windows_on_the_screens` | デバイスロスト後に集計すると、取り付けた DMA-BUF が 2 枚解放されずに残る。何回目で失敗するかは一定しない |
| `device_lost::color::a_loss_at_each_failure_stage_with_color_windows_on_the_screens` | 同上 |
| `headless::gpu_tests::shader_losses::an_identity_users_shader_keeps_a_rounded_windows_crossfade_round` | クロスフェードを始める前の確認で失敗する。表示中のウィンドウの左下で、クライアントの角が切り抜かれていない。2026-12-27 に見つけた。毎回失敗し、この日の変更を入れる前の状態でも失敗した |

## 負荷が高いと失敗することがあるもの

- `power::kokectl_powers_the_heads_off_and_on` — 最初のフレームに続くフリップを待つため、消灯が遅れる。
- `toggles_switch_the_color_and_a_refused_first_frame_rolls_back` — 実時間 600 ms 以内に 2 回の切り替えが完了することを前提にしている。
- `effects::glass_gpu_tests::a_glass_past_the_area_keeps_its_blur_and_is_refreshed_through_the_app` — GPU が使用中だと失敗する。同じ GPU でゲームが動いているときに 1 回失敗し、単独では 8 回とも成功した。
- `app::ui::drive::tests::loop_audit::over_many_loops_the_main_thread_builds_no_worker_tree_and_drops_no_revision` — 2000 周のうちにレイアウトのワーカーが追いつくことを前提にしている。`app::ui` などを並列に 9 回動かしたうち 1 回失敗し、単独では 10 回とも成功した。
- `app::ui::drive::tests::loop_budget::the_combined_main_loop_runs_its_scenario_and_reports_each_share` — デフォルトのスライドが動いたことも確認する。CPU 時間の監視は、評価 1 回が 868 µs を超えるとエフェクトを止める。負荷が高いとこれを超え、スライドが途中で終わると見ている。負荷平均が 23〜29 のとき、単独でも 5 回のうち 4 回失敗した。
- `headless::gpu_tests::shader_losses::a_loss_with_more_fills_than_the_budget_spreads_their_redraws` — デバイスを作り直した後もエフェクトが続くことを前提にしている。最後のフレームから 250 ms (`MAX_SIM_ADVANCE`) を超えるとシミュレーションが終端まで飛び、エフェクトはそこで終わる。負荷が高くて作り直しに時間がかかると起きる。2026-12-27 に 14 回のうち 1 回失敗し、ロスの前に 350 ms 止めると同じ失敗になることを確かめた。
- `app::agent::tests::offered_window_gets_only_post_presentation_input_until_reclaimed` — 原因は調べていない。`scripts/check.sh` の全件の中で 1 回失敗し、単独では 8 回とも成功した。
- `app::screenshot::tests` のうち画像の書き出しを待つもの — 10 秒の期限に間に合わないことがある。全件を並列に動かしたときに失敗し、単独では 3 回とも成功した。
