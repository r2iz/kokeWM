<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# kokeWM ドキュメント

## kokeWM を使う

- [インストールと動作環境](../README.md)
- [セッションの起動、設定、トラブルシューティング](daily-use.md)
- [トラックパッドとジェスチャーの設定](daily-use.md#トラックパッドとジェスチャー)
- [VRR と HDR の設定](daily-use.md#vrr-と-hdr-の設定)と[4K 144 Hz の設定例](daily-use.md#4k-144-hz-で-sdr-と-hdr-を切り替えながら-vrr-を使う)
- [アプリのグローバルショートカットにキーを割り当てる](daily-use.md#アプリのグローバルショートカット)
- [C# ポリシーでカスタムシェーダを書く](writing-shaders.md)
- [画面のキャプチャ中に Waybar にインジケーターを表示する](examples/waybar-capture-indicator.md)

## 実装を調べる

| 知りたいこと | 参照先 |
|---|---|
| プロセス構成と各 crate の役割 | [アーキテクチャ](architecture.md) |
| 入力、フォーカス、C# ポリシーの連携 | [ウィンドウ管理](architecture/windows.md) |
| フレームの描画、出力、画面共有 | [描画と出力](architecture/rendering.md) |
| 設計を選んだ理由と制約 | [アーキテクチャ決定記録](adr/README.md) |
| 検討中の変更、プロトコルの互換性、テスト条件 | [設計メモと仕様表](design/README.md) |
| 実機の測定結果、テスト用データ | [検証資料](research/README.md) |
| コード中の J 番号の意味 | [判断ログ](design/judgment-log.md) |

## ドキュメントを更新するとき

実装を変えたら、該当する操作手順や設計の説明を更新してください。互換性や依存関係に影響する判断は、理由とともに ADR に残します。

計画には未決事項をまとめ、決定後は該当する仕様や ADR に反映します。作業の経過や解決済みのレビューコメントは Git の履歴で追えるようにします。
