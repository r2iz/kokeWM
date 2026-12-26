<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 失敗することが分かっている GPU テスト

2026-12-25 に Intel Arc A770 で `app::tty::gpu_tests` の全件に加え、ガラス、ミラー、閉じるアニメーション、カーソル、デバイスのテストを実行した。全 524 件中 15 件が失敗した。このうち 14 件は、2026-12-24 の機能を追加する前の `bf53e7a1` でも失敗した。修正したテストは一覧から削除し、残っているものだけを載せる。

## 原因が分かっていないもの

| テスト | 症状 |
|---|---|
| `device_lost::a_live_cursor_in_motion_goes_on_across_a_loss` | 作り直したデバイスの最初のフレームで、波紋を塗りつぶす色が合わない。10 秒でタイムアウトすることもある |
| `window_layers::bent::glass_gpu_tests::a_bent_windows_subsurface_at_a_negative_half_pixel_lies_in_its_glass_hole_on_the_gpu` | 前提とするウィンドウツリーの原点が、x = 104 ではなく 63 になる |
| `windows::closing::gpu_tests::a_rounded_windows_ghost_keeps_its_corners_on_the_gpu` | 閉じる途中の角の色が期待値と合わない |
| `windows::closing::gpu_tests::a_refused_rounded_ghosts_surfaces_keep_their_corners_on_the_gpu` | テスト終了時に GPU オブジェクトが残っている |

## 負荷が高いと失敗することがあるもの

- `power::kokectl_powers_the_heads_off_and_on` — 最初のフレームに続くフリップを待つため、消灯が遅れる。
- `toggles_switch_the_color_and_a_refused_first_frame_rolls_back` — 実時間 600 ms 以内に 2 回の切り替えが完了することを前提にしている。
- `effects::glass_gpu_tests::a_glass_past_the_area_keeps_its_blur_and_is_refreshed_through_the_app` — GPU が使用中だと失敗する。同じ GPU でゲームが動いているときに 1 回失敗し、単独では 8 回とも成功した。
