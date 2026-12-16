# ADR-021: デバイスロストからの復帰

- ステータス: 承認済み(2026-10-10、CP-M3-0。ユーザーの決定「全部おすすめで」で、決定 1–10 と M3-0 の追記 3 つ(ログの行の固定、Z3、Z4)を Z2 の実装と照らして確定した。m3-plan 12.1 の 1。決定 11 の既定 `RealLoss::Exit` は S7 の受け入れの関門まで今のまま。(2026-12-10 の注: ユーザーの決定 J-12539 で、S7 なしに既定を `Rebuild` にした。追記「本物のロストの既定を Rebuild に」)追記「CP-M3-0 での確定」)。前は草案(2026-10-09、M3-0 の Z2)。M3 の C0 の追記(2026-10-10。カーソルのタイルと作り直し)あり。M3 の C2 の追記(2026-10-10。キャプチャと作り直し、headless の保留のフリップ)あり。M3 の C3 の追記(2026-10-10。キャプチャのオフスクリーンと作り直し)あり。M3 の P5 の追記(2026-10-10。スクリーンキャストと作り直し)あり。M4 の G5 の GPU の部分の追記(2026-10-10。レンダラの世代の offscreen の画像と作り直し)あり。M5a の P0 の追記(2026-10-15。表示のフレームの ID と見張り)あり
  - m3-plan.md 第 1 版の 3 の 5–7、4.1、4.2、5 章の Z2、10 章の ADR-021、13.2 と、ブランチ `m3` の 8f81df3(M3-0 の波 1a)のコードに基づいて書いた。
  - CP-M3-0 で、Z2 の実装と照らして確定する。(2026-10-10 に確定した)
  - M3-0 の波 2(2026-10-09)で追記を 3 つ足した(CP-M3-0 で確定する。2026-10-10 に確定した): 結果の「ログの行の固定」(`outcome` に引用符をつけず、行の唯一の写しを `crates/kokewm-core/tests/fixtures/recovery-log.txt` に置く)、追記 M3-0 の Z3(時刻の query の pool はデバイスの世代に属する)、追記 M3-0 の Z4(idle の staging はデバイスの世代に属する)。決定は変えない。
  - 作り直しの波(2026-10-09。計画 `target/m3-0/z2-rebuild/plan.md` とその Codex の見直しの triage、ユーザーの決定 Q1–Q7「全部おすすめで」)で、決定 1、3、5–9 を計画に合わせて改め、決定 11(静めた結果と本物のロストの方針)を足した。改めた所には【作り直しの波】と書く。実装は B の第 3 部(2026-10-09)まで: 順、判断、守り、出力・オーバーレイ・完了の部品、L0 と L2 の試験(第 1 部)と、koke-gpu の A-1 の上での `VkRenderDeviceFactory`、`Runtime` の段、両バックエンドの結線、見張りのタイマ、ログの行、L3 の試験(第 2 部)と、A-2(`VkTexture` の弱い参照)と Smithay の patch 8 の上での古いレンダラの文脈の退かせ(`VkRenderer::retire`)、surface ごとの文脈の数の確かめ(L2 B9、B10、L3 B12、B16)、B12 の client の surface(第 3 部)。統合(2026-10-09)で worker C の e2e(`nested_device_lost`、`nested_device_lost_too_often_exits_1`、`nested_device_lost_during_an_ime_restart`、`nested_gpu_lost_is_refused_without_the_flag`)、tty-run.sh の s7a-lost、tty_report の黒い時間と S7 の受け入れの判定、s7-hang を名で断る門を合わせた。残りは S7a、S7(s7-hang の道具と実行の種類は人の判断を待つ)。Z2-R0 の i915 の半分の読みは「Z2-R0 の読み」の節に入れた。ANV の半分は mesa の源を読むまで開いている。
  - CP-M3-0 の Codex の見直し(2026-10-10。記録 `docs/design/m3-codex-review.md`)で 2 か所を改めた。決定 8: 10 秒の見張りは作り直しの終わりから数える(C2-01。コードを ADR の言葉に合わせた)。決定 1: 不変条件の「差し替えの前の失敗は古い状態を残す」を、実装の順(静めた古い世代は使わず、install の前の失敗は終える)に合わせて書き直した(C6-04。文だけ)。どちらも決定の変更ではない。
  - Z2 の最初の波(結果の 1 つ目)では、ロストを検出すると今までどおり終了コード 1 で終わった。作り直しの波の B の第 2 部から、注入のロストと、カーネルが仕事の終わりを示した上で旗が許すドライバの報告したロストは、プロセスの中で作り直す(決定 1、11)。m3-plan 2.4 の戻り道のきっかけ(作り直しで `gpu.devices` が 1 に戻らない、ANV がプロセスの作り直しを求める)は、L3 の 100 回(B12。窓と layer の surface を描いたまま)で台帳が 1 に戻り、Z2-R0 の i915 の読みでプロセスごとの ban がなかったので、今のところ起きていない(ANV の半分は開いている)。
  - 設計書 §9(デバイスロスト)と §3.2 のフレームモデルの前提を決める。ADR-011 決定 5・6(無効化)、ADR-014(所有と世代)、ADR-005(台帳 `gpu.devices`)に追記する。
  - ユーザーの決定(2026-10-08、決定 2):「デバイスロストからの復帰を M3-0 の最初に作る」。

パスの略: `KG/` = `crates/koke-gpu/src/`、`KR/` = `crates/koke-render/src/`、`KC/` = `crates/kokewm-core/src/`、`SU/` = `third_party/smithay/`(rev cf43a02)。

## 背景

- 事実(1.1、1.3、調査 A risks 2)
  - 今の kokeWM は、どの `GpuError::DeviceLost` でも `Stop::Fatal(DeviceLost)` で終了コード 1 で終わる(`KC/app/tty.rs` の `gpu_failed`、`KC/app/nested.rs` の `gpu_failed`)。全クライアントが道連れになる。
  - A770(i915/ANV)は、自分の batch の hang のときだけでなく、GPU のリセットのときに batch が飛んでいただけでもデバイスロストを返す(`batch_pending`)。だから、他の GPU のアプリの hang でも kokeWM はロストしうる。【Z2-R0 の i915 の読み(下の節)で絞った: `batch_pending` が増えるのは GT 全体のリセット(道 B)で始まっていない request を持つ文脈だけで、既定の最初の答え(道 A)はほかの文脈に触れない。ANV が `batch_pending` でロストとするかは mesa の問いで、開いている】暴走したフラグメントシェーダは少なくとも約 7.5 秒(rcs0/ccs0 の preempt timeout)、画面全体を止める。
  - koke-gpu のどの GPU のオブジェクトも `Rc<DeviceShared>` を持ち、デバイスを生かす(`KG/device.rs`)。`GpuPoint` は装置を持たない u64(`crates/koke-resource/src/retire.rs`)で、`in_flight`、completion、stats、presenter、render_state、vk_smithay の fence と view が持つ。
  - Smithay の surface ごとのテクスチャの表(`RendererSurfaceState::textures`、`ContextId` がキー)は、新しいバッファの commit か surface の破棄でしか消えず、消す公開の関数もない(`SU/src/backend/renderer/utils/wayland.rs`)。commit しない surface(壁紙の layer、止まった窓)は、古い `ContextId` のテクスチャを持ち続ける。【作り直しの波で、Smithay の patch 8(`ContextId::retire`、退いた文脈の項目を surface の次の import で刈る)を足した。決定 3】
  - KMS の側(DrmCompositor、GBM の BO、FB)は Vulkan のデバイスと別で、鎖を落とすと CRTC が消える(`KC/testkit/fake_scanout.rs`)。
- 計画の裁定(m3-plan 3 の 5–7)
  - ロストで終わらず、VkDevice から上を「デバイスの世代」で作り直す。クライアントは切らず、KMS の鎖は残す。
  - 復帰が持つのは順だけで、持ち主の一覧は持たない。持ち主は世代が変わったら自分で作り直す(キャッシュは世代をキーにする)。
  - 試験は偽の注入で行う。製品のビルドにある入口 `GpuDevice::mark_lost()` を、起動の旗 `--debug-allow-gpu-lost` のあるときだけ `kokectl debug gpu-lost` から呼ぶ。旗のない kokeWM は断る。

## 決定

1. **ロストで終わらず、VkDevice から上を「デバイスの世代」で作り直す。KMS の鎖は残す。**
   - 復帰の順(`KC/app/recovery` が持つ)【作り直しの波で改めた。計画 3.2】: 検出はどれも `Recovery::lost(cause, now)` を通り、守りに数えさせて作り直しを保留にするだけ(保留の間の検出は数え直さない。描画は保留の間止める)。作り直しはループの安全な点(`after_iteration` の始め。head ごとの道の中では走らせない)で `Recovery::run_pending` が次の順に行う。不変条件: 古いデバイスの仕事の終わりが示されるまで、何も落とさず、作らず、替えない。install(段 6)までは出力のシーンと KMS の鎖を新しい世代へ替えない。静めた古い世代は二度と使わない。install の前の失敗はセッションを終える(古い世代へ戻すことも、同じプロセスの中でやり直すこともしない)。【CP-M3-0 の見直しの C6-04(2026-10-10)で改めた。前の「差し替えの前の失敗は、古い状態をそのまま残す」は実装の順と合わなかった: `begin_rebuild` が `mark_lost` と `discard_deferred` を先に行い、段 3 の `detach_old_timeline` は段 4 の `create` より前なので、失敗の時には古いデバイスはもう lost で timeline も外れている】
     1. 古いデバイスを静める(`RebuildHost::quiesce`。`mark_lost`、`discard_deferred(LOST_RETIRE_WAIT)` の型つきの結果 `QuiesceOutcome`。決定 11)。待ちの失敗は `RecoveryError::Quiesce` で諦める。
     2. 判断(純粋。決定 11): `Idle` は進む。`LostRetired` は `RealLoss::Rebuild` のときだけ進む。`LostUnproven` は諦める。(2026-12-11 の注、151 章の CP2 の段 UR の U1210#3: `decide` はロストの見方(`LostCause`)も見る。`RealLoss::Exit`(`--debug-exit-on-real-loss`)では、検出したロスト(`Detected`)は `Idle` でも進まず `RealLossNotRebuilt` で終える。注入のロストと既定の `Rebuild` は前のとおり)
     3. 古い timeline を外す(`CompletionWatch::detach_old_timeline`。完了の源を外し、古いフレームの保持を落とす。決定 7)。
     4. 次の世代を作る(`RenderDeviceFactory::create(epoch.next(), timeline_from)`)。形式が古いものと違えば `FormatsChanged` で諦める(dmabuf のグローバル、DrmCompositor の形式、ネストのホストの形式はそれから選んだもので、作り直さない)。
     5. 全出力のシーンを作り、全部そろってから差し替える(`replace_scenes` と `OutputRenderState::rebuild_device`。決定 5)。途中の失敗(`Scene`)は何も替えない。
     6. 新しいレンダラを入れ、timeline を替え、古い文脈を退かせる(Smithay の patch 8 の `ContextId::retire`)。【B の第 3 部で実装済み: `Runtime::finish_rebuild` が替えた古い `VkRenderer` を `VkRenderer::retire` で落とす(文脈を退かせてから落とす)。計画 3.2 は `LostGpu` に `ContextId` を持たせて段 5 で退かせる形だったが、退くのは替えたレンダラそのものなので、それを消費する 1 つの操作にし、Smithay の型を復帰の総称の型に通さない】
     7. 古いデバイスが消えたことを求める(`GpuDevice::destroy`。決定 3)。
     8. 全 head に描き直しを求める(計画の「連続の失敗の数えを戻す」はしない。下の結線の項)。`gpu recovered n=… epoch=… timeline_from=… outcome=idle|lost-retired devices=… cause=… submit_failed=…` を出し、見張りを始める(決定 8)。
   - どの `RecoveryError` も諦め(`Stop::Fatal(DeviceLost)`、終了コード 1。誤りはログの行に入る)。やり直しを足すなら、上の不変条件(静めた古い世代は使わない、install の前の失敗は終える)を先に改める(C6-04)。【順、判断、`RecoveryError` は B の第 1 部で実装済み(`KC/app/recovery.rs`、`recovery/rebuild.rs`。L0 の B1–B3、L2 の B8–B10)】
   - 【B の第 2 部で実装済み】結線:
     - 段 1、3、6、7 は `Runtime` が持つ: `begin_rebuild`(`mark_lost` と `discard_deferred(LOST_RETIRE_WAIT)`)、`detach_old_timeline`、`keeps_formats`(描く形式と読む形式を集合で比べる。M5b の波 2 から起動の確かめの表も(ADR-029 決定 38)。波 3 から比べは `vk_smithay::formats::RendererFormats::same_as` が持ち、表は `RendererFormats` が持つ。単体の試験 `formats_are_kept_with_the_same_pairs_and_check_alone`。CP-M5b-1 の後の MIN)、`finish_rebuild`(`VkRenderer` を替えて古いものを `retire` で落とし、完了の timeline を替え、古いデバイスの `destroy` を求める。残れば台帳の `gpu.*` と `vk_smithay.*` をログに出して `OldDeviceRetained`)。
     - `RebuildHost` は両バックエンドで 1 つの型 `OutputsRebuild`(`KC/app/rebuild_host.rs`)。`Runtime` と出力の `OutputRenderState<OutputScene, P>` の列を借り、段 5 は `replace_scenes` と `rebuild_device`。TTY は駆動中の head の出力、ネストは 1 つの出力を渡す。計画 4.6 は「`TtyApp` と `NestedApp` が実装する」だったが、復帰(`Recovery`)と工場をアプリの中に持ったまま `run_pending(host, factory)` に渡すには、アプリの別のフィールドを借りる型が要る。違うのは出力の列だけなので 1 つにした。
     - 次の世代は `VkRenderDeviceFactory`(`KC/app/render_device.rs`)が開く。起動の最初の世代も同じ工場が開く(`open_first`。TTY の `open_renderer` とネストの `NestedApp::start` の開く道を置き換えた)。同じ render node、同じ台帳、同じ validation、1 つの共有の `Diagnostics`(`open_with_diagnostics`)、`--modifiers`、`--debug-gpu-delay`。`TtyParts.devices` と `NestedApp.devices` が `Box<dyn RenderDeviceFactory<Renderer = VkRenderer>>` で持つので、試験は失敗する工場を差し込める。
     - 検出: 両バックエンドの `gpu_failed` は `DeviceLost` を `on_device_lost(LostCause::Detected)` に渡し(誤りの行は出さない。行は復帰が出す)、`Recovery::lost` が `Rebuild` ならループを起こし(`LoopSignal::wakeup`)、`GiveUp` なら終わる。`kokectl debug gpu-lost` は `mark_lost` の後に `on_device_lost(LostCause::Injected)`。
     - 作り直しは `after_iteration` の始め(`rebuild_after_loss`)。保留の間 `render` は何もしない。作り直しの後、TTY は全 head に、ネストは出力に `ClockEvent::Damage` を送る。
     - 計画の段 8「連続の失敗の数えを戻す」はしない: 時計(koke-timing)に数えを戻す口がなく、ロストはふつう最初の失敗した present で見つかり、次の成功した present が数えを 0 に戻すため。
     - ログの行(worker C の e2e と tty_report が読む。L0 `the_recovery_logs_the_lines_the_reports_read`、L3 B11): WARN `gpu lost cause=…`(保留の間の 2 度目の検出は debug)、INFO `gpu recovered n=… epoch=… timeline_from=… outcome=idle|lost-retired devices=… cause=Detected|Injected submit_failed=true|false`(この順。`outcome` は Display(`%`)で、引用符はつかない。`cause` はロストをどう見たか(最初の検出の道)、`outcome` は静めて何を示せたかで、別のこと: `cause=Detected outcome=idle` もある。`submit_failed` は古いデバイスの `vkQueueSubmit2` が `VK_ERROR_DEVICE_LOST` を返したか(決定 11 の前提)。`cause` と `submit_failed` は 151 章の CP2 で足した。L0 `the_recovered_line_tells_the_cause_from_the_outcome`)、ERROR `gpu lost too often cause=… rebuilds=…`、ERROR `gpu recovery failed error=…`(誤りとその源の鎖)、ERROR `gpu recovery gave up n=… first_flip_ms=…`(見張り)。どれも target は `kokewm_core::app::recovery`。
   - 復帰は**順だけ**を持ち、持ち主の一覧を持たない。M4 のプール、ghost、M6 の文字の atlas が覚えて登録しなくてよい。

2. **デバイスの世代(`DeviceEpoch`、`StaleDevice`)。**【Z2 の最初の波で実装済み】
   - koke-gpu の `GpuDevice` が `DeviceEpoch` を持つ(`DeviceOptions::epoch`。Smithay の `ContextId` と同じ値でよい)。最初は `DeviceEpoch::FIRST`(0)、作り直しごとに `next()` で上げる。`GpuDevice::epoch()` で読む。
   - GPU のオブジェクト(`Image`、`ForeignImage`、`Pipeline`)は作ったときのデバイスの世代を持つ(`device_epoch()`)。古い世代のオブジェクトを新しいデバイスの submit に使えば、記録の前に型つきの `GpuError::StaleDevice` で断る(validation の誤りや未定義の振る舞いにしない)。`DeviceLost` と同じ段に置き、`ContractError` の中には置かない。作り直しの後に普通に起きる状態で、呼び手の誤りではなく、持ち主が見分けて作り直すため。同じ世代の別のデバイス(独立に 2 つ開いた)は今までどおり `ContractError::WrongDevice`。分けるのは `submit.rs` の `cross_device`。L3 `resources_of_an_earlier_generation_are_stale` が 7 か所(`stage_upload`、submit の upload、record_upload、render の的と入力、copy_to_host、draw)を本物のデバイスで見る(dmabuf の import の道も同じ `cross_device` を通る)。
   - 持ち主は世代が変わったら自分で作り直す。キャッシュは世代をキーにする(vk_smithay の 3 つのキャッシュは `invalidate_caches` で全部落とす。`KC/vk_smithay/renderer.rs`)。

3. **古いデバイスを確実に落とす(F1)。**
   - vk_smithay の `VkTexture` を弱い参照(世代つきの ID)にし、実体の `koke_render::Texture` は Renderer の表が持つ。Renderer を落とせば、Smithay の surface ごとの表に古い項目が残っても、古いデバイスは生きない(古いデバイスを生かさないことには Smithay の patch は要らない。表の項目の増え方は下の patch 8)。**【作り直しの波の A-2 で実装済み(ADR-014 の追記: 表の同一性つきの弱い参照、`StaleTexture`)。L3 B12(TTY)と B16(ネスト)が、client の surface を描いたままの作り直しで `gpu.devices` が 1 に戻ることを見る】**
   - koke-gpu はロストの後の遅延の破棄(シーン、staging、スロット)を retire を待たずに行う(`GpuDevice::discard_deferred`。ロストの後、timeline がもう進まないため)。壊す前に `vkDeviceWaitIdle` を呼ぶ。本物のロストではすぐ返り、`mark_lost` の注入では GPU がまだ動いているので、走っている submit が済むのを待つ(待たずに壊すと、使用中のハンドルを壊す。L3 `discard_deferred_waits_for_the_work_in_flight`)。【Z2 の最初の波で実装済み。作り直しの波の A-1 で、結果を型つきにした: `discard_deferred(retire_wait) -> Result<QuiesceOutcome, GpuError>`(決定 11)。待ちがロスト以外で失敗したら `Err` を返して何も壊さない】
   - 【B の第 2 部】ロストで終わるセッション(作り直しの失敗、諦め)の終わりでは、`Runtime` の終わりの段 5 が、GPU の settle が `DeviceLost` で失敗したとき、出力の台帳を確かめる前に `discard_deferred` で遅延の破棄を済ませる(`discard_lost_work`)。デバイスの destroy が壊すものを先に壊すだけで、出力のシーンとスキャンアウトの import が台帳に残って `--census-check` を落とさない(L3 B15 `a_scene_failure_at_the_second_head_exits_1_with_clean_exit_checks`)。
   - 台帳に `gpu.devices`(生きている `DeviceShared` の数)を足し、作り直しの後に 1 であることを試験で見る(ADR-005 の追記)。【Z2 の最初の波で実装済み】
   - 【作り直しの波(R6)】古いデバイスが残れば、どのビルドでも諦める: install の後の `GpuDevice::destroy` が `Err` を返したら(何かがまだ持つ)、台帳(`gpu.devices`、`vk_smithay.*`)をログに出して `RecoveryError::OldDeviceRetained { devices }` で終了コード 1。知らない持ち手が submit に届いても `StaleDevice` で断るので未定義の振る舞いにはならないが、守りの窓が作り直しを通すたびに、残ったデバイスとそのプールとシーンが積もるため。終了は今の振る舞いなので、どのセッションも前より悪くならない。L3 の 100 回の試験(A3、B12)がそうならないことを保つ。
   - 【作り直しの波(R4、Q5)】弱い参照で古いデバイスは生きないが、Smithay の surface ごとの表(`textures` と `renderer_seen`)は作り直しのたびに 1 項目ずつ増える。Smithay の patch 8(`ContextId::retire`、退いた文脈の項目を surface の次の import で刈る、`renderer_context_count`)で、残りを surface の数で抑える(ユーザーの承認 Q5。worker A、ADR-002 の追記)。【B の第 3 部で実装済み: 決定 1 の段 6 の退かせ。作り直しの後に描いた surface は今の文脈の項目だけを持つ(`renderer_context_count` が 1。L2 B9、B10、L3 B12、B16)。描かれない surface は、最後に描かれたときの数を超えない(計画 3.3)】
   - 見直しの点検の項目: `VkTexture` か `VkBackdrop` を持つ新しい持ち手(M3、M4 のカーソルのタイル、キャプチャなど)は、表を通して解決するか、鍵だけを持つ。`GpuDevice` を写して持つ新しい持ち手(閉包を含む)も同じで、作り直しの後に残れば `OldDeviceRetained` で終わる(TTY の GPU の試験の偽の鎖は、そのため装置ではなく render node を持つ: `host_allocator_on`)。レンダラを替える新しい道は、古いレンダラを `VkRenderer::retire` で落とす(落とすだけでは文脈が退かず、Smithay の表が作り直しごとに増える)。

4. **GPU の時点(F4)。**【timeline の `initial_value` は Z2 の最初の波で実装済み。待ちの退かし方は作り直しの波】
   - 新しいデバイスの timeline semaphore は `VkSemaphoreTypeCreateInfo::initial_value` = 古いデバイスの `last_submitted` で作る(`DeviceOptions::timeline_from`。koke-gpu の open の 1 か所)。そうしないと、新しい timeline は 0 から始まり、古い点(数万)は何時間も完了しないか新しい点と混ざり、持っているクライアントのバッファと presentation の返事が退かない。
   - 作り直しの後、`in_flight`、presenter、completion の待ちが 1 フレーム以内に空く(`<GpuDevice as CompletionSource>::completed` は、新しいデバイスでも古い点を完了として返す。初期値のおかげ)。

5. **描画の状態(F1)。** ADR-011 決定 6 の「レンダリング状態の無効化」(`SceneHistory::invalidate`、新しい要素の `Id`、`reset_buffer_ages`)を全部の出力に当てる(`OutputRenderState::invalidate_render_state` の 1 回。`InvalidateReason::DeviceRebuilt` を足す)。DrmCompositor の私的なトラッカーは framebuffer-effect の backdrop を要素の `Id` で持つので、全面のダメージだけでは落ちない。**【作り直しの波】**
   - 【B の第 1 部で実装済み】`OutputRenderState::rebuild_device(scene)` が、新しいデバイスのシーンへの差し替え(今の encode の計画を渡す)、`OverlayCache::forget_images`(オーバーレイのキャッシュは文脈をキーにしないので、古いテクスチャを新しいフレームに渡さないよう画像を忘れ、次のフレームで新しい要素として import し直す)、`invalidate_render_state(DeviceRebuilt)` を 1 つの操作にする(ADR-011 の追記)。試験は L2 の B4、B6。

6. **KMS の側は残す(R7)。** DrmCompositor(スキャンアウトの鎖)、GBM の BO、KMS の FB は捨てない。捨てるのは Vulkan の import だけ。表示中の BO は次のフリップが済むまで保ち、modeset はしない(`FakeKms` の modeset の数が 0)。**【作り直しの波】**
   - 【作り直しの波】提示部には触れない(`rebuild_device` は KMS の鎖、待っているフリップ、ネストのホストのバッファを残す)。ロストの前に queue したフリップは古いフレームで来て、その点は新しい timeline で完了とみなす(`timeline_from`)。試験は L2 の B5(`DrmPresenter<FakeScanout>`)と B10(100 回で最初の後の queue はどれも modeset でない)、L3 の B11–B14(`FakeScanout` の記録に modeset なし。pause の間のロストの後の resume は resume の modeset 1 回だけ)。

7. **クライアントのバッファと飛んでいたもの。**【作り直しの波。R1 とユーザーの決定 Q2、Q3 で改めた】
   - dmabuf は今 attach されているバッファを新しい世代で次の描画で import し直す。shm は今 attach されているバッファから上げ直すので崩れない(`RendererSurfaceState` が今の `Buffer` を持ち、wl_buffer は最後の写しが落ちるまで release されない)。新しい `ContextId` の最初の import は全面の damage で上げる。バッファのない surface は次の commit まで描かない。一度しか commit しない layer も、次に描かれるフレームで import し直す(L2 の B9)。
   - xdg の窓に同じ大きさの configure は送らない(Q2)。どの今のバッファも import し直せるので要らず、どのクライアントにも描き直しを強いる。L3 の golden が全 surface の表示を示す。崩れるツールキットが見つかったときだけ足す。【B の第 2 部: L3 B16 が、作り直しの後に窓へ configure が来ないことを見る。第 3 部: B12 の golden は窓と一度しか commit しない layer を描いたまま、100 回の後も最初のロストの前の画面と同じ】
   - 作り直しは `in_flight` の保持(kokeWM の `Buffer` の写し)を落とすだけで、protocol の release を約束しない(R1、Q3。L3 B16 がネストで、置き換え済みのバッファは作り直しで、今のバッファは置き換えてそのフレームが完了してから release されると見る): 置き換え済みのバッファはこれで最後の写しを失い、wl_buffer.release と release point がここで出る(quiesce が古いデバイスの仕事の終わりを示した後なので安全)。surface の**今の**バッファは Smithay(`RendererSurfaceState.buffer`)も持つので release されない。新しいデバイスがそれを読むので、release point を強いて signal すると、クライアントが読まれているバッファに書きうる。今のバッファの release は、surface が置き換えるか外すか破棄したとき、それを読んだ新しい世代のフレームが完了してから、いつもどおり出る。【B の第 1 部で実装済み: `CompletionWatch::detach_old_timeline` と `ClientBuffersInFlight::drop_all_holds`。試験は B7、B7a、B7b(wl_buffer.release と drm-syncobj の release point)】
   - presentation は、KMS に届かなかったフレームのものだけ discarded(Q3。KMS は残すので、ロストのときに待っていたフリップは提示される)。キャプチャのフレームは failed。
   - 古いデバイスの完了の源(fence の源とポーリングのタイマ)は、登録の印を持って外す(R5)。signal しない fence の源と fd が残らず、遅い callback が新しい timeline に対して retire しない(源の callback は登録したときの世代を持ち、世代が違えば何もしない)。【B の第 1 部で実装済み。試験 B7c】

8. **失敗とループの守り(R7。`RecoveryGuard`)。**【ガードは Z2 の最初の波で実装済み(L0)。限度、見張りの改め、`Recovery` は作り直しの波の B の第 1 部、見張りのタイマと最初のフリップの結線は第 2 部で実装済み】
   - `RenderDeviceFactory::create` が失敗したとき、どの `RecoveryError` のとき、または作り直しから 10 秒以内に新しいデバイスのフレームのフリップが出ないときは、直ちに `Stop::Fatal(DeviceLost)`(黒い画面のまま止まらない)。10 秒の見張りは `Recovery::tick`(`RecoveryGuard::tick`)、その期限は `Recovery::deadline`。【M3-0 の C2-01 で直した: 10 秒は作り直しの終わりから数える。`Recovery::run_pending` は作り直しの後に `RebuildHost::now` を読んで守りに渡す(前は作り直しの前に読んだ時刻で、quiesce の待ちと作り直しの時間だけ短かった)。ネストは見張りのタイマも作り直しの後に読んだ時刻で張る。L0 の `the_watchdog_counts_from_the_end_of_the_rebuild`】
   - 60 秒に 3 回のロストで、今と同じ `Stop::Fatal(DeviceLost)`(終了コード 1)。`RecoveryGuard::lost` が窓の中の回数を数え、3 回目で `GiveUp` を返す。保留の作り直しの間に同じロストを別の道で見ても数え直さない(`Recovery::lost`)。
   - 限度は `RecoveryLimits { window, losses, first_flip }`: `PRODUCTION`(60 秒、3 回、10 秒)と、`--debug-allow-gpu-lost` の `DEBUG`(窓 2 秒、3 回、10 秒。e2e は 1.1 秒以上あけて注入し、S7a は 40 秒ごと。Q4)。起動の `LaunchConfig.recovery: RecoveryPolicy` が持ち、L3 は自分の限度(`first_flip` = 200 ms など)を渡せる。
   - 【作り直しの波(計画 1.5)】見張りを止めるのは、古いデバイスの最後の点(`timeline_from`)より後の点のフリップだけ(`Recovery::flipped(point)`)。TTY では作り直しの後の最初の vblank は、ふつうロストの前に queue したフリップなので、それで止めると新しいデバイスが一度も描けなくても見張りが消える。
   - 【作り直しの波(計画 1.6)】VT が pause の間や全 head が off の間はフリップが来ないので、アプリが `Recovery::no_flip_expected(now)` で時間を始め直す(pause の間のロストが 10 秒で諦めない)。
   - 【B の第 2 部の結線】TTY: `recovery_timer` を `Recovery::deadline` に合わせ、鳴ったとき、セッションが pause 中か全 head が off なら時間を始め直し、そうでなければ `tick`。resume と head の power on(`flips_can_come`)でも始め直す。`on_vblank` は `presenter.flipped()` の返したフレームの点を `Recovery::flipped` に渡す。ネスト: 提示の `Submitted { point }`(ホストに渡したフレーム)を `flipped` に渡す。ネストには pause がなく、ホストの窓が隠れても低い頻度で commit するので、始め直しはない。試験は L3 B13、B15(`first_flip` 200 ms でフリップなしは諦め、pause の間は諦めない)。
   - 本物の hang は防げない(画面は 7.5 秒以上止まる。Intel Arc(i915)での観測で、GPU とドライバで変わる。2026-12-11 の注、151 章の J-12618)。防ぐのはセッションを失うことだけ。

9. **試験は偽の注入で行う(F7)。**【入口と旗と守りは Z2 の最初の波で実装済み。偽のレンダラの注入、L2 の 100 回と組み合わせ、L3 の 100 回、e2e は作り直しの波】
   - 入口 `GpuDevice::mark_lost()` は製品のビルドにあり(hang させずにロストを記録する)、`State::gpu_lost(Cause::Injected)` の側から呼ぶ(最初の波では両バックエンドの `IpcTarget::inject_gpu_lost` が呼び、`on_device_lost(LostCause::Injected)` に入る)。
   - 注入のロストは本物のロストと違い、GPU はまだ submit を走らせている。`mark_lost` の後、`<GpuDevice as CompletionSource>::completed` は `last_submitted` を返すので、作り直しの順は、`in_flight` の `Buffer` を放して release point を signal する前と、遅延の破棄の前に `vkDeviceWaitIdle` を通す(遅延の破棄は `discard_deferred` の中で待つ)。
   - e2e と S7a の `kokectl debug gpu-lost` は、起動の旗 `--debug-allow-gpu-lost` があるときだけ受ける。旗のない kokeWM は断る(`unsupported`)。製品のバイナリは試験の feature なしでビルドし、今の IPC にはデバッグの門がないので、門のない `gpu-lost` は同じ uid のどのクライアントにもセッションを落とさせるため。
   - L2 は偽のレンダラの submit が指定の回に `DeviceLost` を返す(`KC/testkit`。Z12 は e2e の煙のフレームだけを足す。偽のレンダラの注入はこの項目が持つ)。【B の第 1 部で実装済み】`RecordingRenderer::lose_at_finish(n)` が n 番目の `Frame::finish` を `RecordingError::DeviceLost` で失敗させ、結んだ `FakeGpu`(`RecordingRenderer::on_gpu`。偽のデバイスの timeline、完了の fence、ロストの印)を lost にするので、`GpuTimeline::completed` が `DeviceLost` を返す。失敗した present → 保持の retire → `DeviceLost` → 作り直し、という本物の検出の道を通る(L2 の B8)。
   - 【作り直しの波(Q1)】ロストの組み合わせ(pause と resume、hotplug、出力の適用、HDR on、ポリシーのホストの再起動)は、`TtyApp` をレンダラについて総称にせず、TTY の GPU の試験の台(本物のレンダラ、偽の KMS と VT とスキャンアウト)で、選んだ submit にロストを注入して回す(koke-gpu の `inject_loss_at_submission`)。GPU のない L2 は 100 回の作り直し、1 フレームでの待ちの空き、modeset なしを部品の段で見る(B10)。
   - 【B の第 2 部で実装済み】L3 は `KC/app/tty/gpu_tests/device_lost.rs`(B11–B15、B17)と `KC/app/nested/gpu_tests.rs`(B16)。注入は submit の失敗(本物の検出の道)、`inject_gpu_lost`(IPC の道)、ドライバの報告の結果(`simulate_idle_wait`、`replace_latest_fence`)。組み合わせは pause の間、resume の直後、hotplug の落ち着く間、出力の適用(kokectl の倍率)、HDR on の切り替えの間。ポリシーのホストの再起動は、試験の台がサービスを起こさないので入れていない(IME の再起動は C2 の e2e)。【B の第 3 部】B12(`a_hundred_rebuilds_with_a_layer_surface_that_never_commits`)は 100 回(半分ずつ submit と IPC)で、窓と一度しか commit しない layer の surface を描いたまま、毎回、装置 1、surface ごとの文脈の数 1、台帳と `fd.sync_file` が最初の作り直しの後と同じ、modeset なし、最後に画面が最初のロストの前と同じ。台帳の基準を最初の作り直しの後に取るのは、レンダラが描いたスキャンアウトの BO ごとに import(`gpu.image.foreign_target`、`vk_smithay.target_cache`)を持ち、ロストの前に窓と layer を描いたフレームは、新しいレンダラの 1 フレームより多くの BO に描くため。ネストの B16 `a_window_drawn_by_the_lost_device_is_drawn_again_by_the_next_one` は、古いデバイスが読んだ今のバッファを持つ窓で作り直し、装置 1、文脈 1、その今のバッファは release されないことを見る。
   - 【worker C と統合】e2e は `crates/kokewm/tests/e2e/nested_device_lost.rs`: `nested_device_lost`(煙の段。sway のネストで foot、gtk4-demo、一度しか commit しない swaybg の壁紙を出したまま、1.1 秒以上あけて 10 回注入し、毎回 `gpu recovered n=k` の行と新しいデバイスのフレーム(点が `timeline_from` より後)がホストに届くこと、`gpu.devices` 1、クライアントの生存を見る。終わりに壁紙と窓が見え、終了コード 0)、`nested_device_lost_too_often_exits_1`(2 秒の窓に 3 回で `gpu lost too often` と終了コード 1)、`nested_device_lost_during_an_ime_restart`(全部の段。fcitx5 の再起動の直後のロストで、作り直しと再起動の両方が終わり、前後に日本語を確定する)、`nested_gpu_lost_is_refused_without_the_flag`。S7a の s7a-lost は tty-run.sh が 40 秒ごとに 5 回注入し、tty_report が head ごとの黒い時間を出す(m3-plan 7.1)。
   - 繰り返しの試験は 60 秒に 3 回の守りに当たらないようにする(L2 は ManualClock で時刻を進め、e2e は旗の短い窓、S7a は tty-run.sh が 40 秒ごとに注入)。
   - 本物の hang(s7-hang の道具。15 秒で自分で終わるループ)は自動の試験では起こさない。門が名前で止める。S7 の s7-hang の実行だけ(決めること 3。`RealLoss::Rebuild` の受け入れの関門、決定 11)。**【作り直しの波: 門は入った(`check-gpu.sh` と `check.sh` はどの引数でも `s7[-_]hang` を終了コード 2 で断り、`check-deps.sh` は koke-render の外のマニフェストの feature `s7-hang` を FAIL にする)。s7-hang の道具(koke-render の feature `s7-hang` の `hang::BoundedLoop`、`hang.frag`、例 `s7_hang`)と tty-run.sh の実行 `s7-hang` は、2026-10-09 のユーザーの判断で入れた(m3-plan 7.2)】**

10. **試用中の印(trial marker)。**【設計のみ。実装は M4 の最初、S8】
    - 試用中の印は `$XDG_STATE_HOME/kokewm/trial/` に置き、有効にする前に書いて fsync し、生き延びたら消す。M4 の重い効果を最初に有効にするときと、M4 の後の利用者のシェーダ(13.5)に使う。state の場所がないときは書かない(試験がユーザーの状態を汚さない)。

11. **静めた結果と本物のロストの方針(R2、R3、Q6)。**【作り直しの波。判断と方針は B の第 1 部、koke-gpu の型つきの `discard_deferred` と `QuiesceOutcome` は worker A の A-1、旗と `LOST_RETIRE_WAIT` の結線は B の第 2 部で実装済み。`app::recovery` は koke-gpu の `QuiesceOutcome` をそのまま使い、ログの名(`idle`、`lost-retired`、`lost-unproven`)だけを持つ。L3 B17】
   - 古いデバイスを静めた結果は型つき(`QuiesceOutcome`): `Idle`(`vkDeviceWaitIdle` が返った。どの submit も完了した。注入のロスト。2026-12-11 の注、151 章の CP2 の段 UR: 検出したロストでもドライバがロストを残さなければなりうる(Intel のドライバでは出ないと見ている。装置では確かめていない)。そのときの判断は上の手順の 2)、`LostRetired`(ドライバがロストを報告し、最新の submit の sync_file が `LOST_RETIRE_WAIT`(2 秒)の内に signal した)、`LostUnproven`(signal しなかった、または最新の submit の sync_file がない)。待ちがほかの誤りで失敗したら `Err` で、何も壊さない(R3)。
   - signal した sync_file はカーネルの証明: dma-fence は、終わったか二度と走らないときだけ(誤りつきでも)signal し、1 つのキューの fence は順に signal する。だから最新の sync_file の signal は、古いデバイスのどの submit もクライアントのバッファとスキャンアウトの BO に触れないことを示す。`vkDeviceWaitIdle` が `ERROR_DEVICE_LOST` を返しただけでは何も示さない。
   - 判断: `Idle` はいつも作り直す(2026-12-11 の注、151 章の J-12617: `RealLoss::Exit` では、検出したロスト(`LostCause::Detected`)は `Idle` でも `RealLossNotRebuilt`。旗がドライバの報告したロストで終えると言うとおりにした。注入のロストと既定の `Rebuild` は変わらない。L0 `a_detected_loss_of_an_idle_device_gives_up_when_exit_is_selected`)。`LostRetired` は `RealLoss::Rebuild` のときだけ作り直し、既定の `RealLoss::Exit` では `RecoveryError::RealLossNotRebuilt`(今までどおり終了コード 1)。(2026-12-10 の注、J-12539: 既定は `RealLoss::Rebuild` になり、`Exit` は `--debug-exit-on-real-loss` が選ぶ。追記「本物のロストの既定を Rebuild に」)`LostUnproven` は `RecoveryError::LostWorkUnproven` で、保持を何も落とさずに終わる(古い文脈がまだ読むかもしれないバッファに、書いてよいとクライアントに告げない)。
   - 前提(2026-12-11、151 章の J-12616): `VK_ERROR_DEVICE_LOST` を返した `vkQueueSubmit2` は何も積んでいないとみなす。その submit は点を得ない(`last_submitted` と最新の fence は前の submit のまま)ので、静めはその前の submit の sync_file で決まり、最初の submit なら「何も submit していない」で `LostRetired` になる(点を得ないことは koke-gpu の `submit.rs` を読んで確かめた: `queue_submit2` の `?` が `submitted` と `set_latest_fence` より前にある。その順を留める試験はない。L0 `a_submission_the_driver_failed_leaves_the_one_before_it_to_prove` はその後の静めの入力を言い直すだけで、前からの `a_signalled_latest_fence_proves_the_retirement` と `a_device_that_submitted_nothing_has_nothing_to_prove` と同じ呼びを見る)。mesa の側(ロストを覚えた装置は submit を断る、カーネルが断った execbuf は走らない)は読んでいない(下の「mesa が決めること」)。外れたときは、まだ走りうる batch の触るバッファを、書いてよいとクライアントに返しうる(追記「本物のロストの既定を Rebuild に」の 5 と同じ類)。起きたかは `gpu recovered` の `submit_failed=true`(`GpuDevice::submit_failed`)で分かる。判断は変えない: これを `LostUnproven` にすると、ロストがふつう次のフレームの submit で見つかるなら(推論)、本物のロストの多くが終了になり、既定の `Rebuild`(J-12539)を実際には戻す。そちらを選ぶのはユーザー。
   - `RealLoss::Rebuild` は、隠さない起動の旗 `--debug-rebuild-real-loss` が選ぶ(tty-run.sh の s7-hang の実行が渡す。決定 9)。既定を `Rebuild` にするのは、S7(別のプロセスの 15 秒で自分で終わるループのシェーダ)が本物のロストを正しく作り直したと示し、Z2-R0 が ban を見つけなかったときだけ(Q6)。S7 が kokeWM にロストを起こさなければ、ドライバの報告したロストは `Exit` のまま。(2026-12-10 の注: S7 は回さない(J-5122)ので、この条件は来ない。ユーザーが S7 なしで既定を `Rebuild` にした(J-12539)。`--debug-rebuild-real-loss` は残り、いつも `Rebuild` を選ぶ)
   - この波の保証: 注入のロストは作り直す。本物のロストは、S7 が一度正しく作り直したと示すまで、今までどおり終了コード 1。(2026-12-10 の注、J-12539: 本物のロストも、カーネルの証明(`LostRetired`)があれば既定で作り直す)

## Z2-R0 の読み: i915 の半分(2026-10-09)

`target/m3-0/z2-rebuild/r0-i915.md` の要約。源は手元の `~/git/linux-6.17.9`(動いているカーネルは 7.2.2。uapi のヘッダと `Kconfig.profile` は同じで、7.2.2 の `i915.ko` に要の文言がある。変わりうる所は同じ文書の 7 章)。**ANV の半分(mesa の源)は読んでいない**ので、下の「mesa が決める」の項は開いたまま。S7 が決める。

- **hang への i915 の答え(DG2、GuC の提出)。**
  - 道 A(既定の最初の答え): GuC が、yield しない文脈をその engine の preempt timeout(rcs0 と ccs0 は 7.5 秒)の後にリセットし、**その文脈だけ**を i915 に知らせる。罪のある request は `-EIO` で中身を no-op にされ、ほかの文脈は触られない。このマシンの 7.2.2 の journal の hang(10 回)はどれもこの道だった。
  - 道 B(心拍の止まり、GuC のリセットの失敗): GT 全体のリセット。始まっていた request を持つ文脈は**どれも**罪あり(`-EIO`)、始まっていなかった文脈は罪なし(`-EAGAIN` のまま全部やり直す)。表示はリセットしない(DG2 は `gpu_reset_clobbers_display` が偽)。
  - 道 C(wedge): すべてを `-EIO` で打ち切る。engine のリセットが失敗していても印を付けるので、そのときだけ fence の signal が GPU の止まりを示さない。wedge した GT は文脈の作成と execbuf を `-EIO` で断るので、作り直しは `RecoveryError::Create` で終わる。
- **`LostRetired` の証明はカーネルの段で成り立つ。** 1 つの文脈の request は順に提出され、順に終わり(RCS の breadcrumb は CS_STALL と flush の後)、文脈ごとに順に signal する。どの signal の道も、ハードウェアの読み書きの終わりの後(道 C だけが例外)。dma_resv の暗黙の fence は同じ request の fence なので、同じ答えになる。条件は 2 つで、どちらも mesa: VkQueue の仕事が 1 つの i915 文脈に乗ること、書き出した SYNC_FD がその submit の最後の request の fence であること。
- **ban はプロセスごとではない。** 文脈ごと(回復しない文脈は最初の罪で、そうでなければ 120 秒に 3 回で)と、fd ごと(ban の点が 9 で、その fd での文脈の作成だけを断る)。新しい fd は 0 から始まる。だから止める点 9.2(「ANV がプロセスの作り直しを求める」)は i915 からは起きない(wedge を除く)。ANV が `vkCreateDevice` ごとに新しい fd を開くかは mesa。
- **誤りの伝染。** 新しいデバイスの submit が、まだ signal の印のない古い `-EIO` の fence を(dma_resv か持っている sync_file で)待つと、黙って no-op にされうる。作り直しの順(最新の fence の signal の後に作り、submit する)がこれを防ぐ。
- **S7 の見込み。** 既定の設定では、s7-hang の 15 秒のループは道 A で 7.5–10 秒で止められ、kokeWM の文脈は触られない。kokeWM はたぶんロストを見ない(「loss: none」、計画のリスク 2)。本物のロストには道 B が要り、それは root の設定(rcs0 の `preempt_timeout_ms=0`)か GuC の失敗でしか来ない。その設定はユーザーの判断で、ここではしない。だから `RealLoss` の既定は `Exit` のまま(Q6)。(2026-12-10 の注: 既定は `Rebuild` になった。J-12539)
- **小さな提案(未実装)。** 静めるときに最新の fence の `SYNC_IOC_FILE_INFO` の status を読んで `gpu recovered` の行に出せば、S7 がどの道を見たか分かる(`-EIO` は罪あり、`-EAGAIN` は罪なし、1 はきれい)。
- **mesa が決めること(開いている。r0-i915.md の 6.3)**: ANV が文脈を回復しないものにするか、`VK_ERROR_DEVICE_LOST` を何から決めるか(`batch_active` だけか `batch_pending` もか、いつ問うか)、ロストした装置の `vkDeviceWaitIdle` がカーネルを待たずに返るか、VkQueue ごとに文脈が 1 つか、1 つの `vkQueueSubmit2` が 1 つの execbuf か、`VK_ERROR_DEVICE_LOST` を返した `vkQueueSubmit2` が何も積まないか(決定 11 の前提。151 章の CP2 で足した)、`vkCreateDevice` が新しい fd を開くか、`PERSISTENCE` を外すか、など 10 項目(r0-i915.md の数。上の 1 つは足したもの)。

## 検討した代替案

- **Smithay の patch で古い文脈のテクスチャを消す**: 最初の草案では採らなかった(ユーザーの承認が要り(ADR-002 決定 4)、古いデバイスを生かさないことには `VkTexture` を弱い参照にする道で足りる)。【作り直しの波で改めた(R4)】弱い参照はデバイスの漏れを止めるが、`textures` と `renderer_seen` が作り直しのたびに増えるのは止めないので、patch 8(退いた文脈を surface の次の import で刈る)を足す。ユーザーの承認は Q5(2026-10-09)。surface の種類ごとに消す関数(Codex の案)は、すべての種類の一覧が要るので採らない。
- **作り直しで今のクライアントのバッファも release する**(最初の草案の決定 7): 採らない(R1)。Smithay が今のバッファを持ち、新しいデバイスがそれを読むので、強いて release すると、読まれているバッファにクライアントが書きうる。
- **古いデバイスが残っても、試験とデバッグのビルドでは続ける**(Codex の案): 採らない(R6)。どのビルドでも諦め、試験がその 1 つの振る舞いを見る。
- **終わらせて監督が起こし直す(プロセスの作り直し)**: 採らない。クライアントが切れる。ANV がプロセスの作り直しを求めると分かったら、止める点(m3-plan 2.4)の戻り道で聞く。
- **終了コードを 3 など別の値にする**: ロストの終わりは今までどおり 1。起動し直してほしいのはポリシーのホストの話(ADR-023 の 75)で、合成器自身ではない。
- **世代を使わず `WrongDevice` のまま**: `belongs_to` のポインタ比較は古い世代も弾くので健全さには足りるが、ログと試験で「世代がずれた」と「別のデバイス」を区別できない。型つきの `StaleDevice` にした。

## 結果(トレードオフ・影響)

- Z2 の最初の波(8f81df3 の上)で入れたのは、デバイスの世代と `GpuError::StaleDevice`、`mark_lost` と `discard_deferred`、timeline の `initial_value`、台帳 `gpu.devices`、純粋な `RecoveryGuard`(L0)、起動の旗 `--debug-allow-gpu-lost` と `kokectl debug gpu-lost` の入口(旗がなければ断る)である。検出のときは、守りを 1 回たたいて台帳をログに出し、今までどおり終了コード 1 で終わる。これは Z2 の途中の段で、m3-plan 2.4 の戻り道を選んだのではない(戻り道は、台帳が 1 に戻らないか、ANV がプロセスの作り直しを求めると分かったときに、ユーザーに聞いて選ぶ)。
- 作り直しの実体(持ち主の放しと作り直し、全出力の無効化、KMS を残す、`VkTexture` の弱い参照、クライアントのバッファの上げ直し、10 秒の見張りと最初のフリップ)は Z2 の作り直しの波で入れ、`RecoveryStep::Rebuild` の腕を終わりから本物の作り直しに替える。そのとき `RenderDeviceFactory`、`InvalidateReason::DeviceRebuilt`、`GpuHealth` の読み、`RecoveryGuard::tick`/`flipped` の結線を加える。
- ANV が作り直しを許すか、作り直しで台帳が 1 に戻るかは、L3 の 100 回で確かめる。戻らなければ止める点(m3-plan 2.4)でユーザーに聞き、決定 4 の前提(利用者のシェーダ)はそろわないと記録する。
- `--debug-allow-gpu-lost` の旗は、今の `--debug-*` の旗と同じ扱い(セッションの旗。`--tty-check` には付かない)。製品のビルドでも使えるが、入口が門(旗)の後ろにあるので、旗のないセッションに同じ uid のクライアントがロストを起こすことはできない。作り直しの波から、守りの窓も 2 秒に縮める(決定 8)。`--debug-rebuild-real-loss` も同じセッションの旗(決定 11)。(2026-12-10 の注: `--debug-exit-on-real-loss` も同じ。追記「本物のロストの既定を Rebuild に」)
- 作り直しの波の B の第 1 部(2026-10-09)で入れたのは、作り直しの順と判断(`Recovery`、`RebuildHost`、`RenderDeviceFactory`、`RecoveryError`、`QuiesceOutcome`、`RealLoss`、`RecoveryLimits`)、見張りの改め、`OutputRenderState::rebuild_device`、`OverlayCache::forget_images`、`CompletionWatch::{detach_old_timeline, replace_timeline}`、testkit の `FakeGpu` と `RecordingRenderer::{on_gpu, lose_at_finish}`、L0 と L2 の試験(B1–B10。B9 と B10 の surface ごとの文脈の数の確かめは、A-2 の patch 8 の後)。
- B の第 2 部(2026-10-09、A-1 の上)で入れたのは、`VkRenderDeviceFactory`(起動と作り直しの両方)、`Runtime::{begin_rebuild, detach_old_timeline, keeps_formats, finish_rebuild}`、両バックエンドの `OutputsRebuild`、`after_iteration` の始めの作り直しと保留の間の描画の止め、見張りのタイマと最初のフリップ、ログの行、ロストで終わるセッションの終わりの遅延の破棄、L3 の B11–B17。これで `RecoveryStep::Rebuild` の腕は本物の作り直しになった。
- B の第 3 部(2026-10-09、A-2 と Smithay の patch 8 の上)で入れたのは、`VkRenderer::retire`(`finish_rebuild` が古いレンダラを落とすとき、その Smithay の文脈を退かせる)、L2 B9 と B10 の surface ごとの文脈の数、L3 B12 の窓と layer の surface と毎回の台帳、ネストの B16 の描いた窓の作り直し。これで client の surface を描いたセッションも作り直せる(A-2 の前は、Smithay の表のテクスチャが古いデバイスを持つので `OldDeviceRetained` で終わった)。
- 今のトレードオフ:
  - Smithay の表に残る古い文脈の項目は、作り直しの後にまだ描かれていない surface の分だけ(隠れた窓など。描かれた surface は次の import で刈る)。その数は surface ごとに、最後に描かれたときの数を超えない(計画 3.3)。同じ表を持つ Smithay の `MemoryRenderBuffer` は刈らない(kokeWM は契約の試験でしか使わない。ADR-002 の patch 8 の残した端)。
  - 作り直しの間(静める待ち、ドライバの報告したロストでは最長 2 秒、新しいデバイスとパイプラインの作成)、ループは止まる。L3 で 100 回が約 4 秒(窓と layer つき。1 回約 40 ms、validation 付き)。
  - 連続の失敗の数えは戻さない(決定 1)。

- **ログの行の固定(M3-0 の波 2 の小さな後続、2026-10-09)。** 作り直しの波の見直しで、`outcome` が `&str` の `Debug` で引用符つき(`outcome="lost-retired"`)で書かれているのに、L0 の試験(`the_recovery_logs_the_lines_the_reports_read`)は events を集める `log_capture::capture` で読むので引用符を見ず、計画と tty_report の試験の手書きの行がそれぞれの形を持っていた。そこで: `outcome` を `%` で出し(`outcome=idle`、`outcome=lost-retired`)、tty_report の `DeviceLosses` は引用符を外さずにそのまま読む。行の唯一の写しを `crates/kokewm-core/tests/fixtures/recovery-log.txt`(注入のロストの作り直し、`RealLoss::Rebuild` で退いたロストの作り直し、60 秒に 3 回目の諦め)に置き、三つの試験が同じ写しを読む: kokewm-core の `the_recovery_writes_the_pinned_lines`(`testkit::log_capture::written` が本番の書式、tracing-subscriber の既定の `fmt` の層を色なしで、このスレッドだけに入れ、書かれた文字を時刻の形まで比べる。tracing-subscriber は kokewm-core の dev-dependency だけで、製品の依存は ADR-007 のまま)、kokewm の main.rs の `the_log_format_writes_the_lines_the_scripts_read`(main.rs が入れる `log_format` が写しの最初の 2 行を同じに書く)、e2e の `tty_report::device_loss` の `the_readers_read_the_pinned_recovery_lines`(写しを tty_report の `DeviceLosses` と、`tty-run.sh` の `GPU_RECOVERED`、`GPU_GAVE_UP`、`ALLOWED_IN_S7A_LOST` に通す)。行を変えるときは写しと一緒に変える。

## 追記: M3-0 の Z3(2026-10-09。パスごとの GPU の時刻と作り直し)

Z3(ADR-014 の追記 M3-0 の Z3)は新しい GPU の持ち手を足した。決定 3 の規則(新しい持ち手は作り直しを通して解決する。決定の「見直しの点検の項目」)に当てた結果。決定は変えない。

1. **timestamp の query の pool はデバイスの世代に属する**。pool は `DeviceShared` が持ち(スロットごとの範囲はその中の割り当て)、デバイスと一緒に壊れる。koke-render も app も pool を持たない: koke-render は submit に印を付けるだけ、app の `app::frame_times::RecentFrames` と stats の行が持つのは点と時刻の数(`FrameTimes`)だけで、GPU の物を持たない。だから作り直しは pool について何もしない: 古いレンダラを落とせば古いデバイスとその pool が落ち、新しいデバイスが自分の pool を作る。
2. **ロストの後の読み**: ロストしたデバイスの読んでいない時刻は読まない(`discard_deferred` が捨てる。`completed` が誤りを返すので `submission_times` は `Unknown`)。作り直しの前の点の時刻は、新しいデバイスに問うと、その点が新しい timeline の始め(`timeline_from`)以下なので完了とみなされ、持っていないので `Unknown`。
3. **試験**: TTY の L3 `a_rebuild_leaves_no_query_pool_of_the_old_device`(`KC/app/tty/gpu_tests/device_lost.rs`): 窓と反転の矩形(backdrop のパス)を描いたセッションで、ロストの前に `gpu.query_pools` 1、作り直しと新しいデバイスのフレームのフリップの後に `gpu.devices` 1 と `gpu.query_pools` 1(古い pool が残っていない)、新しいデバイスの最新のフレームのシーンと backdrop の時刻が測れている。


## 追記: M3-0 の Z4(2026-10-09。使い回しの staging と作り直し)

Z4(ADR-014 の追記 M3-0 の Z4)は、upload の staging のバッファを使い回す idle の列を足した。決定 3 の規則(新しい持ち手は作り直しを通して解決する)に当てた結果。決定は変えない。

1. **idle の staging はデバイスの世代に属する**。列は `DeviceShared` が持ち(`idle_staging`)、バッファはそのデバイスの Vulkan の物なので、別のデバイスの upload に渡ることはない: `HostBuffer::staging` は自分の `DeviceShared` の列からしか取らない。koke-render も kokewm-core も staging を持たない(`PendingUploads` の `StagedUpload` はデバイスを持ち、作り直しで古いレンダラと一緒に落ちる)。
2. **ロストの後**: ロストしたデバイスでは、落ちた staging を列に入れずに retire の列へ回し(`is_lost`)、`completed` が誤りを返すので列から取ることもない。`discard_deferred` が retire の列の後に idle の列を壊し、残りはデバイスの Drop が壊す。
3. **試験**: koke-gpu の L3 `a_successor_never_reuses_the_lost_devices_staging_memory`(共有の台帳で、ロストしたデバイスの idle の staging が 1 本ある間に、次の世代の upload は新しい staging を確保し、古いものは `discard_deferred` で消える)と、kokewm-core の L3 `a_renderer_on_a_new_device_uploads_into_its_own_texture_and_staging`(同じ surface を、古いデバイスの renderer の後に新しいデバイスの renderer で import すると、新しいデバイスのテクスチャと staging に上がり、プールの画素を示す。古いデバイスの idle の staging はそのデバイスに残る)。

## 追記: CP-M3-0 での確定(2026-10-10)

CP-M3-0 の Codex の見直し(`docs/design/m3-codex-review.md`)の後に、m3-plan 12.1 と記録の 8 章の問いに、ユーザーが「全部おすすめで」と答えた。この ADR に関わるもの:

1. **確定**(12.1 の 1): 決定 1–10 と、M3-0 の追記 3 つ(結果の「ログの行の固定」、追記 Z3、追記 Z4)を、Z2 の実装(作り直しの波と、CP-M3-0 の見直しの直し。決定 1 の不変条件の文の C6-04、決定 8 の見張りの起点の C2-01 を含む)と照らして確定した。ステータスを承認済みにした。
2. **決定 11 は今のまま**: ドライバの報告したロストの既定は `RealLoss::Exit`(終了コード 1)。`Rebuild` を既定にするかは、S7 の s7-hang(`RealLoss::Rebuild` の受け入れの関門)と Z2-R0 で決める(決定 11 の文のとおり)。(2026-12-10 の注: S7 なしで既定を `Rebuild` にした。追記「本物のロストの既定を Rebuild に」、J-12539)
3. **idle の staging の上限**(追記 Z4。12.1 の 3): 4 本、128 MiB まで、使われずに 600 の完了した submit で放す、を今の値のまま確定した。
4. **s7-hang の道具の時間**(見直しの C1-04。12.1 の 8): (a)。道具の `HANG` を 15 秒にし、決定 11 と計画の「15 秒で自分で終わるループ」の文は変えない。道具の直しは S7 の前に、見直しの R2-01–R2-03 と一緒に別の作業でする(記録の 6 章)。【2026-10-10 の閉じの波で直した: パスの長さは koke-render の `hang::HANG_PASS`(15 秒。7.5 秒のプリエンプトの時間切れ `hang::RESET_AFTER` の 2 倍)の 1 か所で、例 `s7_hang` はそれを使う。試験 `hang::tests::the_hang_pass_is_the_approved_15_s`(記録の 5.5)】
5. **Z2 の見積りの超過**(12.1 の 6): 作り直しの波が Z2 の残りの予算を超えたことを知らせ、そのまま受け入れた。
6. 開いているもの(変わらない): S7a、S7、Z2-R0 の ANV の半分、B14(ポリシーのホストの再起動)。

## 追記: M3 の C0(2026-10-10。カーソルのタイルと作り直し)

C0(ADR-010 の追記 M3 の C0)は新しい GPU の持ち手、カーソルのタイルを足した。決定 3 の規則(新しい持ち手は作り直しを通して解決する)に当てた結果。決定は変えない。

1. **タイルはシーンに属する**。`CursorTile` は koke-render の `SceneBuffer` の中にあり、`SceneBuffer` は kokewm-core の `OutputScene` の中にある。作り直しは新しいデバイスで出力ごとのシーンを作って `OutputRenderState::rebuild_device` で入れ替えるので、タイルも一緒に替わり、古いデバイスの画像を新しいデバイスの submit に使うことはない(使えば `StaleDevice`)。何も登録しない。
2. **カーソルの部品**: テーマの画像のテクスチャは今までどおり `OverlayCache::forget_images` で忘れて新しいレンダラで import し直す。`CursorIdentity`(要素の id と commit)は GPU の物を持たない。忘れた画像は新しい id になるので、カーソルの commit も進む(作り直しの無効化で次のフレームは全面でもある)。cursor surface の木のテクスチャは Smithay の要素ごとの import(弱い `VkTexture`、patch 8)のまま。
3. **試験**: TTY の L3 `a_rebuild_gives_the_cursor_a_tile_of_the_new_device`(`KC/app/tty/gpu_tests/device_lost.rs`): 組み込みの矢印を見せたセッションで、`gpu.image.compositor` は矢印とそのタイルの 2。ロストと作り直しと新しいデバイスのフレームのフリップの後も 2(古いデバイスの物はない)で、デバイスは 1、validation の誤りなし。

## 追記: M3 の C2(2026-10-10。キャプチャと作り直し、headless の保留のフリップ)

C2(ADR-010 の追記 M3 の C2)はキャプチャの GPU の持ち手を足した。決定 3 の規則(新しい持ち手は作り直しを通して解決する。持ち主の一覧は持たない)に当てた結果と、CP-M3-1a の D3-03 の直し。決定は変えない。

1. **持ち手**: (a) shm の道のセッション専用の画像は `VkRenderer` のキャッシュ(`CaptureImages`。鍵を弱く持つ)にあり、作り直しで古いレンダラと一緒に落ちる(`invalidate_caches` も落とす)。新しいレンダラは次のフレームで作り直し、その画像は何も持たないので、そのフレームは全面を encode する。(b) 出力の次のフレームに預けた求め(描き先の import と画像の写し)は出力の `OutputScene` にあり、作り直しでシーンと一緒に替わる(預けた切符は答えなしで落ち、求めは新しいデバイスのフレームに乗り直す)。(c) 描いて完了を待つフレームの読み戻し(古いデバイスの `HostBuffer`)は app の `CopySink` にあるので、`Runtime::begin_rebuild` の最初に `State::capture_device_lost` がそれを落とし、フレームを `unknown` で失敗させる(決定 7 の「キャプチャのフレームは failed」)。install の後の `GpuDevice::destroy` の前に何も残らない。dmabuf の道の完了は `RenderFence`(デバイスを持たない)で見る。
2. **試験**: kokewm-core の L3 `app::headless::gpu_tests::ten_device_losses_during_a_capture`(描く前と描いた後に交互に 10 回注入。デバイスは 1、`capture.frames` は 0、終了の台帳と validation の検査が通る)、L2 の `a_hundred_losses_during_a_capture_leave_the_census_as_it_was`。
3. **headless の保留のフリップは捨てる**(D3-03。ADR-013 の追記 CP-M3-1a の 3 の延期を終えた。判断の記録 J-375): 決定 6 の「提示部は保留のフリップごと残す」の例外。headless の提示部(`OffscreenPresenter`)は合成の vblank でフリップするので、ロストの前に保留だったフレーム(古いデバイスと一緒に取り消された)が、作り直しの後の最初の vblank で見えているフレームになり、feedback が presented になっていた。作り直しの後(`HeadlessApp::rebuild_after_loss` の `abandon_pending_flips`)、各出力の保留のフレームを捨て(`OffscreenPresenter::abandon_pending`、`SyntheticVblanks::abandon`)、そのフレームの feedback を discarded にし(`State::frame_discarded`)、時計にフリップの終わり(`ClockEvent::FrameDone`)を渡して、新しいデバイスのフレームがその場所を取る。`reset_buffer_ages` とは別の操作(捨てたスロットは swapchain に戻る。年齢は作り直しの無効化がもう 0 にした)。TTY(KMS は取り消しで IN_FENCE が signal したバッファを出す)とネスト(バッファはもうホストにある)は今までどおり残す。L3 `a_frame_pending_at_a_rebuild_is_abandoned_not_flipped`(直しの前は feedback が presented で赤。git の外の `target/m3/wave3b/red/headless-d3-03/`)と L0 `an_abandoned_flip_never_flips`。

## 追記: M3 の C3(2026-10-10。キャプチャのオフスクリーンと作り直し)

C3 は窓とカーソルのキャプチャのオフスクリーン(ADR-010 の追記 M3 の C3 と C4 の 2)を足した。決定 3 の規則に当てた結果。決定は変えない。

1. **持ち手**: オフスクリーン(FP16 のシーン、Smithay のダメージのトラッカー、画像のテクスチャの handle)は app の `Offscreens` にあり、`Runtime` が持つ。`Runtime::begin_rebuild` が `State::capture_device_lost` の直後に全部落とす(古いデバイスの画像は、その後の `discard_deferred` で壊れる)ので、install の後の `GpuDevice::destroy` の前に何も残らない。セッションの鍵は残り、次のフレームが新しいデバイスで新しいオフスクリーンを作って全面を描く(セッションの `seen` を捨てるので、ロストは変化に数える)。作り直しの間(`blocks_rendering`)はオフスクリーンを描かない。
2. **試験**: L3 の `app::headless::gpu_tests::a_device_loss_during_a_toplevel_capture`(デバイスは 1、終了の検査が通る)、L2 の `a_device_loss_fails_the_toplevel_frame_drawn_on_it`。

## 追記: M3 の P5(2026-10-10。スクリーンキャストと作り直し)

P5(ADR-024 決定 13、ADR-010 の追記 M3 の P5)はスクリーンキャストの GPU の持ち手を足した。決定 3 の規則(新しい持ち手は作り直しを通して解決する)に当てた結果。決定は変えない。

1. **持ち手**: キャストの PipeWire のバッファのメモリ(DMA-BUF は GBM の BO から export した fd、memfd)は GPU のデバイスを持たない(`CastAllocator` は render node の GBM で、作り直しで替わらない。`nested::host_allocator_on` と同じ)。dmabuf の描き先の import はレンダラの描き先のキャッシュ、memfd の道のキャストの画像は `CaptureImages` にあり(C2 の追記の 1)、どちらも古いレンダラと一緒に落ちて、新しいレンダラが次のフレームで作り直す。
2. **ロストのとき**(`State::capture_device_lost` → `casts_device_lost`。`begin_rebuild` の最初): キャストの世代(`BufferRing` の世代)を進め、乗っていたフレームと完了を待つフレームを捨てて(queue しない)そのバッファを空きに戻し、輪を空にし、各バッファが見せている点を忘れ(次のフレームは全面を描く)、ストリームに形式を最初から出し直させる(`VideoStream::renegotiate`。消費者が新しいバッファを取るなら、PipeWire が外して足し直す)。消費者が持つバッファは返ってきたときに空きになる。
3. **試験**: L2 `app::screencast::tests::a_hundred_losses_during_a_cast_leave_the_census_as_it_was`(描いて完了の前に 100 回。毎回出し直しを 1 回、捨てたフレームは queue されず、次のフレームは seq の抜けなく queue される。台帳 `screencast.buffers` は 4 のまま、停止で基準線)。本物のデバイスのロストとキャストの組み合わせ(L3、e2e)はまだない(CP-M3-2 で見る)。

## 追記: M4 の G5 の GPU の部分(2026-10-10。レンダラの世代の offscreen の画像と作り直し)

M4 の G5(ADR-005 の追記 M4 の 3、5)はレンダラの世代の GPU の持ち手を足した。決定 3 の規則(新しい持ち手は作り直しを通して解決する)に当てた結果。決定は変えない。

1. **持ち手**: offscreen の画像のプール(借り、返しの途中、空き)と待ちの層の描画は koke-render の `Renderer` が、そのハンドル(`OffscreenImage` の `VkTexture`)の表と待ちの入力のバッファは `VkRenderer` が持つ。外(試験、今後の fx と要素の包み)が持つのはハンドルだけ。
2. **作り直し**: `finish_rebuild` の `VkRenderer::retire` が全部を一緒に落とす。retire は `begin_rebuild` の証明(`discard_deferred`)と `detach_old_timeline` の後なので、待ちの入力のバッファを放してよい(`LostUnproven` では作り直しが install の前に止まり、retire しない)。古いハンドルは新しいレンダラの表で `StaleTexture` に解ける。
3. **試験**: L2(ヘッドレス)`a_layer_and_its_pending_draw_across_a_device_loss_leave_one_device`、L3 `offscreen_images_belong_to_the_renderer_generation`(ADR-005 の追記 M4 の G5 の GPU の部分の 7)。

## 追記: M4 の波 2 の G8(2026-10-10)— 決定 10 の実装

決定 10(試用中の印)は ADR-027 決定 13 と、その追記「M4 の波 2 の G7、G8、N5」の 6–11 で実装した(`app::trial`)。ロストとの関わり: 3 つのバックエンドの `on_device_lost` が、守りが作り直すか諦めるかを決める前に試用中の効果をすべて隔離して印を消す(`State::effects_device_lost`)。本物のロストの既定(`RealLoss::Exit`。決定 11)で終わるときも同じで、次の起動が残った印から隔離するのと同じ結果になる。(2026-12-10 の注、J-12539: 既定は `Rebuild` になったので、カーネルの証明のある本物のロストもふつうはプロセスの中で作り直し、試用中の効果はこの隔離で外れる(注入のロストと同じ)。終わるのは `--debug-exit-on-real-loss` のときと、作り直しが失敗したとき)試用中でない(proven の)効果はロストで隔離しない。予算の見張りの窓もロストで切る。

## 追記: M5a の P0(2026-10-15。表示のフレームの ID と見張り)

m5a-plan 3 の 27、4.9、4.10、ADR-028 決定 2 の実装。決定 8 の見張りの止め方と、作り直しの後の最初のフレームを改める。

1. **見張りはフレームの ID で止まる**(決定 8 の【作り直しの波】の「`timeline_from` より後の点のフリップ」を置き換える)。GPU の仕事のないフレーム(面だけが変わった、見えているフレームをもう一度出す)は点を持たず、点では作り直しの後に queue したかを言えない。作り直しの前に `RebuildHost::queued_frames` が出力ごとの最後に queue したフレームの ID を返し(ロストの記録から作り直しまでは何も描かないので、それがロストの前の最後)、`Recovery::flipped(出力, PresentedFrame)` は、その ID より後で、GPU の仕事のあるフレームのフリップ(ネストはホストが受け取ったとき)でだけ止まる。前に何も queue しなかった出力のフレームはどれも後。GPU の仕事を求めるのは、仕事のないフレームのフリップは新しいデバイスが描けることを示さないため。
2. **作り直しの後の最初のフレームは合成に強いる**: `OutputRenderState::rebuild_device` が提示部に `composite_next` を求め、DRM の提示部は GPU の仕事のあるフレームを queue するまで、描く前ごとにチェーンに合成を求める(KMS が断ったフレームでは払われない)。M5a の前の木では全部のフレームが合成なので振る舞いは変わらず、面を使う D1 以降で効く。
3. **ID は作り直しを越える**: `FrameId` は提示部が数え、提示部は作り直しを越える(決定 6)ので、ID は戻らない(L0 `frame_ids_go_on_through_resume_color_dpms_abandon_and_rebuild`、L2 `the_first_frame_after_a_rebuild_is_composited_and_its_flip_stops_the_watchdog`)。
4. 試験: L0 `recovery::guard`(作り直しの前の ID、GPU の仕事のない後の ID、前に何も queue しなかった出力、2 度目の作り直しが前の ID を忘れる)と `recovery::tests` の B3、L2 の上の試験(2 出力の面だけのフレームの間のロスト、最初のフレームが新しいデバイスの合成、フリップで止まる、modeset が増えない)。判断の記録 J-1437–J-1456(judgment-log 28.1。J-1456 は見直し)。

## 追記: M5a の波 4 の F1(2026-10-16。構成の前の作り直し)

m5a-plan F1(6.2 の組み合わせの L2)が見つけたもの。決定の「作り直しは `after_iteration` の始め」に 1 つの点を足す。

1. **作り直しが保留のまま来た構成は、先に作り直す**: TTY の構成の道(kokectl の出力の変更と電源、`outputs.toml` の読み直し、hotplug の構成が `output_config::configure` を通って来る道。KMS の段のある構成だけが呼ぶ。M5a の波 4 の統合で、X2 の調停の入口 `TtyApp::configure_outputs_with` の頭に置いたので、起動、hotplug、activate の head ごとの道も通る)は、ロストを記録して作り直しが保留の間に呼ばれると、構成の前に `rebuild_after_loss` を走らせ、全 head に `ClockEvent::Damage` を送る(`TtyApp::rebuild_before_configuring`。`after_iteration` の始めの作り直しのうち、作り直しと全 head の描き直しだけ。中身の変化の知らせ(`content_changed`)と `pace_vrr` は呼ばない: 提示部の VRR の状態は作り直しを越えて残り(決定 6)、フリップごとの `pace_vrr` が追うので、違うのは最初のフレームのペースだけ。統合の注)。前は、失った装置のまま構成が進み、新しい mode の head の最初のフレームの描画が「the GPU device was lost」で断られ、戻しも同じ理由で断られて head が消えた(`RollbackFailed`)。m5a-tables 5.3 (5) の「準備の前」(準備は新しいレンダラの formats で、試しの結果に関わらない)の期待どおりにした。
2. **安全な点**: 構成の入口はどの head の描画の道の中でもない(IPC、hotplug、電源の求めの事象と、`after_iteration` の電源の段)。決定の不変条件(古いデバイスの仕事の終わりが示されるまで何も落とさない)は `run_pending` の中で変わらない。ネストのバックエンドは KMS の構成を持たないので変えない。
3. 試験: GPU の TTY の枠の組み合わせ `app::tty::gpu_tests::combinations` の、ロストの点が「準備の前」の組(P01、P12、P15、P27、P30。ロストを入れてすぐ mode を変える)。赤は `target/m5a/wave4/red/F1-configure-after-loss/`(P01 が `RollbackFailed` で落ちた)。判断の記録は judgment-log の波 4 の F1。

## 追記: M5b の E2(2026-10-22。色の物と失敗の段の注入)

m5b-plan E2(4.10 の失敗の段と回数の注入、2.1 の 14)。決定は変えず、4.10 の表の「色の物は作り直しを越えて CPU に残る」を試験で確かめ、確かめで見つけた 2 つの穴を閉じた。

1. **import の確かめが失った装置に当たったときは答えない**: dmabuf の global の import の確かめ(`app::deferred::process_deferred`)が、ロストの最中のレンダラの import の失敗を `failed` で答え、`create_immed` のクライアントを protocol の誤り(`invalid_wl_buffer`)で切っていた。GPU のロストでクライアントが落ちる(4.10 の「クライアントに protocol の誤りが出ない」に反する)。`DmabufImporter::import` は `ImportFailed::{Rejected, DeviceLost}` を返し(レンダラは import の失敗の後に装置が失われていれば `DeviceLost`)、`DeviceLost` の確かめは答えずに積み直し(`State::defer_dmabuf_imports`)、`Runtime::process_deferred` が `DeviceLost` を返してバックエンドがロストを記録する(`gpu_failed`。作り直しが保留の間に同じロストを数え直さないのは `Recovery::lost` のまま)。作り直しの後のループで新しい装置が確かめて答える。L2 `app::deferred::tests::an_import_check_that_meets_a_lost_device_waits_for_the_next_one`(赤は `create_immed failed and produced an invalid wl_buffer`)。 注(2026-12-11、151 章の CP2 の段 D。W8-R1#7): 次の装置が来ずにセッションが終わるとき(作り直さないロスト)、積み直した確かめは終了の `clients_closed` が `failed` で答えて放す(クライアントはもう去っている。ADR-005 の追記「M8 の W8」の 1 の注)。
2. **後の世代の確かめのロストは session の結果で隠さない**: `settled_by_session`(J-2859)は、session が `Timeout` にした組の後の世代の結果を `Timeout` に戻していたので、その組の確かめで装置が失われても新しい世代が開いた。`DeviceLost` と `OutOfMemory` は session の結果に依らずそのままにし、開くのを落とす(`client_check_verdict`)。復旧の確かめの中のロストは `RecoveryError::Create`(諦めて exit 1)で、`FormatsChanged` ではない。L0 `a_loss_or_no_memory_in_a_later_check_is_never_settled_away`。
3. **注入の段**(koke-gpu `testing::inject_loss_at(device, LossStage)`。`mark_lost` と同じ旗を立て、その段の次の Vulkan の呼び出しがロストを返したように振る舞う): `ImportMemory`(dmabuf の import の memory の bind の後。import はロストで失敗し、作ったものを壊す)、`ImportPlaneView(n)`(YCbCr の plane n の view の後。最後の plane なら import は済み、失った装置の物として残る)、`FenceWait`(submit の暗黙の fence の export の後、queue の前。submit はロストで断られ点を持たない)、`FenceAttach`(queue の後の完了の fence の付けの時。submit と fence は立ち、その後に装置がロストを返す)。試験の工場の口 `render_device::fault_next_check`(次の世代の起動の確かめの最初の submit か YCbCr の import でロスト、または YCbCr の組を断る)。
4. 試験: L2(偽の装置)`app::recovery::l2_tests::color`(PQ の窓、NV12 の窓、PQ の全画面の窓で 100 回の作り直し: plan、台帳、identity、クライアントに何も送らない、NV12 を release しない、新しい世代が NV12 を import し直し 3 つを色で描く、台帳が基準に戻る。新しい装置の形式に NV12 がなければ `FormatsChanged`)。L3(TTY と偽の KMS、本物の GPU)`app::tty::gpu_tests::device_lost::color`(HDR10 の DP-2 の PQ の全画面と、PQ、NV12、半精度の窓で 10 回、4.10 の各段で 1 回ずつ、静めの結果 `LostRetired`、`LostUnproven`、確かめのロスト、`FormatsChanged`)、koke-gpu の L3 `device::gpu_tests::loss`(段ごとの後始末)、render_device の L3、e2e `nested_color_device_lost`(全部の段)。判断の記録は judgment-log の波 5 の E2(仮の番号 J-3093 から)。(注 2026-10-22、CP-M5b-5 の L3-2。J-3224–J-3227: トーンマップの道のキャプチャの段は、サーバが待ちのフレームを持った後に、ほかの頭の時計を止めて DP-2 の全面の描き直しの submit を拒む。拒まれたのが DP-2 の submit で注入が使われたこと(koke-gpu `testing::loss_armed`)を確かめ、描かれなかったフレームは新しい装置のフレームに乗り直して 1 回だけトーンマップで描かれる(ADR-010 決定 14)。前の形は要求がサーバに届く前に注入し、段に当たっていなかった)


## 追記: M7 の G4(2026-11-14。利用者のパイプラインとその作りの途中のロスト)

m7-plan 4.7 と 4.10 の表の 1 行目(CX2-5)を作った。決定は変えない。判断は judgment-log の 111.6(J-7254–J-7281、確かめ手 J-7282–J-7291)。

- 利用者のパイプラインの表(koke-render の `UserPipelines`)は `Renderer` の世代の中にあり、`VkRenderer::retire` が落とす。次の世代は空の表で始まり、描きは fallback のまま、初めて使うときに CPU の blob(kokewm-core の `PipelineStore`。世代の外)から worker が作り直す(helper は要らない)。表の Drop は worker を待たない(スレッドは今の作りの後に終わる)。
- 決定 3 の順に足したもの: ロストの印で koke-gpu の作りの門が閉じ(始まっていない作りは取り消し)、走っている作りは終わり、その結果は採られずに旧デバイスへ戻り、旧デバイスのスレッドが旧デバイスを壊す前に `vkDestroyPipeline` する。旧デバイスの Drop は作りと結果を 2 秒まで待ち、過ぎればデバイスを壊さず `gpu.devices` に数えたまま残し、`GpuDevice::destroy` は Err でそのデバイスを返す。install の「旧デバイスが残る」(`RecoveryError::OldDeviceRetained`、終了の 1。install は `destroy` の答えを見る)がその規則になる(確かめ手の直し。judgment-log J-7282)。試験は koke-gpu の `pipeline::build::gpu_tests` と koke-render の `gpu_tests::user_pipelines` の 4 点と期限の越え。

## 追記: M7 の波 G の 2 回目の段 1(2026-11-14。作業者 JOIN。利用者のパイプラインを描きに結ぶ)

決定は変えない。judgment-log 112.1 の J-7296、J-7300。

- 世代のフレームが引く利用者のパイプライン(kokewm-core の `ReadyPipelines`)は、その世代の表の `Pipeline` の写しと各シェーダの binding、N、S を持ち、app が表の変わるたびに作って**その世代の** `VkRenderer::set_user_pipelines` にだけ渡す(app は持たない)。作り直しの `VkRenderer` は引きなしで始まり(全部 fallback)、旧い引きは旧い `VkRenderer` と一緒に落ちるので、旧デバイスの `Pipeline` は作り直しの後に残らない。
- app は blob を CPU で持つ(helper のスレッドの知らせで受けた `Arc`。世代の外)。世代が替われば(デバイスの epoch)、欲しいパイプラインを持った blob から新しい表に求め直す(helper なし)。作りの途中のロスト(`BuildFailed::Lost`)はその鍵を次のループで求め直す。G4 の 4 点のロストの試験は変えない。

## 追記: M7 の G5(2026-11-14。試用中の鍵)

決定 10(試用中の印。ADR-027 決定 13)の単位を、利用者のシェーダに広げた(m7-plan 4.7 の「試用中の印」、CX2-12、J-5408、J-5538)。決定は変えない。判断はjudgment-log 112.3 の J-7339–J-7343(G の 2 回目の段 1、作業者 TRIAL)。

- 鍵は `TrialKey { Builtin(Effect), User([u8; 32]) }`(`app::trial::key`。名から単独で解ける)。組み込みの名は変えないので、M6 までの印と記録はそのまま読める。利用者のシェーダの鍵は宣言した語の SHA-256(4.7 の元の鍵)で、印のファイルと記録の名は `user-<64 の小文字の 16 進>`。
- 起動(`Trials::open`)は宣言を受ける前に全部の印を片付けるので、ロストか終了で残った利用者のシェーダの印もその起動で隔離になり、同じシェーダの宣言は試用されない(WIRE が `QUARANTINED` で答える元は `Trials::quarantined_users`)。`user-` の名で鍵にならないファイルは、読めない印と同じく WARN で消すが、言える鍵がないので何も隔離しない。
- ロスト(`device_lost`)は試用中の利用者のシェーダも組み込みと一緒に隔離する。`kokectl effects reset`(名なし)は利用者の鍵も外す。新しいビルドは試し直す。
- L2: 印と証の間の本物の SIGKILL(試験のバイナリを子として起こして殺す)、次の起動、reset、壊れた名(`app::trial::tests`)。

## 追記: 本物のロストの既定を Rebuild に(2026-12-10。ユーザーの決定)

決定 11 の既定を改める。2026-12-10 の問い「`RealLoss::Rebuild` を既定にするか」に、ユーザーが「はい」と答えた(judgment-log 150 章の J-12539)。

1. **S7 なしで決めた訳**: 決定 11 は、既定を `Rebuild` にするのを S7 の s7-hang(本物のロストを正しく作り直すかの関門)と Z2-R0 に掛けていた(J-050)。2026-11-06 のユーザーの決定 J-5122 で S7 は回さないことになり、その条件は書かれたままでは来ない。ユーザーは S7 なしで既定を `Rebuild` にした。
2. **変わること**: ドライバの報告したロストで、静めた結果が `LostRetired`(最新の submit の sync_file が `LOST_RETIRE_WAIT`(2 秒)の内に signal した)なら、注入のロストと同じく作り直してセッションを続ける(INFO `gpu recovered … outcome=lost-retired`)。KMS の鎖、クライアント、窓は残る。hang の間(Intel Arc(i915)での観測では 7.5 秒以上。GPU とドライバで変わる)画面が止まるのは防げない。
3. **今までどおり終了コード 1 のもの**: `LostUnproven`(保持を何も落とさない)、`Create`(wedge した GT は文脈の作成を断る)、`FormatsChanged`、`Scene`、`OldDeviceRetained`、守りの 60 秒に 3 回(`gpu lost too often`)、作り直しから 10 秒の内に新しいデバイスのフリップがないとき(決定 8。`gpu recovery gave up`)。
4. **旗**: 旗のないセッションは `RealLoss::default()`(`Rebuild`)。新しい旗 `--debug-exit-on-real-loss` が前の既定 `Exit` を選ぶ(151 章の CP2 から、検出したロストは静めた結果が `Idle` でも終える。決定 11 の注。セッションの旗で、`--tty-check` には付かない。慎重に手で走らせるときの戻り道)。`--debug-rebuild-real-loss` は残し、いつも `Rebuild` を選ぶ(tty-run.sh の s7-hang の実行が渡す)。2 つを一緒に渡すと使い方の誤り(`--debug-rebuild-real-loss does not apply with --debug-exit-on-real-loss`)。設定の鍵は足さない: 起動役 `kokewm-session` が kokewm の引数を固定で組むので、普段のセッションに `Exit` を選ぶ口はなく、戻す道は `scripts/install-session.sh --rollback`(前の版へ)。
5. **残る穴(開いている)**: `LostRetired` の証明はカーネルの段では成り立つ(上の「Z2-R0 の読み」)が、条件のうち 2 つ(VkQueue の仕事が 1 つの i915 文脈に乗ること、書き出した SYNC_FD がその submit の最後の request の fence であること)は ANV(mesa)の側で、読んでいない。外れたときは、古い文脈がまだ読むバッファを、書いてよいとクライアントに返しうる(推論。一時的な画面の崩れと見込む)。Z2-R0 は 6.17.9 の源で読んだもので、今のカーネルでは読み直していない。この穴は、今は既定の下にある。もう 1 つの前提(151 章の J-12616): `VK_ERROR_DEVICE_LOST` を返した `vkQueueSubmit2` は何も積んでいない(決定 11)。これも mesa の側で読んでおらず、外れたときの類は同じ。起きたかは `gpu recovered` の `submit_failed=true` で分かる。
6. **代価**: 試用中の効果(利用者のシェーダを含む)は、作り直すロストでもプロセスの中で隔離される(決定 10、上の追記「M4 の波 2 の G8」、ADR-027 決定 13 の 9)。proven の効果とシェーダは隔離しないので、proven のシェーダがまた GPU を hang させると、そのたびに(Intel Arc(i915)での観測では 7.5 秒以上)止まって作り直し、60 秒に 3 回目のロストでセッションが終わる。
7. **試験**: L0 `recovery::tests` の `a_retired_driver_loss_is_rebuilt_under_the_default_policy`(既定の方針で `LostRetired` を作り直す)と `a_driver_loss_gives_up_when_exit_is_selected`(`Exit` で `RealLossNotRebuilt`)、151 章の CP2 の `a_detected_loss_of_an_idle_device_gives_up_when_exit_is_selected`、`an_idle_device_is_rebuilt_after_an_injected_loss_or_by_default`、`a_failed_submission_is_logged_and_changes_nothing`、`the_recovered_line_tells_the_cause_from_the_outcome`、koke-gpu の `device::quiesce` の 2 つ、L3 の `a_loss_injected_at_a_submission_is_no_failed_submission`(ビルドだけ)、`cli` の `the_debug_flags_select_the_debug_limits_and_the_real_loss_policy`、`the_real_loss_flags_contradict`、`tty_check_refuses_what_only_a_session_uses`。L3 の B17(`KC/app/tty/gpu_tests/device_lost.rs`)は `a_driver_reported_loss_is_rebuilt_under_the_default_policy`(旗なし)と `a_driver_reported_loss_exits_1_when_exit_is_selected`(`--debug-exit-on-real-loss`)に改めた。GPU の試験は、GPU の止めの間はビルドだけで、まだ走らせていない。
8. コード: `KC/app/recovery.rs`(`RealLoss` の `#[default]`)、`KC/app/cli.rs`(`--debug-exit-on-real-loss`、旗の選び)。

## 参照

- [M3 実装計画](../design/m3-plan.md)(3 の 5–7、4.1、4.2、5 章の Z2 と Z12、6 章、7.1 の s7a-lost、8 章、14 章の F1・F4・F7・A9・R7)
- [設計書 §9 デバイスロスト、§3.2 Vulkan レンダラ](../design/architecture-proposal.md)
- ADR-005(資源の数え方。`gpu.devices` の追記)、ADR-011(ダメージ履歴。全出力の無効化の追記)、ADR-014(GPU 資源の所有と unsafe の境界。世代と `mark_lost` の追記)、ADR-003(レンダラ境界)、ADR-019(フレームの時計。pause と resume)
- 計画: `target/m3-0/z2-rebuild/plan.md`(作り直しの波。Codex の見直しの triage は同じ所の `triage.md`。Z2-R0 の i915 の読みは `r0-i915.md`)
- コード(作り直しの波の B の第 3 部): `KC/vk_smithay/renderer.rs`(`VkRenderer::retire`)、`KC/app/runtime.rs`(`finish_rebuild`)、`KC/app/mod.rs`(試験の `State::renderer_contexts_per_surface`)、`KC/app/recovery/l2_tests.rs`(B9、B10)、`KC/app/tty/gpu_tests/device_lost.rs`(B12)、`KC/app/nested/gpu_tests.rs`(B16)。Smithay の patch 8 は `third_party/smithay/README.md` と ADR-002
- コード(作り直しの波の B の第 2 部): `KC/app/render_device.rs`(`VkRenderDeviceFactory`)、`KC/app/rebuild_host.rs`(`OutputsRebuild`)、`KC/app/runtime.rs`(`begin_rebuild`、`detach_old_timeline`、`keeps_formats`、`finish_rebuild`、`discard_lost_work`)、`KC/app/tty.rs` と `KC/app/nested.rs`(`on_device_lost`、`rebuild_after_loss`、`on_recovery_timer`、`render` の止め、最初のフリップ)、`KC/app/tty/power.rs`(`flips_can_come`)、`KC/app/recovery.rs`(`LOST_RETIRE_WAIT`、ログの行)、`KC/app/tty/gpu_tests/device_lost.rs`、`KC/app/nested/gpu_tests.rs`(B16)
- コード(作り直しの波の B の第 1 部): `KC/app/recovery.rs`(`Recovery`、`RecoveryPolicy`、`RealLoss`、`Rebuilt`)、`KC/app/recovery/rebuild.rs`(順、判断、`RebuildHost`、`RenderDeviceFactory`、`LostGpu`、`QuiesceOutcome`、`RecoveryError`、`replace_scenes`)、`KC/app/recovery/guard.rs`(`RecoveryGuard`、`RecoveryLimits`、`GpuHealth`)、`KC/app/completion.rs`(`detach_old_timeline`、`replace_timeline`)、`KC/app/in_flight.rs`(`drop_all_holds`)、`KC/output/render_state.rs`(`rebuild_device`、`DeviceRebuilt`)、`KC/elements/overlay.rs`(`forget_images`)、`KC/app/cli.rs`(`--debug-rebuild-real-loss`、限度)、`KC/testkit/fake_gpu.rs`、`KC/testkit/recording.rs`(`on_gpu`、`lose_at_finish`)
- コード(Z2 の最初の波): `KG/device.rs`(`DeviceEpoch`、`epoch`、`mark_lost`、`discard_deferred`、`timeline_from`、`gpu.devices`)、`KG/error.rs`(`GpuError::StaleDevice`)、`KG/submit.rs`(`cross_device`)、`KC/app/recovery.rs`(`RecoveryGuard`、`GpuHealth`、`RecoveryStep`、`LostCause`)、`KC/app/cli.rs`(`--debug-allow-gpu-lost`)、`KC/app/ipc/answer.rs`(`debug gpu-lost`)、`crates/koke-ipc/src/request.rs`(`DebugGpuLost`)
