<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# CLI リファレンス

`kokectl agent open` は権限を保持するプロセスを起動し、ハンドルを表示する。以降のコマンドは、同じハンドルを渡せば別々のプロセスから実行しても同じ権限を使う。全オプションは `man kokectl` を参照。

## 申請と返却

```sh
h=$(kokectl agent open --window 00000001.1 --screen --input)
kokectl agent wait "$h" --for active
kokectl agent status "$h" --json
kokectl agent close "$h"
```

- `--screen` と `--input` は少なくとも一方が必要。両方を指定すると、`screen` が許可された後に `input` を申請する。
- デスクトップ全体を対象にするには `--window ID` の代わりに `--desktop` を指定する。
- 入力が届かないアプリには `--seat existing` を試す。方式を変えるには申請し直す。
- パネルに表示される PID は、ハンドルを保持するプロセスのもの。
- ハンドルが無効になっても、新しい接続は作られない。

## 観測

```sh
o=$(kokectl agent observe "$h" -o window.png)
kokectl agent observe "$h" -o window.png --json
```

標準出力は観測 ID。`--json` では画像の大きさ、座標変換、ウィンドウの一覧、変更番号 `revision` も分かる。画像に写るのは許可された対象だけで、背後のウィンドウは含まれない。

## 操作

```sh
kokectl agent click "$h" --observation "$o" 420 180
kokectl agent click "$h" --observation "$o" --button right 420 180
kokectl agent click "$h" --observation "$o" --count 2 420 180
kokectl agent scroll "$h" --observation "$o" 420 180 0 120
kokectl agent drag "$h" --observation "$o" 100 100 300 100
kokectl agent chord "$h" ctrl+l
kokectl agent type "$h" 'hello'
```

- `--observation` を付けると、座標は画像のピクセルになる。省略すると論理ピクセルになり、観測との照合もしない。
- 縮小した画像を見て位置を決めた場合は、元の画像のピクセルに換算する。
- `type` は 1 回に 247 文字まで。キーボードレイアウトの影響は受けない。
- `chord` のキー名は US 配列での位置を表す。一覧にないキーは `code:N` で Linux のキーコードを指定する。
- `drag` が途中で失敗すると、ドロップせずに `input` を返却する。続けるには申請し直す。

## 待機

```sh
kokectl agent wait "$h" --for change --timeout-ms 10000
kokectl agent wait "$h" --for quiet --quiet-ms 400 --timeout-ms 5000
```

`change` は最後の観測からの変更を、`quiet` は表示が落ち着くのを待つ。どちらも `screen` が必要。動画のように変化し続ける画面では `quiet` は成立しない。

終了コードは、成功が 0、拒否や時間切れが 1、使い方の誤りが 2、kokeWM に接続できない場合が 3。

## 専用セッション

ユーザーのデスクトップとは別の kokeWM を起動する。`--headless` は画面に表示されず、申請は自動で許可される。`--nested` はデスクトップ上のウィンドウとして開き、許可にはユーザーのクリックが必要。

```sh
s=$(kokectl agent session create --headless --size 1280x800)
kokectl agent session launch "$s" -- foot
h=$(kokectl agent open --session "$s" --desktop --screen --input)
kokectl agent wait "$h" --for active
kokectl agent observe "$h" -o session.png
kokectl agent close "$h"
kokectl agent session close "$s"
```

- 起動したアプリからは、ネットワーク、GPU、ユーザーのファイルを使えない。
- `launch` の成功は、ウィンドウが開いたことを示さない。観測して確かめる。
- 接続のない状態が 30 分続くと終了する。残っているものは `kokectl agent session list` で分かる。
- 隔離されるのはアプリだけで、セッション本体はユーザーの権限で動く。

## 隔離した環境で動かす

`kokectl agent run -- COMMAND` は、ホームやネットワークの見えない環境でプログラムを動かし、標準入出力で kokeWM とつなぐ。.NET のプログラムには `--dotnet` を付ける。

```sh
kokectl agent run --dotnet -- dotnet /usr/lib/my-agent/agent.dll
```

見えるのは `/usr/bin` と `/usr/lib`、`--dotnet` を付けた場合の `/usr/share/dotnet` だけなので、プログラムもその中に置く。標準エラー出力は表示されない。
