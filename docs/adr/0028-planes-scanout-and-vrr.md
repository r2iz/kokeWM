# ADR-028: 面とスキャンアウトと VRR(表示のフレームの ID、面の方針、望む道と取れた道、スキャンアウトの保持、カーソルプレーン、feedback、VRR、KMS の操作の順と構成の TEST)

- ステータス: 承認済み(2026-11-20、M7 のマージ。ユーザーの答え「全部おすすめで」(`docs/design/m7-merge-questions.md` の Q1 の (a)。judgment-log 121.10 の J-8258)で、M5a の実装と照らして確定した。既定の 2 つ(`[scheduler] predictive` と `[scanout] overlay`、どちらも true)は M6 の受け入れの測りを回さず、今の値で確定した(Q10 の (a)。J-8268)。受け入れのセッションは 1 回の軽い受け入れと普段使いに替わった(J-5120–J-5122))。前は草案(2026-10-14、M5a の波 0。作業者 ADR が bdf5e81 の上の作業木で書いた)。M5a の完了で実装と照らして確定する(2026-11-20 に確定した)。P0–P3 の結論は CP-M5a-P(2026-10-15)で決定 2、8、15、19 に返した(追記「CP-M5a-P」)。次の点で改める: K0 の結果(S9a。決定 8 のプレーンの大きさ、決定 15 の非 modeset の切り替えができるか、決定 19 の装置全体の TEST と属性の名残、決定 11 の CCS)、Smithay の上げの差分(A0)。
  - `docs/design/m5a-plan.md`(第 1 版。Codex の計画の見直し 21 件を入れたもの)の 3 章と 4 章に基づき、ブランチ `m3` の bdf5e81(M4 の波 4 と CP-M4-3 の直しの後の木。計画を書いた 979cf22 の後に M3 の本体と M4 の波 1–4 が入った)のコードと照らして書いた。計画と bdf5e81 の食い違いは m5a-plan の 1.1 と 1.4 の 2026-10-14 の注にある。
  - 表(面の方針の 2 つの表、候補の規則、不変条件、`plane_fit`、取れた結果の作り、保持の状態の移り、feedback の選び、VRR のきっかけと禁止と debounce と 4 段の状態、`KmsOrder`、組み合わせと失敗の点)は `docs/design/m5a-tables.md`(案)に置き、この ADR は規則と境界を書く。表の行の名(`T1.2` は m5a-tables の 1.2 の表)で指す。
  - 番号: m5a-plan 10 章の「ADR-028(新、M5a)」。ADR-027(M4 の効果)の次の空きで、入れるときに 0028 が空いていることを確かめた。
  - ほかの ADR との関係: 予測のスケジューラ(m5a-plan 3 の 17–20、4.7)は ADR-006 の追記「M5a の波 0」(決定 9 の実装の形の草案)に書き、この ADR は VRR の状態のうち時計が読むもの(決定 15)だけを書く。ADR-008 決定 1、ADR-009 決定 2 と M2 の追記の 2、ADR-010 決定 2 と 7、ADR-011、ADR-015、ADR-016 決定 2、ADR-019 決定 3、ADR-020、ADR-021 決定 6 と 7 の改めは、M5a の各項目のときにそれぞれの追記で書き(m5a-plan 10 章)、この ADR はその中身の決定を持つ。

パスの略: `KC/` = `crates/kokewm-core/src/`、`KT/` = `crates/koke-timing/src/`、`KCO/` = `crates/koke-color/src/`、`SU/` = `third_party/smithay/src/`(rev cf43a02 と kokeWM の patch。M5a の始め(2026-10-15)に 8a27023 に上げた。ADR-025。8a27023 は `src/backend/` に触れないので、この ADR の `SU/` の行番号はそのまま。ADR-002 の追記「M5a の始めの上げ」。M5b の始め(2026-10-16)に 023b78b に上げたが、それも `src/backend/` に触れない。ADR-002 の追記「M5b の始めの上げ」。M6 の始め(2026-10-22)の 24647fc は `src/` に触れない。ADR-002 の追記「M6 の始めの上げ」)、`m5a-plan` = `docs/design/m5a-plan.md`(`3 の 8` は 3 章の 8 項、`12 の 4` は 12 章の決めることの 4、`PR-07` は計画の見直しの項)、`表` = `docs/design/m5a-tables.md`。

## 背景

- M5a は「TTY で、毎フレームの合成をできるだけ省き、遅れを縮め、VRR を取り戻す」マイルストーン(m5a-plan 0 章)。範囲は m3-plan 13.2 の 6 つの行: 普通のカーソルを SDR の出力のカーソルプレーンに(2026-10-08 の決定 8)、クライアントのバッファの primary と overlay への直接スキャンアウトと surface ごとの dmabuf feedback、DP-2 の VRR の OnDemand(乗り換えで失ったもの。m4-plan 7.3)、予測の描き始め。
- bdf5e81 の事実(m5a-plan 1.1 と、その 2026-10-14 の注)
  - 提示は GPU の点に結ばれている: `DrmPresenter::queue` は `completion_point` がないフレームを「a frame without a GPU point」で断る(`KC/output/drm.rs:368-378`)。`PresentOutcome::Submitted { point }`、`FrameOutcome::Submitted { point, .. }` と capture-only の `FrameOutcome::Captured { point }`(`KC/output/render_state.rs:30-44`)。presentation と frame callback と fifo は `FrameId(point.get())`(TTY は `KC/app/tty.rs:603`、`:1423`、`KC/app/tty/wake.rs:277`。headless も点、ネストはホストの commit の数)、`RecentFrames` は点で引き(`KC/app/frame_times.rs:35`)、作り直しの見張りは `Recovery::flipped(point)`(`KC/app/recovery.rs:199`)。
  - KMS の鎖は primary だけ: `Planes { cursor: Vec::new(), overlay: Vec::new() }`、カーソルの確保なし、`NodeFilter::None`、`FrameFlags::empty()`、primary が要素なら誤り(`KC/output/drm/kms.rs:125-182`)。`DrawnFrame` は `changed`、`needs_sync`、`sync` だけ(`KC/output/drm.rs:129-139`)。`FakeScanout` は primary だけで面の模型も VRR もない。
  - カーソルは C0 のタイル(ADR-010 決定 7): シーンの外の FP16 のタイルに source-over し、encode がカーソルの矩形でタイルを読む。後処理(M4 の zoom と fisheye)の encode もタイルのカーソルは歪めない(`crates/koke-render/src/frame.rs:81-82`)。テーマの画像の要素は `Kind::Unspecified` で storage がない(`KC/elements/image.rs`)。`[cursor]` の節は theme と size(256 まで)だけ(`KC/config/mod.rs:185`)。
  - 恒等の窓(M4 の「恒等は素の surface の要素」。ADR-027 決定 2)は Smithay の surface の要素のままで、その surface の木の要素がどれも `Kind::ScanoutCandidate`(`KC/elements/scene.rs:839`)。効果の窓、popup、デコレーション、概観は `Kind::Unspecified`。
  - キャプチャ(M3 の C1–C4、P5)は、出力と領域の源が出力のフレームに相乗りし(ADR-010 決定 2)、窓の源は窓の素の層とオフスクリーンから描く(M4 の G6)。カーソルのモードは `Hidden`、`Embedded`、`Metadata`(`KC/capture/sink.rs:12`)。ダメージがないときの capture-only の submit は永続のシーンをそのまま encode する(ADR-010 の追記 M3 の C2 の 2)。「キャプチャ中は直接スキャンアウトしない」の試験は M3 の C2 から M5a に回った(m3-plan 5 章の C2 の行)。
  - dmabuf feedback は render の tranche 1 つ(`KC/app/dmabuf.rs`)。presentation は出力のフレームに 1 つの旗を付け、refresh は `Option<Duration>`(`KC/app/presentation.rs:45-55`、`:176-194`)。
  - VRR_ENABLED は Smithay だけが書き、いつも偽(`use_vrr` を呼ばない)。色の commit は VRR_ENABLED に触れず読み戻すだけ(`KC/backend/tty/color.rs:126`)。Smithay の `use_vrr` は非 modeset の TEST が断られると ALLOW_MODESET の TEST に進んで `pending.vrr` を変える(`SU/backend/drm/surface/atomic.rs:622-688`)。`page_flip` はいつも `current.vrr` を書く(`:880-890`)。
  - 構成の調停は head ごとの TEST_ONLY で、装置全体の TEST はない(`KC/app/tty/outputs.rs:11`、ADR-019 決定 3)。自前の atomic(`DeviceColorKms`、`commit_flags`、`atomic_request`。`KC/backend/tty/kms.rs:448-493`)がある。
  - 予測の推定はない。GPU の時刻は submit ごとのパスの長さ(`crates/koke-render/src/pass_times.rs`。M4 の G7 で Snapshot、Layer、MipGen、Post を足した)で、CPU の時計に結んだ submit と完了の時刻はない(ADR-006 の追記 M5a の波 0)。
- 守る境界
  - 色: SDR の encode は clamp だけ(ADR-009 の背景)。HDR の encode は BT.2020 の行列と PQ で、クライアントのバッファを出すとそれを飛ばす。
  - 永続の FP16 のシーン(ADR-011)は、スキャンアウトとプレーンに出た領域で中身が古くなる。
  - `wl_buffer.release` と release point は `Buffer` の最後の写しが落ちたときに出る(ADR-021 決定 7、M4 の待ちの入力の保持。`KC/app/in_flight.rs`、`KC/vk_smithay/renderer/generation.rs:269`)。
  - デバイスロストの作り直しは Vulkan の側だけを作り直し、KMS の鎖を残す(ADR-021 決定 6)。
  - 契約(段 2)は M4 で凍結した(m4-plan 3 の 24)。

## 決定

### 範囲

1. **直接スキャンアウトとカーソルプレーンは SDR の出力だけ、VRR は色に依らない**(3 の 1、3 の 2)。
   - primary と overlay の直接スキャンアウトは、encode がコード値を変えない(SDR の clamp)8 ビットの swapchain の出力で、源が 8 ビットの RGB(`XRGB8888`、`ARGB8888`、`XBGR8888`、`ABGR8888`。alpha は premultiplied のまま、プレーンの pixel blend mode は Pre-multiplied)のときだけ。10 ビットの swapchain の SDR、HDR、YUV、10 ビットの RGB の源は M5b(S10)。
   - カーソルプレーンは、コード値の空間で重ねてよい出力(SDR の clamp。8 ビットと 10 ビット)で許す。HDR の出力は合成のまま(ADR-009 決定 2)。
   - VRR は時間の話なので、HDR の出力でも同じ方針(DP-2 の HDR は 60 Hz まで)。
   - 契約は変えない。設定は `config.toml` の `[scanout]`(`direct`、`overlay`)、`[cursor]` の `plane`(今の theme と size の節に足す。J-1335)、`[scheduler]`、`[vrr]`(`cursor_max_interval_ms`)、`[[vrr.rule]]`、`outputs.toml` のプロファイルの `vrr`(J-1339)。

### 表示のフレーム(P0)

2. **表示のフレームと GPU の仕事を分ける**(3 の 27、4.10。PR-01)。
   - queue したフレームは `PresentedFrame { id: FrameId, gpu_work: Option<GpuPoint>, planes: PlaneOutcome }`。`PresentOutcome::Queued(PresentedFrame)` と `Skipped`。capture-only(`FrameOutcome::Captured { point }`)は表示のフレームでなく、点の完了を見張るだけのまま。
   - `FrameId` は出力ごとの `u64` で、`DrmPresenter` が queue のたびに 1 進める。作り直し、resume、色、DPMS、`abandon_flip` で戻らない。ネストと headless も同じ数え方にする(ネストのホストの commit の数と headless の GPU の点をやめる)。
   - `DrmPresenter::queue` は GPU の点がなくても queue する(IN_FENCE は `Signaled`)。GPU の点は GPU の仕事の保持(`ClientBuffersInFlight`、`FrameError::hold_point`)と GPU の時刻にだけ使う。
   - `FrameId` に移すもの: presentation(`frame_shown`、`frame_discarded`、`take_through`)、frame callback と fifo の barrier、DPMS と色の切り替えの「フリップを待つ」、起床の abandon、stats と `RecentFrames`(GPU の時刻は `gpu_work` があるときだけ点で引く)、作り直しの見張り。
   - koke-timing の `ClockEvent::Shown { at, refresh }` は `FrameId` を持たない(時計はフレームを区別しない。J-1349)。m5a-plan 4.2 の 1 の `Shown{frame: FrameId, …}` は app の `presentation::Shown` と読む。
   - 作り直しの後の各 head の最初のフレームは合成に強いる(全面。ADR-011 決定 5)。見張りはそのフレームの ID のフリップで止まる。
   - 注(2026-10-15、P0 の実装。判断の記録の J-1437–J-1455。judgment-log 28.1): (1) `PresentedFrame` はまだ `planes` を持たない(`PlaneOutcome` の中身は D1 が決める。D1 が足す)。(2) GPU の仕事の有無はチェーンが言う: `DrawnFrame::rendered`(このフレームの primary のバッファをレンダラが描いたか)。偽なら `DrmPresenter` は点を取らず(`InFence` は sync のまま。見えているフレームの sync なら `Signaled`)、真で点が取れなければ今のとおり描画の誤り。`KmsScanout` は primary のバッファの点が前に見た点より後かで決める(Smithay はダメージのない primary に前のフレームのバッファと sync を残す。作り直しの後の点は `timeline_from` から続く)。(3) 合成の強いは `OutputPresenter::composite_next`(`OutputRenderState::rebuild_device` が呼ぶ)で、`DrmPresenter` は GPU の仕事のあるフレームを queue するまで、描く前ごとに `ScanoutChain::composite_next` を呼ぶ(`KmsScanout` は今は age を忘れるだけ。D1 の `PlaneFlags` がこれを面を使わない旗に替える)。(4) 見張りは `RebuildHost::queued_frames` が作り直しの前に返す「出力ごとの最後に queue したフレームの ID」(`OutputRenderState::last_frame`)より後の ID で、GPU の仕事のあるフレームのフリップで止まる(`Recovery::flipped(出力, PresentedFrame)`)。(5) `FrameOutcome::Queued { frame, client_buffers, captures }`: GPU の仕事のないフレームの client buffer は空。フレームが運ばなかったキャプチャを capture-only で描いた submit の点を `captures` で返し、バックエンドが保持と `debug frames` に入れる(前は Submitted の道で捨てていた)。(6) ネストはホストの commit の番号と `FrameId` の組を覚え(64 まで)、ホストの presented と discarded を ID に引く。(7) stats の行に `frame=`。`RecentFrames` は ID と GPU の仕事(`Option`)を持ち、予算(`take_settled`)は GPU の仕事だけ。`kokectl debug frames` は今は GPU の仕事のある行だけ(ID の列は 3 の 25 の見える化で足す)。(8) オフスクリーンのキャプチャの描画は表示のフレームでないので、`FrameOutcome` でなく自分の `OffscreenWork` を返す。

### 面の方針

3. **面の決定は純粋なモジュール `output::planes` の 2 つの表**(3 の 5、4.3a、4.3b。PR-02、PR-21)。
   - 入力は出力の事実 `OutputFacts` とフレームの事実 `FrameFacts`(各欄の bdf5e81 の出どころは表 1.1)、出力は `PlaneWish { flags: PlaneFlags, scanout: 理由つきの決定, cursor: 理由つきの決定 }`。スキャンアウトの決定(表 1.2、1.3)とカーソルの決定(表 2.1)は独立で、上から先に当たる行が勝ち、どの決定にも理由の列挙が 1 つ付く。
   - これは**望む道**で、Smithay に試させる範囲を決めるだけ。`output::planes` は Smithay の型を知らない(`Kind` と `FrameFlags` への写しは `KC/output/drm/kms.rs` の中だけ)。依存は `app` → `output::planes` → koke-color の一方向。
   - 不変条件(表 1.4 の I1–I8)は L0 の総当たり(表 5.1 の 10 の軸、10368 の組)で assert し、決定の表を文字のゴールデンと比べる。
   - 設計書 §6.9 の「VRR の方針は app で決め、`output` で debounce する」と同じく、面の方針も app が事実を集め、`output` が決めて実行する。

4. **色の門は koke-color の 2 つの色の性質と、(源, 出力, プレーン) の組**(3 の 3。PR-08)。
   - koke-color の `EncodePlan` に `code_values_pass_through()`(encode がコード値を変えない)と `blends_in_code_space()`(コード値の空間で重ねてよい)を足す。どちらも今は SDR の clamp でだけ真。`EncodePlan` は出力の深さを持たない(`KCO/output.rs`)ので、深さ(`ScanoutDepth`)と源の形式は `output::planes` が見る。
   - M5b はこの 2 つの性質と組の規則を広げる(HDR のクライアントの PQ のバッファを HDR の出力へ。m5a-plan 7.7)。
   - 注(2026-10-15、M5a の波 1 の D2。決定 3 と 4 の実装): `core/output/planes.rs` の `decide` と koke-color の `EncodePlan::{code_values_pass_through, blends_in_code_space}`。`output::planes` の依存は koke-color と koke-geom だけで、深さも自分の `Depth` で受ける(`output::drm` の `ScanoutDepth` を使うと、`PlaneFlags` を読む `output::drm` との間で輪になる)。表の読み方を 2 つ細かくした: lock は primary を lock の面に絞るだけで止めず、HDR、10 ビット、効果、後処理の行が lock の面も止める(I3、I6)。`[scanout] overlay = false` は「候補がない」より先に `OverlayDisabled`。候補の表の行 5、6(`NotFullscreenTop`、`NotVideo`)は候補を選ぶ事実の集め(D3、D5)の理由で、`decide` は行 1–4 と lock と面の旗と overlay の上限(4)を当てる。表 2.2 も `output::planes` の中(`CursorFacts` から。`output` から `elements` へ依存しない)。形の細部は m5a-tables の 1 章、2 章、5.1 の 2026-10-15 の注。
   - 注(2026-10-15、CP-M5a-1 の直しの束 C2 の C2-1): `decide` は primary の旗(`PlaneFlags.primary`)を、primary の候補の判定が `Try` のときだけ立てる。前は「候補がない」(`NoCandidate`)でも立て、lock の間は窓の候補を外しても立てていた。理由は決定 5 の注。
   - 注(2026-10-21、M5b の波 4 の作業者 W5H3。W5。ADR-029 決定 27 の注): 源の形式の門(表 1.3 の行 4、表 2.2 のクライアントの surface)を koke-color の `ScanoutEligibility` に替えた。`SourceBuffer::Dmabuf(ScanoutEligibility)` と `CursorFacts::Surface { color }`、理由は `CandidateReason::Ineligible(ScanoutBlock)` と `CursorMisfit::Ineligible(ScanoutBlock)`。8 ビットの RGB でない形式は `Ineligible(Format)` で、決定は M5a のまま(ゴールデンは理由の名だけが変わった)。M5b が広げたのは源の側の色(記述が恒等でない、α、representation の metadata)を止めることで、HDR の出力へのクライアントのバッファ(m5a-plan 7.7)は広げていない(ADR-029 決定 27。後で足す口は `ScanoutEligibility`)。

5. **候補は絞る**(3 の 6。表 1.3)。
   - `Kind::ScanoutCandidate` は、恒等の VisualState の素の surface の要素で、バッファが dmabuf、層を使わない窓、源が 8 ビットの RGB、かつ (a) その出力でいちばん上の全画面の窓のいちばん上の surface(primary の候補)か、(b) 動画らしい surface(直近 1 秒の commit が 20 Hz 以上。overlay の候補。出力ごとに面積の大きい順に 4 つまで)。ほかは `Kind::Unspecified`。修飾子では外さない(Smithay に試させ、`FormatUnsupported` を feedback に使う)。
   - bdf5e81 は恒等の窓の surface の木の要素をどれも `ScanoutCandidate` にしている(`KC/elements/scene.rs:839`)。`FrameFlags::empty()` の今は効かないが、旗を立てる前(D3)にこの規則に絞る。理由: Smithay は候補ごとに TEST_ONLY を試すので、全部を候補にすると窓の数だけ CPU を使う(推論。D3 で 20 窓の CPU の時間を測る)。
   - 注(2026-10-15、CP-M5a-1 の直しの束 C2 の C2-1): **`Kind` は overlay とカーソルの面だけを絞り、primary の面は旗で絞る**。Smithay の `render_frame`(`SU/backend/drm/compositor/mod.rs:1990-2010`)は、遮られた要素を切った後に残る可視要素の最後の 1 つに primary を試し(kokeWM のクリア色は不透明の黒なので、出力を覆わない要素も)、`try_assign_primary_plane`(`:2950-3045`)は `Kind` を見ない(`Kind` を見るのは cursor の `:3076` と overlay の `:3761`)。だから `Kind::Unspecified` では primary から外れず、決定 4 の `decide` は primary の候補が `Try` のときだけ primary の旗を立てる(m5a-tables 1.2 の行 3、8、9 と注)。残りは D3 の候補の規則が受け持つ: primary の候補は、不透明な領域が出力を覆い、前の要素の不透明な領域が(1 つでも合わせてでも)出力を覆わない surface だけ。そうすれば Smithay が primary に載せうるのはその候補だけになる(m5a-tables 1.3 の注)。Smithay は patch しない(primary を `RenderElement` に問う口は ADR-002 の patch でユーザーの承認が要る)。FakeScanout の primary の規則も Smithay に合わせた(種類と大きさを見ない)。

6. **underlay は使わず、フレームバッファの効果か後処理のあるフレームはカーソルのほかの旗を立てない**(3 の 7)。swapchain は XRGB で alpha がなく、Smithay の underlay は alpha のある primary を要る(`SU/backend/drm/compositor/mod.rs:3824-3830`)。フレームバッファの効果(M4 の backdrop の Invert。要素の `is_framebuffer_effect`)と後処理(zoom、fisheye の `ScenePost`)は、encode がシーン全体を読むことを前提にする。ブラーを作るときに underlay と一緒に見直す。
    - 注(2026-10-16、M5a の締めの FM。cp-m5a-3-review E1-2): swapchain が ARGB に落ちると Smithay は zpos が primary より下の面を underlay に使いうるので、chain に渡す overlay は primary の zpos 以上の面だけにする(Smithay と同じ `zpos.unwrap_or_default()` の比べ。`output::drm::kms::scanout_overlays`)。Arc(zpos を変えられず primary がいちばん下)では何も外れない。

### 望む道と取れた道、カーソル

7. **望む道と取れた道を分ける**(3 の 12、4.5。PR-02)。
   - `ScanoutChain::draw(elements, PlaneFlags)` は `DrawnFrame.planes: PlaneOutcome` を返す: primary(合成か、スキャンアウトした `Id` と `Buffer`)、overlay の取れた要素と `Buffer`、カーソル(`OnPlane`、`Composited`、`NotTaken(点)`、`None`)、要素ごとの `ZeroCopy` / `Rendering(理由)` / `Skipped`(作りは表 3.1)。`kms` の中で Smithay の `RenderFrameResult` から作り、外に Smithay の型を出さない。
   - kokeWM の振る舞い(保持、feedback、`ZERO_COPY`、タイルを描くか、描画の道の移り)は、どれも取れた道を読む。望む道だけを読む所を作らない。
   - FakeScanout は、偽のプレーンの力の表から取れた結果を作り、「望んだ面が取れなかった」(点ごと)と `Skipped` を注入でき、旗と要素の種類と `try_vrr` を記録する。Smithay の割り当ての算法の写しではない(本物の割り当ては S9a と S9 の取れた面の列で見る。12 の 12)。

8. **カーソルはプレーンが取れたときだけタイルを描かず、取れなければ同じ提示の前に合成に戻す**(3 の 11、3 の 12、4.4。表 2)。
   - 要素は C0 の `CursorElement` のまま。プレーンを望むフレームだけ `Kind::Cursor` を返し、部品が 1 つのテーマの画像なら `underlying_storage = Memory(ARGB8888)`(出力ごとの物理の大きさ。1 テクセル 1 物理画素)、1 つの shm の cursor surface なら `Wayland(buffer)`(ARGB8888 で行が詰まったもの(stride = 幅 × 4)だけ。CP-M5a-2 の B1-1、追記 C12 の 2)。Smithay が primary に落として描くときも、`draw` は `CursorOps` でタイルに描く(持続のシーンに入らない)。
   - 載る条件は `CursorSource::plane_fit`(表 2.2: subsurface なし、shm の ARGB8888、拡大なし、プレーンの大きさ以下)と出力の条件(表 2.1: SDR、変換が Normal、プレーンがある、埋め込みのキャプチャがない)。落ちる理由は列挙(`HdrOutput`、`Transform`、`Scaled`、`TooLarge`、`Format`、`SurfaceTree`、`Dmabuf`、`EmbeddedCapture`、`NoPlane`、`Disabled`、`Resting`、`NotTaken(点)`)で、`kokectl debug frames` と `kokectl output status` に出る。
     - 注(2026-10-15、M5a の波 1 の D2): 表 2.2 の判定は `CursorSource::plane_fit` でなく `output::planes` の中で、C1 が `CursorSource` から出す `CursorFacts` から行う(`output` は `elements` に依存しない)。理由は `CursorReason::Misfit(CursorMisfit::*)` と `Resting(NotTakenAt)`(m5a-tables 2.2 の注)。
   - 取れなかった点(表 2.3: claim、BO の確保、FB の export、CPU の写し、TEST)は `NotTaken(点)` で返る。形は P1 で決める(初めの推奨: カーソルプレーンの旗を下ろし、タイルを描く旗で同じフレームを描き直す)。同じ点で 2 フレーム続けて落ちた出力は、10 フレームの間プレーンを望まない(J-1337)。
   - 注(2026-10-15、P1 の結論。決定の文の書き換えは CP-M5a-P。`docs/research/evidence/m5a-p/P1.md`): 形は描き直しでなく 2 段で、2 段は Smithay の `render_frame` の中にある(面の割り当てとフレーム全体の TEST が先、残りの要素での primary の描画が後。取れなかったカーソルは同じ描画に入り、`draw` がタイルに描く)。Smithay の patch は要らない。kokeWM の側は (1) プレーンを望むフレームだけ `Kind::Cursor` と storage(望まないときの `Cursor` は Smithay が overlay に試す)、(2) 望むフレームは `show_cursor(None)`(描かずに見せない。プレーンが取ったときの二重と古い位置の残りを防ぐ。描かずに見せるのが要る埋め込みのキャプチャでは望まず、後処理は印が毎フレーム全面を損傷にするので、取れなかったカーソルはいつも描かれる)、(3) 望みが変わったら `CursorIdentity` の commit を進める。「プレーンが取れた ⇔ タイルを描かず encode がタイルを読まない」はこれで守られる。描き直しは捨てる描画と全面の描き直し(Smithay の損傷の履歴が 1 つの提示の 2 回の描画で崩れるので年齢を忘れる)を足すので採らない。プレーン ↔ primary の移りのフレームは、Smithay の損傷の追跡が要素の前からの番号を比べるため全面(と残りのバッファの追いつき)になる(どちらの形でも同じ)。Smithay の結果は取れなかった点を言わないので、patch なしの点は `Unknown`。休みの鍵は C1 で決める(推奨: 直近 10 フレームに `NotTaken` が 2 回)。
   - 不変条件(L2): 見えるカーソルは、どのフレームでもちょうど 1 回見え(プレーンかタイルのどちらか)、消えず、持続のシーンに入らない。プレーンが取れた ⇔ その出力のそのフレームでタイルを描かず encode がタイルを読まない。プレーンのカーソルだけが動いたフレームは GPU に submit しない(`gpu_work: None`)。
   - 後処理の間もプレーンを望んでよい(タイルのカーソルも歪めないので見え方が同じ。J-1336)。出力をまたぐカーソルは出力ごとのプレーンと画像で、片方が HDR ならそちらだけ合成。
   - ADR-010 決定 7 の「カーソルがプレーンならタイルを使わない」は「プレーンが取れたなら」と読む。ADR-009 の M2 の追記の 2(カーソルプレーンの経路は M5)はこの決定で閉じる(SDR はプレーン(取れたとき)、HDR は合成)。

9. **キャプチャと lock**(3 の 10。12 の 7)。
   - その出力のフレームに相乗りするキャプチャ(出力と領域の源、撮り)があれば、primary と overlay の旗を立てない(ADR-010 決定 2、設計書 §6.5)。窓の源(窓の素の層とオフスクリーンから描く)は数えない: 出力の絵を読まないので、スキャンアウトでも中身が正しい(J-1333。窓の層のパスが読むバッファは M4 の待ちの入力の保持が持つ)。
   - 埋め込みのモードのキャプチャがある間は、その出力のカーソルを合成に戻す(タイルを描く)。メタデータと隠すモードではプレーンのまま。
   - 注(2026-11-26、M8 の普段使い。judgment-log 140 章、ADR-010 の追記「M8 の普段使いの画面共有のポリシーのカーソル」の 5): `[capture] policy_cursor = "embed"` で、最後に Encode を返した乗りがポリシーのカーソルを埋め込んだ出力のメタデータのキャストは、埋め込みのモードのキャプチャと同じに数える(`capture_on_output` が Embedded。カーソルは合成)。埋め込まない乗りが Encode を返すと、前のとおりプレーンを許す。
   - lock の間はクライアントの窓の surface を候補にせず、lock の面だけを許す(全画面の lock の面はスキャンアウトしてよい)。overlay は止め、カーソルはテーマのカーソルでプレーンを望んでよい。

### スキャンアウトしたバッファ

10. **スキャンアウトしたクライアントのバッファは状態で持ち、証拠で退かせる**(3 の 8、3 の 9、4.5。PR-03、PR-05)。
    - `app::scanout_holds` は出力ごと・プレーンごとに、`Preparing`(draw で取れた)→ `Queued(FrameId)` → `OnScreen(FrameId)` → 退役と、`Unknown(FrameId)`(`abandon_flip` の後)を持つ。移りは表 3.2(19 の事象 × 4 つの状態)。
    - 退役の証拠は `ScanoutRetirement::ReplacedBy(FrameId)`(同じプレーンを別のバッファか合成で置き換えたフレームのフリップを見た)と `Disabled`(その CRTC を消す commit が済んだ、装置を閉じた)の 2 つだけ。色の切り替えのブロックする commit(`ColorWriter`)はコネクタと CRTC の色の属性だけを書き、プレーンの FB を替えないので証拠にならない。切り替えはその前に黒のフレームのフリップを待つ(`KC/output/color_switch.rs`)ので、普通はそのフリップが `ReplacedBy` になる(J-1338)。KMS に届かなかった `Preparing`(queue の断り、queue しなかった draw)は証拠なしで落とす。`Unproven`(`abandon_flip`、断られた消しの commit、遅れて来る古い事象、pause の間、`LostUnproven`)は持ち続ける。
    - 保持は `Buffer` の写しを持つだけで、自分で release も release point の signal もしない。`wl_buffer.release` と release point は、Smithay の frame の状態、`ClientBuffersInFlight`、ほかの出力の保持、M4 の層とスナップショットの待ちの入力、キャプチャの写しの**最後の 1 つ**が落ちたときに出る(ADR-021 決定 7、ADR-015)。
    - スキャンアウトの前に acquire が済んでいることは、今の dmabuf の blocker と syncobj の acquire の待ち(ADR-015 決定 9)が保証する。
    - 正常に消した後は `Disabled` で必ず回収する(census の `app.scanout_holds` が 0 に戻る)。作り直しでは触らない(KMS の側。ADR-021 決定 6)。
    - 注(2026-10-15、M5a の波 1 の H1。実装の形): `KC/app/scanout_holds.rs` の `ScanoutHolds<B = Buffer>`(1 つの出力に 1 つ)。退役の証拠は待っていたフレームのフリップ(そのフレームより前の項を面に関わらず全部 `ReplacedBy`)と `disabled`(全部を `Disabled`)だけで、待っていない ID のフリップは何もしない。面は項の印だけ。事象とメソッドの対応は m5a-tables 3.2 の注、判断は judgment-log 30.1(H1。J-1569–J-1584)。

11. **dmabuf feedback は資格と理由で選ぶ**(3 の 30。PR-10。表 3.4)。
    - 出力ごとに scanout の tranche(target の装置は primary の node、`TrancheFlags::Scanout`、formats は (primary か overlay の IN_FORMATS) ∩ (レンダラが sample できる dmabuf の formats) を形式と修飾子の組で)と render の tranche を作る。
    - surface ごとに、その primary の出力(`update_surface_primary_scanout_output`)で選ぶ: 方針で資格がない surface と候補でない surface には render だけ、取れた(`ZeroCopy`)か資格があって形式や修飾子で落ちた(`FormatUnsupported`、`ScanoutFailed`)surface には scanout の tranche を先に、`Skipped` は前のまま。送るのは選びが変わったときだけ。出力の移り、出力の消え、作り直しで選び直す。
    - render の formats は「レンダラが import できる dmabuf の formats」で、合成へ戻れる import の力を残す。

12. **primary と overlay の道の変化は描画の状態の明示の移り**(3 の 29、4.12。PR-09)。
    - `PlaneOutcome` の primary と overlay の取れた結果が前のフレームと違う出力では、次の合成のフレームの前に `invalidate_render_state(InvalidateReason::PlanePath)` を当てる(全面。ダメージを絞るのは後。m5a-plan 11 章)。カーソルのプレーン ↔ 合成はタイルの道なので、持続のシーンに触らない。
    - スキャンアウトが取れたフレームの後、永続のシーンの中身は「不明」と同じに扱う: capture-only の submit(ADR-010 の追記 M3 の C2 の 2。シーンの中身が不明なら capture-only はしない)が、スキャンアウトの間の古いシーンを encode しない(J-1334)。キャプチャはスキャンアウトを止める(決定 9)ので、相乗りのキャプチャの最初のフレームは全面の合成になる。
    - 注(2026-11-26、M8 の普段使いの H3。judgment-log 143.3、143.6 の J-11096): 「不明と同じに扱う」のは、スキャンアウトが取れた道に変わってから次の全面の描き直しまで(この項の無効化)。primary の面がクライアントのバッファを見せる間は GPU の仕事がないので不明のまま。オーバーレイが残る間は、その描き直しの後シーンはわかっていて、オーバーレイの要素はシーンにない: 不透明な要素の下は Smithay の stand-in が透明に消す(Smithay の patch 17。ADR-002 の追記。前はその描き直しが coverage の検査で落ち続け、9 回目でセッションが終わった)。後のフレームも damage と stand-in の主張の交わりを消す。capture-only がそれを読まないのは、出力に乗るどのキャプチャもオーバーレイを先に止める(決定 9)から: stand-in が去り、要素が新しい要素として戻るので、キャプチャのフレームは描かれ、要素を描く(L2 の留め `app::output_planes::tests::a_capture_of_a_video_on_its_overlay_rides_a_frame_that_draws_the_video`)。キャプチャがオーバーレイを止めない変えは、この読みを先に変える。

13. **presentation**(3 の 31、3 の 32、4.13。PR-13、PR-17)。
    - `ZERO_COPY` は、そのフレームでスキャンアウトが取れた surface の feedback にだけ付ける(出力のフレームに 1 つの旗をやめる)。
    - `presentation::Shown.refresh` を `Fixed(d) | Variable(min) | Unknown` にし、`frame_shown` は Smithay の `Refresh::fixed`、`Refresh::Variable`、`Refresh::Unknown` を選ぶ。VRR が確か(決定 15)な間は `Variable(最も短い間)`。Smithay は wp_presentation の v1 のクライアントに `Variable` を refresh 0 で送る(`SU/wayland/presentation/mod.rs:262-272`)。

### VRR

14. **VRR の範囲は EDID から、出所の条件を満たすときだけ読む**(3 の 13。PR-13)。
    - (a) EDID 1.4 以上で base block の continuous frequency の旗が立ち、範囲の記述子(0xFD)があるとき(offset の旗を当てる。kernel の `drm_get_monitor_range` と同じ条件と読む。V1 の始めに kernel の源で確かめる)、(b) DisplayID 1.3 / 2.x の adaptive-sync の block。長さ、拡張の数、範囲の逆転、モードの refresh を下回る最大、矛盾する範囲を断る。checksum は今の規則のまま(`KC/backend/tty/edid.rs:39-44`)。
    - `VrrRange { min_hz, max_hz, source: Edid14Range | DisplayIdAdaptiveSync }`。有効な最大は min(範囲の最大, モードの refresh)。vrr_capable なのに読めなければ VRR をしない(WARN 1 回)。LFC は作らない。
      - 注(2026-10-15、V1): 作った(`backend::tty::edid::vrr`)。(a) の条件はカーネルの源で確かめ、range limits only の種類と CTA の拡張の記述子を足した。(b) は Adaptive-Sync のデータブロック(tag 0x2B)の native panel range。m5a-plan 3 の 13 の注。

15. **VRR の切り替えは非 modeset だけの操作で、状態は 4 段**(3 の 14、4.6。PR-04、PR-11。12 の 17。表 4.4)。
    - Smithay の patch で `DrmSurface::try_vrr_without_modeset(value) -> Result<VrrTry, Error>` を足す(P2): 非 modeset の TEST_ONLY だけを試し、通れば `pending.vrr` だけを変え(`current` は次の commit が通ったとき)、断られれば何も変えず modeset を予約しない。`current != pending` なら試さず `Busy`。commit が断られたら `pending.vrr` を戻す。ADR-002 の patch の一覧に足す。
      - 注(2026-10-15、P2 で作った。patch 13。ADR-002 の追記「M5a の P2 の patch 13」): TEST は今の状態の上の CRTC の属性だけ(ACTIVE と VRR_ENABLED)。断りは `EINVAL` だけを `Refused` にし、ほかの errno(`EACCES` など)は誤り(どちらも何も変えない)。用意した値は `commit_pending` を真にせず、次の page flip(ALLOW_MODESET なし)が運び、それが通ったときに `current` になる。運んだフリップか commit が落ちたとき、`reset_state`(resume)と `clear`(DPMS の消し)のときは `pending.vrr` を戻す。kokeWM の継ぎ目は `output::vrr::VrrSwitch::try_vrr`(`ScanoutChain` の外の trait。V2 が呼ぶ)で、`KmsScanout` と `FakeScanout` が実装する。
      - 注(2026-10-15、CP-M5a-P の直し P1-1。ADR-002 の追記「M5a の P2 の patch 13」の 2 の注): 用意した値が運ばれるのを待つ間に描いたフレームは、面の変化がなくても空にならない(Smithay の `render_frame` が前の面のまま page flip するフレームを作り、`SKIP_CURSOR_ONLY_UPDATES` もカーソルだけの更新を間引かない)。静止画面でも、VRR の値だけが変わるフレームのフリップが値を運び、`applied_vrr` が確かになる。決定 16 の普通の抜け(静止画面のことが多い)と、決定 17 のカーソルの間引きの下の抜けも届く。そのため `try_vrr` は描画(`render_frame`)の前に試す(追記「CP-M5a-P」の 3)。
      - 注(2026-10-15、CP-M5a-P の直しの P3-2。V2 の必須の規則): 用意した値を運ぶのは page flip だけで、ダメージのない出力は何も queue しない(Smithay の `EmptyFrame`、`DrmPresenter::present` の `Skipped`)。だから方針は chain の `try_vrr` を直に呼ばず `DrmPresenter::try_vrr` を通す。これは次のフリップが書く値(`VrrSwitch::next_vrr`)を変える `Prepared` で `composite_next` を立て、次の present がダメージなしでも全面の合成のフレームを queue する。呼び手は `Prepared` でその出力のフレームを求める(V-E5 の後。運ぶものがなければ `Skipped`)。費用は切り替えごとに全面の合成 1 回と、age を忘れたほかの回りのバッファの全面の追いつき。期限で切った VRR が止まった画面で点いたまま残る穴(最小のリフレッシュで動くパネル、報告と画面の食い違い)を閉じる。L2 は `output/drm/tests/vrr.rs`。
      - 注(2026-10-15、統合。J-1565): P1-1 と P3-2 は同じ穴(ダメージのない出力で用意した値が KMS に届かない)の 2 つの直しで、両方を入れた。P1-1 の後は、方針が求めたフレームは面の変化がなくても空にならず、前の面のままの page flip が GPU の仕事なしに値を運ぶので、`DrmPresenter::try_vrr` の全面の合成は値を運ぶには要らない保険になる(費用は切り替えごとの全面の合成と追いつき)。外すかは V2 が S9-2 の測りで決める。どちらでも、呼び手が `Prepared` でその出力のフレームを求める規則は変わらない。
    - 状態は `desired_vrr`(モード、禁止、debounce を当てた望み)、`prepared`(試しが通った値)、`queued`(その値を運ぶ commit の `FrameId`)、`applied_vrr`(そのフリップを見た。確か)。時計、presentation、カーソルの間引きは `applied_vrr` だけを読む。`abandon_flip` の後は次のどのフリップでも確かになる(`page_flip` はいつも `current.vrr` を書く)。
    - 切り替えに modeset が要ると分かった出力(K0 か実行時の初回)は「切り替えられない」と記録し、12 の 4 の落ち先(推奨: Always。構成の modeset のときに VRR を入れたまま)に移る。構成の modeset(起動、モードの変更、色の変更)の終わりの状態には `desired_vrr` を含める。色の commit は VRR_ENABLED に触れないので、済んだら読み戻しと `applied_vrr` を照らす。
    - ADR-008 決定 1 の「VRR は M5 が `use_vrr` で」は、この非 modeset だけの操作に改める(ADR-008 の追記で閉じる)。

16. **OnDemand のきっかけと禁止は app で決め、`output` で debounce する**(3 の 15。12 の 5。表 4.1–4.3)。
    - モードは `off`、`on-demand`(既定)、`always`。vrr_capable が 0 か範囲がない出力は設定に依らず切。
    - きっかけ: いちばん上に見えている窓が全画面、フォーカスのある窓が `[[vrr.rule]]` の on に合いその出力に見えている、フォーカスのある窓が content-type `game` でその出力で全画面か最大化。`[[vrr.rule]]` の off が先に勝つ。
    - 禁止(出力が止まっている、セッションが非 active、lock、色の移り、概観): すぐ抜け、debounce も cooldown も通らない。普通の入りはすぐ(前の抜けから 1 秒の cooldown の中なら終わりに)、普通の抜けは偽が 500 ms 続いたら。
    - content-type は Smithay の `wayland/content_type` の global を足して読む(bdf5e81 にはない)。

17. **カーソルの間引きは確かな VRR の出力だけ**(3 の 16。12 の 6。表 4.5)。`cursor_throttled` = `applied_vrr` かつ中身が VRR の rate で動いている(`content_requests_vrr` が真か、モードが `always` で直近 1 秒に中身のフレームがある)。その出力のカーソルだけの更新は、次の中身のフレームか、最後のフリップ + 応答の最大の待ち(既定は範囲の最も長い間)まで遅らせる: プレーンなら `SKIP_CURSOR_ONLY_UPDATES` と遅れの commit、合成なら描き直しのタイマ。パネルの rate が跳ねないことは保証でなく S9-2 で測る。

### KMS の操作と構成

18. **装置ごとの KMS の操作は 1 つの順に並べ、構成の世代を持つ**(3 の 28、4.11。PR-07。表 5.3 の `KmsOrder`)。
    - `KmsOrder`(app の `tty/kms_order`)は装置ごとに 1 つで、フリップ、VRR の試し、色の commit、DPMS、構成の TEST と当てを並べる。待っているフリップのある CRTC に触る操作は、そのフリップの後に回る(今の `when_idle` を装置に広げる)。構成の TEST と当ては全部の CRTC のフリップが済んでから続けて行い、間に別の操作を入れない。
    - 構成の世代は hotplug、VT の pause と activate、色の確かな変化、構成の当てで進み、古い世代の準備(`Prepared`、`VrrTry`)は使わずに準備し直す(`Stale`)。
      - 注(2026-10-15、X0): 作った(`app::tty::kms_order`。結線は V2、X1、X2)。TEST と当ては 1 つの番で、求めてから終わりまで装置を握る。m5a-plan 4.11 の注。
      - 注(2026-10-15、X1): 提示、DPMS の消し、構成の番が順を通る。同期の構成(`configure_outputs`)はフリップ待ちを待てないので `configure_now` ですぐ番を取り、当ての入口で世代を照らす(`before_apply`)。色の切り替えは提示部の `when_idle`(同じ CRTC ごとの規則)のまま。追記「M5a の波 3 の X1」。

19. **構成の TEST は当てと同じ準備を使う**(3 の 21、3 の 22、4.8。PR-06。12 の 18)。
    - `OutputConfiguration { prepare / test / apply }`: `prepare` が候補の構成から head ごとの CRTC とプレーンの割り当て、`ScanoutFormat::of` と同じ規則の形式と修飾子、その形式と修飾子で確保した最初の swapchain のバッファと FB、MODE_ID と HDR_OUTPUT_METADATA の blob、構成の世代を作る。`test` が全部の head の終わりの状態を純粋な `AtomicPlan`(属性の表で「書く / 今の値を保つ / なければ断る」)に組み、1 つの TEST_ONLY | ALLOW_MODESET で試す。`apply` は同じ準備を消費して、今の head ごとの順(消してから 1 つずつ。ADR-019 決定 3)で当てる。
    - カーソルと overlay のプレーンは終わりの状態で使わない(当ての後の最初のフレームは合成で、プレーンはその後に Smithay が試す)。規則の拒否(`hdr_max_refresh_hz`)は TEST の前のまま。
    - 保証は「TEST の時点で同じ終わりの状態が受け入れられた」。TEST は資源の予約でないので、当ての途中の失敗は `ApplyError { head, stage }` で返り、今の head ごとの戻しを試し、戻しの失敗は `RollbackFailed` でログと `kokectl` に出る。断られたら、どの head も消さず modeset もせずに理由を返す。`kokectl` と M6 の求めには断りを返し、起動と hotplug で断られたときは WARN と今の head ごとの道で続ける。
    - P3 で準備の共有が Smithay の `DrmCompositor::new` と合わなければ、m5a-plan 2.3 の止める点で聞く(案: 保証を「同じ形式と修飾子と大きさの FB で TEST した」に下げる)。
      - 注(2026-10-15、P3 の結論。決定の文の書き換えは CP-M5a-P): 合う。準備した最初の BO は allocator の包み `PreparedFirst` で `DrmCompositor::with_format` に渡し、Smithay の patch は要らない。保証は下げず、「同じ終わりの状態(同じ BO の primary の FB)が受け入れられた」。違うのは Smithay が同じ BO に作り直す FB の ID だけ。`docs/research/evidence/m5a-p/P3.md` の 5–7
    - 使い手: `TtyConfigurator` の当ての最初、`kokectl output test`、M6 の wlr-output-management の `test`。
      - 注(2026-10-15、X1): 作った(`app::tty::outputs::configuration`、`backend::tty::device_test`、`output::drm::prepared`)。使い手への結線は X2。追記「M5a の波 3 の X1」。

### デバイスロストと運用

20. **M5a は Vulkan の側に新しい持ち主を足さない**(3 の 23、4.9。PR-18)。
    - 新しい持ち主(カーソルの BO、スキャンアウトしたバッファの FB と保持、TEST の準備、推定の窓、VRR の状態、feedback の表、表示のフレームの ID)は KMS の側(ADR-021 決定 6 で作り直しを越える)か CPU で、m5a-plan 4.9 の表のとおり作り直しで解ける。
    - 面の決定は作り直しをまたいで持ち越さない。作り直しの後の各 head の最初のフレームは合成(決定 2)。
    - 規則は「Vulkan の復帰だけを理由にした modeset を足さない」: VT、DPMS、resume の modeset は、同じ操作のロストなしの回と同じ数なら可。注入は IPC の道で 6 つの点(表 5.3 の (5))。census(保持、FB、カーソルの BO、DRM と dmabuf の fd)は 20 回の作り直しで頭打ち。

21. **見える化**(3 の 25): `kokectl debug frames` に `FrameId` と GPU の仕事の有無、面の望みと取れた結果(primary、overlay の取れた数と望んだ数、カーソルと理由と `NotTaken` の点)、候補の理由、VRR の 4 段、推定と類と描き始めの理由。`kokectl output status` に VRR のモード、確かな状態、範囲と出所、カーソルプレーンの大きさ。`kokectl output test <構成>` と `kokectl output vrr <出力> <モード>`。bdf5e81 の `debug frames` は GPU のパスの時刻と予算で戻した効果だけ(`crates/koke-ipc/src/reply.rs:114-150`)で、要素の種類の列はない。

22. **K0 の探りと S9a の結果は、この ADR の追記で決定に返す**(3 の 24): DP-2 の VRR_ENABLED の切り替えが非 modeset の TEST で通るか(決定 15)、カーソルプレーンの SIZE_HINTS と 64、128、256 の ARGB8888(決定 8)、primary の FB を替える非 modeset の TEST、overlay の TEST、今の 3 出力の構成の装置全体の TEST と属性の名残(決定 19)、IN_FORMATS の修飾子(CCS。決定 11)。

## 検討した代替案

- **面の決定を `ScanoutChain` か Smithay に任せる**(旗をいつも全部立てる): 方針(キャプチャ、lock、色、効果)と理由がコードのあちこちに散り、総当たりで試せない。純粋な `output::planes` にした。
- **望む道を取れた道と見なす**(旗が立てば取れたとする): Smithay のカーソルの割り当ては claim、確保、export、写し、TEST のどこでも落ちる。落ちたフレームでカーソルが消えるか、タイルとプレーンで二重になる(PR-02)。
- **カーソルが取れなかったフレームは 1 フレーム遅れて合成で出す**: そのフレームでカーソルが消える。P1 で同じ提示の前に戻せないときだけの案(m5a-plan 2.3)。
- **スキャンアウトしたバッファを「次のフレームで放す」**: `abandon_flip`、断られた commit、pause、ロストで見えているバッファを放し、クライアントが書き換えた画素を表示しうる。証拠で退かせる(PR-03)。
- **保持が自分で release と release point を出す**: ほかの使い手(別の出力の合成、M4 の層、キャプチャ)が読む間に release しうる。`Buffer` の最後の写しの規則に任せる(PR-05)。
- **窓の源のキャプチャもスキャンアウトを止める**(m5a-plan 3 の 10 の文の広い読み): 窓の源は出力の絵を読まないので、止める理由がない。全画面の窓の共有(よくある使い方)でスキャンアウトの得を失う(J-1333)。
- **Smithay の `use_vrr` をそのまま呼ぶ**: 非 modeset の TEST が断られると modeset の TEST に進んで状態を変え、OnDemand の切り替えのたびに約 3 秒黒くなりうる(PR-04)。kokeWM の側で先に非 modeset の TEST を試す案(12 の 17 の (b))は、Smithay の TEST が別の理由で落ちると modeset の道に進むので保証が弱い。
- **VRR の望みを時計が読む**: 試しの断り、待っているフリップ、色の切り替えとの競りで、時計と KMS が食い違う(PR-11)。
- **構成の TEST を仮の FB と最大のカーソルで組む**(第 0 版): TEST と当てが違う FB と修飾子を使い、M6 の「通った構成は当たる」を守れない(PR-06)。
- **vkms で本物の割り当てを試す**: i915 と違うプレーンと制約で、root の操作が要る(12 の 12)。

## 結果

- 良い点
  - 方針は 1 つの純関数と 2 つの表で、総当たりと文字のゴールデンで変化が見える。取れた道を読むので、カーソルの二重と消え、早い release を型と L2 で防ぐ。
  - GPU の仕事のない提示(カーソルだけ、全画面のスキャンアウト)が、presentation、frame callback、fifo、stats、作り直しの見張りを進める。
  - VRR の切り替えで modeset をしないことが Smithay の patch と FakeKms の L2 で閉じる。落ち先も 1 つの規則。
  - 構成の TEST が M6 の wlr-output-management の `test` と ADR-019 の帯域の拒否の穴を閉じる。
- 悪い点・影響
  - P0 は提示、presentation、時計、起床、ロストの全部の backend に及ぶ(m5a-plan 8 章)。
  - Smithay の patch が 1 つ増え、上げのたびに当て直す(ADR-025)。
  - スキャンアウトの出入りのたびに全面の合成を 1 回する(4.12。後でダメージを絞る)。
  - カーソルがプレーン ↔ primary を移るフレームも全面の合成になる(Smithay の損傷の追跡が要素の前からの番号を比べる。1 回だけの断りで約 3 回。CP-M5a-P の追記の 2)。
  - 本物の割り当ては KMS なしで試せず、偽物は kokeWM の方針と結線だけを模す。証拠は S9a と S9 の取れた面の列。
  - 10 ビットの SDR、HDR、YUV の出力とクライアントは、M5a ではスキャンアウトしない。
- この ADR の範囲外
  - 予測の描き始めの推定、目標、計画し直し(ADR-006 の追記 M5a の波 0)。HDR、10 ビット、YUV の直接スキャンアウトと HDR のカーソルプレーン(M5b)。ソフトの LFC、underlay、ブラーと重なる要素(m5a-plan 11 章)。M6 のデコレーションカーソル(置き換えの間はその出力でプレーンを使わない。`FrameFacts.cursor` に足す余地を残す)。

## 追記: CP-M5a-P(2026-10-15。P0–P3 の結論)

P の波(P0 の実装、P1 と P3 のスパイク、P2 の Smithay の patch 13)の後のチェックポイント。決定 2、8、15、19 の下の注(2026-10-15)をこの ADR の決定の形として受け入れる。決定の番号と範囲は変えない。記録は `docs/research/evidence/m5a-p/P1.md`、`P3.md`、m5a-plan の頭の 2026-10-15 の追記「CP-M5a-P」、判断は judgment-log 28 章(J-1437–J-1502、統合と CP-M5a-P は 28.5)。

1. **決定 2(P0)**: 実装の形は注の (1)–(7)。`OutputPresenter` の継ぎ目(M1a の段 0 から固定)は `PresentOutcome::Queued(PresentedFrame)` と既定の `composite_next` に変わった(4.10 が求めた変更として受け入れた)。`PresentedFrame` の `planes` は D1 が足し、`KmsScanout` の `rendered`(primary のバッファの点の比べ)は D1 が Smithay の primary の要素の結果に替える。
2. **決定 8(P1)**: 「同じ提示の前に合成に戻す」は Smithay の `render_frame` の順(面の割り当てとフレーム全体の TEST が先、残りの要素での primary の描画が後)でそのまま成り立ち、Smithay の patch も描き直しも要らない。kokeWM の側の規則: プレーンを望むフレームだけ `CursorElement` が `Kind::Cursor` と storage を返し、`show_cursor(None)` にし、望みが変わったら `CursorIdentity` の commit を進める。`NotTaken` の点は Smithay が言わないので M5a では `Unknown`。続けて落ちる出力の休みは「直近 10 フレームに `NotTaken` が 2 回」で 10 フレーム(J-1337 の「同じ点で続けて」を置き換える。C1 で実装)。プレーン ↔ primary の移りのフレームは全面の合成(と残りのバッファの追いつき)になる。これは「結果」の悪い点に足す(S9-1 で数え、多ければ Smithay の placeholder の patch。m5a-plan 11 章)。
3. **決定 15(P2)**: 非 modeset の試しは Smithay の patch 13(`try_vrr_without_modeset`、`VrrTry::{Prepared, Refused, Busy}`)。TEST は CRTC の属性だけ、断りは `EINVAL` だけ、用意した値は次の page flip(ALLOW_MODESET なし)が運び、それが通ったときに `current` になる(計画の「次の commit」を細かくした)。V2 は `try_vrr` を `render_frame` の前に試し(後に試すと、面と一緒に TEST していない値をフリップが運び、ほかに変化のないフレームは空になって値を運ばない。前に試せば VRR だけのフレームも空にならない。CP-M5a-P の直し P1-1)、光らせる modeset と構成の modeset の中では `use_vrr` を使う(消えた CRTC では `Busy`)。方針の口は `DrmPresenter::try_vrr` で、値を変える `Prepared` は次の present に全面の合成のフレームを queue させ、呼び手はその出力のフレームを求める(ダメージのない出力でも値が届くため。決定 15 の注「CP-M5a-P の直しの P3-2」)。patch 13 は ADR-002 決定 4 のユーザーの承認待ち。
   - 注(2026-10-15、M5a の波 2 の V2 の見直し。cp-m5a-p-review の P3-1): 「前に試せば面の TEST が新しい値を含む」は、Smithay がそのフレームの面を TEST するときだけの話である。Smithay は互換の面のフレームとカーソルを動かすだけのフレームでは TEST を飛ばし、その判定は VRR を見ない(比べる前の状態はカーネルの今の状態で、CRTC だけの TEST もそれに対してする)。TEST されていない組み合わせを KMS が断っても、フリップが落ちて値が戻るだけ(V-E8)で、V2 は値を運ぶフレームが 2 回続けて断られたらその head の試しを休む(J-1813)。kokeWM は今カーソルの面を使わない(`Planes { cursor: Vec::new() }`)ので、L2 は組み合わせを「画面を変えるフレーム」で写した(偽物の `refuse_vrr_with_changes`)。また「値を変える `Prepared` は次の present に全面の合成のフレームを queue させ」は V2 が外した(J-1804。追記「M5a の波 2 の V2」の 3)。
4. **決定 19(P3)**: 構成の当ては準備した最初の BO を allocator の包み `PreparedFirst` で `DrmCompositor::with_format(準備の fourcc, [準備の修飾子])` に渡す(patch なし)。保証は「TEST した同じ BO の primary の FB が当たる」のままで、違うのは Smithay が作る FB の ID だけ。`Handed` が偽なら当ては `ApplyError`。`prepare` は修飾子の列を primary の IN_FORMATS と交えてから GBM に渡す。`Prepared` は wlr-output-management の `test` と `apply` の間で持ち越さない。

## 追記: M5a の波 1 の D1(2026-10-15。望む道と取れた道の型、KMS のプレーン、FakeScanout の面の模型)

決定 2、7 の実装の形(判断の記録は judgment-log の 30.2、J-1585–J-1604)。決定の番号と範囲は変えない。

1. **語彙**(決定 3、7): 望む道の `PlaneFlags { primary, overlay, cursor, skip_cursor_only_updates }`(`COMPOSITE` が既定)と、取れた道の `PlaneOutcome { primary: Composited | Scanout(ScannedOut), overlays, cursor: CursorOutcome, elements: Id → ElementOutcome }` は新しい `KC/output/scanout_planes.rs` に置いた(方針の `output::planes` とチェーンのどちらの実装も知らない)。Smithay の型は要素の `Id` とクライアントの `Buffer` だけ。カーソルの結果の名は `NotOffered`(見える `Kind::Cursor` がない)、`Composited`(旗がカーソルプレーンを許さなかった)、`OnPlane`、`OnOverlay`、`NotTaken(点)`(表 3.1 の注)。
2. **決定 2 の改め**: 取れた結果は `PresentedFrame` に入れず、`PresentOutcome::Queued(PresentedFrame, PlaneOutcome)` と `FrameOutcome::Queued.planes` で 1 回だけ渡す。`PresentedFrame` は提示部の保留と最後のフレーム、作り直しの見張り、`RecentFrames`、presentation が写して持つ `Copy` の札で、クライアントの `Buffer` を入れるとそのどれもが隠れた保持になる(決定 10 の「保持は `ScanoutHolds` だけ」)。フリップと諦めで要るのは ID だけ(m5a-plan 4.2 の 8)。
3. **決定 7(チェーン)**: `ScanoutChain::draw(r, elements, PlaneFlags)`、`DrawnFrame.planes`。提示部の `Commit` はフレームの `PlaneFlags`。作り直しの後の合成の強いは、GPU の仕事のあるフレームを queue するまで `forget_contents` と `PlaneFlags::COMPOSITE` で描くこと(`ScanoutChain::composite_next` は消した。J-1441 の (c))。`KmsScanout` は面の CRTC の全部のカーソルと overlay のプレーン、カーソルの BO の GBM、`NodeFilter::Node`(`linux-dmabuf` の main device)で作り、旗を `frame_flags` で Smithay の `FrameFlags` に写し(`ALLOW_PRIMARY_PLANE_SCANOUT_ANY` は立てない)、取れた結果を `RenderFrameResult` から作る。primary がクライアントのバッファのフレームは GPU の仕事がなく(`rendered` は偽)、sync は signaled、needs_sync は偽。swapchain のフレームの `rendered` は点の比べのまま(Smithay の結果は描いたかを言わない)。本番の呼び手は方針の結線(C1、D3)まで `PlaneFlags::COMPOSITE` を渡すので、画面は M5a の前と同じ(Smithay の Full の commit がカーソルと overlay のプレーンを消して書くのだけが違う。S9a、S9-1 で見る)。カーソルの BO とクライアントのバッファの FB は KMS の側で、GPU の作り直しは触らない(決定 20、ADR-021 決定 6)。
4. **決定 7(偽物)**: FakeScanout は力の表 `FakePlanes { primary, overlays, cursor }`(既定はなし)と前から順の小さな規則で取れた結果を作り、`refuse_next(PlaneRefusal::{Primary(理由), Overlay(理由), Cursor(点)})` と `set_skipped(ids)` を注入でき、描きごとの旗を `drawn_flags()` に記録する(`try_vrr` の記録は P2 の日誌 `TtyEntry::TryVrr`)。フレームはスキャンアウトしたクライアントのバッファをフリップで置き換わるまで持つ(Smithay の frame の状態と同じ)。P0 の `change_planes_only` と P1 の `CursorPlane` はこれに置き換えた。注(2026-10-15、CP-M5a-1 の C2-2 と C2-3): 偽物は Smithay の遮りの切り(前の見える要素の不透明な領域の和で隠れる要素を `Skipped`)を割り当ての前にし、primary に断られた最後の要素にも overlay を試す。どちらも Smithay の順の事実で、割り当ての写しではない(面の力と断りは表と注入のまま)。
5. **見える化**(決定 21 の一部): `kokectl debug frames` の行に `FrameId` と GPU の仕事の有無(`GpuTime::NoWork`)を足し、GPU の仕事のないフレームも出す。面の望みと取れた結果の列は D3。
6. overlay のプレーンの pixel blend mode(m5a-plan 4.5 の KMS の側、3 の 3)は D5 に回した(Smithay は書かない。カーネルの既定は Pre-multiplied)。

## 参照

- [M5a 実装計画](../design/m5a-plan.md)(1.1、1.4 と 2026-10-14 の注、2.1、2.3、3 章、4 章、6.2、7 章、10 章、12 章)、[M5a の表](../design/m5a-tables.md)(案)
- [設計書 §2.1、§6.5、§6.9、§8](../design/architecture-proposal.md)、m3-plan 13.2、m4-plan 7.3
- コード(bdf5e81): `KC/output/drm.rs`、`KC/output/drm/kms.rs`、`KC/output/presenter.rs`、`KC/output/render_state.rs`、`KC/app/presentation.rs`、`KC/app/tty.rs`、`KC/app/tty/wake.rs`、`KC/app/tty/outputs.rs`、`KC/app/recovery.rs`、`KC/app/frame_times.rs`、`KC/app/in_flight.rs`、`KC/app/dmabuf.rs`、`KC/capture/sink.rs`、`KC/app/effects/post.rs`、`KC/elements/cursor.rs`、`KC/elements/image.rs`、`KC/elements/scene.rs`、`KC/backend/tty/edid.rs`、`KC/backend/tty/kms.rs`、`KC/backend/tty/color.rs`、`KC/config/mod.rs`、`KC/testkit/fake_scanout.rs`、`KC/testkit/fake_tty.rs`、`crates/koke-render/src/frame.rs`、`crates/koke-render/src/pass_times.rs`、`KCO/output.rs`、`SU/backend/drm/compositor/mod.rs`、`SU/backend/drm/surface/atomic.rs`、`SU/backend/renderer/element/utils/wayland.rs`、`SU/wayland/presentation/mod.rs`
- ADR-002、ADR-006(追記 M5a の波 0)、ADR-008、ADR-009、ADR-010、ADR-011、ADR-015、ADR-016、ADR-019、ADR-020、ADR-021、ADR-025、ADR-027
- 判断: `docs/design/judgment-log.md` の 25.1(M5a の波 0。J-1330–J-1350)、28 章(P0–P3 と CP-M5a-P。J-1437–J-1511)、30.2(波 1 の D1。J-1585–J-1604)

## 追記: M5a の波 1 の統合(2026-10-15)

波 1(H1、D1、D2、V1 → X0)を 1 つにしたときに決めたこと(判断は judgment-log 30.6)。決定は変えない。

1. **望む道の型は 1 つ**(決定 7): 面の方針(`output::planes::decide`。D2)が返す `PlaneFlags` と `NotTakenAt` は、chain が受ける `output::scanout_planes` の型そのもの(D1)。D2 が別に定めた同じ形の型は消した(J-1673)。望みはそのまま `ScanoutChain::draw` の旗になり、取れた道は `PlaneOutcome` から読む。
2. **合成の強い**(決定 2): 作り直しの後と `DrmPresenter::try_vrr` の値を変える `Prepared` の後の全面の合成は、提示部が `forget_contents` と `PlaneFlags::COMPOSITE` で描く(D1 の J-1589)。どの要素も面に出さないので、直接スキャンアウトの間も合成のフレームになる(CP-M5a-P の CP の見直しの D1 への条件)。
3. **VRR だけのフレーム**(決定 15): FakeScanout は、用意した VRR が待つ間は D1 の primary のスキャンアウトの道も含めて空のフレームにしない(Smithay の patch 13 の `crtc_change` と同じ。J-1674)。

## 追記: M5a の波 2 の C12(2026-10-15。カーソルプレーンの要素、戻り、休み、カーソルだけのフレーム)

決定 8、9 の実装の形(判断の記録は judgment-log の 32 章、J-1720–J-1736)。決定の番号と範囲は変えない。

1. **差し出しの源は 1 つ**(決定 8): フレームがカーソルをプレーンに差し出すかは、`OutputRenderState::present` の commit が言う(`CursorPlaneOffer`。DRM の提示部の `PlaneFlags.cursor`、ネストと headless は偽)。旗と要素の `Kind::Cursor` が食い違うことはない。カーソルを埋め込むキャプチャ(`CaptureEncode.cursor`)が相乗りするフレームは、旗によらず差し出さない(決定 9 の 2 つ目の守り。方針の `Capture::Embedded` と同じ行を render state も守る)。差し出すフレームは `show_cursor(None)`。
2. **要素**(決定 8): `CursorElement` は差し出すフレームだけ `Kind::Cursor` で、storage は 1 つの部品の画素: テーマの画像は `ImageElement::with_memory` の ARGB8888 の memory(`CursorIdentity` が画像ごとに 1 回作り、画素を写さずに持つ)、1 つの shm の cursor surface はそのバッファを丸ごと正立で 1 画素 1 物理画素に見せ、バッファが ARGB8888 で行が詰まっている(stride = 幅 × 4)ときだけ `Wayland(buffer)`。kokeWM は Smithay を `renderer_pixman` なしで使う(既定の features を切っている。`cargo tree` で確かめた)ので、カーソルのプレーンは Smithay の速い道 `copy_element_to_cursor_bo`(ARGB8888 の memory か shm、切り抜き・拡大・変換なし)だけで、描いて写す戻りはない。速い道が写すと誤った絵になるもの(木、拡大、切り抜き、変換)は storage を出さず、Smithay の写しが落ちて同じフレームで合成になる。`CursorIdentity` は差し出しの変化で commit を進める(P1 の 6 の 3)。
   - 注(2026-10-15、CP-M5a-2 の B1-1): 行の詰まりは `CursorElement::underlying_storage` の検査(`has_rows_packed_as_the_plane_copies_them`)。Smithay の `copy_element_to_cursor_bo` は src の stride が BO の stride と違えば 1 行に src の stride だけのバイトを写し、stride を検べない。幅 × 4 より長い stride の行の詰め物は見える画素になり、BO の stride より長い stride(shm の検査は stride ≥ 幅 × 4 とプールの大きさしか見ないので、16x16 に 1 MiB の stride は正しいバッファ)は BO の外を指し、コンポジタが panic する(どのクライアントでも起こせる)。詰まっていないバッファは storage を出さず、プレーンは取らず(`NotTaken(Copy)`)、同じ描画で合成になる。事実(表 2.2)は stride を読まないので方針は差し出す(J-1860)。Smithay の patch は足さない(ADR-002 の patch はユーザーの承認が要る)。FakeScanout の `copy_cursor_like_smithay` も詰まった行の shm だけを取る。J-1853 の結線より前か同時に入れること。
3. **源の事実**(決定 8 の D2 の注): `app::cursor::facts::cursor_facts(snapshot のカーソル, scale)` が表 2.2 の `CursorFacts` を作る。描き始めに `decide` を呼ぶ D3 がそれを `FrameFacts.cursor` に渡す。
4. **休み**(決定 8): render state の `CursorRest`。直近 10 の queue したフレームに `NotTaken` が 2 回で、次の 10 フレームは差し出さない(`OutputRenderState::cursor_rest()` → `OutputFacts.cursor_rest`)。モード、スケール、変換の変更で捨てる。取れなかった点を読む Smithay の patch は足さない(本番は `Unknown`)。
5. **カーソルだけのフレーム**(決定 8、17): プレーンのカーソルだけの動きは GPU の仕事のないフレーム(P0 の道)。`SKIP_CURSOR_ONLY_UPDATES` は方針の旗のまま鎖に渡り(`frame_flags` は D1 で済んでいた)、カーソルの位置だけのフレームは Smithay が空にする(FakeScanout に同じ模型を足した)。出力をまたぐカーソルは出力ごとの要素とプレーンと画像。
6. **偽物**(決定 7): FakeScanout の `copy_cursor_like_smithay(大きさ)` は、Smithay の速い道が写すカーソルだけを取り、ほかを `NotTaken(Copy)` にする(写しが要素の大きさであることも見る。Smithay は見ないが、違えば KMS で誤った絵になる)。`SKIP_CURSOR_ONLY_UPDATES` の模型(カーソルの位置だけが変わった面は、commit が要らなければフレームにしない)。
7. **残り**: 本番の呼び手はまだ `PlaneFlags::COMPOSITE`(D3 が `decide` を結ぶ)。`OutputFacts.cursor_plane` に鎖のカーソルの最大の大きさを渡す口(`KmsScanout` の `cursor_size`)は V2 の持ち物の `kms.rs`。`kokectl output status` のカーソルの列は V3、`debug frames` の `NotTaken` の数は D3。

## 追記: M5a の波 2 の D3 と D4(2026-10-15。primary の候補とスキャンアウトの結線、dmabuf feedback)

波 2 の作業者 2(D3 → D4)の実装の形。決定は変えない(判断は judgment-log 32.2 の「波 2 の作業者 D34」。J-1737–J-1762)。

1. **候補**(決定 5、表 1.3): 候補は、その出力でいちばん前の全画面の窓(Wayland の toplevel)の木の根の surface か、lock の間は lock の面(`SceneSnapshot::scanout_facts`。事実は `FrameFacts` とその surface)。方針の評決が `Try` のときだけ、その surface を `SceneSnapshot::scanout`(`ScanoutTarget`)に置き、その要素だけが `Kind::ScanoutCandidate` になる(木の歩きの `KindEvaluation` が surface の `SurfaceData` の番地で見分ける)。bdf5e81 の「恒等の窓の木の要素はどれも候補」はやめた。X11 の窓(Xwayland)は候補にしない(今の木の描き方が `Window::render_elements` の既定の種類のため。後の項)。効果の窓(`visual`、crossfade)と層の窓は `SourceFacts` の `visual_identity` と `uses_layer` で外れる。
2. **望みの結線**(決定 3、7): `app::output_planes::OutputPlanes`(出力ごと。TTY の head が持つ)が、出力の事実(`output_facts`: encode、深さ、変換、キャプチャ、lock)とシーンの事実から `decide` を呼び、旗を HDR の driver の `Target.planes` でシーンのフレームの present に渡す(色の切り替えの黒のフレームと head の最初のフレームは `COMPOSITE`)。カーソルの事実は C1 まで `CursorFacts::Hidden`(カーソルはプレーンを望まない)、設定の `[scanout]` と `[cursor] plane` は設定の節ができるまで定数(全部真)。
3. **キャプチャ**(決定 9): 出力の事実の `capture` は、その出力の image-copy のセッションとスクリーンキャストの全部(カーソルの見せ方で `NoCursor` か `Embedded`。`State::capture_on_output`)と、そのフレームが運ぶキャプチャ(撮り。`riding`)の強い方。窓のキャプチャは出力に相乗りしないので数えない(J-1333)。セッションが生きている間ずっと止めるので、相乗りのフレームとそうでないフレームで道が行き来しない。
4. **保持**(決定 10): queue が通ったフレームの `PlaneOutcome` の primary と overlay のバッファを `drawn` と `queued` で積み(提示部は描きと queue を 1 回の present でするので、両方を queue の後に呼ぶ。queue されなかった描きの項は作らない)、フリップ(`on_vblank`)、起床の諦め、DPMS の消しの commit が通ったときと、セッションの pause の間に消した head の CRTC を activation が消したとき(`disabled`。D34 の見直し、J-1760)を結んだ。head を手放すときは、`TtyHead` の欄の順で chain(Smithay の surface の drop が CRTC を消す)が保持より先に落ちる。断られた消し(H-E10、`disable_unproven`)は結んでいない(Smithay の drop は断りを WARN にするだけで、保持を残しても chain の frame の状態が先に放す)。
5. **描画の道の移り**(決定 12): queue したフレームの取れた道(primary の要素の ID と overlay の要素の ID の並び)が前に queue したフレームと違えば、そのフレームの後に `invalidate_render_state(InvalidateReason::PlanePath)`(次のフレームの前)。同じ要素の新しいバッファは同じ道。合成 → スキャンアウトの移りで不変条件「スキャンアウトの後、永続のシーンは不明」(J-1334)を満たし、スキャンアウト → 合成の移りも計画どおり全面にする(初めの形)。
6. **`ZERO_COPY`**(決定 13): presentation の feedback を surface の要素の ID と組で持ち(`output_redrawn`)、`State::frame_scanned_out` が渡すそのフレームの `ZeroCopy` の要素の surface にだけ旗を付ける。
7. **feedback**(決定 11、表 3.4): `app::dmabuf::OutputFeedback`(出力ごと)が、render の feedback(global の既定と同じ)と、primary のプレーンの IN_FORMATS とレンダラの dmabuf の formats の (fourcc, 修飾子) の交わりがあれば scanout の feedback(target は KMS の primary の node、`TrancheFlags::Scanout`、render の tranche が後)を持つ。候補の surface だけを選びの表(`choose`)で見て、Smithay の `update_surface_primary_scanout_output` で primary の出力がその出力のときだけ送る(`set_feedback` が変わったときだけ送る)。kokeWM の取れた結果は見えている面積を持たないので、見えた要素はどれも同じ面積として渡す(最初に見せた出力が、より速い出力が見せるまで primary)。候補でなくなった surface と、消えた出力(DPMS、手放し)の surface は、ほかの出力が取っていなければ render に戻す。IN_FORMATS は chain を作るときに `backend::tty::card::primary_plane_formats` で読む(CCS の修飾子も除かない。K0 の (6) で見直す)。偽物の装置では読まず、scanout の tranche はない。
8. **偽物**(決定 7、波 1 の渡し): FakeScanout の primary と overlay のプレーンは shm のバッファを取らない(Smithay の exporter は dmabuf だけ。理由なしの `Rendering`)。`SKIP_CURSOR_ONLY_UPDATES` は、同じカーソル(ID と commit)の位置だけが変わるフレームをフレームにしない(Smithay の `:2387-2404`)。
9. **まだのもの**: `kokectl debug frames` の面の列(3 の 25)、4.12 の L3 の参照の絵、overlay の候補(D5)、X11 の窓の候補、設定の節、20 窓の計測の実測(`#[ignore]` の試験を書いた。Smithay の TEST_ONLY の費用は S9-1)。

## 追記: M5a の波 2 の V2(2026-10-15。VRR の当て)

決定 15 の実装の形(m5a-plan 5 章の V2、表 4.1、4.4)。判断は judgment-log の M5a の波 2 の V2(作業者のJ-1803–J-1825)。決定の番号と範囲は変えない。

1. **継ぎ目**: P2 の `output::vrr::VrrSwitch` を `ScanoutChain` に寄せた(`try_vrr`、`next_vrr`、`vrr_change_pending`、`vrr_in_modeset`)。chain の包み(`Failing`、GPU の試験の `DropWatch`)が VRR を素通しする所が型で決まり、本番の chain を包んだ所で切り替えが黙って消えない。`vrr_in_modeset` は次の commit がもともと modeset のとき(最初、DPMS の消しの後、セッションの activate の後)だけ Smithay の `use_vrr` を呼び、その modeset に値を載せる(V-E11、V-E12、V-E14)。page flip の間は何も試さず変えない(`ModesetVrr::NoModeset`)。`use_vrr` の非 modeset の TEST(通ると kernel が受けていない値を `current` にする)は、commit を待つ変化があるときは走らないので、この呼び方では起きない。
2. **提示部**(`DrmPresenter`): 4 段のうち `P`、`Q`、`A` を持つ(`vrr() -> VrrState { prepared, queued, applied }`)。`QueuedFrame.vrr` はその commit が書いた値、`A` はそのフリップを見たときだけ変わる(`abandon_flip` は変えず、次のフリップが確かにする。V-E10)。`want_vrr(D)` で、present が描く前に次の commit が modeset なら `D` を載せる(構成の modeset に望みを含める 1 か所)。KMS が値と一緒に運ぶフレームを続けて断った数(`vrr_carry_refusals`)を数える。
3. **J-1565 の決め(P3-2 の全面の合成)**: 外した。`try_vrr` は `composite_next` を立てない。値を運ぶのは P1-1 の `crtc_change`(前の面のままの page flip。GPU の仕事なし)で、切り替えごとの全面の合成と回りのバッファの追いつきが要らない。保険は残した: 用意した値が待つ(`vrr_change_pending`)のに描画が空のフレームを返したら、提示部はその present の中で `forget_contents` と `PlaneFlags::COMPOSITE` で描き直して運ぶ(WARN。P1-1 の配線が KMS の装置なしに試せないため)。L2 は `output/drm/tests/vrr.rs`(偽物で P1-1 を外して、全面の合成が運ぶことも見る)。S9-2 の測りを待たずに決めたのは、外しても費用が下がるだけで、穴(値が届かない)は保険が塞ぐため。
4. **app の当て**(`app::tty::vrr::HeadVrr`、head ごと。head の放しと採り直しをまたいで `DrivenHeads` が持つ。装置の作り直しは触らない): `D` は上(V3 の方針。今は `TtyApp::set_head_vrr` だけで、本番では誰も呼ばないので VRR_ENABLED は偽のまま)からの求めを、head の力(`VrrCapability`: vrr_capable が 1、EDID の範囲が読め、モードの refresh が範囲の中。表 4.1)で絞ったもの。試しは装置の `KmsOrder` に `TryVrr` として求め(フリップを待つ、色の切り替えの後ろ、pause の間は待って activate の後に世代が古くなり求め直す。4.11)、走るときに今の `D` を試す。`Prepared` でその head のフレームを求める(時計に `Damage`)。試す機会は、望みの変化、その head の各フリップ、activate、色の切り替えの終わり(V-E13)、構成の後。構成が放した head の CRTC は、同じ CRTC で新しい head が最初のフリップを待つとき(モードの変更)を除いて `KmsOrder` のフリップ待ちから外す(J-1824)。`Busy` は次の commit が modeset で、それが `D` を運ぶので、次のフレームが queue されるまで試さない。
5. **落ち先**(12 の 4): `Refused` は「この monitor は切り替えに modeset が要る」(`VrrToggle::NeedsModeset`、WARN)で、以後は試さず、値はもともとの modeset(DPMS、activate、構成)だけが運ぶ。方針(V3)はこれを Always と扱う。知った toggle は同じ monitor の間だけ持つ(別の monitor が同じコネクタに来たら忘れる)。
6. **続けての断り**(cp-m5a-p-review の P3-1): KMS が用意した値を運ぶフレームを 2 回続けて断ったら(その値とフレームの変化の組だけを断る装置。断りは値を戻し、フレームは描き直される)、その head の試しを休み、望みが変わるか head が作り直されるまで試さない(WARN 1 回)。静止画面では値は前のフレームのままのフリップが運ぶ(偽物の `refuse_vrr_with_changes` の L2)。
7. **色の切り替え**(V-E13): 色の commit は VRR_ENABLED を書かず、どのフリップも Smithay の値を書くので、色の切り替えの最初のフレームがそれを書き直す。切り替えの終わりに、Apply の読み戻し(`HdrDriver::take_read_back_vrr`)が `A` と違えば WARN し、全面の合成のフレームを求める(静止画面でも書き直す)。終わりは装置の世代を進める(`KmsOrder::color_changed`)。
8. **P3-4**(cp-m5a-p-review): 非 active の装置の queue は値を戻さない(フレームを取る前に返る)。値は resume(`reset_state`)が戻し、activate の後の modeset が `D` を運ぶ。L2 `output::vrr::tests::a_value_prepared_before_a_pause_is_put_back_by_the_resume`。`VrrTry::Prepared` の doc を正した。
9. **P1-2**(patch 13 の中): `page_flip` と `commit` は要求の組み立て、TEST、ioctl を 1 つの運び(`carry_prepared_vrr`)にまとめ、どの段で落ちても用意した値をそこで 1 回だけ確定する(組み立ての誤りでも戻る)。`page_flip` の lock の順を `commit` と同じ(state、used_planes、pending)にした。ADR-002 の追記「M5a の P2 の patch 13」の注。
10. **偽物**: `FakeScanout` の VRR は Smithay の面の状態(`current`、`pending`、用意の印)の写しに改めた。queue が通ると書いた値を共有の `DeviceState::write_vrr` に記録する(J-1676)。`turn_off` は `current` を消し(`State::clear`)、`resume` は装置の記録から読み戻す。`vrr_in_modeset` は modeset が来るときだけ日誌に `TtyEntry::ModesetVrr` を書く。`refuse_vrr_with_changes` と `give_vrr_frames(false)` は P3-1 と P3-2 の保険の注入。

## 追記: M5a の波 2 の統合(2026-10-15)

波 2(C1 → C2、D3 → D4、V2、S の前半、F2 の表の枠)を 1 つにしたときに決めたこと(判断は judgment-log 32.6)。決定は変えない。

1. **偽物の面の模型は 1 つ**(決定 7): FakeScanout の primary は、CP-M5a-1 の C2-1 の規則(残る見える要素の最後で、クライアントのバッファを持ち、種類と大きさを見ない)に、D3 の shm の断り(Smithay の exporter は dmabuf だけを FB にする)を足したもの。`SKIP_CURSOR_ONLY_UPDATES` の模型は C1 のもの 1 つ(D3 も同じ規則を書いた)。「commit が要る」は V2 の VRR の面の状態(値の変わりが待つ)を読む(J-1848–J-1850)。
2. **本番の旗**(決定 3、4): TTY の提示は `decide` の旗で描く(D3)。カーソルの事実はまだ `CursorFacts::Hidden` で、C1 の `cursor_facts` と休みは結んでいない(J-1853)。カーソルが見える間は、合成のカーソルが前にあるので primary の直接スキャンアウトは起きない。
3. **D3 の候補と C2-1**(決定 5): D3 の候補(いちばん前の全画面の窓の根の surface)は、決定 5 の C2-1 の注(候補の不透明な領域が出力を覆い、前の要素が合わせても覆わない)をまだ確かめない。CP-M5a-2 で見る(J-1854)。

## 追記: CP-M5a-2 の直し B2-3(2026-10-15。primary の scanout の tranche と swapchain の形式)

CP-M5a-2 の B2-3(major)の直し。決定 11 の「formats は (primary か overlay の IN_FORMATS) ∩ (レンダラが sample できる formats)」を、primary について細かくした(判断は judgment-log 33 章の J-1866–J-1873)。決定 7 と 3 の 2(`ALLOW_PRIMARY_PLANE_SCANOUT_ANY` を立てない)は変えない。

1. **primary が取る形式**: Smithay の primary は、`ALLOW_PRIMARY_PLANE_SCANOUT_ANY` なしでは、クライアントのバッファの FB(fourcc を不透明にし、修飾子はそのまま。`output::drm::primary_framebuffer_format`)の形式が swapchain のバッファのものと同じときだけ取り、違えば理由なし(`Rendering(None)`)で合成する(`SU/backend/drm/compositor/mod.rs:2993-3007`)。
2. **swapchain の形式**: `ScanoutChain::swapchain_format`。`KmsScanout` は各フレームから読む(合成ならそのバッファ、primary がクライアントのバッファを取ったならその FB の形式)。Smithay は swapchain のバッファの修飾子を出さないので、patch を足さずにこう読む。
3. **tranche**: primary の scanout の tranche の formats は、IN_FORMATS ∩ レンダラの formats のうち 1 の規則で取れる組だけ(`app::dmabuf::primary_scanout_formats`)。`OutputFeedback::frame` は swapchain の形式を受け取り、変わったら scanout の feedback を作り直す。
4. **選び**: 表 3.4 に行 6a を足した: 試した候補が理由なしで合成され、その dmabuf が swapchain と違う組なら scanout の tranche(`choose` の 3 つ目の入力)。同じ組で理由なしなら行 7 のまま render。
5. **偽物**: FakeScanout の primary は 1 の比べを写す(注入の断りより先。swapchain の形式は最初に取ったバッファから知る)。

## 追記: M5a の波 3 の D5P(2026-10-15。primary の候補の規則、カーソルの事実の結線、強いた合成の feedback、overlay のスキャンアウト)

波 2 の開いた項 1–3(J-1854、J-1853、D34 の見直しの J-1761 と足りない L2)と、m5a-plan の D5(overlay のスキャンアウト)を作ったときに決めたこと(判断は judgment-log 34.1 の作業者 D5P の J-1892–J-1915)。決定は変えない。

1. **primary の候補**(決定 5 の C2-1 の注、J-1854): 候補は、いちばん前の全画面の窓(lock の間は lock の面)の木で出力に見えるいちばん前の surface で、不透明な領域が出力を覆い、カーソルのほかに前に何もないものだけ(`elements::scene` の `SceneSnapshot::primary_candidate`。Smithay の要素の置き場と不透明な領域は `PlacedSurface` が写す)。木のほかの surface に 8 ビットの RGB でない dmabuf があれば、その類を候補の源の類にする。これで旗が立つフレームに Smithay が primary に試しうる要素は候補だけになる(後ろは遮りで切られ、前はカーソルだけ)。D3 の「根の surface」(J-1737)を改めた: 出力を覆う subsurface(Wine や Firefox の全画面)はそれ自身が候補。
2. **カーソルの事実**(決定 8、J-1853): `ScanoutChain::cursor_plane()`(`KmsScanout` は CRTC にカーソルのプレーンがあれば装置のカーソルの大きさ)が `OutputFacts.cursor_plane` に、render state の休みが `cursor_rest` に入り、`OutputPlanes::wish` がシーンのカーソルから `cursor_facts` を読む。本番で SDR の出力のカーソルがカーソルプレーンに差し出され(ADR-009 の追記「M5a の波 2 の C1」のとおり)、カーソルが見えても全画面の窓は primary に出うる。実機は S9a、S9-1 まで見ていない。
3. **強いた合成の feedback**(決定 11、J-1761): 取れた結果 `PlaneOutcome` に、そのフレームを描いた旗 `allowed` を chain が書く。方針が試した候補でも、そのフレームが候補の面を許していなければ feedback は前のまま(m5a-tables 3.4 の行 2a)。作り直しと VRR を運ぶ合成のたびの render → scanout の往復がなくなる。
4. **overlay の候補**(決定 5、12 の 8 の (a)、m5a-plan D5): 窓の木の surface で、出力に見え、直近 1 秒に新しいバッファを 20 回以上 commit したもの(`app::content_rate`)。primary の候補を除き、出力の上の面積の大きい順。`decide` が 4 つまでを試す。`Try` の候補はどれも `Kind::ScanoutCandidate`(`ScanoutTarget` は複数の surface)。設定の `[scanout] overlay` は V3 まで定数の真なので、本番で窓の動画が overlay に出うる(12 の 8 の推奨 (a)。S9-1 の s9-scanout で取れなければ既定を切に変える)。
5. **overlay の道の移り**(決定 12): overlay の取れた道は、要素の ID に、その候補の置き場(事実の `place`)を足す。overlay が動く、縮むフレームも `InvalidateReason::PlanePath`(4.12 の文のとおり。Smithay の primary の損傷の追跡だけで足りる見込みはあるが、初めの形は全面。L3 で確かめて絞る)。
6. **pixel blend mode**(決定 4、3 の 3): Smithay はプレーンの blend の属性を書かないので、`KmsScanout` は pixel blend mode が Pre-multiplied か属性のない overlay のプレーンだけを Smithay に渡す(読むだけ。ほかの DRM マスターが Coverage や None にしたプレーンは使わない。書くのは X1 の属性の表の側)。
7. **feedback**(決定 11): feedback を送る surface に overlay の候補を足した。scanout の tranche は primary のプレーンの IN_FORMATS から作るまま(overlay の IN_FORMATS は読まない)。
8. **まだのもの**: 4.12 の L3 の参照の絵(primary と overlay。J-1754 と一緒に)、`kokectl debug frames` の面の列、lock の面の候補の L2(試験のクライアントの lock の面は shm だけ)、X11 の窓の候補、明示の同期の筋書き (5) と (9) の提示部の側。

## 追記: M5a の波 3 の V3(2026-10-15。VRR の方針)

決定 16 の実装の形(m5a-plan 5 章の V3、4.6、表 4.1–4.3)。判断は judgment-log 34.2 の M5a の波 3 の V3(J-1916–J-1947)。決定の番号と範囲は変えない。

1. **置き場**: debounce と cooldown は `output::vrr::VrrDebounce`(純粋な状態機械。求めは `VrrAsk::{Enter, Leave, Forbidden}`)、表 4.1 と 4.2 は `app::vrr`(`content_ask`、`mode_ask`、出力ごとの `OutputVrrPolicy`、`State::vrr_facts`)、TTY の結線は `app::tty::vrr::policy`(各ループの終わりに head ごとに歩ませ、V2 の口 `TtyApp::set_head_vrr` を呼ぶ。debounce の期限に timer)。方針が `D` のただ 1 つの書き手で、V2 の L3 も `kokectl output vrr` の道(`OutputSettings.vrr`)で望みを変える。
2. **時刻**: cooldown は実際に抜けた時刻から 1 秒(遅れて歩いても「前の抜けから 1 秒」を守る)。期限の来た 500 ms の抜けはそれだけの 1 歩で、その時の求めは次の歩(cooldown の中)で当てる。cooldown の中の入りの求めは 1 回だけ告げ(ログ「vrr cooldown」)、`Leave` か禁止で数え直す。
3. **表 4.2 の読み方**: 行 1(止まっている、非 active)は表のとおり禁止(すぐ抜け、cooldown)。そのため VT の往復と DPMS の後は、点ける modeset がその時の望みを運ぶ: 往復が抜けの cooldown(1 秒)より短ければ「切」を運び cooldown の後に非 modeset の試しで戻り、長ければ方針が描画の前に入りに戻るので modeset が「入」を運ぶ(V3 の軽い見直しで正した。L3 `after_a_vt_round_trip_past_the_cooldown_the_activations_modeset_carries_vrr`。V2 の L3 の「VT の往復で保たれる」はこの形に改めた。黒くならない)。行 5 と 7 は、フォーカスのある窓がその出力に見えているときだけ当てる(表の頭の「その出力について」。別の出力のフォーカスが全画面のゲームの VRR を消さない)。概観はそれを見せている出力だけ。色の移りは `HdrDriver::switching()`(resume の保持は含めない)。いちばん前の窓が全画面かは `State::front_fullscreen`(窓の重なりだけ。通知などの layer の surface は窓でなく数えない)。game は窓の根の surface の committed な content type で、全画面か最大化でその出力にあるとき。
4. **落ち先**(12 の 4、決定 15): 切り替えに modeset が要ると分かった monitor(`VrrToggle::NeedsModeset`)は、モードが on-demand でも always でも、禁止を当てずいつも入れる(`mode_ask` の `pinned`)。禁止の「切」は試しなしでは届かず、次のもともとの modeset(DPMS、activate)が運ぶと、その後は試さないので次の modeset まで切のまま残るため。off は切。
5. **モード**: `outputs.toml` の `vrr`(`OutputSettings.vrr`。構成の一部でなく `resolve` は読まない)。実行中の変更は `kokectl output NAME vrr off|on-demand|always [--save]`(`Request::OutputVrr`、`change_output` の道。VRR のない backend は `unsupported`)。`OutputWishes::vrr_mode` は実行中、セッション、profile、既定 on-demand の順。
6. **規則**: `config.toml` の `[[vrr.rule]]`(`app_id`、`title` は名の全体に合う型で `*` は任意の並び。正規表現の crate は足さない。最初に合う規則)。`[vrr] cursor_max_interval_ms` は V3 が config の持ち主として読み、決定 17 の V4 が使う。
7. **content-type**: Smithay の `wayland::content_type` の global(`TimingGlobals`。新しい crate はない)。`kokectl debug toplevels` の答えに `content_type` を足した(古い kokeWM の答えは `none`)。
8. **見える化**: `kokectl output status`(`Request::OutputStatus`、`reply::OutputStatuses`。出力ごとに `vrr:` の行。m5a-s9 の読み手の形: 力のある出力はモードの名で始まり、ない出力は `unsupported (理由)`)。ログは m5a-s9 3.3 の名(`vrr requested|prepared|queued|applied|refused`、`vrr exit` の `reason=debounce|forbidden:<理由>` と `ask=<理由>`、`vrr cooldown`)、stats の `vrr=D/P/Q/A` はフリップした行に。
   - 注(2026-10-15、V3 の軽い見直し): `vrr exit` の `reason=` を m5a-s9 3.3 の値(普通の抜けは `debounce`、禁止とモード off の抜けは `forbidden:<理由>`)にし、抜けの求めの理由は `ask=` に分けた(`VrrReason::exit_name`)。

## 追記: M5a の波 3 の V4(2026-10-15。VRR の時計、presentation の refresh、カーソルの間引き)

決定 13 の refresh と決定 17 の実装の形(m5a-plan 5 章の V4、3 の 16、3 の 19、4.13、表 4.5)。判断は judgment-log 34.3 の M5a の波 3 の V4(J-1948–J-1969)。決定の番号と範囲は変えない。時計の側は ADR-006 の追記「M5a の波 3 の V4 と CP-M5a-1 の C3」。

1. **確かな状態だけ**(決定 15 の `A`): `app::tty::vrr_pacing` が head ごとに、最後のフリップの値(`DrmPresenter::vrr().applied`)と head の力(`VrrCapability::Capable { range, max_mhz }`)から時計の `VariableRefresh` を決める: 最も短い間 = 1 / `max_mhz`(範囲の最大とモードの refresh の小さい方)、最も長い間 = 1 / 範囲の最小。`A` が真でなければ固定(`desired_vrr` が真でも、フリップが運ぶまで)。決め直すのはフリップごと(`Shown` の前)と、damage を時計に渡す前と、方針の入力が変わったとき。
2. **presentation の refresh**(決定 13、4.13): `Shown.refresh` を `FrameRefresh { Fixed(d) | Variable(最も短い間) | Unknown }` にし、TTY のフリップは時計の `grid()` が可変なら `Variable` で伝える(Smithay が v1 のクライアントに 0、v2 に最も短い間を送る。L2 `app::presentation::tests::under_vrr_version_2_is_told_the_shortest_interval_and_version_1_zero`、L3 `app::tty::gpu_tests::vrr_pacing::applied_vrr_paces_the_head_and_tells_its_frames_at_a_variable_refresh`)。headless とネストは今のまま。
3. **カーソルの間引き**(決定 17、表 4.5): `cursor_throttled` = `A` かつ中身が VRR の rate で動いている = 方針の `content_requests_vrr` が真か、モードが `always` で直近 1 秒に中身の damage が head に来た(中身の damage は after_iteration で時計に `Damage` を渡した時刻。カーソルだけの damage と動きのない間は数えない)。中身の求めとモードは V3 の方針が `TtyApp::set_head_vrr_drive(head, VrrDrive { content_requests, always })` で渡す(V3 の前の既定は「中身が求める」。本番では V3 まで誰も VRR を求めないので効かない)。待ちの最大は最も長い間で、`[vrr] cursor_max_interval_ms`(設定の鍵は V3。`TtyApp::set_cursor_max_interval`)が縮める。カーソルだけの damage は `RedrawRequests::only_cursor`(ポインタの動きだけ。drag のアイコンが一緒なら中身)で、TTY はそれを `ClockEvent::CursorMoved` で時計に渡す。待つ間のフレームは `OutputFacts.cursor_throttled` = 時計の `holds_cursor()` で描き、プレーンのカーソルは `SKIP_CURSOR_ONLY_UPDATES` でカーソルだけのフレームを空にする。期限のフレームは旗を下ろす。
4. **限り**: damage はどの出力にも共通なので、ほかの出力の中身の変化は間引いている head にもフレームを描かせる。カーソルがプレーンなら Smithay がカーソルだけのフレームを空にするが、合成のカーソル(今の本番。カーソルの事実の結線 J-1853 の前)はそのフレームでカーソルを描いてフリップしうる。パネルの rate がカーソルで跳ねないことは保証でなく S9-2 の測り(決定 17 のまま)。 注(2026-11-28、M8 の普段使いの P4。judgment-log 146.5): 休む窓、パネルの子と popup、lock の surface の commit は、もうほかの head にフレームを描かせない(J-1957 の一部)。カーソルと残りは共通のまま。頼まれた head の時計の事象は回のもので、VRR の内容の知らせ(`content_changed`)はどの head にも行く。そのため決定 17 の「内容のフレームが head に来た」は、その head に描かれない他の出力の内容も数える(静かな `always` の head のカーソルだけの更新が、もう来ない内容のフレームを待ちうる。CL-01。judgment-log の付録 A の 146 の項 (9) の (b))。

## 追記: M5a の波 3 の X1(2026-10-15。構成の準備と TEST と当て)

決定 18 と 19 の実装の形(m5a-plan 4.8、4.11、5 章の X1、P3.md 5–7)。判断は judgment-log 34.4(作業者の J-1970–J-1990)。決定は変えない。

1. **準備**(`TtyConfiguration::prepare`): 調停と同じ確かめ(head、mode、CRTC)の後、点ける head ごとに、始まりの深さ(`HeadStart`。HDR で始まれば 10 ビット)の不透明な fourcc と、レンダラの修飾子のうち primary の IN_FORMATS が取るもの(`ScanoutFormat::on_primary`。Smithay の `test_format` と同じ交わり)で GBM の BO を 1 つ確保し、その FB(`PreparedScanout`)、MODE_ID の blob、HDR の metadata の blob を作る。構成の世代を記録する。変えない head は終わりの状態で `KeptHead`(書かない。`atomic_plan` の表の行)。
2. **TEST**(`device_test::run`): 終わりの状態を今の装置の読み(`DeviceSnapshot`。connector は ADR-019 決定 6 の `card::ConnectorReading` で probe しない。CP-M5a-3 の E3-1 で、drm-rs の `get_connector` の読み(mode のない空き端子をマスターの fd でカーネルに probe させる)から直した)の上で `atomic_plan::plan` にし、1 つの TEST_ONLY | ALLOW_MODESET で試す。停止中とマスターでないときは試さずに `Unavailable`。各回 INFO「config test」`result=`。断られたら、点ける head を全部一緒に次の修飾子の段(RC_CCS_CC なし、暗黙の修飾子)で準備し直して TEST し直す(`prepare_tested`。今の調停の Implicit の 2 回目と RC_CCS_CC の 2 回目を移した)。AR24 への落ちは足さない。
3. **当て**: 入口で世代を照らす(`KmsOrder::before_apply`。TEST と当ての間の hotplug は `Stale` で何も当てない)。消す head を消し、点ける head ごとに準備の BO で chain を作る(`KmsScanout::from_prepared`: `PreparedFirst` を `with_format(fourcc, [modifier])` に渡し、Smithay の TEST と最初のフレームがその BO を使う。準備の FB はその後に落とす。`Handed` が偽なら chain を作らない)。途中の失敗は `ApplyError::Failed { head, stage: Chain | FirstFrame }` で今の戻し(新しく確保する道)、戻しの失敗は `RollbackFailed`。
4. **最初のフレームの照らし**(cp-m5a-p-review の P3-3): chain は swapchain の最初のフレームで `Handed::check_first_frame` を呼び、準備の BO でなければ(最初の描画の失敗で Smithay が BO を落とした、最初のフレームの前に深さを変えた)WARN を 1 回出す。準備からやり直さない。`third_party/smithay/README.md` の上げ方の照らしに `test_format` の最初の acquire と最初のフレームの slot を足した。
5. **`KmsOrder` の結線**: 構成(`configure_outputs`)は `configure_now` ですぐ番を取り(同期の求め手はフリップ待ちを待てない。kernel が CRTC の待ち中の commit の後に blocking の modeset を並べ、TEST_ONLY は待たない)、終わりに放した CRTC のフリップを済ませ、当てなら世代を進める。提示は順が待たせるとき(`Deferred`: 番が装置を握る、同じ CRTC に前に待つ操作がある)だけ待ち、順が返したときに描く。DPMS の消しは順に求め、フリップの後に返る。色の切り替えは提示部の `when_idle` のまま(番が非同期になるときに通す)。
6. **デバイスロスト**(決定 20): 準備は KMS の装置の物(GBM の BO、FB、blob)だけで、1 つの番の中で落ちる。新しい Vulkan の持ち主はない。
7. **まだ**: 調停の結線(消す前に TEST、`kokectl output test`、起動と hotplug の WARN)は X2。実機の読みと `from_prepared` は S9-3 の s9-config まで型検査と偽物の L2 だけ。

## 追記: M5a の波 3 の統合(2026-10-15)

波 3(D5P、V3、V4、X1、MIN、S2)と 1 つ目のコミットの CP-M5a-2 の直しを合わせたときに決めたこと(判断は judgment-log 34.7 の J-2033–J-2043)。決定は変えない。

1. **feedback**(決定 11): `OutputFeedback::frame` は面の方針が判じた surface(`Judged`: 評決、判じた面、その面をフレームが許したか)と swapchain の形式を受ける。primary の候補の scanout の tranche は追記「CP-M5a-2 の直し B2-3」の組(swapchain の形式で取れるもの)と行 6a、overlay の候補は共有の組(追記「M5a の波 3 の D5P」の 7)で、理由なしの断りは render(m5a-tables 3.4 の統合の注。J-2034)。
2. **カーソル**(決定 8): D5P のカーソルの事実の結線(J-1853)で SDR の出力のカーソルが本番でカーソルプレーンに差し出される。差し出す shm の cursor surface は 1 つ目のコミットの B1-1(行の詰まった ARGB8888 だけ)の後に入った。
3. **VRR**(決定 13、16、17): V3 の方針が `set_head_vrr` を呼び、V4 の時計が確かな VRR で歩く。V4 の `VrrDrive` と `[vrr] cursor_max_interval_ms` の結線はまだ(既定の「中身が VRR を求める」で歩く。J-2037)。
4. **まだのもの**: `[scanout] direct`、`[scanout] overlay`、`[cursor] plane` の設定の鍵(J-1947。`PLANE_SETTINGS` の定数のまま)、CP-M5a-2 の B3-1、X2 の構成の結線と `kokectl output test`、T2。
   - 注(2026-10-16、M5a の波 4 の LEF): 設定の鍵と B3-1 は下の追記「M5a の波 4 の LEF」で入った(設定の本番の 1 行の結線は `app/tty.rs` の持ち主へ)。

## 追記: M5a の波 4 の X2(2026-10-16。調停の結線と色の commit の順)

決定 18 と 19 の残り(m5a-plan 3 の 22、5 章の X2、波 3 の渡し)。判断は judgment-log 36 章の X2。決定は変えない。

1. **調停**: ADR-019 の追記「M5a の波 4 の X2」(何かを消す前に TEST、実行中の変更には断り、起動と hotplug と activate は WARN と head ごとの道、`kokectl output test`)。app の chain の作り手は `heads::HeadChains`(chain、準備、TEST。準備した head は `PreparedChain`: その BO から chain を作る閉包で、落とせば BO と FB と blob が落ちる)で、実機は `DeviceChains`(`DeviceHeads` と、chain ごとの形式と fencing のログと primary の IN_FORMATS の読み)、試験は GPU の試験の `FakeChains`。準備は 1 つの番の中で落ちる(決定 20 の持ち主は増えない)。
2. **色の切り替えの commit を順に**(J-1985 を改める): HDR の駆動の色の commit は `ConnectorColor::may_commit` を先に聞き、TTY ではそれが `KmsOrder` に `SwitchColor { crtc }` を求める(`kms_order::OrderedColor`。`drive` の `Target` の色)。同じ CRTC に前に待つ操作(フリップを待つ VRR の試しや DPMS の消し)があれば待ち(駆動は段を `deferred` に持つ)、順が `Ready::Run(SwitchColor)` で返したとき `HdrDriver::admitted` が順に聞かずに書く。フリップ待ちは今のまま提示部の `when_idle`、非 active は commit 自身が答える。起動の色(adopt の `write_start_color`)と resume と起床の戻しは番か activate の中なので順を通さない。

## 追記: M5a の波 4 の F2(2026-10-16。手放した head の消しと保持、CRTC を新しく駆動したときのカーソルの休み)

1. **手放した head の消し**(決定 10、m5a-tables 3.2 の H-E9–H-E11、cp-m5a-2-review の B2-2): head を手放すとき(構成の消し、抜き)、chain を落とす前に提示部の `turn_off` で CRTC を消す(Smithay の surface の drop は断りを WARN にするだけなので、結果を読める消しを先にする)。通れば保持は全部 `Disabled` で退く(H-E9)。断られたとき、フリップ待ちで消せないとき、セッションがないときは `disable_unproven`(H-E10)にし、まだ見えうるバッファの保持だけを `DrivenHeads` に残して chain は落とす。残した保持は、その CRTC を新しく設定した構成の最初のフレームの commit が通ったとき(H-E11)、activation(全部の CRTC を消す)、装置を閉じる終わりで退く。chain を残さないのは、残した chain が CRTC の primary のプレーンを握り続け(Smithay の `plane_claim_storage`)、H-E11 が待つその CRTC の構成を断るため。クライアントがバッファを使い直さないことは保持の写しが守る(`wl_buffer.release` は最後の写しで出る)。上の追記「M5a の波 2 の D3 と D4」の 4 の「断られた消し(H-E10)は結んでいない」はこれで改める。
2. **カーソルの休みの終わり**(m5a-tables 2.1 の行 7、5.3 (3) の VT と DPMS × カーソル): KMS が CRTC を新しく駆動する render state の無効化(`SessionResumed`、`PowerOn`、`Woke`)は、カーソルのプレーンの休み(10 フレームの間に 2 回の断りの後の 10 フレーム)を終え、その後の最初のフレームからプレーンを試す。描き直すだけの無効化(描画の失敗、作り直し、道の移り、色)は休みを残す。新しいモード、スケール、変換で休みを終えるのは前から(`reconfigure`)。

## 追記: M5a の波 4 の LEF(2026-10-16。設定の鍵、VRR の試しの一時の誤り、feedback の渡しと後からの求め)

波 3 の残り(J-1947)と CP-M5a-2 の minor(B3-1、B2-4、B2-6)を入れた(判断は judgment-log 36 章の LEF の J-2163–J-2178)。決定は変えない。

1. **設定の鍵**(決定 1 の契約の注、決定 3、7、8): `config.toml` の `[scanout] direct`、`[scanout] overlay`、`[cursor] plane`(どれも既定で真)を `app::output_planes::plane_settings(&Config)` が `PlaneSettings` にする。`output_facts` は既定の設定の値を入れ、TTY の `drive_for` が今の設定の値を各フレームの `OutputFacts.settings` に置く(この 1 行は `app/tty.rs` の持ち主に渡した。J-2163)。設定は毎フレーム読むので、再読込の後の次のフレームから効く。
2. **VRR の試しの一時の誤り**(決定 15、18、m5a-tables 4.4): 非 modeset の試しが `Inactive`、`NotMaster` のほかの誤り(TEST_ONLY の ENOMEM など)で失敗すると、`HeadVrr` は合成のフレームを求め、そのフリップの後の歩で試し直す。続けて 2 回(`REST_AFTER`)で休み、望みの変化、採用し直し、装置の構成の世代の進み(activate、hotplug、色の切り替え、構成)で解ける(CP-M5a-2 の B3-1。J-2165)。
3. **feedback の渡しと後からの求め**(決定 11、m5a-tables 3.4): surface は判じた出力ごとの申し出(その出力が primary の scan-out の出力なら送る feedback と、最後のフレームの見え方)と最後に選んだ feedback を持つ(`app::dmabuf::SurfaceFeedback`)。旧出力が離すと、ほかの出力の申し出を Smithay の primary の scan-out の出力の規則に通して渡す(なければ render。B2-4。J-2167)。feedback を後から求めたクライアントは選ばれたものを受ける(`DmabufHandler::new_surface_feedback`。B2-6。J-2168)。

## 追記: M5a の締めの FM(2026-10-16。F2 の表の残り、F1 の残り、CP-M5a-3 の minor)

決定は変えない。判断は judgment-log 37.2(J-2204–J-2226)。

1. **決定 6**(E1-2): 上の注のとおり、primary より下の overlay を外してから blend mode を見る。外した面は INFO で 1 回言う。
2. **決定 11**(E1-3): scanout の tranche(`app::dmabuf::scanout_formats`)は暗黙の修飾子(`INVALID`)を入れない。Smithay はその dmabuf の FB を作らず(`framebuffer_from_wayland_buffer`)、選んだクライアントは合成になるだけだから。FakeScanout も同じ規則で合成する。
3. **決定 12**(F1 の残り): スキャンアウトの間の永続のシーンが古いことの守りを TTY のループで見た。セッションを持たないキャプチャ(スクリーンショット)は面を止めずに出力の次のフレームに相乗りし、そのフレームは全面で描かれる(m5a-tables 5.2 の注)。
4. **決定 18**(E3-2): `KmsOrder` が手渡した Present は、求め直さずにその場で走る(`TtyApp::render_admitted`)。同じ CRTC で後に求めた操作(VRR の試し、DPMS の消し、色の commit)の後ろに回らない。番が待てる M6 の非同期の構成の前提。
5. **m5a-s9 3.3 のログの契約**(E4-3): VRR の段の行の `value`、`reason`、`ask`、`fallback` は Display で書く(`value=on`。それまでの `value="on"` は S9 の読み手の `value=off` の照らしに当たらなかった)。S9 が読むログの行は kokewm-core の試験が共有の fixture `tests/fixtures/s9-log.txt` に固定し、e2e の `tty_report::names` がそれを読み手と同じに読む。

## 追記: M6 の波 4a の C2(2026-10-29。デコレーションカーソルの行)

結果の節の「M6 のデコレーションカーソル(置き換えの間はその出力でプレーンを使わない。`FrameFacts.cursor` に足す余地を残す)」を入れた(m6-plan 4.8、5 章の C2。judgment-log 81.3)。決定 3–6、8、9 の M5a の行は変えない(飾りの見えないフレームの決定は M5a のまま。10368 の組のゴールデンは同じ)。

1. **事実**: `FrameFacts.cursor` に `CursorFacts::Decorated`(ポリシーの置き換えのカーソルがその出力に見える)、`FrameFacts.cursor_decoration`(飾りが見える)。集めは `app::cursor::facts::scene_cursor_facts` と `SceneSnapshot::scanout_facts`(シーンの `cursor_decoration`。`State::scene_cursor_decoration`)。
2. **スキャンアウトの表**(表 1.2 の行 7a): 飾りか置き換えが見える → primary を合成(理由 `ScanoutReason::CursorDecoration`。行 1–7 の後、lock の絞りと行 8、9 の前)。overlay の面は今のまま。
3. **カーソルの表**(表 2.1 の行 3a): 置き換えが見える → 合成(理由 `CursorReason::Decorated`。行 2 `Disabled` と行 3 `EmbeddedCapture` の後、`HdrOutput` の前)。飾りはこの表の判定を変えない。統計の名は `Decorated`。
4. **不変条件**(表 1.4 の I9–I11): L0 の総当たり(`output::planes::tests::every_combination_with_a_cursor_of_the_policys_keeps_the_invariants`。10368 の組 × 飾りと置き換え)で I1–I8 と一緒に見る。L2: 置き換えの見える出力だけがプレーンを使わない(`app::cursor::decoration_tests`)、飾りが見える出力で全画面の窓の dmabuf を primary に載せない(`app::output_planes::tests::a_cursor_of_the_policys_keeps_the_fullscreen_window_off_the_primary_plane`)。

## 追記: M8 の普段使いの HB(2026-11-26。描けなかったフレームの次は合成)

決定 2 の合成の強い(`OutputPresenter::composite_next`)を、作り直しの後に加えて、描けなかったフレームの後にも使う(judgment-log 143.2 の J-11010–J-11012)。決定 12(道の変わりで描画の状態を全面に無効化する)は変えない。

1. **何を**: `OutputRenderState::present` は、どの `PresentError::Render` でも、`InvalidateReason::RenderError` の無効化の後に提示部へ `composite_next` を求める。DRM の提示部は GPU の仕事のあるフレームを queue するまで、どの面にもクライアントのバッファもカーソルも載せず、primary を全面に描く(作り直しの後と同じ道)。ネストと headless の提示部では何もしない。失敗を分けない(`InvalidateReason` の文のとおり)。KMS が断ったフレームは今の道のまま。
2. **なぜ**: 不透明なクライアントのバッファをオーバーレイに載せると、Smithay はその代わりの stand-in(`OverlayPlaneElement`。不透明の領域を主張し、何も描かない)を primary の要素の前に置く。オーバーレイを取ったフレームの道の変わりがシーンを不明にすると、次の全面の描き直しは stand-in の下を覆えず、coverage の確かめ(`KC/vk_smithay/coverage.rs`)が `IncompleteSceneRepair` で落とす。前は再試行が同じ面の割り当てを繰り返し、9 回目でセッションが終わった(UHD 620 の機械とユーザーの Arc、exit 4)。合成のフレームには stand-in がない。
3. **限り**: 合成でも直らない描画の誤りは、各再試行も落ち、9 回目で今までどおり終わる(`app::present_failures`)。不透明なバッファが候補のままなら、落ちるフレームと合成のフレームが交互に来る(続けて 2 回は落ちない)。stand-in の穴そのものは Smithay の手当て 17 で閉じる(H3。ADR-002)。
4. **試験**: `FakeScanout::stand_in_for_opaque_overlays`(Smithay の stand-in と kokeWM の coverage の模型)の上の L2(`app::output_planes::tests` の 3 つ)。 注(2026-11-26、H3。judgment-log 143.3 の J-11059、J-11060): 模型は、Smithay の stand-in そのもの(patch 17 が出す型)を偽がいつも描き、`FakeScanout::check_repair_like_kokewm` が kokeWM の coverage の検査を写す形に代わった。L2 の 1 つ目は注入の描画の失敗(`DrawFailure::Render`)の次は合成、の留め `a_frame_that_fails_to_render_with_an_overlay_is_drawn_composited_next` に、2 つ目は失敗が 1 つもない `an_opaque_video_kept_on_an_overlay_is_redrawn_without_a_failure` に書き直した(9 回目の留めはそのまま)。3 の交互の失敗は patch 17 の前のもの。注(2026-11-26、直し。judgment-log 143.7): 3 の「9 回目で終わる」を TTY のセッションの数えで通す L3 の `app::tty::gpu_tests::render_failures_through_the_composited_retries_end_the_session_at_the_ninth` を足した(どの描画も落ちる偽物の `FakeScanout::fail_draws`。最初の試しは面を許し、再試行はどれも合成、9 回目で終了コード 4)。

## 追記: M8 の普段使いの H3(2026-11-26。不透明なオーバーレイの下を Smithay の stand-in が消す)

上の HB の網の後に、穴そのものを Smithay の patch 17 で閉じた(judgment-log 143.3 の J-11057–J-11067。patch は ADR-002 の追記。ユーザーが承認した: 143.1 の J-11001)。決定 12(道の変わりで描画の状態を全面に無効化する)は変えない(オーバーレイだけの道の変わりを無効にしない別案は採らない: 143.1 の J-11007)。

1. **何を**: Smithay の stand-in(`OverlayPlaneElement`)の draw は、渡された不透明の領域の中の damage を透明に消す(領域の外接矩形の残りは消さない)。それで道の変わりの後の全面の描き直しは、不透明な要素がオーバーレイにあっても不明のシーンを覆い切り、オーバーレイを保つ。後のフレームも damage と主張の交わりだけを消す。kokeWM のコードは文だけを直した(`app::output_planes` の頭の道の項、`InvalidateReason::PlanePath`、`OutputRenderState::blur_epoch`)。
2. **シーンの読み**: 決定 12 の 2 つ目の項の注のとおり。オーバーレイが残る間、シーンはわかっていて、オーバーレイの要素はシーンになく、不透明なものの下は透明(その上のオーバーレイの不透明なバッファが隠す。stand-in は要素の不透明の領域だけを主張するので、primary の形式にはよらない。2026-11-26 の直しで理由を改めた: judgment-log 143.7)。キャプチャはオーバーレイを先に止める(決定 9)ので読まない。ガラスのぼかしは保つ(J-10098 の結び: 前のガラスはオーバーレイを塞ぎ、後ろのガラスは framebuffer effect として Smithay が削って描き直す)。
3. **試験**: `FakeScanout` は、primary を描くどのフレームにも、オーバーレイの面の要素ごとに Smithay の stand-in(patch 17 が出す型)を描く要素の前に置き(id は面と要素の組で保ち、面が空けば忘れる)、`check_repair_like_kokewm` で kokeWM の coverage の検査を写す(自分で確かめない記録の renderer の L2 のため)。GPU なしの `vk_smithay::coverage::tests::overlay_stand_in`(8 つの transform)、L2 の `app::output_planes::tests`(不透明な動画が失敗なしに描き直される、ポリシーの飾るカーソルの tile が去って、キャプチャが終わって取り直した後、キャプチャが乗るフレームは動画を描く)、L3 の `app::tty::gpu_tests::scanout::an_opaque_video_on_an_overlay_plane_stays_there_through_the_full_redraw`(Arc の render node の本当の検査)。注(2026-11-26、直し。judgment-log 143.7): L2 に、道の変わりでない無効化(VT から戻る、DPMS で点ける、起きる、出力が動く)でも不透明な動画がオーバーレイに残ったまま失敗なしに描き直されることの留め `an_opaque_video_on_its_overlay_is_redrawn_without_a_failure_after_any_invalidation` を足した。
4. **残り**: patch 17 は Smithay の stand-in だけを直す。ほかに不透明の領域を主張して何も記録しない要素(`frame_ops` の空のテクスチャや表せない src、`scene_bounds` のない SDF)はまだ穴を作りうる(オーバーレイがなくても、シーンが不明の後の描き直しで起きる)。HB の網(どの `PresentError::Render` でも次は合成)はそのまま残すが、合成の描き直しは同じ要素を描くので、それらの穴を直すものではない(同じ要素が穴を作り続ければ、今までどおり 9 回目で止まる。143.3 の J-11066)。
