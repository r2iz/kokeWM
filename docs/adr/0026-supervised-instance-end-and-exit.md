<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-026 子プロセスの監視と終了処理

2026-11-20 承認（J-8258）。[ADR-020](0020-processes-config-and-ipc.md) の決定 1 を置き換える。対象はサービスの監視、再起動、セッション終了時の処理。

## 背景

サービスのリーダープロセスが終了しても、同じプロセスグループの子孫が動いていることがある。たとえばラッパーから起動した常駐プロセスや satellite の Xwayland が残ると、次のインスタンスと競合する。SIGTERM を無視する fcitx5 が残れば、次のセッションで IME の起動前チェックも失敗する。

一方、`restart = "never"` で `sh -c 'waybar & swaybg &'` を実行する場合は、シェルの終了後もアプリを残す必要がある。そこで、終了理由と再起動設定を見てグループを停止する範囲を決める。

## 決定

### 1. 再起動の判断とプロセス操作を分ける

`Runtime` が [`Supervisor`](../../crates/kokewm-core/src/app/supervisor.rs) と [`Services`](../../crates/kokewm-core/src/app/services.rs) を保持する。前者は副作用のない状態機械で、後者がプロセスの起動、監視、シグナル送信を実行する。

サービスは `ServiceId::{Satellite, InputMethod, PolicyHost, Startup(n)}`、再起動モードは `RestartMode::{Eager, OnDemand, Never}` で表す。起動前に `StartCheck` を実行し、起動後は pidfd でプロセス終了を、パイプやチャネルのクローズで切断を検知する。キーバインド経由のプログラムも同じ経路で起動し、`started client` として識別する。

決定 3 の `Failed` と、プロセスが生きている間の接続切断を失敗に数える。切断時はプロセスも停止する。再試行の待ち時間は 0.5、1、2、4 秒とし、20 秒以内に 5 回失敗したら `GiveUp` に移る。以降は明示的な再起動要求を待つ。

`kokectl ime restart`、緊急用キーバインド、`kokectl policy restart` では実行中のインスタンスを停止し、終了後すぐに次を起動する。停止対象は記録した PID のプロセスグループだけに限定し、名前を使った `pkill` は行わない。

### 2. 再起動前にグループの終了を確認する

リーダーが終了し、サービス専用の接続がある場合はその接続も切断されるまで待つ。次のいずれかに該当する場合は、グループ内の全プロセスが終了するまでインスタンスを終了扱いにしない（B5-04）。

- 再起動要求、接続切断、ホストの強制切断などで kokeWM が SIGTERM を送った。
- 再起動モードが `Never` 以外で、終了理由が `Failed` または `RestartWanted` だった。

kokeWM が停止を求めていない `Clean` 終了や `Never` のサービスでは、残った子孫を停止しない。

`Services::reaped` でリーダーを回収した後、`killpg(pid, 0)` でグループの存在を確認する。プロセスが残っていれば未送信の SIGTERM を送り、SIGKILL 用のタイマーがなければ設定する。`ServiceLoop::drain` は 50 ms ごとに `ESRCH` を確認する。

待機中も `running` に残し、`serves` はそのグループをサービスの補助プロセスとして扱う。切断通知は保留し、`drained` で `exited`、切断の順に `Supervisor` へ通知する。逆順では生存中の切断と誤認し、`LostConnection` になってしまう。

SIGTERM から `KILL_AFTER`（5 秒）経過してもプロセスが残る場合は SIGKILL を送る。さらに `KILL_AFTER` を過ぎても残る場合は、`a service's process group outlives its SIGKILL; starting the next instance anyway` と警告して次の起動に進む。

SIGKILL タイマーはインスタンスの終了時に解除する。発火時にリーダーが未回収かグループの終了待ちであることを確認する。Linux はゾンビを含むメンバーがいる間は PGID を再利用しない。ただしグループが空になってから次の確認までの 50 ms 未満に同じ PGID が再利用される競合は残る。

### 3. 終了コードはサービスごとに解釈する

`ServiceSpec::exit: fn(ProcessEnd) -> ExitKind` が終了理由を決める。`ProcessEnd.status` は終了コードで、シグナル終了時は `None`。`asked` は kokeWM が事前に SIGTERM を送っていたかを表す。

| サービス | `Clean` | `RestartWanted` | `Failed` |
|---|---|---|---|
| fcitx5、satellite、`[[startup]]` の `plain_exit` | 0 | なし | その他 |
| ポリシーホストの [`host_exit`](../../crates/kokewm-core/src/app/policy/remote.rs) | `asked` が真で 0 | 75（`HOST_EXIT_RESTART`） | 自発的な `Environment.Exit(0)` を含むその他すべて |

`RestartWanted` は 10 分間に 3 回まで失敗に数えず、4 回目から通常のバックオフと `GiveUp` の対象にする。既存の失敗履歴は消さない。接続の切断を先に検出した場合も、この終了理由を優先する。

`Eager` は即時に、`OnDemand` は次の要求時に待ち時間なしで再起動する。`Never` は再起動しない。

### 4. セッション終了時はデバイスを解放してから子プロセスを回収する

`Runtime::exit` は次の順で終了する（B5-03）。

1. `Runtime::close_clients` で新規起動を止め、イベントソース、再試行、SIGKILL、グループ監視のタイマーを解除する。`Services::shut_down` は停止処理中を含む全サービスのグループに SIGTERM を送り、一覧を `EndingGroups` として返す。PGID を保持するためリーダーはまだ回収しない。
2. 出力とデバイスを解放する。TTY では KMS とヘッドを先に解放するので、応答のないサービスが VT の引き渡しを遅らせることはない。
3. `EndingGroups::settle` が `KILL_AFTER` まで 10 ms ごとに `WNOHANG` でリーダーを回収し、グループが空になったか確認する。
4. 残ったグループには `a service did not exit after SIGTERM; killing it` と警告して SIGKILL を送る。さらに 1 秒待っても終了しなければ警告を残して終了する。割り込み不能な D 状態の子がいても、待ち時間は最大 6 秒に収まる。

キーバインド経由のプログラムと `--run` のクライアントには SIGTERM だけを送る。すでに終了したサービスが残したユーザーのアプリにも決定 2 の例外を適用する。終了時にはシグナルを送ったグループ数を集計し、`ExitChecks` を実行する。

### 5. テストで確認する境界

- [監視ロジック](../../crates/kokewm-core/src/app/supervisor/tests.rs) で再起動モード、10 分間の要求回数、切断と終了の順序を検証する。
- [実プロセスのテスト](../../crates/kokewm-core/src/app/services/tests.rs) で SIGTERM を無視する子孫の終了、再起動中のセッション終了、正常終了時の子の存続、接続を保持する子の回収を確認する。ホストの自発的な 0 は失敗 1 回、75 は失敗 0 回、他のサービスの 75 は失敗となる。
- [C# ランチャーの E2E](../../crates/kokewm-core/src/app/services/tests/csharp.rs) ではハング、`Environment.Exit(0)`、スタックオーバーフローを 1 回の失敗で隔離し、組み込みのポリシーで応答できることを確認する。メモリ上限超過での 75 と試用中の通常ログアウトは失敗に数えない。

## 運用上の注意

グループ終了待ちにはインスタンスごとにタイマーが 1 つ必要になる。ホストと同じグループの子はホストの異常終了時に停止するため、[ADR-023](0023-csharp-policy-source-and-hot-reload.md) の `notify-send` は `setsid` で別セッションに分離する。
