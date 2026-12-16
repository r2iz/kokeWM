# M6 のシェルのプロトコルの XML の写し(ADR-030 決定 2)

2026-10-28 の CP-M6-3 の前の直しの束(作業者 FXX)が足した。

kokewm-core の L0 の版の門の表(`protocols::{foreign_toplevel, output_management, output_power, workspace}::tests::version_gate_*_against_the_xml`)が、試験の中で共有の読み手 `protocols::protocol_xml` でこれらを読む。読み手は sha256 を照らしてから読む(写しが変われば試験が落ちる)。どれも lock の crate(`Cargo.lock`)の registry の写しをバイトのまま写したもので、生成の binding(`smithay::reexports::wayland_protocols_wlr`、`wayland_protocols`)と同じ XML。sha256 は ADR-030 の参照と同じ。

| ファイル | 出どころ | sha256 | ライセンス(頭の `<copyright>` のとおり) |
|---|---|---|---|
| `wlr-foreign-toplevel-management-unstable-v1.xml`(270 行) | wayland-protocols-wlr 0.3.12 の `wlr-protocols/unstable/` | `4ecc4588858e29fe680a33521e1f22bcf22071d66d1553fe96b4ddec03d591d2` | HPND-sell-variant(© 2018 Ilia Bozhinov) |
| `wlr-output-management-unstable-v1.xml`(611 行) | 同じ | `65b0f82a6cf129bf1a1c31a2428795abd33886c15ddd5f3ad97e5922d7bdc3a7` | HPND-sell-variant(© 2019 Purism SPC) |
| `wlr-output-power-management-unstable-v1.xml`(128 行) | 同じ | `7ebd98f3449d246a57829e4b4dd9fbc3ef98e3dd42fa94ea102f14f490eb20de` | MIT(© 2019 Purism SPC) |
| `ext-workspace-v1.xml`(422 行) | wayland-protocols 0.32.13 の `protocols/staging/ext-workspace/` | `9b449d9d5d40f6032eba9813d18093b84f249a2cf38d6755dec7bca7eb96b0f3` | HPND-sell-variant(© 2019 Christopher Billington、© 2020 Ilia Bozhinov、© 2022 Victoria Brekenfeld) |

- ライセンス: どれも許諾の文がファイルの頭にあり、写しにその注と許諾を残すことを求める(HPND-sell-variant は「著作権の注と許諾の注を全部の写しに」、MIT は「著作権の注と許諾の注を写しに含める」)。HPND-sell-variant はほかに、著作権者の名を書面の許しなく配布の宣伝に使わないことを求める(写しの条件ではない。kokeWM は名を宣伝に使わない)。どちらも GPL-3.0-or-later と両立し、GPL-3.0-or-later のリポジトリに写してよい。写しは頭の注を含めてバイトのまま(変えていない)。SPDX の名は許諾の文から読んだもの(HPND-sell-variant の文と同じ。推論)。機械が読む注釈はリポジトリの `REUSE.toml`。
- kokeWM のコードはこれらを写さない(binding は crate が生成する)。試験のデータとしてだけ読む。
- `scripts/check-spdx.sh` は `docs/research/evidence/` を見ず、XML は元の頭の注のままにする(SPDX の行を足さない)。
