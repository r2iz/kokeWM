# X3 スパイク: fcitx5 の input-method-v2 の煙(kokeWM なし。M2 段階 0、2026-10-04)

計画 `docs/design/m2-plan.md` の段階 0 の X3 の出典(止める点: fcitx5 が im-v2 を使えない)。計画の 3 の 4 と 3 の 35 の確かめ。判定は計画の 14 章。

- 本体は `target/m2-x3/`。この節のファイルはその写し: `run.sh`(シナリオ `smoke`、`socket`、`socket-display`、`held`、`churn`、`xim`)、`probe/`(X1 のプローブに `type=TEXT` の手順と `launch` の役を足したもの。`launch` は `SO_PEERCRED` で確かめた接続を作り、CLOEXEC を外して `WAYLAND_SOCKET` を置き、exec する)、`tools/analyze.py`(記録を数に縮める)、`tools/fake-x.py`(砂箱のパスに置く代わりの X のソケット。libxcb 1.17 は `DISPLAY=/path` を受ける)、`out/` の要約(`summary.txt`、`run1.txt`、`run2.txt`)、プローブの赤と緑、各シナリオで foot が打った文字(`*.typed.txt`)。fcitx5、foot、sway、注入の wire の記録と、辞書と規則の写し(`skk/`)は写していない。
- 環境: sway 1.12(headless、1920x1080、スケール 1.5、リピート 400 ms / 40 Hz)。fcitx5 5.1.22、fcitx5-skk 5.1.11。シナリオごとの砂箱(HOME と XDG の全部を `sb-*` に、サービスの起動をしない専用の dbus-daemon)。e2e のロックと `gpu-0.lock` を持ち、`capped.sh --mem 8G` の下。注入の仮想のキーボードは jp/pc105。
- fcitx5 の設定: プロファイルは keyboard-jp + skk。`skk.conf` は `Rule=default`、`EggLikeNewLine=False`。`dictionary_list` は写しの `skk/SKK-JISYO.L`、`LIBSKK_DATA_PATH` は写しの `skk/rule-default`。`LANG=ja_JP.UTF-8`。`~/.config/fcitx5` と `~/.local/share/fcitx5` はどれも読まない。

## 判定

止める点に当たらない。fcitx5 5.1.22 と fcitx5-skk 5.1.11 は sway 1.12 の im-v2 で動き、im-v1 のバックエンドは要らない。foot は確定した `日本語` を受け、ポップアップから選んだ候補(`寛治`)も確定した。キーのリピートが効き、リピートの速さの変更に従う。修飾キーが効き(`Hello`、Ctrl+U)、フォーカスが変わっても Shift が残らない。

fcitx5 の Wayland の接続は、`WAYLAND_SOCKET` だけを渡しても 1 つ。裁定 3 の 35 の socketpair で足り、pid での代わりは要らない。

## 結果(`out/*.typed.txt`)

- **smoke / socket / socket-display**(`WAYLAND_DISPLAY` だけ、`WAYLAND_SOCKET` だけ、両方): 同じ行と同じ数。`Hello`、`abc`(xyz の後に Ctrl+U)、`x` × 26(1 秒押し続け)、`日本語`、`あ` × 26(1 秒押し続け)、`寛治`(ポップアップから)、`end`。
- **held**: `a`、`e`、`b`、`x` × 10 + `c`、`x` × 13 + `d`。フォーカスを失った後も fcitx5 を殺した後も、Shift は残らず、リピートは暴走しない。
- **churn**: `@`、`[`(fcitx5 を keyboard-us に)、`@`、`[`(注入の keymap を us に)、`x` × 14(20 Hz)、`@`。
- **xim**: `日本語`。

## 計画が記録を求めたこと

1. **grab の keymap、repeat_info、modifiers**: grab の始めに sway は keymap、`repeat_info(40, 400)`、`modifiers` を 1 つずつ送る。modifiers は既に押しているキーを含む(grab の前から押した Shift で `depressed=1`)。変わると送り直す: keymap は注入側の keymap が変わったとき(35798 → 35572 → 35798)、`repeat_info(20, 400)` は `swaymsg ... repeat_rate 20` の後、`modifiers` は修飾の変化のたび。1 回、grab が `keymap(no_keymap, size 0)` で始まった(fcitx5 の前の VK が消えた直後で seat にキーボードがなかった)。fcitx5 はそこで待ち、最初のキーとともに本物の keymap が来るまで何も上げなかった。
2. **fcitx5 が VK を作る頻度と keymap**: **activate のたびに** VK と grab を新しく作り(`held` の 5 回の activate で VK 5 つ、grab 5 つ)、deactivate で両方消す。作る順は create_virtual_keyboard、grab_keyboard。VK の keymap は **grab の keymap の写しそのもの**(同じ大きさ、約 1 ms 以内に上げる)で、grab の keymap の事象のたびに上げ直す。fcitx5 を keyboard-us に切り替えても VK の keymap は変わらず、文字は `commit_string("[")` で確定する。grab の `modifiers` は 1:1 で VK の `modifiers` に送られる(9 → 9)。
3. **接続**: 3 つの起動のしかたのどれでも Wayland の接続は 1 つ(`get_registry` 1 回、ss でも sway へのソケット 1 つ)。socket+display でも `WAYLAND_DISPLAY` で 2 本目を開かない。その 1 本で bind するもの: wl_shm、wl_compositor、im-manager-v2、VK manager、zwlr_foreign_toplevel v3(アプリごとの状態)、wlr と ext の data-control(クリップボード)、viewporter、fractional-scale、wl_seat v9(自分の wl_keyboard と wl_pointer。フォーカスは来ない)、wl_output。別に専用バスへの D-Bus の接続が 4 つ。
4. **押しっぱなしとリピート**(fcitx5 は grab の repeat_info から自分でリピートする):
   - **fcitx5 が扱わないキー**(入力しないモード): grab の press から約 0.1 ms で VK の press。397 ms 後から 25 ms ごとに VK の *release+press の組*。どれも最初の press の時刻を持つ。物理の release は VK の release になる。
   - **エンジンが飲むキー**(SKK の `a`): press で `あ` を確定。リピートのたびに VK の *release*(対の press なし)と `commit_string("あ")`。
   - **飲んだ press もすべて release を VK で送る**: SKK の文字、Zenkaku_Hankaku、keyboard-us の `[`、候補を選ぶ数字。smoke では VK のキーの要求 151 のうち 47。wlroots は VK が押していないキーの VK の release を捨てるので、foot が見た対のない release は **0**。
   - **grab の前から押していたキー**(フォーカスが foot に移る前の Shift と x): その release を sway は **grab でなく foot へ直接**送る。fcitx5 は modifiers の変化だけを見る。
   - **grab の終わりに押しているキー**(フォーカスが foot を離れる): fcitx5 の VK がキーを押したまま消える。sway は単調時計の時刻の合成の release を**新しいフォーカス**(受け手の窓)に送る。このとき Shift は物理的にはまだ押していた。その VK が消えて seat にキーボードがなくなると、sway はクライアントに `no_keymap` を送った。
   - **fcitx5 を殺す**(押しっぱなしの間に SIGKILL): sway は foot に合成の release、text-input の leave、keymap の事象を送る。リピートは残らない。
5. **XIM の最初の接続**: fcitx5 は起動から約 10 ms で、xcb のアドオンを読む間に**同期で** `DISPLAY` へつなぐ。サーバが接続を 3 秒止めると、後のすべてが待った(他のアドオンと `get_input_method` が 3.05 s 遅れた。Wayland の接続は開いていたが、待つ間は処理されない)。試みは 1 回で、続く 5 秒で再試行しなかった。その後の IM は動いた。satellite の計画へ: 最初の X の接続はログイン時の fcitx5 から来て、satellite が答えるまで fcitx5 の IM は使えない。satellite が答えず閉じもしないと fcitx5 は固まる。
6. **押したままのキーを VK で返す形**: 4 のとおり。リピートは最初の時刻の release+press の組、最後の物理の release は VK の release 1 つ、飲んだキーは release だけ。

## I3 へ

- grab の始めごとに本物の keymap、repeat_info、modifiers(押している修飾を含む)を送り、`no_keymap` は送らない。fcitx5 は `no_keymap` で待つ(裁定 3 の 8「キーボードを失わない」に合う)。
- keymap と repeat_info は変わったら送り直す。fcitx5 は両方に応じる(VK の keymap を上げ直し、新しい速さを使う)。
- activate ごとに新しい grab と VK が来て deactivate で離されるものとする。漏れと churn の試験で覆う。
- grab の前に press がクライアントへ届いた release はクライアントへ(sway と同じ。裁定 3 の 2 の台帳どおり)。fcitx5 はその release を見なくても困らない。
- IM が死んだら合成の release を送る(sway は送り、foot はきれいだった)。IM が死んだら text-input の leave を送り、新しい IM が来たら enter し直す(ここでの sway と同じ)。
- fcitx5 は続けて作る `get_input_popup_surface` に 1 つの wl_surface を使い回す(作って、消して、同じ surface でまた作る)。IM の切り替えの表示と候補の一覧でポップアップを出す。sway の `text_input_rectangle` はポップアップに対する相対で `(0,-16,5,16)`、1 つのポップアップに 3–4 回送られる。

## I4 へ

- **VK の台帳は keycode をキーにし、物理の状態を見ない**。fcitx5 は転送したキーの VK の release を、物理の release が grab へ行った*後で*送る。「seat がこの keycode を押しているか」で分ける裁定 3 の 4 の分類は、その release を誤って送る。VK の release は、その VK の press と同じ先へ送る。VK の press(最初のものとリピートの組のもの)は物理のキーを押している間に来る。
- **VK の press のない VK の release は捨てる**。とても多い(smoke で 47、飲んだキーのリピートごとに 1)。
- **VK が死んだときの合成の release は、press を受けたクライアントにだけ送り、そのクライアントの `leave` の後は捨てる**。sway は新しいフォーカスへ送った。
- **5.1.22 では VK の `modifiers` を無視してよい**: 受けたばかりの grab の modifiers の写しそのもの。
- **判定の試験 (c)**: im-v2 では fcitx5 のレイアウトの切り替えで VK の keymap は揺れない。揺れるのは seat の keymap が変わるときだけ。
- **判定の試験 (a) の sway の基準線**: foot が受けた keymap は smoke で 2、held で 17(1 つは `no_keymap`)。kokeWM は本当の変化の分の外に 0 を送る。

## 但し書きと安全

- これらの記録は sway 自身の中継の形で、kokeWM は設計どおり別の送り方をする。
- XIM の結果は代わりの X のソケットで得たもので、satellite と Xwayland ではない。生きた X サーバでの XIM サーバの立ち上げは測っていない。
- `held` の最初の実行はケース A が無効だった(フォーカスのクリックがなく foot がフォーカスを持ったまま)。直して回し直し、ログは上書きされた。最初の実行の出力は `out/run1.txt`。
- `desktop-fingerprint.sh`(P5)は `--root` を偽のルートに向けて実行し、バスと systemd のマネージャへの問い合わせは失敗(`unknown`)にした。ユーザーのセッションバスと systemd のマネージャにはつないでいない。前後の指紋は同じ(ユーザーの fcitx5、Xwayland、ソケットはそのまま)。sway の中に Xwayland はなく、X のソケットは砂箱の中の代わりだけ。砂箱は消し、スパイクのプロセスは残っていない。
- プローブのビルドの場所 `target/worker-m2-x3` は消した。回し直す前にビルドする。プローブは使い捨てで、リポジトリの `clippy.toml`(`Instant::now` の禁止)と X1 から継いだコードで clippy が通らない。

注(2026-12-15、公開のための片付け): `out/` の 4 つの出力の、作者のホームのディレクトリのパス(12 か所)は `~` で始まる形にした。ほかの行は変えていない。
