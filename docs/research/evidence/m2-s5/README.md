# S5a と S5: M2 の TTY のセッション(2026-10-06)

ユーザーが 2026-10-06 の 23:40–00:00 JST に、VT3 のログインから `scripts/tty-run.sh` で S5a(s5a-check、s5a-60hz、s5a-144hz)と S5(s5-desk、s5-x、s5-game)を回した(Wayfire は VT2)。被験体は 44cbabb の debug ビルド(ビルドの ID `44cbabb6f891-e3b0c44298fc-e3b0c44298fc`。`target/tty-subject/debug/`)。計画は `docs/design/m2-plan.md` の 7.2 と 7.3、結果と直しは 15.9。

| 実行 | 内容 | 終了コード | 主な数(要約) |
|---|---|---|---|
| `20261006-234041-s5a-check` | `--tty-check`、10 秒 | 0 | 3 つのモニタの EDID の識別が `outputs.toml` の 3 つの `[[output]]` に合う |
| `20261006-234049-s5a-60hz` | 3 出力を 60 Hz、foot、VT の往復 1 回、約 3 分 | 0 | 取りこぼし DP-2 14 / 765、HDMI-A-2 1 / 225、DP-4 0 / 93。census after resume `app.output_globals: count 3 -> 6` |
| `20261006-234431-s5a-144hz` | DP-2 を 144 Hz、foot、VT の往復 1 回、約 40 秒 | 0 | 取りこぼし DP-2 8 / 165、ほか 0。census after resume `3 -> 6` |
| `20261006-234757-s5-desk` | 3 出力(DP-2 は 144 Hz の 1.5)、waybar、mako、foot 2 つ(1 つはメモ)、firefox と chromium(使い捨てのプロファイル)、thunar、dolphin、cliphist、swaylock、VT の往復 2 回、9 分 | 0 | 取りこぼし DP-2 3196 / 13126、HDMI-A-2 590 / 1861、DP-4 630 / 2142。許可リストの外 9 行(popup の ERROR)。census after resume `3 -> 6`、`6 -> 3` |
| `20261006-235718-s5-x` | xterm と xeyes(xwayland-satellite)、約 30 秒 | 0 | 取りこぼし DP-2 25 / 738 |
| `20261006-235800-s5-game` | foot と xterm、ユーザーがそこから起動したもの(wofi 2 回、alacritty 1 回がログにある。どのゲームかは記録にない)、約 2 分 | 0 | 取りこぼし DP-2 221 / 11734、HDMI-A-2 6 / 358 |

- 6 つとも `exit status=0 gpu=idle census=ok validation_errors=0 … device=destroyed`。許可リストの外の WARN / ERROR は s5-desk の 9 行だけ。要約の数える DRM の hotplug は 6 つとも 0。
- 設定(`config.toml`): jp の pc105、Super が Mod、付録 A のバインドと dolphin(Mod+F)、swaylock(`when_locked`)、音量。IME は切(S6b のもの)、X は satellite、DPMS は切。`outputs.toml`: HDMI-A-2(0,360)、DP-2(1920,0、144 Hz か 60 Hz、1.5)、DP-4(4480,360)。

## 見たこと(計画 7.2 と 7.3)

- s5a: modeset が通る、3 出力の境目、カーソル、foot に打つ、バインドで VT の往復、Mod+Shift+E を 2 回で終わる。止める点には当たらなかった。
- s5-desk: 境目、くっきり、カーソル、メニュー、移動とリサイズ、バインド、VT の往復、クリップボード(cliphist)、lock と解除、通知、DnD。
- s5-x: satellite が最初の X の接続で起きる、打てる。s5-game: マウスルック。
- 計画の「VT の往復 3 回」は s5-desk で 2 回だった。

## ユーザーのメモと決定

s5-desk のメモ(`notes.log`、UTC の時刻つき。英語のまま):
- 14:53Z: dolphin から別の dolphin への drag and drop が効かない。同じ窓の中と chromium へは効く。thunar へ落とすと「Error when getting information for file …/s5-desk/kokewm.pid: no such file or directory」。
- 14:55Z: 窓を 1.5 の出力へ引くと、引いている間(別の出力にかかっている間)はぼやけ、マウスを離すとくっきり描き直す(アプリによっては組み直す)。
- 14:55Z: クリップボードと通知は動く。14:56Z: swaylock は動く。14:56Z: VT の切り替えは動く。

決定(2026-10-07): ぼやけは計画 3 の 17(移動の間はスケールを送らず、落としたときに決める)のとおりだった。ユーザーは「動かしている間も切り替える」と決めた。3 の 17 を書き換えた。

## 見つけたことと直した所(M2 の波 8。15.9)

- **VT の往復で出力と `wl_output` の global を作り直していた**(s5a-60hz、s5a-144hz、s5-desk): 別の VT の Wayfire がコネクタを probe し直すと、同じモニタのモードの一覧が増える(DP-2 に 720x576@50 など)。activate の読み直しで hotplug がそれを別のモニタとして扱い、3 つの head を消して作り直した(kokewm.log の INFO「head connected with another monitor」が 3 つ、「the head's output is gone」、新しい出力。要約の「heads driven」に各 head が 2 回、modeset が 1 つ多い)。s5-desk の 2 回目の pause は 1 回目の resume から 5 秒の内で、古い global がまだ残っていたので `6 -> 3`。直した所: `app::tty::hotplug` と `HeadFacts::shows_same_monitor`(同じモニタは去りも来もせず構成し直すだけ)。L3 の `a_round_trip_whose_connectors_list_other_modes_keeps_the_outputs_and_their_globals`。
- **移動の間のスケール**(メモ 14:55Z、上の決定): `app::windows::show_on_outputs` が動いている窓を飛ばしていた。移動の一歩ごとに走らせる(`app::interactive` の `finish_interactive`)。enter / leave は重なりに従い、スケールと frame callback の出力は 1.5 倍のヒステリシスで選んだ出力が変わったときだけ。
- **dolphin の drop**(メモ 14:53Z): KIO が落ちた所に出す Move Here / Copy Here のメニューの popup の grab を、フォーカスのない窓のものとして kokeWM がすぐ閉じ(A5)、KIO は取り消した。drop はフォーカスを変えなかった(A11)。直した所: `app::dnd` と `app::input::pointer`(クライアントが受けた drop は落ちた所の窓にフォーカスを与えて前に出す)。e2e の `nested_dnd_a_drop_on_dolphin_opens_its_menu_which_takes_the_keys`。kokewm.pid は 14:52:11Z にホームのディレクトリへ移った。メニューが効いた同じ窓の中の drop(Places の Home へ)だろうが、info のログに DnD の行はなく確かめていない。thunar の誤りは、その移った後のパスを指していた。
- **popup の ERROR**(s5-desk の 9 行、14:50:41–14:51:22Z、dolphin を起こして 3 秒後から): Qt が popup を隠すときの xdg_popup.destroy、xdg_surface.destroy、attach(nil)、commit を、Smithay 928d4a9 の popup の pre-commit の hook が親のない popup と見た(害はない)。直した所: `third_party/smithay` の kokeWM の patch の 3 つ目の項目(ユーザーの確認が要る)。
- **取りこぼし**(下の解析): 要約の「missed vblanks」を 2 つに分け、TTY のセッションの被験体を session のプロファイルのビルドにした(`Cargo.toml` の `[profile.session]`、`scripts/tty-run.sh`、`nested-run.sh`、`u4-session.sh`)。`ShmBuffer::copy_rows` は damage の行だけを写す。

## 取りこぼしの解析(s5-desk、545 秒。stats.log から。stats.log はここに入れていない)

要約の「missed vblanks」は、待たれていたフリップが 1 vblank 以上遅れたものを数え、クライアントが frame callback の後すぐに描かないものも含む。次の描き始めが前のフリップから 1 refresh 以上後だったか(refresh はその組の Δt / Δseq)で分けた。

| head | 取りこぼし / 待たれたフリップ | 遅れて始まった(クライアント) | 間に合って始まった(kokeWM か GPU) |
|---|---|---|---|
| DP-2(144 Hz、1.5) | 3196 / 13126 | 2160 | 1036 |
| HDMI-A-2(60 Hz) | 590 / 1861 | 582 | 8 |
| DP-4(60 Hz) | 630 / 2142 | 625 | 5 |
| s5-game の DP-2 | 221 / 11734 | 148 | 73 |
| s5a-144hz の DP-2 | 8 / 165 | 8 | 0 |

- DP-2 の遅れて始まった 2160: vblank から描き始めまで p10 10.6 ms、p50 48 ms。1006 は 10 vblank 以上で、最大の 74 vblank(約 510 ms)はカーソルの点滅のようなクライアント。ループは忙しくなかった(起床の中央値 5)。
- DP-2 の間に合って始まった 1036: 610 は次の vblank の後に commit した(描き始めから commit まで p50 5.45 ms、p90 9.6 ms)。426 は vblank の約 1 ms 前に commit して 1 つ後にフリップした(p50 5.8 ms。in_fence が pending で GPU が間に合わない)。
- 描画(描き始めから commit): DP-2 は p50 0.90、p90 3.13、p99 7.85 ms で、4 ms を超えるフレームは使っていた最初の約 270 秒に集まる。s5a-144hz(foot だけ)は p50 0.62、p99 1.29 ms。s5-game は p50 0.68、p99 2.36 ms。HDMI-A-2 と DP-4 は p50 0.4 ms。
- head の順: 1 つの `after_iteration` が DP-2 を先に、ほかを後に描く。ある head の commit から次の head の描き始めまで p50 0.16 ms。damage のたびに全 head が描こうとし、何もない 60 Hz の head は 1 秒に約 40 回描かずに戻る(debug で 1 回約 0.22 ms)。全 head の描画の 1 秒ごとの和は p50 40 ms、p99 289 ms、最大 615 ms。
- debug と session のビルドの比べ(作業者の一回きりの計測。FakeScanout、3 つの head を実際のモード、DP-2 は 4K の 1.5、shm の窓 6 つ):

| 量 | debug | session |
|---|---|---|
| 小さな damage のフレームの描き始めから commit(p50) | 0.76 ms | 0.39 ms |
| 全面の damage の shm の窓 2 つ(1800x1200 と 1500x1000) | 5.90 ms | 5.45 ms |
| commit ごとの `refresh_pointer`(wave 6) | 4.2 µs | 0.6 µs |
| `scene_for(DP-2)` | 13.8 µs | 2.4 µs |
| 描かずに戻る 1 回 | 62 µs | 8.7 µs |

- 重い 5–6 ms の DP-2 のフレームは shm の upload(新しい Vec への copy と staging への 2 度目の copy。スケール 1.5 の出力で GTK3 はスケール 2 で描く)で、ビルドでは変わらない。ADR-014 の後回しの「staging へ直接写す」の項目。
- `ShmBuffer::copy_rows` は damage より上の行も確保して 0 で埋めていた。3840x2160 の下の 20 行で 0.99 ms(上の 20 行は 0.01 ms)、debug でも session でも同じ。damage の行だけを写すようにした(どちらも 0.01 ms)。

## ファイル

- `runs.tar.xz`(一覧は `tar -tJf runs.tar.xz`、1 つを読むには `tar -xJOf runs.tar.xz <パス>`): 6 つの実行のディレクトリ。それぞれ `summary.txt`(tty-run.sh の要約)、`cmd.txt`(kokewm の argv と環境の変数)、`config.toml`、`outputs.toml`、`hotplug.log`(カーネルの DRM の uevent)、`exit-code`、`kokewm.log`。s5-desk には `notes.log`(ユーザーのメモ)も。
- 入れなかったもの: `env.txt`、`cliphist.db`、`ff/`、`chromium/`、`rt/`、`kernel.log`、`state-*.txt`、`session-*.txt`、`desktop.log`、`stats.log`(大きい。取りこぼしの数は上に写した)、`page.html`、`notes.sh`、スクリプトの写し、`check-config.txt`、`start.txt`、`stdout.log`、空の `dbus.log` と `cleanup.txt`、pid。
- 私的なデータ: s5-desk の `kokewm.log` は kokeWM 自身の行(時刻で始まる 568 行)だけにした。もとの 1962 行のうち残りの 1394 行は、kokeWM が起動したクライアントの標準エラー(thunar のサムネイルの警告、ユーザーが開いたディレクトリの動画を読んだ ffmpeg の行、chromium、wofi など)で、ユーザーが何を見たかが分かりうるので除いた。残した行と、ほかの 5 つの `kokewm.log`(クライアントの行は foot と xterm と wofi の警告だけ)に、クリップボードの中身、URL、打った文字はない。パスのユーザー名とモニタのシリアルは、すでにコミットした証拠(`tty-s3b`、`m1b-s4`)にもある。入力の装置の名前(キーボードとマウスの製品名。libinput の INFO)は、この証拠で初めて入る。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: モニタのシリアル(6 つの `kokewm.log` と 1 つの `summary.txt`、10 か所)は EDID の fixtures と同じ形(`MASKEDSERIAL4`)に、ホームのディレクトリのパス(6 つの `cmd.txt`、5 つの `kokewm.log` と `notes.log`、57 か所)は `~` で始まる形にした。上の「パスのユーザー名とモニタのシリアルは…にもある」は、この日から当たらない(tty-s3b と m1b-s4 の証拠も同じく伏せた)。入力の装置の名前は変えていない。tar の所有者はもとから 0/0。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
