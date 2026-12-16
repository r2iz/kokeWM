# ADR-016: TTY バックエンド(M1a)

- ステータス: 一部置き換え済み(決定 3 → ADR-019、決定 8 の終了 → ADR-017)。ほかは承認済み(2026-10-08、M2 の完了で照合)。M3-0 の Z12 の追記(2026-10-09。デスクトップの CRTC の割り当ての門)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)
  - m1a-plan.md 第 8 版の決めること 13(ADR-016 を短く書く)に基づき、S3a の後に実装と照らして書いた。
  - M1a の完了の照合(S3 の結果と実装)は M2 の完了(2026-10-08)で一緒に行った(追記)。

## 背景

- 本命の表示先は TTY / KMS である(ADR-013 決定 14)。M1a では、Intel Arc(i915)の 1 つの出力を Vulkan だけで描いて駆動する。
- seat は logind で、libseat を通して使う。logind が開いてマスターにした fd では、kokeWM の SET_MASTER は EACCES になり、Smithay は WARN を 1 回出して unprivileged で動く(m1a-plan.md 段階 4 の 1.3)。
- M1a には入力がない。kokeWM の VT から抜ける手段は、時間の上限、信号、VT の切り替えだけである。
- ユーザーのデスクトップ(Wayfire)が別の VT で動いている。VT が戻ったとき、Wayfire は前と同じ CRTC で modeset する。コネクタが別の CRTC に残っていると、その modeset は EINVAL になりうる(1.3)。
- vkms は IN_FENCE の経路も本番のバッファの経路も試せないので、使わない(5.6)。

## 決定

1. **seat は libseat(logind)で開き、KMS は Smithay の `DrmDevice` と `DrmCompositor` で扱う。**
   - seat が active になるまで最大 5 秒待つ(`open_seat`)。GPU は最初の render ノードで開き、その GPU の primary ノードを seat を通して開く(`KmsDevice::open`)。開いた装置は、TTY のモードの終わりまで `PausedOnDrop` が持つ(決定 8)。
   - `DrmCompositor` は継ぎ目 `ScanoutChain` の下に置く。本番は `KmsScanout`、テストは `FakeScanout`。`DrmPresenter<C: ScanoutChain>` が `OutputPresenter` を実装する。
   - セッションの pause と activate は `KmsSession`、VT の切り替えは `VtSwitch` にする。テストは `FakeKms` と `FakeVt`。
2. **スキャンアウトは primary プレーンだけで行う。** カーソルとオーバーレイのプレーン、直接スキャンアウトは使わない(`FrameFlags::empty()`)。
   - バッファは GBM の `RENDERING | SCANOUT` で確保する。形式は XR24、次に AR24。
   - 修飾子は、プレーンの修飾子と、`--modifiers` の段(LINEAR → +4_TILED → +RC_CCS → +RC_CCS_CC。既定は `all`)で絞ったレンダラの修飾子の交わりから、GBM が選ぶ。MC_CCS は使わない。Smithay は最初のバッファを ALLOW_MODESET の TEST_ONLY で試す。
3. **出力は 1 つだけ駆動する**(`output_choice`)。
   - コネクタは `--connector` で指定したもの(存在して接続済みでなければならない)、なければリソースの順で最初の接続済みのもの。mode は最初の PREFERRED(なければ面積、次に refresh が最大のもの)。CRTC は、コネクタが今載っている CRTC(`possible_crtcs` にあるときだけ)。なければ、駆動できる CRTC のうち他のコネクタが載っていない最初のもの、それもなければ駆動できる最初のもの。
   - コネクタの事実は、`DrmDevice::new` が全体を切る前に読む。GBM の装置も `DrmDevice::new` の前に作る。全体を切った後に、`KmsDevice::open` の中で失敗しうる手順を残さないためである(決定 8)。
   - セッションでは、開くときにすべての出力を切る(`StartState::AllOff`)。選んだ出力だけが、最初のフレームで modeset される。`--tty-check` は何も変えない(`Unchanged`)。
   - セッションでは、面を作った後と、activate と reset のたびに、駆動する出力の色の状態を既定に戻す(`reset_color`: Colorspace Default、HDR_OUTPUT_METADATA、GAMMA_LUT、DEGAMMA_LUT、CTM なし)。既定と違うときだけ、1 回の ALLOW_MODESET の commit で書く。
4. **スケールは出力ごとで、`--tty-scale` で決める(既定 1)。ハードコードしない。** refresh は、DRM の mode から作った Output の mode から取る。
5. **ペーシングは vblank で行い、待つフリップは同時に 1 つだけにする**(`VblankClock`。純粋)。
   - フリップを待つ間と pause の間は描かない。vblank で、待っていたクライアントの frame callback に答え、残りの damage を描く。
   - 失敗した present は、16 ms から倍々に 1 秒まで待って再試行する。連続して 8 回を超えて失敗したら、終了コード 4。
   - スキャンアウトのバッファの枯渇は、再試行せずに終了コード 4 にする。待つフリップは 1 つだけなので、正常なら起きない。
   - フリップが 1 秒来なければ WARN、12 秒来なければ終了コード 4。12 秒は、i915 が IN_FENCE を待つ上限の 10 秒より長い。
6. **フリップは IN_FENCE 付きで行う。** 規則は ADR-015 の追記「M1a 段階 4」。needs_sync で fence が未完了なら、終了コード 4。
7. **セッションの pause と activate**
   - pause: 装置を止め(`DrmDevice::pause`)、何も描かず、何にも答えない。pause の前に queue したフリップは見張り続ける。
   - activate: `DrmDevice::activate(true)` と色の初期化の後、`DrmCompositor::reset_state` で次の commit を modeset にし、描画状態を無効化して全面を描く(ADR-011 の追記「M1a 段階 4」)。(2026-10-03 の注: 言い方だけを直す。modeset になるのは `activate(true)` が全出力を切ったからで、`reset_state` は CRTC の状態を読み直すだけ。ADR-011 の追記「M1a 段階 4」の 2 の注)
   - activate に失敗したら、100 ms、200 ms、400 ms の後に `KmsSession::reset` で再試行する。Smithay は、activate に失敗した装置を active の印のまま残しうるし、印の立った装置は次の activate で reset しないためである。3 回とも失敗したら、終了コード 1。
   - ほかに終了コード 1 になるもの: 起動の失敗(seat、GPU、レンダラ、KMS、スキャンアウトの TEST_ONLY、ループの源を入れられないこと、listen の失敗など)、ループのタイマを張れないこと、`reset_state` の失敗、`WouldBlock` と `Interrupted` 以外の `DrmEvent::Error`、GPU のデバイスロスト。
   - セッションのために KMS が断った commit(装置が inactive、EACCES / EPERM、またはマスターでない fd の modeset のテストの失敗)は、INFO を出して再試行する。
   - Smithay は modeset の前に ALLOW_MODESET の TEST_ONLY の commit をし、その失敗を errno のない `TestFailed` にする(WARN「New screen configuration invalid!:」)。logind がマスターを落とした後、pause が届く前の modeset はこうなる。
     - そのため `KmsScanout` は、`TestFailed` のときだけ面の fd に AUTH_MAGIC(0) を送る(`is_master`)。断られれば(EACCES / EPERM)マスターを失った拒否(`NotMaster`)、そうでなければ `Kms`(WARN で再試行)にする。
     - AUTH_MAGIC は DRM_MASTER の ioctl で、マスターでない client には EACCES、マスターには token 0 が EINVAL になり、何も変わらない。
     - これには `drm-ffi` を kokewm-core の通常の依存にした(ADR-007)。
   - この拒否も、決定 5 の連続した失敗に数える。数は、成功した present のほか、pause と resume で 0 に戻る。logind がマスターを落としてから pause を届けるまでが約 3 秒を超えると、終了コード 4 になる(S3 の VT 往復では 7.4 ms 以内だった。その間に断られたフレームは、3 回の往復のうち 2 回目の 1 つだけで、連続の失敗は 1 回だった)。
   - pause をまたいで台帳を比べる。pause のときと、resume の後の最初のフリップの 2 秒後に、同じ手順(`settled_census`: retire、キャッシュの掃除、retire)で測り、INFO「census after resume」に変化を出す。クライアントとシーンの種類(`STABLE_ACROSS_PAUSE`)は変われば変化、スキャンアウトのバッファの描画先の import(`SCANOUT_ACROSS_PAUSE`: gpu.image.foreign_target、vk_smithay.target_cache)は増えたときだけ変化とする。resume の全面の描き直しの `reset_buffer_ages` は、Smithay の `Swapchain::reset_buffer_ages` を通して画面のスロットを替えうるので、次のフリップでその BO と import が解放されうるためである(CP4)。
   - `--tty-vt-roundtrip VT:DUR` は試験のためのもので、kokeWM 自身が VT を切り替える(最大 3 回)。
8. **終了**
   - 信号(SIGINT、SIGTERM、SIGHUP)、`--exit-after` などの停止の条件、VT 往復の終わりは、同じ正常終了の経路(`Runtime::exit`)を通る。入力がないので、TTY では `--exit-after`(600 秒以下)が必須である。
   - 出力を先に捨てる(装置が active なら、面の Drop が CRTC を切る)。その後で装置を pause する。
   - pause するのは、Smithay の書き戻しを試みないためである。Smithay は最後の保持者が active のまま落ちると、開いたときに記録した全プロパティを commit する。書き換えられないものと DPMS も入るので、カーネルは必ず EINVAL で断る(ERROR「Failed to restore previous state」。G4a の統合レビュー)。
   - **起動の失敗でも装置を pause する**(CP4 のレビュー)。`KmsDevice::open` の直後から TTY のモードの終わりまで、装置は `app::tty::PausedOnDrop` が持つ。Drop で、まだ pause していなければ pause する。activate と reset は、失敗しても印を戻す(失敗しても装置が active のままでありうる)ので、その後の pause か Drop が pause し直す。
     - 開いた後のどの起動の失敗(出力の選択、`fencing_supported`、面の作成、色の reset、`TtyApp::start` の chain の TEST_ONLY、`--tty-check` の手順)も、装置を pause して終わり、書き戻しの ERROR は出ない。`KmsDevice::open` の中の失敗は、全体を切る前に起きる(決定 3)。
     - 正常な終了の明示の pause は残す。`PausedOnDrop` があるので、その後の Drop は何もしない。出力(その面)は、今までどおり pause の前に捨て、CRTC を切る。
   - **`TtyApp::start` の後の順序**(`TtyApp::run_session`): 停止の源(信号と `--exit-after`)→ seat の源 → DRM の源 → listen → serve。
     - 停止の源を最初に入れるので、それより前に来た信号も終了の dispatch が扱う(信号の源を落としたときの既定の動作で終わらない)。
     - どの手順が失敗しても、ERROR「the session failed」と `Stop::Fatal` で同じ終了の経路を通る(終了コード 1、装置は pause される)。
   - 終了の検査の後、DRM の源を除き(fd が閉じる)、最後に seat の源を除く。seat が閉じると、logind が VT をテキストに戻し、fbcon がすべての出力にコンソールを戻す。
9. **`--tty-check`** は、seat、GPU、KMS、出力の選択、スキャンアウトの形式(TEST_ONLY と、queue しない黒い 1 枚)を確かめ、画面を変えずに終える。listen せず、クライアントも起動しない。面を持つものを落とす前に、装置を pause する(`PausedOnDrop`。途中で失敗したときも)。終了の検査を通れば、終了コード 0。
10. **M1a では扱わないもの**: 入力(M2)、複数出力とホットプラグ(M2)、HDR と 10bit(M1b)、fence にデバイスの ID を持たせること(M-FENCE-DEVICE、M2)、wl_output でのコネクタの mode の一覧(M2。M1a は今の mode を 1 つだけ広告する)、直接スキャンアウトとオーバーレイ(M2 以降)。

## 検討した代替案

- **vkms で自動テストする**: SYNCOBJ がなく、IN_FENCE の経路を試せない。バッファの経路が本番と違い、Wayfire に見えない出力が増え、root が要る。代わりに、偽物の上の L2 / L3、card1 を読むだけの検査、`--tty-check` を使う。
- **`DrmPresenter` が `DrmCompositor` を直接持つ**: 装置なしで提示の規則を試せない。
- **空いている CRTC で動かす**: Wayfire の復帰の modeset が EINVAL になりうる。
- **終了時の書き戻しを Smithay に任せる**: 必ず失敗して ERROR を出す。コンソールは logind と fbcon が戻す。
- **pause をまたいだフリップを resume で片付ける**: 遅れて届いたイベントが、次のフレームを早く片付けうる(ADR-011 の追記)。

## 結果

- 良い点
  - S3a(2026-09-30、debug ビルド、DP-2 の 3840x2160@60)の 6 回が、すべて終了コード 0 で終わった。`fencing supported=true`。待たれていたフリップ 7155 回で取りこぼしは 0 で、フリップのある全行が `gpu_done=1`。
  - 修飾子の 4 段(LINEAR、4_TILED、RC_CCS、RC_CCS_CC)を、表示エンジンが崩れなく読んだ(目視)。
  - コンソールは毎回 logind と fbcon で戻り、Smithay の書き戻しの ERROR は出なかった。`--tty-check` は画面を変えなかった。
  - 提示、ペーシング、セッションの規則を、装置なしの偽物と実 GPU で試せる。
- 悪い点・影響
  - セッションを始めるとすべての出力が一度消え、選んだ出力以外は終了まで消えたままになる。
  - マスターの fd での GETCONNECTOR が、接続されていないポートを強制でプローブする。S3a と S3 では、起動の 0.9 秒のうち 676 ms だった。ほぼすべてが DP-3 の AUX のタイムアウトで、DP-3 は HDMI-A-2 と同じポートにあり、そこにつながった AV アンプが HPD を上げているためである(S3 の解析)。
  - 装置に触る成功の経路は、実機の実行でしか確かめられない。pause、activate、VT 往復は S3(CP4 のレビューの前のビルド)で初めて通った。activate の失敗の後の reset と、マスターを失った modeset の拒否(`TestFailed` の写し)は、まだ実機で通っていない。後者は、logind が pause より先にマスターを落とし、その間に modeset があったときだけ起きる。
  - i915 が IN_FENCE を実際に待つかは、GPU の時間が 1 refresh を超えるフレームがないと見えない(M1b の遅延のスイッチ)。
  - `--tty-check` の TEST_ONLY が失敗すると、Smithay が active のまま面を落とすので、seat が閉じるまでその出力が消えうる。
  - どのビルドも、システムの libseat をリンクする(ADR-007)。

## 追記: M2(2026-10-08)

M2 の実装(ブランチ `m2`、1b4fe94)と照らして書いた。m2-plan.md 3 の 21、3 の 22、4.10、段階 2 の B4、B5、B7 と 10 章の「複数出力、入力、終了のバインド、AllOff をやめる」を扱う。決定 10 の「M1a では扱わないもの」のうち、入力、複数出力とホットプラグ、M-FENCE-DEVICE をここで受ける。ステータスは変えない(m2-plan の P1。M1a の完了の文書と一緒に後で確定する)。

1. **接続されている出力を、プロファイルどおりにすべて駆動する**(決定 3 を置き換える。ADR-019)。
   - 装置は今も、全出力を切って開く(`StartState::AllOff`。Smithay の `DrmDevice::new` が全体を切る)。その後、つながっている head のうち、望み(`outputs.toml`、コマンド行、既定)が有効にするものを 1 つずつ点ける(ADR-019 決定 3: 各 head の最初のフレームを commit してから次を作る)。無効にした head だけが消えたまま残る。「1 つだけを駆動し、ほかは終了まで消えたまま」はやめた。
   - 「駆動せず触らない」状態は作らない(s5-undriven はやめた。m2-plan 13 章の F9)。
   - CRTC の選び方(決定 3 の `output_choice`)は、セッションでは構成の割り当てに替わった。今駆動している CRTC、装置を開いたときにコネクタがいた CRTC、残りの順で好む(ADR-019 決定 3)。開いたときの CRTC を好むのは、決定 3 と同じく、VT を取り戻したデスクトップが同じ CRTC で modeset できるようにするためである。
   - head ごとに、出力の描画状態、`DrmPresenter`、`VblankClock`、`HdrDriver`、stats(1 つのファイルで、行の頭に `output=`)を持つ(`app::tty::heads::TtyHead`)。台帳は `tty.outputs`(ADR-005 の追記 M2)。
   - コマンド行: `--connector` はその head だけを駆動するセッションの上書き、`--tty-scale` は全 head の上書き、`--tty-hdr on` は HDR を出せる head 全部。`--tty-sdr-white` と `--debug-cursor` はなくした(m2-plan 15.6 の O8)。
   - `--tty-check` は今も何も変えずに 1 つの出力を確かめる(`StartState::Unchanged`)。加えて、つながっている head ごとに、EDID が名指すモニタと、当てはまる `[[output]]` を INFO「output identity」で出す(B7)。
   - コネクタの読みは probe しない(ADR-019 決定 6)。上の「結果」の悪い点「マスターの fd での GETCONNECTOR が、接続されていないポートを強制でプローブする」を閉じる。

2. **pause と activate を N 出力に広げる**(決定 7)。
   - pause は、出力、head、望みの模型を壊さない。各 head の時計を止め、出力を点いていない、歩調をとらないものにする(代わりのタイマがクライアントに約 1 Hz で答える。ADR-019 決定 9)。各 head の書いた色を覚える(`color_at_pause`)。resume の後の台帳の比較は、pause の後に書いた色が変わった head があれば、HDR のメタデータの blob(ADR-008 決定 11)を比べない。
   - activate は `KmsSession::activate` に head ごとの望ましい色を渡す(ADR-008 の追記 M2)。その後、点いている各 head の presenter を resume し(`reset_state`)、描画状態を無効化し(`SessionResumed`)、HDR の駆動を戻す。それから、望むのにチェーンのない head を構成し直し(`reapply_desired`。起動か実行中に断られた head、pause の間の `outputs.toml` の再読込)、コネクタを読み直す(別の VT にいる間に抜き差しされたモニタ)。電源を切った head は消えたまま。
   - pause の間は、落ち着いた hotplug の変更も、出力の変更(kokectl は断る)も KMS に当てない(ADR-019 決定 5)。
   - VT の往復(S6a の s6-vt、12 回)で、resume ごとに `census after resume changes=[]`、modeset は 1 + resume、各 head は「heads driven」に 1 回(m2-plan 15.10)。

3. **入力**(詳しくは ADR-017)
   - seat の入力の装置を libinput で取る(`backend::tty::input::LibinputSeat`。Smithay の `backend_libinput` と `backend_udev` の features)。装置は seat の session を通して開く。事象は純粋な `translate` で kokeWM の `InputEvent` にし、ネストのホストの事象と同じ `app::input` を通る。
   - 装置は `[input.pointer]` と `[input.touchpad]` のとおりに、足されたときと設定が変わったとき(再読込)に設定する。キーボードの lock の LED は seat のキーボードの状態を示す。
   - pause で、押したままのキーとボタンを Smithay のキーボードとポインタを通して離し(クライアントは pause の間に release を受ける)、libinput を suspend する。activate で、その間に来たものを離してから libinput を resume する。押しっぱなしは残らない。libinput が装置を取り戻せなければ、セッションは終わる。
   - 絶対位置の装置(タブレットをポインタとして使うもの、仮想機械のポインタ)は、全出力の配置の範囲に広げる。

4. **終了のバインドと VT のバインド**(決定 8 を置き換える)
   - `Mod+Shift+E` を 2 秒以内に 2 回押すと終わる(`input::exit::ExitConfirm`。設定の層。lock の間は効かず、lock は 1 回目を忘れる)。
   - Ctrl+Alt+F1–F12 は緊急の組で、どのバインドより先に、lock の間も効く。`BackendControl::switch_vt` を通して seat が VT を切り替える。
   - そのため、TTY の `--exit-after` は任意になった(与えるなら 600 秒以下)。決定 8 の「入力がないので、TTY では `--exit-after` が必須」は外れる。
   - `--tty-vt-roundtrip VT:AFTER[:N]` は、活性の期間ごとに AFTER の後に VT を切り替え、N 回目(既定 3)の戻りの後に止める(試験のため)。

5. **起動と終了の順序**(決定 8 を広げる)
   - 起動: seat を開く → レンダラ → KMS の装置(`AllOff`)→ udev の見張り(聞けなければ WARN で、head はそのまま)→ コネクタと EDID の読み → libinput → `TtyApp::start`(head を 1 つずつ点ける)→ `run_session`: 停止の源 → seat の源 → libinput の源 → DRM の源 → udev の源 → listen → X の表示 → 環境の import → serve(`KOKEWM_READY socket=`、`--run`、監督するサービス。ADR-020)。
   - 終了: `Runtime::exit`(台帳の行、クライアントの SIGTERM と切断、GPU の待ち、クライアント単位の台帳)→ head を落とす(CRTC が切れる)→ `ReleasedOnDrop::release`(色を書いたコネクタごとに SDR の既定に戻し、pause する。ADR-008 決定 10)→ 出力単位の台帳 → 源を udev、libinput、DRM、seat の順に除く。seat が閉じると、logind が VT をテキストに戻す。
   - 終了コード 4 の条件(決定 5、6)は変えない。起床をまたいだフリップの遅れは、WARN でなく INFO で、終了コード 4 の 12 秒の見張りは変えない(ADR-019 決定 8)。

6. **実機**: S5a、S5(2026-10-06 の夜)で 3 出力を 60 Hz と DP-2 の 144 Hz で駆動し、6 つの実行がどれも終了コード 0、`gpu=idle census=ok validation_errors=0` だった(m2-plan 15.9)。S6a、S6b(2026-10-07)の 12 の実行のうち 11 が同じで、s6-media の終了コード 3 は idle-inhibitor の強い参照だった(ADR-005 の追記 M2)。被験体は S6a から session のプロファイルのビルド(`[profile.session]`。debug assertions と overflow checks を残した release)。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、決定と追記を HEAD(96b6baf)のコードと照らした。M1a の完了の文書で書くはずだった照合(m1a-plan.md 段階 5 の計画の 2.5 の D1。ADR-016 の項目「S3b と、実機で通っていない経路の一覧」)と、ADR-008 のステータスの注が「M1b の段階 5 で書く」とした M1b の追記も、ここで書く。決定は変えない。ステータスも変えない(案はユーザーの確かめに出す。2026-10-09 にユーザーが承認し、ステータスを改めた)。

1. **M1b の変更**(ADR-008。その追記は書かれていなかった)
   - 決定 3 の色の初期化(`reset_color`)はなくなり、ADR-008 の `ColorWriter`(決定 1、3、5、11)に替わった。書くのは望ましい選択の状態(SDR なら SDR の既定)で、Colorspace、HDR_OUTPUT_METADATA、max bpc、link-status Good と、CRTC の GAMMA_LUT、DEGAMMA_LUT、CTM の恒等を 1 つの要求に入れる。KMS がすでに報告していれば commit しない。書く場面は、head を点けるとき(最初のフレームの前)、activate と reset、構成の色の段、起床の戻り道、終了のガードである(ADR-008 決定 5、追記 M2 の 1 と 5)。
   - 決定 1、8、9 の `PausedOnDrop` は `ReleasedOnDrop` に改名した。pause の前に、色を書いたコネクタを SDR の既定に戻す(ADR-008 決定 10、追記 M2 の 6)。
   - 決定 2 の形式は深さごとになった(`output::drm::ScanoutDepth`)。8bit は XR24、10bit は XR30 で、アルファの AR24 と AR30 は `KmsScanout::new` の予備だけ。chain は 8bit で作り、HDR では `KmsScanout::set_format` で深さを変える(ADR-008 決定 5、6)。決定 10 の「HDR と 10bit(M1b)」は、M1b で入った。
2. **S3b**(2026-10-01、CP4 のコミット 633b143。`docs/research/evidence/tty-s3b/`)
   - flips600 と VT 往復 3 回が PASS だった。flips600 は待たれていたフリップ 598 回で取りこぼし 0、往復は `census after resume changes=[]` が 3 回。ユーザーの決定(m1a-plan.md の決めること 8)で、S3 と S3b を合わせて受け入れのセッション 2(TTY)に数えた。
   - kokeWM が HDMI-A-2 を消すたび(開始の `AllOff` と、activate ごとの全出力の切り)に、AV アンプの HPD の揺れで、8–13 秒の間に uevent が 4 つ来る。M2 の hotplug の束ね(来る head は 2.5 秒、去る head は 5 秒で落ち着く。ADR-019 決定 5)は、S3b の申し送り(2.5 秒以上のまとめか 5 秒の安定)のとおりである。
   - 往復の取りこぼし 2 回(resume の数フレーム後。隣の VT のデスクトップが出力を片付ける間)は、受け入れの条件にしなかった。
3. **実機で通った経路と、まだ通っていない経路**(「結果」の悪い点の更新)
   - activate の失敗の後の `KmsSession::reset` の再試行は、実機で通った。S4 の hdr-roundtrip(2026-10-03)の 1 回目の resume で、activate が EACCES で断られ、`reset` の再試行で通った(`docs/research/evidence/m1b-s4/`)。M1a の U2(2026-10-01)の roundtrip でも同じことが 1 回あり、ユーザーは設計どおりの再試行として受け入れた(`docs/research/evidence/m1a-tty-s3final/`。マージの前に証拠に入れた)。
   - セッションのために断られたページフリップの commit(マスターを失った後の EACCES)は、S5 の s5-desk と S6a の s6-vt-auto、s6-vt-bind で起き、INFO「KMS refused a frame while the session goes away」の後に再試行に回った(`docs/research/evidence/m2-s5/`、`m2-s6/`)。
   - マスターを失った modeset の拒否(Smithay の `TestFailed` の後の AUTH_MAGIC)は、まだ実機で通っていない。S3、S3b、U2、S4、S5、S6、U4 と、マージの前のセッション(`docs/research/evidence/m2-premerge/`)のどのログにも、Smithay の WARN「New screen configuration invalid!」はない。
   - M2 の終了のバインド(追記 M2 の 4)は、U4(2026-10-07 – 08。`docs/research/evidence/m2-u4/`)の 4 つの実行がどれも Super+Shift+E の 2 回で終わり、終了コード 0 だった。
4. **HEAD での名前と場所**
   - 決定 5 の `VblankClock` は、M2 で koke-timing に移った(`koke_timing::VblankClock`。ADR-019 の `FrameClock`)。
   - 決定 3 の `output_choice`(`backend::tty::output_choice::choose_output`)は、HEAD では `--tty-check` の出力の選択と、セッションの `--connector` がつながった head を名指すかの検査だけに使う。セッションの head と CRTC の割り当ては ADR-019 決定 3。
   - 決定 7 の `drm-ffi` は、M2 の Codex の見直しから `third_party/drm-ffi` の写しを使う(ADR-002、ADR-007 の追記)。kokewm-core の通常の依存であることは変わらない。
   - 追記 M2 の 1 の「コネクタの読みは probe しない」には、ADR-019 の追記「M2 の Codex の見直し」の 1 の例外がある(別のモニタを見せるコネクタだけを、1 つ probe して読み直す)。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

ステータスの書き方(案は git の外の `target/premerge/adr-status-proposal.md` の A9)に、ユーザーが案 2(README の言葉どおり)で答えた(2026-10-09、「全部すすめで」)。

1. ステータスを「一部置き換え済み」にした。置き換わったのは、決定 3 の 1 出力(起動で全出力を切り、選んだ 1 つだけを駆動する。ADR-019 へ。追記 M2 の 1)と、決定 8 の `--exit-after` の必須と終了の手段(ADR-017 の終了のバインドへ。追記 M2 の 4)。ほかの決定(決定 8 の起動と終了の順序を含む。追記 M2 の 5 で広げた)は、承認済み(2026-10-08、M2 の完了で照合)。

## 追記: M3-0 の Z12(2026-10-09)

M2 のマージの前の TTY のセッションで、kokeWM の後に戻ったデスクトップ(Wayfire、wlroots 0.20.2)の commit がどれも EINVAL になった件(`docs/design/m2-codex-review.md` の 14 章の 4、`docs/research/evidence/m2-premerge/README.md`)の B を、kokeWM の外の門として入れた。wlroots 0.19 以降は VT の pause で CRTC を切れないとコネクタの CRTC の記録を残し、resume でカーネルの割り当てを読み直さない。テキストの VT の fbcon が割り当てを入れ替えると戻れない。kokeWM が終わった後のデスクトップへの戻りも fbcon を通るので、kokeWM の中では直せない。

1. **`tty-run.sh` の割り当ての門**: デスクトップとの往復のある実行の前に、デスクトップの最後の pause の「connector X: Failed to disable CRTC N」(この boot のジャーナル。読むだけ)と、この呼び出しの最も新しい kokewm.log の起動の `current_crtc` を比べ、違えば止めて、デスクトップのログインし直し(か起動し直し)を求める。kokeWM の振る舞い(決定 7 の VT の切り替え、今の CRTC を保つ `crtc_to_drive`)は変えていない。
2. **D は決めていない**: kokeWM が自分で始める VT の切り替えの前に、すべてのコネクタを CRTC から外す commit を出すか(決定 7 の追記になる)は、M3-0 でユーザーと決めること(m3-plan 5 章)のまま。

## 参照

- [M1a 実装計画](../design/m1a-plan.md)(段階 4 の実装計画(第 8 版)の 1.3、2、5.6、10、14、15、17、18)
- [docs/research/evidence/tty-s3a/](../research/evidence/tty-s3a/README.md)(S3a)、[docs/research/evidence/tty-s3/](../research/evidence/tty-s3/README.md)(S3)
- ADR-007(Smithay の `backend_session_libseat`、`drm-ffi`)、ADR-011(セッションの復帰の無効化)、ADR-013(TTY が本命)、ADR-015(IN_FENCE)
- 追記 M2: [M2 実装計画](../design/m2-plan.md)(3 の 21、3 の 22、4.10、段階 2 の B4、B5、B7、13 章の F9、15.4 の B5、15.5 の B4 と B7、15.9、15.10)、[docs/research/evidence/m2-s5/](../research/evidence/m2-s5/)、[docs/research/evidence/m2-s6/](../research/evidence/m2-s6/)。コード(kokewm-core): `app/tty.rs`(`run`、`open_heads`、`TtyApp::{pause, activate, resumed, run_session, exit}`)、`app/tty/heads.rs`、`app/tty/outputs.rs`、`app/tty/input.rs`、`app/tty/start.rs`、`app/tty/roundtrip.rs`、`backend/tty/input/`、`backend/tty/card.rs`、`input/exit.rs`、`input/emergency.rs`。ADR-005、ADR-008、ADR-017(入力)、ADR-019(出力の構成)、ADR-020(プロセス)
