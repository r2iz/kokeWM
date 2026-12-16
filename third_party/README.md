# third_party

kokeWM が patch を当てて使っている上流の crate の写しです。どれも上流と同じ **MIT** ライセンスのまま置いています。kokeWM 本体（GPL-3.0-or-later）のコードはここに置きません。

| crate | 上流 | 写した版 | ライセンス | 由来と kokeWM の patch |
|---|---|---|---|---|
| smithay | [Smithay/smithay](https://github.com/Smithay/smithay) | master の固定した rev（ルートの `Cargo.toml`） | MIT（[LICENSE.txt](smithay/LICENSE.txt)） | [smithay/README.md](smithay/README.md) |
| drm-ffi | [Smithay/drm-rs](https://github.com/Smithay/drm-rs) の `drm-ffi/` | crates.io 0.9.1 | MIT（[LICENSE](drm-ffi/LICENSE)） | [drm-ffi/README.md](drm-ffi/README.md) |
| wayland-backend | [Smithay/wayland-rs](https://github.com/Smithay/wayland-rs) の `wayland-backend/` | crates.io 0.3.17 | MIT（[LICENSE.txt](wayland-backend/LICENSE.txt)） | [wayland-backend/README.md](wayland-backend/README.md) |

## ライセンス

- 各 crate は上流と同じ MIT ライセンスです。許諾の全文は、各ディレクトリのライセンスファイルにあります。上流の著作権表示は、smithay と wayland-backend ではライセンスファイルにあります。drm-ffi の `LICENSE` は、crates.io の 0.9.1 の版のまま著作権の行を持ちません。
- smithay の `src/utils/user_data.rs` は、Diggsey/lockless から取った部分の表示（「under MIT license」、Copyright © Diggory Blake）をファイルの中に持ちます（上流のまま）。
- kokeWM が当てた変更（各ディレクトリの `kokewm.patch` と、それを当てた後のファイル。drm-ffi の patch が足す `src/fake_kernel.rs` と `src/tests.rs` を含む）は Copyright (c) 2026 sim1222 で、各 crate のライセンスファイルと同じ許諾の MIT です。
- 上流の Smithay は全体を MIT と表示していますが、上流の出自の記録は次の 3 か所を cosmic-comp（GPL-3.0-only）に基づくとしています。`src/wayland/image_copy_capture/mod.rs`（ファイルの中のコメント）、`src/wayland/image_capture_source/mod.rs`（上流のコミット 1602f961 の本文）、popup unconstraining（上流のコミット e9b3d477 の本文「Loosely based on code from cosmic-comp」。`src/wayland/shell/xdg/mod.rs` の `PositionerState::get_unconstrained_geometry` ほかと、`src/desktop/wayland/popup/manager.rs` の `get_popup_toplevel_coords`）です。cosmic-comp の権利者がこれらを MIT で出し直したかは確かめておらず、決着していません。kokeWM の patch は、9–11 が `image_copy_capture` を、22 が popup unconstraining を、自前の直しで変えています。`image_capture_source` は変えていません。GPL-3.0-only の部分だった場合に、GPL-3.0 の条件で配る kokeWM の全体と組めるかの検討は、[ADR-001](../docs/adr/0001-license-and-code-provenance.md) の追記「公開の前の出自の見直し」にあります。`smithay/` だけを MIT として取り出して使うときは、この 3 か所（と、それを直す `kokewm.patch` の hunk）に注意してください。
- このディレクトリの README（kokeWM が書いた説明）も、Copyright (c) 2026 sim1222 の MIT です。
- `third_party/` への変更は MIT で受け付けます。GPL-3.0-or-later のコードは混ぜないでください。
- 機械で読める表記は、ルートの [REUSE.toml](../REUSE.toml) の注釈です。写しのファイルには、上流の形を保つため SPDX タグを付けていません。

## 使い方

ルートの `Cargo.toml` の `[patch."https://github.com/Smithay/smithay.git"]` と `[patch.crates-io]` が、依存をこれらのディレクトリに向けています。その行とディレクトリを消せば、上流の版に戻ります。由来、patch の中身、試験、新しい版への当て直し方は、各ディレクトリの README にあります。
