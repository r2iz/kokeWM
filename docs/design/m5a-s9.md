<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# S9 の TTY テストとログの判定基準

スキャンアウト、カーソル、VRR を実機で検証するための記録。[実行スクリプト](../../scripts/tty-run.sh)と[レポートのテスト](../../crates/kokewm/tests/e2e/tty_report/s9.rs)から参照している。

## 1. 共通の手順

### 1.1 セッション名とテスト名

| セッション | シナリオ | 実行順 |
|---|---|---|
| S9-1 プレーンと同期 | `s9-1` | `s9-check`、`s9-cursor`、`s9-scanout`、`s9-holds`、`s9-feedback`、`s9-capture`、`s9-effects`、`s9-hygiene` |
| S9-2 VRR と時間 | `s9-2` | `s9-check`、`s9-vrr`、`s9-vrr-toggle`、`s9-vrr-cursor`、`s9-sched`、`s9-hygiene` |
| S9-3 色とセッション復帰 | `s9-3` | `s9-check`、`s9-hdr`、`s9-edges`、`s9-config`、`s9-lost`、`s9-hygiene` |
| S9-4 連続使用 | `s9-4` | `s9-check` の後に `s9-use` を合計 2 時間実施する。`s9-use` は 1 回で実施しても 2 回に分けてもよい |

S9-1〜3 は各約 60 分、S9-4 の `s9-use` は合計 2 時間を目安とする。途中で失敗したらその時点で止める。修正後の再テスト（S9-R）では新しいビルドの `s9-check` を先頭に置き、例えば `s9-check s9-scanout s9-holds` の順に実行する。

### 1.2 実行前のチェック

- テストビルドに埋め込んだ ID と `tty-run.sh --build-id` が一致し、セッションの設定で `kokewm --check-config` が通ることを確認する。
- 同じビルドの E2E と `headless_scheduler_ab` の結果は `target/m5a/s9/gate-<ID>.txt` で確認する。`pacman -Q` の結果を `target/m5a/s9/pacman-q-<ID>.txt` と比較し、Mesa、Vulkan、カーネル、ポータル、PipeWire、WirePlumber、OBS のバージョンが変わっていないことを確認する。
- 通常プロファイルの Firefox や VR ランタイムを終了しておく。`vrrtest`、`weston-simple-dmabuf-egl`、`weston-simple-dmabuf-feedback`、`vkcube`、`obs`、`grim`、`swaylock` を用意する。
- 実行前にスクリプトが表示する終了手順と PID ファイルの場所を確認する。通常は Mod+Shift+E を 2 秒以内に 2 回押す。作業中のファイルは先に保存する。

### 1.3 ビルドとログの対応

各実行の `artifacts.txt` にビルド ID、コミット、`kokewm`、`kokectl`、設定、Smithay のリビジョン、パッチのハッシュを記録する。修正後はビルド ID が変わるため、以前の結果と混ぜない。

## 2. テストごとの操作

### 2.1 S9-1 プレーンと同期

`s9-check` の 30 秒間に HDMI-A-2、DP-2、DP-4 の順でポインタを動かす。各出力でカーソルプレーンを使用するために必要な操作である。

| テスト | 操作と確認項目 |
|---|---|
| `s9-cursor` | 出力の境界、foot のテキスト、Firefox のリンク上でカーソルを動かし、`kokectl debug frames` を確認する。サイズ 48 でも繰り返す |
| `s9-scanout` | DP-4 と DP-2 で全画面表示に切り替え、primary と overlay の割り当てを確認する |
| `s9-holds` | 全画面表示と解除を 50 回以上繰り返し、前後のリソース数を比較する |
| `s9-feedback` | 全画面とウィンドウ表示で DMA-BUF feedback の tranche を比較する |
| `s9-capture` | キャプチャの開始前、実行中、終了後でプレーンの割り当てを比較する |
| `s9-effects` | エフェクトの実行中と終了後のスキャンアウトを確認する |

### 2.2 S9-2 VRR とフレーム時間

DP-2 の `vrr: on-demand` と範囲を `kokectl output status` で確認する。全画面への切り替え、短時間の再切り替え、ロック、カーソルだけの移動を試す。`s9-sched` では全画面表示を避け、通常のターミナルやブラウザを使いながら予測の有無を比較する。

### 2.3 S9-3 色とセッション復帰

`s9-hdr` では HDR と SDR を往復する。`s9-edges` ではロック、DPMS、出力の再接続を試す。`s9-config` で出力設定を確認し、`s9-lost` では復旧後にテストウィンドウが `done` を表示してから終了する。

### 2.4 S9-4 と S9-R

`s9-use` は 2 時間連続または 2 回に分けて実施する。再テストでは影響を受ける項目に加え、失敗した項目を再実行する。

## 3. `tty_report` の判定基準

### 3.1 集計単位

出力ごとにプレーンの使用数、VRR の遷移、表示までの時間を集計する。`require` は合否に使い、`note` は診断用の記録とする。

### 3.2 ログと合格条件

```text
planes DP-2: frames 8640 | primary composited 8020, scanout 620 (surfaces 2) | overlay taken 0/0 | cursor plane 8600, composited 40 (HdrOutput 0, TooLarge 40), not-taken 0 (bo 0, fb 0, copy 0, claim 0, test 0)
```

- `s9-check` では各出力で `cursor plane` の使用回数が 1 回以上になる。`s9-cursor` ではカーソルプレーンを要求したフレームの過半数で実際にそのプレーンを使う。
- `s9-scanout` では DP-4 と DP-2 で `primary scanout` と `overlay taken` を確認する。`ZERO_COPY` は実際に割り当てた surface にだけ通知する。
- `s9-holds` の開始時と終了時で `app.scanout_holds` とフレームバッファ数が一致する。
- キャプチャ、エフェクト、HDR、ロック、DPMS オフの間は該当出力の直接スキャンアウトが 0 になる。エフェクト終了後は 1 秒以内に復帰する。HDR ではカーソルを合成する。
- デバイスロスト後に `gpu recovered` があり、`gpu.devices` は 1 に戻る。

```text
vrr DP-2: requested 31, prepared 31, queued 31, applied 31, refused 0, modesets 0 | applied 63.2 s: intervals 3790, p50 16.67 ms, p95 16.91 ms, within 16.67±1 ms 97.4 % | exits 31 (debounce 500 ms: 29, forbidden 2), cooldown re-entries 1
```

全画面表示で `applied` になり、解除後 500 ± 100 ms で VRR が無効になる。`refused` は 0 で、切り替えによる modeset は発生しない。静止した画面でカーソルだけを動かす 10 秒間のフリップは、VRR の下限周波数 × 10 + 1 回以内とする。

```text
scheduler DP-2 predictive=on  (4 x 120 s): commit->shown p50 4.1 p95 6.8 p99 7.4 ms | input->shown p50 … | target->shown p50 … | misses 0.04 % (kokeWM cpu 3, gpu 1, late-commit 12, unknown 0 of 69120 flips)
scheduler DP-2 predictive=off (4 x 120 s): …
```

60 Hz の出力でコミットから表示までの p50 が予測なしより 5 ms 以上短く、DP-2 でも悪化しないことを確認する。p99 の増加は 1 リフレッシュ以内。取りこぼし率の増加には上限を設ける。予測なしで測定した 4 区間のばらつきを 2 倍し、0.1 % と比べて大きい方を上限とする。

### 3.3 ログと統計の対応

出力ごとに `frame_id` と primary、overlay、cursor、VRR の各列を確認する。VRR は `requested`、`prepared`、`queued`、`applied` を区別する。切り替えの結果はログの該当区間と照合する。

### 3.4 連続使用の比較基準

`NotTaken` の率は `s9-cursor`、取りこぼし率は `s9-sched` の `predictive=on` と比較する。目安はそれぞれ基準値の 2 倍 + 0.1 % 以内。同じビルドの結果を使い、レポートに数値だけが載る場合は手動で比較する。

### 3.5 レポートのテスト

サンプルの統計とログで、各判定の境界値、記録の欠落、区間の切り替えを検証する。

### 3.6 セッションの集計

`KOKEWM_TTY_RUN` に複数の実行ディレクトリを指定して `tty_run_report` を実行する。集計結果は最後の実行ディレクトリと同じ階層の `s9-summary.txt` に出力する。
