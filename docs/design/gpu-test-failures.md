<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 失敗することが分かっている GPU テスト

2026-12-27 の時点で、毎回失敗する GPU テストは、e2e を除いて残っていない。2026-12-25 から見つかっていたものはすべて直した。ここには、負荷によって失敗することがあるものだけを載せる。

## 負荷が高いと失敗することがあるもの

単独で通ることを確かめてから、全体を取り直す。`scripts/check.sh` には `RUST_TEST_THREADS=6` を付ける。

| テスト | 分かっていること |
|---|---|
| `effects::glass_gpu_tests::a_glass_past_the_area_keeps_its_blur_and_is_refreshed_through_the_app` | GPU が使用中だと失敗する。同じ GPU でゲームが動いているときに 1 回失敗し、単独では 8 回とも成功した |
| `app::ui::drive::tests::loop_audit::over_many_loops_the_main_thread_builds_no_worker_tree_and_drops_no_revision` | 2000 周のうちにレイアウトのワーカーが追いつくことを前提にしている。`app::ui` などを並列に 9 回動かしたうち 1 回失敗し、単独では 10 回とも成功した |
| `app::agent::tests::offered_window_gets_only_post_presentation_input_until_reclaimed` | 原因は調べていない。`scripts/check.sh` の全件の中で 1 回失敗し、単独では 8 回とも成功した |
| `app::headless::gpu_tests::text_shadows::text_shadow_masks_are_uploaded_again_after_device_losses` | 原因は調べていない。ロードアベレージが 30 前後のときに 1,663 件を続けて動かして 1 回失敗し、同じビルドの単独では 12 回とも成功した。3 回起こすデバイスロストの 1 回目で、作り直した後の影のマスクのテクスチャが 8 枚あった（`loss 1: the masks uploaded again`、ロストの前は 6 枚）。その直前の検査（デバイスが 1 つだけであること、3 つの出力の絵が元と同じに戻ること）は通っていた |
| 画像を `TMPDIR` に書いて待つもの（`app::portal::tests::only_the_portal_backend_takes_screenshots_on_a_private_bus`、`app::screenshot::bus_tests`、`app::headless::gpu_tests` の `a_screenshot_shows_what_each_output_shows` と `a_picks_cover_is_on_the_screen_and_in_no_capture` など） | 書き出しは `sync_all` を待つ。ゲートの `TMPDIR` はディスク上にあるので、反映に時間がかかると期限に間に合わないはずだが、実際に失敗したことはまだない。`h01_…` などこの原因で失敗したものは、書く先を `/dev/shm` にして直した |

## 負荷が高いと失敗することがある e2e

2026-12-27 から 28 にかけて、ロードアベレージが 10〜25 でディスクも混んでいるときに、落ちたテストだけをくり返した。「前」は `sim1222/cursor-plane`、「後」は 4 本を合わせた `sim1222/drawing-wave` で、数字は「失敗した回数 / 動かした回数」。製品のコードが同じでも、全体を 2 回動かすと、1 回目と 2 回目で違うテストが失敗した。

| テスト | 前 | 後 | 分かっていること |
|---|---|---|---|
| `nested_user_shader_device_lost` | 4/4 | 3/3 | CPU の見張りが、利用者のシェーダを使うエフェクトを止める。1 フレームの中央値は、前が 51〜60 µs、後が 56〜66 µs |
| `nested_user_shader_draws_an_opening` | 2/4 | 2/3 | 同じ見張り。C# のホストが応答せずに切られたこともある |
| `nested_user_shader_quarantined_after_a_kill` | 1/4 | 0/3 | C# のホストが応答せずに切られる |
| `nested_tier_switch_4_3_4` | 2/4 | 1/3 | CPU の見張りが expo を閉じる。開く動きのフレームが下限の 12 枚に届かないこともある |
| `nested_tier3_host_on_tier4_compositor` | 1/5 | 3/13 | 上と同じ。主ループが 18 秒止まったこともある（ログの並びからは、試用の印 `trial/` を書き終えるのを待っていたと読める。時間は測っていない） |
| `nested_pacing_p1_p2_prime_p4_with_vkcube` | 3/10 | 5/9 | ホストの 1 周期に間に合ったフレームが 99% に届かない。負荷が近いときの 6 回ずつでは、前が 3 回、後が 4 回失敗し、1 フレームにかかった時間の中央値は前が 4.8〜7.1 ms、後が 5.1〜6.5 ms。負荷が 40 前後のときは、後で 6 回中 5 回失敗した |
| `nested_policy_ui_glass_sample`、`nested_tier_switch_5_4_5` | 0/4 | 0/3 | 全体の実行で 1 回ずつ失敗した。前者は、C# のホストが 15 秒ほど応答せずに切られた |
| `nested_pattern_exact_gles2_s150_fixed1` | - | 0/5 | 全体の実行で 1 回失敗した。ホストの sway の画面が黒いまま変わらず、描き直させると正しい絵が出る。テストは、書き込みのフェンスが残っているときだけこれを許すが、このときは済んでいた |
| `nested_acceptance_clients`、`nested_ime_skk_held_keys_neither_stick_nor_repeat_forever` | - | 0/5 | 全体の実行で 1 回ずつ、起動が 30 秒に収まらなかった（`no READY line within 30s`）。ほかのテストでも起こりうる |

CPU の見張り（`fx/cpu_watch.rs`）の上限は、宣言したエフェクトが 1 フレーム 50 µs、overview が 150 µs、どちらも 1 回の評価は 868 µs で、製品のための値である。e2e は debug ビルドの kokeWM を動かすので、負荷の高い機械ではこれを超えやすい。上限はそのままにして、e2e の kokeWM を最適化してビルドするか、e2e でだけ見張りを外すかは、まだ決めていない。
