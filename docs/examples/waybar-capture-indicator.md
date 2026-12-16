<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# waybar の custom の module: キャプチャ中の印

m6-plan 4.7 の「waybar の custom の module の例(印)」(I3)。kokeWM は画面のキャプチャ(スクリーンショット、配信、録画)の間、scanout にだけ小さな印を描く(12 の 18。キャプチャには入らない)。同じ状態を waybar のバーにも出すには、`kokectl events --kind capture` の流れを waybar の custom の module に読ませる。

この例の設定とコードは MIT で使ってよい(Copyright (c) 2026 sim1222、`LICENSES/MIT.txt`)。

- `kokectl events` は時間切れなしで流し、Ctrl-C(waybar が module を止めるとき)で終わる。最初の行は `sync`(`capture` の欄が今の状態)、その後はキャプチャが始まるか終わるたびに `capture` の行(`active` と `sessions`)。読み遅れたときは `lagged` の後にまた `sync` が来る。行の形の全部は `kokectl(1)`(`data/man/kokectl.1`)の EVENTS と `docs/architecture.md` の koke-ipc の節。
- 題は流れに出ない。
- kokeWM が終わると `kokectl` も終わる(終了コード 3)。waybar は `restart-interval` で起こし直す。

`~/.config/waybar/config` の module(`modules-right` などに `"custom/capture"` を足す):

```json
"custom/capture": {
    "exec": "kokectl events --kind capture | jq --unbuffered -c 'if .event == \"sync\" then .capture elif .event == \"capture\" then . else empty end | {text: (if .active then \"● REC\" else \"\" end), class: (if .active then \"active\" else \"idle\" end), tooltip: \"\\(.sessions) capture session(s)\"}'",
    "return-type": "json",
    "restart-interval": 5
}
```

`~/.config/waybar/style.css`:

```css
#custom-capture.active {
    color: #ff5555;
}
```

- `jq` の代わりに小さなスクリプトでもよい。読むのは `event` が `sync` の行の `capture` と、`event` が `capture` の行で、ほかの行(`lagged`、知らない事象)は飛ばす。
- 同じ形で、`--kind policy` の `host`(`up`、`failover`、`give_up`、`evacuated`)をバーに出せる。
