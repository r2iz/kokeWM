<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Atomic KMS の非同期ページフリップ

TTY では[出力ごとの許可と VRR の方針](tty-immediate-vrr.md)に従う。[`DrmPresenter`](../../crates/kokewm-core/src/output/drm.rs) は実際のプレーン構成を確認してから [`ScanoutChain::queue_with_async`](../../crates/kokewm-core/src/output/drm/kms.rs) に要求を渡す。`ScanoutChain::queue` を直接呼ぶと、常に通常の経路でフレームを送信する。

[Smithay のパッチ 24](../../third_party/smithay/README.md) では、フレーム送信時に KMS がどの要求を受理したかを呼び出し側に返す。出力設定、描画周期、VRR の選択は変わらない。[ADR-002](../adr/0002-smithay-tracking.md) の決定 3・4 を参照。

## 提出と完了

描画後に従来のフェンスチェックを通ったフレームごとに、`KmsScanout::queue_with_async(request_async: bool) -> Result<(Queued, bool), ScanoutError>` を一度だけ呼ぶ。

`true` を渡す前に、TTY 側で、対象の出力に対してティアリングが明示的に許可されているかを確認し、全画面表示中のサーフェスを特定する。さらに、今回の更新に使うバッファと、そのコミットで適用された[ヒント](tearing-control.md)を照合する。ロック中や切り替え中、カーソルだけの更新時、サーフェスやバッファを特定できない場合は `false` を渡す。合成後のプライマリプレーンの画像だけでは、Smithay はこれらを判定できない。

`false` の場合は Smithay の `queue_frame` を使う。完了待ちのフレームがあれば次のフレームの送信を保留する。先のフレームが完了したら通常の経路で送信する。`Queued.modeset` は従来どおりキューに入れた時点の `commit_pending()` の値で、戻り値の第 2 要素は常に `false` になる。

| `true` を渡したときに Smithay の `submit_frame((), true)` が返す値 | `Queued.modeset` | 戻り値の第 2 要素 |
|---|---|---|
| `Some(Modeset)` | true | false |
| `Some(PageFlip)`。通常のフリップで再試行した場合も含む | false | false |
| `Some(AsyncPageFlip)` | false | true |

どちらの経路でも、デバイスが停止中ならフレームの待ち状態にかかわらず `ScanoutError::Inactive` を返す。デバイスが有効でも、先のフレームが完了待ちか送信待ちなら、即時送信用の `submit_frame` は描画済みのフレームを消費せずに `Ok(None)` を返す。KMS 側ではこれを `ScanoutError::FlipPending` として扱う。

成功時は戻り値の第 2 要素をフレーム ID とともに完了まで保持する。表示のフィードバックには、この値が示す KMS の受理結果を使う。対応する完了イベントで従来どおり一度だけ `flipped` を呼ぶ。

Linux の `drm_mode.h` では、非同期に切り替えた最初の 1 枚を垂直帰線に合わせてもよい。第 2 要素が示すのは、カーネルが `PAGE_FLIP_ASYNC` 付きの要求を受理したかどうかだけだ。

## 非同期を試す条件

- 通常の差分更新で、リセット、モード設定、コネクター変更、VRR の変更がない場合に限る。atomic KMS で CRTC が有効かつ `DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP` が 1 のときだけ試す。問い合わせに失敗した場合や legacy では通常の経路を使う。
- プライマリプレーンの FB が変わり、表示する要素の ID、転送元と転送先の矩形、変換、アルファ、フォーマット、修飾子は変わらない。他のプレーンは更新も解除もなく、FB と各属性も変わらない。直接スキャンアウトと合成を切り替えるときは通常の経路を使う。
- `build_planes` には静止したカーソルなど、使用中で状態が変わらないプレーンも含める。非同期要求から省けるのは、表示中の状態と同じだと確認できたプレーンだけだ。他のプレーンを変更・解除する場合や非同期要求を組み立てられない場合は、全プレーンの情報を保ったまま通常の経路を使う。

非同期要求にはプライマリプレーンの `FB_ID` と、指定があれば `IN_FENCE_FD` だけを含める。フラグは `NONBLOCK | PAGE_FLIP_EVENT | PAGE_FLIP_ASYNC` を指定する。

`EINVAL` `EOPNOTSUPP` `ENOSYS` のいずれかが返ったら、同じプレーン状態とフェンスで通常の要求を組み立て、1 回だけ再試行する。それ以外のエラーや通常の要求の失敗は呼び出し側に返す。どちらの経路でもバッファの送信処理と完了待ちへの移行は 1 回に限る。

## 実機なしの検証

`scripts/test-smithay.sh` ではプレーン状態の比較、対応状況の問い合わせ、フラグ、フェンス、再試行、失敗時の動作を検証する。`RUST_TEST_THREADS=1 cargo test -p kokewm-core --lib output::drm::` では受理結果の変換と従来の送信・完了処理を検証する。ドライバーごとの受理条件や表示時刻はこれらのテストでは確認できない。
