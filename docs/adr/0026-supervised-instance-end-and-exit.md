# ADR-026: 監督する起動の終わりと kokeWM の終了(プロセスグループ、grace、SIGKILL、刈り取り、終了コードの写像)

- ステータス: 承認済み(2026-11-20、M7 のマージ。ユーザーの答え「全部おすすめで」(`docs/design/m7-merge-questions.md` の Q1 の (a)。judgment-log 121.10 の J-8258)で、M3 の実装と照らして確定した。受け入れのセッションは 1 回の軽い受け入れと普段使いに替わった(J-5120–J-5122))。前は草案(2026-10-10、M3 の波 3 の後半の H4 の残り)。CP-M3-1b で見て、M3 の完了で実装と照らして確定する(2026-11-20 に確定した)。
- 置き換えるもの: ADR-020 の決定 1(監督)。決定 1 の Supervisor と Services の分担、サービスと再起動の型、失敗と backoff と `GiveUp`、再起動の求め、起動の前の検査、置き場、「started client」の印は、下の決定 1 に写してそのまま残す。変えるのは、起動の終わりの定義(B5-04)と終了(B5-03)と、ADR-020 の追記 M3 の H4 が決定 1 に足した終了コードの写像(ここへ移した。決定 3)。ADR-020 のほかの決定は変えない。
- 番号: ADR-025 の次の空き(m3-plan 10 章の「新しい ADR(M3 の H4)」)。追記でなく新しい ADR にするのは 2026-10-09 のユーザーの決定(ADR-020 の追記「M2 の完了でのユーザーの決定」の 2)。
- 範囲は M2 の Codex の見直しでユーザーが決めた(2026-10-08、B5-UD1、UD2。ADR-020 の Codex の見直しの追記の 12): プロセスグループを終わらせてから次を起こすのは「失敗して起こし直す起動」と「Terminate を送った起動」だけで、clean exit と `restart = "never"` では残った group に触れない。

パスの略: `KC/` = `crates/kokewm-core/src/`。

## 背景

- ADR-020 決定 1 は、1 つの起動の終わりを「プロセスが終わり、自分の接続を持つサービスではその接続が去ったとき」とし、終了では動いている起動のプロセスグループに SIGTERM だけを送るとした。
- M2 の Codex の見直し(`docs/design/m2-codex-review.md`)の B5-03: 終了は SIGTERM だけで、SIGKILL も刈り取りもしない。SIGTERM で終わらないサービス(止まった、固まった、TERM を無視する)は kokeWM の後に残る。再起動や切断の直後に終了すると、置いた SIGKILL のタイマも捨てる。残った fcitx5 は次のセッションの起動の前の検査を断らせる。
- B5-04: leader の終わりだけで process group を忘れ、残った子孫のまま次の起動に進む。restart の求めや cut の Terminate で leader が SIGTERM で終わると、`arm_kill` は leader がまだ刈られていないときしか SIGKILL を送らないので、TERM を無視する member が残る。届くのは利用者の設定(同じ group に常駐の子を作ってから失敗する on-failure のラッパー、子を作る `[policy] host` や `[ime] command`)と、子のプロセスを持つサービス(satellite の Xwayland)。
- 仕分け(git の外の `target/codex-review/B5-triage.md` の 3 章と 8 章)は直し方を決めていた: 終了は leader を刈らずに置いて最後に待つ、group を終わらせる起動では leader を刈った後に group に SIGTERM と KILL_AFTER の SIGKILL を送り、短い周期で group が空になるのを待ってから監督に終わりを知らせる。「leader が終わったら常に group を終わらせる」(Codex の案)は採らない: `restart = "never"` の `sh -c 'waybar & swaybg &'` やフォークして終わるランチャーが残したユーザーのアプリを kokeWM が殺すため。
- kernel は、PGID として付いた task がある間は番号を放さない(`linux/kernel/pid.c`)。zombie の leader も group を持つ。

## 決定

1. **監督は、純粋な `Supervisor` が決め、`Services` が当てる**(`KC/app/supervisor.rs`、`KC/app/services.rs`。ADR-020 決定 1 から写した部分)。
   - サービスは `ServiceId::{Satellite, InputMethod, PolicyHost, Startup(n)}`。再起動の型は `RestartMode::{Eager, OnDemand, Never}`(ADR-020 決定 1 のまま)。
   - 失敗は、サービスの写像(決定 3)が `Failed` とした終わり(既定では 0 でない終了コードと信号)と、プロセスが生きているのに接続が去ったこと(プロセスは止める)。待ちは 0.5、1、2、4 秒で、20 秒の内に 5 回目の失敗で諦める(`GiveUp`)。諦めた後は、再起動を求められるまで起こさない。
   - 再起動の求め(`kokectl ime restart` と緊急の組、`kokectl policy restart`)は、動いている起動を止め、それが終わったらすぐ次を起こす。止めるのは記録した pid のプロセスグループだけで、SIGTERM を送り、`KILL_AFTER`(5 秒)で終わらなければその group に SIGKILL を送る。名前で `pkill` しない。
   - 起動の前の検査(`StartCheck`)、`Supervisor` と `Services` の置き場(`Runtime`)、pidfd と departure の pipe(チャンネルの閉じ)で聞くこと、「started client」の印、バインドのプログラムも同じ道で起こすことは、ADR-020 決定 1 のまま。

2. **1 つの起動が終わるのは、プロセスが終わり、自分の接続を持つサービスではその接続が去り、group を終わらせる起動ではそのプロセスグループが空になったとき**(B5-04。`Services::reaped`、`ServiceLoop::drain`、`drained`)。
   - group を終わらせる起動は、kokeWM が SIGTERM を送った起動(再起動の求め、接続の departure、kokeWM が切ったホスト)と、`restart` が `Never` でなく、終わりが `Clean` でない起動(`Failed` と `RestartWanted`。どちらも次の起動が来る)。`Clean` の終わりと `Never` のサービスは、残した group に触れない(ユーザーの決定の範囲)。
   - leader を刈った後に group(`killpg(pid, 0)`)がまだあれば、SIGTERM を送っていなければ group に送り、SIGKILL のタイマ(`KILL_AFTER`)がなければ置き、50 ms ごとに group が空になったか(`ESRCH`)を見る。その間、起動は `running` に残り(`serves` もその group を助手として数える)、監督はまだ終わりを聞かない。接続の departure(Channel のサービスはプロセスの終わりでチャンネルを閉じるので、すぐ来る)は持っておき、group が空になったら、終わり(`exited`)を先に、departure を後に監督に知らせる。監督は純粋なまま変えない。
   - group が SIGKILL の後も `KILL_AFTER` を過ぎて残れば(kokeWM が signal できない member など)、WARN「a service's process group outlives its SIGKILL; starting the next instance anyway」を出して、監督に終わりを知らせる。
   - SIGKILL のタイマは、leader を刈ったときでなく、起動の終わり(group が空になった、または要らなかった)で外す(ADR-020 の Codex の見直しの追記の 6 の「刈ったらタイマを外す」を「group が空になったら外す」に替える。予定どおり)。タイマは、leader がまだ刈られていないか、group を待っている起動にだけ SIGKILL を送る(pid の番号は group が空になるまで再利用されない)。group が空になってからタイマを外すまでの 50 ms 未満の間に、同じ番号を得たプロセスが group の leader になる競りは残る(事実上届かない)。

3. **終わりの意味はサービスの spec が持つ**(ADR-020 の追記 M3 の H4 から移した。m3-plan 4.5、A5)。
   - `ExitKind::{Clean, Failed, RestartWanted}`: `RestartWanted` は「起動し直してほしい」。`Eager` はすぐ起動し直し(backoff なし)、失敗に数えない。`OnDemand` は止まり、次に求められたときに backoff なしで起動する。`Never` は起動し直さない。10 分の中で 3 回までが失敗でなく、4 回目からは失敗として数える(失敗の backoff と `GiveUp` に入る)。求めた起動し直しは失敗の記録を消さない。自分の接続を持つサービスで、接続の departure が終わりより先に聞こえても、終わりが `RestartWanted` なら失敗にしない。
   - `ServiceSpec::exit: fn(ProcessEnd) -> ExitKind`。`ProcessEnd { status: Option<i32>(信号なら None), asked: bool }` の `asked` は、kokeWM がその起動に SIGTERM を送った後に終わったこと。`plain_exit`(0 が `Clean`、ほかは `Failed`)が fcitx5、satellite、`[[startup]]` のもの。ポリシーのホストの写像は `KC/app/policy/remote.rs` の `host_exit`: 0 は `asked` のときだけ `Clean`(頼まれずに 0 で終わったのは利用者のコードの `Environment.Exit(0)` で、`Failed`)、75(`HOST_EXIT_RESTART`)は `RestartWanted`、ほかは `Failed`。ホストの終了コードの意味(ADR-020 の追記 M3-0 の波 1b の 1、ADR-023 決定 11)を知るのはこの関数だけで、監督はサービスを知らない。

4. **kokeWM の終了は、サービスのプロセスグループに SIGTERM、grace、SIGKILL、刈り取りまで**(B5-03。`Services::shut_down`、`EndingGroups::settle`、`Runtime::exit`)。
   - 終了の手順の 1(`Runtime::close_clients`)で、何も起こさなくなり、源とタイマ(backoff、SIGKILL、group の待ち)を外し、動いている起動(group を待っている起動も)のプロセスグループに SIGTERM を送る。leader はまだ刈らない(zombie のまま group の番号を持つ)。`Services::shut_down` は、その group の一覧(`EndingGroups`)を返す。
   - 終了の手順の最後(出力とデバイスを放した後。TTY では KMS とヘッドを放した後なので、止まったサービスが遅らせるのはプロセスの終わりだけで、VT の受け渡しではない)に `EndingGroups::settle` が、`KILL_AFTER` まで 10 ms ごとに leader を `WNOHANG` で刈り、group が空になったかを見る。残った group には SIGKILL を送り(WARN「a service did not exit after SIGTERM; killing it」)、さらに 1 秒待つ。それでも残るものは WARN を出して終わる(D の状態の子で終了が止まらないように、待ちは有限)。
   - 再起動や切断で SIGTERM を送った直後(SIGKILL のタイマが置いてある起動)に終了しても、その起動は一覧に入り、同じく SIGKILL まで送られる。
   - バインドのプログラムと `--run` のクライアントは、今までどおり SIGTERM だけ(ユーザーのアプリで、group はユーザーのもの)。終わってしまった `Clean` の起動や `Never` のサービスが残した group にも触れない(決定 2 と同じ範囲)。
   - 終了の要約の行(送った group の数)と `ExitChecks` は変えない。

5. **試験**(赤の記録は git の外の `target/m3/wave3b/red/B5-03/`、`B5-04/`)。
   - B5-03: `KC/app/services/tests.rs` の `the_exit_kills_a_service_that_ignores_sigterm_and_reaps_it`(grace の後に group がなく、leader は刈られている。前は settle の道がなく group が残った)、`the_exit_keeps_the_kill_of_an_instance_being_ended`(再起動の求めで SIGTERM とタイマを置いた直後の終了でも、group がなく刈られている)。
   - B5-04: `a_failed_instance_s_process_group_is_gone_before_the_next_starts`(TERM を無視する member を残して 3 で終わった起動の次は、member が終わってから起きる。失敗は 1)、`a_restart_kills_a_group_member_that_ignores_sigterm`(leader は TERM で終わり member は無視する。grace の後に member が殺され、その後に次が起きる)、守り `a_startup_entry_that_exits_cleanly_keeps_its_children`(`Never` で 0 で終わった entry の子は生きたまま)。`the_exit_of_a_policy_host_closes_its_channel` は、プロセスの終わりでチャンネルがすぐ閉じ(holder はまだ生きている)、holder(失敗したホストの group の member)が終わってから次のホストが起きる形に改めた(前は holder が生きたまま次が起きることを固めていた)。
   - 決定 3(ADR-020 の追記 M3 の H4 の 3 から移した): 監督の L0(`a_wanted_restart_starts_at_once_and_is_no_failure`、`more_than_three_wanted_restarts_in_10_min_are_failures`、`a_wanted_restart_whose_connection_departed_first_is_no_failure`、`a_wanted_restart_of_an_on_demand_or_run_once_service_starts_nothing`)、写像の表(`KC/app/policy/remote/tests.rs` の `the_host_exits_mean_what_the_table_says`)、本物のプロセスの L2(`KC/app/services/tests.rs`: 頼まれずに 0 で終わったホストは backoff の後に起動し直して失敗 1、75 で終わったホストは失敗 0 で起動し直す、ほかのサービスの 75 は失敗)。C# の Launcher を監督の下で動かす e2e(`KC/app/services/tests/csharp.rs`。`check-cs.sh` の 4 が走らせる): hang、`Environment.Exit(0)`、stack overflow のソースはどれも失敗 1 回で隔離され、次のホストが組み込みの既定で答え続ける(`GiveUp` に届かない)。差し替えでメモリの上限を超えさせたソースは隔離され、75 の起動し直しは失敗 0 で、続かない(CP-M3-1b。ADR-023 の追記 M3 の H5 の 2)。試用中にセッションが終わっても(kokeWM の終了の SIGTERM)ソースは隔離されない。赤の記録は git の外の `target/m3/wave3a/red/H4-*`。

## 検討した代替案

- **leader が終わったら常に group を終わらせる**(Codex の B5-04 の案): `restart = "never"` の entry やフォークして終わるランチャーが残したユーザーのアプリを kokeWM が殺す。ユーザーの決定で範囲を絞った。
- **終了でも leader を刈ってから group を見る**: 刈った後は group が空になると番号が再利用されうる。終了では leader を zombie のまま置いて group の番号を持たせ、刈るのは待ちの中で group を見る直前にした。
- **SIGKILL の後にブロックする `waitpid`**(B5-05 で退けたのと同じ): D の状態の子で終了が止まる。待ちは `KILL_AFTER` と 1 秒の有限にした。
- **cgroup(`cgroup.kill`)でサービスを囲う**: TTY の kokeWM を logind のセッションの scope の外へ出すと seat が取れなくなりうる(ADR-020 の追記 M3-0 の Z12 と同じ理由)。
- **監督(`Supervisor`)に group の状態を持たせる**: 監督が純粋でなくなり、試験が時計とプロセスに依る。group の待ちはプロセスを当てる `Services` の仕事にし、監督には終わりを遅らせて知らせるだけにした。
- **group を待つ間も departure をすぐ監督に渡す**: 監督は「プロセスが生きているのに接続が去った」として Terminate と失敗(`LostConnection`)を返してしまう。終わりを先に、departure を後に渡す。

## 結果

- 良い点
  - SIGTERM を無視するサービスも、kokeWM の終了の後に残らない。残った fcitx5 が次のセッションの IME を断らせることがない。
  - 失敗して起こし直すサービスと、再起動や切断で止めたサービスの次の起動は、前の起動の group が残したプロセスと並ばない(satellite の Xwayland、ラッパーが起こした常駐の子)。
  - ユーザーのアプリ(`Never` の entry やランチャーの残したもの、バインドのプログラム、`--run`)は今までどおり kokeWM が殺さない。
- 悪い点・影響
  - TERM を無視するものが残れば、次の起動は最大 `KILL_AFTER`(5 秒)遅れ、kokeWM の終了も最大 6 秒遅れる(出力とデバイスを放した後)。
  - group を待つ 50 ms の周期のタイマが、待つ起動ごとに 1 つ増える。
  - group の番号の再利用の競り(決定 2 の最後)は残る。
  - ホストが `setsid` せずに起こした子(ポリシーのホストの `notify-send` など)は、ホストの失敗の後に group と一緒に終わる。ホストの `notify-send` は `setsid` で起こす(ADR-023 の追記 M3 の H5)。

## 参照

- [M3-0 と M3 の実装計画](../design/m3-plan.md)(4.5 の表、5 章の H4 と「M2 の Codex の見直しから」の H4、10 章)
- [M2 の Codex の見直しの記録](../design/m2-codex-review.md)(B5-03、B5-04、B5-05、B5-08、10 章の B5-UD1、UD2)
- ADR-020(決定 1、追記: M2 の Codex の見直しの 5、6、12、M2 の完了でのユーザーの決定の 2、M3-0 の波 1b、M3 の H4)、ADR-023(決定 8、11、追記 M3 の H4、M3 の H5)
- コード: `KC/app/supervisor.rs`、`KC/app/services.rs`(`EndingGroups`、`Draining`、`ServiceLoop::drain`)、`KC/app/runtime.rs`(`Runtime::exit` の手順 6)、`KC/app/policy/remote.rs`(`host_exit`)
