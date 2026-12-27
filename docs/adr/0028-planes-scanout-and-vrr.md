<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-028 プレーン割り当て、スキャンアウト、VRR

2026-11-20 承認済み（J-8258）。`[scheduler] predictive` と `[scanout] overlay` のデフォルト値はともに `true` とする。M6 の受け入れ測定を省き、短時間の確認と普段の利用をもとに決めた（J-5120〜J-5122、J-8268）。

## 背景

全画面の動画をそのままモニターに送れるときや、マウスポインターだけが動いたときには、GPU で画面全体を合成しなくても表示を更新できる。ただし、プレーンに直接載せた画像は、合成に使う FP16 シーンには残らない。出力をキャプチャするときはその画像も描く必要がある。クライアントのバッファはディスプレイが読み終えるまで解放できない。

そこで、出力ごとに「どのプレーンを試すか」「実際に何を載せたか」「どのフレームまで表示を確認したか」を区別する。判断の優先順位とテストケースは[判定表](../design/m5a-tables.md)にまとめた。描画開始時刻の予測は ADR-006 で扱う。

## 決定

### 1. 出力の色とビット深度に応じて使うプレーンを選ぶ

primary と overlay に直接載せるのは、8 ビット SDR のスワップチェーンで、入力も 8 ビット RGB の場合に限る。カーソルプレーンは 8 ビットと 10 ビットの SDR で使える。HDR では BT.2020 への変換と PQ エンコードが必要なので、カーソルも含めて合成する。可変リフレッシュレート（VRR）は SDR と HDR の両方で使える。DP-2 の HDR は 60 Hz までとする。

2026-12-27 追記: 3D LUT で色を補正している SDR の出力では、ビット深度にかかわらず primary と overlay を合成する。カーソルプレーンには、CPU で同じ LUT をかけた画素を載せる（[ADR-048](0048-output-color-correction.md) の決定 5）。

`config.toml` の `[scanout] direct`、`[scanout] overlay`、`[cursor] plane` はすべてデフォルトで有効にする。`app::output_planes::plane_settings` が毎フレーム設定を読み、再読み込みの次のフレームから変更を反映する（J-2163）。

### 2. 表示したフレームを GPU の処理から独立して数える

[提示処理](../../crates/kokewm-core/src/output/presenter.rs)は `PresentOutcome::Queued(PresentedFrame, PlaneOutcome)` または `Skipped` を返す。`PresentedFrame` の中身は `id: FrameId` と `gpu_work: Option<GpuPoint>` だけにする。履歴や復旧監視がこの値をコピーしても、クライアントのバッファを保持せずに済む。

`FrameId` は出力ごとの `u64` で、キューに入れるたびに 1 増やす。TTY、ネスト、ヘッドレスで同じ規則を使い、再構築、resume、色の切り替え、DPMS、`abandon_flip` でも巻き戻さない。presentation、frame callback、FIFO、統計、復旧監視はこの ID で進める。時計の `ClockEvent::Shown` は時刻と更新間隔だけを受け取る（J-1349）。

GPU の処理がなければ `IN_FENCE` は `Signaled`、計測値は `GpuTime::NoWork` になる。GPU の入力の保持と計測には引き続き完了点を使う。キャプチャだけの `FrameOutcome::Captured { point }` は表示回数に含めない。

### 3. プレーンの利用条件を純関数で判定する

アプリが出力ごとの `OutputFacts` とフレームごとの `FrameFacts` を集め、[`output::planes::decide`](../../crates/kokewm-core/src/output/planes.rs) がスキャンアウトとカーソルの判定表に従って `PlaneWish` を返す。ここで Smithay の割り当て結果を予想する必要はない。

依存先は koke-color と koke-geom に限る。ビット深度はこのモジュールの `Depth` で受け取り、`PlaneFlags` を読む `output::drm` への循環依存を避ける。L0 テストでは 10 軸の 10,368 通りを期待値と比較し、カーソルの装飾と置き換えも含めて I1〜I11 を検査する。

### 4. 入力の色、エンコード、プレーンの合成方法を照合する

`EncodePlan::code_values_pass_through()` で画素のコード値が変わらないことを、`blends_in_code_space()` でその値のまま重ねてよいことを判定する。`ScanoutEligibility` は `XRGB8888`、`ARGB8888`、`XBGR8888`、`ABGR8888` を対象に、色の記述、α、representation のメタデータも検査する（ADR-029 決定 27）。YUV や 10 ビット RGB は `Ineligible(Format)` になる。

α は乗算済みのまま扱う。Smithay は pixel blend mode を書き換えないので、`KmsScanout` が渡す overlay は現在値が Pre-multiplied か、この属性がないものに限る。Coverage や None のまま使うと、重ねたときの色が変わる。

### 5. 全画面の内容と更新頻度の高い動画を候補にする

変形や個別のレイヤーを使わないウィンドウの dmabuf サーフェスを対象にする。

- primary では最前面の全画面ウィンドウ、ロック中はロック画面のツリーを調べる。最も手前に見えるサーフェスの不透明部分が出力を覆い、前にあるのがカーソルだけなら候補になる。Wine や Firefox の全画面表示ではサブサーフェスも該当する（J-1854）。ツリー内のほかの dmabuf にも色の制約を適用する。
- overlay では primary の候補を除き、その出力に見えていて直近 1 秒に新しいバッファを 20 回以上コミットしたサーフェスを、表示面積の大きい順に最大 4 件試す（`app::content_rate`）。

Smithay の `Kind::ScanoutCandidate` で絞れるのは overlay 側で、primary は候補が `Try` のときだけ `PlaneFlags.primary` を立てる。これにより、Smithay が別の要素を primary に載せるのを防ぐ。

### 6. underlay を使わず、後処理の対象は合成する

通常の XRGB には α がない。ARGB に切り替わっても同じ規則を守るため、primary より zpos が低いプレーンを blend mode の検査前に取り除く。フレームバッファに作用するエフェクトや後処理がある場合は primary と overlay の直接表示を止める。カーソルは合成時も歪めないので、プレーンを使ってよい（J-1336）。

### 7. 実際に載せた内容を描画結果から受け取る

`ScanoutChain::draw` は `PlaneFlags` を受け取り、`DrawnFrame.planes` に `PlaneOutcome` を返す。`allowed` はこのフレームで許した操作を表す。primary、overlay、カーソルの割り当てと要素ごとの表示結果は Smithay の `RenderFrameResult` から読む。バッファの保持、feedback、`ZERO_COPY`、カーソルタイルの要否、描画状態の無効化はこの結果で決める。

`FakeScanout` は `FakePlanes` の能力と前面の遮蔽を考慮し、primary に割り当てられなかった要素も overlay で試す。`refuse_next` と `set_skipped` で割り当て失敗や非表示を再現し、`drawn_flags()` で要求を検査する。実機の帯域やプレーンの組み合わせまでは再現しない。

### 8. カーソルは各出力に一度だけ描く

出力が SDR で変換が Normal のとき、`ScanoutChain::cursor_plane()` が返す上限までの画像を試す（J-1853）。テーマ画像は ARGB8888 のメモリ、クライアントの画像は単一の ARGB8888 shm バッファで、stride は幅 × 4 バイトとする。切り抜き、拡大縮小、回転、サブサーフェス、dmabuf は使えない。`renderer_pixman` を使わない構成では Smithay が画素を直接コピーするため、行の余白も許さない。

`CursorElement` はプレーンを試すときだけ `Kind::Cursor` を返す。確保、BO の作成、FB のエクスポート、コピー、TEST のどこで失敗しても、Smithay が同じフレームの合成に戻す。カーソルは永続シーンの外に置き、プレーンに載ったときだけタイルの描画と読み出しを省く（ADR-010 決定 7）。

`CursorRest` は直近 10 フレームのうち `NotTaken` が 2 回なら次の 10 フレームは試さない。新しいモード、スケール、変換、`SessionResumed`、`PowerOn`、`Woke` で再開する。再描画や GPU の再構築だけでは休止を解除しない。

ポリシーがカーソルを置き換えた出力では、その絵を通常のカーソルと同じようにプレーンに載せる（`CursorFacts::Policy`）。クライアントのバッファを primary に直接表示したまま、カーソルを動かしても絵が変わってもシーンを描かない。静止画も動く絵（`DeclareCursor.live`）も同じ扱いにする。

- **描く場所**: 動く絵は、これまでどおりメインループの外の CPU で、出力のスケールごとの画像にラスタライズする（`app::cursor::pictures`）。プレーンにはその画素をメモリのまま渡し（`elements::pixels::PixelsElement`）、Smithay がカーソルのバッファにコピーする。GPU で描いて読み戻す道は作らない。絵はもともと CPU にあり、読み戻しの待ちが増えるだけになる。プレーンに載っている間はテクスチャも作らない。
- **位置だけが動くとき**: 画素が同じなら Smithay はバッファを作り直さず、位置だけを書く。
- **絵が変わるとき**: 新しい絵ごとにバッファを 1 枚作ってコピーし、次のフリップで替える。GPU の仕事はない。更新の頻度は合成のときと同じで、動いている間だけ各出力が次のフレームを頼む。絵も位置も同じなら何もキューに入れない。決定 17 がまとめるのは位置だけの更新で、動いている間の絵は待たせない。ボタンの操作で絵が変わり始める最初の 1 枚は、合成のときと同じく、カーソルの移動としてまとめる対象になる。
- **大きさ**: 1 テクセルを 1 物理画素で表示できる絵だけを載せる。スケールの違う出力をまたぐときは、出力ごとに自分のスケールの絵を自分のプレーンに載せる。ツリーで描く絵の大きさは出力のスケールだけで決まり、動いている間も変わらない。画面での大きさも絵の論理的な大きさから求め、ポインターの位置で丸めが変わることはない。そのため、大きさを理由にプレーンと合成を行き来することはない。宣言したスケールが出力と違う画像と、上限の 256 px で止めたツリーは引き伸ばしになるので合成する（`Scaled`）。プレーンより大きい絵も合成する（`TooLarge`）。拡大縮小した画像を CPU で作る案は、合成と絵が変わるので採らない。
- **見える範囲**: 絵が出力に掛かっているかは、画素に丸めた絵の長方形と、出力の物理画素の大きさで決める。分数スケールでは出力の論理サイズの端が最後の画素より手前に来ることがあり、論理座標で比べると、ポインターがその画素にあるときに絵が消える。
- **載せない場合**: 回転した出力、カーソルを埋め込むキャプチャ（`policy_cursor = "embed"` を含む）、エージェントのパネル、休止中（`CursorRest`）、`[cursor] plane = false` は通常のカーソルと同じ行で合成に戻る。HDR 出力では常に合成する（[ADR-009](0009-hdr-output-cursor.md) の決定 1）。プレーンに断られたら、同じフレームが同じ画素を一度だけ描く。
- **プレーンに渡す画素**: どの絵を渡すかは `SceneSnapshot::plane_picture` だけが決める。出力ごとに画素を変換するとき（色の補正。[ADR-048](0048-output-color-correction.md) の決定 5）は、その結果をプレーン専用の画素（`SceneSnapshot::encoded_cursor`）に入れる。プレーンには変換した画素を渡し、断られたフレームは元の絵を描いて出力のエンコードに通すので、変換が二重にかからない。
- **デバイスロスト**: 絵は CPU にあるので、作り直したデバイスでも同じ画素を使う。作り直した後の最初のフレームは決定 2 のとおり全体を合成し、その次に描くフレームからプレーンに戻る。

通常のカーソルの下に付く装飾（DECORATE）は、通常のカーソルと 1 枚の画像にまとめて、同じ道でプレーンに載せる（`PlaneWish::joined`、`elements::joined`）。カーソルのプレーンは 1 枚しかなく、装飾だけを primary に合成すると、動かすたびにシーンを描くことになる。

- **まとめる条件**: 通常のカーソルがプレーンに載る SDR 出力で、通常のカーソルがテーマの画像、装飾が 1 テクセルを 1 物理画素で表示できる絵、2 つを囲む長方形がプレーンに収まるとき。クライアントの Surface のカーソルとは、画素が GPU のバッファにあるかもしれないのでまとめない。
- **作り直す時**: 2 つの絵のどちらかか、2 つの間隔が変わったときだけ、CPU で重ねる。ポリシーの絵も通常のカーソルと同じく、先に画素に丸めたポインターの位置から、画素に丸めたホットスポットを引いて置く。間隔は整数の物理画素で一定になり、ポインターの位置の端数では変わらない。合成とキャプチャも同じ角を使うので、分数スケールの絵の位置は、以前の丸めと最大 1 画素違うことがある。
- **断られたとき**: 同じフレームが、まとめた画像を一度だけ描く。
- **装飾だけが見える出力**: 画面の境目で、通常のカーソルが届かず装飾だけが見える出力では、置き換えの絵と同じ道でプレーンに載せる。

まとめられないときは、これまでどおり通常のカーソルだけをプレーンに載せ、装飾を合成する。その出力と、置き換えのカーソルを合成する出力では、primary も合成する（`ScanoutReason::CursorDecoration`）。overlay の条件は変えない。

### 9. キャプチャの対象とロック状態を考慮する

出力や領域の画像を取得するときは、対象の出力で primary と overlay の直接表示を止め、画像に必要な要素を合成する。ウィンドウの共有は専用のオフスクリーン画像を読むので対象外とする（J-1333）。共有中のバッジが見える出力でも合成する。

カーソルを埋め込む場合はタイルを使う。非表示とメタデータ方式では原則としてプレーンを許す。例外は `[capture] policy_cursor = "embed"` で、最後に `Encode` を返した処理がポリシーのカーソルを埋め込んだ場合である。埋め込まずに `Encode` を返すまで `capture_on_output` は `Embedded` と判定する。

ロック中の primary はロック画面だけに限り、通常の色やエフェクトの条件も適用する。overlay は使わず、テーマカーソルはプレーンを試してよい。

### 10. 表示の終了を確認してからバッファを解放する

`ScanoutHolds<B = Buffer>` は出力ごとにバッファの参照を `Preparing`、`Queued(FrameId)`、`OnScreen(FrameId)` の順に管理する。acquire は ADR-015 決定 9 に従う。待っていたフリップを受け取ったら、以前のフレームの参照を全プレーンで `ReplacedBy(FrameId)` として外す。待っていない ID、`abandon_flip`、一時停止、GPU の再構築では解放しない（J-1569〜J-1584）。

出力を外すときは `turn_off` で CRTC を停止し、成功したら `Disabled` としてすべて外す。停止を確認できなければ `disable_unproven` とし、`DrivenHeads` に参照だけを残す。チェーンまで残すと primary を占有して再構成を妨げる。新しい構成で同じ CRTC の最初のコミットが成功したとき、再有効化で全 CRTC を止めたとき、またはデバイスを閉じたときに回収する（H-E9〜H-E11）。

別の出力やキャプチャが同じバッファを読むことがある。`wl_buffer.release` と release point の通知は最後の `Buffer` の参照がなくなるまで待つ。

### 11. クライアントに提示する dmabuf 形式を絞る

[`app::dmabuf`](../../crates/kokewm-core/src/app/dmabuf.rs) では、primary の `IN_FORMATS` に含まれ、レンダラーでも読める形式を候補にする。scanout tranche に載せるのは、fourcc を不透明な形式に変換すると修飾子も含めてスワップチェーンと一致する組だけとする。`ALLOW_PRIMARY_PLANE_SCANOUT_ANY` は使わず、暗黙の修飾子 `INVALID` と overlay 専用の形式は含めない。

`Skipped` または強制合成で試せなかった候補は前の通知を維持する（J-1761）。試した候補が `ZeroCopy`、理由付きの `Rendering`、または異なる形式での `Rendering(None)` なら scanout を選び、それ以外は render を選ぶ。出力を移動したときは `SurfaceFeedback` が新しい主出力の通知を選び、後から要求したクライアントにも同じ内容を返す（J-2167、J-2168）。

### 12. プレーンの割り当てが変わったらシーンを描き直す

キューに入れた前後のフレームで primary の要素 ID、overlay の要素 ID と位置・大きさを比較する。変わったら `InvalidateReason::PlanePath` で無効化し、次の合成で全面を描き直す。primary に直接表示している間はシーンの内容を保証できない。

overlay を使い続ける場合、描き直したシーンには overlay の要素が含まれない。Smithay の patch 17 は `OverlayPlaneElement` が不透明と宣言した部分と damage が交わる範囲だけを透明に消す。これで描画範囲の検査が通る。出力のキャプチャ時は先に overlay を止め、動画も描いたフレームを取得する（J-11057〜J-11067、J-11096）。

ほかの要素でも描画範囲の検査に失敗しうる。`PresentError::Render` が起きたら `InvalidateReason::RenderError` と `composite_next` で次の提示を全面合成にする（J-11010〜J-11012）。合成でも失敗し続ければ 9 回目で終了する。失敗と合成成功を交互に繰り返す場合は描画の負荷が残る。

### 13. 表示方法と更新間隔をサーフェスに通知する

`ZERO_COPY` は実際に直接表示した要素のサーフェスだけに付ける。`Shown.refresh` は `FrameRefresh` の `Fixed(d)`、`Variable(最短間隔)`、`Unknown` で伝える。VRR が適用済みなら Smithay は v1 クライアントに 0、v2 に最短間隔を送る。

### 14. VRR の有効範囲をモニターの記述から読む

`backend::tty::edid::vrr` は EDID 1.4 以上の continuous frequency フラグと範囲記述子（0xFD、オフセットを反映）を確認する。range limits only と CTA 拡張内の記述子も読む。DisplayID 1.3 / 2.x では Adaptive-Sync ブロック（0x2B）の native panel range を使う。

`VrrRange` に上下限と `Edid14Range` または `DisplayIdAdaptiveSync` を記録する。長さ、拡張数、範囲の逆転や矛盾、モードの周波数が範囲外の場合は拒否する。有効な上限はモードの周波数までとする。`vrr_capable` が 1 でも範囲が読めなければ一度警告し、VRR を使わない。ソフトウェアで LFC は行わない。

### 15. VRR の切り替えだけを理由に modeset しない

通常の `use_vrr` は TEST に失敗すると modeset に進み、切り替えのたびに約 3 秒暗転するおそれがある。そこで Smithay の patch 13 の `DrmSurface::try_vrr_without_modeset` を使う。方針が求める `desired_vrr`、TEST に通った `prepared`、その値を運ぶフレームの `queued`、フリップで確認した `applied` を分け、時計には最後の値だけを渡す。

`Prepared` なら描画を要求する。静止画面でも `crtc_change` がフリップを起こすので、VRR のための全面合成は不要である（J-1565）。色のコミットは `VRR_ENABLED` を書かない。フリップ、色変更の完了、再有効化、構成変更の後で希望値を再確認する。

- `Busy` では次の modeset を待つ。`Refused` なら同じモニターの間は `VrrToggle::NeedsModeset` を記憶する。`off` 以外では有効に固定し、DPMS、再有効化、構成変更の modeset で反映する。
- 準備した値を運ぶフレームが 2 回続けて拒否されたら、希望値が変わるか出力を作り直すまで休止する。
- `Inactive` と `NotMaster` を除く一時的なエラーでは、合成フレームのフリップ後に再試行する。2 回続けば休止し、希望値、出力の再取得、構成世代のいずれかが変わったら再開する（J-2165）。

### 16. VRR の開始条件と切り替え時刻を分ける

`outputs.toml` の `vrr` は `off`、`on-demand`（デフォルト）、`always` から選ぶ。実行中の指定、セッション、プロファイル、デフォルトの順に優先する。`config.toml` の `[[vrr.rule]]` は `app_id` と `title` の全体に照合し、`*` は任意の文字列に一致する。最初に一致した規則を使い、`off` を優先する。

`on-demand` では次のいずれかの条件で VRR を有効にする。

- 最前面のウィンドウが全画面表示になっている。
- フォーカス中のウィンドウがその出力に表示され、規則が on になっている。
- `content-type` が `game` で、ウィンドウが全画面表示または最大化されている。

出力停止、セッション停止、ロック、色の切り替え、オーバービューでは直ちに VRR を無効にする。決定 15 の固定時は例外とする。

`VrrDebounce` は通常、VRR を無効にするまで 500 ms 待つ。実際に無効にしてから 1 秒間は再開を待ち、それ以外はすぐに有効にする（J-1916〜J-1947）。

### 17. VRR で映像が動いているときだけカーソルの更新をまとめる

`applied_vrr` が真で、内容が VRR を要求しているか、`always` で直近 1 秒に内容が変化した場合に限る。ポインターだけの移動は `ClockEvent::CursorMoved` とし、ドラッグアイコンの移動は内容の変化に含める。

待ち時間の上限は VRR の最長間隔で、`[vrr] cursor_max_interval_ms` で短縮できる。待機中は `SKIP_CURSOR_ONLY_UPDATES` を立て、期限で下ろす。damage は出力間で共有するため、別の出力が変化すると待機中でも描画する場合がある。

### 18. KMS の操作をデバイスごとに順序付ける

`app::tty::kms_order::KmsOrder` が提示、VRR の TEST、色のコミット、DPMS、構成の TEST と適用を調停する。順番が来た提示は `TtyApp::render_admitted` で直ちに実行し、同じ CRTC の後続操作に追い越させない。色のコミットは `ConnectorColor::may_commit` を通す。

構成の TEST と適用は一続きの操作とする。hotplug、VT の停止・再開、色変更の確定、構成の適用で世代を進める。古い準備は `Stale` として破棄し、今の世代でやり直す。

### 19. 構成の TEST と適用で最初のバッファを共有する

`OutputConfiguration` の `prepare`、`test`、`apply` を次の順で実行する（J-1970〜J-1990）。

1. `hdr_max_refresh_hz` などの制約を確認し、点灯する出力ごとに `PreparedScanout` を作る。HDR 開始時は 10 ビットとし、primary とレンダラーの両方が使える形式の GBM BO、FB、`MODE_ID` と HDR メタデータの blob を用意する。
2. 消灯前に `DeviceSnapshot` から装置全体の最終状態を組み立て、`TEST_ONLY | ALLOW_MODESET` を 1 回実行する。`KeptHead` は変更しない。拒否されたら全対象をまとめて RC_CCS_CC なし、次に暗黙の修飾子で試す。AR24 には切り替えない。停止中や DRM マスターでない場合は `Unavailable` になる。
3. `KmsOrder::before_apply` で世代を確認し、`PreparedFirst` から Smithay に同じ BO を渡す。最初は合成し、カーソルと overlay は後から試す。`Handed::check_first_frame` で BO の違いが分かれば一度警告する。

TEST は資源を予約しない。途中で失敗したら `ApplyError::Failed { head, stage: Chain | FirstFrame }` を返して復元を試み、復元にも失敗したら `RollbackFailed` とする。起動、hotplug、再有効化と実行中の要求で扱いが異なるため、ADR-019 の調停に従う。

### 20. Vulkan の復旧中も KMS の状態を保持する

カーソル BO、FB、バッファの参照、構成の準備は KMS 側に置く。フレーム ID、推定値、VRR、feedback は CPU 側で管理する。Vulkan の再構築だけを理由に modeset を追加しない（ADR-021 決定 6）。

再構築後は各出力で `forget_contents` と `PlaneFlags::COMPOSITE` を使い、GPU の処理がある最初のフレームをキューに入れるまで全面合成を続ける。その ID のフリップで復旧監視を終える。判定表 5.3（5）の 6 か所で障害を注入し、20 回の再構築で参照、FB、BO、fd の数が増え続けないことを確認する。

### 21. 操作と診断を kokectl に集約する

- `kokectl debug frames` でフレーム ID、GPU の処理、各プレーンの要求と結果、候補や拒否の理由、VRR の 4 段階、描画開始の予測と理由を確認する。
- `kokectl output status` で VRR のモード、適用値、範囲と出典、カーソルプレーンの寸法を調べる。`kokectl debug toplevels` で `content_type` を確認できる。
- 構成の確認には `kokectl output test`、VRR の変更には `kokectl output NAME vrr off|on-demand|always [--save]` を使う。

### 22. 実機に依存する制約を K0 と S9a で確認する

[実機試験の手順](../design/m5a-s9.md)に従い、DP-2 の `VRR_ENABLED` と primary の FB を modeset なしで変更できるか、overlay を使えるかを調べる。カーソルは `SIZE_HINTS` と 64、128、256 の ARGB8888 を照合する。3 出力を同時に使う構成で装置全体の TEST、残留属性、`IN_FORMATS` の CCS 修飾子を確認する。これらの可否は実機の結果が必要で、`FakeScanout` の成功だけでは判断できない。
