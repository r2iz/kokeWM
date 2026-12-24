# data/licenses

パッケージの notices bundle（`usr/share/licenses/<name>/`）に入れる表示のうち、リポジトリが持つものです。bundle は `scripts/license-bundle.sh` が組み、`scripts/system-install.sh build` が `target/system/licenses/` に置き、`install` がパッケージに入れます（[system-install-plan.md](../../docs/design/system-install-plan.md)）。

## kokewm/

kokeWM が移植したコードや、自分のファイルの中に持つコードの表示と、`LICENSES/` の kokeWM のライセンスの文と、パッケージが持つコードのうち crate のファイルが本文を持たないものの本文（`pipewire-spa.txt` と `kde-server-decoration.txt`）です。`INDEX.tsv` の 1 行が bundle の `kokewm/` の 1 ファイルで、タブで区切った 4 つの欄（bundle での名前、リポジトリの中の元、ライセンス、何の表示か）を持ちます。`#` で始まる行は注釈です。

- `wlroots.txt`: koke-gpu の `format.rs` の形式表（wlroots の `render/vulkan/pixel_format.c` から移植）。`format.rs` の頭の表示と同じです。
- `compiz-wobbly.txt`: koke-anim の `wobbly.rs` と policy の `Wobbly.cs` の wobbly のばねの模型（Wayfire が持つ Compiz の `wobbly.c` から移植）。2 つのファイルの頭の表示と同じです。
- `lockless.txt`: Smithay の `user_data.rs` の lock-free list（Diggsey/lockless から取ったもの）。ファイルの中の 2 行（「under MIT license」と Diggory Blake の著作権の行）に、`LICENSES/MIT.txt` の許諾文をつないだ仮の表示です。上流の lockless のライセンスファイルは見ていません。
- `pipewire-spa.txt`: libspa-sys が kokewm に組み込む PipeWire の SPA ヘッダの inline 関数（bindgen の `wrap_static_fns` が作る `static_fns.c`）の MIT の本文。Arch の libpipewire 1.6.12 の `/usr/share/licenses/libpipewire/COPYING` のままです（ヘッダと `libspa-0.2.pc` を持つパッケージで、PKGBUILD の depends。pipewire の `COPYING` と同じバイトです）。権利者は、bundle がビルドの機械のヘッダから書く `pipewire-spa-holders.txt`（下）が持ちます。前は、kokewm に入るのは `spa/buffer/buffer.h`（Wim Taymans）の `spa_buffer_find_meta` と `spa_buffer_find_meta_data` の 2 つだけと `nm` で見た結果に拠り、その権利者の行だけを表示にしていましたが、PipeWire を上げてもコードがほかの関数を使うようになっても何も確かめないので、bundle の時にヘッダから作る一覧に替えました（2026-12-12 のコードの見直しの直し）。
- `kde-server-decoration.txt`: KDE の server decoration のプロトコル（wayland-protocols-misc の `protocols/server-decoration.xml`）の GNU LGPL 2.1 の本文。wayland-protocols-misc はこの XML から kokewm が組み込むプロトコルのコードを作り、XML の塊は `SPDX-License-Identifier: LGPL-2.1-or-later` と言います（権利者は、bundle がその crate のディレクトリに書く `PROTOCOL-COPYRIGHT.txt` にあります。下）。Arch の licenses パッケージの `/usr/share/licenses/spdx/LGPL-2.1-or-later.txt` のままです。2026-12-16 から（judgment-log 152 章。前は bundle がこの本文を入れておらず、ライセンスの一覧にも `LGPL-2.1-or-later` が出ませんでした）。
- `policy-MIT.txt`（元は `LICENSES/MIT.txt`）: kokeWM の policy の作者側（SDK、Wire、Defaults、Translate と skel）の MIT。
- `kokeWM-policy-exception.txt`（元は `LICENSES/kokeWM-policy-exception.txt`。ライセンスは `LicenseRef-kokeWM-policy-exception`）: kokeWM の GPL のコードに付けた GPLv3 第 7 条の追加の許可（MIT の側の SDK、Wire、Defaults、Translate、契約と KIR1 の命令表だけを通して kokeWM とやりとりするポリシーとシェーダ。ADR-001 の 2026-12-10 の追記の 5 と 6）。2026-12-13 から（judgment-log 152 章。前はこの行がなく、bundle はこの文を入れていなかった）。bundle の `README.txt` の頭の段落もこの許可を言います。

このディレクトリのファイルと `LICENSES/` のファイルはどれも `INDEX.tsv` に載せます（`LICENSES/` の側は `license_bundle_script` の試験が見ます。スクリプトが見るのはこのディレクトリだけです）。載っていないファイル（symlink も）や、元がないファイルがあると bundle は失敗します。元の表示を変えたら、ここも合わせます（`crates/kokewm/tests/e2e/license_bundle_script.rs` が元の表示の塊と比べます）。

## SPA ヘッダの権利者（bundle が書くもの）

bundle は、`${PKG_CONFIG:-pkg-config} --cflags-only-I libspa-0.2` が名指すディレクトリ（libspa-sys のビルドの pkg-config-rs と同じく `PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1` で問います。ないと pkgconf は `CPATH` などが名指すディレクトリの `-I` を落とします。pkg-config が書く `\ ` は空白と読みます）のうち `spa/buffer/buffer.h`（kokewm のコードが呼ぶ関数のヘッダ）を持つ最初のものの、`spa/` の下のヘッダ（`*.h`。深さを問わず、ディレクトリへの symlink の先もたどります）をすべて読み、bundle の `kokewm/pipewire-spa-holders.txt` を書きます。これは、下の上書きの変数がないとき、libspa-sys のビルドが system-deps と pkg-config で見るのと同じディレクトリです（cargo の設定ファイルの `[env]` がビルドにだけ渡す変数は、bundle には見えません。下）。中身は、何のファイルかを言う段落と読んだヘッダの数、ヘッダの著作権の SPDX タグ（FileCopyrightText）の値と、注釈の印の後で `Copyright` で始まる行（その語から）を重ねずに `LC_ALL=C` の順で、最後にどちらかのタグ（著作権かライセンス）を持たないヘッダの一覧（その `Copyright` の行は上の一覧に入ります。ライセンスのタグのないヘッダのライセンスは確かめません。ないときはそう言います）です。ライセンスは `license-expressions.txt` に MIT で載り、`README.txt` に kokeWM の表示と並んで出ます。リポジトリには何も置かず、見直しも要りません。

版も hash も固定しません。-git のパッケージは Arch の PipeWire を上げても組めなければならず、`pkg-config --modversion libspa-0.2` はどの版でも `0.2` と言うからです（PipeWire を上げれば一覧が変わるだけです）。ヘッダ全体を見るので、kokewm に今入る 2 つの関数より多すぎる側に倒れますが、コードがほかの SPA の関数を使うようになっても、libspa-sys の `src/*.c` と、libspa の `build.rs` が組む `tests/pod.c`（`libpod.a`。kokewm には入りません）がヘッダから取るものも覆います。`wrapper.h` が読む `pipewire/version.h`（マクロだけ）は `spa/` の外で、読みません。

bundle が失敗するのは、環境が、libspa-sys のビルドが pkg-config の代わりに読む変数を持つとき（system-deps の `SYSTEM_DEPS_LIBSPA_*` と `SYSTEM_DEPS_LIBPIPEWIRE_*`、pkg-config-rs の、`HOST_` か `TARGET_` の付いた `PKG_CONFIG`、`PKG_CONFIG_PATH`、`PKG_CONFIG_LIBDIR`、`PKG_CONFIG_SYSROOT_DIR` と、その 4 つに `_x86_64-unknown-linux-gnu`（`-` か `_`）の付いたもの。ビルドが別のヘッダを組みうるので断ります。上書きでない 3 つは両方の pkg-config が自分で読むので断りません）、pkg-config が失敗するか `spa/buffer/buffer.h` を持つディレクトリを名指さないとき（ヘッダがないときも）、ヘッダを一覧にできない（symlink が輪になるときも）か読めないとき、ヘッダのライセンスのタグが MIT でないとき（`MIT AND …` のような式も。PipeWire のライセンスが変わったので見直します）、`Copyright` で始まる行が権利者の名を持たないとき（その語と `(C)` の後に A-Z、a-z の字がない、年だけや `:` だけの行。次の行は読まないので、名が次の行にあるときもこれで断ります）、`INDEX.tsv` が同じ名のファイルを載せるとき、`pipewire-spa.txt` がないときだけです。タグのないヘッダは一覧に挙げ、失敗にしません。cargo の設定ファイル（`~/.cargo/config.toml` や、ソースの木の上の `.cargo/config.toml`）の `[env]` が上書きの変数や上書きでない `PKG_CONFIG_PATH` をビルドにだけ渡すときは、bundle の環境に出ないので断れず、ほかのヘッダの権利者を書きえます（どう扱うかはユーザーが決めます。計画の 5 章と 15 章）。

2026-12-12 のこの機械では libpipewire 1.6.12 の 176 のヘッダで、どれも著作権とライセンス（MIT）のタグを持ち、権利者の行は 16 です（Wim Taymans の年ごとの行、Collabora Ltd.、Red Hat, Inc.、Asymptotic Inc.、PipeWire authors、Arun Raghavan、Carlos Rafael Giani）。e2e の試験は代わりの `pkg-config` と試験のヘッダで回し、この機械のヘッダを読むのはリポジトリそのものの bundle の試験（`the_repositorys_bundle_is_complete`）だけです。その試験はヘッダを自分でも読み、数と権利者が bundle のものと同じことを確かめて出力に挙げます（決まった一覧は持たないので、PipeWire を上げても落ちません）。

## crates/ と nuget/（代わりの表示）

ライセンスファイルを持たない crate（`LICEN[CS]E*`、`COPYING*`、`UNLICENSE*`、manifest の `license_file` のどれもないもの）と、自分のライセンスの本文を持たない NuGet パッケージ（根の `LICEN[CS]E*`、`COPYING*`、`UNLICENSE*` も、`<license type="file">` が名指すファイルもないもの。`NOTICE*` や `ThirdPartyNotices*` だけでは足りません。それらも写します）で、下の記録（`NOTICES.tsv`）もないものは、ここに名前と版ごとのディレクトリ（`crates/<name>-<version>/`、`nuget/<id>-<version>/`）があれば、その中身を bundle の同じ名前のディレクトリに足します。ライセンスの式が `AND` で部分をつなぐ crate（括弧の外の `AND`）は、部分ごとに、名前がその部分の識別子の語（`-` の前を小文字で。`Unicode-3.0` なら `unicode`、`Apache-2.0` なら `apache`）を含むライセンスファイルが要り、足りない部分があれば同じように代わりを足します（名前で見るだけの近似です）。
ディレクトリには `FALLBACK.txt`（どのパッケージの、なぜ代わりが要るか、本文がどこから来たか）と、本文が少なくとも 1 つ要ります。どれもファイルか、ファイルへの symlink（bundle には指す先のファイルを写します）で、ほかのもの（行き先のない symlink、ディレクトリへの symlink など）があると bundle は失敗します。`FALLBACK.txt` は本文のライセンスを `License: <式>` の 1 行で言い、bundle はそれを `license-expressions.txt` に `<種類>/<名>-<版> (fallback)` として載せます（PKGBUILD の `license=()` の見直しに、HarfBuzz の `MIT-Modern-Variant` なども出るように）。bundle の生成時にネットワークは使いません。

- `garde` と `garde_derive`、`jsonschema-graph`、`jsonschema-regex`、`jsonschema-value`、`uuid-simd` と `vsimd` は、公開された crate の `.cargo_vcs_info.json` が示すリビジョンから、上流リポジトリ直下のライセンスファイルをそのまま写しました。各 `FALLBACK.txt` に取得元の URL を記録しています。

- MIT の crate（cookie-factory、drm-fourcc、libseat、libseat-sys、taffy）と、profiling と profiling-procmacros の MIT: `LICENSES/MIT.txt` の許諾文に、crate の Cargo.toml の `authors` ごとの著作権の行（年なし）を付けたものです。どれも頭に、crate のファイルでなく kokeWM が書いたこと（`Not a file of the crate: kokeWM wrote it ...`）の段落を置きます。
- profiling と profiling-procmacros の Apache-2.0: Arch の licenses パッケージの `/usr/share/licenses/spdx/Apache-2.0.txt` のままです。profiling-procmacros は profiling の proc-macro の crate（同じ作者、同じリポジトリ。README も同じファイル）で、2 つの代わりは同じバイトです。bundle の crate の集合が proc-macro と build の依存も含むようになって入りました（2026-12-12 のコードの見直しの直し）。
- gbm-sys: gbm 0.18.0 の `LICENSE` と、gbm-sys が持つ `include/gbm.h` の頭の表示です。2 つの crate の manifest は、作者を「Drakulix (Victor Brekenfeld)」と「Victoria Brekenfeld」、リポジトリを Drakulix/gbm.rs と Smithay/gbm.rs と言います。同じ作者の同じリポジトリ(移ったもの)で、この `LICENSE` が gbm-sys も覆うと見たのは、この表記からの推測です。
- harfrust: harfrust 0.12.0（同じリポジトリ harfbuzz/harfrust の後の版。手元の cargo の registry にあり、`Cargo.lock` にはありません）の `LICENSE` のままの写しと、移植元の HarfBuzz の `COPYING`（Arch の harfbuzz 15.2.0）です。`LICENSE` は MIT で、「HarfBuzz developers」と「2020 Yevhenii Reizner」の 2 つの著作権の行を持ちます。0.5.2 は `authors` も著作権の行も持たず、README は HarfRust が RustyBuzz の fork から始まったと言います。この `LICENSE` が権利者も含めて 0.5.2 も覆うと見たのは、同じリポジトリの後の版からの推測で、上流の 0.5.2 とは突き合わせていません。前は kokeWM が書いた著作権の行のない MIT でした（2026-12-12 のコードの見直しの直し）。
- Google.Protobuf（NuGet）: Arch の protobuf 36.1 の `/usr/share/licenses/protobuf/LICENSE` です。

`crates/` と `nuget/` にはディレクトリだけを置きます（ほかのものがあると bundle は失敗します）。

## crates/<name>-<version>/EXTRA.tsv（根より下のライセンスファイルの見直し）

crate が根より下に持つライセンスファイル（根と同じ名前の型のもの、または名前が `LICENSE` か `LICENCE` で始まるディレクトリ（`LICENSES/` など）の中のもの。`third_party/` のようなディレクトリの中のソースは見ません。manifest の `license_file` は除く）は、crate の見直し `EXTRA.tsv` が 1 つずつ取るか(`take`)外すか(`skip`)を決めます。どちらでもないものがあると bundle は失敗します。1 行がタブで区切った 4 つの欄（`take` か `skip`、crate の中のパス、ライセンスの式（`skip` は `-`）、なぜ）で、`#` で始まる行は注釈です。取ったファイルは bundle の crate のディレクトリの同じパスに写し、ライセンスを `license-expressions.txt` に `crates/<name>-<version>/<パス>` として載せ、`README.txt` の crate の行の下に挙げます。`EXTRA.tsv` は bundle に写しません。crate にないファイルを名指す行、形の違う行、bundle にない crate の `EXTRA.tsv` は失敗にします（版を上げたら見直して新しい版に移します）。

- `regex-syntax-0.8.12` は `src/unicode_tables/LICENSE-UNICODE`（Unicode-DFS-2016）を取ります。製品が依存する `fancy-regex` とビルド時に使う `bindgen` が Unicode の表を使います。
- `micromap-0.3.0` は `LICENSES/MIT.txt` を取ります。`.github/workflows/copyrights.yml` は著作権表示を検査する上流のワークフローなので外します。
- `wayland-protocols-0.32.13`: `protocols/COPYING`（MIT。crate がコードを作るプロトコルの XML の表示）を取ります。XML のそれぞれが持つ `<copyright>` の塊（権利者の行）は、見直しでなく bundle が `PROTOCOL-COPYRIGHT.txt` に集めます（下）。
- `wayland-protocols-plasma-0.3.12` は `plasma-wayland-protocols/LICENSES/LGPL-2.1-or-later.txt`（kokewm がこの crate から使う唯一のプロトコル、KDE の blur（`blur.xml`）のライセンスの本文）を取ります。同じ本文の `COPYING.LIB` と、kokewm が使わないほかのプロトコル、CMake、CI のファイルのライセンス（MIT-CMU、MIT、BSD-3-Clause、CC0-1.0）は外します。crate のほかのモジュールを使うときは見直します。
- `fontdb-0.23.0`: `tests/fonts/LICENSE.txt`（試験のフォント。組み込まない）を外します。
- `tracing-core-0.1.36`: `src/spin/LICENSE`（std の feature がないときだけ組む spin の写し。kokewm の木は std で組む）を外します。

## プロトコルの XML の `<copyright>`（bundle が書くもの）

bundle は、置く crate のどれもについて、XML のファイル（名が大小を問わず `*.xml` のもの。深さを問わず、ディレクトリへの symlink の先もたどります）の `<copyright>` の塊を集め、crate のディレクトリに `PROTOCOL-COPYRIGHT.txt` を書きます。kokewm は Wayland のプロトコルの定義から作ったコードを組み込むので、その権利者も表示に入れます（ライセンスファイルの名ではないので、根の一覧にも `EXTRA.tsv` にも入りません。法の上で要るかは確かでなく、多すぎる側に倒しました）。ファイルごとに crate の中のパスを見出しにし、塊の本文をファイルのまま（タグと、そのすぐ内側の CDATA の印と、行の共通の字下げだけを除き、`&amp;` のような実体参照は書かれたまま）並べます。リポジトリには何も置かず、見直しも要りません。ライセンスは `license-expressions.txt` に `crates/<name>-<version>/PROTOCOL-COPYRIGHT.txt (protocol notices)` の NOASSERTION で載ります（塊は SPDX の識別子をたいてい持たないので、推し量りません。持つものは塊を見ます）。塊が対にならないファイルと、bundle の crate のディレクトリにもう `PROTOCOL-COPYRIGHT.txt` がある（`license_file` か代わりの表示が写した）crate があると bundle は失敗します。

2026-12-12 は 6 つの crate の 71 のファイルです: wayland-client と wayland-server（`wayland.xml`）、wayland-protocols、wayland-protocols-wlr、wayland-protocols-misc、wayland-scanner（試験の XML の仮の塊。組み込みませんが除きません）。塊の許諾文を始まりの言葉で見ると、MIT の形が 58、HPND-sell-variant の形（`Permission to use, copy, modify, distribute, and sell`。wayland-protocols の 5 つと wlr-protocols の 6 つ）が 11 です。wayland-protocols-misc の `protocols/server-decoration.xml`（KDE の server decoration。kokewm が使います）の塊は、`SPDX-License-Identifier: LGPL-2.1-or-later` と Martin Gräßlin の著作権の行だけを持ちます。PKGBUILD の `license=()` にどう映すかは、ユーザーが決めます（[system-install-plan.md](../../docs/design/system-install-plan.md) の 5 章）。（2026-12-16 の注: ユーザーは `license=()` に `LGPL-2.1-or-later` を入れると決めました（judgment-log 152 章）。bundle は LGPL 2.1 の本文を `kokewm/kde-server-decoration.txt` に置き（上の `kokewm/`）、`license-expressions.txt` と `license-symbols.txt` にもこの識別子が出ます。）（2026-12-24 の注: wayland-protocols-plasma（KDE の blur）が入り、7 つの crate の 100 のファイルになりました。`blur.xml` の塊も `LGPL-2.1-or-later` と言い、本文は crate が自分で持つので `EXTRA.tsv` が取ります。）

## nuget/<id>-<version>/NOTICES.tsv（自分の本文を持たない NuGet パッケージの記録）

自分のライセンスの本文を持たない NuGet パッケージは、代わりの表示の代わりに、見直した記録 `NOTICES.tsv` を持てます。`EXTRA.tsv` と同じ形の 1 行（タブで区切った 4 つの欄。`#` で始まる行は注釈）で、次のどちらかです。bundle には写しません。

- `own`、パッケージの根の表示のうち自分のライセンスを持つもの、そのライセンスの式、なぜ: そのファイル（bundle に写る）がパッケージ自身の許諾を持つことを、見直して記録します。ライセンスは `license-expressions.txt` に `nuget/<id>-<version>/<ファイル>` として載り、`README.txt` の行に `(its license in <ファイル>)` と出ます。名指したファイルがパッケージの根の表示になければ失敗します。
- `unshipped`、`-`、`-`、なぜ: ポリシーホストが持たないパッケージ（analyzer のような開発の依存）です。bundle は、nuspec が `<developmentDependency>true</developmentDependency>` を持ち、パッケージが `lib/`、`runtimes/`、`contentFiles/`、`content/` のどれも持たないことを確かめ、どちらかが崩れれば失敗します。`build/` と `buildTransitive/` の MSBuild のファイル（ファイルを出力に写す target も書ける）は読みません。`README.txt` の行に `(not shipped: ...)` と出ます（nuspec と根の表示は写したまま）。

今は 3 つです。

- `Microsoft.CodeAnalysis.Common-5.9.0` と `Microsoft.CodeAnalysis.CSharp-5.9.0`: `own`。2 つの `ThirdPartyNotices.rtf`（同じバイト）は .NET Compiler Platform の MIT の本文（`Copyright (c) .NET Foundation and Contributors`）を持ち、それがパッケージ自身のライセンスです。
- `Microsoft.CodeAnalysis.Analyzers-5.9.0-1.26328.17`: `unshipped`。`ThirdPartyNotices.txt` は取り込んだコードの表示（.NET Compiler Platform の Apache-2.0 の本文と Humanizer の MIT）だけで、パッケージ自身の MIT の許諾を持ちません。nuspec が開発の依存と言い、`lib/`、`runtimes/`、`contentFiles/`、`content/` のどれもないので、公開するポリシーホストには入りません（`buildTransitive/` の props と targets は analyzer と設定をつなぐだけで、ファイルを写す項目を持ちません。2026-12-12 に手元の NuGet のフォルダで見ました）。

前の版のこの文書は「Microsoft のパッケージは自分の MIT を `ThirdPartyNotices` の中に持つ」として根の表示のどれでも足りるとしていましたが、Analyzers には当たりませんでした（2026-12-12 のコードの見直しの直し）。どのパッケージにも要らない記録（版を上げた後、パッケージが自分の本文を持つようになった後）は失敗にします。

## 版を上げるとき

依存の版を上げると、古い版のディレクトリはどのパッケージにも使われなくなり、bundle は失敗します。新しい版がまだライセンスファイルを持たないなら、新しい版の名前でディレクトリを作り直し、`FALLBACK.txt`、REUSE.toml の注釈、`crates/kokewm/tests/e2e/spdx_tags.rs` の注釈の表(`reuse_toml_gives_each_file_its_holders`。版の入ったパスの行)も合わせます。リポジトリそのものの bundle を組む e2e の試験(`the_repositorys_bundle_is_complete`)が、合っていなければ落ちます。新しい版がライセンスファイルを持つようになったなら、ディレクトリを消します。`EXTRA.tsv` は新しい版の根より下のファイルを見直してから、`NOTICES.tsv` は新しい版の根の表示と nuspec を見直してから移します。写した本文は、e2e の試験(`the_repositorys_copied_notices_are_the_files_they_cite`)が `FALLBACK.txt` の挙げる元とバイトで比べます。`Cargo.lock` の crate から写したもの（gbm-sys の 2 つ）は、元の crate が手元の cargo の registry になければ試験が落ちます（ロックの crate はビルドに要るので、そこにあるはずです）。Arch のパッケージの版から写したものと、ロックにない crate（harfrust 0.12.0）から写したものは、元の版がこの機械にあるときだけ比べ、比べなかったものを試験の出力に挙げます。作った MIT の著作権の行は、試験(`the_repositorys_fallbacks_say_where_they_come_from`)が registry の crate の Cargo.toml の `authors` と比べ、Cargo.toml が registry にない crate があれば落ちます（代わりを持つ crate はどれもロックの crate です。使われない代わりは bundle を落とします）。

## ライセンス

ここの写しは、それぞれ元の表示のライセンスと権利者のままです（MIT も含みます）。機械で読める表記はルートの [REUSE.toml](../../REUSE.toml) の注釈です。`INDEX.tsv`、各 `FALLBACK.txt`、各 `EXTRA.tsv`、各 `NOTICES.tsv` とこの README は kokeWM の文で GPL-3.0-or-later です。`scripts/check-spdx.sh` は `data/licenses/` を見ません。
