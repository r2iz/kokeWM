<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M6 のテスト名を照合する仕組み

[付録 C](m6-plan.md)には、完了条件ごとに計画時のテスト名と実際のテスト名を記載している。[テスト一覧](../../scripts/m6-conditions.txt)に登録するのは実在するテストだけ。

## 3. テスト名の検証

[gate_scripts::conditions](../../crates/kokewm/tests/e2e/gate_scripts/conditions.rs) が次の 2 点をチェックする。

- `the_conditions_name_tests_that_exist` は、一覧の各行が指定した crate に対応するテストがあるか確認する。末尾の `*` は前方一致を表す。
- `the_conditions_list_every_test_the_plan_names` は、付録 C の両方の表を読み、ワークスペースに実在するテストが同じ条件 ID で一覧に登録されているか確認する。

一覧は条件 ID、レイヤー、crate、テスト名の順でタブ区切りにする。付録 C の行頭は `| C-01 |` の形式を維持し、テスト名をバッククォートで囲む。表の形式を変えるときはパーサーも更新する。
