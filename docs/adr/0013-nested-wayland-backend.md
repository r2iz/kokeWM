# ADR-013: ネストした Wayland バックエンド

- ステータス: 承認済み(2026-09-29)。M2 の追記と M2 の Codex の見直しの追記は M2 の完了(2026-10-08)で実装と照らして確定。M3 の R2b の追記(2026-10-10。create_immed の failed と seat の消失)あり。M3 の R2 の追記(2026-10-10。headless のバックエンド)あり。M3 の Z5b の追記(2026-10-10。presentation は歩調に入れない)あり。CP-M3-1a の直しの追記(2026-10-10。refresh の下限、フリップの時刻の許し、作り直しをまたぐ保留のフレーム)あり。M3 の C2 の追記(2026-10-10。保留のフレームを捨てる、キャプチャの e2e)あり
  - 設計書 §3.3 の X11 ネストを置き換える(X11 ネストは廃止)。設計書 §3.3 のうち「TTY を主にする」はそのまま。
  - M1a の完了の照合は M2 の完了の照合(2026-10-08)で一緒に行った(追記)。決定を変える場合は新しい ADR で置き換える。

## 背景

- M1a のユーザー決定(m1a-plan.md「M1a のユーザー決定」):
  - Vulkan だけで描く。GLES の経路も、CPU(Pixman)の描画経路も持たない。ネストモードでも同じ。
  - ネストモード(Wayland in Wayland)を足す。kokeWM がホストのコンポジタ(普段使っている Wayfire)のクライアントウィンドウとして動き、Vulkan で描いた dmabuf を linux-dmabuf でホストに渡す。
  - 目的は「普段のデスクトップを離れずに開発できること」だけ。M1a に要るのは、クライアントのサーフェスの表示、正しいフレームのペーシング、リサイズとスケールの追従だけで、マイルストーンの予定にない WM 機能は足さない。
  - 本命は TTY / KMS(DrmCompositor)。ユーザーの作業を止めないので、ネストを先に作る。
- 設計書 §3.3 の X11 ネスト(Wayfire の Xwayland 上)には、次の制約がある【事実】。
  - `X11Surface::submit` は fence を受け取らない(`SU/src/backend/x11/surface.rs:92-120`)。
  - 修飾子を X サーバの対応と照合するのは dri3 < 1.2 のときだけで、LINEAR と 4_TILED に制限することになる。ウィンドウの形式は X visual(8bit)で決まる。
  - Smithay の `backend_x11` は `backend_egl` を有効にする(`SU/Cargo.toml:94`)。`backend_egl` と `use_system_lib` が同時に有効だと、`ImportAll` の blanket impl が `ImportEgl` を要求するように変わる(`SU/src/backend/renderer/mod.rs:706-744`)。
- wlroots 系のホスト(Wayfire 0.11.0 / wlroots 0.20.2、sway 1.12)の性質【事実: m1a-plan.md の出典】。
  - `create_immed` の失敗は致命的で、クライアントは INVALID_WL_BUFFER で殺される(`~/git/wlroots/types/wlr_linux_dmabuf_v1.c:383-397`)。回復できる `failed` が返るのは非同期の `create` だけである。
  - その非同期 `create` の既定の検査は、各プレーンの fd を main device の GEM handle に変えるだけで(同 `:208-228`、`:346-349`)、描画側が import できるかは見ない。Wayfire もこの既定を使う(`~/git/wayfire/src/core/core.cpp:105`)。ホストの描画側がテクスチャにできないと、ログを出すだけで窓が黒いか古いままになり、プロトコル上の合図はない(`~/git/wlroots/types/wlr_compositor.c:433-438`)。
  - 形の崩れた params は、非同期の `create` でも致命的なエラーになる(`wlr_linux_dmabuf_v1.c:249-330`)。
  - `wl_surface.enter` / `leave` は、そのクライアントが bind した wl_output にしか送らない(`types/wlr_compositor.c:1104-1124`)。Wayfire は出力の取り外しで leave を送らない(`~/git/wayfire/src/view/wlr-surface-node.cpp:212-216`)。
  - ack した serial より古い configure を破棄し、知らない serial への ack を致命的なエラーにする(`types/xdg_shell/wlr_xdg_surface.c:77-99`)。
  - Wayfire のリサイズのトランザクションは ack と commit を待つ。状態だけの configure に ack しないと、毎回 `transaction_timeout`(既定 100 ms)まで待つ(`~/git/wayfire/src/view/xdg-shell/xdg-toplevel.cpp:55-63, 170-178`)。
  - Wayfire はスケール 1.5 の出力で、fractional-scale では 180 を送るが、preferred_buffer_scale では 1、wl_output.scale では 2 を送る(`wlr-surface-node.cpp:650-653`、`wlr_compositor.c:1267`)。
  - Wayfire は、トランザクション中やどの出力にも見えないときに frame done をすぐに送り、current の frame callback をまとめて done にする(`wlr-surface-node.cpp:336-355`)。
- SCTK は configure が届いた時点で ack する(`smithay-client-toolkit-0.20.0/src/shell/xdg/window/inner.rs:74-79`)。fractional-scale と viewporter の補助もない。
- S2 のスパイク(`docs/research/evidence/nested-spike/`)で、この ADR の方式を headless sway の中で確かめた。
  - ホストの描画 {gles2, vulkan} × スケール {1, 1.5} × 修飾子 {LINEAR, 4_TILED, RC_CCS, RC_CCS_CC} の 16 組で、grim の比較 96 回がすべて完全一致した。configure をためた後の ack の順序、状態だけの configure へのバッファなしの ack、`EXPORT_SYNC_FILE(WRITE)` の待ちも確かめた。
  - headless sway の grim が 1920x1080 のスケール 1 / 1.25 / 1.5 / 2 でバッファと 1:1 に一致することは、gles2 と vulkan の両方で確かめた(`docs/research/evidence/nested-oracle/`)。

## 決定

1. **ネストは開発専用のバックエンドで、Vulkan だけで描く。X11 ネストは廃止する。**
   - Smithay の features から `backend_x11` と `renderer_pixman` を外す(ADR-007 の追記)。Pixman がなくても、DrmCompositor のカーソルは memcpy の経路で動く(`SU/src/backend/drm/compositor/mod.rs:3261-3272`)。
   - 起動は `kokewm --backend nested`。既定値は、スケールはホストに追従(`--nested-scale`)、初期サイズは論理 1280x800(`--nested-size`)、app_id は `kokewm-nested`、title は「kokeWM nested」、サーバ側の装飾を要求する。
2. **ホストとのプロトコルは、wayland-client 0.31、wayland-protocols 0.32、calloop-wayland-source 0.4 で直接書く。SCTK は使わない。**
   - ホストのウィンドウは 1 つだけにする(`HostWindowKey` は置かない)。
3. **ホストに求めるもの**
   | 区分 | グローバル |
   |---|---|
   | 必須 | wl_compositor ≥ 4(damage_buffer)、xdg_wm_base、zwp_linux_dmabuf_v1 ≥ 4(feedback)、wp_fractional_scale_manager_v1、wp_viewporter、wl_output(すべて) |
   | あれば使う | zxdg_decoration_manager_v1(SERVER_SIDE を要求する) |
   | 使わない | wl_shm(CPU の経路はない)、wl_seat(入力は M2)、wp_presentation(M2)、wp_linux_drm_syncobj_manager_v1(M2)、fifo / commit-timing |
   - 必須のグローバルがない、または共通の形式がないホストでは、欠けたものを表示して終了コード 5 で終わる。代わりの経路は持たない。
   - **fractional-scale と viewporter を必須にし、整数スケールの退避経路は持たない。** ネストは Wayfire の中で開発し、headless sway で試すためだけにあり、どちらも両方を持つ。他のホストで要るときは後で足す。
4. **ホストとの同期は implicit sync だけにする。** `DMA_BUF_IOCTL_IMPORT_SYNC_FILE` と `EXPORT_SYNC_FILE` を使う(規則は ADR-015)。ホストの `wp_linux_drm_syncobj` は M2 に回す。CPU は待たず、commit は submit の直後に行い、ホストが implicit fence を待つ。
5. **形式は、非同期の `create` で受理を確かめ、以後は `create_immed` で渡す。**
   - 形式の候補は、ホストの既定の feedback のうち main device を対象にする tranche(INVALID を除く)と、kokeWM が描画できる形式の共通部分から、XRGB8888、ARGB8888 の順に選ぶ。
   - 起動時に候補の組ごとに 64x64 のバッファを確保し、非同期の `create` と roundtrip で受理を確かめる(`ProbeLedger`。応答のないものは受理しない)。
     - flags は 0 にし、GBM で確保した形の整ったバッファだけを試す。形の崩れた params は、wlroots ではどちらの要求でも致命的になるためである。回復できるのは import の失敗だけである。
     - 受理で作られた wl_buffer は `event_created_child!` で受け、roundtrip の後に params と一緒に destroy する(wayland-client 0.31 は既定では panic する)。
   - `create_immed` で送ってよいのは、受理された組だけにする。Smithay の `GbmAllocator` が暗黙の修飾子に退避したバッファ(`SU/src/backend/allocator/gbm.rs:218-229`)は、register の前に検出して拒否する(`HostError::UnprobedFormat`)。
   - buffer_px は 8192 と `ModifierInfo::max_extent` 以下に切り詰める。
   - 修飾子は `--modifiers` の段階(LINEAR → +4_TILED → +RC_CCS → +RC_CCS_CC)で決め、クライアントの import と描画先の両方に効かせる。MC_CCS は使わない。
   - **wlroots のホストでは、この検査はほとんど何も保証しない。** 保証は次の 4 つで得る。
     1. ホストの tranche は、ホストの描画側がテクスチャにできる形式から作られる(`wlr_linux_dmabuf_v1.c:1105`)。kokeWM はその中からしか選ばない。
     2. e2e で、修飾子ごとに grim の画像が模様と一致することを確かめる。ホストの描画は gles2(Wayfire と同じ iris の GL)と vulkan の両方にする。
     3. ユーザーが Wayfire で目視する。
     4. 表示が崩れたときは、ユーザーが `--modifiers linear` で退避できる。
   - それでも検査は残す。安価で、実際に import を試すホスト(wlroots 以外)を守れるからである。
6. **大きさとスケール**
   - ホストのスケールは、fractional-scale の preferred_scale だけから得る。まだ届いていなければ 120(1.0)とする。整数の値(preferred_buffer_scale、wl_output.scale)は使わない。
   - バッファの各辺は `Scale120::logical_edge_to_physical`(round half away from zero。fractional-scale-v1 と同じ)で求める。viewport の destination はホストの論理サイズにし、`wl_surface.buffer_scale` は 1 のままにする。これでホストに渡すバッファは、ホストの物理画素と 1:1 になる。
   - kokeWM の出力は、mode = buffer_px、transform = Normal、scale = 方針(`FollowHost` か `Fixed`)。方針はコマンドラインで決め、ハードコードしない。
   - クライアントには M1a では `wl_output.scale = ceil(scale)` が見える(wl_compositor は v5 のまま)。クライアント向けの fractional-scale は M2 で入れる。
   - Wayfire が preferred_scale を送るのは最初の commit の後なので、最初の 1 フレームは 1.0 で描き、その後で描き直す。
   - ホストの幾何が変わったら、app 層が出力の状態を変え、描画状態を無効化する(大きさなら `Resized`、スケールだけなら `ScaleChanged`。ADR-011 の追記)。Smithay のダメージトラッカーは、スケールだけの変化では全面ダメージにしない(`SU/src/backend/renderer/damage/mod.rs:671-686`)。
   - refresh は M1a では 60 Hz で固定する。
7. **wl_output はすべて bind し、enter / leave で可視性を知る。**
   - 起動時にあるものも、後から `wl_registry.global` で来るものも、min(host, 4) で bind する。
   - `wl_registry.global_remove` で出力が消えたら、その出力に入っていたなら Left を合成し、proxy を release して捨てる。
   - bind しないと enter が届かず、窓が常に非表示の扱いになって約 1 Hz に間引かれる。
8. **configure と ack**
   - ack は configure を受けた時点では送らず、**その大きさのバッファを載せた commit の中で**送る(wlroots の Wayland バックエンドも commit の直前に ack する)。状態だけの configure には、描くものがなければバッファなしの commit で ack する。
   - 保留中の configure は、到着順の列 [(serial, 論理サイズ)] にする。論理サイズは到着時に決める(大きさ 0 は直前の大きさ、初回は `--nested-size`)。
   - 照合は論理サイズで行う。バッファ付きの commit では viewport の destination、バッファなしの commit ではサーフェスの今の論理サイズと比べる。buffer_px では比べない(configure と commit の間にスケールが変わっても ack が止まらないようにするため。xdg-shell の ack は論理的な窓の大きさについての約束である)。
   - 一致するもののうち最新の serial だけを ack する。最初のバッファの commit には必ず最新の serial を入れる。
   - ack したら、列の中で到着順にその serial 以前のものをすべて捨て、last_acked を記録する。これで ack する serial は到着順で真に増え、必ず保留中のものになる。serial は数値ではなく到着順で比べる(u32 は一周しうる)。
   - 決定の規則は純粋な reducer(`WindowState`)に置き、proptest の不変条件と、wlroots と同じく知らない serial を致命的にする `FakeWaylandHost` で確かめる。
9. **ペーシングはホストの frame done で行う**(`HostFrameClock`。M2 で koke-timing に置き換える)。
   - 描くのは、damage があり、frame done を待っていないときだけ。configure を受けたら、frame done を待っていても描く。
   - frame callback には commit の連番を持たせ、最新の commit の callback の done だけを FrameDone にする。待っていないときの frame done(Wayfire の余分な分)も受け付ける。
   - kokeWM のクライアントの frame callback は、ホストの frame done で駆動する。描くものがないのにクライアントが frame callback を要求しているときは、バッファなしの commit でホストの frame callback だけを要求する。
   - どの出力にも入っていないときは、commit を約 1 Hz に間引く。1 秒間 frame done が来なければ、来たものとして扱う。
   - `xdg_wm_base.ping` には、dispatch の中ですぐに pong を返す。dispatch が自分から送るのはこれだけで、configure への ack はしない。
   - `wp_presentation` は M1a では使わない。refresh を 60 Hz で固定し、どのペーシング規則も presentation を読まないため。M2 で koke-timing と一緒に入れる。
10. **バッファの寿命**
    - ホストに渡したスロットは、`wl_buffer.release` まで保持する(Smithay の Swapchain の `SLOT_CAP` は 4)。
    - wl_buffer を destroy するのは、ホストが release した後か、一度もホストに渡していないバッファだけにする。
    - release の後にホストの GL の読み取りが残っていても、次に描く前の `EXPORT_SYNC_FILE(WRITE)` の待ちで守られる(ADR-015)。
11. **モジュールは 3 つに分ける。** 1 つの型に 5 つの責務が集まるのを避ける。
    - `backend::nested`: ホストの toplevel ウィンドウについての事実だけを扱い、ホストが受理した dmabuf をホストに渡す。形式(`formats`、`probe`)、ホストの幾何(`geometry`)、configure と ack(`window`)、ペーシング(`pacing`)、それらをまとめる純粋な `NestedOutputDriver`、プロトコル層(`host`)。Smithay のレンダラと、kokeWM 自身の出力スケールの方針は知らない。
    - `output::nested::NestedPresenter`: バッファの列、ホストへの commit、ダメージトラッカーだけを持つ。ホストへの境界は `HostSurface` トレイトで、テストでは `FakeHostSurface` にする。
    - app 層: kokeWM の出力スケールの方針(`NestedScalePolicy`)と、描画状態の無効化を判断する。
12. **M2 までは、ネストのために WM 機能を足さない。** 入力、seat、フォーカスは M2 のまま。ネストでのホストの入力の転送を M2 に入れるかは未決。
13. **終了**: ホストの close の要求、SIGINT、SIGTERM は、同じ正常終了の経路(終了コード 0)を通る。ホストとの接続のエラーや切断は、終了コード 5 で終わる。
14. **TTY が本命であり、ヘッドレスバックエンドは M1a では作らない(承認済み、2026-09-29)。**
    - ネストでは、KMS の IN_FENCE、表示エンジンによる CCS の読み、HDR、10bit、VRR を確かめられない。ホストに渡す形式は XRGB8888 / ARGB8888 だけである。DRM の経路は、TTY(段階 4 の S3a、S3、受け入れ)で確かめる。
    - エージェントが回す端から端までのテスト(e2e)は、非表示の headless sway の中でネストモードを動かして行う。ホストの描画は gles2(既定)と vulkan。正解は grim の画像と、テストクライアントが描いた既知の模様である。
    - これで、ユーザーのデスクトップに窓を開けずに、ホストへの提示の実際の経路(dmabuf の受け渡し、implicit sync、ペーシング、configure と ack)を試せる。
    - `--backend headless`(タイマの vblank)と `--dump-frames` は、読み戻しのドメイン操作(`OutputFramePlan` の readback)と一緒に、M3 のキャプチャで作る。

## 検討した代替案

- **X11 ネストを残す**(設計書 §3.3): fence を渡せず、修飾子が LINEAR と 4_TILED に限られ、`backend_x11` が `backend_egl` を引き込む。ユーザーの決定(Vulkan だけ、Wayland in Wayland)とも合わない。
- **SCTK を使う**: configure の到着時に ack するので、Wayfire のリサイズが乱れる。fractional-scale と viewporter の補助もない。
- **configure の到着時に ack する**(SCTK 式): バッファの大きさと ack が食い違い、ホストのトランザクションが乱れる。
- **受理の確認をせずに `create_immed` だけを使う**: wlroots 以外の、実際に import を試すホストで、失敗が致命的になる。
- **整数スケールの退避経路を持つ**(`set_buffer_scale`、preferred_buffer_scale、入った出力の wl_output.scale、wl_compositor v6 の bind): Wayfire の整数の報告は当てにならず(1.5 で preferred_buffer_scale は 1、wl_output.scale は 2)、開発に使う 2 つのホストはどちらも fractional-scale と viewporter を持つ。要るホストが現れたら足す。
- **ネストの責務を 1 つの型にまとめる**: 形式、幾何、configure、ペーシング、提示の 5 つが集まり、GPU なしでテストしにくい。
- **M1a でヘッドレスバックエンドを作る**: 読み戻しのドメイン操作が要り、それは M3 のキャプチャと同じものである。ネストを headless sway で動かせば、同じ e2e を、提示の実際の経路で行える。
- **M1a でホストと explicit sync(`wp_linux_drm_syncobj`)を使う**: kokeWM 自身の drm-syncobj と一緒に M2 で入れる。

## 結果

- 良い点
  - 普段のデスクトップを離れずに、実際のクライアント(foot、gtk4-demo、vkcube、weston-simple-dmabuf-feedback)を表示して開発できる。
  - ホストへの提示は「GBM で確保 → Vulkan に import → 描画 → fence を付けて渡す」で、DRM のスキャンアウトと同じ経路を通る。
  - ホストの事実、提示、方針が分かれているので、純粋な部分(reducer、ペーシング、形式、幾何)をホストなしで、プロトコル層をスレッドで動くフェイクホスト(`FakeWaylandHost`)で試せる。
- 悪い点・影響
  - wlroots 系のホストは、テクスチャにできない修飾子を受けても合図を返さない。形式の正しさは e2e の grim と目視に頼る。
  - 小数スケールのホストでは、クライアントの内容は ceil(scale) で描かれて縮められるので、わずかに柔らかい(クライアント向けの fractional-scale は M2)。最初の 1 フレームはスケール 1.0 で描かれる。
  - fractional-scale と viewporter を持たないホストでは動かない。
  - S2 のスパイクで、説明のつかない不一致が 1 回だけあった(最初の grim の一部が黒い)。再現しておらず、既知のフレークとして残す(`docs/research/evidence/nested-spike/README.md`)。
  - 見積りは M1a 10–13 週に増えた(承認済み、2026-09-29。合計 45–61 週)。
- この ADR の範囲外
  - ネストの複数ウィンドウ(複数出力)、出力 transform のテスト用オプション、ホストの入力の転送、ネストでの wp_presentation と refresh の追従は、必要になったとき(多くは M2)に扱う。M2 以降は、ホストを失ったときに終了する代わりに出力を外すことを検討する。

## 追記: M2(2026-10-08)

m2-plan.md 10 章の追記。ブランチ `m2` の 1b4fe94 のコードと照らして書いた。ステータスは変えない(m2-plan の P1)。M2 の完了で実装と照らして確定する。キーの経路と所有の決定は ADR-017 にあり、ここにはネストの側の事実だけを書く。

1. **ホストの入力を転送する(決定 12 を閉じる)。** m2-plan 12 章の決めること 1(2026-10-03 承認): キーボードとポインタを転送し、Mod は Super でホストに keyboard-shortcuts-inhibit を求める。headless sway に仮想の装置を注入すれば、seat、フォーカス、grab、本物の fcitx5-skk まで e2e で試せ、U3 で TTY と同じバインドを試せるためである(m2-plan 段階 1 の A9)。
   - プロトコル層(`backend::nested::host`)は、最初の `wl_seat` を min(host, 8) で bind する。v8 はスクロールを `axis_value120` で、v5–7 は `axis_discrete` × 120 で読む。seat の capabilities に合わせて `wl_pointer` と `wl_keyboard` を作り、消えたら release する(v3 から)。フォーカスのあった装置が消えれば、ホストが leave を送らなくても leave として扱う。`zwp_relative_pointer_manager_v1`(v1)があれば、`wl_pointer` ごとに relative pointer を作る(M2 の D5)。
   - 純粋な `backend::nested::host_input::HostInput` が、ホストの事象を ADR-017 決定 1 の `InputEvent` にする。
     - キーは evdev の値 + 8、`source` は `Physical`。ホストの keymap の fd は読まずに閉じ、modifiers と repeat_info も使わない。kokeWM は自分の xkb の設定で読む。
     - キーボードの `enter` は押しているキーつきの `KeyboardReset { held }`、`leave` は `KeyboardReset { held: [] }`。ポインタの `enter` はその位置への `PointerMotionAbsolute`、`leave` は `PointerLeft`。フォーカスのない leave は何もしない(sway は装置を消すと同じ surface に leave を 2 回送る。`docs/research/evidence/m2-x1/`)。フォーカスの外のキー、ボタン、モーション、スクロールは捨てる。
     - ポインタのフレームのスクロールは、`frame` で 1 つの `PointerAxis` にする(v5 より前のホストは `axis` ごとに 1 つ)。ホストの relative pointer の動きは `PointerRelative`(位置は後の `wl_pointer.motion` が運ぶ)。
     - 位置は `PointerSpace` でホストの窓の surface 座標から kokeWM の出力の論理座標へ写す(`x · buffer_px / (host_logical · output_scale)`)。app が出力を作ったときと `follow_host` のたびに入れ直す。
   - app は `HostState::drain_input` で取り出し、`app::nested` から `app::input::handle` へ渡す(TTY と同じ道)。
   - ホストのカーソルは、ホストの `wl_pointer.enter` のたびに `set_cursor(serial, None)` で窓の上で隠す。kokeWM は自分のカーソルを窓の中に描く(m2-plan 段階 1 の A6)。
   - ログは debug で装置の増減と enter / leave(キーボードの enter は押しているキーの数だけ)。キーの値は書かない(m2-plan 3 の 40)。
2. **ホストに keyboard-shortcuts-inhibit を求める。**
   - ホストに `wl_seat` と `zwp_keyboard_shortcuts_inhibit_manager_v1`(v1)の両方があれば、`open_window` が kokeWM の窓の surface に `zwp_keyboard_shortcuts_inhibitor_v1` を求める(窓を落とすと destroy)。
   - そのとき `HostCaps::mod_key` は Super、どちらかがなければ Alt。設定の `mod = "auto"` はこれに従い、Alt のときはホストの組(Alt+Tab、Alt+Escape、Alt+F4、Ctrl+Alt+BackSpace)を設定のバインドから断る(`config::bindings`。ADR-017 決定 13)。
   - Mod は global の有無で決め、inhibitor の `active` / `inactive` の事象は debug のログに書くだけ。Wayfire(ユーザーの WF は shortcuts-inhibit の plugin を `break_grab = none` で読み込む)と sway はどちらも manager を持つ。
3. **ホストの presentation を使う(M2 の F2)。**
   - ホストに `wp_presentation`(v1)があり、その `clock_id` が CLOCK_MONOTONIC(kokeWM の時計)のときだけ `caps.presentation` にする。違う時計なら debug で書いて使わない。
   - そのとき、バッファを載せた commit ごとに `wp_presentation.feedback` を求める(バッファのない commit は求めない)。feedback は commit の番号つきで `HostState::drain_presentation` に溜まり、`app::nested` が kokeWM のクライアントへの presentation feedback に渡す: presented はホストの時刻、refresh(0 は不明)、seq、flags(ZERO_COPY を除く)、discarded は discarded。
   - ホストの presentation を使わないときは、commit の時刻を presented とし、refresh は不明にする。
   - ペーシングは決定 9 のままホストの frame done で行う(`HostFrameClock` は M2 の F1a で koke-timing に移した)。presentation は時計に入れない。
4. **決定 3 の表を次のように改める。**
   | 区分 | グローバル |
   |---|---|
   | 必須 | (変えない) |
   | あれば使う | zxdg_decoration_manager_v1、wl_seat(min(host, 8))、zwp_keyboard_shortcuts_inhibit_manager_v1、zwp_relative_pointer_manager_v1、wp_presentation(CLOCK_MONOTONIC のときだけ) |
   | 使わない | wl_shm、wp_linux_drm_syncobj_manager_v1(ホストの explicit sync)、fifo / commit-timing、ホストのポインタの制約(pointer lock) |
   - ホストの explicit sync、複数のホストの窓、ホストの pointer lock は M2 でも入れない(m2-plan 1.5 の C16、11 章)。ホストを失うと、前のとおり終了コード 5 で終わる。
5. **e2e の入力の注入**(m2-plan 6.4、14.2 の X1、段階 1 の A10): headless sway の `zwlr_virtual_pointer_v1`(v2)と `zwp_virtual_keyboard_v1`(v1)で、ネストの kokeWM の窓に入力を入れる。注入は `testkit::host_input` で、ハーネスの runtime の中の絶対パスのソケットに、`SO_PEERCRED` の pid が自分の起動した sway のときだけつなぐ。注入の keymap は us(kokeWM はホストの keymap を捨てる)。
6. 範囲外だったもののその後: 決定 6 の「クライアント向けの fractional-scale は M2」は、M2 の A13 で入れた(wp_fractional_scale と viewporter、wl_compositor v6。m2-plan 15.3)。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B10-04 と B10-09 を、直しの波 2 で直した。決定 3 の「必須のグローバルがない、または共通の形式がないホストは終了コード 5」と決定 5 の起動の roundtrip の範囲を広げるだけで、決定は変えない。ステータスも変えない(M2 の追記と一緒に確定する)。

1. **起動の roundtrip は 5 秒で諦め、終了コード 5 で終わる**(決定 3 と決定 5 に足す。B10-04)。
   - 前は、起動の Wayland の roundtrip(registry、既定の dmabuf feedback、決定 5 の形式の probe)に期限がなく、接続を受けたまま答えないホスト(止まったものなど)の前で kokewm が期限なく止まった。起動の間は `app::entry` がシグナルをブロックしているので、Ctrl+C も効かなかった。
   - 今は、どの起動の roundtrip も 5 秒の期限(TTY が seat を待つのと同じ長さ。CLOCK_MONOTONIC の timerfd を接続と並べて poll する `AnswerDeadline` と `roundtrip_within`)で待ち、過ぎれば `HostError::Unanswered` で終わる。終了コードは、必須のものが欠けたホストや起動の間に失ったホストと同じく 5(`app::entry`)。probe の roundtrip も同じ期限で、作った params とバッファを片付けてから終わる。
   - 待つ間の Ctrl+C は、遅くとも期限で効く(起動が失敗で返ると `Signals` が落ちてブロックが解け、保留のシグナルが既定の動作をとる。TTY の起動の早い失敗と同じ。`docs/architecture.md` の app の「起動の失敗と装置の手放し」の既知の限界)。
   - 試験: `backend::nested::host::tests` の `a_host_that_never_answers_ends_the_start_up_at_the_limit`、`a_probe_the_host_never_answers_ends_at_the_limit`、`app::entry::tests::launch_error_exit_codes`。
2. **dmabuf feedback の形式表は、索引が届くところまでしか読まない**(決定 5 の「形式の候補は、ホストの既定の feedback の … tranche」の読みに足す。B10-09)。
   - 前は、ホストが送る `format_table` の size をそのまま `Vec` の大きさにして読んだ(上限がなく、壊れたか悪いホストは大きな確保を起こせた)。
   - tranche は形式表を u16 の索引で指すので、読むのは 65536 項目 × 16 バイト(1 MiB)まで。その先は読まない(`pread` で、fd の位置はホストのほかのクライアントと共有しうるので動かさない)。ホストの言う size は信じない。
   - 試験: `backend::nested::host::tests::a_format_table_is_read_only_as_far_as_u16_indices_reach`。
3. ネストのホストの頑丈さの残り(普通のバッファの `create_immed` への `failed` を拾う B10-10、ホストの wl_seat の消失に追従する B10-13 の消失の側)は、M3 の R2b に回した(ユーザーの決定、2026-10-08)。inhibitor の `active` / `inactive` の反映と seat の付け直しは、M2 の追記の 2 のまま変えない(B10-UD2)。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、決定と各追記(M2、M2 の Codex の見直し)を、ブランチ `m2` の 96b6baf のコードと照らした。ステータスの 2 つ目の項の「M1a の完了(CP5)で実装との差を確かめ」も、ここで一緒に行った。決定は変えない。食い違いは名前と場所と言い方だけで、ここで直す。

1. **ペーシングは `backend::nested` の外にある**(決定 11)。決定 11 が `backend::nested` に挙げた `pacing` はもうない。決定 9 の予定どおり、M2 の F1a で `HostFrameClock` を koke-timing(`koke-timing/src/host.rs`)に移し、`backend::nested::driver` の `NestedOutputDriver` がそれを持つ。
   - 今の `backend::nested` のモジュールは `formats`、`probe`、`geometry`、`window`、`driver`、`host`、`host_input`(追記 M2 の 1)。`HostSurface` のトレイトは `backend::nested` の `mod.rs` にある。
   - 決定 9 の規則(描く条件、configure にはすぐ描く、ホストのどの出力にも入っていない間の約 1 Hz、1 秒の frame done の見張り、ping への pong)と値(`HIDDEN_INTERVAL` と `STARVATION` は 1 秒)は変わらない。
2. **バッファの大きさの上限は、縦横比を保って縮める**(決定 5 の「buffer_px は 8192 と `ModifierInfo::max_extent` 以下に切り詰める」の言い方を直す)。`HostGeometry::derive`(`backend/nested/geometry.rs`)は、長い辺が上限(`app::nested::host_format` の 8192 と、描画先の形式の最大の辺の小さい方)を超えると、両方の辺を同じ比で縮める(round half away from zero。短い辺は 1 以上)。viewport の destination はホストの論理サイズのままなので、絵は引き伸ばされない。M1a CP1.5 からこの形だった。
3. **正常終了の経路**(決定 13): ホストの close、SIGINT、SIGTERM のほかに、SIGHUP(M1a CP4 から。端末の hangup)と、設定の `exit` のバインド(M2。`NestedApp::request_exit`)も同じ経路(終了コード 0)を通る。終了コード 5 は、起動の `HostError` の `MissingGlobal`、`NoCommonFormat`、`Lost`、`Protocol`、`Unanswered`(`app::entry`)と、実行中にホストを失ったとき(`ExitStatus::HostLost`)。
4. ほかの記述は、96b6baf のコードのとおりだった: Smithay の features(`backend_x11` と `renderer_pixman` がない)、SCTK を使わないこと、CLI の既定(論理 1280x800、スケールはホストに追従)と app_id と title とサーバ側の装飾の要求、必須のグローバルと bind の版(wl_compositor は v4、wl_output は min(host, 4)、wl_seat は min(host, 8))、64x64 の probe と `ProbeLedger`、`HostError::UnprobedFormat`、XRGB8888 → ARGB8888 の順、`WindowState` と `FakeWaylandHost`、追記 M2 の入力(`HostInput`、`PointerSpace`、evdev + 8、`KeyboardReset`、`PointerLeft`、`PointerAxis`、`PointerRelative`、`set_cursor` で隠すこと)、shortcuts-inhibit と `HostCaps::mod_key`、ホストに残す 4 つの組(`config::bindings` の `HOST_KEYS`)、ホストの presentation(CLOCK_MONOTONIC のときだけ。ZERO_COPY を除く)、kokeWM の wl_compositor の v6、e2e の注入の `testkit::host_input` と `SO_PEERCRED` の検査、Codex の見直しの追記の 5 秒の期限(`AnswerDeadline`、`roundtrip_within`)と形式表の 1 MiB の上限(`pread`)と各試験。

## 追記: M3 の R2b(2026-10-10)

M2 の Codex の見直しの追記の 3 で M3 に回した、ネストのホストの頑丈さの残り(B10-10、B10-13 の消失の側)を、M3 の R2b で直した(ユーザーの決定、2026-10-08。B10-UD1)。決定 5 と M2 の追記の 1 を広げるだけで、決定は変えない。

1. **普通のバッファの `create_immed` への `failed` は、ホストを失ったものとする**(決定 5 に足す。B10-10)。
   - linux-dmabuf は `create_immed` の失敗に、プロトコルエラー(INVALID_WL_BUFFER)と、`failed` と無効な wl_buffer のどちらで答えてもよいとする。決定 3 のホスト(wlroots の Wayfire と sway)はエラーで切り、kokeWM はもとからそれを `Stop::HostLost` にした。`failed` で答えるホスト(Hyprland。決定 3 の範囲の外)には、kokeWM は `failed` を聞けなかった: params を `create_immed` の直後に壊したので、wayland-client が後から来た事象を捨てた。無効なバッファが attach された。
   - 今は、登録の params をバッファと一緒に生かし(バッファの登録を外すときと窓を落とすときに両方を壊す。仕様は params を壊す時を縛らない)、`failed` には error のログを出して `HostError::ImportFailed` をホストの源から 1 回だけ渡して源を外す。app はほかのホストの喪失と同じく `Stop::HostLost`(終了コード 5)。回復は試みない(`create_immed` では roundtrip なしに最初の attach を止められない)。決定 5 の `create_immed`(probe は非同期の `create`)は残す。全部の登録を非同期の `create` にする形(Codex の案)は、決定 5 を変えるので採らない。
   - デバイスの作り直し(ADR-021)の後の登録し直しも、同じ `register_buffer` を通るので同じく拾う。
   - 試験: `backend::nested::host::tests::failed_create_immed_is_host_loss`(偽のホストの `HostScript::FailImmed`。直す前は期限切れで赤)。`rejected_async_create_never_reaches_create_immed` は緑のまま。
2. **ホストの wl_seat が消えたら、leave を合成して seat を release する**(M2 の追記の 1 の「フォーカスのあった装置が消えれば、ホストが leave を送らなくても leave として扱う」を seat の消失に広げる。B10-13 の消失の側)。
   - bind した seat の global の名前を覚え、`wl_registry.global_remove` がそれを名指したら、capabilities を失ったときと同じく relative pointer を壊し、ポインタとキーボードを release し(v3 から)、フォーカスがあれば `PointerLeft` と `KeyboardReset { held: [] }` を合成する(押したキーが上がる)。その後 seat を release する(v5 から。仕様の「the client should now destroy that object」)。出力の消失で `Left` を合成するのと同じ形。wlroots は seat を消す前に leave を送るので、合成は重ならない(フォーカスがなければ何もしない)。
   - 消した seat から後で届く事象は捨てる(v5 より前は release できないため)。
   - 変えないもの(B10-UD2): 新しい seat が出ても bind し直さず(「最初の wl_seat」のまま)、inhibitor は作り直さず、`Mod` は起動の時の global の有無のまま、inhibitor の `active` / `inactive` は debug のログだけ(M2 の追記の 2 と ADR-017 の結果)。seat が消えた後は、ホストから入力が来なくなる(warn のログ 1 行)。
   - 試験: `backend::nested::host::input_tests::removing_the_host_seat_leaves_the_window_and_releases_it`(偽のホストの `HostScript::RemoveSeat`。leave を送らずに global を消す。直す前は赤)。

## 追記: M3 の R2 headless のバックエンド(2026-10-10)

決定 14 の最後の項(`--backend headless` は M3 で作る)の前半を、M3 の R2(m3-plan 3 の 41、5 章の R2)で入れた。ネストの決定は変えない。TTY が本命で、ネストの e2e(headless sway の中)も今のまま残る。headless は、ホストのコンポジタなしで kokeWM を起こす 3 つ目のバックエンドである。

1. **`--backend headless --outputs WxH[@HZ][:SCALE],...`**(`app::cli`)。
   - 出力は左から右へ、この順に並べる(上の辺は 0。次の出力の左は前の出力の論理の右)。名前は `HEADLESS-1`、`HEADLESS-2`、…(wlroots の headless と同じ形)。
   - 各 `WxH` は 1 から 16384 画素、`@HZ` は 0 より大きく 1000 以下で小数 3 桁まで(mHz に直す。なければ 60。下限は下の追記 CP-M3-1a で 2 に改めた)、`:SCALE` は 1/120 の倍数(なければ 1)。8 つまで。`--outputs` がなければ 1920x1080@60 を 1 つ。
   - `--exit-after` に上限はない(ネストと同じ)。TTY とネストの旗(`--connector`、`--nested-size` など)は断る。
2. **モジュールは 3 つに分ける**(決定 11 と同じ分け方)。
   - `backend::headless`(純粋): 出力ごとの合成の vblank(`SyntheticVblanks`)。vblank はセッションの始めから refresh ごと(`seq` 番目は始め + `seq` × refresh。refresh は 1 ms 以上)。queue したフレームは queue の後の最初の vblank を待ち、そこで GPU が終えていればフリップする(KMS が IN_FENCE を待つのと同じ)。終えていなければその vblank を逃し、見た時刻の後の最初の vblank を待つ。フリップの時刻は、ループが見た時刻でなく、待っていた vblank の格子の時刻にする(遅れのないフレームの見えた時刻が vblank と一致する。ADR-006 決定 3)。
   - `output::headless::OffscreenPresenter`: Smithay の `Swapchain`(レンダラの render node の GBM。`app::nested::host_allocator_on` を使う)と `OutputDamageTracker` で、空いたバッファに年齢の分だけ描き、保留のフレームにする。保留は 1 つまでで、保留の間の present は描かずに `SwapchainExhausted`。フリップで見えているフレームになり、前に見えていたバッファが空く。見えているバッファは次のフリップまで読める(mode の変化と年齢のリセットをまたいでも。M3 の C2 のキャプチャが読む)。形式は XRGB8888 で、修飾子はレンダラがそれを描けるもの全部(GBM が選ぶ)。
   - `app::headless::HeadlessApp`: 出力ごとに `VblankClock`(ADR-006 決定 3、ADR-019 決定 9)と `SyntheticVblanks` を持ち、フリップが待ついちばん早い vblank に vblank のタイマを置く。フリップは、その出力のフレームを見せ、クライアントの feedback を vblank の時刻で presented にし(ADR-019 の追記 M3 の R2)、frame callback に答え、残りのダメージを描く。遅いフリップの限度は TTY と同じ 1 秒(WARN)と 12 秒(終了コード 4)。描画の失敗、stats(TTY と同じ形の行で、`output=` の名前、`vblank_seq`、`gpu_done=1`。`in_fence` と `modeset` はない)、`kokectl debug frames`、デバイスロストからの作り直し(`OutputsRebuild`。ADR-021)、終了はほかのモードと同じ道を通る。
3. **headless は入力装置も VT も持たず、出力は `--outputs` のまま変えない**。
   - バインドは kokeWM が自分のキーボードを持つときの Mod(`ModContext::Tty`)で読む。入力は仮想キーボードのクライアントからだけで、ほかのモードと同じ入力の道を通る。
   - `BackendControl` は終了だけを行い、VT、構成、電源、色は `Unsupported`。kokectl の出力の変更と電源も `Unsupported`。
   - `[session] import_environment` は断る(`SessionKind::Headless`。ユーザーのセッションではないため。ネストと同じく WARN を 1 行)。注(2026-12-03、W7 の文書の段。judgment-log 145.7 の J-11360、145.8 の J-11427): 2026-12-01 の readme-and-setup から、断るのは明示の `true` だけ。書かなければ headless とネストでは入れず、WARN もない(ADR-020 の追記「M8 のユーザーの枝」)。
   - GPU は `/dev/dri` の最初の render node(TTY と同じ選び方。`backend::tty::node::render_nodes` を使う)。
4. **読み戻しと `--dump-frames` は R2 に入れない**。見えているバッファを読む口(`OffscreenPresenter::shown`)だけを置き、読み戻しのドメイン操作は M3 の C2 のキャプチャ(`headless_capture` の e2e も)で作る(決定 14 の最後の項の後半)。
5. 試験: L0 の `backend::headless::tests`(格子、逃したフリップ、遅く見たときの時刻、ずれないこと)と `app::cli::tests::headless_outputs`、L2 の `output::headless::tests`(録画のレンダラと memfd のバッファ。最初のフレームの全面、フリップ、保留の間の present、別のバッファ、年齢のダメージ、スキップ、年齢のリセット、mode に従うバッファ)、`app::env_import::tests::a_nested_or_headless_session_never_calls_the_importer`、L3 の `app::headless::gpu_tests`(出力の並び、独立のデバイスで読み戻した窓、格子の上の presentation feedback、refresh に従う frame callback、バックエンドの操作、注入したロストからの作り直し)、e2e の `headless::headless_serves_clients_on_its_outputs_without_a_host`(sway なしで 2 つの出力と foot とテストクライアント、stats のフリップが 60 Hz の格子の上、SIGTERM で終了コード 0、終了の検査。煙の段)。
## 追記: M3 の Z5b(2026-10-10)

ADR-006 の決定 3 と追記 M3 の Z5b。追記 M2 の 3 の「presentation は時計に入れない」を「presentation は歩調に入れない」に改める: ホストの presented は、`NestedOutputDriver::on_host_presented` が `HostFrameClock` に `ClockEvent::Shown { at, refresh }`(0 の refresh は `None`)として渡し、次の描画の目標の提示時刻だけを動かす。描くか、クライアントに答えるか、frame done を待つかは、今までどおりホストの frame done で決める(`the_hosts_presentation_does_not_pace`)。ホストの presentation がない(CLOCK_MONOTONIC でない、`wp_presentation` がない)ホストでは、目標は描画の 1/60 秒後。headless(追記 M3 の R2)は、統合(2026-10-10)から合成の vblank の時刻の `Shown` を `FrameDone` の前に `VblankClock` に渡す(ADR-006 の追記 M3 の Z5b の 3)。

## 追記: CP-M3-1a の直し(2026-10-10)

CP-M3-1a の Codex の見直しの D3-02、D3-03、D3-04 で、上の追記 M3 の R2 を次のとおり改め、補う。

1. **`@HZ` は 2 から 1000**(D3-04。判断の記録 J-372、J-206 を改める)。遅いフリップの限度(1 秒で WARN、12 秒で終了コード 4)は submit から数え、vblank のちょうどに queue したフレームは次の vblank まで 1 refresh 待つ。1 Hz では遅れの警告と vblank が同じ時刻になり(L0 の `app::headless::tests` で確かめた)、0.083 Hz より遅いと、GPU が終えたフレームが vblank の前に失われたことになり、セッションが終了コード 4 で終わっていた。下限は歩調の側の `app::headless::MIN_REFRESH_MHZ`(2 Hz。refresh 0.5 秒で、ループの起きる遅れに 0.5 秒の余裕)で、`app::cli` がそれを使う。限度を refresh に比例させる形は採らない(TTY と同じ限度の意味を変えずに済む)。
2. **フリップの時刻の許し**(D3-02。判断の記録 J-374)。合成の latch はループの `look` である: GPU がフレームを vblank の後、ループが見る前に終えたとき(ループの起きる遅れの内)も、待っていた vblank でフリップし、その時刻で presented にする。時刻が GPU の終わりより前になりうるが、誤差はループの遅れまでで、見えている内容は正しく、headless の時刻はもともと合成のものである。見た時刻を GPU の終わりとみなす形は採らない(headless には GPU の完了の事象がなく、`look` はいつも vblank の後なので、どのフレームも 1 vblank を逃し半分の速さになる)。GPU の終わりの絶対の時刻(Z3 の時刻の較正 `VK_EXT_calibrated_timestamps`、または vblank の直前の完了の確かめ)ができたら、遅れて終えたフレームを次の vblank にし、L0 の試験を足す。
3. **作り直しをまたぐ保留のフレーム**(D3-03。判断の記録 J-375。延期)。ADR-021 のとおり提示部は保留のフリップごと残るので、ロストの前に保留だったフレームは、新しい timeline が古い `last_submitted` から始まるため作り直しの後の最初の vblank で終わったことになってフリップし、見えているフレームになって feedback が presented になる(新しいシーンの描き直しは 1 refresh 後)。TTY の KMS(取り消しで IN_FENCE が signal したバッファをフリップする)とネスト(バッファはもうホストにある)と同じ振る舞いで、見張り(`Recovery::flipped`)は新しいデバイスのフリップを待つのでだまされない。C2 のキャプチャが `shown()` を読むようになると、その 1 refresh の内容が定まらないので、C2 か Z5b で headless だけの `abandon_pending`(提示部と `SyntheticVblanks`、時計にフリップの保留なし、feedback は discarded)を足し、ADR-021 の「提示部は残す」の例外として記す。

## 追記: M3 の C2(2026-10-10)

1. **作り直しをまたぐ保留のフレーム**(上の追記 CP-M3-1a の 3 の延期を終えた): headless は作り直しの後に保留のフリップを捨てる(ADR-021 の追記 M3 の C2 の 3)。
2. **キャプチャ**: キャプチャはシーンから encode し、`OffscreenPresenter::shown()` を読まない(追記 M3 の R2 の「C2 の読み口」は使わなかった。キャプチャは出力の向きの前の framebuffer で、見えているフレームと同じ中身を、カーソルのモードを選んで出すため。ADR-010 決定 2)。`shown()` は今までどおり試験の読み口。
3. **e2e**: `headless::headless_capture`(煙の段。`scripts/e2e-tiers.sh`): sway なしの headless の kokeWM(`640x480@60`)で、grim(sandbox の中のクライアント)が `HEADLESS-1` を ext-image-copy-capture の shm で取り、模様の窓を画素ごとに写す。窓を変えた後の 2 回目も変化を写す。`--census-check` の終了の検査が通る。R2 の「キャプチャの e2e `headless_capture`」。`--dump-frames` はまだない。

## 参照

- [M1a 実装計画](../design/m1a-plan.md)(M1a のユーザー決定、ユーザーの回答、この計画で裁定したこと、ゲート S2、backend::nested、output、ネストバックエンドの設計、テストの backend::nested と e2e、M1a で書く ADR、リスク)
- [設計書 §3.3 開発環境、§7 テスト戦略、§8 マイルストーン](../design/architecture-proposal.md)
- [docs/research/evidence/nested-spike/](../research/evidence/nested-spike/README.md)(S2 のスパイク)、[docs/research/evidence/nested-oracle/](../research/evidence/nested-oracle/README.md)(grim を正解にしてよいことの確認)
- ADR-003(レンダラ境界)、ADR-007(Smithay の features)、ADR-011(描画状態の無効化)、ADR-012(Scale120 と丸め)、ADR-015(外部 dmabuf との同期)
