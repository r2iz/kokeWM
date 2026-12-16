# CP-M3-0 の Codex の見直し(記録)

- ステータス: 記録(2026-10-10、CP-M3-0 の閉じの波の統合の時点。前の版は CP-M3-0 の閉じの時点、その前は R2 の仕分けの時点)。束 C1–C6 の見直し(C1、C4、C6 は回し直し)、仕分け、直しの波 1 と 2、S7a の準備、統合の文書の直し(コミット 39e5aaa)、R(39e5aaa の直しを Codex に見せた)とその仕分け、直しの波 3 とその統合(コミット 356adab)、R2(356adab を Codex に見せた)とその仕分け、R2 の記録のコミット(6ab8dbd)、ユーザーの決定(8 章。2026-10-10「全部おすすめで」)、`main` へのマージ(`git merge --ff-only m3` で 6ab8dbd)、閉じの波(6ab8dbd から。5.5)とその統合(7.3)まで。CP-M3-0 はこれで閉じた。残りは 6 章の直していないものと、10 章の次の作業。閉じの波のコミット(6ab8dbd の後)は Codex に見せていない。次の `main` へのマージの前に、その見直しが要る(3 章、10 章)。
- 範囲: ブランチ `m3` の 5b530af と `main`(b357d02)の差分。M3-0 の波 1、1b、2 と Z1、Z2 の作り直しの波、S7 の GPU hang の道具。R の範囲は 5b530af..39e5aaa(直しの波 1、2 と統合)。R2 の範囲は 39e5aaa..356adab(直しの波 3 と統合)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない):
  - Codex の答え `target/codex-review/m3/C<n>.md`、経過と依頼の写し `C<n>.err`、回し直しの終了コード `C<n>.exit`。
  - 仕分け `target/codex-review/m3/C<n>-triage.md` と、まとめの草案 `summary.md`(C1、C4、C6 の回し直しの前のもの。回し直しの仕分けはこの文書の 4 章に入れた。`C1-triage.md`、`C4-triage.md`、`C6-triage.md` は最初の失敗した実行のもので古い)。
  - 直しの作業者の差分 `target/m3-0/cp/{A,B,C,W2-C4,s7a-prep}.patch`、赤の記録 `target/m3-0/cp/red/<ID>/`、作業者とレビュー役のログ `target/m3-0/cp/*-logs/`、`*-review/`、統合の門のログ `target/m3-0/cp/integ/`。
  - R: Codex の答え `target/codex-review/m3/R.md`、経過 `R.err`、終了コード `R.exit`、仕分け `R-triage.md`。波 3 の差分 `target/m3-0/cp-r/{D,E,F}.patch`、赤の記録 `target/m3-0/cp-r/red/<ID>/`、作業者とレビュー役のログ `target/m3-0/cp-r/*-logs/`、`E-review/`、統合の門のログ `target/m3-0/cp-r/integ/`。
  - R2: Codex の答え `target/codex-review/m3/R2.md`、経過 `R2.err`、終了コード `R2.exit`、仕分け `R2-triage.md`。gpt-5.6-sol で始めて答えの前に止めた最初の R2 は `target/codex-review/m3/old-5.6/`(答えはない)。
- 略: `core/` = `crates/kokewm-core/src/`。**束**(C1–C6)は Codex の 1 回の実行に出す範囲。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。**R** は直しをまとめて Codex に見せる 1 回(R の指摘の ID は `R-NN`)。**R2** は R の後の直し(波 3)だけを見せる次の 1 回(R2 の指摘の ID は `R2-NN`)。

## 0. 要約

- **回した**: 2026-10-09 23:34–23:39(JST)に C1–C6 を並べて回した。C2、C3、C5 は完了し、C1、C4、C6 は数秒で答えなしに終わった(9 章)。2026-10-10 00:09–00:34 に C1 → C4 → C6 を 1 本ずつ回し直し、3 つとも完了した(終了コード 0)。
- **指摘**: Codex は 35 件(critical 5、major 20、minor 10)。仕分けの後は critical 0、major 7、minor 25、取り下げ 3。判定は、確か 32、推測のまま 0、取り下げ 3(C1-02、C2-03、C4-05)、重複 0。
- **確かな major**(7 件。すべて直した): C2-02(TTY の `t_damage`)、C3-01(`Daemon` の Drop が process group を終わらせない)、C5-02(形の悪い入口でホストが落ちる)、C5-03(読み込みに失敗した ALC が数えられない)、C5-04(試用中の世代の pending が消える)、C4-04(s7-hang の道具が木のビルドか見ない)、C4-07(s7a-lost の合格が数だけ)。確かな critical はない。推測のままの critical / major もない。
- **直しの波 1**(作業者 3 人、5 章): A = C2-02、C2-01。B = C3-01、C3-02(最小)、C3-03、C3-04。C = C5-02、C5-03、C5-04、C5-05。
- **直しの波 2**(回し直しの後、5 章): W2-C4 = C4-04、C4-07。C1 と C6 に確かな major はない。
- **統合で直したもの**(文書): C2-04、C6-01–C6-06、`docs/architecture.md` の門の環境の古い文(C4 の仕分けの気づき)。S7a の準備(`s7a-prep.patch`。レビュー済み)も同じ統合に入れた(コミット 39e5aaa)。
- **R**(2026-10-10 03:39–03:42、終了コード 0、204,568 tokens。4.7): Codex は 5 件(critical 0、major 4、minor 1)。仕分けの後は major 1、minor 3、取り下げ 1(R-02)。判定は、確か 3(R-01、R-03、R-04)、推測のまま 0、取り下げ 1、重複 1(R-05 = C4-08)。マージを止めたのは R-03(黒い時間が次のロストで切られない。C4-07 の残り)だけで、直した。
- **直しの波 3**(R の後、作業者 3 人、39e5aaa から。5.4。コミット 356adab): D = R-03、C4-08(= R-05)、C4-06、C4-03。E = R-01、R-04。F = C1-03。
- **R2**(2026-10-10 05:15–05:18、gpt-6.1-sol、終了コード 0、90,711 tokens。4.8): Codex は 3 件(critical 1、major 2、minor 0)。仕分けの後は minor 3(R2-01、R2-02、R2-03)。判定は、確か 3、推測のまま 0、取り下げ 0、重複 0。3 件とも波 3 の直しに残った端で、確かな critical / major はないので、もう 1 波は要らない。Codex は R-01、R-03、C4-03 の `/proc/<pid>/stat` の読み方、C4-06、C4-08 の直しを正しいとした。
- **閉じの波**(2026-10-10、ユーザーの決定の後、6ab8dbd から。作業者 2 人。5.5): render = C1-04(決定 (a)。`hang::HANG_PASS` の 15 秒)、R2-03、C1-05。scripts = R2-01、R2-02、C4-01、C4-09、C4-10。統合と門は 7.3。同じ時に Z14 の headless の基準線を取り直した(m3-plan 7.1。C2-02 は取りこぼしを原因の間で動かしていない)。
- **直していないもの**(6 章): minor 4 件(C1-01、C4-02、C5-01、C5-06)と C3-02 の `SandboxCommand`。どれもマージを止めない。C1-03、C4-03、C4-06、C4-08 は R の後の直しの波 3 で直した(5.4)。C1-04(2026-10-10 のユーザーの決定 (a))、C1-05、C4-01、C4-09、C4-10、R2-01、R2-02、R2-03 は CP-M3-0 の閉じの波で直した(5.5)。
- **門**(本体の作業木。7 章): 39e5aaa の統合は `check.sh`(試験 2908)、`check-cs.sh`(C# 238)、`check-gpu.sh --tier full` が緑。波 3 の統合は `check.sh`(試験 2918)、`check-cs.sh`(C# 238)、`check-gpu.sh --tier full`(GPU と core 2551、e2e 395、重い ignored 4)が緑。どちらも前後の `desktop-fingerprint.sh` は同じ。356adab のコードは波 3 の統合の門の作業木のままで、R2 の記録は文書だけ(7.2)。閉じの波の統合は `check.sh`(試験 2927)、`check-cs.sh`(C# 238)、`check-gpu.sh --tier full`(GPU と core 2554、e2e 400、重い ignored 4。1 回目に GPU の試験 1 つが flake で落ち、回し直しで緑)が緑で、前後の指紋は同じ(7.3)。
- **ユーザーの決定**(8 章。2026-10-10、「全部おすすめで」): C1-04 は (a)(s7-hang の道具を 15 秒にする。閉じの波で直した。5.5)、Z14 の基準線の取り直しを許した、C6-01 の前の版は `m3` の履歴に残す(書き換えない)、マージを承認した。CP-M3-0 で確かめること(m3-plan 12.1)もすべて推奨どおりで、ADR-021 と ADR-025 は承認済みになった。
- **マージの条件**(3 章): 条件 1–6 はすべて満たした(6 は R2 が済み、確かな critical / major が出なかった。5 の R2 の分は 6ab8dbd)。ユーザーの承認を得て、2026-10-10 に `main` を 6ab8dbd に進めた(`git fetch . m3:main` で早送りした。`git merge --ff-only m3` と同じ結果で、作業木を切り替えない)。

## 1. 束の記録

時刻は 2026-10-09–10(JST)。重さは critical / major / minor。(2026-12-16 の注: 公開のため、この表の Codex の session id を消し、欄を「—」にした)

| 束 | 中身 | 時刻 | Codex の session id | tokens | Codex の重さ | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|---|
| C1 | GPU コアとデバイスロスト(`crates/koke-gpu`、`crates/koke-render`、`core/vk_smithay`、`third_party/smithay/kokewm.patch`) | 回し直し 10-10 00:09–00:13 | — | 255,776 | 1 / 2 / 2 | 0 / 0 / 4、取り下げ 1 | 4 / 0 / 1 / 0 |
| C2 | app の復帰の配線と統計と IPC(`core/app` の復帰、stats と `t_damage`、`kokectl debug frames`、IPC) | 10-09 23:34–23:38 | — | 240,021 | 0 / 2 / 2 | 0 / 1 / 2、取り下げ 1 | 3 / 0 / 1 / 0 |
| C3 | プロセス、環境、場所、試験の箱(testkit の sandbox、daemons、addresses、Z16 の Drop など) | 10-09 23:34–23:39 | — | 252,733 | 0 / 3 / 1 | 0 / 1 / 3 | 4 / 0 / 0 / 0 |
| C4 | スクリプトと門と e2e(`scripts`、`crates/kokewm/tests/e2e`) | 回し直し 10-10 00:19–00:23 | — | 247,368 | 4 / 4 / 2 | 0 / 2 / 7、取り下げ 1 | 9 / 0 / 1 / 0 |
| C5 | C# のポリシーのホスト H1–H3(`policy` の SDK、Host、Compiler、Launcher、Tests) | 10-09 23:35–23:39 | — | 161,282 | 0 / 6 / 0 | 0 / 3 / 3 | 6 / 0 / 0 / 0 |
| C6 | 文書と ADR の草案と X5 の記録(`docs/adr`、`docs/design/m3-plan.md`、`docs/architecture.md`、`docs/research/evidence/m3-x5`) | 回し直し 10-10 00:23(C4 の後)–00:34 | — | 323,983 | 0 / 3 / 3 | 0 / 0 / 6 | 6 / 0 / 0 / 0 |
| 計 | — | — | — | 1,481,163 | 5 / 20 / 10 | 0 / 7 / 25、取り下げ 3 | 32 / 0 / 3 / 0 |
| R | 直しのコミット(5b530af..39e5aaa。直しの波 1、2、統合の文書、S7a の準備) | 10-10 03:39–03:42 | — | 204,568 | 0 / 4 / 1 | 0 / 1 / 3、取り下げ 1 | 3 / 0 / 1 / 1 |
| R2 | 直しの波 3 のコミット(39e5aaa..356adab。R-01、R-03、R-04、C1-03、C4-03、C4-06、C4-08) | 10-10 05:15–05:18 | — | 90,711 | 1 / 2 / 0 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |

- 回し直しはどれも codex 0.160.1、gpt-5.6-sol、`--sandbox read-only`、本体の作業木(5b530af で clean)で、ほかの Codex と重ねずに 1 本ずつ。
- C1 の答えの要約は「critical 1、major 3、minor 2」だが、番号の付いた指摘は 5 件(critical 1、major 2、minor 2)。6 件目はない。
- 時刻の終わりは `.md` の最後の書き込み。仕分けはどれも読むだけで、ビルドも試験も回していない。
- 仕分けの後の minor の数は取り下げを除く。
- R は計に入れない。R も codex 0.160.1、gpt-5.6-sol、`--sandbox read-only`、本体の作業木(39e5aaa で clean)で 1 本だけ回し、終了コード 0(`R.exit`)。上限の文はなかった。R の minor 3 は重複の R-05 を含む。
- R2 も計に入れない。R2 は codex 0.160.1、gpt-6.1-sol(ユーザーが smart-friend の skill のモデルをこれに替えた)、`--sandbox read-only`、本体の作業木(356adab で clean)で 1 本だけ回し、終了コード 0(`R2.exit`)。上限の文はなかった。その前に gpt-5.6-sol で始めた R2(10-10 05:12–05:15)は、答えを書く前に約 3 分で止めた(`old-5.6/`。`.md` は空)。

## 2. 仕分けの規則

M2 の記録の 4 章と同じ。

| 判定と重さ | 扱い |
|---|---|
| 確か、critical / major | マージの前に直す(直しの波) |
| 確か、minor | 小さければ(1 ファイルの中、半日未満)直しの波で直す。そうでなければ記録して M3 の項目に回す |
| 推測のまま、critical | 2 人目の確かめ役、それでも決まらなければ R で Codex に問う。決まるまでマージしない |
| 推測のまま、major / minor | 記録して回す |
| ADR の決定やユーザーの決定に触れる | 直さずユーザーに聞く |
| 文書の食い違い | コードが正しければ文書を、ADR が正しければコードを直す |

- ADR-021、ADR-022、ADR-023、ADR-025 は草案なので、草案の表や文を直しに合わせて改めるのは決定の変更ではない。
- 重複: なし。近いが別のもの: C3-02、C3-03、C3-04 は試験の箱の隔離の別々の穴。C4-02(門が system bus を隔てない)は C3-02 の根拠と同じ事実に立つが、C3-02 は `Sandbox::check` の話。C2-04 と C6-05 は m3-plan の別の行。C1-01 は M2 の B2-02(= R-01)の直し(Smithay の patch 6)が残した既知の端で、新しい指摘ではない。

## 3. マージの条件

M2 の 5 章の形を引き継ぐ。

1. C1–C6 が済んだ: **満たした**(C1、C4、C6 は回し直しで完了)。
2. 確かな critical と major がすべて直った。推測のままの critical がない: **満たした**(major 7 件。5 章)。
3. R が済み、仕分けた: **満たした**(2026-10-10。範囲は 5b530af..39e5aaa。4.7)。直しが筋道を本当に閉じるか、新しい誤りを入れていないか、赤の試験が本当にその筋道を試すか、取り下げ(C1-02、C2-03、C4-05)と回した扱い(6 章)が妥当かを問うた。確かな major の R-03 が出たので、波 3 で直した(5.4。同じ波で R-01、R-04 と、6 章に回していた C1-03、C4-03、C4-06、C4-08 も直した)。
4. `m3` の HEAD で門(`check.sh`、`check-cs.sh`、`check-gpu.sh`)が緑: **満たした**。39e5aaa の統合と波 3 の統合の作業木で緑(7 章)。356adab はその波 3 の作業木をコミットしたもので、門の後に変えたのは散文だけ(7.2)。R2 の記録のコミットも文書だけ。
5. この記録をコミットした: **満たした**。39e5aaa までの分、R と波 3 の分(356adab)、R2 の分(この記録のコミット、6ab8dbd)。
6. R2 が済み、仕分けた: **満たした**(2026-10-10。範囲は 39e5aaa..356adab。4.8)。R と同じく、直しが筋道を閉じるか、新しい誤りがないか、赤の試験がその筋道を試すかを問うた。Codex の critical 1、major 2 は仕分けの後どれも minor で、確かな critical / major はないので、もう 1 波は要らない。3 件は 6 章に回した(S7 の前に C1-04 と一緒に)。

- 残りはユーザーの `main` への `git merge --ff-only m3` の承認だけだった(8 章の 3)。2026-10-10 に承認され、`main` は 6ab8dbd になった(`git fetch . m3:main` で早送りした。`git merge --ff-only m3` と同じ結果で、作業木を切り替えない)。
- 閉じの波(5.5、7.3)のコミットは 6ab8dbd の後で、Codex に見せていない。次の `main` へのマージの前に、6ab8dbd からの差分(閉じの波とその後の `m3` の作業)を Codex の見直しに出し、この章と同じ条件(確かな critical / major が直った、門が緑、記録をコミットした)を満たす。
- 計測した道に届く直し(C2-02 は `t_damage` と late-commit の分けに届く)は、当たる計測(Z14 の `headless_baseline`)をユーザーの許可を得て回す(8 章の 2。2026-10-10 に許された)。マージの条件にはしない(Z14 の数は記録で、関門は S7a)。
- TTY の回帰: 直しはどれも、セッションの始めと終わり、VT、KMS の commit、libinput に触れない。C2-02 と C2-01 の TTY の道は S7a で見る。

## 4. 指摘の一覧

重さは「Codex → 仕分けの後」。状態は次のどれか: **直した(単位)** / **統合で直した(文書)** / **M3 の項目** / **記録だけ** / **ユーザーの決定**。

### 4.1 C1(GPU コアとデバイスロスト)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| C1-01 | Smithay の patch 6 は、当てていない commit と置き換えられた commit の release point を、surface の破棄、cached state の Drop、前後に表示のない `release_with` ですぐ signal する。それが表示中のバッファを付け直した commit なら、バッファごとのタイムラインで表示中の点も済みに見え、GPU が読み終える前にクライアントが使い直しうる | critical → minor | 確か(既知の残した端) | `third_party/smithay/README.md` の「残した端」の 2 と 3 にある。害は surface を壊したのに同じ wl_buffer を 1 フレームのうちに書き直すクライアントの、自分の最後の 1 フレームだけ。UB ではなく、dma-buf を書いても GPU は fault しないので「デバイスロストにつながる」は取り下げる。直すなら patch 6 を広げ、hook と Drop の点を表示中の `Buffer` に預ける(`Cache` に口が要る) | 記録だけ(M3 の Smithay の上げで見直す) |
| C1-02 | s7-hang の人の同意は `KOKEWM_S7_HANG_RUN=1` と `--confirm HANG` で代われる。`/dev/tty` から HANG を読むべき | major → minor | 取り下げ | 同意の境は `tty-run.sh` の対話の HANG(m3-plan 7.2 の R4)で、変数と引数は誤って起動するのを防ぐ守り。エージェントへの守りは門と権限の仕組み。道具は kokeWM が VT と入力を持つ間に裏で走るので、`/dev/tty` の prompt には誰も答えられない | 記録だけ(任意で `hang.rs` の doc に一文) |
| C1-03 | hang のパスを submit できなかったとき(と fence の時間切れ、待ちの失敗)も道具は終了コード 0 | major → minor | 確か | S7 の受け入れは kokewm のログだけで決まり、hang がなければ「loss: none」で受け入れないので、誤って受け入れることはない。見誤るのは要約の「the tool ended with 0」だけ。直すなら `HangOutcome` と `exit_code()` | 直した(波 3、F。`hang::HangOutcome`: 道具は最後に `result=<name>` の 1 行を出し、`ended` だけが 0、`not-submitted` 3、`not-ended` 4、`wait-failed` 5。単体の試験 `hang::tests::only_an_ended_pass_exits_with_zero`、赤は `target/m3-0/cp-r/red/C1-03/`) |
| C1-04 | doc と承認した条件は「約 15 秒」、道具の `HANG` は 20 秒(シェーダの上限は公称で約 26 秒)。wall-clock の上限は外側の `timeout` が持つ(その半分は取り下げ) | minor → minor | 確か(一部) | (a) 道具を承認した 15 秒に合わせる(推奨)、(b) 条件の文を約 20 秒に改める。どちらでもコードの数は `crates/koke-render/examples/s7_hang.rs` の `HANG` の 1 か所 | 直した(閉じの波、5.5。2026-10-10 のユーザーの決定 (a): 長さは `hang::HANG_PASS`(15 秒)の 1 か所で、例はそれを使う。単体の試験 `hang::tests::the_hang_pass_is_the_approved_15_s`、赤は `target/m3-0/close/red/C1-04/`) |
| C1-05 | staging と idle-staging の間の分類の移し(`count_as`)は新しい `Tracked` を足してから古いものを落とすので、間の snapshot は同じブロックを 2 度数える | minor → minor | 確か(今は見えない) | census の snapshot はどれも main thread で取られ、koke-gpu の物も同じスレッドに縛られるので観測できない。直すなら koke-resource に `Tracked::move_to` | 直した(閉じの波、5.5。`Tracked::move_to` は新しい分類への加算と古い分類からの減算を 1 回のゲートの書き込みの中で行い、koke-gpu の `Block::count_as` がそれを使う。単体の試験 `census::tests::a_snapshot_never_sees_a_moved_resource_in_both_kinds`、赤は `target/m3-0/close/red/C1-05/`) |

### 4.2 C2(app の復帰の配線と統計と IPC)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| C2-01 | 復帰の 10 秒の見張りが、作り直しの終わりでなく始まりの前の `now` から数えられる(TTY は猶予が作り直しの時間だけ減り、ネストはタイマと記録の `deadline` が食い違う) | major → minor | 確か | `RebuildHost::now` を足し、`run_pending` は作り直しの後の時刻で `guard.rebuilt` を呼ぶ。ネストは新しい `now` でタイマを張る | 直した(A) |
| C2-02 | TTY の `t_damage` が commit の着いた時刻でなく、iteration の後処理の後の時刻になる。期限の前に着いた commit が late-commit に数えられ、kokeWM の CPU の遅れを隠す | major → major | 確か | `RedrawRequests::damage_since: Option<MonoTime>`(最初の damage の時刻)。TTY は head ごとに早い方を取る | 直した(A)。Z14 は取り直しが要る |
| C2-03 | `kokectl debug frames` の p50 がコメントの言う nearest-rank でない | minor → minor | 取り下げ | リポジトリの 6 か所が同じ式 `round((n-1)q)` を「nearest rank」と呼ぶ決まり | 記録だけ(式のコメントは任意) |
| C2-04 | m3-plan 3 の 5 の本文 3 か所が ADR-021 の決定 6、7(Q2、Q3)と実装に合わない古い記述 | minor → minor | 確か | 3 か所に置き換えの注 | 統合で直した(文書) |

### 4.3 C3(プロセス、環境、場所、試験の箱)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| C3-01 | `Daemon` の Drop が process group を作っておきながら leader だけに signal し、`PrivateBus` が activate したサービスとその子が残る | major → major | 確か | Drop は leader を刈らずに(`waitid` の `WNOWAIT`)終わりを見て、group へ SIGTERM、時間切れで SIGKILL、それから刈る | 直した(B)。起動の途中で終わった leader の筋は R-01(4.7。波 3、E)で直した |
| C3-02 | `Sandbox::check(&Command)` は `get_envs()` しか見えず、継いだ値が見えない | major → minor | 確か(制限は文書にある) | 最小: doc の例と試験の文言。堅くする形(`SandboxCommand`)は M3 の P 段で専用のバスを増やす前に | 最小は直した(B)、`SandboxCommand` は M3 の項目 |
| C3-03 | `Sandbox::check` が `PIPEWIRE_CONFIG_DIR` を見ない | major → minor | 確か | `PIPEWIRE_VARS` に足す | 直した(B) |
| C3-04 | `testkit::addresses` の「本物」の判定が `/run` と `/var/run` の否定だけで、symlink も解かない | minor → minor | 確か | Sandbox の中の socket だけを受ける肯定の形(`check_bus_address(sandbox, …)`、`AddressError::Outside`) | 直した(B) |

### 4.4 C4(スクリプトと門と e2e)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| C4-01 | `gate-env.sh` は固定の `target/gate-run` に mkdir、chmod、`rm -f bus` をし、symlink を断らない | critical → minor | 確か(起きる道はない) | そこを symlink にするものはリポジトリにない。直すなら symlink と別の種類のファイルを断り、`-O` を確かめる | 直した(閉じの波のスクリプトの直し。`gate_scripts::the_gate_env_refuses_a_symlinked_runtime_dir_or_bus`。5.5) |
| C4-02 | 門は session bus しか隔てず、`DBUS_SYSTEM_BUS_ADDRESS` は継ぐか既定に落ちる | critical → minor | 確か(今届く呼び手はない) | testkit は Sandbox のアドレスを明示して本物を断り、kokeWM に login1 の呼び手はまだない。直すなら門で死んだ system bus のアドレスを置き、`DBUS_STARTER_ADDRESS` を外す | M3 の項目(R3 の logind より前に) |
| C4-03 | `stop_hang` の `pkill -x s7_hang` がユーザーの別の s7_hang を名前で止める | critical → minor | 確か | 届くのはユーザーが別に起こした hang の道具だけ。fallback は要らない(`timeout` が TERM を渡す) | 直した(波 3、D。`stopping_the_hang_ends_only_the_tool_its_driver_started`。5.4) |
| C4-04 | s7-hang の事前の検査が道具の実行の可否しか見ず、今の木のビルドかを見ない | critical → major | 確か | 道具に `KOKEWM_BUILD_ID` を埋め、事前の検査が被験体と同じ形で木の ID を探す(道具は走らせない) | 直した(W2-C4) |
| C4-05 | `S7Acceptance::accepted = not.is_empty()` が逆 | major → minor | 取り下げ | `not` は受け入れない理由の一覧で、空のとき受け入れる。試験とも合う | 記録だけ |
| C4-06 | driver と道具の終わりを誰も記録・要求しないので、loss が注入されなくても passed になる | major → minor | 確か(s7-hang の半分) | s7a-lost は 5 回の作り直しを要求するので当たらない。残るのは s7-hang の判定が道具が走らなかった場合と「loss: none」を分けないこと(誤って accepted にはならない) | 直した(波 3、D。driver と道具の終わりを記録し、tty-run.sh と tty_report が要求する。`a_run_passes_only_when_its_drivers_did_their_part`、`an_s7a_lost_run_needs_its_loss_driver_to_have_done_its_part`、`the_hang_run_needs_the_tool_to_have_run`。5.4) |
| C4-07 | s7a-lost の合格の条件が数だけで、各ロストの n、outcome、devices、作り直しの後の flip、時計を見ない | major → major | 確か | `Loss::problems(LossCause)` を S7 と s7a-lost で共有し、各ロストを要求する。時計のない s7a-lost は FAIL | 直した(W2-C4) |
| C4-08 | 黒い時間を開始時の realtime と monotonic の対応 1 つで換算するので、実行の途中の時刻の step で狂う | major → minor | 確か | step はまれ。黒い時間は note。負の値は C4-07 の検査で断るようになった。直すなら終わりにも時計の行を書き、ずれが 20 ms を超えたら時刻を使わない | 直した(波 3、D。R-05 と同じ。`end.txt` の時計の行とずれの判定。`the_log_times_are_placed_only_when_the_start_and_the_end_agree`、`an_s7a_lost_run_needs_each_loss_cleanly_rebuilt` の 2 行、`the_end_file_holds_the_clock_line`。5.4) |
| C4-09 | `check.sh` は s7-hang の引数だけを断り、ほかの引数を黙って捨てる | minor → minor | 確か | 安全の害はない(道具はビルドされない) | 直した(閉じの波のスクリプトの直し。`gate_scripts::check_refuses_any_argument`。5.5) |
| C4-10 | `check-spdx` の部分一致は空のタグを通す | minor → minor | 確か(一部) | 文字列の中で通るのは REUSE の道具と同じ振る舞い。直すなら空でない式を要求する正規表現 | 直した(閉じの波のスクリプトの直し。行全体を見る正規表現で、文字列の中のタグも断る。`spdx_tags::the_check_takes_only_a_tag_line_with_an_expression`。5.5) |

### 4.5 C5(C# のポリシーのホスト)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| C5-01 | Roslyn の参照にする SDK のバイト列を Hello の後にディスクから読むので、読み込み済みの SDK(キャッシュの key の MVID)と食い違いうる | major → minor | 確か | Launcher で起動時に SDK の画像を読み、MVID を比べて渡す | M3 の項目(H2 の残り。ADR-023 の決定 10 に既知の差) |
| C5-02 | 形の悪い `[PolicyEntry]`(generic、値型を返す)や壊れた画像の例外がホストを落とす | major → major | 確か | `Entry` が断り、`Load` の外へは `GenerationLoadException` だけ | 直した(C) |
| C5-03 | 読み込みの途中で失敗した collectible ALC が追われず、`Held` と終了コード 75 に数えられない | major → major | 確か | `GenerationLoader.LetGo` を両方の道が通る | 直した(C) |
| C5-04 | 試用中の世代がある間に新しい候補が起動に失敗すると pending が消える | major → major | 確か | `TrialAbandoned(s, stillOnTrial)` | 直した(C) |
| C5-05 | 印の遷移が複数のファイルを固定の順で書くので、途中で止まると一段甘い状態が残る | major → minor | 確か | 状態を 1 つの `state` ファイルにし、rename 1 回で原子的に | 直した(C) |
| C5-06 | SDK の「不変」の record が呼び手の可変の一覧をそのまま持つ(Codex の「ホストの `_world` を書き換える」は成り立たない) | major → minor | 確か(範囲を狭めて) | 受けた一覧を写す | M3 の項目(SDK の API の確定。ADR-023 の決定 2 に既知の差) |

### 4.6 C6(文書と ADR の草案と X5 の記録)

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| C6-01 | `mutter-faces.json` の `interfaces` は mutter の introspection XML を機械で写したもの(13 のインターフェースの全部の名前と型)で、ADR-001 の追記と README の「自分で起こした表」に合わない | major → minor | 確か | `interfaces` を外し、`x5.py` はその一覧を `target/` の下にだけ書く。README と ADR-001 に一文 | 統合で直した(文書) |
| C6-02 | ADR-022 決定 20(案)が、lock や map を待つ activation と一緒に待つ `along` の順と運命を決め切っていない | major → minor | 確か(範囲を狭めて) | 主な筋(門の前に `along` を当てる)は ADR が覆っている。残る 3 つの穴と M4 の試験を決定 20 に書く | 統合で直した(文書。確定は M4) |
| C6-03 | CP-M3-0 でユーザーが確かめることが本文のあちこちにあり、12 章は「1–12 すべて承認済み」と見える | major → minor | 確か | m3-plan に 12.1 を置き、各所から参照する | 統合で直した(文書) |
| C6-04 | ADR-021 決定 1 の「差し替えの前の失敗は、古い状態をそのまま残す」が実装の順と合わない | minor → minor | 確か | 不変条件の文を実装の順に合わせる(コードは変えない) | 統合で直した(文書) |
| C6-05 | m3-plan の状態の記述が古く、済んだ項目が後の波にも残る | minor → minor | 確か | Z2、Z3、Z13、Z14 の状態、波 2、3 と CP-M3-1a、1b の H1–H3 | 統合で直した(文書) |
| C6-06 | ADR-025 の題と決定 1 の列が、M3 の始めに上げるかを曖昧にする | minor → minor | 確か | 決定 1 に「M3-0 は M3 の系列の始め」の一文 | 統合で直した(文書) |

### 4.7 R(直しのコミットの見直し。5b530af..39e5aaa)

2026-10-10 03:39–03:42 に回した(終了コード 0、204,568 tokens、1 章)。Codex の答えは `target/codex-review/m3/R.md`、仕分けは `R-triage.md`(下の表はその写しに状態を足したもの)。Codex の重さ 0 / 4 / 1 → 仕分けの後 0 / 1 / 3、取り下げ 1。判定(確か / 推測 / 取り下げ / 重複)3 / 0 / 1 / 1。マージを止めたのは R-03 だけ。直しは波 3(5.4)で、赤は `target/m3-0/cp-r/red/<ID>/`、差分は `target/m3-0/cp-r/{D,E,F}.patch`。

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| R-01 | `Daemon::start` は socket の前に終わった leader を `try_wait` で刈ってから `Ended` を返すので、Drop の `has_ended` が ECHILD になり、group に残った子が生き残る(C3-01 の起動の途中の筋) | major → minor | 確か(今の dbus-daemon `--nofork` と最小の pipewire では起きない。Drop の doc もこの穴を認めていた) | `start` の待ちは刈らない `has_ended` で終わりを見て、group を終わらせる手順(TERM、期限、KILL、刈る)を `Daemon::end_group` にまとめ、`start` と Drop の両方から呼ぶ。刈った status で `DaemonError::Ended` | 直した(波 3、E)。試験: L0 `testkit::daemons::daemon::tests::a_daemon_that_ends_at_its_start_leaves_nothing`(`sh -c 'sleep 600 & echo $! > child.pid; exit 1'`、socket なし。`start` が `Err(Ended)` で、`sleep 600` が残らない。直しの前は残って赤) |
| R-02 | S7 の受け入れの真偽が反転している | major → — | 取り下げ(`not.is_empty()` で正しい。試験とも合う。Codex の直しは同じ行。C4-05 と同じ読み違い) | なし | 記録だけ |
| R-03 | s7a-lost と S7 の黒い時間が次のロストで切られず、ロスト k+1 の後の flip がロスト k の復帰にも数えられる(C4-07 の一部) | major → major | 確か(DP-2 がロスト 4 の後だけ flip しなくても、ロスト 5 の後の flip で 5460 ms になり合格する) | 黒い時間に次のロストを渡し、`t_frame_done` が次のロストの `gpu lost` より前の flip だけを取る | 直した(波 3、D。`LossSpan`)。試験: `tty_report::device_loss::tests::an_s7a_lost_run_needs_each_loss_cleanly_rebuilt` の新しい行(`s7a_lost_rebuilt(idle, \|head, n\| head != "DP-2" \|\| n != 4)` で「DP-2 did not flip after loss 4」。直しの前は合格して赤) |
| R-04 | `desktop-fingerprint.sh` が `XDG_RUNTIME_DIR` が `/run/user/<uid>` でないプロセスをすべて外し、試験も `/tmp/...` と `/run/user/<uid>/kokewm-test` を外すことを固定していた | major → minor | 確か(kokeWM の作る runtime はすべて本体の `target/` の下なので、広く外す理由がない。ユーザーの本物のセッションは `/run/user/<uid>` なので、通常の使い方では誤らない) | 外すのを `XDG_RUNTIME_DIR` が試験の実行時ディレクトリの下のもの(既定は `git rev-parse --git-common-dir` の親の `target/`。worktree からの実行もほかの worktree を含む。`.` と `..` は名前だけで解く)に絞り、フィクスチャ用に `--test-runtimes DIR`(相対、空、`/` は 2)。スクリプトは読むだけのまま | 直した(波 3、E)。試験: e2e の crate の `desktop_fingerprint::processes_of_the_tests_runtime_directories_are_left_out`(`/tmp`、`/run/user/<uid>/kokewm-test`、`target` の隣、`target/..`、相対、未設定は `+process`、`target/` の下と `..` を含む `target/` の下は外す)、`the_tests_runtime_directories_are_under_the_main_checkouts_target`(引数なしの既定)、`the_tests_runtime_directories_must_be_absolute_and_not_the_root`。赤は 39e5aaa のスクリプトがフィクスチャの `/tmp` と `/run/user/<uid>/kokewm-test` の 2 つを外した記録(`red/R-04/old-script-hides-other-runtimes.txt`)と、新しい引数を知らない試験の失敗。残す端は 6 章 |
| R-05 | 開始時の realtime と monotonic の対応 1 つでは、実行の途中の時刻の step(後ろへ)で誤って合格しうる | minor → minor | 重複(C4-08) | C4-08 の扱い(終わりの時計の行とずれの判定。`mono_ns` をログに足す案は採らない、6 章) | 直した(波 3、D。C4-08 の行) |

- 仕分けの時点では R-05(= C4-08)は M3 の項目(S7 の前)だったが、S7 の前の分(C1-03、C4-03、C4-06、C4-08)は R-03 と同じ所に当たるので、波 3 に入れた。

### 4.8 R2(直しの波 3 のコミットの見直し。39e5aaa..356adab)

2026-10-10 05:15–05:18 に gpt-6.1-sol で回した(終了コード 0、90,711 tokens、1 章)。Codex の答えは `target/codex-review/m3/R2.md`、仕分けは `R2-triage.md`(下の表はその写しで、状態を 6 章に合わせた)。Codex の重さ 1 / 2 / 0 → 仕分けの後 0 / 0 / 3。判定(確か / 推測 / 取り下げ / 重複)3 / 0 / 0 / 0。マージを止めるものはない。3 件とも波 3 の直しに残った端(R2-01 は C4-03 の、R2-02 は R-04 の、R2-03 は C1-03 の)。

| ID | 要点 | 重さ | 判定 | 扱い | 状態 |
|---|---|---|---|---|---|
| R2-01 | `stop_hang` は `process_start` で開始の時刻を確かめた後に、番号で `kill -TERM "$pid"` を送る。その間に `timeout` が終わって PID が使い回されると、別のプロセスに TERM が届く(C4-03 の直しの残り) | critical → minor | 確か(競合はある。ただし窓は確かめと送信の間の約 1 ms で、その間に同じ PID が配られるには PID が `pid_max`(4194304)を一巡する必要がある。driver の後の `timeout` は init が刈るので、終われば PID はすぐ空く。TERM はユーザーの権限で、ユーザーのプロセスにしか届かない) | `tty-run.sh` がもう使っている python3 の `os.pidfd_open` で pidfd を開いてから開始の時刻を照らし、`signal.pidfd_send_signal` で TERM する。pidfd が使えなければ番号に戻さず、止められなかったと書く。試験は確かめと送信の間で対象を終わらせ、同じ PID の新しいプロセスに届かないことを見る | 直した(閉じの波のスクリプトの直し。`tty_run_script::s7::stopping_the_hang_signals_only_through_a_pidfd`。5.5) |
| R2-02 | `desktop-fingerprint.sh` はプロセスの `XDG_RUNTIME_DIR` を名前だけで解く(`realpath -m -s`)ので、`target/` の下から外を指す symlink を通るプロセスも外す。本物のプロセスを指紋から隠す向きもある(R-04 の直しの残り) | major → minor | 確か(リポジトリにそこを symlink にするものはなく、testkit の `Sandbox` は symlink を通る実行時のパスを断る。入り口は C4-01(`gate-run` の symlink)だけ。6 章の「R-04 の端」は偽の差の向きしか書いていない) | 実機の読み取りでは、基準(`--test-runtimes` か既定の `target/`)とプロセスのパスを両方 `realpath -e` で解き、その下(`"$test_runtimes"/?*`)だけを外す。解けないものは残す。`--root` の記録(フィクスチャ)は名前だけで解く。試験は外を指す link(残す)、中を指す link(外す)、link と `..`(実際の解決に従う)。「R-04 の端」の書き方も直す | 直した(閉じの波のスクリプトの直し。`desktop_fingerprint::live_runtime_dirs_are_compared_as_the_system_resolves_them`。「R-04 の端」も書き直した。5.5) |
| R2-03 | C1-03 の試験は `HangOutcome` のメソッドだけを呼び、`s7_hang` の `main` が outcome を終了コードにすることと、submit の失敗が `NotSubmitted` になることを見ていない(`todo!()` の stub への赤は新しい API の赤で、元の欠陥の赤ではない) | major → minor | 確か(今の配線は正しい。`main` が `ExitCode::SUCCESS` に戻っても試験は通る。終了コードは `drivers_completed` に入るが、S7 の受け入れは kokewm のログのロストで決まるので誤って受け入れることはない。C1-03 自体が minor) | submit、wait、`result=` の行、終了コードを、closure と書き出し先を受ける `hang.rs` の 1 つの関数にまとめ、`main` はその返り値で終わる。試験は偽の closure で、submit の失敗は 3 と `result=not-submitted`、wait の `Ok(true)`、`Ok(false)`、`Err` は 0、4、5 | 直した(閉じの波、5.5。`hang::run_pass`。単体の試験 `hang::tests::a_pass_that_was_not_submitted_ends_the_tool_with_3` と `the_wait_for_the_pass_decides_the_tools_end`、赤は `target/m3-0/close/red/R2-03/`) |

- Codex が直ったとしたもの: R-01(刈らない確かめ、group への TERM と KILL、刈るの順。足した試験は元の筋を作る)、R-03(次のロストで切るのは flip の時刻。ロスト 4 の flip だけを欠く試験は元の誤った合格を捕まえる)、C4-03 の `/proc/<pid>/stat` の読み方(comm の空白や括弧でフィールドがずれない)、C4-06(欠けた、空の、0 でない状態のファイルは通らない)、C4-08(ずれの絶対値を比べ、20 ms までは置き、超えれば置かない。打ち消し合う 2 つの step は 6 章の既知の端)。R-04、C1-03、C4-03 は普通の道では直ったとし、残りがそれぞれ R2-02、R2-03、R2-01。
- 仕分けは読むだけで、ビルドも試験も回していない。3 件とも普通の使い方で誤った振る舞いにならず、試験の抜け(R2-03)も S7 の受け入れに届かないので minor にした。
- 3 件の直しは S7 の道具と s7-hang の実行(R2-01、R2-03)と指紋(R2-02)に当たる。C1-04 の決定も同じ s7-hang の道具か文に当たるので、その決定の後、S7 の前に一緒に 1 つの小さな波で直す。3 件とも CP-M3-0 の閉じの波で直した(R2-01、R2-02 はスクリプトの直し、R2-03 は render。5.5)。

## 5. 直しの波

作業者の決まりは M2 の 5 章のまま(worktree ごとの `CARGO_TARGET_DIR`、`flock target/locks/build.lock scripts/capped.sh`、`/tmp` に書かない、変異は写しでだけ、試験を先に書いて赤を見る、作業者はコミットしない)。作業者ごとに別のレビュー役が差分、赤の記録、門のログを読んだ。

### 5.1 組み方

波 1、2 の worktree は 5b530af から(`target/wt-cp-*`、`target/wt-s7a-prep`)、波 3 は 39e5aaa から(`target/wt-cpr-*`)。単位の間でコードのファイルは重ならない。重なった文書(`docs/architecture.md`、`docs/design/m3-plan.md`)と e2e の 2 ファイル(`tty_run_script/s7.rs`、`scripts/tty-run.sh`)は統合で合わせた(7 章)。

| 単位 | 波 | 指摘 | 差分 |
|---|---|---|---|
| A(`wt-cp-A`) | 1 | C2-02、C2-01 | `A.patch`(20 ファイル、+238/−82) |
| B(`wt-cp-B`) | 1 | C3-01、C3-02(最小)、C3-03、C3-04 | `B.patch`(10 ファイル、+404/−110) |
| C(`wt-cp-C`) | 1 | C5-02、C5-03、C5-04、C5-05 | `C.patch`(14 ファイル、+389/−132) |
| W2-C4(`wt-cp-W2-C4`) | 2 | C4-04、C4-07 | `W2-C4.patch`(6 ファイル、+312/−60) |
| S7a の準備(`wt-s7a-prep`) | — | (見直しの指摘ではない。m3-plan 7.1 の「S7a の準備」) | `s7a-prep.patch`(11 ファイル、+1033/−124) |
| D(`wt-cpr-D`) | 3 | R-03、C4-08(= R-05)、C4-06、C4-03 | `cp-r/D.patch`(10 ファイル、+799/−157) |
| E(`wt-cpr-E`) | 3 | R-01、R-04 | `cp-r/E.patch`(6 ファイル、+231/−67) |
| F(`wt-cpr-F`) | 3 | C1-03 | `cp-r/F.patch`(4 ファイル、+91/−15) |

### 5.2 直したこと

- **C2-02**(A): `core/app/redraw.rs` の `RedrawRequests::damage: bool` を `damage_since: Option<MonoTime>` にした。damage を付ける所(`redraw_committed`、`redraw_destroyed`、`redraw_scene`、`redraw_moved`)が `State` の時計(Runtime と同じ CLOCK_MONOTONIC)で最初の時刻を残す。TTY の `after_iteration` は head ごとに古い damage の時刻と新しいものの早い方を取る(作り直しかアニメーションのデバッグの場面だけの damage は `now`)。ネストは `is_some()` だけを見る。
  - 赤の試験: L2 `redraw::tests::the_damage_carries_the_time_of_its_first_commit`(赤はコンパイルの誤り。フィールドがまだなかった)、L3 GPU `tty::gpu_tests::frame_times::t_damage_is_when_the_commit_came`(dispatch の後 20 ms 待って `after_iteration`。直しの前は `t_damage` が dispatch の約 20.5 ms 後で、断言で落ちた)。
  - 残した端(レビュー役の気づき。直していない): 同じ iteration で、commit の後に同じ head の HDR の切り替えのフレームが出ると、次のフレームの `t_damage` が切り替えのフレームの始めより前になりうる。HDR の切り替えのときだけ。要れば、head の最新のフレームの始めより古い damage を捨てる。
- **C2-01**(A): `RebuildHost` に `fn now(&self) -> MonoTime`。`Recovery::run_pending(host, factory)` は `now` を受けず、作り直しの後に `guard.rebuilt(host.now(), …)` を呼ぶ。`OutputsRebuild::now` は `Runtime::now`。ネストの `rebuild_after_loss` は作り直しの後に読んだ `now` で見張りのタイマを張る。
  - 赤の試験: L0 `recovery::tests::the_watchdog_counts_from_the_end_of_the_rebuild`(偽の host の quiesce が 2 秒、シーンが 3 秒。直しの前は期限が 16 秒でなく 11 秒)。
- **C3-01**(B、とレビュー役の直し): `core/testkit/daemons/daemon.rs` の Drop は、leader が終わっていれば(`waitid(WEXITED|WNOHANG|WNOWAIT)`、刈らない)すぐ、そうでなければ group へ `killpg(SIGTERM)` の後、leader の終わりを `STOP_TIMEOUT`(2 秒)まで見て、残りの group へ SIGKILL を送り、leader を刈る。zombie の leader が group の id を持っている間は id は使い回されない。`waitid` が失敗したら(ほかで刈られた)group に signal しない。レビュー役が、試験の途中で終わった daemon(Drop の頭の `try_wait` が刈ってしまい、group に signal しなかった)の穴を見つけ、Drop の頭を刈らない `has_ended` にした。
  - 赤の試験: e2e `private_services::fixture_private_bus_ends_what_it_activated`(activate した `.service` が `sleep 600` を残す。`E2E_SMOKE` に入れた)、L0 `testkit::daemons::daemon::tests::dropping_a_daemon_ends_its_process_group`、レビュー役の `dropping_a_daemon_that_ended_ends_what_it_left`。
- **C3-02**(B、最小): `Sandbox::check` の doc に、`env_clear` の有無が見えないこと(`Command::new(..).envs(sandbox.env())` は通り、子は親の `WAYLAND_SOCKET` などを継ぐ)を書き、bare の試験の文言を「XDG のディレクトリを置かないコマンド」にした。
- **C3-03**(B): `PIPEWIRE_VARS` に `PIPEWIRE_CONFIG_DIR`。赤: Sandbox の外、相対の `pipewire`、runtime の中の symlink を通るパスを断る。`config/pipewire-test` は通す。
- **C3-04**(B): `testkit::addresses` は Sandbox の中の socket だけを受ける(`check_bus_address(sandbox, address)`、`check_pipewire_remote(sandbox, remote)`。絶対パスで `Sandbox::contains` を通るもの)。`AddressError::Real` を `Outside` に改めた。赤: `unix:path=/tmp/runtime-user/bus`、`/tmp/runtime-user/pipewire-0`、`{run}/../bus`、`/run/user/1000` を指す Sandbox の中の symlink。
- **C5-02**(C): `GenerationLoader.Entry` は generic の入口(generic のメソッドか generic の型のメソッド)と値型を返す入口を断る。`Load` の外へは `GenerationLoadException` だけが出る(壊れた画像は「the policy image could not be loaded」)。赤: `AGenerationThatDoesNotStartLeavesTheOneThatRuns` の GenericEntry、GenericTypeEntry、StructEntry の行、`AnImageThatIsNoAssemblyLeavesTheOneThatRuns`、`ASessionGoesOnAfterAGenerationThatDoesNotLoad`。
- **C5-03**(C): `[NoInlining] GenerationLoader.LetGo(AssemblyLoadContext)` を普通の Unload と失敗した読み込みの両方が通り、失敗した読み込みも放した数に入る。赤: `AGenerationThatDidNotLoadCountsAsHeldWhileItIs`、`GenerationsHeldThatDidNotLoadAskForARestart`(対照は ThrowsAsItStarts)。
- **C5-04**(C): `MarkerRules.TrialAbandoned(s, stillOnTrial)`、`PolicyMarkers.AbandonTrial(string?)`。`GenerationalPolicy.Activate` は `_trial?.Source.Hash` を渡す。仕分けを超えた直し: 試用の間に last-good を差し替えると pending が残り、その世代が落ちると放した世代を隔離した。`MarkerRules.Activated(hash, trusted)` で、信頼できる世代の起動は同じ 1 回の書き込みで pending を消す(ADR-023 の決定 8 の表)。赤: マーカーの表の行、`ASourceThatDoesNotStartDuringATrialLeavesTheTrialPending`(ThrowsAsItStarts と TooManyCallbacks。仕分けの案の ThrowsOnBindings は起動で投げない)、`TheLastGoodSwappedInDuringATrialEndsIt`。
- **C5-05**(C): 新しい `MarkerFile.cs`。印は 1 つの `state` ファイル(行 `running`、`pending`、`last-good`、`quarantined`、`crashes <hash> <n>`。知らない行は読み飛ばす)で、変えるたびに全体を書いて rename する。`last-good/<hash>/` の写しはそのまま。前の別々のファイルの形は読まない(M3-0 の中だけで、配っていない)。赤: `AChangeCutShortIsJudgedAsIfItEndedBeforeOrAfterIt`(表の 16 の遷移を書き込みの各途中で切り、次の起動の判定が前か後の状態のものと等しいこと。前の形で 16 のうち 9 が赤)。まず振る舞いを変えずに前の書き手を `MarkerFile` に移してから、1 つのファイルにした。
- **C4-04**(W2-C4): `crates/koke-render/examples/s7_hang.rs` に `const BUILD_ID`(`option_env!("KOKEWM_BUILD_ID")`。kokewm の `main.rs` と同じ形)と報告の最初の行 `s7-hang build=<id>`。`tty-run.sh` の事前の検査は `grep -q -a -F -- "$tree_id" "$HANG_TOOL"`(被験体と同じ。HANG の前に道具を走らせない)。ビルドの命令の文に `KOKEWM_BUILD_ID`。
  - 赤の試験: `tty_run_script::s7::the_hang_needs_the_trees_build_of_the_tool`(木の ID のない stand-in で FAIL、ある stand-in で ok、stand-in は呼ばれない)。
  - 道具そのものはビルドしていない(門はビルドしない。決まりで作業者もビルドしない)。S7 の準備で 1 回ビルドする(8 章の 4)。
- **C4-07**(W2-C4、とレビュー役の試験): `tty_report/device_loss.rs` の `Loss::problems(LossCause)`(作り直された、n が実行の中の順、outcome(注入は `idle`、ドライバは `lost-retired`)、`devices=1`、時計の行と head がある、各 head が作り直しの後に flip した、黒い時間が負でない)を S7 の判定と s7a-lost の新しい必須の行「each injected loss rebuilt cleanly (…)」が共有する。1 秒の目安は note のまま。時計のない s7a-lost は FAIL。
  - 赤の試験: `an_s7a_lost_run_needs_each_loss_cleanly_rebuilt`(devices=2、lost-retired、n の列 1,2,2,4,5、DP-2 が flip しない、時計なし)と、時計のない場合を FAIL に改めた `an_s7a_lost_run_needs_its_five_losses_rebuilt`。レビュー役が負の黒い時間の場合を足し、写しで検査を外して赤を見た(`target/m3-0/cp/red/C4-07-review/`)。
- **統合の文書**(C2-04、C6-01–06): m3-plan 3 の 5 の古い 3 か所に「ADR-021 の決定 6、7(Q2、Q3)が置き換えた」と今の振る舞い(C2-04)。X5 の `mutter-faces.json` から `interfaces` を外し、`x5.py` はその一覧を `private/mutter-interfaces.json`(`target/` の下)にだけ書き、README と ADR-001 の X5 の結果に一文(C6-01)。ADR-022 決定 20 に待つ activation の `along` の 3 つの穴と M4 の L2 の試験 3 つ(C6-02)。m3-plan 12.1(C6-03)。ADR-021 決定 1 の不変条件の文(C6-04)。m3-plan の Z2、Z3、Z13、Z14 の状態と波と CP の H1–H3(C6-05)。ADR-025 決定 1 の一文(C6-06)。ほかに、`docs/architecture.md` の check の項の「`HOME` と `XDG_RUNTIME_DIR` はユーザーのまま」の古い文を、門の環境(`gate-env.sh`)に合わせた(C4 の仕分けの気づき)。

### 5.3 赤の記録

`target/m3-0/cp/red/` の下: `C2-01/`、`C2-02-l2/`、`C2-02-tty/`、`C3-01/`、`C3-01-review/`、`C3-03/`、`C3-04/`、`C5-02/`、`C5-03/`、`C5-04/`、`C5-05/`、`C4-04/`、`C4-07/`、`C4-07-review/`。S7a の準備の赤は `target/m3-0/cp/s7a-prep-red/`。波 3 の赤は `target/m3-0/cp-r/red/` の `R-01/`、`R-03/`、`R-04/`、`C1-03/`、`C4-03/`、`C4-06/`、`C4-08/`(どれも 39e5aaa のコードに試験だけを足して落ちた出力。D の分は直しの後の緑も。C1-03 は `todo!()` の stub に対して落ちた)。

### 5.4 直しの波 3(R の後。D、E、F)

どれも 39e5aaa からの worktree(`target/wt-cpr-{D,E,F}`)。作業者ごとに別のレビュー役が差分、赤の記録、門のログを読み、3 つとも直しなしで受け入れた。

**D**(`cp-r/D.patch`。R-03、C4-08 = R-05、C4-06、C4-03):

- **R-03**(major。マージを止める): `tty_report/device_loss.rs` の黒い時間は `LossSpan`(ロストの `gpu lost`、その `gpu recovered`、次のロストの `gpu lost`)で、作り直しの後に描いたフレームのうち、次のロストより前にフリップしたものだけを数える。ロスト 4 の後に flip せずロスト 5 の後に flip した head は「did not flip after loss 4」になる。
  - 赤の試験: `an_s7a_lost_run_needs_each_loss_cleanly_rebuilt` の新しい行(`s7a_lost_rebuilt(idle, |head, n| head != "DP-2" || n != 4)` で「DP-2 did not flip after loss 4」。直しの前は合格した)。
- **C4-08**(= R-05): `tty-run.sh` の `end_record` が実行の終わりに `end.txt`(`end:` の時刻と `clock_line`)を書く。新しい `tty_report/clock.rs` の `RunClock::of(start, end)` は、2 つの行の realtime − monotonic が 20 ms を超えて食い違えば `ClockUnknown::Stepped`、行がなければ `NoStart` / `NoEnd` を返し、黒い時間は not known(s7a-lost は FAIL)。負の黒い時間は C4-07 のまま断る。`mono_ns` をログに足す案は採らない(6 章)。2 つの step が打ち消し合う場合は見えない(残した端)。
  - 赤の試験: `an_s7a_lost_run_needs_each_loss_cleanly_rebuilt` の 2 行(35 ms 先へ step した `end.txt`、`end.txt` なし。直しの前は合格した)、`tty_run_script::s7::the_end_file_holds_the_clock_line`(直しの前は `end_record` がない)。直しと一緒に `clock::tests::the_log_times_are_placed_only_when_the_start_and_the_end_agree`(±20 ms は置く、35 ms と後ろへの 2 秒は置かない)。
- **C4-06**: `start_losses` と `start_hang` は driver が自分で終わると終了コードを `lost-driver-exit` / `hang-driver-exit` に書き(終わりの前に実行が止めた driver は書かない)、`hang_driver` は道具の終了コードを `hang-tool-exit` に書く。`drivers_completed`(`driver_ends` の各行が 0)が通らなければ実行は通らず(`passed`)、要約がその行を出す。tty_report は `drivers::DriverEnd` で、s7a-lost に loss driver の 0 を、s7-hang に hang driver と道具の 0 を要求し(FAIL)、S7 の判定は道具が最後まで走らなかったか 0 以外で終わったことを「loss: none」の前に理由に出す。
  - 赤の試験: `tty_run_script::s7::a_run_passes_only_when_its_drivers_did_their_part`、`s7a_lost_injects_five_times_forty_seconds_apart` と `the_hang_driver_runs_the_tool_once_with_its_confirmations`(状態のファイル)、`tty_report::device_loss::tests::an_s7a_lost_run_needs_its_loss_driver_to_have_done_its_part`、`the_hang_run_needs_the_tool_to_have_run`。
- **C4-03**: `hang_driver` は道具を背景で走らせ、その `timeout`(道具の process group の頭)の PID と開始の時刻(`/proc/<pid>/stat` の 22 番目。`process_start`)を `hang-tool.pid` に書いて待つ。`stop_hang <dir>` は名前の `pkill` をやめ、driver を `end_helper` で止めた後、残った道具をその PID が同じ開始の時刻のプロセスのときだけ TERM する(`timeout` が道具に渡す)。
  - 赤の試験: `tty_run_script::s7::stopping_the_hang_ends_only_the_tool_its_driver_started`(driver が KILL された後に道具が残る。直しの前は残った。試験の `pkill` は `-x` を断る stand-in で、名前で止める呼び出しは本物の pkill に届かない。PID のファイルが開始の時刻の違う他のプロセスを指すときは触らない)。
- この直しの後、`end.txt` と `lost-driver-exit` のない前の実行のディレクトリの s7a-lost は FAIL になる(S7a はまだ回していないので、捨てるものはない)。s7-hang を hang の窓の done の前に終えると `hang-driver-exit` がなく FAIL(実行の文は done を待てと言う)。

**E**(`cp-r/E.patch`。R-01、R-04):

- **R-01**: `core/testkit/daemons/daemon.rs` の `Daemon::start` は socket を待つ間、刈らない `has_ended`(`waitid` の `WNOWAIT`)で leader の終わりを見る。終わっていれば `Daemon::end_group`(group へ TERM、`STOP_TIMEOUT` まで待ち、KILL、刈る。Drop と共通)を呼び、刈った status で `DaemonError::Ended` を返す。leader は group に signal する間も zombie なので、group の id は使い回されない。刈った後の Drop は `has_ended` が ECHILD になり、std の `Child` が持つ status を聞くだけ(2 度は signal しない)。
  - 赤の試験: L0 `testkit::daemons::daemon::tests::a_daemon_that_ends_at_its_start_leaves_nothing`(直しの前は「the child … outlives the start」)。
- **R-04**: `scripts/desktop-fingerprint.sh` は、`XDG_RUNTIME_DIR` が絶対で、`.` と `..` を名前だけで解いた(`realpath -m -s`)後に試験の実行時ディレクトリ(既定は本体の作業木の `target/`、`--test-runtimes DIR`)の下にあるプロセスだけを外す。ほかはすべて指紋に残る。標準エラーの行は「left out N processes of the tests' runtime directories under DIR/: …」。
  - 赤の試験: 4.7 の R-04 の行。39e5aaa の 21 の試験のうち 20 が赤だったが、多くは新しい引数を知らないためで、欠陥そのものの証は `red/R-04/old-script-hides-other-runtimes.txt`(39e5aaa のスクリプトがフィクスチャの Xwayland 803(`/tmp/kokewm-sandbox-x/rt`)と pipewire-pulse 804(`/run/user/1000/kokewm-test`)を外す)。
  - 作業者は GPU の門 `check-gpu.sh -p kokewm private_services`(4/4)を新しいスクリプトの前後の指紋で挟んだ(同じ、29 行)。

**F**(`cp-r/F.patch`。C1-03):

- `crates/koke-render/src/hang.rs` の `HangOutcome { NotSubmitted, Ended, NotEnded, WaitFailed }`(`of_wait(&Result<bool, E>)`、`name()`、`exit_code()`)。終了コードは ended 0、not-submitted 3、not-ended 4、wait-failed 5 で、前からの 1(パスの前の失敗)、2(断り)、外側の `timeout` の 124 / 137 と重ならない。例 `s7_hang` は最後に `result=<name>` の 1 行を出し、その終了コードで終わる。7.5 秒より前に終わったパスの警告は `Ended` のときだけ。`HANG` は 20 秒のまま(C1-04 はユーザーの決定)。
  - 赤の試験: L0 `hang::tests::only_an_ended_pass_exits_with_zero`(`todo!()` の stub に対して赤。`check.sh` の単体の試験で走る)。
  - 道具はビルドも実行もしていない(`cargo clippy -p koke-render --features s7-hang,gpu-tests --all-targets` で型だけを見た)。作業者は `check-gpu.sh -p koke-render`(187 passed、4 skipped)を指紋で挟んだ(同じ)。
  - tty-run.sh の要約の「the tool ended with N」がそのまま終わり方を分ける。C4-06 の後は、0 でない道具の終わりは s7-hang を FAIL にする。

### 5.5 閉じの波(CP-M3-0 の決定の後)

2026-10-10 のユーザーの CP-M3-0 の決定(「全部おすすめで」。C1-04 は (a))の後、6ab8dbd から。

**render**(`close/render.patch`。C1-04、R2-03、C1-05):

- **C1-04**: hang のパスの長さは `crates/koke-render/src/hang.rs` の `HANG_PASS`(15 秒)の 1 か所で、例 `s7_hang` の `HANG`(20 秒)は消した。7.5 秒のプリエンプトの時間切れも `hang::RESET_AFTER` に移した(例の警告が使う)。15 秒はその 2 倍で、シェーダの上限(公称で約 26 秒)より短い。`s7_hang.rs` の doc と m3-plan 7.2 の 2 か所を 15 秒に改めた(`hang.rs`、`tty-run.sh` の文、ADR-021 はもともと 15 秒)。
  - 赤の試験: L0 `hang::tests::the_hang_pass_is_the_approved_15_s`(`HANG_PASS` を前の値 20 秒のまま移して赤)。
- **R2-03**: `hang::run_pass(submit, wait, out)` が hang のパスの submit と待ち(closure)、submit の失敗の `submit: <誤り>` の行と `result=<name>` の行(書き出し先)、終了コード(`ExitCode`)を持つ。例の `run` はそれを返し、`main` はその返り値で終わる。fence の時間、7.5 秒より前の警告、デバイスの状態の行は例の wait の closure が出す(出力は前と同じ)。
  - 赤の試験: L0 `hang::tests::a_pass_that_was_not_submitted_ends_the_tool_with_3`(wait は呼ばれない)と `the_wait_for_the_pass_decides_the_tools_end`(`Ok(true)`、`Ok(false)`、`Err` が 0、4、5 と `result=` の行。wait は submit の返した fence を受ける)。赤は、行は正しく書くが C1-03 の前と同じく終了コードがいつも 0 の `run_pass` に対して(Codex の言う `ExitCode::SUCCESS` への戻りを捕まえる)。
  - 道具はビルドも実行もしていない(`cargo clippy -p koke-render --all-targets --features s7-hang,gpu-tests` で型だけを見た)。
- **C1-05**: koke-resource の `Tracked::move_to(key)` は、同じバイト数のまま別のキーに数え直す。台帳の `transfer` が新しいキーへの加算と古いキーからの減算を 1 回のゲートの書き込みの中で行うので、snapshot は両方に数えた値もどちらにもない値も見ない(加算が先なので overflow の panic では何も変わらない。2026-10-10 の注: これは別のキーのときだけ正しく、同じキーへの `move_to` は `u64::MAX` の近くで panic した。CP-M3-1a の D1-3 で、同じキーなら何もしないように直した。`docs/design/cp-m3-1a-review.md`)。koke-gpu の `Block::count_as` はそれを使う。
  - 赤の試験: L0 `census::tests::a_snapshot_never_sees_a_moved_resource_in_both_kinds`(加算と減算の間の止まる点 `BetweenKinds` で覗く)。赤は、直す前の `count_as` と同じ順(新しいキーの `track_bytes` の後に古いハンドルを落とす)の `move_to` に対して、snapshot が両方のキーに 1 件 7 バイトを見た。
- 門(作業木 `target/wt-close-render`、ログは `target/m3-0/close/render-logs/`): `check.sh` は 2921 passed、1 failed で、落ちたのは `u4_session_script::the_summary_warns_when_the_managers_environment_cannot_be_read_after_the_run` だけ(作業木のパスでは試験の socket のパスが 128 バイトで `SUN_LEN` を超える。本体の作業木では 105 バイト。この直しは触れていない)。その試験だけを外して `check.sh` の残りの段(e2e の純粋な試験 318、fmt、clippy 2 回、check-deps、check-forbidden、check-spdx、patch、shellcheck)を回し、緑(`check-rest.log`)。`check-gpu.sh -p koke-gpu -p koke-render` は 421 passed(6 skipped)で、前後の `desktop-fingerprint.sh` は同じ(29 行、unchanged)。例は `cargo clippy -p koke-render --all-targets --features s7-hang,gpu-tests -- -D warnings` で型だけを見た。

**scripts**(`close/scripts.patch`。C4-01、C4-09、C4-10、R2-01、R2-02。6ab8dbd からの worktree `target/wt-close-scripts`)。どれも赤の試験を先に書き、直しの前の失敗を `target/m3-0/close/red/<ID>/red.log` に残した。GPU は使っていない。

- **R2-01**: `tty-run.sh` の `stop_hang` は、残った道具を新しい `term_recorded PID START` で止める。python3(`clock_line` と同じ)が `os.pidfd_open` で pidfd を開き、その後で `/proc/<pid>/stat` の開始の時刻(最後の `) ` の後の 20 番目。`process_start` と同じ)を照らし、同じときだけ `signal.pidfd_send_signal` で TERM する。照らした後に終わったプロセスには、その pidfd からは届かない(後で同じ PID を得たプロセスにも)。プロセスがもうない、または PID が別のプロセスのものなら何もしない。pidfd が開けないか signal を運べなければ番号に戻さず、`hang.log` に「could not stop the tool (PID …)」、標準エラーに「could not stop the GPU hang tool」と書く(道具は残る)。
  - 赤の試験: `tty_run_script::s7::stopping_the_hang_signals_only_through_a_pidfd`。試験は `PYTHONPATH` の `sitecustomize` で python3 の段の間に入る: 照らした後、送る前に対象を終わらせて刈られるのを待つ(`ends-between`)、pidfd を開けなくする(`no-pidfd`)、signal を運べなくする(`no-send`)。どの場合も `kill` に対象の PID が渡らないこと(直しの前は `kill -TERM <PID>` が渡った)、前者では送る前に終わったこと、後の 2 つでは止められなかったと書き、対象が残ることを見る。
- **R2-02**: `desktop-fingerprint.sh` は実機の読み取り(`--root` なし)で、基準(`--test-runtimes` か既定の `target/`)とプロセスの `XDG_RUNTIME_DIR` を両方 `realpath -e` で解き、解いたパスが解いた基準の下(`"$test_runtimes"/?*`)のときだけ外す。解けないプロセスのパスは残す。基準が解けなければ指紋を作らない(終了コード 2)。`--root` の記録は前と同じく名前だけで解く(`realpath -m -s`)。
  - 赤の試験: `desktop_fingerprint::live_runtime_dirs_are_compared_as_the_system_resolves_them`。試験の artifacts の下に本物の symlink を作り、試験が起こした WirePlumber の名のプロセス(標準入力を待つだけのシェル)を実機の `/proc` で読む(バスと systemd への問いは前の試験と同じ stand-in。`/proc` と `/tmp` は読むだけ)。外を指す link(残す)、外から中を指す link(外す)、link の後の `..`(link の先で解く。残す)、解けないパス(残す)、基準の下の実のパス(外す)、基準そのもの(残す)を、基準を実のパスと symlink の 2 通りで見る。`--root` では同じパスが名前だけで解かれることも見る。6 章の「R-04 の端」を書き直した。試験の stand-in は試験の間(1 秒に満たない)実機の `/proc` にあり、解けないパスのものは同じ時に取った本物の指紋(GPU の実行の前後)にも `process wireplumber <PID>` として残る。その行は、PID が試験の後にはもうないことで試験のものとわかる。
- **C4-01**: `gate-env.sh` は `target/gate-run` が symlink か、自分の持つディレクトリでない(別の種類のファイル、`-O` でない)とき、`bus` が symlink かソケットでないときに、何も作らず、変えず、消さずに断る(`gate-env: refuses …`、source は 1 で返り、門は止まる)。
  - 赤の試験: `gate_scripts::the_gate_env_refuses_a_symlinked_runtime_dir_or_bus`(gate-run が symlink とファイル、bus が symlink とディレクトリ。直しの前は symlink の先を 0700 にし、その先の `bus` を消した)。
- **C4-09**: `check.sh` は引数を取らない。s7-hang を名指す引数は前のとおりの文で断り、ほかのどの引数も `usage: scripts/check.sh (no arguments); refuses '…'` で 2 で終わる(cargo の前)。
  - 赤の試験: `gate_scripts::check_refuses_any_argument`(`--all-features`、`-p koke-render`、`nested_`、空の引数)。
- **C4-10**: `check-spdx.sh` は先頭 5 行のどれかが、行全体でタグの行のとき(コメントの始まり `//`、`//!`、`///`、`#`、`/*`、`*`、`<!--`、タグ、英数字で始まる空でない式、あればコメントの終わり)だけ通す。空のタグ、空白かコメントの終わりだけのタグ、文字列の中やコードの後のタグは落ちる。ワークスペースの 762 のタグの行(`//` 730、`#` 21、`<!-- -->` 11)はどれもこの形。
  - 赤の試験: `spdx_tags::the_check_takes_only_a_tag_line_with_an_expression`。
- 門: 作業木で `scripts/check.sh`(ログは `target/m3-0/close/scripts-logs/check.log` と `check-rest.log`)。ワークスペースの試験と drm-ffi は緑、e2e の crate の純粋な試験は 323 passed、1 failed: `u4_session_script::the_summary_warns_when_the_managers_environment_cannot_be_read_after_the_run` のバスの stand-in のソケットのパスが、この作業木の長い名前(`target/wt-close-scripts/target/e2e-artifacts/…/rt/bus`、109 バイト)で `sun_path` を超えた(この差分は触っていない。本体の作業木では 85 バイト)。門はそこで止まるので、残りの段(fmt、clippy 2 回、check-deps、check-forbidden、check-spdx、patch、`bash -n`、shellcheck)を同じ門の環境で回し、すべて緑(`check-rest.log`)。

## 6. 直していないもの

マージを止めないもの。M3 の項目は m3-plan に足さず、ここを正とする(M3 の各段の前にここを読む)。

| ID | 重さ | 扱い | いつ |
|---|---|---|---|
| C1-01 | minor | 記録だけ(Smithay の README の残した端) | M3 以降の Smithay の上げで upstream の explicit sync が変われば見直す |
| C3-02 の残り | minor | `SandboxCommand`(型で継承を防ぐ) | M3 の P 段で専用のバスを増やす前 |
| C4-02 | minor | 門で死んだ system bus のアドレス、`DBUS_STARTER_ADDRESS` を外す | M3 の R3(logind)より前 |
| C5-01 | minor | 起動時に SDK の画像と MVID をそろえる(ADR-023 決定 10 の既知の差) | M3 の H2 の残り |
| C5-06 | minor | SDK の一覧を写す(ADR-023 決定 2 の既知の差) | M3 の SDK の API の確定(3 の 50) |
| C2-03 | 取り下げ | `crates/kokectl/src/print.rs` のコメントに式を書く(任意) | 任意 |
| C2-02 の端 | (レビュー役の気づき) | HDR の切り替えのフレームの後の `t_damage` | 要れば M3 |
| R-04 の端 | (残した端) | `target/` の下に漏れた試験の daemon は指紋に見えない(R-01 の `Daemon` が group ごと終わらせるのに頼る)。実機の読み取りは基準とプロセスの `XDG_RUNTIME_DIR` を両方 `realpath -e` で解いて比べる(R2-02 の直し)ので、symlink はどちらの向きにも差を作らない: `target/` の下から外を指す link を通るプロセスは残り、外から中を指す link を通るものは外れる。解けないパス(消えたディレクトリ、別の mount namespace のパス)のプロセスは残り、偽の差の側に出る(この機械の試験の daemon は自分のディレクトリを消す前に終わる)。`--root` の記録は名前だけで解く(記録の機械の symlink は読めない) | 記録だけ |
| C1-03 の端 | (レビュー役の気づき) | 7.5 秒より前に自分で終わったパス(リセットは起きえない)も `ended`(0)で、警告の行だけ | 閉じの波では直していない。要れば S7 の前に |
| C4-08 の端 | (残した端) | 実行の途中の 2 つの step が打ち消し合うと見えない | 記録だけ |
| churn の flake | (閉じの波の統合の門の気づき。7.3) | koke-gpu の GPU の試験 `churn_import_upload_draw_drop_returns_to_baseline` は、温め(8 回)の後の基準と比べて idle の staging(`gpu.buffer.staging_idle`)が 2 から 3 に増えて 1 回落ちた(回し直しは緑)。待たない反復では submit が 2 つ飛んでいて、GPU が遅いと完了していない staging を使い回せず 3 本目を作る。idle の列は上限(4 本)まで残るので、数は GPU の速さに依る(推測。ユーザーのデスクトップが同じ GPU で重かった時)。閉じの波の C1-05 は数え直しの順だけを変え、数は変えない | 要れば M3。温めで列を上限まで満たすか、基準から idle の staging を外す |

- C4 の S7 の前の分(C1-03、C4-03、C4-06、C4-08)は直しの波 3 で直した(5.4。C4-08 の Codex の案の `mono_ns` を足す形は `core/app/recovery.rs` と固定のログの行を変えるので採らず、`end.txt` の時計の行で見た)。
- R2 の 3 件(4.8)は波 3 の直しに残った端で、どれもマージを止めない。S7 の道具、s7-hang の実行、指紋に当たるので、C1-04 の決定(8 章の 1。2026-10-10 に (a))の後、S7 の前に 1 つの小さな波で直す(C1-03 の端も要ればそこで)。R2 の 3 件と C1-04、C1-05 は、C4 のスクリプトの小さな直し(C4-01、C4-09、C4-10)と一緒に CP-M3-0 の閉じの波で直した(5.5)。

## 7. 統合と門(2026-10-10)

### 7.1 最初の統合(39e5aaa)

- **当て方**: 本体の作業木(`m3`、5b530af で clean)で、`git apply --3way --binary` を s7a-prep、A、B、C、W2-C4 の順に。各差分は作業木の index(`git diff --cached --binary 5b530af`)とバイトで同じことを先に確かめた。
- **ぶつかったところ**(どちらも両方の意図を残した):
  - `docs/design/m3-plan.md` 7.1(s7a-prep と A): s7a-prep の「S7a の準備」の段落を残し、A の Z14 の headless の基準線の注(C2-02 の後は取り直し)を同じ段落に足した。
  - `crates/kokewm/tests/e2e/tty_run_script/s7.rs`(s7a-prep と W2-C4): 同じ試験の後に両方が試験を足した。両方を並べた。
  - `git apply` は index の衝突のある差分を丸ごと断るので、B と W2-C4 は A の衝突を解いて `git add` してから当て直した。
- **確かめ**: 1 つの差分だけが触るファイルは、作業木のファイルとバイトで同じ。複数が触る 4 つ(`docs/architecture.md`、`docs/design/m3-plan.md`、`s7.rs`、`scripts/tty-run.sh`)は、5b530af から作業木の版を順に `git merge-file` した結果と比べ、違いは上の衝突の解き方だけ。
- **門**(本体の作業木。ログは `target/m3-0/cp/integ/`):
  - `scripts/check.sh`: 緑(`check.log`。60 の試験の結果の行、2908 passed、0 failed。kokewm-core の lib 1867、e2e の crate の純粋な試験 311。fmt、clippy 2 回、check-deps、check-forbidden、check-spdx、patch、shellcheck)。
  - `scripts/check-cs.sh`: 緑(`check-cs.log`。C# 238/238、生成物の一致、オフラインの restore、既定のホストとの kokewm-core と koke-policy の試験)。
  - `scripts/check-gpu.sh --tier full`: 緑(`check-gpu-full.log`。GPU と core の試験 2549 passed(15 skipped)、e2e 387 passed(11 skipped。新しい `fixture_private_bus_ends_what_it_activated` を含む)、full の段の重い ignored の試験 4 passed(`nested_acceptance_clients_churn_gles2`、`_vulkan`、`nested_device_lost_during_an_ime_restart`、`fixture_xdp_gnome_contract`)。落ちた試験はなく、回し直しは要らなかった。前に `target/locks/no-gpu` はなく、kokewm と kokewm-reap は走っていなかった)。
  - `desktop-fingerprint.sh`: 前後で同じ(`fp-before.txt`、`fp-after.txt` は 29 行でバイトまで同じ、`fp-compare.txt`: unchanged)。後に `sleep 600` の残りもない。
- 統合の文書の直し(5.2 の最後)はコードを変えないので、門の後に入れたものも門の結果に影響しない(`docs/` の散文は check-spdx の範囲の外で、`docs/research/evidence/` も同じ)。

### 7.2 波 3 の統合

- **当て方**: 本体の作業木(`m3`、39e5aaa で clean)で、`git apply --3way --binary` を E、F、D の順に。各差分は作業木の index(`git diff --cached --binary 39e5aaa`)とバイトで同じことを先に確かめた。
- **ぶつかったところ**(どれも両方の意図を残した):
  - `docs/design/m3-codex-review.md` の 0 章の「直していないもの」と 6 章の表の後の注(F と D): どちらも 3 つの直しを合わせた文に書き直した。
  - `docs/design/m3-plan.md` 7.2(F と D): 道具の項は F の(`result=` と終了コード)、tty-run.sh の s7-hang の項は D の(`hang-tool.pid`、`hang-tool-exit`、`hang-driver-exit`、`stop_hang`)。
  - `docs/architecture.md`(E と D)は自動で合わさった。
- **確かめ**: 1 つの差分だけが触るファイルは、作業木のファイルとバイトで同じ。複数が触る 3 つの文書は、39e5aaa から作業木の版を E、F、D の順に `git merge-file` した結果と比べ、違いは上の衝突の解き方だけ。その後、統合でこの記録(R の回、波 3、数、マージの条件)と m3-plan(冒頭の追記、12.1 の 11)を改めた。
- **門**(本体の作業木、既定の `target/`。ログは `target/m3-0/cp-r/integ/`):
  - `scripts/check.sh`: 緑(`check.log`。60 の試験の結果の行、2918 passed、0 failed。kokewm-core の lib 1868(ignored 6)、e2e の crate の純粋な試験 319(ignored 2)。fmt、clippy 2 回、check-deps、check-forbidden、check-spdx、patch、shellcheck)。
  - `scripts/check-cs.sh`: 緑(`check-cs.log`。C# 238/238)。
  - `scripts/check-gpu.sh --tier full`: 緑(`check-gpu-full.log`。GPU と core の試験 2551 passed(15 skipped)、e2e 395 passed(11 skipped)、full の段の重い ignored の試験 4 passed(`nested_acceptance_clients_churn_gles2`、`_vulkan`、`nested_device_lost_during_an_ime_restart`、`fixture_xdp_gnome_contract`)。落ちた試験はなく、回し直しは要らなかった。前に `target/locks/no-gpu` はなく、kokewm と kokewm-reap は走っていなかった)。
  - `desktop-fingerprint.sh`(E の後の新しいスクリプトで、ユーザーの環境のまま): 前後で同じ(`fp-before.txt`、`fp-after.txt` は 29 行でバイトまで同じ、`--compare` は unchanged。どちらも外したプロセスは 0)。前の統合の `fp-after.txt` ともバイトで同じ。後に `sleep 600` の残りもない。
- 記録と m3-plan の統合の直しは `check.sh` の後に入れたが、散文だけでコードを変えない。
- 356adab はこの作業木をコミットしたもの(コミットのコードのファイルの最後の書き込みは門の前の 04:22 で、その後に変わったのは `docs/design/` の 2 つの文書だけ)。マージの条件 4 の HEAD の門はこの結果で満たす。R2 の記録(4.8。この文書と m3-plan)も文書だけなので、門は回し直していない。

### 7.3 閉じの波の統合

- **当て方**: 本体の作業木(`m3`、6ab8dbd で clean)で、`git apply --3way --binary` を docs、render、scripts の順に。各差分は作業木の index(`git diff --cached --binary 6ab8dbd`)とバイトで同じことを先に確かめた。
- **ぶつかったところ**(どれも両方の意図を残した):
  - `docs/design/m3-plan.md` 12.1(docs と render): docs の決定の【】を残し、8 に render の直し(`hang::HANG_PASS` と試験)を足した。7.2 の道具と s7-hang の実行の項(render と scripts): 道具は render の(15 秒、`run_pass`)、実行の `stop_hang` に scripts の pidfd の文を足した。
  - `docs/design/m3-codex-review.md`(docs、render、scripts): 0 章の要約、4.8 の表(R2-01、R2-02 は scripts の、R2-03 は render の状態)、5.5(render と scripts を 1 つの節に)、6 章の表と注、8 章、10 章。そのうえで、統合でこの節、0 章、3 章、6 章、8 章、10 章を書き直した。
  - `docs/architecture.md`(render と scripts): s7-hang の項は render の、門の項に scripts の C4-09 の文を足した。
- **確かめ**: 1 つの差分だけが触るファイル(26。全部で 30)は、作業木のファイルとバイトで同じ。複数が触る 4 つ(ADR-001、`docs/architecture.md`、m3-plan、この記録)は、6ab8dbd から作業木の版を順に `git merge-file` した結果と比べ、ADR-001 は同じ、ほかの違いは上の衝突の解き方と統合の書き足しだけ。その後、統合で m3-plan(冒頭の追記、Z14 の行、7.1 の取り直し、7.2、12.1、流れ(波))、ADR-021 の追記の 4、この記録を改めた。
- **門**(本体の作業木、既定の `target/`。ログは `target/m3-0/close/integ/`):
  - `scripts/check.sh`: 緑(`check.log`。60 の試験の結果の行、2927 passed、0 failed、ignored 9。kokewm-core の lib 1868、e2e の crate の純粋な試験 324。fmt、clippy 2 回、check-deps、check-forbidden、check-spdx、patch、shellcheck)。作業木では socket のパスが長くて落ちた `u4_session_script::the_summary_warns_when_the_managers_environment_cannot_be_read_after_the_run` も、ここでは通った。
  - `scripts/check-cs.sh`: 緑(`check-cs.log`。C# 238/238)。
  - `scripts/check-gpu.sh --tier full`: 1 回目(`check-gpu-full-1.log`)は GPU と core の段で `koke-gpu::gpu_tests churn_import_upload_draw_drop_returns_to_baseline` が落ち(idle の staging が 2 から 3。6 章の「churn の flake」)、残りの 332 は回らなかった。その試験だけを 1 回回し直して緑(`rerun-churn.log`)なので flake と見た。全部を回し直して緑(`check-gpu-full.log`。GPU と core の試験 2554 passed(15 skipped)、e2e 400 passed(11 skipped)、full の段の重い ignored の試験 4 passed(`nested_acceptance_clients_churn_gles2`、`_vulkan`、`nested_device_lost_during_an_ime_restart`、`fixture_xdp_gnome_contract`))。どの GPU の実行の前にも `target/locks/no-gpu` はなく、kokewm と kokewm-reap は走っていなかった。
  - `desktop-fingerprint.sh`(ユーザーの環境のまま): 門の前(`fp-before.txt`)、1 回目の後(`fp-after-fail.txt`)、回し直しの前後(`fp-before-rerun.txt`、`fp-after-rerun.txt`)、2 回目の後(`fp-after.txt`)の 5 つは 29 行でバイトまで同じ、`--compare` は unchanged、外したプロセスは 0。波 3 の統合の `fp-after.txt` ともバイトで同じ。後に `sleep 600` の残りもない。
  - 例 `s7_hang` は `cargo clippy --offline -p koke-render --all-targets --features s7-hang,gpu-tests -- -D warnings` で型だけを見た(緑、`clippy-example.log`)。ビルドも実行もしていない。
- この統合の文書の書き足しは `check.sh` の後で、散文だけ(`check-spdx.sh` と `git diff --check` は書き足しの後にも緑)。

## 8. ユーザーに決めてほしいこと

2026-10-10 にユーザーが答えた:「全部おすすめで」。各項の【】が決定と、それを入れた所。

1. **C1-04(s7-hang の道具の時間)**: 承認した条件(m3-plan 決めること 3、7.2 の R4)は「15 秒で自分で終わるループ」だが、道具は約 20 秒を狙い、シェーダの上限は公称で約 26 秒。(a) 道具の `HANG` を 15 秒にする(7.5 秒のプリエンプトの時間切れの 2 倍で、道 A のリセットにも足りる。条件の文は変えない)、(b) 20 秒のままにし、`hang.rs`、`tty-run.sh` の文、ADR-021 の 3 か所、m3-plan の 5 か所を「約 20 秒(上限は公称で約 26 秒)」に改める。【推奨: (a)】決めた後、S7 の前に R2 の 3 件(4.8、6 章)と一緒に直す。【(a)(2026-10-10)。道具の `HANG` を 15 秒にする。m3-plan 7.2 の条件の文と ADR-021 は変えない(15 秒のまま。7.2 と ADR-021 の追記「CP-M3-0 での確定」の 4 に決定を書いた)。道具の直しは、S7 の前に R2-01–R2-03 と一緒に別の作業で。閉じの波で直した(5.5)】
2. **Z14 の基準線の取り直し**: C2-02 は `t_damage` と late-commit の分けに届くので、`#[ignore]` の `app::tty::gpu_tests::baseline::headless_baseline` を取り直す許し(m3-plan 2.1 の 9、7.1。GPU で 50 秒を 3 回)。【許した(2026-10-10)。取り直した(2026-10-10): kokeWM の取りこぼしは 7190、7196、7173 のうち 8、4、26(前は 1、1、0)、late-commit は 0。GPU の時間は前と同じで、数の増えは同じ機械と GPU のユーザーのデスクトップの負荷と読む(推測)。C2-02 は取りこぼしを原因の間で動かしていない。m3-plan 7.1 と Z14 の行】
3. **マージ**: R は済み、確かな major の R-03 は波 3 で直した(4.7、5.4)。R2(39e5aaa..356adab)も済み、確かな critical / major はない(4.8)。マージの条件 1–6 は満たした(3 章)。`main` への `git merge --ff-only m3` の承認を聞く。【承認された(2026-10-10)。`main` を `git merge --ff-only m3` で 6ab8dbd に進めた(R2 の記録のコミットの後。`main` = `m3` = 6ab8dbd)】
4. **s7_hang の 1 回のビルド**: C4-04 の後の道具はまだビルドしていない。S7 の準備で、事前の検査が出すコマンド(`KOKEWM_BUILD_ID` つき)でユーザーがビルドする(門はビルドしない)。【変わらない。C1-04 の (a) の道具の直しの後に、S7 の準備でビルドする。直しは閉じの波で入った(5.5)ので、次のビルドは 15 秒の道具】
5. **C6-01 の前の版の履歴**: 外した `interfaces` の一覧は、`m3` の 8bab43e(`main` にはまだない)の `mutter-faces.json` に残る。この直しは今の木から外すだけで、履歴は書き換えない。`git merge --ff-only m3` は 8bab43e ごと `main` に入れる。履歴からも外すなら、マージの前に `m3` を書き換える(ユーザーの判断。推奨は書き換えない: 名前と型の一覧で、XML も doc の文も入っていない)。【書き換えない(2026-10-10)。8bab43e は 6ab8dbd への早送りで `main` の履歴にも入った。ADR-001 の追記「CP-M3-0 でのユーザーの決定」の 2】
6. CP-M3-0 で確かめること(ADR-021、ADR-025 の確定、staging の上限、Screenshot の書き先、取らないバス名、portal の起動し直し、Z2 の超過、Z13)は m3-plan 12.1。【すべて推奨どおり(2026-10-10)。ADR-021 と ADR-025 は承認済み、ほかの ADR のステータスで「CP-M3-0 で確定する」とした M3-0 の追記も確定した。staging の上限は今の値。X5 の結果は m3-plan 3 の 16、3 の 46、4.4、P7 の行の文にした。各項は m3-plan 12.1 の【】】

## 9. 最初の実行で完了しなかった束

| 束 | `.md` | `.err` | 終わり |
|---|---|---|---|
| C1 | 0 バイト | 3,551 バイト。起動の見出し、依頼、設定の警告、MCP の転送の誤り 3 行 | 10-09 23:34:57(起動の約 3 秒後) |
| C4 | 0 バイト | 3,544 バイト。同じ形 | 10-09 23:35:15 |
| C6 | 0 バイト | 3,819 バイト。同じ形に段取りの 1 文 | 10-09 23:39:05 |

- どの `.err` にも上限の文、`tokens used` の行、終了の印はなかった。ほかの束が 2–3 本走っている間に始めて数秒で終わったので、同時の実行の数による上限か起動の直後の異常終了が疑わしい(推測)。MCP の誤りは完了した束にも出ていた。
- 回し直し(10-10)は 1 本ずつ、同じ依頼文と `--sandbox read-only` で回し、終了コードを `C<n>.exit` に残した。3 つとも完了した。

## 10. 次

済んだもの(2026-10-10):

1. R2 の記録のコミット(6ab8dbd。`m3` に)。
2. 8 章の決定(C1-04 は (a)、Z14 の取り直しの許し、C6-01 の履歴は書き換えない)と m3-plan 12.1(すべて推奨どおり)。文書に入れた: ADR-021 と ADR-025 の承認、ほかの ADR の M3-0 の追記の確定、m3-plan の 3 の 16、3 の 46、4.4、5 章の Z2、Z4、Z13、P7 の行、7.1、7.2、12.1、ADR-001 の履歴の注。
3. `main` へのマージ(`git merge --ff-only m3`。`main` = 6ab8dbd)。
4. 閉じの波(5.5、7.3): C1-04 の (a)(道具のパスは `hang::HANG_PASS` の 15 秒)、R2-01–R2-03、C1-05、C4-01、C4-09、C4-10。
5. Z14 の `headless_baseline` の取り直し(m3-plan 7.1)。

これから:

1. 閉じの波のコミット(`m3` に。直前にユーザーに gpg-agent の準備を頼む)。
2. S7a(`scripts/tty-run.sh s7a`。ユーザーの TTY のセッション。m3-plan 7.1。S7a の準備の「開いていること」の 3 つはそのとき決める)。
3. 波 2(CP-M3-0 の直後から。S7a を待たない。m3-plan 流れ(波))。
4. S7 の前: s7_hang をユーザーがビルドする(8 章の 4。15 秒の道具)。C1-03 の端(6 章)は要ればそこで。
5. 次の `main` へのマージの前: 6ab8dbd からの差分(閉じの波を含む)を Codex の見直しに出す(3 章)。
6. M3 の各段の前に 6 章の表を読む(C1-01、C3-02 の残り、C4-02、C5-01、C5-06)。
