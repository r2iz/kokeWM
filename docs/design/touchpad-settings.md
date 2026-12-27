<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# タッチパッドの識別と設定の復元

TTY セッションでは、ポインター機能を持ち、ジェスチャーに対応するか、
libinput がタップ可能な指の本数を 1 本以上と報告する機器をタッチパッドとする。
タップの有効・無効は判定に使わない。ジェスチャーを認識できない機器でも、
タップが可能なら設定を適用できる。どちらの機能もない機器は通常のポインターとして扱う。

## 設定例

```toml
[input.touchpad]
tap = true
tap_drag = true
drag_lock = false
tap_button_map = "lrm"
click_method = "clickfinger"
scroll_method = "two-finger"
disable_while_typing = true
send_events = "disabled-on-external-mouse"
```

| キー | 値と動作 |
| --- | --- |
| `tap` | `true` でタップをクリックとして扱う。 |
| `tap_drag` | `true` でタップ直後にもう一度触れてドラッグできる。 |
| `drag_lock` | `true` でタップドラッグ中に短時間指を離してもドラッグを続ける。 |
| `tap_button_map` | 1・2・3 本指のタップを `"lrm"` は左・右・中、`"lmr"` は左・中・右ボタンに割り当てる。 |
| `click_method` | 物理クリックのボタンを `"button-areas"` は押した位置、`"clickfinger"` は指の本数で決める。 |
| `scroll_method` | `"two-finger"` は 2 本指、`"edge"` は端、`"on-button-down"` はボタン押下中の移動でスクロールする。`"no-scroll"` で移動によるスクロールを止める。 |
| `disable_while_typing` | `true` でキー入力中の誤操作を抑える。 |
| `send_events` | `"enabled"` で有効、`"disabled"` で無効。`"disabled-on-external-mouse"` では外部マウス接続中の無効化と取り外し後の復帰を libinput が制御する。 |

## 追加時と再読み込み時

1. [Translator](../../crates/kokewm-core/src/backend/tty/input/translate.rs) は機器の追加時に、
   初回の設定より前にタッチパッドごとの既定値を記録する。`send_events` は
   Rust の input クレートが既定値取得を提供しないため、追加時のモードを保存する。
   機器の取り外しで記録も破棄し、再接続時は新しい機器として取得し直す。
2. [device_settings](../../crates/kokewm-core/src/input/device.rs) は
   `accel_profile`、`accel_speed`、`natural_scroll` を `[input.pointer]` から継承し、
   `[input.touchpad]` の指定で上書きする。機器ごとの `[[input.device]]` に指定があれば、
   それを優先する（[ADR-049](../adr/0049-input-devices.md)）。タッチパッドに限り、
   上表の各項目を省略した場合も既定値への復元を要求する。
   通常のマウスやキーボードに上表の設定は送らない。
3. [configure](../../crates/kokewm-core/src/backend/tty/input/configure.rs) は、
   各項目に指定値か機器固有の既定値を適用する。既定値のない項目は省略時に送らない。
   このため、設定を削除して再読み込みすると前の指定が解除される。
   機器が対応しない設定があっても他の項目は適用する。たとえば外部マウス連動に
   非対応の機器を代わりに常時無効にすることはない。
4. [Devices](../../crates/kokewm-core/src/app/tty/devices.rs) は機器ごとの結果を保持する。
   再読み込みでは設定の変わった機器だけを設定し直す。
   `kokectl input-devices` で、適用した値と機器が受け付けなかった値を確認できる。

値や型が不正な設定ファイルは[設定の検証](config-schema.md)で拒否し、
再読み込み前の設定を維持する。ネストしたセッションでは機器の設定はホスト側が管理する。
