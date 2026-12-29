# X5 スパイク: xdp-gnome 50 と Mutter 互換の D-Bus(M3-0 の Z8、2026-10-09)

m3-plan 3 の 14、17、45、46、4.4 の Mutter 互換の節、2.4 の X5 の止める点、決めること 10 のための記録。xdg-desktop-portal と xdg-desktop-portal-gnome(xdp-gnome)を専用のバスの上で、自分で書いた偽の Mutter(python)と、Sandbox の中で起こした本物の mutter に当てた。

- 版(`pacman -Q`。何も入れず、何も上げていない): xdg-desktop-portal 1.22.1、xdg-desktop-portal-gnome 50.0、mutter 50.5、gnome-shell 1:50.5、pipewire 1:1.6.9、dbus 1.16.2、sway 1:1.12、python-dbus 1.5.0、python-gobject 3.56.3。
- 注(2026-10-21、CP-M5b-2 の統合。judgment-log 47.5 の J-2751): 2026-10-19 のシステムの更新で xdg-desktop-portal-gnome が 50.0 から 51.0 になり、`--tier full` の `fixture_xdp_gnome_contract` が落ちた。違いは `contract/contract-portal.txt` の 1 行だけ: xdg-desktop-portal が xdp-gnome の `org.freedesktop.impl.portal.Screenshot` の性質を `GetAll` で読むと、51.0 は `"AvailableTargets": 0` を足して返す(portal と xdp-gnome の間。kokeWM は持たない)。xdp-gnome が kokeWM の Mutter の面に頼むもの(`contract-calls.txt`)とアプリの見るもの(`contract-app.txt`)は変わらないので、記録のその行を 51.0 の形に改めた。前の記録は git の履歴にある。ほかの行と、この README の本文の「xdp-gnome 50」の記述は 50.0 の時のまま。
- 追記(2026-12-27、[ADR-051](../../../adr/0051-switchable-shares-and-virtual-monitors.md)): xdg-desktop-portal 1.22.2、xdg-desktop-portal-gnome 51.0、mutter 51.2 で 2 つを記録した(下の「仮想モニターと、ウィンドウでない項目」)。
- ここにあるもの: `x5.py`(場面の駆動)、`fake_mutter.py`(偽の Mutter)、`monitor.py`(バスの記録)、`collect.py`(ログを写して user のデータを外す)、`contract/`(契約の正解)、`logs/`(各場面の記録と、絞って消毒したログと、ダイアログの写真)。どれも自分で書いたもの。mutter と gnome-shell のファイルは写していない(下の「ライセンス」)。
- 走らせ方: e2e の `crates/kokewm/tests/e2e/xdp_gnome.rs`。契約の `fixture_xdp_gnome_contract` は全部の段(`scripts/check-gpu.sh --tier full`)にある。X5 の記録の 6 つ(`fixture_x5_fake_mutter_variants`、`fixture_x5_restart`、`fixture_x5_real_mutter`、`fixture_x5_standard_services`、`fixture_xdp_gnome_virtual`、`fixture_x5_real_mutter_virtual`)は ignored で段に入れていない(関門ではない)。1 つずつ `--run-ignored only` で回す。`X5_EXPLORE=1` で、ダイアログでキーを 1 つ打つごとに写真を撮る(手順を探したときの道具)。

## 手順と隔離

- 各試験は e2e の headless sway(`HeadlessSway`、gles2。GPU の枠と e2e の lock を取る)の Sandbox(`target/e2e-rt/<pid>-<n>`)で回る。セッションバスは sway の枠のもので、今回足した `HeadlessSway::start_with_services` で、Sandbox の中のディレクトリに書いたサービスのファイル(名前と Exec だけ)だけを起動する。system bus は `testkit::daemons::PrivateBus`(System)、PipeWire は `PrivatePipeWire`(最小の設定)。HOME、XDG の全ディレクトリ、`XDG_RUNTIME_DIR` は Sandbox の中。
- portal の構成は Sandbox の `XDG_CONFIG_HOME/xdg-desktop-portal/kokewm-portals.conf`(`default=none`、ScreenCast、Screenshot、Access を gnome)。活性化の環境は場面が `UpdateActivationEnvironment` で渡す: `WAYLAND_DISPLAY`(sway か mutter の Sandbox の中のソケット)、`XDG_CURRENT_DESKTOP=kokeWM`、`XDG_SESSION_TYPE=wayland`、`PIPEWIRE_REMOTE`、`PIPEWIRE_CONFIG_DIR`(と `G_MESSAGES_DEBUG=all`)。kokeWM の環境の import(P7)が出すものに当たる。
- 場面(`x5.py`)はバスを明示のアドレスでだけ開き、始めに自分の環境を、終わりにバスにつながったすべてのプロセス(portal、xdp-gnome、permission store、偽の Mutter、mutter、活性化された GNOME のもの)の `/proc/<pid>/environ` と開いた装置を見る(`logs/*/env-check.json`。どれも Sandbox の外を指さず、装置は `/dev/dri/renderD128` だけ。mutter は「no mode setting」で render node だけを開いた)。
- 終わりは、場面が自分の子(偽の Mutter、記録)を止め、枠が活性化されたもの(Sandbox の `XDG_RUNTIME_DIR` を持つプロセス)を止める。restart の場面だけは portal の frontend を pidfd で止めた(バスから pid を引き、環境が Sandbox のものと確かめてから)。
- GPU の規則: 各実行の前に `target/locks/no-gpu` がなく、ユーザーの kokewm がないことを見て、`scripts/desktop-fingerprint.sh` をユーザーの環境で前後に取った(`target/m3-0/wave2/x5-logs/fp-*`)。30 回あまりのうち 1 回だけ、後の指紋で `listen @/tmp/.X11-unix/X0` が欠けた。同じ Xwayland(pid は変わらず)が両方のソケットで listen し続けており、次の前の指紋と、その回の前の指紋との比べは「unchanged」だった。試験が多くの unix ソケットを作って消す間に `/proc/net/unix` を読むと行を取りこぼしうる(seq_file の読みは原子的でない。推論)ための一時の欠けとみた。

## 判定(m3-plan へ)

- **専用のバスで ScreenCast のセッションは始まる**。偽の Mutter に対して、ダイアログ(sway の上。キーで共有)から `Start` が streams と restore token を返し、`OpenPipeWireRemote` が fd を返す。restore token の 2 回目はダイアログなし。本物の mutter 50.5(headless)に対しても同じ(ダイアログは mutter の RemoteDesktop のキーボードで答えた)。
- **公開されていない面は要らない**。xdp-gnome 50 の ScreenCast と Screenshot に要るのは、計画の面(`org.gnome.Mutter.ScreenCast` と Session と Stream、`org.gnome.Mutter.DisplayConfig`、`org.gnome.Mutter.ServiceChannel`、`org.gnome.Shell.Introspect`、`org.gnome.Shell.Screenshot`)だけ。RemoteDesktop、InputCapture、`org.gnome.Shell`、`org.gnome.ScreenSaver` はなくてよい(なければ xdp-gnome は RemoteDesktop、InputCapture、Clipboard の portal を出さない)。2.4 の X5 の止める点には当たらない。
- ただし 3 つの条件がある(どれも kokeWM の側で満たせる。P7 と P6a に入れる):
  1. 活性化の環境に `XDG_SESSION_TYPE=wayland` が要る。ないと xdp-gnome は「Unsupported or missing session type ''」で表示を持たず、ScreenCast も Screenshot も Access も出さない(portal の ScreenCast の `version` が 0。`logs/no-session-type/`)。今の `SESSION_VARS`(`app::launch`)にはない。
  2. **Access の portal を gnome に振らない**。xdp-gnome 50 の `AccessDialog` は自分でダイアログを出さず、`org.gnome.Shell` の `/org/freedesktop/portal/desktop` の `org.freedesktop.impl.portal.Access.AccessDialog` へ回す(gnome-shell が描く)。許可のない非 interactive の Screenshot は xdg-desktop-portal が Access に聞くので、gnome に振ると、`org.gnome.Shell` がなければ ServiceUnknown、あってもこの面がなければ UnknownMethod で、アプリには応答 2(失敗)。計画の `kokewm-portals.conf` の `default=kde` なら Access は kde(kde と gtk の portal は Access を持つ)。
  3. **kokeWM の再起動では xdg-desktop-portal も起動し直す**(下の 4)。
- Screenshot の書き先の規則(3 の 46)は**逆にする**: xdp-gnome は相対の名前(`"Screenshot"`)を送る(下の 3)。

## 1. xdp-gnome 50 が Mutter と Shell に使うもの

正解は `contract/contract-calls.txt`(偽の Mutter。計画の面だけ)と `logs/mutter/mutter-calls.txt`(本物の mutter)。記録は 2 部で、前半は xdp-gnome がバスに聞く名前(持ち主、match rule、活性化。GDBus は proxy を並べて作るので順は回ごとに変わり、並べ替えて 1 回ずつ)、後半は xdp-gnome と Mutter の間の呼び出しとその答えと Mutter のシグナルを順に、場面ごとに。

- 名前(xdp-gnome が持ち主を聞き、NameOwnerChanged を見張る): `org.gnome.Mutter.ServiceChannel`、`org.gnome.Mutter.ScreenCast`、`org.gnome.Mutter.DisplayConfig`、`org.gnome.Mutter.RemoteDesktop`、`org.gnome.Mutter.InputCapture`、`org.gnome.Shell`、`org.gnome.Shell.Introspect`、`org.gnome.Shell.Screenshot`。DisplayConfig と Introspect は `StartServiceByName` も試す(ServiceUnknown で続く)。Introspect は `org.gnome.Shell` の名前の proxy でも見る(gnome-shell では同じプロセス)。Introspect の名前が消えると、xdp-gnome の設定の portal が `enable-animations` を false にした(`AnimationsEnabled` を写しているとみる。推論)。
- 起動の順(xdp-gnome の中、GTK を始める前): `ServiceChannel.OpenWaylandServiceConnection(u 1)` → `h` を 1 回だけ。新しい `OpenWaylandConnection(a{sv})` は使わない。その後は各 proxy の `GetAll`: Shell.Screenshot(性質なし)、ScreenCast(`Version` i。mutter 50.5 は 4)、Introspect(`AnimationsEnabled` b、`ScreenSize` (ii)、`version` u)、DisplayConfig(`PowerSaveMode` など 6 つ)、本物の mutter では RemoteDesktop(`SupportedDeviceTypes` u、`Version` i)と InputCapture(`SupportedCapabilities` u)。
- ScreenCast の要求ごと(ダイアログを開くとき): `DisplayConfig.GetCurrentState()`、`Introspect.GetWindows()`(窓の一覧。本物の mutter だけでは Introspect がないので呼ばない)。共有を押すと `ScreenCast.CreateSession({})` → `o`、Session の `GetAll`(mutter 50.5 は性質なし)、`Session.RecordMonitor(connector, {"cursor-mode": u})` → `o`(portal の `cursor_mode` 2 = 埋め込みが Mutter の 1)、Stream の `GetAll`(`Parameters` a{sv}: `position` (ii)、`size` (ii)、`output-name` s)、`Session.Start()`、Mutter が Stream の `PipeWireStreamAdded(u node)` を出す。portal の Session が閉じると `Session.Stop()`、Mutter が Session の `Closed()` を出す。restore token の 2 回目は `GetCurrentState` と `GetWindows` なしで `CreateSession` から。
- restore data(portal と xdp-gnome の間。`contract/contract-portal.txt`): `("GNOME", 1, (作った時刻, 使った時刻, [(0, 1, "<vendor>:<product>:<serial>")]))`。モニタは DisplayConfig の `(connector, vendor, product, serial)` の後ろ 3 つで照らす(connector ではない)。kokeWM の DisplayConfig は EDID の安定した 3 つを返す(設計書 §6.4 のとおり)。
- Screenshot: 非 interactive は `Shell.Screenshot.Screenshot(include_cursor=false, flash=true, filename="Screenshot")` → `(b success, s filename_used)`。interactive は `Shell.Screenshot.InteractiveScreenshot()` → `(b, s uri)`(`org.gnome.Shell` の `ShellVersion` の有無で変わらない。50 は自分の screenshot のダイアログを使わなかった)。`ScreenshotArea`、`ScreenshotWindow`、`PickColor`、`SelectArea`、`FlashArea` は呼ばれなかった。
- RemoteDesktop、InputCapture、Clipboard は名前があれば性質を読み、portal を出す。なければ出さない。M3 では出さない(計画どおり)。

### 本物の mutter 50.5 の面(introspection。kokeWM が作るもの)

headless の mutter を Sandbox の中で起こし(`mutter --headless --wayland --no-x11 --wayland-display x5-mutter --virtual-monitor 1280x720`、`GSETTINGS_BACKEND=memory`)、`Introspect` を木ごとに読んだ。XML は `target/` の下(`private/`)にだけ置いた。下は自分で起こした名前と型の表(引数の名前と doc は入れていない)で、kokeWM が作る面の唯一の表。`x5.py` が XML から名前と型を読んだ一覧(全部のインターフェース)は、XML と同じく `target/` の下(`private/mutter-interfaces.json`)にだけ置く(2026-10-10、CP-M3-0 の見直しの C6-01。前は `logs/mutter/mutter-faces.json` の `interfaces` に入れていた。その版は 8bab43e の履歴に残し、履歴は書き換えない。2026-10-10 のユーザーの決定。ADR-001 の追記「CP-M3-0 でのユーザーの決定」)。mutter が取った名前: `org.gnome.Mutter.{ColorManager, DisplayConfig, IdleMonitor, InputCapture, InputMapping, RemoteDesktop, ScreenCast, ServiceChannel}`、`org.freedesktop.a11y.Manager`。

| インターフェース(パス) | メソッド(入 → 出) | シグナル | 性質 |
|---|---|---|---|
| `org.gnome.Mutter.ScreenCast`(`/org/gnome/Mutter/ScreenCast`) | `CreateSession(a{sv}) → o` | — | `Version` i 読み(4) |
| `org.gnome.Mutter.ScreenCast.Session`(`…/ScreenCast/Session/u<n>`) | `Start()`、`Stop()`、`RecordMonitor(sa{sv}) → o`、`RecordWindow(a{sv}) → o`、`RecordArea(iiiia{sv}) → o`、`RecordVirtual(a{sv}) → o` | `Closed()` | なし |
| `org.gnome.Mutter.ScreenCast.Stream`(`…/ScreenCast/Stream/u<n>`) | `Start()`、`Stop()`(xdp-gnome は使わない) | `PipeWireStreamAdded(u)` | `Parameters` a{sv} 読み |
| `org.gnome.Mutter.ServiceChannel`(`/org/gnome/Mutter/ServiceChannel`) | `OpenWaylandServiceConnection(u) → h`、`OpenWaylandConnection(a{sv}) → h` | — | — |
| `org.gnome.Mutter.DisplayConfig`(`/org/gnome/Mutter/DisplayConfig`) | `GetCurrentState() → (u a((ssss)a(siiddada{sv})a{sv}) a(iiduba(ssss)a{sv}) a{sv})`、`ApplyMonitorsConfig(u u a(iiduba(ssa{sv})) a{sv})`、ほかに `GetResources`、`ApplyConfiguration`、`ChangeBacklight`、`SetBacklight`、`GetCrtcGamma`、`SetCrtcGamma`、`SetOutputCTM`(xdp-gnome は使わない) | `MonitorsChanged()` | `Backlight` (uaa{sv})、`PowerSaveMode` i 読み書き、`PanelOrientationManaged` b、`ApplyMonitorsConfigAllowed` b、`NightLightSupported` b、`HasExternalMonitor` b |
| `org.gnome.Mutter.RemoteDesktop`、`org.gnome.Mutter.InputCapture` | `CreateSession() → o`、`CreateSession(u) → o` | — | `SupportedDeviceTypes` u、`Version` i / `SupportedCapabilities` u(M3 は作らない) |

- 直接の ScreenCast(`logs/mutter/mutter-faces.json` の `direct_screencast`): `RecordMonitor` の直後から Stream の `Parameters` は `position`、`size`、`output-name` を持ち、`Start` の後に `PipeWireStreamAdded` が Stream のパスから来て(専用の PipeWire に node ができる)、`Stop` で Session の `Closed`。`RecordVirtual` の Stream の `Parameters` は空。`GetCurrentState` の monitor の性質は `is-builtin`、`display-name`、`is-for-lease`、`color-mode`、`supported-color-modes`、`rgb-range`。仮想のモニタは `("Meta-0", "MetaVendor", "MetaVirtualMonitor", "0x00")`。
- Introspect と Screenshot は gnome-shell の面で、mutter にはない。gnome-shell が入れる `/usr/share/dbus-1/interfaces/org.gnome.Shell.{Introspect,Screenshot}.xml` を仕様として読んだ(ADR-001 の追記 M3-0 の 3): Introspect は `GetRunningApplications() → a{sa{sv}}`、`GetWindows() → a{ta{sv}}`、`RunningApplicationsChanged()`、`WindowsChanged()`、`AnimationsEnabled` b、`ScreenSize` (ii)、`version` u。Screenshot は `InteractiveScreenshot() → (bs)`、`Screenshot(bbs) → (bs)`、`ScreenshotWindow(bbbs) → (bs)`、`ScreenshotArea(iiiibs) → (bs)`、`PickColor() → a{sv}`、`FlashArea(iiii)`、`SelectArea() → (iiii)`。

### 偽の Mutter と本物の mutter の比べ

ScreenCast の順(`CreateSession` から `Closed` まで)、引数(`{}`、`cursor-mode` 1)、性質の形は同じ。違いは、本物の mutter には RemoteDesktop と InputCapture があり(xdp-gnome はそれを読む)、Introspect がない(`GetWindows` を呼ばない)こと、`Backlight` の serial、`GetCurrentState` の serial と性質の数だけ。偽の Mutter は計画の面(4.4)だけを持つ。

## 2. ServiceChannel なし

`logs/variants/`: xdp-gnome は「Failed to open service channel Wayland connection, portals dialogs may missbehave」と WARN を出して続き、ダイアログは `WAYLAND_DISPLAY` の接続で開き、ScreenCast は通る。ServiceChannel を開くのは起動の 1 回だけで、名前が後から来ても開き直さない。ServiceChannel があると、ダイアログは渡された fd の接続で開く(合成器はその fd を作ったプロセスの資格を見る。偽の Mutter は自分で socketpair を作り、sway へ中継した。kokeWM は自分の socketpair の片端に `PORTAL_DIALOG` を付けて渡す)。ほかに「Missing X11 interop protocol support, portal dialogs may missbehave」が毎回出る(mutter の X11 interop のプロトコル。X の親の窓のためで、kokeWM は M3 で作らない)。

## 3. Screenshot(interactive と書き先)

- **interactive で合成器が NotSupported を返すと、アプリには応答 2(other)で結果は空**(`uri` なし)。xdp-gnome は「InteractiveScreenshot failed: …」と WARN を出す。xdp-gnome は自分のダイアログに落ちない。合成器が `(false, "")` を返したとき(取り消し)も応答 2(「InteractiveScreenshot didn't return a file」)。interactive は permission store を見ない(`permission_store_checked` が true で来る)。
- 非 interactive: xdg-desktop-portal が permission store の `screenshot` の表の `screenshot` を見て、アプリ(ホストのアプリは app id `""`)に `yes` がなければ Access の portal にダイアログを頼む(上の判定の 2)。許可があれば xdp-gnome は `Shell.Screenshot.Screenshot(false, true, "Screenshot")` を呼び、合成器の返した `filename_used` を `file://` の uri にしてアプリへ返す。合成器が `(false, "")` を返すと、アプリには**応答 0 で `uri` が空**になる(初めの偽の Mutter で見た。アプリには成功に見える)。
- **書き先**: xdp-gnome 50 が渡すのは相対の名前 `"Screenshot"` だけ。gnome-shell 50.5 のスクリーンショットの面(gresource の `/org/gnome/shell/ui/screenshot.js` を仕様として読んだ。写していない)は、相対の名前を XDG のピクチャのディレクトリ(なければ HOME)に `名前.png`、あれば `名前-1.png`、`名前-2.png`… と、既にあるものを上書きしない作り方で書き、絶対のパスは上書きで書き、空の名前はメモリに取る。また送り手を許可の一覧で絞る。
  - 3 の 46 への答え: 「相対のパスを断る」と書いた規則では xdp-gnome のスクリーンショットがすべて失敗する。**裸のファイル名(`/` を含まず、`.` と `..` でなく、`.png` は任意)だけを受け、kokeWM のスクリーンショットのディレクトリ(XDG のピクチャ、なければ HOME)に `O_CREAT|O_EXCL|O_NOFOLLOW` で `名前.png`、`名前-N.png` と書き、絶対のパスとほかの相対のパスは断る**(xdp-gnome は送らない)。`$XDG_RUNTIME_DIR` は xdp-gnome 50 の書き先ではないので許可に入れない。偽の Mutter はこの規則で書く(`fake_mutter.py` の `Screenshot.shot`。Sandbox の HOME に `Screenshot.png`)。ADR-024(P6a)に書く。

## 4. 標準のサービスと、名前の取り直し(kokeWM の再起動)

- **portal の 3 つは、入っているサービスのファイルから専用のバスで起動する**(`logs/standard/`)。`fixture_x5_standard_services` は `/usr/share/dbus-1/services` と `/usr/local/share/dbus-1/services` のサービスのファイル(名前と Exec)を全部、Sandbox の中に写して起動させた(`<standard_session_servicedirs/>` に当たる。ただし FUSE を runtime のディレクトリにつなぐ `org.freedesktop.portal.Documents` と `org.gtk.vfs.Daemon` は除いた。除かずに失敗するサービスで置き換えると、xdg-desktop-portal は「Starting portals failed: No document portal」で portal を 1 つも出さない。ServiceUnknown なら WARN で続く)。偽の Mutter は `org.gnome.Shell` も持つ形で動かした。
  - 起動を頼まれたもの: PermissionStore、xdp-gnome、Documents(除いた)、gvfs(除いた)、`org.gnome.Settings.GlobalShortcutsProvider`(gnome-control-center。xdp-gnome が起動のときに必ず起こす)、`org.a11y.Bus`(xdp-gnome の GTK。at-spi の bus launcher が自分の dbus-broker を起こし、それが `org.freedesktop.systemd1` を頼んで失敗する)、DisplayConfig と Introspect(偽の Mutter が持っているので起動しない)。
  - **`org.gnome.ScreenSaver` と `org.gnome.Shell.Screencast`(gnome-shell の gjs の helper)は誰も頼まなかった**。xdp-gnome 50 のバイナリにも `org.gnome.ScreenSaver` の名前はない(inhibit の portal は gnome の portal にない)。
- **名前を落として取り直すと(xdp-gnome の表示が kokeWM でないとき)、動いている xdp-gnome はそのまま越える**(`logs/variants/`): 名前が戻ると `GetCurrentState` を読み直し、restore token の ScreenCast はダイアログなしで通る。
- **kokeWM の再起動では xdp-gnome は越えない**(`logs/restart/`): ServiceChannel の接続(xdp-gnome の表示)が閉じると、xdp-gnome は「Lost connection to Wayland compositor.」で終わる。次の portal の呼び出しで新しい xdp-gnome が起動し、新しい持ち主の ServiceChannel を開く。だが **xdg-desktop-portal 1.22.1 は、backend が消えたときに ScreenCast の `AvailableSourceTypes` と `AvailableCursorModes` を 0 にし、backend が戻っても読み直さない**。そのため `SelectSources` は「Unavailable cursor mode 2」(InvalidArgument)で断られ、restore token もダイアログも使えない。xdg-desktop-portal を止めると(次の呼び出しで活性化される)、restore token の ScreenCast はダイアログなしで通った。
  - P7 への答え(2.2 の 3): kokeWM の再起動の順に xdg-desktop-portal と xdp-gnome を入れる。kokeWM が終わるとき(か次の起動の `Ready` の前)に両方を止め、次の要求で活性化させる。systemd の user のユニットで動く本物のセッションでは `xdg-desktop-portal.service` と `xdg-desktop-portal-gnome.service` の再起動。手順書にも書く。
  - restore token は再起動を越える: 照らすのはモニタの vendor:product:serial で、Session のパスや connector ではない。

## 5. xdg-permission-store の役

- xdg-desktop-portal が起動のときに活性化し、ScreenCast の restore data を `screencast` の表に置く(`Set`、`Lookup`、`Delete`。id が restore token、権限は `{"": ["yes"]}`、値が上の restore data)。非 interactive の Screenshot の許可は `screenshot` の表の `screenshot` の項(`Lookup`。ホストのアプリは `""`)。xdp-gnome は permission store に触らない。
- ファイルは Sandbox の `XDG_DATA_HOME/flatpak/db/screencast` と `…/screenshot`(`logs/contract/permission-store-files.txt`)。試験と実行は Sandbox かセッションの `XDG_DATA_HOME` を使い、ユーザーの `~/.local/share/flatpak/db` に書かない(P7、7.2 の (a))。
- 契約の試験は、ユーザーが前に「許可」した状態を `SetPermission("screenshot", true, "screenshot", "", ["yes"])` で作ってから非 interactive の Screenshot を試す。

## ダイアログ(キーの手順)

- ScreenCast のダイアログ(「Share Screen」。`logs/*/shots/*-dialog.png`)は、モニタが 1 つなら初めからそれが選ばれ、「Remember this selection」に焦点がある。**Shift+Tab で Share、Space で押す**(`SCREENCAST_KEYS`)。sway には `testkit::host_input` の仮想キーボードで、mutter には mutter 自身の RemoteDesktop の `NotifyKeyboardKeycode`(Linux のキーの符号。keysym では Tab が焦点を動かさなかった)で打った。どちらも Sandbox の中の合成器にだけ届く。
- ダイアログの窓の pid は、ServiceChannel の接続なら fd を作ったプロセス(偽の Mutter)、そうでなければ xdp-gnome(sway の `get_tree`)。

## 契約の試験(3 の 14)

- `fixture_xdp_gnome_contract`(全部の段): 偽の Mutter(計画の面。`--no-shell`)に対して、ScreenCast(ダイアログ)、restore token の ScreenCast、許可した Screenshot、interactive の Screenshot(NotSupported)を回し、3 つの記録を `contract/` と比べる: `contract-calls.txt`(xdp-gnome と Mutter)、`contract-portal.txt`(xdg-desktop-portal と xdp-gnome)、`contract-app.txt`(アプリに見えるもの)。毎回変わるもの(unique name、時刻、PipeWire の node、uuid、Sandbox のパス)は消してある。今の形で 3 回続けて同じ記録になった(その前の形でも 3 回、消す前のパスと node のほかは同じ)。
- xdg-desktop-portal、xdp-gnome、permission store の版が変わり、Mutter や Shell に頼むこと、portal と backend の間、アプリへの答えのどれかが変わると、この試験が差分つきで落ちる(決めること 10: そのとき P を止めて聞く)。正解を取り直すときは、`target/e2e-artifacts/fixture_xdp_gnome_contract/` の 3 つを読んでから写す。
- P の項目(P2–P7)の `nested_xdp_gnome_contract`(6.1)は、偽の Mutter の代わりにネストの kokeWM を置き、同じ `contract-calls.txt` と比べる形にできる(この試験の `PortalSession` と `x5.py` の `contract` の場面を使い、`Fake` を kokeWM に替える)。

## 仮想モニターと、ウィンドウでない項目(2026-12-27)

xdg-desktop-portal 1.22.2、xdg-desktop-portal-gnome 51.0、mutter 51.2 での記録。`logs/virtual/` は偽の Mutter(`fixture_xdp_gnome_virtual`)、`logs/mutter-virtual/` は headless の本物の mutter(`fixture_x5_real_mutter_virtual`)。

- **mutter 51.2 の `ScreenCast` の `Version` は 4 のまま**で、xdp-gnome 51 は 4 のときに `AvailableSourceTypes` 7(モニター、ウィンドウ、仮想)を出す。kokeWM が版を上げる必要はない。(2026-12-29 の追記: xdp-gnome 51.0 のソースでは、版によらず 7 を出す。`src/screencast.c` の `on_gnome_screen_cast_enabled`)
- 選択画面は、仮想を許したアプリ(`types` に 4)に「Virtual Monitor」を 1 つ出す。モニターも許すと、モニターの一覧の最後に並ぶ。**仮想だけを許すと、初めから選ばれている**(Shift+Tab、Space で共有)。
- 共有を押すと `CreateSession({})`、Session の `GetAll`(性質なし)、**`Session.RecordVirtual({"cursor-mode": 1})` → `o`**、Stream の `GetAll`(**`Parameters` は空**)、`Session.Start()`、`PipeWireStreamAdded(u node)`。閉じると `Session.Stop()` と `Closed()`。モニターの場合と順は同じで、大きさも名前も渡らない。
- 記憶した選択(restore token)の 2 回目は、選択画面なしで `CreateSession` から同じ順に `RecordVirtual` を呼ぶ。
- アプリへの答えは `source_type` 4 と `id` だけで、`size` も `position` もない。
- `GetWindows` に、ID が 2^64−1 で実在しないウィンドウの項目を足すと、選択画面の「Window」にほかのウィンドウと同じ形で並ぶ(`logs/virtual/shots/window-dialog.png`)。

## 道具の注意

- 最小の専用の PipeWire で videotestsrc の adapter の node を `pw-cli destroy` すると、デーモンが loop の assertion(`source->loop == &impl->loop`、`spa/plugins/support/loop.c:189`)で落ちた。偽の Mutter は node を消さず、PipeWire と一緒に終わらせる。
- `GLib.unix_signal_add` の非推奨の警告が出る(python-gobject 3.56)。動きは変わらない。

## ライセンス

- mutter(GPL-2.0-or-later)と gnome-shell の定義は仕様として読んだだけで、XML もコードも写していない(ADR-001 の決定 4、M3-0 の追記の 3)。mutter の introspection の XML と gnome-shell の `screenshot.js` の取り出しは `target/` の下にだけ置き、消した。`x5.py` は XML から名前と型を読み、使う面だけをこの README の表に手で起こした。XML とそれを変換した一覧は `target/` の下にだけ置いた(C6-01)。`logs/mutter/mutter-faces.json` は、mutter が取った名前と、呼び出しで読んだ値(`GetCurrentState`、性質、直接の ScreenCast の手順)の記録。
- `x5.py`、`fake_mutter.py`、`monitor.py`、`collect.py` は自分のコード(GPL-3.0-or-later)。xdp-gnome(LGPL-2.1-or-later)のバイナリには、使う Mutter の面の定義が入っているが、`strings` で名前を見ただけ。
