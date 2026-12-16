<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M6 の関門の記録(m6-plan 6.1、付録 C)

`#[ignore]` の試験と S11 の行の、回した記録(ビルドの ID、日時、結果)。中身は名、版、結果、数だけ(題、パス、環境の値は入れない)。

| ファイル | 付録 C | 何 |
|---|---|---|
| `nested-real-shell-clients-2026-10-30.txt` | C-29 | `nested_real_shell_clients` の最後の 1 回(波 4b の F2 の確かめ手の回。作業者の同じ日の前の回も同じく通った)。6 つのクライアントが全部通った。kanshi は入れ子の当ての断り(`failed`。C-10)を見る |
| `headless-shell-soak-2026-11-05.txt` | C-24 | **関門の 2 時間の soak**(m6-plan の soak の段。`KOKEWM_SHELL_SOAK_SECS` なし、1 本だけで、コミット 8e3682b8 の木)。通った。静けさごとの RSS、文字の GPU のラスタ、`effect_cache`、`ui.nodes`、終わりの census |
| `headless-shell-soak-short-2026-11-05-1.txt`、`-2.txt` | C-24 | `headless_shell_soak` の 10 分の短い形を 2 回(波 4c の作業者 SK の門。J-4798、J-4799、J-4835 の直しの後)。関門の 2 時間の soak ではない。静けさごとの RSS、文字の GPU のラスタ、`effect_cache` |
| `headless-shell-soak-short-2026-11-05-3.txt`、`-4.txt` | C-24 | 同じ 10 分の短い形を 2 回、SK の検証役の直し(J-4910: 収まった答えを whole を求める持ち手に渡す)の後の最後の木で。関門の 2 時間の soak ではない |
| `soak-memory-2026-11-05.txt` | C-24 | SK の測り(門ではない): 直しの前と後の soak の RSS と smaps_rollup と glibc の malloc の数、heaptrack の場所ごとの生きた heap の差 |
| `headless-shell-soak-short-2026-10-30.txt` | C-24 | `headless_shell_soak` の 10 分の短い形の最後の 1 回(波 4b の F2 の確かめ手の回。ホットリロード、workspace の切り替え、出力の構成の当て、購読を含む。J-4803)。関門の 2 時間の soak ではない。静けさごとの RSS と文字のラスタの LRU |
| `release-measurements-2026-11-05.txt` | C-16、U10 | S11 の前の残りの release の測り(作業者 WM。judgment-log J-4994–J-5002): C-16 の `a_largest_tree_layout_stays_within_the_loop_budget` の直しの前と後、J-4380 の `the_poll_s_sets_cost_on_the_main_loop`(1 slot と 63 枚の画像、8 slot の全部の予算)の直しの前と後。門ではない(名で回した `#[ignore]` の測り) |
| `headless-shell-soak-2026-11-06.txt` | C-24 | **S11 の門の `soak` の段**(S11 の凍結のビルド a6daf6a2、ID `a6daf6a23ddc-e3b0c44298fc-e3b0c44298fc`。`KOKEWM_SHELL_SOAK_SECS` なし、1 本だけ。judgment-log 88 章の J-5111)。通った。静けさごとの RSS、文字の GPU のラスタ、`effect_cache`、`ui.nodes`、終わりの census |
| `nested-real-shell-clients-2026-11-06.txt` | C-29 | **S11 の門の `real_clients` の段**(同じビルド。名で 1 本。J-5110)。6 つのクライアントが全部通った。数は 2026-10-30 の回と同じ |
| `release-measurements-2026-11-06.txt` | C-16、U5、U10 | R の早い分の release の測り(作業者 C16。judgment-log J-5007、J-4922、J-5001、J-5008 と C16 の J-5130–J-5145、監査の J-5197、J-5200): C-16 の装った木の赤と直しの後(窓の大きさだけ変わるループは 868 µs の内、選び直すループは 1 フレームの内で予算は越える)、名のない `#[ignore]` の測り(J-4262 の深い入れ子、U5 の C3-4)を 2dec8637 と交互に、J-4380 の poll の手渡しの回の直しの前と後。門ではない(名で回した `#[ignore]` の測り) |
| `release-measurements-install-2026-11-06.txt` | C-16、U5 | CP-M6-R の直しの回の release の測り(作業者 FXMEAS。Codex の R2-3、judgment-log J-5187、J-5200、J-5217 と 92.2 の J-5272–J-5281): 結果を入れる主のループの分の新しい測り `install_budget::a_largest_tree_relayout_and_its_install_stay_within_the_loop_budget`(赤: 1 窓の p99 1.31–1.67 ms、8 つの結果を 1 ループで入れると p99 6.9–9.6 ms。C-16 の残る穴)、名で回した `deep_nesting_lays_out_within_the_frames_share` と U5 の C3-4(どちらも負荷 9.2 の 1 回で通った。線の際の揺れ(J-5142)の内で決め手でない)。門ではない(名で回した `#[ignore]` の測り) |
| `headless-shell-soak-accept-2026-11-06.txt` | C-24 | **M6 の受け入れの門の `soak` の段**(受け入れの凍結のビルド d9b18c3d、ID `d9b18c3d9541-e3b0c44298fc-e3b0c44298fc`。`KOKEWM_SHELL_SOAK_SECS` なし、1 本だけ。judgment-log 91 章の J-5212)。通った。静けさごとの RSS、文字の GPU のラスタ、`effect_cache`、`ui.nodes`、終わりの census |
| `headless-scheduler-ab-accept-2026-11-06.txt` | — | **同じ門の `headless_scheduler_ab` の段**(同じビルド、Cargo の session の profile の被験体。名で 1 本。J-5211)。判定 16 行が全部 ok。accept-sched の判定が依る headless の A/B(m5a-plan 12 の 16 (a)) |
| `nested-real-shell-clients-accept-2026-11-06.txt` | C-29 | **同じ門の `real_clients` の段**(同じビルド。名で 1 本。J-5213)。6 つのクライアントが全部通った。数は 2026-10-30 と S11 の門の回と同じ |

## 短い形の soak から分かったこと(2026-10-30、F2)

- soak のポリシーの源(`crates/kokewm/tests/e2e/policies/ShellSoak.cs`。題の終わりで組み直す)では、GPU の文字のラスタ(`gpu.image.ui_text`)が約 3 分で LRU の予算(32 MiB、約 7,800 枚)に達して止まり、RSS はそのとき約 70 MiB 上がって約 219 MiB で平らになる。Aero の見本(組み直しなし)の 5 分の回では約 160 枚だった。組み直し(またはその移り)ごとに新しい題のラスタができるらしい(推論。漏れではなく LRU の内)。
- LRU が満ちた後の約 7 分で RSS はなお約 1.8–1.9 MiB 増えた(作業者の 10 分の回 2 回とも。約 15–16 MiB / 時)。確かめ手の回(churn を足した後)も、LRU が満ちた後の約 6 分で約 1.5 MiB(約 15 MiB / 時)。census と `debug ui` の持ち物はどれも平ら。形の溜め(4,096)が満ちるまでの増えか、allocator の断片化か、漏れかはこの長さでは分からない(推論)。2 時間の soak は settle の後の傾き 1 MiB / 時(2.1 の 10。J-4804)と増え 16 MiB で判じるので、続くなら落ちる。

## soak の備え(2026-11-05、波 4c の SK。judgment-log 84.3 の J-4898–J-4909)

- 測り(`soak-memory-2026-11-05.txt`): 直しの前の 10 分(A)で、LRU が満ちた後の RSS の増え 1.6 MiB はみな malloc の領域の増え(生きた heap 約 1.0 MiB、glibc が保った空き約 0.7 MiB)。heaptrack の 25 分(D)で、満ちた後の生きた heap の増えの大きな部分は soak の残す窓の答えのない configure(焦点の動きごとの activated。Smithay の列)。soak の試験のクライアントが答えなかったためで、製品の漏れではない(答えるクライアントの分は捨てられる)。soak の駆動が答えるようにした。
- 文字のラスタの大きな増え(J-4798)は、ばねで動く題の箱の幅と、焦点の薄れで動く題の色の α ごとに新しいラスタができたため。GPU のテクスチャ 1 枚ごとにドライバの heap が約 7–8 KiB かかり、32 MiB の LRU に約 7,600 枚で RSS が約 60 MiB 増えていた。収まる幅のランは幅のない鍵で共有し、α は描くときに掛け、GPU の LRU を枚数 128 でも縛った。
- 直しの後: 10 分の短い形で RSS は約 124 MiB で平ら(前は 148 → 219 MiB)、文字の GPU のラスタは約 160 枚(前は約 7,600 枚)。残る増えは LRU が枚数で満ちる間の分(枚数で縛られる)。`gpu.image.effect_cache` は 8 と 9 の間で揺れる(ぼかしの大きさ)ので、判定はぼかしの予算のバイトで見る(J-4835)。2 時間の soak は soak の段(傾きは文字の LRU が満ちた静けさから判じる)。
- 門の 2 回(`-1.txt`、`-2.txt`。LRU の枚数 128 の最後の木): どちらも通り、RSS は 123.2 → 123.8 MiB と 124.2 → 124.9 MiB。文字の GPU のラスタは約 330 秒で 128(と参照中 1)に満ちて止まり、その後の約 4.5 分の RSS の増えは約 212 KiB と 216 KiB で、どちらも約 176 KiB の 1 段を含む(溜めの表の大きさの倍への伸びと見る。推論。shape の溜めは 4,096 件で縛られる)。その前に LRU の枚数 256 の木で 2 回通した(RSS 123.6 → 124.4 MiB、124.1 → 124.8 MiB。LRU は 10 分で満ちない)。どの回も前後の指紋は同じ。
- 検証役の門の 2 回(`-3.txt`、`-4.txt`。検証の直し J-4910 の後の最後の木): どちらも通り、RSS は 123.8 → 124.2 MiB と 123.1 → 123.6 MiB。文字の GPU のラスタは約 480 秒と約 360 秒で 129 に満ち、その後の増えは 28 KiB と 52 KiB(この 2 回には約 176 KiB の 1 段は出なかった)。前後の指紋は同じ。

## 関門の 2 時間の soak(2026-11-05、soak の段。judgment-log 86 章)

- `headless-shell-soak-2026-11-05.txt`: コミット 8e3682b8(CP-M6-4 の監査の後。ビルドの ID `8e3682b8684a-e3b0c44298fc-e3b0c44298fc`)の主の作業木で、`check-gpu.sh -p kokewm` で名を指して 1 本だけ、2 時間の形で回した。**通った**(7,209 秒)。前後の指紋は同じ。
- 24 の静けさ、26,570 巡、組み直しの求め 79,734 と答えの束 79,734、ホットリロード 24(試し 25)、workspace の切り替え 53,140、出力の構成 24 で断り 24、購読 24。終わりは census ok、validation 0。
- RSS は最初の静けさ(305 秒)の 124,252 KiB から最後(7,200 秒)の 124,692 KiB(+440 KiB)。settle(最初の 30 分)の後は 124,292 → 124,692 KiB(+400 KiB、最小二乗の傾き約 0.31 MiB / 時。境は 1 MiB / 時と 16 MiB)。
- 文字の GPU のラスタは 10 分の形より遅く満ちた(5,501 秒で 129。10 分の形は約 330–480 秒)。ホットリロードと区間の始めが時間あたりで少ない(10 分の形は 10 分に 20、2 時間の形は 2 時間に 24)ためと読む(推論。調べていない)。満ちた後の約 28 分の RSS の増えは 64 KiB。満ちたのが終わりの 30 分より前でないので、傾きは settle の後の全部で判じた。
- J-4959 が 2 時間で見るとした「満ちた後の約 176 KiB の段」(shape の表の倍の伸び)は、満ちる前の 3,973 → 4,278 秒に 156 KiB の段が 1 つあっただけで、判じる窓を越える増えはなかった。shape の表の大きさは変えない。
- `gpu.image.effect_cache` はどの静けさも 9 / 8,228,864 バイト(2 つの出力のぼかしの予算の内)、`ui.nodes` は 6 か 7、toplevel とクライアントは残す窓の 1 つずつ。
- フレームの数(present や frame の数え)は soak の標本にも kokewm のログにも書き手がない(記録なし)。


## S11 の前の release の測り(2026-11-05、S11 の前の残りの作業者 WM。judgment-log J-4994–J-5002)

- `release-measurements-2026-11-05.txt`: 名で回した 2 つの `#[ignore]` の測りの数(release、thread の CPU 時間。負荷 7–17)。
- C-16(`largest_tree_budget::a_largest_tree_layout_stays_within_the_loop_budget`、4096 ノード): 直しの前は中央値 1.43 ms、p99 2.98 ms で予算 868 µs を越えた。費用は `Selection::new`(ノードごとの `Style` の写しと `Resolved` の作り、選びごとの id の索引)と、ノードの木を 2 回歩くこと(選びと `LayoutInput::new`)。直しの後の 13 回はどれも内(中央値 99–159 µs、p99 259–556 µs、最長 264–598 µs)。
- J-4380 の (1)(`the_poll_s_sets_cost_on_the_main_loop`): I4-2 の 8 slot の形(32,768 ノード、画像なし)は、書くとき 6.5–9.4 ms(1 フレーム 6.944 ms を 6 回のうち 4 回越えた)、同じ組の比べで 2.8–5.0 ms(ループの予算 868 µs の 3–6 倍)。slot の木を宣言の置き場と `Arc` で分けた後は、書くとき 3 µs ほど、同じ組で 0.3–5.4 µs。1 slot と 63 枚の画像は書くとき 1.8–3.8 ms(画素 15.75 MiB の写し)で 1 フレームの内なので、J-4893 の (c)(画素の共有)は採らない。
- WM の確かめ(judgment-log 87.1 の J-5005–J-5007): 同じ木と revision の宣言し直しの後の 2 回の poll(直しの前は 8 slot で 2.9–4.1 ms、線を越えた。`HeldTrees` の後は 1 回目 2.5–2.9 ms、2 回目 0.2–0.4 µs)と、C-16 の測りの木のノードを装った probe(どのノードもスタイルを置くと p99 1.36–1.43 ms、当たる case も置くと 2.39–2.46 ms で越える。R へ)。

## S11 の門の soak と本物のクライアント(2026-11-06、S11 の凍結の段。judgment-log 88 章)

- `headless-shell-soak-2026-11-06.txt`: S11 の凍結のコミット a6daf6a2(ビルドの ID `a6daf6a23ddc-e3b0c44298fc-e3b0c44298fc`。凍結の木 `target/session-s11` と同じ ID の主の作業木)で、`check-gpu.sh -p kokewm` で名を指して 1 本だけ、2 時間の形で回した。**通った**(7,210 秒)。前後の指紋は同じ。S11 の門の記録の `soak` の段(J-4990)。
- 24 の静けさ、27,215 巡、組み直しの求め 81,669 と答えの束 81,669、ホットリロード 24(試し 25)、workspace の切り替え 54,430、出力の構成 24 で断り 24、購読 24。終わりは census ok、validation 0。
- RSS は最初の静けさ(306 秒)の 124,728 KiB から最後(7,200 秒)の 125,172 KiB(+444 KiB)。settle(最初の 30 分)の後は 124,776 → 125,172 KiB(+396 KiB、最小二乗の傾き約 0.30 MiB / 時。境は 1 MiB / 時と 16 MiB)。
- 文字の GPU のラスタは 4,281 秒で LRU の枚数 128 に満ちた(静けさの数はその後 129 か 130。参照中の分を含む)。満ちたのが終わりの 30 分より前なので、判定の傾きはその静けさから(J-4908): 125,164 → 125,172 KiB(+8 KiB、約 0.009 MiB / 時)。8e3682b8 の回(5,501 秒で満ちた)より早く満ちた理由は調べていない。
- `gpu.image.effect_cache` はどの静けさも 9 / 8,228,864 バイト、`ui.nodes` は 6 か 7、toplevel とクライアントは残す窓の 1 つずつ(8e3682b8 の回と同じ)。
- `nested-real-shell-clients-2026-11-06.txt`: 同じ ID で `nested_real_shell_clients` を名で 1 本(13.1 秒。全部の段の中の回も通った)。wlr-randr、kanshi(入れ子の当ての断り `failed`)、waybar、wofi、wdisplays、fcitx5 の 6 つとも通り、受けた事象の数は 2026-10-30 の回と同じ。版は waybar 0.15.0-3、wofi 1.5.3-1、wlr-randr 0.5.0-1、wdisplays 1.1.3-2、kanshi 1.9.0-1、fcitx5 5.1.23-1、sway 1.12-4。

## M6 の受け入れの門(2026-11-06、受け入れの凍結の段。judgment-log 91 章)

- 受け入れの凍結のコミット d9b18c3d(ビルドの ID `d9b18c3d9541-e3b0c44298fc-e3b0c44298fc`。凍結の木 `target/session-m6` と同じ ID の主の作業木)で、門の記録 `target/m6/accept/gate-<ID>.txt` の 5 段(`e2e`、`headless_scheduler_ab`、`soak`、`real_clients`、`pre_accept`)を回した。どれも 1 回目で通り、どの GPU の回の前後も指紋は同じ。
- `headless-scheduler-ab-accept-2026-11-06.txt`: 525.5 秒。HEADLESS-1(144 Hz)の commit から見えるまでの p50 は予測の入で 6.43 ms、切で 12.94 ms(p99 6.56 / 13.12 ms)、取りこぼしは 0.009 % / 0.000 %。HEADLESS-2(60 Hz)は p50 16.12 / 32.47 ms(5 ms 以上短い)、p99 16.27 / 32.82 ms、取りこぼし 0 / 0。クライアントの側(`wp_presentation`)も同じ向き。
- `headless-shell-soak-accept-2026-11-06.txt`: **通った**(7,209.8 秒)。24 の静けさ、27,243 巡、組み直しの求めと答えの束 81,753 ずつ、ホットリロード 24(試し 25)、workspace の切り替え 54,486、出力の構成 24 で断り 24、購読 24。終わりは census ok、validation 0。RSS は最初の静けさの 124,644 KiB から最後の 125,084 KiB(+440 KiB)。settle の後は 124,740 → 125,084 KiB(+344 KiB、最小二乗の傾き約 0.14 MiB / 時。境は 1 MiB / 時と 16 MiB)。文字の GPU のラスタは 2,751 秒で LRU の枚数 128 に満ち、その後は 125,036 → 125,084 KiB(+48 KiB、約 0.04 MiB / 時。判定の窓。J-4908)。`gpu.image.effect_cache` はどの静けさも 9 / 8,228,864 バイト、`ui.nodes` は 6 か 7、toplevel とクライアントは 1 つずつ(S11 の門の回と同じ形)。LRU が S11 の門の回(4,281 秒)より早く満ちた理由は調べていない。
- `nested-real-shell-clients-accept-2026-11-06.txt`: 13.0 秒。6 つのクライアントとも通り、受けた事象の数は S11 の門の回と同じ。
