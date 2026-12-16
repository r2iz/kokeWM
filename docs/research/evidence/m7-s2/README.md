<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M7 S2: 訳し手の構造の予算、コンパイルの期限、ホストのメモリの縛りの測り(2026-11-07。M7 の round 2、作業者 S2)

m7-plan 4.3 の「訳し手の総予算」の 3 つ(J-5444、J-5558)を測って決めた記録。判断は judgment-log 97.6 の J-5759–J-5781(資源の上限の確かめ手は 97.8 の J-5786–J-5790)。

- 道具: `Koke.Policy.Tests` の自分の子(`policy/Koke.Policy.Tests/Program.cs`。`dotnet Koke.Policy.Tests.dll translate|measure|deadline FILE...`)。kokeWM のホストと同じ `PolicyCompiler`(Roslyn 5.9.0 と訳し手 `Koke.Policy.Translate`、Debug のビルド)で 1 つのプロセスの中でコンパイルし、診断、時間、`VmHWM` を出す。どの回も一番外の `scripts/capped.sh --mem 4G --timeout 120`(悪い見本は `--mem 2G --timeout 60`)の下で、ユーザーのセッションの待ちの後に `flock build.lock` で 1 つずつ。台本は git の外(`target/m7/r2/JS-logs/s2measure.sh`、`s2hostile.sh`、`s2hostile-red.sh`)。
- 機械: Intel Core i9-10850K、dotnet SDK 10.0.113 / runtime 10.0.13。負荷(1 分の loadavg)5.3–6.7(ほかの作業者が並んで走っていた。静かな時の測りでない)。
- 生の出力(家のパスを `<tree>` などに置き換えた): `s2-measure1.txt`(時間、山、GC の上限)、`s2-hostile1.txt`(悪い見本、予算あり)、`s2-red-budget.txt` と `s2-red-budget2.txt`(悪い見本、総予算を外した赤)。

## 構造の予算(1 つの入口ごと。`policy/Koke.Policy.Translate/Budget.cs`)

| 予算 | 値 | 何を縛るか |
|---|---|---|
| 1 つのループの回数 | 4,096 | P0-1 のまま |
| ループの体を回した回数の和(入れ子は積) | 4,096 | IR を出さない入れ子のループ(P0-1 の 2 重と 3 重の 4,000、64 × 1,024) |
| inline の呼びの和 | 4,096 | 深さ 26 の inline の扇(2^26 回) |
| inline の深さ | 32 | P0-1 のまま |
| 実行時の分かれ道が保存して結ぶ lane の和 | 65,536 | copy-on-write の snapshot(書いた lane だけを、その分かれ道で初めて書いたときに保存する) |
| 生の命令 | 200,000 | P0-1 のまま |
| 1 つの値の型の lane | 4,096 | 大きな局所の型 |
| 作った局所、引数、仮の値の lane の和 | 1,048,576 | 上の総予算の後ろの守り |

- 局所の変数はそのブロック(ループの体)の終わりで消える(生きている集合をブロックに限る)。分かれ道の費用は生きている値の数でなく、その腕が書いた lane の数(P0-1 の spike は分かれ道ごとに生きている全部を写した)。
- 状態の slot は 1,024(凍結の表 1.7)。

## 悪い見本(P0-1 の確かめ手の 4 つ。`policy/Koke.Policy.Tests/Samples/Simulations/Hostile/`)

| 見本 | 予算あり(一番外の capped.sh 2G/60 s) | 総予算を外す(1 つのループ 4,096 と深さ 32 だけ、P0-1 の spike と同じ) | P0-1 の spike |
|---|---|---|---|
| 2 重の 4,000 回 | KOKE7014(ループの回数の和)、1.31 秒、山 109 MiB | 守りの 1 Mi lane で KOKE7014、3.4 秒。守りも外すと**受けて 32.3 秒**、山 117 MiB | 15.5 秒、1,703 MiB で受け、2 回目は 2G で殺された |
| 3 重の 4,000 回 | KOKE7014、1.33 秒、山 111 MiB | — | 約 19 秒で 2G で殺された |
| 深さ 26 の inline の扇 | KOKE7014(inline の呼びの和)、1.38 秒、山 116 MiB | 守りで KOKE7014、4.5 秒。守りも外すと**60 秒の上限で殺された(exit 124)** | 60 秒で殺された |
| 64 × 1,024 回(局所と実行時の if) | KOKE7014(ループの回数の和)、1.42 秒、山 116 MiB | — | 60 秒で殺された |

- 時間はどれもプロセスの最初のコンパイル(Roslyn の冷えた分、約 1.3 秒を含む)。xunit の `TranslatorHostileTests` は各見本を 2 GiB の GC の上限と 60 秒の子で回し、同じクラスを一番外の `capped.sh --mem 2G --timeout 60` の下でも回した(4/4)。gate の中では systemd の user manager に届かないので、子の縛りは製品と同じ `DOTNET_GCHeapHardLimit` と殺しの時計(J-5776)。
- 山の減り(1,703 MiB → 117 MiB)は生きている集合をブロックに限ったことと copy-on-write による(総予算を外しても 2G に遠い)。時間を縛るのは総予算。

## コンパイルの時間(Debug のビルド。3 巡。ms)

| 見本 | プロセスの最初 | 温かい(5 回 × 3 巡の中央値 / 最長) | 山(VmHWM) |
|---|---|---|---|
| 既定のパッケージ(skel の `Default.cs`。simulation なし) | 1,550–1,623 | 18.7 / 45.3 | 122 MiB |
| Jelly4(4×4 の wobbly に似た見本) | 1,629–1,657 | 45.0 / 54.7 | 128 MiB |
| Jelly8(8×8) | 1,643–1,698 | 70.8 / 84.3 | 133 MiB |
| Features(訳し手の構文の全部) | 1,643–1,707 | 38.1 / 55.2 | 121 MiB |
| Loop4096(P0-1 の ForkSmall: 4,096 回の局所と実行時の if) | 1,446–1,468 | 54.8 / 70.5 | 138 MiB |
| 大きな利用者のポリシー(既定のパッケージ + Aero の見本 + 上の 4 つの simulation) | 2,252–2,330 | 247.3 / 298.9 | 177–184 MiB |

- P0-1 の Loop4096 は訳し手だけで冷えて 3.1 秒、温かく 2.2 秒だった。copy-on-write でコンパイル全体が温かく 55 ms(1 つの分かれ道が書くのは 1 lane)。ただしこの見本は kokeWM の費用の上限を越える(16,384 の値。SDK が宣言のときに断る: `TranslatorCompileTests.AProgramPastKokeWmsCapsIsRefusedWhenAskedFor`)。
- **取り消しの期限は 10 秒のまま**(案のとおり): 正しい見本の最も遅いもの(大きなポリシーのプロセスの最初 2.33 秒)の 4.3 倍。止めの遅れ: 期限 100 ms のコンパイルは 101.0 ms で戻った(`deadline 100 ms`)。期限 1,000 ms の温かいコンパイル(247 ms)は止まらない。止めたコンパイルは診断 1 行で失敗し、溜めに書かず、走っているポリシーが続く(`TranslatorCompileTests.ACompilePastItsDeadlineStopsAndFails`)。

## ホストの GC の上限

| `DOTNET_GCHeapHardLimit` | 既定のパッケージ | 大きなポリシー |
|---|---|---|
| 1 GiB(0x40000000) | コンパイルできた(山 122 MiB) | できた(146 MiB) |
| 341 MiB(0x15555555。1 GiB の 1/3) | できた(122 MiB) | できた(150 MiB) |
| 128 MiB | できた(122 MiB) | できた(147 MiB) |
| 64 MiB | できた(119 MiB) | できた(151 MiB) |

- **kokeWM の起こし手の上限は 1 GiB のまま**(案のとおり): 正しいコンパイルは GC の山 64 MiB の内で済み(1 GiB はその 16 倍以上)、プロセス全体の山(VmHWM 184 MiB)の 5.5 倍。ホストはコンパイルのほかに世代(漏れの数えで 4 つまで)と UI の木を持つので余裕を残す。RLIMIT_AS は .NET の GC の予約で使えない(J-5558)。
- L2(`app::services::tests::csharp::a_source_past_the_hosts_heap_bound_stops_the_host_alone`、check-cs が回す): 384 MiB の上限の起こし手に、16 MiB ずつ 1.5 GiB まで握るポリシーを渡すと、ホストの中で確保が `OutOfMemoryException` で失敗し、そのホストだけが止まり(作業集合の上限を越えて起動し直しを求める)、ソースは隔離され、kokeWM のセッションは続き次のホストが仕える。ホストの山は 1 GiB の内(上限なしの赤では 1.5 GiB 以上)。

## 確かめ手の新しい悪い見本(2026-11-07、M7 の 2 回目の検証、資源の上限と悪い入力の目。judgment-log 97.8 の J-5786–J-5790)

どれも `dotnet Koke.Policy.Tests.dll translate|deadline FILE` を一番外の `scripts/capped.sh --mem 2G --timeout 60` の下で 1 つずつ(Debug、負荷 4.6–5.2)。見本と台本は git の外。

| 見本 | 直す前 | 直した後 |
|---|---|---|
| 6,000 段の struct の鎖(simulation の局所) | stack overflow でプロセスが落ちた(exit 134、既定の期限の中の 3 秒)。20,000 段も同じ | KOKE7014(nested too deeply)。20,000 段は Roslyn そのものが遅い(期限なしで 30 秒、期限 1 秒なら 1,000.6 ms で止まる) |
| 4,096 lane の inline array を 127 文字の field 名で 100 段包む(局所) | 2G の cgroup で殺された(exit 137)。20 段で山 334 MiB、40 段で 945 MiB(受けた)。期限 200 ms で 462 ms まで止まらない | 受けて 1.43 秒、山 109 MiB |
| 同じ型を状態に | 2G を越えた(slot の上限で断る前に名を作った) | KOKE7014(slot の上限)、1.15 秒、山 105 MiB |
| 8 つの入口(各約 196,630 の生の命令)の抽象の simulation と 60 の派生 | 既定の 10 秒の期限が 10,000.6 ms で止め、山 1,550 MiB。GC の上限 1 GiB(期限なし)では 25 秒で生成器の中の OutOfMemoryException(CS8785) | KOKE7014(コンパイル全体の生の命令 262,144)、342 ms、山 131 MiB |
| inline の helper の中のループ 64 × 4 段 | KOKE7014(ループの回数の和)、56 ms | 同じ |
| 4,096 lane の struct の写し 800 文を 4,096 回 | 山 115 MiB のまま、期限が 10,000.6 ms で止めた | 同じ(時間は期限が縛る) |
| 3,000 の実行時の else-if と 64 の局所 | KOKE7014(snapshot の lane の和)、3.5 秒、山 180 MiB | 同じ |

- 正しい見本の Jelly4、Jelly8、Features、Loop4096 をそれぞれ 4 つ(16 の simulation)写した 1 つのコンパイルは通る(2.59 秒、山 146 MiB): コンパイル全体の予算は正しい見本の 4 つの 4 倍より大きい。
