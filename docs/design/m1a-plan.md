# M1a 実装計画(Vulkan レンダラ MVP とネストモード)

設計書 `architecture-proposal.md` v0.3 の §8 M1a を、実装できる粒度に落とした計画。M0 の土台(`docs/architecture.md`)の上に、次の 4 つを作る。

- Vulkan レンダラ: `koke-gpu` と `koke-render`
- Smithay アダプタ: `vk_smithay`
- ホストの Wayland コンポジタの中で 1 枚のウィンドウとして動く**ネストモード**
- TTY: DrmCompositor

改訂履歴
- 初版(2026-09-29): 4 本の調査(ネストバックエンド、Vulkan コア、Smithay アダプタ、テストとゲート)を統合した。依存がオフラインで解決できることは `target/scratch-m1a-plan-depcheck` で確かめた(`cargo generate-lockfile --offline` と `cargo check --offline`)。
- 第 2 版(2026-09-29): 正しさとアーキテクチャの批評 2 本を反映した。争点は自分で確かめた。
  - 見え方の正解: headless sway の grim による正解を、`WLR_RENDERER=gles2` と `vulkan` の両方で測り直した(`target/scratch-oracle-r2/run.log`)。
  - 同期と Vulkan の仕様: Vulkan の同期の章(`target/scratch-spec/sync.adoc`)と `validusage.json` を見た。
  - Rust の std: 子プロセスがシグナルマスクをどう受け継ぐかを確かめた。
  - lint: モジュール単位の unsafe 許可が効くことを確かめた(`target/scratch-m1a-lintcheck2`)。
  - ホストの描画: Wayfire のプロセスのマップを見た。
  - 変更点の一覧は末尾ではなく各節に反映した。
- 第 3 版(2026-09-29): ユーザーの回答を反映した(下の「ユーザーの回答」)。
- 第 4 版(2026-09-29): Claude レビュー班による計画レビュー(Codex の代替。GPU、Smithay、アーキテクチャの 3 観点)を反映した。
  - 採ったのは、検証役が一次資料(`target/scratch-spec/sync.adoc`、Mesa の ANV の `target/scratch-anv_image.c` と `target/scratch-review-vulkan/`、wlroots、Wayfire、Smithay 928d4a9、wayland-client 0.31)と型検査(`target/scratch-review-arch`、`target/scratch-review-a1verify`)で確かめた指摘と、正しく安価な小さな指摘。
  - 同期: FOREIGN の取得バリアの src のマスクは仕様上無視される。依存の鎖は semaphore の wait と signal の stage(どちらも ALL_COMMANDS)で作るように改めた。固定するテストは純粋な `submit_plan` に移した。
  - CCS: 別のデバイスが fast clear した RC_CCS / RC_CCS_CC のクライアントバッファのサンプルを、S1 と L3 に足した。S1 は GBM の `SCANOUT | RENDERING` の確保も試す。
  - import: M1a は単一の BO の dmabuf だけを import する。DISJOINT と sync_file のマージをなくした。
  - safe な API: 資源の状態は submit の成功後にだけ書く。描画先と入力の重なり、範囲外、形式の不一致、用途の不足を契約違反にした。SPIR-V の契約検査を広げた。
  - ネスト:
    - wl_output を bind して可視性を得る。
    - fractional-scale と viewporter を必須にし、整数スケールの退避経路をなくした。
    - ack の reducer は論理サイズで照合し、serial が到着順で真に増えることを規定した。
    - ping への pong、非同期 create で作られた wl_buffer の後始末、古い frame callback の除外を足した。
  - 継ぎ目: `OutputViewSource` に `Tex` / `Err` を足して、コンパイルできる形にした。段階 0 で継ぎ目全体を型検査する。
  - 並行作業:
    - 作業者ごとの git worktree
    - 機械全体の GPU / e2e のロック
    - CP1.5 と各 CP の完了条件
    - テスト用 features の clippy
    - ビルド資源の上限
  - 整合: TTY を段階 4 に揃え、許可済みの項目の依頼文を記録に改めた。
  - 採らなかったもの:
    - ホストの `wl_output.scale` の変化のイベントと wl_compositor v6 の bind(NEST-01 の一部)。整数スケールの退避経路をなくしたので不要になった。
    - 送信の失敗を注入する GPU なしのテスト(VK-6)。規則を ADR-015 に書くだけにした。
    - ビルドの同時数を flock で制限すること(A13)。`CARGO_BUILD_JOBS` と、同時に動かす作業者の数で抑える。
- 第 5 版(2026-09-29): CP1.5(段階 1 の末尾)の統合を反映した。
  - 段階 1 の 8 人の作業者(retire、gpu、render-pure、nested-pure、host、adapter、app、adr)の実装と、担当ごとの独立したレビューと修正を、本体のチェックアウトに取り込んだ。統合したツリーで `scripts/check.sh`(テスト 411)、`scripts/check-gpu.sh -p koke-gpu`(GPU テスト 100、validation 0 件)、`scripts/check-gpu.sh -p kokewm`(フィクスチャの自己検査 3 つ)が通った。
  - 作業者が求めた逸脱と補足を、新しい節「段階 1 の実装で確定したこと(第 5 版、CP1.5)」にまとめ、API とテストの節の該当する箇所に注を入れた。主なもの: retire の `take_completed` は順序を約束しない、`FrameSpace` の `render_transform`、implicit sync は Smithay の `generate_blocker` ではなく自前の `FenceWait`、`--census-check` のキーの一覧、nested の純粋部の意味論(`poll`、最初の configure までの描画の門、非表示で始めること、probe の受理の規則、`.events` のフィクスチャの形式)、フェイクホストの設定、koke-render のフレームモデルの約束、`LayerSettings` の `syncval_shader_accesses_heuristic`、submit の API の補足、`create_pipeline` の前提。
  - 教訓: 段階 1 では作業者が target ディレクトリを共有し、別の worktree の成果物が混ざった。段階 2 以降は作業者ごとに別の `CARGO_TARGET_DIR` を使う(「作業者の規則」)。
  - ユーザー決定は変えていない。
- 第 6 版(2026-09-29): CP2(段階 2 の末尾)の統合を反映した。
  - 段階 2 の作業者(render-gpu、gpu-fix、adapter の前半と後半、output)の実装と、担当ごとの独立したレビューと修正を、本体のチェックアウトに取り込んだ。統合したツリーで `scripts/check.sh`(テスト 490)、`scripts/check-gpu.sh`(koke-gpu + koke-render + kokewm-core の GPU テスト 491、validation 0 件)、e2e(フィクスチャの自己検査 3 つ)が通った。
  - 統合担当が直したもの: `output/nested/gpu_tests.rs` のテストの後始末の誤り 4 つ、`koke_gpu::testing::SecondDevice::read_back` が返す前に自分のデバイスを settle すること。
  - 作業者が求めた逸脱と補足を、新しい節「段階 2 の実装で確定したこと(第 6 版、CP2)」にまとめ、API とテストの節の該当する箇所に「第 6 版」の注を入れた。主なもの: GPU-5 の規則(読むだけの別名は許し、書いた BO の別名を拒否)、`completion_fence` と `RenderFence::export` の意味、C9(描画の失敗はすべて無効化し、`IncompleteSceneRepair` の理由をなくした)、`NestedPresenter::resize` をなくして Output の mode に従うこと、`SceneWindow.loc` はウィンドウジオメトリの角、`SceneFrame` の型による finish の順序、`FrameCall` による変換の 1 本化。
  - 「CP1.5 のレビューで後の段階に回した指摘」の GPU-3 / 4 / 5 / 6 / 8、C3、C4、C6、C7、C9、T13b を済みにした。
  - **ユーザー決定(2026-09-30)**: shm のプールは `/proc/self/mem` から読む(監査した unsafe の copy 1 か所ではなく)。4K の計測でボトルネックなら見直す。ADR-014 の追記 1。
    - 2026-10-01: 段階 5 の R の M3 を受けて見直し、監査した unsafe の copy 1 か所に切り替えた(段階 5 の 9 の 13 と 12)。
  - ユーザー決定は変えていない。
- 第 8 版(2026-09-30): 段階 4(TTY)の実装計画を足した(「段階 4 の実装計画(第 8 版)」)。草案 1 本と 3 観点のレビュー(DRM の正しさ、セッションの安全、設計とテスト)をまとめ、ユーザーの決定を記録した。CP3 の Wayfire の確認の結果も記録した。
- 第 7 版(2026-09-30): CP3(段階 3 の末尾)の統合を反映した。
  - 段階 3 の前半(app-nested、adapter-s3、nested-t12)と後半(e2e)の作業者の実装と、担当ごとの独立したレビューと修正を取り込み、CP3 の統合レビュー(5 観点、29 件)の修正(4 人)と追加の作業(黒い画面の診断、出力フレームの受け渡し)を統合した。検査の結果は「段階 3 の実装で確定したこと(第 7 版、CP3)」。
  - ユーザーの S2 の Wayfire での確認(2026-09-30)を記録した。残りの確認は、ユーザーの決定で CP3 の kokewm の Wayfire での確認にまとめる。
  - gles2 のホストの黒い画面を調べ、kokeWM の同期は変えず、診断を足して CP3 を止めないと決めた(「段階 3 の gles2 の黒い画面」)。
  - e2e のフィクスチャが、gtk4-demo のためにデスクトップのサービスをユーザーの HOME で起動していたのを直した(コアダンプ 6 つが残った)。
  - ユーザー決定は変えていない。
- 第 9 版(2026-10-01): 段階 4 の結果(12–19。CP4 は 633b143 で、S3b もそのビルド。記録は 2e3dc5e)と、段階 5(受け入れ)の実装計画を足した(「段階 5 の実装計画(第 9 版)」)。計画は 3 観点の Claude レビュー班(Codex の代替)のレビューと反証を経た。
  - CP5 の候補(2026-10-01): 段階 5 の作業者 3 人(measure、leak、harness)の実装と、担当ごとの独立したレビューと手直しを、統合担当が先に置いた継ぎ目の上に統合し、CP5 のレビュー(確かめられた minor 7 件)の修正を加えた。記録は段階 5 の 10、テストの名前は 4.1。
  - CP5 の候補 2(2026-10-01): 段階 5 の 9 の 13 の決定で、shm のプールの読みを `/proc/self/mem` から監査した unsafe の copy 1 か所に切り替えた。記録とテストの名前は段階 5 の 12。unsafe の方針を改め、関係する節(第 6 版の履歴、段階 1、2 と 5 の記録、crate の表、外部依存、API とテストの節、「M1a で書く ADR」、リスク、後に回すこと)に「CP5 の候補 2」の注を入れた。
- 完了の記録(2026-10-08): 段階 5 の 13「M1a の完了」を足した(U1 と U2 の結果、2026-10-01 のユーザーの決定、証拠の置き場、後に回した文書の行き先、Codex の見直し)。本文の古い文は直していない(13 の D3)。

## ユーザーの回答(2026-09-29、第 3 版で反映)

- **逸脱はすべて承認された**: X11 ネストの廃止(ADR-013)、koke-color を M1b に移すこと(ADR-004 草案)、`--backend headless` と `--dump-frames` を M3 に回し e2e は headless sway の中のネストモードで行うこと、見積りの更新(M1a 10–13 週)。以下の【承認済み】はこの回答による。関係する ADR は Proposed ではなく承認済みとして書く(ADR-004 のブレンド空間そのものは M1b の比較テストまで Proposed のまま)。
- **許可された**: crates.io からの `libseat 0.2.3`、`libseat-sys`、`input 0.10.0`、`input-sys` の取得。機能を持たない `wl_seat` と no-op の `wl_data_device_manager` の広告。Wayfire を使っている間の GPU テスト(同時 2)と headless sway の e2e(同時 1)。重い計測はその都度確認する。
- **ネストの既定値は案のとおり**: スケールはホストに追従(引数で変更可)、初期サイズは論理 1280x800、app_id は `kokewm-nested`、サーバ側の装飾を要求。
- **TTY は後回し**: ネストモードを先に仕上げ(CP3 まで)、TTY の実装とユーザーのセッション(S3a / S3 / 受け入れ)はその後にまとめて行う。段階 2 の `tty` の項目と S3a は、段階 4(TTY)に移す。
- **レビューの代替**: Codex(smart-friend)は利用上限のため 2026-10-05 20:37 まで使えない。計画レビューとチェックポイントのコードレビューは、観点を分けた独立の Claude レビュー班で行い、ブランチへのコミットもそれで行う。Codex が使えるようになったら、`main` へのマージの前に Codex でまとめてレビューし直す。
- **未回答**: gtk4-demos と weston(weston-simple-dmabuf-feedback)の導入。受け入れ 1(ネスト)の前にユーザーに依頼する。

## M1a のユーザー決定(固定)

- **Vulkan だけで描く。** GLES の経路も、CPU(Pixman)の描画経路も持たない。ネストモードでも同じ。
- **ネストモード(Wayland in Wayland)を足す。**
  - kokeWM が、ホストのコンポジタ(普段使っている Wayfire)のクライアントウィンドウとして動く。
  - Vulkan で描いた dmabuf を、linux-dmabuf でホストに渡す。
  - 目的は「普段のデスクトップを離れずに開発できること」だけ。マイルストーンの予定にない WM 機能は足さない。入力・seat・フォーカスは M2 のまま。
  - M1a のネストモードに必要なのは、クライアントのサーフェスの表示、正しいフレームのペーシング、リサイズとスケールの追従だけ。
- **本命は TTY / KMS(DrmCompositor)。** ユーザーの作業を止めないので、ネストを先に作る。TTY での実行は、ユーザーと日程を決めて行う。
- **コミットは `m1a-vulkan` ブランチで、品質ゲートを通したチェックポイントごとに行う。**

## この計画で裁定したこと

4 本の調査と 2 本の批評で意見が分かれた点を、次のように決めた。**【承認済み】**の項目は設計書 §3.3 / §5.1 / §8 からの逸脱で、2026-09-29 にユーザーの承認を得た(上の「ユーザーの回答」)。

**描画とネストの方式**
- **【承認済み】X11 ネストは廃止する(ADR-013)。**
  - Smithay の features から `backend_x11` と `renderer_pixman` を外す。
  - Pixman がなくても、DrmCompositor のカーソルは memcpy の経路で動く(`SU/src/backend/drm/compositor/mod.rs:3261-3272`)。
- **ネストのホストとの同期は、M1a では implicit sync だけにする。**
  - 使うのは `DMA_BUF_IOCTL_IMPORT_SYNC_FILE` と `EXPORT_SYNC_FILE`。
  - ホストの `wp_linux_drm_syncobj` は M2 に回す。
- **ネストのバックエンドは、wayland-client 0.31 と calloop-wayland-source 0.4 で直接書く。**
  - SCTK は使わない。SCTK は configure が届いた時点で ack してしまう(`smithay-client-toolkit-0.20.0/src/shell/xdg/window/inner.rs:74-79`)。
  - SCTK には fractional-scale と viewporter の補助もない。
- **ネストのモジュールは 3 つに分ける。** 批評に従い、1 つの型に 5 つの責務が集まるのを避けた。
  - `backend::nested`: ホストの事実だけを扱う。形式、ホストの幾何、configure と ack、ペーシング、`NestedOutputDriver`(純粋)、プロトコル層。
  - `output::nested::NestedPresenter`: バッファの列、ホストへの commit、ダメージトラッカーを持つ。
  - app 層: kokeWM の出力スケールの方針と、描画状態の無効化を判断する。
- **要素列は `OutputRenderState` で 1 回だけ作り、提示部には `&[E]` で渡す。** DRM とネストで同じ組み立て方になる。
- **Smithay のトレイトは、出力単位の view(`OutputRenderer<'a>`)にだけ実装する。**
  - `VkRenderer` は固有メソッドだけを持つ。
  - これで「常に `Err(NoOutputPlan)` を返す `render()`」という罠をなくす(ADR-003 追記)。
- **`wp_presentation` は M1a では使わない。** refresh は 60 Hz で固定し、どのペーシング規則も presentation を読まないため。M2 で koke-timing と一緒に入れる。
- **ホストのウィンドウは 1 つだけ。** `HostWindowKey` は置かない。
- **ホストには fractional-scale と viewporter を必須にする**(第 4 版)。
  - ネストは Wayfire の中で開発し、headless sway で試すためだけにある。どちらも両方を持つ。
  - 整数スケールの退避経路(`set_buffer_scale`、preferred_buffer_scale、入った出力の wl_output.scale)は作らない。
  - 他のホストで要るときは後で足す(ADR-013)。

**プロセスと起動**
- **シグナル源(calloop の `Signals`)は、`app::run` の最初に作る。** ホストへの接続、GPU、GBM、どのスレッドよりも先にする。
  - calloop は、自分のスレッドのシグナルしかマスクしない(`calloop-0.14.4/src/sources/signals.rs:8-11`)。
  - bin の tracing-subscriber(fmt)はスレッドを作らないので、その前でよい。
  - 注(2026-12-03、W7 の文書の段。judgment-log 145.7 の J-11361、J-11368): 2026-12-02 の log-writer-commit から、bin はログの行を裏のスレッド `kokewm-log` で書く(fmt の層が整えた行を有界の列に積む)。そのスレッドを始めるのは、`app::run` がシグナル源を作り、開けるファイルの上限を上げた後に呼ぶ `after_setup` なので、シグナル源をどのスレッドよりも先に作るこの決めは変わらない(`docs/architecture.md` の kokewm の `log_writer`)。
- **`--run` のクライアントは、`nix::spawn::posix_spawn` で起動する。**
  - 空のシグナルマスクと、SIGINT / SIGTERM / SIGPIPE の既定の処理を指定する。
  - Rust の std の `Command` は、親のシグナルマスクを**受け継ぐ**。rustc 1.98.1 の `std/src/sys/process/unix/unix.rs:357, 734`「Inherit the signal mask」。そのため `Command` で起動すると、クライアントの SIGINT / SIGTERM が塞がれてしまう。
  - nix 0.31.3 の `posix_spawn` は safe な API で(`nix-0.31.3/src/spawn.rs:1, 160, 364`)、calloop の `signals` feature で既にロックに入っている。
- **wl_compositor は v5 のままにする**(M0 の `CompositorState::new`、`SU/src/wayland/compositor/mod.rs:696-701`)。
  - クライアントは、wl_surface.enter で受け取った wl_output.scale(ceil)を使う。
  - v6 と preferred_buffer_scale は、fractional-scale と一緒に M2 で入れる。v6 にすると全サーフェスに `send_surface_state` が必要になる(同 `:703-715`)。

**crate、型、色**
- **【承認済み】koke-color は M1b に移す。**
  - M1a の出力は SDR だけである。ブレンド空間(BT.709、符号付き gamma 2.2、1.0 = reference white)と、SDR の gamma 2.2 の出力が一致する。
  - そのため M1a の encode は、NaN を 0 にして [0, 1] に clamp するだけになり、色の定義を使う箇所がない(ADR-004 草案)。
  - 設計書 §8 の「koke-color の CPU リファレンスを最初に作る」は、M1b の最初に移す。
- **形式の型は、kokewm-core の中では Smithay の drm_fourcc(`Fourcc`、`Modifier`、`FormatSet`)に統一する。**
  - koke-gpu の自前の newtype との変換は、`vk_smithay::formats` の中だけで行う。
  - drm-fourcc 2.2.0 には DG2 の 4-tile 系の名前がない(`Modifier::Unrecognized(u64)` になる)。そのため、名前付きの定数を `kokewm-core::drm_modifiers` の 1 か所に置く。
- **koke-render の合成操作 `DrawOp<T>` を公開型にする。** 使う側は 3 つある。
  - GPU の `FrameRecorder`
  - CPU リファレンスの `RefFrame`
  - アダプタの純粋な変換関数
  - これでアダプタの変換を、GPU なしで画像まで確かめられる。
- **CPU リファレンス(`koke-render::reference`)は、feature `testing` の中に置く。** 製品のバイナリには入れない。

**テストの方式**
- **GPU テストは、feature `gpu-tests` を有効にしたときだけビルドする。** 有効にしたら GPU は必須で、見つからなければ失敗にする。libtest-mimic は使わない。
- **正解は、テスト実行時に計算した CPU リファレンスにする。** 保存したゴールデン画像は使わない。
  - 許容差は、不透明の画素で完全一致、ブレンドした画素で ±1。
  - ±1 の根拠: Vulkan の float → UNORM 変換は、隣り合う 2 つのコード値のどちらになってもよいと定めている(Vulkan-Docs `chapters/fundamentals.adoc:1760-1765`)。
- **【承認済み】`--backend headless` は M1a では作らない。** エージェントが回す端から端までのテスト(e2e)は、見えない headless sway の中でネストモードを動かして行う。
- **e2e のホストの描画は、既定を `WLR_RENDERER=gles2` にし、`vulkan` でも回す。**
  - ユーザーの Wayfire は GL で合成している。プロセスには `libgallium-26.2.3` と `dri_gbm.so` があり、`libvulkan_intel` はない。
  - headless sway は、gles2 でも renderD128 の iris で動く(`Creating GLES2 renderer`、EGL device)。
  - grim の正解は両方で測り直した。1920x1080 のスケール 1 / 1.25 / 1.5 / 2 で最大差 0、1.75 では grim が 1920x1079 を返す(`target/scratch-oracle-r2/run.log`)。
- **【承認済み】フレームのダンプ(`--dump-frames`)も作らない。** e2e の正解は、テストクライアントが描いた既知の模様と、ホストの画面(grim)を比べて得る。

**見積り**
- **【承認済み】M1a は集中作業で 10–13 週。**
  - 内訳: レンダラ 6.5–8.5 週、ネストと e2e 2.5–3.5 週、GPU テストの基盤 約 1 週。
  - 初版の 9–12 週に、次の分を足した: 独立した読み手による S1、SPIR-V の契約検査、プロトコル層のフェイクホスト、2 種類のホスト描画での e2e。
- 設計書 §8 の 6–8 週から増える。その結果、M0–M6 の合計は 45–61 週、日常運用ゲート(M2 末)までは 23–31 週、乗り換えの検討(M4 末)までは 36–48 週になる。

## 完了条件

### ゲート

通らなければ先へ進まず、ADR で方針を見直す。どのゲートが何を止めるかは、それぞれに書いた。

**S1 ヘッドレスの読み戻し(エージェント)**
- 止めるもの: CP1。
- 手順:
  1. GBM の dmabuf を、Vulkan に描画先として import する。
     - 修飾子は LINEAR、4_TILED、RC_CCS、RC_CCS_CC(2 プレーン)の 4 つ。
     - 形式は ARGB8888 と XRGB8888 の両方にする。XRGB8888 の描画先は、恒等 swizzle の view で描く(`VUID-VkRenderingInfo-colorAttachmentCount-09479`)。
     - GBM の確保フラグは `RENDERING` と、TTY と同じ `SCANOUT | RENDERING` の両方にする。scanout 用に確保した CCS の BO を描画先にする経路を、TTY のセッションより前に確かめるため。
  2. FP16 のシーンに、clear、単色、50% のブレンド、dmabuf テクスチャを描く。
  3. シーンを dmabuf に encode する。ここまでを 1 回の `vkQueueSubmit2` で行い、SYNC_FD をエクスポートする。
  4. `IMPORT_SYNC_FILE(WRITE)` で dmabuf に fence を付ける。
  5. **独立した読み手**が確かめる。別の VkInstance / VkDevice(デバイス B)が、同じ dmabuf の fd を import し、`EXPORT_SYNC_FILE(READ)` を待ってから読み戻す。
  6. 2 フレーム目の前に、デバイス B が上限付きの重いパス(約 20 ms)の後で dmabuf を読む submit を出し、`IMPORT_SYNC_FILE(READ)` で B の fence を付けておく。デバイス A は、実際に `EXPORT_SYNC_FILE(WRITE)` の fence を待ってから、ダメージ部分だけを描き直す。
  7. **別のデバイスが fast clear したクライアントバッファ**を、A がサンプルする。
     - クライアントの役のデバイス B(`SecondDevice::produce_fast_cleared`)が、RC_CCS と RC_CCS_CC の GBM バッファ(ARGB8888 と XRGB8888)を描画先として import する。FOREIGN から oldLayout `UNDEFINED` で取得する。
     - 大きさは 256x256 より大きくする(安全側の余裕)。ANV の Wa_18020603990 は小さい 32bpp の面を slow clear にするが、この DG2(Mesa 26.2.3)には当てはまらず、256x256 の RC_CCS / RC_CCS_CC も fast clear になった(`docs/research/evidence/vkcore-spike/client-size-256.log`)。適用される世代は Xe2 と見られる(未検証)。fast clear の証明は、INTEL_DEBUG=perf の子プロセスで「部分的な clear は fast clear にならない」ことを対照にして行う。
     - loadOp CLEAR を、renderArea を画像全体にして行う。ANV は全面の clear だけを fast clear にする(`target/scratch-anv_image.c` の `anv_can_fast_clear_color`)。
     - clear の色は (0.25, 0.5, 0.75, 1.0) にする。RC_CCS では既定値の (0, 0, 0, 0) も試す。続けて小さな不透明の矩形を描き、FOREIGN(`GENERAL`)に返す。
     - B は SYNC_FD をエクスポートし、`IMPORT_SYNC_FILE(WRITE)` で付ける。vkcube や GTK4 の Vulkan の描画は毎フレーム CLEAR するので、実際のクライアントはこの経路を通る。
     - A は `import_texture`(Sampled)で import し、シーンに描いて LINEAR の描画先に encode し、読み戻す。これで A のプレーン 1(clear color)のオフセットの扱いと、FOREIGN / `GENERAL` からの取得を確かめる。
- 合格の条件:
  - 全修飾子、両形式で、B の読み戻しの不一致が 0(許容差 ±1)。
  - 不透明のテクセルは 1024/1024 が完全一致。
  - 2 フレーム目: B の重いパスが読んだ内容が 1 フレーム目のままである。外側が保たれている。
  - LINEAR は、CPU の mmap でも一致する。
  - sync_file が GPU 完了後に readable になる。
  - A と B の両方で、validation(同期検証込み)が 0 件。
  - 手順 7: clear した領域と描いた矩形が一致する(±1)。
    - fast clear が実際に起きたことも確かめる。テストは自分自身を `INTEL_DEBUG=perf` 付きの子プロセスとして起動し(自プロセスの環境は変えない)、B の clear に ANV の「Slow clearing」の性能警告が出ないことを見る。
    - どの色でも fast clear を確かめられない修飾子があれば、理由を付けて失敗にする。素通りで合格にはしない。
  - 負の対照(A が待たずに描くと、B が 2 フレーム目の画素を見ることがある)は非決定的なので、`#[ignore]` の任意テストにする。
- 状況:
  - スクラッチ `target/scratch-m1a-vkcore-r2` で通っているのは、**同じ VkImage を同じデバイスで**読み戻す版だけ(`src/main.rs:882-905`)。
  - 2 フレーム目の前の待ちは空のブロックで(`:941-947`)、描画先の形式は ARGB8888 だけ(`:40`)。
  - スパイクの描画先は DONT_CARE / LOAD で(`:852-857`)、dmabuf を fast clear しない。koke-render も外部の描画先を clear しない(`EncodeDamage` は Discard か Preserve)。そのため、RC_CCS_CC のプレーン 1 は import で運ばれるだけで、中身が書かれたことはない。
  - まだ確かめていないことは 3 つある。
    - CCS / CC の中身を別の読み手がどう見るか。
    - 他のコンテキストが書いた fast clear のブロックと CC プレーンを読めるか。
    - §3.2 (b') の待ち。
  - リポジトリへ移すときに上の手順を足し、通すことがゲートになる。
  - 独立した読み手 B も同じ ANV なので、B が確かめるのは FOREIGN の受け渡しと同期である。他のドライバの CCS の読みは、S2(ホストの iris GL。gles2 の e2e)と S3a(表示エンジン)で確かめる。

**S2 ネストでの提示(エージェント → ユーザー)**
- 止めるもの: エージェントの部分は段階 3 を止める(段階 1–2 は止めない)。ユーザーの確認は CP3 を止める。
- エージェントの確認(非表示の headless sway の中):
  - 独自の `XDG_RUNTIME_DIR` を持つ headless sway を使う。
  - Vulkan で描いた模様を GBM の dmabuf として `create_immed` で渡す。渡してよいのは、起動時に非同期の `create` で受理を確かめた組み合わせだけ。
  - 次の組み合わせで、grim の画像が模様と完全に一致すること。
    - ホストの描画: `WLR_RENDERER=gles2`(既定)と `vulkan`
    - 修飾子: 4 種類
    - ホストのスケール: 1 と 1.5
  - `wl_buffer.release` 後の再利用の前に `EXPORT_SYNC_FILE(WRITE)` を待つことを確かめる。
  - リサイズ時の ack の順序と、状態だけの configure への ack(バッファなしの commit)を確かめる。
- ユーザーの確認(Wayfire): 同じスパイクを 1 回表示して見てもらう。
  - DP-4(スケール 1.0)と DP-2(スケール 1.5)の間をドラッグする。
  - リサイズ、最小化、閉じる操作をする。
  - 修飾子の段階ごとに、表示が崩れないことを見てもらう。wlroots のホストは、自分の描画が import できない修飾子でもログを出すだけなので(下の「形式と import の検査」)、目視が最終の確認になる。

**S3a TTY の短い確認(ユーザーのセッション 0、約 15 分)**
- 止めるもの: 段階 4 の残り。
- 時期: ネストモードの完了(CP3)の後、段階 4 の最初(ユーザーの回答「TTY は後回し」)。
- 内容: DrmCompositor で、テストパターン 1 つを IN_FENCE 付きのフリップで 60 フレーム表示する。needs_sync は 0 件であること。
- 目的: S3 の長いセッションの前に、DRM の経路(VkFence → IN_FENCE、CCS のスキャンアウト)を短く通しておく。
  - scanout 用に確保した CCS の BO への描画は S1 で確かめ済み。S3a で確かめるのは、表示エンジンの読みと IN_FENCE である。
- 前提: libseat の取得。2026-09-29 に許可済みで、段階 0 で取得する。

**S3 TTY(ユーザーのセッション 1)**
- DrmCompositor で、IN_FENCE 付きのフリップを 600 フレーム行う。needs_sync は 0 件であること。
- Wayfire との VT 往復の後に、描画が再開すること。
- HDR のプロパティ(`Colorspace` / `HDR_OUTPUT_METADATA`)について、次の 2 点を記録する。
  - ALLOW_MODESET なしで TEST_ONLY が通るか。
  - 実際に切り替えたときに暗転するか(目視)。
- S3 がゲートにするのは、DRM 経路の統合と M1a の受け入れだけ。レンダラの作業は止めない。

### 受け入れ(M1a の完了)

1. **ネスト**
   - `kokewm --backend nested` で、foot、gtk4-demo、`vkcube --wsi wayland`、weston-simple-dmabuf-feedback が正しく表示される。
     - エージェントは headless sway(gles2 と vulkan)の中で確かめる。
     - ユーザーは Wayfire で確かめる。
   - ホストのリサイズとスケール変更(1.0 と 1.5 の出力の間の移動)に追従する。
     - kokeWM がホストに渡すバッファは、1.0 でも 1.5 でも、ホストの物理画素と 1:1 になる(grim で確かめる)。
     - 小数スケールのホストでは、kokeWM の出力はクライアントに `wl_output.scale = ceil(scale)` を見せる。クライアントはその倍率で描き、kokeWM が縮めるので、クライアントの内容はわずかに柔らかい。クライアント向けの fractional-scale は M2 で入れる。
     - この点は、Wayfire の DP-2(1.5)での確認の前にユーザーに伝える。
   - ペーシング規則 P1、P2'、P3、P4(「テスト」の節)を満たす。
   - 各クライアントを 50 回開閉して、`--validation fatal --census-check` の終了コードが 0。
   - 描画の途中の SIGTERM でも、終了コード 0 で終わり、台帳の検査を通る。
2. **TTY**(ユーザーのセッション 2・3)
   - 同じ 4 つのクライアントが、IN_FENCE 付きのフリップで表示される。
   - needs_sync による提示失敗が 0 件。
   - Wayfire との VT 往復を 3 回した後も、台帳が基準線に戻る。
3. **修飾子**
   - LINEAR、4_TILED、RC_CCS、RC_CCS_CC のそれぞれで、次が通る。
     - import と描画の GPU テスト(独立した読み手を含む)
     - 別のデバイスが fast clear したクライアントバッファのサンプル(RC_CCS と RC_CCS_CC)
     - ネストの e2e(ホストの描画は gles2 と vulkan)
   - MC_CCS は一度も使わない。
4. **正しさ**
   - GPU の描画結果が、CPU リファレンス(`koke-render::reference`)と許容差内で一致する。
   - アダプタの変換も、GPU なしで RefFrame を通して一致する。
5. **validation**
   - gpu-tests と e2e で、validation(同期検証込み)が 0 件。
   - TTY でも、validation を有効にした実行を 1 回以上行う。
6. **リーク**
   - churn の後に台帳が基準線に戻る。L2(RecordingRenderer)、L3(実 GPU)、e2e の終了時検査(`--census-check`)のすべてで確かめる。
   - kokewm の終了時に、オブジェクトトラッカのリーク報告が 0 件。
7. **計測**: 4K FP16 シーンの GPU 時間と帯域を測り、docs に記録する。frame done から commit までの CPU 遅延(P2 の計測版)も記録する。
8. **品質ゲートと文書**
   - 各コミットのチェックポイントで、`scripts/check.sh`(GPU なし)と `scripts/check-gpu.sh`(GPU と e2e)が通る。
   - ADR、`docs/architecture.md`、設計書の該当節が、実装と一致している。

## 段階

各チェックポイント(CP)では、次の 4 つを行ってからコミットする。

1. `scripts/check.sh` と `scripts/check-gpu.sh` を通す。
2. コードレビューを受ける(CLAUDE.md の smart-friend。Codex が使えない 2026-10-05 20:37 までは、独立の Claude レビュー班で代替する)。
3. docs を更新する。
4. 統合担当がコミットする。

各 CP の完了条件(名前を挙げたテストの集合)は、各段階の末尾に書く。CP の後、統合担当は作業者の worktree と `wk/*` ブランチを片付ける(「作業者の規則」)。

実装に入る前に、この計画自体をレビューする(Codex が使えないので、独立の Claude レビュー班で行う。第 4 版で反映した)。

### 段階 0: 準備、スパイク(統合担当 + host 担当)

1. **取得**(統合担当)
   - 許可済みの 4 crate(`libseat 0.2.3`、`libseat-sys`、`input 0.10.0`、`input-sys`)を取得する。
   - パッケージ(gtk4-demos、weston)は未回答なので、受け入れ 1 の前に改めて依頼する(「ユーザーの協力が必要なこと」2)。
2. **依存と骨格**(統合担当)
   - 依存と features を足し、`koke-gpu` crate を作る。
   - 新しいモジュールの骨格(型とシグネチャだけ)を置く。本体は `unimplemented!("M1a 段階 N: <担当キー>")` にする。
     - 戻り値が Result でない純粋な関数(`WindowState::plan_commit`、`HostFrameClock::on_*`、`ProbeLedger::finish` など)にも使える。
     - `clippy::unimplemented` は restriction の lint で既定では無効なので、clippy を通る。`todo!()` は workspace の lint(`todo = "warn"`)で警告になるので使わない。
     - 骨格のためだけの `Unsupported` をエラー型に足さない。
   - 並行作業の継ぎ目になるトレイトと型は、この段階で確定する。
     - `OutputPresenter`、`PresentRenderer`、`OutputSceneOps`、`OutputViewSource`
     - `HostSurface`、`HostEvent`、`CommitPlan`、`BufferlessCommit`
     - `DmabufImporter`、`AppData`
     - koke-render の `ops::DrawOp<T>`
   - **継ぎ目の型検査**: 確定の前に、統合担当が継ぎ目全体をスクラッチ crate(`target/scratch-seam`)で型検査する。
     - 対象は汎用の本体 3 つ。
       - `OutputRenderState::present`: `V::View<'_>` から `elements::scene` / `Window::render_elements` で要素列を作り、`presenter.present` に渡す。
       - DRM の提示部: `DrmCompositor::render_frame` を呼び、エラーを `PresentError::Render(Box::new(e))` に変える。
       - ネストの提示部: `bind` から `OutputDamageTracker::render_output` まで。
     - `OutputRenderer<'a>` と記録用の view の両方で確かめ、出典を `docs/research/evidence/seam/` に置く。
     - 第 4 版の形(「output」の節)は、`target/scratch-review-arch` の `mod seam` で `cargo check --offline` が通ることを確認済み。計画の第 3 版の形は、同じ検査で E0277 になった(`target/scratch-review-a1verify`)。
   - `testkit/memfd.rs`(MemfdAllocator)、`testkit/fake_scene.rs`、`drm_modifiers.rs`、新しい `mod.rs` をすべて置く。
3. **スクリプトとロック**(統合担当)
   - `check-deps.sh` の拡張、`check-gpu.sh`、`scripts/test-features.sh`、`.config/nextest.toml`
   - 機械全体の GPU と e2e のロック `koke_gpu::testing::GpuSlot`(「機械全体の GPU と e2e の上限」)。S1 がこれを使う。
   - `compile-shaders.sh` の雛形(中身は render-pure 担当)
4. **S1**(統合担当)
   - スパイクを `crates/koke-gpu/tests/spike_gate.rs` に移す。独立した読み手、XRGB8888、2 フレーム目の待ち、GBM の `SCANOUT | RENDERING` の確保、別のデバイスが fast clear したバッファのサンプル(手順 7)を足して、`check-gpu.sh` で通す。
   - 出典として、ソースとログを `docs/research/evidence/vkcore-spike/` に置く。
5. **S2 のスパイク**(host 担当。4 と並行)
   - `target/scratch-nested-spike` に作る。GBM で確保し、スパイクの ash コードで模様を描く。
   - 渡し方: wayland-client で、非同期 `create` による受理確認 → `create_immed` → viewport + fractional-scale → frame callback。
   - headless sway(gles2 と vulkan)の grim 画像と一致させる。
   - ユーザーに Wayfire で表示してもらう。
   - 出典を置く。
     - `docs/research/evidence/nested-spike/`
     - `docs/research/evidence/nested-oracle/`(`target/scratch-oracle-r2/run.sh` と `run.log`)

→ **CP1** の完了条件:
- 骨格がコンパイルでき、`scripts/check.sh` が通る(テスト用 features の clippy を含む)。
- 継ぎ目の型検査(`target/scratch-seam`)が通り、出典がある。
- S1: `scripts/check-gpu.sh -p koke-gpu --test spike_gate` で、上の「S1」の合格の条件をすべて満たす。
- S2 の結果は docs に記録する。S2 は CP1 を止めない。

### 段階 1: 純粋な部品と GPU コア(並行)

- `koke-resource::retire`
- `koke-gpu`
  - GPU なしの部分: `barrier` のプランナ、`submit_plan`、`spirv_iface` の契約検査、形式表
  - デバイス、診断、sync、submit、dmabuf import(用途別の view)、画像、パイプライン
- `koke-render` の純粋部: `ops`、パスの計画、CPU リファレンス(feature `testing`)、`SceneHistory::begin`、シェーダ
- `backend::nested` の純粋部: 形式、`ProbeLedger`、`HostGeometry`、configure の reducer、ペーシング、`NestedOutputDriver`
- `backend::nested::host`: ホストとのプロトコル(`from_stream` で作れるようにする)と `testkit::fake_wl_host`(スレッドで動く Smithay のフェイクホスト)。e2e の headless sway フィクスチャも作る。
- `vk_smithay` の純粋部:
  - `frame_ops`(Smithay の Frame 呼び出し → `DrawOp<T>`)、`coverage`、キャッシュ、Fence、`formats`
  - コンパイル契約
  - testkit の `recording.rs` の拡張
- app:
  - 存在だけの seat / data-device、dmabuf のグローバル
  - `deferred::process`、pre-commit の blocker
  - CLI、`launch`(posix_spawn)、ネストのスケール方針、自己検査
- ADR の草案

→ **CP1.5**(段階 1 の末尾。段階 2 の worktree はこのコミットから作る)の完了条件:
- `scripts/check.sh` が通り、次のテスト群がすべて通る。
  - koke-resource の retire のすべて。
  - koke-gpu の GPU なしの部分: 要件、barrier、submit_plan、spirv_iface、形式表、GpuSlot。
  - koke-render の純粋部: plan、reference、history、シェーダ。
  - nested の純粋部: formats、probe、geometry、window(configure の reducer)、pacing、driver と proptest の不変条件。
  - host: FakeWaylandHost に対するすべてのテスト(`commit_request_order_is_attach_damage_viewport_frame_ack_commit` を含む)。
  - vk_smithay の純粋部: frame_ops、coverage、キャッシュ、Fence、formats、コンパイル契約(`generic_seam_typechecks` を含む)。
  - app: グローバル、`process_deferred`、blocker、CLI と起動、スケール方針、終了コード。
- `scripts/check-gpu.sh -p koke-gpu` が通る(G0、デバイスと形式、submit と fence、import と外部 dmabuf との同期、契約、資源の寿命、パイプラインと描画、churn)。validation は 0 件。
- headless sway のフィクスチャが起動と終了を正しく行う。この時点の e2e は、フィクスチャの自己検査 `fixture_session_bus_works` だけ。
  - 第 5 版: `fixture_session_bus_works` は、Drop の後 10 秒以内に sway とバスのプロセスグループが終わること、環境を読めるセッションのプロセスがデスクトップの `DISPLAY` と `WAYLAND_DISPLAY`(自分の sway のもの以外)を見ないことも確かめる。sway はファイルケーパビリティを持ち `/proc/<pid>/environ` を読めないので、環境の検査が見るのはバスとセッションが起動したものだけ(既知の穴は「後に回すこと」)。
- ADR の草案がある。
- 第 5 版: 統合の結果、段階 3 に回した app のテスト 2 つ、逸脱、未処理の項目は「段階 1 の実装で確定したこと(第 5 版、CP1.5)」にまとめた。

### 段階 2: GPU での描画、アダプタ、提示部(並行)

- `koke-render` の GPU 実行部: `Renderer`、`FrameRecorder::finish`、shm のアップロード
- `vk_smithay` の GPU 部: `OutputRenderer` の `Bind`、Import 系、`finish`、`ExportMem`(testkit のみ)
- `output`
  - `OutputRenderState<S, P>`
  - `NestedPresenter`: RecordingOutputRenderer + FakeHostSurface + MemfdAllocator でテストする。
  - 無効化の L2 テスト
- `elements::scene`
- (TTY の実装は段階 4 に移した。ユーザーの回答「TTY は後回し」)

S1 のスパイクテストは、次の 3 つが同じ主張を覆ったら削除する: `frame_full_encode_matches_reference_all_modifiers`(段階 2)、`independent_consumer_sees_encoded_frame_all_modifiers`(koke-gpu、段階 1)、`sample_fast_cleared_client_buffers_rc_ccs_and_cc`(段階 2)。出典は `docs/research/evidence/` に残す。
- 第 5 版: `independent_consumer_sees_encoded_frame_all_modifiers` は、`spike_gate` と同じ色の規則(正確な 8 bit の値と、中間から 1/4 値離れるブレンドの色。「許容差」)と許容差で比べるようになった。削除の判断では、段階 2 の 2 つも同じ規則に従うことを確かめる。
- 第 6 版: **S1 のスパイクテストは残した。** 3 つのテストは通り、段階 2 の 2 つも色の規則に従う(計画が決めたクライアントの clear の色 (0.25, 0.5, 0.75) だけは例外)。しかし `sample_fast_cleared_client_buffers_rc_ccs_and_cc` は、S1 と違って RC_CCS_CC の clear color のプレーン(プレーン 1)を確かめない(CPU で読むには mmap が要り、koke-render のテストは unsafe も新しい dev-dependency も持てない)。この主張を覆うテストができるまで `spike_gate.rs` を消さない(ADR-014 決定 1 の例外も残る)。

→ **CP2** の完了条件(CP1.5 の条件はすべて通ったまま):
- koke-render の GPU テストがすべて通る。上の 3 つが通ったら、S1 のスパイクテストを削除する。
  - 第 6 版: 通った(`measure_4k_fp16_frame` は `#[ignore]`)。S1 は上の理由で残した。
- vk_smithay の GPU テスト(`vk_smithay/gpu_tests.rs`)が通る。
  - 第 5 版(T13b): 名前付きの GPU テストとして、`VkTexture` / `RenderTarget` のキャッシュの値が強い `Dmabuf` を持たないこと、VkRenderer の無効化が 3 つのキャッシュ(`vk_smithay.dmabuf_cache`、`target_cache`、`surface_textures`)をすべて空にすることを足す。
  - 第 6 版(済み): `cache_values_hold_no_strong_dmabuf` と `invalidate_caches_empties_all_three_caches`。どちらも収集される `#[test]` で、通った。
- output の L2 テストが通る(NestedPresenter、OutputRenderState の無効化)。`output/nested/gpu_tests.rs` も通る。
  - 第 6 版: 通った。`output/nested/gpu_tests.rs` の 4 つは統合で `#[test]` にした(後始末の誤り 4 つを統合担当が直した)。
- elements の `surface_elements_snap_to_output_grid` が通る。
- L2 と L3 の churn で、台帳が基準線に戻る。
- `scripts/check-gpu.sh` の全体で、validation が 0 件。
- 第 6 版: すべて満たした(「段階 2 の実装で確定したこと」の CP2 の状況)。

### 段階 3: ネストモードの配線と e2e(app 担当が実装、統合担当が e2e と調整)

- 前提: S2 のエージェントの部分が済んでいること。
- `app::nested::run` を作る。
- headless sway の e2e で、grim と模様を比べる(S2 の本番)。
  - ホストの描画は gles2 と vulkan。
  - 修飾子の行列、リサイズとスケールの churn、SIGTERM、P1 / P2' / P3 / P4 も確かめる。
- ユーザーが Wayfire で確認する。

→ **CP3** の完了条件(CP2 の条件はすべて通ったまま):
- app の GPU テスト(`app/gpu_tests.rs`)が通る。
- 「kokewm(e2e)」の節の e2e が、gles2 と vulkan のホストで通る。grim の比較表、修飾子の行列、リサイズとスケールの churn、状態だけの configure、終了コード、SIGTERM、P1 / P2' / P3 / P4 を含む。
  - `nested_acceptance_clients` は、ユーザーがパッケージを入れた後に通す(受け入れ 1 の前まででよい)。
- ユーザーの Wayfire での確認(S2 のユーザーの部分)が済んでいる。
  - 第 7 版: S2 のスパイクの実行(2026-09-30)でドラッグと修飾子を確かめた。残り(リサイズ、最小化、閉じるボタンなど)は、ユーザーの決定で CP3 の kokewm の確認にまとめる。【済み】CP3 の kokewm の Wayfire での確認(2026-09-30。「CP3 の Wayfire の確認の結果」)。
- tty のモジュール以外に `unimplemented!` が残っていない(grep で確かめる。CP4 では 0 件)。

### 段階 4: TTY(ネストの完了後にまとめて行う)

- `backend::tty`、`output::drm::DrmPresenter`、`app::tty`、`scripts/tty-run.sh` を作る。
- ユーザーのセッション 0(S3a、約 15 分)で、テストパターンを IN_FENCE 付きで表示する。
- エージェントが HDR プローブのスクラッチ(`target/scratch-hdr-probe`、drm 0.14 で raw atomic)を作る。
- ユーザーのセッション 1(S3)を行う。

→ **CP4**

### 段階 5: 受け入れ

- 4 つのクライアント: ネストはエージェントとユーザー、TTY はユーザーのセッション 2・3。
- 開閉 50 回の churn。
- 4K FP16 の計測と、P2 の遅延の計測。
- docs と ADR の確定。

→ **CP5(M1a 完了)**

## 段階 1 の実装で確定したこと(第 5 版、CP1.5)

段階 1 の 8 人の作業者(retire、gpu、render-pure、nested-pure、host、adapter、app、adr)の実装と、担当ごとの独立したレビューと修正を統合した。この節は、計画の文面からの逸脱と、計画が決めていなかった点の補足をまとめる。API とテストの節の該当する箇所にも「第 5 版」の注を入れた。ユーザー決定は変えていない。

### CP1.5 の状況
- 統合した本体のチェックアウト(統合専用の target ディレクトリ)で、次が通った。
  - `scripts/check.sh`(テスト 411)
  - `scripts/check-gpu.sh -p koke-gpu`(GPU テスト 100、validation 0 件。`#[ignore]` の 1000 回の churn と S1 の負の対照は除く)
  - `scripts/check-gpu.sh -p kokewm`(フィクスチャの自己検査 3 つ)
- 統合担当が足したもの: `RenderFence::from_sync_file`(koke-gpu の feature `testing`)と、それを使う `vk_fence_over_pipe`。kokewm-core の rustix の feature `event`(`app::implicit_sync` が `rustix::event::poll` を使う。以前は Smithay が同じ crate に有効にしていたので偶然コンパイルできていた)。`ops_render_on_ref_frame_like_smithay` の `#[ignore]` を外した(render-pure の reference と合わせて通る)。
- 段階 3 に回した app のテスト: `fullscreen_request_gets_configure`、`client_buffer_released_only_after_point_completes`。
  - 第 5 版: 計画の `fullscreen_request_gets_configure` に当たる既存のテストは、`crates/kokewm-core/tests/xdg_lifecycle.rs` の `fullscreen_and_maximize_requests_get_a_configure`(M0。fullscreen と maximize の要求に configure が返ることだけを確かめる)。段階 3 の宿題(下の app の (a))は、このテストを出力の論理サイズと Fullscreen の状態まで確かめるよう広げる。
- レビューは、担当ごとに独立の Claude レビュー班で行い、指摘を担当が直した(Codex は 2026-10-05 20:37 まで使えない)。CP1.5 のコードレビューと、`main` へのマージの前の Codex での再レビューは、計画どおり残っている。

### 教訓: target ディレクトリは作業者ごとに分ける
- 段階 1 では作業者が `target/shared-s1` を共有し、別の worktree の成果物が混ざった(詳細は「作業者の規則」)。統合担当が統合したツリーで全部を回し直したので、上の結果は統合したソースのものである。
- **段階 2 以降は、作業者ごとに別の `CARGO_TARGET_DIR`(`target/worker-<キー>`)を必ず使う。**

### koke-resource::retire
- `take_completed` は返す順序を約束しない。実装(`Vec::extract_if`)は defer の順を保つが、API の一部ではない。利用側(koke-gpu の Garbage の破棄の順、app)は順序に依存しない。順序が要る利用者が現れたら、API の節とテストに明示して足す。
- 計画にないテストを足した: `GpuPoint::next` と overflow、`ManualCompletion` の最新点、空のキュー、`take_completed` が返す集合。

### koke-gpu
- **validation**: `LayerSettings` に `syncval_shader_accesses_heuristic=true` を足した(`CoreAndSync` のとき)。validation layers 1.4.357 の既定では、同期検証がシェーダのメモリアクセスをすべて無視し、G0 の copy → sample の自己検査が危険を見つけなかった。サンプルするテクスチャのバリアはレンダラの主なバリアなので、見ないままにはできない。レイヤの説明は偽陽性の可能性を警告しているが、koke-gpu の GPU テスト全体では偽陽性は出ていない。**koke-render と kokewm-core の GPU テストで偽陽性が出たら、理由を付けて許可リストに足すか、この設定を見直す。**
- `sync_validation_catches_missing_barrier` は計画どおり copy → sample(push descriptor)。テクスチャは両方に使える `GENERAL` のままなので、copy の前にレイアウトの遷移のバリアが 1 つあるが、copy と sample の間にはない。自己検査は SYNC-HAZARD-READ-AFTER-WRITE をちょうど 1 件見る。
- **記録は 1 つずつ**: `begin_submission` は、別の `Submission` を記録中のときも `Busy` を返す。2 つを同時に記録すると、どちらも同じ確定済みのレイアウトから始めて誤った oldLayout を記録する(safe な API から未定義動作に届く)。
- **UNDEFINED の条件**: `Load::Clear` / `Discard` で `UNDEFINED` から取得・遷移するのは、area が描画先の全面のときだけ。計画は無条件に `UNDEFINED` としていたが、`UNDEFINED` は area の外の画素も壊す。
- **wait_for** はブロックしない。sync_file を semaphore として import できなければ最初の誤りを覚え、`submit()` が submit せずにそれを返す(資源の状態は変わらない。`SubmitError::Gpu` か `DeviceLost`)。CPU で待つ退避はしない。失敗を注入すると不正な Vulkan の使い方になるので、自動テストはない。
- **外部画像の copy_to_host** は、最初の読みの前に `EXPORT_SYNC_FILE(READ)`(書き手)を待つ(`foreign_copy_waits_for_pending_writer_once`)。`SecondDevice::read_back` は自分で待たずにこれを使う。計画の「読み手だけの fence は待たない」の否定の検査は、この機械では時間に依存するので書かなかった(同じデバイスの submit の後、i915 / ANV は import した全 BO に短命の書き込み fence を付ける)。読みと書きの export の意味論は、カーネルの水準で `attach_write_then_export_read_round_trip` が確かめる。
- **leak した RenderPass** は、次の `render` / `copy_to_host` / `submit` が先に閉じる(`forgotten_render_pass_is_ended_by_the_submission`)。`upload` は、pass を始めた後はもともと `UploadAfterPass` になる。
- **確保の失敗**(vkCreateImage、vkBindImageMemory、vkAllocateMemory(dmabuf)、vkCreateBuffer、vkBindBufferMemory)も、デバイスロストを記録する(`allocation_errors_remember_device_loss`)。flush と invalidate の失敗も同じ。
- **Diagnostics の寿命**: instance は `Arc<Diagnostics>` を持ち、`vkDestroyInstance` の後に離す(messenger のユーザーデータの use-after-free の修正。`instance_keeps_its_diagnostics_until_destroyed`)。
- **create_pipeline の前提(CP1.5 のレビューで決着)**: `spirv_iface` が確かめるのは interface だけで、SPIR-V 全体の妥当性ではない(`VUID-VkShaderModuleCreateInfo-pCode-08737`)。検査済みのシェーダだけを受け取る型にした: `PipelineDesc { vertex: ShaderCode<'a>, fragment: ShaderCode<'a>, .. }` で、`ShaderCode` を作る唯一の方法は公開の unsafe fn `ShaderCode::from_validated_words(&[u32])`(前提は spirv-val が受け付けること)。「公開関数はすべて safe」の例外として ADR-014 の決定 1 と 3 に書いた。interface の検査は多層の防御として残す。呼び出し側は koke-render の `PipelineKind::shaders`(koke-gpu の外で唯一の unsafe_code の許可。`scripts/check-deps.sh` がこの 1 か所だけを許す。CP5 の候補 2(2026-10-01)から、koke-gpu の外の許可は kokewm-core の `ShmBuffer::copy_rows` と合わせて 2 か所。「unsafe の方針」)と、koke-gpu の `testing::committed_shader`。
- **アップロードを 2 段に分けた**(CP1.5 のレビュー): `GpuDevice::stage_upload(&Image, &[PxRect], &[u8], stride) -> Result<Option<StagedUpload>, GpuError>` が src をすぐ staging に写し、`Submission::record_upload(StagedUpload)`(最初の pass の前だけ)が copy を記録する。`Submission::upload` はこの 2 つの合成。これで `Renderer::texture_from_pixels` の「すぐ staging に memcpy し、GPU の copy は次の submit の先頭に記録する」と、アダプタの ImportMem の「memcpy はすぐ行うので、shm のプールはすぐ解放できる」(「トレイトの実装」の表)が、書いたとおりに実装できる。段階 2 の render-gpu は、`texture_from_pixels` / `update_texture` で `PendingUploads(Vec<StagedUpload>)` を埋め、フレームの `Submission` に最初の render の前に流し込む(フレームがなければ `flush_uploads` で)。
- **別のデバイスの資源**(CP1.5 のレビュー): `Submission` に記録する資源(`Image`、`ForeignImage`、`Pipeline`、`StagedUpload`)は、その `Submission` の `GpuDevice` のものでなければならない。状態を変える前に確かめ、違反は `ContractError::WrongDevice`。
- **viewport の約束**(CP1.5 のレビュー): `Submission::render` の viewport は常に描画先の全体で、area は描画の範囲と最初の scissor を限るだけ。koke-render の plan はこれを前提にし、`quads_are_placed_in_whole_target_coordinates_in_a_partial_pass` が固定する。
- **デバイスロストの後のスロット**(CP1.5 のレビュー): `GpuError::DeviceLost` の後は、捨てた、または失敗した `Submission` のスロットをリセットも再利用もしない。retire して、`vkDeviceWaitIdle` の後にデバイスと一緒に破棄する(失敗した submit のコマンドバッファが pending のまま残りうる。`VUID-vkResetCommandBuffer-commandBuffer-00045`)。
- **import**: どちらの用途も `TRANSFER_SRC` を含む(サンプルで import した dmabuf も `copy_to_host` で読める)。Sampled は `SAMPLED_IMAGE_FILTER_LINEAR` も要る。形式表の照会も同じフラグで行う。
- **EXPORT_SYNC_FILE の失敗**: submit の記録の中で失敗すると `GpuError::Vulkan { op: "DMA_BUF_IOCTL_EXPORT_SYNC_FILE", code: VK_ERROR_UNKNOWN }`(凍結した `GpuError` に sync の種類がない)。`GpuError::Sync` を足すかは統合担当が段階 2 で決める。
- 型の補足:
  - `barrier` の `ImageUse::{ColorAttachment, Sampled, CopySrc, CopyDst}` とローカルの遷移 `transition`。discard でも、それまでの書き込みは available にする(同期検証が実際に見つけた SYNC-HAZARD-WRITE-AFTER-WRITE の修正)。
  - `submit_plan` の `ResourceState` と、`SubmitDesc` の `point` / `succeeded()`。
  - `Garbage` はスロット全体ではなく `CommandBuffer`(semaphore を替えられなかったスロットのもの)を持ち、semaphore は別に retire する。
  - `Image` に `size()` と `format()` を足した(render-gpu が使う見込み)。
  - `fd.sync_file` は `RenderFence` が持つ sync_file を数える。`SyncFile::from_fd` で作ったものは数えない。
- testing の補足:
  - `TestBuffer::desc(&self) -> DmabufDesc<'_>` は、unsafe か leak なしには書けない(プレーンの配列が self の fd を借りる)。`planes(&self) -> Vec<DmabufPlane<'_>>` と `desc(&'a self, planes: &'a [DmabufPlane<'a>])` に分けた。`fd()` と `cpu_read()`(GBM の safe な map)を足した。
  - `SecondDevice` は、`testing` が unsafe を持てないので、koke-gpu 自身の safe API と自分の `GpuDevice`(別の instance、`CoreAndSync`)で作った。重いパスはスパイクの compute ではなく、上限付きのフラグメントシェーダ(`shaders/glsl/heavy.frag`。2^21 回で打ち切り、約 20 ms)で、dmabuf をその入力にして copy をその後に並べる。`SecondDevice::RECT_COLOR` と `PendingRead::fence()` を足した。
  - `GpuTestEnv` はスロット数を選べない(4)。`busy_when_all_slots_in_flight` は `GpuTestEnv` の枠の中で自分で `max_in_flight = 2` のデバイスを開き、Busy の判定の前に重い fence を見て、最大 5 回まで試す。`heavy_pass_keeps_a_fence_pending_briefly` は 5 ms の下限だけを確かめる。
  - テスト用のシェーダ(GLSL、契約違反の例、コミットした SPIR-V)と生成スクリプトは `crates/koke-gpu/shaders/`(`compile.sh`。spirv-val を通す)に置いた(`scripts/` は統合担当の持ち物のため)。CP1.5 のレビューの後: `compile.sh` は任意の OUT_DIR を取り、`tests/shaders.rs` がコミットした .spv とソースの一致を確かめる。テストは `testing::committed_shader(name)` で `ShaderCode` を得る。
  - `attach_write_then_export_read_round_trip` と `foreign_target_waits_for_existing_write_fence` は、crate 内の ioctl と submit の wait の列が要るので `src/submit/gpu_tests.rs` に置いた。G0 は計画どおり `src/diagnostics/gpu_tests.rs`。
- 観察: i915 / ANV では、import した dmabuf に、無関係な submit の読み fence が付く(ANV が execbuf ごとに全 BO を並べるためと見られる)。触っていない dmabuf の `EXPORT_SYNC_FILE(WRITE)` も、他の作業の間は未完了になる。正しさには害がないが、ネストではホストの書き込みやバッファの再利用が kokeWM の無関係な GPU 作業を待ちうる。P2 の遅延の計測のときに考慮する。
- S1 の負の対照は、ここでも非決定的だった(GPU が B の重い描画を A より先に並べる)。決定的な守りは、submit の wait の数を数える `foreign_target_waits_for_existing_write_fence`。
- Vulkan のローダの「Loader Message」の警告(暗黙のレイヤを無効にしたことの報告など)は数えず、`GpuTestEnv::finish` の出力からも除く。

### koke-render
- **フレームモデルの約束**(render-gpu が守る):
  - 1 フレームは最大 2 つのパスで、この順に記録する。シーンのパス(Preserve。各ダメージ ∩ dst ∩ シーンを scissor 付きの draw 1 つにし、area は scissor の外接矩形)と、encode のパス(Full → Discard、Partial → Preserve と矩形ごとの scissor)。draw がなければパスを作らない。
  - quad は描画先全体の NDC に置く。したがって viewport は area ではなく描画先の全体にする(スパイク main.rs:855-856 と同じ)。
  - `Geometry::Quad` は TRIANGLE_STRIP の 4 頂点(`quad.vert` は `gl_VertexIndex & 1` と `>> 1`)、`FullscreenTriangle` は TRIANGLE_LIST の 3 頂点。カリングはなし。サンプラは正規化座標の CLAMP_TO_EDGE。
  - push constants は `QuadPush`(56 B: dst の NDC、色、uv の原点と 2 軸の変化)と `EncodePush`(4 B: 描画先が X 形式なら 1 で、α = 1 を書く)。`Push::bytes()` で渡す。
  - パイプラインは `PipelineKind::{vertex_spirv, fragment_spirv, blend, geometry}` から作る(CP1.5 のレビューの後: SPIR-V はコンパイル時の static で、`vertex_spirv` / `fragment_spirv` は `&'static [u32]` を返し、`PipelineKind::shaders` が `ShaderCode` の組にする)。シーンの種類は Rgba16Float に、Encode は描画先の形式に描く。パスの入力は `Source` から作る(Encode はシーン、テクスチャは同一性で重複を除く)。
- **plan の署名**: `plan(ops, scene, encode, target_opaque: bool, texture_size: impl Fn(&T) -> Size<i32, Buffer>)`。GPU は正規化座標でサンプルするので、push にテクスチャの大きさが要る(シェーダで `textureSize` を使うと ImageQuery の capability が要る)。`FrameRecorder::finish` は `plan(&ops, scene.size(), &encode, FormatTable::is_opaque(target.format()), Texture::size)` と呼ぶ。plan の中で `FormatTable::is_opaque` を呼ばないのは、段階 1 では gpu の骨格で、plan のテストが全部 panic したため。
- `FramePlan` はシーンと encode のパスだけを持ち、アップロードは含まない(render-gpu の保留中のアップロードが持つ)。パイプラインの選択、push の配置、サンプル元(`Source::{OpTexture { op, filter }, Scene}`)も plan が決めるので、シェーダの interface とパスは純粋な 1 か所で決まる。
- **段階 2 の宿題**: X 形式の描画先で `EncodePush.opaque = 1`(ARGB / ABGR で 0)になること、または XRGB8888 の描画先の GPU の encode で α = 255 が読み戻せることを、render-gpu が確かめる(いまは reference の形式表と、plan の bool の受け渡しだけ)。`FrameRecorder::finish` が plan を使ったら、`plan.rs` の dead_code を許す属性を消す。
- ops の補足: `TextureDraw::src_point`(uv_transform の意味の定義。plan と reference とアダプタが共有する)、ダメージの約束(dst とシーンに切り詰める。ブレンドする操作の矩形は重ならない)、`y_invert` の規則(バッファの行 y は `height - 1 - y` に格納。Smithay の GLES の v の符号反転とは書き方が違う)。Smithay の要素のダメージが重なりうるなら、アダプタが記録の前に分けるか併合する。
- reference の補足: `Filter::Linear` はバイリニア(画素中心、端は clamp)で描く(最近傍だけでは `Filtered` の許容差を満たせない)。`Image8::{from_fn, rgba}`、`diff_image`、`ImageDiff` の `off_by_one` と `mean` を足した。
- `persistent_scene` の `Unused` は、スロットを取った後、`begin_frame` の前に捨てたフレームを表す(`release_unused`。そのダメージは次の `begin_frame` に渡す)。
- シェーダ: コミットする SPIR-V の名前は `shaders/spv/<名前>.<段>.spv`。`scripts/compile-shaders.sh` は出力先を引数に取る(`shaders_match_sources` が同じフラグで作り直す)。CP1.5 のレビューの後は spirv-val も通し、`shaders_match_sources` は glslc と spirv-val がなければ飛ばす。組の契約検査は `plan::tests::pipeline_shader_pairs_satisfy_gpu_contract`。

### backend::nested(純粋部)
- `HostFrameClock::poll(now)` を足した。driver は、`on_committed` / `on_swapchain_exhausted`(署名は計画のまま何も返さない)の後と、何も変えないイベント(同じ PreferredScale)の後にこれを使う。
- **最初の configure までは描かない**(clock の中の門)。計画は門の置き場所を決めていなかった。`open_window` は最初の configure より前に返るので、門がないと早い damage が ack の前にバッファを付ける(xdg-shell 違反)。
- **最初の `Entered` まで非表示として始める**(可視性の規則から)。最初のフレームは、保留中の configure が間引きを越えるので応答される。非表示のサーフェスの frame callback に、Wayfire はすぐ答え(1 Hz の間引きが効く)、sway は答えない(1 秒の飢餓対策で進む)。実ホストでは未確認。
  - 第 7 版: Wayfire のソースを読み直すと、すぐ答えるのはトランザクションの間だけで、ふだんは見えない面に frame done を送らない見込み(「ペーシング」の余分な frame done の注)。どちらの場合も、間引き(1 秒)と飢餓(1 秒)で約 1 Hz に収まる。CP3 の Wayfire の確認で確かめた: 最小化の間の frame done は 0 で、約 1 Hz は飢餓による(間引きは frame done を待っていない間だけ働くので、Wayfire では使われない。frame done を送るホストのために残す)。
- **導けない configure とスケール**: 現在のスケールでバッファの大きさが i32 を超える configure は、直前の論理サイズのまま状態だけの configure として扱う。導けない preferred_scale は無視する。reducer は全域で、導けない大きさを送らない。
- `WindowState` は `last_acked` の欄を持たない(書くだけの欄は dead_code になる)。
- **probe の受理の規則**: 1 回以上試し、その組の試しがすべて created だったときだけ受理する(計画は「応答のないものは受理しない」だけだった)。候補でない組は無視し、`finish()` は候補の順を保つ。
- `host_candidates` と `choose_host_format` は、呼び出し側の方針とは別に、INVALID とメディア圧縮(`Modifier::I915_y_tiled_gen12_mc_ccs` と `I915_4_TILED_DG2_MC_CCS`)も自分で除く。MTL の MC_CCS(`fourcc_mod_code(INTEL, 14)` = `0x0100_0000_0000_000e`)は `drm_modifiers.rs` に名前がないので、まだ除いていない(この DG2 の機械では影響がない)。
- `HostFormatTable::parse` は最後の `Done` を要求しない(`FormatTableError` に NotDone はない)。tranche は `TrancheDone` の後でだけ数え、main device のイベントはどの位置でもよい。
- **`HostGeometry::derive` の上限**: 長い辺が max_px を超えたら、両辺を同じ比で縮めて縦横比を 1 画素以内で保つ(例: 2 倍の 4000x3000 は上限 4096 で 4096x3072、6000x10 は上限 8192 で 8192x14)。計画の「切り詰める」を、辺ごとではなくこの形にした。app の `NestedOutputState`(mode = buffer_px)も窓の形を保つ。
- **app との約束**: `DriverUpdate.geometry` が Some なら全面のダメージとして扱う(「変化したときの処理」)。**段階 3 の app は、`NestedOutputState` が変わったときだけでなく、`geometry = Some` のたびにダメージを足す。**
- proptest の模型: 計画の 6 つの不変条件に加えて、ack の前にバッファを付けない、viewport は最新の configure に従う、新しいイベントなしに決定が循環しない、最後に未 ack の configure・未描画の damage・未応答のクライアントの frame 要求が残らない、ack したすべての configure の大きさがその commit でサーフェスが得る大きさと一致する、frame done を待っている間の commit は新しい configure に答えるものだけ、を確かめる。window.rs と pacing.rs にわざと入れた誤り(10 種類)で proptest が失敗することを確かめた。「状態だけの ack を選ぶ規則」の誤りは、app がすべての幾何の変化を damage にする限り模型では起きないので、window.rs の単体テスト(`ack_only_when_logical_size_matches`、`bufferless_ack_never_older_than_last_acked`)が守る。第 7 版(T12): 模型に `DropDamage`(app が resize の damage も捨てる)とアイドルの不変条件を足したので、この規則の誤りも proptest が見つける。
- **フィクスチャ**: `.events` は 1 行 1 イベントのテキスト(`main_device <dev_t>`、`tranche_target_device <dev_t>`、`tranche_flags <n>`、`tranche_formats <i>...`、`tranche_done`、`done`)。読み手は formats のテストの中の小さなパーサ。取り方と作り直し方は `crates/kokewm-core/tests/fixtures/README.md` と、どのビルドもコンパイルしない `host-feedback-capture.rs`。取得は、このマシンの Wayfire に registry と zwp_linux_dmabuf_v1 だけを bind して既定の feedback を読んだもので、サーフェスも wl_output も作っていない。これは「作業者の規則」の「Wayfire でのグローバルの列挙(サーフェスを作らないもの)はしてよい」の範囲で、計画が求める「このマシンの Wayfire から取った形式表」なので、そのまま使う。`scratch-globals` は生の表を出さないので使わなかった。

### backend::nested::host と FakeWaylandHost
- `HostEventSource` は calloop-wayland-source の `WaylandSource` を包む(イベントは `HostWake::{Ready, Lost(HostError)}`)。包まないと、`WaylandSource` の I/O エラーが `EventLoop::dispatch` 全体を失敗させる。
- **プロトコルエラー**: calloop-wayland-source 0.4.1 は `read()` の `WaylandError::Io` だけを返して `flush_queue` の `Protocol` を無視し、wayland-client 0.31.15 の `dispatching_impl` も内側の dispatch の結果を捨てる。そのため、ホストのプロトコルエラーでループが空回りした。`process_events` と `before_sleep` で `connection().protocol_error()` を見て、`Lost(Protocol)` を 1 回だけ出し、源を外す(`protocol_error_becomes_lost_once`)。
- **after の呼び方**: 成功した `dispatch_pending` のたびに、イベントがなくても `after(app, Ok(()))` を呼ぶ(計画の文面どおり)。登録の前に訳したイベントは、1 回きりの idle で `after` に届ける(`events_translated_before_insertion_reach_after`)。**app の `after` は空の drain を受け付ける。**
- 知らない `HostBufferId` の `commit_buffer` は `HostError::Io(InvalidInput)`。`HostError::UnknownBuffer` を足すかは統合担当が段階 2 で決める。
- テスト用の `HostConnection::roundtrip()`(キューの roundtrip 2 回。返答で起きた bind と pong もホストが処理する)と `bound_outputs()`(どちらも `#[cfg(test)]`)。
- `stale_frame_callback_is_ignored` は、2 つ目の commit の後に届いた古い done を捨て、次の done だけが `FrameDone` になることまで確かめる。host のテストは 60 回の繰り返しで失敗しなかった。
- FakeWaylandHost の補足(`FakeHostConfig`、別のデバイスの tranche、出力のタグ、`disable_global`)は「testkit に足すもの」に書いた。

### vk_smithay の純粋部と geom_bridge
- **`FrameSpace` の `render_transform`**(API の節に書いた)。以前の `transform` の欄は wl_output の transform を入れたときだけ正しく、段階 2 の自然な書き方(`dst_transform` を渡す)では、90 / 270 と Flipped90 / 270 の出力をすべて誤った向きに描くところだった。表の「Frame」の行の「`space.transform` の逆変換」は、「wl_output の transform の逆(= `render_transform`)」と読む。段階 2 の `VkFrame` は `Renderer::render` の引数から `FrameSpace { output_size, render_transform: dst_transform }` を作り、`Frame::transformation()` は `space.render_transform` を返す。
- frame_ops は、ダメージと clear の範囲を dst だけでなく出力にも切り詰める(Framebuffer の矩形が常にシーンの中にある)。`dst` / `draw.dst` は画面外まで含めた元の大きさのまま(テクスチャの写像を変えない)。
- `Y_INVERT` は「バッファの y がテクスチャの height − y になる」の意味で渡す。Smithay の GLES は v の符号を反転するだけ(CLAMP_TO_EDGE で)なので、そのまま写すと全サンプルが 1 行目に貼り付く。
- テクスチャのダメージは、Smithay の GLES レンダラと同じく不透明な部分と半透明な部分に分ける(非公開の `OpaqueSplit`)。
- `ModifierPolicy::filter` は用途(`FormatUse::{Render, Sample}`)を取る(X_TILED をサンプルだけに許すため)。描画とサンプルの集合は別々に絞る。
- `SurfaceTextureCache<V>` と `SurfaceTextureToken`(「キャッシュ」の節)。台帳のキーの定数 `DMABUF_CACHE`、`TARGET_CACHE`、`SURFACE_TEXTURES` は `vk_smithay/cache.rs` にある。`app::selfcheck` はまだ同じ名前の文字列で `CensusKey::new` している。
- geom_bridge に足したもの: `size_from_smithay`、`point_from_smithay`、`buffer_size_to_smithay`、`buffer_size_from_smithay`、`buffer_rect_to_smithay`。負の大きさの Smithay の矩形のテストはない(Smithay の debug ビルドは作る時点で panic する)。エラーの経路はある。
- `VkTexture::format()` は None(`koke_render::Texture` は形式を出さない)。`VkFramebuffer` の形式は `RenderTarget::format()` を formats.rs で変換する。
- `VkFence::wait` は 1 秒ごとの `wait_blocking` を繰り返し、GPU がエラーを出さずに止まると戻らない。文書でテストとメインスレッド以外に限っている。
- キャッシュの純粋なテストは入れ物だけを確かめる。renderer の水準の確認(`invalidate_caches` が 3 つのキーを空にすること、`cleanup_texture_cache` が生きている項目を残すこと、bind した後に呼び出し側の Dmabuf を捨てると `WeakDmabuf::is_gone()` になり項目は残ること)は、段階 2 の `vk_smithay/gpu_tests.rs` で行う(モジュールの文書に書いた)。
- 段階 2 まで使い手がないので、各モジュールには項目ごとではなくモジュール単位の `expect(dead_code)`(テスト以外)を付けた。モジュールの全項目に使い手ができると clippy が満たされない期待として報告するので、その属性を消す。

### app
- **implicit sync**: Smithay の `generate_blocker` / `DmabufSource` ではなく、自前の `FenceWait`(「遅延要求と implicit sync の blocker」)。回帰テスト: `one_unready_dmabuf_on_two_surfaces_applies_on_both`、`unready_dmabuf_committed_twice_on_one_surface_applies_both_commits`、`fence_waits_end_when_client_disconnects`、`implicit_sync` の `yields_release_once_every_plane_is_readable` と `ends_without_release_when_client_departs`。`ClientState::new` は離脱のパイプを作るので `io::Result` を返し、`State::insert_client` がそれを `InsertClientError` にする。
- **台帳のキー**: `app.fence_waits`(クライアント単位)を足し、`--census-check` の出力単位に `vk_smithay.target_cache` を足した(`fence_waits_are_client_scoped_and_target_cache_output_scoped`)。どちらも計画の一覧を越える。
- `app/mod.rs` は宣言だけのファイルではない(`State` の欄と、testkit のための再公開を持つ)ので、app の担当が編集した。「共有ファイル」の宣言だけの `mod.rs` の一覧には入らない。
- 段階 3 まで使い手がない項目は、テスト以外で `cfg_attr(not(test), expect(dead_code))` にした(deferred.rs と dmabuf.rs は testkit でも除く)。段階 3 で使うと警告になり、消すことになる。app/mod.rs の deferred の再公開の `#[cfg(feature = "testkit")]` も、Runtime が `process_deferred` を呼ぶようになったら外す。
- 計画の署名に足したもの: `State::advertise_dmabuf(dev, &FormatSet)`、`Deferred::is_empty`、`ClientLauncher::{reap, has_live_clients, terminate_all}`、selfcheck の `CensusCheck` と `CensusCheckFailed`、`From<LaunchErrorKind> for LaunchError`、`LaunchConfig::USAGE`。CLI で決めたことと終了コードは「kokewm(bin)と CLI」と「起動関数」に書いた。
- **拒否された create_immed**: Mesa のように params をすぐに destroy するクライアントも切断される(`rejected_create_immed_with_discarded_params_disconnects_client`)。Smithay の変更や同期の import は要らない。
  - 注(2026-11-19、M7 の普段使いの直し 3。judgment-log 120.8 の J-8169、J-8170): 切断するのはクライアントのものの拒否(plane が dma-buf でない、plane の数が修飾子と合わない)だけになった。ほかの拒否(kokeWM が使えない形)は `successful` と答え、そのバッファは黒く描く。この試験はクライアントのものの拒否で今も切断を見る。
- 殺されたクライアントの後始末は、wayland-backend の次の epoll の起床で行われる。それまで `ClientState`(台帳の `clients`)が残るので、殺した直後の検査は、他の活動と一緒に pump するか、先にクライアントを捨てる。
- 既知の限界(anvil と同じ): 接続したままで fence が signal しないクライアントは、commit ごと・未完了のプレーンごとに dup した fd の待ちを溜められる。実際の dmabuf の fence は必ず完了する(か GPU のリセットで終わる)し、切断で待ちはすべて終わる。 第 7 版(CP3 の修正 F29): この記述は誤りだった(anvil は同じバッファの 2 つ目の待ちの登録が EEXIST で失敗するので、commit ごとに fd が増えない)。いまは、待ちはクライアントとバッファの組に 1 つで、fd は保留中のバッファに比例する。dma-buf でないプレーンは待たない。止められた木ごとに 32、クライアント全体で 1024 を超える commit をしたクライアントは切断する(Smithay の `TransactionQueue::take_ready` がクライアントの保留中の transaction を commit と release のたびに走査する、2 乗の停止への対策)。RLIMIT_NOFILE は変えていない。
- `terminate_all` のテストは、子が background の fork を終えた印のファイルを待ってから送り、`killpg(pid, None)` が ESRCH になるまで待つ(`kill(pid)` との違いを見分けるため)。
- 段階 3 の宿題(第 7 版: (a) と (b) は済み): (a) `fullscreen_request_gets_configure`: `XdgShellHandler::fullscreen_request` で、要求された wl_output(なければ最初の出力)の論理サイズと Fullscreen の状態で configure を返し、(0,0) に置く。State が出力と配置を知る必要がある。それまでも、Smithay の既定の `fullscreen_request` が通常の configure を送るので、プロトコルには反しない。(b) `client_buffer_released_only_after_point_completes`: レンダラと retire の配線が要る。

### ADR(adr の担当)
- ADR-004(提案)、ADR-013(承認済み)、ADR-014 / 015(草案)を書き、ADR-002 / 003 / 005 / 007 / 011 / 012 に M1a の追記(草案)を足した。ADR-002 の追記は計画の一覧にないが、Smithay の features の禁止リストを ADR-007 の追記に向けて 2 つの ADR を揃えるため。禁止リストには、check-deps.sh の実装に合わせて `renderer_glow` を含めた。草案と追記は CP5 で実装と照らして確定する。
- ADR は計画の第 4 版の内容で書いた。第 5 版の逸脱(`FenceWait`、全面だけの `UNDEFINED`、`syncval_shader_accesses_heuristic` など)は、CP5 で ADR-014 / 015 を確定するときに照らし合わせる。

### 未処理の項目(統合担当。段階 2 以降)
- (第 9 版で済み。段階 5 の H5)`drm_modifiers.rs` に MTL の MC_CCS(`I915_4_TILED_MTL_MC_CCS` = `0x0100_0000_0000_000e`、libdrm `drm_fourcc.h` の `fourcc_mod_code(INTEL, 14)`)を足し、nested の `MEDIA_COMPRESSED` と `invalid_and_mc_ccs_never_returned` に入れる。
- (第 7 版で済み)`app::selfcheck` の文字列のキーを `vk_smithay::cache` の定数に替える。
- `FakeHostConfig` に Wayfire のフィクスチャ(`host-feedback-wayfire.{bin,events}`)を読む設定を足し、`connect_reports_caps_and_feedback` で XR24 の RC_CCS などが入ることを確かめる(別のデバイスの tranche は残す)。`.events` のパーサを testkit から使えるようにする必要がある。
- 凍結した型の追加の要否: `GpuError::Sync`(EXPORT_SYNC_FILE の失敗)、`HostError::UnknownBuffer`。
- (決着)`create_pipeline` の safe さ: CP1.5 のレビューで `ShaderCode` にした(上の koke-gpu)。
- (決着)`crates/koke-gpu/shaders/compile.sh` の spirv-val を検査で回すか: CP1.5 のレビューで `crates/koke-gpu/tests/shaders.rs`(`committed_spirv_matches_sources`、`every_committed_module_is_a_committed_shader`)を足した。`scripts/compile-shaders.sh` も spirv-val を通す。
- (決着、第 7 版)proptest が失敗時に書く `crates/*/proptest-regressions/` は、コミットする。
- 設計書 §3.3 に、X11 ネストが ADR-013 で置き換わったことと、§3.1 の Smithay の features から backend_x11 / renderer_pixman が外れたことの注を入れる(任意で §8 M1a に koke-color を M1b に移したこと)。
- CP の後、作業者の target ディレクトリ(`target/worker-*`、`target/shared-s1`、worktree の `target/e2e-subject`。1 人 2–6 GB)と worktree を片付ける。

## 段階 2 の実装で確定したこと(第 6 版、CP2)

段階 2 の作業者(render-gpu、gpu-fix、adapter の前半(GPU なしの C3 / C4 / C6 / C7 / T13b)と後半(GPU 部)、output)の実装と、担当ごとの独立したレビューと修正を統合した。この節は、計画の文面からの逸脱と、計画が決めていなかった点の補足をまとめる。API とテストの節の該当する箇所にも「第 6 版」の注を入れた。ユーザー決定は変えていない。実装の説明は `docs/architecture.md`。

### CP2 の状況
- 統合した本体のチェックアウトで、次が通った。
  - `scripts/check.sh`(テスト 490)
  - `scripts/check-gpu.sh`(koke-gpu、koke-render、kokewm-core の GPU テスト 491、validation 0 件。`#[ignore]` のものは除く)
  - e2e(フィクスチャの自己検査 3 つ)
- 統合担当が直したもの: `output/nested/gpu_tests.rs` の 4 つのテストの後始末の誤り(収集されるようにしたとき見つかった)と、`SecondDevice::read_back` が返す前に自分のデバイスを settle すること(読み戻しの import が呼び出し側の fd のリーク検査に残らないように)。
- レビューは担当ごとの独立の Claude レビュー班で行い、指摘を担当が直した(Codex は 2026-10-05 20:37 まで使えない)。CP2 のコードレビューと、`main` へのマージの前の Codex での再レビューは、計画どおり残っている。
- **ユーザー決定(2026-09-30)**: shm のプールは `/proc/self/mem` から読む(下の vk_smithay と ADR-014 の追記 1)。2026-10-01 に見直し、監査した unsafe の copy 1 か所に切り替えた(段階 5 の 9 の 13 と 12)。
- CP2 のコードレビューで直したもの(各項に「CP2 のレビュー」と書いた): 失敗した submit のアップロードを残す(koke-render)、サーフェスの dmabuf の import で shm テクスチャを忘れることと空のダメージの全面アップロード(vk_smithay)、`SurfaceElement` の不透明な領域の切り詰めと mode を 1 つだけ広告すること(output)、`PresentResultKind::Failed` と再試行(nested の driver。「1 回の描画(ネスト)」の 5)、テストの強化(`copy_rows` の模様のバッファ、`incomplete_scene_repair_then_recovers`、`own_timeline_wait_is_submitted`)。

### koke-gpu(gpu-fix。GPU-3 / 4 / 5 / 6 / 8)
- **GPU-3**: submit の中で外部画像を最初に使うとき、その BO の最後の使用が未完了なら、自分の timeline をその点で ALL_COMMANDS で待つ(純粋な `submit_plan::OwnWait`、`SubmitDesc::own_wait`。1 回の submit の待ちは最大の点 1 つ)。implicit fence に頼らないので、FenceExport / FenceAttach の失敗の後も成り立つ。submit する待ちの一覧は純粋な `submit::wait_infos` が作り、単体テスト `own_timeline_wait_is_submitted` が自分の timeline の待ちが一覧に入ることを確かめる(T-6。CP2 のレビューで足した)。守りのテストは `foreign_reuse_waits_for_its_last_use_on_the_own_timeline` と `a_new_import_waits_for_the_pending_use_of_a_dropped_one`。`own_timeline_wait_is_valid_when_submitted`(旧名 `reused_foreign_input_is_submitted_after_its_last_use`)は validation の煙のテストにすぎない。
- **GPU-4**: import は Vulkan に fd を渡す前に、全プレーンが dma-buf であること(`fstatfs` の `DMA_BUF_MAGIC`)、単一の BO であること、`lseek(SEEK_END)` の大きさが宣言した配置と `requirements.size` を収めることを確かめる。新しい変種 `ImportError::{NotDmabuf, BufferTooSmall { size, needed }}`(`import_rejects_undersized_dmabuf` は `BufferTooSmall` を期待する)。`SyncFile::try_from_fd`(`SYNC_IOC_FILE_INFO`)を足した。`from_fd` は検査しないまま(poll には害がない)。`wait_for` は import の前に同じ検査をし、sync_file でなければ Vulkan を呼ばずに `GpuError::Vulkan { op: "SYNC_IOC_FILE_INFO", code: VK_ERROR_INVALID_EXTERNAL_HANDLE }` にする(`GpuError` は凍結していて専用の種類がないため。EXPORT_SYNC_FILE の失敗と同じ形。ログは `wait_for` の warn の 1 回)。将来 `GpuError` を改めるときに専用の種類を足す。
- **GPU-5(規則を改めた)**: 計画の「1 submit で BO ごとに取得と解放を 1 回」は実装していない。Smithay は wl_buffer ごとに import するので、1 つの BO から作った 2 つの wl_buffer を 1 フレームに出すクライアント(正当なサブアロケーションでも、悪意でも)が出力のフレーム全体を失敗させられたため(レビューの major)。実装した規則:
  - 1 つの BO の import は、1 つの submit の中で複数を読んでよい。それぞれが自分の VkImage として取得と解放をする。
  - ある import で書いた BO を、同じ submit で別の import から使う(順序はどちらでも)と `ContractError::AliasedImport`(`render` と `copy_to_host`)。同じパスで描画先と入力が同じ BO なら従来どおり `TargetIsInput`。
  - import は自分の画像の状態(レイアウト、破棄の時期の `last_use`)と、BO の全 import が共有する状態(`DeviceShared::foreign_bo_state`。`last_use` だけ)を持つ。BO の状態は、どの import も持たず最後の使用が完了したら `maintain()` が忘れる。アダプタに追加の義務はない。
  - テスト: `read_only_imports_of_one_bo_share_a_submission`、`a_written_bo_is_used_through_one_import_per_submission`(`two_imports_of_one_bo_in_one_submission_are_error` を置き換えた)、`imports_of_one_bo_share_their_bo_state_until_maintained`(改名)。
  - 実際の振る舞い(T-7。CP2 のレビューで確かめて書き直した): 1 つの BO の読むだけの import は 1 つの submit を共有でき、それぞれが自分の取得(FOREIGN から)と解放(FOREIGN へ)をする。submit の中で書いた BO は、1 つの import からだけ使わなければならない(他の import が使えば `ContractError::AliasedImport`)。
  - 未確認の点(M-ALIAS): 読むだけの別名は、同じバリアの束の中で同じ BO の取得と解放を別々に行う。Vulkan のメモリモデルではレイアウトの遷移は読み書きに数えられるが、import ごとに別の VkDeviceMemory なので validation は何も言わない。Preserve で読むだけのレイアウトなら ANV / RADV はメモリに書かないので実害はないと見ているが、確かめたのは LINEAR の ARGB8888 の BO だけで、CCS の修飾子は試していない。ADR-015 の追記に記録した。foreign の取得や解放で resolve するドライバや修飾子(CCS)を使うときに確かめ直す。
- **GPU-6**: `GpuDevice::max_render_size()` と純粋な `device::limits::RenderLimits`(`check` が `OutOfBounds { what: "render target size" }` を返す)。`render_target_over_the_device_limit_is_refused` は GPU テストだけのフック(`limit_render_size_for_test`。そのために `render_limits` は非公開の `Cell`)で上限を下げて確かめる。
- **GPU-8**:
  - (1) `SyncFile` 自体が台帳で数える: koke-gpu が渡すもの(`RenderFence::try_export`、`completion_fence`)とその `try_clone`。`into_fd` で数えなくなる。`from_fd` で作ったものは数えない(第 5 版の注のまま)。`RenderFence::export()` は、Smithay の `Fence::export` と KMS が持つ素の `OwnedFd` を返すので、わざと数えない。
  - (2) `completion_fence() -> Option<SyncFile>` の署名は保った(公開の enum を足すと lib.rs の再公開が要るため)。None は「見張るものがない」も意味する: 完了済み、`last_submitted` の submit の fence がない(FenceExport の失敗。最新の fence は古い点のもの)、dup の失敗。**段階 3 の app は、`completed() < last_submitted()` なのに None なら、アイドルの maintain タイマ(計画にある 1 秒)で timeline をポーリングする。** 第 7 版: 実装は、その場で retire し、仕事が残れば 4 ms ごとにポーリングする(1 秒の maintain は最後の退避)。
  - (3) `export()` はブロックしない。dup に失敗したらログを出して None を返す(以前の文書の「None = 完了済み」は変わった。Smithay は exportable な fence の None を `wait()` か implicit sync への退避として扱う)。`RenderFence::try_export() -> io::Result<Option<SyncFile>>` が 2 つの場合を見分ける。外部の描画先への fence の付与は fence 自身の fd を ioctl に渡し、dup しない。
- `GpuDevice::census()` を足した(adapter の依頼。VkRenderer がキャッシュの項目をデバイスの台帳で数える)。
- `SecondDevice::produce_fast_cleared` は `try_export` を使う。
- 残り: `GpuDevice::try_destroy` は feature `testing` なしでは使われず、`cargo clippy -p kokewm-core --lib -- -D warnings`(lib だけ)が koke-gpu の dead_code で落ちる(`--all-targets` と `scripts/check.sh` は通る)。`cfg(feature = "testing")` か expect を付ける(第 7 版: expect を付けた)。dup の失敗(EMFILE)を注入する自動テストはない(`cargo test` はスレッドで並行するので fd を使い切れない)。純粋な `fence_to_watch` のテストとコードレビューで守る。

### koke-render(render-gpu)
- API の署名は計画のまま(`RenderError` に変種を足していない)。計画が決めていなかった誤りの扱い: シーンと描画先の大きさの違いは `finish` の `Gpu(Contract(OutOfBounds))`、import した dmabuf の `update_texture` は `Contract(MissingUsage)`、encode のパイプラインが書けない形式の `import_target` は import の前に `ImportError::UnsupportedModifier`、空の大きさの `texture_from_pixels` は koke-gpu の `Contract(OutOfBounds)`(`EmptyTarget` は描画先とシーンだけ)。
- `Texture` は `Rc` のハンドルで、複製は同じテクスチャ。パスの入力は `Rc` の同一性で重複を除く(`Image` も `ForeignImage` も同一性の比較を公開していないため)。
- **失敗した submit のアップロードは残る**(CP2 のレビューで直した。以前は「失敗した submit はアップロードを失う」既知の穴だった): 保留中のアップロードは、キューが受け付けた submit まで持ち続ける。消すのは `Ok`、`FenceExport`、`FenceAttach`(いずれも submit は受け付けられた)と `DeviceLost` のとき。`SubmitError::Gpu`(`wait_for` の fence の誤り、`vkEndCommandBuffer` か `vkQueueSubmit2` の失敗、契約や記録の誤り)では残し、次の submit で古い順に記録し直す。記録に失敗したアップロード自体は捨てる。submit が失敗し続ける間、保留の列は伸びる。`Busy` なら従来どおり保留のまま。テスト: koke-render の GPU テスト `uploads_survive_a_failed_submission`。
- **fast clear の証明は S1 と 2 点違う**: (1) RC_CCS_CC の clear color のプレーンを確かめない(上の「段階 2」の S1 の注)。(2) 子プロセスは独立したデバイスの `Diagnostics` を読めない(公開の入口がない)ので、`INTEL_DEBUG=perf` の ANV が stderr に出す MESA の警告を、クライアントの作業を囲む始まりと終わりの印の間で数える(「Slow clearing」「Not fast clearing」「Don't fast-clear」「Skipping aux」「Disabling aux」)。対照の子は、`SecondDevice` に部分的な clear がないので、レンダラのデバイスで koke-gpu の公開 API の部分的な `Load::Clear` を行い、ANV の拒否の警告が見えることを確かめる。
- fast clear のテストは、親が GPU の枠を取る前に子プロセス(対照と各ケース)をすべて走らせる。子は共有の `KOKEWM_LOCK_DIR` から本物の枠を取る(機械全体の上限を守る)。子の出力だけを TMPDIR の下の私用のディレクトリに置く。子ごとの待ちは 11 分(枠の待ち 10 分 + ケース)で、nextest の 12 分が全体を抑える。比較は ±1 で、1 ずれる画素の割合に上限を付けない(計画の clear の色の 0.5 × 255 はちょうど丸めの中間なので、clear した領域全体が 1 ずれうる。計画の「±1 で一致」のとおり)。
- `sampled_client_dmabuf_gets_read_fence` は、カーネルの ioctl ではなく振る舞いで READ の fence を示す: フレームを独立したデバイスの重い読みの後に並べて未完了にし(未完了にならなければ 5 回まで試す)、クライアントがバッファにもう一度描く。クライアントの描画が見えたときにはフレームが完了していて、フレームが古い内容を見ていることを確かめる。直接の確認は、ANV が import した全 BO に fence を付けるので、この機械ではできない(第 5 版の観察)。
- `FrameFixture` はクライアントの WRITE の fence を保持し、クライアントをサンプルする最初のフレームで `wait_for` する(レビューの major。`Submission::render` はサンプルした入力の implicit fence を待たないので、以前のコメント「implicit に待つ」は誤りだった)。
- 足したテスト: `rgba_layouts_match_reference`(ABGR8888 / XBGR8888 の LINEAR の描画先で参照と完全一致)。`xrgb_target_encodes_alpha_one` は XRGB8888 と XBGR8888 を覆う(これで第 5 版の「段階 2 の宿題」の X 形式の encode は GPU の水準で閉じた)。`shm_upload_visible_in_same_frame` は、保留中のアップロードのあるフレームごとに `last_submitted` がちょうど 1 進むこと(1 フレーム 1 submit)を確かめる。`x_formats_are_opaque` は GPU テストと `texture.rs` の単体テストにもある。
- `plan.rs` の dead_code を許す属性は外した(`FrameRecorder::finish` が plan を使う)。
- 残り: `measure_4k_fp16_frame` は一度も回していない(`#[ignore]`、ユーザーの許可が要る)。`update_texture_copies_only_damage` の staging の台帳の完全一致(8192 バイト)は、gpu-allocator の確保の大きさが 4096 の倍数の要求と等しいことに依存する(この DG2 / ANV では成り立つ)。

### vk_smithay(adapter)
- **C4**: フレームのシーンの記録は 1 つの型 `coverage::SceneFrame<'frame>` にまとめ、`VkFrame` はそれを持つ(別々の欄にしない。GPU なしで試せる)。`SceneFrame::check(self) -> Result<(EncodeDamage, CheckedSceneFrame), IncompleteSceneRepair>` と `CheckedSceneFrame::commit()` で、検査を通したフレームだけが commit できる(レビューの指摘で型で強制した)。`OutputScene::new(buffer)` と `parts_mut()` を足した。`frame_holds_recorder_and_scene_history_together` がフレームの寿命の間の同時の借用を型検査する。
- **finish の順序**: `scene.check()` → 失敗なら何も submit せずに `IncompleteSceneRepair`(Smithay も自分のダメージの状態を捨てる)→ `recorder.finish(encode)` → 成功したときだけ `checked.commit()` → `SyncPoint::from(VkFence)`(`signaled()` は返さない)。
- **C6**: `coverage::tests::adapter_path::adapter_scene_repair_matches_full_redraw` は、手書きの模型ではなく Smithay の実物の `OutputDamageTracker` と `RecordingRenderer` で描き、`frame_ops::replay` → `SceneFrame` → `SceneHistory` を通す(全 8 種類の transform、不透明と半透明(約 30%)の単色の要素、捨てたフレーム、失敗した submit、トラッカーが気づく / 気づかない無効化)。失敗したフレームのたびにトラッカーを作り直す(Smithay が失敗で状態を捨てるのの代わり)。不変条件に「確定したシーンは毎回の全面描画と等しい」を足した(提示した画像だけでは、M1a の「encode = 描いた範囲の和集合」の規則のもとで被覆検査の欠落が見えないため)。`drawn_rects` の突然変異で失敗することを確かめた。`begin_frame` / `Repair` / `scanout_encode_damage` が OutputPhysical のままであることは、M1b / M3 の経路として ADR-011 の追記に書いた(型は直していない)。
- **C7**: testkit の `recording::DrawOp` を `RecordedOp` に改名し、`Texture` は `render_texture_from_to` の全引数を記録する。`frames()` / `take_frames()` は `RecordedFrame { output_size, transform, ops }` を返す。`RecordingTexture` は import の順の id、大きさ、形式、y_invert を持ち(`RecordingTexture::new(size)` はなくした)、`Texture::format()` は import した形式を返す。記録したフレームの koke-render の操作への再生は、testkit から vk_smithay に依存しないよう `vk_smithay::frame_ops::replay`(`cfg(test)`)に置いた。`recorded_element_list_replays_on_ref_frame` が、Smithay の実物のダメージトラッカー(wl_output の transform _90、バッファの transform _90)の要素列を RefFrame で描き、Smithay のレンダラが置く画像と完全一致させる。`elements/tests.rs` の機械的な書き換え(`RecordedOp`、`recorded_ops`)も取り込んだ。
- **変換の 1 本化**: `frame_ops::FrameCall`(Frame の呼び出し 1 つ)と `FrameSpace::ops(call, TextureFilters)` を足し、`VkFrame` と `replay` が同じ経路を通る(再生のテストが製品の写像を試す)。`TextureFilters`(既定は Linear / Linear。GLES と同じ)で、src_transform で回した src がどの軸でも縮まなければ upscale、そうでなければ downscale のフィルタにする(GL の規則)。`replay` は `TextureFilters` を取る。
- **C3**: `VkRenderer::max_target_edge(format, modifiers) -> u32` と `formats::max_edge(supported, modifiers, max_render_size)`: その形式で描ける修飾子のうち、`modifiers` にあるものすべてが許す辺(`max_extent` の最小)で、`max_render_size` の短い辺も超えない(GPU-6 の追従。TODO は消した)。どれも描けなければ 0(Option ではなく u32)。8192 の上限は app::nested が掛ける。
- **`VkTexture`** は Fourcc と「行が下から」(dmabuf の `Y_INVERT`、メモリの `flipped`)を持つ。`Texture::format()` は第 5 版の注の None ではなく `Some(format)`。`TextureInfo::new(size, Some(format), y_invert)` が不透明性を形式から決める(製品と再生で同じ規則)。
- `VkFramebuffer<'buffer>` は `PhantomData` ではなく `&'buffer Dmabuf` を持つ(testkit の `ExportMem` が bind したバッファを読み戻すため。それ以外では expect(dead_code))。
- **新しいエラーの変種**(計画の一覧にない): `UnsupportedShmFormat(wl_shm::Format)`(DRM の形式のない wl_shm 形式)、`InvalidSize`(負の大きさ、領域、stride)、`DupFence(io::Error)`、`Sync(SyncError)`(待つ fence が sync_file でない、または待ちに失敗)、`ProcessMemory(io::Error)`、testkit だけの `NotReadable`。`BadMap` は本当のプールの読み取りの失敗だけに使う。CP5 の候補 2(2026-10-01): `ProcessMemory` はなくした(段階 5 の 12)。
- **待ちの fence**: `fence_to_wait` を `Renderer::wait` と `Frame::wait` で共有する。到達済みの点と、このレンダラ自身のフレーム(`VkFence`)は待たない(kokeWM はデバイス 1 つにレンダラ 1 つ。文書に書いた)。それ以外はエクスポートした fd を `SyncFile::try_from_fd` で確かめて GPU で待つ。CPU は待たない。`Renderer::wait` の fence は、それを待つフレームの submit が成功するまで保留に残る(失敗したフレームや Drop したフレームは次に渡す)。完了済みのものはフレームの開始で捨て、残りの dup の失敗は `DupFence`。
- **`VkFence::export` の注意(段階 4 の DRM の問題)**: None は完了済みのときと、未完了のまま dup に失敗したときの両方(GPU-8)。M1a のネストは fence をエクスポートしない。DRM では `DrmCompositor` が None を IN_FENCE_FD -1 として commit し(Smithay 928d4a9 `drm/compositor/mod.rs:773-776`)、未完了のフレームをスキャンアウトしうる(ちらつきか古いフレームで、メモリの安全性の問題ではない)。**段階 4 の `DrmPresenter` は `export` だけに頼らず**、未完了なのに None なら、ログを出して退避する(メインスレッドの外で待つ、`VkFence::point` を timeline で待ってから commit する、needs_sync と同じく描画のエラーにする、のいずれか)。段階 4 の完了条件に入れる。
- **shm の読み取り(2026-09-30 ユーザー決定: `/proc/self/mem`)**: Smithay はプールを生のポインタでしか貸さない。スライスにするには unsafe が要り、ADR-014 と `check-deps.sh` は kokewm-core に unsafe を許さない。そこで `vk_smithay/renderer/shm.rs` は `with_buffer_contents` の中で、`/proc/self/mem` を `read_exact_at` で位置指定して読む。unsafe のコードはなく、切り詰められたプールは SIGBUS ではなく EIO(`BadMap`)になり、クライアントが書けるメモリへの Rust の参照は作らない。ただし ADR-014 の意図の回避でもある(アドレスの計算がコンパイラと監査の外にあり、`check-deps.sh` からも見えず、`/proc` のマウントに依存する)。
  - 選択肢: (a) ADR-014 の例外として、`renderer/shm.rs` に監査した `#[allow(unsafe_code, reason = ..)]` のブロックを 1 つ置き、`with_buffer_contents` の中で `slice::from_raw_parts(ptr.add(offset), len)` からすぐ写す(SAFETY の根拠は Smithay の作成時の検査 `handlers.rs:139` の offset + stride × height ≤ プールの大きさと、SIGBUS の守り)。`check-deps.sh` はちょうどこの 1 か所を許す。(b) `/proc/self/mem` を承認した方式として ADR-014 と計画に書く。
  - いまの実装は (b) の形: ファイルは `VkRenderer::new` で 1 回だけ開き(`PoolMemory`)、開けなければ起動時の誤り `VkSmithayError::ProcessMemory`(import ごとの BadMap ではない)。(a) を選べばこれは消える。どちらもこのモジュールの中で閉じる。**決めるのはユーザー。**
  - CP5 の候補 2(2026-10-01): ユーザーは段階 5 の R の M3 を受けて (a) に切り替えた(段階 5 の 9 の 13)。実装は (a) の文面と次の点で違う(段階 5 の 12): 写しは `slice::from_raw_parts` ではなく、プールへの参照を作らない `ptr::copy_nonoverlapping`。許可はブロックではなく関数 `copy_rows` に付け、unsafe のブロックは操作 1 つずつの 2 つ(写しと `Vec::set_len`)。範囲は `handlers.rs:139` に頼らず、閉包の中で `start + len <= pool_len` を確かめ直す。`check-deps.sh` は、koke-render の `PipelineKind::shaders` と合わせて koke-gpu の外の 2 か所を許す。「どちらもこのモジュールの中で閉じる」も (a) では成り立たなかった: `PoolMemory` と `ProcessMemory` をなくしたので `VkRenderer::new`(失敗しなくなった)と `VkSmithayError` が変わり、unsafe の許可のため kokewm-core の crate の根の lint と `check-deps.sh` も変わった。切り詰められたプールは SIGBUS を Smithay の守りが受けて `BadMap` になり、クライアントは `wl_shm` の `invalid_fd` で切られる。
  - 永続テクスチャの更新では、ダメージを覆う行 [y0, y1) だけを読む(レビューの major の修正。以前は毎回バッファ全体を写し、import ごとにファイルを開いていた)。結果はバッファと同じ配置の y1 行で、y0 より前は 0(読まない)。ダメージの矩形を −y0 ずらさないのは、koke-gpu の `stage_upload` が矩形を src と dst の両方の位置に使うため。P2 / 4K の計測で費用を測る。
- **失敗した submit の影響**: Smithay は import したテクスチャを `RendererSurfaceState` に持ち続け、次の commit まで import し直さない。koke-render が失敗した submit のアップロードを残して次の submit で記録し直す(上の koke-render の項。CP2 のレビューで直した)ので、メモリと shm のテクスチャの中身は失われない。例外はデバイスロスト(セッションが終わる)と、記録に失敗したアップロード(捨てる)。
- **dmabuf と shm の切り替え(CP2 のレビューで直した)**: サーフェスを通した dmabuf の import(`ImportDmaWl::import_dma_buffer` を上書きした)は、そのサーフェスの永続 shm テクスチャを忘れる(後で shm に戻ったとき、古いテクスチャにダメージだけを書かないため)。キャッシュした shm の経路でダメージの一覧が空なら、バッファ全体をアップロードする(GLES と同じ)。
- **`VkTexture` は `!Send`**(koke-render の `Rc`): `TextureId: Send` を求める Smithay の `MemoryRenderBuffer` はこのレンダラで使えない。カーソルなど `MemoryRenderBuffer` の上の要素は **M2 の妨げ**(担当は M2 のカーソルの作業)。案: `ImportMem` の上に kokeWM のメモリ要素を作る、アダプタに `Send` のハンドル型を置く。GPU テストは `TextureRenderElement` を使う。
- `ExportMem`(testkit だけ): `copy_framebuffer` は bind した dmabuf を RenderTarget として import し直し、`copy_to_host` を submit して最大 10 秒待つ。テクスチャは読めない。
- モジュール単位の dead_code の許可は外し、段階 3 まで製品の呼び出し側がない 6 つ(`new`、`max_target_edge`、`main_device`、`import_dmabuf`、`create_output_scene`、`flush_uploads`)にだけ `cfg_attr(not(all(test, feature = "gpu-tests")), expect(dead_code))` を付けた。第 7 版: app::nested が使うので外した。
- 計画にない GPU テスト: `shm_surface_texture_is_updated_in_place`、`formats_follow_the_device_and_the_policy`(`main_device` は `KOKE_GPU_NODE` の `st_rdev` と比べる)、`render_rejects_a_framebuffer_of_another_size`、`incomplete_scene_repair_submits_nothing_and_recovers`、`foreign_fences_are_waited_for_on_the_gpu`(`Frame::wait` が implicit sync の覆わない READ の fence を待つこと、`Renderer::wait` の fence が失敗したフレームを越えて残ること)、`damage_tracked_frames_match_the_reference`(回転した出力の全面と部分のフレームの `ExportMem` の読み戻しが、記録したフレームの RefFrame と完全一致)。
- 残り: shm の部分ダメージのアップロードの画素の GPU テストはない(段階 3 の `partial_shm_commit_uploads_only_damage`)。行の範囲の純粋なテストと、`copy_rows` の単体テストで代える。`copy_rows` のテストは、模様のクライアントバッファ(`ShmContents::Pattern`。0 でないプールの offset、詰め物のある stride、`pattern_byte`)のバイトを確かめる(CP2 のレビューで強めた)。段階 3 の GPU テストも同じ `pattern_byte` を正解に使える。足りないのは、部分ダメージの再 commit(`TestClient::rewrite`)だけ。`flush_uploads` は `RenderFence` を捨てる(app が点を要るなら返す)。`vk_smithay::formats` は 8 bit の RGB 形式を自分で並べている(koke-gpu の `FormatTable` に一覧を足せば置き換えられる。任意)。サーフェスのテクスチャを import した GPU テストは、`GpuTestEnv::finish` の前にサーフェスを破棄(`destroy_toplevel` と roundtrip)しないと、`RendererSurfaceState` がテクスチャを持ったままで finish が失敗する(段階 3 の app の GPU テストにも当てはまる)。

### output(output)
- **C9(統合担当の判断)**: 描画の失敗を分類しない。`OutputRenderState::present` は、どの `PresentError::Render`(要素列を作るときの幾何のエラーを含む)でも、エラーの鎖を warn に残して `invalidate_render_state(RenderError)` を自分で呼ぶ。`InvalidateReason::IncompleteSceneRepair` はなくした。「1 回の描画(ネスト)」の 5 で app が無効化を呼ぶ必要はなくなった(呼んでも害はない)。Render 以外の失敗では無効化しない。ADR-011 の追記に書いた。
- **`NestedPresenter::resize` はなくした**: レビューの major(バッファの大きさと Output の mode が暗黙の約束で揃う必要があった)。present のたびに、ダメージトラッカーの今の mode(`from_output` なので Output に従う)からバッファの大きさを決めて `chain.resize` する(大きさが同じなら Smithay は何もしない)。`new` はバッファを 0x0 で始め、Output の mode を読まない。mode がない、または大きさが不正なら `PresentError::Render`。大きさの唯一の源は、`reconfigure` が Output に書く mode。
- **age は世代でリセットする**: `HostBufferChain` は Smithay の `Swapchain::reset_buffer_ages` を使わない(ホストが保持しているスロットを捨てて確保し直し、登録し直すことになる)。自前の世代を進め、最新のリセットより前の中身のバッファは age 0 を返す。
- **ホストに届かなかったフレーム**: 描いたがホストに渡らなかったフレーム(点がない `NonExportableRenderFence`、ホストの commit の失敗)では、全バッファの age をリセットする。Smithay のダメージトラッカーは、バッファを submit しなくても描いたフレームを履歴に入れる(`damage/mod.rs:833`)ので、そのままでは後のフレームが古い画素を見せる(`drawn_frame_that_never_reaches_the_host_forces_a_full_frame`)。
- **Drop で全ホストバッファを destroy する**: `HostBufferChain::destroy_buffers(host)`(保持中と空きの両方。遅れて来た release は二重の destroy にならない)を `NestedPresenter` の Drop が呼ぶ。計画の chain の API にはなかった。
- 署名に足したもの: `HostBufferChain::new(alloc, px, fourcc, modifiers, census)`、`acquire` の `A::Error: Send + Sync + 'static`、`OutputRenderState::new` も Output にフレームを書く(refresh は今の値、なければ 60 Hz)、`OutputRenderState::epoch()`、`cfg(any(test, feature = "testkit"))` の `scene_mut()` と `NestedPresenter::{host, host_mut}`。台帳のキーの定数 `HOST_BUFFERS` / `IN_FLIGHT` は `output/nested/chain.rs`。
- **`surface_elements` は `SurfaceElement<R>` を返す**(CP2 のレビュー。CP2-CT-1): `WaylandSurfaceRenderElement` を包み、不透明な領域を要素の geometry に切り詰める。Smithay は不透明な矩形を 1 つずつ丸めるので、分数のスケールでは要素の外へ 1 画素はみ出しうる。その画素は clear も描画もされず、全面のフレームでも `coverage::check` の被覆が欠ける。`coverage::check` は厳しいままにした。
- **`OutputRenderState` は mode を 1 つだけ広告する**(CP2 のレビュー。CP2-CT-3 / 4): 今の mode(preferred も兼ねる)だけで、`reconfigure` で古い mode を消す(リサイズのたびに新しい wl_output のクライアントに mode が溜まらないように)。`new` と `reconfigure` は `scene.size() == frame.mode_size()` を debug_assert する。段階 4 で DRM の出力がコネクタの mode の一覧を広告するなら、ここを見直す。
- **`SceneWindow.loc` はウィンドウジオメトリの左上の角**(Smithay の `Space` と同じ。レビューの指摘)。`surface_elements` は `out.snap(loc - window.geometry().loc)`(サーフェスツリーの原点)を `Window::render_elements` に渡す。計画の `out.snap(loc)` はサーフェスの原点だった。**段階 3 の `SceneSnapshot` の作り手はジオメトリの角を渡す。**
- **`FakeHostSurface` は計画より厳しい**: commit したバッファはテストが `release(id)` を呼ぶまで保持され、保持中のバッファの commit は失敗する。登録されていない ID の unregister は `HostRequest::UnregisterUnknown` として記録する。`buffer(id)`、`last_committed()`、`fail_next_commit()`、`held_buffers()` を足した。`fail_register(modifier)` は probe の拒否(`UnprobedFormat`)と同じ。**テストは `host.release(id)` と `presenter.released(id)` を一緒に呼ぶ。**
- テストは子モジュール(`output/nested/{chain,presenter}/tests.rs`、`output/render_state/tests.rs`)に置いた。
- GPU テスト(`output/nested/gpu_tests.rs`): 期待する画像は、2 回目の GPU の全面描画ではなく、チャネルが 0 か 255 の不透明な単色の矩形を CPU で描いたもので、完全一致で比べる。読み戻しは `SecondDevice` と `vk_smithay::formats` の変換を output の中で使う(第 7 版: `vk_smithay::testing::read_back(&SecondDevice, &Dmabuf)` を足し、`read_rgb` と `gpu_fixture` はそれを使う)。「3 スロット」は、ホストが最新の 2 つを持ち、回るバッファが最大 3 つであること(assert する)。`incomplete_scene_repair_then_recovers` は GPU だけ(L2 の対応は `any_render_error_invalidates_the_render_state`)。古いバッファとシーンを白で塗ってから失敗させるので、回復したフレームが clear の色と一致することに意味がある(CP2 のレビューで強めた。以前は透明な黒のバッファで、回復しなくても一致しえた)。
- **M2 への申し送り**(第 7 版: CT-6 で閉じた。`PresentError::Undelivered` が点を返し、`FrameError::hold_point` がバッファを保持する): `PresentError::Host` と `NonExportableRenderFence` は `Frame::finish` が submit した後に起きうるが、GPU の点を捨てるので、そのフレームの client buffer は点まで保持されない。M1a では、ホストの失敗はネストのセッションを終わらせ(HostLost)、`VkFence` は必ずエクスポートできるので許容する。出力の取り外しや回復(M2)では、`PresentError::Host` に `Option<GpuPoint>` を持たせるか、render state がそのエラーでも client buffer と点を返す。
- ポップアップの配置のテストはない(テストクライアントがポップアップを作れない。段階 3)。

### 段階 3 への申し送り(app と統合担当)
- 【済み】`completion_fence()` が None なのに `completed() < last_submitted()` なら、アイドルの maintain タイマで timeline をポーリングする(GPU-8。4 ms のポーリングにした)。
- 【済み】提示部の resize は呼ばない(もうない)。`reconfigure` / `Output::change_current_state` だけ。
- 【済み】`SceneSnapshot` にはウィンドウジオメトリの角を入れる。
- 【済み】`FakeHostSurface` を使うテストは、ホストでも release する(`presenter.host_mut().release(id)` と `presenter.released(id)`)。
- 【済み】`app::selfcheck` の文字列のキーを定数(`vk_smithay::cache` の 3 つ、`output::nested::chain::{HOST_BUFFERS, IN_FLIGHT}`)に替える(第 5 版の未処理の項目を含む)。
- 【済み】`vk_smithay::testing::read_back` を足し、`output/nested/gpu_tests.rs` の `read_rgb` と `gpu_fixture` で使う。
- 【済み】`TestClient` に 1 つの矩形だけを変えた再 commit(`TestClient::rewrite`)を足す(shm の部分ダメージの画素のテスト `partial_shm_commit_uploads_only_damage`。模様のバッファ `ShmContents::Pattern` と正解の `pattern_byte` は CP2 のレビューで足した)。
- 【済み】`output/render_state.rs`、`output/nested/{chain,presenter}.rs`、`testkit/fake_host.rs` のモジュール単位の `cfg_attr(not(test), expect(dead_code))` と、vk_smithay の 6 つの項目の expect は、app::nested と gpu_fixture が使ったら外す(外さないと満たされない期待として clippy が報告する)。
- ADR-014 / 015 を CP5 で確定するときに、自分の timeline の待ち(GPU-3)と、Vulkan の前の fd の検査(GPU-4)、`RenderFence::export` の None の意味(GPU-8)を書く。

## 段階 3 の実装で確定したこと(第 7 版、CP3)

段階 3 の前半の作業者(app-nested、adapter-s3、nested-t12)の実装と、担当ごとの独立したレビューと修正を統合した。この節は、計画の文面からの逸脱と、計画が決めていなかった点の補足をまとめる。API とテストの節の該当する箇所にも「第 7 版」の注を入れた。ユーザー決定は変えていない。実装の説明は `docs/architecture.md`。

### 段階 3 前半の状況
- 統合した本体のチェックアウトで、`scripts/check.sh`(テスト 528)と `scripts/check-gpu.sh -p koke-gpu -p koke-render -p kokewm-core`(GPU テスト 543、validation 0 件)が通った。
- 統合担当が当てたもの:
  - vk_smithay の 3 ファイル: `contract_tests.rs` と `coverage.rs` を `SceneElements` と `FrameError` に追従させ、`renderer.rs` の 6 つの `expect(dead_code)`(`new`、`max_target_edge`、`main_device`、`import_dmabuf`、`create_output_scene`、`flush_uploads`)を外した。
  - `vk_smithay/mod.rs` に `#[cfg(feature = "gpu-tests")] pub(crate) mod testing;` を足し、`vk_smithay/testing.rs` のモジュール単位の expect を外した。`testkit::gpu_fixture` の私用の読み戻しを `vk_smithay::testing::read_back` に替えた。
  - `output::render_state::show_frame` の手書きの変換を `geom_bridge::{mode_size_to_smithay, global_point_to_smithay}` に替えた。
- proptest の回帰の種 `crates/kokewm-core/proptest-regressions/backend/nested/driver.txt`(下の T12 の不具合の縮小例)は、proptest の推奨どおりコミットする。第 5 版の「未処理の項目」の proptest-regressions の問いは、これで決着(コミットする)。
- レビューは担当ごとの独立の Claude レビュー班で行い、指摘を担当が直した(Codex は 2026-10-05 20:37 まで使えない)。

### app(app-nested)
- **起動**(「起動の順序」のとおり): ホストにつなぐ → ホストの main device で GPU を開く(validation は off なら Off、on と fatal なら CoreAndSync)→ レンダラと、render node の GBM の確保器 → ホストの形式の probe とホストのバッファの形式の選択 → display と dmabuf の広告 → ウィンドウ(title `kokeWM nested`、app_id `kokewm-nested`、SSD を要求)→ driver と出力 `nested-1` → `kokewm-N`(または `--socket`)で listen し `KOKEWM_READY socket=...` を書く → `--run` のクライアントを起動する。
- listen は `wayland_server::ListeningSocket`(`bind` / `bind_auto("kokewm", 0..32)`)を Generic のソースで使う(Smithay の `BindError` が非公開のため)。
- **新しいモジュール**:
  - `app::runtime`: バックエンドに依存しない部分(`Runtime`)。
  - `app::in_flight`: `ClientBuffersInFlight`。クライアントのバッファをフレームの GPU の点まで持つ(台帳で数える。第 5 版の宿題 (b) の `client_buffer_released_only_after_point_completes`)。
  - `app::redraw`(C11): 適用した commit ごとに damage と frame 要求を溜める(fence の待ちで後から適用された commit も含む)。ループの各反復の後に取り出して、`driver.on_damage` と `on_client_frame_request` に渡す。
  - `app::placement`: M2 の FloatingPolicy までの仮の配置 `Cascade`。最初の窓は原点、次からは 32 論理画素ずつ右下へずらし、はみ出すなら原点から数え直す。
  - `app::nested::host_format`(C3 / CT-8): ホストのバッファの形式と大きさの上限。
- **ループ**: ソースはホスト、display、1 秒の maintain タイマ、シグナル(SIGINT / SIGTERM で停止、SIGCHLD で回収)、`--exit-after`、ペーシングのタイマ、submit ごとの完了の fence の見張り。1 反復の終わりに最大 2 回描く。
- **描画の結果**: submitted はクライアントのバッファをフレームの点まで保持する。skipped は保留のアップロードを flush する。枯渇と再試行できる失敗は(デバイスを確かめてから)driver に渡す。連続 8 回を超える失敗は終了コード 4、ホストの失敗は 5。
- **終了の手順**(`NestedApp::exit`。listen の後のすべてのエラーもここを通る。レビューの major の修正。第 7 版: CP3 の修正 F1 / F10 で、順序は `Runtime::exit` に移り、クライアントは記録した `ClientId` ごとに `dispatch_single_client` で片付け、GPU は `let_go_at_exit` で待つ。「CP3 のレビューと修正」): listen をやめる → `--run` の子に SIGTERM → Wayland のクライアントをすべて切る(`display.with_all_clients`)→ タイムアウト 0 の dispatch を 1 回(去ったクライアントの fence の待ちを外すため)→ GPU を settle → クライアント単位の台帳を検査 → 出力と提示部を破棄 → 出力単位の台帳を検査 → デバイスを破棄し、validation のメッセージを数える → エラーがあればそれを返す。停止中の `NestedApp::apply` は何もしない(最後の dispatch がペーシングや commit をしないように)。
- accept の失敗(EMFILE など)は伝えない。ログを出して listen のソースを止め、100 ms 後に再開する(`ACCEPT_BACKOFF`。1 つのクライアントが fd を使い切っても合成器が落ちず、level-triggered のソケットで空回りしない)。
- **`--census-check` の手順 1 を改めた**(レビューの major): クライアント単位のキーは、最初のフレームの値ではなく 0 に戻ることを確かめる(`selfcheck::check_clients_gone`)。`--run` のクライアントは最初のフレームより前につながり、終了の手順がすべてのクライアントを終わらせるため。
- **GPU-8 の退避**: `completion_fence()` が None なら、その場で retire し、仕事が残っていれば 4 ms ごとに timeline をポーリングする(`COMPLETION_POLL`、同時に 1 つ)。1 秒の maintain は最後の退避。
- **M-DEVICE-LOST**: デバイスロストは終了コード 1 でセッションを終える。描画のエラーの後、完了の見張り、maintain のタイマで確かめる。
- `--stats`: `damage_px` と `age` は、出力が報告するまで行に書かない(偽の 0 を書かない)。`slot` と `modifier` もまだ書かない(`OutputRenderState` が値を見せないため)。失敗した提示の試み(再試行する描画や確保のエラー)は行を書かない(CP3 のレビューで文書に明記した)。
- State: 出力を知り、`Cascade` で置き、後にマップした窓を前にし、`wl_surface.enter` を送り(重なりは出力の矩形で近似)、シーンのスナップショットを作り、frame callback に答える。fullscreen の要求には、Fullscreen の状態と出力の論理サイズで configure を返し、(0,0) に置く(第 5 版の宿題 (a))。unfullscreen は状態を外して configure を送る(Smithay の既定は何もしない)。
- ポップアップはまだ追わない(PopupManager がなく、描かれない。M2)。
- 4 つの submit が処理中のときの `Busy` は Render のエラーとして現れ、描画状態を無効化して 16 ms 後に再試行する。正しいが、GPU の負荷の下で全面の 1 フレームを払う。
- `--backend tty` はまだ `tty::run` の `unimplemented!` に届く(段階 4)。

### 継ぎ目の決定(統合担当。CP2 のレビューの CT-5〜8 と C2 / C3)
- **CT-5**: `OutputRenderState::new(output, frame, scene, |&Output| presenter)` は、描画状態自身の Output から提示部を作る(1 つのハンドルから作ることを構築で保証する)。`OutputPresenter::follows(&Output)`(既定は true。`NestedPresenter` はダメージトラッカーの出力と比べる)を debug_assert する。
- **CT-6**: `present` は `Result<FrameOutcome, FrameError { error, client_buffers }>` を返す。`PresentError::Undelivered { point, error }` は GPU の submit の後にホストの commit が失敗したことを表し、点を返す。`FrameError::hold_point(latest)` がバッファを持つ期限を決める: Undelivered はその点、Render・NonExportableRenderFence・Kms はデバイスの最新の submit、SwapchainExhausted・Allocate・Host(submit の前)は何も持たない。段階 2 の「M2 への申し送り」はこれで閉じた。
- **CT-7**: `surface_elements` は `SceneElements { elements, unplaced }` を返し、置けない窓だけをフレームから外す。警告はフレームの数で間引く(最初と、その後 300 フレームごと)。実時計は `MonotonicClock` だけなので時間では間引かない。
- **CT-8**: `host_buffer_format` は、probe が受理した形式、レンダラの描画形式、`max_target_edge` の交わりを取る。`UnprobedFormat` は HostLost ではなく `PresentError::Allocate` になる(再試行し、連続 8 回を超えると終了コード 4)。
- **C2**: `NestedOutputState::invalidation` は常に理由を返す(Option ではない)。出力が変わらない幾何の変化には、新しい `InvalidateReason::HostGeometry` を使う。幾何の変化のたびに、新しいシーンで `reconfigure` する(スケールだけの変化も。OutputFrame が新しいスケールを持たないと要素が古いスケールで置かれるため。計画は invalidate だけだった)。`fixed_rescaled` のテストは本物の例(スケール 0.2 で論理幅 100 と 101、どちらも 20 px)に替えた。
- **C3**: driver の大きさの上限は min(8192, `max_target_edge`)(`host_format.rs`)。

### nested の driver(nested-t12)
- **T12**: proptest に `Op::DropDamage`(app が damage を捨てる。サイズの違う configure の保留中に Skipped になる)と、アイドルの不変条件(damage も frame 要求も保留の configure もなく frame done を待っていなければ、`render == false` かつ `timer == None`)を足した。大きさを見ない `bufferless_ack` の突然変異で proptest が落ちることを確かめた。
- **見つかった不具合**(アイドルの不変条件が見つけた): Failed の後に仕事がなくなっても、再試行のタイマが残り、過ぎた `retry_at` が後で戻ってきた。枯渇中にクライアントの frame callback を送ったり、非表示のときの間引きのタイマを frame done として数えたりしうる。修正: 各イベントの始めに過ぎた再試行を忘れる(`expire_retry(now)`)。再試行のタイマは `now < at` で、かつ仕事(damage、クライアントの frame 要求、保留の configure)が残るときだけ置く。`on_timer` は、仕事が残るときだけ期限の来た再試行を frame done として数える。再試行の待ち(16 ms から倍々)そのものは変えていない。
- テスト: `retry_timer_is_dropped_once_nothing_is_left_to_retry`、`starvation_during_a_retry_delay_keeps_the_backoff`、`exhausted_after_a_failure_waits_for_release_not_the_retry`、`failed_present_keeps_the_ack_for_the_retry`、`failed_state_only_answer_is_retried_as_a_bufferless_ack`、`skipped_present_never_acks_a_pending_resize`。proptest は「どの決定も、期限の過ぎたタイマを置かない」も確かめる。

### vk_smithay と geom_bridge(adapter-s3)
- `vk_smithay::testing::read_back(&SecondDevice, &Dmabuf) -> Vec<u8>`(feature `gpu-tests`): `formats::with_dmabuf_desc` を通すので、koke-gpu の形式の型は vk_smithay の外に出ない。`output/nested/gpu_tests.rs` の `read_rgb` と `testkit::gpu_fixture` が使う。
- 読み戻しのテスト: `read_back_shows_what_another_device_wrote`(LINEAR、4_TILED、RC_CCS、RC_CCS_CC。多プレーンの経路を含む)と `read_back_shows_what_the_adapter_drew`(アダプタ自身のレンダラが各修飾子に描いたもの)。
- **T-5**: `churn_imports_binds_and_drops_back_to_baseline`。1 周で、shm の永続テクスチャとその更新、ImportMem のテクスチャ、同じサーフェスへの dmabuf の commit(shm テクスチャを忘れる)、直接 import した dmabuf、描画先の bind(DG2 の 4 つの修飾子を順に)を 1 フレームで描き、すべて捨てる。1 周おきに、GPU の作業が終わる前に捨ててキャッシュを掃く(遅れた retire の経路)。最後に、デバイスの台帳、sync_file / dmabuf / memfd の fd の数、合成器の台帳が基準線に戻る。わざと fd を漏らすと落ちることを確かめた。
- geom_bridge に `global_point_to_smithay`(GlobalLogical → Smithay Logical。出力の位置)と `mode_size_to_smithay`(Framebuffer → Smithay Physical。transform の前の mode の大きさ)を足した(下の geom_bridge の節)。

### テスト(段階 3 前半で足したもの)
- app の GPU テスト(`app/gpu_tests.rs`): `shm_client_renders_at_scales_1_125_15_2`(スケール 1 は直接、1.25 / 1.5 / 2 は `frame_ops::replay` で再生した CPU の参照と許容差つきで比べる)、`partial_shm_commit_uploads_only_damage`(`TestClient::rewrite`)、`dmabuf_client_all_modifiers`(4 つの修飾子。クライアントのバッファはすべて `SecondDevice::produce_fast_cleared` で作る。計画は LINEAR と 4_TILED を koke-render で描くことにしていた)、`map_render_destroy_200_back_to_baseline`。
- ネストの GPU テスト(`app/nested/gpu_tests.rs`。NestedApp の私用の欄が要るのでここに置く): `nested_mode_presents_on_a_fake_host_and_exits_cleanly`、`a_client_connected_before_the_first_frame_passes_the_census_check`、`a_fence_wait_pending_at_exit_passes_the_census_check`、`a_host_configure_that_keeps_the_output_is_answered_by_a_full_frame`(C2 の端から端まで)、`a_fatal_error_still_ends_the_started_clients`。
- L2 と単体: `presenter_follows_only_the_output_it_was_built_from`(CT-5)、`a_frame_the_host_did_not_take_hands_back_its_point_and_buffers` と `a_failed_frame_holds_its_buffers_until_the_gpu_may_be_done`(CT-6)、`a_window_that_cannot_be_placed_is_left_out_of_the_frame` と `elements::scene::a_window_that_cannot_be_placed_is_left_out`(CT-7)、`a_host_geometry_change_that_keeps_the_output_still_invalidates`(C2)、`spawned_client_gets_default_sigint_and_sigterm`(T8。SIGINT と SIGTERM を無視にした補助プロセスから起動する)、`client_kinds_must_be_zero_whatever_clients_held_earlier`、`app::placement`、`app::redraw`、`app::nested::host_format` のテスト。
- testkit に足したもの: `TestClient` の `connect_socket`、`roundtrip_blocking`、`last_configure`、`request_frame` / `frames_done`、`shm_buffer` / `is_released` / `attach_shm`、`rewrite`(プール全体を反転し、1 つの矩形だけを damage にする)、`create_dmabuf_with`。`Fixture` は出力を State に設定し、本物のレンダラを importer に使え、dmabuf の形式を広告し直せる。`GpuFixture`(`testkit/gpu_fixture.rs`): 本物の `VkRenderer` を持つヘッドレスのフィクスチャ、その出力の `OutputRenderState`、GBM のバッファの `FakeHostSurface` の上の `NestedPresenter`、独立したデバイスによる読み戻し。確保器は製品の `app::nested::host_allocator` を `env.device()` で使う(そのため `app/mod.rs` は `pub(crate) mod nested`)。
- 既存のテストの修正: `output::nested::gpu_tests` の `cycle()` は 3 フレームごとに GPU を待つ(4 つの submit が処理中の `Busy` で 4 回に 1 回落ちた)。

### S2 のユーザー確認(Wayfire、2026-09-30)
- ユーザーがスパイクを Wayfire で 1 回(約 90 秒)動かした(報告は「動作しているようです」)。ログの解析と検算の結果は `docs/research/evidence/nested-spike/README.md` の「ユーザーの確認の結果」(ログは `wayfire-run.log.xz`)。
- ログで確かめられたこと: 7 つの configure への ack がすべて正しい(3 つはバッファ、4 つはバッファなし)、4 つの修飾子のすべてで create_immed が受理され 90 秒間プロトコルエラーなし、全 commit でバッファの大きさがホストの物理画素と 1:1(DP-2 で 1920x1200 @ 1.5、DP-4 で 1280x800 @ 1.0)、frame done 1 回に commit 1 回(DP-2 143.92/s、DP-4 60/s)、release 駆動の退役 9/9、枯渇 0、core の validation 0。
- 試されなかったこと: リサイズ、最小化、閉じるボタン(と、ワークスペースの移動、覆うこと、静止してまたぐこと)。画素の正しさはユーザーの目視だけが根拠(ユーザーの回答: どの修飾子でも崩れも黒い画面もなかった)。同期検証は無効だった(コマンドに `VK_LAYER_VALIDATE_SYNC=1` がなかった)。
- **ユーザーの決定(2026-09-30)**: 残りの確認(リサイズ、最小化、閉じるボタン、ワークスペースの移動、静止してまたぐこと)は、スパイクを再実行せず、CP3 の kokewm の Wayfire での確認にまとめる。CP3 の完了条件の「S2 のユーザーの部分」は、この形で満たす。
- 設計への入力(本文の該当箇所に第 7 版の注を入れた): 2 出力にまたがると frame done が合算になる、enter は「画面に出ている」証拠にならない、Wayfire が見えない面にすぐ frame done を送るのはトランザクションの間だけの見込み、preferred_scale は入っている出力の最大のスケール、enter / leave・preferred_scale・configure は同じ dispatch で届く、headless sway のホストは 62.5 Hz。
- 【済み】**CP3 の前にすること**: 製品はホストのイベントをログに出さない(`host.rs` の tracing は probe の debug だけ)ので、CP3 の Wayfire の確認で上の問いにログから答えられない。`KOKEWM_LOG=debug` で、enter / leave(出力の名前)、preferred_scale、configure(serial、大きさ、状態)、古い frame done、release、飢餓、非表示の間引きを出すようにする。第 7 版: CP3 の修正 F3 で入れた。読み方は「CP3 の Wayfire の確認」(下)。

### CP3 の Wayfire の確認(ユーザー)
- 目的: S2 で残った操作(リサイズ、最小化、閉じるボタン、ワークスペースの移動、2 出力にまたがせて静止)と、kokewm 自身の表示を Wayfire で確かめる。ログから S2 の問い(またいだときの frame done の合算、見えない出力への enter、非表示の間引き、飢餓)に答える。
- ログの行の意味(`KOKEWM_LOG=debug`。毎フレームの行も見るときは `KOKEWM_LOG=debug,kokewm_core::backend::nested::host=trace,kokewm_core::output::nested::presenter=trace`(裸の `trace` は他の crate の trace もすべて出す)。`grep -E 'backend::nested|output::nested::presenter|disconnecting a client'` で絞る):
  - host: `host output named output=<番号> name=<DP-2 など>`(bind した出力の名前)、`a host output was removed`、`entered a host output output= name=` と `left a host output output= name= global_removed=false|true`(true は出力が消えたときに合成した leave)、`host configure serial= width= height= states=[...]`(大きさ 0 はクライアントに任せる意味)、`host preferred scale scale=1.5`、`dropped a stale host frame done commit=N latest=M`。
  - driver: `host window geometry changed width= height= scale= buffer_width= buffer_height=`。
  - pacing: `host window visibility changed visible=true|false`(enter は画面に出ている証拠ではない)、`hidden: work waits for the throttle interval wait_ms=`、`hidden: the throttle interval passed; drawing`、`no host frame done in time; counting one waited_ms=`(飢餓)、`retrying a failed present as a frame done failures=N`。
  - trace のときだけ: `host frame done commit=N`、`host released a buffer buffer=ID`、提示部の `committing a frame to the host host_buffer=ID gpu_point=N write_fence_pending=true|false|unknown point_reached=true|false`(target は `kokewm_core::output::nested::presenter`)。
  - WARN: `disconnecting a client`(target は `kokewm_core::app::implicit_sync`)は F29 の上限で切断したとき。
- 答え方: またいだときの合算は、2 つの出力に entered の区間の stats の frame done の頻度と stale の数で見る。見えない出力への enter は、ワークスペースの移動と最小化のときの名前つきの enter / leave で見る。非表示の間引きは、最小化の間の `visible=false` と約 1 秒ごとの `hidden:` の行で見る。飢餓は、最小化の間に `no host frame done in time` が出るかで見る。
  - 訂正(実行の結果): Wayfire では、最小化の間は `visible=false` と約 1 秒ごとの `no host frame done in time`(飢餓)になり、`hidden:` の行は出ない(間引きは frame done を待っていない間だけ働くため)。次に手で確かめるときは、操作の時刻を残す(例: ホストの端末で `while read; do date -u +%T.%N; done > target/<run>/steps.log` を動かし、操作のたびに Enter を押す)。覆うこと、フォーカスの移動、ワークスペースの移動は、この Wayfire ではログで区別できないため。

### CP3 の Wayfire の確認の結果(2026-09-30)
- ユーザーが 06391ef の kokewm を Wayfire で約 118 秒動かした(foot と vkcube。終了コード 0)。ログ、stats、解析の結果は `docs/research/evidence/cp3-wayfire/README.md`。ユーザーの回答: 手順 7(ワークスペースの移動)、8(覆う)、9(フォーカスの移動)はすべて行った。境界をまたいで落とした窓は境界で切れて見えた。どの操作でも表示の崩れはなかった。
- 確かめたこと: configure 1304 個がそれぞれ 1 回ずつバッファ付きの commit で ack された(p50 1.04 ms、最大 3.63 ms、保留は常に 1 個まで)。幾何の変化 1288 回すべてで buffer = round(論理 × スケール)。P1 は全区間で守られた。提示 11241 回すべて submitted。WARN / ERROR は 0。
- **S2 の問いへの答え**: 最小化では、states=[] の 0.5 秒後(squeezimize のアニメーションの後)に全出力の leave が来て、frame done は止まり、kokewm は飢餓で約 1 Hz に落ちる(空回りしない)。復帰で Wayfire は保留の callback を一度にすべて done にする。ワークスペースの移動では leave は来ず、frame done は止まり、飢餓で約 1 Hz。覆われた窓には frame done が出力の頻度で来続ける(`enable_opaque_region_damage_optimizations = false`)。静止してまたぐことはこの Wayfire(`remove_output_limits = false`)ではできない。frame done の合算は move-drag の間だけ(152–161 回/秒)。
- S2 のユーザー確認の残り(リサイズ、最小化、閉じるボタンなど)は、これで済んだ。CP3 の完了条件「ユーザーの Wayfire での確認」も済んだ。
- 設計への入力と、見つかった小さなリスク(製品のバグはなかった):
  - ペーシングの「非表示」「余分な frame done」の注を実測で改めた(下の「ペーシング」)。
  - リサイズの間、configure に 1 つずつすぐ答えるので、1 ホストフレームに最大 6 回 commit し、ホストのバッファを 2232 個確保した(最大 232 個/秒)。すぐ答えることは保つ(60 Hz の出力でもリサイズが入力の間隔に追従した)。M2 で、大きさの段階ごとの確保か、大きめに確保して viewport の source で切ることを検討する。状態だけの configure へのバッファなしの ack(任意の改善)は M2 に回す。
  - Wayfire はドラッグのたびに全出力に enter するので、preferred_scale が 1.5 に上がり、DP-4 から DP-4 へのドラッグでもバッファを 2 回確保し直す。M2 でスケールの変化の debounce を検討する。
  - 終了時に、台帳の検査、validation の数、GPU の完了、子への SIGTERM の要約を INFO で 1 行出す(受け入れの実行でログだけから正常な終了を示すため)。段階 5 の前に入れる。
  - 【済み】stats の `seq` とホストの `commit=N` が skipped の試みの分だけずれる。段階 4 / 5 のログの検査のために、両方に同じ番号を出すか、解析の台本を `scripts/` に常設する。段階 5 の H3 で、ネストの stats の行に同じ番号の `host_commit` を出した(「kokewm(bin)と CLI」の `--stats FILE` の形式)。
- 任意の改善(M1a では変えない): 製品の `on_configure` は、状態だけの configure でも frame done を待たずに描く。damage が残っていると、アクティブ化だけのために 1 枚余分に commit する。導いた大きさが変わらない configure はバッファなしですぐ ack する、というスパイクの動きも Wayfire で問題がなかった。

### e2e(段階 3 後半。統合担当が作業者に任せた)
- `crates/kokewm/tests/e2e/` に e2e の本体を書いた。作業者の実装、2 つの観点(堅牢さ、正解の妥当さと計画の網羅)の独立したレビュー、修正の順。統合したツリーで `scripts/check.sh`(テスト 534)、`scripts/check-gpu.sh -p koke-gpu -p koke-render -p kokewm-core`(GPU テスト 550)、`scripts/check-gpu.sh -p kokewm`(e2e 50、`#[ignore]` 2)が通った。e2e の 1 回は約 104 秒。
- **構成**: どのテストも `NestedSession` で始める。専用の headless sway、その中の `KOKEWM_E2E_BIN`、`--validation fatal --census-check --stats`、`WAYLAND_DEBUG=client` によるホストのプロトコルのログ。ログ、stats、grim の画像は `target/e2e-artifacts/<test>/` に残す。どの待ちにも期限があり、見張りが固まった kokewm を殺し、Drop が回収して panic のときはログの末尾を出す。
- 支えるモジュール(それぞれ 1 つの責務): `kokewm`(プロセスのハンドル。`Launch` で見張りの時間とプロトコルのログの有無を決める)、`image`(grim の PPM と比較)、`pattern_window`(テストクライアントの 64x48 の模様と、画面に出るべき正確な絵)、`screen`、`wire_log`(ホストのプロトコルを読む)、`ack_order`(`check_acks.py` の移植)、`stats_log`、`pacing_rules`(P1 / P2' / P3 / P4)、`deadline`、`artifacts`、`nested_session`。
- **grim の正解**: 完全一致の行は、原点で最大差 0、しかも模様の外に何も描かれていない(描かれた範囲がちょうど 64x48)。負の対照として、1 画素ずらした絵、1 画素の値を 1 変えた絵、真っ黒な画面を、それぞれ比較が拒むことを確かめる。失敗したときは 2 段の診断を出す(sway にもう一度合成させる、続けてクライアントに模様を commit し直させる)。
- **修飾子の行列**: 各段階のホストのバッファの修飾子を、プロトコルのログ(`zwp_linux_buffer_params_v1.add` の後の `create_immed`。probe の `create` は除く)で確かめる(LINEAR、4_TILED、RC_CCS、RC_CCS_CC)。stats には修飾子が出ない(下の stats の項)。
- **近似の行(`s150_follow`)**: クライアントが見る `wl_output.scale` が 2(ceil(1.5))であることを確かめ、そのスケールで描き、ホストのバッファが 1920x1080、viewport が 1280x720 であることをプロトコルのログで確かめる。
- **churn**: リサイズの churn は、30 回のうち最後の 3 回を kokewm を SIGSTOP した間に行い、configure をためて、SIGCONT の後に最新の 1 つだけを ack すること(`--stacked-after` と同じく、止めた後の serial に限る)を確かめる。毎回、クライアントが角を 1 つ変えて、その絵が出ることを待つ(古いフレームと見分けるため)。ホストのバッファがモードの大きさであることもプロトコルのログで確かめる。スケールの churn は、ack を載せるバッファの大きさと destination を毎回確かめる。
- **ack の順序**: `check_acks.py` の規則(終了時に保留の serial が残らないことを含む)を、ホストのプロトコルのログで確かめる。stats の行には configure も viewport もないため。
- **終了**: どの終了も `NestedSession::expect_exit` を通り、kokewm.log に validation の行がないことを確かめる(ホストを失った終了コード 5 は、validation の終了コード 2 を隠すため)。
- **受け入れのクライアント**: foot(`--config=/dev/null`)、`vkcube --wsi wayland --c 600`、weston-simple-dmabuf-feedback、gtk4-demo を、両方のホストの描画で。描かれた範囲が 100x100 以上で、その半分以上を埋めること(weston-simple-dmabuf-feedback は全画面で中央の四角だけを描くので、原点には結び付けない)。自分で終わるクライアントは終了コード 0、クライアントの出力にプロトコルエラーがないこと。`--run` のクライアントの出力は artifacts のファイルに向ける。
- **ペーシング**: P1 / P2' / P4 は vkcube の 600 フレーム、P3 は 3.5 秒のアイドル。どちらも両方のホストの描画で。
  - **P2' の定義を改めた**: 計画の「damage が保留中の状態で来た frame done」は、kokeWM の設計(ホストの frame done でクライアントの frame callback を駆動する)と Mesa の FIFO の WSI のもとでは空になる(vkcube は kokeWM が callback を渡してから約 0.24 ms で commit するので、frame done の時点で damage はない。最初の実行で 602 回中 0 回)。そこで「仕事(damage か、frame callback を待つクライアント)を見つけた frame done のうち 99% 以上で、ホストの周期以内にバッファの commit がある。対象は定常の区間で 200 回以上」とした(CP3 のレビューの F20 で、16.67 ms の決め打ちから、定常の区間の frame done の間隔の中央値に改めた。headless sway のホストは約 16 ms の周期)。frame done から commit までの遅延の実測は p50 2.3 ms、p99 2.5–2.7 ms、最大 4.1 ms。クライアントの GPU の fence の待ちを含むので、デスクトップの GPU の負荷が重いと落ちうる。
  - P3 は、アイドルの 3.5 秒の全体に present の試みがないこと(直前と直後のフレームの間隔が 3.5 秒以上)。起床は毎秒 2.0–2.3 回。
  - P4 の同時の描画中のフレーム数は stats の `in_flight`。最大 2、枯渇 0。
- **`#[ignore]`(ユーザーの許可が要る)**: `nested_acceptance_clients_churn`(各クライアント 50 回の開閉。1 周の試走は約 1 秒で通った)と `nested_pacing_p2_latency`(P2 の計測。プロトコルのログなしで動かす)。
- **フィクスチャの変更**:
  - 専用のバスは `dbus-daemon --session` ではなく、`--config-file=$XDG_RUNTIME_DIR/bus.conf --nofork`(セッションの方針で、サービスのディレクトリを持たない。何も起動できない)。`--session` では、gtk4-demo のためにバスが xdg-desktop-portal、document portal、gvfsd、gtk / kde / wlr の portal の実装を、ユーザーの本物の HOME で起動していた(xdg-desktop-portal-kde は毎回 abort し、e2e の 1 回ごとにユーザーの systemd-coredump に 2 つのコアダンプが残った。2026-09-30 00:34–00:55 の 6 つ)。自己検査 `fixture_bus_activates_no_services` を足した。
  - Drop は、セッションのすべてのプロセス(kokewm の `--run` のクライアントを含む)を `/proc` から探して殺す(`fixture_drop_kills_the_session_processes_outside_its_groups`)。Drop の前にテストのプロセスが殺されたときの sway の残りは、既知の穴のまま。
  - swaymsg、grim、gdbus は 10 秒の期限で動かす(`deadline::output_within`)。
  - `keep_logs_in`(Drop で sway.log と dbus.log を artifacts に写す)、`kill_sway`(ホストを殺すテスト)、`HostRenderer::ALL`。
- **e2e が見つけた製品の不具合**: `--census-check` は、終了時にまだつながっているクライアントがあると終了コード 3 になった。wayland-backend の `kill_client` は印を付けるだけで、後始末は dispatch の中で行われ、全クライアントの dispatch は epoll のイベントのあるクライアントしか片付けないため。`Runtime::close_clients` は殺した各クライアントを `dispatch_single_client` で 1 回ずつ dispatch する。GPU テスト `a_client_still_connected_at_exit_passes_the_census_check`(直す前に CensusCheckFailed で落ちることを確かめた)。
- **stats に足した欄**: `work_at_done`(frame done を載せた commit の行。その frame done が仕事(damage か frame callback を待つクライアント)を見つけたか。`HostFrameClock::has_work` / `NestedOutputDriver::has_work`)と `in_flight`(submitted の行。GPU が完了していないフレームの数、このフレームを含む)。
- testkit に足したもの: `TestClient::set_buffer_scale`、`TestClient::output_scale`(wl_output v2 を bind して `scale` を記録する)。`Fixture::output` は `cfg(test)` でも使える。
- gles2 のホストで、ときどき画面全体が黒いままになる(作業者のループで 00:39–00:44 に gles2 のセッションの約 12%、その後の 155 回では 0)。調査と決定は次の節。

### 段階 3 の gles2 の黒い画面(調査と決定)
- 調査(フォレンジクス、ホストのソース、kokeWM の監査、決定的な再現の実験の 4 本と、反対の立場からの検証 2 つ)の結果と証拠は `docs/research/evidence/gles2-black-flake/README.md`。
- 証明済み: 黒が 10 秒続くのは、1 回の悪いホストの GL 合成を、フィクスチャ(swapchain が 1 枚、kokewm の commit がなく、grim の撮影はダメージを足さない)が固定するため。kokeWM に見えない全面の再合成では模様が出る。
- 再現できた範囲では、kokeWM は implicit sync の約束を守っている(commit の時点で dma-resv に未完了の WRITE の fence がある、内容は正しい、kokewm 自身の描画を 100 ms 以上遅らせても両方のホストは待つ、`IMPORT_SYNC_FILE` を外すと両方のホストで失敗する)。
- 最有力: 別の GPU コンテキストの負荷があるときの gles2(iris)のホストの異常。失敗の大半は kokeWM の fence が完了した後の合成で起きた。Vulkan のホストでは起きない。機構は未確定。
- **決定(統合担当、2026-09-30)**: CP3 をこの問題で止めない。kokeWM の同期の経路と ADR-015 は変えない(「fence の完了後に commit」は交絡した結果しかなく、失敗の大半は fence の完了後だった)。次の診断を CP3 で入れ、次に起きたときに自分で分類できるようにする。
  - e2e の失敗時の診断を、kokeWM に見えない全面の再合成(`swaymsg output HEADLESS-1 render_bit_depth 10`。その間の kokewm の commit が 0 であることを条件にする)に替える。ワークスペースの往復は kokewm に commit させるので交絡していた。
  - kokewm の commit のたびに、描画の fence が未完了か、バッファの dma-resv に WRITE の fence があるかを trace のログに出す(ログが有効なときだけ照会する)。koke-gpu の `attach` が fd < 0 で何もしない経路を debug のログに出す。
  - e2e は kokewm に `KOKEWM_LOG` を渡し、撮影ごとのログを残す。
  - 完全一致の比較が失敗しても、kokeWM に見えない再合成が正確な絵を出し、その間の kokewm の commit が 0 で、そのフレームの commit の時点で dma-resv に WRITE の fence があったなら、ホストの合成の異常として警告を出し、artifacts に印を残して通す。それ以外はすべて失敗。kokeWM の出力と同期の約束は毎回確かめ、ホストの 1 回の合成の異常だけを許す。
- ユーザーの Wayfire(同じ iris の GL)への影響は、あり得るが確立していない。起きても 1 回の合成で、次のダメージで直る。kokeWM の fence では防げない。
- 実装(CP3 の追加の作業と、その独立したレビューの修正): koke-gpu の `write_fence_pending(fd)`(dma-buf でない fd は `SyncError::NotDmabuf`。`EXPORT_SYNC_FILE(READ)` と 0 の poll)と、`attach_fence` が fd < 0 で何も付けないときの debug の行。提示部の「committing a frame to the host」の行(`COMMIT_TRACE`)(trace のときだけ照会する)。`KOKEWM_LOG` は `EnvFilter` の指示(target の指示は info の上に重ねる)。e2e は、毎回の fence の確かめ、kokewm に見えない再合成による診断、上の 3 条件での許容、許した異常の消えないログ(`target/e2e-artifacts/host-composite-anomalies.log`。check-gpu.sh が増えた行を warning で出す)、すべての画面のオラクルの撮影のログ、許す経路を毎回試す `nested_pattern_diagnosis_{gles2,vulkan}`。e2e の全実行の集計では、提示部の行 3114 のうち、WRITE の fence が未完了のまま commit したもの 3091、GPU が commit の前に終えていたもの 19、2 つの照会の間に終えたもの 4、fence がないまま未完了のもの 0。
- 後に回すこと: kokewm 自身の描画に GPU の遅延を入れる e2e(implicit sync の端から端までの退行試験。調査では有効だった)は、製品に遅延のスイッチが要るので M1b で検討する。ホスト側の次の調べ(`INTEL_DEBUG=noccs` / `nofc` の A/B、shim による読み戻し、i915 の tracepoint)は、ユーザーの判断で行う。
- 残り: weston-simple-dmabuf-feedback が終わるときの calloop の WARN「Received an event for non-existent source」2 行(調べていない)。`FrameLog` は、commit のない試み(skipped / exhausted)が先に来ると、frame done を待っている commit の行を frame done なしで書き、後の frame done を捨てる(今の検査には影響しないが、configure の前後で P1 / P2' のデータが欠けうる)。

### CP3 のレビューと修正(Claude レビュー班。Codex の代替)
- 統合したツリーを 5 つの観点(資源の寿命と同期、プロトコルとペーシング、設計原則、テストと文書、悪意あるクライアントとホストへの耐性)でレビューし、重い指摘は 1 件ずつ反対の立場から検証した。残ったのは 29 件(major 2、minor 27。`target/cp3-findings.json` の F1〜F29)。担当ファイルの重ならない 4 人(実行部、窓、ホスト、テスト)が、テストを先に書いて直し、担当ごとの独立したレビューと手直しを経た。統合担当は F12 と文書を直した。
- **実行部**
  - `app::completion`(F9): `CompletionWatch<T: GpuTimeline>` が、`ClientBuffersInFlight`、完了の fence の見張り、fence がないときの 4 ms のポーリング(同時に 1 つ)、retire、`settle(clock, timeout) -> Result<(), SettleError>`、`let_go_at_exit` を持つ。`GpuTimeline`(`completed`、`last_submitted`、`completion_fence`、`maintain`)は `GpuDevice` が実装し、テストは偽の timeline で fence のない経路を試す(`without_a_fence_it_polls_the_timeline_until_the_gpu_is_idle` など。以前の「4 ms のポーリングには自動テストがない」は解消)。`SettleError = TimedOut(Duration) | Failed(GpuError)`。
  - `Runtime::exit(data, runtime, handle, dispatch_once, into_runtime) -> ExitChecks`(F10)が終了の順序を持つ: listen をやめる → `--run` の子に SIGTERM → 挙がっている Wayland のクライアントを殺し、記録したすべての `ClientId` を `dispatch_single_client` で 1 つずつ dispatch する(F1: dispatch の外で殺されたクライアントは `with_all_clients` に出ないので、`Runtime::insert_client` が id を記録する)→ `dispatch_once`(タイムアウト 0 の dispatch)→ `let_go_at_exit`(GPU を待つ。完了したら完了したフレームのバッファを通常の経路で放す。完了しえない保持は台帳の検査のために残る。タイムアウトかデバイスの失敗なら、すべて放して理由を返す)→ キャッシュの掃除 → クライアント単位の台帳 → `into_runtime` がループのデータ(出力を含む)を捨てる → 出力単位の台帳 → デバイスの破棄と validation の数。最初の GPU の失敗の後は、もう待たない。Runtime の欄は非公開(`state()`、`state_mut()`、`renderer_mut()`、`now()`、`insert_client`)。
  - F2: 終了時に GPU が 10 秒以内に終わらないか失敗したら `ExitStatus::GpuFailed`(終了コード 1)。優先順位は `ExitStatus::after_checks(FailedChecks { gpu, validation, census })`: 正常な停止では GpuFailed が validation(2)と台帳(3)より優先し、HostLost(5)と PresentFailed(4)はそれを隠し、Fatal は自分のエラーを返す(表のテスト `a_failed_check_changes_only_a_clean_stop`、`each_stop_has_its_exit_status`)。以前は、終了時にすべてのバッファを無条件に放していたので `app.client_buffers_in_flight` の検査が意味を持たなかった。
  - F7: fence の待ちを登録できないとき、その commit は idle で適用し、即時のタイマでループを起こす(次の dispatch が別のイベントを待たない)。
  - F15: `ClientLauncher::spawn` は `Result<Pid, LaunchError>` を返す(pid はプロセスグループの id でもある)。
  - テスト: `a_client_ended_outside_dispatch_and_still_connected_at_exit_passes_the_census_check`(F1。直す前に CensusCheckFailed)、`a_submitted_frame_holds_its_client_buffers_until_the_gpu_completes_it`(`hold_until` を drop に替えると落ちる)、`buffers_held_by_a_frame_at_exit_pass_the_census_check`(F17。dispatch なしで exit)、`exit_after_frames_stops_once_the_frames_are_submitted`、`app::completion` の偽の timeline のテスト、`a_commit_whose_fence_wait_cannot_be_registered_does_not_wait_for_another_event`。GPU テストの補助 `Session::submit_a_frame_in_flight` は、提出の直後にクライアントのバッファがまだ保持されているフレームが見えるまで最大 10 フレーム試す(速い GPU は小さなフレームを `hold_until` が fence を見る前に終えうる)。
- **窓**
  - F4: 出力が変わるたび(`set_output` と、`follow_host` から呼ぶ `output_changed`(当時の名前は `refresh_output_presence`))、fullscreen の窓に新しい論理サイズを保留の大きさとして与え、原点に戻す。最初の configure を送った後なら、`send_pending_configure` が大きさの変わったときだけ configure を送る。
  - F5 と R3: xdg_toplevel の 4 つの状態の要求(set_fullscreen、unset_fullscreen、set_maximized、unset_maximized)に、保留の状態の configure で答える(M1a は最大化しないので set_maximized は状態を変えない)。最初の commit の前に来た要求には何も送らず、最初の commit に答える configure が状態を運ぶ(Smithay の既定の `maximize_request` は早く送るので上書きした)。
  - F6: 非同期の subsurface の commit も、その窓の `Window::on_commit` と、マップ済みなら enter を行う。
  - 出力の frame の受け渡し(窓のレビューの R2 の追従): State は出力の `OutputFrame` を Smithay の `Output` から逆算しない。バックエンドが `set_output(output, frame)` と `output_changed(frame)`(`refresh_output_presence` の改名。窓ごとの処理は `follow_output`)で渡し、State は `output_frame` に持つ。`app::nested` は描画状態に渡したのと同じ frame を渡す(`a_fullscreen_window_follows_a_host_resize`。受け渡しを抜くと落ちる)。`geom_bridge` の `mode_size_from_smithay` と `scale_from_smithay` は呼び手がなくなったので消した。描画状態の `show_frame` は `pub(crate)` にし、testkit の Fixture も同じ関数で `Output` に書く(写しをなくした。統合担当)。`Output` への書き方は `output::render_state::tests::the_frame_is_shown_on_the_output` が確かめる(transform の書き込みを外すと落ちることを確かめた)。
  - F8 / F27: 窓の配置、fullscreen の大きさ、enter の矩形は `OutputFrame::logical_rect` を使い、Smithay と koke-geom の変換は `geom_bridge` に置いた(ADR-012 決定 1)。足した変換: `global_point_from_smithay`、`global_point_to_smithay_rounded`(f64 から、round half away from zero。ADR-012 決定 2)、`global_size_to_smithay` / `global_size_from_smithay`。`elements::scene` の最後の手書きの変換も `global_point_from_smithay` に替えた(統合担当)。
  - F18 (b)(c): `TestClient` が wl_surface の enter / leave を記録する(`entered_output_scales` など)。出力が変わると窓が出力から出入りすること(`surfaces_leave_and_enter_the_output_as_it_changes`)、fullscreen の窓が原点に置かれ unfullscreen で状態が消えることを Fixture のテストで確かめる。`TestClient` に subsurface(`create_subsurface`、`attach_subsurface_shm`、`set_subsurface_sync`)、`unset_fullscreen`、`unset_maximized`、`create_toplevel_without_commit`、`commit` を足した。
- **ホスト**
  - F3: ホストのイベントを debug のログに出す(下の「CP3 の Wayfire の確認」の手引き)。wl_output は v4 の `name` を覚える。
  - F29: dmabuf の fence の待ちに上限を付けた。待ちはクライアントとバッファの組に 1 つで、同じバッファの後の commit は待ちを共有し、fd を増やさない。dma-buf でないプレーン(`fstatfs` が `DMA_BUF_MAGIC` でない)は待たずに適用し、遅延 import が拒む。transaction を積む commit(同期 subsurface の commit は積まないので数えない)を、待ちが止めている surface の木(`get_parent` をたどった根)ごとに数え、32(`MAX_TREE_COMMITS_WHILE_WAITING`)を超えたら切断する。subsurface のつけ直しで状態を別の木に持ち込めるので、クライアント全体でも、いちばん古い保留中の待ちから 1024(`MAX_CLIENT_COMMITS_WHILE_WAITING`)を超えたら切断する。数え始めは待ちが終わるたびにずれるので、いつも何かの fence を待つ GPU 律速のクライアントは切断されない。切断は `Client::kill`(wl_display の no_memory。rs の backend はエラーのイベントを送らないので、クライアントには切断に見え、kokeWM は WARN を出す)。記録は `app::client::fences::PendingFences`。テストでは `FencedPlanes::AnyFd`(`State::fence_any_plane_fd`)で pipe を dma-buf の代わりにする(`Fixture::new` と、ネストの GPU テストの `fence_wait_pending_at_exit`)。
- **テスト(e2e)**
  - F13: sway のフィクスチャの起動の待ち(バスのソケット、sway のソケット、最初の `swaymsg -t get_outputs` の応答)は 1 つの 10 秒の期限(`START_TIMEOUT`、`Startup`)を共有し、起動中の swaymsg はそれぞれ残りの時間だけを使う。セッションのプロセスが終わったら待ちもすぐ終わる。
  - F16: リサイズの churn は、SIGCONT の後の最初の重ねた ack の時点で 3 つ以上の configure が保留だったこと、古い configure に ack しないこと(`AckReport::stale_acks` が空)を確かめる。
  - F19: `expect_exit` は validation の行に加えて「census check failed」の行でも失敗する(終了コード 5 は 3 も隠すため)。
  - F20: P2' は、仕事を見つけた frame done の後、ホストの周期(定常の区間の frame done の間隔の中央値。60 Hz のモードの 16.67 ms 以下であることも確かめる)以内にバッファの commit があることを求める。「次の frame done より前」は、各 commit の frame done がその commit のすぐ後に来るので判定にならない。実測は gles2 で p50 2.87 / p99 4.20 / 最大 5.45 ms、vulkan で p50 2.84 / p99 4.08 / 最大 4.67 ms、周期の中央値 16.025 ms。
  - F17: `nested_sigterm_mid_frame_exits_0` は「vkcube の動く間の SIGTERM」。GPU の作業が残る場合は kokewm-core の GPU テスト `buffers_held_by_a_frame_at_exit_pass_the_census_check` が受け持つ。
  - F28: `scripts/check.sh` は e2e の crate の純粋なテスト(`--features e2e --test e2e -- --skip ::nested_ --skip ::fixture_`、ロック、`KOKEWM_E2E_BIN`、表示の変数を外して)も回す(34 件)。セッションを始めるテストは `nested_*` か `fixture_*` と名付ける。
  - F11: GPU テストは koke-gpu の形式の型を vk_smithay の外で使わない。`vk_smithay::testing` に `read_image` と `image_from_bytes` を足した。

### 残り(段階 3)
- accept の退避(EMFILE)には自動テストがない(プロセス全体の fd の上限が要る)。4 ms のポーリングは CP3 の修正で偽の timeline のテストができた。`run()` の配線そのものは e2e で試す。終了コード 4(実際の提示の失敗)と、セッション中のデバイスロストの検出は、テストがない。
- 統合担当が直したもの(CP3 のレビューの F12 も): `output/presenter.rs`、`output/view.rs`、`drm_modifiers.rs` のモジュール単位の `allow(dead_code)` を外した(使い手のない `PresentError::Kms` にだけ段階 4 までの expect)。`elements/mod.rs` の expect は `backdrop` と `effect` のモジュールにだけ付け、理由を M1b に改めた。`backend/nested/mod.rs` のモジュール単位の `#![allow(dead_code)]` を外し、使い手のない 2 つ(`HostCaps::ssd` は M6 の装飾まで、`HostConnection::from_stream` はテストだけ)にだけ expect を付けた。CP2 から残っていた koke-gpu の `GpuDevice::try_destroy` の警告(`cargo clippy -p kokewm-core --lib` が落ちる)は、feature `testing` なしのときだけの expect にした。

## 段階 4 の実装計画(第 8 版)

作成は 2026-09-30、対象は `m1a-vulkan` の 06391ef(CP3)である。この節は、上の「段階 4: TTY」「TTY(段階 4)」「output」の節の「TTY の提示」と、「ユーザーの協力が必要なこと」の 4 に書いた TTY の文面を置き換える。食い違うところは、この節を優先する。

作り方: 草案 1 本と、観点の違う 3 本のレビュー(DRM の正しさ、セッションの安全、設計とテスト)をまとめた。意見が分かれた点は、一次資料と型検査で確かめた。
- 調べた結果の置き場所は `target/tmp-stage4-plan/`。
  - `drm_info.json`: Wayfire がマスターのときに取った。
  - `depcheck/` と `depcheck-final/`: 型検査。
  - `vkms.ko`: 展開しただけで、ロードしていない。
- リポジトリのファイルは変えていない。

記号
- `SU/`: Smithay 928d4a9(`~/.cargo/git/checkouts/smithay-312425d48e59d8c8/928d4a9/`)
- `KC/`: `crates/kokewm-core/src/`
- `WLR/`: `~/git/wayfire/subprojects/wlroots`(d7835334)。動いている Wayfire が使う wlroots0.20 0.20.2 と同じ版。
- `WF/`: `~/git/wayfire`(4c34a7bf)。動いている Wayfire は 0.11.0。
- `L/`: `~/git/linux-6.17.9`。動いているカーネルは 7.2.2 で、版の差は確かめていない。
- `DRM/`、`LIBSEAT/`、`CL/`: cargo のキャッシュにある drm-0.14.1、libseat-0.2.4、calloop-0.14.4。
- 注意: `~/git/smithay`(85f83ab61、2026-05-22)は新しい版ではない。ピン 928d4a9 の祖先で、143 コミット古い。参照には使わない。
  - activate のマスターの失敗を伝える修正(85f83ab61)は、ピンに入っている。

### 0. 要約

- **使い回すもの**: 段階 3 の `Runtime`、`CompletionWatch`、stats、終了の順序をそのまま使う。
- **TTY だけのもの**: `backend::tty`、`output::drm`、`app::tty`、`scripts/tty-run.sh` に置く。
- **ネストから抜き出すもの**: ネストと TTY の両方が使う「セッションの止まり方と終わり方」を、`app::nested` から `app::stop` と `app::deadline` に移す。
  - 概念の単位で抜き出す。重複を消すための抽出ではない。
  - 決めてもらうこと 2。
- **継ぎ目**: 凍結した `OutputPresenter` は変えない。
  - 足すのは `OutputRenderState::try_new` だけ。失敗しうる提示部を作るためで、CT-5 は保つ。
- **`DrmPresenter`**: 新しいトレイト `ScanoutChain`(1 つの CRTC のスキャンアウトバッファの列)の上に書く。
  - 本番は、Smithay の `DrmCompositor` を包む `KmsScanout`。
  - テストは `FakeScanout`。
- **セッションと VT**: KMS 装置の pause / activate と VT の切り替えも、小さなトレイト(`KmsSession`、`VtSwitch`)にする。
  - GPU テストで、pause → activate → 状態の再適用 → 全面の描画、の順を確かめる。
- **ペーシング**: 純粋な `VblankClock` にする。
  - 待つフリップは同時に 1 つ。frame callback は vblank で返す。
  - フリップのイベントが 1 秒来なければ WARN。12 秒来なければ終了コード 4。12 秒は、i915 が IN_FENCE を待つ上限の 10 秒より長くした。
- **`VkFence::export` の None**(未完了のまま dup に失敗)でも、フレームを落とさずに queue する。
  - IN_FENCE_FD は -1 になる。
  - それでも i915 は、BO の暗黙の WRITE fence(koke-gpu が必ず付ける)を待つ。カーネルのソースで確かめた(1.3)。
  - stats に `in_fence=implicit` と書き、WARN を出す。
- **vkms は使わない**(5.6)。代わりに次の 2 つを置く。
  - エージェントが Wayfire の動いている間に行う、card1 を読むだけの検査。マスターは取らない。
  - ユーザーのセッションの最初に行う、画面を変えない `--tty-check`。
- **ユーザーのセッションは 2 回**。
  - S3a(約 15 分): `--tty-check`、smoke、修飾子 4 段階。
  - S3(30–60 分): 600 フリップ、4 つのクライアント、validation、VT 往復 3 回、HDR プローブ。

### 1. 前提

#### 1.1 段階 3 から使い回すもの

**Runtime と終了**
- `Runtime`(`KC/app/runtime.rs`)の公開の操作をそのまま使う。
  - `new`、`insert_display_source`、`listen`、`spawn_clients`、`reap_clients`
  - `process_deferred`、`flush_uploads`、`flush_clients`
  - `hold_until`、`last_submitted`、`completed`、`retire`、`insert_maintain_timer`
  - `clients_are_gone`、`now`、`state`、`state_mut`、`renderer_mut`
- 終了は `Runtime::exit(data, runtime, handle, dispatch_once, into_runtime)`(`runtime.rs:360`)を通す。順序は次のとおり。
  1. listen をやめる。
  2. `--run` の子に SIGTERM を送る。
  3. 記録した `ClientId` ごとに dispatch する。
  4. タイムアウト 0 の dispatch を 1 回。
  5. `let_go_at_exit`(`KC/app/completion.rs:195`)。
  6. クライアント単位の台帳を検査する。
  7. `into_runtime` が出力を捨てる。
  8. 出力単位の台帳を検査する。
  9. デバイスを破棄し、validation の数を数える。
- 完了の見張りは `app::completion::CompletionWatch`(fence の見張り、fence がないときの 4 ms のポーリング、`settle`)。

**提示の結果とエラー**
- `present` は `Result<FrameOutcome, FrameError>` を返す。
- 保持の期限は `FrameError::hold_point(latest)`(`KC/output/render_state.rs:52`)。
  - Kms、Render、NonExportableRenderFence: デバイスの最新の submit まで保持する。
  - SwapchainExhausted: 何も保持しない。

**継ぎ目**
- `OutputPresenter::follows`(CT-5)。
- `show_frame` は、Output の今の mode の refresh を保つ(`render_state.rs:276-293`)。そのため TTY では、DRM の mode から作った `smithay::output::Mode` を先に Output に書く。

**終了コード、台帳、stats、ログ**
- 終了コードは `ExitStatus` と `after_checks`。TTY の 4 は、needs_sync と定常状態での枯渇(`KC/app/selfcheck.rs`)。
- 台帳のキーは `CLIENT_SCOPED` と `OUTPUT_SCOPED` のまま。スキャンアウトの BO を描画先として import したものは `gpu.image.foreign_target` と `vk_smithay.target_cache` で数えられるので、新しいキーは要らない。
- stats は logfmt。値のない欄は書かず、commit の行はフレームの終わりを待って書く。`work_at_done` と `in_flight` を使う。
- `KOKEWM_LOG` は EnvFilter で、target の指示は info の上に重なる。
- CP3 で予定した終了の要約の 1 行を、段階 4 で入れる。TTY の画面は記録に残らないので、ログだけから正常な終了を示すため。

#### 1.2 この機械と環境(読むだけで確かめた)

**KMS**(`drm_info.json`。Wayfire がマスターのときに取った)
- ドライバは i915。xe は載っているが使われていない。
- caps: `SYNCOBJ=1`、`TIMESTAMP_MONOTONIC=1`、`CURSOR 256x256`、`ATOMIC_ASYNC_PAGE_FLIP=1`。
- 接続済みのコネクタは、リソースの順に DP-2(id 521)、HDMI-A-2(544)、DP-4(548)。どの encoder も、4 つの CRTC(151、269、387、505)をすべて使える。
- DP-2
  - mode: 3840x2160 の @60(PREFERRED)、@160、@144、@120、@60、@30。
  - プロパティ: `Colorspace`(今は Default)、`HDR_OUTPUT_METADATA`(今は空)、`max bpc`(6–12 で、今は 8)、`vrr_capable=1`。
- Wayfire の今の割り当て: DP-2 は CRTC 151 で 144 Hz(`VRR_ENABLED=1`)、HDMI-A-2 は 269、DP-4 は 387。505 は空き。GAMMA_LUT、DEGAMMA_LUT、CTM を持つ CRTC はない。
- CRTC 151 の primary プレーン 35
  - `IN_FENCE_FD` と `FB_DAMAGE_CLIPS` を持つ。
  - XR24 と AR24 の修飾子: LINEAR、X_TILED、4_TILED、RC_CCS、MC_CCS、RC_CCS_CC。
  - Wayfire の今の fb は、XR24 の 4_TILED_DG2_RC_CCS_CC。
- カーソルプレーンは AR24 の LINEAR だけ。M1a は使わない。

**セッション**
- logind を使っている(seatd は動いていない)。セッション 1 が tty2 の wayland で、VTNr=2、active。
- ユーザーは video、render、wheel のグループに入っている。
- `kernel.sysrq=1`。sshd は active かつ enabled で、非常時に別の機械から入れる。
- カーネルのログ
  - `kernel.dmesg_restrict=1` なので、`journalctl -k` で読む(wheel で読める)。
  - journal は永続(`/var/log/journal/`)。
- `/sys/module/drm/parameters/debug` はユーザーには読めない(root の 0600)。
- カーネルの設定: `CONFIG_DRM_I915_FENCE_TIMEOUT=10000`(ms)。
- 導入済みのコマンド: `gtk4-demo`、`weston-simple-{shm,egl,dmabuf-feedback}`、`wayland-info`、`vkcube`、`foot`、`dbus-daemon`、`drm_info`、`modetest`、`shellcheck`。
  - 計画の「ユーザーの協力」2(パッケージ)は、これで満たされた。

**依存と型検査**(`depcheck` と `depcheck-final`。どちらも `cargo check --offline` が通る)
- Smithay 928d4a9 に `backend_session_libseat` を足しても、オフラインで解決できる。
  - 使う crate: libseat 0.2.4 と libseat-sys 0.2.0。計画にある 0.2.3 の要求を満たす。
  - システムの libseat 0.9.3 を pkg-config が見つける。
  - これ以後は、どのビルドもシステムの libseat をリンクする。
- 型検査した写像
  - `ScanoutChain` から `DrmCompositor` への写像。
  - `KmsScanout::new` の `DrmCompositor::new` の引数: `Planes { primary: surface.planes().primary.clone(), cursor: vec![], overlay: vec![] }`、`NodeFilter::None`、`FormatSet`、`None::<GbmDevice<DrmDeviceFd>>`。
  - `PrimarySwapchainElement::buffer()` から形式と修飾子を読むこと。
  - `surface().commit_pending()`。
- 型検査した操作
  - DRM と seat の notifier の登録と除去。
  - `Session::open`。
  - `DrmDevice::{pause, activate, reset_state}`、`change_vt`。
  - 一時のループで `calloop::Dispatcher` を使って seat を待ち、`into_source_inner` で取り戻すこと。
- 型検査で分かった訂正
  - vblank のメタデータは、`smithay::backend::drm::{DrmEventMetadata, DrmEventTime}` という名前で公開されている。
  - `std::fs::File` は drm-rs の `control::Device` を実装しない。読むだけの検査は `struct Card(File)` を作り、`AsFd`、`drm::Device`、`drm::control::Device` を実装して使う。どれも safe。

#### 1.3 ソースで確かめた振る舞い

**logind とマスター**
- logind が開いてマスターにした fd では、kokewm の SET_MASTER は EACCES になる。
  - `drm_master_check_perm` は、`was_master` で、かつ pid が自分のときだけ通す(`L/drivers/gpu/drm/drm_auth.c:233-243`)。
  - `was_master` の fd の pid は、開いた logind のまま変わらない(`L/drivers/gpu/drm/drm_file.c:452-463`)。
- その結果、Smithay は次のように振る舞う。
  - WARN「Unable to become drm master, assuming unprivileged mode」を 1 回出し、`privileged=false` になる(`SU/src/backend/drm/device/fd.rs:74-80`)。
  - `DrmDevice::pause` と `activate` はマスターに触らない(`SU/src/backend/drm/device/mod.rs:414-444`)。
  - fd の Drop も DROP_MASTER しない(`fd.rs:22-30`)。
- `DrmDevice::activate(true)` は、`set_active(true)` の後で `reset_state` する(`device/mod.rs:430-444`)。
  - reset に失敗すると、装置は active の印のまま残る。もう一度 `activate` しても reset しない。
  - そのため、再試行では、装置が active の印のままなら `reset_state` を呼ぶ。seat が pause している間は再試行しない(activate すると印が立ち、次の activate が reset しなくなる)。privileged の fd でマスターを取れなかったとき(印が立たない)は `activate(true)` をやり直す(段 B の結果、14)。
- マスターのいない primary ノードを開くと、開いた者がマスターになる(`drm_auth.c:317-335`)。
- マスターでない者の GETCONNECTOR は、強制のプローブをしない(`L/drivers/gpu/drm/drm_connector.c:3355-3366`)。
- ATOMIC と AUTH_MAGIC は DRM_MASTER の ioctl で、マスターでなければ EACCES になる(`L/drivers/gpu/drm/drm_ioctl.c:639, 693`)。
- atomic の ioctl は、ATOMIC の client cap がないと失敗する(`L/drivers/gpu/drm/drm_atomic_uapi.c:1408`)。
- pause の通知
  - libseat は、logind の PauseDevice に自分で PauseDeviceComplete を返す(`/usr/lib/libseat.so` の文字列で確かめた)。
  - logind は PauseDevice を送る前にマスターを落とす。そのため、pause の通知より前の commit が EACCES で失敗しうる。この順序は S3 のログで確かめた(17)。
  - modeset の commit では、Smithay はその前の ALLOW_MODESET TEST_ONLY の失敗を errno なしの `TestFailed` にする(`SU/src/backend/drm/surface/atomic.rs:804-811`)。そこで kokeWM は、面の fd の AUTH_MAGIC(0) でマスターかを確かめて写す(2.3。CP4)。
  - Smithay は `disable()` を kokeWM のコールバックの前に呼ぶ(`SU/src/backend/session/libseat.rs:224-230`)。

**Smithay の DrmCompositor と DRM 装置**

fence と needs_sync
- `supports_fencing` の条件は、atomic であること、DRM_CAP_SYNCOBJ、primary プレーンの `IN_FENCE_FD` の 3 つ(`SU/src/backend/drm/compositor/mod.rs:1194-1206`)。この i915 は 3 つとも満たす。
- fence の export は commit の時点で行う(`build_planes`、`mod.rs:773-775`)。
- `IN_FENCE_FD` には、fd があればその値を、なければ -1 を書く(`SU/src/backend/drm/surface/atomic.rs:1285-1290`)。
- `needs_sync()` は `!supports_fencing || !sync.is_exportable()`(`frame_result.rs:60-66`)。
- fence のない `SyncPoint` は、`is_exportable()` が false で、`is_reached()` が true(`SU/src/backend/renderer/sync/mod.rs:79-103`)。

queue とフリップ
- `queue_frame` は submit の前に slot を submitted にする。前のフリップが済んでいなければ submit しない(`mod.rs:2441-2472`)。
- submit が失敗すると、何も pending にならない(`mod.rs:2541-2566`)。
- `frame_submitted` は pending を current にし、queued があれば submit する(`mod.rs:2618-2628`)。
- `commit_pending()` のとき(最初のフレームと `reset_state` の後)、submit は **ブロックする** modeset の commit になる(`mod.rs:2548-2556`、`surface/atomic.rs:826-845`)。
  - フラグは `PAGE_FLIP_EVENT | ALLOW_MODESET` で、NONBLOCK がない。
  - そのため、フリップのイベントは queue が返る前にキューに入る。
- `render_frame` は、描画に失敗すると swapchain を作り直す(`mod.rs:2343`)。

形式の選択
- プレーンとレンダラの修飾子の交わり全体で swapchain を作る。
- GBM が最初に選んだ BO だけを、ALLOW_MODESET 付きの TEST_ONLY で試す(`mod.rs:1470-1575`)。
- どの修飾子になるかは、GBM(iris)の選択で決まる。

装置の初期化と後片付け
- `DrmDevice::new(fd, true)` は、作る前の全プロパティを記録してから、全コネクタ、全プレーン、全 CRTC を切る(`SU/src/backend/drm/device/atomic.rs:92-160, 163-236`)。
- `reset_state` が CRTC に書くのは ACTIVE と MODE_ID だけで、色のプロパティは残る。
- 記録した状態は、`AtomicDrmDevice` が active のまま Drop されたときに、ALLOW_MODESET で書き戻される(`device/atomic.rs:238-276`)。
  - これが走るのは、`Arc<DrmDeviceInternal>` の最後が落ちたとき。持ち主は `DrmDevice`、`DrmSurface`、**DRM の notifier**(`device/mod.rs:519-523`)。
  - 書き戻しには、作ったときのコネクタのプロパティ(HDR のプロパティも)が入る。
  - **訂正(G4a の統合レビュー)**: この書き戻しは必ず失敗する。記録は GETPROPERTIES の全部で、書き換えられないもの(コネクタの EDID、プレーンの type と IN_FORMATS など)と DPMS も入り、カーネルは 1 つ目で EINVAL を返す(`drm_atomic_uapi.c`、`drm_property.c` の IMMUTABLE の検査)。Smithay は ERROR「Failed to restore previous state」を出す。コンソールを戻すのは、seat を閉じたときの logind の KD_TEXT と、それを受けた fbcon の強制の復元(`drm_fb_helper.c` の FB_ACTIVATE_KD_TEXT)である。そこで kokeWM は終了時に、出力を捨てた後で装置を pause し、書き戻しを試みない(2.5 の 13)。起動の失敗でも、装置を持つ `PausedOnDrop` が drop で pause する(2.5。CP4)。
- `AtomicDrmSurface` は、active のまま Drop されると自分の CRTC を切る(`surface/atomic.rs:1056-1070`)。

セッションとイベント
- `LibSeatSession` は `Weak` しか持たない。seat を持つのは notifier の `Rc`(`libseat.rs:44-58`)で、seat が閉じるのは notifier を捨てたとき。
- DRM の notifier は、active の印に関係なくフリップのイベントを読む(`device/mod.rs:525-575`)。
- read の失敗は、どれも `DrmEvent::Error` になる(`:563-571`)。

refresh
- `smithay::output::Mode::from(drm::control::Mode)` が、refresh を mHz で計算する(`SU/src/output.rs:90-102`)。

**i915 と IN_FENCE**
- IN_FENCE を持つプレーン
  - i915 の commit は、各プレーンの IN_FENCE を `dma_fence_wait_timeout(.., i915_fence_timeout)` で待つ(`L/drivers/gpu/drm/i915/display/intel_display.c:7090-7109`)。
  - 上限はこのカーネルで 10 秒で、過ぎてもフリップする。
- IN_FENCE のないプレーン
  - `drm_gem_plane_helper_prepare_fb` が、BO の dma-resv の **WRITE** の fence を待つ。i915 は `L/drivers/gpu/drm/i915/display/intel_plane.c:1220` でこれを呼ぶ。
  - IN_FENCE があれば、待つのは KERNEL の fence だけ(`L/drivers/gpu/drm/drm_gem_atomic_helper.c:136-196`、`:160`)。
- koke-gpu の fence の付け方
  - 未完了の fence を持つフレームでは、書いた dma-buf(スキャンアウトの BO)に必ず `IMPORT_SYNC_FILE(WRITE)` を付ける。
  - 付けられなければ `SubmitError::FenceAttach` になり、そのフレームは提示されない(`crates/koke-gpu/src/submit.rs:1108-1136`)。
- したがって、`VkFence::export` が未完了のまま None を返し、IN_FENCE_FD が -1 になっても、表示エンジンは描画の完了を待つ。この二重の守りはソースで確かめた。このカーネルでの実測はまだない。
- `RenderFence::export` が None を返すのは、submit の時点で完了していた fence(fd がない)のときだけ。それ以外は、完了していても dup を返す(`crates/koke-gpu/src/sync.rs:187-201`)。完了した sync_file を IN_FENCE_FD に渡しても正しい。
- 同じ CRTC への次の commit は、前のフリップを最大 10 秒待ち、「flip_done timed out」を出す(`L/drivers/gpu/drm/drm_atomic_helper.c:1875`)。
- コネクタを別の CRTC に移すと、元の CRTC は有効なのにコネクタがなくなり、`enabled/connectors mismatch` で EINVAL になる(`drm_atomic_helper.c:694`)。

**VT とキーボード**
- logind の TakeControl で、VT3 は KD_GRAPHICS と K_OFF になる。kokewm が動く間、VT3 のキーはカーネルに届かない。
- Alt+SysRq+R は、**画面に出ている** VT のキーボードを通常の状態に戻す(`L/drivers/tty/sysrq.c:134-137`、`L/drivers/tty/vt/keyboard.c:2183-2190`)。戻した後は、Ctrl+C と Ctrl+Alt+Fn が効く。
- Alt+SysRq+K(SAK)は、**画面に出ている** VT のプロセスを殺す(`sysrq.c:117-122`)。VT2 で押すと、Wayfire が死ぬ。

**Wayfire(wlroots 0.20)**
- VT を切り替えるたびに、ユーザーのデスクトップの出力の構成が作り直される。
  - wlroots は pause のたびに、接続済みのコネクタの出力をすべて破棄する(`WLR/backend/drm/backend.c:107-127`)。
  - Wayfire は、出力が消えると窓を別の出力に移す。最後の出力が消えると、NOOP-1 に移す(`WF/src/core/output-layout.cpp:830-850`、`:1507-1543`)。
  - layer-shell の窓(パネルなど)は閉じる(`output-layout.cpp:407-413`)。
  - 戻ったときに、窓は元の出力に戻らない見込み(確かめていない)。
- CRTC の割り当て
  - 戻ったとき、wlroots は前と同じ CRTC を使う(`WLR/backend/drm/drm.c:1399-1520`)。自分が割り当てていない CRTC は切らない。
  - そのため、kokewm が DP-2 を別の CRTC に残すと、Wayfire の modeset が EINVAL になりうる。
- 色のプロパティ
  - wlroots は、commit のたびに Colorspace と HDR_OUTPUT_METADATA を書く。
  - max bpc は modeset のときに、GAMMA_LUT は gamma を持つときだけ書く(`WLR/backend/drm/atomic.c:493-530`)。

#### 1.4 古い文面からの変更

| 箇所 | 古い文面 | この版 |
|---|---|---|
| TTY の提示の 3 | needs_sync なら `NonExportableRenderFence` | needs_sync で、fence が未完了のときだけ。KMS が fence を受け付けないという恒久の性質なので、終了コード 4 にする。fence のないフレームは描画のエラーにし、次を全面で描く |
| 同 4 | queue して点を取る | 点は `R::completion_point(&sync)` で取る。queue の前に、fence の状態を pending、signaled、implicit に分ける。export に失敗しても queue する(1.3) |
| `DrmPresenter` の型 | `DrmCompositor` を持つ | `DrmPresenter<C: ScanoutChain = KmsScanout>`。既定の型引数なので、`contract_tests.rs` はそのまま通る。`GbmDrmCompositor` は `output::drm` から公開し続ける(`contract_tests.rs:34`) |
| 起動の 1–5 | libseat → open → DrmDevice → GBM → DrmCompositor | seat の active の待ち、GPU を先に開いて primary ノードを知ること、コネクタの選択、色の初期化、Output の mode、`DrmCompositor::new` の引数、notifier を除く順を足す(2.5) |
| セッション | pause と activate | `DrmCompositor::reset_state`、色の初期化、失敗の数のリセット、activate の失敗の再試行、フリップの見張りを足す。pause の間のフリップは、自分で片付けない |
| `--connector` | 既定は最初の接続済み(ユーザーの協力の 4 には「DP-2」) | バイナリの既定は、リソースの順で最初の接続済み(この機械では DP-2)。`tty-run.sh` は `--connector DP-2` を明示して渡す |
| `--tty-vt-roundtrip VT:AFTER` | 1 回と読める | active になってから AFTER の後に VT へ切り替える。最大 3 回。3 回目に戻ってから AFTER の後に止まる |
| stats の TTY の欄 | `vblank_seq`、`in_fence`、`needs_sync` | `vblank_seq`、`in_fence`(pending、signaled、implicit)、`modeset`、`gpu_done`。`needs_sync` は書かない。失敗した試みは行を書かないので常に 0 になり、ERROR の行と終了コード 4 で分かる |
| 終了コード | — | TTY でセッションや DRM の装置を失ったら 1。5 はネストのホストだけの意味のまま |
| 取得する crate | `libseat 0.2.3` | キャッシュにある 0.2.4 を使う |
| 残った expect | — | `PresentError::Kms`、`InvalidateReason::SessionResumed`、`BackendConfig::Tty` の expect と、`output/drm.rs` と `app/tty.rs` のモジュール単位の allow を外す |
| 手動の gtk4-demo | `dbus-run-session -- gtk4-demo` | サービスのディレクトリのない専用のバス(e2e の `BUS_CONFIG`)に改める(3) |
| 非常時 | ssh から SIGTERM、または SysRq+R → Ctrl+Alt+F2 | 8.0 の手順に改める |
| M-FENCE-DEVICE | 段階 4 の前に行う | M2 に回すことを提案する(6、決めること 3) |
| S3a の時期 | 段階 4 の最初 | 配線と GPU テストの後(G4a) |
| S3 の VT 往復 | 1 回 | 3 回(受け入れ 2 と同じ) |

### 2. モジュールの設計

#### 2.1 層と依存

- `backend::tty`: TTY の表示先についての事実と操作を扱う。
  - 扱うもの: GPU のノード、KMS の装置(開く、コネクタの事実、面の作成、色の初期化、pause と activate)、コネクタ・mode・CRTC の選択(純粋)、vblank のペーシング(純粋)、seat を開くことと VT の切り替え。
  - app と output には依存しない。
- `output::drm`: 1 つの CRTC に、IN_FENCE 付きのフリップでフレームを出す。
  - 型: `ScanoutChain`、`DrmPresenter`、`KmsScanout`。
  - `backend::tty` には依存しない。`DrmSurface` と `GbmDevice` は、Smithay の型として受け取る。
- `app::stop` と `app::deadline`: バックエンドに依存しない。セッションの止まり方と終わり方を扱うものと、期限つきのタイマ 1 つ。
- `app::tty`: 配線と方針を置く。`Runtime`、seat、KMS、出力、ペーシング、VT 往復、stats、終了。
- エラー型は、ライブラリの層に thiserror で置く(`TtyError`、`OutputChoiceError`、`ScanoutError`)。
  - app は `LaunchErrorKind::Tty(TtyError)` に包む(終了コード 1)。
  - anyhow は bin だけ。可視性の既定は `pub(crate)`。

#### 2.2 backend::tty

```rust
// backend/tty/error.rs
#[derive(Debug, thiserror::Error)]
pub(crate) enum TtyError {
    #[error("cannot open a seat session (run kokewm from a VT login): {0}")]
    Session(#[source] smithay::backend::session::libseat::Error),
    #[error("the seat did not become active within {0:?}")]
    SeatInactive(Duration),
    #[error("no GPU with a display node under /dev/dri")]
    NoDisplayGpu,
    #[error("cannot open {path} through the seat: {source}")]
    Open { path: PathBuf, #[source] source: smithay::backend::session::libseat::Error },
    #[error("cannot read the KMS state: {0}")]
    Query(#[source] io::Error),
    #[error(transparent)]
    Drm(#[from] smithay::backend::drm::DrmError),
    #[error(transparent)]
    Output(#[from] OutputChoiceError),
    #[error("cannot create the GBM device: {0}")]
    Gbm(#[source] io::Error),
    #[error("cannot switch to VT {vt}: {source}")]
    SwitchVt { vt: u32, #[source] source: smithay::backend::session::libseat::Error },
}

// backend/tty/node.rs — 純粋な部分と、パスを引く 1 か所
/// The render nodes among `names` (entries of /dev/dri), lowest minor first.
pub(crate) fn render_nodes(names: impl IntoIterator<Item = OsString>) -> Vec<OsString>;
/// The device path of `node` (DrmNode::from_dev_id(..).dev_path(), as app::nested does).
pub(crate) fn node_path(node: koke_gpu::DrmNodeId) -> Result<PathBuf, TtyError>;

// backend/tty/output_choice.rs — 純粋。drm の型に依存しない(ハンドルは u32、mode は添字)
pub(crate) struct ModeFacts { pub(crate) width: u16, pub(crate) height: u16, pub(crate) refresh_mhz: u32, pub(crate) preferred: bool }
pub(crate) struct ConnectorFacts {
    pub(crate) id: u32,
    pub(crate) name: String,                 // "DP-2"
    pub(crate) connected: bool,
    pub(crate) modes: Vec<ModeFacts>,
    pub(crate) possible_crtcs: Vec<u32>,     // in resource order
    pub(crate) current_crtc: Option<u32>,    // read before DrmDevice::new turns everything off
}
pub(crate) struct OutputChoice {
    pub(crate) connector: u32, pub(crate) name: String, pub(crate) mode: usize, pub(crate) crtc: u32,
    pub(crate) crtc_was_current: bool, pub(crate) left_off: Vec<String>,
}
/// "DP" + 2 → "DP-2" (drm-rs Interface::as_str and the connector's type id, as the kernel names it)
pub(crate) fn connector_name(interface: &str, interface_id: u32) -> String;
pub(crate) fn choose_output(connectors: &[ConnectorFacts], wanted: Option<&str>) -> Result<OutputChoice, OutputChoiceError>;
#[derive(Debug, thiserror::Error)]
pub(crate) enum OutputChoiceError {
    NoSuchConnector { name: String, known: Vec<String> },
    NotConnected { name: String, connected: Vec<String> },
    NothingConnected,
    NoMode { name: String },
    NoCrtc { name: String },
}
```

**選び方の規則**
- コネクタ
  - 名前を指定したら、そのコネクタが存在して接続済みでなければならない。
  - 指定がなければ、リソースの順で最初の接続済みのもの。
- mode
  - PREFERRED のうち最初のもの。
  - なければ、面積が最大のもの。同じ面積なら refresh が最大のもの。
  - DP-2 では 3840x2160@60 になる(決めること 5)。
- CRTC
  - まず、コネクタの今の CRTC(possible に含まれるもの)。
  - なければ、possible のうち、他のコネクタの今の CRTC でない最初のもの。
  - それもなければ、possible の最初のもの。
- **CRTC の不変条件**: kokewm は、コネクタを「kokewm が始まったときに載っていた CRTC」で動かす。
  - 始まったとき(VT3 の fbcon)の割り当ては、Wayfire の起動時の割り当てと同じ見込みである(wlroots は起動時の割り当てを引き継ぐ。`WLR/backend/drm/drm.c:1585`)。
  - この条件を守らないと、Wayfire が戻ったときの modeset が EINVAL になりうる(1.3)。
  - そのため、コネクタの事実は `DrmDevice::new(fd, true)` が全体を切る**前に**読む。
- refresh
  - `ModeFacts.refresh_mhz` は、選ぶためとログのためだけに使う。
  - ペーシングの refresh は、Output の今の mode(`Mode::from(drm_mode)`)から取る。

```rust
// backend/tty/card.rs — primary ノードの読むだけの事実(kms.rs とエージェントの検査が使う)
/// A primary node opened read-only without the seat: no Smithay DRM type, so no SET_MASTER and no restore on drop.
pub(crate) struct Card(std::fs::File);          // AsFd + drm::Device + drm::control::Device (safe)
/// The connectors of `dev` as facts (GETCONNECTOR without a forced probe), with the CRTC each is on.
pub(crate) fn connector_facts(dev: &impl drm::control::Device) -> io::Result<Vec<ConnectorFacts>>;

// backend/tty/kms.rs — 実機でだけ動く薄い部分
/// Whether opening turns every output off (a session) or changes nothing (`--tty-check`).
pub(crate) enum StartState { AllOff, Unchanged }
/// What `KmsDevice::reset_color` changed.
pub(crate) struct ColorReset { pub(crate) colorspace: bool, pub(crate) hdr_metadata: bool, pub(crate) gamma_lut: bool, pub(crate) degamma_lut: bool, pub(crate) ctm: bool }
/// The primary node of the display GPU, opened through the seat, with a GBM device on the same fd.
pub(crate) struct KmsDevice { drm: DrmDevice, gbm: GbmDevice<DrmDeviceFd>, facts: Vec<ConnectorFacts>, driven: Option<OutputChoice>, path: PathBuf }
impl KmsDevice {
    /// Opens `path` with Session::open (SU/src/backend/session/mod.rs:48), reads the connectors before anything
    /// changes, then creates the GBM device and last the DRM device (DrmDevice::new(fd, start == AllOff)), so that
    /// nothing in it can fail once the AllOff reset is committed.
    pub(crate) fn open<S: Session<Error = libseat::Error>>(session: &mut S, path: &Path, start: StartState) -> Result<(Self, DrmDeviceNotifier), TtyError>;
    pub(crate) fn connectors(&self) -> &[ConnectorFacts];
    /// Smithay's conditions for IN_FENCE (atomic, DRM_CAP_SYNCOBJ, IN_FENCE_FD on the CRTC's primary plane), for the log.
    pub(crate) fn fencing_supported(&self, choice: &OutputChoice) -> Result<bool, TtyError>;
    /// The surface of `choice`; the device then drives that output.
    pub(crate) fn create_surface(&mut self, choice: &OutputChoice) -> Result<(DrmSurface, drm::control::Mode), TtyError>;
    /// Puts the driven output's colorimetry (Colorspace Default, no HDR_OUTPUT_METADATA) and its CRTC's color
    /// pipeline (no GAMMA_LUT, DEGAMMA_LUT, CTM) back to the defaults if any differs, in one ALLOW_MODESET commit;
    /// logs Broadcast RGB and max bpc.
    pub(crate) fn reset_color(&self) -> Result<ColorReset, TtyError>;
    pub(crate) fn gbm(&self) -> &GbmDevice<DrmDeviceFd>;
    pub(crate) fn cursor_size(&self) -> Size<u32, Buffer>;
}
/// What the TTY app needs of the display device while the seat pauses and resumes it.
pub(crate) trait KmsSession {
    /// The session was paused: stop using the device (DrmDevice::pause).
    fn pause(&mut self);
    /// The session is active again: turn every output off (DrmDevice::activate(true)), then reset the driven output's color.
    fn activate(&mut self) -> Result<(), TtyError>;
    /// After a failed `activate`: turn every output off again (DrmDevice::reset_state, or activate(true) if the
    /// device is not marked active), then reset the color. Fails with DeviceInactive while the seat is paused.
    fn reset(&mut self) -> Result<(), TtyError>;
}
impl KmsSession for KmsDevice { /* … */ }

// backend/tty/seat.rs
/// Asks the seat to switch virtual terminals (logind SwitchTo through libseat).
pub(crate) trait VtSwitch { fn switch_vt(&mut self, vt: u32) -> Result<(), TtyError>; }
impl VtSwitch for LibSeatSession { /* Session::change_vt (SU/src/backend/session/libseat.rs:161-172) */ }
/// Opens the seat; if it is not active yet (libseat.rs:86-87), dispatches its notifier on a temporary loop
/// (calloop::Dispatcher) for up to 5 s, then hands the notifier back (into_source_inner). Returns the time waited,
/// measured by `clock` (11).
pub(crate) fn open_seat(clock: &impl koke_time::Clock) -> Result<(LibSeatSession, LibSeatSessionNotifier, Duration), TtyError>;
```

**`KmsDevice` の中身**
- `open` の手順(`Session::open` → `DrmDeviceFd::new` → `connector_facts` → `GbmDevice::new` → `DrmDevice::new`)
  1. `session.open(path, RDWR | CLOEXEC | NOCTTY | NONBLOCK)` で fd を得る。seat が断れば `TtyError::Open`。
  2. `DeviceFd::from(OwnedFd)` から `DrmDeviceFd::new` を作る。logind の下では、ここで Smithay の WARN が 1 回出る(1.3)。
  3. `connector_facts(&fd)` で、今の CRTC ごとコネクタの事実を読む。失敗は `TtyError::Query`。
  4. `GbmDevice::new(fd.clone())` を作る。失敗は `TtyError::Gbm`。
  5. `DrmDevice::new(fd, start == AllOff)` を作る。失敗は `TtyError::Drm`。`AllOff` なら、この中で全出力を切る commit をする(Smithay の `reset_state`)。
- GBM を `DrmDevice::new` の前に作るのは、`AllOff` の reset を commit した後に、open の中で失敗する手順を残さないため(CP4。18)。
  - open が返した装置は、app がすぐ `PausedOnDrop` に入れる。その後の起動の失敗は、装置を drop で pause する(2.5)。
- `AllOff` で作ると、3 枚のモニタがすべて消える。選んだ出力だけが、最初のフレームで modeset される。
- `reset_color` は、`AllOff` で開いた後と、activate または reset のたびに呼ぶ。
  - 状態は Wayfire やプローブが残しうる。gamma を調整するツールの LUT もその 1 つ。M1a は SDR だけを出す。
  - 書くのは、値が既定と違うときだけ。
  - 終了時の Smithay の書き戻しは行わない(1.3 の訂正)。色のプロパティは、次に Wayfire が自分の値を書く。HDR はプローブが自分で戻す(9 のリスク表)。

**`backend::tty::pacing`**(純粋。ネストの `HostFrameClock` に当たる)

```rust
pub(crate) enum PresentKind { Queued, Unchanged, Failed }
pub(crate) enum FlipAlarm { Late, Lost }
/// When a pending flip is late (WARN) and when it counts as lost (the session ends with exit code 4).
pub(crate) struct FlipLimits { pub(crate) late: Duration, pub(crate) lost: Duration }   // production: 1 s and 12 s
pub(crate) struct VblankDecision {
    pub(crate) render: bool,
    pub(crate) send_client_frames: bool,
    pub(crate) timer: Option<MonoTime>,
    pub(crate) alarm: Option<FlipAlarm>,
}
pub(crate) struct VblankClock { /* refresh, limits, flip_pending_since, damage, callbacks_waiting, paused, failures, retry_at, callback_at, late_reported */ }
impl VblankClock {
    pub(crate) fn new(refresh: Duration, limits: FlipLimits) -> Self;   // starts with a full frame to draw
    pub(crate) fn on_damage(&mut self, now: MonoTime) -> VblankDecision;
    pub(crate) fn on_client_frame_request(&mut self, now: MonoTime) -> VblankDecision;
    pub(crate) fn after_present(&mut self, kind: PresentKind, now: MonoTime) -> VblankDecision;
    pub(crate) fn on_vblank(&mut self, now: MonoTime) -> VblankDecision;
    pub(crate) fn on_timer(&mut self, now: MonoTime) -> VblankDecision;
    pub(crate) fn on_pause(&mut self) -> VblankDecision;
    pub(crate) fn on_resume(&mut self, now: MonoTime, flip_pending: bool) -> VblankDecision;
    pub(crate) fn has_work(&self) -> bool;                // stats の work_at_done
    pub(crate) fn consecutive_failures(&self) -> u32;
}
```

**ペーシングの規則**
- 描かないとき
  - フリップを待っている間と、pause の間は描かない。
  - 同時に待つフリップは 1 つだけ。anvil と同じで、レイテンシは 1 フレーム。
- vblank のとき
  - 待っていたクライアントの frame callback に、すべて答える。
  - damage が残っていれば描く。
  - `on_vblank` を呼ぶのは、提示部がそのフリップを自分のものと認めたときだけ。古い vblank では呼ばない。
- 1 refresh 後のタイマ
  - damage がなく callback だけを待つクライアントがいるときと、描いた結果が Unchanged のときに置き、callback に答える。
  - `queue_frame` の文書が勧める方式である(`SU/src/backend/drm/compositor/mod.rs:2425-2430`)。
- 失敗したとき
  - 16 ms から倍々に、1 秒まで待って再試行する。
  - タイマを置くのは、仕事が残るときだけ(ネストの T12 と同じ規則)。
  - pause と resume で、失敗の数と待ちを 0 に戻す。VT の切り替えの前後の拒否で、上限に届かないようにするため。
- フリップの見張り
  - queue から `late`(1 秒)でフリップが来なければ、`alarm = Late` にする。WARN は 1 回だけ。
  - `lost`(12 秒)で `alarm = Lost` にする。
  - フリップを待つ間は、必ず期限のタイマがある。
  - pause の間も数える。pause の前に commit したフリップのイベントは、pause の間も届くため(1.3)。
- resume のとき
  - 全面の damage を立てる。
  - フリップを待っていれば、そのイベントを待ってから描く。

#### 2.3 output::drm

```rust
// output/drm.rs
/// One CRTC's scanout buffers: draws a frame into the next buffer and flips to it at a vblank, with the frame's
/// fence as its IN_FENCE_FD. `KmsScanout` in production, `testkit::fake_scanout::FakeScanout` in tests.
pub(crate) trait ScanoutChain {
    fn draw<R, E>(&mut self, r: &mut R, elements: &[E]) -> Result<DrawnFrame, ScanoutError>
    where R: PresentRenderer, R::TextureId: Clone + 'static, R::Error: Send + Sync + 'static, E: RenderElement<R>;
    /// Flips to the frame drawn last at the next vblank. A modeset commit blocks, and its flip event is queued
    /// before it returns.
    fn queue(&mut self) -> Result<Queued, ScanoutError>;
    /// The queued flip happened; false for a vblank with no flip pending.
    fn flipped(&mut self) -> Result<bool, ScanoutError>;
    /// The next frame is drawn in full.
    fn forget_contents(&mut self);
    /// After the session came back: the next commit re-applies the whole state (a modeset).
    fn resume(&mut self) -> Result<(), ScanoutError>;
    fn follows(&self, output: &Output) -> bool;
}
pub(crate) struct DrawnFrame { pub(crate) changed: bool, pub(crate) needs_sync: bool, pub(crate) sync: SyncPoint }
pub(crate) struct Queued { pub(crate) modeset: bool }
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScanoutError {
    #[error("rendering failed: {0}")] Render(Box<dyn Error + Send + Sync>),
    #[error("no scanout buffer is free")] Exhausted,
    #[error("the DRM device is paused")] Inactive,
    #[error("KMS refused the commit: this process is not the DRM master")] NotMaster,   // EACCES / EPERM, or a failed modeset test while AUTH_MAGIC is refused
    #[error("a flip is still pending")] FlipPending,
    #[error("KMS: {0}")] Kms(Box<dyn Error + Send + Sync>),
}
/// The fence state of a queued frame: its IN_FENCE_FD is a pending sync_file (Pending), a signaled sync_file or
/// -1 (Signaled), or -1 because the export failed while the frame was pending, so that the display waits for the
/// frame's implicit write fence instead (Implicit).
#[derive(Copy, Clone, Debug, PartialEq, Eq)] pub(crate) enum InFence { Pending, Signaled, Implicit }
#[derive(Copy, Clone, Debug, PartialEq, Eq)] pub(crate) enum Fencing { Unknown, Supported, Unsupported }
#[derive(Copy, Clone, Debug, PartialEq, Eq)] pub(crate) struct QueuedFrame { pub(crate) point: GpuPoint, pub(crate) in_fence: InFence, pub(crate) modeset: bool }

pub(crate) struct DrmPresenter<C = KmsScanout> { chain: C, fencing: Fencing, pending: Option<QueuedFrame>, last: Option<QueuedFrame> }
impl<C: ScanoutChain> DrmPresenter<C> {
    pub(crate) fn new(chain: C) -> Self;
    /// DrmEvent::VBlank: the flipped frame, once; None for a stale vblank.
    pub(crate) fn flipped(&mut self) -> Result<Option<QueuedFrame>, PresentError>;
    /// After ActivateSession: chain.resume(). A flip still pending is logged (WARN) and waited for, never retired here.
    pub(crate) fn resume(&mut self) -> Result<(), PresentError>;
    pub(crate) fn fencing(&self) -> Fencing;          // logs only
    pub(crate) fn last_queued(&self) -> Option<QueuedFrame>;
    pub(crate) fn flip_pending(&self) -> bool;
}
impl<C: ScanoutChain> OutputPresenter for DrmPresenter<C> { type Commit = (); /* present, reset_buffer_ages, follows */ }
/// KMS refused the frame because the session is going away (the device is paused, or this process is no longer
/// the DRM master): the app logs it at INFO and waits for the pause.
pub(crate) fn refused_for_session(e: &PresentError) -> bool;   // downcasts PresentError::Kms to ScanoutError::{Inactive, NotMaster}
pub(crate) use kms::{GbmDrmCompositor, KmsScanout};

// output/drm/kms.rs
pub(crate) type GbmDrmCompositor = DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;
pub(crate) struct KmsScanout { compositor: GbmDrmCompositor, mode_source: WeakOutput, logged_buffer: bool }
impl KmsScanout {
    pub(crate) fn new(output: &Output, surface: DrmSurface, gbm: &GbmDevice<DrmDeviceFd>,
                      render_formats: FormatSet, cursor_size: Size<u32, Buffer>) -> Result<Self, ScanoutError>;
    /// The scanout format and the candidate modifiers (for the log and `--tty-check`).
    pub(crate) fn format(&self) -> (Fourcc, Vec<Modifier>);
}
impl ScanoutChain for KmsScanout { /* 下の写像 */ }
/// A failure of Smithay's DRM compositor: exhaustion as itself, a DRM device failure as `drm_error`, the rest as Kms.
fn frame_error<A, B, F>(e: FrameError<A, B, F>, still_master: impl FnOnce() -> bool) -> ScanoutError;
/// A paused device and a refusal for a lost DRM master as themselves, the rest as Kms. `still_master` is asked
/// only for `DrmError::TestFailed`, which carries no errno.
fn drm_error(e: DrmError, still_master: impl FnOnce() -> bool) -> ScanoutError;
/// EACCES or EPERM: the commit was refused because this process is not the DRM master.
fn lost_master(e: &io::Error) -> bool;
/// Whether `fd` is still the DRM master, by AUTH_MAGIC(0): only a refusal (`lost_master`) says it is not.
fn is_master(fd: impl AsFd) -> bool;
```

**`KmsScanout::new`**(`DrmCompositor::new` は `SU/src/backend/drm/compositor/mod.rs:1119-1130`。型検査した)
- `output_mode_source`: `&output`(`OutputModeSource::Auto(WeakOutput)`、`SU/src/output.rs:513-517`)。
- `planes`: `Some(Planes { primary: surface.planes().primary.clone(), cursor: vec![], overlay: vec![] })`。M1a はカーソルとオーバーレイを使わない。
- allocator: `GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT)`。
- exporter: `GbmFramebufferExporter::new(gbm.clone(), NodeFilter::None)`。直接スキャンアウトをしないので、import のノードは要らない。
- `color_formats`: `[Xrgb8888, Argb8888]`。Wayfire と同じ XR24 を先にする。
- `renderer_formats`: `vk.render_formats()`。方針で絞り済みで、MC_CCS は入らない。
- `cursor_size`: `kms.cursor_size()`。
- `gbm`: `None`。カーソルプレーンを作らない。
- Smithay は最初のバッファを ALLOW_MODESET 付きの TEST_ONLY で試すので、失敗しうる。エラーは `frame_error` で写す。
  - この失敗は `DrmSurface::test_state` のもので、errno 付きの `DrmError::Access` になる(`SU/src/backend/drm/surface/atomic.rs:738-744`)。`lost_master` で写す。
  - `TestFailed` ではないので、`still_master`(面の装置の fd の `is_master`)は問わない。

**写像**
- `draw`
  - `render_frame(r, elements, 黒, FrameFlags::empty())` を呼ぶ(`mod.rs:1686`)。
  - `changed = !is_empty`、`needs_sync = frame.needs_sync()`。
  - `sync` は `PrimaryPlaneElement::Swapchain(e)` の `e.sync`。`FrameFlags::empty()` なので、必ず Swapchain になる。
  - 最初のフレームで、`e.buffer()` の形式と修飾子を INFO に 1 回出す。DG2 の修飾子の名前は `drm_modifiers` から引く。
- エラーの写像(純粋な関数 `frame_error` と `drm_error` にし、単体テストする)
  - `RenderFrameError::RenderFrame` → `Render`。`RenderFrameError::PrepareFrame(e)` は `frame_error` で写す。
  - `FrameError::NoFreeSlotsError` → `Exhausted`。
  - `FrameError::DrmError(DrmError::DeviceInactive)` → `Inactive`。
  - `FrameError::DrmError(DrmError::Access(a))` で `lost_master(&a.source)` → `NotMaster`。
  - `FrameError::DrmError(DrmError::TestFailed(_))` で面の fd がもうマスターでない(`is_master`: AUTH_MAGIC(0) が EACCES / EPERM)→ `NotMaster`、マスターのまま → `Kms`。
    - Smithay は modeset の前の ALLOW_MODESET TEST_ONLY の commit の失敗を errno なしの `TestFailed` にし、WARN「New screen configuration invalid!:」を出す(`SU/src/backend/drm/surface/atomic.rs:804-811`)。
    - マスターを問うのは `TestFailed` のときだけ。`frame_error` と `drm_error` は、問いを関数(`still_master`)で受け取る。各呼び出しは面の fd の `is_master` を渡す。
    - AUTH_MAGIC は DRM_MASTER の ioctl で、ほかの client には EACCES(`L/drivers/gpu/drm/drm_ioctl.c:603-606, 639`)。マスターには token 0 が EINVAL(token は 1 から。`L/drivers/gpu/drm/drm_auth.c:101-102, 122-128`)で、何も変わらない。
  - それ以外 → `Kms`。
  - `AccessError` は crate の外で作れない。そのため単体テストは、`lost_master` を `io::Error` で、`is_master` を pipe(ENOTTY は拒否でないのでマスター扱い)で試す。`TestFailed` の写しは、マスターかを入力にして試す。
- `queue`: `let modeset = compositor.surface().commit_pending()` を読んでから `queue_frame(())`(`:2441`)を呼ぶ。
- `flipped`: `frame_submitted()` が `Some(())` か `None` か(`:2618-2628`)。
- `forget_contents`: `reset_buffer_ages()`。
- `resume`: `reset_state()`(`:2534-2538`)。エラーは `drm_error` で写す。
- `follows`: `mode_source == *output`。

**`present` の手順**
1. フリップを待っていれば、何もせずに `Kms(FlipPending)` を返し、ERROR を出す。ペーシングの約束が破られたことを示す守りである。
2. `chain.draw` を呼ぶ。エラーは次のように写す。
   - `Render` → `PresentError::Render`。
   - `Exhausted` → `SwapchainExhausted`。
   - `Inactive`、`NotMaster`、`Kms` → `PresentError::Kms(Box<ScanoutError>)`。
3. `!changed` なら `Skipped`。
4. `needs_sync` で、しかも `sync` が fence を持ち未完了なら、KMS が fence を受け付けない。
   - `fencing = Unsupported` にし、ERROR を出す。
   - `forget_contents` してから `NonExportableRenderFence` を返す。app は終了コード 4 にする。
   - 描いた slot の中身は変わったが submit していないので、age を捨てる必要がある。
5. 点を取る。
   - `point = R::completion_point(&sync)`。
   - None(fence のないフレーム)なら、`forget_contents` して `PresentError::Render("a frame without a GPU point")` を返す。
   - Render なので OutputRenderState が無効化し、次のフレームを全面で描き直す。
6. fence の状態を分ける。**VkFence の None の扱いで、段階 4 の完了条件にする**。
   - `sync.is_reached()` なら `Signaled`。
   - そうでなければ `sync.export()` を 1 回試す。
     - `Some(fd)`: すぐに閉じて `Pending`。
     - None で、改めて見て完了していれば `Signaled`。
     - None で、まだ未完了なら `Implicit`。dup の失敗(EMFILE など)である。
       - WARN「IN_FENCE_FD is -1; the display waits for the frame's implicit write fence」を出す。
       - queue は続ける。守りは 1.3 の暗黙の WRITE fence。
   - この確かめと、Smithay が commit のときに行う dup の間にも、失敗はありうる。その場合も同じ暗黙の fence が守る。
7. `chain.queue()` を呼ぶ。失敗したら `forget_contents` し、2 と同じ写像でエラーを返す。
8. `pending = last = Some(QueuedFrame { point, in_fence, modeset })` にする。`fencing` が Unknown なら Supported にする。`Submitted { point }` を返す。

**その他の操作**
- `flipped`
  - `chain.flipped()` が true なら、`pending.take()` を返す。
  - false(古い vblank)なら None を返し、DEBUG を出す。
- `resume`
  - `chain.resume()` を呼ぶ。
  - `pending` が残っていれば、WARN を出してそのイベントを待つ。
  - 自分で片付けると、遅れて届いたイベントが次のフレームを早く片付け、スキャンアウト中の slot を再利用しうる(`mod.rs:2618-2628`)。
- `reset_buffer_ages` → `chain.forget_contents()`。
- `follows` → `chain.follows(output)`。

#### 2.4 app::stop と app::deadline(ネストから抜き出す)

どちらも、ネストと TTY の両方が使う概念である。`app::nested` のテストも一緒に移す。

```rust
// app/stop.rs — why and when a session stops, and how its end is reported
pub(crate) enum Stop { Requested, HostLost, PresentFailed, Fatal(LaunchError) }
/// The stop reason (the first one wins), the stop triggers (SIGINT, SIGTERM, SIGHUP; --exit-after;
/// --exit-after-frames; --exit-when-clients-exit) and the exit report.
pub(crate) struct SessionStop { /* stop, frames, exit_after_frames, exit_when_clients_exit, signal: LoopSignal */ }
impl SessionStop {
    pub(crate) fn new(cfg: &LaunchConfig, signal: LoopSignal) -> Self;
    pub(crate) fn stop(&mut self, why: Stop);
    pub(crate) fn is_stopping(&self) -> bool;
    pub(crate) fn frame_submitted(&mut self);
    pub(crate) fn after_iteration(&mut self, clients_are_gone: bool);
    /// The signal source (SIGCHLD calls `reap`) and the --exit-after timer.
    pub(crate) fn insert_sources<D: 'static>(handle: &LoopHandle<'static, D>, signals: Signals, exit_after: Option<Duration>,
                                            of: fn(&mut D) -> &mut SessionStop, reap: fn(&mut D)) -> Result<(), LaunchError>;
    /// Logs the failed checks and the summary line, and returns how kokewm ends.
    pub(crate) fn conclude(stop: Option<Stop>, checks: &ExitChecks, census_check: bool, validation: ValidationMode) -> Result<ExitStatus, LaunchError>;
}
pub(crate) fn exit_status(stop: Option<Stop>, failed: FailedChecks) -> Result<ExitStatus, LaunchError>;

// app/deadline.rs
/// One event-loop timer kept at the latest requested deadline (none or one).
pub(crate) struct DeadlineTimer<D> { /* handle, armed: Option<(RegistrationToken, MonoTime)>, fire: fn(&mut D) */ }
impl<D: 'static> DeadlineTimer<D> {
    pub(crate) fn new(handle: LoopHandle<'static, D>, fire: fn(&mut D)) -> Self;
    pub(crate) fn set(&mut self, deadline: Option<MonoTime>, now: MonoTime) -> Result<(), calloop::Error>;
    pub(crate) fn fired(&mut self);
}
```

**付随する変更**
- `app::run` の Signals に SIGHUP を足す。どちらのバックエンドでも正常な停止になる。VT3 のログインが切れても、正常な終了の経路(出力を捨て、装置を pause し、seat を閉じる)を通るようにするため。
- `ExitChecks` に `clients_terminated: usize` を足す。`ClientLauncher::terminate_all` が送った数を返す。
- **終了の要約**: INFO を 1 行出す。
  - 例: `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=4`
  - `gpu` は idle、timed_out、failed のどれか。`census` は ok、failed、unchecked のどれか。
- `app::nested` は `SessionStop` と `DeadlineTimer` を使うように変える。振る舞いは変えない。

#### 2.5 app::tty

```rust
pub(crate) type TtyOutput<C> = OutputRenderState<OutputScene, DrmPresenter<C>>;
/// The loop data of the TTY mode.
pub(crate) struct TtyApp<C: ScanoutChain, K: KmsSession, V: VtSwitch> {
    runtime: Runtime,
    output: TtyOutput<C>,             // dropped by Runtime::exit's into_runtime (the DrmCompositor clears its CRTC if active)
    kms: PausedOnDrop<K>,             // KmsDevice, or testkit::fake_tty::FakeKms. Declared after `output`: dropped after it
    vt: V,                            // LibSeatSession, or testkit::fake_tty::FakeVt
    clock: VblankClock, limits: FlipLimits, render_wanted: bool,
    pacing: DeadlineTimer<Self>,
    roundtrip: Option<VtRoundtrip>, roundtrip_timer: DeadlineTimer<Self>,
    session: TtySession,              // active, resumes, activation retries, census at the pause (app/tty/session.rs, pure)
    session_timer: DeadlineTimer<Self>,   // activation retries and the census comparison after a resume
    stop: SessionStop,
    stats: Option<FrameLog>, frames_in_flight: FramesInFlight, realtime_vblanks: bool,
    handle: LoopHandle<'static, Self>,
}
/// OutputRenderState::try_new builds the chain from the state's own Output.
pub(crate) type ChainBuilder<C> = Box<dyn FnOnce(&Output) -> Result<C, ScanoutError>>;
pub(crate) struct TtyParts<C, K: KmsSession, V> {
    pub(crate) vk: VkRenderer, pub(crate) census: Census,
    pub(crate) output: Output, pub(crate) frame: OutputFrame,
    pub(crate) chain: ChainBuilder<C>,
    pub(crate) kms: PausedOnDrop<K>,  // paused if the start fails, as when the mode ends
    pub(crate) vt: V, pub(crate) limits: FlipLimits,
}
impl<C: ScanoutChain + 'static, K: KmsSession + 'static, V: VtSwitch + 'static> TtyApp<C, K, V> {
    pub(crate) fn start(cfg: &LaunchConfig, parts: TtyParts<C, K, V>, handle: LoopHandle<'static, Self>, signal: LoopSignal) -> Result<Self, LaunchError>;
    pub(crate) fn on_vblank(&mut self, meta: Option<DrmEventMetadata>);
    pub(crate) fn on_drm_error(&mut self, e: DrmError);
    pub(crate) fn on_session(&mut self, event: SessionEvent);
    /// retire, sweep_caches, retire, then the census: the pause's snapshot and the comparison after the resume.
    fn settled_census(&mut self) -> CensusSnapshot;
    fn after_iteration(&mut self);
    fn render(&mut self);
    /// The stop's sources, then `target_sources` (the seat's and the DRM device's), listen, serve; a failure in any
    /// of them ends the session through `exit` as well.
    fn run_session(self, event_loop: &mut EventLoop<'static, Self>, cfg: &LaunchConfig, signals: Signals,
                   target_sources: impl FnOnce(&LoopHandle<'static, Self>) -> Result<(), LaunchError>) -> Result<ExitStatus, LaunchError>;
    fn exit(self, event_loop: &mut EventLoop<'static, Self>, census_check: bool, validation: ValidationMode) -> Result<ExitStatus, LaunchError>;
}
/// The KMS device from its opening to the end of the mode: paused when dropped, unless it is paused already.
pub(crate) struct PausedOnDrop<K: KmsSession> { kms: K, paused: bool }
impl<K: KmsSession> PausedOnDrop<K> { pub(crate) fn new(kms: K) -> Self; }
impl<K: KmsSession> KmsSession for PausedOnDrop<K> { /* pause once; activate and reset re-arm it, also when they fail */ }
impl<K: KmsSession> Deref for PausedOnDrop<K> { type Target = K; }   // and DerefMut
impl<K: KmsSession> Drop for PausedOnDrop<K> { /* self.pause() */ }
pub(crate) fn run(cfg: LaunchConfig, signals: Signals) -> Result<ExitStatus, LaunchError>;

// app/tty/roundtrip.rs — 純粋
pub(crate) enum RoundtripStep { SwitchAt(MonoTime), StopAt(MonoTime), Nothing }
pub(crate) enum RoundtripAction { SwitchTo(u32), Stop }
pub(crate) struct VtRoundtrip { /* vt, after, activations, due */ }
impl VtRoundtrip {
    pub(crate) const SWITCHES: u32 = 3;
    pub(crate) fn new(vt: u32, after: Duration) -> Self;
    pub(crate) fn on_active(&mut self, now: MonoTime) -> RoundtripStep;   // the 4th activation and later: StopAt(now + after)
    pub(crate) fn on_pause(&mut self);
    pub(crate) fn on_timer(&mut self, now: MonoTime) -> Option<RoundtripAction>;   // what is due, once
}
```

**`PausedOnDrop`**(CP4。`--tty-check` の `CheckedDevice` に代わった)
- `KmsDevice::open` の直後から、モードの終わりまで KMS 装置を持つ。
- drop で装置を pause する。ただし、もう pause していれば何もしない。
- `activate` と `reset` は、失敗しても次の pause と drop を効かせ直す(失敗しても装置が active のまま残りうるため)。
- 理由: Smithay は active のまま落とされた装置で、開いたときに記録した全状態を commit し、カーネルが必ず断る(ERROR「Failed to restore previous state」。1.3)。
- 正常な終了では、`exit` の明示の pause が残る。`PausedOnDrop` はそれを 1 回にする。出力(その面)を先に捨てるので、CRTC は pause の前に切れる。

`OutputRenderState::try_new(output, frame, scene, |&Output| -> Result<P, E>) -> Result<Self, E>` は、統合担当が足す継ぎ目である。
- 提示部を、描画状態自身の Output から作る。CT-5 を構築の時点で保つ。
- `KmsScanout::new` は TEST_ONLY をするので、失敗しうる。

**`run` の順序**(Signals は `app::run` が最初に作る。`KC/app/entry.rs:77-83`)
1. `open_seat(&MonotonicClock)` を呼ぶ。5 秒で active にならなければ `TtyError::SeatInactive` で終わる。
2. GPU を開く。
   - `render_nodes("/dev/dri")` の最初(renderD128)で `GpuDevice::open` し、`info().primary_node` を得る。
   - primary ノードがなければ `NoDisplayGpu`。
   - validation はネストと同じ。off なら Off、on と fatal なら CoreAndSync。
3. `VkRenderer::new(Renderer::new(&gpu), cfg.modifiers)` を作る。
4. `KmsDevice::open(&mut session, node_path(primary), AllOff か、--tty-check なら Unchanged)` で、DRM の notifier も得る。
   - 装置はすぐ `PausedOnDrop` に入れる。この後の起動の失敗(`choose_output`、`fencing_supported`、`create_surface`、`reset_color`、`TtyApp::start`(チェーンの TEST_ONLY など)、`--tty-check` の各手順)は、装置を drop で pause する。Smithay の ERROR「Failed to restore previous state」は出ない。
   - open の中で失敗しうる手順は、どれも `DrmDevice::new` が AllOff の reset を commit する前にある(2.2)。
   - 既知の限界(CP4 の前から変わらない): モードが始まる前の起動の失敗では、`run` か `check_scanout` が返るときに `Signals` が落ちる。保留の信号があれば、既定の動作で kokewm を終わらせ(装置は先に pause 済み)、起動のエラーが記録されないことがある。
5. 出力を選ぶ。
   - `choose_output(kms.connectors(), cfg.connector)` を呼ぶ。
   - INFO に出すもの: コネクタごとの事実、選んだもの、CRTC がもとの CRTC か、切ったもの、`fencing_supported`。
6. 面と色を用意する。
   - `create_surface` を呼ぶ。
   - `AllOff` なら `reset_color` も呼ぶ。
7. Output を作る。
   - 名前はコネクタ名。make は "Unknown"、model はコネクタ名、大きさはコネクタの mm。
   - `change_current_state(Some(Mode::from(drm_mode)), ..)` で refresh を書く。
   - `OutputFrame::new((0,0), mode_px, cfg.tty_scale, Normal)`。スケールはハードコードしない(ユーザーの決定: 固定するのは試験だけ)。`--tty-scale` で決め、既定は 1。
8. **`--tty-check`** なら、ここで終える(`check_scanout`)。
   - Display、State、Runtime とシーンを作る。listen はせず、クライアントも起動しない。
   - `KmsScanout::new` を呼ぶ。GBM が BO を確保し、ALLOW_MODESET 付きの TEST_ONLY を 1 回する。
   - 1 枚の黒いフレームを `render_frame` で描く。queue はしない。実際の BO の修飾子を INFO に出す。
   - 面を持つもの(チェーン)を捨てる前に、`kms.pause()` で装置を inactive にする。そうすると、面の Drop の CRTC の切断も、装置の Drop の書き戻しも走らない。途中の手順が失敗しても、`PausedOnDrop` が drop で pause する。
   - 例外: TEST_ONLY の commit が失敗すると、Smithay は `DrmCompositor::new` の中で active のまま面を落とすので、seat が閉じるまで CRTC が切れうる(14)。
   - その後、信号の源をループに入れ、`Runtime::exit` と `SessionStop::conclude` で終わる(11)。描画の失敗は `Stop::Fatal`。
   - 終了コードは、検査がきれいなら 0。画面は一度も変わらない。
9. `TtyApp::start` を呼ぶ。
   - display と State を作る。
   - `advertise_dmabuf(vk.main_device(), &vk.dmabuf_formats())`。
   - `output.create_global`、`create_output_scene` を呼ぶ。
   - `OutputRenderState::try_new(.., |o| KmsScanout::new(o, surface, gbm, formats, cursor).map(DrmPresenter::new))` で出力を作る。
   - `state.set_output`、`Runtime::new`、display のソース、maintain のタイマ、stats を用意する。
   - VT 往復のタイマを張り、全面の damage で最初の描画を求める。
   - 失敗すれば、`TtyParts` の `PausedOnDrop` が装置を pause する。
10. `TtyApp::run_session` で、ループの源を次の順に入れる。DRM と seat のトークンは `run` が持つ。
    1. `SessionStop` の源(信号と `--exit-after`)。`run_session` の中で最初に入れる(ほかの源、listen、serve より前)ので、それより前に来た信号も、`Signals` を落としたときの既定の動作でなく、終了の dispatch が扱う。
    2. seat の notifier → `on_session`。
    3. DRM の notifier: `VBlank(crtc)`(自分の CRTC だけ)→ `on_vblank`、`Error` → `on_drm_error`。
    - 2 と 3 は、`run` が渡すクロージャ(`target_sources`)が入れる。seat を先に入れるので、DRM の源を入れられなくても、seat は終了の後で閉じる。
11. listen(INFO `listening socket=`)→ `KOKEWM_READY socket=` → `--run` の起動 → ループが待つ前の 1 回の `after_iteration` で全面を描く(最初の commit が modeset になる)→ ループ。
    - 10 と 11 のどこで失敗しても、ERROR「the session failed」を出して `Stop::Fatal`(終了コード 1)にし、12 の同じ終了を通る(装置は pause する)。
12. 終わったら `exit` を通す(`Runtime::exit` の後で `SessionStop::conclude`)。
13. **後片付けの順**
    - 出力は `into_runtime` で捨てる。active なら CRTC を切る。
    - KMS 装置を明示の `pause` で pause してから、`into_runtime` で捨てる(G4a の統合レビュー。Smithay の書き戻しは必ず EINVAL で失敗するので、試みない。1.3 の訂正)。`PausedOnDrop` なので、drop でもう一度 pause することはない。
    - 終了の検査。
    - DRM の notifier を除く。`Arc<DrmDeviceInternal>` の最後が落ち、fd が閉じる。
    - seat の notifier を除く。seat が閉じ、logind が VT3 をテキストに戻し、fbcon がすべての出力にコンソールを戻す。
    - ループを捨てる。

**vblank**
- `EventMetadata.time` が `DrmEventTime::Monotonic(d)` なら、`t = MonoTime::from_since_origin(d)`。
- `Realtime` なら WARN を 1 回出し、`runtime.now()` を使う。
- `presenter.flipped()` が `Some(q)` のとき
  - `gpu_done = runtime.completed() >= q.point` を求める。
    - false ならフリップが GPU の完了より前に起きたことの証明になるので、ERROR を出す。
    - true は証明にならない。フリップと、このイベントを処理するまでの間に、GPU が終えたかもしれないため。
  - stats の行を書く(`FrameLog::vblank(t, seq, work, gpu_done)`)。
  - `clock.on_vblank(now)` の決定を実行する。`send_client_frames` なら `state.send_frame_callbacks(now)`。
  - resume の後の最初のフリップなら、2 秒後に台帳の比較を予約する。
- `presenter.flipped()` が None なら、DEBUG を出すだけにする。
- 止まりかけなら、`flipped()` だけを呼ぶ。描かず、callback も送らない。

**セッション**
- `PauseSession`
  - `kms.pause()` を呼び、`settled_census` で台帳の写しを取る(下の「台帳の比較」)。
  - `active = false` にし、INFO `session paused n=K` を出す。
  - `roundtrip.on_pause()` を呼び、VT 往復のタイマを外す。止まりかけでなければ `clock.on_pause()` の決定を実行する。
- `ActivateSession`
  - active の間に来た 2 回目の activate は何もしない(DEBUG)。
  1. `kms.activate()` を呼ぶ。失敗した activate の後は、次の pause か成功まで `kms.reset()` で行う(14)。
     - 失敗したら WARN を出し、100 ms、200 ms、400 ms の後に `kms.reset()` で再試行する。
     - 3 回とも失敗したら `Stop::Fatal`。
  2. `presenter.resume()` を呼ぶ。失敗したら `Stop::Fatal`。
  3. `invalidate_render_state(SessionResumed)` を呼ぶ。
  4. `clock.on_resume(now, presenter.flip_pending())` の決定を実行する。
  5. `roundtrip.on_active(now)` でタイマを張るか、止まる時刻を張る。
  6. INFO `session activated n=K` を出す。
- 止まりかけの `on_session`: 装置の pause と activate だけを行う。描かず、タイマも張らない。
- **台帳の比較**
  - resume の後の最初のフリップから 2 秒後に行う。
  - pause の写しも、比べる今の値も、`TtyApp::settled_census` で同じように取る: `retire`、キャッシュの掃除(`sweep_caches`)、もう一度 `retire`(掃除で放したものを、GPU が済んでいれば壊す)。
  - 比べるキーは 2 組(`app::selfcheck::changes_across_pause`)。
    - `STABLE_ACROSS_PAUSE`: `clients`、`surfaces`、`toplevels`、`gpu.image.{shm,imported_dmabuf,scene}`、`vk_smithay.{dmabuf_cache,surface_textures}`。数か bytes が違えば、増えても減っても変化。
    - `SCANOUT_ACROSS_PAUSE`: `gpu.image.foreign_target`、`vk_smithay.target_cache`(描画先として import したスキャンアウトのバッファ)。数か bytes が増えたときだけ変化(漏れは増えて見える)。
    - 分けた理由(CP4): resume の後の全面の描き直し(`DrmCompositor::reset_buffer_ages`)は Smithay の `Swapchain::reset_buffer_ages` を通り、取り戻せない slot(画面のもの)を置き換えうる。次のフリップでその BO と import が放され、数が減りうる。
  - 揺れるので比べないもの: `app.client_buffers_in_flight`、`app.pending_dmabuf_imports`、`app.fence_waits`、fd の数。
  - INFO `census after resume n=K changes=[..]` を出す。
- VT 往復のタイマ: active で止まりかけでなければ、期限の来たものを 1 回だけ行う。
  - 切り替えなら、INFO `switching to VT vt= n=` を出してから `vt.switch_vt(vt)` を呼ぶ。失敗は WARN `the VT switch failed` で、次の activate まで切り替えを求め直さない。
  - 4 回目以後の activate の後なら、INFO `the VT round trips are done` を出して `Stop::Requested` にする。

**描画の結果**(ネストの `present_failed` と同じ骨組み)
- Submitted
  - `hold_until(point, client_buffers)`、`stop.frame_submitted()`、`clock.after_present(Queued)`。
  - stats の行は vblank を待つ。`t_commit` は present が返った時刻で、modeset のフレームには `modeset=1` を付ける。
- Skipped: `flush_uploads` と `after_present(Unchanged)`。
- エラーは、まず `hold_point(runtime.last_submitted())` で保持してから、種類ごとに扱う。
  - `SwapchainExhausted`: ERROR を出し、すぐ `Stop::PresentFailed`(4)。フリップは 1 つずつなので、正常なら起きない。
  - `NonExportableRenderFence`: ERROR `needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD` を出し、すぐ PresentFailed(4)。
  - `Kms` で `refused_for_session`: INFO を出し、`after_present(Failed)`。数は pause で 0 に戻る。
  - その他の `Kms`: WARN を出し、`after_present(Failed)`。
  - `Render`: デバイスを確かめてから(M-DEVICE-LOST)、WARN を出して `after_present(Failed)`。
  - `Host`、`Undelivered`、`Allocate`: TTY では起きない。ERROR を出して PresentFailed。
  - 連続して 8 回を超えて失敗したら PresentFailed。
- フリップの見張り
  - `Late` なら WARN `flip pending for 1 s` を出す。
  - `Lost` なら ERROR `a flip did not complete within 12 s` を出し、PresentFailed(4)。
- `DrmEvent::Error`
  - `WouldBlock` と `Interrupted` は DEBUG を出して続ける。
  - それ以外は ERROR を出して `Stop::Fatal`(1)。
- デバイスロストは `Stop::Fatal`(1)。

#### 2.6 統計、ログ、終了の要約

**stats**(`KC/app/stats.rs`)
- `FrameStats` に次の欄を足す。
  - `vblank_seq: Option<u32>`
  - `in_fence: Option<InFence>`(`pending`、`signaled`、`implicit`)
  - `modeset: Option<bool>`(true のときだけ書く)
  - `gpu_done: Option<bool>`
- `FrameReport` に `in_fence` と `modeset` を足す。
- `FrameLog::vblank(t, seq, work, gpu_done)` を足す。待っている行に `t_frame_done`、`vblank_seq`、`work_at_done`、`gpu_done` を入れて書く。
- TTY の行の例: `seq=12 t_render=… t_commit=… t_frame_done=… outcome=submitted work_at_done=1 in_flight=1 vblank_seq=123456 in_fence=pending gpu_done=1 wakeups=3`
- `t_frame_done` と `vblank_seq` のない submitted の行は、フリップのイベントが来なかった(終了の直前など)という意味になる。
- `vblank_seq` は VT の往復で跳ぶ。S3a で分かったこと: kokeWM の CRTC が切れている間は数は進まない(実行の間の 7–17 秒で約 125 ms 分しか進まなかった)。往復で跳ぶのは、その間に Wayfire が CRTC 151 を 144 Hz で動かすため。resume の後の最初のフリップは、取りこぼしに数えない。

**ログ**(`tty-run.sh` の既定は `KOKEWM_LOG='info,kokewm_core::app::tty=debug,kokewm_core::output::drm=debug,kokewm_core::backend::tty=debug'`)(段階 4 の間に `smithay::backend::session=debug`、CP5 の候補 2 で `smithay::wayland::shm=debug` を足した)

| 水準 | 内容 |
|---|---|
| INFO | `kokewm starting build=<id>`(bin。`option_env!("KOKEWM_BUILD_ID")`)、`seat active seat= waited_ms=`、`gpu render= primary=`、`kms opened path= start=all_off\|unchanged`、コネクタごとの `connector name= id= connected= current_crtc= modes=`、`output chosen name=DP-2 mode=3840x2160@60000 crtc=151 crtc_was_current=true left_off=[HDMI-A-2, DP-4]`、`fencing supported=`、`color reset colorspace= hdr_metadata= gamma_lut= degamma_lut= ctm= broadcast_rgb= max_bpc=`、`scanout buffer fourcc= modifier= candidates=[..]`(最初のフレーム)、`session paused n=`、`session activated n=`、`switching to VT vt= n=`、`census after resume n= changes=[]`、`KMS refused a frame while the session goes away`、終了の要約 |
| DEBUG | `stale vblank`、`kms state reset`、`the session is active already`(active の間の 2 回目の activate) |
| TRACE | queue と vblank のフレームごとの行(stats で足りるので、既定では出さない) |
| WARN | `IN_FENCE_FD is -1; the display waits for the frame's implicit write fence`、KMS の失敗と再試行、`presenting a frame failed; retrying`(描画の失敗)、`flip pending for 1 s`、`a flip queued before the pause is still pending`、activate の再試行、`the VT switch failed`、`vblank timestamps are not monotonic` |
| ERROR | `needs_sync …`、枯渇、`presenting keeps failing`(連続の失敗が 8 回を超えた)、`a flip did not complete within 12 s`、`flipped before the GPU finished the frame`、`DrmEvent::Error`、activate をあきらめたこと、`the output cannot be resumed`(resume の失敗。終了コード 1)、`present while a flip is pending`、`a present failed in a way the TTY does not know`、`the session failed`(`run_session` の源、listen、serve の失敗) |

**予期する WARN と ERROR の許可リスト**(`tty_report` の `allowlist` とスクリプトの要約が使う。項目ごとに理由を書く。これ以外は 0 件を求める)

| target | 水準 | 文 | 理由 |
|---|---|---|---|
| `smithay::backend::drm::device::fd` | WARN | Unable to become drm master, assuming unprivileged mode | logind がマスターにした fd(1.3)。起動時に 1 回。すべての実行で許す |
| `smithay::backend::drm::surface::atomic` | WARN | Failed to destroy old mode property blob: No such file or directory (os error 2) | 切れた CRTC からの modeset(開始と resume のたび)。Smithay は mode のないときに読んだ blob の ID 0 を消そうとする(G4a の統合レビュー。14)。すべての実行で許す |
| `calloop`(とその下のモジュール) | WARN | Received an event for non-existent source | 事象を持つ源を、同じ dispatch の中で消したとき(fd の callback が期限の来た `DeadlineTimer` を置き換える、`FenceWait` の出発と fence が同じ回に来る。CP3 の weston-simple-dmabuf-feedback の 2 行もおそらくこれ)。事象は捨てられるだけなので、すべての実行で許す(G4a の統合レビュー。14) |
| `smithay::backend::drm::surface::atomic` | WARN | New screen configuration invalid!:(続く行に要求とエラー) | logind がマスターを落とした後、pause が届く前の modeset(`commit_pending` のフレーム)で、その前の TEST_ONLY の commit を KMS が EACCES で断った(CP4 のレビュー)。kokewm_core の INFO 以上の次の行がそのフレームのセッションのための拒否(INFO「KMS refused a frame while the session goes away」)で、その拒否の後に、次の activate より前に pause(`session paused`)が続くときだけ許す(`session::before_a_refusal_for_the_session`)。マスターのままの失敗(EINVAL など)では kokewm が WARN「KMS refused a frame; retrying」を出すので、この WARN もその WARN も許可リストの外になる。`tty-run.sh` の要約は簡略に、ログにその拒否と `session paused` が共にあれば許す |

#### 2.7 CLI

- `--tty-vt-roundtrip VT:AFTER` の意味を改める。解析は変えない。
  - active になってから AFTER の後に VT へ切り替える。activate のたびに張り直す。
  - 最大 3 回。3 回目に戻ってから AFTER の後に止まる。
- `--tty-scale SCALE` を足す(TTY だけ。値は `--nested-scale` と同じく 1/120 の倍数。既定は 1)。ユーザーの決定(2026-09-30): スケールを 1 に固定するのは試験だけで、製品では変えられるようにする。S3 は、ユーザーのデスクトップと同じ 1.5 でも動かす(下の S3 の手順)。出力の変化の経路(`OutputRenderState::reconfigure`、`State::output_changed`)は段階 3 のものを使うので、実行中の変更は M2 の出力の管理で足せる。
- `--tty-check` を足す(TTY だけ)。
  - seat、GPU、KMS、出力の選択、スキャンアウトの形式(TEST_ONLY と 1 枚の描画)を確かめる。
  - 画面を変えずに、終了コード 0 で終える。listen せず、クライアントも起動しない。
  - `--exit-after` は今までどおり必須。
- `BackendConfig::Tty` の expect を外す。`USAGE` を改める。

### 3. scripts/tty-run.sh

使い方: `scripts/tty-run.sh [--dry-run] <scenario>...`。ユーザーが VT3 で実行する。

**前の検査**(満たさなければ、理由を出して止まる)
- 端末とセッション
  - `tty` が `/dev/tty[0-9]*` で、`XDG_SESSION_TYPE=tty`。
  - `WAYLAND_DISPLAY`、`DISPLAY`、`SSH_CONNECTION` がない。
- `kokewm` と `hdr-probe` が動いていない(`pgrep -x`)。
- VT
  - `loginctl` で、wayland のセッションの VTNr(2)を得る。
  - 往復の行き先はその VT。VT4 の案にするなら、セッションのない VT。
  - どちらも `$XDG_VTNR` と違わなければならない。
- 対象のビルド
  - `target/tty-subject/debug/kokewm` がある。
  - `target/tty-subject/BUILD` の ID が、今のツリーから計算した ID と一致する。ID は `HEAD`、`git diff HEAD` の sha256、追跡していないファイルの一覧から作る。
  - 実行後、kokewm のログの `build=` もこの ID と比べる。

**毎回の手順**
- 実行のディレクトリ `target/tty-runs/<YYYYmmdd-HHMMSS>-<run>/` を作り(`<run>` は実行の名前。`pattern` は `pattern-linear` など 4 つの実行に、`s3a` と `s3` はそれぞれのシナリオの実行に展開する)、スクリプト自身をそこに写す。
- 始める前に出すもの
  - 何が起きるか。
  - 必ず終わる時刻(開始 + `--exit-after` + 45 秒。時計の時刻で)。
  - 抜け方(8.0)。
  - 出したら Enter を待つ。
- 開始の記録
  - `cmd.txt`、`env.txt`。
  - 開始の時計の時刻と `/proc/uptime`。
  - 状態の写し(`state-before.txt`): `/sys/class/tty/tty0/active` と `/sys/class/drm/card*-*/{status,enabled}` を読む。
  - drm_info は VT3 で実行しない。マスターのいない primary ノードを開くとマスターになり、コネクタの強制のプローブが走るため(1.3)。
  - セッションの写し(`session-before.txt`): `/run/user/<uid>/doc` と `gvfs` のマウント(`findmnt --mountpoint` で 1 つずつ)と、`xdg-desktop-portal` と `gvfsd` のプロセスの数(実行ファイルで数える)。
- DRM の uevent の記録
  - 実行の直前に、カーネルの DRM の uevent の記録を始める(`stdbuf -oL udevadm monitor --kernel --subsystem-match=drm --property` を行ごとに `hotplug.log` へ)。netlink を読むだけで、権限も装置を開くことも要らない。
  - 記録は、終わった後に状態が落ち着くまで続ける(下)。S3 で、flips600 の後の HDMI-A-2 の disconnected が HPD の揺れかを確かめられなかったため(17)。
  - 始まらなかった実行(`not-started.txt`)には `hotplug.log` がない。
- 専用のバスと実行時ディレクトリ
  - `<run>/rt` を mode 0700 で作り、kokewm の `XDG_RUNTIME_DIR` にする。
  - その中で、e2e の `BUS_CONFIG`(`crates/kokewm/tests/e2e/sway.rs:39-54`、サービスのディレクトリなし)を使って `dbus-daemon --config-file=<run>/rt/bus.conf --nofork` を起動する。
  - その `DBUS_SESSION_BUS_ADDRESS` を kokewm に渡す。
  - 理由: VT3 のログインは、ユーザーの本物の `/run/user/1000` と systemd のユーザーバスを持つ。そこで portal や gvfs が起動すると、Wayfire のセッションの `/run/user/1000/doc` と `gvfs` のマウントと衝突しうる。CP3 の事故(portal と gvfsd の起動、コアダンプ 6 つ)の再発を防ぐ。
- kokewm の起動
  - 環境: `env -u WAYLAND_DISPLAY -u DISPLAY -u WAYLAND_SOCKET XDG_RUNTIME_DIR=<run>/rt DBUS_SESSION_BUS_ADDRESS=unix:path=<run>/rt/bus VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json RUST_BACKTRACE=1 KOKEWM_LOG=…`
  - コマンド: `timeout --foreground --signal=TERM --kill-after=15s <exit_after+30>s target/tty-subject/debug/kokewm --backend tty --connector DP-2 --census-check --stats <run>/stats.log <シナリオの引数> </dev/null >stdout.log 2>kokewm.log`
  - `--foreground` を付けるので、kokewm は端末の前面のプロセスグループに残る。SysRq+R の後の Ctrl+C が kokewm に届く。
  - 終了コードは `rc=0; timeout … || rc=$?` で取る。`set -e` は使わない。
  - INT、TERM、HUP を trap し、ログの回収と `exit-code` の書き込みを続ける。
- 終わったとき
  - `kernel.log` を取る(`journalctl -k --since @<開始>`)。
  - `desktop.log` を取る(同じ時刻からのジャーナルの、logind と、Wayfire の DRM、seat、出力の行だけ)。
  - 状態の写しを、前と同じになるまで 0.5 秒ごとに取り直す(最長 15 秒。最初の写しが違えば、落ち着くまでの時間を付けて `state-after-first.txt` に残す)。
    - 関数は `settle_state`。待つ間は、VT にそう出す。
    - 理由: kokewm の終了の後、logind と fbcon がコンソールを戻す間に、モニタが HPD を揺らしうる(S3 の flips600: HDMI-A-2 の AV アンプが、終了の約 0.5 秒後の 1 回だけの写しで disconnected だった。17)。
    - 最後の写しを `state-after.txt` に書く。
    - `state-after-first.txt` の 1 行目は `settled after N.N s`(落ち着かなければ `not settled after N.N s`。最初の写しからの時間)。続けて最初の写しを置く。
    - 比べるのは写しの全体(`tty0 active` を含む)。落ち着かずに残った違いは、`tty_report` で不合格のまま。
  - uevent の記録を止める。
  - 専用のバスを止める。
  - 残ったクライアントを片付ける。kokewm.log の `started client pid=` のプロセスグループが残っていれば、TERM、次に KILL を送る。
  - セッションの写しをもう一度取り(`session-after.txt`)、`/run/user/<uid>` のマウントと portal、gvfsd の数が前と同じか確かめる。
  - `sync` する。
- 要約を出す
  - 終了コード、submitted の数、`in_fence` の内訳、`gpu_done=0` の数、`modeset` の数、vblank の最大の間隔。
  - 許可リストの外の WARN と ERROR の数、終了の要約の行、次にすること。
    - Smithay の「New screen configuration invalid!:」は、ログにセッションのための拒否(INFO「KMS refused a frame while the session goes away」)と `session paused` が共にあれば許す。判定を出す `tty_report` より簡略なので、roundtrip では要約の方が少なく数えうる(2.6)。
  - DRM の hotplug の数(`hotplug.log` の `HOTPLUG=1` の行。`DRM hotplug events during the run: N`)。
- 連続して実行するシナリオは、0 でない終了コードで止め、実行の間に 2 秒待つ。

**シナリオ**(`--exit-after` は必須。上限は 600 秒)

| 名前 | 引数 | 目的 |
|---|---|---|
| `check` | `--tty-check --exit-after 10s` | 画面を変えずに、配線と形式を確かめる |
| `smoke` | `--exit-after 20s --run 'weston-simple-shm'` | shm のアニメーション。毎 vblank でフリップし、kokeWM の fence だけの IN_FENCE を見る |
| `pattern` | 4 回: `--exit-after 25s --modifiers {linear,tiled,ccs,all} --run 'VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland'` | 修飾子ごとの表示エンジンの読み(目視と stats) |
| `flips600` | `--exit-after 60s --exit-when-clients-exit --run 'VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland --c 600'` | 600 フリップ |
| `clients` | `--exit-after 60s --run 'foot --config=/dev/null' --run 'GTK_A11Y=none gtk4-demo' --run 'VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland' --run weston-simple-dmabuf-feedback` | 4 つのクライアント(受け入れ 2) |
| `validation` | `clients` に `--validation fatal` を足す | 受け入れ 5 |
| `scale150` | `clients` の `--exit-after` を 30s にし、`--tty-scale 1.5` を足す | 分数のスケール(ユーザーの決定 6。デスクトップと同じ 1.5) |
| `roundtrip` | `--exit-after 300s --tty-vt-roundtrip 2:20s --run 'VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland'` | VT 往復 3 回。3 回目に戻ってから 20 秒で終わる |
| `hdr-probe` | `timeout --foreground --signal=TERM --kill-after=10s 75s target/scratch-hdr-probe/target/debug/hdr-probe --connector DP-2 --out <run>/hdr-probe.log` | TEST_ONLY だけ(4) |
| `hdr-probe-commit` | 上に `--commit` を足す | 実際の切り替えと目視(4) |
| `hdr-restore` | `hdr-probe --restore-sdr` | 非常時に、Colorspace と HDR のメタデータを既定に戻す |
| `s3a` | `check` → `smoke` → `pattern` | |
| `s3` | `flips600` → `clients` → `validation` → `scale150` → `roundtrip` → `hdr-probe` | `hdr-probe-commit` は、同意を明示するために別に打つ |

- `--dry-run` は何も起動せず、組み立てたコマンドと前の検査の結果を出す。
- エージェントは、`--dry-run s3a` と `--dry-run s3` の出力、`bash -n`、`shellcheck` で確かめてからユーザーに渡す。
- `hdr-probe-commit` の後は、drm.debug を戻すことを出す。ユーザーには読めないので、スクリプトからは確かめられない。
- ビルドはエージェントが事前に行う。VT3 ではビルドしない。
  - kokewm: `KOKEWM_BUILD_ID=<id> CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked -p kokewm` の後、`target/tty-subject/BUILD` を書く。
  - HDR プローブ: `CARGO_TARGET_DIR=target/scratch-hdr-probe/target cargo build --offline`。

### 4. HDR プローブのスクラッチ(`target/scratch-hdr-probe`)

**目的**: S3 の 2 つの問いに答えを残し、M1b の HDR の設計の入力にする。
- `Colorspace` と `HDR_OUTPUT_METADATA`(と `max bpc`)は、ALLOW_MODESET なしで TEST_ONLY を通るか。
- 実際に切り替えたときに暗転するか(目視)。

**作り**
- workspace の外の crate にする。`[workspace]` は空で、オフラインで作り、ライセンスは GPL-3.0-or-later。
- 依存は drm 0.14.1、drm-ffi 0.9.1、libseat 0.2.4。
  - drm: `DRM/src/control/mod.rs:769` の `atomic_commit`、`:537` の `create_property_blob`、`:667` の `create_dumb_buffer`、`:1521-1534` の `AtomicCommitFlags`。
  - libseat: `LIBSEAT/src/lib.rs:51` の `Seat::open`、`:120` の `open_device`、`:195` の `dispatch`。
- `hdr_output_metadata` の並びは wlroots と同じにする(`WLR/backend/drm/atomic.c:214-242`)。
  - metadata_type 0、eotf 2(ST 2084)。
  - 値: BT.2020 の原色、D65、最大 1000 cd/m²、最小 0.005 cd/m²、MaxCLL 1000、MaxFALL 400。

**手順**
1. seat と装置を開く。
   - libseat の seat を開き、active を最大 5 秒待つ。
   - `/dev/dri/card1` を `open_device` する。
   - すぐに `set_client_capability(UniversalPlanes, true)` と `(Atomic, true)` を行う。どちらかが失敗したら止める。
2. 出力を決める。
   - DP-2 と、その**今の CRTC** を探す。なければ、どのコネクタも使っていない possible な CRTC。
   - その CRTC の primary プレーンと、PREFERRED の mode を使う。
3. 始めの値を読んで、ログに書く。
   - Colorspace(enum の名前)、HDR_OUTPUT_METADATA(blob の中身)、max bpc、Broadcast RGB。
   - CRTC の GAMMA_LUT、DEGAMMA_LUT、CTM。
   - EDID の CTA 拡張の HDR の静的メタデータのブロック(対応する EOTF と最大輝度)。
4. dumb の XR24 LINEAR に試験画像を描く。
   - 中身: カラーバー、10% 刻みのグレー、手順の番号の大きな数字。
   - **値は最大 148/255 にする**。HDR にすると PQ として読まれるので、この値で約 203 cd/m² になる。全白(255)にするとパネルの最大輝度まで光るため。
5. 基準の commit を行う(ブロック、ALLOW_MODESET)。
   - 設定: ACTIVE、MODE_ID、コネクタの CRTC_ID、プレーンの FB / CRTC / SRC / DST、Colorspace Default、メタデータ 0、max bpc は始めの値。
   - 失敗したら止める。この commit が通らない限り、TEST の結果は解釈しない。
6. ALLOW_MODESET なしの TEST_ONLY を 5 通り行い、それぞれ成功か errno を記録する。
   - (a) max bpc = 10
   - (b) Colorspace = BT2020_RGB(値は enum から名前で引く)
   - (c) メタデータの blob
   - (d) b + c
   - (e) a + b + c
7. 同じ 5 通りを、ALLOW_MODESET 付きの TEST_ONLY で行う。
8. `--commit` のときだけ
   - (e) を、TEST が必要とした最小のフラグに `NONBLOCK | PAGE_FLIP_EVENT` を足して commit する。
   - ioctl の時間と、フリップのイベントまでの時間を別々に記録する。
   - 画像の番号を 2 にして、8 秒表示する。
   - 次に、始めの値に同じフラグで戻し、番号 3 を 3 秒表示する。
9. **どの道でも、終わる前に SDR に戻す**。
   - 通る道: 正常の終わり、SIGINT、SIGTERM、SIGHUP(フラグで受ける)、Drop のガード、panic のフック。
   - どれも、始めの値(Colorspace、blob、max bpc)をブロックする commit で書き、読み直してログに書く。
   - 全体の上限は 60 秒で、プローブ自身が守る。スクリプトの `timeout` はその外側の守り。
   - fbcon の復元は connector の状態を複製するだけなので、HDR のプロパティを戻さない。そのため、この戻しが本当の保証になる。
10. blob、dumb buffer、fb を捨て、装置と seat を閉じる。logind が VT3 をテキストに戻し、fbcon が描き直す。Wayfire が card1 を開いたままなので、最後の close ではない。

**モード**
- `--restore-sdr`: 1–2 の後、Colorspace を Default に、メタデータを 0 にする commit だけを行う(非常時用)。
- `--dry-run`(エージェント用)
  - seat を使わず、`/dev/dri/card1` を読むだけで開き、client cap を設定する。client cap にマスターは要らない。
  - 2–3 を行い、組み立てた要求を出す。blob は作らない。
  - 守り: `/sys/class/tty/tty0/active` が `tty2` でなければ開かない。開いた後に `authenticate_auth_token(0)` が EACCES でなければ(マスターかもしれない)、すぐ閉じて失敗にする。

**触るもの**: DP-2 の CRTC、コネクタ、primary プレーンだけ。他の出力には触らない。

**見込み**: i915 は、HDR のメタデータの変化を modeset として扱い、fastset で済ませられるときにそれを戻す可能性がある。これを確かめるのはプローブで、drm.debug(0x14)のログがあれば fastset かどうかを見分けられる。

### 5. テスト

どの担当も、テストを先に書く(TDD)。名前を挙げたテストが CP4 の条件になる。

#### 5.1 純粋(`scripts/check.sh`)

- `backend::tty::output_choice`
  - `named_connector_is_chosen_when_connected`
  - `a_named_connector_that_is_not_connected_lists_the_connected_ones`
  - `unknown_connector_lists_the_known_ones`
  - `default_is_the_first_connected_in_resource_order`(この機械の表: DP-2 = 521、HDMI-A-2 = 544、DP-4 = 548 と、DP-2 の mode の一覧)
  - `preferred_mode_then_largest_area_then_highest_refresh`
  - `crtc_prefers_the_current_one_then_one_no_connector_uses`
  - `no_mode_or_no_crtc_is_an_error`
  - `connector_names_follow_the_kernel`(DP-2、HDMI-A-2、eDP-1、Virtual-1)
  - `mode_facts_refresh_matches_smithay_output_mode`
- `backend::tty::node`: `render_nodes_are_sorted_by_minor_and_ignore_cards`
- `backend::tty::pacing`
  - `renders_on_damage_when_idle`
  - `never_renders_while_a_flip_is_pending`
  - `vblank_answers_frame_callbacks_and_renders_pending_damage`
  - `callbacks_without_damage_are_answered_after_one_refresh`
  - `an_unchanged_frame_answers_callbacks_after_one_refresh`
  - `failures_back_off_from_16ms_doubling_to_1s`
  - `pause_and_resume_reset_the_failures`
  - `pause_stops_everything_and_resume_renders_in_full`
  - `resume_with_a_pending_flip_waits_for_it`
  - `a_pending_flip_is_late_after_1s_and_lost_after_12s`
  - proptest の不変条件:
    - pause の間とフリップを待つ間は描かない。
    - 期限の過ぎたタイマを置かない。
    - アイドルでは描画もタイマもない。
    - フリップを待つ間は必ず期限のタイマがある。
    - vblank 1 回に queue は 1 回まで。
- `output::drm::kms`
  - `frame_errors_map_to_scanout_errors`(`NoFreeSlotsError`、`DeviceInactive`、`EmptyFrame`。CP4: マスターかを問うのは `TestFailed` のときだけであることも確かめる)
  - `lost_master_is_eacces_or_eperm`
  - `a_failed_modeset_test_is_a_lost_master_only_while_the_fd_is_not_the_master`(CP4)
  - `an_fd_that_does_not_refuse_auth_magic_counts_as_the_master`(CP4。pipe の ENOTTY)
- `app::tty::roundtrip`
  - `switches_after_the_delay_of_active_time`
  - `a_pause_cancels_the_pending_switch`
  - `each_activation_rearms_it_up_to_three_times`
  - `after_the_third_return_it_stops_after_the_delay`
- `app::stop`
  - `each_stop_has_its_exit_status`(ネストから移す)
  - `the_summary_line_names_each_check`
- `app::deadline`
  - `setting_a_deadline_replaces_the_timer`
  - `none_removes_the_timer`
- `app::stats`
  - `tty_fields_are_written_only_when_known`
  - `a_tty_line_waits_for_its_vblank`
  - `a_modeset_line_is_marked`
- `app::entry`: `launch_error_exit_codes` に TTY のエラーを足す(1)。
- `app::launch`: `terminate_all_returns_the_signalled_groups`
- `app::tty`: `the_device_is_paused_once_when_dropped_or_asked`(CP4。`PausedOnDrop`)
- `app::selfcheck`
  - `changes_across_a_pause_are_those_of_the_stable_kinds`
  - `a_resume_may_free_a_scanout_buffer_but_not_add_one`(CP4。`SCANOUT_ACROSS_PAUSE`)
- testkit(C10): `recording_fence_modes_export_as_configured`
- `testkit::fake_scanout`(CP4。差し込む失敗)
  - `an_injected_exhaustion_fails_the_next_draw_only`
  - `an_injected_render_failure_drops_every_buffer`
  - `an_injected_resume_failure_is_recorded_and_returned_once`
- `output::render_state`: `try_new_builds_the_presenter_from_its_own_output_and_passes_the_error`

#### 5.2 L2(`scripts/check.sh`。`RecordingRenderer` と `FakeScanout<MemfdAllocator>`。`KC/output/drm/tests.rs`)

- `DrmPresenter` の present
  - `an_unchanged_frame_is_skipped_and_not_queued`
  - `a_changed_frame_is_queued_with_its_point`
  - `a_fence_signaled_at_queue_is_marked_signaled`
  - `a_pending_exportable_fence_is_marked_pending`
  - `a_pending_fence_that_exports_nothing_is_queued_as_implicit_with_a_warning`(VkFence の None。段階 4 の完了条件)
  - `needs_sync_with_a_pending_fence_marks_fencing_unsupported_and_forces_a_full_frame`
  - `a_frame_without_a_gpu_point_is_a_render_error`
- エラー
  - `a_queue_failure_is_a_kms_error_and_forces_a_full_frame`
  - `a_refusal_for_a_lost_master_is_the_session_going_away`
  - `exhaustion_is_swapchain_exhausted`
  - `an_inactive_device_is_the_session_going_away`
  - `presenting_while_a_flip_is_pending_is_refused`
- フリップとセッション
  - `flipped_reports_the_queued_frame_once`
  - `a_modeset_queue_is_reported_as_modeset`
  - `resume_resets_the_state_and_keeps_waiting_for_a_pending_flip`
- その他
  - `reset_buffer_ages_forgets_the_contents`
  - `follows_only_the_output_it_was_built_from`
- `OutputRenderState` を通すもの
  - `a_non_exportable_fence_holds_the_client_buffers_until_the_latest_point`
  - `session_resumed_invalidates_and_the_next_frame_is_full`

**`FakeScanout<A: Allocator<Buffer = Dmabuf>>`**(`testkit/fake_scanout.rs`)
- 中身は、`Swapchain<A>`(4 slot)と、`OutputModeSource::from(&output)` の `OutputDamageTracker`。`NestedPresenter` と同じ骨組みにする。
- 確保器の型で汎用にするので、GBM 版は追加の作業なしに作れる。
- Smithay の振る舞いに合わせ、各項目に Smithay の行を文書で示す。
  - `draw` は、前に描いて queue しなかったフレームを捨てる(`mod.rs:1708`)。
  - needs_sync は `!fencing || !sync.is_exportable()`(`frame_result.rs:60-66`)。
  - `queue` は slot を submitted にしてから pending にする。失敗したら何も pending にしない(`mod.rs:2451-2468`、`:2541-2566`)。
  - 最初の queue と resume の後の queue は `modeset: true`。
  - `flipped` は、今の画面の slot を放し、pending を今の画面にする。
  - 描画に失敗したら buffers を作り直す(`mod.rs:2343`)。
- テストから設定できるもの: `set_fencing(bool)`、`fail_next_queue(QueueFailure::{NotMaster, Inactive, Kms})`、`set_active(bool)`、`fail_next_draw(DrawFailure::{Exhausted, Render})`(CP4)、`fail_next_resume()`(CP4)。記録(`queued()`)と、統合担当の `testkit::tty_journal::TtyJournal` への書き込みを持つ。
  - `QueueFailure::NotMaster` は、EACCES か、modeset では AUTH_MAGIC が断られる間の TEST_ONLY の失敗を表す。
  - `DrawFailure::Render` は、Smithay と同じく全バッファを捨てる。`fail_next_resume` は、次の commit を元のままにして 1 回だけ失敗する。

**C10: `RecordingFence` のエクスポート**
- `RecordingFence { point, signal: FenceSignal }` にする。
  - `FenceSignal::SignaledUnexportable`: 既定。今と同じ振る舞い。
  - `FenceSignal::Pipe(read end)`: 未完了で、エクスポートできる。
  - `FenceSignal::PendingExportFails`: 未完了で、`is_exportable` は true、`export` は None。
- `RecordingRenderer::set_fence_signal(kind)` で、これから finish するフレームの種類を決める。`signal_fences()` で pipe に書く。
- 既定は変えないので、既存のテストに影響はない。

#### 5.3 L3(`scripts/check-gpu.sh`。`KC/app/tty/gpu_tests.rs`)

使うもの:
- 本物の `VkRenderer`。
- GBM の `FakeScanout`(`app::nested::host_allocator`)。失敗は `fail_next_draw`、`fail_next_queue`、`fail_next_resume` で差し込む。
- testkit の `FakeKms` と `FakeVt`(`KmsSession` と `VtSwitch`)。
- 統合担当の `TtyJournal`。`KmsPause`、`KmsActivate`、`KmsReset`、`ChainResume`、`Draw { full }`、`Queue { modeset }`、`Flip`、`SwitchVt(vt)` の順を記録する。
- `FlipLimits` を短くして渡す。
- ハーネスの `deliver_vblank` は `DrmEventTime`(monotonic か realtime)を取る。

テスト:
- `tty_mode_presents_on_a_fake_scanout_and_exits_cleanly`(`--validation fatal --census-check` に当たる。validation 0、終了コード 0、要約の行)
- `client_frame_callbacks_follow_vblanks`
- `a_pause_stops_presenting_and_the_resume_redraws_in_full`(日誌の順が KmsPause → KmsActivate → ChainResume → Draw{full} → Queue{modeset})
- `a_failed_activation_is_retried_then_ends_the_session`
- `the_census_after_a_round_trip_matches_the_one_at_the_pause`(つながったクライアントがいる状態で)
- `a_vt_round_trip_is_asked_after_the_delay_rearmed_on_resume_and_stops_after_the_third`
- `a_flip_event_delivered_while_paused_is_consumed`
- `an_overdue_flip_warns_then_ends_the_session_with_present_failed`
- `needs_sync_ends_the_session_with_present_failed`
- `refusals_before_a_pause_do_not_end_the_session`
- `exit_while_paused_passes_the_census_check`
- `a_session_event_during_exit_does_not_render`
- `stats_lines_carry_vblank_seq_in_fence_modeset_and_gpu_done`
- CP4 で足したもの
  - 起動の失敗と `run_session`
    - `a_start_whose_chain_fails_pauses_the_device`
    - `a_failure_to_add_the_event_sources_ends_the_session_through_the_exit`
    - `a_signal_before_a_failure_to_add_the_event_sources_is_handled_by_the_exit`
    - `a_failed_listen_ends_the_session_through_the_exit`
  - テストのなかった失敗の経路
    - `scanout_exhaustion_ends_the_session_with_present_failed`
    - `a_render_failure_is_warned_and_retried`
    - `a_failed_resume_ends_the_session_with_exit_code_1`
  - セッションの端
    - `a_second_activation_while_active_changes_nothing`
    - `a_failed_vt_switch_is_warned_and_not_asked_again`
    - `realtime_vblank_timestamps_are_warned_once_and_replaced_by_the_monotonic_clock`
  - 台帳の比較(変化を見つける側と、誤検出しない側)
    - `a_client_that_connected_while_paused_is_a_change_after_the_resume`
    - `a_static_round_trip_is_no_change_whichever_scanout_buffer_is_on_screen`
    - `a_window_closed_just_before_a_pause_is_no_change_after_the_resume`
- `output::drm::kms` の GPU テスト(`KC/output/drm/kms.rs` の `gpu_tests`。CP4)
  - `a_render_node_refuses_auth_magic_so_it_is_not_the_master`(テストの装置の render node を読み書きで開く。render node はマスターにならないので AUTH_MAGIC は EACCES、`is_master` は false。何も変わらない)

**コンパイル契約**
- `KmsScanout` が `ScanoutChain` を実装してコンパイルが通ること自体が、契約である。
- `contract_tests.rs` の `DrmPresenter` は、既定の型引数で通るので変えない。

#### 5.4 実機の読むだけの検査(エージェント。G4a / G4b)

- **card1 の検査**(`backend::tty::card` の `#[ignore]` のテスト `card1_facts_choose_dp2_on_its_crtc_with_fencing_and_the_policy_modifiers`。`KOKEWM_CARD_PROBE=1` のときだけ動く)
  - `Card(File)` で `/dev/dri/card1` を読むだけで開き、次を確かめる。
    - `connector_facts` と `choose_output(None)` が、DP-2 を今の CRTC で選ぶこと。
    - SYNCOBJ の cap。
    - primary プレーンの `IN_FENCE_FD`。
    - XR24 の IN_FORMATS に、LINEAR、4_TILED、RC_CCS、RC_CCS_CC があること。
  - 守り
    - 動かすのは `/sys/class/tty/tty0/active` が `tty2`(Wayfire が画面に出ていてマスター)のときだけ。
    - 開いた後に `authenticate_auth_token(0)` が EACCES でなければ(マスターかもしれない)、すぐ閉じて失敗にする。
  - 1.2 の `drm_info` と同じ種類の読み取りで、Wayfire に影響はない。
- **HDR プローブの `--dry-run`**: 4 のとおり。同じ守りを付ける。
- ユーザーのセッションの間は、どちらも実行しない。card1、logind、seat には触らない。

#### 5.5 e2e の crate の純粋なテスト(`scripts/check.sh`。`crates/kokewm/tests/e2e/tty_report.rs`。統合担当)

- `stats_log.rs` を広げ、新しい欄を読めるようにする。
- テスト
  - `tty_report_counts_missed_vblanks_excluding_modesets_and_the_first_flip_after_a_resume`
  - `tty_report_flags_implicit_fences_gpu_not_done_and_missing_flips`
  - `tty_report_applies_the_log_allowlist`
  - CP4 で足したもの: `a_display_state_that_settled_after_the_run_is_a_note`(`state-after-first.txt` の注記)、`allowlist::a_refused_modeset_test_is_allowed_only_before_kokewms_refusal_for_the_session`、`session::the_session_is_going_away_before_a_pause_that_no_activation_precedes`、`session::a_line_precedes_a_refusal_for_the_session_only_as_kokewms_next_line_before_a_pause`
  - `#[ignore] tty_run_report`: `KOKEWM_TTY_RUN=<run>` を読み、`report.txt` を書き、合格の条件を assert する。
- CP3 の「解析の台本を常設する」は、これで満たす。

#### 5.6 vkms を使わない理由

1. IN_FENCE の経路を試せない。
   - `vkms.ko` の `driver_features` は 0x13 で、DRIVER_SYNCOBJ がない。
   - そのため Smithay の `supports_fencing` は false になり、needs_sync が毎フレーム真になる。通るのは、終了コード 4 の負の経路だけである。
   - DRIVER_SYNCOBJ があっても、試せるのは DRM コアの汎用の fence の待ちで、i915 の待ちではない。
2. バッファの経路が本番と違う。
   - 使うには、描画を renderD128、スキャンアウトを vkms に分ける必要がある。それは製品の構成の変更になる。
   - CCS、4-tile、HDR のプロパティ、i915 の表示エンジンの読みについては、何も分からない。
3. ユーザーの Wayfire に影響する。
   - wlroots は `WLR_DRM_DEVICES` がないとき、カードのホットプラグを監視する(`WLR/backend/backend.c:270-271`、`WLR/backend/drm/monitor.c:15-44`)。動いている Wayfire の環境にはこの変数がない。
   - そのため vkms のカードを開き、見えない出力 Virtual-1 を足す。窓が移りうる。
   - Wayfire が開いている間は `modprobe -r vkms` が「使用中」で失敗し、デスクトップを終えるまで元に戻せない。
   - 避けるには、ロードの前に udev の `ID_SEAT` の規則が要る。
4. ロード、規則、アンロードは、どれも root が要る。
5. 自動で得たいもの(`KmsDevice` の周りの配線の確かめ)は、5.4 の読むだけの検査と `--tty-check` の方が安く得られる。root も要らず、Wayfire への危険もない。
6. M2(ホットプラグ、複数出力)で、configfs と seat の規則と一緒に検討し直す。

#### 5.7 ユーザーのセッションでしか分からないもの

- logind と libseat の実際の振る舞い
  - 開いた直後に active か。TakeDevice のマスター。
  - pause の通知とマスターを落とす時機。
  - `change_vt`、VT3 の K_OFF。
- 表示の変化
  - `DrmDevice::new(fd, true)` による 3 出力の消灯。
  - DP-2 の modeset(DP のリンクの学習による暗転)。
  - 終了時の fbcon の復元。
- IN_FENCE
  - i915 が IN_FENCE_FD を受け付けること。
  - `in_fence` の内訳、`gpu_done`、vblank と queue の時刻。
  - i915 が実際に fence を待ったかどうかは、GPU の時間が 1 refresh を超えるフレームがないと見えない。これは M1b の遅延のスイッチで試す(「後に回すこと」)。
- 表示エンジンが、ANV の書いた 4_TILED、RC_CCS、RC_CCS_CC を正しく読むか(目視)。
- 4K@60 の実際の vblank と取りこぼし。debug ビルドで間に合うか。
- Wayfire との VT 往復。Wayfire の復帰と、kokeWM の状態の再適用。
- HDR のプロパティの TEST_ONLY と、切り替えのときの暗転。
- 実際のクライアントが TTY で表示されること。TTY での validation。
- バックエンド(段 B で型検査と偽物だけのもの。`--tty-check` と S3a が最初の実行)
  - `open_seat`: 開いたときに seat が active か、実際の waited_ms、返した notifier が本ループで pause と activate を届けるか。
  - card1 の `KmsDevice::open`: Smithay のマスターの WARN が 1 回、マスターの fd で読むコネクタの事実(接続されていないポートのプローブを含む)、`DrmDevice::new(AllOff)` で 3 出力が消えること、GBM の作成。
  - i915 で `fencing supported=true`(atomic、SYNCOBJ、CRTC 151 のプレーン 35 の IN_FENCE_FD)。
  - `create_surface`: DP-2 が選んだ mode をまだ報告し、Smithay の CRTC 151 の最初の primary プレーンが 35 であること(PlaneNotCompatible にならない)。
  - i915 での `reset_color`: 実際のプロパティの名前と値、コネクタと CRTC が消えている間の ALLOW_MODESET の commit が通ること、ログの broadcast_rgb と max_bpc。
  - logind の下の pause、activate、reset: マスターが戻る前の EACCES と、`reset_state` の再試行の経路。
  - logind を通した `switch_vt`。
  - 終了で seat を閉じたとき、logind と fbcon がコンソールを戻すこと(Smithay の書き戻しは試みない)。`--tty-check` では、drop の前の pause で画面が変わらないこと。
- CP4 で改めたもの(次の TTY の実行が最初)
  - card1 の `KmsDevice::open` を、`GbmDevice::new` を `DrmDevice::new` の前にした順で通ること。
  - KmsScanout の TestFailed の写像: 呼び出し側の配線(各呼び出しが面の fd に AUTH_MAGIC を投げること)は型検査だけ。マスターの fd で EINVAL になり `Kms` のままになること、logind がマスターを落とした後の modeset が `NotMaster`(INFO)になることは、VT 往復(`roundtrip`)で初めて見える(pause より先にマスターが落ちたときだけ。時機しだいで起きないこともある。S3 は CP4 の前のビルドだった)。
  - `tty-run.sh` の落ち着きの待ち(`settle_state`)と `hotplug.log` の記録: 偽物の写しでだけ試した。VT の上での実際の待ち時間と、終了の後の uevent は、次のセッションで初めて見える。
  - 起動の失敗で `PausedOnDrop` が装置を pause すること: 偽物の装置でだけ試した。実機では、起動が失敗したときに初めて見える。

### 6. 段階 4 の前に回した指摘の行き先

| 指摘 | 行き先 | 閉じる条件 |
|---|---|---|
| **C10**(`RecordingFence` をエクスポートできるように) | 担当 `drm-output`(`testkit/recording.rs`) | 5.1 の C10 のテストと、それを使う 5.2 の pending / implicit / needs_sync のテスト |
| **VkFence の None**(未完了なのに export が None) | 担当 `drm-output`(2.3 の present の手順 6) | L2 の `a_pending_fence_that_exports_nothing_is_queued_as_implicit_with_a_warning`。`KC/vk_smithay/fence.rs:12-24` の文書を「DRM の提示部は queue の前に分類し、暗黙の WRITE fence に頼る(カーネルのソースで確認)」に改める。ADR-015 に追記する。EMFILE を起こす自動テストは作らない(GPU-8 と同じ理由) |
| **M-FENCE-DEVICE**(fence にデバイスの ID を) | 提案: M2 に回す(決めること 3) | `fence.rs` の `fence_to_wait` の文書と ADR-015 に、次の不変条件を書く。「M1a で kokeWM のレンダラに届く `VkFence` は、1 つの `GpuDevice` のものだけ。DRM の経路は Vulkan の装置を足さない(card1 の GBM は Vulkan の装置ではない)」。「後に回すこと」の M2 に、RenderFence と VkFence にデバイスの ID を通すことを足す。段階 4 で行うと決まったら、`drm-output` が入った後の段 C に担当 `fence-id` を置く(koke-gpu の `DeviceId`、`VkFence::device()`、`fence_to_wait` の比較) |

### 7. 作業の分け方

#### 7.1 担当とファイル(重ならない)

| キー | ファイル | 段 |
|---|---|---|
| 統合担当 | `crates/kokewm-core/Cargo.toml`(Smithay の features に `backend_session_libseat`)と `Cargo.lock`(libseat 0.2.4、libseat-sys 0.2.0)<br>宣言だけのもの: `KC/backend/tty/mod.rs`、`KC/testkit/mod.rs`、`KC/output/mod.rs`<br>`KC/testkit/tty_journal.rs`(新規)<br>`KC/output/render_state.rs`(`try_new` と、`SessionResumed` の expect)と `KC/output/presenter.rs`(`Kms` の expect)<br>`crates/kokewm/tests/e2e/{stats_log.rs, tty_report.rs, main.rs}`、`scripts/check*.sh`(要るとき)、`docs/design/`、`docs/architecture.md`、`docs/research/evidence/tty-*/`<br>ビルド: `target/tty-subject` | 0、B、C |
| `drm-output` | `KC/output/drm.rs`、`KC/output/drm/{kms.rs, tests.rs}`<br>`KC/testkit/fake_scanout.rs`(新規)、`KC/testkit/recording.rs`(C10)<br>`KC/vk_smithay/fence.rs`(文書だけ) | A |
| `tty-backend` | `KC/backend/tty/{error, node, card, output_choice, pacing, kms, seat}.rs`<br>`KC/testkit/fake_tty.rs`(新規。`FakeKms`、`FakeVt`) | A(純粋部と card)→ B(kms と seat) |
| `tty-app` | `KC/app/{stop.rs, deadline.rs}`(新規)、`KC/app/tty.rs`、`KC/app/tty/{roundtrip.rs, gpu_tests.rs}`<br>`KC/app/{nested.rs, runtime.rs, stats.rs, selfcheck.rs, entry.rs, cli.rs, launch.rs, mod.rs}`<br>`KC/testkit/gpu_fixture.rs`(要るとき)<br>`crates/kokewm/src/main.rs`(ビルドの ID)<br>`scripts/tty-run.sh`(例外) | A(抜き出し、純粋部、スクリプト)→ B(配線と L3) |
| `hdr-probe` | `target/scratch-hdr-probe/` | A(C で `--dry-run` を確かめる) |
| `adr` | ADR-015 の追記(IN_FENCE、pending / signaled / implicit の分類、暗黙の WRITE fence、needs_sync は終了コード 4、M1a の fence の出どころが 1 つの装置という不変条件)<br>ADR-011 の追記(SessionResumed、`DrmCompositor::reset_state`、フリップを勝手に片付けないこと)<br>ADR-016「TTY バックエンド(M1a)」(決めること 13) | C |

- 作業者の規則は、計画のとおりにする。
  - 作業者ごとの worktree、`CARGO_TARGET_DIR`、`TMPDIR`。
  - `CARGO_BUILD_JOBS=4`。kokewm-core をビルドするのは、同時に 4 人まで。
  - `/tmp` は使わない。
- 段 A で kokewm-core をビルドするのは `drm-output`、`tty-backend`、`tty-app` の 3 人と統合担当で、上限に収まる。
- 段 A の間の依存は、統合担当が段 0 で置く型(トレイト、`TtyJournal`、`try_new`)だけにする。

#### 7.2 順序と見積り

0. **前準備**: 未コミットの CP3 の docs(`docs/design/m1a-plan.md`、`docs/research/evidence/nested-spike/README.md`、`docs/research/evidence/cp3-wayfire/`)と、この計画(第 8 版)をコミットする。
   - 直前に、ユーザーに gpg-agent を準備してもらう。
   - worktree は、このコミットから作る。
1. **段 0**(統合担当、約 0.5 日)
   - features と lock を足す。スクラッチで確かめた構成と同じにする。
   - 骨格を置く。2.2–2.5 の型と署名を書き、本体は `unimplemented!("M1a 段階 4: <キー>")` にする。
   - `try_new`、`TtyJournal`、mod の宣言を置く。
   - `check.sh` を通す。
2. **段 A**(並行、約 2 日)
   - `drm-output`: L2 まで。
   - `tty-backend`: 純粋部、`card.rs`、`fake_tty.rs`。
   - `tty-app`: `app::stop` と `app::deadline` の抜き出し(ネストの e2e が通ったまま)、VtRoundtrip、stats、ExitReport、SIGHUP、`--tty-check` の解析、`tty-run.sh --dry-run`。
   - `hdr-probe`。
3. **R-A**: 担当ごとに、独立の Claude レビュー班が見る。その後、担当が直し、統合する。
4. **段 B**(1.5–2 日)
   - `tty-app`: `TtyApp` と `run` を配線し、L3 を書く。
   - `tty-backend`: `kms.rs` と `seat.rs` を仕上げる。
   - 統合担当: `stats_log` を広げ、`tty_report` を書く。card1 の検査を行う(Wayfire が active の間)。
5. **G4a** → **S3a**(ユーザー、約 15 分)→ 解析。開始から作業日で約 4–4.5 日後。
6. **段 C**(1–1.5 日)
   - S3a の結果を直す。
   - HDR プローブの `--dry-run` と安全の確認。
   - docs と ADR を下書きする。
7. **G4b** → **S3**(ユーザー、30–60 分)→ 解析。
8. **CP4 のレビューと修正**(1–2 日)→ docs → コミット。

合計は、作業日で 6.5–9 日と、ユーザーのセッション 2 回。

#### 7.3 ゲートとレビュー

- **G4-0**(骨格の後)
  - `check.sh` が通る。
  - `unimplemented!` は、段階 4 のモジュールにだけある。
- **R-A**: 観点は、正しさ、テストの十分さ、設計原則。
- **G4a**(S3a の前)
  - 統合したツリーで、`check.sh` と `check-gpu.sh`(新しい L3 を含む)が通り、validation は 0 件。
  - 5.2 の L2 がすべて通る。VkFence の None と C10 を含む。
  - card1 の検査が通った。
  - `tty-run.sh --dry-run s3a` の出力を確かめ、`bash -n` と `shellcheck` が通った。
  - `target/tty-subject` をビルドし、`BUILD` を書いた。
  - 短い統合レビューで、セッション、終了、非常時の経路に問題がない。
  - スマートフォンで読める手順書をユーザーに送った。
- **G4b**(S3 の前)
  - S3a に合格した(7.4)。
  - 往復と台帳の L3 が通る。
  - `tty_report` が S3a のデータで動く。
  - HDR プローブの `--dry-run` が通り、安全の手順(4 の 9)をレビューした。
  - `--dry-run s3` を確かめた。
- **ユーザーのセッションの間**
  - エージェントは、GPU テスト、e2e、重いビルドを回さない。フリップの時刻を乱さないため。
  - card1、logind、seat には触らない。
- **CP4 のレビュー**
  - 独立の Claude レビュー班が、5 つの観点で見る: 資源の寿命と同期、KMS とセッション、設計原則、テストと文書、クライアントと装置の異常への耐性。
  - 重い指摘は、反対の立場から検証してから直す。
  - `main` へのマージの前に、Codex でまとめてレビューし直す(2026-10-05 20:37 以後)。
- **コミット**: `m1a-vulkan` だけ。直前にユーザーに gpg-agent を準備してもらう。後始末はコミットと `;` でつながない。

#### 7.4 CP4 の完了条件(CP3 の条件はすべて通ったまま)

**コードとテスト**
- リポジトリの `unimplemented!` が 0 件。
- 段階 4 のモジュールに、モジュール単位の allow がない。1.4 の 3 つの expect もない。
- 5.1–5.3 と 5.5 の名前を挙げたテストが、すべて通る。
- `check.sh` と `check-gpu.sh`(e2e を含む)が通り、validation は 0 件。
- ネストの e2e は、抜き出しの後も変わらずに通る。

**S3a**
- `check`
  - 終了コード 0。
  - `fencing supported=true`。
  - `scanout buffer` の修飾子が、`--modifiers all` の集合に入っている。
- `smoke` と `pattern` の 5 回
  - どれも終了コード 0 で、submitted が 60 以上。
  - needs_sync の ERROR がない。
  - `in_fence` は pending か signaled で、pending が 1 以上、implicit が 0。
  - フリップのある全行で `gpu_done=1`(最後の行は、終了の間に来たフリップを書かないので欄がない)。
  - `vblank_seq` が真に増える。
  - 許可リストの外の WARN と ERROR が 0。
  - `kernel.log` に、i915 の `flip_done timed out`、`FIFO underrun`、`*ERROR*` がない。
- 4 つの修飾子で、目視の崩れがない。
- 記録された修飾子が方針の集合に入っていれば、GBM の選んだものが見込み(linear → LINEAR、tiled → 4_TILED、ccs → RC_CCS、all → RC_CCS_CC)と違っても不合格にはしない。記録だけする。

**S3**
- `flips600`
  - submitted が 600 以上、`gpu_done` はすべて 1、implicit は 0。
  - 取りこぼしは 1% 未満。modeset のフレームと、resume の後の最初のフリップは除く。
- `roundtrip`
  - pause と activate の対が 3 組ある。
  - 毎回、activate の後に最初のフリップがある。
  - `census after resume` の `changes=[]` が 3 回。
  - 終了コード 0 で、終わるのは VT3 の上。
- `validation`: 終了コード 0 で、validation の行が 0。
- `clients`: 終了コード 0 で、4 つの窓が表示された(目視)。
- HDR プローブ: TEST_ONLY の表とユーザーの答え(暗転、秒数、HDR の表示)を記録した。
- 取った全ディレクトリで、`/run/user/1000` のマウントと portal、gvfsd の数が変わっていない。

**指摘と文書**
- 6 の 3 項目が閉じている(M-FENCE-DEVICE は、決めることのとおり)。
- docs
  - `m1a-plan.md` に「段階 4 の実装で確定したこと(第 9 版、CP4)」と「S3a / S3 の結果」を足す。
  - `docs/architecture.md` に TTY の節を足す。Smithay の features の一覧(`backend_session_libseat`)と、システムの libseat へのリンクも書く。
  - ADR の追記(と、決まれば ADR-016)。
  - `docs/research/evidence/tty-s3a/`、`tty-s3/`、`hdr-probe/` に、README とログの `.xz` を置く。

### 8. ユーザーのセッション

#### 8.0 共通

**エージェントが事前にすること**
- ビルドの ID と、それが作業ツリーと一致することを伝える。
- 8.0–8.2 の手順書を、スマートフォンで読める形で送る(SendUserFile)。kokewm が動く間は 3 枚のモニタがすべて消えるので、画面で手順を読めないため。

**事前に伝えること**
- kokewm が動く間は、3 枚のモニタがすべて消え、DP-2 だけが kokewm を映す。
- 実行のたびに、DP-2 の modeset とリンクの学習で、数秒暗くなる。
- **VT を切り替えるたびに、Wayfire は全出力を作り直す**。窓が 1 つの出力に集まり、パネルが作り直されうる。VT3 に入るときにも 1 回起きる。作業を保存してほしい。
- 各実行の前に、スクリプトが内容、必ず終わる時刻、抜け方を出して、Enter を待つ。
- sshd が動いているので、別の機械やスマートフォンから ssh で入れる。

**非常時**(上から順に試す)
1. **待つ**。どの実行も、スクリプトが出した時刻(最長で `--exit-after` + 45 秒)までに自分で終わる。
2. **Alt+SysRq+R の後に Ctrl+C**。**VT3 が画面に出ているときだけ**(デスクトップの VT では押さない)。
   - SysRq+R で、VT3 のキーボードが K_OFF から戻る。
   - Ctrl+C で kokewm が SIGINT を受け、正常に終わる。スクリプトはログを取り続ける。その実行は数えない(信号で終わった実行は、スクリプトも tty_report も不合格にする)。
   - VT2 で SysRq+R を押すと、VT2 のキーボードが K_OFF から戻ったままになる(wlroots は付け直さない)。その後にデスクトップで押す Ctrl+C は、tty2 の前面のプロセス群(Wayfire とそのアプリ)に SIGINT を送る。押してしまったら、Ctrl+C を使う前に Wayfire のセッションを入れ直す。
   - Ctrl+Z と Ctrl+\ は使わない。スクリプトは両方を無視し、Ctrl+Z は kokewm にも届かない。Ctrl+\ は timeout を通って kokewm を正常でない形で終わらせる(logind が後を片付ける)。
3. **VT4 から止める**(Wayfire に触らない。先に VT3 で Alt+SysRq+R)。
   - Alt+SysRq+R、Ctrl+Alt+F4 で VT4 に移り、ログインする。
   - `pkill -TERM -x kokewm` を実行する。10 秒たっても残っていれば `pkill -KILL -x kokewm`。
   - Ctrl+Alt+F3 で、スクリプトの要約に戻る。
4. **ssh から止める**。別の機械やスマートフォンから、3 と同じ `pkill` を実行する。
5. **エージェントに頼む**(決めること 12 で許した場合)。スマートフォンからチャットで頼む。
   - エージェントは `<run>/kokewm.pid` の PID の `/proc/<pid>/comm` が kokewm であることを確かめてから、TERM を送る。10 秒後に残っていれば KILL を送る。
6. **Alt+SysRq+K(SAK)**。**VT3 が画面に出ているときだけ**使う。VT2 で押すと Wayfire とそのアプリが死ぬ。
   - VT3 のプロセス(kokewm、クライアント、ログインのシェル)を殺し、VT3 はテキストに戻る。
7. **Alt+SysRq+R, E, I, S, U, B**(機械全体が固まったときの最後の手段)。E と I で Wayfire も含めてすべてのプロセスが死に、再起動する。

**HDR プローブの実行の間**(hdr-probe、hdr-probe-commit、hdr-restore)の抜け方は、kokewm と違う(G4b のレビュー)。
1. 待つ(最長 85 秒)。
2. **VT3 が画面に出ているときだけ**、Alt+SysRq+R の後に Ctrl+C。プローブは SDR に戻してから終わる。
3. ssh から `pkill -TERM -x hdr-probe`(戻してから終わる。VT を切り替えない)。
4. プローブが動いている間は、VT を切り替えず、SAK も使わない。seat の pause の後はカーネルが戻しを断り(終了コード 3)、SAK は戻さずに殺す。そうなったら、VT3 で `scripts/tty-run.sh hdr-restore` を実行するか、デスクトップに戻る(Wayfire は commit のたびに自分の色を書く)。
5. エージェントの停止の経路(決めること 12)は kokewm だけで、プローブには使わない(プローブは pid のファイルを書かない)。

HDR の切り替えの後にモニタが「信号なし」のままなら、モニタの電源を入れ直す。色がおかしいままなら、VT3 で `scripts/tty-run.sh hdr-restore` を実行する。

kokewm が終わった後の VT3 は、通常のコンソールである。Ctrl+Alt+F2 で Wayfire に戻れる。

#### 8.1 S3a(約 15 分)

1. Wayfire で作業を保存し、スマートフォンで手順書を開いておく。
2. Ctrl+Alt+F3 で VT3 に移り、ログインする。パスワードはユーザーが入力する。
3. `cd ~/git/kokeWM`
4. `scripts/tty-run.sh s3a` を実行する。実行は約 3 分で、各実行の前に Enter を押す。
   - `check`(約 5 秒)
     - 期待: 画面は変わらない。要約に `fencing supported=true` と修飾子が出る。
     - 失敗したら、そこで止まる。Ctrl+Alt+F2 で戻り、ディレクトリ名を伝える。
   - `smoke`(20 秒と modeset)
     - 期待: DP-2 に黒い背景と、左上で動く weston-simple-shm の窓が出る。DP-4 と HDMI-A-2 は消えたまま。
     - 終わると、コンソールに戻る。
   - `pattern`(25 秒 × 4。linear → tiled → ccs → all)
     - 期待: 回ごとに、DP-2 に回る vkcube の立方体が出る。回の間に一瞬コンソールに戻る。
5. 見ること
   - (i) ちらつき、ずれ、ブロック状の崩れ、古い画像の混入がないか(特に ccs と all)。
   - (ii) 立方体の色と模様が、4 回で同じか。
   - (iii) 動きが滑らかか。
6. 終わると要約が出る。実行のディレクトリの名前を控える。
7. Ctrl+Alt+F2 で Wayfire に戻り、ディレクトリの名前と (i)–(iii) の答えをエージェントに伝える。

#### 8.2 S3(30–60 分)

1. VT3 でログインし、`cd ~/git/kokeWM` を実行する。
2. `scripts/tty-run.sh s3` を実行する。次の順に進み、0 でない終了コードで止まる。
   - `flips600`(約 15–20 秒): 滑らかに回るか。
   - `clients`(60 秒)
     - foot、gtk4-demo、vkcube、weston-simple-dmabuf-feedback の窓が、左上から 32 px ずつずれて重なって出るか。崩れはないか。
     - 入力は M2 なので、操作はできない。
   - `validation`(60 秒と起動の遅れ): 同じ表示で、終了コード 0 か。
   - `scale150`(30 秒。ユーザーの決定 6): `clients` と同じクライアントを `--tty-scale 1.5` で表示する。ユーザーのデスクトップと同じスケールで、窓の大きさと文字がデスクトップの DP-2 と同じくらいか、崩れはないか(クライアントの中身は ceil(1.5) = 2 で描かれて縮むので、わずかに柔らかいのは想定どおり)。
   - `roundtrip`(約 2–4 分)
     - 20 秒後に、kokewm が自分で Wayfire(VT2)に切り替える。
     - Wayfire が正常か見て(約 5 秒)、Ctrl+Alt+F3 で戻る。戻ると vkcube が再開するか見る。
     - これを 3 回繰り返す。3 回目に戻ってから 20 秒で、自分で終わる。
   - `hdr-probe`(約 10 秒): DP-2 に試験画像が出て、コンソールに戻る。表が出る。
3. (任意。決めること 11)drm.debug を取るなら、次を実行する。パスワードはユーザーが入力する。
   - `sudo sh -c 'echo 0x14 > /sys/module/drm/parameters/debug'`
4. (決めること 10)`scripts/tty-run.sh hdr-probe-commit` を実行する(約 25 秒)。画像の番号ごとに見る。
   - 1: SDR。
   - 2: HDR に切り替える。明るさは約 203 cd/m² に抑えてある。暗転したか、何秒か、モニタに HDR の表示が出たか。
   - 3: SDR に戻す。暗転したか、何秒か。
   - 画像 3 の 3 秒の後に、DP-2 はもう一度暗くなる。プローブが画像を外すためで、SDR への切り替えではない(その後コンソールが戻る)。見るのは 1 → 2 と 2 → 3 の変わり目だけ。
5. drm.debug を取ったなら、`sudo sh -c 'echo 0 > /sys/module/drm/parameters/debug'` で戻す。
6. Ctrl+Alt+F2 で Wayfire に戻り、ディレクトリの名前と答えを伝える。

#### 8.3 エージェントが後で解析すること

実行のディレクトリごとに、`tty_report` と手作業で確かめる。

- **終了**
  - 終了コード、ビルドの ID、終了の要約の行(gpu、census、validation、clients)。
  - 許可リストの外の WARN と ERROR(Smithay の「New screen configuration invalid!:」は、kokewm がそのフレームをセッションのための拒否とし、その後に pause が続くときだけ許す。2.6)。
  - `kernel.log` の i915 の異常。`kernel.log` は開始の秒の頭からなので、開始の最大 1 秒前の行も入る(S3a の check には、関係のない SD カード(sdd)の行が入っていた)。
- **形式**
  - `scanout buffer` の修飾子と `--modifiers` の方針。
  - `fencing supported=true`。
- **IN_FENCE**
  - `in_fence` の内訳。pending が多いはず。implicit は 0。
  - `gpu_done` がすべて 1。
  - modeset でない行で `t_frame_done ≥ t_commit` が成り立つこと。その差の分布(2 refresh 以内)。`t_frame_done` はスキャンアウトの始まり(vblank の約 0.667 ms 後)の時刻なので、差が 1 refresh を少し超えるのは遅れではない(S3a の結果)。
- **フリップ**
  - `vblank_seq` が真に増える。
  - 取りこぼし: 前の行が `work_at_done=1` なのに、差が 2 以上の回数。modeset の行と、resume の後の最初のフリップは除く。
    - pause を扱ったときにまだ待っていたフリップは、他と同じく数える。その commit はカーネルに入っていて、pause の間に自分の vblank で終わるため(S3 の roundtrip では seq 1194 と 3588 がそうで、どちらも前のフリップの 1 vblank 後)。
    - そのうち除くのは、resume のときにもまだ待っていたフリップ(output::drm の WARN)だけで、それが resume の後の最初のフリップになる。
  - vblank 1 回に queue 1 回まで。
  - アイドルでは描かない。
- **セッション**(roundtrip)
  - pause と activate の対が 3 組ある。
  - activate から最初のフリップまでの時間。
  - `census after resume changes=[]`。
  - `DrmEvent::Error` がない。
  - 終了の台帳。
  - セッションのための拒否(INFO「KMS refused a frame while the session goes away」。装置の pause の `Inactive` と、マスターを失った `NotMaster`。`NotMaster` は EACCES / EPERM か、面の fd の AUTH_MAGIC(0) が断られたときの modeset の TEST_ONLY の失敗)が、pause の直前にだけあること。
  - Smithay の seat の DEBUG(`Enable callback called`、`Disable callback called`。`smithay::backend::session=debug`)で、Disable なしの 2 回目の Enable がないか(段 B の残り)。
  - デスクトップ側: 実行ごとの `desktop.log`(logind と、Wayfire の DRM、seat、出力の行だけ。ジャーナルには私的なメッセージもあるので、絞らないものは写さない)。シナリオの後に VT2 へ戻った分は入らないので、要るなら同じ絞り込みでジャーナルを読む。
- **状態**
  - sysfs の写しで、終了後に全コネクタが元の状態に戻っていること。tty-run.sh は終了後に写しを 0.5 秒ごとに取り直し、前と同じになるか 15 秒たつまで待つ。落ち着いた写し(`state-after.txt`)が前と違えば不合格。最初の写しが違ったときは `state-after-first.txt` に残り、tty_report は違った行と時間を note に出す。
  - `hotplug.log` の DRM の uevent(`HOTPLUG=1` の行)で、実行の間と終了の後の HPD の揺れを確かめる。
  - `/run/user/1000` のマウントと portal、gvfsd に変化がないこと。
- **HDR プローブ**: 4 の表とユーザーの答え。drm.debug があれば、fastset だったか。
- **まとめ**
  - `docs/research/evidence/tty-s3a/README.md` などにまとめる。CP3 の Wayfire の確認と同じ形で、ログと stats は `.xz` にする。
  - 計画に「S3a の結果」「S3 の結果」の節を足す。

### 9. リスク

| リスク | 影響 | 対策 |
|---|---|---|
| 表示エンジンが、ANV の書いた CCS / RC_CCS_CC を正しく読まない | 高(見た目) | S3a で、修飾子の 4 段階を目視する。Wayfire は RC_CCS_CC の XR24 をスキャンアウトしているので、読み自体の実績はある。退避は `--modifiers linear` |
| i915 が IN_FENCE_FD を拒む、または待たない | 高 | queue のエラーは Kms として再試行し、8 回を超えたら 4 にする。stats の `in_fence` と `gpu_done`、`kernel.log` で調べる。IN_FENCE がなくても、暗黙の WRITE fence を待つことはソースで確かめた |
| フリップのイベントが来ず、画面が固まる | 高 | 1 秒で WARN、12 秒で終了コード 4。pure と L3 のテストがある |
| pause をまたいだフリップを勝手に片付けて、次のフレームを早く放す | 高 | 片付けない。WARN を出してイベントを待ち、見張りが上限を守る |
| kokewm が DP-2 を別の CRTC に残し、Wayfire の復帰の modeset が失敗する | 中 | 始めたときの CRTC を使う(2.2)。コネクタの事実は、全体を切る前に読む |
| VT の切り替えのたびに、Wayfire が出力を作り直す(窓が集まる、パネルが作り直される) | 中(ユーザーの不便) | 事前に伝える。往復の回数は決めること 7 |
| `--run` のクライアントが、本物のユーザーバスと `/run/user/1000` で portal や gvfs を起動する | 中 | 専用のバス(サービスのディレクトリなし)と、専用の `XDG_RUNTIME_DIR`。前後でマウントとプロセスを比べる |
| 入力がなく、VT3 から抜けられない | 中 | `--exit-after`、`timeout --foreground`、Ctrl+C、VT4、ssh、エージェントへの依頼、SAK(VT3 だけ)、REISUB(最後) |
| pause の通知の前に、commit が EACCES で拒まれる | 低 | 拒否は INFO にする。数は pause で 0 に戻り、上限に届かない。modeset では Smithay が errno なしの `TestFailed` を返すので、面の fd の AUTH_MAGIC(0) が断られたときだけ同じ拒否にする(2.3。CP4) |
| activate の reset が失敗し、装置が active の印のまま残る | 低 | `KmsDevice::reset` が印に応じて `reset_state`(logind)か `activate`(privileged)を、3 回まで再試行する。seat の pause の間は装置に触らない。その後は終了コード 1 |
| libseat の dispatch の失敗で、Smithay が panic する(`libseat.rs:215`) | 低 | logind が VT を戻し、ログに残る。受け入れる |
| 3 出力の消灯と、DP のリンクの学習による暗転 | 低(不便) | 事前に伝える。終了時に seat を閉じると、logind と fbcon がコンソールを戻す |
| debug ビルドが 4K@60 に間に合わず、取りこぼしが増える | 中 | S3a の stats で見る。1% を超えたら、S3 はリリースビルドにする(決めること 15) |
| HDR プローブが HDR のプロパティを残す、または明るい画面を出す | 中 | プローブ自身がすべての道で始めの値に戻す。60 秒の上限と `timeout`。画像は約 203 cd/m² まで。`hdr-restore` がある。kokewm の `reset_color` と、wlroots が commit のたびに書くことも守る |
| 終了時の Smithay の書き戻しが、始めたときの HDR のプロパティを戻す | なし | 書き戻しは試みない(1.3 の訂正)。色は次に Wayfire が自分の値を書く。プローブは自分で戻す |
| TTY の実行中に、エージェントの GPU の作業や card1 への接触が混ざる | 中(計測とマスター) | セッションの間は、GPU テスト、e2e、重いビルド、card1 / logind / seat への接触をしない |
| エージェントの card1 の検査が、マスターのいないときに開いてマスターになる | 中 | `tty0` が `tty2` のときだけ開く。AUTH_MAGIC で確かめ、疑わしければすぐ閉じる。セッションの間は実行しない |
| `app::nested` からの抜き出しで、ネストの振る舞いが変わる | 中 | テストを一緒に移す。ネストの e2e を CP4 で回す。振る舞いは変えない |
| システムの libseat へのリンクが、すべてのビルドに入る | 低 | 導入済み(0.9.3)。architecture.md に書く |

### 10. ユーザーに決めてもらうこと

推奨と理由は、統合担当から渡す一覧(決めることと道具の依頼)に書く。ここでは項目だけを挙げる。
1. vkms を使うか。
2. 段階 4 のセッションの種類。実装のセッションとし、`app::stop` と `app::deadline` の抜き出しを含めるか。
3. M-FENCE-DEVICE を M2 に回すか。
4. 駆動するコネクタ。
5. DP-2 の mode。
6. TTY の出力のスケール。→ 決定: 試験では 1 に固定し、製品では `--tty-scale` で変えられる(既定 1)。
7. S3 の VT 往復の行き先。
8. S3 を受け入れのセッション 2 に数えるか。
9. セッションの時期。
10. HDR の実際の切り替えを行うか。
11. drm.debug を取るか。
12. エージェントによる停止の経路を許すか。
13. ADR-016 を書くか。
14. TTY の終了コード。
15. S3 のビルドの種類。

**ユーザーの決定(2026-09-30)**
- 1(vkms): 使わない。3–5、7、8、13–15: 推奨どおり(コネクタは DP-2、mode は PREFERRED の 3840x2160@60、M-FENCE-DEVICE は M2、S3 の VT 往復は 3 回とも Wayfire、S3 は候補のビルドで合格したら受け入れのセッション 2 に数える、ADR-016 を短く書く、セッションや装置を失ったら終了コード 1、S3 は debug のビルド)。
- 2: 実装のセッションとし、`app::stop` と `app::deadline` の抜き出しを段階 4 の中で行う。
- 6: スケールを 1 に固定するのは試験だけ。製品では `--tty-scale` で変えられる(2.7)。
- 10、11: HDR の実際の切り替えを行う(drm.debug は、その間だけユーザーが sudo で有効にして戻す)。
- 12: エージェントによる停止の経路を許す(ユーザーがチャットで明示して頼んだときだけ、`kokewm.pid` の PID に TERM、10 秒後に KILL)。
- 9: セッションの日時は、G4a / G4b の後にユーザーと合わせる。

### 11. 計画の文面から変えたこと(逸脱の記録)

- **S3a の時期**: 「段階 4 の最初」から、配線と L3 の後(G4a)に移した。
  - 最初の案は、テストパターンだけの薄いバイナリを前提にしていた。
  - 製品の経路で試す方が、S3a の価値が高い。
  - 配線の誤りでセッションを失う危険は、`--tty-check` と card1 の検査で下げる。
- **S3 の VT 往復**: 1 回から 3 回にした(受け入れ 2 と同じ)。
- **`--tty-vt-roundtrip`**: 3 回まで繰り返し、3 回目の後に止まる意味にした。
- **`--tty-check`** を足した。
- **SIGHUP** を正常な停止に足した(ネストも)。
- **終了の要約の行**を、段階 5 から段階 4 に前倒しした。
- **stats**: `needs_sync` の欄をやめ、`modeset` と `gpu_done` を足した。
- **VkFence の None**: CP2 で決めた「queue しない、または描画のエラー」から、「queue して `implicit` と記録する」に改めた。暗黙の WRITE fence を i915 が待つことを、ソースで確かめたため。
- **TTY の終了コード**: セッションや DRM の装置を失ったら 1。
- **TTY の wl_output**: 今の mode を 1 つだけ広告する(`show_frame` のまま)。コネクタの mode の一覧の広告は、M2 の出力の管理で検討する。
- **M-FENCE-DEVICE**: M2 に回すことを提案した(決まるまでは保留)。
- **手動の gtk4-demo の起動**: 専用のバスに改めた。
- **VT3 で drm_info を実行しない**。状態の写しは sysfs で取る。
- **`open_seat` の署名**(段 B): `open_seat(clock: &impl koke_time::Clock)`。待った時間を測るには今の時刻が要るが、clippy.toml は app の Clock の外で `Instant::now` を禁じ、backend::tty は app に依存できない。上限の 5 秒は calloop の Timer(実時間)で守るので、止まった時計でも待ちは終わる。app は `open_seat(&MonotonicClock)` で呼ぶ。
- **`KmsSession::reset`**(段 B): 2.2 の「`reset_state` を直接」を、seat の pause の印と Smithay の active の印で分ける形に改めた(1.3、14)。
- **`create_surface` のプレーン**(段 B): 面を作る前に、Smithay の最初の primary プレーンが `fencing_supported` の見るものと同じかを確かめる(作った後に捨てると、active の面の Drop が CRTC を切る)。
- **ログの持ち主**(段 B): 「seat active」「kms opened」は `app::tty::run`、「color reset」は `reset_color`、「kms state reset」(DEBUG)は `KmsDevice` の `KmsSession` の実装。
- **`ConnectorFacts::size_mm`**(段 B の統合): 凍結した継ぎ目に物理的な大きさを足し、wl_output が広告する(KMS が報告しなければ 0×0)。
- **TtyApp**(段 B): `output` は Option でない(`Runtime::exit` がアプリごと落とすため)。`TtySession` は純粋なモジュール `app/tty/session.rs`。タイマは 3 つ(pacing、VT 往復、セッション)。`presenter.resume()` の失敗は新しい `LaunchErrorKind::Resume(PresentError)`(終了コード 1)。`ValidationMode::device_validation()` をネストと共有する。
- **`--tty-check` の終わり方**(段 B): 2.5 の手順 8 は `Runtime::exit` の前に終わる形だったが、終了の経路を使う形にした(Display と State を作るが listen しない)。終了の要約、validation と census の検査が効く(きれいなら 0)。

### 12. 段 0 の結果(統合担当、2026-09-30)

段 0 を作業者に任せ、独立したレビューと手直しを経て統合した(`scripts/check.sh` と、ネストの GPU テスト 357 が通った。`unimplemented!` は段階 4 の 14 のファイルにだけある)。段 A の作業者は、ここに書いた継ぎ目と決定に従う。

- features と lock: kokewm-core の Smithay の features に `backend_session_libseat` を足した。Cargo.lock に増えたのは libseat 0.2.4 と libseat-sys 0.2.0 だけ(errno、log、pkg-config は既存)。これ以後、どのビルドもシステムの libseat(0.9.3、pkg-config)をリンクする。check-deps.sh は変えていない: `backend_session_libseat` は禁止の features にない。libseat は Smithay を通した推移的な依存で、libseat の禁止は Smithay に依存しない L0 / L1 の crate だけにかかる。kokewm-core の直接の依存も変わらない。
- 継ぎ目: 段 A の作業者が変えない継ぎ目は次のとおり。`output::drm` の ScanoutChain、DrawnFrame、Queued、ScanoutError、InFence、Fencing、QueuedFrame。`backend::tty` の KmsSession、VtSwitch、TtyError、OutputChoiceError と ModeFacts / ConnectorFacts / OutputChoice。`testkit::tty_journal` の TtyJournal と TtyEntry(記録は呼ばれた時点で行い、失敗した呼び出しも記録する。Flip だけは、フリップが済んだときに記録する)。`OutputRenderState::try_new`(`new` はこれに Infallible で委ねる。失敗しても、先に作った Output の複製(グローバル)は frame を示したままになる)。`ScanoutChain::queue` は、フリップを待っていないときにだけ呼ばれる。守るのは DrmPresenter で、描く前に `Kms(FlipPending)` で断る。チェーンは確かめなくてよく(Smithay の queue_frame はフレームを持ったまま Ok を返し、フリップの後に出す。compositor/mod.rs:2441-2472、:2618-2628)、偽物は panic してよい。`ScanoutError::FlipPending` を返すのは DrmPresenter だけで、チェーンは返さない。継ぎ目を変えるときは統合担当を通す。
- 計画の文面からの変更: (1) `KmsDevice::open<S: Session<Error = libseat::Error>>`。TtyError::Open の source が libseat のエラーだから。(2) TtyError に 3 つを足した。`SeatWait(calloop::Error)`(open_seat の一時のループ)、`Commit(io::Error)`(reset_color の drm-rs の atomic_commit。Smithay には色のプロパティの API がなく、DrmError::Access は crate の外で作れない)、`NodePath { node: DrmNodeId, source: io::Error }`(node_path の失敗。`DrmNode::from_dev_id` の CreateDrmNodeError は io::Error に包み、dev_path が None なら NotFound にする。`NoDisplayGpu` は `primary_node` が None のときだけに使う)。(3) OutputChoiceError に文面を付け、Clone / PartialEq / Eq を足した。(4) `GbmDrmCompositor` の再公開は `#[cfg(test)]` だけ(使うのは contract_tests.rs だけ)。(5) `TtyParts::chain` の型に `ChainBuilder<C>` の別名を付けた(clippy::type_complexity)。(6) `app::stop` と `app::deadline` は、段 0 で中身のない骨格として置いた(7.2 の段 0 は 2.2–2.5 の型を置くため)。ネストからの移動は、段 A の tty-app が行う。(7) testkit の偽物(FakeScanout、FakeKms、FakeVt)は宣言と構築子だけを置いた。形は担当が決める。
- tty-app への決定: `TtyApp::start` と `--tty-check` で `OutputRenderState::try_new(.., parts.chain)` が返す `ScanoutError`(と、`--tty-check` の 1 枚の描画の `ScanoutError`)は、tty-app が `LaunchErrorKind::Scanout(ScanoutError)` を足して包む。終了コードは 1。`TtyError` には入れない(backend::tty は output に依存しない)。`launch_error_exit_codes` にこれも足す。`DeadlineTimer` のタイマのコールバックは `&mut D` しか受け取らないので、`fired()` は `fire` の関数(例: `on_pacing_timer`)が最初に呼ぶ。
- lint: 骨格のモジュールには、モジュール単位の `#![allow(dead_code, unused_variables, reason = "M1a stage 4 skeleton: the <key> worker fills the bodies, then replaces this allow with item-level expects")]` を付けた。対象は app/{stop, deadline, tty, tty/roundtrip}.rs、backend/tty/{node, output_choice, card, pacing, kms, seat}.rs、output/drm.rs、output/drm/kms.rs、testkit/{fake_scanout, fake_tty}.rs。規則: ファイルから `unimplemented!` がなくなったら、担当はすぐにその allow を外す。まだ本番の呼び手がない項目には、項目単位の `cfg_attr(not(test), expect(dead_code, reason = …))` を付ける。これを R-A の前に行う。drm/kms.rs と tty/roundtrip.rs の allow は、親(drm.rs、tty.rs)の allow にも覆われる。子にも置いたのは、ファイルごとに外せるようにするため。ただし roundtrip.rs は段 A で埋まるが、tty.rs の allow が段 B まで残るので、roundtrip の使われない private の補助は tty.rs の allow を外すまで見つからない。error.rs は項目単位の `expect(dead_code)` で、最後の変種を本番で作る者が外す。確かめたこと: allow(dead_code) のモジュールの中で構築しても、その型の `expect(dead_code)` は満たされたままになる。そのため 1.4 の 3 つの expect は、段 B で本番の経路(run → TtyApp → present)がつながった時点で、はじめて満たされなくなる。PresentError::Kms(presenter.rs)と SessionResumed(render_state.rs)は統合担当のファイルにあるので、段 B の統合で外す(または tty-app にその 2 行を消す許可を出す)。
- testkit: TTY の testkit のモジュール(tty_journal、fake_scanout、fake_tty)は `#[cfg(test)] pub(crate)`。`testkit::gpu_fixture` は、gpu-tests の feature で、テストでないビルドにも入るので、そこからは参照できない。TTY の L3 の fixture は `app/tty/gpu_tests.rs`(`cfg(all(test, feature = "gpu-tests"))`)に置く。段 B で gpu_fixture に要るようになったら、統合担当が 3 つの宣言を `cfg(any(test, feature = "gpu-tests"))` に広げる(そのとき、テストでないビルドの dead_code を確かめる)。

### 13. 段 A の結果(統合担当、2026-09-30)

段 A の 4 人(drm-output、tty-backend、tty-app、hdr-probe)の実装と、担当ごとの独立したレビューと手直しを統合した。段 B の作業者は、この節と上の 12 に従う。

**メモリの事故と対策**
- 最初の実行で、レビュー役が作業者の worktree の中でコードを壊して試した変異のテストが、上限なしにメモリを確保し(59 GB、84 GB)、カーネルの OOM killer が 2 回動いてセッションごと止まった(ユーザーの報告「何度も OOM で殺されています」)。今のコードでは、どのテストも 1 秒以内に終わる。
- 対策: `scripts/capped.sh`(systemd-run の user scope で MemoryMax、swap なし、任意の timeout。`--expand-environment=no`)を足し、`scripts/check.sh` と `scripts/check-gpu.sh` は自分を 32G の上限の中で動かす。作業者とレビュー役のテストはすべて `capped.sh` を通す。変異のテストは worktree の写しでだけ行い、写しには別の `CARGO_TARGET_DIR` を使う(cargo は path の package を workspace の根からの相対で hash するので、写しと元が同じ target を共有すると、変異のビルドが元の成果物を上書きする)。
- テストの暴走の歯止め: `TtyJournal::record` は 100 000 件で panic する(`MAX_ENTRIES`)。drm-output の L2 の落ち着くまでの繰り返しは 8 回(`SETTLE_FRAMES`、`SETTLE_DRAWS`)、HDR プローブの偽物は 100 000 回で panic する。

**統合担当が足したもの**
- `drm-ffi = "=0.9.1"` を試験だけの依存にした(kokewm-core の dev-dependencies。Cargo.lock には drm と Smithay を通して既にある)。`drm::control::Mode` を試験で作るのと、card1 の検査の AUTH_MAGIC(0) に使う(CP4 で通常の依存に移した。KmsScanout のマスターの確かめ。18)。
- `testkit::tty_journal::DeviceActive`: KMS の偽物と scanout の偽物が共有する「装置が active か」の旗(Smithay の装置と面が 1 つの旗を共有するのと同じ)。段 B で `FakeKms` と `FakeScanout` がこれを使う。
- `scripts/check.sh` は `scripts/*.sh` に `bash -n` と `shellcheck -x -S warning` をかける。
- `output/presenter.rs` の `PresentError::Kms` の expect を外した(`DrmPresenter` の `OutputPresenter` の実装が作るので、段 A で満たされなくなった。12 の記述を訂正)。

**drm-output**
- `DrmPresenter<C: ScanoutChain>`: フリップを待っている間の present は描く前に `Kms(FlipPending)` で断る。描画の失敗の写像: Render → Render、Exhausted → SwapchainExhausted、それ以外 → `Kms`。変わらないフレームは Skipped。
- fence の分類(`InFence::at_queue`): 完了済みは Signaled。そうでなければ 1 回 export して fd をすぐ閉じる。fd が出れば Pending、None でも今は完了していれば Signaled、None で未完了なら Implicit(それでも queue する。WARN「IN_FENCE_FD is -1; the display waits for the frame's implicit write fence」は queue が成功した後にだけ、`point=` 付きで出す)。
- needs_sync で fence が未完了なら、`Fencing::Unsupported`、ERROR「needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD」(提示部が出す。tty-app は出し直さない)、バッファの age を忘れ、`NonExportableRenderFence`(app は終了コード 4)。`Fencing::Supported` にするのは、needs_sync でないフレームを queue したときだけ。
- GPU の点のないフレームと queue の失敗は、バッファの age を忘れさせる。`resume` は `reset_state` を呼び、pause の前から待っているフリップを片付けない(WARN)。
- `KmsScanout`(`DrmCompositor` の上。primary プレーンだけ、GBM の RENDERING|SCANOUT、XR24 の次に AR24、カーソルとオーバーレイなし、direct scan-out なし)は型検査だけで、装置の上の振る舞いは `--tty-check` と S3a で確かめる。INFO「scanout buffer」の修飾子は 16 進(名前は `drm_modifiers` に名前の関数を足してから。段 B)。
- `FakeScanout<A>`: Smithay の振る舞いを写す(本物の Swapchain とダメージトラッカー、未 queue のフレームの破棄、描画の失敗でバッファを捨てる、modeset の保留中は画面のフレームを出し直す、needs_sync の計算)。`set_fencing`、`set_active`、`fail_next_queue(QueueFailure)`、`queued()`。L2 の 2 つ(点のないフレーム、枯渇)と、出力前に完了した export できる fence の試験は、`tests.rs` の `ScriptedChain` を使う。
- C10: `RecordingRenderer::set_fence_kind(FenceKind)`(`SignaledUnexportable` が既定、`Pipe`、`PendingExportFails`)と `signal_fences()`。
- 試験: 計画 5.2 の L2 の 19 本と、足した 2 本。変異 8 種はすべて意図した試験で落ちた。

**tty-backend**
- `output_choice`: 名前を指定したコネクタは存在して接続済みでなければならない(エラーの文に候補を並べる)。名前がなければ、リソースの順で最初の接続済み。mode は最初の PREFERRED、なければ面積、次に refresh が大きいもの。CRTC は、今の CRTC が `possible_crtcs` にあればそれ、なければ他のコネクタが使っていない最初の可能な CRTC、なければ最初の可能な CRTC。この機械の 144 Hz の mode は、Smithay の式で 143 998 mHz になる(PREFERRED の @60 はちょうど 60 000)。
- `node`: renderD のノードを minor の数で並べる。`node_path` は sysfs と `/dev/dri` の stat だけで、開かない。
- `pacing`(`VblankClock`): 同時に 1 フリップ。vblank で待っている callback に答え、残りの damage を描く。フリップで答えられない callback には、待ち始めから 1 refresh 後に 1 つだけタイマを置く(後の要求で延ばさない)。失敗した present は 16 ms から倍々で 1 秒まで待って再試行し、pause と resume で数を 0 に戻す。見張り: 遅れ(1 秒で WARN)と失い(12 秒で終了)をフリップごとに 1 回ずつ。`on_pause` は、過ぎているかもしれないフリップの期限を返す(app のタイマはすぐ発火させる)。resume で提示部だけが知っていたフリップは、resume から見張り直す。refresh は 1 ms 以上に丸める。
- `card`: `Card(File)` は試験だけ(`#[cfg(test)]`)。`impl From<drm::control::Mode> for ModeFacts`(refresh は Smithay の `Mode::from` と同じ値)と、`in_fence_supported(dev, crtc)`(DRM_CAP_SYNCOBJ と、CRTC の最初の primary プレーンの IN_FENCE_FD。atomic の client cap が要る)。
- 訂正(1.3): drm-rs 0.14.1 の `get_connector(handle, false)` は、modes のないコネクタについて count_modes 0 で問い直すので、DRM のマスターの fd では、そのコネクタの強制のプローブが起きる(drm_connector.c:3355-3361)。`KmsDevice::open` と `--tty-check` は、接続されていない 4 つのポートを 1 回ずつプローブする(画面は変わらない。DDC / AUX の検出)。
- card1 の読むだけの検査(5.4): `KOKEWM_CARD_PROBE=1 cargo test -p kokewm-core --lib -- --ignored --exact backend::tty::card::tests::card1_facts_choose_dp2_on_its_crtc_with_fencing_and_the_policy_modifiers`。Wayfire が active(`/sys/class/tty/tty0/active` が tty2)で、DP-2 の画面が点いているときだけ回す(wlroots は出力を消すと CRTC_ID を 0 にする)。マスターでないことの確かめは、drm-ffi が入ったので AUTH_MAGIC(0) にする(段 B)。
- 試験: 5.1 の純粋な試験と proptest(refresh 0 と late ≥ lost を含む、忙しいループを表す Stall の操作)。`mode_facts_refresh_matches_smithay_output_mode` は drm-ffi が入ったので段 B で足す(用意したコードは `target/tmp-s4a-tty-backend/`)。
- 段 B: `KmsDevice::create_surface` は CRTC の最初の primary プレーンを使う(`in_fence_supported` と Smithay の DrmSurface と同じ)。

**tty-app**
- `app::stop`(`Stop`、`SIGNALS` = INT・TERM・HUP・CHLD、`SessionStop`、`ExitReport`)と `app::deadline`(`DeadlineTimer`)をネストから抜き出した。ネストの振る舞いは変わらない(e2e 81 本が通った)。止まる行と終了の検査の行の target は `kokewm_core::app::stop` になった。
- 終了の要約の行: `INFO kokewm_core::app::stop: exit status=N gpu=idle|timed_out|failed census=ok|failed|unchecked validation_errors=N clients_terminated=N`(`--census-check` なしでは census=unchecked)。`ClientLauncher::terminate_all` は signal したプロセスグループの数を返し、`ExitChecks.clients_terminated` が運ぶ。
- `VtRoundtrip`: activate を数える(セッションの開始を含む)。1–3 回目の activate は `SwitchAt(now + after)`、4 回目以後は `StopAt(now + after)`。`on_timer` は `Option<RoundtripAction>`(`SwitchTo(vt)` か `Stop`)。pause は保留の切り替えと停止を取り消すので、セッションは自分の VT でだけ終わる。
- stats: in_flight の後に vblank_seq、in_fence(pending / signaled / implicit)、modeset(真のときだけ modeset=1)、gpu_done(0 / 1)。`FrameLog::vblank(t, seq: Option<u32>, work, gpu_done)`。
- CLI: `--tty-scale`(既定 1、1/120 の倍数)、`--tty-check`(--run、--socket、--exit-when-clients-exit、--exit-after-frames、--tty-vt-roundtrip を拒む)、`LaunchErrorKind::{Tty, Scanout}`(どちらも終了コード 1)。bin は起動時に `INFO kokewm: kokewm starting build=<id>` を出す(`KOKEWM_BUILD_ID`)。
- `scripts/tty-run.sh`: `--dry-run`、`--build-id`、`--list`、`TTY_RUN_DESKTOP_VT`(エージェントの dry run はこれを設定する。設定しなければ loginctl を呼ぶ)、kokewm に NO_COLOR=1、`kokewm.pid`、scale150 のシナリオ。セッションの状態の写しは、マウントごとに `findmnt --mountpoint`(レビューで直した)。Enter の後、起動の直前にもう一度中断を確かめ、中断なら起動せずに not-started.txt と rc=130 を残す。
- 段 B: `DeadlineTimer::set` は、過ぎた期限をすぐ発火させる(`on_pause` が返しうる)。`RoundtripAction` の配線(SwitchAt と StopAt は同じタイマ)。L3 に、最後の active の期間の pause を含める。tty-run.sh の HDR プローブのビルドの行を、リポジトリの根からの形に直す(下)。

**hdr-probe**(`target/scratch-hdr-probe`。コミットしないスクラッチ)
- 依存: drm 0.14.1、drm-ffi 0.9.1、libseat 0.2.4、rustix 0.38.44、serde_json 1、signal-hook 0.3.18、thiserror 2.0.21(すべてキャッシュから)。ビルド: `flock target/locks/build.lock scripts/capped.sh --mem 8G --timeout 900 -- env CARGO_TARGET_DIR=target/scratch-hdr-probe/target CARGO_BUILD_JOBS=2 TMPDIR=$PWD/target/tmp-hdr-probe-build cargo build --offline --locked --manifest-path target/scratch-hdr-probe/Cargo.toml`。
- `--dry-run --facts <drm_info -j の写し>` は装置を開かずに、記録した事実から要求を組み立てて出す(エージェントと試験が使う。strace で `/dev/` を開かないことを確かめた)。装置を読むだけの `--dry-run` は、5.4 の検査として段 C で回す。
- 終了コード: 0 済んで戻した、1 途中で終わったが戻した、2 使い方、3 戻せなかった(`hdr-restore` を回す)、4 断った(何も commit していない)、101 panic(巻き戻しの間に戻した)。SDR からだけ始める。止める信号は INT、TERM、HUP、QUIT(Ctrl+\)、TSTP(Ctrl+Z)。seat の pause の後の戻しはカーネルが EACCES で断るので、デスクトップと競合しない(終了コード 3 と hdr-restore の案内)。
- 逸脱: 基準の状態で、CRTC に VRR_ENABLED があれば 0 にする(静止画の VRR のちらつきを避ける。戻しは VRR をデスクトップに任せる。デスクトップは commit のたびに書く)。ユーザーが望めば外せる(3 行)。
- S3 の見方: 画像 3 の後に DP-2 が一瞬暗くなるのは、プローブが framebuffer を消した終わりで、SDR への切り替えではない。見るのは 2 → HDR と 3 → SDR の変わり目。

### 14. 段 B の結果(統合担当、2026-09-30)

段 B の 3 人(tty-app、tty-backend、tty-report)の実装と、担当ごとの独立したレビューと手直しを統合した。drm-output は段 B の仕事がなく、worktree を使わなかった。ファイルの重なりはなく、3 つの差分はそのまま当たった。

**統合担当が行ったこと**
- 共有ファイルの依頼: `app::tty::run` の `open_seat()` を `open_seat(&MonotonicClock)` にした。`run` の「color reset」の行を消し、`reset_color` の行(broadcast_rgb と max_bpc を含む)だけにした。
- 満たされなくなった `expect(dead_code)` を 25 個外した。段 A のもの 14 個(node.rs、output_choice.rs、pacing.rs、output/drm.rs)と、tty-backend のもの 11 個(kms.rs 8、seat.rs 2、error.rs の NoDisplayGpu)。`DrmPresenter::fencing` の expect は残る(本番で呼ばれない)。
- INFO「scanout buffer」に `modifier_name=`(`drm_modifiers::name`。知らない修飾子なら欄がない)を足した。tty_report が読む `modifier=0x…` は変えない。
- `ConnectorFacts::size_mm`(KMS の物理的な大きさ、なければ 0×0)を足し、TTY の `Output` が wl_output で広告する(試験 `the_output_advertises_the_connectors_name_and_physical_size`、先に赤を確かめた)。
- tty_report が文面で探す行(fencing、session paused / activated、switching to VT、census after resume、KMS の拒否、scanout buffer、終了の要約)を、tty-app のコードと突き合わせた。`--tty-check` は `KmsScanout::draw` を通るので「scanout buffer」を出し、`SessionStop::conclude` を通るので census は `--census-check` で ok / failed になる。

**tty-app**(`app/tty.rs`、`app/tty/session.rs`、`app/tty/gpu_tests.rs`、stats、cli、entry、selfcheck、tty-run.sh)
- `TtyApp`: `output` は Option でない。タイマは 3 つ(pacing、VT 往復、セッション)。`run` は `open_output`、`open_renderer`、`choose_logged` から成る。最初のフレームは、ループが待つ前の 1 回の `after_iteration` で描く。
- `TtySession`(純粋): activate の失敗を `KmsSession::reset` で 100 / 200 / 400 ms 後に再試行し、その後は終了コード 1。pause は再試行を取り消し、数を 0 に戻す。pause と resume の番号。resume の最初のフリップの 2 秒後の census の比較。`activates_by_reset`: 失敗した activate から、次の pause か成功まで、どの ActivateSession も reset で行う(Smithay の `activate` は、印が立ったままの装置を reset しないため)。
- セッションの意味: 停止の間も、pause は VT 往復とセッションの期限を取り消す。VT 往復のタイマは、active で停止中でないときだけ働く(終了の間に switch_vt しない)。`runtime.completed()` が DeviceLost 以外で失敗しても、取ったフリップはペーシングに伝え、stats の gpu_done を出さない(`FrameLog::vblank` の gpu_done は `Option<bool>`)。
- 終了コード: `LaunchErrorKind::Resume(PresentError)` を足した(1)。WouldBlock / Interrupted 以外の `DrmEvent::Error` は 1。activate をあきらめたら 1。needs_sync、枯渇、9 回続いた失敗、失ったフリップは 4。セッションのための拒否(Inactive、NotMaster)は INFO で再試行し、pause までは失敗の数に入る。
- `--tty-check`: チェーンを作り(TEST_ONLY)、黒い 1 枚を queue せずに描き、面を持つものを落とす前に装置を pause し(`CheckedDevice`。CP4 で `PausedOnDrop` に改めた。18)、`Runtime::exit` と `SessionStop::conclude` で終わる。`run` の信号の源は検査の終了のループに入るので、検査中の INT / TERM / HUP は `Stop::Requested` になる。既知の限界: TEST_ONLY の commit が失敗すると、Smithay は `DrmCompositor::new` の中で active のまま面を落とすので、その場合だけ一瞬暗くなりうる。直すには drm-output(失敗時に面を返す)か Smithay の変更が要る。
- census の pause をまたぐ比較: `selfcheck::STABLE_ACROSS_PAUSE`(clients、surfaces、toplevels、gpu.image.{shm, imported_dmabuf, scene, foreign_target}、vk_smithay.{dmabuf_cache, surface_textures, target_cache})の数と bytes。retire とキャッシュの掃除の後に INFO「census after resume n= changes=[..]」(CP4 で改めた: `foreign_target` と `target_cache` は `STABLE_ACROSS_PAUSE` から `SCANOUT_ACROSS_PAUSE` に移し、増えたときだけ変化とする。写しと比較はどちらも `settled_census`(retire、掃除、retire)で取る。2.5、18)。
- 終了の順序: 出力、KMS 装置(どちらも `into_runtime`)、終了の検査、DRM の源の除去(fd の close)、seat の源の除去(seat を閉じる)。統合レビューで、出力の後に装置を pause するよう改めた(下の「G4a の統合レビュー」)。
- 足したログ: INFO「scanout chain fourcc= modifiers=」「session activated while exiting」「the VT round trips are done」、WARN「KMS refused a frame; retrying」、ERROR「a present failed in a way the TTY does not know」。遅れと失いの行は設定した上限を出す。
- tty-run.sh: HDR プローブのビルドの行をリポジトリの根からの形にした。プローブの終了コードを「next:」の案内にする(3: hdr-restore、4: 何も commit していない、101: 巻き戻しで戻した panic、124 / 137: 戻しを読み返した記録がなければ hdr-restore)。`TTY_RUN_DESKTOP_VT` は VT の番号でなければならない。
- 試験: L3 21 本(fake の KMS と scanout、実 GPU)。変異は段 B で 19/19、手直しで 8/8 が落ちた。試せないもの: `on_drm_error` の WouldBlock / Interrupted(Smithay の AccessError を crate の外で作れない)と、`runtime.completed()` の失敗の app の経路(GpuDevice に失敗の継ぎ目がない。stats の半分は試した)。

**tty-backend**(`backend/tty/{kms, seat, error, card}.rs`、`testkit/fake_tty.rs`)
- `KmsDevice::open`: Session::open → DrmDeviceFd::new → connector_facts → GbmDevice::new → DrmDevice::new(fd, start == AllOff) の順(段 B では DrmDevice::new が GbmDevice::new の前だった。CP4 で GbmDevice::new を前に移した。2.2、18)。コネクタの事実は全体を切る前に読む(memfd を渡す試験で確かめる)。GBM を先に作る順は、試験がなく VT で初めて通る(5.7)。open はログを出さない。
- `create_surface`: コネクタの mode を読み直し、選んだ添字の mode が open のときの ModeFacts と同じときだけ使う(違えば TtyError::Query)。面を作る前に、CRTC の最初の primary プレーン(`card::primary_plane`。`in_fence_supported` が見るもの)と、Smithay の `planes(&crtc).primary` の最初が同じことを確かめる。違えば Drm(PlaneNotCompatible)、primary がなければ Drm(NoPlane)。
- `reset_color`: Colorspace(enum の "Default")、HDR_OUTPUT_METADATA、GAMMA_LUT、DEGAMMA_LUT、CTM のうち既定と違うものだけを、1 回の ALLOW_MODESET の commit で戻す(TtyError::Commit)。INFO「color reset」に Broadcast RGB と max bpc も出す(この行を出すのは reset_color だけ)。駆動中の出力がなければ何もせず、atomic でない装置では WARN を出して触らない。
- `KmsSession`: KmsDevice は seat が pause したかを自分で覚える(`paused`)。`reset` は `Retry::after_failed_activation(seat_paused, device_active)` に従う: pause の間は触らずに DeviceInactive、active の印なら `reset_state`(logind)、印がなければ `activate(true)`(privileged)。それから reset_color。KmsDevice は Drop を持たない。Smithay の書き戻しは、装置が active のまま最後の保持者が落ちたときにだけ走る。終了では出力の後の明示の pause(下の「G4a の統合レビュー」)が、起動の失敗では `PausedOnDrop` の drop(CP4。18)が先に装置を pause するので、どの道でも走らない。
- `open_seat(clock)`: active でなければ一時のループで notifier を dispatch する。上限 5 秒は calloop の Timer で守り、待った時間は注入した Clock で測る。止めるのは最後の事象が activate のときだけで、notifier は `into_source_inner` で返す。ログは出さない。
- `VtSwitch` は libseat のエラーを持つ Session すべてに実装した(LibSeatSession を含む。i32::MAX を超える VT は seat に聞かずに EINVAL)。testkit に `FakeSeat` を足した。`FakeKms` も pause の間の reset を DeviceInactive で断る。`FakeKms` の共有の旗は「装置を使えるか」なので、失敗した activate の後も inactive のまま。
- card: `Properties`(1 つのオブジェクトのプロパティを 1 回で読み、名前で引く)。起動時に数百の GETPROPERTY の ioctl(測っていない)。card1 の検査のマスターの確かめは AUTH_MAGIC(0)(未実行。G4a で回す)。
- 試験: 変異は作業者の 11 種と手直しの 6 種がすべて落ちた。装置に触る成功の経路は型検査だけ(5.7)。

**tty-report**(`crates/kokewm/tests/e2e/tty_report.rs` と `tty_report/{kokewm_log, allowlist, session, flips, run_dir}.rs`、stats_log)
- stats_log は TTY の欄を `TtyFrameLine { frame, flip: Flip }` で読む(FrameLine は変えない。pacing_rules の構造体リテラルのため)。
- 1 つの実行のディレクトリを読み、実行ごとの期待(tty-run.sh のシナリオ表)と照らして PASS / FAIL を出す。要件: 終了コード 0、build の行が BUILD(なければ start.txt の tree:)と一致、終了の要約(status が終了コードと同じ、gpu=idle、census=ok、validation_errors=0。`--tty-check` は要約なしを許す)、許可リスト外の WARN / ERROR 0(calloop の WARN は clients、validation、scale150 だけ。G4a の統合レビューで calloop の WARN を全実行に広げ、Smithay の「Failed to destroy old mode property blob」を足した。CP4 で Smithay の「New screen configuration invalid!:」を、そのフレームのセッションのための拒否の前だけ許す形で足した(2.6、18)。target の読めない行や、クライアントの改行のない出力に続いた行も数える)、needs_sync 0、panic 0、fencing supported=true、scanout の修飾子が `--modifiers` の段の集合に入る、submitted の下限(smoke と pattern は 60、flips600 は 600、他は 1)、pending ≥ 1 かつ implicit 0、in_fence のない submitted 0、gpu_done=0 が 0、来なかったフリップ 0(最後の submitted は除く)、vblank_seq のないフリップ 0、vblank_seq が真に増える、modeset でない行で t_frame_done ≥ t_commit、modeset の数 = 1 + resume の数で全部フリップした、flips600 は取りこぼし 1 % 未満かつ due が modeset 以外の submitted の 90 % 以上(他は記録だけ)、roundtrip は VT 切り替え・pause・resume が 3 回ずつで census after resume changes=[] が 3 回、pause の前にない KMS の拒否 0、kernel.log に flip_done timed out / FIFO underrun / *ERROR* がない、state と session の写しが前後で同じ(CP4 で改めた: state は落ち着いた後の写しで比べる。18)。
- 取りこぼしの判定では、前の行が work_at_done=1 で両方に vblank_seq がある対を数え、modeset の行と、pending のまま resume したフリップ(output::drm の WARN)の行は除く。resume は最初のフレーム以外の modeset で見分ける(stats に resume の印がないため)。
- 実行: `KOKEWM_TTY_RUN=target/tty-runs/<dir>[:<dir>...] cargo test --offline -p kokewm --features e2e --test e2e -- --ignored --exact tty_report::tests::tty_run_report --nocapture`(相対パスはワークスペースの根から。ディレクトリでないものは拒む。各ディレクトリに report.txt を書く。変数がなければ skip)。
- 手で見るもの: 目視、HDR プローブの表、commit からフリップまでの時間の分布、activate から最初のフリップまでの時間、表示のエラー以外の kernel.log。flips600 の 90 % は作業者の選んだ値で、S3 の実測で vkcube の休みが多ければ下げてよい。
- 試験: レビューで「単独で落ちる試験のない条件が 7 つ」と指摘され、手直しで `tty_report_fails_each_broken_condition` に足した。変異 12 種がすべて落ちた。

**ゲート**(統合後): `scripts/check.sh` 通過(807 件、失敗 0)。`scripts/check-gpu.sh -p kokewm-core` 519 件通過(2 件 skip)、`-p kokewm`(ネストの e2e)108 件通過(3 件 skip、ホストの合成の異常なし)。
- card1 の読むだけの検査(5.4、G4a): Wayfire が VT2 で active、DP-2 が点いている間に回して通った。AUTH_MAGIC(0) は EACCES(マスターでない)。DP-2 を今の CRTC で 3840x2160@60(PREFERRED)、DRM_CAP_SYNCOBJ、CRTC の primary プレーンに IN_FENCE_FD、XR24 に LINEAR / 4_TILED / RC_CCS / RC_CCS_CC。
- `TTY_RUN_DESKTOP_VT=2 scripts/tty-run.sh --dry-run s3a` と `s3`: 書き込みなし。失敗した事前の確かめは、エージェントの環境によるもの(VT でない、TTY のログインでない、この VT が 2、被験体が未ビルド、プローブが未ビルド)だけ。実行時のディレクトリの最長は、リポジトリからの相対で 67 文字(絶対パスでは S3a の実測で 71 文字。上限 96)。

**G4a の統合レビュー**(4 つの観点 — セッション、終了、非常時、担当の間の約束 — の読むだけのレビューと、観点ごとの反証役。確かめられた指摘を直した)
- **終了時の書き戻し**(major、3 観点が独立に指摘): Smithay の `AtomicDrmDevice` の Drop は、開いたときの全プロパティ(書き換えられないものと DPMS を含む)を 1 回で commit し、カーネルは必ず EINVAL で断る。そのため正常な実行のたびに ERROR が出て、どちらの判定も不合格にしていた。コンソールは seat を閉じたときの logind の KD_TEXT と fbcon の強制の復元で戻っていた。直し: `TtyApp::exit` は出力を捨てた後で装置を pause する(CRTC は面の Drop で切れ、書き戻しは試みない)。`--tty-check` の TEST_ONLY の失敗でも pause する(`CheckedDevice::surface_lost` を消した。`CheckedDevice` は CP4 で `PausedOnDrop` に改めた。18)。試験: `a_session_exit_turns_the_output_off_then_pauses_the_device`(新、先に赤)、`a_tty_check_whose_test_commit_fails_pauses_the_device`(期待を反転)、`a_session_event_during_exit_does_not_render`(終わりに KmsPause)。1.3、2.2、2.5 の 13、5.7、9 の記述を訂正した。
- **modeset の WARN**(major): 切れた CRTC からの modeset(開始と resume のたび)で、Smithay は mode の blob 0 を消そうとして WARN「Failed to destroy old mode property blob: No such file or directory (os error 2)」を出す。害はないので、両方の許可リストにすべての実行で足した。
- **calloop の WARN**(minor 2 件): 同じ dispatch で事象を持つ源を消すと出る(fd の callback が期限の来た `DeadlineTimer` を置き換えるとき、`FenceWait` の出発と fence が同じ回に来たとき。CP3 の weston-simple-dmabuf-feedback の WARN もおそらくこれ)。事象は捨てられるだけで害はないので、許可をすべての実行に広げた。
- **信号で終わった実行**(major): Ctrl+C、pkill、ssh、エージェントの停止で kokewm が終わると、終了コード 0 で合格になりえた。tty_report は `exiting on a signal` があれば不合格にし(試験に足した)、tty-run.sh はそれを見て警告し、シナリオを止める。
- **非常時の案内**(critical、tty-run.sh と 8.0): 「Alt+SysRq+R の後に Ctrl+C」は VT3 が出ているときだけと明記した。VT2 で押すと、その後の Ctrl+C が Wayfire とアプリに SIGINT を送るため。roundtrip の説明にも、デスクトップが出ている間は Ctrl+Alt+F3、ssh、エージェントだけと足した。
- tty-run.sh の小さな直し: プロンプトの前に溜まったキーを捨てる。プロンプトでの Ctrl+C はすぐ終わる。Ctrl+Z と Ctrl+\ を無視する。被験体のバイナリにビルドの ID が入っていることも確かめる(再ビルドの失敗で古いものを走らせない)。セッションの写しは実行ファイルで数える(コマンドラインに名前を含むだけのプロセスを数えない)。`check` では「3 枚のモニタが消える」を出さない。foot はユーザーのシェルと rc を読まない `sh -c` を走らせる(rc が gpg-agent や tmux に触れうるため)。
- 退けた指摘: ビルド ID が commit で変わる(実際に変わるが、変わるべきもの。BUILD は最後に作る)、libseat のログが kokewm.log に入らない(libseat-rs の log の橋は C の shim の feature が要り、M1a では見送る)。
- 直しの後のゲート: `scripts/check.sh` 通過(807 件)、`scripts/check-gpu.sh -p kokewm-core` 520 件通過。ネストの e2e は変えたコードを通らないので回していない(CP4 のゲートで全部を回す)。
- 残した指摘(minor): 終了の 1 回の dispatch の後に来た停止の信号は、`Signals` を落とすときに既定の動作で kokewm を終わらせる(要約の status と終了コードが食い違い、tty_report はそれで不合格にする)。Ctrl+\ は kokewm を既定の動作で終わらせる(SIGNALS に QUIT はない)。

**残る課題**(S3a / S3 で初めて見えるもの、または後で直すもの)
- 装置の上の振る舞いは 5.7 のとおり、`--tty-check` と S3a が最初の実行。
- logind が master を落としてから pause を届けるまでが 3 秒ほどを超えると、拒否が 8 回の上限に達して終了コード 4 になる。S3 の roundtrip で実際の時間を見る。
- libseat が Disable なしに Enable を 2 回送るか(tty-app の reset の経路)は S3a / S3 で初めて見える。
- 起動中(seat の待ち最大 5 秒、GPU、KMS、TEST_ONLY)の信号は、ループか検査の終了の dispatch まで保留される。
- `DrmPresenter::fencing()` は本番で使われない(expect は満たされたまま)。

### 15. S3a の結果(2026-09-30)

ユーザーが VT3 で `scripts/tty-run.sh s3a` を実行した(ビルド `7b513039a978-1eaf456b39f2-b14af4aecb28`、debug)。詳しくは `docs/research/evidence/tty-s3a/README.md`。

- **合格**(7.4): 6 回とも終了コード 0、tty_report は 6/6 PASS。許可リストの外の WARN と ERROR は 0、`fencing supported=true`、IN_FENCE は pending 7169 / signaled 1 / implicit 0、修飾子は 4 段とも見込みどおり、`kernel.log` に i915 の異常なし、状態とセッションの写しは前後で同じ。ユーザーの目視: 全部ちゃんと動いていて、フレーム落ちもない。
- **時刻**: 取りこぼしは待たれていたフリップ 7155 回で 0。present の CPU 時間は中央値 0.39 ms(vkcube)、最大 1.43 ms、GPU の余りは最小 15.07 ms。測った refresh は 59.9959 Hz。**S3 も debug ビルドで行う**(9 の基準 1 % に対して 0 %)。S3 の重いクライアントで余裕を見直す。
- **5.7**: S3a で見える項目はすべて確かめた。見えないもの(pause と activate と reset、switch_vt、VT 往復、HDR、4 つのクライアント、validation)は S3 で見る。`reset_color` の ALLOW_MODESET の commit は、色のプロパティが既定だったので走らず、偽物でだけ確かめたまま(S3 でも走らない見込み。max bpc は Wayfire の残した 8)。
- **S3a の後に直したこと**(G4b の前): tty-run.sh の要約の「largest step」を tty_report の取りこぼしの定義にした。tty_report の「ended by a signal」の表示を「not ended by a signal」にした。S3 の往復のために、Smithay の seat の DEBUG と、実行ごとの `desktop.log`(logind と Wayfire の DRM、seat、出力の行だけ)を足した。7.4 の gpu_done、2.6 の vblank_seq の記述、14 のパスの長さを訂正した。
- **記録だけ**: 起動の 0.9 秒のうち 676 ms は接続されていないポートの強制のプローブ(S3 で、ほぼすべてが DP-3 の AUX のタイムアウトと分かった。17)。終了の要約の後に約 1 秒(fbcon の復元と考えられる)。HDMI / DP の音声が実行のたびに一度消える(wireplumber)。VT3 のログインは開いたまま。

### 16. 段 C の結果(統合担当、2026-10-01)

**HDR プローブ**
- ビルド(4 の手順、8G の上限)とプローブ自身の試験 104 件が通った。
- 実機の `--dry-run`(5.4。Wayfire が VT2 で active、DP-2 が点いている間): 終了コード 0、「no seat, no master, no blob, no commit」。読んだ事実:
  - DP-2 はコネクタ 521、CRTC 151(今の CRTC)、プレーン 35、3840x2160@60。
  - 始めの値: Colorspace Default、HDR_OUTPUT_METADATA なし、max bpc 8(範囲 6–12)、Broadcast RGB Automatic、GAMMA_LUT / DEGAMMA_LUT / CTM なし、**VRR_ENABLED=1**(Wayfire が DP-2 で VRR を使っている)。
  - EDID の HDR の静的メタデータ: EOTF は SDR、HDR ガンマ、PQ。最大 1107.1 cd/m²、フレーム平均の最大 972.2、最小 0.1064。
  - 基準の commit は 17 個の書き込み(VRR_ENABLED を 0 にする。13 の逸脱)。TEST_ONLY は 5 通り × ALLOW_MODESET の有無。戻しは Colorspace、メタデータ、max bpc の 3 つ(VRR はデスクトップが commit のたびに書く)。
- 安全のレビュー(4 の 9 と 5.4。読むだけのレビューと反証役): 戻しの経路(正常、INT / TERM / HUP / QUIT / TSTP、Drop のガード、panic、60 秒の上限、tty-run.sh の TERM)、`--dry-run` の守り、触るもの(DP-2 の CRTC、コネクタ、primary プレーンだけ)、画像の値(148/255 まで)は正しかった。確かめられた指摘(すべて minor)を直した。
  - 実行の前に出す抜け方が kokewm のものだった。VT の切り替えと SAK はプローブの戻しを失わせる。プローブ用の抜け方を出し、8.0 にも足した(エージェントの停止の経路はプローブには使わない)。
  - 画像 3 の後の暗転は、プローブが画像を外すため(SDR への切り替えではない)。hdr-probe-commit の説明と 8.2 の手順 4 に書いた。
  - 終了コード 101、124、137 などの案内は、ログに「restore ok」(読み直した戻し)があるかで決めるようにした。hdr-restore の 0 の案内は、max bpc と VRR をデスクトップに任せると書く。
  - logind が pause を届ける前にマスターを落とす間の EACCES は、TEST_ONLY の答えとして記録せず、seat の pause として止める(`master_lost`。試験 2 本を先に赤で足した。プローブの試験は 106 件)。
  - 退けた指摘: VRR を切って測る TEST_ONLY の答えは VRR ありの出力に当てはまらない、という指摘(i915 の fastset の比較は、この 3 つのプロパティについて VRR に依らない)。

**文書**(書き手と、コードに照らす確かめ役を分けた)
- ADR-016「TTY バックエンド(M1a)」を草案として書いた(M1a の完了で承認済みにする)。ADR-015 と ADR-011 に段階 4 の追記を足した。確かめ役の 16 の指摘をすべて直した(CRTC の選び方、`reset_color` の時期、終了コード 4 と 1 の原因の一覧、拒否も連続の失敗に数えること など)。
- `docs/architecture.md` に段階 4(`backend::tty`、`output::drm`、`app::tty`、`app::stop`、`app::deadline`、stats、CLI、testkit、`tty-run.sh`、`tty_report`、テスト、ゲート)を書いた。確かめ役の 11 の指摘をすべて直した(`試験` の語を `テスト` にそろえた)。
- ADR-007 に libseat 0.2.4 の固定を足し、「後に回すこと」の M2 に M-FENCE-DEVICE を足した。

**G4b**(7.3)
- S3a に合格した(15)。往復と台帳の L3 が通る(`scripts/check-gpu.sh -p kokewm-core` 520 件)。`tty_report` が S3a のデータで動いた。HDR プローブの `--dry-run` が通り、安全の手順をレビューした。`--dry-run s3` を確かめた(6 つの実行の説明、抜け方、コマンド。foot は rc を読まない `sh -c`、`KOKEWM_LOG` に seat の DEBUG)。`scripts/check.sh` は 807 件通った。被験体は、この節を含む木で作り直してから、事前の確かめ(ビルドの ID と、実行ファイルに入った ID)が通ることを確かめる。

### 17. S3 の結果(2026-10-01)

ユーザーが VT3 で `scripts/tty-run.sh s3` と、`hdr-probe-commit` を 2 回(モニタの HDR 設定をオフとオンで)実行した(ビルド `7b513039a978-9a20c98e76a6-0f538db25d1f`、debug、CP4 のレビューの前の木)。詳しくは `docs/research/evidence/tty-s3/README.md`。

- **合格**(7.4): 8 回とも終了コード 0。tty_report は 7 / 8 が PASS。flips600 の FAIL は表示の状態の写しの時機だけで(下)、flips600 の条件(submitted 602 ≥ 600、待たれていたフリップ 99.5 % ≥ 90 %、取りこぼし 0 < 1 %、gpu_done、implicit 0)はすべて満たした。roundtrip は VT 切り替え、pause、resume が 3 回ずつで `census after resume changes=[]` が 3 回、終了は VT3 の上。validation は validation の行が 0。clients は 4 つの窓が出た(目視)。HDR プローブの表と答えを記録した。セッションの写しはすべて同じ。
- **ユーザーの目視**: 全部ちゃんと動いた。flips600 は滑らか、clients は崩れなし、scale150 の大きさと文字はデスクトップと同じくらい、roundtrip は戻るたびに立方体が回った。HDR は画像 2 で HDR になり、変わり目で約 3 秒暗くなった(モニタの再同期)。
- **時刻**: 待たれていたフリップ 14,352 回で取りこぼし 0。present の CPU 時間は、4 つのクライアントで中央値 0.55 ms、validation で 2.37 ms(最大 4.74 ms)。GPU の余りは 11.6 ms 以上。debug ビルドで十分。4 つのクライアントの負荷は、weston-simple-dmabuf-feedback が自分で終わるので各実行の最初の約 3 秒だけ。
- **セッション**(段 B の残りの答え): Disable なしの 2 回目の Enable はなかった。logind がマスターを落としてから pause を届けるまでは 7.4 ms 以内で、その間の EACCES は 3 回の往復で 1 回(連続の失敗の上限 8 に対して 1)。pause をまたいだフリップ(2 回)は pause の間にイベントが届いて片付いた。activate の失敗と再試行はなかった。resume の modeset のフリップは activate の 54–56 ms 後。
- **HDR**(4 の問い): TEST_ONLY は 5 通りとも ALLOW_MODESET が要る(max bpc 10 だけでも)。drm.debug では、i915 は fastset にせず、どれも full modeset を強制した(10 bpc はリンクを HBR3 に変え、Colorspace だけでも infoframe と VSC SDP が変わる)。実際の切り替えはパイプが 41 ms 消えるリンクの学習し直しで、フリップまで 119–125 ms。M1b の HDR の切り替えは、毎回 modeset と数秒の暗転を前提にする。デスクトップの 143.998 Hz の mode での HDR(DSC の要否)は試していない。
- **flips600 の表示の状態**: 終了の 0.5 秒後の 1 回だけの写しで、HDMI-A-2 が disconnected / disabled と読めた(6.9 秒後の次の実行の前には戻っていた)。DP-3 と HDMI-A-2 は同じポート(DDI C)で HPD を共有し、そこに AV アンプがつながっている(起動のたびの 676 ms は DP-3 の AUX のタイムアウト)。kokeWM は HDMI-A-2 に触らないので kokeWM の不具合ではないが、HPD の出来事の記録がないので原因は確かめきれていない。直し: 写しは落ち着くまで待って取り、最初の違いは注記にする(CP4)。次の TTY のセッションの前に、DRM の hotplug の uevent の記録を検討する。
- **S3 を受け入れのセッション 2 に数えるか**(決めること 8): S3 は CP4 のレビューの前のビルドで走った。CP4 の修正が S3 で通った経路を変えるかを見て、ユーザーと決める(CP4 の結果)。→ 決定: S3 と S3b を合わせて数える(19)。

### 18. CP4 のレビューと修正(2026-10-01)

**レビュー**(7.3 の 5 観点: 資源の寿命と同期、KMS とセッション、設計原則、テストと文書、異常への耐性。観点ごとに反証役)。確かめられた指摘は 8 つ(major 2、minor 6)。退けたもの: 設計原則の 4 つ(KmsSession の約束、色の方針の置き場所、層の規則の検査、許可リストの二重化)、pending のまま resume したフリップの WARN で不合格にすること(意図どおり)、要約と tty_report の取りこぼしの数の定義の違い(この機械では差が出ない)。

**直したこと**(3 人の作業者が worktree で、テストを先に書き、独立のレビューと手直しを経た)
- **app**(`app/tty.rs`、`app/tty/gpu_tests.rs`、`app/selfcheck.rs`、`testkit/fake_scanout.rs`、`output/drm.rs` の文書)
  - 起動の失敗でも装置を pause する(minor): `CheckedDevice` を `PausedOnDrop<K: KmsSession>` にし、`KmsDevice::open` の直後から `TtyApp` の終わりまで装置を持つ。drop で、前の activate / reset の後にまだ pause していなければ pause する。`TtyApp::run_session` を足し、停止の源、seat、DRM の源、listen、serve のどこで失敗しても `Stop::Fatal` と同じ終了の経路を通る(停止の源を先に入れるので、それより前に来た信号も終了の dispatch が扱う)。
  - 試験のなかった 3 つの失敗の経路(major): バッファの枯渇(終了コード 4)、描画の失敗(WARN で再試行)、resume の失敗(終了コード 1)。`FakeScanout::fail_next_draw(DrawFailure::{Exhausted, Render})` と `fail_next_resume()` を足した。
  - セッションの端の試験(minor): active の間の 2 回目の activate、VT の切り替えの失敗、realtime の vblank の時刻。census が変化を見つける側の試験(minor)。
  - census の誤検出(minor): resume の `reset_buffer_ages` が画面の slot を捨てうるので、`gpu.image.foreign_target` と `vk_smithay.target_cache` は増えたときだけ変化とする(`SCANOUT_ACROSS_PAUSE`)。pause の写しも resume の後の比較も `settled_census`(retire、キャッシュの掃除、retire)で取る。
  - 試験は L3 13 本と単体 5 本を足し、変異 14 種がすべて落ちた。`scripts/check-gpu.sh -p kokewm-core` は 538 件。
- **kms**(`output/drm/kms.rs`、minor): pause の前にマスターを失った modeset の commit は、Smithay の TEST_ONLY の失敗(`TestFailed`、errno なし)になる。`TestFailed` のときだけ面の fd に AUTH_MAGIC(0) を送り、断られれば(マスターでない)`NotMaster`(セッションのための拒否、INFO)、そうでなければ `Kms`。`drm-ffi` を kokewm-core の通常の依存に移した(`check-deps.sh` も)。render node が AUTH_MAGIC を断ることを確かめる GPU の試験を足した。
- **oracle**(`scripts/tty-run.sh`、`tty_report`)
  - 終了の後の表示の状態の写し(major): 0.5 秒ごとに取り直し、前と同じになるか 15 秒たつまで待つ。最初の写しが違えば、落ち着くまでの時間と共に `state-after-first.txt` に残し、tty_report は注記にする(判定は落ち着いた写しで行う)。
  - Smithay の WARN「New screen configuration invalid!:」は、kokewm_core の次の行がそのフレームのセッションのための拒否で、その後に pause が続くときだけ許す(`session::before_a_refusal_for_the_session`)。
  - 変異 6 種がすべて落ちた。
- **統合担当**
  - `KmsDevice::open` は GBM の装置を `DrmDevice::new` の前に作る(AllOff の reset を commit した後に失敗しうる手順を残さない。app の作業者のレビューの指摘)。
  - `tty-run.sh` は実行ごとに、カーネルの DRM の uevent(`udevadm monitor --kernel --subsystem-match=drm`)を、実行の直前から状態が落ち着くまで `hotplug.log` に残す。要約に hotplug の数を出す(17 の HDMI-A-2 の件を確かめるため)。

**ゲート**(統合と文書の更新の後): `scripts/check.sh` 818 件、`scripts/check-gpu.sh`(koke-gpu、koke-render、kokewm-core)791 件、ネストの e2e 112 件、すべて通った(ホストの合成の異常なし)。文書は書き手と、コードに照らす確かめ役を分けて更新した(確かめ役の指摘 28 をすべて直した)。

**残した課題**(minor、記録だけ)
- seat の源やシグナルの源そのものを入れるのに失敗したとき(epoll_ctl の失敗)は、calloop が源を返して落とすので、seat や信号の扱いが終了より先に終わる。
- `run()` の seat と DRM の源の順は、本物の seat と装置を開くので、試験がない(レビューとコメントだけ)。
- `KmsScanout` の各呼び出しが面の fd に AUTH_MAGIC を送る配線は型検査だけ。マスターを失った modeset が INFO になることは、VT 往復で時機が合ったときだけ見える。
- `tty-run.sh` の落ち着きの待ちと hotplug の記録は、偽物の写しで試しただけで、VT の上ではまだ動いていない。

### 19. S3b の結果と受け入れのセッション 2(2026-10-01)

ユーザーが VT3 で `scripts/tty-run.sh flips600 roundtrip` を、CP4 のコミット 633b143 そのもののビルド(`633b143beb5b-e3b0c44298fc-e3b0c44298fc`、debug)で実行した。詳しくは `docs/research/evidence/tty-s3b/README.md`。

- **合格**: 2 回とも終了コード 0、tty_report PASS。flips600 は取りこぼし 0(598 回)。roundtrip は VT 切り替え、pause、resume が 3 回ずつで `census after resume changes=[]` が 3 回。ユーザーの目視はふつうに動いた。
- **落ち着きの待ちと hotplug の記録**(18 で足したもの)が実機で動いた。flips600 の終了の後の最初の写しは HDMI-A-2 を disconnected と読み、3.1 秒で落ち着いた。`hotplug.log` は、kokeWM が HDMI-A-2 を消すたび(開始の AllOff と activate ごとの `reset_state`)の 8.3–13.1 秒後に、HDMI-A-2 の HPD の揺れ(uevent 4 つ)を記録した。AV アンプの振る舞いで、kokeWM には影響しない。**S3 の flips600 の FAIL は、この揺れを 1 回だけの写しが拾ったもので、kokeWM の不具合ではないと確かめた**。
- **roundtrip の取りこぼし 2 回**(4773 回のうち 0.04 %。往復では記録だけ): resume の 3–4 フレーム後で、present が 11.5 ms と 18.5 ms。S3 と合わせた 6 回の resume のすべてで、遅れは Wayfire が遅れて最後の出力を片付ける行(「disabling output: DP-4」、Disabling seat の約 0.3 秒後)の 0.9–6.4 ms 後に始まる。デスクトップの側の出来事で、kokeWM の resume の経路(バッファの作り直しは 0.4–0.6 ms で +1 フレームに固定)ではない。CPU、ロック、GPU のどれを待ったかは未確定で、M1b で計測する(README)。
- **決めること 8 の決定**(ユーザー、2026-10-01): **S3 と S3b を合わせて、受け入れのセッション 2(TTY)に数える**。受け入れの TTY の条件(4 つのクライアントが IN_FENCE 付きのフリップで表示される、needs_sync による提示失敗 0、Wayfire との VT 往復 3 回の後も台帳が基準線に戻る)と、TTY での validation の実行(受け入れ 5)を満たした。

## 段階 5 の実装計画(第 9 版)

受け入れの 8 項目と、前の段階から段階 5 に回した項目を、5 つの観点の読み手と完全性の批評役で洗い出した(`target/stage5-map.txt`。読むだけ)。この計画は、その結果から作り、3 観点(完全性、技術、進め方と設計)の Claude レビュー班と反証役のレビューを経た(確かめられた指摘はすべて反映した)。

### 0. 要約

- 受け入れの多くは、段階 1–4 のテスト、e2e、ユーザーのセッション(CP3 の Wayfire、S3 と S3b)で満たしている。
- 段階 5 で残るもの:
  - 計測(受け入れ 7): 4K FP16 の GPU 時間と帯域、P2 の遅延。どちらも一度も回していない。
  - 開閉 50 回(受け入れ 1 と 6): `nested_acceptance_clients_churn` を一度も回していない。
  - リークの確かめ(受け入れ 6): kokewm の終了で Vulkan のデバイスが本当に壊されることを確かめるものがない(壊されなければ、オブジェクトトラッカは何も言わない)。gpu-allocator のリークの報告は `log` に出て、どこにも届かない。
  - 許容差の抜け(受け入れ 4): バイリニアの縮小(小数スケールの出力でクライアントの scale 2 を縮める、M1a が実際に使う経路)を、GPU で参照と比べていない。
  - ユーザーのセッション: Wayfire でのネストの確認(「M1a 完了時」。gtk4-demo と weston-simple-dmabuf-feedback は kokewm の下で Wayfire に一度も出ていない)と、TTY の受け入れのセッション 3。
  - ADR と文書の確定(受け入れ 8): ADR の草案と M1a の追記の照合とステータス、`architecture.md`、設計書(needs_sync、fastset、見積り)の食い違い。
  - CP5 のレビュー、コミット、証拠の保存。
- 期間: 作業日で約 5–7 日(CP5 のレビューと修正に 1–2 日。決めること 5 で C なら +1 日)と、ユーザーのセッション 2 回(Wayfire 15–20 分、TTY 30–45 分)。`main` へのマージは 2026-10-05 20:37 以後の Codex のレビューの後。

### 1. 受け入れの対応

| 受け入れ | 状態 | 残り(下の作業) |
|---|---|---|
| 1 ネスト: 4 つのクライアント(エージェント) | 満たした(`nested_acceptance_clients`、gles2 と vulkan) | — |
| 1 ネスト: 4 つのクライアント(ユーザー、Wayfire) | 一部(CP3 は foot と vkcube だけ、CP3 のビルド。修飾子の段は S2 のスパイクだけ) | U1、H2 |
| 1 リサイズとスケール、1:1 の画素、P1 / P2' / P3 / P4、SIGTERM | 満たした(`nested_churn`、`nested_pattern`、`nested_pacing`、`nested_exit`)。P2' と P3 は統合担当が改めた定義(逸脱 9) | — |
| 1 開閉 50 回 | 未実施(`#[ignore]`、gles2 だけ) | L5、R |
| 2 TTY(セッション 2・3) | セッション 2 は S3 + S3b(19)。セッション 3 は未定 | U2 |
| 3 修飾子 | 満たした(GPU テスト、fast clear、`nested_modifier_matrix`、MC_CCS を使わない) | H5(MTL の MC_CCS の名前) |
| 4 正しさ | ほぼ満たした。バイリニアの縮小が抜けている | L3、L4 |
| 5 validation | 満たした(TTY は S3 の validation の実行) | U2 で CP5 のビルドでもう一度 |
| 6 リーク | 一部(台帳は満たした。デバイスの破棄とアロケータの報告がない) | L1、L2、L5 |
| 7 計測 | 未実施 | M1、M2、M3、R |
| 8 品質ゲートと文書 | CP5 のゲート、ADR の確定、文書の食い違い | D1–D6、CP5 |

### 2. 作業

作業者はそれぞれ worktree を持つ(段階 4 と同じ規則: テストを先に書き赤を見る、`scripts/capped.sh` の上限、変異は写しでだけ、`/tmp` に書かない、デバイスとデスクトップに触らない)。worktree は、この計画のコミット(3 の 2)から作る。独立のレビューと手直しを経て統合する。

#### 2.1 担当とファイル(重ならない)

| 担当 | ファイル |
|---|---|
| 統合担当(先に置く) | koke-gpu の `GpuDevice::destroy` の公開(L1 の継ぎ目)、`app/selfcheck.rs` と `app/stop.rs` の `ExitChecks` / `FailedChecks` / `ExitReport` の新しい欄(L1)、`drm_modifiers.rs`(H5)、`scripts/check-gpu.sh`(H1)、`crates/kokewm/tests/e2e/kokewm.rs`(M2 の `Launch::validation` と L1 の `exit_check_failures`)、`tty_report`(H4 と L1 の要約の検査)、lib.rs と mod.rs |
| measure | `koke-gpu/src/testing/env.rs`(`for_timing`)、`koke-render/tests/gpu_tests.rs`(M1)、`kokewm-core/src/app/shm.rs` の試験のモジュール(M3)、例外として e2e の `nested_session.rs`、`nested_pacing.rs`、`pacing_rules.rs`(M2) |
| leak | `koke-gpu/src/device.rs` と crate 内の GPU テスト(L2)、koke-gpu の GPU テストの新しいファイル(L6)、`koke-render/src/reference/compare.rs`(L3)、`kokewm-core/src/app/{runtime.rs, gpu_tests.rs}`(L1 の配線、L3、L4)、`kokewm-core/src/output/nested/gpu_tests.rs`(L4)、例外として e2e の `nested_clients.rs`(L5) |
| harness | 例外として `scripts/nested-run.sh`(H2、新規)と `scripts/tty-run.sh`(H4)、`kokewm-core/src/backend/nested/host.rs` と `app/stats.rs` と `app/nested.rs`(H3) |

作業者は、足した試験の名前を統合の前に 4.1 に書く。

#### 2.2 計測(担当 measure)

- **M1 4K FP16**(受け入れ 7): `koke-gpu` の testing に `GpuTestEnv::for_timing`(validation を切る。`#[ignore]` の計測だけが使う。台帳の基準線の検査は残す。逸脱 1)。`measure_4k_fp16_frame`(koke-render の GPU テスト)を書き直す: 3840x2160、全面ダメージのシーン(clear + テクスチャ 8 枚)と encode、30 フレームの暖機の後に、(a) 1 フレームずつの 600 フレーム(CPU の記録時間と、`finish()` を呼ぶ直前から signal までの時間。後者は GPU 時間の上限)、(b) 2 フレームを並べて流す 600 フレーム(間隔)。読み書きのバイト数から帯域を見積もる。結果は `target/gpu-artifacts/measure_4k_fp16_frame/result.txt` に、装置、ドライバ、ビルドの profile と共に書く。比べる予算(60 Hz と 144 Hz のフレーム時間に占める割合)を先に書いておく。
- **M2 P2**(受け入れ 7): e2e の `Launch` に validation の設定を足し(既定は fatal。統合担当)、`nested_pacing_p2_latency` は validation を切って `--census-check` は残す(逸脱 1)。`pacing_rules` に frame done から描き始めまで、描き始めから commit までの分け方を足す(純粋、テストを先に)。報告は min / p50 / p99 / max、数、ホストの周期、ホストのレンダラ、最大の in_flight。ANV が import した BO に無関係な読みの fence を付けること(CP1.5)は、ホスト側の直接の待ちとしては P2 に出ないが、in_flight の上限を通して間接に出うるので、分けた遅延と in_flight と合わせて読む。
- **M3 shm の読み**(ADR-014 追記 1 の見直しの条件): `#[ignore]` の `measure_proc_self_mem_read_4k`(4K の 1 面 33.2 MB を `PoolMemory` で読む速さを `copy_from_slice` と比べる)。ボトルネックなら ADR-014 追記 1 の代替案に切り替えるかをユーザーと決める。
  - CP5 の候補 2(2026-10-01): 9 の 13 で代替案に切り替えたので、`measure_proc_self_mem_read_4k` を `measure_shm_copy`(本番の `copy_rows` を 3840x2160 と 5120x2880 の memfd のプールから)に置き換えた(12)。

#### 2.3 リークと正しさ(担当 leak と統合担当)

- **L1 デバイスの破棄**(受け入れ 6): 統合担当が先に、koke-gpu に公開の `GpuDevice::destroy(self) -> Result<(), GpuDevice>` を足す(doc コメント付き。まだ持ち手があれば Err でデバイスを返す。今の `pub(crate)` の `try_destroy` と、testing だけの `expect` を置き換える。ADR-014 決定 6 に追記)。`ExitChecks` に独立の欄、`FailedChecks` と `ExitReport` に対応する欄を足し、要約の行に `device=destroyed|kept` を出す。leak の担当が `Runtime::finish` を配線する: 最後の持ち手を落として `destroy` し、Err(どこかがハンドルを持ち続けている)なら ERROR を出して、`--census-check` のときに終了コード 3(census の失敗と同じ)にする。わざとハンドルを残す負の対照と正の場合のテストを先に書く。ERROR の文は e2e の `exit_check_failures` と tty_report の要約の検査が拾う(両方のテストを足す)。ネストと TTY の両方の終了が通るので、TTY のセッション 3 が要る(U2)。逸脱 5。
- **L2 アロケータのリーク**(受け入れ 6、ADR-014 決定 6): `DeviceShared` の Drop で、アロケータを落とす前に gpu-allocator の報告を取り、割り当てが残っていれば専用の id_name(`koke-gpu-allocator-leak`)の ERROR として診断に数える(GPU テストの `finish` と kokewm の `validation_errors` が落ち、終了コード 2 に含まれる)。負の対照は koke-gpu の crate 内の GPU テスト(G0 と同じ形。`pub(crate)` のアロケータから確保して解放しない)にし、公開のフックは足さない。逸脱 6。
- **L3 バイリニアの縮小**(受け入れ 4、許容差「最大 2、平均 0.25 以下」): `koke-render` の比較に `Tolerance::FILTERED` を足し、scale 2 のクライアントを scale 1.5 の出力に縮めて描く GPU テストを参照と比べる。比べるのは窓の部分だけを切り出したもの(出力全体で平均すると、背景の完全な一致で平均の上限が意味をなくすため)。今の拡大のテストにも同じ切り出しを入れる。
- **L4 失敗時の画像**: `app/gpu_tests.rs` と `output/nested/gpu_tests.rs` の比較が、失敗時に expected / actual / diff の PPM を書く(許容差の節の決まり)。
- **L6 M-ALIAS**(決めること 4 で (a)): koke-gpu の GPU テストで、別のデバイスが fast clear した RC_CCS と RC_CCS_CC の BO を、読み取りだけで 2 回ずつ import して同じ submit でサンプルし、独立の読み手で読み戻して validation 0 を確かめる(`SecondDevice::produce_fast_cleared` など今の testing の API を使う。testing に足すものが要れば統合担当に頼む)。結果を ADR-015 追記 2 に書く。
- **L5 開閉 50 回**(受け入れ 1 と 6): `nested_acceptance_clients_churn` の終わりに clients.log の protocol error が 0 であることを足し、ホストごとに分ける(`nested_acceptance_clients_churn_gles2`、`_vulkan`。nextest の 15 分の上限のため)。回すのは R。

#### 2.4 道具と小さなコード(担当 harness と統合担当)

- **H1 証拠と ID**(統合担当): `scripts/check-gpu.sh` が e2e の被験体を `KOKEWM_BUILD_ID`(木の ID)付きで作る。CP5 のゲートと R の要約を `docs/research/evidence/m1a-acceptance/` に置く(target/ の片付けの前に)。
- **H2 ネストの実行の台本**(U1 のため): `scripts/nested-run.sh`。ユーザーの Wayfire の上で kokewm を動かす。
  - kokewm には、ホストへの接続に `WAYLAND_DISPLAY=$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY`(絶対パス)、実行のディレクトリの `XDG_RUNTIME_DIR=<run>/rt`(専用のバスと kokewm-N のソケット)、`-u DISPLAY -u WAYLAND_SOCKET`、`VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json` を渡す。クライアントは kokewm の環境を受け継ぐ(専用のバス。サービスのディレクトリなし)。
  - クライアント: foot はユーザーの rc を読まない `sh -c`、`GTK_A11Y=none gtk4-demo`、`vkcube --wsi wayland`、weston-simple-dmabuf-feedback は回数を限って繰り返す(`for i in $(seq N); do weston-simple-dmabuf-feedback || exit; done`)。
  - `--validation fatal --census-check --stats`、`KOKEWM_LOG=debug`、ビルドの ID の確かめ、実行のディレクトリ、操作の時刻を残す `steps.log` の補助、TSTP と QUIT の無視、要約(WARN / ERROR は tty-run.sh の ALLOWED の calloop の WARN を除いて数える)。
  - `--dry-run` は何も起動せず(kokewm、dbus-daemon、クライアント)、何も書かず、ホストに接続しない(tty-run.sh の約束と同じ)。エージェントは `--dry-run` を `env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS` の下でだけ回す。本当の経路は、エージェントが headless sway(e2e と同じ、capped.sh の下)をホストにして確かめる。ユーザーのデスクトップでは動かさない。
  - 計画の古い `dbus-run-session -- gtk4-demo` の書き方は使わない(ポータルを起こす。逸脱 2)。
- **H3 stats の `host_commit`**: `WaylandHostWindow` に最新の commit の番号の `pub(crate)` の読み口を足し、ネストの `FrameReport` に通して stats の行に出す(`HostSurface` の継ぎ目は変えない)。stats の `seq` とホストの `commit=N` がずれる件。stats_log の解析のテストを足す。
- **H4 TTY のシナリオ**(統合担当と harness): 新しい集まり `s3final`(check、flips600、clients、validation、scale150、roundtrip。HDR プローブは回さない)。決めること 5 で C なら `s3c`: 往復のない `clients-long`(weston-simple-dmabuf-feedback を繰り返す。`CLIENTS` の配列と往復の実行は変えない。往復の間にクライアントが入れ替わると census の比較が落ちるため)、アイドル、`startfail-check`(どう安全に失敗させるかと合格の条件は G5 で決める)、任意で wlsunset による gamma の変更。tty_report の `Expectations::of` に新しい実行を足す。
- **H5 MTL の MC_CCS**(統合担当): `drm_modifiers.rs` に `I915_4_TILED_MTL_MC_CCS`(0x0100_0000_0000_000e)を足し、ネストの `MEDIA_COMPRESSED` と `invalid_and_mc_ccs_never_returned` に入れる。

#### 2.5 文書と ADR(統合担当と、書き手・確かめ役のワークフロー)

- **D1 ADR の照合**:
  - ADR-015: 決定 9(Smithay の `generate_blocker` ではなく自前の `FenceWait` と `FenceBlocker`、DMA_BUF の検査、commit の上限)、決定 3(UNDEFINED は描画先の全面だけ)、GPU-3 / 4 / 8(自分の timeline の待ち、import の前の fd の検査、`export` の None の意味)。M-ALIAS は決めること 4 に従う。
  - ADR-014: 決定 9(`syncval_shader_accesses_heuristic`、空の許可リスト)、決定 6(`CompletionWatch`、L1 の `destroy`、L2 のアロケータの報告)、決定 1(`spike_gate` の例外を追記 2 に向ける)。
  - ADR-005 の追記と `selfcheck`(CLIENT_SCOPED、OUTPUT_SCOPED、STABLE / SCANOUT_ACROSS_PAUSE)と L1。ADR-011 の結果に M1 の 4K の費用。ADR-016 に S3b と、実機で通っていない経路の一覧。ADR-013 の照合。
  - ADR-002 / 003 / 007 / 012 の M1a の追記の照合。ADR の README の設計書と計画の版の参照。
- **D2** `architecture.md`: 段階 5 のコード(終了の検査と要約の行、stats、`nested-run.sh`、tty-run のシナリオ)と、古い箇所(S3b の前の書き方など)。
- **D3** 計画の中の食い違い: 5.7、古い gtk4-demo のバスの書き方、パッケージの「未回答」(3 か所)、C10 と「VkFence の None」を【済み】、「M1a で書く ADR」に ADR-016、7.4 の `hdr-probe/`、段階の文面と証拠の README にだけある M1b / M2 の項目を「後に回すこと」へ集める。
- **D4 設計書 v0.5 の注**: needs_sync(§1-2、§3.2 (a)、§6、§7。ADR-015 の段階 4 の追記に合わせる)、fastset の見込み(§1-5、§2.1、§3.4、§6.6、§9。S3 で full modeset と分かった)、計測の方法と結果(§7 の L3、§9。timestamp は M2、M1b の 2101010 の判断の基準)、Smithay の features(§3.1)、X11 ネストが ADR-013 に置き換わったこと(§3.3)、§8 の M1a(koke-color は M1b、headless と `--dump-frames` は M3、10–13 週)と合計(45–61 週)、変更履歴。見積りの組み直しはユーザーが確かめる(決めること 12)。
- **D5** 証拠の README(`m1a-acceptance/`、`m1a-wayfire/`、セッション 3)。
- **D6** HDR プローブ(決めること 8 の決定): ソース、`Cargo.lock`、fixtures を `docs/research/evidence/hdr-probe/` に置き(workspace の外のまま)、README(ビルドの行、終了コード、安全のレビュー、S3 の結果)を書く。`tty-run.sh` のプローブのビルドの行を、そこの manifest からにする。
- **D7** README と COPYING(決めること 10 の決定): M1a の完了の文書と一緒に、短い README(ビルド、ネストと TTY の安全な動かし方、ゲート)と COPYING(GPL-3.0 の全文)を足す。
- 照合の後、ADR-014 / 015 / 016 と、照合した M1a の追記(ADR-002 / 003 / 005 / 007 / 011 / 012 / 013)を「承認済み(CP5)」にする(ADR の README の規則: マイルストーンの完了で実装と照らして確定する。決めること 7)。ADR-004 は提案のまま(M1b)。

**しないこと(記録だけ)**: 凍結した型の追加(`GpuError::Sync`、`HostError::UnknownBuffer`)は M2。`FrameLog` の frame done の取りこぼし、ネストの未テストの経路(accept の EMFILE、提示の失敗 9 回)、Ctrl+\ と信号の端、クライアントの終了のログ、Wayfire のフィクスチャの FakeHost は M2 以後。どれも受け入れの項目の条件ではない。モジュール単位の `expect(dead_code)`(geom_bridge)は、手が空けば片付ける。

### 3. 順序

1. この計画のレビュー(済み)と、ユーザーの決定(8 の 12 項目)。
2. 決定を反映した第 9 版をコミットする(直前にユーザーに gpg-agent を準備してもらう。後始末はコミットと `;` でつながない)。worktree はこのコミットから作る。
3. 統合担当が L1 の継ぎ目(`GpuDevice::destroy`、`ExitChecks` の欄)と `Launch::validation` を先に置く。作業者 3 人(measure、leak、harness)を並行に。統合し、`scripts/check.sh` と `scripts/check-gpu.sh`。
4. CP5 のレビュー(独立の Claude レビュー班、5 観点、反証役)と修正、ゲート。段階 5 のコードの文書(D2 のコードの部分、ADR-005 / 014 の L1 / L2 の追記、計画の段階 5 の結果)を更新して、**CP5 の候補のコミット**。
5. **R: 重い実行の回**(CP5 の候補のコミットの木で。木の ID を記録する。ユーザーの許可は 1 回で): 開閉 50 回(2 ホスト)、4K を 3 回、P2 を 2 回、shm の読み、任意で 1000 回の churn。計測(4K、P2、shm)は 1 つずつ単独で回し(`-p` を 1 つ、テストを名前で 1 つ)、互いにも他の GPU テストや e2e とも重ねない。デスクトップが静かな間に。結果を文書だけのコミットにする。
   - 手順(統合担当の決定、10):
     - M1(4K、3 回): `scripts/check-gpu.sh -p koke-render --run-ignored only --cargo-profile release measure_4k_fp16_frame`(check-gpu.sh は `-p` 以外の引数を nextest に渡す)。result.txt の `build:` の行は ``Cargo profile `release`, debug assertions off`` になる。
     - M3(shm): `scripts/capped.sh --mem 8G -- cargo test --offline --release -p kokewm-core --lib -- --ignored --exact vk_smithay::renderer::shm::tests::measure_proc_self_mem_read_4k --nocapture`(`#[ignore]` の文と同じ。GPU は使わない)。結果は標準出力だけ。
       - CP5 の候補 2 の木でのやり直し(9 の 13、12。`measure_proc_self_mem_read_4k` は候補 2 でなくした): `scripts/capped.sh --mem 8G -- cargo test --offline --release -p kokewm-core --lib -- --ignored --exact vk_smithay::renderer::shm::tests::measure_shm_copy --nocapture`(`#[ignore]` の文と同じ。GPU は使わない)。その隣に、切り詰めの試験を release で: `scripts/capped.sh --mem 8G -- cargo test --offline --release -p kokewm-core --lib -- --exact vk_smithay::renderer::shm::tests::a_truncated_pool_is_bad_map_and_the_client_is_told`。結果は標準出力だけ。
     - M2(P2、2 回): `scripts/check-gpu.sh -p kokewm --run-ignored only nested_pacing_p2_latency`。被験体は check-gpu.sh が作る debug の `target/e2e-subject/debug/kokewm`(p2.txt の 1 行目が、そのパスと `--validation off` を書く)。同じディレクトリの kokewm.log の `kokewm starting build=` が木の ID。
     - 開閉 50 回: `scripts/check-gpu.sh -p kokewm --run-ignored only nested_acceptance_clients_churn_gles2` と、同じ形の `_vulkan`(各 `#[ignore]` の文のとおり)。
     - `target/gpu-artifacts/measure_4k_fp16_frame/result.txt` と `target/e2e-artifacts/nested_pacing_p2_latency/{Gles2,Vulkan}/p2.txt` は実行ごとに上書きされる。統合担当が各回の後に写す(M3 は標準出力を写す)。
     - 各結果の横に、木の ID(`scripts/tty-run.sh --build-id`)、profile、validation の有無、`pacman -Q mesa vulkan-intel` の出力を記録する。result.txt は `driverName` だけで、Mesa の版を書かない。
6. **G5**(U1 と U2 の前の関門): 候補のビルドで `target/tty-subject` を作って BUILD を書く。`tty-run.sh --dry-run s3final`(C なら `s3c`)と `nested-run.sh --dry-run` の出力を確かめる。セッション、終了、非常時の経路の短いレビュー(L1 / L2 と、C の新しい実行を含む)。スマートフォンで読める手順書を 2 つ送る(8.0 の抜け方、ネストの注意)。木は U2 が終わるまで変えない(メモは target/ に)。セッションの間、エージェントは GPU テスト、e2e、重いビルドを回さない。
7. **U1**(Wayfire でのネスト)と **U2**(TTY のセッション 3)。
8. 結果の解析、ADR の照合とステータスの変更、設計書 v0.5 の注、**M1a の完了を記す文書のコミット**。target/ の片付けはこの後(決めること 9)。
9. 2026-10-05 20:37 以後に Codex でまとめてレビューし直す。指摘を直したら、check.sh と check-gpu.sh、当たる R の項目(許可を得て)を回し、CP の手順でコミットする。TTY に届く変更なら、短い TTY の回帰をユーザーと決める。ADR への変更は日付付きの追記(決定を変えるなら新しい ADR)。`main` へのマージはユーザーに聞く。

R か U1 か U2 で直しが要れば、直して新しい候補を作り、当たる R の項目(許可を得て)とそのセッションだけやり直す。

### 4. 完了の条件

#### 4.1 CP5 の候補のコミットの条件

- `scripts/check.sh` と `scripts/check-gpu.sh`(全パッケージ、e2e の 2 ホスト)が候補の木で通り、validation は 0 件。
- 新しいテストが通る(名前は作業者が統合の前にここに書く): L1 の負の対照と正の場合と要約の欄、L2 の crate 内の GPU テスト、L6 の M-ALIAS、L3 の縮小(窓の切り出し)、L4 の失敗時の diff の PPM、M2 の `pacing_rules` の分け方、H3 の stats の欄、H4 の `Expectations::of`、H5 の MC_CCS。
  - 名前は統合担当が `git diff 0bc6326` と新しいファイルから書いた(CP5 のレビューの 6)。構造体のリテラルに欄を足しただけのテスト(`app::stop::tests::each_stop_has_its_exit_status`、`app::stats::tests` の 2 本)は挙げない。
  - L1: koke-gpu の `device::gpu_tests::destroy_returns_the_device_while_another_handle_keeps_it`(統合担当の継ぎ目)。kokewm-core の GPU テスト `app::gpu_tests::the_exit_destroys_the_device`(正)と `app::gpu_tests::a_device_handle_kept_past_the_exit_fails_the_exit_check`(負の対照)。要約の欄で変えたもの: `app::selfcheck::tests::a_failed_check_changes_only_a_clean_stop`、`app::stop::tests::the_summary_line_names_each_check`、`app::stop::tests::failed_checks_are_logged_before_the_summary`、e2e の `kokewm::exit_check_failures_are_validation_messages_and_census_failures` と `tty_report::tests::tty_report_fails_each_broken_condition`(`device=kept`)。TTY の終了は、変えていない `app::tty::gpu_tests::tty_mode_presents_on_a_fake_scanout_and_exits_cleanly`(`--census-check` で終了コード 0)が通す。
  - L2: koke-gpu の GPU テスト `device::gpu_tests::an_allocation_left_at_destruction_is_an_error`(負の対照)と `device::gpu_tests::an_allocation_left_without_validation_is_an_error`(validation のない装置)。単体の `diagnostics::tests::an_error_koke_gpu_reports_counts_without_a_messenger`。後の 2 本は l2-report-error.patch。
  - L3: koke-render の `reference::compare::tests::filtered_tolerance_allows_two_and_a_quarter_mean`。kokewm-core の GPU テスト `app::gpu_tests::buffer_scale_2_client_is_downscaled_at_scale_15`(新。48x36 の窓)と `app::gpu_tests::shm_client_renders_at_scales_1_125_15_2`(変えた。1.25 / 1.5 / 2 を窓の切り出しでも比べる)。
  - L4: `app::gpu_tests::failure_images_are_expected_actual_and_diff` と `output::nested::gpu_tests::a_differing_image_is_reported_with_its_diff`(GPU を使わないが、GPU テストのモジュールにあるので check-gpu.sh でだけ走る)。`output::nested::gpu_tests` の `damage_tracker_over_3_slot_swapchain_matches_full_redraw`、`invalidate_render_state_forces_full_frame`、`incomplete_scene_repair_then_recovers`、`nested_presenter_real_gpu_fake_host` は、違えば画像を書く `assert_image` に変えた。
  - L5: `#[ignore]` だけ(下)。
  - L6: koke-gpu の GPU テスト `device::gpu_tests::alias_ccs::read_only_aliases_of_a_fast_cleared_ccs_bo_share_a_submission`(新しいファイル `device/gpu_tests/alias_ccs.rs`)。
  - M1: koke-gpu の GPU テスト `testing::env::gpu_tests::for_timing_opens_the_device_without_validation`。koke-render の gpu_tests の `timing::tests::{spread_takes_the_nearest_ranks, budgets_are_shares_of_the_frame_time, bandwidth_is_bytes_per_second_in_gigabytes, a_build_is_named_by_the_profile_directory_of_its_test_binary}`(純粋だが gpu_tests の binary にあるので、check-gpu.sh でだけ走る)。
  - M2: e2e の `pacing_rules::tests::p2_split_divides_the_delays_of_the_same_frames_where_the_drawing_starts` と `nested_pacing::tests::p2_report_gives_the_spread_of_each_part_with_the_host_and_the_frames_in_flight`(check.sh で走る)。
  - M3: kokewm-core の `vk_smithay::renderer::shm::tests::a_read_rate_is_the_median_read`。
  - H3: kokewm-core の `app::stats::tests::a_nested_line_names_its_host_commit` と `backend::nested::host::tests::the_latest_commit_is_numbered_as_frame_dones_are_logged`。GPU テスト `app::nested::gpu_tests::stats_lines_name_the_host_commit_of_their_frame`(nested.rs の配線。host-commit-gpu-test.patch)。e2e の `stats_log::tests::host_commits_are_read_from_the_nested_lines`(harness のレビューで `nested_lines_name_their_host_commit` から改名した。check.sh は e2e の単体テストを `--skip ::nested_` で回すので、飛ばされていた)。
  - H4: 新しいテストは要らなかった。`s3final` は既存の実行(check、flips600、clients、validation、scale150、roundtrip)と、その `Expectations::of` を使う。
  - H5: kokewm-core の `drm_modifiers::tests::logged_names_are_the_libdrm_names`(MTL の名前。名前のない例は 0x0100_0000_0000_0011 にした)、`names_carry_the_libdrm_values` と `named_constants_equal_the_modifiers_parsed_from_the_wire`(表 `NAMED` に 0x0100_0000_0000_000e)、`backend::nested::formats::tests::invalid_and_mc_ccs_never_returned`(MTL の MC_CCS も返さない)。
  - CP5 のレビューの修正: `app::nested::gpu_tests::buffers_held_by_a_frame_at_exit_pass_the_census_check`(`!checks.device_kept` も確かめる)。新しい `pacing_rules::tests::p2_leaves_out_the_frame_dones_with_work_not_followed_by_a_submitted_attempt` と `nested_pacing::tests::p2_report_counts_the_frame_dones_with_work_it_leaves_out`。H3 の GPU テストは `--validation fatal --census-check` で動かし、`ExitStatus::Success` を確かめる。
  - `#[ignore]`(R で回す。この条件には入らない): koke-render の `measure_4k_fp16_frame`(書き直した)、e2e の `nested_pacing::nested_pacing_p2_latency`(validation off と `p2_report` に変えた)、kokewm-core の `vk_smithay::renderer::shm::tests::measure_proc_self_mem_read_4k`(新。CP5 の候補 2 で `measure_shm_copy` に置き換えた)、L5 の `nested_clients::nested_acceptance_clients_churn_gles2` と `_vulkan`(`nested_acceptance_clients_churn` をホストごとに分け、終わりに clients.log の protocol error 0 を確かめる)。
  - CP5 の候補 2(shm の読みの切り替え、2026-10-01)も同じ条件で、テストの名前は 12。
- `nested-run.sh --dry-run`(デスクトップの変数を外して)と、headless sway をホストにした本当の経路の確かめ。`tty-run.sh --dry-run s3final` の出力。
  - H1 と H2 はスクリプトで、テストの名前はない。実行で確かめる。H1 は check-gpu.sh の e2e のたびに通る(被験体のビルドの前に `check-gpu: e2e subject build <ID>` を出す)。
  - H2(harness): `env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DISPLAY -u DBUS_SESSION_BUS_ADDRESS` の下の `nested-run.sh --dry-run`(終了コード 1。落ちた事前の確かめは WAYLAND_DISPLAY だけで、何も書かない)。headless sway の本当の経路: all で窓を閉じる、ccs で Ctrl+C、linear で Ctrl+C 2 回、tiled で KILL、端末(pty)で終わりに打った文字がシェルに残らない、パイプから入力した ccs で閉じる。
  - H4(harness): `TTY_RUN_DESKTOP_VT=2 scripts/tty-run.sh --dry-run s3final`(同じ `env -u` の下)と `scripts/tty-run.sh --list`。
  - CP5 のレビューの 7(nested-run.sh の信号)は、統合担当が note_steps の模擬で確かめた(10)。
- 段階 5 のコードの文書を更新した。

#### 4.2 M1a の完了の条件

- R を候補の木で回して記録した: 開閉 50 回が 2 ホストで終了コード 0(`nested_acceptance_clients_churn_gles2`、`_vulkan`)、4K と P2 と shm の数字(profile と validation の有無を明記)。
  - 【済み 2026-10-01】M1(4K)と M2(P2)は CP5 の候補 bdd7e79 で(shm を通らず、候補 2 はその経路を変えない)、M3(shm)と開閉 50 回は CP5 の候補 2 の 873ffe4 で。結果は 11。
- U1: Wayfire で 4 つのクライアントが出て、`--modifiers` の各段(all、linear、tiled、ccs)で崩れず、終了コード 0、ack、1:1 の画素、WARN / ERROR 0(calloop の WARN を除く)を解析した。
- U2: セッション 3 に合格した(または決めること 5 で省いた)。
- ADR、`architecture.md`、設計書の該当節が実装と一致し、ADR のステータスを改めた。

### 5. 計画の文面から変えること(逸脱。【承認済み 2026-10-01】)

1. **計測は validation を切る**(M1、M2): 「GPU テストは必ず Validation::CoreAndSync で動かす」と「e2e とネストの実行では `--validation fatal` を使う」の例外。validation があると、数字の大半が validation の CPU 時間になる(S3 の 4 つのクライアントで、present の CPU 時間の中央値は validation ありで 2.37 ms、なしで 0.55 ms)。同じシーンの正しさは、validation 付きの既存のテストが見る。`#[ignore]` の計測だけに限る。
   - 実装(段階 5): M1 は `koke_gpu::testing::GpuTestEnv::for_timing`(`Validation::Off`。layer も debug messenger も作らない。台帳と fd の基準線の検査と `finish` は `new` と同じ)。使うのは `measure_4k_fp16_frame` と、その自己テスト `for_timing_opens_the_device_without_validation` だけ。自己テストは koke-gpu の crate 内の GPU テストで `#[ignore]` ではなく、check-gpu.sh のたびに走る(validation のない装置を開いて閉じ、messenger がないことと台帳を確かめるだけ)。`for_timing` を `#[ignore]` の外で使うのは、この自己テストだけ。`#[ignore]` の外で validation のない装置を開く GPU テストは、ほかに L2 の `device::gpu_tests::an_allocation_left_without_validation_is_an_error`(validation のない装置でも allocator のリークを数えることの確かめ。逸脱 6。l2-report-error.patch)がある。この 2 本は、承認した例外(`#[ignore]` の計測)の外で「GPU テストは必ず `Validation::CoreAndSync`」を外れるので、M1a の完了の前に、逸脱 9 と同じくユーザーの承認を得る。kokewm-core のセッションのテスト(`app::nested::gpu_tests`、`app::tty::gpu_tests`)も、`--validation fatal` を渡すもののほかは既定の `--validation off` で動く(段階 3 と 4 から。ADR-014 の決定 9 との照合は、その「追記: M1a 段階 5」の 3 のとおり M1a の完了のときに行う)。(2026-10-01、ユーザーの決定で直した: セッションの試験は既定で `--validation fatal` で動き、`testkit::ValidationGate` が全 47 本を確かめる。この 2 本の例外と逸脱 9 も、同じ日にユーザーが承認した。)M2 は `nested_pacing_p2_latency` だけが `Launch { validation: "off", .. }`(`--validation off`。`--census-check` は残す)。
2. **Wayfire の実行の書き方**(H2): 計画の `dbus-run-session -- gtk4-demo` をやめ、専用のバスにする(第 7 版の教訓)。
3. **セッション 3 の中身**(U2): 計画は長さ(30–60 分)だけを決めていた。中身は決めること 5。
4. **M-ALIAS**(決めること 4 で (b) を選んだ場合): 読み取りだけの別名の import の CCS での確かめを M1b に回し、M1a はその危険を受け入れる。
5. **終了の検査の新しい欄**(L1): デバイスが壊されなければ終了の検査の失敗(`--census-check` のときに終了コード 3)。要約の行に `device=destroyed|kept` を足す(tty_report と e2e の解析も)。koke-gpu の公開の API に `GpuDevice::destroy` を足す(ADR-014)。
6. **アロケータのリークを診断に数える**(L2): 専用の id_name で数え、終了コード 2 に含める(今は「validation のメッセージ」だけ)。
7. **stats とシナリオの形**(H3、H4、L5): ネストの stats の行に `host_commit`、tty-run.sh の `s3final`(と `s3c`)、開閉のテストの名前の分割。
   - 実装(段階 5、H3): ホストの commit の番号は `FrameReport` の欄ではなく、`FrameLog::nested_frame(report, host_commit)` の引数で渡す(2.4 の「`FrameReport` に通して」から変えた。統合担当が受け入れた)。`FrameReport` の構造体のリテラルは `app/tty.rs` にも 2 つあり、欄を足すと harness の担当の外の tty.rs を変えることになるため。TTY は `FrameLog::frame` のままで、`host_commit` を書かない。番号の読み口は `WaylandHostWindow::latest_commit()` が返す `LatestCommit`(frame callback の `FrameTicket` と同じ数を共有する)で、app::nested は窓が提示部に移る前に取る。`HostSurface` の継ぎ目は変えない。
8. **U1 の修飾子の段**: 4 つの段(all、linear、tiled、ccs)を各 1 分ずつ見る(計画の手動の確認のとおり)。
9. **2026-09-29 の後に統合担当が改めた受け入れの定義**: P2' の第 7 版と CP3 の F20、P3 のアイドル 3.5 秒。どちらも元の定義では意味をなさなかったため(記録は各段階の節)。M1a の完了の前にユーザーの承認を得る。

### 6. リスク

| リスク | 影響 | 対策 |
|---|---|---|
| 計測がデスクトップと GPU を分け合うので揺れる | 中 | デスクトップが静かな間に 1 つずつ単独で 3 回回し、中央値、最小、最大を出す。validation の有無と profile を明記する |
| L1 で、どこかがデバイスを持ち続けていることが分かる | 中 | それ自体が受け入れ 6 の目的。見つかれば直し、CP5 の前に直せなければユーザーと決める |
| Wayfire の実行でホストの合成の異常(段階 3 の gles2 の黒い画面)が出る | 低 | 目視と stats で見分ける(段階 3 の決定) |
| nested-run.sh の誤りがユーザーのセッションで初めて出る | 中 | 本当の経路を headless sway で確かめる。dry run は何も起動せず接続しない |
| 段階 5 の変更が TTY の終了の経路に触れる(L1、L2) | 中 | セッション 3 を CP5 の候補のビルドで行う(U2 の B か C)。G5 の関門 |
| R、U1、U2 が候補で落ちる | 中 | 直して新しい候補を作り、当たる R の項目とそのセッションだけやり直す |
| 作業が延びる | 低 | 「しないこと」を守る。任意の項目は後に回す |

### 7. ユーザーのセッション

- **U1 Wayfire でのネスト**(15–20 分): `scripts/nested-run.sh` をユーザーのデスクトップで動かす。4 つの窓が出ること、DP-4 ⇔ DP-2 のドラッグ、リサイズ、最小化、閉じる操作。`--modifiers` の all、linear、tiled、ccs を各 1 分。事前に伝えること: DP-2(1.5)ではクライアントは ceil(1.5) = 2 で描かれて縮むので、わずかに柔らかい(クライアントの fractional-scale は M2)。ネストには入力がない(M2)。gtk のポップアップは出ない。
- **U2 TTY のセッション 3**(30–45 分、決めること 5 で B か C のとき): CP5 の候補のビルドで `scripts/tty-run.sh s3final`(check、flips600、clients、validation、scale150、roundtrip。HDR プローブは回さない)。C なら `s3c`(2.4 の H4)。

### 8. 決めること(ユーザー)

1. セッションの種類: 段階 5 は実装のセッション(CLAUDE.md)として進めてよいか。
2. 重い実行の回(R)を 1 回の許可でまとめて回してよいか。
3. 逸脱 1(計測で validation を切る)。
4. M-ALIAS: (a) RC_CCS / RC_CCS_CC の読み取りだけの別名の import を GPU テストで今確かめる(約 3.5 時間)、(b) M1a は危険を受け入れて M1b で確かめる。
5. TTY のセッション 3: (A) 省く(L1 と L2 が TTY の終了に触れるので勧めない)、(B) CP5 の候補で `s3final`(30–45 分)、(C) 広げた `s3c`(+約 1 日)。
6. U1 と U2 の時期。
7. CP5 で ADR-014 / 015 / 016 と照合した M1a の追記を「承認済み」にしてよいか(逸脱 1–9 の一覧と合わせて)。
8. HDR プローブのソース: `docs/research/evidence/hdr-probe/` にコミットするか、target/ のスクラッチのままにするか(片付けると tty-run.sh の HDR のシナリオが動かなくなる)。
9. target/ の片付け(U2 と M1a の完了のコミットの後、証拠を置いた後)。
10. `main` へのマージの前に README と COPYING を足すか(後でもよい)。
11. (M2 の前に)M2 をネストで開発するなら、ホストの入力の転送を M2 に入れるか。
12. 設計書 v0.5 の注(D4。見積りの組み直しを含む)を確かめる。

### 9. ユーザーの決定(2026-10-01)

1. 段階 5 は実装のセッションとして、この計画どおり進める。
2. 重い実行の回(R)は、CP5 の候補のコミットの後に 1 回の許可でまとめて回してよい。
3. 逸脱 1(計測で validation を切る)を認める。
4. M-ALIAS は今 GPU テストで確かめる(L6)。
5. TTY のセッション 3 は B(`s3final`)。
6. U1 と U2 の時期は、候補ができた時点で合わせる。
7. CP5 で、ADR-014 / 015 / 016 と照合した M1a の追記を「承認済み」にしてよい。逸脱 1–9 も承認する。
8. HDR プローブのソースは証拠としてコミットする(D6)。
9. target/ の片付けは、U2 と M1a の完了のコミットの後。
10. `main` へのマージの前に README と COPYING を足す(D7)。
11. M2 のネストでの入力の転送は、M2 の計画で決める。
12. 設計書 v0.5 の注(見積りの組み直しを含む)は、M1a の完了の文書でユーザーが確かめる。(2026-10-09: ユーザーが確かめた。段階 5 の 13)
13. M3(shm の読み)の結果(下の節 11「R の結果」)を受けて、ADR-014 の「追記: M1a CP2」の 1 の見直しの条件を確かめた: **今、代替案に切り替える**。shm のプールの読みを、`/proc/self/mem`(`PoolMemory`)から、その代替案(kokewm-core の `vk_smithay::renderer::shm` に置く、監査した unsafe の copy 1 か所)に替える。記録は ADR-014 の「追記: M1a 段階 5」の 4。
    - 尋ねたときの前提: スケール 1.5(U2 の `scale150` と、ユーザーのデスクトップの DP-2)ではクライアントは ceil(1.5) = 2 で描くので、出力を覆う面は 5120x2880 で、M3 の 4K の 1 面の約 1.78 倍。その全面の損傷の `PoolMemory` の読みは約 17 ms(M3 の 9.284–9.635 ms を画素の比で伸ばした見積りで、測っていない。本番の `copy_rows` と同じ新しいバッファへの 9.635 ms からは 17.1 ms で、60 Hz の予算 16.667 ms も超える)。M1a の shm のクライアント(S3a の weston-simple-shm、S3 の foot)は、そのように描いたことがない。同じ日の最初の答え(「マイルストーン M2 で見直す」)は、スケール 1 でだけ成り立つ前提の上のもので、これに置き換えた。
    - 新しい CP5 の候補として作る(計画のレビュー、テストを先に、コードのレビュー、ゲート)。当たる R の項目(M3 と、shm のクライアントの foot を動かす開閉 50 回)は、G5、U1、U2 の前に、その候補の木でやり直す。
14. **【承認済み 2026-10-01】** R の計測の負荷(節 11 の「3 の 5 からの逸脱」)を受け入れる。デスクトップの普段の負荷(CPU 20 で load average 6.4–8.5。ユーザーのアプリと、CPU を 1 つ使い切るプロセスが動いていた)の下の数字でよく、静かなデスクトップでやり直さない。

### 10. CP5 の候補(統合担当、2026-10-01)

統合担当が継ぎ目を先に置き、作業者 3 人(measure、leak、harness)の実装と、担当ごとの独立したレビューと手直しを統合した。担当の外のファイルへの依頼は、パッチ 2 つ(l2-report-error.patch、host-commit-gpu-test.patch)で受けた。その後に CP5 のレビューを行い、確かめられた指摘を直した。テストの名前は 4.1。

**統合担当が先に置いたもの**(継ぎ目)
- L1: koke-gpu の公開の `GpuDevice::destroy(self) -> Result<(), GpuDevice>`(doc コメント付き。最後の持ち手なら壊して Ok、他に持ち手があれば Err でデバイスを返す)。`pub(crate)` の `try_destroy` を置き換え、`GpuTestEnv::finish` と `SecondDevice` の Drop もこれを使う。
- L1: `ExitChecks.device_kept`、`FailedChecks.device`(`--census-check` のときだけ。`ExitStatus::after_checks` で `CensusCheckFailed`、終了コード 3)、`ExitReport` の `device=destroyed|kept`。`SessionStop::conclude` は、kept なら ERROR「the GPU device outlived the exit: something still holds it」を出す。e2e の `exit_check_failures` はこの行を拾い、tty_report は要約の `device=kept` で不合格にする(CP5 より前のログには欄がない)。
- M2: e2e の `Launch::validation`(既定は `"fatal"`)。`NestedSession::start_with` が `--validation` に渡す。
- H1: `scripts/check-gpu.sh` は e2e の被験体を `KOKEWM_BUILD_ID=$(scripts/tty-run.sh --build-id)` 付きでビルドする。kokewm.log の `kokewm starting build=` が e2e の証拠を木に結ぶ。
- H5: `drm_modifiers::I915_4_TILED_MTL_MC_CCS`(0x0100_0000_0000_000e)と、その libdrm の名前。ネストの `MEDIA_COMPRESSED` は 3 つ(GEN12、DG2、MTL)になった。
- D6: HDR プローブのソース、`Cargo.lock`、fixtures と README を `docs/research/evidence/hdr-probe/` に置いた(workspace の外のまま)。tty-run.sh のビルドの行は harness が `--manifest-path docs/research/evidence/hdr-probe/Cargo.toml` にした(`CARGO_TARGET_DIR` は `target/scratch-hdr-probe/target` のままで、プローブのパスは変わらない)。

**作業者**(worktree で、テストを先に書き、独立のレビューと手直しを経た)
- **measure**(M1–M3): `GpuTestEnv::for_timing`(逸脱 1)。`measure_4k_fp16_frame` の書き直し: 3840x2160 の FP16 のシーン(clear と 960x1080 のテクスチャ 8 枚の blend)を ARGB8888 RC_CCS_CC に全面 encode し、30 フレームの暖機の後、(a) 1 フレームずつ 600、(b) 2 フレームを並べて 600。各系列の n / min / p50 / p99 / max、60 / 144 Hz の予算に占める割合、1 画素 40 バイトからの帯域の見積り、装置、ドライバ、ビルド(`timing::describe_build`。テストの binary のパスから Cargo の profile)を result.txt に書く。P2 の `pacing_rules::p2_split`(frame done → 描き始め、描き始め → commit)と `p2_report`(ホストの周期、最大の in_flight)。`measure_proc_self_mem_read_4k`(33,177,600 バイトを `PoolMemory` と `copy_from_slice` で各 50 回、新しいバッファと使い回すバッファに読む。CP5 の候補 2 で `measure_shm_copy` に置き換えた。12)。手直し: result.txt に profile を書く、テストのモジュールの doc の「すべて validation 付き」を直す。
- **leak**(L1 の配線、L2–L6): `Runtime::finish` はループのデータを捨てた後、手元に残した持ち手を `destroy` し、Err なら `device_kept`(validation の数は destroy の後に読む)。L1 のテストは、環境のノードで、その GPU スロットの下に自分のデバイスを開く(環境が持ち手を持つデバイスは、終了でいつも kept になるため)。L2 は、最後の `DeviceShared` の Drop が allocator を落とす前に gpu-allocator の `generate_report()` を取り、割り当てが残っていれば `koke-gpu-allocator-leak` の ERROR を数える。L3 の `Tolerance::FILTERED` と `assert_filtered`(出力全体と窓の切り出しの両方)。L4 の expected / actual / diff の PPM(`diff_image`)。L5 のホストごとの開閉と clients.log の protocol error。L6 の `alias_ccs.rs`(別のデバイスが fast clear した RC_CCS と RC_CCS_CC の BO を、読むだけで 2 回ずつ import して 1 つの submit でサンプルし、2 回の submit の後に、独立の読み手で出力と BO そのものを読み戻す)。手直し: validation のないときも L2 を数えるパッチ(l2-report-error.patch)。
- **harness**(H2–H4): `scripts/nested-run.sh`(新)。1 回の呼び出しで 1 回の実行(`--modifiers all|linear|tiled|ccs`)、被験体は TTY と同じ `target/tty-subject`、`--validation fatal --census-check --stats --exit-after 1200s`、専用の runtime ディレクトリとバス、`steps.log`、要約。H3 の `LatestCommit`、`FrameLog::nested_frame`、`stats_log::parse_nested`。H4 の `s3final` と、集まりの実行を示す `--list`。手直し: e2e の H3 のテストの改名(4.1)、配線の GPU テストのパッチの a/ b/ の見出し、weston-simple-dmabuf-feedback の繰り返しを 20 回から 10 回(約 30 秒)に、kokewm の終了の後に打った文字をシェルに渡さず `steps.log` に残す。

**統合の決定**
- l2-report-error.patch を当てた。`Diagnostics::report_error` があり、allocator のリークは validation の有無によらず `error_count` に入る(`--validation off` でも)。終了コード 2 になるのは `--validation fatal` のときだけ(逸脱 6)。
- H3 の配線の GPU テスト(host-commit-gpu-test.patch)を当てた。H3 は番号を `FrameReport` の欄ではなく `FrameLog::nested_frame(report, host_commit)` の引数で渡す形のまま受け入れた(逸脱 7 の注)。
- `scripts/nested-run.sh` の `FEEDBACK_RUNS=10`。
- R(3 の 5): M1 は `--cargo-profile release` で 3 回、M3 は `--release`、M2 は debug の e2e の被験体で 2 回。result.txt と p2.txt は実行ごとに上書きされるので、各回の後に写す。各結果の横に木の ID、profile、validation の有無、`pacman -Q mesa vulkan-intel` を記録する。
- 計画との違い: 2.1 は M3 のテストを `kokewm-core/src/app/shm.rs` に置くと書いたが、そのファイルはない。テストは `PoolMemory` のある `kokewm-core/src/vk_smithay/renderer/shm.rs` のテストのモジュールにある。

**CP5 のレビュー**(Codex が使えない 2026-10-05 20:37 までの代わりに、独立の Claude レビュー班。5 観点と、指摘ごとの反証役)
- 指摘は 15 で、確かめられたのは 7(すべて minor)。すべて直した。
  1. `buffers_held_by_a_frame_at_exit_pass_the_census_check` は `Runtime::exit` を直接呼び、`SessionStop::conclude` を通らないので、デバイスの検査を見ていなかった。`!checks.device_kept` を足した。
  2. P2 は、次の試みが commit した submitted でない frame done を黙って外していた(枯渇のときの遅い例が p99 と最大から落ちうる)。純粋な `pacing_rules::p2_left_out(lines, from, to) -> Vec<Option<Outcome>>`(`from..=to` の仕事のあった frame done のうち P2 が測らないものを、次の試みの outcome で返す。None は試みがない)を足した。`p2_report` は「P2 measures m of n frame dones with work; after the others: k exhausted, k skipped, k bufferless, k no attempt」の行を出す。テスト 2 本(4.1)。
  3. H3 の配線の GPU テストは終了の状態を捨て、validation も census の検査もなかった。`--validation fatal --census-check` で動かし、`ExitStatus::Success` を確かめる。
  4. `alias_ccs.rs` のモジュールの doc は、RC_CCS でも fast clear が aux に残ると書いていた。狭めた: RC_CCS は clear color を持たないので、FOREIGN への受け渡しで fast clear のブロックは resolve される(その修飾子の ANV の既定の aux の状態。S1 の `docs/research/evidence/vkcore-spike/README.md` の「Limits」)。RC_CCS_CC は clear color のプレーンと共にブロックを残す。テストが確かめるのは画素と BO で、aux の状態そのものではない。ADR-015 の追記も同じに書く(leak の作業者の草案は言い過ぎていた)。
  5. shm の計測の `#[ignore]` の文が `scripts/capped.sh` と `--offline` を通っていなかった。`scripts/capped.sh --mem 8G -- cargo test --offline --release -p kokewm-core --lib -- --ignored --exact vk_smithay::renderer::shm::tests::measure_proc_self_mem_read_4k --nocapture` にした。
  6. 4.1 にテストの名前がなかった(書いた)。
  7. nested-run.sh は、端末を閉じると(HUP が 2 回届く)kokewm を KILL しえた。Ctrl+C(INT)は `interrupts`、TERM と HUP は `hangups` に数える。どれでも最初の 1 つで timeout を通して kokewm に TERM を送り、その後の Ctrl+C だけがプロセスグループに KILL を送る。TERM と HUP は KILL にしない。TERM の後に固まった kokewm は、timeout の `--kill-after`(`KOKEWM_KILL_AFTER`、15 秒)が殺す。note_steps の模擬で確かめた: HUP 2 回は子がきれいに終わり rc 0、Ctrl+C 2 回は KILL で rc 137、HUP の後の Ctrl+C は KILL。
- 1 と 3 の強めた検査は、写しの木(専用の target)の変異で確かめた: `Runtime::finish` でデバイスの持ち手を 1 つ残すと、2 本とも新しい assert で落ちる(`device_kept: true` と、`CensusCheckFailed` と `Success` の比較)。2 は新しいテストを空の `p2_left_out` の上で赤にしてから実装した。7 の本当の経路(headless sway をホストにした、HUP 2 回と Ctrl+C)は、候補の木で `target/tty-subject` を作る G5 で確かめる(nested-run.sh は木の ID の合う被験体しか使わないため)。
- 書き手が見つけた古いコメントも直した: `koke_gpu::Diagnostics` と `ValidationMessage::id_name` の doc(koke-gpu 自身の誤りも数える)、`ExitChecks.validation_errors`(破棄のときのメッセージは、壊したときだけ)。
- 退けた 8: nested-run.sh が tty-run.sh の関数を写していること(実装のセッションでは括り出さない)、Diagnostics の公開の doc(2 件。振る舞いは変わらない)、計測が GPU のスロットを 1 つしか取らないこと(R の手順で守る)、計測の記録の上書き(R の手順で写す)、FILTERED の平均が 4 つのチャネルにわたること(2 件。以前からの定義)、nested-run.sh にメモリの上限がないこと(増え続ける経路がない)。任意の systemd-run の MemoryMax の上限は入れていない。

- ゲート(候補の木のコード。この後に変えたのは文書だけ): `scripts/check.sh` は 828 通過、0 失敗(fmt、clippy 2 回、check-deps、shellcheck も)。`scripts/check-gpu.sh` は GPU 811 通過(6 は `#[ignore]` で飛ばす)、e2e は 2 ホストで 117 通過(4 は `#[ignore]` で飛ばす)。どちらも validation 0(GPU テストは 1 件でも落ち、e2e は `--validation fatal`)、ホストの合成の異常の警告なし。

**残り**
- 【済み】CP5 の候補のコミット(bdd7e79)。
- 【済み】R(3 の 5。候補の木で、1 回の許可で)。CP5 のゲートと R の要約を `docs/research/evidence/m1a-acceptance/` に置く(H1)。結果は 11。
- 【済み】R の計測の負荷(11 の「3 の 5 からの逸脱」): ユーザーが受け入れた(9 の 14)。
- 【済み】shm の読みの切り替え(9 の 13。CP5 の候補 2 のコミット 873ffe4): ADR-014 の「追記: M1a CP2」の 1 の代替案(`vk_smithay::renderer::shm` の監査した unsafe の copy 1 か所)を、新しい CP5 の候補として作る。計画のレビュー、テストを先に、コードのレビュー、ゲート(`scripts/check.sh` と `scripts/check-gpu.sh`)を経て、候補のコミット(直前にユーザーに gpg-agent を準備してもらう)。実装を ADR-014 の「追記: M1a 段階 5」の 4 に追記し、`architecture.md` の shm の読み取りを改める。
  - 実装で偽になる ADR-014 の文(決定 1 の「koke-gpu の外の唯一の例外」と、それを 1 か所だけ許す `scripts/check-deps.sh`、決定 2 の shm の項目、結果の unsafe の監査の範囲)から、その 4 を指す。決定 2 を変えるので、ADR の README の規則(決定を変えるときは新しい ADR)に照らし、「追記: M1a CP2」の 1 が見込んだ例外として追記で足りるか、新しい ADR にするかを、そのときに決める。ADR のステータスは 3 の 8 で改める。
  - 2026-10-01: CP5 の候補 2 として実装した。計画のレビュー、テストを先に、コードのレビューと修正は済み。ゲートは 12。残りは文書と候補のコミット(12 の残り)。ADR-014 の実装の記録は、4 のユーザーの決定(「追記する」)のとおり新しい ADR にせず、4 に足さずに同じ追記の 5 にする(4 は決定のまま)。コードのレビューで、偽になる文に ADR-007 の決定 5(koke-gpu の外で唯一許すのは `PipelineKind::shaders`)も加わった。
- 【済み】新しい候補の木で、当たる R の項目をやり直す(3 の終わりの文のとおり、許可を得て): M3 と、開閉 50 回の 2 ホスト(foot は shm のクライアント)。結果を 11 に足す。
  - 2026-10-01: M3 は `measure_shm_copy`(3 の 5 の M3 の手順)。切り詰めの試験の release の回も、その隣に(12)。
  - 2026-10-01: 候補 2 の木 `873ffe4dce5f-e3b0c44298fc-e3b0c44298fc` でやり直した。結果は 11 の「CP5 の候補 2 でのやり直し」。
- G5、U1、U2(3 の 6、7)。新しい候補のビルドで、上のやり直しの後に。
- 3 の 8(結果の解析、D1 の ADR の照合とステータス、D3、D4、D5、D7、M1a の完了の文書)。
- 2026-10-05 20:37 以後の Codex のレビューのやり直し(3 の 9)。

### 11. R の結果(統合担当、2026-10-01)

R(3 の 5)を、CP5 の候補の木 `bdd7e79b1a40-e3b0c44298fc-e3b0c44298fc`(コミット bdd7e79)で、統合担当が 1 つずつ単独で順に回した。生の結果、ログ、環境と数字の表は `docs/research/evidence/m1a-acceptance/README.md`。当たる項目(M3 と開閉 50 回)は、CP5 の候補 2 の木でやり直した(下の「CP5 の候補 2 でのやり直し」)。

- 環境: mesa / vulkan-intel 26.2.3、カーネル 7.2.2、rustc 1.98.1、governor は powersave。ユーザーのデスクトップは動いたまま(各計測の前の 1 分の load average は 6.4–8.5)で、3 の 5 の「デスクトップが静かな間に」より負荷のある中の数字(下の逸脱)。
- **【承認済み 2026-10-01】3 の 5 からの逸脱**: 計測(M1–M3)を、3 の 5 と 6 のリスクの対策の「デスクトップが静かな間に」ではなく、ユーザーのデスクトップが動いたままの負荷の下で回した。ユーザーはこの負荷の下の数字を受け入れた(9 の 14)。
- 開閉 50 回: `nested_acceptance_clients_churn_gles2` と `_vulkan` が通った(227.973 s と 227.672 s)。kokewm の要約は 2 つとも `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=0 device=destroyed`、clients.log の protocol error 0、許可リストの外の WARN / ERROR 0(calloop の WARN が gles2 で 58、vulkan で 73)。任意の 1000 回は回していない(`CHURN_CYCLES` は定数の 50 で、変えると木が変わる)。
- M1(4K、release、validation off、3 回): `finish()` の戻りから fence まで(ほぼ GPU 時間)は p50 0.571–0.595 ms、p99 1.298–1.764 ms(144 Hz の予算の p50 8.2–8.6 %、p99 18.7–25.4 %)。2 フレームを並べた間隔は p50 0.554–0.556 ms(144 Hz の 8.0 %)。CPU は p50 0.048–0.065 ms。帯域の見積り(1 画素 40 バイト)は並べた間隔の p50 で 597.2–599.1 GB/s で、A770 の公称 560 GB/s を超えるので、見積りは量の上限で、帯域を測ったものではない。外れ値は 2 回目の裾(`finish()` から fence の最大 4.170 ms)。
- M2(P2、debug の被験体、validation off、2 回 × 2 ホスト): frame done から commit まで p50 0.553–0.583 ms、p99 0.730–1.237 ms、最大 0.819–2.972 ms。どれも 514 の frame done をすべて測り(外したもの 0)、最大の in_flight は 1。p99 と最大の大きいのは 1 回目の Gles2 だけで、2 回目では出なかった。
- M3(shm の読み、release): 4K の 1 面を `PoolMemory` で 9.635 ms(新しいバッファ)と 9.284 ms(使い回すバッファ)、`copy_from_slice` で 5.573 ms と 2.310 ms。`PoolMemory` の読みは 144 Hz の予算(6.944 ms)を超え、60 Hz(16.667 ms)に入る(`copy_from_slice` はどちらも 144 Hz の予算の内)。統合担当の C のプローブ(`shm-probe/`)も置いた。決定は 9 の 13(今、ADR-014 の「追記: M1a CP2」の 1 の代替案に切り替える。スケール 1.5 の出力を覆う 5120x2880 の面は、見積りで約 17 ms)。M3 は新しい候補でやり直す(やり直した。下)。
- CP5 のゲートのログ(`cp5-check.log`、`cp5-gpu.log`)も `runs.tar.xz` に置いた(H1)。
- **CP5 の候補 2 でのやり直し**(2026-10-01、9 の 13 と 12): 候補 2 の木 `873ffe4dce5f-e3b0c44298fc-e3b0c44298fc`(コミット 873ffe4)で、統合担当がユーザーの許可を得て、M3 と開閉 50 回を 1 つずつ単独で順に回した。M1 と M2 は shm を通らないのでやり直していない。負荷は 9 の 14 と同じデスクトップの普段の負荷(各項目の前の 1 分の load average は 4.74–8.15。統合担当が見た値)。生の結果、ログ、表は証拠の README の「CP5 の候補 2 でのやり直し」と `candidate2/`。
  - M3(`measure_shm_copy`、release、50 回の中央値): 本番の `copy_rows`(memfd のプールから新しいバッファへ)は 3840x2160 で 4.195 ms(7.91 GB/s)、5120x2880 で 8.368 ms。4K は 144 Hz の予算(6.944 ms)の内、5120x2880 は 144 Hz を超えて 60 Hz(16.667 ms)の内。bdd7e79 の `PoolMemory` の 9.635 ms(4K、新しいバッファ)と、5120x2880 の見積り約 17 ms(測っていない)より短い。ヒープのプールの目安(`copy_from_slice` で 0 で埋めた新しいバッファへ / 使い回すバッファへ、`with_capacity` と `extend_from_slice`)は、4K で 5.561 / 2.781 / 4.718 ms、5120x2880 で 8.176 / 4.876 / 7.526 ms。同じ条件の比べではない(差を読み方の切り替えだけに帰せない): `copy_rows` は memfd のプールを、目安と bdd7e79 の M3 はヒープのプールを読む。書き先も違い、bdd7e79 の M3 の新しいバッファは計時の中で 0 で埋めた `vec![0; len]`、候補 2 の `copy_rows` は 0 で埋めない `with_capacity`(書き先が近い目安は `extend_from_slice`)。目安どうしでは、どちらの大きさでも新しいバッファへの写しが使い回すバッファへの写しより長いが、その差の内訳は測っていない(試験の doc の glibc の mmap の閾値の説明では、4K の差を説明しきれない。証拠の README)。写し先の使い回しはマイルストーン M2(12 の「しないこと」)で、memfd のプールからの `copy_rows` への効き目は測っていない。
  - release の shm のテスト(`vk_smithay::renderer::shm::tests` の全体): 6 通過(切り詰めの試験を含む)、`measure_shm_copy` は `#[ignore]`。最適化した写しでも、守りの前提(SIGBUS を Smithay の守りが受けて `BadMap` と `invalid_fd`)が成り立つ。
  - 開閉 50 回: 2 ホストとも通った(227.980 s と 226.774 s)。kokewm.log の `build=` は候補 2 の木の ID で、要約は 2 つとも `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=0 device=destroyed`、clients.log の protocol error 0(守りの誤った発動による `invalid_fd` もない)、許可リストの外の WARN / ERROR 0(calloop の WARN が gles2 で 64、vulkan で 49)。Smithay の debug の「SIGBUS caught」の行は、e2e の kokewm.log の記録の範囲(info)の外。
  - 候補 2 のゲートのログ(`cp5b-check.log`、`cp5b-gpu.log`、`cp5b-check2.log`。数は 12)も `candidate2/runs2.tar.xz` に置いた(H1)。
- 4.2 の 1 つ目の条件(R を候補の木で回して記録した)は、M1、M2 と開閉 50 回について bdd7e79 で満たした(負荷は 9 の 14 で受け入れた)。shm の読みの切り替え(9 の 13)で新しい CP5 の候補を作るので、M3 と開閉 50 回(foot は shm のクライアント)はその候補の木でやり直す(10 の残り)。M1a の完了には G5、U1、U2(新しい候補のビルドで)と 3 の 8 も残る。
  - 2026-10-01: 切り替えは CP5 の候補 2 として実装し、コミットした(873ffe4。12)。M3 のやり直しは `measure_shm_copy`。
  - 2026-10-01: 4.2 の 1 つ目の条件を満たした。M1 と M2 は bdd7e79(候補 2 はその経路を変えない)、M3 と開閉 50 回は候補 2 の 873ffe4(上)。M1a の完了には G5、U1、U2(候補 2 のビルドで)と 3 の 8 が残る。

### 12. shm の読みの切り替え(CP5 の候補 2、統合担当、2026-10-01)

9 の 13 の決定(ADR-014 の「追記: M1a 段階 5」の 4)の実装。ADR-014 の記録は同じ追記の 5。shm のプールの読みを、`/proc/self/mem` の位置指定の読み(`PoolMemory`)から、ADR-014 の「追記: M1a CP2」の 1 の代替案(kokewm-core の `vk_smithay::renderer::shm` の、監査した unsafe の copy 1 か所)に替えた。計画は `target/shm-switch-plan.md`(第 2 版。健全さ、方針と設計、試験と手順の 3 観点のレビュー `target/shm-switch-plan-review.json` を入れた)。作業者がテストを先に書いて実装し、コードのレビューと修正を経た(記録は `target/shm-switch-impl-result.json`)。bdd7e79 の R の文書は先に 8b93d89 でコミットしたので、候補 2 の差分は切り替えだけ。

**設計**
- `ShmBuffer::copy_rows(&self, buffer, rows) -> Result<Vec<u8>, VkSmithayError>`(`memory` の引数をなくした)が、`with_buffer_contents` の閉包の中でだけ写す。プールのポインタは閉包の外に出ず、プールへの参照も作らない。`unsafe fn` は作らない。
- 許可は `copy_rows` の宣言に付けた `#[allow(unsafe_code, reason = "ADR-014: the one audited copy out of a client's shm pool")]` の 1 つだけ(`mod shm;` には付けない。試験のモジュールまで覆うため)。koke-render の `PipelineKind::shaders` と同じ形。
- 閉包の中の順:
  - `span` は `(usize, usize)` を返し、panic しない(`span(2..1)` は None。以前の `span` は逆の範囲で引き算があふれた)。
  - その場で `start + len <= pool_len` を確かめ直す(健全さを `span` の算術に預けない)。
  - 範囲の前の行はゼロ(`Vec::with_capacity` と `resize(skipped, 0)`)。`len == 0` なら写さずに、そのゼロの前置きを返す。
  - 書き先は `spare_capacity_mut().get_mut(..len)` で確かめた空き容量、元は `pool.wrapping_add(start)`。
  - 写しの前後に `compiler_fence(SeqCst)`(写しを Smithay の守りの設定と解除の外に動かさない)。
  - unsafe のブロックは 2 つで、どちらも操作 1 つ(`ptr::copy_nonoverlapping` と `Vec::set_len`)。それぞれに `// SAFETY:`。
- `// SAFETY:` の前提: `pool` と `pool_len` は閉包が受け取ったもので、閉包が戻る前にこのスレッドで使う(Smithay はプールの読みのロックを持つので、写像し直されない)。範囲は確かめた `0..pool_len` の中で、書き先はプールと重ならない新しい割り当て。クライアントがファイルを切り詰めていれば写しは SIGBUS を起こし、Smithay の守り(このスレッドの、このプールのアドレスだけ)がプールを無名のゼロのページで覆って写しは終わり、`with_buffer_contents` は閉包の後に `BadMap` を返して、写したものは捨てられる。同時の書き込みは別のプロセスからで、Rust のメモリモデルの外。元は 1 回だけ読み(読み直しも比べもしない)、u8 に不正な値はないので、画素が途中の値になるだけ。
- 守ること: 閉包の中で panic しない(Smithay は巻き戻しで SIGBUS の守りを戻さない)。写しは呼んだスレッドに留める(守りはスレッドごと。別のスレッドに移さず、並列にしない)。
- ADR-014 の「追記: M1a CP2」の 1 の文面との違い(意図したもの): 代替案は `slice::from_raw_parts` からすぐ写すとしていたが、プールへの参照を作らない `ptr::copy_nonoverlapping` にした。volatile や atomic の写しは採らない(元は 1 回だけ読み、u8 に不正な値はなく、書き込みは別のプロセスから)。
- 方針: kokewm-core の crate の根(`lib.rs`)に `#![deny(clippy::undocumented_unsafe_blocks, clippy::multiple_unsafe_ops_per_block)]`(koke-gpu と同じ監査の強さ)。`scripts/check-deps.sh` は koke-gpu の外の許可を表(`allowed_sites`)に持ち、koke-render の `plan.rs` の `PipelineKind::shaders` と kokewm-core の `shm.rs` の `copy_rows` を、それぞれ関数に直接付けたもの 1 回だけ通す。koke-render の許可の理由の文は、koke-gpu の外の唯一の場所ではなくなったので `"ADR-014: vouches for the committed SPIR-V"` にした。
- 消したもの: `PoolMemory`、`VkSmithayError::ProcessMemory`、`VkRenderer` の `pool_memory` の欄。`VkRenderer::new(r, policy) -> Self` は失敗しなくなり、呼ぶ所 8 か所の使われなくなった誤りの扱いを消した(`LaunchErrorKind::Renderer` は他でも使うので残る)。shm の読みは `/proc` に依存しない。
- 依存: kokewm-core の `tempfile` を testkit の feature から dev-dependencies に移し(テストのプールはすべて memfd になり、testkit は使わない)、`check-deps.sh` の testkit だけの外部依存の表から消した。rustix の `param`(切り詰めの試験のページの大きさ)は dev-dependencies だけ。
- **振る舞いの変化**: プールを切り詰めたクライアントは、これまで毎フレームの WARN と `BadMap` で、接続を保った。これからは `copy_rows` が `BadMap` で、Smithay がクライアントの wl_buffer に `wl_shm` の `invalid_fd`(「Bad pool size.」)を送って切断する。切断が処理されるまで、そのプールはゼロとして読まれる。

**テスト**(候補 2 の 4.1。kokewm-core の lib の `vk_smithay::renderer::shm::tests` で、GPU を使わない。`#[ignore]` のほかは `scripts/check.sh` で走る)
- `a_truncated_pool_is_bad_map_and_the_client_is_told`(新): `ShmContents::Pattern` のプール(14,156 バイト。バッファは 1100..14156)を 2 ページ(`rustix::param::page_size()` の 2 倍)に切り詰める。対照として、新しいファイルの終わりより前の行の `copy_rows(0..2)` は模様と等しい。`copy_rows(0..48)` は `Err(VkSmithayError::ShmAccess(BufferAccessError::BadMap))`。クライアントの次の roundtrip は、wl_buffer への `wl_shm` の `invalid_fd` のプロトコルエラーで失敗する。
- `rows_of_a_client_buffer_are_copied`(足した): `46..48`(前の行のゼロと、行 46 と 47)と `48..48`(長さ 0。すべてゼロ)。
- `a_buffer_is_copied_after_its_pool_grows`(新): プールのファイルを `64 * PATTERN_POOL_LEN` に伸ばし、`wl_shm_pool.resize` と roundtrip。Smithay の `pool_len` が新しい大きさになり(写像し直された)、写しは伸ばす前と同じ(写しの間でポインタを持ち越さない)。伸ばしたプールの中でも `47..49`(バッファの最後の行の先)は誤り(`span` だけが拒む範囲)。
- `a_row_range_is_a_part_of_the_buffer`(足した): `span(2..1)` は panic せずに None(`copy_rows` は Smithay の守りの中で `span` を呼ぶ)。
- `#[ignore]` の `measure_shm_copy`(新。`measure_proc_self_mem_read_4k` を置き換えた。R で回す。3 の 5 の M3): 本番の `copy_rows` を、headless の `Fixture` で窓にした `ShmContents::SizedPattern` の memfd のバッファから新しいバッファへ、3840x2160 と 5120x2880 で各 50 回測る。目安は、同じ大きさのヒープのプールからの `copy_from_slice`(`vec![0; len]` へと、使い回すバッファへ。bdd7e79 の M3 と比べるため)と、`with_capacity` と `extend_from_slice`(ゼロで埋めない写し)。試験のコードに unsafe はない。
- testkit: `TestClient::truncate_shm_pool`(コンポジタに知らせずにファイルを切り詰める)、`TestClient::grow_shm_pool`(ファイルを伸ばして `wl_shm_pool.resize`)、`ShmContents::SizedPattern { width, height }`(プールの先頭から詰め物のない行。ダメージは他と同じ最初の 64x48 で、バッファを読む試験のためのもの)。テストのプールはすべて memfd(以前は tempfile)。

**赤**(切り替えの前の木。8b93d89 に新しい試験と testkit を足したもの)
- `a_truncated_pool_is_bad_map_and_the_client_is_told` は、プロトコルエラーの主張で落ちた(roundtrip が `Ok(())`。`/proc/self/mem` の EIO の経路はクライアントに誤りを送らない)。その前の対照と `BadMap` の主張は、古い経路でも通った(`target/shm-switch-red-truncation.log`)。
- `span(2..1)` の主張は、古い `span` で「attempt to subtract with overflow」の panic(`target/shm-switch-red3.log`)。
- 境界の追加(`46..48`、`48..48`)と `a_buffer_is_copied_after_its_pool_grows` は、計画どおり古い経路でも緑だった(`target/shm-switch-red2.log`。伸ばしたプールの中の `47..49` の主張は、その後に変異で足した)。切り替えの後、shm の試験はすべて通る(`measure_shm_copy` は `#[ignore]`)。

**変異**(写しの木 `target/mut-shm-probes` で、専用の target と `scripts/capped.sh`。後で消した)
- `copy_rows` が `span` の判定を使わずに範囲を自分で計算する: その場の確かめ直しが残ると、計画の試験では生き残った(Pattern のバッファはプールの終わりで終わるので、確かめ直しが `47..49` を拒む)。伸ばしたプールの中の `47..49` の主張を足して殺した。確かめ直しも外すと、`rows_of_a_client_buffer_are_copied` が殺す。
- 写しを閉包の外(守りの外)に出す: 切り詰めの試験のプロセスが SIGBUS(signal 7)で落ちる(`--exact` で単独に)。
- `check-deps.sh`: shm.rs の `fn span` に 3 つ目の `#[allow(unsafe_code, ..)]`、または許可を `mod shm;` に移す: どちらも落ちる(変異のない木は通る)。
- `set_len` の `// SAFETY:` を消す、または 2 つの操作を 1 つのブロックにまとめる: clippy が落ちる(crate の根の deny)。

**コードのレビュー**(Codex が使えない 2026-10-05 20:37 までの代わりに、独立の Claude レビュー班。5 観点(健全さ、正しさ、テスト、方針、設計)と、指摘ごとの反証役)
- 健全さと正しさの観点は指摘なし。指摘は 11 で、確かめられたのは 9(すべて minor)、退けたのは 2。振る舞いを変えた修正はない。
- コードの指摘(直した):
  1. koke-render の許可の理由の文が「koke-gpu の外の唯一の場所」のままだった(方針と設計の 2 件): `"ADR-014: vouches for the committed SPIR-V"` にした(`check-deps.sh` の `render_shaders_fn` は 1 回だけ合う)。
  2. shm.rs のモジュールの doc が `// SAFETY:` の SIGBUS の話を繰り返し、panic しない決まりはモジュールの doc にだけあった: モジュールの doc は観察できること(`BadMap`、`invalid_fd`、切断までのゼロ)にし、panic しない決まりを閉包の最初に書いた。
  3. rustix の `param` を通常の依存に足していた: dev-dependencies に移した。
  4. testkit の `ShmBuffer::new` が tempfile と memfd を分けていた: テストのプールをすべて memfd にした。
  5. `ClientError::Buffer` の文が作成だけを言うのに、切り詰めと伸ばしにも使っていた: 「cannot create or change a shared-memory buffer」にした。
  6. 計測の doc にこのリポジトリのコミットのハッシュがあった: 消した。
- 文書の指摘 2 件(文書の段で直す。この計画の分は、この節と、unsafe の方針、crate の表、API の節、「M1a で書く ADR」、「リスク」の注で直した): 実装で偽になる文が、作業者の一覧より多い。10 の残りの ADR-014 の文に加えて、ADR-007 の決定 5(koke-gpu の外で唯一許すのは `PipelineKind::shaders`)、`architecture.md` の unsafe の記述、この計画の各所。安全の前提は Smithay 928d4a9 の文書にない内部(閉包の間の読みのロック、スレッドごとの守り)に依るが、Smithay の rev を上げる手順(ADR-002)はそれを読み直さない。(文書の段で直した: 閉包の間ポインタが有効なことは Smithay の文書にあり(`SU/src/wayland/shm/mod.rs:238-241`)、読みのロック(`pool.rs:107`)はその仕組みなので、ADR-014 に合わせて文書にない内部には数えない。文書にない内部は、スレッドごとの守り(`pool.rs:42`)と、それを巻き戻しで戻さないこと(`:103-134`)。rev を上げるときに文書と内部を `// SAFETY:` と照らして読み直す項目は、ADR-014 の「追記: M1a 段階 5」の 5 の安全の条件に足した。ADR-002 の手順そのものは変えていない)
- 退けた 2: 切り詰めの試験が、切断までゼロとして読まれることを確かめていない(wl_buffer への `invalid_fd` の主張が、Smithay の守りの経路を通ったことをすでに示す。ゼロの読みは Smithay の振る舞いで、kokeWM のコードは作らない)。crate の根の deny は内側の `#[allow]` で外せて、どのゲートも気づかない(計画と ADR-014 の決定 1 のとおりの deny で、koke-gpu と同じ。外すには、レビューで見える `#[allow]` が要る)。
- ゲート(候補 2 のコード): `scripts/check.sh` は 830 通過、0 失敗(fmt、clippy 2 回、check-deps、shellcheck も)。`scripts/check-gpu.sh` は GPU 813 通過(6 は `#[ignore]` で飛ばす)、e2e は 2 ホストで 117 通過(4 は `#[ignore]` で飛ばす)。validation 0、ホストの合成の異常の警告なし。その後に変えたのは `tty-run.sh` の既定のログのフィルタの 1 行(`smithay::wayland::shm=debug`)と文書だけで、`scripts/check.sh` を回し直して 830 通過。

**残り**
- 【済み】文書(ADR-014 の「追記: M1a 段階 5」の 5 の実装の記録と、偽になる ADR-014 と ADR-007 の文への日付付きの注、`architecture.md`)を揃え、**CP5 の候補 2 のコミット**(873ffe4)。
- 【済み】当たる R のやり直し(候補 2 の木で、許可を得て。3 の 5 の手順): `measure_shm_copy`(release)と切り詰めの試験の release の回、開閉 50 回の 2 ホスト(`nested_acceptance_clients_churn_gles2`、`_vulkan`。foot は shm のクライアント。clients.log の protocol error 0 の検査が、守りの誤った発動も捕まえる)。M1 と M2 は shm を通らないのでやり直さない。数字を ADR-014 の追記、11、証拠の README に書く。
  - 2026-10-01: 候補 2 の木 `873ffe4dce5f-e3b0c44298fc-e3b0c44298fc` で回した(切り詰めの試験は、shm の試験の全体を release で回した中で)。`copy_rows` の全面の写しは 4K で 4.195 ms(144 Hz の予算の内)、5120x2880 で 8.368 ms(144 Hz を超え 60 Hz の内)。release の shm の試験は 6 通過。開閉 50 回は 2 ホストで通り、要約は `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=0 device=destroyed`、protocol error 0、許可リストの外の WARN / ERROR 0。数字は 11 の「CP5 の候補 2 でのやり直し」、ADR-014 の「追記: M1a 段階 5」の 5、証拠の README の同じ名前の節に書いた。
- やり直しの結果の文書だけのコミット(直前にユーザーに gpg-agent を準備してもらう)。
- G5(新しい unsafe の経路もレビューに入れる)、U1、U2(3 の 6、7)。U2 の `scale150` と U1 の DP-2(1.5)は、新しい写しをスケール 1.5(クライアントは 2 で描く)で動かす初めての実機の回。ただし、そこの shm のクライアントは既定の大きさの foot だけで(`--config=/dev/null`。kokeWM は最初の configure で大きさを決めず、最大化もせず、M1a の TTY とネストには入力がない)、5120x2880 の面は読まない。5120x2880 の読みは `measure_shm_copy` だけが測る。
  - 解析で、Smithay の debug の「SIGBUS caught on access on shm pool」(target は `smithay::wayland::shm::pool`)とクライアントの `invalid_fd` を探す。U1(`nested-run.sh`)の既定の `KOKEWM_LOG` は `debug` で、この行を含む。U2 のために、`tty-run.sh` の既定のフィルタに `smithay::wayland::shm=debug` を足した(CP5 の候補 2。Smithay のこのモジュールの debug は、この行と「SHM pool resize failed」だけで、増えるログはない)。

**しないこと(記録)**
- Smithay 928d4a9 の `wl_shm_pool.resize(0)` は `handlers.rs` で panic する(大きさ 0 で誤りを送った後も `NonZeroUsize` の `unwrap` に進む)。どのクライアントもコンポジタを落とせる。計画のレビューで見つけ、別の作業に分けた。
- 写し先の使い回し(`copy_rows` の返り値の持ち主が変わる API の変更)と、koke-render のステージングのメモリへ直接写すこと(写しが 1 回減る。unsafe は kokewm-core に残せるが、koke-render と koke-gpu に閉包の形のステージングの API が要り、Smithay のプールのアクセスの中でステージングを動かすことになる)は、マイルストーン M2 で、5120x2880 の計測を見て考える(「後に回すこと」)。

### 13. M1a の完了(記録、2026-10-08)

4.2 の条件のうち、R、U1、U2 は満たした。4 つ目の ADR のステータスの変更は、ユーザーの決定で M2 の `main` へのマージのときに行う(下の「4.2 の条件」の最後)。2026-10-09 に、ユーザーの承認で行った(下の「ADR のステータス」)。M1a は単独では `main` に入れず、`m2` と一緒に入る(下の「main へ」)。

**4.2 の条件**
- R: 【済み 2026-10-01】11。M1(4K)と M2(P2)は bdd7e79、M3(shm)と開閉 50 回は CP5 の候補 2 の 873ffe4。
- U1(Wayfire でのネスト、2026-10-01 18:55–19:05、ビルド 8528182。製品のコードは 873ffe4 と同じ): **合格**。4 段(all、linear、tiled、ccs)とも終了コード 0、`census=ok validation_errors=0 device=destroyed`、許可リストの外の WARN / ERROR 0、444 の configure がそれぞれ 1 回 ack、384 の幾何の変化すべてで buffer = round(論理 × スケール)、SIGBUS 0。ユーザーの目視(同日): 4 つのクライアントが出て崩れなし、操作は問題なし、DP-2 の柔らかさはわずか。範囲はユーザーが受け入れた(下の決定 4)。証拠は `docs/research/evidence/m1a-u1/`。
- U2(TTY のセッション 3、`s3final`、2026-10-01 19:37–19:44、同じビルド): **合格**。6 回とも終了コード 0、`census=ok validation_errors=0 device=destroyed`、needs_sync 0、IN_FENCE の implicit 0、SIGBUS 0、取りこぼし 0(roundtrip は 0 / 4775。S3b は resume の後に 2)、VT 往復 3 回の後の `census after resume` は 3 回とも `[]`。当時の tty_report は、roundtrip の WARN 1 行(2 回目の resume で KMS の有効化が EACCES で 1 回断られ、100 ms 後のやり直しで成功)だけで FAIL にした。ユーザーの目視: 6 つとも問題なし。扱いは下の決定 5。証拠は `docs/research/evidence/m1a-tty-s3final/`。
- ADR、`architecture.md`、設計書: `architecture.md` は段階 5 のコードまで更新し、その後のマイルストーンでも更新を続けた。設計書 v0.5 の注(D4)は 2026-10-08 に `architecture-proposal.md` の末尾に足した(本文は v0.4 のまま。見積りの組み直しを含め、ユーザーが確かめる。8 の 12)。2026-10-09 にユーザーが確かめ、書いたとおりに受け入れた。ADR の照合とステータスの変更(D1)は、ユーザーの決定(2026-10-08。`m2-codex-review.md` の 6 章の 5)で、M2 の `main` へのマージのときに M1b と M2 の分と一緒に行う。照合は、マージの前に ADR ごとの「追記: M2 の完了の照合(2026-10-08)」(ADR-003 は「M1b と M2 の完了の照合」)に書いた。ステータスの変更はマージのときのユーザーの承認で。
- **ADR のステータス**(2026-10-09、ユーザーの承認。「全部すすめで」。`docs/adr/README.md`、`m2-codex-review.md` の 14 章の 5): M1a の ADR(D1 の ADR-002、003、005、007、011、012、013、014、015、016)の照合を受けて、ADR-014 と ADR-015 を承認済み(2026-10-08、M2 の完了で照合)にし、ほかの承認済みの ADR の M1a の追記を確定した。ADR-016 は一部置き換え済み(決定 3 → ADR-019、決定 8 の終了 → ADR-017。ほかは承認済み)。ADR-012 の M1a の追記の 1 は、ユーザーの決定の読み(型の変換は `geom_bridge`、自分の丸めを持つ領域の計算はその module)で確定し、外れた所は M3-0 の Z18 で寄せる。ADR-014 の承認済みの逸脱 1 には M1b の validation なしの計測も入る。決定は各 ADR の「追記: M2 の完了でのユーザーの決定(2026-10-09)」。

**ユーザーの決定(2026-10-01、U1 と U2 の後。git の外の控え `target/m1a-completion-pending.md` から)**
1. 逸脱 9(P2' の第 7 版と CP3 の F20、P3 のアイドル 3.5 秒)を承認する。
2. 逸脱 1 の外で validation のない装置を開く GPU テスト 2 本(`for_timing_opens_the_device_without_validation`、`an_allocation_left_without_validation_is_an_error`)を、ADR-014 の決定 9 の例外として承認する。
3. kokewm-core のセッションの GPU テストの多くが `--validation off` で動いていた件は、今 validation 付きにする(試験だけの変更)。入れた: 5d229d8(5 の逸脱 1 の注。`testkit::ValidationGate`)。
4. U1 の範囲(weston-simple-dmabuf-feedback は操作の前に終わった、linear の段はリサイズなし、1:1 の画素はログの上の大きさ)を受け入れる。
5. U2 の roundtrip のやり直しの WARN を設計どおりとして受け入れ、条件つきの許可を tty_report と `tty-run.sh` に足す。入れた: 5d229d8(tty_report の `Only::PausedBeforeAResume`、`tty-run.sh` の `ALLOWED_BEFORE_A_RESUME`。止まっている間に出て、次のセッションの行がその停止を終える `session activated` のときだけ許す)。許可を入れた木で U2 の 6 つの実行は PASS。
- 同じ日の指示: 実装のセッションなので機能の実装を先に進め、M1a の完了の文書(3 の 8)は後に回す。

**後に回した文書の行き先**
- D5(証拠の README): `m1a-acceptance/`(R)は 11 と 12 のとき。U1 と U2 は 2026-10-08 に `m1a-u1/` と `m1a-tty-s3final/` に置いた(kokeWM 自身のログの行、stats、要約。クライアントの出力と環境は入れていない)。
- D6(HDR プローブ): `docs/research/evidence/hdr-probe/`(段階 5 で置いた)。
- D7(README と COPYING): リポジトリの根に置いた(3ad1df7。m2-plan 15.12)。
- D4: 上の「4.2 の条件」(2026-10-09 にユーザーが確かめた)。D1: 照合は各 ADR の「M2 の完了の照合」の追記(2026-10-08)、ステータスは 2026-10-09 にユーザーが承認した(上の「ADR のステータス」)。
- D3(この計画の中の古い文。1 章の「未回答」のパッケージ、5.7 など): 直していない。今の状態は、この節、`docs/architecture.md`、ADR が持つ。
- target/ の片付け(8 の 9): まだ。M3-0 の Z13(ディスクの整理)で、名指しの形だけを消す(m3-plan の 3 の 4)。git の外の控え `target/m1a-completion-pending.md` は 2026-10-09 に閉じた(どの項目も済んだか、行き先が決まった)。

**Codex の見直し(3 の 9)**
- 2026-10-08 03:45–05:09 に、`main..m2` の 37 コミット(M1a 15、M1b 6、M2 16)を 10 の束で Codex に見せた。M1a のコードは主に B1(GPU の芯)、B2(クライアントのバッファと同期、アダプタ)、B3(TTY と KMS)、B8(描画)、B10(ネストと開発の道具)。指摘は直しの波 1–3(e1b4cb6、47ca2f8、96b6baf)で直し、R(14:37–14:42)と R2(15:14–15:17)で閉じた。記録は `docs/design/m2-codex-review.md`。
- 直しは `m2` に入れた(`m1a-vulkan` では直さない。同 6 章の 1)。TTY に届く critical の直し(B3-01)の回帰は、マージの前の TTY のセッション(2026-10-08。`docs/research/evidence/m2-premerge/`)で見た。そのセッションで Wayfire の側が壊れた件は、記録の 14 章の 4(kokeWM の回帰でなく、Wayfire の wlroots 0.20.2 が VT の pause をまたいで古い CRTC の割り当てを持ち越すことと、`tty-run.sh` のデスクトップの VT の取り違え。この計画の段階 4 の 1.3 の「CRTC の割り当て」が書いた形)。

**main へ**: M1a、M1b、M2 は `m2` を 1 回の `git merge --ff-only m2` で `main` に入れる(ユーザーの承認。`m2-codex-review.md` の 5 章)。

## CP1.5 のレビューで後の段階に回した指摘

CP1.5 の統合レビュー(Claude レビュー班。Codex の代替)で確定し、その場では直さなかった指摘。担当と段階を決めておき、該当する段階の完了条件に含める。critical / major の指摘(GPU-1、GPU-2、C1、T1、T2、T3)は CP1.5 で修正済み。第 6 版: 段階 2 の GPU-3 / 4 / 5 / 6 / 8、C3、C4、C6、C7、C9、T13(b) は CP2 で済んだ(【済み】。詳細は「段階 2 の実装で確定したこと」)。

**段階 2 で必ず直す(クライアントの dmabuf を扱い始めるため、優先度高)**
- 【済み】**GPU-3(gpu / render-gpu)**: 同じ `ForeignImage` を使う自分の submit どうしが、dma-buf の implicit fence だけで順序付けられている。サンプルした入力は READ の fence しか付けないので、次の submit の取得遷移が前の submit のシェーダの読みと解放遷移に対して順序付けられない。FenceExport / FenceAttach の失敗後も同様。対策: `ResourceState::last_use` を使い、その submit で最初に foreign 画像を使うとき、未完了なら自分の timeline semaphore の `last_use` を ALL_COMMANDS で待つ。
- 【済み】**GPU-4(gpu / adapter)**: safe な入口(`SyncFile::from_fd`、dmabuf の import)が、種類を確かめていない fd を Vulkan に渡す。クライアントが dma-buf でない fd を送れば、safe なコードから仕様上の UB に届く。対策: import 時に dma-buf であることを確かめる(`fstatfs` の DMA_BUF_MAGIC、または捨てる EXPORT_SYNC_FILE)、`lseek(SEEK_END)` の大きさを要求量と比べる、`SyncFile` に検査付きの構築子(SYNC_IOC_FILE_INFO)を足す。
- 【済み】**GPU-5(gpu)**: `TargetIsInput` は `Rc` の同一性しか見ない。同じ BO を 2 回 import すると別名の VkImage になり、描画先と入力に同時に使えてしまう。対策: `ForeignImageInner` に (st_dev, st_ino) を持たせ、BO の同一性で別名を拒否し、1 submit で BO ごとに取得と解放を 1 回にする。
  - 第 6 版: 規則を改めて実装した。読むだけの import は 1 submit に複数あってよく(それぞれが取得と解放をする)、書いた BO を別の import から使うときだけ `ContractError::AliasedImport`。描画先と入力が同じ BO なら `TargetIsInput`。BO の `last_use` は全 import が共有する。

**段階 2**
- 【済み】**GPU-6(gpu)**: 描画範囲とビューポートを maxFramebufferWidth/Height と maxViewportDimensions で検査していない(ANV / RADV では 16384 で実害なし)。open 時に読み、超えたら `ContractError::OutOfBounds`。
- 【済み】**GPU-8(gpu)**: (1) `completion_fence()` と `RenderFence::export()` が渡す dup を台帳の fd.sync_file で数えていない。(2) FenceExport の失敗時に `completion_fence()` が古い fence を返し続ける。(3) dup が EMFILE で失敗するとメインスレッドでブロックする。対策: `SyncFile` 自体で数える、失敗時は timeline のポーリングに退避する、dup の失敗はエラーにする。
- 【済み】**C4(adapter)**: `Frame::finish` に必要な `SceneContents` と `SceneHistory` を `VkFrame` が持っていない。`OutputScene::new(buffer)` と `parts_mut()` を足し、`VkFrame` に `contents` と `&mut SceneHistory` を持たせる(凍結した継ぎ目の変更ではない)。
- 【済み】**C6(render-pure / adapter)**: `SceneHistory::begin_frame`、`Repair`、`scanout_encode_damage` が OutputPhysical のままで、シーンの向き(Framebuffer)と合わない。M1a は `begin` だけを使うので、M1b / M3 の経路であると ADR-011 に書くか型を直す。あわせて、アダプタの経路(frame_ops → coverage → SceneHistory)にも persistent_scene と同じ性質のテストを足す。
- 【済み】**C7(adapter / output)**: testkit の `recording::DrawOp` と koke-render の `ops::DrawOp<T>` が同名で座標空間が違う。testkit の方を `RecordedOp` に改名し、`render_texture_from_to` の全引数とフレームの (output_size, transform) を記録して、記録したフレームを frame_ops → RefFrame で再生できるようにする(受け入れ 4 を実際の要素列で確かめるため)。
- 【済み】**C9(output)**: 描画の失敗の理由が `PresentError::Render(Box<dyn Error>)` で消え、`InvalidateReason::IncompleteSceneRepair` を選べない。変種を捨てるか、`PresentRenderer` に分類のフックを足す。継ぎ目の判断なので統合担当が決める。
  - 第 6 版: 変種を捨てた。`OutputRenderState::present` がどの Render の失敗でも `RenderError` で無効化する(ADR-011 の追記)。
- 【済み】**T13(b)(adapter)**: `VkTexture` / `RenderTarget` の値が強い Dmabuf を持たないことと、`VkRenderer` の無効化が 3 つのキャッシュを空にすることを、CP2 の完了条件のテストにする(`vk_smithay/gpu_tests.rs`)。

**段階 3**(第 7 版: すべて済み。「段階 3 の実装で確定したこと」)
- 【済み】**C2(app)**: ドライバは「幾何が変わったら全面ダメージ」を契約にしているが、app のスケール方針は host_logical だけが変わった場合に None を返す。そのままだと configure に ack されず、ビューポートが古いままになる。`DriverUpdate.geometry = Some` のたびに `invalidate_render_state` を呼ぶか、理由の変種を足す。`fixed_rescaled` のテストを本物に置き換える。
- 【済み】**C3(adapter → app)**: GPU の最大の大きさがネストのドライバに届かない(`buffer_px ≤ min(8192, ModifierInfo::max_extent)`)。`VkRenderer::max_target_edge(format, modifiers)` のような固有メソッドを足し、app::nested が `NestedOutputDriver::new` に渡す。
  - 第 6 版: `VkRenderer::max_target_edge` を足した(`max_render_size` も含む)。app::nested が 8192 の上限を掛けて `NestedOutputDriver::new` に渡すのは段階 3(第 7 版: 済み。`app::nested::host_format`)。
- 【済み】**C11(app)**: クライアントの commit と frame 要求をペーシングのドライバに届ける継ぎ目がない。blocker の解除で後から適用される commit もあるので、State に「描画が要る / frame 要求あり」の蓄積を置き、ループの各反復の後に取り出して `driver.on_damage` と `on_client_frame_request` に渡す。
- 【済み】**T8(app)**: 起動した子の SIGINT / SIGTERM が既定の処理になることを確かめていない(SIGPIPE だけ)。親でその 2 つを無視にした補助プロセスから起動して確かめる。
- 【済み】**T12(nested-pure)**: ドライバの proptest に、サイズの違う configure の保留中に Skipped になる経路と、アイドル中に描画もタイマも要求しない不変条件を足す。

**段階 4 の前**
- **C10(adapter / tty)**: `RecordingFence` がエクスポートできないので、DRM の提示部を GPU なしで振る舞いまで試せない。パイプなどで作れるようにし、needs_sync と completion_point を L2 で試す。
- **VkFence の None(tty。第 6 版で足した)**: `VkFence::export` は、未完了のまま dup に失敗したときも None を返し、`DrmCompositor` はそれを IN_FENCE_FD -1 として commit する。`DrmPresenter` は `export` だけに頼らず、未完了の None を退避の経路(timeline で点を待つ、または描画のエラー)に回し、そのテストを段階 4 の完了条件に入れる(「段階 2 の実装で確定したこと」の vk_smithay)。

## CP2 のレビューで後の段階に回した指摘

CP2 の統合レビュー(Claude レビュー班。Codex の代替)で確定した major 4 件(CP2-CT-1、CP2-CT-2、M-UPLOAD、T-2)は CP2 で修正済み。次の指摘は、継ぎ目の変更や段階 3 の配線が必要なので、段階を決めて回す。

**段階 3(app::nested の配線と一緒に決める)**(第 7 版: すべて済み。「段階 3 の実装で確定したこと」の継ぎ目の決定)
- 【済み】**CP2-CT-5(output / app)**: 提示部と描画状態が別々の `Output` の参照を持ちうる。`OutputPresenter` に Output を渡すか、1 か所から取る形にする(凍結した継ぎ目の変更なので統合担当が決める)。
- 【済み】**CP2-CT-6(output / app)**: submit の後のエラー(FenceExport / FenceAttach、ホストの失敗)で、そのフレームのクライアントのバッファが GPU の完了を待たずに捨てられる。エラーと一緒に client_buffers(または GpuPoint)を返し、段階 3 の retire の列で保持する。
- 【済み】**CP2-CT-7(elements / app)**: 1 つのウィンドウの位置が不正だと、出力全体の描画が失敗する。そのウィンドウだけを飛ばし、ログは頻度を制限する方針を決める。
- 【済み】**CP2-CT-8(output / app)**: 提示部の形式と修飾子の一覧を、ホストとレンダラの交わりと `max_target_edge` から導いていない。`UnprobedFormat` が HostLost に写る。`NestedPresenter::new` と `PresentError` を段階 3 の配線で直す。
- 【済み】**M-DEVICE-LOST(app)**: デバイスロストの扱い(M1a ではエラーで終了する)を app の終了経路で守る。
- 【済み】**T-5(adapter)**: vk_smithay の churn テスト(台帳と fd の基準線)を、CP3 の churn と一緒に足す。

**段階 4 の前**
- **M-FENCE-DEVICE(gpu / adapter)**: `VkFence` がデバイスの ID を持たない。M1a はデバイス 1 つなので実害はないが、DRM の経路とマルチ GPU の前に、RenderFence と VkFence にデバイスの ID を通す。

**M1b 以降**
- 【済み】**M-ALIAS(gpu)**: 読み取りだけの別名の import(同じ BO の 2 回の import)の遷移を、LINEAR ARGB8888 でしか確かめていない。RC_CCS / RC_CCS_CC で GPU の確認をし、必要なら koke-gpu で import を 1 つにまとめる。ADR-015 に記す。段階 5 の L6 で、M1a のうちに確かめた(決めること 4 で (a)。`device::gpu_tests::alias_ccs::read_only_aliases_of_a_fast_cleared_ccs_bo_share_a_submission`)。import はまとめていない。記録は ADR-015 の「追記: M1a 段階 5」。

## workspace と crate の変更

```
crates/koke-resource   L0   retire モジュールを追加(純粋)
crates/koke-gpu        L1   新規。Vulkan デバイスと GPU 資源の所有。workspace で唯一 unsafe を(モジュール単位で)許す crate(外の例外は関数 1 つずつ: koke-render の PipelineKind::shaders と、CP5 の候補 2 からの kokewm-core の ShmBuffer::copy_rows。unsafe の方針)
crates/koke-render     L1   history に加え、ops(公開の DrawOp<T>)、plan(純粋)、reference(feature testing)、GPU 実行部、シェーダ
crates/kokewm-core     L2/L3  drm_modifiers、geom_bridge、vk_smithay、backend::{nested, tty}、output、elements::scene、app の配線、testkit の追加
crates/kokewm          bin  引数を kokewm-core に渡すだけ。e2e テスト(feature e2e)
.config/nextest.toml   GPU / e2e のテストグループ
scripts/check-gpu.sh   GPU テストと e2e(このマシン専用。e2e の対象は製品の features で別にビルドする)
scripts/test-features.sh  テスト用 features の一覧(check.sh と check-gpu.sh が読む唯一の定義)
scripts/compile-shaders.sh  GLSL → SPIR-V(glslc --target-env=vulkan1.3 -O)と spirv-val(第 5 版)
scripts/tty-run.sh     TTY での実行手順(ユーザーが VT 上で実行する)
```

### 依存ルール(check-deps.sh の表を更新する)

| crate | 依存してよい workspace crate | 外部 crate |
|---|---|---|
| koke-resource | (koke-time は許可のまま。M1a では使わない) | なし |
| koke-gpu | koke-resource | ash、gpu-allocator、rustix、thiserror、tracing(feature `testing` の間だけ gbm) |
| koke-render | koke-gpu、koke-geom、koke-resource(koke-color は M1b) | thiserror、tracing |
| kokewm-core | koke-time、koke-geom、koke-resource、koke-gpu、koke-render | smithay、wayland-client、wayland-protocols、calloop、calloop-wayland-source、rustix、nix、drm-ffi(CP4)、thiserror、tracing |
| kokewm | kokewm-core | anyhow、tracing、tracing-subscriber |

- L1 の禁止リスト(smithay、wayland-*、calloop、pipewire、zbus、input、udev、libseat)は変えない。gbm は L1 で許される。
- `anyhow` は bin だけに許す(現行の規則のまま)。app の起動関数は `thiserror` の `LaunchError` を返す。
  - main.rs は、anyhow で文脈を付けてログに出す。終了コードは `LaunchError::exit_code()` から取り、`std::process::exit` で終える。
  - anyhow の Err を main から返すと、終了コードは常に 1 になり、起動時の「ホストが非対応」(5)が失われるため。
- **製品の features の検査**(`check-deps.sh` に足す):
  - `cargo tree -p kokewm -e normal --prefix none --format '{p} [{f}]'` の各パッケージの有効な features に、koke-gpu と koke-render の `testing` / `gpu-tests`、kokewm-core の `testkit` / `gpu-tests`、kokewm の `e2e` が現れないこと。
    - `-e features` の順方向の木は、根のパッケージが有効にした features を示さないので使わない。`{f}` は示す。
  - gbm crate 自体は Smithay の `backend_gbm` が通常の依存として引き込む(`SU/Cargo.toml:41, 96`)ので、検査の対象にしない。
- **形式の型の検査**: koke_gpu の形式の型(`Fourcc`、`Modifier`、`ModifierInfo`、`FormatTable`)の参照が、`crates/kokewm-core/src/vk_smithay/` の外(kokewm-core と kokewm)にあれば失敗にする。
  - コメントを除いてから、`koke_gpu::<型>` のパスと、koke_gpu を含む `use` 文を `;` まで調べる(入れ子の `{}` に隠れない)。
  - koke_gpu の別名(`koke_gpu as`、`use koke_gpu::{self as ..}`)と glob(`use koke_gpu::*`)も失敗にする。別の名前で型が入るため。
  - 他の crate の再公開や、vk_smithay の中の型の別名を経由する参照は検査しない。コードレビューで見る。
- **依存の種類**: 辺、外部 crate の許可リスト、L0 / L1 の禁止リストは、通常の依存と build-dependencies の両方を調べる(`cargo tree -e normal,build`)。
  - dev-dependencies は意図して調べない。テストのバイナリにしか入らず、テストは他の層のテスト支援を使ってよいため(例: koke-render のテストが koke-gpu の `testing` を使う)。

### unsafe の方針(ADR-014)

**許可する範囲**
- workspace の `unsafe_code = "deny"` は変えない。
- `koke-gpu/src/lib.rs` は crate の根で deny を保ち、FFI が要るモジュールの宣言にだけ `#[allow(unsafe_code)]` を付ける。
  - この書き方が `lints.workspace = true` のまま通り、許可のないモジュールの unsafe はエラーになることを `target/scratch-m1a-lintcheck2` で確認した。
  - 許可するモジュール: device、diagnostics(コールバック)、memory / image、dmabuf(import と `dmabuf::sync`)、submit、pipeline、sync(semaphore のエクスポート)。
  - 純粋なモジュールは unsafe を持たない: format、barrier、submit_plan、spirv_iface、error、testing。
  ```rust
  #![deny(unsafe_code)]
  #![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks, clippy::multiple_unsafe_ops_per_block)]
  #![warn(missing_docs)]
  #[allow(unsafe_code)] mod device;
  #[allow(unsafe_code)] mod submit;
  mod barrier;   // 純粋
  mod spirv_iface; // 純粋
  // …
  ```
- kokewm-core(CP5 の候補 2、2026-10-01。ADR-014 の「追記: M1a 段階 5」の 5、段階 5 の 12): 許可は、`vk_smithay/renderer/shm.rs` の `ShmBuffer::copy_rows` の宣言に付けた `#[allow(unsafe_code, reason = "ADR-014: the one audited copy out of a client's shm pool")]` の 1 つだけ(`mod shm;` には付けない。試験のモジュールまで覆うため)。unsafe のブロックは 2 つで、どちらも操作 1 つ(`ptr::copy_nonoverlapping` と `Vec::set_len`)。写しは `with_buffer_contents` の閉包の中で、閉包は panic せず、写しは呼んだスレッドに留める(Smithay の SIGBUS の守りはスレッドごとで、巻き戻しで戻らない)。
  ```rust
  // kokewm-core/src/lib.rs(koke-gpu と同じ監査の強さ)
  #![deny(clippy::undocumented_unsafe_blocks, clippy::multiple_unsafe_ops_per_block)]
  ```
- unsafe のブロックには、すべて `// SAFETY:` で前提を書く。
- `check-deps.sh` の検査:
  - `(allow|expect|warn)\s*\([^)]*\bunsafe_code` を grep する(複数行に分かれた属性も含む)。対象はテストも含む。
    - `crates/koke-gpu/` の外にあれば失敗にする。例外は 2 か所で、どちらも関数に直接付けた `#[allow(unsafe_code, reason = ..)]` を 1 回だけ通す(表 `allowed_sites`): koke-render の `src/plan.rs` の `PipelineKind::shaders`(第 5 版。下の「公開 API の制約」の `ShaderCode`)と、kokewm-core の `src/vk_smithay/renderer/shm.rs` の `ShmBuffer::copy_rows`(CP5 の候補 2、2026-10-01。それまでは koke-render の 1 か所だけ)。
    - koke-gpu の中で許すのは、`src/lib.rs` の `#[allow(unsafe_code)]` を直前に置いた `mod <名前>;`(名前は device、diagnostics、dmabuf、image、memory、pipeline、submit、sync。`pub mod` は不可)と、S1 の `tests/spike_gate.rs` だけ。
    - それ以外(純粋なモジュールの内側の `#![allow(unsafe_code)]`、crate の根の `#![allow(unsafe_code)]`、`pub mod testing` への許可、`tests/gpu_tests.rs` など)はすべて失敗にする。
  - `crates/*/Cargo.toml` に `unsafe_code` のキーがあれば失敗にする。
  - 全 crate が `[lints] workspace = true` を持つことを確かめる。

**公開 API の制約**
- koke-gpu の公開 API には、ash / vk / gpu-allocator の型も、生のハンドルも出さない。公開関数はすべて safe にする。
  - 第 5 版: 例外は公開の unsafe fn 1 つ、`ShaderCode::from_validated_words(&[u32])` だけ(ADR-014 決定 3)。前提は「`spirv-val --target-env vulkan1.3` がその語を受け付ける」こと(`VUID-VkShaderModuleCreateInfo-pCode-08737`)で、実行時には確かめられない。`PipelineDesc` は `ShaderCode` を取り、下の interface の検査は多層の防御として残す。
  - この前提に頼るのは 2 か所: koke-render の `PipelineKind::shaders`(根拠は `scripts/compile-shaders.sh` の spirv-val と、コミットした .spv をコンパイルの出力とバイト一致に保つ `tests/shaders.rs`。koke-gpu の外の unsafe_code の許可で、`scripts/check-deps.sh` がこの関数の 1 か所を許す。CP5 の候補 2 までは koke-gpu の外で唯一で、その後はもう 1 つ kokewm-core の `ShmBuffer::copy_rows` がある)と、koke-gpu の `testing::committed_shader`(根拠は `shaders/compile.sh` の spirv-val と `tests/shaders.rs::committed_spirv_matches_sources`)。
- その前提を守るため、暗黙の契約を実行時の検査に変える。
  - `create_pipeline` は、SPIR-V の interface を `spirv_iface::check`(段ごと)と `check_pair`(頂点とフラグメントの組)で検査する。契約違反は `GpuError::Contract(InvalidShader)` にする。
    - エントリポイントは `main` 1 つで、実行モデルが段と一致すること。
    - 資源の変数は、set 0 / binding 0 の combined image sampler 1 つだけであること。配列ではなく、Dim は 2D、サンプルの型は float であること(`VUID-vkCmdDraw-viewType-07752`、`-format-07753`)。
    - push constant のブロックが 128 B 以下であること。
    - その他の資源用のストレージクラス(Uniform、StorageBuffer、Image など)を使わないこと。
    - 頂点の段は、組み込み変数以外の Input を持たないこと(頂点バッファは bind しない)。
    - フラグメントの段の出力は、Location 0 の float の vec4 ちょうど 1 つであること。
    - OpCapability は許可リスト(Shader など)の中だけであること(`VUID-VkShaderModuleCreateInfo-pCode-08740`)。
    - `check_pair`: 頂点の段の出力とフラグメントの段の入力が、Location と型で一致すること(`VUID-RuntimeSpirv-OpEntryPoint-08743`)。
  - `Submission::render` は次を `Err` にする。
    - 描画先が inputs にも入っている(Rc の同一性で比べる。`TargetIsInput`)。
    - area の大きさが 0、オフセットが負、または描画先からはみ出す(`OutOfBounds`)。
    - 用途が足りない(`MissingUsage`)。
      - 描画先: render_target の用途がない。または、Sampled で import した ForeignImage である。
      - 入力: sampled の用途がない。または、RenderTarget で import した ForeignImage である。
  - `RenderPass::scissor` は、矩形を area に切り詰める(負のオフセットは 0 にする)。交わりが空なら、次の draw は何も描かない。
  - `RenderPass::draw` は次を `Err` にする。
    - push が、パイプラインの宣言したブロックより長い。
    - 宣言していない入力を使った。
    - サンプラを使うパイプラインなのにテクスチャがない。
    - テクスチャの添字が inputs の範囲外(`OutOfBounds`)。
    - パイプラインの描画先の形式が、描画先の VkFormat と違う(`FormatMismatch`、`VUID-vkCmdDraw-colorAttachmentCount-06180`)。ForeignImage は、Fourcc を形式表で VkFormat に変えて比べる。
  - 第 5 版: `Submission` に記録する資源(`Image`、`ForeignImage`、`Pipeline`、`StagedUpload`)は、すべてその `Submission` の `GpuDevice` のものでなければならない。状態を変える前に確かめ、違反は `ContractError::WrongDevice` にする。
  - `Submission::upload` は次を `Err` にする。
    - 最初の `render` の後に呼んだ(`UploadAfterPass`)。
    - dst に upload_dst の用途がない(`MissingUsage`)。
    - 矩形が dst からはみ出す(`OutOfBounds`)。
    - stride が「幅 × 画素のバイト数」より小さい。どれかの矩形で、src の長さが「オフセット + stride × (行数 − 1) + 幅 × 画素のバイト数」より短い(`OutOfBounds`)。
  - `Submission::copy_to_host` は、元の画像の copy_src の用途と、矩形が元の画像の中にあることを確かめる。
- **資源の状態は、submit の成功後にだけ書く。**
  - `Submission` は、記録中の資源の状態の変化を自分の保留リストに集め、記録中は資源に書かない。対象は、内部の Image のレイアウトと、触れた全ハンドルと一時的な semaphore の `last_use`。
  - `submit()` は、`vkQueueSubmit2` が VK_SUCCESS を返した後でだけ、保留リストを資源の Cell に書く。
  - submit が失敗したとき、または submit せずに `Submission` を Drop したときは、保留リストを捨てる。コマンドバッファとスロットはリセットして返し、一時的な semaphore は `last_submitted()` の点で retire する。
    - 第 5 版: `GpuError::DeviceLost` の後は、スロットをリセットも再利用もしない(失敗した submit のコマンドバッファが pending のまま残りうる。`VUID-vkResetCommandBuffer-commandBuffer-00045`)。スロットは retire し、`vkDeviceWaitIdle` の後にデバイスと一緒に破棄する(timeline はもう進まない)。
  - こうしないと、失敗した submit の後の次のバリアが、誤った oldLayout を使う(`VUID-VkImageMemoryBarrier2-oldLayout-01197`)。app は描画のエラーの後も動き続ける(「1 回の描画(ネスト)」の 5)。
  - 保留リストと semaphore の stage は、純粋な `submit_plan` で表し、GPU なしで単体テストする。

**unsafe を koke-gpu に閉じ込める**(CP5 の候補 2(2026-10-01)から、kokewm-core の shm の写し 1 か所を除く)
- dma-buf の ioctl(`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` = `_IOWR('b', 2)`、`IMPORT_SYNC_FILE` = `_IOW('b', 3)`、`/usr/include/linux/dma-buf.h:119-181`)は、`koke-gpu` の `dmabuf::sync` モジュールだけに置く。rustix 1.1 の `ioctl` を使う(`rustix-1.1.5/src/ioctl/mod.rs:91`)。
- kokewm-core の unsafe は、shm のプールの写しの 1 か所だけ(CP5 の候補 2、2026-10-01。上の「許可する範囲」。それまでは「kokewm-core には unsafe を置かない」で、shm は `/proc/self/mem` から読んでいた)。ほかには置かない。
  - dmabuf feedback の形式表は `FileExt::read_exact_at` で読む。
  - テストの memfd は rustix の safe API で作る。
  - 子プロセスの起動は nix の safe な `posix_spawn` で行う(`pre_exec` は unsafe なので使わない)。
  - 環境変数の書き換え(`std::env::set_var`)は edition 2024 では unsafe なので、自プロセスの環境は変えない。

**スレッド**
- 資源のハンドルは `Rc` を使うので `!Send` になる。
- Smithay は `RendererSurfaceState` を `unsafe impl Send + Sync` にしている(`SU/src/backend/renderer/utils/wayland.rs:52-57`)。そのため、ハンドルの Drop で debug_assert を使い、メインスレッドで破棄されたことを確かめる。

### 外部依存(バージョンを固定。オフラインで解決できることを確認済み)

```toml
[workspace.dependencies]
ash = { version = "=0.38.0", default-features = false, features = ["loaded", "debug", "std"] }        # 0.38.0+1.3.281。Smithay と同じ
gpu-allocator = { version = "=0.28.0", default-features = false, features = ["vulkan", "std"] }      # 既定の features は d3d12 / metal を引き込む
rustix = "1.1.5"                                  # 各 crate で features を指定: koke-gpu は fs, mm, event。kokewm-core は time, fs, pipe
nix = { version = "0.31.3", default-features = false, features = ["signal"] }   # kokewm-core。posix_spawn と waitpid(signal は process を含む)。calloop の signals で既にロック済み
calloop = "0.14.4"                                # Smithay と同じ版。kokewm-core で features = ["signals"]
calloop-wayland-source = "0.4.1"                  # calloop 0.14 に依存(Smithay と同じ)
gbm = { version = "=0.18.0", default-features = false }   # koke-gpu の feature testing と dev-dependency だけ(テスト用バッファ)
tracing-subscriber = { version = "0.3.23", default-features = false, features = ["fmt", "std", "ansi"] }   # bin だけ
wayland-protocols = { version = "0.32.13", features = ["client", "server", "staging", "unstable"] }   # staging: fractional-scale。unstable: xdg-decoration。server はフェイクホスト
drm-ffi = "=0.9.1"   # kokewm-core の通常の依存(output::drm::kms の AUTH_MAGIC(0))。テストで drm::control::Mode も作る。drm 0.14.1 を通して既にロック済み
```

- wayland-client は、kokewm-core の通常の依存にする(M0 では testkit だけの optional だった)。
- CP5 の候補 2(2026-10-01、段階 5 の 12): kokewm-core の `tempfile` は、testkit の feature の optional な依存から dev-dependencies に移した(テストのプールはすべて memfd になり、testkit は使わない。`check-deps.sh` の testkit だけの外部依存の表からも消した)。rustix の `param`(切り詰めの試験のページの大きさ)は dev-dependencies だけに付ける。

**ネットワークが要るもの**
- Smithay の `backend_session_libseat` は `libseat 0.2.3` crate を要求する。M2 の `backend_libinput` は `input 0.10.0` を要求する(`SU/Cargo.toml:43, 46`)。
- キャッシュにあるのは `input-0.9.1` だけで、libseat はない。次の 4 つの取得は、2026-09-29 に許可された(「ユーザーの回答」)。
  - `libseat 0.2.3`、`libseat-sys`、`input 0.10.0`、`input-sys`
- 取得は段階 0 で 1 回にまとめる(tty の作業は段階 4)。
- システムの libseat 0.9.3 は導入済み。
- `drm 0.14.1`、`drm-ffi 0.9.1`、`drm-sys 0.8.1` はキャッシュにある。

### Smithay の features(kokewm-core)

- **段階 1 から**: `wayland_frontend`、`desktop`、`backend_drm`、`backend_gbm`
- **段階 4(tty)で追加**: `backend_session_libseat`
- **M1a でも使わない**(M2 で入力と一緒に入れる): `backend_udev`、`backend_libinput`
- **有効にしてはならないもの**: `renderer_gl`、`renderer_multi`、`renderer_pixman`、`backend_winit`、`backend_x11`、`backend_egl`、`backend_vulkan`、`use_system_lib`、`xwayland`
  - `ImportAll` の blanket impl は、`use_system_lib` と `backend_egl` が同時に有効だと `ImportEgl` を要求するように変わる(`SU/src/backend/renderer/mod.rs:706-744`)。
  - `check-deps.sh` で、製品と `--all-features` の両方の `cargo tree --workspace -e normal --prefix none --format '{p} [{f}]'` から smithay の有効な features を読み、この一覧のどれかが入っていたら失敗にする。

### features とテスト用 feature

| crate | feature | 中身 |
|---|---|---|
| koke-gpu | `testing` | `pub mod testing`(`GpuTestEnv`、`TestBuffers`、`FdHistogram`、`SecondDevice`、`GpuSlot`、SPIR-V の契約検査 `check_shader` / `check_shader_pair`)。`dep:gbm` を有効にする |
| koke-gpu | `gpu-tests` | `testing` を含む。GPU テストのバイナリを有効にする |
| koke-render | `testing` | `pub mod reference`(CPU リファレンスと画像比較) |
| koke-render | `gpu-tests` | `testing` と `koke-gpu/testing` |
| kokewm-core | `testkit` | 既存のものに加えて、MemfdAllocator、FakeOutputScene、FakeHostSurface、FakeWaylandHost、TestClient の拡張、RecordingRenderer の拡張、`koke-render/testing`、`koke-gpu/testing`(`GpuSlot` を再公開する) |
| kokewm-core | `gpu-tests` | `testkit` と `koke-gpu/testing` |
| kokewm | `e2e` | headless sway を使う e2e のバイナリ。`kokewm-core/testkit` を含む(TestClient と、testkit が再公開する `GpuSlot` を使うため。e2e の対象は製品の features で別にビルドする) |

**GPU テストの置き場所**
- koke-gpu と koke-render では、テストバイナリ `tests/gpu_tests.rs` に置く。例外は S1 の `spike_gate`。
- kokewm-core では、モジュールごとのクレート内サブモジュール `gpu_tests` に置く(`vk_smithay/gpu_tests.rs`、`output/nested/gpu_tests.rs`、`app/gpu_tests.rs`)。`tests/` の共有ファイルは作らない(担当の衝突を避けるため)。

**`.config/nextest.toml`**
```toml
[test-groups]
gpu = { max-threads = 2 }
e2e = { max-threads = 1 }
[[profile.default.overrides]]
filter = 'binary(gpu_tests) | binary(spike_gate) | test(/::gpu_tests::/)'
test-group = 'gpu'
slow-timeout = { period = "60s", terminate-after = 12 }   # GpuSlot の待ち(上限 10 分)を含む
[[profile.default.overrides]]
filter = 'binary(e2e)'
test-group = 'e2e'
slow-timeout = { period = "60s", terminate-after = 15 }   # e2e のロックの待ち(上限 10 分)を含む
```

**機械全体の GPU と e2e の上限**
- ユーザーの許可(GPU テストは同時 2、e2e は同時 1)を、作業者の数に関わらず守る。
- nextest の test-groups は、1 回の `cargo nextest run` の中でしか効かない。作業者がそれぞれ `check-gpu.sh` を回すと、上限が作業者の数だけ増える。そこで、ロックで機械全体の上限を守る。
- `koke_gpu::testing::GpuSlot::acquire()`
  - `$KOKEWM_LOCK_DIR/gpu-0.lock` と `gpu-1.lock` のうち空いている方を、std の `File::try_lock` で取る(Linux では flock。Rust 1.89 で安定化)。
  - 両方が埋まっていれば 100 ms ごとに試し、10 分で理由を付けて失敗する。待った時間はログに出す。
- `GpuTestEnv::new` は、Vulkan の instance を作る前に GpuSlot を取り、テストの終わりまで持つ。プロセスが死ねば、カーネルがロックを外す(nextest の SIGKILL でも外れる)。
- kokewm-core の `gpu_tests`、`spike_gate`、`SecondDevice` も GpuTestEnv を通す。**GpuTestEnv を通さずにデバイスを作る GPU テストは書かない**(不変条件。コードレビューで確かめる)。
- e2e のフィクスチャは、sway を起動する前に `$KOKEWM_LOCK_DIR/e2e.lock` を待って取り、さらに GpuSlot を 1 つ取る(sway と kokewm の両方が GPU を使うため)。
- `KOKEWM_LOCK_DIR` の決め方
  - `check-gpu.sh` が、本体のチェックアウトの `target/locks` に設定する。worktree から回しても同じ場所になる。
  - 未設定なら「scripts/check-gpu.sh から回すこと」と表示して失敗する。これで、素の `cargo test --features ..gpu-tests` での実行も防ぐ。
- 段階 0 の S2 のスパイク(スクラッチ)は、`flock(1)` で同じファイルを取ってから回す。
- test-groups は、1 回の実行の中の最適化として残す。上の slow-timeout は、ロックの待ちを含めた長さにした。

**スクリプト**
- `scripts/test-features.sh` に、テスト用 features の一覧を 1 か所だけ置く。
  - `TEST_FEATURES=koke-gpu/gpu-tests,koke-render/gpu-tests,kokewm-core/gpu-tests,kokewm/e2e`
  - `GPU_TEST_FEATURES` は、TEST_FEATURES から `kokewm/e2e` を除いたもの。
- `scripts/check.sh` は GPU なしのまま(テストは実行しない。コンパイルと clippy だけ)。追加は 2 つ。
  - `check-deps.sh` の検査。
  - 既存の clippy の後に、テスト用 features でのコンパイルと lint を 1 回足す: `cargo clippy --offline --workspace --all-targets --features "$TEST_FEATURES" -- -D warnings`。
    - これで GpuTestEnv、SecondDevice、GpuSlot、`gpu_tests.rs`、spike_gate、kokewm-core の `gpu_tests`、e2e が、GPU のない検査でも lint される。
    - libgbm と Vulkan のヘッダは要るが、GPU は要らない。どちらもこのマシンには入っている。
    - 何も実行せず、e2e の対象にも使わないので、features の統合は問題にならない。
    - `cargo fmt --all --check` は feature で隠れたファイルも整形を検査するので、変えない。
- `scripts/check-gpu.sh` の中身: features の統合で testkit 入りの kokewm を e2e の対象にしないよう、3 回に分けて実行する。
  ```bash
  set -euo pipefail
  source scripts/test-features.sh
  lock_dir="$(git rev-parse --path-format=absolute --git-common-dir)/../target/locks"   # worktree からでも本体の target/locks
  mkdir -p "$lock_dir"
  common=(env -u WAYLAND_DISPLAY -u DISPLAY -u WAYLAND_SOCKET -u DBUS_SESSION_BUS_ADDRESS
          VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json
          TMPDIR="$PWD/target/tmp" KOKEWM_LOCK_DIR="$lock_dir")
  # 1) GPU テスト
  "${common[@]}" cargo nextest run --offline -p koke-gpu -p koke-render -p kokewm-core \
    --features "$GPU_TEST_FEATURES"
  # 2) e2e の対象: 製品の features だけで、別の target ディレクトリにビルドする
  CARGO_TARGET_DIR="$PWD/target/e2e-subject" cargo build --offline --locked -p kokewm
  # 3) e2e
  "${common[@]}" KOKEWM_E2E_BIN="$PWD/target/e2e-subject/debug/kokewm" \
    cargo nextest run --offline -p kokewm --features e2e
  ```
  - ホストの `WAYLAND_DISPLAY` とセッションバスを外して実行する。テストに不具合があっても、Wayfire に窓を開けず、デスクトップの D-Bus のサービスも起こさない。
  - 暗黙のレイヤ(MangoHud、Steam、NVIDIA など)も切る。
  - 重いテスト(1000 回の churn、4K の計測、P2 の遅延)は `#[ignore]` にし、`--run-ignored only` で、ユーザーの許可を得てから回す。
  - e2e のテストは、`KOKEWM_E2E_BIN` が未設定なら理由を表示して失敗する。`CARGO_BIN_EXE_kokewm` は使わない(統合された features でビルドされるため)。

## crate ごとの API

### koke-resource::retire(GPU 完了まで解放を遅らせる。純粋)

```rust
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GpuPoint(u64);                  // timeline semaphore の値
impl GpuPoint { pub const ZERO: Self; pub const fn new(v: u64) -> Self; pub const fn get(self) -> u64; pub fn next(self) -> Self /* overflow は panic */; }
/// 完了が分かっている最新の点。ブロックしない。
pub trait CompletionSource { fn completed(&self) -> GpuPoint; }
pub struct ManualCompletion;               // Cell で持つテスト用。new()、advance_to(p)(後退は panic)
pub struct Retirement<G>;                  // Vec<(GpuPoint, G)>。defer の順は点の順とは限らない
impl<G> Retirement<G> {
    pub fn new() -> Self;
    pub fn defer(&mut self, until: GpuPoint, item: G);
    /// completed 以下の項目を取り出す。呼び出し側はキューの借用を離してから破棄する(Drop が再び defer しても RefCell を二重に借りない)。
    /// 返す順序は約束しない(第 5 版。実装は defer の順を保つが API ではない。利用側は順序に依存しない)。
    #[must_use] pub fn take_completed(&mut self, completed: GpuPoint) -> Vec<G>;
    #[must_use] pub fn take_all(&mut self) -> Vec<G>;   // デバイスの破棄時だけ
    pub fn len(&self) -> usize; pub fn is_empty(&self) -> bool;
}
```

利用者は 2 つ:
- koke-gpu: GPU オブジェクト(一時的な wait semaphore を含む)の破棄を遅らせる。
- app: クライアントのバッファを、GPU が読み終わるまで保持する。

設計書 §5.3 の `collect` は、`take_completed` に名前を変える。

### koke-gpu(Vulkan デバイスを所有し、GPU オブジェクトがそれを使う全 submit より長生きすることを保証する)

**所有のモデル**
- `GpuDevice` は `Rc<DeviceShared>` を持つ。`!Send` で、Clone は安い。
- `DeviceShared`(非公開)の中身:
  - entry、instance、device、キュー、拡張のローダ
  - `RefCell<gpu_allocator::vulkan::Allocator>`
  - timeline semaphore と次の値
  - `RefCell<Retirement<Garbage>>`
  - submit スロットのプール
  - 共有のパイプラインレイアウトとサンプラ
  - Census、`Arc<Diagnostics>`
- 資源のハンドルは `Rc<..Inner>` で、`Rc<DeviceShared>` と `last_use: Cell<GpuPoint>` を持つ。
- ハンドルの Drop は、中身を生の `Garbage` に移して `retire.defer(last_use, ..)` に積むだけ。
  - `Garbage` は Vulkan に触れる Drop を持たない。
  - `Garbage` は台帳の `Tracked` を運ぶので、台帳の数は**本当に破棄したときに**減る。
  - 種類: Image、ForeignImage、Buffer、Pipeline、Semaphore(`wait_for` の一時的な semaphore を含む)、SubmitSlot。
- `vkDeviceWaitIdle` を呼んでよいのは、最後の `DeviceShared` の Drop だけ。そこで `take_all` → allocator のリーク報告 → device / instance の破棄の順に行う。

```rust
// device.rs
pub struct DrmNodeId { pub major: u32, pub minor: u32 }     // from_path(&Path) -> io::Result<Self>(st_rdev)、from_dev(u64)、as_dev() -> u64
pub enum Validation { Off, Core, CoreAndSync }              // 同期検証は VK_EXT_layer_settings で有効にする(環境変数ではない)
pub struct DeviceOptions { pub node: DrmNodeId, pub census: Census, pub validation: Validation, pub max_in_flight: NonZeroU32 /* submit スロット数。既定 4 */ }
pub struct DeviceInfo { pub name: String, pub driver: String, pub api_version: (u32, u32, u32), pub render_node: DrmNodeId, pub primary_node: Option<DrmNodeId> }
#[derive(Clone)] pub struct GpuDevice(/* Rc<DeviceShared> */);
impl GpuDevice {
    /// VK_EXT_physical_device_drm で primary / render のどちらかが node と一致する装置を開く。
    /// Vulkan 1.3(timelineSemaphore、synchronization2、dynamicRendering)と必須拡張 7 つを要求する:
    /// external_memory_fd、external_memory_dma_buf、image_drm_format_modifier、queue_family_foreign、
    /// external_semaphore_fd、push_descriptor、physical_device_drm。memory_budget は任意。
    /// さらに次を要求する(スパイクと wlroots render/vulkan/vulkan.c:505-531 と同じ):
    /// - vkGetPhysicalDeviceExternalSemaphoreProperties(SYNC_FD)が EXPORTABLE | IMPORTABLE(VUID-VkExportSemaphoreCreateInfo-handleTypes-01124)
    /// - カーネルが dma-buf の sync_file の ioctl を持つ(wlroots の dmabuf_check_sync_file_import_export と同じ検査)
    pub fn open(o: DeviceOptions) -> Result<Self, OpenError>;
    pub fn info(&self) -> &DeviceInfo;
    pub fn formats(&self) -> &FormatTable;
    pub fn diagnostics(&self) -> Arc<Diagnostics>;             // デバイスより長生きする(破棄時のメッセージも数える)
    pub fn completed(&self) -> Result<GpuPoint, GpuError>;     // vkGetSemaphoreCounterValue。ブロックしない
    pub fn last_submitted(&self) -> GpuPoint;
    pub fn completion_fence(&self) -> Option<SyncFile>;        // 最新の submit の sync_file の dup。app が calloop に登録する
                                                               // 第 6 版(GPU-8): last_submitted の fence が未完了のときだけ返し、台帳で数える。None は完了済み、
                                                               // fence がない(エクスポートの失敗)、dup の失敗。後の 2 つでは app がアイドルタイマで timeline をポーリングする
    pub fn census(&self) -> &Census;                           // 第 6 版: DeviceOptions の台帳(vk_smithay がキャッシュの項目を数える)
    pub fn max_render_size(&self) -> (u32, u32);               // 第 6 版(GPU-6): maxFramebuffer と maxViewportDimensions の小さい方。render はこれを超える描画先を OutOfBounds にする
    pub fn maintain(&self) -> Result<Maintained, GpuError>;    // 完了分の破棄と submit スロットの回収。fence の readable とアイドルタイマから呼ぶ
    pub fn memory_report(&self) -> MemoryReport;
    pub fn import_dmabuf(&self, d: &DmabufDesc<'_>, usage: ForeignUsage) -> Result<ForeignImage, ImportError>;
    pub fn create_image(&self, d: &ImageDesc) -> Result<Image, GpuError>;
    /// SPIR-V の interface を検査してから作る(spirv_iface)。契約違反は GpuError::Contract(InvalidShader)。
    /// 第 5 版: 検査するのは interface だけ。SPIR-V 全体の妥当性は ShaderCode の不変条件(from_validated_words の前提)。
    pub fn create_pipeline(&self, d: &PipelineDesc<'_>) -> Result<Pipeline, GpuError>;
    /// 第 5 版: rects を src(stride バイトの行)から新しい staging のメモリにすぐ memcpy し、src をすぐ離せるようにする。
    /// GPU の copy は後の Submission が record_upload で記録する。矩形がすべて空なら None。
    /// 別のデバイスの Image(WrongDevice)、upload_dst の用途の不足、範囲外は Err。
    pub fn stage_upload(&self, dst: &Image, rects: &[PxRect], src: &[u8], stride: u32) -> Result<Option<StagedUpload>, GpuError>;
    /// まず timeline の値が完了したスロットをブロックせずに回収し、それでも空きがなければ GpuError::Busy。
    /// 第 5 版: 別の Submission を記録中のときも Busy(記録は 1 つずつ)。
    pub fn begin_submission(&self) -> Result<Submission<'_>, GpuError>;
}
impl CompletionSource for GpuDevice {}   // デバイスロスト後は last_submitted()
pub struct Maintained { pub destroyed: usize, pub pending: usize }
pub(crate) struct DeviceFacts { /* 拡張名、機能、DRM ノード、SYNC_FD の semaphore の外部機能、カーネルの sync_file の ioctl */ }
pub(crate) fn check_requirements(f: &DeviceFacts) -> Result<(), Vec<&'static str>>;   // 純粋。GPU なしで単体テストする

// diagnostics.rs
pub struct Diagnostics;                    // Arc 共有。コールバックは任意のスレッドから呼ばれ、panic しない(原子カウンタ + try_lock)
impl Diagnostics { pub fn error_count(&self) -> u64 /* kind=Validation、severity >= Warning、許可リストを除く */; pub fn messages(&self) -> Vec<ValidationMessage>; }
pub struct ValidationMessage { pub severity: Severity, pub id_name: String, pub text: String }
pub(crate) const VALIDATION_ALLOWLIST: &[Allowed] = &[];   // { id_name, reason, link }。追加はコードレビューで理由を確かめる
// instance の pNext に DebugUtilsMessengerCreateInfoEXT(instance の生成・破棄時のメッセージも拾う)と LayerSettingsCreateInfoEXT
// (validate_sync、syncval_submit_time_validation、syncval_shader_accesses_heuristic、enable_message_limit=false、debug_action=CALLBACK)を付ける。
// syncval_shader_accesses_heuristic は第 5 版で足した: validation layers 1.4.357 の既定では、同期検証がシェーダのメモリアクセスを見ず、
// G0 の copy → sample の自己検査(sync_validation_catches_missing_barrier)が危険を見つけない。

// format.rs(自前の newtype。drm-fourcc に依存しない。変換は kokewm-core の vk_smithay::formats だけで行う)
pub struct Fourcc(pub u32);                // 定数 XRGB8888、ARGB8888、XBGR8888、ABGR8888(fourcc と VkFormat の表は wlroots pixel_format.c(MIT)から移植し、出典を書く)
pub struct Modifier(pub u64);              // 定数 LINEAR、INVALID
pub struct ModifierInfo { pub modifier: Modifier, pub planes: u32, pub max_extent: (u32, u32) }
pub struct FormatTable;
impl FormatTable {
    pub fn render_modifiers(&self, f: Fourcc) -> &[ModifierInfo];   // COLOR_ATTACHMENT + BLEND、かつ dmabuf の import 照会が成功したもの
    pub fn sample_modifiers(&self, f: Fourcc) -> &[ModifierInfo];
    pub fn is_opaque(f: Fourcc) -> bool;                             // X 形式
}

// dmabuf.rs
pub struct DmabufPlane<'a> { pub fd: BorrowedFd<'a>, pub offset: u32, pub stride: u32 }
pub struct DmabufDesc<'a> { pub width: u32, pub height: u32, pub format: Fourcc, pub modifier: Modifier, pub planes: &'a [DmabufPlane<'a>] }
pub enum ForeignUsage { RenderTarget, Sampled }
#[derive(Clone)] pub struct ForeignImage(/* Rc */);
// 中身: DRM_FORMAT_MODIFIER tiling、プレーンの明示的なレイアウト、fd を dup した dedicated memory、sync 用に dup した fd 1 つ。
// M1a は単一の BO の dmabuf だけを import する。
// - 全プレーンの fd を fstat し、(st_dev, st_ino) が同じでなければ ImportError::PlaneLayout にする。
// - VK_IMAGE_CREATE_DISJOINT_BIT は使わない。M1a の形式には要らない。ANV は aux 付きの修飾子に DISJOINT を広告しない
//   (run2.log:9-14、target/scratch-anv_image.c)。
// - 複数の BO は後に回す。そのときは wlroots render/vulkan/texture.c:551-556 の DISJOINT の検査と、
//   inode ごとの wait semaphore(renderer.c:1003-1011)を移す。
// import の照会(形式表)は、import で実際に使う usage と同じフラグで行う(外部の描画先の copy_to_host には TRANSFER_SRC が要る)。
//   externalMemoryFeatures の IMPORTABLE も確かめる。
// memoryTypeIndex は vkGetMemoryFdPropertiesKHR と画像の要件の共通部分から選ぶ。allocationSize は画像の要件の大きさにし、
//   小さすぎる dmabuf を ANV の BO の大きさの検査で拒否させる(スパイク main.rs:455-475、wlroots texture.c:628-676)。
// view は用途ごとに作る: RenderTarget は恒等 swizzle(VUID-VkRenderingInfo-colorAttachmentCount-09479)。
// Sampled で X 形式なら α を ONE にする swizzle。X 形式の描画先には encode が α = 1 を書く。
impl ForeignImage { pub fn size(&self) -> (u32, u32); pub fn format(&self) -> Fourcc; pub fn modifier(&self) -> Modifier; }
pub(crate) mod sync {                     // 唯一の ioctl。1 回の import につき単一の BO の fd に 1 回で、マージしない(SYNC_IOC_MERGE は使わない)
    pub(crate) fn export_sync_file(fd: BorrowedFd<'_>, access: Access) -> Result<SyncFile, SyncError>;
    pub(crate) fn import_sync_file(fd: BorrowedFd<'_>, access: Access, f: &SyncFile) -> Result<(), SyncError>;
}
// 第 7 版(CP3 の診断): 公開の問い合わせを足した。EXPORT_SYNC_FILE(READ) と 0 の poll。dma-buf でない fd は ioctl なしで NotDmabuf
pub fn write_fence_pending(dmabuf: BorrowedFd<'_>) -> Result<bool, SyncError>;
pub enum Access { Read, Write }

// image.rs(内部のメモリ。gpu-allocator で確保する。VkMemoryDedicatedRequirements の requiresDedicatedAllocation か
// prefersDedicatedAllocation なら DedicatedImage(VUID-vkBindImageMemory-image-01445)。大きさの閾値では決めない)
pub enum ImageFormat { Rgba16Float, Bgra8Unorm, Rgba8Unorm }
pub struct ImageUsage { pub sampled: bool, pub render_target: bool, pub upload_dst: bool, pub copy_src: bool }
pub struct ImageDesc { pub width: u32, pub height: u32, pub format: ImageFormat, pub usage: ImageUsage, pub opaque: bool /* サンプル用 view の α を ONE にする */, pub category: MemoryCategory }
#[derive(Clone)] pub struct Image(/* Rc。現在のレイアウトを Cell で持つ(キューは 1 本で、submit の順に遷移する)。Cell に書くのは submit の成功後だけ */);

// memory.rs(台帳のキーは利用側 = koke-gpu が定義する。ADR-005)
pub enum MemoryCategory { ImportedDmabuf, ForeignTarget, ShmTexture, SceneBuffer, Staging, Readback }   // 残りのカテゴリは使うマイルストーンで足す
pub mod census_keys { /* gpu.image.imported_dmabuf、gpu.image.foreign_target、gpu.image.shm、gpu.image.scene、gpu.buffer.staging、
                        gpu.buffer.readback(件数とバイト数)、gpu.pipeline、gpu.retire_pending、gpu.submit_in_flight、fd.sync_file(件数) */ }
pub struct HeapBudget { pub size: u64, pub budget: u64, pub usage: u64, pub device_local: bool }
pub struct MemoryReport { pub by_category: Vec<(MemoryCategory, u64 /*件数*/, u64 /*バイト*/)>, pub allocator_allocated: u64, pub allocator_reserved: u64, pub heaps: Vec<HeapBudget> }

// sync.rs
pub struct SyncFile(OwnedFd);              // Linux の sync_file
impl SyncFile { pub fn from_fd(fd: OwnedFd) -> Self; pub fn try_clone(&self) -> io::Result<Self>; pub fn is_signaled(&self) -> bool /* poll、タイムアウト 0 */; pub fn as_fd(&self) -> BorrowedFd<'_>; pub fn into_fd(self) -> OwnedFd; }
// 第 6 版: pub fn try_from_fd(fd: OwnedFd) -> Result<Self, SyncError>(GPU-4。SYNC_IOC_FILE_INFO が受け付ける fd だけ)。from_fd は検査しない。
// koke-gpu が渡す SyncFile(try_export、completion_fence)とその try_clone は台帳の fd.sync_file で数え、into_fd で数えなくなる(GPU-8)。
/// 1 回の submit の完了。Send + Sync で、デバイスへの参照を持たない。submit ごとにスロットの binary semaphore から 1 回だけエクスポートする。
#[derive(Clone, Debug)] pub struct RenderFence { /* point: GpuPoint, file: Option<Arc<SyncFile>>。None はドライバが -1(既に完了)を返した場合 */ }
impl RenderFence {
    pub fn point(&self) -> GpuPoint;
    pub fn export(&self) -> Option<OwnedFd>;  // dup。None = 既に完了
                                              // 第 6 版(GPU-8): 数えない素の fd。ブロックしない。None は完了済み、または未完了のまま dup に失敗(ログ)
    pub fn try_export(&self) -> io::Result<Option<SyncFile>>;   // 第 6 版(GPU-8): 数える dup。Ok(None) は完了済み、dup の失敗は Err
    pub fn is_signaled(&self) -> bool;
    pub fn wait_blocking(&self, timeout: Duration) -> Result<bool, SyncError>;   // テストとメインスレッド以外だけ
}

// barrier.rs(純粋。記録するバリアを決める。GPU なしで単体テストする)
pub(crate) enum Contents { Preserve, Discard }
pub(crate) enum AcquireUse { ColorAttachment, Sampled, CopySrc }
pub(crate) struct ForeignAcquire { pub contents: Contents, pub usage: AcquireUse }
pub(crate) struct BarrierDesc { /* src/dst の stage と access、old/new layout、src/dst のキューファミリ */ }
pub(crate) fn acquire_foreign(a: ForeignAcquire) -> BarrierDesc;   // src の stage と access は NONE(仕様が無視する。下の「submit の規則」)
pub(crate) fn release_foreign(usage: AcquireUse) -> BarrierDesc;   // dst の stage と access は NONE(同上)
// 第 5 版: AcquireUse は ImageUse { ColorAttachment, Sampled, CopySrc, CopyDst } になり、ローカルの遷移(transition)も同じ計画器で決める。
// acquire_foreign / release_foreign はキューファミリを引数に取る。

// submit_plan.rs(純粋): 1 回の submit の記述。semaphore の stage と、成功したときに資源へ書く状態。GPU なしで単体テストする
pub(crate) struct PendingState;            // 記録中に集めた (資源, 新しいレイアウト) と (資源, last_use)。submit の成功後にだけ資源に書き、失敗と Drop では捨てる
pub(crate) struct SubmitDesc { pub wait_stages: Vec<Stage>, pub signal_stages: Vec<Stage> /* timeline とエクスポート用の binary */, pub on_success: PendingState }
pub(crate) fn describe(waits: usize, point: GpuPoint, pending: PendingState) -> SubmitDesc;   // wait と signal の stage は常に ALL_COMMANDS
// 第 5 版: ResourceState(確定したレイアウトと last_use)と PendingState の touch / set_usage / usage もここに置く。
// SubmitDesc は point と succeeded()(VK_SUCCESS の後に保留を適用する)を持つ。

// spirv_iface.rs(純粋)
pub(crate) enum ShaderStage { Vertex, Fragment }
pub(crate) struct ShaderInterface { pub push_bytes: u32, pub samples_binding0: bool }
pub(crate) fn check(words: &[u32], stage: ShaderStage) -> Result<ShaderInterface, ShaderContractError>;
pub(crate) fn check_pair(vertex: &[u32], fragment: &[u32]) -> Result<(), ShaderContractError>;   // 段の間の interface の一致

// submit.rs: Submission 1 つにつき、コマンドバッファ 1 本と vkQueueSubmit2 1 回
pub struct PxRect { pub x: i32, pub y: i32, pub width: u32, pub height: u32 }
pub enum Target<'a> { Image(&'a Image), Foreign(&'a ForeignImage) }
pub enum Input<'a> { Image(&'a Image), Foreign(&'a ForeignImage) }
pub enum Load { Clear([f32; 4]), Preserve, Discard }
pub enum Filter { Nearest, Linear }
impl<'d> Submission<'d> {
    pub fn wait_for(&mut self, f: SyncFile);                                  // TEMPORARY で import した SYNC_FD の semaphore(VUID-VkImportSemaphoreFdInfoKHR-handleType-07307)。stage は ALL_COMMANDS。semaphore はこの submit の点で retire する
                                                                              // 第 5 版: ブロックしない。import に失敗したら誤りを覚え、submit() が submit せずにそれを返す
    pub fn upload(&mut self, dst: &Image, rects: &[PxRect], src: &[u8], stride: u32) -> Result<(), GpuError>;   // staging への memcpy と copy。最初の render の後、用途の不足、範囲外は Err(「公開 API の制約」)
                                                                              // 第 5 版: GpuDevice::stage_upload と record_upload の合成
    /// 第 5 版: stage_upload で用意した copy を記録する。最初の render の前だけ(UploadAfterPass)。別のデバイスで用意したものは WrongDevice。
    /// Err のとき staging のメモリは解放される。
    pub fn record_upload(&mut self, staged: StagedUpload) -> Result<(), GpuError>;
    /// 描画先が inputs にある、area が空・負・はみ出し、用途の不足は Err
    /// 第 5 版: viewport は常に描画先の全体。area は描画の範囲と最初の scissor を限るだけ(koke-render の plan はこれを前提にし、
    /// GPU テスト quads_are_placed_in_whole_target_coordinates_in_a_partial_pass が固定する)
    pub fn render<'s>(&'s mut self, target: Target<'s>, load: Load, area: PxRect, inputs: &[Input<'s>]) -> Result<RenderPass<'s>, GpuError>;
    /// テスト用(M3 のキャプチャで再利用)。copy の後に TRANSFER_WRITE → HOST / HOST_READ のバッファのバリアを記録する
    /// (semaphore や fence だけでは、デバイスの書き込みはホストに見えない。同期検証はホストのアクセスを見ない)。
    /// 読み戻しのバッファは GpuToCpu のメモリ(HOST_CACHED を優先)から確保する。
    /// 第 5 版: Input::Foreign は最初の読みの前に EXPORT_SYNC_FILE(READ)(書き手)を待つ。1 回の submit の中で画像とアクセスごとに 1 回(WRITE の待ちは READ を兼ねる)
    pub fn copy_to_host(&mut self, src: Input<'_>, rect: PxRect) -> Result<HostReadback, GpuError>;
    /// Drop(submit しない)と失敗では、保留リストを捨てて資源の状態を変えない
    pub fn submit(self) -> Result<RenderFence, SubmitError>;
}
impl RenderPass<'_> {                      // Drop で vkCmdEndRendering。第 5 版: leak(forget)されても、次の render / copy_to_host / submit が先に pass を閉じる
    pub fn scissor(&mut self, r: PxRect);  // area に切り詰める。交わりが空なら次の draw は何も描かない
    /// push descriptor。push がパイプラインの宣言より長い、宣言していない入力、サンプラを使うのにテクスチャがない、
    /// テクスチャの添字が範囲外、パイプラインの形式と描画先の形式の不一致、は Err
    pub fn draw(&mut self, p: &Pipeline, push: &[u8], texture: Option<(usize /* inputs の添字 */, Filter)>) -> Result<(), GpuError>;
}
/// 第 5 版: staging に写した画素。Image のデバイスの Submission::record_upload を待つ。記録せずに Drop すると staging のメモリを解放する
pub struct StagedUpload;
pub struct HostReadback; impl HostReadback { pub fn bytes(&self) -> Option<&[u8]> /* fence の完了前は None。メモリが非コヒーレントなら invalidate してから返す */; pub fn stride(&self) -> u32; }

// pipeline.rs: 共有レイアウトは set 0(PUSH_DESCRIPTOR、binding 0 = COMBINED_IMAGE_SAMPLER)+ 128 B の push constants
pub enum Blend { Replace, PremultipliedOver }
pub enum Geometry { Quad, FullscreenTriangle }
/// 第 5 版: Vulkan 1.3 として妥当な SPIR-V。妥当性は型の不変条件で、interface は create_pipeline がもう一度検査する(ADR-014 決定 3)
#[derive(Copy, Clone)] pub struct ShaderCode<'a>(&'a [u32]);
impl<'a> ShaderCode<'a> {
    /// # Safety: spirv-val --target-env vulkan1.3 が words を受け付けること(VUID-VkShaderModuleCreateInfo-pCode-08737)。公開 API の唯一の unsafe fn
    pub const unsafe fn from_validated_words(words: &'a [u32]) -> Self;
    pub fn words(&self) -> &'a [u32];
}
pub struct PipelineDesc<'a> { pub vertex: ShaderCode<'a>, pub fragment: ShaderCode<'a>, pub target: ImageFormat, pub blend: Blend, pub geometry: Geometry }   // 第 5 版: &[u32] から ShaderCode に
#[derive(Clone)] pub struct Pipeline(/* Rc。ShaderInterface を持つ */);

// error.rs(thiserror。std::io::Error 以外の外部の型は出さない)
pub enum OpenError { NoLoader(String), ValidationUnavailable, NoSuitableDevice { node: DrmNodeId, reasons: Vec<Unsuitable> }, Vulkan { op: &'static str, code: i32 } }
pub enum GpuError { OutOfMemory { category: MemoryCategory }, DeviceLost, Busy, Contract(ContractError), Vulkan { op: &'static str, code: i32 } }
pub enum ContractError { InvalidShader(ShaderContractError), PushConstantsTooLarge { max: u32, got: usize }, UndeclaredTexture, MissingTexture, UploadAfterPass,
                         TargetIsInput, OutOfBounds { what: &'static str }, FormatMismatch, MissingUsage { needed: &'static str },
                         WrongDevice /* 第 5 版: 記録する資源が Submission の GpuDevice のものでない */,
                         AliasedImport /* 第 6 版(GPU-5): 1 submit で、ある import で書いた BO を別の import から使う */ }
// 第 6 版: TargetIsInput は同じ BO の別の import にも当てはまる(GPU-5)。wait_for に渡した sync_file でない fd は
// GpuError::Vulkan { op: "SYNC_IOC_FILE_INFO", code: VK_ERROR_INVALID_EXTERNAL_HANDLE }(GPU-4。GpuError は凍結)
pub enum ImportError { UnsupportedModifier { format: Fourcc, modifier: Modifier }, PlaneCount { expected: u32, got: u32 },
                       PlaneLayout /* プレーンの fd が別の BO(M1a は単一の BO だけ) */, TooLarge, Gpu(#[from] GpuError),
                       NotDmabuf /* 第 6 版(GPU-4): プレーンの fd が dma-buf でない */, BufferTooSmall { size: u64, needed: u64 } /* 第 6 版(GPU-4) */ }
pub enum SyncError { Ioctl(io::Error), Poll(io::Error) }   // 第 7 版: NotDmabuf(write_fence_pending に dma-buf でない fd)
pub enum SubmitError { DeviceLost, FenceExport(GpuError), FenceAttach(SyncError), Gpu(#[from] GpuError) }   // FenceExport / FenceAttach: 作業はキューに入っているが、そのフレームは提示しない
```

**submit の規則**(wlroots の `render/vulkan/pass.c:328-365, 452-485, 546-590` と `renderer.c:971-1062` と同じ形)

外部の描画先(`Target::Foreign`)の扱い:
- load の種類に関わらず、描く前に `export_sync_file(Write)` の fence を wait semaphore にする。まだ完了していないときだけ行う。
  - これは設計書 §3.2 (b') の実装である。ホストの GL は、`wl_buffer.release` の後も読んでいることがある。
  - DRM のスキャンアウトバッファでは、この fence は通常すでに完了しているので、コストは ioctl 1 回と poll 1 回で済む。
- **semaphore の stage は、wait も signal もすべて ALL_COMMANDS にする。**
  - FOREIGN との取得と解放(キューファミリの所有権の移動)は、定まった段で起きない。そのため、これを待つ stage、またはこの後に signal する stage として正しいのは ALL_COMMANDS だけである(`target/scratch-spec/sync.adoc:8201-8213` の NOTE)。M1a は maintenance8(`..._OWNERSHIP_TRANSFER_USE_ALL_STAGES_BIT_KHR`)を使わない。
  - wait: 取得のレイアウト遷移(CCS では aux の状態を書き換えうる)は、解放の後、取得の前に起きる(`sync.adoc:8229-8230`)。wait との順序は、semaphore の wait の stage が ALL_COMMANDS であることで決まる。
  - signal: timeline の N と、エクスポート用の binary semaphore の signal を、どちらも ALL_COMMANDS にする。これで、`submit()` の手順 1 の FOREIGN への解放が、ホストや KMS が待つ fence の内側に入る。ANV がその解放の中で行う CCS の partial / full resolve も同じである(`target/scratch-review-vulkan/genX_cmd_buffer.c` の `transition_color_buffer`)。
  - COLOR_ATTACHMENT_OUTPUT のような狭い stage にすると、解放と resolve が fence の外に出て、ホストや KMS が resolve の前に読みうる。
- **FOREIGN からの取得バリアの `srcStageMask` と `srcAccessMask` は NONE にする。**
  - 仕様は、この 2 つを無視する(`sync.adoc:8182-8189`)。
  - FOREIGN への解放バリアの `dstStageMask` と `dstAccessMask` も無視されるので(`:8130-8138`)、NONE にする。
  - スパイクの取得バリアも NONE で(`target/scratch-m1a-vkcore-r2/src/main.rs:796-803`)、wait と signal は ALL_COMMANDS だった(`:579-586`)。第 3 版で「スパイクの NONE は欠陥」と書いたのは誤りだった。
- 同期検証は FOREIGN の共有を見ないので、この規則は純粋な `submit_plan` と `barrier` の単体テストで固定する。
- `Load::Preserve` のときは、`QUEUE_FAMILY_FOREIGN_EXT` から oldLayout `GENERAL` で取得する。`Discard` / `Clear` のときは `UNDEFINED` で取得する。
  - `UNDEFINED` は中身を捨てるので、buffer age による部分描画では使ってはならない。
  - 第 5 版: `UNDEFINED` にするのは、area が描画先の全面のときだけ(内部の Image の遷移も同じ)。一部の area の `Discard` / `Clear` は中身を保つ(`GENERAL` か直前のレイアウト)。`UNDEFINED` は area の外の画素も壊すため。
  - CCS でも `GENERAL` で外側が保たれることは、同じデバイスの読み戻しでは確認済み(`run2.log` の「frame 2: 0 mismatched px」)。独立した読み手での確認は S1 で行う。

`submit()` の処理:
1. 触れた外部画像をすべて FOREIGN(`GENERAL`)に返す。
2. `vkQueueSubmit2` を 1 回呼ぶ。wait はすべて ALL_COMMANDS。timeline の N と、スロットのエクスポート可能な binary semaphore を、どちらも ALL_COMMANDS で signal する。
3. VK_SUCCESS なら、保留リストを資源に書く(内部の Image のレイアウト、使った資源と一時的な wait semaphore の `last_use`)。失敗なら保留リストを捨てる(「公開 API の制約」)。
4. sync_file を 1 回だけエクスポートする。
   - コピー転送の handle へのエクスポートは、元の semaphore に対して wait 操作と同じ副作用を持つ(Vulkan-Docs `chapters/synchronization.adoc`「exporting a semaphore payload to a handle with copy transference has the same side effects on the source semaphore's payload as executing a semaphore wait operation」)。
   - エクスポートには、submit 済みの signal 操作が必要である(`VUID-VkSemaphoreGetFdInfoKHR-handleType-03254`)。
   - したがって、1 回の signal につきエクスポートは 1 回だけにする。
   - エクスポートに失敗したときの扱い:
     - スロットの binary semaphore は、signal されたまま待つ者がいない状態になる。そのまま再利用すると、`VUID-vkQueueSubmit2-semaphore-03868`(signal する binary semaphore は unsignaled でなければならない)に反する。
     - そこで、その semaphore をスロットの点で retire し、スロットには新しい semaphore を作る。
     - `SubmitError::FenceExport` を返し、そのフレームは提示しない。
5. 外部の描画先に `import_sync_file(Write)` を、サンプルした外部入力に `import_sync_file(Read)` を行う(第 5 版: `copy_to_host` で読んだ外部画像にも Read を付ける)。
   - 描画先への Write が失敗したら `SubmitError::FenceAttach` にし、FenceExport と同じくそのフレームは提示しない。
   - 入力への Read が失敗しても、警告のログだけにする。クライアントのバッファは点の完了まで保持するので(「クライアントのバッファを GPU 完了まで保持する」)、害がない。

submit スロットの binary semaphore は、timeline の完了後にだけ再利用する。

第 6 版(GPU-3 / 5): submit の中で外部画像を最初に使うとき、その BO の最後の使用(どの import からでも)が未完了なら、自分の timeline をその点で ALL_COMMANDS で待つ(`OwnWait`。1 回の submit で最大の点 1 つ)。BO の全 import は `last_use` を共有し、画像のレイアウトは import ごとに持つ。読むだけの import は 1 submit に複数あってよく、書いた BO を別の import から使うと `AliasedImport`。

**テスト支援**(`testing` feature、`pub mod testing`)

```rust
pub struct GpuTestEnv;                     // GpuSlot は最後のフィールドに置く(フィールドは宣言順に drop されるので、デバイスとインスタンスの破棄の後に枠を返す)
impl GpuTestEnv {
    /// 最初に GpuSlot を取る(機械全体で GPU テストは 2 つまで。KOKEWM_LOCK_DIR が未設定なら panic)。
    /// KOKE_GPU_NODE(既定 /dev/dri/renderD128)、CoreAndSync、テスト専用の Census。装置がなければ理由を付けて panic
    pub fn new(test: &str) -> Self;
    pub fn device(&self) -> &GpuDevice;
    pub fn census(&self) -> &Census;
    /// GBM(renderD128)で修飾子を指定して確保する。確保フラグは RENDERING と SCANOUT | RENDERING(TTY と同じ)を選べる。
    /// LINEAR は RENDERING + [LINEAR] で確保する(LINEAR フラグ + 修飾子のリストは EINVAL: run1.log)
    pub fn buffers(&self) -> &TestBuffers;
    /// 独立した VkInstance / VkDevice。読み手として: dmabuf を import し、EXPORT_SYNC_FILE(READ) を待って読み戻す。任意で上限付きの重いパスを前に置く。
    /// 書き手として(クライアントの役): produce_fast_cleared(desc, color, draw_rect) -> SyncFile。FOREIGN から UNDEFINED で取得し、
    /// 全面の loadOp CLEAR と小さな不透明の矩形を描き、FOREIGN(GENERAL)に返し、SYNC_FD を IMPORT_SYNC_FILE(WRITE) で付ける
    /// 第 5 版: SecondDevice は koke-gpu 自身の safe API と自分の GpuDevice で作る(testing は unsafe を持てない)。重いパスは
    /// 上限付きのフラグメントシェーダ(shaders/glsl/heavy.frag)。TestBuffer は planes() と desc(&planes) に分けた(「段階 1 の実装で確定したこと」)
    pub fn second_device(&self) -> SecondDevice;
    pub fn settle(&mut self);                 // 最新の fence を待ち、retire が空になるまで maintain する(テストは待ってよい)
    pub fn baseline(&mut self) -> GpuBaseline; // settle + 台帳 + FdHistogram(sync_file / dmabuf / memfd)。gpu-allocator は空のブロックを 1 つ残すので、暖機の後に取る(run2.log)
    pub fn assert_back_to(&mut self, b: &GpuBaseline);
    pub fn artifact_dir(&self) -> PathBuf;    // target/gpu-artifacts/<test>/
    pub fn finish(self);                      // デバイスを破棄し、破棄時のメッセージ(VUID-vkDestroyDevice-device-05137 など)も含めて validation 0 件を assert する
}
/// 機械全体の GPU の枠(「機械全体の GPU と e2e の上限」)。Drop でロックを外す。統合担当が段階 0 で書く(`testing/slot.rs`)
pub struct GpuSlot;
impl GpuSlot {
    pub fn acquire() -> Self;                 // KOKEWM_LOCK_DIR から。未設定なら panic
    pub fn acquire_in(dir: &Path, wait: Duration) -> Result<Self, io::Error>;   // 中身。自プロセスの環境を変えずにテストできるように分ける
}
/// create_pipeline と同じ SPIR-V の契約検査(spirv_iface に委ねる)。他の crate が、同梱するシェーダをデバイスなしでテストするためのもの。
/// 統合担当が段階 0 で確定する(`testing/shader.rs`)
pub enum ShaderStage { Vertex, Fragment }
pub fn check_shader(words: &[u32], stage: ShaderStage) -> Result<(), ShaderContractError>;
pub fn check_shader_pair(vertex: &[u32], fragment: &[u32]) -> Result<(), ShaderContractError>;
/// 第 5 版: koke-gpu のコミットしたテスト用 SPIR-V(shaders/spv。shaders/compile.sh が spirv-val を通す)を、そのディレクトリからの相対パス
/// (例: quad.vert.spv、contract/set1.frag.spv)で ShaderCode として返す。ない名前は panic
pub fn committed_shader(name: &str) -> ShaderCode<'static>;
```

### koke-render(1 出力のための合成操作の列を、GPU の作業に変換する)

**座標と色の約束**
- シーンは `Framebuffer` の向き(スキャンアウトやホストのバッファの向き)に置く。
  - 出力の transform はアダプタが DrawOp ごとに 1 回だけ適用するので、encode パスは 1:1 の texelFetch になる。
  - `SceneHistory` は描画範囲を受け取らないので(下の `begin`)、座標空間の食い違いは起きない。
- ブレンド空間は ADR-004 草案に従う。M1a の encode は、NaN を 0 にして [0, 1] に clamp するだけ。

```rust
pub mod ops {                              // 純粋な公開型。GPU の FrameRecorder、CPU の RefFrame、アダプタの変換関数が共有する
    pub struct Premultiplied(pub [f32; 4]);
    pub enum Filter { Nearest, Linear }
    pub struct TextureDraw { pub src: Rect<f64, Buffer>, pub dst: Rect<i32, Framebuffer>, pub uv_transform: Transform /* buffer transform・出力 transform を合成したもの */, pub y_invert: bool, pub alpha: f32, pub filter: Filter }
    pub enum DrawOp<T> {
        Clear { color: Premultiplied, at: Vec<Rect<i32, Framebuffer>> },                       // ブレンドなし
        Solid { dst: Rect<i32, Framebuffer>, damage: Vec<Rect<i32, Framebuffer>>, color: Premultiplied },   // premultiplied over
        Texture { tex: T, draw: TextureDraw, damage: Vec<Rect<i32, Framebuffer>>, blend: bool },
    }
}
pub struct Renderer;                       // GpuDevice、起動時に作る全パイプライン(clear = Replace、solid、texture、encode × 描画先の形式)、保留中のアップロード
impl Renderer {
    pub fn new(gpu: &GpuDevice) -> Result<Self, RenderError>;
    pub fn gpu(&self) -> &GpuDevice;
    pub fn create_scene(&self, size: Size<i32, Framebuffer>) -> Result<SceneBuffer, RenderError>;   // Rgba16Float、SceneBuffer カテゴリ
    pub fn import_target(&self, d: &DmabufDesc<'_>) -> Result<RenderTarget, RenderError>;           // ForeignUsage::RenderTarget
    pub fn import_texture(&self, d: &DmabufDesc<'_>) -> Result<Texture, RenderError>;               // ForeignUsage::Sampled
    pub fn texture_from_pixels(&mut self, f: ShmFormat, size: Size<i32, Buffer>, stride: u32, bytes: &[u8]) -> Result<Texture, RenderError>; // すぐ staging に memcpy し、GPU の copy は次の submit の先頭に記録する
    pub fn update_texture(&mut self, t: &Texture, damage: &[Rect<i32, Buffer>], stride: u32, bytes: &[u8]) -> Result<(), RenderError>;
    pub fn frame<'a>(&'a mut self, scene: &'a mut SceneBuffer, target: &'a RenderTarget) -> FrameRecorder<'a>;
    pub fn flush_uploads(&mut self) -> Result<Option<RenderFence>, RenderError>;   // フレームが続かないとき(アイドル時)に使う
}
// 第 5 版: 保留中のアップロードは PendingUploads(Vec<StagedUpload>)。texture_from_pixels / update_texture が GpuDevice::stage_upload で埋め、
// そのフレームの Submission に、最初の render の前に record_upload で流し込む(フレームがなければ flush_uploads で)。
pub struct SceneBuffer;  impl SceneBuffer { pub fn size(&self) -> Size<i32, Framebuffer>; }
pub struct RenderTarget; impl RenderTarget { pub fn size(&self) -> Size<i32, Framebuffer>; pub fn format(&self) -> Fourcc; }
#[derive(Clone)] pub struct Texture;       // Image か ForeignImage。size() / opaque()
pub enum ShmFormat { Argb8888, Xrgb8888, Abgr8888, Xbgr8888 }
pub enum EncodeDamage { Full, Partial(Vec<Rect<i32, Framebuffer>>) }   // Full は Load::Discard、Partial は Load::Preserve + scissor
pub struct FrameRecorder<'a>;              // データを記録するだけ。finish せずに Drop すると GPU には何も記録しない
impl FrameRecorder<'_> {
    pub fn record(&mut self, op: ops::DrawOp<Texture>);
    pub fn wait_for(&mut self, f: SyncFile);
    /// 計画 → Submission 1 つ: アップロード、シーンのパス(LOAD + ダメージへの scissor)、シーンを SHADER_READ へ、encode のパス、解放、submit 1 回
    pub fn finish(self, encode: EncodeDamage) -> Result<RenderFence, RenderError>;
}
pub enum RenderError { Gpu(#[from] GpuError), Import(#[from] ImportError), Submit(#[from] SubmitError), EmptyTarget }
// 第 6 版: 署名は変えていない。Texture は Rc のハンドル(複製は同じテクスチャで、パスの入力は同一性で重複を除く)。finish はシーンと描画先の
// 大きさが違えば Gpu(Contract(OutOfBounds))。submit が SubmitError::Gpu で失敗しても保留中のアップロードは残り、次の submit で記録し直す
// (CP2 のレビューで直した。「段階 2 の実装で確定したこと」の koke-render)。

pub mod history { /* 既存に加える: */
    pub enum SceneContents { Known, Unknown }
    impl SceneHistory { pub fn begin(&mut self) -> (FrameTicket, SceneContents); }   // begin_frame はこれを使って実装する
}
pub(crate) mod plan {                      // 純粋。テクスチャは型パラメータで、テストでは u32
    /// 第 5 版: target_opaque(描画先の形式の FormatTable::is_opaque)と texture_size(push の正規化に使う)を足した。
    /// FramePlan はシーンと encode のパスだけ(アップロードは含まない)。フレームモデルの約束は「段階 1 の実装で確定したこと」
    pub(crate) fn plan<T>(ops: &[ops::DrawOp<T>], scene: Size<i32, Framebuffer>, encode: &EncodeDamage,
        target_opaque: bool, texture_size: impl Fn(&T) -> Size<i32, Buffer>) -> FramePlan;
}
#[cfg(any(test, feature = "testing"))]
pub mod reference {                        // 純粋な CPU リファレンス(f64、最近傍、画素に揃った描画)と画像の比較。他の crate のテストも使う
    pub struct RefFrame;                   // record(DrawOp<RefTexture>)、finish(encode, previous: Option<&Image8>) -> Image8
    pub struct RefTexture;                 // RGBA8 の画素と Fourcc
    pub struct Image8 { pub width: u32, pub height: u32, pub stride: u32, pub format: Fourcc, pub bytes: Vec<u8> }
    pub enum Tolerance { Exact, PlusMinus1 { max_off_by_one_fraction: f32 }, Filtered { max: u8, mean: f32 } }
    pub fn compare(expected: &Image8, actual: &Image8, tol: Tolerance) -> Result<(), ImageDiff>;
    pub fn write_ppm(path: &Path, img: &Image8) -> io::Result<()>;   // 失敗したときの expected / actual / diff 出力(PNG の依存は足さない)
}
```

**シェーダ**
- GLSL を `crates/koke-render/shaders/{quad.vert, fullscreen.vert, solid.frag, texture.frag, encode.frag}` に置く。
- SPIR-V は `shaders/spv/*.spv` にコミットし、`scripts/compile-shaders.sh` で作る。glslc 2026.3 の出力はバイト単位で決定的なことを確認済み。
  - 第 5 版: `scripts/compile-shaders.sh [OUT_DIR]` は、コンパイルした各モジュールに `spirv-val --target-env vulkan1.3` も通す(`ShaderCode::from_validated_words` の前提。ADR-014 決定 1 と 3)。
- 読み込みには `ash::util::read_spv` 相当の安全な `&[u8]` → `Vec<u32>` の変換を使う。
  - 第 5 版: `plan.rs` は SPIR-V をコンパイル時の static(語の配列)として埋め込み、`PipelineKind::vertex_spirv` / `fragment_spirv` は `&'static [u32]` を返す。`PipelineKind::shaders` がそれを `ShaderCode` で包む(koke-gpu の外の unsafe_code の許可。CP5 の候補 2 から、もう 1 つは kokewm-core の `ShmBuffer::copy_rows`)。
- 色のシェーダには RelaxedPrecision を付けない。テストで検査する。
- 全シェーダが koke-gpu の契約検査(`koke_gpu::testing::check_shader` と、組ごとの `check_shader_pair`)を通ることもテストする。

### kokewm-core

#### drm_modifiers(drm-fourcc 2.2.0 に名前のない DRM 修飾子に名前を付ける)

- `I915_4_TILED`(`0x0100000000000009`)、`I915_4_TILED_DG2_RC_CCS`(`…0a`)、`I915_4_TILED_DG2_MC_CCS`(`…0b`)、`I915_4_TILED_DG2_RC_CCS_CC`(`…0c`)を、`smithay::backend::allocator::Modifier` の定数(`Modifier::Unrecognized(..)`)として置く。値は `/usr/include/libdrm/drm_fourcc.h:690-726`。
- drm-fourcc 2.2.0 の `DrmModifier` には X_TILED までの名前しかない(`drm-fourcc-2.2.0/src/as_enum.rs:284-289, 328`)。

#### geom_bridge(koke-geom と Smithay の幾何型の相互変換。ADR-012 決定 7 の唯一の置き場所)

- 変換関数の対象:
  - `Point` / `Size` / `Rect`(OutputPhysical ⇔ Smithay Physical、Buffer ⇔ Smithay Buffer)
  - 第 7 版: `global_point_to_smithay`(GlobalLogical → Smithay Logical。出力の位置)と `mode_size_to_smithay`(Framebuffer → Smithay Physical。transform の前の mode の大きさ)。`output::render_state::show_frame` が使う
  - `Transform`
  - `Scale120 → smithay::output::Scale::Fractional`
- vk_smithay、elements、output はここだけを使う。ADR-012 の「vk_smithay で 1 回」を、このモジュールに移す(ADR-012 追記)。
- 形式の変換はここではなく `vk_smithay::formats` に置く(koke-gpu の型を使うのは vk_smithay だけ)。

#### vk_smithay(koke-render を Smithay の Renderer 群として見せる唯一のアダプタ)

```rust
pub(crate) struct VkRenderer { /* koke_render::Renderer、ContextId<VkTexture>、filters、debug_flags、RendererFormats、
                                  dmabuf_textures: ImportCache<VkTexture>、dmabuf_targets: ImportCache<RenderTarget>、
                                  surface_textures: SurfaceTextureCache<VkTexture>(第 5 版: 汎用にした)、pending_waits: Vec<SyncFile> */ }
impl VkRenderer {                          // Smithay のトレイトは実装しない(固有メソッドだけ)
    pub(crate) fn new(r: koke_render::Renderer, policy: ModifierPolicy) -> Self;   // CP5 の候補 2: 失敗しない(それまでは Result<Self, VkSmithayError>)
    pub(crate) fn gpu(&self) -> &GpuDevice;
    pub(crate) fn main_device(&self) -> u64;                   // render ノードの dev_t → DmabufFeedbackBuilder::new
    pub(crate) fn render_formats(&self) -> FormatSet;          // 方針で絞り済み。DrmCompositor::new と、ホストとの共通部分に使う
    pub(crate) fn dmabuf_formats(&self) -> FormatSet;          // サンプルできるもの。linux-dmabuf の feedback に使う
    pub(crate) fn import_dmabuf(&mut self, d: &Dmabuf) -> Result<(), VkSmithayError>;   // キャッシュに入れる。app::deferred の DmabufImporter の実装から呼ぶ
    pub(crate) fn create_output_scene(&mut self, size: Size<i32, Framebuffer>) -> Result<OutputScene, VkSmithayError>;
    pub(crate) fn sweep_caches(&mut self);                     // アイドルの maintain タイマから呼ぶ
    pub(crate) fn flush_uploads(&mut self) -> Result<(), VkSmithayError>;
    // 第 6 版: pub(crate) fn max_target_edge(&self, format: DrmFourcc, modifiers: &[DrmModifier]) -> u32(C3。max_render_size も含む。8192 は app が掛ける)、
    // invalidate_caches()。キャッシュの項目は GpuDevice::census() で数える。
    // CP5 の候補 2(2026-10-01): shm は shm::ShmBuffer::copy_rows が with_buffer_contents の中で、監査した unsafe の copy 1 か所で写す
    // (段階 5 の 12)。それまでの new は /proc/self/mem を開き(PoolMemory)、開けなければ ProcessMemory だった(2026-09-30 ユーザー決定)
}
impl OutputViewSource<OutputScene> for VkRenderer { type Tex = VkTexture; type Err = VkSmithayError; type View<'a> = OutputRenderer<'a>; /* view(&'a mut self, scene: &'a mut OutputScene) */ }
pub(crate) struct OutputRenderer<'a> { /* &'a mut VkRenderer + &'a mut OutputScene */ }   // Smithay のトレイトはすべてここに実装する
pub(crate) struct OutputScene { /* SceneBuffer + SceneHistory */ }   // 第 6 版(C4): new(buffer)、parts_mut() -> (&mut SceneBuffer, &mut SceneHistory)
impl OutputSceneOps for OutputScene { /* invalidate()、size() */ }
#[derive(Debug, Clone)] pub(crate) struct VkTexture(koke_render::Texture);
// 第 6 版: VkTexture { texture, format: Fourcc, y_invert }。Texture::format() は Some(format)。!Send なので MemoryRenderBuffer は使えない(M2)
pub(crate) struct VkFramebuffer<'buffer>;  // RenderTarget + PhantomData<&'buffer mut Dmabuf>。Texture を実装
// 第 6 版: PhantomData ではなく &'buffer Dmabuf を持つ(testkit の ExportMem の読み戻し用)
pub(crate) struct VkFrame<'frame, 'buffer>;
#[derive(Debug)] pub(crate) struct VkFence(RenderFence);   // point() を持つ
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ModifierPolicy { Linear, Tiled /* +4_TILED、+X_TILED(サンプルだけ) */, Ccs /* +RC_CCS */, CcsCc /* +RC_CCS_CC */ }   // MC_CCS は常に除く
pub(crate) enum VkSmithayError { Render(#[from] RenderError), UnsupportedFormat { fourcc: DrmFourcc, modifier: DrmModifier }, TargetSizeMismatch,
                                 IncompleteSceneRepair, NonExportableSync, ShmAccess(#[from] BufferAccessError) }   // 骨格のための Unsupported は置かない
// 第 6 版で足した: UnsupportedShmFormat(wl_shm::Format)、InvalidSize、DupFence(io::Error)、Sync(#[from] SyncError)、
// testkit だけの NotReadable(第 6 版の ProcessMemory(io::Error) は CP5 の候補 2 でなくした)

// 純粋な部分(GPU なしでテストする)
pub(crate) mod frame_ops {                 // Smithay の Frame 呼び出しを、Framebuffer 空間の DrawOp<T> に変換する
    /// 第 5 版: transform の欄を render_transform に改めた。中身は Renderer::render の dst_transform(= Frame::transformation()。
    /// wl_output の transform の逆)。Physical の矩形 r は render_transform.transform_rect_in(r, 物理サイズ) で Framebuffer に置かれる。
    /// output_size は Renderer::render に渡される mode(framebuffer の向き)
    pub(crate) struct FrameSpace { pub(crate) output_size: Size<i32, Physical>, pub(crate) render_transform: Transform }
    pub(crate) fn clear<T>(s: &FrameSpace, color: Color32F, at: &[Rectangle<i32, Physical>]) -> Vec<DrawOp<T>>;
    pub(crate) fn solid<T>(s: &FrameSpace, dst: Rectangle<i32, Physical>, damage: &[Rectangle<i32, Physical>], color: Color32F) -> Vec<DrawOp<T>>;
    pub(crate) fn texture<T: Clone>(s: &FrameSpace, tex: T, src_info: TextureInfo /* 大きさ、y_invert、不透明 */, src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>, damage: &[Rectangle<i32, Physical>], opaque: &[Rectangle<i32, Physical>], src_transform: Transform, alpha: f32, filter: TextureFilter) -> Vec<DrawOp<T>>;
    /// 第 6 版: 呼び出し 1 つを表す FrameCall<'a, T>(Clear / Solid / Texture)と FrameSpace::ops(call, TextureFilters) が唯一の変換の経路で、
    /// VkFrame と replay(cfg(test)。記録したフレームの再生)が使う。フィルタは GL と同じく、回した src がどの軸でも縮まなければ upscale。
    /// TextureInfo::new(size, Option<Fourcc>, y_invert) は不透明性を形式から決める
    pub(crate) fn drawn_rects<T>(op: &DrawOp<T>) -> impl Iterator<Item = Rect<i32, Framebuffer>>;
}
pub(crate) mod coverage {
    pub(crate) fn check(drawn: &[Rect<i32, Framebuffer>], size: Size<i32, Framebuffer>, contents: SceneContents) -> Result<EncodeDamage, IncompleteSceneRepair>;
    /// 第 6 版(C4): SceneFrame<'h>::begin(&mut SceneHistory, size) → record(&op) → check() -> (EncodeDamage, CheckedSceneFrame<'h>) → CheckedSceneFrame::commit()。
    /// commit できるのは検査を通したフレームだけ
}
pub(crate) mod formats { /* ModifierPolicy::filter(&FormatSet, FormatUse::{Render, Sample}) -> FormatSet(第 5 版: X_TILED をサンプルだけに許すため用途を取る)、
                            koke_gpu::{Fourcc, Modifier} ⇔ drm_fourcc の変換(唯一の置き場所) */ }
```

- `VkFrame` は薄い呼び出し側にする。`frame_ops` で変換した結果を `FrameRecorder::record` に積み、`drawn_rects` を集めるだけ。
  - 第 6 版: 変換した操作を recorder と `SceneFrame` の両方に記録する。`VkFrame` は `SceneFrame` と VkRenderer の保留中の待ち(`&mut Vec<SyncFile>`)を持つ。
- Smithay のトレイトとの対応は「Smithay アダプタ」の節にまとめる。

#### backend::nested(ホストの Wayland コンポジタの toplevel ウィンドウについての事実を扱い、ホストが受理した dmabuf をホストに渡す)

ホストのウィンドウ、スケール、ペーシング、バッファの返却のイベントを `HostEvent` に変換し、純粋な `NestedOutputDriver` で決定に変える。

知らないことは 2 つある。
- Smithay のレンダラ
- kokeWM 自身の出力スケールの方針(app 層が持つ)

```rust
// mod.rs: 提示側との境界(テストでは FakeHostSurface)
pub(crate) trait HostSurface {
    /// 起動時の検査で受理された形式と修飾子の組だけ(create_immed)。それ以外は Err(HostError::UnprobedFormat) で、決して送らない。
    fn register_buffer(&mut self, buf: &Dmabuf) -> Result<HostBufferId, HostError>;
    fn unregister_buffer(&mut self, id: HostBufferId);                               // wl_buffer.destroy
    /// attach → damage_buffer → viewport の destination → frame → ack(あれば)→ commit
    fn commit_buffer(&mut self, id: HostBufferId, c: &HostCommit<'_>) -> Result<(), HostError>;
    /// バッファなしの commit。frame callback の要求と、状態だけの configure への ack(あれば)
    fn commit_without_buffer(&mut self, ack: Option<u32>) -> Result<(), HostError>;
}
pub(crate) struct HostBufferId(u32);
pub(crate) struct HostOutputKey(u32);   // ホストの wl_output の registry の名前
pub(crate) struct HostCommit<'a> { pub(crate) damage: &'a [Rectangle<i32, BufferCoords>], pub(crate) plan: CommitPlan }
pub(crate) enum HostEvent {
    Configure { serial: u32, width: i32, height: i32 },   // xdg_toplevel.configure の大きさを、xdg_surface.configure でまとめたもの
    PreferredScale(Scale120),                             // wp_fractional_scale_v1 だけ。整数のスケールは使わない
    Entered { output: HostOutputKey }, Left { output: HostOutputKey },   // 可視性だけに使う。global_remove で消えた出力は Left を合成する
    FrameDone,                                            // 最新の commit の frame callback の done だけ。古い callback の done は捨てる
    Released(HostBufferId), CloseRequested,
}
pub(crate) struct NestedWindowConfig { pub(crate) title: String, pub(crate) app_id: String, pub(crate) initial: Size<i32, OutputLogical>, pub(crate) request_ssd: bool }
pub(crate) enum HostError { MissingGlobal(&'static str), NoCommonFormat { host: String, renderer: String }, UnprobedFormat, Protocol(..), Lost(..), Io(..) }

// formats.rs(純粋)
pub(crate) enum FeedbackEvent { MainDevice(u64), TrancheTarget(u64), TrancheFlags(u32), TrancheFormats(Vec<u16>), TrancheDone, Done }
pub(crate) struct HostFormatTable;         // 1 項目 16 バイト(u32 fourcc、u32 pad、u64 modifier)。main_device の tranche だけを使い(wlroots backend/wayland/backend.c:211-238 と同じ)、INVALID を除く
impl HostFormatTable {
    pub(crate) fn parse(table: &[u8], events: &[FeedbackEvent]) -> Result<Self, FormatTableError>;
    pub(crate) fn main_device(&self) -> u64;
    pub(crate) fn formats(&self) -> &FormatSet;
}
pub(crate) fn host_candidates(host: &FormatSet, renderable: &FormatSet, prefer: &[Fourcc]) -> Vec<(Fourcc, Modifier)>;   // XRGB8888、ARGB8888 の順
pub(crate) fn choose_host_format(accepted: &FormatSet, prefer: &[Fourcc]) -> Option<(Fourcc, Vec<Modifier>)>;

// probe.rs(純粋): 非同期 create の結果の帳簿
pub(crate) struct ProbeLedger;
impl ProbeLedger {
    pub(crate) fn new(candidates: &[(Fourcc, Modifier)]) -> Self;
    pub(crate) fn sent(&mut self, key: ProbeKey, pair: (Fourcc, Modifier));
    pub(crate) fn created(&mut self, key: ProbeKey);
    pub(crate) fn failed(&mut self, key: ProbeKey);
    pub(crate) fn finish(self) -> FormatSet;                  // 受理された組だけ。応答のないものは受理しない
                                                              // 第 5 版: 1 回以上試し、その組の試しがすべて created のときだけ受理する。候補の順を保つ
}

// geometry.rs(純粋。koke-geom を使う)
/// host_scale は、最後に受けた fractional の preferred_scale。まだ届いていなければ 120(1.0)。viewport の destination は常に host_logical
pub(crate) struct HostGeometry { pub(crate) host_logical: Size<i32, OutputLogical>, pub(crate) host_scale: Scale120, pub(crate) buffer_px: Size<i32, Framebuffer> }
impl HostGeometry {
    /// 第 5 版: 長い辺が max_px を超えたら、両辺を同じ比で縮めて縦横比を 1 画素以内で保つ(辺ごとの切り詰めではない)
    pub(crate) fn derive(host_logical: Size<i32, OutputLogical>, host_scale: Scale120, max_px: u32) -> Result<Self, GeometryError>;
}

// window.rs(純粋): configure の reducer と「ack はバッファと一緒に」
/// 保留中の configure の列 [(serial, 論理サイズ)](到着順)、last_acked、サーフェスの論理サイズ(最後に commit したバッファの destination)、入っている出力の集合
/// 第 5 版: last_acked の欄は持たない(ack のたびに列を捨てるので、列には最後の ack より新しいものしか残らない)。
/// 導けない大きさの configure は直前の大きさの状態だけの configure として扱い、導けない preferred_scale は無視する
pub(crate) struct WindowState;
impl WindowState {
    pub(crate) fn new(cfg: &NestedWindowConfig, max_px: u32) -> Self;
    /// 論理サイズは到着時に決めて列に積む(0 は直前の大きさ、初回は既定値)
    pub(crate) fn on_configure(&mut self, serial: u32, w: i32, h: i32) -> Option<HostGeometry>;
    pub(crate) fn on_preferred_scale(&mut self, s: Scale120) -> Option<HostGeometry>;
    pub(crate) fn on_enter(&mut self, o: HostOutputKey);
    pub(crate) fn on_leave(&mut self, o: HostOutputKey);
    pub(crate) fn visible(&self) -> bool;      // bind したどれかの出力に入っている
    pub(crate) fn current(&self) -> &HostGeometry;
    /// 副作用なし。viewport の destination は current().host_logical。
    /// 保留中の configure のうち、論理サイズが destination と一致するものの最新を ack に入れる。buffer_px では比べないので、
    /// configure と commit の間にスケールが変わっても ack できる。
    /// 最初のバッファの commit には、必ず最新の serial を入れる(xdg-shell: 初回の configure に ack してからバッファを付ける)。
    pub(crate) fn plan_commit(&self) -> CommitPlan;
    /// バッファなしの commit 用。論理サイズがサーフェスの今の論理サイズと一致する保留中の configure(状態だけのもの)の最新
    pub(crate) fn bufferless_ack(&self) -> Option<u32>;
    /// バッファ付きの commit を送った後で呼ぶ。サーフェスの論理サイズを plan.viewport_dst にし、ack を確定する(下の規則)
    pub(crate) fn committed(&mut self, plan: &CommitPlan);
    /// バッファなしの commit を送った後で呼ぶ。ack を確定する(下の規則)
    pub(crate) fn bufferless_committed(&mut self, ack: Option<u32>);
}
/// ack の確定の規則: ack した serial s があれば、列の中で到着順に s 以前のものをすべて捨て、last_acked = s にする。
/// wlroots は s より古い configure を破棄し、知らない serial への ack は致命的なエラーにする(wlr_xdg_surface.c:77-99)。
/// 列には last_acked より新しいものしか残らないので、ack する serial は到着順で真に増え、必ず保留中のものになる。
/// serial は数値ではなく到着順で比べる(u32 は一周しうる)。
pub(crate) struct CommitPlan { pub(crate) ack: Option<u32>, pub(crate) viewport_dst: Size<i32, OutputLogical> }

// pacing.rs(純粋。M2 で koke-timing の RepaintScheduler に置き換える)
pub(crate) struct HostFrameClock;
/// バッファなしの commit: しない / frame callback の要求だけ / 状態だけの configure への ack も載せる
pub(crate) enum BufferlessCommit { None, FrameOnly, Ack(u32) }
pub(crate) struct PacingDecision { pub(crate) render: bool, pub(crate) send_client_frames: bool, pub(crate) bufferless_commit: BufferlessCommit, pub(crate) timer: Option<MonoTime> }
impl HostFrameClock {
    pub(crate) fn new(hidden_interval: Duration /* 1 s */, starvation: Duration /* 1 s */) -> Self;
    pub(crate) fn on_damage(&mut self, now: MonoTime) -> PacingDecision;
    pub(crate) fn on_client_frame_request(&mut self, now: MonoTime) -> PacingDecision;
    pub(crate) fn on_committed(&mut self, now: MonoTime);
    pub(crate) fn on_render_skipped(&mut self, now: MonoTime, pending_ack: Option<u32>) -> PacingDecision;   // 状態だけの ack があれば、バッファなしの commit で送る
    pub(crate) fn on_frame_done(&mut self, now: MonoTime) -> PacingDecision;     // 最新の commit の callback の done。待っていないときの frame done(Wayfire の余分な分)も受ける
    pub(crate) fn on_configure(&mut self, now: MonoTime) -> PacingDecision;      // frame done を待っていても描く
    pub(crate) fn on_swapchain_exhausted(&mut self);
    pub(crate) fn on_buffer_released(&mut self, now: MonoTime) -> PacingDecision;
    pub(crate) fn on_visibility(&mut self, visible: bool, now: MonoTime) -> PacingDecision;
    pub(crate) fn on_timer(&mut self, now: MonoTime) -> PacingDecision;          // 非表示時の間引きと、1 秒の飢餓対策
    /// 第 5 版: 新しいイベントなしの今の決定。on_committed / on_swapchain_exhausted の後と、何も変えないイベントの後に driver が使う
    pub(crate) fn poll(&self, now: MonoTime) -> PacingDecision;
}
// 第 5 版: 最初の configure までは描かない(open_window は最初の configure より前に返るので、門がないと ack の前にバッファを付ける)。
// 窓は最初の Entered まで非表示として始める(最初のフレームは、保留中の configure が間引きを越えるので応答される)。

// driver.rs(純粋): ホストのウィンドウ 1 つについての決定をまとめる
pub(crate) struct NestedOutputDriver { /* window: WindowState, clock: HostFrameClock */ }
pub(crate) struct DriverUpdate { pub(crate) geometry: Option<HostGeometry>, pub(crate) pacing: PacingDecision, pub(crate) released: Option<HostBufferId>, pub(crate) close: bool }
pub(crate) enum PresentResultKind { Committed, Skipped, Exhausted, Failed }   // 第 6 版: Failed(何も commit せず、後で再試行する。描画か確保の失敗)
impl NestedOutputDriver {
    pub(crate) fn new(cfg: &NestedWindowConfig, max_px: u32) -> Self;
    pub(crate) fn on_host_event(&mut self, ev: HostEvent, now: MonoTime) -> DriverUpdate;
    pub(crate) fn on_damage(&mut self, now: MonoTime) -> PacingDecision;
    pub(crate) fn on_client_frame_request(&mut self, now: MonoTime) -> PacingDecision;
    pub(crate) fn on_timer(&mut self, now: MonoTime) -> PacingDecision;
    pub(crate) fn commit_plan(&self) -> CommitPlan;                                 // window.plan_commit()
    pub(crate) fn after_present(&mut self, r: PresentResultKind, plan: &CommitPlan, now: MonoTime) -> PacingDecision;   // Committed → committed + on_committed。Skipped → on_render_skipped(bufferless_ack)。Exhausted → on_swapchain_exhausted。Failed → on_present_failed(保留を残し、16 ms から倍々で STARVATION までの再試行のタイマ。再試行は frame done。第 7 版: タイマは仕事が残るときだけ置き、過ぎた再試行は次のイベントで忘れる)
    pub(crate) fn consecutive_failures(&self) -> u32;   // 第 6 版: 連続した Failed の数(Committed か Skipped で 0)。app が上限を超えたらセッションを終える
    pub(crate) fn bufferless_committed(&mut self, ack: Option<u32>);   // app が commit_without_buffer を送った後で呼ぶ(window.bufferless_committed)
    pub(crate) fn geometry(&self) -> &HostGeometry;
}

// host.rs(プロトコル層。wayland-client 0.31 + wayland-protocols 0.32 + calloop-wayland-source 0.4)
pub(crate) struct HostCaps { pub(crate) formats: HostFormatTable, pub(crate) accepted: FormatSet, pub(crate) ssd: bool }
pub(crate) struct HostConnection;          // Connection + EventQueue<HostState> + HostState
impl HostConnection {
    /// 起動時だけブロッキングの roundtrip を使う: registry → 既定の dmabuf feedback。
    /// 必須のグローバル(「ホストに求めるもの」)がなければ MissingGlobal。
    pub(crate) fn from_connection(conn: Connection) -> Result<Self, HostError>;
    pub(crate) fn from_stream(s: UnixStream) -> Result<Self, HostError>;   // テスト(FakeWaylandHost)用
    pub(crate) fn connect_to_env() -> Result<Self, HostError>;             // Connection::connect_to_env → from_connection の 1 行
    pub(crate) fn caps(&self) -> &HostCaps;
    /// 候補ごとに 64x64 のバッファを確保し、非同期の create と roundtrip で受理を確かめる(起動時だけ)。結果は ProbeLedger で集計し、受理された組だけを caps.accepted に入れる。
    /// - flags は常に 0。試すのは GBM で確保した、形の整ったバッファだけ(wlroots は、形の崩れた params には create でも致命的なエラーを送る: wlr_linux_dmabuf_v1.c:249-330)。
    /// - 受理されると、ホストは created(new_id wl_buffer)を送る。wayland-client 0.31 は既定では panic するので(event_queue.rs:128-134)、
    ///   `event_created_child!(HostState, ZwpLinuxBufferParamsV1, [OPCODE_CREATED => (WlBuffer, ProbeKey)])` で受ける。
    /// - roundtrip の後、受理で作られた wl_buffer と params をすべて destroy する。
    pub(crate) fn probe_imports<A: Allocator<Buffer = Dmabuf>>(&mut self, alloc: &mut A, candidates: &[(Fourcc, Modifier)]) -> Result<(), HostError>;
    pub(crate) fn open_window(&mut self, cfg: &NestedWindowConfig) -> Result<WaylandHostWindow, HostError>;   // 初回のバッファなし commit まで
    pub(crate) fn into_event_source(self) -> (HostEventSource, HostState);
}
/// EventQueue<HostState> の D。Dispatch はイベントを HostEvent に訳して溜めるだけで、configure に ack はしない。
/// - 例外は xdg_wm_base.ping で、受けたらすぐに pong を返す(wlroots の Wayland バックエンドと同じ: backend/wayland/backend.c:90-96)。
///   ホストは応答のないクライアントを ping_timeout で扱う(wlr_xdg_shell.c:81-89)。
/// - wl_output: 起動時にあるものと、後から wl_registry.global で来るものを、すべて min(host, 4) で bind する。
///   wlroots は、そのクライアントが bind した wl_output にしか wl_surface.enter / leave を送らない(types/wlr_compositor.c:1104-1124)。
///   enter より後に bind しても、bind の時点で enter が届く。
/// - wl_registry.global_remove で出力が消えたら、入っていたなら Left を合成し、proxy を release(v3 以上)して捨てる。
///   Wayfire は出力の取り外しで leave を送らない(wayfire src/view/wlr-surface-node.cpp:212-216)。
/// - frame callback には commit の連番を user data として持たせ、最新の commit の callback の done だけを FrameDone にする。
///   ホストは current の callback をまとめて done にするので(wlr-surface-node.cpp:336-348)、configure で commit を重ねると done が 2 つ届く。
///   wlroots の Wayland バックエンドも、未完了の callback を 1 つに保つ(backend/wayland/output.c:860-864)。
pub(crate) struct HostState;
impl HostState { pub(crate) fn drain_events(&mut self) -> std::vec::Drain<'_, HostEvent>; }
pub(crate) struct WaylandHostWindow;       // wl_surface、xdg_surface / toplevel、zxdg_toplevel_decoration(あれば SERVER_SIDE を要求)、wp_viewport、wp_fractional_scale_v1、QueueHandle。HostSurface を実装する
/// calloop に入れる。コールバックは queue.dispatch_pending(get(app)) の後に after(app) を呼ぶ。dispatch のエラーや切断は HostLost として after に渡す。
pub(crate) fn insert_host_source<A: 'static>(src: HostEventSource, h: &LoopHandle<'static, A>,
    get: fn(&mut A) -> &mut HostState, after: fn(&mut A, Result<(), HostError>)) -> Result<RegistrationToken, HostError>;
// 第 5 版:
// - HostEventSource は WaylandSource を包む源で、イベントは HostWake { Ready, Lost(HostError) }。I/O の失敗と、connection().protocol_error() で
//   見つけたプロトコルエラー(calloop-wayland-source 0.4.1 と wayland-client 0.31.15 はこれを捨てる)は、after に Err としてちょうど 1 回届き、源は外れる。
// - after(app, Ok(())) は、成功した dispatch_pending のたびに、イベントが空でも呼ぶ(app の after は空の drain を受け付ける)。
//   登録の前に訳したイベントは、1 回きりの idle で after に届ける。
// - bind の版: xdg_wm_base v1、wl_compositor v4、dmabuf v4、fractional-scale / viewporter / decoration v1、wl_output min(host, 4)。
// - 知らない HostBufferId の commit_buffer は HostError::Io(InvalidInput)(凍結した HostError に合う種類がない)。
```

`calloop-wayland-source` は `insert_source` に独自のコールバックを渡せる。キューの状態 `D` は、app の状態の一部の構造体でよい。また before_sleep で flush する(`calloop-wayland-source-0.4.1/src/lib.rs:111-126, 180-194`)。

#### output(1 出力のフレームを表示先に提示し、その出力の描画状態を持つ)

```rust
/// 要素列を renderer で描き、表示先(ホストのウィンドウか KMS)に渡す。要素列は呼び出し側が作る。
pub(crate) trait OutputPresenter {
    /// 提示ごとに表示先が必要とする追加情報(ネスト: CommitPlan、DRM: ())
    type Commit;
    /// R の境界は Smithay が要求する(Window::render_elements は TextureId: Clone + 'static、DrmCompositor::render_frame は
    /// TextureId: Texture + 'static、PresentError::Render への Box 化は Error: Send + Sync + 'static)。
    fn present<R, E>(&mut self, r: &mut R, elements: &[E], commit: Self::Commit) -> Result<PresentOutcome, PresentError>
    where R: PresentRenderer, R::TextureId: Clone + 'static, R::Error: Send + Sync + 'static, E: RenderElement<R>;
    /// 提示バッファの中身を忘れさせ、次のフレームを全面にする。
    fn reset_buffer_ages(&mut self);
    // 第 7 版(CT-5): fn follows(&self, output: &Output) -> bool { true }。OutputRenderState::new が debug_assert する
}
/// 提示に使える出力単位のレンダラ。完了点の取り出しは実装ごとに 1 か所(VkFence / RecordingFence への downcast)。
/// 関連型の境界はここに書かない(GAT の 'static の問題で E0310 / E0521 になる)。境界は OutputViewSource と present の where に置く。
pub(crate) trait PresentRenderer: Renderer + Bind<Dmabuf> {
    fn completion_point(sync: &SyncPoint) -> Option<GpuPoint>;   // SyncPoint::get::<F>()(SU/src/backend/renderer/sync/mod.rs:70)
}
/// 出力のシーンの状態(テストでは FakeOutputScene)
pub(crate) trait OutputSceneOps { fn invalidate(&mut self); fn size(&self) -> Size<i32, Framebuffer>; }
/// シーンを借りた出力単位の view を作る(ADR-003 の view)。テクスチャとエラーの型を source の側で固定する
/// (この形は target/scratch-review-arch の mod seam で型検査済み)。
pub(crate) trait OutputViewSource<S> {
    type Tex: Texture + Clone + 'static;
    type Err: std::error::Error + Send + Sync + 'static;
    type View<'a>: PresentRenderer + ImportAll + RendererSuper<TextureId = Self::Tex, Error = Self::Err> where Self: 'a, S: 'a;
    fn view<'a>(&'a mut self, scene: &'a mut S) -> Self::View<'a>;
}
pub(crate) enum PresentOutcome { Submitted { point: GpuPoint }, Skipped }
pub(crate) enum PresentError { NonExportableRenderFence, SwapchainExhausted, Render(Box<dyn Error + Send + Sync>), Host(HostError), Kms(..), Allocate(io::Error) }
// 第 7 版(CT-6): Undelivered { point: GpuPoint, error: HostError }(submit の後にホストが受け取らなかった)。present は
// Result<FrameOutcome, FrameError { error: PresentError, client_buffers }> を返し、FrameError::hold_point(latest) が保持の期限を決める
pub(crate) enum FrameOutcome { Submitted { point: GpuPoint, client_buffers: Vec<smithay::backend::renderer::utils::Buffer> }, Skipped }
pub(crate) struct RenderEpoch(u64);        // advance()、get()。effect 要素の Id は (WindowId, epoch) から作る(M1a では使う要素がまだない)
pub(crate) enum InvalidateReason { Resized, ScaleChanged, RenderError, SessionResumed }
// 第 6 版(C9): IncompleteSceneRepair をなくした。描画の失敗は理由を分類せず、すべて RenderError
// 第 7 版(C2): HostGeometry(出力を変えないホストの幾何の変化)を足した
pub(crate) struct OutputRenderState<S, P> { output: smithay::output::Output, frame: OutputFrame, scene: S, epoch: RenderEpoch, presenter: P }
impl<S: OutputSceneOps, P: OutputPresenter> OutputRenderState<S, P> {
    pub(crate) fn new(output: Output, frame: OutputFrame, scene: S, presenter: P) -> Self;
    // 第 7 版(CT-5): new(output, frame, scene, presenter: impl FnOnce(&Output) -> P)。提示部は描画状態自身の Output から作る
    /// src.view(&mut self.scene) で view を作り、elements::scene で要素列を 1 回だけ作って presenter.present に渡す。
    /// Submitted なら要素の buffer() の複製を client_buffers に集める(SU/src/backend/renderer/element/surface.rs:349)。
    pub(crate) fn present<V: OutputViewSource<S>>(&mut self, src: &mut V, scene: &SceneSnapshot, commit: P::Commit) -> Result<FrameOutcome, PresentError>;
    // 第 7 版(CT-6): -> Result<FrameOutcome, FrameError>
    /// 第 6 版(C9): どの PresentError::Render でも(要素列の幾何のエラーを含む)、エラーの鎖を warn に残して invalidate_render_state(RenderError) を自分で呼ぶ
    /// Output の mode / scale / transform を変え、新しいシーンに差し替えて無効化する
    pub(crate) fn reconfigure(&mut self, frame: OutputFrame, scene: S, reason: InvalidateReason);
    pub(crate) fn invalidate_render_state(&mut self, reason: InvalidateReason);   // scene.invalidate() + epoch.advance() + presenter.reset_buffer_ages()(ADR-011 決定 6)
    pub(crate) fn presenter_mut(&mut self) -> &mut P;
    pub(crate) fn output(&self) -> &Output;
    // 第 6 版: epoch()、cfg(any(test, feature = "testkit")) の scene_mut()。new と reconfigure は Output の mode(refresh は今の値、なければ 60 Hz)、
    // transform、スケール、位置をフレームから書く
}

// output/nested/: NestedPresenter(バッファの列、ホストへの commit、ダメージトラッカーだけ)
pub(crate) struct NestedPresenter<H: HostSurface, A: Allocator<Buffer = Dmabuf>> { /* host: H, chain: HostBufferChain<A>, damage: OutputDamageTracker */ }
impl<H: HostSurface, A: Allocator<Buffer = Dmabuf>> NestedPresenter<H, A> {
    pub(crate) fn new(host: H, alloc: A, format: (Fourcc, Vec<Modifier>), output: &Output, census: Census) -> Self;
    // 第 6 版: resize はなくした。present のたびにダメージトラッカーの今の mode(Output に従う)からバッファの大きさを決めて chain.resize する。
    // new はバッファを 0x0 で始める。mode がなければ PresentError::Render。Drop で全ホストバッファを destroy する(chain.destroy_buffers)。
    // テストと testkit だけの host() / host_mut()
    pub(crate) fn released(&mut self, id: HostBufferId);
    pub(crate) fn commit_without_buffer(&mut self, ack: Option<u32>) -> Result<(), PresentError>;
}
impl<H, A> OutputPresenter for NestedPresenter<H, A>
where H: HostSurface, A: Allocator<Buffer = Dmabuf>, A::Error: Send + Sync + 'static   // アロケータのエラーを io::Error::other で PresentError::Allocate に入れるため(docs/research/evidence/seam/)
{ type Commit = CommitPlan; /* 下の「ネストバックエンドの設計」 */ }

// output/nested/chain.rs: ホストに渡すバッファの列
pub(crate) struct HostBufferChain<A: Allocator<Buffer = Dmabuf>>;   // Smithay の Swapchain<A>(SLOT_CAP 4)+ in_flight: HashMap<HostBufferId, Slot<Dmabuf>>
pub(crate) struct HostLease;               // Slot<Dmabuf> を所有する(Slot は Clone ではない)。submit せずに Drop するとスロットは空きに戻る
impl<A: Allocator<Buffer = Dmabuf>> HostBufferChain<A> {
    pub(crate) fn acquire<H: HostSurface>(&mut self, host: &mut H) -> Result<Option<HostLease>, ChainError>;  // スロットごとに 1 回だけ register し、ID はスロットの userdata に置く
    pub(crate) fn submitted(&mut self, lease: HostLease);            // Swapchain::submitted(&slot) の後、Slot を in_flight へ move する(release まで保持)
    pub(crate) fn released<H: HostSurface>(&mut self, id: HostBufferId, host: &mut H);
    pub(crate) fn resize(&mut self, px: Size<i32, Framebuffer>);
    pub(crate) fn reset_buffer_ages(&mut self);
    // 第 6 版: new(alloc, px, fourcc, modifiers, census)。reset_buffer_ages は Smithay の Swapchain::reset_buffer_ages を使わず、世代を進める
    // (最新のリセットより前の中身は age 0。ホストが保持中のスロットを確保し直して登録し直さないため)。
    // destroy_buffers(host): 保持中も空きも忘れ、ホストの wl_buffer をすぐ destroy する(NestedPresenter の Drop)
}
```

**Slot の扱い**
- Smithay の `Slot` は `Clone` を持たない。Drop すると `acquired` を false に戻す(`SU/src/backend/allocator/swapchain.rs:73-74, 128-132`)。
- そのため、複製せずに move だけで扱う。DrmCompositor も `Arc<Slot<B>>` で持っている(`SU/src/backend/drm/compositor/mod.rs:212`)。

**登録解除の待ち行列**
- スロットの userdata に `HostBufferRegistration { id, queue: Rc<RefCell<Vec<HostBufferId>>> }` を置く。
- Drop は ID を待ち行列に積むだけにする。`resize` で空きスロットが捨てられたときや、release 後に古いスロットが捨てられたときに Drop が走る。
- `acquire` と `released` が待ち行列を取り出し、`host.unregister_buffer` を呼ぶ。こうすると wl_buffer を destroy するのは、必ずホストが release した後か、一度もホストに渡していないバッファだけになる。
- 台帳のキー: `nested.host_buffers`(登録中)、`nested.in_flight`(ホストが保持中)。第 6 版: 定数 `HOST_BUFFERS` / `IN_FLIGHT` は `output/nested/chain.rs`。
- 第 6 版: 描いたがホストに届かなかったフレーム(点がない、ホストの commit の失敗)では、全バッファの age をリセットする(Smithay のダメージトラッカーは submit しなかったフレームも履歴に入れるため)。

**TTY の提示**(段階 4、`output/drm.rs`)
- `DrmPresenter` は `DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>` を持つ。`type Commit = ()`。
- `present` の処理:
  1. `render_frame(r, elements, CLEAR, FrameFlags::empty())` を呼ぶ。直接スキャンアウトは使わない。
  2. `is_empty` なら `Skipped` を返す。
  3. `needs_sync()` なら `PresentError::NonExportableRenderFence` を返し、`reset_buffer_ages` する。
  4. それ以外は `queue_frame` し、`PrimaryPlaneElement::Swapchain` の `sync` から `R::completion_point` で点を取って `Submitted` を返す(`SU/src/backend/drm/compositor/frame_result.rs:59-66, 440`)。
- `reset_buffer_ages` は `DrmCompositor::reset_buffer_ages` を呼ぶ。
- vblank では `frame_submitted` を呼ぶ。

#### elements::scene(ウィンドウの一覧を Smithay の要素列に変換する)

```rust
pub(crate) struct SceneSnapshot { pub(crate) windows: Vec<SceneWindow> }     // 前面から順。M1a の要素の元データ(設計書 §5.3 の SceneSnapshot の最小版)
pub(crate) struct SceneWindow { pub(crate) window: smithay::desktop::Window, pub(crate) loc: Point<f64, GlobalLogical> }
// 第 6 版: loc はウィンドウジオメトリの左上の角(Smithay の Space と同じ)。surface_elements はサーフェスツリーの原点
// out.snap(loc - window.geometry().loc) を Window::render_elements に渡す(下の out.snap(loc) を改めた)
pub(crate) fn surface_elements<R>(r: &mut R, scene: &SceneSnapshot, out: &OutputFrame) -> Result<Vec<SurfaceElement<R>>, GeomError>
// 第 7 版(CT-7): -> SceneElements<R> { elements, unplaced }。置けない窓はそのフレームから外す
where R: Renderer + ImportAll, R::TextureId: Clone + 'static;   // out.snap(loc) → geom_bridge → Window::render_elements(r, loc, out.scale, 1.0)。ポップアップも含む
// 第 6 版(CP2 のレビュー。CP2-CT-1): 要素は WaylandSurfaceRenderElement を包む SurfaceElement<R>(buffer() を持つ)。
// 不透明な領域を要素の geometry に切り詰める。Smithay は不透明な矩形を 1 つずつ丸めるので、分数のスケールでは要素の外へ 1 画素はみ出しうる。
// するとダメージトラッカーはその画素を clear も(不透明なので)描画も(要素の外なので)せず、全面のフレームが出力を覆わない。
// coverage::check は厳しいまま(被覆の穴を許さない)にし、原因の側で直した。
pub(crate) struct SurfaceElement<R: Renderer>(WaylandSurfaceRenderElement<R>);
```

#### app(配線。段階 1–4)

**State に足すもの**(M0 の `State` に追加する)
- 存在だけの `SeatState` と、capability なしの `wl_seat` v≥5。
- no-op の `DataDeviceState`。
- `DmabufState` と `Option<DmabufGlobal>`。
- `OutputManagerState::new_with_xdg_output`。
- fullscreen / maximize の要求にも configure を返す。
- `CompositorState::new`(v5)のまま変えない。

**遅延要求**
```rust
impl State { pub(crate) fn take_deferred(&mut self) -> Deferred; }
pub(crate) struct Deferred { pub(crate) dmabuf_imports: Vec<PendingDmabufImport>, pub(crate) readiness: Vec<PendingReadiness> }
/// dmabuf を試しに import する(VkRenderer とテストのフェイクが実装する)
pub(crate) trait DmabufImporter { fn import(&mut self, d: &Dmabuf) -> Result<(), ImportRejected>; }
/// ループのデータ型から State を取り出す(NestedApp、TtyApp、testkit の Fixture が実装する)
pub(crate) trait AppData { fn state_mut(&mut self) -> &mut State; }
/// 唯一の処理: import を試して notifier に答え、readiness の源を calloop に登録する(コールバックは blocker_cleared)
pub(crate) fn process_deferred<D: AppData + 'static>(d: Deferred, importer: &mut impl DmabufImporter, handle: &LoopHandle<'static, D>);
```
- ループの持ち主(app の実行部か Fixture)は、dispatch のたびに `process_deferred` を呼ぶ。Fixture は処理を再実装せず、フェイクの importer(受理・拒否を設定できる)を渡すだけにする。
- `State` はループの型にもレンダラにも依存しない。

**時計**
- `app::clock::MonotonicClock` は `rustix::time::clock_gettime(Monotonic)` で読む。
- これが M1a で唯一の実時計になる。

**実行部**
- `app::runtime::Runtime` は、バックエンドに依存しない部分を持つ。
  - Display、State、VkRenderer、GpuDevice
  - `Retirement<Vec<Buffer>>`(クライアントのバッファ)
  - 時計、自己検査、統計、`ClientLauncher`
  - 第 7 版: クライアントのバッファは `app::completion::CompletionWatch<GpuDevice>`(中に `app::in_flight::ClientBuffersInFlight`)が持つ。統計(`FrameLog`)は `NestedApp` にある。Runtime は、クライアントの生涯、`CompletionWatch`、終了の検査を合成する(「CP3 のレビューと修正」)
- `app::nested::NestedApp` と `app::tty::TtyApp` は、Runtime と、それぞれのバックエンドと出力を合成したもの。

**ネストの出力スケール**(`app::nested::scale`、純粋)
```rust
pub(crate) enum NestedScalePolicy { FollowHost, Fixed(Scale120) }    // CLI から決める。ハードコードしない
pub(crate) struct NestedOutputState { pub(crate) mode_px: Size<i32, Framebuffer>, pub(crate) scale: Scale120 }
impl NestedOutputState {
    pub(crate) fn from_host(g: &HostGeometry, policy: NestedScalePolicy) -> Self;   // mode = buffer_px、scale = ホストか固定値
    pub(crate) fn invalidation(&self, prev: &Self) -> Option<InvalidateReason>;    // 大きさ → Resized、スケールだけ → ScaleChanged
    // 第 7 版(C2): -> InvalidateReason(Option ではない)。出力を変えない幾何の変化は HostGeometry
}
```

**CLI、起動、自己検査**
- `app::cli::LaunchConfig::parse(args) -> Result<LaunchConfig, CliError>`: 純粋で、単体テストする。
- `app::launch`: クライアントを起動する。
  - `ClientEnv::from_host(vars, socket) -> ClientEnv`: 純粋。許可リスト方式で環境を作る。
  - `ClientLauncher::spawn(cmd, &ClientEnv) -> Result<ClientProcess, LaunchError>`(第 7 版: `Result<Pid, LaunchError>`): `nix::spawn::posix_spawn("/bin/sh", ["sh", "-c", cmd])` を使い、次を指定する。
    - `set_sigmask(空)`
    - `set_sigdefault({SIGINT, SIGTERM, SIGPIPE})`
    - `set_pgroup(0)`(終了時にプロセスグループごと終了させる)
  - 子の回収は、SIGCHLD を Signals で受けて `waitpid(WNOHANG)` で行う。
- `app::selfcheck`: 終了コードと台帳の検査。
- `app::stats`: logfmt の行を書く。

**起動関数**
```rust
pub fn run(cfg: LaunchConfig) -> Result<ExitStatus, LaunchError>;   // bin から呼ぶ唯一の入口。最初の処理は Signals::new(&[SIGINT, SIGTERM, SIGCHLD])
impl LaunchError { pub fn exit_code(&self) -> i32; }   // ホストが非対応(HostError::MissingGlobal、NoCommonFormat)と、起動時にホストを失ったときは 5。それ以外は 1
                                                       // 第 5 版: 起動中の HostError::Lost と Protocol も 5。HostError::Io(ソケットがないなど)と UnprobedFormat は 1
```

#### testkit に足すもの

- `memfd.rs`(統合担当、段階 0): `MemfdAllocator`(`Allocator<Buffer = Dmabuf>`)。プレーンは rustix の memfd で作る(Smithay の pixman テストと同じ作り方: `SU/src/backend/renderer/pixman/mod.rs:1333-1392`)。
- `fake_scene.rs`(統合担当、段階 0): `FakeOutputScene`(`OutputSceneOps`。invalidate の回数を数える)。
- `recording.rs`(adapter、段階 1): `RecordingRenderer` と `RecordingOutputRenderer` を次のように拡張する。
  - `ImportMem`、`ImportMemWl`、`ImportDma`、`ImportDmaWl`、`Bind<Dmabuf>` を実装し、Bind と Import も `DrawOp` として記録する。
  - `supported_formats` はテストから設定できる。
  - `finish` は `SyncPoint::signaled()` ではなく `RecordingFence { point: GpuPoint }` を返す。点は renderer ごとの連番で、ManualCompletion で完了させる。
  - `PresentRenderer` と `OutputViewSource<FakeOutputScene>` を実装する(`Tex` / `Err` は記録用の型)。
  - 第 5 版: Bind と Import は `frames()` とは別の `resource_ops()` に、新しい `DrawOp` の種類(`Bind`、`ImportMemory`、`UpdateMemory`、`ImportShm`、`ImportDmabuf`)として記録する。`set_supported_formats` は報告する形式だけを決め(既定は空)、bind と import はどの形式も受け付ける。`RecordingError::ShmAccess` を足した。Bind、Import、`PresentRenderer` は renderer にも実装する(view は委ねる)。`RecordingFence` は signaled でエクスポートできない(DRM の提示部に渡すと needs_sync になる)。
  - 第 6 版(C7): `DrawOp` を `RecordedOp` に改名した(koke-render の `ops::DrawOp<T>` と区別するため)。`Texture` は `render_texture_from_to` の全引数(テクスチャ、src、dst、damage、opaque_regions、src_transform、alpha)を記録し、`frames()` / `take_frames()` は `RecordedFrame { output_size, transform, ops }` を返す。`RecordingTexture` は import の順の id、大きさ、形式、y_invert を持つ(`RecordingTexture::new` はなくした)。testkit は記録のデータだけを出し、koke-render の操作への再生は `vk_smithay::frame_ops::replay`(`cfg(test)`)にある。
- `fake_host.rs`(output、段階 2): `FakeHostSurface`(`HostSurface` の実装)。
  - register / commit / バッファなしの commit を記録する。
  - 指定した修飾子の register を失敗させられる。
  - 生きている ID の集合を返す。
  - 第 6 版(実装): 要求は `HostRequest::{Register, Unregister, UnregisterUnknown, Commit, CommitWithoutBuffer}`。probe が受理した組でないバッファと `fail_register(modifier)` は `UnprobedFormat`、知らないバッファの commit は `HostError::Io`(どちらも記録しない)。**実ホストより厳しい**: commit したバッファはテストが `release(id)` を呼ぶまで保持し、保持中の commit は失敗する。登録されていない ID の unregister は `UnregisterUnknown`。`live_buffers`、`held_buffers`、`buffer(id)`、`last_committed`、`fail_next_commit` を足した。テストは `host.release(id)` と `presenter.released(id)` を一緒に呼ぶ。
- `fake_wl_host.rs`(host、段階 1): `FakeWaylandHost`。専用スレッドで動く Smithay のサーバで、`HostConnection::from_stream` の相手になる。
  - 持つもの: xdg_wm_base、xdg-decoration、linux-dmabuf v4(形式表は Wayfire から取ったフィクスチャ)、viewporter、fractional-scale、wl_output。
  - calloop::channel で台本を渡せる: configure、preferred_scale、frame done(current の callback をまとめて)、release、close、非同期 create を拒否する修飾子、出力への enter / leave、wl_output のグローバルの追加と削除(leave は送らない。Wayfire と同じ)、ping。
  - commit ごとに `CommitRecord { buffer, damage, viewport_dst, acked_serial, frame_requested }` を記録し、要求の順序も残す。
  - wlroots と同じく、保留中でない serial への ack は致命的なエラー(「wrong configure serial」)にし、ack した serial より古い configure は破棄する。非同期 create の受理では created の wl_buffer を作る。
  - 第 5 版(実装):
    - 設定は `FakeHostConfig`(グローバルの有無、main device の tranche の組、その前に送る別のデバイス `FAKE_OTHER_DEVICE` = 226:129 の tranche の組)で、`spawn_with(config)` で渡す。`decoration_mode()` と `FAKE_MAIN_DEVICE` も公開する。
    - 形式表は、まだ Wayfire のフィクスチャではなく、コードで作った表(このマシンの Wayfire の XR24 / AR24 の修飾子と INVALID)。別のデバイスの tranche(既定 AB24 LINEAR)を先に送り、最初の tranche を取る、または全 tranche を混ぜるパーサを見つける。フィクスチャを `include_bytes!` で読む設定は統合担当の未処理の項目。
    - 出力の台本は registry の名前ではなく、テストが決めるタグで呼ぶ(ホストは出力 0 から始める)。出力の削除は `disable_global`(global_remove は送るが bind はできる。wlroots の遅延した破棄と同じ)。`remove_global` では、削除と競合した bind が致命的なエラーになる。
- `fixture.rs`(app)
  - calloop の `EventLoop` を持ち、pump の各反復で `dispatch(Some(Duration::ZERO))` する。
  - `process_deferred` をフェイクの importer で呼ぶ(既定は全部受理)。
  - 第 5 版: wl_output(`fixture-1`、1280x800)を 1 つ作り、dmabuf のグローバル(main device 226:128、XR24 と AR24 の LINEAR)を広告する。pump の各反復は、ディスパッチ → `take_deferred` と `process_deferred`(`reject_dmabuf_imports(bool)` で拒否に変える)→ `dispatch(ZERO)` → flush。ディスパッチだけを行う `dispatch_requests` を足した。
- `gpu_fixture.rs`(app、段階 3。feature `gpu-tests`): `app/gpu_tests.rs` の描画と読み戻しの経路を 1 つに決める。これはテストの合成で、バックエンドではない(ヘッドレスバックエンドは M3)。
  - Fixture を拡張し、フェイクの importer の代わりに実際の VkRenderer を使う。
  - 描画は `OutputRenderState<OutputScene, NestedPresenter<FakeHostSurface, GbmAllocator>>` で行う。
  - 画素は、FakeHostSurface に最後に commit された dmabuf を読んで得る。読み戻しは vk_smithay のテスト用の関数(`SecondDevice` を使う。koke-gpu の形式の型を vk_smithay の外に出さないため)で行う。LINEAR なら mmap でもよい。
- `client.rs`(app): `TestClient` を拡張する。
  - `connect_socket(path)` と、ブロッキングの roundtrip(e2e 用。サーバは別プロセス)。
  - 既知の模様の shm バッファ。
  - 任意の fd を使う dmabuf の `create_immed`(pipe や memfd の偽 dmabuf)。
  - 第 5 版(段階 1 で実装したもの): `global_version`、`seat_capabilities`、`create_data_device`、`request_dmabuf_feedback` / `dmabuf_feedback`、`create_dmabuf`(`DmabufCreate::{Immediate, ImmediateDiscardingParams, Async}`。Immediate は params を保持する)、`buffer_state`、`ack_configure_and_attach_buffer`、`attach_buffer`(ack なしの再 commit)、`unmap`。`connect_socket`、ブロッキングの roundtrip、模様のバッファは段階 3。
  - CP5 の候補 2(2026-10-01、段階 5 の 12): `truncate_shm_pool`(コンポジタに知らせずにプールのファイルを切り詰める)、`grow_shm_pool`(ファイルを伸ばして `wl_shm_pool.resize`)、`ShmContents::SizedPattern { width, height }`(大きさを決められる模様のバッファ)。テストの shm のプールはすべて memfd(それまでは tempfile)。

### kokewm(bin)と CLI

- `main.rs` は、tracing-subscriber を初期化し(`KOKEWM_LOG`。fmt はスレッドを作らない。第 7 版: `KOKEWM_LOG` は tracing の `EnvFilter` の指示(例 `kokewm_core::output::nested=trace`)。水準名だけでもよい。指示に target のない水準がなければ `info` の上に重ねる(target の指示だけでは他の target がすべて黙り、`koke_gpu::validation` の ERROR も消えるため)。未設定・空は info。水準名でない 1 語(`debgu` など)は打ち間違いとして受け付けず、受け付けない値は warn を出して info にする(tracing-subscriber の feature `env-filter`))、`LaunchConfig::parse(std::env::args_os())` → `kokewm_core::app::run` → 終了コード、と呼ぶだけ。`run` が Err なら `{:#}` でログを出し、`std::process::exit(err.exit_code())` で終える。
  - 注(2026-12-03、W7 の文書の段。judgment-log 145.7 の J-11361、J-11368。同じ日に直しの段が言い方を改めた: 145.8 の J-11435): fmt の層は今もスレッドを作らないが、2026-12-02 の log-writer-commit から、fmt が整形した行はログの書き手のスレッド `kokewm-log` が書き、そのスレッドは `app::run` の `after_setup` で始まる(W7 から、`WAYLAND_DEBUG` が wire の行を書かせる値のときとスレッドを始められないときは、行を書くスレッドで直に書く。上の「プロセスと起動」の注、`docs/architecture.md` の kokewm の `log_writer`)。
- CLI:

```
kokewm --backend nested [--nested-size WxH(既定 1280x800 論理)] [--nested-scale follow|<f>(既定 follow)]
kokewm --backend tty --exit-after DUR(必須、上限 600s) [--connector NAME(既定: 接続済みの最初の 1 つ)] [--tty-vt-roundtrip VT:AFTER]
共通: [--modifiers linear|tiled|ccs|all(既定 all = CcsCc)] [--socket NAME(既定 kokewm-N)] [--run CMD]...
      [--exit-when-clients-exit] [--exit-after DUR] [--exit-after-frames N]
      [--validation off|on|fatal] [--census-check] [--stats FILE]
kokewm --version
```

- 第 5 版で決めたこと: `--backend` は必須。`--validation` の既定は off。DUR は正の整数に ms / s(既定)/ m。`--nested-scale` の値は 1/120 の倍数に限る。`--flag=value` も受け付け、`--run` 以外の繰り返しと、選んだバックエンドに合わない引数は拒否する。`--version` は main.rs が解析の前に処理する。使い方の文は `LaunchConfig::USAGE`。

- 起動の準備ができたら、標準出力に `KOKEWM_READY socket=<name>` を 1 行書く。
- `--run CMD` の起動: `/bin/sh -c CMD` を、環境を空にして posix_spawn で起動する(上の `ClientLauncher`)。
  - 許可リスト: HOME、PATH、USER、LANG、LC_*、XDG_RUNTIME_DIR、XDG_CONFIG_HOME、XDG_DATA_DIRS、TERM、DBUS_SESSION_BUS_ADDRESS。
  - 設定する変数: `WAYLAND_DISPLAY=<自分のソケット>`、`GDK_BACKEND=wayland`、`QT_QPA_PLATFORM=wayland`、`SDL_VIDEODRIVER=wayland`。
  - 外す変数: DISPLAY、WAYLAND_SOCKET。
- `--exit-when-clients-exit`: `--run` の子がすべて終わり、Wayland のクライアントもすべて切断したら終了する。
- SIGINT と SIGTERM は calloop の signals で受け、正常終了の経路(台帳の検査を含む)を通す。
- 終了コード:

| コード | 意味 |
|---|---|
| 0 | 正常 |
| 1 | 起動の失敗、その他。第 7 版: 終了時に GPU が 10 秒以内に終わらないか失敗した(`ExitStatus::GpuFailed`) |
| 2 | validation のメッセージ(`--validation fatal`)。第 9 版(段階 5 の L2): gpu-allocator のリーク(`koke-gpu-allocator-leak`)も含む。数に入るのは validation の有無によらないが、2 になるのは `--validation fatal` のときだけ(逸脱 6) |
| 3 | 台帳の検査に失敗(`--census-check`)。第 9 版(段階 5 の L1): 終了でデバイスが壊されなかった(`device=kept`)ときも(逸脱 5) |
| 4 | 提示の失敗。ネスト: 連続 8 回を超える提示の失敗(swapchain の枯渇ではセッションを終えない)。TTY(段階 4): needs_sync、定常状態での swapchain 枯渇 |
| 5 | ホストを失った、またはホストが非対応(必須のグローバルがない、共通の形式がない) |

- **`--census-check` の検査**(終了時):
  1. クライアント単位のキーを確かめる。クライアントがすべていなくなり、GPU が完了するまで maintain した後、次のキーが 0 であること(第 7 版。以前は「最初のフレームを提示した時点の値に戻っていること」。`--run` のクライアントは最初のフレームより前につながり、終了の手順がすべてのクライアントを終わらせるため)。
     - clients、surfaces、toplevels
     - gpu.image.shm、gpu.image.imported_dmabuf
     - vk_smithay.dmabuf_cache、vk_smithay.surface_textures
     - app.client_buffers_in_flight、app.pending_dmabuf_imports、app.fence_waits(第 5 版)
  2. 出力単位のキーを確かめる。出力と提示部を破棄して maintain した後、gpu.image.scene、gpu.image.foreign_target、vk_smithay.target_cache(第 5 版)、nested.* が 0 であること。第 7 版: `nested.*` の接頭辞の規則はやめ、名前付きの定数 `nested.host_buffers` と `nested.in_flight` を確かめる(`selfcheck::OUTPUT_SCOPED`)。
  3. その後デバイスを破棄し、validation の破棄時メッセージを数える。
     - 第 9 版(段階 5 の L1、L2): `Runtime::finish` が `Runtime` を捨て、手元に残した最後の持ち手を `GpuDevice::destroy` で壊す。`Err`(どこかがまだデバイスを持つ)なら `ExitChecks.device_kept` で、ERROR「the GPU device outlived the exit: something still holds it」を出し(`--census-check` がなくても)、終了の要約の行を `device=kept` にする(壊せば `device=destroyed`)。`--census-check` なら終了コード 3(逸脱 5)。
     - validation の数は `destroy` の後に読む。破棄時のメッセージと allocator のリーク(`koke-gpu-allocator-leak`)が入るのは、デバイスを壊したときだけ。
- `--stats FILE` の形式: 1 フレーム 1 行の logfmt。
  - `seq`、`t_render`、`t_commit`、`t_frame_done`、`outcome=submitted|skipped|exhausted|bufferless`、`damage_px`、`age`、`slot`、`modifier`、`ack`、`wakeups`
  - 第 7 版: 値のない欄は書かない。`damage_px`、`age`、`slot`、`modifier` は出力が報告するまで書かない(偽の 0 を書かない)。commit の行はホストの frame done を待って、その時刻を持つ。
  - 第 7 版(統合担当の判断): `damage_px`、`age`、`slot`、`modifier` は M1a では書かない。書くには凍結した継ぎ目 `output/presenter.rs` の `PresentOutcome::Submitted`(いまは点だけ)を広げる必要があり、M1a の e2e は修飾子をホストのプロトコルのログで確かめるので要らない。M3 のキャプチャ / 統計の作業で継ぎ目と一緒に決める。
  - 第 7 版: 失敗した提示の試み(再試行する描画や確保のエラー)は行を書かない。
  - 第 7 版: 足した欄。`work_at_done=0|1`(frame done を載せた commit の行。その frame done が仕事を見つけたか)と `in_flight=N`(submitted の行。GPU が完了していないフレームの数、このフレームを含む)。P2' と P4 が使う。
  - 第 9 版(段階 5 の H3): 足した欄。ネストの行は `in_flight` の後に `host_commit=N` を持つ。
    - ホストに commit した試み(submitted と bufferless)の行だけが持つ。skipped と exhausted の行にはない。
    - N は `WaylandHostWindow` の commit の番号。frame を求める commit を、バッファの有無を問わず 1 から数える。窓を開いたときの最初の commit と、失敗した commit は数えない。
    - host.rs の trace の `host frame done commit=N` と、debug の `dropped a stale host frame done commit=N latest=M` の N と同じ番号。
    - `seq` は commit のない試みも数えるので、`host_commit` とずれる(例: skipped の `seq=2` の後の `seq=3 … outcome=bufferless work_at_done=0 host_commit=2 wakeups=0`)。
    - TTY の行にはない(`FrameLog::frame` のまま)。e2e の読み手は `stats_log::parse_nested`(`NestedFrameLine { frame, host_commit }`)。
  - TTY ではさらに `vblank_seq`、`in_fence`、`needs_sync`。

## ネストバックエンドの設計

### ホストに求めるもの

| 区分 | グローバル |
|---|---|
| 必須 | wl_compositor ≥ 4(damage_buffer。v4 で bind する)、xdg_wm_base、zwp_linux_dmabuf_v1 ≥ 4(feedback)、wp_fractional_scale_manager_v1、wp_viewporter、wl_output(すべてを min(host, 4) で bind する。後から来るものも) |
| あれば使う | zxdg_decoration_manager_v1 |
| 使わない | wl_shm(CPU の経路はない)、wl_seat(入力は M2)、wp_presentation(M2)、wp_linux_drm_syncobj_manager_v1(M2)、fifo / commit-timing |

- wl_output を bind するのは可視性のためである。wlroots は、bind した wl_output にしか wl_surface.enter を送らない(`~/git/wlroots/types/wlr_compositor.c:1104-1124`)。bind しないと enter が届かず、窓は常に非表示の扱いになり、約 1 Hz に間引かれる。
- fractional-scale と viewporter を必須にした理由は、「この計画で裁定したこと」に書いた。ないホストでは終了コード 5 で、欠けたグローバルを表示して終わる。

- このマシンの Wayfire 0.11.0(wlroots 0.20.2)は、必要なものをすべて持っている(`target/scratch-globals` で確認。サーフェスは作っていない)。
  - dmabuf v4 の feedback は main_device が 226:128(`/dev/dri/renderD128`)で、tranche は 1 つ(flags 0)、形式表は 318 項目。
  - XR24 / AR24 の修飾子: LINEAR、X_TILED、4_TILED、RC_CCS、MC_CCS、RC_CCS_CC。
- headless sway 1.12 も同じものを持っている(dmabuf は v5)。
- dmabuf がない、または共通の形式がない場合は、終了コード 5 で終わる。両方の形式の集合を表示し、代わりの経路は持たない。

### 起動の順序(`app::nested::run`)

0. **シグナル源を作る。** `Signals::new(&[SIGINT, SIGTERM, SIGCHLD])` を、スレッドを作りうるどの処理(Mesa / ANV、GBM、validation layer)よりも先に作る。以後に作られるスレッドは、このマスクを受け継ぐ。
1. **ホストに接続する。** `HostConnection::connect_to_env()` を、自分の listening socket を作るより前に呼ぶ。自プロセスの環境は変えない。
2. **GPU を開く。** `GpuDevice::open(DeviceOptions { node: caps.formats.main_device(), .. })`。ホストの main device の render ノードに一致する装置を、VK_EXT_physical_device_drm で選ぶ。
3. **レンダラを作る。** `koke_render::Renderer::new` → `VkRenderer::new(policy)`。
4. **ホストへの形式を決める。**
   - アロケータ: `DmabufAllocator(GbmAllocator::new(GbmDevice::new(File::open(render ノード)?), GbmBufferFlags::RENDERING))`。DRM のスキャンアウトと同じ「GBM で確保 → Vulkan に import」の経路である。
   - 手順: `host_candidates(host ∩ vk.render_formats())` → `probe_imports` → `choose_host_format`。
5. **サーバ側を作る。** `Display<State>` と State を作る。dmabuf のグローバルの feedback は、main device が renderD128、形式が `vk.dmabuf_formats()` で、描画の tranche だけにする(スキャンアウトの tranche は送らない)。
6. **ホストのウィンドウを開く。** `open_window`:
   - title は「kokeWM nested」、app_id は `kokewm-nested`。xdg-decoration があれば、サーバ側の装飾を要求する。
   - 最初の commit はバッファなしで行い、configure を待つ。
7. **出力を作る。**
   - `NestedOutputDriver::new(..)`。
   - Smithay の Output(`nested-1`、make `kokeWM`、model `nested`)と `create_global`。mode と scale は `NestedOutputState::from_host(driver.geometry(), policy)` から決める。
   - `OutputRenderState::new(output, frame, vk.create_output_scene(..), NestedPresenter::new(..))`。
8. **クライアントを受け付ける。** listening socket(`kokewm-N`)、READY の行、`--run` のクライアントの起動(posix_spawn)。
9. **calloop の源を登録する。**
   - サーバの Display の fd、listening socket
   - `insert_host_source(.., |app| &mut app.host, NestedApp::on_host_events)`
   - 0 で作った Signals(SIGINT / SIGTERM は終了、SIGCHLD は回収)
   - ペーシングのタイマ、`--exit-after` のタイマ
   - GPU の完了の fd(submit のたびに 1 回だけの Generic 源を登録する)と、1 秒のアイドル maintain タイマ

### 形式と import の検査

- **wlroots 系のホストでは、`create_immed` の失敗は致命的である。** クライアントは INVALID_WL_BUFFER で殺される(`~/git/wlroots/types/wlr_linux_dmabuf_v1.c:383-397`)。回復できる `failed` が返るのは、非同期の `create` だけである。
- **ただし wlroots の既定の検査は、各プレーンの fd を main device の GEM handle に変えるだけ**で(`check_import_dmabuf`、同 `:208-228`、`:346-349`)、形式や修飾子を描画側が import できるかは見ない。Wayfire もこの既定を使う(`~/git/wayfire/src/core/core.cpp:105` → `~/git/wlroots/render/wlr_renderer.c:83-90`)。
  - したがって、同じデバイスの GBM バッファは wlroots ではほぼ必ず受理される。非同期 create の検査は、wlroots では**ほとんど何も保証しない**。
  - 実際の失敗は、ホストの描画側がテクスチャにできないことである。このとき wlroots は「Failed to upload buffer」とログを出すだけで(`~/git/wlroots/types/wlr_compositor.c:433-438`)、ウィンドウは黒いか古いままになり、kokeWM にはプロトコル上の合図が届かない。
- それでも非同期 create の検査は残す。安価で、実際に import を試すホスト(wlroots 以外)を守れるからである。
  - 起動時に候補の組ごとに 64x64 を確保し、非同期の `create` と roundtrip で受理を確かめる(`ProbeLedger`)。
  - 以後 `create_immed` を使ってよいのは、受理された組だけにする。
- **wlroots のホストでの本当の保証**は次の 4 つである。
  1. ホストの feedback の tranche は、ホストの描画側がテクスチャにできる形式から作られる(`wlr_linux_dmabuf_v1.c:1105`、`wlr_renderer_get_texture_formats`)。kokeWM はその tranche の中からしか選ばない。
  2. e2e で、修飾子ごとに grim の画像が模様と一致することを確かめる。ホストの描画は gles2(Wayfire と同じ iris の GL)と vulkan の両方にする。
  3. ユーザーが Wayfire で目視する。
  4. 表示が崩れたときのために、ユーザーは `--modifiers linear` で退避できる。
- Smithay の `GbmAllocator` の落とし穴:
  - 修飾子を指定した確保に失敗すると、リストに LINEAR か INVALID があれば、修飾子を指定しない確保に切り替わる(`SU/src/backend/allocator/gbm.rs:218-229`)。このとき、暗黙の修飾子のバッファが返りうる。
  - そこで `register_buffer` の前に、`dmabuf.format().modifier` が受理済みの集合に入っていることを確かめる。入っていなければ `UnprobedFormat` にする。
- 大きさの上限: ホストのテクスチャ上限などによる、大きさ依存の失敗を避けるため、buffer_px は 8192 と `ModifierInfo::max_extent` 以下に切り詰める(第 5 版: 縦横比を保って両辺を縮める。`HostGeometry::derive`)。
- 修飾子の段階は `--modifiers` で決め、クライアントの import と描画先の両方に効く。
  - 段階: LINEAR → +4_TILED → +RC_CCS → +RC_CCS_CC。MC_CCS は使わない。
  - GBM は、渡したリストの中から最良のものを選ぶ。

### 大きさとスケール

**ホストのスケール**(`backend::nested::geometry`)
- 使うのは、fractional-scale の preferred_scale だけにする。まだ届いていなければ 120(1.0)。
- 整数の値は当てにならないので使わない。Wayfire はスケール 1.5 の出力で、fractional では 180 を送る。一方、preferred_buffer_scale では 1 を送り(float を int に渡しているため: `~/git/wayfire/src/view/wlr-surface-node.cpp:650-653`、`~/git/wlroots/types/wlr_compositor.c:1267`)、wl_output.scale は 2 になる。
- fractional-scale と viewporter はホストに必須なので(「ホストに求めるもの」)、整数スケールの退避経路は持たない。

**バッファの大きさ**(`HostGeometry::derive`)
- 各辺を `Scale120::logical_edge_to_physical`(round half away from zero。fractional-scale-v1 の規定と同じ)で求める。
- viewport の destination はホストの論理サイズにし、`wl_surface.buffer_scale` は 1 のままにする。

**kokeWM の出力**(app 層の `NestedOutputState`)
- mode は buffer_px(物理ピクセル)、transform は Normal、scale は方針で決める。
  - `FollowHost` ではホストのスケールを使う。
  - `Fixed(s)` では s を使う。
- クライアントには、M1a では `wl_output.scale = ceil(scale)` が見える(Smithay の Output の既定。wl_compositor は v5)。fractional-scale をクライアントに出すのは M2。

**最初のフレーム**
- Wayfire が preferred_scale を送るのは、最初の commit でサーフェスが出力に入った後である。
- したがって最初の 1 フレームはスケール 1.0 で描き、その後で描き直す(想定済み)。

**変化したときの処理**
- driver が新しい `HostGeometry` を返したら、app が次を行う。
  1. `NestedOutputState::from_host` で新しい状態を求め、`invalidation(prev)` で理由を決める。
  2. `Output::change_current_state(mode, Normal, Scale::Fractional, (0,0))`
  3. 大きさが変わったらシーンを作り直し、`reconfigure(frame, scene, reason)` を呼ぶ。スケールだけなら `invalidate_render_state(ScaleChanged)` を呼ぶ。
  - 第 6 版: 以前の手順 4「提示部の `resize`」はなくした。`NestedPresenter` は present のたびに Output の mode に従う。`OutputRenderState::reconfigure` はフレームの mode、transform、スケール、位置を Output に書くので、`reconfigure` を呼ぶ場合は手順 2 がその中で行われる(スケールだけの変化で `invalidate_render_state` だけを呼ぶ場合は、手順 2 を app が行う)。
- Smithay のダメージトラッカーは、スケールだけの変化では全面ダメージにしない(`SU/src/backend/renderer/damage/mod.rs:671-686`)。そのため無効化は必須である。
- 第 5 版: `DriverUpdate.geometry` が Some なら、`NestedOutputState` が変わらなくても(`invalidation(prev)` が None でも)全面のダメージを足す。論理サイズだけが変わり、buffer_px とスケールが同じになる場合がある(スケール 24/120 で論理 100 と 101 はどちらも 20 px。大きさの上限でも起きる)。ダメージを足さないと present が Skipped になり、configure の大きさがサーフェスと違うので `bufferless_ack()` も None で、configure が ack されず、Wayfire のリサイズのトランザクションが待つ。

**refresh**
- M1a では 60 Hz で固定する。追従は M2 で presentation と一緒に行う。

### configure と ack

- ack は、configure を受け取った時点では送らない。**その大きさのバッファを載せた commit の中で**送る(`WindowState::plan_commit`)。
  - Wayfire のリサイズのトランザクションは、ack と commit を待つ(`~/git/wayfire/src/view/xdg-shell/xdg-toplevel.cpp:56-62, 170-178`)。
  - wlroots の Wayland バックエンドも、commit の直前に ack する(`~/git/wlroots/backend/wayland/output.c:780-903`)。
- commit までに configure が複数来たら、最新の serial だけを ack する。
- 最初のバッファの commit には、必ず最新の serial を入れる。xdg-shell は、初回の configure に ack してからバッファを付けることを求めている。
- 大きさ 0 の configure では、直前の大きさ(初回は `--nested-size`)を使う。sway は最初に 0x0 を送り、タイル後の大きさは最初のバッファの後に送る。
- **reducer の規則**(`WindowState`):
  - 保留中の configure は、到着順の列 [(serial, 論理サイズ)] にする。論理サイズは到着時に決める。
  - 照合は論理サイズで行う。バッファ付きの commit なら viewport の destination、バッファなしの commit ならサーフェスの今の論理サイズと比べる。
    - buffer_px では比べない。configure と commit の間に preferred_scale が変わっても(Wayfire は最初の commit の後に送る)、ack が止まらないようにするため。
    - xdg-shell の ack は、論理的な窓の大きさについての約束である。
  - ack を送ったら、列の中で到着順にその serial 以前のものをすべて捨て、last_acked を記録する(`committed` / `bufferless_committed`)。
    - wlroots は、ack した serial より古い configure を破棄し、知らない serial への ack を致命的なエラーにする(`~/git/wlroots/types/xdg_shell/wlr_xdg_surface.c:77-99`)。
    - 捨てないと、大きさの合わなかった古い serial が列に残る。後で同じ大きさに戻ったとき、バッファなしの commit でその serial に ack してしまい、ホストに接続を切られる。
  - serial は数値ではなく到着順で比べる(u32 は一周しうる)。
- configure を受けたら、frame done を待っていても描く(`on_configure`)。
- **状態だけの configure**(activated や tiled の変化で、導いた大きさが今のバッファと同じ)にも ack する。
  - 描くものがなく `Skipped` になったときは、`commit_without_buffer(Some(serial))` で送る。
  - これをしないと、アイドルの kokeWM ウィンドウでは Wayfire のトランザクションが `current.configure_serial >= target_configure` を満たさず、毎回 100 ms のタイムアウトまで待つ(`xdg-toplevel.cpp:55-63, 170-178`、`~/git/wayfire/metadata/core.xml:75-79` の `transaction_timeout` 既定 100)。

### 1 フレームの流れ

app が `OutputRenderState::present(&mut vk, &snapshot, driver.commit_plan())` を呼ぶ。その中で view と要素列を作り、`NestedPresenter::present(view, elements, plan)` が次を行う。

0. 第 6 版: ダメージトラッカーの今の mode からバッファの大きさを決め、`chain.resize` する(同じなら何もしない。mode がなければ `PresentError::Render`)。
1. `chain.acquire(&mut host)` で、スロット、age、登録済みの `HostBufferId` を持つ `HostLease` を得る。
   - None なら `PresentError::SwapchainExhausted` を返す。これはペーシングの通常の状態で、エラーのログは連発しない。
2. `let mut fb = r.bind(lease.dmabuf())?; let res = damage.render_output(r, &mut fb, age, elements, CLEAR)?;`
3. `res.damage` が None なら `Skipped` を返す。lease を捨てればスロットは空きに戻る。
4. それ以外なら `host.commit_buffer(id, HostCommit { damage, plan })` を呼ぶ。
   - damage は `res.damage` で、transform が Normal なので Physical がそのままバッファ座標になる。
   - damage は buffer age で累積した修復範囲なので、「前のフレームからの変化」より広いが、多めに送るのは正しい。
5. `chain.submitted(lease)` を行い、`R::completion_point(&res.sync)` で点を取って `Submitted { point }` を返す。
- 第 6 版: 実装では、点を 4 の commit の前に取り(なければ `NonExportableRenderFence`)、damage は出力の transform で buffer 座標に写す。点がないか commit が失敗したら、全バッファの age をリセットしてエラーを返す(描いたフレームがダメージトラッカーの履歴に入ったため)。このとき点は捨てる(M1a では HostLost で終わるので許容。M2 で点を運ぶ)。

その後、app が次を行う。
- `driver.after_present(kind, &plan, now)` を呼ぶ。
  - Committed なら ack を確定する。
  - Skipped なら、状態だけの ack をバッファなしの commit で送る。送ったら `driver.bufferless_committed(ack)` を呼ぶ。
  - Exhausted なら release を待つ。
  - 第 6 版: Failed(`PresentError::Render`、`Allocate`、`NonExportableRenderFence`)なら、保留を残してタイマから再試行する(「1 回の描画(ネスト)」の 5)。
- `FrameOutcome::Submitted { point, client_buffers }` なら、`in_flight.defer(point, client_buffers)` を行う。第 7 版: `CompletionWatch::hold_until`(`ClientBuffersInFlight::hold`)。失敗したフレームも `FrameError::hold_point` の点まで持つ。

**同期**
- 描く前の待ちも、描いた後の fence の付与も、koke-gpu の submit が自動で行う(ADR-015)。
- CPU は待たない。commit は submit の直後に行い、ホストは implicit fence を待つ。
- スパイクで、sync_file はエクスポートの時点では readable でなく、`IMPORT_SYNC_FILE` 後の dmabuf の poll も完了までは readable でないことを確認した。つまり描画は本当に非同期で、implicit sync の相手には kokeWM の fence が見える(`run2.log`)。

### ペーシング(`HostFrameClock`)

**基本**
- 描くのは、damage があり、frame done を待っていないときだけにする。
- commit したら frame done を待つ。
- ホストの frame done で `send_client_frames` を出す。kokeWM のクライアントの frame callback は、ホストの frame done で駆動する(wlroots / sway と同じ方式)。damage が残っていればもう一度描く。

**特別な場合**
- **余分な frame done**: Wayfire は、トランザクション中や、どの出力にも見えないときに、frame done をすぐに送る(`~/git/wayfire/src/view/wlr-surface-node.cpp:336-355`)。そこで待っていないときの frame done も受け付ける。
  - 第 7 版(S2 の Wayfire の実行とソースの読み直し、Wayfire 4c34a7bf): 「すぐに送る」のはトランザクションの経路(`xdg-toplevel.cpp:62, 177` の `send_frame_done(true)`。見える出力がなければその場、あれば次の vblank)と、ノードを作ったときの 1 回(`:207`)だけ。ふだんの frame done は、面が見えている出力ごとのフレームで届く(`compute_visibility` が重なる出力にだけ `on_frame_done` をつなぐ。`:530-551`)。したがって、最小化や覆われて見えない面には、トランザクションの外では frame done が来ない見込みで、そのときは飢餓(1 秒)で約 1 Hz になる(ログでは未確認)。
  - 第 7 版(CP3 の Wayfire の確認で改めた): 最小化の間は frame done が来ないことを実ホストで確かめた(10.76 秒で 0)。約 1 Hz は飢餓による。ワークスペースの移動でも同じ(leave は来ない)。
  - 第 7 版: **面が 2 つ以上の出力に見えていると、frame done はそれらの出力のフレームの合算で届く。** S2 の Wayfire の実行で、DP-2(143.92 Hz)と DP-4(60 Hz)にまたがった間は 205–211/s、間隔 1–9 ms だった。P1(frame done 1 回に commit 1 回まで)は保たれるが、どの出力が表示できるより多く描き、クライアントの frame callback も不規則になる。M1a はこれを受け入れる(上限は付けない)。M2 の RepaintScheduler は、またいだ窓に使う出力のクロックを 1 つ選び、done の間隔から refresh を推定しない(合算で多めに出る)。CP3 の確認で改めた: Wayfire(`remove_output_limits = false`)では窓は 1 つの出力に属するので、合算は move-drag の間(全出力に enter する)にだけ起きる(152–161 回/秒。S2 の 205–211 回/秒もドラッグの間)。
- **古い frame callback**: configure で commit を重ねると、ホストは 1 回のフレームで callback を 2 つとも done にする。host.rs は最新の commit の callback の done だけを FrameDone にするので、1 回のホストのフレームで FrameDone が 2 回になることはない。
- **非表示**: どの出力にも入っていないときは、commit を約 1 Hz に間引いて空回りを防ぐ。可視性は、bind した wl_output への enter / leave と、出力の global_remove から得る。
  - 第 7 版: Wayfire の enter は「画面に出ている」証拠にならない。render instance を作るときに enter を送るので、ドラッグの間は窓と重ならない出力にも enter する(S2 の実行で HDMI-A-2 に enter した)。したがって enter / leave による可視性は「見えているかもしれない」の控えめな近似で、間引きには安全側に働く。見えないのに entered のままの面(覆われた、別のワークスペース)は、frame done が来ないので飢餓で約 1 Hz になる。CP3 の確認で改めた: 別のワークスペースはそのとおりだった。覆われた面には、Wayfire の既定(`enable_opaque_region_damage_optimizations = false`)では frame done が出力の頻度で来続け、kokewm とクライアントは全速で描く(M1a では受け入れる。M2 で別の信号を探す)。Wayfire は `xdg_toplevel` の `suspended` を送らない(`set_suspended` の呼び出しがない)ので、v6 の bind は非表示の検出に役立たない。
- **飢餓**: 1 秒間 frame done が来なければ、frame done が来たものとして扱う。
- **何も描かないとき**: クライアントが frame callback を要求しているのに描くものがないときは、`commit_without_buffer` でホストの frame callback だけを要求する。状態だけの ack が保留中なら、それも載せる。

**不変条件**(proptest で確かめる)
- frame done から次の frame done までの commit は、configure への応答を除いて 1 回以下。
- 待っている間の damage は、ちょうど 1 回の描画にまとまる。
- アイドル中は何もしない。
- 状態だけの configure は、描画の有無に関わらず、次の commit までに ack される。
- ack した serial は、到着順で真に増える。
- ack する serial は、必ず保留中の列にある(wlroots の configure_list と同じ模型で確かめる)。

### バッファの寿命

- スロットは、ホストの `wl_buffer.release` まで保持する(`HostLease` の Slot を `in_flight` へ move する)。
  - Smithay の X11 バックエンドは、present の直後にスロットを手放して release を待たない(`SU/src/backend/x11/surface.rs:92-120`)ので、真似しない。
  - wlroots の Wayland バックエンドも、release の後でだけバッファを再利用する(`~/git/wlroots/backend/wayland/output.c:317-332`)。
- release の後にホストの GL の読み取りが残っていても、次に描く前の `EXPORT_SYNC_FILE(WRITE)` の待ちで守られる。
- SLOT_CAP は 4 である(`SU/src/backend/allocator/swapchain.rs:17`)。ホストが 2 つ持ち、1 つが描画中のときは、空きが 1 つしかない。

### 終了

- `CloseRequested` なら、ループを止めて終了コード 0 で終わる。
- SIGINT / SIGTERM でも、同じ正常終了の経路を通る。
- ホストのソースのエラーや切断は `HostLost` とし、終了コード 5 で終わる。
- 終了時に `--run` の子のプロセスグループへ SIGTERM を送る。
- 第 7 版: 終了の手順は「段階 3 の実装で確定したこと」の「CP3 のレビューと修正」の `Runtime::exit`(listen をやめる → 子に SIGTERM → クライアントを殺して記録した id ごとに dispatch → 0 の dispatch → `let_go_at_exit` → キャッシュの掃除 → クライアント単位の台帳 → 出力を捨てる → 出力単位の台帳 → デバイス)。listen の後のすべてのエラーもこの手順を通る。
- M2 以降は、終了する代わりに出力を外すことを検討する。

## Smithay アダプタ

`target/scratch-adapter-gat` の型検査(Smithay 928d4a9、features: wayland_frontend、desktop、backend_drm、backend_gbm)で、次の組み合わせがコンパイルできることを確かめた。

- 出力単位の view(`OutputRenderer<'a>`)が `ImportAll` の blanket impl を満たす。
- `Window::render_elements` が作る `WaylandSurfaceRenderElement<OutputRenderer<'_>>` を、`OutputDamageTracker::render_output` にも `DrmCompositor::render_frame` にも渡せる。

ただし、これは具体的な型だけの検査である。汎用の継ぎ目の形は、第 4 版で `target/scratch-review-arch`(`mod seam`)で別に確かめた。範囲は、汎用の `OutputRenderState::present` と、DRM の提示部の本体まで。段階 0 で、ネストの提示部の本体も含めて `target/scratch-seam` で確かめ直す。

第 2 版では、Smithay のトレイトを `OutputRenderer<'a>` にだけ実装する。VkRenderer 側に Smithay のトレイトが要る箇所はない。
- `DmabufFeedbackBuilder` と `DrmCompositor::new` には、固有メソッドの `main_device` / `render_formats` / `dmabuf_formats` を渡す。
- 遅延 import は、`DmabufImporter` の固有メソッドで行う。
- 要素の構築と提示は view で行う。

### トレイトの実装(すべて `OutputRenderer<'a>`)

| トレイト | 実装 |
|---|---|
| RendererSuper | `Error = VkSmithayError`、`TextureId = VkTexture`、`Framebuffer<'b> = VkFramebuffer<'b>`、`Frame<'f, 'b> = VkFrame<'f, 'b>`。出力ごとの view は同じ型と同じ `ContextId`(VkRenderer が 1 つ持つ)を使う。RendererSurfaceState は TextureId に downcast するので(`SU/src/backend/renderer/utils/wayland.rs:321-326`)、型か ID が違うと出力ごとに再 import が起きる |
| Renderer | `context_id` は VkRenderer の値。`upscale_filter` / `downscale_filter` は、テクスチャの DrawOp のフィルタに使う。`debug_flags` は保存して返す(DrmCompositor が保存と復元をする)。`render(fb, size, transform)` は大きさを検査したうえで `scene.history.begin()` を呼ぶ。`wait(sync)` は export した fd を次の submit の wait semaphore に積み、fence がなければ Ok、エクスポートできなければ `NonExportableSync` を返す。CPU は待たない。`cleanup_texture_cache` と `invalidate_caches` は VkRenderer のキャッシュに必ず委譲する(既定の実装は何もしない)。2 つの契約は違う(`SU/src/backend/renderer/mod.rs:446-461`)。`cleanup_texture_cache` は `sweep()` で、元のバッファが消えたものだけを外す。DrmCompositor は、ダメージのないフレームとスキャンアウトだけのフレームでこれを呼ぶ(`SU/src/backend/drm/compositor/mod.rs:2257, 2351`)。`invalidate_caches` は `dmabuf_textures`、`dmabuf_targets`、`surface_textures` を空にし、元のバッファが生きているものも捨てる。どちらも、画像は通常どおり retire を通る |
| Frame | 変換は `frame_ops` に任せる(Smithay の Physical → Framebuffer に 1 回だけ。第 5 版: `space.render_transform.transform_rect_in(r, 物理サイズ)` で置く。これは wl_output の transform での koke-geom の `inverse_transform_rect_in` と同じ)。`clear` はブレンドなし。`draw_solid` は乗算済みの色で ONE / ONE_MINUS_SRC_ALPHA。ダメージは dst.loc だけずらし、dst に切り詰める(`SU/src/backend/renderer/gles/mod.rs:2800-2805`)。`render_texture_from_to` は、Smithay の `build_texture_mat`(`gles/mod.rs:3301-3341`)と同じテクスチャ座標の写像に Y_INVERT を合成し、不透明な部分と半透明の部分に分ける。src やテクスチャの大きさが空なら何もしない。描いた範囲は `drawn` に集める |
| Frame::wait | `Renderer::wait` と同じ意味。export した fd を recorder の wait に積み、エクスポートできなければ `NonExportableSync`(`SU/src/backend/renderer/mod.rs:350` は Renderer::wait(`:437`)とは別の必須メソッド)。第 6 版: 両方が `fence_to_wait` を共有する。到達済みの点と自分のフレーム(`VkFence`)は待たず、それ以外は `SyncFile::try_from_fd` で確かめる(違えば `Sync`)。`Renderer::wait` の fence は、それを待つフレームの submit が成功するまで保留に残り、完了済みのものはフレームの開始で捨てる |
| Frame::finish | 1. `drawn` の和集合を取る。2. `coverage::check` で判定する。シーンの中身が不明なのに和集合が出力全面を覆わない場合は、submit せずに `Err(IncompleteSceneRepair)` を返す。チケットは捨てるので、次も不明のままになる。Smithay 側も自分の状態を捨てる(`damage/mod.rs:969-974`)。3. それ以外は `recorder.finish(EncodeDamage)` を呼ぶ(和集合。全面なら Full)。4. 成功したら `commit_drawn(ticket)` し、`SyncPoint::from(VkFence)` を返す。**`SyncPoint::signaled()` は返さない**。返すと needs_sync が true になる(`SU/src/backend/drm/compositor/frame_result.rs:59-66`)。finish せずに Drop した場合は、記録を捨ててチケットも捨てる。第 6 版: 検査は `SceneFrame::check` → submit → `CheckedSceneFrame::commit` の型で強制する順序。submit が成功したときだけ VkRenderer の保留中の待ちを消す。失敗した submit でも koke-render の保留中のアップロードは残る(CP2 のレビューで直した) |
| Fence(VkFence) | `is_signaled` は poll。`wait` は poll(テストとメインスレッド以外だけ)。`is_exportable` は常に true。`export` は dup を返し、既に完了していれば None を返す(DrmCompositor の IN_FENCE_FD = -1 になり、正しい)。Rc もデバイスも持たないので Send + Sync。`point()` を持ち、`PresentRenderer::completion_point` が downcast で取り出す。第 6 版(GPU-8): `export` は未完了のまま dup に失敗したときも None(IN_FENCE_FD -1 になり正しくない)。ネストは export しない。段階 4 の DRM の提示部は `export` だけに頼らない |
| Bind<Dmabuf> | `dmabuf.weak()` でキャッシュを引き、なければ `import_target`(描画先用の恒等 swizzle の view)。キャッシュに強い Dmabuf を持たない(import は fd を dup する)。`supported_formats()` は `Some(render_formats)` |
| ImportMem / ImportMemWl | 形式は ARGB / XRGB / ABGR / XBGR8888(X 形式は `opaque` で α を ONE にする view)。`import_shm_buffer` では、サーフェスの data_map に置いたトークン(`get_or_insert_threadsafe`。静的な AtomicU64 から作る `Arc<u64>`。レンダラは Weak を持つ)で、永続する shm テクスチャを引く。大きさか形式が変わったら作り直し、同じならダメージの矩形だけをアップロードする。memcpy はすぐ行うので、shm のプールはすぐ解放できる。サーフェスが None なら、キャッシュしない 1 回きりのテクスチャにする。第 6 版: プールは `/proc/self/mem` の位置指定の読みで写し(unsafe を避けるため。2026-09-30 のユーザー決定、ADR-014 の追記 1)、更新ではダメージを覆う行だけを読む。CP5 の候補 2(2026-10-01): `/proc/self/mem` の読みをやめ、`ShmBuffer::copy_rows` が `with_buffer_contents` の中で、監査した unsafe の copy 1 か所で写す(ダメージを覆う行だけなのは同じ。段階 5 の 12)。切り詰められたプールは `BadMap` で、Smithay がクライアントに `wl_shm` の `invalid_fd` を送って切る |
| ImportDma / ImportDmaWl | WeakDmabuf のキャッシュ。形式と修飾子を `formats.sample`(方針で絞り済み)と照合してから `import_texture` する。ImportDmaWl は既定の実装のまま。ImportAll は blanket impl から得る |
| ExportMem | `#[cfg(feature = "testkit")]` のときだけ実装する。`copy_framebuffer` は読み戻しを submit して待つ(テストでは待ってよい)。第 6 版: bind した dmabuf を RenderTarget として import し直して読む(最大 10 秒)。テクスチャは読めない |
| PresentRenderer / OutputViewSource | kokewm-core の output のトレイト。`completion_point` は `sync.get::<VkFence>()` から点を取る |
| EffectRenderer | M1a では実装しない(M1b の分割描画ゲートで足す) |

### キャッシュ

- **掃除のタイミング**: `cleanup_texture_cache()`、`render()` の最初、app のアイドル maintain タイマ(`VkRenderer::sweep_caches`)の 3 か所で行う。
  - DrmCompositor が掃除するのは、ダメージのないフレームとスキャンアウトだけのフレームだけなので、アイドルタイマでの掃除が必要になる。
- **ImportCache**: `ImportCache<V> { map: HashMap<WeakDmabuf, (V, Tracked)> }`。`sweep()` は、`is_gone` になったものを外す。
- **SurfaceTextureCache**: `HashMap<u64, (Weak<u64>, VkTexture)>`。トークンの Weak が消えたものを外す。
  - 第 5 版: `SurfaceTextureCache<V>` と汎用にし、map は `HashMap<u64, (sync::Weak<u64>, V, Tracked)>`。トークンは `SurfaceTextureToken`(`Arc<u64>`。`get_or_insert_threadsafe` で置くので `sync::Weak`)。API は `ImportCache` と同じ `new` / `get` / `insert` / `sweep` / `clear`。
- **台帳のキー**: `vk_smithay.dmabuf_cache`、`vk_smithay.target_cache`、`vk_smithay.surface_textures`(件数のみ)。キャッシュの保持と retire の遅れを区別するためのもの。定数は `vk_smithay/cache.rs` に置く(第 5 版)。

### SceneHistory とシーンの描画範囲

- ADR-011 の「最初の実装」の安全側の規則を使う。Smithay が Frame に渡す clear と描画の範囲の和集合を、シーンの描画範囲にも、encode の範囲にも使う。
  - M1a では `scanout_encode_damage` は使わない。
- Smithay の `Renderer::render` にはダメージが渡されないので、`begin_frame(element_damage, ..)` は呼べない。代わりに `SceneHistory::begin()` を足し、シーンの中身が既知か不明かだけを受け取る(ADR-011 追記)。
- チケットは `OutputScene` の中で閉じるので、出力の間で取り違えは起きない。M0 で後回しにした「FrameTicket を SceneHistory に結びつける」は不要になった。

## app 層の配線

### 出力ごとの描画状態と `invalidate_render_state`

- `OutputRenderState<S, P>` は、次の 5 つを持つ。
  - Smithay の Output
  - `OutputFrame`(koke-geom)
  - シーン `S: OutputSceneOps`(本番は `OutputScene` = FP16 のシーンと SceneHistory、テストは `FakeOutputScene`)
  - `RenderEpoch`
  - 提示部 `P: OutputPresenter`
- `invalidate_render_state(reason)` は次の 3 つを必ずまとめて行う(ADR-011 決定 6)。1 つでも欠けると正しさが崩れる。
  1. `scene.invalidate()`
  2. `epoch.advance()`(M4 のブラー要素の Id を付け替える。M1a では該当する要素はない)
  3. `presenter.reset_buffer_ages()`
- シーンと提示部がトレイトなので、この 3 つの組は GPU なしの L2 テストで確かめられる。GPU テストは確認用として残す。
- 呼ぶ場面:
  - 大きさの変化(シーンの再作成を伴う)
  - スケールの変化
  - 描画のエラー(第 6 版: `IncompleteSceneRepair` を含むすべての `PresentError::Render`。`OutputRenderState::present` が自分で呼ぶ。C9)
  - TTY のセッション復帰
  - 将来: スキャンアウトから合成への復帰、デバイスの再構築
- 理由は `tracing::debug!` に残し、koke-render には渡さない。

### クライアントのバッファを GPU 完了まで保持する

- Smithay は、`Buffer` の最後の複製が drop された時点で wl_buffer を release する。GPU がまだ読んでいても待たない(`SU/src/backend/renderer/utils/wayland.rs:68-80`)。
- そこで `FrameOutcome::Submitted { point, client_buffers }` なら、`in_flight.defer(point, client_buffers)` を行う。
  - `in_flight` の型は `Retirement<Vec<Buffer>>`。第 7 版: `app::in_flight::ClientBuffersInFlight`(`hold` と `release_completed`)を `app::completion::CompletionWatch` が持ち、`hold_until` で積む。
  - 点は、そのフレームの fence から直接取る(`PresentRenderer::completion_point`)。「提示の直後の `last_submitted`」という暗黙の順序には頼らない。
- GPU の完了(fence の readable かアイドルタイマ)で `take_completed(gpu.completed())` を取り出して drop する。
- 台帳: `app.client_buffers_in_flight`。
- wlroots も、テクスチャを最後に使ったコマンドバッファが終わるまで、バッファのロックを保持する(`render/vulkan/texture.c:191-225`)。

### サーバのグローバル(M1a で kokeWM が広告するもの)

**通常のグローバル**
- wl_compositor(v5)、wl_subcompositor、wl_shm、xdg_wm_base
- zwp_linux_dmabuf_v1 v4 以上: main device は renderD128、描画の tranche だけ
  - weston-simple-dmabuf-feedback は、スキャンアウトの tranche に XRGB8888 以外の形式がないと assert で落ちる。スキャンアウトの tranche がなければ、描画の tranche に XRGB8888 があることを要求する(weston `clients/simple-dmabuf-feedback.c:1325-1346`)。
- wl_output と xdg-output

**存在だけのグローバル**
- capability のない wl_seat v≥5 と、no-op の wl_data_device_manager v3。
- foot は、wl_data_device_manager、v5 以上の wl_seat、wl_output がないと起動しない(foot `wayland.c:1834-1863`)。GTK4 は wl_data_device_manager を必須にしている(`gdk/wayland/gdkdisplay-wayland.c:843-852`)。
- 入力、フォーカス、選択の動作は M2 で作る。

**xdg の要求**
- fullscreen の要求には、Fullscreen の状態と出力の論理サイズで configure を返し、(0,0) に置く。
- maximize の要求には、Smithay の既定どおり configure を返す(`SU/src/wayland/shell/xdg/mod.rs:1130-1140`)。

**配置**(M2 の FloatingPolicy に置き換える)
- 最初のウィンドウは (0,0) に置き、2 つ目以降は論理 32px ずつずらす。
- はみ出したら (0,0) に戻す。後から map したものほど前面に置く。

**出力への出入りの通知**
- マップ時と出力の再構成時に、全ウィンドウについて `SpaceElement::output_enter` を呼ぶ。M1a の出力は 1 つ。
- クライアントは、wl_surface.enter で知った wl_output.scale(ceil)で描く。wl_compositor が v5 なので preferred_buffer_scale は送らない(`send_surface_state` は使わない)。

### 遅延要求と implicit sync の blocker

**dmabuf の import**
- `DmabufHandler::dmabuf_imported` では、`Deferred.dmabuf_imports` に積むだけにする。
- dispatch の後に、実行部が `process_deferred(d, &mut vk_importer, &loop_handle)` を呼ぶ。`VkRenderer::import_dmabuf` を試し、`notifier.successful::<State>()` か `failed()` を呼ぶ。
- testkit の Fixture は、同じ `process_deferred` をフェイクの importer で呼ぶ。create_immed で失敗したクライアントは、Smithay の規定どおり殺される。
  - 注(2026-11-19、M7 の普段使いの直し 3。judgment-log 120.8 の J-8169、J-8170): `failed()` で答える(create_immed なら殺される)のはクライアントのものの拒否だけ。kokeWM が使えないバッファは `successful` で答え、描くときは不透明の黒。
  - 第 5 版: Mesa のように create_immed の直後に params を destroy するクライアントも切断されることを確かめた(`rejected_create_immed_with_discarded_params_disconnects_client`)。

**implicit sync の blocker**(第 5 版で改めた。実装は `app::implicit_sync`)
- 初版の案: `new_surface` で pre-commit hook を付け、保留中のバッファが dmabuf なら Smithay の `generate_blocker(Interest::READ)` を呼び、`Ok((blocker, source))` なら `add_blocker` して source を `Deferred.readiness` に積み、`AlreadyReady` なら何もしない。コールバックは `blocker_cleared` を呼ぶ(anvil と同じ方式: `anvil/src/shell/mod.rs:117-170`、`SU/src/backend/allocator/dmabuf.rs:582-625`)。
- **この案は使わなかった。** Smithay の `DmabufSource` は Dmabuf 自身のプレーンの fd を登録するので、同じバッファへの 2 つ目の待ち(2 つのサーフェス、1 つのサーフェスへの 2 回の commit)が epoll の EEXIST で失敗し、commit が永久に止まった。
- 実装: kokeWM 自身の 1 回きりの calloop の源 `FenceWait`。
  - pre-commit hook は、保留中のバッファが dmabuf で、どれかのプレーンがまだ readable でなければ、`FenceBlocker` を `add_blocker` し、`FenceWait` を `Deferred.readiness` に積む。すでに readable なら何もしない。
  - `FenceWait` は、まだ readable でないプレーンの fd の dup ごとに `Generic`(OneShot)を 1 つ持つ(登録が fd の番号を共有しない)。さらに、クライアントの離脱のパイプの dup の `Generic` と、`FenceRelease`(`ClientId` と、自分の `FenceBlocker` の `Arc<AtomicBool>`)を持つ。
  - 全プレーンが readable になると源は `FenceRelease` を返す。コールバックは旗を立て、`display.backend_handle().get_client_data(id)` を `ClientState` に downcast して `blocker_cleared` を呼ぶ。
  - `ClientState` は CLOEXEC | NONBLOCK のパイプを持ち、`ClientData::disconnected` で 1 バイト書く。これでそのクライアントの待ちはすべて、適用せずに終わる。待ちは `Client` ではなく `ClientId` を持ち、Dmabuf も持たないので、切断したクライアントの状態を生かし続けない。create_immed で pipe の fd を送り続けて fd を固定させる攻撃も、切断で終わる。
  - 登録か fd の dup に失敗したら、commit をすぐに通す(fail open。anvil と同じ)。登録の失敗では、源から release を取り戻して idle で適用する。
  - 第 7 版(CP3 の修正 F7 と F29): 登録の失敗の idle には即時のタイマを添えてループを起こす。pre-commit hook は、まず commit を数える(transaction を積む commit だけ。同期 subsurface の commit は数えない。止められた surface の木ごとに `MAX_TREE_COMMITS_WHILE_WAITING` = 32、クライアント全体でいちばん古い保留中の待ちから `MAX_CLIENT_COMMITS_WHILE_WAITING` = 1024。超えたら `Client::kill` で切断)。次に、同じクライアントの同じバッファ(WeakDmabuf)の待ちがあれば、その release の旗を共有する `FenceBlocker` を足すだけで fd は dup しない。なければ、全プレーンが dma-buf(`fstatfs` の `DMA_BUF_MAGIC`)で、どれかがまだ readable でないときだけ `FenceWait` を作る。まだ readable でないプレーンの fd の dup は、保留中のバッファごとに 1 組。pipe などの dma-buf でない fd は待たない(遅延 import は flood された dispatch が終わってから拒むが、その間も待ちは作られない)。待ちの記録は `app::client::fences::PendingFences`(`ClientState` の中)。
  - `PendingReadiness` は `{ source: FenceWait }`。`process_deferred` の署名は変えない。台帳のキー `app.fence_waits` で、生きている待ちを数える。
- drm-syncobj の acquire の blocker は M2 で作る。

### 1 回の描画(ネスト)

1. クライアントの commit → `state` が damage を記録 → `driver.on_damage(now)`
2. `render` の判定が出たら、calloop の idle で 1 回にまとめて `render_output()` を呼ぶ。第 7 版: 実装はループの各反復の終わりに描く(1 反復で最大 2 回。「段階 3 の実装で確定したこと」の app)。
3. `render_output()`: `let plan = driver.commit_plan(); let snap = state.scene_snapshot(); let r = ors.present(&mut vk, &snap, plan.clone())`
4. 結果に応じて処理する。
   - `Submitted`: `in_flight` に積み、完了の fd を登録し、統計を書き、`driver.after_present(Committed, ..)` を呼ぶ。
   - `Skipped`: `driver.after_present(Skipped, ..)` を呼ぶ。
   - どの判定から来たものでも、`BufferlessCommit` が `FrameOnly` か `Ack(serial)` なら `presenter.commit_without_buffer(ack)` を呼び、送れたら `driver.bufferless_committed(ack)` を呼ぶ。
   - `SwapchainExhausted`: `after_present(Exhausted, ..)` を呼ぶ。
5. `PresentError::Render` なら `invalidate_render_state(RenderError)` を呼ぶ。
   - `IncompleteSceneRepair` の場合も同じで、次のフレームで回復する。
   - 第 6 版(C9): この無効化は `OutputRenderState::present` が自分で行う(どの Render の失敗でも、エラーの鎖を warn に残す)。app は呼ばなくてよい。
   - fence のエクスポートや付与の失敗(`SubmitError::FenceExport` / `FenceAttach`)も同じで、そのフレームは提示しない。
   - 第 6 版(CP2 のレビュー。CP2-CT-2): エラーごとに driver に何を伝えるか。
     - `PresentError::Render`、`Allocate`、`NonExportableRenderFence`: `driver.after_present(PresentResultKind::Failed, ..)`。保留中の仕事(damage、configure の ack)は残り、ペーシングのタイマから再試行する。待ちは最初が 16 ms で、連続した失敗のたびに倍にし、`STARVATION`(1 秒)を上限にする。再試行は frame done として数えるので、クライアントの frame callback は送られる(失敗し続ける出力でクライアントが止まらない)。第 7 版(T12): 再試行のタイマは、仕事(damage、クライアントの frame 要求、保留の configure)が残るときだけ置く。期限の過ぎた再試行は次のイベントで忘れ、仕事がなければ frame done として数えない。
     - ただし `PresentError::Render` の後は、再試行の前にデバイスを確かめる(M-DEVICE-LOST): `GpuDevice::maintain` / `completed` が `DeviceLost` を返したら、再試行せずにそのエラーの終了コードで終わる。
     - `PresentError::Host`: `HostLost` として終了コード 5 で終わる(「終了」)。
     - `DeviceLost`(submit や maintain から): 終わる(M1a はデバイスロストから復帰しない。ADR-014)。
     - app::nested は `NestedOutputDriver::consecutive_failures()` が上限(例えば 8)を超えたら、エラーの終了コードでセッションを終える(Committed か Skipped で 0 に戻る)。
6. frame done が来たら、その出力の全ウィンドウに `Window::send_frame(output, now, None, |_, _| Some(output.clone()))` を送る。
7. `Released(id)` が来たら、`presenter.released(id)` を呼ぶ。

### TTY(段階 4)

**起動**
- 最初に Signals を作る(ネストと同じ)。
- 続けて次の順で作る。
  1. `LibSeatSession::new()`
  2. primary ノード(`/dev/dri/card1`。VK_EXT_physical_device_drm の primary 226:1 から求める)を `session.open`
  3. コネクタの事実を読み、GbmDevice を作ってから `DrmDevice::new(fd, true)`(CP4 の順。2.2)
  4. GbmAllocator(`SCANOUT | RENDERING`)→ GbmFramebufferExporter
  5. `DrmCompositor::new(.., renderer_formats = vk.render_formats(), ..)`
- 駆動するコネクタは 1 つだけで、それ以外は無効にする。
- udev、ホットプラグ、libinput は使わない(M2)。

**セッション**
- pause なら `drm.pause()`。
- activate なら `drm.activate(true)` → `invalidate_render_state(SessionResumed)` → 描画。

**入力がないことへの備え**
- `--exit-after` を必須にする。
- `--tty-vt-roundtrip VT:AFTER` を指定すると、kokewm が自分で `session.change_vt(VT)` して Wayfire に戻る。
- SIGTERM で正常に終了する。
- 最後の手段は SysRq(`kernel.sysrq=1` を確認済み)。

## テスト

### 層と実行場所

| 層 | 内容 | 実行 |
|---|---|---|
| L0 / L1(純粋) | retire、ops、plan、reference、history、koke-gpu の barrier / submit_plan / spirv_iface / 要件 / GpuSlot、nested の formats / probe / geometry / window / pacing / driver、vk_smithay の frame_ops(RefFrame で画像まで)、coverage、キャッシュ、Fence、CLI、起動時の環境変数、ネストのスケール方針、終了コード | `scripts/check.sh`(GPU なし) |
| L2(フェイク) | host.rs を FakeWaylandHost に対して、NestedPresenter と OutputRenderState を RecordingOutputRenderer + FakeHostSurface + MemfdAllocator + FakeOutputScene で、headless Fixture によるグローバル、遅延 import、blocker、クライアントのバッファの保持、elements、子プロセスのシグナルマスク | `scripts/check.sh` |
| L3(実 GPU) | koke-gpu(独立した読み手を含む)、koke-render、vk_smithay、実 GPU の NestedPresenter(GBM + FakeHostSurface) | `scripts/check-gpu.sh`(feature `gpu-tests`、nextest の gpu グループ) |
| L4(e2e) | 製品の features でビルドした kokewm を、非表示の headless sway(gles2 と vulkan)の中で動かす | `scripts/check-gpu.sh`(feature `e2e`、`KOKEWM_E2E_BIN`) |
| 手動 | Wayfire での確認、TTY | ユーザー |

### validation のゲート

- GPU テストは、必ず `Validation::CoreAndSync` で動かす。
- 最後に `GpuTestEnv::finish()` でデバイスを破棄し、破棄時のメッセージも含めて `error_count() == 0` を確かめる。
  - オブジェクトトラッカのリーク(VUID-vkDestroyDevice-device-05137、VUID-vkDestroyInstance-instance-00629)も失敗として数える。
- 許可リストは空から始める。足すときは、理由とリンクを付けてコードレビューで確かめる。
- 同期検証は、外部の dmabuf の共有(FOREIGN)を完全には見ない。
  - そのため「0 件」は必要条件にすぎない。
  - implicit sync の正しさは、独立した読み手の読み戻しと、grim で確かめる。
  - semaphore の wait と signal の stage(ALL_COMMANDS)と、FOREIGN の取得・解放のバリアのマスクは、`submit_plan` と `barrier` の単体テストで確かめる。
  - 読み戻しのホストへの可視性(HOST_READ のバリアと invalidate)も、同期検証は見ない。このマシンのメモリはコヒーレントでありうるので、テストでは欠けても見つからないことがある。規則はコードレビューで確かめる。
- e2e とネストの実行では `--validation fatal` を使う(終了コード 2)。

### 許容差

| 対象 | 規則 |
|---|---|
| 画素に揃った描画の UNORM 出力 | 不透明は完全一致、ブレンドは \|Δ\| ≤ 1。1 ずれた画素が 0.5% を超えたら失敗 |
| バイリニアのフィルタ | 最大 2、平均 0.25 以下 |

- 失敗したときは、`target/gpu-artifacts/<test>/` に expected / actual / diff の PPM を書く。
- 第 5 版:
  - 1 行目の規則の定数は `koke_render::reference::Tolerance::BLENDED`(`PlusMinus1 { max_off_by_one_fraction: 0.005 }`)。koke-gpu の `tests/gpu_tests.rs` は koke-render に依存できないので、同じ値を `MAX_OFF_BY_ONE_FRACTION = 0.005` として持ち、不透明の画素は完全一致で比べる。
  - `compare()` の修正: f32 の 0.005 を f64 に広げると 0.005 をわずかに下回り、ちょうど 0.5% の画素が 1 ずれた画像を拒否していた。上限に f32 の丸めの幅(`f32::EPSILON` の相対誤差)を許す。
  - テストの場面は、正確な 8 bit の値の色を使い、ブレンドの結果が 2 つの値の中間から 1/4 値以上離れる色にする(中間の浮動小数はどちらの値にも変換されうる。Vulkan の固定小数点への変換)。S1 の `spike_gate` と同じ規則で、例は `CLEAR_8BIT`、`TEXTURE_CLEAR`、`SecondDevice::RECT_COLOR` = 204/51/102(/255)、ブレンドの色 [0.25, 0.25, 0.25, 0.5]。

### koke-resource::retire

- `take_completed_never_returns_future_items`(proptest。defer の順は乱数、完了は単調)
- `every_item_is_eventually_returned`(proptest)
- `take_all_empties`
- `manual_completion_panics_when_moved_backwards`
- `drop_that_defers_again_does_not_double_borrow`: Drop の中で同じ `RefCell<Retirement>` に defer する。呼び出し側は `let done = q.borrow_mut().take_completed(p); drop(done);` とする。

### koke-gpu

**GPU なし**
- `requirements_report_missing_extensions`: 手で作った DeviceFacts。dma_buf がないとき、その理由が出る。
- `requirements_report_missing_sync_fd`: SYNC_FD の semaphore が EXPORTABLE | IMPORTABLE でないとき、またはカーネルに sync_file の ioctl がないとき、その理由が出る。
- `render_fence_without_file_is_signaled_and_not_exported`: ドライバが -1 を返した場合。ANV では起きないので、GPU なしで検査する。
- `fourcc_vk_format_table_round_trips`
- `sync_ioctls_reject_non_dmabuf_fd`: pipe の fd で SyncError になる。
- `sync_file_is_signaled_follows_pipe_readability`
- `gpu_slot_lock_limits_to_two`: 一時的なロックのディレクトリで 2 つの枠を取ると、3 つ目の try_lock が失敗する。外すとまた取れる。GPU は使わない。
- **barrier**:
  - `acquire_foreign_src_masks_are_none`: FOREIGN からの取得の src の stage と access は NONE。
  - `preserve_acquires_from_general_discard_from_undefined`
  - `release_returns_to_foreign_general`: dst の stage と access は NONE。
- **submit_plan**:
  - `submit_waits_use_all_commands`: wait の数に関わらず、すべての wait の stage が ALL_COMMANDS。
  - `submit_signals_use_all_commands`: timeline とエクスポート用の binary の signal が、どちらも ALL_COMMANDS。
  - `dropped_submission_keeps_tracked_layouts`: 保留リストを捨てると、資源の状態の模型は変わらない。
  - `failed_submit_keeps_tracked_layouts_and_last_use`
- **spirv_iface**:
  - `committed_shaders_satisfy_contract`(koke-render のシェーダを include_bytes で読む。dev-dependency の循環を避けるため、koke-render 側のテストに置いてもよい。そのときは公開の `koke_gpu::testing::check_shader` / `check_shader_pair` を使う)
  - `rejects_descriptor_outside_set0_binding0`、`rejects_storage_buffer`、`rejects_push_block_over_128`、`rejects_missing_main`
  - `rejects_sampler_array`、`rejects_3d_or_int_sampler`、`rejects_vertex_input_attribute`、`rejects_extra_fragment_output`、`rejects_unlisted_capability`、`rejects_stage_interface_mismatch`(`check_pair`)
  - `mutated_words_never_panic`(proptest。語を乱数で変えても panic せず、Ok か InvalidShader)
- **テスト用のシェーダ**(第 5 版。`tests/shaders.rs`。koke-render の `shaders_match_sources` と同じ役割): `committed_spirv_matches_sources`(`shaders/compile.sh` を `CARGO_TARGET_TMPDIR` の下の OUT_DIR で回し、コミットした .spv と名前の集合とバイトを比べる。glslc、spirv-val、spirv-as、spirv-dis のどれかがなければ飛ばす)、`every_committed_module_is_a_committed_shader`(コミットしたすべての .spv が `testing::committed_shader` で同じ語として引ける)。`shaders/compile.sh` は任意の OUT_DIR を取る。

**GPU(`gpu_tests`)**
- **G0**(ゲートが実際に反応することの自己検査):
  - `diagnostics_count_injected_message`: vkSubmitDebugUtilsMessageEXT で注入したメッセージが数えられる。
  - `diagnostics_catch_leaked_sampler`: わざとリークさせた VkSampler で 05137 が出る。
  - `sync_validation_catches_missing_barrier`: barrier なしの copy → sample で SYNC-HAZARD-READ-AFTER-WRITE が出る。
  - 第 5 版: ゲート自身がテストを失敗させることの自己検査(数が動くことだけでなく): `finish_panics_on_validation_error`(`GpuTestEnv::finish`)、`assert_back_to_panics_on_fd_leak` と `assert_back_to_panics_on_census_leak`(`GpuTestEnv::assert_back_to`)、`second_device_drop_panics_on_validation_error`(`SecondDevice` の Drop)。
  - 自己検査は、生の ash を使うのでクレート内(unsafe を許したモジュールの `gpu_tests`)に置く。
- **S1**: `spike_gate_all_modifiers`(生の ash。独立した読み手、XRGB8888、2 フレーム目の待ち、2 種類の GBM の確保フラグ、fast clear のクライアントバッファを含む。段階 2 で置き換わったら削除する)。`spike_gate_negative_control`(`#[ignore]`、任意)。
- **デバイスと形式**:
  - `open_render_node_reports_vulkan_1_3`
  - `open_unknown_node_fails_with_reasons`
  - `format_table_lists_dg2_render_modifiers`: LINEAR、4_TILED `0x0100000000000009`、RC_CCS `…0a`、RC_CCS_CC `…0c`(2 プレーン)
- **submit と fence**:
  - `empty_submission_fence_exports_fresh_fds_and_signals`
  - `busy_when_all_slots_in_flight`: max_in_flight = 2 で、完了していない 2 つがあると 3 回目が Busy になる。
  - `reclaim_without_explicit_maintain`: 完了した後は、maintain を呼ばなくても begin_submission が成功する。
  - `completed_is_monotonic_and_reaches_last_submitted`
  - `wait_semaphores_retire_with_their_submission`: `wait_for` の semaphore は、その点が完了するまで破棄されない(台帳)。
- **import と外部 dmabuf との同期**:
  - `import_gbm_dmabuf_all_modifiers_as_target_and_sampled`: GBM の確保フラグ RENDERING と SCANOUT | RENDERING の両方で行う。
  - `import_rejects_unknown_modifier_and_plane_mismatch`
  - `import_rejects_split_bo_ccs_cc`: RC_CCS_CC で、プレーン 1 の fd が別の GBM の BO なら `Err(PlaneLayout)`。同じ BO の fd を dup したものなら成功する。
  - `import_rejects_undersized_dmabuf`: 宣言した高さ × stride より小さい GBM の BO は拒否される。
  - `attach_write_then_export_read_round_trip`
  - `foreign_target_waits_for_existing_write_fence`: 別の submit の fence を先に付けておき、それを待つことを確かめる。
  - `independent_consumer_sees_encoded_frame_all_modifiers`: SecondDevice による読み戻し(フレーム 2 の部分描画を含む)。
  - `pending_foreign_reader_is_waited_before_rerender`: SecondDevice の上限付きの重い読みの fence を付けてから描き直し、読み手が 1 フレーム目の内容を見る。
  - `xrgb8888_target_renders_with_identity_view`: validation 0 件。
  - `foreign_target_fast_clear_read_by_second_device`: A が RC_CCS_CC の dmabuf を `Load::Clear` で全面 clear し、B が読み戻す。koke-render はこの経路を使わないが、公開 API が `Target::Foreign` と `Load::Clear` の組を許すので、koke-gpu で確かめる(S1 のゲートには入れない)。
- **資源の寿命**:
  - `image_bytes_retained_until_point_completes`
  - `maintain_frees_without_rendering`
  - `memory_report_lists_categories_and_budget`
- **パイプラインと描画**:
  - `pipelines_create_without_validation_messages`
  - `clear_and_solid_readback_fp16`
  - `draw_with_undeclared_texture_is_error`
  - `draw_with_oversized_push_is_error`
  - `upload_after_render_is_error`
- **契約**(safe な API が未定義動作に届かないこと。validation 0 件も確かめる):
  - `target_in_inputs_is_error`
  - `area_out_of_bounds_is_error`
  - `scissor_is_clamped_to_area`
  - `upload_rect_outside_image_is_error`
  - `upload_short_src_is_error`
  - `pipeline_format_mismatch_is_error`
  - `missing_usage_is_error`
- **churn**:
  - `churn_import_upload_draw_drop_returns_to_baseline`(200 回。1000 回版は `#[ignore]`)
- 第 6 版(段階 2 の GPU-3 / 4 / 5 / 6 / 8):
  - GPU なし: `own_wait_is_the_latest_pending_last_use`、`own_wait_uses_all_commands`、`render_limits_*`(`check` の `OutOfBounds` を含む)、`the_pending_fence_of_the_last_submission_is_watched`、`a_fence_of_an_older_submission_is_not_watched`、`a_signaled_fence_is_not_watched`、`render_fence_exports_are_counted_until_they_become_fds`、`checked_constructor_rejects_fds_that_are_not_sync_files`、`plane_fds_that_are_not_dmabufs_are_rejected`(memfd、pipe)。
  - GPU(crate 内): `foreign_reuse_waits_for_its_last_use_on_the_own_timeline`、`a_new_import_waits_for_the_pending_use_of_a_dropped_one`、`own_timeline_wait_is_valid_when_submitted`、`imports_of_one_bo_share_their_bo_state_until_maintained`、`render_target_over_the_device_limit_is_refused`、`max_render_size_matches_the_device_limits`。
  - GPU(公開 API): `import_rejects_undersized_dmabuf`(`BufferTooSmall` を期待)、`import_rejects_fds_that_are_not_dmabufs`、`target_and_input_of_one_bo_is_error`、`read_only_imports_of_one_bo_share_a_submission`、`a_written_bo_is_used_through_one_import_per_submission`、`wait_for_rejects_a_non_sync_file`、`sync_file_checked_constructor_accepts_only_sync_files`、`handed_out_sync_files_are_counted`、`max_render_size_is_read_at_open`。

### koke-render

**純粋**
- **plan**:
  - `damage_rect_becomes_scissor_and_draw_clipped_to_dst`
  - `scene_area_is_damage_bounding_box`
  - `encode_full_discards_partial_preserves_with_scissors`
  - `no_ops_and_empty_partial_produce_no_passes`
  - `clear_uses_replace_solid_uses_over`
  - `uv_transform_maps_corners_for_all_8`
  - `op_order_is_preserved`
  - `x_formats_are_opaque`(第 5 版: plan は不透明性を決めないので `reference/image.rs` に置き、plan の側は `opaque_target_encodes_alpha_one` が bool の受け渡しを確かめる。GPU の水準の確認は段階 2 の宿題。サンプル側の GPU の対応は koke-gpu の `sampled_xrgb8888_ignores_the_x_byte`)
- **reference**:
  - 手計算の小さなケース(premultiplied の src-over、clamp、NaN → 0、scissor)
  - `compare_accepts_off_by_one_rejects_two`
  - `off_by_one_fraction_tripwire`
- **history**:
  - `begin_reports_unknown_after_invalidate_and_dropped_ticket`
  - M0 から持ち越した「使われなかったスロットが中身と age を保つ」経路(`Unused`)を、`persistent_scene_plus_age_matches_full_redraw` に足す。
- **シェーダ**:
  - `shaders_match_sources`: glslc があれば再コンパイルしてバイトを比べる。なければ理由を表示して飛ばす。第 5 版: glslc と spirv-val の両方が要り、どちらかがなければ飛ばす(`scripts/compile-shaders.sh` が spirv-val も通すため)。
  - `shaders_have_no_relaxed_precision`: SPIR-V の OpDecorate を直接読む。
  - `shaders_satisfy_gpu_contract`: koke-gpu の契約検査を通る(公開の `koke_gpu::testing::check_shader` / `check_shader_pair` を使う)。第 5 版: このテストはファイルごとの `check_shader` だけにし、組の検査は、組を決める `PipelineKind` のある `plan::tests::pipeline_shader_pairs_satisfy_gpu_contract` に移した(`PipelineKind` は `pub(crate)` で、結合テストから届かない)。

**GPU**
- **フレームと encode**:
  - `frame_full_encode_matches_reference_all_modifiers`: S1 の主張をドメインの API で確かめ直す(独立した読み手を使う)。
  - `partial_encode_preserves_outside_damage`
  - `encode_clamps_and_scrubs_nan`
  - `dropped_recorder_submits_nothing`
  - `sampled_client_dmabuf_gets_read_fence`
  - `sample_fast_cleared_client_buffers_rc_ccs_and_cc`: S1 の手順 7 をドメインの API で確かめ直す。
    - `SecondDevice::produce_fast_cleared` が作った RC_CCS / RC_CCS_CC(ARGB8888 と XRGB8888)を、`import_texture` でサンプルして LINEAR に encode する。
    - clear した領域と描いた矩形が ±1 で一致する。fast clear が起きたことも S1 と同じ方法で確かめ、確かめられなければ失敗にする。
    - 自分で描いたバッファには fast clear のブロックがないので、以前の `sample_ccs_buffer_rendered_by_us` を置き換える。
  - `xrgb_target_encodes_alpha_one`
  - 第 6 版: `xrgb_target_encodes_alpha_one` は XRGB8888 と XBGR8888 を覆う。`rgba_layouts_match_reference`(ABGR8888 / XBGR8888 の描画先)と GPU の `x_formats_are_opaque` を足した。`frame_full_encode_matches_reference_all_modifiers` などは、最初のフレームでクライアントの WRITE の fence を待つ(`FrameFixture::frame`)。
- **shm のアップロード**:
  - `shm_upload_visible_in_same_frame`
  - `update_texture_copies_only_damage`: Staging のバイト数 = ダメージの行を合計したもの。
  - `stride_padding`
  - `xrgb_alpha_ignored`
  - `flush_uploads_without_frame_frees_staging`
  - 第 6 版: `shm_upload_visible_in_same_frame` は、アップロードのあるフレームごとに `last_submitted` がちょうど 1 進むことも確かめる。
- **churn**: `churn_textures_and_scenes_back_to_baseline`
- **計測**: `measure_4k_fp16_frame`(`#[ignore]`。ユーザーの許可を得て回す)
  - 3840x2160 で、全面ダメージのシーン(clear + テクスチャ 8 枚)と encode を、600 フレーム続けて描く。
  - fence から fence までの時間と、推定の帯域を出す。
  - パスごとのタイムスタンプは M2 に回す。

### kokewm-core

**GPU なし(check.sh)**
- **コンパイル契約**(`vk_smithay/contract_tests.rs`、`scratch-adapter-gat` と同じ形):
  - `output_renderer_satisfies_present_renderer_and_import_all`
  - `vk_fence_is_fence_send_sync`
  - `elements_fit_damage_tracker_and_drm_compositor`: 呼ばない関数で、`OutputDamageTracker::render_output` と `DrmCompositor<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>::render_frame` に渡せることを型検査する。
  - `recording_view_satisfies_output_view_source`
  - `generic_seam_typechecks`: 呼ばない汎用の関数で、段階 0 の継ぎ目の型検査(汎用の `OutputRenderState::present` と、DRM とネストの提示部の本体)を写す。
- **vk_smithay**(frame_ops の出力を `koke_render::reference::RefFrame` で描いて比べる):
  - `frame_ops_map_all_8_transforms`(非対称な dst、koke-geom の期待値表と照合。第 5 版: 表は render transform で引き、各行を Smithay の `Transform::transform_rect_in` と照合する。koke-geom の表では逆向きの約束を見つけられなかった)
  - `damage_offset_and_clamped_to_dst`
  - `empty_src_records_nothing`
  - `opaque_regions_split_draws`
  - `texture_mapping_matches_smithay_matrix`(8 種類の src_transform × 整数と小数の crop。RefFrame の画像で確かめる。第 5 版: このテストは Smithay の行列の計算の写しと画素ごとに比べ、RefFrame の画像の比較は別のテスト `ops_render_on_ref_frame_like_smithay` にした)
  - `import_cache_sweeps_gone_dmabufs`(memfd)
  - `invalidate_caches_drops_live_entries`(元のバッファが生きていても外れる)
  - `cache_value_never_holds_strong_dmabuf`
  - `surface_texture_cache_evicts_dropped_tokens`
  - `vk_fence_over_pipe`(is_signaled、export のたびに別の fd、台帳 fd.sync_file。第 5 版: koke-gpu の `RenderFence::from_sync_file`(feature `testing`)で pipe から作る)
  - `coverage_check`
  - `modifier_policy_stages_exclude_mc_ccs`
  - `format_conversion_round_trips`(koke-gpu ⇔ drm_fourcc、DG2 の名前付き定数)
  - CP5 の候補 2(2026-10-01): shm の写しの試験 `vk_smithay::renderer::shm::tests` の `a_truncated_pool_is_bad_map_and_the_client_is_told`、`rows_of_a_client_buffer_are_copied`、`a_buffer_is_copied_after_its_pool_grows`、`a_row_range_is_a_part_of_the_buffer` と、`#[ignore]` の `measure_shm_copy`(段階 5 の 12)
- **backend::nested::formats と probe**
  - フィクスチャ: このマシンの Wayfire から取った形式表 5088 バイトと tranche のイベントを `tests/fixtures/host-feedback-wayfire.{bin,events}` に置く。`scratch-globals` から生成する。
  - テスト:
    - `parse_reports_main_device_226_128`
    - `linear_policy_picks_xr24_linear`
    - `tiled_stage_adds_4_tiled`
    - `invalid_and_mc_ccs_never_returned`
    - `other_target_tranches_ignored`
    - `disjoint_sets_give_none`
    - `xr24_preferred_over_ar24`
    - `ledger_accepts_created_rejects_failed_and_silent`
- **backend::nested::geometry**:
  - `scale_is_last_fractional_or_120`(第 5 版: 規則を持つ `window.rs` に置いた)
  - `1280x720_at_180_is_1920x1080_with_viewport`(第 5 版: Rust の関数名は数字で始められないので `logical_1280x720_at_180_is_1920x1080_with_viewport`)
  - `edge_1001_at_180_is_1502`
  - `zero_or_huge_edges_error_or_clamp`
- **backend::nested::window**:
  - `zero_configure_keeps_default`
  - `ack_only_when_logical_size_matches`
  - `latest_of_several_serials_acked`
  - `first_buffer_commit_always_acks_initial_configure`
  - `state_only_configure_acked_without_buffer`
  - `plan_commit_is_pure_until_committed`
  - `preferred_scale_before_and_after_first_configure`
  - `scale_change_between_configure_and_commit_still_acks`
  - `older_unmatched_serial_dropped_after_newer_ack`: B に変える(S1)→ C に変える(S2、ack)→ B に戻す(S3、ack)。その後のスキップしたフレームで、バッファなしの ack を返さない(S1 は S2 の ack で捨てられている)。
  - `bufferless_ack_never_older_than_last_acked`
  - `enter_leave_toggles_visibility`
- **backend::nested::pacing と driver**(ManualClock の表駆動と proptest):
  - `idle_damage_renders`
  - `damage_while_awaiting_waits_for_frame_done`
  - `frame_done_while_idle_only_sends_client_frames`
  - `configure_forces_render`
  - `skipped_render_with_requests_arms_host_frame`
  - `skipped_render_with_state_only_configure_sends_bufferless_ack`
  - `exhausted_waits_for_release`
  - `hidden_throttles_to_1hz`
  - `visible_after_enter_leaves_hidden_throttle`
  - `starvation_after_1s_sends_client_frames`
  - `driver_routes_released_and_close`
  - proptest の 6 つの不変条件(「ペーシング」の節)
- **backend::nested::host**(FakeWaylandHost に対して。ブロッキングの roundtrip は相手が別スレッドなので使ってよい):
  - `connect_reports_caps_and_feedback`
  - `missing_fractional_scale_or_viewporter_is_missing_global`
  - `open_window_requests_ssd_viewport_and_fractional`
  - `configure_and_preferred_scale_become_host_events`
  - `dispatch_never_acks_by_itself`(configure への ack はしない。ping への pong だけは例外)
  - `ping_is_ponged_without_host_event`
  - `enter_requires_bound_output`: bind した wl_output への enter だけが Entered になる。
  - `later_output_global_is_bound`
  - `output_global_remove_synthesizes_leave`
  - `stale_frame_callback_is_ignored`: configure で commit を重ね、ホストが 2 つの callback をまとめて done にしても、FrameDone は 1 回。
  - `accepted_async_create_buffer_is_destroyed`: 受理で作られた wl_buffer と params が、probe の後に destroy される(panic もしない)。
  - `rejected_async_create_never_reaches_create_immed`
  - `unprobed_modifier_register_fails`
  - `commit_request_order_is_attach_damage_viewport_frame_ack_commit`
  - `bufferless_commit_carries_state_only_ack`
  - `unregister_sends_one_destroy`
  - `close_and_disconnect_become_events`
  - `insert_host_source_dispatches_into_substate`
- **output**(RecordingOutputRenderer + FakeHostSurface + MemfdAllocator + FakeOutputScene):
  - NestedPresenter:
    - `first_present_full_damage_viewport_and_ack`
    - `second_present_sends_only_damaged_rect`
    - `no_damage_skips_and_frees_slot`
    - `exhausted_slots_report_swapchain_exhausted`
    - `slot_not_reacquired_before_release`
    - `dropped_lease_without_submit_returns_slot`
    - `resize_unregisters_old_buffers_only_after_release`
    - `unprobed_modifier_never_registered`
    - `census_back_to_baseline_after_200_resize_release_churns`
    - 第 6 版: resize と churn のテストは Output の mode を変え(`resize` はない)、各フレームの `output_size` が bind の大きさと等しいことと、unregister が 1 回ずつであることを確かめる。足したもの: `render_failure_is_a_render_error_and_frees_the_buffer`、`drawn_frame_that_never_reaches_the_host_forces_a_full_frame`、`reset_buffer_ages_forces_a_full_frame`、`commit_without_buffer_carries_the_ack`。`dropped_lease_without_submit_returns_slot` は chain のテストにした。
  - HostBufferChain(第 6 版): `dropped_lease_without_submit_returns_slot`、`ages_follow_submissions_and_reset_to_unknown`、`held_slot_counts_until_released_and_unknown_release_is_ignored`、`allocation_failure_is_an_error_and_frees_the_slot`、`destroy_buffers_unregisters_held_and_free_buffers_once`。
  - OutputRenderState:
    - `every_invalidate_reason_forces_full_next_frame_and_bumps_epoch`
    - `scale_change_without_size_change_invalidates`
    - `submitted_frame_returns_point_and_client_buffers`
    - 第 6 版: `reconfigure_to_a_new_mode_resizes_the_host_buffers`、`any_render_error_invalidates_the_render_state`(C9。最初のフレームを失敗させ、epoch とシーンの無効化の回数を見る)、`other_present_errors_do_not_invalidate`(Host、SwapchainExhausted、Allocate)、`unrepresentable_window_position_is_a_render_error`。
  - FakeHostSurface(第 6 版): `records_registered_commits_and_unregisters`、`refuses_unprobed_pairs_failed_modifiers_and_unknown_buffers`、`refuses_a_commit_of_a_held_buffer_until_released_or_unregistered`。
- **elements**: `surface_elements_snap_to_output_grid`(スケール 1、1.25、1.5、2)
  - 第 6 版: `windows_stay_front_to_back`、`location_is_the_window_geometry_corner`(ジオメトリ (4,2,40,30) で、スケール 1 は (6,8)、1.5 は (9,12))、`unrepresentable_location_is_an_error`。
- **app**(Fixture):
  - `globals_satisfy_foot_and_gtk4_requirements`
  - `dmabuf_feedback_has_no_scanout_tranche_and_has_xrgb8888`
  - `deferred_import_accept_and_reject`(拒否された create_immed クライアントは殺され、台帳は漏れない。Runtime と同じ `process_deferred` を通る)
  - `blocker_holds_commit_until_fd_readable`(plane の fd が pipe の偽 dmabuf。Smithay は seek できるときだけ大きさを検査する: `SU/src/wayland/dmabuf/mod.rs:1127`)
  - `already_ready_dmabuf_applies_immediately`
  - `client_buffer_released_only_after_point_completes`(RecordingFence の点 + ManualCompletion)
  - `fullscreen_request_gets_configure`(第 5 版: 実際の名前は `tests/xdg_lifecycle.rs` の `fullscreen_and_maximize_requests_get_a_configure`)
  - 第 5 版: 上の 2 つは段階 3 に回した(出力と配置、レンダラと retire の配線が要る)。段階 1 で足した回帰テストは「段階 1 の実装で確定したこと」の app の項。
- **app の CLI、起動、スケール方針**:
  - `cli_parses_all_flags_and_rejects_tty_without_exit_after`
  - `client_env_never_contains_host_display`
  - `client_env_passes_session_bus_address`
  - `spawned_client_has_empty_sigmask_and_default_handlers`: テストのスレッドで SIGINT / SIGTERM を塞いだ状態で `ClientLauncher::spawn("grep -E 'SigBlk|SigIgn' /proc/self/status")` を実行し、子の SigBlk が 0 であることを確かめる。
  - `census_check_exit_code_mapping`
  - `launch_error_exit_codes`: MissingGlobal と NoCommonFormat は 5、それ以外の起動の失敗は 1。
  - `nested_scale_follow_vs_fixed_and_invalidation_reason`

**GPU(モジュール内の `gpu_tests`)**
- **Bind とキャッシュ**(`vk_smithay/gpu_tests.rs`):
  - `bind_same_dmabuf_twice_imports_once_and_drops_to_zero`
  - `views_share_context_id_and_textures`
  - 第 5 版(T13b): キャッシュの値(`VkTexture` / `RenderTarget`)が強い `Dmabuf` を持たないこと(bind の後に呼び出し側の Dmabuf を捨てると `WeakDmabuf::is_gone()`)、VkRenderer の無効化が 3 つのキャッシュをすべて空にすること。名前は実装のときに決め、CP2 の完了条件に入れる。
  - 第 6 版: `cache_values_hold_no_strong_dmabuf`、`invalidate_caches_empties_all_three_caches`(T13b)。計画にないもの: `shm_surface_texture_is_updated_in_place`、`formats_follow_the_device_and_the_policy`、`render_rejects_a_framebuffer_of_another_size`、`incomplete_scene_repair_submits_nothing_and_recovers`、`foreign_fences_are_waited_for_on_the_gpu`、`damage_tracked_frames_match_the_reference`。
- **ダメージトラッカーと描画状態**(`output/nested/gpu_tests.rs`):
  - `damage_tracker_over_3_slot_swapchain_matches_full_redraw`(約 20 の台本。ADR-011 の proptest の GPU 版)
  - `invalidate_render_state_forces_full_frame`(L2 版の確認)
  - `incomplete_scene_repair_then_recovers`
- **クライアントの描画**(`app/gpu_tests.rs`。合成は testkit の `gpu_fixture.rs` だけを使う):
  - `shm_client_renders_at_scales_1_125_15_2`
  - `partial_shm_commit_uploads_only_damage`
  - `dmabuf_client_all_modifiers`: クライアントのバッファは、koke-render で描いた GBM のバッファと、RC_CCS / RC_CCS_CC では `SecondDevice::produce_fast_cleared` のバッファ。第 7 版: 4 つの修飾子すべてを `produce_fast_cleared` で作る(「段階 3 の実装で確定したこと」のテスト)。
- **ネストの提示と churn**:
  - `nested_presenter_real_gpu_fake_host`
  - `map_render_destroy_200_back_to_baseline`

### kokewm(e2e、feature `e2e`)

**headless sway のフィクスチャ**(`crates/kokewm/tests/e2e/sway.rs`)
- ロック: sway を起動する前に `$KOKEWM_LOCK_DIR/e2e.lock` を待って取り、さらに `GpuSlot` を 1 つ取る(「機械全体の GPU と e2e の上限」)。
- 実行時ディレクトリ: `target/e2e-rt/<pid>-<n>`、mode 0700。`<n>` はプロセス内の連番。
  - nextest はテストごとにプロセスを分けるので、連番だけだと毎回同じ名前になる。pid を付けて、プロセスをまたいでも重ならないようにする。
  - 作る前に、pid が生きていない古いディレクトリを消す(Drop を通らずに死んだテストの残り)。
  - sun_path の上限 108 バイトに収めるため、名前を短くする。
- ホストの描画: `HostRenderer::{Gles2, Vulkan}`。既定は Gles2(Wayfire と同じ iris の GL)。
- 設定: `output HEADLESS-1 mode WxH@60Hz scale S`、`default_border none`、`gaps inner 0`、`swaybg_command -`、`swaynag_command -`、`xwayland disable`。
- 専用のセッションバス: `dbus-daemon --session --nofork --address=unix:path=$XDG_RUNTIME_DIR/bus` を起動し、Drop で終了させる。
  - 第 7 版: `--session` をやめ、`--config-file=$XDG_RUNTIME_DIR/bus.conf --nofork`(セッションの方針で、サービスのディレクトリなし)にした。`--session` はデスクトップのサービス(portal、gvfs)をユーザーの HOME で起動していた(「段階 3 の実装で確定したこと」の e2e)。gtk4-demo は GtkApplication で、セッションバスがないと起動できないため(`/usr/bin/dbus-daemon` は導入済み)。
- sway の環境: `env_clear` に加えて、次だけを渡す。
  - HOME、PATH、`XDG_RUNTIME_DIR`、`DBUS_SESSION_BUS_ADDRESS`(専用)
  - `WLR_BACKENDS=headless`、`WLR_LIBINPUT_NO_DEVICES=1`、`WLR_RENDERER=gles2|vulkan`
  - `VK_LOADER_LAYERS_DISABLE=~implicit~`
- 準備の完了: ソケットができ、`swaymsg -t get_outputs` が成功するまで待つ。
- 操作: `swaymsg`、`grim -t ppm -`。
- Drop でプロセスグループごと終了させる。
- kokewm(`KOKEWM_E2E_BIN`)も同じ `XDG_RUNTIME_DIR` と専用バスで、`WAYLAND_DISPLAY=<sway のソケット>` を渡して起動する。テストプロセス自身が、`TestClient::connect_socket` で kokewm に接続する。
- GTK のクライアントは `GTK_A11Y=none` を付けて起動する(`--run 'GTK_A11Y=none gtk4-demo'`)。
- 自己検査: `fixture_session_bus_works`(`gdbus introspect --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus`)。
- 第 5 版(段階 1 の実装):
  - 自己検査に `fixture_output_and_grim_follow_the_request` と `stale_session_processes_are_killed` を足した。
  - `HeadlessSway::command(program)` は、セッションの環境(HOME、PATH、XDG_RUNTIME_DIR、専用のバス、WAYLAND_DISPLAY、SWAYSOCK)を持つ `Command` を返す。swaymsg、grim、gdbus と、段階 3 の kokewm の起動に使う。
  - 古い実行時ディレクトリを消す前に、その `XDG_RUNTIME_DIR` を環境に持つプロセス(sway、dbus-daemon、sway が起動したもの)を `/proc` から探して SIGKILL し、最大 10 秒待つ。ただし sway はファイルケーパビリティを持ち `/proc/<pid>/environ` を読めないので、この走査(`kill_session_processes` / `remove_stale_runtime_dirs`)で見つかるのはバスだけで、Drop の前に殺されたテストの sway は残る(既知の穴。「後に回すこと」)。`PR_SET_PDEATHSIG` は使わない(unsafe な `pre_exec` と nix の `process` feature が要り、起動したスレッドの終了で発火する)。孤児が消えるのは次の `HeadlessSway::start` のとき。
  - sway は `-d` なしで起動する。worktree から回すと、実行時ディレクトリはその worktree の `target/e2e-rt`。
  - S2 の README にある ack の順序の検査(`check_acks.py`)は、段階 3 の stats の検査で使う。

**grim を正解にした比較**
- 解像度 1920x1080 では、ホストのスケール 1 / 1.25 / 1.5 / 2 で、grim の結果がクライアントのバッファと完全一致する(最大差 0)。これは gles2 と vulkan の両方で測り直した(`target/scratch-oracle-r2/run.log`)。1.75 では割り切れず、grim は 1920x1079 を返す。
- 表示する模様が完全一致するのは、クライアントのバッファのスケールと kokeWM の出力のスケールが一致するときだけ。

| テスト | ホスト | `--nested-scale` | 判定 |
|---|---|---|---|
| `nested_pattern_exact_{gles2,vulkan}_s100_follow` | 1 | follow | 完全一致 |
| `nested_pattern_exact_{gles2,vulkan}_s200_follow` | 2 | follow | 完全一致 |
| `nested_pattern_exact_{gles2,vulkan}_s125_fixed1` | 1.25 | 1 | 完全一致 |
| `nested_pattern_exact_{gles2,vulkan}_s150_fixed1` | 1.5 | 1 | 完全一致 |
| `nested_pattern_approx_gles2_s150_follow` | 1.5 | follow | 大きさと背景以外の画素だけ(クライアントは ceil = 2 で描き、1.5 に縮める) |
| `nested_modifier_matrix_{gles2,vulkan}` | 1 | follow | `--modifiers` の各段階で完全一致 |

**その他**
- `nested_resize_churn`: swaymsg で解像度を 30 回変える。
- `nested_scale_churn`: swaymsg でスケールを 20 回変える。
- `nested_state_only_configure_is_acked`: swaymsg で focus を切り替えても(activated の configure)、stats に `outcome=bufferless` と ack が現れる。第 7 版: ワークスペースの往復(activated の変化)と fullscreen の切り替えで行い、状態だけの configure がすべて ack され、バッファなしの ack がプロトコルのログと stats で同じ数であることを確かめる。
- 上の 3 つは、どちらも `--validation fatal --census-check` で終了コード 0。
- `nested_host_close_exits_0`、`nested_host_killed_exits_5`
- `nested_sigterm_mid_frame_exits_0`: vkcube を動かしている途中で SIGTERM を送り、終了コード 0 で台帳の検査を通る。第 7 版: e2e は「vkcube の動く間」の SIGTERM を確かめる。GPU の作業が残ったままの終了は、kokewm-core の GPU テスト `buffers_held_by_a_frame_at_exit_pass_the_census_check` が受け持つ。
- `nested_acceptance_clients`: foot(`-e sh -c 'sleep 3'`)、`vkcube --wsi wayland --c 600`、weston-simple-dmabuf-feedback(timeout 付き)、gtk4-demo。
  - 各クライアントの窓がマップされ、その矩形に背景以外の画素がある。
  - churn 版では 50 回開閉する。
  - 必要なクライアントがなければ、入れるべきパッケージを表示して失敗する。
- **ペーシング**(stats を解析する。ホストは 60 Hz):
  - 第 7 版: headless sway のホストは実際には 62.5 Hz(wlroots の headless の出力は 16 ms の整数のタイマ。S2 の予行の実測 62.58/s)。検査は 16.67 ms を決め打ちせず、frame done の実際の時刻から判定する。grim を撮った前後は間隔が乱れる(24–27 ms と 6–8 ms の組)。
  - P1: frame done の間の commit は、configure への応答を除いて 1 回以下。例外なく守る。
  - P2'(ゲート): vkcube を動かし続けている間、damage が保留中の状態で来た frame done の 99% 以上で、次の frame done より前に commit が 1 回ある。違反はすべて表示する。
    - 第 7 版: 定義を改めた(「段階 3 の実装で確定したこと」の e2e と CP3 のレビューの F20)。仕事(damage か、frame callback を待つクライアント)を見つけた frame done の 99% 以上で、ホストの周期(定常の区間の frame done の間隔の中央値。16.67 ms 以下)以内にバッファの commit がある。定常の区間で 200 回以上を対象にする。
  - P2(計測、`#[ignore]`): frame done から commit までの CPU 遅延の p50 / p99 を docs に記録する。GPU をデスクトップと共有するので、ゲートにはしない。
  - P3: damage のない 3 秒間に submit も commit も 0 回で、ループの起床が毎秒 10 回未満。第 7 版: アイドルは 3.5 秒で、その全体に present の試みがない(直前と直後のフレームの間隔が 3.5 秒以上)。
  - P4: 定常状態で swapchain が枯渇せず、同時に描画中のフレームが 2 以下。

### 手動(ユーザー)

- **Wayfire**: 統合担当がコマンドを用意する。
  - 例: `kokewm --backend nested --run foot --exit-after 60s`。
  - gtk4-demo は `--run 'dbus-run-session -- gtk4-demo'` で起動する。デスクトップのセッションバスに同じ ID のインスタンスがあると、そちらが(Wayfire 上で)開いてしまうのを防ぐため。
  - 確かめること: DP-4 ⇔ DP-2 の間をドラッグしても kokeWM の窓が追従すること、リサイズ、最小化で空回りしないこと、閉じる操作、`--modifiers` の各段階で表示が崩れないこと。
  - 先に伝えること: DP-2(1.5)では、クライアントの内容は ceil(1.5) = 2 で描かれて縮小されるので、わずかに柔らかい(受け入れ 1。クライアント向けの fractional-scale は M2)。
- **TTY**: `scripts/tty-run.sh <smoke|pattern|clients|roundtrip|validation>`。
  - ログと統計は `target/tty-runs/<日時>/` に書く。
  - エージェントは後からログを解析し、次を確かめる。
    - IN_FENCE が全 commit に付いていること。
    - needs_sync が 0。
    - フリップの取りこぼしが 1% 未満。
    - 復帰で状態が再適用されたこと。

## 並行作業の進め方

### 共有ファイル

- 統合担当(メインのセッション)だけが編集する。
  - ルートの `Cargo.toml` と `Cargo.lock`、各 crate の `Cargo.toml`
  - `crates/*/src/lib.rs`
  - モジュール宣言だけの `mod.rs` すべて: `backend/mod.rs`、`backend/nested/mod.rs`、`backend/tty/mod.rs`、`output/mod.rs`、`output/nested/mod.rs`、`vk_smithay/mod.rs`、`elements/mod.rs`、`testkit/mod.rs`
  - 継ぎ目のトレイトと型の定義(段階 0 で確定し、変更は統合担当を通す)。ファイルごと統合担当が持つもの: `output/presenter.rs`、`output/view.rs`、`crates/koke-gpu/src/testing/shader.rs`(公開の SPIR-V 契約検査)
  - `crates/kokewm-core/src/drm_modifiers.rs`
  - `testkit/memfd.rs`、`testkit/fake_scene.rs`
  - `crates/koke-gpu/src/testing/slot.rs`(GpuSlot)と、宣言だけの `crates/koke-gpu/src/testing/mod.rs`
  - `scripts/`(ただし下の例外を除く)、`.config/`、`docs/design/`、`docs/architecture.md`
  - `docs/research/evidence/{vkcore-spike,nested-oracle,seam}/`、`crates/koke-gpu/tests/spike_gate.rs`、`target/scratch-seam`
  - 段階 3 から: `crates/kokewm/tests/e2e/` のうち `sway.rs` 以外(`main.rs` と `nested_*.rs`。e2e のテストの本体)
- 段階 0 で統合担当が型の骨格を書くので、作業者は最初からコンパイルできる状態で始められる。

### 作業者の規則

- **作業場所は、作業者ごとの git worktree にする。** 同じ作業ツリーを共有すると、他の担当の書きかけのコードで自分の検査が失敗し、整形が他の担当のファイルを書き換える。
  - 統合担当が、段階の始まりの CP のコミットから `git worktree add ~/git/kokeWM/target/wt-<担当キー> -b wk/<担当キー> <CP のコミット>` で作る。
  - 作業者は自分の worktree の中だけを編集する。本体のチェックアウトと `m1a-vulkan` には触らない。
  - `wk/<担当キー>` へのコミットは、作業者の巻き戻し用の下書きとしてだけ許す。push はせず、`m1a-vulkan` の履歴にも入れない。ユーザー決定の「コミットは `m1a-vulkan` で、品質ゲートを通したチェックポイントごと」はそのまま守る。
- **統合**(統合担当)
  - 作業者が終わったとき、または下流の担当が結果を必要とするとき(例: adapter の GPU 部には render-gpu が要る)、担当のパスの差分だけを本体のチェックアウトに取り込む。コマンドは `git diff <CP> wk/<キー> -- <担当のパス> | git apply` で、コミットはしない。担当のファイルは重ならないので、衝突しない。
  - 取り込んだ後、本体で検査を回す。下流の worktree には、取り込み済みの状態から必要なパスを渡す(`git checkout <取り込み用のブランチ> -- <パス>`)か、worktree を作り直す。
  - `m1a-vulkan` にコミットするのは、ゲートを通した CP だけ。CP の後、`wk/*` のブランチと worktree を片付ける。
- **確認**(自分の worktree の中で、自分の担当 package だけ)
  - `cargo test -p <pkg>` と `cargo clippy -p <pkg> --all-targets -- -D warnings`。
  - テスト用 feature を持つ package では、`--features <pkg>/gpu-tests`(kokewm は `--features e2e`)の clippy も回す。
  - 整形は `rustfmt --edition 2024 <担当ファイル>`。`cargo fmt -p` は他の担当のファイルも書き換えるので使わない。
  - 自分のファイルは、編集のたびにコンパイルできる状態に保つ。骨格の本体は、それぞれコンパイルできる手順で置き換える。
  - 他の担当のファイルのせいで検査が失敗したら、そのファイルは直さずに統合担当に報告する。
- `--offline` を付ける。
- 環境: `CARGO_TARGET_DIR=$HOME/git/kokeWM/target/worker-<担当キー>`、`TMPDIR=$HOME/git/kokeWM/target/tmp-<担当キー>`、`CARGO_BUILD_JOBS=4`。**/tmp にはビルドも大きなファイルも置かない**。
  - **target ディレクトリは作業者ごとに分け、共有しない**(第 5 版の教訓)。段階 1 では作業者が `target/shared-s1` を共有した。cargo は workspace のメンバーの成果物のハッシュと dep-info を workspace からの相対パスで作るので、別の worktree の同じ crate が同じ単位になり、新しさは mtime で決まる。その結果、ある worktree の `cargo test` が、別の作業者の書きかけのソースから作ったバイナリを最新とみなして実行した(wt-host で wt-adapter の vk_smithay のテストが並ぶ、存在する項目が unresolved import になる、など)。作業者の報告は信用できない場合があり、統合担当が統合したツリーで全部を回し直した。
  - 統合担当の検査も、統合専用の target ディレクトリで行う。
- ビルドの資源:
  - デスクトップを使っている間の空きメモリは約 18 GB(109 GB 中)で、/home の空きは 179 GB(使用 91%)。nproc は 20 なので、上限を付けないと rustc が 100 を超えうる。
  - kokewm-core をビルドする作業者は、同時に 4 人まで(段階 1 の nested-pure、host、adapter、app)にする。
  - target ディレクトリは 1 人 4–6 GB と見込み、担当の段階が終わったら消す。
- GPU テストと e2e は、必ず `scripts/check-gpu.sh`(`-p <pkg>` の形も使える)を通して回す。
  - 素の `cargo test --features ..gpu-tests` では回さない。GpuSlot は `KOKEWM_LOCK_DIR` がないと失敗する。
  - check-gpu.sh は `VK_LOADER_LAYERS_DISABLE='~implicit~'` を付け、`WAYLAND_DISPLAY` / `DISPLAY` / `DBUS_SESSION_BUS_ADDRESS` を外す。
- **ユーザーのデスクトップに窓を開けない。**
  - `WAYLAND_DISPLAY=wayland-1` のまま kokewm やクライアントを動かさない。
  - e2e は、非公開の headless sway の中でだけ動かす。
  - Wayfire でのグローバルの列挙(サーフェスを作らないもの)はしてよい。
  - デスクトップのセッションバスでアプリを起動しない。

### 担当とファイル

| キー | 担当 | 段階 |
|---|---|---|
| `retire` | `crates/koke-resource/src/retire.rs`、`crates/koke-resource/tests/retire.rs` | 1 |
| `gpu` | `crates/koke-gpu/**`(Cargo.toml、lib.rs、`src/testing/{mod,slot,shader}.rs`、`tests/spike_gate.rs` を除く) | 1 |
| `render-pure` | `crates/koke-render/src/{ops.rs, plan.rs, reference/**, history/**}`、`crates/koke-render/shaders/**`、`crates/koke-render/tests/**`(`gpu_tests.rs` を除く)、`scripts/compile-shaders.sh`(例外) | 1 |
| `nested-pure` | `crates/kokewm-core/src/backend/nested/{formats,probe,geometry,window,pacing,driver}.rs`、`crates/kokewm-core/tests/fixtures/**` | 1 |
| `host` | `crates/kokewm-core/src/backend/nested/host.rs`、`crates/kokewm-core/src/testkit/fake_wl_host.rs`、`target/scratch-nested-spike`、`docs/research/evidence/nested-spike/`、`crates/kokewm/tests/e2e/sway.rs`(フィクスチャ) | 0–1、3(フィクスチャの修正) |
| `adapter` | `crates/kokewm-core/src/vk_smithay/**`(mod.rs を除く。`contract_tests.rs` と `gpu_tests.rs` を含む)、`crates/kokewm-core/src/geom_bridge.rs`、`crates/kokewm-core/src/testkit/recording.rs` | 1–2 |
| `app` | `crates/kokewm-core/src/app/**`(`app/tty.rs` を除く。`app/nested.rs` と `app/gpu_tests.rs` を含む)、`crates/kokewm-core/src/testkit/{fixture,client,gpu_fixture}.rs`、`crates/kokewm-core/tests/**`(fixtures を除く)、`crates/kokewm/src/main.rs` | 1、3 |
| `render-gpu` | `crates/koke-render/src/{renderer,frame,scene,texture,upload}.rs`、`crates/koke-render/tests/gpu_tests.rs` | 2 |
| `output` | `crates/kokewm-core/src/output/**`(mod.rs、`output/drm.rs`、継ぎ目の `output/presenter.rs` と `output/view.rs` を除く。`output/nested/gpu_tests.rs` を含む)、`crates/kokewm-core/src/elements/scene.rs`、`crates/kokewm-core/src/testkit/fake_host.rs` | 2 |
| `tty` | `crates/kokewm-core/src/backend/tty/**`(mod.rs を除く)、`crates/kokewm-core/src/output/drm.rs`、`crates/kokewm-core/src/app/tty.rs`、`scripts/tty-run.sh`(例外)、`target/scratch-hdr-probe` | 4 |
| `adr` | `docs/adr/**` | 1–5 |

### 依存の順

```text
段 0: 統合担当(取得・依存・骨格と継ぎ目の型検査・スクリプトとロック・S1)‖ host(S2 スパイク)→ CP1
段 1(並行。CP1 から worktree): retire | gpu | render-pure | nested-pure | adapter(純粋部 + recording)| app | host(host.rs、FakeWaylandHost、e2e のフィクスチャ)| adr → CP1.5
段 2(並行。CP1.5 から worktree): render-gpu | adapter(GPU 部。render-gpu の取り込みの後)| output → CP2
段 3: app(app::nested::run、gpu_fixture、app の GPU テスト)→ 統合担当が e2e(S2 本番。S2 のエージェント部分が前提)→ ユーザーの Wayfire 確認 → CP3
段 4: tty → S3a(ユーザーのセッション 0、約 15 分)→ tty の残り → ユーザーのセッション 1(S3)→ CP4
段 5: 統合担当: 受け入れ、4K と P2 の計測、docs と ADR の確定 → CP5
```

## ユーザーの協力が必要なこと

1. **ネットワーク**(2026-09-29 に許可済み。記録)
   - 段階 0 で、crates.io から `libseat 0.2.3`、`libseat-sys`(M1a の TTY)、`input 0.10.0`、`input-sys`(M2 の libinput)を 1 回で取得する。
   - Smithay の `backend_session_libseat` と `backend_libinput` が要求する(`SU/Cargo.toml:43, 46`)。キャッシュにあるのは `input-0.9.1` だけで、libseat はない。
   - ほかの依存はすべて、オフラインのキャッシュで解決できることを確認済み。
2. **パッケージの導入**(未回答。受け入れ 1 の前に依頼する)
   - 必須: `gtk4-demos`(gtk4-demo)と `weston`(weston-simple-dmabuf-feedback)。受け入れ 1・2 の前に要る。
   - 任意: `wayland-utils`。
3. **Wayfire での表示確認**(各 1–5 分): S2 のスパイク、CP3、M1a 完了時。第 7 版: S2 のスパイクは 2026-09-30 に 1 回実行してもらった(ドラッグと修飾子は確認、リサイズ・最小化・閉じるは未実施。「段階 3 の実装で確定したこと」)。エージェントはユーザーのデスクトップに窓を開けないので、コマンドを渡して実行してもらう。DP-2(1.5)での確認の前に、クライアントの内容がわずかに柔らかいこと(受け入れ 1)を伝える。
4. **TTY のセッション**
   - 回数と長さ:
     - S3a: 約 15 分。CP3 の後、段階 4 の最初。
     - S3: 30–60 分。
     - 受け入れのセッション 2・3: 各 30–60 分。
   - 手順:
     1. Wayfire(VT2)から Ctrl+Alt+F3 で VT3 に移り、ログインする。
     2. `scripts/tty-run.sh <scenario>` を実行する。
     3. `--tty-vt-roundtrip` により、kokewm が自分で Wayfire に戻す。
     4. Ctrl+Alt+F3 で VT3 に戻る。
   - 非常時の手段: ssh からの SIGTERM、または SysRq+R → Ctrl+Alt+F2。
   - 駆動するコネクタは 1 つ(既定は DP-2)。
   - HDR の切り替えで暗転するかを目視してほしい。
   - fastset のログが要る場合は、drm.debug(root)を設定してほしい。
5. **逸脱と設計判断**(2026-09-29 に承認・許可済み。記録。「ユーザーの回答」)
   - 設計書からの逸脱(承認済み):
     - X11 ネストの廃止(ADR-013)。
     - koke-color を M1b に移すこと(ADR-004 草案)。
     - M1a では `--backend headless` と `--dump-frames` を作らず、e2e は headless sway の中のネストモードで行うこと(M3 のキャプチャと一緒に作る)。
     - 見積りを M1a 10–13 週(合計 45–61 週、M2 末まで 23–31 週、M4 末まで 36–48 週)に改めること。
   - 許可済み: 機能を持たない wl_seat と no-op の wl_data_device_manager の広告(foot と GTK4 が起動の条件にしているため。動作は M2)。
   - 案のとおり: ネストの既定値(スケールはホストに追従、初期サイズは 1280x800(論理)、app_id は `kokewm-nested`、サーバ側の装飾を要求)。
   - 許可済み: Wayfire を使っている間の GPU テスト(同時 2)と headless sway の e2e(同時 1)。機械全体の上限は GpuSlot で守る。重いもの(1000 回の churn、4K の計測、P2 の計測)は、その都度許可をもらってから回す。
   - **まだ聞いていないこと**: M2 をネストで開発するなら、ホストの入力の転送を M2 に入れるか(約 +0.5–1 週)。M1a の作業は止めない。

## M1a で書く ADR

**新しく書く ADR**
- **ADR-004 ブレンド空間**(草案、Proposed。M1b の比較テストで承認する)
  - BT.709 の primaries、符号付き gamma 2.2、1.0 = reference white、拡張範囲。
  - M1a の SDR の encode は、NaN → 0 と clamp だけ。
  - koke-color は M1b で作る(ユーザーの承認が必要)。
- **ADR-013 ネストした Wayland バックエンド**(承認済み 2026-09-29。X11 ネストを置き換える。設計書 §3.3 を改める)
  - 開発専用で、Vulkan のみ。SCTK は使わない。
  - implicit sync を使う。受理は非同期 create で確かめ、以後は create_immed。
    - wlroots のホストではこの検査がほとんど保証しないこと、保証は tranche と gles2 の e2e と目視で得ることも書く。
    - 非同期 create の `failed` で回復できるのは import の失敗だけである。形の崩れた params は、wlroots ではどちらの要求でも致命的になる。そのため、flags は 0 にし、形の整った GBM のバッファだけを試す。受理で作られた wl_buffer は destroy する。
  - ホストには fractional-scale と viewporter を必須にし、整数スケールの退避経路は持たない(他のホストで要るときは後で足す)。
  - wl_output はすべて bind し、enter / leave で可視性を知る。global_remove は leave として扱う。
  - ack はバッファと一緒に送り、状態だけの configure にはバッファなしの commit で ack する。ack の照合は論理サイズで行い、ack する serial は到着順で真に増える(古い保留は ack で捨てる)。
  - ペーシングはホストの frame done(最新の commit の callback)で行う。xdg_wm_base.ping には、dispatch の中ですぐに pong を返す。
  - モジュールの分け方: backend::nested(ホストの事実)、output::nested(提示)、app(スケール方針と無効化)。
  - M2 までは WM 機能を足さない。wp_presentation と syncobj は M2。
  - TTY が本命で、ヘッドレスバックエンドは M1a では作らない理由も書く。
- **ADR-014 GPU 資源の所有と unsafe の境界**
  - unsafe は koke-gpu の中の、宣言で許可したモジュールだけに置く。公開 API に ash の型を出さない。
    - 外の例外は関数 1 つずつ: koke-render の `PipelineKind::shaders`(第 5 版)と、kokewm-core の `ShmBuffer::copy_rows`(CP5 の候補 2、2026-10-01。ADR-014 の「追記: M1a 段階 5」の 5、段階 5 の 12)。「unsafe の方針」。
  - 公開 API を safe に保つため、次を実行時に検査する: SPIR-V の interface(段ごとと、段の間)、push の長さ、upload の順序と範囲、描画先と入力の重なり、area とテクスチャの添字の範囲、パイプラインと描画先の形式の一致、用途。scissor は area に切り詰める。
  - 資源の状態(レイアウト、last_use)は submit の成功後にだけ書く。失敗した submit と、submit しない Drop は状態を変えない。
  - 資源は Rc のハンドルと retire(最後に使った timeline 値)で管理し、`!Send` のまま Drop をメインスレッドに限る。
  - 1 フレーム 1 submit。validation のゲートと許可リストの運用も決める。
- **ADR-015 外部 dmabuf との同期**
  - 外部の描画先は、描く前に EXPORT_SYNC_FILE(WRITE) を待ち、描いた後に IMPORT_SYNC_FILE(WRITE) で fence を付ける。
  - FOREIGN との取得と解放のまわりの semaphore の wait と signal は、すべて ALL_COMMANDS にする。取得と解放は定まった段で起きないため。
    - これで、取得のレイアウト遷移は wait の後に起き、解放(と ANV がその中で行う CCS の resolve)は、ホストや KMS が待つ fence の内側に入る。
    - 取得バリアの src のマスクと、解放バリアの dst のマスクは、仕様が無視するので NONE にする。M1a は maintenance8 を使わない。
    - 同期検証は FOREIGN を見ないので、`submit_plan` と `barrier` の単体テストで固定する。
  - エクスポートは 1 回の signal につき 1 回だけにする(コピー転送のエクスポートは wait と同じ副作用を持つ)。
    - エクスポートに失敗したスロットの binary semaphore は retire して作り直す(signal されたままの再利用は VUID-vkQueueSubmit2-semaphore-03868 違反)。
    - エクスポートか、描画先への fence の付与に失敗したフレームは提示しない。
  - import は単一の BO の dmabuf だけにする。DISJOINT は使わず、sync の ioctl は 1 回で、sync_file をマージしない。
  - サンプルした外部の dmabuf には READ の fence を付ける。
  - ホストへの読み戻し(copy_to_host)は、TRANSFER_WRITE → HOST_READ のバリアを記録し、非コヒーレントなメモリは invalidate する。同期検証はホストのアクセスを見ない。
  - クライアントの dmabuf は、pre-commit の blocker で書き込みの完了を待つ。
  - クライアントのバッファは、そのフレームの点が完了するまで保持する。
  - Smithay の Fence の契約: 常にエクスポート可能、export は dup、`signaled()` は返さない。needs_sync は提示の失敗として扱う。

**既存の ADR への追記**
- **ADR-003**: Smithay のトレイトは出力単位の view(`OutputRenderer`)にだけ実装し、`VkRenderer` は固有メソッドだけを持つ。`OutputViewSource` と `PresentRenderer` の役割も書く。
- **ADR-005**: 次の 3 点を追記する。
  - retire の型(`GpuPoint`、`CompletionSource`、`Retirement`)。
  - 取り出してから破棄すること。回収は描画に依存しないこと。
  - gpu.* のキーは「本当に破棄したときに数を戻す」こと。
- **ADR-007**: 次を追記する。
  - koke-gpu / koke-render の実体、依存辺、外部依存とバージョンの固定(nix を含む)。
  - unsafe の検査(モジュール単位の許可、Cargo.toml と `expect` の検査)。
  - 製品の features の検査と、形式の型の検査。
  - Smithay の features の変更: backend_x11 と renderer_pixman を外し、use_system_lib と backend_egl を検査する。
  - koke-color を M1b に移すこと(2026-09-29 承認済み)。
- **ADR-011**: 次を追記する。
  - `SceneHistory::begin()`
  - 被覆検査(`IncompleteSceneRepair`)
  - M1a では描画範囲の和集合を scene にも encode にも使うこと
  - `invalidate_render_state` の実装。`OutputSceneOps` により GPU なしで検査できること。
- **ADR-012**: Smithay との幾何の変換の置き場所を `geom_bridge` にする。形式の変換は `vk_smithay::formats` に置く。

## リスク

| リスク | 影響 | 対策 |
|---|---|---|
| wlroots 系のホストが、描画側でテクスチャにできない修飾子を受け取っても、ログを出すだけで窓が黒くなる(`wlr_compositor.c:433-438`)。非同期 create の検査は GEM handle しか見ない(`wlr_linux_dmabuf_v1.c:208-228`) | 高 | ホストの tranche(描画側のテクスチャ形式)からしか選ばない。gles2 と vulkan のホストで、修飾子ごとに grim で一致を確かめる。Wayfire で目視する。`--modifiers linear` で退避できる |
| wlroots 系のホストでは create_immed の失敗が致命的(`wlr_linux_dmabuf_v1.c:383-397`) | 中 | 起動時に非同期 create で受理を確かめ、受理された組だけを送る。GBM の暗黙の修飾子への退避(`gbm.rs:218-229`)を検出して拒否する。大きさを切り詰める |
| implicit sync の見落とし(release 後にホストが読んでいる、未完了のフレームをホストが読む) | 高 | koke-gpu の submit が自動で待ちと付与を行う。独立した読み手の読み戻し(重い読みの fence を待つテストを含む)と grim で確かめる。ioctl は koke-gpu だけに置く |
| 第 7 版: Wayfire の既定では、覆われた窓にも frame done が出力の頻度で来続け、kokewm とクライアントが全速で描く(CP3 の Wayfire の確認) | 低(電力) | M1a では受け入れる。M2 で覆われたことを知る信号を探す(`suspended` は Wayfire が送らない) |
| 第 7 版: gles2(iris)のホストが、別のコンテキストの GPU 負荷の下で、kokeWM の fence が完了した後でも 1 回の合成を全面黒にする(段階 3 の e2e で観測。機構は未確定) | 中(見た目だけ、1 回の合成) | kokeWM の側では防げない。e2e は kokeWM の内容と fence を毎回確かめ、kokeWM に見えない再合成で分類する(「段階 3 の gles2 の黒い画面」)。Wayfire で目視する。必要ならホスト側を調べて Mesa に報告する |
| semaphore の wait か signal の stage が ALL_COMMANDS より狭く(例: COLOR_ATTACHMENT_OUTPUT)、取得のレイアウト遷移、または解放(と ANV の CCS の resolve)が、ホストや KMS が待つ fence の外に出る | 高 | wait も signal も ALL_COMMANDS にする規則を ADR-015 に書き、`submit_plan` の単体テスト(`submit_waits_use_all_commands`、`submit_signals_use_all_commands`)で固定する。同期検証は FOREIGN の共有を見ない |
| S1 の読み戻しが同じデバイス同じ画像で、CCS の中身を別の読み手が正しく見るかを示さない | 高 | 独立した VkDevice の読み手で、FOREIGN の受け渡しと同期を確かめる。他のコンテキストが fast clear した CCS / CC の読みは、S1 の手順 7 と `sample_fast_cleared_client_buffers_rc_ccs_and_cc` で確かめる。iris の読みは gles2 の e2e で、表示エンジンの読みは S3a で確かめる |
| クライアントが RC_CCS_CC のプレーン 1 を別の BO で送り、DISJOINT なしで作った画像が未定義動作になる | 中 | 全プレーンの fd が同じ inode でなければ `ImportError::PlaneLayout` で拒否する。`import_rejects_split_bo_ccs_cc` |
| safe な公開 API から、範囲外の scissor や area、描画先と入力の重なり、形式の不一致、失敗した submit の後の古いレイアウトで、未定義動作に届く | 高 | 実行時の検査を `ContractError` にし、資源の状態は submit の成功後にだけ書く。契約テストと `submit_plan` の単体テスト |
| wl_output を bind せず、ホストが enter を送らないので、窓が常に非表示の扱いになり約 1 Hz に間引かれる | 高 | wl_output をすべて bind し、global_remove を leave として扱う。`enter_requires_bound_output` と `output_global_remove_synthesizes_leave` |
| wlroots が破棄した古い serial に ack して、ホストに接続を切られる | 高 | ack で古い保留を捨て、照合は論理サイズで行う。proptest の不変条件(真に増える、保留中のものだけ)と、FakeWaylandHost の「wrong configure serial」 |
| 並行する作業者が同じ作業ツリーで互いの検査を壊す。作業者ごとの check-gpu.sh で GPU の同時数が上限を超える | 中 | 作業者ごとの git worktree。機械全体の GpuSlot と e2e のロック |
| SIGTERM がドライバのスレッドに届き、既定の動作でプロセスが死ぬ(台帳の検査を飛ばす) | 中 | Signals を `app::run` の最初に作る。e2e の SIGTERM テスト |
| `--run` の子が、塞がれたシグナルマスクを受け継いで SIGTERM で終わらない(std の Command はマスクを受け継ぐ) | 中 | nix の posix_spawn で空のマスクと既定の処理を指定する。子の SigBlk を確かめるテスト |
| 状態だけの configure に ack せず、Wayfire のトランザクションが毎回 100 ms 待つ | 中 | Skipped のときにバッファなしの commit で ack する。reducer と e2e のテスト |
| Wayfire のスケール報告(buffer_scale が切り捨てられる、wl_output は ceil) | 中 | fractional だけを使い、fractional-scale と viewporter を必須にする。最初の 1 フレームがぼやけるのは許容する |
| ペーシングの空回りと飢餓(見えないときに Wayfire が frame done をすぐに返す) | 中 | 可視性の入力、1 Hz への間引き、1 秒の飢餓タイマ、proptest、ユーザーの確認 |
| ack が早すぎてリサイズが乱れる(SCTK 式) | 中 | バッファを載せた commit の中で ack する(reducer のテスト) |
| feature の統合で ImportAll が ImportEgl を要求するようになる(`mod.rs:706-744`) | 中 | features は kokewm-core だけで指定する。check-deps.sh で検査する |
| features の統合で、testkit 入りの kokewm を e2e で試してしまう | 中 | e2e の対象は製品の features で別の target ディレクトリにビルドし、`KOKEWM_E2E_BIN` で渡す。check-deps.sh で製品の feature ツリーを検査する |
| `Rc` のハンドルが Smithay の unsafe Send の状態に入る(`utils/wayland.rs:52-57`) | 中 | サーフェスの処理はメインスレッドだけで行う。Drop で debug_assert を使う |
| `create_pipeline` に妥当でない SPIR-V が届くと、ドライバで未定義動作になる | 中 | 第 5 版: `PipelineDesc` は `ShaderCode` だけを取り、作れるのは unsafe の `from_validated_words` だけ。2 つのシェーダのビルドスクリプト(`scripts/compile-shaders.sh`、`crates/koke-gpu/shaders/compile.sh`)が spirv-val を通し、`shaders_match_sources` と `committed_spirv_matches_sources` がコミットした .spv とソースの一致を保つ。多層の防御として interface を検査して Err にする。突然変異の proptest |
| CP5 の候補 2(2026-10-01): shm の写しの安全の前提の一部が、Smithay 928d4a9 の文書にない内部に依る(スレッドごとの SIGBUS の守りと、それを巻き戻しで戻さないこと。閉包の間ポインタが有効なことは文書にあり、閉包の間のプールの読みのロックはその仕組み) | 中 | 前提を `copy_rows` の `// SAFETY:` と ADR-014 に書き、閉包の中で panic せず、写しを呼んだスレッドに留める。守りの外の写しは、切り詰めの試験が SIGBUS で落とす(変異で確かめた)。Smithay の rev を上げるとき(ADR-002 の決定 2)に、この前提を読み直す(項目は ADR-014 の「追記: M1a 段階 5」の 5 の安全の条件。ADR-002 の手順そのものには書いていない。段階 5 の 12) |
| X 形式の描画先を α = ONE の swizzle の view で描くと、validation 違反になる(09479) | 中 | view を用途ごとに作る。XRGB8888 の描画先の GPU テスト |
| キャッシュが強い Dmabuf を持つと、クライアントのバッファがすべてリークする | 高 | WeakDmabuf と dup した fd だけを持つ。回帰テスト |
| finish が `SyncPoint::signaled()` を返し、needs_sync で全フレームが提示に失敗する | 高 | 返さない。契約テスト |
| GPU が読み終わる前に wl_buffer が release される(`utils/wayland.rs:68-80`) | 高 | `Retirement<Vec<Buffer>>` で、そのフレームの点まで保持する。GPU なしのテストで確かめる |
| FOREIGN の取得を UNDEFINED にすると中身が捨てられる | 高 | Preserve は GENERAL で取得する |
| 完了の通知より先に次のフレームが始まり、スロットが Busy になる | 低 | begin_submission がブロックせずに完了済みのスロットを回収する |
| 環境の漏れで Wayfire に窓が開く、またはデスクトップのバスでアプリが起動する | 中 | 起動は環境を空にして許可リストで渡す。check-gpu.sh で WAYLAND_DISPLAY / DISPLAY / DBUS_SESSION_BUS_ADDRESS を外す。e2e は専用のバスを使う。set_var は使わない |
| TTY に入力がなく、kokeWM から抜けられない | 中 | `--exit-after` を必須(上限 600s)にする。自分で VT を切り替える。SIGTERM と SysRq |
| GPU をユーザーのデスクトップと共有する(カクつき、まれにエンジンのリセット) | 中 | 同時実行は、機械全体で GPU テスト 2、e2e 1 に抑える(GpuSlot と e2e のロック。nextest の test-groups は 1 回の実行の中でしか効かない)。シェーダに無制限のループを書かない(S1 の重い読みは約 20 ms の上限付き)。重いものは許可を得てから回す |
| 暗黙のレイヤ(MangoHud、Steam、NVIDIA、ALVR)が混ざる | 低 | `VK_LOADER_LAYERS_DISABLE=~implicit~` を付ける。起動時に有効なレイヤをログに残す |
| gpu-allocator が空のブロックを残し、基準線がずれる | 低 | 暖機の後に基準線を取る |
| weston-simple-dmabuf-feedback の assert(tranche の中身、`NUM_BUFFERS` 4 で「all buffers are busy」) | 中 | 描画の tranche だけを送り、XRGB8888 を含める。クライアントのバッファを GPU の完了ですぐに返す |
| gtk4-demo がセッションバスなしで起動できない | 中 | e2e のフィクスチャで専用の dbus-daemon を起動する。許可リストに DBUS_SESSION_BUS_ADDRESS を入れる |
| grim の完全一致は、論理サイズ × スケールが割り切れる場合だけ | 低 | 解像度を選んでテストする。それ以外のスケールでは弱い検査にする |
| 存在だけのグローバルから M2 の動作が漏れる | 低 | capability なし、no-op を守る。グローバルの一覧のテスト |
| スケールだけの変化では Smithay が全面ダメージにしない | 中 | `invalidate_render_state` を呼び、L2 のテストで固定する |
| `IncompleteSceneRepair` が繰り返し起きる | 低 | 無効化で必ず回復させ、テストで確かめる。FrameFlags::empty() でプレーンを割り当てない |
| libseat と input がオフラインのキャッシュにない | 中 | 2026-09-29 に取得の許可を得た。段階 0 でまとめて取得する |
| ネストモードが機能を膨らませる | 中 | ADR-013 で「M2 まで WM 機能を足さない」と明記する |
| 設計からの逸脱を承認なしに進める | 中 | 逸脱は 2026-09-29 に承認を得た。以後の逸脱も【承認待ち】を明示し、承認までコミットしない |

## 後に回すこと

**M1b**
- koke-color、10bit と FP16 の出力、HDR
- implicit sync の端から端までの e2e: kokewm 自身の描画に上限付きの GPU の遅延を入れ、両方のホストが fence を待つことを確かめる(段階 3 の gles2 の黒い画面の調査で有効だった試験。製品に遅延のスイッチが要る)
- VkRenderer の `EffectRenderer` と分割描画
- FP16 シーンを 2101010 に変える案(4K の計測の結果しだい)

**M2**
- ホストとの explicit sync(`wp_linux_drm_syncobj`)と、kokeWM 自身の drm-syncobj(acquire の blocker)
- ネストでの wp_presentation の利用と、ネストの出力の refresh を presentation に追従させること(koke-timing と一緒に)
- ネストでのホストの入力の転送(M2 をネストで開発する場合、約 +0.5–1 週)
- wl_compositor v6(preferred_buffer_scale と `send_surface_state`)と、クライアント向けの wp_fractional_scale / viewporter / presentation-time(§8 M2 の項目)
- パスごとの GPU タイムスタンプ(koke-timing の描画時間の推定と一緒に)
- M-FENCE-DEVICE: `RenderFence` と `VkFence` にデバイスの ID を通し、`fence_to_wait` で比べる(決めること 3。M1a は、レンダラに届く `VkFence` が 1 つの `GpuDevice` のものだけという不変条件で済ませる。ADR-015 の段階 4 の追記)
- TTY の複数出力、ホットプラグ、udev、libinput
- デバイスロストからの復帰(レンダラの作り直し。M1a ではエラーで終了する)
- Census の並行テストの決定化(M0 から持ち越し)
- shm の写し先の使い回し(`copy_rows` の返り値の持ち主が変わる API の変更)と、koke-render のステージングのメモリへ直接写すこと(閉包の形のステージングの API が koke-render と koke-gpu に要る): 5120x2880 の計測を見て考える(段階 5 の 12 の「しないこと」)

**M3**
- `--backend headless`(タイマの vblank)、`--dump-frames`、読み戻しのドメイン操作(`OutputFramePlan` の readback)。キャプチャと一緒に作る(2026-09-29 承認済み)。
- ExportMem の本番の実装

**その他**
- ネストの複数ウィンドウ(複数出力)と、ネストの出力 transform のテスト用オプション: 必要になったら(`HostWindowKey` はそのときに足す)。
- 直接スキャンアウト(`FrameFlags::DEFAULT`)とオーバーレイ: スキャンアウトから合成への復帰時のシーンの無効化を実装してテストしてから(M2 以降)。
- `VK_EXT_device_memory_report`、DRM fdinfo の検査、ソーク: M2 以降。ソークは research 08 の「nested winit」を「ネストモード」に読み替える。
- 転送キューと、大きな shm の memcpy のワーカー: 計測で必要になったら。
  - CP5 の候補 2(2026-10-01)の注: shm の写しは、Smithay の SIGBUS の守りがスレッドごとなので、`with_buffer_contents` を呼んだスレッドで行う(段階 5 の 12)。ワーカーに移すなら、守りを含めて設計し直す。
- Smithay 928d4a9 の `wl_shm_pool.resize(0)` が `handlers.rs` で panic する(どのクライアントもコンポジタを落とせる): shm の読みの切り替えの計画のレビューで見つけ、別の作業に分けた(段階 5 の 12)。
- 複数の BO にまたがる dmabuf の import: 要るクライアントが現れたら。
  - wlroots `render/vulkan/texture.c:551-556` の検査(修飾子の drmFormatModifierTilingFeatures に DISJOINT がなければ拒否)を移す。
  - inode ごとの sync_file を、マージせずに別々の wait semaphore にする(`renderer.c:1003-1011`)。
- fractional-scale や viewporter のないホストでのネスト(整数スケールの退避経路、wl_output.scale の追従): 必要になったら(ADR-013)。
- X11 ネスト: 廃止(ADR-013、2026-09-29 承認済み)。
- e2e のフィクスチャの古い sway の後始末(第 5 版の既知の穴): sway はファイルケーパビリティを持ち `/proc/<pid>/environ` を読めないので、Drop の前にテストのプロセスが殺されると、環境の走査(`kill_session_processes` / `remove_stale_runtime_dirs`)は古い sway を見つけられず、バスだけを片付ける。古い sway のプロセスグループを安全に見分ける方法が要る(例: 実行時ディレクトリに pgid を記録し、comm と開始時刻で確かめてから殺す)。
