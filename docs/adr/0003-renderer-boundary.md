<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-003 レンダラの責務とインターフェース

承認済み。2026-09-29 に基本設計を承認し、2026-10-08 に実装と照合した。レイヤーとスナップショットの設計は 2026-11-20 に承認した。J-8259 に対応する。

## 決定

### 1. エフェクト操作はレンダラーから取得する

Smithay の `Frame` は GAT で、汎用コードからすべてのライフタイムに対してトレイト境界を課すとコンパイルできない。レンダラーに `effects` を定義し、フレームの借用期間だけ使える操作を返す。静的ディスパッチを使う。

以下はライフタイムの制約を示す最小構成。`Self: 'f` は必須で、欠けると rust-lang/rust#87479 のエラーになる。

   ```rust
   pub(crate) trait EffectRenderer: Renderer {
       type Backdrop: Clone + 'static;
       type Ops<'a, 'f, 'b>: EffectOps<Error = Self::Error, Backdrop = Self::Backdrop>
       where Self: 'f, 'b: 'f, 'f: 'a;
       fn effects<'a, 'f, 'b>(frame: &'a mut Self::Frame<'f, 'b>) -> Self::Ops<'a, 'f, 'b> where 'b: 'f;
   }
   ```

[実装](../../crates/kokewm-core/src/elements/effect.rs) は `ColorRenderer` を継承する。`Ops` には `EffectOps` に加え、`CursorOps` と `ScanoutOps` も要求する。Smithay の `Rectangle<i32, Physical>` から `koke-geom` への変換は [vk_smithay](../../crates/kokewm-core/src/vk_smithay/mod.rs) に閉じ込める。

### 2. 背景のキャプチャは論理ハンドルで参照する

`BackdropElement` は表示要素ごとに安定した `Id` を持つ。`capture_framebuffer` から `capture_backdrop` を呼び、受け取ったハンドルを `BackdropSlot` に保存する。`draw` では `draw_backdrop` に同じハンドルを渡す。

実際の描画先はフレームの `finish()` で解決する。これにより Smithay のエフェクトキャッシュが GPU 画像の寿命を左右しない。中間画像の再利用とメモリ予算は [ADR-005](0005-resource-census.md) に従う。

### 3. 出力用とレイヤー用のビューを分ける

| ビュー | 責務 |
|---|---|
| `OutputRenderer` | 出力ごとの描画計画を保持し、`DrmCompositor::render_frame` に渡す。シーン、キャプチャ、後処理を扱う。 |
| `LayerRenderer` | `VkRenderer` を借用し、出力のシーンを参照せずに `LayerTarget` へ描く。 |

両方が同じ `ContextId` と `VkTexture` を使う。Smithay のテクスチャキャッシュはコンテキスト単位なので、出力が変わっても同じテクスチャを利用できる。レンダラーの世代が変わったら古いハンドルは解決しない。

[ウィンドウのレイヤー](../../crates/kokewm-core/src/app/window_layers.rs) はサーフェスツリーとポップアップの外接矩形を基準に作る。他のウィンドウが覆う部分や画面外も含めて描くため、出力用の `OutputDamageTracker` は通さない。`LayerStore` は `LayerRevision` が変わったときに再描画する。装飾を含むレイヤーは用途別に管理し、スクリーンショットには専用のキーを使う。

### 4. 描画操作を記録し、フレーム単位で GPU に送る

フレーム内の操作を `DrawOp` として蓄積し、`finish()` でコマンドバッファ 1 本に記録して 1 回送信する。`LayerFrame::finish` は描画要求を登録して通知済みの `SyncPoint` を返す。レイヤーごとに独立した送信は行わない。

[保留中の描画](../../crates/koke-render/src/offscreen.rs) はデバイスの世代ごとに管理する。通常のフレーム、キャプチャ専用の送信、`flush_uploads` のいずれでも、次の順序を守る。

| 順序 | 処理と制約 |
|---|---|
| スナップショット | 最後に送信した内容を保存する。更新前の画像が必要なのでアップロードより先に記録する。 |
| アップロード | 新たにコミットされたピクセルをテクスチャに転送する。 |
| レイヤー | 参照される画像から順に描く。自分自身を入力に使う描画は拒否する。 |
| サムネイルとミップマップ | レイヤーの縮小画像とミップチェーンを作る。 |
| シーンと出力 | シーンを合成し、必要な後処理、出力用エンコードとキャプチャを行う。 |

スナップショットの取得時に新規インポートは行わない。`Texture::has_contents()` が偽の画像や、別世代の画像は使わない。同じ送信で後から描くレイヤーも参照できない。閉じるウィンドウの装飾や影には透明な余白を確保する。

クライアントバッファは描画を登録した時点から保持する。送信成立後にその送信の完了点とともに `ClientBuffersInFlight` に渡す。キューが拒否した場合は保留したまま次の送信に回す。デバイスロスト時の扱いは [ADR-021](0021-device-loss-recovery.md) に従う。

描画の取り消しや記録失敗時には、対象画像を直接・間接に参照する保留中の描画も破棄する。`take_dropped_draws` で呼び出し元に通知し、欠落したスナップショットを使う終了アニメーションを止める。ロック中は保留中のスナップショットを取り消す。

### 5. トレイトの互換性と実機での同期を別々にテストする

`RecordingRenderer` と `RecordingOutputRenderer` で `Renderer` `Frame` `EffectRenderer` の型と操作列を検証する。実際のバッファ取り込み、KMS、フェンスの寿命は GPU テストで確認する。

- メインループは通常のフレームで GPU 完了を待たない。[DRM 出力](../../crates/kokewm-core/src/output/drm.rs) で `needs_sync` が真かつ未完了のフェンスを KMS に渡せない場合は、そのフレームの表示を失敗として扱う。完了済みなら表示できる。
- 同じフレームで内容を A から B に更新すると、スナップショットには A、画面には B が残る。描画元の `wl_buffer.release` は GPU 完了まで送らない。
- 歪みを伴う後処理ではフレームごとに出力全体を更新対象にする。終了後も 1 秒間は全面更新を続ける。エンコードした全画素をホストが再描画しないと歪みが反映されないため。J-1287 に対応する。
