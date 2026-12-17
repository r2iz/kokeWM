# ADR-020: プロセス、設定、IPC

- ステータス: 一部置き換え済み(決定 1 → ADR-026、2026-10-10、M3 の H4 の残り。ADR-026 は 2026-11-20 に承認済み: judgment-log 121.10 の J-8258)。ほかの決定は承認済み(2026-10-08、M2 の完了で照合)。下の M3 の追記のうち CP-M3-1a、CP-M3-2、M3 の完了で確かめるか確定するとしたもの(K2 と P1 の見本、C1 と T1、P2、H5)は、2026-11-20 の M7 のマージで確定した(ユーザーの答え「全部おすすめで」の Q1 の (a)。J-8259)。R5 の追記(`ORDINARY` に virtual keyboard)はユーザーの承認待ちのまま(J-339)。M3-0 の Z12 の追記(2026-10-09。スクリプトの後片付けの reaper)、Z10 の追記(2026-10-09。置き場)、Z19 の追記(2026-10-09。補助のコマンドの起こし方)、波 1b の追記(2026-10-09。ホストの終了コード 75)、Z8 の追記(2026-10-09。子の環境の system bus)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。M3 の K2 と P1 の見本の追記(2026-10-10。既定の写しと portal の見本)と、M3 の C1 と T1 の追記(2026-10-10。`CAPTURE` と `TOPLEVEL_LIST`)は CP-M3-1a で確かめる。M3 の P2 の追記(2026-10-10。`[portal]`、サービスは D-Bus の面の `Ready` を待つ、zbus のログの上限)は M3 の完了で確定する。M3 の H4 の追記(2026-10-10。終了コードの写像)は ADR-026 の決定 3 へ移した(2026-10-10)。M3 の H5 の追記(2026-10-10。`[policy]` の `source`、`watch`、`notify`、サービスごとの変数、記録の錠)は草案で、CP-M3-2 で確かめる。M3 の R5 の追記(2026-10-10。`ORDINARY` に virtual keyboard)は**ユーザーの承認待ち**で、CP-M3-1a の記録(`docs/design/cp-m3-1a-review.md` の 6 章)で聞く。M3 の C4 の追記(2026-10-10。`debug capture` とキャプチャの INFO)あり
  - m2-plan.md 第 1 版の 3 章(3 の 20、3 の 35–40)、4.7、4.9、10 章に基づき、ブランチ `m2` の 1b4fe94 の実装と照らして書いた。計画から外れたところは、その理由とともに書く(m2-plan 15.2–15.8)。
  - M2 の完了の照合は M2 の完了(2026-10-08、U4 の判定と受け入れの後)で行った(追記)。

## 背景

- M1a / M1b の kokeWM は CLI だけで動いた。`ClientLauncher`(posix_spawn と刈り取り、監督なし)が `--run` のクライアントを起こし、子の環境は許可リストで絞っていた(m2-plan 1.1)。
- M2 で、kokeWM が起こして見守るプロセスが増えた: fcitx5(IME。特権が要る)、C# のポリシーのホスト(ADR-018)、xwayland-satellite(X のクライアント)、`[[startup]]` の waybar などと、バインドで起こすプログラム。
- 日常で使うには、設定ファイル(`config.toml`)、モニタごとの出力のプロファイル(`outputs.toml`)、実行中の操作の道(kokectl)が要る(m2-plan 2.1 の 7、8)。
- 事実(m2-plan 1.2、1.3、14.3、14.4、15.5)
  - Smithay の X11 のソケットの実装(`xwayland/x11_sockets.rs`、MIT)は `pub(crate)` で、`xwayland` の feature は有効にしない(ADR-007)。Smithay の元の実装は、ソケットのファイルを条件なしに消す。
  - このマシンでは `/tmp/.X11-unix/X20`(wayvr)がロックのファイルなしで生きていて、Wayfire の `:0` はロックもソケットのファイルもない。
  - fcitx5 は起動の約 10 ms 後に、xcb のアドオンを読む間に**同期で** `DISPLAY` へつなぐ。X のサーバが答えないと、fcitx5 のほかのすべてが止まる。fcitx5 の Wayland の接続は `WAYLAND_SOCKET` だけでも 1 つ。
  - xwayland-satellite 0.8.x は、`WAYLAND_SOCKET` を自分の起こす Xwayland に渡してしまう。
  - .NET は継いだ fd に close-on-exec を付けない。
  - systemd のユーザーの環境とセッションのバスは Wayfire のもの(`WAYLAND_DISPLAY=wayland-1`)で、portal はそこに結びつく。
  - Flatpak のアプリは入っていない。shortcuts-inhibit の global には Smithay のフィルタがない(m2-plan 1.2)。
- 先行例(m2-plan 1.4): 再読込は全部を検証してから入れ替え、最後の良い設定を残す(niri #4515)。symlink を追う(niri #2658)。satellite は niri の方式(起動時に X のソケット、最初の接続で `-listenfd`)。監督は 20 秒に 5 回まで(KWin)。

## 決定

1. **監督は、純粋な `Supervisor` が決め、`Services` が当てる**(`app::supervisor`、`app::services`)。
   - サービスは `ServiceId::{Satellite, InputMethod, PolicyHost, Startup(n)}`。再起動の型は `RestartMode` の 3 つ。
     - `Eager`: すぐ起こし、失敗のたびに起こし直す(fcitx5、C# のポリシーのホスト、`restart = "on-failure"` の `[[startup]]`)。終了コード 0 の終わりはサービスの選んだことで、起こし直さない。
     - `OnDemand`: 求められたときだけ起こす(satellite。X のソケットへの最初の接続)。失敗の後の次の起動は、待ちを過ぎてから。
     - `Never`: 1 回だけ起こす(`[[startup]]` の既定)。
   - 失敗は、0 でない終了コード、信号、プロセスが生きているのに接続が去ったこと(プロセスは止める)である。待ちは 0.5、1、2、4 秒で、20 秒の内に 5 回目の失敗で諦める(`GiveUp`。KWin の規則)。諦めた後は、再起動を求められるまで起こさない(`app/supervisor.rs:28-35`)。
   - 1 つの起動(インスタンス)が終わるのは、プロセスが終わり、かつ自分の接続を持つサービスではその接続が去ったとき(順はどちらでもよい)。次の起動はその後にする。新しい fcitx5 が古い接続と出会わず、2 つ目の IM として断られない。
   - 再起動の求め(IME は `kokectl ime restart` と緊急の組 Mod+Ctrl+Shift+R、ポリシーのホストは `kokectl policy restart`)は、動いている起動を止め、それが終わったらすぐ次を起こす。kokectl には、再起動を始めたところで答える。
   - 止めるのは記録した pid のプロセスグループだけで、SIGTERM を送る。5 秒(`KILL_AFTER`)で終わらなければ SIGKILL を送る(SIGTERM を無視するものが再起動を止め続けないように)。名前で `pkill` しない。
   - サービスには起動の前の検査を持たせられる(`StartCheck`)。断られた起動は失敗に数えず、再起動を求められるまで止まったまま理由を出す。fcitx5 の検査は決定 2 の最後。
   - `Supervisor` と `Services` は `State` でなく、ループのデータの `Runtime` に置く(m2-plan 15.2 の D7。3 の 20 の「`State` が純粋な部分を持つ」から外れる)。プロセスの終わりは pidfd で、接続が去ったことはクライアントの departure の pipe(ポリシーのホストはチャンネルが閉じたこと)で聞く。
   - 起こした子は、INFO「started client」(`pid=` と、サービスは `service=`、バインドのプログラムは `program=`、`--run` は `cmd=`)をログに出す。`scripts/tty-run.sh` の後片付けがこの印を使う。
   - バインドで起こすプログラム(`Action::Spawn`)も同じ道で起こす。起こし直さず、刈り取り、終了で SIGTERM を送る。サービスとそのプロセスグループは kokeWM の手伝いで、`--exit-when-clients-exit` はその接続を待たない。
   - 終了では、何も起こさなくなり、動いている起動、バインドのプログラム、`--run` のクライアントのプロセスグループに SIGTERM を送る(`Runtime::exit`)。

2. **特権は `ClientCaps` のビット集合で持つ**(`app::client::caps`)。
   - ビットは `INPUT_METHOD`(`zwp_input_method_manager_v2`)、`VIRTUAL_KEYBOARD`(`zwp_virtual_keyboard_manager_v1`)、`SESSION_LOCK`(`ext_session_lock_manager_v1`)、`DATA_CONTROL`(wlr と ext の data-control)の 4 つ。
   - 特権の global は、その cap を持つクライアントにだけ見え、bind できる。Smithay の global はフィルタに `ClientCaps::filter` を取り、自前の global(`protocols`)は `GlobalDispatch2::can_view` で同じものを使う。
   - 待ち受けのソケットのクライアントは、どれも `ClientCaps::ORDINARY`(session-lock と data-control。swaylock と cliphist のため)を持つ。
   - IM と VK は、kokeWM が自分の接続(決定 3 の socketpair)で起こした `[ime]` のコマンドだけが持つ(`ORDINARY | INPUT_METHOD | VIRTUAL_KEYBOARD`)。fcitx5 の接続は 1 つなので(X3)、生きている子の pid で印をつける道は作らない。
   - fcitx5 の起動の前に、セッションのバスに `org.fcitx.Fcitx5` の持ち主を聞く(`busctl --user call` で `NameHasOwner` と `GetConnectionUnixProcessID`。名前のサービスの起動を誘わない。2 つ合わせて 300 ms まで)。ほかの生きたプロセスが持っていれば起こさず、理由を出す。kokeWM は `-r` を渡さないので、ほかの fcitx5 を置き換えない(`app::ime_service`)。
   - security-context は M3(Flatpak のアプリがない)。M3 への申し送り: shortcuts-inhibit の global は隠せないので、sandbox のクライアントの inhibitor は有効にしない。

3. **子の起動と接続**(`app::launch`)
   - posix_spawn(サービスは `PATH` を探す `posix_spawnp`)で、空の信号マスク、SIGINT、SIGTERM、SIGPIPE を既定の処理にし、自分のプロセスグループで起こす。子が close-on-exec なしで受ける fd は、fd 3 の自分の端と、渡す待ち受けのソケット(fd 4 から)だけ。
   - 接続の道(`app::services::ServiceLink`)は 3 つ。
     - `Display`: 待ち受けのソケット(`WAYLAND_DISPLAY`)でつなぐ。`[[startup]]` はこれ(ラッパーが 2 つのクライアントを起こすと `WAYLAND_SOCKET` を共有してしまうため)。satellite もこれ(0.8.x が `WAYLAND_SOCKET` を Xwayland に渡すため。去るのを追えない)。
     - `Socket(caps)`: socketpair の片方を fd 3 に置き、`WAYLAND_SOCKET=3` で渡す。kokeWM の側の端は caps を持つクライアントになり、その接続が去るまで起動は終わらない(fcitx5)。
     - `Channel { env }`: Wayland は待ち受けのソケットでつなぎ、別に kokeWM とのチャンネルの socketpair を fd 3 に置いて、`env` の変数で教える(ポリシーのホストは `KOKE_POLICY_FD=3`)。ホストは読んだら変数を消して FD_CLOEXEC を付ける。Supervisor は EOF に頼らず、pidfd の終わりでチャンネルを閉じる。
   - satellite に渡す待ち受けのソケットは、fd 4 から並べる(`-listenfd 4 -listenfd 5`)。
   - `--run` のコマンドは `/bin/sh -c` で起こし、監督しない。SIGCHLD で刈り取り、終了で SIGTERM を送る。

4. **satellite と X のソケット**(`app::xwayland`)
   - `[xwayland] enabled`(既定 true)なら、起動時に X の表示の待ち受けのソケットを作り(`X11Sockets`)、`DISPLAY=:<n>` を子の環境に入れる。番号の範囲は既定 0–32(Smithay と同じ)、置き場は `/tmp`。試験は `--x-displays N-M` と `--x-socket-dir DIR` で外から渡す(90 以上を使う)。
   - ソケットは Smithay の `x11_sockets.rs`(928d4a9、MIT)を出典と許諾の文とともに移植し(`app/xwayland/sockets.rs`、`SPDX-License-Identifier: GPL-3.0-or-later AND MIT`)、ほかの X サーバのものに触れないように変えた。
     - 抽象の名前 `@/tmp/.X11-unix/X<n>` を先に bind し、使われていればその番号を飛ばす。
     - ロックのファイル `.X<n>-lock` のプロセスが生きているか読めなければ、番号を飛ばす。プロセスがもういなければ消して取る。
     - ソケットのファイルは、`connect()` が断られた(何も聞いていない)ときだけ消す。答えるものは番号を飛ばす。
     - Drop では、自分が作ったソケットのファイルとロックのファイルだけを、まだ自分が作ったファイルである間だけ消す。
   - satellite は `OnDemand` のサービスで、ソケットで起こす(`[xwayland] command`、既定 `xwayland-satellite`。`xwayland-satellite :<n> -listenfd 4 -listenfd 5`)。動いていない間はソケットを見張り、接続が待っていれば起こす。動いている間は見張らない(satellite が accept する)。終わった後の次の接続で、また起こす。
   - どの起動も応じない接続(サービスが諦めたか、起こせなかった)は、待たせずにすぐ閉じる。fcitx5 が X につなぐ間に止まらないようにするためである(X3)。
   - IME のサービスは最後に足し、その起動の前に X の表示が応じられるようにする。
   - 計画の `XwaylandBridge` の trait は作らず、`app::services` のソケットでの起動にした(m2-plan 15.5 の D8)。

5. **子の環境と、ユーザーのサービスの管理者への import**
   - 子の環境は許可リストで作る(`ClientEnv::from_host`、`app/launch.rs`)。
     - ホストから渡すもの: `HOME`、`PATH`、`USER`、`LANG`、`XDG_RUNTIME_DIR`、`XDG_CONFIG_HOME`、`XDG_DATA_HOME`、`XDG_CACHE_HOME`、`XDG_STATE_HOME`、`XDG_DATA_DIRS`、`TERM`、`DBUS_SESSION_BUS_ADDRESS` と `LC_*`。XDG の全部を渡すのは、fcitx5 の辞書と学習がそこにあるため(m2-plan 15.6 の I5)。
     - kokeWM が決めるもの: `WAYLAND_DISPLAY`、`GDK_BACKEND=wayland`、`QT_QPA_PLATFORM=wayland`、`SDL_VIDEODRIVER=wayland`、`XDG_CURRENT_DESKTOP=kokeWM`、`XMODIFIERS=@im=fcitx`、`QT_IM_MODULES=wayland;fcitx`、`XCURSOR_THEME` と `XCURSOR_SIZE`(kokeWM が描くカーソル。ADR-009 の追記 M2)、X の表示があれば `DISPLAY`。
     - `KOKEWM_SOCKET` は渡さない(kokectl は `XDG_RUNTIME_DIR` と `WAYLAND_DISPLAY` から見つける)。
   - サービスとバインドのプログラムの環境は、サービスを作るときに 1 回決める(`Services::new`)。再読込でカーソルの設定を変えても、後から起こすものは起動時の `XCURSOR_*` のまま。
   - systemd と D-Bus への import は `[session] import_environment` で入れる(`app::env_import`)。既定は false だった。2026-12-01 から、書かなければセッションで決まる: kokeWM 自身のセッションで入れ、ネストと headless では入れない(追記「M8 のユーザーの枝」)。
     - 入れるのは上のセッションの変数(`WAYLAND_DISPLAY`、`DISPLAY`、`XDG_CURRENT_DESKTOP`、`XCURSOR_THEME`、`XCURSOR_SIZE`、`XMODIFIERS`、`QT_IM_MODULES`)を、`systemctl --user` と `dbus-update-activation-environment` へ。
     - ネストでは断る(ホストのセッションは kokeWM のものでない。WARN)。起動のときに決め、再読込では変えない。2026-12-01 から、断るのは明示の `true` だけ(書かなければ入れないので WARN もない。追記「M8 のユーザーの枝」)。
     - 終了で元に戻す: 各変数を前の値に戻すか、消す。バスは変数を消せないので、前に無かった変数はバスにセッションの値が残る。
     - (2026-11-20、M7 の普段使いの直し 4。judgment-log 125.1 の J-8300–J-8311。ユーザーの決め J-8278)自分のセッションの import は、変数を入れた後に `graphical-session.target` も kokeWM のプロセスの間起こし、終了ではそれを止めてから変数を戻す。形は ADR-024 の追記「M7 の普段使いの直し 4」。新しい設定の鍵はない。
   - portal の見本 `data/kokewm-portals.conf`(`default=kde`。wlr の backend はキャプチャを持つ M3 まで外す)を木に置く。入れるのはユーザー(xdg-desktop-portal は名前を小文字で探す)。

6. **設定は `config.toml` 1 つで、全部を検証して丸ごと使う**(`config`、`app::config`)。
   - 置き場は 1 つのディレクトリ: `--config-dir`、なければ `$XDG_CONFIG_HOME/kokewm`、なければ `$HOME/.config/kokewm`(絶対パスだけを使う)。`outputs.toml` を読む場所と `--save` の書く場所も同じ。
   - 節: `[input.keyboard]`、`[input.pointer]`、`[input.touchpad]`、`[bindings]`、`[[startup]]`、`[cursor]`、`[decoration]`、`[xwayland]`、`[ime]`、`[policy]`、`[selection]`、`[power]`、`[session]`、`[outputs]`(`config/mod.rs`)。
   - 読み(`config::parse`)は serde の derive を使わず、表を項目ごとに読む。未知のキー、型と範囲の誤りを、キーのパスとともに全部集める(serde は最初の誤りで止まるため)。
   - 起動時に使えない設定は WARN を出し、組み込みの既定で動く。`config.toml` がなければ既定で動き、ファイルは書かない。
   - `kokewm --check-config` は、起動したときに読む `config.toml` と `outputs.toml` を読んで結果を出す(使えれば 0、使えなければ 1。問題ごとに 1 行)。何も起こさない。
   - ネストでも同じ設定を読む。`[bindings] mod = "auto"` は TTY で Super、ネストではホストが shortcuts を渡せれば Super、渡せなければ Alt にして、ホストが自分で使う組(Alt+Tab、Alt+Escape、Alt+F4、Ctrl+Alt+BackSpace)へのバインドを断る(`config::bindings`、ADR-017)。

7. **再読込は、使える設定だけを丸ごと入れ替え、最後の良い設定を残す。**
   - きっかけは 3 つ: `config.toml` の見張り、`reload-config` のバインド(既定ではどのキーにも結ばない)、`kokectl config reload`。
   - 見張り(`config::watch::ConfigWatcher`)は rustix の inotify で、`config.toml` のディレクトリと、symlink ならその先のディレクトリ(変わるたびに追い直す)を見る。エディタの rename の保存、dotfile のリンクとその付け替えを拾う。続く変更は 50 ms 静かになってから 1 回の再読込にする(`CONFIG_QUIET`)。notify の crate は入れない。読む前に見張り始める(その間の保存も読み直す)。見張れないディレクトリは、ログに出して見張りなしで動く。
   - 使えない設定や消えたファイルは WARN を出し、今の設定のまま。
   - 再読込が変えるもの(`State::config_applied`): バインドの表(ポリシーの宣言を上に重ね直す)、`[cursor]`(違えばテーマと大きさ)、`[decoration] preferred` と `force`(KDE の装飾の既定の広告。違えば全部の窓を交渉し直す。2026-12-17 の注: 前は、これから決める窓と広告だけだった)、`[power]`(DPMS の時間。変わったときだけ数え直す)、`[input.keyboard]`(違うときだけ keymap とリピート。全クライアントに届くため)、TTY の `[input.pointer]` と `[input.touchpad]`(全装置に当て直す)、`[outputs]` の規則(次の出力の構成から)。
   - 再読込が変えないもの(起動のときに 1 回決める): `[policy] host`、`[[startup]]`、`[ime]`、`[xwayland]`、`[session] import_environment`、`[selection] primary`(違えば INFO「the primary selection changes when kokeWM starts again」)、子の環境(決定 5)。
   - 設定のディレクトリがあれば、どの再読込も `outputs.toml` を読み直す(`State::take_outputs_reload`。TTY だけ)。実行中の変更は上書きしない(ADR-019 決定 4)。見張りは `config.toml` だけを見るので、`outputs.toml` だけを書き換えても読み直さない。来た head(hotplug)のときも読み直す。
   - 起動時に keymap が作れなければ既定の keymap、再読込の失敗は前の keymap のまま(ADR-017)。

8. **`outputs.toml` は、モニタごとのプロファイルの唯一の持続する置き場である**(`app::profiles::file`、`app::profiles::wishes`)。
   - 1 つの `[[output]]` が 1 つのモニタ: `match`(`make`、`model`、`serial`、`connector`。1 つ以上が要る)、`enabled`、`mode`(`"WIDTHxHEIGHT"` か `"WIDTHxHEIGHT@HZ"`)、`scale`(最も近い 1/120 に丸める。`Scale120::from_f64_rounded`)、`position`(`[x, y]`、原点から 1,000,000 以内)、`transform`(sway と kanshi の名前)、`hdr`、`sdr_white`(80–480 cd/m²)。未知のキーと範囲の外の値は、そのファイルを丸ごと断る。どれを当てるかは ADR-019 決定 4。
   - 読めない `outputs.toml` は WARN を出してそのままにし、既定で動く。書き換えない。
   - 最初の書き込み(`write_first`): 起動時にファイルがなければ、既定(全 head が有効、PREFERRED のモード、横に並べてスケール 1、SDR)を書き、それで動く。`create_new` で開き、何かがすでにあれば触れない。コマンド行の上書きは書かない。計画の「kanshi の位置と WF のスケールから作る」から外れた(m2-plan 15.2 の B2 + O2a)。
   - 保存(`save`。`kokectl output … --save`): そのモニタの実行中の変更だけを、今のファイルのそのモニタのプロファイルに足す(なければ新しいプロファイル)。ほかのプロファイルとほかのモニタは変えない。1 つのプロファイルが双子のモニタにも当たるなら、そのモニタだけの新しいプロファイルを後ろに足して勝たせる(`Profiles::merge`)。
     - ファイルは丸ごと書き直す: symlink の先に書き、隣の `outputs.toml.kokewm-save` に書いて rename する。項目は保つが、ユーザーのコメントは消える(ファイルの頭の説明は書き直す)。
     - 読めないファイルへの保存は断り、ファイルはそのまま。設定のディレクトリがなければ断る。
     - 保存しないもの: セッションの変更(コマンド行)、DPMS の電源、KMS が変えられなかった色(ADR-008 の追記 M2)。

9. **IPC は koke-ipc の JSON lines で、同じ uid だけが話せる**(`crates/koke-ipc`、`app::ipc`)。
   - ソケットは `$XDG_RUNTIME_DIR/kokewm-<WAYLAND_DISPLAY の最後の部分>.sock`。`XDG_RUNTIME_DIR` がない、または絶対パスでなければ作らず、`/run/user/<uid>` に逃げない。
   - 終わったまま消えていないソケットは引き継ぐ。まだ答えるソケットか、ソケットでないファイルがあれば、触れずに起動を失敗にする(終了コード 1)。
   - つないだ相手の uid を `SO_PEERCRED` で見て、ほかのユーザーの接続は答えずに閉じる。
   - 1 行が 1 つの要求で、要求ごとに 1 行の応答を順に返す。行の上限は 1 MiB(`MAX_LINE`)で、越えた行には答えて閉じる。読まない相手は、未送の答えが 1 MiB(`OUTPUT_CAP`)で切る。待ち受けと接続は edge-triggered の calloop の源。
   - 要求(`{"request": "…"}`): `outputs`、`output_scale`、`output_hdr`、`output_power`、`ime_restart`、`policy_restart`、`config_reload`、`debug_census`、`version`。応答は `{"ok": <中身>}` か `{"error": {"code": "…", "message": "…"}}`。code は `bad_request`、`unsupported`、`not_found`、`refused`、`failed`。成功の中身は文書にした型(`koke_ipc::reply`: `Version`、`Census`、`Outputs`)で、`PROTOCOL_VERSION` は 1。
   - 動く要求(出力の変更、電源、サービスの再起動)は、State の列に積まず、IPC の源からループのデータ(`IpcTarget`)を直接呼んで、すぐ答える(m2-plan 15.6 の O3。3 の 20 から外れる)。出力の変更は ADR-019 の 1 つの経路を通る。kokectl のスケールは 1/120 で正確に表せない値を断る。HDR の答えは切り替えを始めたところで返す(途中で戻ったら WARN で、次の変更はそこから始める)。
   - TTY のセッションが pause の間(別の VT)は、出力の変更と電源を断る。ネストでは、出力の変更と電源は `unsupported` で断る。サービスの再起動は、どちらでも同じ。

10. **kokectl は、1 つの命令を 1 つの要求にして送る**(`crates/kokectl`。koke-ipc にだけ依存し、kokewm-core に依存しない。ADR-007 の追記 M2)。
    - 命令: `outputs`、`output NAME scale SCALE [--save]`、`output NAME hdr on|off [--sdr-white N] [--save]`、`output NAME|* power on|off`、`ime restart`、`policy restart`、`config reload`、`debug census`、`version`、`help`。
    - ソケットは `$KOKEWM_SOCKET`、なければ `$XDG_RUNTIME_DIR/kokewm-$WAYLAND_DISPLAY.sock`。
    - 終了コード: 0 済んだ、1 kokeWM が断った、2 使い方の誤り、3 kokeWM につながらない。

11. **ログの規則**(m2-plan 3 の 40)
    - ログは tracing で標準エラーに書く。`KOKEWM_LOG`(level の名前か EnvFilter の指示。既定 info)で絞る。起動時にビルドの ID(`KOKEWM_BUILD_ID`)を書く(`crates/kokewm/src/main.rs`)。
    - キーの keysym と keycode は、どのレベルでも書かない。Smithay のキーボードは trace で keysym を、span で keycode を書くので、`smithay::input::keyboard` には debug までしか書かない(trace の事象と span を書かない)上限を、`KOKEWM_LOG` のどのフィルタより上にかける(`key_cap`)。
    - IME の文字列、選択の中身、窓の題も、どのレベルでも書かない。書くのは数と長さだけ。バインドの ID と修飾子の印は書いてよい(試験の同期点に要る)。
    - 台帳の曲線(`app::census_curve`)は 15 分ごとと終了の手順の最初に 1 行を書く。中身は数だけ(台帳の種類ごとの数とバイト数、RSS、開いた fd)。8 時間のソークの代わりにする(m2-plan 3 の 41)。
    - U4 のログはコミットしない。証拠に残すのは台帳の数とユーザーのメモだけ。

12. **M2 でやらないこと**: security-context と sandbox のクライアントの特権(M3)、zbus(logind の delay inhibitor は M3)、IPC の事象の購読(M6)、wtype の keymap(M3)、Smithay の `xwayland` の feature、notify と smithay-drm-extras の crate。

## 検討した代替案

- **特権の子を pid で見分ける**: socketpair だけでは 2 本目の接続が普通のクライアントになる恐れがあった。X3 で fcitx5 の接続は 1 つと分かったので、作らない。
- **`[[startup]]` と satellite に `WAYLAND_SOCKET` を渡す**: ラッパーのスクリプトが 2 つのクライアントを起こすと 1 つの接続を共有する。satellite 0.8.x は Xwayland に渡してしまう。どちらも待ち受けのソケットにした。
- **`XwaylandBridge` の trait を作る**(m2-plan 4.7): satellite はソケットで起こす `OnDemand` のサービスの 1 つで足りた。
- **Smithay の `xwayland` を使う**: feature を有効にしない規則(ADR-007)で、X11 のソケットの公開 API もない。移植して、ほかの X サーバのソケットを消さない規則にした。
- **`busctl --user status org.fcitx.Fcitx5` で持ち主を見る**(m2-plan 4.8): 名前のサービスの起動を誘いうる。バスそのものに聞く 2 つの呼び出しにした。
- **systemd と D-Bus に既定で import する**: U4 と S6b がデスクトップの Wayfire とバスや portal を取り合う(m2-plan 8 章のリスク)。既定は切にし、ネストでは断る。
- **serde の derive で設定を読む**: 最初の誤りで止まり、全部の問題を出せない。
- **notify の crate で見張る**: 依存を増やさず、rustix の inotify で足りた。
- **再読込で `[policy] host`、`[[startup]]`、`[ime]` も当て直す**: 動いているサービスを止めて起こし直すことになる。M2 では起動時に決め、変えたければ kokeWM を起動し直すか、`kokectl … restart` を使う。
- **IPC の行動を `State` の列に積み、dispatch の後に流す**(m2-plan 3 の 20): 答えを返すまでに反復をまたぐ。IPC の源はもともと dispatch の外で動くので、ループのデータを直接呼んだ。
- **IPC のソケットを `/run/user/<uid>` に逃がす**: 別のセッションや別のユーザーの場所を誤って使いうる。
- **`--save` でユーザーのコメントを保つ**: toml を書き直すと消える。項目は保ち、ファイルの頭に説明を書くことにした。

## 結果

- 良い点
  - S6b の s6-policy で、C# のホストを 6 回 SIGKILL し、そのたびに 0.5–1 秒後に Supervisor が戻した(宣言 15、断り 0)。`kokectl policy restart` も通った。fcitx5-skk の e2e は `kokectl ime restart` の後も確定した(m2-plan 15.6、15.10)。
  - S6a の s6-dpms では kokectl の電源の 40 回がどれも終了コード 0 で終わり、s6-scale では kokectl で 27 回出力を変えた(m2-plan 15.10)。
  - 監督、`ClientCaps`、X のソケットの規則、環境、設定の読み、見張りの debounce、IPC の区切りと上限は、L0 と L2 の表と、偽の satellite と Sandbox の e2e で試す(xterm、xdpyinfo、cliphist、fcitx5-skk)。
  - 生きた X のサーバのソケットとロックのファイルを壊さない(`app/xwayland/sockets/tests.rs` の `skips_a_live_listener_without_a_lock_and_leaves_it_alone` など)。
- 悪い点・影響
  - `[policy] host`、`[[startup]]`、`[ime]`、`[xwayland]`、import、primary selection、子の環境を変えるには、kokeWM を起動し直す。
  - `--save` はユーザーのコメントを消す。`outputs.toml` だけを書き換えても、再読込を求めるまで当たらない。
  - バスは変数を消せないので、import の前に無かった変数は、終了の後もバスの活性化の環境に残る。
  - 監督は pid とプロセスグループに頼る。サービスがプロセスグループを抜けた子を残すと、終了の SIGTERM が届かない。
  - ログの規則の多くはコードのレビューで守る。機械で確かめるのは、`smithay::input::keyboard` の上限と、IME の e2e(打った文字、読み、確定した文字、keysym と keycode がログに出ないこと。`crates/kokewm/tests/e2e/nested_ime.rs`)と、台帳の曲線の形だけ。
- この ADR の範囲外
  - ポリシーのホストとの契約、handshake、期限(ADR-018)、IME の中継と fcitx5 の再起動の順の中身(ADR-017)、出力の構成と `outputs.toml` の当てはめ(ADR-019)、crate と依存の辺(ADR-007)。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B5-01、B5-02、B5-06(部分 1)を直しの波 1 で、B5-05、B5-06(部分 2)、B5-07、B5-08、B5-09、B5-10、B7-04、B7-05、B10-X1 を波 2 で直した。決定 1、3、4、5、7、8、9、10 の範囲を広げるか、コードを決定に合わせるだけで、決定は変えない。B5-03 と B5-04(決定 1 を変える)は M3 の H4 に回した(ユーザーの決定、2026-10-08)。この ADR はマージのときに確定する。

1. **IPC の 1 回の起床には予算がある**(決定 9 の「待ち受けと接続は edge-triggered の calloop の源」に足す。B5-01)。
   - 前は、接続の源の 1 回の起床が、ソケットが WouldBlock になるまで読み、丸ごとの要求すべてに答えた。読むバイトにも答えの数にも上限がなく(OUTPUT_CAP は答えを読まない相手にしか効かない)、同じ uid のクライアントが要求(`config_reload` など)を書き続けると callback が戻らず、入力、描画、フリップ、シグナル、終了が止まった。
   - 1 回の起床で、接続は 32 の要求に答えるまで、64 KiB を読むまで(答えのない空白の行も数える)。残りは `PostAction::Reregister` で次のループの反復に回す(edge の fd を登録し直すと、読めるか書けるなら起こし直される)。待ち受けのソケットは 1 回の起床で 16 まで accept する。時間の予算は置かない(試験が時計に依らない)。
   - 同じ uid のどのプロセスも、予算の範囲で要求を送り続けられるのは、決定 9 の信頼の境のとおり。Wayland のクライアントの同じ型の占有(wayland-backend の rs サーバは 1 つのクライアントを WouldBlock まで読む)は、この直しの外(m3-plan 11 章の候補)。
2. **残ったソケットの判定は待たない**(決定 9 の「まだ答えるソケット」を改める。B5-02)。
   - 判定は非ブロックの connect 1 回。成功と `EAGAIN`(待ち行列が満杯の、生きた listener。たとえばループの止まった kokeWM)は使用中で、触れずに起動を失敗にする。`ECONNREFUSED` だけを残りとして消し、取り直す。前は std のブロックする connect で、満杯の待ち行列の前で期限なく止まりえた。AF_UNIX の connect は EINPROGRESS を返さないので、poll と SO_ERROR は使わない。
3. **消すのは自分が bind したソケットだけ**(決定 9 に足す。待ち受けの源を落とすと(終了で)ソケットのファイルを消すこと(`app::ipc` の module doc)は、決定 9 の文にはない。2026-10-08 の照合で、決定 9 からの引用の形だったのを直した。B5-06 の部分 1)。
   - 待ち受けは bind の直後のファイルの (dev, ino) を持ち、Drop は、パスがまだそのファイルのときだけ消す(置き換わっていれば debug を出して残す)。X のソケットの Drop(決定 4)と同じ形。
   - 終了の手順は、IPC のソケットを Wayland の listener(表示名の `<name>.lock` の flock を持つ)より先に閉じて消す(部分 2。波 2。`Runtime::close_clients`)。flock が IPC のソケットの生涯を覆うので、同じ表示名の別の kokeWM がそのパスに bind できるのは、こちらが消した後。ソケットの隣のロックのファイル(部分 3)は決定 9 のファイルの並びを広げるので、記録だけにした。
4. **kokectl は全体に 1 つの期限を持つ**(決定 10 に足す。B5-02)。
   - 接続、送り、答えの読みを別のスレッドで行い、呼び手は全体の期限(10 秒)で待つ。切れたら「kokeWM did not take the request and answer within …」で、終了コード 3(kokeWM につながらない)。前は期限が読みと書きの 1 回ごとで、connect には効かなかった。
   - kokectl の依存は変えない(試験のための rustix は dev-dependencies で、ADR-007 の依存の検査の外)。
5. **終わりを見張れない子は、すぐ SIGKILL して刈る**(決定 1 に足す。B5-05。波 2)。
   - 起こしたプロセス(サービス、バインドのプログラム)の終わりを見張れないとき(pidfd か源の登録の失敗。fd が尽きたときなど)、前は SIGTERM だけを送って手放し、刈らなかった(次のインスタンスと並んで動きえ、ゾンビが残った)。
   - 今は、すぐにそのプロセスグループに SIGKILL を送り、刈れなければ SIGCHLD で刈る(`Services::reap_unwatched`。ループのスレッドは待たない)。インスタンスは失敗(`start_failed`)として数え、待ちの後に次を起こす。
   - 試験: `app::services::tests` の `a_service_whose_exit_cannot_be_watched_is_killed_and_reaped_before_it_starts_again`、`a_program_whose_exit_cannot_be_watched_is_killed_and_reaped`。
6. **SIGKILL のタイマは、刈ったら外す**(決定 1 の `KILL_AFTER` に足す。B5-08。波 2)。
   - 前は、SIGTERM の後にインスタンスが自分で終わって刈られても、5 秒の SIGKILL のタイマが残った。タイマはサービスと pid だけを見るので、同じ pid を得た次の起動(同じサービス)のグループに SIGKILL を送りえた(5 秒で pid を一周する必要があり、事実上起きない)。今は、刈ったときにタイマを外す(次の起動を始める前に)。試験: `a_reaped_instance_disarms_its_kill`。
   - 決定 1 の終了の文(「終了では … SIGTERM を送る」)のとおり、終了は SIGTERM だけで、SIGKILL も刈り取りもしない(B5-03。下の 12)。
7. **子は、渡す fd のほかを持たない**(決定 3 に、コードが追いつく。B5-07。波 2)。
   - 決定 3 は「子が close-on-exec なしで受ける fd は、fd 3 の自分の端と、渡す待ち受けのソケットだけ」とするが、前のコードは kokeWM の持つ fd を CLOEXEC にするだけで、kokeWM が CLOEXEC なしで継いだ fd(たとえば `flock(1)` のロック)は子に渡った。
   - 起こす子(サービス、バインドのプログラム、`--run`)は、`posix_spawn` の file action で、0–2 と渡す fd のほかの fd をすべて閉じる(`app::launch::close_other_fds`。`/proc/self/fd` を起動の直前に列挙する)。fd の上限より上の fd(開いた後に上限を下げた)は file action で名指せないので、WARN を出して開いたままにする(glibc は起動ごと断り、nix の `add_close` はそれを報告しない)。
   - `posix_spawn_file_actions_addclosefrom_np` の FFI は使わない(kokewm-core に unsafe を置かない。ADR-014 決定 2)。起動の直前に別のスレッドが CLOEXEC なしで開いた fd は子に届きうる(kokeWM のスレッドはそうしない)。
   - 試験: `app::launch::tests` の `a_child_gets_no_fd_the_compositor_did_not_hand_it`、`a_run_client_gets_no_fd_the_compositor_did_not_hand_it`。
8. **X のロックとソケットの引き継ぎは、判定したファイルだけを消す**(決定 4 に足す。B5-10。波 2)。
   - 死んだプロセスのロックと、`connect()` が断られたソケットのファイルは、判定したファイル(ロックは読んだ fd のもの)と inode が同じときだけ消す。判定の後に別の X サーバが置いたものは残し、その番号を飛ばす。前は判定から unlink までにパスを置き換えたファイルを消しえた。
   - lstat から unlink までの短い窓は、どの X サーバの引き継ぎにもあり、残る(決め手は抽象の名前)。試験: `app::xwayland::sockets::tests::leaves_a_lock_put_in_place_of_the_stale_one_it_read`。
9. **systemd の値だけの引用を読む**(決定 5 の import に足す。B10-X1。波 2)。
   - `systemctl --user show-environment` は、シェルが取る文字を持つ値を `KEY=$'value'` と値だけ引用する(systemd の `print_variable`)。前の読みは行全体の引用(`$'KEY=value'`。古い systemd)だけを読み、値だけの引用を文字どおりの値として持ったので、終了の戻しでユーザーのマネージャに `$'…'` を書きえた。今は両方を読む(`app::env_import::user_managers`)。
   - `scripts/u4-session.sh` の戻しのコマンドも、systemd の引用のまま行を渡す(`'…'` で包まない)。試験: `reads_lines_whose_value_systemd_quoted`、e2e の crate の `the_restore_advice_keeps_systemds_quoting`。
10. **見張りは、設定のディレクトリの置き換えも追う**(決定 7 の見張りに足す。B5-09。波 2)。
    - 前は、`config.toml` のディレクトリ(と、ファイルが symlink ならその先のディレクトリ)だけを見たので、ディレクトリごと置き換える(rename、削除と作り直し、dotfile の管理がディレクトリの symlink を付け替える)と、自動の再読込が黙って止まった。
    - 今は、ディレクトリの名前を親のディレクトリでも見て、変化のたびに追い直す。ファイルのリンクは鎖の終わりまで、先がまだなくても追う(dotfile のリンクを checkout の前に張った場合)。親そのものが消えれば見張りは止まる。起動の時にディレクトリがなければ見張りなしで動く(決定 7 のまま)。
    - 試験: `config::watch::tests` の `a_directory_made_again_in_its_place_is_watched`、`a_removed_directory_made_again_is_watched`、`a_linked_directory_pointed_elsewhere_is_followed_there`、`a_link_to_a_file_not_made_yet_is_watched_where_it_points`、`files_beside_the_directory_are_not_changes`、L2 の `app::config::tests::a_configuration_directory_made_again_is_reloaded`。
11. **`outputs.toml` は丸ごとしか現れない**(決定 8 の 3 つ目と 4 つ目の項目を細かくする。B7-04、B7-05。波 2)。
    - 最初の書き込み(`write_first`)は、`create_new` で最終のパスに直接書く代わりに、隣の `outputs.toml.kokewm-first` に丸ごと書いて sync し、hard link で置く。何か(先のない symlink も)がすでにあれば触れない。途中の失敗で壊れたファイルを残さない(前は壊れたファイルが残り、次の起動はそれを読めずに WARN で既定で動いた)。
    - 保存(`save`)は、symlink の鎖を終わりの名前まで追い(先がまだなくても)、その隣に書いて rename する(リンクは残る)。先のディレクトリがないリンクは断り(ディレクトリを作らない)、輪(40 を超える鎖)も断る。前は先のない symlink をリンクごと普通のファイルに置き換えた。
    - 試験: `app::profiles::file::tests` の `the_first_file_appears_only_whole`、`the_first_file_is_not_written_over_a_dangling_symlink`、`a_save_through_a_dangling_symlink_writes_its_target`、`a_save_through_two_dangling_links_writes_the_last_target`、`a_save_through_a_link_into_a_missing_directory_is_refused`、`a_save_through_a_symlink_loop_is_refused`、`a_save_follows_a_chain_of_forty_symlinks`。
12. **決定 1 を変える 2 つは M3 の H4 で**(B5-03、B5-04。ユーザーの決定、2026-10-08。m2-codex-review.md の 10 章)。
    - 終了(SIGTERM だけで、SIGKILL も刈り取りもしない。B5-03)と、起動の終わりの定義(leader の終わりと departure だけで、同じ group に残った子孫を見ない。B5-04)は、M2 では変えない。M3 の H4 で、終了に SIGTERM、grace、SIGKILL、刈り取りを、失敗の後の起動の前にプロセスグループの終わりを足す。
    - 範囲は決めた: プロセスグループを終わらせてから次を起こすのは、「失敗して起こし直す起動」と「Terminate を送った起動」だけ。clean exit(終了コード 0)と `restart = "never"` では、残った group に触れない。H4 で `KILL_AFTER` のタイマを group の条件に替えるなら、上の 6 の「刈ったら外す」を「group が空になったら外す」に替える。

## 追記: M2 の完了の照合(2026-10-08)

マージの前に、決定 1–12 と上の Codex の見直しの追記を、`m2` の 96b6baf(直しの波 3 の後)のコードと照らした。決定とコードの食い違いはない。決定は変えない。

1. **行番号**: `app/supervisor.rs:28-35` は 96b6baf でも同じ。
2. **文の直し**: Codex の見直しの追記の 3 は、決定 9 にない文(「listen の源が落ちるとソケットのファイルを消す」)を決定 9 からの引用の形で書いていた。その場で直した(中身は変えない)。終了でソケットを消すことは `app::ipc` の module doc と `Listening` の Drop のとおりで、追記の 3 の (dev, ino) の規則もそのまま。
3. **Codex の見直しの追記の 1–11 の照合**: IPC の予算(`CONNECTION_BUDGET` は 32 の要求と 64 KiB、`ACCEPT_BUDGET` は 16)、非ブロックの判定、終了で IPC のソケットを Wayland の listener より先に閉じること(`Runtime::close_clients`)、kokectl の 10 秒の期限(`TIMEOUT`。依存は koke-ipc と anyhow のまま、rustix は dev-dependencies)、見張れない子の SIGKILL と刈り取り(`Services::reap_unwatched`)、刈ったときのタイマの外し、子の fd(`app::launch::close_other_fds`)、X のロックとソケットの inode、systemd の値だけの引用(`app::env_import::user_managers`)、ディレクトリの置き換えの見張り(`config::watch`)、`outputs.toml` の最初の書き込み(`.kokewm-first` と hard link)と保存(symlink の鎖。`LINK_LIMIT` 40)は、書いたとおり。挙げた試験はすべてある。追記の 12(決定 1 を変える B5-03 と B5-04)は 96b6baf でも入っていない(終了は SIGTERM だけ。H4 で)。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

ユーザーに回したもの(案は git の外の `target/premerge/adr-status-proposal.md` の A7 と A10)に、ユーザーが推奨どおりに答えた(2026-10-09、「全部すすめで」)。

1. **Codex の見直しの追記の 2 は、追記として受け入れた**: 決定 9 の残ったソケットの判定を改めたこと(非ブロックの connect の `EAGAIN` も使用中)は、新しい ADR にせず、この ADR の追記として承認した。
2. **追記の 12 は、入れるときに新しい ADR にする**: B5-03 と B5-04(決定 1 の終了と、起動の終わりの定義を変える)は、M3 の H4 で入れるときに新しい ADR に書き、この ADR のステータスを「一部置き換え済み(決定 1 → ADR-NNN)」にする(README の規則。m3-plan 5 章の H4)。
3. **補助のコマンドも決定 3 の起こし方にする**: `app::ime_service` の `busctl` と、`app::env_import::user_managers` の `systemctl --user` と `dbus-update-activation-environment` は、今は std の `Command` で、子は kokeWM がブロックした SIGINT、SIGTERM、SIGHUP、SIGCHLD をブロックしたまま走る(決定 3 の「空の信号マスク」と違う。期限で SIGKILL するので影響は小さい。ADR-014 の照合の追記の 4)。M3-0 で `app::launch` の `posix_spawn` に移し、空の信号マスクで起こす(m3-plan 5 章の Z19、ADR-014 の同じ日の追記の 1)。

## 追記: M3-0 の Z12(2026-10-09)

M2 の Codex の見直しの R-03(B10-05 の残り)を、m3-plan の Z12 で閉じた。

1. **スクリプトの後片付けは kokewm の reaper**: `tty-run.sh`、`nested-run.sh`、`u4-session.sh` は、被験体を `kokewm --reap-leftovers <run>/cleanup.txt -- <コマンド>`(kokewm-core の `reap`)の下で動かす。reaper は child subreaper として、kokewm が残した孤児(kokewm より長く生きるクライアント、上限で KILL された kokewm のクライアント)を引き取り、コマンドが終わった後に、刈っていない自分の子だけを、そのときに開いた pidfd で TERM し(子が group を率いていれば、刈っていない子の番号でその group にも)、2 秒後に残ったものに KILL を送る(孫は次の回。4 回まで)。前は、kokewm.log の「started client」の数をプロセスグループとみなして `kill -- -PGID` を送り(スクリプトのセッションの中だけ。B10-05)、同じセッションの中で PID が一巡すると別の group に届きえた。今はログの数を読まず、数の group にも signal しない。start time や nonce の照合では、照合から signal までの再利用の競りが残るので採らなかった(m3-plan 5 章)。cgroup(`cgroup.kill`)は、TTY の kokewm を logind のセッションの scope の外へ出すと seat が取れなくなりうるので採らなかった。
2. **reaper の子も決定 3 の空の信号マスク**: reaper は待つ信号(TERM、INT、HUP、CHLD、USR1)をブロックして `sigwait` で受けるので、コマンドは `posix_spawnp` で空のマスクで起こす(std の `Command` はマスクを引き継ぐ。追記の M2 の完了でのユーザーの決定の 3 と同じ理由)。信号の扱い(無視を含む)、環境、記述子、プロセスグループは reaper のままにし、スクリプトと timeout と kokewm の関係を変えない。受けた TERM、INT、HUP はコマンドに渡し(始めに無視していたものは無視のまま)、USR1 はコマンドのプロセスグループを KILL する(`nested-run.sh` の 2 回目の Ctrl+C)。SIGCHLD を無視した状態で起こされた reaper は、コマンドを起こさずに断る(kernel が子を刈って SIGCHLD を送らないので、終わりを待ち続けるため)。
3. **「started client」の印は残す**: tty_report、e2e、要約がクライアントの起動を数えるのに使う。後片付けには使わない。

## 追記: M3-0 の Z10(2026-10-09)

M3 実装計画の 3 の 34–40、4.6 と、第 1 版の A3、A11、A12 に基づく。決定 6 の置き場の規則は変えず、決める所を 1 つにして、状態、キャッシュ、インストールの置き場を足した。

1. **置き場の唯一の決め手は `app::dirs`**(決定 6 の 1 つ目の項目)。`Dirs { config, state, cache, runtime, layout }` を `app::run` が起動で 1 回だけ決める(`Dirs::resolve`)。前の `app::config::config_dir` と `config::load::default_dir` はここへ移し、`--check-config` も同じ表で設定のディレクトリを決める(A12)。

   | 場所 | 引数 | 引数がないとき |
   |---|---|---|
   | config | `--config-dir` | `$XDG_CONFIG_HOME/kokewm`、なければ `$HOME/.config/kokewm`、どちらもなければなし(今までどおり) |
   | state | `--state-dir` | `--config-dir` があればなし。なければ `$XDG_STATE_HOME/kokewm`、なければ `$HOME/.local/state/kokewm` |
   | cache | `--cache-dir` | state と同じ規則で `$XDG_CACHE_HOME/kokewm`、なければ `$HOME/.cache/kokewm` |
   | data、lib | `--data-dir`、`--lib-dir` | bin の組み込み(ビルド時の `KOKEWM_DATADIR`、`KOKEWM_LIBDIR`)。cargo のビルドではなし |
   | runtime | なし | `$XDG_RUNTIME_DIR`(表示ごとのファイルは `kokewm-<display>/`。M3 の H5 から) |

   - 環境の変数は絶対パスのときだけ使う(今までどおり)。置き場の引数は 5 つとも絶対パスだけを受ける(空と相対は引数の誤り)。前は `--config-dir` の相対を受けていた。場所は子(M3 の H5 のポリシーのホスト)に環境変数で渡し、ログにも出すので、作業ディレクトリによらない形にするため。
   - `--config-dir` だけを渡すと、状態とキャッシュはない。プロセスの中の GPU の試験と自分の設定のセッションが、ユーザーの `~/.local/state` と `~/.cache` に書かないため。
   - 起動の INFO「directories」に、解いた 6 つの場所を出す。Z10 の時点で状態、キャッシュ、データ、lib、runtime を読み書きする所はまだない(M3 の H4、H5、K2)。
2. **インストールの置き場は bin が決める**(A11)。`kokewm/src/main.rs` がビルド時の `KOKEWM_DATADIR` と `KOKEWM_LIBDIR` を `option_env!` で読み(前例は `KOKEWM_BUILD_ID`)、`InstallLayout` として `Command::parse(args, layout)` に渡す。kokewm-core はビルドの環境を読まない(プロセスの中の試験が並べた木を `--data-dir`、`--lib-dir` で渡せる)。どちらかが相対か空なら、そのビルドが通らない(const の評価)。`XDG_DATA_DIRS` は探さない。
3. **本物のセッションも状態とキャッシュの置き場を明示する**(A3)。`u4-session.sh` はユーザーの `--config-dir` に加えて `--state-dir "${XDG_STATE_HOME:-$HOME/.local/state}/kokewm"` と `--cache-dir "${XDG_CACHE_HOME:-$HOME/.cache}/kokewm"` を渡す。`tty-run.sh` のセッションの実行はセッションのディレクトリの `state/` と `cache/`、`nested-run.sh --interactive`(U3、U5)は実行のディレクトリの `state/` と `cache/` を渡す。スクリプトはどれも、この 2 つを作らず、読み書きもしない。スクリプトの試験(e2e の crate の純粋な試験)が、コマンド行の引数と、kokewm がそれを受けることを確かめる。

## 追記: M3-0 の Z19(2026-10-09)

M2 の完了でのユーザーの決定の追記の 3 を、M3-0 の Z19 で入れた(m3-plan 5 章の Z19。ADR-014 の追記 M3-0 の Z19)。決定 3 の起こし方が、補助のコマンドにも当たる。決定とステータスは変えない。

1. **補助のコマンドは `app::launch::helper_command`**: `app::ime_service` の `busctl` と、`app::env_import::user_managers` の `systemctl --user` と `dbus-update-activation-environment` は、`run_helper` で起こす。決定 3 と同じ `posix_spawnp` の属性(空の信号マスク、SIGINT、SIGTERM、SIGPIPE を既定の処理、自分のプロセスグループ、標準の fd のほかは閉じる)に、標準入力の `/dev/null`、標準出力と標準エラーの pipe、期限を足したもの。期限を過ぎた子はグループに SIGKILL を送って刈る。呼んだスレッドが待つ(`busctl` はイベントループの中で 2 つ合わせて 300 ms まで。決定 2 の書き方のまま)。 注(2026-12-03、W8 の組 F の G1c-launch-6、-3。judgment-log 145.9 の J-12000、J-12001): 誤りや期限で子を終えるときは、グループと子自身に SIGKILL を送り、EINTR の `waitpid` で刈る(子は同じセッションの別のグループへ移れるので、グループへの SIGKILL だけでは呼び手が待ち続けえた)。期限をもう過ぎていれば起こさずに `Timeout`、起こしはトランポリンの知らせを期限までだけ待つ(`spawn_program_within`)。
   - `busctl` はサービスの環境だけを受ける(前と同じ)。環境の import のコマンドは kokeWM の環境を受け、標準エラーは DEBUG のログと失敗の理由に入る(前は kokeWM の標準エラーにそのまま出た)。
   - 子は kokeWM がブロックした信号(SIGINT、SIGTERM、SIGHUP、SIGCHLD)をブロックしたまま走らない(前の std の `Command` は親の信号マスクを継いだ)。
   - 試験は ADR-014 の追記 M3-0 の Z19 に挙げた。

## 追記: M3-0 の波 1b(2026-10-09)— ポリシーのホストの終了コード 75

m3-plan の H1–H3(C# だけ。ADR-023)で、C# のポリシーのホストの終了コードに 75 を足した。kokeWM の側(Supervisor)は変えていない。

1. **ホストの終了コードの約束**(m3-plan 4.5 の表。ホストの側): 0 は kokeWM がストリームを閉じた(`ExitClosed`)、1 は接続の失敗かプロトコルの違反、2 は使えるソケットがない、75(EX_TEMPFAIL)はホストが起動し直しを求めた(放した世代が 4 つを超えて生きている、working set が 300 MiB を超えた。ADR-023 決定 11)。75 はメッセージの合間でセッションを終えて返し、ホストの「実行中」の印を消す(ADR-023 決定 8)。定数は `CS/Koke.Policy.Host/PolicyHost.cs` の `PolicyHost.ExitRestart`。
2. **kokeWM の側はまだ M2 のまま**: 決定 1 のとおり、0 でない終了コードはどれも失敗で、Eager のサービスは待って起こし直し、20 秒に 5 回で諦める。75 を失敗に数えず待たずに起こすこと(10 分に 3 回を超えたら失敗に数える)と、kokeWM が閉じていないのに 0 で終わったら失敗に数えること(利用者のコードの `Environment.Exit(0)`)は、M3 の H4 で、汎用の Supervisor のまま `ExitKind::{Clean, Failed, RestartWanted}` と、サービスの spec(`ServiceSpec::exit_policy`)の写像として入れる(m3-plan 4.5、A5)。H4 は決定 1 の終了と起動の終わりも置き換える新しい ADR を書く(上の追記の 12 と、M2 の完了でのユーザーの決定の 2)ので、終了コードの写像もそこに書く。
3. **H4 までの影響**: 75 は数百回のコンパイルの後か、世代を漏らすポリシー(タイマやスレッドを残す)を 5 回保存したときだけで、続けては起きないので、失敗に数えられても GiveUp(20 秒に 5 回)には届かない。M2 のセッションが起こす `Koke.Policy.Default.dll` はソースを組み立てず、75 で終わらない。

## 追記: M3-0 の Z8(2026-10-09)— 子の環境の system bus

m3-plan 5 章の Z8(X5 のスパイク。波 2)で、決定 5 の「ホストから渡すもの」に `DBUS_SYSTEM_BUS_ADDRESS` を足した(`app::launch` の `PASSED_VARS`。L0 `client_env_passes_the_system_bus_address`)。決定とステータスは変えない。

1. **なぜ**: m3-plan 3 の 47(試験と開発の実行は既定のバスを使わない)。明示の system bus を与えられたセッション(e2e の Sandbox。testkit の `Sandbox::env` は既定で Sandbox の system bus を置く)の子が、許可リストで変数を落とされて本物の system bus(`/run/dbus/system_bus_socket`)に落ちないため。
2. **普段のセッションでは変わらない**: ホストに `DBUS_SYSTEM_BUS_ADDRESS` がなければ子にもない(既定の system bus のまま)。ホストにあれば、その値をそのまま渡す。環境の import(決定 5 のセッションの変数)には入れない。

## 追記: M3 の K2 と P1 の見本(2026-10-10)— 既定の写しと portal の見本

M3 実装計画の 3 の 15、16、34–39、4.6、5 章の K2 と P1 に基づく。Z10 の追記の置き場に、インストールしたものの既定をユーザーの木に写す所を足した。決定とステータスは変えない。

1. **写すのはモジュール単位、無いときだけ、一度だけ**(3 の 35)。kokewm-core の `defaults`(L2 の中。thiserror、sha2)の `materialize(skel, dst, module, manifest) -> Result<Outcome, DefaultsError>` が、読むだけの skel(`<data>/skel`)の 1 つの名前(ファイル 1 つかディレクトリ 1 つ)を設定のディレクトリへ写す。
   - `Outcome::Present`: その名前に何かがあれば(普通のファイル、ディレクトリ、壊れたものを含む symlink、FIFO のどれでも。lstat だけで開かない)写さない。symlink の先へは書かず、置き換えない。設定のディレクトリそのものが symlink(dotfiles)なら、その先へ写す。
   - `Outcome::Declined`: record(manifest)に一度写したとあれば、無くても写し直さない(消したのはユーザーの意思。A12)。app は WARN「a default the user removed is not copied again」を起動ごとに 1 回出す。
   - `Outcome::Copied`: 設定のディレクトリ(無ければ作る)の隠しディレクトリ `.<module>.kokewm-<pid>-<n>`(0700、mkdir の EEXIST で次の番号)に丸ごと写し、ファイルごとに fsync して、`renameat2(RENAME_NOREPLACE)` で置き、ディレクトリを fsync する。途中で同じ名前ができていれば(EEXIST の競合。もう 1 つの kokeWM、エディタ)写しを捨てて `Present`。どの失敗でも設定のディレクトリには何も残らない(隠しディレクトリは Drop で消す)。
   - skel に置けるのは普通のファイルとディレクトリだけ。FIFO、ソケット、装置、symlink は `DefaultsError::Unsupported` でモジュールごと断る(lstat で見て、開くときも `O_NOFOLLOW|O_NONBLOCK` と fstat で確かめる。FIFO で止まらない)。写しのモードは原本によらず umask どおり(`/usr/share` の 0444 の原本でも、写しはユーザーが書ける)。
2. **記録(manifest と pristine)は状態のディレクトリの `defaults/`**(3 の 34、36、39)。`manifest.toml`(`format = 1`、`[module."<名前>"]` に `package`(kokewm の版)、`sdk_api`(skel の `skel.toml` の値)、`files`(設定のディレクトリからの相対のパスごとの sha256))と、`pristine/<module>`(写したときの原本の写し。後の三方比較のため)。
   - 順: 写しを作る → pristine を置く → 写しを置く → manifest を書く(隣の一時ファイルに書いて fsync、rename、記録のディレクトリを fsync。2026-10-10 の K2 の見直しで足した)。pristine は置く写しから作り、原本を 2 度読まない。一時ファイルは毎回新しく作り(あるものは開かずに次の名)、失敗で消すのは自分で作ったものだけ(2026-10-10、CP-M3-1a の D4-01 と D4-02)。記録できない写しは作らない(消されたら写し直してしまうため): 状態のディレクトリに書けなければ、設定のディレクトリには何も置かない。写しを置いた後に manifest の保存だけが失敗したときは、写しは残り記録はない(誤りとして WARN)。
   - 読めない manifest(TOML でない、知らない欄、別の format、普通のファイルでない)は誤りで、何も写さない(消したものを写し直さないため)。
   - 三方比較、`kokectl defaults`、pacnew に当たるものは M4 の後(11 章)。
3. **写すのは起動で 1 回、設定を読む前**。`app::run` が置き場を決めた直後に `app::defaults::copy_defaults(dirs, AT_START)` を呼ぶ(`AT_START` は `config.toml`)。写すのは、インストールのデータ(`--data-dir` か組み込み)、設定のディレクトリ、状態のディレクトリ(記録のため)の 3 つがそろったときだけ。cargo のビルド(データなし)と、`--config-dir` だけのセッション(e2e、プロセスの中の試験。状態なし)は何もせず、何も作らない。M2 のスクリプトのセッション(tty-run、u4、nested-run)は `--data-dir` を渡さないので変わらない。写しで設定のディレクトリができるので、新しいアカウントでも設定の監視が始まる(調査 A install 3 の穴)。`policy/` は `[policy] source = "policy"` を使う設定のときだけ写す(3 の 35)。その鍵は H5 で入るので、K2 は `policy/` を `materialize` で写せるところまでで、起動の写しの一覧に足すのは H5。
4. **skel**(リポジトリの `data/skel/`。`scripts/stage.sh` が `<data>/skel` に組む): `skel.toml`(`sdk_api`。モジュールではない)、`config.toml`(全部の行を注釈にした雛形。3 の 37。`#[section]` と `#key = value` の行は既定そのもので、`##` の行は説明と例。例の既定のバインドは付録 A。試験が、注釈を外した設定が `Config::default()` と同じこと、例が読めること、既定のバインドの一覧が `bindings::defaults()` と同じことを確かめる)、`policy/`(`Default.cs` と IDE の `Policy.csproj`。ADR-023 の追記)。
5. **`target/stage`**(3 の 38、6.2、7.0): `scripts/stage.sh [DIR]`(既定 `target/stage`。`target/` の下だけ)が `DIR/usr/share/kokewm/skel`(`data/skel` の写し)と `DIR/usr/lib/kokewm/policy`(`Koke.Policy.Launcher` を `policy-host.sh` と同じ形でネットなしに publish し、`BUILD` に木のビルド ID)を組む。e2e と S7 は `--data-dir DIR/usr/share/kokewm --lib-dir DIR/usr/lib/kokewm` を渡す(使い始めるのは H5 と e2e の段)。`check-cs.sh` の 7) が本物の publish で組み、その Launcher でセッションを回し、IDE の雛形をその lib に向けてビルドする。
6. **portal の見本**(3 の 15–16、P1): `data/kokewm-portals-wlr.conf`(`default=kde`、`org.freedesktop.impl.portal.ScreenCast=wlr`、`org.freedesktop.impl.portal.Screenshot=wlr`。Access は kde のまま)と、xdpw の設定の見本 `data/xdg-desktop-portal-wlr.conf`(`~/.config/xdg-desktop-portal-wlr/kokeWM` に入れる。xdpw は `$XDG_CURRENT_DESKTOP` の名前のファイルを先に読む。ピッカーは wofi の dmenu、slurp は注釈の代わり)。入れるのはユーザーで、エージェントは書かない(決めること 7)。`data/kokewm-portals.conf` は P7 まで `default=kde` のまま。xdpw の e2e(`nested_xdpw_screencast`)は C2 の後。

## 追記: M3 の C1 と T1(2026-10-10)— `CAPTURE` と `TOPLEVEL_LIST`

決定 2 の特権のビットに 2 つ足した(m3-plan 3 の 13、ADR-010 決定 15)。決定 2 の形は変えない。

1. **`ClientCaps::CAPTURE`**(1 << 4): `ext_image_copy_capture_manager_v1`、`ext_output_image_capture_source_manager_v1`、`ext_foreign_toplevel_image_capture_source_manager_v1`。**`ClientCaps::TOPLEVEL_LIST`**(1 << 5): `ext_foreign_toplevel_list_v1`。どちらも `ORDINARY` に入れた(待ち受けのソケットのクライアント、つまり端末や設定のバインドから起動した `grim -T` と、listen のソケットにつなぐ xdpw が取れる)。
2. `ClientCaps::filter` の戻りの型に `Clone` を足した(Smithay の `ImageCopyCaptureState::new_with_filter` が求める。閉包が捕まえるのは `Copy` の `ClientCaps` だけ)。
3. 信頼の境は sandbox に置く(ADR-010 決定 15): security-context のクライアントに 2 つのビットを持たせないのは R4。ServiceChannel の `PORTAL_DIALOG` は P4。
4. 試験(L2): 本物の global の表で、4 つの global がそれぞれのビットを持つクライアントにだけ見え、待ち受けのソケットのクライアントには見えること(`app::client::caps` の `the_capture_globals_and_the_toplevel_list_follow_their_caps`)。

## 追記: M3 の P2(2026-10-10)— `[portal]`、サービスの起動の順、zbus のログ

m3-plan 3 の 17、3 の 47、3 の 51 と 5 章の P2(ADR-024 の草案)で、設定、監督の起動、ログに次を足した。決定は変えない。M3 の完了で確定する。(2026-11-20 に確定した。J-8259)

1. **`config.toml` の `[portal]`**: `mutter = true | false`(Mutter 互換の D-Bus の面を出すか)。書かなければ `None` で、`app::portal` が kokeWM 自身のセッション(TTY)で出し、ネストで出さないと決める。ほかのキーは未知のキーとして断る(決定 2 の読み方のまま)。起動の値だけが効く(再読込では面を出し直さない)。
2. **監督するサービスは D-Bus の面の名前を待つ**(決定 1 の起動の順に足す): 面を出すとき、`Runtime::start_services` は `[[startup]]`、ポリシーのホスト、X の satellite、入力メソッドを、koke-dbus の `Ready`(名前を取り終えた、または取れないと分かった)か 2 秒の早い方まで起こさない(設計書 §6.4: ポータルが活性化される前に名前を取る)。メインは待たない。面を出さないときは今のまま。
3. **セッションバスのアドレス**: app が自分の環境の `DBUS_SESSION_BUS_ADDRESS` を読み、koke-dbus に明示に渡す(3 の 47)。`unix:path=` の 1 つでなければ WARN して使わない(koke-dbus は何も出さずに WARN)。子の環境(決定 5)は変えない。
4. **ログの上限**(決定 11 を広げる。3 の 51): kokewm の `key_cap` に `zbus` を debug までと足した。zbus は trace で読み書きするメッセージを書き、その本体に窓の題や token が出うるため。`KOKEWM_LOG=trace` でも `zbus=trace` でも、zbus の trace の事象と span は出ない(`zbus_logs_no_message_at_any_level`)。koke-dbus 自身のログは題を書かない(名前と数だけ)。

## 追記: M3 の H4(2026-10-10)— 終了コードの写像(ADR-026 へ移した)

m3-plan の H4 で、上の追記(M3-0 の波 1b)の 2 が H4 に回した kokeWM の側(`ExitKind::{Clean, Failed, RestartWanted}`、`ServiceSpec::exit` と `ProcessEnd`、ポリシーのホストの `host_exit`)を入れ、決定 1 の「失敗」の定義に足した。同じ日の H4 の残りで、決定 1 の終了(B5-03)と起動の終わり(B5-04)を置き換える ADR-026 を書き、この追記の中身(写像、`RestartWanted` の規則、試験)はその決定 3 と 5 へ移した。正は ADR-026。

## 追記: M3 の R5(2026-10-10)— ORDINARY の VK

決定 2 の「IM と VK は、kokeWM が自分の接続で起こした `[ime]` のコマンドだけが持つ」を改める: `ClientCaps::ORDINARY` に `VIRTUAL_KEYBOARD` を足し、listen のソケットのクライアントも `zwp_virtual_keyboard_manager_v1` を見て bind できる(m3-plan 3 の 41 の wtype の keymap。端末から起こす打鍵の道具のため)。`INPUT_METHOD` は今までどおり `[ime]` のコマンドだけが持ち、その VK だけが IM の VK として読まれる(ADR-017 の追記 M3 の R5)。sandbox のクライアントに VK を見せないのは R4(security-context)の caps で決める。キャプチャの global(m3-plan 3 の 13、J-064)と同じく、信頼の境は sandbox に置く: 同じ uid の sandbox でないクライアントは、VK がなくても他のクライアントに入力を届けうる(X の窓、端末)。

## 追記: M3 の R4 と P4(2026-10-10)— security-context、`PORTAL_DIALOG`、`[power] logind`

決定 2 の特権のビットを広げ、sandbox のクライアントの扱いを決めた(m3-plan 3 の 13、5 章の R4 と P4、ADR-010 決定 15、J-064)。決定 2 の形は変えない。

1. **`ClientCaps` を u16 にして 2 つ足した**: `SECURITY_CONTEXT`(1 << 6。`wp_security_context_manager_v1`。`ORDINARY` に入れた。flatpak のような sandbox の launcher は listen のソケットのクライアント)と `PORTAL_DIALOG`(1 << 7。どの global も開かない印。ServiceChannel の接続(ADR-024 決定 10)だけが `ORDINARY` と一緒に持つ。窓に何をするかは後で決める)。
2. **security-context のクライアントは特権を持たない**(`ClientCaps::SANDBOXED` = 空): launcher が作った listen のソケット(`KC/app/security_context.rs`。Smithay の `SecurityContextState` と `SecurityContextListenerSource`)につないだクライアントは、キャプチャの 3 つの global、`ext_foreign_toplevel_list_v1`、session-lock、2 つの data-control、VK、IM、security-context の manager 自身(Smithay が filter にそれを求める)のどれも見ない。R5 の追記の「sandbox のクライアントに VK を見せない」をこれで満たす。`ClientState` は sandbox の engine、app id、instance id を持ち(`ClientSandbox`)、D-Bus の面が窓の `sandboxed-app-id` に出す(ADR-024 決定 9)。layer-shell、xdg-foreign、activation などの特権でない global は見える(今は `ClientCaps` の外。m3-plan の R4 の範囲はキャプチャと一覧)。
3. **listen のソケットの寿命**: dispatch の中で作られた context はループが受け取り(`State::take_security_contexts`。`Runtime::process_deferred` とフィクスチャの pump)、calloop の源として受け付ける。launcher が close の fd を閉じると源が外れ、それ以降のクライアントは受け付けない。それまでにつないだクライアントは残る。sandbox のクライアントは `--exit-when-clients-exit` でクライアントに数え、終了で閉じる。
4. **sandbox のクライアントの shortcuts の inhibitor は有効にしない**(M2 の申し送り。ADR-017 の追記 M3 の R4): global は Smithay のもので filter がなく隠せないので、作られても `active` にせず、緊急の組の切り替えでも有効にしない。
5. **`[power] logind = true | false`**(ADR-024 決定 12): logind の delay inhibitor を持ち、眠る前に出力を切るか。書かなければ `None` で、kokeWM 自身のセッション(TTY)で持ち、ネストと headless で持たない。アドレスは app の環境の `DBUS_SYSTEM_BUS_ADDRESS` だけ(3 の 47。なければ WARN で持たない)。起動の値だけが効く。skel の `config.toml` には説明の行だけを足した(既定が `None` なので、注釈の設定の行にはしない)。
6. **試験**: L0(`ClientCaps` の名前と、`SANDBOXED` がどのビットも持たないこと)、L2(`KC/app/security_context/tests.rs`: sandbox のクライアントに特権の global が 1 つも見えず、launcher には見える。close の後は新しいクライアントを受け付けず、前のクライアントは残る。inhibitor は有効にならず Mod+Q は kokeWM のまま。窓の `sandboxed-app-id`)、設定の表(`logind`)。赤の記録は git の外の `target/m3/wave3b/red/R4-*`。

## 追記: M3 の H5(2026-10-10)— `[policy]`、サービスごとの変数、記録の錠

m3-plan の H5(3 の 32、4.5)と CP-M3-1a の D4-02 の錠(`docs/design/cp-m3-1a-review.md` の 5 章)。決定 3、6、7 と、上の追記 M3 の K2 の範囲を広げる。ポリシーのホストの側は ADR-023 の追記 M3 の H5。

1. **`config.toml` の `[policy]`**(決定 7 の読み方のまま。知らないキーは断る): `source = "policy" | "builtin" | "none"`(`config::PolicySource::{Directory, Builtin, Off}`)、`watch = true | false`(既定 true)、`notify = true | false`(既定 false。m3-plan の決めること 9)、`host`(M2 のまま。書けば実行ファイルだけを替える)。`source` を書かなければビルドが決める: インストールした kokeWM(ライブラリのディレクトリがある)か、`host` を書いた設定(M2 の設定と e2e)は `"policy"`、それ以外(cargo のビルド)は `"none"`(A12)。起動の値だけが効く(再読込ではホストを起こし直さない。決定 1 のまま)。skel の `config.toml` に注釈の `[policy]` を足した(`#watch`、`#notify` と、`source` と `host` の例)。
2. **ポリシーのホストの決め手は `KC/app/policy_host.rs`**(`policy_host(&PolicyConfig, &Dirs, display) -> Result<Option<PolicyHost>, PolicyHostError>`。純粋): 実行ファイル(`host`、なければ `<lib>/policy/Koke.Policy.Launcher.dll` を `env DOTNET_EnableDiagnostics=0 dotnet` で。どちらもなければ `NoHost` を WARN して FloatingPolicy だけ)と、ホストに渡す変数。`KOKE_POLICY_STATUS` は表示ごとの `$XDG_RUNTIME_DIR/kokewm-<表示>/policy-status.json`(`builtin` でも)。`"policy"` で設定、状態、キャッシュのディレクトリがすべてあるときだけ、`KOKE_POLICY_SOURCE`(`<config>/policy`)、`KOKE_POLICY_STATE`(`<state>/policy`)、`KOKE_POLICY_CACHE`(`<cache>/policy`)、`KOKE_POLICY_WATCH`、`KOKE_POLICY_NOTIFY`(`1` か `0`)を渡す。`--config-dir` だけのセッション(試験、自分のセッション)は状態とキャッシュがないので、ソースを渡さず(INFO を 1 行)、ホストは組み込みの既定で動き、ユーザーの木に何も書かない(3 の 32 の最後の項)。
3. **サービスごとの変数**(決定 3 の `ServiceLink::Channel { env }` を広げる。m3-plan 3 の 32 の「`ServiceLink::Channel` を広げる」): `ServiceSpec::vars` が、サービスの環境(決定 5 の許可リストの子の環境)の上に、その起動にだけ足す変数。ポリシーのホストの場所はこれで渡す。ほかのサービスとバインドのプログラムは見ない(`KC/app/services/tests.rs` の `a_service_is_told_its_own_variables`)。`KOKE_POLICY_*` は許可リストにないので、kokeWM の環境の値が子に漏れることもない。
4. **`policy/` の写し**(上の追記 M3 の K2 の 2 の「`policy/` は H5」): ソースを組み立てるホストを起こす前に、`Runtime::policy_host_service` が `app::defaults::copy_defaults(dirs, &["policy"])` で skel の `policy/`(既定のポリシーと IDE の雛形)を写す。規則は K2 のまま(無いときだけ、一度だけ。消した `policy/` は写し直さない)。試験 `app::defaults::tests::an_installed_session_copies_the_policy_source_once`。
5. **記録の錠**(CP-M3-1a の D4-02): `defaults::Manifest::open` は、記録のディレクトリ(なければ作る)の `.lock` を `O_NOFOLLOW` で開いて `flock` し、取ってから `manifest.toml` を読む。`Manifest` を落とすまで持つ。ほかの kokeWM が持っていれば 10 ms ごとに 200 回まで試し(約 2 秒)、取れなければ写さない(誤り)。`copy_defaults` は呼ぶたびに開き直すので、起動の `config.toml` と後の `policy/` の間にほかの kokeWM が書いた記録も読み直す。同じ状態のディレクトリの 2 つの kokeWM が、互いの pristine と manifest の更新を失わない。試験 `defaults::tests::a_second_record_waits_for_the_first_and_reads_its_copy`(赤: 錠の前は 2 つ目がすぐ開いた)。`a_read_only_record_fails_and_copies_nothing` は、錠を作れない読むだけの記録が開けないことも受ける形にした。
6. **IPC の答え**: `kokectl policy restart` は、ポリシーのプロセスがなければ `not_found`「kokeWM runs no policy process to restart (see [policy] source and host)」。

## 追記: M3 の C4(2026-10-10)— `debug capture` とキャプチャの INFO

ADR-010 決定 15、17 の代わり(画面の「キャプチャ中」の印は M6)を入れた(ADR-010 の追記 M3 の C3 と C4 の 8)。決定は変えない。

1. **IPC**: `{"request":"debug_capture"}`(kokectl の `debug capture`)は `reply::Captures { sessions, buffer_bytes }` を答える。セッションはクライアントの pid と exe を持ち、題は持たない(決定 11、m3-plan 3 の 51)。`reply::GpuTime::Measured` に `capture_ns` を足した(`#[serde(default)]`。古い kokeWM の答えも読める。契約の版は変えない)。
2. **ログ**: キャプチャのセッションの始めと終わりの INFO(`capture session started` / `ended`)は、セッションの番号、pid、exe、源の種類、シンクだけを書く。

## 追記: M3 の P7 と P6b、P4 の残り(2026-10-10)— `XDG_SESSION_TYPE`、portal の起動し直し、portal の見本、`PORTAL_DIALOG` の窓

1. **子の環境と import する環境に `XDG_SESSION_TYPE=wayland`**(m3-plan P7、3 の 14): `SESSION_VARS` と `SESSION_KEYS`(`KC/app/launch.rs`)に足した。ホストの値(TTY の `tty`)は渡らない。xdp-gnome はこれがないと表示を持たず ScreenCast、Screenshot、Access を出さない(X5 の判定の 1)。決定 3 の子の環境の表と、M2 の D9 の import の表が 1 行増える。
2. **import した kokeWM は、面の `Ready` で portal を止める**(P7、ADR-024 決定 19): `ActivationEnv::stop_units`(`UserManagers` は `systemctl --user --no-block stop …`。補助のコマンドの起こし方は Z19 のまま)と `Imported::restart_portals`。止めるのは `xdg-desktop-portal-gnome.service` と `xdg-desktop-portal.service` で、次の要求がこの環境で両方を起こす。止められなければ WARN。ネストと headless は import しないので止めない。
3. **portal の見本** `data/kokewm-portals.conf`(K2 と P1 の見本の追記の 6 を改める): `default=kde` に ScreenCast と Screenshot の gnome を足した(Access は kde のまま)。xdpw の見本(`kokewm-portals-wlr.conf`)は戻り道として残す。入れるのはユーザー(決めること 7)。(2026-12-10 の注: 両方の見本が `org.freedesktop.impl.portal.Inhibit=gtk` も持つ。judgment-log 150 章の J-12540、ADR-024 の M8 の普段使いの追記の 4 の注)
4. **`PORTAL_DIALOG` の窓は上に保つ**(R4 と P4 の追記の 1 の「窓に何をするかは後で決める」を決めた。ADR-024 決定 18): その接続の窓は `ClientFacts::above` を持ち、積み重ねがその家族を他の窓の前に保つ。印の特権はこれだけで、global は増えない(ServiceChannel が呼び手を見ないことの見直しは、`PORTAL_DIALOG` が global の特権を持つときに残す)。
5. **`[portal] mutter` は ScreenSaver も切り替える**(P6b、ADR-024 決定 17): `Faces::all()` に `Screenshot` と `ScreenSaver` が入った。 注(2026-11-25、M8 の普段使い。judgment-log 138 の J-10313、J-10343): `PowerManagement`(`org.freedesktop.PowerManagement` の `Inhibit`)も `Face::ALL` に入り、この切り替えに入る。

## 追記: CP-M3-1b の E2(2026-10-10)— security-context の listen の fd、ServiceChannel の caps

CP-M3-1b の見直し(記録 `docs/design/cp-m3-1b-review.md`。判断は `docs/design/judgment-log.md` の 18 章の J-577–J-589)の E2-1(critical)と E2-2(minor)の直し。上の追記 M3 の R4 と P4 の 1 と 3 を改める。

1. **listen の fd を確かめる**(E2-1): 普通のクライアントはみな `SECURITY_CONTEXT` を持つので、listen していない fd(pipe、つながったソケット、listen していないソケット)を `create_listener` に渡せ、それが読めるようになると `accept` の誤りがループに上がってセッションを終えた。
   - Smithay の patch 12(ADR-002 の追記 CP-M3-1b の patch 12): `create_listener` で、Unix の stream のソケットで listen していなければプロトコルの `invalid_listen_fd`(launcher は切られる)。
   - kokeWM の `KC/app/security_context.rs` の `SandboxListener`(ループが受け持つ sandbox の listen の源。Smithay の `SecurityContextListenerSource` を包む): 源の誤り(確かめた後の `accept` の `EMFILE` など)はその context だけを終える(WARN と `PostAction::Remove`。つないだクライアントは残る)。受け付けるものなしの目覚めが 16 回続けば(launcher が listen のソケットを `shutdown` すると、Linux では読めるのに `accept` が `EAGAIN` を返し続け、Level のループが空回りする)同じく終える。どちらもループの誤りにしない。台帳 `app.sandbox_listeners`(ADR-005 の追記 CP-M3-1b の E2)が受け持つ間を数える。
   - close の fd: プロトコルは hangup を知らせる fd とだけ言い、確かめる誤りの番号もない。ループが見張れない fd(epoll が断る通常のファイルなど)は源を足せず WARN で捨てる(前から。listen の fd も epoll から外れる)。Smithay は close の fd が読めるようになったときも context を閉じる(hangup だけでない)。launcher が自分の context を閉じるだけなので、そのままにした。
2. **ServiceChannel の接続は `PORTAL_DIALOG` だけを持つ**(E2-2。上の追記の 1 の「`ORDINARY` と一緒に持つ」を改める。ADR-024 の追記 CP-M3-1b の E2): ServiceChannel は呼び手を確かめられない(xdp-gnome は名前を持つ前に開く。ADR-024 決定 10、J-416)ので、渡す接続から特権を外した。xdp-gnome のダイアログは普通の GTK の窓で、窓の一覧と画面は D-Bus(Introspect、ScreenCast)で得る。キャプチャ、toplevel の一覧、data-control、session-lock、VK、security-context の manager は見えない。特権のない global(xdg-shell、xdg-foreign など)は見える。
3. **試験**: L2 の `KC/app/security_context/tests.rs` の `a_listen_fd_that_is_not_a_listening_socket_is_refused`、`a_listening_socket_its_launcher_shut_down_is_no_longer_served`、`a_listener_that_fails_ends_its_context_and_not_the_loop`(偽の源の `EMFILE` で、ループは続き源だけが外れる)、`a_closed_context_serves_no_new_client` に台帳の数え。`KC/app/portal/tests.rs` の `a_service_connection_is_a_client_with_the_portal_dialogs_caps`(特権の global が 1 つも見えず、caps は `PORTAL_DIALOG` だけ)。赤は git の外の `target/m3/cp1b-fix/red/E2-1/`、`E2-2/`。

## 追記: M4 の波 2 の G7 と G8(2026-10-10)— 試用中の印の置き場、隠した旗、`kokectl effects`

1. **置き場**: 試用中の印は state のディレクトリの `trial/`(`0700`。ADR-027 決定 13)。`--config-dir` だけを渡したセッション(試験)は state がないので、印を書かず、重い効果も動かない(J-654。INFO を 1 行)。
2. **隠した旗** `--debug-no-trial-markers`: 印を読みも書きもせず、重い効果を動かす(試験の迂回)。値を取らず、使い方の文には出さない(`HIDDEN_SWITCHES`。試験 `usage_names_every_flag` が出ないことを見る)。セッションだけの旗で、`--tty-check` では断る。
3. **ビルドの ID**: bin が `LaunchConfig::set_build_id(KOKEWM_BUILD_ID か unknown)` で渡す(ADR-027 の追記 M4 の波 2 の 7)。
4. **`kokectl effects status`** と **`kokectl effects reset [EFFECT]`**(koke-ipc の `EffectsStatus`、`EffectsReset { effect }`、答え `reply::Effects`): 印の持ち方(`on`(ビルドの ID と)、`bypassed`、`off`(理由と))、重い効果ごとの試用の状態(`untried`、`trying`、`proven`、`quarantined`)と予算で戻した種類、予算の窓。reset は今のビルドの隔離と予算の戻しを外して、その後の状態を答える。知らない名前は `not_found`(終了コード 1)。
5. **`kokectl debug frames`**: M4 の種類(snapshot、layer、mip-gen、post)を、記録したフレームがあるときだけ行と列で出し、予算で戻した効果を最後に 1 行で出す。koke-ipc の `GpuTime::Measured` と `Frames` に欄を足した(足し算。`PROTOCOL_VERSION` は 1 のまま)。
   - 注(2026-11-24、M8 の普段使い。judgment-log 133 の J-10001、J-10002): `GpuTime::Measured` の終わりに `blur_ns`(デコレーションのガラスのぼかしのパス。koke-render の `PassTimes::blur`)。ぼかしのパスを回したフレームだけが持ち、持っているぼかしを描いただけのフレームと古い kokeWM の答えは欄なしで `None`。足した欄だけで、`PROTOCOL_VERSION` は 1 のまま。kokectl は M4 の種類と同じく、回したフレームがあるときだけ `blur` の行(回したフレームの数を添える)とフレームの行の列で出し、合計に入れる。命令の表と man の `debug frames` の行に「the decorations' blur among them」。
   - 注(2026-11-28、M8 の普段使いの主のスレッドの CPU の P3。judgment-log 146.3 の J-11836、J-11837): `OutputFrames` の終わりに `counts`(`reply::OutputCounts`: `output_id`、`iterations`、`asks`(`reply::Asks`: `damaged` と原因ごとの `commit`、`destroyed`、`scene`、`moved`、`cursor`、`scanout`、`rebuilt`、`debug_scene`、それに `animating`、`callbacks`)、`attempts`(`reply::Attempts`: `submitted`、`skipped`、`captured`、`failed`)、`wl_outputs`)。数えるバックエンドの出力だけが持ち(`skip_serializing_if`)、`asks` と `attempts` の欄は 0 も書く(形を変えない)。数は出力をバックエンドが取り込んでからの累計で、`output_id` はその kokeWM の回の出力の番号(使い回さない)。同じ番号の 2 つの読みを引けば間が分かり、番号が変われば別の出力の始まり。`wl_outputs` は答えの時に生きている数(累計でない)。足した欄だけで、`PROTOCOL_VERSION` は 1 のまま。互換は両向き: 新しい kokectl と古い kokeWM は欄なしで `None`(`serde(default)`)、行を出さない。古い kokectl と新しい kokeWM は、koke-ipc が `deny_unknown_fields` を使わないので欄を読み捨てる(試験 `counts_are_left_out_without_them_and_readers_skip_what_they_do_not_know` が、前の `OutputFrames` の写しで新しい答えを読む)。kokectl は出力の見出しの次に 1 行(`  output N: damage in D of I iterations (commit n, …); animation asks A, frame-callback asks F; T attempts: n submitted, …; W wl_outputs bound`。0 の原因と頼みと結果は書かず、`0 attempts` は書く。原因の順は固定)。命令の表と man の `debug frames` の行に「how often each output was asked to draw and what its attempts ended in」(man は手で直した。試験が表と照らす)。

## 追記: M4 の E10(2026-10-11。M4 の波 3 の作業者 2)— `[effects]` の最初の表

1. **`[effects]`**(ADR-027 決定 10 の続く効果の置き場。`config::effects`): 最初の表は `[effects.snap_preview]`: `color`、`border`(`"#RRGGBB"` か `"#RRGGBBAA"`。WF と同じく premultiplied でない)と `border_width`(論理の px、0〜64。0 は縁なし)。既定は WF の move の `preview_base_color`、`preview_base_border`、`preview_border_width`(`#8080FF80`、`#404080CC`、3)。ほかの効果(影、デコレーションの色、wobbly の値など)は、作る作業が同じ表に足す。知らないキーは、ほかの表と同じく問題(設定を使わない)。
2. **読み直し**: 予告は出たときの値を持ち、読み直しの後はポインタの次の動きで新しい値になる(予告の要素の `Id` が変わり、描き直される)。
3. **雛形**: `data/skel/config.toml` に注釈の既定を足した(雛形の試験が既定と照らす)。

## 追記: M4 の波 3 の E(2026-10-11)— `[animations]` と fast-switcher のバインド

- **`[animations]`**(ADR-027 の追記「M4 の波 3 の E」の 2): 節に `[animations]` を足した(`config/animations.rs`)。キーは `open`、`close`、`minimize`、`group_switch`(`"none"` か `{ effect, duration_ms, curve }`)と `layer_fade`、`startup`(`"none"` か `{ duration_ms, curve }`)。`duration_ms` は 0–10000、`curve` は `"linear"`、`"circle"`、`"sigmoid"`。既定は WF の値。読み直しは遷移の既定と overlay の fade を変え、起動の fade は最初のフレームの前の設定だけが効く。既定の写し(`data/skel/config.toml`)にも注釈の形で足した。
- **バインドの動作**: `"fast-switcher"` と `"fast-switcher-backward"`(m4-plan E14)。既定は `"Alt+Escape"` と `"Alt+Shift+Escape"` で、ホストが持つキー(Mod が Alt のネストの Alt+Escape)と、先の既定と重なるキー(Mod が Alt のときの locker の Mod+Shift+Escape)では何も言わずに入れない(譲る既定。`bindings::yielding_defaults`。ほかの既定の断りは今のまま WARN)。

## 追記: M4 の E5(2026-10-14。M4 の波 4 の作業者 1)— `[effects.wobbly]`

- **`[effects.wobbly]`**(ADR-027 の追記「M4 の波 4 の E3 と E5」の 4): `enabled`(真偽。偽なら窓は揺れずに動く)、`friction`、`spring_k`(どちらも (0, 50]。koke-anim の `WobblyParams` の範囲)。既定は WF の wobbly(on、3.0、8.0)。WF の `grid_resolution` はキーにしない(描く網の細かさ。kokeWM は自分の格子で描く)。読み直しは次の掴みから効き、揺れている窓は続く。`data/skel/config.toml` に注釈で足した。e2e の静かなセッション(`still_animations!`)は `enabled = false`。

## 追記: M4 の波 4 の E9、E13(2026-10-14)— expo と switcher のバインド

- **バインドの動作**: `"expo"`(m4-plan E9)、`"switcher"` と `"switcher-backward"`(E13)。既定は `"Mod+E" = "expo"`(WF の Super+E を Mod で。ふつうの既定)と、譲る既定の `"Alt+Tab" = "switcher"`、`"Alt+Shift+Tab" = "switcher-backward"`(ホストが Alt+Tab を持つネストでは何も言わずに入れない)。Config の層なので、ポリシーの同じキーの宣言(FloatingPolicy と C# の既定のポリシーの Alt+Tab の巡回)は断る(m4-plan 12 の 8: 作ったら config.toml のバインドが先。ADR-027 決定 9)。`"Alt+Tab" = "none"` と `"Alt+Shift+Tab" = "none"` でポリシーの巡回に返せる。
- **断りの記録**: ポリシーの宣言の断りのうち、ユーザーが設定していない既定のバインドがキーを持つもの(上の Alt+Tab)は INFO(「a default binding takes the keys of the policy's」)で、ほかは今のまま WARN(ユーザーが設定したキー、緊急の組、IM のキー)。ポリシーのプロセスには今のまま `BindingsRefused`(理由 Configured)で知らせ、「the policy declared its key bindings」の `refused=` も数える。
- **雛形**: `data/skel/config.toml` の既定の一覧と動作の名に足した(雛形の試験が既定と照らす)。
- **switcher が動けない間**(追記 2026-10-14、M4 の波 5 の GATE。ADR-027 の追記「M4 の波 5 の GATE」の 3): 譲る既定の Alt+Tab と Alt+Shift+Tab は、switcher が重い効果の門で動けない間(予算が戻した、隔離、試用中の印が切れている。`--config-dir` だけのセッションも)は宣言しない。門が変われば Config の層とポリシーの宣言を当て直し、ポリシーの Alt+Tab の巡回が通る(ポリシーのプロセスには新しい断りの組を知らせる)。設定で結んだ `"switcher"` の鍵は設定のまま(押しても開かず WARN を 1 回)。

## 追記: M4 の波 4 の作業者 LT(2026-10-14)— `[effects]` の cube、annotate、zoom、fisheye と効果のバインド

- **`[effects.cube]`**(`zoom` −1.5–10(開いた cube がさらに下がる距離、出力の高さの半分が単位。J-1188)、`light`、`opening`(`[animations]` と同じ `duration_ms` と `curve` の表)、`speed_spin_horiz` と `speed_spin_vert`(論理の 1 px あたりの rad、0.0001–1)、`speed_zoom`(ホイールの 1 ノッチ、0.001–1)、`background`。既定は WF の 0.1、true、350 ms circle、0.02、0.02、0.07、`#1A1A1AFF`)。cube の鍵(Alt+Ctrl+左ボタン)は固定(J-1195)。
- **`[effects.annotate]`**(`color`、`line_width` 0.5–64。既定は WF の `#FF0000FF`、3)、**`[effects.zoom]`**(`speed` 0.001–1、`smoothing_ms` 0–10000(WF の circle)、`nearest`。既定は WF の 0.01、300、nearest)、**`[effects.fisheye]`**(`radius` 1–10000 論理 px、`zoom` 1–50。既定は WF の 450、7)を足した(`config/effects.rs`。ADR-027 の追記「M4 の波 4 の作業者 LT」)。
- **バインドの動作**: `"wrot-reset"`(全部の窓を真っすぐに)、`"wrot-reset-one"`(フォーカスの窓)、`"annotate-clear"`(ポインタの出力の線を消す)、`"fisheye-toggle"`。既定は `"Ctrl+Super+R" = "wrot-reset"`、`"Alt+Super+C" = "annotate-clear"`、`"Ctrl+Super+F" = "fisheye-toggle"`。WF の Super+R(1 つを戻す)は既定の Mod+R(launcher)と同じ鍵なので既定にしない(J-1167)。ポインタのバインド(Ctrl+Super+右で回す、Alt+Super+左で描く、Super とホイールで zoom)は Mod+ドラッグと同じく固定(J-1170)。`data/skel/config.toml` の例も改めた。

## 追記: M5a の波 4 の X2(2026-10-16)— `kokectl output test`

ADR-019 の追記「M5a の波 4 の X2」の 5。決定は変えない(要求を 1 つ足す。互換の変更で `PROTOCOL_VERSION` は 1 のまま)。

- **要求** `{"request": "output_test", "changes": [{"output": "DP-2", "enabled": null, "mode": {"width": 3840, "height": 2160, "refresh_mhz": 144000}, "hdr": true}, …]}`(`Request::OutputTest { changes: Vec<OutputTestChange> }`。後の変更が勝つ。KMS に断られて消えたままの head は、変更と同じく消したまま。mode は `outputs.toml` と同じ選び: 0.5 Hz 以内で最も近い refresh、なければその大きさの最も速いもの)。保存しない。
- **答え**: 通れば `TestedOutputs { outputs: [{ name, mode, hdr, format, modifier }] }`(点ける順)。KMS か規則の断り、HDR を出せない head への `hdr`(変更の色の段の断りと同じ)は `refused`、知らない出力は `not_found`、停止中は `refused`(the session is paused)、TEST できない(読めない、組めない、準備できない)は `failed`、KMS を駆動しないバックエンド(ネスト、headless)は `unsupported`。
- **kokectl**: `kokectl output test [NAME=SETTING[,SETTING…] …]`、SETTING は `off`、`on`、`hdr`、`sdr`、`WIDTHxHEIGHT[@HZ]`(種類ごとに 1 つ)。通れば「the configuration passes its TEST (nothing was applied)」と出力ごとに `NAME: MODE HDR|SDR FOURCC:MODIFIER`。`tty-run.sh` の S9-3 の `s9.sh config` が引数なしで呼ぶ(名の照らし `tty_report::names` の `output test` は書かれた)。


## 追記: M5a の波 4 の作業者 LEF(2026-10-16)— `[scanout]` と `[cursor] plane`

- **`[scanout]`**(`direct`、`overlay`。真偽、既定は真)と **`[cursor]` の `plane`**(真偽、既定は真。今の theme と size の節に足した。J-1335)を足した(`config/mod.rs` の `ScanoutConfig`、`CursorConfig::plane`。m5a-plan 3 の 4、ADR-028 決定 1 の注)。`direct = false` はどのプレーンにもクライアントのバッファを出さず、`overlay = false` は overlay のプレーンだけを止め、`plane = false` はカーソルをいつも合成する。型の違いと知らない鍵は今の規則で鍵の道ごとに断る(`scanout.direct`、`cursor.plane` など)。
- **再読込**: 面の方針は各フレームで今の設定を読む(`app::output_planes::plane_settings`)ので、`config_applied` に口はなく、次のフレームから効く。`[cursor]` の `plane` だけの変化はテーマと大きさを読み直さない(`cursor_config_changed` は導いたテーマの設定を比べる)。TTY の 1 行の結線は M5a の波 4 の `app/tty.rs` の持ち主に渡した(judgment-log J-2163)。
- 同じ M5a の V3 が足した `[vrr]`(`cursor_max_interval_ms`)と `[[vrr.rule]]` は ADR-028 の追記「M5a の波 3 の V3」に書いてある。

## 追記: M5b の波 1 の作業者 K6W6(2026-10-16)— HDR のピークと最小の上書き

m5b-plan 3 の 28、W6、ADR-029 決定 33。決定は変えない(互換の変更で `PROTOCOL_VERSION` は 1 のまま)。

- **`outputs.toml`**: `[[output]]` に `peak`(80–10000 cd/m²)と `min`(0–5 cd/m²。HDR_OUTPUT_METADATA の最小が運べる 6.5535 の内)を足した。HDR10 のときのディスプレイのピークと最小で、EDID の値より先に使う(SDR の間は保つだけ)。範囲の外、NaN、無限は `EntryProblem::Peak` / `Min` でそのファイルを断る(今の規則)。`--save` と最初のファイルは書いた欄だけを書く。
- **要求** `output_hdr` に `peak` と `min`(省けば今のものを保つ。`sdr_white` と同じ)。範囲の外は何も求めずに `refused` と範囲。
- **kokectl**: `output NAME hdr on|off [--sdr-white N] [--peak N] [--min N] [--save]`(`--FLAG=N` も。`--min` は 0 を受ける)。`off` とともに渡せば次の HDR のために保つ。
- 当て方(`app::tty::color::choose`)は ADR-008 の Codex の追記 2 の clamp のまま: フレームの平均と最小はピーク以下。

## 追記: M5b の波 2 の作業者 H1Q4(2026-10-16)— HDR の切り替えの使い勝手と出力の色の表示

m5b-plan H1a と Q4、ADR-029 決定 34、35。決定は変えない(足す要求だけの互換の変更で `PROTOCOL_VERSION` は 1 のまま)。判断は judgment-log 45.6。

- **`outputs.toml`**: `[[output]]` に `hdr_mode`(`mode` と同じ書き方)を足した。HDR の間のモードで、省けば `mode`(または好みのモード)で、それが `config.toml` の `hdr_max_refresh_hz` を越えるなら同じ解像度で上限以下の一番速い refresh(`output_config::hdr_modes`)。`mode` は SDR の間のモードのままなので、`hdr off` は `hdr on` の前のモードに戻る。`--save` は `hdr` を保存し、選んだ HDR のモードは書かない(次の起動で規則から選び直す)。
- **要求** `output_hdr_toggle { output, sdr_white?, peak?, min?, save }`: `outputs` が言う色(`IpcTarget::output_color`)の逆を `output_hdr` として求める。出力が見えなければ `not_found`。`output_color { output }`: 出力が color-management-v1 のクライアントに広告している記述(`reply::OutputColor`: tf、名前と xy の primaries、輝度、target の primaries と輝度、max_cll、max_fall)。
- **kokectl**: `output NAME hdr on|off|toggle [--sdr-white N] [--peak N] [--min N] [--save]`、`output NAME color`。キーのバインドはポリシーが今の spawn の道で `kokectl output DP-2 hdr toggle` を呼ぶ(契約の面を足さない。m5b-plan 4.9)。

## 追記: M5b の波 1 の Q1(2026-10-16)— 色のプロトコルは特権でない

ADR-029 決定 20(m5b-plan 3 の 12)。決定は変えない(`ClientCaps` に cap を足さない)。

- `wp_color_manager_v1`(v3。`protocols::color_management`、global は `app::globals::color`)は cap で絞らず、listen のソケットのクライアントにも sandbox のクライアント(`ClientCaps::SANDBOXED`)にも同じに出す。広告は bind した版で決まり(m5b-tables 1.2)、クライアントの cap では変えない。出力と surface の色の性質は特権の情報でなく、Flatpak の Chromium や Steam が HDR を使えるように。
- 試験(L2): `app::globals::color::tests::every_client_sees_the_color_manager_sandboxed_or_not`(`SANDBOXED`、`NONE`、`ORDINARY` のどれも v3 の global を見て、同じ広告を受ける)。M5b の Q5 の `wp_color_representation_manager_v1` も同じ扱い(決定 20)。

## 追記: M6 の波 1a の I1(2026-10-23)— 事象の購読の純粋な部分

決定 12 が M6 に回した IPC の事象の購読の、純粋な部分を koke-ipc に入れた(m6-plan 4.7、3 の 42、43。judgment-log 66.2、J-3593–J-3610)。app の結線は I2、`kokectl events` は I3。

- 要求は今の要求と同じ形の `{"request":"subscribe","events":[...]}`(空か欄なしは全部の種類、知らない種類は `bad_request`)。成功の答えの行はなく、最初の行が一式。`PROTOCOL_VERSION` は 1 のまま。
- 送りの模型 `SubscriberQueue` は行の単位で送り(送り途中の行は必ず終える)、1 MiB を越えた差分を落として `lagged` と新しい一式に替える。`seq` は落とした差分も使う。一式は不変の写しで、1 行に入らなければ 256 KiB までの `sync_chunk` に切る。`Subscribers<K>` は 16 の購読者と 8 MiB の予算(新しい購読と一式の始めを縛る。J-3609)。受け手の `EventStream` は kokectl と試験の oracle。
- 事象に題は出さない。toplevel の ID は `debug toplevels` と同じ文字列。

## 追記: M6 の波 2a の W2(2026-10-23)— シェルのプロトコルの 4 つの能力

決定 2 の特権のビットに、M6 のシェルのプロトコルの 4 つを足した(m6-plan 3 の 3、12 の 5 の (a)、J-392。ADR-030 決定 3。judgment-log 70.4)。決定 2 の形と R4 の追記の信頼の境(sandbox)は変えない。

1. **4 つのビット**: `TOPLEVEL_MANAGEMENT`(1 << 8。`zwlr_foreign_toplevel_manager_v1`)、`WORKSPACE`(1 << 9。`ext_workspace_manager_v1`)、`OUTPUT_MANAGEMENT`(1 << 10。`zwlr_output_manager_v1`)、`OUTPUT_POWER`(1 << 11。`zwlr_output_power_manager_v1`)。どれも `ORDINARY` に入れた(タスクバー、wlr-randr、way-displays。同じ uid の sandbox でないクライアントは kokectl の IPC で同じことができる)。`ClientCaps` は u16 のままで、4 ビットが空く。
2. **受けない接続**: security-context のクライアント(`SANDBOXED` は空)と ServiceChannel の接続(`PORTAL_DIALOG` だけ)。fcitx5 の接続(`ORDINARY | INPUT_METHOD | VIRTUAL_KEYBOARD`)は `ORDINARY` から 4 つを受ける(fcitx5 の窓ごとの入力の状態が wlr-foreign-toplevel を bind する)。
3. **試験**: L0 `KC/app/client/caps.rs` の `each_cap_is_named`(名の表)、`ordinary_clients_hold_the_shell_protocols_caps`、`a_set_contains_its_subsets_only`(12 のビットの包含と `Debug`)。L2 `KC/app/client/caps/shell_tests.rs`(試験だけの gated の global を 4 つのビットのそれぞれで作り、launcher、その security-context のクライアント、`[ime]` のサービスの caps の接続、ServiceChannel の接続に通す。4 つの interface の名でも sandbox と portal の対話に見えないこと、fcitx5 の接続が普通のクライアントと同じに見えることを見る)。e2e `nested_security_context` の特権の名に 4 つを足した。4 つの global そのものは M6 の 2b(W3、W5、W7、W8)。赤の記録は git の外の `target/m6/wave2a/red/W2-caps/`。

## 追記: M6 の波 3a の I2(2026-10-28)— 事象の購読の app の結線

I1 の追記の純粋な部分を app に結んだ(m6-plan 5 章の I2、4.7、3 の 42、43。judgment-log 74.6 の J-4198–J-4226)。決定 12 の M2 の接続の規則(読まない要求の接続を `OUTPUT_CAP` で切る)は変えない。

1. **接続**: `Request::Subscribe` は、その前の答えが書き終わってから受ける(後ろの要求も待つ)。受けた接続は流れになり、後ろの入力は読んで捨て、相手が読みも閉じた(`POLLHUP`)ときだけ閉じる。断り(16 人か 8 MiB は `refused`、socket の写しが作れなければ `failed`)は誤りの答えで、接続は要求と答えのまま。
2. **送り**: `State` の `Subscriptions` が購読者ごとの socket の写しに、socket が受けるだけ書く。読まない購読者は切らず、列が lag する。書きの誤り(`EPIPE`、`ECONNRESET`)の購読者はその場で外し、接続にも終わりを見せる。台帳 `ipc.subscribers`(購読者ごとに 1 つ、自分の持つバイト)。kokectl は Wayland のクライアントでないので、終了の検査の client scoped の鍵に入れない。
3. **事象の源**: 3 つの backend のループの 1 回の終わり(`Runtime::flush_clients` の後)に、選ばれた種類の今の状態を観察し、前の観察との差分を事象にする(`app::ipc::observe`、`app::ipc::observed`)。誰も購読しなければ観察しない。一式の revision は送った事象の数。ループの 1 回の中で始まって終わった変化は事象にならない(状態の購読)。

## 追記: M6 の波 3b の I3(2026-10-29)— `kokectl events`、`debug ui`、命令の表、man と補完

決定 12 の kokectl に M6 の命令を足し、前の計画の命令を 1 つの表にまとめた(m6-plan 5 章の I3、4.7、3 の 49。judgment-log 77.5)。決定は変えない(足す要求と欄だけの互換の変更で、`PROTOCOL_VERSION` は 1 のまま)。

1. **命令の表**: kokectl の命令は `crates/kokectl/src/table.rs` の表 1 つ(語、値、旗、何をするか、例)が持ち、使い方(`help`、`help COMMAND...`、`COMMAND --help`、使い方の誤り)、man(`data/man/kokectl.1`)、補完(`data/completions/` の bash、zsh、fish の脚本と、脚本が呼ぶ `kokectl __complete -- WORD...`)をそこから作る。試験(L1 の引数の表)が、表の例が読めて自分の命令の形にだけ合うこと、受ける命令が表にあること、koke-ipc の全部の要求に命令があること(網羅の match)、入れた man と脚本が作ったものと同じであることを見る。前の計画の命令(`output test`、`output status`、`output NAME vrr`、`effects status|reset`、`debug capture`)の形と答えは変えず、表に入れた。
2. **`kokectl events [--kind KIND[,KIND...]]...`**(4.7): 購読を送るまでは今の 10 秒の期限、流れには期限がない。行は kokeWM の送ったまま JSON の行で出し、1 行に入らない一式の `sync_chunk` は 1 つの `sync` の行に組み立てる(`seq` は最後の chunk のもの)。kokeWM が流れを閉じれば終了コード 3、断れば 1、読み手がいなくなれば 0、Ctrl-C はシグナルで終わる。waybar の custom の module の例は `docs/examples/waybar-capture-indicator.md`。
3. **`debug ui [WINDOW]`**(3 の 49): `{"request":"debug_ui","window":…}`。答えは `reply::Ui`(名のついた数と、map した順の窓ごとに見せているもの、revision、insets、ノードの数。1 つの窓を問えば koke-ui の文字の形)。題は長さだけ。知らない識別子は `not_found`。
   - 注(2026-10-29、M6 の波 3c の作業者 CX。J-4422): 数は窓の持ち物(`nodes`、`regions`、`refused`、`diffs_over_cap`)、動き(`moving`、`tracks`、`bindings`、`fading`、`motions_jumped`、`tracks_jumped`、`bindings_held`)、描く操作の切り(`ops_cut`)、写しを持つ会では写し(`copy_*` の 7 つ)の順。wire の形(`reply::UiCount` の名と値の並び)は変えないので `PROTOCOL_VERSION` は 1 のまま。
  - 注(2026-11-20、M8 の CP-M8-2。judgment-log 124.4 の J-8707、124.5 の J-8729): `ops_cut` の後に `text_shadows_dropped`(落とした文字の影のマスク。W-T)、写しの `copy_*` の後に live カーソルのラスタの `cursor_rasters`、`cursor_rasters_skipped`、`cursor_raster_longest_us`、`cursor_raster_walked`(W-C)。名の一覧が増えただけで、wire の形は変えていない。`effects status` には概観の送りの数 `overview_sends`、`overview_sends_not_sent`(0 なら JSON から外す。W-O)。
4. **`effects status` のぼかし**(4.3a の「ぼかしの落とし」): `reply::Effects.blur` に出力ごとの `OutputBlur`(U8 の見張りの状態、落ちた理由と冷やしの残り、次の冷やし、ガラスのぼかしと使い回しと batch の数)。
   - 注(2026-11-24、M8 の普段使い。judgment-log 131 の J-9073): `OutputBlur` の終わりに `past_area`(出力の最後のフレームで、ぼかしの面積を越えて `tint` だけを描いたガラスの数)と `past_area_total`(セッションの全部のフレームの和。ガラスとフレームごとに 1)。0 なら JSON から外し、古い kokeWM からは 0。足した欄だけで、`PROTOCOL_VERSION` は 1 のまま。kokectl はどちらかが 0 でないとき、出力のぼかしの行の終わりに出す。
   - 注(2026-11-24、M8 の普段使いの KPC の段 1。judgment-log 134 の J-10057、J-10058): `OutputBlur` の終わりに `past_area_kept`(出力の最後のフレームで、ぼかしの面積を越えて、出力が持っているそのガラスの前のぼかしを描いたガラスの数。持っているぼかしがまだないものも含む)。`past_area` と `past_area_total` は前のまま `tint` だけを描いたガラスを数え、今はそれが「古いまま 250 ms を越えてぼかし直せていない」ガラスになる(二つは重ならない)。0 なら JSON から外し、古い kokeWM からは 0。足した欄だけで、`PROTOCOL_VERSION` は 1 のまま。kokectl は出力のぼかしの行の終わりに `; N glasses past the blur area keep their blur` と、`tint` だけのものがあれば `; M draw their tint alone now, T in the session`(前が無ければ `; M glasses past the blur area draw their tint alone now, T in the session`)を出す。
   - 注(2026-11-25、M8 の普段使い。judgment-log 136 の J-10237、J-10251): `OutputBlur` の終わりに `mapped`(出力の最後のフレームで、fx が写して描く窓(開く、最小化と戻しの拡大縮小と移動、フェード、crossfade、不透明度)のガラスでぼかしてよいと入れたものの数。新しくぼかした数ではなく、止まった写したガラス(薄くしたままの窓)も描くフレームごとに数える: judgment-log 136 の J-10266)と `mapped_total`(セッションのガラスとフレームの組の数)。0 なら JSON から外し、古い kokeWM からは 0。足した欄だけで、`PROTOCOL_VERSION` は 1 のまま。kokectl はどちらかが 0 でないとき、出力のぼかしの行の `R reuses` の直後(越えの数の前)に `; N glasses blur under an effect now, M in the session` を出す。注(2026-11-25、judgment-log 139 章の J-10383、J-10407。欄と wire は変えない): `mapped` と `mapped_total` は、閉じる窓のゴーストのガラス(ゴーストが描かれる所で、その写しの下でぼかしてよいと入れたもの)も数える。
5. **kokeWM の側の口**: `IpcTarget::decorations`(`app::ipc::decorations::ShowsDecorations`)と `IpcTarget::blur_status`(`app::ipc::blur_status::BlurStatus`)。どちらも既定は空で、UI の実体とぼかしの見張りを持つ結線(波 3b の U5W、U8E)が埋める。
- 注(2026-10-29、M6 の波 3b の統合。judgment-log 77.7 の J-4422): `IpcTarget::decorations` の既定は `State` の `UiWindows`、`blur_status` は受けを `&mut self` にして既定を `State::blur_status`(`app::effects::Effects::blur_status`)にした。backend の上書きは要らない。ガラスの数は描く道が `glass_drawn` を言うまで 0。
- 注(2026-10-29、M6 の波 3c の作業者 CX。J-4422): `IpcTarget::decorations` の既定は `State` そのもの(`State` が `ShowsDecorations` を実装し、窓は `UiWindows` から、数は `State::decoration_counts` から)。

## 追記: M6 の波 4a の X5(2026-10-29)— `[capture] indicator` と `capture` の事象の数

m6-plan 3 の 41、4.6(5 章の X5)。決定は変えない(設定の節と、事象の値の数え方だけ)。判断は judgment-log 81.1。

1. **設定 `[capture] indicator`**: `"badge"`(既定)か `"none"`。ほかの値と鍵は今までの規則どおり key の道つきの誤り(`capture.indicator`)。`"none"` でもキャプチャ、`kokectl events` の `capture`、面の規則のほかは何も変わらない(印と、印による直接スキャンアウトの止めがなくなるだけ)。描き直しの頼みを取るたびに読むので、再読込は次の取りから効く。見本は `data/skel/config.toml`。
2. **`capture` の事象の数**(I2 の追記の 3、J-4214): `sessions` は印と同じ `State::captures_running`(kokeWM が持つ image-copy のセッションとカーソルのセッション、ScreenCast の面のキャスト)。前の台帳の数(Smithay がセッションの user data を持つ間)とは、kokeWM が手放したがクライアントがまだ物を壊していないセッションだけが違う(今は数えない)。`active` は `sessions > 0` のまま。wire の形は変えない。

## 追記: M6 の波 4a の I4(2026-10-29)— `kokectl toplevel` と `workspace`、ぼかしの事象、CP-M6-3 の G5

決定 12 の kokectl に段 B の命令を足し、CP-M6-3 の束 G5 の 3 件(`cp-m6-3-review.md` の 7 章と 11 章)を直した(m6-plan 5 章の I4。judgment-log 81.5)。決定は変えない。`PROTOCOL_VERSION` は 1 のまま(J-4632): 足したのは要求と欄で、例外は 1 つ、`debug ui WINDOW` の答え: `text_page` のない要求の答えは文字の形の最初のページ(128 KiB)だけになった(前は形の全部、1 MiB を越えると `failed`)。`text_next` を知らない古い読み手は、128 KiB を越える形の頭だけを黙って出す。kokectl と kokeWM は同じ木から出し、診断の命令なので版を上げない(注、2026-10-29、波 4a の監査。judgment-log 81.7 の J-4663)。

1. **`toplevel list|activate WINDOW|close WINDOW`、`workspace list|activate WORKSPACE`**: `{"request":"toplevel_list"}`(答えは `reply::ToplevelList`。購読の `toplevels` と同じ識別子、app_id、出力、状態。題なし)、`{"request":"toplevel_activate","id":…}` と `toplevel_close`(タスクバーの wlr-foreign-toplevel-management の要求と同じ決定点 `State::taskbar_request`: ポリシーへの `Toplevel` の問い、lock の間の activate は解除まで待つ、ホストのいない間は FloatingPolicy)、`{"request":"workspace_list"}`(`reply::Workspaces`。ext-workspace の `Model` の群の識別子、名、出力、升、見せているか)、`{"request":"workspace_activate","id":N}`(ext-workspace の activate と commit を 1 つにした道 `State::kokectl_activate_workspace`: kokectl は自分の committer `Committer::Kokectl` で、同じ束、同じ `ActivateGroup { cause: ExtWorkspace }`、同じ落としと lock の保留)。答えは問うたこと(`null`)で、ポリシーが決めたことではない。知らない識別子は `not_found`、出力の群にない workspace は `refused`(manager の commit は黙って外すものを、kokectl には言う)。補完は kokeWM の窓と workspace の識別子。
2. **ぼかしの効果の購読の事象**(ADR-031 決定 40): 種類 `effects` の一式に `blur`(出力ごとの `OutputBlurState`: 出力、`enabled`・`fallback`・`probe`、落ちた理由)、どれかの出力のぼかしが変わるか出力が出入りすると事象 `{"event":"blur","outputs":[…]}` を 1 つ(効果の `effect` の後)。冷やしの残りとガラスの数は `effects status` だけ(毎フレーム変わるので事象にしない)。
3. **G5-1**: koke-ipc の `EventStream` が一式の chunk を受けの予算(`SNAPSHOT_RECEIVE_MAX` 64 MiB。送り側の 8 MiB とは別)の内で `checked_add` と `try_reserve` で組み、越えれば `Malformed`(kokectl は終了コード 3)。組んだ文字は `EventStream::take_joined` で渡し、kokectl は 2 つ目の写しを持たない。
4. **G5-2**: `debug ui WINDOW` の文字の形は 128 KiB(文字の境で切る)のページで答える(`UiWindow.text_next`、要求の `text_page { revision, from }`)。ページの revision を窓が今見せていなければ `refused`、始まりが形の終わりより後か文字の中なら `bad_request`(文字の境ならページの境でなくてもそこから答える)。kokectl は 1 つの接続でページを続けて問い、全文を出す(revision が変われば初めから。初めの問いを含めて 3 回まで)。切り詰めは採らない(3 の 49 の 1 つの形)。
5. **G5-3**: `help` の topic の補完は、help の後の語が始める命令の次の語だけ(`help debug u` から `ui`、命令の全部の語の後は候補なし)。値の語(出力の名など)は候補にしない。

## 追記: M6 の波 4b の UQ(2026-10-30)— `[ui]` のフォントと `--font-dir`、satellite の接続の印

1. **設定 `[ui]`**: `font_sans`、`font_serif`、`font_mono` は総称(sans-serif、serif、monospace)を写す族の名(各 1–64 バイト、NUL なし。既定は Noto Sans、Noto Serif、Noto Sans Mono)。ほかの値と鍵は今までの規則どおり key の道つきの誤り(`ui.font_sans` など)。再読込で `[ui]` が変われば、デコレーションの文字は新しいフォントで組み直される(ADR-031 決定 20 の注)。見本は `data/skel/config.toml`。
2. **`--font-dir DIR`**(絶対の道): デコレーションの文字はそのディレクトリのフォントだけを読み、fontconfig のディレクトリを読まない。e2e の `Kokewm::start` は製品の build(`KOKEWM_E2E_BIN`)にいつも同梱の試験のフォント(`crates/koke-text/tests/fonts`)を渡す(段 1 の build には渡さない: 旗を知らない)。
3. **satellite の接続**: 待ち受けのソケットの接続のうち、相手の pid が kokeWM の起こした xwayland-satellite のインスタンスそのもの(群でなく)のものは、普通の特権に印 `ClientCaps::XWAYLAND` を足して受ける(特権ではない。どの global も要らない)。その窓のデコレーションは原子 `xwayland` を持つ(J-4280 の答え。judgment-log 82.7 の J-4815)。

## 追記: M7 の G5(2026-11-14)— `effects status` の利用者のシェーダと `user` の窓

決定 12 の `kokectl effects` に、利用者のシェーダ(m7-plan 4.7。J-5566、J-7231)を足した。`PROTOCOL_VERSION` は変えない(足したのは欄だけ)。判断はjudgment-log 112.3 の J-7349–J-7352(G の 2 回目の段 1、作業者 TRIAL)。

1. **`reply::Effects.shaders`**(`ShaderState` の列。鍵の順): 鍵(宣言した語の SHA-256 の 64 の小文字の 16 進)、kokeWM の見る状態(`absent`、`checking`、`ready`、`rejected` と理由(契約の `ShaderRejection` の名)、`quarantined`)、試用中の印の状態(`untried`、`trying`、`proven`、`quarantined`)、GPU の時間の見張りが戻したら `reverted: "user"`。空なら JSON から外す(古い読み手と、シェーダのないセッションの JSON は変わらない)。段 1 では試用の記録が今のビルドで隔離した鍵だけを出す(状態と試用はどちらも `quarantined`)。宣言の表の行は段 2 の WIRE が埋める。隔離した鍵は表が何と言っても `quarantined`。
2. **`BudgetWindow.pass` の `user`**: 利用者のシェーダの描きの窓(出力ごと。予算 2 ms)。窓を出すのは WIRE が見張りを門に持たせてから。
3. **`kokectl effects status`**: 効果の表の後に「user shaders」の節(鍵ごとに 1 行。状態、理由、試用、戻し。隔離か戻しがあれば reset の注)。シェーダのないセッションの行は今までのまま(「declared (the policy's)」と「(default)」の行も)。
4. **`kokectl effects reset`**(名なし)は利用者のシェーダの隔離も外す。利用者のシェーダを名で 1 つだけ外す形は足していない(知らない名は今までどおり `not_found`)。
5. **段 2(WIRE。judgment-log 112.6 の J-7385、J-7386)**: 行は app の宣言の表から(接続と写しの鍵の生きた状態、隔離の鍵、表にないが見張りが戻した鍵は `absent`)。`ShaderState.pipeline`(`pending` か `built`、`ready` の行だけ、省ける欄。UI の塗りの行も出す: 統合 2 の継ぎ目、J-7434)を足し、kokectl は `ready, pipeline built` のように出す。`user` の窓は見張りが `Effects` にあるので出る。`effects reset`(名なし)は見張りの戻しも外す。`PROTOCOL_VERSION` は変えない。

## 追記: M8 の普段使いの開けるファイルの上限(2026-11-24)— 上げる、起こすプロセスには元の上限

M8 の普段使いで Firefox が落ちた件(kokewm が受け継いだ soft の `RLIMIT_NOFILE` 20000 に届いた。judgment-log 135 章)の直しの W1(F1。135.2 の J-10114–J-10119、135.3)。決定 3 の起こし方に 1 段足した。決定とステータスは変えない。出どころ A(ユーザーが覆せる)。

1. **上げる**: kokewm は `entry::run` の始め(シグナルの用意の直後、どのスレッドよりも前)で、soft の上限を hard まで上げる(`app::fd_limit::raise_for_session`。この機械では 524288。上限は付けない)。kokeWM が持つ fd のほとんどはクライアントのバッファの面で、尽きると何もしていないクライアントまで壊れる。soft が hard と同じなら何もせず、上げられなければ WARN で今のまま。INFO `the open-file limit is raised; the processes kokeWM starts keep the one it had`(`soft_from`、`soft_to`、`hard`)。
2. **起こすプロセスには元の soft**: 上げた後は、kokeWM が起こすどのプロセスも、トランポリン `kokewm --exec-with-open-files SOFT PATH ARGV0 ARGS...`(`/proc/self/exe`。動いている版そのもの)を通る。トランポリンは soft の上限だけを `SOFT` に戻し(hard はそのまま)、std の `CommandExt::exec` で `PATH` を `ARGV0 ARGS...` として、受けた環境のまま exec する。std の exec は信号マスクを空にし、Rust の実行時が無視にした SIGPIPE を既定に戻すので、決定 3 の属性(空のマスク、SIGINT、SIGTERM、SIGPIPE の既定)はそのまま子に届く。exec できなければ 127(標準エラーに 1 行)、上限を置けなければ 126、引数の誤りは 2。`main.rs` が最初に振り分け、ログも何も用意しない。(2026-11-27 に改めた: M8 の Codex の見直し R の C6-7。judgment-log 145.3 の J-11188、J-11189)引数は `kokewm --exec-with-open-files SOFT STATUS N PATH... ARGV0 ARGS...`。トランポリンは N 個の候補を順に、glibc の `posix_spawnp`(`__execvpex`)と同じ errno の規則で exec する(ENOENT、ENOTDIR、ESTALE、ENODEV、ETIMEDOUT と EACCES で次へ。EACCES は覚え、ほかの errno で止まる)。止めたもの(EACCES を覚えていればそれ、なければ最後の errno。上限を置けなければその errno)は `STATUS` の pipe(`app::fd_limit::exec_status`。トランポリンは `/proc/self/fd/STATUS` を close-on-exec で開き直して `STATUS` を閉じるので、プログラムは書き端を持たない)で kokeWM に知らせ、127(126)で終わる。exec できれば pipe は EOF になる。
3. **起こし方はひとつ**: `launch::spawn_program(Program::{Searched, At}, actions, attr, args, envp)` が kokeWM の唯一の起こし方で、サービスと bindings のプログラム(`start_passing`)、`--run` のクライアント(`ClientLauncher::spawn`)、補助のコマンド(`run_helper`)、シェーダの検査の子とパイプラインの helper(`SpawnedChild::run`、`SpawnedHelper::run`)の 5 つの場所がどれも呼ぶ。記録(`ChildOpenFiles { soft, trampoline }`)は上げた時に 1 度だけ置くプロセスの記録で、`spawn_program` だけが読む。記録がなければ(上げなかった)今までどおり直に起こす。探すプログラム(`Searched`)は、包む前に kokeWM の `PATH` で探す(glibc の `posix_spawnp` も親の `PATH` を探した)ので、ないプログラムは今までどおりその場で ENOENT(EACCES)になり、サービスの起動の失敗の道は変わらない。探した後に消えたときだけ 127 の終わりになる。(2026-11-27 に改めた: J-11188)`spawn_program` は `kept`(子に渡す fd)を受けて、ほかの fd を閉じる action を自分で足す(状態の pipe を閉じないため)。記録があれば、探すプログラムは包む前に探さず、`PATH` の全部の候補をトランポリンに渡す。トランポリンが知らせた errno は始まりの誤り(`SpawnError`。トランポリンは刈る)で、5 秒(`TRAMPOLINE_TELLS_WITHIN`)何も知らせなければ WARN `the trampoline told nothing of its start in time; it counts as started` で始まったとする。ないプログラムも、解釈系の見つからない台本も、トランポリンが知らせる ENOENT で始まりの誤りになる(前の 127 の終わりはなくなった)。 注(2026-12-03、W8 の組 F の G1-own-2 と G1c-fd-7。judgment-log 145.9 の J-11498、J-11499): トランポリンが失敗(`Told::Failed`)を知らせたら、kokeWM はトランポリンを SIGKILL してから刈る(期限のない `waitpid` で終わりを待たない: 標準エラーの詰まりや止められたトランポリンで主のループが止まらない)。トランポリンは知らせられたときは標準エラーに何も書かず、知らせられなかったときだけ書く。失敗の枝は知らせる前に SIGPIPE を塞ぐので、読み手のない標準エラーでも 127(126)で終わり、使い方の誤りは 2。
4. **退けた形**: (a) `posix_spawn` の前後で soft を下げて戻す(J-5564 の (b)。検査の子は 1 スレッドなので使える): 14 のスレッドの kokewm では、その間にほかのスレッドの fd の割り当てが落ちる(直す EMFILE そのもの)。(b) 起こした後の `prlimit`: `posix_spawn` は exec の後に戻るので、子はもう上限を使ったか上げたかもしれない。(c) `pre_exec`: unsafe(ADR-014 の Z19、J-5506)。
5. **費え**: 起こすごとに exec が 1 回増える(debug の 255 MB の kokewm で約 4 ms。子の側で。vfork の親が待つのは最初の execve まで)。その数 ms の間、`/proc/<pid>/comm` は `exe`(`execve("/proc/self/exe")` の名の最後の部分。`exe` と `cmdline` は kokewm)と読める(kokeWM は起こしたばかりの子の comm を読まない)。setuid のプログラムはふつうの exec のまま。std の exec は glibc の `execvp` なので、見分けられない中身のファイル(ENOEXEC: shebang のない実行できる台本)は `/bin/sh` で走る(`posix_spawn` は ENOEXEC で始めに失敗した)。サービスやバインドに shebang のない台本を置けば今は sh で走り、ほかのアーキテクチャのバイナリは始まりの誤りでなく sh の構文の誤り(終了 2)になる。起こすプログラムの環境の `LD_PRELOAD` と `LD_LIBRARY_PATH` はトランポリン(共有ライブラリを持つ kokewm の全体)にも効くので、アプリ向けの `LD_LIBRARY_PATH` でトランポリンがリンクできなければ 127(ld.so)で終わり、preload の初期化は 2 度走る(2026-11-25、judgment-log 135.7)。起こす前の `close_other_fds`(決定 3 の 0–2 と渡す fd のほかを閉じる)は上げた上限で開いた fd を列挙して閉じるので、fd が多いほど起こすのが遅くなる(3 万の fd で約 10 ms。前からのことで、上げた上限ではもっと多くの fd がありうる。judgment-log 付録 A)。
6. **起こさないもの**: シェーダの検査の子の中の道具(`tools.rs`。子の上限を受け継ぐ)、後片付け役(`kokewm-reap`。kokewm の親)、graphical session の持ち手(systemd の子)、Smithay の `XWayland::spawn`(使わない。Xwayland は `ServiceSpec`)、ポリシーのホスト(.NET)が起こす子(ホストの上限を受け継ぐ)。
7. **試験**: トランポリンは `crates/kokewm/tests/exec_with_open_files.rs`(上限と argv[0]、空の SigBlk と SigIgn と環境、127、126、2)。上げと記録、5 つの場所の上限(試験のトランポリンの記録で孫が `ulimit -Sn` を書く)、記録の下のないプログラムの ENOENT は、上限を変えるので 1 本ずつ自分のプロセスで回る(testkit の `own_process`)。(2026-11-27)候補を試して errno を知らせることは、`app::launch::tests::the_trampoline_runs_a_program_as_execve_answers`(自分のプロセスで、`PATH=first:second`: 解釈系のない台本を越えて 2 つ目が走る、path だけの ENOENT、自分を解釈系にする台本の ELOOP、ディレクトリの EACCES)、`app::fd_limit` の L0(候補の規則、状態の pipe の往復)、作った kokewm の `the_trampoline_tries_its_paths_and_tells_what_stopped_it` が見る。(2026-11-27、W4 の直しの段)errno は誤りの文より先に知らせる: 作った kokewm の `the_errno_is_told_before_the_error_is_written`(読み手のない標準エラーで、消えた path の ENOENT と置けない上限の EINVAL が届く。judgment-log 145.3 の J-11215)。試験のトランポリンは本物になった(試験の binary を ignore の `app::fd_limit::tests::test_trampoline` として exec する台本。J-11188、J-11194)。

## 追記: M8 の普段使いの画面共有のポリシーのカーソル(2026-11-26)— `[capture] policy_cursor`

judgment-log 140 章(J-10425、J-10436、J-10444、J-10457、J-10458)。決定とステータスは変えない(設定の `[capture]` に鍵を 1 つ足した。上の追記「M6 の波 4a の X5」の 1 は変えない)。何を変えるかは ADR-009 の、仕組みは ADR-010 の同じ名の追記。出どころ U(ユーザーの決め: 契約を変えず設定で、3 つの値を作る)。

1. **鍵**: `[capture] policy_cursor = "theme" | "embed" | "image"`(`CaptureConfig.policy_cursor: PolicyCursorCapture::{Theme, Embed, Image}`、既定 theme。鍵がないときも theme)。`read::word` で読む(`indicator` と同じ)。ほかの言葉と文字列でない値は `capture.policy_cursor` の問題で、言葉の誤りは言葉を並べる(`"foo" is not one of "theme", "embed", "image"`)。
2. **誤り**: 今までの規則どおり、ファイルは丸ごと使うか使わないか。起動では組み込みの既定(WARN)、読み直しでは今の設定のまま(WARN `the configuration is not reloaded; the current one stays`)。`kokewm --check-config` はその 1 行を書いて 1 で終わる。この鍵を知らない前の版は `unknown key` として同じく断るので、前の版に戻すときと、この版を入れる前は、この行を書かない(ユーザーの文書は `--check-config` が ok と言うのを見ることを言う。`docs/daily-use.md` の「画面共有のポリシーのカーソル」)。
3. **読む所**: 値は sink にためない(層: 下の module は設定を知らない)。出力のフレームごとに `State::capture_plan` が読み(`"embed"`)、`State::cursor_capture` が呼ばれるたびに読む(`"image"`)。
4. **読み直し**: `config_applied` が値の変わりで INFO `the policy cursor in captures`(`policy_cursor`、`by = "configuration"`。起動で既定と違うときも 1 行)を書き、`redraw_scene()` で次のフレームを描かせる(止まったシーンでも、走っている共有が次のフレームから従う。キャストの交渉はし直さない)。描いた live カーソルの絵の記録(`"image"` のためのもの)は値の変わりで捨てる(`policy_cursor_capture_changed`)。
5. **見本と試験**: `data/skel/config.toml` の `[capture]` に説明と例(`policy_cursor = "embed"`。skel の例の試験が読む)と `#policy_cursor = "theme"`(skel の試験が既定と比べる)。L0 `config::tests::the_policy_cursor_of_captures_is_the_theme_unless_set`、L2 `app::config::tests::check_config_names_the_words_the_policy_cursor_takes` と `a_bad_policy_cursor_on_a_reload_keeps_the_current_one`、`app::screencast::tests::embed::a_reload_switches_a_running_casts_policy_cursor`。

## 追記: M8 の普段使いの窓の共有のデコレーション(2026-11-27)— `[capture] window_decoration`

judgment-log 144 章の 144.3。決定とステータスは変えない(設定の `[capture]` に鍵を 1 つ足した)。何を流すかの仕組みは ADR-010 の同じ名の追記。出どころ U(ユーザーの答え: 窓の共有は枠を流し、この鍵で切り替え、既定は `"frame"`。144.1 の J-11501)。

1. **鍵**: `[capture] window_decoration = "frame" | "none"`(`CaptureConfig.window_decoration: WindowDecorationCapture::{Frame, None}`、既定 frame。鍵がないときも frame)。`read::word` で読む(`indicator`、`policy_cursor` と同じ)。ほかの言葉と文字列でない値は `capture.window_decoration` の問題で、言葉の誤りは言葉を並べる(`"border" is not one of "frame", "none"`)。
2. **誤り**: 上の追記「画面共有のポリシーのカーソル」の 2 と同じ(ファイルは丸ごと。この鍵を知らない前の版は `unknown key` で断るので、前の版に戻すときと、この版を入れる前は書かない)。
3. **読む所**: 値は sink にためない。`State::capture_area` が窓のキャプチャの大きさを求めるたびに読む(バッファの大きさ、カーソルの位置、`RecordWindow` の大きさ、オフスクリーンの仕事の枠)。
4. **読み直し**: `config_applied` が値の変わりで INFO `the window decoration in shares`(`window_decoration`、`by = "configuration"`。起動で既定と違うときも 1 行)を書き、キャプチャの変わりに数える(`capture_changed`: 古い大きさで待つ image-copy のフレームがすぐ乗り、本物のレンダラが古いバッファを断る)。走っている共有は大きさの変わりとして従う: image-copy のセッションは次のループで新しい制約(`follow_capture_sources`)、キャストは debounce の後に出し直し(`follow_cast_sources`)。`RecordWindow` の `Parameters` はそのときの値のまま。
5. **見本と試験**: `data/skel/config.toml` の `[capture]` に説明と `#window_decoration = "frame"`(skel の試験が既定と比べる)。L0 `config::tests::the_window_decoration_of_shares_is_the_frame_unless_set`、L2 `app::config::tests::a_reload_takes_the_window_decoration_of_shares_and_keeps_it_on_a_bad_word`、`app::capture::tests::a_session_under_window_decoration_none_is_told_the_geometry`(読み直しで枠の制約)と `a_reload_of_the_window_decoration_redraws_a_waiting_session`。

## 追記: M8 のユーザーの枝(2026-12-01。記録は 2026-12-03)— `[session] import_environment` の既定

ユーザーの枝 `readme-and-setup`(ce64a844。judgment-log 145.7 の J-11360)が変えた既定を、W7 の文書の段が書いた(ユーザーの答え Q-UB4 の (a): 文書はコードに従う)。決定とステータスは変えない(決定 5 の import の既定だけ)。出どころ U。

1. **既定**: `SessionConfig.import_environment` は `Option<bool>`。書いてあればそれ、なければ `Runtime::import_environment` がセッションで決める: kokeWM 自身のセッション(`SessionKind::Own`。TTY で、GDM から入るセッションもこれ)で入れ、ネスト(`Nested`)と headless(`Headless`)では入れない。`[portal] mutter` と `[power] logind` と同じ形(追記「M3 の P2」「M3 の R4 と P4」)。起動のときに決め、再読込では変えないのは前のまま。
2. **断り**: ネストと headless は明示の `true` だけを WARN で断る(`[session] import_environment is refused in a nested session …`、`… in a headless session …`)。書かなければ何もせず、WARN もない。
3. **見本**: `data/skel/config.toml` の `[session]` の注は「書かなければ自分のセッションで入れ、ネストでは入れない」と言い、例は `import_environment = false`(切りたいときの書き方)。
4. **試験の回**: `scripts/tty-run.sh` の回のうち、セッションの `config.toml` を作る回(`session_config`。S5 から S11 と accept の、real でない回)は、回ごとの runtime の dir とセッションバスで走るので、その `config.toml` に `[session] import_environment = false` を書く(W7。judgment-log 145.8)。書かなければ Own の既定で import を試み、前の値を読めずに WARN を書く。real の回(S8-2、S10-2、S11-2)はユーザーの設定の写しのまま。M1 の回(check、smoke、pattern-*、flips600。`--connector` で、`--config-dir` がない)は `config.toml` を作らず、回ごとの runtime の dir とセッションバスでユーザーの `~/.config/kokewm` を読むので、そこに `[session]` がなければ同じ WARN を書きうる(W7 の組 F が残した穴。直していない)。2026-12-03 の W8 で文をこの範囲に絞った(W7C-R4-13)。 (2026-12-04 の注、W9 の組 A。judgment-log 145.1 の J-12086、145.10 の J-12088–J-12090): ユーザーの答え「回だけの写し (Recommended)」で穴を閉じた。M1 の回と、ほかのセッションのない kokewm の回(`--connector` の回)は、回の dir の `config/` を `--config-dir` で読む: 始める前に、ユーザーの設定の dir(kokewm と同じく、絶対の `XDG_CONFIG_HOME` の `kokewm`、でなければ `~/.config/kokewm`)を links を辿って写し、写しの `config.toml` の `[session]` を `import_environment = false` にし(表がなければ足し、`config.toml` がなければ作る)、被験体の `--check-config` が断れば始めない。ユーザーのファイルは読むだけ。`--config-dir` だけなので、その回は state と cache を持たない(ユーザーの `~/.local/state/kokewm` と `~/.cache/kokewm` にも書かない)。real の回の写しの元も同じ dir の決め方にした(相対の `XDG_CONFIG_HOME` は数えない)。 (2026-12-04 の注、W10 の組 S。ユーザーの答え「写しから外す (Recommended)」: judgment-log 145.1 の J-12133、145.11 の J-12135–J-12139): 写しは dir の全部でなく `config.toml` と `outputs.toml` だけ(あるときに、links を辿って)で、写しの `config.toml` は `[[startup]]` を持たない(頭に `startup = []` を置き、読まない形の startup は kokewm が断る)。セッションのない回はユーザーの startup のプログラムを起こさない。セッションの回の写しは変えない。 (2026-12-04 の注、W11 の組 S。judgment-log 145.12 の J-12172、J-12173): 根の 1 行の `startup = []`(後ろのコメント可)は頭の行と同じなので写しから落とし、ユーザーの設定がそう書いていても写しは断られない(ほかの根の startup は前のとおり断られる)。断られた写しは回の `config/` に `config.toml.part` を残さない。

## 追記: M8 の普段使いの窓のスクリーンショット(2026-12-08)— その 1: IPC の求めと答え

judgment-log 149 章の 149.6(J-12375–J-12383)。決定とステータスは変えない(IPC に求めを 2 つと答えの中身を 2 つ足した。足し算で、`PROTOCOL_VERSION` は 1 のまま)。出どころ U(ユーザーの答え: 入口は kokectl、選び方はまずフォーカスと `--id`。149.1 の J-12339、J-12340)。窓の描きと読み戻しの仕組みは ADR-010 の同じ名の追記。切符の作りと spool はその 2(S3b1)、答えと同じ uid の露わさはその 3(S3b2)、kokectl の命令と受け取りはその 4(S4)。

1. **撮りの求め**: `{"request":"screenshot_window","shadow":true}`(`Request::ScreenshotWindow { window, shadow }`)。`window` は `debug toplevels` の識別子で、省けばフォーカスの窓(書くときも省く)。`shadow` は要る(欄がなければ `bad_request`)。答えはすぐ切符 `reply::ScreenshotTicket { ticket }`(`shot-` と 16 桁の 16 進。窓の識別子と取り違えない)。誤りは `not_found`(その窓がない)と `refused`(ロックの間、窓の上限を越える、待つ撮りが多すぎる、spool が満ちたか使えない: 求めの時点の断りは 1 つのコード)。注(2026-12-12、151 章の CP3 の段 N。SHOT-A#11): この断りの並びは S3a の時のもの。今の `refused` とその順はその 3 の 1 と、koke-ipc の `ScreenshotWindow` の doc(judgment-log 149.11 の J-12443): ロックの間、spool がない・使えない・いっぱい、窓を見せる出力がない、枠の見積もりが窓の撮りの上限を越える、生きる切符が 8、空いた乱数の切符がない(窓がなければ、spool の後で `not_found`)。
2. **状態の求め**: `{"request":"screenshot_status","ticket":"shot-…"}`(`Request::ScreenshotStatus { ticket }`)。答え `reply::ScreenshotStatus` は `state` の欄で分かれる: `{"state":"pending"}` と `{"state":"written","path":…,"width":…,"height":…,"scale":…,"dressed":…,"undressed":…,"ready":…}`。`path` は kokeWM の spool の `<ticket>.png` の絶対パス(α のある PNG)で、受け手が取って消す(残れば kokeWM が書いて 30 秒で消す)。`undressed` は kokeWM の枠を着せなかった訳で、着せたときは欄なし。`ready` が偽なら、待ちの限りを過ぎて上がっていたもので描いた。注(2026-12-11、151 章の CP3 の段 M。SHOT-A#5、#2): `ready` は、枠のために引いた文字と画像が全部上がっていたこと。描きの操作の枠(画面と同じ 1 フレームの枠)を越えた片は、画面と同じく `ready` でも描かない。題だけの枠で題が上がる前に限りを過ぎた撮りは、着せず(`undressed` は「its decoration draws nothing in a picture」)`ready` も偽(2 つが揃うのはこの時から)。切符の後に失敗した撮りは状態でなく、この求めの `failed` の誤り(訳つき)。書いたか失敗したかを 1 度答えた切符と、出して 30 秒たった切符は `not_found`。読み手は知らない欄を飛ばす。
3. **版のずれ**: 足し算なので前の kokectl は変わらない。新しい kokectl が前の kokeWM に問うと `bad_request`(知らない求め)で終了コード 1。新しいビルドを入れてセッションを起こし直すまで、ユーザーは Alt+Print の grim の行のままにする(daily-use.md が kokectl の命令と一緒に言う)。
4. **S3a の間の合成器と kokectl**: kokewm-core の `answer` の match は網羅なので、S3a は 2 つの求めに `unsupported`(`kokeWM does not take window screenshots yet`)と答える腕を置いた(J-12376)。撮りの答えは S3b2(S3b は S3b1 と S3b2 に分かれた: その 2)。注(2026-12-08、149.8): S3b2 で答える(その 3)。kokectl の試験の `command_of` も網羅で、`screenshot_status` は命令を持たず(`screenshot window` の会話の中で問う)、`screenshot_window` は表に命令が入るまで `None`(J-12377)。注(2026-12-08、149.10): S4 で `screenshot_window` は命令 `screenshot window` の synopsis を持つ(その 4)。
5. **試験**: L1 koke-ipc の `request::tests` の表の 4 行(フォーカスの窓、識別子つき、影なし、状態)、`the_window_of_a_screenshot_may_be_left_out`、`unknown_requests_and_missing_fields_are_refused` の 3 つ(`shadow` のない 2 つ、`ticket` のない状態)、`reply::tests::screenshot_tickets_and_statuses_have_their_documented_json`(J-12379)。

## 追記: M8 の普段使いの窓のスクリーンショット(2026-12-08)— その 2: 切符と spool

judgment-log 149.7(J-12385、J-12386)。段 S3b1 が作った部品で、まだ答えにつながっていない(合成器はまだ 2 つの求めに `unsupported` と答える: その 1 の 4)。答えの腕、spool を開く所、同じ uid の露わさの決まりは S3b2 が書く(その 3)。決定とステータスは変えない。

1. **切符**(`app::screenshot::tickets`。純粋。覆せる: J-12385): `shot-` と 64 ビットの乱数の 16 桁の小文字の 16 進(`Ticket`。作るのは `Tickets::issue` と、ソケットの文や spool のファイルの名を読む `Ticket::parse` だけ)。乱数は呼び手が渡す(`rustix::rand::getrandom`)。生きる切符と同じ名、または spool に残るファイルの名なら引き直す(`IssueError::Taken`)。生きる切符は 8 まで(`MAX_TICKETS`。待ちのものと、終わって渡していないもの。越えれば `Full`: 求めの `refused`)。待ちの切符は何度問うても残り、終わりの状態(書いた、失敗とその訳)は 1 度渡すと切符が去る(`Tickets::fetch`)。出して 30 秒(`TICKET_LIFE`)で、渡したかによらず去る。ソケットだけを見る呼び手は、ほかの呼び手の切符を当てて結果を取り(消し)えない。
2. **spool**(`app::screenshot::spool`): `$XDG_RUNTIME_DIR/kokewm-<display>-shots`(IPC のソケットの名から)。S3b2 が `IpcServer::listen` の後に開く(生きる kokeWM がソケットを持つ間は `listen` が断るので、始めの片付けが生きる kokeWM の spool を消すことはない)。1 度 dir の fd で開き(`O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`。なければ 0700 で作る)、開いた fd の `fstat` で、dir であり、kokeWM の uid のもので、グループとほかの人のビットがないことを確かめる(でなければ使えない spool: 求めの `refused`)。後の操作は全部その fd から: 撮りのファイル `<ticket>.png` は `openat` の `O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC`、0600(何かあれば、links も、作らない)、消すのは `unlinkat`、あるかは `fstatat`、dir は fd から読む。書いたファイルは、状態を渡したかによらず消えるまで数え(spool は渡したかを知らない)、32 ファイルか 256 MiB あれば新しい撮りを断る(`SPOOL_FILES`、`SPOOL_MAX`。推し量り)。kokectl が取って消し、残れば kokeWM が書いてから 30 秒(`FILE_LIFE`)で消す。始めの片付けと期限で消すのは切符の名(`shot-` と 16 桁と `.png`)だけ。書き手の thread は dir の写し(`SpoolDir`)で作り、書けなければ消す。kokeWM は呼び手が名指すパスに書かない。spool のファイルは 0600 のまま(kokectl が `-o FILE` に書くファイルの決まりは S4)。注(2026-12-08、149.10): kokectl が `-o FILE` に書くファイルは umask に従う(その 4 の 3)。
3. **試験**: L0 `app::screenshot::tickets` の 5 本(同じ切符を 2 度出さない、渡すまで生きる、30 秒で去る、8 まで、形)、`app::screenshot::spool` の 8 本(自分の dir、新しい 0600 のファイル、開いた後に links に置き換えられた dir、始めの片付け、30 秒、消えるまで数える、残ったファイルの期限、32 ファイルと 256 MiB)。


## 追記: M8 の普段使いの窓のスクリーンショット(2026-12-08)— その 3: 答えと同じ uid の露わさ

judgment-log 149.8(J-12394 から)。段 S3b2: 合成器が 2 つの求めに答え、spool を開く。描きの段と書き手は ADR-010 の同じ名の追記のその 4。決定とステータスは変えない(IPC は足し算のまま)。

1. **撮りの求め**(`screenshot_window` → `State::shoot_window`): 断る順に、ロックの間(`refused`「the session is locked」。ロックを求めてから解くまで。grim -T より厳しい: 計画 D16)、spool がない・使えない(`refused`。開けなかった訳とパスを言う)・いっぱい(`refused`。今ある 32 ファイル(下の撮りの数を来るファイルに数える)か 256 MiB)、窓(`refresh_published` の後のトップレベルの一覧で、`window` なしはフォーカスの窓(`debug toplevels --focused` と同じ)、あれば今の起動の識別子 `GENERATION.ID`。なければ `not_found`: フォーカスなし、知らない識別子、前の起動の世代、切符)、出力がない(`refused`)、枠の見積もりが窓の撮りの上限を越える(`refused`)、生きる切符が 8(`refused`)。通れば `rustix::rand::getrandom` の乱数の切符(生きる切符と spool が数えるファイルの名と同じなら引き直す。4 回まで)を返す。注(2026-12-11、151 章の CP3 の段 M。SHOT-A#10): 知らない識別子の `not_found` は「no mapped window has that identifier」で、識別子をこだまさない(前は `{id:?}` で返し、JSON で膨らむ文字の長い識別子では答えの行が限りを越えて `failed` になった)。
2. **状態の求め**(`screenshot_status` → `State::window_shot_status`): 文を `Ticket::parse` で読み(読めなければ `not_found`)、`pending`、`written { path, width, height, scale, dressed, undressed, ready }`(`path` は spool の `<ticket>.png`、大きさは切った絵、`scale` は撮りのスケール、`undressed` は撮りの言葉)を 1 度、または `failed`(訳: 許し、層、スケールの変わり、締め切り、ロック、窓が去る、装置、書き。注(2026-12-08、judgment-log 149.11): 窓を見せる出力がない、ファイルを始められない(spool のバイト)、書き手が止まった(panic))。言えば切符は去り(`not_found`)、30 秒でも去る。注(2026-12-11、SHOT-A#10): 知らない切符の `not_found` は「no window shot has that ticket」で、切符をこだまさない(上の 1 の注と同じ訳)。
3. **spool を開く所**: `Runtime::listen` が IPC のソケットを listen した後(生きる kokeWM がソケットを持つ間 listen は `InUse` で失敗するので、始めの片付けが生きる kokeWM の spool を空にしない)、ソケットの横の `kokewm-<display>-shots`(`spool_beside`)を `State::open_window_shot_spool` で開いて片付ける。開けない、自分の dir でない、UTF-8 でないパスは WARN で、窓の撮りを訳つきで断る(起動は失敗しない)。
4. **ログ**: INFO「a window screenshot is asked」(切符、`window` に窓の識別子(`--id` と `debug toplevels` の形)、`slot` に内の窓の番号、`shadow`。注(2026-12-08、judgment-log 149.11): S3b2 から S4 までは内の番号を `window` に書いていた)、INFO「a window screenshot is refused」(訳)、INFO「a window screenshot is written」(切符、大きさ、スケール)、WARN「a window screenshot failed」(切符、訳)。題と app_id は書かない。
5. **同じ uid の露わさ**(計画 7 章、D22。覆せる): IPC は kokeWM の uid の相手を誰でも入れ(`SO_PEERCRED`)、sandbox を知らない。この波で、`$XDG_RUNTIME_DIR/kokewm-<display>.sock` に届く同じ uid のプロセスは、どの写った窓(隠れ、最小化も)の絵も、題の文字ごと撮り、spool(同じ uid、0700)から読める。sandbox でないプロセスには新しくない(image-copy でどの toplevel も撮れ、ユーザーのファイルを読める)。sandbox には、そのソケット(か runtime の dir)を見せるときだけ新しい(Wayland の接続は捕えを持たない)。ソケットだけを見せられた sandbox は撮れる(バッジ、GPU の仕事、切符の枠)が、`kokewm-<display>-shots/` も見えるときだけ読め、乱数の切符なのでほかの呼び手の結果を取り(消し)えない。決まり: そのまま受ける(同じ uid の呼び手は信じる。kokectl のどの求めとも同じ)。どの撮りも見える(切符と窓の id の INFO の行、`[capture] indicator = "none"` でなければバッジ)。kokeWM は呼び手の言う所に書かない(spool は自分の dir で fd から使う)。ループする呼び手が持たせうるものは限る: 生きる切符 8、spool は 32 ファイル(渡したかによらず)と 256 MiB(新しい撮りは断り、読み戻した撮りは 256 MiB に満たないときだけ書く。書き手は 1 つなので、越えるのは書いている 1 枚の分まで。注(2026-12-08、judgment-log 149.11): S3b2 から S4 までは求めの時だけ量り、同じ時に許した撮りの分だけ越ええた)、書いてから 30 秒、窓の撮りの in-flight 256 MiB。作らないもの(開いた点): セキュリティの文脈のプロセスの相手を断る(kokeWM は Wayland のクライアントの文脈を知るが、IPC の相手のは知らない: 新しいコード)、選んで入れる設定の鍵。
6. **試験**: L2 `app::ipc::tests::screenshot_requests_are_answered_with_tickets_and_statuses`(`answer()` で: 窓なしの `not_found`、切符と `pending`、撮りの間の `debug capture` はセッションなしで `capture` の事象は 1、書けた 1 度とその後の `not_found`、知らない切符と読めない文の `not_found`、窓が去った撮りの `failed`、ロックの `refused`、使えない spool の `refused`(パスを言う))。撮りの道の L2 は ADR-010 のその 4 の 8。

## 追記: M8 の普段使いの窓のスクリーンショット(2026-12-08)— その 4: kokectl の命令と受け取り

judgment-log 149.10(J-12421 から)。段 S4: kokectl の命令 `screenshot window` と、その会話、spool の絵の受け取り。決定とステータスは変えない(kokectl は koke-ipc と anyhow だけに頼るまま: std だけで書いた)。利用者の文は `docs/daily-use.md` の「窓のスクリーンショット」。

1. **命令**(`crates/kokectl/src/cli.rs`、計画 D21): `kokectl screenshot window (--focused | --id WINDOW) [--no-shadow] -o FILE|-`。`--focused` と `--id WINDOW`(`--id=WINDOW` も)のちょうど 1 つ、`--no-shadow` は 1 度まで、`-o` は要る(`-o -` は標準出力)。旗の順は自由。ほかは使い方の誤り(終了コード 2)。値は `-` で始まれない(`-o -` のほか。`-` で始まる名のファイルは `./-name` と書く)。`-o` のパスは UTF-8(kokectl は Unicode でない引数を使い方の誤りにする)。命令の表は「ちょうど 1 つ」も「要る」も言えないので、構文解析が決め、about が言う(注(2026-12-08、judgment-log 149.11): about が `-o` の要ることも言う。synopsis の `[-o FILE|-]` の括弧は表の形)。補完は `-o` の後に何も出さない(脚本はどの語も kokectl に渡し、ファイル名に落ちない。開いた点)。
2. **会話**(`crates/kokectl/src/shot.rs`、ui_pages と同じ `Conversation`): `screenshot_window` → 切符(`shot-` と 16 桁の小文字の 16 進でなければ読めない答え: 終了コード 3) → 同じ接続で `screenshot_status` を、`pending` の間 20 ms ごとに(`POLL`)。全部で kokectl の `TIMEOUT` 10 秒の内(合成器の撮りの締め切りは 3 秒)。`written`、断り、`failed` で終わる。
3. **受け取り**(会話の後、主の thread で: `within` の thread は 10 秒で捨てられるので、写しをその中でしない): (a) 答えの `path` は、絶対で、名がこの会話の切符の `<ticket>.png` で、親の名が `-shots` で終わり、親が links でない dir でグループとほかの人のビットがないときだけ取る。でなければ何も読まず、書かず、消さずに終了コード 1。親がソケットの横であることは求めない(`KOKEWM_SOCKET` の別名や links のソケットで正しい答えを断らないため)。(b) spool のファイルは開く前に `symlink_metadata`(lstat)で普通のファイルで、開いた後の `metadata`(fstat)で普通のファイルで同じ (dev, ino) であること。(c) `-o FILE`: FILE の dir に新しい `.<名>.kokectl-<pid>`(`create_new`。umask のとおりに作る: 指揮の決め UQ1、J-12423)に写し、`sync_all` し、FILE へ rename する(FILE の links は置き換わり、通して書かない。前のファイルのモードは引き継がない)。失敗すれば一時のファイルを消し、FILE は前のまま。kokectl が一時のファイルを作った後で rename の前に殺されると、一時のファイルが残る(std に `O_TMPFILE` はない。about と daily-use.md が言う)。`-o -`: 標準出力へ写す。(d) 取った spool のファイルは、取った後のどの終わり(一時のファイルを作れない、写しや rename の失敗も)でも消す(`Drop` の守り。残れば kokeWM が 30 秒で消す)。断ったパスには触れない。spool のファイルは 0600 のまま(その 2 の 2)。
4. **終了コードと知らせ**: 0 は書けた(kokeWM の枠を着せなかったとき(訳つき)と、待ちの限りを過ぎて描いたときは標準エラーに 1 行ずつ)、1 は kokeWM が断った(`not_found`、`refused`、前の kokeWM の `bad_request` も)、撮りが失敗した(`failed`)、答えのパスを断った、絵を書けなかった、2 は使い方の誤り、3 は届かない(期限も: 切符を受けた後に kokeWM が 10 秒の内に書き終えないときも 3。注(2026-12-08、judgment-log 149.11))。`written` の前に FILE にも標準出力にも何も書かない(標準出力への写しが途中で失敗すれば、途中までが出うる)。`-o FILE` の標準出力は空。help の終わりは「exit codes: 0 done, 1 refused or failed, 2 usage error, 3 cannot reach kokeWM」、man の EXIT STATUS の 1 も同じ(`data/man/kokectl.1` は `KOKECTL_BLESS=1` で作り直した)。
5. **試験**: L1 `cli::tests::screenshot_window_takes_one_target_a_file_and_maybe_no_shadow`、表の試験の `ScreenshotWindow` の腕(`command_of` が synopsis を返す)、`completions::tests::a_screenshots_file_completes_to_nothing`、`shot::tests` の 3 本(切符と状態の会話、断りと失敗、切符でない切符)、表と man の試験の足した assert。結合 `crates/kokectl/tests/screenshot.rs` の 12 本(偽の kokeWM: `*-shots` の 0700 の dir と `<ticket>.png`): 書けたファイルと spool のファイルの消え、標準出力、失敗、断り、写せない絵、links の FILE、置き換えられない FILE、作れない FILE、spool の外を名指す答え(4 つの形)、links に替わった spool のファイル、umask に従うファイル(027 と 002)、知らせ。e2e `headless_kokectl_screenshot::headless_kokectl_screenshot_window`(build だけ。`target/m8/shot/gpu-pending.txt`)。

## 追記: システムワイドのインストール(2026-12-08)— `/usr` の配置、`scripts/system-install.sh`、開発版の項目の移し

kokeWM を AUR のパッケージとして `/usr` に入れられるようにした(計画 `docs/design/system-install-plan.md`。見直しは Claude の 2 人で、Codex は使用量の上限で使えなかった: 計画の 9 章)。開発用の `~/.local` のインストール(`scripts/install-session.sh`。judgment-log 91.1 の J-5225)は残し、その GDM の項目を移した。決定とステータスは変えない(上の追記「M3-0 の Z10」の 2 が組み込みにした置き場を埋めるビルドと、それを入れるスクリプトを足した)。出どころ U(計画 1 章の 1–5: ユーザーの決定、2026-12-08。どれも推奨のまま)と A(1 章の 6–10: 調べた結果からの既定)。J-5225 の改め(PKGBUILD を作らない形から、公開用のパッケージを足す形へ)と 1 章の決定は、マージのときに judgment-log に書く。

1. **配置**(計画 1 章の 6、7、10): パッケージは `/usr/bin/kokewm`、`/usr/bin/kokectl`、`/usr/bin/kokewm-session`(`scripts/kokewm-session.sh` そのもの。本物のファイル)、`/usr/share/kokewm/skel`、`/usr/lib/kokewm/policy`(`Koke.Policy.Launcher` と `BUILD`)、`/usr/share/wayland-sessions/kokewm.desktop`、`/usr/share/xdg-desktop-portal/kokewm-portals.conf`、kokectl の man と bash、zsh、fish の補完、`/usr/share/licenses/<パッケージ名>/` の表示(2026-12-08 は写したコードのライセンスの文(`third_party/` の Smithay、drm-ffi、wayland-backend)。2026-12-12 から notices bundle: 下の 10)を持つ。
   - kokewm は `KOKEWM_DATADIR=/usr/share/kokewm` と `KOKEWM_LIBDIR=/usr/lib/kokewm` を埋めてビルドする(Z10 の 2 の組み込みの置き場。引数なしの `kokewm` も skel とポリシーのホストを見つける)。開発のビルドと試験はこれを埋めない(`option_env!` を読むのは `crates/kokewm/src/main.rs` だけ)。
   - 起動役は今までの `ROOT`(自分の `bin/` の上の dir)の決め方のまま `ROOT=/usr` になり、`--data-dir /usr/share/kokewm --lib-dir /usr/lib/kokewm` を渡す(計画 2.4)。版の行のビルド ID は `ROOT/lib/kokewm/policy/BUILD` から読む(開発版の揃った版もパッケージも持つ。前は開発版にだけある `ROOT/BUILD`)。`ROOT/bin` を `PATH` の先頭に足すのは、それがまだ `PATH` の要素でないときだけ(`:$PATH:` が `:$ROOT/bin:` か `:$ROOT/bin/:` を含むかを文字列で比べる)。パッケージの `/usr/bin` はふつうもう `PATH` にあるので、ユーザーの `~/.local/bin` などの順を崩さない。
   - 版ごとの dir は作らない(1 章の 9)。pacman の更新は走っているセッションの下でファイルを置き換える。ポリシーのホストが起き直すと新しい DLL が古い kokewm と組むが、契約は両方が話す一番高い段を選ぶか断る(`koke-policy` の `PROTOCOL_VERSIONS`)。文書は更新の後にログインし直すことを言う(`docs/daily-use.md` の「パッケージと並べる」)。
   - ユーザーごとの設定、状態、キャッシュは開発版とパッケージで共有のまま(1 章の 3)。どちらのセッションも同じ `config.toml` を読む(片方の版だけが知る鍵は、もう片方がファイルを丸ごと断る: 上の追記「M8 の普段使いの画面共有のポリシーのカーソル」の 2 と同じ規則)。portal の設定も、同じ `XDG_CURRENT_DESKTOP=kokeWM` で同じ `kokewm-portals.conf` を読む。
2. **`scripts/system-install.sh` の 3 つの段**(計画 2.2、2.3): パッケージを作る人のための入口で、PKGBUILD の `prepare()`、`build()`、`package()` が `fetch`、`KOKEWM_BUILD_ID=$pkgver-$pkgrel … build`、`install "$pkgdir" "$pkgname"` と呼ぶ。prefix は `/usr` に固定。どの段も git を読まない。
   - `fetch`(ネットあり): `cargo fetch --locked` と `scripts/stage.sh` の新しい `stage_restore`(subshell の中で、呼び手のフィードの変数を落とし(`policy_host_drop_nuget_feeds`)、`dotnet restore <Launcher> --configfile policy/nuget.config --locked-mode --disable-build-servers -p:NuGetAudit=false`)。Launcher を取るのは、既定の `Koke.Policy.Default` のロックが Google.Protobuf だけで、Compiler の Roslyn が抜けるため。`NuGetAudit=false` は、出した後に公開された脆弱性の知らせ(NU1901–NU1904)が `TreatWarningsAsErrors` で誤りになり、そのタグのビルドが落ちるのを避けるため。`stage.sh` と `policy-host.sh` の main は変えない。
   - `build`(ネットなし): 始めに `target/system/BUILD` を消し、`env -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER -u RUSTC_WORKSPACE_WRAPPER -u CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER CARGO_TARGET_DIR=target/system/cargo KOKEWM_BUILD_ID=… KOKEWM_DATADIR=… KOKEWM_LIBDIR=… cargo build --frozen --profile session --target x86_64-unknown-linux-gnu -p kokewm -p kokectl`(target の dir と三つ組を固定し、呼び手の `CARGO_TARGET_DIR`、`CARGO_BUILD_TARGET` や cargo の設定の古いバイナリを詰めない。三つ組は notices bundle(10)の `cargo tree --target` と同じ。cargo の設定ファイルの `build.rustc-wrapper` と `build.rustc-workspace-wrapper` は外さない)、`stage_tree target/system/stage ID`(後の restore は空のフィードからで、同じ `NUGET_PACKAGES` のグローバルの包みの dir に全部を見つける)、段のホストの `BUILD` とバイナリが ID を持つことの確かめ(`install-session.sh` と同じ。kokewm と kokectl があることも)、最後に `target/system/BUILD`。
   - `fetch` と `build` は自分を `capped.sh --mem 16G --timeout 2h` の下で起こし直し(インストーラのビルドと同じ)、`WAYLAND_*`、`DISPLAY`、`DBUS_SESSION_BUS_ADDRESS` を外し、`TMPDIR=target/tmp`。`NUGET_PACKAGES` と `DOTNET_CLI_HOME` は、未設定か空なら木の `target/system/nuget` と `target/system/dotnet-home`(2 つの段が PKGBUILD の export なしに同じ場所を使い、`makepkg -e` や `--noprepare` でもユーザーの cache を黙って使わない)。
   - `install DESTDIR [LICENSE_NAME]`: cargo も dotnet も `capped.sh` も呼ばない。`DESTDIR` のなしと相対は与えた引数で、`/` になるもの(`//`、`/.`、`/tmp/..`、`/` への symlink)は `realpath -m` の後で断る(終了コード 2。EUID 0 の fakeroot は断らない)。`LICENSE_NAME`(既定 `kokewm`)はパッケージの名の形 `[A-Za-z0-9@_+][A-Za-z0-9@._+-]*` だけ(2)。`DESTDIR` は新しいものだけ(`DESTDIR/usr` があれば、symlink も、何も書く前に 2。makepkg の `$pkgdir` のように)。`target/system/BUILD` がないか段とバイナリの ID と合わなければ 1。写すものが全部あることと、bundle と段の木がファイルと dir だけなことを書く前に確かめ、`umask 022` の上で各々に `install -m` で、`DESTDIR/usr` の下にだけ書く(dir 755、ファイル 644、プログラム 755。段の木のファイルは 644、実行できるものは 755)。
   - 2026-12-12 の見直しの直し(Codex のコードの見直しの指摘 1–5 と 16 を確かめた後。計画 11 章): `DESTDIR/usr` やその下の symlink を辿って `DESTDIR` の外に書けた(makepkg の空の `$pkgdir` では起きない)ので、新しい `DESTDIR` に限った。この 1 つの確かめで、前のインストールのファイルが残ることも閉じる。段の skel と policy の symlink は空の dir か辿った中身になって入ったので、bundle と同じく断る。検査と写しの `find` と GDM の項目の `sed` が落ちても 0 で終わりえたので、検査の `find` は代入で受け、木の一覧は先に受けて `wait` で確かめ、項目は書く前に変数に埋める(どれも 1)。呼び手の `CARGO_BUILD_TARGET` や cargo の設定の `build.target` で、ビルドが bundle と別の三つ組になり、前のビルドが残した `target/system/cargo/session/` のバイナリが入りえたので、`--target` で bundle の三つ組に固定し、三つ組の dir から読む。kokeWM の CLI に `--print-build-id` は足さない(ID を部分の文字列で探すのは `install-session.sh` と同じ形のまま)。
3. **ビルド ID は環境から**(計画 1 章の 8): `.git` のない木(GitHub のタグのアーカイブ)では木からビルド ID を作れないので、`build` は `KOKEWM_BUILD_ID` を受ける(PKGBUILD は `$pkgver-$pkgrel`)。形は kokewm が受けるものと同じ(`app::trial::records`: 1–128 バイトの、空白のない印字できる ASCII。`LC_ALL=C` の `[[:graph:]]` で比べる)で、なし、空、ほかは 2。上限の下で起こし直す前に確かめる。ID は kokewm(上の追記「M4 の波 2 の G7 と G8」の 3)と段のホストの `BUILD` に入り、`install` は `target/system/BUILD` と両方が合うときだけ入れる。`stage_tree DIR ID` と `policy_host_publish DIR ID` は ID を引数で受け、git を使わないので、確かめた ID でそのまま呼ぶ。
4. **開発版の項目の移し**(計画 1 章の 1、2.5): パッケージが `/usr/share/wayland-sessions/kokewm.desktop`(一覧の名「kokeWM」)を持ち、開発版の項目は `/usr/local/share/wayland-sessions/kokewm-dev.desktop`(「kokeWM (dev)」)に移した。GDM は `XDG_DATA_DIRS` の既定 `/usr/local/share:/usr/share` から読む(この機械の `gdm.service` は変えていない)。
   - 雛形 `data/session/kokewm.desktop.in` は 2 つのインストーラが分け合い、`@NAME@`、`@COMMENT@`、`@LAUNCHER@` をそれぞれが sed で埋める。印は鍵の行に 1 回ずつで、注の行はどちらのインストーラも、`~/.local` も `current/bin` も名指さない(sed は注の行も写すため)。`TryExec` はどちらも書かない。
   - `install-session.sh` の sudo の行は `sudo install -D -m 644 <接頭辞の写し> /usr/local/share/wayland-sessions/kokewm-dev.desktop`(Arch は `/usr/local/share/wayland-sessions` を作らない)。前の場所に移る前のこの接頭辞の項目があれば(`old_dev_entry`: 最初の Exec の行の最後の語が `PREFIX/current/bin/kokewm-session`。`env VK_DRIVER_FILES=…` で包んだものも)、その `sudo rm --` を install の行の前に出す(`gdm_step OLD NEW`。install と dry run が同じものを呼ぶ)。パッケージの項目には rm の行を出さない。前の場所のファイルをパッケージが持つとき(`pacman -Qqo` が名を答える。パッケージを入れた後に古い手順で上書きしたもの)も rm の行を出さず、パッケージを入れ直すように言う(2026-12-08 の見直しの指摘。消すとパッケージのファイルがなくなる)。
   - 移す順(文書): 新しい `install-session.sh` を回す → その rm と install の行を打つ → `makepkg -si`(`--overwrite` は使わない) → GDM で一度「kokeWM (dev)」を選ぶ。パッケージを入れた後に、この改めより前のチェックアウトのインストーラが出す sudo の行は打たない(パッケージの項目を上書きする)。
5. **`!strip` と `!debug`**(計画 1 章の 2): パッケージの cargo のプロファイルは `session`(普段使いと同じ: 最適化し、debug-assertions、overflow-checks、`debug = "line-tables-only"` の行番号の情報)。PKGBUILD の見本は `!strip` と `!debug` を持つ: makepkg の strip はその行番号の情報を落とし、makepkg の `debug` は `-C debuginfo=2` を足して `session` の `line-tables-only` を上書きする(見直しの major)。見本は `!lto` も持つ(計画 4 章)。PKGBUILD はリポジトリで追跡しない(1 章の 4。見本の置き場は主のチェックアウトの `target/aur/kokewm-git/`)。
6. **`capped.sh` の上限なしの道**(計画 2.1。見直しの critical): systemd のユーザーのマネージャがない所(makechrootpkg、コンテナ、`sudo -u builduser makepkg`)では、`capped.sh` は警告して上限なしで動かすが、前は `KOKEWM_CAPPED` を置かなかった。自分を上限の下で起こし直すスクリプト(`stage.sh`、`policy-host.sh`。新しい `system-install.sh` も同じ形)は `KOKEWM_CAPPED` がないと `capped.sh` を呼ぶので、終わりなく自分を起こし直した。今は `exec env KOKEWM_CAPPED=none …` で動かす(`KOKEWM_CAPPED` は有無だけが見られる)。`--unit` のある呼び出しは今までどおり 75 で断る。
7. **portal の試験の継ぎ目**(計画 2.6。見直しの major): パッケージを入れた機械では `/usr/share/xdg-desktop-portal/kokewm-portals.conf` があり、インストーラ、起動役、U4 の portal の試験の 9 か所が黙って飛ばされる。`portal_config_dirs` の 3 つの写し(`install-session.sh`、`kokewm-session.sh`、`u4-session.sh`)に、xdg-desktop-portal 自身の 2 つの dir を置き換える `KOKEWM_PORTAL_OWN_DIRS`(`:` 区切り)を足した。未設定か空なら既定の `/etc/xdg-desktop-portal` と `/usr/share/xdg-desktop-portal`。1 つ目は `/etc/xdg-desktop-portal` の位置(`XDG_CONFIG_DIRS` の後)、2 つ目は最後の `/usr/share/xdg-desktop-portal` の位置に出る。ない、空、相対のものはその位置に何も出さず、3 つ目から後は数えない。`XDG_DATA_DIRS` の既定から来る `/usr/share/xdg-desktop-portal` は XDG の側なので変わらない。セッションは置かないので、並びは前のまま。試験はそれを自分の dir に向け、飛ばしをなくした。
8. **試験**(計画 3 章。e2e の crate の純粋な試験): `system_install_script`(新しいモジュール。`.git` のない写しの木と、代わりの `cargo`(本物と同じ三つ組の dir に作る)、`dotnet`、落ちる `git` で、3 つの段と、入れた `usr/bin/kokewm-session --print`。2026-12-12 から、新しい `DESTDIR` だけを受けること、段の木の symlink、印で落ちる代わりの `find` と `sed`、呼び手の `CARGO_BUILD_TARGET` と古いバイナリも)、`gate_scripts::uncapped`(6)、`stage_script` と `gate_scripts::restore_feeds`(`stage_restore`)、`install_session_script`(項目の名と場所、`old_dev_entry` の場合分け、`gdm_step` の場合(前の場所をパッケージが持つときを含む。代わりの `pacman` で)、rm の行が install の行より前、継ぎ目の順)、`kokewm_session_script`(版の行、`PATH`)、`u4_session_script`(継ぎ目)。本物の cargo と dotnet での `fetch` から `install` まで(空の `CARGO_HOME` と空の NuGet の cache)、makechrootpkg、本物の makepkg、GDM が `/usr/local/share` の項目を出すことは確かめていない(ネットが要る。ユーザーが)。
9. **残すこと**(計画 5 章): 移植したコード(wlroots、Smithay、Compiz の wobbly)の許諾の文と、Roslyn、Google.Protobuf の notices を `/usr/share/licenses/` に入れること(次の段。2026-12-12 に 10 で入れた)。man ページの FILES の文(`man.rs`)はリポジトリのパスを挙げたまま。`README.md` の GDM の手順(前の場所へ写す `sudo install` の行)はこの改めで古くなるが、README は変えない決定(1 章の 5)なので、ユーザーが AUR のことを足すときに直す(2026-12-13、judgment-log 152 章: マージで README の GDM の段を直した。2026-12-15: README にパッケージを作る人への節を足した。AUR の行は AUR のパッケージができてから)。

10. **notices bundle**(2026-12-12。計画 2.8、10 章。Codex の計画の見直しを取り入れた): `/usr/share/licenses/<パッケージ名>/` には、パッケージのプログラムが持つコードの表示を集めた bundle を入れる。前の 3 つの `LICENSE-*` は入れない(3 つの写しは bundle の `crates/` に入る)。
   - 新しい `scripts/license-bundle.sh ROOT NUGET_PACKAGES OUT` が、空の `OUT` に組み、足りない表示があれば名を挙げて失敗する(1 つの仕事)。`bundle/` の下に `crates/<name>-<version>/`(kokewm と kokectl が組み込む crate と、ビルドの時にそこへコードを作る crate: `cargo tree --frozen --target x86_64-unknown-linux-gnu -e normal,build -p kokewm -p kokectl` の集合。proc-macro と build の依存とその先も入り、dev の依存は入らない(初めは `-e normal,no-proc-macro`。下のコードの見直しの直しで広げた)。`cargo metadata` は workspace の feature の合わせで、製品が組み込まない crate まで含むので、パスと属性にだけ使う。workspace の member は載せない)、`nuget/<id>-<version>/`(ポリシーのホストのロックのパッケージ。nuspec を丸ごとと根の表示)、`rust-std/`(標準ライブラリの表示。rustup か Arch の形)、`kokewm/`(kokeWM が移植したか自分のファイルに持つコードの表示と、policy の作者側の MIT。2026-12-13 から GPLv3 第 7 条の追加の許可の文(`LICENSES/kokeWM-policy-exception.txt`)も。judgment-log 152 章。`data/licenses/kokewm/INDEX.tsv` のとおり。それと、bundle が書く PipeWire の SPA ヘッダの権利者。下)、`README.txt`。隣に、入れない `license-expressions.txt` と `license-symbols.txt`(PKGBUILD の `license=()` を手で見直すため)。JSON は jq で読む(makedepends)。
   - 本文のない crate と表示のない NuGet パッケージは、リポジトリの見直した代わりの表示(`data/licenses/{crates,nuget}/<名>-<版>/`。`FALLBACK.txt` が出どころと訳を言う。本文はディスクのものだけから)がなければ失敗し、どれにも使われない代わりも失敗にする(版を上げたときに見直させる)。今は 9 つの crate と Google.Protobuf。
   - 同じ日の見直しの直し: crate が根より下に持つライセンスファイルは、crate の見直し(`data/licenses/crates/<名>-<版>/EXTRA.tsv`)が 1 つずつ取るか外し、どちらでもなければ失敗する(regex-syntax の Unicode の表のライセンス(Unicode-DFS-2016)と wayland-protocols のプロトコルの `COPYING` を取る)。式が `AND` でつなぐ部分ごとに本文が要る(名前で見る近似)。式は SPDX の形を読み、演算子は大文字だけ。代わりの `FALLBACK.txt` は本文のライセンスを `License:` の行で言う。kokeWM が書いた MIT の本文はそう言う段落を頭に持ち、harfrust には権利者を作らない(crate が名指さない。後のコードの見直しの直しで、同じリポジトリの後の版の `LICENSE` の写しに替えた。下)。bundle の段の cargo はビルドと同じく wrapper の変数なしでビルドの target の dir を使う。
   - 2026-12-12 のコードの見直しの直し(計画 12 章): 一覧を作る `find` が途中で落ちれば、黙って欠けた bundle を作らず失敗する。ロックが Project のほかを挙げなければ失敗する。NuGet パッケージ自身の本文は LICEN[CS]E*、COPYING*、UNLICENSE* と `<license type="file">` だけで、NOTICE や ThirdPartyNotices だけのパッケージは、代わりの表示か見直した記録(`data/licenses/nuget/<名>-<版>/NOTICES.tsv`: 自分のライセンスを持つ根の表示(`own`)、またはポリシーホストが持たない開発の依存(`unshipped`。nuspec と `lib/`、`runtimes/`、`contentFiles/`、`content/` のないことを bundle が確かめる))が要る。Roslyn の Common と CSharp は `ThirdPartyNotices.rtf` に自分の MIT を持つが、Analyzers は持たない(前の「3 つとも持つ」は誤り)。同じ日の直しの見直しの直し(計画 13 章): crate の根の一覧も落ちれば失敗にし(OR の 2 つの本文の 1 つが残る欠けが通っていた)、代わりの表示の本文はファイルへの symlink も写し、ほかのものは失敗にし、`unshipped` は `contentFiles/` と `content/` も断る。`build` は `CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER` も外す。コードの見直しの残りの直し(計画 12 章): harfrust 0.5.2 の代わりの本文は、手元の registry にある同じリポジトリの後の版 0.12.0 の `LICENSE`(「HarfBuzz developers」と「2020 Yevhenii Reizner」の著作権の行を持つ MIT)のままの写しにした(0.5.2 も覆うと見たのは推測で、上流の 0.5.2 とは突き合わせていない。計画 12 章)。写した本文の試験は、ロックの crate の元(gbm と gbm-sys)が registry になければ落ち、作った MIT の著作権の行の試験はどの crate も registry の Cargo.toml と比べる(前は、ないものを黙って比べなかった)。crate の集合は、プロジェクトの責任者の決定で保守的な閉包に広げた(表示が多すぎても害はないが、欠ければ害になる): `cargo tree` の辺を `-e normal,build` にし、proc-macro と build の依存とその先も入れる(192 から 235 の crate。本文のない profiling-procmacros 1.0.18 に profiling と同じ代わりを足した。target-lexicon の `Apache-2.0 WITH LLVM-exception` で `LLVM-exception` が OR の外に出るので、PKGBUILD の `license=()` に足す(見本には 2026-12-12 に足した)。計画 12 章の 7)。確かめの側の気づきから、同じくプロジェクトの責任者の決定で多すぎる側に倒し、bundle が置く crate の XML(Wayland のプロトコルの定義)の `<copyright>` の塊を、crate ごとの `PROTOCOL-COPYRIGHT.txt` に集める(ライセンスファイルの名でないので、それまで権利者が bundle になかった。式は NOASSERTION。awk で読み、makedepends を足さない。ホストのパスの確かめも、書いたファイルの名の一覧を `grep` で見る形にしてこのファイルを含める。wayland-protocols-misc の `server-decoration.xml` の塊は `LGPL-2.1-or-later` と言い、`license=()` にどう映すかはユーザーが決める(2026-12-16 の注: 入れると決まった。bundle は LGPL 2.1 の本文も `kokewm/kde-server-decoration.txt` に持つ。judgment-log 152 章)。計画 12 章と 5 章)。libspa-sys が kokewm に組み込む PipeWire の SPA ヘッダの inline 関数の権利者は、kokewm に入る関数を手の `nm` で見た結果(`buffer.h` の Wim Taymans)に拠らず、bundle が `pkg-config --cflags-only-I libspa-0.2` の名指すディレクトリの `spa/` のすべてのヘッダの著作権の SPDX タグから `kokewm/pipewire-spa-holders.txt` に集める(式は MIT。MIT の本文は `pipewire-spa.txt`、その元は libpipewire の `COPYING`)。Codex の案の版と hash の固定は、Arch の PipeWire を上げるたびに -git のパッケージのビルドを落とすので取らず、ライセンスのタグが MIT でないヘッダだけを失敗にする(計画 12 章の 9)。その直しの見直しの直し(計画 14 章): crate の XML と SPA のヘッダの一覧はディレクトリへの symlink の先もたどる(前は `spa/` が symlink なら、ヘッダを読まずに MIT の確かめを飛ばして通った)。libspa-sys のビルドが pkg-config の代わりに読む上書きの変数(system-deps の `SYSTEM_DEPS_LIBSPA_*` と `SYSTEM_DEPS_LIBPIPEWIRE_*`、pkg-config-rs の `HOST_`、`TARGET_` と三つ組の付いた `PKG_CONFIG*`)が環境にあれば、追わずに断る(ビルドが別のヘッダを組みうる)。pkg-config の `\ ` を空白と読み、タグでない `Copyright` の行の権利者も一覧に入れる。`license-symbols.txt` を作る段が落ちれば失敗する。入れる README.txt は、bundle がプロトコルの塊からライセンスを読まないと言う(名指す塊もある)。その直しの見直しの直し(計画 15 章): SPA のヘッダの `Copyright` で始まり権利者の名を持たない行(年だけで、名が次の行にあるものなど)は、名のない権利者として載せず失敗にする。pkg-config は pkg-config-rs と同じく `PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1` で問う(`CPATH` が SPA の include を名指す呼び手で、bundle だけが断っていた)。cargo の設定ファイルの `[env]` がビルドにだけ渡す変数は bundle に見えず、追うかはユーザーが決める(計画 5 章)。
   - `build` は bundle を `target/system/licenses.next` に組み、通ったときだけ `target/system/licenses` と入れ替え、BUILD を最後に書く。`install` は bundle のないビルドを断り、専用の写しで dir 755、ファイル 644(実行の bit なし)に入れる。出来上がりは入力の順によらず、書いたファイルにホストのパスを含まない。
   - `data/licenses/` は第三者の表示の写し(MIT も含む)なので、`check-spdx.sh` の見ない場所に足した(`third_party/`、`docs/research/evidence/` と同じ扱い。MIT の注釈が MIT の場所の外に出ることを禁じる規則に当たるため)。ライセンスと権利者は `REUSE.toml` の注釈。
   - 試験: e2e の crate の `license_bundle_script`(代わりの `cargo`、`rustc` と `pkg-config`(試験の SPA ヘッダ)、試験の NuGet のフォルダ。本物の cargo の小さな workspace。リポジトリの表示が元の塊と同じこと。リポジトリそのものの bundle)と、`system_install_script` の入れ替え、断り、モード。
   - 残すこと(ネットか clean chroot が要る。ユーザーが): `makepkg --cleanbuild`(または makechrootpkg)での通し、namcap、出来たパッケージのファイルの一覧の確認。代わりの表示と lockless の表示(ファイルの中の 2 行に標準の MIT の許諾文をつないだ仮のもの)は上流と突き合わせていない。

## 参照

- [M2 実装計画](../design/m2-plan.md)(1.2、1.3、1.4、3 の 20、3 の 35–41、4.7、4.9、段階 3 の D7–D10、段階 5 の O3、段階 7 の I5、14.3、14.4、15.2–15.8、付録 A、付録 B)
- [設計書 §5.1、§6.4、§6.7、§6.11](../design/architecture-proposal.md)
- `data/kokewm-portals.conf`、`data/kokewm-portals-wlr.conf` と `data/xdg-desktop-portal-wlr.conf`(M3 の P1)、`data/skel/` と `scripts/stage.sh`(M3 の K2)、`scripts/tty-run.sh`(`started client` の印。後片付けは M3-0 の Z12 から `kokewm --reap-leftovers`)
- ADR-026(決定 1 を置き換えた。2026-10-10)
- コード(kokewm-core の `src/`): `app/supervisor.rs`、`app/services.rs`、`app/policy_host.rs`(M3 の H5)、`app/launch.rs`、`app/launch/helper_command.rs`(M3-0 の Z19)、`app/client/caps.rs`(M6 の W2 から `app/client/caps/shell_tests.rs`)、`app/security_context.rs`(M3 の R4)、`app/ime_service.rs`、`app/xwayland.rs`、`app/xwayland/sockets.rs`、`app/env_import.rs`、`app/env_import/user_managers.rs`、`app/runtime.rs`、`app/config.rs`、`app/dirs.rs`(M3-0 の Z10)、`app/defaults.rs` と `defaults/`(M3 の K2)、`app/config/source.rs`、`config/mod.rs`、`config/load.rs`、`config/read.rs`、`config/watch.rs`、`config/bindings.rs`、`app/profiles/file.rs`、`app/profiles/wishes.rs`、`app/ipc.rs`、`app/ipc/answer.rs`、`app/ipc/connection.rs`、`app/nested/ipc.rs`、`app/census_curve.rs`
- コード(crate): `crates/koke-ipc/`、`crates/kokectl/`(M6 の I3 から `data/man/kokectl.1`、`data/completions/`)、`crates/kokewm/src/main.rs`(ログ、`--reap-leftovers`)、kokewm-core の `src/reap/`(M3-0 の Z12)
- ADR-007(契約の区分と依存)、ADR-009(カーソルの環境)、ADR-017(入力と IME)、ADR-018(ポリシーの契約)、ADR-019(出力の構成)
- 追記 M3-0 の Z19: [M3 実装計画](../design/m3-plan.md)(5 章の Z19)、ADR-014(決定 2 と追記 M3-0 の Z19)
- 追記 M8 の普段使いの画面共有のポリシーのカーソル: judgment-log 140 章、ADR-009 と ADR-010 の同じ名の追記。コード(kokewm-core の `src/`): `config/mod.rs`(`PolicyCursorCapture`)、`config/read.rs`(`word`)、`app/config.rs`(`config_applied`)。`data/skel/config.toml`
- 追記 M8 の普段使いの窓のスクリーンショット: judgment-log 149 章(149.6、その 2 は 149.7、見直しの直しの注は 149.11)、ADR-010 の同じ名の追記。コード: `crates/koke-ipc/src/request.rs`(`ScreenshotWindow`、`ScreenshotStatus`)、`crates/koke-ipc/src/reply.rs`(`ScreenshotTicket`、`ScreenshotStatus`)、kokewm-core の `src/app/ipc/answer.rs`、`crates/kokectl/src/cli.rs`(試験の `command_of`)。その 2: kokewm-core の `src/app/screenshot/tickets.rs`、`src/app/screenshot/spool.rs`。その 3(149.8): kokewm-core の `src/app/ipc/answer.rs`(`screenshot_window`、`screenshot_status`)、`src/app/screenshot/window.rs`(`shoot_window`、`window_shot_status`、`open_window_shot_spool`、`spool_beside`)、`src/app/runtime.rs`(`listen`)、`src/app/ipc/tests.rs`。その 4(149.10): `crates/kokectl/src/shot.rs`、`crates/kokectl/src/cli.rs`(`screenshot_window`)、`crates/kokectl/src/main.rs`、`crates/kokectl/src/table.rs`、`crates/kokectl/tests/screenshot.rs`、`data/man/kokectl.1`、`crates/kokewm/tests/e2e/headless_kokectl_screenshot.rs`
- 追記 システムワイドのインストール: [システムワイドのインストールの計画](../design/system-install-plan.md)、[普段の起動](../daily-use.md)(「GDM に載せる」「パッケージと並べる」)、`scripts/system-install.sh`、`scripts/install-session.sh`、`scripts/kokewm-session.sh`、`scripts/stage.sh`(`stage_restore`)、`scripts/capped.sh`、`scripts/u4-session.sh`、`data/session/kokewm.desktop.in`、`crates/kokewm/src/main.rs`(`KOKEWM_DATADIR`、`KOKEWM_LIBDIR`、`KOKEWM_BUILD_ID`)、`crates/kokewm-core/src/app/trial/records.rs`(ビルド ID の形)、`crates/koke-policy/src/session.rs`(`PROTOCOL_VERSIONS`)、e2e の `system_install_script` と `gate_scripts/uncapped.rs`
