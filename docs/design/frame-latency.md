<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# TTY のフレーム遅延と提示間隔

`kokectl debug frames` で出力ごとの直近 5 件を確認する。TTY では各フレームの下に計測値をミリ秒で表示する。`--stats` や設定変更は不要。計測値をスケジューラや VRR の制御には使わない。

表示例（説明用の数値）

```text
  CLOCK_MONOTONIC: first applied client commit, render start, submit (present return), DRM flip timestamp (kernel estimate)
  frame 42: no GPU work
    flip measured (fixed), commit→submit 2.000 ms, render→submit 0.400 ms, submit→flip 3.200 ms, interval 8.333 ms, flip−estimated target +0.100 ms
```

IPC の要求は `{"request":"debug_frames"}`。応答の `outputs[].frames[]` は出力ごとに最大 120 件を古い順に持つ。既存の `frame` と `t_render_ns` に加え、TTY でキューに入ったフレームに `timing` が付く。GPU の処理がないフレームでも計測する。キャプチャだけの送信、headless、nested、旧版の応答には `timing` がない。描画の省略やキュー投入の失敗では提示サンプルを作らない。

## 計測点と単位

すべての時刻は `CLOCK_MONOTONIC` の起点からのナノ秒。差分の単位もナノ秒。以下のフィールドは `t_render_ns` と `start.target_ns` を除き `timing` の中にある。

| フィールド | 意味 |
| --- | --- |
| `t_client_commit_ns` | この出力がペースを決めるサーフェスについて、シーン取得時に受け取った最も早いクライアントコミットの適用時刻。フェンス待ちがあれば待った後の時刻。初期フレーム、黒画面への切替など対応が分からない場合や停止・復帰、再構築の前のコミットは省略する |
| `t_render_ns` | シーン取得後、コンポジタが出力の `present` を呼ぶ直前 |
| `t_submit_ns` | キュー投入に成功した `present` から戻った直後。GPU へのコマンド送信や KMS の ioctl 自体の時刻とは異なる |
| `t_flip_ns` | DRM の flip イベントに記録された時刻。カーネルが推定した垂直帰線期間の終了時刻（走査開始時刻）が入ることがある。イベント処理時刻による代用はしない |
| `commit_to_submit_ns` | `t_submit_ns − t_client_commit_ns`。複数のコミットをまとめた場合、個々のウィンドウの表示を保証する値ではない |
| `render_to_submit_ns` | `t_submit_ns − t_render_ns`。CPU 側で観測した処理時間。GPU の各パスの時間は別欄 |
| `submit_to_flip_ns` | `t_flip_ns − t_submit_ns`。flip 時刻が `present` の戻りより早い場合は省略する。パネルの発光時刻や入力から発光までの遅延は測定していない |
| `interval_ns` | 同じ出力の連続する有効な flip の間隔。描画を休んだ時間も含むため、長い間隔からコマ落ちの回数は推定しない |
| `target_deviation_ns` | 固定周期で計画し、固定周期で提示した場合の `t_flip_ns − start.target_ns`。正なら予測目標より遅く、負なら早い。計画がない場合や VRR 中は省略する |
| `vrr` | flip で適用された VRR の有無。VRR の要求値とは区別する |

[非同期フリップ](tty-immediate-vrr.md) では DRM イベントの時刻が実際の画像切替時刻と異なることがある。`submit→flip` はイベントに記録された時刻との差で、画面上の遅延短縮を示す値ではない。提出からの差が負になる場合は表示しない。

## 欠測と区切り

`timing.state` は flip 待ちの間は `pending`、有効な計測は `measured`。時刻がない場合や実時間時計の値しかない場合は `no_timestamp`、flip の取得エラーは `failed`、待機中に計測をリセットした場合は `reset`。新しい版が送った未知の状態は `kokectl` で `unknown` と表示し、ほかの計測値を引き続き表示する。

垂直帰線期間中にイベントを受け取ると、走査開始の推定時刻が受信時刻より少し先になる。このため診断では受信時刻から 100 ms 先までの値を許容する。この上限は異常値の除外にだけ使う。これを超える値、描画開始より前の値、直前の有効な flip 時刻以下の値、コミット適用・描画開始・送信の順序が逆転した場合は `invalid_order` とする。

描画開始から `present` が戻るまでに flip が起きた場合も `measured` とし、提示間隔と次のフレームの基準時刻を残す。算出できない差分はゼロで埋めず省略する。flip 時刻が欠けても、有効な送信までの計測値は残る。

出力ごとにフレーム ID で照合する。別の出力の同じ ID やキャプチャだけの送信は混ぜない。欠測、取得失敗、再接続、modeset、セッションや出力の停止・再開、サスペンドからの復帰、デバイスの再構築、固定周期と VRR の切替をまたいで提示間隔を求めない。区切り後の最初の有効な flip に `interval_ns` は付かない。
