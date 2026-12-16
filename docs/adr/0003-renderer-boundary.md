# ADR-003: レンダラ境界

- ステータス: 承認済み(2026-09-29)。M1a の追記と、M1b と M2 の完了の照合の追記は M2 の完了(2026-10-08)で実装と照らして確定。M3 の C0 の追記(2026-10-10。`EffectRenderer::Ops` に `CursorOps`)あり。M3 の C2 の追記(2026-10-10。ビューの `CaptureView` と `FrameOutcome::Captured`)あり。M3 の C3 の追記(2026-10-10。描き先のないフレーム)あり。CP-M3-1b の直しの E1 の追記(2026-10-10。`CaptureView::show_cursor`、`Encoded::refused`、`import_awaited_target`)あり。M4 の層とスナップショットの追記(2026-10-10。草案。2026-11-20 の M7 のマージで確定した: ユーザーの答え Q1 の (a)、judgment-log 121.10 の J-8259)と M4 の G5 の GPU の部分の追記(2026-10-10。層の view、待ちの表、保持の点、取り消し、層の時刻)あり。M4 の G6 の追記(2026-10-11。スナップショットのパスの置き場、中身のないテクスチャ、落とした描画の知らせ、置き換えた描画の入力、各 submit の後の保持、終了の前の待ち、窓の素の層、`LayerStore` と `LayerRevision`)あり

## 背景

- kokeWM の Vulkan レンダラは自作 crate にし、Smithay の Renderer 系トレイトを唯一のアダプタ(`vk_smithay`)で実装する。DrmCompositor と OutputDamageTracker は無改造で使う(設計書 §3.2 の案 A)。
- ブラーなどの framebuffer-effect は、Smithay の RenderElement 体系に乗せたい。要素(`elements`)はレンダラの具象型に依存させず、エフェクト拡張トレイトを `elements` 側で定義する(依存性逆転、設計書 §5.2)。
- Smithay の `RendererSuper::Frame<'frame, 'buffer>` は `where 'buffer: 'frame, Self: 'frame` を持つ GAT である。このため、エフェクト拡張をどこに置けるかが型の上で制約される。
- `DrmCompositor::render_frame` は、内部で swapchain のスロットを取り、`Bind` し、`Frame::finish()` まで呼ぶ【事実: `drm/compositor/mod.rs:1509, 2242-2246` → `damage/mod.rs:874, 957`】。swapchain は非公開である(`drm/compositor/mod.rs:1074`)。ダメージが空なら Frame を作らない(`damage/mod.rs:365-367`)。

## 決定

1. **エフェクト拡張は renderer 側のアクセサ `EffectRenderer` にする。**
   ```rust
   pub(crate) trait EffectRenderer: Renderer {
       type Backdrop: Clone + 'static;
       type Ops<'a, 'f, 'b>: EffectOps<Error = Self::Error, Backdrop = Self::Backdrop>
       where Self: 'f, 'b: 'f, 'f: 'a;
       fn effects<'a, 'f, 'b>(frame: &'a mut Self::Frame<'f, 'b>) -> Self::Ops<'a, 'f, 'b> where 'b: 'f;
   }
   ```
   - GAT の where 句の `Self: 'f` は必須である(ないと rust-lang/rust#87479 のエラーになる)。
   - `EffectOps` は `capture_backdrop`(Smithay の `capture_framebuffer` から呼ぶ)と `draw_backdrop`(`draw` から呼ぶ)の 2 段にする。関連型は `Error` と `Backdrop` だけで、テクスチャ型はそれを使う操作を足すときに加える。
   - `EffectOps` は L2 の Smithay アダプタ同士の契約なので、Smithay の `Rectangle<i32, Physical>` を使う。koke-geom への変換は、M1a の `vk_smithay` が DrawOp を作るところで 1 回だけ行う(ADR-012)。
   - 静的ディスパッチに限り、`dyn` での利用は目指さない。
2. **Backdrop は実体の画像ではなく、`finish()` で解決される論理ハンドル(`Clone + 'static`)にする。**
   - 要素 `BackdropElement` は、要素ごとに安定した一意の `Id` を持つ。capture で得たハンドルを、Smithay のエフェクトキャッシュのスロット `BackdropSlot<B>(RefCell<Option<B>>)` に置く。draw ではスロットから取り出して描く。スロットが空なら何も描かない(unwrap しない)。
   - 解決先の中間画像の所有(エフェクトキャッシュとプールの二層)は M4 で決める。
3. **DrmCompositor には出力単位の renderer view を渡す。**
   - `render_frame` の前に、その出力のフレーム計画(`OutputFramePlan`)を持たせた `OutputRenderer<'a>` を作り、それを renderer として渡す。要素列は `&mut OutputRenderer` を使って作る。
   - view は `RendererSuper` の GAT と `context_id()` を元の renderer と同じにする(テクスチャキャッシュが `context_id` をキーにするため)。
4. **Frame は display list にし、submit は 1 フレーム 1 回にする。**
   - `clear` や描画は DrawOp を積むだけで、`finish()` でコマンドバッファ 1 本を記録して 1 回 submit する。framebuffer-effect のための描画の分割点も display list のパスとして表す。
   - ネストしたフレームは独立に submit せず、外側の display list に合流させる。
   - メインスレッドでは GPU を待たない。例外は出力の再構成(モード設定、HDR の切り替え)の同期コミットだけとする。
   - `RenderFrameResult::needs_sync()` が true なら、そのフレームの提示を失敗として扱う。
5. **M0 が保証するのは Renderer / Frame / EffectRenderer の境界だけとする。**
   - testkit の `RecordingRenderer`(DrawOp を記録する)と、出力単位の view `RecordingOutputRenderer<'a>` の両方が、実物の Smithay(rev `928d4a9b`)に対して `EffectRenderer` を実装し、`OutputDamageTracker::render_output` に渡せることをテストで固定する。
   - クライアントのサーフェス描画(ImportMemWl など)と DrmCompositor との互換は M1a で保証する。
   - 決定 3・4(出力単位の renderer view、display list / 1 submit / GPU を待たない)は、設計書 §3.5 の 1 にある戻しにくい決定であり、M0 では検証しない。M1a の実機スパイクと M1b の分割描画ゲート(設計書 §8)で実機検証し、成り立たなければ新しい ADR で置き換える。

## 検討した代替案

- **Frame 側の拡張 `EffectFrame<'frame, 'buffer>`**(niri の AsGlesFrame に近い形): 汎用の境界 `for<'frame, 'buffer> R::Frame<'frame, 'buffer>: EffectFrame<..>` は、Smithay の Frame GAT を写したモックで rustc 1.98.1 では通らなかった(rust-lang/rust#100013。`OutputRenderer<'a>` では `'a: 'static` を要求される)。
- **具象 renderer ごとに RenderElement を実装する**(niri の回避策): `elements` が `vk_smithay` の型に依存し、依存性逆転が崩れる。
- **`render_frame` の後にキャプチャの encode を足す / swapchain の dmabuf を事前登録する(`register_scanout_target`、v0.1–v0.2)**: `render_frame` が `finish()` まで進み、swapchain が非公開なので実現できない。
- **描画ごとに submit する**(upstream のドラフト PR #2165 の形): submit の回数が増え、`finish()` で CPU が待つ。
- **レンダースレッドを作る**: Smithay の状態はシングルスレッドで、submit は 1 フレーム 1 回と軽い。DrawOp はデータなので、必要になったら実行部だけを後から移せる。

## 結果

- 良い点
  - 要素は `impl<R: EffectRenderer> RenderElement<R>` の汎用実装 1 つで、テスト用の renderer と本番の renderer の両方に使える。
  - `RecordingRenderer` の DrawOp ログで、capture と draw の順序を実物の OutputDamageTracker に対して検証できる(ADR-011 のテスト行列)。
- 悪い点・影響
  - GAT とライフタイムの制約が複雑で、トレイトの形を変えるときは再びコンパイル実験が要る。
  - view の委譲実装(M1a では Import 系も含む)を、元の renderer と揃え続ける必要がある。
  - upstream の VulkanRenderer が別の設計で着地する可能性がある。エフェクトは拡張トレイトの裏に置き、6–12 か月後に再評価する。

## 追記: M1a(2026-09-29)

M1a 実装計画の第 4 版に基づく草案。M1a の完了(CP5)で、実装と照らして確定する。決定 3・5 の範囲を、M1a の実装に合わせて具体化する。

1. **Smithay のトレイトは、出力単位の view `OutputRenderer<'a>` にだけ実装する。`VkRenderer` は固有メソッドだけを持つ。**
   - `OutputRenderer<'a>` は `&'a mut VkRenderer` と、その出力のシーン `&'a mut OutputScene`(FP16 のシーンバッファと `SceneHistory`)を借りる。`RendererSuper`、`Renderer`、`Frame`、`Bind<Dmabuf>`、`ImportMem` / `ImportMemWl` / `ImportDma` / `ImportDmaWl` はすべてここに実装し、`ImportAll` は blanket impl から得る。
   - `VkRenderer` 側に Smithay のトレイトが要る箇所はない。`DmabufFeedbackBuilder` と `DrmCompositor::new` には固有メソッドの `main_device` / `render_formats` / `dmabuf_formats` を渡し、遅延 import は `DmabufImporter` の実装から固有メソッドの `import_dmabuf` で行う。
   - これで「出力の計画を持たない renderer の `render()` が、常に `Err(NoOutputPlan)` を返す」という罠をなくす。
   - 決定 3 の「view は `RendererSuper` の GAT と `context_id()` を元の renderer と同じにする」は、「すべての出力の view が同じ型と同じ `ContextId`(`VkRenderer` が 1 つ持つ)を使う」と読む。`RendererSurfaceState` はテクスチャを `TextureId` に downcast するので(`SU/src/backend/renderer/utils/wayland.rs:321-326`)、型か ID が違うと出力ごとに再 import が起きる。
   - 決定 3 の `OutputFramePlan`(色計画、キャプチャの encode 要求)は、M1a の view にはまだ持たせない。読み戻しのドメイン操作(`OutputFramePlan` の readback)はキャプチャと一緒に M3 で足す。
2. **view を作る継ぎ目 `OutputViewSource<S>`**(kokewm-core の `output`)
   - シーン `S` を借りた出力単位の view を作る。関連型 `Tex`(`Texture + Clone + 'static`)と `Err`(`Error + Send + Sync + 'static`)をこの source の側で固定し、`View<'a>: PresentRenderer + ImportAll + RendererSuper<TextureId = Self::Tex, Error = Self::Err>` にする。
   - 本番では `VkRenderer`(`S = OutputScene`)、テストでは testkit の `RecordingRenderer`(`S = FakeOutputScene`)が実装する。
   - `'static` と `Send + Sync` の境界は `PresentRenderer` の関連型には書かず、`OutputViewSource` の `Tex` / `Err` と `present` の where 句に置く。`PresentRenderer` 側に書くと、GAT の `View<'a>` で `'static` を要求して E0310 / E0521 になる(計画 第 4 版、`target/scratch-review-arch`)。
   - 置いた境界は 1 つずつ外すと型検査で落ち(例: `Tex` の `'static` を外すと E0310)、足りないものもない(`docs/research/evidence/seam/`)。
3. **提示に使える出力単位のレンダラ `PresentRenderer: Renderer + Bind<Dmabuf>`**
   - `completion_point(&SyncPoint) -> Option<GpuPoint>` だけを持つ。完了点の取り出し(`VkFence` / testkit の `RecordingFence` への downcast)を、実装ごとに 1 か所に閉じる。
   - app は、クライアントのバッファを保持する点をこの値から取る(ADR-015)。
4. **提示部 `OutputPresenter`**
   - 要素列を renderer で描き、表示先(ホストのウィンドウか KMS)に渡す。提示ごとの追加情報は関連型 `Commit`(ネストは `CommitPlan`、DRM は `()`)にする。`reset_buffer_ages` も持つ(ADR-011 の追記)。
   - 要素列は、出力ごとの描画状態 `OutputRenderState` が view から 1 回だけ作り、`&[E]` で提示部に渡す。DRM とネストで同じ組み立て方になる。
5. **決定 4 の display list と 1 submit の実体**
   - 合成操作は koke-render の公開型 `ops::DrawOp<T>`(`Clear`、`Solid`、`Texture`)にする。GPU の `FrameRecorder`、CPU リファレンスの `RefFrame`、アダプタの純粋な変換関数(`vk_smithay::frame_ops`)が共有するので、アダプタの変換を GPU なしで画像まで確かめられる。
   - `Frame` は変換した DrawOp を `FrameRecorder` に積むだけで、`Frame::finish` が計画を作って `vkQueueSubmit2` を 1 回呼ぶ。`SyncPoint::signaled()` は返さない(ADR-015)。
   - Vulkan の view の `EffectRenderer` と分割描画は、M1a では実装しない。M1b の分割描画ゲートで足す。
6. **決定 5 の M1a の保証**: クライアントのサーフェス描画と DrmCompositor との互換は、GPU なしのコンパイル契約(`vk_smithay/contract_tests.rs`: `output_renderer_satisfies_present_renderer_and_import_all`、`elements_fit_damage_tracker_and_drm_compositor`、`recording_view_satisfies_output_view_source`、`generic_seam_typechecks` など)と、GPU テストで固定する。トレイトごとの実装の対応は、M1a 実装計画の「Smithay アダプタ」の表にある。

## 追記: M1b と M2 の完了の照合(2026-10-08)

m1b-plan.md 10 章で M1b に書く予定だった追記(書いていなかった)を、HEAD(96b6baf)のコードと照らして書く。決定は変えない。

1. **Vulkan の view の `EffectRenderer`**(追記 M1a の 5 の最後の項目。M1b で実装した): `impl EffectRenderer for OutputRenderer<'_>` の `Backdrop` は `VkBackdrop`(koke-render の `BackdropKey` を包む。`Clone + 'static`)、`Ops` は `&mut VkFrame`。`capture_backdrop` は `FrameRecorder::capture`、`draw_backdrop` は `DrawOp::Backdrop` になる。
   - `EffectOps::capture_backdrop` は効果 `BackdropEffect`(`Copy`、`Invert`)も受け取る。`BackdropEffect` は elements の語彙(`elements::effect`)で、koke-render の同じ名前の型への変換は `vk_smithay::frame_ops::backdrop_effect` の 1 か所。関連型は `Error` と `Backdrop` のまま(決定 1)。
2. **Backdrop は決定 2 の論理ハンドルのまま**: ハンドルは出力ごとの表 `Backdrops`(`OutputScene` が持つ)の鍵。捕捉は鍵を予約するだけで、画像は `finish` が確保か再利用し(台帳の `gpu.image.effect_cache`。ADR-005 の追記)、submit が成功したときだけ後のフレームで描ける。描けない鍵の draw は何も描かず、シーンの修復にも数えない(最初の 1 回だけ WARN)。プールは M4 のまま。
3. **display list のパス**(決定 4、追記 M1a の 5): `DrawOp` に `Backdrop` を足した(`Clear`、`Solid`、`Texture`、`Backdrop`)。koke-render の `FramePlan` は順序つきの `Vec<Pass>`(`Delay`、`Scene`、`Effect`、`Encode`。シーンの再開は `Load::Preserve` の `Scene`)で、全部で 1 回の submit のまま。
4. **色は出力ごとのシーンが持つ**: 決定 3 の `OutputFramePlan` はまだ作っていない(キャプチャの encode の要求と一緒に M3 で作る。m3-plan)。encode の計画(koke-color の `EncodePlan`)は、view が借りる `OutputScene` が持ち(`OutputSceneOps::set_encode`)、`OutputRenderState::set_color` が計画を渡して `ColorChanged` で無効化する。
5. **view の境界**(追記 M1a の 2 を広げた): `OutputViewSource::View<'a>` は `PresentRenderer + ImportAll + ImportMem + EffectRenderer + RendererSuper<TextureId = Self::Tex, Error = Self::Err>`。`ImportMem` はオーバーレイの画像(デバッグのカーソル、M2 のテーマのカーソル)の import に使う。`OutputElement<R>`(`R: EffectRenderer + ImportAll`)は、窓のサーフェス、Backdrop、画像、単色の 4 種類。コンパイル契約に `output_renderer_is_an_effect_renderer_that_imports_memory`、`output_renderer_backdrops_are_vk_backdrops`、`overlay_elements_fit_damage_tracker_and_drm_compositor` などを足した。
6. **M2**: 境界のトレイト(`EffectRenderer`、`EffectOps`、`OutputViewSource`、`PresentRenderer`、`OutputPresenter`)は変えていない(`PresentError::Host` の doc だけ)。複数の出力では、どの出力の `OutputRenderState` も 1 つの `VkRenderer` から自分のシーンを借りた view を作る(追記 M1a の 1 の読みのとおり、`ContextId` は 1 つ)。
7. **決定 4 の待たない規則の周り**(事実だけ):
   - `needs_sync` で提示を失敗にするのは、TTY では fence が未完了のときだけ(ADR-015 の追記 M1a 段階 4 の 4)。
   - メインスレッドが GPU を待つのは、決定 4 の例外(出力の再構成の同期コミット。ADR-015 の追記の modeset のフレーム、ADR-008 の色の commit)のほかに、終了の `Runtime::exit`(GPU の完了を最大 10 秒待つ `CompletionWatch::settle`。`EXIT_GPU_TIMEOUT`)とデバイスの破棄(`vkDeviceWaitIdle`)がある。フレームの経路では待たない。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

照合の追記の 7 の待ちの扱い(案は git の外の `target/premerge/adr-status-proposal.md` の A4)に、ユーザーが推奨どおりに答えた(2026-10-09、「全部すすめで」)。決定は変えない。

1. 決定 4 の「メインスレッドは GPU を待たない」は、フレームの経路の規則と読む。終了の待ち(`Runtime::exit` の `CompletionWatch::settle`。最大 10 秒、`EXIT_GPU_TIMEOUT`)と、デバイスの破棄の `vkDeviceWaitIdle`(`DeviceShared` の Drop)は、この規則の外として受け入れる。

## 追記: M3 の C0(2026-10-10)

決定 1 のアクセサの `Ops` に、もう 1 つの境界 `CursorOps`(`elements::cursor`)を足した: `type Ops<'a, 'f, 'b>: EffectOps<Error = Self::Error, Backdrop = Self::Backdrop> + CursorOps<Error = Self::Error>`。`begin_cursor(region)` から `end_cursor()` までのフレームの呼び出しはカーソルのもので、アダプタはそれをシーンでなく出力のカーソルのタイルに重ねる(koke-render の `FrameRecorder::draw_cursor`。ADR-010 の追記 M3 の C0)。Smithay の Frame にない操作をレンダラ側のアクセサで足すという決定 1 の形は変えない(GAT の理由も同じ)。koke-render の表示リストは、決定 3 の 1 submit のまま、シーンのパスの後にカーソルのパスを持ちうる。

## 追記: M3 の C2(2026-10-10)

キャプチャのエンジン(ADR-010 の追記 M3 の C2)のために、出力のビューの境界(継ぎ目。`output/view.rs` と `output/render_state.rs`)を 2 つ広げた。統合で確かめる(継ぎ目の変更は統合を通す規則)。決定 1–3 は変えない。

1. **`OutputViewSource::View` に `CaptureView<Error = Self::Err>`**(`output::capture`): `ride(captures)` は出力の次のフレームに乗せるキャプチャをビューに預け(アダプタは出力のシーン `OutputScene` に置き、`VkFrame::finish` が同じ submit で encode する。決定 3 の 1 submit のまま)、`capture_rest()` はどのフレームにも乗らなかったものを永続のシーンから encode する(capture-only の submit。シーンの中身が不明なら何もしない)。どちらも Smithay の `Renderer` にない操作で、決定 1 と同じくレンダラ側に足した(Frame は Smithay の物で、`render_frame` は `finish` まで呼ぶので、後から encode を足せない。決定 3 の代替案)。偽のビュー(`RecordingOutputRenderer`)は何も描かずに求めを落とす。
2. **`FrameOutcome::Captured { point }`**: ダメージがなく Smithay がフレームを作らなかったが、キャプチャを capture-only で提出したとき。バックエンドは Skipped と同じに歩調に渡し、その点の完了を見張る(読み戻しの完了でループが起きる)。
3. **求めの運び方**: キャプチャの求めは `SceneSnapshot::captures` に入る(`State::scene_for` が入れる)。描くものだけの snapshot に描かないものが入るが、3 つのバックエンドの present の道(TTY の HDR の切り替えの黒いフレームを含む)に新しい引数を通さずに済む。答えは求めごとの 1 回きりの切符で app に戻り、`FrameOutcome` には載らない。
4. koke-render: `FrameRecorder::finish_with(encode, color, captures: &[EncodeTarget]) -> Encoded`(`finish` はその写し)、`FrameRecorder::cursor()`、`scene_size()`、`Renderer::encode_scene(scene, targets)`、`Renderer::create_capture_image`、`SceneBuffer::cursor()`、`CaptureImage`、`EncodeDest`、`EncodeTarget`、`CursorDraw`、`Encoded`、`PassTimes::capture`。`Renderer::pipeline` は描き先の代わりに encode の形式を取る(1 つの submit に形式の違う描き先が並ぶため)。

## 追記: M3 の C3(2026-10-10)

窓のキャプチャのオフスクリーン(ADR-010 の追記 M3 の C3 と C4 の 1)のために、描き先のないフレームを足した。決定は変えない。

1. koke-render の `Renderer::offscreen_frame(scene, backdrops)`: `FrameRecorder` の描き先は `Option` になり、描き先のないフレームはシーンを描いて `finish_with` のキャプチャにだけ encode する。
2. vk_smithay の `VkFramebuffer` は、bind した dmabuf か、描き先のない枠(`VkFramebuffer::offscreen(size)`)。`Bind` は今までどおり dmabuf だけで、枠は app(`app::capture::Offscreens`)が作って Smithay の `OutputDamageTracker::render_output` に渡す。`VkRenderer::frame` は大きさを枠から取り、描き先がなければ `offscreen_frame` を始める。testkit の `ExportMem::copy_framebuffer` は枠を読めない(`NotReadable`)。

## 追記: CP-M3-1b の直し E1(2026-10-10)

キャプチャの見直しの直し(ADR-010 の追記 CP-M3-1b)のために、出力のビューの継ぎ目を 1 つ広げ、koke-render の答えを 1 つ足した。決定は変えない。

1. **`CaptureView::show_cursor(region)`**(E1-03): 出力の次のフレームがカーソルを見せる範囲(出力の Physical、transform の前。なければ `None`)を、描くかどうかによらずビューに渡す。`OutputRenderState` の描画が、要素の列から `OutputElement::cursor_region`(`CursorElement::region`)を取って present の前に呼ぶ。アダプタは出力のシーンに置き、次のフレームの始めに取って(取らなければ消える)framebuffer の座標で koke-render の `FrameRecorder::show_cursor` に渡す。Smithay はダメージのないカーソルの要素を描かないので、`CursorOps::begin_cursor` だけではそのフレームのカーソルが分からなかった。testkit の録る描き手は何もしない。
2. **`Encoded::refused`**(E1-02): submit の描き先ごとに、別名で断ったかどうか(`readbacks` と同じ順)。キャプチャの描き先だけを断り、出力の描き先は断らない。アダプタはそれで `CaptureOutcome::Refused` に答える。
3. **`Renderer::import_awaited_target`**(E1-01): 読み手と書き手を呼び手が待つ描き先の import(koke-gpu の `import_awaited_target`)。アダプタは image-copy の dmabuf だけをこれで、別のキャッシュに入れる。

## 追記: M4 の層とスナップショット(2026-10-10。草案。M4 の P0、G6、N4)

M4 の層とスナップショット(m4-plan 3 の 8、10、21、22、34、39、4.2、4.4、PR-01–PR-05)を、土台の前に捨てる枝で確かめた(P0。2026-10-10、Arc A770、validation CoreAndSync。記録 `docs/research/evidence/m4-p0/README.md`)。4 つの道(層の中身、上げより前のスナップショット、入力のバッファの保持、世代の中の所有)はどれも成り立ち、Smithay の patch は要らず、層を別の submit にする案(決定 4 の開き直し)も要らない。決定 1–5 は変えない。決定 2 の「解決先の中間画像の所有(エフェクトキャッシュとプールの二層)は M4 で決める」をここで閉じ(3)、追記 M1a の 1 の「Smithay のトレイトは、出力単位の view `OutputRenderer<'a>` にだけ実装する」を「出力の view と層の view に」と改める(1)。

- 根拠: 成立性のスパイク P0 の記録 `docs/research/evidence/m4-p0/README.md`(以下 RESULTS。9 章の見直しと本文の「見直しの注」を含む)と、`docs/design/m4-plan.md`(第 1 版)。M4 の波 0(2026-10-10)に、P0 の草案(git の外の `target/m4/p0/adr-003-addendum.md`)を P0 の見直しを入れて書き直し、M4 の始めのコミットで入れた。G6 と N4 の完了で実装と照らして確定する(2026-11-20 に確定した。J-8259)。ADR-014 の追記 M4 の 4(上げの順)と組。
- 計画(m4-plan 3 の 10、3 の 34、4.2、4.4)と P0 が食い違う所は P0 の側で決めた(judgment-log J-644–J-651)。計画の本文は改めず、m4-plan の頭の始めの記録がこの追記を指す。

1. **層の view `LayerRenderer<'a>`**: 出力単位の view のほかに、層とスナップショットの中身を描くための view を 1 つ足す。Smithay の `RendererSuper`、`Renderer`、`ImportMem`、`ImportMemWl`、`ImportDma`、`ImportDmaWl` を実装し、`ImportAll` は blanket から得る。
   - `&'a mut VkRenderer` だけを借り、出力のシーンを借りない。`ContextId` と `TextureId`(`VkTexture`)は出力の view と同じにする(追記 M1a の 1 の読み: surface のテクスチャを出力と共有し、import し直さない)。
   - `Framebuffer` は層かスナップショットの画像のハンドル(`LayerTarget`。種類は Layer か Snapshot)、`Frame` は `LayerFrame`。
   - 層の要素は `RenderElement<LayerRenderer>` の型で、出力の `OutputElement<OutputRenderer>` とは別の型になる。素の層の中身を「surface の木」だけにするなら `Renderer + ImportAll` で足りる。SSD のデコレーション、影、カーソルを素の層に入れるなら、`LayerRenderer` にも `EffectRenderer`(backdrop は層の中では何も描かない)と `CursorOps`(何もしない)を足す(G6 で決める。入れるなら層の矩形に含める)。

2. **層のフレームは submit しない**(決定 4 の「ネストしたフレームは独立に submit せず、外側の display list に合流させる」の形)。
   - `LayerFrame` は `frame_ops` の同じ変換で `DrawOp` を層の座標(変換なし)に積み、`finish` でレンダラの**待ちの表**に入れて、すでに signaled の `SyncPoint` を返す。
   - 待ちの表は koke-render の `Renderer`(デバイス全体、レンダラの世代)が持ち、`VkFrame` の下(出力のフレーム)に置かない(m4-plan 3 の 10 と P0 の計画の「`VkFrame` の下の表」を改める)。層は出力の見え方に依らない(PR-02)ので、描く submit は、それを sample する出力のフレームと限らない。
   - 次の submit(出力のフレーム、capture-only の `encode_scene` と `capture_rest`、`flush_uploads` のどれでも)が、始めに **スナップショットのパス → 上げ → 層のパス(→ ミップの生成)** の順で記録する(`record_prologue`)。スナップショットのパスは ADR-014 の追記 M4 の 4 の「上げより前」の印のあるパス。1 フレーム 1 submit(決定 4)は変わらない。同じキューで先に submit されるので、層を描く submit が、それを sample するフレームより後になることはない。出力のダメージがなくフレームが作られないときも、app はフレームを飛ばしたときに `flush_uploads` を呼ぶ(`KC/app/runtime.rs:880`、`KC/app/tty.rs:1411`)ので、待ちはそこで描かれる。
   - submit が受け付けられたら待ちを消す(上げの `settle` と同じ規則)。`SubmitError::Gpu`(キューが受け付けない)なら、描画もバッファも待ちのまま次の submit へ持ち越す。
   - **記録の順は sample の依存で決める**: sample される層を、それを sample する層(合成の層: cube の面、expo の縮図)より先に記録する。同じ層の描き直しは、前の待ちを元の位置で置き換えるか、`plan` が待ちを依存で並べ替える(入れた順に頼らない。P0 の `Renderer::queue` は「前の待ちを消して末尾に足す」で、素 → 合成 → 素の描き直しの順で合成の層が古い中身を読んだ。RESULTS 1 章の 5)。
   - **待ちは入れるときに検査する**: 描き先が自分の入力にない(自分を sample する層は koke-gpu の `TargetIsInput` で submit ごと断られる)、大きさ、世代。それでも記録に失敗した待ちは、その待ちと、その描き先を(直に、またはほかの待ちを通して)sample する待ちを落として持ち主に誤りを返し、入力のバッファを 5 の規則で app の保持に移す(sample する待ちを残すと、次の submit が順の前提なしに記録し、未定義か古い画素を読む。2026-10-11、CP-M4-1 の直し H2-2)。落とさないと、`record_prologue` の誤りで `settle` が呼ばれず、同じ待ちが次のどの submit も(上げも)止め続ける(RESULTS 1 章の 7)。
   - 層とスナップショットとミップの時刻は、**記録した submit** に付く(6)。

3. **決定 2 の解決先の所有(二層)**
   - **層とスナップショットの画像**: 生きている間は `VkRenderer` の `TextureTable` の項目(表の identity の `Weak` と id のハンドル。ADR-014 の追記 M3-0 の Z2 の作り直しの波 A-2)、ハンドルが全部消えた後は、掃除(`TextureTable::sweep_with`)でレンダラの世代のプール(ADR-005 の追記 M4 の `SizeClassPool`)へ返る。プールは、待ちの描画(描き先か、合成の層の入力)に握られている画像を空きに入れない(返しは、その待ちを記録した submit の点の後。P0 の `LayerPool::give_back` はハンドルだけを見て空きに入れた。RESULTS 6 章の 4)。外(fx、要素の包み)は `VkTexture` を包んだハンドル(層の鍵、revision、幾何のずれ)だけを持ち、別の世代では解けない(ADR-021)。
   - **効果のキャッシュ(backdrop)**: Smithay の効果のキャッシュ(`BackdropSlot<B>(RefCell<Option<B>>)`)が持つのは論理のハンドル(`VkBackdrop` = `BackdropKey`。`Clone + 'static`、GPU の物を持たない)で、寿命は Smithay が要素の `Id` で決める(決定 2 のまま)。鍵が何に解けるかは出力ごとの `Backdrops`(`OutputScene` が持つ。追記 M1b と M2 の照合の 2)の表で、その画像はレンダラの世代のプールから借りる。使い回し、予算、遅らせた放しはプールが持つ。鍵の複製が全部消えたら、次に終えたフレームが借りを返す。古い世代の鍵は「無い」に解け(何も描かない)、次のフレームで取り直す。
   - レンダラを落とすと、待ちの描画、層、スナップショット、プールの空きと返しの途中が一緒に落ち、作り直しの `finish_rebuild` は `OldDeviceRetained` を出さない。
   - 台帳の種類はデバイスの寿命の `gpu.image.layer`、`gpu.image.snapshot`、`gpu.image.pool_idle`、`gpu.image.pool_returning` で、出力単位(`OUTPUT_SCOPED`)にもクライアント単位にもしない(P0 で層を `gpu.image.effect_cache` で数えたら、出力を壊した後の終了の検査で `CensusCheckFailed` になった)。backdrop の借りは今のまま `gpu.image.effect_cache`(出力単位)で数える。詳しくは ADR-005 の追記 M4。

4. **層の中身は出力の見え方に依らない。スナップショットは上げより前に写す。**
   - 層の要素は、surface の木の**外接の矩形**(subsurface と popup のはみ出し、CSD の影を含む)の左上を原点に作る(`render_elements_from_surface_tree(.., -bbox.loc, scale, 1.0, ..)`)。窓の幾何の位置は、ハンドルが持つずれ(m4-plan 4.4 の「窓の幾何の左上が 0」を改める)。
   - app が要素の `draw` を全面のダメージで直に呼ぶ。`OutputDamageTracker` を通さない(出力と交わらない要素と、不透明の領域の下の要素を飛ばし、ダメージの範囲しか描かないため。`SU/src/backend/renderer/damage/mod.rs:503-535`)。層のパスは全面を `Load::Clear(透明)` で始める(プールの画像の大きさの刻みの余白も透明になる)。v1 は層の全面を描き直す。
   - スナップショットは「最後に submit された中身」を写す。種を取ってから最初の submit(どの道でも)が写すので、その間に新しい commit の上げが別の submit に記録されることはない(待ちの表をフレームの外に置いた理由の 1 つ)。
   - **種は import しない**: 種は、その context ですでに import したテクスチャ(`RendererSurfaceState::texture(context)`)と、その import の時の幾何だけから作る。種の作り手が import すると、import していない commit の上げを積み、それは同じ submit のスナップショットより後なので、写しは未定義の中身(大きさが変われば新しいテクスチャ)を読む(RESULTS 2 章の 3)。
     - (2026-11-26 の注。judgment-log 141 章): Smithay は attach のたびに surface のテクスチャを落とし、フレームだけが import し直すので、最後のフレームの後の commit(開く途中の窓に多い)にはテクスチャがない。種はそのとき、上げなしにレンダラがまだ持つものを持つ: クライアントの dmabuf(写しを積むときにキャッシュの import を見つけるか、キャッシュに入れない import を作る。dmabuf の import は上げを積まず、中身はすぐある)と、最後に描いた commit と同じ大きさと形式の shm の commit なら、その surface の持続のテクスチャ(最後に描いた commit の画素。今の commit の幾何で描く)。上げより前に写す決まりと、種の作り手が import しない決まりはそのまま。どのレンダラが最後に何を import したかは surface の `LastImport` が持ち、その context で一度も import していない surface は今までどおり飛ばす(J-987 の注)。
   - **まだ中身のないテクスチャは飛ばす**: koke-render の `Texture` に「最初の上げが submit されたか」(`has_contents()`。待ちの上げの表で分かる)を足し、種の作り手が使う(一度も描かれていない surface には古い中身がない)。
   - **スナップショットは層を写さない**: スナップショットのパスは上げと層より前なので、同じ submit で描く層を写すと前の submit の中身(新しい層なら未定義)を写す。種はいつも surface の木から取る(wobbly の網の窓を閉じるときも、窓の surface の木を写す)(RESULTS 1 章の 9)。

5. **入力のバッファの保持**(ADR-015。m4-plan 3 の 34 を改める)
   - 層とスナップショットが sample する client の `Buffer` は、待ちに入れたときから待ちの表が持つ(`VkRenderer::hold_offscreen_inputs`)。ghost と grid の種が自分で `Vec<Buffer>` を持つ必要はない(m4-plan 4.4 の「種を取ってから submit の成功まで自分で持つ」を、待ちの表が兼ねる)。
   - 待ちを記録した submit が受け付けられたら、**その submit の点**で app の保持(`ClientBuffersInFlight::hold`)に渡す(`VkRenderer::take_submitted_inputs`)。app は、どの submit の道(出力のフレーム、`Offscreens::draw`、`flush_uploads`、`capture_rest`)の後にも `take_submitted_inputs()` を保持に流す。m4-plan 3 の 34 の「そのフレームの `client_buffers` に足す」は、別の出力のフレームや capture-only の submit が記録しうるので、この形に改める。
   - キューが受け付けなかった submit では待ちに残る。失敗の点は今の `FrameError::hold_point` の規則。
   - **ロスト**: 作り直しで古いレンダラを retire する前に、待ちのバッファと記録済みのバッファを app の保持(ADR-021 決定 7 の順、`hold_point` の規則)へ移す。`LostUnproven`(ADR-021 決定 11)では何も放さない(m4-plan 4.7 の「スナップショットの種の `Buffer`」の行を層の入力にも広げる)。
   - **取り消し**: 写す前に種が要らなくなったとき(写す前に窓の ghost が要らなくなった、lock に入った。7)、待ちの描画とそのバッファを一緒に取り消す入口を足す(`cancel`。P0 にはない)。取り消した描画はどの submit も記録していないので、そのバッファは今の規則(置き換えと破棄で release)に戻る。

6. **時刻の印**: koke-render の `PassTimes` に `snapshot`(印 6)、`layer`(印 7)、`mip_gen`(印 8。案)を足す。種類ごとに 1 組(その種類のパスの全部の後に 1 つの印)で、層の数で submit の印(31 個)を使い切らない(m4-plan 3 の 17)。時刻は記録した submit に付き、その層を sample する出力のフレームには付かない(別の出力のフレームが記録すればその submit の時刻、`flush_uploads` が記録すればどの出力のフレームの時刻でもない)。効果の時間の見張りは、これを前提にデバイス全体の種類として見る(ADR-027 の時間の予算)。

7. **待ちが描かれない間**(RESULTS 6 章の 3): 待ちの描画は client のテクスチャと `Buffer` を持つので、submit が 1 回も起きない間は持ち続ける。
   - lock の間は層とスナップショットのパスを走らせない(m4-plan 4.8)。lock に入るとき、待ちの層は取り消し(解除の後に要れば描き直す)、待ちの種は取り消す(その ghost は消え、crossfade は終わりへ飛ぶ)。
   - 全部の出力が DPMS で消えていて、フレームも `flush_uploads` も起きない間は、1 秒ごとのアイドルの保守(`MAINTAIN_INTERVAL`)が、待ちがあれば `flush_uploads` で記録させる(案)。VT を離れている間は submit しない今の規則のままにし、待ちは VT の復帰の後の最初の submit まで残る(その間のバッファは保持のまま)。

### 確かめたこと(P0、Arc A770、validation CoreAndSync)

- L3: 群や policy で隠れた窓、出力の外にはみ出した subsurface、不透明の窓に完全に隠れた窓の層が、木を単独で描いた参照と ±1 コードで一致した。同じフレームの出力のトラッカーは、完全に隠れた窓の要素を `Skipped` にする(試験は `is_none_or(Skipped)` で、G6 では `== Some(Skipped)` に締める)。出力の外は配置の前提として確かめただけで、「トラッカーを通すと層が欠ける」ことは走らせていない。
- L3: 同じ大きさの shm の A → B の commit を同じフレームで上げても、スナップショットは A、画面は B。同じ写しを層(上げの後)にすると B(赤)。
- GPU の上の L2: 層とスナップショットの入力の `wl_buffer.release` は、30 ms 遅らせた submit の完了の前に出ない。保持しないと出る(赤。層の場合だけ)。クライアントが別のバッファを attach したのは submit の後で、「待ちに入れてから submit まで」の保持は作りの上でそうなっているだけ。
- L3 / L2: 層のハンドルを持ったままレンダラを落とすとデバイスは残らない。ヘッドレスの注入のロストで `gpu.devices == 1`、古いハンドルは新しいレンダラで解けない。層の koke-render の `Texture` を外に持つとデバイスが残る(赤。L3 だけ)。どちらの試験も、ロストの時点で記録されていない待ちを持っていない。
- 計測(`#[ignore]`、120 フレーム): 4K の FP16 の層 1 枚の層のパスは p50 0.262 ms、p99 0.304 ms。4K のスナップショットは p50 0.257 ms、p99 0.296 ms。4K の FP16 の層は 1 枚 63.3 MiB。

### まだ確かめていないこと(G6、N4 の試験に入れる)

- スケール 1 以外(1.25、1.5 の層の座標の丸め)、出力の変換、dmabuf の surface の層とスナップショット、popup。
- 記録されていない待ちを持ったままのロストと retire、`LostUnproven` の待ちのバッファ(5)。
- 合成の層の順(2)、待ちの取り消し(5)、記録に失敗する待ち(2。L3: 自分を sample する層を 1 つ入れても、出力のフレームと上げは次の submit で通る)、層を写そうとするスナップショット(4)、commit の直後で import していない窓を閉じる種(4)。
- capture-only の submit(`encode_scene`、`capture_rest`)が待ちを記録する道。待ちに入れてから submit までの保持。走っている submit が sample している層の画像を返して、すぐ次の層に使う(プールの使い回しと barrier)。

### 悪い点・影響

- 委譲の実装を揃え続ける view が 2 つになる(結果の「view の委譲実装を元の renderer と揃え続ける必要がある」が広がる)。
- 層の要素は出力の要素と別の型。デコレーションやカーソルを層に入れるなら、要素の作り手の境界が 2 つの view に広がる(GAT の制約は `OutputRenderer` と同じ形なので通る見込み。推論)。
- スナップショットのパスを上げより前に置くため、ADR-014 の上げの順の契約を改める(ADR-014 の追記 M4 の 4)。
- 層の時刻は記録した submit に付くので、出力ごとの層の時間は分からない。
- 待ちの表が client のバッファを持つ間(submit のない間)は、そのバッファが release されない(7 で限る)。

### 参照(この追記)

- `docs/research/evidence/m4-p0/README.md`(全部。9 章の見直し)、`docs/research/evidence/m4-p0/spike.patch`(`crates/koke-render/src/{renderer,frame,plan,texture,pass_times}.rs`、`crates/kokewm-core/src/vk_smithay/renderer/layers.rs`、`vk_smithay/gpu_tests/p0.rs`、`app/headless/gpu_tests.rs`)
- m4-plan 3 の 8、10、20–22、34、39、4.2、4.4、4.7、4.8、5 章の P0、G5、G6、N4
- ADR-005 の追記 M4、ADR-014 の追記 M4、ADR-015、ADR-021、ADR-027

## 追記: M4 の G5 の GPU の部分(2026-10-10。M4 の波 1 の作業者 1)

上の追記 M4(草案)の 1、2、3、5、6 の層の側を実装した。決定は変えない。スナップショットのパス(上げより前)は ADR-014 の追記 M4 の 4(G0、作業者 2)の後に N4 で入れるので、ここにはない(`OffscreenKind::Snapshot` の画像を借り、数えるところまで)。

1. **層の view**(1): `vk_smithay::renderer::layers` の `LayerRenderer<'a>`、`LayerFrame`、`LayerTarget`。P0 のとおり `&mut VkRenderer` だけを借り、Smithay の 6 つのトレイトを委譲で実装する。`LayerTarget::new(image, inputs)` は描き先の画像と、要素が読むクライアントの `Buffer` を持ち、`finish` が描画と入力を一緒に積む(P0 は描画と入力を別々の呼び出しで積んだ)。スナップショットの画像は `VkSmithayError::NotALayer`。
2. **待ちの表**(2): koke-render の `Renderer` の `PendingLayers<Texture>`(`crates/koke-render/src/offscreen.rs`)。どの submit(フレーム、`encode_scene`、`flush_uploads`)も `record_prologue` で上げの後に記録する。決めたこと:
   - 同じ層の描き直しは元の位置で置き換え、記録の順は sample の依存で並べ替える(純粋な `record_order`。安定。どちらも P0 の見直しの注の 2 つの案の両方)。
   - 積むときに、offscreen の画像でない描き先(`MissingUsage`)と、自分を直に、または待ちの描画を通して sample する描画(`TargetIsInput`)を断る。断った描画は積まない。
   - それでも記録に失敗した描画は、それと、その描き先を推移的に sample する描画(`samples_texture` と `order` と同じ関係)を落として誤りを返す(上げの `record_into` と同じ形。2026-10-11、CP-M4-1 の直し H2-2 で、前の「それだけを落とす」を改めた。L0 `a_failed_draw_takes_the_draws_that_sample_it_with_it`)。`is_draw_pending` が false になったことは、記録されたことを意味しない(記録、置き換え、取り消し、落としを区別しない)。落とした描画を持ち主に知らせる口はまだなく、層の view の使い手(G6)を作るときに入れる(J-772)。入力のバッファは、待ちでなくなった描画として次の `take_submitted_inputs` が保持へ渡す(どの submit も読んでいないので、短い保持で足りる)。
   - 描画は `OffscreenDraw`(id)で名指し、`is_draw_pending`、`pending_draw(layer)`、`cancel_draw` を持つ。
3. **保持の点**(5): 入力は `vk_smithay::renderer::generation::OffscreenInputs` が描画ごとに積んだときから持つ。`VkRenderer::take_submitted_inputs` は、koke-render で待ちでなくなった描画の入力を、**呼んだときのデバイスの最新の submit の点**と一緒に渡す。上の草案の「その submit の点」とは、app が各 submit の後に呼べば同じ(1 つのスレッドで、間に submit がない)。遅く呼べば後の点になり、保持は長くなるだけで短くならない。各 submit の道に記録した点を返す配線(`VkFrame::finish` は koke-render の待ちを借りられない)を足さずに済む。試験 L3 `offscreen_inputs_are_held_until_their_recording_submission_completes`(積んでから submit の前にクライアントが別のバッファを attach しても release されない、30 ms のフレームが記録し、渡された点がそのフレームの点、走っている間は release されない。保持しないと出る赤)。各 submit の後に保持へ流す app の配線は G6。
4. **取り消し**(5): `VkRenderer::cancel_offscreen(image)` が koke-render の待ちを取り消し、入力をすぐ放す(L3 `a_cancelled_layer_draw_lets_go_of_its_inputs`)。lock に入るときの取り消しの配線は N5 と G6。
5. **時刻**(6): `PassTimes::layer`(印 7)。印 6 はスナップショットに取ってある。stats の行と `kokectl debug frames` にはまだ出さない(G7)。
6. **試験**: L0 の `offscreen::tests`(依存の順、置き換え、断り、取り消し、settle、記録の失敗と、それを sample する描画の推移的な落とし)。L3 の koke-render `a_layer_draw_is_recorded_by_whichever_submission_comes_next`(`flush_uploads`、capture-only の `encode_scene`、それを sample するフレームのどれでも記録され、同じ submit の上げが層に見え、刻みの余白は透明、層の時刻が付く)、`a_cancelled_or_refused_layer_draw_is_recorded_by_no_submission`、kokewm-core `a_layer_drawn_through_the_layer_view_shows_its_window`(窓の木を層に描いたものが、出力に描いたものと ±1 で同じ)。

## 追記: M4 の G6(2026-10-11。M4 の波 3 の作業者 1)

上の追記 M4(草案)の 2、3、4、5 の残りと、G5 の追記が G6 に回したものを実装した。決定は変えない。N4 が使うスナップショットのパスの置き場も、波 3 の `plan.rs` と `vk_smithay/frame.rs` の持ち主としてここで入れた(m4-plan 5 章の流れの注)。

1. **スナップショットのパスの置き場**(4): koke-render の待ちの表を `PendingOffscreen<Texture>` にし、描画ごとに段(`offscreen::Phase::{Snapshot, Layer}`)を持たせた。`record_prologue` は **スナップショット(`Submission::render_before_uploads`。ADR-014 の追記 M4 の 4 の印のあるパス)→ 上げ → 層** の順で記録し、種類ごとに時刻の印を 1 つ打つ(`Pass::Snapshot` = 6、`Pass::Upload`、`Pass::Layer` = 7。その種類の描画がなければ印もない)。sample の依存の順(`record_order`)は段をまたいで 1 つの表で決め、記録は段ごとにその順で行う(層がスナップショットを sample するのはよい。同じ submit の先に記録される)。記録に失敗した描画は、段をまたいでそれを推移的に sample する描画と一緒に落ちる。
   - `Renderer::draw_snapshot(snapshot, ops)`: offscreen の画像を sample する操作があれば `RenderError::SnapshotOfOffscreen` で断る(**スナップショットは層を写さない**)。**中身のないテクスチャ**(`Texture::has_contents()` が偽)を sample する操作は落として積む(一度も描かれていない surface には残す古い中身がない)。
   - `Texture::has_contents()`: import した dmabuf はいつも真、画素のテクスチャは最初の上げを記録した submit が受け付けられたとき真(`upload::PendingUploads` が上げごとに `FillMark` を持ち、`settle` の成功で印す)、offscreen の画像は描画を記録した submit が受け付けられたとき真で、プールから借り直すと偽に戻る(`OffscreenImages::count_as` の `Holding::Leased`)。
   - vk_smithay の入口は `VkRenderer::queue_snapshot_draw(image, ops, inputs)`(スナップショットの画像だけ。層の画像は `VkSmithayError::NotASnapshot`)。ops は surface がすでに import したテクスチャ(`RendererSurfaceState::texture(context)`)から作り、**import しない**(N4 の種の作り手の規則。import の上げは同じ submit のスナップショットより後になる)。層の view(`LayerRenderer`)はスナップショットの画像を今までどおり `NotALayer` で断る(種の作り手が import する道を開かない)。
2. **落とした描画の知らせ**(2。J-772 の口): koke-render は落とした描画の id を貯め、`Renderer::take_dropped_draws()`(vk_smithay の `VkRenderer::take_dropped_draws`)が 1 回ずつ渡す。置き換えと取り消しは知らせない。`is_draw_pending` が偽で知らせのない描画は、記録されたもの。層の表はこれで「描いたつもりの revision」を消し、次に要るときに描き直す。
3. **置き換えた描画の入力**(5): 同じ画像の待ちの描画を置き換えたら(`queue_layer_draw` と `queue_snapshot_draw`)、前の描画のクライアントのバッファをその場で放す(`OffscreenInputs::replace`)。どの submit も前の描画を記録しないので、保持は要らない(G5 では「待ちでなくなった描画」として次の submit の点まで持っていた)。
4. **各 submit の後の保持**(5): 各バックエンド(headless、ネスト、TTY)は、ループの 1 回の終わり(出力のフレームとキャプチャのオフスクリーンの後)に `Runtime::take_offscreen_inputs()` を `hold_until` に流す。`Runtime::draw_offscreen_captures` もその submit の後の分を自分の返り値に足す。ループの 1 回の間の submit は、その終わりで最新の submit の点で保持に入る(G5 の追記の 3 のとおり、点は遅くなるだけで早くならない)。1 回の外の submit(作り直しの道など)の記録は、次の 1 回の終わりで渡る。
5. **終了の前の待ち**(5): `Runtime::clients_closed`(終了の手順 3)は、`flush_uploads` で待ちの描画を記録させ、GPU を待って放した後に、記録済みの入力を落とし(GPU は完了したか、もう待たない)、なお待ちの描画を全部取り消して(`VkRenderer::cancel_offscreen_draws`。koke-render の `Renderer::cancel_draws`)入力を放し、窓の素の層を全部忘れてから、クライアント単位の台帳(`vk_smithay.offscreen_pending` を含む)を検査する。
6. **窓の素の層**(4。`app::window_layers::WindowLayers`。`Runtime` が持つ): 窓の popup と surface の木(デコレーションなし)の要素を、木の原点を物理の原点にして作り(`elements::layer::window_layer_elements`)、層の矩形は要素の幾何と窓の幾何(キャプチャと同じ丸め)の外接矩形(`layer_rect`。キャプチャが窓の幾何をいつも全部読めるよう、草案の「木の外接の矩形」に窓の幾何を足した)。描くのは `LayerRenderer::draw_whole`(各要素の `draw` を後ろから、幾何の全部をダメージに、不透明の領域なしで直に呼ぶ。原点のずれは `dst` で引く)。出力の見え方に依らない(隠れた窓、出力の外、覆われた窓)。
7. **`LayerStore` と `LayerRevision`**(3、m4-plan 3 の 39。`vk_smithay::layer_store`): 純粋な表 `LayerStore<K, I, D>` が、層の鍵ごとに画像のハンドル、その画像が見せる revision、最後の描画の id を持つ。`current(key, revision)` は revision が同じなら画像を返す(待ちの描画でもよい。次の submit の先頭で記録され、sample より前)。違えば描き直す: 前の画像が今の世代(`VkRenderer::holds`)で同じ大きさの刻み(`OffscreenImage::resized`)ならそれに、なければプールから借りる。`LayerRevision { content, geometry, composition, device }`: content は素の層の要素の状態(id、commit、幾何、src、transform)の変化の数(`ChangeCounter`)、geometry は層の大きさとスケール、composition は合成の層が合成するもの(素の層では 0)、device はデバイスの epoch。落とした描画(2)の層は描き直す。保守の 1 周期(1 秒)の間に求められなかった層と、窓の消えた層は忘れ(ハンドルが全部消えたら画像はプールへ)、作り直しは全部の画像を忘れる。中身の数(content)は窓が消えるまで続ける(忘れた層を後で描き直しても、キャプチャが前に見た revision と別の中身が同じ revision にならない)。合成の層の使い手(cube の面、expo の縮図)はまだない(E9、E12)。依る 2 つの層の 1 つの submit は koke-render の L3 で確かめた。 注(2026-12-04、W8 の組 K の F2b-a-3。judgment-log 145.9 の J-12041): `app::window_layers` は店に像と、それを描いた時の decodes を一緒に入れる(`Stored { image, decodes }`)。待つ大きいカードが覗く古い層は、今の観察の decodes でなく描いた時の decodes で合わせる(PQ と SDR の取り違えがない)。`LayerStore` そのものは汎用のまま変えない。
8. **試験**: L0(koke-render `offscreen::tests`: 段ごとの記録、スナップショットが offscreen の画像を断る、段をまたぐ落とし、落とした描画の知らせ、置き換えと取り消しは知らせない、受け付けた submit の描き先だけが中身を持つ。`plan::tests` の offscreen の encode。kokewm-core `vk_smithay::layer_store::tests`(revision の表、落とした描画、画像の使い回し、使われない層を忘れる)、`elements::layer::tests`(層の矩形、変わった所)、`generation::tests`(置き換えた描画の入力))。L3(koke-render `layers`: 同じ大きさの shm の A → B の同じ submit でスナップショットは A、テクスチャは B、スナップショットの時刻。中身のないテクスチャを飛ばす。依る 2 つの層の 1 つの submit。offscreen の画像からの encode。kokewm-core `vk_smithay::gpu_tests::offscreen`: 置き換えた描画の入力が submit の前に release される、アダプタを通したスナップショットが入力を持って記録される)。L2(headless: 窓の素の層が同じなら描き直さず、commit で描き直して変わった所がクライアントのダメージ、隠れても同じ層、使われない層を忘れる。各ループの後に記録済みの入力が残らない。待ちの層を持ったままの終了の台帳の検査が通る。窓のキャプチャが素の層から encode される)。赤は写しの木の mutation で見た(`target/m4/wave3/red/`)。
9. **残したこと**: lock に入るときの待ちの層とスナップショットの取り消し(7。N5 と N4)、全部の出力が消えている間の保守の `flush_uploads`(7 の案。VT を離れている間に submit しない規則と合わせて決める)、作り直しの前の待ちの入力の app の保持への移し(5 の「ロスト」。今は quiesce が GPU の完了を証明した後にレンダラと一緒に落ちる。`detach_old_timeline` がフレームの保持を落とすのと同じ点で、`LostUnproven` では作り直さず終了の道に入る)、層を sample する要素と層の revision の要素の commit への写し(草案 RESULTS 1 章の 6。E5、E9 の使い手と)、スケール 1 以外と出力の変換の層の L3、合成の層の使い手。

## 追記: M4 の N4(2026-10-11。スナップショットのパスと ghost の種。M4 の波 3 の作業者 S)

上の追記 M4(草案)の 2、4、5、7 のスナップショットの側を実装した(ブランチ `m3` の 779cace の上の作業木。判断は judgment-log の J-983 から)。決定は変えない。波 3 では `plan.rs` と `vk_smithay/frame.rs` の持ち主は G6 の作業者で、スナップショットのパスの置き場はその作業者に頼む計画(m4-plan 5 章の流れ)だったが、並んで作るため、koke-render の `renderer.rs` と `frame.rs`(`plan.rs` ではない)に最小の形で入れた。統合で G6 の形と合わせる。

1. **待ちのスナップショット**(2): koke-render の `Renderer::draw_snapshot(snapshot, ops)` は層と同じ型の別の待ち(`PendingLayers::numbered_from(2^62)`。`OffscreenDraw` は 1 つの待ちの 1 つの描画を名指す)に積み、`record_prologue` が **スナップショット(印 6)→ 上げ(印 1)→ 層(印 7)** の順に記録する。スナップショットは koke-gpu の上げより前の印のパス(`render_before_uploads`。ADR-014 の追記 M4 の 4 の案 (c))で描く(`frame::PassStage`)。積むときに、offscreen の画像(層)を sample する操作を `ContractError::PassOrder` で断る(層は上げの後に描かれるので、写しは未定義か古い中身を読む。4 の「スナップショットは層を写さない」)。`cancel_draw`、`is_draw_pending`、`pending_draw` は両方の待ちを見る。lock のために `cancel_snapshots()`(待ちを全部取り消して返す)。
2. **中身のないテクスチャ**(4): koke-render の `Texture::has_contents()`。画素のテクスチャは最初の上げを記録した submit が受け付けられるまで false(`Renderer` が最初の上げの待ちのテクスチャを持ち、`settle_uploads` が受け付けで true にする。`DeviceLost` では true にしない)。import と offscreen の画像は true。
3. **種は import しない**(4): `vk_smithay::renderer::snapshots::SnapshotSeed::take(context, surface, scale)` は、その context(`SeedContext`。`ContextId` だけ)で最後に import したテクスチャを `RendererSurfaceState::texture` から取り、Smithay の `WaylandSurfaceRenderElement` と同じ丸めで置き場と `src` を出す(その要素を作る関数は import するので使わない。P0 の種は `render_elements_from_surface_tree` で作った)。一度も import していない surface は飛ばす。single-pixel-buffer は単色の片、alpha-modifier は掛ける。popup は入れない(unmap の前に閉じる)。層の view(`LayerRenderer`、`LayerFrame`)は通さず、`frame_ops` の同じ変換(`FrameSpace::ops`)で操作を作る。層の view のスナップショットの道(P0 の `LayerTarget::snapshot`)は作らず、`NotALayer` のまま。
4. **取る時**: 窓が閉じるのは、クライアントが null の buffer で unmap するときと toplevel が去るとき。unmap では Smithay の `on_commit_buffer_handler` が `RendererSurfaceState` を空にし、buffer を放すので、app は `CompositorHandler::commit` でその前に種を取る(`app::windows::closing`)。種は取った時からクライアントの `Buffer` を持つ(5 の「待ちに入れた時点から保持が始まる」を、種の間も続ける)。
5. **保持**(5): `VkRenderer::queue_snapshot(seed)` は、別の世代のテクスチャと中身のない(2)テクスチャの片をバッファと一緒に落とし、残りを `create_offscreen(Snapshot, ..)` の画像に描く操作にして積み、バッファを `OffscreenInputs` に入れる。app は、どの submit よりも前(`Runtime::process_deferred` の中)に種を積み、各バックエンドが毎回のループの描画の後に `Runtime::take_offscreen_inputs()`(`take_submitted_inputs`)を保持へ流す(層の入力も同じ道。5 の「どの submit の道の後にも」は、毎回のループの終わりに 1 回、その時の最新の submit の点で、とした。保持は長くなるだけ)。試験 L3 `a_snapshots_inputs_are_held_until_its_recording_submission_completes`、L2(GPU)`a_closing_windows_buffer_is_held_until_its_snapshot_is_copied`。
6. **ハンドル**: `Snapshot`(`Rc`。鍵 `SnapshotKey` と `OffscreenImage`。GPU の物を持たない)。レンダラの `SnapshotTable` は鍵から `Weak` で引き、要素は `EffectRenderer::snapshot_texture(key)` でテクスチャを得る(シーンは鍵だけを運ぶ)。鍵はプロセスの中で使い回さないので、古い世代の鍵は新しいレンダラで何にも解けない。
7. **lock とロスト**(7、m4-plan 4.7): lock の始まりで ghost を終え(種も捨てる)、lock の間は `cancel_snapshots` が待ちの写しを取り消してバッファをすぐ放す(どの submit も読んでいない)。作り直しの始まり(`begin_rebuild`)で ghost を終える。記録された写しのバッファは保持の中で、作り直しの今の規則(`detach_old_timeline`)に従い、待ちの写しのバッファは古いレンダラと一緒に落ちる(古いデバイスの仕事が済んだと証明された後)。`LostUnproven` では作り直さない(ADR-021 決定 11)。
8. **計測**: koke-render の L3 `a_full_screen_snapshot_fits_its_gpu_time_budget`(3840x2160 の BGRA8 の窓を FP16 のスナップショットに写すパス、10 回)。A770、validation CoreAndSync で中央値 0.40 ms、最大 0.42 ms(m4-plan 6.3 の Snapshot の予算 0.6 ms の内。P0 の 0.26 ms は全面の四角 1 つの層のパスとの比べで、写しは clear と BGRA8 の sample を含む)。
9. **統合(2026-10-11、M4 の波 3 の統合。J-1035)**: 1 と 2 は作業者 1(G6)の形に合わせた。待ちは 1 つの段つきの表(`PendingOffscreen`、`offscreen::Phase::{Snapshot, Layer}`)で、作業者 S の別の待ち(`PendingLayers::numbered_from`)、`frame::PassStage`、`Renderer` の `unfilled` の列は入れていない。層を sample するスナップショットの断りは `RenderError::SnapshotOfOffscreen`(`PassOrder` ではない。koke-render の L3 の期待もそれに改めた)、中身のないテクスチャの操作は `draw_snapshot` が落とす。`has_contents` は G6 の `FillMark`(画素のテクスチャは上げを記録した submit の受け付けで真、offscreen の画像は描画の記録で真になり借り直しで偽に戻る)。lock の取り消しのために `Renderer::cancel_snapshots()`(スナップショットの段の待ちだけを取り消して返す。新しい L0 `cancelling_a_phase_takes_its_draws_only`)を足した。vk_smithay の入り口は 1 つ: `queue_snapshot(seed)` が種から操作を作り、G6 の `queue_snapshot_draw(image, ops, inputs)` で積む(入力の保持と置き換えはそちら)。ループの 1 回ごとの `take_offscreen_inputs` の流しは G6 と同じ 1 つ。落とした描画の知らせ(`take_dropped_draws`)は今は窓の層だけが受ける(スナップショットの落としは ghost に届かない。記録の失敗の後だけ。J-1037)。
10. **CP-M4-3 の直し(2026-10-14、Q1-1 と Q1-3。J-1037、J-1044–J-1047)**: 9 の最後の穴を閉じた。`Snapshot` は写しの描画(`Snapshot::draw`)を持ち、`Runtime::draw_offscreen_captures` は `take_dropped_draws` を層(`WindowLayers::dropped`)と ghost(`State::offscreen_dropped` → fx の `lose_images`)の両方に配り、落とした写しの ghost はすぐ終わる。`VkRenderer::snapshot_texture(key)` は、画像に中身がなく(`has_contents` が偽)待ちの描画もないとき解かない: 取り消した写し(lock)と落とした写しは、配りの前でも描かれない。2 の印は `Ok` に加えて `FenceExport` と `FenceAttach`(キューは受け付けた)でも付ける(上げと offscreen の描画の両方。`DeviceLost` では付けない)。試験: L0 `a_submission_queued_without_its_fence_fills_its_targets`、`a_ghost_whose_image_was_dropped_ends`、L3 `a_snapshot_belongs_to_its_renderer`(取り消しの後は解けない)、koke-render の L3 `a_snapshot_draw_that_cannot_be_recorded_is_dropped_and_told`、L2(GPU)`a_ghost_whose_copy_was_dropped_ends`。
11. **CP-M4-3 の minor の直し(2026-10-14、M4 の波 5。Q1-2、Q3-1。J-1249 から)**: 待ちの描画の取り消し(`cancel_draw`、`cancel_snapshots`)は、記録の失敗の落とし(J-713)と同じ閉包を取る: 取り消した描画の画像を、直にか他の描画を通して sample する待ちの描画(段をまたいで。写し → 層 → 縮図)も落とし、`take_dropped_draws` で知らせる(取り消した描画そのものは知らせない。呼び手が知っている)。今の製品の層は surface しか sample しないので届かなかった(Q1-2)。全部の出力が暗いか消えた間は、ghost と crossfade を終え(`ghosts_output_cleared`)、ループの毎回の `queue_snapshots` が lock の間と同じく待ちの写しを取り消してバッファを放す(Q3-1。どのフレームも記録しない)。試験: L0 `a_cancelled_draw_takes_the_draws_that_sample_it_with_it`、L2(GPU)`a_ghost_ends_once_every_output_is_dark_or_gone_on_the_gpu`。
12. **飾った窓のゴースト(2026-11-25、M8 の普段使い。judgment-log 139 章)**: 決定と 1–11 は変えない。kokeWM が飾る窓が閉じると、その種は窓のデコレーションの箱(飾った箱を影の届きまで広げたものと、部品の要素の幾何)まで広げる(`SnapshotSeed::grown`: surface は木の中の元の所、ほかは透明。写しの描画は画像を先に clear する)。写しは今のとおりスナップショットのパス(上げより前)で、層を写さない(4)。runtime はループの全部の種の写しを待たせた後に(139.5: 組み立ての層がプールの予算で後の写しを断らせない)、着せたゴーストごとに同じ大きさの Layer の種類の画像を層の view で描く(`LayerRenderer::draw_whole`: 前から、スナップショットを sample する `GhostElement`、窓の出力の最新のフレームのデコレーションの部品)。層の描画は同じ submit で写しと上げの後に記録され(1 の順)、写しを sample するので、写しが落ちれば一緒に落ちる(11 の閉包)。その層は写しの描画を知るスナップショットとして名づける(`VkRenderer::name_drawn`)ので、落ちた組み立ての ghost も 10 のとおり終わる。放しは変えない: 写しのハンドルはすぐ放し、待ちの層の描画がそのテクスチャを持ち、プールはその submit の後に返す(上の追記 M4 の 3。G6)。ghost は組み立てた層だけを持ち、ghost の終わりで放す(ADR-006 の追記 M4 の N4 の 1)。組み立てられなければ広げた写しをそのまま使う(surface だけ。同じ面積)。台帳は ADR-005 の追記 M4 の注。
13. **開く途中で閉じた窓のゴースト(2026-11-26、M8 の普段使い。judgment-log 141 章)**: 決定と 1–12 は変えない。上げより前に写す決まり(1)と、種の作り手が import しない決まり(3。上の追記 M4(草案)の 4 の注)はそのまま。3 と 5 の中身を次のとおり改める。3 の「その context で最後に import したテクスチャを取る、一度も import していない surface は飛ばす」: 最新の commit のテクスチャがない surface(Smithay は attach のたびにテクスチャを落とし、フレームだけが import し直す)は、上げなしにレンダラがまだ持つものを片にする(`Source`): クライアントの dmabuf(`PieceContent::Dmabuf`)と、最後に描いた commit と同じ大きさと形式の shm なら surface の持続のテクスチャ(`PieceContent::KeptShm`。最後のフレームが描いた画素を今の commit の幾何で描く。種は `SurfaceTextureToken::held` で持ち、surface が去っても掃除が消さない)。どのレンダラが今の map の間に何を import したかは surface の `LastImport` が持ち(null の buffer の unmap で忘れる)、その context が今の map の間に一度も import していない surface は今までどおり飛ばす。`take` は `Result<_, NoSeed>` で、単色の片だけが残る木は、ほかの surface を落としていないときだけ種になる(`NoSeed::of`)。5 の「別の世代のテクスチャと中身のないテクスチャの片を落とす」: それに加えて、写しを積む時に dmabuf の片を `snapshot_dmabuf` で解き(キャッシュの import を使いの印なしに、なければキャッシュに入れない import。import は上げを積まない)、持続のテクスチャの片は同じ大きさと形式で残っていれば使う。描けない buffer(覚えた unusable、今 unusable と分かったもの)と stand-in は黒の単色で写し(フレームと同じ)、資源の切れ、誤り、失ったデバイスの片は落とす。別の context の種は何も解かず(`None`)、落とした片の後に単色だけが残る種も `None`(take と同じ決まり)。`None` は runtime が `State::seed_lost` に伝え、閉じる窓なら INFO の 1 行。

## 追記: M4 の E9、E13(2026-10-14。縮図の段とミップ。M4 の波 4 の作業者 MO)

上の追記 M4(草案)の 2 の順「スナップショット → 上げ → 層 → ミップ → シーン」のミップを入れた(ブランチ `m3` の 0b1b046 の上の作業木。判断は judgment-log 23 章)。決定は変えない。

1. **縮図の段**: 待ちの表の段に `offscreen::Phase::Thumbnail` を足した。`Renderer::draw_thumbnail(image, ops)` が積む(ミップの鎖のない画像は `ContractError::MissingUsage`。プールの `OffscreenKind::Thumbnail` の画像だけが鎖を持つ。ADR-005 の追記 M4 の E9、E13)。`record_prologue` は **スナップショット → 上げ → 層 → 縮図 → 記録した縮図の `generate_mips`** の順に記録し、層と縮図のパスのあとに `Pass::Layer` の印、ミップの後に `Pass::MipGen`(印 8)を打つ(縮図がなければ印もない)。縮図は層を sample してよく(同じ submit の先に記録される)、層は縮図を sample しない(縮図より先に記録されるので、その submit の前の中身を読む)。落とした層を sample する縮図は、段をまたぐ今の規則で一緒に落ちる(L0 `thumbnails_are_recorded_after_the_layers`)。
2. **縮図の作り手**(vk_smithay の `renderer::thumbnails`): 窓の素の層の中身(層の画像の左上の層の矩形)を、半分の大きさの縮図の画像の**全面**へ引き伸ばして描く操作を `FrameSpace::ops`(層と同じ変換、linear)で作って積む。全面を埋めるので、大きさの刻みの余白(透明)が小さい level の縁に混ざらない(m4-plan 4.4 の「余白は透明に、UV は中身に clamp」を、余白を作らないことで満たす)。クライアントのバッファは読まない(層だけを sample する)ので保持の入力はない。
3. **sample**: アダプタの `VkTexture` が画像の鎖を知り(`TextureInfo::mip_chain`)、`frame_ops` がテクスチャの描画、面、crossfade のどれでも、鎖のあるテクスチャを縮めて linear で描くときだけ `Filter::LinearMipmap` を選ぶ(拡大と nearest と鎖のないテクスチャは今のまま)。
4. **試験**: L0(koke-render `offscreen::tests::thumbnails_are_recorded_after_the_layers`、`pool::tests::thumbnail_images_have_the_mip_chain_of_their_size_class`、kokewm-core `frame_ops::tests::a_mipmapped_texture_drawn_smaller_samples_its_mips`)、L3(koke-render `layers::a_thumbnail_copies_a_layer_into_a_mip_chain`: 層の前に積んだ縮図が同じ submit で層の後に記録され、Layer と MipGen の時刻があり、level 0 が層、4 分の 1 に縮めた mip の sample が 4×4 の箱の平均(level 2)に平均 1.5 コード以内、bilinear は 8 コード以上離れる)。
5. **残したこと**: CPU の参照の描き手のミップの sampler(参照は今も 1 level で、`LinearMipmap` を `Linear` として描く。縮図の場面の L3 は要所の画素で見た)、縮図を窓の surface の木から直に描くこと(素の層を経ずに半分の大きさで。初めて開くフレームの Layer の時間を約半分にできる。ADR-027 の追記 M4 の波 4 の 7)。

## 追記: M4 の波 4 の作業者 LT(2026-10-14。出力の view の後処理)

決定は変えない。判断は judgment-log の J-1176、J-1177、J-1184。

1. `OutputViewSource::View` の境界に `output::view::PostView`(`post_process(Option<koke_render::Warp>)`: 出力の次のフレームが scene をその歪めで見せる)を足した。vk_smithay の `OutputRenderer` は `OutputScene` に持たせ、`VkRenderer::frame` が `FrameRecorder::post_process` に渡し、そのフレームの `VkFrame` は encode の damage と履歴を Full にする。testkit の recording は何もしない。`OutputRenderState` は描画の前に、シーンの `ScenePost` の歪めを出力の Framebuffer に写して(`PostWarp::on`)渡す。
2. 後処理の変化はシーンの要素で damage を出す(透明の印の要素。歪める間は 1 画素、歪めないときは出力の全部)。歪めの終わりから 1 秒は全部を覆う印で、年を取ったバッファも描き直し、それから印は消える(消すのも全部の damage)。

## 追記: M4 の波 5 の作業者 E2E(2026-10-14。歪めたフレームの damage)

決定は変えない。判断は judgment-log の J-1287(J-1177 の 1 画素の部分を改める)。

1. 上の追記の 2 を改める: 印の要素はいつも出力の全部を覆い、その commit は歪めて描くシーンごとに変わる(`PostOutput::warped` を歪めと一緒に hash する)。歪めたフレームは encode が出力の全画素を書き直すので、提示の先に渡す damage(ネストのホストの `damage_buffer`、パネルの damage clips)も全部でなければならない。1 画素の印のときは、ネストのホストが歪めたフレームの 1 画素だけを描き直し、画面は歪める前のまま(e2e `nested_post::nested_fisheye_lens` の赤)。
2. 代わりに、歪めている間に描くフレームはシーンを全部描き直す(J-1177 が避けたもの)。提示の境(`OutputPresenter`)を変えずに全部のバックエンドに効く形を選んだ。歪めの終わりの 1 秒の全部の印と、歪めたフレームの履歴の Full は変えない。
3. 試験: L2 `elements::overlay::tests::the_post_processing_marker_covers_the_whole_output`、`app::effects::fisheye::l2_tests::every_frame_through_the_lens_damages_the_output`、e2e `nested_post::nested_zoom_wheel`、`nested_fisheye_lens`。

## 参照

- [設計書 §3.2 Vulkan レンダラ、§3.4 調査結果の食い違いと裁定(要素の型)、§3.5、§5.3 主なトレイトの素描](../design/architecture-proposal.md)
- [docs/research/evidence/gatcheck/](../research/evidence/gatcheck/README.md)(Frame 側 / renderer 側のコンパイル実験)
- [docs/research/02-vulkan-renderer.md](../research/02-vulkan-renderer.md)、[docs/research/03-rendering-effects.md](../research/03-rendering-effects.md)
- [M0 実装計画](../design/m0-plan.md)(完了条件 2・3、kokewm-core の elements と testkit)
- [M1a 実装計画](../design/m1a-plan.md)(この計画で裁定したこと、vk_smithay、output、Smithay アダプタ、テストの kokewm-core)
- [docs/research/evidence/seam/](../research/evidence/seam/README.md)(継ぎ目全体の型検査)
- ADR-011(ダメージ履歴)、ADR-012(座標空間)、ADR-014(GPU 資源の所有と unsafe の境界)、ADR-015(外部 dmabuf との同期)
