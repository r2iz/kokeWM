<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-018 ポリシーとの通信と応答期限

承認済み。2026-10-08 に応答期限と障害時の処理を確定した。バージョン交渉と差分配信の詳細は [ADR-022](0022-policy-contract-v2.md) に従う。通知クリックに関する変更は 2026-12-06、未知のトークンの処理は 2026-12-07 に承認した（J-12268、J-12336）。

## 背景

配置やキー操作は C# で変更できるようにし、入力と表示の進行は Rust 側で保証する。ホストが停止したり、応答を待つ間にウィンドウが閉じたりしても、コンポジタが処理を続けられる必要がある。

## 決定

### 1. 通信形式の定義を一つにする

[`policy.proto`](../../proto/kokewm/policy/v1/policy.proto) の `kokewm.policy.v1` を Rust と C# で共有する。パッケージ名と交渉するプロトコルバージョンは別に扱う。生成型と内部の契約型の変換は `koke-policy` が担う。

### 2. ポリシーに判断を求める操作に期限を設ける

[`app::policy::budget`](../../crates/kokewm-core/src/app/policy.rs) は要求の種類ごとに期限を決める。

| 要求 | 応答期限 |
|---|---|
| `Manage`、`Activate`、`ActivateGroup`、`Toplevel` | 100 ms |
| `Binding` | 50 ms |

移動やリサイズ中のポインター追従は Rust で処理する。打鍵中の新しいウィンドウには原則としてフォーカスを移さず、アクティブ化要求も 1 秒の打鍵保護に従う。

バージョン 5 の `from_press` は、トークン作成元へのクリックからトークン生成までに別のクリックや打鍵がなかったことを示す。デフォルトの `Activation.FromFocused` ではフォーカスを持たない通知からの要求を許可しない。

`Activation.FromFocusedOrClicked` に変更すると、クリックで得たトークンを 30 秒間繰り返し使える。その後の入力や元のサーフェスの破棄では失効しない。期限内の要求はウィンドウの表示やロック解除まで保留されることがある（J-12278、J-12283、J-12284）。拒否や保留の原因は `an activation does nothing` のログで調べられる。

### 3. 期限切れの扱いを `Failover` に集約する

[`Failover`](../../crates/kokewm-core/src/app/policy/failover.rs) は問い合わせ時の状態から `FloatingPolicy` の回答も作っておく。受信時刻が期限内なら、メインループが後で処理しても有効な回答を採用する。応答がない、期限を過ぎた、回答の種類が違う場合は用意した回答を使う。`PrimaryAlone` の操作は登録元に固有なので代替命令を実行しない。

### 4. 応答しないホストとの接続を閉じる

[`Arbiter`](../../crates/koke-policy/src/session.rs) は `Disconnected`、`Handshaking`、`Ready`、`Unresponsive` を区別し、二つ目の接続には `SessionError::Busy` を返す。[`Remote`](../../crates/kokewm-core/src/app/policy/remote.rs) は次の場合に切断する。

- 接続から 5 秒以内に `Hello` が届かない、順序違反、共通バージョンなし
- 3 回連続の期限超過、または 1 秒間隔の ping に 3 回連続で応答しない
- 未読の送信データが 4 MiB を超える、1 フレームが 1 MiB を超える、I/O エラー

期限内の回答があれば連続超過回数をリセットする。メッセージ内容の `Malformed`、`Missing`、`BadEnum` は警告して読み飛ばす。未知のメッセージが来ただけで接続全体を失わないためである。

### 5. 初回は全状態、その後は差分を送る

`Hello` で双方が対応する最新バージョンを選ぶ。現在の対応範囲は 2〜6。接続直後に `World` を `FullState` で送り、以後は要求やイベントに先立って変更を送る。`Resync` を受けたら全状態を送り直す。

### 6. 古い ID が別の対象を指さないようにする

`PolicyWindowId` は index と generation で識別する。世代を使い切ったスロットは再利用しない。`PolicyOutputId` は接続ごとに発行し、同じモニターかどうかは `HeadIdentity` で判断する。`CallbackId` は宣言元のポリシーに対応付ける。要求の `seq` は 1 から始まり、再接続しても再利用しない。

### 7. メッセージの区切りとセッションの順序を分けて検証する

[フレーム処理](../../crates/koke-policy/src/wire/frame.rs) では、メッセージ長を varint で表し、その直後に `ToPolicy` または `FromPolicy` を読み書きする。長さの上限を確認してからデコードし、接続状態や応答番号の検証はセッション側で行う。

### 8. 回答を適用する直前に再検証する

[`koke_policy::check`](../../crates/koke-policy/src/check.rs) が同じ回答中の操作を一つの状態に照らして検証する。既に閉じたウィンドウ、非有限座標、正でないサイズ、空の起動プログラム、NUL を含む引数、不正なバインド、256 バイトを超えるタグは拒否する。

配置サイズの上限は 16384。出力があれば、ウィンドウの少なくとも 32 × 32 論理 px が出力内に収まるように位置を補正する。幅や高さがそれより小さい場合は、その辺の長さを使う。点灯中の出力を優先する。ウィンドウ管理側でも、非表示の対象へのフォーカスなどを拒否する。

### 9. 内部表現への変換は `app::policy::bridge` に集約する

[`bridge`](../../crates/kokewm-core/src/app/policy/bridge.rs) で ID、座標、状態を変換する。`wm` は Protobuf やホストの実装に依存しない。

### 10. サイズ変更を伴う配置はまとめて反映する

[`wm::txn`](../../crates/kokewm-core/src/wm/txn.rs) は対象の全ウィンドウが configure に応答して commit するか、100 ms が経過した時点で位置と重なり順を同時に反映する。移動だけなら即座に反映し、独立したトランザクション同士は待たせない。

### 11. キーバインドの照合は Rust 側で行う

ポリシーは `BindingDecl` を宣言し、Rust 側が設定と優先順位を照合する。コールバックを待つ間の保留と緊急操作は [ADR-017](0017-input-and-key-ownership.md) に従う。修飾キーがすべて離れたら `ModifiersReleased` を通知する。

### 12. ホストの再起動は `Supervisor` に任せる

プロセス終了と通信路の切断を両方確認する。異常終了後は 0.5、1、2、4 秒の間隔で再試行し、20 秒内の 5 回目で停止する。停止中は `FloatingPolicy` を使う。手動再起動は `kokectl policy restart`。終了コード 75 の扱いは [ADR-026](0026-supervised-instance-end-and-exit.md) を参照。

### 13. UI 用のフィールド番号を確保する

`Event` と `Command` の 100〜199 は UI ツリー用とする。100 と 101 を割り当て、102〜199 は予約している。番号を他用途に転用すると古いホストが別の操作と解釈しかねない。
