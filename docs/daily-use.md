<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 普段の起動(GDM から kokeWM に入る)

GDM から kokeWM を起動し、自分の設定で普段使うための手順。Arch Linux では AUR 版を選ぶと、GDM の一覧に「kokeWM」が加わる。特定のコミットを試したいときは、開発版をユーザーごとに入れて「kokeWM (dev)」から起動できる。両方を入れても設定は共有する。

- `scripts/install-session.sh`: コミット(既定 `HEAD`)を専用の worktree でビルドし、接頭辞(既定 `~/.local/opt/kokewm`)に版ごとに入れる。
- `scripts/kokewm-session.sh`: GDM が起動する起動役。版のディレクトリに `bin/kokewm-session` として入る(パッケージでは `/usr/bin/kokewm-session`)。
- `data/session/kokewm.desktop.in`: GDM の項目の雛形(開発版とパッケージで同じもの)。インストーラが一覧の名「kokeWM (dev)」、説明、起動役の絶対パスを埋めて `~/.local/opt/kokewm/share/wayland-sessions/kokewm-dev.desktop` を書く(2026-12-08 から。前は `kokewm.desktop`)。
- `scripts/system-install.sh`: AUR の `kokewm-git` の `PKGBUILD` が呼び出し、パッケージに `/usr` 以下のファイルを収める。
- **ライセンス(2026-12-10)**: この文書は GPL-3.0-or-later だが、この文書のポリシーとシェーダのコードの例(C# の部品、フック、効果の断片)は MIT で使ってよい(Copyright (c) 2026 sim1222、`LICENSES/MIT.txt`。写すときは MIT の表記を残す。ADR-001 の 2026-12-10 の追記、judgment-log 150 章の J-12567)。

## 入れる

### AUR 版

以前の開発版で `/usr/share/wayland-sessions/kokewm.desktop` を手で登録した場合は、先に [古い項目を移す](#パッケージと並べる2026-12-08-から)。

AUR の [kokewm-git](https://aur.archlinux.org/packages/kokewm-git) は、ビルド時に GitHub の `main` の最新版を取ってくる。`yay` なら `yay -S kokewm-git`、`paru` なら `paru -S kokewm-git` で入れる。手で入れる場合は [README のクイックスタート](../README.md#クイックスタート) に従い、`git` と `base-devel` を用意する。一般ユーザーで AUR のリポジトリをクローンし、`PKGBUILD` を確認してから `makepkg -si` を実行する。

GDM の項目もパッケージに含まれる。`scripts/install-session.sh` や `sudo install` は要らない。`pacman -Qi kokewm-git` で任意の依存を見て、端末(`alacritty`)、入力メソッド(`fcitx5`)、画面共有などに使うものを用意し、[自分の設定に要るもの](#自分の設定に要るもの) に進む。

### 開発版

リポジトリの根から(デスクトップの端末からでよい。ビルドは `scripts/capped.sh` の下で、エージェントのビルドと同じ `target/locks/build.lock` を待ってから動く。W8 から、錠は主のチェックアウトの `target/locks/build.lock` で、linked worktree から回しても同じ錠):

```sh
scripts/install-session.sh --dry-run   # 何をするかだけを出す。何も書かない
scripts/install-session.sh             # チェックアウトの HEAD をビルドして入れる
```

引数なしはチェックアウトの HEAD を入れる。ほかのコミットや枝は `--commit <rev>` で入れる(下の「更新と戻し」)。(2026-12-16 の注: ここは前は、M7 の作業中は作者の主のチェックアウトが枝 `m7` にあるので、普段使いは `--commit m3` で M6 の枝 `m3` を入れる、と書いていた。`m3` と `m7` は公開より前の履歴の枝で、このリポジトリにはない。この文書の M6 と M7 の版、`m3` はその履歴のもの。`--commit m3` の手順(この節、「M7 の版に移るとき」の「戻すとき」、「更新と戻し」)は公開の前に除いた)

- `target/locks/build.lock` をエージェントのビルドや試験が持っていれば、インストーラは `waiting for ...` の行を出して待つ(長くなりうる。Ctrl+C で止めても、入っている版はそのまま)。W8 から、ビルドの要る install は錠を最初に(接頭辞の `.install.lock` より先に)取り、ビルド、.NET の restore、`stage.sh` の終わりまで持つ(`waiting for` の行は `building` の前に出る。前は段ごとに待ち直し、錠を持ったまま `--no-lock` で入れる手の install と互いに待ちえた)。
- .NET の包み(W8 から): まず手元の NuGet の cache だけで restore し(同じ錠と `capped.sh` の下。出力は `target/install-session/restore-offline.log`)、包みがないとき(NU1101、NU1102)だけネットから取る。ほかの誤りではそこで止まり(終了コード 1)、その log を名指す(2026-12-11 から、手元の restore が時間切れや kill で終わったときも、コードのない誤りを出したときもそこで止まり、終わりのコードも添える。前は包みのなさを出した後ならネットへ進んだ)。どの restore も、環境の `RestoreSources`、`RestoreAdditionalProjectSources`、`RestoreFallbackFolders`、`RestoreAdditionalProjectFallbackFolders`(とその `Excludes`)、`NUGET_FALLBACK_PACKAGES` を見ない(`--configfile` の feed だけ。2026-12-11 から後ろの 3 つも。`NUGET_PACKAGES` は効く)。`--dry-run` は、ネットに出うるとき `would restore: dotnet restore --locked-mode (online, only when the local NuGet cache lacks a package)` の行も出す(`--offline` では出さない)。
- ビルドは `target/install-session/tree`(コミットに detached の worktree。毎回まっさらにする)と `target/install-session/cargo`(Cargo の target)で、session のプロファイル(最適化し、overflow の検査と debug assertions を残す。TTY のセッションと同じ)と木のビルド ID で行う。手元の変更は入らない。C# のポリシーのホスト(`Koke.Policy.Launcher`)と skel は同じ木から `scripts/stage.sh` で作る。
- 接頭辞の中: `versions/<ビルド ID>/`(`bin/kokewm`、`bin/kokectl`、`bin/kokewm-session`、`share/kokewm/`、`lib/kokewm/`)、`current`(GDM が起動する版)、`previous`(その前の版)、`share/wayland-sessions/kokewm-dev.desktop`(GDM の項目の写し。2026-12-08 から。前の名の `share/wayland-sessions/kokewm.desktop` は残っても消さない: GDM はそこを読まない)、切り替えの間だけ `.switch`(2 本のリンクを書く間の記録。W9 から。下の「更新と戻し」)。`current` は rename で切り替えるので、動いているセッションは始めた版のまま動き続ける。版は新しい 3 つと `current`、`previous`、動いているものを残し、ほかは消す。
- 同じコミットをもう一度入れると、ビルドせずに `current` だけを切り替える。

## GDM に載せる(sudo、1 回だけ)

この作業は開発版だけに要る。`scripts/install-session.sh` が最後に出す `To list kokeWM (dev) in GDM, type once:` の後に、次のような行がある。

```sh
sudo install -D -m 644 ~/.local/opt/kokewm/share/wayland-sessions/kokewm-dev.desktop /usr/local/share/wayland-sessions/kokewm-dev.desktop
```

(`~` はインストーラが出す絶対パスのとおりに。)GDM の一覧の名は「kokeWM (dev)」。

- 置き場(2026-12-08 から): `/usr/local/share/wayland-sessions/kokewm-dev.desktop`。前は `/usr/share/wayland-sessions/kokewm.desktop` で、そこはパッケージの項目「kokeWM」の場所になった(下の「パッケージと並べる」)。GDM は `XDG_DATA_DIRS` の既定 `/usr/local/share:/usr/share` の両方の `wayland-sessions` を読む想定で、置き場を分けた。Arch は `/usr/local/share/wayland-sessions` を作らないので、`install -D` が親の dir も作る。
- 前の場所の項目を消す `sudo rm` が出ても、先に [パッケージと並べる](#パッケージと並べる2026-12-08-から) の手順で所有者と起動先を確かめる。インストーラは `pacman -Qqo` の失敗と、どのパッケージも持たない場合を区別できない。
- 項目の `Exec` は `~/.local/opt/kokewm/current/bin/kokewm-session` の絶対パスなので、更新や戻しのたびに打ち直す必要はない。接頭辞を変えたときだけ打ち直す(同じ項目が入っていれば、インストーラは sudo の行を出さずに `GDM's entry … is this one already: nothing to do with sudo` と言う)。
- 項目と sudo の行は、入れるコミット(`--commit`)でなく、回したチェックアウトの `scripts/install-session.sh` と雛形が決める。
- 項目に `TryExec` はない: GDM のログインの画面は自分のユーザーでそれを確かめ、0700 の `~/.local` の下には届かないので、kokeWM を一覧から外してしまう。そのかわり、接頭辞を消した後に「kokeWM (dev)」を選ぶと、すぐ GDM に戻る。

## 自分の設定に要るもの

起動役もインストーラも `~/.config/kokewm/` を書かない。`config.toml` があれば、AUR 版は `/usr/bin/kokewm --check-config`、開発版は `~/.local/opt/kokewm/current/bin/kokewm --check-config` で確かめる。

1. `[session] import_environment`: 何も書かなくてよい(2026-12-01 から。書かなければ kokeWM 自身のセッションでは入る)。前の手順で書いた `import_environment = true` は残してよい(同じ意味)。`false` と書くと、systemd と D-Bus が起動する portal が kokeWM のセッションを知らない(画面の共有、スクリーンショット)。入れ子(`--backend nested`)と headless では、書かなければ入れず、`true` と書くと WARN で断る(ホストのセッションを変えない)。
   - 普段使いの直し 4(2026-11-20。judgment-log 125.1、125.3)から、これは `graphical-session.target` も起こす。一時の unit `kokewm-graphical-session-<kokewm の pid>.service` が kokeWM の動く間それを持つ。unit は kokeWM が終われば(落ちても殺されても)一緒に終わり、target は、それを要る unit が動いていなくなると止まる(GNOME の portal も要る unit で、kokeWM が接続を閉じると終わる)。GNOME の portal の backend(xdg-desktop-portal-gnome)はこの target がないと起動しないので(`Requisite=`)、前の版では普通に起動した kokeWM で画面の共有ができなかった。
   - `graphical-session.target` に `WantedBy` したユーザーの service も、それで起動する(ユーザーが受け入れた。J-8278)。何が起動するかは `systemctl --user list-dependencies graphical-session.target` で見られる。`xwayland-satellite.service` を有効にしていると、kokeWM の `[xwayland]` の satellite と別にもう 1 つ起きる(X のディスプレイが 2 つになりうる。要らなければ無効にする)。target と一緒に止まるのは、target に `PartOf=`、`BindsTo=`、`Requires=`、`Requisite=` したもの(portal はそう)。`Requires=`、`Requisite=`、`Wants=`、`BindsTo=` で target を要る unit が動いている間は(`Restart=` で起き直す間も)、target は止まらない。
   - 直し 4 の締め(2026-11-21。judgment-log 125.4。ユーザーの答え)から、unit は `graphical-session-pre.target` も引く(systemd.special(7) が graphical session の前に起こすとする target。GNOME と Plasma のセッションも引く)。それに `WantedBy` した service も起動する。この机の作りでは、`/etc/systemd/user/graphical-session-pre.target.wants/` が全ユーザーに有効にした `xdg-user-dirs.service` が `xdg-user-dirs-update` を走らせる。何が起動するかは `systemctl --user list-dependencies graphical-session-pre.target` で見られる。引くのは `Wants=` だけで順は付けないので、kokeWM の起動はそれらの service を待たない。`graphical-session.target` は、それらが済んでから active になる(pre target が `Before=graphical-session.target`)。pre target も、それを要る unit が動いていなくなると止まる。
   - Codex の見直し(2026-11-21。judgment-log 125.5)から、unit の中で kokeWM の終わりを待つのは kokewm 自身(`kokewm --hold-graphical-session <pid> <始まりの時>`。プロセスの名は `kokewm-hold` で、`pgrep -x kokewm` には当たらない)。kokeWM を pid の番号と始まりの時で見るので、落ちた後にその番号が別のプロセスに使われても、unit と target は残らない(前の `tail --pid` は番号だけを見ていた)。
   - 手で起こしていた回避(kokewm の pid を `tail --pid` で待つ一時の unit `kokewm-graphical-session.service`)は要らない。それを起こす自分のスクリプトや unit のファイルがあれば消してよい。残っていても名が違うので、ぶつからない。
   - 確かめ: `grep graphical-session ~/.local/state/kokewm/logs/latest.log` に INFO `the unit that holds graphical-session.target runs until kokeWM ends unit=kokewm-graphical-session-<pid>.service` が出る(WARN `cannot bring up graphical-session.target` が出れば、その行を報告する。理由が行の中にある)。この INFO は unit が走り出したことで、target そのものは次で確かめる: `systemctl --user is-active graphical-session.target` は `active`。Firefox などで画面の共有を始めると、画面を選ぶダイアログが出る。
   - 終わった後(2026-11-21。judgment-log 125.7 の J-8354): 画面の共有かスクリーンショットを使ったセッションの後は、`systemctl --user --failed` に `xdg-desktop-portal-gnome.service` が failed と出ることがある。GNOME の portal は GTK の Wayland のクライアントで、kokeWM との接続を失うと 0 でない終了コードで終わるため(この机では見ていない。前の `tail --pid` の形でも同じ)。そのあと target も止まり、動くものは残らないので害はない。次のセッションでは、求めがあれば普通に起動する。記録を消すなら `systemctl --user reset-failed xdg-desktop-portal-gnome.service`。
2. `[policy]` に `host = ...` があれば消すかコメントにする(U4 のときの `target/tty-subject/policy/Koke.Policy.Default.dll` など)。`host` は入れた版のポリシーのホストより優先され、別の木のホストは契約が違いうる。なければ、入れた版の `lib/kokewm/policy/` のホストが `~/.config/kokewm/policy/` の C# のソースを組んで動かす。ソースがなければ、最初のセッションが既定のものをそこに写す(`config.toml` も、ないときだけ写す)。組んだものは `~/.cache/kokewm/policy/`、目印は `~/.local/state/kokewm/policy/` に置かれる。
3. 入力メソッド: `[ime]` は既定で `fcitx5` を kokeWM 自身が起動する(入力メソッドの権限つきの接続で)。何も書かなくてよい。ほかの道(systemd のユーザーのユニット、自分のスクリプト)で fcitx5 を起動しないこと: 先に動いている fcitx5 がいると kokeWM は自分のものを起動せず、その fcitx5 には入力メソッドの権限がない。fcitx5 自身の設定(`~/.config/fcitx5/`)は Wayfire と同じものをそのまま使う。入力メソッドが効かないときは、`latest.log` に `org.fcitx.Fcitx5 is owned by pid <PID>` の行がないかを見る。あれば別の fcitx5(Wayfire のセッションから残ったものや、D-Bus が起動したもの)が動いているので、`kill <PID>` の後に `kokectl ime restart`。
4. portal の設定: AUR 版は `/usr/share/xdg-desktop-portal/kokewm-portals.conf` を含む。開発版のインストーラは、xdg-desktop-portal が設定を読む dir(`~/.config/xdg-desktop-portal/`、`/etc/xdg/xdg-desktop-portal/`、`/etc/xdg-desktop-portal/`、`~/.local/share/xdg-desktop-portal/`、`/usr/local/share/xdg-desktop-portal/`、`/usr/share/xdg-desktop-portal/`。`XDG_CONFIG_HOME`、`XDG_CONFIG_DIRS`、`XDG_DATA_HOME`、`XDG_DATA_DIRS` があればそれに従う)のどれにも `kokewm-portals.conf` がないときだけ、版の写しを `$XDG_CONFIG_HOME/xdg-desktop-portal/kokewm-portals.conf`(`XDG_CONFIG_HOME` が絶対パスのとき。ないか相対パスなら `~/.config/xdg-desktop-portal/kokewm-portals.conf`。2026-12-12 に正した、151 章の CP3 の段 N、W9#11: 前は `~/.config` の方だけを書いていた)に入れ、`installed:` の行を出す。あるファイルは上書きしない(W8 から: その path に何かあれば、壊れたリンクでもそのまま。書く間に現れたファイルも残し、`kept:` の行を出す)。消すと、次の install がまた入れる。パッケージ(下の「パッケージと並べる」)の `/usr/share/xdg-desktop-portal/kokewm-portals.conf` も探す dir の中にあるので、それがあればインストーラは入れず、起動役も下の注を書かない(2026-12-08 から)。探す dir はセッションの XDG の変数で決まるもので、xdg-desktop-portal の開発用の上書き `XDG_DESKTOP_PORTAL_DIR` は追わない。設定の dir に書けないとき(親が普通のファイル、権限、満ち)は、版を入れたまま WARN `install-session: could not write …; the version is installed: copy … there by hand` を出して GDM の行へ進む(W8 から。前は終了コード 1 で、初めての install では GDM の行も出なかった)。手で入れるなら `install -D -m 644 data/kokewm-portals.conf ~/.config/xdg-desktop-portal/kokewm-portals.conf`(`install -D` は親の dir も作る。入れた版の `~/.local/opt/kokewm/current/share/xdg-desktop-portal/kokewm-portals.conf` も同じもの)。`XDG_CURRENT_DESKTOP` は `kokeWM` で、xdg-desktop-portal はそれを小文字にした名前のファイルを読む。画面のキャプチャは xdg-desktop-portal-gnome が kokeWM の Mutter 互換の D-Bus の面を通して行い、Inhibit(プログラムが画面を点けておく頼み)は 2026-12-10 から xdg-desktop-portal-gtk に送り(入れておく)、ほかの portal は KDE のもの。前に入れたファイルは上書きされないので、Inhibit の行は自分で足す(下の「動画の間に画面が消える件と idle の抑え」の「portal の選び」)。
5. `outputs.toml`(モニタのモード、スケール、位置)は、なければ kokeWM が既定から書く。`kokectl output ... --save` が書き直す。

起動役は、上の dir のどれにも `kokewm-portals.conf` がないとき(版の写しを入れる `install -D -m 644 …` の命令(path は引用つき。そのまま貼って打てる)と、インストーラでの入れ直しを名指す。W8 から、xdg-desktop-portal は「another portals configuration or its defaults」で backend を選ぶと言う)と、`config.toml` が `[policy] host` を名指すときに、ログの頭に `note:` の行を書く。

## 使う

- ログアウトし、GDM のパスワード欄の歯車から、AUR 版なら「kokeWM」、開発版なら「kokeWM (dev)」を選んでログインする。
- 自動ログインで別のセッションに入ったときも、一度ログアウトして選び直す。元に戻すときは歯車から前のセッション(たとえば「Wayfire」)を選んでログインする。
- 終わり: Mod+Shift+E を 2 秒以内に 2 回。kokeWM と、その中のすべてのプログラムが終わり、GDM に戻る。
- 起動役は `--print` で、どの版のどの kokewm を何の引数と Vulkan のドライバで起動するかとログの場所を出す(セッションは起動せず、何も書かない): `~/.local/opt/kokewm/current/bin/kokewm-session --print`(パッケージは `/usr/bin/kokewm-session --print`)。
- 起動役は、使う版の `bin/` が `PATH` にないときだけ先頭に足す。AUR 版の `/usr/bin` はふつうすでにある。`command -v kokectl` でどの版のコマンドを使うか確かめられる。

## パッケージと並べる(2026-12-08 から)

AUR 版は `/usr/bin/` に `kokewm`、`kokectl`、`kokewm-session` を入れる。GDM の「kokeWM」は `/usr/share/wayland-sessions/kokewm.desktop` から `/usr/bin/kokewm-session` を起動する。「kokeWM (dev)」は `/usr/local/share/wayland-sessions/kokewm-dev.desktop` から開発版の `current/bin/kokewm-session` を起動する。

以前の開発版で「kokeWM」を手で登録していたら、AUR 版を入れる前に次の順で移す。古い項目がなければ移す作業は要らない。

1. `/usr/share/wayland-sessions/kokewm.desktop` があれば、`LC_ALL=C pacman -Qo -- /usr/share/wayland-sessions/kokewm.desktop` で所有者を、`grep '^Exec=' /usr/share/wayland-sessions/kokewm.desktop` で起動先を確かめる。パッケージが持つファイルは消さず、手順 2 と 3 は飛ばす。開発版で上書きしていたら、所有するパッケージを入れ直して戻す。
2. `No package owns …` (終了コード 1)と明示され、`Exec` の最後の語が自分の旧接頭辞の `current/bin/kokewm-session` の絶対パスなら、ファイルの控えを別の場所に取る。照会に失敗した場合や、出所や起動先がわからない場合はここで止める。`exists in filesystem` でインストールを断られても `--overwrite` は使わない。
3. `kokewm-dev.desktop` に対応した kokeWM の最新のチェックアウトで `scripts/install-session.sh --dry-run` を実行する。以前の接頭辞が `~/.local/opt/kokewm` 以外なら `--prefix` でそのパスを指定する。手順 2 で自分の古い項目と確認できた場合に限り、表示された `sudo rm -- /usr/share/wayland-sessions/kokewm.desktop` を実行する。表示されなければ消さず、接頭辞と `Exec` を再確認する。
4. 開発版も使う場合だけ、同じ接頭辞で `scripts/install-session.sh` を `--dry-run` なしで実行する。これで `kokewm-dev.desktop` ができる。最後に `sudo install -D …` が出たら実行して `/usr/local/share/wayland-sessions/` に登録する。
5. [AUR 版](#aur-版) がまだなら入れ、GDM で使いたい版を選び直す。以前の項目の名 `kokewm` は今は AUR 版を指す。自動ログインで意図せず AUR 版に入ったら、ログアウトして「kokeWM (dev)」か元のセッションを選ぶ。

移した後は、古い `install-session.sh` が出す `/usr/share/wayland-sessions/kokewm.desktop` への `sudo install` を実行しない。AUR 版の項目を上書きしてしまう。

並べるときに知っておくこと:

- 設定、状態、キャッシュは共有(`~/.config/kokewm`、`~/.local/state/kokewm`、`~/.cache/kokewm`。ログも同じ `logs/` に並ぶ)。どちらのセッションも同じ `config.toml` を読み、片方の版だけが知る鍵があれば、もう片方はファイルを丸ごと断って組み込みの既定で動く(WARN)。鍵を足したら両方で確かめる: `~/.local/opt/kokewm/current/bin/kokewm --check-config` と `/usr/bin/kokewm --check-config`。
- portal の設定も共有: 2 つのセッションは同じ `XDG_CURRENT_DESKTOP=kokeWM` で、同じ `kokewm-portals.conf` を読む。パッケージの `/usr/share/xdg-desktop-portal/kokewm-portals.conf` があると、インストーラは入れず、起動役も注を書かない(上の「自分の設定に要るもの」の 4)。前に入ったユーザーの側の写し(`$XDG_CONFIG_HOME/xdg-desktop-portal/kokewm-portals.conf`。`XDG_CONFIG_HOME` がないか相対パスなら `~/.config` の下)は残り、xdg-desktop-portal はどちらのセッションでもそれを先に読む。パッケージの設定を使いたいときは、内容を比べてからユーザー側の写しを別の場所に退避する。
- [AUR 版を更新](#更新と戻し) すると、動いているセッションが使うファイルも置き換わる。ログインし直す前にポリシーのホストが起き直すと、新しいホストが古い kokeWM と組む。開発版は版ごとに置き場が分かれ、動いているセッションは始めた版のまま。
- 版の見分け: ログの頭の `version` の行。開発版は `version <ビルド ID> (<接頭辞>/versions/<ビルド ID>)`、パッケージは `version <pkgver>-<pkgrel> (/usr)`(どちらもポリシーのホストの `BUILD` から)。
- `PATH` で `~/.local/bin` が `/usr/bin` より前にあり、そこに開発版の `kokectl` へのリンクがあると、AUR 版のセッションでもそちらが使われる。AUR 版を指定するには `/usr/bin/kokectl` を使う。
- パッケージ内の GDM の項目と起動先は確認済み。実機の GDM で両方の項目が並ぶことと、移行後に自動ログインでどちらが選ばれるかは未確認。

## M7 の版に移るとき

M6(公開より前の履歴の枝 `m3` の版)から M7 の版を入れたときに見えるもの(CP-M7-2 の AU-4。judgment-log 103 章と付録 A):

- **最初の起動の約 1 秒**: 窓の効果(開く、閉じる、最小化、グループの切り替え)は C# の既定のパッケージが宣言し、kokeWM はそれを state のディレクトリの写し `~/.local/state/kokewm/declared/last-good.bin`(M6 の `ui/last-good.bin` の隣。M6 の写しはそのまま残る)に写す。写しのない最初の起動では、ポリシーのホストが宣言するまでの約 1 秒、変化はすぐに起こる(アニメーションなし)。その間 Alt+Tab は切り替えの画面を開かず、ポリシーの順で次の窓に移り、Super+E と Alt+Escape は何も開かない(J-6292、m7-plan 4.8。下の「概観」)。一度ホストが宣言すれば写しに既定の段ができ、次からの起動はホストを待たずにそれで動く。重ねる面の fade と起動の覆いは変わらない。
- **wobbly**(S3、S4。judgment-log 105.6 の J-6509): 揺れも C# の既定のパッケージの `Wobbly` が宣言し、kokeWM が `[effects.wobbly]` の `friction` と `spring_k` で回す(M6 の wobbly と制御点が同じ)。写しのない最初の起動では、ホストが宣言するまでの 1–2 秒、窓は引いても揺れない。写しができれば次からはホストより先に揺れる。M6 と違って見えるのは 3 つ: **大きさ変えでも揺れる**(Mod+右ドラッグ、枠やクライアントの大きさ変え。押した所にいちばん近い制御点が窓の上の自分の場所に付いて動き、ほかの部分がばねで追い、放すと新しい大きさに静まる。2026-11-13 のユーザーの答え U2、CX8-1)、とても速い投げでは網が窓の休む矩形から 2,048 px より外へ出ない(契約の上限。U3、J-6424 で 512 から上げ、ふつうの速い引きはもう切れない)、放して 3 秒で静まらない網はそこで休む。引いている窓を静かな画面で止めてからまた動かしても揺れ直さない(M6 と同じ。U1、J-6550 で直した)。短い止まり(約 0.15–0.25 秒)の後は、揺れている窓の後ろの方が休み、引いている窓は休まない(CP-M7-3 の AU-1)。それより長い止まりや目覚めの後は、動いていた網が全部休み、引いている窓は掴んだまま休む矩形から続く。`effects.wobbly.enabled = false` はホストがいてもいなくても揺れを止める(設定の読み直しは次の動かしから。まだ揺れている窓をまた引くと、残りの揺れはそこで消える)。`kokectl effects status` の `simulations from:` の行は揺れの源(`declared` はポリシー、`default` は写しの既定の段、`none` は揺れない)、その下の行は simulation ごとの版と止めの理由(`cpu`、`not finite`。止まった simulation は名なしの `kokectl effects reset` か設定の読み直しで戻る、と 1 行添える。名のある `kokectl effects reset wobbly` では戻らない: J-6181)、config.toml がその規則を全部切っていれば `off (effects.wobbly.enabled = false)`、ポリシーが simulation を 1 つも宣言しなければ `declared (the policy's): none declared`、`forced to rest by the catch-up cap:` の行はセッションの間に追いつきの上限と長い止まりが早く休ませた網の数(動いていた網だけ。0 なら出ない。揺れが早く止まるのが負荷のせいかを見分ける)。
- **引いている窓のぼかし**(普段使いの直し 1 の GLASS、2026-11-16。judgment-log 118.9、118.10): 窓を掴んで揺らしている間と最小化の squeezimize の間も、デコレーションのガラスのぼかしが残る(M6 と M7 のこれまでの版では、曲げの間はガラスの色(tint)だけになり、半透明の窓の後ろがくっきり見えていた)。ぼかしは曲がった窓の形に沿い、窓の外には出ない。中身が不透明な所の下はぼかさない(止まっているときと同じ)。引いている間はフレームごとにぼかし直すので、その分 GPU を使う(ぼかしの面積と出力ごとの落としの規則は止まっているときと同じで、落ちたときは色だけに戻る)。
- **効果の間のガラス**(M8 の普段使い、2026-11-25。judgment-log 136 章): 窓が開く、最小化する、戻す、状態とグリッドの crossfade(最大化、全画面、グリッドの置き直し)、ワークスペースの切り替えの滑り、フェードの間も、デコレーションのガラスは窓と一緒に、窓が描かれる所(縮み、動く箱)で、窓と同じ薄さでぼかす(前の版では、その間はガラスの色(tint)だけになり、半透明の窓の後ろがくっきり見えていた)。Alt+Super+ホイールで不透明度を下げた窓と、Alt+Escape の速い切り替えで暗くした窓のガラスも、その薄さでぼかす。色(tint)は今のとおりガラスの上で、ぼかしの半径は窓が縮んでも変わらない(同じ大きさの止まったガラスと同じ)。
  - 色だけのまま: 利用者のシェーダが描く窓(面の種類も網の種類も。J-8312、judgment-log 136 の J-10231)、wrot で回した窓と、回し(`Rotation`)のある利用者の効果、見えない(薄さ 0 の)窓。引いている窓と squeezimize は上の項のとおり曲げのガラス。閉じる動きのガラスは下の「閉じる窓が枠を保つ」(この版から、閉じる窓のゴーストの下でぼかす)。
  - 重さ: 窓が動く間と薄さが変わる間は、そのガラスをフレームごとに新しくぼかす(ガラス 1 つにフレームごとに 1 回。止まった後と、止まった薄さの窓は、止まったガラスと同じく使い回す)。上限(出力の画素の 2 倍。下の「ガラスのぼかしの面積の上限」)と見張り(1 フレーム 1 ms を 2 秒越え続けたら色だけ)は変えていない。ただし上限が縛るのはぼかしで読む面積で、時間ではない: 時間は面積と、重なった窓ごとに 1 つずつ増えるぼかしのまとめ(batch)の数で伸びる。見積り(DP-2 の 4K、GPU が全速の時の bench。混むと 1.5–3.3 倍)は、最大化の窓 1 つが動く間でフレームにおよそ 0.27 ms(p90)、上限いっぱいでまとめ 4–5 つならおよそ 0.78–0.93 ms。ワークスペースの切り替えの滑りでは、両方のワークスペースの窓が半分ずつ出力の外にあるので上限に入るガラスがおよそ倍になり、7–8 窓ずつならまとめ 8 つほどで、滑りのフレームごとにおよそ 1.3 ms(p90)まで伸びうる(前の版ではそのフレームはぼかさなかった。滑りは 2 秒より短いので見張りは落とさない)。上限を越えた動く窓のガラスは、ぼかさずに色だけ。Alt+Super+ホイールで薄くしたままの窓(と、速い切り替えが開いている間の暗い窓)は、効果の間だけでなく薄い間ずっと、止まったガラスと同じく箱全部をぼかし、下が変われば(後ろの動画など)ぼかし直す: 前の版ではその間は色だけで、面積も最後に取っていた。
  - 見方: `kokectl effects status` の出力ごとのぼかしの行の `N glasses blur under an effect now, M in the session`(fx が写して描く窓のガラスで、フレームがぼかしてよいと入れたものの数。下の「ガラスのぼかしの面積の上限」)。数えるのは入れた数で、新しくぼかした数ではない: 動くか薄さの変わるガラスはそのフレームに新しくぼかし、止まったものは前のぼかしを使い回すが、どちらも数える。薄くしたままの窓や速い切り替えの暗い窓は、効果がなくても出力が描くフレームごとに M を増やす。だから M の増えが言うのは、写したガラスがぼかしに入ったことまで(何も薄くしていないなら、窓を開いたり最小化したりした後に M が増えていれば、効果の間のガラスがぼかした)。同じ行の `N glasses past the blur area keep their blur` は、面積を越えて動く写したガラスも数えるが、それが描くのは色だけ(動く間は持っているぼかしがない。手で動かす窓のガラスも前から同じ)。効果の間のぼかしの時間は `kokectl debug frames` の `blur` の行(下の「ガラスのぼかしの時間を見る」): ワークスペースの切り替えの滑りの間にその p90 が 0.8 ms を越えるなら、1 フレームのまとめの数を縛る(judgment-log の J-10016 の (5)、J-10267)ときの印なので知らせてほしい。
  - 動く窓は、面積の取り方で止まった窓の古くなったガラスより先に入る(一番手前の窓のすぐ後。judgment-log 136 章の J-10265): 動くガラスは持っているぼかしがなく、面積を越えると色だけになるが、古くなったガラスは前のぼかしを描ける。その代わり、後ろで動画が動くなどして古くなった止まった窓のガラスは、動く窓のある間ぼかし直しを待ち、250 ms を越えると色だけになる(効果の後に順にぼかし直る)。速い切り替えの暗い窓のぼかしは、窓の止まったぼかしと別に持つので、切り替えを閉じると後ろの窓は前のぼかしをすぐ描く(J-10264)。
  - 気にしてほしいこと: 効果の間にぼかしと色だけが入れ替わってちらつく、動く窓のぼかしが窓の縁からずれる、効果の間だけ `debug frames` の `blur` が 1 ms を越え続ける、効果の間に画面がかくつく、長い効果の終わりごろに後ろの止まった窓が色だけになる、速い切り替えを閉じた後に後ろの窓が色だけになる、と感じたら知らせてほしい。
- **概観**(O4。judgment-log 109 章): expo(Super+E)、cube(Alt+Ctrl と左のボタンで引く)、Alt+Tab の切り替え、Alt+Escape の速い切り替えは、M7 の版では C# の既定のパッケージが宣言するモード(`Expo`、`Cube`、`Switcher`、`FastSwitcher`)で、kokeWM が描いて回す。見た目と操作は M6 の Rust のモードと同じになるように合わせてある(同じ格子、同じ背景と明るさ、同じ時間と曲線、`[effects.cube]` と `[bindings]` の設定もそのまま効く)。宣言は効果と同じく写し `declared/last-good.bin` の既定の段に入るので、次の起動、ホストの落ちと起動し直しでも同じモードが開き、`[policy] host` が M6 の木のホストを名指すときも写しに既定の段があれば同じモードが開く(なければ開かない。下の「`[policy] host` が M6 の木のホストを名指すとき」)。**写しのない最初の起動の約 1 秒**(ホストが宣言するまで)だけは概観のモードが開かない: Super+E と Alt+Escape は何もせず、ログに WARN `no overview mode opens for this config action` が名ごとに 1 回出て、Alt+Tab はポリシーの順で次の窓に移る(m7-plan 4.8 の非常用)。`kokectl effects status` の終わりの `overview modes from:` の行がモードの出どころを言う(`declared (the policy's)` はホストの宣言、`default (kokeWM's copy of the policy's default tier)` は写し、`emergency (no declared mode and no copy: no overview mode opens)` は上の最初の 1 秒)。続く 4 行がモードで、`overview mode 1 r1 (default): group_grid, draws expo` のように既定のパッケージのものには `(default)` が付き、開いていればその出力と phase(`open on DP-2 (active)`)が出る。宣言のモードが CPU の見張りで止まると、そのセッションの間そのモードは開かない(`kokectl effects reset` か設定の読み直しで戻る)。止まったのが切り替え(`Switcher`)なら Alt+Tab はポリシーの順で次の窓に移り、cube なら Alt+Ctrl と左のボタンは cube がないときと同じくポインタの下の窓に届く(J-7036 (1))。ポリシーが `WithoutDefaultPackage()` で既定のパッケージを外し自分の switcher を宣言すれば、効果を宣言しなくても Alt+Tab はその switcher を開く(J-7031)。

  M6 との違い(どれも小さく、ふだんは気づきにくい。気づき方を添える。judgment-log 付録 A の「O4 の段 2 の開いた点」):
  - expo の数字のキー(1–9)は、その群を選ぶだけで閉じない。Return、space、テンキーの Enter かクリックで選んだ群を開く(M6 は数字ですぐ開いた。E4)。Super+E の Super を押したままでも矢印、Return、space、数字は効く(M6 と同じ)が、Super を一度放してから Super と矢印か数字を押しても何もしない(Super を放したまま打てば効く。M6 は動いた。J-7058)。
  - expo を閉じるとき、選んだタイルへの寄せが高々 1 フレーム(144 Hz で 7 ms)遅れて動き出す(2 枡先で最初のフレームが最大約 175 物理 px 手前。E1)。Escape で取り消すと、見せていたタイルが閉じの間 M6 より明るく見える(E7)。expo が開く途中でポインタを別のタイルへ動かすと、選びと寄せの先もそのタイルへ移るので、開きの間タイルが M6 の位置から最大約 126 物理 px ずれる(M6 は見せている群に寄ったまま。E2)。閉じる途中でボタンを押して別のタイルへ動かすと、タイルの明るさが M6 と違う(E8)。
  - expo の格子に抜けた枡があると、矢印のキーは抜けを飛ばして次の群へ進み、抜けの上の hover は選びを変えない(M6 は空のタイルで止まり、それを選んだ。J-6928)。見せている群を選ぶと、ポリシーに聞かずにそのまま閉じる(画面は同じ。J-6905)。
  - Alt+Tab の切り替えの暗い背景は、開いた瞬間から 0.4 の濃さで出る(M6 は 500 ms で薄く入った。S1)。開いている間に新しく開いた窓は、行と速い切り替えの巡りに入る(M6 は開いたときの窓だけ。S5、F4)。窓が 1 つだけの速い切り替えは、ほかの窓を(ほかの出力の窓も)薄くしない(M6 は 0.7 に薄くした。F3)。
  - config.toml の `[bindings]` で `switcher` か `fast-switcher` を、押したままの修飾を除くと Tab(速い切り替えは Escape)でないキー(F12 や Alt+Grave など)に付けると、そのキーは開くが最初の一歩を進まず(M6 は開くと一歩進んだ)、もう一度押すと選ばずに閉じる(S4、F1)。速い切り替えの Escape は M6 と同じく次へ進む。既定のキーと、Super+Tab や `mod = "super"` のように修飾だけを替えたキーは M6 と同じ。
  - cube の行に群が 1 つしかなくても cube が開く(M6 は開かなかった。C4)。開きの途中で縦に引くと、傾きが M6 と少し違う。開ききってから放せば閉じは M6 と同じだが、開ききる前に放すと閉じの間も違いが続く(C1)。`[effects.cube] zoom` を既定の 0.1 以外にすると、wheel で寄れる端が M6 と少し違う(C6)。cube を開いている間にポリシーが群を替えると、Escape と断りは開いたときの群の面へ回る(J-7001)。
  - 論理の大きさが整数でない出力(2560x1440 をスケール 1.5 にしたときなど)では、expo と切り替えの縮図の位置が M6 と 1 物理 px 未満ずれうる(F1(GRID))。
  - ドラッグと wheel の後の動き出しは次のフレームから(高々 1 リフレッシュの遅れ: 144 Hz で 7 ms、60 Hz で 17 ms)。キー、hover、クリック、閉じと断りの後は入力の時から動く(J-6964)。
- **`[policy] host` が M6 の木のホストを名指すとき**: そのホストは契約の段 3 までしか話さない。M7 は段 3 のホストのセッションでは写しの既定の段の効果を使い、写しに既定の段がなければ**そのセッションの変化はすべてすぐに起こり、窓は揺れず、概観のモードも開かない**(12 の 15 (a)、J-6293。Super+E と Alt+Escape は何もせず、Alt+Tab はポリシーの順で次の窓に移る)。ログに WARN `a policy host before the fourth stage and no default tier in kokeWM's copy` が 1 度出る。`config.toml` の `[policy] host` を消すかコメントにして(「自分の設定に要るもの」の 2)、入れた版のホストで起動し直す。そのホストが話す間、写し `declared/last-good.bin` は何も変わらない(空にも上書きにもならず、最後の段 4 のホストが書いたまま。空の state ではファイルを書かない。CP-M7-R、judgment-log 116.10 の J-7842)。
- **CPU の見張りが効果を止めたとき**: 宣言された効果のフレームの計算が重すぎると、kokeWM はそのセッションの間その宣言(ID と版)を止める。ログに WARN `the CPU watch stopped a declared effect for the session` が出て、動いていたものは終わりの見た目に飛び、次からの変化はその効果の fallback で動く。fallback のない既定のパッケージの効果(zoom、zap、squeezimize、fade、slide、crossfade)は M6 と同じ組み込みの動きに戻り(グループの切り替えなら組み込みの壁の slide)、利用者の効果は効果なしで動く(CP-M7-2 の AU-1。組み込みのこの安全網は 2026-11-16 のユーザーの答え B11 で、組み込みを製品の道から外す決めの例外として受けた)。安い効果は窓が多いだけでは止まらない(窓あたり平均 6.25 µs を越える効果だけ)。`kokectl effects status` の「stopped by the CPU watch」に出て、既定の効果は `effect 5 r1 (default slide)` のように名が付く。同じ出力の `effects from:` の行は効果の源(`declared` はポリシー、`default` は写しの既定の段、`emergency` は即時)、`declared copy:` の行は写しの書きの数を言う。`kokectl effects reset`、設定の読み直し、ポリシーが別の中身を宣言した新しい版で戻る(同じ中身をもう一度宣言しても止まったまま)。
- **終わり方と効果の隔離**(F の 2 段目。ADR-027 決定 13 の 2026-11-15 の注、judgment-log 115.3): 窓を開いたまま kokeWM を**きれいに止めても**(Mod+Shift+E を 2 回、ログアウト(SIGTERM)、SIGHUP、SIGINT。GPU の仕事が全部済んだとき)、次の起動は閉じの効果(zap)を隔離しない。終わりで窓を閉じると zap の試用の印が書かれるが、描かれなかった試用の印はきれいな終わりで消える(描かれなかったシェーダの印も同じ)。落ちたとき、SIGKILL、デバイスロスト、提示の失敗が続いて止まったときは今までどおり印が残り、次の起動はその効果を隔離する(`kokectl effects status` の行に `quarantined`。名なしの `kokectl effects reset` で戻る)。m3(M6)の版は変えないので古いまま: m3 を窓を開いたまま止めると、次の起動が m3 の版の zap を隔離する(隔離は版ごとなので、M7 の版の効果には効かない)。**新しい版で初めて見せた重い効果**(Alt+Tab、expo、cube、窓を引く揺れ、最小化、窓を閉じる zap)は見せてから 10 秒の試しの間にあり、その間にきれいに終えても印が残って次の起動で `quarantined` になる(使わなかった印だけが消える。版は入れるごとに変わる)。重い効果を最後に見せてから少なくとも 10 秒待ってからログアウトする。なったときは名なしの `kokectl effects reset` で戻る(CP-M7-R の AU-S-2)。
- **効果の途中の大きさ変え**(parity の門の知っている違い。judgment-log 103 章の J-6256、J-6277): 開きや閉じの効果の途中で窓の大きさを変えると、組み込みの squeeze(最小化)の行き先は動かず、既定のパッケージの zoom などの効果が固定の場所から作った縁は新しい大きさに合わせて動く(2 倍の大きさ変えで縁が約 2 倍)。zap の 2 論理 px の線は始めの大きさから作るので、大きくすると少し太る。効果の終わりに跳びはない(J-6256 はユーザーの問い A3 の答えで消えうる)。
- **壊れた写し**(J-5683): `declared/last-good.bin` が読めないか壊れていると、kokeWM はそれを使わず(ログに WARN `kokeWM's copy of the policy's declarations is not used`、`kokectl effects status` の `declared copy:` の行の `unusable` が 1 つ増える)、写しのない最初の起動と同じく、ホストが宣言するまでの約 1 秒は変化がすぐに起こり、揺れず、概観のモードも開かない。ホストの最初の束が新しい写しを書く。
- **戻すとき**: `scripts/install-session.sh --rollback` で M6 の版に戻すと、M6 は `declared/` を読まず、`ui/last-good.bin` を今までどおり読む(M7 は段 3 だけの UI の組を M6 と同じ形で書き続ける)。`declared/` は消えずに残り、また M7 を入れたときにそれで起動する。利用者のシェーダの試用の記録(シェーダを使ったときだけできる `trial/users-proven`、`trial/users-quarantined`)は m3 が読まない別のファイルなので、往復しても隔離と証しは消えない。m3 は起動でそのファイルに 1 度 WARN を出して残す(CP-M7-R、judgment-log 116.11 の J-7856)。

## M8 の版に移るとき

M7 から M8 の版(契約の段 5。`docs/design/m8-plan.md`)を入れたときに見えるもの(judgment-log 128.4):

- **入れ方**: `scripts/install-session.sh --commit <M8 のコミット>`(次のログインから)。最初の短い確かめは S13 の紙 `docs/design/m8-s13-checklist.md`。ふだんの見た目は M7 と同じ: 既定のパッケージは文字の影も動くカーソルも宣言しない(計画 10 章の Q1、Q6 の答え)。既定の見た目で変わるのは expo の押しと送り(下の 2 つ)だけ。
- **入れた後の最初のログインの数秒**: 版が替わると組んだポリシーの溜めが当たらないので、最初のログインではホストが前に良かった自分のソース(last good)を組み直し、組み終わるまでの数秒は装飾とキーがホストの組み込みの既定のポリシー(版に入った skel の `Default.cs`。配置、ワークスペースのキー、既定のパッケージ)のものになり、組み終わると自分のものに替わる(ログに `was put aside` の行は出ない。組み直しが 10 秒の取り消しの期限で止まると、ログに `compiling the policy took longer than 10 s and was stopped` の行が出て、そのセッションの間は既定のままになり、ソースに変更を保存すればそのセッションで組まれ、保存しなければ次のログインでまた組み直す。judgment-log 128.7)。
- **文字の影**: 自分のポリシーのデコレーションに書く。書き方と決まりは下の「文字の影を書く(M8)」、見本は `policy/samples/ui-text-shadow/UiTextShadow.cs`。
- **動くカーソル**: 見本 `policy/samples/ui-cursor/UiCursor.cs` の 2 つ目のカーソル(`Live` のあるリング)を自分のポリシーの `.Cursors(...)` に写す。下の「動くカーソル(M8、見本 `ui-cursor`)」。
- **expo のドラッグと送り**: expo のタイルの中の窓を押して 8 px より大きく動かすと持ち上がり、別のワークスペースのタイルの上で放すと、窓はそのワークスペースへ移る。expo は開いたまま。下の「expo で窓を別のワークスペースへ送る(M8 の版)」。
- **expo のクリックは押しから放しへ**: M7 までは expo のタイルを押した時に窓やワークスペースを開いた。M8 は放した時に開く(動かさずに放せば、開くものは同じ)。押したまま 8 px より大きく動かすと持ち上げになり、クリックにならない。cube、Alt+Tab、Alt+Escape の押しは M7 のまま。
- **送りを元に戻す**: 取り消しの操作はない。窓を元のタイルへドラッグし直すか、expo を閉じてから Ctrl+Shift+Mod+矢印で元のワークスペースへ連れていく。ドラッグで戻すと、位置は戻した時に放した所になる。
- **写し**: M8 は宣言の写し `declared/last-good.bin` を、既定の expo の落としがあるので段 5 で書く(ふだんはいつも段 5)。UI の写し `ui/last-good.bin` は M6 からの形のまま、動かない文字の影を足して書く(M6 と M7 はそれを読み飛ばし、影なしで同じデコレーションを描く)。
- **M7 へ戻した直後の約 1 秒**: `scripts/install-session.sh --rollback` で M7 に戻すと、M7 は段 5 の宣言の写しを丸ごと使わない(ログに WARN `kokeWM's copy of the policy's declarations is not used` が 1 回。理由の欄は `a declared copy of the contract's stage 5, not 4`)。ホストが宣言するまでの約 1 秒は、写しのない最初の起動と同じ非常用: 窓の変化はアニメーションなしで起こり、窓は揺れず、Super+E と Alt+Escape は何も開かず、Alt+Tab はポリシーの順で次の窓に移る(上の「M7 の版に移るとき」の最初の項)。デコレーションは UI の写しから(影なし)。M7 のホストの最初の束の後は M7 のいつもどおりで、M7 が段 4 の写しを書き直す。戻すのは稀なので受ける(J-8418)。
- **M8 に戻した直後の約 1 秒**: M8 は M7 が書いた段 4 の写しで始まるので、ホストが宣言するまでの約 1 秒、expo には落としがない(押しがすぐ開き、ドラッグで送れない)。ホストの最初の束の後に M8 が段 5 の写しを書き直す。
- **SDK 5 の API を使う自分のソース**(`TextShadow`、`MixTextShadows`、`CursorLive`、`Interaction.Pointer.Angle` などの角、`OverviewAction.SendWindow`、`OverviewTrigger.Drop`): M7 の SDK では組めない。M7 の launcher はログにホストの `does not compile` の行を 1 回出す。M8 で一度動いて証されたソースがそれなら、M7 は組み込みの既定のポリシー(配置、ワークスペースのキー、既定のパッケージ。自分の足したものはない)を回す。SDK 5 に替えたばかりでまだ証されていなければ、前に証されたソースを回す。M8 に戻すと、M8 で組んだものを溜めからすぐ回す(組み直さない)。M7 で自分のソースを使い続けるなら、先に段 5 の部分を消す(下の「動くカーソル」の `Live` の行など)。
- **m3(M6)へ戻すとき**: M6 は `declared/` を読まず、UI の写しの文字の影を読み飛ばす(上の「M7 の版に移るとき」の「戻すとき」と同じ)。M8 に戻すと、M8 が前に書いた写しで始まる。
- **SDK と見本のライセンス(2026-12-10)**: ポリシーを書く側(SDK、既定のパッケージ、Wire、Translate、`.proto`、skel、シェーダと UI の見本)は MIT になった(`README.md` のライセンスの節、ADR-001 の 2026-12-10 の追記)。前に `~/.config/kokewm/policy/` に写された skel(`Default.cs`、`Policy.csproj`)は古いタグ(`GPL-3.0-or-later`)のまま残る: kokeWM は写しを 1 度だけ作り、後で skel と比べも書き換えもしない(知らせも出ない)。写しの中の skel の部分は新しい skel と同じく MIT で使えるので、自分の写しのタグを書き換えてもよい(新しい skel はタグの次の行に `SPDX-FileCopyrightText: 2026 sim1222` を持つ)。書き換えなくても kokeWM の動きは変わらない。この文書のコードの例も MIT で使ってよい(この文書の頭の項)。(2026-12-12。文は 2026-12-13 にユーザーが承認した)本体の GPL には GPLv3 §7 の追加の許可が 1 つ付いた(`LICENSES/kokeWM-policy-exception.txt`、`README.md` のライセンスの節): MIT の側の SDK(シェーダの header を含む)、Wire、既定のパッケージ、Translate、契約、KIR1 の命令表だけを通して kokeWM とやりとりする自分のポリシーとシェーダは、kokeWM と一緒に配るときも好きな条件で配れ、そのときは kokeWM 自身を GPL-3.0-or-later とこの許可のまま配る。許可は kokeWM の GPL のコードを変えたものと、そのコードから取ったコードには及ばない(条件はそのファイルの英語の文のとおり)。前に写された skel の `Policy.csproj` は Wire と Google.Protobuf も参照したまま残る。IDE で書ける型が kokeWM より多いだけで、kokeWM の動きは変わらない(新しい skel は kokeWM のコンパイラと同じく SDK と既定のパッケージだけを参照し、Translate を analyzer に持つ。Wire の型を名指すポリシーは古い写しの IDE で通っても kokeWM では組めない。151 章の CP3 の段 UL、U1210#2)。

## expo で窓を別のワークスペースへ送る(M8 の版)

M8 の版の既定の expo(Super+E)では、窓をドラッグして別のワークスペースへ送れる(M8 の計画 3.3)。

- **送り方**: expo のタイルの中の窓を押し、8 px より大きく動かすと、窓がタイルから持ち上がってポインタに付く。別のワークスペースのタイルの上で放すと、窓はそのワークスペースへ移り、縮図がそのタイルに収まる。expo は開いたままなので、続けてほかの窓も送れる。
- **置き場**: 普通の窓は、掴んだ点が放した所に来るように置かれる(画面の内に収まる)。最大化、全画面、左右や角に寄せた(snap した)窓は、大きさも位置も変えずにワークスペースだけが変わる。親の窓とそのダイアログは一緒に移る。窓は同じ画面に残る。画面より幅の広い窓で、そう置くと隣の画面の窓になるときは、置き場を変えずにワークスペースだけが変わる(親の窓とダイアログも置き場を変えない。2026-11-28 から。M8 の Codex の見直しの問い 1 の答え)。ポリシーが窓の大きさを変えている途中(クライアントの答えを待つ間)に落としても、窓は落とした所に残る(その新しい大きさで隣の画面の窓になる所なら、置き場を変えずにワークスペースだけが変わる)。最大化の解除の途中に落とした窓は、次に最大化して戻すとき、落とした所へ戻る。窓がもういる所に落としても(画面の角の窓を別のタイルの同じ角へ)、ポリシーの途中の置き場へ跳ばない。
- **キーボード**: 送った窓がキーボードを持っていたなら、キーボードは今見えているワークスペースの一番手前の窓へ移る(なければどの窓も持たない)。expo を閉じても、見えない窓にキーが行くことはない。
- **やめるとき**: タイルの外か、ほかの画面の上で放すと、何も変わらず窓は元のタイルへ戻る。持ち上げている間に Escape か Super+E を押すと、送らずに expo が閉じる。
- **飛んでいる縮図**(2026-11-28 から): 送った窓の縮図が新しいタイルへ飛ぶ間(1 秒ほど)、その窓はまだそのタイルにないものとして扱われる。その間にそこを押すと、下に見えている窓が取られる(持ち上げもクリックも)。縮図が着いた後は、手前に見えるその窓が取られる。たくさん続けて送ると古い縮図は早く着くが、画面が次に描かれるまでは、まだ飛んでいるものとして扱われる。
- **クリックは放した時になった**: M7 の版までは、expo のタイルを押した時に窓やワークスペースを開いた。M8 の版では放した時に開く(動かさずに放せば、開くものは今までと同じ)。押したまま 8 px より大きく動かすと持ち上げになり、クリックにはならない。
- **元に戻す**: 取り消しの操作はない。窓を元のタイルへドラッグし直すか、expo を閉じてから Ctrl+Shift+Mod+矢印で元のワークスペースへ連れていく。ドラッグで戻すと、位置は戻した時に放した所になる。
- **画面を抜いている間**: 抜いた画面から移ってきた窓を送っても、その窓は元の画面を覚えていて、画面が戻ると元の場所とワークスペースへ戻る(下の「画面の抜き差し」と同じ)。
- `kokectl effects status` の概観の節の `overview sends:` の行に、そのセッションの送りの回数と、送る直前の確かめで送らなかった回数(持ち上げの間に窓が閉じたなど)が出る。数えるのは窓の数ではなく送りの回数で、親の窓とダイアログが一緒に移っても 1 回、同じワークスペースのタイルの中で場所だけ変えた落としも 1 回になる。

## VRAM を見る(普段使いの直し 1、2026-11-16)

M6 の気になる点の Note 5(長く使うと VRAM が約 6 GB になる)の直し。kokeWM は、クライアントの dmabuf を、フレームが最後に使ってから 10 秒たつと手放し、使ったものでも 512 枚か 1 GiB を超えれば古い順に手放す(手放したバッファは次に使うときに import し直す)。クライアントが wl_buffer を destroy すれば、その import をすぐに手放す。

読むだけのコマンド(セッションの中の端末で。何も変えない):

```sh
kokectl debug census | grep -E 'dmabuf|plane_views|clients|buffers_in_flight'
watch -n 5 "kokectl debug census | grep -E 'dmabuf|plane_views'"   # 5 秒ごとに見る(Ctrl+C で止める)
s=$(readlink ~/.local/state/kokewm/logs/latest.log); s=${s%.log}; s=${s##*-}   # 起動役の PID(ログの名の最後の数)
k=$(pgrep -P "$(pgrep -P "$s" -x kokewm-reap)" -x kokewm)                       # このセッションの kokewm
ls -l /proc/$k/fd | grep -c dmabuf                                             # kokewm が持つ dma-buf の fd の数
```

kokewm は、起動役の子の後片付け役(`kokewm-reap`)の子として探す(2026-11-21。judgment-log 125.7 の J-8352)。`pidof kokewm` は使わない: プロセスの名だけでなく、コマンドの最初の語と実行ファイルの名でも合わせるので、後片付け役、graphical session の持ち手(`kokewm-hold`)、エージェントの試験の kokewm にも当たり、PID が複数になってコマンドが壊れる。

行の意味(census は 0 の行を出さないので、行がなければ 0):

- `vk_smithay.dmabuf_cache`: kokeWM が import を覚えているクライアントのバッファ。512 を超えない。画面が止まっていれば、10 秒ほどで 0 の近くまで減る。
- `gpu.image.imported_dmabuf`(数とバイト)と `gpu.image.plane_views`: import の VkImage とその view(動画の 2 平面のフレームは view が 2 つ)。窓が今見せているバッファの import は窓が持つので、止まった画面ではおおよそ見えている窓(と動画の数枚)の数。`dmabuf_cache` より多くてよい。
- `app.dmabuf_buffers`: クライアントが今持っている dmabuf の wl_buffer の数(kokeWM の import とは別)。数千に増えて、そのクライアントを終えると減るなら、そのクライアントがバッファを持ち続けている(VRAM はそのクライアントのもの)。
- `app.dmabuf_never_attached`、`app.dmabuf_attached_unreleased`、`app.dmabuf_released_idle`(2026-11-24 から。数とバイト): `app.dmabuf_buffers` を 3 つに分けたもの(和が `app.dmabuf_buffers`)。一度も見せていない、見せて kokeWM がまだ release していない、kokeWM が release したのにクライアントが壊していない。読み方と、どのクライアントが持つか(`dmabuf holders` の行)は下の「Firefox が落ちた件と開けるファイルの上限」。
- `app.dmabuf_destroyed_alive`: クライアントが destroy したのに 2 秒より長く生きている dmabuf。kokeWM が持っている数。ふだんは 0。クライアントが見せている最中のバッファを destroy したときは 1–2 が残りうる。増え続けるなら kokeWM のバグなので、census の出力を添えて報告する。
- kokeWM 自身が import を持ち続けるバグは `app.dmabuf_destroyed_alive` に出ない(import は自分の fd で BO を生かす)。dmabuf を使うクライアント(ブラウザ、動画、ゲーム)を全部終えて 10 秒ほど待っても `gpu.image.imported_dmabuf` の行が残るなら、それも kokeWM のバグ(`gpu.image.imported_dmabuf` はクライアントのバッファの import だけを数え、出力の描き先は入らない)。
- `gpu.image.ui_text_shadow`(M8。数とバイト): デコレーションの文字の影(下の「文字の影を書く」)のマスクの VRAM。文字 1 つ、影の半径と spread の組 1 つ、尺度 1 つごとに 1 枚(長い文字は帯に分かれて数枚)。同じ文字の同じ半径と spread の影は、色、ずれ、blend が違っても 1 枚を分け、尺度と subpixel の位置が同じ出力どうしも 1 枚を分ける。文字そのもの(`gpu.image.ui_text`)と同じ予算を分けて使う。既定のパッケージは影を宣言しないので、ふだんは行が出ない。窓を閉じるか影をやめると減る(画面の最後のフレームの部品(閉じる窓のゴーストが着るもの)がまだそのマスクを持つ間は、それを放すまで数える。2026-11-27 から。`gpu.image.ui_text` と `gpu.image.ui_image` も同じ: judgment-log 145 章)。

## 普段使いの直し 1(2026-11-16)

- **画面の抜き差しの後のワークスペース**(Note 1。judgment-log 118.7、118.8): 画面を抜いて挿し直した後、抜いた画面から移って別の画面で動かした窓(ドラッグ、snap、置き直し)と、その画面の窓を Alt+Tab やタスクバーで交互に選んでも、その画面のワークスペースは切り替わらない。動かした窓は、その画面が見せているワークスペースに入る(画面を抜いている間に動かしたときは、その時に入る)。動かしていない窓(kokeWM が移しただけの窓と、抜いた画面から残った画面にはみ出していた窓)は元のワークスペースのままで、画面が戻ると元の場所に戻る。同じ機種で serial も同じ 2 枚の画面では、この直しが効かない(1 枚の画面として扱うため。judgment-log 118.8 の J-8056)。抜いた画面の見えていなかったワークスペースの窓は、今までどおり残った画面に全部見える(変えるかはユーザーの答えを待つ)。
  - 注(2026-11-18、普段使いの直し 2): ここの一部は変わった(下の「画面の抜き差し」)。抜いている間に残った画面の上で動かした窓は、その画面のワークスペースに入らず、画面が戻ると元の画面の元のワークスペースへ戻る。別の画面へ自分で持っていった窓だけが、その画面のワークスペースに入って残る。見えていなかったワークスペースの窓は、画面が戻るとまた隠れる。

## 画面の抜き差し(普段使いの直し 2、2026-11-18)

画面を抜いても、戻せば窓が全部元どおりになる(macOS のように)。

- **画面を抜いた時、または AV アンプやテレビを長く切った時**: その画面の窓は、今までどおり全部が隣の画面へ移る。その画面のほかの(見えていなかった)ワークスペースの窓も、隣に見える。
  - 隣では自由に使ってよい。動かす、snap する、最大化する、全画面にする、Ctrl+Shift+Mod+矢印で隣の画面のワークスペースへ連れていく。どれをしても、窓は元の画面と場所とワークスペースを覚えている。
  - 抜いている間に、移った窓とその画面の窓を Alt+Tab やタスクバーで交互に選んでも、隣の画面のワークスペースは切り替わらない(直し 1 の Note 1 のまま)。
- **同じ画面を挿し直した時、または電源が戻った時**: 移った窓が全部、元の画面の元の場所へ戻る。
  - 最大化していた窓は最大化のまま、全画面の窓は全画面のままで戻る。
  - 元のワークスペースにも戻る。画面は抜く前に見せていたワークスペースを見せ、見えていなかったワークスペースの窓はまた隠れる。
  - 隣で動かしたり、最大化したり、ワークスペースを変えたりした窓も戻る(前は、触った窓は隣に残った)。
  - 戻る直前に、一瞬だけ隣の画面から消えて見えることがある。
- **抜いている間に、移った窓を自分で別の画面へ持っていった時**(たとえば残った 2 枚のうち、移った先でないほうの画面へドラッグした): その窓は戻さない。持っていった画面に残り、その画面が見せているワークスペースに入る。移った先の画面の上で動かしただけなら、戻る。
- **画面のスケールや並びが変わって戻った時**: 窓は、その画面の中に収まる位置と大きさで戻る。
- **画面がない間に新しく開いた窓**: 隣にそのまま残る。
- **画面を左右に寄せた(snap した)窓**: 同じ場所と大きさに戻るが、寄せた状態(タイル)ではなく普通の窓として戻る。
- **AV アンプが待機に入ってすぐ戻る時**(記録では信号が約 2 秒途切れる程度): 5 秒待ってから判断するので、窓は動かない。今までと同じ。kokeWM が画面を消している間(画面の電源オフ)の切断も、点くまで待つので何も動かない。
- **戻らない場合(制限)**:
  - アンプが待機の間に別の画面情報を出す時、またはつなぐ端子(ポート)を変えた時は、別の画面とみなすので窓は戻らない(serial のない画面、たとえば AV アンプは、端子で見分ける)。
  - 画面がない間に kokeWM を起動し直した時は、窓が全部閉じるので戻すものは残らない。
  - 自分のポリシーが `ReturnWindowsHome()` を使っていない時は、窓は隣に残る(戻った画面のワークスペースの窓が、隣で隠れたままになることがある)。既定のポリシー(skel の `Default.cs` のまま)は使っている。窓を元のワークスペースまで戻すのは、`Workspaces(...)` も呼んでいる時(既定のポリシーは呼んでいる。2026-11-19、統合の注)。

## Meet で Firefox が落ちる(普段使いの直し 3、2026-11-19)

Google Meet に入ると Firefox が「`create_immed failed and produced an invalid wl_buffer`」で落ちていた(M6 から。YouTube では落ちない)。Meet の映像(WebRTC)は 853 × 480 のような奇数の大きさで届くことがあり、kokeWM はその動画のバッファを受け取らず、Firefox ごと切っていた。

- **今は**: 奇数の大きさの映像も取り込み、見える範囲だけを描く(参加者の映像が映る)。
- **kokeWM が使えないバッファが来た時**(別々のバッファに分かれた映像、kokeWM の知らない形など): Firefox は落ちない。その映像(参加者のタイル)が黒く出る。バッファそのものが壊れている時(dma-buf でない)だけ、今までどおりそのクライアントを切る。
- **ログの WARN の行**: 断ったバッファごとに `dmabuf import rejected` の行が出る(クライアントと種類ごとに 1 回だけ)。中身はバッファの形式、修飾子、大きさ、plane と BO の数、誤りの文、クライアントの pid だけ(窓のタイトルや URL は書かない)。読むだけのコマンド: `grep 'dmabuf import rejected' ~/.local/state/kokewm/logs/latest.log`。
- **census の行**: `vk_smithay.unusable_dmabufs` は kokeWM が使えないと覚えて黒く描いているクライアントのバッファの数(ふだんは行がない = 0)。`kokectl debug census | grep -E 'dmabuf'`。
- **報告してほしいもの**: Meet で黒いタイルが出た時、または Firefox がまた落ちた時は、上の WARN の行(あれば全部)と census の `dmabuf` の行、時刻。行の `bos=2` や `modifier=Invalid` は、まだ取り込めない形(別々の BO の映像)の証なので、次の直しの手がかりになる。

## 自分のポリシーが脇に置かれた(普段使いの直し 5、2026-11-23)

M8 を入れた最初のセッションで、装飾が既定のものに戻っていた。前の M7 の版(9764574a)の 3 回のログアウトが、どれもポリシーのホストの落ちとして数えられ、3 回目で自分のポリシーが脇に置かれたため(judgment-log 125.8)。

- **どう見えるか**: `~/.config/kokewm/policy/` に自分のソースがあるのに、装飾とキーが既定のもの(ホストの組み込みの既定のポリシー)になる。前に良かった別の版(last-good)が残っていれば、既定ではなくその版が走る(今の本文の変更が効かないように見える)。次の 3 つで確かめられる(どれも読むだけ):
  - ログ: `grep 'was put aside' ~/.local/state/kokewm/logs/latest.log` に `koke-policy: the policy's source as it is now (<ハッシュの頭 12 字>) was put aside after it failed; save a change to try it again` の行(セッションの始めに 1 回)。
  - 状態のファイル: `cat "$XDG_RUNTIME_DIR"/kokewm-*/policy-status.json` の `"problem"` の `"what"` が `was put aside after it failed; save a change to try it again` で、`"problem"` の `"policy"` が脇に置かれたハッシュ。トップレベルの `"policy"` は今走る世代で、組み込みの既定なら `"builtin"`、前に良かった別の版ならそのハッシュ。
  - 目印: `cat ~/.local/state/kokewm/policy/state` に `quarantined <ハッシュ>` の行がある(今のソースのハッシュ)。脇に置かれたのが前の良いソース(last-good)そのものなら、`last-good` の行もなくなっている。このファイルは手で書き換えない。
- **直し方**: 読み込まれるソースの `.cs` のどれか(`bin`、`obj`、隠したものの外)に、何か変更を保存する(空行や注釈 1 行でよい)。ソースのハッシュ(ファイルの名と本文から)が変わり、新しいソースとして試される。`[policy] watch` が既定の on なら、そのセッションのうちにすぐ組まれて走る(off なら次のログインから)。10 秒走って求めに 1 つ答えれば、それが新しい良いソースになる。**変更は残す**: 元の本文に戻すと脇に置かれたハッシュに戻り、組まれない。いま走る世代はそのまま走り、次の起動までにそれが良いソースになれば、次の起動ではその写しが走る。良いソースになる前に実行が終われば、次の起動からまた前の良いソースか既定になる。
- **直し 5 の前は、ログアウトが落ちに数えられることがあった**: ログアウトでは、kokeWM がホストに SIGTERM を送り、ほぼ同時にホストに SIGHUP も届いた(報告のログアウトで見た。送り手は確かめていない)。ホストは SIGTERM でだけ目印を書いたので、目印を書き終える前に SIGHUP が届くと、書かずに終わった。次の起動はそれを走っていたソースの落ちとして数え、間に正しい終わりのない 3 回目で、そのソース(前の良いソースでも)を脇に置いた。ログアウトの直前に保存したソースは、1 回のログアウトで脇に置かれえた。直し 5 から SIGHUP も SIGTERM と同じ扱いで、その handler が走る時にポリシーの呼び出しの合間なら正しい終わりになり、そのログアウトは数えない(ごくまれに呼び出しの最中に当たれば、前のとおり落ちとして判定される: 保存してまだ試用中(10 秒走って求めに答える前)のソースは、その 1 回で脇に置かれる)。直し 5 の前に脇に置かれたソースは、版を入れ替えても脇に置かれたまま(目印は版の外にある)なので、上の直し方を 1 回する。
- 本当に落ちたソース(止まる呼び出し、メモリの上限、続く落ち)も同じ形で脇に置かれる。そのときは、前のセッションのログのホストの行(`koke-policy:` で始まる)に理由がある。直したソースを保存すれば試される。

## 文字の影を書く(M8)

M8 の版(契約の段 5)は、ポリシーのデコレーションの文字に、字の形に沿ってぼかした影、光、縁取りを描く。既定のパッケージの題には付けていない(普段の見た目は変わらない。M8 の計画 3.1)。自分のポリシー(`~/.config/kokewm/policy/` の C#)のデコレーションで書く:

```csharp
new WindowTitle
{
    Colour = Colour.White,
    // ふだんは下へ 1 px の暗い影、ポインタが乗ると青い光。色とずれはばねで動く。
    TextShadows = Prop.Look(n => n.Hovered
        ? TextShadow.Of(TextShadow.Glow(Colour.FromHex("#40A0FFCC"), 8))
        : TextShadow.Of(TextShadow.Drop(Colour.FromHex("#00000066"), 3, offsetY: 1))),
    Animations = { [Prop.TextShadows] = Spring.Smooth },
}
```

- 作り手: `TextShadow.Drop(色, 半径, ずれ x, ずれ y, spread)`(影)、`TextShadow.Glow(色, 半径)`(足す光)、`TextShadow.Outline(色, 太さ)`(半径 0 の縁取り)。1 つのノードに 4 つまで(5 つ目は SDK が `DecorationException` で断る)。範囲は半径 0–64、ずれ ±64、spread 0–16 で、外は kokeWM が範囲に丸める。
- 半径は箱の影(`Shadows`)と同じ読みで、ぼかしが半径の所まで届く。CSS の text-shadow の同じ数より細く見える(同じ見た目は CSS の数の約 1.5 倍)。
- 文字の色の α は影に掛からない(不透明度 `Opacity` は両方に掛かる)。描くのは文字のノードの文字の下だけで、アイコン、画像、レイアウト、当たり判定には効かない。
- 文字の項目なので子に継承する: 題の行(`Row`)に書くと、その中の文字ラベルにも付く。子で `TextShadow.Of()`(空)にすると打ち消せる。
- `MixTextShadows = Interaction.Pointer.X.Map(-1, 1, 0.8, 1).Mix(色)` は、ポインタが乗っている間、影の色をその色へ寄せる(離れるとばねで戻る)。
- M7 の版(段 4)と組むと、ホストが影とその動きだけを外して送り、デコレーションは影なしで同じに描かれる(ログにホストの `parts of version 5` の行が 1 回出る)。
- 見本は `policy/samples/ui-text-shadow/UiTextShadow.cs`(題の青い光、フォーカスのない窓では薄く、ポインタで金色へ、app id の縁取り)。そのまま試すときは `~/.config/kokewm/policy/` の `Default.cs` を別の所へ移してから見本を置く(入口の `[PolicyEntry]` は 1 つだけ。見本には配置、Alt+Tab、Mod+Q しかなく、ワークスペースのキーはない)。ふだん使うなら、見本の `Glowing` の組み方を自分の `Default.cs` のデコレーションに写す方がよい。
- 影のマスクは CPU で作る(題 1 つで約 1 ms。重くなったら知らせてほしい)。1 辺 8192 px か 4 M 画素を越える大きすぎる影は描かず(半径か spread を変えて越えたときは、前の半径の影も消す。2026-11-27 から: judgment-log 145 章)、`kokectl debug ui` の `text_shadows_dropped` に数え、ログに WARN を 1 回出す(窓の ID と大きさだけ)。VRAM の行は上の「VRAM を見る」の `gpu.image.ui_text_shadow`。

## 動くカーソル(M8、見本 `ui-cursor`)

M8 の契約の段 5 で、ポリシーのカーソルの木が押しとポインタに合わせて動けるようになった(live カーソル。m8-plan 3.2)。既定のパッケージは動くカーソルを宣言しないので、ふだんの見た目は変わらない。

- **試し方**: 見本 `policy/samples/ui-cursor/UiCursor.cs` の 2 つ目のカーソル(`Live = new CursorLive { ... }` のあるリング)を、自分のポリシー(`~/.config/kokewm/policy/`)の `.Cursors(...)` に写して保存する(ホットリロードで効く)。左か右のボタンをどこで押しても(窓、デコレーション、デスクトップ、概観、Mod+ドラッグ)リングがつぶれ、押した瞬間に少し薄くなり、ポインタの動く向きへ回る(回りはつぶれた形で見える)。放すと丸に戻る。
- **書くときの決まり**: live の木は hover の見た目と hover や focus の動きを持てず、窓の移動や大きさ変えの binding と、ポインタの X、Y、長さの binding も持てない。角(`Interaction.Pointer.Angle`、`Interaction.Press.Angle`)は live の木の回転だけを動かせ、デコレーション、休みのカーソル、効果で読むと SDK が断る。押した見た目で根の幅や高さを変える木も断る(kokeWM は休みの大きさの箱に描く)。M7 の版に戻すときは先に `Live` の行を消す(M7 の SDK は `CursorLive` を知らず、そのソースは組めない)。
- **画面の録画と共有**: カーソルを絵に埋める形(embedded)の録画では、動くカーソルの絵とその動きがそのまま録られる。カーソルを別に渡す形(metadata。Vesktop、OBS、ブラウザの共有)では、既定ではテーマの普通のカーソルだけが渡り、ポリシーのカーソルは入らない(休みのポリシーのカーソルも同じ)。2026-11-26 から `config.toml` の `[capture] policy_cursor` で変えられる(下の「画面共有のポリシーのカーソル」。judgment-log 140 章)。
- **見るもの**(読むだけ): `kokectl debug census | grep cursor.policy_pictures` はポリシーのカーソルの CPU の絵のバイト(休みと動くカーソルの両方。宣言を消すと 0)。`kokectl debug ui` の終わりの数の `cursor_rasters` は描いた絵の数、`cursor_rasters_skipped` は後の求めに置き換わって使われなかった数、`cursor_raster_longest_us` は 1 枚にかかった最長の µs、`cursor_raster_walked` は最後の 1 枚で品目ごとに歩いた画素の和。
- **重さ**: 絵は別のスレッド(`koke-cursor-raster`)で描くので、押した見た目は次のフレームから出る(1 フレーム遅れ)。カーソルの位置は遅れない。動くカーソルが重く感じたら、上の数を添えて報告する(使ってから直す: J-6105)。
- **弾むイージング**(2026-11-24、judgment-log 130 章): SDK の `Easing` に `OutElastic`、`OutElasticHalf`、`OutElasticQuarter` を足した(osu!framework の式の 64 値の表 `Curve.Lut`。終わりを越えて揺れてから止まる)。transform(`OnRelease = t => t.Delay(1).ScaleTo(1, 499, Easing.OutElastic)` など)と `Animation.Timed` で使える。不透明度は 1 で止まる(kokeWM は性質をその範囲に保つ)。この版より前の SDK では組めないので、前の版に戻すときは先にその行を消す。
- **角の追いと戻り**(2026-11-24、judgment-log 132 章。契約の段 5 の改め): live カーソルの角の binding に `.Chase(...)`(osu! の回りの補完のように、読んだ角を少し遅れて追う。例 `Animation.Timed(120, Easing.OutQuint)`)と、押しの角に `.SpinBack(...)`(放したとき、回った回数を全部持ったままぐるぐる回って戻る。例 `.SpinBack(Animation.Timed(200, Easing.OutElasticQuarter), 400.0 / 960)`: 200 ms に 1 度ごと約 0.42 ms を足し、5 秒まで)を付けられる。回りは ±3240 度(9 回り)まで持つ。戻りの途中で押し直すと、最初の角を読むまで戻りを続け、その時の戻りの値から追う。`Easing.OutQuint` は osu!framework の式の 64 値の表になり、OutQuint の動きはどれも少し(変わりの最大 1.13%)osu! に近づいた。この版より前の kokeWM は 2 つを読み飛ばして今のとおり描き、前の SDK ではこの行は組めないので、前の版に戻すときは先に `.Chase` と `.SpinBack` を消す。

## 最大化と全画面のクロスフェード(M8 の普段使い、2026-11-24)

ポリシーのキー(grid の Mod+上など)は、そのキーの遷移で動く。それ以外の大きさの状態の変化は、ポリシーの規則 `AnimationTrigger.State` があるときだけ動く: クライアントの最大化と戻し(Firefox の題の帯のダブルクリックなど)、全画面に入る時と出る時(動画の全画面のボタンなど)、タスクバーの最大化と全画面、kokeWM のデコレーションの最大化ボタン。規則がなければ、どれも前と同じく即時。この版の前は、規則があっても全画面に入る時と kokeWM のデコレーションの最大化ボタンは即時だった(judgment-log 129 章)。

- 規則は自分のポリシー(`~/.config/kokewm/policy/` の C#)に 1 行(段 2 から。`return policy.Build();` の前など):

  ```csharp
  policy.Animate(AnimationTrigger.State, Transition.Crossfade(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle));
  ```

- 全画面のキーを `Changes.ToggleState` で作っているなら、遷移を渡す(この版の SDK から):

  ```csharp
  changes.ToggleState(focused.Id, WindowState.Fullscreen, Transition.Crossfade(TimeSpan.FromMilliseconds(300), Curve.WayfireCircle));
  ```

  遷移のない `ToggleState(id, state)` は前のとおり即時(規則 `AnimationTrigger.State` はクライアントとタスクバーの求めと kokeWM のデコレーションのボタンのもので、ポリシーの命令には効かない)。前の版に戻すときは先に遷移の引数を消す(前の SDK はこの形を知らず、そのソースは組めない)。
- 動かないもの: 最初から全画面で開いた窓が全画面を出る時(窓が大きさを決めてから真ん中に置く)、スナップ、最大化から引き出すドラッグ、既定のポリシー(規則を宣言しない)。
- 見え方: 全画面に入る時は、題の帯が最初のフレームで消え、古い中身が少し伸びてから画面いっぱいへ広がる。全画面の窓のクライアントがまた全画面を求めると、その場で 300 ms 混ざる(動画なら少しの間、前の絵が残って見える。最大化を繰り返したときと同じ)。crossfade の間は窓を合成で描き、終わると直接の scanout に戻る。気になる見え方や重さがあれば知らせてほしい(J-6105)。
- 画面の抜き差し(2026-11-28 から): crossfade の途中に窓のいる画面を抜くか、画面の配置を変えると、その画面の窓の crossfade は終わり、窓はすぐ新しい場所に描かれる(前の版では、消えた画面の側から滑り込んだ)。

## ガラスのぼかしの面積の上限(M8 の普段使い、2026-11-24)

デコレーションのガラス(`UiBackdrop`)のぼかしには、出力ごと、フレームごとの面積の上限がある(judgment-log 131 章、134 章)。上限そのものは前の版と同じ。131 章で、どのガラスから面積を取るかと越えたことの見え方が変わり、この版(134 章)から、上限を越えたガラスも、持っているぼかしを描く(色だけに落ちない)。

- **上限**: 1 つの出力が 1 フレームに新しくぼかせるのは、その出力の物理の画素の 2 倍まで。1 つのガラスは、その片(ガラスの箱から、窓の中身が確かに覆う所を除いた所)を、ぼかしの届きだけ広げて出力で切った面積を使う。届きは半径 24 論理 px で、倍率 1 の出力でおよそ 160 物理 px、倍率 1.5 でおよそ 190 物理 px。`UnderClient` が既定の true で、中身が不透明と言わない窓(多くのクライアント)のガラスは窓の全部なので、最大化した窓 1 つで上限のちょうど半分を使う。上限の値はどの出力も 2 倍のまま(1080p の出力の 4 倍は、次の節の確かめの数を待つ。judgment-log 134 の J-10031)。
- **面積の取り方**: 面積は手前の窓から取る: 見えている一番手前の窓(ふつうはフォーカスのある窓)のガラスがいつも先で、そのフレームに新しくぼかせる。ガラス 1 つはふつう出力の画素のおよそ 1 倍までしか読まないので、一番手前の窓のガラス(窓に 2 つ以上あれば一番下のノードのもの)は入る(ぼかしの GPU の時間の見張りがその出力を色だけに落としている間を除く)。その次に、fx が写して動かすか薄さを変えている窓のガラス(下)が手前から、その次に下が変わって古くなったガラス(次の項)が古い順に入り、残りの面積を後ろの窓のガラスが手前から取る。fx が大きさと場所を変えて、または薄くして描く窓(開く、最小化、戻しのズームや飛ぶ動きとフェード、状態とグリッドの crossfade、ワークスペースの切り替えの滑り、Alt+Super+ホイールで不透明度を下げた窓、Alt+Escape の速い切り替えで暗くした窓)は、ガラスも窓と一緒に、窓が描かれる所で、窓と同じ薄さでぼかし(judgment-log 136 章)、面積を窓の場所で取る(一番手前の窓なら先。動く間と薄さが変わる間は、古くなったガラスより先: judgment-log 136 章の J-10265)。動く間と薄さが変わる間は、そのガラスは毎フレーム新しくぼかす(その分ぼかしの手間が増える。止まれば休みのガラスと同じく使い回す。薄くしたままの窓は薄い間ずっと止まったガラスと同じ重さ)。面積を越えて動くガラスは、ぼかさずに色だけ(持っているぼかしは前の場所のもの)。fx が写して描くほかの窓(wrot で回した窓、利用者のシェーダが描く窓)はガラスを描かず色だけなので、そのガラスは面積を最後に取り、後ろの窓のぼかしを奪わない(ログの行と数には、その窓のガラスが出ることがある)。閉じる窓のゴーストのガラス(下の「閉じる窓が枠を保つ」)は動くガラスの 1 つで、一番手前の窓のガラスと、効果で動くほかの窓のガラスの後に面積を取る(古くなったガラスと後ろの止まった窓のガラスより先)。
- **越えたガラス**(この版から): 面積に入らなかったガラスは、色(`Tint`)だけに落ちず、kokeWM が前にそのガラスを新しくぼかしたときのぼかし(持っているぼかし)を描く。そのフレームに新しくぼかすのは面積の内のガラスだけなので、1 フレームのぼかしの重さは前の版と同じ。
  - **止まった画面**: ガラスの下で何も変わらなければ、持っているぼかしは今のぼかしと同じで、上限の内のガラスと見分けがつかない。
  - **下が変わったとき**(後ろの窓の動画、後ろで窓が動く、開く、閉じる): そのガラスは少し古いぼかしを描き続け(古くなる)、出力の 3 フレーム(出力のリフレッシュ 3 回。止まった画面でも、動く窓と同じくリフレッシュごとに 1 回)を待ってから、一番手前の窓の次に面積を取って新しくぼかし直す(古いガラスが多ければ古い順に一つずつ)。見積りでは、DP-2(4K、144 Hz)で後ろの窓のガラスが一巡りするのにおよそ 35 ms、1080p の出力の最悪でおよそ 150 ms(judgment-log 133 の J-10016 の (4)。推論)。後ろに動画があれば、そのガラスのぼかしは毎フレームでなく数フレームおきに新しくなり、動画が少しかくかく、またはぼけて遅れて見える。後ろの窓が閉じると、そのぼかしの名残が数十 ms 残ることがある。ほかのワークスペースから戻ったときも、離れている間に後ろの窓の中身が変わっていれば、戻った初めの数十 ms は離れる前のぼかしが見えることがある(古いぼかしの 250 ms は、戻って古いと分かった時から数える)。
  - **古いままの上限**: 古くなってから 250 ms のうちにぼかし直せなかったガラスは、ぼかし直すまで色だけを描く(古すぎるぼかしを見せない)。新しく出たガラス(開いたばかりの窓、動かした窓、出力の描きの状態の作り直しの後)は持っているぼかしがないので、ぼかし直すまで色だけ(ふつうは数フレーム)。作り直しのうち、面の道の変わり(手前の窓の動画が overlay の面に載る、降りる。たとえば動画の上に通知やメニューが出たとき)は数えない: 持っているぼかしをそのまま描き、順にぼかし直す。
  - **動く、変わるガラス**: 上限を越えた窓を fx なしで動かす、大きさを変える、そのガラスの色や不透明度や半径が動く間は、そのガラスは色だけを描き続け(ぼかしと色が入れ替わってちらつかない)、止まってから 3 フレーム後に順にぼかし直す。
  - **画面の更新**: 古くて、ぼかし直しの番を待つガラスがある間だけ、kokeWM はその出力に次のフレームを、動く窓と同じくリフレッシュごとに求める。ぼかし直せないもの(一番手前の窓のガラスの後に面積が足りない)には求めない。不透明な窓の下に隠れたガラスは、番を 1 度だけ取り(3 フレームと 1 回)、かからなければその後は求めない。それで止まった画面はちゃんと止まる。
  - 値(3 フレーム、250 ms)はどちらも推論で、次の節の確かめの数で見直す(judgment-log 134 の J-10032、J-10033。覆せる)。
- **後ろの窓**: 後ろに全部隠れた窓も、出力に触れていれば面積を使う(隠れたガラスは描かれないので、ぼかし直しの番を 1 度取ってかからなければ、その後は取らない)。
- **見方**(読むだけ):
  - ログ: 越えたガラスごとに、窓と出力ごとに最初の 1 回だけ INFO が出る: 持っているぼかしを描くものは `a window's glass draws the blur it kept, refreshed in turn: past the output's blur area`、古いまま 250 ms を越えて色だけを描いたものは `a window's glass draws its tint alone: past the output's blur area`(前の版の行。どちらも同じ窓と出力で 1 回ずつまで)。「持っているぼかしを描く」の行と次の数には、まだ持っているぼかしがなく、ぼかし直すまで色だけを描くガラス(開いたばかりの窓など)も入る。`read` はそのガラスが読む面積、`left` は残っていた面積、`cap` は出力の上限(どれも物理 px)。`grep 'past the output' ~/.local/state/kokewm/logs/latest.log`。同じ窓がまた越えても、その窓が閉じるまで行は出ない(次の数で見る)。
  - `kokectl effects status`: 出力ごとのぼかしの行の終わりに、越えて持っているぼかしを描いたガラスがあれば `N glasses past the blur area keep their blur`(N はその出力の最後のフレームの数)、色だけを描いたものがあれば `M draw their tint alone now, T in the session`(前が無ければ `M glasses past the blur area draw their tint alone now, T in the session`。M は最後のフレームの数、T はセッションのフレームごとの和で、違うガラスの数ではなく、色だけのままのガラス 1 つでも画面の更新ごとに 1 増える。出力をつなぎ直すと 0 から)。止まった画面で T が増えなければ、色だけに落ちたガラスはない。越えたことのない出力の行には出ない。
  - 同じ行の、ぼかしの数(`R reuses`)の直後の `N glasses blur under an effect now, M in the session`(この版から。judgment-log 136 章)は、fx が写して描く窓(開く、最小化と戻し、フェード、crossfade、薄くしたままの窓、速い切り替えの暗い窓など)のガラスで、フレームがぼかしてよいと入れたものの数(N はその出力の最後のフレームの数、M はセッションのフレームごとの和。出力をつなぎ直すと 0 から)。新しくぼかした数ではない: 止まった写したガラスは前のぼかしを使い回しても数えるので、薄くしたままの窓があれば効果がなくても描くフレームごとに増える(judgment-log 136 章の J-10266)。1 つもなかった出力の行には出ない。
- **上限の内に収める**(自分のポリシーの側。この版ではふつう要らない): 後ろの窓のぼかしが遅れて見えるのを減らしたいときは、フォーカスのない窓のガラスを半径 0 にする(`BlurRadius = s.Focused ? 24 : 0`。半径 0 のガラスは色だけを描き、面積を使わない)、出力に見せる窓を減らす(最小化した窓は数えない)、1080p の出力では半径を小さくする(届きが減ってよく効く。4K の出力では窓そのものの面積が大きく、あまり効かない)。`UnderClient = false`(ガラスを枠だけにする)は最大化した大きな窓でだけ効く。
- **気にしてほしいこと**: 後ろの窓のぼかしが目に見えて遅れる、ちらつく(ぼかしと色だけが入れ替わる)、閉じた窓のぼかしの名残が長く残る、何も動いていない画面で kokeWM の CPU や GPU の使いが下がらない、と感じたら、上のログの行と `kokectl effects status` のぼかしの行を添えて知らせてほしい(J-6105)。上限を上げるか、GPU の時間に合わせて動かすかは、次の節の数で決める。

## ガラスのぼかしの時間を見る(M8 の普段使い、2026-11-24)

この版から `kokectl debug frames` が、デコレーションのガラスのぼかしのパスの GPU の時間(`blur`)も出す(judgment-log 133 章)。前の節の上限(出力の画素の 2 倍)を上げるか(1080p の出力の 4 倍)と、上限を越えたガラスが持っているぼかしを描く作り(KPC。この版から入った。134 章)の値(3 フレーム、250 ms)は、ユーザーの画面でのこの時間と、持っているぼかしが古いままだった長さで確かめる。kokeWM の側の測り(GPU の bench)は別にあり、ここはその確かめ。どれも読むだけで、何も変えない。

- **用意**: DP-2 に、ふだんの大きさの窓を 7–8 個開く(1 つは最大化でもよい)。全部の窓のガラスにぼかしを宣言したまま(今のポリシーのまま)。一番後ろの窓で動画を流す(全画面にせず、手前の窓のガラス越しに見えるように)。動画が後ろにあると、その上のガラスはフレームごとにぼかし直すので、時間は最悪に近い(1 フレームに新しくぼかすのは上限の内のガラスだけなので、KPC の入ったこの版でも 1 フレームの最悪は同じ。上限を越えた後ろの窓のガラスも順にぼかし直すので、ぼかしを回すフレームと 1 秒あたりのぼかしの回数は前の版より増える)。
- **60 秒の記録**(セッションの中の端末で):

  ```sh
  kokectl effects status | grep -E '^blur|DP-2'   # 始め
  for i in $(seq 60); do
    date +%T
    cat /sys/class/drm/card*/gt/gt0/rps_act_freq_mhz 2>/dev/null   # GPU の今の周波数(MHz)
    kokectl debug frames | sed -n '/^DP-2:/,/^[^ ]/{/^DP-2:/p;/^  blur /p;/^  total /p;/^  frame .* blur /p}'
    sleep 1
  done | tee blur-time.txt
  kokectl effects status | grep -E '^blur|DP-2'   # 終わり
  grep -cE 'backdrop blur overran|past the output' ~/.local/state/kokewm/logs/latest.log
  grep -E '^  frame .* blur ' blur-time.txt | sort -u | sed -E 's/.* blur ([0-9.]+) .*/\1/' | sort -n |
    awk '{v[NR] = $1} END {if (NR) print NR " frames: p50 " v[1 + int((NR - 1) * 0.5 + 0.5)] ", p90 " v[1 + int((NR - 1) * 0.9 + 0.5)] ", max " v[NR] " ms"}'
  ```

- **読み方**:
  - `debug frames` の `blur` の行: DP-2 の最新の 120 フレーム(古さでは消えない。DP-2 が毎リフレッシュ描けば約 0.8 秒、動画だけが動けば数秒)のうち、ぼかしのパスを回したものの p50、p99、最大(ms)と、そのフレームの数(`(N frames)`)。ガラスが持っているぼかしを描いただけのフレームは数えない(ぼかしのパスがないので、時間 0 ではなく測りなし)。
  - `blur` の行がない秒は、最新の 120 フレームにぼかしを回したものがない: 持っているぼかしだけを描いたか、見張りが DP-2 のガラスを色だけに落としている(`effects status` の DP-2 が `fallback (...)`、ログに下の WARN)。落ちると、時間が高く出るのではなく、`(N frames)` が減ってから行が消える。
  - フレームの行: `debug frames` は出力ごとに最新の 5 フレームの行も出す。ぼかしを回したフレームの行では、`ms (total …)` の前の最後の値 `blur X.XXX` がそのフレームのぼかしの時間。上の記録はその行も残し、最後の命令が 60 秒のフレームの行(同じフレームは 1 回に数える。1 秒に最大 5 つで、60 秒で最大約 300)の p50、p90、最大を出す。
  - ぼかしの GPU の時間の見張りの予算は 1 フレーム 1 ms。落ちるのは、測ったフレームが 2 秒続けて全部 1 ms を越えたときだけ(24 フレーム以上。1 つでも 1 ms 以下なら数え直す)で、その出力のガラスは色だけに落ち、10 秒(続けて落ちると倍に、80 秒まで)冷やしてから試し直す(試しのフレームの半分以上が越えれば、また落ちる)。だから、今の上限いっぱいで `blur` の p99 や最大が 1 ms を越える行は珍しくなく(bench でも p99 は 1.2–1.8 ms)、それだけでは落ちない。落ちたかは WARN と `effects status` で見る。上限の決めの規則の数は、最後の命令の p90(0.8 ms 以下なら、規則の 2 割の余りがある)。
  - 比べる数: kokeWM の bench(2026-11-24、この機械。judgment-log 133.3、133.4)は GPU が全速で回った時の数(遅らせの 2 ms のパスが 1.88–2.00 ms で済んだ)で、今の上限いっぱい(DP-2 で 4–5 窓のガラスを毎フレームぼかし直す)のぼかしの時間は中央値約 0.47–0.60 ms、p90 約 0.74–0.93 ms(ふだんの窓の大きさなら 4 窓で 0.74–0.80)、p99 約 1.2–1.8 ms。これは下限から中ほどの見積りで、GPU がほかの仕事で混むと長くなる(10 月の測りでは、同じ機械の同じぼかしが 1.5–3.3 倍)。ここの数が bench に近ければ bench の勧め(4K の上限は上げない)のまま。はっきり高ければ(1.5 倍より上)、KPC のぼかし直しと 1080p の出力の 4 倍の余りが減るので、上限や KPC の値を変える前に知らせてほしい(その時 GPU を使っていたもの、ゲームやほかの動画も)。周波数の行がずっと 2400 前後なら、bench と同じ時計。
  - `effects status` の DP-2 のぼかしの行: `N blurs in M batches, R reuses`(始めと終わりの差が 60 秒のぼかし直しとまとめと使い回しの数)と、越えたガラスがあれば `K glasses past the blur area keep their blur` と `P draw their tint alone now, Q in the session`(前の節)。
  - 持っているぼかしが古いままだった長さ: 上限を越えた後ろの窓のガラスは、後ろの動画で古くなり、順にぼかし直す。古いまま 250 ms を越えたガラスは、ぼかし直すまで色だけを描き、そのフレームごとに `Q in the session` が 1 増える。だから、始めと終わりの Q の差が 0 なら、どのガラスも 250 ms のうちにぼかし直せた。差が 0 でなければ、その数(ガラスとフレームの組の数。144 Hz で 1 秒色だけのガラス 1 つが約 144)を知らせてほしい(3 フレームと 250 ms を見直す数になる)。ログの INFO `draws its tint alone` の行も、その窓で初めて色だけに落ちた時に 1 回出る。
  - ログの数: 落ちた時の WARN `the decorations' backdrop blur overran its GPU time budget or could not get its images: the glasses draw their tint alone, and the blur is tried again after the cooling`(戻った時は INFO `the decorations' backdrop blur is within its GPU time budget again`)と、前の節の INFO `past the output's blur area` の行の数。WARN を見るには `grep 'backdrop blur overran' ~/.local/state/kokewm/logs/latest.log`。
- 1080p の出力も確かめるなら(その上限を 4 倍にする前に。任意): 同じ記録の `DP-2` を `DP-1` か `DP-4` に替え、その出力に同じように 7–8 窓と後ろの動画を置く。bench の 1080p の 4 倍の p90 は 0.40–0.65 ms で、混んだ GPU では 1 ms に届きうる。
- `blur-time.txt`、`effects status` の 2 回の行、ログの数、最後の命令の 1 行を知らせてほしい。どれにも窓の題や app id は出ない。

## Firefox が落ちた件と開けるファイルの上限(M8 の普段使い、2026-11-24)

2026-11-24 15:12(と M7 の版の 11-16、11-18)に Firefox が落ちたのは、kokewm が開けるファイル(fd)の上限 20000 に届いたため(judgment-log 135 章)。Firefox の動画のバッファ(1 つに fd 2 つ)が 37 時間で約 4000 溜まり、最後の約 6 分で fd が約 11,600 増えた。上限に届いた時、kokeWM が使う Wayland のライブラリ(wayland-backend)が、落とされた fd の後の fd を別の要求に渡し、Firefox は自分のものでないバッファで致命の誤りを受けた。バッファの溜まりが Firefox の漏れか kokeWM の release の出し忘れかは、まだ決まっていない(五分五分)。この版はどちらでも落ちないようにし、どちらのせいかをログで見分けられるようにした。

- **変わったこと**:
  - **上限を上げる**: kokewm は起動の時に自分の上限を hard の上限(この機械では 524288)まで上げる。ログの頭に INFO `the open-file limit is raised; the processes kokeWM starts keep the one it had`(`soft_from=20000 soft_to=524288 hard=524288`)。kokeWM が起こすプログラム(ランチャー、バインドのプログラム、fcitx5、portal など。そこから開いた Firefox も)は、今までどおり 20000 で始まる。
  - **尽きる前に知らせる**: 開いた fd が上限の 50 %、75 % を越えると WARN、90 % で ERROR の `open files near the limit` が 1 回ずつ出る(`top` は dmabuf のバッファを多く持つ 3 つのクライアント、`objects_top` は下の object の fd を多く持つ 3 つ。45 % 以下に戻れば INFO `open files eased below the levels`)。上限が 524288 なので、ふつうの使い方では出ない。出たら何かが溜まり続けている。
  - **1 つのクライアントの上限**: 1 つのクライアントが持てる dmabuf のバッファは 16384 か、面のファイルで 8 GiB まで。半分(8192 か 4 GiB)で WARN `a client holds half the dmabuf wl_buffers or bytes it may` が接続ごとに 1 回出る(全部のバッファを手放してまた半分に届いても、同じ接続ならもう出ない: judgment-log 145 章)。越えると、そのクライアントだけが終わる(WARN `a client is ended: past its cap of dmabuf wl_buffers (no_memory)`。クライアントは `too many dmabuf wl_buffers: …` か `too much dmabuf memory: …` を受ける)。Firefox の動画のバッファの大きさは動画による(診断の見本は 1 つ約 1.25 MB で、それなら約 6500 で 8 GiB に届く)。fd が上限の 90 % 以上の間は、10 秒に多くて 1 回、fd を一番多く持たせるクライアント(dmabuf の面の fd と、下の object の fd の和)が kokeWM の開いた fd の 1/4 以上を持てば、そのクライアントを終える(ERROR `kokeWM is out of open files: the client holding the most is ended (no_memory)`。`holder` はその dmabuf の行(dmabuf がなければ `none`)、`objects` は object の fd の行。そうでなければ ERROR `… none is ended` で知らせるだけで、90 % に上がるたびに 1 回)。この落としが働くのは上限が低いまま(上げられず 20000 のままなど)のときだけ: 524288 では、1 つの接続の数える道の上限(16384 のバッファ、面の fd で多くて約 65536)と下の 2 つ(要求に取られない fd 1024、object の fd 8192)の和は約 74752(上限の約 14 %)で 1/4 に届かないので、それらの上限が後ろ盾(judgment-log 145 章)。数えない道のうち 3 つには上限がなく、1 つの接続でも表を埋めうる: 読まないクライアントへの fd 付きのイベント(keymap など)の送りの列、クライアントが壊した syncobj の timeline を surface の同期の点が持つ間の fd、画面の取り込み(image-copy)で源が変わるのを待つフレームが持ち続ける、クライアントが壊したバッファ(取り込みの session の数に上限がない。3 つ目は 2026-11-28 に記録に足した)((2026-12-10)取り込みのセッションは今は 1 つのプログラムの接続ごとに 64 まで(下の「画面の取り込みのセッションの上限」)。それでもこの道に上限がないのは、取り込みのフレームがセッションより長く生き、付けたバッファを持ち続けるため。judgment-log 150 章の J-12560)(落としもこの 3 つを数えない。judgment-log 付録 A の「合成器の fd 表」)。上限はどれも接続ごとで、1 つのプログラムは接続をいくつも開けるので、多くの接続を開く壊れたか悪意のあるプログラムはまだ表を埋めうる(どの接続も 1/4 に届かず、落としは誰も終えない。judgment-log 付録 A の「合成器の fd 表」)。X11 のアプリはどれも Xwayland という 1 つのクライアントなので、上限や落としは X11 のアプリをまとめて終え、下の行は Xwayland の pid を名にする。
  - **object の fd の予算**(2026-11-27、judgment-log 145 章): dmabuf のバッファのほかに、クライアントの wl_shm の pool と shm の wl_buffer(1 つに fd 1 つと数える)と、dmabuf の params(作りかけの dmabuf。1 つに 4 つと数える)、syncobj の timeline(1 つ)、commit 前の security context(2 つ)、wl_buffer を壊した後も surface が持つバッファ(見せているもの、attach して commit していないもの、commit して当たる前のもの。shm は 1 つ、dmabuf はその面の数)も kokeWM に fd を持たせる。数は上限の見積り(どの buffer がどの pool のものかは見えない)。1 つのクライアントの分が 8192 を越えると、そのクライアントだけが終わる(WARN `a client is ended: past its budget of fds for its objects (no_memory)`。欄は `objects=pid:P,shm_pools:a,shm_buffers:b,dmabuf_params:c,timelines:d,security_contexts:e,destroyed_buffer_fds:f,fds:n` と `budget=8192`。クライアントは `too many file descriptors held for this client's objects: N (limit 8192)` を受ける)。確かめるのは fd の見本の時(毎秒)で、kokeWM の開いた fd が 8192 以上の間だけ(ふつうのデスクトップはそれより少ない)なので、1 秒の間に送る分だけ越えうる。ふつうのアプリは窓ごとに pool と buffer を少し持つだけで、届かない(推論。数えてはいない)。
  - **要求に取られない fd**(同じ): 1 つの接続が、まだどの要求にも取られない fd を 1024 より多く送る(fd だけを先に送り続ける)と、その接続だけが「this client sent more than 1024 file descriptors that no request has taken」(wl_display の誤り 2、`no_memory`)で終わり、kokeWM のログに下の WARN `a client was ended by a protocol error`(`code=2`)が出る。ふつうのクライアントは fd をそれを運ぶ要求と一緒に送るので届かない(写した wayland-backend の patch 3)。
  - **終えたクライアントはすぐ片づく**(同じ): 見本の予算と 90 % の落としで終えたクライアントは、その場で片づけ、持っていたバッファと fd をすぐ放す(前は、そのクライアントが何かを送るまで残り、次の落としがまた同じクライアントを選びえた)。予算が誰かを終えた見本では 90 % の落としはせず、次の見本が片づけの後の数で決める。
  - **sandbox の listener**(同じ): flatpak などの launcher が作る security context の listener は、kokeWM 全体で 1024 まで(1 つに fd 2 つ)。越えると WARN `a sandbox's listening socket is not served: kokeWM serves as many as it may` が出て、その sandbox のアプリは繋げない(WARN は上限に届くたびに 1 回で、次に 1 つ serve されるまでの断りは DEBUG の同じ行: judgment-log 145.3 の J-11229。launcher はアプリごとに 1 つ作り、アプリが終われば閉じるので、ふつうは届かない。推論)。
  - **上限で落ちた fd**: それでも上限に届いて fd を受けられなかったクライアントは、そのクライアントだけが「the compositor could not receive the file descriptors this client sent (…)」(wl_display の誤り 3)で終わり、kokeWM のログにも WARN `a client was ended by a protocol error`(`pid`、`interface`、`code`。誤りの文は書かない)が 1 行出る(kokeWM がクライアントを誤りで終えたときはいつも出る)。前のように、ほかのバッファの fd を受けて分かりにくい誤り(`Invalid stride … for plane 0`、ほかのクライアントの `Error 71`(プロトコルの誤り)など)で落ちたり、後の要求がみな 1 つずれたりはしない。
  - **セッションは 60 秒もつ**: TTY で fd が尽きて画面を出せないとき、前は約 3 秒(8 回)でセッションごと終わった。今は WARN `presenting fails: kokeWM is out of open files; retrying` を出して(1 分に多くて 1 回)試し続け、60 秒続いたときだけ終わる(ERROR `presenting has failed for want of open files`)。fd が上限にある(残り 16 以下)ときの描画の失敗は、誤りが errno を言わなければ fd 切れと数える(Vulkan はフェンスの書き出しで fd が足りなくても errno を言わない。2026-12-11 の段 GF から、EINVAL などほかの errno を言う失敗は上限でも fd 切れと数えない)。その間、画面は止まって見えうるし、koke-gpu の ERROR `DMA_BUF_IOCTL_EXPORT_SYNC_FILE failed: Too many open files` が試し直しごと(約 1 秒に 1 回)に出うる。
  - **kokeWM の側の release の直し**: 動画の層を消した後の subsurface と、壊した surface の溜まりのバッファを release するようにした(Smithay の patch 15、16)。溜まりが kokeWM のせいだったなら、これで止まる。(2026-11-27)壊した surface の溜まった commit が見えているバッファを付け直していたときも、そのバッファは最後の使い手(描きと scanout)が放した後に 1 回だけ release する(patch 15 の変え。前は使っている間に 1 回、後でもう 1 回 release した。judgment-log 145 章)。
- **決めるための 1 日**(お願い): この版を入れ、ふだんどおり 1 日使う。動画をいくつも開いて止める、タブを閉じる、を混ぜる。その日は Firefox の about:config の `gfx.webrender.compositor` を既定(true)のままにしておく(false にすると動画が別のバッファで来ないので、どちらのせいかが出ない。前の止め手当てで false にしていたら戻す)。上の上限があるので、Firefox の溜まりで kokeWM の fd が尽きることはまずない(溜め続ければ、上の 1 つのクライアントの上限で Firefox だけが終わる。その時は WARN の行が残る)。それでも尽きると(いくつものクライアントが持つ、上限を上げられなかった)、その間に GPU の描き終わりを待つ dmabuf を commit したクライアントは、何を持つかによらず終わりうる(WARN `disconnecting a client` と `a client was ended by a protocol error`。クライアントは `cannot wait for a dmabuf fence: Too many open files` を受ける。今はそのまま。judgment-log 135.7)。
- **見方**(読むだけ):
  - census の行(15 分ごと): `census at=interval n=… uptime_s=… rss_kib=… fds=N fd_limit=L kinds=…`。`fds` は kokewm の開いた fd、`fd_limit` は今の上限。`kinds` の `app.dmabuf_buffers:N` がクライアントの dmabuf のバッファの全部で、`app.dmabuf_never_attached:N/バイト`(一度も見せていない)、`app.dmabuf_attached_unreleased:N/バイト`(見せて、kokeWM がまだ release していない。見えている窓の数ほどはふつう)、`app.dmabuf_released_idle:N/バイト`(kokeWM が release したのに、クライアントがまだ壊していない。再生中の動画ごとに十数個ほどはふつう。推論)に分かれる(0 の種類は出ない)。
  - 各 census の行の後の `dmabuf holders top=pid:P,live:N,never:N,unreleased:N,released_idle:N,queued:N,orphan_held:N,fds:N,bytes:B,per_bo_max:N,freed:k/m;…`: バッファを多く持つ 3 つのクライアント(`;` で区切る)。`live` はその pid の生きたバッファ、`never`、`unreleased`、`released_idle` はその分け、`queued` は kokeWM(Smithay)がまだ当てていない commit のうちバッファを持つもの(ふつう 0)、`orphan_held` は `unreleased` と `queued` のうち、クライアントが wl_subsurface を壊して wl_surface を残した surface(孤児。どこにも出ない)とその子が見せているか溜めているもの(手放すのはクライアントで、kokeWM が release を止めているのではない。ふつう 0)、`fds` と `bytes` は kokeWM がその pid のために持つ面の fd とファイルの大きさ、`per_bo_max` は 1 つのファイルに乗った一番多いバッファ、`freed:k/m` は見本の m 個のうち、Firefox などがもう手放し kokeWM の fd だけが生かしているもの k 個。
  - どの pid が Firefox か: `ps -o comm= -p <pid>` が Firefox の名(`firefox` など)を出す pid(Firefox を開き直すと変わる)。
- **どちらのせいか**(1 日の終わりの行で):
  - Firefox の pid の `live` が数十から数百で落ち着き、`app.dmabuf_buffers` が増え続けない: 前の溜まりは kokeWM のせいで、この版の直し(patch 15、16)で止まった。
  - Firefox の pid の `released_idle` が増え続ける(`freed` の k が m に近い): kokeWM は release を送り、Firefox がバッファを持ち続けている(Firefox の漏れ)。上の上限が後ろ盾(4 GiB で WARN、8 GiB で Firefox が終わる)。そのときは Firefox を毎日開き直すか、`gfx.webrender.compositor` を false にする。
  - `unreleased` か `queued` が増え続け、その増えを `orphan_held` が同じだけ説明する(census の `surfaces` も一緒に増えがち): Firefox がどこにも出ない surface を残し、そのバッファを持たせ続けている(Firefox の側)。
  - `unreleased` か `queued` が `orphan_held` を越えて増え続ける: まだ kokeWM の側。下の行を送ってほしい。
  - `never` が増え続ける: Firefox が見せないバッファを作り続けている(Firefox の側)。
- **送るもの**: 次の行だけ(数と pid だけで、窓の題や URL は入らない)と、どの pid が Firefox だったか、Firefox がまた落ちたならその時刻:

  ```sh
  grep -E 'census at=|dmabuf holders|open-file limit|open files|half the dmabuf|past its cap|past its budget|ended by a protocol error|disconnecting a client' ~/.local/state/kokewm/logs/latest.log > fds-report.txt
  ```

  ログアウトした後なら `latest.log` の代わりにその日の `session-<日時>-<pid>.log`。もっと確かめたければ(任意)、Firefox を `WAYLAND_DEBUG=1 firefox 2>&1 >/dev/null | grep -E 'wl_buffer#|wl_subsurface#|get_subsurface|wl_surface#[0-9]+\.destroy' > ff-wl.log` で開き、短い動画を 5–10 本流して止め、1 分待って Firefox を閉じたものも(物の番号だけで、題や打った文字は入らない)。
- **今は要らなくなったこと**: fd の数を見て Firefox を開き直すこと(`prlimit` の手当ても)。この版では上限が 524288 で、kokeWM が 50 % で知らせる。動画のバッファの VRAM(診断の見本で 1 つ約 1.25 MB)は溜まれば減らないので、上の「どちらのせいか」が Firefox の漏れと出るまでは、気になれば Firefox を開き直す。

## Firefox が落ちた件と色の作り手の上限(M8 の普段使い、2026-11-25)

2026-11-25 04:40(11-24 19:40 UTC)に Firefox が落ちたのは、kokeWM が Firefox を Wayland の `no_memory`(「too many image description creators」)で終えたため(judgment-log 137 章)。Firefox は about:config の `gfx.color_management.hdr` が true のとき、動画に色の記述を付けるのに色の作り手(`wp_image_description_creator_params_v1`)を作り、そのいくつかを仕上げ(`create`)ずに残す。この作り手には捨てる要求がなく(`create` がただ 1 つの終わり)、仕上げなかったものは Firefox が閉じるまで kokeWM に残る。kokeWM は 1 つのクライアントの仕上げていない作り手を 64 までにしていて、65 個目で Firefox を終えた。前のセッションでは Firefox を開いて約 2 時間で 64 に届いた(15 分で多くて 22 個)。kokeWM が作り手を漏らしているのではない(仕上げた作り手の場所が返ることを試験で確かめた)。

- **変わったこと**:
  - **上限を上げた**: 1 つのクライアントが仕上げずに持てる作り手は 4096(色の記述の object と同じ)。前のいちばん速い残し方(1 時間に約 30)でも、Firefox を約 138 時間開いたままにしないと届かない。越えれば、そのクライアントだけが今までどおり終わる(WARN `color: too many image description creators; the client is ended (no_memory)`)。
  - **64 で知らせる**: あるクライアントの仕上げていない作り手が 64 に届くと、WARN `color: a client holds many unfinished image description creators; only their create or the client's going gives them back` が出る(接続ごとに 1 回。全部を手放してからまた 64 に届いても、同じ接続ならもう出ない: judgment-log 145 章。`client`、`pid`、`creators=64`、`budget=4096`。数と pid だけ)。その pid が Firefox なら(`ps -o comm= -p <pid>`)、Firefox がまた作り手を残している。気になれば Firefox を開き直すと 0 に戻る。
  - **去るときの数**(DEBUG): 仕上げていない作り手を持ったまま去ったクライアントについて、DEBUG `color: a client went with unfinished image description creators` が 1 行出る(`client`、`pid`、`creators` と、設定していたものの組ごとの数 `nothing`、`tf_only`、`primaries_only`、`both`、`with_luminances`。数と pid だけ。`pid` はそのクライアントの色の予算を作ったときにソケットから読んだもの: 去った後は読めない)。Firefox がどの検べで止まったかの手がかり。ログは info なので、ふだんは出ない(出すには kokewm に `KOKEWM_LOG=info,kokewm_core::app::color=debug` を渡す。GDM の起動での渡し方はまだ用意していない)。
- **止め手当て**(今は要らない。選べる): about:config の `gfx.color_management.hdr` を既定の false に戻し(「リセット」)、Firefox を開き直す。Firefox は動画の色の記述を作らなくなり、作り手も作らない。代わりに失うもの: HDR の動画をそのまま渡すことと、HDR の画面の見分け。今の出力はどれも SDR なので、見える違いは小さいはず(推論)。効いたかは、動画を流す間も census の行に `color.creators` が出ないこと。
- **見方**: census の行(15 分ごと)の `kinds` の `color.creators:N` が、全部のクライアントの仕上げていない作り手の和(0 なら出ない)。Firefox を開いている間は増えて減らず、Firefox が閉じると 0 に戻るのは今までどおり。
- **送るもの**(数と pid だけ): Firefox がまた終えられたときや WARN が出たとき、

  ```sh
  grep -E 'census at=|unfinished image description creators|too many image description creators|ended by a protocol error' ~/.local/state/kokewm/logs/latest.log > creators-report.txt
  ```

  と、どの pid が Firefox だったか。

## wayvnc から操作する

kokeWM のセッション内で wayvnc を起動すると、通常の Wayland ソケットから物理キーボード・マウスと同じ seat を操作できる。kokeWM 側の追加設定は不要。security-context で隔離した接続には仮想入力を公開しない。ロックの解除にも使えるため、接続先を信頼できる相手に限り、認証と暗号化を設定する。

- 1 台だけ操作する場合は `wayvnc -o 出力名`、全体なら `wayvnc -a`。出力を指定したポインタはその出力が外れると絶対移動を受け付けなくなるので、別の出力を選び直す。
- 遠隔入力でも idle の時間を数え直し、DPMS で消えた画面を点ける。ロック中はロック画面だけを操作でき、IME とショートカットは働かない。解除後は通常のショートカットと IME が使える。VT 切り替えやポリシーの切り替えなど緊急の組は物理キーボード専用。
- 動作確認では、各画面の隅への移動、ドラッグ、縦横のスクロール、文字の変換と確定、ボタンを押したままの切断を試す。入力を無効にする `-d` は付けない。

## 動画の間に画面が消える件と idle の抑え(M8 の普段使い、2026-11-25)

2026-11-25 06:05(11-24 21:05 UTC)、Firefox が動画を流している間に、DPMS(`dpms_timeout` 2700 秒)が出力を切った(judgment-log 138 章)。そのセッションでは Firefox の「画面を点けておく」(wake lock)が kokeWM に 1 度も届いていなかった。前のセッションまでは `org.freedesktop.ScreenSaver` で届いていた(ログの `a program holds the idleness back`)。Firefox は wake lock の道を FreeDesktopScreensaver → FreeDesktopPower → FreeDesktopPortal → GNOME → XScreenSaver → WaylandIdleInhibit の順に試し、D-Bus の呼び出しが 1 回失敗すると次の道に移って戻らない(その Firefox のプロセスの間ずっと)。なぜ最初の ScreenSaver の呼び出しが失敗したかは、まだ分からない。3 番目の portal の道は、今の `kokewm-portals.conf`(`default=kde`)では KDE の backend に行き、それは PowerDevil に聞くが、kokeWM のセッションに PowerDevil はない。Firefox には失敗と見えず(見方の推論)、kokeWM には何も来ない(2026-12-10 の注: 見本は Inhibit を gtk に送るようになった。下の「portal の選び」)。kokeWM の D-Bus の側は変わっておらず、名前も取れていた。

- **変わったこと**:
  - **PowerManagement も受ける**: kokeWM が `org.freedesktop.PowerManagement`(`/org/freedesktop/PowerManagement/Inhibit` の `org.freedesktop.PowerManagement.Inhibit`)も持つ。Firefox の 2 番目の道(FreeDesktopPower)で、ScreenSaver で失敗した Firefox も、portal に落ちる前にここで kokeWM に届く。抑えは ScreenSaver のものと同じに idle の通知と DPMS を止める(1 つの表。プログラムが去れば放す)。Chromium の系のプログラム(Electron のアプリを含む)もこれを使うことがある(推論): 画面を点けておくためでなく、眠り(suspend)を止めるためだけの抑え(音だけを流す間、ダウンロードの間)に。qBittorrent の「ダウンロードの間は眠らない」もこれを呼ぶかもしれない(その binary に PowerManagement の名前とパスと interface の文字があるが、login1 や GNOME のセッションマネージャより先に試すかは分からない)。kokeWM はそういう抑えも idle の抑えとして受けるので、その間は DPMS で画面が消えず、idle の通知(ext-idle-notify)も止まる。swayidle のような idle で錠をかけるものを使えば、裏で音を流す間やダウンロードの間は錠もかからない(今の設定に idle の錠はなく、`dpms_timeout` だけ)。音やダウンロードだけで画面が消えなくなったら、下の行の `face` と `sender`(と DEBUG の行の `application`)を見る(どうするかは Firefox のログの後に決める。judgment-log 付録 A)。
  - **ログに出るもの**(INFO。数と pid と、呼び手の D-Bus の unique name だけ。プログラムが自分で名乗った名前と理由は DEBUG の行だけ: judgment-log 145 章):
    - 起動に 1 行: `koke_dbus::publish: the D-Bus faces are published faces="ScreenCast DisplayConfig … ScreenSaver PowerManagement" names="… org.freedesktop.ScreenSaver org.freedesktop.PowerManagement"`。名前が取れなかった面は前からの WARN `another process owns the name; its face is not published`。後で失えば WARN `the connection to the session bus closed: the D-Bus faces no longer answer`(セッションバスへの接続が切れたとき。そのときは D-Bus の抑えを全部放し、INFO `the connection to the session bus closed: every idle hold is released` が `released`(放した数)と `holds=0` を言う。もう誰も `UnInhibit` できないので: judgment-log 145 章)か `the bus took a D-Bus face's name away: the face no longer answers`。
    - D-Bus の抑え: `koke_dbus::mutter::idle_holds: a program holds the idleness back face="org.freedesktop.PowerManagement" cookie=… sender=… holds=…`、放すと `a program no longer holds the idleness back`、抑えを持ったままプログラムが去ると `a program that held the idleness back went`(`sender`、`faces`、`released`、`holds`。全部を放してから去ったプログラムには出ない: judgment-log 145.3 の J-11214)。`face` がどの道か、`sender` が呼び手の接続(D-Bus の unique name)、`holds` が今の抑えの数。行の target は前の `koke_dbus::mutter::screen_saver` から `koke_dbus::mutter::idle_holds` に変わった(前の grep は 0 を返す)。
    - プログラムが自分で名乗った名前と理由(`application`、`reason`)は、DEBUG の行 `a program names its hold of the idleness face=… cookie=… application=… reason=…` だけに出る(それぞれ 128 バイトまで。gtk の portal の道では `application` が sandbox のアプリの app id になるので、ふだんのログには書かない: judgment-log 145 章)。出すには kokewm に `KOKEWM_LOG=info,koke_dbus::mutter::idle_holds=debug` を渡す(GDM の起動での渡し方はまだ用意していない)。
    - 上限(judgment-log 145 章): 1 つの接続が持てる抑えは 64、全部で 4096(見張る接続も 4096 まで)。越えた `Inhibit` は `org.freedesktop.DBus.Error.LimitsExceeded` で断る(何も変えない。DEBUG `an idle hold is refused`)。呼び手の接続の見張りを置けない `Inhibit` も断る(`org.freedesktop.DBus.Error.Failed`、WARN `cannot watch a program that would hold the idleness back: its Inhibit is refused`): 見張れない抑えは、プログラムが去っても残り、画面を点け続けうる。
    - Wayland の idle inhibitor: `kokewm_core::app::idle: a client made an idle inhibitor pid=… holds=true`(`holds` は今 idle を止めているか: その surface と親の surface がどれもマップされていて(バッファを持ち)、その窓か layer かロックの surface が点いた出力に見えているか。unmap した subsurface の inhibitor は、親の窓が見えていても止めない: judgment-log 145 章)、見えるようになったときと見えなくなったとき(別のワークスペース、最小化、DPMS、subsurface の unmap)に `an idle inhibitor holds the idleness back` / `an idle inhibitor no longer holds the idleness back`、`a client destroyed an idle inhibitor pid=… held=…`、`an idle inhibitor went with its surface pid=…`(surface が先に去った: クライアントが inhibitor を壊さずに去ったか、surface だけを壊した。surface だけのときは inhibitor を壊すまで census に数える)。
  - **census**(15 分ごとの行の `kinds`): `idle.dbus_holds:N`(プログラムの D-Bus の抑えの数)と `idle.inhibitors:N`(生きている Wayland の idle inhibitor の数)。0 なら出ない。
- **見方**: Firefox で音のある動画を前に出して 30 秒流し、

  ```sh
  grep -E 'D-Bus face|idleness back|every idle hold|idle inhibitor|its face is not published|cannot publish the face' ~/.local/state/kokewm/logs/latest.log | tail -20
  ```

  - `face="org.freedesktop.ScreenSaver"` か `face="org.freedesktop.PowerManagement"` の行が出れば、そのプログラムは D-Bus で kokeWM に届いている(Firefox か、gtk の portal の道か、ほかのプログラムかは、INFO の行からは言えない。DEBUG の行の `application` で見る)。
  - `a client made an idle inhibitor` が出れば Wayland の道(`ps -o comm= -p <pid>` で Firefox か見る)。
  - どれも出なければ、Firefox の側のログ(下の about:logging)でどの道かを見る: portal の道(下の選び)とは限らない。kokeWM の行は kokeWM の答えたものだけを言う: 呼び出しが kokeWM に届かなかったときや、zbus が kokeWM のコードに渡す前に断ったとき(ない object、違う引数の型)は何も残らない。そのときは次の Firefox のログで見る。
  - Firefox の側で確かめるには about:logging を開き、ログのモジュールに `LinuxWakeLock:5` を入れて始め、動画を流して止め、ログを見る。`SendInhibit() WakeLockType …` がどの道か(`FreeDesktopScreensaver`、`FreeDesktopPower`、`FreeDesktopPortal`、`WaylandIdleInhibit`)。最初の失敗の理由は、`MOZ_LOG=LinuxWakeLock:5` を付けて新しく起こした Firefox のログの `DBusInhibitFailed` の行に出る。その行の誤りの文をエージェントに渡すと、なぜ ScreenSaver が失敗したかを調べられる。
- **portal の選び**(ユーザーの `~/.config/xdg-desktop-portal/kokewm-portals.conf`。kokeWM 自身はこのファイルを変えない。インストーラは、ないときだけ見本を入れ、あるものは上書きしない: 上の「自分の設定に要るもの」の 4。見本の既定は 2026-12-10 から gtk(ユーザーの答え、judgment-log 150 章の J-12540。前は Firefox のログを見るまで変えないとしていた)): portal の Inhibit に頼るプログラム(Firefox が 3 番目の道まで落ちたとき、sandbox の中のアプリ)のための 2 つの選択肢。見本 `data/kokewm-portals.conf` は `[preferred]` に gtk の行を持ち、`none` の行を注で持つ:
  - `org.freedesktop.impl.portal.Inhibit=gtk`(見本の既定。2026-12-10 から): xdg-desktop-portal-gtk の Inhibit は、GNOME のセッションマネージャ(`org.gnome.SessionManager`)がないとき `org.freedesktop.ScreenSaver` を呼ぶ。kokeWM はそれを受けるので、ログに `face="org.freedesktop.ScreenSaver"` の行が出る(`sender` は portal の backend の接続。portal が渡す名前は DEBUG の行の `application` だけ。M8 の見直しの引いた xdg-desktop-portal-gtk 1.15.3 の源では、それはアプリの app id: ここでは確かめていない)。確かめたこと: 入っている xdg-desktop-portal-gtk 1.15.3 の中の文字に `org.freedesktop.ScreenSaver`、その 2 つのパス、`UnInhibit` と `org.gnome.SessionManager` があり、sway が配る `sway-portals.conf` の注も「gtk の実装は org.gnome.SessionManager と org.freedesktop.ScreenSaver を使う」と言う。推論(源は読んでいない): セッションマネージャがなければ ScreenSaver を使い、渡すのは idle の抑えだけ。gtk の backend が ScreenSaver の `GetActive` を呼んでも、kokeWM は出していないので答えない。
  - `org.freedesktop.impl.portal.Inhibit=none`(見本では注の行。もう 1 つの選び): xdg-desktop-portal が Inhibit の portal を出さなくなる(確かめたこと: 入っている `portals.conf(5)` の `none` は「この interface の実装を出さない」)。その後どうなるかはプログラム次第: Firefox は portal で失敗し、GNOME の道(ない)を経て Wayland の idle-inhibit に落ちうる(推論: Firefox の道の順と sway の注から。Firefox がその道まで届くかは Firefox のログで見る)。その inhibitor は surface が点いた出力に見えている間だけ数えるので、別のワークスペースに置いた動画の窓では画面が消える。portal だけに頼るプログラム(sandbox の中の多くのアプリ)は、抑えそのものを失う(画面が消えるのを止められない)。
  - 変えたら xdg-desktop-portal が読み直すまで効かない(kokeWM のセッションに入り直すのがいちばん簡単)。
  - 2026-12-10 より前に入れた `kokewm-portals.conf` には gtk の行がない。`[preferred]` の下に `org.freedesktop.impl.portal.Inhibit=gtk` を足して、ログインし直す(xdg-desktop-portal は起動のときに読む)。gtk の行には xdg-desktop-portal-gtk が要る(入っていないときに xdg-desktop-portal がどうするかは `portals.conf(5)` に書いてない)。gtk の backend が ScreenSaver を呼ぶのは推論なので、portal の道の頼みが来たときに 1 度、上の grep の `face="org.freedesktop.ScreenSaver"` の行の `sender` を `busctl --user list` の一覧で引き、xdg-desktop-portal-gtk のプロセスかを見る。
- **送るもの**(数と pid だけ): 画面がまた動画の間に消えたとき、上の grep の出力と census の行(`grep 'census at=' ~/.local/state/kokewm/logs/latest.log | tail -4`)、Firefox の about:logging の `SendInhibit` と `DBusInhibitFailed` の行。

## 閉じる窓が枠を保つ(M8 の普段使い、2026-11-25)

窓を閉じると、前の版では閉じる動きの最初のフレームでデコレーション(枠、題、ガラス、影)が消え、中身だけが縮んで消えていった(judgment-log 139 章)。閉じる動きは窓の最後の中身のスナップショット(ゴースト)から描くが、そのスナップショットはクライアントの surface だけで、kokeWM が描くデコレーションを持っていなかった。

- **変わったこと**: kokeWM が飾る窓は、閉じる間ずっとデコレーションを持つ。窓の出力が閉じる直前に描いた最後のフレームのデコレーション(枠、題の文字、ガラスの色(tint)、影。hover の色などもそのときのまま)を中身と同じ 1 枚の像に入れ、閉じる効果がその像を動かし、縮め、薄くするので、枠と中身は一緒に動き、一緒に消える。組み込みの zap、フェード、ズームも、ユーザーのポリシーの閉じる効果(`Input = Snapshot` の宣言の効果。傾けて縮める Windows 7 風のもの)も同じ。最大化の窓は最大化のデコレーションのまま(ユーザーのポリシーでは影なし)。像は影の届きまで広いので、影も切れずに一緒に縮む(フォーカスが外れた直後や最大化した直後など、影がまだ大きさを変えている間に閉じても、そのフレームが描いた影の大きさまで広い。judgment-log 139 章の J-10402)。
- **ガラス**: デコレーションのガラスは、ゴーストが描かれる所で、ゴーストと同じ薄さでぼかす(上の「効果の間のガラス」と同じ道。半径は窓が縮んでも変わらない)。ゴーストのガラスは動くガラスとして、一番手前の窓のガラスと、効果で動くほかの窓のガラスの後に面積(下の「ガラスのぼかしの面積の上限」)を取る: 残る窓の手前のぼかしが先で、上限を越えたときはゴーストのガラスがそのフレームは色だけになる。閉じる間は毎フレーム新しくぼかす。
- **今のままの窓**(中身だけのゴースト。前の版と同じ): kokeWM が飾らない窓(クライアントが自分で飾る CSD の窓。その飾りは中身の一部なので、今までどおりゴーストに入る)、全画面の窓(飾りがない)、色を管理する surface の窓(HDR の動画を窓で流すアプリなど、surface が色の記述を持つもの: 1 枚の像を、中身は出力ごとに色を合わせ、デコレーションは合わせない、とはできないため。judgment-log 付録 A。ただしこれは窓を壊して閉じるときで、窓を隠す(unmap する)だけで閉じるアプリの窓は、前の版からの色の扱いの順のため枠を着せ、中身は前の版と同じく閉じる間だけ色を合わせずに描く: judgment-log 139 章の J-10395、J-10405)、その出力のフレームがまだデコレーションを描いていない窓(開いてすぐ閉じた窓など)、最後のフレームの後に届いた中身で大きさか置き場(geometry)の変わった窓(最大化の直後に閉じた窓など。dmabuf の窓でも shm の窓でも。2026-11-27 からは、中身を送らずに geometry だけを変えた窓も。最後のフレームの枠が合わない: 下の「開く途中で閉じた窓の閉じるアニメーション」、judgment-log 141 章、145 章)。popup(メニュー)は今までどおり閉じるときに消える。
- **複数の出力**: 像は窓の出力の倍率で作る(前と同じ)。別の倍率の出力にまたがるゴーストは、その出力では引き伸ばして描く。
- **混ぜ(blend)**: 自分のポリシーが `Screen` か `Multiply` で混ぜる影や光(文字の影も箱の影も)は、ゴーストの像の中で、像がその下に持つもの(枠、中身、透明)と混ぜ、像は普通に画面に重ねる(曲げの層と同じ isolated group: judgment-log の J-3547、145 章)。だから像の中で下が透明な所(枠の外へ出る光や影がデスクトップに掛かる所など)では、閉じる最初のフレームでその部分が普通の混ぜのように見え、前のフレームと少し変わりうる(`Screen` の光は少し暗く、`Multiply` の影は少し薄く)。`Add` と普通の混ぜは変わらない。既定のパッケージは `Screen` も `Multiply` も使わない。切り替えと expo のカードの枠(下の節)と wobbly などの曲げの層も同じ。生の混ぜを残す形は後の候補(judgment-log 付録 A)。
- **重さと記憶**: 閉じる窓 1 つにつき、デコレーションの箱(影の届きまで)の像 1 枚を閉じる間持ち、ゴーストの終わりで返す(4K で最大化した窓ならおよそ 66 MB)。その元になる中身の写し(同じ大きさ)は、像を組み立てる最初の submit が GPU で終わるまで `gpu.image.snapshot` にあり(およそ倍)、その後は使い回しのため `gpu.image.pool_*`(返しの途中と空き)に 2 秒まで残る(ほかの像に使われるか、予算で放されることもある)。いくつもの窓が一度に閉じるときは、まず全部の窓の写しを取り、それから像を組み立てる(予算が足りなければ、後の窓は枠なしの中身だけのゴーストになり、ゴーストがなくなることはない: J-10404)。閉じる最初のフレームに、像を組み立てる層の描画が 1 つ増える(その GPU の時間は効果の見張りのどの効果にも数えない: J-10406)。ぼかしの上限と見張りは変えていない。
- **見方**: `kokectl debug census | grep gpu.image.layer`(行がなければ 0): 閉じる間、閉じる窓ごとに 1 つ増え、終われば戻る(前の版のゴーストは `gpu.image.snapshot` だった。中身だけのゴーストは今も `gpu.image.snapshot`)。ゴーストのガラスがぼかしたかは `kokectl effects status` の出力ごとのぼかしの行の `N glasses blur under an effect now, M in the session`: 窓を閉じた後に M が増えていれば、閉じる窓のガラスがぼかした(開く、最小化などの効果の間のガラスも同じ数に入る)。デコレーションを着られなかったときの行(`a closing window's ghost goes without its decoration`、`a closing window's ghost image cannot be drawn with its decoration`。どちらも `window` に窓の番号)は DEBUG で、ふだんのログ(info)には出ない。閉じる最初のフレームの GPU の時間は `kokectl debug frames` の `snapshot`(写し)と `layer`(像の組み立て)の行(窓を閉じた後に見ると、閉じたフレームの分が max に出る。4K の最大化の窓での値はまだ測っていない: J-10416)。
- **気にしてほしいこと**: 閉じる最初のフレームで枠が一瞬消える、ずれる、ちらつく、影が四角く切れる、閉じる間にガラスがぼかしと色だけで入れ替わる、閉じるときにかくつく(とくに DP-2 の最大化の窓)、閉じた後に枠やぼかしの名残が残る、と感じたら、どの窓(CSD か、最大化か)、どの出力かを添えて知らせてほしい。

## 画面共有のポリシーのカーソル(M8 の普段使い、2026-11-26)

Vesktop の画面共有に、ポリシーのカーソル(自分のポリシーが宣言した osu! のカーソルなど)が映らず、テーマの矢印が映っていた(judgment-log 140 章)。Vesktop(Electron の WebRTC)はカーソルを別に渡す形(metadata: 映像にはカーソルを描かず、カーソルの絵と位置を映像の横に付け、アプリが自分で描く)で頼む(ログの `a screen cast started ... cursor=Metadata`)。kokeWM はその絵を、テーマの普通のカーソル(かアプリのカーソルの surface)からしか作っていなかった。ポリシーのカーソルは画面のカーソルのタイルにだけ描く。

- **変わったこと**: `config.toml` の `[capture]` に `policy_cursor` を足した。決めるのは、カーソルを別に渡す形の共有が、ポリシーのカーソルが見える間に受けるもの。値は 3 つ:
  - `"theme"`(既定。書かないときも): 前の版のまま。共有にはテーマのカーソルが渡る(ポリシーのカーソルは画面にだけ)。
  - `"embed"`: 出力(モニタ)の共有では、ポリシーのカーソルがその出力に見える間、kokeWM がそのカーソルを映像に描き(画面のタイルそのもの。回り、押しのアニメーション、押す間の光も画面と同じ。HDR の出力では、共有は SDR に写すので、1 を超える明るさは切れるか、HDR の窓が見える間は tone map で縮む)、アプリには何も描かない 1×1 の透明なカーソルを渡す(アプリは矢印を重ねない)。ポリシーのカーソルが譲る間(置き換える形のカーソルは、ポインタが窓の縁(大きさ変えの矢印が出る所)にある間と、Mod+ドラッグと大きさ変えの間に kokeWM の形に譲る。ロックの間、ゲームなどがカーソルを隠す間も)は前のとおりアプリが描き、戻った最初のフレームから普通のカーソルの絵を渡し直す。**窓の共有と、ext-image-copy のカーソルのセッションはテーマのカーソルのまま**(窓の共有にはカーソルのタイルがない)。
  - `"image"`: カーソルを別に渡す形のどの共有(出力のも窓のも)と ext-image-copy のカーソルのセッションも、カーソルの絵としてポリシーのカーソルの絵を受け、アプリがそれを描く(飾る形(DECORATE)のカーソルは普通のカーソルを前にした絵)。**窓の共有とカーソルのセッションを変えるのは `image` だけ**。
  - どの値でも、カーソルを絵に埋める形(embedded)の共有は前のとおりポリシーのカーソルを映像に描き、カーソルを隠す形(hidden)は描かない。
- **設定の仕方**: `~/.config/kokewm/config.toml` に足す(`[capture]` の節がもうあれば、その下に 1 行):

  ```toml
  [capture]
  policy_cursor = "embed"
  ```

  保存したら必ず `~/.local/opt/kokewm/current/bin/kokewm --check-config` を回し、`kokewm: …/config.toml: ok` と言うのを見る。綴りの誤り(`"embeded"` など)は、保存の読み直しでは今の設定のまま WARN `the configuration is not reloaded; the current one stays` を出すだけだが、**次のログインではファイル全部を使わず、組み込みの既定で起動する**(キー、キーボード、起動するプログラムなど全部が既定になる)。この鍵を知るのはこの版から: 前の版の kokeWM は `capture.policy_cursor: unknown key` として同じく断るので、この版を入れる前に書いたときと、前の版に戻すときは、先にこの行を消す(か `#` で外す)。値を変えて保存すると、走っている共有も次のフレームから従う(共有を始め直さなくてよい。ログに INFO `the policy cursor in captures policy_cursor=Embed by="configuration"`。起動でも既定と違えば 1 行)。
- **見る側に見えるもの**(Vesktop で出力を共有したとき):
  - `theme`: テーマの矢印(ポリシーのカーソルが置き換える(REPLACE)形でも)。
  - `embed`: ポリシーのカーソルだけが 1 つ、画面と同じ画素で、押しのアニメーションと回りも。窓を共有すると、テーマの矢印。
  - `image`: アプリがポリシーのカーソルの絵を描く。画面より 1 フレーム以上遅れ、ドラッグの間の回りは間引かれて見える。窓の共有でも同じ絵。
- **確かめ**: Vesktop で出力を共有し、見る側(別の端末で自分の配信を開くなど)を見る:
  1. カーソルが 1 つだけ(ポリシーのもの)見えるか。ポリシーのカーソルとテーマの矢印が重なって見えたら知らせてほしい(アプリが透明な絵を受けなかった)。
  2. Mod+ドラッグか窓の縁の大きさ変えをして放した後(ポリシーのカーソルが譲って戻る)に、古い矢印が残らないか。
  3. 共有を止めた後のログ:

     ```sh
     grep -E 'the policy cursor in captures|a screen cast (started|stopped|ended)' ~/.local/state/kokewm/logs/latest.log | tail -4
     ```

     始めの行の `cursor=Metadata` と `key=Output(…)`(出力の共有。窓は `key=Toplevel(…)`)、止めた行 `a screen cast stopped … cursor_embedded=N cursor_switches=M`(ストリームの側が切れたときは `a screen cast ended`)。`N` はポリシーのカーソルを映像に描いたフレームの数、`M` は描くと描かないの切り替えの数(ポインタが窓の縁を通るたび、共有したモニタから出て戻るたびに 2 つ増えるので、ふつうに使えば大きくなる。故障ではない)。`embed` で出力を共有したのに `N` が 0 なら、その行を送ってほしい。
  4. 任意(前からの振る舞いの確かめ): `theme` のままの共有で、カーソルを隠すゲームの間に、見る側に古い矢印が残るか。残るなら、隠れたカーソルの伝え方(今は 0×0 の絵)を後で `embed` と同じ 1×1 の透明な絵にできる。
  5. `image` を試すなら: 窓の共有にもポリシーのカーソルが出るか、押す間の光が消えたり黒く崩れたりしないか、色(赤と青)が入れ替わらないか。
- **知っておくこと**:
  - `embed` では、カーソルを自分で隠すためにこの形を頼むアプリ(OBS の画面の源でカーソルを切ったもの)にも、ポリシーのカーソルが見える間は映像にカーソルが出る(kokeWM にはアプリの意図が見えない)。
  - 重さ: `embed` の間、ポインタの動きとカーソルのアニメーションは、共有の fps の上限までフレームを出す(前の版でも、ポリシーのカーソルの動きは画面を描き直していた)。描くと描かないの切り替え(譲るときと戻るとき)ごとに、共有のバッファ 4 枚を 1 回ずつ丸ごと描く(4K で 1 枚およそ 33 MB の読み戻し)。切り替えはふつうに起きる: ポインタが窓の縁(kokeWM の大きさ変えの矢印が置き換えのカーソルに代わる所)を通るたび、共有したモニタから出て戻るたびに 2 回。最悪はポインタを窓の縁で揺らし続けるときで、どのフレームも丸ごと(全画面の動画を共有するのと同じ手間)。窓の上をポインタで払う間に共有がかくつく、kokeWM の CPU が上がると感じたら知らせてほしい(安くする直しがある: judgment-log 付録 A)。
  - `image` の共有の絵は 1 辺 384 画素まで(超える絵は収まる大きさに縮める)、明るさ(`Brightness`)を掛けない SDR。色の順を誤って読むアプリでは赤と青が入れ替わり、足し合わせの光(色はあるが α が 0 の画素)はアプリの合成で消えるか崩れうる。`embed` にはどちらもない(画面と同じ画素)。
  - (2026-11-27 の版から。judgment-log 144.2)**窓の共有のカーソルの位置**: kokeWM がデコレーション(題の帯と縁)を描く窓の共有では、前の版まで、カーソルを別に渡す形のカーソルの位置を題の帯の高さだけ下に(Windows 10 のテーマでは 31 論理画素、スケール 1.5 の画面で約 46 画素。横も縁の 1 だけ右に)伝え、ポインタが題の帯の上にあっても窓の上と言っていた(位置を窓の幾何の角でなく枠の角から測っていた)。今は流す絵の角(窓の中身の左上)から測り、見る側の矢印はポインタの先と同じ所に出る。ポインタが題の帯や縁の上にある間は、流す絵(窓の中身だけ)の外なので見る側にカーソルは出ない。ext-image-copy のカーソルのセッションも同じ。`RecordWindow` が portal に言う窓の大きさも、枠でなく流す絵の大きさ(論理の画素)になった(ストリームの実の大きさはそのまま)。アプリが自分で描く CSD の窓は測る角が前と同じ(端の画素をバッファの中に収めるのはどの窓にも: 右と下の端の手前で、前はバッファの 1 つ外を言うことがあった)。同じ日の次の版からは、窓の共有が題の帯と縁も流す(下の「窓の共有にデコレーションが入る」)ので、流す絵の角は枠の角になり、題の帯と縁の上でも見る側にカーソルが出る(`[capture] window_decoration = "none"` なら上の幾何の角のまま)。

## 開く途中で閉じた窓の閉じるアニメーション(M8 の普段使い、2026-11-26)

前の版では、窓を開くアニメーションの途中で閉じると閉じるアニメーションがなく、窓がパッと消えることがよくあった(judgment-log 141 章)。閉じるアニメーションは窓の最後の中身の写し(ゴースト)から描くが、写しはフレームが最後に描いた中身からしか取らず、最後のフレームの後にアプリが新しい中身を送っていると(開いたばかりのアプリはよく描き直す)写しがなく、kokeWM は閉じるアニメーションを黙って飛ばしていた。開いた直後に限らず、描き続けているアプリ(動画、流れる端末、読み込み中のブラウザ)を閉じたときも同じだった。

- **変わったこと**: 最後のフレームの後に届いた中身でも、kokeWM がまだ持っているものから写しを取る(上げも読み込みも閉じる瞬間にはしない)。dmabuf のアプリ(GL や Vulkan のアプリ、ブラウザ、Electron、alacritty など)は最新の中身、shm のアプリ(raster で描く Qt Widgets の Dolphin、xwayland-satellite の shm の窓など)は最後のフレームが描いた中身(1 フレーム前。ふつうは 1 つ前の commit で、フレームの間に何度も送るアプリではもっと前)。それで開く途中で閉じた窓も、開くアニメーションのその時の見た目(大きさと濃さ)から閉じるアニメーションを続ける(Windows 10 のテーマでは 0.93 まで縮みながら薄れる。開いて 100 ms で閉じると、計算では 0.984 の大きさと 0.556 の濃さから始まる。試験はこの数を見ず、開くの最後の見た目から続くことを見る)。止まった窓を閉じるときは前と同じ。
- **今もゴーストなしで閉じる窓**: まだどのフレームにも描かれていない窓(マップしてすぐ閉じた窓。見えなかったので閉じるアニメーションも出さない。dmabuf でも shm でも、単色の subsurface(GTK4 の動画の黒い背景など)を持つ窓でも同じ)。隠して(unmap して)また見せた窓を、また見せた中身をどのフレームも描く前に閉じたとき(前に見せていた中身は今の見せのものではないので、同じく見えなかった窓として扱う。2026-11-27 からは、窓そのもの(根の surface)だけを隠し、中の subsurface が前の中身を持ったままの窓も同じ: judgment-log 145 章。ただし根が単色の中身(黒い背景だけの根に動画の subsurface を重ねるプレイヤーなど)の窓は除く: 単色だけの窓は単色のゴースト、本物の中身の subsurface を持つ窓は前の中身のゴーストが出うる)。shm のアプリが最後のフレームの後に大きさか形式の違う中身を送ってすぐ閉じた窓(残っているのは古い大きさの中身で、新しい中身の置き方では描けない)。kokeWM が写しの元をなくした窓(デバイスの作り直しなど。まれ)。写しのときに dmabuf を読み込めなかった窓(開けるファイルの上限やメモリの切れ: 黒い四角を閉じる間ずっと見せる代わりに、その surface を落とす。ほかの surface が残れば、それだけのゴースト)。前からのもの: 画面のロック中、全部の出力が暗い間、重い効果の門(Zap)が止めたとき、上(top)の層のパネル(wofi など。もとから動かない)。
- **枠**: kokeWM が飾る窓は、開く途中に閉じても枠を着たまま閉じる。ただし最後のフレームの後の中身(dmabuf でも shm でも)か、中身を送らない geometry だけの変え(2026-11-27 から)が窓の大きさか置き場(geometry)を変えていた(最大化の直後に閉じたなど)ときは、最後のフレームの枠が合わないので、ゴーストは中身だけになる(上の「閉じる窓が枠を保つ」の「今のままの窓」)。
- **少し違って見えうるもの**: shm の窓のゴーストは最後に描いた中身を最新の中身の置き方で描くので、同じ大きさのまま回し(transform)、倍率、切り出し(viewport)、色の記述を変えた中身の直後に閉じると、閉じる間の約 200 ms だけ古い中身が回るか伸びるか違う明るさで見えうる(まれ)。shm と dmabuf の surface が混ざった窓(動画の subsurface を持つ Qt の窓など)は、dmabuf の surface が最新の中身、shm の surface が最後のフレームの中身で、少しずれうる。窓そのもの(根の surface)の中身が取れず subsurface だけが取れた窓は、その subsurface だけのゴーストになる(動画の部分だけが縮んで消えるなど。前からあり、この版でまれになった)。
- **重さ**: ゴーストごとの写しは前と同じ 1 枚。dmabuf の中身は写しのときに GPU に読み込む(上げはなく安い)。アプリが buffer をもう壊していれば写しのためだけに読み込み、写しが GPU で終われば放す(`vk_smithay.dmabuf_cache` には戻らない)。
- **見方**: ゴーストなしで閉じたときの行は `a closing window has no ghost`(`window` に窓の番号、`why` に理由)。`why="its last contents could not be had"` は INFO で、ふだんのログに出る(`grep "has no ghost" ~/.local/state/kokewm/logs/latest.log`。開いてすぐの窓を閉じてパッと消えたのにこの行もなければ、この章の直しの外の理由: 上の「今もゴーストなしで閉じる窓」の前からのもの)。`why="nothing of it was drawn yet"` は DEBUG(見えなかった窓)。オーバーレイのパネル(`a closing overlay panel has no ghost`)とクロスフェード(`a crossfade goes without its old contents`。クロスフェードは起きずにすぐ替わる)の同じ場合は DEBUG。
- **気にしてほしいこと**: 開いてすぐの窓(Dolphin、ブラウザ、alacritty)を閉じて、まだパッと消えるもの、閉じるアニメーションが一瞬違う絵(1 つ前の中身や回った絵)を見せるもの、ログに INFO の行がくり返し出るもの。

## 切り替えを選んだ後のキー(M8 の普段使い、2026-11-26)

前の版では、自分のポリシーの Flip-3D のように窓を並べて動きの後に閉じる切り替え(`Source = OverviewSource.OutputWindows`、`Closing = OverviewClosing.AfterMotion`)で、Alt を離してからカードが戻り終わるまで(約 0.3–0.4 秒)に打ったキーは飲まれ、その間のもう一度の Alt+Tab も効かなかった。すぐ閉じる切り替え(既定の Alt+Tab と Alt+Escape)では、離した直後に打ったキーが前の窓に入り、打っている間は窓を取らない決まり(xdg-activation の 1 秒)で切り替えそのものが取り消されることがあった(judgment-log 142 章)。

- **変わったこと**:
  - 窓を並べて動きの後に閉じる切り替えは、Alt を離して選ぶと、ポリシーがその窓の起動に答えた時(ふつうは数 ms、遅くても答えの期限の 100 ms)にキーボードを選んだ窓へ渡す。カードの戻りはそのまま描き続ける。
  - 選んでから答えまでに打ったキー(もう一度の Alt+Tab、Escape、Super+E も)は、答えを待ってから打った順で届く。切り替え(既定のすぐ閉じるもの、組み込みのもの、窓を並べるもの)では、届く先は答えの後の窓(選んだ窓。断られたら元の窓)。expo で窓を選んだときも答えを待つが、その後のキーは閉じる途中の expo へ行き、expo は閉じ終わるまでそれを捨てる(前と同じ)。どれでも、打ち始めで切り替えが取り消されることはもうない。(2026-11-27: expo のキーの行き先を正した。前の文は expo で窓を選んだときもキーが選んだ窓へ届くと書いていた。judgment-log 142.10)
  - Escape や、もう一度の開くキーで選ばずに閉じたときは、キーボードはすぐ元の窓へ戻る。
  - 戻る途中にもう一度 Alt+Tab を押すと、同じカードの束がその場から開き直す(選びは今フォーカスのある窓の次)。別のモード(Super+E など)を押すと、戻りはすぐ終わってそのモードが開く。そのモードが今開けないとき(CPU の見張りが止めた、その画面に窓がない)は、キーは飲まれて戻りが続く。
  - ポインタは戻り終わるまでモードのもの: 戻る途中のクリックと動きはどの窓にも届かない(カードの下の窓をクリックしてしまわない。カーソルの形も変わらない)。
  - expo と cube(ワークスペースを選ぶモード)は今までどおり閉じ終わるまでキーを持つ。
  - カードは選んだ時(Escape なら閉じた時)の並びのまま戻る: 選んだ窓が前に出ても、戻る途中にほかの窓が上がっても新しい窓が開いても、カードは並び替わらない(前は、素早く叩くと選んだカードが先頭の場所へ跳んでから戻った)。戻る途中に閉じた窓のカードは抜け、新しい窓のカードは出ない。戻る途中のもう一度の Alt+Tab と次の Alt+Tab は、そのときの窓の重なりの順で並べ直す。
- **少し違って見えうるもの**:
  - 答えを待つ間(多くて 100 ms)はポインタの動きも待つので、カーソルが一瞬止まりうる。
  - 日本語入力(fcitx5)で、答えを待つ間に速く打ったキーは、選んだ窓の入力欄が入力メソッドに知らせる前に届き、変換されずに入りうる(すぐ閉じる切り替えの直後にも前からある)。
  - 素早く Alt+Tab して離すとカードの戻りが答えより先に終わることがあり、そのときはキーボードが一瞬元の窓に入ってから選んだ窓へ移る(打ったキーは選んだ窓に届く)。
  - Alt を押したままクリックで選んだときは、選んだ窓に Alt が押されたまま入り、Alt の離しがその窓に届く(Alt の一押しでメニューバーを開くアプリがある)。
  - 戻る途中の Alt+Tab は、ポインタのある画面で開く。別の画面へポインタを動かしていたら、そこで新しく開く。
- **気にしてほしいこと**: Alt+Tab を離してすぐ打った文字がそのまま選んだ窓に入るか、すぐの 2 回目の Alt+Tab が束を戻すか、戻る途中のクリックが何もしないか、Escape で閉じた直後のキーが元の窓に入るか、素早い Alt+Tab と Escape でカードが並び替わらずに戻るか。

## 切り替えと expo のカードの枠(M8 の普段使い、2026-11-26)

前の版では、窓の縮図を見せるモード(自分のポリシーの Flip-3D のカード、既定の 2D の Alt+Tab の札、expo のタイル)の窓は中身(クライアントの surface)だけで、kokeWM が描くデコレーション(枠、題、ボタン、ガラスの色、影)がなかった。既定の 2D の切り替えでは、札の中で中身が帯の分だけずれて見えた(judgment-log 142 章)。

- **変わったこと**: kokeWM が飾る窓の縮図は、窓のデコレーション(枠、題の文字、ボタン、tint)を中身と同じ 1 枚の像に着る。今のワークスペースの窓は、その画面のフレームが描いたデコレーションのまま(フォーカスの色、hover の色もそのとき)。ほかのワークスペースの窓と最小化した窓も、カードの休む所で同じテーマのデコレーションを作って着る(だから Flip-3D の束のどのカードも枠を着る)。ポリシーは変えなくてよい。
  - **影**: Flip-3D と 2D の切り替えのカード(窓のノード)は、窓の枠の外の影を切る(カードの外に影は出ない)。expo のタイル(ワークスペースのノード)は影も見せる。Flip-3D の後ろを暗くする覆い(ワークスペースのノード)も、今のワークスペースの窓を枠と影ごと暗くする。
  - **ガラス**: ガラスのテーマ(Aero のテーマなど)では、カードのガラスはぼかさず色(tint)だけ。半透明のまま、後ろのカードや影が透ける。
  - **鋭さ**: カードは窓の半分の大きさの写し(ミップつき)から描くので、題の文字も中身と同じく少し柔らかい(大きいカードを窓そのものから鋭く描くのは後の段)。(2026-11-26: 窓のノードの大きいカードは窓そのものの層から描く。次の節)
  - 組み込みの代わりのモード(ポリシーなしのとき)の縮図も枠を着る(影は切らない)。cube の面と Alt+Escape の速い切り替え(窓をその場で暗くする)は変わらない。
- **今のままのカード**(中身だけ): クライアントが自分で飾る CSD の窓、全画面の窓、色を管理する surface の窓(HDR や PQ の動画を流す窓など。閉じるゴーストと同じ理由で、中身は出力ごとに色を合わせ、デコレーションは合わせない 1 枚の像にできない: judgment-log 付録 A)、デコレーションが像に何も描かない窓。
- **少し違って見えうるもの**:
  - 角の丸い枠のテーマでは、カードの切りがデコレーション自身の影を四角く切るので、カードの角が暗く四角く見えうる(今の角 0 のテーマでは出ない)。
  - 透ける client(透明な端末など)のほかのワークスペースの窓のカードは、client の後ろにガラスの色が見えうる(今のワークスペースの窓のカードは見えない)。
  - ほかのワークスペースの窓の題は、初めて見せるとき 1 フレームか数フレーム遅れて出うる(文字は後から描かれ、届いたらカードを描き直す)。
  - デコレーションが変わると(題が変わる、選びでフォーカスの色が移る 100–120 ms)、そのカードの写しを描き直す(1 フレームに 6 枚まで。待つカードは前の写しを見せる)。
  - 開いている間に窓の飾りの種が変わると(HDR や PQ の動画を流し始める、全画面にする)、小さいカードは新しい写しの番まで前の種の写し(枠つきか中身だけ)を見せる(2026-11-27。前は番まで欠けた)。大きいカード(次の節)は番まで絵がない(judgment-log 142.10)。
- **重さと記憶**: カード 1 枚につき、窓の飾った層(デコレーションの影の届きまで。前の中身だけの層より影の分だけ大きい)と半分の大きさの写しを開いている間持ち、閉じると写しは返し、層は 1–2 秒で返す(前と同じ決まり)。DP-2(3840x2160、1.5)の大きさで測った GPU の時間(validation なし。judgment-log 142.5): 自分のポリシーの形(1600x900 の窓のカード 10 枚と、6 枚の窓の覆い)で写しを描くフレームの層 0.78 ms(中身だけなら 0.44 ms)とミップ 0.17 ms(0.14 ms)、選びのフォーカスの移りの間は 0.38 ms、expo の 40 枚(600x400)で層 0.31 ms(0.20 ms)。効果の予算の見張り(層 2 ms、ミップ 1 ms の倍が 2 秒に半分)は一度も外れなかった。CPU は、ほかのワークスペースの窓のカードのデコレーションを開いている間フレームごとに作るので増える(debug build で expo の 40 枚の止まったフレームが 7.4 ms と中身だけの 3.1 ms。ふだんの release ではずっと小さいが、測っていない)。
- **見方**: カードがデコレーションなしになったときの行(`a decorated window's card shows it without its decoration`。`window` と `why`)は窓と開きごとに 1 回の DEBUG で、ふだんのログ(info)には出ない。開いている間の `kokectl debug census | grep gpu.image.layer` は、カードの窓ごとに層と写しを数える(閉じれば戻る)。
- **気にしてほしいこと**: カードの枠がずれる、ちらつく、題が遅れて出る、ほかのワークスペースの窓や最小化した窓の枠の色がおかしい、カードの角や影が変に見える、expo のタイルの影が気になる、Alt+Tab や expo を開くときにかくつく(とくに DP-2)、カードが欠ける(窓が多いとき)。

## 大きいカードは窓そのものの層から(M8 の普段使い、2026-11-26)

前の版では、カードはいつも窓の半分の大きさの写しから描いたので、窓とほぼ同じ大きさのカード(自分の Flip-3D の開き始めと着地、OPEN 0 の近く)は 2 倍に引き伸ばされて柔らかく、元の場所の窓とカードの絵が違って見えた。DP-2(倍率 1.5)では、論理の奇数の座標にある窓のカードは半画素ずれて置かれた(judgment-log 142.6)。

- **変わったこと**: 窓のノードのカード(Flip-3D と既定の 2D の切り替えのカード)が、画面の上で窓の 0.6 倍以上の大きさのときは、写しでなく窓そのものの層(写しの元。kokeWM が飾る窓は枠ごとの飾った層、ほかは中身だけの層)を描く。0.5 倍より小さくなると写しに戻る(その間は今の絵のまま: 境で行き来してちらつかない)。大きさはカードの一番縮んだ所で測るので、奥へ回したカードは遠い側の大きさで決まる。
  - カードは窓が元の場所に描かれる画素の格子に置く(写しも)。だから窓の場所に重なるカード(OPEN 0)は窓と画素まで同じで、DP-2 でも半画素ずれない。カードの切りも整数の画素に合わせた。
  - 絵を替えるのは行き先の絵ができてから(その間は前の絵を見せる)。
  - 小さいカード、expo のタイル、Flip-3D の後ろの覆いは今までどおりミップつきの写し。自分の Flip-3D の 25 度に回した束は、前のカードも遠い側が 0.5 倍より小さいので写しのまま(鋭いのは開き始めと着地の近く)。
- **重さと記憶**: 新しい像は作らない(大きいカードの間はその窓の層を毎フレーム使い、閉じれば 1–2 秒で返す)。自分のポリシーの覆いは同じ窓の写しも求めるので、写しの数は減らない。層の描き直しも、写しと同じ 1 フレームに 6 枚の番に入る。この形の GPU の時間はまだ測っていない(judgment-log 142.6)。
- **pool に入らないとき**: 画像の pool(1 GiB)がどれかの像を断ると、どのモードも見えなくなるまで大きいカードも写しに戻す(info の行 1 回: `the pool refused an overview's image: its large cards show their thumbnails until no mode shows`)。描けなかったカードは前の絵を見せる。断りのあったフレームでは、それより後の写しと層の描き直しは後のフレームを待つ(断りと同じく、それでフレームを回し続けはしない)。層を見せていたカードは、写しができるまでその層をそのまま見せ、層は誰も求めないので 1–2 秒で pool に返る(2026-11-27 の直し: 前は写しを試すたびに層を求め直したので層が返らず、写しも入らないまま、層を見せていたカードは何も見せなかった。judgment-log 142.10)。層が返った後で写しの番がまだのカードと、前の絵のない(冷えた)カードは、番が来るまで(カード 6 枚ごとに 1 フレーム)欠けうる。
- **気にしてほしいこと**: 開き始めや着地でカードの絵がぱっと変わる、カードの縁の 1 画素が欠ける・はみ出る、大きいカードがちらつく、窓が多いときにカードが写しのまま、または欠ける。

## 元の場所の窓は窓ごとのアルファで、その画面だけ(M8 の普段使い、2026-11-26)

前の版では、概観のモードが元の場所の窓に付けるアルファ(`OverviewView.WindowsInPlace`)は「一番大きいアルファの窓を全部、ほかの窓はどれも残りの一番大きいアルファ」に丸まり、ほかの画面の窓も、モードの項目でない窓も同じく薄くなった(judgment-log J-6754)。これは自分の Flip-3D の窓を元の場所で隠す(後の段の S8 とポリシーの書き換え P)の前の準備で、kokeWM の読みを契約の文(「an alpha each」)に戻した(judgment-log 142.7)。

- **変わったこと**:
  - 元の場所の窓は窓ごとのアルファ: モードの項目の窓はその項目のノードの一番大きいアルファ、項目でない窓とほかの画面の窓はそのまま。アルファが 1 の窓が 1 つだけで、ほかに薄くする窓があれば、それを窓たちの前に描く(カードを描くモードは前に出さず、重なりの順を保つ。カードが 1 枚も描かれないフレームでも同じ: 2026-11-27、judgment-log 142.10)。
  - **Alt+Escape の速い切り替えは、開いた画面の窓だけを薄くする**(ユーザーの答え Q2)。DP-2 で開いても DP-1 と DP-4 の窓は薄くならない。組み込みの速い切り替え(ポリシーなしのとき)も同じ。
  - 薄くした窓の popup(メニューなど)も同じアルファで薄くなる(前は全部のまま)。アルファ 0 の窓の popup は描かない。
  - ワークスペースのノード(GROUP)の写しは、各窓をその窓の元の場所のアルファで描き、0 の窓は描かない(求めもしない)。
  - カード(WINDOW のノード)を描くモードは、そのカードが絵を持つまで窓を元の場所で隠さない(絵がなくなったフレームでも、そのフレームから窓をそのまま描く)。カードを待つ窓の写しはフレームの番の一番先(最初の絵を持つまで。その後はほかのカードと同じ番: 2026-11-27、judgment-log 142.10)。
  - アルファ 0 で元の場所に描かれている窓が閉じると、ゴーストを作らない(debug の行 1 回。カードはすぐ消える)。
- **今の自分のポリシーでは**: Flip-3D は元の場所のノードを持たないので見た目は変わらない。変わるのは Alt+Escape(上)だけ。
- **知っていること**: 2 つの画面にまたがる窓は、片方の画面のモードが薄くすると両方の画面で薄くなる(アルファは窓ごと)。モードの画面のアルファの変わりは、その画面だけを描き直させる。戻りの間に開いた popup は、窓がアルファ 0 の間は見えない(後の P で、着地までの約 0.25 秒)。
- **気にしてほしいこと**: Alt+Escape でほかの画面の窓が薄くなる、選んだ窓が前に来ない、薄い窓のメニューが濃いまま。

## 窓が持ち上がる Alt+Tab(P を入れた後に見えるもの)(M8 の普段使い、2026-11-26)

kokeWM の側の持ち上げ(Alt+Tab で窓が元の場所でカードになり、カードが窓を見せる間はその場所を空ける)の用意は、この版で揃った(judgment-log 142.8)。見た目が変わるのは、自分の Flip-3D のポリシーに元の場所のノードを足す書き換え P を入れてから。P は後の段が用意し、ユーザーが OK と言ったときだけ入れる(judgment-log J-10639)。P はこの版以上の kokeWM でだけ正しく、kokeWM をこの版より前へ戻すなら P も戻す(前の版では、持ち上げの間にほかの画面の窓まで隠れる: J-10672)。

- **この版だけでは**: 見た目は前の節(Alt+Escape が開いた画面の窓だけを薄くする)のほかは変わらない。今入っている Flip-3D は元の場所のノードを持たない。用意した後ろのカード(窓が 10 以上でも一番上の窓のカードが見える)はまだ入っておらず、P と一緒に入る。
- **持ち上げの GPU の確かめ**: GPU の試験(持ち上げた窓の所は壁紙を見せ、カードは窓を画素まで見せる。pool がカードの絵を断る間は窓が元の場所に残る。退いた大きいカードは層を pool に返す)は書いた。2026-11-26 に GPU の回の見張りが書いた止めは、2026-11-27 にユーザーが外すと決めた(印のファイルはユーザーが移す)。見直しの直しの版(judgment-log 142.10)は、止めが外れていれば、その木で GPU の試験と回帰の組を回してからコミットする(止めが 60 分残れば回さずにコミットし、そう記録する: J-10884)。どちらでも、`m8` の上へ移した後の版で GPU の組が通ったと分かるまで P は入れない(付録 A の (11))。
- **P を入れた後に見えるもの**(DP-2、144 Hz):
  - Alt+Tab で、このデスクトップの窓はどれも約 2 フレーム(約 12 ms。窓が 7 つ以上なら、6 つ増えるごとに 1 フレーム多く)のうちに元の場所でカードに替わって飛び立つ。空いた所には 55% へ暗くなる壁紙とパネルが見え、窓の形の暗い影は残らない。開き始めのカードは窓そのものの層から描くので、窓と同じ鋭さで枠も同じ(前の 2 つの節)。
  - ほかのワークスペースの窓と最小化した窓は、同じ約 2 フレームの間だけ元の場所に出てから飛んで来る(答え Q1 (a))。
  - 一番上の窓のカードは束の一番後ろへ行く(最初の一歩が次の窓を選ぶので)。窓が 10 以上でも後ろのカードとして見え、11 以上だと、その間の隠れた番の窓は元の場所に残る。
  - 離すと、カードは元の場所へ飛んで戻り、最後の約 90 ms で本物の窓に溶ける(元の場所から 0–99 px の所から、新しい重なりの順で)。 (2026-12-10)着地の直しの版のポリシー(ユーザーが入れる。judgment-log 150 章の J-12545)では、窓が不透明なカードの下へ約 26 ms で戻り、それからカードだけが不透明な窓の上で約 140 ms で消える(下の「知っていること」の 2026-12-10 の注)。
  - 戻る途中にもう一度 Alt+Tab を押すと、持ち上げた窓は元の場所に出ないまま、同じ束がその場から開き直す(2026-11-27 の直し: 前は開き直しの最初の 1 フレームに、持ち上げた窓がどれも元の場所に出た。judgment-log 142.10)。
  - 窓の 28 px の影は持ち上げで消え、着地で戻る(カードは枠の外の影を切る: 答え Q3)。
  - Aero のテーマでは、カードのガラスは色だけなので、枠のぼかしは持ち上げで消え、着地で戻る。HDR や PQ の窓のカードは枠なし(答え Q8)。
  - DP-1 と DP-4 は、DP-2 で Alt+Tab や Alt+Escape を開いても暗くならない(答え Q2)。
- **知っていること**(受けた見た目):
  - 持ち上げの約 2 フレームと着地の約 90 ms は溶けなので、その間は窓とカードが重なって見える。溶けの真ん中では、カードと窓が合っていても約 25% 薄く見える(J-10727)。重なる所では、着地の溶けで重なりの順が跳びうる(J-10711)。持ち上げで一番上の窓が、重なるカードの後ろへ落ちて見えうる(J-10670)。 (2026-12-10)着地の直しの版のポリシー(ユーザーが入れる。judgment-log 150 章の J-12545)では、着地の後半は窓が不透明のままカードが消えるので、この透けはない(残りは窓がカードの下へ戻る約 26 ms)。ほかのワークスペースの窓と最小化した窓のカードは、下に本物の窓がないので、着地でそれぞれの元の場所へ戻り、見えている窓の上で半透明のまま薄れて消える(直しの後も約 140 ms。直しはこれに効かない)。重なる窓では、カードが消える間、上の窓に下の窓のカードが最大 25% ほど重なって見える(カードどうしの重なり。直しの前からある)。
  - 持ち上げた窓の popup(メニュー、ツールチップ)は元の場所に描かない。カードは窓の枠で切るので、枠の外へ出る部分は持ち上げの間どこにも見えない(枠の中の部分はカードに出る)。戻りの間に開いた popup も、窓が着地するまで見えない(J-10811)。
  - カードが見えている間に持ち上げた窓を閉じると、閉じるアニメーションなしにカードがすぐ消える(J-10816)。
  - DP-2 と DP-1 にまたがる窓は、持ち上げの間 DP-1 の部分も消える(アルファは窓ごと)。
  - いくつもの surface を重ねる窓(Firefox など)は、持ち上げと着地の途中のアルファで、重なった部分が透けて見えうる(ADR-027 の知られた違い)。
  - pool(1 GiB)が大きいカードの層を断ると、そのカードは半分の大きさの柔らかい写しになる(答え Q6 (a)。層を見せていたカードは写しができるまでその層を見せる: 上の「大きいカードは窓そのものの層から」の節)。カードに絵がないうちは窓は元の場所に残る(窓の形の穴は出さない)ので、冷えた開きでは 1–2 フレーム窓が残って見えうる。
  - 戻る途中に別のモードを開くと(Super+E、またはポインタのある別の画面での Alt+Tab)、戻りはすぐ終わり、飛んでいたカードが消えて、持ち上げた窓はどれもその場にいっぺんに戻る(溶けない。judgment-log 142.10)。
  - 開いている間に窓の飾りの種が変わると(HDR の動画を流し始める、全画面にする)、その大きいカードは番まで絵がなく、その間は窓が元の場所に出る(小さいカードは前の種の写しを見せる。judgment-log 142.10)。
  - 窓が 7 つ以上だと、着地の溶けの最初の 1–2 フレームは、覆いの下の窓の写しがまだ揃わず、いくつかの窓が覆いなしの薄さで見えうる(judgment-log 142.10)。
  - 離した後に打った文字は、持ち上げた窓に届き、飛んで戻るカードにも出る(カードは窓の今の層を描く)。日本語入力の候補の窓は、カードでなく窓の元の場所に出る(judgment-log 142.10)。
- **画面ごとに見てほしいこと**:
  - **DP-2**: 窓が 2–5 つのときと 10 以上のときに Alt+Tab を開いて離す。持ち上げで窓の形の穴(黒や明るい四角)が一瞬見えないか、空いた所に暗い窓の形が残らないか、カードが窓とずれたり柔らかくなったりしないか、着地で窓が一瞬消えたり二重になったりしないか。メニューを開いた窓、動画を流す Firefox、HDR の動画の窓、最小化した窓、ほかのワークスペースの窓。Alt+Tab の間に窓を閉じる。Tab と Shift+Tab で回してから離す。離してすぐもう一度 Alt+Tab(持ち上げた窓が一瞬元の場所に出ないか)。戻る途中に Super+E(窓がいっぺんに戻るのは受けた見た目)。
  - **DP-1 と DP-4**: DP-2 で Alt+Tab を開いている間、こちらの窓がそのまま(暗くも薄くもならない)か。DP-2 にまたがる窓。DP-1 や DP-4 で Alt+Tab を開くと、その画面の窓だけが持ち上がり、DP-2 の窓はそのままか。どの画面でも Alt+Escape はその画面の窓だけを薄くするか。
  - **ログ**: info の `the pool refused an overview's image` が出たら、そのときの窓の数と大きさ。
- **気にしてほしいこと**: 持ち上げや着地のちらつき、窓が二重に見える、空いた所が暗すぎる・明るすぎる、カードが来ずに窓が残ったまま、ほかの画面が暗くなる・窓が消える。

## ほかの機械で使う(M8 の普段使い、2026-11-26)

kokeWM の対象は作者の Arc(A770)のままで、広げていない(`README.md`)。ただ、ほかの机の 2 台(an AMD RX 7900 XTX machine と a ThinkPad with Intel UHD 620 (Kaby Lake))で起動しない、止まる件があり、起動して止まらないところまで直した(judgment-log 143 章)。ここにはどちらの機械もなく、直しは偽物の試験と Arc の GPU の試験で確かめただけなので、その機械での普段使いが最初の確かめになる。入れ方はこの文書の始めのとおり(`scripts/install-session.sh --commit <コミット>`)。下の「オーバーレイで止まる件」の直しは、ユーザーの Arc にも効く。

- **Vulkan のドライバ**(起動役。143.4): 前の版の起動役は、kokewm に Arc の Intel のドライバ(ANV)を固定していた(`VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json`)。Intel でない GPU ではドライバが合わず、kokewm は Vulkan を始められずに終わった(ログに VkResult -9、`VK_ERROR_INCOMPATIBLE_DRIVER`)。この版の起動役は、kokewm が開く GPU(番号の順で最初の render node。kokewm 自身が `--vulkan-driver` で答える)の kernel のドライバから選ぶ: i915 と xe は `intel_icd.json`(ANV)、amdgpu は `radeon_icd.json`(RADV)。ほかの GPU と、その manifest が `/etc/xdg/vulkan/icd.d`、`/etc/vulkan/icd.d`、`/usr/local/share/vulkan/icd.d`、`/usr/share/vulkan/icd.d` のどこにもないときは何も置かず、Vulkan の loader が入っているすべてのドライバを読む(GPU は kokeWM が render node で選ぶので、それでも同じ GPU を使う)。Arc では kokewm が受ける値は前と同じ。
  - 見方: ログの頭の `kokewm-session: vulkan driver: …` の 1 行(名前だけ)。例: `radeon_icd.json for amdgpu (renderD128)`、`intel_icd.json for i915 (renderD128)`、`left to the loader: no radeon_icd manifest is installed for amdgpu (renderD128)`、`left to the loader: no Vulkan driver is known for nouveau (renderD128)`。セッションを起こさずに見るなら `~/.local/opt/kokewm/current/bin/kokewm-session --print`(その端末の環境で答える)。
  - 自分で選ぶ: 起動役の環境に空でない `VK_DRIVER_FILES` か `VK_ICD_FILENAMES` があれば、起動役はどちらも置かず、それをそのまま kokewm に渡す(ログの行は `vulkan driver: from the environment (VK_DRIVER_FILES)`。値はログに書かない)。空の値は置かれていないと数え、kokewm には渡さない(loader は空の値をドライバのない一覧と読み、VkResult -9 になる)。起動役が見るのはこの 2 つだけで、loader のほかの変数(`VK_ADD_DRIVER_FILES`、`VK_LOADER_DRIVERS_SELECT`、`VK_LOADER_DRIVERS_DISABLE` など)は前と同じくそのまま kokewm に渡り、起動役の選びに重なる(たとえば `VK_LOADER_DRIVERS_DISABLE='*radeon*'` は起動役が選んだ RADV を外し、ドライバがなくなる)。GDM から起動する起動役に渡すには、開発版の項目 `/usr/local/share/wayland-sessions/kokewm-dev.desktop`(2026-12-08 から。前は `/usr/share/wayland-sessions/kokewm.desktop`: 上の「GDM に載せる」)の `Exec` を `env VK_DRIVER_FILES=<manifest の絶対パス> <今の Exec のパス>` にする(sudo。次に `install-session.sh` が出す sudo の行を打つと戻る)か、テキストのログイン(Ctrl+Alt+F3 など)から `VK_DRIVER_FILES=<manifest の絶対パス> ~/.local/opt/kokewm/current/bin/kokewm-session`(パッケージは `/usr/bin/kokewm-session`)で起動する。パッケージの項目 `/usr/share/wayland-sessions/kokewm.desktop` は書き換えない(pacman のファイルで、更新が元に戻す)。効いたかはログの行で見る。
  - 前の版で(この版より前のコミットを入れたまま): 前の起動役は環境の値を上書きするので、入れた版の起動役 `~/.local/opt/kokewm/current/bin/kokewm-session` の `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json` を、その機械の manifest(AMD なら多くは `/usr/share/vulkan/icd.d/radeon_icd.json`。`ls /usr/share/vulkan/icd.d/` で見る)に書き換える。その版のファイルだけの手直しで、この版から後を入れると要らない(新しい起動役が選ぶ)。AMD の機械では、前の版はこの手直しだけでは TTY で使えない(次の項の最初のフリップの件で、黒い画面のまま 12 秒で終わる)。この版を入れる。
- **AMD で最初のフリップが終わらない件**(143.5): an AMD RX 7900 XTX machine では、ドライバを合わせても TTY のセッションが黒い画面のまま 12 秒で終わった(ログに ERROR `a flip did not complete within 12s`、終了コード 4)。kokeWM は全部の面を切った状態から始め、amdgpu はフレームバッファのない面から点ける modeset のフリップの事象を、時刻 0 ですぐ送る。前の版はそれを、その CRTC を前に駆動した chain の遅れた事象として捨てていた。この版は、フリップを待ったまま手放した CRTC でだけ遅れた事象を数えて捨て、ほかはどの時刻の事象も取る。VT の切り替えから戻るとき、DPMS で点けるとき、モニタの抜き差しも同じ道で直る。
  - 見方: AMD ではログに INFO `a vblank without a timestamp; it is timed by now` がセッションに 1 回出る(時刻のない事象は今の時刻で計る。故障ではない)。INFO `a late vblank of the chain that drove the CRTC before`(head ごとに最初の 1 回)は、手放した chain の遅れた事象を捨てた印で、モニタの構成を変えたときに出うる。WARN `flip pending for 1s` か ERROR `a flip did not complete within 12s` が出たら、その行(`late_dropped=` が付く)とログを送る。
  - ネスト(sway や Wayfire の中の窓)では、前の版も AMD で動いた。`SMITHAY_USE_LEGACY=1`(legacy KMS)は回り道にならない(その機械では、面の属性、描画のフェンス(IN_FENCE)、描画の形式が足りず、起動の途中で終わる。終了コード 1)。
  - 確かめていないこと: 最初のフリップの後に AMD で走るふつうのフリップ(NONBLOCK と IN_FENCE_FD)。修飾子の方針は Intel のものだけなので、AMD では LINEAR のバッファだけを使う(速さは Arc ほど出ない)。GPU は 1 つだけ。どれも、おかしなことがあればログを送る。
- **オーバーレイで止まる件**(Intel UHD 620 の機械とユーザーの Arc。143.2、143.3): Firefox などを開くと、数秒でセッションが終わることがあった(ログに WARN `rendering a frame failed; the next frame is redrawn in full` と `presenting a frame failed; retrying` が続き、ERROR `presenting keeps failing`(`failures=9`)、終了コード 4。理由の欄は `the frame does not repair a scene whose contents are unknown`)。1 秒に 20 枚以上描く surface(動画、開いたばかりの Gecko の窓)はオーバーレイの面の候補になり、不透明なバッファがオーバーレイに載ると、Smithay はその代わりに何も描かない stand-in を置いた。オーバーレイを取った後の全面の描き直しはその下を描けず、kokeWM の描画の確かめが落とし、同じ割り当ての試し直しも落ちて 9 回目で終わった。
  - この版は 2 つを入れた: Smithay の patch 17(stand-in が主張する所を透明に消す。消した所はオーバーレイが隠す)と安全網(描けなかったフレームの次は、面を使わずに全部を合成で描く)。不透明な動画がオーバーレイに載ったまま、失敗なしに描き続ける。
  - 見方: `grep -c 'rendering a frame failed' ~/.local/state/kokewm/logs/latest.log` は 0 が期待(この版の WARN の文は `rendering a frame failed; the next frame is composited and redrawn in full`。W8 から、開けるファイルが尽きた間の描きの失敗はこの WARN でなく DEBUG で、続きは WARN `presenting fails: kokeWM is out of open files; retrying` が 1 回言う。その数はこの grep に入らない)。ときどき 1 つ出て止まらないなら、安全網が効いた印(ほかの描かない要素の穴かもしれないので、その行を送ってほしい。judgment-log 143.3 の J-11066)。続けて出るか、ERROR `presenting keeps failing` が出たら、ログを送る。オーバーレイを使っているかは `kokectl debug frames` の `overlays=<取れた数>/<望んだ数>`。
  - 前の版で(この版より前のコミットを入れたまま): `~/.config/kokewm/config.toml` に

    ```toml
    [scanout]
    overlay = false
    ```

    (`[scanout]` の節がもうあれば、その下に `overlay = false` の 1 行だけ。2 つ目の `[scanout]` は TOML の誤りで、設定の全部が使われない)。保存したら `~/.local/opt/kokewm/current/bin/kokewm --check-config` で `ok` を見る。走っているセッションにも次のフレームから効く。代わりに速く描く窓は GPU で合成する(GPU の仕事と電力が少し増える。全画面の窓の直のスキャンアウトはそのまま)。この版を入れたら外してよい。外した後に上の WARN が続いたら知らせてほしい。

## 窓の共有にデコレーションが入る(M8 の普段使い、2026-11-27)

前の版まで、窓の共有(Vesktop などで 1 つの窓を共有する portal の窓のキャスト、grim -T のような ext-image-copy の toplevel のキャプチャ)は窓の中身だけを流し、kokeWM の題の帯と縁は入らなかった(judgment-log 144 章)。この版から、kokeWM がデコレーションを描く窓の共有は **枠**(窓と、その題の帯と縁)を流す。

- **流すもの**: 題の帯と縁は画面と同じ見た目で(同じ題、ボタン、焦点の色)、次のものは入らない: **形の影**(デコレーションの形が落とす影。枠の外も中も。影として描いた光も。文字の影は文字と一緒に残る)、**デコレーションのシェーダの塗り**(その所は何も描かない: 塗りの写しに窓の後ろの画素が残りうるので、共有には決して入れない)、**ガラスのぼかし**(色合いだけ: ぼかしは窓の後ろの別の窓を見せる)。inset がどれも 0 のデコレーション(帯も縁もない)の窓は、前のまま窓の中身だけを流す(judgment-log 144.7)。ユーザーの Windows 10 のテーマ(四角く不透明、上 31、ほか 1)では、共有の絵は今より横に 2、縦に 32 論理画素大きい(スケール 1.5 の画面で 3 と 48 画素ほど)。
- **切り替え**: `~/.config/kokewm/config.toml` の `[capture]` に(節がもうあれば、その下に 1 行):

  ```toml
  [capture]
  window_decoration = "none"
  ```

  `"none"` で前の版のまま(窓の中身だけ)。既定(書かないとき)は `"frame"`。保存したら `~/.local/opt/kokewm/current/bin/kokewm --check-config` で `ok` を見る(綴りの誤りは次のログインで設定の全部を既定にする。前の版は `capture.window_decoration: unknown key` と断るので、前の版に戻す前にこの行を消す。上の「画面共有のポリシーのカーソル」と同じ)。走っている共有は大きさが変わったものとして、次のループ(キャストは少し後)から従う。
- **見る側に見えるもの**(Vesktop で窓を共有したとき): 題の帯と縁が付いた窓。カーソルは題の帯の上でも見える(位置は枠の角から)。最大化やスナップで inset が変わる、デコレーションが変わる、アプリが自分でデコレーションを描くように変わると、共有は新しい大きさで交渉し直す(少しの間、前の大きさの絵が続く)。隠れた窓(別のワークスペース、最小化)も枠を流し続ける。デコレーションのアニメーション(hover の色、共有中の見た目へのばね)は、窓の中身が止まっていても、隠れていても共有に映る(画面の更新の間隔ごとに 1 度と、止まったときの最後の見た目。judgment-log 144.7)。題の文字は共有が自分の分を持つ(画面と同じ絵なら 1 つを分け合う)ので、共有の始めや文字の色が動く間は、共有の題が少し遅れることがある。
- **ほかに変わること**: grim -T(`-T` で窓を選ぶ 1 回の撮り)の絵も枠になる。範囲は kokeWM の `ScreenshotWindow` の `include_frame` と同じ枠だが、中身は違う: grim -T は窓の共有と同じく窓とその部品だけを描き(上に重なった窓は映らない)、`ScreenshotWindow` は画面に描いたままの絵を枠で切る(重なった別の窓や影も映る。画面の論理の座標で丸めて出力で切るので、出力からはみ出した窓などでは大きさも違いうる)。grim -T の 1 枚は、題の文字の絵がまだないとき(共有のスケールで初めて描く題など)題のない 1 枚になりうる(続く共有では次のフレームから出る)。portal が言う窓の大きさ(`RecordWindow` の `Parameters`)も枠の論理の大きさ。 影ごとの窓の 1 枚は、下の「窓のスクリーンショット」(`kokectl screenshot window`。2026-12-08)。
- **知っておくこと**:
  - 透明な所(角丸の外、何もないガラス): α を持つ形式で流すアプリ(ユーザーのログの Vesktop の窓のキャストはどれも ARGB8888)では透明、α を捨てるアプリでは黒く見える。四角く不透明なテーマでは起きない。
  - HDR や色の管理された面の窓は、デコレーションを着せず、同じ枠の大きさで流す(帯は透明か、その窓の popup がそこにあれば popup)。ログに DEBUG `a decorated window's share shows it without its decoration`(`reason=its surfaces need color adaptation`)が 1 度。
  - 混ぜ: 自分のポリシーが `Screen` か `Multiply` で混ぜる光や文字の影は、共有の層の中で、その下にあるもの(枠、中身、透明)と混ぜる(上の「閉じる窓が枠を保つ」の「混ぜ(blend)」と同じ: judgment-log 145 章)。下が透明な所では画面と少し違って見えうる。既定のパッケージは `Screen` も `Multiply` も使わない。
  - 私事: 題の帯には窓の題(ブラウザならタブの題など)が出る。見せたくなければ `"none"`。
  - 重さ: 共有している窓ごと(スケールごと)にもう 1 枚の層(FP16。4K の最大化の窓でおよそ 66 MB)を、共有の間だけ持つ。変わった所だけを伝え、encode し、読み戻すのは前と同じ(memfd で流すキャストは前から全部を読み戻す)。
- **確かめ**: Vesktop で窓を 1 つ共有し、見る側で題の帯と縁が映るか、影や黒い帯がないか、カーソルが題の帯の上でポインタの先にあるかを見る。共有を始めたログ:

  ```sh
  grep -E 'a screen cast started|the window decoration in shares|share shows it without' ~/.local/state/kokewm/logs/latest.log | tail -4
  ```

  `a screen cast started` の行の幅と高さが、窓の中身より枠の分だけ大きいこと(Windows 10 のテーマでスケール 1.5 なら、横 3、縦 48 画素ほど大きい)。

## 共有中の窓の見た目(Captured)(M8 の普段使い、2026-11-27)

この版から、kokeWM は **共有されている窓** のデコレーションの状態 `Captured`(SDK の `DecorationState.Captured`。段 5 の契約)を点ける。ポリシーはそれで共有中の窓の見た目を変えられる(judgment-log 144.5)。

- **数える共有**: その窓そのものの共有だけ。Vesktop などの portal の窓の共有(`RecordWindow`)と、ext-image-copy の窓のキャプチャ(OBS の窓の取り込み、grim -T など)。**数えないもの**: モニタの共有(画面に見える窓は Captured にならない)、カーソルだけのキャプチャ、portal のスクリーンショット(共有を作らない)。grim -T のような 1 回の撮りは 0.1 秒ほどで終わるので点かない(1 秒以上続けば点く)。
- **時**: 共有が **1 秒** 続いたら点き、その窓の最後の共有が終わって **3 秒** で消える。共有の選びの下見(Vesktop は窓を選ぶとき 0.5–0.7 秒ほどの下見を流し、その 2 秒ほど後に本物の共有を始める)では点かず、本物の共有の 1 秒後に 1 度だけ点く(ちらつかない)。3 秒の間に共有がまた始まれば、消えずに点いたまま。
- **ポリシーで使う**(SDK の書き方の例。名と色は例):

  ```csharp
  sealed class Framed : DecorationComponent
  {
      static readonly UiColor Active = Colour.FromHex("#3584E4FF");
      static readonly UiColor Inactive = Colour.FromHex("#9A9996FF");
      static readonly UiColor Shared = Colour.FromHex("#E81123FF");

      protected override Insets Insets(DecorationState s) => new(28, 1, 1, 1);

      protected override Node Build(DecorationState s) => new ResizeFrame(band: 4)
      {
          BorderWidth = 1,
          // 赤い縁: この窓そのものが共有されている間。
          BorderColour = s.Captured ? Shared : s.Focused ? Active : Inactive,
          // 影として描いた光: 枠の共有は影を切るので、画面にだけ出る。
          Shadows = s.Captured ? Shadow.Of(Shadow.Drop(Colour.FromHex("#E81123CC"), 10)) : Shadow.Of(),
          Children = [new ClientArea { Grow = 1 }],
      };
  }
  ```

- **知っておくこと**:
  - `Insets` は `Captured` を読めない(枠の大きさは共有で変わらない。読むと宣言のときの例外)。
  - 見た目は画面と共有で 1 つ: 窓の共有(枠を流す: 上の「窓の共有にデコレーションが入る」)にも同じ見た目が映る。共有の描き方は上の節のとおり(形の影、影として描いた光、シェーダの塗り、ガラスのぼかしは入らない。文字の影は入る)。モニタの共有には画面のとおり映る。
  - ポリシーにはどの窓が共有されているかを知らせない(World にも Event にもない)。ただし、共有の間だけあるノード(ボタンなど)をクリックすると、ポリシーはその窓を知る。見た目が変わって止まったポインタの下が別のノードになれば、組み直しに `Hovered` を読むポリシーにはふつうの hover の知らせが届く(どちらもポリシーの木の作り次第)。
  - 前の版の kokeWM(段 5 の前の契約)では `Captured` はいつも偽。前の版へ戻す前に `state.Captured` の読みを消す(下の「更新と戻し」)。
  - 多くの窓を続けて取り込む道具(全部の窓の下見を出すパネルなど)があると、全部の窓が Captured になる。
  - 点いた後の最初の数フレームの共有には、前の見た目が映ることがある(見た目は次の組み直しで変わる)。見た目の変わりのアニメーション(色のばねなど)は窓の共有にも途中まで映り、止まったときの最後の見た目で終わる(窓の中身が止まっていても、隠れていても。judgment-log 144.7)。
- **確かめ**: Vesktop で窓を 1 つ共有し、1 秒ほどで縁(など、ポリシーが変えた所)が変わり、共有を止めて 3 秒ほどで戻るかを見る。共有の選びの間にちらつかないこと。ログ(窓の id と、着ている窓の数だけ。題は出ない):

  ```sh
  grep -E 'a shared window wears its look|a window no longer shared puts its look off' ~/.local/state/kokewm/logs/latest.log | tail -4
  ```

## 窓のスクリーンショット(枠と影ごと。`kokectl screenshot window`)(M8 の普段使い、2026-12-08)

macOS のように、窓を kokeWM の題の帯と縁と影ごと 1 枚の PNG に撮れる(judgment-log 149 章)。kokeWM が窓だけを自分の層に描き、kokectl がファイルか標準出力へ写す。

- **撮れるもの**: α のある PNG(普通の straight の α)。窓とその popup、kokeWM の題の帯と縁、テーマの影(形の影と文字の影)を、透明な地に描く。影の外の角は透明。窓の上に重なった別の窓、パネル、通知、カーソルは映らない。大きさは窓のいる出力のスケールのまま(スケール 1.5 の画面なら論理の 1.5 倍の画素)。
  - 枠は撮った時の見た目のまま: ポインタが題の帯のボタンに載っていれば、その hover の見た目(Windows 10 の閉じるボタンなら赤)も写る(気になるならポインタを題の帯から外して撮る)。フォーカスを替えた直後、最大化した直後、開いた直後の窓は、枠の組み直しが追いつく前の見た目(前のフォーカスの色と影、開いた直後の非常の枠)で撮れることがある(kokectl は何も言わず 0 で終わる。少し待って撮れば今の見た目。judgment-log 149.11)。最小化した窓やほかのワークスペースの窓は、アプリが最後に描いた絵で撮る(隠れている間に描くのを止めるアプリ(動画、チャットなど)では少し前の中身になりうる)。
  - ガラスは色合いだけ(ぼかしは後ろの別の窓を見せるので写さない)。デコレーションのシェーダの塗りは描かない(その所は何もない)。ユーザーの今の Windows 10 のテーマはガラスでないので、ぼかしの違いは出ない。
  - 最大化の窓はテーマに従う(テーマが最大化で影を描かなければ影なし)。アプリが自分で飾る窓(CSD)、全画面の窓、HDR などの色の適応の要る窓は、kokeWM の枠を着せず、その窓の面だけを撮る。kokectl は標準エラーに訳を 1 行書き、終了コードは 0。
  - `--no-shadow`: 枠だけを透明の上に(形の影なし。文字の影は残る)。
  - 題の文字がまだ描けていなければ 0.5 秒まで待つ。過ぎれば上がっていたもので描き、標準エラーに 1 行(終了コード 0)。テーマが名指す画像を kokeWM が持たないとき(宣言されていない画像)も、毎回 0.5 秒待ってこの 1 行になる。
    - (2026-12-11 の注、151 章の CP3 の段 M)題の帯の地も縁も影も描かず題の文字だけを描くテーマの窓(帯がガラスだけのテーマも: 撮りのガラスは色合いだけで、それだけでは枠を描いたと数えない)は、前は題がまだ描けていないとすぐ枠なしで撮った。今はほかのテーマと同じく 0.5 秒まで題を待ち、過ぎれば枠なしで撮って標準エラーに 2 行(枠なしの訳「its decoration draws nothing in a picture」と、上がる前に描いた行)。ガラスでない帯の地、縁、影のどれかを描くテーマでは当たらない。待つ間に題が変わったときは新しい題が描けるまで待つ(前は前の題のまま撮りえた)。0.5 秒の内に新しい題が描けなければ(題の文字、色、大きさ、帯の中の位置が変わり続けるときも)、枠は描いて題なしで撮り、標準エラーに上がる前に描いた行を出す(題だけを描くテーマは上のとおり枠なしで、2 行。前の題は描かない。2026-12-13 に足した、151 章の CP3 の見直しの HM-3)。`--id` で知らない識別子を言ったときの文は「no mapped window has that identifier」(前は識別子を引いて返した)。
- **Alt+Print の勧め**(自分の `~/.config/kokewm/config.toml` の `[bindings]` の Alt+Print の行のうち、撮りの命令だけを `kokectl screenshot window --focused -o "$f"` に替える。行の残り(保存の先と名、クリップボード、後に続けるほかの命令)は自分の行のまま。kokeWM は設定を書き換えない)。一般の形の例(`~/Pictures/` に日時の名で書き、書けたときだけクリップボードに入れる):

  ```toml
  "Alt+Print" = { spawn = ["bash", "-c", "f=~/Pictures/window-$(date +%Y%m%d-%H%M%S).png; kokectl screenshot window --focused -o \"$f\" && wl-copy < \"$f\""] }
  ```

  ファイルを先に書き、書けたときだけクリップボードに入れる(自分の行で `&&` の後に続けるほかの命令も、書けたときだけ走る)。フォーカスの窓がない、ロックの間、どの失敗でも kokectl は 0 でない終了コード(断りと失敗は 1、kokeWM に届かないか、10 秒の内に書き終わらなければ 3)で終わり、ファイルは作られず(空の `.png` も残らない)、クリップボードはそのまま、`&&` の後の命令も走らない。`kokectl` はセッションの中では `PATH` にある。保存したら `~/.local/opt/kokewm/current/bin/kokewm --check-config` で `ok` を見る。ほかのキーや端末からは素の形で:

  ```sh
  kokectl screenshot window --focused -o "$f" && wl-copy < "$f"
  ```

  前の `kokectl debug toplevels --focused` と `grim -T` の段は要らない。
- **ほかの窓**: `kokectl debug toplevels` の識別子で `kokectl screenshot window --id 0000002a.7 -o shot.png`。どの写った窓も撮れ、最小化した窓やほかのワークスペースの窓も、休む所で枠を着せて撮る。`-o -` は標準出力へ(`kokectl screenshot window --focused -o - | wl-copy`。絵が書けるまでは何も出さないが、パイプの先は空を受けうるうえ、写しが途中で失敗すれば(パイプが閉じた、ディスクが一杯)途中までが出うるので、Alt+Print にはファイルの形を勧める)。
- **ファイル**: 丸ごとか、何も書かない(同じ dir の `.<名>.kokectl-<pid>` に書いてから名を替える)。ファイルのモードは umask のとおり(grim や tee の書くファイルと同じ。umask 022 なら 0644 で、ほかのローカルのユーザーも読める)。自分だけにしたいなら、上の行の頭に `umask 077;` を足す。前からあるファイル(と links)は置き換わり、前のモードは引き継がない。パスは UTF-8 で、`-o` の後はシェルの補完がファイル名を出さない(kokectl は補完をファイル名に落とさない)。書いている途中で kokectl が殺されると `.<名>.kokectl-<pid>` が残る(消してよい)。
- **かかるもの**: 撮りの間(頼みからファイルが書けるまで: ふつうは数フレーム、大きな窓では PNG を作る数百ミリ秒も)キャプチャの印(バッジ)が出る(`[capture] indicator = "none"` なら出ない)。印の出る間は直のスキャンアウトが止まるので、全画面のゲームはその間だけ合成になる。kokeWM は絵を `$XDG_RUNTIME_DIR/kokewm-<display>-shots/` に書き、kokectl が取って消す(残れば 30 秒で kokeWM が消す。32 ファイルか 256 MiB あれば新しい撮りは断り、読み戻した撮りも 256 MiB に満たないときだけ書く: 越えるのは書いている 1 枚の分まで。メモリの上。judgment-log 149.11)。1 枚は 32 Mi 画素まで(4K の窓は余裕で入る)。
- **ロック**: ロックの間は断る(`kokeWM refused (refused): the session is locked`、終了コード 1。grim -T より厳しい)。ロックの前に読み戻した絵は(書くのがロックの後でも)、取られるか 30 秒たつまで、ロックの間も自分の uid から読める(読み戻しの前の撮りはロックで失敗する)。
- **共有への影響**(覚えておくこと): 撮りは窓の共有とキャストの見た目を変えない。ただし offscreen の記憶(既定 1 GiB)が足りないときに限り、撮りの絵を借りている数ループの間に、始まる、大きさの刻みを越えて大きくなる、層の外へ popup を開く窓のストリーム(Vesktop の窓の共有、image-copy の toplevel のセッション)は、その 1 ループの層を断られうる: 角の丸い窓の共有はその 1 ループだけ枠のない切った見た目、四角い窓の共有は枠なしかそのフレームを落とす、アプリが自分で飾る窓や全画面の窓のストリームはそのフレームを落とす。走っているストリームの今の層は取っておくので、層を持ったまま描き直すストリームは何も失わない。ただし、1、2 秒描かれずに層を手放したストリームの、角の丸い、面がいくつもある窓(や層の外へ popup のはみ出す窓)の次のフレームは、同じくその 1 ループの層を断られうる。画面の効果(概観のサムネール、窓の効果、閉じる窓の残像、キューブの面)は、その数ループ、記憶を待ちうる(4K の層でも予算の 1 割に足りないので、どれもまず起きない。judgment-log 149.11)。
- **版のずれ**: この版の kokectl は、この版の kokeWM でしか撮れない(前の kokeWM は `kokeWM refused (bad_request)` で 1)。`scripts/install-session.sh` で入れてセッションを起こし直すまでは、Alt+Print は前の grim -T の行のままにする。
- **変わらないもの**: grim -T(窓の共有と同じ見た目: 形の影なし)、窓の共有、portal の `Shell.Screenshot` と選び(画面の絵を枠で切る)。
- **誰が撮れるか**: kokeWM の IPC はユーザーと同じ uid のプロセスを誰でも入れる(kokectl のほかの命令と同じ)。そのプロセスは、どの写った窓(隠れた窓も)の絵も題の文字ごと撮れる。sandbox でないプロセスには新しくない(grim -T でどの窓も撮れ、ユーザーのファイルを読める)。flatpak などの sandbox は、`$XDG_RUNTIME_DIR/kokewm-*.sock` を見せたときだけ撮れる(spool の dir も見せたときだけ読める)。どの撮りもログの INFO `a window screenshot is asked`(切符、`window=` に `--id` の識別子、`slot=` に kokeWM の内の窓の番号。題と app_id は書かない)とバッジに出る。
- **確かめ**: Alt+Print を押し、保存したファイル(自分の行が書く先の最新のファイル)を画像のビューアで開き、題の帯と縁と影が透明の上にあるかを見る。ログ:

  ```sh
  grep -E 'a window screenshot is (asked|refused|written)|a window screenshot failed' ~/.local/state/kokewm/logs/latest.log | tail -4
  ```

## 出力ごとの頼みと試みを数える(M8 の普段使い、2026-11-28)

主のスレッドが 1 コアの 2 割ほどを使い続けるという報告から、計画の P1–P4 を入れている(judgment-log 146 章)。この版から `kokectl debug frames` が、出力ごとに「ループの回に何を頼まれ、提示の試み(1 回の `present`)が何で終わったか」の数を 1 行出す(146.3)。時刻は測らない。読むだけで、何も変えない。

- **行**(出力の見出しの次。例):

  ```
  DP-2: 120 frames, GPU times of 118
    output 3: damage in 812 of 5021 iterations (commit 640, scene 12, cursor 150); animation asks 7, frame-callback asks 30; 900 attempts: 70 submitted, 826 skipped, 4 failed; 17 wl_outputs bound
  ```

  - `output 3`: この kokeWM の回の出力の番号(使い回さない)。画面を抜いて差し直すと新しい番号になり、数は 0 から。kokeWM を起動し直しても 0 から。
  - `damage in D of I iterations`: その出力が駆動されている間のループの回 I のうち、描き直しの damage を持った回 D。括弧は原因ごとの回(`commit` はクライアントの commit、`destroyed` は surface の消え(subsurface が親を失ったときと、別の窓か同じ窓の子に付け直されたときも)、`scene` は窓の動きや前後の入れ替え、`moved` は commit なしに描きものが動いたか、描くことを頼まれた(入力の popup の動き、効果と概観の動き、層、それにキャプチャ(画面共有、スクリーンショット)のフレームの頼み。画面共有の間は、何も動かない画面でも共有のフレームごとに増える。ただし窓の共有で、窓のデコレーションの動きだけで描く共有のフレームは `moved` にも試みにも入らず、画面の外の仕事として進む)、`cursor` はカーソルの動き、`scanout` はキャプチャの印、`rebuilt` は GPU の作り直し、`debug-scene` はデバッグの場面)。1 つの回は原因ごとに 1 つ数えるので、括弧の和は D より大きくなりうる。0 の原因は書かない。この版(P4、judgment-log 146.5)から、休んでいる窓(動いていない、回っていない、画面共有などで捕られていない、閉じる途中でない窓)の commit は、前のフレームでその窓を見せていた出力、次にそれを描く出力、その窓のフレームの歩調をとる出力、まだ画面が分からない出力にだけ頼む。パネルの子や popup と lock の画面はその出力にだけ頼む(パネル自身の更新はまだ全部の出力に)。カーソル、`scene`、`moved`(キャプチャの頼みも)、`scanout`、`destroyed` は今も全部の出力に頼む。同じ回に全部の出力への原因があれば、どの出力もその回を damage のある回(D)に数えて描くが、括弧の原因ごとの回はその原因を頼まれた出力でだけ増える(1 つの出力にだけ頼んだ commit は、ほかの出力の `commit` を増やさない)。それで、ほかの画面で動画が流れている間、静かな出力の `commit` はほとんど増えないはず。
  - `animation asks`、`frame-callback asks`: 動く窓の次のフレームの頼みと、その出力の次の refresh で答える頼み(クライアントの frame callback と、絵の変わらなかった動きのフレームの後の次の標本)の回。0 なら書かない。別の出力から動いて来る窓(遠くから別の出力の全画面へ crossfade で)が休む出力も、動きの間(有限の動きなら窓が来るまで)次のフレームを頼む(judgment-log 146.7)。その間の試みの多くは `skipped`。デコレーションが動く間(焦点の色の変わりなど)は、その窓の枠、影、surface のどれかが届く出力が次のフレームを頼む(judgment-log 146.8)。出力のフレームがその窓を描いていれば(fx で回した窓の回した枠だけが届く出力も)頼み、画面が lock の間はどの出力も頼まない。デコレーションの値が窓の move や resize の速さで動く間は、握ったまま止めれば、最後に動いてから 0.1 秒(値の追いの動きがあればその終わり)で頼みが止まる(judgment-log 145.6 の J-11330–J-11335)。
  - `T attempts: … submitted, … skipped, … captured, … failed`: 試みの結果。`submitted` は画面に出すフレームを出した、`skipped` は描くものが何も変わっていなかった(シーンを作って比べてから、何も描かずに終わった)、`captured` は変わらないまま、待っていたキャプチャだけを描いた、`failed` は失敗。0 の結果は書かない(`0 attempts` は書く)。試みでないもの: ネストの buffer のない commit、キャプチャ専用の画面外の描き。
  - `W wl_outputs bound`: クライアントが今その出力について持っている `wl_output` の数(読んだ時の数。累計でない)。
- **読み方**: 数は累計なので、同じ `output N` を間を置いて 2 回読み、引く(番号が変わっていれば別の出力の始まりで、引けない)。例(1 分の間):

  ```sh
  kokectl debug frames | grep '^  output '; sleep 60; kokectl debug frames | grep '^  output '
  ```

  - 静かな出力(その画面では何も動いていない)では、同じ出力の 2 回の読みの間の `commit` と `attempts` を比べる。ほかの画面で窓が動画を流していても、静かな出力の `commit` と試みはほとんど増えないのが P4 の効き。増えているのは、その間のカーソルの動きか、全部の出力に頼むもの(上の括弧の `scene`、`moved` など)に頼まれた分。
  - **画面の一部が古いまま見えたら**(P4): ある出力に、動かしたか閉じた窓、窓の前の中身、出力の境の向こうの popup の残りが見えたままなら知らせてほしい。その出力にポインタを動かすと描き直されるか(描き直されれば振り分けの見落としの疑いだが、それだけでは確かでない)。送ってほしいもの: どの出力か(`output N` の番号)、直前にしたことの種類(窓を出力の間で動かした、大きさを変えた、閉じた、端を越える popup、画面を抜いた、モード)、`kokectl debug frames` の `output` の行、繰り返すか。窓の題、アプリの名、機械の名は入れない。
  - `wl_outputs bound` が読むたびに増え続けるなら、`wl_output` を bind して release しないクライアントがいる(タスクバーなど)。
  - `kokectl debug census | grep shell.workspace_managers`: ワークスペースの変化を伝えている manager の数(タスクバーのワークスペースの部品ごとに 1 つほど。クライアントが去れば戻る)。増え続けるなら知らせてほしい。
- **送ってほしいもの**: CPU が高いと感じたときの、上の 2 回の読みの `output` の行(出力ごとに 2 行)と、`shell.workspace_managers` の行。窓の題は入らない。

## subsurface の木の深さの上限(M8 の Codex の見直し、2026-11-28)

この版から、1 つの subsurface の木(窓やパネルの surface の下に、subsurface が子、孫と重なったもの)は、根の surface の下に 64 段までになる(judgment-log 145.6 の J-11320)。前は上限がなく、kokeWM の使う Smithay は木を再帰で歩くので、木を十分に深くしたクライアントは kokeWM をスタックの尽きで落とせた(Codex の見直しの W5C-1。Smithay の元のまま。どれだけ深ければ落ちるかは測っていない)。

- **越えると**: 木を 64 段より深くする要求(`wl_subcompositor.get_subsurface`)をしたクライアントだけが終わる。クライアントは wl_display の誤り 2(`no_memory`)の「a subsurface tree too deep: 65 levels (limit 64)」(数はその木の深さ)を受ける。数えるのは、新しい親の根からの段と、子にする surface がもう持つ木の段の和: 親のない surface の下に先に subsurface を重ねてからつないでも同じに数える。kokeWM のログには WARN `a client is ended: past the depth of subsurface trees (no_memory)`(`pid`、`depth`、`limit=64`)と、いつもの WARN `a client was ended by a protocol error`(`code=2`)が出る。ほかのクライアントはそのまま。
- **ふつうのアプリは届かない**(推論。数えてはいない): 動画や GTK、Qt の窓の subsurface は窓の下に数段ほど。
- **気にしてほしいこと**: ふだんのアプリが上の WARN で終わったら、その pid が何か(`ps -o comm= -p <pid>`)と WARN の行を知らせてほしい(上限の 64 を考え直す)。

## W6 で変わる見え方(M8 の Codex の見直し、2026-11-29)

この版から(judgment-log 145.6):

- **出なかった窓が出る**(GX-02。J-11325。直しの段の J-11348、J-11349、J-11351): 最初の中身(buffer)の commit を commit timer(`wp_commit_timer_v1`)の時刻か、その前の commit が立てた fifo(`wp_fifo_v1`)の柵で止めて送るクライアントは、窓が出ないままだった(前から。パネルなどの layer の surface も同じ。ロックの画面は、最初の configure に答えた後の中身のない commit で柵を立てた場合だけ(読みで))。まだ出ていない窓の同期の subsurface が時刻付きで commit した場合と、見える窓の中身のない subsurface の下の subsurface が止めた commit も同じだった。今は、止めた中身がその時刻か柵のとおりに放され、窓が出る。ただし時刻付きの最初の中身は、時刻が来ていても約 1 秒待つことがある(読みで)。中身のない commit で頼んだ presentation の知らせ(feedback)はすぐ discarded で返る(前は、後の最初の中身の知らせとして presented で返ることがあった)。どのアプリがそう送るかは確かめていない。
- **popup の親の輪**(W6C-1。J-11346): popup の親を自分か自分の下の popup にするクライアント(要求 1 つでできる)は、kokeWM の主のスレッドを止められた(前から。ふつうのアプリはそう送らない)。今はそのクライアントだけが protocol の誤り(`xdg_wm_base.invalid_popup_parent`)で切られ、WARN `a client is ended: a popup's parents come back to it`(pid)が出る。
- **デコレーションの動きの終わり**(GR-04。J-11327): 描きが遅れたフレームでも、デコレーションの動きは終わりの絵まで描く(前は、遅れたフレームが動きの途中の絵を残すことがあった)。
- **はみ出した塗り**(GR-06。J-11336): ポリシーが休みのずれ(`offset` など)でデコレーションの塗りを窓の枠の外へ出し、それが隣の画面に届くと、その画面にも描く(前は初めから欠けた)。
- 頼みの数(`animation asks`)の変わり(回した窓、lock の間、握ったまま止めた move と resize)は、上の「出力ごとの頼みと試みを数える」。

## W7 で変わる見え方(M8 の Codex の見直し、2026-12-02–03)

この版から(judgment-log 145.8。`main` の 084e1f9d から切った枝 `w7`):

- **popup の鎖の上限**(J-11347。ユーザーの答え「64 段の上限 (Recommended)」: J-11377、J-11388): popup(メニュー)の上に popup を開き、その上にまた開く鎖は 64 段まで。前は上限がなく、kokeWM の使う Smithay は鎖を再帰で歩くので、鎖を十分に長くしたクライアントは kokeWM をスタックの尽きで落とせた(上の「subsurface の木の深さの上限」と同じ類。どれだけ長ければ落ちるかは測っていない)。65 段目の popup を開いたクライアントだけが終わり、wl_display の誤り 2(`no_memory`)の「a popup chain too deep: 65 popups (limit 64)」を受ける。kokeWM のログには WARN `a client is ended: past the depth of popup chains (no_memory)`(`pid`、`depth`、`limit=64`)と、いつもの WARN `a client was ended by a protocol error`(`code=2`)が出る。ほかのクライアントはそのまま。ふつうのアプリのメニューは数段(推論)。ふだんのアプリがこの WARN で終わったら、その pid が何か(`ps -o comm= -p <pid>`)と WARN の行を知らせてほしい。
- **画面の取り込みのセッションの上限**(G1c-rt-a-1。J-11391、J-11392): 1 つのプログラムが持てる画面の取り込み(image-copy。`grim`、xdpw、カーソルのセッションも)のセッションは 64、全部のプログラムで 1024 まで。前は上限がなく、セッションを作り続けるプログラム(古いセッションを片づけ忘れる録画など)が主のループを遅くできた。越えたセッションはすぐ止まり(相手には `stopped`)、そのプログラムの接続ごとに 1 回 WARN `a capture session is stopped: past the capture sessions' cap`(`pid` と理由)が出る。プログラムは切られない。Mutter 互換の画面共有(xdg-desktop-portal-gnome の道)のキャストはこの数に入らない。
- **dmabuf の数えで落ちる穴**(G1c-sync-1。J-11389): dmabuf の面に memfd を渡し、その面を途中で大きくするプログラムは、kokeWM の資源の数え(census)を溢れさせて kokeWM を落とせた(M8 から。ふつうのアプリはそうしない)。今は数えが溢れない。
- **遅い fence を待つ subsurface のプログラムが切られた件**(G1c-sync-5。J-11390): desync の subsurface に描くバッファの描き終わり(fence)が遅いプログラムは、待つ間に親の窓が 33 回 commit すると「more than 32 commits in a surface tree while one of its commits waits for a dmabuf fence」で切られることがあった(前から。165 Hz では約 200 ms の遅れ)。今は、Smithay が止めない親の commit は待ちに数えない。
- **孤児の subsurface の多いプログラム**(G1-own-1、G1c-fc-c-1、G1c-fc-adv-1。J-11394–J-11396): 親を失った subsurface(孤児)を多く持つか、subsurface を大量に作るプログラムで、主のループが重くなりえた(推論。測っていない)。今は孤児の木ごとに歩き、親を失った subsurface の探しは回ごとに 256 まで。孤児になる前に送った commit の frame callback にも約 1 秒で答える(前は、それを待つクライアントが止まりえた)。
- **止まった概観のカード**(F2b-a-1。J-11400): Alt+Tab や expo を開いたまま何もしないでいると、GPU の画像の予算で絵を断られたカードが、入力か窓の更新まで絵のないまま(窓が元の場所に見える)になることがあった。今は画像が返ったときに 1 度描き直す。
- **ログ**(UB2C-1、UB2C-5、UB2C-7、UB2C-8、Q-UB2。J-11380、J-11403–J-11405): 下の「ログ」の項。
- **丸い角の窓**(UB4-4、UB4-5、UB4-7、UB4-2。J-11408–J-11411。デコレーションの角が丸いテーマだけ。角が 0 のテーマでは何も変わらない): (1) 最大化の動きの間に切った角を押すと後ろの窓に届いた件と、角を切るフレームの後で止まったポインタがクライアントに残った件は、描いた形どおりにデコレーションに当たる。(2) 丸い窓に閉じ込めた(confine した)ポインタは、切った角に入らない(前は角から抜けて閉じ込めが外れた)。(3) 閉じる窓のゴーストは丸い角のまま閉じる(前は閉じる間だけ四角に戻った。kokeWM が飾らないゴーストと、合成を断られたゴーストは W7 では四角のまま。W8 で直した: 下)。(4) ユーザーのシェーダ(fx)が描く丸い窓は、角の外にクライアントを出さない(最初のフレームは今も出る。crossfade の古い像と新しい像は W8 で直した: 下)。

## W8 で変わる見え方(M8 の Codex の見直し、2026-12-03–04)

この版から(judgment-log 145.9。`main` の a8088f43 から切った枝 `w8`。ふつうのアプリでは見えないものが多い):

- **同期の subsurface の溜まり**(G1c-sync-3。ユーザーの答え「sync-3 だけ上限 (Recommended)」: J-11448、J-11453): 親の窓が commit しないまま、同期の subsurface に commit を送り続けるプログラムは、kokeWM のメモリを上限なく育てられた(前から。8 バイトの要求の繰り返しで)。今は 1 つの subsurface に 1024 の溜まりまでで、越えたプログラムだけが wl_display の誤り 2(`no_memory`)の「more than 1024 unapplied states queued on a synchronized subsurface」(2026-12-11 の Codex の直しの波までは「more than 1024 commits queued on a synchronized subsurface whose parent has not committed」)で終わり、WARN `a client is ended: past the queue of a synchronized subsurface (no_memory)`(`pid`、`limit`)が出る。ほかのプログラムはそのまま。ふつうのアプリの親は毎フレーム commit する(推論)。ふだんのアプリがこの WARN で終わったら、その pid が何かと WARN の行を知らせてほしい。fence を待つ間の commit の上限で終えるプログラムの最後の commit も、今は当てない(前はその窓が一瞬出てキーボードを取りえた)。
- **丸い角の窓**(J-11438 の (f) と W7 の見直しの残り。ユーザーの答え「ポインタの当て直し (Recommended)」: J-11452、J-11463–J-11466。デコレーションの角が丸いテーマだけ): (1) 角を切るフレームを出した(submit した)ときに、止まったポインタがデコレーションに移る(前はフレームを準備しただけで移り、出せなかったフレームでも移った)。(2) ボタンを押したまま角が丸くなったときは、放したところで移る(前は次の動きまでクライアントに残り、次の押しがそこへ行った)。(3) 角が四角の間に閉じ込めた(confine した)ポインタは、角が丸くなっても切った角から出ない。(4) 最大化から戻す動きの間に切った角を押すと resize が始まる(前はカーソルが resize を見せても押しは何もしなかった)。閉じ込めの範囲(「confine の範囲 (Recommended)」: J-11450)は入れていない: 下の「聞き直すこと」。 (2026-12-11、151 章の CP2 の段 E)(2) の放しと次の押しがキーの割り当ての答えを待って溜まったときも、放しで移る(前は答えの後に押しが先にクライアントへ行った。押したままの間にポインタの下に出た窓は、押しの前にポインタを受ける)。閉じ込めたポインタは、2 つの画面に跨る窓のもう片方の画面の切った角にも入らず(前はそこで外れた)、クライアントが入力の範囲に開けた穴にも角から入らない。
- **丸い角の窓の描き**(J-12052–J-12059。GPU の試験は回していないので、見えたら知らせてほしい): 端数の倍率(1.25、1.5 など)で丸い窓の下のガラスや Mica の端が 1 列裸になる件、角の半径が隅ごとに違う窓の下にガラスの色が出る件、kokeWM が飾らない閉じる窓と合成を断られた閉じる窓のゴーストの角が四角になる件、宣言した効果やユーザーのシェーダの crossfade の角、`wp_alpha_modifier_v1` の倍率が fx の四角の窓に効かない件を直した。 (2026-12-11、151 章の CP3 の段 H)端数の倍率(1.25 など)で、surface の端の少し手前で終わる不透明な区域(subsurface など)の端の 1 列が下を描かせず、古い画素やガラスの 1 px の穴を見せることがあった件を直した(代わりに、端まで届く不透明な区域の端の 1 列の下も描く。見た目は同じで、わずかな描きの節約を失う)。角の半径が隅ごとに違い、不透明な部分を持つ半透明な窓の真ん中にガラスが出ることがあった件、squeeze と crossfade を一緒に使う効果の丸い窓の新しい中身の角、宣言した効果の crossfade の古い中身の端の画素のずれ(窓の幾何の位置が端数の画素になるときと、幾何の大きさの端が切り下がるとき: 1.25 では幅か高さが 4 で割って 1 余る論理 px の窓。後の方は 2026-12-13 に足した、151 章の CP3 の見直しの HM-4)も直した。offscreen の記憶(既定 1 GiB)が足りずに古い中身の切りが断られた crossfade は、古い中身を読むユーザーのシェーダでなく組み込みの crossfade で描く(その 1 回だけシェーダの見た目が出ない。前はシェーダが角の外のクライアントを見せえた)。記憶が足りない間、丸い角で面の多い窓の概観のカードがほぼ毎秒概観を描き直させていた件も直した(見た目は同じ)。
- **ログ**(J-11438 の (d) ほか。ユーザーの答え「ログの書きの単位 (Recommended)」: J-11451、J-11471–J-11475): 下の「ログ」の項。標準エラーが詰まった間も、書きかけの行は列の枠の半分までしか取らず、残りの半分で WARN と ERROR の行が下の水準の行と入れ替わって残る(その半分も WARN と ERROR で満ちれば、新しい行は落として数える。2026-12-12 に改めた、151 章の CP3 の段 N、W8-R4#10: 前は「WARN と ERROR の行が残る」とだけ書いていた)。
- **概観の入力**(J-12020–J-12025): Alt+Tab で選んだ窓が答えの前に隠れる(unmap する)と、モードは取り消しとして閉じ、打ったキーは前の焦点の窓へ行く(前はモードが鍵盤を持ったままになりえた)。窓のモードで窓を別のワークスペースへ送ってついて行く(follow)とき、最初の enter は送った窓で、答えの前に打ったキーはその後に届く。`AtOnce` のカードのクリックで閉じても、下の窓にそのクリックは届かない。答えを待つ間に VT を離れても、その前のキーは後で流れない。 (2026-12-11、151 章の CP2 の段 F)答えを待つ間に VT を離れるとき、モードの覆いへの押しと打ったキーはモードへ行き、覆いの下の窓へはクリックとして届かない(前はモードが終わった後に下の窓へ届きえた)。Alt+Tab で選んだ窓をクライアントも起こそうとしていて、ポリシーがクライアントの方を先に断っても、選びは戻らずに選びの答えを待つ(前はその断りで選びが戻りえた)。
- **画面の共有とキャプチャ**(J-12013–J-12016): 共有中の窓や画面の大きさを PipeWire が受けられないとき、その共有は終わる(WARN の後。前はフレームのない共有が残った)。`[capture] policy_cursor` を読み直した直後の 1 フレームに前の設定のカーソルが写る件、回した出力の共有の 1 フレームの向きの誤り、1 つの窓に多くのキャプチャがある時の重さを直した。 (2026-12-11、151 章の CP2 の段 D)向きの直しには穴が残っていた: 出力を回したループの回の中で描いた画面の共有(PipeWire)の最初のフレームは、まだ回す前の向きを告げた(W8-R1#1)。今はフレームを乗せる時の出力の向きを告げる。
- **描きの失敗と開けるファイル**(J-11489–J-11494): 開けるファイルが尽きた間の HDR の切り替え(とその戻し)の最初のフレームの失敗で、セッションが終わることがあった(終了コード 4)。今は切り替えを保って試し直す。描きの失敗のログの見え方は上の「オーバーレイで止まる件」の見方。 (2026-12-11、151 章の CP2 の段 GF)その試し直しが、待つ間に画面が変わる(damage やカーソルの動き)と来ないことがあった件を直した。戻しの深さの当て直し(SetFormat)がファイル切れで落ちたときも、セッションを終えず(前は終了コード 4)同じように試し直す。ファイルが上限の近くでも、KMS が EINVAL などの理由を言った断りはファイル切れと数えない(ふつうの断りとしてやり直しと戻しへ進み、ふつうの提示なら 8 回で終わる。前は 60 秒試し続けた)。
- **入れ方**(J-11479–J-11485、J-12030–J-12034): 上の「入れる」と「自分の設定に要るもの」の 4。`scripts/u4-session.sh` の前の検査も同じ dir で portal の設定を探す。
- **聞き直すこと**(J-12074): (1) 閉じ込めの範囲: 「confine の範囲 (Recommended)」の (b)(surface から切った角を引くだけ)は、描いていない所へポインタを通して閉じ込めを外すと分かったので入れていない。勧めは今の形(描いた箱で縛り、切った角を引く)のまま。(2) `scripts/tty-run.sh` の sessionless の回(check、smoke など)がユーザーの `~/.config/kokewm` を読んで import の WARN を書く件: 回だけの設定の写しを渡すか(勧め)、その WARN を許すか、記録だけか。 (2026-12-04 の注: ユーザーは 2 つとも勧めのとおり答えた。(1) は「今の形のまま (Recommended)」で、閉じ込めの範囲は今の形のまま(judgment-log 145.1 の J-12085)。(2) は「回だけの写し (Recommended)」で、W9 が入れた(J-12086。下の「W9 で変わる見え方」))

## W9 で変わる見え方(M8 の Codex の見直し、2026-12-04)

この版から(judgment-log 145.10。`main` の 95769f73 から切った枝 `w9`。ふつうのアプリでは見えないものが多い):

- **開けるファイルが尽きた間に挿したモニタ**(H1-5 の (a)。J-12105–J-12107): kokeWM の開けるファイル(fd)が尽きた間に挿したか点けたモニタは、最初のフレームが落ちると、前は次の挿し直しか kokectl まで黒のままだった。今はそのモニタを望んだまま、構成を 1 秒ごとに試し直し、ファイルが空けば点く。60 秒たっても点かなければ諦め、次の挿し直し(どのモニタでも)か VT の切り替え(ログインし直しも)まで消えたまま。試し直しの間に kokectl などで出力を変えると、試し直しはそこで止む(kokectl の出力の変えは断られたモニタを試し直さない。前から)。(2026-12-04 の注、W10: そのモニタがまだ望まれている間は、試し直しは続く: 下の「W10 で変わる見え方」)ログ: 試し直しの始めに WARN `a head cannot be lit while kokeWM is out of open files; its configuration is tried again`(connector の名つき)が 1 回、点けば INFO `no head is left off for want of fds`、諦めれば WARN `a head could not be lit for want of fds for more than 60 s; …`。この訳では WARN `the head cannot be driven; it stays off` を書かず、代わりに DEBUG の `the head cannot be lit for want of fds; it stays off for now` を書く。kokectl の出力の変えが同じ訳で断られたときは、断りを答えるだけで試し直さない。GPU の試験は回していないので、見えたら知らせてほしい。(2026-12-11 の注、151 章の CP2 の段 GO: 試し直しの中で HDR のモニタが SDR に戻るなど望むものが変わっても、試し直しは同じ走りのまま続き、始めの WARN は 1 回、60 秒は最初の断りから数える(前は新しい走りとして WARN がもう一度出て、60 秒が数え直された)。試し直しの時にそのモニタがもう点いていれば、試さずに黙って終わる。また、点かなかったモニタはポリシーに知らされなくなった: 前は試し直しのたびに出力が足されて除かれたとポリシーが聞き、そのモニタに家を持つ窓が毎秒そのモニタへ帰されては戻されえた。点いたときにだけ 1 回知らされる。点いたモニタの最初のフレームは、ワークスペースと窓がまだそのモニタを知らないまま描かれ、次のフレームから従う。CP2 の見直しの FGO-2: その最初のフレームは窓も背景も描かない(何もない 1 フレーム。ロックの間はロックの覆いだけ)。前の形では、唯一のモニタの採り直し(mode の変えなど)でどのワークスペースの窓も重ねて描きえた。GPU の試験は書いて build しただけ)
- **丸い窓の閉じ方**(J-12055 の残り。J-12109。デコレーションの角が丸いテーマだけ): GPU の画像の予算が足りず角を切らずに四角で描いていた窓を閉じると、閉じるアニメーションの最初の絵の角が丸くなることがあった。今は最後に描いた形(四角)のまま始まる。
- **入れ方の切り替えの途中の失敗**(UB1-9 の残り。J-12097、J-12098、J-12123): 下の「更新と戻し」の注。
- **ログ**(J-12101): ログの書き手の錠を持つ所で kokewm が panic すると、前は panic の文も出ずに固まりえた(知られた起き方はない)。今は文がすぐ出て kokewm が終わり、それより前の行はその後に書かれる。
- **試験の道具**(ユーザーの答え「回だけの写し (Recommended)」: J-12086、J-12088–J-12090): `scripts/tty-run.sh` のセッションのない回(check、smoke、pattern-*、flips600 など)は、`~/.config/kokewm` をその回の dir に写し、写しの `[session] import_environment` を false にして読む(import の WARN で落ちたように見えなくなる)。写しは被験体の `--check-config` が確かめ、通らなければその回は始まらない(理由は `not-started.txt` と `check-config.txt`)。自分のファイルは読むだけで、`~/.local/state/kokewm` と `~/.cache/kokewm` にも書かない。写しは `[[startup]]` もそのまま持つので、回の中で自分の startup のプログラムが起きるのは前と同じ。(2026-12-04 の注、W10: ユーザーの答え「写しから外す (Recommended)」で、写しは `[[startup]]` を持たず、`config.toml` と `outputs.toml` だけになった: 下の「W10 で変わる見え方」)
- **閉じ込めの範囲**(J-12085): ユーザーの答え「今の形のまま (Recommended)」のとおり、変えていない。
- **聞くこと**(J-12102): ログアウトのとき、止めの signal(SIGTERM の後の SIGHUP など)が kokewm の終わりの書きの間に来ると、まだ書いていないログの行と終わりの code が失われうる(前から)。直し方(unsafe の例外を足すか、signal の受け方を替えるか、記録のままか)をユーザーが決める。(2026-12-04 の注: ユーザーは「安全なまま窓を狭める」と答え、W10 が入れた: 下の「W10 で変わる見え方」)

## W10 で変わる見え方(M8 の Codex の見直し、2026-12-04)

この版から(judgment-log 145.11。`main` の fa18db6b から切った枝 `w10`。ふつうのアプリでは見えないものが多い):

- **ログアウトの 2 つ目の signal**(ユーザーの答え「安全なまま窓を狭める」: judgment-log 145.1 の J-12132、145.11 の J-12141、J-12142): ログアウトで SIGTERM のすぐ後に SIGHUP が来るなど、kokewm が終わる間にもう 1 つの止めの signal が来ていると、前はまだ書いていないログの行と終わりの code が失われえた。今は kokewm がそれを読んで INFO `a stop signal came as the session ended; the exit goes on`(`signal=SIGHUP` など)を書き、終わりを続ける。数 µs の窓は残る(閉じる形は記録した代わり)。その代わり、ループを落としてから kokewm が終わるまで(TTY では seat の残りを閉じる所など)は止めの signal が塞がれたままなので、そこで固まった kokewm は SIGTERM や SIGINT では終わらず SIGKILL が要る(前は SIGTERM で終わった。J-12142 の (3))。始まりに開けるファイルが尽きていてこの読み手を作れないときは WARN `cannot make the reader of the pending stop signals; one at the session's end takes its default action` を書いて始まり、そのときだけ前のとおり(J-12159)。(2026-12-04 の注、W11: 窓は閉じた。始まりの失敗でも同じで、読み手を作れないときも終わらない: 下の「W11 で変わる見え方」)
- **開けるファイルが尽きた間の試し直し**(J-12144): W9 の試し直しの間に kokectl などでほかの出力を変えても、断られたモニタがまだ望まれている間は試し直しが続き、ファイルが空けば点く(60 秒は最初の断りから)。そのモニタを望まなくなれば、試し直しは黙って止む。
- **出力の変えの失敗の文**(J-12145): 開けるファイルが尽きてモニタを点けられなかった出力の変え(output-management のアプリの当てなど)は、ログの ERROR `the heads change was rolled back` の `cause` で `head N could not be lit: <段>: kokeWM is out of fds: …`(段は `its first frame` か `making its chain`)と言う(前は `KMS refused head N: …` で、KMS やドライバの断りと読めた)。(2026-12-04 の注、W11: 戻すのも失敗したときの ERROR `the heads change could not be rolled back` も `head N could not be lit: …` と言う: 下の「W11 で変わる見え方」)
- **試験の道具**(ユーザーの答え「写しから外す (Recommended)」: J-12133、J-12135–J-12139): `scripts/tty-run.sh` のセッションのない回(check、smoke、pattern-*、flips600 など)の写しは、`~/.config/kokewm` の `config.toml` と `outputs.toml` だけになり(ほかのファイルは写さず、壊れたリンクや読めないファイルで回が止まらない)、写しの `config.toml` には `[[startup]]` がない: 回の中で自分の waybar、polkit の agent、thunderbird(本物の profile)などは起きない。写しの頭の `startup = []` の行は、tty-run.sh が読まない形の startup を kokewm に断らせる見張り(そのときは回が始まらず、理由は `check-config.txt`)。自分の設定がもともと根に `startup = []` を書いていれば写しは断られる。(2026-12-04 の注、W11: 1 行の `startup = []` なら写しはその行を落とし、断られない: 下の「W11 で変わる見え方」)セッションの回(S8-2 など)は変わらない。回の用意の間の Ctrl+C は「interrupted before the start」と言う。`config.toml` が BOM で始まっても写しは通る(BOM は写さない)。`config.toml` か `outputs.toml` が普通のファイルでない(FIFO など)ときは開かずに「… is not a regular file」で回を始めない。開いていない括弧を閉じる `config.toml` は「config.toml closes more brackets or braces than it opens」で始めない(J-12156–J-12158)。(2026-12-11 の注、151 章の CP3 の段 J: 閉じた後に開き直して終わりの深さが 0 に戻るファイルも同じ文で始めない(前は写しを作り、kokewm が断った)。見出しと鍵の行の中の空白は TOML のもの(空白とタブ)だけを読むので、根の `startup = [<垂直タブ>]` のような、自分の設定でも kokewm が断る行は写しでも断られる(前は落として写しが通った)。CRLF の行末の設定は前のとおり通る)

## W11 で変わる見え方(M8 の Codex の見直し、2026-12-04)

この版から(judgment-log 145.12。`main` の 53b54200 から切った枝 `w11`。ふつうのアプリでは見えないものが多い):

- **ログアウトの 2 つ目の signal**(ユーザーの答え「W11 で閉じる形に (Recommended)」: judgment-log 145.1 の J-12166、145.12 の J-12167、J-12168): kokewm が終わる間にもう 1 つの止めの signal(ログアウトの SIGTERM のすぐ後の SIGHUP など)が来ても、kokewm はそれで終わらない。W10 で残っていた数 µs の窓はなくなった。終わりの前に来ていたものは前のとおり INFO `a stop signal came as the session ended; the exit goes on`(`signal=SIGHUP` など)に書き、後から来たものは書かれず、保留のまま kokewm は終わりを続ける。開けるファイルが尽きて読み手を作れなかったときも、kokewm はそれで終わらない(WARN の文は `cannot make the reader of the pending stop signals; one at the session's end stays pending, unlogged`)。
- **始まりの失敗**(J-12168): 始まりが落ちる間(GPU や seat を開けないなど)に Ctrl+C やログアウトの signal が来ると、前はその signal で kokewm が終わり、始まりの誤りの行と終わりの code が失われえた。今は誤りの行と code のまま終わる。
- **固まったとき**: 止めの signal は始まりからプロセスの終わりまで塞がれたままなので、動くループの外(始まりの失敗の後片付けや、ループを落とした後)で固まった kokewm は SIGTERM や SIGINT では終わらず SIGKILL が要る(W10 から。始まりの失敗の後片付けも W10 で既に塞がれていた。W11 で新しく加わったのは、`--tty-check` がループの前に落ちた後の seat の閉じの間: J-12142 の (3)。2026-12-04 に正した: judgment-log 145.12 の J-12189)。下の「Wayfire に戻る」の止め方は変わらない。
- **開けるファイル**: kokewm はプロセスの終わりまで、止めの signal の源の fd を約 4 つ持つ(閉じる形の費え。費えは止めの signal を塞いで作った源ごとで、kokewm のプロセスでは源は 1 つなので増えない)。
- **出力の変えの失敗の文**(J-12177): 開けるファイルが尽きてモニタを点けられず、前のとおりに戻すのも失敗した出力の変えは、ログの ERROR `the heads change could not be rolled back` の `cause` で `head N could not be lit: …` と言う(前は `KMS refused head N: …`)。kokectl の答えは `HeadId(N) could not be lit: …; [..] could not be turned on again`(code は前のとおり `failed`)。(2026-12-11 の注、151 章の CP2 の段 GO の W11#6: KMS でも fd 切れでもない訳(場面が作れないなど)でモニタを点けられず、戻すのも失敗したときも同じく `could not be lit: <訳>` と言う(前は `KMS refused head N: …` と、kokectl の `the display refused HeadId(N): …`)。code は前のとおり `failed`。戻しの WARN `KMS refused a head; driving the heads as they were` と、戻しが通ったときの文は前のまま。CP2 の見直しの FGO-1: 最初のフレームの描画の失敗(GPU のメモリ切れなど)と、点ける前にモニタの connector が見つからないときは、前のとおり `KMS refused head N: …` と `the display refused HeadId(N): …` と言う。`could not be lit` になるのは最初のフレームの前の失敗だけ)
- **試験の道具**(J-12172–J-12174): `scripts/tty-run.sh` のセッションのない回で、自分の `config.toml` の根に 1 行の `startup = []` があっても、写しは断られない(写しはその行を落とす。頭の行と同じ)。ほかの根の startup(空でない配列、行をまたぐもの、引用符の鍵)は前のとおり断られる。写しが断られたとき、回の `config/` に半端な `config.toml.part` は残らない。(2026-12-11 の注、151 章の CP3 の段 J: 写しの間の Ctrl+C の後と、写しを置く rename が落ちたときも残らない。同じ秒に同じ回を用意した 2 つ目の起動は、その回の dir を共にせず「cannot create … (is it there already, from a run set up in the same second?)」で止まる)

## キーでワークスペースを切り替えたときにカーソルを移す(段 6)

SDK 6 の `Changes.WarpCursor` で、移動先をデスクトップ全体の論理ピクセルで指定できる。たとえば、キーの処理で出力 `output` (`OutputInfo`) にワークスペース `target` (`GroupId`) を表示して、その画面の中央に移すには、同じ `Changes` に二つの命令を足す。

```csharp
if (output.ActiveGroup != target)
{
    var r = output.Rect;
    changes.ActivateGroup(output.Id, target)
           .WarpCursor(new Point(r.X + r.Width / 2, r.Y + r.Height / 2));
}
```

パネルを除いた中央なら `output.Usable` を使う。負の座標や小数も使える。画面の外や隙間なら一番近い画面の内側に収める。出力がないとき、ポインタがまだ入っていないときや外に出た後、画面ロック中、ボタンを押している間、ドラッグやメニューの掴み、ポインタの固定や移動範囲の制限、概観やスクリーンショットの選択中は移さない。段 5 以下の接続でもワークスペースの切り替えは届くが、カーソルは移さない。

移動だけでキーボードのフォーカスは変わらない。下の窓が変われば `HoverCause.Scene` で知らせる。これに応じてまた移すと往復しかねないので、キーの処理でだけ移す。既定のポリシーの動きは変わらない。

## タイルのポリシーで窓に「タイルされている」と伝える(段 6)

SDK 6 の `Changes.SetTiled` で、窓のクライアントに xdg-shell のタイルの辺(`tiled_*`)を伝えられる。GTK、Qt、Electron などは伝えた辺の影や角の丸みを外し、与えた大きさをそのまま取る。Sway のように出力の使える範囲を左右に分けて並べるなら、置き場と一緒に辺を足す。

```csharp
var u = output.Usable;
var half = u.Width / 2;
changes.SetTiled(left.Id, TiledEdges.All).Place(left.Id, new Rect(u.X, u.Y, half, u.Height))
       .SetTiled(right.Id, TiledEdges.All).Place(right.Id, new Rect(u.X + half, u.Y, u.Width - half, u.Height));
// 浮かせる窓は辺を外す。
changes.SetTiled(floating.Id, TiledEdges.None);
```

画面の端だけを辺にするなら `new TiledEdges(Top: true, Bottom: true, Left: true, Right: false)` のように書く。新しい窓は `Reply.Manage` の `Tiled` で、最初の configure から伝えられる(`new Reply.Manage(x, y, size, WindowState.Normal, true, DecorationMode.Client) { Tiled = TiledEdges.All }`)。

- 同じ `Changes` の `SetTiled` と `Place` は、順によらず 1 つの configure で届く。辺が前と同じなら何も送らない。`SetTiled` は世界にある窓には毎回送られる(世界は辺を持たない)。
- 辺はポリシーが別の辺を言うまで窓に残る。最大化と全画面の間は伝えず、戻るとまた伝える。スナップの区域に落とした間はスナップの辺になり、ドラッグで外すとポリシーの辺に戻る。ユーザーの移動や大きさ変えでは変わらないので、窓を浮かせるならポリシーが `TiledEdges.None` を送る。
- kokeWM の装飾の状態 `SnappedLeft` などもこの辺を映すので、スナップした窓と同じ見た目になる。装飾が辺で縁を外すとき(`UiDecorationGlass` の左右の縁のように `Snapped*` で insets を変える装飾)、窓の枠はそのままで、クライアントには新しい縁の内側の大きさを求める(辺だけを変えた `SetTiled` でも)。
- 段 5 以下の接続では送られない(ホストが外して一度警告する)。既定のポリシーの動きは変わらない。

## ポインタの下の窓の知らせ(フォーカスがマウスに従う)(M8 の普段使い、2026-12-05)

この版から、kokeWM は段 5 のポリシーに **ポインタの下の窓** を知らせる(事象 `PointerHover`、SDK の `Event.PointerHover`。judgment-log 147 章)。ポリシーはそれで、Sway の `focus_follows_mouse` のようにフォーカスをマウスに従わせられる。**既定のポリシーはクリックでフォーカスのまま**で、何も書かなければ見え方は変わらない。

- **使う**(自分のポリシーの `Create` の中で。下は例):

  ```csharp
  // Create の中、Build() の前に(policy は今の PolicyBuilder)。
  // Sway の focus_follows_mouse yes: ポインタが別の窓へ動いたら、その窓にフォーカス。
  policy.FocusFollowsMouse(FocusFollowsMouseMode.Yes);
  ```

  - `FocusFollowsMouseMode.Always`(Sway の `always`): ポインタがフォーカスのない窓の中で動いたときもフォーカスする(フォーカスが変わった後か、下の `Scene` の後の最初の動きで 1 度)。
  - `raise: true`(`.FocusFollowsMouse(FocusFollowsMouseMode.Yes, raise: true)`): フォーカスの前に窓を上げる。遅れはなく、すぐ上げる。
  - `FocusFollowsMouse` はポリシーに 1 度だけ(2 度目は `InvalidOperationException`)。skel の `Default.cs` に注にした例の行がある。
  - 自分で決めたいときは `OnPointerHover` で知らせを受ける。例(フォーカスは変えず、動いて入った窓を上げるだけ):

  ```csharp
  policy.OnPointerHover((changes, hover) =>
  {
      // Motion でだけ上げる。Scene(場面の変わり)で重ねを変えると、その下の窓がまた知らされて
      // はね返りうる。
      if (hover.Cause == HoverCause.Motion
          && changes.World.Window(hover.Window) is { } window
          && changes.World.Shows(window))
          changes.Raise(window.Id);
  });
  ```

- **知らせの訳**(`HoverCause`):
  - `Motion`: ポインタが最後に知らせた窓と別の窓へ動いた(か、どの窓からも出た)。
  - `Scene`: 動かないポインタの下が別の窓になった(窓が上がった、下がった、隠れた、見えた、動いた、開いた、閉じた、ワークスペースが変わった)か、握り(下)が別の窓の上で終わった。それと、ポリシーのホストが始まったときと、手渡しから戻したとき(同じ窓でも窓なしでも)。
  - `MotionUnfocused`: 最後に知らせた窓の中で動き、その窓にフォーカスがない(フォーカスの変わりか `Scene` の後の最初の動きだけ)。
  - `FocusFollowsMouse` は `Scene` と窓なしでは決してフォーカスしない。フォーカスのある窓、見えていない窓(最小化した窓、ポリシーかワークスペースが隠した窓)、Alt+Tab などの窓の巡り(`CycleWindows`)の間もしない。ただし、一度ホバーでフォーカスを求めた後は、フォーカスのある窓でも、最後に求めた窓でなければする(下の (c))。
- **窓と数えるもの**: 窓の surface、popup、デコレーション(大きさ変えの縁も)、全画面の窓。**窓なし**: 机、パネルやランチャーなどのレイヤーの面とその popup、入力メソッドの popup、ロック画面、kokeWM のモード(概観、screenshot の選び)、出力の外。デコレーションと窓の中の間を動いても知らせない。
- **握りの間は知らせない**: ボタンが押されている間、窓の移動と大きさ変えの間、メニューなどの popup の掴みの間。終わったときにポインタの下が別の窓なら `Scene` で知らせる(Yes ではフォーカスしない。Always は次の動きで)。
  - (2026-12-11 の注、151 章の CP2 の段 LH)アプリがメニューを壊さずに隠したとき(null の buffer。珍しい)も掴みは終わる: キーボードは窓に戻り、ポインタの下の窓を `Scene` で知らせる(前は、メニューを壊すかほかのアプリを押すまで、見えないメニューが掴みを持ち続けた)。隠したのがサブメニューなら、壊したときと同じくそのサブメニューだけが閉じ、キーボードは下のメニューに戻る(CP2 の見直しの ELH-R2)。
- **ポリシーの命令の 1 つの束**(ワークスペースの切り替えなど)では、終わりの窓だけを知らせる(途中で見えた窓は知らせない)。
- **知っておくこと**:
  - 知らせは非同期: kokeWM はポリシーの答えを待たない。ホストの往復(数 ms)の内に打ったキーは前の窓へ行く。
  - ポリシーが脇に置かれ FloatingPolicy が決める間(手渡しの間、ホストが答えない間)は止まる。戻すとポインタの下の窓を言い直す。
  - 自動の上げの遅れ、タッチとタブレットはない。
  - (a) メニューの掴みの間に止めるのは kokeWM の選び。Sway(記憶による推測)は掴みの間もフォーカスを動かし、メニューを閉じる。
  - (b) `Always` は、キーで移したフォーカス(バインド、概観の選び、ホストの再起動)を次の動きで戻す(Sway の文書の `always` と同じ)。窓の巡りの間は止まる。
  - (c) ホットリロードの新しい世代は、次の知らせまでポインタの下の窓を知らない(SDK はそれを World に写さない)。`FocusFollowsMouse` が持つのは、最後にフォーカスを求めた窓だけ(2026-12-10 から。judgment-log 151 章の J-12575)で、その世代の間ずっと持つ。知らせは答えを待たないので、知らせの World は前の答えより古いことがあり、ポリシーはそれを見分けられない。窓 B へ入って直ぐに元のフォーカスの窓 A へ戻ると、A への知らせの World はまだ A にフォーカスを見せうる。そこで、一度フォーカスを求めた後は、World がフォーカスを見せる窓(前に見せる窓)でも、最後に求めた窓でなければもう一度フォーカスし(`raise: true` なら上げ直し)、B にフォーカスが残らないようにする。その代わり、キー、窓の閉じ、ワークスペースの切り替えなどでフォーカスが動いた後は、フォーカスのある窓へ次に入った時に 1 度だけ `Focus` を送る(`raise: true` なら `Raise` も送り、前にない窓は前へ出る)。新しい世代は何も持たずに始まる(切り替えの瞬間の 1 度だけ、前の世代が求めて届く前のフォーカスとの競りが残りうる)。
  - (d) この版より前の M8 の kokeWM では、`FocusFollowsMouse` は黙って何もしない(kokeWM が送らない)。段 5 より下の接続ではログに 1 行「the policy's focus follows the mouse needs stage 5 of the contract; kokeWM chose stage N: the focus follows clicks」が出て、クリックでフォーカスのまま。
  - (e) `Scene` で重ね(上げる、下げる)を変えるポリシーは、ホストの往復の速さではね返りうる(kokeWM は 1 回の poll の中では止まる。はね返りはポリシーの誤り)。`FocusFollowsMouse` は `Scene` で何もしない。
  - (f) 開いた排他のランチャー(キーボードを持つレイヤーの面)の下でも、ポインタの下の窓はフォーカスになる。キーボードはランチャーに残る。
  - (g) モニタの抜き差しで窓が動いたときは、次の commit かポインタの動きの時に知らせる(すぐではない)。
    - (2026-12-11 の注、151 章の CP2 の段 LH)モニタが 1 つもなくなった間は、ポインタの下は窓なし(ホストの始まりの言い直しも窓なし)。モニタが戻っても知らせはしないので、戻った後の最初のポインタの動きは、その下の窓への入りとして知らせる(CP2 の見直しの ELH-R5)。`FocusFollowsMouse` を使うポリシーでは、唯一のモニタが消えて戻った後(抜き差しや電源)にマウスを少し動かすと、キーでほかの窓へ移したフォーカスもポインタの下の窓へ移る(前は同じ窓の中の動きは何も知らせなかった)。
  - (2026-12-11 の注、151 章の CP2 の段 LH)ポリシーが窓を大きさごと別のワークスペースを見せるモニタへ置き、アプリが 100 ms の内に大きさを取らなかったときも、フォーカスが次の窓へ移ったことをポリシーに知らせ、キーボードもそこへ行く(`Always` は次の動きで構える)。前は黙って移り、キーボードは隠れた窓に残った。アプリが自分で大きくなって(またはユーザーの端の引きで)そのようなモニタへ出たときはフォーカスを動かさない(CP2 の見直しの ELH-R1 で、この段が足した動かしを外した。151 章の前と同じ)。窓がそこでフォーカスを保つのは、既定のポリシー(`GroupWorkspaces` の Settle)が `GeometryTaken` でその窓をそこで見せるワークスペースへ入れるから(2026-12-11 の注、151 章の CP3 の段 P、CP2 の確かめの FP-5)。入れないとき(ポリシーのホストが遅いか止まっている。止まっている間に決める組み込みの FloatingPolicy は入れない)、窓は隠れたままフォーカスを持ち、ユーザーの引きなら、ボタンを離した時に窓がまだ隠れていればフォーカスは次の窓へ移る。そのときポリシーへの知らせはなく、キーボードは次に kokeWM がフォーカスを追うまで(ポリシーの次の決め、クリックなど)隠れた窓に残る(151 章の前からで、開いた点。2026-12-13 に言葉を正した、151 章の CP3 の見直しの PN-7)。
  - X11 のアプリ(xwayland-satellite)のメニューが別の窓になるなら、メニューの上で `Yes` のポリシーがそれにフォーカスしうる(確かめていない。X11 のアプリ 1 つで見る)。
- **確かめ**: ポリシーに `.FocusFollowsMouse(FocusFollowsMouseMode.Yes)` を書いて保存し(ホットリロード)、2 つの窓の間でポインタを動かすと、入った窓がフォーカスの見た目になるのを見る。ボタンを押したまま別の窓へ動いてもフォーカスは移らない(離した後、`Yes` では次に別の窓へ入る時に、`Always` ではその窓の中の次の動きで移る)。

## 最小化からの戻しと通知のクリックのフォーカス(M8 の普段使い、2026-12-06)

waybar で最小化した窓を戻した時と、mako で通知をクリックした時に、窓にフォーカスが当たらなかった件の直し(judgment-log 148 章)。

- **タスクバーの戻し**: タスクバーが最小化した窓を戻す(waybar の `wlr/taskbar` の `on-click` の `minimize-raise` が送る `unset_minimized`)と、kokeWM はポリシーが許したそれを activate と同じく仕上げる: 窓は戻り、前に出てフォーカスが当たる(バーの印も activated に)。見せていないワークスペースの窓なら、そのワークスペースへ切り替わる。前は戻るだけで、フォーカスは 2 度目のクリック(activate)で当たった。
  - 回避に waybar の `on-click` を `activate` にしていたなら、`minimize-raise` に戻してよい(kokeWM の側はどの設定も変えていない)。
  - アプリが自分で隠した(map していない)窓は戻すだけ。バーの戻しを kokeWM がポリシーに聞いた後、答えの前に隠した窓も同じで、ポリシーがワークスペースの切り替えを添えていれば(SDK のポリシーは添える)切り替わる。戻した窓にフォーカスは行かないが、切り替えはいつもの切り替えと同じくフォーカスを動かす: それでフォーカスの窓が隠れれば、見せている窓(どの出力のものでも)のうち最後にフォーカスした窓へ移る(2026-12-12 に改めた。151 章の CP3 の段 N、FOCUS#8: 前は「フォーカスはどこにも行かない」と書いていた。2026-12-13 に正した、151 章の CP3 の見直しの PN-2: 見せたワークスペースの窓とは限らず、2 つのモニタではもう片方のモニタの窓へも移る)。
  - ロックの間に許した戻しは解除まで待つ(activate と同じ)。打鍵の 1 秒の待ちは当たらない(バーを押したので)。
    - (2026-12-11 の注、151 章の CP2 の段 LF)ロックの間にバーで戻しを押し、その後に同じ窓を activate すると、戻しの答えが後から来ても待つのは後に押した activate の方(前は後から来た答えが勝った)。
  - 全部の窓を戻す道具(デスクトップを見せる切り替えの戻しなど)は、窓を 1 つ戻すたびにそれを前に出してフォーカスし、見せていないワークスペースの窓ならそこへ切り替える。終わると、各出力はそこで最後に戻した窓のワークスペースを見せ、フォーカスは最後に戻した窓、重なりは戻した順。
  - ポリシーが戻しを断れば今のまま断る(`AllowToplevel`)。M6/M7 の版のホスト(段 3、4)の許しでも、FloatingPolicy の間も同じ。タスクバーにフォーカスを渡させたくない `AllowToplevel` の規則は、`Activate` だけでなく戻し(`SetMinimized(false)`)も断る(許した戻しはフォーカスする)。
- **mako の通知のクリック**: 2 つの訳があった。
  - mako は最後の通知のクリックの 1 フレーム後に通知の面を壊し、前の kokeWM はそのとき token を捨てたので、アプリの活性はどのポリシーでも黙って何もしなかった。今は token が残る。
  - mako はキーボードを持たないので、その token は `FromFocused` でない。既定の規則(`Activation.FromFocused`)は今も断る。通知のクリックでフォーカスを渡すには、自分のポリシーで規則を選ぶ(下)。
- **選ぶ**(自分のポリシーの `Create` の中で。下は例):

  ```csharp
  // Create の中、Build() の前に(policy は今の PolicyBuilder)。
  // 今クリックした通知やパネルからもフォーカスを渡す(段 5)。
  policy.AllowActivation(Activation.FromFocusedOrClicked);
  ```

  - `AllowActivation` は最後に書いたものが効く。前から `AllowActivation` を書いているなら、その行の規則を替えるのが分かりやすい。skel の `Default.cs` に注にした例の行がある。
  - 自分の規則が token を丸ごと比べている(`request.Token == new ActivationToken(true)` など)なら、段 5 の接続からはクリックの事実(`FromPress`)も比べに入り、クリックで作った token はそれと等しくならない。フォーカスだけを見るなら `request.Token.FromFocused` を読む(既定の `Activation.FromFocused` もそう読む。2026-12-12 の注、151 章の CP3 の段 N、FOCUS#7)。
  - 効くとき: token が、それを作ったクライアントへの今のクリックで作られ、その後に(token を作るまでに)ほかのクリックもキーもないとき(`ActivationToken.FromPress`。「token を作るまでに」は 2026-12-12 に足した、151 章の CP3 の段 N。作った後のクリックとキーは下の trade-off)。mako と GTK のランチャーはクリックそのもので token を作る。
    - (2026-12-11 の注、151 章の CP2 の段 LF)ポリシーの答えを待つ間に kokeWM が溜めたクリックとキーも、押した時に「その後のクリックとキー」に数える(前は溜めた入力が流れた時で、その間に作られた token は前のクリックのものとされた)。
  - **trade-off**: クリックで作った token は 30 秒の間、何度でも使え、面が壊れても残る。持つもの(押されたクライアントか、それが token を渡したアプリ)はその間、後のクリックや打鍵の後でも、自分の窓にフォーカスを取れる(効くのは打鍵の 1 秒の待ちだけ)。30 秒の内に来た要求でも、窓がまだ map されていないかロックの間なら、map か解除の時に(30 秒を過ぎていても)同じ token で決まる。
  - 効かないとき: ポリシーが脇に置かれ FloatingPolicy が決める間(ホストの再起動、手渡し)は既定の規則で断られる。mako の token を使わず自分で token を作るアプリ(GIO など)は通らない。"default" の動作のない通知は mako が閉じるだけ。段 5 より下の接続と、この版より前の kokeWM では `FromFocused` と同じ。
- **ログ**: 窓の活性が何もしなかったときは INFO の行が出る:

  ```sh
  grep "an activation" ~/.local/state/kokewm/logs/latest.log
  ```

  - `an activation does nothing`: `outcome` が `Refused`(ポリシーが断った)、`Typing`(打っている窓から 1 秒の内)、`Expired`(30 秒を過ぎた token)。`source`(`client`、`switcher`、`overview`)、`from_focused`、`from_press`(token がそう言ったか)。
  - `an activation with a token kokeWM does not know does nothing`: kokeWM の知らない token(期限の後に消えたもの、前の回のもの)。
  - 行は窓の id だけを持ち、タイトル、app_id、token の文字列は書かない。どの窓かは DEBUG のログで同じ id を探す。
  - クリックごとに 8 行まで。9 つ目で「activations that do nothing are logged at DEBUG until the next click」が出て、次のクリックまで DEBUG に書く。8 行は席に 1 つの枠で、どのクライアントの何もしない活性も分け合う: ほかのアプリの活性が先に使い切ると、知りたいクリックの行も DEBUG にしかない(そのときは DEBUG のログで窓の id を探す)。
- **確かめ**: waybar で窓を最小化し、もう 1 度クリックすると、戻ってフォーカスの見た目になる。規則を選んだ後、mako の通知(アプリを開く動作のあるもの)をクリックすると、その窓にフォーカスが当たる。当たらなければ上の grep の行を報告に添える。

## GPU が止まったとき(デバイスロストからの戻り)(M8 の普段使い、2026-12-10)

GPU の仕事が止まり(hang)、ドライバがデバイスロストを知らせたときの振る舞い。この版から、kokeWM はその場で GPU のデバイスを作り直して続ける(judgment-log 150 章の J-12539。ADR-021 の追記「本物のロストの既定を Rebuild に」)。前の版は、ここでセッションが終わって GDM に戻った。

- **戻る**: 画面がしばらく止まった後、窓とプログラムはそのままで戻る。止まる長さは GPU とドライバと止まり方で変わる(Intel Arc(i915)で確かめたときは 7.5 秒ほど、またはそれより長く。2026-12-11 に言い方を改めた)。止まっている間は防げない。
- **今までどおり終わるとき**: カーネルが古い GPU の仕事の終わりを 2 秒の内に示せないとき、GPU が新しいデバイスを作らせないとき(wedge)、作り直しから 10 秒の内に新しい画面が出ないとき、60 秒に 3 回目のロストのとき。セッションが終わり、GDM に戻る。
- **効果とシェーダ**: 試用中の効果(新しく書いたシェーダを含む)は、ロストのときにそのセッションの中で隔離される(以後は使わない。`kokectl effects reset` で戻す)。試し終えた(proven の)効果とシェーダは隔離しないので、それがまた GPU を止めると、そのたびに止まって戻り、60 秒に 3 回目でセッションが終わる。
- **見るもの**:

  ```sh
  grep -E 'gpu (lost|recover)' ~/.local/state/kokewm/logs/latest.log
  journalctl -k -b | grep -E 'GPU HANG|reset|wedged'
  ```

  - `gpu lost`(ロストを見た)、`gpu recovered`(戻った。`outcome=lost-retired` がドライバの知らせたロスト)、`gpu recovery failed`(作り直せずに終わった。`error` に訳)、`gpu recovery gave up`(作り直しの後に画面が出ずに終わった)、`gpu lost too often`(60 秒に 3 回)。
  - `gpu recovered` の `cause=` はロストをどう見たか(`Detected` はバックエンドが見た装置のロスト(描画の出し、その終わりの待ち、idle の手入れ、dmabuf の取り込みの確かめのどれか)、`Injected` は `kokectl debug gpu-lost`。2026-12-11 に改めた、151 章の CP2 の見直しの CUDK-5)、`outcome=` は古い GPU の仕事について何を示せたか(`idle` は全部終わるのを待てた、`lost-retired` はドライバがロストを知らせ、カーネルが仕事の終わりを示した)。2 つは別のことで、`cause=Detected outcome=idle`(ロストを見たが、待つと GPU は終わった)もありうる(Intel のドライバではロストの状態が残るので出ないと見ている。装置では確かめていない。木の中では提出での注入が作る)。`submit_failed=true` は、ドライバがロストで GPU への仕事の出しを 1 つ断ったこと(その仕事は何もしなかったとみなして戻る。ADR-021 決定 11 の前提)。
  - カーネルの行は、その時刻のあたりの `GPU HANG`、`reset`、`wedged`。おかしければ、両方を下の「報告するもの」に添える。
- **前の振る舞いに戻す**: 普段のセッションには選ぶ口がない(起動役が kokewm の引数を組む)。前の版へ戻すには [更新と戻し](#更新と戻し) を参照。

## デコレーションを kokeWM に描かせる(`[decoration]`)(2026-12-17)

窓の題の帯と縁を、アプリ(CSD)と kokeWM(SSD)のどちらが描くかは、`~/.config/kokewm/config.toml` の `[decoration]` で決める。

```toml
[decoration]
preferred = "server"   # "client"(既定)か "server"
force = true           # 既定は false
```

- **`preferred`**: アプリもポリシーも何も言わないときの描き手。**`force` がなければ、これはほぼ効かない**: 決める順は「アプリの希望 → ポリシーの選び → `preferred`」で、既定のポリシー(C# の `WindowRules` も、ポリシーが答えないときの kokeWM 組み込みの FloatingPolicy も)は、規則が決めない窓に必ず「アプリ」(`DecorationMode.Client`)を答えるから。`preferred = "server"` だけでは、KDE の server decoration の既定の広告と、その object を作った直後に送る mode(ポリシーが答えるまで)が変わるだけ。窓ごとに kokeWM に描かせるなら、ポリシーの `WindowRule.Decoration(DecorationMode.Server)`(希望を言わないアプリにだけ効く)。
- **`force = true`**: `preferred` が、アプリの希望にもポリシーの選びにも勝つ。上の例(`preferred = "server"` と `force = true`)で、デコレーションのプロトコルを話すアプリには kokeWM がデコレーションを描く。
  - xdg-decoration のアプリ(自分で描くと希望したものも): ServerSide を送る(プロトコルが許す: 「The compositor can decide not to use the client's mode and enforce a different mode instead」)。
  - KDE の server decoration のアプリ: 求めた mode を同じ mode で返す KDE の慣例から外れ、窓を描く側の mode を伝える。KDE のプロトコルでは、言われた mode に対してアプリが別の mode を求め直してよく、行き来を防ぐのはサーバの務め(GTK 3 は、求めていない mode を言われると求め直す)なので、伝えた mode と同じ側の求めには何も返さない。たとえば `preferred = "server"` の強制では、伝えるのは object を作ったときと、伝えるべき mode が変わったとき(読み直しなど)だけで、Client や None をまた求められても送り直さない。`preferred = "client"` の強制では、None の求めは None のまま扱う(どちらもアプリ側)。強制された mode に従わないアプリは自分の題の帯を描き続けることがあり、帯が二重に見えうる。
  - `force` を書かない(既定の)ときの KDE への伝え方は前の版のまま: アプリが mode を求めた後は、求めた mode を返すだけで、ほかには何も送らない。強制をやめる読み直しのときだけ、各窓に最後に求めた mode(描く側と同じ側なら。違えば描く側の mode)を伝え直す。
  - **その窓に xdg-decoration の object も KDE の server decoration の object もないアプリ**(libadwaita のアプリなど。xdg のデコレーションを壊した窓も、KDE の object がなければ同じ)には、強制しても枠を描かない。アプリに自分の帯を描くのをやめさせる手段がなく、帯が二重になるから。全画面の窓も今までどおり枠なし。
- **読み直し**: 保存したら `~/.local/opt/kokewm/current/bin/kokewm --check-config` で `ok` を見る(前の版は `decoration.force: unknown key` と断るので、前の版に戻す前にこの行を消す)。読み直しで `[decoration]` が変われば、開いている窓もその場で決め直す(アプリがその configure を ack して commit したときに枠が付く、外れる。最大化の窓とスナップした窓は、その枠(最大化の領域、スナップの矩形)から新しいデコレーションを引いた大きさを同じ configure で求め、枠からはみ出さない)。`force` をやめると、各窓はアプリの希望(KDE は最後に求めた mode。None も求めたまま)とポリシーの選びに戻る。

## 更新と戻し

### AUR 版の更新

`pacman -Q kokewm-git` でインストール済みの版がわかる。`pacman -Syu` だけでは AUR 版は更新されない。AUR の `PKGBUILD` が変わっていなくても、GitHub の `main` の変更を取り込むにはビルドし直す。

前の版に戻せるようにしておくには、更新前にビルド先や AUR ヘルパーのキャッシュにあるパッケージファイルを別の場所に保存する。`pacman -Qp <ファイル>` で名前と版がインストール済みのものと一致することを確かめる。

- `yay` なら `yay -S --rebuild kokewm-git`、`paru` なら `paru -S --rebuild=yes kokewm-git` で再ビルドして入れ直す。
- 手で更新するなら [初回と同じ手順](../README.md#クイックスタート) で AUR のリポジトリを新しいディレクトリにクローンし、`PKGBUILD` を確認して `makepkg -si` を実行する。

更新後はログインし直す。前の版に戻すには、手元に保存した信頼できる旧版のパッケージファイルを 1 つ選び、`sudo pacman -U` にそのパスを渡す。依存関係を確認してから入れ直し、再びログインする。`scripts/install-session.sh --rollback` は開発版専用。

### 開発版の更新

```sh
git pull   # など。入れたいコミットにしてから
scripts/install-session.sh                    # チェックアウトの HEAD を入れる
scripts/install-session.sh --commit <REV>     # ほかのコミットを入れる
scripts/install-session.sh --list             # 入っている版(current と previous の印つき)
scripts/install-session.sh --rollback         # previous を current に戻す(current は previous になる)
scripts/install-session.sh --rollback --dry-run
```

引数なしはチェックアウトの HEAD を入れる。どれも次のログインから効く。動いているセッションは変わらない。古い版は新しい 3 つと `current`、`previous` を残して消える。消すのが途中で止まっても(電源が落ちたときなど)、次の install が残りを片づける。揃っていない版(`--list` で `(incomplete)`)は、その版をまた入れると作り直され(作り直しが終わってから置き換わるので、ビルドが落ちても前のまま)、`--rollback` の戻し先にはならない。

- 共有中の窓の見た目(段 5 の `Captured`。2026-11-27、judgment-log 144.4)の入った版と、その前の版の間: 動いているセッションのポリシーのホストは、そのセッションの版のもの(`kokewm-session` は自分の版の dir から `--lib-dir` を決める)なので、入れても戻しても、次のログインまで前の組のまま。ポリシーが `state.Captured` を読むなら、この版より前へ `--rollback` する前にその読みを消す(前の SDK はその名を知らずポリシーが組み立たず、段 5 の前の候補の kokeWM は `Captured` を持つ宣言を丸ごと断る)。この版の kokeWM と前の版のホスト、またはその逆の組は支えない(入れと戻しは版ごとなので、ふつうは起きない)。
- ポインタの下の窓の知らせ(段 5 の 4 度目の改め。2026-12-05、judgment-log 147 章)の入った版と、その前の版の間: ポリシーが `FocusFollowsMouse` か `OnPointerHover` を使うなら、この版より前へ `--rollback` する前にその行を消す(前の SDK はその名を知らず、ポリシーが組み立たない)。入れと戻しは版ごとなので kokeWM とホストはふつう混ざらないが、混ざっても動く(前のホストは知らない事象を落とし、前の kokeWM は送らない)。
- 通知のクリックの押しの事実(段 5 の 5 度目の改め。2026-12-06、judgment-log 148 章)の入った版と、その前の版の間: ポリシーが `Activation.FromFocusedOrClicked` か `ActivationToken.FromPress` を使うなら、この版より前へ `--rollback` する前にその行を消す(前の SDK はその名を知らず、ポリシーが組み立たない)。kokeWM とホストが混ざっても動く(前のホストは知らないフィールドを飛ばし、前の kokeWM は押しを言わないので規則は `FromFocused` と同じ)。タスクバーの戻しのフォーカス(KW1)は kokeWM の振る舞いで、前の版に戻すと前のまま(2 度目のクリック)に戻る。新しいホスト(この版の SDK)と前の kokeWM の組では、見せていないワークスペースの最小化した窓をタスクバーで戻すと、ワークスペースは切り替わるが、戻した窓にフォーカスは当たらない(前の kokeWM は戻すだけで、フォーカスは見えるものへ移る)。
- 切り替えの途中の失敗(W9 から。judgment-log 145.10 の J-12097、J-12098、J-12123): install と `--rollback` は `current` と `previous` の 2 本のリンクを 1 本ずつ書き換える。その間に止まると(ディスクの満杯、権限)、インストーラは `the switch to <ID> stopped half-way; it is recorded in …/.switch, and the next install or rollback finishes it` で終わる。次の install か `--rollback` は、まず `finishing the switch a call left half-done: …` を出してその切り替えを済ませ、それから頼まれたことをする(どちらかの版が揃っていなければ WARN で記録を捨て、リンクはそのまま)。`--list` と `--dry-run` は記録があればそう言う。途中で落ちた `--rollback` の後にもう一度 `--rollback` すると、落ちた戻しを済ませるだけで、それより先へは戻らない(`--list` と `--rollback --dry-run` は `it is a rollback's: a rollback asked again goes back no further` と言う。J-12123)。

## ログ

- `~/.local/state/kokewm/logs/session-<日時>-<pid>.log`(`$XDG_STATE_HOME` があればその下)。`latest.log` が最新を指す。新しい 10 個を残す。ファイルは 0600、ディレクトリは 0700。
- 中身: 起動役の行(`kokewm-session:` で始まる。版、固まったときの止め方(`stop:`)、Vulkan のドライバ(`vulkan driver:`。名前だけ)、コマンド(版の `bin/` を `PATH` の先頭に足したときは、その `PATH` も。2026-12-08 から、パッケージのセッションでは足さないので出ない)、セッションの種類とデスクトップと VT、終了コード、戻した変数の名前。セッションの中身とほかの環境は書かない)、`kokewm --check-config` の結果、kokewm のログ(info。窓のタイトル、app_id、打った文字は書かない)、kokeWM が起動したプログラムが標準出力と標準エラーに書いたもの、kokewm が残したプロセスの後片付け(`leftover:`)。
- kokewm のログの行は、裏のスレッド `kokewm-log` が書く(2026-12-02 の log-writer-commit。judgment-log 145.7 の J-11361)。標準エラー(このログのファイル)への書きが遅れて列(4096 行、2 MiB)が満ちると行を落とし、追いついたら `kokewm: log writer dropped N record(s) (M bytes) while the log queue was full` を 1 行書く(W8 の前の文は `while stderr was slow`)。W7(J-11380、J-11403–J-11405)から、満ちたときも WARN と ERROR の行は INFO などの古い行と入れ替えて残し(WARN 未満の行を全部落としても入らないときだけ、その行を落とす)、1 MiB(列の枠の半分。W8 の直しの段から。前は 2 MiB)を超える 1 行は切って ` [truncated N bytes]` で終える。`WAYLAND_DEBUG` を付けて起こすと、ログの行も wire の行と同じスレッドで順に書く。裏のスレッドを始められないときは `kokewm: log writer thread could not start (…); logging synchronously` を書き、以後は同じく直に書く。W8 から、panic の文はそれより前の行の後に出る(書き終えるのを 1 秒まで待つ)。終わり(`finish`)は、それまでに積んだ行を `kokewm-log` が書き終えるのを 1 秒まで待つ。列は閉じないが、その後にほかのスレッドが積んだ行は、プロセスが終わる(`process::exit`)前に `kokewm-log` が書けたときだけ残る(2026-12-12 に改めた、151 章の CP3 の段 N、W8-R4#10: 前は「kokewm が終わるまでほかのスレッドの行も書く」と書いていた)。kokewm が落ちたとき(二重の panic、SIGSEGV、SIGKILL、OOM で殺されたとき)は、まだ書いていない行が失われうる。 W9 から、ログの書き手の錠を持つ所での panic では、文がすぐ出て、それより前の行はその後に書かれる(前は固まりえた。judgment-log 145.10 の J-12101)。
- ログを開けなかったとき(セッションは止まらない)と起動役そのものの失敗は journal に行く(`journalctl -b` の、ログインの時刻のあたり)。
- core dump: `coredumpctl list kokewm`、`coredumpctl info <PID>`。
- kokewm が正常に終わらなかったとき(落ちたとき)、kokewm が systemd のユーザーのマネージャに入れた変数(`WAYLAND_DISPLAY`、`XDG_CURRENT_DESKTOP` など)は残る。起動役がセッションの前の値に戻し、戻した変数の名前をログに書く。戻せなかったものがあれば「could not put back」の行が出るので、Wayfire に入る前にすべてのセッションからログアウトする。

## Wayfire に戻る

- 普段: kokeWM を終え(Mod+Shift+E を 2 回)、GDM の歯車で「Wayfire」を選んでログインする。
- kokeWM が固まったとき: Ctrl+Alt+F3(など、GDM の使っていない VT)でテキストのログインをし、`grep stop: ~/.local/state/kokewm/logs/latest.log` で、そのセッションの止め方を見る(起動役の PID 入り。PID はログの名の最後の数でもある): まず `kill -TERM <PID>`(起動役が kokewm に TERM を渡す)。GDM に戻る。10 秒たっても残れば `pkill -USR1 -P <PID> -x kokewm-reap`(起動役の子の後片付け役。これが kokewm を KILL し、残ったプログラムを終わらせる)。名前だけの `pkill -x kokewm` は使わない: エージェントの試験の kokewm にも届き、後片付け役(プロセスの名は `kokewm-reap`)には届かない。`-KILL` は後片付け役も殺し、fcitx5 などが残る(この機械の logind はログアウトでプロセスを殺さない)ので使わない。VT が切り替わらないときは Alt+SysRq+R の後にもう一度。

### 使わなくなった版を外す

Wayfire など別のセッションにログインしてから、外したい版の手順だけを行う。どちらを外しても共有の設定、状態、キャッシュは残してよい。

- **AUR 版**は `sudo pacman -R kokewm-git` で外す。GDM の項目も一緒に消える。開発版を残し、`kokewm-portals.conf` がどの場所にもなくなったら、[自分の設定に要るもの](#自分の設定に要るもの) の 4 に従って開発版の写しを入れる。
- **開発版**は、自分で登録した項目であることを確かめて `sudo rm -- /usr/local/share/wayland-sessions/kokewm-dev.desktop` で一覧から外す。以前の場所にある項目は [移行手順](#パッケージと並べる2026-12-08-から) の 1〜3 に従う。版の置き場(既定 `~/.local/opt/kokewm`)とビルド用の `target/install-session/` は、不要になったら中身を確認して片づける。専用の worktree があれば先に `git worktree remove target/install-session/tree` で外す。

## 報告するもの

おかしなことがあれば、エージェントに次を渡す:

- いつ、何をしていて、何が起きたか(時刻は分まで)。
- そのセッションのログ(`~/.local/state/kokewm/logs/latest.log`、終わった後なら日時の名前のもの)。送る前に中を見る: kokeWM が起動したプログラムの出力も入りうる。
- 落ちたなら `coredumpctl list kokewm` の行。
- 版: 起動時の版はログの頭の `version` の行。AUR 版は `version <pkgver>-<pkgrel> (/usr)`、開発版は `version <ビルド ID> (<接頭辞>/versions/<ビルド ID>)`。更新後は、`pacman -Q kokewm-git` や `scripts/install-session.sh --list` の `(current)` が示す次のログインの版と違うことがある。
