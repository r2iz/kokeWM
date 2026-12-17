<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-001 ライセンスとコードの出所

承認済み。2026-09-29 に基本方針を承認。2026-10-09 に移植元と生成物の表記を、2026-10-10 に出所の確認方法と SPDX の検査範囲を確定した。ポリシー開発用ファイルの MIT 化は 2026-12-10 の決定で、GPLv3 §7 の追加許可は 2026-12-13 に最終文面を承認した。J-12537、J-12547〜J-12553、J-12680 に対応する。

## 決定

### 1. 本体には GPL-3.0-or-later、ポリシー開発用ファイルには MIT を適用する

Rust ワークスペースの各 crate は [Cargo.toml](../../Cargo.toml) の `license` を継承する。Rust の生成コード、C# の Host、Compiler、Launcher、Default も本体に含む。ライセンス全文は [COPYING](../../COPYING) にある。

[MIT](../../LICENSES/MIT.txt) を適用する範囲は次のとおり。著作権表示は `Copyright (c) 2026 sim1222`。同梱した第三者のコードにはそれぞれの著作権表示を残す。

| 対象 | 含めるもの |
|---|---|
| `policy/Koke.Policy.Sdk/` | シェーダー ABI のヘッダー `Shaders/glsl/{plane,mesh,ui_fill}.glsl` |
| `policy/Koke.Policy.Wire/` | protoc が生成する `Generated/Policy.g.cs` |
| `policy/Koke.Policy.Defaults/` | デフォルトパッケージ。`Wobbly.cs` には決定 3 も適用する。 |
| `policy/Koke.Policy.Translate/` | ポリシーにコードを組み込むソースジェネレーター |
| `proto/` | 契約、適合テスト、通信テストのデータ、凍結済みの記述子 |
| `data/skel/` | ユーザー設定のテンプレート。既存のユーザーファイルのタグは更新しない。 |
| `policy/samples/`、`policy/Koke.Policy.Tests/Shaders/Samples/` | UI とシェーダーのサンプル各 4 件。その他のポリシーテストは GPL の対象。 |
| `crates/koke-ir/data/kir1-ops.txt` | SDK の DLL に埋め込む命令表。Rust の実装は GPL の対象。 |

Translate と命令表は、SDK やユーザーのポリシーに取り込まれるため MIT の範囲に含める。名前の似た `Koke.Policy.Default` は実行ファイル、`Koke.Policy.Defaults` は再利用可能なパッケージで、ライセンスが異なる。

#### GPLv3 §7 の追加許可

適用条件は [LICENSES/kokeWM-policy-exception.txt](../../LICENSES/kokeWM-policy-exception.txt) の英文に従う。対象は次の 2 種類で、いずれも kokeWM とのやりとりが MIT 版 SDK、シェーダー ABI ヘッダー、Wire、Defaults、Translate、`proto/`、KIR1 命令表に限られるもの。

- kokeWM のコンパイラでビルドし、ポリシーホストで実行する C# ソース
- コンポジタが検証し、読み込んで描画するシェーダー

本体がこれらをコンパイル、ロード、リンク、実行、描画しても、対象のポリシーやシェーダーは任意の条件で配布できる。同梱配布では kokeWM 本体をこの追加許可付きの GPL-3.0-or-later で配布する。

この許可は GPL 対象コードの改変には適用せず、そこから取り出したコードにも新たな許可を与えない。複製から追加許可を削除してもよい。改変版へ許可を拡張するかどうかは任意。ファイルの SPDX タグに `WITH` は追加しない。

### 2. GPL プロジェクトは設計の参考に限る

niri、pinnacle、xdg-desktop-portal-cosmic、cosmic-comp、jay などの設計は参照できる。ライセンス上取り込める場合でも、ソース断片、シェーダー、D-Bus XML は取り込まず、アルゴリズムも逐語的には移植しない。設計を理解したうえで独自に実装する。

### 3. 移植元のライセンスと出典をファイルごとに残す

移植元は GPL-3.0-or-later と両立し、決定 2 に抵触しないものに限る。Smithay と wlroots は MIT、gamescope は BSD-2-Clause。個別ファイルに別の許諾があれば、そちらの条件も確認する。

| 移植先 | 出典と SPDX |
|---|---|
| [format.rs](../../crates/koke-gpu/src/format.rs) | wlroots の `render/vulkan/pixel_format.c`。`GPL-3.0-or-later AND MIT` |
| [sockets.rs](../../crates/kokewm-core/src/app/xwayland/sockets.rs) | Smithay の `src/xwayland/x11_sockets.rs`。`GPL-3.0-or-later AND MIT` |
| [wobbly.rs](../../crates/koke-anim/src/wobbly.rs) | Wayfire の `plugins/wobbly/wobbly.c`、リビジョン `4c34a7bf`。`GPL-3.0-or-later AND HPND-sell-variant` |
| [Wobbly.cs](../../policy/Koke.Policy.Defaults/Wobbly.cs) | 同じ Compiz 由来のばねモデル。`MIT AND HPND-sell-variant`。J-12549 |

ばねモデルには Novell と Scott Moreau の著作権表示、許諾、保証の否認、広告での名称利用に関する制限を残す。[テスト用フォント](../../crates/koke-text/tests/fonts/) は Noto Sans 2 種、Noto Sans CJK 2 種、Noto Color Emoji のサブセットを OFL-1.1 で収録する。製品には組み込まない。

#### Smithay の出所監査

[image_copy_capture](../../third_party/smithay/src/wayland/image_copy_capture/mod.rs) には GPL-3.0-only の cosmic-comp が出典として記載されている。Smithay の表示は MIT だが、元の権利者が MIT で再許諾した記録は確認できていない。導入コミット `1602f961` は DCO 導入前で、後に原作者が参加した履歴だけでは再許諾を確認できない。

公開 API の利用に限定し、下記の出自調査で挙げた cosmic-comp 由来の 3 か所からは移植しない。ローカルパッチは独自に書き、cosmic-comp のコードを持ち込まない。仮に当該部分が GPL-3.0-only のままなら、これを含むバイナリの配布条件が GPL-3.0 に限られる可能性がある。

Smithay の更新時にはコミット前に次の検索を実施し、新しい出典を確認する。新規 crate の `src` でも同様に調べる。マニフェストだけではファイルごとの出所を把握できないため。

     ```sh
     grep -rnE "([Bb]ased on [A-Za-z0-9_-]+'s|[Oo]riginal source|[Tt]aken from|[Ff]rom weston|[Pp]orted from|[Cc]opied from|[Aa]dapted from|GPL)" third_party/smithay/src third_party/smithay/build.rs
     ```

初回調査の比較対象は 7 行。cosmic-comp 由来の 2 行、Weston のコメント、xf86-input-libinput の関数、wlroots の定数、DMA-BUF と primary selection の説明文各 1 行。新たな該当箇所は更新と同時に記録する。

### 4. D-Bus の名前と型を仕様として参照する

Mutter 50.5 の ScreenCast、DisplayConfig、ServiceChannel は隔離したセッションで `gdbus introspect` を使って確認した。GNOME Shell 1:50.5 の Introspect と Screenshot はインストール済みの XML を参照した。

[koke-dbus](../../crates/koke-dbus/src/mutter/) の定義とコメントは独自に書く。XML や introspection の出力、機械的に転記した一覧はコミットしない。テストは xdp-gnome 50.0 が実際に送った呼び出しの名前、引数の型、順序を基準にする。既存の `8bab43e` の履歴は書き換えない。

## 表記と配布時のチェック

- [check-spdx.sh](../../scripts/check-spdx.sh) はソース先頭のコメントにあるすべての SPDX タグを確認する。MIT 対象では `MIT` または `MIT AND HPND-sell-variant` のみを認め、先頭以外のタグも拒否する。それ以外の自作ソースでは `GPL-3.0-or-later` 単独か `AND MIT` または `AND HPND-sell-variant` との組み合わせだけを認める。
- 生成した Rust と C# の通信コード、JSON、フォントなどは [REUSE.toml](../../REUSE.toml) に記載する。生成物は再生成して比較するため、手作業でタグを足さない。[third_party](../../third_party/README.md) の 3 crate とローカルパッチは MIT で管理し、元の表記を保持する。
- [check-deps.sh](../../scripts/check-deps.sh) は開発用と他プラットフォーム用を含む `Cargo.lock` 全体を検査する。`self_cell` は Apache-2.0、`r-efi` は MIT を選択する。MPL-2.0 は許可リスト外のため `taffy` の `parse` は無効にする。
- C# の Microsoft.CodeAnalysis.CSharp と Common は 5.9.0、Analyzers は 5.9.0-1.26328.17 で、いずれも MIT。配布時は Common と CSharp の `ThirdPartyNotices.rtf`、本体の GPL、追加許可、MIT、HPND と同梱ライブラリの表記を含める。

## Smithay 24647fc8 の出自調査（2026-12-11）

公開の前のライセンスの監査(2026-12-11、main の c66948df。記録は git の外の `target/license-audit/report.md`、計画は同じディレクトリの `plan.md`)の指摘のうち、文書と注釈の直しを入れた(ユーザーが承認した直し)。cosmic-comp の件の書き方は、計画の Codex の見直し(同じディレクトリの `codex-plan-review-final.txt`)で改めた: MIT で出し直されたと確かめたようには書かない。決定は変えない。

1. **出自の表(24647fc8 と kokeWM の patch 1–23)**: 4 の 2 つの走査(ソースのコメントの grep とコミットの本文)の当たりのうち、地の文でないもの。kokeWM のビルドに入るかは、kokewm-core が付ける Smithay の features(`wayland_frontend`、`desktop`、`backend_drm`、`backend_gbm`、`backend_session_libseat`、`backend_libinput`、`backend_udev`)と cfg で見た。元のライセンスは、ことわりのない限り Arch のパッケージの metadata(`pacman -Qi`。2026-12-11 の機械の版)。

   | 場所 | 元 | 元のライセンス | 見つけ方 | kokeWM のビルドに入るか | kokeWM の patch | 扱い |
   |---|---|---|---|---|---|---|
   | `src/wayland/image_copy_capture/mod.rs:83`、`:85` | cosmic-comp の screencopy | GPL-3.0-only(上流の表示は MIT。決着していない。2) | ファイルのコメント、1602f961 の本文 | 入る(`wayland_frontend`)。ext-image-copy-capture に使う | 9–11 が直す | 追記 M3-0 の 2 の規則のまま |
   | `src/wayland/image_capture_source/mod.rs` | 同じ(1602f961 で `image_copy_capture` と一緒に入った) | 同じ | 1602f961 の本文だけ(ファイルにはない) | 入る(`wayland_frontend`)。キャプチャの源に使う | 直していない | 規則を広げた(3) |
   | popup unconstraining: `src/wayland/shell/xdg/mod.rs` の `PositionerState::get_unconstrained_geometry`、`compute_offsets`、anchor と gravity の反転 4 つ、`src/desktop/wayland/popup/manager.rs` の `get_popup_toplevel_coords` | cosmic-comp のコード(「Loosely based on code from cosmic-comp.」) | 同じ | e9b3d477(作者 Ivan Molodetskikh、2023-12-19)の本文だけ | 入る(`wayland_frontend`、`desktop`)。kokeWM の popup の置き場が `get_unconstrained_geometry` と `get_popup_toplevel_coords` を呼ぶ | 22 が `get_unconstrained_geometry` と `compute_offsets` を 64 ビットの計算に直す。`manager.rs` は直していない | 規則を広げた(3) |
   | `src/utils/user_data.rs:226`、`:227`(`UserDataMap` の中の lock-free の list、`mod list`) | Diggsey/lockless(Copyright © Diggory Blake) | MIT(ファイルの中の記載。lockless の LICENSE はネットなしでは見ていない) | ファイルのコメント | 入る(無条件。`utils` は features によらない) | 直していない | `REUSE.toml` の注釈に Diggory Blake を足した(5)。バイナリと配る表記の束に入れるのは system-install の作業 |
   | `src/wayland/drm_syncobj/mod.rs:70`(`supports_syncobj_eventfd`) | 「Similar to test used in Mutter」 | GPL-2.0-or-later(mutter 51.2) | ファイルのコメント | 入る(`wayland_frontend` と `backend_drm`)。kokeWM の `app::explicit_sync` が呼ぶ | 直していない(この関数は patch の hunk の外) | 確かめ方(装置の fd を eventfd の代わりにも渡して syncobj の eventfd の ioctl を投げ、`NotFound` かで判じる)の言及と読む。写しだったとしても GPL-2.0-or-later は GPL-3.0 と組める |
   | `src/input/keyboard/mod.rs:1426`(`inject_text_keysyms` の doc の「(KWin-style)」) | KWin のやり方 | LGPL-2.0-or-later(kwin 6.8.3) | ファイルのコメント | 入る(`wayland_frontend` の impl)。kokeWM の `app::ime::virtual_keyboard` が呼ぶ | 直していない | 手法の名と読む(コードの出自は書いていない) |
   | `src/wayland/shm/pool.rs:346`(`siginfo_si_addr`) | 「shamelessly stolen from rustc's source」 | Apache-2.0 OR MIT(Rust の標準ライブラリ。toolchain の `share/doc/rust/COPYRIGHT-library.html`) | ファイルのコメント | 入る(`wayland_frontend`、Linux) | 直していない(23 は `shm/handlers.rs`) | GPL-3.0 と組める。記録だけ |
   | `src/wayland/shm/mod.rs:10` | 「heavily inspired from」libwayland の `wayland-shm.c` | MIT(wayland 1.26.0) | ファイルのコメント | 入る(`wayland_frontend`) | 直していない(23 は同じモジュールの `handlers.rs`) | 記録だけ |
   | `src/wayland/shell/wlr_layer/handlers.rs` の `set_exclusive_edge` | 「The validation here should now match the version in」KWin の `layershell_v1.cpp` | LGPL-2.0-or-later(kwin 6.8.3) | d743e1a3(作者 Ian Douglas Scott、2025-11-06)の本文だけ | 入る(`wayland_frontend`) | 23 は同じファイルの `set_size` を直す。`set_exclusive_edge` は直していない | 空の edge を「なし」として受ける振る舞いの一致と読む(差分は 2 行の分岐) |
   | `src/backend/libei/input.rs:152`、`:179` | Mutter の振る舞い(「Same as Mutter」、「Mutter seems to also use wheel」) | GPL-2.0-or-later(mutter 51.2) | ファイルのコメント | 入らない(`backend_libei` の下だけ。`src/backend/mod.rs:108-109`) | — | 振る舞いの言及 |
   | `src/backend/x11/window_inner.rs:101`、`:103` | KWin の振る舞い | LGPL-2.0-or-later(kwin 6.8.3) | ファイルのコメント | 入らない(`backend_x11` の下だけ) | — | 振る舞いの言及 |

   - 追記 M3-0 の 2 の表の 7 行(`image_copy_capture` の 2 行、`gbm.rs:79`、`input/mod.rs:858`、`selection.rs:30`、地の文の 2 行)は、24647fc8 と patch 1–23 の写しでも、元の式で同じ行番号で当たる。4 の広げた式はそれを含めて 50 行に当たり、上の表と追記 M3-0 の 2 の表に載せたもののほかの 34 行は地の文(「based on」や「similar to」の普通の意味、「desktop-style」、「loosely resembling」など)。
   - コミットの本文の走査(4 の 2 つ目。24647fc8 までの全部の履歴)は 43 のコミットに当たった。コードの出自を書くのは 1602f961 と e9b3d477 だけで、振る舞いを合わせたと書く d743e1a3 を表に入れた。ほかは不具合の報告へのリンク、ほかの合成器(cosmic-comp、niri、wlroots、weston、Mutter、KWin、i3)の振る舞いとの比べ、普通の意味の「based on」(09e589b2、64ac253e、79293c4c など)。0753341c(`DrmSyncPoint::import_sync_file` を libdrm、gamescope、wlroots の手順に合わせた。patch 1 が直す `sync_point.rs` のもの)、a89fa58f(`SealedFile` の代わりの道を wlroots に合わせた)も振る舞いで、どれも GPL と組める許諾の作品。

2. **cosmic-comp に基づくとされる 3 か所の読み**(追記 M3-0 の 1 を 3 か所に広げる)
   - 上流の Smithay は木の全体を MIT と表示する(`LICENSE.txt`、`Cargo.toml` の `license`)。出自の記録(1 の表のファイルのコメントとコミットの本文)は、`image_copy_capture`、`image_capture_source`、popup unconstraining の 3 か所を cosmic-comp(GPL-3.0-only。背景)に基づくとする。cosmic-comp の権利者がこのコードを MIT で出し直した記録は見ていない(ネットは使っていない)。MIT の表示が成り立つかは決着していない。追記 M3-0 の 1 の推論(元の作者の 1 人が Smithay の中で MIT のまま直し続けた)は `image_copy_capture` についてのもので、e9b3d477 の元のコードの作者は本文からはわからない。
   - 組み合わせの検討(推論で、法的な意見ではない): GPL-3.0-only のままの部分だったとしても、kokeWM のソースは GPL-3.0-or-later のままで、Smithay を含めて配るバイナリは GPL-3.0 の条件で配ることになる(GPL-3.0-or-later と GPL-3.0-only は GPL-3.0 で組める)。kokeWM はいつも GPL-3.0 の条件で配るので、配り方は変わらない(追記 M3-0 の 1 の最後の項と同じ読み)。影響を受けうるのは `third_party/smithay` を MIT として取り出して使う人で、`third_party/README.md` に但し書きを書いた。
   - kokeWM の変更: patch 9–11 は `image_copy_capture` を、22 は popup unconstraining の `get_unconstrained_geometry` と `compute_offsets` を変える。どれも自前の直しで、cosmic-comp のコードは持ち込んでいない(監査の PP-F2、PP-F3)。`image_capture_source` と `get_popup_toplevel_coords` は変えていない。kokeWM が書いた行は Copyright (c) 2026 sim1222 の MIT で出す。直したファイルや関数が GPL-3.0-only の部分だった場合(推論で、法的な意見ではない)、直した後の `image_copy_capture/mod.rs` と 2 つの関数の全体は、上流のその部分と同じ扱いになる。`kokewm.patch` の patch 9–11 と 22 の hunk も、上流のコードを文脈の行と消す行に持つので同じで、`third_party/README.md` の但し書きはこれらの hunk にも当たる(`REUSE.toml` は `smithay/kokewm.patch` の全体を MIT とする)。

3. **出自の監査の規則を広げる**(追記 M3-0 の 2 の 1 つ目と 2 つ目の項): 「出自に GPL の作品を挙げるファイル」は、ファイルのコメントで挙げるものに加え、上流のコミットの本文で挙げるものも含む。24647fc8 では `image_copy_capture/mod.rs`、`image_capture_source/mod.rs` と、e9b3d477 が足した popup unconstraining の関数(1 の表)。そこからは決定 3 の移植もせず、`kokewm.patch` で直すときは自分で書いた直しだけにし、cosmic-comp のコードを持ち込まない(patch 22 はこの形)。

4. **手順**(追記 M3-0 の 2 の grep を置き換える): Smithay の rev を上げるたびに(`third_party/smithay/README.md` の上げ方の 8)、上げのコミットの前に次の 2 つを回し、1 の表と追記 M3-0 の 2 の表と比べる。新しい当たりは、上げのコミットでこの ADR に追記し、ADR-002 の上げの追記にも書く。

   ```sh
   grep -rnE "([Bb]ased on|[Ll]oosely|[Oo]riginal source|[Tt]aken from|[Ff]rom weston|[Pp]orted from|[Cc]opied from|[Aa]dapted from|[Dd]erived from|[Ee]xtracted from|[Ss]tolen|[Ii]nspired|[Ss]imilar to|-style|KWin|[Mm]utter|[Cc]osmic|niri|GPL)" third_party/smithay/src third_party/smithay/build.rs
   git -C target/smithay-upstream log -i -E --grep='based on|loosely|ported from|copied from|adapted from|derived from|extracted from|taken from|stolen|inspired|cosmic|niri|mutter|kwin|weston|wlroots|GPL' --format='%h %an | %s' <古い rev>..<新しい rev> -- src build.rs Cargo.toml
   ```

   - 1 つ目は元の式より広い(lockless の「extracted from」、rustc の「stolen from」、wayland-shm の「inspired from」、Mutter と KWin の名を拾う)。地の文も多く当たるので、前の当たりと比べて増えた行を読む。
   - 2 つ目は、コミットの本文だけに書かれた出自(1602f961 の `image_capture_source`、e9b3d477)を拾う。当たったコミットは本文の当たった行を読む(`git show -s --format=%B`)。この追記の回は、24647fc8 までの全部の履歴に回した(古い rev を付けずに)。範囲は写す範囲のうちコードを持つ `src`、`build.rs`、`Cargo.toml`。
   - 新しい crate を足すとき(追記 M3-0 の 2 の最後の項)も、1 つ目の式をその crate の `src` に当てる。drm-ffi(0.9.1)と wayland-backend(0.3.17)の写しの `src` には、この日に 1 つ目の式で当たりはなかった。この 2 つの上流の履歴は手元にないので、コミットの本文の走査はしていない(ネットが要る。10)。

5. **`REUSE.toml`、`third_party/README.md`**(追記「公開の前の third_party の表記」の 1 と 2 を直す)
   - `REUSE.toml`: crate ごとの広い注釈の後に、狭い注釈を置いた(REUSE 3.3 では、ファイルに当たる注釈のうち最後のものが使われる)。各 `kokewm.patch` には上流の著作権の行と `2026 sim1222`(drm-ffi は `2026 sim1222` だけ)、drm-ffi の patch が足す `src/fake_kernel.rs` と `src/tests.rs` には `2026 sim1222`、Smithay の `src/utils/user_data.rs` には Smithay の行と Diggory Blake(`precedence = "aggregate"`。ファイルの中に Diggory Blake の著作権の行があり、既定の `closest` ではファイルの中の行だけが使われるので。`reuse` の道具はこの機械になく、確かめていない)、`third_party/` の README には `2026 sim1222`。どれも MIT。
   - kokeWM の patch が変えた写しのファイル(Smithay の 30、drm-ffi の 4、wayland-backend の 2)には、注釈を足していない(上流の行だけ。drm-ffi は行なし)。そこにある kokeWM の変更の著作権者は、`third_party/README.md` と各 `kokewm.patch` で読める。
   - フォントの注釈を、Latin の 2 つ(2022 The Noto Project Authors)、CJK の 2 つ(2014-2021 Adobe)、Emoji(2022 Google Inc.)、`OFL.txt`(OFL-1.1 だけで、著作権の行はない。`OFL.txt` 自身にもない)に分けた。前は Latin と CJK の 4 つの subset と `OFL.txt` に、2 つの行をまとめて付けていた(Emoji は後の注釈の Google の行だけで、今と同じ)。行は各フォントの name の表の ID 0(著作権)から写した。
   - `docs/research/evidence/m5b-cm/` の 2 つの XML と `COPYING.wayland-protocols` に、ファイルの中の著作権の行(XML は `<copyright>` の頭、`COPYING` は頭の 8 行)の MIT の注釈を、1 つずつ足した。`appendix.md` は頭に自分の SPDX を持つ。
   - 試験: e2e の crate の `spdx_tags` に、本物の `REUSE.toml` を読み、表のファイルに当たる最後の注釈の著作権の行とライセンスを比べる試験と、REUSE の glob(`*` はディレクトリの中、`**` はまたぐ)の試験を足した(`toml` を kokewm の dev-dependency に足した。workspace の依存で、ロックは kokewm の依存の 1 行だけ変わる)。表の試験の赤は、`REUSE.toml` を直す前の木で見た。`check-spdx.sh` は変えていない(最後に当たる注釈は見ない)。(2026-12-12、公開の前の Codex の見直しの 14 と 17)表の試験は、当たる注釈の `precedence` も比べる: `user_data.rs` のものは `aggregate`、ほかの行のものは持たない(鍵を留めるだけで、`closest` で何が起きるかは模さない。`precedence` の行を消した `REUSE.toml` で赤を見た)。`REUSE.toml` の glob の `**` は、glob の全部か最後の一区切り(`…/**`)に限る試験を足した。`check-spdx.sh` と試験の glob は文字の読み(`**` は `/` も含めた任意の文字)で揃っていて、この 2 つの形ではディレクトリの読み(`**/` は 0 個以上のディレクトリ)と同じファイルに当たるが、`a/**/b` が `a/b` に当たるかなどほかの形で REUSE 3.3 がどちらの読みかは手元で決められない(仕様も `reuse` の道具もない)。それでほかの形が入れば落ち、決めるときに `check-spdx.sh` と試験を一緒に改める(ほかの形の glob を足した `REUSE.toml` で赤を見た)。
   - `third_party/README.md` のライセンスの節: drm-ffi の `LICENSE` に著作権の行がないこと、`user_data.rs` の lockless の表示、kokeWM の変更の著作権者(Copyright (c) 2026 sim1222、MIT)、2 の但し書きを書いた。

6. **interface の事実**: kernel の uapi の値(ioctl の番号、構造体の配置)と、Wayland のコアの protocol の値(opcode、enum、誤りの番号)を持つコード(Smithay、drm-ffi と drm-sys、wayland-backend)は、interface の事実として扱い、出自の表に載せない(監査の UC-M3)。

7. **履歴に残るもの**
   - `crates/koke-gpu/src/format.rs` の、wlroots の表記を足す前の 4 つの版(8bd60cd1、e6d23c09、ce5a140d、8b2ea4e6。wlroots から移したと書くが、wlroots の表記はない)は、公開する履歴に残る。履歴は書き換えない(表記は b357d021 で足した。追記「M2 の完了でのユーザーの決定」の 1)。(2026-12-15 の注: 公開する履歴は、公開のときの木から新しく始める(2026-12-13 のユーザーの決め)ので、この 4 つの版は公開する履歴に入らない。公開より前の履歴は、公開するリポジトリに入れない)
   - 追記 M3-0 の 1 の `image_copy_capture` の履歴の列挙に抜けていた、928d4a9 までのコミット: b0c68d2e と 30beb47b(作者 lamco-office、committer Christian Meissl、2026-02-03)、59b5dcc7(作者 Christian Meissl、committer Victoria Brekenfeld。doc コメントだけの直し)、22571baa(作者 Patrick Gaskin、committer Ivan Molodetskikh。client の getter)。読みは変わらない。`image_capture_source/mod.rs` には、928d4a9 の後に触れたコミットはない。

8. **wayland-backend**: 追記 M3-0 の 4 の写しの木の規則(`check-deps.sh` が写しの manifest の `license` を読み、MIT)は、2026-11-24 に足した `third_party/wayland-backend`(ADR-002 の追記「wayland-backend の写しと patch」。manifest は `license = "MIT"`)にも当たる。

9. **小さな直し**: `crates/kokewm-core/src/app/overview/switcher.rs` の doc の「Wayfire's code is GPL」を MIT に直した(Wayfire のリポジトリは MIT。ユーザーの手元の写しの `LICENSE`。wobbly の Compiz の表記は追記 M4 の N2 のとおり別)。`docs/research/evidence/gatcheck/README.md` に、モックの trait の宣言が Smithay 928d4a9b(MIT)の宣言を縮めて写したものだと書いた。`scripts/check.sh` の写しの patch の確かめのコメントを、hunk が逆に当たることだけを見る、と直した。ルートの `README.md` のライセンスの節に 2 つの文を足した(`check-spdx.sh` が `third_party/` について見るのは注釈の glob が当たることだけ。`docs/research/evidence/` の上流の写しはそれぞれの表記のまま)。

10. **開いたこと**(ネットが要る。監査の gaps): cosmic-comp の権利者が 3 か所を MIT で出すことに同意したか(Smithay の #1900 と、1602f961 と e9b3d477 の PR)、lockless の LICENSE、drm-rs と wayland-rs のコミットの本文の走査。同意が確かめられれば、`third_party/README.md` の但し書きを改める。
