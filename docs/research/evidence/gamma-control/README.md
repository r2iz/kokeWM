# wlr-gamma-control-unstable-v1 の XML の写し(ADR-046)

`protocols::gamma_control` の版の門の表を、共有の読み手 `protocols::protocol_xml` が照らす相手。読み手は sha256 を確かめてから読むので、写しが変われば試験が落ちる。`Cargo.lock` の crate の registry の写しをバイトのまま写した。

| ファイル | 出どころ | sha256 | ライセンス |
|---|---|---|---|
| `wlr-gamma-control-unstable-v1.xml` | wayland-protocols-wlr 0.3.12 の `wlr-protocols/unstable/` | `4065cbc291a80348b7ef311168fbfb5cf245efe977a6dc32211291ef1a9529a1` | HPND-sell-variant(© 2015 Giulio camuffo、© 2018 Simon Ser)。文はファイルの頭にある |

機械が読む注釈はリポジトリの `REUSE.toml`。
