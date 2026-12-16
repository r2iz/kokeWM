# ADR-018: ポリシーの契約

- ステータス: 承認済み(2026-10-08、M2 の完了で照合)
  - m2-plan.md 10 章の ADR-018 に基づき、ブランチ `m2` の 1b4fe94 のコードと照らして書いた。計画とコードが違うところはコードのとおりに書き、計画の項目を注にした。
  - M2 の完了の照合は M2 の完了(2026-10-08、U4 の判定の後)で行った(追記)。
  - 設計書 §10 の「後で書く ADR: ポリシーの期限切れの意味論(M7+)」を置き換える(m2-plan 1.5 の C6: 設計書の「ポリシーは同期、期限は M7+」を直す)。設計書 §6.11 の「期限と切り替え」と §5.1 の `policy` の細部を決める。

パスの略: `KC/` = `crates/kokewm-core/src/`、`KP/` = `crates/koke-policy/src/`、`PROTO` = `proto/kokewm/policy/v1/policy.proto`。

## 背景

- 設計書 §0、§1 の 11、§6.11(2026-09-30 のユーザー決定): ウィンドウ管理のポリシーの大半を C# で書くのを理想形にする。C# は別プロセスで Unix ソケットでつなぎ、通信は長さの接頭辞付きの protobuf(Rust は prost、C# は Google.Protobuf)。落ちるか期限内に答えなければ、組み込みの Rust の `FloatingPolicy` に切り替え、戻ったら全状態を送り直す。命令はすべて合成器が検査する。毎フレームのものは宣言だけを送る。M2 と同時に作る。
- 設計書の M0 の形は「ポリシーは同期、期限切れの意味論は M7+」だった(m2-plan 1.5 の C6)。別プロセスの C# を主にすると、期限と代わりの答えの規則が M2 から要る。
- 先行例から採った考え(m2-plan 1.4。GPL のコードは写していない): 同期の決定点は少なく、期限と代わりの答えを持つ(river、Wayfire の 100 ms)。命令はトランザクションで当てる(Wayfire の txn、river)。ID は再利用しない。監督は 20 秒に 5 回まで(KWin)。
- X2 のスパイク(`docs/research/evidence/m2-x2/`、m2-plan 14.3): Google.Protobuf `[3.36.2]`、.NET SDK 10.0.112、protoc 36.1 で、往復の p99 は 27 µs(ping)– 36 µs(manage)、全 CPU の負荷の下でも 1.9 ms。1 MiB に近い全状態(約 8000 窓)が 12.1 ms。.NET は継いだ fd に close-on-exec を付けない。
- C# のホストは kokeWM が socketpair の片端を渡して起動するので、切れた接続につなぎ直せない(m2-plan 15.4 の W2)。

## 決定

1. **唯一のスキーマは `.proto` にする**(`PROTO`、package `kokewm.policy.v1`)。
   - Rust の DTO は `koke_policy::contract`(`KP/contract.rs`)で、`.proto` と同じ形にする。prost も kokeWM の内部の型(Smithay の型、`WindowId`、koke-geom の型)も見ない(ADR-007 の追記「M2」の 1)。
   - prost を見るのは `koke_policy::wire` だけ。変換(`wire::convert`)は構造体を `..` なしで分解し、列挙と oneof を `_` なしで match する。片側だけにフィールドや変種を足すとビルドが落ちる。必須のフィールド(コメントが「Absent: …」と書かないメッセージのフィールド)と oneof がなければ `WireError::Missing`、列挙が UNSPECIFIED か知らない値なら `WireError::BadEnum`。
   - 生成物はコミットする。Rust は `KP/wire/kokewm.policy.v1.rs`(試験 `crates/koke-policy/tests/generated.rs` が作り直して比べ、`KOKE_REGEN=1` で書く)、C# は `policy/Koke.Policy.Wire/Generated/`(`scripts/check-cs.sh` が作り直して比べる)。
   - 位置と大きさは global logical の f64。列挙の 0 は UNSPECIFIED で、送らない。
   - 契約の適合試験(m2-plan 段階 6 の W5): 共有のベクトル `proto/kokewm/policy/v1/conformance/*.json` を、FloatingPolicy(`check.sh`)と C# の既定のホスト(`check-cs.sh`)の両方に流す。どの命令も `check` を通ること、期限、ID、全状態の送り直しを見る。同じ答えを求めるのは新しい窓の配置だけ。

2. **同期の決定点は 3 つにする。** 期限は種類ごと(`app::policy::budget`、`KC/app/policy.rs:66`。値は X2 で決めた)。
   | 要求 | いつ | 期限 | 期限が過ぎたら |
   |---|---|---|---|
   | `Manage`(新しい窓の配置) | toplevel の最初の commit。最初の configure は答えか期限まで送らない | 100 ms | 要求のときに FloatingPolicy が同じ世界で出した答え |
   | `Binding { callback }` | KeyRouter がポリシーの `Callback` のバインドを渡したとき。入力は保留する(ADR-017 決定 4) | 50 ms | ポリシーのホストのバインドなら何もしない |
   | `Activate { id, token }` | xdg-activation(map の後。lock 中は解除の後) | 100 ms | FloatingPolicy の答え(キーボードを持っていたクライアントの token だけ許す) 注(2026-12-06。judgment-log 148 章): token は `from_focused` と、版 5 から `from_press`(今クリックした通知やパネルの押しで作られた。ADR-022 の段 5 の追記の T0 の注、m8-stage5-freeze 1.1)を運ぶ。FloatingPolicy の答えは変わらない(押しだけの token は許さない) |
   - 要求は相対の `budget_ms`(ms に切り捨て)を運ぶ。kokeWM の内部の時刻は wire に出さない。
   - ほかはすべて通知: 事象(`WindowMapped`、`WindowUnmapped`、`WindowChanged { info, reason }`、`GeometryTaken`、`FocusChanged`、`OutputsChanged`、`InteractiveStarted`、`ModifiersReleased`、`Session(Locked | Unlocked)`、`BindingsRefused`)と、ポリシーが自分から送る命令(`FromPolicy::Commands`)。
   - **対話の移動とリサイズはすぐ始める**(ドラッグの追従は Rust。設計書 §6.11)。ポリシーには始め(`InteractiveStarted`)と終わり(`WindowChanged { reason: Interactive }`)の 1 回ずつを知らせ、取り消しは命令で受ける(`CancelInteractive` は戻さずその場で止める)。Mod+ドラッグは kokeWM のポインタのバインドで、ポリシーの宣言ではない(m2-plan 15.3 の A4)。U4 の間に足したスナップ(結果の「逸脱(スナップ)」)も同じ。
   - kokeWM の側の規則がポリシーの答えに勝つところ: 打っている間に map した窓は `ManageReply.focus` でもキーボードを取らず、打っている間の activation はポリシーに聞かない(WF の focus-steal-prevent。フォーカスの窓のダイアログは除く。`app::activation`)。

3. **期限切れの意味論は `Failover` が 1 か所で持つ**(`app::policy::failover::Failover<Remote, FloatingPolicy>`)。
   - 要求のとき、同じ世界で FloatingPolicy の答えを計算し、期限と一緒に持つ(宛先が `PrimaryAlone` の要求では、持つ答えは空の命令)。
   - 主のポリシーの答えは、期限までにポートが**受け取った**ものが勝つ(期限ちょうどは間に合う)。時刻はループが poll した時刻でなく、読んだ時刻。`poll(now)` は `now` より後に読んだものを出さず、時刻は戻らない(m2-plan 14.1)。
   - 期限が来たら持っていた答えを当て、INFO「the policy did not answer a request in time」を出す。後から着いた主の答えは捨てる(`Remote` の `Arbiter` が `dropped_answers` に数え、`Failover` は待っていない要求の答えを無視する)。
   - 主が答えない間(ホストがない、`Hello` の前、切った後)は、FloatingPolicy がポリシーになる: 要求にその場で答え、事象への命令も当て、主に送って答えのない要求にもその場で代わりに答える。FloatingPolicy は主が答える間も事象を聞く(自分の一時の状態のため)が、その命令を当てるのは主が答えない間だけ。
   - 主が答え始めるか止めるたびに、FloatingPolicy の `handover()` で対話の一時の状態(Alt+Tab の巡回)を捨て、INFO を出す。
   - 手での退避: 緊急の組 Mod+Ctrl+Shift+P(`toggle_fallback`)。主を答えないものとして扱い、何も送らず、その決定を捨てる。もう 1 度で戻す。
   - 要求の宛先(`Addressee`): 窓の配置と activation は `Primary`(代わりの答えあり)、ホストが宣言したバインドの callback は `PrimaryAlone`(代わりに何もしない)、FloatingPolicy が宣言したバインドの callback は `Fallback`(その場で FloatingPolicy が答える)。
   - **FloatingPolicy は新しい要求にだけ答え、今ある窓を並べ替えない**(切り替えで画面が動かない。m2-plan 3 の 12)。持つ状態は Alt+Tab の巡回だけ。`OutputsChanged` で `home` のモニタが戻った窓を `Place` で戻す。
   - 計画との差: 計画 4.3 の `InProcess<P: Policy>` のポートは W2 でやめ、`Failover` が FloatingPolicy を直接呼ぶ。

4. **答えないホストは切る**(`koke_policy::session::Arbiter`、`app::policy::remote::Remote`)。
   - session の状態は `Link::{Disconnected, Handshaking, Ready, Unresponsive}`。2 つ目の接続は `SessionError::Busy`。
   - `Remote` は次のとき接続を切る(両方向を `shutdown` する。ホストは EOF を読む):
     - 接続から 5 秒の内に `Hello` がない(`RemoteLimits::handshake`)。
     - 期限を 3 回続けて逃した(`UNRESPONSIVE_AFTER`、`KP/session.rs:15`。種類を問わず、期限内の答えで 0 に戻る)。
     - 1 秒ごとの ping(`Hello` の後)に 3 回続けて答えない。
     - 順を破った: `Hello` の前の `Answer`、`Commands`、`Pong`、2 つ目の `Hello`、違う版。
     - 読まずに 4 MiB を超えて溜めた(`RemoteLimits::unread`)。
     - 1 MiB を超える枠を送った、または I/O の誤り。
   - 中身の不正な枠(`Malformed`、`Missing`、`BadEnum`)は WARN で飛ばし、切らない(新しい種類のメッセージのため)。
   - 切った後は、ホストのプロセスを Supervisor が終わらせて起動し直す(決定 12)。新しいホストは `Hello` で全状態を受ける。
   - 計画との差: 計画 4.3 は 3 回で `Unresponsive` にし「再接続まで」FloatingPolicy に答えさせるとした。socketpair のホストは再接続できないので、`Unresponsive` になったらすぐ切る(m2-plan 15.4 の W2)。

5. **ポリシーには全状態(`World`)を渡し、差分は送らない。**
   - `World`: `serial`、`outputs`(id、`HeadIdentity`、矩形、使える領域、スケール、`powered`)、`windows`(マップ済みの窓だけ: id、app_id、題、矩形、いちばん重なる出力、`state`、`minimized`、`hidden_by_policy`、親、`home`、`tag`)、`stack`(前から後ろ)、`window_focus`、`keyboard_owner_kind`、`pointer`。
   - 送るのは、`Welcome` の後(接続のたび)と、要求と事象の前で、最後に送った世界と(serial を除いて)違うとき(`Remote::send_with`)。事象は stack、ポインタ、キーボードの持ち主、serial を運ばないので、ホストは最後に受けた世界で決める。kokeWM が作る世界はどれも新しい serial を持つ。
   - 計画との差: m2-plan 1.4 の「全状態の後に差分」は採らず、変わったときに全状態を送る(W2)。X2 の形で 1 窓は約 100 バイト(64 窓で 6.3 KB、8000 窓で 808 KB)で、日常の窓の数では差分の利が小さい。
   - 窓の状態の事実(m2-plan 3 の 13): `minimized` と `hidden_by_policy` は別。出力が抜けると Rust が窓を残りの出力へクランプして `WindowChanged { reason: Rehomed }` を出し、`home`(`HeadIdentity` と矩形)を残す。戻すのはポリシー。
   - `tag` は窓ごとの不透明な札(256 バイトまで、空は無し)。kokeWM は中身を読まず、窓の生涯のあいだ、ポリシーの再起動と代わりの答えをまたいで持つ。C# の workspace はここに書く(m2-plan 15.7)。
   - workspace は契約に入れない。C# が `SetVisible` で作る(m2-plan 3 の 19)。

6. **ID は kokeWM の実行中に再利用しない。**
   - `PolicyWindowId { index, generation }` は `wm::WindowId` の部品。閉じた窓の ID はほかの窓を名指さない(世代つきの登録簿。世代が上限のスロットは使わない)。
   - `PolicyOutputId` は出力がつながっている間の ID。つなぎ直したモニタは新しい ID になり、同じモニタかは `HeadIdentity`(make、model、serial、connector)で見る。
   - `CallbackId` は宣言したポリシーのもの。宛先は宣言したポリシーで決めるので(決定 3)、FloatingPolicy の callback(1–3)とホストの callback がぶつからない(CP-M2-1 の F2)。
   - 要求の `seq` は 1 から振る。`Remote` の `Arbiter` は 1 つなので、接続をまたいでも再利用しない。`Failover` は自分の `RequestId` を振り、主の番号を写して持つ。

7. **wire と session**(`KP/wire/`、`KP/session.rs`、`KC/app/policy/remote.rs`)。
   - どのメッセージも 1 つの `ToPolicy` か `FromPolicy` で、varint の長さ + 本体で区切る(prost の `encode_length_delimited`、Google.Protobuf の `WriteDelimitedTo` と同じ)。本体は `MAX_FRAME` = 1 MiB まで(`KP/wire/frame.rs:14`)。
     - `Decoder` は前置きを自分で読み、上限に要るバイト数(1 MiB なら 3)を超えて続く前置きと、上限を超える長さを、本体を待たずに `TooLarge` で断る。`Encoder` は 1 枠を 1 つのバッファにし、上限を超える本体は `TooLarge` で断る。
     - X2 の golden の枠 `05 1A 03 08 AC 02`(`ToPolicy::Ping { nonce: 300 }`)を Rust と C# の試験で共有する。
   - handshake: ホストが準備できたら(C# は warm-up の後)先に `Hello { protocol_version, host_name }` を送る。kokeWM は `protocol_version` が `PROTOCOL_VERSION`(1、`KP/session.rs:12`)と**同じとき**だけ受け、`Welcome` と `FullState` を返す。その後、要求、事象、ping を送る。ホストは `Answer { seq, reply }`、`Pong`、自分からの `Commands` を送る。
   - 運び方: ホストは `[policy] host` の argv(起動時に 1 回読む。再読込では変わらない)を、監督するサービス `ServiceId::PolicyHost`(`RestartMode::Eager`)として起動する(`KC/app/runtime.rs:403-413`)。Wayland には待ち受けのソケット(`WAYLAND_DISPLAY`)でつなぎ、socketpair の片端を fd 3 として `KOKE_POLICY_FD=3` で渡す(close-on-exec を付けない唯一の fd)。C# のホストは変数を読んだら環境から消し、fd に FD_CLOEXEC を付ける(`policy/Koke.Policy.Host/`)。
   - kokeWM の側は非ブロッキング(`remote::channel::Channel`): 枠を送りの列に足し、相手が今取るだけを `send`(MSG_NOSIGNAL)で書いて、残りを溜める(決定 4 の 4 MiB まで)。1 回の読みは 1 MiB まで(残りは次の読みで)。ループは `State::connect_policy`、`policy_readable`、`policy_writable`、`close_policy` と、`policy_deadline`(要求の期限、代わりの答え、handshake の終わり、次の ping のいちばん早いもの)のタイマで回す。

8. **ポリシーからの命令と配置は、当てる直前の世界で `koke_policy::check` が検査する**(`KP/check.rs:75`、`:128`)。
   | もの | 断るとき | 直すもの |
   |---|---|---|
   | 窓を名指す命令 | 窓が世界にない(マップされていない、去った) | |
   | `Place` | 上に加え、矩形が有限でない、幅か高さが 0 以下 | 大きさは `MAX_EXTENT`(16384)まで。出力に `REACH`(32)× 32 論理 px(それより小さい窓は全体)を残していなければ、いちばん重なる(なければいちばん近い)出力へ最小の移動で動かす |
   | `ManageReply` | 位置か大きさが有限でない、大きさが 0 以下 | `Place` と同じ。大きさがなければ角の 32 × 32 を残す |
   | `Spawn` | プログラムがない、空、引数に NUL | |
   | `SetBindings` | キーのないバインド、同じキーの 2 つ | |
   | `SetTag` | 窓を名指す命令と同じ。札が `MAX_TAG`(256)バイトを超える | |
   - 「出力」は点いた出力、どれも点いていなければ全部。出力がなければ位置は変えない。
   - 1 つの決定の命令は同じ世界で検査し、1 つの束として当てる(`apply_batch`)。断った命令は DEBUG のログで捨て、ポリシーには知らせない(バインドは別。決定 11)。使えない `ManageReply` は WARN で、窓は最初の出力の使える領域の角に置く。
   - 検査の後も `wm` が自分の不変条件で断る(見えない窓への `Focus` など。`WmError`)。
   - 命令の一覧: `Place`、`Focus`、`Raise`、`Lower`、`SetVisible`、`SetState`、`SetMinimized`、`Close`、`CancelInteractive`、`Spawn`、`SetBindings`、`SetTag`(計画 4.3 の一覧に `SetMinimized` と `SetTag` を足した)。

9. **契約と `wm` の変換は `app::policy::bridge` の 1 か所にする**(m2-plan 3 の 10)。
   - `WindowId` ↔ `PolicyWindowId`、koke-geom の `Rect` ↔ 契約の `Rect`、`world(…)`、`event(Change, &World)`、`manage`、`effect(Checked<Command>) -> Effect`(`Wm(WmOp)`、`Close`、`CancelInteractive`、`Spawn`、`SetBindings`、`Tag`)、`placement`、`bindings_refused`。
   - `..` なしで分解し、往復の proptest を持つ。`wm` は契約の型を知らない。

10. **大きさを変える命令は `wm::txn` で束ねて当てる**(`KC/wm/txn.rs`、m2-plan 3 の 14)。
    - 大きさを変える束(最大化、大きさのある `Place`、SSD の切り替え)は、関わる窓がそれぞれ自分の configure を ack して commit するか、`TIMEOUT`(100 ms、WF の `transaction_timeout`。`KC/wm/txn.rs:21`)が過ぎるまで、位置と重なりを持ち、同じフレームで当てる。大きさを変えない移動と重なりはすぐ当てる。束は互いを待たない。
    - `poll_policy` は 1 回に最大 16 巡の決定を当てる(ある巡の決定の事象への命令が次の巡で来る)。

11. **キーのバインドはポリシーが宣言し、照合と実行は Rust がする**(`contract::BindingDecl`、`app::policy::bindings::PolicyBindings`)。
    - `BindingDecl { spec, action, flags }`。`action` は `Focused(WindowAction)`(`Close`、`Raise`、`Lower`、`SetState`、`SetMinimized`。フォーカスの窓への命令)か `Callback(CallbackId)`。`flags` は `repeat`、`when_locked`、`when_inhibited`(wire になければ旗なし)。
    - `SetBindings` は宣言したポリシーの組を置き換える。表は、設定のバインドの表(その Mod で書く)の上にポリシーの層として入れる(ADR-017 決定 5。層は 緊急 > 設定 > ポリシー)。FloatingPolicy の宣言(`FloatingPolicy::bindings()`)は最初から入っていて、ホストの `SetBindings` が表の上で置き換える。
    - 表が断った宣言は WARN で捨て、ほかは残す。ホストが宣言したときは、宣言を読むたびに(`SetBindings` の後と、設定のバインドが変わったとき)断ったものを `Event::BindingsRefused` で知らせる(理由 `Unreadable`、`Emergency`、`Configured`、`Duplicate`、`InputMethodKey`。全部取れば空)。
    - `Focused` の動作は、往復せずに Rust がその場でフォーカスの窓への命令として当てる(`check` を通す)。ホストが止まっていても効く。
    - `Callback` は宣言したポリシーへの `Binding` の要求で、答えを待つ間は入力を保留する(ADR-017 決定 4)。
    - **代わりのバインド**: ホストが決めない間(去った、`Hello` の前、切った後、手での退避。`Failover::primary_decides` が偽)、ホストの `Callback` のバインドは、同じキーの FloatingPolicy のバインドとして働く(`PolicyBindings::stand_in`、`KC/app/policy/bindings.rs:98`。書き方によらず `BindingSpec::same_keys` で比べる)。C# の既定のポリシーの Alt+Tab は FloatingPolicy の巡回になり、ホストが隠した窓にも届く。FloatingPolicy が結ばないキー(C# の workspace のキー)は飲んで何もしない(m2-plan 3 の 5、15.7 の W7)。ホストの宣言はホストが止まっても残り、次の `SetBindings` が置き換える。
    - 修飾子がすべて離れると `ModifiersReleased` を知らせる(Alt+Tab の巡回はそこで確定する)。

12. **ポリシーのホストは Supervisor が起動し直す**(`app::supervisor`、`app::services`。m2-plan 3 の 36)。
    - 1 つのインスタンスは、プロセスが終わり、**かつ** channel が閉じたときに終わる。
    - 失敗: 0 でない終了、信号、プロセスが動いたままの channel の切断(kokeWM が切った場合を含む。決定 4)。終わらせるときはプロセスグループに SIGTERM、5 秒で出なければ SIGKILL(`KC/app/services.rs:74`)。
    - 失敗の後は 0.5 / 1 / 2 / 4 秒で起動し直す。20 秒の内の 5 回目の失敗で諦め、再起動を求められるまで起動しない(`KC/app/supervisor.rs:30-35`)。諦めている間と起動し直すまでの間は FloatingPolicy がポリシー。
    - 0 での終了(ホストが自分で終えた)は起動し直さない。
    - `kokectl policy restart`(koke-ipc の `PolicyRestart`、`app::ipc::answer`)は `Supervisor::restart_requested` を呼ぶ: 動いているインスタンスを終わらせ、終わったら次を起動する(なければすぐ)。失敗の数を消す(諦めた後も)。再起動を始めたところで答え、`[policy] host` がなければ `not_found` で答える。
    - `[policy] host` がなければ、FloatingPolicy だけで動く。

13. **UI の木の場所を予約する。** `Event` と `Command` のフィールド番号 100–199 を UI の木(M6)に予約した(`PROTO:225`、`:382`。m2-plan 1.5 の C7)。M2 は何も送らない。

## 後の拡張(決めていない)

ここに書くのは方向だけで、決めた細部ではない。

- **契約 v2**: M3-0(準備)で設計する(2026-10-08 のユーザーの決定 7: M2 を閉じる → M3-0 → M3 → M4 → M5a / M5b → M6)。候補は次のとおり。
  - アニメーションとエフェクトの宣言(M4。実行は Rust が毎フレーム。設計書 §6.11 の `EffectRequest`)。
  - UI の木の差分(M6。100–199 の場所)。
  - workspace のまとまり、toplevel の要求、差分の `World`。
  - handshake の版の範囲(今は完全一致)。
  - スナップの領域の宣言(結果の「逸脱(スナップ)」。実行は Rust が毎フレームのまま)。
  - 装飾のカーソルの宣言: C# が定義するデコレーションカーソルを、Rust が合成で描く(2026-10-08 のユーザーの決定 8)。今の kokeWM はカーソルをすべて合成で描く(ADR-009 決定 1)。普通のカーソルは M5a で SDR の出力だけカーソルプレーンにし、HDR の出力は ARGB8888 の制約で合成のまま(ADR-009)。
- **ソースの形のホットリロード**: C# のホストの中に Roslyn(Microsoft.CodeAnalysis.CSharp、MIT)を入れ、ポリシーのソースをメモリでコンパイルして、プロセスを替えずに「世代」を差し替える案(`docs/design/m3-plan.md` の 3 の 29–32、計測は `docs/research/evidence/m3-x4/`)。nuget.org からの restore は一度だけ許す(2026-10-08 のユーザーの決定 3。版を固定し、以後は `--no-restore`)。調査が挙げた、そのとき直すこと: 世代を替えるたびに `SetBindings` を送る(空でも)、`CallbackId` を世代ごとに分ける、`IPolicy` の例外を捕まえる。今あるのはプロセスの再起動(`kokectl policy restart`)だけ。
- 利用者の書く任意の GLSL はこの契約に入れない。入れるのは、デバイスロストからの復帰、試用中の隔離、遅さの見張りがそろった後(M4 の後)で、それまで(M3 と M4)は組み込みのシェーダとパラメータだけ(2026-10-08 のユーザーの決定 4)。

## 検討した代替案

- **インプロセスの .NET、ネイティブの .so のプラグイン**(設計書 §6.11 で不採用): 未処理の例外でセッションが落ちる、ランタイムをアンロードできない、GC の停止がメインスレッドに乗る。
- **gRPC、MessagePack**(設計書 §6.11 で不採用): gRPC は重く、MessagePack は版の管理が弱い。
- **ポリシーを同期で呼ぶ**(設計書の M0 の形): 止まったホストが合成器を止める。
- **対話の移動とリサイズをポリシーの答えの後に始める**: ドラッグが遅れる。Rust が追従し、ポリシーには知らせる形にした。
- **`Unresponsive` の接続を再接続まで残す**(計画 4.3): socketpair のホストは再接続できない。切って Supervisor に起動し直させる形にした。
- **`World` の差分を送る**(m2-plan 1.4): 両側のコードが増え、日常の窓の数では利が小さい。変わったときだけ全状態を送る。
- **FloatingPolicy が引き継ぎで窓を並べ直す**: 切り替えのたびに画面が動く。新しい要求にだけ答える形にした(設計書 §6.11)。
- **ホストの callback のバインドを、ホストが答えないとき FloatingPolicy に聞く**: callback の ID は宣言したポリシーのもので、ホストのキーで FloatingPolicy の巡回が動いた(CP-M2-1 の F2)。宛先を宣言したポリシーで決め、代わりは同じキーの FloatingPolicy のバインドにした。
- **`wm::txn` をすべての命令に掛ける**(m2-plan 13 章の A10): 移動と重なりだけなら ack を待つ理由がない。大きさを変える束だけにした。
- **handshake で版の範囲を交渉する**: M2 は 1 つの木で両側を作るので、完全一致にした。契約 v2 で考える。

## 結果

- 良い点
  - S6b の s6-policy(`docs/research/evidence/m2-s6/`、m2-plan 15.10): C# のホストを pid ファイルで 6 回 SIGKILL し、そのたびに FloatingPolicy が代わり、0.5–1 秒後にホストが戻った(宣言 15、断り 0)。`kokectl policy restart` も 1 回通った。
  - 切り替えで窓が動かないこと、ホストのいない間のキーが FloatingPolicy の同じキーの動作をすること、札がホストの再起動をまたぐこと、保留した Shift+a が新しいフォーカスで "A" になることを L2 で確かめる(`KC/app/policy/tests.rs`)。e2e(W7)は本物の C# のホストで、札で workspace が戻ること、宣言が 1 つも断られないこと、止まったホストが SIGKILL で終わって戻ることを見る。
  - 合成器の状態はポリシーの誤りで壊れない: どの命令も検査を通り、`wm` の不変条件を L2 の毎回の poll の後で確かめる。
  - 両方の実装が同じ適合試験のベクトルを通る。X2 で往復は十分速い。
- 悪い点・影響
  - 版は完全一致なので、`.proto` を変えたら両側を作り直す。版の違うホストは切られ、起動し直しを 20 秒に 5 回まで繰り返して諦める。
  - ホストが callback のバインドに遅れると、入力が最大 50 ms 止まる。
  - FloatingPolicy に対応するもののないホストのキー(workspace のキーなど)は、ホストのいない間は何もしない。C# の workspace の並びは札(`tag`)からしか戻らない。
  - 世界は変わるたびに全体を送るので、費用は窓の数に比例する(X2 で 8000 窓が 808 KB、p99 約 12 ms。日常の外)。1 MiB の枠を超える世界は送れず、その接続は切られる(FloatingPolicy が代わる)。
  - C# のホストは `IPolicy` の例外を捕まえない(`policy/Koke.Policy.Host/PolicyHost.cs` が捕まえるのはプロトコルと I/O の例外だけ)。例外はホストを落とし、失敗として数えられて起動し直す。
  - `[policy] host` は起動時にだけ読む。ホストが 0 で終わると起動し直さない。
  - 断った命令はポリシーに知らせない(DEBUG のログだけ。バインドは `BindingsRefused` で知らせる)。
  - ダイアログのモーダルの印は契約にない。`.proto` の `World.stack` の注は「Front to back.」のままで、家族の規則(ダイアログは親のすぐ前)は Rust の契約の文書が書く(m2-plan 15.10 の残したもの)。
  - **逸脱(スナップ)**: U4 の間のユーザーの求めで足した窓のスナップ(1b4fe94。純粋な `wm::snap` と `app::interactive::snap`。上の縁で落とすと最大化、最大化の窓を動かすと戻す。m2-plan 3 の 17、15.11)は、Rust が実行し、ポリシーには前のとおり移動の始めと終わり(終わりの状態は `Maximized` か `Normal`)しか知らせない。設計書 §0 の「タイリングやスナップは後でポリシーとして足す」から外れる。契約 v2 でスナップの領域をポリシーの宣言として出し、毎フレームの実行は Rust に残す(上の「後の拡張」)。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B6-03 と B9-02 を、直しの波 2 で直した。B6-03 の残りと B9-01(ホストが答えと一緒に送る命令)は、今の振る舞いをここに書き、形は契約 v2(M3-0 の Z7)で決める(ユーザーの決定、2026-10-08。m2-codex-review.md の 10 章の B9-UD1 と B6-UD3 の (a))。決定は変えない。この ADR はマージのときに確定する。

1. **打鍵の規則は、ポリシーの答えのときにも勝つ**(決定 2 の「kokeWM の側の規則がポリシーの答えに勝つところ」に足す。B6-03)。
   - 前は、activation の要求の前に 1 回だけ、map、lock、打鍵(`typing_holds_off`)を見て、ポリシーに聞いた。答えを待つ間(ホストの答えの数 ms、期限の 100 ms まで)に打ち始めても、`Allow(true)` が打っている窓からフォーカスを取った。
   - ポリシーが許した activation は、その答えのときに同じ門をもう一度通す(`app::activation` の `Waiting::Allowed`。ポリシーには聞き直さない): 答えを待つ間に打ち始めていれば止め(`Typing`)、lock の間なら解除まで、unmap していれば map まで待つ。ホストの答えでも、期限での FloatingPolicy の答えでも同じ。
   - 試験: `app::policy::tests` の `typing_that_starts_while_the_host_decides_an_activation_holds_it_off`、`an_activation_the_host_allows_during_a_lock_applies_after_the_unlock`、`an_activation_the_host_allows_after_its_window_unmapped_waits_for_the_map`。
2. **種類の違う答えは、答えのないものとする**(決定 3 に足す。B9-02)。
   - 前は、期限内に要求と種類の違う `Reply`(activation への配置など。契約を破るホスト)が来ると、`Failover` が保留を外して代わりの答えを捨て、`apply_decision` は WARN を出すだけだった(activation は黙って落ち、新しい窓は決定 8 の使えない `ManageReply` と同じく最初の出力の角に置かれた)。
   - `Failover` は、期限内でも種類の違う答えは答えのないものとし、持っていた代わりの答え(FloatingPolicy の答え、`PrimaryAlone` なら空の命令)をその場で当てる(WARN「the policy answered a request with a reply of another kind」)。期限を待たない。
   - `Arbiter` と `Remote` は変えない。期限内に答えたので、決定 4 の逃した数は 0 に戻る(ホストは生きている)。
   - 試験: `app::policy::failover::tests::an_answer_of_another_kind_is_answered_in_its_stead`、`app::policy::tests::an_activation_answered_with_another_kind_is_decided_by_floating_policy`。
3. **ホストが答えと一緒に送る命令(付随の命令)は、ホスト自身の命令として当たる**(決定 3 と決定 7 の今の意味を書く。B9-01 と B6-03 の残り。直しはしない)。
   - C# のホストは、`Decide` と同じときに決めた命令(`IPolicy.TakeCommands`。たとえば `Workspaces` が activation を許すときの、その窓の workspace の切り替えと `Raise`、`Focus`)を、`Answer` の直前に別の `Commands` として送る(`policy/Koke.Policy.Host/PolicySession.cs`)。
   - kokeWM はそれを、ほかの `Commands` と同じくポリシー自身の命令として、検査して当てる(決定 8)。答えが期限を過ぎて捨てられても(答えだけが FloatingPolicy の答えに替わる)、kokeWM の打鍵の規則が activation を止めても(上の 1)、付随の命令は当たる。替わるのは答えだけ。ただしユーザーが手で退避している間(Mod+Ctrl+Shift+P)は、決定 3 のとおり、答えも付随の命令も捨てる(M2 の Codex の見直しの R3-03)。
   - ホストの状態(SDK の `Workspaces` の見せている workspace など)は付随の命令と一緒に進んでいるので、命令を捨てると、ホストと kokeWM の世界が次の事象までずれる。今の意味はそれを避ける。
   - 害: 利用者が自分の activation の規則を書くと、FloatingPolicy が断った activation でも workspace の切り替えが起きうる。同梱の DefaultPolicy では、別の workspace の窓の activation が答えの窓(数 ms、最大 100 ms)に打鍵と重なったときだけ、workspace が切り替わってフォーカスが動く。
   - 形は契約 v2(ADR-022 の草案、M3-0 の Z7)で決める。候補: `Answer` に命令を持たせて答えと一緒に当てるか捨てる、捨てた答えをホストに知らせる、M4 の群(activation の workspace の切り替えを、許された Allow の kokeWM の側の効果にする)で付随の命令そのものをなくす。SDK の変更は M3 の H1。
   - 試験: `app::policy::tests::commands_sent_ahead_of_a_late_answer_still_apply`(ホストが隠した窓の activation を期限で FloatingPolicy が許した後、遅れた答えの前に送った付随の命令が当たり、フォーカスを持っていた窓も隠す)。SDK の doc(`IPolicy.cs` の `Decide` と `TakeCommands`)と failover の module doc にも同じことを書いた。この 3 つは、この追記を書いた時点ではまだなく、マージの前に入れた(下の照合の追記の 2、m2-codex-review.md の 14 章の 3)。

## 追記: M2 の完了の照合(2026-10-08)

マージの前に、決定 1–13 と上の Codex の見直しの追記を、`m2` の 96b6baf(直しの波 3 の後)のコードと照らした。決定とコードの食い違いはない。決定は変えない。

1. **行番号**: `KILL_AFTER` が 1b4fe94 から動いたので、決定 12 の `KC/app/services.rs:66` をその場で `:74` に直した。ほかの行番号(`KC/app/policy.rs:66`、`KP/session.rs:12` と `:15`、`KP/wire/frame.rs:14`、`KC/app/runtime.rs:403-413`、`KP/check.rs:75` と `:128`、`KC/wm/txn.rs:21`、`KC/app/policy/bindings.rs:98`、`KC/app/supervisor.rs:30-35`、`PROTO:225` と `:382`)は 96b6baf でも同じ。
2. **Codex の見直しの追記の 3 の最後の項目は、96b6baf ではまだなく、マージの前に入れた**: 96b6baf の `IPolicy.cs` の `TakeCommands` の doc は「`Decide` と一緒に決めた命令を、その答えの直前に送る」とだけ書き、答えが期限を過ぎて捨てられても、kokeWM が打鍵で activation を止めても命令は当たることを書いていなかった。`Decide` の doc と failover の module doc にもその一文はなく、試験もなかった。マージの前に、`Decide` の doc に「一緒に決めた命令は答えが捨てられても当たる。捨てるのは答えだけ」、`TakeCommands` の doc に「答えが期限を過ぎて捨てられても、打鍵の規則が activation を止めても、ポリシー自身の命令として当たる。kokeWM が行わなかった activation のために workspace を切り替え、フォーカスを動かしうる」、failover の module doc に同じ一文を書き、試験 `commands_sent_ahead_of_a_late_answer_still_apply`(仕分けの B9-U1 の案)を足した。m2-plan 15.14 と m2-codex-review.md の 14 章の 3 が ADR-018 の確定の前に求めたものは、これで入った。
3. **記録(波 2 の B6-02)**: unmap か destroy した窓の dialog は、その窓が map していた間の親(なければ親なし)の dialog になる(`app::windows` の `hand_dialogs_up`)。ポリシーには、クライアントの `set_parent`(`app::xdg_shell` の `parent_changed`)と同じく事象を送らない。ポリシーが知るのは、次に送る `World`(決定 5。最後に送った世界と違えば、次の要求か事象の前に送る)の `windows` の `parent` からだけ。
4. **Codex の見直しの追記の 1 と 2 の照合**: 答えのときの activation の門(`app::activation` の `Waiting::Allowed` と `typing_holds_off`)と、種類の違う答え(`Failover` の WARN「the policy answered a request with a reply of another kind」と代わりの答え)は、書いたとおり。挙げた試験はすべてある。

## 追記: M4 の波 2(2026-10-11)

決定 11(手での退避の間の stand-in)は ADR-022 決定 15 が改めたとおりに実装した: 手での退避と GiveUp の間は組み込みの既定のバインドだけ(FloatingPolicy の宣言)で、ホストの宣言は kokeWM が取っておき、手での退避を戻すときに宣言し直す。stand-in はホストが去っている間(切断、起動し直しの待ち)だけ働く。ADR-022 の追記「M4 の波 2」の 5。

## 追記: M8 の普段使い(2026-12-06。起動とフォーカス)

judgment-log 148 章(ユーザーの答え「KM1+KM2+KM5 (Recommended)」、148.1 の J-12268)。決定 2 の activation の決定点と、kokeWM の側の規則(打っている間は聞かない)は変えない。

1. **押しの事実**(KM2。148.2 の J-12280、J-12281): 段 5 の接続では、要求の token に `from_press` が付く。token は、それを作ったクライアントの面の上の押しのシリアルで、30 秒(token の寿命)より前でなく作られ、その押しがその席の最新の押しかキーだった(その後にほかのボタンも機器のキーも下りていない)。kokeWM はポインタのどの押しでも(クライアントの面でなくても)と、機器のどのキーでも(行き先によらず)、席の最新の押しを決め直す。放しと動きは押しを終えない。作った時に決まる(`from_focused` と同じ)。版 4 以下には false。
2. **SDK の規則の trade-off**(J-12283、J-12284): 利用者が選ぶ `Activation.FromFocusedOrClicked` の下では、クリックで作った token は、持つもの(押されたクライアントか、それが token を渡したアプリ)が 30 秒の間、何度でも、後のクリックや打鍵の後でも自分の窓にフォーカスを取れる(効くのは 1 秒の打鍵の待ちだけ)。30 秒の内に来て窓の map か解除を待つ要求は、その後に(30 秒を過ぎても)作った時の事実で聞かれる(2026-12-07 の注、148.7 の J-12329)。既定と FloatingPolicy は `FromFocused` のままで、フェイルオーバーは既定より緩くならない。
3. **面より長く生きる token**(KM1。J-12278。Smithay の patch 20): token を求めた面(`set_surface`)が壊れても token は残り、面だけを忘れる(wlroots と同じ)。前は token を捨てたので、通知の面をクリックの 1 フレーム後に壊す mako の token による活性は、どのポリシーでも黙って落ちた。事実は作った時に凍っているので、フォーカスを奪う費えは増えない。去ったクライアントの token は、その `WlSeat` の handle を持ったまま、次の掃除(token の作りか期限切れの使いの時)まで残る(面なしで作った token と同じ上限)。台帳の `surfaces` は前のまま戻る。
4. **何もしない活性の INFO の行**(KM5。J-12286、J-12287): 断り、打鍵の待ち、期限切れは INFO「an activation does nothing」(窓の id、source、from_focused、from_press、outcome。タイトル、app id、token の文字列は書かない)。クリックごとに 8 行で、9 つ目が INFO の知らせ「activations that do nothing are logged at DEBUG until the next click」を書き、それと残りは次のクリックまで DEBUG。枠は席に 1 つで、どのクライアントの活性も分け合う(ほかの活性が先に 8 行を使えば、ユーザーが説明を求めるクリックの行も DEBUG。2026-12-07 の注、148.7)。待ちと活性は DEBUG のまま。
5. **知らない token の口**(J-12288。Smithay の patch 21。ユーザーの承認待ち。2026-12-07 に承認した: J-12336): 知らない token の活性(期限の後に掃いたもの、前の回のもの、偽り)は、面が窓なら同じ枠の INFO「an activation with a token kokeWM does not know does nothing」(窓の id だけ)、窓でなければ DEBUG。

## 参照

- [M2 実装計画](../design/m2-plan.md)(1.4、1.5 の C6 と C7、3 の 5、3 の 9–14、3 の 17、3 の 19、3 の 36、4.3、4.7、10 章、13 章、14.1、14.3、15.1 の A3 と W1 と W3、15.3 の A4、15.4 の W2 と CP-M2-1、15.6 の W4–W6、15.7、15.10、15.11)
- [設計書 §0、§1 の 11、§5.1 の `policy`、§6.11、§10](../design/architecture-proposal.md)
- [docs/research/evidence/m2-x2/](../research/evidence/m2-x2/)(C# の wire)、[docs/research/evidence/m2-s6/](../research/evidence/m2-s6/)(S6b の s6-policy)
- コード: `PROTO` と `proto/kokewm/policy/v1/conformance/`、`KP/`(`contract.rs`、`check.rs`、`session.rs`、`floating.rs`、`wire/`)、`KC/app/policy.rs` と `KC/app/policy/`(`failover.rs`、`remote.rs`、`remote/channel.rs`、`bridge.rs`、`bindings.rs`)、`KC/wm/txn.rs`、`KC/app/supervisor.rs`、`KC/app/services.rs`、`KC/app/activation.rs`、`policy/`(C# の Wire、Sdk、Host、Default、Tests)
- ADR-007(契約の区分。追記「M2」)、ADR-009(HDR 出力のカーソル)、ADR-017(入力とキーの所有。バインドの層と保留)
