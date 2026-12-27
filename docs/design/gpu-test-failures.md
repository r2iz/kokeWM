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
