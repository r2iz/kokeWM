<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Atomic KMS の非同期ページフリップ

TTY では [出力ごとの許可と VRR の方針](tty-immediate-vrr.md) を適用する。[`DrmPresenter`](../../crates/kokewm-core/src/output/drm.rs) は実際のプレーン構成を確認してから [`ScanoutChain::queue_with_async`](../../crates/kokewm-core/src/output/drm/kms.rs) に要求を渡す。`ScanoutChain::queue` を直接使う場合は常に通常の提出になる。

[Smithay のパッチ 24](../../third_party/smithay/README.md) は、KMS への提出時に受理された要求を呼び出し側に返す。出力設定、描画の周期、VRR の選択は変更しない。[ADR-002](../adr/0002-smithay-tracking.md) 決定 3・4 を参照。

## 提出と完了

`KmsScanout::queue_with_async(request_async: bool) -> Result<(Queued, bool), ScanoutError>` を描画後、従来のフェンス検査を通ったフレームに一度だけ使う。`true` を渡す前に、TTY 側で出力の明示的な許可、全画面の所有者、今回の更新を駆動するバッファとそのコミットに適用済みの[ヒント](tearing-control.md)を照合する。ロック中、切り替え中、カーソルだけの更新、所有者やバッファが確定できない場合は `false` を渡す。合成した主プレーンの画像だけから Smithay はこれらを判定できない。

`false` の場合は Smithay の `queue_frame` を使う。完了待ちのフレームがあれば、次のフレームは提出待ちになり、先のフレームの完了時に通常の経路で提出される。`Queued.modeset` は従来どおりキューに入れる時点の `commit_pending()` で、第 2 要素は常に `false`。

| `true` の場合の Smithay の `submit_frame((), true)` の結果 | `Queued.modeset` | 戻り値の第 2 要素 |
|---|---|---|
| `Some(Modeset)` | true | false |
| `Some(PageFlip)`（通常の要求への再試行を含む） | false | false |
| `Some(AsyncPageFlip)` | false | true |

どちらの経路でも、デバイスが停止中ならフレームの待ち状態にかかわらず `ScanoutError::Inactive` を返す。デバイスが有効で、以前のフレームが完了待ちか提出待ちなら、即時提出用の `submit_frame` は描画済みのフレームを消費せず `Ok(None)` を返す。KMS 側では `ScanoutError::FlipPending` になる。

成功時の第 2 要素をそのフレームの ID とともに完了まで持ち、提示のフィードバックには要求値を使わない。通常どおり対応するイベントで一度だけ `flipped` を呼ぶ。Linux の `drm_mode.h` は非同期への切り替えで最初の 1 枚を垂直帰線に合わせることを許している。第 2 要素が示すのはカーネルが `PAGE_FLIP_ASYNC` 付きの要求を受理したことまで。

## 非同期を試す条件

- 通常の差分更新で、リセット、モード設定、コネクター変更、VRR の変更がない。atomic の有効な CRTC で `DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP` が 1 のときだけ試す。問い合わせ失敗と legacy は通常の経路を使う。
- 主プレーンの FB が替わり、表示する要素の ID、転送元と転送先の矩形、変換、アルファ、フォーマットと修飾子が同じ。他のプレーンは更新も解除もなく、FB と各属性が同じ。直接スキャンアウトと合成の切り替えは通常の経路を使う。
- `build_planes` は静止したカーソルなど、変更のない使用中のプレーンも含める。非同期の要求から省けるのは、表示中と同じと確認したプレーンに限る。ほかのプレーンの変更や解除を含むとき、または非同期の要求を組み立てられないときは、全プレーンの情報を保ったまま通常の経路を使う。
- 非同期の要求には主プレーンの `FB_ID` と、あれば `IN_FENCE_FD` だけを載せる。`NONBLOCK | PAGE_FLIP_EVENT | PAGE_FLIP_ASYNC` で提出する。`EINVAL`、`EOPNOTSUPP`、`ENOSYS` なら、同じプレーン状態とフェンスから通常の要求を組み立てて 1 回だけ再試行する。ほかのエラーと通常の要求の失敗は呼び出し側へ返す。どちらの経路もバッファの提出処理と完了待ちへの移動は 1 回限り。

## 実機なしの検証

`scripts/test-smithay.sh` はプレーン状態の比較、能力の問い合わせ、フラグ、フェンス、再試行と失敗を調べる。`RUST_TEST_THREADS=1 cargo test -p kokewm-core --lib output::drm::` は受理結果の変換と従来の提出・完了処理を調べる。個々のドライバーの受理条件や表示時刻はこの試験では確認できない。
