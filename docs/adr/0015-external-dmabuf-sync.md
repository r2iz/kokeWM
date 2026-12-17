<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-015 外部 DMA-BUF との同期

承認済み。2026-10-08 に基本方針を確認した。明示的同期に関する暫定制限 R-01 は、コミットの置き換え時の修正 B2-02 を 2026-10-10 に確認して解除した。

## 背景

DMA-BUF はクライアント、Vulkan、KMS、ネスト先のコンポジタが同じメモリを別々の時点で使う。Wayland のバッファ解放通知だけでは GPU の完了は分からない。読み取りの前に書き込みを、書き込みの前には読み書きの両方を完了させる必要がある。

## 決定

### 1. 外部の描画先の読み書きを待つ

`Target::Foreign` への描画前に、以前の内容を使うかどうかにかかわらず `EXPORT_SYNC_FILE(WRITE)` を呼ぶ。未完了なら GPU の待機セマフォに追加する。送信後は `IMPORT_SYNC_FILE(WRITE)` で完了フェンスを登録する。

[`GpuDevice::import_awaited_target`](../../crates/koke-gpu/src/device.rs) は、呼び出し側が送信ごとに既存の読み書きを待ち、所有者もその間使わないと保証できる場合に限る。image-copy の描画先が該当する。入力用の `import_awaited_dmabuf` は既存の書き込みだけを呼び出し側が待つ。

### 2. 待機と通知の範囲を `ALL_COMMANDS` にする

外部画像を取得するレイアウト遷移も、返却時のバリアと resolve も同期に含める。タイムラインとエクスポート用バイナリセマフォの両方で同じ範囲を指定する。`COLOR_ATTACHMENT_OUTPUT` に絞ると、resolve が終わる前に他のプロセスが読み始める可能性がある。

### 3. キューの所有権を明示的に移す

FOREIGN からの取得では src、返却では dst の stage と access を `NONE` にする。`Load::Preserve` は `GENERAL`、内容を捨てる `Discard` と `Clear` は `UNDEFINED` から取得する。送信前に、使用した全外部画像を `GENERAL` で FOREIGN に返すバリアを記録する。

### 4. 外部との同期を独立して検証する

Vulkan の同期検証からは別デバイスの処理や CPU の読み取りが見えない。`submit_plan` と `barrier` のテストでステージとマスクを固定する。実際の受け渡しは `SecondDevice` からの読み戻しと、ネスト先での grim による撮影で確認する。

### 5. 一つの通知から `sync_file` を一度だけ取得する

送信ごとにタイムラインの値を進め、スロットのバイナリセマフォから一度だけ fd を取得する。複数の利用者にはその複製を渡す。取得に失敗したセマフォは通知済みのままなので、そのまま再使用しない。

`SubmitError::FenceExport` と `SubmitError::FenceAttach` はキューへの送信後に起こる。送信済みリソースは [ADR-014](0014-gpu-resource-ownership-and-unsafe-boundary.md) に従って保持し、デバイスロスト後のスロットは再利用しない。

### 6. インポートは一つのバッファオブジェクトに限る

全プレーンの fd について `fstatfs` の `DMA_BUF_MAGIC` と `fstat` の `(st_dev, st_ino)` を確認する。DMA-BUF でなければ `ImportError::NotDmabuf`、異なる BO が混在すれば `ImportError::PlaneLayout` を返す。`VK_IMAGE_CREATE_DISJOINT_BIT` や `SYNC_IOC_MERGE` は使わない。

[`Submission`](../../crates/koke-gpu/src/submit.rs) は同じ BO の複数のインポートを読み取りに使える。書き込みを伴う場合は一つに限定する。`writes_alias` で競合を事前に検出できる。同じデバイスによる以前の使用はインポートが違っても `OwnWait` で待つ。別名を通じた複数の読み取りに伴うレイアウト遷移の扱いは、同期検証だけでは確認できない（M-ALIAS）。

### 7. 外部の入力画像には読み取りフェンスを付ける

サンプリング後に `IMPORT_SYNC_FILE(READ)` を実行する。失敗時は警告を出す。クライアントが書き込みを再開できるのは決定 10 の保持を終えた後なので、読み取りの安全性はそのフェンスだけに依存しない。

### 8. CPU から読み出せる状態にする

`copy_to_host` はコピー後に `TRANSFER_WRITE` から `HOST / HOST_READ` へのバリアを記録する。読み戻し用メモリは `GpuToCpu` で `HOST_CACHED` を優先する。完了前の `bytes()` は `None` を返す。非コヒーレントメモリでは読み取り前にキャッシュを無効化する。

### 9. クライアントの書き込み完了まで commit を保留する

[`app::explicit_sync`](../../crates/kokewm-core/src/app/explicit_sync.rs) は render node で `supports_syncobj_eventfd` を確認できた場合にだけ `wp_linux_drm_syncobj_manager_v1` を公開する。

- acquire point があれば、その commit 専用の eventfd を待つ。暗黙のフェンスは待たない。
- それ以外は実際の DMA-BUF の全プレーンが読み取り可能になるまで待つ。同じクライアント内で同じバッファの待機を共有する。
- [待機の登録](../../crates/kokewm-core/src/app/implicit_sync.rs) に失敗した場合は、未完了の画像を適用せずクライアントを切断する。待機中の commit 上限はツリーごとに 32、クライアントごとに 1024。
- 切断時や待機するサーフェスがすべて破棄された時点でイベントソースと fd を解放する。後から通知が届いても破棄済みの commit は適用しない。

### 10. GPU の完了までクライアントバッファを保持する

`ClientBuffersInFlight` が `Retirement<Vec<Buffer>>` に最終使用時点とバッファを登録する。フェンスの通知とアイドルタイマーで完了分を解放する。Smithay は最後の `Buffer` を破棄するときに release point を通知する。後続の commit で使用前に置き換えたバッファの release point も取り残さない。

### 11. `VkFence` を Smithay と共有する

`VkFence` は GPU の時点と `Option<Arc<SyncFile>>` を持つ。デバイスへの `Rc` を持たないため `Send + Sync` を満たす。`export()` は fd を複製する。`None` には既に完了した場合と複製に失敗した場合があるので、`is_signaled()` でも確認する。

`Renderer::wait` と `Frame::wait` は次の送信で待つセマフォに変換する。`Frame::finish` は Smithay が `needs_sync` と判定する単なる `SyncPoint::signaled()` を返さない。

### 12. 表示のためにメインスレッドで待たない

GPU への送信後にホストへコミットするか、KMS にフリップを要求する。ネスト先は暗黙フェンス、KMS は `IN_FENCE_FD` を使う。fd を複製できず暗黙同期を使う場合はキューへの登録後に警告する。`needs_sync` かつフェンスが未完了なら `PresentError::NonExportableRenderFence` とし、バッファの経過フレーム数をリセットする。
