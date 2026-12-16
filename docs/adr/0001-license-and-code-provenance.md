# ADR-001: ライセンスとコードの出自

- ステータス: 承認済み(2026-09-29)。M2 の完了の照合の追記(2026-10-08)あり。M2 の完了でのユーザーの決定の追記(2026-10-09)あり。M3-0 の追記(2026-10-09)あり。M3-0 の Z10 の追記(2026-10-09。`REUSE.toml` と `check-spdx.sh`)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。M3-0 の追記の 3 に X5 の結果(2026-10-09、Z8。Mutter の定義は introspection で読めた。試した版)を足した。3 は CP-M3-0 で確定した(2026-10-10)。CP-M3-0 の Codex の見直し(2026-10-10、C6-01。記録 `docs/design/m3-codex-review.md`)で X5 の結果に一文を足した(`mutter-faces.json` から機械で写した一覧を外した。決定は変えない)。CP-M3-0 でのユーザーの決定の追記(2026-10-10)あり: 外した一覧は `m3` の 8bab43e の履歴に残し、履歴は書き換えない(`main` は 6ab8dbd に早送りした)。CP-M3-1a の直し(2026-10-10。D4-07)で追記 Z10 の 2 を改めた: `check-spdx.sh` はタグをファイルの頭のコメントの中に限る(コメントの形はファイルの種類ごと)。M4 の N2 の追記(2026-10-10)あり: wobbly の移植(`crates/koke-anim/src/wobbly.rs`、`GPL-3.0-or-later AND HPND-sell-variant`)。ポリシーを書く側の MIT の追記(2026-12-10。ユーザーの決定)あり: 決定 1 を分け、SDK、Wire、既定のパッケージ、Translate、`proto/`、skel、シェーダと UI の見本、KIR1 の命令表を MIT にした(`LICENSES/MIT.txt`、Copyright (c) 2026 sim1222)。`check-spdx.sh` が場所ごとのライセンスを見る。その追記の 5 を GPLv3 §7 の追加の許可に改めた(2026-12-12、judgment-log 151 章の CP3 の段 UL。ユーザーが 2026-12-10 に付けると答えた): 本体の GPL に許可を 1 つ付けた(`LICENSES/kokeWM-policy-exception.txt`。文の最後の形は 2026-12-13 にユーザーが承認した: judgment-log 151.1 の J-12680)。同じ日の段 US で `check-spdx.sh` の読みを締めた(その追記の 4)。公開の前の出自の見直しの追記(2026-12-11)あり: Smithay 24647fc8 の出自の表、上流の記録が cosmic-comp に基づくとする 3 か所の読み(MIT の表示が成り立つかは決着していない)、lockless、出自の規則と手順を広げた(コミットの本文の走査)、`REUSE.toml` の狭い注釈とその試験

## 背景

- コードを書き始める前にライセンスを決める必要がある。後から変えるのは極めて難しい(設計書 §3.5 の「戻しにくい決定」)。
- 参考にする先行実装の多くは GPL である【事実: 各 Cargo.toml】。
  - GPL-3.0-or-later: niri、pinnacle、xdg-desktop-portal-cosmic
  - GPL-3.0-only: cosmic-comp、jay
- 一方で、MIT / BSD 系の実装(Smithay、wlroots、gamescope)や、HPND 系の許諾を持つコード(Compiz 由来の wobbly.c)もある。
- 2026-09-28 の設計相談で、ユーザーがライセンスとコードの出自の方針を決めた(設計書 §0、`open-questions-and-changelog.md` の Q1)。

## 決定

1. **kokeWM のライセンスは GPL-3.0-or-later とする。**
   - workspace の `Cargo.toml` の `license` に書く。
   - 各ソースファイルの先頭に SPDX タグを付ける。Rust のファイルは `// SPDX-License-Identifier: GPL-3.0-or-later` で始める。
2. **GPL プロジェクトのコードは流用しない。アイデアだけを参考にする。**
   - 対象: niri、pinnacle、xdg-desktop-portal-cosmic、cosmic-comp、jay。
   - ライセンス上は niri(-or-later)のコードを取り込めるが、ユーザーの方針として取り込まない。
   - 読んで設計を理解するのはよい。ただしコードの断片(シェーダ、D-Bus の XML 定義の写し、アルゴリズムの逐語的な移植を含む)は持ち込まず、自分の言葉で書き直す。
3. **移植してよいのは、GPL-3.0-or-later と両立する許諾のコードだけとする。**
   - Smithay (MIT)、wlroots (MIT)、gamescope (BSD-2)、Compiz 由来の wobbly.c(Novell の HPND 系許諾)。
   - 移植したファイルには、元のライセンス表記と出典をファイルごとに残す。
4. Mutter の D-Bus インターフェース(ポータル段階1 で使う)は、メソッド名と型を仕様として参照し、Mutter に含まれる XML ファイルそのものは写さない。

## 検討した代替案

- **GPL-3.0-only**: jay / cosmic-comp のコードも自由に流用できる。ユーザーは -or-later を選び、さらに GPL コード自体を流用しないことにしたので、-only にする理由がなくなった。
- **MIT / Apache-2.0**(Smithay と同じ): GPL の先行実装からは発想しか借りられない点は今回の決定と同じだが、ユーザーは GPL を選んだ。
- **GPL-3.0-or-later で niri のコードを優先的に流用する**(設計相談での当初の推奨): ブラーや Mutter 互換 D-Bus の実装を早く得られる。ユーザーの方針により採らない。

## 結果

- 良い点
  - ライセンスの境界が単純になる。GPL-3.0-only のコードが混ざって実質 -only になる、という事態が起きない。
  - 移植元がファイル単位で記録されるので、出自を後から監査できる。
- 悪い点・影響
  - niri のブラーのシェーダや Mutter 互換 D-Bus の定義を流用できないので、自前で書く量が増える。
  - 「GPL コードの混入」は影響の大きいリスクとして残る(設計書 §9)。コードレビューでは出自も確認する。
  - Smithay の AI.md は AI 生成コードの貢献を強く非推奨としている。これはライセンスではなく upstream への貢献方針の問題なので、ADR-002 で扱う。
- 未確認の事項
  - Mutter の D-Bus インターフェースを仕様として参照する扱いは、設計書 §2.6 で(未検証)とされている。Mutter 互換 D-Bus を実装する前(M3)に確認し、この ADR に追記する。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、HEAD(96b6baf)のコードと照らした。決定は変えない。

1. **ライセンスの表記**(決定 1): workspace の `Cargo.toml` の `license = "GPL-3.0-or-later"` を、12 の crate がすべて `license.workspace = true` で継ぐ。`COPYING` は GPL-3.0 の全文(3ad1df7 で足した)。
2. **SPDX のタグ**(決定 1): `crates/`、`policy/`、`proto/`、`scripts/`、`data/` の手で書いたソース(Rust、C#、GLSL、シェル、Python、`.proto`、MSBuild のファイル)は、どれも先頭にタグがある。ないのは次だけ。
   - 生成したコード 2 つ: `crates/koke-policy/src/wire/kokewm.policy.v1.rs`(prost-build。`tests/generated.rs` が生成し直して比べるので、手でタグを足すと落ちる)と `policy/Koke.Policy.Wire/Generated/Policy.g.cs`(protoc)。m3-plan の Z10 の REUSE.toml は `Policy.g.cs` を覆うと書くが、`kokewm.policy.v1.rs` は名指していない。
   - `docs/research/evidence/` のスパイクのコードの一部(gatcheck、nested-spike、nested-oracle、vkcore-spike、m2-x2、m3-x4 の 55 ファイル)。製品のビルドには入らない。
   - 設定と文書(各 `Cargo.toml`、`clippy.toml`、`.gitignore`、`docs/` の Markdown)にもタグはない。決定 1 は「ソースファイル」と書き、`README.md` は「各ファイル(コメントの書けない JSON などを除く)」と書く。
3. **移植したファイル**(決定 3)
   - `crates/kokewm-core/src/app/xwayland/sockets.rs`: Smithay(MIT)の `src/xwayland/x11_sockets.rs`(928d4a9)から。タグを `GPL-3.0-or-later AND MIT` にし、出典と Smithay の MIT の表記の全文を残す。決定 3 のとおり。
   - `crates/koke-gpu/src/format.rs` の DRM の形式と VkFormat の表: doc に wlroots の `render/vulkan/pixel_format.c`(MIT)から移植したと書くが、ファイルのタグは `GPL-3.0-or-later` だけで、wlroots の MIT の表記(著作権の行と許諾の文)はない。決定 3 のうち、出典だけを残している。
   - `backend/tty/edid.rs` と `backend/tty/color/hdr_metadata.rs` は、kokeWM 自身の GPL のコード(`docs/research/evidence/hdr-probe/`)からの移植で、決定 3 の対象でない。
   - 写しの木 `third_party/smithay/`(`LICENSE.txt`)と `third_party/drm-ffi/`(`LICENSE`)は MIT のままで、kokeWM のタグを付けない(ADR-002 の追記、ADR-007 の追記 drm-ffi の写しの 3)。
4. **GPL のプロジェクトのコード**(決定 2): コード、スクリプト、ポリシーに、niri、pinnacle、xdg-desktop-portal-cosmic、cosmic-comp、jay を出典とする記述はない(名前の grep で見た)。Mutter の名前は `backend/tty/edid.rs` の 2 つのコメントに、振る舞いの比べ(HDR の静的メタデータの Type 1 だけを取る)として出るだけ。
5. **未確認の事項**(Mutter の D-Bus の定義): まだ閉じていない。M3 で閉じる(m3-plan 3 の 45、X5)。(2026-10-09、X5(Z8)で閉じた: 定義は mutter 50.5 の introspection で読めた。追記 M3-0 の 3。CP-M3-0 で確定した(2026-10-10))
6. 2 の生成したコード 2 つと、3 の `format.rs` の表記は、決定に合わせるにはコードの側の直しが要る。直し方(生成物にタグを足すか REUSE.toml で覆うか、wlroots の表記を足すか)はユーザーが決める。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

照合の追記の 6 でユーザーに回したもの(案は git の外の `target/premerge/adr-status-proposal.md` の A1)に、ユーザーが推奨どおりに答えた(2026-10-09、「全部すすめで」)。決定は変えない。

1. **`crates/koke-gpu/src/format.rs`**(決定 3): wlroots の MIT の表記(`~/git/wlroots/LICENSE` の著作権の行 3 つと許諾の文)をファイルの頭にそのまま写し、タグを `GPL-3.0-or-later AND MIT` にした。形は `app::xwayland::sockets` と同じ。マージの前の文書のコミットで入れた。(2026-12-11 の注: 表記を足す前の 4 つの版は、公開する履歴に残る。下の追記「公開の前の出自の見直し」の 7)(2026-12-16 の注: 公開する履歴は公開のときの木から新しく始めるので、この 4 つの版は公開する履歴に入らない。7 の注)
2. **生成したコード 2 つ**(決定 1): `crates/koke-policy/src/wire/kokewm.policy.v1.rs` と `policy/Koke.Policy.Wire/Generated/Policy.g.cs` は、M3-0 の Z10 の REUSE.toml で覆う(m3-plan の Z10 を、2 つとも名指すように改めた)。生成物そのものにはタグを足さない(`tests/generated.rs` が生成し直して比べるため)。
3. **スパイクのコード**: `docs/research/evidence/` の下のコード(照合の追記の 2 の 55 ファイル)は、SPDX の検査の範囲の外とする。製品のビルドに入らない記録で、Z10 の検査もここを見ない。

## 追記: M3-0(2026-10-09)

M3 実装計画(`docs/design/m3-plan.md` 第 1 版と 2026-10-09 の追記)の 3 の 14、3 の 44、3 の 45、決めること 1 と、M3-0 の Z11 に基づく。草案(2026-10-08、波 0。git の外の `target/m3-0/addenda.md`)を、Z11 でブランチ `m3` の b357d02 の木と照らして貼った。決定は変えない。ステータスは変えない。1 と 2 は Z1(Smithay の上げ)で新しい写しに当て直し(2026-10-09 に cf43a02 の写しで当て直した。1 の履歴と 2 の表の注)、3 は X5(Z8)の結果と照らして、M3-0 の完了で確定する。4 の検査は Z11 で入れた。

1. **Smithay の `image_copy_capture` の出自を記録する。**
   - コメント: `SU/src/wayland/image_copy_capture/mod.rs:83-85` は、このモジュールが cosmic-comp の screencopy の実装(System76 の Victoria Brekenfeld と Ian Douglas Scott)に基づくと書き、元として cosmic-comp の `src/wayland/protocols/screencopy.rs` を挙げる。cosmic-comp は GPL-3.0-only(背景)。
   - ライセンスの表示: Smithay は MIT(`third_party/smithay/Cargo.toml:5`、`third_party/smithay/LICENSE.txt`)で、このファイルに別のライセンスの表記はない。`cargo metadata` も MIT と答えるので、4 のライセンスの検査はこれを見つけない。この記録が唯一の手がかりになる。
   - 履歴(cargo の git の db `~/.cargo/git/db/smithay-312425d48e59d8c8` を `git log` で読んだ):
     - モジュールは 1602f961 で入った。作者は `lamco-office`(2026-01-10)、コミットは Smithay の保守者 Christian Meissl(2026-02-03)。本文は「Closes #1900」と、上と同じ cosmic-comp の出自の文。
     - その後、Ian Douglas Scott が 2026-02 から 2026-04 に 7 つのコミットでこのモジュールに触れた(3d3f9e35、0ba9daf8、c1fbf981、7d992793、49ca68e6、書式の一括の直しの 0ebbbe95、Dispatch2 への移行の 0d14cd65)。(2026-12-11 の注: 928d4a9 までの列挙には抜けがあった。b0c68d2e、30beb47b、59b5dcc7、22571baa。下の追記「公開の前の出自の見直し」の 7)
     - Victoria Brekenfeld は Smithay の `LICENSE.txt` の著作権者の 1 人で、Ian Douglas Scott の 7 つのうち 3d3f9e35 の他の 6 つのコミットの committer(取り込んだ人)。
     - Smithay の DCO(`DCO.md`。寄稿者が「その license で出す権利がある」と証す)は c30f1942(2026-02-12)で入ったもので、1602f961 のコミット(2026-02-03)より後。1602f961 に `Signed-off-by` はない。DCO はこのモジュールの出自の手がかりにならない。
     - Z1 の上げ(928d4a9..cf43a02。2026-10-09 に、Z1 で取った upstream の clone `target/m3-0/smithay-upstream` で読んだ)でこのモジュールに触れたのは 5ed59867 だけ(作者 Netflate、`Signed-off-by` あり、committer は Victoria Brekenfeld。2026-09-27。`duplicate_frame` の誤りを送る直し)。出自の読みは変わらない。
   - 推論: 元の作者の 1 人が Smithay の中で同じモジュールを MIT のまま直し続け、もう 1 人は Smithay の著作権者でその直しを取り込んだので、作者たちが MIT での取り込みに反対していないと読める。ただし、cosmic-comp の権利者がこのコードを MIT で出し直したという記録は見ていない(ネットは使っていない)。
   - m3-plan 3 の 45 の「System76 の作者が Smithay(MIT)に入れたもの(推論)」は履歴と合わない。入れたのは元の 2 人でない `lamco-office`(System76 の人かは記録にない)で、元の 2 人は後から直し、取り込んだ。
   - 使い方: 今の kokeWM はこのモジュールを使っていない(`crates/` に参照がない)が、`wayland_frontend` の下で無条件にビルドされる(`SU/src/wayland/mod.rs:70-71`)。M3 の C1 から、ext-image-copy-capture の global、セッション、カーソルのセッションに使う。
   - 扱い: 依存として公開の API を呼ぶだけにし、コードを写さない(下の 2)。
   - 表示が成り立たない(このコードが GPL-3.0-only のままの)ときの影響(推論): kokeWM のソースは GPL-3.0-or-later のままで、Smithay を含めて配るバイナリは GPL-3.0 の条件で配ることになる(GPL-3.0-or-later と GPL-3.0-only の組は GPL-3.0 で組める)。「結果」の良い点の「GPL-3.0-only のコードが混ざって実質 -only になる、という事態が起きない」が、バイナリについてだけ崩れる。kokeWM はいつも GPL-3.0 の条件で配るので、違反にはならない。

2. **出自の監査の規則**
   - Smithay のうち、出自に GPL の作品を挙げるファイル(928d4a9 では `image_copy_capture/mod.rs` だけ)からは、決定 3 の移植もしない。読んで設計を理解するのはよい(決定 2 と同じ扱い)。(2026-12-11 の注: 上流のコミットの本文で挙げるものも含める。24647fc8 では `image_capture_source/mod.rs` と popup unconstraining の関数が加わる。下の追記「公開の前の出自の見直し」の 3)
   - `third_party/smithay/kokewm.patch` でこのファイルを直すとき(ADR-002 決定 4)は、自分で書いた直しだけにし、cosmic-comp のコードを持ち込まない。patch は MIT のまま(`third_party/smithay/README.md`)。
   - Smithay の rev を上げるたび(M3-0 の Z1 と、その後の上げ)に、上げのコミットの前に新しい写しで次を回し、この追記の表と比べる。新しい当たりは、上げのコミットでこの ADR に追記する。(2026-12-11 の注: 下の式は広げ、コミットの本文の走査を足した。下の追記「公開の前の出自の見直し」の 4)

     ```sh
     grep -rnE "([Bb]ased on [A-Za-z0-9_-]+'s|[Oo]riginal source|[Tt]aken from|[Ff]rom weston|[Pp]orted from|[Cc]opied from|[Aa]dapted from|GPL)" third_party/smithay/src third_party/smithay/build.rs
     ```

     928d4a9(と kokeWM の patch)での当たり(7 行。2026-10-09 に b357d02 の写しで回し直して同じ。同じ日に Z1 の写し(cf43a02 と kokeWM の patch 7 つ)でも回し、同じ 7 行が同じ行番号で当たった。新しい当たりはない)と扱い:

     | 場所 | 元 | 元のライセンス | kokeWM のビルドに入るか |
     |---|---|---|---|
     | `src/wayland/image_copy_capture/mod.rs:83`、`:85` | cosmic-comp の screencopy | GPL-3.0-only(表示は MIT。上の 1) | 入る(`wayland_frontend`) |
     | `src/backend/drm/gbm.rs:79` | Weston のコメントの引用 | MIT | 入る(`backend_gbm`) |
     | `src/backend/input/mod.rs:858` | xf86-input-libinput の関数 | MIT | 入らない(`backend_winit` か `backend_x11` の下だけ。`:859`) |
     | `src/xwayland/xwm/selection.rs:30` | wlroots の定数 | MIT | 入らない(`xwayland` の下だけ。`src/lib.rs:75-76`) |
     | `src/wayland/dmabuf/mod.rs:878`、`src/wayland/selection/primary_selection/mod.rs:4` | 地の文(「imported from」、「a concept taken from the X11 Server」) | — | — |

     Weston と xf86-input-libinput の license は Arch のパッケージの metadata(`pacman -Qi`)で見た。wlroots は決定 3 のとおり MIT。
   - 新しい crate を足すときも、その crate の `src` に同じ grep を当てる。4 の検査は `Cargo.toml` の宣言しか見ないため。2026-10-08 にキャッシュの M3–M6 の候補(ADR-007 の M3-0 の追記 2 の表の crate と、cosmic-text が引く swash、harfrust、fontdb、self_cell)に当てた当たりは、png の libpng(AArch64 の Paeth)、stb(公有の PNG の実装)、W3C の PNG の仕様の値、sha2 の mbedtls(aarch64 の実装だけで、x86_64 ではビルドしない。Arch の mbedtls 4.2.0 の metadata は Apache-2.0)、taffy の num-traits、swash の Rust の core と Microsoft の Universal Shaping Engine(仕様)、harfrust の同じ crate の中の写しで、GPL だけで出ている作品はなかった。

3. **Mutter と GNOME Shell の D-Bus の定義(「結果」の未確認の事項と、M2 の完了の照合の追記の 5 を閉じる)**
   - 決定 4 のまま: メソッド、シグナル、性質の名前と型を仕様として読み、XML のファイルは写さない。koke-dbus の zbus のインターフェース(`mutter` のモジュール)は自分で書く(m3-plan 3 の 14、3 の 45)。
   - 定義の出どころ(2026-10-08):
     - `org.gnome.Shell.Introspect`、`org.gnome.Shell.Screenshot`: gnome-shell 1:50.5(パッケージの license は GPL-3.0-or-later)が `/usr/share/dbus-1/interfaces/org.gnome.Shell.Introspect.xml` と `org.gnome.Shell.Screenshot.xml` を入れている。これを読む。
     - `org.gnome.Mutter.ScreenCast`、`org.gnome.Mutter.DisplayConfig`、`org.gnome.Mutter.ServiceChannel`: mutter 50.5(GPL-2.0-or-later)は D-Bus のインターフェースの XML を入れない(`pacman -Ql mutter` の XML は gschema とキーバインドだけ。m3-plan 1.3)。X5(Z8)で、入っている mutter を Sandbox(専用の runtime のディレクトリとバス)の中で `mutter --headless --wayland --no-x11 --virtual-monitor 1920x1080` として起こし、`gdbus introspect` で読む。kokeWM のセッションの外で、`desktop-fingerprint.sh` を前後に回し、終わりにそのバスで起きたプロセスを止める(m3-plan 3 の 14、6.2、14 章の F9 の採り方)。
     - 読めなければ、決めること 1 のネットの 1 回(Smithay の上げの取得と同じ回)に、mutter の `data/dbus-interfaces/*.xml` の取得を入れる。
     - 同じ構成で、xdp-gnome 50.0(LGPL-2.1-or-later)が本物の mutter に送る呼び出しを記録し、偽の Mutter との契約の試験の正解にする(3 の 14)。
   - 写さないことの形(この追記の読み方):
     - introspection の出力と、取得した XML は `target/` の下に置き、コミットしない。コード、`docs/`、試験のデータに貼らない。
     - 証拠(`docs/research/evidence/m3-x5/`)に残すのは、自分で書いた名前と型の表、xdp-gnome の呼び出しの記録(名前、引数の型、順)、試した版。
     - e2e の `nested_xdp_gnome_contract` の正解は記録した呼び出しで、XML ではない。
     - zbus の定義のコメントは自分の言葉で書き、XML の doc の文を引かない。
     - niri など GPL の実装のコードは、読んでも写さない(決定 2)。
   - 限り: 確かめたのは、定義をどこから読むかと、何を写さないか。名前と型を仕様として使ってよいかの法の判断はしていない。設計書 §2.6 の(未検証)の扱いを、m3-plan 3 の 45 のとおり、この規則で閉じる。
   - X5 の後に、この項へ足す: どの出どころで読んだか(introspection か取得か)、試した mutter、gnome-shell、xdp-gnome の版。同じことを ADR-024 にも書く(m3-plan 10 章)。
   - X5 の結果(2026-10-09、Z8。`docs/research/evidence/m3-x5/README.md`): 定義は **introspection で読めた**。ネットの取得は要らない(決めること 1 に mutter の XML の取得を足さない)。mutter 50.5 を e2e の Sandbox の中で `mutter --headless --wayland --no-x11 --wayland-display x5-mutter --virtual-monitor 1280x720` として起こし(専用のセッションと system のバスと PipeWire、render node だけを開いた。`desktop-fingerprint.sh` は前後で変わらず)、`org.gnome.Mutter.ScreenCast`(Session と Stream は `CreateSession` と `RecordMonitor` の後の木から)、`DisplayConfig`、`ServiceChannel` ほかを `Introspect` で読んだ。XML は `target/` の下にだけ置き、使った後に消した。証拠に残したのは自分で起こした名前と型の表(引数の名前と doc の文は入れない)と、xdp-gnome 50.0 が偽の Mutter と本物の mutter に送った呼び出しの記録。試した版: mutter 50.5、gnome-shell 1:50.5(Introspect と Screenshot は入っている XML を読んだ。相対のスクリーンショットの名前の扱いは gnome-shell の gresource の `screenshot.js` を仕様として読んだだけで、写していない)、xdg-desktop-portal 1.22.1、xdg-desktop-portal-gnome 50.0。偽の Mutter(`fake_mutter.py`)は、この表から自分で書いたコード。e2e の契約の正解(`contract/*.txt`)も記録で、XML ではない(e2e の名は `fixture_xdp_gnome_contract`。kokeWM を相手にする P の `nested_xdp_gnome_contract` は同じ正解を使う)。(2026-10-10、CP-M3-0 の見直しの C6-01: `x5.py` が XML から名前と型を機械で写した一覧(13 のインターフェースの全部)を `mutter-faces.json` に入れていたので外した。`x5.py` は XML から名前と型を読み、使う面だけを README に手で表にした。XML とその変換は `target/` の下にだけ置く。外す前の一覧は 8bab43e の `logs/mutter/mutter-faces.json` に残り、履歴は書き換えない(2026-10-10 のユーザーの決定。追記「CP-M3-0 でのユーザーの決定」の 2)。)

4. **新しい依存のライセンス**(決定 3 の「両立する許諾」を機械で見る)
   - Rust の依存は、ADR-007 の M3-0 の追記 4 のライセンスの検査(`scripts/check-deps.sh`)が見る。`Cargo.lock` のすべてのパッケージ(dev-dependencies と、どのプラットフォームの依存も含む)の、manifest の `license` を表と比べる。member は GPL-3.0-or-later ちょうど。写しの木(`third_party/smithay`、`third_party/drm-ffi`)も同じ規則で、どちらも MIT。(2026-12-11 の注: 2026-11-24 に足した `third_party/wayland-backend` も同じ規則で MIT。下の追記「公開の前の出自の見直し」の 8)
   - 表にない license は通さない。MPL-2.0 も表に入れないので、M6 の taffy の任意の feature `parse`(cssparser と dtoa-short。MPL-2.0)を付けると落ちる(m3-plan 3 の 44 の「cssparser の feature は切る」を検査で守る。2026-10-09 に写しの workspace で、`parse` を付けた taffy で落ち、付けない taffy でこの 2 つがロックに入らないことを確かめた)。
   - 2 つの license の一方を選ぶものは、選んだ側を検査の表に書く。M6 の cosmic-text が引く self_cell(Apache-2.0 OR GPL-2.0-only)は Apache-2.0 を選ぶ。GPL-2.0-only は GPL-3.0 と組めない。今のロックの r-efi(MIT OR Apache-2.0 OR LGPL-2.1-or-later。getrandom の UEFI のターゲットだけの依存で、Linux ではビルドしない)は MIT を選ぶ。
   - C# の Microsoft.CodeAnalysis.CSharp 5.9.0、Microsoft.CodeAnalysis.Common 5.9.0、Microsoft.CodeAnalysis.Analyzers 5.9.0-1.26328.17 は MIT(各 nuspec の `<license type="expression">`)。C# の依存はこの検査の外(m3-plan 3 の 44 は cargo の依存だけ)で、ADR-007 の M3-0 の追記 2 の表に記録し、版は lock で固定する。配るときは、Common と CSharp のパッケージの `ThirdPartyNotices.rtf` も表記の束に入れる(表記の束は M4 の後。m3-plan 11 章)。

## 追記: M3-0 の Z10(2026-10-09)

M3 実装計画の Z10(3 の 40、2.1 の 7)と、M2 の完了でのユーザーの決定の追記の 2 と 3 を入れた。決定は変えない。

1. **`REUSE.toml`**: 木の根に置いた(REUSE の仕様 3.3 の形、`version = 1`)。自分のタグを持てないファイルのライセンスを GPL-3.0-or-later と書く。
   - コメントの書けない JSON: `policy/global.json`(と 2026-10-21 に足したリポジトリの根の同じ `global.json`)、`policy/*/packages.lock.json`(今は 5 つ)、`proto/kokewm/policy/v1/conformance/*.json`(今は 14 本。2026-10-14、M4 の波 5 で段 2 の 3 本を足して 17 本)。(2026-12-10)MIT の側(SDK、Wire、既定のパッケージ、Translate)の lock と `proto/` の JSON は、MIT の注釈に移した(下の 2026-12-10 の追記の 3)。
   - 生成したコード 2 つ: `crates/koke-policy/src/wire/kokewm.policy.v1.rs`(prost-build)と `policy/Koke.Policy.Wire/Generated/Policy.g.cs`(protoc)。生成物にはタグを足さない(`tests/generated.rs` と `check-cs.sh` が生成し直して比べるため。決定の追記の 2)。(2026-12-10)`Policy.g.cs` は MIT の注釈が名指しで覆う(下の 2026-12-10 の追記の 3)。
   - 著作権の行(`SPDX-FileCopyrightText`)は書かない。kokeWM のファイルはどれも著作権の行を持たず、タグはライセンスだけなので、REUSE の仕様に木の全体が合うことは目指していない(`reuse lint` は回さない)。(2026-12-10)利用者が写して使う 14 のファイルは著作権の行を持ち、MIT の注釈も著作権の行を書く(下の 2026-12-10 の追記の 3)。`reuse lint` は今も目指さない。
2. **SPDX の欠けで落ちる検査**(`scripts/check-spdx.sh [ROOT]`。`check.sh` が回す)。(2026-12-10)場所ごとのライセンスの規則、glob ごとの古さ、`**` だけで覆われたソースの落ち、MSBuild の引き込みの規則を足した(下の 2026-12-10 の追記の 4)。
   - 見るもの: git が追う、または追いうる(無視されない)ファイル。門は `git add` の前に回るので、まだ追っていない新しいファイルも見る。そのうち、名前で選ぶソース(Rust、C、C#、GLSL、シェル、Python、`.proto`、MSBuild の `.csproj`、`.props`、`.targets`、`.slnx`、JSON、`.conf`)と、`#!` で始まるファイル。照合の追記の 2 の「手で書いたソース」に、JSON と生成物を足した範囲。
   - 落ちるもの: 先頭の 5 行にタグの行(行全体がコメントで、`SPDX-License-Identifier:` と空でないライセンスの式。文字列の中やコードの後のタグは数えない。2026-10-10、CP-M3-0 の見直しの C4-10。タグの行はファイルの頭のコメントの中に限る: `#!` の行、XML の宣言、空行の後で、そのファイルの種類のコメントでない最初の行(コメントの終わりの後にコードが続く行も)より前。複数行の文字列の中のタグも数えない。2026-10-10、CP-M3-1a の見直しの D4-07)がなく、`REUSE.toml` も覆わないファイル。ライセンスを書かない注釈(その注釈は何も覆わない)と、どのファイルにも当たらない注釈(古くなった注釈)。注釈の `path` は仕様の glob(`*` はディレクトリの中、`**` はまたぐ)。
   - 見ないもの: `third_party/`(写しの木。それぞれの LICENSE。照合の追記の 3)、`docs/research/evidence/`(スパイクのコード。決定の追記の 3)、文書(Markdown)、設定(TOML)、データと記録(SPIR-V、EDID、ログ)。
   - 試験(e2e の crate の純粋な試験 `spdx_tags`。`check.sh` の中で走る): 自分の git の木で、タグのない見本(Rust、拡張子のないスクリプト、C#、`.csproj`、JSON、GLSL と、6 行目にタグのある Rust)で落ちる(赤は検査を書く前に確かめた。スクリプトがないので落ちた)。`REUSE.toml` が覆うもの(`**` の glob を含む)、範囲の外のもの、git が無視するもので通る。ライセンスのない注釈と古い注釈で落ちる。workspace そのものが通る。
   - 入れたときの木(8f81df3 と Z10)で、タグがなく `REUSE.toml` が覆うのは上の 22 のファイルだけで、ほかのソースはどれもタグを持っていた。

## 追記: CP-M3-0 でのユーザーの決定(2026-10-10)

CP-M3-0 の Codex の見直し(`docs/design/m3-codex-review.md`)の 8 章と m3-plan 12.1 の問いに、ユーザーが「全部おすすめで」と答えた。この ADR に関わるもの。決定は変えない。

1. **確定**: 追記 M3-0 の 3(X5 の結果。Mutter の定義は本物の mutter 50.5 の introspection で読み、ネットの取得は要らない)と、追記 M3-0 の Z10(`REUSE.toml` と `check-spdx.sh`)を確定した。決定 5 の未確認の事項は閉じた。
2. **Mutter の名前と型の一覧の履歴**(見直しの C6-01 の後。記録の 8 章の 5): 外した `interfaces` の一覧(`x5.py` が XML から機械で写した、13 のインターフェースの名前と型)は、`m3` の 8bab43e(M3-0 の波 2)の `docs/research/evidence/m3-x5/logs/mutter/mutter-faces.json` に残る。履歴は書き換えない(推奨どおり。名前と型の一覧で、XML も doc の文も入っていない)。今の木からは 39e5aaa で外した。`main` は 2026-10-10 に `git merge --ff-only m3` で 6ab8dbd に進めたので、8bab43e は `main` の履歴にも入った。
3. 追記 M3-0 の 3 の「限り」(名前と型を仕様として使ってよいかの法の判断はしていない)は変わらない。

## 追記: M4 の N2(2026-10-10。wobbly の移植)

決定 3 の「Compiz 由来の wobbly.c(Novell の HPND 系許諾)」を、M4 の N2 で移した。決定は変えない。

1. **ファイルと出典**: `crates/koke-anim/src/wobbly.rs`。ばねの模型(4×4 の点、ばねの力、摩擦、質量、掴みでいちばん近い点を錨にすることと隣への蹴り)を、Wayfire の `plugins/wobbly/wobbly.c`(ユーザーの手元の写し、コミット 4c34a7bf。Compiz の wobbly.c を Wayfire が持ち込んだもの)から移した。Wayfire 自体は MIT だが、このファイルは Compiz の Novell の表記のまま。
2. **表記**: タグは `GPL-3.0-or-later AND HPND-sell-variant`(SPDX の HPND-sell-variant は「use, copy, modify, distribute, and sell … without fee」と Novell の名の広告の禁止の文。この表記と同じ形)。ファイルの頭に元の著作権の行(Novell 2005、Scott Moreau 2014)、許諾と保証の否認の全文、作者、「Spring model implemented by Kristian Hogsberg」を残し、kokeWM の変更(格子、持つ状態、上限、静止、錨)を書いた。M2 の追記 3 の `sockets.rs`(`GPL-3.0-or-later AND MIT`)と同じ扱い。(2026-12-10)このファイルは変えない。C# の写し `policy/Koke.Policy.Defaults/Wobbly.cs` は `MIT AND HPND-sell-variant` にした(元の表記は残す。下の 2026-12-10 の追記の 1)。
3. GPL のプロジェクトのコードは見ていない(決定 2)。Wayfire の wobbly の C++ の側(`wobbly.cpp`)は使っていない。

## 追記: M6 の U3(2026-10-23。koke-text の試験のフォント)

m6-plan 12 の 15 の (a)(J-402)と ADR-031 決定 20 のとおり、koke-text の試験はリポジトリに入れた 4 つのフォントの subset(`crates/koke-text/tests/fonts/`)だけを読む。

1. **ファイルと license**: Noto Sans の Regular と Bold(ラテンだけ。Copyright 2022 The Noto Project Authors)と Noto Sans CJK の JP と SC(ASCII と 4 つの漢字。© 2014-2021 Adobe)を fonttools の `pyftsubset` で切ったもの。どれも SIL Open Font License 1.1 で、Reserved Font Name はない(元のフォントの name の表と package の license の文で確かめた)ので、subset に元の名を残してよい。license の全文を `OFL.txt` として同じディレクトリに置いた(OFL の 2 の条件: 変えたものを配るときに license を付ける)。作り方、元の版、sha256 は同じディレクトリの `README.md`。
2. **表記**: フォントはコメントを持てないので、`REUSE.toml` の注釈(`OFL-1.1`、著作権の行 2 つ)が覆う(2026-12-11 の注: 注釈はフォントごとに分け、各 subset はそのフォントの行だけ、`OFL.txt` は行なし。下の追記「公開の前の出自の見直し」の 5)。`scripts/check-spdx.sh` はフォントを見ないが、注釈の glob がファイルに当たることは見る。
3. GPL-3.0-or-later の作品との組み合わせ: フォントは試験のデータで、製品のビルドに入らない(koke-text の `tests/` だけが読む)。OFL はフォントをソフトウェアと一緒に配ることを許す(OFL の 1 と 2)。
4. GPL のプロジェクトのコードは見ていない(決定 2)。koke-text の `KokeFallback` と組とラスタは、M6 P0 のスパイク(kokeWM の自前、`target/m6/p0/spike.patch`)と cosmic-text 0.19.0 の公開の API(MIT OR Apache-2.0)から書いた。

注(2026-11-06、M6 の R の作業者 PIX。m6-plan 付録 C の C-18、judgment-log 90.2): 5 つ目の subset `NotoColorEmoji.subset.ttf` を足した。Noto Color Emoji(Copyright 2022 Google Inc.、noto-fonts-emoji 2.057)の色の glyph 2 つ(U+1F7E5、U+1F7E6。CBDT)を、機械に入っていたフォントから入っている fonttools で切った(ネットワークなし)。license は同じ SIL Open Font License 1.1(package の `LICENSE` は `OFL.txt` とバイトで同じ)で、Reserved Font Name はない。1–3 はそのまま当たり、`REUSE.toml` に Google の著作権の行の注釈を足した。作り方と sha256 は同じ `README.md`。

## 追記: 公開の前の third_party の表記(2026-12-08)

リポジトリを GitHub で公開して AUR に出すにあたり、`third_party/` の写しのライセンスを、機械でも人でも読める形で書いた(ユーザーの依頼、2026-12-08)。決定は変えない。写しを本体のリポジトリに置いたまま公開することは ADR-002 の追記「GitHub での公開と AUR」。

1. **`REUSE.toml`**: `third_party/smithay/**`、`third_party/drm-ffi/**`、`third_party/wayland-backend/**` を MIT とする注釈を足した。著作権の行は、各 crate のライセンスのファイルにあるものだけを写した(Smithay は 2017 Victor Berger and Victoria Brekenfeld、wayland-backend は 2015 Elinor Berger)。drm-ffi の `LICENSE` は crates.io の版のまま著作権の行がないので、書いていない。kokeWM が書いた説明(`third_party/README.md` と各 crate の `README.md`)は、その後の注釈で MIT とした(REUSE 3.3 では、ファイルに当たる注釈のうち最後のものが使われる。どちらの注釈でもライセンスは MIT で、違うのは著作権の行だけ)。写しのファイルには、これまでどおりタグを付けない(M2 の完了の照合の 3)。`scripts/check-spdx.sh` は変えていない: `third_party/` のタグは見ないままで、注釈の glob がファイルに当たることだけを見る。(2026-12-11 の注: kokeWM の変更、lockless の部分、README の著作権の行を、後に置いた狭い注釈で足した。下の追記「公開の前の出自の見直し」の 5)
2. **`third_party/README.md`**(新しく足した): 写しの一覧(上流、写した版、ライセンス、各 crate の README)と、kokeWM の変更(各 `kokewm.patch`)も MIT であること、`third_party/` への変更は MIT で受け付けることを書いた。(2026-12-11 の注: 「著作権表示と許諾の全文は、各ディレクトリのライセンスファイルにあります」は drm-ffi と lockless の部分に合わなかったので直し、kokeWM の変更の著作権者と cosmic-comp の但し書きを足した。下の追記「公開の前の出自の見直し」の 5)
3. **ルートの `README.md` のライセンスの節**: 2 と同じことを書き、wayland-backend のライセンスのファイルへのリンク(`LICENSE` を `LICENSE.txt` に)を直した。移植したコードを含む本体の 4 つのファイル(`format.rs` と `sockets.rs` は MIT、`wobbly.rs` と `Wobbly.cs` は HPND-sell-variant。決定 3、M2 の完了の照合の 3、M4 の N2)も挙げた。

## 追記: ポリシーを書く側の MIT(2026-12-10。ユーザーの決定)

judgment-log 付録 A の C1(SDK とシェーダの見本のライセンス。J-7989、J-8274)に、ユーザーが 2026-12-10 に MIT を選び、範囲には「そこまでGPLにこだわるつもりはないので、いいかんじにしてください。`sim1222` でいいです」と答えた(著作権者の名は sim1222。judgment-log 150 章の J-12537)。範囲、表記、検査は勧めで決めた(J-12547–J-12552。ユーザーが覆せる)。

1. **決定 1 を分ける**: 本体は GPL-3.0-or-later のまま。ポリシーを書く側を MIT にする(J-12547):
   - `policy/Koke.Policy.Sdk/`(シェーダの ABI の header `Shaders/glsl/{plane,mesh,ui_fill}.glsl` を含む)、`policy/Koke.Policy.Wire/`(protoc の生成物 `Generated/Policy.g.cs` を含む)、`policy/Koke.Policy.Defaults/`(既定のパッケージ。`Wobbly.cs` は `MIT AND HPND-sell-variant` で、Novell と Scott Moreau の表記と kokeWM の変更の文はそのまま。J-12549)、`policy/Koke.Policy.Translate/`(source generator。生成したコードが既定のパッケージと利用者のポリシーに入る)、`proto/`(契約の `.proto`、適合の例、wire の試験のデータ、凍結の記述子)、`data/skel/`(利用者に写す雛形)、`policy/samples/`(UI の見本 4 つ)、`policy/Koke.Policy.Tests/Shaders/Samples/`(シェーダの見本 4 つ)、`crates/koke-ir/data/kir1-ops.txt`(KIR1 の命令表。SDK の DLL に埋め込まれる)。
   - 端を入れた訳: Translate と命令表は、GPL のままだと MIT の SDK と既定のパッケージが GPL のコードやデータを運ぶ。`proto/` はデータも含めて全部。
   - GPL-3.0-or-later のまま(J-12548。どれも覆せる): `crates/` の全部(Rust の生成した wire `kokewm.policy.v1.rs` と koke-ir の Rust を含む)、`policy/Koke.Policy.{Host,Compiler,Launcher,Default}`(kokeWM がポリシーを組んで回す実行ファイル。`Koke.Policy.Default` が skel の `Default.cs` を組み込むのは MIT から GPL への向きで、許される)、`policy/Koke.Policy.Tests/` のうち `Shaders/Samples/` の外(試験のポリシー、`Simulations/Jelly4.cs`、`Overview/SampleFrames.cs`。利用者の文書が指さない試験の入力)、`scripts/`、`docs/`(文書のタグは GPL のまま。ただし `docs/writing-shaders.md` と `docs/daily-use.md` のポリシーとシェーダのコードの例と、`docs/examples/` の設定とコードは MIT で使ってよいと各文書に書いた。2026-12-10 の見直しの直し、judgment-log J-12547、J-12567)、skel の外の `data/`(portal と xdg-desktop-portal-wlr の設定の見本を含む。短い設定で、利用者が広げてよい端)、共有のビルドの設定(`policy/Directory.Build.props`、`policy/nuget.config`、`policy/Koke.Policy.slnx`、2 つの `global.json`。DLL に入らない)、根のファイル。名のない新しい根のディレクトリも GPL(検査の既定)。Rust の `crates/koke-anim/src/wobbly.rs` は `GPL-3.0-or-later AND HPND-sell-variant` のまま。
2. **出自**: 作者と committer は全履歴で sim1222 だけ(MIT にした道のコミットにも共著者の trailer はない)。外から来たものは値、式、名だけ: Wayfire(MIT。値と、Compiz の HPND の表記つきの wobbly)、osu!framework(MIT。式を事実として読んだ。judgment-log 130 章の頭)、Sway(MIT。振る舞いの名)、easings.net(`Decorations/Props.cs` の cubic-bezier の 10 組、40 の数。曲線を表す数として事実として使い、サイトの表現(コードや文)は写していない。MIT にできるかはサイトのライセンスによらないと読んだ。2026-12-10 の見直しの直しで改めた: 前は「サイトのライセンスはネットなしでは確かめていない。ネットが許されたときに確かめる」と書いていた。念のためのサイトの確かめと、閉じた式の表に替える案は judgment-log 付録 A の「2026-12-10 の答えの波(150 章)の開いた点」の (9)。J-12567)。持ち主の GPL の Rust を C# で書き直したもの(`SimulationMath.Hypot` と koke-ir の hypot、`Wobbly.cs` と koke-anim の wobbly、`Overview/{Cube,Expo,Switcher}.cs` と app の overview、Translate の命令の番号と `IrOpTable` と koke-ir)は、持ち主が MIT で出す。元の Rust は GPL のまま。(2026-12-12 に足した。U1210#12)シェーダの ABI の GLSL の header(`Shaders/glsl/{plane,mesh,ui_fill}.glsl` の push の塊)も、持ち主の GPL の `crates/koke-render/shaders/plane.vert`、`plane.frag`、`mesh.vert` の push の塊に合わせて書いたもので、持ち主が MIT で出す。元のシェーダは GPL のまま(git log の作者と committer は、header と koke-render のシェーダのどちらも sim1222 だけ)。これからの決まり: コードを GPL の場所から MIT の場所へ移すのは、sim1222 だけが書いたコードに限る。MIT の側への変更は MIT で受け付ける(judgment-log J-12569)。
3. **表記**(J-12552): `LICENSES/MIT.txt`(MIT の文と `Copyright (c) 2026 sim1222`。文は Smithay の `LICENSE.txt` と著作権の行のほかはバイトで同じ)。この著作権の行は kokeWM の MIT の側だけのもの(ルートの `README.md` のライセンスの節と `REUSE.toml` の頭が範囲を書く)。`third_party/` の写しはそれぞれの LICENSE、`format.rs` と `sockets.rs` の MIT の部分とスパイクの XML はファイルの中の表記のまま。`COPYING` は根に残す。`REUSE.toml` の MIT の注釈(著作権の行つき)が MIT の場所の全部を覆い、タグを持てないもの(JSON、lock、`.frames`、凍結の記述子、skel の TOML、名指しの `Policy.g.cs`)にライセンスを与える。MIT の側の外の lock 5 つと 2 つの `global.json`、Rust の生成物は GPL の注釈に残した。利用者が写して使う 14 のファイル(GLSL の header 3、シェーダの見本 4、UI の見本 4、skel の `Default.cs` と `Policy.csproj`、`Wobbly.cs`)は、タグの次の行に `SPDX-FileCopyrightText: 2026 sim1222` を持つ(MIT は写しに表記が付いていくことを求めるので。追記 M3-0 の Z10 の 1 の「著作権の行は書かない」を、この 14 と MIT の注釈について改める)。ほかの 105 のファイルには行を足さない(文書が SDK の行の番号を引くため。著作権の行は `REUSE.toml` から)。skel の `config.toml`(利用者の `~/.config/kokewm/config.toml` に写される)も、この 14 の外の例外としてタグも行も持たない: 注にした既定の設定とその説明の注のファイルで(2026-12-12 に改めた。U1210#5: 前は「設定の鍵と値だけのファイル」と書いていたが、頭と各節に説明の文がある。例外は変えない)、`REUSE.toml` の MIT の注釈がライセンスと著作権の行を与える(写しには表記が付かない。2026-12-10 の見直しの直し、judgment-log J-12568)。`reuse lint` は今も目指さない。
4. **検査**(J-12550、J-12551): `scripts/check-spdx.sh` に場所の規則を足した。MIT の場所のタグは `MIT` か `MIT AND HPND-sell-variant` ちょうど、ほかの道では `GPL-3.0-or-later` 単独か `AND MIT` か `AND HPND-sell-variant` ちょうど(ほかのライセンスを足した式と OR の式は落ちる)。頭のタグはどれも見て(最初の 1 つだけでなく)、MIT の場所では頭より下のタグも落ちる。名のない道は GPL。`REUSE.toml` の注釈は覆うファイルの場所に合うこと(MIT の場所の外では、ソースと自分のタグを持つファイルを覆う注釈は GPL、ほかのファイル(文、man、フォント、データ)を覆う注釈も MIT でないこと。フォントの OFL-1.1 などほかのライセンスは通る)、MIT の場所のファイルはどれも kokeWM の著作権の行(`2026 sim1222` ちょうど)つきの MIT の注釈に覆われること、道(`path`)のない注釈は落ちること、古さは glob ごと、コメントの書けるソースは `**` のない glob で名指すときだけ覆う。MIT の場所の MSBuild のファイルが引き込むもの(Compile、EmbeddedResource、None、Content、AdditionalFiles、ProjectReference、Analyzer の Include と Update、Reference の HintPath、Sdk= のない Import)は MIT の場所の中だけで、`$(…)`(道のどこにあっても)で引くのはポリシーの DLL(SDK、Defaults、Wire、Translate、Google.Protobuf)だけ。暗に読まれる `policy/Directory.Build.props` は見ない。試験は `spdx_tags` の 3 つを足した(赤を確かめてから書いた)。(2026-12-10 の見直しの直し)道のない注釈、ほかの持ち主の著作権の行、場所の外の文や man を覆う MIT の注釈、道の途中の property の規則を足し、試験は見つけの理由まで見る(judgment-log J-12566)。追記 M3-0 の Z10 の 2 に注を付けた。(2026-12-12、judgment-log 151 章の CP3 の段 UL。U1210#5、#12)ライセンスの文の 2 つがなければ落ちる: `LICENSES/MIT.txt` と著作権の行 `Copyright (c) 2026 sim1222`、`LICENSES/kokeWM-policy-exception.txt`(下の 5)とその表題の行(試験 `spdx_tags::the_check_requires_the_license_texts`)。(2026-12-12、judgment-log 151 章の CP3 の段 US。U1210#4、#6–#8)検査を締めた。(1) MSBuild: MIT のプロジェクトが引き込むファイル(Sdk= のない Import と、MSBuild が暗に引き込む、上でいちばん近い `Directory.Build.props` と `Directory.Build.targets`、その中の Import)の項目は、プロジェクトの dir から解く(MSBuild の解き方。前は引き込まれたファイルの dir からで、プロジェクトからは場所の外を指す `../` が通った)。前からの読み(MIT の場所の MSBuild のファイルは、どれも自分の dir から)も残すので、引き込まれるファイルの項目は両方の dir から場所の中であること(ほかの MIT の dir の `.props` を引き込むと、片方だけで落ちうる。閉じる向き)。暗の引き込みが MIT の場所の外なら property だけを持つこと(今の `policy/Directory.Build.props` はそう)。上の「暗に読まれる `policy/Directory.Build.props` は見ない」は改めた。道の symlink はたどって解き、MIT の場所の symlink は落ちる(SDK のプロジェクトの glob がたどりうる)。property を通して引けるのは skel のちょうどの 3 つ(Reference の HintPath の `$(KokePolicyLibDir)/Koke.Policy.Sdk.dll` と `$(KokePolicyLibDir)/Koke.Policy.Defaults.dll`、Analyzer の `$(KokePolicyLibDir)/Koke.Policy.Translate.dll`)だけ(前は名の終わりがポリシーの DLL ならどの項目でもよく、Wire と Google.Protobuf も通った)。(2) MIT の場所の著作権の行は、覆う注釈のうち最後のものから読む(REUSE 3.3 のとおり。前はどれか 1 つ)。根より下の `REUSE.toml` と `.license` のファイルは、読まずに落とす。(3) 頭より下のタグは、頭と同じタグの行(コメントだけの行)として読む(前は文字の並びで、MIT の場所の C# の文字列の中も落ちた)。MIT の場所の外でも、ソースの頭より下のタグの行は GPL の式であること(文書はコードの囲みに見本の頭を見せうるので、ソースだけ)。(4) `REUSE.toml` は `version = 1` を求める。ライセンスの式 1 つの並びはその式として読み、2 つ以上の並びと `**/` を持つ glob は落ちる(REUSE が `**/` を 0 個の dir に合わせるかはネットなしで確かめられず、検査は決めない)。MIT の場所の外の注釈は、大小文字や OR によらず MIT を名指せば(GPL の 3 つの式のほか)落ちる。試験は `spdx_tags` に 4 本(赤から。8 つの留めは変異で赤。2026-12-13 に 7 から正した、151 章の CP3 の見直しの TDR-8)。
5. **GPLv3 §7 の追加の許可**(J-12553。2026-12-12 に改めた: 前は「決めていないこと」で、ユーザーへの問いだった。ユーザーが 2026-12-10 に「付ける (Recommended)」と答えた。judgment-log 151 章の CP3 の段 UL): 持ち主(sim1222。kokeWM の GPL のコードの著作権者)は、本体の GPL-3.0-or-later に GPLv3 §7 の追加の許可を 1 つ付けた。文は `LICENSES/kokeWM-policy-exception.txt`(英語。下書き `target/m8/u1210/a/s7-permission-draft.txt` からの 5 つの違いは judgment-log 151 章の段 UL の J-12718。文の最後の形は 2026-12-13 にユーザーが承認した(judgment-log 151.1 の J-12680。sha256 `6b80eecd…`、`target/m8/cx151/s7/final-proposal.txt` と同じ))。MIT の側の SDK(シェーダの ABI の header `koke/*.glsl` を含む)、Wire、既定のパッケージ、Translate、契約(`proto/`)、KIR1 の命令表だけを通して kokeWM とやりとりするポリシー(kokeWM のコンパイラが組み、ホストが動かす C# のソース)とシェーダ(合成器が確かめ、読み込み、描くもの)は、kokeWM の GPL の部分(ポリシーのホスト、コンパイラ、ランチャーと合成器)が組み、読み込み、リンクし、動かし、描いても、好きな条件で配ってよい。kokeWM と一緒に配るときも好きな条件で配ってよく、そのときは kokeWM 自身を GPL-3.0-or-later とこの許可のまま配る。本体(kokeWM の GPL のコード)を変えたものと、そのコードから取ったコードには及ばない。写しから許可を外してよく、変えた版に広げてもよい(広げなくてもよい)。形: 各ファイルの SPDX タグは変えない(`GPL-3.0-or-later WITH …` の式にしない)。許可はそのファイルに 1 度だけ書き、ルートの `README.md` のライセンスの節、`REUSE.toml` の頭、この ADR が名指す。ファイル自身はタグを持たない(`COPYING` と `LICENSES/MIT.txt` と同じライセンスの文)。`scripts/check-spdx.sh` はそのファイルと表題の行を求める(上の 4)。J-073 の読み(配るときの一体のプログラムはどちらでも GPL)は、この許可の条件に合うポリシーとシェーダには当たらない(許可の文のとおり)。PolicyCompiler が利用者の組みに入れる `GlobalUsings.g.cs`(7 行の `global using`)は今も些細なものと見る。前の文(問いのとき): 「持ち主が本体(Host、Compiler、Launcher と合成器)に GPLv3 §7 の追加の許可を付け、MIT の側に向けて書いたポリシーとシェーダを、kokeWM が組み、読み込み、描くとき(と一緒に配るとき)に GPL でなくてよいとするか。許可は持ち主の行いで、出した後は取り消せないので、勧め(付ける)を問いにして、木には書かない」。
6. **写した後のもの**: 前に利用者の `~/.config/kokewm/policy/` へ写した skel は、古いタグのまま残る(利用者のファイル。kokeWM は写しを 1 度だけ作り、後で比べも書き換えもせず、知らせも出さない)。配る形(PKGBUILD の license、`/usr/share/licenses` に置く文、HPND の表記、`third_party/` の MIT の表記)は system-install の作業の持ち物。(2026-12-12、151 章の CP3 の段 UL)置く文には `LICENSES/kokeWM-policy-exception.txt`(上の 5)も入る(`COPYING`、`LICENSES/MIT.txt`、Wobbly の HPND の表記と並べて)。`scripts/stage.sh` とインストーラ(`scripts/install-session.sh`。持ち主の手元のもの)は文を置かないまま。(2026-12-13、judgment-log 152 章)system-install の notices bundle は、`data/licenses/kokewm/INDEX.tsv` の行として、この文を `kokewm/kokeWM-policy-exception.txt`(`LicenseRef-kokeWM-policy-exception`)に置き、`README.txt` の頭の段落がこの許可を言う(system-install の枝はこの文の前に分かれ、マージまで置いていなかった)。`LICENSES/MIT.txt` は前から `kokewm/policy-MIT.txt`、Wobbly の HPND の表記は `kokewm/compiz-wobbly.txt`。`COPYING` は bundle に入らない(入れるかは残り)。

## 追記: 公開の前の出自の見直し(Smithay 24647fc8。2026-12-11)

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

## 参照

- [設計書 §0 ユーザー決定事項、§2.6 ライセンスとコードの出自、§9 リスクと対策](../design/architecture-proposal.md)
- [open-questions-and-changelog.md の Q1](../design/open-questions-and-changelog.md)
- [docs/research/01-smithay-base.md](../research/01-smithay-base.md)(Pitfalls: ライセンスの罠、AI.md)
- [M0 実装計画](../design/m0-plan.md)(workspace: SPDX と license)
- [M3 実装計画](../design/m3-plan.md)(3 の 14、3 の 44、3 の 45、決めること 1、5 章の Z11)
- ADR-002(Smithay の追従と patch)、ADR-007(依存とライセンスの検査)、`third_party/smithay/README.md`
