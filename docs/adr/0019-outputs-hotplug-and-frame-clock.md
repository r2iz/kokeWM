# ADR-019: 出力の構成、hotplug、復帰、フレームの時計

- ステータス: 承認済み(2026-10-08、M2 の完了で照合)。M5a の波 4 の X2 の追記(2026-10-16。決定 3 を改める: 何かを消す前の装置全体の TEST。草案、M5a の完了で照合。2026-11-20 の M7 のマージで確定した: ユーザーの答え Q1 の (a)、judgment-log 121.10 の J-8259)あり。M3 の R2 の追記(2026-10-10。headless のフリップと presentation)あり。M3 の Z5b の追記(2026-10-10。決定 9 の形: 目標の提示時刻と `Shown`)あり。M3 の C3 の追記(2026-10-10。キャプチャ中の窓の歩調)あり
  - m2-plan.md 第 1 版の 3 章(3 の 17、3 の 20–27、3 の 32–34)、4.4、4.5、4.10、10 章に基づき、ブランチ `m2` の 1b4fe94 の実装と照らして書いた。波 8 と波 9 の直し(m2-plan 15.9、15.10)を含む。
  - M2 の完了の照合は M2 の完了(2026-10-08、U4 の判定と受け入れの後)で行った(追記)。
  - ADR-016 の決定 3(1 出力、起動で全出力を切り選んだ 1 つだけを駆動)と決定 10 の「複数出力とホットプラグ(M2)」を広げる(ADR-016 の追記 M2)。ADR-008 の色の決定はそのまま使い、出力の構成の 1 つの経路に入れる(ADR-008 の追記 M2)。

## 背景

- M2 の関門は、ユーザーの 3 枚のモニタで普段の作業ができること(m2-plan 0 章、1.3)。HDMI-A-2 は AV アンプ(1920x1080@60、信号を失うと HPD が揺れる)、DP-2 は 27M2V(3840x2160@143.998、スケール 1.5、HDR10 を出せる)、DP-4 は 1920x1080@60。
- M1a / M1b の TTY は 1 出力だけを駆動した。起動で全出力を切り、選んだ 1 つ以外は終了まで消えたままだった(ADR-016 決定 3)。
- Smithay 928d4a9 の事実(m2-plan 1.2)
  - `DrmOutputManager::initialize_output` は 1 つの `&mut R` を取り、新しい CRTC が断られると他の CRTC をその renderer で描き直す(`SU/src/backend/drm/output.rs:313-330, 395-405`)。kokeWM の `OutputRenderer` は 1 出力の `OutputScene` を借りる(`vk_smithay/view.rs`)ので、他の出力を違うシーンで描くことになる。
  - TEST は面ごとの `test_state` だけで、装置全体の TEST はない(`surface/atomic.rs:694`)。`DrmCompositor::new` は最初のバッファを ALLOW_MODESET の TEST_ONLY で試す。この TEST_ONLY は自分の CRTC しか見ない。
  - `DrmDevice::activate(true)` は全コネクタを外す(`device/mod.rs:437-438`)。`reset_state` は `pending_frame` を消さず、`clear()` は消す(`compositor/mod.rs:2534-2538, 4085-4097`)。
- カーネルと drm-rs の事実(m2-plan 15.10)
  - DRM マスターが mode の数 0 で GETCONNECTOR を聞くと、カーネルはそのコネクタを強制で probe する(`drm_connector.c`)。drm-rs の `get_connector(handle, false)` も、mode を挙げないコネクタにはそう聞く。
  - M1a の S3 では起動の 0.9 秒のうち 676 ms がこれだった(ADR-016 の結果)。S6a では、HDMI-A-2 がつながっている間、hotplug、起床、activate、起動の読みのたびに 0.676–0.824 秒ループを止めた。
- 実機の事実(S5a、S5、S6a。m2-plan 15.9、15.10)
  - 別の VT のデスクトップがコネクタを probe し直すと、同じモニタのモードの一覧が変わる。M2 の最初の hotplug はこれを別のモニタとみなし、VT の往復のたびに 3 つの head を消して作り直した。
  - AV アンプは電源の入り切りのたびに約 2 秒 HPD を落とした。戻るたびに EDID の識別、HDR のシンク、41 個のモードは同じで、物理の大きさだけが 0x0 と 530x300 を交互に述べた。
  - DP-4(BenQ GW2480)は電源ボタンで切ってもシンクとして残るか、1 秒未満だけ切れる。DP の deep sleep は抜去に見える(m2-plan 1.4)。
  - i915 は眠る前に commit を終えることが多く、フリップの事象が起床の後に遅れて来るだけのことがある。freeze と resume の CLOCK_MONOTONIC の時間のため、眠る前のフリップが 1 秒の見張りを超えて見える。
  - mpv 0.41 は、最後に `wl_surface.enter` した出力の refresh を表示の速さにする(Mesa 26.2 の FIFO と wp_presentation v2 のとき)。それが歩調をとる出力と違うと、2.4 倍速か 0.5 倍速になった。
  - 窓を DP-2(1.5)へ引く間、落とすまでスケールを変えないと、引いている間ぼやける(S5 のユーザーのメモ)。
- i915 は DP-2 の 144 Hz の HDR で bpc を下げて TEST_ONLY を通しそうなので、TEST では断れない(m2-plan 13 章の F5、ADR-008)。
- 設計書の規則: メインスレッドで GPU を待たない(§3.2)、スケールの変化でやること(§6.8)、跨ぐ窓のスケールは最大面積とヒステリシス(§3.4)。

## 決定

1. **出力の構成の唯一の源は、app の `DesiredOutputs` である。**
   - `output::configure`(純粋。KMS を知らない)の `DesiredOutputs` は、head(`HeadId`)ごとの `DesiredOutput { enabled, mode, position, scale, transform, color, power }` を持つ。挙げない head は無効。
   - TTY の app は、望むもの(`desired`)、head が見せているもの(`shown`)、その元(`OutputWishes`。決定 4)を持つ。
   - 起動、activate、hotplug、kokectl の変更、設定の再読込、DPMS は、どれも 1 つの経路 `app::output_config::configure(current, desired, rules, backend)` を通る(`app/output_config.rs:74`)。

2. **`plan` は、誰が当てるかで 4 つに分ける**(`output::configure::plan`、`output/configure.rs:194`)。
   - `kms`: `KmsStep::Disable` を先に、`KmsStep::Enable { head, mode }` を後に並べる。モードの変わる head と新しい head だけが Enable(modeset)になる。
   - `color`: Enable の head すべてと、色だけが変わる head。modeset は head を作り直すので、色が同じでも色の段を足す。
   - `relayout`: 位置、スケール、transform、大きさ、有効な head の集合のどれかが変わった。窓と出力の枠が付いて行く。
   - `power`: 電源が変わる head。modeset は head を点けるので、消したい head の Enable にも足す。
   - 規則(`Rules`)は、何にも触れる前に断る(`PlanError::HdrRefresh`)。HDR は `[outputs] hdr_max_refresh_hz`(既定 60 Hz)に 0.5 Hz の余り(`REFRESH_SLACK_MHZ`)を足した refresh までにする。規則はモードか色が変わる head だけに当てる。上限を下げた再読込の後も、すでに HDR を示している head は他の変更を止めない(CP-M2-4..7 の直し)。
   - 当てる順: KMS の段を `ConfigureMode::Test`、次に `Apply`(`BackendControl::configure_outputs`)。その後、電源の段をすべて、次に色の段をすべて、head ごとに当てる(`set_power`、`set_color`)。電源を切った head に色は当てない(TTY は断る)。
   - 色か電源が断られたら、その head は前のまま(modeset で作り直した head は SDR で点いたまま)にして、理由を返す(`Configured::refused`)。モードを変えた後で色が断られたら、新しいモードの SDR のままになる。
   - ネストのバックエンドは、`configure_outputs`、`set_power`、`set_color` を `ControlError::Unsupported` で断る(`app/nested.rs`)。ネストの 1 出力はホストの窓に従う(ADR-013)。

3. **複数出力の modeset の調停は自前で行う。装置全体の TEST はしない**(`app::tty::outputs::TtyConfigurator`)。
   - `test` は KMS に触れない静的な検査である。点ける head がつながっていて、そのモードを挙げていること。CRTC が足りること。CRTC は、head ごとの好み(今駆動している CRTC、装置を開いたときにコネクタがいた CRTC、残りを資源の順)から、二部マッチング(増加路)で割り当てる(`assign_crtcs`、`app/tty/outputs.rs:583`)。
   - `apply` は、消す head を先に消し(チェーンを落とすと CRTC が切れる)、点ける head を 1 つずつ点ける。点けるとは、`DrmCompositor` のチェーンを作り(最初のバッファの ALLOW_MODESET の TEST_ONLY)、`ChainHolder::adopt` がその head の最初のフレームを commit すること(modeset)である。
   - 各 TEST_ONLY は自分の CRTC しか見ないので、帯域や PLL の拒否は最初のフレームの modeset で初めて出うる。これも head の拒否に数える(m2-plan 15.2 の O1)。
   - KMS が断ったら、レンダラの暗黙の修飾子(`DRM_FORMAT_MOD_INVALID`)だけで 1 回だけ求め直す(`ScanoutModifiers::Implicit`。Smithay の `DrmOutputManager` と同じ)。セッションがないための拒否(`Inactive`、`NotMaster`)は求め直さない。
   - また断られたら、すべての head を前の駆動に戻す(`roll_back`): 変えた head を消し、前に駆動していた head を点け直す。戻せなかった head は消えたまま `ConfigureError::RollbackFailed { off }` で返し、消えたものとして記録する。次の構成がもう一度求める。
   - 起動で断られた head は消えたままで、activate のたびにやり直す。実行中の変更は、KMS に断られた head をやり直さない(`app::tty::changes` の `refused_kept_off`)。

4. **出力の識別とプロファイル**
   - head の識別 `HeadIdentity { make, model, serial, connector }` は EDID の基本ブロックから作る(`backend::tty::edid::head_identity`)。make は PNP の 3 文字。model はモニタの名前で、なければ製品コード(`0x` と 16 進 4 桁)。serial はシリアルの文字列で、なければ 0 でないシリアル番号(`0x` と 16 進 8 桁)、それもなければ空。EDID がなければ、コネクタの名前だけが見分ける。
   - プロファイルは `outputs.toml` の `[[output]]` である(ファイルの形、最初の書き込み、保存は ADR-020)。当てはまるプロファイルのうち、名指すフィールドの多いものが勝ち、同じ数なら先のものが勝つ(`Profiles::matching`)。
   - フィールドごとの優先順は、実行中の変更 > セッションの変更(コマンド行と、断られて kokeWM が代わりに選んだもの。起動で規則に断られた HDR の代わりの SDR、KMS が変えられなかった色) > `outputs.toml` > 既定(有効、最初の PREFERRED のモード、スケール 1、normal、SDR、点いている)である(`app::profiles::resolve`、`app/profiles.rs:305`)。実行中の変更は kokeWM が終わるまで勝つ。設定の再読込は、それを上書きしない。
   - 位置のない出力は他の出力の右に並べ、有効な出力全体を `koke_geom::repack` で隙間も重なりもなく詰める。位置のある最初の出力が位置を保つ。
   - モードは大きさと refresh で選ぶ(0.5 Hz 以内で最も近いもの。refresh を書かなければ最も速いもの)。そのモードがなければ WARN を出して PREFERRED にする。
   - コマンド行(`--connector`、`--tty-scale`、`--tty-hdr on`)は、そのセッションだけ勝ち、ファイルには書かない。後から来た head にも当てる。

5. **hotplug は、backend が事実を報告し、純粋な束ねが落ち着かせ、app が 1 つの経路で当てる。**
   - udev の drm の change(`backend::tty::udev::ConnectorWatch` の `ConnectorsChanged`)、activate、起床のたびに、app がコネクタを読み直して束ねに渡す(`TtyApp::scan_heads`)。backend は事実を報告するだけで、強制の probe はしない(決定 6)。udev を聞けなければ WARN を出し、head はそのまま。
   - 束ね `output::hotplug::Debouncer<K: Copy + Ord, F>` は純粋で、時刻は app が渡す。来る head と事実が変わる head は 2.5 秒、去る head は 5 秒で落ち着く(`Settle::DEFAULT`)。前と違う報告のたびに待ち直す。app が取ったとおりにまた報告された head は、保留が消える(揺れは何も動かさない)。電源を切った(DPMS)head の切断は、点くまで保留し、点いてから待つ。比べる事実から、今の CRTC は外す。
   - 落ち着いた変更(`HeadChange::{Added, Removed, Changed}`)は、セッションが有効で終了中でないときだけ当てる。pause の間は束ねの中で待ち、activate が読み直して当てる(その間 KMS はセッションのものでない。m2-plan 15.8)。
   - `Changed` のうち、前と同じモニタを見せるもの(`HeadFacts::shows_same_monitor`、`app/tty/outputs.rs:166`)は、去りも来もしない。出力と global は残り、INFO「the head's connector reports other facts of the same monitor」を出し、事実に合わせて構成し直すだけにする。望むモードがもう挙がっていないときだけ駆動し直す(波 8)。
     - 同じモニタとは、EDID の識別と HDR のシンクが同じで、物理の大きさが同じか、どちらかの読みが大きさを述べないこと。EDID の 0 は「述べない」とみなす(波 9。AV アンプの 0x0)。
     - 違えば INFO「head connected with another monitor」を出し、去って来たものとして作り直す。
   - 去った head は 1 つの経路で消す。来た head には、`outputs.toml` を読み直したもの(読めなければ WARN で前のまま)とコマンド行を当てる。どちらでも、つながっている head 全体を今の望みで並べ直す(去った所に隙間を残さず、来た所で重ならない)。窓は出力に付いて行く。
   - 窓の扱い(`app::output`)
     - 出力が去ると、どの出力にも届かない窓を Rust が最も近い出力へ動かし(`rehome_windows`)、元の場所 `home`(モニタの `HeadIdentity` と矩形)を記録して、ポリシーに `WindowChanged { reason: Rehomed }` を伝える。戻すのはポリシーである(FloatingPolicy は `home` から戻す。ADR-018)。
       - 注(2026-11-18、M7 の普段使いの直し 2(家)。出典 U: ユーザーの願い「全部隣に移動した上で、画面が戻ってきたらウィンドウも元の位置に戻るのがいちばんいい(macOSのように)」と答え Q1(U1、U2)、Q2「手で別の画面へ移したものは戻さない」。Q2 の規則は出典 A): `home` は画面に対する場所として覚える(`wm::Home`: 消えた画面の矩形、窓の矩形、大きさの状態、最大化や全画面や snap の戻り先)。窓の戻り先(restore)も窓と同じだけ動かし、行き先の出力の中に収める。`home` が消えるのは、窓がその画面の上に置かれた時(戻った)、置く前にいた出力と別の出力の上に置かれた時(手で別の画面へ移した。ドラッグは落とした所で決める)、窓が閉じた時だけで、隣での移動、snap、最大化とその解除、全画面、群の付け替え、kokeWM 自身の当て直しでは消えない。2 回目の抜きは最初の `home` を保つ。ポリシーに見せる `home.rect` は、画面がつながっていればその画面の今の frame の上の戻り先(最大化は使える領域、全画面は画面、普通の窓は画面の角からのずれを保って使える領域に収める。同じ frame と mode なら覚えた矩形のまま)、つながっていなければ覚えた矩形。wire は変えない。placeholder の serial の正規化はしない(ユーザーの 3 枚に同じ機種と serial の 2 枚はない)。
     - 出力がすべて消えたら、窓は動かさず、最後の出力の場所(`Outputs::place`)で待つ。次の出力が来たら、そこへ移す(`unpark_windows`)。
       - 注(2026-12-11、151 章の CP2 の段 GO。Codex の W9#2): TTY は来た出力を最初のフレームの間だけ段に置く(`State::stage_output`)。置き場は `Outputs::stage` が残し、最初のフレームが通った時の `Outputs::publish`(`State::publish_output`)が渡す。落ちた出力(`discard_staged_output`)は置き場に触れない。段に置いた出力の最初のフレームはデスクトップを何も描かない(CP2 の見直しの FGO-2)。`Outputs::place` は試験だけの読み手になった。
     - 点いていないだけの出力の窓は動かさない。
   - 5 秒の内に同じモニタで戻った切断(電源ボタンやアンプの入り切りの flap)は、出力も窓も動かさない。
   - head の `wl_output` の global は、その head の最初のフレームの後に作る。head が去ると global を無効にし、5 秒後に消す(`GLOBAL_LINGER`、`app/tty/hotplug.rs:46`)。去るのと競る bind が global を見つけられるようにするためである。
   - ID の対応(`OutputId` ↔ `HeadId` ↔ `HeadIdentity`)は、`app::outputs::Outputs` の 1 つの表だけが持つ。`OutputId` は使い回さない。L0 の部品は `K: Copy + Ord` で受け、app の ID を知らない。

6. **コネクタはまず probe せずに読む**(`backend::tty::card::ConnectorReading`。波 9)。
   - 全部のコネクタを読むところはどれもこれを通る: `card::connector_facts` と、M5a の構成の TEST の装置の写し(`device_test::read_snapshot` → `device_test::connector_state`。CP-M5a-3 の E3-1 で drm-rs の `get_connector` から移した。ADR-028 の X1 の追記)。
   - drm-ffi の GETCONNECTOR に mode 1 つ分の場所を渡して、カーネルが知っているとおりに読む。
   - `KmsDevice::open` の起動時の読み(`ConnectorScan::Startup`。セッションと `--tty-check` の両方)では、接続済みのコネクタをすべて 1 回ずつ probe する。起動時には比較するモニタの記録がなく、今の EDID と古い mode の一覧を組にして `KnownMonitors` に覚えさせると、以後の読みでも違いが分からないためである。DRM マスターの fd で probe した結果から接続状態も mode の一覧も取り、読みが失敗すればそのエラーを返す。
   - `connectors_now` の読み直し(`ConnectorScan::Rescan`)で probe するのは、mode を 1 つも挙げず、カーネルが切断と言わないコネクタだけである(別のモニタを見せる場合は下の B3-07)。起動時も状態が不明なコネクタは mode がないときだけ probe する。切断済みのコネクタはどちらでも probe しない。
   - これで ADR-016 の結果の「マスターの fd での GETCONNECTOR が、接続されていないポートを強制でプローブする」を閉じる。ioctl そのものは試験で走らない(`/dev/dri` に触らない)。読みの時間は、次の実機の実行で確かめる。

7. **DPMS**
   - 電源は `DesiredOutput.power` に持ち、`plan` の `power` の段を通す(`BackendControl::set_power`)。activate と起床の後も消えたまま。消したモニタは `OutputWishes` が覚え、ファイルには保存しない。
   - 求めるものは 3 つ。組み込みの DPMS と入力の求めは、出力ごとに最後の求めが勝ち、ループが反復の後にまとめて当てる(`app::power`)。kokectl はループのデータを直接呼ぶ(ADR-020 決定 9)。
     - 組み込みの idle の DPMS: `[power] dpms_timeout`(秒。既定 2700、0 で切)。`disable_on_fullscreen`(既定 true)は、点いた出力に fullscreen の窓が見える間、DPMS の見張りだけを止める(ext-idle-notify は止めない)。idle-inhibitor にも従う。どれかの出力が点いている間だけ数える(別の VT にいる間は数えない。CP-M2-4..7 の直し)。
     - 入力: `[power] wake_on_input`(既定 true)で、消えた出力を点ける。
     - `kokectl output NAME|* power on|off`。
   - TTY で切る(`app::tty::power`)
     - その head の時計を pause と同じに止める(保留のフリップは見張り続ける)。出力は点いていない、歩調をとらないものにする(代わりのタイマがクライアントに答える)。
     - 保留のフリップがなくなってから、`DrmPresenter::turn_off`(Smithay の `clear`。ブロックする ALLOW_MODESET の commit で CRTC を切り、保留と次のフレームを捨てる)。待っているフレームは見せてから切り、フリップを捨てない。
     - pause の間は印をつけるだけ(activate が CRTC を全部切り、消えた head はそのままにする)。色の切り替えが保持している head は切らない。
   - 点けるときは activate と同じに戻す: `reset_state` の後の modeset、全面のフレーム(`InvalidateReason::PowerOn`)、色の駆動の再開。
   - 消えている間に落ちたフレームの presentation は discarded にする(決定 13)。

8. **起床**(`app::wake`、`app::tty::wake`)
   - D-Bus を使わない。ループの反復の終わりごとに CLOCK_BOOTTIME − CLOCK_MONOTONIC を見て、100 ms 以上増えていれば起床とする(`WakeDetector`、`app/wake.rs:18-32`)。
   - 駆動している head ごとに、戻り道(`HeadWake`)を始める。
     1. 眠りをまたいで保留のフリップを 3 refresh 待つ(`FLIP_REFRESHES`)。来なければ `ScanoutChain::abandon_flip`(Smithay の `frame_submitted`)で捨てる。そのフレームを画面のものとし、presentation は discarded、歩調はフリップを済んだものとする(待っていた frame callback と fifo のバリアを離し、見張りは数えない)。待っていた色の切り替えや DPMS の切りは進む。捨てた時刻より前の時刻の vblank は、遅れて来たそのフリップの事象として無視する。
     2. 保留のフリップがなく、色の切り替えが保持していなければ、駆動し直す。望む色を link-status Good とともに書き(KMS がすでにそう示していれば commit しない。BAD のリンクは学習し直す。ADR-008 決定 1、3)、presenter を resume し(`reset_state` が CRTC の状態を読み直す。眠りが変えていれば次の commit は modeset)、描画状態を無効化して(`InvalidateReason::Woke`)全面を描く。
     3. 3 refresh 後に、KMS が示すものを読み返す(`KmsSession::head_state`)。link-status が BAD か、CRTC が消えているかモードが 0x0 なら、250 ms から倍にして 5 回まで駆動し直す(合わせて約 8 秒。モニタが deep sleep から起きる長さ)。
   - コネクタも読み直す(決定 5)。眠っている間に抜き差ししたモニタも、駆動するか手放す。
   - pause の間は何も駆動しない(activate がする)。フリップを捨てることは装置に触れないので、pause の間もする。電源を切った head は、点くのを待つ。終了中は、起床をログに出すだけにする。
   - フリップの見張り(1 秒で WARN、12 秒で終了コード 4。ADR-016 決定 5)は、起床から戻る途中の head か、前の見張りの後に機械が眠ったときは、WARN「flip pending for 1s」でなく INFO「flip pending across a suspend for 1s」を出す(`TtyWake::across_a_suspend`。`WakeDetector::sees_a_wake` は起床を取らずに見る。波 9)。`tty-run.sh` の要約は「flips late across a suspend: N」を数える。
   - 眠る前の lock は kokeWM の仕事にしない(任意で swayidle の `before-sleep`)。

9. **フレームの時計は koke-timing(L0)の純粋な状態機械である。**
   - どの時計も `FrameClock::handle(ClockEvent, now) -> ClockActions` で、描くか、クライアントの frame callback に答えるか、次のタイマ、フリップの遅れ(`FlipAlarm`)を返す。koke-timing は tracing を使わず `Diagnostic` を返し、app(`app::clock_log`)がログに書く。
   - `VblankClock`(TTY の head ごと。M1a の時計を試験ごと移した)
     - 保留のフリップは 1 つまで。保留の間と pause の間は描かない。保留のフリップを済ませる vblank が、待っていた frame callback に答え、残りのダメージを描く。
     - 保留のフリップが答えない callback(ダメージがない、変わらないフレーム、失敗した present)は、待ち始めて 1 refresh 後に答える。
     - 失敗した present は、ダメージがある間だけ、16 ms から倍にして 1 秒まで待って再試行する。pause と resume は失敗の数を忘れる。
     - フリップの見張りは pause の間も数える(`FlipLimits { late: 1 s, lost: 12 s }`、`app/tty.rs:158-159`)。resume は全面を描く(保留のフリップがあれば、その後)。
     - 色の切り替えの `Hold` の間は描かず、callback にはいつもどおり答える。
   - `HostFrameClock`(ネストの窓): 何かが変わり、ホストの frame callback を待っていないときだけ描く。configure にはすぐ答える。窓がホストのどの出力にもない間は commit を間引き、長く答えのない frame callback は済んだものとして数える。
   - `FallbackTimer`: どの出力の frame も答えないもの(どの出力にも見えない surface、出力のない surface、止まった出力の surface: 消えた、pause、去った)に、約 1 Hz(`FALLBACK_INTERVAL`)で答え、fifo と commit-timing のバリアを離す。描かない。これで TTY の pause の間も、クライアントは約 1 Hz で答えを受ける(M1a の「pause の間は何にも答えない」から変えた。m2-plan 15.4 の B1)。
   - `callback_due(last, visible, refresh, now)`: 主出力に見えている surface は refresh の半分に 1 回まで、見えなければ 995 ms に 1 回(`koke-timing/src/fallback.rs:88`)。

10. **surface の歩調は、主出力 1 つがとる**(`app::frame_callbacks`)。
    - 主出力は surface の `data_map` に置き(surface と一緒に消える)、app が決める。
      - 窓の surface(subsurface と popup)は窓の出力(`State::window_output`)。最も多く重なる出力で、ほかの出力がその 1.5 倍を超えて重なるまで替えない(`koke_geom::ScaleSelector`)。窓が見えていて、その出力に重なる間だけ歩調をとる。告げるスケールも同じ出力のもので、まだ見せていない窓には左上の角がある出力のスケールを、最初の configure の前に告げる(`State::output_of_window`、`app::preferred_scale`)。
      - カーソルとドラッグのアイコンはポインタの出力。lock の surface、layer の surface とその popup、IME の popup は、自分の出力。
      - fullscreen の窓は `set_fullscreen` で名指した出力を、最大化の窓は窓の出力を覆う。
    - 主出力の frame だけが答える。2 出力にかかる surface の callback が、両方の速さの和にならない。TTY は refresh の半分で間引き、ネストは間引かない(ホストの速さが分からない)。
    - 歩調をとるものが替わったら、待っているものを新しい方へ渡す。

11. **窓の surface が最後に enter する出力は、窓の出力にする**(`app::windows` の `enter_order`。波 9)。
    - 窓の各 surface は、重なる出力すべてに `wl_surface.enter` し、離れると `leave` する(map、unmap、移動、大きさの変化、隠す、最小化、出力の変化のたび)。隠した窓と最小化した窓は、どの出力にも入らない。
    - 窓の出力は、ほかの出力の後に enter させる。後から別の出力に入ったとき、または先に入っていた出力が窓の出力になったときは、窓の出力を leave して enter し直す。クライアント(mpv)が最後に enter した出力の refresh で歩調を見積もるためである。

12. **スケールは、移動の間も一歩ごとに選び直す**(m2-plan 3 の 17。2026-10-07 のユーザーの決定「動かしている間も切り替える」)。
    - 移動の一歩ごとに(grab の callback が窓を置いた後、Smithay のポインタの外の `finish_interactive` で)、重なりに従って enter と leave を出し、窓の出力を 1.5 倍のヒステリシスで選び直す。替われば、fractional scale と `preferred_buffer_scale` をすぐ送り、frame callback もその出力が答える。
    - 境目での行き来はヒステリシスが吸う。落としたときは、選んだ出力が替わっていなければ何も送らない。リサイズの間は、commit ごとに選び直す。
    - 出力の構成が変わったときにやること(設計書 §6.8。`State::outputs_changed`)は、layer の並べ直しと使える領域、窓が出力に付いて行くこと、enter / leave とスケールの送り直し、fullscreen と最大化の窓の覆い直し、lock、カーソルの画像の削減、全出力の描き直しである。出力の枠が変わった head は、新しいシーンと描画状態の無効化を受ける(ADR-011 の追記 M2)。

13. **presentation-time**(`app::presentation`)
    - 出力の再描画が、その出力が歩調をとる surface の feedback を取る。提出したフレームが見えたときに presented を送る。
      - TTY: フリップの vblank の時刻、seq、refresh、`Vsync | HwCompletion`(ハードウェアの時刻なら `HwClock` も)。
      - ネスト: ホストの feedback を写す(`ZeroCopy` を外す)。ホストが教えなければ、ホストへの commit の時刻で、refresh は不明、フラグなし。
    - 出力が去ったか消えて落ちたフレームの feedback は discarded。何も変えない再描画は、その出力が歩調をとる surface の feedback を discarded にする(隠れて見えなかった)。代わりのタイマが歩調をとるものも discarded。

14. **fifo と commit-timing**(`app::frame_callbacks`)
    - fifo のバリアは、それを置いた内容を掴んだ再描画の後の、主出力の最初の frame(TTY はフリップの vblank、ネストはホストの frame done)で離す。commit-timing の commit は、次のフリップ(1 refresh 後)が目標の時刻より前にならない frame で離す。代わりのタイマは、どちらもその tick で離す。
    - 離すたびに、そのクライアントの保留の commit を試し直す(`blocker_cleared`)。どの blocker の源も同じにする。再描画の中では何も離さない(描いているシーンが変わるため)。
    - 出力が消えている間も、FIFO のクライアントは代わりのタイマで進む。

15. **drm-syncobj**(詳しくは ADR-015 の追記 M2)
    - global(`wp_linux_drm_syncobj_manager_v1`)は、レンダラの render node を import の装置として開き、`supports_syncobj_eventfd` を通るときだけ出す。TTY でもネストでも同じ。
    - acquire point のある commit は、その点の eventfd を待つ blocker で止める。バッファの implicit fence は待たない。
    - release point は Smithay が `Buffer` の最後の clone で signal し、`app::in_flight` がその clone を GPU の完了まで持つ(ADR-015 決定 10)。

16. **M2 でやらないこと**: 装置全体の TEST(drm-rs で組むのは M5)、駆動しない出力の状態(m2-plan 3 の 21。s5-undriven はやめた)、VRR(Smithay の false のまま。ADR-008 決定 1)、直接スキャンアウトとカーソルプレーン(M5a)、wlr-output-management と output-power(M6)、`wl_output` のモードの一覧(今のモードだけを広告する)、デバイスロストからの復帰(2026-10-08 のユーザーの決定 2 で M3-0 の最初に作る)。

## 検討した代替案

- **Smithay の `DrmOutputManager` を使う**: 新しい CRTC が断られると、他の出力を 1 つの renderer で描き直す。kokeWM の renderer は 1 出力のシーンを借りるので、他の出力を違うシーンで描く。
- **wlroots や niri のように、全体で 1 回の TEST_ONLY をする**: Smithay に装置全体の TEST はない。drm-rs で atomic の要求を組むのは M5 の大きさになる。代わりに、head ごとに試して前の集合へ戻す。帯域の拒否が modeset で初めて出るのはこの代償で、そのときも戻す。
- **色の TEST_ONLY で 144 Hz の HDR を前もって断る**: i915 は bpc を下げて TEST を通しそうなので、断れない。規則で断る(決定 2)。
- **事実が変わったコネクタを、いつも去って来たものとして作り直す**(波 8 の前): VT の往復で 3 つの head を消して作り直し(`app.output_globals: count 3 -> 6`)、AV アンプの入り切りで窓が一瞬ほかのモニタへ移った。同じモニタは去りも来もしないことにした。
- **物理の大きさをいつも比べる**(波 9 の前): EDID が大きさを述べない読みで、同じモニタを別のモニタとみなした。
- **drm-rs の `get_connector` で読む**: mode のないコネクタを読むたびに probe し、約 0.7 秒ループを止めた。
- **起床を logind の `PrepareForSleep` で知る**: zbus を M2 に入れない(m2-plan 3 の 39)。時計の差は D-Bus なしで確かめられ、試験で偽の時計を渡せる。
- **起床で保留のフリップをすぐ捨てる、またはいつまでも待つ**: すぐ捨てると、遅れて来る事象が次のフレームを早く済ませうる(ADR-011 の追記 M1a 段階 4 の 3)。待ち続けると、来ない事象で head が止まり、12 秒で終了する。N = 3 refresh 待ってから捨て、捨てる前の時刻の事象を無視する。
- **surface を重なる出力すべての frame で答える**: 2 出力にかかる surface の callback が、両方の速さの和になる(m2-plan 4.5 が挙げた m1a-plan:4455 の問題)。
- **窓が動いた順に enter させる**(波 9 の前): mpv が歩調と違う出力の refresh を表示の速さにし、2.4 倍速か 0.5 倍速になった。
- **スケールを落としたときだけ選ぶ**(2026-10-07 の前): 引いている間ぼやける。ユーザーの決定で、動かしている間も切り替える。
- **koke-timing に tracing を許す**: L0 を純粋に保つため、診断の事象を返すことにした(m2-plan 13 章の F13)。
- **最初の `outputs.toml` を kanshi の位置とモード、WF のスケールから作る**(m2-plan 3 の 23): 動いている既定から書くことにした(ADR-020 決定 8)。手で作る下書きは U4 の準備で別に作った。

## 結果

- 良い点
  - 出力のどの変更も 1 つの経路と 1 つの純粋な `plan` を通る。スケールだけ、位置だけの変更は KMS に触れない(L3 の `a_hundred_scale_changes_never_touch_kms_and_leave_the_census_as_it_was`)。
  - S6a(2026-10-07、m2-plan 15.10): s6-vt は 12 回とも `census after resume changes=[]` で、modeset は 1 + resume。s6-suspend は起床 10 回で head が 30 / 30 戻り、捨てたフリップは 0。s6-dpms は 40 回の切りと入れ。s6-scale は出力の変更 27 回。s6-hotplug ではケーブルを抜いた 1 回で窓が移って戻り、電源ボタンでは動かなかった。
  - 偽物の上で各 100 回(L3): VT の往復、DPMS、起床、抜去、スケールの変更で、台帳が基準線に戻る(ADR-005 の追記 M2)。束ね、`plan`、`resolve`、`WakeDetector`、`HeadWake`、時計は L0 の表で試す。
- 悪い点・影響
  - 起動のたびに、3 枚が modeset で数秒暗くなる(全出力を切って開き、1 つずつ点けるため。ADR-016 の追記 M2)。
  - 帯域や PLL の拒否は modeset で初めて出る。そのときは点けた head を消して前の駆動に戻すので、もう一度暗くなる。
  - DPMS の切り(Smithay の `clear`)と、色の commit はブロックする。メインスレッドが止まる(ADR-008 決定 3 と同じ例外)。
  - 実機でまだ確かめていないもの(m2-plan 15.10 の「U4 か短い再実行で確かめること」): 読みの時間が約 1 ms になること、AV アンプの入り切りで窓が動かないこと、その後に HDMI の絵が自分で戻るか(同じモニタの flap では modeset し直さない)、起床ごとの INFO。
  - 窓の出力の leave と enter が、境目を越えるときと窓の出力が替わるときに 1 組ずつ増える。Qt は最も古く enter した出力を窓の画面にするので、境目にかかる Qt 5 のアプリは、少ない側の整数のスケールを使うことがある。
  - 移動の一歩ごとの費用(commit 1 つほど)は、1000 Hz のマウスで測っていない。
  - DP-2(144 Hz)の 60 fps の動画は、2 と 3 の refresh を交互に見せる揺れが残る(VRR は M5a)。
  - デバイスロストでは、セッションが終わる(終了コード 1)。
- この ADR の範囲外
  - 色の状態機械とブロックする commit(ADR-008)、ダメージ履歴と無効化(ADR-011)、座標と丸め(ADR-012)、外部 dmabuf の同期(ADR-015)、TTY の seat と装置(ADR-016)、`outputs.toml` のファイルと kokectl(ADR-020)、窓を戻す方針(ADR-018)。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B3-07 を直しの波 1 で直し、決定 6(と、決定 5 の「強制の probe はしない(決定 6)」)に例外を 1 つ足す。決定 8 の守りの範囲の注も書く。B7-02、B7-03、B7-06 を直しの波 2 で直し、決定 4、決定 7、決定 3 の範囲をはっきりさせる(B7-04 と B7-05 の `outputs.toml` の書き方は ADR-020 の追記)。決定は変えない。この ADR はマージのときに確定する。

1. **別のモニタを見せるコネクタは、その 1 つだけを probe して読み直す**(決定 6 の例外。B3-07)。
   - カーネルがコネクタの mode の一覧を作り直すのは `fill_modes` の中だけで、それは DRM のマスターの count_modes 0 の GETCONNECTOR、カーネルの client、sysfs の status の書き込みでしか走らない(linux-6.17.9 の `drm_connector.c:3358-3366`、`drm_probe_helper.c`)。i915 の hot-plug の検出は、状態、EDID、大きさを新しくするが、mode の一覧には触れない。決定 6 の「カーネルの hotplug の検出が、状態、EDID、大きさを保つ」は正しいが、mode の一覧は保たない。そのため、同じポートに別のモニタを挿すと、新しいモニタの識別と前のモニタの mode の一覧の組になり、`head_surface` が前の一覧の mode で modeset しえた(新しいモニタは KMS に断られて消えたままか、受けない mode で点く)。
   - hotplug、activate、起床の読み(決定 5)は今までどおり probe なしで読む。その後、つながっていて、前に見せたモニタと違うモニタを見せるコネクタ(`HeadFacts::shows_same_monitor` が偽)か、まだモニタを見せたことのないコネクタだけを、セッションが DRM のマスターの間に probe して読み直す(`KnownMonitors::refreshed`、`KmsDevice::probed_connector`)。probe は DDC か AUX の読みでループを止めうるが、そのコネクタ 1 つだけに限る。
   - コネクタごとに、最後につながっていたときのモニタを覚え、抜いている間も持つ。覚えるのはマスターの間の読みだけ。別の VT にいる間の probe はカーネルが読むだけに降格するので、その読みで覚えると、activate の後に古い一覧が残る。同じモニタが戻ったとき(大きさを述べない AV アンプの揺れを含む)は probe しない。
   - 切断されたコネクタは今までどおり probe しない。決定 6 が閉じた S6a の約 0.7 秒の止まりは戻らない。hotplug のたびに全部のコネクタを probe する Codex の案は、この止まりを戻すのでとらなかった。
   - 残るもの: 識別、HDR のシンク、大きさが同じまま mode の一覧だけが変わる場合(モニタの OSD で EDID の版を切り替えるなど)は probe しない。起動のときの force-probe もしない(要るなら S7a で時間を測ってから)。実機では、S7a の任意の分で DP-4 のポートに別のモニタを挿して確かめる(m3-plan 7.1)。
2. **注: 決定 8 の起床の守りの範囲**(B3-06、B7-01。直しは M3-0 の Z2)。
   - 決定 8 の 1 の「捨てた時刻より前の時刻の vblank は、遅れて来たそのフリップの事象として無視する」が防ぐのは、捨てた時刻より前の印の事象だけである。捨てた後に済んだフリップ(GPU が止まった異常な系で、起床の後 3 refresh を超えてから済む)の事象は、捨てた時刻より後の印を持ち、次のフレームを片付けうる。ADR-011 の追記 M2 の 3 の「スキャンアウト中のバッファの再利用を防ぐ」も、同じ範囲で読む。
   - S6a の起床 10 回で、捨てたフリップは 0 回。Z2 で、事象をその commit より前の印で照らす規則(`queued_at`)を入れる(m3-plan 5 章)。
   - 比べるのは CLOCK_MONOTONIC の印だけ。realtime の印と印のない事象は、捨てた時刻と比べずに次のフレームを済ませる(B7-01。B3-06 の重複)。カーネルは Linux 4.15 から realtime の印を出さず、Smithay は印のない PageFlip を作らないので、今の kokeWM には届かない。Z2 の規則で realtime の印も単調時計に直す。
3. **実行中の変更と電源は、シリアルのあるモニタについて行く**(決定 4 の優先順の「実行中の変更」と、決定 7 の「消したモニタは `OutputWishes` が覚え」に足す。B7-02。波 2)。
   - 前は、実行中の変更(kokectl の `output … scale` など)と DPMS の電源のキーが、コネクタを含む識別(`HeadIdentity`)の完全一致だったので、動いている間にモニタを別のコネクタへ挿し替えると消えた(profile は make、model、serial で当たるのでついて行き、層が食い違った)。
   - 今は、シリアルのあるモニタが別のコネクタへ移ると、その実行中の変更と電源が新しい識別へ移る(`OutputWishes::followed`。TTY の hotplug が、つながった head が変わるたびに呼ぶ)。ついて行くのは前の head が去ってから。同じ make、model、serial を見せる head がほかにつながっている間(双子、または電源を切って切断を保留している古い head。決定 5)はついて行かない。双子の片方が去ると、その変更は、自分の変更を持たないもう片方へ移る(移ったときと同じ)。シリアルのないモニタと、セッションの変更(コマンド行、KMS が変えられなかった色の `kept_color`)は、コネクタごとのまま。
   - 残る振る舞い(ユーザーの決定、2026-10-08。B7-UD1 の (b) で記録だけ): 電源を切ったシリアルのあるモニタを、動いている間に別のコネクタへ挿し替えると、新しいコネクタでは点く。古い head の切断は点くまで保留され(決定 5)、同じモニタが 2 つつながっているように見えるため。挿し替えが速いと、新しい head が来てから古い head が去るまで(約 2.5 秒)は profile の値で動く。消すかは M3 の計画のときの候補(m3-plan 11 章)。
   - 試験: `app::profiles::wishes::tests` の `a_monitor_moved_to_another_connector_keeps_its_runtime_changes_and_power`、`a_monitor_is_followed_only_once_its_old_connector_went`、`a_monitor_is_followed_when_another_took_its_old_connector`、`twins_with_one_serial_keep_their_changes_apart`、`a_monitor_without_a_serial_and_the_sessions_changes_stay_with_their_connector`、GPU の L2 の `app::tty::gpu_tests::hotplug::a_monitor_moved_to_another_connector_keeps_its_runtime_scale`。
4. **フリップの後の DPMS の切りを KMS が断れば、head は点いたまま**(決定 7 の「TTY で切る」と、決定 2 の「電源が断られたら、その head は前のまま」に足す。B7-03。波 2)。
   - フリップを待つ間に切ると、そのフリップの vblank の後で `turn_off`(Smithay の `clear`)をする(決定 7)。前は、そこで KMS が断っても head を Off のままにした(CRTC は前のフレームを見せたまま、時計は止まり、出力は点いていない扱い)。
   - 今は、断られたら head を点け直し(CRTC はまだそのフレームを見せている)、切りの望みを外す(`unwish_power_off`。すぐ断られたときの `unwish_refused` と同じで、後の変更が切りを求め直さない)。決定 2 の「断られたら前のまま」と同じ。マスターを失った装置と pause の装置(`NotMaster`、`Inactive`)は、前のとおり activation に任せる(activation が CRTC を全部切り、消えた head はそのまま)。電源の食い違いをプロトコルのクライアントに見せる所は M6 まで持たない。
   - 試験(GPU。偽物に `FakeScanout::fail_next_turn_off` を足した): `app::tty::gpu_tests::power` の `a_head_whose_crtc_kms_refuses_to_turn_off_at_its_flip_stays_on`、`a_head_that_loses_master_while_turning_off_stays_off`。
5. **帯域の拒否の試験は、mode と点いた CRTC を見る**(決定 3 の「帯域や PLL の拒否は最初のフレームの modeset で初めて出うる」の試験。B7-06。波 2)。
   - 前の試験の拒否の口(`FakeKms::refuse_chains`、単体試験の `Holder.refused_frames`)は、コネクタと修飾子だけで決まり、mode もほかに点いている CRTC も見なかったので、`roll_back` の 2 つの枝(断られた head 自身が前の駆動に戻って `Refused` で終わる、断りの前に点いた head を消し直す)がどの試験でも通らなかった。
   - 単体試験の `Holder::adopt` に、装置の head が分け合う帯域(点いた head の mode の幅 × 高さ × refresh の和)の上限を足し、2 つの枝を試した。製品のコードは変えていない。試験: `app::tty::outputs::tests` の `a_head_refused_for_the_bandwidth_is_driven_again_as_it_was`、`a_head_turned_on_before_the_refusal_is_turned_off_again`(仕分けの 2 つの変異はどちらもこれで落ちる)。

## 追記: M2 の完了の照合(2026-10-08)

マージの前に、決定 1–16 と上の Codex の見直しの追記を、`m2` の 96b6baf(直しの波 3 の後)のコードと照らした。決定とコードの食い違いはない。決定は変えない。

1. **行番号**: 1b4fe94 から動いた 5 つを、その場で 96b6baf の行に直した: `assign_crtcs`(`app/tty/outputs.rs:583`)、`resolve`(`app/profiles.rs:305`)、`HeadFacts::shows_same_monitor`(`app/tty/outputs.rs:166`)、`GLOBAL_LINGER`(`app/tty/hotplug.rs:46`)、`ConnectorReading`(`backend/tty/card.rs:86-179`。doc から impl の終わりまで)。ほかの行番号(`app/output_config.rs:74`、`output/configure.rs:194`、`app/wake.rs:18-32`、`app/tty.rs:158-159`、`koke-timing/src/fallback.rs:88`)は 96b6baf でも同じ。背景の `SU/` の行番号は Smithay 928d4a9 のもの(`third_party/smithay` の patch は DRM のファイルに触れていない)。
2. **決定 6 の drm-ffi**: 波 2 から、drm-ffi は `third_party/drm-ffi` の写し(0.9.1 に B3-01 と B3-02 の patch。ADR-002 と ADR-007 の追記)。`ConnectorReading::read` が GETCONNECTOR に mode 1 つ分の場所を渡し、`wants_probe` のときだけ probe し直す読み方は変わらない。B3-01 はセッションの始めのコネクタの読みに触れる直しなので、マージの前に短い TTY のセッションで確かめた(2026-10-08、96b6baf の session のビルド。`docs/research/evidence/m2-premerge/`、m2-codex-review.md の 14 章の 4): s5a-check(終了コード 0)で、写した drm-ffi の `get_connector` の読みで 3 枚のモニタとも名前と EDID の識別が出て、`outputs.toml` のプロファイルに当たった。s6-vt-auto(終了コード 0)の VT の往復 10 回でも、kokeWM の側は止まって戻り、`census after resume changes=[]` が 10 回(止まっている間は probe しないコネクタの読みだけで、KMS を書いていない)。ただし往復の先は、`tty-run.sh` がデスクトップの VT を取り違えたので Wayfire でなくテキストの VT2 だった。同じ s6-vt-auto の間に Wayfire の側の atomic commit がすべて断られた件は、原因が分かり、kokeWM の回帰ではない: Wayfire の wlroots 0.20.2 が VT の pause をまたいで古い CRTC の割り当てを持ち越し(upstream の 0f255b46 からの回帰)、テキストの VT の fbcon が割り当てを変えていた。kokeWM は起動で読んだコネクタの今の CRTC を保っただけ(証拠の README の「Wayfire への引き継ぎ」、m2-codex-review.md の 14 章の 4。`tty-run.sh` のデスクトップの VT の選び方と `desktop.log` の直しはマージの前に入れた。割り当ての門は M3-0 の Z12)。
3. **結果の「実機でまだ確かめていないもの」は、U4 の後もそのまま**: U4 の 1 回目(8e15791)は、DP-2 の短い切れ 3 回を出力を残して吸い、5 秒を越えた 2 回は出力を外して戻した(`docs/research/evidence/m2-u4/`)。AV アンプの入り切りで窓が動かないこと、その後の HDMI の絵、読みの時間、起床ごとの INFO は記録にない(m2-plan 15.13 の完了条件 3)。
4. **Codex の見直しの追記の 1–5 の照合**: 別のモニタを見せるコネクタだけの probe(`KnownMonitors::refreshed`、`HeadFacts::wants_probe_after`、`KmsDevice::probed_connector`)、実行中の変更と電源がシリアルのあるモニタについて行くこと(`OutputWishes::followed` を `app::tty::hotplug` が呼ぶ)、フリップの後の切りの断り(`unwish_power_off`)、帯域の拒否の試験(単体試験の `Holder`)は、書いたとおり。追記の 2 の守りの範囲(Z2 の前)も 96b6baf で変わらない。挙げた試験はすべてある。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

1. **Codex の見直しの追記の 1 は、追記として受け入れた**(案は git の外の `target/premerge/adr-status-proposal.md` の A10。2026-10-09、「全部すすめで」): 決定 6(probe しない)の例外(別のモニタを見せるコネクタだけを 1 つ probe して読み直す)は、新しい ADR にせず、この ADR の追記として承認した。

## 追記: M3 の R2(2026-10-10)

headless のバックエンド(ADR-013 の追記 M3 の R2)は、TTY の head と同じ決定に従う。決定は変えず、決定 13 の場合分けに 1 つ足す。

1. 決定 9: 出力ごとの `VblankClock`。フリップは、合成の vblank でフレームが見えたこと(`ClockEvent::FrameDone`)。
2. 決定 13: headless の presented は、フリップした合成の vblank の格子の時刻、seq(格子の番号)、出力の refresh、`Vsync` だけ(タイマの時刻なので `HwClock` も `HwCompletion` もない。`Shown::synthetic_vblank`)。
3. 決定 14: fifo のバリアは TTY と同じく、その出力のフリップで離す。
## 追記: M3 の Z5b(2026-10-10)

ADR-006 の決定 2、3 と追記 M3 の Z5b。決定 9 の形を改める: `ClockActions` の描画は `render: Option<MonoTime>`(`Some(t)` は今描き、そのフレームは t に見える見込み。目標の提示時刻)で、`ClockEvent` に `Shown { at, refresh }`(この出力のフレームが見えた時刻。どの時計にも描くきっかけでも答えるきっかけでもない)を足した。TTY は提示部が認めたフリップごとに vblank の時刻で、headless(追記 M3 の R2)は合成の vblank の格子の時刻で(2026-10-10 の統合から)、`Shown` を `FrameDone` の直前に渡す。いつ描き、いつ callback に答えるか(決定 9、10)は変えない。

## 追記: M3 の R3(2026-10-10)— 眠る前の出力

決定 8 の起床の道に、logind の知らせで眠る前に出力を片付ける道を足した(m3-plan 3 の 41、5 章の R3。ADR-024 決定 12)。決定 8 の「D-Bus を使わない」起床の見張りは、logind が何も言わないときの戻り道として残る。

1. **眠る前**: koke-dbus が logind の `PrepareForSleep(true)` を知らせると、`app::sleep` が電源の入った出力をすべて切るよう頼み(決定 7 の DPMS の道。`DesiredOutput.power` も切ったものになる)、logind の delay inhibitor を持つ。TTY は保留のフリップのある head を `TurningOff` にして、その vblank で CRTC を切る。ループの反復の終わりに TTY は「片付いた」(`TtyApp::flips_settled`: `TurningOff` の head がなく、点いた head に保留のフリップがない)を `Runtime::settle_sleep` に伝え、片付けば inhibitor を手放す。片付かなければ 2 秒(`SETTLE_LIMIT`)で手放す(WARN)。眠りをまたぐ保留のフリップがなくなり、決定 8 の 1 の捨てる道と B3-UD5 の残る穴(m3-plan 5 章の Z5 の行)はふつう通らない。
2. **起床**: `PrepareForSleep(false)` で、眠る前に切った出力だけを点けるよう頼む(前から DPMS で切れていたものは切れたまま)。点けるのは決定 7 の道(presenter の resume、modeset で全面)。決定 8 の起床の見張りは、切れた head を電源の入るまで触らない(決定 8 のとおり)。どちらが先でもよい。
3. **知らせから起床まで、ユーザーの入力は出力を点けない**(`State::sleep_holds_input`。`app::power` の `wake_outputs` が見る。レビューで足した)。眠りを頼んだキーを離すこと、蓋を閉じるときに掌がタッチパッドに触れることは、機械が落ちる途中に届き、`wake_on_input` のままでは切った出力を点け直して modeset を眠りの手前に置く。logind が起床を言わないとき(logind が眠りの間に去った)のために、押さえは知らせから `INPUT_HOLD`(10 秒)まで。monotonic の時計は眠りの間止まるので、起きている間の時間だけを数える。
4. ネストと headless はいつも片付いたと伝える(保留のフリップを眠りの外に持たない)。既定では logind を見ない(`[power] logind`。ADR-020 の追記 M3 の R4 の 5)。
5. 試験: L2(`KC/app/sleep/tests.rs`: 2 つの出力が切られて起床で点く、前から切れていた出力は切れたまま、期限は自分の知らせの delay だけを放す、inhibitor のない眠りでも出力を切る、知らせから起床までの入力は出力を点けない、その押さえは `INPUT_HOLD` で終わる)と、Sandbox の system bus の偽の logind との統合(`KC/app/portal/tests.rs` の `logind_waits_for_the_outputs_on_a_private_system_bus`)。TTY の `flips_settled` の実機の確かめは S7 の任意の s7-suspend(m3-plan 7.2)。

## 追記: M3 の C3(2026-10-10)— キャプチャ中の窓の歩調

決定 9、10 の歩調の持ち手に、キャプチャの時計を足した(ADR-010 決定 6 と追記 M3 の C3 の 5。m3-plan 3 の 12)。決定は変えない。

1. **持ち手の順**: surface は、主の出力に見え、その出力のフレームが来る間は出力が、そうでなく窓がキャプチャ中(その toplevel の image-copy のセッションがある)なら窓ごとのキャプチャの時計が、どちらでもなければ代わりのタイマが歩調をとる(`app::frame_callbacks` の `Pacer::{Output, Capture(WindowId), Fallback}`)。窓の surface の木(popup を含む)の `Pacing` は `captured`(窓)を持ち、`pace_window` がセッションの始めと終わり、窓の表示と移動のたびに置き直す。
2. **キャプチャの時計**: 窓ごとの `FallbackTimer::new(interval)`。interval は窓の出力の refresh(なければ 60 Hz)。刻みは、answer の間隔の規則(`callback_due`)を出力と同じく interval の半分にし、時刻つきの commit を次の刻み(interval 後)まで離し、出力に見えていないので代わりのタイマと同じく、まだ latch していない fifo のバリアも離して presentation の feedback を discarded にする。`frame_callbacks_deadline` は代わりのタイマとキャプチャの時計の早い方で、`frame_callbacks_due` が期限の来た時計を刻む。キャプチャが終われば時計を捨て(`retain_capture_clocks`)、surface は代わりのタイマ(約 1 Hz)に戻る。 注(2026-12-04、W8 の組 G の G1c-fc-c-2。judgment-log 145.9 の J-12007): 時計を捨てるか、interval が変わって作り直すと、その時計を待っていて何かを求める surface を今の pacer(代わりのタイマか新しい時計)へすぐ渡す(`pace_window` が時計の消えと作り直しを覚え、その pacer を起こす)。前は `repace` が前と後を同じに見て、待ちがどの時計にも渡らず、隠れたキャプチャ中の窓の frame callback がキャプチャの止まりで止まった。
3. 試験: L2 の `KC/app/capture/tests.rs` の `a_captured_hidden_window_is_answered_at_the_captures_interval`(1 秒に 59 回以上、止めた後の 1 秒は 1 回以下)と `a_captured_shown_window_is_paced_by_its_output`、e2e `headless::headless_capture_toplevel`(最小化した窓が毎秒 55 回以上 commit する)。

## 追記: M5a の波 4 の X2(2026-10-16)— 何かを消す前の装置全体の TEST(決定 3 を改める)

m5a-plan 3 の 21 と 22、4.8、5 章の X2。ADR-028 決定 18、19 と追記「M5a の波 3 の X1」の上に、TTY の出力の構成の調停を結んだ。決定 3 の「装置全体の TEST はしない」を改める。ほかの決定は変えない。判断は judgment-log 36 章の X2(J-2148 から)。

1. **TEST を先に**(`TtyConfiguration::arbitrate`、`app::tty::arbitration`): `BackendControl::configure_outputs` の `Apply` は、KMS の段を静的に確かめ(今の `test`)、変わるものがなければ何もせず、そうでなければ構成を準備して(点ける head ごとに、その adopt が書く始まりの色と深さと VRR(`DrivenHeads::start_of`)で、最初の swapchain のバッファ、FB、MODE_ID と HDR の metadata の blob)、終わりの状態を装置全体で 1 回 TEST_ONLY | ALLOW_MODESET で試し、通ったら準備したバッファで今の順(消してから 1 つずつ点ける)で当てる。修飾子の求め直しは TEST の断りで点ける head を全部一緒に次の段で準備し直す形(X1 の `prepare_tested`)。`ConfigureMode::Test` は今のまま KMS に触れない静的な確かめ。番は `KmsOrder::configure_now`(同期の求め手。番が取れない非 active の間は TEST せず、今の head ごとの道が `Inactive` で答える)。
2. **断りへの答えは求め手で分ける**(`OnRefusedTest`): 実行中の変更(kokectl の `output NAME …`、`outputs.toml` の再読込。M6 の wlr-output-management も)は `ConfigureError::TestRefused { reason }`(head を名指さない。何も消さず、modeset は 0、望みも見せているものも前のまま。kokectl には `refused`)。起動、hotplug(去った head の消しを含む)、activate は `HeadByHead` の包み(`app::tty::arbitration::HeadByHead`)で構成し、WARN「KMS refused the configuration's TEST; driving the heads one at a time」の後、今の head ごとの道(決定 3 の本文: 各 chain の TEST、最初のフレームの modeset、断られたら暗黙の修飾子で 1 回、だめなら前の集合へ)。断られた head は名指され、起動の繰り返し(`configure_wanted`)がその head を消して残りをもう一度(今度は TEST を通して)点ける。画面が全部消えるよりよい(3 の 22)。
3. **当ての途中の失敗**: 準備したバッファの chain(Smithay の TEST)か最初のフレームを KMS が断ったら、今の戻しで前の集合へ(`ApplyError::Failed { head, stage }`)。実行中の変更には `ConfigureError::Refused { head, reason: "<stage>: …" }`、起動などでは WARN「KMS refused a head of the TESTed configuration; driving the heads one at a time」の後に head ごとの道(head 自身の chain なら点きうる)。戻せない head は今のまま `RollbackFailed { off }`。戻しの間は前の見せ方で点け、戻しが終われば(`ChainHolder::rolled_back`)また望みで点ける。
4. **TEST できないとき**(装置が非 active、終わりの状態を組めない・読めない、バッファを準備できない、当ての前に世代が進んだ): 断りでなく、今の head ごとの道で当てる(INFO、組めない・読めない・準備できないときは WARN「the configuration is not TESTed; driving the heads one at a time」)。M5a より前と同じ答えになる。ただし一度 TEST が断られた後に、次のバッファを準備できない、または次の TEST が断り以外で失敗したときは、最後の断りが答えのまま(WARN「cannot prepare or TEST an alternative after KMS refused the configuration」。実行中の変更には `TestRefused`、起動などでは断りの WARN と head ごとの道。cp-m5a-4 の G2-1)。
5. **`kokectl output test [NAME=SETTING[,SETTING…] …]`**(`TtyApp::test_outputs`。ADR-020 の追記「M5a の波 4 の X2」): 今の望みに変更(`off`、`on`、`hdr`、`sdr`、`WxH[@HZ]`)を足した構成を、変更が当てるとおり(KMS に断られて消えたままの head は消したまま、`refused_kept_off`)に、規則で確かめ(規則の断りは TEST の前)、有効な head を全部その mode で点け直す終わりの状態として TEST するだけで当てない(準備はすぐ落とし、番は `configured(false)`)。答えは点ける出力ごとの mode、HDR、最初のバッファの fourcc と修飾子。変更の色の段(`plan` の color)が HDR を求める head で、その sink が HDR を出せなければ、変更の色の段の断りと同じく、何も準備せず TEST もせずに断る(`DrivenHeads::try_start_of`。答えは `NAME's HDR: …`。ほかの head の始まりは今の `start_of` のとおり、HDR を出せなければ SDR。cp-m5a-4 の G2-2)。望みと見えは、変更と同じく HDR の駆動が見せる色から始める(戻した HDR の切り替えや activate の SDR 落ちの head は SDR。状態は変えない `TtyApp::colors_as_driven` で、変更の `follow_driven_colors` と同じ値。2026-10-16、M5a の R の作業者 M5M、cp-m5a-4 の G2-3)。
6. **保証の程度**(3 の 22): 「TEST の時点で同じ終わりの状態が受け入れられた」。TEST は資源の予約でなく、各 head の chain の TEST と modeset も残るので、当ての途中の失敗は 3 のとおり残る。
7. 試験: L2 `app/tty/outputs/configuration/tests.rs`(断られた構成は答えで modeset 0、通った構成は TEST の後に今の順、起動の断りは WARN と head ごとで点けられる head が点く、TEST できないときは head ごと、変わらない段は TEST しない、TEST だけの構成、当ての途中の断り)、L3 `app/tty/gpu_tests/arbitration.rs`(起動、kokectl の変更、`output test`、断られて消えたままの head を点けない `output test`、HDR を出せない head の `output test` の断りと出せる head の 10 ビットの TEST、停止中の `output test`)と L2 の断りの後に準備できない構成(断りのまま)、IPC の `output_test_answers_what_the_backends_test_says`、kokectl の構文と表示。

## 追記: M8 の普段使いの P4(2026-11-28)— damage を変えうる出力へ

主のスレッドの CPU の直しの P4(judgment-log 146.5、J-11862–J-11885)。決定 9(出力ごとの純粋な時計)と決定 10(surface の歩調は主出力 1 つ)はそのまま。

1. **damage は出力ごと**(`app::redraw`): 要求は回の damage(`iteration_damage()`: どこに頼んだかに関わらず)と、全部の出力に頼む damage と、出力ごとに頼む damage を持つ。出力が頼まれたものは `RedrawRequests::damage_of(id)`。TTY と headless が出力に配るものは `RedrawRequests::hand_out` が 1 か所で決め、ネストは自分の出力の `damage_of` を読む(146.6 で直した: 前は「3 つのバックエンド」と書いていた)。
2. **休む窓の commit**(`app::damage_route`): 窓が休む(fx が静かな opacity のほか何も持たない、キャプチャの源でない、ゴーストで閉じていない)とき、その commit は、画面か queue のフレームがその窓を持つ出力(`app::drawn_roots`)、今それを描く出力、その surface の歩調の出力、画面をまだ知らない出力に頼む。画面を知らないのは: 最初のフレームを見せる前の出力、見せなかったフレームの後、フレームを落とした後、記しのないフレームが見えたと知らされた後。
3. **パネルの子と popup、lock の surface**: その出力に頼む。パネル自身の commit は層の変化として全部の出力に頼む(この段では)。
4. **親を失った subsurface**: `wl_subsurface` が待つもののない時に壊されると Smithay は何も当てず、damage が記されない。要求を取るたびにそれを見つけ、全部の出力に 1 回頼む。注(2026-11-28、judgment-log 146.6 の J-11887): 役を作り直した subsurface(同じ親か別の親)も、Smithay は前の親の木からすぐ外す。同じ回のうちの作り直しなら次に見る時には親があり、親を失ったと数えられない。表にある subsurface の役を作り直した時(同じ回でも、前に孤児として数えた後でも)は、作り直しの時(`new_subsurface`)に全部の出力に 1 回頼む(146.6 の J-11904 で文を直した: 前は「同じ回のうちに」の作り直しだけと読めた)。作り直した子の歩調と、その窓の bbox は、新しい窓の次の歩調か commit まで前のまま(前から。judgment-log 付録 A の 146 の項の (11))。 注(2026-12-04、W8 の組 G の W7C-R2-2、-6、-7。judgment-log 145.9 の J-12008–J-12010): 同期の subsurface として作り直した子は、自分の commit で pacer を選ぶ前に木の根の歩調の記録を写す(`pace_synchronized_commit`。歩調は「次の歩調か commit まで前のまま」でなくなった。bbox の分はそのまま)。予算の先の子の親の失いは、毎秒の保守の全部の歩きも見つける(遅れは約 1 秒まで)。親の `wl_surface` の破棄は自分で全部の出力に頼むので、その直下の子は親を失ったと数え直さない(`FrameCallbacks::parent_destroyed`)。 注(2026-12-11、Codex の見直しの直しの波(chapter 151)の CP2 の段 C。W8-R1#8): この写しは、当たった commit を記す前にも毎回する(`redraw_committed` の頭。pacer に何かを問う commit だけの門の外)。前は記す方が先で、同期の子に戻った孤児の最初の commit は fallback の歩調のまま出力に記されず、frames の `client_fence_wait` が消えた。
5. **全部の出力のまま**: カーソル、窓の場面の変化、動いた描きもの(キャプチャのフレームの頼みも)、消えた surface、scanout の印、作り直し、デバッグの場面、デコレーションの revision、モードの間の commit、根の分からない commit。
6. **時計の事象と VRR は回のもの**: 頼まれた head の時計に渡す事象(`CursorMoved` か `Damage`)と、VRR の内容の速さの知らせと `pace_vrr` は、回の全部の damage から(どの出力にも頼まない commit も)。頼まれない head の時計には `Damage` を渡さない。

## 参照

- [M2 実装計画](../design/m2-plan.md)(1.2、1.3、1.4、3 の 17、3 の 20–27、3 の 32–34、4.4、4.5、4.10、段階 2 の B1、B4、O1、O2a、段階 5 の O2b、O4–O7、列 F の F2–F4、15.2、15.4–15.6、15.8–15.10)
- [設計書 §3.2、§3.4、§6.8、§6.9](../design/architecture-proposal.md)
- [docs/research/evidence/m2-s5/](../research/evidence/m2-s5/)(S5a、S5)、[docs/research/evidence/m2-s6/](../research/evidence/m2-s6/)(S6a、S6b)
- コード(kokewm-core の `src/`): `output/configure.rs`、`output/hotplug.rs`、`output/drm.rs`(`turn_off`、`abandon_flip`)、`output/drm/kms.rs`、`app/outputs.rs`、`app/output.rs`、`app/output_config.rs`、`app/output_change.rs`、`app/profiles.rs`、`app/profiles/wishes.rs`、`app/power.rs`、`app/wake.rs`、`app/frame_callbacks.rs`、`app/presentation.rs`、`app/explicit_sync.rs`、`app/windows.rs`、`app/windows/enter_order.rs`、`app/tty/outputs.rs`、`app/tty/heads.rs`、`app/tty/hotplug.rs`、`app/tty/changes.rs`、`app/tty/power.rs`、`app/tty/wake.rs`、`app/tty/start.rs`、`backend/tty/card.rs`、`backend/tty/edid.rs`、`backend/tty/udev.rs`
- コード(crate): `crates/koke-timing/`(`clock.rs`、`vblank.rs`、`host.rs`、`fallback.rs`)、`crates/koke-geom/src/selector.rs`、`crates/koke-geom/src/repack.rs`
- ADR-005(台帳)、ADR-008(コネクタの色状態)、ADR-011(ダメージ履歴)、ADR-012(座標と丸め)、ADR-013(ネスト)、ADR-015(外部 dmabuf の同期)、ADR-016(TTY バックエンド)、ADR-018(ポリシーの契約)、ADR-020(プロセス、設定、IPC)
