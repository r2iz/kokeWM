# M4 P0 成立性のスパイクの結果

- 写し: git の外の `target/m4/p0/RESULTS.md` を、M4 の始めのコミット(2026-10-10)でここに写した(本文は変えていない)。同じ所の `spike.patch` は捨てる枝の差分の写しで、参照のためだけに置く(当てない。本体には入れない)。本文の `target/m4/p0/spike.patch` はこの `spike.patch` に当たる。ログ(`target/m4/p0/logs/`)と作業木(`target/wt-m4-p0`)は git の外に残す。土台(G)への結論は ADR-003、005、014 の追記 M4 と ADR-027 に入れた。
- 日付: 2026-10-10
- 計画: `docs/design/m4-plan.md` 5 章の P0(PR-04、PR-01、PR-02、PR-03)、3 の 8、10、21、22、34、4.2、4.4、4.7
- 作業木: `target/wt-m4-p0`(3bec7fa から detached。本体に入れない)。差分は `target/m4/p0/spike.patch`(20 ファイル、+1668 / −46)
- 機械: Intel DG2 Arc A770(`lspci`)。GPU の試験は全部 `scripts/check-gpu.sh -p <pkg> <名前の絞り>` で、`GpuTestEnv` の validation は CoreAndSync(同期の検証あり)。各回の前後で `desktop-fingerprint.sh` は unchanged、`target/locks/no-gpu` はなく、ユーザーの kokewm / kokewm-reap は動いていなかった(見直しの注: `logs/` にあるのは各回の前の指紋 7 つで、全部同じ。前の回の後を次の回の前が兼ねる。最後の回(`reg-core-all.log`、17:02)の後の指紋はログにない)
- ログ: `target/m4/p0/logs/`(`run2.log` が P0 の 5 本、`measure1.log` が計測、`reg-*.log` が回帰)

## 0. 判定

| 道 | 成り立つか | 一言 |
|---|---|---|
| (1) 層の中身 | 成り立つ | 層のための 2 つ目の Smithay のビュー `LayerRenderer` で木の要素を層の座標で作り、`draw` を全面のダメージで直に呼ぶ。描いた中身は koke-render の `Renderer` の待ちの表に入り、次の submit の上げの後、フレームのパスの前に描く。隠れた窓、出力の外の subsurface、完全に隠れた窓の 3 つとも、木を単独で描いた参照と ±1 コードで一致 |
| (2) 上げより前のスナップショット | 成り立つ(ADR-014 の契約を 1 つ改める) | submit の先頭(上げの前)にスナップショットのパスを置いた。同じ大きさの shm の A → B の commit を同じフレームで上げても、スナップショットは A、画面は B。ただし koke-gpu の `UploadAfterPass`(最初のパスの後の上げを断る。ADR-014)を外す必要があった |
| (3) 保持 | 成り立つ | 層とスナップショットが読んだ `Buffer` を、それを記録した submit の点で `ClientBuffersInFlight::hold` に渡す。30 ms の GPU の遅れの間に release が出ない。保持しないと出る(赤) |
| (4) 所有 | 成り立つ | 層の画像はレンダラの `TextureTable`(生きている物)と `LayerPool`(空き)だけが持ち、外は `VkTexture` のハンドルだけ。ハンドルを持ったまま注入のロスト → 作り直しは `OldDeviceRetained` を出さず `gpu.devices == 1`、ハンドルは新しいレンダラで解けない |
| 4K の層 1 枚の GPU の時間 | 層のパス p50 0.262 ms / p99 0.304 ms | 6.3 の Layer の予算 2.0 ms の約 15%。4K のスナップショットは p50 0.257 / p99 0.296 ms(Snapshot の予算 0.6 ms の半分) |

2.3 の止める点(「層の中身を VkFrame の中で描けない」「上げより前のスナップショットのパスを置けない」)には当たらない。Smithay の patch は要らない(ADR-002 決定 4 の承認は不要)。層を別の submit にする案(ADR-003 決定 4 の開き直し)も要らない。ただし (2) は ADR-014 の契約の変更なので、土台に入れる前にユーザーに確かめてもらう点として 6 章に挙げる。

## 1. 道 (1): 層の中身

### どう作ったか

- **層のビュー** `vk_smithay::renderer::layers::LayerRenderer<'a>`: `&mut VkRenderer` を借り、Smithay の `RendererSuper`、`Renderer`、`ImportMem`、`ImportMemWl`、`ImportDma`、`ImportDmaWl` を `OutputRenderer` と同じく委譲で実装する(`ImportAll` は blanket)。`ContextId` と `TextureTable` は出力のビューと同じなので、surface のテクスチャは出力と共有で、import し直さない。
- **層のフレーム** `LayerFrame<'frame>`(Smithay の `Frame`): 描き先は `LayerTarget`(層の画像のハンドル `VkTexture` と種類 Layer / Snapshot)。`FrameSpace` を層の大きさと変換なしにして、`frame_ops` の同じ変換で `DrawOp` を積む。`finish` は submit せず、koke-render の `Renderer::draw_layer(target, ops)`(か `draw_snapshot`)に入れて、すでに signaled の `SyncPoint` を返す(ADR-003 決定 4 の「ネストしたフレームは独立に submit せず外側に合流」と同じ形)。
- **要素の作りと描き**(試験の `draw_offscreen`): `render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<LayerRenderer>>(lr, surface, -bbox.loc, scale, 1.0, ..)` で木の要素を層の座標で作り、後ろから `element.draw(&mut frame, src, geometry, &[geometry の全面], &[], None)` を直に呼ぶ。出力のダメージのトラッカーを通さないので、出力と交わらない要素も不透明の領域の下の要素も描く。
- **koke-render の待ちの表** `Renderer.offscreen: PendingOffscreen { snapshots, layers }`(1 つの層に待ちは 1 つ。同じ層の描き直しは前の待ちを置き換える)。どの submit も始めに `record_prologue` で **スナップショットのパス → 上げ → 層のパス** を記録し(フレームの `submit`、`encode_scene`(capture-only)、`flush_uploads` の 3 つの道の全部)、受け付けられたら待ちを消す(上げの `settle` と同じ規則。`SubmitError::Gpu` なら次に持ち越す)。層のパスは `plan::offscreen_pass`: 層の全面を `Load::Clear(透明)` で始め、`SceneDraws` の同じ変換で全部の操作を描く。描き先は FP16 で、シーンのパイプラインをそのまま使う(新しいパイプラインはない)。
- **層の画像**: koke-render の `Renderer::create_layer(size)`(Rgba16Float、sampled + render_target + copy_src、新しい台帳の種類 `gpu.image.layer`)。koke-render の `Texture` に `Source::Rendered(Image)` を足し、シーンは普通のテクスチャとして sample する(`render_texture_from_to`、`TextureRenderElement`)。

### 試験(L3、`vk_smithay::gpu_tests::p0`)

- `p0_a_layer_holds_the_whole_window_whatever_the_output_shows`: 窓 A(64x48 の模様)に、右下へはみ出す subsurface(48, 32 に 64x48)、窓 B(出力より大きい不透明の白)。出力は 100x60 で、A の木を (40, 10) に置く。3 つの場合それぞれで、A の層を描いて待ちに入れ、出力のフレーム(トラッカー経由)の submit がそれを記録したこと(`take_submitted_inputs` が 1 件、バッファ 2 つ)を見て、層を 112x80 に 1:1 で描いて読み、A の木を単独でトラッカーで描いた参照と比べる(±1 コードを越える画素 0)。
  - 隠れた窓(群や policy で隠れた): 出力の要素列に A がない。
  - 出力の外: トラッカーの要素の幾何が出力に切られている(赤)。層には subsurface の全部がある。
  - 完全に隠れた: トラッカーの `RenderElementStates` で A の要素が `Skipped`(赤)。層には A の全部がある。
- 「同じ submit でシーンの前」: 道 (2) の赤の側(層として描いて同じフレームのシーンが sample する)が、層を描いた submit で sample しても正しい中身になることを示す。
- **見直しの注(赤の強さ)**: 緑の側(層 = 単独の参照、±1)は本物で、層の道が壊れれば落ちる。赤の側は弱い。「出力の外」の赤は定数の配置(subsurface の幾何が出力からはみ出す)を確かめるだけで、トラッカーを観ていない。「完全に隠れた」の赤は `is_none_or(Skipped)` なので、状態がなくても通る(Smithay の実装では完全に隠れた要素は `Some(Skipped)`。`third_party/smithay/src/backend/renderer/damage/mod.rs:526-535`。G6 で試験を入れるなら `== Some(Skipped)` に締める)。「トラッカー経由で層を作ると欠ける」こと自体は走らせていない。また、この試験で「出力のフレームの submit が層を記録した」を示すのは `take_submitted_inputs` の帳簿だけで、画素ではない(記録されなくても、後の `shown` の submit が先頭で層を描くので画素は合う)。画素で同じ submit を示すのは道 (2) の赤の側。
- 付随して、3 つ目の場合(Covered)の層の画像は、1 つ目の場合の画像がプールから戻った物になる(2 つ目のフレームの始めの掃除で返り、3 つ目の `create_layer` が `take` する)。全面の `Load::Clear` で前の中身が残らないことは、ここで偶然に確かめている。

### 土台(G)が計画から変えること

1. **表の持ち主は `VkFrame` の下でなく、koke-render の `Renderer`(デバイス全体、レンダラの世代)**。計画 3 の 10 と P0 の「`VkFrame` の下の表」は、「レンダラの待ちの表を、次の submit(どの出力のフレームでも、capture-only でも、`flush_uploads` でも)が始めに記録する」に改める。層は出力に依らない(PR-02)ので、描く submit はそれを sample する出力のフレームと限らない。同じキューで先に submit されるので、sample するフレームより後になることはない。出力のダメージがなくフレームが作られないときも、app はフレームを飛ばしたときに `flush_uploads` を呼ぶので(`runtime.rs:880`、`tty.rs:1411`)、待ちはそこで描かれる。
2. **層を描く入口は 2 つ目のビュー `LayerRenderer`(Smithay の `Renderer` の実装)と `LayerFrame`**。ADR-003 の追記 M1a の 1「Smithay のトレイトは出力単位のビュー `OutputRenderer` にだけ実装する」を「出力のビューと層のビューに」と改める(ADR-003 の追記の案、`adr-003-addendum.md`)。層の要素は `RenderElement<LayerRenderer>` の型で、出力の `OutputElement<OutputRenderer>` とは別の型になる。G6 で `window_elements` などの作り手(`R: EffectRenderer + ImportAll`)を層にも使うなら、`LayerRenderer` に `EffectRenderer`(backdrop は層の中では何も描かない)と `CursorOps`(何もしない)を足す。素の層の中身を「surface の木 + デコレーションの単色」に限るなら、`Renderer + ImportAll` だけで足りる。
3. **層の矩形は窓の幾何でなく、surface の木の外接の矩形**(subsurface と popup のはみ出し、CSD の影を含む)。計画 4.4 の「層の座標(窓の幾何の左上が 0)」は、「木の外接の矩形の左上が 0。窓の幾何の位置はハンドルが持つずれ」に改める。デコレーション(SSD)と影を素の層に入れるかは G6 で決める(入れるなら外接の矩形に含める)。
4. **層の描き直しは全面**(v1。計画どおり)。`Load::Clear` で余白も透明になるので、4.4 の「プールの画像の余白を clear」は層のパスが兼ねる。
5. **合成の層(cube の面、expo の縮図)は、それが sample する素の層より後に記録する**。スパイクの待ちは入れた順に記録するが、`Renderer::queue` は同じ層の待ちを「前の待ちを消して末尾に足す」で置き換える(見直しの注)。素の層 A → 合成の層 C(A を sample)と入れた後、同じ submit の前に A を描き直すと、順が C → A になり、C は A の古い中身(新しい A なら未定義)を読む。G6 は「入れた順」に頼らず、置き換えは元の位置で行うか、`plan` が待ちを sample の依存で並べ替える(L0: 描き直しを挟んでも素 → 合成)。層が自分を sample すると koke-gpu の `TargetIsInput` で submit が断られるので、その前に弾く(7 も見る)。
6. **層を sample する要素は、層の revision が変わったらダメージを出す**(commit の数を進める)。そうしないと、層を描き直しても出力は描き直さない(3 の 39 の revision をそのまま要素の commit に写す)。
7. **(見直しで足した)記録に失敗する待ちは、そのままでは全部の submit を止める**: `record_prologue` の誤りは `?` で submit の前に返り、`settle` が呼ばれないので、待ちは残り、次の submit(どの出力のフレームも、capture-only も、`flush_uploads` も)が同じ誤りで落ち続ける(上げも同じ待ちの後ろで止まる)。G6 は、入れるときに検査する(描き先が自分の入力にない、大きさ、世代)か、記録に失敗した待ちを落として持ち主に誤りを返し、その入力のバッファを `hold_point` の規則で app の保持に移す。L3: 自分を sample する層を 1 つ入れても、出力のフレームと上げは次の submit で通る。
8. **(見直しで足した)層の時間の帰属**: 待ちはどの submit が記録するか決まらないので、`PassTimes::layer` と `snapshot` は「その層を sample する出力」でなく「たまたま記録した submit」に付く。別の出力のフレームが記録すればその出力の Layer の時間になり、`flush_uploads` の submit が記録すればどの出力のフレームの時間にもならない。3 の 18 の見張り(道の種類と出力ごと)と G7 は、これを前提にする(案: 見張りを出力ごとでなく「その世代の Layer と Snapshot の時間の窓」で見る、または待ちに「どの出力のための層か」を付けて出力の順に記録する)。
9. **(見直しで足した)スナップショットが層を sample するとき**: スナップショットは上げと層の前なので、同じ submit で描く層は前の submit の中身(新しい層なら未定義)で写る。層を写すスナップショット(wobbly 中の窓の ghost など)は、2 章の 4 の「中身のない物を飛ばす」を層にも広げる。

## 2. 道 (2): 上げより前のスナップショット

### どう作ったか

- `LayerTarget::snapshot(handle)` の `LayerFrame::finish` が koke-render の `Renderer::draw_snapshot` に入れ、`record_prologue` が **上げより前** に記録する(時刻の印は `Pass::Snapshot`)。
- **ADR-014 の契約の変更**: koke-gpu の `Submission::upload` / `record_upload` は、最初の `render` の後を `ContractError::UploadAfterPass` で断っていた(ADR-014 決定の M1a の項「`Submission::upload` は、最初の `render` の後(`UploadAfterPass`)…で Err にする」)。スナップショットのパスは描画(render pass)なので、その後の上げが断られる。スパイクでは `rendered` の旗と 2 つの検査を外し、`record_upload` の始めで開いたパスを閉じる(`end_pass`)ようにした。順序は画像ごとの追跡の状態からの barrier(Sampled → CopyDst。WAR なので実行の依存だけ)が守る。同期の検証(CoreAndSync)は全部の試験で 0 件。`UploadAfterPass` の変種は残したが返さない。
  - koke-gpu の試験 2 つを新しい契約に書き換えた: `upload_after_a_pass_is_recorded_in_order`(パスの前の copy は 1、パスの後の上げの後の copy は 2)、`staged_upload_is_recorded_by_a_later_submission`(パスの後の上げが通り、その前の copy は古い画素)。
  - 代わりの案(契約を変えない): 持続の shm のテクスチャを上げの前に転送の copy(`vkCmdCopyImage`)で写し、合成は上げの後にする。全部の shm テクスチャに TRANSFER_SRC が要り(Intel の圧縮への影響は未測定)、surface ごとの一時の写しが要り、形式の組の制約もあるので採らなかった。

### 試験(L3)

- `p0_a_snapshot_is_drawn_before_the_uploads_of_its_submission`: 64x48 の模様の窓を 1 回描き(持続のテクスチャに A)、スナップショットの種(木の要素)を待ちに入れ、クライアントが同じバッファ(同じ大きさ)のプールを反転して commit(B)。次のフレームで、窓(import が B の上げを積む)を左に、スナップショットを右に描く: 左は B、右は A(±1 を越える画素 0)。同じ写しを層(上げの後)として描くと右も B になる(赤)。

### 土台(G)が計画から変えること

1. **G0 に ADR-014 の契約の変更を足す**: 「上げは最初のパスの前だけ」をやめ、「上げはパスの後でもよい。順序は追跡の状態の barrier が守る」にする。4.3 の表に行を足し、koke-gpu の試験(上の 2 つ)を土台に入れる。ADR-014 の追記にする(6 章で確かめる)。
   - **見直しの注(試験が足りない)**: koke-gpu の `upload_after_a_pass_is_recorded_in_order` のパスは texture を入力に宣言するだけで draw を記録しないので、シェーダの読みがなく、読み → 上げの書き(WAR)の barrier を同期の検証が調べる機会がない。2 つの copy の値が見るのは転送どうしの順だけ。WAR を本当に通したのは P0 の L3(スナップショットのパスが持続のテクスチャを sample し、同じ submit の上げがそれを書く。CoreAndSync で 0 件)だけ。G0 の koke-gpu の試験は、パスで texture を sample して描き(描き先を読む)、その後に上げ、描き先が古い値、texture が新しい値、同期の検証 0 件、を見る形にする。
   - **見直しの注(第 3 の案)**: 6 章の 1 と 7 章に、契約を全部外さずに狭める案を足した。
2. **スナップショットは「最後に submit された中身」を写す**。種を取ってから最初の submit(どの道でも)が写すので、その間に新しい commit の上げが別の submit で記録されることはない。待ちの表をフレームの外(koke-render の `Renderer`)に置いたのはこのため(フレームだけが写すと、間の `flush_uploads` や capture-only の submit の上げが先に持続のテクスチャを書き換える)。
3. **種は import しない**(N4、E11 への新しい条件): スパイクの種は `render_elements_from_surface_tree` で作るので、その surface に import していない commit があると、その場で上げを積む(大きさが変わっていれば新しいテクスチャを作り、その最初の上げは同じ submit のスナップショットより後なので、未定義の中身を読む)。種は「この context ですでに import したテクスチャ」(`RendererSurfaceState::texture(context)`)と、その import の時の幾何だけから作る関数にする。試験の場合(種の前に import 済み)では問題は出ない。
4. **まだ中身のないテクスチャを飛ばす**(4.4 の「一度も描かれていない surface は飛ばす」): koke-render の `Texture` は「最初の上げが submit されたか」を持っていない。G で `Texture::has_contents()`(待ちの上げの表で分かる)を足し、種の作り手が使う。

## 3. 道 (3): 保持

### どう作ったか

- `VkRenderer::hold_offscreen_inputs(buffers)`: 層かスナップショットの要素が sample する `Buffer`(`WaylandSurfaceRenderElement::buffer`)を「待ち」に入れる。
- 待ちの描画を記録した submit が受け付けられたとき(`VkFrame::finish`、`capture_rest`、`flush_uploads` の 3 つ)、`OffscreenInputs::submitted(point)` が待ちを `(その submit の点, Vec<Buffer>)` に移す。app は `take_submitted_inputs()` で取り、`ClientBuffersInFlight::hold(point, buffers)` に渡す。

### 試験(L2 相当を GPU の上で)

- `p0_offscreen_inputs_are_held_until_their_submission_completes`: 層の場合とスナップショットの場合で、種のバッファ X を保持に入れ、`--debug-gpu-delay` と同じ 30 ms の遅れのフレームで記録し、クライアントが別のバッファを attach(Smithay が X を放す)。フレームがまだ走っている(`completed() < point` を確かめる)間に X の `wl_buffer.release` が出ない。完了して `release_completed` の後に出る。待ちを submit で落とすと、走っている間に release が出る(赤)。
- **見直しの注**: 赤と緑の違いは `buffers` を `hold` に渡すか落とすかだけなので、緑の「出ない」は確かに保持による。ただし、(a) `hold` を呼ぶのは試験で、app の配線(各 submit の道の後に `take_submitted_inputs` を流す)は試していない、(b) クライアントが別のバッファを attach するのは submit の**後**なので、「待ちに入れてから submit まで」の保持(3 の「種を待ちに入れた時点から保持が始まる」)は作りの上でそうなっているだけで、試験はない、(c) 赤は層の場合だけ。

### 土台(G)が計画から変えること

1. **保持の点は「app が描いたつもりの出力のフレーム」でなく、「待ちを記録した submit」**。表がデバイス全体なので、別の出力のフレーム、capture-only の submit、`flush_uploads` が記録しうる。3 の 34 の「そのフレームの `client_buffers` に足す」は、「待ちを記録した submit の点で保持に渡す」に改める。G6 では、`Runtime` が各 submit の道(出力のフレーム、`Offscreens::draw`、`flush_uploads`)の後に `take_submitted_inputs()` を `hold` に流す(スパイクでは試験が流した。`FrameOutcome` には載せていない)。
2. **失敗の扱い**: `SubmitError::Gpu`(キューが受け付けない)なら、描画もバッファも待ちのまま次の submit へ持ち越す(上げと同じ)。`DeviceLost` などでは koke-render は描画の待ちを消すが、スパイクの `OffscreenInputs` はバッファを待ちに残し、レンダラと一緒に落ちる。**`LostUnproven`(ADR-021 決定 11)では落としてはいけない**ので、G6 / N4 は作り直しで古いレンダラを retire する前に、待ちと記録済みのバッファを app の保持(`hold_point` の規則)へ移す(4.7 の「スナップショットの種の `Buffer`」の行を層の入力にも広げる)。
3. ghost と grid の種(4.4)は「種を取ってから submit の成功まで自分で `Vec<Buffer>` を持つ」としていたが、`hold_offscreen_inputs` の待ちがその役をする(種を待ちに入れた時点から保持が始まる)。種を捨てる(写す前に窓が消えた、lock)なら待ちの描画とバッファを一緒に取り消す API が要る(スパイクにはない)。

## 4. 道 (4): 所有

### どう作ったか

- 層の画像(koke-render の `Texture`)は、生きている間は `VkRenderer` の `TextureTable` の項目(計画の `LayerStore` の代わり。表の identity の `Weak` と id のハンドル `VkTexture` がそのまま使える)、ハンドルが全部消えたら掃除(`TextureTable::sweep_with`)で `LayerPool`(空きの画像、最大 8)へ返る。待ちの描画は koke-render の `Renderer` が持つ。どれもレンダラと一緒に落ちる。外(fx、要素、試験)が持つのは `VkTexture` だけ。
- `LayerPool::take` は同じ大きさの空きを使い回す(スパイクは大きさの刻みも 2 秒の放しもない。G5)。

### 試験

- L3 `p0_layer_images_belong_to_the_renderer_generation`: 自前のデバイスで 2 枚の層を描き、1 枚のハンドルを落として掃除 → 空きが 1、もう 1 枚のハンドルを持ったまま `retire` → `device.destroy()` が通り `gpu.devices` が 0、別のレンダラでハンドルが解けない。層の koke-render の `Texture` を外に持つと `destroy()` が断られる(赤)。
- L2(app、ヘッドレス)`p0_a_layer_handle_held_across_a_device_loss_leaves_one_device`: 窓の層を runtime のレンダラで描き、ハンドルを持ったまま `inject_gpu_lost` → `rebuilds() == 1`、止まらない(`OldDeviceRetained` なし)、`gpu.devices == 1`、古いハンドルは新しいレンダラで解けない、新しいデバイスで層を描き直せる、終了の台帳の検査も通る。
- **見直しの注**: 赤(koke-render の `Texture` を外に持つとデバイスが残る)は L3 にだけあり、L2 は緑だけ(外に持つのは `VkTexture` だけなので、残りうる物がない)。どちらの試験も、ロストや retire の時点で**記録されていない待ち**(`PendingOffscreen` の描画と `OffscreenInputs` のバッファ)を持っていない(L3 も L2 も `flush_uploads` で先に空にする)。「待ちもレンダラと一緒に落ちる」は作りの上での推論で、G5 / G6 の L2 に「待ちを残したままのロスト」を入れる(3 章の 2 の `LostUnproven` の規則もそこで)。

### 土台(G)が計画から変えること

1. **台帳の種類は出力の物にしない**: 最初は層の画像を `EffectCache` で数えたら、終了の検査(`selfcheck::OUTPUT_SCOPED` に `gpu.image.effect_cache` がある。出力を壊した後に 0 を求める)で `CensusCheckFailed` になった。空きの層はデバイスの寿命なので、スパイクでは koke-gpu に `MemoryCategory::Layer`(`gpu.image.layer`)を足して通した。G5 の台帳(`gpu.image.layer`、`gpu.image.snapshot`、`gpu.image.pool_idle`、`gpu.image.pool_returning`)は `OUTPUT_SCOPED` にも `CLIENT_SCOPED` にも入れない(レンダラの破棄で 0 になる種類)。効果のキャッシュ(backdrop)は出力の物のまま。
2. **`LayerStore` は新しい表でなく `TextureTable`(+ `sweep_with`)でよい**。G5 の `SizeClassPool<A>` は `TextureTable` から返ってきた物を受ける形にし、`Lease` の drop は「ハンドルが全部消えて掃除が返す」に当たる。4.4 の `LayerHandle` は `VkTexture` に層の鍵(窓、スケール)と revision と幾何のずれを足した型にする。
3. 4.7 の表と `finish_rebuild` の順はそのままで成り立った(変更なし)。

## 5. 計測(Z3 のパスの時刻)

`p0_measure_a_4k_layer`(`#[ignore]`。`scripts/check-gpu.sh -p kokewm-core --run-ignored only --no-capture p0_measure`)。3840x2160 の compositor のテクスチャ(BGRA8)を、4K の層(FP16)に毎フレーム全面で描き直し(clear + 四角 1 つ)、4K の出力(FP16 のシーン、XRGB8888 の LINEAR の描き先)がその層を全面で sample する。120 フレーム、validation は CoreAndSync(GPU の時刻にはほぼ影響しない。CPU の時間は測っていない)。

| 道 | p50 (ms) | p99 (ms) | max (ms) | 6.3 の予算 |
|---|---|---|---|---|
| 層のパス(4K を 1 枚) | 0.262 | 0.304 | 0.305 | Layer 2.0 |
| スナップショットのパス(4K を 1 枚、上げの前) | 0.257 | 0.296 | 0.309 | Snapshot 0.6 |
| シーン(4K の層を全面で sample) | 0.341(層の回) / 0.337 | 0.388 / 0.376 | 0.390 / 0.376 | — |
| フレームの合計(上げ 0、encode を含む) | 1.242 / 1.211 | 1.647 / 1.264 | 1.648 / 1.268 | 1 フレーム p99 4.5 |

- 4K の FP16 の層は 1 枚 63.3 MiB(8 B/px)。帯域で見ると、書き 63 MiB + 読み 32 MiB を約 0.26 ms(約 380 GB/s)で、A770 の公称の帯域(8 GB 版 512 GB/s、16 GB 版 560 GB/s)の 7 割ほど(見直しで「上限に近い」を改めた。Intel の圧縮と fast clear で本当のバイト数はこれより少ないかもしれない)。層の数に比例すると見てよい(推論)。
- 予算への含み(推論): cube(4K の面 4 枚)は層だけで約 1.05 ms + シーン。expo の縮図(窓 20 枚)は、窓の大きさの和が 4K の数枚分なら 1 ms 前後。ghost のスナップショット 1 回(窓の大きさ)は 4K 全面より小さいので 0.6 ms に収まる。
- **見直しの注(計測の読み方)**:
  - 「フレームの合計」の行は、4K の全面の四角 1 つと encode だけの作り物のシーンの合計で、6.3 の「1 フレーム p99 4.5 ms」(session のビルド、デスクトップの筋書き、M3-0 の基準線 p99 1.69 ms の上に効果)とは比べられない。予算への見込みは「基準線 p99 1.69 ms + 層 1 枚 0.30 ms + 層を sample するシーンの差」で、約 2.0–2.4 ms(推論。シーンの差はこの計測では分けていない)。
  - 120 フレームの p99 は、この試験の数え方(`round(119 × 0.99)` = 118 番目)で大きい方から 2 番目の値で、ほぼ max。層の回の合計の p99 1.647 ms は 1–2 個の外れ(スナップショットの回は 1.264 ms)で、p99 は目安にとどめる。
  - 条件は 6.3 と違う: validation は CoreAndSync(GPU の時刻への影響は小さい見込み)、スケール 1、出力 1 つ、毎フレームで GPU の完了を待つ(GPU が休むのでクロックが下がり、時間は長めに出うる)。層 1 枚と道の種類の予算(1 フレーム、1 出力)の比は、この条件でも保守的な側に読める。

## 6. リスクと確かめること

1. **ADR-014 の契約の変更(要確認)**: `UploadAfterPass` を外すのは M1a で決めた契約を緩める変更。barrier の追跡で正しく、同期の検証は 0 件だが、ADR の決定を変えるので、ADR-014 の追記にし、G0 の前にユーザーに確かめてもらう(スパイクの推奨: 外す。見直しの推奨は下の (c)。代わりの転送の copy の案は 2 章)。止める点(2.3)には当たらない。
   - **見直しで足した第 3 の案(狭める)**: 検査を全部外すと、「シーンのパスが同じ submit の上げより前に記録され、古い中身を黙って描く」を koke-gpu が断らなくなり、順を守るのは koke-render の `record_prologue` の 1 か所だけになる。代わりに koke-gpu に「上げより前のパス」を明示する入口(例: `Submission::render` の引数か別の入口でパスを `BeforeUploads` と印す)を足し、`UploadAfterPass` は「印のないパスの後の上げ」にだけ残す。スパイクの差分に小さく足せ(`rendered` を印のないパスでだけ立てる)、ADR-014 の M1a の守りも残る。見直しの推奨はこの (c)。選ぶのはユーザー。
2. **メモリ**: FP16 の層は 4K で 63 MiB。cube の 4 面で 253 MiB、ghost と grid の写しも FP16 なら同じ。素の層(8 bit のクライアントの中身)を RGBA8 にすれば半分だが、premultiplied の丸めで直の描きと ±1 ずれうる(スパイクは FP16 で ±1 以内を確かめただけ)。G5 / G6 で形式を決め、`memory_budget` の割合の予算(2.1 の 5)に照らす。
3. **待ちが描かれない間の保持**: 待ちの描画は client のテクスチャ(と `Buffer`)を持つので、submit が 1 回も起きない間(全部の出力が DPMS で消え、フレームも `flush_uploads` もない)は持ち続ける。lock の間は層とスナップショットのパスを走らせない(4.8)ので、lock に入るときは待ちを取り消すか、写してから入る。
4. **プールの使い回しと走っている GPU の仕事**: 空きの画像を、前の submit がまだ sample している間に次の層に使うことは、同じキューの順と画像ごとの barrier(Sampled → ColorAttachment の Discard)で守られるはずだが、スパイクの試験はその重なりを直には作っていない。G5 の L3 に「走っている submit が sample している層の画像を返して、すぐ次の層に使う」を入れる。(見直しの注)スパイクの `LayerPool::give_back` は、表のハンドルが全部消えれば、koke-render の `Texture` がまだ待ちの描画(描き先か、合成の層の入力)に握られていても空きに入れる。G5 のプールは、待ちに残っている画像を空きに入れない(返しを待ちの記録の後にする)。なお、完了した submit が sample した画像の使い回しは、道 (1) の試験の 3 つ目の場合で偶然に通っている(1 章)。
5. **種の import**(2 章の 3): 種の作り手が import すると、未定義の中身を写しうる。N4 / E11 の L3 に「commit の直後で import していない窓を閉じる」を入れる。
6. **層の要素の型が出力と別**: デコレーション(SSD)、popup、カーソルを層に入れるなら、`LayerRenderer` にも `EffectRenderer` と `CursorOps` が要り、要素の作り手の境界が 2 つのビューに広がる(GAT の制約は `OutputRenderer` と同じ形なので通る見込み。推論。スパイクでは surface の木と `TextureRenderElement` だけ確かめた)。
7. **試していないこと**: スケール 1 以外(1.25、1.5 の層の座標の丸め)、出力の変換、dmabuf の surface の層とスナップショット(保持の重さは shm と同じ規則)、popup、`LostUnproven` の時の待ちのバッファ(3 章の 2)、合成の層の順(1 章の 5)、待ちの取り消し。見直しで足す: capture-only の submit(`encode_scene`、`capture_rest`)が待ちを記録する道(作りはフレームと同じ `submit` だが試験がない)、記録されていない待ちを持ったままのロストと retire(4 章)、待ちに入れてから submit までの保持(3 章)、記録に失敗する待ち(1 章の 7)、スナップショットが同じ submit の層を写す場合(1 章の 9)。

## 7. 止める点

- 4 つの道は全部成り立ち、2.3 の P0 の止める点には当たらない。土台(G0 から)はこの結果の変更(1–4 章の「土台が計画から変えること」)を入れて進められる。
- ただし、G0 の前にユーザーに 1 点だけ確かめる: ADR-014 の「上げは最初のパスの前だけ」(`UploadAfterPass`)を外すこと(6 章の 1)。選べるのは (a) 外す(スパイクの形)、(b) 外さず転送の copy、(c) 狭める(「上げより前」と印したパスの後の上げだけ許す。見直しの推奨)。(a) と (c) はどちらも P0 の L3 の結果のまま成り立つ。外さないと決まったら、スナップショットは転送の copy(2 章の代わりの案)で作り直し、そのときの止める点は「Intel の圧縮で TRANSFER_SRC の付いた shm のテクスチャの上げか sample が遅くなる(L3 で測る)」。

## 8. スパイクの差分の中身(`spike.patch`)

- koke-gpu: `submit.rs`(`UploadAfterPass` の検査をやめ、`record_upload` が開いたパスを閉じる)、`error.rs`(doc)、`memory.rs`(`MemoryCategory::Layer`、`census_keys::IMAGE_LAYER`)、`tests/gpu_tests.rs`(2 つの試験を新しい契約に)。
- koke-render: `texture.rs`(`Source::Rendered`、`Texture::rendered`、`is_rendered`)、`renderer.rs`(`create_layer`、`draw_layer`、`draw_snapshot`、`PendingOffscreen`、`flush_uploads` が待ちの描画も出す)、`frame.rs`(`record_prologue`: スナップショット → 上げ → 層、`record_offscreen`)、`plan.rs`(`offscreen_pass`)、`pass_times.rs`(`Snapshot` = 6、`Layer` = 7、`PassTimes::snapshot` と `layer`)。
- kokewm-core: `vk_smithay/renderer/layers.rs`(新。`LayerRenderer`、`LayerFrame`、`LayerTarget`、`LayerPool`、`OffscreenInputs`、`VkRenderer::create_layer` / `layer_view` / `hold_offscreen_inputs` / `take_submitted_inputs`)、`renderer.rs` と `frame.rs`(待ちのバッファを submit の点へ)、`texture_table.rs`(`sweep_with`)、`vk_smithay/gpu_tests/p0.rs`(新。L3 4 本と計測)、`app/headless/gpu_tests.rs`(ロストの L2 1 本)、`app/mod.rs`(`in_flight` を `pub(crate)`)、`app/stats.rs` と `app/ipc/answer.rs`(`PassTimes` の新しい欄)。
- 回帰: koke-render の GPU 試験 211 本、koke-gpu の上げの試験 13 本、kokewm-core の `gpu_tests` の全部 268 本(P0 の 5 本を含む)が通った。`cargo fmt` 済み。clippy は回していない(捨てる枝)。
- 見直しの注: koke-gpu は名前の絞り(upload)で 233 本のうち 13 本だけを回した(`reg-koke-gpu.log`: 220 skipped)。差分は `Submission` の記録の中心(`rendered` の削除、`record_upload` の `end_pass`)を変えるので、G0 で入れるときは koke-gpu の全部(GPU の試験を含む)を回す。kokewm-core の GPU でない単体の試験(差分は `stats.rs` と `ipc/answer.rs` の試験の `..PassTimes::default()` だけ)も回していない。

## 9. 見直し(2026-10-10。差分、試験、ログを読んで)

- **判定は変えない**: 4 つの道は、壊れれば落ちる緑の試験で示されている(層 = 単独の参照 ±1、スナップショット A / 画面 B と同じ写しを層にすると B、保持の有無で release の早さが変わる、`Texture` を外に持つとデバイスが残る)。2.3 の止める点には当たらない。計測の層とスナップショットの値は Z3 の印の区間(前の印からの仕事)で正しく取れている(`logs/measure1.log`。層の回のスナップショットと、スナップショットの回の層は 0)。
- **弱い所**(本文に注を足した): 道 (1) の赤は前提の確かめで、トラッカー経由の層が欠けることは走らせていない(1 章)。koke-gpu の上げの試験は WAR を通していない(2 章)。保持は submit の後の attach だけ(3 章)。所有は記録されていない待ちを持たない(4 章)。koke-gpu の回帰は 13 / 233 本(8 章)。
- **G の結論に足したこと**: 置き換えで順が崩れる(1 章の 5)、記録に失敗する待ちが全部の submit を止める(1 章の 7)、層の時間が記録した submit の出力に付く(1 章の 8。G7 と 3 の 18 に効く)、スナップショットが同じ submit の層を写す(1 章の 9)、プールが待ちに握られた画像を空きに入れる(6 章の 4)、フレームの合計は 4.5 ms と比べられない(5 章)、ADR-014 の第 3 の案(6 章の 1、7 章)。
