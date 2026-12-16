# CP-M3-1b の Codex の見直し(記録)

- ステータス: 記録(2026-10-10、直しの波の統合の時点)。束 E1–E3 の見直し、仕分け、直しの波(E1、E2、E3 の 3 つの束)、統合(CP-M3-2 の直しの波と一緒に、3bec7fa の上)と門まで。
- 範囲: ブランチ `m3` の 21722e5..80208d5(M3 の波 3 の後半: C2、P4、R3、R4、H4 の残り、H5)。行番号は 80208d5 の版で確かめた。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m3-1b/E<n>.md`、その仕分け(`results.json`)、直しの作業者と見直しの報告(`target/m3/cp1b-fix/results-e2e3.json` と統合の指示)、赤の記録(`target/m3/cp1b-fix/red/<ID>/`)、patch(`target/m3/cp1b-fix/E<n>.patch`)。
- 判断: `docs/design/judgment-log.md` の 18 章(E1 は J-559–J-576、E2 は J-577–J-589、E3 は J-590–J-602、統合は J-633 から)。
- 略: `core/` = `crates/kokewm-core/src/`、`ph/` = `policy/Koke.Policy.Host/`、`pt/` = `policy/Koke.Policy.Tests/`。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: E1–E3 の 3 つの束。3 つとも終了コード 0 で、1 回で完了した。回し直しはない。Codex は読むだけで、ビルドも試験も GPU も使っていない。
- **指摘**: Codex は 16 件(critical 4、major 10、minor 2)。仕分けの後は critical 3、major 5、minor 8。判定は 16 件とも確か(取り下げ 0、重複 0)。ユーザーの決定が要る項目はなかった。
- **確かな critical**(3 件): E1-01(キャプチャ先のクライアントの dmabuf の fence を、表示と相乗りの submit が GPU で待つ)、E1-02(表示中の BO を描き先にすると表示のフレームごと失敗し、9 回目に `PresentFailed`)、E2-1(listen していない fd の security-context でセッションが終わる)。**3 件とも直した**。
- **確かな major**(5 件): E1-03(描かないフレームのキャプチャにカーソルが写らない)、E1-05(ロストの試験が提出済みの capture の失敗を断言しない)、E3-01、E3-02(メモリの上限を超えさせたソースが隔離されない 2 つの道)、E3-05(last-good への昇格が状態のファイルに出ない)。**5 件とも直した**。
- **minor**(8 件): E1-04、E1-06、E1-07(P5 で直っていた。L0 の期待だけ足した)、E2-2、E2-3、E3-03、E3-04 を直した。E2-4 は仕分けどおり文書だけにした(5 章)。
- **ユーザーに見せるもの**(6 章): E2 の束が足した Smithay の patch 12(ADR-002 決定 4)。M6 まで進める goal の下で patch 9–11 と一緒に採った。

## 1. 束の記録

時刻と Codex の session id は書かない。重さは critical / major / minor。

| 束 | 中身 | モデル | tokens | Codex の重さ | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| E1 | キャプチャのエンジン(C2。`core/app/capture.rs`、`core/vk_smithay`、`crates/koke-render`、`crates/koke-gpu` の submit と import) | gpt-6.1-sol | 199,457 | 2 / 3 / 2 | 2 / 2 / 3 | 7 / 0 / 0 / 0 |
| E2 | D-Bus の境と呼び手(P4、R3、R4。`crates/koke-dbus`、`core/app/security_context.rs`、`core/app/portal.rs`、Smithay の security-context) | gpt-6.1-sol | 139,385 | 2 / 2 / 0 | 1 / 0 / 3 | 4 / 0 / 0 / 0 |
| E3 | C# のホストのホットリロード(H4 の残り、H5。`ph/`、Supervisor) | gpt-6.1-sol、fast、medium | 148,615 | 0 / 5 / 0 | 0 / 3 / 2 | 5 / 0 / 0 / 0 |
| 計 | — | — | 487,457 | 4 / 10 / 2 | 3 / 5 / 8 | 16 / 0 / 0 / 0 |

## 2. 仕分けの規則

CP-M3-0 の記録(`docs/design/m3-codex-review.md`)の 2 章と同じ。確かな critical / major は次の CP の前に直す。確かな minor は、小さければ直しの波で直し、そうでなければ記録して回す。ADR の決定やユーザーの決定に触れるものは、直さずにユーザーに聞く(今回は該当なし。E1-01 の ADR-010 決定 11 の改めは、ADR-015 の B1-01 と同じ理屈の延長として仕分けが「ユーザーの判断は要らない」とした)。

- 重複: なし。近いもの: E1-04(完了の時点の transform)は CP-M3-2 の F1-04(hotspot)と同じ型で、F1-04 は CP-M3-2 で minor として後に回した。E1-06(`BufferRing` の slot だけの返却)は CP-M3-2 の F2-3 の根で、E1-06 の lease が F2-3 の根も直した。
- Codex の答えのうち採らなかった案: E2-2 の `require_portal_backend`(xdp-gnome は名前を持つ前にチャネルを開くので毎回断る。J-416)、E2-1 の直しを kokeWM の層だけにする形(作業者が Smithay の patch 12 も足した。J-577)、E2-3 の 5 秒の期限(25 秒にした。J-586)、E3-04 の木の filter だけの形(編集器のファイルを変化にする。J-596)。

## 3. 各束の仕分けの表

仕分けの表(`results.json` の `table`)をそのまま写し、その後に直しの結果を書く。判断の番号は `docs/design/judgment-log.md` の 18 章。

### 3.1 E1(キャプチャのエンジン)

仕分けの注: Codex は exit 0 で終わり、出力も完全だった（gpt-6.1-sol、199,457 tokens、再試行なし）。stderr にあるのは binary_ninja_mcp の接続エラーと timeout 設定の警告だけで、レビューには影響していない。7 件すべてを 80208d5 のコード（git show）で確かめ、7 件とも「確か」と判定した。重大度は #4 だけ major から minor に下げた。#1 の「signal しない fence」という書き方は言い過ぎ（カーネルの fence はドライバのタイムアウトで必ず有限時間に signal する）。ただし有限の停止でも繰り返せるし、つなげれば TTY の 12 s のフリップ上限を超えうる（ADR-015 追記 M2 の B1-01 と同じ型）ので、critical のままにした。

| ID | Codex | 判定 | 重大度 | 要点 | 直し方（テストを先に） |
|---|---|---|---|---|---|
| E1-01 | critical | 確か | critical | キャプチャ先のクライアント dmabuf の implicit fence（WRITE）を、表示と相乗りの submit が GPU で待つ。CAPTURE を持つクライアントが全出力を止められ、つなげれば TTY の 12 s 上限で PresentFailed（ADR-015 の B1-01 と同じ型）。「signal しない fence」は誇張だが、有限の停止を繰り返せる | L3 headless：宛先に長い書き手の fence を付け、別の窓のフレームが進むこと（赤）。L2：readiness が Pending の間は乗せない。koke-gpu：待ち済みの印の target は export しない。calloop で宛先を待ってから、要求単位の許可で描く。ADR-010 決定 11 と ADR-015 に追記 |
| E1-02 | critical | 確か | critical | surface と同じ BO（同じ fd から作った別の wl_buffer も）を宛先にすると AliasedImport で表示フレームごと失敗し、Dropped → 乗り直しを繰り返して 9 回目に Stop::PresentFailed | L3 headless：同じ BO の surface と capture で、capture は buffer_constraints 1 回、表示は進み、失敗数は 0（赤）。koke-render L3：その capture だけを Refused にする。Submission に書き先の検査を足し、Encoded に capture ごとの結果を持たせる |
| E1-03 | major | 確か | major | カーソル外の部分更新で Smithay がカーソル要素を描かず、list.cursor が None になる。相乗りの capture にカーソルが渡らず held も消えるので、埋め込みカーソルが写らない（普段の使い方で起きる） | koke-render L3：カーソル外の部分更新を挟み、相乗りの embedded・capture-only の両方に写り、隠した後は写らないこと。今のカーソル範囲を draw() と別に渡し、cursor_shown(current, drawn) にする |
| E1-04 | major | 確か | minor（下げた） | 完了待ちの Drawn に、完了の時点の transform を付けて success する。ただし窓は描いてから配送までの 1〜2 ループだけで、回転の瞬間の 1 フレームのメタデータの誤りなので minor | L2：完了を保留して transform を変え、旧フレームは旧 transform。transform を CaptureDrawn に固定する |
| E1-05 | major | 確か | major | ten_device_losses_during_a_capture は両方の結果を許し、failed をログに出すだけ。提出済みの capture を unknown で失敗させる道を一度も断言しない | 観測口（test-only）と gpu_delay で提出済み・未配送を作る。偶数回は Ready、奇数回は Failed(unknown) を断言し、readback の台帳、取り直しの成功、failed==5 も断言 |
| E1-06 | minor | 確か | minor | BufferRing の返却が添字だけなので、旧世代や clear の前の slot 0 の返却が、新しい Busy の slot 0 を Free にする（P5 まで未使用） | P5 の前に lease（slot+serial）にし、L0 を足す |
| E1-07 | minor | 確か | minor | Interval で Unchanged のとき期限が進まず、next_deadline が過去を返し続ける（P5 でタイマにつなぐと空回り。今は dead code） | P5 の前に unchanged(id, now) を足すか、next_deadline を idle の送り直しだけにする。L0 の期待を改める |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| E1-01 | **直した**。フレームが来たとき、描き先の dmabuf の各プレーンの未完了の読み手と書き手(`koke_gpu::pending_users`。`EXPORT_SYNC_FILE(WRITE)` のその時の写し)を、calloop の source(`core/app/capture/dest_wait.rs`)で待ち、空くまでフレームを乗せない。その dmabuf は別のキャッシュに `import_awaited_target` で import し、GPU では待たない。待ちを作れなければフレームだけ `unknown`。台帳 `capture.waits`(クライアント単位)。ADR-010 決定 11 を改め、ADR-015、ADR-005、ADR-003 に追記(J-559–J-564) | L3 `app::headless::gpu_tests::a_capture_into_a_busy_dmabuf_does_not_hold_the_outputs`(3bec7fa では commit が読みの後にしか出なかった)、L2 `app::capture::tests::a_frame_whose_buffer_is_busy_waits_without_holding_the_others`(試験だけの口 `State::hold_capture_frames_on` の pipe で)、koke-gpu の L3 3 本 |
| E1-02 | **直した**。koke-render が encode のパスの前に `Submission::writes_alias` で確かめ、別名になるキャプチャだけを飛ばして `Encoded::refused` で返す。クライアントは `buffer_constraints`、出力のフレームは成功し、失敗の予算に入らない。出力の描き先は断らない(J-565、J-566) | L3 `a_capture_into_the_buffer_a_window_shows_is_refused_alone`(3bec7fa では `Some(PresentFailed)` で終わった)、koke-render の L3 |
| E1-03 | **直した**。描画の状態がフレームの要素の列からカーソルの範囲を取り、`CaptureView::show_cursor` と `FrameRecorder::show_cursor` で渡す。タイルがちょうどその範囲を持つときだけ使う。隠せば古いカーソルは写らない(J-567、J-568) | L3 `vk_smithay::gpu_tests::effects::cursor::a_capture_shows_the_cursor_a_frame_does_not_redraw`(カーソルから離れた所を 8 回変えた後。3bec7fa ではカーソルの画素がなかった)、koke-render の L3 |
| E1-04 | **直した**。乗せる直前の出力の transform をシンクに渡し、フレームが配送まで持つ(J-569) | L2 `a_frame_is_told_the_transform_it_was_drawn_with` |
| E1-05 | **直した**。`--debug-gpu-delay 40` で GPU を遅らせ、奇数回は台帳 `capture.readback` が 1(描いた、届けていない)になってから注入し、そのフレームが 1 回だけ `unknown` で失敗、読み戻しが 0 に戻る、取り直しが Ready、失敗が全部で 5 回を断言する(J-570) | `ten_device_losses_during_a_capture` の書き直し。製品は正しかったので赤はない。代わりに、前の試験を写しで数え、10 回の注入のどれでも描いたフレームがなかった記録 |
| E1-06 | **直した**。`BufferRing` は `Lease { slot, serial }` を渡し、lease で返す。遅い返却は何も空けない。キャストのシンクはバッファごとに最新の lease を持つ(J-571) | L0 `a_late_return_never_frees_the_busy_target_of_its_slot` |
| E1-07 | **直っていた**(波 4 の P5 の `CaptureScheduler::unchanged`)。指摘の 2 つの期待を既存の L0 に足した(J-572) | 既存の L0(赤は作れない。`red/E1-07/` は README だけ) |

### 3.2 E2(D-Bus の境と呼び手)

仕分けの注: Codex は exit 0 で終わり、再試行もなかった。critical 2 件、major 2 件を指摘した。4 件とも 80208d5 で自分で確かめた(git show、calloop 0.14.4 と zbus 5.14.0 のソース)。読むだけで、何も実行していない。1 は確か で、critical のまま。普通のクライアントならどれでもコンポジタを落とせる。2 は事実としては確か だが、critical から minor に下げた。前提の「素通しの session bus」がある時点で、sandbox は flatpak-spawn --host(org.freedesktop.Flatpak)や systemd の StartTransientUnit でもう抜けられる。そのうえ、この弱点は J-416 に見直しの項として書いてある。Codex の案(require_portal_backend)は J-416 のとおり xdp-gnome を毎回断ってしまうので採らない。採るのは caps を PORTAL_DIALOG だけに絞る軽い対策。3 は「期限がない」という点は確か。ただ害が出るのは、バスや logind(polkit の遅い答え)が詰まったときだけ。そのときも、届いた知らせは遅れて処理されるだけで失われず、inhibitor がないときの道に落ちる。major から minor に下げた。4 は J-431 と ADR-024 に既知の限界として書いてある。DbusService はプロセスの中で一度しか起動せず、止めた後はすぐプロセスが終わる。今の製品には害がないので minor にした。

| ID | Codex | 判定 | 重大度 | 要点 | 対応 |
|---|---|---|---|---|---|
| E2-1 | critical | 確か | critical(Codex のまま) | 普通のクライアントは誰でも、listen していない fd(pipe の読み端など)を security-context の listen_fd に渡せる。読み取り可能になると accept() が ENOTSOCK で失敗し、その Err が calloop 0.14.4 の `process_events(...)?` を経てセッションを終わらせる。ORDINARY は SECURITY_CONTEXT を含む | 試験を先に書く。security_context/tests.rs に pipe、接続済みの socket、listen 前の socket を渡す赤の試験を足し、ループが生きていて別のクライアントが roundtrip できることを確かめる。直しは kokeWM の層で、serve で listener source を包み、Err を WARN と PostAction::Remove にする。任意で Smithay patch 9 として Commit 時の sockopt 検査も足す |
| E2-2 | critical | 確か(事実) | minor(下げた) | ServiceChannel は呼び手を確かめず、ORDINARY と PORTAL_DIALOG の接続を渡す。ただし前提の「素通しの session bus」があれば、sandbox はもう flatpak-spawn --host や systemd --user で抜けられるので、この経路で増える特権はない。J-416 に見直しの項として書いてある。Codex の require_portal_backend 案は xdp-gnome を毎回断るので採らない | 任意の硬化として、接続の caps を PORTAL_DIALOG だけにする。先に赤の試験(この接続から特権の global が一つも見えない)を書き、ADR-024 決定 10 と J-416 の記述を直す |
| E2-3 | major | 確か | minor(下げた) | method_timeout を設定していないので、GetNameOwner と Inhibit に期限がない。害が出るのはバスや logind が詰まったときだけで、PrepareForSleep は購読済みなので失われず遅れるだけ(inhibitor なしの道に落ちる)。コンポジタのループは止まらない | 安い対策として、connect() に .method_timeout を足す。先に、偽 logind の Inhibit が答えないまま true を送ると、期限内に空の delay で Preparing が届くことを確かめる赤の試験を書く |
| E2-4 | major | 確か(既知) | minor(下げた) | 停止すると worker を executor ごと捨てるので、RemoveMatch や飛行中の inhibitor fd が残り得る。J-431 と ADR-024 に既知の限界として書いてある。DbusService は一度しか起動せず、止めた後はプロセスが終わるので、今は害がない | 今は直さない。プロセスの中で起こし直すようにするときに、停止を ticked の中で処理する形にし、EOF の試験を足す |

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| E2-1 | **直した**(2 層)。Smithay の patch 12: `create_listener` で、Unix の stream のソケットで listen していない fd にプロトコルの `invalid_listen_fd`(launcher は切られ、合成器は残る)。kokeWM の `SandboxListener`: 源の誤り(`EMFILE` など)と、受け付けるものなしの 16 回続く目覚め(`shutdown` した listen のソケット)で、その context だけを終える。台帳 `app.sandbox_listeners`(J-577–J-583) | L2 `app::security_context::tests` の `a_listen_fd_that_is_not_a_listening_socket_is_refused`(5 種の fd。赤は ENOTSOCK がループの誤りになった)、`a_listening_socket_its_launcher_shut_down_is_no_longer_served`(赤は DidNotConverge)、`a_listener_that_fails_ends_its_context_and_not_the_loop`(赤は `EMFILE` がループから出た)、`a_closed_context_serves_no_new_client` に台帳 |
| E2-2 | **直した**(軽い硬化)。ServiceChannel の接続は `PORTAL_DIALOG` だけ(前は `ORDINARY \| PORTAL_DIALOG`)。呼び手は今までどおり確かめない(J-416、J-584) | L2 `a_service_connection_is_a_client_with_the_portal_dialogs_caps`(赤は capture の global が見えた) |
| E2-3 | **直した**。両方のバスの接続に zbus の `method_timeout`(`DbusConfig::with_call_deadline`、既定 `DEFAULT_CALL_DEADLINE` の 25 秒)(J-585、J-586) | L2 `app::portal::tests::a_logind_that_never_answers_inhibit_still_tells_of_the_next_sleep`(専用の system bus の偽の logind、期限 300 ms。赤は 10 秒待っても届かない) |
| E2-4 | **文書だけ**(仕分けどおり)。`DbusService` の rustdoc、`service.rs` の module doc、ADR-024 の追記 CP-M3-1b の E2 の 3、architecture.md(J-587) | — |

### 3.3 E3(C# のホストのホットリロード)

仕分けの注: codex exit 0 after about 3 minutes (gpt-6.1-sol, fast tier, medium effort, 148,615 tokens). E3.md is complete: 5 major, 0 critical, 0 minor. Codex did not build or run anything, and none of its suggestions are applied. I checked every claim against `git show 80208d5:` for GenerationalPolicy.cs, PolicyHost.cs, PolicySession.cs, PolicyMarkers.cs, GenerationFeed.cs, PolicySource.cs, SourceSet.cs, PolicyReport.cs, supervisor.rs (MAX_WANTED=3, then 5 failures in 20 s gives up), ADR-023 H5 addendum 6, and the tests GenerationTests, StatusTests and PolicySourceTests. All five code facts are true. I lowered two to minor: finding 3 needs a deliberately broken IReadOnlyList, and finding 4 only happens when a directory with a dot in its name is moved, and the next save fixes it. Findings 1 and 2 share one fix: move the memory check into Activate(PolicyImage). Something Codex did not raise: the existing rule and the proposed one both measure the working set on the session thread while the feed's Roslyn build can run on another thread, so the blame can occasionally land on the wrong source. That was already true before this commit and is not filed as a finding.

| ID | Codex | 判定 | 重さ | 要点 | 直し(テスト先行) |
|---|---|---|---|---|---|
| E3-01 | major | 確か | major(据え置き) | メモリを上限超えまで確保してから起動に失敗するソース(Create/Load/Connected が投げる)は隔離されない。Swap の条件は `_active?.Hash == image.Source.Hash` が要るため成立しない。75 → EndWell → 次のホストが同じソースを再び差し替える、を繰り返し、Supervisor の 10 分 3 回を超えると失敗に数えられ、20 秒 5 回で GiveUp。追記 6 が塞ぐはずの輪がそのまま残る(起き方は狭い) | GenerationTests に Theory(ThrowsAsItStarts、Connected が投げる見本)。読み値 [100, 500]、上限 300 で RestartWanted・隔離・pending を確かめる(前の試用が続いている場合は pending がその試用に戻ることも)。Samples/HogsAndThrows と ProcessTests で 75 と隔離を確かめる。直しは Activate(PolicyImage) の失敗の道にも上限の規則を入れる(FailTrial のあと AbandonTrial で前の試用に戻す)。ADR-023 追記 6 と決定 8 の表、architecture.md の条件を「差し替えた、または起動に失敗した未信頼のソース」に広げる |
| E3-02 | major | 確か | major(据え置き) | Welcome より先に届いた最初の世代は Start → Activate を通り、working set を測らない。未信頼のソースが上限を超えても隔離も 75 もなく、10 秒たって要求に答えれば last-good に昇格し、それ以後は信頼済みのまま 75 を繰り返しうる。既存のメモリ試験はどれも Start(1, null) のあと Swap | 赤: Welcome の前に Offer(Binds)、読み値 [100, 500] → SessionEnd.RestartWanted と隔離を確かめる。直しは上限の判定を Activate(PolicyImage) に移す(E3-01 と同じ場所。放した世代の数えは Swap に残す)。PolicySession の 87 行がすでに RestartWanted を見ている。既存の試験の読み値の列も直す |
| E3-03 | major | 確か | minor(下げた) | Outgoing/ReplyOf の列挙は watchdog.Leave() の後。独自実装の IReadOnlyList の列挙で止まると捕まらず、その間の SIGTERM は「呼び出しの合間」と扱われる。わざと壊したコレクションが要るので普段の使い方では起きず、例外はもともと捕まえている。以前からある道 | 見本 HangsInItsCommands(列挙で眠る IReadOnlyList)で、見張りが捕まえることを確かめる赤の試験(Connected は始まりの限界で)。直しは変換を Watched の中に入れる |
| E3-04 | major | 確か | minor(下げた) | IsSource が拡張子で判定するため、`Rules.v2` のように点を含むディレクトリの移入・移出・改名を取りこぼす。SourceSet.Read はその中も読む。rm -r や git checkout はファイルごとのイベントが出るので取りこぼさず、次の保存で直る | PolicySourceTests に Rules.v2 の移入・移出・改名の 3 つの赤の試験。直しは IsSourceTree(点で始まる部分と bin/obj を除く)を Created/Deleted/Renamed の両側に使い、Changed だけ .cs に絞る |
| E3-05 | major | 確か | major(据え置き) | Tick で last-good に昇格しても report に知らせないため、状態のファイルは `on_trial: true` のまま残る。ホットリロードが成功するたびに起きる普通の道 | 赤: HeardReport と ManualClock で Swap(Binds)、11 秒進め、Decide → 最後の行が `running 1 <hash> False`、LastGood が更新され pending が消えていることを確かめる。直しは Tick の `_trial = null` の後に `_report?.Running(active.Number, active.Hash, onTrial: false)`(問題の記録は消えない) |

補足: 今の規則も E3-01/02 の直しも、セッションのスレッドで working set を測る。そのあいだ別スレッドで次の保存のコンパイル(Roslyn)が走っていると、まれに別のソースのせいにしうる。以前からある性質なので項目にはしていない。user_decision が要る項目はない(E3-01 の ADR の条件を広げるのは、すでに決めた規則の素直な延長)。

| ID | 結果 | 赤から緑にした試験 |
|---|---|---|
| E3-01 | **直した**。メモリの上限の判定を `Activate(PolicyImage)` に移し、起動に失敗した未信頼のソースも隔離する。前の試用は pending に戻す(`MarkerRules.TrialFailed(s, hash, stillOnTrial)` の 1 回の書き)。報告は 1 回(J-590–J-594) | `pt/GenerationTests` の `ASourceThatTakesTheHostPastItsLimitAndDoesNotStartIsPutAside`(`ThrowsAsItStarts` と新しい見本 `ThrowsAsItConnects`)、`ASourcePutAsideAsItDidNotStartLeavesTheTrialPending`、`TheLastGoodSourcePastTheLimitAsItStartsIsNotPutAside`、`pt/ProcessTests` の `AHostThatAFailedStartTookPastItsMemoryEndsWith75AndPutsItAside`(見本 `HogsAndThrows`) |
| E3-02 | **直した**(E3-01 と同じ場所)。Welcome の前の最初の世代も測る | `AFirstGenerationThatTakesTheHostPastItsLimitIsPutAside` |
| E3-03 | **直した**。返った命令を wire の形にする列挙を `Watched` の中に入れた(`Connected` は始まりの限界、`Notify` と `Decide` は決める限界)(J-595、J-602) | `WalkingTheCommandsACallReturnedIsWatched`(Connected、Notify、Decide。見本 `HangsInItsCommands`) |
| E3-04 | **直した**(仕分けの案から外れた形)。事象の種類で分ける: 作った・移し入れた項は `.cs` かディレクトリ、消した・移し出した項は何でも、書きは `.cs` だけ(J-596。J-453 を改めた) | `pt/PolicySourceTests` の `ADottedSubdirectoryMovedInRenamedOrMovedOutIsAChange` |
| E3-05 | **直した**。`Tick` が last-good に上げたとき `_report.Running(number, hash, onTrial: false)`(J-597) | `ATrialThatBecomesTheLastGoodOneIsReported` |

赤の記録は `target/m3/cp1b-fix/red/E3-0n/`(5 つの指摘で 1 つの赤の回のログ)。見直しの役は E3-03 の試験の時間の余裕を広げた(J-602)。

## 4. 直しの波

作業者の決まりは CP-M3-0 の記録の 5 章のまま(worktree ごとに `CARGO_TARGET_DIR` を分ける、`flock target/locks/build.lock scripts/capped.sh` で回す、`/tmp` に書かない、試験を先に書いて赤を見る、作業者はコミットしない、作業者ごとに別の見直しの役)。

- **基**: E2 と E3 は 7d05bff(波 4 の前)、E1 は 3bec7fa(波 4 の後)。worktree は `target/wt-cp1b-{E1,E2,E3}`。差分は `target/m3/cp1b-fix/{E1,E2,E3}.patch`。
- **判断の番号**: E1 は J-559 から振り、E2 と E3 は記録に書かなかった。統合が 18 章で CP-M3-2 の束と一緒に振り直した(J-633)。

| 束 | 指摘 | 結果 | 見直し |
|---|---|---|---|
| E1 | E1-01–E1-07 | 6 つを直し、E1-07 は直っていたと記録した。41 ファイル、+1957/−184。作業木の門: `check.sh` 0、`check-cs.sh` 0、`check-gpu.sh -p koke-gpu -p koke-render -p kokewm-core` 2847 通過、e2e の煙は 16 のうち 15(`private_services::fixture_private_session_and_system_buses_answer` は 3bec7fa の木でも同じに落ちた。J-576) | 受けた。直しなし(J-576) |
| E2 | E2-1–E2-4 | 3 つを直し、E2-4 は文書。Smithay の patch 12 を足した。21 ファイル、+641/−68。作業木の門: `check.sh` 0、`check-gpu.sh -p kokewm-core` 2335 通過、e2e の煙は 14 のうち 13(同じ fixture。作業木の socket の道の長さ、J-489) | 受けた。直しなし。security_context と `portal::tests` の 21、koke-dbus の 36 を回し直した(J-589) |
| E3 | E3-01–E3-05 | 5 つとも直した(C# だけ。Rust は変えていない)。11 ファイル、+369/−60。作業木の門: `check-cs.sh` 0(xunit 302)、`check.sh` 0 | 受け、E3-03 の試験の時間の余裕を広げた(J-600–J-602) |

## 5. 後に回すもの

次の CP を止めないもの。M3 の項目は m3-plan に足さず、ここを正とする。

| ID | 重さ | 扱い | いつ |
|---|---|---|---|
| E2-4 | minor | `DbusService` を止めるときの drain(後片付けの `RemoveMatch` と届く途中の `Inhibit` の fd)。プロセスの中で起こし直すときに、止めを `ticked` の中で扱い EOF の試験を足す(ADR-024 の追記 CP-M3-1b の E2 の 3、J-587) | `DbusService` をプロセスの中で起こし直すとき |
| PipeWire のキャストの dmabuf(E1 の作業者の気づき) | — | `CaptureDest::Dmabuf` は消費者の残りの fence を今も GPU で待つ。E1-01 と同じ型の止まり(J-560)。CP-M3-2 の見直し(F2)は指摘しなかった | 消費者の fence(SyncTimeline)を扱うとき、または S7 で止まりを見たとき |
| E2-3 の隣(見直しの気づき) | — | `GetNameOwner` と `RequestName` の期限の専用の試験はない(`Inhibit` の試験と同じ接続の `method_timeout`) | 任意 |
| E3 の working set(仕分けの気づき) | — | セッションのスレッドで working set を測る間に、別のスレッドで Roslyn のコンパイルが走ると、まれに別のソースのせいにしうる。前からある性質 | 要れば M4 |
| `Start` の 75(E3 の見直しの気づき) | — | last-good のソースか、すでに上限を超えたホストが `Start` で超えると 75 を求める。新しいが既に 300 MiB を超えたホストは GiveUp まで起こし直しうる(J-601) | 本物のセッションで 75 の繰り返しを見たとき |
| `nested_policy_hot_reload` の `"on_trial": false`(E3-05 の任意の部分) | — | e2e で昇格を待つには 10 秒の試用が e2e の予算に要る(J-597) | e2e の予算が許すとき |

## 6. ユーザーに見せるもの

1. **Smithay の patch 12**(ADR-002 の決定 4。E2-1。J-577): security-context の `create_listener` で listen の fd を確かめ、プロトコルの `invalid_listen_fd` を出す。upstream の cf43a02 の欠陥で、公開の API を変えない。patch 9–11(CP-M3-1a の記録の 6 章)と同じく、M6 まで進める goal の下の直しで採った。否なら ADR-002 の追記 CP-M3-1b の patch 12 のとおり外す(kokeWM の層の `SandboxListener` だけが残り、悪い fd は最初の事象でその context だけを終える)。【推奨: 承認する】
2. `main` へのマージは、M3 の受け入れ(S7a と S7)の後にあらためて聞く。

## 7. 統合と門(2026-10-10)

CP-M3-2 の直しの束と一緒に、1 つの統合で合わせた(`docs/design/cp-m3-2-review.md` の 7 章も同じ文)。

- **当てた順**: 3bec7fa の上に `git apply --3way --binary` で E2、E3(7d05bff から)、E1、F1、F2、F3(3bec7fa から)を 1 つずつ当て、そのたびに stage した。ぶつかりは両方を残して合わせた: E2 は `core/app/census_keys.rs`(波 4 の `capture.offscreens` などのキーと)、`core/app/portal/tests.rs`(波 4 の ScreenCast、Screenshot、ScreenSaver の試験と E2-3 の試験)、ADR-005、020、024、ADR の README、architecture.md、judgment-log.md。E1 は ADR-005 と ADR の README。F1 は judgment-log.md。F2 は ADR-010 と judgment-log.md。F3 は judgment-log.md。E3 はぶつからなかった。束ごとに、当てたファイルが作業木と同じこと(3bec7fa から誰も触れていないファイル)と、patch の足した行がどれも残っていること(両方が触れたファイル)を確かめた(J-634)。
- **判断の番号**: 束が並んで同じ番号を取ったので、judgment-log の 18 章を 1 つにし、E1 の J-559–J-575 を残してほかを束の順に振り直した。作業者の報告と見直しの報告にあって行のなかった判断も行にした(J-633、J-635)。
- **統合の直し**: 統合の全部の段の 1 回目で、F2 の束の `nested_xdp_gnome::nested_xdp_gnome_window_cast`(作業者が回せず、ダイアログのキーを推測した試験。J-623)が `Start` の応答 1(取り消し)で落ちた(`check-gpu-full-1.log`)。窓のダイアログは、モニタのと同じく「Remember this selection」に焦点があり、窓を選ぶまで Share が押せないと読み、キーを Tab(窓の一覧の最初の行へ)、Space(選んで有効に)、Shift+Tab 2 回(Share へ)、Space に替えた(J-636)。全部の段の 2 回目で通った(6.1 秒)。赤は 1 回目の落ち(`check-gpu-full-1.log`)。窓のダイアログのキーごとの写真を撮る探りの回(写しの木で段の一覧を絞る)は、作業の決まりに照らして回さなかった(J-636)。ほかに統合で直したコードはない。
- **門**(本体の作業木、既定の `target/`。ログは git の外の `target/m3/cp2-fix/integ/`): `scripts/check.sh` は直しの前の木で終了コード 0(`check-1.log`。ワークスペースと drm-ffi と e2e の単体の試験 3319 通過、0 失敗、15 無視。fmt、clippy の 2 つの feature の組、check-deps、check-forbidden、check-spdx、Smithay と drm-ffi の patch の逆当て、shellcheck)、最後の木で も終了コード 0(`check-2.log`)。`scripts/check-cs.sh` は終了コード 0(`check-cs-1.log`。xunit 302、Rust の launcher の試験。C# は統合で変えていない)。`scripts/check-gpu.sh --tier full` は 1 回目が終了コード 100(`check-gpu-full-1.log`。GPU の試験 2862 通過、21 飛ばし。e2e 419 通過、16 飛ばし。全部の段の ignored の 9 のうち 5 通過、`nested_xdp_gnome_window_cast` が落ち、fail-fast で残りの 3 は回らなかった)、ダイアログのキーを直した 2 回目が 終了コード 0(GPU の試験 2862 通過、21 飛ばし。e2e 419 通過、16 飛ばし。全部の段の ignored の 9 つ全部通過: 2 つの churn、`nested_device_lost_during_an_ime_restart`、`nested_portal_restore_token`(F3-04 で広げた形の初めての回。kokewm の起動は 4 回)、`nested_xdp_gnome_contract`、`nested_xdp_gnome_window_cast`、`nested_xdpw_screencast`(F2-7 で強めた検査の初めての回)、`headless_mutter_screencast_4k60`(600 秒)、`fixture_xdp_gnome_contract`)(`check-gpu-full-2.log`)。前に `target/locks/no-gpu` はなく、kokewm と kokewm-reap は走っていなかった。デスクトップの指紋は GPU の各回の前後で変わらなかった(`fp-before-1.txt` と `fp-after-1.txt`、`fp-before-2.txt` と `fp-after-2.txt`)。作業木で落ちた `private_services::fixture_private_session_and_system_buses_answer`(E1、E2 の作業木。J-576)は本体の e2e の回でどちらも通った(J-489 と同じく作業木の socket の道の長さ)。F3-04 の赤の probe は、本体のコードに mutation だけを足した写しの作業木で、絞らない `check-gpu.sh --tier full` を回して見た: `nested_portal_restore_token` が `kokewm-restart-2` で「xdp-gnome showed a dialog」で落ちた(git の外の `target/m3/cp2-fix/red/F3-04/integ-full-tier-3.log`。J-637)。長い道の作業木では e2e の前に専用の system bus の試験が落ちたので、短い道の作業木で回し直した(J-638)。その回の指紋も前後で変わらなかった(`fp-before-3.txt`、`fp-after-3.txt`)。
- **統合の見直し**: 6 つの patch を別の作業木で当て直して比べ、失われたものも二重のものもなかった。`share_window_in_dialog` の doc comment の落ちの理由を推測と書き直し、ADR-010 と judgment-log に注を足した。コメントと文書だけなので `check.sh` だけを回し直した(J-639)。
- **閉じ**: 確かな critical 3 と major 5 は全部直り、統合の門は通った。CP-M3-1b は閉じた。

## 8. 完了しなかった束

なし。E1–E3 はどれも 1 回で終了コード 0 で完了した。
