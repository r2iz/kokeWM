<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-010 画面とウィンドウのキャプチャ周期

承認済み

画面全体のキャプチャは出力の描画とまとめて処理できる。ウィンドウ単位のキャプチャは独立した周期で処理し、フレームの受け渡しには `FrameSink` を使う。

## 背景

モニターと配信先のフレームレートは一致しない。静止画面や最小化したウィンドウの共有も続けたい。配信先がバッファを返すまで画面の更新を待つと、操作しているユーザーにまで遅延が及ぶ。

## 決定

### キャプチャのタイミング

1. [キャプチャエンジン](../../crates/kokewm-core/src/capture.rs) が、取得時刻、変更履歴、バッファの再利用を管理する。描画はレンダラ、各プロトコルの処理はアプリケーション側で実装する。以下は `FrameSink` の設計例。

   ```rust
   // core/capture(純粋。源のキー K と読み手の fence R は型引数。OutputId や ExportId への写像は app)
   pub(crate) enum CursorMode { Hidden, Embedded, Metadata }
   pub(crate) trait FrameSink {
       fn wants(&self, now: MonoTime) -> Option<SinkRequest>;   // 期限、大きさ、カーソルのモード、求めるダメージ、描き先
       fn deliver(&mut self, frame: CapturedFrame) -> Result<(), SinkError>;
   }
   pub(crate) struct CaptureScheduler<K> { /* 源ごとのシンク、期限、idle の送り直し */ }
   pub(crate) struct CaptureHistory { /* 描き先の年齢以降のシーンのダメージ + シンクが求めたダメージ */ }
   pub(crate) struct BufferRing<R: ReadFence> { /* ストリームあたり 4、読み手の fence、デバイスの世代 */ }
   ```

2. モニターのキャプチャは、表示予定時刻が配信期限に達するフレームと一緒に処理する。例えば 144 Hz の出力を 60 fps で配信すると、キャプチャの間隔はリフレッシュ 2 回分または 3 回分になる。
3. 表示に変更がなくても、必要なら保持中のシーンからキャプチャ用の描画だけを GPU に送る。画面の更新やページフリップは要求しない。
4. 次の期限は前回の期限に配信間隔を加えて求める。すでに次の期限も過ぎていれば現在時刻から計算し直し、`late_frames` を増やす。空きバッファがなければ `missed_frames` を増やし、変更履歴を次回に引き継ぐ。
5. ウィンドウの共有では対象だけをオフスクリーンに描く。非表示や最小化でも配信を続ける。`[capture] window_decoration = "frame"` ではタイトルバーと枠を含める。影や背景のぼかし、色変換が必要な場合の制約は[画面共有の設定](../daily-use.md)を参照。
6. 共有中のウィンドウにはキャプチャの周期でも frame callback を返す。出力に表示されないウィンドウでも、クライアントが次のフレームを生成できる。

### 画面に含めるもの

7. カーソルは FP16 のシーンと分け、出力ごとのタイルに描く。配信時は埋め込みとメタデータを区別し、ポリシーが定義したカーソルには `[capture] policy_cursor` を適用する。共有中のインジケーターと撮影時のオーバーレイは表示専用で、配信画像には含めない。
8. 表示とキャプチャで `EncodeTarget` を共有する。HDR や広色域の映像を SDR で配信するときはトーンマッピングと色域変換を行う。次の例は導入時の型を示す。

   ```rust
   // koke-render
   pub struct EncodeTarget { pub image: …, pub color: OutputColor, pub cursor: Option<CursorDraw> }
   // CursorDraw はカーソルのタイルと出力の上の矩形。キャプチャには app が OutputColor::Sdr を渡す(= clip)
   ```

9. 再エンコードする領域は、対象バッファを前回使った後の変更と、配信先が要求する領域の和とする。履歴が不足した場合は全面を更新する。
10. Smithay の `image_copy_capture` では出力とウィンドウを識別子で追跡する。サイズや形式が変われば制約を通知し直し、対象が消えたらセッションを停止する。

### バッファと障害復旧

11. `BufferRing` は読み取り側が返却したバッファだけを再利用する。DMA-BUF では返却後も GPU が読み取り側のフェンスを待つ。別のハンドルで同じメモリを参照している場合も書き込みの競合を防ぐ。
12. 共有メモリへの読み戻しは描画と同じ送信にコピーを含め、GPU の完了後に処理する。ウィンドウのスクリーンショットは装飾と影を含めて背景を透過させる。画像は各辺 16,384 ピクセル以下、合計 32 Mi ピクセル以下とし、PNG の保存は専用スレッドで行う。
13. PipeWire では交渉したフレームレートに合わせ、画面が静止している間も 500 ms ごとに最後の内容を再送する。前回のバッファが使用中なら空きバッファに描く。
14. デバイスロスト時は旧世代の描画結果を引き渡さず、新しいデバイスでキャプチャ用のリソースを作り直す。[ADR-021](0021-device-loss-recovery.md) に従う。

### 公開範囲と検証

15. サンドボックス外の通常のクライアントには `CAPTURE` と `TOPLEVEL_LIST` を付与する。サンドボックス内のクライアントやポータルのダイアログには同じ権限を自動付与しない。
16. 外部に公開するウィンドウ一覧は `wm::export` で管理し、再利用しない `ExportId` で差分を通知する。識別子の文字列表現は `GGGGGGGG.N` で、起動ごとの世代と連番を組み合わせる。設計時のインターフェースを示す。

    ```rust
    // wm::export(純粋)
    pub(crate) struct ExportId(u64);   // 再利用しない
    pub(crate) struct ToplevelInfo { id: ExportId, title, app_id, state, output }   // state: フォーカス、最小化、hidden_by_policy
    pub(crate) fn diff(prev: &[ToplevelInfo], now: &[ToplevelInfo]) -> Vec<ToplevelChange>;
    ```

17. セッション数、バッファの使用量、遅延や取りこぼしを記録する。終了後にバッファが解放されることも確認する。
18. テストでは異なる配信周期、静止画面、バッファの返却遅れ、サイズ変更、対象の消滅、デバイスの再構築を扱う。
19. 導入時に保留したオフスクリーン描画、スキャンアウトと VRR、HDR 変換の扱いは、それぞれ [ADR-027](0027-effects-and-fx.md)、[ADR-028](0028-planes-scanout-and-vrr.md)、[ADR-029](0029-color-management-and-hdr-clients.md) を参照。

## 検討した代替案と結果

出力の更新だけをきっかけにすると、静止画面や非表示のウィンドウで配信が止まる。配信先ごとに期限と変更履歴を持つことで、同じシーンを利用しながら個別のペースで配信できる。
