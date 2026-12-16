# ADR-015: 外部 dmabuf との同期

- ステータス: 承認済み(2026-10-08、M2 の完了で照合)。M1a の追記(CP2、段階 3、段階 4、段階 5)、M2 の追記、M2 の Codex の見直しの追記を含む。M3-0 の Z1 の追記(2026-10-09。B2-02 の直しと、R-01 の条件の終わり)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。CP-M3-1b の直しの E1 の追記(2026-10-10。`import_awaited_target`、`pending_users`、`Submission::writes_alias`)あり
  - M1a 実装計画の第 4 版に基づく。M1a の完了の照合は M2 の完了(2026-10-08)で一緒に行った(追記)。

## 背景

- kokeWM は、他のプロセスや装置と dmabuf を共有する。
  - 自分が書いて渡すもの: TTY のスキャンアウトバッファ(KMS が読む)、ネストでホストに渡すバッファ(ホストの GL / Vulkan が読む)。
  - 他が書いて kokeWM が読むもの: クライアントの dmabuf。
- M1a では、相手との同期は implicit sync(dma-buf の fence)だけにする。ホストの `wp_linux_drm_syncobj` と、kokeWM 自身の drm-syncobj は M2(ADR-013)。
  - `DMA_BUF_IOCTL_EXPORT_SYNC_FILE`(`_IOWR('b', 2)`)と `IMPORT_SYNC_FILE`(`_IOW('b', 3)`)を使う(`/usr/include/linux/dma-buf.h:119-181`)。
  - ホストの GL は、`wl_buffer.release` の後も読んでいることがある。描き直す前に既存の読み手の fence を待たなければならない(設計書 §3.2 の (b'))。
- Vulkan では、外部の画像は `VK_QUEUE_FAMILY_FOREIGN_EXT` との所有権の移動(取得と解放)で受け渡す【事実: `target/scratch-spec/sync.adoc`】。
  - 取得と解放は、定まったパイプラインの段で起きない。これを待つ stage、またはこの後に signal する stage として正しいのは ALL_COMMANDS だけである(`sync.adoc:8201-8213` の NOTE)。maintenance8 の `..._OWNERSHIP_TRANSFER_USE_ALL_STAGES_BIT_KHR` は M1a では使わない。
  - 取得のレイアウト遷移は、解放の後、取得の前に起きる(`:8229-8230`)。CCS では aux の状態を書き換えうる。
  - 取得バリアの `srcStageMask` / `srcAccessMask` と、解放バリアの `dstStageMask` / `dstAccessMask` は、仕様が無視する(`:8182-8189`、`:8130-8138`)。
  - ANV は、FOREIGN への解放の中で CCS の partial / full resolve を行う(`target/scratch-review-vulkan/genX_cmd_buffer.c` の `transition_color_buffer`)。
- SYNC_FD のエクスポートには制約がある。
  - コピー転送の handle へのエクスポートは、元の semaphore に対して wait 操作と同じ副作用を持つ(Vulkan-Docs `chapters/synchronization.adoc`)。
  - エクスポートには、submit 済みの signal 操作が要る(`VUID-VkSemaphoreGetFdInfoKHR-handleType-03254`)。
  - signal する binary semaphore は unsignaled でなければならない(`VUID-vkQueueSubmit2-semaphore-03868`)。
- Smithay の側の事実【事実】。
  - `Fence` は `Debug + Send + Sync + Downcast` を要求する(`SU/src/backend/renderer/sync/mod.rs:24`)。
  - fence をエクスポートできないと `RenderFrameResult::needs_sync()` が true になり、呼び出し側が待たなければならない(`SU/src/backend/drm/compositor/frame_result.rs:59-66`)。
  - Smithay は、`Buffer` の最後の複製が drop された時点で wl_buffer を release し、GPU の完了を待たない(`SU/src/backend/renderer/utils/wayland.rs:68-80`)。
  - クライアントの dmabuf の implicit sync は自動では行われない。Smithay は `Dmabuf::generate_blocker()` を提供するだけである(`SU/src/backend/allocator/dmabuf.rs:272`)。
- validation layer の同期検証は、FOREIGN の共有と、ホスト(CPU)のアクセスを見ない(ADR-014)。
- 出典のスパイク
  - S1(`docs/research/evidence/vkcore-spike/`): 別の VkInstance / VkDevice の独立した読み手が、4 修飾子 × 2 形式 × 2 種類の GBM の確保フラグの 16 の描画先で、不一致 0 で読み戻した。読み手の重い読みの fence を待ってから描き直すこと、別のデバイスが fast clear した RC_CCS / RC_CCS_CC のクライアントバッファのサンプルも確かめた。負の対照(待たずに描く)では、読み手が 2 フレーム目の画素を見た。
  - S2(`docs/research/evidence/nested-spike/`): attach の時点で描画の fence が未完了だった commit が 3856 / 3856。描画は本当に非同期で、ホストには kokeWM の fence が見える。再利用の前の `EXPORT_SYNC_FILE(WRITE)` の待ちは、時刻の検査で確かめた(待ちを外しても grim は一致したので、grim だけでは区別できない)。

## 決定

1. **外部の描画先(`Target::Foreign`)は、描く前に既存の fence を待ち、描いた後に自分の fence を付ける。**
   - load の種類に関わらず、描く前に `EXPORT_SYNC_FILE(WRITE)` の sync_file を取り、まだ完了していなければ、その submit の wait semaphore にする(TEMPORARY で import した SYNC_FD の semaphore。`VUID-VkImportSemaphoreFdInfoKHR-handleType-07307`)。
   - DRM のスキャンアウトバッファでは、この fence は通常すでに完了しているので、コストは ioctl 1 回と poll 1 回で済む。
   - 描いた後は、その submit の sync_file を `IMPORT_SYNC_FILE(WRITE)` で付ける。
2. **FOREIGN との取得と解放のまわりの semaphore の wait と signal は、すべて ALL_COMMANDS にする。**
   - wait: 取得のレイアウト遷移が、wait の後に起きる。
   - signal: timeline の N と、エクスポート用の binary semaphore の signal を、どちらも ALL_COMMANDS にする。これで FOREIGN への解放と、ANV がその中で行う CCS の resolve が、ホストや KMS が待つ fence の内側に入る。
   - COLOR_ATTACHMENT_OUTPUT のような狭い stage にすると、解放と resolve が fence の外に出て、ホストや KMS が resolve の前に読みうる。
3. **取得と解放のバリア**
   - FOREIGN からの取得バリアの src の stage と access、FOREIGN への解放バリアの dst の stage と access は、仕様が無視するので NONE にする。
   - `Load::Preserve` のときは oldLayout `GENERAL` で取得する。`Discard` / `Clear` のときは `UNDEFINED` で取得する。`UNDEFINED` は中身を捨てるので、buffer age による部分描画では使ってはならない。
   - `submit()` は `vkQueueSubmit2` の前に、コマンドバッファの最後に、触れた外部画像をすべて FOREIGN(`GENERAL`)に返す解放バリアを記録する。
4. **同期検証が見ない規則は、純粋なテストで固定する。**
   - `submit_plan`: `submit_waits_use_all_commands`、`submit_signals_use_all_commands`。
   - `barrier`: `acquire_foreign_src_masks_are_none`、`preserve_acquires_from_general_discard_from_undefined`、`release_returns_to_foreign_general`。
   - 実際の受け渡しは、独立した読み手(`SecondDevice`)による読み戻しと、ネストの e2e の grim で確かめる。
5. **sync_file のエクスポートは、1 回の signal につき 1 回だけにする。**
   - 1 回の submit ごとに、timeline semaphore の値を進め、スロットのエクスポート可能な binary semaphore を signal し、submit の後にそこから sync_file を 1 回だけエクスポートする(`RenderFence`)。使う側には、その sync_file の dup を渡す。
   - エクスポートに失敗したら、スロットの binary semaphore は signal されたまま待つ者がいない状態になる。そのまま再利用すると `VUID-vkQueueSubmit2-semaphore-03868` に反するので、その semaphore をスロットの点で retire し、スロットには新しい semaphore を作る。
   - `GpuError::DeviceLost` の後は、捨てた、または失敗した `Submission` のスロット(コマンドバッファと binary semaphore)をリセットも再利用もせず、retire して `vkDeviceWaitIdle` の後にデバイスと一緒に破棄する(ADR-014 決定 5)。
   - エクスポートの失敗(`SubmitError::FenceExport`)と、描画先への `IMPORT_SYNC_FILE(WRITE)` の失敗(`SubmitError::FenceAttach`)では、作業はキューに入っているが、そのフレームは提示しない。app は描画状態を無効化し、次のフレームで回復する(ADR-011 の追記)。
6. **import は単一の BO の dmabuf だけにする。**
   - 全プレーンの fd を fstat し、(st_dev, st_ino) が同じでなければ `ImportError::PlaneLayout` にする。RC_CCS_CC のプレーン 1 を別の BO で送るクライアントを、DISJOINT なしの未定義動作から守る。
   - `VK_IMAGE_CREATE_DISJOINT_BIT` は使わない。M1a の形式には要らず、ANV は aux 付きの修飾子に DISJOINT を広告しない。
   - sync の ioctl は 1 回の import につき、その BO の fd に 1 回で、sync_file をマージしない(`SYNC_IOC_MERGE` は使わない)。
   - 複数の BO は、要るクライアントが現れたら足す。そのときは wlroots の DISJOINT の検査(`render/vulkan/texture.c:551-556`)と、inode ごとの wait semaphore(`renderer.c:1003-1011`)を移す。
7. **サンプルした外部の dmabuf には、submit の後に `IMPORT_SYNC_FILE(READ)` で fence を付ける。** 失敗しても警告のログだけにする。クライアントのバッファは、そのフレームの点が完了するまで保持するので(決定 10)、害がない。
8. **ホストへの読み戻し(`copy_to_host`)は、ホストへの可視性を明示する。**
   - copy の後に TRANSFER_WRITE → HOST / HOST_READ のバッファのバリアを記録する。semaphore や fence だけでは、デバイスの書き込みはホストに見えない。
   - 読み戻しのバッファは GpuToCpu のメモリ(HOST_CACHED を優先)から確保する。`bytes()` は fence の完了前は None を返し、メモリが非コヒーレントなら invalidate してから返す。
   - 同期検証はホストのアクセスを見ず、このマシンのメモリはコヒーレントでありうるので、欠けてもテストで見つからないことがある。規則はコードレビューで確かめる。
9. **クライアントの dmabuf は、pre-commit の blocker で書き込みの完了を待つ。**
   - `new_surface` で pre-commit hook を付け、保留中のバッファが dmabuf なら `generate_blocker(Interest::READ)` を呼ぶ。blocker を足し、readiness の源を calloop に登録する(`process_deferred`)。準備ができたら `blocker_cleared` を呼ぶ(anvil と同じ方式)。
   - drm-syncobj の acquire の blocker は M2。
10. **クライアントのバッファは、そのフレームの点が完了するまで保持する。**
    - 提示に成功したフレームの `client_buffers` を、`Retirement<Vec<Buffer>>` に `defer(point, ..)` する。点はそのフレームの fence から直接取る(`PresentRenderer::completion_point`)。「提示の直後の `last_submitted`」という暗黙の順序には頼らない。
    - GPU の完了(sync_file の readable)とアイドルタイマで `take_completed(gpu.completed())` を取り出して drop する。
11. **Smithay の `Fence` の契約**(`VkFence`)
    - 点と、一度だけエクスポートした sync_file(`Option<Arc<SyncFile>>`)だけを持ち、`Rc` もデバイスも持たない。したがって `Send + Sync`。
    - `is_exportable()` は常に true。`export()` は dup を返し、既に完了していれば None を返す(ドライバが -1 を返した場合。DrmCompositor の IN_FENCE_FD は -1 になり、正しい)。
    - `is_signaled()` は poll。`wait()` も poll で、テストとメインスレッド以外だけで使う。
    - `Frame::finish` は、`SyncPoint::signaled()` を返さない。返すと needs_sync が true になる。
    - `Renderer::wait` と `Frame::wait` は、エクスポートした fd を次の submit の wait semaphore に積む。CPU では待たない。エクスポートできなければ `NonExportableSync` を返す。
    - それでも needs_sync になったら、提示の失敗(`PresentError::NonExportableRenderFence`)として扱い、`reset_buffer_ages` する(設計書 §3.2 の (a))。
12. **CPU は待たない。** commit とページフリップは submit の直後に行い、ホストは implicit fence を、KMS は IN_FENCE を待つ。

## 検討した代替案

- **CPU で fence を待ってから commit する**: メインスレッドで待たないという原則(ADR-003 決定 4)に反する。
- **semaphore の stage を COLOR_ATTACHMENT_OUTPUT などに狭める**: 取得のレイアウト遷移、FOREIGN への解放と CCS の resolve が、fence の外に出る。
- **取得バリアの src のマスクに stage と access を入れる**: 仕様が無視するので意味がない。依存の鎖は semaphore の wait と signal の stage で作る。第 3 版で「スパイクの NONE は欠陥」としたのは誤りだった。
- **いつも `UNDEFINED` で取得する**: 中身が捨てられ、部分描画で外側が失われる。
- **複数の BO と DISJOINT、sync_file のマージ**: M1a の形式には要らず、ANV は aux 付きの修飾子に DISJOINT を広告しない。要るクライアントが現れたら足す。
- **使う側ごとに sync_file をエクスポートする**: 1 回目のエクスポートが wait と同じ副作用を持ち、payload を unsignaled にする。そのため 2 回目のエクスポートには保留中の signal 操作がなく、`VUID-VkSemaphoreGetFdInfoKHR-handleType-03254` に反する。
- **`finish` で `SyncPoint::signaled()` を返す**: needs_sync で、全フレームが提示に失敗する。
- **送信の失敗を注入する GPU なしのテスト**: 採らず、規則をこの ADR に書くだけにした(計画の第 4 版)。

## 結果

- 良い点
  - ホスト、KMS、別のデバイスの読み手が、kokeWM の描画の完了を待ってから読む。kokeWM は、読み手が読み終わるまで描き直さない。CPU は待たない。
  - 規則が純粋な関数(`submit_plan`、`barrier`)に集まり、GPU なしで固定できる。
- 悪い点・影響
  - 同期検証が FOREIGN を見ないので、「validation 0 件」は必要条件にすぎない。正しさは、独立した読み手、負の対照、grim と時刻の検査に頼る。
  - 独立した読み手も同じ ANV なので、確かめられるのは FOREIGN の受け渡しと同期までである。他のドライバの CCS の読みは、S2(ホストの iris GL、gles2 の e2e)と S3a(表示エンジン)で確かめる。
  - 外部の描画先ごとに、フレームごとに ioctl と poll のコストがかかる。
  - fence のエクスポートや付与に失敗したフレームは提示されない。
- この ADR の範囲外
  - drm-syncobj(ホストとの explicit sync、クライアントの acquire / release)は M2。キャプチャの読み手の fence を待つ処理は M3 で、この ADR の決定 1 を使う。

## 追記: M1a CP2(2026-09-29)

M1a 段階 2 の統合(m1a-plan.md 第 6 版の GPU-5)で決定 6 を補う点。草案で、CP5 で確定する。

1. **1 つの BO の複数の import(別名)。** Smithay は wl_buffer ごとに import するので、1 つの BO から作った複数の wl_buffer は、koke-gpu では別々の import(別々の VkImage と VkDeviceMemory)になる。
   - 読むだけの import は、1 つの submit に複数あってよい。それぞれが自分の画像として FOREIGN から取得し、FOREIGN へ解放する。
   - ある submit で書いた BO は、その submit の中では 1 つの import からだけ使う。別の import から読むか書くと(順序はどちらでも)`ContractError::AliasedImport`。
   - BO の最後の使用(`last_use`)は、その BO の全 import が共有する(自分の timeline の待ち。GPU-3)。画像のレイアウトは import ごとに持つ。
2. **未確認(M-ALIAS)。** 読むだけの別名は、同じバリアの束の中で同じ BO の取得と解放を import ごとに行う。Vulkan のメモリモデルではレイアウトの遷移は読み書きに数えられるが、import ごとに別の VkDeviceMemory なので validation は何も言わない。確かめたのは LINEAR の ARGB8888 の BO だけで、CCS の修飾子(RC_CCS、RC_CCS_CC)では試していない。ANV は FOREIGN との受け渡しで CCS の resolve を行いうる(背景)ので、別名の取得と解放が aux の状態を書き換える恐れがある。CCS の修飾子を方針で有効にする前に、読むだけの別名を独立した読み手で確かめ直す。段階 5 で確かめた(下の「追記: M1a 段階 5」の 1)。

## 追記: M1a 段階 3(2026-09-30)

M1a 段階 3 の e2e で、gles2(Mesa iris)の headless sway のホストだけ、ときどき画面全体が黒いままになった。調査の結果(`docs/research/evidence/gles2-black-flake/README.md`)、決定は変えない。

- 再現できた範囲では、この決定の implicit sync は守られていた。commit の時点で dma-resv に未完了の WRITE の fence があり、kokewm 自身の描画を 100 ms 以上遅らせても、gles2 と Vulkan の両方のホストは待った。`IMPORT_SYNC_FILE(WRITE)` を外すと両方のホストで失敗した(この付与が要ることの実ホストでの証拠)。
- 黒い合成の大半は、kokeWM の fence が完了した後に起きた。「commit を fence の完了まで遅らせる」は、この異常への対策にならない見込みで、採らない。
- 観測できていなかった経路(`export_semaphore` が fd < 0 を返して `attach` が何もしない。semaphore が完了済みのときだけ)を debug のログに出す。commit のたびの fence と dma-resv の状態を trace のログに出す(m1a-plan.md「段階 3 の gles2 の黒い画面」)。

## 追記: M1a 段階 4(2026-10-01)

M1a 段階 4(TTY、m1a-plan.md 第 8 版)で、KMS の IN_FENCE について決めたこと。決定 11 と 12 を TTY の提示部(`output::drm::DrmPresenter`)に合わせて具体化する。CP5 で実装と照らして確定する。

1. **queue の前に、フレームの fence を 3 つに分ける**(`InFence::at_queue`)。
   - `Signaled`: 既に完了している。または export が None を返し、見直すと完了している。IN_FENCE_FD は完了した sync_file か -1 になる。
   - `Pending`: 未完了で、export が fd を返した。その fd はすぐ閉じる。Smithay が commit の時点でもう一度 export し、IN_FENCE_FD にする(`SU/src/backend/drm/compositor/mod.rs:773-775`)。
   - `Implicit`: 未完了なのに export が None を返した。IN_FENCE_FD は -1 になる。
   - 分類は stats の `in_fence` に書く。
2. **`VkFence::export` の None は 2 通りある。** submit の時点で完了していた(sync_file がない)ときと、sync_file の dup に失敗した(`EMFILE` など。koke-gpu が WARN を出す)ときである。決定 11 の「既に完了していれば None」は、後者を含まない。dup の失敗はフレームの完了の後にも起きうるが、`InFence::at_queue` が export を試すのは未完了のフレームだけである。
3. **`Implicit` のフレームも queue する。** queue が成功した後にだけ、WARN「IN_FENCE_FD is -1; the display waits for the frame's implicit write fence」を出す。
   - 守りは暗黙の WRITE fence である。未完了の fence を持つフレームでは、koke-gpu がスキャンアウトの BO に必ず `IMPORT_SYNC_FILE(WRITE)` で fence を付ける。付けられなければ `SubmitError::FenceAttach` で、そのフレームは提示されない(決定 5)。
   - IN_FENCE のないプレーンでは、i915 は `drm_gem_plane_helper_prepare_fb` で BO の dma-resv の WRITE の fence を待つ。カーネルのソースで確かめた(m1a-plan.md 段階 4 の 1.3)。このカーネルでの実測はない。
   - 分類の後、Smithay が commit で export するときに dup が失敗した場合も、同じ fence が守る。
   - CP2 で決めた「queue しない、または描画のエラーにする」から改めた。
4. **needs_sync で fence が未完了なら、KMS はその fence を受け付けない。** 提示部は ERROR「needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD」を出し、バッファの age を忘れ、`PresentError::NonExportableRenderFence` を返す。KMS の恒久の性質なので再試行せず、app は終了コード 4 で終わる(決定 11 の最後の項目の TTY での扱い)。
   - needs_sync でも fence が完了していれば、queue する。決定 11 の最後の項目(needs_sync なら提示の失敗)を、TTY では fence が未完了のときだけに狭める(m1a-plan.md 段階 4 の 1.4)。
   - GPU の点のないフレーム(`completion_point` が None)は、描画のエラー(`PresentError::Render`)にする。描画状態が無効化され、次のフレームは全面になる(ADR-011 の追記 CP2 の 1)。
     - 注(2026-10-15、M5a の P0。ADR-028 決定 2): 誤りにするのはレンダラが描いたフレーム(`DrawnFrame::rendered`)だけになった。GPU の仕事のないフレーム(面だけ、見えているフレームをもう一度)は点なしで queue し、client buffer を持たない(GPU が読まない)。
5. **`DrmPresenter` の `Fencing` が `Supported` になるのは、needs_sync でないフレームを queue したときだけである。** 4 のフレームで `Unsupported` になる。needs_sync で、fence が完了していたので queue したフレームは、`Fencing` を変えない。`DrmPresenter::fencing()` は本番では読まれない(試験だけが読む)。起動時の INFO「fencing supported=」は別のもので、Smithay の条件(atomic、DRM_CAP_SYNCOBJ、CRTC の primary プレーンの `IN_FENCE_FD`)を `KmsDevice::fencing_supported` が読む。
6. **不変条件: M1a で kokeWM のレンダラに届く `VkFence` は、1 つの `GpuDevice` のものだけである。** DRM の経路は Vulkan の装置を足さない(card1 の GBM は Vulkan の装置ではない)。`fence_to_wait` はこれに頼り、`VkFence` を待たない(1 つのキューで、後の submit との順序が決まっている)。
   - fence にデバイスの ID を持たせること(M-FENCE-DEVICE。`RenderFence` と `VkFence` にデバイスの ID を通し、`fence_to_wait` で比べる)は M2 で行う(ユーザーの決定、2026-09-30)。
7. **modeset の commit はブロックする(決定 12 の例外)。** 最初のフレームと、resume の後の最初のフレームの commit は、Smithay が NONBLOCK なしで行う(`SU/src/backend/drm/surface/atomic.rs:826-845`)。
   - i915 は、NONBLOCK のない commit では `intel_atomic_commit_tail` をその場で呼び、その中で IN_FENCE を待つ(カーネルのソースで確かめた)。
   - そのため、これらのフレームでは、メインスレッドが GPU の完了と modeset を待つ。S3a では、最初の modeset の ioctl はフリップの約 18 ms 後に戻った。
8. **S3a(2026-09-30。`docs/research/evidence/tty-s3a/`)**
   - 6 回とも `fencing supported=true`。
   - 5 つの実行の stats の 7170 行で、IN_FENCE は pending 7169、signaled 1、implicit 0。needs_sync の ERROR は 0。フリップのある全行で `gpu_done=1`。
   - i915 が実際に fence を待ったかは、GPU の時間が 1 refresh を超えるフレームがないと見えない。M1b の遅延のスイッチで確かめる。
   - 表示エンジンは、ANV の書いた 4_TILED、RC_CCS、RC_CCS_CC を崩れなく読んだ(目視)。「結果」の「S3a(表示エンジン)で確かめる」の答えである。

## 追記: M1a 段階 5(2026-10-01)

M1a 段階 5(m1a-plan.md 第 9 版の L6。決めること 4 で (a))で、CP2 の追記の 2(未確認の M-ALIAS)を確かめた。この追記が CP2 の追記の 2 に代わる。CP5 で実装と照らして確定する。

1. **fast clear した RC_CCS と RC_CCS_CC の BO でも、読むだけの別名は 1 つの submit で正しく読めた(M-ALIAS)。**
   - テスト: koke-gpu の crate 内の GPU テスト `device::gpu_tests::alias_ccs::read_only_aliases_of_a_fast_cleared_ccs_bo_share_a_submission`。
   - 手順:
     - 別のデバイス(`SecondDevice::produce_fast_cleared`)がクライアントとして、64x64 の ARGB8888 の BO を全面の clear(CCS の修飾子では fast clear)で塗り、不透明の矩形を描いて FOREIGN に解放し、`IMPORT_SYNC_FILE(WRITE)` で fence を付ける。
     - RC_CCS(`0x0100_0000_0000_000a`)と RC_CCS_CC(`0x0100_0000_0000_000c`)のそれぞれで、その BO を `ForeignUsage::Sampled` で 2 回 import する。2 つの import が BO の状態を 1 つ共有することも確かめる。
     - 2 つの import を 1 つの submit の同じパスの入力にし、それぞれが LINEAR の描画先の左右の半分を 1:1(`Filter::Nearest`)で描く。これを 2 回の submit で行う(書き手の fence を待つのは 1 回目だけ)。
   - 結果: 毎回、独立した読み手(`SecondDevice::read_back`)が読んだ描画先の全画素が、クライアントの描いたものと一致した。import を捨てた後に BO そのものを読み戻しても、全画素が元のままだった。両方のデバイスの validation(CoreAndSync)は 0 件。
   - 確かめた範囲:
     - RC_CCS は clear color を持たないので、書き手が FOREIGN に解放するときに fast clear のブロックは resolve される(ANV は外部の aux の状態を修飾子の既定から決める。`docs/research/evidence/vkcore-spike/README.md` の「Limits」)。RC_CCS の別名が受け取るのは、fast clear のブロックのない圧縮の BO である。
     - RC_CCS_CC は、fast clear のブロックを clear color のプレーンと共に保ったまま渡る(プレーンが色を持つことは S1 で確かめた)。
     - テストが見るのは画素と BO の中身で、aux の状態そのもの(と clear color のプレーン)は観測しない。CP2 の追記の 2 の恐れ(別名の取得と解放が aux の状態を書き換える)には、「読んだ画素にも、後で読んだ BO にも表れない」までを答える。
     - 独立した読み手も同じ ANV である(「結果」の悪い点)。他のドライバの CCS の読みは、この確かめに含まれない。
   - 環境: Intel Arc A770(DG2)、Mesa 26.2.3(ANV)、Vulkan loader と validation layer 1.4.357、Linux 7.2.2。
   - CP2 の追記の 1 の規則は変わらない。ある submit で書いた BO を、その submit の中で別の import から使うと `ContractError::AliasedImport`。確かめたのは読むだけの別名である。

## 追記: M2(2026-10-08)

M2 の実装(ブランチ `m2`、1b4fe94)と照らして書いた。m2-plan.md 3 の 33、列 F の F4、15.6、15.7、15.9、15.10 と 10 章の「drm-syncobj、M-FENCE-DEVICE」を扱う。上の「この ADR の範囲外」のうち、クライアントの drm-syncobj(acquire と release)をここで受ける。ホストとの explicit sync は、M2 でも入れていない(ネストは implicit sync のまま。m2-plan 3 の 41)。ステータスは変えない(m2-plan の P1。M1a の追記と一緒に後で確定する)。

1. **linux-drm-syncobj-v1 の global は、待てる装置があるときだけ出す**(`app::explicit_sync`)。
   - レンダラの render node を、クライアントのタイムラインを import する装置として開く(Smithay の `DrmDeviceFd`。render node はマスターを断るので、WARN「Unable to become drm master」が 1 回出る)。
   - その装置が `supports_syncobj_eventfd`(タイムラインの点をループで待てる)を通るときだけ、`wp_linux_drm_syncobj_manager_v1` を出す。TTY でもネストでも同じ。通らない装置では global を出さず、クライアントは implicit sync を使う。

2. **acquire point は、決定 9 の blocker と同じ形で待つ**(`app::implicit_sync`)。
   - dmabuf を付けた commit に acquire point があれば、その点の eventfd を待つ blocker で commit を止める。バッファの implicit fence は待たない(`an_acquire_point_holds_the_commit_instead_of_the_implicit_fence`)。フレームも、そのバッファの implicit fence を GPU で待たない(クライアントの dmabuf は書き手を呼び手が待つ import。下の「追記: M2 の Codex の見直し」の 1)。linux-drm-syncobj-v1 は、syncobj の surface が生きている間、合成器が implicit sync を無視してよいとする。
   - implicit fence の待ちはバッファごとに 1 つを共有するが、acquire point の待ちはその commit だけのもの。待ちは自分の fd(点の eventfd)を poll し、クライアントが去れば commit を当てずに終わる(`a_departed_client_ends_its_acquire_wait`)。待つ間に commit しすぎるクライアントは切る(`app::client::fences`)。

3. **release point は、決定 10 のまま GPU の完了の後に signal される。** Smithay は `Buffer` の最後の複製が落ちるときに release point を signal し、`app::in_flight` がその複製を、そのバッファを読むフレームの点が完了するまで持つ。

4. **Smithay 928d4a9 への patch**(`third_party/smithay/kokewm.patch`。ADR-002 の追記 M2 の F4 の後。どれも MIT で upstream に出せる形)。drm-syncobj に関わるのは 1、2、4 である(3 は xdg_popup の pre-commit の hook で、同期とは関わらない)。
   - **1. import したタイムラインの syncobj を消す**(`src/wayland/drm_syncobj/sync_point.rs`。2026-10-05 のユーザーの決定「Smithay に Drop を足す」)。928d4a9 の `DrmTimelineDeviceSpecific` には Drop がなく、クライアントが壊したタイムラインの syncobj の handle が import の装置の fd に kokeWM の終了まで残った。Mesa はスワップチェーンを作り直すたびに新しいタイムラインを import するので、長いセッションでカーネルの中に溜まる(台帳には見えない)。Drop で、装置が生きていれば `destroy_syncobj` する。タイムラインの最後の点が消えたときに走るので、壊されたタイムラインでも、置いた点(表示中のバッファの release point など)は使えるまま。試験: GPU の `a_destroyed_timeline_leaves_no_syncobj_handle`、`a_destroyed_timeline_lives_on_in_its_points`。
   - **2. 同じ wl_buffer を新しい点で commit し直したときの release point**(`src/backend/renderer/utils/wayland.rs`)。928d4a9 は、同じバッファの新しい release point を、次の点つきの commit の適用(`DrmSyncobjCachedState::merge_into`)で、GPU がそのバッファを読み終える前に signal した。バッファごとの release のタイムラインでは、前の commit の点もそれで signal される。`Buffer` がすべての commit の release point(タイムラインごとに最新の 1 つ。それが前の点も signal する)を持ち、落ちたときに signal する(wlroots と同じ意味)。試験: `app::in_flight` の `a_buffer_committed_again_is_released_once_the_gpu_is_done`。
   - **4. 当てていない commit の release point**(`src/wayland/drm_syncobj/mod.rs`。2026-10-07 のユーザーの決定「入れる」)。blocker(fifo のバリア、commit timer、acquire point)が止めている commit は surface の状態のキューにあり、surface が壊れる(クライアントが去る)とキューごと落ちる。928d4a9 の destruction hook は pending と current の release point しか signal しないので、その commit の点は誰も signal しなかった(S6a の s6-media: mpv の vo のスレッドが空きの画像を `DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT` で待ったまま、kokeWM の終了の後も終わらなかった)。`DrmSyncobjCachedState` に Drop を足し、持ったままの release point を落ちるときに signal する。`merge_into` と destruction hook は signal する点を取り出すので、同じ点を 2 度 signal しない。試験: GPU の `a_held_commit_is_released_when_its_client_goes`。
   - 残した端: `merge_into` は、まだ当てていない commit を後の commit が置き換えると(親が commit していない同期の subsurface)、前の commit の release point をすぐ signal する。前の commit が表示中のバッファを付け直していて、バッファごとの release のタイムラインなら、表示中のバッファの前の点も signal されうる。小さく確かな直しにならないので残した(`third_party/smithay/README.md`、m2-plan 15.7、15.8)。

5. **M-FENCE-DEVICE: fence は、それを submit した装置を名指す**(2026-09-30 のユーザーの決定。追記 M1a 段階 4 の 6 の不変条件を、前提から検査に替えた)。
   - koke-gpu の `DeviceId` は、開いた `GpuDevice` ごとにプロセスの中で一意である(同じ node で 2 回開けば 2 つの装置)。`RenderFence` とその複製、`VkFence` は装置の ID を持つ。
   - `vk_smithay::fence::fence_to_wait(sync, own)` が待たずに済ませるのは、完了した点と、自分の装置(`own`)のフレームだけである(1 つのキューで後の submit との順が決まっている)。ほかの装置のフレームを含むそれ以外の fence は、sync_file を export できなければならず(`SYNC_IOC_FILE_INFO` で確かめる)、できなければ `VkSmithayError::NonExportableSync`。CPU は待たない。
   - wait semaphore に import する fd が sync_file でないとき、と implicit fence の `EXPORT_SYNC_FILE` が失敗したときは `GpuError::Sync` にする(koke-gpu の `sync.rs`、`submit.rs`)。
   - 試験: `a_render_fence_names_the_device_that_submitted_it`(koke-gpu)、`a_frame_of_another_device_is_waited_for`(vk_smithay)、GPU の `fences_name_the_device_that_submitted_them`(koke-gpu。1 つの node に 2 つの装置)と `a_frame_of_another_device_is_waited_for_on_the_gpu`(vk_smithay。`Renderer::wait` と `Frame::wait` の両方)。

6. **S6a の s6-media**(m2-plan 15.10)では、mpv が drm-syncobj を使った(その vo のスレッドが release point を `DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT` で待った)。headless sway の中の mpv の一時の計りでは、patch の 4 と idle-inhibitor の弱い参照(ADR-005 の追記 M2)の両方を入れたときだけ、mpv がすぐ終わった。実機での確かめは、U4 か短い再実行で行う。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B1-01 と B2-04 を直しの波 1 で、B2-03 を波 2 で直した。決定 1 の範囲を入力の READ に広げ、追記 M2 の 2 の上限と、待ちを作れないときの扱いを細かくする。決定は変えない。ステータスも変えない(M1a の追記と一緒に後で確定する)。

1. **サンプルする外部の入力も、描く前に書き手の fence を待つ。ただし、書き手を呼び手が待つ import は待たない**(決定 1 を入力に広げる。B1-01。波 1 の統合のレビューで後半を足した)。
   - `Submission::render` は、Sampled で import した入力ごとに `EXPORT_SYNC_FILE(READ)`(読み手が待つべき書き手の fence)を取り、まだ完了していなければ、その submit の wait semaphore にする。描画先の `EXPORT_SYNC_FILE(WRITE)` と同じ道(`wait_for_implicit_fences`)で、同じ BO とアクセスは 1 つの submit で 1 回(WRITE は READ を兼ねる)。記録の前に待つので、失敗しても保留の使用は残らない。export の失敗はフレームの失敗(`GpuError::Sync`)で、警告だけで進めない。これが koke-gpu の既定の import(`GpuDevice::import_dmabuf`)の振る舞い。
   - 例外は `GpuDevice::import_awaited_dmabuf`(Sampled だけ)の import。呼び手が、その BO の書き手を、それを sample する submit の前に毎回待つと述べたもの(`ForeignImage::writers_awaited`)で、`render` はその入力の書き手を待たない。描画先と `copy_to_host` の元は、印があっても待つ。koke-render では `Renderer::import_awaited_texture`(`Texture::writers_awaited`)。
   - kokeWM のクライアントの dmabuf は、この印つきで import する(`vk_smithay` の `dmabuf_texture`)。決定 9 と追記 M2 の 2 の blocker が、バッファの準備(implicit の WRITE の fence の完了か acquire point)まで commit を当てないので、フレームが sample するクライアントのバッファは、どれもその待ちを通った commit のもの。surface はすべて `new_surface` で pre-commit hook を持つ(cursor、subsurface、popup、layer、lock、DnD のアイコンも)。同期 subsurface の待ちは、親の commit を止める。サンプルするテクスチャを作る道は `dmabuf_texture` の 1 つだけで、Smithay の surface の import(`import_surface_tree` → `ImportDmaWl`)と app の遅延 import がそこを通る。
   - 後半を足した理由(波 1 の統合のレビュー): 波 1 の形では、すべてのフレームがクライアントの dmabuf の書き手を GPU で待った。行儀のよいクライアントでは blocker の後なので、その待ちは要らない(完了した sync_file を捨てるだけ)。commit の後も書き手の fence を未完了のまま持つ不正なクライアントがいると、kokeWM のキューは 1 本なので、すべての出力のフレームがその作業の後ろに並ぶ。TTY でフリップが 12 秒を超えると、セッションは PresentFailed(終了コード 4)で終わる(`app::tty` の `FLIP_LIMITS`)。B1-01 の前は、そのクライアントが自分の画素を崩すだけだった。GL の合成器や wlroots の Vulkan のレンダラは、サンプルするクライアントのバッファを GPU で待つ。kokeWM は、クライアントのバッファでは CPU の側の待ち(blocker)だけにする(統合のレビューの案 (a)。印を import か入力に持たせ、呼び手がそれを述べる)。
   - 安全: 印は safe な API の性質にし、unsafe にしない。待っていない書き手や、sample の最中に書く書き手がいれば、パスは書きかけの画素を読む。害はその BO の中身(画素)にとどまり、Rust の未定義動作ではない。GPU の待ちでも、EXPORT と submit の間に書く外部の書き手は除けない(uAPI が非原子的と書く)ので、この待ちはもともとメモリ安全の条件ではない(ADR-014 の追記「M2 の Codex の見直し」の 5)。
   - 待ちを作れないか登録できない commit(fd、メモリ、epoll の watch が尽きたときだけ)は当てず、そのクライアントを切る(下の 4。B2-03 の fail-closed)。だから、どちらの待ちも通らずに sample されるクライアントのバッファはない。
   - 費用: 印のない外部の入力の BO ごとに、フレームごとに ioctl 1 回と poll 1 回。完了した sync_file は捨てる。kokeWM が入力に付けるのは READ の fence だけ(決定 7)なので、`EXPORT_SYNC_FILE(READ)` が自分の前の使用を拾うことはない。今の kokeWM の製品のコードに、印のない外部の入力はない(試験と、これからの使い手。M3 のキャプチャが blocker の外のバッファを sample するなら、印のない import にする)。
   - 決定 7(submit の後の `IMPORT_SYNC_FILE(READ)`。失敗は警告)は変えない。
   - 試験: koke-gpu の GPU の `foreign_input_waits_for_pending_writer_once`(印のない入力は BO ごとに 1 回待つ)、`foreign_input_awaited_by_the_caller_is_not_waited_for`(印つきは待たず、同じ BO の印のない import は 1 回待つ)、`targets_and_copies_still_wait_beside_an_awaited_input`。koke-render の GPU の `imported_textures_say_who_waits_for_their_writers`。kokewm-core の GPU の `vk_smithay::gpu_tests::client_dmabufs_are_imported_with_their_writers_awaited`。
2. **同期 subsurface の commit も、待ちの間のクライアントの上限に数える**(追記 M2 の 2 の「待つ間に commit しすぎるクライアントは切る」を細かくする。B2-04)。
   - 同期 subsurface の commit は transaction を積まない(親の次の commit が持っていく)ので、木ごとの上限(32)には数えない。それでも親が commit するまで、その blocker と、始めた待ち(acquire point の eventfd と dup、カーネルの syncobj の eventfd の項目)を持つ。前は数えなかったので、親を commit しないクライアントが、待ちと fd を上限なく増やせた。
   - 同期 subsurface の commit は、クライアント全体の上限(いちばん古い保留中の待ちから 1024)に数え、超えたら切る(`PendingFences::count_synchronized_commit`)。1 フレームに多くの同期 subsurface が待つクライアントは切らない。上限の中でも、クライアントあたり約 1025 の待ちと約 2050 の fd まで持てる(M3 の候補。m2-codex-review.md の 10 章)。
3. **B2-02 は M3-0 の Z1 で直す**(ユーザーの決定、2026-10-08。マージの条件 2 の例外): 追記 M2 の 4 の「残した端」(当てていない commit を後の commit が置き換えると、前の release point をすぐ signal する)を、Codex も確かめ役も確かな major とした。M2 では直さず、Smithay の rev を上げる Z1 で当てる。直しの波の見直し(R)の Codex は、この延期を「main が Z1 まで explicit sync のクライアントに使われない」間だけ受け入れられる運用の例外とした(R-01。`docs/design/m2-codex-review.md` の 5 章と 12 章)。(2026-10-09: Z1 で Smithay の patch 6 として直した。追記「M3-0 の Z1」の 2 と 3)
4. **待ちを作れない commit は当てず、クライアントを切る**(決定 9 と追記 M2 の 2 を細かくする。B2-03。ユーザーの決定、2026-10-08。直しの波 2)。
   - 待ち(implicit の WRITE の fence か acquire point)を作れないか(fd の dup、eventfd)、ループに登録できない(epoll)とき(資源が尽きたときだけ)、前は待たずに commit を当てた(fail open。m1a-plan 第 7 版の選択、anvil と同じ)。M2 で acquire point(仕様が MUST とする)を同じ道に載せ、上の 1 の後はフレームもその commit のバッファを GPU で待たないので、fail-closed にした(wlroots と同じ)。
   - 作れないときは、二度と立たない旗の `FenceBlocker` を足してその commit を止め、クライアントを `wl_display.no_memory` で切る(`app::implicit_sync`)。登録できないときは、`process_deferred` が idle で `FenceWait::abandon` を呼び、待ちの持つ commit を当てずにクライアントを切る(`app::deferred`)。implicit も acquire point も同じ(B2-UD2 の (a))。
   - 試験: `app::deferred` の `a_commit_whose_fence_wait_cannot_be_registered_is_never_applied_and_its_client_is_cut`(登録できないとき)、`app::implicit_sync` の `a_commit_whose_fence_wait_cannot_be_made_is_never_applied_and_its_client_is_cut`(作れないとき。試験だけの継ぎ目 `State::fail_fence_waits` が、作った待ちを EMFILE に替える。Codex の見直しの R-04)。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、決定と追記を HEAD(96b6baf)のコードと照らした。M1a の完了の文書で書くはずだった照合(m1a-plan.md 段階 5 の計画の 2.5 の D1。ADR-015 の項目)もここで書く。決定は変えない。ステータスも変えない(案はユーザーの確かめに出す。2026-10-09 にユーザーが承認し、ステータスを改めた)。

1. **決定 9 の待ちの仕組み**: Smithay の `Dmabuf::generate_blocker` と `DmabufSource` は使っていない。M1a の段階 1 で自前の待ちに改めた(m1a-plan.md 第 5 版。「遅延要求と implicit sync の blocker」)。決定 9 の「pre-commit の blocker で書き込みの完了を待つ」は変わらない。
   - `app::implicit_sync` の pre-commit hook は、保留中のバッファが dma-buf で、どれかのプレーンがまだ readable でなければ、`FenceBlocker` を `add_blocker` し、`FenceWait` を積む。`process_deferred` がそれをループに登録する。すでに readable なら何もしない。
   - `FenceWait` は 1 回きりの calloop の源で、まだ readable でないプレーンの fd の dup ごとの `Generic`(OneShot)と、クライアントの離脱のパイプの dup を持つ(待つ間にバッファが壊されうるので dup する)。すべてのプレーンが readable になると旗を立て、`blocker_cleared` で commit を当てる(anvil と同じ意味)。クライアントが去れば、commit を当てずに終わる。
   - 待つのは本物の dma-buf のプレーン(`fstatfs` の `DMA_BUF_MAGIC`)だけである。ほかの種類のプレーンを持つバッファは待たずに当て、遅延の import の検査が断る。
   - 同じバッファの implicit fence の待ちは、クライアントの中で 1 つを共有する。待ちの間の commit は、木ごとに 32(`MAX_TREE_COMMITS_WHILE_WAITING`)、クライアント全体で 1024(`MAX_CLIENT_COMMITS_WHILE_WAITING`)を超えると、そのクライアントを切る(`app::client::fences`。同期 subsurface の数え方は追記「M2 の Codex の見直し」の 2)。注(2026-12-02、M8 の R2 の G1c-sync-5。W7。judgment-log 145.8 の J-11390): 「木ごと」は、木の根ごとでなく、止めた取引が持つ surface の集合ごと(Smithay が取引を止める形と同じ。desync の子だけが待つ間の親の commit は数えない。`docs/architecture.md` の「implicit sync の待ち」)。 注(2026-12-03、W8 の組 A。R2 の問い 9 の (a)。judgment-log 145.9 の J-11453–J-11456): 同期の subsurface の Smithay の cache が 1024 の状態を溜めていれば、次の commit を当てずにクライアントを切る(`MAX_SYNCHRONIZED_QUEUE`。待ちがなくても)。上限を越えた commit と切ったクライアントの commit は当てない(決して放さない blocker、`ClientState::gone`)。壊した surface の待ちは親の取引を止めない(`FenceBlocker` は surface の Weak を持ち、死ねば Released)。登録できない待ちで切ったクライアントは、ループの持ち主がすぐ放す。`docs/architecture.md` の「implicit sync の待ち」。 注(2026-12-11、Codex の見直しの直しの波(chapter 151)の CP2 の段 C。W8-R1#2、#3、#6): 1024 の溜まりの上限は surface ごとで、その surface 自身の commit のときだけ見る。子の数はクライアントが決めて縛りがなく(J-11876 の注)、親の止めた取引の間に親の commit が子の cache に積む状態は数えない(クライアント全体の上限ではない。和の上限はユーザーの Q9 (a) を越えるので入れていない)。誤りの文は `more than 1024 unapplied states queued on a synchronized subsurface` に改めた。待ちを待つ commit の surface がどれも壊されれば、待ちは fence の前に終わり(クライアントの数えから外れる)、ループの源も外す(前は fence まで残り、親の後の commit を数えて 33 回目で切った)。登録できない待ちで切るクライアントは 1 度だけ切り、そのクライアントのほかの待ちもその場で外す。 注(2026-12-11、151 章の CP2 の見直しの CUDK-1): 製品のループは試し直し(idle)をループの持ち主の登録(`process_deferred`)より先に回すので、同じバッチで始めて surface を壊した待ちは源の登録の前に終わる(そのバッチを前のバッチの試し直しが待つ回に送ったとき。2026-12-11 の注、CP2 の見直しの CP2R-C3)。その源は登録したその場で外す(どの待ちも登録を取らない。2026-12-11 の注、151 章の CP3 の段 P、CP2 の確かめの REC-1: CP2 の見直しの CP2R-C1 から、登録の前に待ちがまだ保留かを見て(`FenceWaitKey::pending`)、終わった待ちは登録せずに落とす(fd も閉じる)。登録したその場で外す道は、`registered` が false のときの控えとして残した)。前は源が fence まで残り(来なければクライアントが去るまで)、数えにも入らないので、繰り返すクライアントは fd を溜められた。`docs/architecture.md` の「implicit sync の待ち」。
   - acquire point の待ち(追記 M2 の 2)と、待ちを作れないときに切る扱い(追記「M2 の Codex の見直し」の 4)も、同じ道に載る。
2. **決定 3 の `UNDEFINED` の範囲**: `UNDEFINED` で取得するのは、load が `Preserve` でなく、かつ描く範囲が描画先の全面のときだけである(koke-gpu の `Submission::render` の `Contents::Discard`)。範囲が一部の `Clear` や `Discard` は、`GENERAL` から取得して中身を保つ。決定 3 の「部分描画では使ってはならない」を、load によらず描く範囲で守る。
3. **自分の timeline の待ち**(CP2 の追記の 1 の `last_use`。m1a-plan.md の GPU-3): submit の中で外部の画像を最初に使うとき、その BO の最後の使用(`last_use`)が未完了なら、自分の timeline semaphore をその点で ALL_COMMANDS で待つ(`submit_plan::OwnWait`。1 回の submit の待ちは、最大の点 1 つ)。FOREIGN からの取得には src の範囲がなく、サンプルした入力には READ の fence しか付かないので、ほかに前の submit の読みと解放との順序を決めるものがない。implicit fence に頼らないので、`FenceExport` と `FenceAttach` の失敗の後も成り立つ。試験: `own_timeline_wait_is_submitted`、`own_wait_uses_all_commands`、GPU の `foreign_reuse_waits_for_its_last_use_on_the_own_timeline`、`a_new_import_waits_for_the_pending_use_of_a_dropped_one`。
4. **Vulkan に渡す前の fd の検査**(m1a-plan.md の GPU-4)
   - dmabuf の import は、Vulkan を呼ぶ前に、全プレーンが dma-buf であること(`fstatfs` の `DMA_BUF_MAGIC`。違えば `ImportError::NotDmabuf`)と、1 つの BO であること(決定 6 の `PlaneLayout`)を確かめる。さらに、`lseek(SEEK_END)` の大きさが、最初のプレーンの行とほかのプレーンの始まり、画像の `requirements.size` を収めることを確かめる(足りなければ `ImportError::BufferTooSmall`)。
   - wait semaphore に import する前に、その fd が sync_file であることを `SYNC_IOC_FILE_INFO` で確かめる(`sync::check_sync_file`。違えば `GpuError::Sync`。追記 M2 の 5)。`SyncFile::try_from_fd` は、同じ検査をする構築子である。
5. **fence が見えないときの完了の見張り**(m1a-plan.md の GPU-8。`export` の None の意味は、追記「M1a 段階 4」の 2)
   - `GpuDevice::completion_fence` は、最後の submit がまだ未完了のときだけ、その sync_file の dup を返す。dup は台帳の `fd.sync_file` で数える。
   - 返せないとき(fence がない、dup に失敗した)は、app が 4 ms ごとに timeline を見て retire する(`app::completion` の `COMPLETION_POLL`)。CPU で fence を待つことはしない(決定 12)。
6. **決定 10 の保持**: クライアントのバッファは `app::in_flight::ClientBuffersInFlight`(`Retirement` と台帳の `app.client_buffers_in_flight`)が、そのバッファを読むフレームの点まで持つ。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

1. **R-01(B2-02)の延期の条件を受け入れた**(Codex の見直しの追記の 3。案は git の外の `target/premerge/adr-status-proposal.md` の A11。2026-10-09、「全部すすめで」): マージから M3-0 の Z1 まで、main を explicit sync(linux-drm-syncobj-v1)のクライアントに使わない。条件は、Z1 で B2-02 を直したときに終わる(m3-plan 5 章の Z1、`docs/design/m2-codex-review.md` の 5 章)。(2026-10-09: Z1 の patch 6 で B2-02 を直し、条件は終わった。追記「M3-0 の Z1」の 3)

## 追記: M3-0 の Z1(2026-10-09)

Smithay の rev を cf43a02 に上げた(ADR-002 の追記 M3-0 の Z1、ADR-025)。決定は変えない。

1. **追記 M2 の 4 の patch は cf43a02 に当て直した**。1、2、4 の中身は同じ(upstream の 928d4a9..cf43a02 は drm-syncobj と `renderer/utils/wayland.rs` に触れない)。
2. **B2-02 を直した**(Smithay の patch 6。Codex の見直しの追記の 3、ユーザーの決定 2026-10-08): 追記 M2 の 4 の「残した端」は閉じた。当てる前に後の commit が置き換えた commit の release point は、`merge_into` ですぐ signal せず、状態が持ち(タイムラインごとに最新の 1 つ)、当てるときに前に表示していた `Buffer` に渡る。その `Buffer` の最後の複製は、決定 3 のとおり `app::in_flight` がそれを読むフレームの完了まで持つので、点は GPU がそのバッファを読み終えた後に signal される。null の attach や使えない buffer が置き換えた commit の点も同じ道で、次の点つきの commit を待たない。当たらずに落ちる状態は、置き換えた点も signal する(追記 M2 の 4 の Drop)。残る端(前に表示していたバッファを後の commit が付け直したときの待ち、unmap の直後のすぐの signal、落ちる状態の表示中のバッファ)は `third_party/smithay/README.md` の 6 と「残した端」。
   - 試験(GPU。赤を見た): `app::in_flight::tests::superseded` の `a_superseded_commit_of_the_shown_buffer_is_released_once_the_gpu_is_done`、`a_buffer_shown_and_committed_twice_by_a_synchronized_subsurface_keeps_its_points`、`a_superseded_commit_of_another_buffer_is_released_with_the_buffer_shown_before`、`a_commit_replaced_by_no_buffer_is_released_once_the_gpu_is_done`。守り: `app::explicit_sync::gpu_tests::a_superseded_commit_is_released_when_its_client_goes`。
3. **R-01 の延期の条件は終わった**(追記「M2 の完了でのユーザーの決定」の 1): B2-02 を Z1 で直したので、main を explicit sync のクライアントに使わない条件は、この上げを main に入れたときに要らなくなる。
4. 上げで、explicit sync の import の装置(render ノード)の WARN「Unable to become drm master」は出なくなった(upstream の 30eb0c8)。

## 追記: CP-M3-1b の直し E1(2026-10-10。描き先の読み手と書き手を呼び手が待つ import)

CP-M3-1b の Codex の見直しの E1-01 と E1-02 を直した。決定 1(外部の描き先は描く前に `EXPORT_SYNC_FILE(WRITE)` を待つ)に、追記 M2 の Codex の見直しの 1(B1-01 の改め)と同じ例外を、描き先の側に足す。ほかは変えない。

1. **`GpuDevice::import_awaited_target(DmabufDesc) -> ForeignImage`**: RenderTarget の import で、呼び手がその BO の読み手と書き手を、それに描く submit の前に毎回待ち、持ち主がその間それを使わないと述べたもの(`ForeignImage::users_awaited`)。`Submission::render` は、その描き先の implicit fence を待たない(`writers_awaited` は同じ印で、入力のときの意味のまま)。`copy_to_host` は今までどおり書き手を待つ。印は safe な API にする(ADR-014 の追記 M2 の 5 と同じ理屈): 待っていない使い手や、描いている間に使う使い手がいれば、読むのも残るのも書きかけの画素で、害はその BO の中身にとどまる。
   - 使うのは kokewm-core の image-copy のフレームの dmabuf だけ(ADR-010 の追記 CP-M3-1b の 1)。app がフレームを乗せる前に、`koke_gpu::pending_users`(新しい公開の関数。`EXPORT_SYNC_FILE(WRITE)` の sync_file を返す。dma-buf でない fd は ioctl の前に断る)をループで readable まで待つ。前の形では、CAPTURE を持つクライアントが描き先のバッファを忙しく保てば、決定 1 の GPU の待ちが全部の出力のフレームを止めた(B1-01 と同じ型)。
   - 出力のスキャンアウトのバッファと PipeWire のキャストのバッファは、今までどおり印なしで import し、GPU で待つ。
2. **`Submission::writes_alias(&ForeignImage) -> bool`**: その import に描くパスが、submit が使う同じ BO の別の import のために `AliasedImport` で断られるかを、パスを作る前に答える(`check_aliases` の公開の形。規則は追記 CP2 の 1 のまま)。koke-render はこれで、別名になるキャプチャの描き先だけを書かずに `Encoded::refused` にする(ADR-010 の追記 CP-M3-1b の 2)。窓に出しているクライアントのバッファを描き先にすると、前は表示のフレームごと失敗した。
3. 試験(GPU。赤はコンパイルの赤: 新しい API): koke-gpu の `a_target_awaited_by_the_caller_does_not_wait_for_its_users`(印つきの描き先は読み手の fence を待たず、印なしは 1 回待つ)、`pending_users_include_a_pending_reader`、`a_submission_tells_which_writes_would_alias`(sample した BO の別の import、同じ submit で書いた BO の別の import は別名。別の BO と同じ import は別名でない)。振る舞いの赤は kokewm-core の L3(ADR-010 の追記 CP-M3-1b の 1 と 2)で見た。
4. 試験の道具: `SecondDevice::begin_long_read(desc, passes)`(1 つの submit に約 20 ms の重いパスを `passes` 回。第 2 のデバイスの submit の枠は 4 つなので、長い読み手は 1 つの submit で作る。パスごとに preempt できる長さ)。

## 参照

- [M1a 実装計画](../design/m1a-plan.md)(この計画で裁定したこと、ゲート S1 / S2、koke-gpu の submit の規則、Smithay アダプタ、app 層の配線、validation のゲート、リスク)
- [設計書 §3.2 Vulkan レンダラ(同期モデル)](../design/architecture-proposal.md)
- [docs/research/02-vulkan-renderer.md](../research/02-vulkan-renderer.md)
- [docs/research/evidence/vkcore-spike/](../research/evidence/vkcore-spike/README.md)(S1)、[docs/research/evidence/nested-spike/](../research/evidence/nested-spike/README.md)(S2)
- wlroots `render/vulkan/pass.c:328-365, 452-485, 546-590` と `renderer.c:971-1062`(同じ形の submit)
- ADR-003(レンダラ境界)、ADR-013(ネストした Wayland バックエンド)、ADR-014(GPU 資源の所有と unsafe の境界)
- 追記 M2: [M2 実装計画](../design/m2-plan.md)(3 の 33、列 F の F4、15.6、15.7、15.9、15.10)、`third_party/smithay/README.md` と `third_party/smithay/kokewm.patch`。コード: kokewm-core の `app/explicit_sync.rs`、`app/implicit_sync.rs`、`app/client/fences.rs`、`app/in_flight.rs`、`vk_smithay/fence.rs`、koke-gpu の `device.rs`(`DeviceId`)、`sync.rs`、`submit.rs`。ADR-002(Smithay の追従と patch)、ADR-005(台帳)、ADR-019(フレームの時計と drm-syncobj)
