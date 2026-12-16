# M6 の完了条件と試験の対応(付録 C の案)

m6-plan(第 1 版)の付録 C(2.1 の条件ごとに `条件 ID → 試験の名 → 層 → oracle → 証拠`。3 の 55、PR-25)を、5c089bc の試験の置き場と名の付け方に照らして詰めた案。CP-M6-0(A3)で確定し、計画の付録 C をこの表で置き換える(計画の付録 C の頭の注)。

- 作成: 2026-10-22(M6 の波 0 の作業者 W0C。m6-plan 5 章の波 0 の作業者 4 の分)。ブランチ `m3`、5c089bc の上の作業木 `target/wt-m6-wave0-W0C`。文書だけ。判断は `judgment-log.md` の 60 章(作業者 W0C の節)。
- 状態: 案。試験の名はどれも案で、実装で変われば、この表を同じコミットで改める(計画の付録 C の規則)。注(2026-10-23、A3): **確定**。1 章の表(C-01–C-37)は計画の付録 C に写し、計画の C-38–C-50 と A3 の C-51、C-52 と 1 つの表にした。表はこれから計画の付録 C だけが持つ(2 つの写しをずらさないため)。この文書は理由(0 章)、計画の第 1 版からの改め(2 章)、名の実在の検べ(3 章)を持つ。判断は judgment-log 64 章。
- 層: L0 = `scripts/check.sh` の純粋な試験(crate の `#[cfg(test)]` と `tests/`)、L2 = `check.sh` の Fixture の試験(`#[cfg(all(test, feature = "testkit"))]`、`KC/testkit/fixture.rs`)、L3 = `scripts/check-gpu.sh` の GPU の試験(`feature = "gpu-tests"`。TTY の偽の KMS の試験 `KC/app/tty/gpu_tests/` を含む)、e2e = `check-gpu.sh` の `crates/kokewm/tests/e2e`(段は `scripts/e2e-tiers.sh`)、xunit = `scripts/check-cs.sh`、S11 = 計画 7 章と `docs/design/m6-s11.md`。
- 略: `KC/` = `crates/kokewm-core/src/`、`KP/` = `crates/koke-policy/src/`、`計画` = `docs/design/m6-plan.md`。
- 注(2026-10-23、ユーザーとの C# の UI の木の相談。計画の頭の 2026-10-23 の追記と 3 の 58–66): 計画の付録 C の終わりに C-38–C-50(状態の先の評価、組み直し、insets の場合分け、FLIP、ばね、対話の値、Aero の塗り、ガラス、ぼかしの見張り、曲げ、写しと非常の枠、既定のパッケージ、ホットリロードの差分)を足した。この表の C-37 の後に続く番号で、A3 でこの表に写す。C-12 の組み込みのデコレーションは、既定のパッケージの木と非常の枠の両方の絵と読む。C-14 の `overlay_suspends_direct_scanout` はポリシーの overlay の分を外す(U7 を外した。印とスクリーンショットの覆いの分は残る)。

## 0. 5c089bc で分かった、計画の付録 C と違う所

1. **出力の管理と電源の当たりは e2e で見られない**: 入れ子と headless は出力を変えない(`OutputChangeError::Unsupported`。`KC/app/nested/ipc.rs:16`、`KC/app/headless/ipc.rs:17`)。計画の C-10 と C-11 の e2e(`nested_output_management_apply`、`_test_refused`、`_rollback`、`nested_output_power`)は、当たりと戻しを TTY の GPU の試験(偽の KMS と `TestClient`。M5a の X1、X2、`KC/app/tty/gpu_tests/{changes, arbitration, power}.rs` と同じ層)に移し、e2e は「global と一覧があり、`apply` は `failed` で入れ子の出力が変わらない」の煙だけにする(J-3382)。
2. **L3 の絵は CPU の参照と比べる**: M4 の E7 のデコレーションの L3(`KC/app/decoration/gpu_tests.rs`)は PNG のゴールデンでなく、`koke_render::reference` の CPU の描き手と画素ごとに比べる。計画 6.2 の `crates/kokewm-core/tests/golden/m6/` の PNG の置き場はない(`tests/golden/` は `planes.txt` だけ)。M6 の L3 も同じ形(CPU の参照。文字は `koke-text` の CPU のラスタがそのまま参照)にし、PNG は S11 の証拠だけにする(J-3383)。
3. **`gate_scripts` は e2e の名しか見ない**: `the_tiers_name_e2e_tests_that_exist`(`crates/kokewm/tests/e2e/gate_scripts.rs:694`)は `e2e-tiers.sh` の `module::test` を e2e のディレクトリの `fn` で探す。計画 3 の 55 の「CP ごとに実在を `gate_scripts` が見る」を L0、L2、L3 の名にも広げるには、機械で読める一覧が要る(3 章。J-3384)。
4. **段 1 の試験は形が変わる**: kokeWM の範囲 [2, 3](J-273)で、今の煙の `nested_stages::nested_stage1_host` と全部の段の `nested_tier_switch_keeps_hidden_windows`、`nested_tier2_host_on_tier1_compositor` は書き直すか置き換える(`docs/design/m6-stage3-freeze.md` の 6.3)。C-19 と新しい C-34 に入れた。
5. **計画の付録 C にない 2.1 の条件**: 版の門の表(2.1 の 2–5。3 の 2)、`Request::Toplevel` の状態の表(2.1 の 2)、lock の間の workspace(2.1 の 3)、段 1 のホストの断り(2.1 の 8 と 1.2 の 3)、構成の準備の `Stale`(2.1 の 9)、能力のビットと sandbox(3 の 3、W2)。C-32–C-37 に足した。

## 1. 表

注(2026-10-23、A3): 表は計画の付録 C に移した(C-01–C-52)。波 0 の版(C-01–C-37)からの違い: C-08 と C-10 と C-35 に 4.13 の確定の試験、C-11 に入れ子の `set_mode` の `failed`、C-12 は既定のパッケージの木と非常の枠、C-14 からポリシーの overlay、C-15 の GiveUp は既定の段、C-17 に worker の結果の列、C-23 の 64 の場所と前提、C-27 に合成先の寸法、C-30 の門の段、新しい C-51(描くだけの動き)と C-52(既定の値)。波 0 の版は git の履歴(08c7527)にある。

注(2026-10-23、CP-M6-0。judgment-log 65 章の J-3561): CP-M6-0 の見直しの決めの試験を計画の付録 C の行に足し(C-05、C-06、C-08、C-13、C-16、C-17、C-21、C-23、C-26、C-27、C-38、C-39、C-40、C-43–C-46、C-48、C-50、C-51)、C-53(ぼかしの読みの依存)と C-54(既定の段の成立条件と非常の枠の予算)を足した。理由は `docs/design/cp-m6-0-review.md` の 4 章。C-30 の門の 2 段(`pre_s11` と `acceptance`)は `docs/design/m6-s11.md` の 1.2 の 4 に写した。

## 2. 計画の付録 C からの改めの一覧

| 行 | 改め | 理由 |
|---|---|---|
| C-07、C-08、C-09、C-10、C-11 | 当たりと戻しを TTY の GPU の試験(偽の KMS)に移し、e2e は煙だけ | 0 章の 1 |
| C-12、C-18 | ゴールデンの名を CPU の参照と比べる L3 に(PNG の置き場なし) | 0 章の 2 |
| C-19 | L2 の行を足した(PR-23 の行は e2e だけでは見えない) | 計画 2.1 の 8 |
| C-21 | L2 の rig を今の `app::recovery::l2_tests`(M5b の E2 が広げたもの。J-3100)に、L3 を TTY の `device_lost` に | 今の置き場 |
| C-32–C-37 | 足した | 0 章の 5 |
| C-38–C-50 | 足した(2026-10-23 の相談。計画の付録 C) | 計画 3 の 58–66 |
| C-51、C-52 | 足した(A3) | 層 A の track の行がなかった。既定の値の表(計画 4.3a)の試験 |

## 3. 名の実在の検べ(J-3384)

- 一覧 `scripts/m6-conditions.txt`: 1 行 1 つの `条件 ID<TAB>層<TAB>crate<TAB>名`(名は `module::path::test` か、`*` で終わる前置き)。e2e の名は `e2e-tiers.sh` と同じ形。
- 検べ: e2e の `gate_scripts` に `the_conditions_name_tests_that_exist` を足し、L0、L2、L3 の名は crate の `src/` と `tests/` の中で、module の道のファイルに `fn <名>(` があること(前置きならそれで始まる `fn` が 1 つ以上)を、今の `the_tiers_name_e2e_tests_that_exist` と同じ形(ソースを読む。cargo を呼ばない)で見る。xunit は `policy/Koke.Policy.Tests/` の `public … <名>(`。
- 一覧はこの表と同じコミットで改める。S11 と `#[ignore]` の証拠は一覧の外(受け入れのときに証拠の置き場を見る)。
- 注(2026-11-05、S11 の前の作業者 R2。judgment-log 87.2 の J-5014): 作った。一覧は付録 C の 54 行の全部の、実在する名だけ(案の名は入れない)。検べは e2e の `gate_scripts::conditions::the_conditions_name_tests_that_exist`(`gate_scripts` の子の module。`check.sh` の e2e の L0 で回る)で、名の `fn` の上の属性の行に `#[test]` があることも見る(試験でない同じ名の関数は通さない)。L0–L3 の名は crate の `src/` の module の道(ファイルである一番長い前置き、残りはその中の `mod … {`)か `tests/<file>.rs::<名>`、e2e は `<module>::<名>`、xunit は crate の列が `Koke.Policy.Tests` で `public … <名>(`。`#` で始まる行は注。検べ自身の試験は `the_conditions_check_tells_a_test_from_what_is_not_one`。 注(2026-11-05、R2 の確かめ手。J-5026): 一覧は付録 C の行が名した実の試験を 26 本落としていたので足し(351 行)、逆の向きの検べ `the_conditions_list_every_test_the_plan_names`(付録 C の行の逆引用の名が源の試験なら、その条件の一覧にある)と、その読みの試験 `the_completeness_check_reads_rows_and_tests` を足した。
- 注(2026-11-05、S11 の前の残りの統合。judgment-log 87.6 の J-5083): ほかの 4 つの patch(WM、WS、WU、WP)が付録 C の C-16、C-27、C-30、C-31 の行に名した実の試験 28 本は一覧になかった(R2 の逆の向きの検べ `the_conditions_list_every_test_the_plan_names` が当てた木で落とした)ので、同じコミットで一覧に足した。一覧は 379 本(R2 の 351 本から)。

## 4. 開いた点

1. 試験の名の module の道(`app::shell`、`app::ui`、`protocols::*`)は、作業者 1 と 2 の ADR-030 と ADR-031 の案の置き場に合わせる。注(2026-10-23、A3): 閉じた(計画の付録 C は `protocols::*`、`app::shell::*`、`app::ui::*`、`koke_ui::{state, animate, motion, style}`)。
2. C-16 の予算の値は P0 の記録で決まる(ADR-031)。
3. C-10 と C-11 の e2e の煙を残すか(入れ子で見るのは「断る」ことだけ)。W7 と W8 で決める。

## 参照

- 計画 2.1、3 の 55、5 章、6.1、6.2、6.4、付録 A、付録 C
- `docs/design/m6-stage3-freeze.md`、`docs/design/m6-output-change.md`、`docs/design/m6-s11.md`
- judgment-log J-3100、60 章(作業者 W0C)
