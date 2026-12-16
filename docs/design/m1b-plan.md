# M1b 実装計画(草案、第 1 版)

設計書 `architecture-proposal.md` §8 の M1b「実機スパイク(判定ゲート)」を、実装できる粒度に落とした計画の草案。M1a(`m1a-plan.md`)の上に作る。第 0 版に計画レビュー(実現性、範囲、設計、リスクの 4 観点)の指摘を反映した版。変更点は 13 章。

- 作成: 2026-10-01(planner。読むだけで作った。追跡されたファイルは変えていない)。第 1 版も同日。
- 前提の状態: ブランチ `m1a-vulkan`、HEAD 8528182。U1(Wayfire のネスト)と U2(TTY のセッション 3)は合格。M1a の完了の文書(段階 5 の 3 の 8)は、ユーザーの指示(2026-10-01「実装を先に」)で後に回してある(`target/m1a-completion-pending.md`)。作業ツリーには M1a の残りのテストの変更(`testkit/validation_gate.rs` など)が未コミットで残っている。

## 0. 要約

- M1b は 3 つを実証し、2 つを判定する。
  - 実証: (1) 分割描画(背景の反転)を、本物の `OutputRenderer` と `DrmCompositor` の上で動かす。(2) HDR10 の出力(PQ の encode、10bit のスキャンアウト、コネクタの色状態、切り替えの状態機械、合成カーソル)を実モニタに出す。(3) ブレンド空間の比較(3 つのモデル、先に決めた判定の規則)。
  - 判定: レンダラの方式(display list、永続 FP16 シーン、encode パス、1 submit)を続けるか。ブレンド空間(ADR-004)を承認するか。
- **S3 の事実で設計を 1 点変える**: i915 は Colorspace、HDR_OUTPUT_METADATA、max bpc のどの変更も fastset にせず、full modeset を強制した(パイプが 41 ms 消え、モニタは約 3 秒暗い)【事実: `docs/research/evidence/tty-s3/README.md`】。「max bpc を有効化時に一度だけ設定すれば切り替えが fastset で済む」(設計書 §1-5、§6.6)は成り立たない。切り替えは毎回 modeset と数秒の暗転を前提にし、max bpc は色状態の一部として切り替えの commit で書く(決めること 1)。
- 順序: GPU も実機も要らないもの(koke-color、比較の数値実験、純粋な状態機械、パスの計画)→ この機械の GPU のオフラインのテスト → 偽物の上の TTY の配線 → 最後に**ユーザーの TTY のセッション 1 回**(S4、60–75 分)。比較の数値実験で kokeWM のモデルが判定の規則を満たさなければ、GPU の作業の前に止めてユーザーに聞く。Wayfire のネストのセッションは要らない。
- 新しい crate は `koke-color`(L0、M1b に移すことは承認済み)だけ。kokewm-core に `backend::tty::color`(コネクタの色状態、metadata の blob、EDID)、`output::color_switch`(切り替えの順序。KMS の型を知らない)、`app::tty::{color, hdr}`(選ぶ方針と実行)、`app::debug_scene` を足す。
- 見積り: 集中作業で 2.5–4 週(設計書 §8 の 2–3 週に koke-color の 0.5–1 週)。M1a の実測の速さでは、エージェントの作業は暦で 2–4 日と S4(9 章、決めること 9)。

## 1. 前提

### 1.1 既にあるもの(コードで確かめた)

| 部品 | 状態 | M1b で足すもの |
|---|---|---|
| koke-render | 永続 FP16 シーン、`FramePlan { scene, encode }` の固定の 2 パス(`plan.rs`)、1 submit。encode は NaN → 0 と [0, 1] の clamp だけで、8bit にだけ書く(`encode.frag`、`scene::encode_format`)。`FrameRecorder` はフレームの間 `&mut Renderer` を借りる(`frame.rs:28`)。CPU リファレンス `reference`(feature `testing`) | encode の計画(SDR / PQ)、10bit の描画先、パスの列(捕捉 → 効果 → 再開)、Backdrop の表、遅延のパイプライン |
| koke-gpu | `ImageFormat::{Rgba16Float, Bgra8Unorm, Rgba8Unorm}`、`FORMATS` は 8bit の 4 形式。`MemoryCategory` は 6 種で EffectCache はない(`memory.rs:18-31`)。重いパスは `testing` の中だけ(`testing/second.rs`、約 20 ms) | 10bit の 4 形式、`MemoryCategory::EffectCache` |
| elements | `EffectRenderer` / `EffectOps` と汎用の `BackdropElement`。実装は `RecordingRenderer` だけ。koke_render を使わない | `BackdropEffect`(elements の語彙)、要素の enum |
| vk_smithay | `OutputRenderer<'a>` は `EffectRenderer` を実装しない。1 つの `RGB_FORMATS` から render、sample、mem の形式を作り、`mem_row_bytes` は 4 バイト固定(`formats.rs:63-139`) | `EffectRenderer`、Backdrop、`set_encode`、形式の表を分ける |
| output | `OutputViewSource::View` は `EffectRenderer` を求めない(`view.rs`、段階 0 で凍結)。`OutputRenderState::draw` は窓の要素だけを作り `e.buffer()` を集める(`render_state.rs:247-268`)。`SceneSnapshot` は窓だけ | 継ぎ目の変更(4.5) |
| output::drm | `ScanoutChain`、`DrmPresenter`(保留のフリップがあれば present を断る)、`KmsScanout`(primary だけ、`[Xrgb8888, Argb8888]`。GbmDevice と render の形式は `new` でだけ使う)、`FakeScanout`。`chain_mut` は test だけ | `set_format`、`DrmPresenter::{set_format, when_idle}` |
| backend::tty | `KmsDevice::reset_color`(Colorspace、HDR_OUTPUT_METADATA、GAMMA_LUT、DEGAMMA_LUT、CTM を既定に。`kms.rs:152-186`)。`KmsSession::{pause, activate, reset}` は引数なし | コネクタの色状態の適用と記録、blob、EDID |
| app::tty | `--tty-vt-roundtrip`(`VtRoundtrip`)、`VblankClock`(`paused` の 1 つの旗)、`TtySession`、stats、`PausedOnDrop`(pause するだけで色を戻さない、`tty.rs:1145-1199`) | HDR の起動と切り替えの実行、選ぶ方針、戻しのガード、デバッグの要素 |
| 証拠 | `docs/research/evidence/hdr-probe/`(EDID の HDR 静的メタデータの解析、32 バイトの blob、atomic の要求、戻しのガード。試験 106 件。自前の GPL のコード)、`tty-run.sh` の `hdr-probe` / `hdr-probe-commit` / `hdr-restore` | kokewm-core へ移植、`s4-sdr` / `s4-hdr` |

### 1.2 実機とソースの事実

- **card1 / DP-2**(S3): コネクタ 521、CRTC 151、primary プレーン 35、PREFERRED は 3840x2160@60。始めの値は Colorspace Default、メタデータなし、max bpc 8(範囲 6–12)。EDID の HDR 静的メタデータ: EOTF は SDR、HDR ガンマ、PQ。最大 1107.1 cd/m²、フレーム平均の最大 972.2、最小 0.1064。
- **VRR は Smithay が持つ**: VRR_ENABLED は CRTC のプロパティ。`DrmSurface` は作ったときに `pending.vrr = false` にし(`surface/atomic.rs:203-209`)、commit、TEST、フリップのたびに書く(`:1186-1205`、`:1392-1413`、`:880-888`)。kokeWM は `DrmCompositor::use_vrr` を呼ばないので、**M1a は VRR を切って動いていた**。S3 の hdr-probe の `VRR_ENABLED=0` は直前の kokeWM の名残、commit の 2 回の 1 はデスクトップの名残(マスターからマスターへ引き継がれる)。
- **HDR の切り替え**(S3): TEST_ONLY は 5 通りとも ALLOW_MODESET が要る。i915 はどれも full modeset(10 bpc の 4K60 は HBR3 へ、Colorspace だけでも infoframe と VSC SDP が変わる、メタデータは pipe の bpp を 30 へ)。パイプが 41 ms 消え、モニタの暗転は約 3 秒。ioctl の 9–10 ms は NONBLOCK の commit のもので、ブロックする ALLOW_MODESET の commit は modeset が済むまで戻らない(フリップのイベントまで 119–125 ms に相当)。測ったのは 4K60 だけ。
- **プレーン 35 の IN_FORMATS**(`hdr-probe/fixtures/drm_info.json`): RC_CCS と RC_CCS_CC にも XR30 / AR30 / XB30 / AB30 がある。
- **Smithay 928d4a9**: `DrmCompositor::set_format(allocator: A, code, modifiers)`(`compositor/mod.rs:2780`。allocator は値で取る)は新しい swapchain の最初のバッファを ALLOW_MODESET の TEST_ONLY で試すだけで、何も commit しない。断られると `Mode-setting failed with buffer format` の WARN(`:1578`)。次の `queue_frame` は ALLOW_MODESET なしのフリップ。Smithay の atomic の要求に任意のプロパティを足す口はない(設計書 §6.6)。Smithay は link-status を読みも書きもしない。
- **Smithay の効果のダメージ**: framebuffer effect の下で何かが変わると、効果の矩形全体をダメージに足し、下を描き直してから `capture_framebuffer` を呼ぶ(`renderer/damage/mod.rs:688-731, 931-942`)。
- **Wayfire 0.11.0 は libwlroots-0.20(パッケージ 0.20.2)をリンクする**。wlroots は Colorspace と HDR_OUTPUT_METADATA を毎 commit、max bpc を modeset のたびに書き(`pick_max_bpc`)、modeset で link-status を GOOD にする(`~/git/wlroots` は 0.20.0-rc1、`backend/drm/atomic.c:523-540`。0.20.2 で P1 に確かめ直す)。HDR の残骸は Wayfire の復帰の commit が直す見込み【推論。S4 で確かめる】。logind は pause を届ける前にマスターを落とす(S3: 7.4 ms 以内、EACCES を 1 回見た)ので、kokeWM は VT を離れるときに色を戻せない。
- **HDR_OUTPUT_METADATA の blob は 32 バイト**(`sizeof(struct hdr_output_metadata)`。hdr-probe `hdr_metadata.rs:11-12`)。
- **M1a の計測**: 4K の FP16 シーン + encode の GPU 時間は p50 0.571–0.595 ms(144 Hz の予算の 8 %)。FP16 シーンを 2101010 にする案は要らない。

## 2. 目標と判定ゲート

### 2.1 完了条件

1. **分割描画**: `OutputRenderer` が `EffectRenderer` を実装し、反転の効果の `BackdropElement` が、ネスト(headless sway の 2 ホスト)と TTY(`DrmCompositor`)で正しく描かれる。捕捉は効果の下が変わったフレームだけで、1 フレーム 1 submit。効果の要素が消えると `EffectCache` の台帳が 0 に戻る。
2. **色**: koke-color の CPU リファレンスが規格のベクトルと、実装から独立に計算したゴールデン(6.2)を満たす。GPU の encode が、SDR では M1a と完全一致、PQ の 10bit では CPU リファレンスと ±1 コード以内。
3. **HDR の実機**: 実モニタに PQ のテストパターンと合成カーソルが正しく出る(目視と読み直したコネクタの状態)。HDR で起動、HDR ⇔ SDR の切り替え(黒フレーム、modeset、`set_format`、全面の描き直し)、注入した失敗からのロールバック、VT 往復の後の再適用、HDR の残骸からの SDR 起動、SDR への戻し(通常の終了、信号、開始の失敗、Fatal、panic のどれもガードの 1 つの経路)が動く。
4. **ブレンド空間**: 3 つのモデルの比較の報告(G-B1–B3)、比較の帯の目視(G-B4)、2.2 の規則による判定。
5. ADR-008、ADR-009 を書き、ADR-004 を承認するか置き換える。docs を実装に合わせる。
- 判定に入らない持ち越し: 遅延のスイッチ(ADR-015 / 016 の約束。i915 が IN_FENCE を待つことの確認)。作って記録するが、ゲートにしない。

### 2.2 判定ゲート(go / no-go)

閾値と規則は P0 で凍結する(決めること 4)。S4 の後の判定の記録は 14 章(2026-10-03)。

**レンダラの方式を続ける条件**(全部)
- G-R1: 分割描画の GPU テストが CPU リファレンスと一致する(不透明は完全一致、ブレンドは ±1)。捕捉 → 効果 → 再開が 1 submit。validation(同期検証込み)0 件。
- G-R2: L3(`FakeScanout` + 実 GPU + 本物の `OutputDamageTracker`)で、捕捉が効果の下のダメージのときだけ起き、二重反転が起きない。
- G-R3: 4K の分割フレーム(全面の捕捉と効果 1 つ)の GPU 時間の p50 が、M1a の 0.57 ms に対して +1 ms 以下。`#[ignore]` の計測、validation なし。
- G-R4: S4 の `split` と `hdr-pattern` の定常(modeset と resume のフレームを除く。tty_report の既存の定義)で取りこぼし 0、needs_sync 0、IN_FENCE の implicit 0、validation 0。`hdr-roundtrip` で `census after resume changes=[]`。目視で反転と HDR が正しい。

**no-go の条件**(どれか 1 つ。当面は xray だけ(設計書 §9)にして ADR-003 を見直す)
- 分割したパスが、`EffectRenderer` / `EffectOps` の契約を変えずには 1 submit に収まらない。
- Smithay の patch(ソフトフォーク)が要る。
- 二重捕捉を、効果の下で永続シーンを切らずには防げない。
- 期限: 分割描画の作業(R1 の分割、G2 の分割、G3)が見積りの 1.5 倍を超えたら、xray だけを選んでユーザーに知らせる。
- PQ の encode や 10bit が実機で成り立たなければ、research 04 の案 B(10bit + CRTC の LUT)を再評価する。

**ブレンド空間(ADR-004)**: C2 は 3 つのモデル(`RefWhiteExtended` = kokeWM、`PeakRelative` = KWin 方式、`LinearLight`)のすべてで G-B1–B3 を計算する。
- G-B1 SDR の一貫性(量子化の前): SDR の内容どうしの半透明の合成を、SDR 出力と HDR 出力の絶対輝度で比べた ΔE_ITP。構造の検査で、kokeWM は数値誤差(≤ 1e-9)を除いて 0 でなければならない。ほかは記録する。
- G-B2 FP16 の精度(量子化の前のコード値): 0.005–10000 cd/m² と BT.2020 の原色(BT.709 では負)を、ブレンド空間 → FP16 → PQ にしたコード値と f64 のコード値の差が 0.5 コード以下(量子化した後なら ±1)。
- G-B3 ハイライトの上の半透明(量子化の前): 中立の半透明(α = 0.25 / 0.5 / 0.75)を BT.2020 の赤と緑の 1000 と 4000 cd/m² に重ねたときの ICtCp の色相角の変化。α に単調であること。
- G-B4 目視: 比較の帯の KWin 方式と linear の列を、kokeWM の列と比べて「良い / 同じ / 悪い」でユーザーが記録する(手順書の表)。
- **規則**: kokeWM が G-B1 と G-B2 を満たし、G-B3 の色相の変化が 2° 以下か最良のモデルとの差が 0.5° 以内で、G-B4 でユーザーがどちらの列も「良い」としなければ、ADR-004 を承認する。満たさなければ、G-B3 の最良のモデルで ADR-004 を置き換える新しい ADR を書く(ユーザーの承認の後)。
- **止める点**: C2 で kokeWM が G-B1–B3 の規則を満たさなければ、encode の式がブレンド空間に依存するので、G2 の前に止めてユーザーに聞く。
- **C2 の結果(2026-10-02)**: kokeWM は G-B1 を満たし(7.3e-11)、G-B2 と G-B3 を外れた。そこで止める点で止まり、ユーザーに聞いた。
  - G-B2: BT.2020 の原色の 107 / 284 の刺激が外れた(最大 155.9 コード。どれも BT.2020 で 0 のチャンネルのずれで、ΔE_ITP は最大 0.178)。中立は 0.098 コードで規則の中。
  - G-B3: 角度の規則を 36 の場合のうち 6 で超え、12 の列のうち 8 が α に単調でない。
  - 計画の 3 つのモデルも、止まった後にユーザーが求めた変種 V1–V3 も、G-B1–B3 を満たさない。G-B3 の角度の規則はすべての候補が外れるので、候補を見分けない。規則の分岐(「G-B3 の最良のモデルで置き換える」)は、置き換えるモデルを指さない。
  - **ユーザーの決定(2026-10-02): ブレンド空間は ADR-004 のまま**。kokeWM に固有の弱点(BT.2020 で飽和した HDR のハイライトの上の半透明の色相が、α に単調でない)は M5 で見直す。
  - G-B4 は、規則がすでに G-B2 と G-B3 で外れたので、判定を変えない。S4 で記録として行うかは未定。
  - `blend_space_report` は規則を assert しない(報告には各候補の規則の判定を残す)。決定のときの kokeWM の値が悪くならないことを assert する: G-B1 ≤ 1e-9、G-B2 のどの刺激も ΔE_ITP ≤ 0.2 で中立はコードの規則の中、G-B3 の単調でない列 ≤ 8。
  - 比較の表、代わりの案の代償、回帰の見張りは ADR-004 の追記(2026-10-02)。表は `target/m1b-c2/blend_space_report.md`。

## 3. この計画で裁定したこと

- **koke-color の範囲**(L0): 符号付き gamma 2.2、PQ、linear、BT.709 / BT.2020 の原色と行列(白色点は D65 どうしだけ)、`BlendSpace`(ADR-004 決定 1 の唯一の定義)、輝度の対応、encode の計画とその逆、出力の色、比較のモデル。トーンマップ、色記述の登録簿、Bradford、HLG、ICC、surface ごとの変換は M5。
- **KMS の知識は backend::tty に置く**: Colorspace の enum、32 バイトの blob、max bpc、EDID の解析、`ConnectorColor` トレイト。output と koke-color は KMS を知らない。選ぶ方針(EDID がないときの値、CLI、203 の既定)は `app::tty::color`。
- **VRR に触らない**: Smithay が VRR_ENABLED の唯一の書き手で、既定の false のまま(1.2)。色状態には入れない。stats は VRR_ENABLED を読んで記録するだけ。方針は M5 の `use_vrr`。
- **EDID**: hdr-probe の HDR 静的メタデータの解析を試験ごと移植する。libdisplay-info は入れない(設計書 §6.6 からの逸脱。決めること 3)。
- **HDR のメタデータ**: 原色は BT.2020、白は D65、最大 = EDID の最大(1107)、MaxCLL = 最大、MaxFALL = フレーム平均の最大(972)、最小 = EDID の最小。EDID になければ 1000 / 400 / 0.005。SDR の白(reference white)は既定 203 cd/m²、`--tty-sdr-white` で変える。
- **10bit の形式**: koke-gpu は 10bit の 4 形式の能力(描画先とサンプル)をそのまま報告する。クライアントに広告しない(dmabuf feedback、wl_shm)という kokeWM の方針は、vk_smithay の表の分け方で決める。
- **内部の模様は単色の要素**: PQ の段、BT.709 / BT.2020 のパッチ、灰色の段、比較の帯は `SolidColorRenderElement` で描く(色は f32 のまま、clamp なしで FP16 のシーンに入る。`vk_smithay/frame_ops.rs:245`、`solid.frag`)。メモリのバッファは AA のカーソル(8bit の premultiplied ARGB8888)だけ。FP16 の `ImportMem` は作らない。
- **SDR の encode は M1a の式のまま**。M1a の GPU のゴールデンは完全一致のまま残す。
- **PQ の encode**: NaN / Inf → 0 → 符号付き gamma 2.2 の decode → BT.709 → BT.2020 の行列 → ×(reference white / 10000)→ [0, 1] に clamp → PQ → 10bit。トーンマップはしない(ピークより上はモニタがまとめる。M5)。シーンでは clamp も色域のクリッピングもしない。
- **書く状態**: コネクタの Colorspace、HDR_OUTPUT_METADATA、max bpc、link-status = Good と、CRTC の GAMMA_LUT、DEGAMMA_LUT、CTM(M1a の `reset_color` を引き継ぐ。M1b では常に恒等)。VRR_ENABLED は書かない。
  - **追記(2026-10-02、統合担当。T2 のレビューから)**: link-status = Good を足した。コネクタにそのプロパティがあれば、SDR でも HDR でも、どの色の commit にも入れる。カーネルは BAD を自分では戻さず(atomic の commit では戻らない)、userspace が Good を書いた modeset でリンクを学習し直す。wlroots は modeset のたびに Good を書き(1.2)、Smithay は link-status を扱わない。書かないと、一度 BAD になった後のどの色の書き込みも読み直しが BAD のままになり、この計画の「link-status が BAD ならロールバック」(下の色状態の commit、8 章)が画面を戻せない(SDR へのロールバックも、ガードの戻しも失敗する)。リンクが Good の間は、カーネルはこの書き込みを無視する。読み直しの BAD は、その commit のリンクの学習の失敗(`LinkBad`)と読む。
- **色状態の commit**: TEST_ONLY(ALLOW_MODESET)→ ブロックする commit(ALLOW_MODESET、イベントなし。Smithay の通知が自分のフリップと取り違えるため)→ 読み直し(書いた 6 項目と link-status)。ALLOW_MODESET なしの試行はしない(S3 で常に EINVAL)。1 回で 120 ms 以上、ロールバックを含めて約 250 ms メインスレッドが止まる(設計書 §3.2 の「待ち禁止の唯一の例外」)。その間は時計を保留し(4.5)、保留のフリップはない。段ごとの時間を stats に残す。link-status が BAD なら Apply の失敗としてロールバックする。
- **出力の色は 1 つの選択から**: コネクタの状態、スキャンアウトの深さ、encode の計画を `OutputColorChoice` にまとめる(フィールドは非公開で、`choose` だけが作る。SDR = {Default、メタデータなし、8 bpc} + 8bit + Sdr、HDR = {BT2020_RGB、メタデータ、10 bpc} + 10bit + Pq)。app が出力ごとに望ましい選択(`desired`)を持ち、KmsDevice は書いた状態(`written`)だけを覚える(差分と戻しのため)。present の前に、書いたコネクタの種類、チェーンの深さ、シーンの計画の 3 つが一致することを確かめ、違えば描かずに黒を出して ERROR。koke-render も、Pq の計画で 8bit の描画先に書くことを契約のエラーにする。
- **切り替えの途中の pause は、resume で切り替えを完了する**: pause が来たら(どの段でも)切り替えの目標を `desired` にする。resume はどの場合も `desired` 全体を一度に適用する(activate が CRTC の消えた間にコネクタの状態を書く → `set_format` → `set_color` → reset_state の後の最初のフレームの modeset(activate が全出力を切った後なので))。resume はもともと modeset なので代償はない。失敗したら SDR の選択で同じ経路をやり直し、それも失敗したら Fatal。Apply の EACCES / EPERM(logind が pause の前にマスターを落とした)と DeviceInactive は `NotMaster` / `Inactive` とし、pause と同じに扱う(ロールバックも Fatal もしない)。
- **切り替えの最初のフレーム**: `set_format` の後、まずふつうのフリップで出す。i915 が断ったら(Smithay のページフリップの commit の失敗。ページフリップの経路では、描画のときの TEST_ONLY は断らず、通らない要素を primary プレーンで描く)、`reset_state` の後で同じフレームをもう一度出す。セッションの中ではこれもふつうのページフリップ(Smithay の Full のフレーム: 空にならず、使えるプレーンをすべて入れ、プレーンの試験をやり直す。描くのは buffer age のとおりで、全面を描き直すのは、最初のフレームが断られたときに `DrmPresenter` が中身を忘れたから)で modeset ではなく、modeset でしか通らない拒否はロールバックになる(2026-10-03 の直し、14.5)。どちらになったかを記録する。
- **黒フレームは残す**: 古い XR24 の画素が PQ として読まれると、最大 10000 cd/m² のコードになる。黒は PQ でも 0。
- **戻しはガードがする**: `PausedOnDrop` を `ReleasedOnDrop` にし、装置が active で `written` が既定でなければ、SDR の既定を書いてから pause する。通常の終了、INT / TERM / HUP(同じ終了の経路、`app/stop.rs`)、開始の失敗、Fatal、panic の巻き戻しが 1 つの経路を通る。マスターがなければ書かずに `color restore skipped: session paused`、書けば `color restore ok read_back …` をログに出す。KILL では戻らない(残骸の試験はそれを使う)。
- **分割描画のデモは「反転」**: 捕まえた背景を効果のパス(中間画像を描画先、シーンを入力)で処理し、LOAD でシーンを再開する。反転は SDR の範囲(clamp した [0, 1])で `1 - c`。M1b は M1a の「encode の範囲 = 描いた範囲の和集合」の規則のままで、`begin_frame`、`Repair`、`scanout_encode_damage` を使わない(ADR-011 追記 4 の座標の揃えは M3 へ)。
- **Backdrop は論理ハンドル(ADR-003 決定 2 のまま)**: ハンドルは出力ごとの Backdrop の表(シーンと一緒に持つ)の鍵。捕捉は鍵を予約するだけで、画像は `finish` が確保か再利用し(台帳 `EffectCache`)、submit が成功したときだけ有効にする(SceneHistory と同じチケットの形)。有効でない鍵は何も描かない。最後のハンドルが落ちた鍵の画像は次の finish で retire する。プールは M4。
- **カーソル**: 手続きで作る矢印(AA の縁つき、premultiplied の ARGB8888)を `MemoryRenderBuffer` にして合成する。位置は台本(時刻の関数)。xcursor のテーマは M2。

## 4. モジュールの設計

### 4.1 層と依存

- koke-render → koke-color、kokewm-core → koke-color は ADR-007 の表と `check-deps.sh` の `allowed` で許可済み。`external` に `[koke-color]="thiserror"` を足す(ない member は check-deps が落とす)。
- koke-color は thiserror の `ColorError` と `#![warn(missing_docs)]`(ADR-007 決定 6)。`metrics` は `#[cfg(any(test, feature = "testing"))]` にし、`scripts/test-features.sh` に足す。
- kokewm-core の中の向き: `backend::tty::color` は app と output に依存しない。`output::color_switch` は選択を不透明な型 `C` として扱う。`output::drm` は backend::tty に依存しない(architecture.md)。app::tty がこれらと koke-color を組む。smallvec は足さない。

### 4.2 koke-color(色の唯一の定義を、CPU のリファレンス付きで提供する)

```rust
pub enum TransferFunction { Gamma22, Pq, Linear }      // Gamma22 は符号付き
pub struct Primaries { /* r, g, b, white の xy */ }      // BT709, BT2020
pub struct Mat3(pub [[f64; 3]; 3]);
pub fn rgb_to_rgb(from: &Primaries, to: &Primaries) -> Result<Mat3, ColorError>; // 白色点が違えば Err
pub struct Nits(f64);
/// ADR-004 決定 1: BT.709、符号付き gamma 2.2、1.0 = reference white、拡張範囲。
pub struct BlendSpace;
impl BlendSpace {
    pub const MAX_HEADROOM: f64; pub const NEG_RANGE: f64;   // FP16 で保つ範囲(決定 4)
    pub fn to_display_nits(rgb: [f64; 3], reference_white: Nits) -> [f64; 3];   // BT.709 の linear、cd/m²
    pub fn from_display_nits(nits: [f64; 3], reference_white: Nits) -> [f64; 3];
}
pub struct DisplayLuminance { pub peak: Nits, pub max_frame_average: Nits, pub min: Nits }
pub enum OutputColor { Sdr, Hdr10 { reference_white: Nits, display: DisplayLuminance } }
pub struct EncodePlan { /* Sdr | Pq { matrix, scale } */ }
impl OutputColor { pub fn encode_plan(&self) -> EncodePlan; }
impl EncodePlan {
    pub fn apply(&self, blend_rgb: [f64; 3]) -> [f64; 3];                     // シェーダと同じ式(0..1 のコード値)
    pub fn invert(&self, code: [f64; 3]) -> Result<[f64; 3], ColorError>;    // [0, 1] のコード値 → ブレンド空間
}
pub fn sanitize(x: f64) -> f64;                          // NaN / Inf → 0
pub mod alpha { /* unpremultiply → 変換 → premultiply の規則。GPU で使うのは M5 */ }
pub trait BlendModel { /* 半透明の合成を表示の cd/m² で返す */ }
pub mod blend_models { /* RefWhiteExtended(BlendSpace と EncodePlan を包む)、PeakRelative(1.0 = ピーク、拡張範囲なし)、LinearLight */ }
#[cfg(any(test, feature = "testing"))]
pub mod metrics { /* ICtCp、ΔE_ITP(BT.2124)、色相角 */ }
```
- proptest: `RefWhiteExtended` の合成を encode したものが `OutputColor::encode_plan().apply` と等しい(ゲートと GPU が同じ定義を使う)。`invert` は `apply` の逆。

### 4.3 koke-render

- `FrameRecorder::finish(self, encode: EncodeDamage, color: &EncodePlan)`。`plan::EncodePush` は `Sdr { opaque }` と `Pq { matrix(3 x vec4), scale, opaque }`(1 つの encode シェーダが push の種類で分ける。SDR の経路は M1a の式そのまま)。
- 描画先: `encode_format` に XR30 / AR30 → `A2R10G10B10_UNORM`、XB30 / AB30 → `A2B10G10R10_UNORM`。encode のパイプラインは形式ごとに起動時に作る。Pq の計画と 8bit の描画先は `ContractError::EncodeTarget`(ADR-014 決定 4)。
- 分割したパス:
  - 出力ごとの Backdrop の表 `Backdrops` を `SceneBuffer` と一緒に `frame()` に渡す。`FrameRecorder::capture(region: Rect<i32, Framebuffer>, effect: BackdropEffect) -> BackdropKey` が捕捉を積んで鍵を返し、`DrawOp::Backdrop { key, dst, damage }` が描く(捕捉の先が Backdrop であることを型で守る)。`BackdropEffect::{Copy, Invert}`(M4 で Blur)。
  - `FramePlan` を順序付きの `Vec<Pass>`(シーン / 効果 / シーンの再開(`Load::Preserve`)/ encode)にする。全部で 1 submit。Capture がなければ M1a と同じ計画(R1 の回帰)。
  - `finish` が鍵の画像を確保か再利用し(描画先かつサンプル可、`MemoryCategory::EffectCache`)、成功した submit で有効にする。
- 遅延のパイプライン: 製品の `PipelineKind::Delay`(シェーダは `compile-shaders.sh`、spirv-val、`shaders_match_sources`、`spirv_iface` を通す)。`FrameRecorder::delay(iterations)`。上限は 40 ms に相当する回数で、超えたら Err。ms から回数への換算は G2 で測った A770 の値(近似)。
- CPU リファレンス(`reference`): `RefFrame` が Capture / Invert / 再開、10bit の描画先、koke-color の `EncodePlan::apply` による encode を実行する。

### 4.4 koke-gpu

- `ImageFormat::{A2r10g10b10Unorm, A2b10g10r10Unorm}`、`FORMATS` に XR30 / AR30 / XB30 / AB30(`pixel_bytes` 4)。描画先とサンプルの能力をそのまま調べて報告する。形式のテスト(項目の数、`ImageFormat` との対応)を直す。
- `MemoryCategory::EffectCache` と台帳のキー。新しい unsafe はない見込み。

### 4.5 kokewm-core

**vk_smithay**
- `impl EffectRenderer for OutputRenderer<'_>`: `type Backdrop = VkBackdrop`(`BackdropKey` を数える Rc。`Clone + 'static`)。`capture_backdrop(region, effect)` は `FrameRecorder::capture`、`draw_backdrop` は `DrawOp::Backdrop`。`elements::effect::BackdropEffect` から koke-render の型への変換は `frame_ops` の 1 か所(ADR-003 決定 1 と同じ)。
- `OutputScene` が `SceneBuffer`、`Backdrops`、encode の計画を持ち、`OutputSceneOps::set_encode` を実装する。
- 形式の表を分ける: render(8bit と 10bit。`DrmCompositor` との交わりのため)、sample と mem(8bit のまま)。

**output**(継ぎ目の変更。P2 で型検査)
- `OutputSceneOps::set_encode(&EncodePlan)`(`FakeOutputScene` は記録する)。`OutputRenderState::set_color(plan)` が `set_encode` と `invalidate_render_state(ColorChanged)` を 1 つの操作にする(ADR-011 決定 5、6。別の epoch は持たない)。
- `OutputViewSource::View<'a>` に `EffectRenderer` の境界を足す(GAT の境界。seam の compile 実験をやり直す)。
- `SceneSnapshot` にデータだけのオーバーレイ(メモリのバッファと位置、単色の矩形、Backdrop の矩形と効果、カーソル)。`elements::scene` がそれを `OutputElement` にし、Backdrop の Id は `OutputRenderState::draw` の中で (鍵, `RenderEpoch`) から作る。
- `OutputElement<R>`(`render_elements!`、`pub(crate)`、`R: EffectRenderer + ImportAll`): 窓のサーフェス、Backdrop、メモリのバッファ、単色。前面から カーソル → デバッグ → 窓。`client_buffer() -> Option<&Buffer>` が `e.buffer()` を置き換える。

**output::color_switch**(純粋。1 出力の色の切り替えの順序を決める。`VtRoundtrip`、`VblankClock` と同じく事象を受けて行動を返す)
```rust
pub(crate) struct ColorSwitch<C: Clone> { /* Idle | Holding | WaitingFlip | ShowingBlack | Applying | SettingFormat | ShowingFirst | RollingBack | Interrupted */ }
pub(crate) enum StepResult { Ok, Failed, SessionGone }          // SessionGone = NotMaster / Inactive
pub(crate) enum SwitchEvent<C> { Requested { from: C, to: C }, NoFlipPending, Flipped, Applied(StepResult),
    FormatSet(StepResult), FirstFrameRefused, Paused, Resumed }
pub(crate) enum SwitchAction<C> { Hold, PresentBlack, Apply(C), SetFormat(C), UseColor(C), PresentFull,
    ResetStateAndPresent, Release, CompleteOnResume(C), Fatal }
impl<C: Clone> ColorSwitch<C> { pub(crate) fn handle(&mut self, ev: SwitchEvent<C>) -> Vec<SwitchAction<C>>; }
```
- ロールバック: Apply、SetFormat、最初のフレーム(reset_state のやり直しの後も)が `Failed` なら、元の選択で Apply → SetFormat(深さが違うときだけ。駆動側が chain の深さを見る)→ UseColor → 全面。ロールバックが `Failed` なら Fatal(終了コード 4。戻しはガード)。
- `SessionGone` と `Paused` は、どの段でも `CompleteOnResume(to)`(ロールバックも Fatal もしない)。同じ選択の要求は何もしない。切り替え中の要求は 1 つだけ待たせる。

**backend::tty**(KMS の色の仕組み)
- `color`: `Colorspace { Default, Bt2020Rgb }`、`HdrStaticMetadata`(`to_blob() -> [u8; 32]`、`from_blob`。hdr-probe から試験ごと移植)、`ConnectorColorState { colorspace, hdr_metadata: Option<HdrStaticMetadata>, max_bpc }`(CRTC の LUT / CTM は常に恒等として同じ commit で書く)。`edid`: EDID の blob から `HdrSink`。
- `trait ConnectorColor { fn apply(&mut self, s: &ConnectorColorState) -> Result<ReadBack, ColorApplyError>; fn written(&self) -> &ConnectorColorState; fn restore_default(&mut self) -> Restored; }`。`ColorApplyError::{Refused, NotMaster, Inactive, ReadBackMismatch, LinkBad}`(NotMaster / Inactive の分け方は `output/drm/kms.rs` の `drm_error` と同じで、AUTH_MAGIC で確かめる)。`Restored::{Written, AlreadyDefault, SessionLost}`。
- `KmsDevice`: `reset_color` を `apply` に一般化する(違うときだけ commit)。blob を持つ: 新しい blob は commit が通った後に古い blob を、断られたら新しい blob を破棄し、終了でも破棄する(台帳のキー `kms.property_blob`)。`KmsSession::activate(&ConnectorColorState)` と `reset(&ConnectorColorState)` は状態を引数に取る(装置は方針を持たない)。
- `ReleasedOnDrop<K: KmsSession + ConnectorColor>`(`PausedOnDrop` の改名): `release()` と Drop で、active かつ `written` が既定でなければ `restore_default` → pause。

**output::drm**
- `ScanoutDepth { Bits8, Bits10 }` と `fourccs()`(XR30, AR30 / XR24, AR24。`KmsScanout::new`、`set_format`、`FakeScanout` が共有)。
- `ScanoutChain::set_format(depth)`。`KmsScanout` は GbmDevice の複製と render の FormatSet を持ち、RENDERING | SCANOUT の新しい `GbmAllocator` と、その fourcc の修飾子を FormatSet から選んで `DrmCompositor::set_format` に渡す。
- `DrmPresenter::set_format(depth)`(フリップが保留なら `FlipPending`、後で buffer の age をリセット)と `DrmPresenter::when_idle(f)`(保留がないときだけ `f` を呼ぶ。色の Apply をこれで包む)。

**app**
- `app::tty::color`: `choose(mode, sink: Option<&HdrSink>, overrides) -> Result<OutputColorChoice, ColorChoiceError>`。アクセサは `connector()`、`depth()`、`color()`。
- `app::tty::hdr`(新): `ColorSwitch` の行動を実行する。`OutputRenderState<S, DrmPresenter<C>>`、`OutputViewSource`、`ConnectorColor` に対して汎用。resume の適用、3 つの一致の検査、stats の切り替えの行(段ごとの時刻、Apply の ms、最初のフレームの経路、link-status、VRR_ENABLED の読み)。失敗の注入はここのデコレータ(`Failing<K>`、`Failing<C>`)で、backend と output にデバッグの旗を持ち込まない。
- `VblankClock::hold()` / `release()`: 保留かセッションの pause のどちらかがあれば描かない。
- CLI(TTY): `--tty-hdr on|off`(起動時)、`--tty-hdr-toggle T1,T2,...`(起動からの秒。純粋な `HdrSchedule`)、`--tty-sdr-white NITS`、`--debug-fail-hdr-first-frame N`(n 回目の切り替えの最初のフレームを、reset_state のやり直しも含めて断る)。`--tty-check` と `--tty-hdr on` は一緒に使えない(使い方のエラー。`--tty-check` は M1a のまま色を書かない)。
- デバッグ(ネストと TTY): `--debug-invert X,Y,W,H`、`--debug-invert-moving W,H`(カーソルと同じ台本の経路)、`--debug-hdr-pattern`(PQ の段 0.1–10000 cd/m²、BT.709 / BT.2020 のパッチ、灰色の段、比較の帯)、`--debug-cursor`、`--debug-gpu-delay MS`(1–40)。
- `app::debug_scene`: `SceneSnapshot` のオーバーレイを作る(色は koke-color で計算する)。比較の帯: kokeWM の列は本物の半透明の単色をハイライトの単色に重ねる。KWin 方式と linear の列は、CPU で求めた目標の PQ コードを `EncodePlan::invert` でブレンド空間の値にした不透明の単色。ハイライトはモニタのピークより下に置く。

**scripts と e2e**
- `tty-run.sh`: シナリオ `s4-sdr`、`s4-hdr`(7 章)。precheck を名前でなく spec の `kind` で分ける。HDR の kokewm の実行では hdr-probe の binary と `hdr-restore --dry-run` も確かめる。HDR の実行の抜け方の文と `kokewm_next_step`(終了コードと戻しのログ行から)。`leftover-make` は `timeout --signal=KILL` で止め、137 を成功とみなす。`s4-hdr` の始めにモニタの HDR 設定の確認を求める。許可リストに Smithay の `Mode-setting failed with buffer format` と `New screen configuration invalid!` を足す(設計した退避の kokeWM の INFO が続くときだけ。tty_report も同じ)。
- `tty_report`: 新しい実行の `Expectations::of`(切り替えの行、読み直し、ロールバック、戻しの行)。
- ネストの e2e: 反転(grim の正解は CPU で反転した模様)、遅延(ホストが fence を待ち、崩れない)。

## 5. 作業の分け方

規則は M1a と同じ: テストを先に書き赤を見る。ビルドとテストは `flock target/locks/build.lock` の下で `scripts/capped.sh`。`WAYLAND_DISPLAY`、`WAYLAND_SOCKET`、`DISPLAY`、`DBUS_SESSION_BUS_ADDRESS` を外す。`/tmp` に書かない。変異は写しと別の target でだけ。作業者ごとに worktree と `CARGO_TARGET_DIR`。エージェントは VT、DRM マスター、logind に触らない。**S4 の間は、`/dev/dri/card*` を開くものと VK_KHR_display のインスタンスを作るもの(vulkaninfo、GPU テスト、e2e、drm_info、card1 の ignored テスト)を回さない**(誰もマスターでないときに primary node を開くとマスターになる。hdr-probe `safety.rs`)。

### 段階 0: 準備(統合担当)

- P0: M1a の残りのコードがコミットされた木から、ブランチ `m1b`(決めること 8)。この計画のレビュー(Claude レビュー班、3 観点 + 反証役 1)とユーザーの決定(12 章。閾値の凍結を含む)。
- P1(デスクトップが active な間に、読むだけ): render node の GBM で XR30 の `SCANOUT | RENDERING` の BO を 4 修飾子で作れるか、koke-gpu の render node の問い合わせで 10bit の描画先の修飾子、fixture のプレーン 35 の IN_FORMATS、wlroots 0.20.2 の `atomic.c`(Colorspace の扱い、メタデータと VRR の毎 commit、`pick_max_bpc`、link-status)。
- P2 継ぎ目(型検査だけ): `EffectOps::capture_backdrop` の効果の引数、`OutputViewSource::View: EffectRenderer`、`OutputSceneOps::set_encode`、`InvalidateReason::ColorChanged`、`SceneSnapshot` のオーバーレイ、`OutputElement` の空の形と `client_buffer`、`ScanoutChain::set_format`、`ConnectorColor`、`KmsSession::activate(&state)` / `reset(&state)`。

**依存**: C1 → C2(止める点)、R1、K3。P2 → K1、K2、G1。K1 → K3、T2。R1 + G1 + C2 → G2 → G3 → G3b → G4。G1 → T1。K2 + K3 + T1 + T2 + G3b → T3 → T4、T5。

### 段階 1: 純粋な部品(GPU なし、`check.sh`。並行)

| ID | 内容 | 主なテスト |
|---|---|---|
| C1 | koke-color(4.2) | PQ の参照値(0、0.1、1、100、203、1000、10000 cd/m²)、独立のゴールデン(6.2)、709 → 2020 の行列(BT.2087)と逆、符号付き gamma 2.2 の往復(負を含む)、NaN / Inf → 0、`EncodePlan::Sdr` が clamp だけ、`invert` と `apply`、`RefWhiteExtended` と `encode_plan` の一致 |
| C2 | 比較の数値実験: G-B1–B3(3 つのモデル)と事前 encode カーソル(6.3)。表を `target/` に書き、凍結した規則を assert する(2026-10-02 の決定の後は、規則の判定を記録し、kokeWM の値の後退を assert する。2.2) | `blend_space_report`、`pre_encoded_cursor_report`(決定的、ミリ秒) |
| K1 | `backend::tty::color`、`edid`、blob(移植) | blob の配置と `from_blob` の往復、EDID の表(HDR ブロックなし、輝度なし、壊れたブロック)、要求の組み立て(コネクタ 3 + CRTC 3。残った LUT / CTM を SDR でも HDR でも戻す)、偽物の上の blob の寿命(断られた新しい blob、置き換えた古い blob、N 回の切り替えで台帳が基準線に戻る) |
| K2 | `output::color_switch` | 遷移の表(SDR → HDR、HDR → SDR)、各段の Failed → ロールバック、ロールバックの Failed → Fatal、各段の SessionGone と Paused → `CompleteOnResume`(`Apply(元)` も Fatal も出ない)、最初のフレームの拒否 → reset_state、同じ選択は何もしない、切り替え中の要求は 1 つ待つ |
| K3 | `app::tty::color`、`HdrSchedule`、CLI | `choose` の表(EDID なし、PQ なし、上書き)、選択は SDR / HDR の 2 つの組だけ、CLI の表(矛盾、上限) |
| R1 | koke-render の計画と CPU リファレンス(4.3) | Capture の前後でパスが分かれる、効果のパスの area、再開は Preserve、Capture がなければ M1a と同じ計画、`RefFrame` の反転の手計算、10bit の量子化、Pq + 8bit → `EncodeTarget`、遅延の上限超え → Err |

### 段階 2: GPU(この機械の GPU、`check-gpu.sh`。デスクトップと GPU を分け合う規則は M1a と同じ)

| ID | 内容 | 主なテスト |
|---|---|---|
| G1 | koke-gpu の 10bit と `EffectCache`(4.4) | XR30 / XB30 の GBM BO を描画先として import(LINEAR、4_TILED、RC_CCS、RC_CCS_CC)、描いて独立した読み手が読み戻す(±1)、validation 0 |
| G2 | koke-render の encode、分割パス、遅延 | SDR は M1a のゴールデンと完全一致。PQ の 10bit は `EncodePlan::apply` と ±1 コード(段の輝度、BT.2020 の原色、負、> 1、NaN、C1 のゴールデン)。反転の分割パスが `RefFrame` と一致し 1 submit。比較の帯の往復(目標のコード → `invert` → 単色 → FP16 → GPU の encode が ±1 コード)。遅延の換算の計測と上限。`measure_split_4k`(`#[ignore]`、G-R3) |
| G3 | vk_smithay(4.5) | `EffectRenderer` のコンパイルの契約。L3: 効果の下が変わったときだけ捕捉、二重反転なし、`invalidate_render_state` の後に捕まえ直す、要素を消すと `EffectCache` が 0、finish しない / 失敗したフレームの Backdrop は描かない。`set_color` が epoch と age を一度に変える。sample と mem の形式に 10bit がない |
| G3b | 要素とデバッグの場面: `OutputElement`、オーバーレイ、`app::debug_scene`、デバッグの CLI | `OutputElement<OutputRenderer>` の契約(`elements_fit_damage_tracker_and_drm_compositor` の形)、`client_buffer` は窓だけ、模様の色は koke-color の値、明るいパッチは 5 % 以下、カーソルと動く反転の経路は時刻の純関数 |
| G4 | ネストの e2e | gles2 と vulkan のホストで: 反転(grim が CPU で反転した模様と一致)、遅延 25 ms(ホストが fence を待ち、grim が一致)。L3: 遅延のフレームで `gpu_done` が提示の前に真 |

### 段階 3: TTY への配線(偽物の上。`check.sh` と `check-gpu.sh`)

| ID | 内容 | 主なテスト |
|---|---|---|
| T1 | `set_format`(`KmsScanout`、`FakeScanout`)、`DrmPresenter::{set_format, when_idle}` | 形式の切り替えと journal、渡す修飾子が render の形式のその fourcc の修飾子と等しい、XR30 がなければ Err、保留中は `FlipPending`、後で age がリセット |
| T2 | `KmsDevice` の色(`apply`、`written`、blob、`activate(&s)` / `reset(&s)`)、`ReleasedOnDrop` | 要求の組み立て(純粋)。FakeKms で: activate が渡した状態を書く、HDR を書いた後に開始が失敗(チェーンの TEST の拒否)→ 戻してから pause、exit なしの Drop → 戻す、panic の巻き戻し → 戻す、pause 中の終了 → commit せず SessionLost のログ、`--tty-check` → 何も書かない、EACCES → NotMaster |
| T3 | `app::tty::hdr`(起動、台本、実行、黒フレーム、ロールバック、resume の適用、3 つの一致、時計の保留、stats) | L2(`FakeScanout<MemfdAllocator>` + `RecordingRenderer` + `FakeOutputScene` + FakeKms): HDR で起動すると最初の commit の前に色が書かれ 10bit のチェーン、journal の順(保留 → フリップ待ち → 黒 → idle での Apply → set_format → set_color → 全面 → 解放)、段ごとの注入した失敗 → ロールバック、ロールバックの失敗 → 終了コード 4 と戻し、各段(Apply、SetFormat、UseColor)の後の pause → resume の最初の提示の深さと計画が activate の書いた状態と合う、EACCES → pause → resume で HDR の Apply はちょうど 1 回で終了 0、不一致 → 黒と ERROR、保留 + pause + resume で解放まで描かない。L3 の煙の試験 2–3 本 |
| T4 | 明るさの関門 | L3(`FakeScanout` + 実 GPU)で S4 の HDR の各場面(模様、帯、カーソル、クライアントの代わりの全面の SDR の白)を描き、10bit のコードを読み戻す: PQ(1000 cd/m²)より上の面積 ≤ 5 %、平均 ≤ 250 cd/m²(輝度 Y の平均。2026-10-02 のユーザーの決定。CTA-861.3 のフレーム平均(maxRGB)も記録する)、SDR の内容 ≤ PQ(203) + 1 |
| T5 | `tty-run.sh`、`tty_report` | `tty_report` の表のテスト、`--dry-run s4-sdr s4-hdr` の出力、`--dry-run` の全 argv を CLI のパーサに通す、BUILD が違うと `--dry-run hdr-toggle` が FAIL、許可リストの受理と拒否の表 |

**CP-M1b の候補**: レビュー班(3 観点: 色と encode の正しさ / KMS とセッションの安全(戻しの経路の点検表を含む)/ 資源の寿命と同期。反証役 1)、修正、`check.sh` と `check-gpu.sh`(全パッケージ、e2e の 2 ホスト)、validation 0、文書(ADR-008 / 009 の草案、ADR-004 の比較の結果、architecture.md)、コミット(直前に gpg-agent をユーザーに準備してもらう)。

**G6**(S4 の前の関門。短いやり直しのセッションも毎回): 候補のビルドで `target/tty-subject` を作り、ユーザーが終わりを告げるまで木を変えない(メモは `target/` に)。`--dry-run s4-sdr s4-hdr` が通る。hdr-probe の binary があり `hdr-restore --dry-run` が通る。T4 が通る。スマートフォンで読める手順書(抜け方、各実行で見ること、問い、G-B4 の表、モニタの設定)。

### 段階 4: ユーザーの TTY のセッション S4(7 章)

### 段階 5: 解析、判定、文書

- S4 の後、tty2 が見えている間に、エージェントが card1 の守られた読み手(`card.rs:374-400` の形)で DP-2 の Colorspace、HDR_OUTPUT_METADATA、max bpc、VRR_ENABLED を読み、Wayfire への引き継ぎを確かめる。
- 解析(解析役 1 + 数値の検算役 1、tty_report の上で)、判定ゲート(2.2)の記録、ADR-004 の承認または置き換え、ADR-008 / 009、既存の ADR の追記(10 章)、設計書 v0.5 の注、証拠の README(`docs/research/evidence/m1b-s4/`)、M1b の完了のコミット。
- M1a の完了の文書はユーザーの指示で後に回してあるので、M1b の追記はその後に重ねる。

## 6. テスト

### 6.1 層

- L0(`check.sh`): koke-color、`backend::tty::color`、`edid`、`color_switch`、`app::tty::color`、`HdrSchedule`、koke-render の計画と CPU リファレンス、比較の報告。
- L1 / L2(`check.sh`): `RecordingRenderer` の効果の契約、`ConnectorColor` と `KmsSession` の偽物、ガード、`app::tty::hdr` の順序とロールバック、CLI。
- L3(`check-gpu.sh`): 10bit の import、encode と分割パスのパリティ、vk_smithay の効果、app::tty の HDR の煙の試験、明るさの関門。
- e2e(`check-gpu.sh`、headless sway の 2 ホスト): 反転、遅延。
- 計測(`#[ignore]`、validation なし、単独で): `measure_split_4k`。実機: S4 だけ。

### 6.2 許容差とゴールデン

- SDR の encode: M1a と同じ(不透明は完全一致、ブレンドは ±1)。反転: 不透明は完全一致(8bit)、PQ では ±1 コード。
- PQ の 10bit: CPU リファレンス(f64)と ±1 コード。ANV の `pow` / `exp2` / `log2` の誤差がこれを超えたら、超えるベクトルを記録して式を見直す(閾値を緩めない)。
- 実装から独立のゴールデン(C1、G2): `Hdr10 { reference_white: 203 }` で、ブレンドの [1, 1, 1] → PQ 0.5806(10bit で 594 ± 1)、[0, 0, 0] → 0、BT.709 の原色 1.0 → BT.2087 の行列の値を 203 cd/m² にした PQ。
- 明るさの上限(T4。P0 で凍結): 上の 3 つ。

### 6.3 事前 encode カーソルの実験(C2。オフラインだけ)

- 正しい合成: カーソル(SDR、premultiplied)をブレンド空間で背景に重ね、PQ に encode する。
- カーソルプレーンの近似: カーソルを PQ / BT.2020(SDR の白)で ARGB8888 に事前 encode し、PQ のコード値の空間で 10bit の背景に premultiplied で重ねる。
- 背景: 黒、SDR の 50 % の灰、SDR の白、HDR の白 1000 cd/m²。カーソルの画素: 不透明、AA の縁。
- 閾値(P0 で凍結): 不透明の画素で ΔE_ITP ≤ 1.0、縁で ≤ 3.0。結果は ADR-009 に書く。結果にかかわらず、カーソルプレーンの経路と S4 の実行は M5(カーソルだけの再描画の間引きと一緒)。

## 7. ユーザーのセッション S4(TTY、VT3 のログインから、60–75 分)

Wayfire は VT2 のまま。被験体は CP-M1b の候補の debug ビルド。`scripts/tty-run.sh s4-sdr` と `s4-hdr` の 2 つの組(1 つずつでも回せる)。安全に関係しない失敗で組が止まったら、次の組に進んでよい。

| 組 | 実行 | 内容 | 見ること(ログと目視) |
|---|---|---|---|
| sdr | `split` | vkcube、`--debug-invert`(vkcube に一部重なる静止の矩形)、`--debug-invert-moving`、`--validation fatal`、60 秒 | 反転が正しい、矩形の外が崩れない、G-R4 の数、validation 0、台帳 |
| sdr | `delay` | vkcube、`--debug-gpu-delay 25`、20 秒(判定に入らない) | 崩れない、全フリップで `gpu_done=1`、IN_FENCE pending、implicit 0、commit からフリップまでが GPU の時間以上、VRR_ENABLED の読み(記録) |
| hdr | `hdr-pattern` | `--tty-hdr on`、`--debug-hdr-pattern`、`--debug-cursor`、vkcube、180 秒 | 問い (i)、(ii)、(iv)–(vi)。読み直し(BT2020_RGB、メタデータ、max bpc 10、link-status GOOD)、10bit の形式 |
| hdr | `hdr-toggle` | SDR で起動、`--debug-hdr-pattern`、`--tty-hdr-toggle 20,40,60`(HDR → SDR → HDR)、80 秒で HDR のまま終了 | 段の時刻、最初のフレームの経路、黒の後に明るい画素やごみがないか、問い (iii)、終了の戻し(ブロックする HDR → SDR の戻しの初めての実機。信号も同じ終了の経路) |
| hdr | `hdr-rollback` | `--tty-hdr-toggle 10,25`、`--debug-fail-hdr-first-frame 2`、40 秒 | ロールバックで HDR に戻って描き続ける、終了コード 0、許可した WARN と INFO |
| hdr | `hdr-roundtrip` | `--tty-hdr on`、Wayfire との VT 往復 2 回 | Wayfire が正常な SDR、戻ると HDR(OSD)、`census after resume changes=[]` |
| hdr | `leftover-make` | `--tty-hdr on`、10 秒で KILL | コンソールが HDR のまま残る(次の実行の開始まで) |
| hdr | `leftover-start` | SDR で 10 秒 | 開始の reset が Colorspace、メタデータ、max bpc を戻した、終わりの読み直しが SDR |

**問い**(手順書に載せる)
- (i) モニタの OSD が HDR を示すか。
- (ii) PQ の段(0.1–10000 cd/m²)が約 1000 まで見分けられ、ピーク(約 1107)より上はまとまるか(トーンマップはしないので、まとめるのはモニタ)。
- (iii)(`hdr-toggle`)同じ模様の 203 cd/m² の白が、SDR の間の白と同じくらいに見えるか。
- (iv) BT.2020 のパッチが BT.709 のパッチより鮮やかか。
- (v) カーソルの縁に暗い / 明るい縁取りがないか。白が模様の 203 の白と同じか。
- (vi) 比較の帯: KWin 方式と linear の列を kokeWM の列と比べて、良い / 同じ / 悪い(G-B4 の表)。色相のずれ、白飛び。

**オプション**: drm.debug(0x14)を `hdr-toggle` の間だけ有効にして、リンクの速さと bpc(SDR の max bpc 8 で HBR2 に戻るか)を確かめる。TEST が通っても link の bpc と DSC は分からないので、それはこれで見る。

**事前に伝えること**
- **モニタの HDR 設定**: S3 で HDR が出た設定にする(決めること 7)。`s4-hdr` の始めに確かめる。
- 切り替えのたびに約 3 秒暗い。`hdr-rollback` では 1 秒以内に 2 回。切り替えの後 10 秒以上信号がなければ、実行の終わりを待つか、モニタの電源を入れ直す。
- 明るいパッチは画面の 5 % 以下だが、PQ の最大のコードを含む。
- `leftover-make` の後、コンソールは次の実行が始まるまで HDR のまま(5–20 秒以上。Enter を押すのを待つほど長い)で、2 つの実行で 3–4 回暗くなる。そこで止めるなら `hdr-restore` を回すか VT2 に行く(スクリプトがそう出す)。
- **HDR の実行の抜け方**: 待つ。この VT が見えている間だけ SysRq+R → Ctrl+C(SDR に戻して終わる)。VT4 の pkill、SysRq+K、kokeWM が VT2 にいる間の ssh やエージェントの TERM、timeout の KILL は HDR を残す: そのときは VT3 で `scripts/tty-run.sh hdr-restore` を回すか、VT2 に行く。`hdr-restore` は max bpc を 10 のまま残すが見た目は変わらず、次の kokeWM か Wayfire の modeset が直す。

S4 で直しが要れば、直して新しい候補を作り、G6 を通して当たる実行だけやり直す。

## 8. リスク

| リスク | 影響 | 対策 |
|---|---|---|
| 切り替えの途中の pause で、HDR の信号に SDR の計画と 8bit の画素が出る(全面がピーク近く) | 高 | resume で `desired` 全体を一度に適用する。present の前の 3 つの一致の検査(違えば黒)。T3 で各段の後の pause を試す |
| logind が pause の前にマスターを落とし、Apply が EACCES | 中 | `NotMaster` → SessionGone。ロールバックも Fatal もしない(K2、T3) |
| 開始の失敗、Fatal、panic で HDR が残る | 中 | 戻しは `ReleasedOnDrop`(T2 の各場合) |
| 単位の間違いで明るすぎる(GPU と CPU が同じ式を共有する) | 高 | 独立のゴールデン(6.2)と T4 の明るさの関門 |
| 抜け方で HDR が残る | 中 | HDR の実行の抜け方の文、`kokewm_next_step`、`hdr-restore` |
| 古い binary が HDR を駆動する | 中 | precheck を `kind` で分け、BUILD を確かめる(T5) |
| `set_format` の後の形式の変わるフリップを i915 が断る | 中 | `reset_state` の後で全面のふつうのフリップを 1 回やり直し、また断られたらロールバック(T3)。modeset でしか通らない拒否からはやり直しでは戻れない(14.5)。S4 では最初のフレームは一度も断られなかった |
| 全状態の commit のやり直しが 2 回目の暗転になる | 低 | 色のプロパティは同じなので fastset の見込み【推論】。S4 で記録。2026-10-03: 当たらない。やり直しはふつうのフリップで modeset ではない。14.5 |
| HDR のまま VT を離れ、Wayfire が残骸を引き継ぐ | 中 | `hdr-roundtrip` の最初の往復で確かめる。おかしければ: VT2 でキーボードが戻るのを待つ(9–17 秒、S3)→ Ctrl+Alt+F3 → SysRq+R → Ctrl+C → next: を読む。段階 5 でエージェントが DP-2 を読む |
| リンクの学習の失敗(link-status BAD)で黒いまま | 低 | 読み直しに含め、BAD はロールバック。手順書に「10 秒以上黒い」の対処 |
| 設計した退避で Smithay の WARN が出て FAIL と要約される | 低 | 条件付きの許可リスト(T5) |
| ブロックする Apply(120–250 ms)がメインスレッドを止める | 低 | 時計を保留し、保留のフリップはない。stats に記録 |
| Backdrop の画像や blob のリーク | 中 | `EffectCache` と `kms.property_blob` の台帳、churn のテスト(G3、K1) |
| 永続シーンで二重反転 | 中 | Smithay は効果の下を描き直してから捕まえる(1.2)。L3 で固定 |
| PQ の encode の GPU の精度が ±1 コードに入らない | 低 | 超えるベクトルを記録して式を見直す |
| 遅延のスイッチで GPU がリセットされる | 低 | 回数の上限(40 ms 相当)、超えれば Err |
| 比較の閾値が恣意的 | 中 | P0 で凍結し、判定の規則を先に書く。C2 で止める点 |
| デバッグの道具が製品に残って膨らむ | 中 | `--debug-*` にまとめ、M2 で置き換える項目を 11 章に書く |
| M1a の完了の文書と M1b の ADR の追記がぶつかる | 低 | M1b の追記は M1a の照合の後に重ねる |

## 9. 見積り

| 段階 | 集中作業 |
|---|---|
| 0 準備、計画レビュー、継ぎ目 | 0.25 週 |
| 1 純粋(koke-color、比較、color、color_switch、計画) | 0.75–1 週 |
| 2 GPU(10bit、encode、分割描画、vk_smithay、要素、e2e) | 0.75–1.25 週 |
| 3 TTY の配線、明るさの関門、スクリプト、CP-M1b | 0.5–1 週 |
| 4–5 S4、解析、判定、文書 | 0.25–0.5 週 |
| 計 | **2.5–4 週**(設計書 §8 は 2–3 週) |

- エージェントの作業: 暦で 2–4 日と S4(レビュー、ユーザーの回答の待ちを含む)。較正: M1a は計画 10–13 週に対して、計画(99bd88f、09-29 05:00)から CP5 の候補(bdd7e79、10-01 08:25)まで約 51 時間(S1–S3 のセッションと待ちを含む)。段階 4 は計画 6.5–9 日 + セッション 2 回に対して、CP3(06391ef)から CP4(633b143)まで約 20 時間。集中作業 1 週あたり 4–5 時間の割合。
- 増えたのは koke-color(M1a から移した、+0.5–1 週)だけ。set_format、状態機械、黒フレーム、ロールバック、比較は設計書 §8 の M1b にもともとある。S3 は fastset を試す分岐をなくした。遅延のスイッチは小さく、判定に入らない。
- M0–M6 の合計は +0.5–1 週。設計書 v0.5 の注でまとめて直す(決めること 9)。

## 10. ADR と文書

- **ADR-004**(提案 → 承認、または置き換え): 2.2 の規則、比較の報告の数字、G-B4 の表。linear の設定は M5。
- **ADR-008(新)コネクタの色状態のライフサイクルと HDR の切り替えの状態機械**: 書く状態(コネクタの 3 項目と link-status の Good(3 の 2026-10-02 の追記)、CRTC の LUT / CTM の恒等。VRR は Smithay)、書く場面(開始、activate、reset、終了はガード。VT を離れるときは書けない)、TEST → ブロックする commit → 読み直し(link-status を含む)、毎回 modeset(S3)、黒フレーム、最初のフレームの 2 つの経路、ロールバック、途中の pause は resume で完了、blob の所有、Wayfire(wlroots 0.20)への引き継ぎ。
- **ADR-009(新)HDR 出力のカーソル**: 既定は合成。事前 encode の実験の数字。カーソルプレーンは M5。
- 追記: ADR-003(`OutputRenderer` の `EffectRenderer`、View の境界、`Vec<Pass>`、Backdrop は決定 2 の論理ハンドルのまま(表と鍵)、色は `OutputFramePlan` でなく出力ごとのシーンに置く理由、`BackdropEffect` は elements の語彙)、ADR-007(koke-color、thiserror、`metrics` の feature、external の表)、ADR-011(`set_color` の `ColorChanged`、効果の捕捉と永続シーン、追記 4 の 3 つの経路は M3 へ。M1b は描いた範囲の和集合のまま)、ADR-014(10bit の形式、`EffectCache`、遅延のパイプラインの上限と Err、`EncodeTarget`)、ADR-016(TTY の HDR、ガードの戻し、VRR_ENABLED は Smithay が false で書く、`--tty-check` は色を書かない、link-status)。
- `docs/architecture.md`(モジュールの向き)、設計書 v0.5 の注(§1-5、§2.1、§3.4、§6.6 の max bpc と libdisplay-info、§8、§9)。

## 11. 後に回すこと

- **M2**: kokectl の `output … hdr` と設定ファイル、EDID をキーにした出力プロファイル、実際のカーソル、デバッグの道具の整理、複数出力、hotplug(HDMI-A-2 の揺れ、S3b)、S3b の resume の遅延の stats(schedstat の run_delay、切り替えの数、dispatch の時刻、present の分割)とその往復の実行。
- **M3**: キャプチャの SDR へのトーンマップ。ADR-011 追記 4 の `begin_frame`、`Repair`、`scanout_encode_damage` の座標を `Framebuffer` に揃える。
- **M4**: Backdrop の画像のプール(`SizeClassPool`)と、効果のブラー。
- **M5**: color-management v3 と color-representation、linear のブレンドの設定、トーンマップ(HDR 出力と SDR 出力)、VRR(`use_vrr` の方針)、カーソルプレーンの経路(実験が通れば)とカーソルだけの再描画の間引き、144 Hz の HDR(DSC。TEST はモード、10bit の FB、コネクタの状態を 1 つの要求に入れて組む)、YUV、libdisplay-info の再検討。

## 12. ユーザーに決めてもらうこと(【承認済み 2026-10-01】1–9 すべて推奨どおり)

- ユーザーの答え(2026-10-01): 1–6、8、9 は推奨どおり。7 は S4 を 1 回にまとめる。S3 の `hdr-probe-commit` で HDR になったのは、**モニタの HDR 設定がオンの回だけ**(オフの 1 回目は HDR にならなかった)。S4 はモニタの HDR 設定をオンにして行う。
- C2 の止める点(2.2)でのユーザーの答え(2026-10-02): **ブレンド空間は ADR-004 のまま**。凍結した規則はどの候補も満たさず、G-B3 の角度の規則は候補を見分けず、kokeWM の弱点は BT.2020 で飽和した HDR のハイライトの上の半透明の色相の単調性に限られる。その弱点は M5 で見直す。決めること 4 の閾値と規則は変えていない(報告は今もそれで各候補を判定する)。

1. **HDR の切り替えの方針**: 毎回 full modeset と約 3 秒の暗転を受け入れ、Smithay のソフトフォークはしない。max bpc は色状態の一部として切り替えの commit で書く(HDR 10、SDR 8)。【推奨: このとおり。設計書 §1-5、§6.6 を ADR-008 で置き換える】
2. **製品の bin に入れる操作の手段**: `--tty-hdr`、`--tty-hdr-toggle`、`--tty-sdr-white`、`--debug-*`(反転、動く反転、模様、カーソル、遅延、最初のフレームの失敗の注入)。`--tty-mode`、`--tty-hdr-peak`、色を戻さない旗は作らない(残骸は KILL で作る)。【推奨: このとおり。kokectl と実際のカーソルは M2】
3. **EDID の解析**: 設計書 §6.6 の libdisplay-info でなく、hdr-probe の解析を試験ごと移植する。【推奨: 移植。M5 で再検討】
4. **閾値と規則の凍結**: G-B2 0.5 コード、G-B3 2° と最良との差 0.5°、G-B4 の記録の形、2.2 の承認と置き換えの規則と止める点、G-R3 +1 ms、カーソルの ΔE_ITP 1.0 / 3.0、明るさの上限(5 %、250 cd/m²、PQ(203) + 1)。【推奨: この値】
5. **範囲**: 事前 encode カーソルはオフラインだけ(経路は結果にかかわらず M5)。トーンマップ、144 Hz の HDR、VRR(Smithay の false のまま)は M5。KWin 方式と linear は CPU のモデルと比較の帯だけ。【推奨: このとおり】
6. **持ち越し**: 遅延のスイッチは入れるが判定に入れない。resume の遅延の stats は M2 へ。2101010 の案は M1a の計測で閉じる。【推奨: このとおり】
7. **実機のセッション**: S4 を 1 回(60–75 分、2 つの組で 8 つの実行)。ネストのセッションはしない。`leftover-make` の後、コンソールが数十秒 HDR のままになることを許す。**S3 の `hdr-probe-commit` で HDR が出たのは、モニタの HDR 設定がオフとオンのどちらの回だったか**(S4 の前提にする)。【推奨: このとおり。設定はユーザーに聞く】
8. **進め方**: M1a の残りのコードをコミットした後、`m1a-vulkan` からブランチ `m1b`。チェックポイントのコミットは `m1b` に。Codex の再レビュー(2026-10-05 20:37 以後)の指摘は `m1a-vulkan` で直して取り込む。`main` へのマージはその都度聞く。【推奨: このとおり】
9. **見積りの変更**: 集中作業 2.5–4 週(+0.5–1 週は koke-color)、エージェントは暦で 2–4 日と S4。M0–M6 の合計は +0.5–1 週。【推奨: このとおり】

## 13. 改訂の注(第 0 版 → 第 1 版、計画レビューの指摘から)

- VRR: M1a は Smithay が VRR_ENABLED=0 を書いて動いていた(第 0 版の「Wayfire の 1 を引き継いだ」は誤り)。色状態から VRR を外し、Smithay を唯一の書き手にした。M5 は `use_vrr`。
- 色の所有: 選択は app の `desired` だけ、KmsDevice は `written` だけ。`KmsSession::activate` / `reset` は状態を引数に取る。`ConnectorColor` と色状態は backend::tty に、`choose` は `app::tty::color` に移し、output → backend::tty の循環をなくした。切り替えは `ColorSwitch<C>`(KMS を知らない)に改名し、`UsePlan` と `Invalidate` を `UseColor` にまとめた(`OutputRenderState::set_color`、`OutputSceneOps::set_encode`。別の epoch はやめた)。
- 状態を分けた: コネクタの 3 項目と CRTC の LUT / CTM の恒等(`reset_color` の 5 項目を落とさない)。
- 途中の pause は resume で切り替えを完了する規則にした。EACCES / Inactive は SessionGone(ロールバックも Fatal もしない)。present の前の 3 つの一致の検査と、koke-render の `EncodeTarget`。`VblankClock::hold`。
- 戻しを `ReleasedOnDrop` に移し、開始の失敗、Fatal、panic も同じ経路にした。`--debug-skip-color-restore` をやめ、残骸は KILL で作る。
- blob を 32 バイトに直し、所有、破棄、台帳、churn を足した。link-status を読み直しに足した。ブロックする Apply の時間を 120–250 ms に直した。
- トーンマップを M5 に回し、PQ の encode を clamp だけにした。FP16 の `ImportMem` をやめ、模様と帯は単色の要素にした。帯の他のモデルの列は `EncodePlan::invert` で逆算する。
- ブレンド空間: `BlendSpace` を唯一の定義にし、モデルを `BlendModel` に。3 つのモデルを全部計算し、量子化の前と後を明記し、判定の規則、G-B4 の記録の形、止める点、閾値の凍結を足した。`metrics` は testing だけ。
- `hdr-check`、`--tty-mode`、`--tty-hdr-peak`、144 Hz の TEST をやめた(組み合わせた TEST は今の API でできず、M5 の情報)。`--debug-fail-hdr-step` は最初のフレームの 1 つだけ。カーソルプレーンの条件付きの実装をやめた。resume の遅延の stats は M2 へ。遅延のスイッチは判定に入れず、製品のパイプラインと回数の上限にした。
- 段の順を直した: G4 が要る要素と CLI を段階 2 の G3b に移し、依存を明記した。継ぎ目の変更(View の境界、オーバーレイ、`client_buffer`、`set_encode`)を P2 に足した。Backdrop は ADR-003 決定 2 の論理ハンドル(表と鍵、finish で確保)にし、`FramePlan` を `Vec<Pass>` に。`BackdropEffect` は elements の語彙。
- 形式の表: koke-gpu は能力を報告し、vk_smithay が render(8 / 10bit)と sample / mem(8bit)に分ける。`EffectCache` を足すことを明記した。`KmsScanout` は GbmDevice と FormatSet を持つ。`DrmPresenter::{set_format, when_idle}`。
- check-deps の external、koke-color の thiserror と missing_docs、SmallVec をやめた、`Relay` の参照を `VtRoundtrip` / `VblankClock` に直した。
- ADR-011 追記 4 の 3 つの経路は M1b で使わず M3 へ。
- S4: `s4-sdr` / `s4-hdr` の組、precheck を `kind` で、HDR の抜け方と `kokewm_next_step`、モニタの設定の確認、残骸の 2 つの実行と時間の説明、問い (iii) を `hdr-toggle` に、`hdr-pattern` を 180 秒、条件付きの許可リスト、argv のテスト。G6 に木の凍結、毎セッション、hdr-restore の確認、S4 の間の card と VK_KHR_display の禁止、明るさの関門を足した。P1 は wlroots 0.20.2 で確かめ直す。
- 判定: G-R4 を定常だけで数え、no-go の観察できる条件と期限を足した。
- 進め方を軽くした: CP-M1b は 3 観点と反証役 1、解析は 1 + 検算役 1。見積りを M1a の実測で較正し、12 章に逸脱(libdisplay-info、閾値、見積り)を【承認待ち】で足した。
- 採らなかったもの: VRR を app の決める値として KMS の状態に入れる案(Smithay と書き手が 2 つになる)。KmsDevice が望ましい状態を持つ案(装置に方針を置かない方を選んだ)。`DrmPresenter::apply_color(&mut impl ConnectorColor)`(output::drm が backend::tty に依存する。`when_idle` で同じ前提を守る)。`hdr-restore`(証拠のコード)に max bpc を足すこと(見た目に影響せず、次の modeset で直る)。信号での終了の別の実行(TERM は同じ終了の経路で、`hdr-toggle` が HDR のまま終わる)。遅延を `split` に混ぜること(split の取りこぼしの数を汚す)。模様だけで最初の数秒を出すこと(T4 で足りる)。

### 第 1 版の後の注(2026-10-02、C2 の結果)

- C2 は止める点で止まり、ユーザーは ADR-004 を保つと決めた(2.2、12 章)。`blend_space_report` は、凍結した規則による各候補の判定を報告に残し、kokeWM の値の後退だけを assert する(段階 1 の C2 の行)。変種 V1–V3 は止まった後にユーザーが求めたもので、計画のモデルではない(G-B3 の最良のモデルは計画の 3 つから選ぶ)。
- **G2 への影響**: kokeWM の FP16 のシーンは、BT.2020 の原色の 0 のチャンネルに光を残す(G-B2。最大 155.9 コード、ΔE_ITP は 0.178 以下)。そのため、G2 の「PQ の 10bit は `EncodePlan::apply` と ±1 コード」の BT.2020 の原色のベクトルと、比較の帯の往復(目標のコード → `invert` → FP16 → encode。KWin 方式と linear の列は原色の 0 のチャンネルを持つ)は、FP16 を通らない f64 の値(`RefFrame`、帯の目標のコード)と比べると、数十から百数十コードずれる。`RefFrame` に FP16 の保持を入れるか、その刺激を別の尺度で比べるかは G2 の前に決める(6.2 の「閾値を緩めない」に当たるかを含めて)。
- **事前 encode カーソル(6.3)は閾値を外れた**: 不透明の画素で最大 1.408 ΔE_ITP(上限 1.0。8bit の PQ の量子化)、AA の縁で最大 178.1(上限 3.0)。ゲートにはしない(カーソルプレーンの経路は M5)。`pre_encoded_cursor_report` は判定を assert せず記録する。結果は ADR-009 に書く。表は `target/m1b-c2/pre_encoded_cursor_report.md`。
- G-B4 は判定を変えない(2.2)。S4 で記録として行うかは、G6 の手順書の前に決める。

### 第 3 波の進み(2026-10-02)

- 入ったもの: 段階 1 の C2(上の注の形)、段階 2 の G1(koke-gpu の 10bit の 4 形式と `MemoryCategory::EffectCache`)と G2(PQ と 10bit の encode、効果のパスの Copy と Invert、Backdrop の画像、遅延のパイプライン。換算は A770 で測った 20 400 回 / ms で、上限 40 ms は 816 000 回)、段階 3 の T1(`ScanoutFormat`、`KmsScanout::set_format`(KMS が断れば RC_CCS_CC を除いてもう 1 回だけ求める)、`DrmPresenter::{set_format, when_idle}`)と T2(`KmsDevice` が `ColorWriter` で書いて読み直す色、装置から読む `ColorProperties`、`ReleasedOnDrop`、終了の検査と pause をまたぐ比較の `kms.property_blob`、3 の link-status = Good)。
- T2 の計画からの小さな違い: KMS が要求のすべての値をすでに報告していれば、色の commit を省く(起動、resume、同じ状態の繰り返しで余計な modeset をしない)。INFO「color reset」は「color properties」と「connector color」になった(G6 の手順書は、これと「color restore ok」「color restore skipped: session paused」「color restore failed」を名指す)。記録だけの穴: `release` の前の Drop(起動の失敗)で戻しそのものが panic すると、pause が飛ばされる。
- 残るもの: G3(vk_smithay の `EffectRenderer` と 10bit の render の形式、シーンの encode の計画)、G3b、G4、T3(`app::tty::hdr` が `ColorSwitch` と `HdrSchedule` を駆動し、望ましい選択を起動、activate、reset に渡す。切り替えの途中の pause で `kms.property_blob` が 0 と 1 の間で変わる場合の扱いも)、T4、T5。G-R3 の `measure_split_4k` は書いたが、重い実行なのでユーザーの許可を待って回していない。`DeviceColorKms` と `KmsScanout::set_format` の Smithay の呼び出しは型検査だけで、実機で走るのは S4 が初めて。

### 第 4 波の G3(2026-10-02)

- 入ったもの: vk_smithay の `EffectRenderer`(`Backdrop = VkBackdrop`。`BackdropKey` を包む)、捕捉は `FrameRecorder::capture`、draw は `DrawOp::Backdrop`、`BackdropEffect` の変換は `frame_ops::backdrop_effect` の 1 か所。`output::view` の `EncodePlan` は koke-color の型の再公開になり、`VkFrame` はシーンの計画で encode する。形式の表は render(8bit と 10bit)と sample / mem(8bit)に分けた。`gpu.image.effect_cache` は出力単位の台帳の種類(pause をまたぐ比較には入れない)。
- 計画からの小さな違い: このフレームで描かない鍵の Backdrop の draw は記録せず、シーンの修復にも数えない(R1 の残した問い)。そのため koke-render に `FrameRecorder::backdrop_area` を足した。キューが受け付けた後に `FenceExport` / `FenceAttach` で失敗したフレームの捕捉は、R1 / G2 のまま後で描かない(Smithay は失敗したフレームで効果のキャッシュを捨てて捕捉し直すので、それと合う)。
- L3 のテスト(`vk_smithay::gpu_tests::effects`)は、`OutputRenderState` と `DrmPresenter` + `FakeScanout` で Smithay のダメージトラッカーに捕捉を決めさせ、効果の要素は自分で作る(オーバーレイを要素にするのは G3b)。効果の要素の Id を epoch から作るのも、テストの側(G3b が `OutputRenderState::draw` に入れる)。
- 残るもの(G3b 以降): オーバーレイとカーソルの要素、`app::debug_scene`、効果の要素の Id を (鍵, `RenderEpoch`) から作ること、製品で PQ の計画を渡すこと(T3)。
- レビューの後: `OutputRenderState::new` / `try_new` がシーンに SDR の計画を渡すようにした(render state の計画がシーンの計画の唯一の出どころ。前もって別の計画を持つシーンでも、`reconfigure` で SDR に戻ることがない)。T3 の 3 つの一致は render state の計画と比べ、計画は `set_color` だけで変える。
- G3b への申し送り: `invalidating_the_render_state_captures_again` は効果の新しい Id をテストの中で epoch から作るので、Smithay が Id の変化で捕まえ直すことしか示さない。オーバーレイを要素にしたら、このテストを `OutputRenderState::draw` を通して回す。それまでは、`reconfigure` の後に同じ Id で別のシーンの表の Backdrop を描くと、`VkFrame::draw_backdrop` は何も描かず何も残さない(Smithay の下では Id の規則を破ったときだけ起きる。一度だけの `tracing::warn!` を足すかは G3b で決める。失敗したフレームの GPU テストは死んだ鍵をわざと描くので `debug_assert` にはできない)。
- 2 回目のレビューの後(2026-10-02): `frame_ops::replay` の doc を直した(効果を再生しないのは、Backdrop の鍵が GPU の経路の `FrameRecorder::capture` からしか出ないため。M1a の名残の「アダプタは効果を描かない」を消した)。申し送り 2 つは G3 の外: G3b のプロセスで 1 回の WARN を数える `backdrops_of_frames_dropped_or_failed_draw_nothing` は、nextest の 1 テスト 1 プロセスでだけ成り立つ(同じプロセスでは `a_backdrop_repairs_only_what_it_draws` が先に WARN を使いうる。GPU テストは check-gpu.sh の nextest でだけ回す)。T3 へ: koke-render が断るのは 8bit への PQ だけなので、`SetFormat` から `UseColor` までの間に PQ のコネクタへ SDR の計画を 10bit で出さないよう、出力を止めてコネクタ・チェーンの深さ・計画の一致を確かめてから表示すること。

### 第 4 波の G3b(2026-10-02)

- 入ったもの: `elements::overlay::output_elements`(前面から カーソル → オーバーレイ → 窓)と `OverlayCache`(`OutputRenderState` が持ち、鍵ごとに要素の Id、commit、画像のテクスチャを保つ)、メモリの画像の `elements::image::ImageElement`(出力のスケールによらず 1 テクセル 1 物理画素)、`app::debug_scene`(`--debug-invert`、`--debug-invert-moving`、`--debug-hdr-pattern`、`--debug-cursor`。台本の経路とカーソルは時刻の純関数)、`VkRenderer::set_gpu_delay`(`--debug-gpu-delay`)。両方のバックエンドで、旗がなければ前と同じ。動く場面は反復ごとにダメージを報告し、16 ms のタイマーが変化のないフレームの後もループを起こす。
- 計画からの小さな違い:
  - Backdrop の Id は「(鍵, `RenderEpoch`)から作る」代わりに、`invalidate_render_state` の中で `OverlayCache::invalidate` が新しくする(同じ働きで、elements が output の型に依存しない)。オーバーレイの内容が変わっても鍵は同じでよい(キャッシュが色、画素の `Rc`、効果を比べる)。
  - 画像の要素は Smithay の `TextureRenderElement` でなく `ImageElement`(論理の大きさをスケールしないため)。
  - koke-gpu に `MemoryCategory::CompositorTexture`(`gpu.image.compositor`、出力単位)、koke-render に `Renderer::compositor_texture` を足した。メモリの画像が shm の種類(クライアント単位)で数えられ、デバッグのカーソルがあると `--census-check` が落ちたため。
  - 模様の色は、出力の HDR の色を知るまで `PatternColor::nominal()`(3 の既定の HDR10)に合わせる。比較の帯のハイライトは 1000 cd/m²(ピークがそれ以下ならピークの 0.9)、KWin 方式の 1.0 はディスプレイのピーク。
  - G3 の問い(描けない鍵の Backdrop の draw)には、プロセスで 1 回だけの WARN を足した。G3 の `invalidating_the_render_state_captures_again` は、`OutputRenderState::present` のオーバーレイで回す `an_invalidated_output_captures_its_backdrop_overlays_again`(無効化と、新しいシーンへの `reconfigure`)に置き換えた。
- 残るもの(T3 へ): TTY の模様に HDR の選択の色(EDID の輝度と `--tty-sdr-white`)を渡すこと。`--debug-gpu-delay` の換算は G2 のとおり短い遅延で 25 % ほど長い(G4 が測る)。
- レビューの後に足したもの: `--debug-gpu-delay` の配線のテスト(TTY の `a_gpu_delay_holds_every_frame_back`。40 ms でどのフレームも描く反復の前から GPU の完了まで 20 ms 以上。変異の写しで、`VkRenderer::frame` の遅延を外すと 1.9–3.0 ms、TTY の `set_gpu_delay` を外すと 1.7–3.0 ms で落ちた)。ネストの配線は同じ 3 行で、そのテストは G4 が足した(`app::nested::gpu_tests::a_gpu_delay_holds_every_frame_back`)。製品だけのビルド(e2e の対象、`tty-run.sh`)に出ていた `BackdropEffect::Copy` の dead_code の警告を、testkit のないときの `expect` で消した(`check.sh` の clippy は testkit つきで、これを捕まえない)。
- G3b のレビューからの申し送り(2026-10-02):
  - T3: `TtyApp::render` は毎回 `DebugScene::add_to` を呼ぶので、そのまま黒フレーム(切り替えの `PresentBlack` と、3 つの一致が崩れたときの黒)を `render` で描くと、カーソルと模様が乗る。古い XR24 の画素を PQ で読むと約 10000 cd/m² になりうるので黒フレームは全面の黒であるべきで、デバッグの場面を足さない空の `SceneSnapshot` で描く(または `render` に場面を外す旗を足す)。
  - T3: `DebugScene::new` は `PatternColor` を 1 度だけ受け、両方のバックエンドが `PatternColor::nominal()` を渡す。選択が変わるたびに模様の色を差し替える(`DebugScene::set_pattern_color` を足すか作り直す)。それまで S4 の帯は、ピーク 1000 cd/m² の KWin 方式に 900 cd/m² のハイライト(C2 が置いた 1000 と 1107 ではない)で、203 以外の `--tty-sdr-white` では PQ の段の位置と明るい面積がずれる(テストはない)。T4 は本物の選択で模様を読み戻す。
  - T5: G3b の新しい WARN(描けない鍵の Backdrop の draw。プロセスで 1 回)は S4 では出ないはずなので、`tty_report` では FAIL のままにする。
  - 文書の段(10 章): ADR-005 の台帳のキーの表に、M1b で足した `gpu.image.compositor`(G3b)と `gpu.image.effect_cache`(G1)を足す。
  - 既知の揺れ(G3b によらない): `app::gpu_tests::map_render_destroy_200_back_to_baseline` がレビューの変異の写しで 1 度 memfd 12 → 11 で落ち、やり直しで通った。
- G3b の 2 回目のレビューの後(2026-10-02): テストの穴を 2 つ埋めた。動く反転だけ(カーソルなし。S4 の `split`)でも場面が動くこと(`either_moving_part_alone_animates_the_scene`)と、ピークが 1000 cd/m² 以下(`nominal()` の 1000 と 600)の帯のハイライトがピークの 0.9 でピークより下にあること(`the_highlight_stays_below_a_low_peak`。KWin の列もそのピークで合成する)。レビューの変異(`is_animated` がカーソルだけを見る、ハイライトがピークを無視する)はどちらも以前のテストを通り、今は新しいテストで落ちる(写しで確かめた)。TTY の 16 ms のタイマーは pause の間は置かない(pause の後に 1 度起きて放し、resume で置き直す。`a_moving_debug_scene_sleeps_while_the_session_is_paused`。前は pause の間も 16 ms ごとに起きていた。resume で置き直さない写しも落ちる)。

### 第 4 波の G4(2026-10-02)

- 入ったもの(製品のコードは変えていない): e2e の `nested_debug`(gles2 と vulkan のホスト、スケール 1)。`nested_debug_invert_*` は `--debug-invert 4,4,64,48`(模様の窓の右下の外まで、`damage_corner` の角の一部の上)で、窓のない画面(黒の上の白)、模様の窓、角を 2 回書き換えた後を、grim が CPU で反転した絵と完全一致で見る(捕まえ直しと二重反転のないこと)。`nested_debug_gpu_delay_*` は `--debug-gpu-delay 25` で模様と書き換えた角が完全一致し、全バッファ commit が未完了で WRITE の fence を持ってホストに渡ったことを見る。L3: TTY の `a_delayed_frame_is_done_on_the_gpu_before_its_flip`(遅延 25 ms と動くカーソル。フリップしたどの行も `in_fence=pending`、`gpu_done=1`、commit からフリップまで 12.5 ms 以上)と、ネストの `a_gpu_delay_holds_every_frame_back`(G3b の申し送りの、ネストの配線のテスト)。
- 計画からの小さな違い:
  - 行の「L3: 遅延のフレームで `gpu_done` が提示の前に真」は、TTY の stats の `gpu_done`(フリップを受けたときの GPU の完了)を、S4 の `delay` の実行と同じ形で確かめるものと読んだ。偽物の表示は fence の完了を待ってからフリップするので、`gpu_done=1` だけでは弱い。遅延を見分けるのは commit からフリップまでの時間で、変異の写し(TTY の配線を外す)では in_fence は pending のままで、5.2 ms で落ちた。
  - e2e の遅延の行は、遅延が効いていることそのものを見られない(遅延がなくても commit はたいてい未完了。ネストの配線を外した写しでも通った)。遅延はネストの L3 が見る(写しで 1.9–5.7 ms で落ちた)。反転の行は、反転を Copy にした写しで両方のホストが最初の段で落ちた。
  - 新しい e2e は、ホストの合成の異常をテストごとに 1 回だけ許す(レビューで直した。初めは、遅延の行で許すと見たいもの「ホストが fence を待つ」を隠すとして許さなかったが、レビューのゲートで `nested_debug_invert_gles2` が最初の段で落ちた。診断はホストの合成の異常で、画面は出力の対角線で切れた反転の矩形の右上の三角形だけだった。直した後の 50 回の繰り返しでは、gles2 の 2 つの試験の 100 回中 8 回で同じ形の異常を最初の段で許し、落ちたものはない。kokeWM の encode は全面の 1 つの三角形なので、gles2 のホストが kokeWM のバッファを描く 2 つの三角形の後の 1 つを落としたもので、段階 3 の黒い画面と同じ種類。fence を待たないホストは変化の後の段をどれも外すので、1 回に限れば遅延の行はそれを見分ける。`nested_debug_diagnosis_vulkan` がこの経路を毎回試す)。e2e の `shows_exactly` は、期待する絵の背景でない画素の外接矩形と画面のそれを比べるようにした(背景の余白を持つ反転の絵のため。模様では前と同じ)。
- 測ったもの(G3b の申し送り): `--debug-gpu-delay 25` の TTY の L3 で、commit からフリップまで 26.1–29.9 ms(3 回、18 フレーム、中央値は約 27 ms。フリップは GPU の完了の後の最初の反復で、最大 2 ms 遅れる。validation fatal)。25 ms では G2 の換算の超過は数 % で、短い遅延の 25 % ほどではない。
- やり直しの確かめ(2026-10-02、G3b のやり直しの後の木。コードは変えていない): G4 のテストはそのまま通った。`check-gpu.sh -p kokewm-core` は 755 合格、落ちた 7 つはどれも T3 の書きかけ(赤の段の `todo!()`: `HdrSchedule::asks_for_hdr`、`VblankClock::{hold, release, is_held}`、`DrmPresenter::depth`)。e2e は 131 合格、`nested_debug` だけの 10 回の繰り返しも合格(gles2 の 22 回のうち 2 回で、`gpu_delay` の最初の段の同じ形の異常を許した)。
- 3 回目のレビューの小さな指摘(2026-10-02): implicit sync の確認を `nested_pattern` から `commit_trace::implicit_sync_failures`(純粋。単体テストつき)と `NestedSession::assert_implicit_sync_kept` に移し、`nested_debug` が隣のシナリオのモジュールを読まないようにした。gles2 の黒い画面の証拠の README が指していたコミットしない `target/review-m1b-g4-evidence/` の 1 回を、`g4-invert-partial.tar.xz`(6.5 KB)として証拠のディレクトリに入れた。

### 第 4 波の T3(2026-10-02)

- 入ったもの: `app::tty::hdr`(`ColorSchedule` と `HdrDriver`。`ColorSwitch` の行動を `OutputRenderState<S, DrmPresenter<C>>`、`OutputViewSource`、`ConnectorColor` の上で実行する)、`Failing<C>`(chain の前で queue を断る。製品の chain はいつもこれに包む)、`VblankClock::{hold, release}`、`ScanoutChain::depth` と `ScanoutDepth::of`、`OutputRenderState::encode`、`InvalidateReason::ColorSwitch`、`KmsDevice::hdr_sink`(EDID を KMS から読む)、`LaunchErrorKind::Color`。起動、activate、reset は望ましい選択を書き、色の CLI が効き、デバッグの模様は HDR の選択の色で作る。L2 は `app::tty::hdr::tests` の 27 本と `Failing` の 2 本、L3 の煙の試験は 4 本。
- 計画からの小さな違い:
  - 起動の色の書き込みを `open_output` から `TtyApp::start` の初め(`HdrDriver::write_start_color`。chain の TEST_ONLY の前)に移し、T2 の `write_start_color(kms, StartState)` をなくした(`--tty-check` は `TtyApp::start` を通らないので書かない。L3 で起動の順を見られる)。両方の選択は `open_output` で EDID から作り(`ColorSchedule`)、時間割がいつか HDR を求めてシンクが取れなければ、色を書く前に終わる(K3 の申し送りの案)。
  - `Failing<K>` は作らなかった。装置の失敗は `FakeKms` の `FakeColorKms`(errno の拒否、`keep_value`)で注入し、本物の `ColorWriter` を通す。製品の注入は `--debug-fail-hdr-first-frame` の chain のものだけ。
  - 切り替えの「stats の行」はログの INFO「color switch done」(段ごとの ms、Apply の ms、最初のフレームの経路、link-status、VRR_ENABLED)にした。stats.log はフレームの行だけのまま(e2e の `stats_log::parse_tty` はどの行もフレームの行として読む)。切り替えのフレーム(黒、最初のフレーム)はふつうのフレームの行を持つ。ロールバックの失敗も同じ行を `rollback_failed=true` で出す。
  - 保留は描画だけを止め、vblank は frame callback にいつもどおり答える(前の試みの赤のテストの期待を 2 か所直した)。
  - pause をまたぐ台帳の比較: pause のときと比べるときで書いた色が違えば、`kms.property_blob` を比べず `color_changed=true` を出す(第 3 波の申し送り)。
  - `ResetStateAndPresent` は `DrmPresenter::resume`(`reset_state`)の後に同じフレームを出す(セッションの中ではふつうのフリップ。14.5)。activate の色を KMS が断った(セッションのためでない)ら、SDR を望ましい選択にしてから再試行する。resume の SDR への退避も失敗したら終了コード 4。時間割の始まりは `TtyApp::start` の時刻。
- 残るもの: 実機で走るのは S4 が初めて(EDID の読み、HDR の起動、`KmsScanout::set_format`、切り替えとロールバック、resume の適用)。T5 の許可リストには、ロールバックの実行の WARN「a step of the color switch failed; rolling back」が要る(下のレビューの後の申し送り)。L3 の煙の試験は配線の後に書いた(赤は L2 で見た。L3 の初回は、テストが画面のバッファを持ったままの台帳の失敗と、ロールバックの失敗を作れない筋書きで落ちた)。
- レビューの後(2026-10-02): resume が pause の前のフリップを待つ間の要求は、activate が書いた後に来るので `after_resume` に取っておき、resume が終わってからふつうの切り替えとして求める(前は `CompleteOnResume` で望ましい選択だけが変わり、コネクタは古い色のまま黒と ERROR が続いた。その前の pause では pause の後に求める)。要求の `from` は望ましい選択。最初のフレームのやり直しは INFO にし(計画の 3 の設計した道)、切り替えのフレームの KMS の拒否は app が DEBUG だけにする(HDR の駆動が答えてログに出す)。`ReadBack::link_good` を足し、`link_status=` は読めたときだけ出す。EDID が読めなければ WARN で EDID なしとみなす(SDR の起動は続く)。L3 に、Apply がマスターを失った後に pause まで描かないこと(時計の保留)と、activate の HDR の拒否から SDR での再試行の 2 本を足した(L2 は 30 本、L3 は 6 本)。
- T5 への申し送り(`tty_report/color.rs` の `TODO(T3)`): モジュールは `kokewm_core::app::tty::hdr`。切り替えは INFO「color switch done」1 行で、`to=`、`shows=`、`rolled_back=` を持つ(別の「rolled back」の行はない)。成功は `shows == to` で見る(黒のフレームが断られた切り替えは `rolled_back=false` で `shows` が元の選択)。`FULL_STATE_RETRY` は INFO「the first frame of the color switch was refused; presenting it again with the whole state」。そのやり直しも断られた後の kokeWM の次の行は WARN「a step of the color switch failed; rolling back」(`step=first_frame`。`SWITCH_FALLBACK` の行)。`hdr-rollback` の注入は chain の前で断るので Smithay の WARN は出ず、kokeWM の WARN はそのロールバックの 1 行だけ(L3 で確かめた)。「KMS refused a frame; retrying」は切り替えのフレームでは出ない。

### 第 4 波の T4(2026-10-02)

- 入ったもの: L3 の明るさの関門 `app::tty::gpu_tests::brightness`(3 本。G6 は `check-gpu.sh -p kokewm-core -E 'test(/brightness::/)'` で回せる)。TTY が DP-2 のモード(3840x2160、スケール 1)と DP-2 の HDR の選択(EDID の輝度、SDR の白 203 cd/m²)で 10bit の PQ に描いた画面のバッファを、`GpuTestEnv` の `SecondDevice` が読み戻す。testkit に `ShmContents::White { width, height }`(不透明の白)、試験の部品に出力のモードの引数(`parts_on`、`Session::start_on`)を足した。
- 場面の読み方: S4 の HDR の実行が見せる組み合わせにした。`hdr-pattern`(模様と帯、カーソル、クライアントの代わりの全面の SDR の白の窓を模様の下に)、`hdr-toggle` の HDR への切り替えの後(模様だけ)、クライアント(白の窓とカーソルだけ。`hdr-roundtrip` と `leftover-make` にクライアントがあった場合)。帯は模様の一部として描く。切り替えの黒のフレームは、KMS が HDR10 を持った最初の反復で画面にある XR24 のバッファを 8bit で読む(レビューの後。下)。
- 上限の測り方: PQ(1000 cd/m²) 以上の面積は、どれかのチャネルが PQ(1000) のコード − 1 以上の画素(GPU の 1 コードを関門に数える。1000 cd/m² のパッチも数える)。平均は、コードを PQ で BT.2020 の光に戻し、BT.2020 の輝度の係数で重みづけた輝度の平均。SDR の内容は、デバッグの場面の SDR の範囲(ブレンド空間の 0–1)の外の単色から 1 画素離れた画素(窓、カーソル、灰色、203 以下の段、BT.709 の原色、黒)で、どのチャネルも PQ(203) + 1 = 595 以下。
- 計画からの違い(製品の変更): 赤の段で、模様と全面の白の窓の平均の輝度が 259.1 cd/m² で 250 を超えた(窓の白 203 cd/m² の上で、PQ の段の行が約 +46 cd/m²、帯が約 +24。CPU の見積り)。そこで模様を箱全体の不透明の黒(`Patch::Backing`、最後の単色)の上に載せた。S4 の見た目は変わらない(S4 では模様の下に窓がない)。今の値: `hdr-pattern` は 2.437 %、211.5 cd/m²、最大のコード 1023(10000 cd/m² の段)。`hdr-toggle` は 2.437 %、128.9 cd/m²。クライアントは 0 %、202.9 cd/m²、窓の白は PQ(203) ± 1。
- 記録だけ: CTA-861.3 のフレーム平均の光(各画素の最も明るいチャネルの平均。MaxFALL の測り方)は、`hdr-pattern` で 274.9、`hdr-toggle` で 192.3、クライアントで 202.9 cd/m²。上限の「平均」をこの測り方で読むと、模様の下に全面の白の窓を置く場面だけが 250 を超える(模様と窓を別の場面として測れば、どれも 250 以下)。
- 変異の写し(別の target で、後で消した): PQ の encode の scale を 1.1 倍にすると 3 本とも SDR の内容の上限で落ちた(窓の白の平均は 222.8 cd/m²)。PQ の段の行の高さを 0.08 から 0.4 にすると、模様の 2 本が面積の上限で落ちた(7.509 %)。平均の上限は、黒の下地のない模様の赤(259.1)で見た。
- 残るもの: `--tty-sdr-white` の 203 以外は関門にない(S4 は使わない)。
- レビューの後(2026-10-02): `hdr-toggle` の試験が、KMS が HDR10 を持った最初の反復で画面にある切り替えの黒のフレーム(XR24。計画の 3 の、PQ で見せると全面が約 10000 cd/m² になりうる古いフレーム)を 8bit で読み、どのチャネルも 0 であることを確かめる(同じ読み方で、切り替えの前の SDR の模様が黒でないことも)。クライアントの試験は白の窓を画面の 4 隅で確かめる(窓が画面全体を覆うので、コード 0 の画素はカーソルの縁に限る)。変異の写し(別の target で、後で消した): 黒のフレームに出力の場面を描かせると `hdr-toggle` が黒の確認で落ち、最初の窓を (0, 32) に置くとクライアントの試験が (0, 0) の隅で落ちた(前の左下の隅とコード 0 の確認は通っていた)。
- G6 の前にユーザーに確かめること: 上限の「平均」を BT.2020 の輝度の平均と読んだこと(CTA-861.3 のフレーム平均の光で読むと `hdr-pattern` は 274.9 cd/m² で落ちる)と、計画になかった製品の変更 `Patch::Backing`。

### 第 4 波の T5(2026-10-02)

- 入ったもの: `tty-run.sh` の `s4-sdr` と `s4-hdr`(7 章の 8 つの実行)、spec の kind による前の検査(HDR の kokewm の実行はプローブと、記録した drm_info の上の `hdr-restore --dry-run` も)、`s4-hdr` の始めのモニタの HDR 設定の確認、HDR の抜け方の文と `kokewm_next_step`(T2 の戻しの行と終了コードから)、`leftover-make` の `timeout --signal=KILL`(137 が成功)、条件つきの許可(「Mode-setting failed with buffer format」は T1 の INFO が続くとき、「New screen configuration invalid!」は T3 の全状態のやり直しの INFO が続くとき(2026-10-03: Smithay のこの WARN は modeset の経路にしか出ず、やり直しはふつうのフリップなので、セッションの中では起きない。規則は残っている)。下の仕上げ)。`tty_report` の 8 つの実行の期待(読み直しの列、切り替え、ロールバック、戻しの行、scanout の深さ、`split` と `hdr-pattern` の取りこぼし 0、`leftover-make` の 137)。
- 計画との違い: `hdr-roundtrip` の VT 往復は CLI の 3 回(`VtRoundtrip::SWITCHES`。7 章は 2 回)。`hdr-restore --dry-run` は記録した drm_info で回す(装置を読む dry run は tty2 が見えている間しか開かないので、VT3 の前の検査では使えない)。
- レビューの直し: 戻しの行がないときの次の手順は終了コードでなくログの最後の色の書き込み(なければ開始が見つけた残骸)から決め、HDR の実行は戻しが失敗・省略・不明なら組を止める(`color_after`)。最後の実行が `leftover-make` なら leftover-start か hdr-restore を求める。`tty_report` は HDR に PQ の EOTF を求め、`hdr-roundtrip` の各 resume が HDR を書き直すことを確かめる。G-R4 の「validation 0」と 7 章の `hdr-pattern`(`--validation` なし)の食い違いは統合担当かユーザーの判断に残す。2 回目のレビューの直し: `hdr-toggle` と `hdr-rollback` の submitted の下限を 1 にした(静止の模様だけで、kokewm は変わったときだけ描く。数枚しか出さない)。戻しの行のない 0 以外の終了コード(1–128)は、ログによらず HDR かもしれないとして hdr-restore を求める(読み直しに失敗した書き込みはログに出ない)。次の実行のプロンプトでの Ctrl+C でも、`leftover-make` の残した HDR を知らせる。
- T3 に合わせた仕上げ(finalize): `TODO(T3)` を T3 の実際の行に替えた。切り替えは INFO「color switch done」1 行(文字列の値は引用符つき)を `to=`、`shows=`、`rolled_back=`、`rollback_failed=` で読み、完了・rolled back・abandoned(黒のフレームを断られた)・rollback failed に分ける。各行の段の時刻、Apply の時間、最初のフレームの経路、link-status、VRR_ENABLED は report の note。modeset の数は開始の 1 回と resume ごとの 1 回(M1a のまま)。切り替えの最初のフレームのやり直しは、goal でもロールバックでも、通っても断られても modeset を足さない(2026-10-03 の直し。前の「全状態の commit でフリップした切り替えの数を足す/成功するまで残る」は誤りで、S4 の hdr-rollback を FAIL にした。14.2、14.5)。
- 計画・T3 の申し送りとの違い: T5 が置いた「やり直しも断られた後の退避の INFO」は T3 にない(T3 の申し送りでは、次の行はロールバックの WARN)。Smithay の「New screen configuration invalid!:」は、T3 の全状態のやり直しの INFO の前だけ許し、ロールバックの WARN の前では許さない(ロールバックは `hdr-rollback` のほかでは実行を不合格にし、`hdr-rollback` の拒否は KMS の前で注入するので Smithay の WARN は出ない。許すと、注入が効かずに KMS が断ったロールバックを合格にしうる)(2026-10-03: Smithay のこの WARN は modeset の経路にしか出ず、やり直しはふつうのフリップなので、セッションの中では起きない。規則は残っている)。`hdr-rollback` のロールバックの WARN は、その実行で `step="first_frame"` のときだけ許す(要約の `outside_the_allowlist` は実行の名前を受ける)。
- `tty-run.sh --dry-run s4-sdr s4-hdr` は argv のテスト(`the_dry_run_of_s4_gives_each_run_its_row_and_kokewm_takes_every_command_line`)で、T3 の入った CLI のパーサが S4 と M1a の kokewm の全 argv を受け付けた。
- 統合の直し: T4 の `app::tty::gpu_tests::brightness` が koke_gpu の `Fourcc` を vk_smithay の外で名指し、`check.sh` の check-deps が落ちたので、`vk_smithay::formats::fourcc_to_gpu` に替えた(振る舞いは同じ)。
- S4 の安全の経路の短い点検(finalize。HDR の各実行の抜け方、戻しの行、`leftover-make`): 終了の経路は、出力を落とす(Smithay の `clear_state` が CRTC を切る)→ `ReleasedOnDrop::release` が SDR の既定を書く順で、開始の失敗、Fatal(終了コード 4)、panic の巻き戻しも同じガードを通る。戻しの行がなければ要約の `color_after` が終了コードとログから DP-2 を推し量り、`hdr-restore` を求める側に倒れる。`leftover-make` は `timeout --signal=KILL` で 137(確かめた)、stats はファイルに 1 行ずつ書くので KILL でも残る。直すべきものは見つからなかった。新しい規則(ロールバックの WARN の段と実行、Smithay の WARN の次の行、切り替えごとの modeset)は、写しの変異 5 つ(要約の規則から段を外す、実行の名前を無視する、やり直しの行ごとに数える、欄を無視する、ロールバックの前の Smithay の WARN を許す)がどれもテストで落ちることを確かめた(写しと target は消した)。

### M1b のレビューの直し(2026-10-02、S4 の前)

- EDID の輝度のコード 0: HDR static metadata のブロックのピークとフレームの平均のバイトが 0 なら、述べないものと読む(libdisplay-info と KWin と同じ。edid-decode は 50 cd/m² と出す)。前は 50 cd/m² と読み、全部 0 のブロックのシンクに MaxCLL = MaxFALL = 最大のマスタリング輝度 = 50 cd/m²(SDR の白 203 より下)の HDR_OUTPUT_METADATA を書き、3 章の 1000 / 400 / 0.005 の既定に落ちなかった。最小はピークがあるときだけのまま。DP-2(コード 143 / 137 / 25)は変わらない。テストは `edid` に 1 本(全部 0 と、ピークだけ 0)、`app::tty::color` に 1 本(ピークを述べないシンクはピーク 1000、述べたフレームの平均 972.2、最小 0.005)。
- ロールバックの SetFormat: `HdrDriver` は、chain の深さがすでに選択のものなら SetFormat で chain に触れずに `FormatSet(Ok)` を返す(`set_format_ms` も記録しない)。前向きの Apply か SetFormat が断られた後のロールバックでは、Smithay が失敗で古い swapchain を残すので chain は元の深さのままで、前は 4K の swapchain の確保と ALLOW_MODESET の TEST_ONLY を要らずに走らせ、それが断られると何も変わっていない切り替えが終了コード 4 になった。省いた `forget_contents` は、続く `UseColor` の `set_color`(いつも `invalidate_render_state`)が代わりに全面にする。`ColorSwitch` は変えていない(行動の列は同じで、深さを見るのは駆動側)。4.5 のロールバックの行を直した。L2 は `a_refused_apply_rolls_back` と `a_refused_format_rolls_back_and_lets_the_blob_go` の journal からロールバックの `SetFormat(Bits8)` を除き、`a_rollback_to_the_depth_the_chain_has_sets_no_format`(Apply を断り、set_format の失敗を注入しておく: fatal にならず SDR に戻り、journal に `SetFormat` がない)を足した。深さが本当に変わる `the_nth_switchs_first_frame_is_refused_with_its_retry_and_the_switch_rolls_back` のロールバックの `SetFormat(Bits8)` はそのまま。

## 14. 段階 5 の結果と判定(2026-10-03、S4 の後)

S4 の記録は `docs/research/evidence/m1b-s4/README.md`(8 つの実行、ユーザーの目視、Wayfire への引き継ぎの読み、G-R3、split の取りこぼしの解析、全状態のやり直しの指摘。ログは同じディレクトリの `runs.tar.xz`)。ここには G6 の控え、判定ゲート、推奨を書く。ADR のステータスは変えていない(ADR-004、008、009 は提案のまま)。

### 14.1 G6(2026-10-03、S4 の前。統合担当の控え `target/g6-notes.md` の写し)

- S4 の木は 7fea22b(木の ID `7fea22bf5c75-e3b0c44298fc-e3b0c44298fc`)。`target/tty-subject` を作って BUILD を書き、S4 が終わるまで木を変えなかった。
- `tty-run.sh --dry-run s4-sdr s4-hdr`: エージェントの環境で落ちる VT の 3 つの検査のほかは ok(被験体、BUILD、hdr-probe、`hdr-restore --dry-run`)。
- G-R3: `measure_split_4k`(release、ユーザーの許可、単独、load average 4.2)で、split の p50 − plain の p50 = 0.708 ms ≤ 1 ms で合格(plain 0.621 / 0.679 ms、split 1.329 / 1.391 ms。finish の戻りから fence / finish から fence)。
- **統合担当の判断**: G-R4 の「validation 0」と 7 章の `hdr-pattern`(`--validation` なし)の食い違い(13 章の T5 が残した)では、`tty-run.sh` を変えない。`hdr-pattern` の `validation_errors` は koke-gpu 自身の誤り(allocator のリーク)だけを数え、HDR の描画の経路の validation は T3 / T4 の L3 の GPU 試験(validation 付き)が受け持つ。`split` は `--validation fatal`。
- 手順書: `target/g6/s4-runbook.md`(書き手 1、確かめ役 2、直し 1。指摘 15 件を直した)。G-B4 の表は「記録だけ」として載せた。

### 14.2 S4 の結果(2026-10-03 00:49–01:01 JST)

| 実行 | tty_report | 要点 |
|---|---|---|
| split | PASS(2 回目の直しの tty_report。取りこぼしは注。S4 の直後は取りこぼしの 1 行で FAIL) | 取りこぼし 42 / 3552 の 1 行だけ。`validation_errors=0`、needs_sync 0、implicit 0、`census=ok`。反転は正しい(ユーザー) |
| delay | PASS | 判定に入らない。全フリップで `gpu_done=1`、IN_FENCE は pending、implicit 0、commit からフリップまで 32.9 ms 以上 |
| hdr-pattern | PASS | 取りこぼし 0 / 10793、XR30、BT2020_RGB + メタデータ + 10 bpc の読み直し、OSD は HDR、終了の戻し ok |
| hdr-toggle | PASS | 切り替え 3 回(合計 141–185 ms、Apply 123–140 ms)、最初のフレームはどれもふつうのフリップ、終了の HDR → SDR の戻し ok |
| hdr-rollback | PASS(直した tty_report。S4 の直後は tty_report の誤りで FAIL) | 注入した拒否から HDR にロールバック(271 ms)、終了コード 0 |
| hdr-roundtrip | PASS | 往復 3 回、resume ごとに HDR を書き直し、`census after resume` は 3 回とも `[]`、Wayfire は普通の SDR(ユーザー) |
| leftover-make | PASS | KILL で 137、HDR が残った(設計どおり) |
| leftover-start | PASS | max bpc 10 の残骸から SDR を書いた |

- ユーザーの目視: OSD はどの HDR の実行でも HDR。反転は正しい。split の 12 秒ごろのカクつき(40 回続けての取りこぼし)。異常はなかった(長い「信号なし」、強い光、hdr-restore はなかった)。G-B4 の表と、問い (ii)–(v) の個別の答えは記録がない。
- Wayfire への引き継ぎ(S4 の後に統合担当が読んだ DP-2): Colorspace Default、メタデータなし、max bpc 8、LUT / CTM なし、VRR_ENABLED 1(Wayfire 自身の値)。
- tty_report の直し: hdr-rollback の FAIL(「expected 2 for 0 resumes and 1 switches flipped by a commit of the whole state」)は、やり直しも断られてロールバックした切り替えを、全状態の commit でフリップしたと数えた tty_report の誤り。作業者の worktree の直し(`tty_report.rs`、`tty_report/color.rs`。テストを先に書いて赤を見た。`check.sh` 通過)は未統合。直しにも 14.5 の前提の誤りが残る。
  - 2 回目の直し(2026-10-03): セッションの中のやり直しは modeset を足さない(期待は 1 + resume の数)。`full_state_switches`、`takes_a_modeset`、`InjectedRollbackRetried` の Smithay の WARN を消した。G-R4 の決定に合わせ split の取りこぼしは注(`Missed::Noted`)。テストを先に書いて赤を見た。S4 の 8 つの実行はすべて PASS、check.sh 通過。

### 14.3 判定ゲート(2.2)

2.2 のゲートは G-R1–R4、no-go の条件、G-B1–B4 とブレンド空間の規則。HDR に別のゲートはなく、HDR は no-go の最後の行と、2.1 の完了条件 3(下の 2 つ目の表)で見る。

| ゲート | 結果 | 判定 | 根拠 |
|---|---|---|---|
| G-R1 分割の GPU テスト | koke-render の `split::invert_split_pass_matches_the_reference_in_one_submit`(不透明は完全一致、ブレンドは ±1、1 submit)と `split::pq_invert_split_pass_within_one_code` が、core と同期の validation の下で通る | 合格 | G2。CP-M1b のゲートの `check-gpu.sh`(7fea22b の前の木。7fea22b は koke-render に触れない) |
| G-R2 L3 の捕捉 | `vk_smithay::gpu_tests::effects` の `invert_effect_captures_only_when_what_is_under_it_changed_{normal,rotated}`(効果の下が変わったときだけ捕まえ、二重反転しない)、`an_invalidated_output_captures_its_backdrop_overlays_again`、`backdrops_of_frames_dropped_or_failed_draw_nothing` が通る | 合格 | G3、G3b。S4 の後の、7fea22b に `#[ignore]` の計測を 1 本足した木の `check-gpu.sh -p kokewm-core`(809 通過)でも通った |
| G-R3 4K の分割の GPU 時間 | split の p50 1.329 ms。plain より +0.708 ms(M1a の 0.57 ms より +0.76 ms) | 合格 | 14.1 |
| G-R4 S4 の定常 | split: 取りこぼし 42 / 3552(validation 付きの実行なので注。14.8)、needs_sync 0、implicit 0、validation 0。hdr-pattern: 取りこぼし 0 / 10793、needs_sync 0、implicit 0、`validation_errors=0`(14.1 の読み方)。hdr-roundtrip: census `[]` × 3。目視: 反転は正しい、OSD が HDR | 合格(14.8 の数え方。split の取りこぼし 0 は L3 の計測で受け入れた)。凍結した定義のままでは split の取りこぼしの 1 項目で不合格だった | 14.4 |
| no-go: 1 submit に収まらない | `EffectRenderer` / `EffectOps` の契約を変えずに 1 submit に収まる | 当たらない | G-R1 |
| no-go: Smithay の patch | 要らなかった(928d4a9 のまま) | 当たらない | |
| no-go: 二重捕捉 | 永続シーンを切らずに防げた | 当たらない | G-R2 |
| no-go: 期限(見積りの 1.5 倍) | 分割描画だけの作業の時間は測っていない(第 2–4 波でほかの作業と並行した)。分割描画で止まった段はない | 判定していない | 13 章 |
| no-go: PQ / 10bit が実機で成り立たない | 成り立った: XR30 RC_CCS_CC のスキャンアウト、BT2020_RGB + メタデータ + 10 bpc の読み直し、link-status good、OSD が HDR | 当たらない | 証拠の README |
| G-B1 SDR の一貫性 | kokeWM 7.3e-11 | 満たした | 2.2 の C2 の結果 |
| G-B2 FP16 の精度 | BT.2020 の原色で最大 155.9 コード | 外れた | 同 |
| G-B3 ハイライトの上の半透明 | 角度の規則を 36 のうち 6 で超え、12 列のうち 8 が α に単調でない | 外れた | 同 |
| G-B4 目視 | 表は記録されなかった(ユーザーは覚えていない) | 測っていない | 規則はすでに G-B2 と G-B3 で外れていて、G-B4 は判定を変えない(2.2) |
| ブレンド空間の規則 | どの候補も満たさない | ユーザーが決めた(2026-10-02): ADR-004 のまま | 2.2、12 章、ADR-004 の追記 |

2.1 の完了条件:

| 条件 | 状態 |
|---|---|
| 1 分割描画 | 満たした: `OutputRenderer` の `EffectRenderer`、ネスト(G4 の e2e、2 ホスト)と TTY(S4 の split。反転は正しく `census=ok`)、捕捉は効果の下が変わったときだけ、1 submit、効果の要素が消えると `EffectCache` が 0 に戻る(G3) |
| 2 色 | 満たした: koke-color(C1)、GPU の encode(G2。SDR は M1a と完全一致、PQ は ±1 コード) |
| 3 HDR の実機 | 実機で通った: HDR の起動、HDR ⇔ SDR の切り替え 3 回(黒、Apply、`set_format`、全面)、注入した失敗からのロールバック、VT 往復 3 回の後の再適用、残骸からの SDR の起動、通常の終了での SDR への戻し(4 回)。読み直しはどれも書いた値と合う。**実機で通っていないもの**: (a) 戻しの信号・開始の失敗・Fatal・panic の経路(L2 / L3 だけ。信号は通常の終了と同じ経路)、(b) KMS が最初のフレームを本当に断る経路(14.5 の問題がある)。**目視の記録**: OSD の HDR と異常のないことはある。問い (ii)–(v)(PQ の段、203 の白、BT.2020 のパッチ、カーソルの縁)の答えはない |
| 4 ブレンド空間 | G-B1–B3 の報告がある。G-B4 は記録なし。判定はユーザーの決定で ADR-004 のまま |
| 5 ADR と文書 | ADR-008、ADR-009 は提案の草案(CP-M1b)。ADR-004 は提案のまま(C2 の追記あり)。既存の ADR の追記、architecture.md、設計書 v0.5 の注は段階 5 の残り |

### 14.4 G-R4

- **G-R4 は合格(14.8 の数え方。split の取りこぼし 0 は L3 の計測で受け入れた)**: split の定常の取りこぼし 42 / 3552(1.18 %)は、validation 付きの実行なので注(M1a の validation の実行と同じ。tty_report の `Missed::Noted`)。split の取りこぼし 0 は、validation なしの L3 の計測(`split_cost::measure_split_render_to_commit_4k`、4K の debug ビルドで最大 3.89 ms)で受け入れた。ほかの項目(needs_sync、implicit、validation、hdr-pattern、hdr-roundtrip の census、目視)は満たした。tty_report は M1a と同じく、validation 付きの実行も含めてどの実行にも needs_sync 0 と IN_FENCE の implicit 0 を求める(注になるのは取りこぼしだけ)。凍結した定義のまま(split に取りこぼし 0 と validation 0 を同じ実行で求める)では不合格だった(下の推奨の 1 を 14.8 でユーザーが承認した)。
- 原因(証拠の README の「split の取りこぼしの解析」): `--validation fatal`(core と同期の検証)の CPU の費用が、描画パスの範囲(ダメージの外接矩形)の行の数につれて増え、動く矩形が下の辺にあると約 13–14 ms になる。そこに kokeWM の外の遅れ(HDMI-A-2 の HPD の揺れの窓で +15–35 %。窓の外でも、1 周目の早い時間に約 9 %、3 周目に 6–9 %)が重なると、16.67 ms の周期を超える。L3 の計測では、validation なしの split は 4K の debug ビルドで最大 3.89 ms、validation ありでも外接矩形が短ければ(窓なし)最大 3.25 ms。分割の経路の不具合ではない。
- validation 付きで 4K の split を回す限り、「取りこぼし 0」はこの機械では届かない。G-R4 は split に「validation 0」と「取りこぼし 0」を同じ実行で求め、7 章は split に `--validation fatal` を付けたので、両立しなかった(hdr-pattern では同じ食い違いを G6 で validation なしの側に倒した。14.1)。
- **計画がすべきこと(推奨)**:
  1. G-R4 の数え方を直す。P0 で凍結した規則の変更なので、ユーザーの承認が要る: 取りこぼし、needs_sync、IN_FENCE の implicit は validation なしの実行で数える。validation 付きの実行は「validation 0」と目視だけを数え、取りこぼしは注記にする(M1a の validation の実行と同じ扱い。tty_report の `Missed::Noted`)。S4 の split は、これで validation 0 と目視を満たす。
  2. split の「取りこぼし 0」を実機で閉じる: 次の TTY のセッションで、validation なしの split を 60 秒 1 回回す(`tty-run.sh` に validation なしの split の実行を足し、tty_report で validation 付きの実行の取りこぼしを注記にする。どちらも小さい。新しい候補なら G6 を通す)。L3 の計測から通る見込み(最大 3.89 ms で、外の遅れの 1.3 倍でも約 5 ms)。代わりに L3 の計測で受け入れるかはユーザーが決める(FakeScanout は vblank で歩調を取らず、LINEAR で、クライアントは代わりの窓なので、実機の実行より弱い)。
  3. 分割の経路は最適化しない(描画パスをダメージの塊ごとに分ける案は、validation を速くするだけで GPU の仕事を増やす)。
- 推奨は 1 と 2(2 は次の TTY のセッションに相乗りさせる)。2 の結果を待たずにレンダラの方式の判定(14.6)を進めてよい。S4 のデータに分割の経路を疑わせるものはない。

### 14.5 S4 で分かったこと(ADR-008 と M2 へ)

- **全状態のやり直しは全状態の commit ではない**(レビューの指摘。Smithay 928d4a9 のコードで確かめ、S4 の hdr-rollback の seq 5 と合う。証拠の README の「全状態のやり直し」): `ResetStateAndPresent` の `reset_state` は、セッションの中では modeset を起こさない(kokeWM の `Queued.modeset` は `commit_pending()` で、`reset_state` が読み直した状態と比べるのは active、mode、vrr、connectors だけ)。やり直しは、Smithay の Full の準備されたフレーム(空にならず、使えるプレーンをすべて入れて使っていないものを戻し、プレーンの TEST_ONLY をやり直す)のふつうのページフリップになる。`reset_state` は全面を描かせない(Smithay は `reset_pending` によらずスロットの buffer age で描く。`compositor/mod.rs:2186`、`:2246`)。やり直しが全面を描き直すのは、最初のフレームが断られたときに `DrmPresenter::queue` が中身を忘れた(`forget_contents`)からである。
  - この前提に立つ文: 3 の「切り替えの最初のフレーム」、8 章のリスクの「`set_format` の後の形式の変わるフリップを i915 が断る」と「全状態の commit のやり直しが 2 回目の暗転になる」の行、13 章の T5 の仕上げの「全状態の commit は成功するまで残る」、architecture.md の `ScanoutChain::resume`(「次の commit が全状態を適用し直す」)、ADR-008(提案)の最初のフレームの 2 つの経路。
  - テストの側: `FakeScanout::resume`(無条件に `commit_pending`)、`app/tty/hdr/tests.rs` のやり直しとロールバックのフレームの `Queue { modeset: true }`、tty_report の「やり直しが通った切り替えは modeset が 1 つ多い」(直した tty_report も残す)、`InjectedRollbackRetried` と許可リストの「Smithay の WARN の後のやり直しの INFO」(Smithay の WARN「New screen configuration invalid!」は modeset の経路にしか出ないので、セッションの中では起きない)。
  - 直し(2026-10-03): tty_report の項目は済んだ(14.2 の 2 回目の直し)。この直しで、`FakeScanout::resume`(共有の装置の状態を `DeviceState` に改名し、CRTC が点いているかを足した。`FakeKms` の pause の後の activate と reset が全出力を切り、成功した commit が点ける。commit が modeset かは CRTC が切れているかで決まり、`resume` は Smithay の `reset_pending` だけを写して modeset を保留にしない)、`app/tty/hdr/tests.rs` のやり直しとロールバックのフレーム(ふつうのフリップ)、L3 の `toggles_switch_the_color_and_a_refused_first_frame_rolls_back` の modeset の数(1)、`present_first` の注釈(ログのメッセージは変えない)、許可リストの「Smithay の WARN の後のやり直しの INFO」の理由(規則は残した。tty-run.sh の写しも)、architecture.md(`ScanoutChain::resume` ほか)、ADR-011 と ADR-016 の注を直した。偽物を先に変え、古い前提のテスト(L2 の 5 本と L3 の 1 本)が赤になるのを見てから直した。
  - 2 回目のレビューの直し(2026-10-03): 上と ADR-008、ADR-011 の注が `reset_state`(`reset_pending`)に全面を描かせていたのを直した(Full のフレームは空にならず、プレーンをすべて入れ、試験をやり直すが、描くのは buffer age のとおり)。最初のフレームを断るのは、ページフリップの経路では commit だけ(描画のときの TEST_ONLY は要素を primary プレーンに移す)。`FakeKms` の activate は、Smithay の `activate(true)`(`device/mod.rs:437`)のとおり、止まっていた装置のときだけ全出力を切る。`FakeScanout` の空のフレームの規則の 2 つの半分(CRTC が切れている、`reset_pending` が断られた commit を越えて残る)を別々に固定するテストを足した(CRTC の半分を外すか、断られた commit で `reset_pending` を消すと、このテストだけが赤になるのを見た)。同じ言い方を architecture.md の `ScanoutChain::resume`、`ScanoutChain::resume` と `present_first` の注釈、`FIRST_FRAME_RETRY` の注釈でも直した。
  - S4 の判定は変えない: S4 では、実機の KMS は最初のフレームを一度も断らなかった(hdr-toggle の 3 回と hdr-rollback の 1 回目はふつうのフリップ、hdr-rollback の 2 回目は Smithay の前の注入)。
  - ADR-008 を承認する前に決めること: やり直しを本当に全状態の modeset にする手段を探す(Smithay を patch せずに)、やり直しをやめてすぐにロールバックする、今の振る舞い(全面のふつうのフリップを 1 回)を正しく書いて残す、のどれか。どれでも上の文とテストの前提を合わせる。
- **ブロックする Apply は 400 ms を超えうる**: hdr-rollback の 1 回目の Apply が 405.9 ms(ほかの 5 回は、ロールバックの Apply を含めて 118–140 ms)で、その切り替えでメインスレッドは 445 ms 止まった。原因は分からない。ADR-008 の見込み(1 回で 120 ms 以上、ロールバックを含めて約 250 ms)に、実測の幅として足す。
- **切り替えの実測**(hdr-toggle と hdr-rollback の 5 回): 黒 3.3–14.8 ms、Apply 123–406 ms(ロールバックの Apply 118.4 ms)、`set_format` 0.22–0.26 ms、最初のフレーム(ふつうのフリップ)14.7–31.3 ms、合計 141.7–445.0 ms(ロールバックした 1 回は 271.3 ms)。
- **VRR**: Wayfire は DP-2 に VRR_ENABLED=1 を残し、kokeWM の開始と resume の modeset で Smithay が 0 を書く(1.2 と 3 のとおり)。
- **Wayfire への引き継ぎ**: hdr-roundtrip で HDR を残したまま渡しても、Wayfire(wlroots 0.20)は普通の SDR で映した(目視)。1.2 の「Wayfire の復帰の commit が直す見込み【推論】」は、目視の範囲で確かめた。S4 の後の DP-2 は Default、メタデータなし、max bpc 8。
- **hotplug の揺れと外の遅れ**: kokeWM が HDMI-A-2 を消すと(開始の AllOff、resume)、約 8.2–13.0 秒の間に HDMI-A-2 の uevent が 4 つ来て(S3b)、その窓の一部で kokeWM の描画が遅くなる(validation なしの hdr-pattern でも 1.03 → 1.36 ms)。遅れは kokeWM のプロセスの外で起きるが、揺れは kokeWM が起こす。validation なしでは無害。どの TTY の実行でも、この窓の数字はこれで読む。M2 の hotplug(11 章)の前提に足す: 揺れの間の描画の遅れと、駆動しない出力を消さない案を 1 回試すこと(S3b の申し送り)。

### 14.6 go / no-go の推奨

- **レンダラの方式(display list、永続 FP16 シーン、encode パス、1 submit)と分割描画: go(続ける)**。G-R1–R3 は合格で、no-go の条件はどれも当たらない(期限は判定していない)。PQ の encode と 10bit は実機で成り立った。G-R4 で外れた 1 項目は validation の費用と外の遅れで説明でき、分割の経路は validation なしで 4K の debug ビルドの最大 3.89 ms。条件: 14.4 の G-R4 の扱いをユーザーが決める。
- **ブレンド空間: ADR-004 のまま**(ユーザーの決定、2026-10-02。12 章)。G-B4 の記録はないが、規則はすでに G-B2 と G-B3 で外れていて判定を変えない。kokeWM に固有の弱点(BT.2020 で飽和した HDR のハイライトの上の半透明の色相)は M5 で見直す。ステータスの変更(提案 → 承認)はこの記録では行っていない。
- **HDR の出力(ADR-008)**: ADR-008 の承認の条件(S4 で HDR の起動、切り替え、ロールバック、VT 往復の後の再適用、残骸からの SDR の起動、終了の戻しが通る)は満たした。14.5 の全状態のやり直しを決めてから承認する(2026-10-03: 14.8 の 3 のとおり、ADR-008 は今の振る舞い(セッションの中のやり直しは全面のふつうのフリップ)を記録した。承認は別に行う)。
- **カーソル(ADR-009)**: S4 の HDR の実行は合成のカーソルで描いた。問い (v)(縁取り、203 の白)の答えは記録がない。

### 14.7 ユーザーに決めてもらうこと

1. G-R4 の数え方の変更(14.4 の 1)。凍結した規則の変更。
2. split の「取りこぼし 0」を閉じる方法: 次の TTY のセッションで validation なしの split を 1 回(推奨)、または L3 の計測で受け入れる(14.4 の 2)。
3. 全状態のやり直しの扱い(14.5)。ADR-008 の承認の前に。(2026-10-03: 決まった(14.8 の 3)。ADR-008 は今の振る舞いを記録した。承認は別に行う)
4. 問い (ii)–(v) と G-B4: 覚えていることがあれば記録する。なければ記録なしのまま(判定は変わらない)。
5. ADR のステータス(ADR-004 の承認、ADR-008、ADR-009)を変える時期。

### 14.8 ユーザーの決定(2026-10-03)

- 1 と 2: G-R4 の数え方を変える(凍結した規則の変更を承認)。取りこぼし、needs_sync、IN_FENCE の implicit は validation なしの実行でだけ判定し、validation 付きの実行では取りこぼしを注として記録する(M1a の validation の実行と同じ扱い)。split の「取りこぼし 0」は、validation なしの L3 の計測(`split_cost::measure_split_render_to_commit_4k`、4K の debug ビルドで最大 3.89 ms)で受け入れる。新しい実機のセッションはしない。
- **go / no-go: go**。今のレンダラの方式(display list、永続 FP16 シーン、encode パス、1 submit、分割描画)を続け、次のマイルストーンへ進む。
- 3: 全状態のやり直しは、セッションの中ではふつうのフリップ(Smithay の `reset_state` は状態を読み直すだけで、`commit_pending()` は偽)であることを ADR-008 と tty_report に合わせる(統合担当。ADR-008 の承認はその後)。
- 4: 問い (ii)–(v) と G-B4 は記録なし(ユーザーは覚えていない)。判定は変わらない。
- 5: ADR のステータスの変更は、ユーザーの指示(実装のセッションでは機能を先に)により、M1a の完了の文書と一緒に後で行う(`target/m1a-completion-pending.md`)。

## 15. M1b の完了(記録、2026-10-08)

- **判定**(14.8、2026-10-03): go。G-R4 の数え方を変え、split の「取りこぼし 0」は validation なしの L3 の計測で受け入れた。全状態のやり直し(セッションの中ではふつうのフリップ)は ADR-008 と tty_report に合わせた。ブレンド空間は ADR-004 の決定 1 のまま(2026-10-02 の決定)。記録のコミットは eab5206、証拠は `docs/research/evidence/m1b-s4/`(S4 の 8 つの実行)。
- **2.1 の完了条件**: 1–4 は 14.3 の表のとおり(4 は G-B4 の記録がなく、ユーザーの決定で ADR-004 のまま)。5(ADR と文書)の残り:
  - ADR のステータス(ADR-004 の承認、ADR-008 と ADR-009 の承認)と、既存の ADR の M1b の追記(10 章の ADR-003、007、011、014、016)の照合は、14.8 の 5 のとおり後に回し、ユーザーの決定(2026-10-08。`m2-codex-review.md` の 6 章の 5)で、M2 の `main` へのマージのときに M1a と M2 の分と一緒に行う。照合は、マージの前に各 ADR の「追記: M2 の完了の照合(2026-10-08)」に書いた(10 章で書くはずで書いていなかった ADR-003 と ADR-007 の M1b の追記も、そこに書いた。10 章の外の ADR-005 の M1b の台帳の鍵と、ADR-016 の M1b の変更も)。ステータスはマージのときのユーザーの承認で。
  - **ADR のステータス**(2026-10-09、ユーザーの承認。「全部すすめで」。`docs/adr/README.md`、`m2-codex-review.md` の 14 章の 5): ADR-004 は承認済み(2026-10-08。決定 1–3 は 2026-10-02 のユーザーの決定による)、ADR-008 は承認済み(2026-10-08。S4 で条件を満たした)。ADR-009 は提案のまま(S4 の `hdr-pattern` の問い (v) の答えが記録にない)で、M2 で外れた決定 4 の関門のカーソルは M3-0 の Z17 で戻す。M1b の追記(ADR-003、005、007、011、014、016)は確定した。M1b の validation なしの計測(`measure_split_4k`、`measure_delay_iterations_per_ms`、`measure_split_render_to_commit_4k` の off の 1 回)は ADR-014 の承認済みの逸脱 1 に入る(14.8 の決定はこの読みに立つ)。決定は各 ADR の「追記: M2 の完了でのユーザーの決定(2026-10-09)」。
  - 設計書 v0.5 の注(10 章: §1-5、§2.1、§3.4、§6.6 の max bpc と libdisplay-info、§8、§9)は、2026-10-08 に `architecture-proposal.md` の末尾に足した(本文は v0.4 のまま。2026-10-09 にユーザーが確かめた)。
- **その後の実機**: HDR の出力は M2 の S6a(s6-hdr-144、s6-hdr-on、s6-hdr-restart、DP-2 を HDR にした s6-dpms。`docs/research/evidence/m2-s6/`)と、マージの前の TTY のセッションの s6-dpms(HDR の DP-2 で電源の切りと入れ 40 回、終了で SDR に戻して読み直した。`docs/research/evidence/m2-premerge/`)でも通った。
- **Codex の見直し**(2026-10-08): M1b の 6 コミット(d7eaf6d から eab5206)も `main..m2` の範囲に入った。色と HDR の KMS は束 B3、koke-color と encode は束 B8。M1b のコードへの直し(HDR のシンクの Static Metadata Type 1 の B3-10、MaxFALL ≤ MaxCLL の B3-11、PQ の scale の溢れの B8-03 など)は直しの波 1–2 に入り、R と R2 で閉じた。記録は `docs/design/m2-codex-review.md`。
- **main へ**: M1b は単独では `main` に入れず、`m2` と一緒に `git merge --ff-only m2` で入る(ユーザーの承認)。
