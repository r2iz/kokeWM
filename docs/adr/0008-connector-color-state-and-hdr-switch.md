<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-008 コネクタの色設定と HDR の切り替え

承認済み。2026-10-03 の実機確認を経て 2026-10-08 に承認した。デバイス破棄時の blob の扱いは 2026-10-10、VRR との連携は 2026-11-20 に確定した。J-8259 に対応する。

## 決定

### 1. コネクターの色設定は一括で書き込む

| プロパティ | SDR | HDR10 |
|---|---|---|
| `Colorspace` | `Default` | `BT2020_RGB` |
| `HDR_OUTPUT_METADATA` | 0 | HDMI Static Metadata Type 1、SMPTE ST 2084、BT.2020、D65 |
| `max bpc` | 8 | 10 |

[同じリクエスト](../../crates/kokewm-core/src/backend/tty/color/request.rs) で `link-status` を Good にし、CRTC の `DEGAMMA_LUT` `CTM` `GAMMA_LUT` を恒等変換に戻す。リンクが BAD なら再トレーニングを促す。未対応のプロパティは SDR のデフォルト値を要求するときだけ省略し、その他は `Unsupported` を返す。非 atomic デバイスでは色設定を変更しない。

`VRR_ENABLED` の値は kokeWM が決め、Smithay が書き込む。色のコミットでは読み取りに限る。切り替え後は最後のフリップで適用した値と照合し、異なれば警告して全面を再描画する。切り替え前の VRR 設定要求は新しい構成で再評価する。

### 2. 色、スキャンアウトの深度、エンコード方式を一緒に選ぶ

[OutputColorChoice](../../crates/kokewm-core/src/app/tty/color.rs) はこの 3 項目をまとめて生成する。HDR10 には CTA の PQ と Static Metadata Type 1 の両方が必要。輝度は EDID を基準にし、未指定またはコード値が 0 なら次の値を使う。

| 項目 | デフォルトの輝度 | 設定範囲 |
|---|---:|---:|
| SDR 基準白 | 203 cd/m² | 80〜480 cd/m² |
| ピーク、MaxCLL | 1000 cd/m² | 80〜10000 cd/m² |
| MaxFALL | 400 cd/m² | ピーク以下 |
| 最小マスタリング輝度 | 0.005 cd/m² | 0〜5 cd/m² |

EDID の値同士が矛盾してもピークは引き上げない。フレーム平均の最大値と最小輝度をピーク以下に抑える。DP-2 の例では最大 1107、MaxFALL 972、最小 0.1064 cd/m² になる。

[HdrDriver](../../crates/kokewm-core/src/app/tty/hdr.rs) は要求した色 `desired`、描画に使う色 `applied` とその世代、表示済みの色 `presented` を区別する。その世代のフレームが表示されてから color-management-v1 のクライアントに通知する。

### 3. KMS のテスト、同期コミット、読み戻しの順に処理する

[ColorWriter](../../crates/kokewm-core/src/backend/tty/color/writer.rs) は必要に応じてメタデータの blob を作る。既にすべての値が一致し、新しい blob も不要ならコミットを省く。

変更時は `TEST_ONLY | ALLOW_MODESET` で検証してから `ALLOW_MODESET` で同期コミットする。Smithay が自分のフリップと誤認しないよう、イベントは要求しない。書き込み後は値とリンク状態を読み戻す。

- `NotMaster` は EACCES または EPERM、`Inactive` はデバイスが非アクティブ、`Refused` はその他の拒否を表す。
- `ReadBackMismatch` と `LinkBad` はコミット後のエラー。`written` には既に書き込んだ状態を記録する。

### 4. 色の変更にはフルモードセットを許可する

i915 では `ALLOW_MODESET` なしのテストが 5 通りとも EINVAL になった。再試行を省き、`max bpc` も毎回設定する。約 3 秒の暗転を許容する。実機での Apply は 123〜406 ms、ロールバック時は 118.4 ms だった。同期処理中はメインループも止まる。

### 5. 設定を適用するタイミングを限定する

起動時は出力を停止し、色を設定してから最初のスキャンアウトを準備する。SDR 起動時も前のセッションの HDR 設定を消す。再有効化、リセット、スリープ復帰でも要求した色を適用する。VT を離れるときと `--tty-check` では変更しない。電源オフの出力は再点灯後に設定する。

`kokectl output NAME hdr on|off [--sdr-white N] [--save]` で変更できる。`off` 時の基準白は次の HDR 用に保持する。`--save` は拒否された変更を保存しない。IPC の応答後にロールバックした場合は警告し、実際に表示している設定を次回の起点にする。

### 6. 同じモードでの切り替えは黒いフレームを挟む

[ColorSwitch](../../crates/kokewm-core/src/output/color_switch.rs) はイベントに対する操作を返し、`HdrDriver` が実行する。変換前の SDR 画像が PQ として表示されるのを防ぐため、切り替え中は通常描画を止め、カーソルも含まない黒いフレームを先に表示する。

   ```text
   Idle           Requested{from, to}(to ≠ from) → Hold        描画を保留する
   Holding        NoFlipPending → PresentBlack                 空のシーンを全面に(今の形式と色のまま)
   WaitingFlip    Flipped                                      黒が画面に出た
                  BlackRefused → Release                       何も書かず、元の選択のまま
   ShowingBlack   NoFlipPending → Apply(to)                    決定 3(when_idle の中で)
   Applying       Applied(Ok) → SetFormat(to)                  DrmCompositor::set_format(TEST_ONLY だけ)
   SettingFormat  FormatSet(Ok) → UseColor(to), PresentFull    計画を変えて全面を無効化し、ふつうのフリップ
   ShowingFirst   Flipped → Release
                  FirstFrameRefused(1 回目) → ResetStateAndPresent   reset_state の後で全面をもう一度(ふつうのフリップ)
   ```

最初の全面描画と `reset_state` 後の再試行は、どちらも通常のページフリップを使う。切り替え中の要求は最新の 1 件だけ残す。完了時に `color switch done` で結果、所要時間、リンク、VRR の状態を記録する。

モード変更も伴う場合は、旧 CRTC の停止から新しいモードでの最初のフレームまでの間に色を設定する。黒いフレームは不要。`hdr_max_refresh_hz` はデフォルト 60、設定範囲 1〜1000、許容差 0.5 Hz。上限を超える場合は同じ解像度で条件を満たす最も速いモードを選ぶ。HDR を無効にするとプロファイルの SDR モードに戻る。

### 7. 切り替え失敗時は設定全体を戻す

黒いフレームの表示に失敗した段階では元の色を維持する。以後の色設定、形式変更、最初のフレームの再試行に失敗した場合は元の選択に戻す。モードも変更した場合はモードと色をまとめて戻す。

FD 不足による表示失敗やロールバック中の `SetFormat` は同じ処理を後で再試行する。ロールバック自体が失敗すると表示色を保証できないため、終了コード 4 でセッションを終了する。

### 8. 描画直前に 3 項目の整合性を確認する

`ColorSchedule::agree` が書き込み済みの色、深度、エンコード方式を照合する。不一致なら黒を描画して ERROR を記録する。レンダラー側でも 8 ビットの描画先に PQ を出力しようとしたら `ContractError::EncodeTarget` を返す。

### 9. セッション中断時は復帰後に切り替えを完了する

切り替え中の pause や `SessionGone` では目標を保存する。ロールバック中なら元の設定を目標にする。復帰時にコネクターを設定し、中断前のフリップが完了してから深度とエンコードを合わせる。要求した色を適用できなければ SDR に戻し、それも失敗したら終了コード 4 を返す。

### 10. 終了時の復元は ReleasedOnDrop に集約する

[ReleasedOnDrop](../../crates/kokewm-core/src/app/tty.rs) は起動失敗、通常終了、シグナルによる終了、パニックの巻き戻しで共通の復元処理を 1 回だけ実行する。アクティブな接続では SDR のデフォルトに戻してからデバイスを停止する。権限を失っていれば書き込まない。SIGKILL では実行されない。

### 11. HDR メタデータの寿命は ColorWriter が管理する

同一のメタデータには既存の blob を再利用する。拒否された要求の新しい blob は直ちに破棄し、置き換えられた blob はコミット後に破棄する。最小マスタリング輝度の単位は 0.0001 cd/m²。

使用中のデバイスで writer を交換する場合は `release` を呼ぶ。デバイスの破棄時は `leave_to_fd_close` で `kms.property_blob` の集計を戻し、カーネル側の解放は FD のクローズに任せる。停止中の FD に ioctl を発行しないため。どちらも呼ばなければ WARN を記録し、集計には残す。

### 12. VT 切り替え先の色は切り替え先が設定する

Wayfire と wlroots 0.20.2 の組み合わせでは、HDR を維持して VT を離れた 3 回とも SDR に戻ることを確認した。kokeWM 復帰時は決定 9 に従う。実機で最初のフレームが拒否された場合の再試行と `link-status` が BAD の場合の復旧は、当該実機テストでは未確認。
