# ADR-014: GPU 資源の所有と unsafe の境界

- ステータス: 承認済み(2026-10-08、M2 の完了で照合)。M3-0 の追記(2026-10-09。`spa_fill` と `ShmBuffer::write_rows` の計画の例外。2026-11-20 の M7 のマージで確定した: ユーザーの答え Q1 の (a)、judgment-log 121.10 の J-8259)あり。M3-0 の Z2 の追記(2026-10-09。デバイスの世代と `mark_lost`)と Z19 の追記(2026-10-09。補助のコマンドの `posix_spawn`)と Z3 の追記(2026-10-09。パスごとの GPU の時刻)と Z4 の追記(2026-10-09。shm を staging へ直接写す、staging の使い回し)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。Z4 の idle の staging の上限(4 本、128 MiB、600 の完了した submit)も今の値で確定した(12.1 の 3)。M3 の C2 の追記(2026-10-10。`ShmBuffer::write_rows` の実装、キャプチャの画像)と P5 の追記(2026-10-10。`spa_fill` の実装)あり。M4 の G0 と G1 の実装の追記(2026-10-10)、M4 の G5 の GPU の部分の追記(2026-10-10。台帳の種類、`Image::count_as`、`Image::last_use`)、M4 の波 1 の統合の追記(2026-10-10。重なった足し算の合わせ、`GpuDevice::image_bytes`、鍵の順序)あり。M4 の G2 と G3 の実装の追記(2026-10-10。面、crossfade、SDF の 3 つのパイプラインと push block、`texture.frag` の色の掛け算、パイプラインの作成の時間)あり。M7 の G1 の追記(2026-11-14。koke-render の `ValidatedSpirv::shaders` の unsafe の 1 か所、検査の子と道具の `posix_spawn` と rlimit)あり。M7 の G4 の追記(2026-11-14。worker の作りの道 `PipelineBuilder` と `BuiltPipeline`、作りの途中のロスト、パイプラインの helper の `posix_spawn` と見張り)あり。CP-M7-5 の追記(2026-11-15。利用者のパイプラインの像の robustness)あり。M4 の共有のレイアウト、ミップ、上げの順の追記(2026-10-10。草案)は 2026-11-20 の M7 のマージで確定した(J-8259)。M8 の W10 の追記(2026-12-04。止めの signal の源を落とすときの読みと塞ぎ直し。決定 2 のまま、新しい unsafe はない)あり。M8 の W11 の追記(2026-12-04。止めの signal が塞がれていれば calloop の源を放さずに窓を閉じる。決定 2 のまま、新しい unsafe はない)あり
  - M1a 実装計画の第 4 版に基づく。M1a の完了の照合は M2 の完了(2026-10-08)で一緒に行った(追記)。

## 背景

- workspace は `unsafe_code = "deny"` で、M1a の koke-gpu だけに許可する予定だった(ADR-007 決定 7)。Vulkan(ash)と dma-buf の ioctl は FFI なので、unsafe なしには書けない。
- GPU の資源は、Rust の値が消えても、それを使う submit が GPU で終わるまで生きていなければならない(設計書 §3.2 のメモリモデルと、フレームモデルの 7)。
- koke-gpu の公開 API を safe にしても、Vulkan の暗黙の契約(範囲、形式、用途、画像のレイアウト、シェーダの interface)を破れば、ドライバで未定義動作になる。
  - 例: 範囲外の scissor や area、描画先と入力の重なり、形式の不一致、失敗した submit の後の古いレイアウト(`VUID-VkImageMemoryBarrier2-oldLayout-01197`)。
  - app は描画のエラーの後も動き続ける(m1a-plan.md「1 回の描画(ネスト)」の 5)。失敗した submit の後の状態も正しくなければならない。
- Smithay は `RendererSurfaceState` を `unsafe impl Send + Sync` にしている(`SU/src/backend/renderer/utils/wayland.rs:52-57`)。`Rc` のハンドルがここに入ると、型の上では別スレッドに渡りうる。
- validation layer の同期検証は、外部の dmabuf の共有(FOREIGN)と、ホスト(CPU)のアクセスを完全には見ない。validation が 0 件でも、それだけでは正しさの証明にならない。
- `#![deny(unsafe_code)]` を crate の根に保ったまま、モジュールの宣言にだけ `#[allow(unsafe_code)]` を付ける書き方が `lints.workspace = true` のまま通り、許可のないモジュールの unsafe はエラーになることを、スクラッチ(`target/scratch-m1a-lintcheck2`)で確かめた。

## 決定

1. **unsafe は koke-gpu の中の、宣言で許可したモジュールだけに置く。**
   - `koke-gpu/src/lib.rs` は crate の根で `#![deny(unsafe_code)]` を保ち、FFI が要るモジュールの宣言にだけ `#[allow(unsafe_code)]` を付ける。許可するのは device、diagnostics(コールバック)、dmabuf(import と `dmabuf::sync`)、image、memory、pipeline、submit、sync(semaphore のエクスポート)の 8 つで、`pub mod` には付けない。
   - 純粋なモジュール(format、barrier、submit_plan、spirv_iface、error、testing)は unsafe を持たない。
   - crate の根で `unsafe_op_in_unsafe_fn`、`clippy::undocumented_unsafe_blocks`、`clippy::multiple_unsafe_ops_per_block` を deny にする。unsafe のブロックには、すべて `// SAFETY:` で前提を書く。
   - 例外は S1 のゲートのテスト `crates/koke-gpu/tests/spike_gate.rs`(生の ash)だけで、段階 2 でドメインの API のテストに置き換わったら削除する。
   - dma-buf の ioctl(`DMA_BUF_IOCTL_EXPORT_SYNC_FILE`、`IMPORT_SYNC_FILE`)は `dmabuf::sync` モジュールだけに置き、rustix の `ioctl` を使う。
   - `scripts/check-deps.sh` で機械的に検査する(ADR-007 の追記)。
   - koke-gpu の外の唯一の例外は、koke-render の `PipelineKind::shaders`(`src/plan.rs`)に付けた `#[allow(unsafe_code, reason = ..)]` で、コミットした SPIR-V を `ShaderCode::from_validated_words`(決定 3)で包む。根拠は、`scripts/compile-shaders.sh` が `spirv-val --target-env vulkan1.3` を通すことと、`tests/shaders.rs`(`shaders_match_sources`)がコミットした .spv とコンパイルの出力のバイト一致を保つこと。`scripts/check-deps.sh` は、ちょうどこの 1 か所だけを許す。(2026-10-01、段階 5 の追記の 5 で変えた: koke-gpu の外の許可は、これと kokewm-core の `ShmBuffer::copy_rows` の 2 か所になり、`check-deps.sh` は各 1 回だけ許す)
   - koke-gpu の中では、`testing::committed_shader` が同じ前提に頼る。根拠は `shaders/compile.sh`(spirv-val)と、`tests/shaders.rs` の `committed_spirv_matches_sources`。
2. **kokewm-core と kokewm には unsafe を置かない。**(2026-10-01、段階 5 の追記の 5 で変えた: kokewm-core の `ShmBuffer::copy_rows` の、監査した shm の写し 1 か所だけが例外。kokewm には置かない)
   - dmabuf feedback の形式表は `FileExt::read_exact_at` で読む。テストの memfd は rustix の safe な API で作る。
   - 子プロセスは nix の safe な `posix_spawn` で起動する(`pre_exec` は unsafe なので使わない)。
   - 自プロセスの環境は変えない(`std::env::set_var` は edition 2024 では unsafe)。
   - クライアントの shm のプールは `/proc/self/mem` の位置指定の読み取りで写す(2026-09-30 ユーザー決定。下の「追記: M1a CP2」の 1)。(2026-10-01、段階 5 の追記の 4 で替え、5 で実装した: `with_buffer_contents` の閉包の中の、監査した unsafe の写し 1 か所で写す)
3. **koke-gpu の公開 API は safe にし、ash / vk / gpu-allocator の型も、生のハンドルも出さない。**
   - 例外は公開の unsafe fn 1 つ、`ShaderCode::from_validated_words(&[u32])` だけ。前提は「`spirv-val --target-env vulkan1.3` がその語を受け付ける」こと(`VUID-VkShaderModuleCreateInfo-pCode-08737`)で、実行時には確かめられない。そこで「公開関数はすべて safe」の例外として受け入れ、SPIR-V の妥当性を `ShaderCode` 型の不変条件にする。`PipelineDesc` の `vertex` / `fragment` は `ShaderCode<'a>` を取る。
   - `create_pipeline` の interface の検査(決定 4)は、多層の防御として残す。
   - エラーは thiserror の型(`OpenError`、`GpuError`、`ContractError`、`ImportError`、`SyncError`、`SubmitError`)にし、`std::io::Error` 以外の外部の型を出さない。Vulkan のエラーは `{ op, code }` で表す。
   - 形式の型(`Fourcc`、`Modifier` など)は自前の newtype にし、drm-fourcc に依存しない。
4. **暗黙の契約を、実行時の検査に変える。** 違反は `GpuError::Contract(ContractError)` で返す。
   - `create_pipeline` は、SPIR-V の interface を `spirv_iface::check`(段ごと)と `check_pair`(頂点とフラグメントの組)で検査する。違反は `InvalidShader`。
     - エントリポイントは `main` 1 つで、実行モデルが段と一致する。
     - 資源の変数は、set 0 / binding 0 の combined image sampler 1 つだけ(配列ではなく、Dim は 2D、サンプルの型は float)。その他の資源用のストレージクラスは使わない。
     - push constant のブロックは 128 B 以下。
     - 頂点の段は、組み込み変数以外の Input を持たない(頂点バッファは bind しない)。フラグメントの段の出力は、Location 0 の float の vec4 ちょうど 1 つ。
     - OpCapability は許可リストの中だけ。
     - 頂点の段の出力とフラグメントの段の入力が、Location と型で一致する。
     - 他の crate が同梱するシェーダをデバイスなしで検査できるよう、同じ検査を `koke_gpu::testing::check_shader` / `check_shader_pair` として公開する。
   - `Submission::render` は、描画先が inputs にも入っている(Rc の同一性で比べる。`TargetIsInput`)、area が空・負・描画先からはみ出す(`OutOfBounds`)、用途が足りない(`MissingUsage`)ときに Err にする。Sampled で import した外部画像は描画先にできず、RenderTarget で import した外部画像は入力にできない。
   - `RenderPass::scissor` は、矩形を area に切り詰める(負のオフセットは 0)。交わりが空なら、次の draw は何も描かない。
   - `RenderPass::draw` は、push がパイプラインの宣言より長い、宣言していない入力を使う、サンプラを使うのにテクスチャがない、テクスチャの添字が範囲外、パイプラインの描画先の形式と描画先の VkFormat が違う(`FormatMismatch`)ときに Err にする。
   - `Submission` に記録する資源(`Image`、`ForeignImage`、`Pipeline`、`StagedUpload`)は、すべてその `Submission` の `GpuDevice` のものでなければならない。これを状態を変える前に確かめ、違反は `ContractError::WrongDevice` にする。
   - `Submission::upload` は、最初の `render` の後(`UploadAfterPass`)、dst の用途の不足、矩形のはみ出し、stride や src の長さの不足で Err にする。`copy_to_host` も、元の画像の用途と範囲を確かめる。
5. **資源の状態は、submit の成功後にだけ書く。**
   - `Submission` は、記録中の状態の変化(内部の Image のレイアウト、触れた全ハンドルと一時的な semaphore の `last_use`)を自分の保留リストに集め、記録中は資源に書かない。
   - `submit()` は、`vkQueueSubmit2` が成功した後でだけ、保留リストを資源の `Cell` に書く。
   - submit が失敗したとき、または submit せずに `Submission` を Drop したときは、保留リストを捨てて資源の状態を変えない。コマンドバッファとスロットはリセットして返し、一時的な semaphore は `last_submitted()` の点で retire する。
   - ただし `GpuError::DeviceLost` の後は、捨てた、または失敗した `Submission` のスロットをリセットも再利用もしない(失敗した submit のコマンドバッファが pending のまま残りうる。`VUID-vkResetCommandBuffer-commandBuffer-00045`)。スロットは retire し、`vkDeviceWaitIdle` の後にデバイスと一緒に破棄する(timeline はもう進まない)。
   - 保留リストと semaphore の stage は、純粋な `submit_plan` で表し、GPU なしで単体テストする。
6. **資源は `Rc` のハンドルと retire で管理する。**
   - `GpuDevice` は `Rc<DeviceShared>` を持つ。`DeviceShared`(非公開)は、Vulkan の entry / instance / device / キュー、gpu-allocator、timeline semaphore、`RefCell<Retirement<Garbage>>`、submit スロットのプール、共有のパイプラインレイアウトとサンプラ、Census と `Arc<Diagnostics>` を持つ。
   - 資源のハンドルは `Rc<..Inner>` で、`Rc<DeviceShared>` と `last_use: Cell<GpuPoint>`(最後に使った timeline の値)を持つ。
   - ハンドルの Drop は、中身を生の `Garbage` に移して `retire.defer(last_use, ..)` に積むだけにする。`Garbage` は Vulkan に触れる Drop を持たず、台帳の `Tracked` を運ぶ(台帳の数は本当に破棄したときに減る。ADR-005 の追記)。
   - 破棄は `GpuDevice::maintain` で行う。GPU の完了(sync_file の readable)とアイドルタイマから呼び、描画の有無に依存させない。`begin_submission` は、完了したスロットをブロックせずに回収し、それでも空きがなければ `GpuError::Busy` を返す。
   - `vkDeviceWaitIdle` を呼んでよいのは、最後の `DeviceShared` の Drop だけにする。そこで `take_all` → gpu-allocator のリーク報告 → device と instance の破棄、の順に行う。
   - ハンドルは `!Send` のままにし、Drop をメインスレッドに限る。Smithay の `unsafe impl Send + Sync` の状態に入りうるので、Drop で debug_assert を使い、メインスレッドで破棄されたことを確かめる。
7. **1 フレーム 1 submit にする。**
   - `Submission` 1 つにつき、コマンドバッファ 1 本と `vkQueueSubmit2` 1 回。キューは 1 本で、画像のレイアウトは submit の順に遷移する。
   - メインスレッドでは GPU を待たない(ADR-003 決定 4)。`RenderFence::wait_blocking` はテストとメインスレッド以外だけで使う。
   - submit スロットの数(`max_in_flight`)は既定 4。スロットの binary semaphore は、timeline の完了後にだけ再利用する。
8. **メモリの確保**
   - 内部の画像とバッファは gpu-allocator で確保する。`VkMemoryDedicatedRequirements` が requires か prefers なら dedicated にする(`VUID-vkBindImageMemory-image-01445`)。大きさの閾値では決めない。
   - import した dmabuf は、fd を dup した dedicated memory にする。
   - 利用量は `MemoryCategory` ごとに台帳で数え、`VK_EXT_memory_budget` があればヒープの予算も報告する(`memory_report`)。
9. **validation のゲートと許可リストの運用**
   - `Validation::{Off, Core, CoreAndSync}`。同期検証は環境変数ではなく `VK_EXT_layer_settings` で有効にし、デバッグのメッセンジャは instance の生成にもつなぐ(生成と破棄のときのメッセージも数える)。
   - `Diagnostics` は `Arc` で共有し、デバイスより長く生きる。コールバックは任意のスレッドから呼ばれ、panic しない。`error_count()` は、kind が Validation で severity が Warning 以上のうち、許可リストにないものを数える。
   - GPU テストは必ず `CoreAndSync` で動かす。最後に `GpuTestEnv::finish()` でデバイスを破棄し、破棄時のメッセージ(オブジェクトトラッカのリーク `VUID-vkDestroyDevice-device-05137`、`VUID-vkDestroyInstance-instance-00629` など)も含めて 0 件を確かめる。
   - ゲートが実際に反応することを、GPU テストの G0 で確かめる(注入したメッセージ、わざとリークさせた VkSampler、barrier のない copy → sample)。
   - 許可リスト(`VALIDATION_ALLOWLIST`)は空から始める。項目を足すときは、理由とリンクを付け、コードレビューで確かめる。
   - 同期検証は FOREIGN の共有とホストのアクセスを見ないので、「0 件」は必要条件にすぎない。その部分の規則は、純粋な `submit_plan` と `barrier` の単体テスト、独立した読み手による読み戻し、grim、コードレビューで確かめる(ADR-015)。
   - e2e とネストの実行では `--validation fatal` を使う(終了コード 2)。暗黙のレイヤ(MangoHud など)は `VK_LOADER_LAYERS_DISABLE='~implicit~'` で切る。
   - GPU テストは、機械全体の枠(`GpuSlot`)を取る `GpuTestEnv` を通してだけデバイスを作る(不変条件。コードレビューで確かめる)。

## 検討した代替案

- **crate の根で unsafe を許可する**: 純粋なモジュールに unsafe が紛れ込んでも気づけない。
- **ioctl や FFI を kokewm-core にも置く**(`pre_exec`、`set_var` を含む): 監査する範囲が広がる。safe な代わり(rustix、nix の `posix_spawn`、`read_exact_at`)がある。
- **ash の型や生のハンドルを公開する / 前提を書いた `unsafe fn` を公開する**: 契約の維持が呼び出し側(L2 のアダプタ)に移り、kokewm-core に unsafe が要るようになる。例外として受け入れたのは `ShaderCode::from_validated_words` だけ(決定 3)。SPIR-V 全体の妥当性は実行時に確かめられず、シェーダを同梱するのはビルド時に spirv-val を通す koke-render と koke-gpu の testing だけなので、呼び出し側は 2 か所に限られる。
- **`create_pipeline` を safe のままにし、「spirv-val を通したシェーダを渡す」を文書の前提にする**(段階 1 の実装): 任意の語を渡す safe な呼び出しから未定義動作に届く。
- **記録中に資源の状態を書く**: 失敗した submit の後の次のバリアが、誤った oldLayout を使う。
- **`Arc` で `Send` のハンドルにする / レンダースレッドを作る**: Smithay の状態はシングルスレッドで、submit は 1 フレーム 1 回と軽い(ADR-003)。`Rc` の方が安い。DrawOp はデータなので、必要になったら実行部だけを後から移せる。
- **Drop のたびに、またはフレームごとに GPU を待つ**: メインスレッドで待たないという原則(ADR-003 決定 4)に反する。
- **同期検証を環境変数で有効にする**: 採らず、設定はコードでインスタンスごとに選ぶ。こうすると、2 つ目のデバイスもプローブの子プロセスも、環境に頼らず同じ設定で動く。S1 は、validation layer が `VK_EXT_layer_settings` を持たなければ失敗にし、同期検証が実際に 1 件の hazard を報告することを自己検査している(`docs/research/evidence/vkcore-spike/`)。

## 結果

- 良い点
  - unsafe の監査は koke-gpu の 8 モジュールと、koke-render の `PipelineKind::shaders` の 1 か所だけで済む(2026-10-01、段階 5 の追記の 5 で変えた: kokewm-core の `ShmBuffer::copy_rows` の 1 か所が加わる)。L2 のアダプタとアプリは safe な API だけで Vulkan を使える。
  - 失敗した submit、submit しない Drop、描画のエラーの後も、資源の状態が正しい。
  - GPU 資源の寿命が retire と台帳で見え、リークはオブジェクトトラッカと台帳の両方で見つかる。
- 悪い点・影響
  - 公開 API を足すたびに、対応する実行時の検査と契約テストを足す規律が要る。検査の分だけ CPU の負担が増える。
  - 同期検証が見ない部分(FOREIGN、ホストのアクセス)は、純粋な単体テストとコードレビューに頼る。
  - SPIR-V の妥当性は、2 つのシェーダのビルドスクリプトの spirv-val と、コミットした .spv とソースの一致のテストに頼る。glslc と spirv-val のない環境では、一致のテストは飛ばされる。
  - 資源のハンドルはメインスレッドに縛られる。
  - デバイスロストからの復帰(レンダラの作り直し)は M2 に回し、M1a ではエラーで終了する。

## 追記: M1a CP2(2026-09-29)

M1a 段階 2 の統合(m1a-plan.md 第 6 版)で出た、この ADR に関わる点。

1. **決定(2026-09-30、ユーザー): shm のプールは `/proc/self/mem` から読む。**(2026-10-01、段階 5 の追記の 4 で下の代替案に替え、5 で実装した)
   - 問題: Smithay の `with_buffer_contents` は、クライアントの shm のプールを生のポインタ(`*const u8`)と長さでしか貸さない。画素をスライスにして写すには unsafe が要るが、決定 2 は kokewm-core に unsafe を置かない。
   - 方式: `kokewm-core/src/vk_smithay/renderer/shm.rs` が、`with_buffer_contents` の中で、自プロセスのメモリ `/proc/self/mem` をプールのアドレスから位置指定で読む(`FileExt::read_exact_at`)。読むのは損傷を覆う行だけ。ファイルは `VkRenderer::new` で 1 回だけ開き、開けなければ起動時の誤り(`VkSmithayError::ProcessMemory`)にする。unsafe のコードはなく、クライアントが書けるメモリへの Rust の参照も作らない。クライアントが切り詰めたプールは SIGBUS ではなく `EIO`(`BadMap`)になる。(2026-10-01、段階 5 の追記の 5 で変えた: 監査した unsafe の写しになり、プールへの参照は今も作らない。`PoolMemory` と `VkSmithayError::ProcessMemory` はなく、`VkRenderer::new` は失敗しない。切り詰めたプールの写しの SIGBUS は Smithay の守りが受けて `BadMap` になり、クライアントは切られる)
   - 検討した代替案: 決定 2 の例外として、`shm.rs` に監査した `unsafe` のブロックを 1 つだけ置き、`slice::from_raw_parts` からすぐ写す(根拠は Smithay の作成時の検査 `SU/src/wayland/shm/handlers.rs:139` と、Smithay の SIGBUS の守り)。採らなかった理由: kokewm-core を unsafe なしに保てること、切り詰めに頑健であること、損傷の行だけ読むので性能の差は小さいと見込めること。(2026-10-01、段階 5 の追記の 4 で採り、5 で決定 1 と 2 の例外として実装した: 実装はスライスを作らず `ptr::copy_nonoverlapping` で写し、許可は関数 `copy_rows` に付け、unsafe のブロックは操作 1 つずつの 2 つ(写しと `Vec::set_len`)。範囲は作成時の検査に頼らず、閉包の中で `pool_len` と照らす。採らなかった理由のうち、性能の差は 4 の M3 で小さくなかった。切り詰めには代替案も頑健で、写しの SIGBUS は Smithay の守りが受け、プロセスは落ちない(5 のテスト)。unsafe なしは 4 の決定で手放した)
   - 受け入れる代償: アドレスの計算がコンパイラと unsafe の監査の外にあり、`check-deps.sh` からも見えない。`/proc` のマウントに依存する。(2026-10-01、段階 5 の追記の 5 でなくなった: 写す元はポインタの `wrapping_add` で、範囲は許可した関数の中で写しの直前に確かめ直し、`check-deps.sh` がその許可を 1 か所として見る。shm の読みは `/proc` に依存しない)
   - 見直す条件: M1a の受け入れの 4K の計測(と P2 の遅延の計測)で、shm の経路がボトルネックになった場合は、上の代替案に切り替える。切り替えはこのモジュールの中で閉じる。(2026-10-01、段階 5 の追記の 4 で決め、5 で実装した: 写しは `shm.rs` の中で閉じたが、`PoolMemory` を消したので `VkRenderer::new` とその呼び出し 8 か所と `VkSmithayError` が、unsafe の許可を足したので kokewm-core の crate の根の lint、`check-deps.sh`、koke-render の許可の reason の文が変わった。テストのプールを memfd にし、切り詰めの試験を足したので、testkit と kokewm-core の `Cargo.toml`(`tempfile` を testkit の feature から dev-dependencies へ、rustix の `param` は dev-dependencies だけ)も変わった。m1a-plan.md 段階 5 の 12)
2. **S1 のゲートのテストは残す。** 決定 1 の例外(`crates/koke-gpu/tests/spike_gate.rs`、生の ash)は、段階 2 のドメインの API のテストで置き換える予定だった。しかし段階 2 の fast clear のテスト(`sample_fast_cleared_client_buffers_rc_ccs_and_cc`)は RC_CCS_CC の clear color のプレーンを確かめない(CPU で読むには mmap が要り、koke-render のテストは unsafe を持てない)。この主張を覆うテストができるまで、例外は残る。
3. **koke-gpu の unsafe の範囲の変化。** sync_file の種類の検査(`SYNC_IOC_FILE_INFO`、段階 2 の GPU-4)の ioctl は、許可済みの `sync` モジュールにある。dma-buf の fd の検査(`fstatfs`、`fstat`、`lseek`)は rustix の safe な API で、unsafe を増やさない。許可するモジュールの数(8 つ)は変わらない。

## 追記: M1a 段階 5(2026-10-01)

M1a 段階 5(m1a-plan.md 第 9 版の L1、L2 と逸脱 1、5、6)で、決定 6 と 9 に足したこと。草案で、CP5 で実装と照らして確定する。4 は、R の M3 の計測で「追記: M1a CP2」の 1 の見直しの条件を確かめた結果。5 は、4 の決定の実装で、決定 1 と 2 に例外を足す。

1. **終了でデバイスを本当に壊したかを確かめる(L1、決定 6)。**
   - koke-gpu に公開の `GpuDevice::destroy(self) -> Result<(), GpuDevice>` を足した(`pub(crate)` の `try_destroy` を置き換えた)。最後の持ち手で、GPU オブジェクトも残っていなければ(オブジェクトはすべてデバイスを持つ)、その場で壊して Ok を返す。診断には破棄のときのメッセージ(オブジェクトトラッカのリーク報告と、下の 2 の報告)が入る。他に持ち手があれば、Err でデバイスを返す。`GpuTestEnv::finish` と `SecondDevice` の Drop も、これで壊す。
   - kokewm の `Runtime::exit` は、ループのデータから runtime を取り出し、残り(バックエンドの出力と提示部)を捨てる。続く `Runtime::finish` は、出力単位の台帳を確かめた後、デバイスの持ち手を 1 つ複製して runtime を捨て、その持ち手を `destroy` する。他の持ち手はすべて runtime が持っていたので、Err なら、どこかがデバイスか GPU オブジェクトを持ち続けている(`ExitChecks::device_kept`)。
   - そのときは ERROR「the GPU device outlived the exit: something still holds it」を出し、終了の要約の行を `device=kept` にする(壊せたら `device=destroyed`)。`--census-check` のときは終了の検査の失敗で、census の失敗と同じ終了コード 3(`ExitStatus::CensusCheckFailed`。逸脱 5)。`--census-check` がなければ、終了コードは変えない。
   - 持ち手のリークは台帳では見つからない。台帳が数えるのは資源(`gpu.*` のキーの GPU オブジェクトなど)で、デバイスの持ち手ではない。持ち手だけが残ると、台帳は 0 に戻り、デバイスは壊されず、オブジェクトトラッカのリーク報告も 2 の報告も走らない。
   - `validation_errors` は `destroy` の後に読むので、破棄のときのメッセージと 2 の報告を含む。`device=kept` のときは含まない。
   - テスト: kokewm-core の GPU テスト `app::gpu_tests::the_exit_destroys_the_device`(正の場合。`device=destroyed`、validation 0、`ExitStatus::Success`)と `app::gpu_tests::a_device_handle_kept_past_the_exit_fails_the_exit_check`(負の対照。持ち手を 1 つ残すと、台帳は ok のまま、ERROR が 1 行、要約は `device=kept census=ok status=3`)。koke-gpu の `device::gpu_tests::destroy_returns_the_device_while_another_handle_keeps_it`。セッションのテストで唯一 `Runtime::exit` を直接呼ぶ(`SessionStop::conclude` を通らない)`app::nested::gpu_tests::buffers_held_by_a_frame_at_exit_pass_the_census_check` も、`device_kept` でないことを確かめる。
   - ERROR の行は e2e の `exit_check_failures` が拾い、tty_report は要約の `device=kept` を落とす。TTY の終了の経路は、`--census-check` で `ExitStatus::Success` を求める `app::tty::gpu_tests::tty_mode_presents_on_a_fake_scanout_and_exits_cleanly` が偽のスキャンアウトで通す(実機は U2)。
2. **gpu-allocator に残った割り当てを誤りとして数える(L2、決定 6 と 9)。**
   - 決定 6 の「gpu-allocator のリーク報告」は、段階 4 までは gpu-allocator 自身が Drop で `log` に出す WARN だけで、どこにも数えられなかった。allocator の Drop は残ったブロックを黙って解放するので、validation も何も言わない。
   - 最後の `DeviceShared` の Drop は、`vkDeviceWaitIdle`、`take_all`、自分のオブジェクト(スロットの semaphore、コマンドプール、共有のパイプラインレイアウトとサンプラ、timeline semaphore)の破棄の後、allocator を落とす前に、gpu-allocator 0.28 の `generate_report()` を取る。割り当てが残っていれば、id_name `koke-gpu-allocator-leak` の ERROR「N allocation(s) of B bytes were not freed before the device was destroyed」を `Diagnostics::report_error` で数える。その後に allocator、論理デバイス、instance の順に壊す。
   - `report_error` は debug messenger を通らないので、validation の有無によらず `error_count()` に入る。ログは validation のメッセージと同じ形(`ERROR koke_gpu::validation: koke-gpu-allocator-leak: …`)。
   - 結果: GPU テストの `finish` が落ちる。kokewm では要約の `validation_errors` に入るが、終了コードに効くのは `--validation fatal` のときだけ(終了コード 2。逸脱 6)。`--census-check` は台帳とデバイスだけを見るので、これを覆わない。受け入れの解析は `validation_errors=0` を求める(tty_report はセッションの実行の要約で)。
   - テスト: koke-gpu の crate 内の GPU テスト `device::gpu_tests::an_allocation_left_at_destruction_is_an_error`(負の対照。環境のデバイスの `pub(crate)` の allocator から 2 つ確保して 1 つだけ解放すると、報告は 1 件で「1 allocation」)と `device::gpu_tests::an_allocation_left_without_validation_is_an_error`(validation のないデバイスでも 1 件)、GPU なしの `diagnostics::tests::an_error_koke_gpu_reports_counts_without_a_messenger`。公開のフックは足していない。
3. **決定 9 の例外(段階 5)。**
   - **計測は validation を切る(逸脱 1)。** `GpuTestEnv::for_timing(test)` は `new` と同じで、validation だけを切る(`Validation::Off`。layer も debug messenger も作らない)。枠(`GpuSlot`)、台帳と fd の基準線の検査、`finish` は `new` と同じで、`finish` は 2 の allocator のリークも数える。使うのは、koke-render の `#[ignore]` の `measure_4k_fp16_frame` と、その自己テスト `testing::env::gpu_tests::for_timing_opens_the_device_without_validation`(koke-gpu の crate 内の GPU テスト。validation のないデバイスを開いて閉じるだけで、`scripts/check-gpu.sh` で毎回走る)だけ。計測したシーンの正しさは、validation 付きの既存のテストが見る。
   - e2e で `Launch::validation`(既定 `fatal`)を `off` にするのは、`#[ignore]` の `nested_pacing_p2_latency` だけ(`--census-check` は残す)。
   - **環境のデバイスとは別に `GpuDevice::open` するテスト**(決定 9 の最後の項目の例外)。どれも先に `GpuTestEnv` を作り、その枠の下で、同じノードに自分のデバイスを開き、そのデバイスの validation の数を自分で確かめる。
     - koke-gpu の `tests/gpu_tests.rs`(段階 5 の前から): `busy_when_all_slots_in_flight`(スロット 2 つのデバイス)、`resources_of_another_device_are_refused`(別のデバイスの資源)。`open_unknown_node_fails_with_reasons` は `/dev/null` を開こうとして `OpenError::NoSuitableDevice` を確かめるだけで、デバイスはできない。
     - koke-gpu の `device::gpu_tests::an_allocation_left_without_validation_is_an_error`(段階 5。validation のないデバイス)。
     - kokewm-core の `app::gpu_tests::the_exit_destroys_the_device` と `app::gpu_tests::a_device_handle_kept_past_the_exit_fails_the_exit_check`(段階 5。`runtime_of_its_own`)。環境は自分のデバイスの持ち手を持ち続けるので、環境のデバイスでは終了の `destroy` がいつも `device=kept` になる。
   - kokewm-core のセッションのテスト(`app::nested::gpu_tests`、`app::tty::gpu_tests`)は、段階 3 と 4 から `GpuTestEnv` を作らず、`GpuSlot::acquire()` で枠だけを取る。デバイスはモードが本番と同じ `GpuDevice::open` で開き、validation はテストごとの `--validation` による。決定 9 との照合は M1a の完了のときに行う。(2026-10-01、ユーザーの決定で直した: セッションの試験は既定で `--validation fatal` になり、試験だけの `testkit::ValidationGate` が、デバイスの破棄の後に数えたメッセージが 0 であることを全 47 本で確かめる。本物のメッセージは 0 件だった。門が働くことは `app::tty::gpu_tests::a_validation_gate_dropped_before_the_device_fails_the_test` が確かめる。)
4. **shm の読みの計測と、「追記: M1a CP2」の 1 の見直しの条件(M3、2026-10-01)。**
   - R(m1a-plan.md 段階 5 の 3 の 5)で、CP5 の候補の木 `bdd7e79b1a40-e3b0c44298fc-e3b0c44298fc` の `#[ignore]` の `vk_smithay::renderer::shm::tests::measure_proc_self_mem_read_4k` を release(debug assertions off)で回した。3840x2160 の ARGB8888 の 1 面(33,177,600 バイト)を 50 回読んだ中央値で、`PoolMemory`(`/proc/self/mem`)は新しいバッファ(`copy_rows` と同じ)へ 9.635 ms、使い回すバッファへ 9.284 ms。「追記: M1a CP2」の 1 で退けた代替案(下の決定で採る)がする `copy_from_slice` は 5.573 ms と 2.310 ms。プールはテストのプロセスのヒープ。
   - 統合担当が M3 の後に書いた C のプローブ(gcc -O2)は、同じ 1 面を、ヒープのプールと、クライアントの wl_shm のプールのような共有の memfd の写像から 50 回ずつ読んだ。中央値は、`/proc/self/mem` の pread が 6.234–6.603 ms、自プロセスへの `process_vm_readv` が 3.325–5.624 ms、memcpy が 1.929–2.468 ms。プローブの「新しいバッファ」は、glibc が大きな塊の最初の free の後に mmap の閾値を上げるので、ほとんどが使い回しのヒープのメモリ(新しいページではない)。プローブの `/proc/self/mem` が Rust の M3 より速い理由は確かめていない。
   - `PoolMemory`(M3)の全面の損傷の 4K の 1 面の読み(9.284–9.635 ms)は、M1 の 4K の GPU のフレーム(`finish()` の戻りから fence まで p50 0.571–0.595 ms)の 10 倍を超え、144 Hz の予算(6.944 ms)も超えるが、60 Hz の予算(16.667 ms)には入る。プローブの `/proc/self/mem`(6.234–6.603 ms)は、10 倍は超えるが 144 Hz の予算の内。
     - TTY は DP-2 を 4K60 で駆動する。60 Hz に入るのは、TTY の既定のスケール 1 で出力を覆う面(M3 の 1 面と同じ 3840x2160)について。
     - スケール 1.5(U2 の `scale150` の `--tty-scale 1.5` と、ユーザーのデスクトップの DP-2)ではクライアントは ceil(1.5) = 2 で描くので、出力を覆う面は 5120x2880(M3 の 1 面の約 1.78 倍)。その全面の損傷の `PoolMemory` の読みは約 17 ms と見積もる(M3 を画素の比で伸ばしたもので、測っていない): 新しいバッファ(本番の `copy_rows` と同じ)へ 17.1 ms で、60 Hz の予算も超える。使い回すバッファへも 16.5 ms で、予算のほぼすべて。
     - M1a のセッションで shm のクライアントに関わる取りこぼしは見ていない。ただし、M1a のセッションの shm のクライアント(S3a の weston-simple-shm は毎フレーム描いて取りこぼし 0、S3 の foot はアイドル)は、4K の 1 面の全面の読みに当たるもの(スケール 1.5 の 5120x2880 も)を描き続けてはいない。
   - **決定(2026-10-01、ユーザー): 今、代替案に切り替える。** shm のプールの読みを、`/proc/self/mem`(`PoolMemory`)から、「追記: M1a CP2」の 1 の検討した代替案(kokewm-core の `vk_smithay::renderer::shm` に置く、監査した unsafe の copy 1 か所。決定 2 の例外)に替える。実装は新しい CP5 の候補で。追記する。
     - 「追記: M1a CP2」の 1 の見直しの条件は 4K の計測と P2 の遅延の計測を挙げるが、M1 のシーンは koke-render の GPU のテクスチャで、P2 のクライアントは vkcube(dmabuf)なので、どちらも shm の経路を通らない。そこで条件は M3(と M1a のセッションの観察)と、上のスケール 1.5 の見積りで確かめた。
     - 同じ日の最初の答え(「マイルストーン M2 で見直す」)は、スケール 1 でだけ成り立つ前提の上のもので、上の見積りを前提に尋ね直して置き換えた。
     - 新しい候補の木で、当たる R の項目(M3 と、shm のクライアントの foot を動かす開閉 50 回)をやり直す(m1a-plan.md 段階 5 の 9 の 13)。
   - 代替案の測った費用(尋ねたときの根拠):
     - 「追記: M1a CP2」の 1 の監査した unsafe の copy(`copy_from_slice` や memcpy がすること): 使い回すバッファへは、M3 の `copy_from_slice` で 2.310 ms、プローブの memcpy で 1.929–2.468 ms。今の `copy_rows` のように読みごとに新しいバッファへ写すなら、M3 の `copy_from_slice` で 5.573 ms(プローブの「新しいバッファ」はほとんど使い回しなので、これに当たらない)。memcpy に近い費用は、写し先を使い回すときの値。
     - unsafe を足さない別の道として、nix の safe な `process_vm_readv`(nix 0.31.3 は kokewm-core がすでに依存している。今の features は signal だけで、使うには uio が要る): プローブで、クライアントの wl_shm のプールのような共有の memfd から 5.067–5.624 ms、ヒープから 3.325–3.696 ms。選ばなかった。
   - マイルストーン M2 で入るクライアントの fractional-scale で、DP-2 のクライアントの画素も減る(今は ceil(1.5) = 2 で描く。m1a-plan.md 段階 5 の 7)。
   - 証拠: [docs/research/evidence/m1a-acceptance/](../research/evidence/m1a-acceptance/README.md)(M3 の出力と C のプローブ)。
5. **4 の実装: 監査した unsafe の shm の写し 1 か所(決定 1 と 2 の例外、2026-10-01)。**
   - 4 のユーザーの決定(「追記する」)のとおり、新しい ADR にせず、「追記: M1a CP2」の 1 が検討した代替案を、決定 1 と 2 の例外としてここに足す。CP5 の候補 2 の実装(決定は m1a-plan.md 段階 5 の 9 の 13、記録は段階 5 の 12)。
   - **許可**: kokewm-core の `ShmBuffer::copy_rows`(`src/vk_smithay/renderer/shm.rs`)の宣言だけに `#[allow(unsafe_code, reason = "ADR-014: the one audited copy out of a client's shm pool")]` を付けた。`mod shm;` には付けない(テストのモジュールまで覆うため)。koke-render の `PipelineKind::shaders` と同じ形で、`unsafe fn` は作らない。
   - **写し方**: `with_buffer_contents` の閉包の中だけで写し、プールのポインタは閉包の外に出ない。
     - `span` は、バッファ全体がプールの中にあり、行が stride に収まり、行の範囲が高さの中にあるときだけ、プールの中の位置と長さを `(usize, usize)` で返す。panic しない(逆向きの範囲 `2..1` も None)。
     - 閉包はその場で `start + len <= pool_len` を確かめ直す(健全さを `span` の算術に預けない)。Smithay の作成時の検査(`SU/src/wayland/shm/handlers.rs:139`)にも頼らない。
     - 書き先は新しい `Vec` で、範囲の前の行はゼロ、写す `len` バイトは `spare_capacity_mut().get_mut(..len)` で確かめた空き容量。`len` が 0 なら写さず、ゼロの行だけを返す。(2026-10-07、M2 の w8 で変えた: 書き先は `rows` の行の `len` バイトだけで、範囲の前の行を持たない。アップロードは koke-render の `update_texture_rows` と koke-gpu の `stage_upload_rows` に最初の行を渡す。unsafe のブロックと許可は変えない。4K のバッファの下端のダメージで、ゼロ埋めとそのページフォルトの約 1 ms がなくなった)
     - unsafe のブロックは 2 つで、どちらも操作 1 つ: `pool.wrapping_add(start)` から空き容量への `ptr::copy_nonoverlapping` と、`Vec::set_len`。それぞれに `// SAFETY:` を書いた。写しの前後に `compiler_fence(SeqCst)` を置き、写しを Smithay の守りの設定と解除の外に動かさない。
   - **安全の条件**(`// SAFETY:` の要約):
     - `pool` と `pool_len` は `with_buffer_contents` が閉包に渡したもので、閉包が戻る前に、同じスレッドで使う。Smithay は閉包の間プールの読みのロックを持つので(`SU/src/wayland/shm/pool.rs:107`)、写像は動かない。
     - 範囲は直前の検査で `0..pool_len` の中。書き先は新しい割り当てで、プールと重ならない。
     - クライアントがファイルを切り詰めていれば、写しは SIGBUS を起こす。Smithay の守り(このスレッドの、このプールのアドレスだけ)がプールに無名のゼロのページを写像し、写しは終わる。`with_buffer_contents` は閉包の後に `BadMap` を返し、写したものは捨てられる。守りはスレッドに局所なので、写しを別のスレッドに移してはいけない。
     - 閉包の中では panic しない(`?`、`checked_*`、`get_mut` だけ)。Smithay は巻き戻しのときに守りを戻さない。
     - 同時の書き込みは別のプロセスからで、Rust のメモリモデルの外。プールへの参照は作らず、元は 1 回だけ読む(読み直しも比べもしない)ので、同時の書き込みは画素を途中の値にするだけ。`u8` に不正な値はない。
     - ポインタが閉包の間だけ有効なことと、SIGBUS の守りがあることは、Smithay の shm の文書にある(`SU/src/wayland/shm/mod.rs:91-96`、`:238-241`)。閉包の間の読みのロックは、文書にしたポインタの有効さを Smithay が保つ仕組みにあたる。守りがスレッドに局所であることと、巻き戻しで戻さないことは、文書にした契約の外の内部(`SU/src/wayland/shm/pool.rs:42`、`:103-134`)に頼る。
     - Smithay の rev を上げるとき(ADR-002 の決定 2 の、rev の更新だけのコミット)は、この文書(`SU/src/wayland/shm/mod.rs:91-96`、`:238-258`)と内部(`pool.rs:42` のスレッドに局所の守り、`:103-134` の `with_data` の読みのロックと、巻き戻しで戻さないこと)を、`copy_rows` の `// SAFETY:` と照らして読み直す。
   - **`slice::from_raw_parts` にしなかった理由**: 「追記: M1a CP2」の 1 の代替案は、スライスを作ってすぐ写すと書いた。しかし `with_buffer_contents` の契約は、クライアントが書き換える間にプールへの参照やスライスがあれば未定義動作とする(`SU/src/wayland/shm/mod.rs:238-241`)。クライアントはいつでも書けるので、短い間のスライスも作らず、参照のない生の写しにした。
   - **volatile や atomic の写しにしなかった理由**: 安全の条件の同時の書き込みの項(書き込みは別のプロセスから、元を 1 回だけ読む、`u8` に不正な値はない)で足りる。要素ごとの volatile の読みはベクトル化を妨げ、まとめて写す volatile の intrinsic は stable でない。バイトごとの atomic の写し(RFC 3301)も stable でなく、整列した atomic の読みは、プールの中の位置(`start`)の整列が保証されないので使えない。
   - **監査の lint**: kokewm-core の crate の根に `#![deny(clippy::undocumented_unsafe_blocks, clippy::multiple_unsafe_ops_per_block)]` を足した(決定 1 の koke-gpu の lint のうち clippy の 2 つ)。kokewm-core に他の unsafe はない。
   - **`scripts/check-deps.sh`**: koke-gpu の外の `unsafe_code` の許可は、ちょうど 2 か所で、どちらも関数の宣言に直接付いたものを 1 回だけ許す: koke-render の `PipelineKind::shaders`(`src/plan.rs`)と、kokewm-core の `ShmBuffer::copy_rows`(`pub(super) fn copy_rows(` に付いたもの)。同じファイルのもう 1 つの許可も、`mod shm;` の宣言への許可も落ちる。koke-render の reason の文は「the one site outside koke-gpu」をやめ、"ADR-014: vouches for the committed SPIR-V" にした。
   - **消したもの**: `PoolMemory`、`VkSmithayError::ProcessMemory`、`VkRenderer` の `pool_memory` の欄。`VkRenderer::new` は失敗しなくなり(`-> Self`)、呼ぶ所 8 か所の誤りの扱いを消した。shm の読みは `/proc` に依存しない。
   - **振る舞いの変化**: プールを切り詰めたクライアントは、これまで毎フレームの WARN と `BadMap` で接続を保った。これからは写しが `BadMap` になり、Smithay がクライアントに `wl_shm.invalid_fd`(「Bad pool size.」)を送って切る(`SU/src/wayland/shm/mod.rs:250-256`)。切断が処理されるまで、そのプールはゼロとして読まれる(1 フレームはゼロを上げうる)。
   - **テスト**(kokewm-core の lib。GPU なしで、`#[ignore]` のほかは `scripts/check.sh` で走る):
     - `vk_smithay::renderer::shm::tests::a_truncated_pool_is_bad_map_and_the_client_is_told`(新): Pattern のプールを 2 ページに切り詰める(写しはその途中で落ちる)。新しいファイルの終わりより前の行 `0..2` は写せ、`0..48` は `BadMap` で、クライアントの次の roundtrip は `wl_buffer` への `wl_shm.invalid_fd` のプロトコルエラーで失敗する。古い木(`/proc/self/mem`)で、プロトコルエラーの主張が赤になるのを先に見た。
     - `rows_of_a_client_buffer_are_copied` に `46..48` と `48..48`(長さ 0。すべてゼロ)を足した。
     - `a_buffer_is_copied_after_its_pool_grows`(新): `wl_shm_pool.resize` で大きくしたプールを Smithay は写像し直す。その後もバッファは同じに写り(写しの間でポインタを持ち越さない)、大きくしたプールの中でも、バッファの外の行 `47..49` は誤り。
     - `a_row_range_is_a_part_of_the_buffer` に `span(2..1) == None` を足した(古い `span` は引き算の桁あふれで panic し、赤を先に見た)。
     - `#[ignore]` の `measure_shm_copy`(`measure_proc_self_mem_read_4k` を置き換えた): 本番の `copy_rows` を、3840x2160 と 5120x2880 の `ShmContents::SizedPattern` のバッファ(memfd のプール)で、headless の `Fixture` を通して測る。目安に、ヒープのプールからの `copy_from_slice`(`vec![0; len]` へと、使い回すバッファへ)と、`with_capacity` + `extend_from_slice`。
     - testkit: `TestClient::truncate_shm_pool`、`TestClient::grow_shm_pool`、`ShmContents::SizedPattern { width, height }`。テストのプールはすべて memfd にした。
   - **変異**(写しの木で):
     - `copy_rows` が `span` の判定を使わない → 大きくしたプールの `47..49` で落ちる(手元の確かめ直しも消すと、`rows_of_a_client_buffer_are_copied` で落ちる)。
     - 写しを閉包の外(守りの外)に出す → 切り詰めのテストのプロセスが SIGBUS(signal 7)で落ちる。
     - `shm.rs` にもう 1 つの許可、または許可を `mod shm;` に移す → `check-deps.sh` が落ちる。
     - `set_len` の `// SAFETY:` を消す、または 2 つの操作を 1 つのブロックにする → clippy が落ちる。
   - **M2 に回すもの**: 使い回す書き先(割り当てをなくす。`copy_rows` の返り値の持ち主が変わる API の変更)と、koke-render のステージングのメモリへ直接写すこと(写しを 1 回減らす)。後者でも unsafe は kokewm-core に残せるが、koke-render と koke-gpu に閉包の形のステージングの API が要り、Smithay のプールのアクセス(読みのロックとスレッドの守り)の中でステージングを動かすことになる。5120x2880 の計測を見て考える。
   - **残り**(候補 2 のコミットの後、その木で):
     - (2026-10-01 に済んだ)許可を得て、`measure_shm_copy` と切り詰めのテストを release で回す(`with_data` は総称で kokewm-core の中で単相化され、`scripts/check.sh` の kokewm-core は最適化なしなので、守りの前提を最適化した写しでも確かめる)。開閉 50 回を 2 ホストで回す(foot は shm のクライアントで、clients.log のプロトコルエラー 0 の検査が、守りの誤った発動も捕まえる)。結果(候補 2 の木 `873ffe4dce5f-e3b0c44298fc-e3b0c44298fc`。デスクトップの普段の負荷の下。詳細は [docs/research/evidence/m1a-acceptance/](../research/evidence/m1a-acceptance/README.md) の「CP5 の候補 2 でのやり直し」):
       - `measure_shm_copy`(50 回の中央値): `copy_rows`(memfd のプールから、0 で埋めない新しいバッファへ)は 3840x2160 で 4.195 ms、5120x2880 で 8.368 ms。4K は 144 Hz の予算(6.944 ms)の内、5120x2880 は 144 Hz を超えて 60 Hz の予算(16.667 ms)の内。4 の `PoolMemory` の 9.635 ms(4K、新しいバッファ)と、5120x2880 の見積り約 17 ms(測っていない)より短い。ただし同じ条件の比べではなく、差を読み方の切り替えだけに帰せない: 4 の M3 とこの計測の目安はヒープのプールを読み、4 の M3 の新しいバッファは計時の中で 0 で埋めた `vec![0; len]` だった(書き先が `copy_rows` に近い目安は `with_capacity` と `extend_from_slice` で、4.718 ms と 7.526 ms)。ヒープの目安どうしでは、どちらの大きさでも新しいバッファへの写しが、使い回すバッファへの `copy_from_slice`(2.781 ms と 4.876 ms)より長い。その差の内訳は測っていない。上の「M2 に回すもの」の使い回す書き先は割り当ての側を除くと見込むが、それで memfd のプールからの `copy_rows` がどれだけ短くなるかは測っていない。
       - release の shm のテスト 6 本が通った(切り詰めのテストを含む)。最適化した写しでも、写しの SIGBUS は守りが受けて `BadMap` になり、クライアントは `wl_shm.invalid_fd` で切られる。
       - 開閉 50 回は 2 ホストとも通り、終了の要約は `exit status=0 gpu=idle census=ok validation_errors=0 clients_terminated=0 device=destroyed`、clients.log のプロトコルエラーは 0(守りの誤った発動はない)、許可リストの外の WARN / ERROR は 0。
     - G5(新しい unsafe の経路もレビューに入れる)、U1、U2。U2 の `scale150` と U1 の DP-2(スケール 1.5)は、新しい写しをスケール 1.5(クライアントは 2 で描く)で動かす初めての実機の回。ただし、そこの shm のクライアントは既定の大きさの foot だけで(`--config=/dev/null` なので初めの窓の大きさは foot の既定。kokeWM は最初の configure で大きさを決めず、最大化もせず、M1a の TTY とネストには入力がない)、5120x2880 の面は読まない。5120x2880 の読みを測るのは `measure_shm_copy` だけ。
     - U1 と U2 の解析で、Smithay の debug の「SIGBUS caught on access on shm pool」(target は `smithay::wayland::shm::pool`)とクライアントの `invalid_fd` を探す。U1(`nested-run.sh`)の既定の `KOKEWM_LOG` は `debug` で、この行を含む。U2 のために、`tty-run.sh` の既定のフィルタに `smithay::wayland::shm=debug` を足した(CP5 の候補 2。Smithay のこのモジュールの debug は、この行と「SHM pool resize failed」だけで、増えるログはない)。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B1 と B2 の指摘を、直しの波 1 で直した。決定は変えない。決定 4 の検査を足し、決定 6 と「追記: M1a 段階 5」の 5 の文をはっきりさせ、決定 3 の safe な API に外部の入力の待ちの印を 1 つ足す。ステータスは変えない(マージのときに、後に回した M1a の ADR と一緒に照合して確定する)。

1. **upload の矩形は重ならない**(決定 4 の `Submission::upload` の箇条に足す。B1-02)。
   - 1 回の upload の矩形は、1 回の `vkCmdCopyBufferToImage` の region になる。region は texel を 2 度書いてはいけない(VUID-vkCmdCopyBufferToImage-pRegions-12483)。`GpuDevice::stage_upload`、`stage_upload_rows`、`Submission::upload` は、空でない矩形の組が交われば `ContractError::OverlappingRegions` で断る。辺で接するだけの矩形は通す。組の検査は O(n²) で、n は上の層が抑える。
   - Smithay は damage の矩形を union しない(同じ commit の中の重なりも、`damage_since` がつなぐ commit の重なりも残る)。どの shm のクライアントからも普通に届き、staging も矩形の面積の和で上限がなかった。koke-render の `PendingUploads::stage` が、先に damage を互いに素な矩形にする(`upload_rects`: 各矩形から先の矩形を引いた片。片が 16 を超えたら damage の外接矩形 1 つ)。staging は damage の union の面積で、テクスチャの大きさを超えない。
   - `Renderer::update_texture`(と `update_texture_rows`)の damage は重なってよい。代わりに、bytes は damage の外接矩形の画素も持つ(片の多い damage は外接矩形ごと上がる)。kokewm-core の `import_shm` は damage の行を全幅で写すので、これを満たす。
   - validation layer(1.4.363)はこの VUID を検査しないと見られるので、validation の 0 件には頼らず、koke-gpu の GPU の試験と koke-render の試験(純粋と GPU)で固めた。
2. **シェーダの interface の検査を広げた**(決定 4 の `create_pipeline` の箇条。B1-03、B1-04、B1-06)。
   - push ブロックの行列の大きさ: column-major は `MatrixStride × 列`、row-major(メンバーの RowMajor)は `MatrixStride × (行 − 1) + スカラー × 列`(spirv-val と同じ数え方)。前は row-major を小さく数え、128 B の上限(VUID-VkGraphicsPipelineCreateInfo-layout-10069)と draw の push の長さを見誤った。RowMajor を断る形はとらなかった(HLSL や DXC 由来の SPIR-V が普通に使う)。
   - 段の間の照合(「頂点の段の出力とフラグメントの段の入力が、Location と型で一致する」)は、Location と Component(付けなければ 0)と型で照らす(VUID-RuntimeSpirv-OpEntryPoint-08743)。interface block のメンバーが自分の Location か Component を持てば(配列と入れ子の struct の中も)、断る。照合の鍵がメンバーの置き場を表せないため。
   - フラグメントの段の出力は、Location 0、Component 0、Index 0(blend の第 1 の入力)の float の vec4 ちょうど 1 つ。共有のパイプラインは dual-source blend を使わないので、Index 1 の出力では attachment 0 の値が定まらない。
   - `ShaderCode` の前提(spirv-val に通る)は変えず、検査は決定 3 の多層の防御のまま。見本のシェーダ(規則を 1 つ破るか、境界の値を固定するもの)を `crates/koke-gpu/shaders/contract/` に 11 本足した。今の kokeWM のシェーダに行列の push、Component、Index はない。利用者のシェーダ(m3-plan 13.5)の前に門を正しくしておくための直し。
3. **ロストの後の `begin_submission`**(決定 6 の「`begin_submission` は、完了したスロットをブロックせずに回収し」に足す。B1-07 の前半)。
   - timeline が読めなければ、その誤りを返してスロットを取らない。ロストの後は、空きのスロットがあってもなくても `GpuError::DeviceLost`。前は Busy を返すか、ロストしたデバイスに記録して submit で初めて失敗した。決定 5 の「ロストの後はスロットを再利用しない」と合う。
   - Codex の指摘の後半(コマンドバッファの reset の失敗がロストの旗を立てない)は取り下げた。`vkResetCommandBuffer` は DEVICE_LOST を返さない(vk.xml、registry 1.4.363)。
4. **shm の写しの前の検査と確保**(「追記: M1a 段階 5」の 5 の「写し方」に足す。B2-01)。
   - `import_shm` は、初回でも cached の道でも、プールを読む前に `ShmBuffer::check_copy` を通す。寸法が `GpuDevice::max_texture_size()`(open のときに、各 `ImageFormat` の SAMPLED | TRANSFER_DST、OPTIMAL の `maxExtent` の最小を読む)を超えるか、写す行のバイトがその最大のテクスチャを詰めた大きさを超えれば、`VkSmithayError::ShmTooLarge`。Smithay は `wl_shm` のバッファの大きさに上限を置かないので、前は最大 2 GiB を写してから koke-gpu の `image::create` で断り、描くたびにそれをやり直した。クライアントは切らない。
   - 書き先の確保は `Vec::new()` と `try_reserve_exact` で、失敗は `VkSmithayError::ShmAllocation`(abort しない)。閉包の中で panic しない性質は保つ。
   - unsafe のブロック(写しと `set_len`)、許可の置き場、`// SAFETY:` の前提は変えていない。
   - 1 行あたり `width × bpp` だけを写して stride の増幅をなくすことは、M3-0 の Z4 に回した(m3-plan 5 章)。
5. **外部の入力の書き手の待ちと、書き手を呼び手が待つ import**(決定 3 と 4。B1-01 と、その統合のレビューでの改め)。
   - `Submission::render` は、Sampled で import した外部の入力の書き手(implicit の WRITE の fence。`EXPORT_SYNC_FILE(READ)`)を、外部の描画先の fence と同じく記録の前に待つ(ADR-015 の追記「M2 の Codex の見直し」の 1)。前は待たず、`lib.rs` の「暗黙の Vulkan の契約は実行時に検査する」と決定 3、4 に反した(FOREIGN からの取得が、外部の書き手の後に並ばない)。
   - `GpuDevice::import_awaited_dmabuf`(Sampled だけ)は、呼び手がその BO の書き手をもう待ち終え、持ち主が sample されうる間は書かないと述べる import を作る(`ForeignImage::writers_awaited`)。kokeWM は commit ごとに 1 回 CPU で待ち、その後のフレームは wl_buffer の約束(クライアントは release まで書かない)に頼る。これは `lib.rs` の「暗黙の契約は実行時に検査する」への、呼び手が選ぶ例外である。`render` はその入力の書き手を待たない。描画先と `copy_to_host` の元は、印があっても待つ。既定の `import_dmabuf` は印を付けない。kokewm-core はクライアントの dmabuf をこの印つきで import する(pre-commit の blocker が待つので。理由は ADR-015 の同じ追記)。
   - 印は safe な API にし、unsafe な fn にしない(決定 3 の例外を増やさない)。待っていない書き手や、sample の最中に書く書き手がいれば、パスが読むのは書きかけの画素で、害はその BO の中身にとどまり、プロセスのメモリ安全には触れない。koke-gpu の GPU の待ちでも、`EXPORT_SYNC_FILE` と submit の間に書く外部の書き手は除けない(uAPI が非原子的と書く)ので、この待ちはもともと safe な API の前提ではない。違反がドライバの中の未定義動作になりうる `ShaderCode::from_validated_words` とは、ここが違う。この理由は `import_awaited_dmabuf` の doc comment に書いた。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、決定と各追記(M1a CP2、M1a 段階 5、M2 の Codex の見直し)を、ブランチ `m2` の 96b6baf のコードと照らした。後に回した M1a の完了の照合(この ADR を草案のままにしていたもの)も、ここで一緒に行った。決定は変えない。食い違いは、決定の列挙が後のマイルストーンで足したものを含まないことと、予定がずれたことだけで、ここで直す。

1. コードのとおりだったもの: koke-gpu の crate の根の `#![deny(unsafe_code)]` と 3 つの lint、許可した 8 つのモジュールの宣言(`pub mod testing` には付けない)、純粋な 6 つのモジュール、S1 のゲートの試験の例外(`tests/spike_gate.rs`。追記 M1a CP2 の 2 のまま残る)、koke-gpu の外の許可 2 か所(koke-render の `PipelineKind::shaders` と kokewm-core の `ShmBuffer::copy_rows`。`scripts/check-deps.sh` が各 1 回だけ許す)と kokewm-core の crate の根の clippy の 2 つの lint、公開の unsafe fn は `ShaderCode::from_validated_words` だけ、`testing::check_shader` / `check_shader_pair` / `committed_shader`、`Rc<DeviceShared>` と retire、`begin_submission` の Busy と DeviceLost、`vkDeviceWaitIdle` は `DeviceShared` の Drop だけ、デバイスを開いたスレッドでの破棄の `debug_assert`、dedicated の確保、`Validation` の 3 つと `VK_EXT_layer_settings`、空の `VALIDATION_ALLOWLIST`、kokewm の `max_in_flight` の 4、`GpuDevice::destroy` と終了の `device_kept`、`koke-gpu-allocator-leak`、`copy_rows` の写し方(閉包の中、操作 1 つずつの 2 つの unsafe のブロック、`compiler_fence`、`check_copy` と `try_reserve_exact`)、自プロセスの環境を変えないこと、形式表の `read_exact_at`、各追記の試験の名前。
2. **公開のエラーの型**(決定 3): 挙げた 6 つのほかに、`ContractError::InvalidShader` が運ぶ `ShaderContractError`(M1a CP1 から)と、`OpenError::NoSuitableDevice` の理由の `Unsuitable` がある。どれも koke-gpu の型で、外部の型は `std::io::Error` だけのまま。
3. **契約のエラー**(決定 4): `TargetIsInput` は、同じハンドルのほかに、同じ dma-buf の BO の別の import も描画先と入力の重なりに数える(M1a 段階 2 の GPU-5)。決定 4 に挙げたもののほかに、`AliasedImport`(ある submit で書いた BO の別名。ADR-015)、`EncodeTarget`(PQ の encode に 10bit より浅い描画先。M1b の R1、ADR-008)、`OverlappingRegions`(上の「M2 の Codex の見直し」の 1)がある。
4. **子プロセスの起こし方**(決定 2 の「子プロセスは nix の safe な `posix_spawn` で起動する」)。kokeWM が起こすクライアントとサービス(`--run`、監督するサービス、バインドのプログラム)は、今も `app::launch` の `posix_spawn` / `posix_spawnp`(ADR-020)。M2 で、短い補助のコマンドを std の `std::process::Command` で走らせる所が 2 つ入った: fcitx5 の起動の前の `busctl`(`app::ime_service`)と、環境の import の `systemctl --user` と `dbus-update-activation-environment`(`app::env_import::user_managers`)。どちらも safe な API で `pre_exec` を使わず、期限を過ぎれば SIGKILL で止める。kokewm-core に unsafe がないこと(決定 2 の本体)は変わらない。std の `Command` は親の信号マスクを継ぐ(Rust 1.98 の std は子の信号マスクを戻さない)ので、この 2 つの子は、kokeWM がブロックした SIGINT、SIGTERM、SIGHUP、SIGCHLD をブロックしたまま走る。決定 2 の文をこの補助のコマンドにも求めるかは、ユーザーの確認を待つ。
5. **計測で validation を切るもの**(追記 M1a 段階 5 の 3 の「計測は validation を切る(逸脱 1)」)。
   - `GpuTestEnv::for_timing` を使うのは、段階 5 の 2 つ(`measure_4k_fp16_frame` とその自己テスト)のほかに、M1b の G2 と G-R3 の `#[ignore]` の計測 `measure_delay_iterations_per_ms` と `measure_split_4k`(koke-render)。
   - kokewm-core のセッションの試験で `--validation off` を渡すのは、M1b の G-R4 の `#[ignore]` の計測 `app::tty::gpu_tests::split_cost::measure_split_render_to_commit_4k` の 3 回のうちの 1 回だけ(残りの 2 回は `fatal`)。split の取りこぼし 0 は、この validation なしの計測で受け入れた(m1b-plan 14.8 のユーザーの決定)。
   - e2e で `off` にするのは、今も `nested_pacing_p2_latency` だけ。
   - どれも段階 5 の 3 と同じ種類(`#[ignore]` の計測)で、同じ操作の正しさは validation 付きの試験が見る。
6. **予定がずれたもの**
   - 「結果」の「デバイスロストからの復帰(レンダラの作り直し)は M2 に回し」: M2 では入れなかった(m2-plan 3 の 41)。M2 でも、デバイスロストは `Stop::Fatal` で終了コード 1(`app::nested`、`app::tty`)。復帰は M3-0 の Z2 で作り、ADR-021 に書く(m3-plan 5 章)。
   - 追記 M1a 段階 5 の 5 の「M2 に回すもの」(使い回す書き先と、koke-render のステージングへ直接写すこと): M2 では入れなかった(M2 の w8 は、damage の行だけを写すことにした。同じ 5 の「写し方」の 2026-10-07 の注)。M3-0 の Z4 に回した(m3-plan 5 章)。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

照合の追記の 4 と 5 でユーザーに回したもの(案は git の外の `target/premerge/adr-status-proposal.md` の A7 と A8)に、ユーザーが推奨どおりに答えた(2026-10-09、「全部すすめで」)。決定は変えない。

1. **補助のコマンドは `app::launch` の `posix_spawn` に移す**(照合の追記の 4。A7 の (b)): `app::ime_service` の `busctl` と、`app::env_import::user_managers` の `systemctl --user` と `dbus-update-activation-environment` は、M3-0 で `app::launch` の `posix_spawn` で起こす(m3-plan 5 章の Z19)。子は ADR-020 決定 3 と同じく空の信号マスクで起こし、標準出力を読み、期限で SIGKILL して刈る。決定 2 の「子プロセスは nix の safe な `posix_spawn` で起動する」を、補助のコマンドにも当てる。Z19 までは std の `Command` のまま(safe な API で、期限で SIGKILL する。子は kokeWM のブロックした信号をブロックしたまま走る)。
2. **M1b の validation なしの計測は、承認済みの逸脱 1 に入る**(照合の追記の 5。A8): `measure_split_4k`、`measure_delay_iterations_per_ms`(koke-render)と、`app::tty::gpu_tests::split_cost::measure_split_render_to_commit_4k` の off の 1 回は、追記 M1a 段階 5 の 3 の「計測は validation を切る(逸脱 1)」と同じ種類として受け入れた。m1b-plan 14.8 の決定(split の取りこぼし 0 を validation なしの計測で受け入れた)は、この読みに立つ。

## 追記: M3-0(2026-10-09)

M3 実装計画(`docs/design/m3-plan.md` 第 1 版と 2026-10-09 の追記)の 3 の 18、4.1、4.3、4.4、5 章の Z11、C2、P5 と、14 章の F5、A1 に基づく。草案(2026-10-08、波 0。git の外の `target/m3-0/addenda.md`)を、Z11 でブランチ `m3` の b357d02 の木と照らして貼った。決定 1 と 2 に例外を 2 つ足す: koke-pipewire の FFI のモジュール `spa_fill` と、kokewm-core の `ShmBuffer::write_rows`。どちらもまだコードはなく、Z11 で入れたのは `scripts/check-deps.sh` の許可の表の行(計画の規則)だけ。M3 の C2(`write_rows`)と P5(`spa_fill`)の実装で、`// SAFETY:` と照らして確定する(2026-11-20 に確定した。J-8259)。検査の形は ADR-007 の M3-0 の追記 6。ステータスは変えない。

m3-plan 10 章がこの ADR に挙げる他の項目(作り直しとデバイスの世代、`mark_lost`、timestamp の query、Z19 の補助のコマンドの `posix_spawn`)は、この追記に入れない。Z2、Z3、Z19 のコミットで、ADR-021 などと一緒に追記する。作り直しと timestamp の query は koke-gpu の許可した 8 つのモジュール(決定 1)の中に置く想定で、9 つ目が要るならそのときにここへ足す。実行時のシェーダはまだ変えない(m3-plan 13.5)。

1. **なぜ unsafe が要るか**(F5)
   - PipeWire: kokeWM はキャプチャのバッファを自分で用意し、PipeWire のストリームに渡す(DMA-BUF を先に、memfd に落ちる。設計書 §6.5 の規則 4、m3-plan 3 の 18)。`add_buffer` の中で各 `spa_data` に type(`SPA_DATA_DmaBuf` か `SPA_DATA_MemFd`)、fd、`mapoffset`、`maxsize`、flags を書き、queue の前に chunk とメタデータ(header の seq、VideoDamage、Cursor、VideoTransform。§6.5 の規則 5、m3-plan 4.4 の `FrameMeta`)を書く。pipewire-rs 0.10 では safe に書けない:
     - `add_buffer` と `remove_buffer` のコールバックは生の `*mut pw_sys::pw_buffer` を受ける(`pipewire-0.10.0/src/stream/mod.rs:415-416`)。
     - `dequeue_raw_buffer` と `queue_raw_buffer` は `unsafe fn`(`:238-250`、`:256-268`)。safe な `Buffer` は `dequeue_buffer` からしか作れず(`from_raw` は `pub(crate)`。`buffer.rs:17-23`)、Drop で queue する(`buffer.rs:78-84`)。
     - libspa の `Data` は type、flags、fd の getter だけで setter がない(`libspa-0.10.0/src/buffer/mod.rs:65-82`)。chunk は `chunk_mut` で書けるが、chunk のポインタが null なら assert で panic する(`:106-112`)。
     - `Buffer::find_meta` は `&T` しか返さず(`pipewire-0.10.0/src/buffer.rs:41`)、メタデータの型は読む関数だけを持つ(`libspa-0.10.0/src/buffer/meta.rs`)。
   - shm への書き込み: grim、xdpw の shm の道、カーソルのセッション(C2)では、kokeWM が GPU から host-visible のバッファに読み戻した画素(koke-gpu の `Submission::copy_to_host` と `HostReadback::bytes`。`crates/koke-gpu/src/submit.rs:518, 1112-1127`)を、クライアントの shm のバッファに書く(m3-plan 4.3)。Smithay は `with_buffer_contents_mut` で、プールを生のポインタ(`*mut u8`)と長さだけで貸す(`SU/src/wayland/shm/mod.rs:276-283`)。

2. **`spa_fill`(koke-pipewire。決定 1 の例外)**
   - 許可: `crates/koke-pipewire/src/lib.rs` は crate の根で `#![deny(unsafe_code)]` と `#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks, clippy::multiple_unsafe_ops_per_block)]` を持ち、FFI のモジュールの宣言 `#[allow(unsafe_code)] mod spa_fill;`(`pub mod` でない)だけが unsafe を許す。koke-gpu と同じ形(決定 1)。unsafe のブロックにはすべて `// SAFETY:` を書く。`check-deps.sh` は、この宣言の許可を 1 回だけ通し、koke-pipewire の他のファイルや他のモジュールの許可、`pub mod spa_fill;` を落とす(Z11 で入れた。crate の根の lint はレビューで見る)。
   - 公開の API は safe: `VideoStream::attach(BufferId, BufferPlanes)`、`queue(BufferId, FrameMeta)` など(m3-plan 4.4)。生のポインタ、`pw_sys` と `spa_sys` の型、pipewire-rs の型は外に出ない。`spa_fill` の関数は `pub(crate)` で、`VideoStream` だけが呼ぶ。
   - `spa_fill` がすること(これだけ):
     - add: `add_buffer` の中で、その `pw_buffer` の `spa_buffer` の `datas[0..n_datas]` に、`BufferPlanes` の面ごとの type、fd、`mapoffset`、`maxsize`、flags(`SPA_DATA_FLAG_READABLE`)を書き、`pw_buffer` を `BufferId` に結ぶ。
     - remove: `remove_buffer` の中で結びを解く。fd は持ち主の表から落として閉じる。
     - queue: `dequeue_raw_buffer` で取った `pw_buffer` に、chunk(offset、stride、size、flags)と、交渉で付いたメタデータ(`SPA_META_Header` の seq と pts、`SPA_META_VideoDamage` の矩形、`SPA_META_Cursor` の位置と hotspot とビットマップ、`SPA_META_VideoTransform` の向き)を書き、`queue_raw_buffer` で返す。
   - 不変条件(`// SAFETY:` の要約):
     - **fd の寿命**: `spa_data.fd` に書いた fd は、`VideoStream` が `OwnedFd` で持つ(`BufferPlanes` が所有ごと渡す。生の fd を受けない)。PipeWire が `remove_buffer` を呼ぶか、ストリームを壊すまで閉じない。ストリームより長くは持たない。`VideoStream` の Drop は、PipeWire のストリームを先に切って壊し、その後に fd の表を落とす(フィールドの順で決める)。
     - **数と範囲**: `datas` には `n_datas` までしか書かない。`BufferPlanes` の面の数が `n_datas` と違えば書かず、`StreamError` にする(交渉した `SPA_PARAM_Buffers` の blocks と、DMA-BUF の修飾子の面の数がずれたとき)。`datas` や chunk のポインタが null なら書かない。
     - **メタデータ**: 大きさの決まったもの(Header、Cursor、VideoTransform)は `spa_buffer_find_meta_data` に型の大きさを渡し、null なら書かない(交渉で付かなかった)。VideoDamage は矩形の配列なので、`spa_buffer_find_meta` で `spa_meta` を取り、その `size` から求めた数までしか矩形を書かず、余りがあれば大きさ 0 の矩形で終わりを示す(読み手は配列の終わりか無効な項目で止まる。`/usr/include/spa-0.2/spa/buffer/meta.h:32`。pipewire-rs の `find_meta` も VideoDamage だけ `spa_buffer_find_meta` を使う。`pipewire-0.10.0/src/buffer.rs:48-55`)。Cursor のビットマップは、`bitmap_offset` からビットマップの終わりまでがメタデータの大きさの中に収まるときだけ書く。
     - **出どころ**: deref するのは、PipeWire がその呼び出しで渡した(`add_buffer`、`remove_buffer`)か、同じストリームの `dequeue_raw_buffer` が返した null でないポインタだけ。queue するのは `attach` で結んだものだけ(`queue_raw_buffer` の約束。`stream/mod.rs:256-268`)。`pw_buffer` のポインタは `spa_fill` の外に出さず、呼び出しをまたいで持つのは表のキーとしての値だけ(比べるだけで deref しない)。
     - **スレッド**: PipeWire のループは app がメインの calloop に fd で入れて回す(m3-plan 3 の 18)ので、コールバックはメインスレッドで走る。`VideoStream` は `!Send`(決定 6 のハンドルと同じ)。
     - **panic しない**: コールバックは pipewire-rs の `extern "C"` の関数から呼ばれ、そこでの panic はプロセスを止める。`spa_fill` は `get`、`checked_*`、`?` だけを使い、`unwrap`、添字、assert を使わない。libspa の `Data::chunk` と `chunk_mut` も(null で assert するので)使わない。
     - **共有のメモリ**: `spa_buffer`、`spa_data`、chunk、メタデータは PipeWire が作り、受け手のプロセスにも写るメモリにある。Rust の参照を作らず、生のポインタ(`&raw mut` と `ptr::write`)で整数のフィールドだけを書く。受け手が読むのは queue の後で、それより前の同時の読み書きは PipeWire の約束の外(Rust のメモリモデルの外)。
   - 試験:
     - e2e(専用の PipeWire と読み手。m3-plan 3 の 48、6.2): DMA-BUF と memfd の両方の道で、seq の抜けが 0、damage と大きさとカーソルのメタデータが読み手に届く(P5)。
     - 面の数が `n_datas` と違う交渉で `StreamError` になり、何も書かない。
     - キャプチャの開始と停止を繰り返した後に、kokeWM の fd の数が基準線に戻る(`/proc/self/fd`。koke-gpu の testing の `FdHistogram` と同じ考え)。
     - 変異(写しの木で): 面の数の検査を消すと落ちる。`check-deps.sh` の見本の違反は Z11 の試験 `dependency_rules`(ADR-007 の M3-0 の追記 6)。
   - 採らない案: memfd だけにする(m3-plan 3 の 18)。DMA-BUF を先にする §6.5 の規則 4 と合わない。PipeWire が memfd を用意して写す形でも、メタデータ(seq、damage、cursor、transform)の書き込みは `find_meta` が `&T` しか返さないので unsafe が残る(推論。m3-plan 3 の 18 は「memfd だけにして unsafe を避ける」と書くが、避けられない)。

3. **`ShmBuffer::write_rows`(kokewm-core。決定 1 と 2 の例外)**
   - 許可: `copy_rows` と同じく、関数の宣言だけに `#[allow(unsafe_code, reason = "ADR-014: the one audited copy into a client's shm pool")]`。置き場は `ShmBuffer` と同じ `crates/kokewm-core/src/vk_smithay/renderer/shm.rs`(案)。`unsafe fn` は作らない。kokewm-core の crate の根の lint(`clippy::undocumented_unsafe_blocks`、`clippy::multiple_unsafe_ops_per_block`。`crates/kokewm-core/src/lib.rs:5-8`)はそのまま。
   - 形(案): `write_rows(&self, buffer: &WlBuffer, rows: Range<u32>, src: &[u8], src_stride: u32) -> Result<(), VkSmithayError>`。`src` は `HostReadback::bytes` の行(行の間隔は `HostReadback::stride`)。行ごとに画素の部分(幅 × 4 バイト)だけを書き、クライアントの行の詰め物(stride の残り)は書かない。`ShmBuffer` は今 `pub(super)`(`shm.rs:35`)で、app の capture から呼ぶ口(vk_smithay の関数か可視性)は C2 で決める。`check-deps.sh` の許可の表は、Z11 で `copy_rows` と同じ `pub(super) fn write_rows(` を置いた。C2 で決めた宣言の形にちょうど合わせる。
   - 書き方: `with_buffer_contents_mut` の閉包の中だけで書き、プールのポインタは閉包の外に出ない。
     - 範囲は `copy_rows` と同じ `span`(バッファ全体がプールの中、行が stride に収まる、行の範囲が高さの中。panic しない)で決め、閉包の中で書く直前に、書く範囲の終わりが `pool_len` 以下かを確かめ直す。
     - 元の行は `src.get(..)` で長さを確かめた safe なスライス。足りなければ何も書かずに誤り。
     - unsafe のブロックは操作 1 つ: 行ごとの `ptr::copy_nonoverlapping(src_row.as_ptr(), pool.wrapping_add(dst), row_bytes)`(行のループの中の 1 ブロック)。前後に `compiler_fence(SeqCst)` を置き、書き込みを Smithay の守りの設定と解除の外に動かさない。`set_len` は要らない。
     - 書く前に `buffer.is_alive()` を確かめる(計画にない。推論)。wayland-server の `Resource::data` は、壊された resource でも手元の handle が持つデータを返す(`wayland-scanner-0.31.11/src/server_gen.rs:139-141` が生成するコード)ので、壊された `wl_buffer` にも `with_buffer_contents_mut` はプールを貸す。健全さには関わらない(プールは `ShmBufferUserData` が持つ限り写ったまま)が、クライアントが同じプールの同じ場所を次のバッファに使っていれば、その中身を壊すため。
   - 安全の条件(`// SAFETY:` の要約):
     - `pool` と `pool_len` は `with_buffer_contents_mut` が閉包に渡したもので、閉包が戻る前に、同じスレッドで使う。Smithay は閉包の間プールの書きのロック(`RwLock::write`)を持ち(`SU/src/wayland/shm/pool.rs:137-170`、ロックは `:143`)、`resize` も同じ書きのロックを取る(`:83-84`)ので、写像は動かない。
     - 書く範囲は直前の検査で `0..pool_len` の中。元は kokeWM のメモリ(koke-gpu の host-visible の写像か `Vec`)で、Smithay がプールに作った `MAP_SHARED` の写像(`pool.rs:260-270`)とは別の写像なので重ならない。
     - クライアントがファイルを切り詰めていれば、書き込みは SIGBUS を起こす。Smithay の守り(このスレッドの、このプールのアドレスだけ。`pool.rs:42`、`:323-344`)がプール全体に私的な無名のゼロのページを写像し(`nullify_map`。`:281-291`)、残りの書き込みはそこに入って捨てられる。`with_buffer_contents_mut` は閉包の後に `BadMap` を返し、クライアントに `wl_shm.invalid_fd` を送って切る(`SU/src/wayland/shm/mod.rs:288-296`)。kokeWM はそのフレームを failed にする。守りはスレッドに局所なので、書き込みを別のスレッドに移してはいけない。
     - 閉包の中では panic しない(`?`、`checked_*`、`get` だけ)。Smithay は巻き戻しのときに守りを戻さない。閉包の中で Smithay の shm のアクセス(`with_buffer_contents*`)を呼ばない(別のプールへの同じスレッドの再入は Smithay が panic にする(`pool.rs:149-153`)。同じプールへの再入は、その前に書きのロック(`:143`)で止まる)。
     - クライアントは同じプールを同時に読み書きしうる(別のプロセスで、Rust のメモリモデルの外)。プールへの参照やスライスは作らず(`SU/src/wayland/shm/mod.rs:276-279` の Safety の節)、書くのは `u8` だけで、kokeWM は書いた後に読み直さない。クライアントが `ready` の前にバッファに触れれば、途中の画素を見るだけ。
     - Smithay の上げ(M3-0 の Z1 と、その後の上げ)のときは、`copy_rows` と同じく(段階 5 の追記の 5)、文書(`with_buffer_contents_mut` の Safety の節)と内部(`pool.rs` の守り、`with_data_mut` の書きのロック、巻き戻しで守りを戻さないこと、`nullify_map`)を、`write_rows` の `// SAFETY:` と照らして読み直す。
   - 試験(kokewm-core の lib。GPU なしで、`copy_rows` の試験と同じ fixture と testkit の `TestClient::truncate_shm_pool`、`grow_shm_pool`):
     - 書いた行をテストのクライアントがプールから読むと同じ(memfd のプール。`46..48` と長さ 0 を含む)。行の詰め物は書かない。
     - 切り詰めたプールへの書き込みは `BadMap` で、クライアントは `wl_shm.invalid_fd` で切られ、プロセスは落ちない(release でも確かめる。段階 5 の追記の 5 の残りと同じ理由)。
     - 大きくしたプールの後も正しく書け、バッファの外の行は誤り。
     - `src` が短いと誤りで、何も書かない。
     - 壊した `wl_buffer` には書かない。
     - 変異(写しの木で): 書く直前の範囲の確かめ直しと `span` を消すと、大きくしたプールの試験で落ちる。書き込みを閉包の外に出すと、切り詰めの試験のプロセスが SIGBUS で落ちる。`is_alive` を消すと、壊した `wl_buffer` の試験で落ちる。shm.rs の 3 つ目の関数の許可で `check-deps.sh` が落ちることは、Z11 の試験 `dependency_rules` が見る。
   - 採らない案:
     - `/proc/self/mem` への `pwrite`(unsafe なし): 「追記: M1a CP2」の 1 の読みの逆。段階 5 の追記の 4 で、読みの側が 4K の 1 面で 9.3–9.6 ms と遅く(写しは 2.3–5.6 ms)、grim の 4K の全面でメインスレッドを止める。
     - nix の `process_vm_writev` で自プロセスに書く: safe な API だが、同じ危険(他のプロセスと共有するメモリへの書き込み)を unsafe の監査と `check-deps.sh` から隠す。
     - 別のスレッドで書く: Smithay の SIGBUS の守りはスレッドに局所(上の安全の条件)。

4. **他の書き込みと読み戻し(新しい場所を作らない)**
   - PipeWire の memfd の道の画素は、unsafe を足さない道で書く: kokeWM の memfd への `FileExt::write_at`、または PipeWire が写像した libspa の `Data::data()` の safe なスライス(`libspa-0.10.0/src/buffer/mod.rs:84-96`)。どちらにするかは P5 で決める(ADR-010 の草案と同じ)。既定は `write_at` と読む。`Data::data()` には 2 つの未確認の点がある:
     - kokeWM が `add_buffer` で fd を書く形(`PW_STREAM_FLAG_ALLOC_BUFFERS`。アプリが `add_buffer` で data を書く、`/usr/include/pipewire-0.3/pipewire/stream.h:481-483`)で、PipeWire が kokeWM の memfd を自分で写像して `data` を埋めるかは確かめていない(pipewire の C のソースは手元にない)。埋めなければ `Data::data()` は `None` で、この道はない。
     - `Data::data()` は、受け手のプロセスも写像するメモリへの `&mut [u8]` を作る(`libspa-0.10.0/src/buffer/mod.rs:89-94`)。`copy_rows` が Smithay の Safety の節(`SU/src/wayland/shm/mod.rs:238-241`)に従ってスライスを作らなかったのと同じ心配が、safe な API の内側に入る(上の `process_vm_writev` を採らない理由と同じ形)。受け手は `READABLE` だけの memfd を読むだけのはずだが、fd を持つので書けもする(推論)。`write_at` は kernel を通す書き込みで、kokeWM の中に参照も写像も作らないので、この心配がない。この道を採るなら、P5 でその健全さの読みをここに追記する。
   - kokeWM が自分で memfd を mmap する道は、生の写像への書き込みで新しい unsafe の場所が要るので採らない。設計書 §6.5 の規則 4 の「shm は 1 バッファにつき 1 回だけ mmap する」は、この追記では PipeWire(か受け手)の側の写像の話と読む。
   - DMA-BUF のキャプチャのバッファの export と、GPU から host-visible のバッファへの読み戻しは、koke-gpu の許可したモジュール(image、memory、dmabuf、submit)の中に置き、新しい場所にしない。

5. **結果の更新**(C2 と P5 の実装の後)
   - unsafe の監査の範囲: koke-gpu の 8 モジュール、koke-render の `PipelineKind::shaders`、kokewm-core の `ShmBuffer::copy_rows` と `write_rows`、koke-pipewire の `spa_fill`。koke-gpu の外の許可は、関数の 3 か所とモジュールの 1 か所。
   - 決定 2 の「kokewm-core と kokewm には unsafe を置かない」の例外は 2 つ(`copy_rows` と `write_rows`)になる。kokewm には置かない。
   - unsafe を持つ crate は、koke-gpu、koke-render、kokewm-core に koke-pipewire が加わる。pipewire-rs と libspa の中の unsafe(FFI)は依存の側で、この監査の外(ash と同じ)。版を `=` で固定し(ADR-007 の M3-0 の追記 2)、上げるときは 1 で引いた所(生のバッファの API、`Data` とメタデータの形)を読み直す。

## 追記: M3-0 の Z2(2026-10-09。デバイスの世代と `mark_lost`)

デバイスロストからの復帰(ADR-021)で koke-gpu に足したものは、どれも決定 1 の許可した 8 つのモジュールの中に収まり、新しい unsafe の場所を増やさない(unsafe のブロックは `device.rs` の `discard_deferred` の `vkDeviceWaitIdle` の 1 つだけ増えた)。決定は変えない。

1. **デバイスの世代**(`DeviceEpoch`、`GpuDevice::epoch`、`DeviceOptions::epoch`): 純粋な値で、所有のモデルを変えない。GPU のオブジェクトはこれまでどおり `Rc<DeviceShared>` を持ち、submit は `belongs_to`(ポインタ比較)でよそのデバイスの資源を弾く。世代の比較はその上に乗るだけで、ポインタが違えば弾く健全さは変わらない。よその世代の資源を新しいデバイスの submit に渡すと、記録の前に、未定義の振る舞いでなく型つきの `GpuError::StaleDevice`(同じ世代の別のデバイスは `ContractError::WrongDevice`。`submit.rs` の純粋な `cross_device`。GPU なしの単体試験と、L3 の `resources_of_an_earlier_generation_are_stale`)。決定 3 の「submit 成功後の状態の確定」は変わらない。
2. **`GpuDevice::mark_lost`**: `lost` の `Cell` を立てるだけ(`vkGetSemaphoreCounterValue` などが本物のロストで立てるのと同じ経路)。unsafe を増やさない。以後 `completed` と submit が `DeviceLost` を返す。hang させない(本物の hang は s7-hang の道具だけ。ADR-021 決定 9)。
3. **`GpuDevice::discard_deferred`**: ロストの後だけ呼べる(でなければ panic)。retire 待ちの garbage を、timeline が点に達するのを待たずに壊す。壊す前に `vkDeviceWaitIdle` を呼び、それが成功するかロストを返したときだけ壊す。本物のロストでは待ちはすぐ返る。`mark_lost` の注入では GPU はまだ submit を走らせているので、ロストの印だけを頼りに壊すと使用中のハンドルを壊す(見直しで直した。L3 `discard_deferred_waits_for_the_work_in_flight` は待たない版で赤になる)。待ちの後は既存の `destroy` の経路(`// SAFETY:` 済み)を通る。遅延の破棄が、もう進まない timeline を待ち続けないため(ADR-021 決定 3)。
4. **timeline の `initial_value`**(`DeviceOptions::timeline_from`): `create_objects` の `vkCreateSemaphore` に渡す値が変わるだけ(これまでは 0 固定)。unsafe の形は同じ。作り直しの新しい timeline を古いデバイスの `last_submitted` から始め、古い点が完了に見えるようにする(ADR-021 決定 4)。
5. 作り直しの実体(持ち主の放しと作り直し)と、`VkTexture` を弱い参照にする変更は Z2 の作り直しの波で入れる。新しい unsafe のモジュールは要らない見込みで、要れば決定 1 の表に 9 つ目として足し、ここへ追記する。

## 追記: M3-0 の Z2 の作り直しの波 A-1(2026-10-09。共有の診断と quiesce の結果)

Z2 の作り直しの波(計画は `target/m3-0/z2-rebuild/plan.md` の 4.1。Codex の計画の見直しの R2、R3、R10 を入れた版)の A-1 で、koke-gpu だけを変えた。どれも決定 1 の許可した 8 つのモジュールの中に収まり、製品のコードの unsafe のブロックは増えない(`discard_deferred` の `vkDeviceWaitIdle` は前の追記の 1 つのまま)。決定は変えない。

1. **世代で共有する診断**(`GpuDevice::open_with_diagnostics(options, Arc<Diagnostics>)`。`open(o)` はこれに新しい `Diagnostics` を渡すだけ)。
   - 作り直しの世代が 1 つの診断に書き、最初のデバイスの診断を見る門(`ValidationGate`、`--validation fatal`)が、どの世代の validation のメッセージも見る(計画の 1 の 4 の発見)。
   - 健全さの読みは前と同じ: messenger の user data は `Arc::as_ptr` で、どの世代の `open::Instance` も同じ `Arc` の複製を `vkDestroyInstance` の後まで持つ。だから診断は、それを指すどの messenger よりも長生きする。いくつもの instance のコールバックが同時に走っても、`Diagnostics` は原子カウンタと `try_lock` だけを使う(前からスレッドをまたいで呼ばれる前提)。
   - `DeviceOptions` は変えない(新しい欄にすると、kokewm-core とテストの構造体のリテラルが変わる。R10)。
2. **quiesce の結果**(`discard_deferred(retire_wait) -> Result<QuiesceOutcome, GpuError>`)。
   - `vkDeviceWaitIdle` が返れば `Idle`。`VK_ERROR_DEVICE_LOST` なら、最新の submit の sync_file(その点が `last_submitted` のとき)を `retire_wait` まで poll で待ち、signal すれば `LostRetired`、しなければ、またはその fence がなければ `LostUnproven`(一度も submit していなければ `LostRetired`)。ほかの誤りは `Err` で、何も壊さない。
   - 待ちは前からある `SyncFile::wait`(rustix の poll。unsafe なし)。判定は純粋な `device::quiesce::after_driver_loss` で、GPU なしの単体試験がある。
   - `Ok` のときの garbage の破棄は前と同じ `destroy` の経路(`// SAFETY:` 済み)。`LostUnproven` でも壊す: ロストしたデバイスのハンドルの破棄は Vulkan では有効で、kokeWM のプロセスの中の use-after-free にはならない。kernel がまだ触るかもしれないのはクライアントのバッファと scanout の BO(dma_resv の fence)で、それを放すかどうかは app の決めること(作り直しは `LostUnproven` で止まり、持ちを放さない。ADR-021、B の側)。
   - 前の版は、待ちがロスト以外で失敗したら ERROR のログを出して何も返さなかった。いまはその誤りを返し、ログは呼び出し側が出す。
3. **試験の注入**(feature `testing` だけ。`testing::{inject_loss_at_submission, simulate_idle_wait, replace_latest_fence}`、状態は `device::injection::LossInjection`)。
   - `inject_loss_at_submission`: `Submission::submit` の `vkEndCommandBuffer` の後、`vkQueueSubmit2` の前で、選んだ submit を `vkQueueSubmit2` の `VK_ERROR_DEVICE_LOST` と同じに断る(ロストの印を立て、`SubmitError::DeviceLost`)。断った submit は失敗した `vkQueueSubmit2` と同じ道で落ちる: 資源の状態は変えず(`desc.succeeded()` を呼ばない)、スロットは `give_back_slot` がロストの道で retire し、点も fence も出さない(`last_submitted` は進まない。R8g)。記録だけで submit しなかったコマンドバッファの破棄は有効。
   - `simulate_idle_wait` は本当に idle を待った後で結果を置き換えるだけ、`replace_latest_fence` は `latest` の `RenderFence` を差し替えるだけで、どちらも Vulkan を呼ばない。
   - 製品の kokewm は koke-gpu の `testing` を有効にしない(kokewm-core の `testkit` と `gpu-tests`、kokewm の `e2e` だけが有効にする)。e2e の kokewm には入るが、腕を立てられるのは同じプロセスの試験のコードだけで、立てなければ submit の数を数えもしない(`Cell<Option<u64>>` が `None`)。
4. **試験**(GPU。`scripts/check-gpu.sh -p koke-gpu`): `device::gpu_tests::loss` の `generations_share_one_diagnostics_sink`(次の世代の instance から `vkSubmitDebugUtilsMessageEXT` で送った VALIDATION の ERROR が、最初の世代の `Arc` で数えられる。A1)、`an_injected_loss_quiesces_idle`、`a_driver_loss_with_a_signalled_latest_fence_is_retired`、`a_driver_loss_whose_latest_fence_never_signals_is_unproven`(待ちは 100 ms で終わる)、`a_failed_idle_wait_is_an_error_and_destroys_nothing`(A9)、`testing::loss::gpu_tests::an_injected_loss_fails_the_chosen_submission_only`(A4)、`tests/gpu_tests.rs` の `a_successor_completes_every_point_the_lost_device_handed_out`(A2)と `a_hundred_successive_generations_leave_one_device_and_the_memory_baseline`(100 世代。各世代の後に `gpu.devices` 1、台帳とカテゴリごとのメモリと fd が最初の世代と同じ、共有の診断に誤り 0。A3)。前からの 2 つ(`discard_deferred_destroys_pending_garbage_after_a_loss`、`discard_deferred_waits_for_the_work_in_flight`)は `Ok(Idle)` を確かめる形にした。GPU なしの単体試験: `device::quiesce::tests`(4 つ)、`device::injection::tests`(3 つ)。

## 追記: M3-0 の Z2 の作り直しの波 A-2(2026-10-09。弱いテクスチャのハンドルと表の素性)

Z2 の作り直しの波(計画は `target/m3-0/z2-rebuild/plan.md` の 4.2。Codex の計画の見直しの R7、R8d、R9 を入れた版)の A-2 で、kokewm-core の vk_smithay だけを変えた。koke-gpu と koke-render は変えず、unsafe はない。決定は変えない(所有のモデルは決定 2 の `Rc` のまま。その強い参照を Smithay の手の届く所に置かなくした)。

1. **`VkTexture` は表のハンドル**(`vk_smithay::texture`、`vk_smithay::texture_table`)。
   - 前は `VkTexture` が `koke_render::Texture` を持ち、それが `Image` / `ForeignImage` を通して `Rc<DeviceShared>` を持った。Smithay は surface ごとにテクスチャを `RendererSurfaceState::textures` に置き、新しいバッファの commit か surface の破棄まで放さない(消す公開の手段もない)ので、commit しない surface(壁紙の layer など)が古いデバイスを生かし続けた(ADR-021 の背景。計画の F1)。
   - いまは `VkTexture { handle: Rc<TextureHandle>, size, format, y_invert }` で、GPU のオブジェクトを持たない。`koke_render::Texture` を持つのは renderer の `TextureTable` だけ(フレームの外では唯一の持ち主。フレームの中では、記録した `DrawOp` が submit から retire まで複製を持つ。これは前と同じ)。キャッシュと Smithay の表と要素はハンドルを持ち、ハンドルの複製が生きている間、表の項目も生きる(`sweep` が外すのは、複製がすべて消えた項目だけ)。renderer を落とすと表ごとその世代のテクスチャが落ち、残ったハンドルは何も解かない。
   - 大きさ、形式、行の向きはハンドルが持つ。Smithay の `Texture` の問い(`width`、`height`、`format`)と描画の `TextureInfo` は表なしで答える。
2. **表の素性**(R7): `TextureHandle { owner: Weak<TableIdentity>, id, epoch }`。`resolve` はまず `owner.upgrade()` と `Rc::ptr_eq` で、その表が出したハンドルかを確かめ、それから表の数え上げの `id` で引く。独立に開いたデバイスはどれも `DeviceEpoch::FIRST` から始まり、表の id もどれも 0 から数えるので、`{id, epoch}` では表を見分けられない。`Rc<TableIdentity>` は割り当てるので、2 つの表が等しくなることはなく、`Weak` が割り当てを残すので、落ちた表の番地が別の表に使い回されることもない。`epoch` は診断のため(`StaleTexture { epoch }`)だけ。
3. **解けないハンドルは型つきの誤り**: `VkSmithayError::StaleTexture`。`VkFrame::render_texture_from_to`(何も記録しない)、`update_memory`、shm の永続テクスチャの更新が返す。前の renderer のテクスチャが新しい renderer のフレームに届いても、未定義の振る舞いにも、よそのデバイスの画像の記録(validation のメッセージ)にもならない。koke-gpu の `belongs_to` と `StaleDevice` の守り(追記 M3-0 の Z2 の 1)は、その手前で表が断るので、この道では働かない。
4. **Backdrop はもとから鍵**(R9): `VkBackdrop` は `BackdropKey` だけを持ち(画像は出力のシーンの `Backdrops`)、Smithay の効果のキャッシュ(`BackdropSlot`)が持つのもそれだけ。別のシーンの鍵は何も描かない(前からの振る舞い)。A7 がこれも固定するので、`VkBackdrop` に画像を入れる変更は試験で落ちる。
5. **試験**: L0 の `vk_smithay::texture_table::tests`(`a_handle_resolves_while_its_entry_lives`、`entries_of_dropped_handles_are_swept`、`a_handle_of_another_table_is_stale`、同じ世代と同じ id の `a_handle_of_another_table_with_the_same_epoch_and_id_is_stale`。A5)、`vk_smithay::contract_tests::a_texture_handle_tells_its_size_and_format_without_its_table`(A8)、GPU の `vk_smithay::gpu_tests::generations` の `a_texture_kept_by_a_surface_map_does_not_keep_the_device`(Smithay の表に本物の shm のテクスチャ、呼び出し側に dmabuf のテクスチャを残して renderer とシーンを落とし、`GpuDevice::destroy` が通り `gpu.devices` が 0。前の `VkTexture` では destroy が `Err` で赤。A6)と `stale_objects_of_an_earlier_renderer_are_refused_or_draw_nothing`(前の renderer のテクスチャは、同じ id のテクスチャを持つ次の renderer の描画とメモリの更新で `StaleTexture`、前のシーンの backdrop は何も描かず、validation のメッセージは 0。A7)。前からの GPU の試験は、テクスチャの中身を見る 1 か所(`client_dmabufs_are_imported_with_their_writers_awaited`)を試験だけの `VkRenderer::resolve` に替えた。
6. **新しいモジュール**: `vk_smithay::texture_table`(表の素性、ハンドル、表。1 つの概念: renderer の生きたテクスチャをハンドルで引く)。表は渡す型に依らない(`TextureTable<T>`)ので、L0 の試験は GPU なしで回る。

## 追記: M3-0 の Z19(2026-10-09)

M2 の完了でのユーザーの決定の追記の 1 を、M3-0 の Z19 で入れた(m3-plan 5 章の Z19。ADR-020 の追記 M3-0 の Z19)。決定 2 の「子プロセスは nix の safe な `posix_spawn` で起動する」が、補助のコマンドにも当たるようになった。決定とステータスは変えない。

1. **補助のコマンドは `app::launch::helper_command::run_helper` で起こす**。
   - 起こし方は `app::launch` のクライアントと同じ属性(`posix_spawnp`、空の信号マスク、SIGINT、SIGTERM、SIGPIPE を既定の処理、自分のプロセスグループ、標準の fd のほかは閉じる。ADR-020 決定 3)。標準入力は `/dev/null`、標準出力と標準エラーは pipe で、呼んだスレッドが期限まで読みながら待つ(読む側は非ブロック、2 ms ごとに終わりを見る)。期限を過ぎた子、出力が 1 MiB を超えた子、読みや待ちが失敗した子は、グループに SIGKILL を送って刈る(`waitpid`)。ゾンビは残さない。
   - 使う所: `app::ime_service` の `busctl`(サービスの環境だけを渡す。前と同じ 300 ms の期限)と、`app::env_import::user_managers` の `systemctl --user` と `dbus-update-activation-environment`(kokeWM の環境。前と同じ 5 秒の期限。標準エラーは DEBUG のログと、失敗の理由に入れる)。プログラムは kokeWM の `PATH` で探す(glibc の `posix_spawnp`。前の std の `Command` は、子の環境の `PATH` で探していた。どちらの所でも子の `PATH` は kokeWM のものと同じ)。
   - kokewm-core の製品のコードに std の `std::process::Command` はなくなった(試験と testkit の中は別。2026-10-09 に grep で確かめた)。unsafe も `pre_exec` も使わない。
   - 試験: `app::launch::helper_command::tests`(L2。空の信号マスク(`/proc/self/status` の SigBlk と SigIgn を写すコマンド)、標準出力と標準エラーと終了の状態、pipe の大きさを超える出力、`/dev/null` と渡した環境だけ、期限で SIGKILL して刈ること、ないプログラムと空のコマンド)、`app::env_import::user_managers::tests::a_command_runs_with_an_empty_signal_mask`(std の `Command` のときは SigBlk が 0x4003 で赤)と `a_failing_command_is_an_error_with_its_status`。`app::ime_service` の L1(専用のバスの本物の `busctl`、バスのないとき、止まったバスの期限)と IME の e2e 4 本(fcitx5 の起動の前の確かめ)が通った。

## 追記: M3-0 の Z3(2026-10-09。パスごとの GPU の時刻)

m3-plan 5 章の Z3 と 3 の 52 で、submit の中のパスごとの GPU の時刻を足した。決定は変えない。unsafe の許可のモジュールも増やさない。

1. **timestamp の query は `device` の中のモジュール `KG/device/timestamps.rs` に置く**(device の宣言の許可の下。新しい FFI のモジュールではないので `check-deps.sh` の表は変えない)。デバイスごとに `VK_QUERY_TYPE_TIMESTAMP` の pool を 1 つ持ち、submit のスロット(`max_in_flight` 個まで)ごとに 32 個の query の範囲を割り当てる。範囲のないスロットは、取り出すとき(`take_slot`)に空いた範囲を取る: 作ったときと、範囲が空いていなかったスロット(export の替えに失敗して退くスロットの範囲がまだ遅れているあいだに作ったもの)が後で再利用されるとき。
   - submit は始めに範囲を `vkCmdResetQueryPool` で戻し、`ALL_COMMANDS` の `vkCmdWriteTimestamp2` を 1 つ書く。`Submission::mark_time(tag)` は、それまでに記録した仕事がすべて終わった時刻を書く(開いたパスは先に閉じる)。区間は前の印(か始め)からその印までで、印の `tag`(u16)で名づける。1 つの submit の印は 31 個まで。超えた submit の時刻は不明。
   - 読むのは timeline がその submit の点を過ぎた後、そのスロットを再利用する前(`take_slot` と `maintain` の回収の直前)だけで、`WAIT` を付けない `vkGetQueryPoolResults`(`WITH_AVAILABILITY`)。ブロックしない。デバイスは最新の 64 個の submit の時刻を持つ。`GpuDevice::submission_times(point) -> SubmissionTimes::{Pending, Unknown, Measured(Vec<Section>)}` もブロックしない(読めるものを先に読んでから引く)。
   - 時刻を書かない queue(`timestampValidBits` 0)では pool を作らず、印は何もしない。どの submit も `Unknown`。`GpuDevice::writes_timestamps()` が偽になる。`timestampPeriod` が正でない装置も同じ扱い。試験はこれを `testing::write_timestamps(device, false)` で作る(同じ道)。
   - スロットの退役: ロストの後に捨てたスロットの範囲はすぐ空きに戻す(もうどの submit も走らず読まない)。export の替えに失敗して退くスロットの範囲は、その submit の点まで `Garbage::QueryRange` で遅らせる(先に時刻を読む)。pool はデバイスの `Drop` で、idle の後に壊す。
2. **純粋な部分は `KG/timing.rs`**(unsafe なし): `TimestampClock`(有効なビットのマスクと 1 tick の ns)、`sections`(最初の時刻からの各印の時刻。有効なビットを越えた巻き戻りは前へ数える。ns に丸め、区間はつながる)。公開の型は `Section { tag, start, end }` と `SubmissionTimes`。ash の型は出さない(決定 3)。
3. **台帳**: `gpu.query_pools`(`census_keys::QUERY_POOLS`)。時刻を書くデバイスにつき 1。ADR-005 の追記。
4. **試験**: L0 の `timing::tests`(有効なビット 0、区間、36 ビットの巻き戻り、端数の周期、印なし)。L3 の `marked_sections_are_monotonic_and_within_the_submissions_span`(区間が単調でつながり、印の順の tag、重い区間が軽い区間より長い、和が submit から fence までの壁時計の内。pool が 1)、`the_times_of_a_running_submission_are_pending_without_a_wait`(走っている submit は `Pending` で、問いは 5 ms 未満)、`times_without_timestamps_are_unknown`(印のない submit、31 を超える印、出していない点、時刻を書かない queue)。device の L3 の `a_slot_without_a_query_range_takes_one_once_it_is_free`(範囲が空いていないときに作ったスロットは時刻が `Unknown` で、範囲が空いた後の再利用で測れる。Z3 の軽い見直しで足した)。既存の `a_dropped_recording_does_not_return_its_slot_after_device_loss` は、ロストの後の範囲を遅らせないことで前のまま通る。

## 追記: M3-0 の Z4(2026-10-09。shm を staging へ直接写す、staging の使い回し)

m3-plan 5 章の Z4。「追記: M1a 段階 5」の 5 の「M2 に回すもの」(使い回す写し先と、ステージングのメモリへ直接写すこと)をした。unsafe の場所(決定 1 と 2 の例外)は増えず、kokewm-core の unsafe のブロックは 2 つから 1 つに減った。決定は変えない。

1. **写し先は upload の staging のメモリ**: `ShmBuffer::copy_rows(&self, buffer, rows)` の `rows` は koke-gpu の `StagingRow { x, y, bytes }` の列(`&mut dyn Iterator<Item = StagingRow<'_>>`。本番は `UploadStaging::rows()`、GPU なしの試験は `Vec` の上の行。寿命の総称の引数を付けると `check-deps.sh` が許す宣言の形 `pub(super) fn copy_rows(` から外れ、引数の位置の `impl Trait` の無名の寿命は stable でないので、dyn にした)。各行に、プールのその行と列からの `bytes.len()` バイトを写す。前は結果を新しい `Vec`(`try_reserve_exact`、`spare_capacity_mut`、`set_len`)で返し、koke-gpu の `stage_upload_rows` がそれを新しい staging のバッファにもう一度写した。`Vec` と `set_len` のブロックはなくなり、`VkSmithayError::ShmAllocation` も消えた(staging の確保の失敗は `Render(Gpu(OutOfMemory))` で、abort しない)。
   - 閉包の中の検査: `pool_rows`(バッファ全体がプールの中、行の画素の幅 `width × 4` が stride 以下。前の `span` の前半)→ 行ごとに `PoolRows::span(x, y, len)`(`y` が高さの内、`x × 4 + len` が行の画素の幅の内。stride の余白は読まない)→ 写す直前に `start + len <= pool_len` を確かめ直す(これまでどおり、健全さを算術に預けない)。どれかが通らなければ閉包は None を返し、`BadMap`。
   - `// SAFETY:` の変わった所: 写し先は `bytes`、koke-gpu の staging の写像(このプロセスのバッファ)への一意の借用で、プールと重ならない。SIGBUS の後の写しはゼロのページを読み、`with_buffer_contents` が `BadMap` を返すので、その upload は積まれずに捨てられる(staging は使い回しの列に戻り、次の upload が全部の行を書き直す。下の 3)。他の条件(閉包の中で同じスレッド、読みのロック、元を 1 回だけ読む、参照を作らない、panic しない)は同じ。
   - **閉包の中で回すもの**: `rows` は閉包の中で回すので、その `next` も panic してはならない。koke-gpu の `StagingRows`(純粋な `upload_layout`)は `split_first`、`split_at_mut_checked`、`checked_*`、`try_from` だけで、範囲の外は `None` で終わる(`short_memory_ends_the_rows_without_a_panic`)。`copy_rows` の文書にこの条件を書いた。行の列は koke-gpu の写像を指すが、写像は upload の間(`UploadStaging` が持つ間)動かない。
   - 許可と `check-deps.sh` は変えない(宣言は同じ `pub(super) fn copy_rows(`)。追記 M3-0 の 3 の `write_rows`(M3 の C2)の案が「`copy_rows` と同じ `span`」と書いた範囲の検査は、`pool_rows` と `PoolRows::span` になった。
2. **寸法の検査だけでよくなった**(B2-01 の続き): 写すのは行の画素だけなので、`ShmBuffer::check_size(max)`(前の `check_copy` から、写す行のバイトの予算を外した)が通れば、staging はダメージの互いに素な矩形の面積 × 4 で、テクスチャの大きさを超えない。前に予算で断った、幅 1、高さ 16384、stride 131068 のバッファ(疎な 2 GiB のプール)は、今は staging 16384 × 4 バイトで上がる(GPU の L3 `a_narrow_buffer_of_a_huge_stride_stages_its_pixels_only`)。`ShmTooLarge` から `bytes` の欄を外した。プールを読む前に検査することは変わらない(`an_shm_buffer_past_the_device_extent_is_refused_before_its_pool_is_read`)。
3. **staging の使い回し**(koke-gpu の `memory`、`device`。新しい unsafe のブロックはない): staging の `HostBuffer` の最後のハンドルが落ちると、ロストの前なら、壊す代わりにデバイスの idle の列(`DeviceShared::idle_staging`。純粋な `staging_pool::StagingPool`)に、最後の使用の点(`free_at`)と一緒に入る。`HostBuffer::staging(len)` は、`free_at` が完了した(`completed()` が読めて `free_at <= completed`)、容量が `len` 以上 `2 × len` 以下のいちばん小さいものを取る。GPU が読んでいる間の staging を CPU が書き直すことはない(L3 `staging_memory_in_flight_is_not_reused`)。列から出たもの(4 本、128 MiB を超えた古いもの、600 の submit の間取られなかったもの)は、これまでの `Garbage::Buffer` として最後の使用の点を待って壊す。ロストの後の `discard_deferred` とデバイスの Drop は、retire の列の後に idle の列を壊す(既存の `destroy` の経路)。
   - 使い回したメモリは前の upload の画素を持つので、書かない行を上げると別のクライアントの画素が見えうる。`UploadStaging::staged()` は、最後の `rows()` がすべての行を渡し終えていなければ `ContractError::UnfilledStaging` にする(`staging_memory_left_unfilled_is_refused`)。`copy_rows` は渡された行をすべて書くか、全体を誤りにする。
   - 台帳: idle のものは `gpu.buffer.staging_idle`(`MemoryCategory::IdleStaging`)、使っている間は `gpu.buffer.staging`(ADR-005 の追記 M3-0 の Z4)。`Block::count_as` が数えるキーを替える。
4. **API**(決定 3、公開の API は safe で ash の型を出さない): koke-gpu に `GpuDevice::upload_staging(dst, rects) -> Option<UploadStaging>`、`UploadStaging::{rows, len, is_empty, staged}`、`StagingRow`、`StagingRows`、`ContractError::UnfilledStaging`、`census_keys::BUFFER_STAGING_IDLE`、`MemoryCategory::IdleStaging`。`stage_upload_rows` を消した(`stage_upload` は `upload_staging` の上の写し)。koke-render に `Renderer::texture_filled_by(format, size, fill)` と `update_texture_filled_by(tex, damage, fill)`(`fill: FnOnce(&mut UploadStaging) -> Result<(), E>`、`E: From<RenderError>`。damage を互いに素にするのはこれまでどおり koke-render の `upload_rects`)。`update_texture_rows` を消した。
5. **試験**: L0 の `upload_layout::tests`(5)、`staging_pool::tests`(5)、kokewm-core の `vk_smithay::renderer::shm::tests`(行の配置 `the_buffer_must_lie_in_the_pool_and_its_rows_fit_the_stride`、`a_row_is_a_part_of_the_buffers_pixels`、`a_buffer_past_the_largest_texture_is_refused`、どの形の矩形の行も写る `rows_of_a_client_buffer_are_copied`(余白へ入る行は誤り)、大きくしたプール、切り詰めたプールの `BadMap` と `wl_shm.invalid_fd`。GPU なしで、行は `Vec` の上の `StagingRow`)。GPU の L3: koke-gpu の `tests/gpu_tests/staging.rs`(5)、koke-render の `tests/gpu_tests/filled.rs`(3。4 つの shm 形式)、kokewm-core の `vk_smithay::gpu_tests::shm_upload`(4。クライアントに出す 2 形式とダメージの形の中身の一致、B2-01 の細いバッファ、commit をまたぐ使い回し、作り直し)。赤の記録は git の外の `target/m3-0/wave2/red/z4-*`。
6. **計測**(`#[ignore]` の `vk_smithay::gpu_tests::shm_upload::measure_shm_upload_4k`。GPU、validation なし、test のビルド(依存は opt-level 1、kokeWM の crate は 0)。3840x2160 ARGB8888 の memfd のプールから、サーフェスの永続テクスチャへ 40 回ずつ、各回の後に完了と maintain): Z4 の前(Z3 の木)は全面のダメージで import の CPU の時間の中央値 14.80 ms(最大 16.85)、submit から完了まで含めて 19.93 ms(最大 22.16)、下の 4 分の 1 で 3.47 ms と 5.20 ms。Z4 の後は全面で 6.68 ms(最大 10.18)と 7.34 ms(最大 10.84)、下の 4 分の 1 で 1.67 ms と 2.09 ms(最後の木でもう 1 回: 6.58 / 7.20 ms と 1.63 / 2.09 ms)。記録は git の外の `target/m3-0/wave2/gpu-logs/z4-before.log`、`z4-after.log`、`z4-after2.log`。release のビルドと DP-2 の実機の値は S7a の s7a-baseline(m3-plan 7.1)が兼ねる。全面の 6.7 ms はほぼプールから staging の写像への 1 回の写し(約 5 GB/s)で、staging のメモリの種類(gpu-allocator の CpuToGpu)を替えることはしていない。

## 追記: M3 の C2(2026-10-10。`ShmBuffer::write_rows` とキャプチャの画像)

追記 M3-0 の 3 で計画した例外 `ShmBuffer::write_rows` を、キャプチャのエンジン(ADR-010 の追記 M3 の C2)の shm の道で入れた。kokewm-core の unsafe の場所は `copy_rows` と `write_rows` の 2 つ(どちらも `vk_smithay/renderer/shm.rs`)。決定は変えない。

1. **形**: `pub(super) fn write_rows(&self, buffer: &WlBuffer, rows: &mut dyn Iterator<Item = SourceRow<'_>>) -> Result<(), VkSmithayError>`。`SourceRow { x, y, bytes: &[u8] }` は `copy_rows` の `StagingRow` の対で、行ごとに、プールのその行と列へ `bytes.len()` バイトを書く。追記 M3-0 の 3 の案(`rows: Range<u32>, src, src_stride`)ではなく `copy_rows` と同じ行の列にした: 同じ検査(`pool_rows`、`PoolRows::span`、写す直前の `start + len <= pool_len`)をそのまま使い、行の切り方(読み戻しの stride)は呼び手(`vk_smithay::renderer::capture` の `ShmDelivery`)が持つ。`check-deps.sh` の許可の表の宣言(`pub(super) fn write_rows(`)にちょうど合い、表は変えない(注釈の「計画」を「入れた」に改めた)。app の capture からは呼ばない: 呼ぶのは同じ `renderer` の下の `capture` で、app は `CaptureDelivery::poll` を呼ぶだけ。
2. **`// SAFETY:`**: `with_buffer_contents_mut` が閉包に渡すポインタと長さ(読みと同じく、Smithay がプールのロックを持つ間、同じスレッドで、閉包が返る前だけ使う)。書き元は読み戻しのバッファ(koke-gpu の写像。このプロセスのメモリ)の借用で、プールと重ならない。切り詰めたプールへの書きは SIGBUS になり、Smithay の守りがゼロのページを写して書きを終え、`BadMap`(クライアントには `wl_shm.invalid_fd`)でフレームは失敗する。プールは書くだけで読み返さず参照も作らないので、クライアントの同時の書きは、そのクライアント自身の画素を裂くだけ。閉包の中で回す行の列は panic しない(`ShmDelivery` は `chunks`、`take`、`zip` だけ)。
3. **キャプチャの画像**(koke-render の `CaptureImage`): 8 bit の 4 形式の、描き先かつ `copy_src` の画像。台帳のカテゴリ `MemoryCategory::CaptureBuffer`(`gpu.image.capture`)を koke-gpu に足した。読み戻しのバッファは今までどおり `gpu.buffer.readback`。
4. **試験**: GPU なしの L1 `rows_of_a_capture_are_written_into_a_client_buffer`(どの矩形の行もその場所に書かれ、ほかの画素は変わらない。最後の行の先と余白へ入る行は誤り)と `a_write_into_a_truncated_pool_is_bad_map`(`BadMap` と `wl_shm.invalid_fd`)。赤は `write_rows` を `todo!` にして見た(git の外の `target/m3/wave3b/red/shm-write-rows/`)。本物の GPU では kokewm-core の L3 `app::headless::gpu_tests::an_output_capture_shows_what_the_output_shows` と e2e `headless::headless_capture`(grim)が、読み戻して書いた画素を画面と比べる。

## 追記: M3 の P5(2026-10-10。`spa_fill`)

M3-0 の追記の 2(`spa_fill`)と 4(memfd の書き込み)を P5 の実装と照らした。許可の形(crate の根の `#[allow(unsafe_code)] mod spa_fill;` だけ。`check-deps.sh` の表は Z11 のまま)と不変条件は追記のとおりで、次が実装の形と差。

1. **crate の根の lint**: `crates/koke-pipewire/src/lib.rs` は workspace の `unsafe_code = "deny"` に加えて `#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks, clippy::multiple_unsafe_ops_per_block)]`。`spa_fill` の unsafe のブロックは操作 1 つで、すべて `// SAFETY:` を持つ: 構造体の丸ごとの読み(`ptr::read`)か書き(`ptr::write`、メタデータは `write_unaligned`)、または C の関数の 1 回の呼び出し。PipeWire のメモリへの Rust の参照は作らない。添字を使わず(`wrapping_add` と範囲の検査)、`unwrap` も使わない。
2. **形の差**(追記の 2 の「公開の API」): `attach(BufferId, BufferPlanes)` ではなく、ストリームが app の `BufferAllocator` を持ち、`add_buffer` の中でメモリを作る(ADR-007 の追記 M3 の P5 の 6)。生の `pw_buffer` は `spa_fill::BufferTable` が `add_buffer` から `remove_buffer` まで持ち(fd の `OwnedFd` も同じ表)、外には `BufferId` だけを出す。コールバックの登録(`add_buffer`、`remove_buffer` の listener)も `spa_fill` の中に置き、生のポインタはモジュールの外に出ない。`VideoStream` の Drop はストリームを先に `disconnect` し(コールバックが聞いている間にバッファが外れ、表から fd が落ちる)、その後に listener とストリームを落とす。
3. **する操作**: add(`spa_data` の type、`SPA_DATA_FLAG_READWRITE`、fd、`mapoffset` 0、`maxsize`、`data` null を、面の数が `n_datas` 以下のときだけ書く。多ければ何も書かず WARN で、そのバッファはメモリを持たない)、dequeue(`dequeue_raw_buffer` を null まで。表にないポインタは返す)、queue(chunk の offset、size、stride、flags を丸ごと、Header の flags 0、pts、seq、VideoTransform の向き、VideoDamage の矩形(数は meta の `size` まで、入らなければ外接矩形、余りは大きさ 0 の矩形で終わり)を書いて `queue_raw_buffer`)、cycle(`pw_stream_is_driving` のときだけ `pw_stream_trigger_process`。版の feature を付けないので pipewire-rs の safe な包みがない)。**Cursor のメタデータは書かない**: カーソルの絵(C2 の残り)がまだなく、メタデータのモードは埋め込みで描く(ADR-024 決定 13)。
4. **memfd の画素**(追記の 4): `Data::data()` は使わず、kokeWM が作った memfd の複製に `rustix::io::pwrite` で行を書く(vk_smithay の `ShmDelivery` の memfd の道。`write_at` と同じ kernel を通す書き込みで、unsafe も写像もない)。PipeWire が memfd を producer の側で写像するかは確かめなくてよくなった。
5. **試験**: 専用の PipeWire の統合(kokewm-core の `app::screencast::pipewire_tests`。memfd の道で 30 フレームを seq の抜けなく読む)と e2e の煙 `screencast::headless_mutter_screencast`(memfd と dmabuf の両方で seq の抜け 0、memfd は画素が描かれている)、全部の段の `headless_mutter_screencast_4k60`(10 分。`#[ignore]`)。追記の 2 の試験のうち、面の数が `n_datas` と違う交渉、fd の数が基準線に戻ること(`/proc/self/fd`)、写しの木での変異は、まだ書いていない(CP-M3-2 で見る)。

## 追記: CP-M3-2 の直し、F2 の束(2026-10-10。`spa_fill` のカーソルと写せる印)

M3 の P5 の追記の 3 に、2 つの操作を足した(許可の形と lint は変えない)。

1. **カーソルのメタデータ**(`spa_fill::write_cursor`。ADR-010 の CP-M3-2 の追記の 2): `spa_buffer_find_meta` で `SPA_META_Cursor` の `spa_meta` を取り、その `size` に入る分だけを書く。何を書くか(cursor の header、bitmap の header、画素の長さ、入るかどうか)は unsafe のない純粋な関数 `cursor_layout` が決め(L0 で試す)、書くのは 3 つのブロック: cursor の header の `write_unaligned`、bitmap の header の `write_unaligned`(header の直後。`bitmap_offset`)、画素の `ptr::copy_nonoverlapping`(bitmap の header の直後。`offset`)。どれも `cursor_layout` が meta の `size` に入ると確かめたときだけで、写す元は kokeWM の slice(PipeWire のメモリと重ならない)。入らない絵は書かず、`bitmap_offset` 0(消費者は前の絵を使う)。
2. **写せる印**(`give_memory`): memfd と LINEAR の dmabuf の `spa_data` の flags に `SPA_DATA_FLAG_MAPPABLE` を足す(どの flags にするかは純粋な `data_flags`。L0)。書く操作は今までの `spa_data` の丸ごとの書き込みのまま。
3. **試験**: 専用の PipeWire の L2(`app::screencast::pipewire_tests`)が、試験の読み手の安全な `find_meta`(pipewire-rs の `MetaCursor`、`MetaVideoDamage`、`MetaHeader` と、`Metadata` を実装した transform の型)で、pts、damage、transform、カーソル(id、位置、hotspot、RGBA の絵)を読む。damage を書かない、transform と pts を固定する、カーソルを書かない mutation で、それぞれ赤を見た(git の外の `target/m3/cp2-fix/red/F2-5/`、`F2-7/`)。LINEAR の写せる印は e2e の LINEAR だけの読み手が写して画素を読むことで見る(印のない回で「写せない」の赤を見た)。

## 追記: M4 の共有のレイアウト、ミップ、上げの順(2026-10-10。草案。M4 の G0 と G1)

M4 の効果(m4-plan 3 の 11、3 の 16)のために、共有のパイプラインのレイアウトを M4 で 1 回だけ変え、複数の level の画像とミップの生成と trilinear の sampler を足し、成立性のスパイク P0 の結果で上げの順の契約を改める。決定 1–3 と 5–9 は変えない。決定 4 は、push の上限(128 B → 256 B)、資源の変数(binding 1)、段の間の照合(push block)、`Submission::upload` の順(4)の 4 か所を改め、検査を足す。unsafe の場所は増えない(9)。

- 根拠: `docs/design/m4-plan.md`(第 1 版)の 3 の 11、3 の 16、4.3、5 章の G0 と G1、12 の 20(J-166)と、成立性のスパイクの記録 `docs/research/evidence/m4-p0/README.md`(以下 RESULTS。2 章、6 章の 1、7 章、9 章の見直し)。M4 の波 0(2026-10-10)に git の外で書き、M4 の始めのコミットで入れた。G0 と G1 の完了で実装と照らして確定する(2026-11-20 に確定した。J-8259)。
- 4 は決定 4 の 1 項(`UploadAfterPass`)を改める。README の規則では決定を変えるのは新しい ADR だが、この ADR は例外と検査の広げを追記で足してきた(追記 M1a 段階 5 の 5、追記 M3-0)ので、ここも追記の形にした。ユーザーが新しい ADR を求めれば、4 をそのまま新しい ADR に移し、この ADR のステータスを「一部置き換え済み」にする。
- 4 の形(RESULTS 7 章の (a) 外す、(b) 外さず転送の copy、(c) 印のあるパスだけ許す)は、M4 の始め(2026-10-10)に、M6 まで進める goal の下でエージェントが見直しの推奨の (c) を採った(judgment-log J-643)。RESULTS は G0 の前にユーザーに確かめるとしたが、goal の下で先に進め、goal の後にまとめて見せる。ユーザーが (a) を選べば、4 の「印」の項と `PassOrder` の誤りを消すだけで、試験は同じ。(b) を選べば、4 を転送の copy の形に書き直し、RESULTS 7 章の止める点を G0 に足す。

1. **共有のレイアウトを M4 で 1 回だけ変える**(m4-plan 3 の 11、4.3)。利用者の GLSL(m3-plan 13.5)の前にレイアウトを落ち着かせるため、M4 の後は足し算(新しい変種、新しい sampler)だけにする。

   | 変えるもの | 前(M3) | 後(M4) |
   |---|---|---|
   | push の範囲 | 128 B、VS と FS | 256 B、VS と FS(2) |
   | 資源 | set 0 の push descriptor、binding 0 の combined image sampler 1 つ | 同じ set に binding 1 の combined image sampler を足す(5) |
   | 形 | `Geometry::Quad`(4 頂点の strip)、`Geometry::FullscreenTriangle` | + `Geometry::Grid { cols, rows }`(6) |
   | 段の間の照合 | VS の出力と FS の入力(Location、Component、型) | + 2 つの段の push block を正規化した型で比べる(3) |
   | 画像 | どれも 1 level、1 layer(`image.rs:206` の `mip_levels(1)`、`:353` の `COLOR_RANGE`) | 内の画像は N level、外の画像(import した dmabuf)は 1 level(7) |
   | ミップ | ない | `Submission::generate_mips(&Image)`(7) |
   | sampler | `Nearest` と `Linear`(CLAMP_TO_EDGE、`max_lod(0.0)`。`pipeline.rs:197`) | + `LinearMipmap`(trilinear と異方性。8) |

   変えないもの: フラグメントの段の出力は Location 0 の float の vec4 ちょうど 1 つ、頂点の入力は組み込みだけ(頂点バッファを bind しない)、深さなし、MSAA なし、cull なし、capability の許可リスト(Matrix、Shader、ImageQuery)、ブレンドの 2 つ(Replace と PremultipliedOver)、koke-gpu の外の unsafe の許可(koke-render の `PipelineKind::shaders` と kokewm-core の `copy_rows`、`write_rows`)。今の contract の見本で「受ける」ものはどれも受け続け、今の L3 のゴールデンは変わらない(±0 コード)。

2. **push の範囲は 256 B にし、装置の要件にする。**
   - `spirv_iface::MAX_PUSH_BYTES`(`spirv_iface.rs:28`)を 256 に、共有のレイアウトの `VkPushConstantRange` を VS | FS の 256 B にする(`pipeline.rs:173-175`)。
   - `maxPushConstantsSize ≥ 256` を `DeviceFacts` と `check_requirements`(`device/requirements.rs`)の要件に足す。足りない装置は `OpenError::NoSuitableDevice` の理由「a push constant range of 256 bytes」で開かない(A770 は 256。lavapipe など 128 の装置は開けない。Arc だけの制約のとおり)。
   - 記録は今のまま: `RenderPass::draw` は、パイプラインの宣言より長い push を `PushConstantsTooLarge` で断り、宣言の長さを 4 の倍数に上げた分だけ `vkCmdPushConstants` で送る(`submit.rs:1171-1186`)。
   - **push から外に出すものはない**。描画ごとのパラメータ(変換、uv、色の掛け算、角丸、網の制御点、影の値、crossfade の t)はどれも push のまま置き、uniform buffer、storage buffer、descriptor buffer は足さない。新しい descriptor は crossfade の 2 つ目の入力(binding 1。5)だけ。理由: どの操作も 256 B に収まり(下の割り当ての案)、描画ごとの buffer の書きと寿命(retire)を増やさずに済む。
   - 割り当ての案(推論。G2–G4 で決め、操作ごとのバイトの見本で固める): 広げた四角 104 B(dst の NDC の 4 隅 32、uv 24、tint 16、角丸の切り抜きの矩形 16 と半径 16)、変換の四角 136 B(mat4 64、uv 24、tint 16、面の切り抜き 16、光 16)、網 184 B(制御点 16 個 128、dst 16、uv 24、tint 16)、erf の影 80 B、crossfade 136 B(広げた四角 104、t と 2 つ目の uv 32)。どれも 256 B の内で、最大は網の 184 B。
   - CPU の詰め方: 操作ごとの push の型(koke-render)に、決めた値を詰めたバイトの列の見本(fixture)の L0 を付ける。手で数えた offset をシェーダの block と照らすのは、今の `push_bytes_follow_the_glsl_block_layout`(`crates/koke-render/src/plan.rs:2029`)の形を操作ごとに広げたもの。

3. **`spirv_iface` の数え方と、2 つの段の push block の照合**(m4-plan 4.3 の「段の間の照合」。Codex の計画の見直しの PR-12)。
   - **大きさの数え方**(M2 の Codex の見直しの追記の 2 のまま。上限だけ 256 B に): push block の大きさは、明示のレイアウトの decoration から数える(`spirv_iface.rs:418-502`)。
     - scalar(int、float)は幅 / 8 バイト。vector は成分の大きさ × 数。
     - matrix は member の `MatrixStride` と `RowMajor` で: column-major は `MatrixStride × 列`、row-major は `MatrixStride × (行 − 1) + scalar × 列`(spirv-val と同じ。最後の行は stride の余白を数えない)。stride のない matrix(push block の member でない入れ子)は列の vector × 列。
     - array は `ArrayStride × 長さ`(stride がなければ要素の大きさ × 長さ)。長さは定数でなければ malformed。
     - struct は member ごとの `Offset + 大きさ` の最大(member の `Offset` がなければ断る)。
     - bool、runtime array、ポインタ、画像などは断る。入れ子が 16 段を越えれば malformed(循環も止める)。
     - 1 つの段の block は 256 B 以下。パイプラインの push の長さは 2 つの段の大きさの大きい方(`pipeline.rs:254`)。
   - **2 つの段の照合**(新しい。`check_pair` に足す): 今の検査は block の大きさだけを数え、VS が `vec4` と読む所を FS が `ivec4` と読んでも、row-major と column-major が違っても通る。どちらも 1 つの push の範囲を読むので、食い違いは黙った読み違えになる。そこで、2 つの段の push block を**正規化した型**で比べる。
     - 正規化した型: scalar の種類(int、float)と幅と signedness、vector の長さ、array の長さと stride、matrix の列と行と stride と major、struct の member の offset と型(入れ子も同じ規則)。名前(OpName、OpMemberName)は見ない。
     - 受けるもの: (i) 同じ型、(ii) 片方の段だけが push block を持つ、(iii) 片方の block の最上位の member の列が、もう片方の最上位の member の列の**前の部分**(同じ offset と同じ正規化した型の member が前から同じに並び、短い方がそこで終わる)。入れ子の struct の member は丸ごと同じでなければならない。(iii) は、VS が前の member(dst、uv)だけを使い、FS が後ろの member(色、角丸)まで使う形のため。
     - それ以外は `ShaderContractError::Interface("the stages' push constant blocks differ")` で断る(`create_pipeline` の `InvalidShader`)。`testing::check_shader_pair` も同じ検査をする。
     - G0 の最初に、今のシェーダの全部の push block を表にし、今のものがすべて通ることを確かめる(通らないものがあれば、それは今の黙った読み違えで、直してから進める)。

4. **上げの順: 「上げより前」と印したパスの後の上げは許す**(決定 4 の「`Submission::upload` は、最初の `render` の後(`UploadAfterPass`)…で Err にする」を改める。P0 の道 (2)。RESULTS 2 章、6 章の 1、7 章)。
   - 理由: ghost と grid の古い中身のスナップショット(m4-plan 3 の 8、PR-03)は、同じ submit の上げが持続のテクスチャ(shm の差分の上げ。`import_shm`)を書き換える前に写す。スナップショットは描画(render pass)なので、今の契約ではその後の上げが `UploadAfterPass` で断られる。P0 の L3 `p0_a_snapshot_is_drawn_before_the_uploads_of_its_submission` は、同じ大きさの shm の A → B の commit を同じフレームで上げても、スナップショットが A、画面が B になることを示した(同じ写しを上げの後に描くと B。赤)。
   - **案 (c)(見直しの推奨。採った。J-643)**: パスを始めるときに順の印を取る(`Submission::render` の引数か別の入口。名前は G0 で決める。案: `Submission::render_before_uploads`)。
     - 印のある(上げより前の)パスは、その submit のどの上げよりも前で、印のないパスよりも前でなければならない。違えば `ContractError::PassOrder`(案。新しい変種)。
     - 上げは、印のないパスが 1 つでも記録された後なら、今までどおり `UploadAfterPass`。印のあるパスだけの後なら通す。
     - 1 つの submit の順は「印のあるパス* → 上げ* → 印のないパス*」になり、それを koke-gpu が断れる。順を守る所を koke-render の `record_prologue`(スナップショット → 上げ → 層。ADR-003 の追記 M4 の 2)の 1 か所に預けない(M1a の守りを残す)。
   - **順序の正しさ**: `record_upload` は開いたパスを先に閉じ(`end_pass`)、画像ごとの追跡の状態から barrier を記録する(印のあるパスが sample した画像は Sampled → CopyDst。読みの後の書き(WAR)なので実行の依存で足り、layout の遷移を含む)。資源の状態は submit の成功の後にだけ書く(決定 5 のまま)。
   - 案 (a)(スパイクの形): `UploadAfterPass` の検査を全部外し、`record_upload` が開いたパスを閉じるだけ。順は barrier が守るが、「シーンのパスが同じ submit の上げより前に記録され、古い中身を黙って描く」を koke-gpu が断らなくなる。
   - 案 (b)(契約を変えない): 持続の shm のテクスチャを上げの前に転送の copy(`vkCmdCopyImage`)で写し、合成は上げの後にする。全部の shm のテクスチャに TRANSFER_SRC が要り(Intel の圧縮への影響は測っていない)、surface ごとの一時の写しと形式の組の制約がある。選んだら、止める点は「TRANSFER_SRC の付いた shm のテクスチャの上げか sample が遅くなる(L3 で測る)」(RESULTS 7 章)。
   - **koke-gpu の試験は、パスで texture を sample して描く形にする**(RESULTS 2 章の見直しの注。P0 の `upload_after_a_pass_is_recorded_in_order` はパスが texture を入力に宣言するだけで draw を記録しないので、シェーダの読みがなく、読み → 上げの書きの barrier を同期の検証が調べる機会がない)。L3(`koke-gpu/tests/gpu_tests.rs`。validation は CoreAndSync):
     - `a_pass_before_uploads_samples_the_old_texels`: 1 つの submit で、texture T に A を上げる → 印のあるパスで、T を sample する draw で描き先 R の全面を描く → T に B を上げる → R と T を `copy_to_host`。R は A、T は B、同期の検証のメッセージは 0。T を入力に宣言するだけで draw のない形は、この試験の代わりにならない。
     - `an_upload_after_a_plain_pass_is_refused`: 印のないパスの後の上げは `UploadAfterPass`(今の `upload_after_render_is_error` を残す)。
     - `a_pass_before_uploads_after_an_upload_is_refused`: 上げの後か印のないパスの後の、印のあるパスは `PassOrder`(案 (c) だけ)。
     - `staged_upload_is_recorded_by_a_later_submission` は新しい契約の形に書き直す(P0 の差分)。
     - G0 で入れるときは koke-gpu の全部(GPU の試験を含む)を回す(P0 は名前の絞りで 233 本のうち 13 本だけ。RESULTS 8 章)。
   - 使い手は koke-render の submit の始めの記録(スナップショットのパス)だけ。kokewm-core は印のあるパスを直に作らない。

5. **binding 1 の 2 つ目の combined image sampler**(m4-plan 3 の 11、12 の 20。J-166。grid の crossfade の `mixed = old·(1 − t) + new·t` を 1 回の描画でするため)。
   - 共有の set 0 の push descriptor の layout に、binding 1(combined image sampler、フラグメントの段)を足す。どのパイプラインも同じ layout のまま(binding 0 だけを使うパイプラインも)。
   - `spirv_iface::check` の資源の規則: set 0 の binding 0 と binding 1 に、それぞれ 2D、単一 sample、非 array、float の combined image sampler を高々 1 つ。set 0 でないもの、binding 2 以上、ほかの資源の storage class は今までどおり断る。`ShaderInterface` は「binding 0 を sample するか」の bool を「どの binding を sample するか」(0 と 1 の組)に替える。
   - `RenderPass::draw` は binding ごとにテクスチャ(パスの入力の添字と filter)を受ける。パイプラインが使う binding にテクスチャがなければ `MissingTexture`、使わない binding に渡せば `UndeclaredTexture`(今の 2 つの誤りを binding ごとに)。push descriptor の書きは使う binding だけ(静的に使わない descriptor は書かなくてよい)。
   - binding 0 だけのシェーダとパイプラインは今のまま通る(足し算)。利用者の GLSL の ABI(1 つの入力)は M4 では変えず、binding 1 を出すかは M4 の後に決める(m4-plan 11 章)。
   - contract の見本: `binding1.frag`(今は断る見本)を「受ける」へ移し、`binding2.frag`(断る)と、binding 0 と 1 を両方 sample する見本(受ける)を足す。

6. **`Geometry::Grid { cols, rows }`**(網。G4): `gl_VertexIndex` から格子の三角形の列を作る形。頂点の数は `6 · cols · rows` の TRIANGLE_LIST で、頂点バッファは bind しない(決定 4 の「頂点の段は組み込み以外の Input を持たない」のまま)。`cols` か `rows` が 0、または頂点の数が u32 を越えるものは `create_pipeline` で断る。L0: 添え字から格子の点への写しと overflow。

7. **複数の level の画像と `Submission::generate_mips`**(m4-plan 3 の 16、G1。PR-10)。
   - `ImageDesc` に `mip_levels: u32` を足す(今の画像は 1)。0、`⌊log2(max(w, h))⌋ + 1` を越える数、大きさの計算の overflow は `create_image` で契約の誤り。1×N と NPOT は受ける。
   - view は 2 つ: sample の view は全部の level、描き先の view は level 0 だけ(color attachment の view は 1 level)。どちらも画像と一緒に持つ(`keep` で記録の間生かす)。
   - barrier の subresource の範囲は画像ごとに持つ: 内の画像は自分の level の数、外の画像(import した dmabuf)はいつも 1 level。固定の `COLOR_RANGE`(`image.rs:353`、`submit.rs:870`)を置き換える。`ResourceState` は今までどおり画像全体で 1 つ。
   - `TargetIsInput` は level をまたいでも断る(ある level に描きながら別の level を読むことを許さない)。だからミップは描画で縮めず、blit の連なりで作る。
   - `Submission::generate_mips(&Image)` はフレームの submit の中に記録する(独立の submit にしない。決定 7 の 1 フレーム 1 submit)。開いたパスを閉じ、level 0 を TRANSFER_SRC に、level i−1 → i を LINEAR の `vkCmdBlitImage2` で順に作る。level ごとの一時の状態は操作の中だけで持ち、submit が成功したら画像全体を Sampled に確定する(決定 5)。失敗と Drop では確定しない。
   - 実行時の確かめ: 形式の OPTIMAL の機能に BLIT_SRC、BLIT_DST、SAMPLED_IMAGE_FILTER_LINEAR がなければ契約の誤り(案: `ContractError::MipsUnsupported`)。usage には blit の両端(TRANSFER_SRC と TRANSFER_DST)が要る(`ImageUsage` の `copy_src` と `upload_dst`、または新しい欄。G1 で決める)。同じ画像の alias(同じ BO の別の import)は今の `TargetIsInput` と `AliasedImport` の規則のまま。
   - ミップの生成は上げではないので、4 の順の規則に入らない(層のパスの後に記録する)。

8. **sampler `LinearMipmap`**(G1): magFilter と minFilter は LINEAR、mipmapMode LINEAR、CLAMP_TO_EDGE、minLod 0、maxLod `VK_LOD_CLAMP_NONE`、異方性は有効で `maxAnisotropy = min(16, maxSamplerAnisotropy)`。
   - `samplerAnisotropy` を装置の要件にし(`DeviceFacts` と `check_requirements`)、装置を開くときに有効にする(今は有効にしていない。A770 は最大 16)。
   - 今の `Nearest` と `Linear` は変えない(`max_lod(0.0)` で level 0 だけを読む)。1 level の画像では同じ絵なので、今のゴールデンは変わらない。
   - koke-gpu と koke-render の `Filter` に `LinearMipmap` を足す。概観の縮図(expo、switcher)のミップの写しだけが使う。

9. **unsafe の場所は増えない**(決定 1): どれも koke-gpu の許可した 8 つのモジュール(device、image、pipeline、submit)の中の変更で、新しい FFI のモジュールも `check-deps.sh` の表の変更もない。公開の API は safe のままで、ash の型を出さない(決定 3)。

10. **パイプラインの作成の時間**: 効果の種類 × 描き先の形式でパイプラインが増える。起動のときに全部作り、時間を測る(G0 で今のものを、G2–G4 のシェーダがそろった後にもう一度。PR-12)。150 ms を越えたら、ディスクの `VkPipelineCache`(キャッシュの場所の下)を足すかを CP で決める(利用者の GLSL の前提でもある)。

11. **試験**(G0、G1)
    - L0(`check.sh`): 要件の表(`maxPushConstantsSize` が 256 未満、`samplerAnisotropy` のない偽の装置を断る)、正規化した型の比較の表(同じ、片方なし、前の部分、`vec4` と `ivec4`、row と column の major、array の stride、入れ子の offset)、格子の添え字と overflow、ミップの検査の表(0 level、上限、1×N、NPOT、usage、overflow)、操作ごとの push のバイトの見本。
    - contract の見本(`crates/koke-gpu/shaders/contract/`): `push144` と `push_row_major144` を「断る」から「受ける」へ。`push256`(vec4 16 個。境の値で受ける)と、256 B を越えるもの(vec4 16 個と float 1 つで 260 B。断る)を足す。段の間の食い違いの組(上の表の断るもの)と前の部分の組(受ける)を足す。`binding1` を受けるへ、`binding2` を断る見本として足す。今の全部のシェーダが通る。
    - L3(`check-gpu.sh`): 4 の上げの順の試験、ミップの各 level の中身(4K、奇数、NPOT、1×N。Vulkan の linear の blit を再現する CPU の参照と ±1 コード。m4-plan 6.2)、生成の後に画像全体が Sampled、失敗と Drop で確定しない、`TargetIsInput` が level をまたいで断る、形式の機能のない偽の装置で契約の誤り、binding 0 だけのシェーダと binding 1 を使うシェーダが描ける、今の全部のゴールデンが変わらない。時間: 4K の画像 1 枚のミップの生成 ≤ 0.3 ms(`#[ignore]` の計測)。縮図の見た目(LOD と異方性)のゴールデンはミップの中身の試験と分ける(PR-11)。

### 悪い点・影響

- 256 B の push と `samplerAnisotropy` の要件で、A770 のほかの装置(lavapipe など)では開けない。試験の装置は A770 だけ(m4-plan 8 章のリスク表のとおり)。
- 2 つの段の照合で、今まで黙って通っていた食い違いのあるシェーダは作れなくなる(G0 の最初の表で確かめる)。
- 上げの順の契約は 3 つの形(印、上げ、印のないパス)になり、`Submission` の記録の状態が 1 つ増える。
- binding 1 の分、`RenderPass::draw` の形が変わる(呼び手は koke-render の `FrameRecorder` だけ)。

### 追記: M4 の G2 と G3 の実装(2026-10-10。M4 の波 2 の作業者 1)

M4 の波 2 の G2(面と crossfade)と G3(SDF の形)で、共有のレイアウトの中に koke-render のパイプラインを 3 つ足した(ブランチ `m3` の 7d702ec の上)。決定と上の追記 M4 の 1–11 は変えない(レイアウトの変更はない。足し算だけ)。unsafe の場所は増えない(シェーダは今の `PipelineKind::shaders` の 1 か所で、`scripts/compile-shaders.sh` が spirv-val で確かめ、`tests/shaders.rs` が元と同じことを見る)。

1. **パイプライン**(どれも `Geometry::Quad`、FP16 のシーン、`Blend::PremultipliedOver`):

   | 種類 | 段 | push block | sampler | 使い手 |
   |---|---|---|---|---|
   | `Plane` | `plane.vert` + `plane.frag` | 152 B: 前の部分 `{corner[4], drawn}` 80 B、`plane`、`radii`、`tint`(vec4)、`uv_origin`、`uv_s`、`uv_t`(vec2) | binding 0 | `DrawOp::Plane` |
   | `Crossfade` | `plane.vert` + `crossfade.frag` | 180 B: `Plane` の 152 B、`uv2_origin`、`uv2_s`、`uv2_t`(vec2)、`t`(float) | binding 0(古い)と 1(新しい) | `DrawOp::Crossfade`(binding 1 の最初の使い手。決定の 5) |
   | `Sdf` | `plane.vert` + `sdf.frag` | 176 B: 前の部分 80 B、`color`、`rect`、`radii`、`cut_rect`、`cut_radii`(vec4)、`width`、`sigma`(float)、`kind`、`cut`(uint) | なし | `DrawOp::Sdf` |

   - `plane.vert` は前の部分だけを宣言し、3 つのフラグメントの段がそれを含む block を持つ(push block の照合の「前の部分」。3)。`corner[i]` は描く四角の 4 隅の clip 座標 `(x, y, 0, w)`(strip の順: 左上、右上、左下、右下)で、`w` が窓の平面の透視を運ぶ(透視の正しい補いは `gl_Position.w` から。m4-plan 3 の 12)。`drawn` はその四角の平面の単位の座標で、`v_local` に補われる。
   - CPU の詰め方: `plan::{PlaneQuad, PlanePush, CrossfadePush, SdfPush}` とバイトの見本の L0(`plane_and_shape_push_bytes_follow_the_glsl_block_layout`。4.3 の「CPU の詰め方」)。どれも 256 B の中。
   - 縁の被覆は `dFdx` / `dFdy` で取った平面の単位の画面の画素あたりの変化と、形の距離の勾配から(`s = |(g·∂p/∂x, g·∂p/∂y)|`、被覆 `clamp(0.5 − d / s)`)。形の距離の微分を取らないので、2×2 の組の粗い微分でも、整数の画素の恒等の面は全か無かになる。
   - ループのあるシェーダ(m4-plan 6.5): `sdf.frag` の影の角は、定数の上限(片 4 つ × 点 8 つ)のループ。
2. **`texture.frag` の色の掛け算**: `o = texture(tex, v_uv) * pc.color`(前は `* pc.color.a`)。koke-render の押しは `[α; 4]` なので、今の絵は変わらない(今のゴールデンが通る)。M4 の後に tint を押す使い手が出ても足し算でよい(m4-plan 5 章の G2「`texture.frag` で `pc.color` を全部使う」)。
3. **パイプラインの作成の時間**(上の追記 M4 の 10、G0 の 9 の続き): `Renderer::new`(13 のパイプライン)は、Mesa のシェーダのキャッシュが温かい起動で 7.6 ms、キャッシュを切った起動(`MESA_SHADER_CACHE_DISABLE=true`)で 232 ms(どちらも validation つきの GPU 試験 `the_renderers_pipelines_are_created_at_start`)。冷えた起動は 150 ms を越えるので、ディスクの `VkPipelineCache` を足すかは CP-M4-2 で決める(m4-plan 4.3 の注)。作業者の推奨は足さない: 冷えるのはドライバかシェーダが替わった後の最初の 1 回だけで、Mesa のディスクのキャッシュがその後を温かくし、自前のキャッシュは無効化と置き場の規則(利用者の GLSL の前提)を足す(G4 の網のパイプラインの後にもう一度測る)。

## 参照(この追記)

- m4-plan 3 の 11、3 の 16、4.3、5 章の G0 と G1、6.2、12 の 20。judgment-log J-166(crossfade の形)。Codex の計画の見直し PR-10、PR-11、PR-12、PR-13(git の外の `target/m4/plan/triage.md`)
- `docs/research/evidence/m4-p0/README.md`(2 章、6 章の 1、7 章、8 章、9 章)、`docs/research/evidence/m4-p0/spike.patch`(`crates/koke-gpu/src/submit.rs`、`tests/gpu_tests.rs`)
- ADR-003 の追記 M4(層とスナップショットの記録の順)、ADR-005 の追記 M4(画像の台帳の種類)、ADR-027(効果の描画と fx)
- コード(koke-gpu): `src/spirv_iface.rs`、`src/pipeline.rs`、`src/image.rs`、`src/submit.rs`、`src/device/requirements.rs`、`src/device/open.rs`、`shaders/contract/`

## 追記: M4 の G0 と G1 の実装(2026-10-10)

上の追記 M4(草案)を、M4 の波 1 の G0 と G1(koke-gpu)で実装と照らした。決定 1–11 は変えず、草案が「案」や「G0 / G1 で決める」とした所を次のとおり決めた。上げの順は案 (c) のまま(J-643。ユーザーが (a) か (b) を選べば、追記 M4 の前書きの手順で直す)。

1. **上げの順(4)**: 入口は `Submission::render_before_uploads(target, load, area, inputs)`(`render` と同じ引数で、印だけが違う)。誤りの変種は `ContractError::PassOrder`。順は純粋な `submit_plan::RecordOrder`(`admits(Step)` と `after(Step)`。`Step::{PassBeforeUploads, Upload, Pass}`。L0 `record_order_table`)が持ち、誤りの検査は記録より前、状態の進みは記録の後。`record_upload` は開いたパスを先に閉じる。
   - L3 `a_pass_before_uploads_samples_the_old_texels`: 草案の手順(同じ submit で A を上げ、印のあるパスで sample し、B を上げる)は 4 の規則(印のあるパスはどの上げよりも前)と食い違い `PassOrder` になるので、A は前の submit で上げた。印のあるパスが texture.frag で T を sample して R の全面を描き、同じ submit で T に B を `upload` と `record_upload`(staged)の両方で上げ、R と T を写す。R は A、T は B、同期の検証は 0 件。
   - L3 `a_pass_before_uploads_after_an_upload_or_a_pass_is_refused`: 印のあるパス 2 つ → 上げ → 印のあるパスは `PassOrder` → 印のないパス → 上げは `UploadAfterPass`、印のあるパスは `PassOrder`。断った後も submit は通る。
   - `upload_after_render_is_error` と `staged_upload_is_recorded_by_a_later_submission` は (c) でもそのまま成り立つので変えなかった(P0 の差分の書き換えは案 (a) のもの)。koke-gpu の GPU 試験は全部回した(koke-gpu と koke-render で 481 本)。
2. **binding 1(5)**: `ShaderInterface.samples: [bool; 2]`(`spirv_iface::SAMPLER_BINDINGS`)。同じ binding の 2 つ目は "more than one image sampler at one binding"、binding 2 以上と set 0 でないものは "the image sampler must be set 0, binding 0 or 1"。`RenderPass::draw(p, push, texture)` は binding 0 だけの形のまま残し(呼び手の koke-render の `FrameRecorder` と試験を変えない)、`RenderPass::draw_textures(p, push, Textures)`(`Textures = [Option<(usize, Filter)>; 2]`)を足した。binding 1 の stage は草案の「フラグメントの段」でなく binding 0 と同じ VS | FS にした(段ごとの検査が binding 0 と同じ規則で済み、違いは layout の stage flags だけ)。見本: `binding1`(受ける)、`binding01`(受ける。L3 `a_pipeline_samples_binding_0_and_1` で 2 つの入力を別々に読む)、`binding2`(断る)。
3. **push block の照合(3)**: 正規化した型は `spirv_iface::Layout`(`Scalar`、`Vector`、`Matrix`(行と列と `MatrixLayout`)、`Array`(長さと stride)、`Struct(Vec<Member { offset, layout }>)`)。大きさの数え方もこの型の `size` に移した(式は前のまま。前の試験が通る)。比べ方は `push_blocks_match`(L0 `push_block_comparison_table`)。今のシェーダの block の表(G0 の最初の確かめ):

   | crate | 段の組 | 頂点の段の block | フラグメントの段の block | 判定 |
   |---|---|---|---|---|
   | koke-gpu(試験) | quad.vert + solid / texture | `{vec4, vec4, vec4}` 48 B | 同じ | 同じ |
   | koke-gpu(試験) | fullscreen.vert + encode / heavy | なし | 48 B / 4 B | 片方なし |
   | koke-gpu(試験、M4) | grid.vert + solid | `{vec4, vec4, vec4, uvec4}` 64 B | 48 B | 前の部分 |
   | koke-render | quad.vert + solid / texture | `Quad {vec4, vec4, vec2, vec2, vec2}` 56 B | 同じ | 同じ |
   | koke-render | quad.vert + invert | 56 B | なし | 片方なし |
   | koke-render | fullscreen.vert + encode / delay / hang | なし | あり | 片方なし |

   どれも通る(koke-render の `plan.rs` の全部のパイプラインの種類の `check_shader_pair` の試験も)。断る見本: `push_ivec4`(vec4 と ivec4)、`push_mat` と `push_mat_row_major`(major)、`push_array` と `push_array_std140`(stride 4 と 16)、`push_nested` と `push_nested_std140`(入れ子の offset 4 と 16)、`push_offset16`(最上位の offset)、MatrixStride の書き換え(16 と 32)。受ける見本: `push_prefix.vert`(前の部分)、`push_mat` の組。
4. **push の範囲(2)**: `MAX_PUSH_BYTES = 256`。`push144` と `push_row_major144` は受けるへ移り(144 B)、`push256` を受け、`push260`(260 B)を断る。L3 `a_push_block_of_256_bytes_reaches_the_shader` がフラグメントの段で 256 B を読み、257 B の push を `PushConstantsTooLarge` で断る。要件は `DeviceFacts.max_push_constants_size` と `sampler_anisotropy`(理由 "a push constant range of 256 bytes"、"the samplerAnisotropy feature")。
5. **Grid(6)**: `Geometry::Grid { cols, rows }`、`Geometry::vertex_count()`、`Geometry::grid_point(index)`(頂点の順の定義: セル `index / 6` を行ごとに、角 (0,0) (1,0) (0,1) (0,1) (1,0) (1,1)。L0)。誤りは `OutOfBounds { what: "grid geometry" }`。koke-gpu の試験シェーダ `grid.vert` が同じ順を GLSL で持ち、L3 `a_grid_pipeline_draws_every_cell` が 4×3 の全部のセルを描く。
6. **ミップ(7)**: usage の新しい欄は足さず、2 level 以上の画像に `sampled`、`copy_src`、`upload_dst` を求めた(`MissingUsage`。純粋な `mip::check_levels`)。形式の機能は `create_image` で確かめる(`generate_mips` は作れた画像にしか呼べないので、そこでは誤りにならない)。「形式の機能のない偽の装置」の試験は、偽の装置を作る入口がないので純粋な `mip::check_features` の L0 にした。`maxMipLevels` を越える数も `OutOfBounds { what: "mip levels" }`。level を写す API は公開せず、crate の中の GPU 試験の `copy_level_to_host` だけ(`copy_to_host` はミップのある画像の level 0)。1 level の画像の `generate_mips` は Sampled にするだけ。blit の barrier の stage は BLIT(純粋な `barrier::{mip_begin, mip_level_filled, mip_end}`、範囲は `barrier::Levels`)。
   - 参照との差: A770 の blit は重みを subtexel の精度(8 ビット)に丸めるので、全幅のノイズでは参照から 1.5 コードまでずれる(RGBA16F で全幅 0.003 を見た)。中身の試験の模様を中央の 64 コード(RGBA16F は 0.25)の幅に限り、±1 コード(RGBA16F は 2^-9)に収めた。参照は GPU の上の level から作り、丸めを次の level に持ち越さない。
   - 時間: 4K の RGBA8(12 level)の生成は 0.32 ms、63×17 は 0.06 ms、300×199 は 0.09 ms(GPU の時刻。validation つきの GPU 試験の実行。11 の ≤ 0.3 ms は `#[ignore]` の計測 `submit::gpu_tests::mips::measure_the_4k_mip_generation`(validation なし、50 回の中央値。見直しで足した)で、まだ走らせていない。m4-plan 6.3 の MipGen の予算は 1.0 ms)。
7. **sampler(8)**: `Filter::LinearMipmap`。L3 `the_mip_sampler_reads_the_level_of_the_scale`: 64×64 のノイズを 8×8 に描くと、`LinearMipmap` は level 3 との平均の差が 3 コード以下、`Linear` は 15 コード以上。koke-render の `ops::Filter` には足していない(使い手の E9 で足す)。
8. **台帳**: ADR-005 の追記 M4 の 2 の `MemoryCategory::{Layer, Snapshot, PoolReturning, PoolIdle}` と `Image::count_as` も、`memory.rs` の持ち主としてここで入れた(ADR-005 の追記 M4 の G1)。
9. **パイプラインの作成の時間(10)**: koke-render の `Renderer::new`(10 のパイプライン)は 3.0 ms(GPU 試験 `the_renderers_pipelines_are_created_at_start`。validation つき、Mesa のシェーダのキャッシュが温かい状態。冷えた起動は測っていない)。150 ms には遠い。G2–G4 の後にもう一度測る。
10. unsafe の場所は増えない(9 のまま): 新しい unsafe は `image.rs` の形式の照会と `submit.rs` の `cmd_blit_image2`、`pipeline.rs` の sampler の作成だけ。新しい純粋なモジュール `mip`(level の数、大きさ、blit の連なり、形式の機能)は unsafe を使わない。

## 追記: M4 の G5 の GPU の部分(2026-10-10。M4 の波 1 の作業者 1)

ADR-005 の追記 M4 の 2 の数え方のために、koke-gpu の公開 API を 2 つと台帳の種類を 4 つ足した。決定は変えない。unsafe の場所は増えない(`image.rs` と `memory.rs` の中で、Vulkan の呼び出しは変えていない)。

1. `MemoryCategory::{Layer, Snapshot, PoolReturning, PoolIdle}` と `census_keys::{IMAGE_LAYER, IMAGE_SNAPSHOT, IMAGE_POOL_RETURNING, IMAGE_POOL_IDLE}`。
2. `Image::count_as(category)`: 共有された画像のメモリを、以後別の種類で数える(`Block::count_as` を `pub(crate)` にし、`ImageInner` のブロックを `RefCell` に入れた。Drop は `get_mut` で取る)。台帳の数だけを替え、Vulkan に触れない。
3. `Image::last_use() -> GpuPoint`: その画像を使った最後の成功した submit の点(`ResourceState::last_use`。なければ `ZERO`)。koke-render のプールが、返した画像を空きに移してよいかを見る。


## 追記: M4 の波 1 の統合(2026-10-10)

1. **重なった足し算**: 上の 2 つの追記(G0 と G1 の実装の 8、G5 の GPU の部分の 1 と 2)は、同じ `MemoryCategory::{Layer, Snapshot, PoolReturning, PoolIdle}`、キー、`Image::count_as`(ブロックは `RefCell`)を別々に入れていた。統合で `memory.rs` の持ち主の G の形を 1 つ残し、G5 の GPU の部分の `Image::last_use` を足した(試験は G の `generation_images_have_their_own_census_keys` を残し、同じ中身の `pool_images_have_a_census_key_per_state` は入れなかった)。
2. **`GpuDevice::image_bytes(&ImageDesc) -> Result<u64, GpuError>`**(公開): 画像を作らずに、作れば確保して台帳が数えるバイト(`vkGetDeviceImageMemoryRequirements`。Vulkan 1.3 の core)。プールの予算が確保の前に使う(ADR-005 の追記 M4 の波 1 の統合の 2)。create info とその検査(大きさ、形式の限り、level、ミップの形式の機能、usage)は `image::checked_info` に出して `create_image` と分け合うので、断るものも同じ。新しい unsafe の呼び出しは `image.rs` の中(許可したモジュール)で、unsafe の場所は増えない。
3. **順序**: `ImageFormat` と `ImageUsage` に `PartialOrd`、`Ord`、(`ImageUsage` に)`Hash` を足した。プールの鍵(`BTreeMap`)にするためで、順に意味はない。

## 追記: CP-M4-1 の直し、H1 の束(2026-10-11。生成の直後の sample の L3)

決定もコードも変えない。G0 と G1 の実装の 7 の L3 は、生成の後に level 3 を写してから描いていた。写しが画像全体を CopySrc に移し、描画の前に CopySrc → Sampled の barrier が入るので、`mip_end` の直後に sample する道は validation の下で一度も通っていなかった。

1. `the_mip_sampler_reads_the_level_of_the_scale`: level 3 の写しを 2 つの描画の後に移した。最初の描画(`LinearMipmap`)が、同じ submit で生成の直後に barrier を足さずに読む。
2. `a_generated_chain_is_sampled_after_its_submission`: 状態の確かめの後、生成の fence を待たずに次の submit を始め、`LinearMipmap` で 8×8 に描いて 0.5(128 ±1 コード)と比べる(submit をまたぐ道)。
3. 試験が落ちうることの確かめ(木の写しで `mip_end` を変えた。CoreAndSync): 2 つの barrier の `dst_access` を NONE にする変異と、最後の level の barrier を BLIT / TRANSFER_READ で待つ変異は、1 の新しい順だけが `SYNC-HAZARD-READ-AFTER-WRITE`(`vkCmdDraw`)で落とし、元の順の 2 つの試験は通った。元の level を TRANSFER_SRC のまま残す変異は 2 が `VUID-vkCmdDraw-None-09600` で落とす(元の `a_generated_chain_is_sampled_after_its_submission` は通った)。submit をまたぐ 2 は、前の 2 つの変異を同期の誤りとして報告しなかった。記録は `target/m4/cp1-fix/red/H1-1/`(git の外)。

## 追記: M4 の G4(2026-10-11。M4 の波 3 の作業者 2。網のパイプライン)

上の追記 M4 の 6(`Geometry::Grid`)の初めての使い手。決定は変えない。

1. **`PipelineKind::Mesh`**(koke-render の 14 本目のパイプライン): `mesh.vert` + `plane.frag`、premultiplied over、`Geometry::Grid { cols: 32, rows: 32 }`(6144 頂点の TRIANGLE_LIST。頂点バッファなし)。断片の段は面(`DrawOp::Plane`)のものをそのまま使い、新しい fragment shader は足していない。
2. **push block `Mesh`**(240 B、std430。`plan::MeshPush`): 前の 8 つの member(`vec4[4]`、`vec4`、`vec4 plane`、`vec4 radii`、`vec4 tint`、`vec2` × 3)は plane.frag の block `Plane` と同じ形と offset で(上の追記 M4 の 3 の「前の部分」の規則で照らし合う)、名と意味は網のもの(`points_a[4]` は制御点 0–7、2 つ目の `vec4` は Framebuffer の px から clip への写し)。byte 160 から `vec4 points_b[4]`(制御点 8–15)、byte 224 から `uint kind`、`float t`、`float margin`、`uint cells`。格子のセルの数を push で渡すので、GLSL に格子の大きさの定数はない(パイプラインの形と push の `cells` は同じ `MESH_CELLS`)。バイトの見本は `plan::mesh::tests::mesh_push_bytes_follow_the_glsl_block_layout`。
3. **頂点の段のループ**(m4-plan 6.5): Bernstein の和(4 × 4)と縁の軸(2)の回数が定数のループだけで、頂点ごとに面を最大 3 回評価する。暴走しうるループはない。先に小さな L3(128x96 のゴールデン)で通した。
4. **パイプラインの作成の時間**(G0 の 9 と上の追記の 3 の続き。G4 の後にもう一度): `Renderer::new`(14 のパイプライン)は Mesa のシェーダのキャッシュが温かい起動で 6.6 ms、キャッシュを切った起動(`MESA_SHADER_CACHE_DISABLE=true`)で 252 ms(どちらも validation つきの `the_renderers_pipelines_are_created_at_start`。前は 13 本で 7.6 ms と 232 ms)。ディスクの `VkPipelineCache` を足すかは CP-M4-2 のまま。

## 追記: M4 の V8(2026-10-14。パイプラインのディスクのキャッシュを決めた)

上の追記 M4 の 10、G2 と G3 の 3、G4 の 4 で CP に回した、ディスクの `VkPipelineCache` を足すかを決めた(J-961 を閉じる。J-1078): **M4 では足さない**。`Renderer::new` の 14 本は Mesa のシェーダのキャッシュが温かい起動で 6.6 ms、冷えた起動(`MESA_SHADER_CACHE_DISABLE=true`)で 252 ms(validation つき)。冷えるのはドライバかシェーダが替わった後の最初の 1 回だけで、Mesa のディスクのキャッシュがその後を温める。自前のキャッシュは置き場、無効化(ドライバ、装置、kokeWM のビルド)、壊れたファイルの扱いの規則を足し、その割に得るのは更新の後の 1 回の約 0.25 秒。決め直すのは、利用者の GLSL(m3-plan 13.5。実行中に作るパイプラインが増える)を入れるとき、または S8 で冷えた起動が気になったとき。

## 追記: M4 の E3 と E5(2026-10-14。M4 の波 4 の作業者 1。網の部分と写し、面の sample の clamp)

上の追記 M4 の G4 の push block と断片の段の続き。決定は変えない(block の形とパイプラインの数は変えない)。

1. **squeeze の部分と写し**: `MeshSurface::Squeeze` に媒介変数の部分(`part`)と、squeeze の空間から framebuffer への affine(`onto`。出力の変換)を足した。push の場所は squeeze で使っていなかった所: 部分は `points_a[2]`(点 4–5。u0, v0, u1, v1)、写しの行は `points_b[0]`、`points_b[1]`(点 8–11。(a, b, tx, 0)、(c, d, ty, 0))。`mesh.vert` は部分で媒介変数を写してから squeeze し、写しを当てる(縁の伸びも写した後の画面の距離で)。Bezier の面の部分と写しは CPU で制御点に畳む(push は今のまま)。L0 は部分と写しの点ごとの一致、外接の proptest(部分と 8 つの変換)、push の見本。GPU 試験 `meshes_match_the_reference` に「回した出力の squeeze の部分」を足した。
2. **面の sample の clamp**: `plane.frag`(面、網の断片の段)は sample の座標を、sample する矩形(uv の平行四辺形の外接)の半 texel の内に clamp する(`textureSize`。capability は `ImageQuery` の内)。プールの画像の一部(層、スナップショット)を sample する面が外の texel を線形に混ぜない。テクスチャの全体を sample する面では sampler のエッジへの clamp と同じ値。CPU の参照(`reference::frame::sample_plane`)も同じ clamp。GPU 試験 `a_part_of_an_image_samples_nothing_beyond_it`(面と網)。crossfade の断片の段(`crossfade.frag`)は作業者 1 では変えず、統合で同じ clamp を古いと新しいの 2 つの sample に入れた(どちらもプールの画像の一部。CPU の参照の crossfade は `sample_plane` で clamp するので、GPU の golden が縁の 1 行で最大 5 ずれた。J-1215)。

## 追記: M4 の波 4 の作業者 LT(2026-10-14。SDF の写しと clip、encode の歪め)

上の追記 M4 の 3(push block の照合)と G2 の SDF の続き。決定は変えない。判断は judgment-log の J-1169、J-1176、J-1199。

1. **`DrawOp::Sdf` の `map` と `clip`**: 形の単位から scene への写し(恒等、wrot が回す窓の回しと一様な拡大、cube の面の透視: homography)と、形の単位の clip(cube の面の縁。`None` はどこでも。J-1199)。計画は `PlanePlace { plane: 形の bounds と clip の共通部分, transform: map }` の quad で描き(`sdf.frag` の `v_local` は形の単位、透視は quad の角の `w`)、縁の被覆は `dFdx(v_local)` で scene の画素の像。clip の縁も同じ被覆(push block `Plane` の末尾、byte 176 の `vec4 clip`。なしは左 > 右の `SdfPush::NO_CLIP`)。push block は 176 B から 192 B に。bounds は写した bounds と 1 画素(`SdfShape::scene_bounds(map, clip)`。角が near plane の後ろなら描かない)、穴は恒等のときだけ(`scene_hole`)。バイトの見本は `plan::tests` の push の配置の試験。
2. **encode の歪め**: push block `Encode` に origin(byte 64)の後の `uint warp`(72。0 なし、1 zoom、2 レンズ)、`float a`(76)、`vec2 center`(80)、`float b`(88)を足した(92 B。`plan::WarpPush`、`Push::EncodeWarped`)。歪めた encode は scene を `Source::WarpedScene { filter }`(binding 0、Nearest か Linear)で `textureLod` し、歪めないときは前のまま `texelFetch`。バイトの見本は `plan::tests::a_warped_encode_reads_the_whole_scene_through_its_warp`。

## 追記: M5b の D1(2026-10-16。M5b の波 3 の作業者 D1。色の decode と適応のパイプライン)

上の追記 M4 の 3(push block の照合)と G4 の続き。ADR-029 決定 24(CP-M5b-0 で凍った push の ABI、m5b-tables 4.5.6.1)の実装。共有のレイアウトは変えない(push 256 B、binding 0 と 1)。判断は judgment-log 48.1 の J-2753–J-2776。

1. **5 本のパイプライン**(koke-render の 15–19 本目。どれも FP16 の scene に premultiplied over、`TextureColorReplace` だけ replace): `TextureColorReplace` と `TextureColorOver`(`quad.vert` + `texture_color.frag`)、`PlaneColor`(`plane.vert` + `plane_color.frag`)、`CrossfadeAdapt`(`plane.vert` + `crossfade_adapt.frag`)、`MeshAdapt`(`mesh.vert` + `mesh_adapt.frag`、`Geometry::Grid`)。`plane.frag` と `crossfade.frag` は変えず(コミットした SPIR-V もそのまま)、色の段は別の fragment shader にした(m5b-tables 4.5.6 の J-2302 を閉じた)。
2. **push block**: `texture_color.frag` は `Quad` の 56 B の後、byte 64 から decode の塊 96 B(`vec4 rows[3]`、`ivec4 kinds`、`vec4 levels`、`vec4 chroma`。計 160 B)、`plane_color.frag` は `Plane` の 152 B の後、byte 160 から同じ塊(計 256 B)、`crossfade_adapt.frag` は `Crossfade` の 180 B の後、byte 192 から適応だけの塊 16 B(`vec2`、`uint`、`uint`。std430 では 184 になるので `layout(offset = 192)`。計 208 B)、`mesh_adapt.frag` は `Mesh` の 240 B の後、byte 240 から同じ塊(計 256 B)。照合は 3 段: Rust のバイトの見本(`plan::color::tests`)、SPIR-V の push block の member の offset と型と最後のバイト(`tests/shaders.rs` の `color_blocks_sit_where_the_frozen_abi_puts_them`。前の部分は延ばす元の block と member ごとに同じ)、vertex と fragment の照合(`pipeline_shader_pairs_satisfy_gpu_contract`。M4 の G0)。
3. **binding 1**: `texture_color.frag` は YCbCr の CbCr の plane を binding 1 で sample する(`Source::OpChroma`。いつも線形)。RGB のテクスチャも同じ段なので、binding 1 にも同じテクスチャを渡す(段が宣言する binding には `draw_textures` が入力を求める)。`plane_color.frag` は RGB だけで binding 1 を持たない(効果の面の下の YCbCr は窓の層を通す)。YCbCr の import の plane の view を入力に渡す口は D3 の波 3(それまでの YCbCr のテクスチャは `ContractError::PlanarImport` で断られる)。
4. **シェーダの共有**: `decode.glsl`(伝達関数、α の形、YUV の表 12 行、行列)、`tonemap.glsl`(曲線、clamp、色域の写像、ブレンド空間の変換。ADR-029 決定 24 の 1 つのファイル。D2 が `encode.frag` から使う)、`plane_edge.glsl`(面の縁の被覆と sample の clamp)を `#include`(`GL_GOOGLE_include_directive`)で読む。`scripts/compile-shaders.sh` は `.vert` と `.frag` だけを compile する(include のファイルは SPIR-V を持たない)。どれもループのない直線の式。定数(YUV の表、BT.709 と BT.2020 の行列と輝度の行)は koke-color の値で、L0 が GLSL の文字を読んで f32 で同じことを見る。
5. **パイプラインの作成の時間**(上の追記 M4 の 10、G4 の 4、V8 の続き): `Renderer::new`(19 のパイプライン)は Mesa のシェーダのキャッシュが温かい起動で 9.8 ms(validation つきの `the_renderers_pipelines_are_created_at_start`。前は 14 本で 6.6 ms)。冷えた起動は測っていない(V8 の決めは変えない)。
6. **新しい GPU の持ち物はない**: 5 本のパイプラインは今の `Pipelines`(`Renderer` の中)に入り、作り直し(ADR-021)では新しい `Renderer` と一緒に作り直される。台帳の種類も変えない。

## 追記: M5b の D3R(2026-10-17。M5b の波 3 の作業者 D3R。YCbCr の plane の入力と満たし)

上の追記 M5b の D1 の 3 の続き。ADR-029 決定 29、30 の shader の道の描画。共有のレイアウトは変えない。判断は judgment-log 48.2 の J-2780–J-2799。

1. **plane の入力**: `Input::Plane(&ForeignImage, plane)` が YCbCr の import の色の plane の view(`PLANE_0`、`PLANE_1` の aspect の view。D03 の import が作る)をパスの入力にする。barrier と layout は多面の image 全体(非 DISJOINT の多面の image の barrier は `COLOR` の aspect)で、同じ import の 2 つの plane の入力は 1 つの外部の取得、1 つの暗黙の fence の待ちにまとまる。RGB の import の plane と範囲の外の plane は `ContractError::ColorPlane`、YCbCr の import を 1 つの view で渡すのは今の `PlanarImport`。
2. **満たし**: `GpuDevice::export_filled_ycbcr` はデバイスが書き出した YCbCr の BO を、クレート内の 2 つ目の import(`dmabuf::import_for_fill`。sample の形に `TRANSFER_DST`、作る前に同じ形を照会)で受け、`Submission::fill_planes` が staging の buffer から色の plane ごとの aspect に `vkCmdCopyBufferToImage` で写す(新しい unsafe の塊は 1 つ: パスの外、範囲は plane ごとに丁度、image は `TRANSFER_DST_OPTIMAL`、`TRANSFER_DST` の用途で作った)。staging(使い捨ての `HostAccess::OneShot`。空きの staging の再利用に入れないので、世代ごとの確かめで空きの中身がぶれない)と import は今の `Keep` と遅らせた破棄に乗り、BO には書きの fence が付く。書き出しの image の形は sample と満たしの用途の和。
3. **新しい長く持つ GPU の持ち物はない**: 満たしの import は submit の後に落とし、確かめ(koke-render の `Renderer::check_ycbcr_formats`)の画像とテクスチャは確かめの中で落ちる。作り直し(ADR-021)は工場が新しい世代でもう一度確かめる。

## 追記: M5b の E1(2026-10-22。M5b の波 5 の作業者 E1。WSI の試験のクライアントの unsafe)

m5b-plan 5 章の E1(WSI の試験のクライアント)で、koke-gpu の外に unsafe の場所を 1 つ足した。製品のコードと koke-gpu の安全な API は変えない。判断は judgment-log 54.3(J-3136–J-3156)。

1. **場所**: kokewm-core の example `examples/wsi_client`(feature `wsi-client` でだけ作られる。e2e の `ext_wsi` が回す外のアプリ)の `main.rs` の宣言 `#[allow(unsafe_code)] mod vulkan;` だけ。`vulkan.rs` は koke-gpu と同じく `unsafe_op_in_unsafe_fn`、`clippy::undocumented_unsafe_blocks`、`clippy::multiple_unsafe_ops_per_block` を deny にし、塊ごとに SAFETY を書く。`scripts/check-deps.sh` の許す場所の表に足した(ほかの場所の `allow(unsafe_code)` は今のまま断る)。
2. **koke-gpu を使わない理由**: Mesa の WSI に渡すのは libwayland の `wl_display` と `wl_surface` の生のポインタで、その寿命は Wayland の窓が持つ。koke-gpu の公開の API は ash と Vulkan の型を出さず、Wayland にも依らない(L1 の規則)。WSI の swapchain は製品の描画の道でなく試験のクライアントの持ち物なので、koke-gpu に Wayland の面の型を足すより、試験のクライアントの中に閉じる。ポインタの寿命は型で縛る: `Wsi<'w>` は窓の `WaylandHandles<'w>`(窓を借りる)を持ち、`Presenter` は `Wsi` を借りる。
3. **装置の触り方**: instance は `VK_KHR_surface`、`VK_KHR_wayland_surface`、`VK_EXT_swapchain_colorspace`(validation のときは `VK_EXT_debug_utils`)だけを有効にし、`VK_KHR_display` は有効にしない(ANV は有効なときにカードの primary(KMS)のノードを開く)。装置は render のノードだけで開く。
4. **GPU の持ち物**: 試験のクライアントの装置、swapchain、staging の buffer は製品の世代と作り直し(ADR-021)の外で、プロセスの終わりまでに全部を壊す(validation の層が何か言えば終わりの状態 3)。

## 追記: M7 の G1(2026-11-14。M7 の波 G の 1 回目の作業者 CHK。利用者のシェーダの検査と `ValidatedSpirv`)

m7-plan 4.7 と 6 章の G1(ADR-032 決定 5–8、凍結の表 1.5)で、koke-gpu の外に unsafe の場所を 1 つ足し、補助のコマンドの `posix_spawn`(上の追記 M3-0 の Z19)を検査の子と道具に広げた。決定は変えない。判断は judgment-log の 111 章(J-7154–J-7191)。

1. **場所**: koke-render の `ValidatedSpirv::shaders`(`src/validated_spirv.rs` の `pub fn shaders`)の `#[allow(unsafe_code, reason = ..)]` だけ。`PipelineKind::shaders` と同じく、組み込みの vertex(コミットした `plane.vert` か `mesh.vert`)と利用者の fragment を `ShaderCode::from_validated_words` で包む(unsafe の塊は語ごとに 1 つ、2 つ)。`scripts/check-deps.sh` の `allowed_sites` に 1 行を足した(今の場所と同じく、宣言のすぐ上の許可を 1 回だけ通す)。
2. **根拠(信頼の境)**: `ValidatedSpirv::new` は、検査の子の `spirv-val --target-env vulkan1.3` が受けた語(親は子の返した語の SHA-256 を子の言う hash と照らす。写しの読み直しでは写しの hash とも照らす)だけを受け、純粋な後の検べ(`koke_gpu::spirv_bounds::post`: ループと後ろへの枝と呼び出しなし、重みつきの命令 ≤ 4,096、sample ≤ 16、id の上限 ≤ 65,536、種類ごとの interface と組み込みの vertex との `check_pair`)をここでもう一度通す。SPIR-V の妥当性の残りはこのプロセスで確かめられないので、型の不変条件として子の判定に頼る(計画 4.7 の「親が子に頼るのは `spirv-val` の判定だけ」)。`new` は safe な `pub fn` で、呼ぶのは kokeWM の検査(kokewm-core の `app::shaders`)だけ。kokewm-core は unsafe を持たないまま(決定 2 の例外は今の `copy_rows` と `write_rows` だけ)。
3. **一度だけ**: `ValidatedSpirv` は検査済みの module ごとに 1 回作り(interface の検べはそのとき 1 回)、語は `Arc<[u32]>` で共有する。デバイスの作り直し(ADR-021)のたびには作らない。GPU の持ち物は持たない(CPU の語だけ)ので、作り直しの規則の外。
4. **検査の子と道具の起こし方**(Z19 の広げ): 親は検査の子 `/proc/self/exe --check-spirv`(`kokewm` の `main.rs` は argv[1] で振り分けるだけで、体は kokewm-core)を nix の `posix_spawn` で自分のプロセスグループに起こし(空の信号マスク、SIGINT、SIGTERM、SIGPIPE、SIGXCPU を既定、標準の fd のほかは閉じる、環境は `PATH` だけ)、要求を memfd の標準入力で渡し、答えを 2 MiB までの pipe で読む。壁時計の期限 2 秒を過ぎたら pidfd で SIGKILL を送り、グループ(子の道具)も殺して刈る。子は標準入力を読む前に自分の rlimit(AS 256 MiB、CPU 2 秒、core 0。soft と hard)を rustix の safe な `setrlimit` で掛け、`spirv-opt` と `spirv-val` を `posix_spawnp` で起こす直前に自分の soft の上限を道具の値(AS 192 MiB、CPU 1 秒)に下げ、起こしてから戻す(J-5564 の (b)。`pre_exec` も新しい unsafe もない。道具の hard は子の hard)。
5. **測った**: 子の VmPeak は約 68–69 MiB(debug のビルド)で、下げた soft の 192 MiB の内で道具を起こせる(どの回も `posix_spawn` が通った)。下げた値の継ぎは代わりの道具が `/proc/self/limits` を写して確かめた(soft 192 MiB と 1 秒、hard 256 MiB と 2 秒、core 0)。値と時間は m7-plan G1 の行の注。
6. 試験: koke-render の `validated_spirv::tests`(3 本)、koke-gpu の `spirv_bounds::tests`(17 本)と `spirv_iface::shared_types`(3 本)、kokewm-core の `app::shaders`(39 本)、kokewm の `tests/check_spirv.rs`(本物の子、7 本)。


## 追記: M7 の G4(2026-11-14。M7 の波 G の 1 回目の段 2 の作業者 PIPE。worker の作りのパイプライン、blob、helper)

m7-plan 4.7 と 6 章の G4(ADR-032 決定 5–8、CX2-3–CX2-5)で、`Pipeline` が `Rc` であること(決定 6 のスレッドの規則)を保ったまま、worker のスレッドでパイプラインを作る道を koke-gpu に足し、補助のコマンドの `posix_spawn` をパイプラインの helper に広げた。決定は変えない。判断は judgment-log の 111.6(J-7254–J-7281、確かめ手 J-7282–J-7291)。

1. **Send の作りの道**(`src/pipeline/build.rs`。許した `pipeline` モジュールの子で、新しい unsafe はこの中と `device` の中だけ。koke-gpu の外の許可の表 `allowed_sites` は変えない): `GpuDevice::pipeline_builder` が返す `PipelineBuilder` は `Arc` の共有の状態(ash の device の dispatch の写し、共有の pipeline layout の handle、`CacheIdentity`、門)だけを持ち `Send + Sync`。作った結果は `BuiltPipeline`(生の handle と作ったデバイスの印と epoch。`Send`)で、公開の API には生の handle も vk の型も出ない(決定 3)。主のスレッドが `GpuDevice::adopt` で `Pipeline` に包み(Vulkan を呼ばない)、census に数える。別のデバイスか別の世代の結果は `StaleDevice`、ロストの後は `DeviceLost`。
2. **作りの途中のロスト**(決定 6 と ADR-021 決定 3): デバイスがロストを覚えるとき(`mark_lost`、どの `DEVICE_LOST` も)門を閉じ、始まっていない作りは `BuildError::Closed`。採られずに落ちた結果は、どのスレッドで落ちても孤児としてデバイスへ戻り、デバイスのスレッドが `maintain` か Drop で `vkDestroyPipeline` する(使われていないので点を待たない)。デバイスの Drop は最初に、走っている作りと生きている結果がなくなるのを `DRAIN_DEADLINE`(2 秒)まで待ち、孤児を壊してから今までの順で壊す。期限を過ぎたら、worker がまだデバイスを呼びうるので、デバイスと instance を壊さず `gpu.devices` に数えたまま残し、`GpuDevice::destroy` はそのデバイスを Err で返す(回復の install はその答えで `OldDeviceRetained` として諦める。終了の 1。返されたデバイスの Drop は待ち直さない。確かめ手が直した。judgment-log J-7282)。主のプロセスの作りは blob からで `FAIL_ON_PIPELINE_COMPILE_REQUIRED` を付けるので、作りはミリ秒(測った: 2–12 ms)。
3. **デバイスの feature**: どのデバイスも `pipelineCreationCacheControl` と `shaderDemoteToHelperInvocation`(Vulkan 1.3 で必須)を有効にし、要件に足した。利用者の作り(`build`、`compile`)の interface の検べは、`spirv_bounds` の capability の表を fragment に許す(`check_pair_with`)。組み込みは今の表のまま。
4. **helper の起こし方**(Z19 と G1 の追記 4 の広げ): 親は `/proc/self/exe --make-pipeline` を nix の `posix_spawn` で自分のプロセスグループに起こし(空の信号マスク、SIGINT、SIGTERM、SIGPIPE、SIGXCPU を既定、fd 0–3 のほかは閉じる)、要求を memfd の標準入力で、答えと blob を fd 3 の memfd で受ける(標準出力は `/dev/null`、標準エラーは 4 KiB まで)。環境は `MESA_SHADER_CACHE_DISABLE=true` と kokeWM の環境の `VK_DRIVER_FILES`、`VK_ICD_FILENAMES`、`VK_LOADER_LAYERS_DISABLE` だけ。helper はデバイスを開く前に rustix の safe な `setrlimit` で CPU(soft 10 秒、hard 11 秒)と core 0 を掛ける。RLIMIT_AS と RLIMIT_DATA は使わない(anv はその下で重い作りに SIGSEGV で落ち、上限の越えがドライバの落ちに見える)、RLIMIT_FSIZE も使わない(anv のデバイスの開きが SIGXFSZ で止まる)。親が 10 ms ごとに `/proc/<pid>/status` の VmRSS、`/proc/<pid>/stat` の CPU 時間、答えの memfd の大きさ、壁時計を見て、越えれば pidfd で SIGKILL を送りグループも殺して刈る。`pre_exec` も新しい unsafe もない(kokewm-core は unsafe を持たないまま)。
5. 試験: koke-gpu の `pipeline::build::gpu_tests`(7 本と測り 1 本)、koke-render の `gpu_tests::user_pipelines`(7 本)、kokewm-core の `app::shaders::pipeline_*`(GPU なし 28 本、GPU の `pipeline_helper::gpu_tests` 4 本と測り 1 本)、kokewm の `tests/make_pipeline.rs`。

## 追記: M7 の波 G の 2 回目の段 1(2026-11-14。作業者 JOIN)

決定も G1 の追記の約束も変えない(指揮の選び (d) の J-7187: `ValidatedSpirv::new` の文書の約束のまま。CP-M7-5 がもう一度見る)。judgment-log 112.1 の J-7320。JOIN の結びは `ValidatedSpirv::new` の呼び手を増やさない(検査の再検べ `recheck` だけ。写しの読み直しも子の `Mode::Reread` の答えを同じ `recheck` で受け、写しの hash と照らす)。新しい unsafe はない。検査の子の道具は、kokeWM が検査の始めに `PATH` の絶対のディレクトリで解いた道を子が nix の `posix_spawn` で起こす(J-7223。子に道が渡らないとき(試験)は前のとおり `posix_spawnp`)。helper の止め(`HelperRun::stop`)は親の 10 ms の見張りが pidfd で殺す。

## 追記: M7 の G5(2026-11-14。M7 の波 G の 2 回目の段 1、作業者 TRIAL の確かめ手。時刻の印の範囲)

M3-0 の Z3 の追記の 1(submit のスロットごとに 32 個の query の範囲、印は 31 個まで)を、**64 個の範囲(印は 63 個まで)**に広げた(`KG/device/timestamps.rs` の `QUERIES_PER_SUBMISSION`)。決定は変えない。G5 は利用者のシェーダの描きの組ごとにシーンのパスを分けて印を付ける(`Pass::User`、J-7198。描く数の上限 8 で印は最大 16 増える)ので、ガラスの batch の多いフレーム(batch ごとにシーンとぼかしの印)と合わせて 31 を越え、そのフレームの時刻が全部不明になり、利用者のシェーダの 2 ms の見張り、効果の見張り、描き始めの見積りがそのフレームを見ない(確かめ手の赤: 8 つのガラスの batch と 8 つの利用者の描きのフレームが `Unknown`。koke-render の GPU 試験 `user_draw::a_frame_of_eight_user_draws_between_glasses_stays_timed`)。pool は submit のスロットの数 × 64 の query(1 つ 8 バイト)。判断はjudgment-log 112.4 の J-7359。

統合(2026-11-15、judgment-log 112.5 の J-7375): koke-gpu の GPU 試験 `times_without_timestamps_are_unknown` は 40 の印の submit を不明と期待していたので、63 の印が測れ 64 の印が不明なことを見る形に改めた(統合の門で落ちたのを試験を先に直した。製品のコードは同じ)。

CP-M7-5(2026-11-15、作業者 GPU2、CX15-3): 範囲を広げても 1 つの submit の印の数は縛られない(ガラスの batch ごとに 2 つ)。`Submission::reserve_marks(n)` が印を取り置き、残りが取り置きだけのあいだ `mark_time` は書かずに次の区間へ畳み、`begin_exact_section` と `end_exact_section` は取り置きから利用者の描きの続きだけの区間を作る(submit は畳んだ残りを最後に閉じる)。koke-render は利用者のシェーダを描きうる submission で 2 × 8 + 1 を取り置く。取り置きのない submit の印は前と同じ(63 まで、越えれば不明)。決定は変えない。

## 追記: CP-M7-5 の利用者のパイプラインの像の robustness(2026-11-15。作業者 GPU2、CX15-1)

検べを通った利用者のシェーダでも `texelFetch` の座標は境を検べない(sampler の `CLAMP_TO_EDGE` は整数の読みに効かない)ので、像の外の読みは Vulkan の未定義の振る舞いだった。`VK_EXT_pipeline_robustness` を持つデバイスでは開くときに `pipelineRobustness` を有効にし(デバイス全体の robustness 機能は有効にしない)、`PipelineBuilder::build` と `compile` が作るパイプライン(利用者のものだけ)に `PipelineRobustnessCreateInfoEXT { images: ROBUST_IMAGE_ACCESS_2 }`(robustImageAccess2 がなければ `ROBUST_IMAGE_ACCESS`、buffer と vertex input は `DEVICE_DEFAULT`)を付ける(`KG/pipeline.rs` の `ImageRobustness`、選びは `KG/device/requirements.rs` の `user_image_robustness`)。組み込みのパイプラインは変わらない。どちらもないデバイスは開けるが利用者のパイプラインを作らない(`BuildError::NoImageRobustness`)。helper と主の process は同じ `GpuDevice::open` を通るので blob は合う。新しい unsafe はない(`create_raw` の unsafe の約束に「`robustness` はデバイスが支え、pipelineRobustness を有効にしたもの」を足した)。

## 追記: M8 の W10(2026-12-04。止めの signal の源を落とすときの読みと塞ぎ直し: 決定 2 のまま)

ユーザーの答え「安全なまま窓を狭める」(judgment-log 145.1 の J-12132。145.10 の J-12102 の (b) で、A の勧めの (c) ではない)を、W10 の組 C が試験を先に入れた(145.11 の J-12141、J-12142)。決定は変えない。新しい unsafe も、`scripts/check-deps.sh` の許しの足しも、依存の足しもない。

1. **前の振る舞い**: バックエンドのループが calloop の `Signals` を落とすと、その Drop が SIGINT / SIGTERM / SIGHUP / SIGCHLD の塞ぎを外し、そのときすでに保留の止めの signal(ログアウトの SIGTERM のすぐ後の SIGHUP など)は既定の動きで kokewm を終わらせ、列のログの行と終わりの code を失わせた(J-11473 の残り)。
2. **決定 2 との関わり**: J-12102 の (a)(何もしない handler を置く)は `nix::sys::signal::sigaction` が `unsafe fn` なので、kokewm-core に決定 2 の新しい例外(関数 1 つへの `#[allow(unsafe_code, reason = …)]`)と `check-deps.sh` の許しの足しが要った。決定 2 の例外はユーザーが決めて足すものなので A は選ばず、ユーザーは unsafe なしの (b) を選んだ。kokewm-core の unsafe の場所は増えない。
3. **今の振る舞い**(`crates/kokewm-core/src/app/stop.rs`): `SessionStop::insert_sources` が源を `SessionSignals` に包んで入れる。入れるときに、このスレッドで塞がれている止めの signal(`STOP_SIGNALS`。`app::entry` から移した)を覚え、その上に nix の safe な `SignalFd`(kokewm-core がすでに使う nix の `signal` の feature の中)を作る。ループがそれを落とすとき、落とす直前にその `SignalFd` で保留を読み(1 つずつ INFO「a stop signal came as the session ended; the exit goes on」)、calloop の `Signals` を落とし(塞ぎが外れる)、すぐ塞ぎ直す。読み手の `SignalFd` が作れない(fd がない)ときは WARN を書いて読み手なしで源を入れ、始まりは落ちない(そのセッションの終わりは読み手の前の振る舞い。塞ぎ直しはする。W10 の直しの段: judgment-log 145.11 の J-12159)。 (2026-12-04 の注、W11: 包むのは `prepare_process` になり、Drop は塞ぎ直さず、止めの signal が塞がれていれば calloop の源を放さない: 下の追記「M8 の W11」)
4. **窓は閉じない**: 読みから calloop の塞ぎ外しまでと、外しから塞ぎ直しまで(それぞれ数 µs)に来た止めの signal は今も既定の動きになる。ループに入る前に落ちる源(始まりの失敗)は包まれず、`run_backend` の塞ぎ直しのまま。閉じる形の (c)(calloop の `Signals` を nix の safe な `SignalFd` と calloop の `Generic` の kokeWM の源に替え、その Drop は塞ぎを外さない。これも unsafe なし)は記録した代わり(J-12142)。 (2026-12-04 の注、W11: 窓は閉じた。ユーザーの答え「W11 で閉じる形に (Recommended)」(judgment-log 145.1 の J-12166)で、止めの signal が塞がれていれば calloop の源を放さず、塞ぎを外さない。ループに入る前に落ちる源も包む: 下の追記「M8 の W11」)
5. **試験**(L1。`app::stop::tests` の 3 つ。どれも `testkit::own_process::run_alone` で自分だけのプロセスで走る): `a_stop_signal_pending_as_the_session_loop_drops_its_signal_source_does_not_end_the_process`(SIGTERM で止めた後の保留の SIGHUP でもプロセスは続き、INFO の行が 1 つ。直す前の形では SIGHUP がプロセスを落とした: `target/m8/w10/C/C1/red.log`)と `the_stop_signals_are_blocked_again_as_soon_as_the_session_loop_drops_its_signal_source`、直しの段の `the_signal_source_joins_the_loop_when_no_fd_is_left_for_the_pending_signals_reader`(fd がないときも源は入り、塞ぎ直す。直す前の形では `insert_sources` が EMFILE で落ちた: `target/m8/w10/fix/F4-no-fd/red.log`)。 (2026-12-04 に直した、W11 の文書の段: 前の文は「2 つ。どちらも」で、直しの段の 3 つ目を数えていなかった。W10 の最後の確かめの K1) 注(2026-12-11、151 章の CP2 の段 K。W11#9): 2 つ目は `the_stop_signals_stay_blocked_when_the_session_loop_drops_its_signal_source` に名を改めた(見るのは塞ぎ直しでなく、塞がれたまま)。

## 追記: M8 の W11(2026-12-04。止めの signal の源を放さずに窓を閉じる: 決定 2 のまま)

ユーザーの答え「W11 で閉じる形に (Recommended)」(judgment-log 145.1 の J-12166。W10 の敵の目の見直しが知らせた J-12162 の形)を、W11 の組 C が試験を先に入れた(145.12 の J-12167–J-12171)。決定は変えない。新しい unsafe も、`scripts/check-deps.sh` の許しの足しも、依存の足しもない。

1. **閉じる形**(`crates/kokewm-core/src/app/stop.rs`): `SessionSignals` は源を作ったときに、このスレッドで止めの signal(`STOP_SIGNALS`)が 1 つでも塞がれていたかを覚える。Drop は前のとおり保留を読み(`log_pending_stop_signals`。1 つずつ INFO「a stop signal came as the session ended; the exit goes on」、読めなければ WARN「cannot read the pending stop signals」でやめる)、その後、塞がれていたなら calloop の `Signals` を `std::mem::forget` で放さない(calloop 0.14.5 の `impl Drop for Signals` の `thread_unblock` が走らない)。塞がれていなければ(試験の `Signals::new(&[])` や SIGWINCH だけの源)前のとおり落とし、何も残さない。`ManuallyDrop` は外す枝で `ManuallyDrop::drop` か `take`(どちらも unsafe)が要るので使わない。`std::mem::forget` は safe な std で、kokewm-core の unsafe の場所は増えない(決定 2 のまま)。 注(2026-12-11、151 章の CP2 の段 K。W11#9、W11#5、W11#4): `ManuallyDrop` の理由は誤り: `Option<ManuallyDrop<_>>::take` と `ManuallyDrop::into_inner` は safe で、外す枝も safe に書ける。`std::mem::forget` を残すのは形が単純だから(判断は変えない)。Drop の順を改めた: 先に源を取って、塞がれていれば `forget`(塞がれていなければ手元に持つ)、その後に保留を読み、最後に手元のものを落とす(ログの購読側が panic しても塞ぎが外れない)。読みは多くて `STOP_SIGNALS` の 2 倍(スレッド宛てとプロセス宛てに 1 つずつ保留になりうる)で、送り続けられる止めの signal は残りを塞がれたまま保留にする(L0 `app::stop::tests::the_signal_drain_reads_at_most_twice_the_stop_signals`)。
2. **置き場**(`crates/kokewm-core/src/app/entry.rs`): `prepare_process` が `Signals::new(&SIGNALS)` の直後に包み(読み手の `SignalFd` もそこで、`fd_limit` の上げの前に作る)、`run`、どのバックエンド(nested、headless、TTY の `run` と `run_session`、`check_scanout`)と `SessionStop::insert_sources` も `SessionSignals` を取る。ループに入る前に落ちる源(始まりの失敗)も同じ Drop を通る。W10 の落とした直後の塞ぎ直しと、W8 の `run_backend` の塞ぎ直しは仕事がなくなって外した(`run_backend` はない)。mask が読めなければ止めの signal を塞がれたものとみなす(WARN「cannot read the signal mask; the stop signals are taken as blocked」。calloop の `Signals::new` がいま塞いだばかり)。読み手が作れなければ WARN「cannot make the reader of the pending stop signals; one at the session's end stays pending, unlogged」で、そのセッションの終わりに保留のものは終わりまで保留のまま(kokewm を終わらせない)。
3. **費え**: 止めの signal を塞いだプロセス(製品はプロセスに 1 セッション)では、calloop の源の signalfd と、ループに入った後はループの poller(polling 3.11.0 の `Poller`: epoll の fd、eventfd か pipe の組、timerfd。`Generic` の `Arc` の後ろ)を、プロセスの終わりまで持つ: 約 4 つの fd。SIGCHLD(calloop の mask の中)もループの後に塞がれたまま(クライアントは空の mask で始めるので害はない)。epoll の集まりはほかの源のファイルを開いたままにしないので、DRM と seat の fd は前のとおり離れる。試験のプロセスでは、止めの signal を塞いだスレッドの試験だけが同じものを持つ。
4. **窓は閉じた**: 止めの signal が塞がれている間、セッションの源のどの落とし(ループの中でも、始まりの失敗でも)も塞ぎを外さない。W10 の追記の 4 の窓(読みから塞ぎ外しまで、外しから塞ぎ直しまで、読み手が作れないとき、ループに入る前の源)はなくなった。残るもの: 止めの signal は `prepare_process` から終わりまで既定の動きにならない(J-12142 の (3)。動くループの外で止まれば KILL が要る。W10 と比べて新しく塞がれたまま走るのは、`--tty-check` がループの前に落ちた後の DRM の events と seat の閉じだけ: W10 では `check_scanout` が源を落とした後、`run_backend` が塞ぎ直すまで外れていた。ほかの始まりの失敗の後片付けは、源がバックエンドの引数で、その locals の後に落ちるので、W10 でも塞がれていた。2026-12-04 の直しの段で正した: judgment-log 145.12 の J-12189)、落ちないループでは源も落ちない(W10 の C の残りの 5。2026-12-11、151 章の CP2 の段 K の W11#1: IPC の bind が落ちた始まりは、ループの持ち手を持つ Wayland の listener の源も外し、閉じた listener は accept を戻すタイマも外すので、その 2 つではループが源と一緒に落ちる(`app::runtime::sockets::ClientSockets`)。ほかにループの持ち手を持つ源(IPC の受け、portal の知らせと期限など)は終わりの手順が外すが、終わりを通らない panic では残る(Codex の W11#1 の残り。直していない))、mask が読めない枝は試験がない(unsafe なしに起こせない)。J-12102 の (c)(calloop の `Signals` を kokeWM の signalfd の源に替える)はこの形に替わった。
5. **試験**(L1 は `testkit::own_process::run_alone` で自分だけのプロセス): `app::stop::tests::a_stop_signal_the_drop_cannot_read_stays_pending_instead_of_ending_the_process`(読み手なしで SIGHUP を保留にしてループを落とす: プロセスは続き、3 つは塞がれ、新しい signalfd が SIGHUP を読む。直す前の形では SIGHUP がプロセスを落とした: `target/m8/w11/C/C1/red.log`)、`app::entry::tests::a_stop_signal_pending_as_a_failed_start_drops_the_signal_source_does_not_end_the_process`(`prepare_process` が返したものを、始まりの失敗のように落とす。直す前の形では同じく落ちた: `target/m8/w11/C/C2/red.log`)、そばの守り `app::stop::tests::a_source_of_no_stop_signal_is_released_at_the_drop`(止めの signal を塞がないスレッドの源は落とすと外れる。前後とも通り、赤はない)。L0 `app::stop::tests::a_pending_stop_signal_that_cannot_be_read_is_warned_and_ends_the_reading`(読みの誤りの WARN の道。新しい継ぎ目なので赤はなく、変異で落ちるのを見た)。W10 の 3 つの試験は名を残した。GPU の試験は源の型だけが変わり、build だけ(`target/m8/w11/gpu-pending.txt`)。 注(2026-12-11、151 章の CP2 の段 K): W10 の `the_stop_signals_are_blocked_again_as_soon_as_the_session_loop_drops_its_signal_source` は `the_stop_signals_stay_blocked_when_the_session_loop_drops_its_signal_source` に名を改めた(W11#9)。`entry::run` からバックエンドの最初の失敗までの配線の守り L1 `app::entry::tests::a_backend_that_fails_early_still_tells_a_pending_sighup` を足した(W11#3。nested の始まりの失敗の道で源を `forget` する 1 行の変異で赤: `target/m8/cx151/k/W11-3/mutation.log`)。

## 参照

- [M1a 実装計画](../design/m1a-plan.md)(unsafe の方針(ADR-014)、koke-gpu、validation のゲート、テストの koke-gpu、リスク)
- [設計書 §3.2 Vulkan レンダラ(フレームモデルの 7、メモリモデル)、§3.5 の 3、§6.7 メモリリーク対策](../design/architecture-proposal.md)
- [docs/research/02-vulkan-renderer.md](../research/02-vulkan-renderer.md)、[docs/research/08-memory-lifecycle-testing.md](../research/08-memory-lifecycle-testing.md)
- [docs/research/evidence/vkcore-spike/](../research/evidence/vkcore-spike/README.md)(S1)
- ADR-003(レンダラ境界)、ADR-005(資源の数え方)、ADR-007(crate と依存辺)、ADR-015(外部 dmabuf との同期)
- [M3 実装計画](../design/m3-plan.md)(3 の 18、4.1、4.3、4.4、5 章の Z11、C2、P5、14 章の F5、A1)。ADR-010(キャプチャのスケジューリング。M3-0 で草案)
- 追記 M3-0 の Z2 の作り直しの波 A-1: ADR-021、`target/m3-0/z2-rebuild/plan.md`(4.1、6 の A1–A4 と A9)。コード(koke-gpu): `src/device.rs`(`open_with_diagnostics`、`discard_deferred`、`injected_loss`)、`src/device/quiesce.rs`、`src/device/injection.rs`、`src/submit.rs`(注入の確かめ)、`src/testing/loss.rs`
- 追記 M3-0 の Z2 の作り直しの波 A-2: ADR-021、ADR-005(`vk_smithay.textures`)、ADR-002(Smithay の patch 8)、`target/m3-0/z2-rebuild/plan.md`(4.2、6 の A5–A8)。コード(kokewm-core): `src/vk_smithay/texture.rs`、`src/vk_smithay/texture_table.rs`、`src/vk_smithay/renderer.rs`、`src/vk_smithay/frame.rs`、`src/vk_smithay/gpu_tests/generations.rs`
- 追記 M3-0 の Z3: [M3 実装計画](../design/m3-plan.md)(5 章の Z3、3 の 52)、ADR-005、ADR-021。コード(koke-gpu): `src/timing.rs`、`src/device/timestamps.rs`、`src/device.rs`(`writes_timestamps`、`submission_times`、スロットの範囲)、`src/device/open.rs`(`timestampValidBits` と `timestampPeriod`)、`src/submit.rs`(`mark_time`)、`src/testing/timestamps.rs`
- 追記 M3-0 の Z19: [M3 実装計画](../design/m3-plan.md)(5 章の Z19)、ADR-020(決定 3 と M2 の完了でのユーザーの決定の追記の 3)。コード(kokewm-core): `app/launch/helper_command.rs`、`app/ime_service.rs`(`busctl`)、`app/env_import/user_managers.rs`(`run`)
- 追記 M7 の G4: [M7 実装計画](../design/m7-plan.md)(4.7、4.10、6 章の G4)、ADR-021(決定 3)。コード: koke-gpu `src/pipeline/build.rs`、`src/device.rs`(門、孤児、Drop の待ち)、koke-render `src/user_pipelines.rs`、kokewm-core `src/app/shaders/pipeline_*.rs`、`compile_budget.rs`、kokewm `src/main.rs`(argv[1] の振り分け)
- 追記 M7 の G1: [M7 実装計画](../design/m7-plan.md)(4.7、6 章の G1)、ADR-032(決定 5–8)、[凍結の表](../design/m7-stage4-freeze.md)(1.5、1.7)。コード: koke-render `src/validated_spirv.rs`、koke-gpu `src/spirv_bounds.rs`、`src/spirv_iface.rs`(型の走査のメモと上限)、kokewm-core `src/app/shaders/`、kokewm `src/main.rs`(argv[1] の振り分け)
- 追記 M8 の W10: judgment-log 145.10 の J-12102、145.1 の J-12132、145.11 の J-12141–J-12143、J-12159。コード(kokewm-core): `src/app/stop.rs`(`SessionSignals`、`STOP_SIGNALS`、`SessionStop::insert_sources`)、`src/app/entry.rs`(`run_backend` の塞ぎ直し)
- 追記 M8 の W11: judgment-log 145.1 の J-12166、145.11 の J-12162、J-12142、145.12 の J-12167–J-12171。コード(kokewm-core): `src/app/stop.rs`(`SessionSignals`、`log_pending_stop_signals`、`SessionStop::insert_sources`)、`src/app/entry.rs`(`prepare_process`。`run_backend` は外した)、`src/app/nested.rs`、`src/app/headless.rs`、`src/app/tty.rs`(`SessionSignals` を取る)
