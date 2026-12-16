# S3: kokeWM の TTY での本番の確認(M1a 段階 4、2026-10-01)

ユーザーが VT3 のログインから `scripts/tty-run.sh s3` と、`scripts/tty-run.sh hdr-probe-commit` を 2 回実行した(1 回目はモニタの HDR の設定がオフ、2 回目はオン)。Wayfire は VT2 のまま。被験体は debug ビルド `target/tty-subject/debug/kokewm`、ビルドの ID は `7b513039a978-9a20c98e76a6-0f538db25d1f`(CP4 のレビューの前の木)。機械は S3a と同じ(Intel Arc A770 の card1、DP-2 を 3840x2160@60、logind と libseat)。

| 実行 | 内容 | 終了コード | tty_report |
|---|---|---|---|
| `20261001-010839-flips600` | vkcube を 600 フレーム | 0 | FAIL(表示の状態の写しだけ。下) |
| `20261001-010854-clients` | foot、gtk4-demo、vkcube、weston-simple-dmabuf-feedback、60 秒 | 0 | PASS |
| `20261001-011004-validation` | 同じ 4 つ、`--validation fatal` | 0 | PASS |
| `20261001-011120-scale150` | 同じ 4 つ、`--tty-scale 1.5` | 0 | PASS |
| `20261001-011200-roundtrip` | vkcube、Wayfire との VT 往復 3 回 | 0 | PASS |
| `20261001-011506-hdr-probe` | HDR プローブ(TEST_ONLY) | 0 | PASS |
| `20261001-011702-hdr-probe-commit` | HDR に切り替えて戻す(モニタの HDR 設定オフ) | 0 | PASS |
| `20261001-011942-hdr-probe-commit` | 同じ(モニタの HDR 設定オン) | 0 | PASS |

- `runs.tar.xz`: 8 つの実行のディレクトリ(`env.txt`、スクリプトの写し、`rt/`、pid、空の `dbus.log` と `cleanup.txt` は除いた)。`desktop.log` は logind と Wayfire の DRM、seat、出力の行だけ。hdr-probe-commit の `kernel.log` には drm.debug(0x14)の行が入っている(ユーザーが 2 回の切り替えの間だけ有効にした)。
- 注(2026-12-13、公開のための片付け): `runs.tar.xz` を詰め直した。伏せたもの: journal の行の頭のホスト名(hdr-probe-commit の 2 つと roundtrip の `kernel.log`、roundtrip の `desktop.log`、4504 か所)は `host` に、モニタのシリアル(その `desktop.log`、3 か所)は EDID の fixtures と同じ形(`MASKEDSERIAL4`)に、ホームのディレクトリのパス(8 つの `cmd.txt`、23 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にし、メンバーを名前の順に並べた。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。
- `summary.txt` と `report.txt` は S3 の時点のスクリプトが書いた。flips600 の FAIL は、その後に直した判定の写しの時機による(下)。
- 解析は 4 観点(ペーシング、VT 往復、HDR プローブ、系の状態)と、観点ごとに数値を計算し直した検算役で行った。

## ユーザーの目視

- 全部ちゃんと動いた。flips600 は滑らか、clients は 4 つの窓が崩れなく出た、scale150 の大きさと文字はデスクトップと同じくらい、roundtrip は戻るたびに立方体がまた回った。
- hdr-probe-commit: 画像 2 でモニタが HDR になった。1 → 2 と 2 → 3 の変わり目で約 3 秒暗くなった(モニタの再同期が遅いため。カーネルの側でパイプが消えていたのは 41 ms)。

## 結果

**ペーシング**(5 つの kokewm の実行、14,377 行)
- 待たれていたフリップ 14,352 回(flips600 598、clients 3593、validation 3593、scale150 1793、roundtrip 4775)で、取りこぼしは 0。modeset でないフリップ 14,364 回が、すべて commit の後の最初の vblank で表示された。
- 全行が submitted(skipped、枯渇、バッファなしは 0)。IN_FENCE は pending 14,358、signaled 19、implicit 0。フリップのある全行で gpu_done=1。needs_sync は 0。
- flips600: 待たれていたフリップは modeset 以外の 601 フレームのうち 598(99.5 %。下限 90 %)。取りこぼし 0(上限 1 %)。
- present の CPU 時間(中央値 / p99): vkcube だけで 0.38 / 0.60 ms(S3a と同じ)、4 つのクライアントで 0.55 / 0.78 ms、スケール 1.5 で 0.54 / 0.83 ms、validation で 2.37 / 3.02 ms(最大 4.74 ms)。validation でも、vblank までの GPU の余りは 11.6 ms 以上。**debug ビルドは S3 のどの負荷でも 4K@60 を保った。**
- 注意: weston-simple-dmabuf-feedback は 2.5–3.1 秒で自分で終わる(終了コード 0)。4 つのクライアントの負荷は各実行の最初の約 3 秒(145–177 フレーム)だけで、残りは vkcube と、アイドルの foot と gtk4-demo。
- 起動の直後の 3 フレーム目は遅い(3.5–7.1 ms。クライアントのバッファの最初の import)。resume の後の 2–3 フレームも遅い(6–11 ms)が、Wayfire が自分の出力を片付け、デスクトップのアプリが一斉にログを書く時機と重なっていて、kokewm の resume の経路そのものではない(resume の直後の 2 フレームは 0.4–0.8 ms)。
- 測った refresh は 59.9959 Hz(S3a と同じ)。modeset の後は、ブロックする commit が次の vblank の後に戻るので、毎回 1 vblank 飛ぶ(開始と resume。取りこぼしではない)。

**VT 往復**(roundtrip。計画 7.4 の条件をすべて満たした)
- 3 回とも、activate の 20.000 秒後に `switching to VT`、その 5.8–7.4 ms 後に libseat の Disable、35–92 µs 後に `session paused`。
- pause の前の KMS の拒否(EACCES)は 3 回で 1 回だけ(2 回目、Disable の 42 µs 前)。連続の失敗は 8 回の上限に対して 1 回。
- 1 回目と 3 回目は pause のときにフリップを待っていた。そのイベントは pause の間に 5.66 ms と 0.96 ms 後に届いて片付き、「still pending」の WARN も 1 秒の見張りも出なかった。
- Wayfire は kokewm の pause の 120–135 ms 後に seat を得て、0.80 秒後に DP-2 を 143.998 Hz で modeset し、3.14–3.18 秒で窓を戻した。
- ユーザーが戻ると、libseat の Enable の 93–111 ms 後に `kms state reset`(Wayfire が点けたままの CRTC を切る、ブロックする reset)、0.24 ms 後に `session activated`。resume の modeset のフリップは activate の 54–56 ms 後。
- `census after resume changes=[]` が 3 回。activate の失敗と再試行はなかった。終了は VT3 の上で、出力を捨ててから装置を pause し(DEBUG の行)、要約、`Dropping device`、`Closing seat` の順(計画 2.5 の 13)。
- 段 B の残りの問い: Disable なしの 2 回目の Enable は一度もなかった(Enable と Disable は厳密に交互)。logind がマスターを落としてから pause を届けるまでは 7.4 ms 以内(2 回目の EACCES は、落とすのが先であることを確かめた)。notifier は本ループで pause と activate を届けた。`session activated while exiting` と `the session is active already` はない。
- Wayfire の側: kokewm が自分で切り替えたときは、Wayfire のキーボードとマウスが戻るのに seat の後 8.9–17.0 秒かかった(手で切り替えたときは約 2 秒)。kokewm は M1a で入力の装置を開かないので、Wayfire / libinput の側の振る舞い。gdm は VT2 に入るたびに GLib の警告を出す。

**HDR プローブ**(計画 4 の問いへの答え)
- TEST_ONLY の表は 3 回とも同じ: 5 通り(max bpc 10 だけ、Colorspace BT2020_RGB だけ、メタデータだけ、その組み合わせ)がすべて、ALLOW_MODESET なしでは EINVAL、ありでは通る。
- drm.debug の答え: **i915 はどの変種でも fastset にせず、full modeset を強制した**(計画 4 の見込みと逆)。10 bpc の 4K60 は HBR2 x4 に入らないのでリンクが HBR3 に変わる。Colorspace だけでも infoframe と VSC SDP が変わる。メタデータは pipe の bpp を 24 から 30 に上げる。
- 実際の切り替えは 2 回とも full modeset(DP-2 のパイプが 41 ms 消え、HDR は 810000、SDR は 540000 でリンクを学習し直し、CDCLK の電圧も変わる)。ioctl は 9–10 ms、フリップのイベントまで 119–125 ms。その後の最初の画像のフリップは 2 refresh。モニタの暗転は約 3 秒(ユーザー)。
- 戻しは 3 回とも読み直して一致(Colorspace=0、HDR_OUTPUT_METADATA=0、max_bpc=8)。HDR から SDR へのブロックする戻し(信号や panic のとき)は、実機では通っていない。
- 初めの VRR_ENABLED は、hdr-probe が 0、commit の 2 回が 1。VRR は DRM のマスターからマスターへ引き継がれる(直前にデスクトップに戻ったかどうか)。
- M1b へ: HDR の切り替えは毎回 full modeset とリンクの学習し直しになる(モニタの再同期で数秒暗い)。測ったのは 4K60 だけで、デスクトップの 143.998 Hz(VRR、6 bpc、HBR3)で HDR が DSC なしに入るかは試していない。切り替えの時間は drm.debug が有効な間に測った。

**系の状態**
- 8 回とも終了コード 0。セッションの写しは 16 個とも同じ(S3a の 12 個とも同じ)。残ったクライアントも、`rt/` の残りもない。
- 表示の状態の写しは 15 / 16 が同じ。違ったのは flips600 の後の 1 つだけで、HDMI-A-2 が `disconnected` / `disabled` と読めた。
  - 写しは kokewm の最後の行(`Closing seat`)の 0.5 秒後に 1 回だけ取っていた。そのとき HDMI-A-2 の HPD が下がっていて、fbcon の復元は HDMI-A-2 を除いた構成になった。6.9 秒後の次の実行の開始のときには、接続されて enabled に戻っていた。
  - DP-3 と HDMI-A-2 は同じポート(DDI C / PHY C)で、HPD の線を共有する。AV アンプがそれを上げているので、kokewm の起動のたびの DP-3 の強制のプローブが AUX C のタイムアウトで約 0.676 秒かかる(S3a の「起動の 676 ms」の正体。11 / 11 回)。
  - kokeWM は HDMI-A-2 に触らない(AllOff の後は left_off)ので、kokeWM の不具合ではない。ただし HPD の出来事を記録するものがなかったので、原因は確かめきれていない。
- カーネルは、通常のログの水準では表示について何も書かなかった(SD カードの sdd の行が roundtrip に 2 行入っただけ)。hdr-probe-commit の drm.debug の行に、flip_done のタイムアウト、FIFO のアンダーラン、`*ERROR*` はない。

## S3 の後に直したこと、決めたこと

- 表示の状態の写しは、終了の後に 0.5 秒ごとに取り、開始前と同じになるまで(最長約 15 秒)待つ。最初の写しが違ったときは `state-after-first.txt` に残し、tty_report は落ち着いた違いを注記にする(CP4 の修正)。
- HPD の出来事を記録するため、`udevadm monitor` の DRM の hotplug を実行ごとに残すことを検討する(次の TTY のセッションの前)。

## 後で見ること

- 4 つのクライアントの負荷が約 3 秒しか続かない(weston-simple-dmabuf-feedback が自分で終わる)。受け入れの後のセッションでは、長く動くクライアントに替えるか、繰り返す。
- アイドルで描かないことは、S3 でも見えない(vkcube がいつも動いている)。`damage_px` を stats に足すか、アイドルのシナリオを足す。
- HDR の切り替えは毎回 full modeset。M1b の HDR の設計(切り替えの間の暗転、デスクトップの refresh での DSC)の入力にする。
