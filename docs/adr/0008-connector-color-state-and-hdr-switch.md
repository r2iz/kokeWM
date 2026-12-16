# ADR-008: コネクタの色状態のライフサイクルと HDR の切り替えの状態機械

- ステータス: 承認済み(2026-10-08。S4(2026-10-03)で承認の条件を満たし、最初のフレームのやり直しの記述を m1b-plan.md 14.8 の 3 のとおり直した後で承認)。M2 の追記と M2 の Codex の見直しの追記は、M2 の完了(2026-10-08)で実装と照らして確定。M3-0 の Z16 の追記(2026-10-09。B3-05 の直しで、決定 11 の寿命の最後の項を改めた)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。M5a の波 2 の V2 の追記(2026-10-15。決定 1 の VRR_ENABLED の値を kokeWM が決める形)は草案(M5a の完了で照らす。2026-11-20 の M7 のマージで確定した: ユーザーの答え Q1 の (a)、judgment-log 121.10 の J-8259)
  - m1b-plan.md 第 1 版の 10 章に基づき、CP-M1b のレビューの直しを入れた木の実装と照らして書いた。
  - ユーザーの TTY のセッション S4(m1b-plan.md 7 章の `s4-hdr` の組)で、実機の HDR の起動、切り替え、ロールバック、VT 往復の後の再適用、残骸からの SDR の起動、終了の戻しが通ったら承認する。
  - S4 の後(2026-10-03)に、最初のフレームのやり直し(決定 6)の記述を直した。前の版は、やり直しを全状態の commit(ALLOW_MODESET の modeset)と書いていた。セッションの中では、やり直しは全面のふつうのページフリップである(背景の Smithay の事実。S4 の `hdr-rollback` の stats も modeset は開始の 1 回だけ)。振る舞いは変えず、記述を合わせた(m1b-plan.md 14.5、14.8 の 3)。
  - 設計書 §1-5 の「max bpc は出力を有効にするときに一度だけ設定する」と、§6.6「コネクタの色状態(ライフサイクル)」のうち、ALLOW_MODESET なしの試行、max bpc の扱い、終了時の panic フック、`OutputConfigurator` を置き換える(m1b-plan.md 12 章の決めること 1)。
  - ADR-016 決定 3 の色の初期化(M1a の `reset_color`)と、決定 8 の `PausedOnDrop` を一般化する。ADR-016 への追記は書かれず、ADR-016 の M2 の完了の照合の追記の 1 に書いた(2026-10-08)。

## 背景

- M1b では、Intel Arc A770(i915)の DP-2 を HDR10(PQ、BT.2020、10bit)と SDR で駆動し、実行中に切り替える(m1b-plan.md 0 章)。操作の手段は `--tty-hdr on|off`(起動時)と `--tty-hdr-toggle T1,T2,...`(セッションの始まりからの秒)だけで、kokectl と設定ファイルは M2。
- DP-2 の事実(S3、hdr-probe。m1b-plan.md 1.2)
  - 始めの値は Colorspace Default、メタデータなし、max bpc 8(範囲 6–12)。
  - EDID の HDR 静的メタデータは、EOTF が SDR、HDR ガンマ、PQ。最大 1107.1 cd/m²、フレーム平均の最大 972.2、最小 0.1064。
  - HDR が出たのは、モニタの HDR 設定がオンの回だけだった(m1b-plan.md 12 章)。
- **S3 の事実**【事実: `docs/research/evidence/tty-s3/README.md` の「HDR プローブ」】
  - TEST_ONLY は 5 通り(max bpc 10 だけ、Colorspace BT2020_RGB だけ、メタデータだけ、その組み合わせ)のどれも、ALLOW_MODESET なしでは EINVAL、ありでは通った。
  - drm.debug では、i915 はどの変種も fastset にせず、full modeset を強制した。10 bpc の 4K60 は HBR2 x4 に入らないので、リンクが HBR3 に変わる。Colorspace だけでも infoframe と VSC SDP が変わる。メタデータは pipe の bpp を 24 から 30 に上げる。
  - 実際の切り替え(2 回)では、パイプが 41 ms 消え、リンクを学習し直し(HDR は 810000、SDR は 540000)、モニタは約 3 秒暗くなった。NONBLOCK の commit の ioctl は 9–10 ms で、フリップのイベントまで 119–125 ms。ブロックする ALLOW_MODESET の commit は、modeset が済むまで戻らない(m1b-plan.md 1.2)。
  - 測ったのは 4K60 だけで、drm.debug が有効な間だった。
  - したがって、設計書 §1-5 と §6.6 の「max bpc を有効化時に一度だけ設定すれば、切り替えは ALLOW_MODESET なしの fastset で済む」は成り立たない。
- Smithay 928d4a9 の事実
  - Smithay の atomic の要求に、任意のプロパティを足す口はない(設計書 §6.6)。コネクタの色は、Smithay の commit とは別の commit で書くしかない。
  - `DrmCompositor::set_format`(`SU/src/backend/drm/compositor/mod.rs:2780`)は、新しい swapchain の最初のバッファを ALLOW_MODESET の TEST_ONLY で試すだけで、何も commit しない。断られると WARN「Mode-setting failed with buffer format」(`:1579`)を出し、古い swapchain を残す。
  - VRR_ENABLED は CRTC のプロパティで、Smithay が commit、TEST、フリップのたびに書く。kokeWM は `DrmCompositor::use_vrr` を呼ばないので、いつも false である(m1b-plan.md 1.2)。
  - Smithay は link-status を読みも書きもしない。ページフリップのイベントは、自分のフリップのものとして扱う(m1b-plan.md 3)。
  - フレームを ALLOW_MODESET の commit(modeset)で出すか、ふつうのページフリップで出すかは、Smithay の望む CRTC の状態が、知っている状態と違うか(`commit_pending`)だけで決まる(`SU/src/backend/drm/compositor/mod.rs:2548-2556`)。比べるのは active、mode、VRR、コネクタの 4 つだけで(`surface/atomic.rs:49-57`、`:688-690`)、コネクタの色のプロパティもプレーンの形式も入らない。
  - `DrmCompositor::reset_state`(`compositor/mod.rs:2534`)は、知っている状態をカーネルから読み直し(`surface/atomic.rs:1002-1024`。望む状態はモードの blob を作り直すだけ)、次のフレームを Full の準備されたフレームにする(`reset_pending`。`compositor/mod.rs:1713`、`:2396-2401`)。Full のフレームは、ダメージがなくても空にならず(`PreparedFrame::is_empty`、`:999-1003`)、使えるプレーンをすべて要求に入れて使っていないプレーンも戻し(`:784-807`)、プレーンの TEST_ONLY を省かない(`:709`)。全面を描かせはしない: `render_frame` は `reset_pending` によらずスロットの buffer age で描く(`:2186`、`:2246`)。modeset を起こすのは、読み直した状態が望む状態と違うときだけである。resume では activate が全出力を切った後なので違い、modeset になる。セッションの中ではカーネルが持つのは Smithay 自身が commit した状態なので違わず、ふつうのページフリップになる。kokeWM の stats の `modeset=1` も、queue の前の `commit_pending` である。
- カーネルの事実【事実: `~/git/linux-6.17.9` の `drivers/gpu/drm/drm_atomic_uapi.c:726-739`、`drm_atomic_helper.c:730-731`。このマシンのカーネル 7.2.2 そのもののソースではない】
  - userspace は link-status を GOOD から BAD に変えられない。GOOD の間は、書いても無視される。
  - BAD の間に GOOD を書くと、その変化が modeset を求め、リンクを学習し直す。カーネルは atomic の commit で BAD を自分では戻さない(m1b-plan.md 3 の 2026-10-02 の追記)。
- HDR_OUTPUT_METADATA の blob は `struct hdr_output_metadata` の 32 バイトで、カーネルはその大きさの blob だけを受け付ける(`backend/tty/color/hdr_metadata.rs` の `BLOB_SIZE`。hdr-probe から移植)。
- logind は、pause を届ける前にマスターを落とす(S3: 7.4 ms 以内。EACCES を 1 回見た。ADR-016 決定 7)。kokeWM は、VT を離れるときにコネクタに何も書けない。
- Wayfire 0.11.0 は wlroots 0.20.2 をリンクする。wlroots は Colorspace と HDR_OUTPUT_METADATA を毎 commit に入れ、max bpc(`pick_max_bpc`)と link-status GOOD を modeset のたびに入れる。DEGAMMA_LUT と CTM は扱わない【事実: `~/git/wayfire/subprojects/wlroots`(d7835334、0.20.2)の `backend/drm/atomic.c:502-517`】。
- 古い XR24 の画素が PQ として読まれると、最大で約 10000 cd/m² のコードになる(m1b-plan.md 3)。

## 決定

1. **書く状態は、コネクタの 3 項目と、同じ要求に入れる link-status Good と CRTC の恒等である。VRR_ENABLED は書かない。**
   - `backend::tty::color::ConnectorColorState { colorspace, hdr_metadata, max_bpc }`。
     - SDR の既定(`ConnectorColorState::SDR`): Colorspace Default、メタデータなし(HDR_OUTPUT_METADATA = 0)、max bpc 8。
     - HDR10: Colorspace BT2020_RGB、メタデータ(HDMI static metadata type 1。EOTF は SMPTE ST 2084、原色は BT.2020、白は D65)、max bpc 10。
   - 1 回の要求(`backend::tty::color::request::color_request`)に、コネクタの Colorspace、HDR_OUTPUT_METADATA(blob の ID か 0)、max bpc、link-status Good(コネクタにあれば)と、CRTC の GAMMA_LUT、DEGAMMA_LUT、CTM の 0(blob なし、つまり恒等)を入れる。
     - CRTC の 3 項目は、SDR でも HDR でも書く。wlroots 0.20 は DEGAMMA_LUT と CTM を扱わないので、ほかに戻す者がいない。M1b ではいつも恒等である。
     - link-status Good は、どの色の commit にも入れる。リンクが GOOD の間はカーネルが無視し、BAD のときは、その commit がリンクを学習し直す。書かなければ、一度 BAD になった後は、SDR へのロールバックもガードの戻しも画面を戻せない(m1b-plan.md 3 の追記)。
   - ドライバにないプロパティは、SDR の既定の値を求めるときだけ要求から外す(SDR の既定はいつでも書ける)。ほかの値を求めれば `ColorApplyError::Unsupported`。BT2020_RGB のない Colorspace も同じ。link-status と CRTC の 3 項目は、なければ外す。
   - プロパティは、面を作る前に名前で読む(`KmsDevice::create_surface` の `color_properties`)。atomic でない装置では、出力の色に触らない(WARN と `ColorProperties::none`)。
   - VRR_ENABLED の書き手は Smithay だけにする(false)。kokeWM は読み直してログに出すだけ。方針は M5 の `use_vrr`。

2. **出力の色は 1 つの選択から決まる。望ましい選択は app が、書いた状態は装置が持つ。**
   - `app::tty::color::OutputColorChoice` は、コネクタの状態、スキャンアウトの深さ、`OutputColor`(encode の計画を与える)の組で、フィールドは非公開、`choose` だけが作る。SDR は {SDR の既定、8bit、`Sdr`}、HDR10 は {決定 1 の HDR10、10bit、`Hdr10`} の 2 通りしかない。
   - HDR10 のメタデータは EDID から取る。最大のマスタリング輝度と MaxCLL はピーク、MaxFALL はフレーム平均の最大、最小のマスタリング輝度は最小。
     - EDID が述べない値(輝度のコード 0 を含む。CP-M1b のレビューの直し)は、1000 / 400 / 0.005 cd/m² にする。ただし既定がフレーム平均をピークの上に置くことはない。
     - DP-2 では、最大のマスタリング輝度と MaxCLL が 1107、MaxFALL が 972 cd/m²、最小のマスタリング輝度が 0.1064 cd/m²(blob の単位で 1064)になる。
     - SDR の白(reference white)は既定 203 cd/m² で、`--tty-sdr-white`(80–480)で変える。
   - 起動のときに、EDID(`KmsDevice::hdr_sink`。KMS が報告するコネクタの EDID の blob)から 2 つの選択を作る(`app::tty::hdr::ColorSchedule`)。時間割がいつか HDR を求め、シンクに HDR の静的メタデータか PQ がなければ、何も書く前に起動が失敗する。読めない EDID は WARN を出し、ないものとみなす。
   - 望ましい選択(`HdrDriver::desired`)は app が持つ。開始と、activate と reset のたびに、これを書く。
   - 装置(`KmsDevice` の `ColorWriter`)は、書いた状態(`written`。書く前は SDR の既定)と blob だけを持ち、方針を持たない。`KmsSession::activate(&state)` と `reset(&state)` は、書く状態を引数に取る。
   - 層: KMS の知識(Colorspace の enum、blob、max bpc、要求、読み直し、`ConnectorColor` トレイト、EDID)は `backend::tty` に置く。切り替えの順序 `output::color_switch::ColorSwitch<C>` は純粋で、選択 `C` を不透明に扱う。`output::drm` は `backend::tty` に依存しない(`DrmPresenter::{set_format, when_idle}`)。`app::tty::hdr::HdrDriver` がこれらを組む。

3. **1 回の書き込みは、TEST_ONLY → ブロックする commit → 読み直しである。ALLOW_MODESET なしの試行はしない。**
   - `ColorWriter::write` の手順
     1. 書く状態のメタデータが、持っている blob のものと違えば、新しい blob を作る。
     2. 要求を作る。新しい blob がなく、KMS が要求のすべての値をすでに報告していれば、TEST も commit もしない。i915 では色の commit がどれも modeset なので、起動、resume、同じ状態の書き直しで余計な modeset をしない。比べるのは `written` でなく KMS の報告なので、pause の間にほかの DRM マスターが変えた状態は書き直す。BAD のリンクは要求の Good と違うので、必ず commit して学習し直す。
     3. TEST_ONLY | ALLOW_MODESET で試し、続けて ALLOW_MODESET のブロックする commit をする(`commit_flags`)。どちらもページフリップのイベントを求めない。Smithay がそのイベントを自分のフリップと取り違えるためである。
     4. 読み直す。link-status が BAD なら `LinkBad`。書いた値のどれかが違えば `ReadBackMismatch`(HDR_OUTPUT_METADATA は blob の ID で比べる)。VRR_ENABLED も読む(ログだけ)。
   - 失敗の分け方(`ColorApplyError`)
     - blob、TEST、commit が EACCES / EPERM で断られたら `NotMaster`、ほかの拒否は `Refused`。どちらでも、何も変わらない。
     - 装置が pause しているか active でなければ、書く前に `Inactive`(`KmsDevice::apply`)。
     - `ReadBackMismatch` と `LinkBad` は commit が通った後に起きるので、`written` は求めた状態になる。
   - S3 では、ALLOW_MODESET なしの TEST_ONLY が 5 通りとも EINVAL だったので、試さない。
   - ブロックする commit は、メインスレッドを止める。S3 から、1 回で 120 ms 以上、ロールバックを含めて約 250 ms と見込む【推論。S4 で、INFO「color switch done」の `apply_ms` と `rollback_apply_ms` で測る】。待ち禁止(設計書 §3.2)の唯一の例外として許す。切り替えの間は描画を保留し、保留のフリップがないとき(`DrmPresenter::when_idle`)だけ書く。同じ CRTC のフリップと競合させないためである。

4. **色の変更は毎回 full modeset とし、約 3 秒の暗転を受け入れる。**
   - max bpc は色状態の一部として、どの色の commit にも入れる(HDR は 10、SDR は 8)。有効化のときに一度だけ設定することはしない。
   - Smithay のソフトフォーク(色のプロパティを Smithay の commit に足し、形式と色を 1 つの commit にする)はしない。i915 はどのみち full modeset にするので、暗転はなくならない(m1b-plan.md 12 章の決めること 1)。形式と色が一時的に食い違う間の画素は、黒フレーム(決定 6)と 3 つの一致の検査(決定 8)で守る。

5. **書く場面は、開始、切り替え、activate と reset、終了のガードである。VT を離れるときと `--tty-check` は書かない。**
   - 開始: `TtyApp::start` の最初に `HdrDriver::write_start_color` が、望ましい選択(時刻 0 のもの)の状態を書く。
     - 装置を開いたときに全出力を切った後(`StartState::AllOff`)で、スキャンアウトの chain(Smithay の最初の TEST_ONLY)を作る前である。
     - SDR の起動も SDR の既定を書くので、前の実行の HDR の残骸を直す(S4 の `leftover-start`)。
     - 断られたら起動の失敗になり(終了コード 1)、ガードが装置を手放す(決定 10)。
     - HDR の起動では、chain を 8bit で作った後、最初のフレームの前に 10bit と PQ の計画にする(`HdrDriver::start_output`)。
   - 切り替え: 決定 6 の Apply。
   - activate と reset: `KmsSession::activate(&desired)` は `DrmDevice::activate(true)`(全出力を切る)の後に書き、`reset(&desired)` は `reset_state` か `activate(true)` の後に書く。
     - (2026-10-08 の注: ここの `reset_state` は装置の `DrmDevice::reset_state` で、全出力を切る。決定 6 の最初のフレームのやり直しの `DrmCompositor::reset_state`(CRTC の状態を読み直すだけで、セッションの中では modeset にならない)とは別のものである。言い方だけを直す。)
     - どちらでも、続く最初のフレームの commit が Smithay の modeset なので、色の commit は CRTC が消えている間に済む【推論。S4 で確かめる】。
     - KMS が望ましい状態を(セッションのためでなく)断ったら、望ましい選択を SDR にして再試行する(WARN「the desired color cannot be written; activating with SDR」)。再試行の間隔と回数は ADR-016 決定 7 のまま(3 回とも失敗したら終了コード 1)。
   - pause: 何も書かない。logind がマスターを落とした後なので、書けない。pause のときに書いてあった状態を覚え、resume の後の台帳の比較に使う(決定 11)。
   - 終了: 決定 10 のガードだけが書く。
   - `--tty-check` は `TtyApp::start` を通らないので、何も書かない。`--tty-check` と `--tty-hdr on` は一緒に使えない(使い方のエラー)。

6. **切り替えは、純粋な状態機械 `ColorSwitch` の順序で行う。**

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

   - 駆動側(`app::tty::hdr::HdrDriver`)が、行動を出力の描画状態、`DrmPresenter`、`ConnectorColor` の上で実行し、フリップ、保留のフリップがないこと、pause、resume を事象として返す。フリップが保留の間に求められた段(Apply、SetFormat)は、そのフリップの後に行う。
   - 保留(`HdrDriver::held`)の間、app は出力を描かない(`VblankClock::hold`)。vblank は、待っていたクライアントの frame callback にいつもどおり答える。
   - 黒フレーム: 描画状態を無効化し(`InvalidateReason::ColorSwitch`)、空の `SceneSnapshot`(デバッグの場面もカーソルも足さない)を全面に描く。古い XR24 の画素が、新しい色状態で PQ として読まれるのを防ぐ(黒は PQ でも 0)。黒が(セッションのためでなく)断られたら、何も書かずに元の選択のまま終える(WARN「color switch abandoned: the black frame was refused」)。
   - SetFormat: `DrmPresenter::set_format` → `KmsScanout::set_format`。新しい `GbmAllocator`(RENDERING | SCANOUT)と、深さの不透明の fourcc(XR30 か XR24)のレンダラの修飾子で、`DrmCompositor::set_format` を呼ぶ。KMS が断れば、RC_CCS_CC を除いて 1 回だけ求め直す(`ScanoutFormat::request`)。答えによらず、次のフレームは全面を描く(`forget_contents`)。
   - UseColor: `OutputRenderState::set_color` が、encode の計画と `invalidate_render_state(ColorChanged)` を 1 つの操作で行う(ADR-011 決定 5、6)。
   - 最初のフレームには 2 つの経路がある。セッションの中では、どちらもふつうのページフリップ(ALLOW_MODESET なし)で、modeset にはならない(背景の Smithay の事実)。
     - まず、ふつうのフリップで出す。
     - 断られたら(Smithay のページフリップの commit。描くものがないときも。ページフリップの経路では、描画のときの TEST_ONLY は断らず、通らない要素を primary プレーンで描く。`compositor/mod.rs:2079-2091`)、INFO「the first frame of the color switch was refused; presenting it again with the whole state」を出し、`DrmPresenter::resume`(`DrmCompositor::reset_state`)の後で、同じフレームをもう一度出す(`ResetStateAndPresent`)。メッセージの「whole state」は、全状態の commit ではない。
     - やり直しが変えるのは、Smithay が知っている CRTC の状態をカーネルから読み直すことと、次のフレームを Full の準備されたフレーム(空にならず、使えるプレーンをすべて要求に入れて試し直し、使っていないプレーンも戻す)にすることである。Full のフレームも buffer age で描く。やり直しが全面を描き直すのは、最初のフレームが断られたときに `DrmPresenter::queue` が中身を忘れた(断られた queue のたびに `forget_contents`。`output/drm.rs:380-383`。2026-10-08 の注: 行は 96b6baf のもの。書いたときの 338-341 から M2 でずれた)からである。拒否の原因が Smithay の持つプレーンの状態か部分の更新なら、やり直しで通りうる【推論】。コネクタと CRTC の状態(色、モード)は送らず、ALLOW_MODESET も付かないので、modeset でしか通らない拒否からは戻れない。やり直しも断られ、ロールバックになる(決定 7)。ロールバックの最初のフレームも、同じ 2 つの経路と同じ制限を持つ。
     - どちらで出たか(`flip`、`reset_state`、2 回とも断られた `refused`)を記録する。`reset_state` はやり直しの経路の名前で、modeset ではない。
     - S4 では、実機の KMS は最初のフレームを一度も断らなかった。形式の変わる最初のフレーム(`hdr-toggle` の 3 回、`hdr-rollback` の 1 回目とロールバックのもの)は、どれもふつうのフリップで通った。`hdr-rollback` の 2 回目は、`Failing<C>` が Smithay の前で断った。KMS が本当に断ったときのやり直しは、実機では通っていない。 注(2026-12-03、W8 の組 E の H1-5 の (b)。judgment-log 145.9 の J-11489): 最初のフレームが fd 切れ(errno が EMFILE か ENFILE、または fd の表が上限)で落ちたときは、やり直しもロールバックもせず段を保ち、アプリの提示の試し直し(その head の時計の遅れの後の pacing の timer)でもう一度出す(`HdrDriver::retry_first`)。judgment-log の J-10122 の fd 切れの猶予(8 回に数えず、60 秒続けば止める)がそのまま当たる。ロールバックの最初のフレームも同じ。前は fd 切れも断りとして数え、ロールバックの最初のフレームも落ちればセッションを終えた(終了コード 4)。決定は変えない。 注(2026-12-11、151 章の CP2 の段 GF。W8-R3#1、W8-R3#2、W8-R3#3(b)。J-11489 の注): (1) 保留の間の時計は、過ぎた試し直しの遅れを timer(か release か pause)でだけ忘れる。前は damage やカーソルなど、遅れの後に来たどの事象でも忘れたので、pacing の timer が張られず、待つ最初のフレームが出し直されないことがあった。(2) fd 切れの見分けは errno が先: EMFILE と ENFILE のほかの errno(EINVAL など)を持つ断りは、fd の表が上限でも fd 切れではなく、ふつうの断り(やり直し、ロールバック)になる。(3) ロールバックの SetFormat が fd 切れで落ちたときも段を保ち、同じ試し直しで深さを当て直す(前は `Fatal`、終了コード 4)。前向きの SetFormat の fd 切れは前のとおりロールバックし、ロールバックの SetFormat の KMS のほかの断りは前のとおり `Fatal`。決定は変えない。
   - 同じ選択の要求は何もしない。切り替えの間の要求は 1 つだけ待たせる(最後の要求。切り替えの行き先と同じなら捨てる)。切り替えが終わってから、次の切り替えとして始める。
   - 切り替えごとに、INFO「color switch done」を 1 行出す。行き先(`to`)、終わりに出しているもの(`shows`)、`rolled_back`、`rollback_failed`、`completed_on_resume`、保留から黒のフリップまで、Apply、SetFormat、最初のフレームの時間、最初のフレームの経路、読み直した link-status と VRR_ENABLED を持つ。
   - `--debug-fail-hdr-first-frame N` は、N 回目の切り替えの最初のフレームとそのやり直しを、chain の前の `Failing<C>` で断る(KMS には届かない)。backend と output には、デバッグの旗を持ち込まない。

7. **失敗した段は、元の選択へまとめてロールバックする。ロールバックが失敗したら終了コード 4。**
   - Apply の `Failed`(`Refused`、`Unsupported`、`ReadBackMismatch`、`LinkBad`)、SetFormat の `Failed`、最初のフレームの 2 回目の拒否で、元の選択へ Apply → SetFormat → UseColor → 最初のフレーム(同じ 2 つの経路)→ Release と進む。WARN「a step of the color switch failed; rolling back」(`step=apply`、`set_format`、`first_frame`)。
   - ロールバックの SetFormat は、chain がすでにその深さなら何もしない。前向きの Apply か SetFormat が断られた後は、Smithay が古い swapchain を残しているからである。続く UseColor が全面を描き直させる(CP-M1b のレビューの直し)。
   - `LinkBad` もロールバックする。ロールバックの commit も link-status Good を書くので、リンクをもう一度学習させる。
   - ロールバックのどれかの段が失敗したら、出力の色は分からない。ERROR「the rollback of the color switch failed; the output's color is unknown」を出し、保留を残し、待っていた要求を捨て、終了コード 4(`Stop::PresentFailed`)で終わる。戻しはガードがする(決定 10)。

8. **描く前に、書いた状態、スキャンアウトの深さ、encode の計画の 3 つが、1 つの選択のものであることを確かめる。**
   - シーンのどのフレームも、切り替えの最初のフレームも、`HdrDriver::present` を通る。そこで `ColorSchedule::agree` が 3 つを比べる。違えば空のシーンで黒を描き、ERROR「the connector's color, the scanout depth and the encode plan disagree; drawing black」を出す(違いが続く間は 1 回だけ)。
   - koke-render も、PQ の計画で 8bit の描画先に書くことを契約のエラーにする(`ContractError::EncodeTarget`。ADR-014 決定 4)。
   - これで、HDR の信号に SDR の計画や 8bit の画素を出すこと(全面がピーク近くになりうる。m1b-plan.md 8 章で影響「高」)を防ぐ。

9. **切り替えの途中の pause は、resume で切り替えを完了する。**
   - 段がセッションのために失敗したら、失敗でなく `SessionGone` にする。Apply は `NotMaster` か `Inactive`。SetFormat は `ScanoutError::{Inactive, NotMaster}`(EACCES / EPERM か、Smithay の `TestFailed` の後に AUTH_MAGIC で確かめたマスターの喪失。ADR-016 決定 7)。提示がセッションのために断られたら、駆動側は何も返さず、pause を待つ。
   - pause か `SessionGone` は、どの段でも `CompleteOnResume(goal)` になる。行き先(ロールバックの途中なら元の選択、待っていた要求があればそれ)を望ましい選択にし、ロールバックも Fatal もしない。pause の間の要求も同じ。
   - resume の順序
     1. activate が望ましい状態を書く(決定 5)。
     2. presenter が `reset_state` で CRTC の状態を読み直し(activate が全出力を切った後なので、次のフレームは modeset になる。ADR-016 決定 7)、描画状態を無効化する。
     3. 駆動側が深さと計画を望ましい選択に合わせ(pause の前のフリップがまだ保留なら、その後で)、`Resumed` で保留を解く。
   - resume はもともと modeset なので、切り替えを完了する代償はない。
   - resume が望ましい深さか計画にできなければ(`Failed`)、SDR に退く(WARN「the desired color cannot be shown after the resume; falling back to SDR」。SDR の状態を書き、SDR の深さと計画にする)。それも失敗したら、終了コード 4。セッションがまた失われたら、次の resume を待つ。
   - resume が pause の前のフリップを待つ間の時間割の要求は、activate が書いた後に来る。そこで、resume が終わってから(またはその前の次の pause で)、ふつうの切り替えとして求める。

10. **戻しは、1 つのガード `ReleasedOnDrop` がする。**
    - `KmsDevice::open` の直後から TTY のモードの終わりまで、装置は `app::tty::ReleasedOnDrop<K>`(M1a の `PausedOnDrop` を改名したもの)が持つ。
      - `release()` は 1 回だけ働く。`written` が SDR の既定でなければ `ConnectorColor::restore_default`(SDR の既定を決定 3 の手順で書く)をし、その後で pause する。
      - Drop は、`release()` と pause をする。
    - 結果はログに出す。INFO「color restore ok」(読み直しつき)、INFO「color restore skipped: session paused」(`NotMaster` か `Inactive`。何も書かない)、ERROR「color restore failed」。SDR の既定が書いてあれば、何も commit せず、何も出さない。
    - 通る経路: 通常の終了、INT / TERM / HUP と `--exit-after`(同じ終了の経路。`app/stop.rs`)、VT 往復の終わり、Fatal と終了コード 4、起動の失敗(部品の Drop)、panic の巻き戻し。
      - 終了の経路(`TtyApp::exit`)と panic の巻き戻し(`TtyApp` のフィールドの順)では、出力(その面)を先に落とし、Smithay が CRTC を切った後で戻す。
      - 起動の失敗は最初のフレームの前なので、CRTC は開いたときに切ったままである。
    - SIGKILL では戻らない。S4 の残骸の試験(`leftover-make`)はこれを使う。残骸は、次の kokeWM の起動(決定 5)、Wayfire の commit(決定 12)、`scripts/tty-run.sh hdr-restore`(Colorspace とメタデータだけを戻し、max bpc 10 は残す)が直す。
    - 記録だけの穴: Drop の中の(明示の `release` の前の)戻しそのものが panic すると、pause が飛ばされる。明示の `release` が panic したときは、巻き戻しの Drop が pause する。

11. **HDR_OUTPUT_METADATA の blob は `ColorWriter` が持つ。**
    - blob を作るのは、書く状態のメタデータが、持っている blob のものと違うときだけである。同じメタデータの書き直し(resume でデスクトップが変えた後など)は、持っている blob を使い回す。
    - 寿命
      - 新しい blob は、要求が組めないとき、TEST か commit が断られたときに、すぐ破棄する。
      - 書き込みが通ったら(KMS がすでにその状態を報告していて、commit を省いたときも)、新しい blob を作った場合とメタデータのない状態を書いた場合に、それまで持っていた blob を破棄する。
      - 持っている blob は、装置を落とすとき(`KmsDevice` の Drop の `ColorWriter::release`)に破棄する。コネクタが参照している blob は、別の DRM マスターが置き換えるまでカーネルに残る。
      - `release` なしで落ちた writer は WARN を出し、blob を台帳に数えたままにする(カーネルが fd とともに破棄する)。
    - 台帳のキーは `kms.property_blob`(`PROPERTY_BLOB`)。出力単位の種類(終了の検査で 0)で、pause をまたいで比べる種類にも入れる。ただし、pause のときと比べるときで書いた色が違えば比べず、INFO「census after resume」に `color_changed=true` を出す。
    - blob の中身は、カーネルの `struct hdr_output_metadata` の順(原色は赤、緑、青)と CTA-861-G の単位(最小のマスタリング輝度は 0.0001 cd/m²)に従う。wlroots 0.20 の最小の扱い(0.0001 をもう一度掛ける)は写さない。

12. **Wayfire への引き継ぎは、Wayfire(wlroots 0.20.2)の commit に任せる。**
    - kokeWM は VT を離れるときに書けない(背景)。HDR のまま VT を離れると、Wayfire はコネクタの HDR の状態を引き継ぐ。
    - wlroots は Colorspace と HDR_OUTPUT_METADATA を毎 commit に、max bpc と link-status Good を modeset に入れるので、復帰の modeset で直る見込みである【推論。S4 の `hdr-roundtrip` で確かめ、段階 5 でエージェントが DP-2 を読む】。
    - DEGAMMA_LUT と CTM は wlroots が扱わないので、kokeWM は SDR でも HDR でも恒等に書く(決定 1)。
    - kokeWM の VT に戻ったら、activate が望ましい状態を書き直す(決定 5、9)。

## 検討した代替案

- **max bpc を有効化のときに一度だけ設定し、切り替えを fastset にする**(設計書 §1-5、§6.6): S3 で、max bpc 10 だけでも、Colorspace だけでも、メタデータだけでも、i915 は full modeset にした。
- **ALLOW_MODESET なしの TEST_ONLY を先に試す**(設計書 §6.6): S3 で 5 通りとも EINVAL だった。毎回の無駄な ioctl になる。
- **Smithay をソフトフォークし、色のプロパティを Smithay の commit に入れる**: 形式と色を 1 つの commit にできるが、modeset の暗転はなくならない。得るのは一時的な食い違いが消えることだけで、それは黒フレームと 3 つの一致の検査で守れる。
- **色の commit を NONBLOCK にして、イベントを待つ**: Smithay がそのイベントを自分のフリップと取り違える。
- **VRR_ENABLED を色状態に入れる**: Smithay と書き手が 2 つになる。
- **装置(`KmsDevice`)が望ましい状態を持つ**: 装置に方針を置くことになる。
- **`DrmPresenter::apply_color(&mut impl ConnectorColor)`**: `output::drm` が `backend::tty` に依存する。`when_idle` で同じ前提(保留のフリップがない)を守る。
- **黒フレームを省く**: 古い XR24 の画素が PQ として読まれ、最大で約 10000 cd/m² のコードが出うる。
- **途中の pause の後、中断した段から続ける、またはロールバックする**: 段の途中の状態(コネクタは HDR、chain は 8bit、計画は SDR など)を resume に持ち越すと、HDR の信号に SDR の計画と 8bit の画素を出しうる(m1b-plan.md 8 章で影響「高」)。ロールバックは、マスターがないので書けない。resume はもともと modeset なので、望ましい選択の全体を一度に適用すれば代償もない。
- **VT を離れるとき(pause)に SDR に戻す**: logind がマスターを先に落とすので書けない。
- **終了時の戻しを panic フックで行う**(設計書 §6.6): フックからは装置に触れない。Drop のガードなら、通常の終了、信号、開始の失敗、Fatal、panic の巻き戻しが 1 つの経路を通る。
- **色を戻さないデバッグの旗(`--debug-skip-color-restore`)**: 製品に危ない旗が増える。残骸は KILL で作る(m1b-plan.md 13 章)。
- **libdisplay-info で EDID を読む**(設計書 §6.6): hdr-probe の解析を試験ごと移植した(m1b-plan.md 12 章の決めること 3。M5 で再検討)。
- **`hdr-restore`(証拠のコード)に max bpc を足す**: 見た目は変わらず、次の modeset が直す(m1b-plan.md 13 章)。

## 結果

- 良い点
  - 出力の色は 1 つの選択から決まり、コネクタ、深さ、計画が食い違っても黒にしかならない。
  - 終了の経路がすべて 1 つのガードを通る。偽物の上で試せる(`app::tty` の `ReleasedOnDrop` の試験。L3 の `a_start_that_fails_after_writing_hdr_restores_the_sdr_default_before_the_pause`、`a_session_exit_while_showing_hdr_restores_the_sdr_default_then_pauses`、`an_exit_while_paused_after_hdr_commits_no_color_and_passes_the_census_check`、`a_failed_rollback_ends_the_session_with_exit_code_4_and_restores_sdr`)。
  - 状態機械は純粋で、遷移、各段の失敗とロールバック、各段の pause を表の試験で固定した(`output::color_switch` の試験)。駆動は L2(`app::tty::hdr::tests`。例: `a_pause_at_any_step_completes_the_switch_on_resume`)と L3 の煙の試験(例: `an_apply_without_the_master_completes_on_resume_with_hdr_applied_once`)で試した。
  - blob の寿命を台帳で数え、多くの切り替えの後に基準線に戻ることを試した(`the_blob_census_returns_to_its_baseline_after_many_switches`)。
  - 起動と resume は、KMS が同じ状態をすでに報告していれば色の commit をしない。
- 悪い点・影響
  - 切り替えのたびに full modeset(パイプが約 41 ms 消える)とモニタの約 3 秒の暗転がある。ロールバックではもう 1 回ある。
  - Apply の間(120–250 ms の見込み)、メインスレッドが止まり、クライアントにも答えない。
  - 最初のフレームのやり直しは、全面のふつうのフリップを 1 回出し直すだけである(決定 6)。modeset でしか通らない拒否からは戻れず、切り替えはロールバックになる。全状態の modeset でやり直す手段(Smithay を patch せずに)は、この ADR では探していない。
  - HDR のまま VT を離れると、次の DRM マスターがその状態を引き継ぐ。SIGKILL でも HDR が残る。
  - 実機ではまだ通っていない(S4 が初めて): EDID の読み、HDR の起動、`KmsScanout::set_format`、切り替えの最初のフレームのふつうのフリップ、ロールバック、resume の再適用、HDR から SDR へのブロックする戻し(S3 のプローブの戻しは、信号や panic の経路では通っていない)、link-status の BAD、Wayfire への引き継ぎ。
  - 測ったのは 4K60 だけ。デスクトップの 143.998 Hz(VRR、6 bpc、HBR3)の HDR が DSC なしに入るかは分からない(M5)。
  - kokeWM が駆動する間、VRR は切れている(Smithay の false)。
- この ADR の範囲外
  - 複数出力、ホットプラグ、出力の再構成、suspend と DPMS からの復帰、kokectl と設定ファイル、EDID をキーにした出力プロファイル(M2)。
  - トーンマップ、144 Hz の HDR(DSC)、VRR の方針、libdisplay-info の再検討(M5)。

## 追記: M2(2026-10-08)

M2 の実装(ブランチ `m2`、1b4fe94)と照らして書いた。m2-plan.md 3 の 24、O8、O4–O6 と 10 章の「`DesiredOutputs`、hotplug、DPMS、起床、kokectl の HDR、60 Hz の規則」を扱う。上の「この ADR の範囲外」のうち、複数出力、ホットプラグ、出力の再構成、suspend と DPMS からの復帰、kokectl と設定ファイル、EDID をキーにした出力プロファイルを、ここで受ける。ステータスは変えない(m2-plan の P1。M1b の完了の文書と一緒に後で確定する)。決定 1–12 の状態機械、書き込みの手順、ガードは変えていない。

1. **望ましい色の源は、app の `DesiredOutputs` になった**(ADR-019 決定 1)。
   - 出力の色は `DesiredColor::{Sdr, Hdr { reference_white }}` で、`outputs.toml` の `hdr` と `sdr_white`(80–480 cd/m²)、kokectl、コマンド行の `--tty-hdr on`(HDR を出せるシンクのすべての head。出せる head がなければ起動を断る)から決まる。`--tty-sdr-white` はなくした(O8。SDR の白はプロファイルか kokectl の `--sdr-white`)。`--tty-hdr-toggle` と `--debug-fail-hdr-first-frame` は M1b の試験のために残した。
   - head ごとに `HdrDriver` を持ち(決定 2 の駆動側を N 出力に)、その望ましい選択を `DesiredOutputs` の色から作る。決定 2 の「装置は書いた状態と blob だけを持つ」はそのまま: `KmsDevice` はコネクタごとに `ColorWriter` を持ち(コネクタの最初の面と一緒に作り、CRTC が変われば作り直して前の blob を手放す)、方針を持たない。
   - 色の変更は出力の構成の 1 つの経路を通る(ADR-019 決定 2)。`plan` の色の段は、モードの段(modeset)の後、電源の段の後に、`BackendControl::set_color` が head の HDR の駆動に求める(決定 6 の切り替え)。modeset で作り直す head には、色が同じでも色の段を足す。
   - head を点けるとき(`ChainHolder::adopt`)、最初のフレームの前にその head の望ましい色を書く。KMS が断れば SDR で点け、構成の色の段がそれを断られた段として報告する。モードを変えた後で色が断られたら、新しいモードの SDR のまま理由を返す。
   - 断られた色と、kokectl の答えの後に戻った切り替え(ロールバック)の色は、望みから外し、示している色を覚える(`OutputWishes::kept_color`。保存しない)。次の変更はそこから始め、もう一度 HDR を求めれば切り替える。

2. **60 Hz の規則**
   - HDR は `[outputs] hdr_max_refresh_hz`(既定 60、1–1000)に 0.5 Hz の余りを足した refresh までにする(`output::configure::Rules`)。i915 は 60 Hz を超える DP-2 の HDR で bpc を下げて TEST_ONLY を通しそうなので、TEST には頼らない。何にも触れる前に規則で断る(`PlanError::HdrRefresh`。kokectl には上限とともに返す)。
   - 規則は、モードか色が変わる head だけに当てる。上限を下げた再読込の後も、すでに HDR を示している head は他の変更を止めない(CP-M2-4..7 の直し)。
   - 144 Hz の HDR(DSC)は M5(M5b)。

3. **activate**(決定 5、9 を N 出力に)
   - `KmsSession::activate` と `reset` は、駆動している head ごとの `(コネクタ, 望ましい状態)` の列を取って書く。KMS が(セッションのためでなく)断った head は、望ましい選択を SDR にして再試行する(WARN「the desired color cannot be written; activating with SDR」)。
   - その後、各 head は決定 9 の順で戻る。電源を切った head は消えたまま(ADR-019 決定 7)。

4. **DPMS**: 電源の段は色の段の前に当てる。電源を切った head への色は理由つきで断り(「the head is powered off; it takes a color once it is on」)、点けた後に当てる。色の切り替えが保持している head は切らない。点けるときは activate と同じに戻し、色の駆動を再開する。

5. **起床**(ADR-019 決定 8): 戻り道は、望ましい色を link-status Good とともに書き直す。決定 1 の Good はここでも働く: KMS がすでにその状態を示していれば commit せず、眠りが残した BAD のリンクは学習し直す。起床の後の読み返しが BAD のリンクを見れば、駆動し直す。

6. **hotplug**(ADR-019 決定 5): 来た head の色は、読み直した `outputs.toml` とコマンド行から決める。EDID の HDR のシンクは head ごとに読み(`HeadFacts::sink`)、同じモニタかの判定に入る(シンクが変われば別のモニタとして作り直す)。終了の戻し(決定 10)は、色を書いたコネクタごとに行う(`ReleasedOnDrop::release`)。

7. **kokectl の HDR**(ADR-020)
   - `kokectl output NAME hdr on|off [--sdr-white N] [--save]`。`--sdr-white` は HDR の SDR の白で、off とともに渡せば次の HDR のために保つ。
   - 答えは切り替えを始めたところで返す。切り替えが途中で戻ったら WARN を出し、次の変更は戻った色から始める。
   - `--save` は、そのモニタの `hdr` と `sdr_white` を `outputs.toml` に書く。断られた段があれば保存しない。
   - `kokectl outputs` は、出力ごとに HDR か SDR と SDR の白を示す。

8. **S6a の s6-hdr**(2026-10-07、m2-plan 15.10): 144 Hz の `hdr on` は理由つきで断られた。60 Hz の `hdr on --save` で XR30 になり、起動し直すと HDR で始まり、`hdr off --save` で SDR に戻った。DP-2 の S4 の承認の条件(上のステータス)は変えていない。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B3-10(type 1 の半分)と B3-11 を、直しの波 1 で直した。決定 2 の範囲を細かくするだけで、決定は変えない。ステータスも変えない(M1b の完了の文書と一緒に後で確定する)。

1. **HDR のシンクは、Static Metadata Type 1 を述べるもの**(決定 2 の「シンクに HDR の静的メタデータか PQ がなければ」を細かくする。B3-10)。
   - HDR_OUTPUT_METADATA が運ぶのは HDMI static metadata type 1 だけ(決定 1)。`edid::hdr_sink` は、CTA の HDR static metadata block が descriptor の byte(SM_0..SM_7、CTA-861-G 7.5.13)で type 1(SM_0)を述べるときだけ、シンクとする。述べない block は無いものと数え、HDR は `ColorChoiceError::NoHdrSink` で断る(Mutter と同じ)。前は PQ だけを見て、type 1 を述べない sink にも type 1 のメタデータを送りえた。
   - block の checksum は見ない。kokeWM は EDID をカーネルの EDID プロパティからだけ読む。カーネルは base block の壊れた EDID を出さず、壊れた拡張を除き、CTA の拡張だけは意図して残して自分も HDR のシンクを読む。kokeWM が断るとカーネルより厳しくなり、CTA を書き換えるスイッチやアンプの先で HDR を落としうる(Codex の checksum の半分は取り下げた)。
   - ユーザーの DP-2 の block は SM=0x01 で、振る舞いは変わらない(DP-4 と HDMI-A-2 は HDR の block を持たない)。
2. **frame average と最小は、述べた値でも peak を超えない**(決定 2 の「既定がフレーム平均をピークの上に置くことはない」を、述べた値に広げる。B3-11)。
   - EDID の Desired Content Max Luminance と Max Frame-average は独立な符号で、自分と矛盾する EDID(例: 符号 100 と 150 で、peak 436.2、frame average 1288.4 cd/m²)は MaxFALL > MaxCLL の blob を作っていた。CTA-861.3 の定義では MaxFALL ≤ MaxCLL で、カーネルは見ない。
   - `choose` は、述べた値でも既定でも、frame average と最小を peak で切る。peak は上げない(モニタが述べたより明るい MaxCLL を名乗らない)。矛盾した EDID を HDR 非対応として断る案は、今 HDR が出ているモニタの振る舞いを変えるのでとらなかった。
   - 矛盾しない EDID と既定の場合の結果は変わらない(DP-2 の 1107 / 972 も同じ)。M5b の color-management-v1 が出力の輝度をクライアントに広告するとき、この不変条件が矛盾の漏れを防ぐ。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、決定と追記を HEAD(96b6baf)のコードと照らした。決定は変えない。ステータスも変えない(案はユーザーの確かめに出す。2026-10-09 にユーザーが承認し、ステータスを改めた)。

1. **最初のフレームのやり直しの記述**(m1b-plan.md 14.8 の 3): 2026-10-03 に直した記述(ステータスの注、背景の Smithay の事実、決定 6、決定 9 の resume の 2、結果)が、HEAD のコードと合うことを確かめた。
   - やり直し(`ResetStateAndPresent`)は、`HdrDriver::present_first` が `DrmPresenter::resume` → `KmsScanout::resume`(`DrmCompositor::reset_state`)の後で、同じフレームを出す。stats の `modeset` は、queue の前の `commit_pending()`(`KmsScanout::queue`)である。
   - 偽物と試験も同じ前提に立つ。`FakeScanout` は CRTC が切れている間だけ commit を modeset にし、`resume` は Smithay の `reset_pending` だけを写す。`app/tty/hdr/tests.rs` が modeset を期待するのは、開始と resume の最初のフレームだけである。tty_report は、modeset を 1 + resume の数と求める実行(S4 の実行など。M2 の電源、起床、hotplug の実行は数を注にするだけ)で、やり直しの modeset を足さない。
   - 決定 5 の `reset` の後の `reset_state` は装置の `DrmDevice::reset_state`(全出力を切る)で、やり直しのものとは別である。決定 5 に注を入れた。
   - コードの文言に残る「whole state」(INFO のメッセージ、`output::color_switch` の注釈と試験の名前)は、Smithay の Full のフレームのことで、全状態の commit ではない(`app/tty/hdr.rs` の `FIRST_FRAME_RETRY` の注釈)。

2. **S4 の結果**(2026-10-03。`docs/research/evidence/m1b-s4/`、m1b-plan.md 14 章)
   - ステータスの承認の条件は、8 つの実行で満たした。HDR の起動(hdr-pattern)、切り替え 3 回(hdr-toggle)、注入した拒否からのロールバック(hdr-rollback。271 ms)、VT 往復 3 回の後の再適用(hdr-roundtrip)、残骸からの SDR の起動(leftover-make と leftover-start)、通常の終了での SDR への戻し(4 回の `color restore ok`)。読み直しはどれも書いた値と合い、link-status は good だった。
   - 【推論】の答え
     - 決定 3 の時間: Apply は 123–406 ms、ロールバックの Apply は 118.4 ms だった。hdr-rollback の 1 回目の Apply が 405.9 ms で、その切り替えでメインスレッドは 445 ms 止まった(原因は分からない)。見込み(1 回で 120 ms 以上、ロールバックを含めて約 250 ms)より幅が広い。
     - 決定 5 の activate: hdr-roundtrip で、resume ごとに望ましい HDR を書き直した。modeset は開始と 3 回の resume の 4 つだった。1 回目の resume は activate が EACCES で断られ、`reset` の再試行で通った(ADR-016 決定 7)。
     - 決定 12 の Wayfire への引き継ぎ: HDR のまま渡した 3 回とも、Wayfire の DP-2 は普通の SDR だった(ユーザーの目視)。S4 の後の DP-2 は、Colorspace Default、メタデータなし、max bpc 8、LUT と CTM なし、VRR_ENABLED 1(Wayfire の値)だった。
   - 「結果」の「実機ではまだ通っていない」のうち、S4 の後も実機で通っていないもの: 戻しの信号、開始の失敗、Fatal、panic の経路(L2 / L3 だけ。信号は通常の終了と同じ経路)、KMS が最初のフレームを本当に断ったときのやり直し、link-status の BAD(m1b-plan.md 14.3 の完了条件 3)。
   - M2 の S6a では、加えて s6-dpms(60 Hz の HDR の DP-2 で電源の切りと入れ。kokectl の 40 個がどれも 0 で終わった)と、追記 M2 の 8 の s6-hdr が通った(`docs/research/evidence/m2-s6/`)。

3. **HEAD での名前**(決定の中身は変わらない)
   - 決定 2 の EDID の読み: `KmsDevice::hdr_sink` はもうない。head の事実(`HeadFacts::sink`)が `edid::hdr_sink` で読む(追記 M2 の 6)。
   - 決定 3 の `KmsDevice::apply`: コネクタごとの `ColorWriter` に書く `ConnectorColors::apply_to` になった(追記 M2 の 1)。`Inactive` の判定(装置が pause しているか active でない)はそこにある。
   - 決定 6 の保留: app が head の `VblankClock`(M2 で koke-timing に移った)に渡す `ClockEvent::Hold` と `ClockEvent::Release` である(`app/tty.rs`)。`VblankClock::hold` という関数はない。
   - 決定 8 の 3 つの一致の検査: M2 で `HdrDriver::agree` になった(M1b は `ColorSchedule::agree`)。時間割の SDR と HDR の選択に、望ましい選択と示している選択を加えた、駆動側が知っている選択のどれか 1 つと 3 つが合えばよい。M2 では、構成の色の段(`outputs.toml` と kokectl)が、時間割にない SDR の白の HDR の選択を求めうる。

## 追記: M3-0 の Z16(2026-10-09)

M2 の Codex の見直しの B3-05 を、M3-0 の Z16 で直した(`docs/design/m2-codex-review.md` の B3-05 と B3-UD4、m3-plan 5 章の Z16)。決定 11 の寿命の最後の項(装置を落とすときに破棄する)を改める。新しい ADR にせず決定 11 への追記にするのは、ユーザーの決定(2026-10-08、B3-UD4。「直しは ADR-008 決定 11 の追記」)のとおり。決定のほかの項とステータスは変えない。

1. **装置を落とすときは ioctl を出さず、blob は fd の close に任せる**。
   - 前は、HDR の head を持ったまま別の VT にいる間に kokeWM が終わると、`KmsDevice::drop` が `ColorWriter::release` で、seat が pause した fd に DESTROYPROPBLOB を出していた。libseat.h の「disable の後は装置を使わない」に反する。観測できる害はない(DESTROYPROPBLOB は master が要らず、自分の file の参照を外すだけで、直後の fd の close が同じことをする)。
   - 今は `KmsDevice::drop` は ioctl を出さない。各 writer の `ColorWriter::leave_to_fd_close` が、持っている blob を台帳から外すだけにする。カーネルは file の blob を fd の close で壊す(`~/git/linux-6.17.9` の `drivers/gpu/drm/drm_file.c:254` の `drm_property_destroy_user_blobs`)。fd の最後の参照は Smithay の `DrmDeviceFd`(面、notifier、GBM が共有)にあり、kokeWM は close を観測できないので、手放した時点で台帳から外す。
   - `KmsDevice` を落とすのは、いつも `ReleasedOnDrop` が装置を pause した後(終了、起動の失敗、panic の巻き戻し。決定 10)なので、seat が pause したかで分けず、いつも ioctl を出さない。seat が pause していない終了では、SDR の既定の書き戻し(`ReleasedOnDrop::release`)が通れば、メタデータのない状態の書き込みが blob をその前に壊している。fd の close まで残るのは、書き戻しが断られたとき(KMS の拒否、マスターの喪失、seat の pause)だけである。
   - `ColorWriter::release`(すぐ壊す)は、装置を使っている間に writer を作り直すとき(コネクタの CRTC が変わったとき。`KmsDevice::write_color_with`)だけに使う。
   - 台帳の `kms.property_blob` は、どの終了でも基準線に戻る。`release` も `leave_to_fd_close` もせずに落ちた writer の WARN と、その blob を台帳に残す扱いは変えない。
   - 試験: L2 `app::tty::tests::a_paused_device_let_go_leaves_its_blob_to_the_fd_close`(直す前は、paused の fd に `destroy_blob` が出て赤)、L0 `backend::tty::color::writer::tests::a_writer_let_go_leaves_its_blob_to_the_fd_close`。偽物の `FakeColorKms` は、seat が pause している間の呼び出しを記録する(`set_paused`、`calls_while_paused`)。`FakeKms` は pause と activate でそれを切り替え、Drop で `leave_to_fd_close` する。前の振る舞いを固定していた試験 4 本の期待を改めた: `app/tty.rs` の `letting_a_paused_device_go_commits_nothing_and_logs_the_lost_session` と `a_restore_kms_refuses_is_an_error_and_the_device_is_paused`、`testkit/fake_tty.rs` の `a_device_dropped_while_showing_hdr_leaves_its_blob_to_the_fd_close`(前の名前は `a_device_dropped_while_showing_hdr_leaves_no_blob`)、GPU の `app/tty/gpu_tests.rs` の `an_exit_while_paused_after_hdr_commits_no_color_and_passes_the_census_check`(`--census-check` で通る)。どれも、pause の後に fd への呼び出しがなく、blob が fd に残り、台帳が基準線に戻ることを見る。
2. **記録だけ**: 同じ終了の道で、Smithay の `InternalDrmDeviceFd::drop` は privileged なら DROP_MASTER を出す(`SU/src/backend/drm/device/fd.rs:23-31`。`SU/` は `third_party/smithay/`)。kokeWM の使い方(unprivileged)では出ない(B3-05 の確かめの注)。

## 追記: M5a の波 2 の V2(2026-10-15)

m5a-plan 5 章の V2(3 の 14、4.6、表 4.4 の V-E13)。決定 1 の「VRR_ENABLED の書き手は Smithay だけ(false)。方針は M5 の `use_vrr`」を改める(ADR-028 決定 15 の最後の項がこの追記を求めた)。決定のほかの項とステータスは変えない。判断は judgment-log の M5a の波 2 の V2。

1. **VRR_ENABLED の書き手は Smithay だけのまま、値を kokeWM が決める**。色の状態に VRR_ENABLED を入れない(色の commit は書かず、読み戻すだけ)。値は head の望み(m5a-plan V3 の方針。それまでは誰も求めないので偽のまま)で、ALLOW_MODESET なしの切り替え(`ScanoutChain::try_vrr`、Smithay の patch 13)と、もともと modeset の commit(head を点ける、DPMS の後、activate の後)に載せる `use_vrr`(`ScanoutChain::vrr_in_modeset`)だけで変える。どのフリップも Smithay の値を書く(背景の Smithay の事実)。
2. **色の切り替えの後の照らし**(V-E13): Apply の読み戻しの VRR_ENABLED(決定 1 の 4 の「ログだけ」)を、切り替えの終わりにその head の確かな値(最後のフリップが書いた値)と照らす。違えば WARN し、全面の合成のフレームを求めてフリップで書き直す。切り替えの最初のフレームのフリップがすでに書き直しているので、ふつうは同じである。読み戻しは `HdrDriver::take_read_back_vrr` が持つ。
3. **切り替えの終わりは装置の構成の世代を進める**(m5a-plan 4.11 の `KmsOrder::color_changed`): その前に求めた VRR の試しは古くなり、新しい色の上で求め直す。色の commit そのものは今のまま `DrmPresenter::when_idle` の中(フリップを待つ)で、`KmsOrder` を通さない(色の切り替えを `KmsOrder` に通すのは後の項目)。

## 追記: M5b の波 1 の W6(2026-10-16)— ピークと最小の上書き、EDID の色度

- 決定 2 の追記 M2 の「出力の色は `DesiredColor::{Sdr, Hdr { reference_white }}`」は `DesiredColor::{Sdr, Hdr(ColorOverrides)}` になった。`ColorOverrides { reference_white, peak, min }` は `output::configure` に移し(app の層の `app::tty::color` から下の層へ)、`outputs.toml` の `peak` と `min`、kokectl の `--peak` と `--min` が設定する(ADR-020 の追記「M5b の波 1 の作業者 K6W6」)。上書きのピークと最小は EDID の値の代わりで、Codex の追記 2 の clamp(フレームの平均と最小はピーク以下)を上書きにも当てる(ADR-029 決定 33)。
- EDID の基本ブロックの色度を `edid::chromaticities` で読み、`app::tty::color::edid_primaries` が色空間になるか検べて `HeadFacts::primaries` に持つ(ADR-029 決定 32)。HDR のメタデータの blob の primaries は今の BT.2020 のまま(変えない)。出力の記述の target の primaries に使うのは Q4。

## 追記: M5b の波 2 の作業者 H1Q4(2026-10-16)— 切り替えの使い勝手(H1a)と出力の 3 つの状態

m5b-plan H1a、Q4、ADR-029 決定 34–36。決定 4(Smithay の commit に色を足さない)は変えない(H1b、H1c は後)。判断は judgment-log 45.6。

- **1 つの計画**: HDR を `hdr_max_refresh_hz` より速いモードで求めると、同じ解像度で上限以下の一番速いモードを求める(`output_config::hdr_modes`。DP-2 の 143.998 Hz は 60 Hz)。モードの変わる計画は configurator の modeset で、adopt が始めの色を書き(TEST → ブロックする commit → 読み戻し)、鎖の深さと encode を合わせ、最初のフレームを commit する。前に M5a の装置全体の TEST が始めの色ごと end state を TEST する。切り替えの黒の段はなく、色の commit は古い CRTC を消した後、新しいモードの最初のフレームの前(暗い時間が 1 回か 2 回かは推論。S10 の s10-switch で測る)。`hdr off` は SDR のモード(プロファイルの `mode`)に戻る。
- **計画の単位のロールバック**: TEST の拒否は何も始めない。鎖と最初のフレームの拒否は configurator が前のモードと色に戻す。始めの色の拒否は SDR に落ち、`Configured::unfinished` の `HdrModePlan` を app が SDR のモードへ構成し直して全部戻す(WARN「the HDR color was refused after the head's modeset; …」)。同じモードの切り替えのロールバックは決定 6 のまま。
- **3 つの状態**: `HdrDriver` は `desired` と描いている色を `OutputColorStates { desired, applied + epoch, presented }` で持つ。`UseColor`(と起動、resume の encode)が applied を替えると描画の epoch が進み、その epoch のフレームの flip で presented になり、出力の記述が color-management-v1 のクライアントに広告される(Q4)。ロールバックは presented を変えない。

## 参照

- [M1b 実装計画](../design/m1b-plan.md)(1.2、3 の「書く状態」と追記、「色状態の commit」、「出力の色は 1 つの選択から」、「切り替えの途中の pause」、「切り替えの最初のフレーム」、「黒フレーム」、「戻しはガードがする」、4.5、7 章、8 章、12 章の決めること 1、3、13 章、第 3 波と第 4 波の T2 / T3 / T5 の注、M1b のレビューの直し、14.5 と 14.8 の 3(S4 の後の、最初のフレームのやり直しの記述))
- [設計書 §1-5、§3.2、§6.6 素直な HDR](../design/architecture-proposal.md)
- [docs/research/evidence/tty-s3/](../research/evidence/tty-s3/README.md)(S3 の HDR プローブ)、[docs/research/evidence/hdr-probe/](../research/evidence/hdr-probe/README.md)(移植元の解析と blob、戻しのガードの元)
- [docs/architecture.md](../architecture.md)(backend::tty の `color` と `kms`、`output::color_switch`、`output::drm`、app の HDR の駆動と終了)
- コード(kokewm-core): `backend/tty/color.rs`、`backend/tty/color/{request,writer,hdr_metadata}.rs`、`backend/tty/edid.rs`、`backend/tty/kms.rs`、`output/color_switch.rs`、`output/drm.rs`、`output/drm/{kms,format}.rs`、`app/tty.rs`(`ReleasedOnDrop`、`TtyApp::{start, pause, activate, exit}`)、`app/tty/color.rs`、`app/tty/hdr.rs`、`app/tty/hdr/failing.rs`
- `~/git/wayfire/subprojects/wlroots`(0.20.2)の `backend/drm/atomic.c:502-517`、`~/git/linux-6.17.9` の `drivers/gpu/drm/drm_atomic_uapi.c:726-739`、`drm_atomic_helper.c:730-731`
- ADR-005(台帳)、ADR-011(色の変更の無効化)、ADR-014(`EncodeTarget`)、ADR-015(modeset の commit はブロックする。追記「M1a 段階 4」の 7)、ADR-016(TTY バックエンド、セッションの pause と activate、終了の順序)
- 追記 M2: [M2 実装計画](../design/m2-plan.md)(3 の 24、段階 5 の O2b、O4–O6、O8、15.6、15.7、15.10 の s6-hdr)、[docs/research/evidence/m2-s6/](../research/evidence/m2-s6/)。コード(kokewm-core): `output/configure.rs`(`DesiredColor`、`Rules`、`plan`)、`app/output_config.rs`、`app/profiles/wishes.rs`(`kept_color`)、`app/tty/heads.rs`(`Adoption`)、`app/tty/changes.rs`、`app/tty/power.rs`、`app/tty/wake.rs`、`app/ipc/answer.rs`(`change_hdr`)。ADR-019(出力の構成)、ADR-020(kokectl と `outputs.toml`)
- 追記 M3-0 の Z16: [M3 実装計画](../design/m3-plan.md)(5 章の Z16)、[M2 の Codex の見直し](../design/m2-codex-review.md)(B3-05、B3-UD4)。コード(kokewm-core): `backend/tty/color/writer.rs`(`leave_to_fd_close`)、`backend/tty/kms.rs`(Drop)、`testkit/fake_color_kms.rs`、`testkit/fake_tty.rs`
