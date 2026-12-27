<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 失敗することが分かっている GPU テスト

2026-12-27 の時点で、毎回失敗する GPU テストは残っていない。2026-12-25 から見つかっていたものはすべて直した。ここには、負荷によって失敗することがあるものだけを載せる。

## 負荷が高いと失敗することがあるもの

単独で通ることを確かめてから、全体を取り直す。`scripts/check.sh` には `RUST_TEST_THREADS=6` を付ける。

| テスト | 分かっていること |
|---|---|
| `effects::glass_gpu_tests::a_glass_past_the_area_keeps_its_blur_and_is_refreshed_through_the_app` | GPU が使用中だと失敗する。同じ GPU でゲームが動いているときに 1 回失敗し、単独では 8 回とも成功した |
| `app::ui::drive::tests::loop_audit::over_many_loops_the_main_thread_builds_no_worker_tree_and_drops_no_revision` | 2000 周のうちにレイアウトのワーカーが追いつくことを前提にしている。`app::ui` などを並列に 9 回動かしたうち 1 回失敗し、単独では 10 回とも成功した |
| `app::agent::tests::offered_window_gets_only_post_presentation_input_until_reclaimed` | 原因は調べていない。`scripts/check.sh` の全件の中で 1 回失敗し、単独では 8 回とも成功した |
| e2e の `nested_stages_tier4::nested_tier3_host_on_tier4_compositor`、`nested_tier_switch_4_3_4` | 開いた expo を CPU の見張りが閉じる（`a declared overview mode took more than …`）。上限の 868 µs は製品の値だが、e2e は debug ビルドで動くので、負荷が高いと超える。ディスクが混んでいるときに主ループが止まって失敗したこともある（ログの並びからは、試用の印 `trial/` を書き終えるのを待っていたと読める。時間は測っていない）。開く動きのフレームが下限の 12 枚に届かないこともある。前者を繰り返した結果は、`sim1222/cursor-plane` で 5 回中 1 回の失敗、4 本を合わせた後で 5 回中 3 回の失敗と、別の時間に 8 回とも成功 |
| e2e の `nested_pattern::nested_pattern_exact_gles2_s150_fixed1` | ホストの sway の画面が黒いまま変わらないことがある。ホストに描き直させると正しい絵が出る。テストは、書き込みのフェンスが残っているときだけこれを許す。フェンスが済んだ状態で 1 回起き、単独では 5 回とも成功した |
| e2e の起動待ち（30 秒） | ディスクが混んでいると、kokeWM の起動が 30 秒に収まらず `no READY line within 30s` で失敗する |
