<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-005 リソースの追跡とリーク検出

承認済み。2026-09-29 に基本方針を承認し、2026-10-08 に実装と照合した。GPU 計測とステージングバッファの制限は 2026-10-10、プールと世代ごとの管理は 2026-11-20 に確定した。J-8259 に対応する。

## 決定

### 1. リソースの寿命と使用量を Census で追跡する

プロセス全体のメモリ使用量からは、キャッシュと解放漏れを区別しにくい。[koke-resource::census](../../crates/koke-resource/src/census.rs) が種類ごとに件数とバイト数を記録する。

| 型 | 契約 |
|---|---|
| `CensusKey` | 利用側が定義する静的な名前。同じ名前は同じ種類を表す。 |
| `Census` | `Clone + Default + Send + Sync`。`track` または `track_bytes` で登録し、`snapshot` で全体を読む。 |
| `Tracked` | 所有者と同じ期間だけ保持する RAII ハンドル。複製はできず、`Send + Sync` を満たす。 |
| `CensusSnapshot` | `count` `bytes` `diff` で参照・比較する。件数 0 のキーは未登録と同じ扱い。 |

カウンターは `u64`。オーバーフローやアンダーフローは不変条件の違反としてパニックにする。更新時は共通の `RwLock<()>` を書き込み用に、スナップショット時は読み込み用に取得する。件数だけ減ってバイト数が残るなど、更新途中の状態は観測されない。

### 2. Drop でキーのマップをロックしない

`Tracked` はカウンターと管理情報への `Arc` を保持する。破棄時は共通ロックを短時間取得し、該当カウンターを直接減らす。利用側のコードは呼ばない。スナップショット取得中は完了を待ち、ロックが poison 状態でも内部データを取り出して処理する。

### 3. インスタンスごとに集計する

グローバルな可変カウンターは置かない。同じコンポジタ内では `Census` を共有し、同じプロセスで並列実行されるテスト同士は独立させる。GPU を再構築しても同じ集計を使うことで、前の世代のオブジェクトが残っていれば検出できる。

### 4. テストでは操作前後の差分を検証する

イベント処理とクリーンアップが落ち着いた時点で基準値を取得する。操作後に同じ条件で `assert_census_eq!(base, now)` を実行し、差分があれば種類ごとに表示する。

- `xdg_toplevel` の表示、破棄、切断、ロールだけの破棄を 200 回繰り返す。最後の切断まで解放されないリソースも見つけるため、反復ごとに確認する。
- `WlSurface` や `Window` のコピーを意図的に保持し、対応するカウンターが基準値に戻らないこともテストする。
- 新しいリソースを導入する場合は、先にキーと反復テストを追加する。

[終了時の検査](../../crates/kokewm-core/src/app/selfcheck.rs) はクライアントの切断後に `CLIENT_SCOPED` の 42 項目を確認する。GPU の完了待ちや出力のスキャンアウトが続く間は、その分の保持を考慮する。通常動作中は [census_curve](../../crates/kokewm-core/src/app/census_curve.rs) が 15 分ごとと終了時に使用状況を記録する。

### 5. カウンターを実際の所有者に置く

[アプリケーション側のキー一覧](../../crates/kokewm-core/src/app/census_keys.rs) に数え始めと解放の条件を記載する。

| キー | 何を数えるか |
|---|---|
| `clients` | 接続中のクライアント。`ClientData` に保持する。 |
| `surfaces` | サーバー側データが生きているサーフェス。最後の `WlSurface` 参照とともに `data_map` から解放される。 |
| `toplevels` | `xdg_toplevel` ロールの取得から登録解除まで。マップ状態は `RendererSurfaceState::buffer().is_some()` で別に判定する。 |
| `app.client_buffers_in_flight`、`app.scanout_holds` | それぞれ GPU の読み取り完了まで、表示中のプレーンから外れるまで保持するバッファ。 |
| `app.dmabuf_buffers` | 未接続、接続後未解放、解放後待機中の内訳も記録する。J-11458 に対応する。 |
| `capture.sessions`、`capture.frames`、`capture.waits` | セッション、処理中のフレーム、同期の待機を別々に追跡する。 |
| `color.image_description_objects`、`color.surface_plans` | 色の記述オブジェクトとサーフェスに適用する変換計画。 |
| `ui.text.shadow_raster_bytes`、`ui.text.shadow_work_bytes` | テキストの影のマスクとワーカーの作業領域。 |
| `shell.toplevel_handles`、`shell.workspace_managers`、`idle.inhibitors` | クライアントが作成したプロトコルオブジェクト。 |

### 6. 登録解除と実際の解放を区別する

`WindowRegistry<P>` が世代 ID 付きのレコードを所有する。toplevel の破棄とクライアントの切断が両方届いても、登録解除は一度で済む。`Tracked` は `WindowRecord` に置く。別の場所に `Window` のコピーが残った場合、`toplevels` は減り、`surfaces` は残る。

GPU 画像も同様に、アプリケーションがハンドルを破棄した時点で再利用できるとは限らない。[オフスクリーンプール](../../crates/koke-render/src/pool.rs) は保留中の描画が参照を手放し、最後に使用した GPU 処理が完了してから画像を再利用する。

## プールの上限と解放条件

- [SizeClassPool](../../crates/koke-resource/src/pool.rs) は各辺が 1024 px 以下なら 64 px、超える場合は 256 px 単位に切り上げる。形式や用途に合う空き画像のうち、最後に返却されたものを優先する。
- `Renderer::OFFSCREEN_BUDGET` の初期値は 1 GiB。`GpuDevice::image_bytes` で取得した実際の必要量を使い、使用中、返却待ち、空きのすべてを含める。古い空き画像を解放しても足りなければ `OverBudget` を返す。
- `Image::count_as` で `gpu.image.layer` や `gpu.image.snapshot` から `gpu.image.pool_returning`、`gpu.image.pool_idle` へ集計先を切り替える。保守処理が回収した件数は `Renderer::take_offscreen_returned` で取得する。J-12048 に対応する。
- 保守間隔は 1 秒。1 周期使わなかったレイヤーの参照を外し、空き画像は 2 秒間使わなければ解放する。再構築時には世代ごとにプールを破棄する。
- [ステージングバッファと読み戻しバッファ](../../crates/koke-gpu/src/memory/host.rs) は別枠。小さいもの (アップロードは 4 MiB、読み戻しは 2 MiB まで) は、最初の使用時に作る常時マップ済みの共有領域 (それぞれ 16 MiB と 8 MiB) から切り出す。センサスには切り出した分だけを数え、共有領域の残りは `memory_report` のアロケーター合計にだけ現れる。
- アップロード用と、専用に確保した大きな読み戻し用は、使用後も [空きとして残す](../../crates/koke-gpu/src/staging_pool.rs)。`gpu.buffer.staging_idle` は両方を合わせて最大 4 本、合計 128 MiB まで。共有領域の分から先に手放し、未使用のまま 600 回の GPU 送信が完了すると解放する。
