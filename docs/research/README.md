<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 検証資料

[evidence](evidence/) には実験結果のほか、テストやスクリプトが読み込むファイルもある。

| 資料 | 用途 |
|---|---|
| [HDR の検証データ](evidence/hdr-probe/fixtures/drm_info.json) | [TTY テスト](../../scripts/tty-run.sh)で出力情報を照合する |
| [ポータルの動作確認](evidence/m3-x5/) | [xdp-gnome の E2E テスト](../../crates/kokewm/tests/e2e/xdp_gnome.rs)で使う |
| [色管理](evidence/m5b-cm/)・[シェル](evidence/m6-protocols/) | [プロトコルのテスト](../../crates/kokewm-core/src/protocols/protocol_xml.rs)が XML を照合する |
| [伝達関数と仕様の対応表](m5b-cm-appendix.md) | 色変換の実装とテストの根拠を確認する |
| [KIR1 の実測値](evidence/m7-e0/README.md) | [命令コスト](../../crates/koke-ir/src/cost.rs)の根拠を確認する |
