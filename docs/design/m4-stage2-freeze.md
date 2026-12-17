<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ポリシー契約 v2・Tier 2

バージョン、フィールド番号、状態遷移、送信条件は [ADR-022](../adr/0022-policy-contract-v2.md) の「Tier 2 の仕様」にまとめた。1〜7 章は S1〜S7、10 章は S10 に対応する。

## 8. Rust と C# の共通テストデータ

[Rust](../../crates/koke-policy/tests/tier2_fixtures.rs) と [C#](../../policy/Koke.Policy.Tests/Tier2FixtureTests.cs) は、[同じバイト列](../../proto/kokewm/policy/v1/testdata/tier2/)をデコードして結果を照合する。

- `.frames` には varint で表した長さとメッセージ本体をフレームごとに格納する。
- `.json` には方向、フレームの内容、期待値を記録する。`KOKE_REGEN=1` で C# のテストを実行すると JSON からバイト列を再生成できる。`cut` は末尾から削るバイト数を示す。
- `frame-1mib` だけは JSON の `recipe` を両言語で再現し、SHA-256 が一致することを確認してからデコードする。

| ケース | 検証する動作 |
|---|---|
| `focus-cleared` | 空の `FocusUpdate` でフォーカスを解除し、次の差分でフィールドを省略しても解除状態を保つ。 |
| `empty-parts` | 空の更新で出力、スタック、グループを空にする。更新を省略した場合は前の状態を保つ。 |
| `remove-and-update` | 同じウィンドウの更新と削除が重なる場合や、存在しないウィンドウを削除する場合、ホストは状態を変更せず `Resync` を送る。 |
| `unknown-enum` | ホストは `WindowInfo.state = 9` を受け取ると再同期を要求する。コンポジタは `effect = 8` を含むメッセージを `BadEnum` で破棄し、接続を維持する。 |
| `resync-twice` | 差分のベースが一致しないとき、ホストは完全な状態を受け取るまで再同期を 1 回だけ要求する。コンポジタは要求ごとに新しい serial で全状態を返す。 |
| `reconnect-serial` | ホストは `Welcome` で前の接続の状態を破棄する。コンポジタは serial をリセットせず、新しい接続の最初に全状態を送る。 |
| `frame-1mib` | 本体が 1,048,576 バイトなら受理し、1,048,577 バイトなら `TooLarge` で切断する。 |
| `stalled-reader` | 完全な 2 フレームだけを適用する。Rust のデコーダは途中で切れた 3 フレーム目を保持する。 |
| `unspecified-effect` | `effect 0` はデフォルト、`NONE` は即時実行を表す。`ZOOM` と `slide` のようにパラメータが一致しなければその項目を拒否する。 |

`stalled-reader` には通信レイヤーのテストもある。ホストが読み取らないデータが `RemoteLimits::unread` の 4 MiB を超えると、コンポジタは `ChannelError::Unread` で切断し、`FloatingPolicy` に切り替える。

## 9. スキーマの凍結と互換性テスト

[互換性テスト](../../crates/koke-policy/tests/compatibility.rs)は保存済みの [tier2.binpb](../../proto/kokewm/policy/v1/frozen/tier2.binpb) と現行スキーマを比較する。メッセージやフィールドの追加は許可する。既存の名前、番号、型、ラベル、oneof の所属、列挙値は維持する。

M4 時点のホスト切り替えテストと未検証の組み合わせは ADR-022 の S11〜S13 に記録している。
