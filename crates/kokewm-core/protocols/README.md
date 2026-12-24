<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# バインディングを生成するプロトコルの XML

Rust のバインディングを提供する crate がないプロトコルだけをここに置く。XML は上流のファイルを変更せずに写したもので、ライセンスは各ファイルの `<copyright>` と `REUSE.toml` に従う。

| ファイル | 写した元 | sha256 | 使う場所 |
|---|---|---|---|
| `xdg-session-management-v1.xml` | crate `wayland-protocols` 0.32.13 の `protocols/staging/xdg-session-management/` | `3674591ca8e68f76297c535e8edd6783d84b59086c38ebe08ff5ff1f2dec5bae` | [`protocols::xdg_session_management`](../src/protocols/xdg_session_management.rs)([ADR-038](../../../docs/adr/0038-session-restore.md)) |

crate がバインディングを提供するようになったら、そちらに切り替えてこの写しを消す。
