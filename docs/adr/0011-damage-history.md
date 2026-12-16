# ADR-011: ダメージ履歴

- ステータス: 承認済み(2026-09-29)。M1a(CP2、段階 3、段階 4 を含む)と M2 の追記は M2 の完了(2026-10-08)で実装と照らして確定。M3-0 の Z2 の追記(2026-10-09。作り直しの後の全出力の無効化。実装は Z2 の作り直しの波)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。M3 の C2 の追記(2026-10-10。キャプチャの履歴は `DamageRing` を使わない)あり

## 背景

- kokeWM は出力ごとに**永続する FP16 シーンバッファ**を持ち、ダメージ範囲だけを描いてから、最後に encode パスでスキャンアウトバッファ(GBM)に書き出す(設計書 §3.2)。
- このため「どこを描き直すか」の履歴が 3 種類ある。
  - シーンバッファの中身が有効か、どこが古いか(kokeWM が持つ)
  - スキャンアウトの各 swapchain スロットがどのフレームの内容を持つか(Smithay の swapchain が buffer age で管理する)
  - キャプチャの各バッファがどのフレームの内容を持つか
- Smithay の `OutputDamageTracker` の buffer age の定義は次のとおり: age 0 は履歴なし(全面)。age k(≥ 1)は、現フレームのダメージに直前の k − 1 フレームのダメージを足す。履歴が足りなければ全面。
- `DrmCompositor::reset_buffer_ages()` が直すのはスキャンアウトの履歴だけで、シーンバッファの有効性は知らない。
- 描画は失敗しうる(`finish()` のエラー、finish されない Frame の Drop)。失敗したフレームのダメージを履歴に入れると、次のフレームが古い内容を残す。

## 決定

1. **履歴を 3 つに分ける。**
   - `SceneHistory`(kokeWM 所有、`koke-render::history`): シーンバッファの有効性と epoch だけを持つ。永続シーンバッファは常に「最後に確定したフレーム」を持つので、深さ 1 の履歴で足り、リングは持たない。
   - `DamageRing`(`koke-render::history`): 直近フレームの修復範囲を持つ独立した履歴。スキャンアウト側のモデル(テスト)と、M3 の `CaptureHistory` で使う。
   - スキャンアウトの履歴: Smithay の swapchain の buffer age に任せる。
   - `CaptureHistory`: キャプチャバッファごとの年齢とダメージ。M3 で `DamageRing` を再利用して作る。
2. **各フレームの規則**:
   ```text
   scene_damage          = シーンが無効なら出力全面、そうでなければ要素のダメージ
   scanout_encode_damage = scene_damage ∪ スキャンアウトの buffer age 由来のダメージ
   capture_encode_damage = そのキャプチャバッファの年齢以降の scene_damage ∪ シンクが要求したダメージ
   ```
   初期実装では、Smithay が Frame に渡す描画・clear 範囲の和集合を、scene と scanout encode の両方に使ってよい(安全側)。
3. **buffer age の定義は Smithay と同じにする。** `DamageRing::repair(current, age, full)` は上の定義で `Repair::Full(rect)` か `Repair::Partial(rects)` を返す。
4. **履歴は描画に成功したときだけ確定する。**
   - `SceneHistory::begin_frame(&mut self, ...)` は、`FrameTicket`(epoch と連番)と修復範囲を返し、その時点からシーンバッファの中身を「不明」として扱う。
   - `commit_drawn(ticket)` は `Frame::finish` が成功したときだけ呼ぶ。受け付けるのは、現在の epoch で最後に `begin_frame` したチケットだけで、それ以外(`invalidate` より前のもの、より新しい `begin_frame` があるもの)は無視する。
   - したがって、finish されずに Drop された Frame(確定されなかったチケット)は、自動的に次のフレームを全面にする。呼び出し側がダメージを持ち越す必要はない。
   - `invalidate()` は epoch を進め、次のフレームを全面にする。
   - `begin_frame` は、レンダラが実際にフレームを始めたとき(アダプタの `Renderer::render`)にだけ呼び、`commit_drawn` は `Frame::finish` が成功したときに呼ぶ。ダメージがなく Smithay が描画を省いた出力では(`damage/mod.rs:365-367`)、どちらも呼ばれないので、履歴は有効なまま残る。
   - `FrameTicket` は発行した `SceneHistory` に結びついていない。出力ごとの履歴を取り違えないことは app 層(M1a の `output`)の責任とする。`SceneHistory` は `Clone` を実装しない(複製同士がお互いのチケットを受け付けてしまうため)。
5. **シーンを全面無効にする条件**: シーン画像の生成・再生成・追い出し、モード / スケール / transform / 出力サイズの変更、色計画や reference white の変更、レンダラのエラー、finish されない Frame の Drop、VT 復帰、直接スキャンアウトから合成への復帰、デバイスロスト後の再構築。
   - 無効化の理由は app 層のログと計測で扱い、`koke-render` には持ち込まない。
6. **「レンダリング状態の無効化」を app 層の 1 つの操作にする(M1a で実装)。** 次の 3 つを必ずまとめて行う。
   1. `SceneHistory::invalidate()`
   2. その出力の**すべての framebuffer-effect 要素に新しい `Id` を付ける**(出力ごとの「レンダリングの epoch」から要素の `Id` を決める)。Smithay は古い `Id` を消えた要素として扱ってエフェクトキャッシュから捨て、新しい `Id` を新しい effect として扱い、draw の前に capture させる。
   3. `DrmCompositor::reset_buffer_ages()`
   - 理由(Smithay rev 928d4a9 で確認し、`kokewm-core/src/elements/tests.rs` で固定した): buffer age を 0 にしただけでは backdrop を capture し直さず、キャッシュ済みの古い backdrop を全面に描く(`damage/mod.rs:689-735, 741-761`)。キャッシュを捨てるのは、トラッカーの作り直し(`:185, 279-293`)と、Smithay 自身が気づく場合だけである。
   - トラッカーの作り直しは使えない: `DrmCompositor` のトラッカーは非公開で(`drm/compositor/mod.rs:1059`)、作り直す唯一の公開経路 `set_output_mode_source` は、値が変わらなければ何もしない(`:2803-2811`)。v0.3 の最初の版はトラッカーの作り直しを定めていたが、Codex の再レビューで実装できないとわかり、`Id` の付け替えに改めた。Smithay が自分で捨てる / capture し直すのは、出力サイズ・transform・clear color の変化(`:671-686`)、描画の失敗(`:969`)、要素が消えたときや不透明領域が外れたとき(`:627-667`)に限られる。
   - したがって、決定 5 の条件のうち Smithay が知らないもの(シーン画像の再生成・追い出し、VT 復帰、直接スキャンアウトから合成への復帰、デバイスロスト)では、必ずこの操作を使う。
7. **テストで固定する。**
   - `persistent_scene_plus_age_matches_full_redraw`(proptest、CPU ラスタ): 部分的なシーン更新と部分的な encode の結果が、毎回全面を描き直した参照画像と一致すること。age は独立な乱数にせず、複数の swapchain スロット(1〜6 個。スキャンアウト履歴の深さ 4 を超える age も通る)を順に使ったときの「最後に使ったフレーム」から計算する。invalidate、確定しなかったフレーム(そのダメージは消費され、次は全面)、描画の失敗(スキャンアウト側の履歴も捨てる。Smithay が失敗時にトラッカーの状態を捨てるのに合わせる)、描いたが提示しなかったフレーム(シーンは有効のまま、呼び出し側がスキャンアウトの age をリセットする)を混ぜる。
   - framebuffer-effect のテスト行列(実物の `OutputDamageTracker`): 背景または effect 自身のダメージでは `capture → draw` の順で呼ばれ、前面だけのダメージでは前回の backdrop を再利用し、重ならない変化では何もしないこと(M0 実装計画のテスト 2)。加えて、決定 6 の根拠となる挙動(age 0 では capture し直さない、トラッカーを作り直すと capture し直す、描画に失敗するとキャッシュが捨てられる、要素の `Id` を付け替えると古い backdrop は捨てられ、新しい `Id` で capture してから描く(age 1 と age 0 の両方))。
8. **実機での検証は M1 で行う。** 履歴の 3 分割とシーンを全面無効にする条件(決定 1・5・6)は、設計書 §3.5 の 5 にある戻しにくい決定である。M0 のテストが固定するのは CPU ラスタと `RecordingRenderer` の上での規則だけなので、M1a の実機スパイクと M1b の判定ゲート(設計書 §8)で実機の swapchain とシーンバッファに対して確かめ、成り立たなければ新しい ADR で置き換える。

## 検討した代替案

- **Smithay の buffer age だけを使う**: 永続シーンバッファの有効性は swapchain のスロットと無関係に変わる(スケール変更、VT 復帰など)ので、表せない。キャプチャバッファの年齢も swapchain とは別に進む。
- **`begin_frame` の時点で履歴を確定する**: 描画に失敗したフレームのダメージが履歴に残り、次のフレームが古い内容を残す。
- **確定しなかったフレームのダメージを、呼び出し側が次のフレームに持ち越す**: M0 の最初の実装はこの契約だったが、呼び出し側が持ち越しや無効化を忘れても proptest が通ってしまい、「Drop されたフレームは全面無効」という決定 5 と食い違った(Codex のコードレビュー)。チケットの連番で自動的に全面にする方式に改めた。
- **無効化の理由を `koke-render` の型で持つ**: 理由はアプリの知識なので、下位の層を特定の用途に結びつけてしまう。`koke-render` は「無効になった」ことだけを知ればよい。
- **proptest で age を独立な乱数にする**: 実際の swapchain では起きない組み合わせを試す一方で、スロットの巡回で起きる組み合わせを十分に試せない。

## 結果

- 良い点
  - シーン・スキャンアウト・キャプチャの修復範囲を、それぞれ独立にテストできる。
  - 失敗や無効化が起きても、次のフレームは安全側(全面)になる。
- 悪い点・影響
  - 履歴の種類が増え、フレームの流れを追うのが難しくなる。規則を上の 3 行の式に揃えて抑える。
  - 無効化の条件を増やすたびに、次のフレームが全面描画になることのテストを足す必要がある(設計書 §7 の L1)。
  - 全面無効化が多いと、4K FP16 シーンの帯域の問題(設計書 §9)が大きくなる。M1a で計測する。

## 追記: M1a(2026-09-29)

M1a 実装計画の第 4 版に基づく草案。M1a の完了(CP5)で、実装と照らして確定する。決定 2・4・6・8 を、M1a の実装に合わせて具体化する。

1. **`SceneHistory::begin()` を足す。**
   - Smithay の `Renderer::render` にはダメージが渡されないので、アダプタは `begin_frame(element_damage, ..)` を呼べない。
   - `begin(&mut self) -> (FrameTicket, SceneContents)` は、シーンの中身が既知(`Known`)か不明(`Unknown`)かだけを返し、その時点からシーンの中身を不明として扱う。`begin_frame` はこれを使って実装する。
   - アダプタの `Renderer::render` が、描画先の大きさを検査したうえで `begin()` を呼ぶ(決定 4 の「レンダラが実際にフレームを始めたとき」)。
   - チケットは出力ごとのシーン `OutputScene`(FP16 のシーンバッファと `SceneHistory`)の中で閉じるので、出力の間で取り違えは起きない。決定 4 の最後の項目の「出力ごとの履歴を取り違えないことは app 層の責任」は、この構造で満たす。M0 で後回しにした「`FrameTicket` を `SceneHistory` に結びつける」は不要になった。
2. **M1a では、描画範囲の和集合を、シーンにも encode にも使う**(決定 2 の「初期実装」の安全側の規則)。
   - Smithay が Frame に渡す clear と描画の範囲を集め、その和集合をシーンの描画範囲にも、スキャンアウトやホストのバッファへの encode の範囲にも使う。全面なら `EncodeDamage::Full`(`Load::Discard`)、それ以外は `Partial`(`Load::Preserve` と scissor)。
   - M1a では `scanout_encode_damage` は使わない。
   - Smithay のダメージトラッカーは、buffer age で累積した修復範囲を Frame に渡すので、この和集合はスキャンアウト側の履歴も含む。
3. **被覆検査(`IncompleteSceneRepair`)**
   - `Frame::finish` は、描いた範囲の和集合を `vk_smithay::coverage::check` で判定する。シーンの中身が不明なのに、和集合が出力全面を覆わない場合は、submit せずに `Err(IncompleteSceneRepair)` を返す。
   - チケットは捨てるので、シーンは不明のまま残る。Smithay の側も、描画の失敗で自分の状態を捨てる(`SU/src/backend/renderer/damage/mod.rs:969-974`)。
   - app は描画のエラーとして描画状態を無効化し(下の 4)、次のフレームで全面を描いて回復する(`incomplete_scene_repair_then_recovers`)。CP2 で、無効化は `OutputRenderState::present` が自分で行うことにした(下の「追記: M1a CP2」の 1)。
   - DrmCompositor には `FrameFlags::empty()` を渡し、直接スキャンアウトとオーバーレイは使わない。スキャンアウトから合成への復帰の無効化は、実装してテストしてから(M2 以降)使う。
4. **`invalidate_render_state` の実装**(決定 6)
   - 出力ごとの描画状態 `OutputRenderState<S, P>` の操作にする。次の 3 つを必ずまとめて行う。
     1. `scene.invalidate()`(`OutputSceneOps`。本番は `OutputScene` の `SceneHistory::invalidate()`)
     2. `epoch.advance()`(`RenderEpoch`。framebuffer-effect 要素の `Id` は (WindowId, epoch) から作る。M1a では該当する要素はまだない)
     3. `presenter.reset_buffer_ages()`(`OutputPresenter`。DRM では `DrmCompositor::reset_buffer_ages()`、ネストではホストに渡すバッファの列の age のリセット)
   - 決定 6 の 3 番目は、DrmCompositor に限らず、提示部のトレイトの操作に一般化する。
   - 呼ぶ場面(`InvalidateReason`): 大きさの変化(シーンの作り直しを伴う `reconfigure`)、スケールの変化、描画のエラー(fence のエクスポートや付与の失敗を含む)、`IncompleteSceneRepair`、TTY のセッションの復帰。将来はスキャンアウトから合成への復帰、デバイスの再構築。CP2 で `IncompleteSceneRepair` の理由はなくした(下の「追記: M1a CP2」の 1)。
   - スケールだけの変化では、Smithay のダメージトラッカーは全面ダメージにしない(`SU/src/backend/renderer/damage/mod.rs:671-686`)。そのため、この操作が必須である。
   - 理由は `tracing::debug!` に残し、koke-render には渡さない(決定 5)。
   - シーンと提示部はトレイト(`OutputSceneOps`、`OutputPresenter`)なので、3 つの組は GPU なしの L2 テストで確かめられる(`FakeOutputScene` と `RecordingOutputRenderer`、`FakeHostSurface`: `every_invalidate_reason_forces_full_next_frame_and_bumps_epoch`、`scale_change_without_size_change_invalidates`)。GPU テスト(`invalidate_render_state_forces_full_frame`)は確認用として残す。
5. **実機での検証**(決定 8): M1a では、実 GPU のネストの提示部で、3 スロットの swapchain の上のダメージトラッカーが毎回の全面描画と一致することを確かめる(`damage_tracker_over_3_slot_swapchain_matches_full_redraw`。決定 7 の proptest の GPU 版)。分割描画とエフェクトの実機の検証は M1b。

## 追記: M1a CP2(2026-09-29)

M1a 段階 2 の統合(m1a-plan.md 第 6 版)で決めたこと。上の M1a の追記と同じく、CP5 で実装と照らして確定する。

1. **描画の失敗はすべて無効化する(C9)。**
   - 継ぎ目の `PresentError::Render(Box<dyn Error + Send + Sync>)` は失敗の理由を消すので、`OutputRenderState` は `IncompleteSceneRepair` とそれ以外の描画の失敗を見分けられない。見分けるために `PresentRenderer` に分類のフックを足す案もあったが、どの失敗でも取るべき操作は同じ(決定 5 のレンダラのエラーの無効化)なので、分類しないことにした。
   - `InvalidateReason` から `IncompleteSceneRepair` をなくした。理由は `Resized`、`ScaleChanged`、`RenderError`、`SessionResumed` の 4 つ。
   - `OutputRenderState::present` は、どの `PresentError::Render`(アダプタの `IncompleteSceneRepair`、fence のエクスポートや付与の失敗、要素列を作るときの幾何のエラーを含む)でも、エラーの鎖を warn のログに残し、`invalidate_render_state(RenderError)`(決定 6 の 3 つの組)を自分で呼ぶ。呼び出し側(app)が無効化を忘れる余地はない。
   - Render 以外の失敗(ホストの失敗、提示バッファの枯渇、確保の失敗、エクスポートできない fence)では、描画状態を無効化しない。ネストの提示部は、描いたフレームがホストに届かなかったとき(点がない、ホストの commit の失敗)に、自分でバッファの age をリセットする。Smithay のダメージトラッカーは、submit しなかったフレームも履歴に入れるため(`SU/src/backend/renderer/damage/mod.rs:833`)。
   - テスト: `any_render_error_invalidates_the_render_state`(L2。最初のフレームを失敗させ、epoch とシーンの無効化の回数を見る)、`other_present_errors_do_not_invalidate`、`incomplete_scene_repair_then_recovers`(GPU)、`incomplete_scene_repair_submits_nothing_and_recovers`(vk_smithay の GPU テスト)。
2. **被覆検査の順序を型で強制する。** アダプタのフレームは `vk_smithay::coverage::SceneFrame`(`SceneHistory::begin` のチケット、中身の既知 / 不明、描いた範囲)を持つ。`finish` は `SceneFrame::check()`(`coverage::check`。失敗すれば何も submit しない)→ submit → 成功したときだけ `CheckedSceneFrame::commit()`(`commit_drawn`)の順で、検査を通していないフレームは commit できない。
3. **アダプタの経路の proptest(C6)。** `adapter_scene_repair_matches_full_redraw` は、Smithay の実物の `OutputDamageTracker` と `RecordingRenderer` で描いたフレームを、アダプタの変換(`frame_ops`)→ `SceneFrame` → `SceneHistory` に通し、全 8 種類の transform、不透明と半透明の要素、捨てたフレーム、失敗した submit、トラッカーが気づく / 気づかない無効化を混ぜる(決定 7 の proptest のアダプタ版)。
   - M1a の規則(上の M1a の追記の 2: encode の範囲 = 描いた範囲の和集合)のもとでは、古いシーンは提示した画像に漏れないので、被覆検査の欠落は提示した画像では見えない。そこで不変条件「確定したシーンは毎回の全面描画と等しい」(既知のシーンが後のフレームに約束すること)で確かめる。
4. **`begin_frame`、`Repair`、`scanout_encode_damage` は M1b / M3 の経路である(C6)。** この 3 つは `OutputPhysical` の矩形を取り、シーンの向き(`Framebuffer`)と合わない。M1a のアダプタは `begin` だけを使う(上の M1a の追記の 1)ので、M1a では食い違いは起きない。要素のダメージから修復範囲を求める経路(M1b の分割描画)と、スキャンアウトやキャプチャの encode の範囲を分ける経路(M3)で使うときに、座標空間を `Framebuffer` に揃える。

## 追記: M1a 段階 3(2026-09-30)

M1a 段階 3 の前半の統合(m1a-plan.md 第 7 版)で決めたこと。CP5 で実装と照らして確定する。

1. **出力を変えないホストの幾何の変化も無効化する(C2)。** ネストのドライバは「幾何が変わったら全面のダメージ」を約束するが、ホストの論理サイズだけが変わり出力の mode とスケールが変わらない場合がある。`InvalidateReason::HostGeometry` を足し(理由は `Resized`、`ScaleChanged`、`HostGeometry`、`RenderError`、`SessionResumed` の 5 つ)、`NestedOutputState::invalidation` は常に理由を返す。app は幾何の変化のたびに新しいシーンで `reconfigure` する(スケールだけの変化も。`OutputFrame` が新しいスケールを持たないと要素が古いスケールで置かれるため)。
2. **失敗したフレームのクライアントのバッファ(CT-6)。** `OutputRenderState::present` は `Result<FrameOutcome, FrameError>` を返し、`FrameError` はそのフレームの client buffer を運ぶ。GPU の submit の後にホストの commit が失敗したら `PresentError::Undelivered { point, .. }` が点を返す。`FrameError::hold_point(latest)` は、Undelivered ならその点、Render・NonExportableRenderFence・Kms ならデバイスの最新の submit、submit の前の失敗なら何も持たない。これで、提示できなかったフレームのクライアントのバッファも、GPU が読み終えるまで保持される。無効化の規則(追記 CP2 の 1)は変えていない(Undelivered は描画状態を無効化せず、提示部が age をリセットする)。
3. **置けない窓は要素列から外す(CT-7)。** `surface_elements` は `SceneElements { elements, unplaced }` を返し、出力の物理座標に収まらない窓はそのフレームから外す。描画のエラーにも無効化にもならない。追記 CP2 の 1 の「要素列を作るときの幾何のエラー」は、もう Render の失敗にならない。

## 追記: M1a 段階 4(2026-10-01)

M1a 段階 4(TTY、m1a-plan.md 第 8 版)で決めたこと。決定 5 の「VT 復帰」の無効化を実装する。CP5 で実装と照らして確定する。

1. **セッションの復帰で描画状態を無効化する(`InvalidateReason::SessionResumed`)。** Smithay のダメージトラッカーは VT の往復を知らないので、決定 6 の操作が要る。
   - `app::tty` は、seat の ActivateSession で装置の activate(失敗の後は `KmsSession::reset`)と提示部の `resume` に成功した後、`invalidate_render_state(SessionResumed)` を呼ぶ。
   - DRM の提示部では、上の M1a の追記の 4 の 3 番目(`presenter.reset_buffer_ages()`)が、`ScanoutChain::forget_contents` を通して `DrmCompositor::reset_buffer_ages()` を呼ぶ。
   - ペーシング(`VblankClock::on_resume`)は、描くものがあることにして描画を求める。ペーシングは damage の範囲を持たないので、フレームが全面になるのは上の無効化による。
2. **resume では `DrmCompositor::reset_state` も呼ぶ**(`DrmPresenter::resume` → `ScanoutChain::resume`)。
   - Smithay は CRTC の状態を読み直し、次の commit で状態の全体を適用し直す。その commit は、ブロックする modeset になる(stats の `modeset=1`)。フレームを queue するまで、`render_frame` は空のフレームを返さない(`SU/src/backend/drm/compositor/mod.rs:2525-2538`)。(2026-10-03 の注: 言い方だけを直す。決定は変えない。`reset_state` は、Smithay が知っている CRTC の状態をカーネルから読み直し、次のフレームを Full の準備されたフレーム(ダメージがなくても空にならず、使えるプレーンをすべて入れ、プレーンの TEST_ONLY をやり直す)にするだけである。全面を描かせはしない: Smithay はスロットの buffer age で描く(`SU/src/backend/drm/compositor/mod.rs:2186`、`:2246`)。resume のフレームが全面になるのは、1 の無効化(`reset_buffer_ages`)による。modeset になるのは、読み直した状態が望む状態と違うとき(比べるのは active、mode、VRR、コネクタ。`SU/src/backend/drm/surface/atomic.rs:49-57`)で、resume では、その前の activate が全出力を切った(`DrmDevice::activate(true)`)ので違う。セッションの中で呼べば(M1b の HDR の切り替えの最初のフレームのやり直し)、次の commit はふつうのページフリップになる。ADR-008 の背景、m1b-plan.md 14.5)
   - これは KMS の状態の再適用で、履歴の無効化(1)の代わりにはならない。両方を行う。
   - `reset_state` が失敗したら、終了コード 1(`LaunchErrorKind::Resume`)。
3. **pause をまたいで待っているフリップを、kokeWM は片付けない。**
   - pause の前に commit したフリップのイベントは、pause の間も届く。Smithay の DRM の notifier は、active の印に関係なくイベントを読む。
   - resume のときにまだ待っていれば、提示部は WARN「a flip queued before the pause is still pending」を出し、そのイベントを待つ。ペーシングは、そのフリップの後に全面を描く。
   - 自分で片付けると、遅れて届いたイベントが次のフレームを早く片付け、スキャンアウト中のバッファを再利用しうる(`SU/src/backend/drm/compositor/mod.rs:2618-2628`)。
   - 待つ長さは、フリップの見張りが抑える(1 秒で WARN、12 秒で終了コード 4。pause の間も数える。ADR-016)。
4. **テスト**: `session_resumed_invalidates_and_the_next_frame_is_full` と `resume_resets_the_state_and_keeps_waiting_for_a_pending_flip`(L2、`FakeScanout`)、`resume_with_a_pending_flip_waits_for_it`(`VblankClock`)、`a_pause_stops_presenting_and_the_resume_redraws_in_full`(L3。日誌の順は KmsPause → KmsActivate → ChainResume → Draw{full} → Queue{modeset})、`a_failed_resume_ends_the_session_with_exit_code_1`(L3。`FakeScanout::fail_next_resume` で 2 の `reset_state` の失敗を写す。何も描かず、ERROR「the output cannot be resumed」、終了コード 1)。実機の VT 往復は、S3(CP4 のレビューの前のビルド)で 3 回通った(`docs/research/evidence/tty-s3/README.md`)。

## 追記: M2(2026-10-08)

M2 の実装(ブランチ `m2`、1b4fe94)と照らして書いた。m2-plan.md 10 章の「`PowerOn`、`HeadsChanged`、`Woke`」を扱う。決定は変えず、決定 5 の無効化の条件を、M2 の出力の変化に当てる。ステータスは変えない(m2-plan の P1。M1a の追記と一緒に後で確定する)。

1. **`InvalidateReason` に 3 つを足した**(`output/render_state.rs`)。どれも決定 6 の操作(シーンの無効化、epoch、`reset_buffer_ages`)を通す。
   - `PowerOn`: DPMS で消した head を点けた(`app::tty::power`)。CRTC は消えていた。
   - `Woke`: 起床の戻り道で head を駆動し直した(`app::tty::wake`)。CRTC が何を見せているか分からない。
   - `Moved`: 出力の位置だけが変わった(モード、スケール、transform は同じ。m2-plan O2b: ほかの出力のスケールが変わり、出力を詰め直した)。
   - これで理由は `Resized`、`ScaleChanged`、`Moved`、`HostGeometry`、`RenderError`、`SessionResumed`、`ColorChanged`、`ColorSwitch`、`PowerOn`、`Woke` の 10 個になった(`ColorChanged` と `ColorSwitch` は M1b。ADR-008)。

2. **計画の `HeadsChanged` は作らなかった。** head の集合の変化(hotplug、ADR-019 決定 5)は、出力ごとの変化に分けて扱う。
   - 来た head(と、別のモニタとして作り直す head)は、新しい出力と新しいシーンで始まる。シーンの中身は不明なので、最初のフレームは全面になる。
   - 残る head の枠が変われば(並べ直し)、`TtyApp::lay_out_heads` が新しいシーンでその出力を `reconfigure` し、理由を `relayout(was, now)` で選ぶ: スケールが違えば `ScaleChanged`、モードの大きさか transform が違えば `Resized`、位置だけなら `Moved`(`app/tty/changes.rs:430`)。実行中のスケールの変更(kokectl、`outputs.toml` の再読込)も同じ道を通る。
   - 去った head の出力は、描画状態ごと捨てる。

3. **起床では、眠りをまたいだフリップを捨てうる**(追記 M1a 段階 4 の 3 の例外)。
   - 追記 M1a 段階 4 の 3「pause をまたいで待っているフリップを、kokeWM は片付けない」は、pause と resume ではそのまま。
   - 起床の戻り道だけは、保留のフリップを 3 refresh 待ち、来なければ `ScanoutChain::abandon_flip`(Smithay の `frame_submitted`)で捨てる(ADR-019 決定 8)。i915 は眠る前に commit を終えることが多く、事象が遅れて来るだけのことがあるので、すぐには捨てない。
   - 3 の恐れ(遅れて届いた事象が次のフレームを早く片付け、スキャンアウト中のバッファを再利用しうる)は、捨てた時刻より前の時刻の vblank を、捨てたフリップの遅れた事象として無視して防ぐ(`app::tty::wake`。L2 の `an_abandoned_flip_frees_the_presenter_for_the_next_frame`、L3 の `the_late_event_of_an_abandoned_flip_does_not_complete_the_next_frame` と `a_flip_whose_event_comes_late_is_taken_and_not_abandoned`)。
   - 捨てたフリップのフレームは画面のものとして扱い、駆動し直すフレームは `Woke` で全面になる。

4. **DPMS で消している間のフレーム**: `DrmPresenter::turn_off`(Smithay の `clear`)は、保留のフリップがないときだけ CRTC を切り、描いて queue していないフレームを捨てる。点けるときは `PowerOn` で全面を描くので、捨てたフレームのダメージを持ち越さない。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、決定と各追記(M1a、M1a CP2、M1a 段階 3、M1a 段階 4、M2)を、ブランチ `m2` の 96b6baf のコードと照らした。後に回した M1a の完了の照合も、ここで一緒に行った。決定は変えない。食い違いは、M1b で替えた仕組み 1 つと、名前と場所だけだった。それをここで直す。

1. **framebuffer-effect の要素の `Id` を新しくするのは `OverlayCache::invalidate`**(決定 6 の 2、追記 M1a の 4 の 2 番目)。
   - 追記 M1a の「framebuffer-effect 要素の `Id` は (WindowId, epoch) から作る。M1a では該当する要素はまだない」は、M1b の G3b で替えた(m1b-plan.md の「第 4 波の G3b」:「(鍵, `RenderEpoch`)から作る」代わりに、同じ働きを `OverlayCache::invalidate` で)。
   - 今の framebuffer-effect の要素は、デバッグの場面(`app::debug_scene` の `--debug-invert` など)の Backdrop のオーバーレイだけ。その `Id` は、`OutputRenderState` が持つ `OverlayCache`(`elements::overlay`)が鍵ごとに保ち、`OverlayCache::invalidate` が Backdrop の `Id` だけを新しくする。
   - `OutputRenderState::invalidate_render_state`(`output/render_state.rs`)は、`scene.invalidate()`、`epoch.advance()`、`presenter.reset_buffer_ages()`、`overlays.invalidate()` の 4 つをまとめて行う。決定 6 の 2 番目にあたるのは `overlays.invalidate()` で、`RenderEpoch` は世代を数えるだけ(debug のログと試験が読む。製品のコードで要素の `Id` には使わない)。
2. **ペーシングの resume は `ClockEvent::Resume`**(追記 M1a 段階 4 の 1)。`VblankClock::on_resume` はもうない。M2 の F1a で時計は koke-timing の `FrameClock` になり、`app::tty` は `VblankClock` に `ClockEvent::Resume { flip_pending }` を渡す。働きは同じで、描くものがあることにし、保留のフリップがあればその見張りを続ける(`koke-timing/src/vblank.rs`)。DPMS で点けるとき(`app::tty::power`)も同じ事象を渡す。試験 `resume_with_a_pending_flip_waits_for_it` は `koke-timing/tests/vblank_clock.rs` にある。
3. **場所**(追記 M2 の 2): `relayout` は、96b6baf では `app/tty/changes.rs:446`(1b4fe94 では `:430`)。
4. **M2 で入れなかったもの**(m2-plan 3 の 41): 直接スキャンアウトと、デバイスロストからの復帰。
   - DrmCompositor には今も `FrameFlags::empty()` を渡す(`output/drm/kms.rs`)。決定 5 の「直接スキャンアウトから合成への復帰」と「デバイスロスト後の再構築」の無効化は、まだ呼ぶ場面がない。
   - デバイスロストからの復帰(全出力の描画状態の無効化を含む)は、M3-0 の Z2 で作り、ADR-021 に書く(m3-plan 5 章)。
5. 追記 M1a CP2 の 4 の `begin_frame`、`Repair`、`scanout_encode_damage` は、M1b でも M2 でも使わなかった(m1b-plan の M1b の範囲。今は koke-render の試験だけが使う)。座標空間を `Framebuffer` に揃えるのは、使う M3 のとき。
6. ほかの記述は、96b6baf のコードのとおりだった: 決定 1–4 と 7 の型と試験(`SceneHistory` は `Clone` を持たない、`commit_drawn` は今の epoch の最後のチケットだけを受ける)、`vk_smithay::coverage` の `SceneFrame` と `CheckedSceneFrame`、`InvalidateReason` の 10 個と、それぞれを渡す所(`relayout`、`NestedOutputState::invalidation`、`app::tty` の resume、`power`、`wake`、`hdr`)、`ScanoutChain` の `forget_contents`、`resume`、`turn_off`、`abandon_flip` が Smithay の `reset_buffer_ages`、`reset_state`、`clear`、`frame_submitted` を呼ぶこと、フリップの見張り(1 秒と 12 秒)、WARN と ERROR の文、終了コード、各追記の試験。

## 追記: M3-0 の Z2(2026-10-09。デバイスロストからの復帰)

決定 5・6 の「レンダリング状態の無効化」を、デバイスロストからの作り直しの後にも当てる(ADR-021 決定 5)。決定は変えない。

1. **作り直しの後は全出力を無効化する**。VkDevice を作り直したら、どの出力も `OutputRenderState::invalidate_render_state` を 1 回当てる(`scene.invalidate()`、`epoch.advance()`、`presenter.reset_buffer_ages()`、`overlays.invalidate()` の 4 つまとめて。決定 6 の 2)。新しいデバイスのシーンのバッファと backdrop のキャッシュは中身が未知で、提示先のバッファも世代が替わって年齢が意味を失うため。理由は `InvalidateReason::DeviceRebuilt` を足して渡す(今の 10 個に 1 つ加える)。
   - 追記 M2 の完了の照合の 4 が「M2 で入れなかったもの: デバイスロストからの復帰」と記した所の、無効化の側がこれにあたる。実装は Z2 の作り直しの波で、最初の波(検出・守り・台帳・注入の入口)はまだ無効化を当てない(ロストでは今までどおり終了コード 1 で終わる)。
2. **実装(Z2 の作り直しの波の B の第 1 部、2026-10-09)**: `OutputRenderState::rebuild_device(scene)` が 1 つの操作にした。新しいデバイスのシーン(mode の大きさ)に差し替えて今の encode の計画を渡し(`reconfigure` と同じく、計画とシーンがずれない。決定 5)、`OverlayCache::forget_images` で画像の項目を落とし(テクスチャは古いレンダラのもので、キャッシュは文脈をキーにしない)、`invalidate_render_state(InvalidateReason::DeviceRebuilt)` を 1 回(決定 6 の 4 つ。理由は 11 個になった)。提示部には触れない(KMS の鎖、GBM の BO、待っているフリップ、ネストのホストのバッファは残す。ADR-021 決定 6)。
   - 試験(L2): `a_device_rebuild_replaces_the_scene_and_redraws_in_full`(epoch が 1 つ進み、新しいシーンが 1 回だけ無効化され、出力の計画で encode し、次のフレームは全面で、カーソルの画像を新しいレンダラで import し直す)、`a_device_rebuild_keeps_the_pending_flip_and_queues_no_modeset`(`DrmPresenter<FakeScanout>`。待っているフリップはロストの前のフレームで来て、新しいデバイスの最初のフレームは全面で modeset でない)、`every_invalidate_reason_forces_full_next_frame_and_bumps_epoch` に `DeviceRebuilt` を足した。100 回の作り直しの L2(`app/recovery/l2_tests.rs`)も、どの作り直しの後も modeset がないことを見る。
   - バックエンドの結線(B の第 2 部、2026-10-09): 両バックエンドの `RebuildHost`(`app/rebuild_host.rs` の `OutputsRebuild`。TTY は駆動中の各 head の出力、ネストは 1 つの出力)が、作り直しの順の段 5 で、全出力のシーンを新しいデバイスの `create_output_scene(mode_size)` で作ってから `rebuild_device` で差し替える(`recovery::replace_scenes`。1 つでも作れなければどれも替えない)。`OutputRenderState::mode_size` を足した。作り直しの後のフレームは全面で、TTY の L3(`app/tty/gpu_tests/device_lost.rs`)が modeset なしと、100 回の後の画面が最初のロストの前と同じことを見る。

## 追記: M3 の C2(2026-10-10。キャプチャの履歴)

ADR-010 決定 9 は `CaptureHistory` が `koke_render::history::DamageRing` を使い、`DamageRing` と `Repair` を `Framebuffer` に揃えると書いた。C2 では使わなかった(ADR-010 の追記 M3 の C2 の 3)。決定は変えない。

1. **理由**: `DamageRing::repair(current, age, full)` は 1 つのバッファの鎖の年齢の算法(今のフレームのダメージ + 前の age-1 フレーム、鎖が age 以上のフレームを持たなければ全面)で、キャプチャが問うのは「シーンのある点からの変化の和」である。年齢に読み替えると 1 つずれ(点の直後のフレームから今までを含めるには、今のフレームを `current` に渡さずに age を 1 つ多くし、鎖も 1 つ多く要る)、古いフレームの併せもない。
2. **`CaptureHistory`**(kokewm-core の純粋な `capture::history`): 出力のシーンごとに 1 つ(`OutputScene`)。提出したフレームのシーンの描き直しの範囲(決定 1 の `SceneHistory` と同じフレームの、被覆の検査の `EncodeDamage`)を積む。シーンの無効化の後のフレームは全面で積まれるので、`SceneHistory::invalidate` を別に伝えなくてよい。新しいシーン(作り直し、大きさの変化)は新しい履歴で、古いシーンの点は全面になる。
3. `DamageRing` と `Repair` は `OutputPhysical` のまま(使うのは `tests/persistent_scene.rs` だけ)。
4. `SceneHistory::contents()`(中身が分かっているか)を足した。capture-only の submit が、シーンの中身が不明なときに何もしないため。

## 参照

- [設計書 §3.2 Vulkan レンダラ(フレームモデルの 4・6)、§3.5 の 5、§6.5 フレーム落ちしない画面キャプチャ、§7 テスト戦略](../design/architecture-proposal.md)
- [open-questions-and-changelog.md](../design/open-questions-and-changelog.md)(v0.3 の C4)
- [docs/research/02-vulkan-renderer.md](../research/02-vulkan-renderer.md)、[docs/research/03-rendering-effects.md](../research/03-rendering-effects.md)
- [M0 実装計画](../design/m0-plan.md)(koke-render::history、テスト 2・3)
- [M1a 実装計画](../design/m1a-plan.md)(koke-render の history、vk_smithay の coverage、output、SceneHistory とシーンの描画範囲、出力ごとの描画状態と `invalidate_render_state`)
- ADR-003(レンダラ境界)、ADR-013(ネストした Wayland バックエンド)
- 追記 M3-0 の Z2: [ADR-021](0021-device-loss-recovery.md)、作り直しの波の計画(`target/m3-0/z2-rebuild/plan.md` の 4.3)。コード(kokewm-core): `output/render_state.rs`(`rebuild_device`、`InvalidateReason::DeviceRebuilt`)、`elements/overlay.rs`(`forget_images`)
- 追記 M2: [M2 実装計画](../design/m2-plan.md)(3 の 26、3 の 27、4.4、段階 5 の O2b、O4–O6)。コード(kokewm-core): `output/render_state.rs`(`InvalidateReason`)、`output/drm.rs`(`turn_off`、`abandon_flip`)、`app/tty/changes.rs`(`lay_out_heads`、`relayout`)、`app/tty/power.rs`、`app/tty/wake.rs`。ADR-019(出力の構成、hotplug、復帰)
