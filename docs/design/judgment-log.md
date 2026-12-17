<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 判断番号から設計の経緯を調べる

コードや ADR にある `J-12539` などの番号は、旧判断ログの各行に対応する。番号は再利用しない。

## 番号が分かる場合

リポジトリのルートで次のコマンドを実行する。番号の両側に表の区切りを付けると、他の項目からの参照を除いて該当行を探せる。以下では文書を整理する直前の公開版を参照する。

```sh
rev=306b0eef118ac1e45037c554600951f0402bde1f
git show "$rev:docs/design/judgment-log.md" | grep -F '| J-12539 |'
```

表の `U` はユーザーが承認した案、`A` はエージェントによる判断、`A→U` は後からユーザーが承認した判断を示す。採用時の理由や変更履歴を含めて探すには、番号だけで検索する。

```sh
git grep -n -F 'J-12539' "$rev" -- docs/design/judgment-log.md
```

## 判断の例

| 番号 | 決定 | 関連資料 |
|---|---|---|
| J-12537 | ポリシー SDK などに MIT ライセンスを採用 | [適用範囲](../../README.md) |
| J-12539 | GPU のデバイスロスト時はデフォルトで `RealLoss::Rebuild` を使う | [ADR-021](../adr/0021-device-loss-recovery.md) |
| J-12540 | ポータル設定のサンプルでは `Inhibit=gtk` を使う | [ADR-024](../adr/0024-portal-and-dbus-faces.md) |
| J-12542 | ファイル記述子の上限は接続ごとに設ける。PID ごとの上限は設けない | [リソース管理](../adr/0005-resource-census.md) |
| J-12543 | リモート入力とエージェント操作 API を検討する | [設計案](remote-input-and-agent-plan.md) |

新しい設計判断は [ADR](../adr/README.md) に記載し、J 番号は過去の判断の参照に使う。

旧ログの[付録 A・B](open-items.md)には、当時の未決事項と対象外にした項目を収録した。
