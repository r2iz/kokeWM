# drm-lease-v1 の XML の写し(ADR-044)

`protocols::drm_lease` の版の門の表を、共有の読み手 `protocols::protocol_xml` が照らす相手。読み手は sha256 を確かめてから読むので、写しが変われば試験が落ちる。`Cargo.lock` の crate の registry の写しをバイトのまま写した。

| ファイル | 出どころ | sha256 | ライセンス |
|---|---|---|---|
| `drm-lease-v1.xml` | wayland-protocols 0.32.13 の `protocols/staging/drm-lease/` | `18f325e92285473eca0567ea1038abb16849b8638b36e458ff551f3ca68ef80c` | MIT(© 2018 NXP、© 2019 Status Research & Development GmbH.、© 2021 Xaver Hugl)。文はファイルの頭にある |

機械が読む注釈はリポジトリの `REUSE.toml`。
