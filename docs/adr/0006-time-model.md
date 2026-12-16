# ADR-006: 時間モデル

- ステータス: 承認済み(2026-11-20、M7 のマージ。ユーザーの答え「全部おすすめで」(`docs/design/m7-merge-questions.md` の Q1 の (a)。judgment-log 121.10 の J-8258)で、M3(決定 1–5、9、10)、M4(6–8)、M5a(9 の形。草案とした M5a の波 0 の追記も)の実装と照らして確定した。受け入れのセッションは 1 回の軽い受け入れと普段使いに替わった(J-5120–J-5122))。前は草案(2026-10-08、M3-0 の波 0)。M3 の R2 の追記(2026-10-10。headless の合成の vblank)あり。M3 の Z5b の追記(2026-10-10。決定 2、3、5、10 の koke-timing と app の分。headless は統合で)あり。M4 の N2 の追記(2026-10-10。決定 6、7 の koke-anim の分: 格子の点、上限、持つ状態、変化)あり。M5a の波 0 の追記(2026-10-14。決定 9 の実装の形の草案: 推定と費用の類、測れる区間、即時の理由、目標の選びと過負荷、計画し直し、VRR の時計、commit-timer の目標、取りこぼしの基準、Z14 の再生の下調べ)あり。この追記は草案で、M5a の完了で実装と照らして確定する(2026-11-20 に確定した)。M5a の波 1 の T1 と T3 の追記(2026-10-15。koke-timing の `RenderEstimate` と `StartPlan`、余裕 1 ms の再生、stats と `tty_report` の取りこぼしの基準)あり
  - m3-plan.md 第 1 版の 3 の 8、5 章の Z5 と Z5b、10 章の ADR-006、13.2 に基づき、ブランチ `m2` の 9e9a2dc のコードと照らして書いた。
  - 2026-10-09 にブランチ `m3` で `docs/adr/` に入れた(M3-0 の波 1)。そのとき、M2 を入れた main の b357d02 と照らし直し、M2 の Codex の直しの波で動いた行番号(`KC/app/tty/power.rs`、`KC/backend/nested/host.rs`)を直した。同じ波の Z11 が `scripts/check-deps.sh` を書き換えたので、その行番号も直した。決定は変えていない。
  - 決定 1–5、9、10 は、M3 の Z5b の実装と照らして M3 の完了で確定する。決定 6–8(飛ばしたときの中身、格子と sample、変化の時刻)は、koke-anim と fx を作る M4 の完了で確定する。(2026-11-20 に M7 のマージで確定した。J-8258)
  - 設計書 §10 の予定(ADR-006 は M4)を M3-0 に早めた(m3-plan 3 の 8)。設計書 §1 の 7 と §3.5 の 6(時間の二層)、§5.3 の koke-anim と koke-timing の素描、§5.5、§6.2 の「時間(二層)」、§6.3、§6.9 の細部を決める。

パスの略: `KC/` = `crates/kokewm-core/src/`、`KTG/` = `crates/koke-timing/src/`、`KTM/` = `crates/koke-time/src/`。

## 背景

- 設計書の時間の二層(§1 の 7、§6.2)
  - 状態を持つシミュレーション(wobbly、アニメーションの完了、ghost の解放)は、単調な sim clock で進める。出力ごとの描画は、その状態を純粋に sample するだけにする。
  - 純粋な曲線(ばね、ベジエ)は、出力ごとの目標の提示時刻でそのまま sample する。
  - wobbly は 1/240 秒の大域の格子で積分し、1 回の呼び出しで回す step の数に上限を付ける(§6.3)。
- M5a の予測のスケジューラは、描き始めを「予測の vblank −(CPU + GPU の推定 + 余裕)」に遅らせる(§6.9、m3-plan 13.2)。目標の時刻をアニメーションの側で求めると、スケジューラを替えるときに koke-anim と fx も変わる(調査 A risks 7)。
- HEAD(9e9a2dc。行番号は b357d02 のもの)の事実
  - koke-time は `MonoTime`(CLOCK_MONOTONIC の原点からの `Duration`。`KTM/mono_time.rs:8`)、`Clock`(`KTM/clock.rs:9`)、`ManualClock`(`KTM/clock.rs:34`。戻すと panic、`:61-67`)だけを持つ。本物の時計は app の `MonotonicClock`(`KC/app/clock.rs:14`)で、壁時計は `clippy.toml` が禁じる(ADR-007 決定 7)。koke-anim はまだない(`scripts/check-deps.sh:166` の行は予約)。
  - koke-timing の時計は `FrameClock::handle(ev, now) -> ClockActions`(`KTG/clock.rs:13`)。`ClockActions` は `render: bool`、`send_client_frames`、`bufferless_commit`、`timer`、`alarm`、`diagnostics` で(`KTG/clock.rs:81-95`)、描いたフレームがいつ見えるかを出さない。
  - `VblankClock` は mode の refresh だけを知る(`KTG/vblank.rs:55, 80`)。`ClockEvent::FrameDone` は時刻を持たず(`KTG/clock.rs:30`)、TTY の app は事象を読んだときの `now` を渡す(`KC/app/tty.rs:578`)。フリップの vblank の時刻(`flip_time`、`KC/app/tty.rs:559, 1394-1406`)は、presentation(`Shown::vblank`、`:569`)と stats にだけ行く。
  - `HostFrameClock` はホストの refresh を知らない。ホストの presentation(ホストの時計が CLOCK_MONOTONIC のときだけ。`KC/backend/nested/host.rs:276-277`)は、`Shown::relayed` でクライアントへの feedback にだけ行き(`KC/app/nested.rs:353-370`)、時計に入らない(ADR-013 の追記 M2 の 3)。
  - `FallbackTimer` は描かない(`KTG/fallback.rs:20-23`、`:62-81`)。
  - 描画で時刻を読むのは debug scene だけで、描き始めの `now − started` を使う(`KC/app/tty.rs:1197-1199`、ネストは `KC/app/nested.rs:613-616`)。frame callback の `done` は答えたときの `now` のミリ秒(`KC/app/frame_callbacks.rs:461`)。commit-timing は次のフリップを `now + refresh` とみなす(`:462`。ADR-019 決定 14)。
  - CLOCK_MONOTONIC は suspend の間を数えない。起床は CLOCK_BOOTTIME − CLOCK_MONOTONIC の増えで知る(`WakeDetector`、`KC/app/wake.rs:42-60`。TTY だけ)。それでも freeze と resume の間は CLOCK_MONOTONIC が進み、眠る前のフリップが 1 秒の見張りを超えて見える(`KC/app/tty.rs:1086-1088`、ADR-019 の背景)。VT の pause(`KC/app/tty.rs:647, 753`)、DPMS(`KC/app/tty/power.rs:160, 199`)、全出力の消灯の間も CLOCK_MONOTONIC は進む。
  - 契約には時刻の点がない(長さの `Request.budget_ms` だけ。`proto/kokewm/policy/v1/policy.proto:262`)。契約 v2 のアニメーションも、長さと曲線の宣言である(m3-plan 3 の 22)。
- 計画の裁定(m3-plan 3 の 8)
  - 目標の提示時刻を koke-timing の `FrameClock` の出力にする。
  - suspend の後は、1 回で進める step の数に上限を付け(wobbly の 1/240 秒の格子)、アニメーションは終わりの状態に飛ばす。
  - xdp-gnome 50 は `disable-animations` を送らない(バイナリの文字列にない。m3-plan 1.3)ので、入力に入れない。
  - 実装は M3 の波 3 の Z5b(遅くとも M4 の始め)。M3 にこれを読む項目はない。

## 決定

1. **時刻は `MonoTime` 1 つにする**(今のまま)。
   - 時点は `MonoTime`、長さは `Duration`。読むのは `koke_time::Clock` を通してだけで、本物は `MonotonicClock`、試験は `ManualClock`。純粋な部品(koke-timing、koke-anim、`capture`、`RecoveryGuard` など)は時刻を引数で受け、時計を読まない。
   - 外から来る時刻は CLOCK_MONOTONIC のものだけを使う。DRM の vblank は `DrmEventTime::Monotonic` を使い、Realtime なら読んだときの `now` にする。ホストの presentation は、clock_id が CLOCK_MONOTONIC のときだけ使う。
   - CLOCK_BOOTTIME は起床を知るためだけに読み、時刻の基にしない。suspend は sim clock への知らせで扱う(決定 5)。
   - C# のポリシーには時刻の点を渡さない(長さだけ)。毎フレームの時刻は Rust の中だけにある(設計書 §6.11 の「毎フレームのものは宣言だけ」)。

2. **目標の提示時刻は、フレームの時計の決定の一部である。**
   - `ClockActions::render` を `bool` から `Option<MonoTime>` に替える。`Some(t)` は「今描け。そのフレームは t に見える見込み」、`None` は描かない。目標のない描画と、描かない目標は、型で作れない。設計書 §5.3 の素描の `SchedAction::RenderNow { target }` を、M2 の `ClockActions` の形で実現する。
   - t は、そのフレームが見えたときに presentation-time で返す時刻(ADR-019 決定 13。TTY はフリップの vblank、ネストはホストの presented)の予測である。見込みと実際の差は、同じ定義の時刻どうしで測れる。
   - 不変条件(どの時計も):
     - `now < t`(時刻の終わりで足せないときだけ `t = now`)。
     - 同じ時計の続く目標は減らない。時計は最後の目標を覚え、計算がそれを下回れば最後の目標に揃える。
     - 揃える前の計算は `max(now, 最後に見えた時刻) + refresh` を越えない(refresh は時計が使う値。決定 3)。揃えた後の目標は、これか前の目標の大きい方を越えない(ネストでホストの refresh が替わったとき、前の目標がこれより先にありうる)。この上限は決定 3 の求め方の性質で、M5a は推定の分だけ広げてよい(決定 9)。
   - 出力のフレームの描画のうち時刻に依るものは、すべて目標だけを読む: fx と koke-anim(M4)、UI の木の transition とデコレーションカーソルの動き(M6)、利用者のシェーダの時刻(m3-plan 13.5)。どれも `now`、描き始めの時刻、時計の中の状態を読まない(出力のフレームでない窓のキャプチャは決定 4)。
   - app は描くとき、その描画を決めた決定の目標を使う(ループの反復の中で決定が替われば、最後の決定のもの)。

3. **時計ごとの目標**
   - 見えた時刻を時計に渡す事象を足す: `ClockEvent::Shown { at: MonoTime, refresh: Option<Duration> }`(この出力のフレームが `at` に見えた。設計書 §5.3 の素描の `on_vblank(presented, seq)` の時刻にあたる)。どの時計にとっても描くきっかけでも、callback に答えるきっかけでもない。
     - TTY: presenter が認めたフリップごとに、`flip_time` の時刻で `FrameDone` の直前に渡す(シーンのフレームも、色の切り替えのフレームも)。`refresh` は `None`(KMS の vblank は refresh を教えない)。どちらの決定も今の `apply` で行う。
     - ネスト: ホストの `HostPresentation::Presented` ごとに、ホストの時刻と refresh(0 は `None`)で渡す。discarded は渡さない。presentation は frame done より先に読まれる(`KC/app/nested.rs:321-324`)。
     - headless(M3 の R2): 合成した vblank の時刻で渡す。
     - 起床で捨てたフリップ(`abandon_flip`、`KC/app/tty/wake.rs:253`)は `FrameDone` だけで、`Shown` を渡さない。
   - `VblankClock`: 最後の `Shown` の時刻 a と mode の refresh r(1 ms 未満なら今の `MIN_REFRESH` の 1 ms。`KTG/vblank.rs:30, 82`)から、`a + k·r`(k ≥ 1)のうち `now` より後の最初のものを目標にする。a がなければ `now + r`。
     - `Resume`(VT の activate、DPMS の点灯、ロストの作り直しの後。m3-plan 4.2 の「時計は pause と同じ扱い」)は a を忘れる。他の VT のデスクトップやロストが CRTC の時刻を変えうるため。
     - mode の変わる head は adopt で新しい時計になる(`KC/app/tty/heads.rs:451, 469`)ので、a を持ち越さない。
     - 起床の後は、次の `Shown` まで眠る前の a を使う(誤差は 1 refresh 未満。最初のフリップで直る)。
   - `HostFrameClock`: 同じ規則で、a と r は最後の `Shown` のもの。r が分からなければ 1/60 秒(ネストの出力は mode を持たずに作られ、`show_frame` が 60 Hz を告げる。`KC/app/nested.rs:231-240`、`KC/output/render_state.rs:23, 353-359`)。presentation は目標にだけ使い、歩調は今のままホストの frame done で決める(ADR-013 の追記 M2 の 3 の「presentation は時計に入れない」を「歩調に入れない」に改める。Z5b の追記)。
   - `FallbackTimer`: 描かないので、目標を出さない。`Shown` は poll。tick は sim clock を進めない(描くフレームのない間の隔たりは、次に描くフレームで決定 5 が扱う)。
   - headless: `VblankClock` をそのまま使う(m3-plan 3 の 41 の「時計はタイマ」を、mode の refresh の格子の時刻に合成の vblank を出すタイマと読む)。合成の vblank は格子どおりに来るので、遅れのないフレームでは目標と見えた時刻が一致する。M4 の動きのゴールデンの基準にできる。

4. **出力ごとに、自分の目標で sample する。**
   - どの描画も、自分のフレームの目標で sample する。2 つの出力にかかる窓は、出力ごとに違う時刻の姿を見せる(差は遅い方の出力の 1 refresh 以内)。
   - 出力のキャプチャ(相乗り)は、出力のフレームと同じ目標を使う。ダメージのない capture-only の submit は永続のシーンを encode するだけで、sample し直さない。出力のフレームでない描画(窓のキャプチャのオフスクリーン)には見えるときの見込みがないので、描く時刻(`now`)で sample する。この時刻は ADR-010 の草案 決定 10 が、そのフレームの presented にする時刻と同じである(sample した時刻と、読み手に告げる時刻が一致する)。先に sim clock をその時刻まで進める(決定 5)。期限と描き方の細部は ADR-010。
   - frame callback の `done` の時刻と、クライアントへの presentation は、この ADR で変えない。

5. **sim clock は全出力に 1 つで、長い隔たりと起床で飛ばす(suspend の clamp)。**
   - koke-timing に純粋な `SimClock` を置く。シミュレーションの今 S(進めた所)を持ち、`advance(to)` は次のどれかを返す。
     - `Stay`: `to ≤ S`。何も進めない(その出力は持っている状態を sample する)。
     - `Step { from, to }`: `to − S ≤ MAX_SIM_ADVANCE`。
     - `Jump { to }`: それより長い隔たり、最初の advance、`interrupt()` の後の最初の前進。
   - `Step` と `Jump` の後は S = to。S は減らない。
   - `MAX_SIM_ADVANCE` は 250 ms(1/240 秒の格子のちょうど 60 step)。ふつうのフレームの間(最も遅い 23.976 Hz の mode で 41.7 ms。取りこぼしが 2 つ続いても 125 ms)より十分長く、それを越える隔たりはアニメーションでなく止まり(VT の pause、DPMS、全出力の消灯、眠り、ブロックする commit、ロストの作り直し)である。M4 の wobbly の計測で変えてよい(この ADR の追記で)。
   - `interrupt()` は、起床(`WakeDetector`)で app が呼ぶ。CLOCK_MONOTONIC は suspend を数えないので、隔たりだけでは眠りを見落としうる。ネストは起床を見ない(ホストが扱い、隔たりの規則だけが効く)。M3 の R3(logind の delay inhibitor)が入っても、知らせの源は `WakeDetector` のままにする(R3 は削る順にあり、`WakeDetector` は戻り道として残る。m3-plan 3 の 41)。
   - 進めるのは次の所だけ: 出力の描画(その目標まで)、窓のキャプチャの描画(描く時刻まで。決定 4)、シミュレーションへの変化(その `now` まで。決定 8)。
   - 1 つにする理由: 出力ごとの隔たりは「その出力が止まっていた」(1 枚だけ DPMS で消えていた)だけのことがあり、そのとき他の出力ではアニメーションが続いている。全出力の目標を見る 1 つの時計だけが、全体が止まったかを知る。

6. **飛ばすときは、どのシミュレーションも終わりの状態にする**(M4、fx)。
   - wobbly は静止の扱い(設計書 §6.3 の `is_settled` の後と同じ: 正確な恒等変換と、スナップした位置)にする。掴んでいれば grab は続き、格子は今の位置の静止から始め直す。
   - アニメーションはすべて終わりの値にする(純粋な曲線も。目標が終わりより前でも)。ghost は完了とし、全出力で次のフレームが見えたら放す(設計書 §6.2)。
   - 遅れを早回しで取り戻すことも、積み残しを次のフレームへ持ち越すこともしない。

7. **wobbly の 1/240 秒の格子**(M4、koke-anim)
   - 格子の点 k は MonoTime の原点から k/240 秒。整数で計算する: `k = ⌊t_ns · 6 / 25,000,000⌋`(u128)、点の時刻は `⌈k · 25,000,000 / 6⌉` ns。浮動小数で積み上げない(点がずれ、呼び方で結果が変わる)。
   - `Wobbly::step(until)` は、持っている最後の点の次から、until 以後の最初の点(until がちょうど点ならその点。`⌈until_ns · 6 / 25,000,000⌉`)までを、dt = 1/240 秒の固定の step で積分する。持っている状態が until を挟むので、S までのどの t も補える。過去の時刻なら何もしない。`step(100 ms); step(110 ms)` と `step(110 ms)` の結果は同じ(設計書 §6.3)。
   - 1 回の上限は 61 step 以上(250 ms の 60 step と、始め直しの点の揃えの 1)。上限を越える求めは決定 6 の飛ばしと同じにする(上限で切って時刻だけ進める、は作らない)。SimClock が先に `Jump` を出すので、ふつうは当たらない。
   - `sample(t)` は、持っている格子の状態を線形に補う純関数で、出力の sample の順に依らない。持つのは S から `MAX_SIM_ADVANCE` 前までの状態(どの描画の時刻も `now` より後か `now` で、S は決定 2 の上限の内にあるので、S との差はその上限より小さい。M3 では最も遅い出力の 1 refresh)で、それより前の t には最も古い状態を返す。S より後の t は求めない(描く出力は、先に S を自分の目標まで進める)。
   - 純粋な曲線は格子を使わず、目標で直接 sample する。完了の判定は S で行う(S ≥ 始まり + 長さ)。

8. **変化の時刻**(M4、fx)
   - 始まり、retarget、grab、drag、release は、sim clock を変化の `now` まで進め(決定 5。長い隔たりなら古いものだけが飛ぶ)、その後の S で効かせる。S より前の目標の sample は前の状態を見る。どの出力でも、目標が S 以後の最初のフレームから変化が見える。
   - 静かなデスクトップ(どの出力も描いていない間)で始まるアニメーションは、S を `now` まで進めてから始まるので、最初のフレームで終わってしまうことはない。
   - retarget は値と速度を保つ(設計書 §6.2)。
   - 契約のアニメーションの宣言(長さと曲線。m3-plan 3 の 22)には、Rust がこの規則で時刻を付ける。C# は時刻の点を見ない。
   - キャプチャ中にアニメーションを止める入力(ScreenCast の `disable-animations`)は設けない。

9. **M5a の予測のスケジューラが変えるものと、変えてはならないもの**
   - 変えるもの(koke-timing の中と app)
     - 描き始め: `VblankClock` が目標を先に決め、始まり = 目標 −(CPU + GPU の推定 + 余裕)にタイマを置く。GPU の推定は M3-0 のパスごとの時刻の窓の最大(m3-plan 13.2)。
     - 目標の求め方: 履歴(mode が変われば捨てる。設計書 §6.9)、VRR では見込みのフリップの時刻。
     - 決定 2 の上限を、推定の分だけ広げること: CPU + GPU の推定が refresh を越える出力(DP-2 の 144 Hz は 6.9 ms)では、保留のフリップは 1 つまでなので、正しい目標が `最後に見えた時刻 + 2 refresh` 以後になる。VRR では refresh を、VRR の範囲の最も長いフレームの間と読む。
     - 時計への入力(推定、VRR の状態)。
     - commit-timing の「次のフリップ」: 今の `now + refresh`(`KC/app/frame_callbacks.rs:462`)は VRR で成り立たないので、目標を読むように替える(M5a の計画で決める)。
     - 取りこぼしの分け方(m3-plan 3 の 52)の基準の時刻。
   - 変えてはならないもの
     - `ClockActions::render: Option<MonoTime>` の意味と、決定 2 の不変条件のうち `now < t` と、目標が減らないこと。目標と `now` の差が決定 7 の持つ幅(`MAX_SIM_ADVANCE`)より短いこと。
     - 決定 4–8(出力ごとの sample、sim clock、飛ばし、格子、変化の時刻)。
     - koke-anim と fx が、目標と `SimClock` だけを読むこと。これで M5a は koke-anim と fx に触れずに済む(m3-plan 3 の 8)。

10. **置き場と Z5b の試験**
    - koke-timing(Z5b): `ClockActions::render: Option<MonoTime>`、`ClockEvent::Shown`、`VblankClock` と `HostFrameClock` が共有する crate の中の小さな型 1 つ(最後に見えた時刻と refresh から次に見える時刻を出す)、`SimClock`、`SimAdvance`、`MAX_SIM_ADVANCE`。依存は増えない(koke-time だけ。ADR-007 の表のまま)。一文責務を「フレームの時刻を決める: 出力ごとの時計がいつ描き、そのフレームがいつ見えるかを決め、1 つの sim clock がシミュレーションを一歩ずつ進めるか飛ばすかを決める」に改める(m3-plan 4.1 の行)。
    - app(Z5b): TTY、ネスト、(R2 があれば)headless が `Shown` を渡す。ネストは `NestedOutputDriver` が `HostFrameClock` を持ち、その決定を `pacing` で返す(`KC/backend/nested/driver.rs:20-32`)ので、`Shown` も driver を通す。`render` の形に合わせる(`KC/app/tty.rs:1082`、`KC/app/nested.rs:564`、driver の単体の試験)。目標を読む所は足さない: debug scene、frame callback の `done`、commit-timing は今のまま。`SimClock` を作って結ぶのは M4 の fx。
    - koke-anim の格子と sample、fx の飛ばしと変化の時刻は M4。
    - Z5b が足す L0 の試験(`check.sh`)
      - `crates/koke-timing/tests/vblank_clock.rs`
        - `a_render_carries_a_target_and_nothing_else_does`: 保留のフリップ、pause、`Hold` の間は `None`。
        - `the_first_frame_targets_one_refresh_after_now`: `Shown` の前は `now + r`。
        - `a_frame_after_a_vblank_targets_the_next_vblank`: `Shown(a)` と `FrameDone` の後の描画は `a + r`。
        - `damage_while_idle_targets_the_first_vblank_after_now`: a から 2.5 refresh 後のダメージは `a + 3r`。
        - `a_target_is_never_now_or_the_last_vblank`: `now` がちょうど見込みの vblank なら次のもの。`now` 以後の `Shown` でも `a + r` 以後。
        - `a_late_vblank_moves_the_phase`: 取りこぼして `a + 2r` に見えたら、次は `a + 3r`。
        - `targets_never_go_back`: 見込みより早い `Shown`(揺れ)でも、前の目標を下回らない。
        - `a_resume_forgets_the_phase`: pause と resume の後は、次の `Shown` まで `now + r`。
        - `a_zero_refresh_targets_a_millisecond_ahead`。
        - `a_retry_targets_the_vblank_after_it`: 失敗の後の再試行の描画も、規則どおりの目標を持つ。
        - `shown_is_a_poll`: `Shown` の決定は、目標の値を除いて `Poll` と同じ(`Shown` は描くきっかけにも、答えるきっかけにもならない)。
        - 今の proptest の `World` に `Shown` の操作と不変条件を足す: `now < t`、目標は減らない、`t ≤ max(前の目標, max(now, 最後の Shown) + r)`。
      - `crates/koke-timing/tests/host_frame_clock.rs`
        - `a_host_frame_targets_the_hosts_next_refresh`: `Shown { at, refresh: Some(r) }` の後。
        - `without_the_hosts_presentation_a_frame_targets_a_60hz_refresh_ahead`。
        - `a_zero_host_refresh_counts_as_unknown`。
        - `a_configure_render_has_a_target`: frame callback を待っている間の configure の描画も目標を持つ。
        - `the_hosts_presentation_does_not_pace`: `Shown` の決定は、目標の値を除いて `Poll` と同じ(描くことも、クライアントに答えることも、frame done を待つ印を消すこともしない)。
        - `host_targets_never_go_back`: ホストの refresh が替わっても(1/60 秒の仮から、ホストが教えた値へ)目標は減らない。
      - `crates/koke-timing/tests/fallback.rs`
        - `the_fallback_never_targets`: tick を含むどの事象でも `render` は `None`(`other_events()` と proptest に `Shown` を足す)。
        - `shown_is_a_poll_to_the_fallback`。
      - `crates/koke-timing/tests/sim_clock.rs`(新)
        - `the_first_advance_jumps`。
        - `an_advance_within_the_cap_steps_and_one_past_it_jumps`: ちょうど 250 ms は `Step`、250 ms + 1 ns は `Jump`。
        - `an_advance_to_the_past_or_present_stays`: S は変わらない。
        - `a_wake_makes_the_next_forward_advance_jump`: `interrupt()` の後は 1 ms でも `Jump`。
        - `a_wake_survives_advances_that_stay`: `interrupt()` の後の `Stay` は知らせを消さない。
        - `the_cap_is_sixty_grid_steps`: `MAX_SIM_ADVANCE · 240` がちょうど 60(格子との関係を固定する)。
        - `an_advance_at_the_end_of_time_neither_panics_nor_wraps`。
        - proptest `sim_time_only_moves_forward`: advance と interrupt の任意の列で、S は減らない、`Step` と `Jump` の後は S = to、`Step` は最初の advance でなく、知らせがなく、隔たりが上限以下のときだけ、`Stay` は `to ≤ S` のときだけ。
    - 結線の試験は L3 に 1 本(`KC/app/tty/gpu_tests.rs` の `deliver_vblank` の時刻で、次のフレームの目標がその vblank + refresh になる)。

## 検討した代替案

- **描き始めの `now` で sample する**(今の debug scene): 予測のスケジューラが描き始めを替えると、アニメーションの時刻も替わる。事象の読みの揺れがそのまま動きの揺れになる。
- **目標を fx が vblank の時刻から求める**(時計の外): いつ見えるかを知るのは時計で、M5a で 2 か所を同時に替えることになる(調査 A risks 7)。
- **`render: bool` の横に `target: Option<MonoTime>` を足す**: 目標のない描画と、描かない目標を型で防げない。
- **`FrameDone` に見えた時刻を持たせる**: ネストの frame done と presentation は別々に来て、presentation のない frame done もある。起床で捨てたフリップには時刻がない。
- **フレームの時計ごとに clamp する**(各時計が隔たりを知らせる): 1 枚だけ DPMS で消えていた出力が点くと、他の出力で続いているアニメーションまで終わりに飛ぶ。
- **上限で切って早回しで追いつく**(時間を伸び縮みさせる): 長い隔たりの後、何フレームもスローモーションで動く。裁定は終わりの状態に飛ばす。
- **wobbly をフレームの dt で積分する**: 結果がフレームの速さと呼び方に依り、出力ごとに違う(設計書 §6.3)。
- **代わりのタイマの tick で sim clock を進める**: tick は隠れた surface が待つ間しか来ないので、進みを保証しない。描くフレームのない間の隔たりは、次のフレームの飛ばしで足りる。
- **CLOCK_BOOTTIME を時刻の基にする**: vblank の時刻とクライアントに告げる presentation の時計(`MonotonicClock::ID`、`KC/app/clock.rs:18`)は CLOCK_MONOTONIC で、換算が要る。眠りは今の `WakeDetector` で分かる。
- **ScreenCast の `disable-animations` を入力にする**: xdp-gnome 50 は送らない(m3-plan 1.3)。
- **koke-anim を M3 で作り、clamp をそこに置く**: crate は使うマイルストーンで作る(ADR-007 決定 1)。M3 に読み手はない。koke-anim は koke-timing を見ない(ADR-007 決定 5 の表)ので、飛ばすかの判断は fx が `SimClock` から受けて koke-anim に伝える。

## 結果

- 良い点
  - M5a は描き始めを替えても、koke-anim と fx に触れない。目標と presentation の時刻は同じ定義なので、見込みの誤差を数えられる(M5a の計画の材料)。
  - 全出力に 1 つの sim clock で、出力の数と速さに依らず同じシミュレーションになる。ManualClock と headless で、アニメーションを時刻どおりに試せる。
  - 眠り、VT、DPMS、止まりの後に、wobbly が何万 step も回らない(1 時間の隔たりは 864,000 step にあたる)。
- 悪い点・影響
  - Z5b は `ClockActions` の形を変えるので、`ClockActions` を丸ごと比べる L0 の試験(`crates/koke-timing/tests/` の約 1,970 行。`NOTHING` と `render()` などの助け)と、`render` を真偽で見る `KC/backend/nested/driver.rs` の単体の試験(24 か所)の期待値を直す。
  - 最初の `Shown` の前と、起床の後の最初のフレームは、目標が最大 1 refresh ずれる。
  - S はいちばん先の目標まで進むので、速い出力では drag と retarget が、最大で遅い出力の 1 refresh 遅れて見える(DP-2 の 144 Hz と DP-4 の 60 Hz では最大約 17 ms。遅い出力が何かを描いている間だけ)。M4 の wobbly の drag で測り、目立てば M4 の計画で扱う。
  - 250 ms を越える止まり(ブロックする色の commit、DPMS の切り)の間のアニメーションは、止まりの後に途中を飛ばして終わる。
  - M3 には目標の読み手がないので、M4 まで L0 と L3 の 1 本だけが守る。
  - ADR-013 の追記 M2 の 3(presentation は時計に入れない)と ADR-019 決定 9(`ClockActions` と `ClockEvent` の形)を、Z5b のときに追記で改める。
- この ADR の範囲外
  - いつ描き、いつ callback に答えるか(ADR-019 決定 9、10)、presentation-time と fifo / commit-timing(ADR-019 決定 13、14)、キャプチャの期限と窓のキャプチャの描き方(ADR-010)、ロストからの復帰の順(ADR-021)、予測の中身と VRR(M5a の計画)。

## 追記: M3 の R2(2026-10-10)

決定 3 の headless(M3 の R2)を入れた(ADR-013 の追記 M3 の R2)。決定は変えない。

1. headless の出力は `VblankClock` をそのまま使う。合成の vblank は始めの時刻から refresh の格子に置き(`backend::headless::SyntheticVblanks`)、フリップは待っていた vblank の格子の時刻を見えた時刻にする(ループが遅れて見ても、GPU が終えていれば格子の時刻)。GPU が終えていないフレームは、その vblank を逃して次を待つ。
2. 見えた時刻は、今は presentation feedback(`Shown::synthetic_vblank`)と stats の `t_frame_done` にだけ渡す。時計への `ClockEvent::Shown` は Z5b で、TTY とネストと一緒に足す(決定 3 の「headless: 合成した vblank の時刻で渡す」)。2026-10-10 の統合で足した(追記 M3 の Z5b の 3)。
## 追記: M3 の Z5b(2026-10-10)

M3 の波 3 の Z5b で、決定 2、3、5、10 の koke-timing と app の分を実装した(ブランチの基は 979cf22)。決定は変えない。ステータスも変えない(決定 1–5、9、10 は M3 の完了で、実装と照らして確定する)。

1. **koke-timing**: `ClockActions::render: Option<MonoTime>`、`ClockEvent::Shown { at, refresh }`、`VblankClock` と `HostFrameClock` が共有する crate の中の型 `target::Targets`(最後に見えた時刻と最後の目標を持ち、`next(now, refresh)` が目標を出す。`Resume` で `forget_phase`)、`SimClock`、`SimAdvance`、`MAX_SIM_ADVANCE`(`sim.rs`)。依存は増えない。
2. **決定 2、3 の細部で決めたこと**
   - 時刻の終わりで足せないときは `t = now`、それでも前の目標を下回らない(`a_target_at_the_end_of_time_is_now`)。
   - `HostFrameClock` の r は、最後の `Shown` が告げたもの。refresh を告げない(0 も)`Shown` の後は、前に告げた値を使わず 1/60 秒(16,666,667 ns)に戻る(`a_presentation_without_a_refresh_forgets_the_one_told_before`。決定 3 の「a と r は最後の Shown のもの」をそのまま読んだ)。
   - `VblankClock` は `Shown` の refresh を見ない(mode の refresh を使う)。
   - `SimClock::now()` は最初の advance の前は `None`。最初の advance の前の `interrupt()` は、最初の `Jump` が使い切る(`a_wake_before_the_first_advance_is_a_jump_as_the_first_is`)。
3. **app**
   - TTY(`app::tty` の `on_vblank`): 提示部が認めたフリップごとに、`flip_time` の時刻で `Shown { at, refresh: None }` を `FrameDone` の直前に渡し、両方の決定を順に `apply` する(`Shown` の決定がフリップの遅れの警告を運ぶことがあるため)。起床で捨てたフリップは `Shown` を渡さない(`app::tty::wake` は変えていない)。head の `render_wanted: bool` は `render_target: Option<MonoTime>` になった。
   - ネスト: `NestedOutputDriver::on_host_presented(at, refresh, now)`(0 の refresh は `None`)を `app::nested` の `host_presented` が feedback の後に呼び、決定を `apply` する。`NestedApp::render_wanted` も `render_target` になった。
   - 目標を読む所は足していない(debug scene、frame callback の `done`、commit-timing は今のまま)。`SimClock` は作るだけ(結ぶのは M4 の fx)。
   - headless(R2): この波の基(979cf22)に R2 はなかった。統合(2026-10-10)で、`app::headless` の `flipped` が合成の vblank の格子の時刻で `Shown { at, refresh: None }` を `FrameDone` の直前に渡し、両方の決定を順に `apply` するようにした(TTY と同じ)。head の `render_wanted` は `render_target` になった。時計の側の変更はない。L3 の `app::headless::gpu_tests::the_frame_after_a_vblank_targets_the_next_vblank_of_the_grid`(残ったダメージを描くフレームの目標が格子の上。直す前はループの見た時刻 + refresh で赤)。
4. **試験**: 決定 10 の L0 の試験をすべて足した(名前のとおり。proptest の `World` は vblank の時刻を 0–20 ms 早めた `Shown` と、`Shown` のないフリップ(捨てた分)を混ぜ、`now < t`、目標が減らないこと、上限を確かめる)。足したもの: `a_target_at_the_end_of_time_is_now`(vblank とホスト)、`a_presentation_without_a_refresh_forgets_the_one_told_before`、`a_wake_before_the_first_advance_is_a_jump_as_the_first_is`、driver の単体の `a_host_presentation_moves_the_targets_and_does_not_pace`。L3 は `app::tty::gpu_tests::the_frame_after_a_vblank_targets_the_next_vblank`(vblank の時刻 + mode の refresh が、残ったダメージを描くフレームの目標)。既存の L0 の試験の期待値は、`render()` を `render(目標)` に直した(どれも `Shown` のない `now + refresh`)。
5. ADR-013 の追記 M2 の 3 と ADR-019 決定 9 を、それぞれの追記で改めた。

## 追記: M4 の N2(2026-10-10。koke-anim の格子と wobbly)

M4 の波 1 で、決定 6 と 7 の koke-anim の分を実装した(`crates/koke-anim/src/wobbly.rs`。ブランチ `m3` の d16e787 の上)。決定は変えない。ステータスも変えない(決定 6–8 は M4 の完了で確定する)。fx の分(決定 6 の ghost、決定 8 の変化の時刻を SimClock に結ぶこと)は N3 と N4。

1. **格子の点の時刻と「until がちょうど点なら」**(決定 7): 点の時刻は決定どおり `⌈k · 25,000,000 / 6⌉` ns だが、そう丸めた時刻は 3 の倍数でない k では正確な点(k/240 秒)より少し後なので、`⌈until_ns · 6 / 25,000,000⌉` で上の点を取ると、点の時刻を読み戻したときに次の点になる。koke-anim は「時刻(ns に切り上げたもの)が until 以後の最初の点」を取る(`⌊until_ns · 6 / 25e6⌋` の点の時刻が until より前なら次の点)。点の時刻はどれもその点に戻る。`floor` と補いの割合は決定どおりの整数(u128)。
2. **上限と飛ばし**: 1 回の上限は 61 step(`Wobbly::MAX_STEPS_PER_CALL`)。62 step 以上の求めは `jump` と同じ(状態を矩形の上の静止にし、持つ状態をその 1 つにする。それより前の時刻の sample も終わりの状態)。掴んでいれば掴みは続く(決定 6)。
3. **持つ状態**: 最新の 62 状態(250 ms の 60 step と、S 以後の点の 1 つと、その前の 1 つ)。`sample(t)` は持つ状態の線形の補いで、最も古いものより前は最も古いもの、最新の点より後は最新(決定 7 のとおり、S より後は求めない)。
4. **変化の時刻**(決定 8 の koke-anim の側): `grab`、`drag_to`、`release`、`resize` は時刻を受け、先に `step(now)` してから効く。持っている状態は書き換えず、変化はその後の step から見える(変化の前の目標の sample は前の状態のまま。L0 の `a_change_does_not_rewrite_the_states_before_it`)。錨は矩形の上の場所に置かれるので、ドラッグの見え方は最大 1/240 秒遅れる。
5. **`MAX_SIM_ADVANCE`**: N2 の計測(ADR-027 の追記 M4 の N1 と N2 の 1。静止までの最長 1658 ms)は 250 ms を詰める理由にならないので、変えない。

## 追記: M4 の N3(2026-10-10。fx の時刻)

M4 の波 2 の N3 で、決定 2、4、5、6、8 の fx の分を実装した(ブランチ `m3` の 7d702ec の上。ADR-027 の追記 M4 の N3)。決定は変えない。

1. **sim clock の持ち主**: `SimClock` は `KC/fx` の `Fx` が 1 つ持つ。進めるのは、出力のフレーム(`Fx::begin_frame(output, target)`。`State::scene_at(output, target)` の始め)と、変化(`show`、`hide`、wobbly の `grab`、`drag_to`、`release`。変化の `now` まで進め、その後の S で効く。決定 8)だけ。窓のキャプチャのオフスクリーンは窓の素の層(効果なし)を描くので、sample せず、進めない。
2. **目標**(決定 2): TTY、headless、ネストは、描画を決めた時計の決定の目標(`render_target`)をシーンに渡す。目標のない描画(TTY の色の切り替えのフレーム、head の最初のフレーム)は `now`。
3. **飛ばし**(決定 6): `Jump` では遷移を全部捨て(終わりの状態)、wobbly は `jump`(掴んでいなければ捨てる)。`Step` では、終わった遷移を終わりから `MAX_SIM_ADVANCE` の間残す: S より前の目標で sample する出力が、遷移の値を出力の順に依らずに見るため(決定 4)。窓の遷移は変化ごとの区切り(効いた S と、そこからの動き: アニメーションか即時)の列で、retarget と即時の変化は前の区切りを置き換えずに積む。sample と `vanishing` は目標以前で最新の区切りを見る(決定 8 の「S より前の目標の sample は前の状態を見る」。即時に隠した窓も、S より前の目標では前の区切りのとおり描く)。区切りは、次の区切りの S(最後の区切りはその終わり。即時ならその S)から `MAX_SIM_ADVANCE` の間残す(CP-M4-2 の K2-1。L0 の `retarget_keeps_the_old_look_before_its_effective_time`、`at_once_keeps_the_old_look_before_its_effective_time`)。前に遷移のない即時の変化は区切りを持たない(S より前の目標でも新しい状態を見る)。後の変化に置き換えられた即時の隠しの区切りは見えない(α 0。最新の即時の隠しは恒等のまま: fx の知らない見せ)。`vanishing` は最新の区切りが隠しのときだけ真になりうる(fx の知らない WM の隠し、たとえば群の切り替えでは、前の区切りが見せでも描かない)。
4. **起床**(決定 5): TTY の `look_for_wake` が起床を見たら `State::animations_woke`(`SimClock::interrupt`)。ネストと headless は起床を見ない(今のまま)。

## 追記: M4 の N4(2026-10-11。ghost の放し)

M4 の波 3 の N4 で、決定 6 の「ghost は完了とし、全出力で次のフレームが見えたら放す」(設計書 §6.2)を、m4-plan 3 の 37(PR-07)のとおり、絵(GPU の画像)の放しと画面の消しの 2 つに分けて実装した(`KC/fx/ghost.rs`、`KC/app/windows/closing.rs`。ブランチ `m3` の 779cace の上の作業木。判断は judgment-log の J-983 から)。決定 6 のこの文を、次の 1 と 2 に読み替える(決定のほかの部分は変えない。ステータスも変えない)。

1. **絵は ghost の終わりで放す**: fx が持つのは絵のハンドル(レンダラのスナップショット `vk_smithay::renderer::snapshots::Snapshot`。GPU の物を持たない)だけで、ghost が終わると落とす。終わりは、(a) sim clock が遷移の終わりに届いたとき、(b) 飛ばし(決定 5、6)、(c) その場で: lock の始まり(lock の下で写しのパスを走らせない。m4-plan 4.8)とデバイスの作り直しの始まり(スナップショットは古いレンダラの物。m4-plan 4.7)。
   - (a) では、窓の遷移(ADR-006 の追記 M4 の N3 の 3)のように終わりから `MAX_SIM_ADVANCE` の間残すことはしない。sim はフレームと変化でしか進まないので、残すと静かなデスクトップでは次のフレームまで絵(と 4K なら 63 MiB の画像)を持ち続ける。終わりの見た目は隠れた形(透明)なので、sim より前の目標で sample する出力は、終わりの直前の 1 フレームで ghost を描かないだけ(そのフレームが前の足跡を消す)。
   - GPU がまだ読む画像を使い回さないのは、レンダラの世代のプール(ADR-005 の追記 M4): ハンドルが全部消えた後の表の掃除で返しに入り、最後の使用(`Image::last_use`)の完了の後に空きになる。fx は GPU の完了を見ない。
2. **画面の消しは出力ごと**: ghost を描いた出力は、その出力の最後のフレームでの足跡(描いた矩形)を持つ。ghost が終わると足跡は「消し残り」になり、その出力の次のフレームの始め(`Fx::begin_frame`)で消える(そのフレームの要素から ghost が消え、Smithay のダメージのトラッカーが前の矩形を描き直す)。`Fx::needs_frame(output)` は消し残りがある間も真で、その出力に次のフレームを求める(決定 7 の駆動)。「全出力で次のフレームが見えたら」は待たない:
   - DPMS で消えた出力と去った出力(`State::set_output_lit(false)`、`remove_output` → `Fx::output_cleared`)は、足跡、消し残り、動きの印を捨てる。点いた最初のフレームは全面を描き直すので、その矩形を別に覚えない。
   - VT の往復、作り直し、モードの変化(ADR-011 決定 5 の全面の無効化)は、その出力の次のフレームが全面を描き、始めで消し残りも消えるので、扱いを足さない(VT を離れている間は描かないが、求めは時計が止まっているので何もしない)。
   - 提示に失敗しても、次のフレームの始めで消し残りは消えるので、永久には待たない。
   - どの出力も点いていない(全部が DPMS で消えた)間に閉じた窓は ghost を作らない(即時に閉じる)。描く出力がなく、写しを記録する submit もないので、種がクライアントのバッファを点くまで持ち続けるため。
3. 試験: L0 の `KC/fx/ghost/tests.rs`(終わりを過ぎた最初のフレームで絵を放す、終わった ghost を描いた出力は消すフレームを 1 つ求める、消えた出力は待たない、飛ばしで全部終わる)、L2(GPU)の `KC/app/headless/gpu_tests/ghosts.rs`(終わりの後に台帳 `gpu.image.snapshot` が 0、lock と作り直しで終わる、飾った窓の ghost は surface の置き場、全部の出力が消えた間は ghost なし)。
4. 注(2026-11-25、M8 の普段使い。judgment-log 139 章。**決定と 1–3 は変えない**): kokeWM が飾る窓のゴーストの絵は、閉じる commit の写し(デコレーションの箱まで広げた種)と窓の出力の最新のフレームのデコレーションの部品から組み立てた層(ADR-003 の追記 M4 の N4 の 12)になった。fx が持つのは今のとおり絵のハンドル 1 つで、1 の終わり(a)–(c)で落とす。組み立ての元の写しは ghost が持たず、組み立てる submit が済めばプールへ返る。絵のデコレーションのガラスは置き(データ)で、GPU の物を持たない。ゴーストが続く間、そのガラスのぼかしは閉じた窓のものとして出力が持ち、ゴーストの後の回の窓の見直しで忘れ、出力の次のフレームで放す(2 の足跡と同じく出力ごと)。3 の試験の「飾った窓の ghost は surface の置き場」は残り、その ghost はデコレーションも持つ(headless の `a_decorated_windows_ghost_is_where_its_surfaces_were`。絵は `gpu.image.layer`)。像の放しは GPU の L3 `app::windows::closing::gpu_tests::a_decorated_ghosts_images_are_let_go_at_its_end_on_the_gpu`。

## 追記: M5a の波 0(2026-10-14。決定 9 の実装の形の草案)

M5a の波 0 の作業者 ADR が、m5a-plan 第 1 版の 3 の 17–20、4.2、4.7、4.13 と、ブランチ `m3` の bdf5e81 のコードに基づいて書いた草案の追記。決定 9 の「変えるもの」を実装の形にし、決定 10 の「commit-timing は今のまま」を改める。ほかの決定は変えない。M5a の完了(T1–T3、V4 と S9-2)で実装と照らして確定し、余裕と窓の値は T1 の再生と M4 の後の実機の stats(S9a の基準線)で決めてこの追記で改める。面とスキャンアウトと VRR の状態は ADR-028(草案)。判断は `docs/design/judgment-log.md` の 25.1(J-1330–J-1350)。

1. **置き場と時計の決定**(J-1343)
   - koke-timing: 純粋な型 `RenderEstimate`(出力ごと・費用の類ごとの窓)、`StartPlan::decide(target, now, refresh, estimate, facts) -> Start::At(t) | Start::Now(理由)`、計画の世代、VRR の目標の求め方(本追記の 8)。koke-timing は面も VRR の方針も知らず、`VrrRange`、「VRR が確か」、費用の類だけを入力に取る(m5a-plan 4.1)。
   - 時計の決定は変えない: `VblankClock` はいつも通り `ClockActions::render: Some(目標)` を返す。app はその目標で `StartPlan` を求め、`At(t)` なら描き始めを t まで遅らせ(出力ごとの `DeadlineTimer`。`KC/app/deadline.rs`)、t に同じ目標で描く。`now < t < 目標` なので決定 2 の `now < 目標` は描き始めでも成り立ち、目標は変わらない。待ちの間に時計が新しい決定を出せば、決定 2 の規則どおり最後の決定の目標を使う。
   - 理由: 費用の類(合成、カーソルだけ、スキャンアウト)はフレームの中身で決まり、app にしか分からない。時計に推定を渡すと `render` の意味(今描け)が変わり、決定 9 の「変えてはならないもの」に触れる。
   - `ClockEvent::Shown { at, refresh }` の形は変えない(フレームの ID は app の presentation に置く。ADR-028 決定 2)。
2. **費用の類と sample**: `FrameSample { class: Composite | CursorOnly | Scanout, cpu: Duration, gpu: GpuSample, kinds: PathKinds }`。`GpuSample` は `NoWork`(ADR-028 決定 2 の `gpu_work: None`)、`Measured { … }`(3)、`Pending`、`Unknown`。`Pending` と `Unknown` は窓に入れず(0 にしない)、`NoWork` を `Unknown` にしない。`kinds` は M4 の G7 の道の種類で、bdf5e81 では `app::effects` が submit ごとに使った効果と種類を数えている(`Effects::used` と予算の見張りの `PassEffects`。`KC/app/effects.rs`)ので、そこから取る。
3. **測れる区間**(m5a-plan 4.7 の「GPU の submit → 完了(queue の待ちを含む)」の改め。J-1342)
   - bdf5e81 の GPU の時刻は、submit の中の印の間の長さだけ(`koke_gpu::Section` の `start` と `end` は submit の最初の印からの長さ。`crates/koke-render/src/pass_times.rs` の `PassTimes`)で、CPU の時計に結んだ submit の時刻と完了の時刻はない(calibrated timestamps を使っていない)。stats の行は `t_render`、`t_commit`、`t_frame_done`、パスの長さ(`gpu_upload`、`gpu_scene`、`gpu_backdrop`、`gpu_encode`、`gpu_capture`)を持ち、M4 の Snapshot、Layer、MipGen、Post を書かない(`KC/app/stats.rs:165-181`)。`tty_report` の `GpuPasses` は capture も読まない(`crates/kokewm/tests/e2e/stats_log.rs:74-87`)。
   - そこで T1 の初めの区間は `費用 = (描き始め → commit の CPU の時間) + PassTimes::total()`(GPU が働いた時間。queue の待ちを含まない)にする。TTY は IN_FENCE で、CPU は GPU を待たずに commit する(CPU の区間の中で GPU を待った分は 0)。GPU は submit の時から走るので、submit から commit までの重なりを 2 回数える(大きめに外れる)一方、queue の待ち(ほかの submit の後ろ)を数えない(小さめに外れる)。後者は `AfterMiss` と `Untrusted` と余裕が受ける。
   - queue の待ちを測る道は T1 で決める: (a) VK_KHR_calibrated_timestamps(ANV は持つと読む。推論。T1 の始めに装置で確かめる)で submit の最初の印を CLOCK_MONOTONIC に結ぶ、(b) CPU が完了を見た時刻(フリップの `gpu_done` と同じ解像度)。(a) が取れれば `Measured { submit_to_done, waited_in_cpu }` に広げる。
   - T1 で stats の行に `gpu_snapshot`、`gpu_layer`、`gpu_mip_gen`、`gpu_post` を足し、`tty_report` の `GpuPasses` に capture とそれらを足す(T3)。今の stats の GPU の合計は、効果のフレームで小さめに出る。
4. **窓と切り**: 出力ごと・類ごとに直近 60 フレーム、30 フレーム未満は冷たい。切るのは、モードの変更、作り直し、確かな VRR の変化、250 ms を越えて描かなかった間。各フレームの推定は、そのフレームの描き始めの時点で GPU の時刻が手に入っていたフレームだけを使う(GPU の時刻はフリップで読む。`KC/app/frame_times.rs` の頭書き)。
5. **即時の理由**(`Start::Now`): `Cold`(窓が 30 未満)、`NoHeadroom`(推定 ≥ refresh − 0.5 ms)、`NewPathKind`(窓にない重い道の種類: Snapshot、Layer、MipGen、Post)、`AfterMiss`(直前のフレームを取りこぼした。1 フレームだけ)、`Untrusted`(直近 4 フレームが続けて `Pending` か `Unknown`)、`Vrr`(確かな VRR の出力はダメージが来たらすぐ描く)、`Disabled`(`[scheduler] predictive = false` か `kokectl debug scheduler predictive off`)。`At(t)` は `now < t < 目標`。
6. **目標の選びと過負荷**: 目標は「`now + 推定` より後の、固定の格子(最後に見えた時刻 + k × refresh)のいちばん近い点」で、前の目標より減らさず、`目標 − now ≤ MAX_SIM_ADVANCE`。決定 2 の上限「`max(now, 最後に見えた時刻) + refresh` を越えない」は、推定が refresh を越える出力でこの k の分だけ広げる(決定 9 のとおり)。k ≥ 2 のとき保留のフリップは 1 つまで。`MAX_SIM_ADVANCE` に収まらないときは過負荷: 即時に描き、目標を `now + MAX_SIM_ADVANCE` の手前の格子の点にし、`Overload` を `debug frames` と stats に出す。
7. **計画し直し**: 待っている計画は `(出力, 世代)` を持つ。世代はモード、確かな VRR、pause / resume、作り直し、出力の構成で進む。効果の始まり(fx の `needs_frame` の始まり)、新しい重い道の種類、キャプチャの始まりは前倒し(今すぐ描く)。世代の変化は取り消して、次の `Shown` か今の事実で計画し直す。タイマが遅れて鳴った(始まりを過ぎた)ら、そのまま描き `LateTimer` を数える。複数の出力の期限が同じ時刻なら、目標の早い出力から描く。
8. **VRR の時計**(ADR-028 決定 15): 確かな VRR(`applied_vrr`)の出力だけが VRR の時計を使う。目標 = max(now + 推定, 最後に見えた時刻 + 最も短い間)、決定 2 の上限の refresh は範囲の最も長い間と読む。固定の格子の vblank の予測を使わない(`always` の机の上でも)。描き始めはダメージが来たらすぐ(予測で遅らせない)。`desired_vrr` が真でも `applied_vrr` が偽の間は固定の時計のまま。確かな状態が変わったら推定の窓と時計の履歴を切る。
9. **commit-timing の「次のフリップ」**: 今の `now + refresh`(`KC/app/frame_callbacks.rs:581`。決定 9 と 10 が引いた `:462` は M3 と M4 で動いた)を、その出力の時計の目標(VRR では 8 の目標)に替える。決定 10 の「目標を読む所は足さない: … commit-timing は今のまま」をこの点で改める。frame callback はフリップのときに答えたまま(`send_client_frames`)。削る順の先頭(m5a-plan 2.3)は「VRR の下での commit-timing の目標の尊重」で、次のフリップの読み替えは残す。
10. **取りこぼしの基準と遅れの分布**: 固定の rate では今のまま(期待の vblank)。VRR では描き始めに時計が置いた目標を基準にし、目標 + 最も短い間より後に見えたら取りこぼし。原因の分け方(late-commit、kokeWM の CPU、GPU、分けられない)は同じ。分け方とは別に、目標 → 見え、commit → 見え、入力 → 見えの p50 / p95 / p99 を残す。`tty_report` は自分の窓(`crates/kokewm/tests/e2e/tty_report/misses.rs` の `WINDOW = 60`、`MARGIN_NS = 1 ms`)をやめ、stats に書いた本番の推定と目標と描き始めの理由を読む(T3)。
11. **変えないもの**(決定 9 のとおり): `render: Option<MonoTime>` の意味、`now < t`、目標が減らない、`MAX_SIM_ADVANCE`(250 ms)、決定 4–8、koke-anim と fx が目標と `SimClock` だけを読むこと。M4 の fx と wobbly に触れない。
12. **Z14 の stats の再生の下調べ**(m5a-plan 4.7 の「余裕と費用の類の決め方」、6.3 の「再生」。記録は git の外の `target/m5a/wave0/z14/`。GPU は回していない。J-1344)
    - 使える stats は M3-0 の Z14 の headless の基準線の 3 回(DP-2 の 4K144、スケール 1.5、50 秒、`target/m3-0/close/z14/baseline{1,2,3}/stats.log`。7196、7202、7179 行、各約 2 MB)だけ。S7a と S8 は回っておらず、実機の GPU のパスの時刻つきの stats はない(M2 の `target/tty-runs/` の stats は GPU の欄がない)。60 Hz の出力の stats もない。
    - 再生の規則: 期待のフリップは `tty_report` と同じ(前のフレームが `work_at_done=1`、modeset でない)。各フレームの推定は、その `t_render` の時点でフリップ済み(`t_frame_done ≤ t_render`)の直近 60 フレームの費用(3 の初めの区間)の最大。始まり = 期待の vblank −(推定 + 余裕)。始まりが実際の `t_render` より後のフレームだけを「遅らせた」とし、自分の費用が推定 + 余裕を越えたら「予測なら取りこぼした」。即時の理由は 5 の `Cold`、`NoHeadroom`、`AfterMiss` と、始まりが実際より早い `NotLater`。
    - 結果(3 回): 費用の p50 3.57–3.62 ms、p99 4.73–4.96 ms、最大 6.29–10.75 ms(CPU の描き始め → commit が p50 約 2.0 ms で、session のビルドの CPU)。推定の p50 は 4.63–4.70 ms。どの回もフリップの直前のフレームの GPU の時刻は描き始めの前に手に入っていた(`Pending` は 0)。余裕 0.5 ms では取りこぼしの率が予測なしの 0.111 / 0.056 / 0.362 % から 0.139 / 0.125 / 0.418 % に増え(+0.03–0.07 %)、1 ms では 0.097 / 0.042 / 0.349 %(増えない)、1.5 ms と 2 ms では変わらない。描き始めを遅らせられたのは、余裕 1 ms で期待のフリップの 69–80 %、遅らせた幅の p50 は 0.25–0.29 ms、p99 1.32–1.36 ms(144 Hz の DP-2 では得が小さい。m5a-plan 1.3 の推論の 1–2 ms より小さい)。余裕 1.5 ms 以上ではほとんど遅らせない(`NotLater` が 87–94 %)。
    - 読み: 144 Hz の DP-2 の得は小さく、m5a-plan 2.1 の 8 の (i) の「DP-2 で予測なしより長くない」と (iii) の率の条件が主の関門になる。初めの余裕の候補は 1 ms(推論。主の較正は M4 の後の実機の stats と S9a の基準線。60 Hz の出力の得は再生では見られない)。
    - T1 の見本(`crates/koke-timing/tests/fixtures/`)の候補: baseline3 の初めの 1500 行(26 の取りこぼしのうち 23 を含む)を、再生に要る欄(`seq`、`t_render`、`t_commit`、`t_frame_done`、`vblank_seq`、`work_at_done`、`modeset`、`gpu_*`)に削り、時刻を最初の `t_render` からの差にしたもの(約 250 KiB。時刻と長さだけで、出力の名のほかに個人の情報はない)。見本の数(余裕ごとの「予測なら取りこぼした数」)は T1 の L0 の期待値として固定する。

## 追記: M5a の波 1 の T1 と T3(2026-10-15。推定、描き始めの計画、再生、取りこぼしの基準)

M5a の波 1 の作業者 T13 が、上の追記「M5a の波 0」の 1–6、10、12 を koke-timing と stats と e2e の `tty_report` に実装した(ブランチ `m3` の 99ef3bd の上の作業木。app の結線は T2)。決定は変えない。草案の追記の細部で決めたこと(判断は judgment-log 30.4 の J-1624–J-1649):

1. **koke-timing の形**: `RenderEstimate`(出力ごと。`push(FrameSample)`、`cut(Cut)`、`estimate(class, now) -> Result<Duration, NoEstimate>`、`covers(class, PathKinds)`、`last_cut()`)と `StartPlan`(出力ごと。`decide(clock_target, now, Grid, estimate, StartFacts) -> Planned { target, start: Start::At(t) | Start::Now(NowReason), overload, generation }`、`shown(at)`、`change(GenerationChange)`、`replan(&Planned, PlanEvent, now) -> Replan`)、`draw_order`。定数は `ESTIMATE_WINDOW` 60、`COLD_BELOW` 30、`UNTRUSTED_RUN` 4、`IDLE_CUT` 250 ms、`ESTIMATE_MARGIN` 1 ms、`HEADROOM` 0.5 ms。依存は増えない(koke-time だけ)。
2. **推定**(追記 2、4): 費用 = CPU + `submit_to_done` − `waited_in_cpu`。`NoWork` は CPU の時間で窓に入る。`Pending` と `Unknown` は窓に入らず、続けて 4 つで `Untrusted`(類によらず出力ごと。測れたフレームか `NoWork` で終わる)。推定は窓の最大 + 余裕。250 ms を越えて描かなかったら、次の `estimate` は `Cold`、次の `push` が窓を切る(`Cut::Idle`)。モード、作り直し、確かな VRR の変化の切りは app が `cut` を呼ぶ(T2)。`covers` は窓のフレームが使った重い道の和で、外の種類は `NewPathKind`。
3. **queue の待ちの道**(追記 3 の残り): T1 では足さない。`GpuSample::Measured { submit_to_done, waited_in_cpu }` の形だけを置き、`submit_to_done` は当面 `PassTimes::total()`(queue の待ちなし)。calibrated timestamps は装置での確かめ(GPU の作業)が要り、TTY は IN_FENCE で CPU の待ちが 0、取りこぼしは `AfterMiss` と余裕が受ける。S9a の基準線と S9-2 の A/B で queue の待ちが目立てば足す。
4. **即時の理由と目標**(追記 5、6): 理由の順は `Disabled`、`Vrr`、`Untrusted`、`Cold`、`AfterMiss`、`NewPathKind`、`NoHeadroom`、`NotLater`(新しい理由: 推定の許す始まりが `now` より後でない。窓の切りの後のダメージが遅いフレーム。Z14 の下調べの `NotLater`)。固定の格子の目標は、推定が refresh 未満なら**時計の目標のまま**で、refresh 以上のとき(k ≥ 2。フリップの直後に始めても次の vblank に間に合わない)だけ「`now + 推定` より後の格子の最初の点」にする。`MAX_SIM_ADVANCE` を越えれば過負荷で、目標は `now + MAX_SIM_ADVANCE` 以下の格子の最後の点、始まりは即時(`NoHeadroom`)。推定が refresh 未満でも `now + 推定` が時計の目標を越えるフレーム(ダメージが遅い)を次の格子の点に送ると、今なら間に合うフレームを 1 refresh 遅らせ(Z14 の再生で約 3 割)、2.1 の 8 の「DP-2 で off より長くない」と取りこぼしの率の門を割るので、今のまま即時に描く(`NotLater`)。`Disabled` は時計の目標(M5a の前と同じ)。目標は計画が前に出したものを下回らない。
5. **VRR の目標**(追記 8): `Grid::Variable { shown, shortest }` では目標 = max(now + 推定, 最後に見えた時刻 + 最も短い間)、推定がなければ max(now, 最後に見えた時刻) + 最も短い間。始まりはいつも即時(`Vrr`。予測を切っていれば `Disabled`)。`MAX_SIM_ADVANCE` で切って過負荷。最も長い間は koke-timing の入力にしない(使い手がない。V4 で要れば足す)。
6. **取りこぼしと `AfterMiss`**: `Grid::miss_after(target)` は固定で目標 + refresh / 2、VRR で目標 + 最も短い間。`StartPlan::shown(at)` がこれを越えたら次の 1 フレームだけ `AfterMiss`。世代の変化はこれと待ちを忘れる。
7. **計画し直し**(追記 7): `replan` は世代が古ければ `Cancel`、`Start::Now` の計画は `Draw`、タイマが始まりの前なら `Wait`、ちょうどなら `Draw`、過ぎていれば `DrawLate(遅れ)`(`LateTimer` を数えるのは T2)、効果の始まり、新しい重い道、キャプチャの始まりは `DrawEarly`。複数の出力は目標の早い順(`draw_order`。同じ目標は渡した順)。
8. **再生と余裕**(追記 12、m5a-plan 4.7 と 6.3): 見本は Z14 の baseline3 の初めの 1500 フレーム(`crates/koke-timing/tests/fixtures/z14-dp2-144.stats.log`。295 KiB)。期待のフリップごとに、その描き始めの時点でフリップ済みのフレームだけを `RenderEstimate` に入れ、時計の目標を期待の vblank として `StartPlan` で計画する。遅らせたフレームは、自分の費用が推定を越えるか、**予測なしでも取りこぼしたなら**取りこぼす(遅らせてフレームが早くなることはない。下調べの Python は後者を数えず、予測が取りこぼしを消すことがあった)。見本の数(期待のフリップ 1494、予測なしの取りこぼし 23): 余裕 0.5 ms は遅らせた 891、取りこぼし 26(新しく 3。0.2 %)、1 ms は 452 と 23(新しく 0)、1.5 ms は 45 と 23、2 ms は 4 と 23。「取りこぼしが予測なしの + 0.1 %(期待のフリップの数の)以下で最も小さい余裕」は **1 ms**(`ESTIMATE_MARGIN`)。L0 の `the_replay_of_z14_chooses_the_margin` がこの数と選びを固定する。S7a、S8、S9a の stats は `KOKE_TIMING_REPLAY=<stats>[:…]` で `#[ignore]` の `replay_stats_files` を手で回し、この追記に数を書く(まだ回していない: S7a と S8 の実機の stats はない)。
9. **stats と `tty_report`**(追記 3 と 10、T3): stats の行は M4 の後処理と層などのパスを、記録したときだけ `gpu_snapshot`、`gpu_layer`、`gpu_mip_gen`、`gpu_post` で書く。計画したフレームの行は `target`、`class`(`composite|cursor-only|scanout`)、`estimate`(なければ書かない)、`start_reason`(`planned` か即時の理由の kebab の名)、`start_offset`(計画の始まり − 決めた時刻)、`overload=1`、`refresh=fixed|variable` と `interval`(refresh か最も短い間)を書く(`app::stats::StartRecord`、`FrameLog::planned`。呼ぶのは T2)。`tty_report` は capture と M4 のパスを GPU の時刻に足し、計画したフレームの取りこぼしを**その計画の推定**で分ける(期限 = 期待の時刻 − 推定。推定のないフレームは今の窓 + 1 ms のまま。数を表の `by estimate` に)。VRR の計画のフレームは、期待の時刻を目標にし、目標 + 最も短い間より後に見えたら取りこぼし(vblank の差によらない)。表をもう 1 つ足した: head ごとの commit → 見えと、計画したフレームの目標 → 見え(負は目標より早い)の p50/p95/p99 と、描き始めの理由の内訳。`scripts/tty-run.sh` の要約は同じ規則で分ける(e2e の試験が両方を比べる)。

## 追記: M5a の波 3 の V4 と CP-M5a-1 の C3(2026-10-15。VRR の時計、commit-timing の次のフリップ、再生の忠実さ)

M5a の波 3 の作業者 V4 が、上の追記「M5a の波 0」の 8 と 9 を koke-timing と app に実装し、`docs/design/cp-m5a-1-review.md` の C3-1–C3-3(再生)を直した(ブランチ `m3` の 2a77d24 の上の作業木 `target/wt-m5a-wave3-V4`)。決定は変えない。細部で決めたこと(判断は judgment-log 34.3 の M5a の波 3 の V4、J-1948–J-1969):

1. **VRR の時計**(追記 8): `VblankClock::set_variable(Option<VariableRefresh { shortest, cursor_wait }>)` で app が確かな VRR(`A`)を渡す(事象でなく設定。`ClockEvent` の語彙は共有の時計のもので、VRR は vblank の時計だけの事実)。渡されている間は格子を使わず、目標 = max(now, 最後に見えた時刻) + 最も短い間(推定のない `StartPlan` の VRR の目標と同じ式。koke-timing の中の `target::when_ready` を両方が使う)。決定 2 の上限は最も長い間と読むので、最も短い間で出す目標は上限の中(proptest `vrr_pacing_invariants_hold` が `now < t`、減らない、`max(now, 最後に見えた時刻) + 間` 以下を、VRR の入りと抜けをまたいで確かめる)。切り替えは最後に見えた時刻も最後の目標も忘れない(目標は減らない)。`VblankClock::grid()` が時計の今の `Grid`(固定か可変、最後に見えた時刻)を返し、presentation と、T2 が結ぶ `StartPlan` はこれを読む。`next_target(now)` は決めずに覗く目標。推定の窓と計画の世代の切り(確かな VRR の変化)は T2 が結ぶ。
2. **カーソルだけの更新**(ADR-028 決定 17): 事象 `ClockEvent::CursorMoved` を足した(カーソルだけが動いた。`HostFrameClock` は `Damage` と同じ、`FallbackTimer` は poll)。`VblankClock` は `cursor_wait` がある間、それを描かずに待たせ、中身のフレームが queue されたらそれが運んだとし、最後に見えた時刻 + `cursor_wait`(見えた時刻がなければ動いた時刻から)に damage にする(期限は新しい `Shown` で後ろにずれる)。待つ間は `holds_cursor()` が真で、app はそれを面の方針の `cursor_throttled` に渡す(Smithay の `SKIP_CURSOR_ONLY_UPDATES`: カーソルだけが変わるフレームは空になり、`Unchanged` でも待ちは残る)。期限のフレームは旗を下ろす。`cursor_wait` が外れたら(VRR の抜け、中身が止まった)待っていたカーソルは damage になり、`set_variable` が真を返して app が決定をもう一度求める。pause は待ちを忘れる(resume が全面を描く)。L0 は `crates/koke-timing/tests/variable_refresh.rs`(表、10 秒のカーソルのシミュレーションで最も低い rate × 10 + 1 以下のフリップと最大の待ち、proptest)。
3. **commit-timing の次のフリップ**(追記 9): `State::send_frame_callbacks(id, now, pace)` の `pace` を `FramePace { refresh, next_flip }` にした(`Option<Duration>` からの変換は前のまま `next_flip: None` = `now + refresh`)。TTY は決定の目標(描かない決定なら `next_target(now)`)を渡し、時刻がそれ以前の commit timer の commit だけを放す(VRR では次のフレームが refresh より早く見えうる)。headless は合成の vblank が格子どおりなので `now + refresh`、ネストはホストの時計で `now` のまま。
4. **再生の忠実さ**(C3-1–C3-3。追記「M5a の波 1 の T1 と T3」の 8 を改める): どのフレームも、描き始めの時点で分かっていたことだけで計画する: 時計の目標は前のフリップの格子(モードの refresh)で描き始めの後の最初の vblank、refresh はモードの値(見本は 144 Hz の 1e9/144 ns。実機の stats は計画したフレームの行の `refresh=fixed interval=`、なければフリップの間隔の中央値で代え、どちらかを表に書く)。期待のフリップでないフレームも計画して `StartPlan::shown` に見せる(数えるのは期待のフリップだけ)。modeset のフレームの前に `cut(ModeChanged)` と `change(Mode)`。遅らせたフレームは、描き始め + 自分の費用で準備ができた後の最初の vblank(予測なしで見えた時刻より早くはしない)に見えたとし、期待の vblank + refresh / 2 より後なら取りこぼし(保たれた目標で遅れたフレームも数える。J-1626 の「予測なしで取りこぼしたなら取りこぼす」はこの規則に含まれる)。見本の数(EXPECTED)と余裕 1 ms の選びは変わらない(CP-M5a-1 の Python の写しの確かめのとおり)。

## 追記: M5a の波 3 の S2(2026-10-15。A/B の遅れの起点と headless の A/B。草案)

決定 9 の判定(m5a-plan 2.1 の 8)を測る側の形。T2 の前に読み手の側で決めた(judgment-log の波 3 の S2)。

1. **遅れの起点はクライアントの commit**: S9-2 の s9-sched と headless の A/B の commit → 見えは、stats の行の `t_client_commit=`(そのフレームが初めて見せるクライアントの commit のうち最も早いものの時刻)から `t_frame_done` まで。入力 → 見えは `t_input=`(同じく最も早い入力)から。kokeWM の `t_commit` からは測らない: 予測は kokeWM の commit を遅らせるので、そこから測ると得が見かけだけ増える。2 つの欄は T2 が書く(書かれるまで、判定はクライアントの commit がないとして落ちる)。
2. **判定の規則は 1 つ**: `tty_report::sched_ab`(e2e の crate)が s9-sched と `headless_scheduler_ab` の両方の判定をする。refresh が 10 ms より長い出力(60 Hz)は p50 が予測なしより 5 ms 以上短く、短い出力は長くない。p99 は 1 refresh まで長くてよい。kokeWM の取りこぼしの率は予測なし + max(0.1 %, 予測なしの区間の率の広がりの 2 倍)まで。各設定と出力で 10000 フリップに届かなければ判定がなく、その実行は落ちる。そのフリップの 90 % 以上のフレームがクライアントの commit の時刻を持たないときも同じ(標本の数。CP-M5a-3 の E4-2)。数えるのは期待のフリップ自身のフレームの commit の時刻で、期待でないフレーム(休みの後の最初のフレーム)の commit は、commit のない期待のフリップ(kokeWM 自身のダメージだけで描いたフレーム)の代わりにならない(CP-M5a-4 の G4-2。`flips::Flips::due` が期待のフリップのフレームの `seq`、`sched_ab::Half::covered_due`。`seq` は head の instance ごとなので instance ごとに照らす)。commit → 見えの分布は今までどおり commit の時刻を持つ全部のフレームで、`scheduler … predictive=` の行と `too few samples` の行が両方の数(標本の数と、それを持つ期待のフリップの数)を書く。
3. **headless の A/B**(`headless_scheduler::headless_scheduler_ab`、S9 の門の段 `check-gpu.sh --tier s9`): DP-2 の 4K144 の 1.5 と 1080p60 の headless の kokewm、出力ごとに callback の 1 ms 後に全画面の buffer を commit する試験のクライアント(commit ごとに wp_presentation の feedback)。warm-up 30 秒の後、予測を設定の読み直し(`[scheduler] predictive`。T2 の鍵で、読み直しで当たる)で 60 秒ずつ 4 回交互。stats の判定とクライアントの feedback の判定の両方が通り、切り替えが stats に見える(切の区間の計画は `start_reason=disabled`)ことが要る。CP-M5a-3 の E4 から: 切り替えは**区間ごと**に見る(各区間の最初の 2 秒の後の提出したフレーム。入の区間は `planned` が 1 つ以上で `disabled` がなく、切の区間は計画が 1 つ以上で全部 `disabled`、提出したフレームの 90 % 以上に計画がある)。クライアントの feedback は、最後の区間の後に commit をやめて feedback が揃うのを待ち(1 秒まで)、測る区間の commit の pending が 0、捨てられたものが 0.1 % 以下、見えたものがその設定のフリップの 90 % 以上であることを求める。

## 追記: M5a の波 4 の T2(2026-10-16。描き始めの結線、commit-timing の次のフリップ、A/B の欄)

M5a の波 4 の作業者 T2 が、上の追記「M5a の波 0」の 1、5–9 と「M5a の波 1 の T1 と T3」の計画を app に結び、「M5a の波 3 の S2」の 1 と 3 の書き手を足した(ブランチ `m3` の 2fd8106 の上の作業木 `target/wt-m5a-wave4-T2`)。決定は変えない。細部で決めたこと(判断は judgment-log の M5a の波 4 の T2、J-2076 から):

1. **置き場**: 新しい `app::render_starts::RenderStarts`(出力ごと。`RenderEstimate` と `StartPlan` を持つ)を TTY と headless が同じに使う。時計の決定は変えない(追記「M5a の波 0」の 1): バックエンドの `apply` が、時計が描画を求めるたびに `ask(時計の目標, now, 時計の grid(), 予測)` で計画し(同じ目標と切り替えの計画は保ち、`StartPlan::decide` を 2 度呼ばない)、返す計画の目標を frame callback の答えの `FramePace::next_flip` にする。ループの終わりの `render_due` が、始まりの来た出力を目標の早い順(`draw_order`)に描き、まだの出力の始まりに 1 つのタイマ(`DeadlineTimer`。いちばん早い始まり)を置く。タイマはまだ来ない始まりにだけ置く: 来たのに描けない始まり(`KmsOrder` が持つ提示、回復の間)は、それを持つもの(`run_kms_order`、回復)がループを起こす(T2 の見直し。過ぎた時刻のタイマはループを空回りさせる)。`render_due` の終わりのタイマは、来た始まりを探した時刻で置く(`arm_starts_after`): 探した後、ほかの出力を描く間に過ぎた始まりは、過ぎた時刻のタイマとして次の dispatch で描かれる(探したときにもう来ていて持たれた始まりは、上のとおり外したまま。CP-M5a-4 の G1-1)。描くフレームは計画の目標でシーンを取る。frame callback はフリップのまま(`send_client_frames`)。
2. **commit-timing の次のフリップ**(追記「M5a の波 0」の 9): 計画の目標。推定が refresh 未満なら時計の目標と同じで、refresh 以上なら格子の後の点(V4 の時計の目標より後。commit を早く放さない)。headless も計画の目標にした(V4 では `now + refresh`。J-1963 を改める)。
3. **推定の sample**: queue のときに類、描き始め(計画の始まりが来て `start` が渡した時刻 `FrameStart::started`。シーンを取る前で、シーンの準備もフレームの費用に入る。計画のないフレーム(最初のフレーム、切り替えのフレーム)は描画の時刻。stats の `t_render` の意味は変えない。CP-M5a-4 の G1-2)、CPU の時間(描き始め → commit)、GPU の仕事の有無を覚え、フリップの時に読めた GPU の時刻(`Renderer::frame_times`)で `FrameSample` を作る。`Measured` の `submit_to_done` は `PassTimes::total()`、`waited_in_cpu` は 0(TTY は IN_FENCE)。重い道の種類は M4 の 4 つのパスの有無。窓がその類で持たない種類を使ったフレームのフリップの後、次の 1 フレームを `NewPathKind` で即時にする(描く前のフレームの種類は分からない)。
4. **類**: 計画の類は、前のフレームの後の damage がカーソルだけなら `CursorOnly`、前に queue したフレームがスキャンアウトなら `Scanout`、ほかは `Composite`。queue したフレームの類は、primary がクライアントのバッファなら `Scanout`、GPU の仕事がなければ `CursorOnly`、ほかは `Composite`(`class_of`)。カーソルだけの計画が始まりを待つ間にほかの damage(ホバーに答えるクライアントの commit)が来たら、同じ時計の目標で類を決め直す(`RenderStarts::outgrown`。即時の計画と、効果やキャプチャの始まりで前倒しになった計画はそのまま描く。目標は減らない。CP-M5a-4 の G1-3)。
5. **前倒しと遅れたタイマ**(追記「M5a の波 0」の 7): 効果の始まりは `State::output_animating`(fx、概観、cube のフレームの求め)の立ち上がり、キャプチャの始まりは `capture_on_output` の立ち上がりで、ループの終わりごとに見る。待つフレームがあれば `DrawEarly`。効果の最初のフレームは求めが立つ前の計画で描かれる(限り)。タイマが計画の始まりより 500 µs(`LATE_TIMER`)を越えて遅れたら `Replanned::Late` として `debug frames` に出す(ループ自身の遅れは数えない)。
6. **世代**(追記「M5a の波 0」の 7): pause と resume(セッションと DPMS)、作り直し(推定を切る)、確かな VRR の変化(`pace_vrr` で時計の格子の種類が変わるとき。推定を切る。V4 の渡し)、構成の当て(`configure_outputs` の Apply)で `change`。モードの変化は head を作り直す(採り直し)ので、新しい `RenderStarts` から始まる。変化は待つ計画を捨て、次の `ask` が今の事実で計画し直す。
7. **T1 の見直しの渡し**: 固定の格子で見えたフレームがない間(`shown: None`)は、時計の目標を格子の位相にする(計画が時計の決定より後でも格子の外の目標を出さない。koke-timing の `fixed_target`)。保留のフリップは 1 つまでで、時計は保留の間に描画を求めないので、計画はいつも前のフレームの `shown` の後に決まる(取りこぼしの限りは 1 つで足りる)。
8. **切り替え**: `[scheduler] predictive`(既定は真)は起動と、読み直しで値が変わったときに当たる。`kokectl debug scheduler predictive on|off` はその間だけ切り替える(読み直しで鍵の値が変わらなければ kokectl の値を保つ)。headless の A/B(追記「M5a の波 3 の S2」の 3)は読み直しで、S9-2 の s9-sched は kokectl で切り替える。
9. **A/B の欄**(追記「M5a の波 3 の S2」の 1): `t_client_commit=` はそのフレームが初めて見せるクライアントの commit(その surface を答える出力ごと。`Pacer::Output`)のうち最も早い適用の時刻、`t_input=` はその commit の前の、まだどの commit も運んでいない入力の扱いの始めの時刻(1 秒で忘れる。最初の commit が運ぶ)。どちらも、その出力の次の提示の試みがシーンを取る直前に取り(`State::take_client_commit`)、その試みの行が持つ(skip の行も)。要求を取った後に frame callback の答えが放した保留の commit も、シーンの前に適用されたならそのフレームの行に入る(要求とは別に `State` が出力ごとに持つ。CP-M5a-4 の G1-4)。
10. **見える化**: `kokectl debug frames` は計画したフレームの始まり(目標、類、推定、`planned` と遅らせた幅か即時の理由、過負荷、遅れたタイマか前倒し)と出力ごとの要約。stats は T3 の欄のまま(`replan` は書かない)。

## 追記: M5a の締めの AB(2026-10-16。headless の A/B の形、主題のビルド、最初の回)

M5a の締めの作業者 AB が、追記「M5a の波 3 の S2」の 3 の headless の A/B を、T2 の後の最初の回に合わせて改めた(ブランチ `m3` の b30f920 の上の作業木 `target/wt-m5a-close-AB`。判断は judgment-log 37.1 の J-2193–J-2203)。決定 9 と 2.1 の 8 の判定は変えない。

1. **負荷の窓を試験のクライアントと分ける**(J-2188 を閉じる。J-2193、J-2194): frame callback はフリップで答えるので(T2)、予測なしで callback の 1 ms 後に commit するクライアントは、落ちた位相に留まる(最初の commit が保留のフリップの間に来れば、どの commit もそのフリップが始める次のフレームに入って 1 refresh 遅れ続け、来なければ次の vblank に間に合い続ける。L2 `behind_a_load_the_prediction_shows_a_commit_after_the_callback_a_refresh_sooner`)。S2 の A/B は計画 6.3 の「合成の負荷の窓」を試験のクライアントの全面の commit に畳んでいたので、予測ありの区間の後の予測なしの区間は早い位相のままで、得が見えなかった。計画 6.3 のとおり負荷を別の surface にした: 各出力の overlay の層の OSD(出力の幅と高さの 1/4)が自分の callback が来たらすぐに全面を描き直す(リフレッシュで動く surface の形)。予測なしのフレームはこの commit で始まり、試験のクライアントの 1 ms 後の commit は次のフリップの後のフレームに入る(いつも遅い位相)。予測ありは始まりまで待って両方を取る。試験のクライアントは 256 × 256 の正方形を描き直す(全面の upload は 144 Hz で推定を refresh より長くし、予測が計画できなかった。J-2199)。
2. **A/B は session のプロファイルの主題で回す**(計画 6.3 の「session のビルド」。J-2199): `check-gpu.sh --tier s9` は A/B の段だけ `target/e2e-subject/session/kokewm`(`cargo build --profile session`)で回し、`--session-subject` は e2e の全部をそれで回す(A/B だけを回すとき)。試験は session の主題でなければ回し方を言って落ちる。debug の主題では 4K144 の head の描画の CPU が 60 Hz の head の計画の始まりを 1–1.6 ms 遅らせ(同じイベントループ)、取りこぼしが 2.3 % になった(2 回目の回)。
3. **閾値の較正**(J-2186、J-2195): `OFF_PLANNED_SHARE` 0.9、`MIN_COMMIT_SHARE` 0.9、`DISCARD_ALLOWANCE` 0.1 % は値を変えず、A/B と S9-2 の最初の回の測った値で較正する。`verdict.txt` が測った値を書く(切の区間のいちばん小さい計画の割合、クライアントの捨てられた割合と見えた割合、stats の commit の割合)。最初の session の回(下の 4): 切の区間の計画の割合はどの区間も 100.0 %、stats の commit の割合は入 99.5 % / 切 100.0 %(DP-2)、99.9 % / 100.0 %(60 Hz。どちらも CP-M5a-4 の G4-2 の前の数え方で、期待でないフレームの commit も数えた)、クライアントの捨ては切 0.009 % / 0.022 %、入 0.602 % / 0.101 %(入の捨ては kokeWM の取りこぼしと同じ数: 取りこぼしたフレームの次のフレームが試験のクライアントの commit を置き換える)。
4. **最初の回**(2026-10-16、session の主題、`target/m5a/close/AB-logs/ab-run-3/`): 遅れの判定は全部通った。commit → 見え(stats)の p50 は DP-2 で入 6.44 ms / 切 12.94 ms、60 Hz で 16.17 / 32.49 ms(クライアントの wp_presentation で 5.73 / 12.66、15.41 / 32.10)、p99 は 1 refresh の内。**取りこぼしの判定 (iii) は落ちた**: DP-2 で入 0.602 % / 切 0.003 %、60 Hz で 0.101 % / 0.000 %(許しは + 0.1 %)。どれも GPU の類で、取りこぼしたフレームは計画どおりに始まり(遅れ p50 0.03 ms)、vblank の 1.05 ms(p10)以上前に commit し、GPU の仕事は 0.14 ms なのに vblank までに終わらなかった: 推定は GPU の queue の待ち(と GPU の起き上がり)を含まない(追記「M5a の波 1 の T1 と T3」の 3。queue の待ちの道は足していない)。余裕(1 ms)を上げるか queue の待ちを測るかは、4.7 の較正(主は実機の stats と S9a)と一緒に決める(開いた項。J-2201)。(2026-10-16 の注: 決めた。追記「J-2201 の決め」: 推定に queue の待ちを足し、余裕は 1 ms のまま。)

## 追記: J-2201 の決め(2026-10-16。推定の GPU の費用に queue の待ちを足す)

作業者 TJ が、追記「M5a の締めの AB」の 4 で開いた項にした S9 の門の `headless_scheduler_ab` の取りこぼしの判定 (iii) の落ち(J-2201、J-2263)を決めた(ブランチ `m3` の dcdff68 の上の作業木 `target/wt-m5a-j2201-TJ`。判断は judgment-log 41.1 の J-2369–J-2381)。決定 9 と 2.1 の 8 の判定、窓(60)、冷たさ(30)、余裕(1 ms)は変えない。

1. **原因(S9 の準備の 2 回の stats、`target/m5a/s9-prep/ab-artifacts-1/`、`-2/`)**: 取りこぼしはどれも GPU の類で、計画どおりに始まったフレーム(1 回目: DP-2 の 68 のうち 67、60 Hz の 132 の全部)。GPU のパスは 0.14 ms(DP-2)、0.08 ms(60 Hz)なのに、commit から待った vblank までの間(lead)は p50 1.28 ms、0.89 ms あった。lead の帯ごとの取りこぼしの率は DP-2 で 0.75–1 ms 3.9 %、1–1.25 ms 0.81 %、1.25–1.5 ms 0.15 %、1.5–1.75 ms 0.02 %、それより長い帯で 0、60 Hz で 0.5–0.75 ms 32 %、0.75–1 ms 6.2 %、1–1.25 ms 0.29 %、1.25–1.5 ms 0.15 %、それより長い帯で 0: submit から完了までが、まれにパスの 10 倍ほど(1–3 ms)かかり、推定(パスの合計 + 1 ms)はそれを数えていなかった(追記「M5a の波 1 の T1 と T3」の 3 で足さなかった queue の待ちの道)。取りこぼしは時刻に偏る: 1 秒の決まった位相に数秒おきに来るもの(60 Hz は位相 0.141 s に 150 s をまたいで。同じ GPU のほかの使い手の周期の仕事と読める)と、数秒続くかたまり。60 Hz の取りこぼしの 9 割は 2 ms の内に DP-2 の submit があった(同じ queue、同じイベントループ)。
2. **headless の作り物ではない**: `on_vblank_timer` は vblank の時刻(以後)に timeline を読み、完了していないフレームを次の vblank へ送る(`SyntheticVblanks::look`)。KMS が IN_FENCE を待つのと同じ形で、タイマは遅れて鳴るだけ(遅れは完了に味方する)なので、測りや順の誤りはない。TTY の実機でも同じ待ちは起きうる(KMS はフリップの前に fence を待つので、締め切りはむしろ早い)。
3. **直し(4.7 の本文の定義に戻す)**: 推定の GPU の費用を、submit(kokeWM の commit)から **CPU が完了を見た時刻**までにした(`GpuSample::measured(submitted, passes, seen_done)`。パスの合計より短くはしない。完了を見ていなければパスの合計)。完了を見た時刻は `app::completion` の `CompletionWatch` が timeline を読むたび(完了の fence の retire、ポーリング、maintain、バックエンドのフリップの見)に書く(`completion::seen::SeenCompletions`、`CompletionWatch::seen_done`、`Runtime::seen_done`)。`RenderStarts::flipped(at, times, seen_done)` がそれを受け(TTY と headless)、費用の類ごとの窓に入る。stats の行は `t_gpu_done=`(`t_frame_done` の後)を書き、koke-timing の再生(`tests/replay.rs`)はそれを読んで同じ費用で数える。headless の A/B の `verdict.txt` は `note gpu <head>` に commit → 完了を見た時刻の分布を出す。ループが忙しくて完了に気づくのが遅れた分は費用に足される(推定を長くする向きで、取りこぼしを増やさない)。
4. **余裕は 1 ms のまま(根拠のある較正)**: 直した build の A/B の 1 回目の `t_gpu_done` で、4.7 の数え方(余裕を変えたぶん各フレームの lead が動く)で計画したフレームの取りこぼしを数えた: 余裕 0.5 ms で DP-2 0.320 %、60 Hz 0.087 %、1 ms で 0.023 %、0.012 %、1.5 ms で 0.005 %、0.006 %、2 ms で 0.003 %、0.000 %(予測なしの率は 0.003 %、0.000 %)。予測なしの率 + 0.1 % 以下の最も小さい値は 1 ms(2 回目も 0.5 ms は 0.583 %、1.265 % で落ち、1 ms は 0.023 %、0.025 %)。
5. **A/B(session の主題、`check-gpu.sh --session-subject -p kokewm --run-ignored only -E 'test(=headless_scheduler::headless_scheduler_ab)'`、2 回、どちらも通った。`target/m5a/j2201/TJ-logs/ab-1-artifacts/`、`ab-2-artifacts/`)**: 取りこぼし (iii) は DP-2 で入 0.024 % / 切 0.003 %、0.018 % / 0.000 %、60 Hz で 0.014 % / 0.000 %、0.014 % / 0.000 %。commit → 見え(stats)の p50 は DP-2 で入 6.45 / 切 12.94 ms、6.44 / 12.93 ms、60 Hz で 16.14 / 32.48 ms、16.14 / 32.46 ms、p99 は 1 refresh の内。クライアントの捨ては入 0.036 %、0.024 %(DP-2)、0.014 %、0.014 %(60 Hz)。commit → 完了を見た時刻は DP-2 で p50 0.37 ms、p99 1.23–1.27 ms、最大 2.9–9.3 ms(入)、60 Hz で p50 0.29–0.37 ms、p99 0.73–1.51 ms(入)。予測は既定で入のまま(2.3 の既定で切るは要らない)。
6. **残り**: 4.7 の主の較正(実機の stats と S9a、S9-2)は同じ定義で回る(TTY の行も `t_gpu_done=` を書く)。TTY の 3 出力では待ちが headless と違いうるので、S9-2 の stats の再生(`KOKE_TIMING_REPLAY`)で余裕を確かめる。

## 参照

- [M3 実装計画](../design/m3-plan.md)(1.1、1.3、2.1 の 5、2.2 の 12、3 の 8、3 の 22、3 の 52、4.1、4.2、5 章の Z5 と Z5b、6.1、10 章、13.1 の wobbly、13.2、13.5)
- [M5a 実装計画](../design/m5a-plan.md)(3 の 17–20、4.2、4.7、4.13。追記 M5a の波 0)、ADR-028(草案。VRR の 4 段の状態と表示のフレームの ID)
- [設計書 §1 の 7、§3.5 の 6、§5.3(koke-time、koke-anim、koke-timing)、§5.5、§6.2、§6.3、§6.9、§7 の L0、§10](../design/architecture-proposal.md)
- 調査 A risks 7(`target/m3-plan/research/m3-m6-risks-and-hot-reload.json`。検証の直し: xdp-gnome 50 は `disable-animations` を送らない)
- コード: `KTM/`(`mono_time.rs`、`clock.rs`)、`KTG/`(`clock.rs`、`vblank.rs`、`host.rs`、`fallback.rs`)と `crates/koke-timing/tests/`、`KC/app/clock.rs`、`KC/app/wake.rs`、`KC/app/tty.rs`、`KC/app/tty/wake.rs`、`KC/app/tty/power.rs`、`KC/app/tty/heads.rs`、`KC/app/nested.rs`、`KC/backend/nested/host.rs`、`KC/backend/nested/driver.rs`、`KC/app/frame_callbacks.rs`、`KC/app/presentation.rs`、`KC/output/render_state.rs`、`clippy.toml`、`scripts/check-deps.sh`、`proto/kokewm/policy/v1/policy.proto`
- ADR-007(crate と依存)、ADR-010(キャプチャ。M3-0 の草案)、ADR-013(ネスト。追記 M2 の 3)、ADR-016(TTY)、ADR-018(ポリシーの契約)、ADR-019(フレームの時計、presentation、commit-timing)、ADR-021(デバイスロスト。M3-0 の Z2 で書く)
