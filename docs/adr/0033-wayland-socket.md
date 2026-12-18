<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-033 Wayland ソケット名の自動選択

承認済み。2026-12-19。

## 背景

Snap の Wayland インターフェースでは、AppArmor が `wayland-` の後に数字が続くソケットへの接続を許可する。従来の `kokewm-0` はこの条件を満たさず、Snap 版のアプリが接続を拒否されることがある。

## 決定

TTY、nested、headless の各バックエンドで、`--socket` を省略したときは `wayland-1` から `wayland-32` まで順に試す。`$XDG_RUNTIME_DIR` に同名のファイルや対応する `.lock` があれば、その番号を飛ばす。候補を使い切った場合は起動に失敗する。

## 検討した代替案

`wayland-0` から始めると、接続先を指定していないクライアントが意図せず kokeWM に接続する可能性がある。Smithay の自動選択に合わせて 1 から始める。

## 結果

クライアントには選んだ名前を `WAYLAND_DISPLAY` で渡す。たとえば `wayland-1` を選ぶと、`kokectl` の接続先は `$XDG_RUNTIME_DIR/kokewm-wayland-1.sock` になる。`--socket` で名前を指定した場合は従来どおりその名前を使う。

## 参照先

- [snapd の Wayland インターフェース](https://github.com/canonical/snapd/blob/master/interfaces/builtin/wayland.go#L102-L107)
- [Smithay の自動選択](../../third_party/smithay/src/wayland/socket.rs)
- [kokeWM のソケット選択とテスト](../../crates/kokewm-core/src/app/runtime/sockets.rs)
- [利用ガイド](../daily-use.md#wayland-の接続先)
