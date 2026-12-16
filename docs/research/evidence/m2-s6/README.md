# S6a と S6b: M2 の TTY のセッション(2026-10-07)

ユーザーが 2026-10-07 の 06:41–07:36 JST に、VT のログインから `scripts/tty-run.sh` で S6a(s6-vt-auto、s6-vt-bind、s6-suspend、s6-dpms、s6-hotplug、s6-scale、s6-hdr-144、s6-hdr-on、s6-hdr-restart、s6-media)と S6b(s6-ime、s6-policy)を回した。被験体は bb9ee94 の session のビルド(ビルドの ID `bb9ee940ae74-e3b0c44298fc-e3b0c44298fc`。`target/tty-subject/session/`)。計画は `docs/design/m2-plan.md` の 7.5 と 7.6、結果と直しは 15.10。

| 実行 | 内容 | 終了コード | 主な数(要約) |
|---|---|---|---|
| `20261007-064155-s6-vt-auto` | `--tty-vt-roundtrip` で VT の往復 10 回、約 5 分 | 0 | `census after resume changes=[]` が 10 回、modeset 11(1 + resume)。取りこぼし DP-2 4 / 31397 |
| `20261007-064655-s6-vt-bind` | バインドで VT の往復 2 回 | 0 | `changes=[]` が 2 回、modeset 3 |
| `20261007-064741-s6-suspend` | `rtcwake` の suspend 10 回、約 10 分 | 0 | 起床 10、head が戻った 30、捨てたフリップ 0。WARN「flip pending for 1s」が 10 行 |
| `20261007-070155-s6-dpms` | DP-2 を 60 Hz の HDR で、`kokectl output '*' power off` → on を 10 回、DP-2 だけを 10 回 | 0 | head の切り 40、入れ 40。kokectl 40 個がどれも 0 で終わった |
| `20261007-070802-s6-hotplug` | DP-4 の電源ボタン、AV アンプ(HDMI-A-2)の入り切り 2 回、DP-4 のケーブルの抜き差し 1 回 | 0 | DRM の hotplug 18、monitors gone 5、come 5(アンプの 4 回は出力の作り直し、DP-4 のケーブルが 1 回)。WARN「flip pending for 1s」が 3 行 |
| `20261007-071418-s6-scale` | `kokectl output … scale` で DP-2 と DP-4 のスケールを回す | 0 | kokectl 29 個(出力の変更 27)、どれも 0 で終わった |
| `20261007-071632-s6-hdr-144` | 144 Hz の DP-2 に `hdr on` | 0 | 理由つきで断られた(`hdr_max_refresh_hz` の 60 Hz) |
| `20261007-071704-s6-hdr-on` | DP-2 を 60 Hz にして `hdr on --save` | 0 | XR30 の scanout、終了で SDR に戻して読み直した |
| `20261007-071740-s6-hdr-restart` | 起動し直し(HDR で始まる)、`hdr off --save` | 0 | 起動で BT2020 と PQ のメタデータ、off の後は SDR |
| `20261007-071805-s6-media` | mpv(`testsrc2` の 1080p 60 fps、`--video-sync=display-resample`)と vkcube、10 分 | **3** | 終了の census の検査が落ちた(`surfaces 0 -> 1`、`gpu.image.imported_dmabuf 0 -> 2`、`vk_smithay.dmabuf_cache 0 -> 2`)。mpv は kokeWM の後も残り TERM、KILL が要った(`cleanup.txt`) |
| `20261007-072832-s6-ime` | fcitx5-skk(設定と辞書の写し)で foot、gtk4-demo、thunderbird、dolphin、firefox、chromium、Electron、`kokectl ime restart` 1 回 | 0 | InputMethod の起動 2(再起動 1)。取りこぼし DP-2 476 / 6882(363 は遅れて始まった) |
| `20261007-073334-s6-policy` | C# の既定のポリシー、ホストを pid ファイルで 6 回 SIGKILL、`kokectl policy restart` 1 回 | 0 | PolicyHost の起動 8、終わり 7。毎回 0.5–1 秒で戻り、宣言 15、断り 0 |

- 12 のうち 11 が `exit status=0 gpu=idle census=ok validation_errors=0 … device=destroyed`。s6-media は `exit status=3 … census=failed`。許可リストの外の WARN / ERROR は s6-suspend の 10 行と s6-hotplug の 3 行(WARN「flip pending for 1s」)と s6-media の ERROR「census check failed」だけ。
- 設定(`config.toml`): jp の pc105、Super が Mod、付録 A のバインド、X は satellite。S6a は IME が切、S6b は fcitx5-skk(`[ime] command` が写しの XDG のディレクトリを指す。写しの中身はここにない)。`outputs.toml`: HDMI-A-2(0,360)、DP-2(1920,0、144 Hz か 60 Hz、1.5)、DP-4(4480,360)。s6-hdr-restart の `outputs.toml` は `--save` が書いたモニタごとの項目を持つ。

## ユーザーの報告

`notes.log` はどの実行にもない(メモの窓に何も書かれなかった)。セッションの後にユーザーが伝えたこと:
1. DP-4 の電源ボタンでは窓が動かず、動いたのはケーブルを抜いた 1 回だけ。ケーブルの抜き差しは端子が傷むので 1 回にしたい。
2. AV アンプの電源を入り切りすると、窓が一瞬ほかのモニタへ移った。
3. 動画(mpv)は DP-2 とそれ以外で再生の速さとフレームレートが違い、60 Hz の出力にいるか半分以上かかるとコマが落ちる。
4. 窓の大部分が境目を越えてから描き直される(スケールが変わる)のは問題ない(波 8 の「動かしている間も切り替える」の確かめ)。
5. dolphin の Shift+Del の確認のダイアログが dolphin の後ろに、キーボードなしで出た。
6. C# のポリシーは kill しても戻った。

決定(2026-10-07): Smithay の kokeWM の patch の 4 つ目の項目(blocker が止めたまま落ちた commit の release point を signal する)は入れる。

## 見つけたことと直した所(M2 の波 9。15.10)

- **AV アンプで窓が移った**(報告 2、s6-hotplug): 4 回の切断(2.06、2.13、2.06、2.20 秒)はどれも 5 秒の落ち着きの内だったが、戻ったコネクタの EDID が物理の大きさを 0x0 と 530x300 で交互に述べ(識別、HDR のシンク、41 のモードは同じ)、`HeadFacts::shows_same_monitor` がそれを別のモニタとして戻りの 2.5 秒後に出力を作り直した(kokewm.log の INFO「head connected with another monitor」と output=4..7)。直した所: 大きさは両方の読みが述べるときだけ比べる(`app::tty::outputs`)。
- **DP-4 の電源ボタン**(報告 1): `hotplug.log` の CONNECTOR=548 の uevent は抜く前に約 0.72 秒の間の 4 組。読みはつながったままか、0.7 秒だけ切断で、束ねは何も変わらないとみた(BenQ GW2480 の振る舞い、5 秒の落ち着きのとおり)。ケーブルの 1 回は 5 秒後に去り、挿して 2.5 秒後に来た。直した所: s6-hotplug の手順を電源ボタン 3 回、アンプ 2 回(窓は動かない)、ケーブル 1 回に(`scripts/tty-run.sh`、tty_report の `Exercise::Hotplug { gone, kept }`)。
- **WARN「flip pending for 1s」**: s6-suspend の 10 行のうち 9 行は起床の前に眠る前のフリップを終えたときに出た(freeze と resume の単調時計の時間)。起床をまたいだものは INFO「flip pending across a suspend for 1s」にした(`app::wake`、`app::tty::wake`)。残りの 1 行と s6-hotplug の 3 行は、コネクタの読みが 0.676–0.824 秒ずつループを止めた後だった(HDMI-A-2 がつながっている間。drm-rs の読みが mode のないコネクタをいつもカーネルに probe させていた)。直した所: `backend::tty::card::ConnectorReading`(drm-ffi で mode 1 つ分の場所を渡し、probe しない)。
- **mpv の速さとコマ落ち**(報告 3、s6-media): mpv は最後に `wl_surface.enter` した出力の refresh を表示の速さにするが、kokeWM は境目の窓を 1.5 倍のヒステリシスで選んだ窓の出力で歩調をとり、enter は窓の動いた順だった。60 Hz の head は mpv がいる間毎秒 60 のフレームを出していた(DP-4 で 59–198 秒に 8093、飛ばし 0)。直した所: 窓の surface が最後に enter する出力を窓の出力にする(`app::windows::enter_order`)。
- **s6-media の終了コード 3**: `app::idle` が inhibitor の surface を強く持ち、mpv が inhibitor を destroy せずに終わると、その surface と fifo で止まった 2 つの commit の dmabuf が次のループの反復まで残り、反復を回さない終了の census の検査に引っかかった。直した所: `Weak<WlSurface>` で持つ。
- **mpv が終わらなかった**: mpv の vo のスレッドが `DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT` で、Smithay 928d4a9 が surface と一緒に落として signal しなかった release point を待った。直した所: `third_party/smithay` の patch の 4 つ目の項目。
- **dolphin のダイアログ**(報告 5、s6-ime): Shift は打つことを終えないので Del は打鍵で、1 秒の内に map した KIO の確認(dolphin を親にする)を第 6 波のフォーカスの防ぎが止め、フォーカスの窓の後ろに置いた。kokewm.log にこの行はない(DEBUG だった)。直した所: `app::activation`(親をたどるとフォーカスの窓に着く窓は防がない。防いだときは INFO)、`wm::stack`(窓の家族を一続きに、親を後ろに)、C# の `Koke.Policy.Sdk` の `Changes` と `Stacking`。

## mpv の数(s6-media の `stdout.log` から。stdout.log はここに入れていない)

mpv の状態の行 `V: 経過 / … DS: 比/delayed` を動画の 1 秒ごとに読んだ(比は表示の refresh と動画の速さの比、delayed は遅れて出したフレームの数)。

| 動画の時刻 V | 比 | delayed | そのとき |
|---|---|---|---|
| 0–6 秒 | 2.40 | 0 → 3 | DP-2(144 Hz) |
| 7–64 秒 | 1.00 と 2.40 を行き来(間に 1.2–2.1) | 5 → 114 | ユーザーが窓を出力の間で動かしていた。1.00 の間は毎秒 2.5–3、2.40 の間は毎秒 0.3 ほど |
| 65–173 秒 | 1.00 | 118 → 433(毎秒約 2.9) | 60 Hz の head |
| 174–179 秒 | 1.21–2.17 | 435 → 448 | 動かしていた |
| 180–584 秒 | 2.36–2.40 | 448 → 503(毎秒約 0.13) | DP-2 |

- 600 秒の実時間で V は 584 秒(9:44)にしか進まなかった。終わりの行は `DS: 2.3800/503`。
- 一時の計り(本物の mpv 0.41 と Mesa 26.2 を 144 Hz と 60 Hz の偽の 2 head の TTY のループで、8 秒ずつ): 歩調と mpv の思う出力が合えば delayed は 8 秒に 0–2、歩調 144 Hz で mpv が 60 Hz と思うと +64–69 で 2.4 倍速、逆は +27–28 で 0.5 倍速(約 25 秒、mpv の見積もりが勝つまで)。直した後は 9 つの局面すべてで +0–2、比は歩調の出力の比(1.0 か 2.4)、8 秒に 8 秒進んだ。
- 比 1.00 の間に一様に毎秒約 3 の delayed(V 65–173 秒は約 1 倍速)は、計りでは再現しなかった(合っていれば 0)。

## ファイル

- `runs.tar.xz`(一覧は `tar -tJf runs.tar.xz`、1 つを読むには `tar -xJOf runs.tar.xz <パス>`): 12 の実行のディレクトリ。それぞれ `summary.txt`(tty-run.sh の要約)、`cmd.txt`(kokewm の argv と環境の変数)、`config.toml`、`outputs.toml`、`hotplug.log`(カーネルの DRM の uevent)、`exit-code`、`kokewm.log`。kokectl を使った実行(s6-dpms、s6-scale、s6-hdr の 3 つ、s6-ime、s6-policy)には `kokectl.log` も。`notes.log` はどの実行にもない。
- 入れなかったもの: `env.txt`、`rt/`、`kernel.log`、`state-*.txt`、`session-*.txt`、`desktop.log`、`stats.log`(大きい)、`stdout.log`(mpv の数は上に写した)、`im-copies.txt`(ユーザーの辞書のファイルの一覧)、s6-ime の `ff/`、`chromium/`、`tb/`、`electron/`、`electron-app/`(使い捨てのプロファイル)、`page.html`、`notes.sh`、`dpms.sh`、`scale.sh`、`hotplug-watch.sh`、`tty-run.sh` と `bin/` の写し、`check-config.txt`、`start.txt`、`cleanup.txt`、`census-*.txt`、`suspend.log`、`dbus.log`、pid。fcitx5 の写し(`target/tty-sessions/…/xdg/`)からは何も入れていない。
- 私的なデータ: `kokewm.log` は kokeWM 自身の行(時刻で始まる行と、s6-media の census の検査の差の 3 行)だけにした。除いたのは kokeWM が起動したクライアントの標準エラー(foot、vkcube、s6-ime の fcitx5、thunderbird、firefox、chromium、Electron、s6-policy の dolphin など)。s6-ime では 367 行のうち 198 行がそれで、fcitx5 の読んだアドオンや辞書の行を含みうるので除いた。残した行にクリップボードの中身、URL、打った文字、窓の題はない(計画 3 の 40)。パスはリポジトリの中だけ。入力の装置の名前(libinput の INFO)とモニタのシリアルは、S5 の証拠と同じく入っている(15.9 の決定)。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: モニタのシリアル(12 の `kokewm.log`、13 か所)は EDID の fixtures と同じ形(`MASKEDSERIAL4`)に、ユーザーの `PATH` の全体を持っていた `PATH` の値(12 の `cmd.txt`、12 か所)は実行の `bin/` の後を `...` に(m2-premerge と同じ形)、ホームのディレクトリのパス(`cmd.txt`、`kokewm.log` と 2 つの `config.toml`、148 か所)は `~` で始まる形にした。上の「モニタのシリアルは…入っている」は、この日から当たらない。入力の装置の名前は変えていない。tar の所有者はもとから 0/0。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
