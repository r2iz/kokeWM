# 外の道具の出力の変更: 1 つの操作と結果の型(案。m6-plan 4.13)

m6-plan(第 1 版)の 3 の 18–22 と 4.13(wlr-output-management の `test` と `apply` を、複数の head の 1 つの操作にし、成功、断り、全部戻した失敗、戻しの失敗のどれかで終える)を、5c089bc の今の 1 つの変更の道(`app::output_config::configure`、`app::tty::changes`、M5a の `OutputConfiguration`)に合わせて型と流れに落とした案。W7 の芯(波 2a の作業者 1)がこれを仕様として作り、作りながら改める。

- 作成: 2026-10-22(M6 の波 0 の作業者 W0C。m6-plan 5 章の波 0 の作業者 3 の分の 4 つ目)。ブランチ `m3`、5c089bc の上の作業木 `target/wt-m6-wave0-W0C`。文書だけ。判断は `judgment-log.md` の 60 章(作業者 W0C の節)。
- 状態: 案。A3 で M5b の後の木と照らして確定し、CP-M6-0 の見直しに出す。注(2026-10-23、A3): **確定**(CP-M6-0 の見直しに出す版。W7 の仕様)。08c7527 の照らしたコードは 5c089bc と同じ。0 章の 1–6 を採り(ADR-030 決定 16、17、20 を合わせた)、前の CP-M6-0 の見直しの確かな指摘のうちこの文書の分(P-01 `test` が当ててしまう、P-02 構成の間の古い desired、P-03 戻しの起点と戻しの中の断り、P-18 答えと差分と `done` の順)を 2 章、3 章、4 章に入れた(ID は git の外の `target/m6/integ/c5/cp-m6-0-review.md`)。判断は judgment-log 64 章。wlr-output-management の wire(誤り、object の寿命、版の門)は 4.4 と 4.4a(作業者 1 の案)の持ち物で、ここは app の操作と、protocol の答えへの写しだけ。 注(2026-10-23、CP-M6-0。judgment-log 65 章の J-3538、J-3559): CP-M6-0 の見直しで確定(W7 の仕様)。2 章の 6 に戻しの前の desired(P2-01)、4 章にその試験、5 章の 1 に W7 の入力の遅れの閾値を足した。
- 注(2026-10-24、M6 の波 2a の作業者 W7C。ブランチ `m3` の 49bbf2d の上の作業木 `target/wt-m6-wave2a-W7C`。判断は judgment-log 70.1(J-3795–J-3823)): **作った**(W7 の芯)。型と操作は `KC/app/output_change.rs`(`HeadsChange`、`HeadWanted`、`HeadSettings`、`HeadMode`、`HeadScale`、`HeadsChangeOutcome`、`HeadsChangeRefusal`、`HeadsChangeFailure`、`HeadsBackend`、`HeadsSerial`、`check_configuration`)と `KC/app/tty/heads_change.rs`(TTY の操作)、入れ子と headless は `Unsupported`(`KC/app/{nested,headless}/ipc.rs`)。この文書と違えた所: (1) `HeadSettings.mode` は `HeadMode { Listed(Mode), Custom }`、`scale` は `HeadScale { Scale(Scale120), OutOfRange }`(custom mode と範囲の外のスケールを操作が `Mode` と `Setting` で断るため。wire の誤り(`invalid_custom_mode`、`invalid_scale`)は `HeadMode::custom` と `HeadScale::of` の `None`)。(2) `HeadsChangeRefusal::Stale` と 2 回の準備し直しはない: 同期の番は同じ呼びの中で今の世代に準備し、TEST し、当てるので `Stale` は起きない(3 の 21 の (b) は作りで満たす。L2 `a_change_after_the_generation_went_on_is_prepared_anew`)。(3) `configure_heads(target, desired, on_refused)` と `configure_outputs_with(.., desired, ..)`(`arbitration::Configuring` が `HeadByHead` に代わる)で、`self.desired` の一時の差し替えはどの道にもない(`want` も)。(4) 操作は `HeadsBackend` の trait(protocol の層の波 2b が呼ぶ。`expect(dead_code)` はそのときに外す)。(5) 構成の番ごとに INFO「the configuration turn held the loop」`held_us`(当てる番だけ。5 章の 1)。(6) serial の規則(ADR-030 決定 19 の (1)–(3))は `check_configuration` の純粋な表で、protocol の層が使う。 (7) 求めた位置が隙間や重なりを作ると、`profiles::resolve` が `outputs.toml` と同じく詰め、詰めた位置で `Applied`(head の事象は当たった位置を出す。計画に書かれていない扱いで、見直しに出す)。(8) KMS が断って見せていない head(`refused_kept_off`)を client が enable しても、仕様どおり消したまま `Applied`(見直しに出す)。
- 注(2026-10-24、M6 の波 2b の作業者 W7P。judgment-log 72.1): protocol の層を結んだ(`protocols::output_management`、`app::shell::heads`、`served::serve`。3 章の表のとおり答えを先に送り、その後に head の差分と `done`)。W7C の注の (7) と (8) はユーザーが答えた(2026-10-24、出どころ U): (7) J-3814 → (a) のまま(詰めた位置で当てて `succeeded`、`done` の後の head の事象が当たった位置を出す)。(8) J-3815 → (b) に改めた: client が enable した head は `refused_kept_off` で消したままにせず試し直す(`refused_kept_off(.., retried)`、`test_wishes(.., retried)`)。KMS がまた断れば、TEST の断りは `Refused(Test)`、当ての途中の断りは `RolledBack`(どちらも `failed`)。2 章の 4 の「`refused_kept_off` で目標」はこの意味に読み替える。
- 照らしたコード(5c089bc): `crates/kokewm-core/src/app/{output_change.rs, output_config.rs, profiles.rs, profiles/wishes.rs, control.rs, ipc/answer.rs, nested/ipc.rs, headless/ipc.rs}`、`app/tty/{changes.rs, arbitration.rs, kms_order.rs, outputs/configuration.rs}`、`backend/tty/device_test.rs`、`output/configure.rs`、`app/vrr.rs`、`app/color/outputs.rs`。
- 略: `KC/` = `crates/kokewm-core/src/`、`計画` = `docs/design/m6-plan.md`。

## 0. 計画の第 1 版と今のコードの違い(この案で直した所)

1. **`app::output_change` はもうある**: `KC/app/output_change.rs`(133 行)は kokectl の変更の型(`OutputChange { output, settings, save }`、`PowerChange`、`TestedOutputs`、`OutputChangeError`)を持つ。計画 4.1 の「`core/app/output_change`(新)」と 4.13 の `OutputChangeOutcome` は、名と置き場がそれと重なる。この案は**同じ module に外の道具の変更の型を足す**(1 章。J-3371): module の一文「kokeWM が走っている間の出力の変更(kokectl が求める形)」は「kokectl と外の道具が求める形」に広げるだけで、責務は同じ。操作そのものは、今の 1 つの変更の道(`want`、`configure_heads`、`unwish_refused`)を持つ `TtyApp`(`KC/app/tty/changes.rs`)に置く。
2. **入れ子と headless は出力を変えない**: `KC/app/nested/ipc.rs:16`、`KC/app/headless/ipc.rs:17` は `change_output` と `power_outputs` に `OutputChangeError::Unsupported` を返す。外の道具の `apply` も同じ答え(`failed`)で、計画 6.1 の e2e `nested_output_management_apply`、`_test_refused`、`_rollback`、`nested_output_power` は入れ子で当たりを見られない。当たりと戻しは **TTY の GPU の試験**(`KC/app/tty/gpu_tests/`。偽の KMS 装置と `TestClient`。M5a の X1、X2 と同じ層)で見る(計画の付録 C の C-07–C-11。A3 で `docs/design/m6-conditions.md` の表から移した)。
3. **複数の head の TEST はもうある**: `TtyApp::test_outputs(&[OutputChange])`(`KC/app/tty/arbitration.rs:154`)は、今の望みに変更の列を順に足し(`wishes.changed` の畳み込み)、装置全体を TEST する(kokectl の `output test`)。計画 W6 の `OutputWishes::changed_many` は、この畳み込みを `OutputWishes` の 1 つの口にしたもの。
4. **作り直しの間は断らない**: 計画 3 の 22 は「作り直しの間は `failed`」とするが、今の構成の道は先に作り直す(`TtyApp::rebuild_before_configuring`。ロストを受けた同じループで構成するときは、新しい装置で準備して最初のフレームを描く。m5a-tables 5.3 (5))。外の道具の操作も同じ道を通る(J-3372)。`rebuild_before_configuring` は値を返さず、作り直しの失敗(`LostUnproven`、装置の作成の失敗)はセッションを終える(`Stop::Fatal(DeviceLost)`、exit 1。`TtyApp::rebuild_after_loss`)ので、操作はその後の `stop.is_stopping()` を見て `Refused(NoDevice)`(答えは `failed`)を返し、kokeWM はそのまま止まる。
5. **今の部分の成功**: `configure` は mode の後の色と電源の拒否を `Configured.refused` に入れて `Ok` を返し、kokectl の道はそれを `OutputChangeError::StepsRefused`(変更の残りは当たる)にする。HDR の mode の計画の色が断られたら `finish_hdr_plans` が SDR の mode へ戻す。計画 3 の 18 のとおり、外の道具の操作はどちらも失敗として全部を戻す(3 章)。
6. **構成の番は同期で取る**: `KmsOrder::configure_now`(kokectl の同期の構成。待っているフリップの間に TEST と apply を回し、kernel が順を守る)と、フリップが空くまで待つ `KmsOrder::request(KmsOp::Configure)`(`kms_order.rs` の頭の `expect(dead_code)` の注は「M6 の非同期の apply で来る」と書く)がある。この案は **M6 も `configure_now`**(J-3373): wlr-output-management の `apply` の答えは同じ dispatch の中で送れ、kokectl と同じ道になる。非同期の番は、同期の番でフリップの待ちが問題になると分かったとき(S11 の s11-outputs の数)に入れ、そのとき `kms_order.rs` の注を直す。

## 1. 型

```rust
/// A change of every head at once, as an output-management client asks for it (m6-plan
/// 3.18): what each connected monitor is to be. Never a color: the color the app wants of a
/// monitor (HDR, its SDR white, its luminances) stays as it is (m5b-plan 3.30).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HeadsChange {
    /// Each connected head's monitor once, enabled with its settings or disabled.
    pub(crate) heads: Vec<(HeadIdentity, HeadWanted)>,
}

/// What a change wants of one head.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum HeadWanted {
    Disabled,
    Enabled(HeadSettings),
}

/// The settings an output-management client sets of a head: those it does not set stay.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct HeadSettings {
    pub(crate) mode: Option<ModeSpec>,
    pub(crate) position: Option<Point<i32, GlobalLogical>>,
    pub(crate) scale: Option<Scale120>,
    pub(crate) transform: Option<Transform>,
    /// `adaptive_sync`: on keeps the monitor's VRR mode (on demand if it is off), off is off.
    pub(crate) adaptive_sync: Option<bool>,
}

/// What became of a [`HeadsChange`].
#[derive(Debug)]
pub(crate) enum HeadsChangeOutcome {
    /// Everything was applied, and the change is now what the app wants.
    Applied,
    /// Nothing was touched: the change was refused before (the rules, the TEST, a stale
    /// preparation, a paused session).
    Refused(HeadsChangeRefusal),
    /// Something failed while applying, and every head was put back as it was.
    RolledBack(HeadsChangeFailure),
    /// Putting the heads back failed too: `off` are off (the heads show what they show).
    RollbackFailed {
        cause: HeadsChangeFailure,
        off: Vec<HeadId>,
    },
}
```

- `HeadSettings` は `OutputSettings`(`KC/app/profiles.rs:138`)の部分で、色のフィールド(`hdr`、`hdr_mode`、`sdr_white`、`peak`、`min`)と `enabled` を持たない。色を変えないことを型で決める(計画 3 の 18、m5b の 3 の 30。J-3374)。`OutputSettings` への写しは操作の中の 1 か所(`adaptive_sync` は `wishes.vrr_mode` を見て `VrrMode` にする。計画 12 の 9 の (iii))。
- 結果は状態の写しを持たない(第 1 版の `Applied { shown }`、`RollbackFailed { actual }` を外した。J-3375): head の事象の源は `TtyApp` の `shown` と `applied_vrr`(`app::shell::heads::Snapshot` が読む)の 1 つで、結果に同じ値を 2 つ目として持たない。`RollbackFailed` は切れたままの head の名だけを持つ(ログと `kokectl output status`)。
- 断りと失敗の中身:

```rust
pub(crate) enum HeadsChangeRefusal {
    /// The backend does not change its outputs while running (nested, headless).
    Unsupported,
    /// The session is paused (another VT is shown).
    Paused,
    /// The rebuild after a device loss failed: kokeWM is stopping (exit code 1).
    NoDevice,
    /// The change names a monitor that is not connected, or leaves one out.
    Heads,
    /// The change turns every head off (m6-plan 3.22).
    AllOff,
    /// A head has no such mode, or a custom mode (M6 sets none: 12.9 (ii)).
    Mode { head: HeadId },
    /// The heads to drive need more CRTCs than the device shares (`ConfigureError::NoCrtc`).
    NoCrtc { head: HeadId },
    /// A scale out of `Scale120`'s range, or VRR asked of a head without it.
    Setting { head: HeadId },
    /// The rules refuse it (`config.toml`'s `[outputs]`: HDR above its refresh).
    Rules(PlanError),
    /// KMS refused the TEST of the whole device.
    Test(String),
    /// The device kept changing: still stale after two preparations (3.21 (c)).
    Stale,
}

pub(crate) enum HeadsChangeFailure {
    /// KMS refused a head on the way (`ApplyError::Failed`, `ConfigureError::Refused`).
    Head { head: HeadId, reason: String },
    /// The backend refused a head's power or color step (`Configured::refused`).
    Step { head: HeadId, step: Step },
    /// A head's HDR mode plan lost its color after the modeset (`Configured::unfinished`).
    HdrPlan { head: HeadId },
}
```

- 今の誤りからの写し: `ConfigureOutputsError::Rules` → `Refused(Rules)`、`Modes(ControlError::Configure(ConfigureError::TestRefused))` → `Refused(Test)`、`UnknownHead` → `Refused(Heads)`(head の集合の比べの後の競り)、`UnknownMode` → `Refused(Mode)`、`NoCrtc` → `Refused(NoCrtc)`、`ConfigureError::Refused` と `ApplyError::Failed` → `RolledBack(Head)`(この 2 つは `configure` の中で head の mode がもう前のとおりに戻されている。電源と色は操作が戻す。2 章の 6 と、その 2026-10-24 の注)、`ConfigureError::RollbackFailed { off }` と `ApplyError::RollbackFailed { off }` → `RollbackFailed`、`ApplyError::Stale` と `TestError::Stale` → 準備し直し(2 章の 4)、`ApplyError::Unavailable` と `OutputChangeError::Paused` → `Refused(Paused)`。シーンの作成の失敗(head の採り入れの `ScanoutError`)は今の採り入れが `ApplyError::Failed { stage }` にするので `RolledBack(Head)`。

## 2. 流れ(`TtyApp::change_heads`。仮の名)

1. **門**: セッションが止まっていれば `Refused(Paused)`。`rebuild_before_configuring()`(値を返さない。その後 `stop.is_stopping()` なら `Refused(NoDevice)`。0 章の 4)。`HeadsChange` の head の集合が今の `configured.heads()` の monitor の集合と同じでなければ `Refused(Heads)`(protocol の `unconfigured_head` は wire の層が先に見るので、ここに来るのは serial の後の hotplug の競り)。全部が `Disabled` なら `Refused(AllOff)`。
2. **写し**: `before = (self.shown.clone(), self.desired.clone(), self.wishes.clone())` と、各 head の VRR の望み(`wishes.vrr_mode`)。`follow_driven_colors()`(今の `change_output` の最初と同じ。HDR の driver が戻した色を見えている色にする)。
3. **候補の望み**: `candidate = self.wishes.changed_many(&写した (identity, OutputSettings) の列)`(計画 W6。今の `test_outputs` の畳み込み)。`Disabled` は `enabled: Some(false)`。
4. **候補の desired と構成**(A3 で改めた): `wanted(&candidate, &self.shown)` から `refused_kept_off` で目標を作り(`want` と同じ)、**先に `self.desired` を候補の desired にしてから**(構成の間、backend の `starts` と採り入れ(`Adoption`)が `self.desired` を読むため。`want` と同じ形。P-02)`configure_heads(&target, OnRefusedTest::Refuse)`(prepare、TEST、当て)。TEST が `Stale` なら同じ候補を今の状態で作り直して 2 回まで(計画 3 の 21 の (b))、3 回目も `Stale` なら `Refused(Stale)`。TEST の断りは `Refused(Test)`(何も変えない。今の kokectl の道と同じ)。
5. **当てと照らし**: `configure` が `Ok(configured)` を返したら、まず `self.shown = configured.shown`(当たった状態。戻しの起点。P-03)にし、`configured.refused` と `configured.unfinished` を見る。どちらも空なら、`self.wishes = candidate`、`self.desired` は候補のまま、`relayout` なら `lay_out_heads()`、VRR の望みを当て直す(`app::tty::vrr` の今の道)。結果は `Applied`。
6. **戻し**: どの失敗でも `self.wishes` と `self.desired` は `before` へ戻す(候補を一度も確定しない。`self.desired` は 4 で候補にしたので、失敗の出口を 1 か所にまとめてそこで戻す。P-02)。`configure` が当ての途中の誤りを返したときは、`configure` がもう head を前のとおりに戻している(`ConfigureError::Refused` / `ApplyError::Failed` は「前のとおりに駆動」、`RollbackFailed { off }` は `configure_heads` が `off` を `shown` で切れたものにする)ので、操作は 2 回目の戻しをせず、そのまま `RolledBack(Head)` か `RollbackFailed` にする。操作が自分で戻すのは `configure` が `Ok(configured)` で `configured.refused` か `unfinished` が空でないとき(mode は当たり、後の色か電源の段が断られた)だけで、`before.shown` を目標に `configure_heads(&before.shown, OnRefusedTest::HeadByHead)` で戻す(J-3376: 前の状態は点いていた構成なので、戻しの TEST が断られても head ごとに点けるほうが画面を暗くしない。始めと hotplug と同じ)。戻しの起点は 5 の `self.shown`(当たった状態)で、古い `before.shown` を起点にしない(差分なしで何も戻らないため。P-03)。**戻しの構成の前に `self.desired` を `before.desired` に戻す**(CP-M6-0。2 回目の Codex の見直しの P2-01。`configure_outputs_with` は `starts` と採り入れ(`Adoption`)に `self.desired` を渡すので、候補のままだと戻した head の最初のフレームと採り入れが候補の色と位置を読む)。目標と desired はいつも組で入れる(当ては候補、戻しは前)。W7 は `configure_heads` に desired を引数で渡す形にし(`configure_outputs_with` の `starts` と `Adoption` もその値を読む)、`self.desired` の一時の差し替えをなくす(`want` も同じ形に)。失敗の出口の 1 か所の戻しは、戻しの後の `wishes` と desired の最後の形を決めるだけになる。戻しが通り、戻しの `Configured` の `refused` と `unfinished` も空なら `RolledBack(cause)`。戻しの中の断りか未完(色と電源の段)も戻しの失敗として扱う(P-03)。戻しも `RollbackFailed { off }` なら、`configure_heads` の今の規則で `off` の head を見えている状態で切れたものにし、`unwish_refused` と同じ規則で当たらなかった電源と色を望みから外し(計画 4.13 の表)、`RollbackFailed { cause, off }`。どちらも ERROR のログ 1 行(head の名、段、理由。題は持たない)。 注(2026-10-24、CP-M6-2 の 2 回目の E1-1。作業者 E1。判断は judgment-log 71.2 の J-3928–J-3933): 「`configure` がもう戻しているので 2 回目の戻しをせず」は改めた。下位の戻し(`TtyConfigurator::roll_back`)が戻すのは mode と CRTC だけで、作り直した head は点き(modeset は head を点けて作る)、その採り入れで色を書けなかった head は SDR に落ちる(`write_start_color`)。それで `RolledBack` と答えると、DPMS で消していた head は点いたまま、HDR の head は SDR のままで、`shown` は前の値(電源 Off、HDR)を言い続けていた。今は (i) `configure_heads` が `ConfigureError::Refused` と `RollbackFailed` のとき、駆動している head の電源(`HeadPower`)と、採り入れで断られた色(SDR)を `self.shown` に入れてから返す(`show_heads_as_driven`。`RollbackFailed` の `off` は今までどおり切れたもの)。(ii) 操作の `Refused`(`RolledBack(Head)` の写し)の道は、すぐ返さず 6 の自分で戻す道(`put_heads_back(&before.shown, &before.desired, cause)`)に入る。起点が実の状態なので計画は消していた head の `Power(Off)` と、HDR の head の `Color(Hdr)` の段だけを作り(mode は前と同じで KMS の段は空。mode の 2 回目の戻しは起きない)、後は 6 の規則のまま: 電源か色が断られれば `RollbackFailed` で `unwish_refused` が望みから外し、全部が通れば `RolledBack`。(iii) 下位の戻しの採り入れで KMS が断った色は、その戻しの色の段の断りとして答える: 操作の構成は `configure_heads_keeping_refused_colors` で、`refused_color` を照らしの後まで捨てない(戻しの構成の `set_color` が `take_refused_color` で受け、その構成の終わりに捨てる。ほかの出口では操作が捨てる)。HDR を switch で試し直して後から戻る形にしない。(iv) 構成の `RollbackFailed` は (i) で `shown` を実の状態にするだけで、そのまま `RollbackFailed` と答える(下位の戻しがもう同じ head を同じ駆動で点け直して失敗しているので、`HeadByHead` の戻しをもう 1 回しない。点いた head の電源と色は次の変更の計画が求め直す)。(v) kokectl の `want` の `Err` の道は照らさない: (i) で `shown` は実の状態になり、望みは前のままなので、次の変更(kokectl、DPMS の求め、読み直し)の計画が電源と色の段を作る。kokectl の答えは今までどおり KMS の断り(`OutputChangeError::Refused`)。L2 `a_rollback_powers_a_head_that_was_off_off_again`、`a_rollback_that_cannot_give_a_head_its_hdr_back_fails_and_drops_that_color`。 注(2026-10-28、CP-M6-3 の前の直しの束。作業者 FXR。判断は judgment-log 73.1 の J-4047–J-4053): (vi) 照らし(`put_heads_back`)は、構成が `Ok` でも `Err` でも、`shown` を入れた後に条件なしで `lay_out_heads()` を呼ぶ(CP-M6-2 E1-2。部分の成功の照らしが `Err` で終わると、位置かスケールだけ変わった head の出力が前のフレームのまま残り、`shown` と state のフレームと描くフレームが食い違っていた)。L2 `a_put_back_that_fails_lays_the_outputs_out_where_the_heads_are_shown`。(vii) 照らしの計画は、規則が今断る HDR(`config.toml` が見せた後に下げた。mode か色が変わる head)を SDR で求め、その色の段が断られたものとして答える(`output::configure::hdr_within_rules`。`RollbackFailed`、`unwish_refused` が HDR を望みから外す)。電源などの残りは照らす(E1 の見直し手の注 (1)。前は照らし全体を規則が断り、消していた head が点いたままだった)。L0 `hdr_the_rules_refuse_now_is_asked_in_sdr_with_their_refusal`、L2 `a_put_back_the_rules_refuse_hdr_of_still_puts_the_power_back`。(viii) 候補の VRR(変更が VRR の mode を変える駆動中の head に、その head の VRR の方針の写しが求める値。方針は進めない)を `Candidate` に持たせ、TEST と最初の modeset が運ぶ(CP-M6-2 E1-3。前は今の求めで動き、modeset でしか VRR を変えられない head が VRR on のまま `Applied` になった)。構成の下位の戻しと照らしは前の値を求め、`test` は方針を変えない。L2 `a_heads_change_carries_the_vrr_it_asks_into_its_test_and_first_modeset`。(ix) (i) の実の状態は kokectl の `want` の `Err`、activation、hotplug の道でも見る(E1 の見直し手の注 (2)。L2 `gpu_tests::driven_after_rollback` の 3 本)。
7. **答え**: 結果を protocol の層へ返す。protocol の層は、まずその configuration に `succeeded` か `failed` を送り、その後に `Snapshot` の差で head の差分と新しい `done(serial)` を 1 回出す(見え方が変わったときだけ。`Applied` と、`RolledBack` で実の状態に差が残ったとき、`RollbackFailed`)。操作の間は head の事象の公開を止め、途中の状態を出さない(A3。P-18)。

- 失敗した候補は、どの道でも `self.wishes` に入らない: `followed()`(hotplug)と `reloaded()`(`outputs.toml` の読み直し)は `self.wishes` から作るので、候補を当て直さない(計画 2.1 の 4 の「失敗した出力の変更を後から当て直さない」)。
- `outputs.toml` は書かない(`HeadsChange` に `save` がない。計画 3 の 18)。
- `test` の要求は当てない(A3 で改めた。P-01): 4 の `configure_heads` は TEST と当ての両方をするので、`test` はそれを呼ばず、今の kokectl の `output test`(`TtyApp::test_outputs`。`KC/app/tty/arbitration.rs:154`)と同じ道で、門(1 の Paused、入れ子と headless の `Unsupported`)→ 候補の望みの畳み → `wanted` と `refused_kept_off` の目標 → 装置全体の TEST(`OnRefusedTest::Refuse` の構成の turn で当てない)だけにする。`self.desired`、`shown`、`wishes`、電源、色、シーンを変えない。`Stale` は 2 回まで準備し直す。
- 色(計画 4.13 の「色」): 候補は色を変えないので、mode が変わる HDR の head は `wanted` → `hdr_modes` が新しい mode で HDR を求め直す(m5b-plan H1a の規則)。色の当て直しが断られたら 6 の戻し(mode と色を一緒に前へ)。成功の後の最初の提示で元の色の意味を保つことと、途中の提示の移りで `OutputColorEpoch` と出力の記述が進むことは、M5b の色の道のまま(`OutputColorStates` の全体の等しさを oracle にしない)。

## 3. protocol の答えへの写し(計画 4.13 の表を今の型で)

| 結果 | 望み | head の事象 | protocol の答え | 後の hotplug と読み直し |
|---|---|---|---|---|
| `Applied` | 候補を確定 | 当たった値の差分と `done` | `succeeded` | 確定した望みを `followed()` で当て直す |
| `Refused(Stale)` で serial がまだ今のもの | 変えない | なし | `failed` | 前の望み |
| (serial が古い。protocol の層で決まり、操作を呼ばない) | 変えない | なし | `cancelled` | — |
| `Refused(その他)` | 変えない | なし | `failed`(WARN の 1 行と `kokectl output status`。理由は protocol にない。計画 12 の 9 の (v)) | 前の望み |
| `RolledBack` | 変えない | 実の状態に差があれば差分と `done`(普通は差なし) | `failed` | 前の望み(候補は当て直さない) |
| `RollbackFailed` | 変えない。当たらなかった電源と色を外す | 実の状態(切れた head は enabled でない) | `failed`、ERROR のログ、`kokectl output status` | 前の望み。復旧は M5a と ADR-021 の方針 |

- 段の答えは操作の中では決めない(serial は protocol の層。計画 3 の 21 の (a))。

## 4. 試験(案。W7 の赤の先)

- L0(`KC/app/output_change.rs` と `KC/app/profiles/wishes.rs`): `HeadSettings` から `OutputSettings` への写し(色のフィールドがいつも `None`、`adaptive_sync` の写しの表)、`changed_many` が `changed` の畳み込みと同じ、今の誤りから結果への写しの表(1 章の最後の段落の行ごと)。
- TTY の GPU の試験(`KC/app/tty/gpu_tests/output_change.rs`。偽の KMS と `TestClient`): 2 番目の head の当ての失敗、色の当て直しの失敗、シーンの作成の失敗、戻しの失敗の各場合と、その後の hotplug と `outputs.toml` の読み直しで候補が当たらない。TEST と apply の間の hotplug と色の変化で準備し直し(2 回まで)。全部を切る変更。`test` が偽の KMS の TEST_ONLY を 1 回だけ出し modeset 0。`outputs.toml` の sha256 が変わらない。色の望みと方針が apply をまたいで同じ。A3 で足した: `test` の後に電源、色、シーン、望みの変化が 0(P-01)、構成の間に backend が読む desired が候補(偽の KMS の採り入れの記録。P-02)、部分の成功の戻しが当たった状態から戻る(P-03)、戻しの中の色か電源の断りが `RollbackFailed`(P-03)、`failed` の直後の実の状態、答えが差分と `done` より先(P-18)。名は計画の付録 C の C-08、C-10、C-35。 CP-M6-0 で足した: 当ての採り入れと最初のフレームは候補の desired、自分で戻す構成のそれは前の desired(偽の KMS の採り入れの記録。`the_rollback_reads_the_previous_desired`。C-08)。
- 入れ子の e2e: 外の道具の global と head の一覧、`apply` が `failed` で入れ子の出力が変わらない(0 章の 2)。

## 5. 開いた点

1. 非同期の構成の番(0 章の 6)を M6 で要るか。S11 の s11-outputs の数で決める。注(2026-10-24、W7C): 当てる構成の番ごとに INFO「the configuration turn held the loop」(`held_us`、`refused`)を出す。番の間ループは入力を読まないので、この長さが番の間の入力の事象の遅れの上限。偽の KMS の 20 回の p99 を L2 で見る(`each_configuration_turn_tells_how_long_it_held_the_loop`。modeset のない偽の装置なので本物の値ではない)。本物の p99 は S11 の kokewm.log のこの行から(`tty_report` の集計は後の行)。注(2026-10-24、W7C の見直し): 番の長さは変更がループを止める長さの一部(TEST の番、色と電源の段、自分で戻す 2 回目の番を含まない)で、上限ではない。`change_heads` の結果の 1 行(INFO「the heads changed」、WARN、ERROR)にも変更の全体の長さ `held_us` を足し、L2 の p99 はこちらで見る(番の `held_us` 以上であることも)。閾値と比べるのはこの全体の長さ。注(2026-10-23、A3): W7 で入力の遅れ(構成の番の間の入力の事象の遅れ)を測る項目を足す(前の CP-M6-0 の見直しの P-19)。注(2026-10-23、CP-M6-0。P2-22): 閾値は p99 250 ms(推論。modeset の間は画面も切れる)。W7 の計測が越えれば、CP-M6-2 で非同期の番を決める(S11 まで送らない)。
2. 戻しの `HeadByHead`(2 章の 6)で、戻しの TEST の断りを WARN の 1 行のほかに数で残すか(`kokectl output status` の行)。W7。注(2026-10-24、W7C): 残さない(調停の WARN「KMS refused the configuration's TEST; driving the heads one at a time」と操作の ERROR の 1 行で足りる。数が要るのは s11-outputs の `cancelled` / `failed` の数で、protocol の層の波 2b が数える。推論)。
3. `HeadsChange` の head の集合の比べ(2 章の 1)を identity でするか connector の名でするか(双子のモニタ。`left_behind` の規則)。W7 で `followed()` と照らす。注(2026-10-24、W7C): `HeadIdentity` の全体(make、model、serial、connector)で比べる。connector を含むので双子は分かれ、`configured.heads()` の識別と同じ値なので、hotplug の後の `followed()` が動かした望みとも食い違わない。

## 参照

- 計画 3 の 18–24、4.4、4.13、12 の 9、12 の 10
- m5a-plan 3 の 9、3 の 21–22、4.8、4.11、m5b-plan 3 の 30、H1a
- ADR-019(追記 M5a)、ADR-021、ADR-028 決定 18–19
- judgment-log 60 章(作業者 W0C)
