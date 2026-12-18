<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# スクロール方向とジェスチャーの伝達

TTY とネストしたセッションは、どちらもスクロールを `InputEvent::PointerAxis` として渡す。
ジェスチャーは TTY では機器 ID を伴う `InputEvent::DeviceGesture`、
ネスト時はホストのポインターから届く `InputEvent::Gesture` としてアプリケーションへ渡す。
機器の設定は TTY では [libinput](touchpad-settings.md)、ネスト時はホストが管理する。

## スクロールの向き

[`AxisFrame`](../../crates/kokewm-core/src/input/mod.rs) は水平・垂直の順に、
移動量、ホイールの 1/120 刻みの値、停止の有無、物理的な動きとスクロールの向きの関係を持つ。
`Identical` は同じ向き、`Inverted` は逆向きを表す。例えばナチュラルスクロールで指を下に動かし、
上向きのスクロールが届いたとき、垂直軸の値は負のまま、向きは `Inverted` になる。

- TTY は [`AxisFrame::from_event`](../../crates/kokewm-core/src/input/axis.rs) で
  `PointerAxisEvent::relative_direction` を軸別に読む。機器が適用した向きを再反転しない。
- ネスト時はホストの `wl_seat` を最大 v9 でバインドし、`axis_relative_direction` を
  同じフレームの同じ軸に記録する。方向の通知がない軸の既定値は毎フレーム `Identical`。
  v8 以上は `axis_value120`、v5〜7 は `axis_discrete` を 120 倍した値を使う。
  v5 未満は `frame` が来ないので `axis` ごとに渡す。
- [クライアントへの送信](../../crates/kokewm-core/src/app/input/pointer.rs)では、
  Smithay が v9 以上のポインターに各軸の `axis` の直前に方向を送る。
  移動のない停止だけのフレームには方向を送らない。

## ネストしたセッションのジェスチャー

[ホストとの接続](../../crates/kokewm-core/src/backend/nested/host/gestures.rs)は
`zwp_pointer_gestures_v1` があれば v1 からスワイプとピンチ、v3 からホールドを購読する。
ホストが処理して渡さなかったジェスチャーは利用できない。
ポインターがなくなれば関連オブジェクトを破棄し、再接続後は以前のオブジェクトから届いたイベントを無視する。

[`HostInput`](../../crates/kokewm-core/src/backend/nested/host_input.rs) は
ポインターがウィンドウ内にあり、出力の座標系が決まっているときに開始を受け付ける。
時刻はミリ秒からマイクロ秒に変換する。スワイプとピンチの中心の移動量には
ポインターの相対移動と同じ座標変換を適用する。指の本数、開始時からの倍率、
直前からの時計回りの回転角（度）、キャンセルの有無はそのまま渡す。

同時に扱うジェスチャーは 1 つで、開始と種類が一致する更新と終了だけを通す。
ポインターがウィンドウを離れるか、ホストのポインター機能や seat が消えた場合は、
最後に受信した時刻でキャンセルを 1 回送り、その後で `PointerLeft` を渡す。
終了前に別の開始が届いた場合も、前の操作をキャンセルしてから開始する。
クライアントへの配信とウィンドウマネージャーの操作の[振り分け](trackpad.md)はアプリケーション層が行う。
