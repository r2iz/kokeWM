# ADR-002: Smithay の追従方針

- ステータス: 一部置き換え済み(決定 2 → ADR-025、2026-10-09)。ほかの決定は承認済み(2026-09-29)。**patch 9–13 は 2026-11-20 にユーザーが承認した**(M7 のマージの問いの Q5 の (a)。judgment-log 121.10 の J-8263。下の各追記の注。この行の「ユーザーの承認待ち」はそれまでの状態)。**patch 14–17 と wayland-backend の写しの patch は 2026-11-26 にユーザーが承認した**(「全部承認」。judgment-log 143.1 の J-11001。下の各追記の注。この行の 14–16 と wayland-backend の「ユーザーの承認待ち」はそれまでの状態)。M1a、M2(F4 の後)、drm-ffi の写しと patch の追記は M2 の完了(2026-10-08)で実装と照らして確定。追記 M3-0 の Z1(2026-10-09。rev を cf43a02 に上げ、patch 6 と 7 を足した)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。M3 の波 2 の patch 9 の追記(2026-10-10。cursor session の duplicate_session)あり(patch 9 はユーザーの承認待ち)。CP-M3-1a の patch 10 と 11 の追記(2026-10-10)あり(patch 10 と 11 もユーザーの承認待ち。patch 9 と一緒に聞く)。CP-M3-1b の patch 12 の追記(2026-10-10。security-context の `invalid_listen_fd`)あり(patch 12 もユーザーの承認待ち。9–11 と一緒に聞く)。M4 の始めの上げ(上げなし)の追記(2026-10-10)あり。M5a の始めの上げの追記(2026-10-15。rev 8a27023、patch 1–12 を当て直し、外したものなし)あり(CP-M5a-0 で確かめる)。M5a の P2 の patch 13 の追記(2026-10-15。非 modeset だけの VRR の `try_vrr_without_modeset`)あり(patch 13 もユーザーの承認待ち。9–12 と一緒に聞く。CP-M5a-P で形を受け入れた)。M5b の始めの上げの追記(2026-10-16。rev 023b78b、patch 1–13 を当て直し、外したものなし)あり(CP-M5b-1 で確かめる)。M6 の始めの上げの追記(2026-10-22。rev 24647fc、upstream の 1 コミットは写す範囲の外の `DCO.md` だけ、patch 1–13 を当て直し、外したものなし)あり(CP-M6-0 で確かめる)。M8 の普段使いの Smithay の patch 14–16 の追記と wayland-backend の写しと patch の追記(2026-11-24。Firefox が落ちた件。judgment-log 135 章)あり(**どれもユーザーの承認待ち**。出どころ A で入れた。2026-11-26 に承認した)。M8 の普段使いの Smithay の patch 17 の追記(2026-11-26。オーバーレイの面の要素の stand-in が主張する所の damage を消す。他の機械とユーザーの Arc で Firefox などがセッションを止めた件。judgment-log 143 章)あり(ユーザーが承認した)。M8 の Codex の見直し R の W4 の追記(2026-11-27。wayland-backend の patch 3 を足し、Smithay の patch 15 の中身を変えた。R の C6-2 と C6-1。judgment-log 145.3)あり(**どちらも入れる前の 2026-11-26 にユーザーが承認した**: R の問い 4、judgment-log 145.1 の J-11131)。M8 の Codex の見直しの W5 の Smithay の patch 18 の追記(2026-11-28。自分を相手にした wl_subsurface の並べ替えを `bad_surface` にする。m8-cpu の Codex の再見直しの RC-08。judgment-log 145.5 の J-11273–J-11277)あり(**入れる前の 2026-11-28 にユーザーが直すと決めた**: 上流には報告しない。judgment-log 145.1 の J-11269)。M8 のユーザーの枝の Smithay の patch 19(2026-12-01。`xdg_toplevel_icon_v1` のバッファの候補と破棄の hook に上限を置き、凍ったアイコンを変える要求と正でない尺度を protocol の誤りにする)は、ユーザーの枝 `sim1222/fix-kokewm-core-review` のユーザーの署名のあるコミット(8eb56e68。`m8-cx` では f4b69036)が書いた(追記の節はない。中身は `third_party/smithay/README.md` の 19)。**ユーザー自身の変更なので、決定 4 の承認はそれで足りる**(judgment-log 145.7 の J-11365)。後の patch(W7 から)は 20 から数える。M8 の普段使いの Smithay の patch 20–21 の追記(2026-12-06。mako の通知のクリックで窓にフォーカスが当たらない件。judgment-log 148 章)あり(20 はユーザーの答え「KM1+KM2+KM5 (Recommended)」が決めた: 出どころ U、148.1 の J-12268。**21 はユーザーの承認待ち**: 出どころ A で入れた。**2026-12-07 にユーザーが承認した**: 「承認する (Recommended)」、148.8 の J-12336)。後の patch は 22 から数える。**upstream へは出さない**(2026-12-10。ユーザーの決定: patch の提出も不具合の報告も基本的にはしない。下の追記「upstream へは出さない」、judgment-log 150 章の J-12538、J-12559)。M8 の Codex の見直しの直しの波の Smithay の patch 22 の追記(2026-12-10。i32 の外に popup を置く positioner を `xdg_wm_base.invalid_positioner` にし、置き場を 64 ビットで計算する。SHOT-A#1。judgment-log 151 章)あり(**入れる前の 2026-12-10 にユーザーが承認した**: 「承認する (Recommended)」、151.1 の J-12572。上流には出さない)。後の patch は 23 から数える。同じ波の Smithay の patch 23 の追記(2026-12-11。クライアントの数が Smithay の assert、overflow、`unwrap` に届く所を、誤りで断るか、誤りのない要求では無害に受ける。CP1 の見直しの A1 と掃除の N1–N5、P1–P5。judgment-log 151 章)あり(**入れる前の 2026-12-11 にユーザーが承認した**: 「patch 23 で断る+掃除 (Recommended)」と「全部入れる (Recommended)」。上流には出さない)。後の patch は 24 から数える。

## 背景

- kokeWM は Smithay の上に作る。プロトコル、DrmCompositor、OutputDamageTracker などを使い、Vulkan レンダラやエフェクトは kokeWM 側に置く(ADR-003)。
- crates.io の最新 0.7.0(2025-06-24)には、framebuffer-effect API、ext-image-copy-capture、ext-background-effect、Dispatch2、2026 年のリーク修正群(#1929 WeakWindow、#2080 など)が含まれない【事実】。
- 主要な Smithay 製コンポジタはフォークしていない【事実】。
  - niri は git rev でピン留めし、cosmic-comp は `[patch.crates-io]` で rev を当てている。どちらも 2–6 週ごとに master に追従している。
  - pinnacle は 2026-02 の rev のまま数か月遅れている。遅れるほど移行がまとめて重くなる。
- upstream は約 450 コミット / 15 か月のペースで進み、API も頻繁に変わる(Dispatch2 への移行、`RenderElement::draw` の引数追加など)。
- 必要な拡張点(Renderer 系トレイト、framebuffer-effect、`Cacheable`、pre/post commit hook、blocker)は公開 API に揃っている。
- Smithay の AI.md は AI 生成コードの開示を求め、そうした貢献を強く非推奨としている【事実】。

## 決定

1. **upstream master を git rev でピン留めする。** 初期値は `928d4a9b222b2adcd739a2c60caf3e8f304a45a5`。
   - `[workspace.dependencies]` に `default-features = false` で置く。
   - features は smithay を使う crate だけが指定する(workspace 側に書くと全メンバーが継承するため)。M0 では `kokewm-core` だけが `wayland_frontend` と `desktop` を指定する。
   - 有効にしない feature: `renderer_gl`、`renderer_multi`、`backend_winit`(renderer_gl を強制する)、`use_system_lib`(ImportAll に ImportEgl が必要になる)、`xwayland`(Xwayland は satellite に任せる)。
   - ユーザーのローカル clone(85f83ab、143 コミット遅れ)は使わない。
2. **rev は小刻みに上げる。**(ADR-025 が置き換えた。今の規則はマイルストーンの始めごとの上げで、週次のカナリアは作らない)
   - 2–4 週ごとに、rev の更新だけを行う専用のコミットで上げる。
   - 週次の CI カナリアで、upstream HEAD に対してビルドとテストを回す。
3. **ソフトフォークはブロッカーが出たときだけ作る。ハードフォークはしない。**
   - ソフトフォークは `[patch."https://github.com/Smithay/smithay.git"]` で `sim1222/smithay` の `kokewm` ブランチを当てる。この 1 節を消せば元に戻せる。
   - ブランチは、ブロッカーが出るまで作らない。
   - 候補と、それが必要になる条件は設計書 §3.1 の表のとおり(コネクタ色状態の型付き API、VK を KeyRouter に通すパッチ、async page flip / tearing-control、プレーンの COLOR_PIPELINE、VK を入力デバイスとして扱う PR #2159)。
4. **upstream へのパッチ提出は前提にしない。** AI.md のため、ソフトフォークのパッチは長く残る想定で小さく保つ。 (2026-12-10: 出さない(基本的には)。下の追記)

## 検討した代替案

- **crates.io の 0.7.0**: 再現性は高いが、必要な機能とリーク修正がない。後から移行すると一度に大きな API 更新になる。
- **ハードフォーク**(Smithay を取り込んで自由に変える): 中核のトレイトを変えられるが、upstream の変更を手で取り込み続けることになり、一人では追従できない。リーク修正や upstream の Vulkan / HDR の作業も失う。
- **Smithay を使わない**(jay の路線): 約 24 万行の自前実装になり、kokeWM の差別化要素(エフェクト、HDR、キャプチャ)が大きく遅れる。
- **upstream のドラフト PR #2165(VulkanRenderer)をソフトフォークで取り込む**: 非常に初期の段階で、大きく書き直される見込みがあり、リベースの負担が大きい。6–12 か月後に再評価する。

## 結果

- 良い点
  - フォークの保守がない。upstream のリーク修正や新機能をそのまま得られる。
  - kokeWM 固有のものを kokeWM 側に置くことになり、モジュールの境界がはっきりする。
- 悪い点・影響
  - rev を上げるたびに API の変化に追従する作業が出る。小刻みに上げ、カナリアで早めに知ることで、1 回あたりの量を抑える。
  - Smithay 内部の変更が必要な不具合では、ソフトフォークを作るまで止まる。候補と回避策を先に列挙しておくことで備える。
  - DrmCompositor へのパッチは衝突しやすいので、ソフトフォークを作る場合も最小にする。

## 追記: M1a(2026-09-29)

M1a 実装計画の第 4 版に基づく草案。M1a の完了(CP5)で、実装と照らして確定する。

- M1a で使う features と、有効にしない features の一覧(決定 1 を広げたもの。`renderer_glow`、`renderer_pixman`、`backend_x11`、`backend_egl`、`backend_vulkan` を足した)と、その検査は、ADR-007 の追記の 8 にある。rev は `928d4a9b` のまま変えない。

## 追記: M2 の F4 の後(2026-10-05。2026-10-08 に M2 の終わりに合わせて改めた)

- ピンは kokeWM の patch を運ぶようになった。決定 3 の最初のブロッカーで、ユーザーの決定(2026-10-05「Smithay に Drop を足す」。m2-plan 15.6 の F4): 928d4a9 は、クライアントが壊した drm-syncobj のタイムラインの syncobj の handle を消さず、長いセッションでカーネルの中に溜まる。
- 形は決定 3 の `sim1222/smithay` のブランチでなく、同じ rev の crate(ビルドに要るものだけ)を patch つきで写した `third_party/smithay/` で、workspace の `[patch."https://github.com/Smithay/smithay.git"]` が `smithay = { path = "third_party/smithay" }` を当てる。`sim1222/smithay` のブランチは作っていない。理由: ネットなしでビルドでき(`Cargo.lock` の smithay は path の項目になり、他の依存は同じ版のままオフラインで解ける)、patch が同じ木でレビューされる。戻すのは決定 3 と同じく、その節と写しの木を消すこと。`[workspace.dependencies]` の git と rev は変えない。
- patch は `third_party/smithay/kokewm.patch` の 5 つで、どれも upstream に出せる形にした(決定 4 は変えない。出すかどうかはユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記))。1 と 2 は 2026-10-05 の決定の下で波 6 で当て、3 と 4 は 2026-10-07 にユーザーが「入れる」と決めた。5 は 2026-10-08 にユーザーが M2 の Codex の見直しの UD1 を推奨のまま決めた(patch を足して直し、仕様どおり破棄の次の commit でサーバ側の装飾を外す)。同じ日、直しの波の見直し(R)の R-02 で 5 を広げ、破棄で装飾の configure の印も戻すようにした(直しの波 3。同じ B6-05 の筋道を閉じる直しとして当てた。この広げが上の決定に入るかは、マージのときにユーザーに確かめる。`docs/design/m2-codex-review.md` の 12 章)。
  1. import したタイムラインの syncobj を最後の点とともに壊す Drop(`src/wayland/drm_syncobj/sync_point.rs`)。m2-plan 15.6 の F4。
  2. 同じ wl_buffer を新しい点で commit し直したときの release point(`src/backend/renderer/utils/wayland.rs`。928d4a9 は GPU の完了を待たずに signal した)。m2-plan 15.7。
  3. xdg_popup を壊した後の wl_surface の commit で、popup の pre-commit の hook が ERROR「surface missing from known popups」を書かない(`src/wayland/shell/xdg/mod.rs`。S5 の s5-desk、dolphin。m2-plan 15.9)。
  4. blocker が止めたまま surface ごと落ちた commit の release point を signal する `DrmSyncobjCachedState` の Drop(`src/wayland/drm_syncobj/mod.rs`。S6a の s6-media で mpv が終わらなかった。m2-plan 15.10)。
  5. `XdgDecorationHandler` に既定で何もしない `decoration_destroyed` を足し、クライアントが zxdg_toplevel_decoration_v1 を壊したときに呼ぶ(`src/wayland/shell/xdg/decoration.rs`。928d4a9 は handler に知らせず、kokeWM はサーバ側で装飾していた窓に装飾を残した。プロトコルの違反。M2 の Codex の見直しの B6-05)。足したのはフック 1 つと、破棄で装飾の configure の印(`initial_decoration_configure_sent`)を戻すこと(最初の buffer の前に作り直した装飾にも configure が届く。Codex の見直しの R-02)で、「次の commit」の状態は kokeWM の `app::decoration` が持つ。B6 の仕分けの確かめ役の調べ(2026-10-08)では upstream の master にもなく、rev を上げても当て直す見込み。
- 由来、試験、残した端、外し方は `third_party/smithay/README.md`。`check.sh` は patch が写しの木から逆に当たることを確かめる。
- rev を上げるときは、upstream が同じ直しを入れていれば写しと節を消し、入れていなければ新しい rev を同じ範囲で写して patch を当て直す。
- 決定 2 の週次のカナリア(upstream HEAD に対するビルドとテスト)は作っていない(CI を回すリモートもまだない)。rev は 2026-09-29 の 928d4a9 のまま。カナリアは M3-0 の Smithay の rev の更新で、その形と一緒に扱う。

## 追記: drm-ffi の写しと patch(2026-10-08。M2 の Codex の束 B3)

- 決定 3 のソフトフォークの規則(ブロッカーが出たときだけ作る、1 節を消せば戻せる、patch を小さく保つ)を、Smithay の下の drm-ffi にも当てる。ユーザーの決定(2026-10-08。B3 の仕分けの UD1 を推奨のまま「(a) 写して patch を当てる」)。
- ブロッカー: drm-ffi 0.9.1 の `get_connector` は、大きさを問う GETCONNECTOR に、不変の束縛 `tmp_mode` から作ったポインタを書き込み先として渡す。見える mode がちょうど 1 つのコネクタではカーネルがそこに書き、言語の UB になる(B3-01。確かな critical)。同じ形の 2 回の ioctl の包み(`get_properties`、`get_resources` など)は、2 回の間に数が増えると `Vec::set_len` を capacity の先へ進める(B3-02)。呼び手は kokewm-core(`backend/tty/card.rs`、`kms.rs`)と、直接と drm 0.14.1 を通した Smithay で、kokeWM の側だけでは閉じられない(ADR-014 の決定 2 で kokewm-core に unsafe を置けず、自前の ioctl にしても drm-rs と Smithay の呼び出しが残る)。upstream の drm-rs の develop(2026-10-08 に見た)も直っていない。
- 形は Smithay の写し(上の追記)と同じ: crates.io の 0.9.1 の `.crate` の中身をそのまま `third_party/drm-ffi/` に写して `kokewm.patch` を当て、workspace の `[patch.crates-io]` の `drm-ffi = { path = "third_party/drm-ffi" }` が、kokewm-core と Smithay の直接の依存と、drm 0.14.1 の依存をそこへ向ける。戻すのは、その行と写しの木を消すこと。依存の側の扱いは ADR-007 の追記(drm-ffi の写し)。
- patch はどれも MIT で upstream に出せる形にした(決定 4 は変えない)。 (2026-12-10: 出さない(基本的には)。下の追記)
  1. `tmp_mode` を `let mut` にし、`addr_of_mut!` で渡す。
  2. 2 回の ioctl の包み 10 個は、受け皿に入りきらない数が返ったら測り直して問い直し(満たす呼び出しは 8 回まで。超えたら `EAGAIN`)、カーネルに渡す property の数を ID と値の受け皿の capacity の小さい方にし、書き込み先を `as_mut_ptr` から取る。
  3. 試験の継ぎ目(crate 自身の試験のビルドだけ、ioctl を偽のカーネルへ渡す)と試験 25 本。1 の UB は Miri でしか見えない。Miri は入れないとユーザーが決めた(2026-10-08。ネットの取得を避ける)ので、コードとカーネルの読み合わせで確かめた。
- 入れなかったもの: `get_connector` の「2 回同じ数が返るまで」の loop の上限(B3-09。推測のまま。UD1 の 3 を推奨のまま「入れない」)。M3-0 の Z1 で upstream を見直す。
- kokewm-core の側の B3-02 の局所の緩和(Codex の見直しの波 1 の作業者が用意した案)は当てていない。本当の直しは上の patch の 2 で、kokewm-core と Smithay と drm-rs の呼び出しをまとめて直す。
- 由来、試験、外し方は `third_party/drm-ffi/README.md`。`check.sh` は patch が写しの木から逆に当たることを確かめ、写しの試験(`cargo test --offline -p drm-ffi`)を回す。
- Smithay の rev を上げるとき(Z1)、新しい rev が drm や drm-ffi の版を動かしたら、新しい版を同じ範囲で写して patch を当て直す。upstream が同じ直しを入れていれば、写しと行を消す。
- upstream(Smithay/drm-rs)へ報告するかどうかは、ユーザーがマージの後に決める(2026-12-10: 報告しない(基本的には)。下の追記)(決定 4。UD1 の 2 を推奨のまま)。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、HEAD(96b6baf)のコードと照らした。決定と上の追記の事実はコードのとおり。決定は変えない。

1. **ピン**(決定 1): `[workspace.dependencies]` の smithay は git の rev `928d4a9b…` と `default-features = false` のまま(2026-09-29 から上げていない)。`[patch."https://github.com/Smithay/smithay.git"]` が `third_party/smithay` を当て、`Cargo.lock` の smithay は source のない path の項目。
2. **features**(決定 1、ADR-007 の追記 M1a の 8): smithay を使う crate は kokewm-core だけで、`wayland_frontend`、`desktop`、`backend_drm`、`backend_gbm`、`backend_session_libseat`、`backend_libinput`、`backend_udev` を選ぶ。有効にしない一覧は `check-deps.sh` が製品と `--all-features` の両方で見て、HEAD で通る。Xwayland は Smithay の `xwayland` を使わず xwayland-satellite に任せ、X のソケットだけを Smithay の `x11_sockets.rs` から移植した(`app::xwayland::sockets`。ADR-001 の追記)。
3. **patch**: `third_party/smithay/kokewm.patch` は、追記 M2 の 1–5 の 5 つのファイルだけを変える。`third_party/smithay/README.md` の 8 つの試験はどれもある。drm-ffi の写しは、包み 10 個、`FILL_ATTEMPTS = 8`、試験 25 本で、上の追記のとおり。`check.sh` が両方の patch の逆当てと、drm-ffi の試験を回す。
4. **決定 2 は実際と合っていない**: rev は 2026-09-29 から上げておらず(2–4 週の周期の中ではある)、週次のカナリアはない(追記 M2 の最後の項目)。m3-plan の 3 の 2 は、週次のカナリアをやめてマイルストーンの始めごとに上げる(M3-0 の Z1)と書き、決定 2 を改めるとしている。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

照合でユーザーに回したもの(案は git の外の `target/premerge/adr-status-proposal.md` の A2 と A3)に、ユーザーが推奨どおりに答えた(2026-10-09、「全部すすめで」)。

1. **決定 2 は新しい ADR で置き換える**(照合の追記の 4): 上げの周期(2–4 週ごと)と週次のカナリアは、M3-0 の Z1(Smithay の上げ)で書く新しい ADR に置き換える。中身は m3-plan の 3 の 2(週次のカナリアをやめ、マイルストーンの始めごとに上げる。CI を回すリモートがなく、取得のたびにネットが要るため)。m3-plan の「ADR-002 の決定 2 を追記で改める」は、README の規則(決定を変えるのは新しい ADR)に合わせて改めた。その ADR を書いたら、この ADR のステータスを「一部置き換え済み(決定 2 → ADR-NNN)」にする。それまでは、照合の追記の 4 のとおり、決定 2 は実際と合っていない。
2. **R-02 の patch 5 の広げは、2026-10-08 の決定に入る**(決定 3、追記 M2 の 5): 破棄で装飾の configure の印(`initial_decoration_configure_sent`)も戻す広げは、M2 の Codex の見直しの B6-UD1 の (a)(patch を足して直す)の決定に入る。追記 M2 の「この広げが上の決定に入るかは、マージのときにユーザーに確かめる」は、これで閉じた。

## 追記: M3-0 の Z1 の上げ(2026-10-09)

M3-0 の最初の項目 Z1(m3-plan 5 章)。ADR-025(決定 2 を置き換えた、マイルストーンの始めごとの上げ)の最初の上げ。

1. **取得**(m3-plan 12 章の決めること 1 の、M3-0 の始めの 1 回のネット。2026-10-09)
   - `git clone --reference ~/.cargo/git/db/smithay-312425d48e59d8c8 --dissociate https://github.com/Smithay/smithay target/m3-0/smithay-upstream`(cargo の git のキャッシュにある 928d4a9 までのオブジェクトを使い、足りない分だけを取った。`--dissociate` で写しを独り立ちさせた。git の外)。
   - 取った master の最新: `cf43a02acd6b5863909665c67f289f6f3478823a`(2026-10-08 13:54 +02:00、「CHANGELOG: Mention input_intercept() change」)。928d4a9..cf43a02 は 21 コミット。
   - cargo の取得はしていない。cf43a02 の `Cargo.toml` は 928d4a9 と同じで(依存の版が動かない)、workspace の `[patch]` が smithay を写しに向けるので、cargo は git の rev を取りに行かず(`cargo metadata --offline` が通った)、`Cargo.lock` は変わらなかった(smithay は source のない path の項目のまま)。crates.io の crate も取っていない(M3 の依存は Z11 の試しでキャッシュで解けた。ADR-007 の追記)。ほかのリポジトリ(drm-rs、wayland-rs、mutter)も取っていない。決めること 1 は、X5 で mutter の定義が読めなければその取得も同じ 1 回に入れるとしたが、X5 はこの取得の後なので、そのときに要れば別の取得としてユーザーに聞く(ADR-025 の決定 6 と同じ扱い)。clone(19 MB)は `third_party/smithay/README.md` の upstream との比べ方のために残す。
2. **ピン**: `[workspace.dependencies]` の smithay の rev を `cf43a02acd6b5863909665c67f289f6f3478823a` にした(決定 1 の形のまま)。写しは cf43a02 の同じ範囲(`Cargo.toml`、`build.rs`、`test_gbm_bo_*.c`、`src/`、`LICENSE.txt`、`.rustfmt.toml`)を写し直したもの。手順は `third_party/smithay/README.md` の「上げ方」。cargo の git のキャッシュに cf43a02 はない(`[patch]` の外し方には取得が要る)。
3. **patch**
   - 1–5 は当て直した。外したものはない。証拠: `git diff 928d4a9..cf43a02 --stat` は 1–4 のファイル(`drm_syncobj/sync_point.rs`、`backend/renderer/utils/wayland.rs`、`shell/xdg/mod.rs`、`drm_syncobj/mod.rs`)に触れない。5 の `shell/xdg/decoration.rs` は 0decc2b(invalid_mode)が同じ `request` の SetMode の腕を変えただけで、destroy のフックはない。hunk が 2 行ずれて当たった。
   - 6(B2-02)と 7(B6-06)を足した。ユーザーの決定(2026-10-08)で、upstream が直していなければ Z1 で Smithay の patch として足すことは決まっていた。upstream は直していない(cf43a02 の差分は `drm_syncobj/`、`renderer/utils/wayland.rs`、`selection/data_device/` に触れない)。6: 当てる前に置き換えられた commit の release point を、前に表示していた `Buffer` に渡して、GPU がそれを読み終えた後に signal する(R-01 の案の形)。7: `WaylandDndGrabHandler::dnd_requested` に origin を渡し、kokeWM が押した surface と照らす(trait の形が変わる)。中身、試験、残した端は `third_party/smithay/README.md`。
   - `kokewm.patch` は 7 つになり、`check.sh` の逆当てが通る。cf43a02 に当てると写しと同じになることも確かめた。
   - B2-02 の延期の条件(R-01: main を Z1 まで explicit sync のクライアントに使わない)は、この上げで終わる。
4. **drm-ffi**: cf43a02 の `Cargo.toml` は drm `0.14.0`、drm-ffi `0.9.1`、drm-sys `0.8.1` のまま(以上の範囲)で、ロックは drm 0.14.1、drm-ffi 0.9.1。写し(`third_party/drm-ffi`)は 0.9.1 のまま変えない。版が動かないので B3-07(`card.rs` の count_modes)は確かめ直していない。B3-09(GETCONNECTOR の loop の上限が upstream の drm-rs に入ったか)は、drm-rs を取っていないので見ていない(次の取得のとき。キャッシュにも 0.9.1 より新しい drm-ffi はない)。
5. **upstream の変化のうち kokeWM の道に触るもの**(928d4a9..cf43a02)
   - 5a7e248「keyboard: Send `modifiers` after `key`」: `KeyboardInnerHandle::input` が、クライアントに key を送ってから modifiers を送る(928d4a9 は modifiers が先)。wlroots と同じ順。kokeWM の IM の grab には、もともと key の後に modifiers を送っている(`app::input` の filter が `send_grab_key` の後に `send_grab_modifiers`)ので、クライアントと grab が同じ順になった。修飾キーそのものの key は、その変化の modifiers より前に届く。L2 の `app::policy::tests::a_held_shift_a_lands_as_a_capital_at_the_new_focus` の期待(Shift の press と release に添えた「クライアントが知っていた Shift」)をこの順に改めた。IME(fcitx5 の SKK)、VK、キーボードの e2e は通った。
   - 61eb2e0、254f887(`input_intercept` に source の引数と、押したまま / 離したままのキーの早い戻り): kokeWM は `input_intercept` を使わない。`KeyboardHandle::input` は `input_intercept` を呼ぶ形になったが、kokeWM から見た振る舞い(filter の前の led の知らせ、別の源が押しているキーを飲む)は同じ。
   - 7454d68(VK を普通の入力装置に作り直す)、2bf8be8(wlr の virtual pointer)、904d3bd(IM の unavailable を新しい方へ)、19c16d3(TI の activate の hook): kokeWM は IM、TI、VK を自前で持ち(`core/protocols/`)、Smithay のものを使わない。virtual pointer の global は出していない。
   - 5ed5986(image-copy の duplicate_frame の誤り): kokeWM はまだ image-copy を使わない(M3 の C)。
   - 0decc2b(xdg-decoration の不正な mode で invalid_mode)、bc21b82(負の toplevel の min / max の大きさで invalid_size)、496c98b(wl_region の add と subtract の幅か高さが 0 以下なら無視): どれもプロトコルの誤りを送るか不正な値を捨てる直しで、kokeWM の側の変更は要らなかった。
   - 30eb0c8、aaa7559(render ノードではマスターを求めない): explicit sync の import の装置(`open_import_device`。render ノード)が WARN「Unable to become drm master」を出さなくなった。TTY の主ノードの WARN は logind がマスターにした fd なので 1 回残る(B3-04)。`tty_report` と `nested-run.sh` の許可リストの行は、残る WARN と古い記録のために残した。
   - 118e34f(legacy の `use_vrr(false)`)と xwm の 4 つ: kokeWM は atomic だけで、`xwayland` の feature を使わないので効かない。506fda0(swapchain の deprecation の警告を黙らせる 1 行)、3b13349(GitHub の issue の雛形)、cf43a02(CHANGELOG)は振る舞いを変えない。
6. **読み直したこと**(m3-plan 5 章の Z1)
   - 上げの後も通ること(B1-02、B2-04、B4-04、B4-05、B5-01、B6-02、B8-01)と、lock の境の試験(B4-01 の 6 つ、B4-02、B8-01 の 4 つ)は `check.sh` で緑。upstream は `damage_since` と `DamageSnapshot` に触れていないので、B1-02 の upload の正規化はそのまま要る。
   - B2-01: `wayland/shm/handlers.rs` の `create_buffer` の検査は 928d4a9 と同じ(大きさの上限はない)。kokeWM の守り(koke-gpu の寸法の上限)はそのまま要る。
   - `ShmBuffer::copy_rows` の監査(ADR-014 の追記 M1a 段階 5 の 5。統合のときに照らした): 写しの `src/wayland/shm/` は 928d4a9 と cf43a02 で同じ(`git diff` が空。patch も触れない)なので、`// SAFETY:` が頼る文書と内部(`pool.rs` の守り、読みのロック、巻き戻し)は変わらない。
   - B5-06: wayland-server は 0.31.14 のまま(ロックが動かない)。キャッシュのその版の `ListeningSocket::bind_absolute` は `<name>.lock` の flock の `File` を socket の欄に持ち、socket が落ちるまで放さない(`src/socket.rs`)。
   - B3-03: libseat の `dispatch(0).unwrap()` と `disable().unwrap()` は cf43a02 にも残る(`backend/session/libseat.rs`)。記録だけのまま。
   - B5-UD3: wayland-backend は 0.3.17 のまま。キャッシュのその版の rs サーバの `dispatch_events_for` は、1 つのクライアントを WouldBlock まで読み、予算はない(upstream の wayland-rs は取っていない)。m3-plan 11 章の候補のまま(候補にこの結果を書いた)。
   - 出自の grep(ADR-001 の追記 M3-0 の 2。統合のときに回した): cf43a02 の写しでも同じ 7 行が同じ行番号で当たり、新しい当たりはない。928d4a9..cf43a02 で `image_copy_capture` に触れたのは 5ed59867 だけ(ADR-001 の追記 M3-0 の 1)。
7. **関門**(作業木。2026-10-09): `check.sh`、`check-cs.sh`、`check-gpu.sh`(GPU と core の試験 2358 本、e2e 309 本。IME の e2e 4 本、入力の e2e 8 本を含む)が通った。`desktop-fingerprint.sh` は前後で変わらなかった。

## 追記: M3-0 の Z2 の作り直しの波の patch 8(2026-10-09)

デバイスロストからの復帰(ADR-021)の作り直しの波で、Smithay の patch を 1 つ足した(計画は `target/m3-0/z2-rebuild/plan.md` の 4.7。Codex の計画の見直しの R4)。決定 4(patch はユーザーの承認の後)のとおり、計画の Q5 でユーザーが承認した(2026-10-09、「全部おすすめで」)。ADR-021 の「Smithay の patch で古い文脈のテクスチャを消す: 採らない」は、この承認で改まる(ADR-021 は作り直しの波の B が改める)。

1. **なぜ**: surface は、それを import した renderer の context ごとにテクスチャと commit の印を持つ(`RendererSurfaceState` の `textures` と `renderer_seen`)。新しいバッファは `textures` だけを空にし、`renderer_seen` は surface の破棄まで消えない。作り直しは新しい `ContextId` を使うので、どちらの表も surface ごと、作り直しごとに 1 つ増える。guard は 60 秒に 2 回の作り直しを通すので、長いセッションでは上限がない。外す公開の手段はなく、欄は `pub(crate)` で、kokeWM からは大きさも読めない。`VkTexture` の弱いハンドル(ADR-014 の同じ波の追記)は古いデバイスを生かさないが、項目の数は止めない。
2. **形**(patch 8。中身は `third_party/smithay/README.md` の 8): `ContextId::retire()`(context を「もう使わない」と印す)、`import_surface` が表を引く前に退いた context の項目を両方の表から外す、`RendererSurfaceState::renderer_context_count()`(試験のため)。Codex の案(surface ごとに `forget_renderer_context` を呼ぶ)は採らなかった: surface の種類をすべて数え上げる必要があり、描かれない surface はどのみち増えない。import で外せば、描かれる surface は使っている context の項目だけを持ち、描かれない surface は最後に描かれたときのまま(surface の数で抑えられる)。
3. **upstream**: Smithay の公開の API を足すだけの変更(破壊的でない)。cf43a02 の upstream にこの手段はない(`renderer/mod.rs` と `renderer/utils/wayland.rs` に退かせる API はない)。出すかどうかは決定 4 のとおりユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記)。
4. **残した端**: `MemoryRenderBuffer` の同じ形の表は変えていない(kokeWM は使えない。`VkTexture` が `Send` でないため)。
5. **`kokewm.patch`** は 8 つになった。`README.md` の手順(「上げ方」の 4)で作り直し、`target/m3-0/smithay-upstream` の cf43a02 に当てると写しと同じになること、`check.sh` の逆当てが通ることを確かめた(2026-10-09)。1–7 の hunk は変わらない。patch 8 の手を加えた 2 つのファイルは upstream の `.rustfmt.toml`(edition 2024)で整っている。
6. **試験**: L2 の `vk_smithay::contract_tests` の `a_retired_context_is_pruned_at_the_next_import` と `a_surface_not_drawn_again_keeps_its_count`(headless の `Fixture` の surface を `RecordingRenderer` で描く。patch の前は `retire` と `renderer_context_count` がなくコンパイルの誤りで赤。`target/m3-0/z2-rebuild/red/a/`)。kokeWM の作り直しが古い context を退かせる呼び出しと、100 回の作り直しの後の surface ごとの数(計画の B9、B10、B12)は作り直しの波の B。
7. **作り直しの波の決め**: 計画の 7 章は patch 8 を「自分のコミット」で入れるとした(Q5 が否なら外せるように)。この波の作業木はコミットしないので、patch 8 の差分(`third_party/smithay` とこの追記)を別のファイルにも書き出した(git の外の `target/m3-0/z2r/patch8.patch`)。統合のときに、それを自分のコミットにする。

## 追記: M3 の波 2 の patch 9(2026-10-10。ユーザーの承認待ち。2026-11-20 に承認)

M3 の C1(ADR-010 の追記 M3 の T1 と C1 の 8)の見直しで、Smithay の patch を 1 つ足した。決定 4(patch はユーザーの承認の後)に対して、**承認はまだない**: 見直しの役が、どの普通のクライアントでも kokeWM を落とせる panic を見つけ、直す手が Smithay の中にしかなかったので先に入れた。CP-M3-1a でユーザーに採るかを聞く。(2026-11-20 にユーザーが承認した: M7 のマージの問いの Q5 の (a)、judgment-log 121.10 の J-8263)

1. **なぜ**: cf43a02 の `image_copy_capture` は、cursor session の 2 度目の `get_capture_session` で、新しい object を初期化せず、protocol の誤りも送らずに戻る。wayland-backend 0.3.17 はそれを合成器の側の panic にする。C1 から `CAPTURE` は `ORDINARY` に入るので、普通のクライアントが kokeWM を落とせた。kokeWM の handler はその前に呼ばれないので、kokeWM の側では直せない。
2. **形**(patch 9。中身は `third_party/smithay/README.md` の 9): プロトコルどおり `duplicate_session` を送ってから戻る(クライアントは切られる)。`already_captured`(capture の後の `attach_buffer`、`damage_buffer`、`capture`)は直していない(落ちないので C2 へ。ADR-010 の追記の 10)。
3. **`kokewm.patch`** は 9 つになった。cf43a02 に当てると写しと同じになり、`check.sh` の逆当てが通る(見直しの役が確かめた)。
4. **試験**: L2 の `app::capture::tests::a_second_capture_session_of_a_cursor_session_is_a_protocol_error`(直す前は panic。赤は `target/m3/wave2/red/T1C1-review/`)。
5. **否のとき**: `third_party/smithay` の差分は git の外の `target/m3/wave2/integ/smithay-patch9.patch` にも書き出した。外すなら、その差分を戻して上の試験を外し、upstream が直すまでカーソルのセッションを出さない(見直しの案 (c))。判断の記録は `docs/design/judgment-log.md` の J-202 と J-259。

## 追記: CP-M3-1a の patch 10 と 11(2026-10-10)

CP-M3-1a の Codex の見直し(`target/codex-review/cp-m3-1a/`。記録は git の外)の D2-1 と D2-2(どちらも major、確か)は、vendored Smithay の `image_copy_capture` を直さないと直らない。決定 4(patch はユーザーの承認の後)に対して、CP-M3-1a の直しの波(M6 まで進めるユーザーの goal の下で、波の指示は「D2-1 と D2-2 は Smithay の patch が要る。採って判断に記録する」)の中で、エージェントが patch を 2 つ足した(`docs/design/judgment-log.md` の J-361。ユーザーの承認は patch 9 と一緒に聞く)。patch 9 はまだ承認待ちで、10 と 11 は 9 と同じファイルの別の直し。(2026-11-20 に 9–13 をユーザーが承認した: Q5 の (a)、J-8263)

1. **なぜ**: どちらも upstream の cf43a02 のコードにあり、patch 9 が持ち込んだものではない。
   - D2-1: `CursorSessionInner` が capture session の resource を強く持ち、その resource の data(wayland-server は data を `Arc` で持つ)が `CursorSessionInner` を持つ。両方を壊してもクライアントが去っても落ちず、待っている frame(damage、`WlBuffer`)も残る。`CAPTURE` は `ORDINARY` に入るので、カーソルのメタデータを取る普通の screencast のたびに漏れる。kokeWM の側では断てない(循環は Smithay の内部の型の中)。
   - D2-2: 源が消えて止まった session の待つ frame は、失敗を記録するだけで、後の `capture` が黙って戻る。プロトコルは失敗した capture に failed を求め、ADR-010 も待つ frame を `stopped` で失敗させると約束する。
2. **形**(中身は `third_party/smithay/README.md` の 10 と 11):
   - patch 10: `session_obj` を `Weak` に(`stopped` と `update_constraints` は upgrade できたときだけ送る)。frame の data が作った session の状態を弱く持ち、壊れた frame はそこから直に外す(仕分けで見つけた穴: 合成器が落とした cursor session の capture session の frame が `active_frame` に残り、次の `create_frame` が誤って `duplicate_frame` になった)。
   - patch 11: `capture` は `capture_requested` を立ててから、記録した失敗を送る。止まった session の上で作る frame は最初から `Stopped` で失敗(cf43a02 は制約がないので `BufferConstraints`)。
   - 見直しの案の `capture_session_created: bool` は足さなかった。`Option<Weak<…>>` は object が死んでも `Some` のままなので、2 度目の `get_capture_session` の判定(patch 9)はそれで足りる(J-362)。
3. **upstream**: どちらも公開の API を変えない直しで、upstream に出せる形にした。出すかどうかは決定 4 のとおりユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記)。
4. **`kokewm.patch`** は 11 になった。`README.md` の手順(「上げ方」の 4。`image_copy_capture/mod.rs` の節だけを `target/m3-0/smithay-upstream` の cf43a02 から作り直した)で、cf43a02 に当てると写しと同じになり(`diff -r` が空)、`check.sh` の逆当てが通ることを確かめた(2026-10-10)。1–9 の hunk は変わらない(9 の hunk は同じ節の中で 10 と 11 と一緒に出る)。手を加えたファイルは upstream の `.rustfmt.toml` で整っている。
5. **試験**: L2 の `app::capture::tests`(README の 10 と 11 に名を挙げた 8 つ)。どれも patch の前は赤(`target/m3/cp1a-fix/red/D2-1/`、`D2-2/`)。台帳の `capture.sessions` は Smithay のセッションの `user_data` に置いた(ADR-005 の追記 M3 の T1 と C1 の改め)ので、Smithay が data を落とさない漏れは census で見える。
6. **否のとき**: 2 つを外すなら、`third_party/smithay/src/wayland/image_copy_capture/mod.rs` の 10 と 11 の変更と `kokewm.patch` の前置きの 10、11 を戻し、上の試験を外す。D2-1 の漏れと D2-2 の黙りは戻る(upstream が直すまでカーソルのセッションを出さない、が D2-1 の代わりの手)。

## 追記: CP-M3-1b の patch 12(2026-10-10)

CP-M3-1b の見直し(記録 `docs/design/cp-m3-1b-review.md`。判断は `docs/design/judgment-log.md` の 18 章の J-577–J-589)の E2-1(critical、確か)の直し。普通のクライアントはみな `SECURITY_CONTEXT`(`ORDINARY`)を持ち、`wp_security_context_manager_v1.create_listener` に listen していない fd(pipe の読む端、つながったソケット、listen していないソケット)を渡せた。cf43a02 はそれを確かめずに `UnixListener` にし、読めるようになると(つながっていないソケットはすぐ)`accept` が `ENOTSOCK` か `EINVAL` で落ち、その誤りが calloop の源からループに上がってセッションを終えた。CP-M3-1b の直しの波の指示(「listen のソケットであることを確かめ、そうでなければ落ちずに断る」)の中で、エージェントが patch を足した(決定 4 の承認は patch 9–11 と一緒に聞く)。(2026-11-20 にユーザーが承認した: Q5 の (a)、J-8263)

1. **形**(中身は `third_party/smithay/README.md` の 12): `create_listener` は、`listen_fd` が Unix の stream のソケットで listen している(`getsockname` の族が `AF_UNIX`、`SO_TYPE` が `SOCK_STREAM`、`SO_ACCEPTCONN`)ことを確かめ、そうでなければプロトコルの `invalid_listen_fd` を manager に送る(クライアントは切られ、新しい object は初期化しない。patch 9 と同じ形)。公開の API は変えない。
2. **kokeWM の側**(patch の外。ADR-020 の追記 CP-M3-1b の E2): 確かめた後に源が落ちる道(`accept` の `EMFILE` など)と、launcher が listen のソケットを `shutdown` したとき(Linux では読めるのに `accept` が `EAGAIN` を返し続け、Level のループが空回りする)は、kokeWM の `app::security_context::SandboxListener` がその context だけを終える。patch 12 だけでは後の 2 つは残る。
3. **close の fd**: プロトコルは「切れたこと(hangup)を知らせる fd」とだけ言い、誤りの番号もない。確かめず、ループが見張れない fd(通常のファイルなど。epoll が断る)は kokeWM が源を足せずに WARN で捨てる(前から。源は落ちるときに epoll から外れる)。
4. **`kokewm.patch`** は 12 になった。`security_context/mod.rs` は 1–11 が触れていないので、その節は 7d05bff の写し(cf43a02 のまま)と比べて作り、末尾に足した。7d05bff の写しに前の patch を逆に当てた木(cf43a02 の `src`)に新しい patch を当てると写しと同じになること(`diff -r` が空)と、`check.sh` の逆当てで確かめた。手を加えた所は upstream の `.rustfmt.toml` で整えた。
5. **試験**: L2 の `app::security_context::tests::a_listen_fd_that_is_not_a_listening_socket_is_refused`(pipe の読む端、つながったソケット、bind だけのソケット、bind もしないソケット、listen する seqpacket のソケット。どれも `invalid_listen_fd` で launcher が切られ、何も受け付けず、次のクライアントは往復できる)。patch の前は赤(ループの誤り。`target/m3/cp1b-fix/red/E2-1/`)。
6. **否のとき**: patch 12 を外しても、kokeWM の `SandboxListener` が誤りをその context の終わりにするので、セッションは落ちない(悪い fd は commit の後の最初の目覚めで WARN と一緒に捨てられ、launcher は切られない)。上の試験は `invalid_listen_fd` を見るので、外すなら試験をその形に改める。

## 追記: M4 の始めの上げ(2026-10-10。上げなし)

M4 の最初の項目 A0(m4-plan 5 章。ADR-025 の 2 回目の上げ)。upstream が進んでいなかったので、上げは何も変えなかった。

1. **取得**(ADR-025 決定 2 の、M4 の始めの 1 回のネット): 2026-10-10(17:14 +09:00)に、M3-0 の Z1 の clone(git の外の `target/m3-0/smithay-upstream`)へ upstream を fetch した。master の最新は `cf43a02acd6b5863909665c67f289f6f3478823a`(2026-10-08 13:54 +02:00、「CHANGELOG: Mention input_intercept() change」)のままで、cf43a02 の後のコミットは 0。cargo の取得、crates.io の crate、ほかのリポジトリの取得はしていない。
2. **上げなし**: ピン(`[workspace.dependencies]` の rev)、`third_party/smithay` の写し、patch 1–12、`kokewm.patch`、drm-ffi の写し、`Cargo.lock` は変えない。読む差分(ADR-025 決定 3)はない。m4-plan の A0 が見るとした `damage/mod.rs` の選別と `RenderElement::draw` の形は cf43a02 のままで、P0(`docs/research/evidence/m4-p0/`)の前提と同じ。
3. **関門**: 木が変わらないので、ADR-025 決定 4 の上げの関門は回し直していない(M3 の最後の統合(30216d1)の門がこの木のもの)。
4. **止める点**: m4-plan 2.3 の止める点(取得ができない、IME の e2e が壊れる、合わせの超過)には当たらない。2.3 の戻り道(cf43a02 のまま進む)とは違い、上げるものがなかった。
5. patch 9–12 の決定 4 のユーザーの承認は、前のまま待っている(M6 まで進める goal の後にまとめて見せる)。
6. 次の上げは M5a の始め(ADR-025 決定 1)。判断は `docs/design/judgment-log.md` の J-641。

## 追記: M5a の始めの上げ(2026-10-15)

M5a の最初の項目 A0(m5a-plan 5 章の M5a-0。ADR-025 の 3 回目の上げ)。CP-M5a-0 で、このコミットの木と照らして確かめる。

1. **取得**(ADR-025 決定 2 の、M5a の始めの 1 回のネット。この作業の前に、統合の役が取った)
   - upstream の Smithay の完全な clone `target/smithay-upstream`(git の外。2026-10-15 03:01 +09:00。`origin` は `https://github.com/Smithay/smithay.git`)。master の最新は `8a270232f1bfc416c781273c98a3f52a812a0bba`(2026-10-14 13:42 +02:00、「input: send keymap updates to grabs」)。cf43a02..8a27023 は 12 コミット。clone は写す源にだけ使い、その中のもの(build script、examples、試験)は何も実行していない。
   - cargo: 8a27023 の `Cargo.toml` は `calloop` の下限を `0.14.0` から `0.14.5` に上げた(ee1a334。ほかの依存の版は同じ。`portable-atomic` は cf43a02 から依存にあり、ロックの 1.15.0 のまま)。calloop 0.14.5 の `.crate` は cargo のキャッシュにあったので、`cargo update --offline -p calloop --precise 0.14.5` でロックを解き直した(変わりは calloop の 1 項目: 0.14.4 → 0.14.5。0.14.5 は `slab` を `executor` の feature の下に移したので、calloop の依存から `slab` が落ちた。`slab` はほかの依存のためにロックに残る)。この作業はネットを使っていない。drm-rs と wayland-rs と crates.io の新しい crate は取っていない。
   - calloop 0.14.4 → 0.14.5 の中身(キャッシュのソースと CHANGELOG を読んだ): `Async` を落としたときに源を外す直し(kokeWM は calloop の `executor` も `futures` も使わない。features は `signals` だけ)、`pin-utils` を `std::pin::pin!` に、MSRV 1.86、書式。`tty-run.sh` と `nested-run.sh` の許可リストの WARN「Received an event for non-existent source」の文は同じ(`loop_logic.rs:605`)。workspace の `calloop` も `0.14.5` にした(`Cargo.toml` の注「Same versions as Smithay」を保つ。kokewm-core の要求の下限が上がるだけで、ロックは同じ)。
2. **ピン**: `[workspace.dependencies]` の smithay の rev を `8a270232f1bfc416c781273c98a3f52a812a0bba` にした(決定 1 の形のまま)。写しは 8a27023 の同じ範囲(`Cargo.toml`、`build.rs`、`test_gbm_bo_*.c`、`src/`、`LICENSE.txt`、`.rustfmt.toml`)を写し直したもの。手順は `third_party/smithay/README.md` の「上げ方」。cargo の git のキャッシュに 8a27023 はない(`[patch]` の外し方には取得が要る)。
3. **patch**
   - 1–12 は当て直した。外したものはない。証拠: `git diff --stat cf43a02 8a27023` の 21 のソースのファイル(下の 5)は、1–12 のファイル(`drm_syncobj/sync_point.rs`、`backend/renderer/utils/wayland.rs`、`shell/xdg/mod.rs`、`drm_syncobj/mod.rs`、`shell/xdg/decoration.rs`、`selection/data_device/{mod.rs,device.rs}`、`backend/renderer/mod.rs`、`image_copy_capture/mod.rs`、`security_context/mod.rs`)のどれでもない。patch は 8a27023 に fuzz も行のずれもなく当たり、upstream は同じ直しを入れていない(ファイルが cf43a02 のまま)。
   - `kokewm.patch` は手順の 4 で作り直し、前置きの rev の 1 行のほかはバイトで同じ。8a27023 の取り出した木に当てると写しと同じになる(`diff -r` が空)ことを確かめた。`check.sh` の逆当ても通る。
   - patch 9–12 の決定 4 のユーザーの承認は、前のまま待っている。
4. **drm-ffi**: 8a27023 の `Cargo.toml` は drm `0.14.0`、drm-ffi `0.9.1`、drm-sys `0.8.1` のまま(以上の範囲)で、ロックは drm 0.14.1、drm-ffi 0.9.1 のまま。写し(`third_party/drm-ffi`)と patch は変えない。B3-09(GETCONNECTOR の loop の上限が upstream の drm-rs に入ったか)は、drm-rs を取っていないので見ていない(M3-0 の Z1 と同じ)。
5. **upstream の変化と kokeWM への意味**(cf43a02..8a27023。12 コミット。どれも入力の道)
   - **キーボードの grab と IME**
     - 8a27023「input: send keymap updates to grabs」: Smithay の input-method の keyboard grab(`InputMethodKeyboardGrab`)が、grab の間に seat の keymap が変わると(VK の自分の keymap、wtype の合成の keymap)、次の key の前に新しい keymap と全部の modifiers を grab に送る(keymap の中身の hash で比べ、同じ keymap を送り返す IM で回らない)。`KeyboardInnerHandle::with_keymap_file`(`pub(crate)`)を足した。kokeWM は Smithay の IM と VK を使わず(`core/protocols/` と `app::ime` の自前。ADR-017 決定 8、10)、VK の keymap を seat に当てない(`app::ime::virtual_keyboard` の頭書き: VK のキーは seat の keymap で読むか、その keysym を打つ seat のキーとして渡す)ので、grab の間に seat の keymap が変わるのは設定の読み直しだけで、それは kokeWM が grab にも送る(`State::set_xkb` → `grab_keyboard_configured`)。kokeWM には同じ穴がない。変えるものはない。
     - 9786228「input: support forwarding virtual keyboard events bypassing the grab」: `KeyboardHandle::input_forward_bypassing_grab`、`InputMethodHandle::keyboard_grab_client`、`VirtualKeyboardDevice::client` と `source` を足した(fcitx が grab し、扱わないキーを自分の VK で送り返すときの無限の回りを避ける)。kokeWM の VK のキーは IM の grab に行かない(`app::input` の頭書き: ルータが置き、`input_forward` か `input_from_source` か、どこにも)ので、回りは設計で起きない。新しい API は使わない。
     - d207910「With `with_grab` to implement other methods」: `has_grab` と `grab_start_data` を `with_grab` で書き直しただけで、振る舞いは同じ。
     - 138ddbb(`KeyboardSource::new_auxiliary` の数を `portable_atomic::AtomicU64` に): ppc のビルドの直し。kokeWM は `KeyboardSource::Auxiliary` に自分の VK の番号を入れ(`app::input`)、`new_auxiliary` を呼ばない(それを呼ぶ Smithay の VK を使わない)ので、番号はぶつからない。
   - **仮想キーボード**: 553eaf9「virtual-keyboard: don't reset modifiers on destroy」: Smithay の VK は、破棄のときに `modifiers` の要求で立てた modifiers を 0 に戻すのをやめ、合成器に任せた。kokeWM は自前の VK で、その `modifiers` の要求を取らない(`app::input` の頭書き「the input method, whose virtual keyboard's modifiers are not taken」)ので、効かない。
   - **seat の能力**
     - 6bc53e3「Track sent capabilities, and send `missing_capability`」: 送った(今か前に)能力にない `get_pointer`、`get_keyboard`、`get_touch` は、`wl_seat` の protocol の誤り `missing_capability` になる(クライアントは切られる)。cf43a02 は動かない(inert な)object を作った。kokeWM の seat はキーボードとポインタを持ち、タッチを持たない(`app::seat`)ので、**タッチを見ずに `get_touch` を呼ぶクライアントは切られる**ようになった。wlroots も、seat に一度もなかった能力の `get_*` を同じ誤りにする(ローカルの `~/git/wlroots` 4477ca7d の `types/seat/wlr_seat.c:15-69`。`accumulated_capabilities`)ので、日常の Wayfire と同じ振る舞いになった。能力に従うクライアントには当たらない。L2 の `app::input::tests::a_touch_asked_of_the_seat_without_touch_is_a_protocol_error`(切られるのはそのクライアントだけで、ほかのクライアントはキーを受ける)で新しい振る舞いを押さえた。赤は cf43a02 の木で(誤りが来ない。`target/m5a/start/red/seat-missing-capability/`)。Wayfire の下で動くクライアントは同じ誤りを受けているはずなので、patch で inert に戻すことはしない(upstream、protocol、wlroots のとおり)。
     - ef8cb06「Send `repeat_info` for inert object」: キーボードのない seat の wl_keyboard(v4 以上)に `repeat_info(0, 0)` を送る。kokeWM の seat はいつもキーボードを持つので当たらない(6bc53e3 の後は、送ったことのない能力の `get_keyboard` はそもそも誤り)。
     - 3904464、5c2ba41(`PointerRc`、`TouchRc`、`KbdRc` への弱い参照): wl_seat、wl_pointer、wl_keyboard、wl_touch、relative-pointer、pointer-gestures、pointer-constraints、cursor-shape の user data が、seat と装置を `Weak` で持つ(クライアントの object が装置を生かさない。`from_resource` は装置が消えた後は `None`)。kokeWM の seat と装置はセッションの間ずっと生きる(`AppSeat`)ので振る舞いは同じ。kokeWM が呼ぶのは `Seat::from_resource` だけ(`app::popups` の popup の grab で、要求の wl_seat が自分の seat かを見る。`Seat` は `Weak` を `upgrade` するようになったが、seat は生きているので `None` にならない)で、装置の `from_resource` は呼ばない。kokeWM が使う pointer-constraints、relative-pointer、pointer-gestures、cursor-shape の global は中で `upgrade` するようになっただけ。`PointerHandle` の比較と hash は同じく 1 つの `Arc` の番地。
   - **タブレット**: 9428a67「Send pressure 0.0 on proximity out」(tip が下りたまま proximity out か up のとき、先に pressure 0 の axis を送る)と 0fb2a21(`TabletSeat::downgrade`、tablet seat の user data を弱く)。kokeWM は tablet-v2 の global を出していない(`smithay::wayland::tablet_manager` を使わない)ので、効かない。タブレットを出すときはこの振る舞いの上に作る。
   - **その他**: ee1a334(xwm のイベントの源が `WeakLoopHandle` を持ち `LoopInner` を漏らさない。そのための calloop 0.14.5)は `xwayland` の feature の下で、kokeWM は使わない。
   - **m5a-plan 2.1 の 1 の一覧**: 12 コミットはどれも `src/backend/` に触れない。`DrmCompositor` の面の割り当てとカーソルの割り当ての失敗の点(`SU/backend/drm/compositor/mod.rs`)、`use_vrr` と `page_flip` の VRR(`SU/backend/drm/surface/atomic.rs`)、`copy_element_to_cursor_bo`、`FrameFlags`、`select_dmabuf_feedback`(`SU/backend/renderer/element/utils/wayland.rs`)、`RenderElementPresentationState` は cf43a02 と同じで、行番号も同じ。m5a-plan 4 章、`m5a-tables.md`、ADR-028 の `SU/` の行はそのまま読める。2.3 の止める点(面の割り当てやカーソルの写しが大きく変わる)には当たらない。非 modeset だけの VRR の patch は P2 で足す(この上げには入らない)。
6. **読み直したこと**
   - 出自の grep(ADR-001 の追記 M3-0 の 2): 8a27023 の写しでも同じ 7 行が同じ行番号で当たり、新しい当たりはない。12 コミットの作者は Patrick Gaskin、Ian Douglas Scott、PolyMeilex、Pepper Gray で、どれも committer は Victoria Brekenfeld。`image_copy_capture` に触れたものはない。
   - wayland-server、wayland-backend、drm、gbm などのロックの版は動かない(ロックの変わりは calloop だけ)ので、M3-0 の Z1 の 6 の読み(B5-06、B5-UD3 など)はそのまま。
7. **試験と関門**: L2 の新しい試験は上の 5 の seat の 1 本。patch 1–12 の試験(`third_party/smithay/README.md`)はそのまま。関門(ADR-025 決定 4: `check.sh`、`check-cs.sh`、`check-gpu.sh -p kokewm-core`、e2e の煙の段、IME、VK、キーボードの e2e を名で)は、作業木で通った(`check.sh` の試験 3980。作業木の深い道の unix のソケットだけで落ちる 5 本(J-1043 の形)は飛ばし、統合の主の作業木の門に任せた。kokewm-core の GPU の試験 2844、e2e の煙、IME、VK、キーボードの e2e 16 本。指紋は変わらない。judgment-log の J-1382)。統合の主の作業木の門では、飛ばした 5 本を含めて全部が通った(`check.sh` の試験 3983、`check-cs.sh`、`check-gpu.sh --tier full` の GPU の試験 3449、e2e 468、重い e2e 10。指紋は変わらない。J-1385)。
8. **止める点**: m5a-plan 2.3 の止める点(取得ができない、IME の e2e が壊れる、合わせの超過、面の割り当てやカーソルの写しの大きな変化)には当たらなかった。判断は `docs/design/judgment-log.md` の 26 章(J-1370–J-1385)。

## 追記: M5a の P2 の patch 13(2026-10-15)

m5a-plan 5 章の P の P2(3 の 14、12 の 17)。非 modeset だけの VRR の切り替えを Smithay の patch で足した。決定 4(patch はユーザーの承認の後)に対して、m5a-plan 12 の 17 の推奨 (a)(patch を足す)を、M6 まで進めるユーザーの goal の下で採った(出どころ A。承認は patch 9–12 と一緒に聞く)。判断は `docs/design/judgment-log.md` の 28.3(J-1475–J-1490)。(2026-11-20 にユーザーが承認した: Q5 の (a)、J-8263)

1. **なぜ**: 8a27023 の `use_vrr` は、ALLOW_MODESET なしの TEST_ONLY が断られると ALLOW_MODESET の TEST_ONLY に進み、次の commit を modeset にする(m5a-plan 1.1 の VRR の行)。OnDemand の切り替え(全画面の出入り)が modeset になると、DG2 では切り替えのたびに数秒黒くなりうる(m5a-plan 8 章のいちばん上のリスク)。kokeWM の側で先に drm-rs の TEST を試す案 (b) は、Smithay の TEST が別の理由で落ちると modeset の道に進むので保証が弱い(12 の 17)。
2. **形**(patch 13。中身は `third_party/smithay/README.md` の 13): `DrmSurface::try_vrr_without_modeset(vrr) -> Result<VrrTry, Error>` と `DrmCompositor` の同じ名の口。CRTC の属性だけの TEST_ONLY を ALLOW_MODESET なしで 1 回試し、通れば `pending.vrr` だけを変える(`Prepared`)。`EINVAL` なら何も変えない(`Refused`)。ほかの変化が commit を待つなら試さない(`Busy`)。用意した値は `commit_pending` を真にせず、次の page flip(ALLOW_MODESET なし、NONBLOCK)が運ぶ。運んだ commit かフリップが落ちれば `pending.vrr` を戻し、`reset_state` と `clear` も運ばれていない値を戻す。計画の文(ADR-028 決定 15、m5a-plan 3 の 14)の「`current` は次の commit が通ったときに変える」は、page flip が通ったときにも変える形で満たした(差が用意した VRR だけの間は page flip が運ぶので、次の commit は modeset の commit でない)。
   - 注(2026-10-15、CP-M5a-P の直し P1-1): 用意した値が運ばれるのを待つ間(`DrmSurface::vrr_change_pending`。公開の問い合わせを足した)、`DrmCompositor::render_frame` のフレームは面の変化がなくても空にならない(`PreparedFrame` の `crtc_change`。前の面のまま page flip する)。`SKIP_CURSOR_ONLY_UPDATES` もそのフレームのカーソルだけの更新を間引かない。前は、`commit_pending` が偽のままなので静止画面のフレームが Partial で全部の面が skip になり、空として捨てられた(`queue_frame` は `EmptyFrame`)。値はほかの変化のあるフレームまで運ばれず、ADR-028 決定 16 の普通の抜け(偽が 500 ms 続いた後。静止画面が多い)の切がずっと届かなかった。`commit_pending` は真に戻さない(ALLOW_MODESET の道を避ける)。`try_vrr_without_modeset` は `render_frame` の前に呼ぶ(API の文書に書いた。CP-M5a-P の V2 の規則と同じ)。判断は judgment-log の 29.2(J-1520–J-1529)。
   - 注(2026-10-15、M5a の波 2 の V2。cp-m5a-p-review の P1-2): `page_flip` と `commit` は、要求の組み立て(`build_request` と `build`)が落ちると確定を通らずに返り、用意した値と印が残っていた(API の文書「落ちたフリップと commit は値を戻す」と食い違う。`DrmCompositor` を通すと `test_state` が先に同じ組み立てをするので、ほぼ起きない)。組み立て、TEST(commit)、ioctl を 1 つの運び(私的な `carry_prepared_vrr`)にまとめ、その結果で 1 か所だけ確定する。`page_flip` の lock の順を `commit` と同じ(state、used_planes、pending)にした(前は used_planes を持ったまま state を読んだ)。試験を先に書いた(`carry_prepared_vrr` の中身を `todo!()` にした木で 3 本の赤。`target/m5a/wave2/red/V2-P1-2-smithay/`)。`kokewm.patch` の前置きの 13 と `surface/atomic.rs` の節を作り直し、8a27023 の取り出しに当てると写しと同じになることを確かめた。
3. **upstream**: 公開の API を足し、`commit_pending` と `page_flip` の振る舞いを用意した値のあるときだけ変える(`use_vrr` だけを使う合成器には同じ)。upstream に出せる形にした。出すかどうかは決定 4 のとおりユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記)。
4. **`kokewm.patch`** は 13 になった。13 のファイル(`backend/drm/{mod.rs,surface/mod.rs,surface/atomic.rs,compositor/mod.rs}`)は 1–12 が触れていないので、`target/smithay-upstream` の 8a27023 の同じファイルとの `diff -u` を末尾に足し、前置きに 13 の説明を足した。8a27023 の取り出しに当てると写しと同じになり(`diff -r` が空)、`check.sh` の逆当ても通ることを確かめた。手を加えた所は upstream の `.rustfmt.toml` で整えた。
5. **試験**(CP-M5a-P の直し P1-1 で Smithay の側に 2 本、L2 に 1 本を足した。M5a の波 2 の V2 で P1-2 の 3 本を足した。下の注): Smithay の単体の試験 `backend::drm::surface::atomic::test::vrr_without_modeset` の 6 本(偽の TEST_ONLY で成否と errno を返し、旗を記録する: 通れば `Prepared` で旗は TEST_ONLY だけ、`EINVAL` は `Refused` で何も変えず ALLOW_MODESET の TEST をしない、`EACCES` は誤りで何も変えない、待つ変化があれば試さず `Busy`、同じ値と今の値は試さない、運ばれれば今の値に、断られれば戻る)。Smithay は workspace の member でなく dev-dependencies を持つので、`cargo test -p smithay` は断られる。新しい `scripts/test-smithay.sh` が `target/smithay-tests/` に写し(dev-dependencies、examples、benches と Smithay 自身の `[workspace]` を除く)、空の package の path の依存(`backend_drm` だけ)として、workspace のロックと drm-ffi の patch でオフラインで回す。`check.sh` が呼ぶ。kokeWM の側は L2 の `output::vrr::tests`(7 本。testkit の `FakeScanout` の `try_vrr` が日誌に記録され、次の queue が運ぶ値、断りで modeset が増えないこと、queue の失敗と resume と DPMS の消しで戻ること)。赤は `target/m5a/p/red/P2-smithay/` と `P2-kokewm/`(関数の中身を `todo!()` にした木)。
   - 注(2026-10-15、P1-1): Smithay の側の `a_prepared_value_is_a_change_to_carry_until_a_flip_settles_it` と `neither_a_refused_nor_a_busy_try_is_a_change_to_carry`(`vrr_change_pending` は用意したときだけ真で、運ばれるか戻されると偽。断りと `Busy` では偽)、L2 の `a_value_rides_on_a_page_flip_of_its_own_when_nothing_else_changed`(落ち着いた lit の偽物で、`try_vrr` の後の変化のない描き直しが空でなく、modeset なしの queue が入と切を運ぶ)。`FakeScanout` の描画の「ダメージなし」の腕は用意した値があるときも前のフレームを出し直す(Smithay の `crtc_change` を写す)。赤は `target/m5a/cpp-fix/red/P1-1-smithay/`、`P1-1-kokewm/`。`DrmCompositor` の配線(`render_frame` が問い合わせを読み `is_empty` に効かせる所)は KMS の装置なしで回らないので、読んで照らした。
6. **kokeWM の側**: 継ぎ目は `output::vrr::VrrSwitch`(`try_vrr(on) -> Result<VrrTry, ScanoutError>`)で、`KmsScanout` が Smithay の口を呼び、`FakeScanout` が同じ規則を写す。まだ誰も呼ばない(VRR の方針と 4 段の状態は V2)ので、VRR_ENABLED はいつも false のまま(ADR-008 決定 1 は変わらない)。
   - 注(2026-10-15、CP-M5a-P の直しの P3-2): 用意した値は page flip だけが運び、Smithay は空のフレームを `EmptyFrame` で断るので、ダメージのない出力では値がいつまでも KMS に届かない(OnDemand の期限で切った VRR が止まった画面で点いたまま残る)。patch 13 は変えず、kokeWM の側で閉じた: 方針の口は `DrmPresenter::try_vrr` で、次のフリップが書く値(`VrrSwitch::next_vrr`、Smithay の `DrmCompositor::vrr_enabled`)を変える `Prepared` なら `composite_next`(`reset_buffer_ages`)で次の present に全面の合成のフレームを queue させる。今の primary を GPU の仕事なしに出し直す形は Smithay の `next_frame_state` を外から触る patch が要り、`reset_state` で Full にする道は `drop_prepared_vrr` が値を落とすので使えない(予備。S9 で全面の合成の費用が問題になったときだけ)。
   - 注(2026-10-15、統合。J-1565): P1-1 と P3-2 は同じ穴の 2 つの直しで、両方を入れた。上の P1-1 の `crtc_change` は、P3-2 の注が予備とした「今の面を GPU の仕事なしに出し直す」形を patch 13 の中で与える(前の面のままの page flip)。だから P1-1 の後は、方針が `Prepared` で求めたフレームはダメージがなくても値を運び、`DrmPresenter::try_vrr` の全面の合成は保険になる。外すかは V2 が S9-2 の測りで決める(ADR-028 決定 15 の注「統合」)。
   - 注(2026-10-15、M5a の波 2 の V2): 継ぎ目の `VrrSwitch` は `ScanoutChain` に寄せた(`try_vrr`、`next_vrr`、`vrr_change_pending`、`vrr_in_modeset`)。V2 が呼ぶ(`app::tty::vrr`。本番で VRR を求める方針は V3 なので、VRR_ENABLED はまだ偽のまま)。光らせる modeset、DPMS の後と activate の後の modeset には `use_vrr` で望む値を載せる(`commit_pending` のときだけ呼ぶので、`use_vrr` の非 modeset の道は通らない)。P3-2 の全面の合成は外し(J-1565 の決め)、P1-1 の `crtc_change` が値を運ぶ。描画が空なら全面の合成で運ぶ保険だけを残した(ADR-028 の追記「M5a の波 2 の V2」)。P1-2 の 3 本で Smithay の単体の試験は 11 本。
7. **否のとき**: patch 13 を外すなら、`third_party/smithay/src/backend/drm/` の変更と `kokewm.patch` の前置きの 13 と末尾の 4 つのファイルの節を戻し、`scripts/test-smithay.sh` とその `check.sh` の行、`output::vrr` を外す。V2 は 12 の 17 の (b) か (c) に移る。
8. **門**(作業木 `target/wt-m5a-p-P2`): `check.sh` は全部の段が通った(試験 4000、失敗 0)。`check-cs.sh` は通った。`check-gpu.sh --tier smoke -p kokewm-core -p kokewm` は、kokewm-core の GPU の試験 2851 が通り、煙の e2e は 21 本のうち 20 本が通った(落ちたのは J-1127 の深い作業木の道の `private_services::fixture_private_session_and_system_buses_answer` だけ。統合の主の checkout に任せる)。指紋は変わらない(1 回目の後の差はほかの作業者の e2e の Xwayland。judgment-log の J-1489)。

## 追記: M5b の始めの上げ(2026-10-16)

M5b の最初の項目 A0(m5b-plan 5 章の M5b-0。ADR-025 の 4 回目の上げ)。CP-M5b-1 で、このコミットの木と照らして確かめる。

1. **取得**(ADR-025 決定 2 の、M5b の始めの 1 回のネット。この作業の前に、統合の役が取った。2026-10-16)
   - `target/smithay-upstream`(git の外。M5a の始めの clone)を fetch した。`origin/master` は `023b78b1c5a05ca512767cacc07efca55fae8be4`(author 2026-10-15 07:59:53 +09:00、commit 2026-10-15 14:49:56 +02:00、「foreign-toplevel-list: fix remove_toplevel removing the wrong entry」。作者 tsolsikke、committer Victoria Brekenfeld)。8a27023..023b78b は 1 コミット。clone は写す源にだけ使い、その中のものは何も実行していない。
   - 同じ回の取得で CM の付録も取った(`target/m5b/upstream/wayland-protocols`。m5b-plan の A3、`docs/research/m5b-cm-appendix.md`)。
   - cargo: 023b78b の `Cargo.toml` は 8a27023 と同じ(差分は `CHANGELOG.md` と `src/wayland/foreign_toplevel_list/mod.rs` だけ)。ピンを書き換えた後に `cargo metadata --offline --locked` が通り、`Cargo.lock` は変わらない(smithay は path の項目)。cargo の取得は要らなかった。
2. **ピン**: `[workspace.dependencies]` の smithay の rev を `023b78b1c5a05ca512767cacc07efca55fae8be4` にした(決定 1 の形のまま)。写しは 023b78b の同じ範囲(`Cargo.toml`、`build.rs`、`test_gbm_bo_*.c`、`src/`、`LICENSE.txt`、`.rustfmt.toml`)を写し直したもの。手順は `third_party/smithay/README.md` の「上げ方」。
3. **patch**
   - 1–13 は当て直した。外したものはない。証拠: 023b78b が変えたソースのファイルは `src/wayland/foreign_toplevel_list/mod.rs` だけで、1–13 のファイルのどれでもない。patch は 023b78b に fuzz も行のずれもなく当たり、upstream は同じ直しを入れていない。
   - `kokewm.patch` は手順の 4 で作り直し、前置きの rev の 1 行のほかはバイトで同じ。023b78b の取り出した木に当てると写しと同じになる(`diff -r` が空)ことを確かめた。`check.sh` の逆当ても通る。
   - patch 9–13 の決定 4 のユーザーの承認は、前のまま待っている。
4. **drm-ffi**: 023b78b の `Cargo.toml` は変わらないので、drm、drm-ffi、drm-sys の版も写し(`third_party/drm-ffi`)も変わらない。
5. **upstream の変化と kokeWM への意味**(8a27023..023b78b。1 コミット)
   - 023b78b: `ForeignToplevelListState::remove_toplevel` は、外す項目の位置を生きているハンドルの間で数え(弱い参照の死んだ項目を `filter_map` で飛ばす)、その番号で飛ばしていない `Vec` から外していた。前に `remove_toplevel` を通らずに落ちたハンドルがあると(文書が許す「後で掃除する」形)、別の生きた toplevel が一覧から外れ、その後に global を bind したクライアントに知らされなかった。飛ばしていない一覧の上の `retain` に直した(死んだ項目もそこで落ちる)。upstream の単体の試験 `remove_toplevel_after_a_dropped_handle_keeps_the_others` が付く。
   - **kokeWM は ext-foreign-toplevel-list を使う**(`app::toplevel_list`。`ForeignToplevelListState::new_with_filter` を `toplevel_list` の能力のクライアントに出し、`wm::export` の一覧の変化で `new_toplevel_with_identifier` と `remove_toplevel` を呼ぶ。portal の窓の一覧と `kokectl debug toplevels` も同じ一覧。キャプチャの源の `ForeignToplevelHandle` もここから)。ただし kokeWM は一覧の各 toplevel のハンドルを `ToplevelList::handles` に持ち、`ToplevelChange::Removed` で `remove_toplevel` を呼んでから落とす。キャプチャが持つ写しはハンドルを長く生かすだけ。だから Smithay の一覧に、生きた項目の前の死んだ項目はできず、直した道に kokeWM は当たらない(振る舞いは変わらない)。kokeWM の変更は要らない。
   - **試験**: upstream の試験を `scripts/test-smithay.sh` で回すようにした(写しの features に `wayland_frontend` を足し、名の絞りに `wayland::foreign_toplevel_list::` を足した。Smithay の単体の試験は 15 本から 16 本)。赤は 023b78b と patch 1–13 の木で `remove_toplevel` の中身だけを 8a27023 に戻して見た(左 `["c"]`、右 `["b"]`。`target/m5b/start/red/A0-foreign-toplevel-list/`)。kokeWM の側の守りの試験 L2 `app::toplevel_list::tests::a_client_binding_later_is_told_the_toplevels_left_whichever_went_first`(3 つの toplevel のうち先頭と末尾を外した後に bind したクライアントは真ん中だけを知らされる)を足した。上の理由で直しの前も後も緑で、赤はない(8a27023 の一覧のコードに戻した木でも通ることを確かめた)。
   - **守りの L2 の広げ**(2026-10-16、M5b の波 2 の作業者 Q5P。CP-M5b-0 の S-1、J-2651): 同じ試験を、3 つの toplevel から 2 つを外す 6 つの順(どれも新しい `Fixture`)に広げた。どの順でも、前から bind していたクライアントは外れた 2 つの `closed` を、後で bind したクライアントは残った 1 つだけを知らされる。今のコード(023b78b の上)で通り、赤はない(kokeWM は直した道に当たらないので赤にできない。直しの前の一覧のコードに戻した木では、広げた形は回していない)。
   - m5a-plan 2.1 の 1 の一覧(面とカーソルの割り当ての失敗の点、`use_vrr` と `page_flip`、`copy_element_to_cursor_bo`、`FrameFlags`、`select_dmabuf_feedback`、`RenderElementPresentationState`)と patch 13 のファイルは変わらない(023b78b は `src/backend/` に触れない)。m5a-plan、`m5a-tables.md`、ADR-028 の `SU/` の行はそのまま読める。入力、IME、explicit sync、xdg、キャプチャの道も変わらない。
6. **読み直したこと**: 出自の grep(ADR-001 の追記 M3-0 の 2)は 023b78b の写しでも同じ 7 行が同じ行番号で当たり、新しい当たりはない。023b78b の文に「Developed with AI assistance (Claude Code)」とあるが、ライセンスは Smithay の MIT のままで、出自の規則(ADR-001)の外のことはない。
7. **試験と関門**: 関門(ADR-025 決定 4: `check.sh`、`check-cs.sh`、`check-gpu.sh -p kokewm-core`、e2e の煙の段、IME、VK、キーボードの e2e を名で)は作業木で回した: `check.sh`(試験 4529、失敗 0、無視 17。Smithay の写しの試験 16 本を含む。深い道の unix のソケットで落ちる試験はこの作業木ではなかった)、`check-cs.sh`(C# 379)、`check-gpu.sh --tier smoke -p kokewm-core -p kokewm`(kokewm-core の GPU の試験 3362 が 160.5 秒、煙の e2e 21 本が 48.4 秒)、IME と入力の e2e 16 本(`nested_ime::`、`nested_input::`、`nested_shell_input::`、`nested_security_context`。33.5 秒)が全部通った。指紋は 2 回とも前後で変わらない(`target/m5b/start/MB0-logs/`)。`--tier full` は統合の主の作業木の門で。
8. **止める点**(ADR-025 決定 5、m5b-plan 2.3): 取得はできた、IME の e2e は壊れていない、合わせは試験の写しの features と試験 1 本と文書だけ(暦で 1 日の内)。当たらなかった。判断は `docs/design/judgment-log.md` 39 章(39.1 の J-2308–J-2326)。

## 追記: M6 の始めの上げ(2026-10-22)

M6 の最初の項目 A0(m6-plan 5 章の M6-0。ADR-025 の 5 回目の上げ)。CP-M6-0 で、このコミットの木と照らして確かめる。

1. **取得**(ADR-025 決定 2 の、M6 の始めの 1 回のネット。この作業の前に、統合の役が取った。2026-10-22 12:36 +09:00)
   - `target/smithay-upstream`(git の外。M5a の始めの clone)を fetch した。`origin/master` は `24647fc8d00131eb7f388efed26e35ea316b0018`(author 2026-10-19 12:57:12 −07:00、commit 2026-10-20 12:46:43 +02:00、「DCO.md: Use original copyright line」。作者 Ian Douglas Scott、committer Victoria Brekenfeld)。023b78b..24647fc は 1 コミット。clone は写す源にだけ使い、その中のものは何も実行していない。
   - cargo: 24647fc の `Cargo.toml` は 023b78b と同じ(差分は `DCO.md` の 2 行だけ)。ピンを書き換えた後に `cargo metadata --offline --locked` が通り、`Cargo.lock` は変わらない(smithay は path の項目。書き換えの前のロックとバイトで同じ)。cargo の取得は要らなかった。
2. **ピン**: `[workspace.dependencies]` の smithay の rev を `24647fc8d00131eb7f388efed26e35ea316b0018` にした(決定 1 の形のまま)。写しは 24647fc の同じ範囲(`Cargo.toml`、`build.rs`、`test_gbm_bo_*.c`、`src/`、`LICENSE.txt`、`.rustfmt.toml`)を取り出し、patch を当てて比べた。その範囲は 023b78b とバイトで同じなので、写しのファイルは 1 つも変わらない(変わるのは `README.md` と `kokewm.patch` の前置きの rev だけ)。手順は `third_party/smithay/README.md` の「上げ方」。
3. **patch**
   - 1–13 は当て直した。外したものはない。証拠: 24647fc が変えたファイルは `DCO.md`(写す範囲の外)だけで、1–13 のファイルのどれでもない。patch は 24647fc の取り出した木に fuzz も行のずれもなく当たり、当てた木は写しと同じ(`diff -r` が空)。upstream は同じ直しを入れていない。
   - `kokewm.patch` は手順の 4 で作り直した(前置きの後に、ファイルごとの `diff -u` を patch の番号の順に 14 のファイル)。作り直したものは、前置きの rev の 1 行のほかは前の `kokewm.patch` とバイトで同じ。`check.sh` の逆当ても通る。
   - **ピンの照らしを `check.sh` に足した**: `kokewm.patch` の 1 行目の rev と `third_party/smithay/README.md` の「元」の rev が、workspace の `Cargo.toml` のピンと同じことを確かめる(上げの 3 つの場所の 1 つを書き忘れると門が落ちる)。今度の上げは写しのコードを変えないので、振る舞いの試験で赤にできるものがない。この照らしが上げの唯一の新しい守りで、赤はピンだけを書き換えた木で見た(`third_party/smithay is not of the pinned Smithay rev 24647fc…`、rc 1。`target/m6/start/red/A0-pin-check/`)。
   - patch 9–13 の決定 4 のユーザーの承認は、前のまま待っている。
4. **drm-ffi**: 24647fc の `Cargo.toml` は変わらないので、drm、drm-ffi、drm-sys の版も写し(`third_party/drm-ffi`)も変わらない。
5. **upstream の変化と kokeWM への意味**(023b78b..24647fc。1 コミット)
   - 24647fc: `DCO.md`(Developer Certificate of Origin の文)の著作権の行を、元の文の行(「Copyright (C) 2004, 2006 The Linux Foundation and its contributors.」)に戻し、末尾に改行を足した。文書だけで、写す範囲の外。kokeWM のビルド、振る舞い、ライセンスの扱い(ADR-001)は変わらない。
   - **m6-plan の A0 が見るとした 3 つ**(1.1 の「プロトコルの binding」の行): `Output::client_outputs(&client)`(`SU/wayland/output/mod.rs:295`。そのクライアントが bind した `wl_output` の resource を返す。W3 の `output_enter` が使う)、`DrmCompositor::clear`(`SU/backend/drm/compositor/mod.rs:4113`。DPMS を off にし、面を外し、待つフレームを捨てる。次の `queue_frame` で点く。kokeWM は `output::drm::kms` の `turn_off` で使う。patch 13 の `clear` の規則は面の側の `SU/backend/drm/surface/atomic.rs`。3 の 24 の「切った出力にフレームを求めない」はこの文書のまま当てはまる)、wayland-server の版(写しの `Cargo.toml` の要求は wayland-server 0.31.13、wayland-backend 0.3.15、wayland-protocols 0.32.13、wayland-protocols-wlr 0.3.12 のまま。ロックは wayland-server 0.31.14、wayland-backend 0.3.17 で、m6-plan 1.3 の「wayland-rs 0.31.14 / backend 0.3.17」と同じ)は、どれも 023b78b のまま。`use_vrr`(`SU/backend/drm/compositor/mod.rs:2756`)と patch 13 の `try_vrr_without_modeset` も変わらない。
   - m5a-plan 2.1 の 1 の一覧と patch 13 のファイル、入力、IME、explicit sync、xdg、キャプチャ、ext-foreign-toplevel-list の道も変わらない(24647fc は `src/` に触れない)。m5a-plan、`m5a-tables.md`、ADR-028 の `SU/` の行はそのまま読める。
6. **読み直したこと**: 出自の grep(ADR-001 の追記 M3-0 の 2)は 24647fc の写しでも同じ 7 行が同じ行番号で当たり、新しい当たりはない。24647fc の `DCO.md` は写さないので、出自の規則の外のことはない。
7. **試験と関門**: 関門(ADR-025 決定 4: `check.sh`、`check-cs.sh`、`check-gpu.sh -p kokewm-core`、e2e の煙の段、IME、VK、キーボードの e2e を名で)は作業木で回した: `check.sh`(試験 5063、失敗 0、無視 17。Smithay の写しの試験 16 本とピンの照らしを含む。fmt、clippy、check-deps、check-forbidden、check-spdx も ok)、`check-cs.sh`(C# 380)、`check-gpu.sh --tier smoke -p kokewm-core -p kokewm --no-fail-fast`(kokewm-core の GPU の試験 3709 が 249.5 秒(遅い 1、skip 17)、煙の e2e 25 本が 60.8 秒)、IME と入力の e2e 16 本(`nested_ime::`、`nested_input::`、`nested_shell_input::`、`nested_security_context`。41.8 秒)が全部通った。前に `no-gpu` もユーザーの kokewm も kokewm-reap もなく、指紋は 2 回とも前後で変わらない(28 行、試験の runtime の外した process 0)(`target/m6/start/MS0-logs/`)。`--tier full` は統合の主の作業木の門で。
8. **止める点**(ADR-025 決定 5、m6-plan 2.3): 取得はできた、IME の e2e は壊れていない、合わせは門の照らし 1 つと文書だけ(暦で 1 日の内)。当たらなかった。

## 追記: M8 の普段使いの Smithay の patch 14–16(2026-11-24。ユーザーの承認待ち。2026-11-26 に承認)

M8 の普段使いで、2026-11-24(と M7 の版の 11-16、11-18)に Firefox が落ちた件(kokewm が開けるファイルの上限に届いた。judgment-log 135 章)の直しの W2 と W3。決定 4(patch はユーザーの承認の後)に対して、指揮の決め(135.1 の J-10113)で出どころ A で入れ、**ユーザーの承認待ち** と印した。承認は下の wayland-backend の patch と一緒に聞く。中身、残した端、試験は `third_party/smithay/README.md` の 14–16。(2026-11-26 にユーザーが承認した: 下の wayland-backend の patch と patch 17 と一緒に「全部承認」。judgment-log 143.1 の J-11001。upstream に出すかは下の 3 のまま、ユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記))

1. **なぜ**: 溜まった Firefox の生きた映像の wl_buffer(1 つに fd 2 つ)が誰のせいかは五分五分だった: Firefox の漏れか、24647fc が wl_buffer.release を出さない 2 つの道か。(A) wl_subsurface を壊すと surface の親を外すが `sync` を true のまま残し、`is_effectively_sync` は親のない surface を同期と答えるので、その後の commit がいつまでも溜まり、当たらず、置き換えたバッファが release されない。(C) wl_surface の破棄は current と pending のバッファだけを release し、溜まった cache の項のバッファは release せずに落とす。どちらもコードで確かめた(診断の release の見方)。そして外からは、クライアントが release されたバッファを持ち続けることと、Smithay が release しないことを見分けられなかった。
2. **形**:
   - 14(W2。135.4): どの wl_buffer.release も `wayland::buffer::release` を通り、dmabuf のバッファならその `Dmabuf::releases()` を数える。`CachedState::queued()` は当てていない状態を読む。Smithay の振る舞いは変わらない。kokeWM は commit でその数を覚え、census が生きた dmabuf を release の状態で分ける(`app::dmabuf`)。
   - 15(W3。135.5): 壊した surface の溜まった状態のバッファを、それぞれ 1 回 release する((C) の直し)。(2026-11-27 に中身を変えた: 描きの状態が表示しているバッファも飛ばし、そのバッファは最後の使い手が放した時に 1 回 release される。ユーザーが承認した: judgment-log 145.1 の J-11131。下の追記「M8 の Codex の見直し R の W4」)
   - 16(W3。135.5): wl_subsurface の destroy の要求で、surface が生きていれば親を外し、`sync` を false にし、溜めていたものを非同期の commit と同じく当てる。その後の commit もすぐ当たり、置き換えたバッファが release される((A) の直し。wl_surface.commit の「実質同期から実質非同期に移ると、列の同期の更新は非同期の更新になる」と、wl_subsurface の「主の surface はいつも非同期とみなせる」による)。`get_subsurface` は `sync` を true にし直す。kokeWM は孤児の frame callback を fallback で答える(135.5 の J-10166)。
3. **upstream**: どれも upstream に出せる形にした。出すかどうかは決定 4 のとおりユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記)。
4. **否のとき**: 14 を外すなら、census の分け(`app.dmabuf_never_attached`、`app.dmabuf_attached_unreleased`、`app.dmabuf_released_idle`)と holders の行の `queued` が kokeWM から外れる(135 章の F3)。15 と 16 を外すなら、(A) と (C) の道が戻る。`kokewm.patch` の前置きの段落と末尾のファイルの節を、`third_party/smithay/README.md` の上げ方の 4 で作り直す。
5. **誰のせいかの決め**: この版の後のユーザーの長いセッションの census の分けで決める(135.1 の J-10111。`docs/daily-use.md` の「Firefox が落ちた件と開けるファイルの上限」)。

## 追記: wayland-backend の写しと patch(2026-11-24。ユーザーの承認待ち。2026-11-26 に承認)

上の件の直しの W4(judgment-log 135.6)。決定 3 のソフトフォークの規則(ブロッカーが出たときだけ作る、1 節の 1 行を消せば戻せる、patch を小さく保つ)を、drm-ffi の写し(上の追記)と同じく、Smithay と kokeWM の下の wayland-backend にも当てる。出どころ A で入れ、**ユーザーの承認待ち**(Smithay の patch 14–16 と一緒に聞く)。(2026-11-26 にユーザーが承認した: Smithay の patch 14–17 と一緒に「全部承認」。judgment-log 143.1 の J-11001。upstream に出すかは下の 6 のまま、ユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記))

1. **ブロッカー**: kokewm が開けるファイルの上限に届くと、カーネルはクライアントのメッセージのバイトを渡し、入れられない fd を落として `MSG_CTRUNC` を立てる。wayland-backend 0.3.17 の rs の `Socket::rcv_msg` はそれを見ず、fd を落とされた要求は次の要求の fd を取り、それ以後の fd はどれも 1 つずつずれた。Smithay の dmabuf の大きさの確かめが、ずれた fd に out_of_bounds を送り、Firefox は落ちた(2026-11-24)。同じ backend は、止まったクライアントを 4 KiB 後に `ConnectionClosed` で黙って切った(2026-11-16 の「Broken pipe」)。kokeWM の側では閉じられない(受けの道は backend の中)。kokeWM の上限を上げても(135 章の W1)、上限そのものはなくならない。
2. **形**: crates.io の 0.3.17 の `.crate`(sha256 はロックの checksum と同じ)の中身をそのまま `third_party/wayland-backend/` に写し(upstream の `README.md` は kokeWM のものに置き換えた)、`kokewm.patch` を当てる。workspace の `[patch.crates-io]` の `wayland-backend = { path = "third_party/wayland-backend" }` が、Smithay の wayland-server と kokeWM の wayland-client の依存をそこへ向ける。戻すのは、その行と写しの木を消すこと。依存の側(ADR-007): kokewm-core の外部依存の表と版のピンは変えない(wayland-backend は推移の依存のまま)。`Cargo.lock` の変化は、その項目から `source` と `checksum` が消えることだけ。写しは MIT のままで SPDX のタグを付けない(ADR-001 決定 3)。member でないので、workspace の `unsafe_code = "deny"` はかからない(patch は unsafe を足さない)。`check-deps.sh` のライセンスの規則は写しの manifest の MIT を読み、`check-forbidden.sh` は写しも見る。
3. **patch**(MIT。upstream に出せる形):
   1. `MSG_CTRUNC` で `rcv_msg` は届いた fd を閉じて `FdsLost` を返し、server はそのクライアントに wl_display の `implementation`(3)を送って終える。client は接続の誤りとして残す。
   2. Linux と Android では、完全な形で届いた要求の fd が列にないのはクライアントが送らなかったときなので、server は待たずに wl_display の `invalid_method`(1)を送って終える。
   3. (2026-11-27 に足した。入れる前の 2026-11-26 にユーザーが承認した: judgment-log 145.1 の J-11131。下の追記「M8 の Codex の見直し R の W4」)要求に取られない fd を 1024 より多く列に溜めた接続は、列の fd を閉じて `FdsPastLimit` を返し、server はそのクライアントに wl_display の `no_memory`(2)を送って終える。client は接続の誤りとして残す。
4. **試験**: 写しの crate 自身の試験は、dev-dependencies がこの機械の cargo のレジストリにないのでオフラインでビルドできない(cargo は member でない crate の dev-dependencies を解かず、名での試験も断る)。そこで試験は kokewm-core の `app::fd_loss_tests`(GPU なし。どれも 1 本ずつ自分のプロセスで回る。ほとんどは fd の表を埋める。2026-11-27 の 3 の 2 本は埋めず、自分の soft の上限を上げる)。`check.sh` は `cargo test --workspace` でそれを回し、`kokewm.patch` の逆当てと、`Cargo.lock` が wayland-backend をこの写しだけに解くこと(別の版が求められると cargo は警告だけで `[patch]` を使わず、直しが黙って外れる)を確かめる。`scripts/test-smithay.sh` の Smithay の写しも同じ patch を当てる。
5. **上げるとき**: wayland-rs か Smithay を上げて wayland-backend の版が動けば、新しい版を同じく写して patch を当て直す(`check.sh` の版の確かめが落ちて知らせる)。upstream が同じ直しを入れていれば、写しと行を消す。upstream が 0.3.17 の後に直したかは、ネットなしで確かめていない。
6. 由来、試験の一覧、外し方は `third_party/wayland-backend/README.md`。upstream(Smithay/wayland-rs)に報告するかどうかは、ユーザーが決める(2026-12-10: 報告しない(基本的には)。下の追記)(決定 4)。

## 追記: M8 の普段使いの Smithay の patch 17(2026-11-26。ユーザーが承認した)

M8 の普段使いで、a ThinkPad with Intel UHD 620 (Kaby Lake) で Firefox を開くとセッションが止まり(exit 4)、ユーザーの Arc でも 2026-11-25 に 1 回、2026-11-26 に 69539e45 の版で何度も止まった件(judgment-log 143 章)の H3。決定 4(patch はユーザーの承認の後)に対して、ユーザーが patch 14–17 と wayland-backend の patch をまとめて承認した(2026-11-26「全部承認」。143.1 の J-11001)。中身と試験は `third_party/smithay/README.md` の 17、判断は 143.3(J-11057–J-11067)。

1. **なぜ**: 24647fc の `DrmCompositor::render_frame` は、primary より上のオーバーレイの面が見せる要素ごとに、その代わりの `OverlayPlaneElement`(stand-in)を primary の要素の前に置く。stand-in は要素の不透明の領域を主張するので damage tracker はその後ろを描かず、stand-in の draw も何も描かなかった。kokeWM の renderer は、シーンの中身が分からなくなった後のフレームがすべての画素を描くことを確かめる(`KC/vk_smithay/coverage.rs`。ADR-028 決定 12 の道の変わりの全面の無効化の後)。それで、不透明なクライアントのバッファ(アルファのない XRGB や NV12 も)をオーバーレイに載せた次の全面の描き直しは `IncompleteSceneRepair` で落ち、同じ面の割り当ての再試行も落ちて 9 回目でセッションが終わった。stand-in は Smithay の私的な要素で、kokeWM の側からはその下を描けない。kokeWM だけの別案は、オーバーレイだけの道の変わりではシーンを無効にしない(ADR-028 決定 12 を変える。ユーザーの判断が要るので採らない: 143.1 の J-11007)か、候補の要素の不透明の領域を落とす(候補が合成される間も毎フレームその下を描く手間)。
2. **形**(patch 17): `OverlayPlaneElement::draw` は、damage の各矩形と、渡された不透明の領域(tracker が出力で切り、後ろの framebuffer effect で削ったもの。`self.opaque_regions` ではない)の各矩形の交わりに `dst.loc` を足し(`HolepunchRenderElement` と同じ)、空でなければ透明(`Color32F::TRANSPARENT`)で `frame.clear` する。領域の外(stand-in の geometry は領域の外接矩形で、そこには後ろの要素が描いた)は消さない。消した画素は、その上のオーバーレイの不透明なバッファが隠す(stand-in は要素の不透明の領域だけを主張するので、primary の形式にはよらない。2026-11-26 の直しで理由を改めた: judgment-log 143.7)。型は出す(`compositor/mod.rs` の `#[doc(hidden)] pub use elements::OverlayPlaneElement`。`Debug` と文を足した): 合成器が試験で primary の描画を写すとき、この stand-in そのものを描ける(kokeWM の `FakeScanout`)。注は upstream の得(中身を保つ renderer、直すべき画素をすべて描くかを確かめる renderer)を言い、kokeWM の名を出さない。
3. **`kokewm.patch`** は 17 になった。`README.md` の上げ方の 4 で作り直した(`target/smithay-upstream` の 24647fc から。ネットなし): 前置きの頭の文と 17 の段落、`mod.rs` の diff は 13 と 17 を運び、`elements.rs` の diff を最後に足した。ほかのファイルの diff はバイトまで前と同じ。24647fc を取り出した木に当てると `src` 全体が写しと同じになり、`check.sh` の逆当ても通る。
4. **試験**: kokeWM の試験(`README.md` の 17 の試験の段): GPU なしの `vk_smithay::coverage` の `overlay_stand_in`(この stand-in を damage tracker で記録の renderer に描き、kokeWM の coverage の検査で確かめる。8 つの transform)、`FakeScanout`(この stand-in を描く)の上の L2(`app::output_planes::tests`)、Arc の render node の L3(`app::tty::gpu_tests::scanout`)。Smithay の側の単体の試験は書かない(`DummyRenderer` の clear は何も記録しない)。`scripts/test-smithay.sh` は変えない。
5. **upstream**: upstream に出せる形にした。出すかどうかは決定 4 のとおりユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記)(judgment-log 付録 A)。
6. **外すなら**: `elements.rs` の diff と `mod.rs` の diff の 17 の部分を戻し(上げ方の 4 で作り直す)、`FakeScanout` の stand-in(出した型を使う)と上の試験を外す。そのときは不透明な動画をオーバーレイに載せると、描き直しの失敗と kokeWM の安全網(描けなかったフレームの次は合成。ADR-028 の追記「M8 の普段使いの HB」)の合成のフレームが交互に来る(止まらないが、5 フレームに 2 回落ちる。143.2 の J-11013)ので、`[scanout] overlay = false` か ADR-028 決定 12 の変え(上の 1 の別案)が要る。

## 追記: M8 の Codex の見直し R の W4(2026-11-27。2026-11-26 にユーザーが承認した)— wayland-backend の patch 3、Smithay の patch 15 の中身の変え

M8 の Codex の見直し R(記録 `docs/design/m8-merge-review.md`)の C6-2(critical)と C6-1 の直し(judgment-log 145.3 の J-11179–J-11182)。決定 4(patch はユーザーの承認の後)のとおり、**入れる前にユーザーが承認した**(2026-11-26、R の問い 4 の答え。指揮の写しは「Q4 approve the wayland-backend patch item 3 (about 1024 fds per client) and the change to Smithay patch 15 (C6-1)」。judgment-log 145.1 の J-11131)。中身、試験、赤は `third_party/wayland-backend/README.md` の 3 と `third_party/smithay/README.md` の 15。

1. **なぜ**(C6-2): 0.3.17 の rs の `BufferedSocket` は、受けた fd を、それを取る message が来るまで上限なく列に積んだ。1 バイトに fd 28 個を付けた `sendmsg` を繰り返すクライアントは、どの要求にも取られない fd で kokeWM の fd の表を埋め、ほかのクライアントの fd はカーネルに落とされた(上の wayland-backend の追記の patch 1 で code 3)。列は backend の中にあり、kokeWM の側では抑えられない。
2. **wayland-backend の patch 3**: `fill_incoming_buffers` は、受けた後に列の fd が `MAX_FDS_QUEUED`(1024。libwayland の `wl_connection` の `fds_in` と同じ数。記憶から、源では確かめていない)を越えると、列の fd をすぐ閉じて `FdsPastLimit`(種類 `Other` の `io::Error`)を返し、この接続はもう読まない。server はそのクライアントに `wl_display.error` の `no_memory`(2)を「this client sent more than 1024 file descriptors that no request has taken」で送り、そのクライアントだけを終える。client は接続の誤りとして残す。fd が足りているときの道と、正当なクライアント(libwayland のクライアントは 28 個ごとにバイトと一緒に flush する)の道は変えない。`kokewm.patch` の前置き(題と 3)と 2 つのファイルの diff は、cargo の展開した 0.3.17 から `diff -u --label` で作り直した(前へ当てると写しの木とちょうど同じになり、`check.sh` の逆当ても通る)。
3. **kokeWM の側**(patch でない): 1 つのクライアントの wl_shm の pool、shm の wl_buffer、dmabuf の params が kokeWM に持たせる fd を数え(`app::client_fds`。上限の見積り)、8192 を越えたクライアントを fd の見本で終え、90 % の落としもその fd を数える(145.3 の J-11180)。要求の時に枠を取る形(params の `add` と wl_shm の `create_pool` で数える)は Smithay の新しい patch が要り、承認がないので入れていない(決定 4。judgment-log 付録 A)。上限の値を書いて、付録 A の候補「合成器の fd 表」を閉じた(145.3 の J-11181)。(2026-11-27、W4 の直しの段)数えるものに、壊した後も surface が見せるバッファ、timeline、commit 前の security context を足し、commit した listener は全体で 1024 にした(J-11208–J-11210)。上限はどれも接続ごとで、1 つのプログラムの多くの接続は縛らないので、候補は閉じず開いたままに改めた(J-11211)。(2026-12-10)ユーザーの答え「おすすめで」で今のまま(pid ごとの上限は入れない。合成器の fd 表の問いは閉じ、残る道は知っている限界: judgment-log 150 章の J-12542)。
4. **Smithay の patch 15 の中身の変え**(C6-1。J-10211 の重複に新しい点): 前の 15 は、壊した surface の溜まった状態のバッファを release するとき、溜まった commit が表示中のバッファを付け直していれば、それも流しで release した。描きの状態(`RendererSurfaceStateUserData`)はそのバッファを current から取っているので重なりの飛ばしに当たらず、描きの状態や飛んでいるフレーム、scanout がまだ読む間に最初の release が出て、破棄の hook で 2 度目が出た(J-10211 は 2 度目だけを書いていた。2026-11-27 に注を足した)。変えた後: `PrivateSurfaceData::cleanup` は、cached state の guard を取る前に(`update_buffer` と同じ lock の順)描きの状態のバッファを読んで `released` に入れ、流しはそれを飛ばす。表示中のバッファは最後の使い手が放した時に 1 回 release される(`InnerBuffer` の Drop)。`kokewm.patch` の tree.rs の節は `target/smithay-upstream` の 24647fc から作り直し、15 の文を直した(24647fc を取り出した木に前へ当てると写しの木とちょうど同じ)。残した端: 壊す時の pending(まだ commit していない attach)が表示中のバッファなら、24647fc の `cleanup` のとおりすぐ release する(15 の外の upstream の振る舞い。README の残した端)。 (2026-12-10)残した端は広げない(ユーザーの答え「おすすめで」。judgment-log 150 章の J-12542)。
5. **試験**(GPU なし。kokewm-core): `app::fd_loss_tests::a_client_whose_fds_no_request_takes_is_ended_past_1024`(生のソケット。自分のプロセスで回り、自分の soft の上限を 4096 に上げる。直しの段がちょうど 1024 の境の `a_client_whose_fds_no_request_takes_reach_1024_stays_until_one_more` を足した。上限を留める試験で赤はない: J-11219)と `app::dmabuf::release_state_tests::a_shown_buffer_queued_again_is_released_once_its_last_user_goes`。どちらも直す前の写しで赤を見た(前のは終わらず server の fd が 1120 増えた、後のは A が破棄で 1 回と clone を落として 2 回目)。
6. **upstream**: どちらも upstream に出せる形にした。出すかどうかは決定 4 のとおりユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記)(judgment-log 付録 A)。
7. **外すなら**: patch 3 は `socket.rs` と `client.rs` の 3 の部分を戻して `kokewm.patch` を作り直し、上の 1 本目の試験を外す(列はまた上限なし)。15 の変えは `tree.rs` の飛ばしを戻す(表示中のバッファの早い release と 2 度の release が戻る)。

## 追記: M8 の Codex の見直しの W5 の Smithay の patch 18(2026-11-28。ユーザーが承認した)

m8-cpu の Codex の再見直し(`target/codex-review/m8-cpu/p4-recheck.md`)の RC-08(critical。vendoring した親コミットからの穴で、m8-cpu の外。judgment-log 146 章の J-11906 と付録 A の項)の直し。決定 4(patch はユーザーの承認の後)のとおり、**入れる前にユーザーが直すと決めた**(2026-11-28。Smithay の patch 18 として。上流には報告しない。judgment-log 145.1 の J-11269)。中身、試験、赤は `third_party/smithay/README.md` の 18、判断は judgment-log 145.5 の J-11273–J-11277。

1. **なぜ**: 24647fc の `PrivateSurfaceData::reorder`(`src/wayland/compositor/tree.rs`)は、`wl_subsurface.place_above` と `place_below` の相手が親の列(親の children。親自身とその子が描く順に並ぶ)にあることだけを確かめ、subsurface 自身も受けた。列のいちばん上の子を自分の上に置くと、列から外した後で列の長さを越える位置に `Vec::insert` して panic し、dispatch に `catch_unwind` はないので kokeWM が落ちた: どのクライアントも、subsurface を 1 つ作って 1 つの要求を送れば落とせた。要求は Smithay の handler が直に当てるので、kokeWM の側では止められない。
2. **形**(patch 18): `reorder` の頭で、相手が subsurface 自身なら `Err(())` を返す。`handlers.rs` の `PlaceAbove` と `PlaceBelow` の腕(24647fc のまま)は `Err` で `wl_subsurface.bad_surface` を送るので、クライアントは切られる(プロトコル: 相手は兄弟か親で、この sub-surface 自身を含むほかの surface は protocol error)。自分の位置の `unwrap` は変えない(親を持つ surface は必ず親の列にいる)。兄弟と親を相手にした並べ替えは変わらない。
3. **`kokewm.patch`** は 18 になった。`README.md` の上げ方の 4 で作り直した(`target/smithay-upstream` の 24647fc から。ネットなし): 前置きの頭の文に 18 の句を足し、18 の段落を足し、`tree.rs` の diff に hunk が 1 つ増えた。ほかのファイルの diff はバイトまで前と同じ(同じ手順で変える前の木から作り直すと前の `kokewm.patch` とちょうど同じになることを先に確かめた)。24647fc を取り出した木に当てると `src` 全体が写しと同じになり、`check.sh` の逆当ても通る。
4. **試験**: kokeWM の L2 `app::compositor::tests`(GPU なし。3 本: 自分の上、自分の下、守りの兄弟と親)。自分の上と下の 2 本は 18 の前の木で赤を見た(上は panic、下は誤りが来ない)。Smithay の側の単体の試験は書かない(`scripts/test-smithay.sh` は変えない)。
5. **upstream**: upstream に出せる形にしたが、ユーザーの決めで報告しない(決定 4)。
6. **外すなら**: `tree.rs` の 18 の hunk を戻して上げ方の 4 で作り直し、上の 2 本を外す(自分の上に置く要求で kokeWM が落ちる道が戻る)。

## 追記: M8 の普段使いの Smithay の patch 20–21(2026-12-06。20 はユーザーが決めた。21 はユーザーの承認待ち。2026-12-07 に承認)

M8 の普段使いで、mako の通知をクリックしても窓にフォーカスが当たらない件(judgment-log 148 章)の KM1 と KM5。決定 4(patch はユーザーの承認の後)に対して、20 はユーザーの答え「KM1+KM2+KM5 (Recommended)」(148.1 の J-12268)が KM1 として決めた(出どころ U)。21 は KM5 のための口で、答えの KM5 の文(断りと打鍵で止めた活性の INFO の行)の外なので、出どころ A で入れ、**ユーザーの承認待ち**と印した(148.2 の J-12288)。(2026-12-07 にユーザーが承認した: 「承認する (Recommended)」。148.8 の J-12336。upstream に出すかは下の 6 のまま、ユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記))断られても 21 だけを外せるように別の番号にした。中身、試験、赤は `third_party/smithay/README.md` の 20 と 21。

1. **なぜ**: 24647fc の `XdgActivationState` はトークンのデータを `retain_tokens` で不変の参照としてしか渡さず、合成器は、トークンを求めた面(`xdg_activation_token_v1.set_surface`)が壊れたとき、トークンを捨てるか、面の handle(とその面のデータ)を持ち続けるかしかできなかった。kokeWM は捨てていた(台帳の `surfaces` のため)ので、通知の面をクリックの 1 フレーム後に壊す mako のトークンでアプリが求めた活性は、Smithay が知らないトークンとして黙って捨てた(`dispatch.rs` は知らないトークンをどの handler にも渡さない)。kokeWM はそれを「何も起きなかった」と分けられなかった。
2. **形**: 20: `XdgActivationState::forget_surface(&mut self, surface: &WlSurface)`。その面で作ったトークンのデータの `surface` を `None` にし、トークンは合成器が外すまで残る(wlroots の `token_handle_surface_destroy` と同じ)。21: 提供のメソッド `XdgActivationHandler::unknown_token_activation(&mut self, surface: WlSurface)`(既定は何もしない。今の実装はそのまま build できる)を、`dispatch.rs` の Activate の腕がトークンを知らないときに呼ぶ。kokeWM は 20 を面の破棄で呼んで自分の事実も残し(ADR-018 の追記「M8 の普段使い(2026-12-06。起動とフォーカス)」の 3)、21 で、面が窓なら INFO の行を書く(同じ追記の 5)。
3. **`kokewm.patch`** は 21 になった。`README.md` の上げ方の 4 で作り直した(`target/smithay-upstream` の 24647fc から。ネットなし): 前置きに 20 と 21 の段落、`src/wayland/xdg_activation/mod.rs` の diff(20 と 21 を運ぶ)と `dispatch.rs` の diff(21)を最後に足した。ほかの所は前のまま(足しだけ)。24647fc を取り出した木に当てると `src` 全体が写しと同じになり、`check.sh` の逆当ても通る。
4. **試験**: kokeWM の L2(GPU なし。`app::activation::tests`): 20 は `a_token_outlives_the_surface_it_was_asked_for_with`、`a_token_outlives_its_layer_surface` と守りの台帳の試験、21 は `an_activation_with_an_unknown_token_is_told_at_info`。初めの 2 本と 21 の 1 本は、直す前の木で赤を見た(148.4 の J-12309、J-12314)。Smithay の側の単体の試験は書かない(patch 18 と同じ訳)。`scripts/test-smithay.sh` は変えない。
5. **upstream**: 出すかどうかは決定 4 のとおりユーザーが決める(2026-12-10: 出さない(基本的には)。下の追記)(judgment-log 付録 A)。
6. **外すなら**: 20 は `mod.rs` の 20 の部分を戻し(上げ方の 4 で作り直す)、kokeWM は面の破棄でトークンを捨てる前の形に戻る(mako の最後の通知のクリックの活性がまた黙って落ちる)。21 は前置きの 21、トレイトのメソッド、`dispatch.rs` の呼びを戻して `mod.rs` の diff を作り直し、kokeWM の上書きと試験 1 本を外す(知らないトークンの活性はまた黙る)。

## 追記: GitHub での公開と AUR(2026-12-08)

リポジトリを GitHub に移して公開し、AUR に出す(2026-12-15 に言い方を改めた)。写しの 3 つ(`third_party/`)は、本体のリポジトリに置いたまま移す(ユーザーの決定、2026-12-08。fork と submodule、写しだけの別のリポジトリと比べたうえで写しのままにし、要れば後で外す)。

1. **なぜ**: ルートの `Cargo.lock` には git の取得元がない(写しの 3 つは path の項目)。そのため、GitHub がタグから作るアーカイブだけで、Arch の Rust の手順(`cargo fetch --locked`、`cargo build --frozen`)が crates.io だけを取って通るはず(根拠は追記「M3-0 の Z1 の上げ」の 1 の `cargo metadata --offline` と、`install-session.sh --offline` のビルド。空の `CARGO_HOME` での確認はまだ)。submodule の中身はそのアーカイブに入らない。また、`third_party/` に触れたコミット 32 件のうち 28 件は、kokeWM の側(`crates/`、`policy/`、`scripts/`、`data/`)も同じコミットで変えている。fork に分けると、それが毎回 2 つのリポジトリの commit と push になる。
2. **外すなら**: 決定 3 の形(`sim1222/smithay` の枝に patch をコミットとして積み、`[patch]` の git と rev で当てる)に移る。`third_party/` の約 9 割は Smithay なので、Smithay だけを移せば足りる。drm-ffi と wayland-backend は小さく、crates.io の版が元なので、写しのまま残せる。
3. **ライセンスの表記**: ADR-001 の追記「公開の前の third_party の表記」(`REUSE.toml` の注釈、`third_party/README.md`)。

## 追記: upstream へは出さない(2026-12-10。ユーザーの決定)

決定 4 は「upstream へのパッチ提出は前提にしない」とし、出すかどうかは各追記で「ユーザーが決める」と開いていた。2026-12-10 にユーザーが答えた(judgment-log 150.1 の J-12538)。ユーザーの言葉は「しない」と「報告は基本的にはやりません。」。読みは 150.6 の J-12559。

1. **範囲**: (A) vendored の patch の提出(Smithay の 1–21、wayland-backend の写しの 1–3、drm-ffi の写しの patch)、(B) 同じ upstream への不具合の報告(drm-ffi の B3-01: judgment-log J-020。Smithay のカーソルの stride の未検査: J-1865)、(C) ほかのプロジェクトへの報告(wlroots: J-090。Firefox の F6: J-10287)を、どれも基本的にはしない。patch 18 は前から報告しない(J-11269)。
2. **時**: これからの patch(22 から)にも当てる。各追記の「出すかどうかは決定 4 のとおりユーザーが決める」は、この追記で閉じた(各所に 2026-12-10 の日付の注を足し、前の文は残す)。「基本的には」なので、ユーザーがどれかを出す、報告すると決めればそれを採る。
3. **残すもの**: patch を upstream に出せる形(小さく、公開の API を足すだけ、1 節を消せば戻せる)に保つのは、上げのときに当て直し、upstream が同じ直しを入れたかを比べるための形の決まりとして残す(決定 3)。出す約束ではない。上げのたびに upstream が同じ直しを入れたかを見る作業(`third_party/smithay/README.md` の上げ方)と、I3-01 の見張り(ADR-025、judgment-log J-8264)は続く。新しい patch には今までどおり決定 4 の承認が要り、出さないのでローカルの patch のまま残る。
4. **変えたもの、変えないもの**: コード、patch の中身、`kokewm.patch`、`scripts/check.sh` の確かめは変えない。`third_party/smithay/README.md`、`third_party/drm-ffi/README.md`、`third_party/wayland-backend/README.md` の「出すか(報告するか)はユーザーが決める」の文を、出さない(報告しない)に改めた。

## 追記: M8 の Codex の見直しの直しの波の Smithay の patch 22(2026-12-10。ユーザーが承認した)

M8 の Codex の見直し(W8..SHOT。答えは `target/m8/cxr/`、仕分けは `target/m8/cxr/triage/`)の SHOT-A#1(critical。窓のスクリーンショットの見直しが見つけた、vendoring した 24647fc からの穴)の直し。決定 4(patch はユーザーの承認の後)のとおり、**入れる前にユーザーが承認した**(2026-12-10、答え「承認する (Recommended)」。推奨の (b): 64 ビットの幾何、`get_popup` と `reposition` で `invalid_positioner`、`compute_offsets` を 64 ビットで計算して収める、kokeWM の `place_popup` を 64 ビットで。judgment-log 151 章の 151.1 の J-12572)。中身、試験、赤は `third_party/smithay/README.md` の 22、形の判断は 151.3 の J-12573、kokeWM の側と試験は J-12574。

1. **なぜ**: 24647fc の `xdg_positioner` は大きさ(1 以上)だけを確かめ、anchor rect の位置と `set_offset` はどの i32 も受けた。`PositionerState` の `get_anchor_point`、`get_geometry`、`compute_offsets` と `get_unconstrained_geometry` の滑らせは i32 のまま足し引きするので、anchor rect を i32 の端に置いた positioner の `xdg_surface.get_popup` は handler より前に overflow し、offset を i32::MAX にした positioner は合成器が置くときに overflow した。dispatch に `catch_unwind` はなく、kokeWM のセッションのビルドは overflow の検査を持つ(workspace の `Cargo.toml` の `[profile.session]`。`scripts/install-session.sh` が使う)ので、どのクライアントも 1 つの要求でセッションを落とせた。要求は Smithay の handler が直に受けるので、kokeWM の側では止められない。
2. **形**(patch 22): `PositionerState::try_geometry` を足した(anchor point と geometry を 64 ビットで計算し、anchor point か popup の 4 つの辺が i32 の外なら `None`)。`get_popup` は役を与える前に、`xdg_popup.reposition` は handler を呼ぶ前にこれで確かめ、`None` なら `xdg_wm_base.invalid_positioner` を送って戻る(クライアントは切られる)。`get_anchor_point` と `get_geometry` は形を変えずに 64 ビットで計算して i32 に収め、`compute_offsets` は i64 を受けて返し、`get_unconstrained_geometry` は 64 ビットで調整して最後に結果を i32 に収める(大きさを保ち、右と下の辺が入るよう位置を寄せる)。公開の API の足しは `try_geometry` だけで、ほかの公開の関数の形は変えない。
3. **`kokewm.patch`** は 22 になった。`README.md` の上げ方の 4 で作り直した(`target/smithay-upstream` の 24647fc から。ネットなし): 先に、同じ手順で変える前の木から作り直すと前の `kokewm.patch` とバイトまで同じになることを確かめた(`target/m8/cx151/A/before-check.txt`)。前置きの頭の文の xdg の句に 22 の句を足し、22 の段落を足し、`src/wayland/shell/xdg/mod.rs` の diff(3、5 の doc の 1 行、22 を運ぶ)を作り直し、`handlers/surface.rs` と `handlers/surface/popup.rs` の diff を最後に足した。ほかのファイルの diff は前のまま。24647fc を取り出した木に当てると `src` 全体が写しと同じになり、`check.sh` の逆当ても通る。
4. **試験**: Smithay の単体の試験 9 本(`wayland::shell::xdg::tests`。`scripts/test-smithay.sh` の filter に `wayland::shell::xdg::` を足した。守り 2 本は 1 行の変異で、直した後の守り 1 本は最後の収めを外す変異で赤を見た。赤の 5 本は骨組みの木で overflow の panic か名のある assert。CP1 の見直しの後に足した守り 1 本(anchor 点だけが i32 の外)は anchor 点の確かめを外す変異で赤を見た)と、kokeWM の L2 の `app::popups::positioner_tests` 6 本(`invalid_positioner` で切られる 3 本と滑る 1 本は骨組みの木で Smithay の overflow の panic の赤を見た。anchor 点だけが外の 1 本は CP1 の見直しの後に足した。i32 の端に受けた popup を倍率 1 と 2 で置き、描き、当て、忘れる確かめ 1 本)。
5. **kokeWM の側**: kokeWM の `place_popup` と `popup_area` は自分では i32 の足し引きをしない(親の位置は f64、`area_from` の変換は飽和、間の popup の位置の和は Smithay の飽和する足し)。答えの「`place_popup` を 64 ビットで」は、`place_popup` が呼ぶ Smithay の 3 つの関数が 64 ビットで計算することで満たした(J-12574)。kokeWM には assert を足していない(セッションのビルドは debug の assert も持つので、新しい落ちる道になる)。
6. **upstream**: 上流に出せる形にしたが、出さない(追記「upstream へは出さない」、judgment-log 150 章の J-12538)。
7. **残した端**: `README.md` の 22 の残した端。22 の外の `xdg_positioner.set_parent_size` の負の大きさ(`Size::new` の debug の assert。セッションのビルドで生きている)は、CP1 の見直し(A1)が見つけた 24647fc のままの panic で、overflow ではないので 22 の承認の外にある。決定 4 のとおり patch は足さず、ユーザーに聞く(judgment-log 151 章の J-12577)。 **2026-12-11 の注: ユーザーの答え「patch 23 で断る+掃除 (Recommended)」で、patch 23 が `invalid_input` で断る(下の追記の patch 23)。この項の前の文はそれまでの状態**。
8. **外すなら**: 前置きの 22 の句と段落、`handlers/surface.rs` と `handlers/surface/popup.rs` の diff を外し、`mod.rs` を 24647fc の形(3 と 5 の doc の 1 行だけ)に戻して上げ方の 4 で作り直し、`scripts/test-smithay.sh` の xdg の filter と kokeWM の `positioner_tests.rs` を外す(i32 の外の positioner でセッションが落ちる道が戻る)。

## 追記: M8 の Codex の見直しの直しの波の Smithay の patch 23(2026-12-11。ユーザーが承認した)

CP1 の見直しの A1(22 の外の `xdg_positioner.set_parent_size` の負の大きさの panic。judgment-log 151 章の J-12577)と、それに続く掃除(`target/m8/cx151/p23-inventory/inventory.md`。2 つの独立の読み手の表を照らした: 負の大きさの N1–N5 と U1–U2、ほかの panic の P1–P5)の直し。決定 4 のとおり、**入れる前にユーザーが承認した**(2026-12-11、答え「patch 23 で断る+掃除 (Recommended)」と「全部入れる (Recommended)」。2 つ目の問いは、誤りの決まっていない core の要求(wl_surface.damage)は切らずに無視すると伝えた。judgment-log 151 章の CP1b の行)。中身、試験、赤は `third_party/smithay/README.md` の 23。

1. **なぜ**: 24647fc は、クライアントが送る数のいくつかを確かめずに `Size` にし(`Size::new` と `Point::to_size` は負の大きさを `debug_assert!` で止める)、i32 のまま足し引きし、`unwrap` した。dispatch に `catch_unwind` はなく、kokeWM のセッションのビルドは debug の assert も overflow の検査も持つ(workspace の `Cargo.toml` の `[profile.session]`)ので、どのクライアントも(sandbox のものも)1 つの要求か 1 つの commit でセッションを落とせた(`unwrap` はどのビルドでも)。要求は Smithay の handler が直に受けるか、Smithay の描きの状態が commit で写すので、kokeWM の側では止められない。
2. **形**(patch 23): プロトコルに合う誤りがあればそれを送り(クライアントは切られる)、なければ新しい切断は作らない(ユーザーの答えのとおり)。
   - 誤りで断る: `xdg_positioner.set_parent_size` の負の大きさ(`invalid_input`。0 は受ける)、`zwlr_layer_surface_v1.set_size` の i32 を超える u32(`invalid_size`)。Smithay が前から送る誤りの後に戻る: `zwp_linux_buffer_params_v1.create` と `create_immed` の 1 未満の大きさ(`invalid_dimensions`)、`wl_shm_pool.resize` の 0 以下(`invalid_fd`。wl_shm に合う誤りはなく、前からの誤りを残す)。面の offset と stride の和は 64 ビットで足す。
   - 無害に受ける: `wl_surface.damage` の 0 以下の幅か高さは捨てる。surface の damage は整数に丸める前と buffer の transform の前に surface に切り詰め(`SurfaceView::damage_to_buffer`)、大きさ 0 で見せる surface では写さない。global が消えた出力の wl_output の `get_xdg_output` は、何も知らされない xdg_output にする(wlroots と同じ)。回した出力のプレーンの置き先は 64 ビットで計算し、i32 の外なら面に置かない(合成で描く)。
   - 公開の API の形は変えない(足しもない)。`XdgOutputUserData` の private な場が `Option` になった。
3. **P5 は届く**: 掃除の表は「確かでない」とした。kokeWM の `scanout()` は transform で断らず、動画の速さの dmabuf の surface はオーバーレイの候補になり、`render_frame` は出力に重なる要素の切り詰めていない幾何を渡すので、出力が回っていれば普通のクライアントが本物の装置の上で届く、と読んだ(`target/m8/cx151/p23/P23b/record.txt`)。装置の上では確かめていない。直しは置き先を 64 ビットでちょうど計算する: 置き先は切り詰めていない source と組なので、飽和や切り詰めはしない。
4. **`kokewm.patch`** は 23 になった。`README.md` の上げ方の 4 で作り直した(`target/smithay-upstream` の 24647fc から。ネットなし): 前置きの頭の文に 23 の文を足し、23 の段落を足し、`renderer/utils/wayland.rs`、`compositor/handlers.rs`、`drm/compositor/mod.rs` の diff を作り直し、新しい 5 つのファイル(`xdg/handlers/positioner.rs`、`wlr_layer/handlers.rs`、`dmabuf/mod.rs`、`shm/handlers.rs`、`output/handlers.rs`)の diff を最後に足した。ほかのファイルの diff は前のままでバイトまで同じ。24647fc を取り出した木に当てると `src` 全体が写しと同じになり、`check.sh` の逆当ても通る。
5. **試験**: Smithay の単体の試験 8 本(CP1b の見直しで 2 本を足した。`scripts/test-smithay.sh` の filter に `backend::renderer::utils::` を、写しの features に `backend_gbm` を足した。DRM の compositor の試験はそれまで建っていなかった)と、kokeWM の L2 の 17 本(見直しで 1 本を足した。誤りで切られるものは誤りと文、ほかのクライアントが使えること。無害に受けるものは誤りがなく続けて描けること)。直しの赤はどれも名のある panic(P23a の鍵は Smithay を変える前の木で、P23b の鍵は 24647fc の式を返す骨組みの木で、N5 の L2 は守りを外した木で)、守りは 1 行の変異で赤。CP1b の見直し(C1)が見つけた丸めの飽和(source を縮めて見せる viewport の下で i32 の外から届く damage が surface の上の部分を失う。24647fc からで panic ではない)は、試験を先に書いて(直す前の木で `None` の assert の比べの赤)丸めの前に切り詰める形に直した。GPU の試験は書いていない(P5 は装置の上の道)。
6. **upstream**: 上流に出せる形にしたが、出さない(追記「upstream へは出さない」、judgment-log 150 章の J-12538)。
7. **残した端**: `README.md` の 23 の残した端。N1 の後は N5 の守りは kokeWM では wire から届かない(Smithay の単体の試験が留める)。viewporter の `bad_size` は、buffer を見せた後に取った viewport では送られない(24647fc のまま。誤りの送り漏れで panic ではなく、直すと切断が増えるので 23 では直さず、ユーザーに聞く。CP1b の見直しの C2)(2026-12-11 の注: ユーザーの答え「足さない (Recommended)」で今のまま残す。judgment-log 151 章の J-12594)。P5 の `element_config` の中の呼びと、N1 の 0 の半分は試験が留めない(CP1b の見直しの F2、F6)。wl_shm_pool の resize の切断は、誤りの決まっていない core の要求で上流が前から切っていたものを残した(C3)。大きさが尺度の倍でない buffer は最後の端の列と行に surface の damage を受けなくなった。`Seat::from_resource(..).unwrap()` の 4 所と U1、U2 は kokeWM では届かない。
8. **外すなら**: 前置きの 23 の文と段落、新しい 5 つのファイルの diff を外し、`renderer/utils/wayland.rs`、`compositor/handlers.rs`、`drm/compositor/mod.rs` を 23 の前の形に戻して上げ方の 4 で作り直し、`scripts/test-smithay.sh` の `backend::renderer::utils::` の filter と `backend_gbm` を外し、kokeWM の 23 の L2(`positioner_tests.rs` の 2 本、`app/layers/size_tests.rs`、`app/dmabuf/params_tests.rs`、`app/compositor/shm_pool_tests.rs`、`app/compositor/damage_tests.rs`、`app/output/xdg_output_tests.rs`)を外す(クライアントの数でセッションが落ちる道が戻る)。

## 参照

- [設計書 §2.3 Smithay のバージョン、§3.1 Smithay: master をピン留めし、ソフトフォークは必要時のみ、§9 リスクと対策](../design/architecture-proposal.md)
- [docs/research/01-smithay-base.md](../research/01-smithay-base.md)(Options A–F、Pitfalls)
- [M0 実装計画](../design/m0-plan.md)(workspace: Smithay の features)
- ADR-003(レンダラ境界)、ADR-007(crate と依存辺)、ADR-025(上げの周期。決定 2 を置き換えた)
