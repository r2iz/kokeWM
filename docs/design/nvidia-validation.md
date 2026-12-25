<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# NVIDIA での回帰テストと計測

## 実機テスト

`cargo-nextest`、Khronos Validation Layer、オフラインでビルドできる依存関係と Adwaita カーソルを用意する。検証レイヤーが標準の検索先にない場合は、その JSON があるディレクトリを `VK_LAYER_PATH` に、共有ライブラリがあるディレクトリを `LD_LIBRARY_PATH` に追加する。テストは実際の GPU を使用する。同じ target でテスト中に再ビルドすると実行ファイルが置換されるため、ビルドとテストを直列に行う。

```sh
scripts/check-nvidia.sh --smoke
scripts/check-nvidia.sh
KOKE_GPU_NODE=/dev/dri/renderD129 scripts/check-nvidia.sh -E 'test(yuv) | test(ycbcr) | test(explicit_sync) | test(scanout)'
```

NVIDIA の render node が一つなら自動選択する。引数なしでは koke-gpu、koke-render、kokewm-core の通常の試験から Intel DG2 と INTEL_DEBUG に依存する旧 spike_gate を除く。`--smoke` は描画、同期、表示経路と復旧の重点試験を選択する。その他の引数は nextest に渡す。TTY 試験の KMS と座席は模擬で、Vulkan と GBM は実機を使用する。

専用の隔離された GitHub Actions ランナーに `self-hosted`、`linux`、`nvidia`、`kokewm` を付け、リポジトリ変数 `KOKE_NVIDIA_RUNNER` を `enabled` にする。ランナー側にツールと依存関係を用意する。フォークの `nvidia` に push すると対象コミットのスモークテストを行う。毎週火曜 03:23 JST と手動実行時は全件も実行する。既定ブランチ `main` からの起動でも検証するコードは `nvidia`。PR はトリガーに含めない。2枚目の GPU がある場合はリポジトリ変数 `KOKE_GPU_PEER` にその render node の絶対パスを指定すると、別 GPU のバッファへの出力も試験する。

## 描画と同期

NV12 と P010 のテストは Y と UV の両方を元のコード値と比較する。620.85.02 で書き込みと読み取りを個別に切り替えたところ、片方だけをネイティブ配置にした場合も色差が不一致だった。両方で同じ modifier を指定し、両面の配置が一致する場合に既存のシェーダーを使う。色差面の追加コピーは行わない。色差面の位置と輝度面の行幅から縦方向の余白を含む高さを推定できる場合、最大512行の追加を許し、偶数行に絞って二分探索する。両面の位置と行幅が一致し、バッファサイズ内に収まる場合だけ取り込む。圧縮 YUV は広告対象外。

複数 GPU の検証では、LINEAR へ描画できる側を送信元に指定する。次の例は Intel から NVIDIA への ARGB8888 の初回描画と部分更新を、別の Vulkan デバイスで読み戻して画素とフェンスを調べる。

```sh
KOKE_GPU_NODE=/dev/dri/renderD128 KOKE_GPU_PEER=/dev/dri/renderD129 \
  scripts/check-gpu.sh -p koke-gpu --test gpu_tests --run-ignored only -E 'test(cross_gpu_linear)'
```

この試験は DMA-BUF の暗黙同期を使う。Wayland の明示同期は上記の `explicit_sync` 試験で確認する。通常は描画と KMS に同じ GPU を使う。

### 別の GPU に接続された画面に出力する実験

`KOKE_GPU_NODE` で描画側、`KOKE_KMS_NODE` で出力側の primary node（例 `/dev/dri/card1`）を選ぶ。出力側にモニターを接続し、TTY セッションの起動前に指定する。利用できるのは出力側が確保できて描画側がインポートできる LINEAR の 8 bit SDR のみ。異なるカード間でクライアントの直接表示は使わない。NVIDIA が LINEAR に直接描画できない場合、表示バッファごとに保持したブロックリニア画像から GPU 上で毎回全画面をコピーする。完了フェンスにはコピーを含む。両カードの出力を同時に駆動する機能はない。

次の試験では相手側が SCANOUT と RENDERING の用途で確保した XRGB8888 と ARGB8888 の GBM バッファに描画し、部分更新後の画素と同期を検査する。コネクターや KMS の実際の切り替えは行わない。

```sh
KOKE_GPU_NODE=/dev/dri/renderD129 KOKE_GPU_PEER=/dev/dri/renderD128 \
  scripts/check-nvidia.sh --run-ignored only -E 'test(cross_gpu_scanout)'
```

## 表示と性能

単一出力の実セッションで `scripts/check-nvidia-display.sh --fullscreen` を手動実行すると、mpv で 90 fps のテスト映像を全画面表示する。VRR を off、always、on-demand の順で試し、設定を保存せずに元のモードに戻す。各区間の fresh と direct はカウンターの差分で、直接表示が一度もない場合は失敗を返す。applied は KMS 設定の適用結果を示す。パネルの実際の追従はモニターの周波数表示でも確認する。

NVIDIA の非圧縮ブロックリニア RGB8 バッファでは、カーソル以外の要素が一つで色変換やキャプチャなどの制約がなく、プライマリプレーンが該当形式をサポートすれば、合成用バッファと異なるブロック高さやチャネル順序も試す。KMS の検査で拒否された場合は合成する。

HDMI Forum VSDB に記録された VRR の最小・最大周波数を読み取る。`kokectl output status` の `range` が `hdmi-forum` でも、実際の有効状態は `applied` で確認する。異なる範囲が併記されている場合は VRR を使わない。

直接表示の切り分けには起動時に `KOKEWM_LOG=info,kokewm_core::planes=trace` を指定する。`plane selection` の `fullscreen_block` と `candidate` は合成前の判定。`queued planes` の `primary_allowed` はそのフレームで直接表示を許可したか、`primary_scanout` は実際にクライアントのバッファを選んだかを示す。ログは毎フレーム出るため、性能測定時には無効にする。

稼働中のセッションで `scripts/nvidia-snapshot.sh 30` を実行すると約 1 秒ごとに 30 回記録する。出力モードは変更しない。比較する場合は同じ解像度・リフレッシュレート・負荷で、全画面とウィンドウ表示、画面共有の開始前後、圧縮の許可と禁止を分けて採取する。

- `kokectl debug frames` の時間は直近のフレームの集計。絶対目標誤差は固定リフレッシュ時の推定目標とのずれで、早着と遅延の両方を含む。更新のない時間も flip 間隔に含まれる。
- `KOKEWM_LOG=info,koke_gpu::transfers=trace` を起動時に指定すると、送信に成功した単位で `upload_bytes` と `readback_bytes` を記録する。行のパディングは含めない。たとえば 30 秒間の色なしログなら `scripts/nvidia-transfers.sh 30 < interval.log` で論理的な転送量と毎秒の MB 数を集計できる。シェーダーの読み書きや KMS の走査は含まない。
- `debug census` はリソースの数と追跡バイト数。`nvidia-smi` のメモリ使用量と使用率はデバイス全体の値である。実際の転送量や圧縮率をこれらから推定しない。
- VRR は `kokectl output status` の範囲と有効状態を確認する。HDR は HDR10 対応の出力で PQ 階調と SDR 白を合成時と直接表示時に比較する。画面共有への切り替え時も確認する。

## GLES の判断

今回の NVIDIA 向け変更は Vulkan を維持する。既存の DMA-BUF、色変換、同期と描画検証を共有でき、対象の RTX 5070 Ti で Vulkan が利用できる。GLES 専用の対象機器や Vulkan で満たせない要件が出た時点で、シェーダー、HDR、同期、テストの移植コストを再評価する。

## 2026-12-25 の確認結果

RTX 5070 Ti と Intel の実機で、NVIDIA から Intel の LINEAR バッファへの初回描画・部分更新・フェンスを確認した。Intel 側は全端子が未接続のため、Intel のディスプレイへの表示は未確認。NVIDIA の NV12 と P010 では、1920×1280 のバッファから 1920×1080 を取り込む試験で、余白が混入しやすい右下の画素を参照画像と比較した。

直接表示の変更を入れる前の稼働セッションでは、2560×1440、143.969 Hz の HDMI 出力で 90 fps の映像を全画面再生した。VRR の off、always、on-demand で適用状態は順に off、on、on。終了時は on-demand のまま off に戻った。観測区間の flip は約144 Hz で、初回から最終サンプルまでの fresh_frames の増分は 1372、direct_scanout の増分は 0。新しい直接表示経路とパネルの追従は、変更後の TTY セッションで再検証が必要。

## RTX 5070 Ti での計測例

2026-12-22、ドライバ 620.85.02、HDMI-A-2、2560×1440 SDR。稼働中の `23c29cc` ベースのセッションで Wayland の vkcube を FIFO、640×480 のウィンドウで実行し、モードごとに 4 秒後の `kokectl debug frames` を採取した。別の GPU 試験も並行していた。各行は直近 120 フレームで、表示間隔を取得できたのは 119〜120 区間。変更後のバイナリの性能や長時間の安定性を示す値ではない。

| 周波数 | 表示間隔 P50 | 表示間隔 P99 | GPU 合計 P99 | タイマー遅延 |
|---|---:|---:|---:|---:|
| 59.951 Hz | 16.679 ms | 16.962 ms | 0.041 ms | 0 |
| 119.998 Hz | 8.333 ms | 8.540 ms | 0.029 ms | 0 |
| 143.969 Hz | 6.943 ms | 7.032 ms | 0.024 ms | 0 |

59.951 Hz に戻し、mpv の Wayland Vulkan 出力で全画面の 2560×1440、60 fps の testsrc2 を表示した。再生開始 2 秒後から 5 秒後の増分は fresh_frames が 180、direct_scanout が 0。稼働版にはプレーン判定ログの追加が入っていないため、対象外となった理由は未特定。

`modetest -M nvidia-drm -p` に出た NVIDIA ブロックリニア形式はすべて COMPRESSION=0 だった。HDMI Forum VSDB の範囲は 48〜144 Hz、KMS の vrr_capable は 1。HDR の TEST は EDID に HDR Static Metadata Type 1 がないため拒否された。

## 回帰試験での残件（2026-12-22）

Intel 専用の旧 spike_gate を除いた 8,453 件中 8,418 件が成功、35 件が失敗した。修正後は失敗項目と変更箇所を対象に再実行した。全件の再実行はしていない。最後に残った 25 件を同じテストバイナリで比較したところ、NVIDIA で 22 件が失敗した。GPU による再現性は実行時の負荷にも左右される。

HDR 切り替え試験では XR30 の確保失敗を Smithay がエラーとして記録し、AR30 へのフォールバック時に期待した警告以外のログが残る。終了アニメーションでは装飾付きのリサイズ直後に最新の青いバッファが黒く見えた。いずれも判定を緩めていない。

| kokewm-core のテスト | Intel でも失敗 |
|---|---|
| `app::headless::gpu_tests::shader_losses::an_identity_users_shader_keeps_a_rounded_windows_crossfade_round` | はい |
| `app::headless::gpu_tests::shots::a_window_shot_at_a_fractional_scale_keeps_its_frame_and_shadow` | はい |
| `app::overview_draw::gpu_tests::cards::a_decorated_card_turned_back_is_measured_over_its_band_on_the_gpu` | はい |
| `app::overview_draw::gpu_tests::cards::a_rounded_cards_images_let_go_for_its_refused_client_layer_wake_no_frame_on_the_gpu` | はい |
| `app::tty::gpu_tests::a_failed_activation_is_retried_then_ends_the_session` | はい |
| `app::tty::gpu_tests::a_failed_resume_ends_the_session_with_exit_code_1` | はい |
| `app::tty::gpu_tests::a_second_activation_while_active_changes_nothing` | はい |
| `app::tty::gpu_tests::a_vt_round_trip_is_asked_after_the_delay_rearmed_on_resume_and_stops_after_the_third` | はい |
| `app::tty::gpu_tests::an_activation_while_a_retry_is_due_resets_the_device` | はい |
| `app::tty::gpu_tests::an_activation_whose_hdr_state_kms_refuses_is_retried_with_sdr` | はい |
| `app::tty::gpu_tests::device_lost::a_live_cursor_in_motion_goes_on_across_a_loss` | はい |
| `app::tty::gpu_tests::power::a_head_powered_off_stays_off_after_a_vt_round_trip` | はい |
| `app::tty::gpu_tests::power::a_head_powered_on_is_flipped_by_an_event_without_a_time` | はい |
| `app::tty::gpu_tests::state_tables::a_hotplug_of_another_head_changes_nothing_of_this_heads_overlay_and_cursor_planes` | はい |
| `app::tty::gpu_tests::toggles_switch_the_color_and_a_refused_first_frame_rolls_back` | はい |
| `app::tty::gpu_tests::wake::a_crtc_without_a_mode_after_the_suspend_is_driven_again` | はい |
| `app::tty::gpu_tests::wake::a_wake_drives_the_head_again_in_full_and_reads_it_back` | はい |
| `app::tty::gpu_tests::without_debug_flags_an_idle_output_draws_nothing_more` | はい |
| `app::window_layers::bent::glass_gpu_tests::a_bent_windows_subsurface_at_a_negative_half_pixel_lies_in_its_glass_hole_on_the_gpu` | はい |
| `app::windows::closing::gpu_tests::a_ghost_after_a_dmabuf_commit_no_frame_drew_shows_it_on_the_gpu` | いいえ |
| `app::windows::closing::gpu_tests::a_refused_rounded_ghosts_surfaces_keep_their_corners_on_the_gpu` | はい |
| `app::windows::closing::gpu_tests::a_rounded_windows_ghost_keeps_its_corners_on_the_gpu` | はい |
