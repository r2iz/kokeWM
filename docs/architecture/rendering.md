<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# 描画と出力

[アーキテクチャ](../architecture.md) / [レンダラーの境界](../adr/0003-renderer-boundary.md) / [フレームの時刻](../adr/0006-time-model.md)

## フレームが画面に届くまで

1. **バッファの準備を待つ。** クライアントが DMA-BUF を渡すと、[`app::implicit_sync`](../../crates/kokewm-core/src/app/implicit_sync.rs) が書き込み完了までコミットの適用を保留する。明示同期の acquire point があればその通知を待ち、なければ全プレーンの暗黙フェンスを待つ。
2. **再描画する出力を選ぶ。** [`app::damage_route`](../../crates/kokewm-core/src/app/damage_route.rs) が表示中のフレーム、表示待ちのフレーム、現在の配置から影響範囲を求める。オーバービューなどで通常と違う位置に描画する場合は全出力を更新する。
3. **表示予定時刻を決める。** [`koke-timing`](../../crates/koke-timing/src/lib.rs) は出力別の表示予定時刻と過去の描画時間から、描画を始める時刻を計算する。アニメーションは表示予定時刻で評価し、物理シミュレーションは全出力で共通の `SimClock` で進める。
4. **描画して表示する。** [`vk_smithay`](../../crates/kokewm-core/src/vk_smithay/mod.rs) が Smithay の描画要求を [`koke-render`](../../crates/koke-render/src/lib.rs) の操作に変換する。GPU で合成した結果は出力先に合わせてエンコードする。TTY では条件を満たすバッファを KMS のプレーンに直接割り当てることもある。

## 色変換と差分描画

出力ごとに FP16 のシーンバッファを保持する。[合成する色空間](../adr/0004-blend-space.md) は BT.709 の原色と符号付きガンマ 2.2 を使い、基準白を 1.0 とする。1.0 を超える値も保持できる。

[`koke-color`](../../crates/koke-color/src/lib.rs) はサーフェスの色を共通の色空間へ変換する。ウィンドウごとのトーンマッピングや色域の調整は出力の特性に合わせる。最後に出力ごとの `EncodePlan` を使って SDR や HDR の信号に変換する。

gammastep などのガンマランプはシェーダーではかけず、CRTC の `GAMMA_LUT` に書く。合成の後に効くため、直接スキャンアウトとカーソルプレーンはそのまま使え、キャプチャには写らない。[`app::gamma_control`](../../crates/kokewm-core/src/app/gamma_control.rs) が出力ごとのランプを持ち、[`tty::ramps`](../../crates/kokewm-core/src/app/tty/ramps.rs) がフレームの合間にランプだけのフリップで書く。[ADR-046](../adr/0046-gamma-control.md) を参照。

モニターごとの色の補正は、1 つの 3D LUT にまとめてエンコードの直後にかける。補正した出力では、プレーンの直接スキャンアウトとシングルパスの描画を使わない。カーソルは CPU で補正した画素をプレーンに載せる。`outputs.toml` が指定するファイルは [`app::corrections`](../../crates/kokewm-core/src/app/corrections.rs) が専用のスレッドで読み、[`koke-correction`](../../crates/koke-correction/src/lib.rs) が LUT にする。[`tty::corrections`](../../crates/kokewm-core/src/app/tty/corrections.rs) がモニターごとの LUT を持ち、[`koke_render::ScanoutLut`](../../crates/koke-render/src/correction.rs) が GPU の画像を持つ。[ADR-048](../adr/0048-output-color-correction.md) を参照。

シーンバッファで再描画する領域と、出力先バッファで更新する領域は異なる。[変更履歴](../../crates/koke-render/src/history/mod.rs) を使って、出力先が保持しているフレームからの差分を求める。

| 出力先の buffer age | 更新範囲 |
|---|---|
| 0 または履歴不足 | 全面 |
| 1 | 今回の変更領域 |
| 2 以上 | 今回の変更領域と、直前の `age - 1` フレームの変更領域の和集合 |

シーンの描画を開始したまま確定できなかった場合も、次のフレームでシーン全体を描き直す。途中まで更新した内容を確定済みの履歴として扱うと、描画の途中で生じた不整合が画面に残る。

## 背景のぼかし

装飾の [`UiBackdrop`](../adr/0031-ui-tree-and-text.md) と[アプリが要求するぼかし](../adr/0040-client-background-blur.md)は同じ[ガラスの要素](../../crates/kokewm-core/src/elements/ui/aero/glass.rs)で描く。ガラスの描画には背後のシーンを読み取る必要があるため、ガラスが 1 つでもあるフレームはシングルパスで描けない。

1. [`frames`](../../crates/kokewm-core/src/app/ui/paint/frames.rs) が出力のフレームごとに装飾のガラスを作り、続けて [`client_glass`](../../crates/kokewm-core/src/elements/client_glass.rs) がアプリの領域からガラスを作る。装飾のガラスや不透明な塗りに重なる部分と、不透明な内容に隠れる部分は除く。
2. [`AeroFrame`](../../crates/kokewm-core/src/elements/ui/aero/frame.rs) が最前面から順に、1 フレームでぼかせる面積を割り当てる。上限は装飾とアプリの合計で決まる。
3. 装飾のあるウィンドウでは、最下層のサーフェスのガラスを装飾の背面に配置し、装飾と一緒に動かす。ほかのガラスはそれぞれのサーフェスのすぐ後ろに配置する。
4. 拡大縮小、移動、回転、傾きの間は、ガラスの形をウィンドウと同じ写像で写してぼかす。曲げている間は、ガラスの形を描いたマスクをウィンドウの画像と同じメッシュに貼り、マスクの α の範囲だけをぼかす。表示中のウィンドウは [`bent`](../../crates/kokewm-core/src/app/window_layers/bent.rs)、閉じるウィンドウは [`ghost_look`](../../crates/kokewm-core/src/elements/scene/ghost_look.rs) が組み立てる。

## バッファを解放できるタイミング

GPU による読み取りと、ディスプレイコントローラーによるスキャンアウトでは完了条件が異なる。どちらも使うバッファは両方の処理が終わるまで保持する。

| 利用先 | 解放の条件 |
|---|---|
| [GPU 合成](../../crates/kokewm-core/src/app/completion.rs) | 完了フェンスの通知を受ける。監視できるフェンスがないときはタイムラインの進捗を確認する。 |
| [KMS プレーン](../../crates/kokewm-core/src/app/output_planes.rs) | 次のフレームへの切り替えや出力停止で、そのバッファの表示が終わる。 |
| [キャプチャ用のバッファプール](../../crates/kokewm-core/src/capture.rs) | 読み取り側がバッファを返却し、再利用できる状態になる。 |

[`output::planes::decide`](../../crates/kokewm-core/src/output/planes.rs) が選ぶのはプレーン割り当ての候補。Smithay が一部を GPU 合成に切り替えることもあるため、保持すべきバッファは実際の割り当て結果から判断する。

## モニター構成の変更

- [ホットプラグ](../../crates/kokewm-core/src/app/tty/hotplug.rs) — コネクターの状態が安定してから変更を反映する。別の VT に切り替わっている間は KMS を操作せず、セッション復帰時に再検出する。
- [DRM リース](../../crates/kokewm-core/src/app/tty/leases.rs) — VR ヘッドセットと `[lease] connectors` のコネクターを、読み取った直後にデスクトップの一覧から外し、`drm-lease-v1` のクライアントに貸す。貸している CRTC、プレーン、コネクターは構成の TEST と割り当てから除く。[ADR-044](../adr/0044-drm-lease-for-vr-headsets.md) を参照。
- [出力の一括設定](../../crates/kokewm-core/src/app/tty/heads_change.rs) — `wlr-output-management` の要求は接続中の全モニターについて検証する。途中で失敗した場合は元の構成への復元を試みる。設定は `outputs.toml` に保存しない。
- [ミラーリング](../../crates/kokewm-core/src/app/tty/mirror.rs) — ミラー中のモニターは `State` の出力に含めない。ミラー元が描いたシーンを受け取り、専用の画像に合成し直し、縦横比を保って表示する。[ADR-041](../adr/0041-output-mirroring.md) を参照。
- [可変リフレッシュレート](../../crates/kokewm-core/src/app/tty/vrr.rs) — 要求した値、切り替え待ちの値、実際に適用された値を区別する。フレームクロックとカーソルの制御には最後のページフリップで適用された値を使う。

## 画面共有とスクリーンショット

[キャプチャエンジン](../../crates/kokewm-core/src/capture.rs) が取得のタイミング、変更履歴、バッファの再利用を管理する。Wayland の [`ext-image-copy-capture`](../../crates/kokewm-core/src/app/capture.rs) と [PipeWire の画面共有](../../crates/kokewm-core/src/app/screencast.rs) がこの仕組みを使う。

モニターの共有では、次のフレームと同時にキャプチャするか、保持中のシーンを再エンコードする。ウィンドウの共有では対象だけをオフスクリーンに描く。最小化や非表示でモニターに映っていないときも配信を続けられる。

セッションのロック中は、[ウィンドウの共有](../../crates/kokewm-core/src/app/capture/withheld.rs)に黒を渡し、ロックの前に描いて相手がまだ受け取っていないフレームを捨てる。[ADR-010](../adr/0010-capture-scheduling.md) の決定 20 を参照。

GNOME の選択画面で「切り替えられる対象」を選んだ共有は、流す中身を[共有中に切り替えられる](../../crates/kokewm-core/src/app/screencast/switchable.rs)。始まりは黒で、切り替えたときは、前の対象から取って相手がまだ受け取っていないフレームを捨てる。大きさが変わるときは、黒を約 100 ms 渡してから PipeWire に新しい大きさを出す。[ADR-051](../adr/0051-switchable-shares-and-virtual-monitors.md) を参照。

GNOME の選択画面で「仮想モニター」を選んだ共有では、モニターのない出力を 1 つ足し、その出力を共有する（`[capture] virtual_monitor = true` のときだけ。デフォルトは無効）。[要求と配置](../../crates/kokewm-core/src/app/virtual_outputs.rs)は `State` が、[描画と刻み](../../crates/kokewm-core/src/app/runtime/virtual_heads.rs)は `Runtime` が持ち、どのバックエンドのメインループも同じものを呼ぶ。KMS には触れず、共有していないときは何もしない。ウィンドウは、モニター全体か仮想の出力 1 つの[どちらかに属し](../../crates/kokewm-core/src/wm/desk.rs)、属する側にだけ描く。ヒットテスト、キャプチャ、フレームコールバックも同じ所属を見る。[ADR-051](../adr/0051-switchable-shares-and-virtual-monitors.md) の決定 13 を参照。

`[[capture.hide]]` で隠すものがモニターに映っていると、キャプチャはモニターのフレームに乗せず、[隠すものを黒くしたシーン](../../crates/kokewm-core/src/app/capture/redacted.rs)をもう一度描いてエンコードする。共有していないときは何もしない。[ADR-045](../adr/0045-hiding-from-captures.md) を参照。

[`kokectl screenshot window`](../../crates/kokewm-core/src/app/screenshot/window.rs) はウィンドウの装飾と影を含め、背景を透過させた PNG を作成する。IPC は受付時にチケットを返す。画像の読み戻し後、専用スレッドが PNG を書き出すため、メインループはファイルの書き込みを待たない。

## GPU のデバイスロスト

[`app::recovery`](../../crates/kokewm-core/src/app/recovery.rs) はデバイスロストを検出すると描画を止め、イベントループで安全に処理できるタイミングまで再構築を保留する。クライアント接続と KMS 側のオブジェクトは維持し、各モジュールが新しい Vulkan デバイス上でリソースを作り直す。

短時間に障害が繰り返された場合、再構築に失敗した場合、新しいデバイスのフレームを期限内に表示できなかった場合は復旧を打ち切る。復旧手順と制限は [ADR-021](../adr/0021-device-loss-recovery.md) を参照。
