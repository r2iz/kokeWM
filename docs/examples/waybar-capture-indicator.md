<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Waybar にキャプチャ中のインジケータを表示する

kokeWM はスクリーンショットの撮影中や画面の配信・録画中に小さなインジケータを表示します。このインジケータはディスプレイへの出力時（scanout）にだけ描画するため、キャプチャ画像には映りません。

Waybar にも同じ状態を表示するには、カスタムモジュールで `kokectl events --kind capture` の出力を読み取ります。この例ではキャプチャ中に赤い `● REC` を表示し、ツールチップにセッション数を表示します。 画面全体を共有すると、Waybar 上の表示も共有されます。

## 設定

`~/.config/waybar/config` に次のモジュールを定義し、`modules-right` などに `"custom/capture"` を追加してください。

```json
"custom/capture": {
    "exec": "kokectl events --kind capture | jq --unbuffered -c 'if .event == \"sync\" then .capture elif .event == \"capture\" then . else empty end | {text: (if .active then \"● REC\" else \"\" end), class: (if .active then \"active\" else \"idle\" end), tooltip: \"\\(.sessions) capture session(s)\"}'",
    "return-type": "json",
    "restart-interval": 5
}
```

`~/.config/waybar/style.css` に文字色を指定します。

```css
#custom-capture.active {
    color: #ff5555;
}
```

## イベントの読み方

`kokectl events` はタイムアウトなしで JSON を 1 行ずつ出力します。ウィンドウのタイトルは含みません。`jq` の代わりにスクリプトを使う場合も、`event` フィールドで処理を分けてください。

| `event` | 処理 |
|---|---|
| `sync` | 初回と再同期時に `capture` フィールドから現在の状態を取得する |
| `capture` | キャプチャの開始・終了時に `active` と `sessions` を読み取る |
| `lagged` | 読み取りが遅れたので、次の `sync` で状態を更新する |
| その他 | 読み飛ばす |

Waybar がモジュールを停止するか、手動で Ctrl-C を押すと購読が終了します。kokeWM が終了した場合は `kokectl` も終了コード 3 で終了し、Waybar が `restart-interval` の設定に従って再起動します。

イベント形式の詳細は [`kokectl(1)` の EVENTS](../../data/man/kokectl.1) を参照してください。`--kind policy` に切り替えると、同じ方法で `host` の状態も表示できます。値は `up` `failover` `give_up` `evacuated` のいずれかです。

この例の設定とコードは [MIT ライセンス](../../LICENSES/MIT.txt) で利用できます。Copyright (c) 2026 sim1222
