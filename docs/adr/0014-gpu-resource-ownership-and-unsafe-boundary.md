<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-014 GPU リソースの所有権と unsafe の境界

承認済み。2026-10-08 に基本方針、2026-10-10 にデバイスの世代管理を確定した。共有レイアウト、パイプライン生成、共有メモリと PipeWire の例外を含む拡張は 2026-11-20 に承認した（J-8259）。2026-12-04 の終了シグナル対応で `unsafe` の許可範囲は変更していない。

## 背景

Vulkan では Rust のハンドルを手放した後も GPU が画像を参照する。記録したコマンドが送信されなければ、予定したレイアウト遷移も起きない。そこで、Rust の参照、キューへの送信、GPU の完了を区別し、呼び出し側が Vulkan の破棄順序を知らなくても使える API にする。

## 決定

### 1. Vulkan の FFI を監査対象のモジュールに限定する

ワークスペースでは `unsafe_code` を禁止し、[`koke-gpu`](../../crates/koke-gpu/src/lib.rs) の `device`、`diagnostics`、`dmabuf`、`image`、`memory`、`pipeline`、`submit`、`sync` のモジュール宣言に限って許可する。許可範囲の拡大は [依存関係のチェック](../../scripts/check-deps.sh) とレビューの両方で確認する。

### 2. 他の crate で許可する例外を列挙する

| 箇所 | 許可する操作と条件 |
|---|---|
| `koke-render` の `plan::shaders` と `ValidatedSpirv::shaders` | 検証済みの SPIR-V を `ShaderCode` に渡す。検証の前提は決定 3 を参照。 |
| [`ShmBuffer::copy_rows` と `write_rows`](../../crates/kokewm-core/src/vk_smithay/renderer/shm.rs) | Smithay がアクセスを許す期間内に、サイズ、オフセット、stride を検証して共有メモリを行単位でコピーする。クライアントが変更できる領域への Rust の参照を外に出さない。 |
| `koke-pipewire::spa_fill` | PipeWire のコールバックで受け取るバッファの出し入れ、データとメタデータの設定。借用はバッファを返すまでに終える。 |
| `kokewm-core/examples/wsi_client` の `vulkan` | WSI のテストで Wayland surface を作成する。製品の公開 API には含めない。 |

起動、子プロセス、シグナル処理には例外を設けない。子の環境は起動時に渡す。終了時にハンドラーを追加する案は採用せず、[`SessionSignals`](../../crates/kokewm-core/src/app/stop.rs) が停止シグナルのブロック状態を保つ。ソースの破棄中に SIGTERM などのデフォルト処理が走る競合を防ぐためである（J-12132、J-12166）。

### 3. 公開 API に Vulkan の型を出さない

`ash`、`vk`、`gpu-allocator` の型や生ハンドルを公開しない。形式は `Fourcc` や `Modifier`、失敗は `OpenError`、`GpuError`、`ImportError`、`SyncError`、`SubmitError` などの型で表す。

公開する `unsafe fn` は `ShaderCode::from_validated_words(&[u32])` のみ。`spirv-val --target-env vulkan1.3` で検証した語列を変更せず渡す。組み込みシェーダはビルド時に検証する。利用者のシェーダは `/proc/self/exe --check-spirv` を別プロセスとして起動して検証し、親が返された語列の SHA-256 を照合する。キャッシュから読み戻す場合もハッシュを確認する。

[`ValidatedSpirv`](../../crates/koke-render/src/validated_spirv.rs) はインターフェースを確認した語列を `Arc<[u32]>` で共有する。GPU リソースを含まないため、デバイス再作成後にも再利用できる。

### 4. パイプラインと描画操作の前提を実行時に検証する

[`spirv_iface`](../../crates/koke-gpu/src/spirv_iface.rs) はステージごとに `check`、組み合わせに `check_pair` を適用する。SPIR-V として妥当でも、実際のレイアウトに合わないモジュールは拒否する。

- エントリポイントは対応ステージの `main` が 1 個。許可した capability だけを使う。型の探索結果を ID ごとに記録し、合計 4096 ノードを上限とする。
- set 0 の binding 0 と 1 に 2D float の combined image sampler を各 1 個まで置ける。push constant は最大 256 B で、両ステージが共有する範囲の型と配置を一致させる。
- 頂点入力は組み込み変数のみ。ステージ間の Location と型を照合し、フラグメント出力は Location 0、Index 0 の float `vec4` 一つに限る。
- `texelFetch` の整数座標は `CLAMP_TO_EDGE` では保護できない。利用者のパイプラインでは `VK_EXT_pipeline_robustness` の `ROBUST_IMAGE_ACCESS_2` を優先し、使えなければ `ROBUST_IMAGE_ACCESS` を使う。両方とも使えなければ `BuildError::NoImageRobustness` を返す。組み込みパイプラインは維持する。

`Submission` はデバイスの一致、用途、描画範囲、入力と描画先の重複を調べる。`RenderPass::scissor` は対象範囲に切り詰め、交差が空なら描画しない。`draw` は push constant の長さ、テクスチャの有無と添字、パイプラインとの整合性を確認する。違反は `GpuError::Contract(ContractError)` で返す。

### 5. キューが受理した操作だけをリソースに反映する

[`Submission`](../../crates/koke-gpu/src/submit.rs) はコマンドの記録中、使用したハンドルを保持し、レイアウトと `last_use` の変更を `PendingState` に集める。`vkQueueSubmit2` が成功した時点で反映する。送信前の破棄や送信失敗では変更を取り消す。送信後のフェンス処理が失敗しても、既に GPU に渡した処理の記録は戻さない。

`GpuError::DeviceLost` の後はスロットをリセットも再利用もしない。古い `DeviceEpoch` のハンドルを新しいデバイスで使うと `StaleDevice` になる。[ADR-021](0021-device-loss-recovery.md) を参照。

### 6. Rust の所有権と GPU の使用期限を別々に管理する

画像やパイプラインは `Rc` で共有し、最後の参照を破棄するときに生のリソースを `Garbage` に移し、`retire.defer(last_use, ..)` に登録する。破棄待ちのオブジェクトが `DeviceShared` を強参照すると循環するため、キューには破棄に必要な情報だけを残す。

`GpuDevice::maintain` は完了した `GpuPoint` までを解放する。新たな描画がなくてもフェンスの通知とアイドルタイマーで処理する。通常のハンドルは `!Send` とし、パイプライン生成用のワーカーには専用の `PipelineBuilder` を渡す。ワーカーとヘルパーは同じデバイス要件で生成した blob を扱う。

### 7. 送信単位を一つのコマンドバッファにまとめる

通常のフレームは単一キューに 1 回送信する。`max_in_flight` のデフォルトは 4。バイナリセマフォはタイムラインが完了してから再利用する。通常の描画でメインスレッドを GPU 待ちにしない。外部バッファとの同期は [ADR-015](0015-external-dmabuf-sync.md) に従う。

GPU 時刻のクエリは送信スロットごとに 64 個を確保する。計測点は 63 個までで、上限を超えた場合やタイムスタンプ未対応の場合は所要時間を不明とする（J-7375）。

### 8. メモリの確保と使用量を追跡する

内部画像とバッファは `gpu-allocator` で確保する。`VkMemoryDedicatedRequirements` で専用割り当てを要求または推奨された場合は専用にする。外部 DMA-BUF は fd を複製し、専用メモリとしてインポートする。

ステージング領域、読み戻し領域、オフスクリーン画像は以前の使用が完了してから再利用する。小さなホストバッファは一つの `VkBuffer` を `nonCoherentAtomSize` の倍数で切り分けて共有し、範囲の排他は `ranges.rs` が管理する。読み戻しは `HOST_CACHED` のメモリを優先し、非コヒーレントなら読む前に無効化する。`MemoryCategory` ごとに使用量を集計し、`VK_EXT_memory_budget` があれば `memory_report` にヒープ予算も含める。メモリの集計方針は [ADR-005](0005-resource-census.md) を参照。

### 9. 検証結果はデバイス破棄後まで確認する

`Validation` の選択肢は `Off`、`Core`、`CoreAndSync`。同期検証は `VK_EXT_layer_settings` で有効にする。`Diagnostics` はデバイスより長く保持し、どのスレッドから呼ばれてもコールバック内では panic しない。

GPU テストは `CoreAndSync` で実行し、`GpuTestEnv::finish()` で破棄時のリークも検出する。故意のリークやバリア不足を検出できることも確認する。`VALIDATION_ALLOWLIST` に例外を追加するときは根拠とリンクを添えてレビューする。E2E とネストでは `--validation fatal` の検証エラーを終了コード 2 とする。外部プロセスや CPU のアクセスは同期検証だけでは網羅できない。
