<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# kokeWM

kokeWM is a floating Wayland compositor written in Rust on [Smithay](https://github.com/Smithay/smithay), with its own Vulkan renderer and an out-of-process C# (.NET 11) policy host.
It is tested on Intel Arc (A770) and runs on Vulkan only. It is GPL-3.0-or-later, with an MIT side for policy authors and an additional permission under GPLv3 section 7 (see [COPYING](COPYING) and [LICENSES/](LICENSES/)).
The documentation is in Japanese.

Rust（[Smithay](https://github.com/Smithay/smithay)）＋自前 Vulkan レンダラで実装したフローティング型 Wayland コンポジタです。

## 主な特徴

- **Vulkan ベースの描画**: FP16 シーン合成、出力ごとの手動 HDR10、VRR、実行時に変更できる出力ごとの分数スケール、ダイレクトスキャンアウトに対応。
- **C#（.NET 11）によるポリシー拡張**: ウィンドウ配置・フォーカス・ワークスペース・スナップ・ウィンドウ装飾・アニメーション・Wobbly・Expo / Cube / Switcher・カスタムシェーダ・ライブカーソルなどを `~/.config/kokewm/policy/` の C# コードで記述でき、保存すると自動でホットリロードされます。ポリシープロセスが落ちたり応答しなくなったりした場合は、組み込みの Rust 側 `FloatingPolicy` へ自動フォールバックします。
- **デスクトップ統合**: `fcitx5` による日本語入力、`xwayland-satellite` による X11 クライアント対応、`xdg-desktop-portal`（Mutter 互換 D-Bus インターフェース経由の画面共有・スクリーンショット）に対応。

## 対応環境・前提

- **主対象**: 単一 GPU の Intel Arc（A770）＋ Vulkan 環境。
- **その他の環境**: AMD GPU（RADV）や Intel UHD 620 向けの起動・動作修正も入っていますが、継続的な自動テストは行っていません。複数 GPU、GLES、NVIDIA は対象外です。他環境での注意点やドライバ選択は [docs/daily-use.md](docs/daily-use.md) の「ほかの機械で使う」を参照してください。

## 必要な環境

### ビルド時

- **Rust**: edition 2024（対応バージョンは [Cargo.toml](Cargo.toml) の `rust-version` を参照）
- **.NET 11 SDK**: [global.json](global.json) で 11.0.101（同じ feature band の最新パッチを許可）を指定。SDK に対応する .NET 11 ランタイムと targeting pack も必要です。
- **システムライブラリ**: Vulkan、libgbm、libseat、libinput、udev、xkbcommon、PipeWire（開発ヘッダ含む）
- **ビルドの道具**: C コンパイラ、`pkg-config`、`clang`（PipeWire の Rust バインディングを作る bindgen が libclang を使います）
- **パッケージのビルド**: `scripts/system-install.sh build` は、ライセンスの表示の束を作るのに `jq` も使います

### 実行時（推奨）

- **IME**: `fcitx5`（kokeWM 自身が特権接続で起動します）
- **X11 互換**: `xwayland-satellite`
- **ポータル（画面共有・スクリーンショット、画面を点けておく頼み）**: `xdg-desktop-portal`、`xdg-desktop-portal-gnome`、`xdg-desktop-portal-kde`、`xdg-desktop-portal-gtk`（Inhibit）
- **既定のキーバインドから呼ばれるアプリ**: `alacritty`、`wofi`、`dolphin`、`swaylock`、`amixer`、`light`（`config.toml` で変更可能）
- **カスタムシェーダを使う場合（任意）**: `glslc`、`spirv-opt`、`spirv-val`

## クイックスタート

### Arch Linux で AUR からインストール

AUR の [kokewm-git](https://aur.archlinux.org/packages/kokewm-git) は、GitHub の `main` の最新版をソースからビルドします。

以前の開発版で `/usr/share/wayland-sessions/kokewm.desktop` を手動で登録した場合は、先に [開発版のセッションを移す手順](docs/daily-use.md#パッケージと並べる2026-12-08-から) を確認してください。

AUR ヘルパーの `yay` を使う場合は次を実行します。`paru` なら `paru -S kokewm-git` です。

```sh
yay -S kokewm-git
```

手動でインストールする場合は、`git` と `base-devel` を用意し、一般ユーザーで AUR のリポジトリをクローンします。

```sh
git clone https://aur.archlinux.org/kokewm-git.git
cd kokewm-git
cat PKGBUILD
```

`PKGBUILD` の内容を確認してから、ビルドとインストールを実行します。

```sh
makepkg -si
```

インストール後はログアウトし、GDM の歯車メニューから **kokeWM** を選んでログインします。セッションはパッケージに含まれるため、開発版の手順は不要です。

### 開発版をユーザーごとにインストール

#### 1. クローンとインストール

```sh
git clone https://github.com/sim1222/kokeWM.git
cd kokeWM
scripts/install-session.sh
```

`scripts/install-session.sh` は次を自動で行います。

- 不足している Rust / .NET の依存パッケージをロックファイル（`Cargo.lock` / `packages.lock.json`）どおりに取得
- 現在の `HEAD` を専用 worktree でビルドし、`~/.local/opt/kokewm/` にバージョン管理付きでインストール
- セッションの XDG の変数（`XDG_CONFIG_HOME`、`XDG_CONFIG_DIRS`、`XDG_DATA_HOME`、`XDG_DATA_DIRS`）が示す xdg-desktop-portal の設定のディレクトリのどれにも `kokewm-portals.conf` がなければ `$XDG_CONFIG_HOME/xdg-desktop-portal/kokewm-portals.conf`（`XDG_CONFIG_HOME` が絶対パスのとき。ないか相対パスなら `~/.config/xdg-desktop-portal/kokewm-portals.conf`）にコピー（既存ファイルは上書きしません。開発用の `XDG_DESKTOP_PORTAL_DIR` は見ません）

#### 2. GDM に登録（初回のみ）

インストーラの最後に表示される `sudo install` コマンド（`To list kokeWM (dev) in GDM, type once:` の後の行）を 1 回だけ実行します（`~` はインストーラが表示する絶対パスのとおりに）。

```sh
sudo install -D -m 644 ~/.local/opt/kokewm/share/wayland-sessions/kokewm-dev.desktop /usr/local/share/wayland-sessions/kokewm-dev.desktop
```

`Exec` は `~/.local/opt/kokewm/current/bin/kokewm-session` を指すため、以降のアップデートやロールバック時に再実行する必要はありません。`/usr/share/wayland-sessions/kokewm.desktop` はパッケージ（`scripts/system-install.sh`）の項目「kokeWM」の場所です。前のインストーラでそこへ写した項目は、インストーラが表示する行のとおりに移します（[docs/daily-use.md](docs/daily-use.md) の「パッケージと並べる」）。

#### 3. ログイン

ログアウトし、GDM のログイン画面の歯車メニューから **kokeWM (dev)** を選んでログインします。

初回起動時に以下が自動作成されるため、最低限の起動に手動設定は不要です。

- `~/.config/kokewm/config.toml`（既定値コメント付きの雛形）
- `~/.config/kokewm/policy/`（既定の C# ポリシー）
- `~/.config/kokewm/outputs.toml`（接続中モニタの既定構成）
- セッション環境変数の systemd / D-Bus へのインポートと `graphical-session.target` の起動（TTY / GDM セッションでは既定で有効）

#### アップデート・ロールバック・ネスト起動

```sh
# 特定のコミットやブランチをインストール（省略時は HEAD）
scripts/install-session.sh --commit <rev>

# キャッシュ済みの依存だけで完全オフラインビルド
scripts/install-session.sh --offline

# 変更せずに実行内容だけ確認
scripts/install-session.sh --dry-run

# インストール済みバージョンの確認 / 前のバージョンへ戻す
scripts/install-session.sh --list
scripts/install-session.sh --rollback

# 既存の Wayland セッション内で、インストール済みの版をネスト起動（動作確認向け）
~/.local/opt/kokewm/current/bin/kokewm --backend nested \
  --data-dir ~/.local/opt/kokewm/current/share/kokewm --lib-dir ~/.local/opt/kokewm/current/lib/kokewm
```

ネスト起動は通常の設定（`~/.config/kokewm/`）を読み、ログは端末の標準エラーに出ます。ネストでは既定でセッション環境変数をインポートしません（ホストのセッションを変えません）。`--data-dir` と `--lib-dir` は既定の設定の雛形とポリシーのホストの場所で、GDM の起動役（`kokewm-session`）も同じものを渡しています。

## パッケージを作る人へ（`/usr` へのインストール）

パッケージ（PKGBUILD など）は `scripts/system-install.sh` の 3 つの段で kokeWM を `/usr` に入れます（詳しくはスクリプトの先頭のコメントと、[docs/daily-use.md](docs/daily-use.md) の「パッケージと並べる」）。

```sh
# prepare(): Cargo.lock の crate と、C# のポリシーのホストの NuGet パッケージを取得（ネットが要る）
scripts/system-install.sh fetch
# build(): オフラインでビルドし、ライセンスの表示の束を作る（ビルド ID は必須）
KOKEWM_BUILD_ID="$pkgver-$pkgrel" scripts/system-install.sh build
# package(): DESTDIR/usr に入れる（DESTDIR は絶対パスで、まだ usr のないもの）
scripts/system-install.sh install "$pkgdir" "$pkgname"
```

- C# ポリシーホストは .NET 11 ランタイムを使います。ポリシーのコンパイルには .NET 11 の targeting pack を推奨します。なければ実行中のランタイムのアセンブリを参照します。
- 入るもの: `/usr/bin/kokewm`、`/usr/bin/kokectl`、`/usr/bin/kokewm-session`、`/usr/share/kokewm/skel`、`/usr/lib/kokewm/policy`、`/usr/share/xdg-desktop-portal/kokewm-portals.conf`、kokectl の man と補完。
- ライセンスの表示の束（kokeWM 自身のライセンスの文と、組み込む crate、NuGet パッケージ、Rust の標準ライブラリなどの表示）は `/usr/share/licenses/<LICENSE_NAME>/` に入ります（`install` の 2 つ目の引数。既定は `kokewm`、PKGBUILD は `$pkgname` を渡します）。束は kokeWM 自身の GPL-3.0-or-later の本文（`COPYING`）を持ちません（Arch では `licenses` パッケージが `/usr/share/licenses/spdx/GPL-3.0-or-later.txt` を持ちます）。同梱するライセンスは、ビルド時に生成される `target/system/licenses/license-symbols.txt` と `license-expressions.txt` で確認できます。AUR の `kokewm-git` では `license=()` に `GPL-3.0-or-later` と `MIT` を記載しています。GPLv3 第 7 条の追加の許可と、KDE の server decoration プロトコル（`LGPL-2.1-or-later`）を含む第三者のライセンス表示も同梱します。
- セッションの項目: GDM の `/usr/share/wayland-sessions/kokewm.desktop`（一覧の名は「kokeWM」、`Exec` は `/usr/bin/kokewm-session`）。上の `scripts/install-session.sh` の開発版（「kokeWM (dev)」）と並べられます。

## 基本操作（既定のキーバインド）

`Mod` は TTY / GDM セッションでは `Super` です。

| 操作 | キー |
|---|---|
| セッション終了（GDM へ戻る） | `Mod+Shift+E`（2 秒以内に 2 回） |
| 端末（`alacritty`） | `Mod+Return` |
| アプリランチャー（`wofi`） | `Mod+R` / `Mod+Shift+Return` |
| ファイルマネージャ（`dolphin`） | `Mod+F` |
| 画面ロック（`swaylock`） | `Mod+Shift+Escape` |
| ウィンドウを閉じる | `Mod+Q` / `Alt+F4` |
| 最大化 / 元に戻す / 左右半分 | `Mod+Up` / `Mod+Down` / `Mod+Left` / `Mod+Right` |
| グリッド配置 | `Mod+テンキー 0–9` |
| フルスクリーン切替 | `Alt+Mod+F` |
| ワークスペース切替（4×3） | `Ctrl+Mod+矢印` |
| ウィンドウを別ワークスペースへ移動 | `Ctrl+Shift+Mod+矢印` |
| ウィンドウ切替（Switcher / Fast Switcher） | `Alt+Tab` / `Alt+Escape` |
| Expo（ワークスペース一覧・ドラッグ移動） | `Mod+E` |
| Cube（ワークスペース回転） | `Alt+Ctrl+左ドラッグ` |
| 画面ズーム | `Super+マウスホイール` |
| 魚眼ズーム | `Ctrl+Super+F` |
| ウィンドウ回転リセット | `Ctrl+Super+R` |

## 設定と運用

- **設定ファイル**: `$XDG_CONFIG_HOME/kokewm/`（既定 `~/.config/kokewm/`）
  - `config.toml`: 入力、キーバインド、自動起動、アニメーション、VRR、キャプチャなどの設定。保存すると自動リロードされます。構文確認は `kokewm --check-config`。
  - `outputs.toml`: モニタの解像度・リフレッシュレート・スケール・配置・HDR・VRR。`kokectl output ... --save` で保存できます。
  - `policy/`: 自分の C# ポリシー。`.cs` を保存すると自動で再コンパイル・切り替えされます。
- **操作 CLI**: セッション内では同じビルドの `kokectl` に `PATH` が通っています（`kokectl help`、man ページは [data/man/kokectl.1](data/man/kokectl.1)、シェル補完は [data/completions/](data/completions/)）。
- **ログ**: `~/.local/state/kokewm/logs/latest.log`（直近 10 セッションを保持）。
- **状態・キャッシュ**: `~/.local/state/kokewm/`、`~/.cache/kokewm/`。

## ドキュメント

ドキュメントは日本語で書かれています。文書が引く `target/` の下の記録と、作業のメモ `handoff.md` は作者の手元のもので、このリポジトリには入っていません。このリポジトリの履歴は公開の時点から始まり、それより前の履歴は含みません。文書が引く kokeWM のコミットの hash のうち公開より前のものは、その前の履歴のものです。kokeWM の開発には AI のコーディング支援（Claude Code と Codex）を使っており、`docs/design/` にはそれらによるレビューや作業の記録も含まれます。

- [docs/daily-use.md](docs/daily-use.md) — 普段使いの運用、トラブルシューティング、他 GPU 環境での利用、詳細機能
- [docs/writing-shaders.md](docs/writing-shaders.md) — ポリシー用カスタムシェーダの書き方
- [docs/examples/waybar-capture-indicator.md](docs/examples/waybar-capture-indicator.md) — Waybar 連携の例
- [docs/architecture.md](docs/architecture.md) — 実装アーキテクチャ
- [docs/adr/](docs/adr/) — 設計判断記録（ADR）
- [docs/design/](docs/design/) — 各マイルストーンの計画と判断ログ

## 開発・テスト

開発時の品質チェック用スクリプトはすべてオフラインで動作し、`scripts/capped.sh` のメモリ制限下で実行されます。

- `scripts/check.sh` — GPU 不要のチェック（workspace テスト、`cargo fmt --check`、`cargo clippy -D warnings`、依存・ライセンス・SPDX・パッチ整合性・shellcheck）
- `scripts/check-cs.sh` — C# ポリシーソリューションのチェック（wire コード検証、オフラインビルド、テスト、適合性テスト）
- `scripts/check-gpu.sh` — GPU テストおよび e2e テスト（headless sway 上のネスト実行を含む）
- `scripts/nested-run.sh` — 開発用のネスト実行（Vulkan validation、テストクライアント付き）。`scripts/tty-run.sh` のヘッダの手順で TTY 用の被験体（`target/tty-subject/`）をビルドした後に使います

検査の前に用意するもの:

- **道具**: `scripts/check.sh` は `protoc`、`jq`、`python3`、`patch`、`shellcheck` を使い、その試験は自分の `dbus-daemon` と `pipewire` を起こします。検査スクリプトが `tomllib` を使うため `python3` は 3.11 以上にし、Rust のツールチェーンには `rustfmt` と `clippy` も入れておきます。`scripts/check-cs.sh` は `protoc` 36.x を求めます。`scripts/check-gpu.sh` は `cargo-nextest`、headless の `sway` と Intel の Vulkan ドライバを使います。e2e の試験はほかにも `foot`、`gtk4-demo`、`grim`、`swaybg`、`xwayland-satellite`、`fcitx5-skk` と SKK の辞書などを使い、足りないものがあると落ちます。事前に確かめる試験は足りない名前を出しますが、確かめずに時間切れで落ちるものもあります。
- **C# のホスト**: `scripts/check-gpu.sh` の e2e は、`scripts/check-cs.sh` がビルドした既定のポリシーホスト（`Koke.Policy.Default`）とポリシー用ランチャー（`Koke.Policy.Launcher`）を動かすので、同じチェックアウトで先に `scripts/check-cs.sh` を実行しておきます。
- **先に取っておくもの**: 検査はネットにつながず、手元の cache だけで動きます。`scripts/install-session.sh` が取るのは、kokewm と kokectl のビルドと、ポリシーのホスト（`Koke.Policy.Launcher`）の restore のためのものです。検査の試験はそのほかの crate と NuGet パッケージも使うので、先に一度ネットにつないで、`Cargo.lock` の crate（試験だけが使うものも）と、試験のプロジェクトを含む C# のソリューション（`policy/Koke.Policy.slnx`）全体の NuGet パッケージを手元の cache に取っておきます。
- **チェックアウトのパス**: `scripts/check.sh` の試験は、チェックアウトの下の `target/` に unix ソケットを作ります。ソケットのパスの上限は 107 バイトで、試験がチェックアウトの絶対パス（シンボリックリンクを解いたもの）に足す部分は 64 バイトなので、チェックアウトの絶対パスは 43 バイト以下にします。
- **full と s9 の段**: `scripts/check-gpu.sh` の `--tier full` と `--tier s9` は、公開より前の履歴のコミットから前の段の kokeWM をビルドするので、このリポジトリでは動きません。その履歴がある場合も、旧版のビルドと実行には当時の `policy/global.json` が指定する .NET 10 SDK と対応するランタイム、targeting pack が別途必要です。

## ライセンス

kokeWM 本体は **GPL-3.0-or-later**（[COPYING](COPYING)）です。ただし、ポリシーを書く側は **MIT**（[LICENSES/MIT.txt](LICENSES/MIT.txt)、Copyright (c) 2026 sim1222）です。対象は、ポリシーの SDK（`policy/Koke.Policy.Sdk/`。シェーダの ABI の header `koke/*.glsl` を含む）、Wire（`policy/Koke.Policy.Wire/`）、既定のパッケージ（`policy/Koke.Policy.Defaults/`）、Translate（`policy/Koke.Policy.Translate/`）、契約の `.proto` とそのデータ（`proto/`）、skel（`data/skel/`）、シェーダの見本（`policy/Koke.Policy.Tests/Shaders/Samples/`）、UI の見本（`policy/samples/`）、KIR1 の命令表（`crates/koke-ir/data/kir1-ops.txt`）です。この著作権の表記は kokeWM の MIT の側のもので、`third_party/` の写しはそれぞれの LICENSE に従います。MIT の側への変更は MIT で受け付けます。文書（`docs/`）は GPL-3.0-or-later ですが、`docs/writing-shaders.md` と `docs/daily-use.md` のポリシーとシェーダのコードの例と、`docs/examples/` の設定とコードは MIT で使えます。`docs/research/evidence/` にある上流の写し（プロトコルの XML など）は、それぞれの写しの表記のままです。

kokeWM 本体の GPL-3.0-or-later には、GPLv3 の第 7 条の追加の許可を 1 つ付けています（[LICENSES/kokeWM-policy-exception.txt](LICENSES/kokeWM-policy-exception.txt)）。上の MIT の側のうち、SDK（`koke/*.glsl` を含む）、Wire、既定のパッケージ、Translate、契約（`proto/`）と KIR1 の命令表だけを通して kokeWM とやりとりするポリシー（C# のソース）とシェーダは、kokeWM のポリシーのホスト、コンパイラ、ランチャーと合成器が組み、読み込み、リンクし、動かし、描いても、好きな条件で配れます。kokeWM と一緒に配るときも好きな条件で配れ、そのときは kokeWM 自身を GPL-3.0-or-later とこの許可のまま配ります。許可は kokeWM の GPL のコードを変えたものと、そのコードから取ったコードには及びません。条件はそのファイルの英語の文のとおりです。許可はそのファイルにだけ書き、各ファイルの SPDX タグは変えていません。

`docs/research/evidence/` の下を除き、各ソースファイルに SPDX タグを付与し、コメントの書けない JSON、生成したコード 2 つと `third_party/` の写しは [REUSE.toml](REUSE.toml) で管理しています（`scripts/check-spdx.sh` で検証。各ファイルのライセンスがその場所のもの（MIT の側は MIT、ほかは GPL-3.0-or-later）であることと、`LICENSES/` の 2 つの文があることも見ます。`third_party/` については、REUSE.toml の注釈の glob がファイルに当たることだけを見ます）。

`third_party/` には、kokeWM が patch を当てて使っている上流の crate の写しを置いています（一覧は [third_party/README.md](third_party/README.md)）。どれも上流と同じ **MIT** ライセンスで、kokeWM が当てた変更（各 `kokewm.patch`）も MIT です。`third_party/` への変更は MIT で受け付けます。

- [third_party/smithay/](third_party/smithay/README.md)（[LICENSE.txt](third_party/smithay/LICENSE.txt)）
- [third_party/drm-ffi/](third_party/drm-ffi/README.md)（[LICENSE](third_party/drm-ffi/LICENSE)）
- [third_party/wayland-backend/](third_party/wayland-backend/README.md)（[LICENSE.txt](third_party/wayland-backend/LICENSE.txt)）

本体のうち次のファイルは、他のプロジェクトから移植したコードを含みます。その部分は元のライセンスのままで、SPDX タグに併記し、元の著作権表示と許諾の全文をファイルの先頭に残しています。

- MIT: `crates/koke-gpu/src/format.rs`（wlroots）、`crates/kokewm-core/src/app/xwayland/sockets.rs`（Smithay）
- HPND-sell-variant: `crates/koke-anim/src/wobbly.rs`、`policy/Koke.Policy.Defaults/Wobbly.cs`（Compiz の wobbly。`wobbly.rs` は `GPL-3.0-or-later AND HPND-sell-variant`、`Wobbly.cs` は `MIT AND HPND-sell-variant`）
