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
| 画像の書き出しを待つもの（`app::screenshot::tests`、`tty::gpu_tests::combinations::hand::h01_…`） | 書き出しは `sync_all` でディスクへの反映を待つ。ディスクが混んでいると、テストの期限（約 10 秒）に間に合わない。2026-12-27 に、ほかのビルドの書き込みで 1 回の反映に 3〜8 秒かかっているときに `h01_…` が失敗した。`headless::gpu_tests::shots` は、スプールを本番と同じくメモリ上に置いて直した |
| `tty::gpu_tests::power` のうち `dpms_timeout = 1` を使うもの（`the_dpms_timeout_…` など） | 起動に 1 秒以上かかると、テストが見始める前にモニターが消灯する。負荷平均が 40 を超えた 2026-12-27 の実行で 2 件失敗した |
