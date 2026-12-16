# M2 のマージの前の TTY のセッション(2026-10-08)

Codex の見直しの直し(波 1–3)のうち、セッションの始めのコネクタの読みに触る critical の直し(B3-01。写した drm-ffi の `get_connector`)を実機で確かめるための短い TTY のセッション(`docs/design/m2-codex-review.md` の 6 章の 3、14 章の 4)。ユーザーが 2026-10-08 17:14–17:44 JST に、VT3 のログインから `scripts/tty-run.sh s5a-check s6-vt-auto s6-dpms` を回した(Wayfire は自分の VT のまま。VT4 と推定。`tty-run.sh` は VT2 を Wayfire の VT と取り違えた。下の「Wayfire への引き継ぎ」)。被験体は 96b6baf の session のビルド(ビルドの ID `96b6baf853a9-e3b0c44298fc-e3b0c44298fc`。`target/tty-subject/session/`)で、3 つの kokewm.log の `kokewm starting build=` と `start.txt` の `tree:` はこの ID。手順書は git の外の `target/m2-premerge/procedure.md`(書いた時の被験体は 47ca2f8 で、波 3 の後に 96b6baf で作り直した)。

| 実行 | 内容 | 終了コード | 主な数(`summary.txt`) |
|---|---|---|---|
| `20261008-171424-s5a-check` | `--tty-check`(TEST_ONLY、画面を変えない)。3 枚のモニタを EDID で名指す | 0 | `exit status=0 gpu=idle census=ok validation_errors=0 … device=destroyed`。DP-2(IOC 27M2V)、HDMI-A-2(ONK HTX-22HDX)、DP-4(BNQ BenQ GW2480)がそれぞれ `outputs.toml` のプロファイル 2、1、3 に当たった |
| `20261008-171430-s6-vt-auto` | vkcube と foot、`--tty-vt-roundtrip 2:20s:10`(VT2 との往復 10 回。VT2 は Wayfire の VT でなく、テキストのログインだった。下)。DP-2 は 144 Hz | 0 | VT の切り替え、pause、resume が 10 回ずつ、`census after resume changes=[]` が 10 回。modeset は各 head 11(1 + resume 10)。取りこぼし DP-2 6 / 31336(5 はクライアントの commit が遅れて始まった、1 は間に合って始まった) |
| `20261008-172407-s6-dpms` | DP-2 を 60 Hz の HDR で、foot で `sh dpms.sh`(`kokectl output '*' power off` → on を 10 回、DP-2 だけを 10 回) | **124** | kokectl 40 個がどれも 0 で終わった。head の切り 40、入れ 40。modeset は DP-2 21(1 + 入れ 20)、HDMI-A-2 と DP-4 11。取りこぼし DP-2 1 / 65722(遅れて始まった)、HDMI-A-2 0 / 13540。終了で SDR に戻して読み直した(`color restore ok`)。終了は 1200 秒の上限の TERM(下) |

- 3 つとも、kokeWM の終了の要約は `exit status=0 gpu=idle census=ok validation_errors=0 … device=destroyed`、許可リストの外の WARN / ERROR は 0、カーネルの DRM の hotplug は 0。表示の状態(有効な VT、コネクタ)は 3 つとも前後で同じ。
- 設定: S6a の `config.toml`(jp の pc105、Super が Mod、付録 A のバインド、IME は切、X は satellite、DPMS は 45 分)。s5a-check は S5a の設定。`outputs.toml`: HDMI-A-2(0,360、1.0)、DP-2(1920,0、s6-vt-auto は 144 Hz、s6-dpms は 60 Hz の HDR、1.5)、DP-4(4480,360、1.0)。
- s5a-check: コネクタの読み(`backend::tty::card` の `drm_ffi::mode::get_connector`。`[patch.crates-io]` で `third_party/drm-ffi` の写しを使う)で 3 枚とも名前と EDID の識別が出た(INFO「output identity」)。B3-01 の直しの後の、起動のコネクタの読みの実機の確かめ。
- s6-vt-auto: 往復のたびに kokeWM の側は止まって戻り、resume の modeset の後に台帳が変わらなかった。止まる前の INFO「KMS refused a frame while the session goes away」(logind がマスターを先に外した)は 10 回とも出て、前の S6a(10-07)にもある形。最後の往復の 20 秒後に「the VT round trips are done」で自分で終わった(要約の「how it ended: no line tells」は、この行を終わり方として数えていないため)。kokewm.log には、libinput がキーボード(Varmilo)について出した「event processing lagging behind by 198ms」と「242ms」の 2 行もある(時刻のない行。いつかは分からない。ここには入れていない)。往復の先の VT2 はテキストのログイン(logind のセッション 13)で、10 回とも kokeWM はテキストのコンソールに VT を渡した。**Wayfire は、1 回目の往復の間にユーザーが手で Wayfire の VT に移ったときに戻れず、壊れた**(下。kokeWM の回帰ではない)。
- s6-dpms: ユーザーが `sh dpms.sh` を始めたのは開始の約 12 分後(最初の kokectl は 17:36:38)。40 個の kokectl は 17:36:38–17:41:29、スクリプトの `done` は 17:41:39 ごろ。最後の入れ(17:41:29)から TERM までの約 158 秒、DP-2 と HDMI-A-2 は毎 refresh 描いた(9470 フレームずつ)。DP-4 は描くものがなく、試みは skipped だけ。kokeWM の census は 15 分の 1 回と終了の 1 回で、RSS 59.6 → 60.4 MB、fds 108 → 114。

## s6-dpms の終了コード 124

- ユーザー(チャット、2026-10-08):「done が出た後に、Super+Shift+E を押していません。」
- ログもそのとおり: 終了のバインドの 1 回目の INFO「press the exit binding again within 2 s to exit」も、2 回目の「exiting on a binding」もない。`done` の後も 3 つの head は動いたままで、17:44:08.97(UTC 08:44:08.97)に `timeout` の 1200 秒の TERM で INFO「exiting on a signal signal=SIGTERM」、kokeWM 自身は `exit status=0 … census=ok` で終わり、HDR の戻しを読み直した(`color restore ok connector=521`、Default、メタデータなし、max bpc 8、link good)。`timeout` が 124 を返した。
- `tty-run.sh` の規則では、バインドで終わる実行は終了コード 0 とバインドの行が要るので、この実行は数えない(要約の「WARNING: kokewm ended on a signal (a way out): this run does not count」)。ただし DPMS の部分(40 個の kokectl、40 の切りと入れ、HDR の色)は終わっていた。DPMS の見た目(各モニタが戻るまでの時間、入れた後の DP-2 の HDR の色)についての目視の報告は記録がない。

## Wayfire への引き継ぎ(Wayfire が壊れた件。原因が分かった)

kokeWM のログには何も出ていない。2026-10-08 の夕方に、システムのジャーナル(読むだけ。Wayfire、logind、gdm、カーネルの行。ここには入れていない)、logind のセッションのファイル(`/run/systemd/sessions/`。読むだけで、D-Bus は使っていない)、各実行の `kokewm.log`、`hotplug.log`、`desktop.log`、Wayfire の wlroots 0.20.2 のソース、カーネルのソース(手元の 6.17.9 の木。動いているカーネルは 7.2.2)、wlroots の git の履歴で調べた。

**結論**: 原因は 2 つあり、どちらも kokeWM の 96b6baf の変更ではない。

1. **Wayfire の wlroots 0.20.2 が、VT の pause をまたいで古い CRTC の割り当てを持ち越した**(wlroots の 0.19 からの回帰)。Wayfire はこの日、自分で割り当てを変えていた(DP-2 を CRTC 269、HDMI-A-2 を 387、DP-4 を 151)。テキストの VT で fbcon が自分の割り当て(DP-2 を 151、HDMI-A-2 を 269、DP-4 を 387)に戻し、kokeWM はそれを読んでそのまま使った。Wayfire の記録とカーネルの割り当てが 3 つの巡回になり、Wayfire の 1 コネクタずつの commit はどれも EINVAL で断られる。
2. **`tty-run.sh` がデスクトップの VT を取り違えた**。VT2 は Wayfire でなくテキストのログインで、10 回の引き継ぎはどれもテキストのコンソールに行った。「9.4 秒の遅れ」は、ユーザーが手で Wayfire の VT に移るまでの時間。

kokeWM がなくても、この状態の Wayfire → テキストの VT → Wayfire の往復で同じように壊れる(推論。kokeWM なしでは試していない)。bb9ee94 でも同じ状態からは同じになる。10-07 に壊れなかったのは、Wayfire の割り当てがたまたま fbcon と同じ(151/269/387)だったから。

### 起きたこと(JST)

1. 17:13:59 ユーザーが Wayfire(logind のセッション 14、PID 1831078。10-08 02:52 に U4 の後で始まった)から tty3 へ移った。これがこの Wayfire の最初の pause で、「Disabling seat」の後に「connector DP-2: Failed to disable CRTC 269」「HDMI-A-2: … 387」「DP-4: … 151」を出した。
2. tty3 で fbcon が自分の割り当てに戻した。kokeWM の起動の読み(s5a-check の 17:14:27.885、s6-vt-auto の 17:14:37.414。どちらも modeset の前)は、DP-2 `current_crtc=Some(151)`、HDMI-A-2 `Some(269)`、DP-4 `Some(387)`。s6-vt-auto の起動の行 `vrr_enabled=true connector=544`(HDMI-A-2。CRTC 269)は、Wayfire が DP-2(VRR を使う唯一の出力)を CRTC 269 で駆動していた跡(10-07 の同じ行は `connector=521`、CRTC 151)。kokeWM はコネクタの今の CRTC を保つ(`output_choice.rs` の `crtc_to_drive`。bb9ee94 から変わっていない)ので、両日とも 521/151、544/269、548/387 で駆動した。
3. 17:14:57.66 kokeWM が VT2 に切り替えた(`switching to VT vt=2 n=1`)。VT2 はセッション 13(tty2 のテキストのログイン)。テキストの VT に入ると fbcon が fbdev の復元を強制するので、libseat の装置の close の間が 184 ms 空いた(切り替えから Disable の callback まで 210 ms。10-07 は 27–33 ms で、間は 5–9 ms)。10-07 には Wayfire の VT に入るたびに 7 ms 以内に出た gdm の警告(「GLib: Source ID … was not found」)がない。17:14:57.87 に `session paused n=1`。
4. 17:15:07.12 ユーザーが手で Wayfire の VT に移った(gdm の警告が 17:15:07.119、synthetic の uevent がその 3.9 ms 後)。Wayfire の「Enabling seat」は 17:15:07.25 で、切り替えの 125 ms 後(これまでの引き継ぎは 0.090–0.135 秒)。
5. 17:15:08 から、Wayfire の 3 つの出力の commit がすべて断られた: DP-2 の「Failed to change adaptive sync」と「Swapchain for output 'DP-2' failed test」、atomic.c の「Invalid argument」(DP-2 8 回、HDMI-A-2 4 回、DP-4 3 回)、17:15:08.88 に 3 つとも「Failed to configure primary output swapchain」。その後は DP-2 の swapchain の試しの失敗が 17:46:37 まで続いた(1 秒に約 3 万 3 千行。journald が 30 秒ごとに約 73 万–100 万行を抑えた)。Wayfire はこの後、seat の行を一度も出していない。
6. ユーザーの動き(カーネルの SysRq の行、gdm の警告、uevent から): 17:16:12 SysRq+R、17:16:14 VT1(gdm のグリーター。セッション 15)、17:16:18.9 Wayfire の VT、17:16:24 VT1、17:16:29 SysRq+R、17:16:30.6 tty2、17:16:31.8 VT3。kokeWM は 17:16:31.91 に Enable の callback を受け、147 ms 後に `session activated n=1`(10-07 は約 800 ms。波 9 の probe しないコネクタの読み)。
7. 往復 2–10 も kokeWM はテキストの VT2 に切り替え(どれも 167–185 ms の止まり、gdm の警告なし)、5–96 秒後に戻った。Wayfire には一度も届いていない。
8. セッションの後、17:46:58–17:47:01 にグリーターのセッションと Wayfire のセッションが終わり、17:47:01 に Wayfire とそのクライアントのプロセスがコアダンプの信号(SIGQUIT)で終わった(カーネルの「over core_pipe_limit, skipping core dump」の行)。セッション 14 は 17:47:01.558 にログアウトした。ユーザーは 17:47:20 にログインし直した(セッション 20、tty4)。

### Wayfire の commit が断られたわけ

- **wlroots 0.20.2**(Wayfire 0.11.0 の subproject。行番号はその木):
  - pause で、接続中のコネクタの出力をすべて壊す(`backend/drm/backend.c` の `handle_session_active`、108–125 行)。出力を壊すと `dealloc_crtc` が CRTC を切る commit を出すが、session はもう inactive なので、`drm_connector_commit_state` は何も出さずに false を返す(`backend/drm/drm.c:929-931`)。`dealloc_crtc`(1372–1389 行)は「Failed to disable CRTC」を出すだけで `conn->crtc` を残す(`conn->crtc = NULL` は切る commit が通ったときだけ。604 行)。
  - resume は `scan_drm_connectors` だけ。コネクタの今の CRTC をカーネルから読むのはコネクタを作るとき(1585 行)だけで、CRTC を選び直すのは持っていないとき(`drm_connector_alloc_crtc`、1056–1063 行)だけ。だから resume の後も、pause の前の割り当てで commit する。
  - 0.18 までは、resume で `restore_drm_device` が `skip_reset_for_restore` でカーネルの今の割り当てと比べ、違えば全部を reset してから点け直していた(MR !3967。別のマスターが割り当てを入れ替えた場合のため)。upstream のコミット 0f255b46「backend/drm: Remove automatic reset on VT switch」(2024-10-28、0.19.0 から)がこれを消した。コミットの文は「activate のときの走査がコネクタを見つけ直す」とするが、コネクタの物は残るので、古い `conn->crtc` も残る。
- **カーネル**: コネクタを別の CRTC に移す commit は、元の CRTC が有効のままコネクタがなくなる(`drm_atomic_helper.c:693-697`、`enabled/connectors mismatch`)か、1 つの CRTC に 2 つのコネクタが乗る(clone の検査)ので、EINVAL になる。Wayfire の記録(DP-2 → 269、HDMI-A-2 → 387、DP-4 → 151)とカーネルの割り当て(151、269、387)は 3 つの巡回なので、1 コネクタずつのどの commit も、試しでも本物でも、ALLOW_MODESET の有無によらず通らない。SDR の出力まで 3 つとも断られたこと、DP-2 だけ「adaptive sync」が出たこと(VRR を使う唯一の出力の最初の試し)、`desktop.log` に「Modesetting with」がないこと(modeset の試しも断られた)と合う。
- **fbcon**: テキストの VT(KD_TEXT)に入ると、fbdev の復元を強制する(`drm_fb_helper.c:1358`)。その set_config はコネクタを動かし、空いた CRTC を切るので、割り当てをいつでも変えうる。この機械の fbcon の割り当ては DP-2 151、HDMI-A-2 269、DP-4 387。
- **Wayfire の割り当てが変わったわけ**: 10-08 の 09:23:45 の DPMS の切り(3 つとも)、09:23:53–58 の HDMI-A-2(AV アンプ)の 2 回の抜けと戻り、15:22:28–29 の DP-2 の抜けと戻り。そのたびに wlroots は `conn->crtc` を外して選び直す(`realloc_crtcs`、1399–1511 行)。10-07 の Wayfire の pause の行(セッション 1 の 06:40–06:47 と、セッション 8 の 20:55)は、どれも DP-2 151、HDMI-A-2 269、DP-4 387 で、fbcon と同じだった。だから 10-07 の 10 回は戻れた。
- m1a-plan の段階 4 の計画の 1.3(「CRTC の割り当て」)が書いた形そのもの(戻った wlroots は前と同じ CRTC を使うので、割り当てが変わると Wayfire の modeset が EINVAL になりうる)。kokeWM はそのために今の CRTC を保つ。今回、割り当てを変えたのは kokeWM でなく、Wayfire 自身(日中)と fbcon(tty3)。

### VT を取り違えたわけ

- 96b6baf の `scripts/tty-run.sh` の `find_desktop_vt`(580–597 行)は、uid 1000 の最初の `Type=wayland` のセッションの `VTNr` を返し、`State` を見ない。
- logind のセッションのファイル: セッション 1 は `TYPE=wayland`、`SERVICE=gdm-autologin`、`VTNR=2`、`STATE=closing`(10-07 20:51:42 にログアウトし、プロセスの終わりを待ったまま)。セッション 13 は `TYPE=tty`、`TTY=tty2`、`VTNR=2`、`STATE=online`(10-07 21:46:41 の tty2 のログイン)。今のデスクトップ(セッション 20)は `VTNR=4`。セッション 14 の VT はジャーナルにない(VT4 と推定。セッション 20 の VT と gdm の警告の形から)。
- `cmd.txt` は 10-07 と同じ `--tty-vt-roundtrip 2:20s:10`。10-07 の VT2 は、まだセッション 1 の Wayfire だった。
- 同じ VT2 が、`tty-run.sh` の要約と手順の抜け方(「Ctrl+Alt+F2(デスクトップ)」)にも入る。テキストの VT は色を書き直さないので、HDR の実行で固まったときの抜け道にもならない。

### これまでとの比べ

- この機械の TTY の実行で kokeWM が Wayfire に VT を返したのは、2026-10-01 から 10-07 まで 9 つの実行で 28 回あり、Wayfire の atomic commit の「Invalid argument」は一度もない(各実行の `desktop.log`)。10-07 の s6-vt-auto(bb9ee94)は 10 回とも約 0.1 秒で受け取り、出力を作り直した(誤りの行はいつもの「Failed to disable CRTC」などだけ)。
- 10-07 から 10-08 の間に、mesa、vulkan-intel、wayfire、wlroots、カーネル、systemd、gdm の更新はない(pacman のログ)。
- 切り替えから Disable の callback までと、close の間の最大: 10-01–10-03 の往復は 6–7 ms、10-07 の s6-vt-auto は 27–33 ms(間 5–9 ms)、10-08 は 10 回とも 175–210 ms(間 167–185 ms)。前に 183 ms の間が出たのは 10-06 の s5-desk の 2 回目(44cbabb)だけで、ユーザーがテキストの VT1 に移ったとき。

### 確かでないところ

- Wayfire の resume のときの記録(wlroots の DEBUG の「Current CRTC」、`drm.c:1632`)はジャーナルにない。pause の行とコードから推した。
- カーネルの拒否の行(`enabled/connectors mismatch` か clone の検査)は、drm.debug が切だったので取れていない。
- セッション 14 の VT は VT4 と推定(VT2 でないことは確か)。
- ログインし直した Wayfire がいつも fbcon と同じ割り当てを受け継ぐか(10-07 の夜のセッション 8 はそうだった)。

### kokeWM の側(何の証拠として使えるか)

- 引き継ぎの先がテキストの VT だったので、s6-vt-auto は Wayfire への引き継ぎの証拠にならない。kokeWM の pause と resume の証拠としては使える(B3-01、B3-07): 10 回の止まりと戻り、`census after resume changes=[]` が 10 回。止まる前の「KMS refused a frame while the session goes away」は 10-07 と同じ形。止まっている間はマスターでなく、udev の change ごとの probe しないコネクタの読みだけで、KMS を書いていない(10-08 の 1 回目の停止では読みが 7 回、10-07 の 1 回目は 1 回。ユーザーの VT の移りの数)。WARN の組(`Unable to become drm master` 2、`Failed to destroy old mode property blob` 33)、割り当て、mode は 10-07 と同じ。kokeWM が止まった後の KMS の状態(プレーン、CRTC とコネクタのプロパティ)は記録していない。
- 10-07 との違い(壊れたこととは関係ない): resume が約 800 ms から 147 ms に縮んだ(上の 6)。activation n=1 では色の書き手が commit した(直前に gdm のグリーターの mutter が head を駆動した)。n=2–10 は 10-07 と同じく「KMS reports the color state already」。VRR_ENABLED は n=1 から 0 のまま(10-07 は往復のたびに Wayfire が DP-2 に VRR を入れていた)。

### 扱い(2026-10-08。`docs/design/m2-codex-review.md` の 14 章の 4)

- **A**(マージの前): `find_desktop_vt` が `State` が online か active で `Class=user` のセッションだけを取る。デスクトップの VT にほかの生きたセッション(テキストのログインなど)があれば、事前の検査で FAIL にする。赤の試験: 偽の `loginctl`(セッション 1 は wayland で closing の VT2、13 は tty で online の VT2、14 は wayland で online の VT4)で、直す前の `find_desktop_vt` は 2 を返した。入れた(2026-10-08。今は 4。この機械の dry run はセッション 20 の VT4 を選ぶ)。Codex の R3 の後(R3-01)、ユーザーの生きた Wayland のセッションがちょうど 1 つのときだけ VT を返し、事前の検査もそれがちょうど 1 つでほかがないときだけ通す(同じ VT の 2 つのセッションも分からないとする)。
- **C**(マージの前): `desktop.log` の grep に Wayfire の出力の行(`types/output`、`wayfire/src/(core/)?output`)を足し、同じ行の繰り返しは最初の 20 行と数の行に縮める。この実行のときは swapchain の試しの失敗と adaptive sync の行が落ち、`desktop.log` は 149 行で「Enabling seat」が 1 回だけだった。入れた(2026-10-08)。Codex の R3 の後(R3-02)、行はメッセージの文でなく出どころで選ぶ(logind はジャーナルの識別子、Wayfire は重さと時刻のすぐ後のソースの位置)。この実行の 149 行はどれも残る。
- A と C の中身と試験は `docs/design/m2-codex-review.md` の 14 章の 4、`docs/architecture.md` の `tty-run.sh` の項。
- **B**(M3-0 の Z12): デスクトップとの往復のある実行の前の門。デスクトップの最後の pause の「Failed to disable CRTC」の行と、kokeWM の起動の `current_crtc` を比べ、違えば FAIL にしてデスクトップのログインし直しを促す。
- **D**(任意。M3-0 でユーザーと決める): kokeWM が自分で始める VT の切り替えの前に、まだマスターのうちに、すべてのコネクタを CRTC から外す 1 つの commit。kokeWM から wlroots 0.19 以降へ直に渡すときだけ効き、テキストの VT を通る道や SysRq、logind の切り替えには効かない。
- wlroots への報告はユーザーが決める(草案は git の外の `target/premerge/wlroots-report-draft.md`)。
- ふだんの使い方への注: 今の Wayfire も、DPMS や hotplug で割り当てが変わった後にテキストの VT へ移って戻ると、kokeWM と関係なく、同じく戻れなくなりうる。そのときは、テキストの VT からデスクトップのセッションを終わらせてログインし直す。

## ファイル

- `runs.tar.xz`(一覧は `tar -tJf runs.tar.xz`、1 つを読むには `tar -xJOf runs.tar.xz <パス>`): 3 つの実行のディレクトリ。それぞれ `summary.txt`(tty-run.sh の要約)、`cmd.txt`(kokewm の argv と環境の変数。`PATH` は実行の `bin/` の後を `...` にした)、`start.txt`、`exit-code`、`config.toml`、`outputs.toml`、`kokewm.log`、`hotplug.log`(カーネルの DRM の uevent)、`state-before.txt` と `state-after.txt`(VT とコネクタの sysfs の写し)。s6-dpms には `kokectl.log` も。
- `kokewm.log` は kokeWM 自身の行(時刻で始まる行)だけにした。除いたのは、kokeWM が起動したクライアントの標準エラー(foot の warn と Broken pipe、vkcube の「Selected GPU」)と、上の libinput の 2 行。
- 入れなかったもの: `env.txt`、`stats.log`(大きい。s6-vt-auto 11 MB、s6-dpms 27 MB。上の数は `summary.txt` と、統合担当が `stats.log` から数えたもの)、`stdout.log`、`kernel.log`、`desktop.log`(logind と Wayfire の行)、`session-*.txt`、`check-config.txt`、`dpms.sh`、`tty-run.sh` と `bin/` の写し、`rt/`、pid、空の `cleanup.txt` と `dbus.log`。システムのジャーナルからは何も写していない。
- 私的なデータ: 残した行にクリップボードの中身、URL、打った文字、窓の題はない。パスはリポジトリの中だけ。入力の装置の名前(libinput の INFO)とモニタのシリアルは、S5 と S6 の証拠と同じく入っている(m2-plan 15.9 の決定)。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: モニタのシリアル(3 つの `kokewm.log` と 1 つの `summary.txt`、4 か所)は EDID の fixtures と同じ形(`MASKEDSERIAL4`)に、ホームのディレクトリのパス(3 つの `cmd.txt` と 2 つの `kokewm.log`、25 か所)は `~` で始まる形にした。上の「モニタのシリアルは…入っている」は、この日から当たらない(S5 と S6 の証拠も同じく伏せた)。入力の装置の名前は変えていない。tar の所有者はもとから 0/0。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
