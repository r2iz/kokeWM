# ADR-024: ポータルと D-Bus の面

- ステータス: 承認済み(2026-11-20、M7 のマージ。ユーザーの答え「全部おすすめで」(`docs/design/m7-merge-questions.md` の Q1 の (a)。judgment-log 121.10 の J-8258)で、M3 の実装と照らして確定した。受け入れのセッションは 1 回の軽い受け入れと普段使いに替わった(J-5120–J-5122))。前は草案(2026-10-10、M3 の波 3 の P2 と P3 を入れたときに書いた。同じ日に波 3 の後半の P4 と R3 を、波 4 の P5、P6a、P6b、P7 と P4 の残り(`PORTAL_DIALOG` の積み方)を足した)
  - m3-plan.md(第 1 版)の 3 の 13、3 の 14、3 の 17、3 の 19、3 の 41、3 の 46、3 の 47、3 の 51、4.1、4.4、5 章の P2、P3、P4、R3、X5 の記録(`docs/research/evidence/m3-x5/README.md`)、設計書 §6.4 に基づく。
  - 今の中身は P2(koke-dbus の土台)、P3(DisplayConfig)、P4(Introspect、ServiceChannel、呼び手の検査。決定 9–11)、R3(logind。決定 12)、P5(ScreenCast。決定 13、14)、P6a(Shell.Screenshot と書き込み。決定 15、16)、P6b(ScreenSaver。決定 17)、P4 の残り(`PORTAL_DIALOG` の積み方。決定 18)、P7(portals.conf、起動し直しの順、`XDG_SESSION_TYPE`。決定 19)の分。P1(xdpw の暫定。e2e は決定 13 の試験に書いた)は、その項目でこの ADR に足す。M3 の完了で実装と照らして確定する。

パスの略: `KD/` = `crates/koke-dbus/src/`、`KC/` = `crates/kokewm-core/src/`。

## 背景

- 設計書 §6.4 は、Mutter 互換の D-Bus の面を zbus のスレッドで出し、xdg-desktop-portal-gnome(xdp-gnome)を使うと決めた。ポータルが D-Bus で起動されるより前に名前を取っておく順も §6.4 にある。
- m3-plan 3 の 17(A8、F14): zbus は専用のスレッドで既定の async-io で動かし、tokio は入れない。面ごとのトレイトで、問いは型つきのメソッド、答えは async の 1 回きりの受け手で期限つきに待つ。std の mpsc を zbus の executor で待つと、他の呼び出しとシグナルが期限の間止まるため。メインは D-Bus を待たない。
- m3-plan 3 の 47(R1): zbus は環境がないと `$XDG_RUNTIME_DIR/bus` と `/var/run/dbus/system_bus_socket` に落ちる(`zbus-5.14.0/src/address/mod.rs:62-103`)。Sandbox の外の実行がユーザーのバスで `org.gnome.Mutter.*` を取りうる。ADR-007 の追記 M3-0 の 1 は、koke-dbus が `unix:` のアドレスだけを受ける案を P2 で決めるとした(zbus の `unixexec:` と `ibus:` の transport はプロセスを起こす)。
- X5(2026-10-09): xdp-gnome 50 が使う面と順、型は、本物の mutter 50.5 の introspection と gnome-shell の入れた XML から自分で起こした表にある。DisplayConfig について xdp-gnome は、起動で `GetAll`(性質 6 つ)、ScreenCast のダイアログの前に `GetCurrentState()` を呼び、restore data のモニタを `(connector, vendor, product, serial)` の後ろ 3 つで照らす。

## 決定

1. **koke-dbus は adapter で、専用のスレッド 1 つで D-Bus を受け持つ**(3 の 17。ADR-007 の追記 M3-0 の 1 と M3 の P2)。
   - `DbusService::start(config, mutter, events)` がスレッド `koke-dbus` を起こし、その中の `async_io::block_on` で、つなぐ、面を出す、知らせを流す。zbus の接続は `internal_executor(false)` で作り、zbus の executor の `tick` も同じスレッドで回す(zbus の内部の executor のスレッドを足さない。async-io が自分で起こす駆動のスレッド `async-io` と、zbus が unix のソケットにつなぐときに使う `blocking` のスレッドの池は、async-io の実行の環境の補助で、D-Bus を受け持つ 2 つ目のスレッドではない。レビューで足した)。drop で止めの合図(チャネルを閉じる)を送り、スレッドを join する。接続が閉じ、名前はバスに返る。(P5 から、スレッドは終わりに自分の作った接続を `Connection::close` で閉じる(1 秒まで)。接続の executor に残るタスク(シグナルの購読を外すタスク)が接続を持ち続け、名前を返さなかったため。`app::portal` の `a_face_whose_name_another_process_owns_is_not_published` が ScreenCast の名前で見つけた)
   - 公開の API に zbus の型とエラーはない(`DbusError::Thread` だけ)。バスに届かない(5 秒の期限)、名前が取れないは WARN と「面を出さない」で、app のエラーにしない。
   - app への知らせは、app が渡す `Fn(DbusEvent) + Send` の閉包(koke-dbus は calloop を見ない。app が calloop のチャネルに包む)。

2. **名前は面ごとに順に DO_NOT_QUEUE で求め、取れない面だけを外し、終わりに `Ready`**(3 の 17、4.4)。
   - 順は 4.4: ScreenCast、DisplayConfig、Introspect、ServiceChannel、Screenshot、ScreenSaver。`Face` の列挙の宣言の順がこれで、今は `ScreenCast`(P5 から)、`DisplayConfig`、`Introspect`、`ServiceChannel`(P4 から)、`Screenshot`、`ScreenSaver`(P6a と P6b から)。
   - 面ごとに、object を先に出し(名前を取った直後の呼び出しが object のない名前に届かない)、名前を `DoNotQueue` で求める。ほかのプロセスが持てば(zbus の `NameTaken`)、または求められなければ、その面の object を外し、WARN と `DbusEvent::NameLost(name)`。最後に `DbusEvent::Ready` を 1 回。純粋な順序は `KD/publish.rs` の `publish`(トレイト `FaceHost` の上。L0 は偽の `FaceHost`)。
   - 面がない、アドレスがない、バスに届かないときも `Ready` を出す(待たせる意味がない)。

3. **どの面を出すか、どこに出すかは app が決める**(3 の 17、3 の 47)。
   - `config.toml` の `[portal] mutter = true | false`。書かなければ kokeWM 自身のセッション(TTY)で出し、ネストで出さない(`KC/app/portal.rs` の `dbus_config`)。
   - アドレスは app が自分の `DBUS_SESSION_BUS_ADDRESS` を読んで渡す(`Runtime::start_services`)。koke-dbus は既定のバスを探さない(`check-deps.sh` は `session()` と `system()` の呼び出しで落ちる)。
   - koke-dbus の `BusAddress::parse` は `unix:path=` の 1 つの項目(`guid` は可。パスは `%XX` を解いて絶対)だけを受ける。ほかの transport、`runtime=yes`、`dir=`、`tmpdir=`、`abstract=`、`;` で並べたものは断る(ADR-007 の追記 M3-0 の 1 の提案を採った)。断った値は app が WARN して使わず、koke-dbus はアドレスがないので WARN して何も出さない。

4. **監督するサービスは面の `Ready` を待って起こす**(設計書 §6.4 の順)。
   - 面を出すとき、`Runtime::start_services` は `[[startup]]`、ポリシーのホスト、X の satellite、入力メソッドを置いておき、`DbusEvent::Ready` か 2 秒(`PORTAL_READY_DEADLINE`。WARN)の早い方で起こす。autostart のアプリがポータルを起動しても、その前に名前がある。メインは待たない(calloop のチャネルとタイマ)。
   - 面を出さないとき(ネストの既定、`mutter = false`)は今までどおりその場で起こす。

5. **問いは型つきのトレイトのメソッドで、答えは `Reply<T>` を期限つきで待つ**(3 の 17)。
   - `mutter::MutterBackend: Send + Sync`(`display_state() -> Reply<DisplayState>`、P4 から `windows() -> Reply<Vec<WindowEntry>>` と `open_service_connection() -> Reply<OwnedFd>`)。D-Bus のスレッドで呼ばれ、問いを送ってすぐ返る。app の実装 `PortalBackend` は問いを calloop のチャネルでメインに渡し、メインが `State::answer_portal` で出力の表から答える。
   - `Reply<T>` は async-channel の bounded(1)(`Reply::channel()`)か、答えの決まったもの(`Reply::ready`)。D-Bus のスレッドは期限(`DEFAULT_ANSWER_DEADLINE` の 2 秒。`DbusConfig::with_answer_deadline`)まで await し、他の呼び出しとシグナルはその間も進む(zbus はメソッドごとに task を作る)。期限を過ぎれば `org.freedesktop.DBus.Error.TimedOut`、`Answer` が答えずに落とされれば(kokeWM が止まる)すぐ `org.freedesktop.DBus.Error.Failed`。`Answer::send` は待たず、待つ者がいなければ false。
   - 2 秒は、GDBus の呼び手(xdp-gnome)の既定の 25 秒より十分短く、メインの 1 回の反復より十分長い(推論)。
   - 期限の待ちと止めの合図との競いのために、koke-dbus は async-io を直接の依存にする(zbus と同じ版。タイマと `block_on`)。ADR-007 の追記 M3 の P2。

6. **逆向きの知らせは `MutterHandle`**(4.4)。
   - `MutterHandle`(`Send`、clone)の `monitors_changed()` は unbounded のチャネルに送るだけで待たない。D-Bus のスレッドが受け、DisplayConfig を出していれば serial を 1 つ進めて `MonitorsChanged` を出す。
   - app は `State::link_portal(handle)` の後、`add_output`、`remove_output`、`outputs_changed` のたびに知らせる(フレームが同じでも、バックエンドが変化として渡したものは知らせる。refresh の変化はフレームに出ないため)。(2026-12-11 の注、151 章の CP2 の段 GO の W9#2: `add_output` で知らせるのは、その後半の `publish_output` になった。TTY は出力を `stage_output` で置いて最初のフレームを描き、通ってから `publish_output` で知らせる。最初のフレームが落ちた出力は `discard_staged_output` で外し、知らせない)

7. **DisplayConfig は読むだけ**(P3、3 の 19)。
   - `org.gnome.Mutter.DisplayConfig`(`/org/gnome/Mutter/DisplayConfig`)。kokeWM 自身の zbus の定義で、名前と型は X5 の表から(mutter の XML は写さない。ADR-001 の追記 M3-0 の 3)。
   - `GetCurrentState() → (u serial, a((ssss) a(siiddada{sv}) a{sv}) monitors, a(iiduba(ssss)a{sv}) logical_monitors, a{sv} properties)`。出力ごとに 1 つのモニタ: id は `(connector, make, model, serial)`(EDID から。同じモニタはどの `OutputId`、どのコネクタでも後ろ 3 つが同じで、restore token が kokeWM の再起動と差し替えを越える。設計書 §6.4)、モードは今の 1 つ(`WxH@HZ` の名前、今のスケールだけを支え、`is-current` と `is-preferred`)、`display-name`(make と model、なければコネクタ)、`is-builtin`(eDP、LVDS、DSI)。logical monitor は出力の論理の原点、スケール、transform(`wl_output` の番号)で、表の最初の出力が primary。全体の性質は `layout-mode` 1(論理)と `supports-changing-layout-mode` false。
   - `ApplyMonitorsConfig` は `org.freedesktop.DBus.Error.NotSupported`。出力の構成の持ち主は `DesiredOutputs`(`outputs.toml` と kokectl)で、外からの構成は M6 で決める(13.4)。`ApplyMonitorsConfigAllowed` は false。
   - 性質は読むだけ: `PowerSaveMode` 0、`PanelOrientationManaged` false、`NightLightSupported` false、`HasExternalMonitor`(内蔵でないモニタがあるか。答えがなければ false)、`Backlight` (0, [])。
   - Mutter のほかのメソッド(`GetResources`、`ApplyConfiguration`、backlight、gamma、CTM)は出さない。xdp-gnome 50 は呼ばない。

8. **zbus のログは debug まで**(3 の 51)。kokewm の log の上限(`key_cap`)に `zbus` を足した。trace ではメッセージの本体(窓の題、token)が出うるため。

9. **Introspect は `wm::export` の一覧を、portal の backend にだけ見せる**(P4、3 の 46。2026-10-10 に足した)。
   - `org.gnome.Shell.Introspect`(`/org/gnome/Shell/Introspect`。`KD/mutter/introspect.rs`)。名前と型は gnome-shell が入れる XML を仕様として読んだ X5 の表から(XML は写さない)。
   - `GetWindows() → a{ta{sv}}`: 窓は app の `State::portal_windows`(`KC/app/portal.rs`)で、`wm::export` の一覧(ext-foreign-toplevel-list と `kokectl debug toplevels` と同じ。キーは `ExportId`。P5 の `RecordWindow` の `window-id` もこれを使う)。各窓は `app-id`、`title`、`client-type` 0(X の窓も xwayland-satellite という Wayland のクライアントを通る)、`is-hidden`(最小化かポリシーが隠した)、`has-focus`、`width` と `height`(論理の画素の枠の大きさ)、`sandboxed-app-id`(security-context のクライアントの窓で、sandbox が名乗った app id があるときだけ。空の文字列は xdp-gnome が app id の代わりに読みうるので出さない。推論)。
   - シグナル `WindowsChanged()`: `MutterHandle::windows_changed()`。app は `publish_toplevels` で一覧が変わったとき(足す、消す、題や app id やフォーカスや状態の変化)に知らせる。大きさだけの変化は知らせない(一覧の差に大きさがない)。
   - 性質: `AnimationsEnabled` true、`ScreenSize` (ii)(論理の出力の外接の大きさ。DisplayState のモードとスケールと transform から。答えがなければ (0, 0))、`version` 3(X5 の偽物と同じ)。性質は呼び手を見ない: xdp-gnome は起動で名前を持つ前に proxy の `GetAll` をし、性質は窓について何も言わない。
   - `GetRunningApplications` と `RunningApplicationsChanged` は出さない(xdp-gnome 50 の ScreenCast と Screenshot は呼ばない。X5)。

10. **ServiceChannel は portal のダイアログの接続を渡す**(P4、3 の 13。2026-10-10 に足した)。
   - `org.gnome.Mutter.ServiceChannel`(`/org/gnome/Mutter/ServiceChannel`。`KD/mutter/service_channel.rs`)の `OpenWaylandServiceConnection(u) → h`。client type 1(portal の backend)だけを受け、ほかは `InvalidArgs`。新しい `OpenWaylandConnection(a{sv})` は出さない(xdp-gnome 50 は呼ばない。X5)。
   - app は `UnixStream::pair` の片端を `ClientCaps::ORDINARY | ClientCaps::PORTAL_DIALOG` のクライアントとして足し、もう片端を返す(`State::answer_portal` の `PortalQuery::ServiceConnection`)。足せなければ WARN と答えを落とし、呼び出しは `Failed`。**CP-M3-1b の E2-2 で改めた(2026-10-10)**: caps は `PORTAL_DIALOG` だけ(下の追記 CP-M3-1b の E2 の 1)。
   - 呼び手は検査しない(決定 11 の外): xdp-gnome 50 は起動の初め、GTK を始める前にこれを開き、名前 `org.freedesktop.impl.portal.desktop.gnome` を持つのはその後(X5 の起動の順と xdp-gnome の作り。名前を持つ時点は推論)。検査すると xdp-gnome はいつも断られて `WAYLAND_DISPLAY` に落ちる。渡すものは listen のソケットのクライアントと同じ特権に `PORTAL_DIALOG` を足した接続で、sandbox のアプリは xdg-dbus-proxy 越しにしかバスに届かず、この名前を呼べない(flatpak の既定)。
   - `PORTAL_DIALOG` の印が窓に何をするか(ダイアログを他の窓の上に保つ)は、ポリシーの積み重ねの側で後に決める(今は印だけ。ダイアログは xdg-foreign で親の上に出る)。(2026-10-10、波 4: 決定 18 で決めた。)

11. **画面と窓を見せる面は、portal の backend の unique name にだけ答える**(3 の 46。2026-10-10 に足した)。
   - `KD/caller.rs` の `require_portal_backend(conn, header)`: 呼び出しのたびにバスに `GetNameOwner("org.freedesktop.impl.portal.desktop.gnome")` を聞き、送り手の unique name がその持ち主と同じときだけ通す。持ち主がいない、送り手がない、聞けないときは断る。断りは `org.freedesktop.DBus.Error.AccessDenied`。持ち主を覚えないので、backend が去って別の unique name で戻れば新しい方に答え、前の方は断る。
   - 今は `Introspect.GetWindows` と、P5 から `ScreenCast.CreateSession`(セッションのメソッドは作った unique name だけに答える。決定 13)、P6a から `Shell.Screenshot` のすべてのメソッド(決定 15)が使う。DisplayConfig と ServiceChannel(決定 10)は使わない(3 の 46 の面の外。DisplayConfig はモニタの形だけ)。

12. **logind の delay inhibitor は同じスレッドで system bus に持つ**(R3、3 の 41、4.4。2026-10-10 に足した)。
   - `DbusConfig::with_logind(system)`: app が `DBUS_SYSTEM_BUS_ADDRESS` を渡す(既定の system bus を探さない。3 の 47。値がなければ WARN で inhibitor を取らない)。D-Bus のスレッドは session の面と並べて system bus の接続を持ち、その executor も同じスレッドで回す。どちらかが届かなくても他方は続く。
   - 順(`KD/logind.rs` の `watch_sleep`。純粋な順序は `LoginManager` のトレイトの上で L0): `PrepareForSleep` を見張り始めてから `Inhibit("sleep", "kokeWM", 理由, "delay")` を取る。`PrepareForSleep(true)` で app に `SleepEvent::Preparing(SleepDelay)` を渡し(inhibitor の fd はスレッドの手を離れる)、`PrepareForSleep(false)` で `SleepEvent::Resumed` を渡してから新しい inhibitor を取る。inhibitor を取れなければ WARN で、知らせは中身のない `SleepDelay` で続け、次の起床でまた取る。
   - app(`KC/app/sleep.rs`): `Preparing` で、電源の入っている出力を切るよう頼み(`app::power` の道。TTY は保留のフリップの vblank で CRTC を切る)、`SleepDelay` を持つ。バックエンドは電源の頼みを実行した後に「片付いた」(切りかけの head がなく、点いた head に保留のフリップがない)かを `Runtime::settle_sleep` で伝え、片付けば手放す(機械が眠る)。片付かなくても `SETTLE_LIMIT`(2 秒。logind の既定の `InhibitDelayMaxSec` 5 秒より十分短い)のタイマで手放す(WARN。前の知らせの期限は後の知らせの delay を放さない)。`Resumed` で、まだ持つ delay を手放し、眠る前に切った出力を入れるよう頼む。前から切れていた出力(DPMS)は切れたまま。`Preparing` から `Resumed` まで(長くて `INPUT_HOLD` の 10 秒。logind が起床を言わないときの上限)は、ユーザーの入力(`wake_on_input`)で出力を点けない: 眠りを頼んだキーを離すことは機械が落ちる途中に届く(ADR-019 の追記 M3 の R3 の 3)。ネストと headless は保留のフリップを持ち越さないので、いつも片付いたと伝える。
   - `[power] logind = true | false`(`KC/config/mod.rs`)。書かなければ kokeWM 自身のセッション(TTY)で取り、ネストと headless で取らない(`dbus_config`。面と同じ形)。`app::wake` の時間の見張りは、logind が何も言わないときの戻り道として残す(切った出力は電源を入れるまで触らない)。

13. **ScreenCast は API v4 のモニタと窓の記録で、portal の backend の作ったセッションだけが動かす**(P5、3 の 46、4.4。2026-10-10 に足した)。
   - `org.gnome.Mutter.ScreenCast`(`/org/gnome/Mutter/ScreenCast`。`KD/mutter/screen_cast.rs`。名前と型は X5 の表から)。性質 `Version` 4(誰にでも答える)。`CreateSession(a{sv}) → o` は `require_portal_backend`(決定 11)で、セッションの持ち主にその unique name を記録する。`remote-desktop-session-id` は `NotSupported`(RemoteDesktop はない)。
   - セッション(`/org/gnome/Mutter/ScreenCast/Session/u<n>`、`org.gnome.Mutter.ScreenCast.Session`)のメソッドは持ち主だけに答える(ほかは `AccessDenied`。Mutter も作り手に限る。推論): `RecordMonitor(s connector, a{sv})` と `RecordWindow(a{sv})`(`window-id` t は `GetWindows` の id。窓の一覧にない id は `InvalidArgs`)はストリーム(`/org/gnome/Mutter/ScreenCast/Stream/u<n>`、`org.gnome.Mutter.ScreenCast.Stream`)を作って返す。`cursor-mode` u は 0 隠す(なければこれ)、1 埋め込み、2 メタデータ(ほかは `InvalidArgs`。portal の 1、2、4 を backend が写す)。ストリームの性質 `Parameters` a{sv} は、モニタなら `position` (ii)(論理のモニタの原点)、`size` (ii)(論理の画素。今のモードをスケールで割り transform で回したもの。X5 の記録と同じ鍵)、`output-name` s、窓なら `size`(注 2026-11-27、M8 の普段使い。judgment-log 144.2: 窓の共有が見せるものの論理の大きさ。`RecordWindow` を呼んだときの値で、後のバッファの取り決めには付いていかない。`WindowEntry::share_width` と `share_height` で、kokeWM はキャプチャの見せるもの `app::capture::area` から詰める。前は `GetWindows` の幅と高さ(枠の大きさ)を写し、kokeWM がデコレーションを描く窓ではストリームより大きく言っていた。`GetWindows` の幅と高さは枠のまま。注 2026-11-27、judgment-log 144.3: `[capture] window_decoration = "frame"`(既定)では共有は枠を流すので、kokeWM がデコレーションを描く窓の `size` は枠の論理の大きさ(帯の inset を足して丸めたもの)になり、`"none"` では幾何の。ストリームの最初の提示は同じ見せるものの画素で、論理の大きさをスケールで割り戻したものではない)。知らないコネクタは `InvalidArgs`。
   - `Start()`(1 回だけ。2 回目と記録のないセッションは `Failed`): ストリームごとに `MutterBackend::start_cast(CastRequest { id: CastId, source: CastSource::{Monitor { connector }, Window { id }}, cursor: CursorMode })` を期限(決定 5)まで待ち、`CastStarted { node }` でストリームが `PipeWireStreamAdded(u)` を出してから戻る(Mutter は戻った後に出す。xdp-gnome は `RecordMonitor` の直後にシグナルを購読するので、どちらでも届く)。1 つでも始まらなければ、そのキャストにも `stop_cast` を送り(期限の後に app が始めうる。軽い見直しで足した: L2 `app::portal::tests::a_cast_that_does_not_start_in_time_is_stopped_with_its_session`)、セッションを閉じて誤りを返す。`Stop()` は呼び出しが戻った後に(自分の object を自分のメソッドの中で外さない)セッションを閉じる。
   - セッションを閉じる: 始めたキャストに `stop_cast`(app が終えたキャストには返さない)、セッションの `Closed()`、ストリームとセッションの object を外す。閉じるのは `Stop`、app の `MutterHandle::cast_closed(id)`(源の出力が消えた、ストリームが終わった、PipeWire が切れた、終了)、持ち主の unique name がバスを去ったとき(`NameOwnerChanged` の new owner が空。`service::watch_owners`。Mutter と同じく持ち主のないセッションを残さない)。純粋な表は `KD/mutter/cast_table.rs`(`CastTable`。L0)。
   - app(`KC/app/screencast.rs`。ADR-010 の追記 M3 の P5 と CP-M3-2 の直し F2): `PortalQuery::StartCast` は、コネクタの出力のキャストか、`window-id` の窓(`GetWindows` と同じ `ExportId`)のキャストを PipeWire のストリーム(koke-pipewire)で始め、ストリームのノードが置かれたとき(`StreamEvent::Ready`)に答える。ない出力とない窓は断る(答えを落とす。`Start` は `Failed`)。窓のキャストは窓のオフスクリーン(m3-plan C3)に描き、隠れた窓と最小化した窓も写す。窓のキャストの埋め込みのカーソルは隠す(オフスクリーンにカーソルのタイルがない)。`cursor-mode` のメタデータは、フレームにカーソルを描かず、PipeWire のカーソルのメタデータ(hotspot の位置、hotspot、変わったときの RGBA の絵)を書く。(2026-10-10、CP-M3-2 の直し。前は窓のキャストを断り、メタデータを埋め込みで描いた。) 注(2026-11-26、M8 の普段使い。judgment-log 140 章): `config.toml` の `[capture] policy_cursor = "embed"` では、ポリシーのカーソルが見える間の出力のメタデータのキャストは、そのカーソルをフレームに描き、メタデータには 1×1 の透明な絵を書く。`"image"` はメタデータの絵をポリシーのカーソルの絵にする(ADR-010 の追記「M8 の普段使いの画面共有のポリシーのカーソル」)。面の wire と `cursor-mode` の値は変えない(キャストのモードは始めに決まり、フレームごとの埋め込みはその中で)。
   - `RecordArea`、`RecordVirtual`、Stream の `Start` と `Stop` は出さない(xdp-gnome 50 は使わない。m3-plan 11 章)。

14. **PipeWire は app が名指し、なければ ScreenCast の面を出さない**(P5、3 の 47。2026-10-10 に足した)。
   - `KC/app/screencast.rs` の `pipewire_remote`: `PIPEWIRE_REMOTE` が絶対のパスならそれ(相対や `pipewire-0` のような名前は WARN で使わない)。なければ kokeWM 自身のセッション(TTY)だけ、PipeWire 自身の既定の場所 `$XDG_RUNTIME_DIR/pipewire-0` を明示に名指す。ネストと headless は名指しがなければ持たない(WARN)。koke-pipewire はそのソケットにだけつなぐ(ADR-007 の追記 M3 の P5 の 2)。
   - `Runtime::start_services` は、面を出し(`[portal] mutter`、決定 3)remote があるときだけ `State::serve_casts` し、`dbus_config(…, casts)` は PipeWire がなければ `Face::ScreenCast` を外す(xdp-gnome は ScreenCast の portal を出さない。キャストの始まらない面を見せない)。
   - PipeWire の接続は最初のキャストでつなぎ、その fd を `Runtime::watch_casts` がメインのループで見る(スレッドを足さない。m3-plan 3 の 18)。切れればすべてのキャストを終え、次のキャストでつなぎ直す。

15. **Shell.Screenshot は portal の backend にだけ答え、作るのは 3 つ**(P6a、4.4、3 の 46。2026-10-10、波 4 に足した)。
   - `org.gnome.Shell.Screenshot`(`/org/gnome/Shell/Screenshot`。`KD/mutter/screenshot.rs`)。名前と型は gnome-shell の XML を仕様として読んだ X5 の表から(写さない)。すべてのメソッドが最初に `require_portal_backend`(決定 11)を呼ぶ(何もしない `FlashArea` も。portal の backend のほかに答える理由がない)。
   - `Screenshot(include_cursor b, flash b, filename s) → (b, s)`、`ScreenshotWindow(include_frame b, include_cursor b, flash b, filename s) → (b, s)`、`ScreenshotArea(x i, y i, width i, height i, flash b, filename s) → (b, s)`: `MutterBackend::screenshot(ShotRequest) -> Reply<ShotResult>` で app に頼み、書いたパスを `(true, path)` で返す。`ShotKind` は `Screen`、`Area(ShotArea)`(論理の画素。幅と高さが 1 以上でなければ `InvalidArgs`)、`Window { include_frame }`(フォーカスのある窓)。`ScreenshotArea` はカーソルを入れない(GNOME と同じ引数の形)。`flash` は描かない。
   - 失敗(撮れない、書けない、app が答えを落とした)は呼び出しの `Failed` にし、`(false, "")` を返さない: xdp-gnome は `(false, "")` をアプリへ応答 0 と空の uri で渡し、アプリには成功に見える(X5 の 3)。期限は `max(10 秒, answer_deadline)`(`SHOT_DEADLINE`。出力の次のフレーム、読み戻し、PNG の書き込みを含む。GDBus の呼び手は 25 秒待つ)。期限を過ぎれば `TimedOut`。
   - `FlashArea(iiii)` は何もせず成功。`InteractiveScreenshot() → (bs)`、`PickColor() → a{sv}`、`SelectArea() → (iiii)` は合成器の UI が要るので M6 まで `NotSupported`(X5: アプリには応答 2 と空の結果)。
     注(2026-10-29、M6 の波 4a の X1): 3 つは合成器の UI の pick(`MutterBackend::pick`)に回るようになった(追記「M6 の X1」)。合成器がまだ作らない種類(`SelectArea` と `PickColor`。X2、X4)は `PickError::Unsupported` で、面は今までどおり `NotSupported` を返す。 注(2026-10-30、M6 の X2): `SelectArea` は作った(追記「M6 の X3 と X2」)。`PickColor` は X4。 注(2026-10-29、M6 の波 4b の X4): `PickColor` は作った(追記「M6 の X4」)。
   - 書き先の名前 `ShotName::parse`(3 の 46): 裸のファイル名だけ。`.png` は任意(取り去って覚える)。空(`.png` だけも)は断る(GNOME Shell の「クリップボードへ」は出さない)。`/` を含む、`.`、`..` は `InvalidArgs`(絶対のパスもほかの相対のパスも。xdp-gnome は `"Screenshot"` だけを送る)。

16. **撮るのはキャプチャのエンジンで、書くのは撮りごとのスレッド**(P6a、ADR-010。2026-10-10、波 4 に足した)。
   - `KC/app/screenshot.rs`: 撮る範囲は、`Screen` は出力の論理の外接、`Area` はその中の頼まれた範囲(外接で切る。どの出力にも掛からなければすぐ失敗)、`Window` はフォーカスのある窓の枠(`include_frame`。kokeWM の描く飾りを含む)か geometry(外へ丸める。フォーカスがなければすぐ失敗)。範囲に掛かる出力のうち最大のスケールで撮る。
   - 掛かる出力ごとに、`CaptureDest::Host`(合成器のメモリ。ADR-010 の追記 M3 の P6a)の強制のキャプチャを 1 つ、その出力の次のフレームか今の scene の encode に乗せる(`capture_plan` が `screenshot_plan` を足す)。`include_cursor` でカーソルを描き込む。読み戻しが揃えば、撮りごとのスレッド `koke-screenshot` が絵を組み(`compose`: 各画素はその中心の下の出力の、スケールと transform を通した最も近い画素。出力のない所は黒)、PNG(8 bit の RGB、`png` の速い圧縮)で書き、D-Bus のスレッドへ答える。メインは組みも書きもしない。
   - レンダラが落としたキャプチャ(フレームの失敗、未知の scene)は乗り直す(redraw を頼む)。断ったキャプチャ、途中で消えた出力は撮りの失敗。デバイスのロスト(`capture_device_lost`)では、ロストしたデバイスで描いた部分を捨てて新しいデバイスで乗り直す(読み戻しの `HostReadback` をロストの前に手放す。ADR-021)。呼び手が待つのをやめた撮り(`Answer::is_abandoned`)は次の反復で捨てる。
   - 書き先(`KC/app/screenshot/save.rs`): kokeWM の環境の `$XDG_CONFIG_HOME/user-dirs.dirs`(なければ `$HOME/.config/user-dirs.dirs`)の `XDG_PICTURES_DIR`(`"$HOME/…"` か絶対のパスの、xdg-user-dirs の 2 つの形)が今あるディレクトリならそこ、なければ HOME(gnome-shell の振る舞いを仕様として読んだ。X5 の 3)。`$XDG_RUNTIME_DIR` は使わない。`NAME.png`、あれば `NAME-1.png`、`NAME-2.png` … を `O_CREAT | O_EXCL | O_NOFOLLOW`、モード 0600 で作る(既にあるファイルも、そこにある symlink(行き先のないものも)も、書き通さず上書きしない。`NAME-10000.png` まで)。書けなかったファイルは消す。試験のビルド(`cfg(test)`)は、試験が `set_screenshot_dir` で渡したディレクトリにだけ書く(ユーザーのピクチャに書かない)。
   - 窓の撮りは、窓の矩形の下の画面: 窓の上に重なるもの(上の窓、ポップアップ、パネル)も写る。窓だけの絵は toplevel の offscreen(m3-plan C3)の後に替える。

17. **ScreenSaver は idle-inhibit と同じに数える**(P6b、4.4。2026-10-10、波 4 に足した)。
   - `org.freedesktop.ScreenSaver` を `/org/freedesktop/ScreenSaver`(Chromium)と `/ScreenSaver`(Firefox)の 2 つのパスに出す(cookie は共有。`KD/mutter/screen_saver.rs`)。`Inhibit(application_name s, reason s) → cookie u` と `UnInhibit(cookie u)` だけ。ほかのメソッド(`GetActive`、`Lock`、`SimulateUserActivity` など)は出さない(kokeWM のロックはクライアントの ext-session-lock で、D-Bus のサービスではない)。
   - 呼び手は検査しない(idle を止めるだけで、セッションの何も読まない)。cookie はそれを取った接続(unique name)だけが放せる。ほかの接続や知らない cookie の `UnInhibit` は `InvalidArgs`。cookie は 0 と使用中のものを飛ばして 1 ずつ進む。
   - 最初の cookie で `MutterBackend::inhibit_idle(true)`、最後の cookie が放れたら `inhibit_idle(false)`(変わったときだけ。待たない)。最初の cookie を取った接続を 1 回だけ見張り(`NameOwnerChanged` の arg0 の match を足してから `NameHasOwner` で今いるかを確かめる。足す前に去った接続を取りこぼさない)、接続が去ればその cookie をすべて放す(落ちたブラウザが idle を止め続けない)。見張りを作れなければ WARN で、cookie は `UnInhibit` まで残る。
   - app(`KC/app/idle.rs`): `PortalQuery::IdleInhibited(bool)` で、プログラムの inhibitor を、見えている面の idle-inhibit と同じ「抑え」(`Inhibition::surfaces`)に数える。面がないので、出力が暗くても数える。idle の通知(inhibit を受けるもの)と組み込みの DPMS の時間はそれに従う。
   - 面の切り替えは Mutter の面と同じ `[portal] mutter`(`Faces::all()`)。

18. **`PORTAL_DIALOG` の窓は、その家族ごと他の窓の上に保つ**(P4 の残り、J-421。2026-10-10、波 4 に足した)。
   - `ClientFacts::above`(`KC/app/windows.rs` の `client_facts` が、窓のクライアントの `ClientCaps` に `PORTAL_DIALOG` があれば立てる)。`Windows::map` が `Stack::keep_above` で印を付け、窓が積み重ねを離れれば(unmap、remove)印も消える。
   - `Stack::regroup`(`KC/wm/stack.rs`): 兄弟の家族を並べるとき、上に保つ窓を含む家族を含まない家族より前に置き、それぞれの中は今までどおり最も前の者の位置の順(上に保つ家族どうしも同じ)。ダイアログは親のすぐ前のままなので、xdg-foreign で親を付けた portal のダイアログは親を連れて前に来る。ポリシーの `Raise` と `Lower` の後も保たれ、`World.stack` は実際の順を見せる。
   - ポリシーの契約(proto、C# の SDK)は変えない。ポリシーは窓が portal のダイアログだと知らない(契約を変える版上げは ADR-022 の v2 で、M4)。

19. **portals.conf は gnome に切り替え、kokeWM の起動ごとに portal を起動し直させる**(P7、3 の 16、2.2 の 3。2026-10-10、波 4 に足した)。
   - `data/kokewm-portals.conf`: `default=kde`、`org.freedesktop.impl.portal.ScreenCast=gnome`、`org.freedesktop.impl.portal.Screenshot=gnome`。Access は gnome に振らない(xdp-gnome 50 は AccessDialog を GNOME Shell に回す。X5 の判定の 2)。入れるのはユーザー。e2e の `portal_samples` が中身を見る。(2026-12-10 の注: 見本は `org.freedesktop.impl.portal.Inhibit=gtk` も持つ。M8 の普段使いの追記の 4 の注、judgment-log 150 章の J-12540)
   - 子の環境と import する環境に `XDG_SESSION_TYPE=wayland`(`KC/app/launch.rs` の `SESSION_VARS` と `SESSION_KEYS`)。ないと xdp-gnome は ScreenCast、Screenshot、Access を出さない(X5 の判定の 1)。
   - 起動し直しの順(`KC/app/env_import.rs` の `Imported::restart_portals`、`Runtime::portal_message`): 環境を import した kokeWM(自分のセッション、`[session] import_environment`)は、面の `DbusEvent::Ready`(名前を取った後)で、監督するサービスを起こす前に、`systemctl --user --no-block stop xdg-desktop-portal-gnome.service xdg-desktop-portal.service` を流す。次の portal の要求が、import した環境と今の kokeWM の面で両方を活性化する。xdp-gnome だけでは、xdg-desktop-portal が戻った backend の ScreenCast の性質を読み直さず SelectSources が落ちる(X5 の 4)。kokeWM が落ちた後の起動でも同じ順になるよう、終わりではなく始まりに行う。止められなければ WARN。
   - restore token は xdg-permission-store の DB(`$XDG_DATA_HOME/flatpak/db/screencast`)にあり、モニタの EDID で照らす(決定 7)ので、起動し直しを越える。試験は Sandbox の `XDG_DATA_HOME` を使う(ユーザーの DB に書かない)。

## 検討した代替案

- **tokio で zbus を動かす**: 3 の 17 で退けた(依存が増え、`check-deps.sh` が tokio を禁止する)。
- **zbus の内部の executor のスレッドを使い、自分のスレッドは名前と知らせだけ**: スレッドが 2 つになり、「専用のスレッド 1 つ」から外れる。`internal_executor(false)` と自前の `tick` で 1 つにした。
- **std の mpsc で答えを待つ**: zbus の executor を止める(3 の 17)。
- **期限を koke-time の時計で測る**: 待ちには実時間のタイマが要り、koke-time は時刻の型と注入の時計だけを持つ。async-io の `Timer` を使い、koke-time には依存しない(ADR-007 の追記 M3 の P2)。
- **名前を取れるまで待つ(キューに入る)**: 3 の 17 のとおり退けた。持ち主が去ったときに黙って面が現れ、xdp-gnome の見え方が変わるため。
- **MonitorsChanged を、フレームが本当に変わったときだけ出す**: refresh の変化がフレームに出ないので、バックエンドが変化として渡したものは出す。余分な知らせは xdp-gnome が読み直すだけ。
- **モードをすべて並べる**: 構成を D-Bus から変えないので、今のモードだけにした。xdp-gnome はモードを読まない(X5)。
- **logind のモジュールを P2 で骨だけ置く**: R3 が中身と一緒に作る。P2 のスレッドは、system bus のもう 1 つの接続を同じ形で足せる(R3 でそうした)。
- **ServiceChannel にも呼び手の検査をする**(P4): xdp-gnome は名前を持つ前に開くので、いつも断られる(決定 10)。代わりに呼び手のプロセスの実行ファイルを照らす案は、パスが配布ごとに違い、置き換えにも弱いので採らなかった。
- **呼び手の持ち主を覚えて NameOwnerChanged で更新する**(P4): 呼び出しごとの `GetNameOwner` は 1 往復で、GetWindows はダイアログごとに 1 回なので、状態を持たない方を選んだ。
- **眠る前に出力を切らず、描くのを止めるだけにする**(R3): 保留のフリップを片付けるだけなら止めれば足りるが、起床で CRTC を読み直す道(`app::wake`)に頼ることになる。DPMS の切り入りの道(`app::power`)は試してあり、起床で必ず modeset で戻るので、m3-plan 3 の 41 の「眠る前に出力を消す」に合う。
- **sleep の delay を app が持たず、D-Bus のスレッドが期限で手放す**(R3): 出力が片付いたかはメインのループだけが知るので、app が持つ。期限は app のタイマ。
- **セッションを誰にでも動かせる**(P5): 持ち主のほかが `RecordMonitor` や `Start` を呼べれば、portal の backend の名前を持たないプロセスも、backend の作ったセッションに源を足せる。作り手の unique name に限った。
- **`Start` をすぐ戻し、ノードは後から知らせる**(P5): Mutter の形だが、app の答え(ノードが置かれた)を待つ間の失敗を `Start` の誤りにできない。`Start` が期限まで待ち、始まらなければセッションを閉じる形にした(xdp-gnome は `Start` の答えとシグナルの両方を待つ)。
- **PipeWire がなくても ScreenCast の面を出す**(P5): xdp-gnome が ScreenCast の portal を出し、アプリのダイアログの後で必ず失敗する。面を出さない方が、アプリに「共有できない」が早く見える。
- **窓のキャストを出力の切り抜きで代える**(P5): 隠れた窓、別の workspace の窓、最小化した窓が写らず、ほかの窓が重なれば写る。C3 のオフスクリーンを待って断り、CP-M3-2 の直しでそのオフスクリーンに描くようにした。
- **窓のキャストを `RecordWindow` で断る、メタデータのモードを `NotSupported` にする**(CP-M3-2 の F2-5、F2-6 の Codex の案): xdp-gnome はメタデータのモードと窓を条件なしに提示するので、OBS などはキャストを始められなくなるか、窓の共有がいつも失敗するのは変わらない。実装した。
- **Screenshot の失敗を `(false, "")` で返す**(P6a): GNOME Shell の形に近いが、xdp-gnome はそれをアプリに成功(応答 0、空の uri)として渡す(X5 の 3)。呼び出しのエラーにした。
- **Screenshot の書き込みをメインのループか D-Bus のスレッドで行う**(P6a): 4K の PNG の圧縮は数百 ms かかり、メインのフレームか、他の D-Bus の呼び出しを止める。撮りごとのスレッドにした(撮りは稀)。
- **撮る絵を出力ごとの解像度のまま並べる、または最小のスケールで撮る**(P6a): 混ざったスケールでは 1 枚の絵にならないか、細部が落ちる。最大のスケールに最も近い画素で揃えた(GNOME Shell と同じく最大のスケールに合わせる。推論)。
- **窓の撮りを C3 まで `NotSupported` にする**(P6a): xdp-gnome 50 の非 interactive の Screenshot は `Screenshot` だけを呼ぶので影響は小さいが、P6a の行は 3 つを作るとする。画面の切り抜きで作り、C3 で替える。
- **ScreenSaver を呼び手で絞る、または cookie を接続によらず放せるようにする**(P6b): idle を止めるだけで読むものがないので絞らない。放すのは取った接続だけにして、ほかのプログラムが他人の inhibitor を消せないようにした。
- **`PORTAL_DIALOG` をポリシーの契約に足し、C# のポリシーが上に置く**(P4 の残り): 契約の版上げ(proto、prost の生成物、C# の Wire と SDK、適合の表)が要り、M4 の v2(ADR-022)で扱う。積み重ねの規則として合成器の側に置いた。
- **portal の起動し直しを kokeWM の終わりで行う**(P7): 落ちた kokeWM は終わりの道を通らない。始まり(`Ready`)にした。止めるのは `--no-block`(xdg-desktop-portal の止まりを待つとメインが止まる)。

## 結果

- xdp-gnome 50 の ScreenCast のダイアログの前の `GetCurrentState` に答えられる(P5 の前提)。restore token はモニタの EDID で照らされる。
- TTY のセッションは、既定でセッションバスに `org.gnome.Mutter.DisplayConfig` を取る(DO_NOT_QUEUE。ほかが持てば取らない)。監督するサービスの起動は、バスがあれば名前を取るまで(普通は数 ms、最大 2 秒)遅れる。
- 試験は Sandbox の専用のバス(testkit の `PrivateBus`)だけを使う(kokewm-core の `app::portal` の試験。クライアントは dev-dependency の zbus)。ユーザーのバスに触らない。P4 の呼び手の検査は、名前を持つ試験の接続と持たない接続で確かめる。R3 は Sandbox の system bus に偽の logind(zbus の blocking の server)を置いて確かめる(本物の logind に触らない)。
- TTY のセッションは既定で `org.gnome.Shell.Introspect` と `org.gnome.Mutter.ServiceChannel` もセッションバスに取る(P4)。`DBUS_SYSTEM_BUS_ADDRESS` があれば logind の delay inhibitor を取る(R3。systemd のログインのセッションはふつうこの変数を置かないので、本物のセッションで使うには置く。tty-run.sh の実行は置かない)。
- 既知の限界(R3 の試験で見た。記録だけ): inhibitor の答えが届く途中で `DbusService` を落とすと、その fd がすぐには閉じないことがあった(接続の後片付けの順。プロセスの終わりでは閉じる)。仕組みと、起こし直すときにすることは追記 CP-M3-1b の E2 の 3。
- P5: TTY のセッションは既定で `org.gnome.Mutter.ScreenCast` も取り(PipeWire があるとき)、xdp-gnome の ScreenCast の portal がその面に届く。試験は専用のバスと PipeWire だけ(kokewm-core の `app::portal` と `app::screencast::pipewire_tests`、e2e の `screencast`。portal の backend の代わりは試験のクライアント)。xdp-gnome を通した ScreenCast(m3-plan P7 の契約の e2e)はまだない。
- (2026-10-10、波 4)TTY のセッションは既定で `org.gnome.Shell.Screenshot` と `org.freedesktop.ScreenSaver` もセッションバスに取る。前者は portal の backend にだけ答え、HOME かピクチャのディレクトリに新しいファイルだけを書く。後者は誰にでも答え、idle の通知と DPMS を止める(ほかに `org.freedesktop.ScreenSaver` を持つもの(KDE の ksmserver など)が動いていれば取らない)。`[session] import_environment` を使う TTY のセッションは、起動ごとにユーザーの xdg-desktop-portal と xdp-gnome を止める(次の要求で起動し直る)。
- (2026-10-10、波 4)撮りを書くスレッドは切り離していて、kokeWM の終わりで書きかけのファイルが残りうる(終わりの道は待たない)。

## 追記: CP-M3-1b の E2(2026-10-10)— ServiceChannel の caps、バスの呼び出しの期限、止め方の限り

CP-M3-1b の見直し(記録 `docs/design/cp-m3-1b-review.md`。判断は `docs/design/judgment-log.md` の 18 章の J-577–J-589)の E2-2、E2-3、E2-4 の直し。

1. **ServiceChannel の接続は `PORTAL_DIALOG` だけ**(E2-2。決定 10 の 2 つ目の点を改める): 呼び手は今までどおり確かめない(決定 10 の理由。xdp-gnome は名前を持つ前に開く)。代わりに、渡す接続から `ORDINARY` の特権(キャプチャ、toplevel の一覧、data-control、session-lock、VK、security-context の manager)を外した。xdp-gnome のダイアログは普通の GTK の窓で、窓の一覧と画面は D-Bus で得るので、特権の global は要らない。セッションバスに届く sandbox のアプリ(`--socket=session-bus` の flatpak)がこの名前を呼んでも、得るのは特権のない sandbox の外の接続だけになる(そのアプリはもともと `flatpak-spawn --host` などでホストのコマンドを走らせられる)。試験 `KC/app/portal/tests.rs` の `a_service_connection_is_a_client_with_the_portal_dialogs_caps`(赤は `target/m3/cp1b-fix/red/E2-2/`)。ADR-020 の追記 CP-M3-1b の E2 の 2。
2. **koke-dbus がバスにする呼び出しには期限がある**(E2-3): `DbusConfig::with_call_deadline`(既定 `DEFAULT_CALL_DEADLINE` の 25 秒。libdbus と GDBus の既定と同じ)。`service.rs` の `connect` が両方のバスの接続に zbus の `method_timeout` を置くので、koke-dbus のすべての呼び出し(名前の `RequestName`、呼び手の検査の `GetNameOwner`、`PrepareForSleep` の見張りの `AddMatch`、logind の `Inhibit`)が期限で `TimedOut` の誤りになり、それぞれの失敗の道に入る: 名前は WARN で出さない、呼び手の検査は断る、`Inhibit` は WARN で中身のない `SleepDelay` にし、次の起床でまた取る。
   - 25 秒にした理由: 期限が守るのは止まったサービスで、遅いサービスではない。ログインの直後の polkit の起動のように遅いが答える `Inhibit` を短い期限で切ると、次の起床まで眠りを遅らせられない。`PrepareForSleep` は `Inhibit` の前に見張り始めるので、止まった `Inhibit` の間に来た知らせは失われず、期限の後に届く。inhibitor がなければ logind は待たないので、機械はその前に眠りうる。そのときは app が `Preparing` と `Resumed` を続けて聞き、出力を切ってすぐ点ける(害はない)。
   - 試験: `KC/app/portal/tests.rs` の `a_logind_that_never_answers_inhibit_still_tells_of_the_next_sleep`(専用の system bus の、`Inhibit` に答えない偽の logind。期限 300 ms で、次の `PrepareForSleep(true)` を中身のない delay で聞く)。赤は `target/m3/cp1b-fix/red/E2-3/`(期限を置く前は 10 秒待っても届かない)。
3. **`DbusService` を落とすと、スレッドは仕事を落とし、executor をもう回さない**(E2-4。結果の「既知の限界」を確かめた形): zbus が落とした signal の流れのために積んだ後片付け(`RemoveMatch`)と、届く途中の答え(`Inhibit` の fd)は処理されず、接続(と名前、inhibitor)がすぐには放されないことがある(J-431 で 10 秒より長く見た)。kokeWM は `DbusService` をセッションの始めに 1 度起こし、終わりにだけ落とす(`KC/app/runtime.rs`)ので、その後のプロセスの終わりでカーネルがすべての fd を閉じる。今は排水しない(`DbusService` の doc に書いた)。プロセスの中で起こし直すときは、止める知らせを `ticked` の中で受け、signal の流れを async に落とし、接続を期限つきで閉じてから落とし、専用のバスの EOF の試験(D-Bus が inhibitor を持つ間の停止、`Inhibit` の答えと競る停止、同じプロセスでの起こし直し)を足す。

## 追記: M6 の X1(2026-10-29)— 合成器の UI の pick

m6-plan 4.6、3 の 56(PR-21)、5 章の X1 の行。判断は judgment-log 81.2。

1. **3 つの対話のメソッドは 1 つの pick を合成器に頼む**: `MutterBackend::pick(PickRequest { id: PickId, kind: PickKind }) -> Reply<PickResult>`(`PickKind` は `Screenshot`(InteractiveScreenshot)、`Area`(SelectArea)、`Color`(PickColor))。答えは `Picked::{Screenshot(PathBuf), Area(ShotArea), Color([f64; 3])}` か `PickError::{Busy, Cancelled, Unsupported, Failed(String)}`。`PickId` は面の数え(呼びごとに新しい)。どれも先に `require_portal_backend`(決定 11)。
2. **pick には期限がない**: ユーザーは時間を掛けてよい。代わりに、面は呼び手の unique name の `NameOwnerChanged` を見張り(ScreenSaver の決定 17 と同じ `name_gone`)、呼び手がバスを去れば待ちを落とし(`Reply` を落とす)、`MutterBackend::pick_abandoned(id)` で合成器に知らせる(合成器のループを起こすため。答えの受け手の消えだけでは calloop は起きない)。合成器はその pick に答えない(書いた絵は消す)。見張りを置けなければ WARN で答えだけを待つ。合成器が答えを落とせば `Failed`。
3. **答えの写し**: InteractiveScreenshot は `(true, uri)`(`file://` に、unreserved と `/` のほかのバイトを % で)、取り消しは `(false, "")`(xdp-gnome は応答 2 にする。X5 の 3)、ほかの誤りは呼び出しの誤り。SelectArea は `(x, y, w, h)`、PickColor は `{"color": (ddd)}` で、取り消しは呼び出しの `Failed`(答えの形に失敗の場所がない。名前は X2 と X4 が X5 の偽の Mutter の形で確かめる)。`Busy` と `Failed` は `Failed`、`Unsupported` は `NotSupported`。注(2026-10-30、M6 の X3 と X2): 取り消しと `Busy` の名は GNOME Shell のもの(GIO の写しの名)に改めた(追記「M6 の X3 と X2」の 5)。
4. **合成器の側**(`KC/app/screenshot/{op,pick,cover}.rs`): 1 つずつ(開いている間の 2 つ目は `Busy`)。状態機械と答えの表は m6-plan 4.6 と `op.rs` の module の doc。今作るのは `Screenshot` の種類だけで、Enter で全部のデスクトップを選ぶ(X3 が区域、窓、画面の選びを足す)。
5. **試験**: L0(`KD/mutter/screenshot.rs` の答えの写しと URI、`KC/app/screenshot/op/tests.rs` の表)、L2(`pick_tests.rs`)、専用のバスの統合(`bus_tests.rs`: Escape の `(false, "")`、開いている間の 2 つ目の `Failed`、呼び手が去ると合成器のループの見なしなしに pick が終わる)。`KC/app/portal/tests.rs` の「対話は `NotSupported`」の行は、まだ作らない `SelectArea` で見る。e2e `nested_xdp_gnome_contract`(全部の段)の対話の Screenshot は、kokewm の pick をユーザーが Escape で取り消す形に改めた(アプリに見える応答 2 と空の結果は同じ)。 注(2026-10-30、波 4b の監査。judgment-log 83.4 の J-4852): X3 と X2 が SelectArea を作ったので、`KC/app/portal/tests.rs` のその行は SelectArea を Escape で取り消し、GNOME Shell の取り消しの名 `koke_dbus::mutter::PICK_CANCELLED` を見る形に改めた(下の追記「M6 の X3 と X2」の 5)。

## 追記: M6 の X3 と X2(2026-10-30)— 区域、窓、画面の選び、SelectArea、GNOME Shell の誤りの名

m6-plan 4.6、3 の 56、5 章の X3 と X2 の行、65 章の J-3557、81.6 の J-4654 と J-4655 の CP-M6-4 の項。判断は judgment-log 82.2(作業者の仮の番号 J-4699–J-4719)。

1. **選び**(`KC/app/screenshot/select.rs`、`pick.rs`): 左ボタンを 3 論理 px より動かせばドラッグで区域(離すと保ち、角の取っ手で引き直す)、動かさなければクリック。InteractiveScreenshot は Enter で保った区域(なければ全部のデスクトップ)、クリックでその下の窓の枠(kokeWM が描くデコレーションを含む)か、窓がなければその下の出力を撮る。SelectArea はドラッグの離しで `(x, y, w, h)`(全体の論理の座標)を答える。クリックとドラッグの終わりは最後のボタンの離しで読み、離しは誰にも届かない。 注(2026-11-05、波 4c の FX5A。judgment-log 84.1): 窓の前の層の面(Overlay の層、全画面の窓の後ろの Top の層)の上のクリックは窓でなく画面(J-4872)。pick が入力を持つ間の右の press はいつでも取り消す(ドラッグの途中も。J-4722、J-4870)。
2. **覆いは scanout だけ**: 暗い覆い、区域の枠と取っ手、大きさの文字(7 つの区切りの線)、窓の候補の枠は、印と同じ encode の後ろの scanout の形(ADR-010 の追記「M6 の波 4a の X5」の `ScanoutShapeElement`)で、出力の場面にもキャプチャ(キャスト、image-copy、ほかの撮り)にも入らない。覆いのある出力は面を全部止める。
3. **絵**(`compose.rs`、`limits.rs`、`save.rs`): RGBA の PNG、出力のない所は α 0、掛かる出力の最大のスケールで、ほかの出力は linear に拡大。確保の前に辺 16,384、画素 64 Mi、処理中の読み戻しと絵のバイトの和 512 MiB を見て、越えれば呼びの `Failed`(文に上限)。名は `Screenshot.png`(あれば `Screenshot-N.png`)。 注(2026-11-05、波 4c の FX5A。judgment-log 84.1): 最大のスケールで上限を越える混ざったスケールの絵は、区域の下の出力のスケールのうち上限に収まる最大のもので撮る(`PictureSize::fit`。どれでも越えれば最大のスケールの誤り。R-X32-3、J-4869)。
4. **終わり**: 選ぶ前の pick は、選んだ区域が掛かる出力か最後の出力が消えたときだけ `OutputGone`(ほかは残りの出力で続く)。出力が全部暗い(kokeWM の VT を離れている、全部消灯)間に来た pick はすぐ `Failed`。閉じかけの概観の間の Escape は pick を取り消す。作り直しは `Runtime::begin_rebuild` の `capture_device_lost` で pick を終える。 注(2026-11-05、波 4c の FX5A。judgment-log 84.1): 閉じかけの概観の間の右クリックも pick を取り消し、その間の覆いの上の press はどれも概観に渡らない(H1-2。J-4871)。
5. **誤りの名**(決定の追記「M6 の X1」の 3 を改める): 取り消しと Busy は GNOME Shell の名、GIO の `G_IO_ERROR_CANCELLED`(19)と `G_IO_ERROR_BUSY`(26)に GDBus が付ける `org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code19` と `…Code26`(`KD/mutter/screenshot.rs` の `PICK_CANCELLED`、`PICK_BUSY`)。`Failed` は `org.freedesktop.DBus.Error.Failed`、`Unsupported` は `NotSupported` のまま。gnome-shell 50.5 の gresource の `screenshot.js` を X5 と同じく仕様として読んで確かめた(写していない)。InteractiveScreenshot の取り消しは `(false, "")` のまま。
6. **答えの期限**: Screenshot の面の待ちは `max(10 s, 答えの期限)` で、pick には期限がない(決定の追記「M6 の X1」の 2)。誰も描かない撮りは 10 s で `TimedOut`(波 4a の監査の J-4662 の問いへの答え)。
7. **試験**: L0(`select`、`cover`、`label`、`limits`、`compose`、`save`、koke-dbus の誤りの名)、L2(`pick_tests.rs`、`tests.rs`)、専用のバス(`bus_tests.rs`、`app/portal/tests.rs`)、L3(`app::headless::gpu_tests::a_picks_cover_is_on_the_screen_and_in_no_capture`、`app::tty::gpu_tests::scanout::a_picks_cover_composites_the_head_until_the_pick_ends`、`app::tty::gpu_tests::device_lost::a_rebuild_cancels_an_open_pick`)、e2e(全部の段: `nested_screenshot_pick`、`headless_screenshot`)。

## 追記: M6 の X4(2026-10-29)— PickColor

m6-plan 3 の 40、4.6、4.9、5 章の X4 の行。判断は judgment-log 82.3。

1. **合成器が色を選ぶ**: `picks()` が `PickKind::Color` を受ける(`SelectArea` はまだ `Unsupported`。X2)。面は X1 のまま(`color_answer` の `{"color": (ddd)}`、取り消しは `org.freedesktop.DBus.Error.Failed`)。取り消しの名は決定 3 の (a) のまま(X5 の偽の Mutter は PickColor を `NotSupported` で答える M3 の形で、gnome-shell の名は記録になく、xdp-gnome はどの誤りも応答 2)。
2. **値**: 左クリックの時のポインタの下の出力の物理画素(論理の位置 × スケールの切り捨て、出力の transform を通した framebuffer の画素)の SDR の符号 / 255(3 の 40: gamma 2.2 の encode の値をそのまま)。読み戻しは M3 の C2 の道(ADR-010。`CaptureDest::Host` の強いたキャプチャ、カーソルなし)で、出力のキャプチャと同じ tone で encode するので、HDR の出力の値はそのキャプチャの SDR の写し(clip かトーンマップ)と符号ごとに同じ。
3. **拡大鏡**: pick が `Active` の間、ポインタが動くたびにその下の出力を読み戻し(1 つずつ)、ポインタの周りの 9×9 画素を出力の overlay の solid で右下に描く(端で反対へ。大きさと色は推論で S11 が見る)。色の pick は暗い覆いを出さない。左クリックから拡大鏡は出さない(答えの読み戻しが乗るフレームは、その間にポインタがどこへ動いても、拡大鏡なしの画面だけ。judgment-log の J-4738)。
4. **終わり方**: 答えは `ScreenshotOp::pick`、読み戻しの断りと届けの誤りは新しい `ScreenshotOp::fail`(`Failed`)、落とされた読み戻しは次のフレームに乗り直す。Escape、右クリック、lock、VT、作り直し、出力の消え、呼び手の去りは X1 のまま(クリックの後の読み戻しの間も `Active`)。
5. **試験**: L0 と L2 は `KC/app/screenshot/color/`、HDR は TTY の GPU の `capture_tone::pick_color`、e2e `nested_pick_color::nested_screenshot_pick_color`(Sandbox のバス)。
6. **統合の注**(2026-10-30、波 4b の統合。judgment-log 82.9 の J-4827–J-4829): X3 と X2 と合わせて `picks()` を外し、3 つの種類をどれも受ける(1 の「`SelectArea` はまだ `Unsupported`」は X2 で閉じた)。1 の取り消しの名は、X3 と X2 の追記の 5 の GNOME Shell の名になった(koke-dbus の `PICK_CANCELLED` はどの pick にも当たる。gnome-shell の `screenshot.js` は色の取り消しも CANCELLED。X4 の「記録になく読めない」は X32 の確かめの前の読み)。3 の拡大鏡は出力の overlay の solid でなく、X3 の覆いと同じ scanout だけの形(`SceneSnapshot::scanout_shapes` の `ScanoutShape::Fill`)で描く。キャプチャ(キャスト、image-copy、ほかの撮り)にも拡大鏡自身の読み戻しにも入らない。
7. **監査の注**(2026-10-30、波 4b の監査。judgment-log 83.4 の J-4849–J-4851): 4 の終わり方の 2 つを改めた。(1) pick の終わりとロストは色の pick の読み戻しをその場で放す(`State::color_pick_ended`)。描いた読み戻しは描いた装置を持つ(受け取りの答え、届け)ので、次のループの見まで残すと、静め、作り、入れるを 1 回の呼びでする作り直しが古い装置を落とせず `OldDeviceRetained`(exit 1)になった(ADR-021: GPU の物を持つものはどれも作り直しで解ける)。(2) ほかの出力が残る出力の消えは X3 と X2 の追記の 4 のとおり pick を終えない: 拡大鏡の読み戻しはポインタで読み直し、選んだ画素の読み戻しは出力が動いた時と同じく `Failed`。クリックの後の中止は `Active` の行で `Cancelled` のままで、1 の名が GNOME Shell の名になったので、ユーザーの取り消しと同じ名で答える(J-4727 の注)。

## 追記: M7 の O4 の DBUS(2026-11-14)— 受けた fd は close-on-exec

judgment-log 108.9 の J-6846(`app::portal` の私的な system bus の試験の揺れ)の別の作業。判断は judgment-log 109.6 の J-6936–J-6947。

1. **受けた fd**: zbus 5.14 の unix ソケットは `recvmsg` を `MSG_CMSG_CLOEXEC` なしで呼ぶので、D-Bus のメッセージと一緒に来た fd は close-on-exec なしで kokeWM のプロセスに入る(L0 の試験 `bus_socket::tests::a_received_fd_is_close_on_exec_and_a_child_does_not_inherit_it` は zbus の受けでは `(false, true)`: 印なし、その間に起こした子が持つ)。koke-dbus が持つ logind の inhibitor そのものは、zvariant の `OwnedFd` の読みが `F_DUPFD_CLOEXEC` で複製したもので印がある(JOIN の推測のこの部分は外れ。L2 の試験が直す前から緑)。印のないのは複製の元で、zbus の `Message` が落ちるまでの短い間だけある。その間に同じプロセスのほかのスレッドが子を起こすと、子が inhibitor を受け継ぎ、子が生きる間 logind は `InhibitDelayMaxSec` まで眠りを待つ。製品の子(ポリシーのホスト、X の satellite、バインドのアプリ、補助のコマンド)は ADR-020 の決定 3 の `close_other_fds` で標準の外の fd を閉じて起こすので、届くのは `/proc/self/fd` の一覧と `posix_spawn` の間に受けた fd だけ(起動時に inhibitor を取る時とサービスを起こす時は重なりうる)。
2. **直し**(受ける所でなく接続の全部で): koke-dbus の接続は zbus の `Builder::address` でなく、自分でつないだ `bus_socket::CloseOnExecStream`(`Builder::socket`)の上で回る。読みの半分の `recvmsg` が `MSG_CMSG_CLOEXEC` で受けるので、どのメッセージのどの fd も着いた時から印がある(受けと印の間の窓がない。呼び手が送った余計な fd も同じ)。書きの半分、認証、`peer_credentials` は zbus の unix ソケットのまま。アドレスは今までどおり `BusAddress`(`unix:path=` の 1 つ)で、`guid` があれば接続の後に bus の GUID と比べ、違えば WARN でつながない(zbus の `Builder::address` がしていたこと)。
3. **試験の揺れの原因**: 試験は出力が静まった直後に偽の logind の端が EOF を読むかを 1 回だけ見ていた。並ぶ試験が起こす子は fork から exec までの間、試験のプロセスのすべての fd の写しを持つ(close-on-exec でも)ので、その瞬間に当たると放した inhibitor がまだ開いて見える。直す前の `kokewm-core --lib` の 5 回のうち 2 回、直した後(1 と 2 の後)でも 10 回のうち 2 回落ちた。待ちを足した計りの回で 1 回、すぐには EOF でなく、数ミリ秒の後の調べではこのプロセスにも子孫にも写しがなく、その後 EOF を読んだ。試験は放しを `TIMEOUT` まで待つ(`released_in_time`)。放す前の「まだ放していない」は今までどおり 1 回で見る。待ちの後も読めなければ、誰が持つか(このプロセスの写しと印、子孫のプロセス)を落ちの文に出す。
4. **試験**: L0 `bus_socket` の上の 1 本(赤は `target/m7/o4/red/DBUS/`)、`address` の `the_socket_path_and_the_guid_are_read`。L2 `KC/app/portal/tests.rs` の `logind_waits_for_the_outputs_on_a_private_system_bus` に、app が持つ間の inhibitor のどの写しも印つきで、その間に起こした子が持たず、子が生きたまま出力が静まれば放される、を足した。
5. **限り**: kokewm-core の試験の側の zbus のクライアント(`app::portal` の試験の `Client`、偽の logind)は zbus の受けのまま(試験だけ。製品の外)。
6. **確かめ手の直し**(2026-11-14、judgment-log 109.7 の J-6948–J-6954。試験を先に。赤は `target/m7/o4/red/DBUS-dbus/`): 自分でつなぐ `CloseOnExecStream::connect` は async-io の非ブロックの connect で、bus の受けの列が満ちている時の `EAGAIN` を進行中と取り、すぐ `ENOTCONN` で落ちていた(zbus の `Builder::address` はブロックする connect を別のスレッドで待つので、列が空くまで待った)。落ちればその bus の接続はセッションの間なく、logind の inhibitor もポータルもない。列が満ちている間は 10 ms ごとに繋ぎ直し、待ちは今までどおり `CONNECT_DEADLINE` が限る(L0 `a_connect_waits_while_the_bus_accept_queue_is_full`)。L0 の `bus_socket` の試験の最後の放しの 1 回の読みも、同じ二進の試験が子を起こすと 3 の揺れと同じに落ちた(確かめの計りで再現)ので、10 秒まで待つ。L2 の落ちの文の `holders` は、調べの間に終わった子孫で自分が落ちないようにした。

## 追記: M7 の普段使いの直し 4(2026-11-20)— graphical-session.target

ユーザーの答え Q38(judgment-log 121.10 の J-8276)が見せた不具合の直し。置き場と形はユーザーが決めた(J-8277、J-8278)。判断は judgment-log 125.1 の J-8300–J-8311。決定 19 の起動し直しの順に、前の段を 1 つ足す。

1. **不具合**: xdg-desktop-portal-gnome(51.0)の user の unit は `graphical-session.target` に `After=`、`Requisite=`、`PartOf=` で、xdg-desktop-portal(1.22.1)は `PartOf=` と `After=`。`graphical-session.target` は `RefuseManualStart=yes`、`StopWhenUnneeded=yes` で、ほかの unit の依存でしか起きない。kokeWM は環境を import して portal を止めていた(決定 19)が、target を起こさなかったので、GNOME の backend の D-Bus の活性化が `Requisite=` で落ち、普通に起動した kokeWM で ScreenCast と Screenshot の portal が使えなかった(GDM からの `scripts/kokewm-session.sh` も同じ)。
2. **直し**: `[session] import_environment` の import(自分のセッションだけ。ネストと headless は今までどおり断る)は、変数を入れた直後に `graphical-session.target` を kokeWM のプロセスの間起こす(`KC/app/env_import.rs` の `ActivationEnv::start_graphical_session`)。本物は `systemd-run --user --unit=kokewm-graphical-session-<pid>.service --description=Graphical session of kokeWM (pid <pid>) --collect --service-type=exec --expand-environment=no --property=BindsTo=graphical-session.target --property=Before=graphical-session.target --property=Wants=graphical-session-pre.target <kokewm> --hold-graphical-session <pid> <start>`(pid は kokewm 自身、start はその始まりの時、`<kokewm>` は走っている kokewm の実行ファイルの道。`KC/app/env_import/user_managers.rs` の `session_command`。`Wants=` は 2026-11-21 に足した: 7。同じ日に、unit のプロセスを `tail --pid=<pid> -f /dev/null` から kokewm の持ち手に替え、`--expand-environment=no` を足した: 8)。合成器のセッションの unit の形で、unit が target を引く。unit が止まった後、target は動いている unit のどれもそれを要らなくなると止まり(`StopWhenUnneeded=yes`。`Requisite=` の GNOME の portal も要る unit に入る。portal は kokeWM が接続を閉じると終わる)、`PartOf=` の portal も一緒に止まる(2026-11-21、judgment-log 125.3 の J-8323 で正した。前は「unit が止まれば target も止まり」)。新しい設定の鍵はない。`graphical-session.target` に `WantedBy` するユーザーの service も起きる(ユーザーが受け入れた)。
3. **順**: 起動は、変数の import → graphical session → 面の `DbusEvent::Ready` で portal の起動し直し(決定 19)。target が active になるのを別に待たない: `systemd-run` は unit の起動の job を待ち(`exec`。import のコマンドごとの 5 秒の期限の内)、target の start の job は同じ transaction に入る。それより前に portal が求められても、`Requisite=` の確かめは待っている start の job に合わさり、`After=` で待つ(J-8305)。終わり(`Imported::restore`)は、unit を `systemctl --user --no-block stop` してから変数を戻す(J-8302)。
4. **落ちたとき**: tail が kokewm のプロセスの終わりで終わるので(2026-11-21、8 で正した: tail は番号だけを見るので、落ちた後に番号が使い直されると終わらなかった。今は持ち手が番号と始まりの時で見る)、kokewm が落ちても殺されても unit が終わり、target は 2 と同じく、それを要る unit がなくなれば止まる(2026-11-21、125.3 の J-8323 で正した。前は「unit と target が終わる」)。後片付け役は tail に触れず、`scripts/kokewm-session.sh` は変えていない(J-8306)。
5. **失敗**: 起こせなければ WARN `cannot bring up graphical-session.target: …` で、import は残す(J-8303)。止められなければ WARN で、変数は戻す(J-8302)。
6. **試験**: L0 の偽物の service manager(`KC/app/env_import/tests.rs`: 順、終わりの順、止められないとき、起こせないとき、ネストと headless)と、純粋なコマンド行(`user_managers` の `the_graphical_session_is_held_by_a_unit_of_the_process`)。(2026-11-21、125.3 の J-8325)本物の `UserManagers` が組む所は `hold_graphical_session` で、記録する偽の実行で留める(自分の pid、`systemd-run` の失敗はエラー。`the_graphical_session_is_held_for_this_process_and_a_failed_start_is_the_error`)。本物の systemd に届く試験はない。portal を使う e2e(`nested_xdp_gnome` など)はネストのセッションで、この道を通らない。(2026-11-21)持ち手の試験は 8。
7. **pre target**(2026-11-21、judgment-log 125.4 の J-8336、J-8338。ユーザーの答え「起こす」): unit は `graphical-session-pre.target` も `Wants=` で引く(systemd.special(7) の、graphical session の前に起こす target。GNOME と Plasma のセッションも引く)。`After=` は付けない: pre target は自分で `Before=graphical-session.target` なので、target は pre target の service を待ち、`systemd-run`(と kokeWM の起動、5 秒の期限)は待たない。pre target も `RefuseManualStart=yes`、`StopWhenUnneeded=yes` で、依存でしか起きず、それを要る unit が動いていなくなると止まる。それに `WantedBy` した service(この机では全ユーザーに有効の `xdg-user-dirs.service`)も起きる。試験は 6 のコマンド行の期待に足した。
8. **持ち手**(2026-11-21、judgment-log 125.5 の J-8341–J-8344。Codex の見直し CX4 の CX4-1): unit のプロセスは kokewm 自身の `--hold-graphical-session <pid> <start>`(`KC/app/env_import/session_holder.rs`。名は `kokewm-hold` で、`pgrep -x kokewm` に当たらない)。前の `tail --pid` は pid の番号を約 1 秒ごとに `kill(pid, 0)` で見ていた(coreutils 9.12。pidfd は使わない)ので、kokeWM が落ちて回収された後、次の見までに番号が別の長く生きるプロセスに使われると終わらず、unit とそれが要る target が user manager の終わりまで残りえた(この机の `pid_max` では、まず起きない)。持ち手は、番号で pidfd を開いてから、その番号のプロセスの始まりの時(`/proc/<pid>/stat` の 22 番目の欄)を読む。kokeWM が渡した始まりの時と同じなら、その pidfd は kokeWM のもの(kokeWM は始まりからその読みまで番号を持ち続けた)で、pidfd が読めるようになる(プロセスが終わる)まで待つ。そこからはカーネルがプロセスを保つので、番号の使い直しに負けない。違うか、プロセスがなければ、kokeWM はもう終わったので、すぐ終わる。待ちの物を `systemd-run` が戻る前に渡す要はなく、起動の間の競りもない。終了コードは、終わりで 0、引数の誤りで 2、見られないとき 1。実行ファイルは kokeWM の `std::env::current_exe()` で、user manager がそれを走らせる(`$` を含む道も字のまま: `--expand-environment=no`。systemd 254 から)。kokeWM の起動の後にその道から実行ファイルが消えていると、unit は起きず 5 の WARN になる。kokeWM の名と始まりの時が読めないときも 5 の WARN(`ImportError::Holder`)。試験: 6 のコマンド行(期待を持ち手の行に替えた)、`session_holder` の L0(本物の子の `sleep` で: 生きる間は待ち、終わりで終わる。番号が始まりの時の違うプロセスのものならすぐ終わる。終わったものは待たない。stat の読み、引数の読み返し)、作った kokewm の `crates/kokewm/tests/hold_graphical_session.rs`(同じことを製品の二進で。名、引数の誤りは 2)。(2026-11-21、judgment-log 125.6 の J-8348。Codex の R の CX4R-1)両方に、見る相手を回収しない zombie のままにしても持ち手が終わる試験を足した: 番号だけを見る待ちは zombie が番号を持つ間終わらないので、照らしの後の待ちが pidfd であることを留める。

## 追記: M8 の普段使い(2026-11-25)— PowerManagement の Inhibit と、どの抑えを受けたかの行

judgment-log 138 章。ユーザーの a98d204c のセッションで、Firefox の wake lock が kokeWM に届かず、動画の間に DPMS が出力を切った(読むだけの見方: Firefox は ScreenSaver で 1 回失敗すると次の道に移り、portal は KDE の backend で何にも届かない)。決定 17 を広げる。判断は 138.1 の J-10313–J-10321 と 138.2 の J-10322 から。

1. **PowerManagement**: `Face::PowerManagement`(`org.freedesktop.PowerManagement`。名前を求める順の終わり)が `/org/freedesktop/PowerManagement/Inhibit` に `org.freedesktop.PowerManagement.Inhibit` を出す: `Inhibit(application s, reason s) → cookie u`、`UnInhibit(cookie u)`、`HasInhibit() → b`、シグナル `HasInhibitChanged(b)`。抑えは ScreenSaver のものと同じに idle を止める。`org.freedesktop.PowerManagement.Inhibit` の名前は取らない(J-10314)。電源管理のほかの部分は出さない。
2. **1 つの表**: 2 つの面は `KD/mutter/idle_holds.rs` の `IdleHolds` を共有する。cookie は 2 つの面で一意で、取った接続が、取った面でだけ放せる(決定 17 の「取った接続だけ」に「取った面で」を足した。J-10328)。呼び手が去れば全部を放す。`HasInhibit` と `HasInhibitChanged` は両方の面の抑えを見る。合成器は抑えの数を聞く(`MutterBackend::idle_holds(usize)`。前の `inhibit_idle(bool)`)。
3. **行**: 起動に INFO 1 行(出した面と名前)。後で名前を失えば WARN と `DbusEvent::NameLost`(DO_NOT_QUEUE で ALLOW_REPLACEMENT なしなので、実際には接続が閉じたとき)。抑えの行は `face`(面の bus の名前)を持ち、target は `koke_dbus::mutter::idle_holds`。
4. **portal の Inhibit**: 見本 `data/kokewm-portals.conf` の `[preferred]` は変えない。注に、KDE の backend の Inhibit は kokeWM のセッションでは何にも届かないことと、`Inhibit=gtk`(gtk の backend は ScreenSaver を呼ぶ)か `Inhibit=none`(プログラムは Wayland の idle-inhibit に落ちる)の 2 行を、注のまま書いた(2026-11-27 に改めた: `none` は Inhibit の portal を出さないだけで、その後はプログラム次第。portal だけに頼るプログラムは抑えを失う。judgment-log 145.3 の J-11201)。既定はユーザーの Firefox のログの後に決める(J-10319)。(2026-12-10 の注: Firefox のログを待たずに、ユーザーが gtk を選んだ(「はい」。judgment-log 150 章の J-12540、J-12557)。見本の `[preferred]` に `org.freedesktop.impl.portal.Inhibit=gtk` を足し、wlr の見本にも同じ行を足した。`none` は注の行のまま。gtk の backend が ScreenSaver を呼ぶのは推論のままで、ユーザーが 1 度確かめる。xdg-desktop-portal-gtk が要る。前に入れたユーザーのファイルは上書きされないので、その行はユーザーが足す)
5. **試験**: L0 `KD/mutter/idle_holds.rs`(2 つの面の 1 つの数、面と呼び手での放し、去り、見張り、行)、`KD/publish.rs`(起動の行)、`KD/config.rs`。L2 `KC/app/portal/tests.rs` の私的なバスの `power_management_holds_the_idleness_back_with_screen_saver_on_a_private_bus` と `the_faces_tell_of_their_names_lost_when_the_bus_goes`、名前を持つ別のプロセスの試験の名前の並び。

## 追記: M8 の Codex の見直し R の W4(2026-11-27)— idle の hold の上限、見張れない Inhibit の断り、バスが閉じたときの放し、行の欄

M8 の Codex の見直し R(記録 `docs/design/m8-merge-review.md`)の C7-1(major)、C7-2、C7-3、C7-7 の直し(judgment-log 145.3 の J-11195–J-11202)。C7-2 はユーザーの答え(R の問い 2、145.1 の J-11129。138.3 の J-10340 の (b))。上の追記の 2 と 3 を広げる。決定とステータスは変えない。

1. **上限**(C7-1): 1 つの接続が持つ cookie は 64(`PER_CALLER`)、全部で 4096(`IN_ALL`)、見張る接続も 4096 まで(見張り 1 つはバスの match rule 1 つとこちらの task 1 つで、cookie を全部放した接続も去るまで見張るので、cookie の数では縛られない)。表の lock の中で cookie を出す前に見て(`Table::room_for`)、越えた `Inhibit` は `org.freedesktop.DBus.Error.LimitsExceeded` で断り、表、合成器と面への知らせ、見張りを変えない(DEBUG `an idle hold is refused` だけ)。合成器の `Tracked` も 4096 まで。
2. **見張りを先に**(C7-2): 接続の最初の cookie を出す前に、その呼び出しの中で見張りを置く(`caller::NameWatch::place`: `NameOwnerChanged` の arg0 の `AddMatch` の後に `NameHasOwner`)。置けなければ `org.freedesktop.DBus.Error.Failed`(WARN `cannot watch a program that would hold the idleness back: its Inhibit is refused`)で、置く間に同じ接続が取った cookie も放す。呼び手がもう去っていても `Failed`。断る呼び出しは合成器に何も知らせない。置く間に同じ接続の別の呼び出しが取った cookie の呼び手は成功の答えを持つが、その cookie はもう放されている(`UnInhibit` は `InvalidArgs`。受け入れ)。
3. **バスが閉じたら全部を放す**(C7-2): 見張りの信号の流れが終わる(`Departure::Closed`。セッションバスへの接続が閉じた)と、表の cookie を全部放して 0 を知らせる(INFO `the connection to the session bus closed: every idle hold is released`、`released` と `holds=0`)。もう誰も `UnInhibit` できないため。2 の後、表のどの cookie も見張った接続のものなので、`NameLost` の求めによらない。前の「kokeWM を起こし直すまで残る」(J-10340 の (a))はなくなった。
4. **行**(C7-3、C7-1): INFO の行は `face`、`cookie`、`sender`、`holds`(取りと放し)と `sender`、`faces`、`released`、`holds`(去り)だけ。呼び手が名乗った application と reason(gtk の portal の道では sandbox のアプリの app id)は DEBUG の別の行 `a program names its hold of the idleness` だけに、それぞれ 128 バイト(文字の境で切る)まで書く。去りの行の `still` は除いた(`holds` がその数)。上の追記の 3 の行の欄はこれに改まる。
5. **portal の `none`**(C7-7): 見本の注と daily-use は、`none` は Inhibit の portal を出さないだけ(入っている `portals.conf(5)` で確かめた)で、portal だけに頼るプログラムは抑えを失う、と書く。`[preferred]` の値は変えない(2026-12-10 の注: 値は変わった。上の追記の 4 の注)。
6. **試験**: L0 `KD/mutter/idle_holds.rs`(上限を越えた呼び出しは断られて何も変えない、見張る接続の上限、長い application と reason の切り、バスが閉じたら全部を放す、見張れない接続は何も持たない、INFO の行に application、reason、`still` がない)、L2 `KC/app/portal/tests.rs` の私的なバスの `a_caller_past_64_idle_holds_is_refused_with_limits_exceeded`、`the_idle_holds_are_released_when_the_session_bus_closes`(daemon を SIGKILL)、`an_inhibit_whose_caller_cannot_be_watched_is_refused`(testkit の `PrivateBus::start_refusing` が `NameHasOwner` を断る)。

## 追記: M8 の普段使い(2026-12-08)— 窓のスクリーンショットは kokectl から

judgment-log 149 章(ユーザーの頼み 149.1 の J-12337 と答え J-12339–J-12341、案の扱いと kokectl の命令 149.10 の J-12421、J-12422)。macOS のように窓をデコレーションと影ごと撮る頼みは、D-Bus の面でなく kokectl の命令 `kokectl screenshot window` と IPC の 2 つの求めで受ける(ADR-020 の追記「M8 の普段使いの窓のスクリーンショット」その 1–4、ADR-010 の同じ名の追記その 1–4)。この ADR の決定(D-Bus の面)とステータスは変えない。

1. **面は変えない**: `org.gnome.Shell.Screenshot` の `ScreenshotWindow`(`include_frame`)と pick の窓のクリックは今のまま、画面に描いたままの絵を出力から枠で切る(重なった別の窓や影も映る。決定 16、上の追記「M6 の X3 と X2」の 1)。窓の撮りはそれと別の道で、窓とその popup、kokeWM の題の帯と縁と影だけを窓の層に描き、透明な地に α ごと読み戻す。
2. **撮りの規則**(149.5、149.8): 形の影はテーマのとおり描き(`--no-shadow` で描かない)、文字の影はいつも描く。ガラスは色合いだけ、デコレーションのシェーダの塗りは描かない(J-12363。共有と同じ理由: 後ろの画素を写さない)。最大化の窓はテーマに従う(J-12341)。CSD と全画面の窓、色の適応の要る窓は着せない(J-12399。その窓の面だけ)。`--focused` は `debug toplevels --focused` の窓、`--id` は今の起動の識別子で、最小化や隠れた窓も休む所で着せて撮る(J-12398)。
3. **ロック**: ロックの間は断る(J-12400)。grim -T(image-copy の toplevel のセッション)はロックの間も撮れるので、それより厳しい。ロックの前に読み戻した絵は(書くのがロックの後でも)、kokectl が取るか 30 秒の期限まで、ロックの間もユーザーの uid から読める。
4. **案**(J-12421): grim -T の道(ext-image-copy の toplevel のセッション)を撮りのときだけ切り替える案 B は入れない(セッションは共有の道で、1 回の撮りかどうかを知らない。調べの F1)。私的なプロトコルと自作の道具(koke-capture)の案 C は、kokectl の道で足りなくなったときの落ち着き先。portal の窓のクリック(`InteractiveScreenshot`)を窓の撮りの道で描く案 D は後で、撮りの見た目の核(`app::ui::paint::shots`、`app::runtime::shots`)をそのまま使える(`KC/app/screenshot.rs` の module の doc の「窓の撮りはその矩形の下のデスクトップ」の注)。
5. **見えること**: 撮りはキャプチャの印に数える(J-12401)。どの撮りも INFO `a window screenshot is asked`(切符と窓の識別子(`window`)。題と app_id は書かない。注(2026-12-08、judgment-log 149.11): S4 までは内の番号を書いていた)。同じ uid のプロセスはどれも求められる(ADR-020 の追記その 3)。

## 参照

- m3-plan.md 3 の 14、17、18、19、46、47、51、4.1、4.4、5 章の P2–P7、R3。設計書 §6.4。X5 の記録 `docs/research/evidence/m3-x5/README.md`。
- ADR-001(追記 M3-0 の 3: Mutter の定義の出どころ)、ADR-007(adapter の区分。追記 M3-0、追記 M3 の P2)、ADR-020(`[portal]`、ログの上限。追記 M3 の P2)。
- コード: `KD/`(`address.rs`、`caller.rs`、`config.rs`、`deadline.rs`、`logind.rs`、`publish.rs`、`reply.rs`、`service.rs`、`mutter/`(`cast_table.rs`、`display_config.rs`、`introspect.rs`、`screen_cast.rs`、`screen_saver.rs`、`screenshot.rs`、`service_channel.rs`))、`crates/koke-pipewire/`、`KC/app/screencast.rs` と `screencast/`、`KC/app/screenshot.rs`(`compose.rs`、`save.rs`、`color.rs` と `color/`)、`KC/app/idle.rs`、`KC/app/env_import.rs`(`restart_portals`、`start_graphical_session`、`restore`)と `env_import/user_managers.rs`(`session_command`、`hold_graphical_session`)と `env_import/session_holder.rs`(`Process`、`main`)、`KC/wm/stack.rs`(`keep_above`)、`KC/app/portal.rs`、`KC/app/sleep.rs`、`KC/app/runtime.rs`(`start_services`、`publish_portal`、`portal_message`、`settle_sleep`)、`KC/app/tty/power.rs`(`flips_settled`)、`KC/config/mod.rs`(`PortalConfig`、`PowerConfig::logind`)、`crates/kokewm/src/main.rs`(`key_cap`、`--hold-graphical-session`)。
- ADR-020 の追記 M3 の R4(`ClientCaps` の `SECURITY_CONTEXT`、`PORTAL_DIALOG`、sandbox のクライアント)。
- 追記 M8 の普段使いの窓のスクリーンショット: judgment-log 149 章(149.10、見直しの直しの注は 149.11)、ADR-020 と ADR-010 の追記「M8 の普段使いの窓のスクリーンショット」。コード: `crates/kokectl/src/shot.rs`、`crates/kokectl/src/cli.rs`(`screenshot window`)、`KC/app/screenshot/window.rs`、`KC/app/runtime/shots.rs`、`KC/app/ui/paint/shots.rs`。
