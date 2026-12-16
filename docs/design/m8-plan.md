<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M8 の実装計画(第 3 版)

M8「契約の段 5: ぼかした文字の影、動くカーソル、概観で窓を別のワークスペースへ送る」の計画。M7(`m7-plan.md`、契約の段 4)の上に作る。形は M7 の計画にならうが、ユーザーの進め方(J-6105「まずは実際に使用するのが目標なので、重かったりしたらそれから最適化」)に合わせて軽くする: 機能に重みを置き、関門ごとの見直しは軽く、Codex は最後の R だけ、長い受け入れはしない(S12 のような短い 1 回の S13)。

- 状態: **第 3 版**(2026-11-19、M8-0。第 1 版に Codex の計画の見直し CXP1、CXP2 を当てて第 2 版(下の記録 CXP)、抜けの確かめ(critic)を当てて第 3 版(下の記録「抜けの確かめ」)。枝 `m8`(9764574a から切った)の作業木 `target/wt-m8-0`。文書だけで、製品のコード、生成、試験、GPU、測りには触れていない)。次は P0(CPU の 2 つと GPU の短い 1 つ)と段 K(契約と段 5 の共通の配管)。値、上限、番号、見積りはどれも推論か案で、P0 が測ったら「測った」と書き直す。注(2026-11-20): m7 のマージの準備の取り込み、P0 の CPU の 2 つ(P0-T、P0-C1)、段 K と CP-M8-1 を済ませた(下の記録「K と P0」。judgment-log 123 章)。P0-C2(GPU)は M7 のマージの問い Q38 の答えを待つ。次は波 W-T、W-C、W-O(並べる)。 注(2026-11-20、CP-M8-2): 3 つの波 W-T、W-C、W-O と、CP-M8-2 の合わせ、門、判断、文書、軽い見直しとその直しを済ませた(下の記録「3 つの波と CP-M8-2」。judgment-log 124 章)。GPU の回は Q38 の答えを待つ。次は F。 注(2026-11-20、ユーザーの答え): 10 章の Q1–Q11 にユーザーが「全部おすすめで」と答え(Q1 (a)、Q2 (a)、Q3 (c)、Q4–Q11 (a))、勧めで作った振る舞いがそのまま決まった。M7 のマージの問い Q38 は閉じ、GPU の回は次のワークフローで回す。m7 のマージの書類を取り込んだ(下の記録「ユーザーの答え」。judgment-log 126 章)。次は GPU の回、M7 の普段使いの直し 4 の取り込み、F。 注(2026-11-21、GPU の回): M7 の普段使いの直し 4(`m7` の a5444db5。judgment-log 125 章)を取り込み、合わせた木で CPU の門を回した(judgment-log 127.1)。次は GPU の回(直し 4 の GPU の L3 1 本を含む)、F。 注(2026-11-21、GPU の回の後): GPU の回を済ませた: 3 つの波の L3 と e2e、直し 4 の GPU の L3、P0-C2(今の絵ごとの import のまま)、段 K の GPU の門と版 5 の e2e の期待(下の記録「GPU の回」。judgment-log 127.2–127.6)。落ちたものはどれも試験の誤りで、試験だけを直した。次は F、S13、R。 注(2026-11-21、見直しの直し): GPU の回の見直し(読む見直し手 1 人と確かめ手 1 人)の指摘を直した(下の記録「GPU の回」の「見直しと直し」。judgment-log 127.7)。次は F、S13、R。 注(2026-11-21、F の 1 つ目): M7 の subject(`scripts/tier4-subject.sh`。91e659a6 を固定)と段 5 の行列の e2e を足し、GPU で緑と赤を見た(judgment-log 128.1)。次は F の残り、S13、R。 注(2026-11-21、F の 2 つ目): ロールバックの往復の e2e 4 本、モードが開いている間の版 5 から 4 へのホストの切り替えの L2、live カーソルの HDR と回した出力のプレーンの L2、文字の影の届きの L3 を足し、緑と 1 行の変異の赤を見た(judgment-log 128.2)。次は F の残り、S13、R。 注(2026-11-21、F の 3 つ目): 段 5 の凍結の候補 `tier5.binpb`(46,706 バイト、SHA-256 `8fa222de…a581e9`)、`compatibility.rs` の段 5、L2 `tier5_matrix` を入れ、凍結の表の頭を「凍結の候補」にし、ADR-022 に追記「M8 の段 5(凍結の候補)」を足した(judgment-log 128.3)。次は F の残り、S13、R。 注(2026-11-21、F の 4 つ目): 合わせた release の測り(記録だけ。`docs/research/evidence/m8-meas/`)、S13 の紙 `docs/design/m8-s13-checklist.md`、`docs/daily-use.md` の節「M8 の版に移るとき」を入れ、F の記録を書いた(下の記録「F」。judgment-log 128.4)。次は F の残り(full の GPU の段、見本 `unknown-enum-to-policy-tier5`)、S13、R。 注(2026-11-21、F の門): F の最後の木 41f305cb で全部の門を回し、どれも緑だった: CPU の門と、full の GPU の段の core と kokewm(M7 の subject を含む。下の記録「F」の「門」。judgment-log 128.5)。次は F の残り(見本 `unknown-enum-to-policy-tier5`)、S13、R。 注(2026-11-21、F の見直しの直し): F の見直しの指摘を直し、残りの見本を `unknown-enum-from-policy-tier5` として入れた(下の記録「F」の「見直しと直し」。judgment-log 128.6)。F の残りはない。次は S13、R。 注(2026-11-24、M8 の普段使い): 計画の外の直しとして、全画面に入る時と kokeWM のデコレーションの最大化ボタンも選んだ crossfade で動くようにした(judgment-log 129 章)。 注(2026-11-24、M8 の普段使い、弾むイージング): 計画の外の SDK だけの足しとして、`Easing` に osu!framework の弾む 3 つ(`OutElastic`、`OutElasticHalf`、`OutElasticQuarter`。式の 64 値の `Curve.Lut`)を足した。契約(段 5)と `proto/` は変えていない(judgment-log 130 章)。 注(2026-11-24、M8 の普段使い、ぼかしの面積): 計画の外の直しとして、デコレーションのガラスのぼかしの面積の上限(m6-plan 4.11。出力の物理 px の 2 倍のまま)を手前の窓から取るようにし、越えたガラスをログの 1 行と `kokectl effects status` の数で知らせるようにした。契約(段 5)と `proto/` は変えていない(judgment-log 131 章)。 注(2026-11-24、M8 の普段使い、live の角の追いと戻り): ユーザーの許し(J-9039)で段 5 を改め、`UiBinding` に `chase = 6`、`spin_back = 7`、`spin_back_ms_per_degree = 8` を足して、凍結の候補 `tier5.binpb` を作り直した(46,875 バイト、SHA-256 `6c9f5fb8…b6b0a7`。judgment-log 132 章)。kokeWM の再生と SDK はこの章の続くコミットで入れる。 注(2026-11-24、M8 の普段使い、ぼかしの時間): 計画の外の測りとして、`kokectl debug frames` にデコレーションのガラスのぼかしのパスの時間(koke-ipc の `GpuTime::Measured` の足した欄 `blur_ns`)を出し、GPU の L2 の測り `blur_time::blur_time_by_area`(`#[ignore]`)と、ユーザーが自分のセッションで見る確かめ(`docs/daily-use.md`)を足した。ぼかしの面積の上限(m6-plan 4.11)は変えていない。契約(段 5)と `proto/` は変えていない(judgment-log 133 章)。 注(2026-11-27、M8 の普段使い、共有中の窓の見た目): ユーザーの許し(J-11504)で段 5 をまた改め、`UiStateAtom` に `CAPTURED = 14`(窓そのものが共有されている)を足して、凍結の候補 `tier5.binpb` を作り直した(46,903 バイト、SHA-256 `9db9f584…738b02`。judgment-log 144.4)。kokeWM がその原子を点けるのはこの章の次のコミット(144.5)。
- 元: 4 人の読み手の注(`target/m8/m8-0/RT.md` 文字の影、`RC.md` カーソル、`RO.md` 送る動作、`RK.md` 段 5 の仕組みと M8 の形)、ADR-022(段 3 と段 4 の追記、T10)、ADR-031、ADR-032(決定 15)、ADR-021、ADR-027、ADR-014、`docs/design/m7-plan.md`、`docs/design/m7-stage4-freeze.md`、`docs/design/cp-m7-r-review.md`、judgment-log(116–120 章、付録 A)、`target/m7/notes/m6-notes-diagnosis.md` の Note 6–8、`proto/kokewm/policy/v1/policy.proto` と `frozen/README.md`。
- 前提の状態: 枝 `m7` の 9764574a(段 4 の最後の凍結と普段使いの直し 1–3 の後。ユーザーはこの版を普段使いしている)。行番号はどれも 9764574a のもの。
- 判断: judgment-log 122 章「M8-0: M8 の計画(出どころ U と A)」。ユーザーの範囲の答えは 122.1 の J-8400。この計画の選びは 122.3 の J-8401–J-8426、Codex の見直しの当ては 122.4 の J-8427–J-8447、抜けの確かめの当ては 122.5 の J-8448–J-8453、統合は 122.6 の J-8454–J-8456。どれも出どころ A で、ユーザーが覆せる。
- 段 5 の表: `docs/design/m8-stage5-freeze.md`(案。F で凍結の候補、R の後のユーザーの答えで凍結)。注(2026-11-21、F の 3 つ目): 凍結の候補にした(judgment-log 128.3)。
- 言葉(J-8210): 日本語の文では「ワークスペース」と書く。コードの名(`Group`、`GroupId`、`ShowGroupOf`、`GroupView`、`GroupWorkspaces`、`OverviewAction.show_group`、`GROUP_GRID`)はそのまま。契約の `Group`(ワークスペース)は、kokeWM がワークスペースとして見せる単位のこと。
- 略: `PROTO` = `proto/kokewm/policy/v1/policy.proto`、`KP/` = `crates/koke-policy/src/`、`KC/` = `crates/kokewm-core/src/`、`KT/` = `crates/koke-text/src/`、`KU/` = `crates/koke-ui/src/`、`CS/` = `policy/`。

### 記録: M8-0(2026-11-19。出どころ U と A)

- **ユーザーの決め(出どころ U)**: J-8159(2026-11-16: 段 5 = カーソルのアニメーション(頼み 8)、ぼかした文字の影、はみ出しを M8 として計画する)。J-8209(2026-11-19、m7 の 121 章: M8 の計画を今、枝 `m8` で、m7 のマージの準備と並べて始める。`main` へのマージはユーザーの承認のときだけ。M8 の実装は `m8` に入れ、m7 のマージの準備の直しは後で `m8` に取り込む)。J-8210(言葉: ワークスペース)。**範囲の答え**(2026-11-19。122.1 の J-8400): M8 に入れるのは (1) 文字の輪郭に沿ったぼかした影(頼み 6、J-8158「stage 5 のぼかし影だけ」)、(2) カーソルのアニメーション(頼み 8、Note 8)、(3) 概観の「窓を別のワークスペースへ送る」(2026-10-23 の求め、J-3454、ADR-032 決定 15、A12 / J-7987)。入れないもの: A3、概観の UI のノード、はみ出し(1.3)。
- **したこと**: 4 人の読み手(RT、RC、RO、RK。読むだけ)の注を照らし、食い違いを決めて(下)、この計画、段 5 の表の案、判断の行(122.3)を書いた。第 1 版の時点では Codex の計画の見直しをしない形だった(J-8401)が、ワークフローが M8-0 の終わりに 2 束の見直しを回した(下の記録 CXP。J-8427)。
- **読み手の間の食い違いと決め**(どれもユーザーが覆せる):
  1. 文字の影の型: 新しいメッセージ `UiTextShadow`(RT)を採り、`UiShadow` の使い回し(RK)は採らない。範囲と spread の意味が箱の影と違うので、暗黙の約束にしない(J-8402)。上限は 4 個、半径 0..=32(P0-T が許せば 64)、spread 0..=16、ずれ ±64(J-8403)。
  2. 送る動作の知らせ方: kokeWM が決まりで当て `WindowChanged.overview` で知らせる形(RO)を採り、新しい要求 `SendToGroupRequest`(RK)は採らない。ホストがいない間と段 2・3 のホストでも同じに動き、SDK の `GroupWorkspaces` は窓の tag を `Group` から書き直すので tag はずれない(`CS/Koke.Policy.Sdk/GroupWorkspaces.cs:87-105`、`:133-146`、`:257-276` を読んで確かめた。J-8413)。落としの入力は `OverviewInput.on.drop = 5`(RO)で、`OverviewBody.window_drag`(RK)は採らない(J-8414)。`CARRIED_OVER` の記号(RK)は入れない(J-8415)。
  3. カーソルのボタン: ビットの組 `uint32 buttons`(0 は全部。RC)を採る(J-8406)。ANGLE は live カーソルの木だけ(RC)で、一般の成分(RK)にはしない(J-8407)。
  4. 写し: 宣言の写しの頭は段 5 の物を持つ段があるときだけ `STAGE = 5`(RK。J-8418)。UI の写し(段 3 の形)には動かない `text_shadows` を書き、段 5 の列挙の値を持つ段は前の段を保つ(RT と RK の間。J-8405。第 3 版で、段 5 の動きと binding を外して書く形に改めた。J-8452)。
  5. C# の段の門: `TierGate` はもう段 4 の塗りを**外して**送っている(`CS/Koke.Policy.Host/TierGate.cs:62-100`、`:215-232`)。RK の「命令ごと落とす」の読みは違った。段 5 も同じ形の `WithoutVersion5` にし、`DeclareOverview` の版を中身で 4 か 5 にする(J-8419)。
  6. 既定のパッケージの題の影: 変えない(RT)を勧めにし、付ける(RK)はユーザーの問いにする(10 の Q1。J-8421)。
- **要約**: 3 つの機能はどれも M7 の 1 つの波より小さく、新しいシェーダ、新しい GPU の道、新しい写しの形がない。契約は今のメッセージの空いた番号への足しだけ(新しい命令、事象、要求、`DeclarationKind`、Welcome の上限はない)。見積りは M7 の本当の暦から **約 5–8 暦日**(ユーザーの待ちを除く。推論。6 章)。

### 記録: CXP(2026-11-19。Codex の計画の見直しの当て。出どころ A)

- **したこと**: Codex の計画の見直し 2 束(CXP1: 文字の影と動くカーソル、CXP2: 送り、段 5 の仕組み、計画の形。読むだけ。生と振り分けは `target/codex-review/m8-0/`)を 9764574a のコードで振り分けた結果を、この計画と段 5 の表の案に当てた。確か 19 件(critical 1、major 7、minor 11)、取り下げ 1 件(CXP2-9a: 問いを減らす提案。Note 8 がユーザーに残した問いなので 9 つを保つ。J-8446)。判断は 122.4(J-8427–J-8447)。
- **主な変更**: (1) C# の段の門は**上の段から順に外し、最後に版を判定し直す**(critical。段 4 の接続で段 4 の塗りが消え段 5 の列挙が残る順を直した。J-8438)。(2) 文字と影の「100 ms 待って一緒に切り替える」を外し、影は見せている文字と被覆の鍵が合うときだけ描く(J-8428)。(3) live の木の CLICK と ANGLE の不感帯を、源の on/off でなく再生の規則と ANGLE の読みで書いた(J-8432)。ANGLE のほどきと戻しは段を通した**後**に行う(J-8433)。(4) カーソルの 1 フレームの仕事の上限は一時の待ちに限り、1 フレームに少なくとも 1 枚は描く(J-8435)。(5) 持ち上げた窓は expo の道で描き、`drop` の源は `GROUP_GRID` だけ(J-8442)。(6) 戻しの e2e に利用者のポリシーの往復、full の一覧への登録、M7 の C# launcher を足した(J-8443)。(7) Q9(置き場)をユーザー向けに書き直した(窓のモードごとの表、軽い (b) を明示。J-8440)。
- **ユーザーの決めに触れるもの**: Q9 だけ(書き直し。勧めは範囲を絞った (a) のまま)。ほかは計画の直しで済む。

### 記録: 抜けの確かめ(2026-11-19。critic の当て、第 3 版。出どころ A)

- **したこと**: 第 2 版を読むだけの確かめ手(critic)が、送りの見える道の抜け 3 つ(major)と小さな抜け 14(minor)を挙げた。統合がこの計画と段 5 の表の案に当てた(判断は 122.5 の J-8448–J-8453)。文書だけ。
- **ユーザーの問いになったもの**(黙って決めていた見える振る舞い): 送った窓が焦点を持っていたときの焦点の行き先(10 の Q10)、親の窓とダイアログを一緒に送るか(10 の Q11)。答えまで勧めで進む。
- **エージェントの選びにしたもの**(ユーザーが覆せる): 開いた概観からの送りは今の最小化と戻しの遷移を起こさず、飛行だけが動き(J-8449)。持ち上げの間の Escape と開閉のキーは送らずに閉じ、ほかのボタンは無視し、モードの出力の外で放せば取り消し(J-8451)。UI の写しは段 5 の動きと binding を外して書く(J-8405 を改めた。J-8452)。live カーソルの根の大きさの読みを決めた(J-8452)。
- **小さな足し**: 断りの表と組の規則の食い違い、`follow` を落としでも許す、live カーソルのドラッグ・アンド・ドロップと隠したカーソルと画面の録画、新しい log の行のプライバシー、census と kokectl の数、`docs/daily-use.md` の「M8 の版に移るとき」、`check-gpu.sh` の本当の絞りと `tier4-subject.sh` の結び、問いの費用を暦日にそろえた、m3 の SDK の `GroupWorkspaces` も tag をずらさないことを読んで確かめた(J-8451、J-8453)。

### 記録: K と P0(2026-11-20。出どころ A)

- **したこと**: 5 章の表の K の行と P0 の行の CPU の 2 つを、10 章の問い(Q1–Q11)の答えを待つ間、勧めで回した(ユーザーが決める振る舞いは答えを記録してから確定)。判断は judgment-log 123 章(J-8457–J-8527)。
  1. **m7 の取り込み**: m7 のマージの準備の直し(d678ab47 まで)を K の始めに `m8` へ取り込んだ(コミット 8b31b67a。ぶつかりは文書だけ、コードは m7 の門を通った木のまま。5 章の「m7 の直しの取り込み」の行の注。J-8457)。
  2. **P0**(捨てる作業木。製品の木に何も入れていない。記録は `docs/research/evidence/m8-p0/`): P0-T と P0-C1 を CPU で測った(下)。P0-C2(GPU)は回していない: 前の門の回で机の指紋が変わり(J-8256、M7 のマージの問い Q38)、ユーザーの答えを待つ(J-8524)。
  3. **段 K**: 作業者 K1(`PROTO` の段 5 の足し、prost、koke-policy の型と変換と検べ、`Command::version` の中身の版、kokeWM の [2, 5]、`tier.rs` の出の落とし、宣言の写しと UI の写し、`testdata/tier5/` の見本 5 つ、`compatibility.rs` の段 5 の下書きと J-7932 の直し)と K2(C# の Wire、`Version5Parts` と `TierGate` の外しの順と判定し直し、出荷のホスト [2, 5]、`KokeSdkApi(5)`、`records-5.txt`、skel、`Tier5FixtureTests`)。段 5 の宣言は受けて検べて運ぶが、波が来るまで描かず再生せず送らない(普段使いの見た目は変わらない。J-8481)。J-7932 の直しで段 1–4 の記録と今のスキーマの違いは出なかった。
  4. **CP-M8-1**(読む確かめ手 1 人): 合格。表と `PROTO` を記述子で 1 行ずつ照らした。指摘は軽い文書の 1 つ(F1: 表の案の 7 章の `focused` の番号と、古い行番号の引き)で、直した(123.5)。
  5. **コミット**: 8b31b67a(取り込み)と「M8 K: contract stage 5 (text shadows, live cursor, overview send), versions [2,5], the TierGate strip order, the J-7932 Shapes fix, the CPU P0s」(コードと文書、署名なし)。
- **P0-T の数(測った。i9-10850K、release、ユーザーの机が動いている間)と計画の値**(3.1):
  - 典型の題(約 900 px、半径 8): spread 0 で中央値 0.28–0.47 ms、spread 2(切った距離変換)で 0.59–1.0 ms。2 ms の内。session の版で 1.42 ms まで。 注(2026-11-20、W-T の T1): この数は箱の道のもの。製品の尺度 1、半径 8 は σ 2.67 で標本の Gaussian の道になり 0.96–1.31 ms(J-8464 の 1.3 ms の内、2 ms の目安の内。追わない。J-8538)。
  - ラスタの上限(4 M 画素)のマスク: release の中央値 42–54 ms(最大 71 ms)、session の版で 61–74 ms。推論の 50 ms を極端な場合だけ越える。関門にせず既知の際(J-6105。J-8465)。4096 論理 px の題を尺度 2 で描くと影の辺が 8192 を越えて落ちる。
  - 距離変換は**届く範囲で切った正確な形**(全画素の形と全部の場合でバイトが同じで、距離変換が 1.8–4.0 倍速い。J-8462)。**σ < 3 物理 px は標本の Gaussian**(3 回の箱は σ < 2 で最大 7–62 code 崩れ、σ 2–3 でも 10–16 code。Gaussian は最大 1.14 code。J-8464)。
  - **半径の上限は 64 を勧める**(0..=32 → 0..=64。重さは半径でなくマスクの上限で決まり、典型の r64 は 1.7 ms。J-8463)。上げるのは W-T の T1(F の前。J-8522)。段 K のコードと表は 0..=32 のまま。
  - バイト: 結果のラスタは最大 15.91 MiB、作業配列は切った形で 4 バイト/画素、最大 16.10 MiB。作業領域は 1 枚 16 MiB まで、マスクの間の持ち回しは 1 MiB まで(J-8466)。被覆を影の層の間で分けない(分けて得るのは約 0.1 ms / 影、8–9%。J-8467)。
- **P0-C1 の数(測った。look.rs の raster の写し、release)と計画の値**(3.2):
  - 外接矩形の歩きのラスタ: 24 px のリング 26 / 56 / 100 µs(尺度 1 / 1.5 / 2)、64 px の波紋 0.28 / 0.61 / 1.06 ms、256 px の 64 ノードの格子 7.1–7.6 ms(全画素の歩きで 119–122 ms)、全部の品目が根いっぱいの木 122 ms(省けない)。主のループに残る scene はリング 0.3–0.5 µs、波紋 1.1–3.9 µs、64 ノード 19–24 µs。
  - **ラスタは worker で 1 フレーム遅れ**(主のループの ≤ 100 µs に入るのはリングの尺度 1.5 まで。J-8435 の「1 フレームに少なくとも 1 枚」の下では、主のループの上限は時間を縛れない。J-8468)。J-8410 の 100 µs は主のループに残る再生、scene、受け渡しの割り当て。位置は今のとおりポインタに付き、遅れるのは絵だけ。
  - **1 フレームの画素·品目の上限は置かない**: (カーソル, 尺度) ごとに求めの枠 1 つ、最新が勝ち、間引きを数える。`cursor_animating` は最新の時刻の絵を見せるまで真(J-8435 の「最新の絵に必ず届く」を保つ)。kokectl に 1 枚の歩く画素·品目の見積りを足す(J-8470)。
  - **外接矩形は傾きの縁**: 品目の箱を自分の空間で `0.5 / stretch` だけ広げてから写し、1 画素広げる。J-8431 の「写像の後に 1 画素」は一様でない拡大で 200 フレーム中 1–144 フレーム、最大 85 code 違う。L0 に一様でない拡大の golden を足す(J-8469)。
  - 絵のバイトの丸めは `+ 0.5`(同じバイトで 2.4–2.6 倍速い。J-8470)。
  - live の木のノードの上限(案 256)は W-C が製品の scene の数で決め、凍結の候補の前に表へ(表の案 7 章の 9。J-8523)。
- **門**(CPU だけ): `scripts/check.sh` と `scripts/check-cs.sh` は緑(123.6)。GPU の門(GPU の試験、K2 が版 5 に替えた e2e の期待)と P0-C2 は Q38 の答えの後の最初の GPU の回で(J-8524)。
- **日程**: K の本当の時間は、取り込みから CP-M8-1 の直しまで約 3 時間、統合を足して約 0.15–0.2 暦日(見積り 0.75–1.25)。P0 は並べて約 1.5 時間(約 0.06 暦日、見積り 0.25–0.5)。数え直しは 6 章のとおり最初の波の後(J-8525)。W-C は worker の分だけ増える(6 章の前提が外れた)。

### 記録: 3 つの波と CP-M8-2(2026-11-20。出どころ A)

- **したこと**: 5 章の表の W-T、W-C、W-O の行を、段 K の 72272d11 から 3 つの作業木で並べて回し(05:10–12:37)、CP-M8-2 が `m8` に合わせ、合わせた木で門を回し、判断と文書を書いた。10 章の問い(Q1–Q11)は答えを待つ間、勧めで進めた(Q1 (a)、Q2 (a)、Q3 (c)、Q4–Q11 (a)。ユーザーが決める振る舞いは答えを記録してから確定)。判断は judgment-log 124 章(J-8528–J-8741 の内。章の頭の対の表)。
  1. **W-T**(ぼかした文字の影。124.1、J-8528–J-8576): fcde4944(T1: koke-text の `shadow.rs` のマスク、koke-ui の継承する `text_shadows` と描く順、再生の channel、半径の上限を 64 に)、1717918f(T2: 文字の溜めの層、見せている文字との被覆の鍵の一致、層の放しと worker の取り消し、描き、`shadow_reach`、census の 3 行、`text_shadows_dropped`)、4b308d28(T3: C# の SDK、見本 `ui-text-shadow`、L3 と e2e を書いた、`daily-use.md`)、eb6593dc(見直しの直し F1–F7。作業領域を使われない 10 秒で放す)。既定のパッケージは影を宣言しない(Q1 の勧め)。
  2. **W-C**(動くカーソル。124.2、J-8577–J-8641): b597fa11(C1: koke-ui の `Heading` と ANGLE、再生の規則 `PlayRule`、`KC/app/cursor/live.rs`、入力の結び)、0a2f7343(C2: 外接矩形のラスタ、worker `koke-cursor-raster`、live の絵の溜め、フレームの道、census と kokectl の数。C1 の止まりを直した)、622720ad(C3: SDK の `CursorLive`、見本のリングを live に、L3 と e2e を書いた、`daily-use.md`)、b5518035(見直しの直し WC-R1–WC-R4)。既定のパッケージはカーソルを宣言しない(Q6 の勧め)。
  3. **W-O**(概観で窓を別のワークスペースへ送る。124.3、J-8642–J-8696): 27555279(O1: 押しの状態機械、`send.rs`、遷移なしの `State::reassign`、bridge、kokectl の数)、37daa4da(O2: `flight.rs` と `carry.rs`、持ち上げた窓を expo の道で一番手前に描く)、87e7bfbc(O3: SDK の送り、既定の expo の `Drop(0) → SendDragged()`、C# のホストを通す家の L2、e2e を書いた、`daily-use.md`)、b598ed49(見直しの直し F1–F4)。
  4. **CP-M8-2**(124.4–124.6): 33cf5166(W-T の合わせ)、0fb11d00(W-C の合わせ)、00e36ce6(W-O の合わせと、持ち上げの上の live カーソルの L2 の行 1 つ)、統合のコミット ee0ea113(この記録、judgment-log 124 章と仮の番号の付け直し、architecture、ADR-005、ADR-020、ADR-022、ADR-031、ADR-032、README、daily-use)、見直しの直しのコミット(124.6)。
- **直した前提**(コードに従い、判断に書いた): 再生の channel は koke-ui でなく `KC/app/ui/playback/`(J-8536)。落とした影の数は census の行 `ui.text.shadows_dropped` でなく `kokectl debug ui` の数 `text_shadows_dropped`(J-8568)。影と文字の一致は `ShapeId` でなく被覆の鍵で比べる(J-8541)。製品の尺度 1、半径 8 のマスクは σ 2.67 で標本の Gaussian の道になり 0.96–1.31 ms(P0-T の 0.28–0.47 ms は箱の道。J-8538)。SDK に `Colour.WithAlpha` はない(J-8555)。live の木のノードの上限は koke-policy の `MAX_CURSOR_NODES = 64` がもう効いていた(P0-C1 の「4,096」は読み違い。J-8590)。絵のバイトの丸めは f32 の足しでは `round()` と同じでない(J-8601)。尺度の最初の 1 枚は主のループで描く(J-8605)。`SetGroup` はもともと最小化と戻しの遷移を起こさない(J-8652)。`follow` の焦点は不変条件のため一度見えている窓へ移る(J-8653)。SDK の組の誤りは `OverviewDeclaration.Of` の `OverviewException`(J-8678)。キーの送りと家族の窓も飛び、既定の expo のふつうの落としは飛ばない(J-8665、J-8666)。
- **門**(CPU だけ): どの波のどのコミットも、その木そのもので `scripts/check.sh` と `scripts/check-cs.sh` が緑。合わせた木(fa828952、faa3a82f)でも緑(124.4)。統合の木の門は 124.5 の J-8741 で、1 回目は koke-dbus の logind の既知の揺れ(J-8207)で落ち、回し直しが緑(8,108 passed、40 ignored。C# 1,623。124.6)。見直しの直しの木でも緑(124.6 の J-8756)。
- **軽い見直し**(124.6、J-8742–J-8756。14:08–14:36 ごろ): 読む見直し手 1 人と確かめ手 1 人。判定は**合格**で、重いものも、ユーザーの決めになるものもない。指摘は軽い 4 つで、どれも文書と記録の直し: 変更の記録の J-8503 の行が W-O の分だけを挙げていた(m1)、下の表の `nested_expo_drag_send` の 3 つ目の変異の文がコードの腕の形と合わず、124.3 にも同じ文があった(m2 と確かめ手が足した抜け)、統合の門の揺れを 124 章に書いていなかった(m3。確かめ手が情報に下げた)、daily-use の文字の影と動くカーソルの節に「勧めの形で、答えで変わりうる」がなかった(m4。任意の細部)。全部直した。読み手の probe(1 行の変異)で、宣言の expo の持ち上げの上の live カーソルを留めるのは合わせの L2 の行だけなことを確かめた(J-8742)。
- **GPU の回を待つ試験**(M7 のマージの問い Q38 の答えの後の最初の GPU の回。どれも書いてコンパイルしたが回していない。赤も緑もまだ見ていない。それぞれ次の 1 行の変異で赤を見る。変異は波の報告と確かめ手の案):

  | 出 | 試験 | 1 行の赤の変異 |
  |---|---|---|
  | W-T | L3 `app::headless::gpu_tests::text_shadows::a_hard_text_shadow_is_its_text_moved_at_three_scales` | `KC/elements/ui.rs` の `(f64::from(shadow.offset_x) * s).round()` を `.floor()` に(尺度 1.5 で 4.5 px) |
  | W-T | L3 同 `a_glow_is_its_hard_shadow_blurred_at_three_scales` | `KT/shadow.rs` の `if sigma < SMALL_SIGMA {` を `if sigma < 0.0 {` に |
  | W-T | L3 同 `color_glyphs_cast_their_alpha_at_three_scales` | `KT/shadow.rs` の `Coverage::over` の最初の `source[3]` を `source[0]` に |
  | W-T | L3 同 `text_shadow_masks_are_uploaded_again_after_device_losses` | `KC/app/ui/text_cache.rs` の `renew_stale` の `if refs == 0 {` を、影のマスクも数える形(`refs == 0` か `key.spec.paint` が `RasterPaint::Shadow(_)`)に |
  | W-T | e2e `nested_text_shadow::nested_text_shadow_sample`(`E2E_SMOKE`) | `KC/elements/ui.rs` の `text_shadow_pieces` の `if right <= left {` を `if right >= left {` に |
  | W-C | L3 `app::cursor::live_gpu_tests::a_live_cursors_rest_and_pressed_pictures_show` | `KC/app/cursor/declared.rs` の `take_rasters` の `Some(pictures) => pictures.take(done, &mut self.counts),` を `Some(_) => {}` に |
  | W-C | L3 同 `a_live_cursors_picture_on_hdr_is_a_still_ones` | `KC/app/cursor/live.rs` の `LiveScenes::of` の `pressed: laid(&every),` を `pressed: laid(&PointerState::default()),` に |
  | W-C | L3 同 `a_thousand_picture_changes_keep_the_compositor_images_flat` | `KC/elements/overlay.rs` の `OverlayCache::image` の `let texture = import()?;` の後に `std::mem::forget(texture.clone());` を足す |
  | W-C | L3 `app::tty::gpu_tests::device_lost::a_live_cursor_in_motion_goes_on_across_a_loss` | `OverlayCache::forget_images` の画像を外す `retain` を、何も外さない `retain`(いつも真)に |
  | W-C | e2e `nested_cursor_live::nested_cursor_live`(`E2E_SMOKE`) | 見本 `CS/samples/ui-cursor/UiCursor.cs` の `Live = new CursorLive { … },` の行を消す(か、上の `LiveScenes::of` の変異) |
  | W-C | e2e `nested_cursor_decoration::nested_cursor_decoration` の回し直し | —(見本のリングが live になったが、段 3 のホストには休みの形で届くので、変えずに緑の見込み。前からの試験) |
  | W-C | P0-C2(絵ごとに import し直すか、同じ大きさのテクスチャを書き換えるか) | —(測り。J-8411、J-8610) |
  | W-O | L3 `app::overview_draw::gpu_tests::send::a_lifted_window_s_frame_on_the_gpu` | `KC/app/overview/open/flight.rs` の `lifted` の `[1.0, 0.0, by.0],` を `[1.0, 0.0, 0.0],` に(または `KC/app/overview_draw.rs` の `scene_node` の運ぶ窓の外しを `true` に) |
  | W-O | L3 同 `the_end_of_a_flight_on_the_gpu` | `KC/app/overview/open.rs` の `OpenDeclared::moving` の飛行の項(`self.flights.moving(t)`)を `false` に(または `carry.rs` の `open.flights.landed_by(target);` を `let _ = target;` に)。 注(2026-11-21、見直しの直し): この 2 つはこの L3 に見えない(hover の動き。J-8670)。L2 `a_dropped_window_flies_to_its_tile_and_frames_stop_once_it_landed` が両方で赤(judgment-log 127.7 の J-8812)。この L3 の赤は `KC/app/overview/open/flight.rs` の `Flight::landed` の `self.progress.is_done(t)` を `false` に(「at rest」。J-8813) |
  | W-O | L3 同 `a_device_loss_while_lifted_sends_nothing_on_the_gpu` | `KC/app/effects.rs` の `self.end_overview(End::Rebuilt);` を消す |
  | W-O | e2e `nested_overview::nested_expo_drag_send`(`E2E_SMOKE`) | `KC/app/overview/modes/contract.rs` の `OverviewTrigger::Drop(place) => On::Drop(*place as usize),` を `On::Click(...)` に(または `CS/Koke.Policy.Defaults/Overview/Expo.cs` の `Drop(0) → SendDragged()` の行を消す、または `KC/app/overview/open/pointer.rs` の `=> self.declared_send(send, Some(lift)),` を `=> { let _ = (send, lift); }` に) |
  | K | GPU の門(`scripts/check-gpu.sh` の smoke、波ごとの `-p kokewm-core` の絞り、F の full) | —(前からの GPU の試験の回帰の門。報告に変異はない。J-8524) |
  | K | e2e の出荷のホストの Hello の期待 `version=5`(`nested_policy.rs` の `nested_policy_reset_bundle`、`ui_sample_session` を使う回、`nested_policy_ui_default_package`、`nested_effects_source.rs` の `nested_last_good_restart`、`nested_m7_m6_m7_round_trip`、`nested_m6_m7_first_move`、`nested_tier4_host_without_default_package`、`nested_m6_skel_policy_on_sdk4`、`nested_m7_m6_m7_round_trip_with_the_users_policy`、`nested_m6_m7_first_move_with_the_users_policy`。J-8505) | `CS/Koke.Policy.Host/PolicySession.cs` の `ProtocolVersion = 5` を `4` に(報告にない変異で、統合の案。J-8736) |

  注(2026-11-21、GPU の回): 表の行は全部回した(下の記録「GPU の回」。judgment-log 127.2–127.5)。どれも緑で、どの行も 1 行の変異で赤を見た。替えたもの: W-T の 4 行目(ロスト)の変異は、試験の確かめでなく溜めの帳簿の中の引き算の溢れで落ちたので数えず、同じ考えの別の 1 行(`KC/app/ui/text_cache.rs` の upload の列に影のマスクを入れない)で赤を見た(J-8784)。W-C の e2e の行は、初めの形(見本の `Live` の行を消す)では見本のポリシーが読み込まれずに落ちたので、もう 1 つの形(`LiveScenes::of` の変異)で赤を見た(J-8791)。W-O の 2 行目(飛行の終わり)は、2 つの変異のどちらでも緑のまま(J-8798。judgment-log 付録 A の「M8 の GPU の回の開いた点」)。直し 4 の GPU の L3(125.2 の J-8318)も回し、緑と赤を見た(J-8787)。 注(2026-11-21、見直しの直し): W-O の 2 行目の 2 つの変異は L2 の赤に移し、この L3 は飛行が着かない変異で赤を見た(上の行の注。judgment-log 127.7 の J-8812–J-8814)。

- **日程**: 3 つの波は並べて約 7.5 時間(約 0.3 暦日。見積り 1.5–2.25)。6 章の数え直しの注(J-8445、J-8525、J-8737)。CP-M8-2 は 12:40 ごろ(最初の合わせ 33cf5166 は 12:42)から見直しの直しのコミットまで約 2.5 時間(約 0.1 暦日)(見積り 0.25–0.5 暦日): 合わせ 2 つと門で約 45 分(13:25 まで)、統合で約 40 分(14:08 まで)、軽い見直しで約 30 分(14:36 まで)、直しと門で約 30 分。
- **残り**: GPU の回(上の表と P0-C2。Q38 の答えの後)、10 章の答え、F(凍結の候補、互換の行列、`tier4-subject.sh`、M6 の本物の SDK の段 3 の follower(J-8658)、`daily-use.md` の「M8 の版に移るとき」(J-8685))、S13、R。

### 記録: ユーザーの答え(2026-11-20。出どころ U)

- **答え**: 10 章の Q1–Q11 は「全部おすすめで」: Q1 (a)、Q2 (a)、Q3 (c)、Q4 (a)、Q5 (a)、Q6 (a)、Q7 (a)、Q8 (a)、Q9 (a)、Q10 (a)、Q11 (a)。持ち上げの間のカーソルの形(J-8718。指揮が聞いた)は「こだわりなし」で、今のまま(kokeWM は自分の形を出さず、REPLACE の live カーソルは見えたまま)。判断は judgment-log 126 章(J-8757–J-8771)。
- **当て方**: どれも 3 つの波が勧めの形で作ったものなので、コードと試験は変えない。答えを待つとした文(この計画の 3 章、5 章、6 章、10 章、段 5 の表の案、`docs/daily-use.md`、ADR-031、ADR-032、architecture、README)を、決まったと書き直すか日付の注を足した。段 5 の表の案 7 章の 2、3、4、8 は閉じ、契約の面は変わらない(`CursorLive.mark = 2` と `OverviewSend.window.focused = 10` は足さず、空けておくだけ)。
- **Q38**: M7 のマージの問い Q38 はユーザー自身の試みで、閉じた(judgment-log 121.10 の J-8276)。上の記録「3 つの波と CP-M8-2」の GPU の回を待つ試験の表と P0-C2 は、次のワークフローの GPU の回で回す(J-8769)。
- **m7 の取り込み**: m7 のマージの書類(4fb38bad。121.10、ADR の状態、S12 の閉じ)を文書だけで取り込んだ(ac6bde09。J-8770)。ユーザーは `main` の早送りを承認した(121.10 の J-8279。早送りは指揮がする)。Q38 が見せた画面共有の不具合の直しは m7 の普段使いの直し 4(枝 `m7-fix4`、judgment-log 125 章)で、コードを含むので、F の前に `m8` に取り込み、全部の門を回す。
- **残り**: GPU の回、普段使いの直し 4 の取り込み、F(上の記録「3 つの波と CP-M8-2」の「残り」から 10 章の答えを除いたもの)、S13、R。

### 記録: GPU の回(2026-11-21。出どころ A)

- **したこと**: M7 のマージの問い Q38 の答え(judgment-log 121.10 の J-8276)で待ちが解けた GPU の回を、M7 の普段使いの直し 4 の取り込み(1af4e998。judgment-log 127.1)の上で、1 つの作業木 `target/wt-m8` で順に回した(01:09–06:11): GPU-T(W-T と直し 4 の GPU の L3)、GPU-C(W-C と P0-C2)、GPU-O(W-O と段 K の版 5 の e2e の期待)、GPU の門。判断は judgment-log 127.2–127.6(J-8782–J-8810)。記録は git の外の `target/m8/gpu/`。
  1. **表の行は全部回した**(上の記録「3 つの波と CP-M8-2」の表): L3 11 本、e2e 3 本、`nested_cursor_decoration` の回し直し、P0-C2、段 K の GPU の門と版 5 の e2e の期待 11 本。どれも緑で、どの行も 1 行の変異で赤を見た(W-T のロストの行は同じ考えの別の 1 行、W-C の e2e は表のもう 1 つの形)。ただし W-O の飛行の終わりの L3 は表の 2 つの変異のどちらでも緑のまま(J-8798。開いた点)。 注(2026-11-21、見直しの直し): 閉じた。表の 2 つの変異は L2 で赤、この L3 は `Flight::landed` の変異で赤(judgment-log 127.7 の J-8812、J-8813)。直し 4 の GPU の L3(125.2 の J-8318)も初めて GPU で回し、緑と赤を見た(J-8787)。
  2. **直し**(どれも試験の誤りで、製品の誤りはなかった。試験だけのコミット 4 つ。どれもその木で `scripts/check.sh` と `scripts/check-cs.sh` が緑):
     - 6411d062: e2e `nested_text_shadow_sample` の色の見分けが `saturating_add` で白を青にも金色にも数え、「金色がない」画面が来なかった。和を u16 で取る(閾値は同じ。J-8785)。
     - 67523bed: L3 `a_thousand_picture_changes_keep_the_compositor_images_flat` がホストにバッファを返さず、器具の swapchain が尽きた。フレームごとに返す(J-8789)。
     - 9a4ed32b: W-O の L3 は格子のフレームより前の時刻に押していた(宣言の値が開きの初めに戻る。J-6964)。持ち上げた窓はタイルの光で見る(J-8668)。e2e は expo が開き終わるのを待ち、空いたタイルに expo の背景を期待し、落とした角を 1/32 px の内で見る(J-8795、J-8796)。
     - 30ab1605: 段の e2e 2 本が、段 K の kokeWM の [2, 5](J-8484)と、W-O の既定の expo の `drop` が段 4 のホストで外されること(J-8676)を知らなかった。smoke の `nested_stage1_host_is_refused` は段 K から落ちていた(J-8803、J-8804)。
  3. **P0-C2**(`docs/research/evidence/m8-p0/P0-C2.md`。J-8792、J-8793): 144 Hz で 10 秒、絵の大きさ 28–256 px。session の版の 1 回の変化の中央値は、今の import が 18.7–23.6 µs(見本のリングの大きさ。p99 56.5–80.3 µs)、同じテクスチャの書き換えが 6.6–9.2 µs。差は大きさによらず 11–16 µs と片付けの 0.7–4.1 µs で、144 Hz で毎フレーム絵が変わっても 1 秒に約 1.7–2.7 ms(推論)。128 px と 256 px ではどちらの道も p99 が 166–215 µs(staging への写し)。合成器の画像は平ら、検証の誤り 0。**決め: 今の絵ごとの import のまま**(J-8610 のまま、J-8411 を閉じる)。書き換えは 9 章の性能の際(J-6105)。
  4. **GPU の門**(J-8801–J-8805): core の段(`--tier full -p koke-gpu -p koke-render -p kokewm-core`)は GPU の試験 6,817 本と `headless_color_budget` が通った。kokewm の段(`KOKEWM_SHELL_SOAK_SECS=600`)は 1 回目に既定の回しが 836 本のうち 834 本(上の 30ab1605 の 2 本。揺れでない)、直しの後に 836 本全部、ignored の回しはどちらも 21 本全部(600 秒の soak、4K60 の画面の写しを含む)。揺れはなかった。
- **回し方**: GPU は render node だけ(`scripts/check-gpu.sh` と e2e の道。ロストは注入だけ)。緑と赤は 1 回の回しに試験 1 つ(段の終わりの確かめはまとめて 1 回)。build、試験、GPU の前にユーザーのセッションの待ちの道具を通し、どの GPU の命令の後も机の指紋を基と比べた(83 回、どれも変わらない)。e2e は `check-gpu.sh` の e2e の道を写した道具で回した(`tty-run.sh` を走らせないため、build の ID は同じ命令で求めた)。
- **門**: GPU の段の 4 つのコミットは、どれもその木で `scripts/check.sh`(Rust 8,117 passed、40 ignored)と `scripts/check-cs.sh`(C# 1,623)が緑。この記録のコミットは文書だけの門。
- **日程**: GPU-T 約 0.9 時間、GPU-C 約 1 時間、GPU-O 約 0.9 時間、門 約 2.1 時間(kokewm の段の 2 回で約 1.6 時間)。合わせて約 5 時間(約 0.2 暦日)。
- **見直しと直し**(judgment-log 127.7。J-8811–J-8825): 読む見直し手 1 人と確かめ手 1 人が読んで合格(重いものなし。確かめ手が M1 を軽いに下げた)。指摘 7 つと確かめ手の足した抜け 5 つを直した: 飛行の終わりの L3 の赤(表の 2 つの変異は L2 で赤、L3 は飛行が着かない変異で赤)、試験のファイル 4 つの古い注(コメントだけ)、P0-C2 の予算の言い方(見本のリングの大きさで。128–256 px の p99 の越えは 9 章の既知の際)、記録の注(C# の DLL の版の文字列、製品の調べの行の戻し、捨てる作業木でない理由、`worker-m8` の外の subject の置き場)。ユーザーの番になるものはない。
- **残り**: F(凍結の候補、互換の行列、`tier4-subject.sh`、M6 の本物の SDK の段 3 の follower(J-8658)、`daily-use.md` の「M8 の版に移るとき」(J-8685)、文字の影の届きの L3 を決める(J-8738)、飛行の終わりの L3 を強めるか決める(J-8798)。F の前に、`m7` の a5444db5 の後の 4 つのコミット(d394e7dd、86560e72、cdbffb3a、91e659a6)を取り込み、全部の門を回す(J-8806))、S13、R。 注(2026-11-21、見直しの直し): 飛行の終わりの L3 は決めた(強めない。judgment-log 127.7 の J-8813)ので、F の項から外す。 注(2026-11-21、直し 4 の後の分の取り込み): 4 つのコミットは取り込み、合わせた木で CPU の門を回した(judgment-log 127.8)。

### 記録: F(2026-11-21。出どころ A)

- **したこと**: 5 章の F の行を、1 つの作業木 `target/wt-m8` で 4 つの作業(FA、FB、FZ、MD)に分けて順に回した(08:09 から)。どの作業も、その木で `scripts/check.sh` と `scripts/check-cs.sh` が緑で、署名なしのコミット 1 つ(MD は門の後の揺れの記録の文書だけのコミットも 1 つ。C# の知っている揺れ: J-8890)。判断は judgment-log 128 章(J-8833–J-8890)。記録は git の外の `target/m8/f/`。F の前に、`m7` の直し 4 の後の分(91e659a6 まで)を取り込んだ(7bf2dd61。judgment-log 127.8)。
  1. **FA**(80ab161f。128.1): M7 の subject `scripts/tier4-subject.sh`(91e659a6 を固定。J-8833)を足し、`check-gpu.sh` の full の段に結んだ。段 5 の行列の e2e 5 本(`nested_stages_tier5` の (i)–(iii) と M6 の本物の SDK の follower、`nested_cursor_live_hosts_5_4_3_2`)を、GPU で緑と 1 行の変異の赤で見た(follower の行は同じ考えの 2 つの変異で緑のままで、別の考えの 1 行で赤。J-8842)。
  2. **FB**(746fcbd1。128.2): ロールバックの往復の e2e 4 本(`nested_rollback_tier5`: 写しの往復を M7 と M6 で、利用者のポリシーと SDK 5 の源を M7 で)、モードが開いている間の版 5 から 4 へのホストの切り替えの L2、live カーソルの HDR と回した出力のプレーンの L2、文字の影の届きの L3。
  3. **FZ**(c221ad7f。128.3): 段 5 の凍結の候補 `frozen/tier5.binpb`(46,706 バイト、SHA-256 `8fa222de…a581e9`。2 回作って同じバイト。注(2026-11-24、judgment-log 132 章): 段 5 の改めで作り直した。46,875 バイト、`6c9f5fb8…b6b0a7`。頭の注。注(2026-11-27、judgment-log 144.4): 段 5 の 2 度目の改めでまた作り直した。46,903 バイト、`9db9f584…738b02`。頭の注)、`compatibility.rs` の段 5、L2 `tier5_matrix`(5 つの始め × 6 つの接続)、凍結の表の頭を「凍結の候補」に、ADR-022 の追記「M8 の段 5(凍結の候補)」。
  4. **MD**(6f1a023e と、門の揺れの記録の文書だけのコミット。128.4): 合わせた release の測り(記録だけ。`docs/research/evidence/m8-meas/`)と、そのための測りの試験 2 つ(live カーソルの割り当て、送りの持ち上げと飛行。どちらもどの build でも回る短い回つき)、S13 の紙 `docs/design/m8-s13-checklist.md`、`docs/daily-use.md` の節「M8 の版に移るとき」、この記録、README、architecture。
- **製品の振る舞い**: F は変えていない。足したのは試験、記録、文書、scripts と、`testkit` の feature か `cfg(test)` の後ろの試験の読み口(写しの頭の段の読み、e2e の助けの `pub(crate)`、`DeclaredCursors::rasterize_on_a_worker`)だけ。
- **測り**(記録だけ。J-6105。`docs/research/evidence/m8-meas/`): M7 の F の 20 の回を M8 の木で同じに回し、M8 の 4 つを足した(24 回。合わせた測りは 2 回)。合わせた測りは M7 の幅の内か近く、出力のフレーム + そのループの UI の仕事は 868 µs に対して越え 0(最長 609.7 µs)。live カーソルの主のループの分は出力のフレームごとに p99 ≤ 59.1 µs(割り当て 100 µs。越えは止まりの 1 フレーム 101.7 µs だけ)、静まった後はラスタもフレームの求めも 0。送りの持ち上げと飛行のフレームは全部 150 µs の内(最長 128.1 µs)。影の worker は製品の典型の形で約 1.0–1.3 ms、最悪の形で約 3.7 ms。越えは記録だけ: 道具 7 の UI の時計の例外 2(回に 1 まで。装った 4096 ノードの worker の木の公開の 1 単位)、記録 9 の越えの数、E4 の 50 窓、S3 の 2 つ、概観の最長の 1 フレーム 3 つ(judgment-log 128.4 の J-8884)。
- **門**(2026-11-21、F の門。judgment-log 128.5 の J-8891–J-8899): F の最後の木 41f305cb(木 a7fc045c)で、待ちの道具と机の指紋を通して順に回した(12:02–13:14)。`scripts/check.sh`(Rust 8,137 passed、42 ignored)と `scripts/check-cs.sh`(C# 1,623)が緑。`scripts/check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` は GPU の試験 6,833 本と `headless_color_budget` が通った。kokewm の段(`KOKEWM_SHELL_SOAK_SECS=600`。build の ID を同じ命令で求める写しで、段 2–4 の subject を作ってから)は既定の回し 842 本全部、ignored の回し 28 本全部(F の e2e 9 本、600 秒の soak、4K60 の画面の写しを含む)が通った。落ちたもの、揺れ、直しはない。GPU の命令の後の指紋の比べは 2 回とも変わらない。記録は `target/m8/f/gate/`。
- **見直しと直し**(2026-11-21、judgment-log 128.6。J-8900–J-8918): 読む見直し手 1 人と確かめ手 1 人が F を読み、おおむね健全で、S13 の前に直すものが 2 つ(major)。指摘の全部を当てた: `tier5_matrix` の赤を見ていなかった 3 本を 1 行の変異で赤にした(壊れた写しの行は、準備の確かめを製品の読みから独り立ちさせてから)。S13 の紙の 1、3、4、5 を kokectl の出力と SDK に合わせた。凍結の表 4 章の 6 つ目の見本を `unknown-enum-from-policy-tier5`(from_policy。`UiProperty` はポリシーからしか行かない)として入れた。C# の知っている揺れ(J-8890)は少なくとも 5 回目で、M8 の外の別の直しにする(付録 A)。製品の振る舞いは変えていない。GPU は使っていない。
- **残り**: F の 2 つ(full の GPU の段そのもの `scripts/check-gpu.sh --tier full`(J-8847、J-8861)、凍結の表 4 章の見本 `unknown-enum-to-policy-tier5`(J-8872))、S13(ユーザー。`docs/design/m8-s13-checklist.md`)、R(Codex、直し、凍結の表 7 章の 5 の値、最後の凍結)。`main` へのマージはユーザーの承認のとき。 注(2026-11-21、F の門): full の GPU の段は回し、緑(上の「門」)。F の残りは見本 `unknown-enum-to-policy-tier5` だけ。 注(2026-11-21、F の見直しの直し): 見本は `unknown-enum-from-policy-tier5` として入れた(下の「見直しと直し」)。F の残りはない。残りは S13(紙は見直しに合わせて直した)と R。 注(2026-11-23、直し 5 の取り込み): M7 の普段使いの直し 5(枝 `m7-fix5` の 81348887 まで。ログアウトの SIGHUP でポリシーのホストの実行を正しく終える。judgment-log 125.8–125.10)を `m8` に取り込み、合わせた木で CPU の門を回した(judgment-log 128.7)。R に開いた点を 1 つ足した: 新しい版の最初のログインで、last good の組み直しが取り消しの期限で止まったときの組み直し(付録 A の「M8 の F の開いた点」の (6))。残りは S13 と R。
- **日程**: F は 08:09 から MD のコミットまで約 4 時間(約 0.17 暦日。見積り 0.75–1.25)。FA 約 1 時間、FB 約 1.2 時間、FZ 約 0.7 時間、MD 約 1 時間。 注(2026-11-21、F の門): 門は約 1.2 時間(12:02–13:14)。

## 1. 目的と範囲

### 1.1 目的

- ユーザーの 3 つの求めを、C# が宣言し Rust が毎フレーム評価する形(毎フレームの往復なし)で満たし、普段使いの版に入れる。
- 契約の段 5 として足し、段 3 と段 4 の凍った面は変えない。段 [2, 4] のホストは何も変えずに動き続ける。

### 1.2 範囲(入れるもの)

| 項目 | 中身 | 波 | 出どころ |
|---|---|---|---|
| ぼかした文字の影 | `UiStyle.text_shadows`。文字の被覆を spread だけ膨らませ、ぼかした影のマスクを text worker が CPU で作り、今の平面の道で影の色を tint にして描く。色、ずれ、不透明度は作り直さずに動く | W-T | U: 頼み 6、J-8158、J-8159、範囲の答え |
| 動くカーソル | `DeclareCursor.live`(押しに数えるボタン)、`UiInputComponent.ANGLE`。kokeWM がカーソルごとに Selection、Transition、track、binding を再生し、見た目が変わったときだけラスタし直す。波紋は木の中の押しの track(10 の Q5) | W-C | U: 頼み 8、Note 8、J-8159、範囲の答え |
| 概観で窓を別のワークスペースへ送る | `OverviewAction.send_window`、`OverviewInput.on.drop`、`WindowChanged.overview`。expo で窓を持ち上げて別のワークスペースのタイルへ落とす。kokeWM が決まりで当てる | W-O | U: 2026-10-23 の求め、J-3454、ADR-032 決定 15、A12(J-7987) |
| 段 5 の共通の配管 | 版の範囲 [2, 5]、`Command::version` の中身の版、`TierGate` の外し、SDK の API 5、`testdata/tier5/`、J-7932 の `Shapes` の直し | K | ADR-022 決定 1、5 |
| 段 5 の凍結 | `m8-stage5-freeze.md`、`frozen/tier5.binpb`、互換の行列 | F と R | ADR-022 |

### 1.3 範囲の外

- **A3**(ユーザーが選ばなかった段 5 の小さな違いの束。ADR-022 T10 の「段 5 へ回したもの」): J-6256 の閉じる相と OPEN の向き、F1 の出力の尺度、S4/F1 のキーのきっかけ、S1 の OPEN による背景の α。段 5 の後も既知の違いのまま。
- **概観の UI のノード**(概観の中の文字と箱): `OverviewNode` の 6 は予約のまま(J-5557)。
- **はみ出し**(overhang): 頼み 7「今はしない」(J-8157)。
- **ポリシーの overlay の場所**: `UiDeclare` の 3 は予約のまま(A8、J-5373)。
- アイコン、画像、カーソルの木の文字の影(10 の Q2 で (b) を選ばない限り)。GPU のぼかしの pass。
- 動いている間のカーソルを cursor plane に載せること(10 の Q4 で (b) を選ばない限り)。押した点に残る波紋(10 の Q5 で (b) を選ばない限り)。
- ANGLE をデコレーションと効果で使うこと、live の木の WINDOW_DRAG/RESIZE(後の段で断りを外すだけで広げられる。J-8407)。
- 出力をまたぐ送り、送りを断る問い(要求の形)、frame のプログラムが持ち上げの状態を読む記号(J-8413–J-8415)。
- ワークスペースの UI(パネル、バー)、wheel とタッチパッドの Interaction(2026-10-23 のまま)。

## 2. 今あるもの(9764574a)

### 2.1 文字

- 文字は CPU で色を焼き込んだ RGBA にラスタする: `RasterSpec { scale, color, subpixel_x }` と `RasterKey { shape, spec }`(`KT/raster.rs:18-42`)。箱の外のインクは切る(`:44-46`)。1 辺 8192 px、4 M 画素まで(`:13-16`)。マスク、膨らまし、ぼかし、ずらした写しはない。
- text worker は 1 本のスレッドで、スロットごとに最新の求め、上限は求め 256 / 8 MiB、結果 64 / 16 MiB、1 回の受け取り 1 MiB(`KT/worker.rs:1-15`、`:43-53`、`:109-140`)。
- 色の道(ADR-031 決定 22): 文字は色を不透明で作り、色の α、不透明度、tint を GPU で掛ける(`KC/app/ui/paint.rs:9`、`:41-63`)。RGB の色のばねは毎フレーム作り直す(J-4902)。
- 文字の溜めは 3 段(形、CPU、GPU)。持ち手は (窓, ノード, 出力)、求めは (文字, スタイル, 幅, spec)(`KC/app/ui/text_cache.rs:6-10`、`:79-102`)。GPU の LRU 32 MiB / 128、使用中 128 MiB、1 ループの upload 1 MiB(`:115-157`)。ロストの後は CPU の写しから upload し直す(`:34-36`)。census は `gpu.image.ui_text` と `ui.text.raster_bytes`(`:55-57`)。
- 箱の影は SDF の角丸矩形の Gaussian(σ = 半径 × s / 3)と切り抜き(`KC/elements/ui.rs:606-633`)。アイコンは SDF の線(`:636-644`)。文字は箱の左右で切った帯の平面(`:670-720`)。blend は Aero の `UiPiece::Blended` が包む(`:199-202`、`:441-442`)。
- koke-ui の描く順: 影、backdrop、塗り、縁、中身、子(`KU/scene.rs:8`、`:284-337`)。`Look` に文字の影はない(`:29-56`)。継承する文字の項目は `KU/resolved.rs:145-155`、`:236-245`。
- `shadow_reach` は `Paint::Shadow` だけを数える(`KC/app/decoration.rs:344-369`)。カーソルの木は文字、アイコン、影を描かない(`KC/app/cursor/look.rs:15-18`)。
- 契約: `UiStyle` は 1–14、21–25、30–35、40–47 を使い、20 と 24 は予約。36 は空き(`PROTO:1161-1215`)。`UiShadow`(`:1336-1347`)、`UiProperty` 1–9(`:1581-1599`)、`UiBindTarget` 1–10(`:1611-1623`)。段の判定は `shader_filled` の bool で 3 か 4(`KP/contract/ui.rs:62-104`、`KP/contract/cursor.rs:77-88`)。
- SDK: `UiStyle.Shadows`、`Shadow.Of/Drop/Glow`(`CS/Koke.Policy.Sdk/Decorations/Fills.cs:51-64`)、`Resolver` の `MaxShadows`(`Resolver.cs:53`)。既定の題に影はない(`CS/Koke.Policy.Defaults/DefaultDecoration.cs:65-74`。見た目は Wayfire に合わせてある、`:12-13`)。
- 写し: UI の写し `KOKEUILG` は段 3(`KC/app/ui/last_good/format.rs:27`)で、M6 のビルドと共有。段 4 の塗りを持つ段は書かない(`KC/app/ui/last_good.rs:509-528`。J-7536。段 4 の写しの UI の部分はユーザーの B3 のまま)。

### 2.2 カーソル

- 木の look は宣言のときに休みの形で 1 回 layout(`KC/app/cursor/look.rs:93-162`、`AtRest` は `:135`)し、(カーソル, 尺度)ごとに CPU で 1 回ラスタする(`:179-198`)。`Canvas::each` は品目ごとにキャンバスの全部の画素を回る(`:343-358`)。1 辺は既定 24 px、上限 256(`:32-38`)。
- 絵は (カーソル, 尺度) ごとに溜める(`KC/app/cursor/declared.rs:162-170`、`:209-233`)。ポリシーのカーソルの絵に census の行はない(テーマの画像だけ `cursor.images`、`KC/cursor/cache.rs:15`)。
- 見せる順は hover > 窓 > どこでも(`declared.rs:235-257`)。ロック中、出力の外、隠すときは出さない(`KC/app/cursor.rs:355-360`)。REPLACE は kokeWM 自身の grab と縁の形に譲る(`:387-394`、J-4597)。
- ポリシーのカーソルは**いつも合成**(`KC/output/planes.rs:533-534`)。DECORATE では普通のカーソルはプレーンに残り、ポリシーの絵だけがタイルに入る(`KC/elements/overlay.rs:320-336`)。`OverlayCache::image` は絵の `Rc` が変わるたびに新しいテクスチャを import する(`:151-180`)。
- フレームの求めは `output_animating`(`KC/app/windows/visual.rs:263-269`)で、カーソルを含まない。`scene_cursor_decoration(id)` は目標時刻を受けない(`KC/app/windows.rs:607`)。
- ボタンは `KC/app/input/pointer.rs:221-302` を通り、押している組は `Input.buttons`(`KC/app/input.rs:92-93`)。どの押しもここを通る(クライアント、デコレーション、Mod+ドラッグ、概観、pick)。押しはポリシーに届かない。
- 角の入力はない: `UiInputComponent` は X、Y、LENGTH、VELOCITY_X/Y、SPEED(`PROTO:1636-1646`)。koke-ui の `Input` は押した点を Press の起点にする(`KU/animate/interaction.rs:17-26`、`:37-73`)。速度の窓 100 ms、上限 20,000 px/s(`KU/limits.rs:83-85`)。
- デコレーションの再生は `WindowMotion`(`KC/app/ui/playback/window.rs:148-159`)。`source_on` は Pointer を「ノードの上」と読む(`:756-765`)。
- 契約: `DeclareCursor` は 1–6(`PROTO:1715-1725`)。`CursorLook.tree` の注と SDK は「尺度ごとに 1 回描き、hover と pressed は変えない」と言う(`PROTO:1668-1676`、`CS/Koke.Policy.Sdk/Ui/UiCursor.cs:24-28`)。`ui::check::cursor_tree` は binding、track、pressed を受けて無視する(`KP/ui/check.rs:119-148`)ので、段 3/4 のホストもそういう木を送れる(だから live は明示の opt-in)。
- 既定のパッケージはカーソルを宣言しない(見本 `CS/samples/ui-cursor/UiCursor.cs` だけ)。カーソルはどちらの写しにも入らない(ホストがいない間は普通のカーソル)。M6 は波紋を「wire に起点ときっかけがない」として後に回した(`docs/design/m6-plan.md:1879`、J-414)。

### 2.3 概観の送り

- `OverviewAction` は 1–8(`PROTO:2278-2298`)で送りはない。`OverviewInput.on` は key 1、click 2、release 3(`action = 4` は oneof の外。`:2301-2311`)。`OverviewDrag` はモードの値を引くもの(cube の回し)で窓を持ち上げない(`:2313-2343`)。`WindowChanged` は 1–3(`:223-229`)。`ChangeReason` の新しい値は足せない(Rust の読みは知らない値を `BadEnum` で断る。`KP/wire/convert.rs:334-339`)。
- 既定の expo(`CS/Koke.Policy.Defaults/Overview/Expo.cs:118-154`)は `GroupGrid`、GROUP の型紙 "Tile" 1 つ、`PointerChooses`、矢印 `Direction`、1–9 `Number`、Return/space `ShowGroup`、`Click(0)` は `ShowUnderPointer`。cube(`Cube.cs:123-148`)は押しを回しに使う。
- kokeWM は押した時にクリックの動作をする(`KC/app/overview/open/pointer.rs:142-160`)。`show_under_pointer` は GROUP のノードの逆写しの点の下の窓を探す(`:165-190`、`KC/app/overview/declared/rules.rs:152-163`)。放しは `OverviewDrag` の snap だけ(`pointer.rs:219-`)。動作は `KC/app/overview/open.rs:588-667`。
- 項: `GROUP_GRID` はモードの出力の格子だけ(`KC/app/overview/modes/world.rs:320-336`)。縮図は 1 フレームに新しく 6 枚まで(`KC/app/thumbnails.rs:39`)。ノードは homography、切り、tint、窓ごとの位置を持つ(`KC/elements/declared.rs:56-96`)。`Homography::then` がある(`crates/koke-geom/src/projective.rs:158`)。
- 今ある「別のワークスペースへ」はポリシーの側だけ: `GroupWorkspaces.TakeAlong`(`CS/Koke.Policy.Sdk/GroupWorkspaces.cs:171-185`)を skel の既定のポリシーが Ctrl+Shift+Mod+矢印に結ぶ(`data/skel/policy/Default.cs` の `Workspaces(…, takeWith: …)`)。kokeWM の側の前例は、移動の落としで別の出力の見せるワークスペースへ入れる `join_dropped_group`(`KC/app/interactive.rs:746-770`)で、ポリシーは `WindowChanged{INTERACTIVE}` で知る(`KC/app/policy/bridge.rs:228-232`)。同じ出力の上のワークスペースの付け替えと `Place` は家を保つ(J-8096)。

### 2.4 段の仕組み

- 版の範囲: kokeWM [2, 4](`KP/session.rs:20-26`)、出荷のホスト `ProtocolVersion = 4, MinProtocolVersion = 2`(`CS/Koke.Policy.Host/PolicySession.cs:53`)、SDK の API 4(`CS/Koke.Policy.Sdk/IPolicy.cs:4`)。
- Rust の門: `Command::version`(`KP/contract.rs:911-951`)。`DeclareOverview` は定数 4(`:946-950`)。C# の門: `TierGate.VersionOf` と `WithoutVersion4`(`TierGate.cs:20-58`、`:175-237`)。後の段の部分は外して送り、種類ごとに 1 回ログ。
- 宣言の写し `KOKEDCLG`、`FORMAT = 1`、`STAGE = 4`(`KC/app/declared_copy/format.rs:44-48`)。別の段の写しは丸ごと使わない(`:88-89`)。段は版 4 の束として検べ直す(`KC/app/declared_copy/tier.rs:301`)。
- 凍った記述子 `frozen/tier1-4.binpb` と `compatibility.rs`(`KEPT_FOR_LATER` は `Command`/`Event` 100–199、`UiDeclare` 3、`OverviewNode` 6。J-7932: `Shapes` は列挙の reserved を見ない)。

## 3. 設計

原則: C# が宣言し Rust が評価する。毎フレームの往復なし。新しい溜めには最初から上限、使われない時間、忘れ、census の行。デバイスロストで続く。断りは種類ごとに 1 回書き、クライアントを切らない。

### 3.1 ぼかした文字の影(W-T)

**契約(段 5)**: `UiStyle.text_shadows = 36`(`UiTextShadows`)。新しいメッセージ `UiTextShadows { repeated UiTextShadow items = 1; }`、`UiTextShadow { color = 1; radius = 2; offset_x = 3; offset_y = 4; spread = 5; optional UiBlend blend = 6; }`(番号は `UiShadow` と同じ並び)。`UiProperty.UI_PROPERTY_TEXT_SHADOWS = 10`、`UiBindTarget.UI_BIND_TARGET_TEXT_SHADOW_MIX = 11`。意味:

- 文字の項目なので**継承する**(ない: 親の解いた値。空で在る: 影なし)。文字のノードの空でない文字の下にだけ描く(アイコン、画像、client area には描かない。カーソルの木は文字を描かないので影も描かない)。描くだけで、レイアウト、当たり、insets に効かない。後ろから前へ。
- 半径は箱の影と同じ読み(σ = 半径 / 3、0 は硬い縁)。spread はぼかす前に輪郭を太らせる量(半径 0 なら縁取りの太さ。Note 6 の問いへの答え)。
- 上限(J-8403): 4 個まで(越えれば `INVALID`)、半径 0..=32(P0-T が許せば F の前に 64)、spread 0..=16、ずれ ±64 論理 px(範囲の外は clamp、NaN と無限は宣言を断る)。`DeclarationLimits` では知らせない(固定の形の上限。`MAX_SHADOWS` と同じ)。 注(2026-11-20、P0-T。測った): 半径は 64 を勧めた(J-8463)。W-T の T1 が定数 `MAX_TEXT_SHADOW_RADIUS` と表の案を 0..=64 にする(F の前。J-8522)。 注(2026-11-20、W-T の T1): 半径の上限を 0..=64 にした(定数、`PROTO` の注、表の案 1.2、1.6、7 章の 1。J-8528)。koke-ui は契約の上限 4 つを clamp のために写し、kokewm-core の L0 が等しさを留める(J-8534、J-8574)。
- 動き: `TEXT_SHADOWS` は同じ数と blend の影の色とずれを動かし、半径と spread はすぐ切り替える(作り直しが要る)。`TEXT_SHADOW_MIX` は影の色を `mix_to` へ。文字の色の α は影に掛けない(CSS と同じ。不透明度は両方に掛かる)(J-8404)。

**Rust の評価**:

- koke-text の新しいモジュール `shadow.rs`(1 文: 「1 つの文字の列の被覆を spread だけ膨らませ、ぼかした影のマスクにする」): 同じ形、尺度、subpixel、同じ箱の切りの被覆(色のグリフは α)→ 余白 `ceil((radius + spread) × s) + 1` 物理 px → spread は正確な Euclid 距離変換(O(N))→ 3 回の箱のぼかし(σ = radius × s / 3)→ 白の premultiplied RGBA8。`RasterSpec.color` を `RasterPaint::{Color, Shadow(ShadowSpec)}` にする。マスクの鍵(= 作り直しの条件)はフォントの世代、形、尺度、subpixel、切り(room)、半径、spread で、色、ずれ、blend を入れない(色だけ違う影は 1 枚を分ける)。距離変換とぼかしの作業配列は worker の上限つきの作業領域として持ち回し、結果のラスタとは別に数える(P0-T が両方の最大のバイトを記録する。J-8431)。ラスタの上限を越える影は落とし(文字は縮めない)、1 回ログし、`ui.text.shadows_dropped` に数える。ログは窓の ID、大きさ、理由だけで、題の文字、形の鍵の中身、app_id は出さない(architecture 3.40、ADR-020 のプライバシーの規則。L2 でログの中身を見る。J-8452)。 注(2026-11-20、W-T): 落とした影は `ui.text.shadows_dropped` でなく `kokectl debug ui` の数 `text_shadows_dropped`(census の行はない。J-8568、J-8576)。ログは溜めごとに 1 回、窓、幅、高さだけ(J-8546)。上限越えは `RasterError::PastBounds`(J-8530)。
  - 注(2026-11-20、P0-T。数は測った、決めは推論。記録「K と P0」、`docs/research/evidence/m8-p0/P0-T.md`): 距離変換は**届く範囲で切った正確な形**(Meijster の 1 段目を行ごとの整数の 2 回の走査、2 段目を届く列だけの放物線の下包絡。全画素の形と同じバイトで 1.8–4.0 倍速く、作業配列は 4 バイト/画素。J-8462)。ぼかしは σ ≥ 3 物理 px で 3 回の箱、**σ < 3 物理 px で標本の Gaussian**(片側 ceil(3σ) タップ、16 bit の重み。J-8464)。作業領域は 1 枚 16 MiB まで、マスクの間の持ち回しは 1 MiB まで(J-8466)。被覆は層の間で分けない(J-8467)。マスクの上限は文字のラスタと同じ(最悪は既知の際。J-8465)。L0 に「切った形と全画素の形が同じバイト」を足す。 注(2026-11-20、W-T の T1。測った): 製品の尺度 1、半径 8 のマスクは σ 2.67 で標本の Gaussian の道になり 0.96–1.31 ms(P0-T の 0.28–0.47 ms は箱の道)。ほかは P0-T の約 10% の内。2 ms の内なので追わない(J-8538、J-6105)。作業領域の上限は平面の 16 MiB に行の線と重みを足した約 16.19 MiB(J-8533)。worker が求めなしに 10 秒待つと作業領域を全部放す(`WorkerLimits::shadow_work_idle`。J-8570)。
- koke-ui: `Part::TextShadow(u8)`、`Paint::TextShadow { shadow, text }` を縁の後、文字の前に。`Look.text_shadows`、`Property::TextShadows`、`BindTarget::TextShadowMix`。
- app: 溜めの持ち手に層(`Glyphs | Shadow(i)`)を足し、層ごとにスロット。文字は今のとおり出来た時に見せる(影を待たない)。影は、その被覆の鍵(フォントの世代、形、尺度、subpixel、切り)が**今見せている文字**の鍵と同じで upload が済んだものだけを描き、なければその間は影なし(題が変わる時に影が数フレーム消えうる。新しい題に古い影は出ない。J-8428)。残すかは「ノードがあるか」でなく「(ノード, 層)が今か消えていく revision の look に要るか」で決め、要らなくなった層(影が減った、継承の打ち消し、文字でなくなった)の持ち手、pending、求めを放し、遅れて来た結果で戻さない(J-8429)。 注(2026-11-20、W-T の T2): 影と文字の一致は `ShapeId` でなく、走りの正規の `ShapeKey`(幅に収まる走りは幅のない鍵)と尺度と subpixel で比べる(J-8541)。比べる文字は同じ呼びの中で先に求めた文字の層のもの(J-8542)。層の残しは影の層だけで、文字の層は M6 のノードの規則のまま(J-8543)。
- 描き: `elements/ui.rs` の文字の帯の横に影の帯を `UiPiece::Plane` で(tint = premultiplied(影の色, 不透明度, tint))。帯の geometry は**見せているマスク自身の**余白と大きさ(半径が変わる間の前のマスクも、その自身の余白)、今のずれと写像から作る: 位置は文字の起点 − そのマスクの余白 + ずれ(物理 px に丸める)、切りは箱をその余白とずれだけ広げた矩形。blend が normal でなければ `Blended`。新しいシェーダもパイプラインもない(試用の印も要らない)。
- `shadow_reach` に文字の影の `radius + spread + max(|ずれ|)` を足す。箱の影と同じ読み(休みの scene の値)で窓の描く範囲を広げる。ずれのばねの途中と行き過ぎ、半径が縮む間の前のマスクがそれを越えうるのは、`UI_PROPERTY_SHADOWS` で動く箱の影と同じ既知の際(曲げの層は今のとおり要素の geometry の和。J-8430)。 注(2026-11-27、M8 の R の W2。judgment-log 145.2 の J-11151): 届きは品目の休みの変換と品目の置き場で読む(品目の箱を影の分だけ広げ、休みの変換で写した外接の箱が飾った箱から出る分の最大。箱の影も文字の影も同じ。J-8430 を改めた。文字の影は箱を先に上下へ走りの測った高さまで広げる: 145.2 の J-11165)。
- 毎フレーム: 色、α、ずれ、不透明度、tint、写像、`TEXT_SHADOW_MIX`、blend は作り直さない。マスクの鍵(フォントの世代、形、尺度、subpixel、切り、半径、spread)の変化だけが worker の 1 回の作り直し。半径か spread だけの変化は出来るまで前のマスク(自身の余白で置く)、文字の変化は上の鍵の一致の規則で影なし。

**溜め、予算、census**: 文字の溜めの予算(CPU と GPU)を分けて使い、census に別の行 `gpu.image.ui_text_shadow` と `ui.text.shadow_raster_bytes` を足す(J-8404)。worker の上限つきの作業領域にも行 `ui.text.shadow_work_bytes` を足す(P0-T の数が上限の値になる)。kokectl の数は落とした影の回数(J-8452)。`docs/daily-use.md` の「VRAM を見る」に `gpu.image.ui_text_shadow` の 1 行を足す(W-T の T3)。worker の時間は `koke-text/tests/loop_budget.rs` の形で P0-T の数と比べて記録する。持ち手は出力ごと(尺度の違う出力はそれぞれの影)。

**デバイスの作り直し(ADR-021)**: マスクは CPU に残り、今の文字の写しと同じく upload し直す。足すのは試験だけ。

**HDR**: 影の色は契約の SDR の色で、blend space の値のまま(箱の影と同じ)。

**写し**: UI の写し(段 3 の形)には動かない `text_shadows` を書く(M6 と M7 のビルドは知らないフィールド 36 を読み飛ばし、影なしで同じデコレーションを描く)。`TEXT_SHADOWS` の動きか `TEXT_SHADOW_MIX` の binding を持つデコレーションは、その段 5 の channel と binding だけを**外して**書く(動かない `text_shadows` は残す。古いビルドは列挙の値 10、11 で段を丸ごと断るので、値を書かない)。第 2 版の「前の段を保つ」(J-7536 の形)はやめた: 見本のホバーの mix のようなふつうの使い方で写しがいつまでも古いデコレーションのままになり、ホストがいない間に古い見た目が出るため(抜けの確かめ。J-8452)。外すのは動きだけで、段 4 の塗りの扱い(J-7536、B3)は変えない。M8 は写しを読むとき版 5 で検べる(J-8405)。非常の枠(`Shown::Emergency`。Rust の最小の道)は文字の影を描かない。

**C# SDK**(名は案):

```csharp
new WindowTitle
{
    Colour = Colour.White,
    TextShadows = Prop.Look(s => s.Hovered
        ? TextShadow.Of(TextShadow.Glow(Colour.White.WithAlpha(0.5f), radius: 8))
        : TextShadow.Of(TextShadow.Drop(Colour.Black.WithAlpha(0.4f), radius: 3, offsetY: 1))),
    Animations = { [Prop.TextShadows] = Spring.Smooth },   // 色とずれがなめらかに動く
}
```

- `UiStyle.TextShadows`(`UiList<UiTextShadow>?`)、record `UiTextShadow { Color, Radius, OffsetX, OffsetY, Spread, Blend }`。`TextShadow.Of/Drop/Glow/Outline`(`Outline(colour, width)` は半径 0、spread = width)。`Element.TextShadows`(子にも)、`MixTextShadows`、`Prop.TextShadows`、`UiBindTarget.TextShadowMix`。`StyleField.TextShadows`、`Resolver` の 4 個の検べ。`WireMapping.Ui` の写し。 注(2026-11-20、W-T の T3): `Colour.WithAlpha` は SDK にない。上の例は `Colour.FromHex` で書く(J-8555)。ほかの名は案のとおり(J-8554–J-8559)。
- 半径の読みは箱の影と同じ(届く距離 = 3σ。CSS の text-shadow の 2σ より細く見える)ことを SDK の doc に書く。継承で題の行の影がボタンの文字ラベルにも付くこと、空のリストで打ち消せることも書く。

**既定のパッケージ**: 変えない(10 の Q1。答えまで勧め)。見本 `policy/samples/ui-text-shadow`(題の光、文字ラベルの縁取り、ホバーで影の色の mix)と `docs/daily-use.md` の短い節。 注(2026-11-20、W-T の T3): 変えていない(Q1 の勧め。答えを待つ)。L1 `TheDefaultPackageDeclaresNoTextShadow` が段 5 でもバイトで同じことを留める(J-8561)。見本 `policy/samples/ui-text-shadow` と `docs/daily-use.md` の節「文字の影を書く(M8)」を足した(J-8562、J-8565)。 注(2026-11-20、ユーザーの答え): Q1 は (a)、Q2 は (a) で決まった(judgment-log 126 章の J-8757、J-8758)。

**試験**:

| 層 | 中身 |
|---|---|
| L0 koke-text | 1 px の点を spread すると円(面積 ≈ πr²)。spread 0 と半径 0 で被覆の α のまま。ぼかしは α の和を 1% の内で保つ。3 回の箱と正確な Gaussian の差を半径 2/8/32 で記録。余白と大きさ、上限越えは None。色のグリフの α。鍵に色、ずれ、blend が入らず、subpixel と切りは入る。作業領域が上限の内で使い回される |
| L0 koke-policy | clamp、5 個で `TooManyTextShadows`、NaN の断り、wire の往復、段 5 の部分ごとに `version() = 5`、版 4 の接続で `NotInVersion` |
| L0 koke-ui | 継承(上書き、空の打ち消し、plain-style の共有が崩れない)、描く順(縁の後、文字の前。アイコン、画像、空の文字にはない)、golden `text-shadows.txt`、再生の channel は色とずれだけ動かし半径と spread は切り替わる、`TEXT_SHADOW_MIX` |
| L1 C# | `TextShadow` の helper、`Look` の hover、5 個で `DecorationException`、`StyleFields` の往復、`TierGate` が版 4 以下で外して 1 回 WARN、`Tier5FixtureTests`、既定のパッケージのバイトが変わらない、見本 |
| L2 headless | 影の部品の tint と位置、id が版をまたいで同じ、色のばねは求めを出さない、半径の変化は 1 回だけ求める。影は見せている文字と鍵が合うときだけ(文字が先、影が先、影が来ない、出来る前の再変更、尺度の変化、古い半径のマスクは自身の余白で置く)。層の放し(同じノードで 4 → 1 → 0 個、継承の打ち消し、出来る途中の外し、unmap、出力の消えで使用中のバイトが戻る)。census の行、upload の予算、作り直しの後の fake store の再 upload、`shadow_reach`(影だけが隣の出力に出る窓を 1 つ)、UI の写しの往復(段 3 の記述子で読むと影のない同じ木。影の色を動かしホバーで mix するデコレーションは、動きと binding を外した今のデコレーションとして書かれ、古い段に留まらない。非常の枠は影を描かない)、落とした影のログが窓の ID と大きさだけ |
| L3 GPU | 半径 0 は文字をずらしたものと同じ(±1 code)、光の中心と裾を CPU の参照と(±2 code)、色のグリフ、尺度 1.5 と 2、ロストの後の再 upload |
| e2e | 見本 `ui-text-shadow` の入れ子の起動と画素の探り。段 4 のホストの既存の e2e が緑のまま |

- 注(2026-11-20、W-T): L0 koke-ui の行の再生の channel は kokewm-core の `KC/app/ui/playback/` にあり、その L0 は `KC/app/ui/playback/tests.rs`(J-8536)。L0 koke-text の「上限越えは None」は `RasterError::PastBounds`(J-8530)。L3 の光は半径 4(標本の Gaussian の道)で ±2 code、3 回の箱の道は L0 が記録する(J-8539、J-8563、J-8571)。届きの L2 は 2 つの出力で見る(J-8549。L3 は 8 章の注)。L3 と e2e は書いてコンパイルしたが、回していない(Q38)。

### 3.2 動くカーソル(W-C)

**契約(段 5)**: 新しいメッセージ `CursorLive { uint32 buttons = 1; }`(ビット 0 BTN_LEFT、1 RIGHT、2 MIDDLE、3 SIDE、4 EXTRA。0 は全部。ほかのビットは `INVALID`。J-8406)。`DeclareCursor.live = 7`(ない: 段 3 の読みのまま、休みの形で尺度ごとに 1 回描く)。`UiInputComponent.UI_INPUT_COMPONENT_ANGLE = 7`。`UiInteraction` は値を足さない。live は木の look だけ(画像の look に付けば `INVALID`)。

**live の木の意味**(今の UI の木の意味を「カーソル」に読み替える。新しい型は足さない):

- **押し**: `buttons` のボタンが 1 つでも押されている間、木の全部のノードが pressed。どこで押したかを問わない(kokeWM が自分で使う押し、Mod+ドラッグ、概観、pick も数える)。空 → 非空と非空 → 空だけが境(2 つ目のボタンは押しを始め直さない)。pressed の style と PRESS、RELEASE、CLICK の track が動く。**CLICK は hover を問わない**: 空 → 非空 → 空の普通の放しで RELEASE と CLICK を 1 回ずつ起こす。取り消し(`reset`、`left`、ロック。`release_buttons` は `button` を通らない)は押しを終えて RELEASE だけを起こし、CLICK は起こさない(J-8432)。
- **hover はない**: hover の style、HOVER_ENTER/LEAVE、FOCUS_GAIN/LOSS の track は `INVALID`。APPEAR はこのカーソルが出始めたとき。
- **POINTER の源**: いつも on。成分は VELOCITY_X/Y、SPEED、ANGLE だけ(X、Y、LENGTH は `INVALID`)。速度は大域の論理 px/s。
- **PRESS の源**: 押している間 on。起点は押した点で、**大域の論理 px**(尺度の違う出力をまたいでも連続)。放すと今の決まりどおり rate を持って戻る。不感帯は源に効かない(同じ PRESS の X、Y、LENGTH は不感帯の内でも動く)。
- **ANGLE**: 度、時計回り、+X が 0。POINTER では速度の向き、PRESS では押した点からの向き。不感帯は **ANGLE の読みの性質**で、源の on/off でない: POINTER 60 px/s 未満、PRESS 4 論理 px 未満では前の角を保ち rate 0。ほどきと戻しは**段を通した後の値**に対して行う: 段の出力を前に駆動した値(最初は宣言の回転)に一番近い 360 の倍数の代表へほどき、±1800 を越えたら 360 の倍数で戻してから的の範囲で clamp する(ROTATION の ±3600 の clamp に当たらない。Map の切片を縛らなくてよい)。戻りのばねは宣言の値に一番近い代表から始める。`Heading` の状態は (前の角, 前の時刻)。rate は POINTER では時刻のある角の標本の差、PRESS では不感帯の外の角速度、初回と不感帯の内は 0。状態は入力の時に進め、出力の描く順に依らない(J-8433)。ほどきが正しいのは傾き ±1 のときだけなので、的は ROTATION だけ、段は `|out1 − out0| = |in1 − in0|` の Map だけ。M8 では live の木だけ(`UiDeclare`、`UiPatch`、`EffectBinding` では `INVALID`。J-8407)。定数は凍結の表に書き、S13 の手触りで見直す(J-8408)。 注(2026-11-24、段 5 の改め。judgment-log 132 章): 戻しは ±3240 を越えたら(J-9050)。`UiBinding` の `chase` と `spin_back`(凍結の表 1.1、1.4 の注)があれば、描く値は読みを追い(読む値が変わる入力ごとに描いていた値から)、戻りは描いていた値から回りを全部持ち、戻りの途中の新しい押しは最初の角まで戻りを続けさせる(132.3)。どれもなければ上のとおり。
- WINDOW_DRAG と WINDOW_RESIZE は live の木では `INVALID`。

**Rust の評価**:

- koke-ui: `InputComponent::Angle` と新しい型 `Heading`(1 文: 「2 次元の量の向きを不感帯つきで時刻とともに読み、角と角速度を返す」。状態は前の角と前の時刻)。段の後のほどきと戻しは `Binding::drive` の ANGLE の枝(clamp の前)。
- `WindowMotion` の再生の規則を列挙にする(デコレーション / カーソル)。規則が決めるのは hover(デコレーション: ノードの上 / カーソル: 空)、押し(デコレーション: 押したノード / カーソル: 全部のノード)、きっかけ(CLICK はデコレーションでは放したノードが hovered のとき / カーソルでは普通の放し、取り消しでは起こさない)、源の on(POINTER はデコレーションではノードの上 / カーソルではいつも)。デコレーションの動きは bit で同じ(今の試験が守る。J-8432)。
- 新しいモジュール `KC/app/cursor/live.rs`(1 文: 「live カーソルの木の動きを大域のポインタと押しに対して再生し、ある時刻の見た目を返す」): `LiveCursor { rest と pressed の UiSceneRevision(宣言のときに先に作る), WindowMotion, pressing }`。
- 入力: `cursor_moved` が大域の位置と時刻を渡し、`pointer::button` が `buttons` で絞った空 ↔ 非空の境を渡す。`reset`、`left`、ロックで取り消す(binding は静かに戻る。CLICK なし)。
- 画像と描くか: live の木では、画像の組(宣言の時の pin と退いたカーソルの pin)と `draws`(`DrawsNothing` の判定)を休みと pressed の 2 つの scene の和で取る(pressed だけの画像も pin され、押した時だけ描く木も受ける)。段 3/4 の休みのカーソルは今のまま(J-8434)。
- フレーム: `scene_cursor_decoration(id, target)` に目標時刻を渡し、`output_animating` に `cursor_animating(id)` を足す。出力ごとに自分の目標時刻で**副作用なく**評価する(144 Hz と 60 Hz の出力は別々。呼ぶ順で結果が変わらない)。絵を分けるのは尺度と scene の品目が両方同じときだけ(J-8436)。track は有限、ばねは着地、速度は 100 ms の窓で消えるので、静まればフレームを求めない。隠れたカーソルと出力の外のカーソルはフレームを求めない。
- ラスタ: `look.rs` の `raster` を時刻の Animator を受ける形にし、`Canvas::each` は品目の外接矩形だけを回す。今の被覆は箱の外へ半画素届くので、外接矩形は写像の後の保守的な矩形(端を 1 画素広げる)で取る(静止の絵は bit で今と同じ。J-8431)。`declared.rs` の live の絵の溜めは (カーソル, 尺度) ごとに直近の 2 枚を scene の品目で引き、品目が同じなら同じ `Rc` を返す(2 つの出力の間で描き直しが往復しない。J-8436)。
  - 注(2026-11-20、P0-C1。数は測った、決めは推論。記録「K と P0」、`docs/research/evidence/m8-p0/P0-C1.md`): ラスタは**主のループでなく worker で 1 フレーム遅れ**にする(主のループの 100 µs に入るのは 24 px のリングの尺度 1.5 まで。J-8468)。主のループは出力ごとの目標時刻で再生と scene を作って品目と尺度を渡し、worker は (カーソル, 尺度) ごとに求めの枠 1 つ(最新が勝つ)、出来た絵は次のフレームから見せる。画像の look の画素は worker が読める形(`Arc`)で渡す(推論)。外接矩形は「写像の後に 1 画素」でなく**品目の箱を自分の空間で `0.5 / stretch` だけ広げてから写し、1 画素広げる**(一様でない拡大でも全画素の歩きとバイトで同じ。J-8431 の言い方を改めた。J-8469)。絵のバイトの丸めは `+ 0.5`(J-8470)。
  - 注(2026-11-20、W-C): ラスタは `KC/app/cursor/raster.rs` の worker(スレッド `koke-cursor-raster`、鍵 (カーソル, 宣言の番号, 尺度) ごとに求めの枠 1 つ、最新が勝つ)、絵の溜めは `KC/app/cursor/pictures.rs`(宣言ごとに `declared.rs` が持つ)。尺度の最初の 1 枚だけは主のループで描く(静止の木と同じ。J-8605)。絵のバイトの丸めは f32 の積に f64 で 0.5 を足す形(P0-C1 の f32 の足しは 0.49999997 を 1 に丸めた。J-8601)。フレームの呼びは `State::scene_cursor_decoration_at(id, target)`、`cursor_animating(output)` は出力ごとの最後のフレームの記録(J-8606、J-8612)。スレッドが終われば次の poll で始め直して求め直し、3 回を越えると最新の絵を今のものにしてフレームを止める(J-8602、J-8639)。
- 平面: 今のまま合成(10 の Q4)。damage はカーソルの要素の古い矩形と新しい矩形だけ。REPLACE は kokeWM 自身の grab と縁の形に今のとおり譲る(J-4597。J-8409)。
- テクスチャ: 大きさが同じ絵の変化で、import し直すか同じテクスチャを書き換えるかは P0-C2 が決める(J-8411)。 注(2026-11-21、P0-C2): 決めた: 今の絵ごとの import のまま(J-8793。J-8610 のまま。`docs/research/evidence/m8-p0/P0-C2.md`)。同じテクスチャの書き換えは 9 章の性能の際。
- 試用の印、隔離、CPU の見張りは使わない(利用者のコードがなく、木はデータで上限の内。カーソルのシェーダの塗りは透明: J-7149)。
- クライアントのドラッグ・アンド・ドロップ: 押したまま始まるドラッグの間もボタンは押されたままなので live の木は押した見た目を保つ。ドラッグのアイコンは今のとおり別に描き、カーソルの damage はアイコンと live の絵の両方の矩形(J-8452)。
- クライアントが隠したカーソル(ゲームなど。`CursorImageStatus::Hidden` は今ポリシーのカーソルも隠す、`KC/app/cursor.rs:355-360`): 隠れている間は評価もラスタもフレームの求めもしない。押しの状態(どのボタンが押されているか)は入力で進め続け、また出たときに APPEAR を起こし、そのときの押しの状態から始める(J-8452)。
- 根の大きさ: 絵の箱は基の style の根の大きさで決まる。SDK の `CursorTree.Compile(root, live: true)` は pressed の style が根の幅か高さを変える木を `DecorationException` で断る。kokeWM はそういう木が来ても断らず、基の大きさの箱に描く(はみ出しは箱で切る)(J-8452)。
- プライバシー: 木は窓の状態を読まない(今の版 4 の断り)。位置はホストにも log にも出さない(数だけ)。メタデータのカーソル(`cursor_capture`)は変えない。画面の録画でカーソルを絵に埋める形(embedded)ではタイルを写すので live の絵とその動きが録られ、メタデータの形はテーマのカーソルのまま(今のポリシーのカーソルと同じ。`docs/daily-use.md` に 1 行)。 注(2026-11-26、M8 の普段使い。judgment-log 140 章): ユーザーの決め(J-10425、J-10426)で、メタデータの形が受けるものは `config.toml` の `[capture] policy_cursor` で選べる: 既定の `"theme"` はここのとおりテーマのカーソル(`cursor_capture` は変えない)、`"embed"` は出力の共有の映像に live の絵とその動きを描き、`"image"` はメタデータの絵を live の絵にする(`docs/daily-use.md` の「画面共有のポリシーのカーソル」)。

**溜め、予算、census**: 主のループの割り当てに「カーソル ≤ 100 µs / 出力のフレーム」(推論。P0-C1 が決める)。ラスタの仕事を品目の外接矩形の画素の和で前もって見積もり、上限(値は P0-C1 が決める)を越えたら残りの出力は前の絵を使い、数える。上限は**一時の待ち**に限る: 1 フレームに少なくとも 1 枚は上限に関わらず描き(越えた量を数える)、最新の時刻の絵を描くまで `cursor_animating` は真のまま(根いっぱいの 256 px の木のように 1 枚で上限を越える木も、初回、押し、放し、静まった後の絵に必ず届く。J-8435)。今の和は 868 µs の線に対して 850 µs(`m7-plan.md` 4.11)なので、越えは J-6105 のとおり既知の際として記録し、関門にしない(J-8410)。census の新しい行 `cursor.policy_pictures`(ポリシーのカーソルの CPU の絵のバイト、静止と live の両方)。kokectl の数: ラスタの回数、飛ばした回数、ラスタの最長 µs。

- 注(2026-11-20、P0-C1): 上のラスタの上限と「1 フレームに少なくとも 1 枚」は worker の形に替えた: 1 フレームの画素·品目の上限は置かず、求めの枠が 1 つなので遅い木は絵の更新が間引かれるだけ(間引きを数える)。`cursor_animating` は最新の時刻の絵を見せるまで真(J-8435 の意味は「最新の絵に必ず届く」として保つ)。J-8410 の「≤ 100 µs / 出力のフレーム」は主のループに残る再生、scene、受け渡しの割り当て。kokectl の数に 1 枚の歩く画素·品目の見積りを足す。live の木のノードの上限(案 256。scene は 64 ノードで 19–24 µs、4,096 ノードで 0.6–0.9 ms(推論))は W-C が決める(J-8470、J-8523)。
- 注(2026-11-20、W-C): live の木のノードの上限は決めた: koke-policy の `MAX_CURSOR_NODES = 64` がもう live の木にも効いていた(P0-C1 の「4,096」は読み違い)。64 のまま、新しい断りも面の変更もない(J-8590、J-8599)。census の行 `cursor.policy_pictures` と `kokectl debug ui` の 4 つの数(`cursor_rasters`、`cursor_rasters_skipped`、`cursor_raster_longest_us`、`cursor_raster_walked`)を入れた(J-8608、J-8609)。主のループに残る費えの際は記録して追わない(J-8598、J-8614)。

**デバイスの作り直し**: 状態と絵は CPU にだけある。今の `OverlayCache::forget_images` で忘れて新しいデバイスで import し直す。足すのは L3 の試験だけ。

**写し**: カーソルはどちらの写しにも入らない(今のまま。ホストがいない間は普通のカーソル)。

**C# SDK**(名は案):

```csharp
new Cursor(ring, hotspot: new Point(14, 14))
{
    Form = CursorForm.Decorate,
    Live = new CursorLive { Buttons = CursorButtons.Left | CursorButtons.Right },
};
// 木の中: 押すと縮み、押しの波紋、ドラッグの向きへ傾く
var ring = new Box
{
    Pressed = new Style { Scale = 0.85f },
    Animation = UiAnimation.Snappy,
    Motion = [Track.On(UiTrigger.Press, Ripple)],
    Rotation = Interaction.Press.Angle,
};
```

- `CursorLive`(sealed record)、`[Flags] enum CursorButtons { Left, Right, Middle, Side, Extra, All }`(All は wire の 0)、`Cursor.Live { get; init; }`(画像の look では例外。record のコンストラクタは変えない)。`InteractionSource.Angle`。デコレーションの `Compile` で Angle を読めば `DecorationException`。`CursorTree.Compile(root, live: true)` が kokeWM の `INVALID` を同じ文で先に断る。
- 既定のパッケージ: 変えない(カーソルを宣言しない。10 の Q6)。見本 `policy/samples/ui-cursor` に live のリング(押しで縮む、PRESS の波紋、Pointer.Angle の傾き)を足す。wire の見本 `testdata/tier5/cursor-live`。訳し手は関わらない。
- 注(2026-11-20、W-C の C3): 名は案のとおり(`CursorLive`、`CursorButtons`、`Cursor.Live`、`InteractionSource.Angle`)。見本は新しいリングを足さず、今のどこでものリング(M6 の見た目、ID 2)を左と右の live にし、押しで ScaleX 0.85、ScaleY 0.7、PRESS で opacity を下げて戻す(J-8623、J-8624)。効果の角は `EffectRecorder` が断る(J-8512 を改めた。J-8629)。既定のパッケージは変えていない(Q6 の勧め。答えを待つ)。 注(2026-11-20、ユーザーの答え): Q3 は (c)、Q4–Q6 は (a) で決まった(judgment-log 126 章の J-8759–J-8762)。
- 注(2026-11-24、段 5 の改め、C3。judgment-log 132.4): live の角の追いと戻りの SDK: `InteractionValue.Chase(UiAnimation)`、`InteractionValue.SpinBack(UiAnimation timed, double millisecondsPerDegree = 0)`、init の `UiBinding.Chase`、`SpinBack`、`SpinBackMillisecondsPerDegree`。角でない値と POINTER の角の戻りは動詞がその場で kokeWM の文で断り、生の木は `CursorTree.Check` が角と live の規則の後に断る。`Easing.OutQuint` は osu!framework の式の 64 値の表。wire の見本 `testdata/tier5/cursor-turning`。例: `Rotation = Interaction.Press.Angle.Map(0, 1, -65.7, -64.7).Chase(Animation.Timed(120, Easing.OutQuint)).SpinBack(Animation.Timed(200, Easing.OutElasticQuarter), 400.0 / 960)`。

**試験**:

| 層 | 中身 |
|---|---|
| L0 koke-policy | live の規則を 1 つずつ破る表(hover の style、HOVER の track、Pointer の X、Clamp の ANGLE、OPACITY の ANGLE、知らないボタンのビット、画像の look の live)、`DeclareCursor::version == 5`、tier5 の見本の往復 |
| L0 koke-ui | `Heading`: ±180 をまたぐほどき、不感帯の保持、±3240 の戻し(注(2026-11-24): ±1800 から。J-9050)、戻りの代表、rate の符号 |
| L0 koke-ui(続き) | `Binding::drive` と戻りのばねを通す ANGLE: 切片のある Map、傾き −1、Map の 2 段、±3240 の戻しの前後で連続(注(2026-11-24): ±1800 から。J-9050)、放す直前の不感帯、POINTER と PRESS の rate、出力の描く順に依らない |
| L0 koke-ui(段 5 の改め。2026-11-24、judgment-log 132.3) | `animate::bound`: 時の追いは描いていた値から速さなし、ばねの追いは速さを持つ、角の追いは読みに一番近い回りから、追いのない binding は読みを描く、読みに着いた追いは止まったまま、`spin_back` は描いていた値から回りを全部持ち速さなし、長さは 1 度ごとの ms を足して 5000 ms まで、取り消しも同じ、`spin_back` なしは今の戻り、`takes_over`、64 値の OutQuint の追いの遅れ 24.8 ms |
| L0、L2 kokewm-core(段 5 の改め。同上) | live のカーソルの追い(読みごと、描く順に依らない、±3240 の戻しの前後で回らない)、放しの回りを持った戻り、追いの途中の取り消しと放し、戻りの途中の新しい押しとクリック、どれもない binding の守り、取り消しの後の POINTER の待ち、追いは slot を取らない、外れた binding の `spin_back`。L2 `live_frame_tests`: 追いと戻りは終わるまでフレームを求め、その後は求めない |
| L0 kokewm-core | 外接矩形の `each` が今の全画素の `each` と look の golden で bit で同じ(非整数の位置、回転、一様でない拡大の golden を足す)、live の絵の溜め(同じ品目は同じ `Rc`、変われば新しい `Rc`、直近 2 枚、2 つの時刻を逆の順で呼んでも同じ)、`retain_scales`。live の規則の `WindowMotion`: hover なしで CLICK が 1 回、2 つ目のボタンは押しを始め直さない、reset とロックで RELEASE だけで CLICK なし、PRESS の不感帯の内でも同じ PRESS の X の binding は動く。デコレーションの規則は今の再生の試験のまま |
| L1 C# | `CursorLive` と `CursorButtons`、デコレーションの Angle の断り、`Compile(live)` の断りの文(pressed の style の根の大きさを含む)、`TierGate` が版 4 へ外して 1 回ログ、見本のバイトが `testdata/tier5` と同じ |
| L1 C#(段 5 の改め。2026-11-24、judgment-log 132.4) | `BindingMotionTests`: 追いと戻りが binding と wire に乗る、段の前でも後でも同じ、角でない値と POINTER の角の戻りを kokeWM の文で数より先に断る、生の木の断りの表と順(角と live の規則の後)。`EasingTests` の 64 値の OutQuint、`DecorationTests` の留めは表に、`CursorLiveTests` の文の照らしに `a binding with`、見本 `cursor-turning` のバイトと版 4 の外し(`Tier5FixtureTests`) |
| L2 headless | どこの押しでも(クライアント、デコレーション、空のデスクトップ、概観、Mod+ドラッグ)押した見た目になり放しで戻る。左だけの組は右を無視。PRESS のずれが尺度の違う 2 つの出力をまたいで連続。波紋の track の後に `output_animating` が偽(静まればフレームを求めない)。ロックで隠れて押しを忘れる。VT のリセット。ホットリロードで宣言を保つ。GiveUp で普通のカーソル。版 4 の接続の live は `NotInVersion`。段 3/4 のホストの pressed を持つ木は休みのまま。予算の飛ばしが数えられ、いつも上限を越える木でも初回、押し、放し、静まった後の絵が出る。pressed だけの画像が画像の溜めを詰めても押すと出て、再宣言と消しで pin が放される。REPLACE の live は移動の grab の間は隠れる。クライアントのドラッグ・アンド・ドロップの間は押した見た目のまま、アイコンと live の絵の両方が damage に入る。クライアントが隠した間はラスタもフレームの求めもなく、押しの状態は保たれ、また出たときに APPEAR。pressed の style が根の大きさを変える木は基の箱に描かれる(SDK の断りは L1)。`tile_tests.rs` と `plane_tests.rs` の形で: ポインタが止まったまま絵が変わる、DECORATE の普通のカーソルはプレーンで live はタイル、プレーンの断りの後に両方が 1 回ずつ合成、HDR と回転した出力で合成へ戻る、ロストの後に同じ CPU の `Rc` を新しいデバイスで import(J-8437) |
| L3 GPU | 休みと押しのタイルの画素、HDR の明るさ、動いている途中のロストの後も新しいデバイスで動き validation の誤りなし、1,000 回の絵の変化で `gpu.image.compositor` が平ら |
| e2e | `nested_cursor_live`(C# の見本、仮想のポインタの押し、grim で押した見た目と戻り。grim が撮るのは外のホストの画面で、入れ子はカーソルのプレーンを使わないので、プレーンとの組み合わせは上の L2 が見る)、互換の行列の行(ホスト 2–5 × kokeWM 5) |

- 注(2026-11-20、W-C): L0 の「2 つの時刻を逆の順で呼んでも同じ」は絵の溜めの行(J-8596)。L2 の pick とデコレーションの押しは別の行にせず記録(J-8631)。HDR と回転した出力の行は今のデコレーションの行が代わる(J-8615)。L3 は書いて組んだだけ、e2e `nested_cursor_live` は `E2E_SMOKE` に入れて組んだだけ(Q38)。互換の行列の行は F(J-8634)。 注(2026-11-21、F の 2 つ目): HDR と回した出力の行は live の L2 を足した(`KC/app/output_planes/tests.rs`。judgment-log 128.2 の J-8858)。

### 3.3 概観で窓を別のワークスペースへ送る(W-O)

**振る舞い**(勧めの形。10 の Q7–Q9。注(2026-11-20、ユーザーの答え): Q7–Q11 はどれも (a) で決まった。judgment-log 126 章の J-8763–J-8767):

- expo で、タイルの中の窓の上で押し、決まった距離(8 論理 px。推論の契約の定数)を越えて動かすと、窓がタイルから持ち上がりポインタに付く(元のタイルにはその窓を描かない)。 注(2026-11-20、W-O): W-O には P0 も、半径やノードの上限の決めもない(J-8412)。足した定数は `MAX_START_RATE`(±20/秒。J-8663)と `AT_ITS_TILE`(0.5 物理 px。J-8666)だけ。`LIFT_DISTANCE`(8 論理 px)と `MAX_FLIGHTS`(4)は計画と表の案のまま。
- ほかのタイルの上で放すと、窓はそのタイルのワークスペースへ入る。モードは開いたまま(Wayfire の expo と同じ)で、窓の縮図が送り先のタイルへ飛んで収まる。 注(2026-11-20、W-O): 既定の expo のふつうの落としは、放した所がもう送り先のタイルが描く所なので、飛ばずにそこへ収まる。既定の expo で飛行が見えるのは、出力の端が収めた落とし、最大化、全画面、snap の窓、何も送らない放し(元へ戻る)、キーの送り、家族(J-8666)。Q8 の問いの文は変えず、答えを待つ。 注(2026-11-21): Q8 は (a) で決まった(judgment-log 126 章の J-8764。この注は J-8773)。
- 置き場(10 の Q9。勧めの (a) の範囲。J-8440):

  | 窓 | ドラッグの送り | キーの送り(`to_number`、`to_direction`) |
  |---|---|---|
  | 普通の窓 | 掴んだ点を保って落とした所へ置く(送り先のタイルの写しの逆で出力の点に戻し、出力の内に収める)。`SetGroup` と同じ出力の上の `Place` 1 つ | 元の位置のまま(`SetGroup` だけ) |
  | 最大化、全画面、snap の窓 | ワークスペースだけ替える。大きさ、restore、snap の印は今のまま(`SetGroup` だけ) | 同左 |

  (b) を選べば表の全部が「`SetGroup` だけ」になる。同じタイルへ落とすと、(a) では普通の窓がそのワークスペースの中で動き、(b) では何もしない。 注(2026-11-28、M8 の Codex の見直し R の W1。judgment-log 145.4 の J-11235、J-11237): 置くと別の出力の窓になる窓(出力より幅の広い窓)は置き場を変えずにワークスペースだけ替える(ユーザーの R の問い 1 の答え (a)、145.1 の J-11128。持ち上げた窓がそうなら家族も)。落としの置き場は、ポリシーの新しい大きさのために待っている置き場より勝つ(待っている置き場はその大きさのまま落とした所へ移る: `Transactions::rework`。今と同じ置き場の落としも勝ち、置き場が出力に残るかは窓がこれから取る大きさでも判じる。145.4 の J-11253–J-11255)。
- タイルの外で放せば取り消し(元へ飛んで戻る)。動かさずに放せば今のクリック(`show_under_pointer`)を**放した時に**行う(`drop` を宣言した型紙だけ。ほかの型紙は今のまま押した時)。
- 送り先はモードの出力の格子のワークスペースだけ。窓は同じ出力に残り家を保つ(J-8096)。送る直前に、窓がまだあるか、同じ出力にいるか(持ち上げの間にポリシーが別の出力へ動かしていないか)、送り先が格子にあるかを確かめ直し、違えば送らない(DEBUG の行だけ。行は窓の ID と理由だけで、題と app_id は出さない。J-8440、J-8451)。
- 知らせ(J-8444): ワークスペースか位置が変わった送りで `WindowChanged{INTERACTIVE}`(段 5 の接続には `overview`)を出し、何も変わらない送りでは出さない。
- 遷移(J-8449): 開いた概観からの送りは、見せているワークスペースから出る窓にも入る窓にも、今の `WmOp::SetGroup` が起こす最小化と戻しの遷移(ポリシーの MINIMIZE / RESTORE の規則。既定は squeezimize)を起こさない。動くのは縮図の飛行だけ。`join_dropped_group` が隠しを避けるのと同じく、送りの束は遷移なしの付け替えとして当てる(`KC/app/arrange.rs:610-618` の `shown_before` の枝を通らない)。効果の試用と CPU の見張りにも何も数えない。 注(2026-11-20、W-O): `WmOp::SetGroup` はもともと `shown_before` の枝を通らず、遷移を起こさない(通るのは `SetMinimized` だけ)。送りは新しい `State::reassign` で当て、L2 が遷移なしを留める(J-8652)。
- 焦点(10 の Q10。勧めの (a)。J-8448): 送った窓が焦点を持ち、送り先のワークスペースが見えていないなら、kokeWM は送りの時にその出力の見えているワークスペースの一番手前の見えている窓へ焦点を移す(`GroupWorkspaces.Switch` の動きと同じ。なければ焦点なし)。ポリシーはふつうの焦点の事象で知る。`follow` で送り先を見せるときは送った窓が焦点のまま。今は何も焦点を動かさない(`arrange.rs:610-618` は付け替えだけ、既定のポリシーに `WindowChanged` の扱いはない)ので、expo を閉じるとキーが見えない窓へ行く。 注(2026-11-20、W-O): `follow` のとき、焦点は送りの時にいったん見えている窓へ移り、送り先が見えたら送った窓へ戻る(焦点は見えている窓だけという不変条件のため。ホストは FocusChanged を 2 回見る。J-8653)。Q10 の答えを待つ。 注(2026-11-21): Q10 は (a) で決まった(judgment-log 126 章の J-8766。この注は J-8773)。 注(2026-11-28、M8 の Codex の見直し R の W1。judgment-log 145.4 の J-11234): ポリシーへの知らせは焦点の後(FocusChanged が先、`WindowChanged{INTERACTIVE}` はその後。焦点が動かなければ FocusChanged は出ない: J-11261)。
- 親の窓とダイアログ(10 の Q11。勧めの (a)。J-8450): 送る窓の家族(親と、`facts.parent` でたどる一時の子の窓)をまとめて同じワークスペースへ送り、置き場が動くときは家族を同じだけずらす。ダイアログを持ち上げても家族ごと送る。今の `WmOp::SetGroup` はその窓だけを付け替える(`KC/wm/windows.rs:372`)ので、送りの束が家族の分の `SetGroup` を並べる。
- 持ち上げの間(J-8451): Escape とモードの開閉のキーは送らずにモードを閉じ、持ち上げを捨てる。持ち上げの間のほかのボタンは無視する。持ち上げた縮図はモードの出力の上だけに描く(出力の端で切れる)。モードの出力の外で放せば取り消し(元へ飛んで戻り、何も変えず、`WindowChanged` も出さない)。ほかの出力に別の概観が開いていても、そこへは落とせない(出力をまたぐ送りは後。9 章)。 注(2026-11-20、W-O): ほかの宣言のキーは何もしない(J-8644)。Custom の動作が待つ間の放しはクリックも送りもせず、持ち上げた窓は自分のタイルへ飛んで戻る(J-6790 を持っている押しへ広げた。J-8694)。
- 元に戻す操作はない: 戻すには窓を元のタイルへドラッグし直すか、概観の外の Ctrl+Shift+Mod+矢印を使う。(a) の置き場では位置は戻した時に落とした所になる(10 の Q9、`docs/daily-use.md`)。

**契約(段 5)**: `OverviewAction.send_window = 9`(新しいメッセージ `OverviewSend`)、`OverviewInput.on.drop = 5`(GROUP の型紙の place)、`WindowChanged.overview = 4`(`OverviewModeId`、段 5 の接続だけ)。`OverviewSend` は oneof `window { Empty dragged = 1; Empty under_pointer = 2; Empty chosen = 3; }`、oneof `to { Empty to_under_pointer = 4; Empty to_chosen = 5; uint32 to_number = 6; SnapEdge to_direction = 7; }`、`bool follow = 8`(9 は後の置き場の選びのために空ける)。新しい命令、要求、事象の種類、列挙の値はない(`ChangeReason` と `GroupSwitchCause` は変えない。J-5392 と同じ理由)。

- 検べ(`DeclarationsRefused(OVERVIEW, INVALID)`、`declared_id` でそのモードだけを断り前の宣言を保つ): `drop` は GROUP の `for_each` の型紙の place、源は `GROUP_GRID` だけ(`GROUP_ROW` は cube の面の道なので後の段。J-8442)、`drop` はモードに高々 1 つ、`OverviewDrag` のあるモードは `drop` を持てない(押しの取り合い)、`drop` の動作は `send_window { dragged, to_under_pointer }` だけ(`follow` は落としでも許す。10 の Q8 の (b) が使う)、`dragged` は `drop` の入力だけ、`under_pointer` と `to_under_pointer` は GROUP の源のモードだけ、`chosen` は窓の源だけ、`to_chosen` はワークスペースの源だけ、`to_number` は 1..=64、`to_direction` は UNSPECIFIED でない。新しい数の上限はない(入力 64 のまま)。

**ポリシーは往復せずに知る(J-8413)**: kokeWM が決まりで当てる(`WmOp::SetGroup`、上の置き場の表の普通の窓のドラッグの送りだけ同じ出力の上の `Place`、`Raise`)。ポリシーは `WindowChanged{reason: INTERACTIVE}`(段 5 の接続には `overview` のモードの ID も)で知る。前例は `join_dropped_group`。ホストがいない間、段 2・3 のホスト、写しの既定の段でも同じに動く。SDK の `GroupWorkspaces.Follow` は同じモニタの別のワークスペースへの付け替えを戻さず(`Settle` の条件、`GroupWorkspaces.cs:143`)、`Tag` が `ws=` を `Group` から書き直す(`:257-276`)ので、tag はずれない。m3(c9698c24)の SDK の `GroupWorkspaces` も、`PolicyBuilder.Notify` が事象ごとに `Follow` を呼び(c9698c24 の `PolicyBuilder.cs:497-507`)、`Follow` の終わりの `Tag` が `ws=` を窓の `Group` から書き直す(`GroupWorkspaces.cs:78-94`、`:188-200`。戻す `Settle` はない)ので、段 3 のホストでも tag はずれない(読んで確かめた。L2 の (iv) で M6 の SDK の follower を通して見る。J-8451)。宣言したのはポリシー自身なので入力が同意で、気に入らなければ `SetGroup` で戻せる。ただし写しの既定の段の expo(ホストがいない間と段 2・3 のホスト)で送るときは、宣言したのは既定のパッケージで、同意はその宣言による(J-8413)。

**Rust の評価**:

| 置き場 | 作るもの |
|---|---|
| `KP/contract/overview.rs`、`KP/wire/convert/overview.rs`、`KP/overview.rs`、`KP/tier.rs` | `OverviewAction::SendWindow`、`OverviewTrigger::Drop(u32)`、`OverviewSend`。`Event::WindowChanged.overview`。形の検べ。段 5 の門(入りの断り、出の `overview` を段 4 以下で落とす)。`Command::version` の `DeclareOverview` を中身で 4 か 5 に |
| `KC/app/overview/declared/{mode,check}.rs`、`modes/contract.rs` | `Action::Send`、`On::Drop`、源と型紙と組の検べ |
| `KC/app/overview/open/pointer.rs` | 押しの小さな状態機械: `Pending { at, window, template, item }`(押した時のノードと窓を持ち、放しで判じ直さない)→ 距離を越えて `Lifted { window, from, grab }` → 放しで送りか、動いていなければ遅らせたクリック |
| 新 `KC/app/overview/open/send.rs` | 送り先の解き(`group_cells(output)`、番号は穴を数える、向きは窓のセルから、ポインタの下のタイル、選んだ項)、送る直前の確かめ直し(窓、出力、送り先)、窓のモードごとの置き場(上の表)、家族(Q11)、何もしない場合、遷移なしの付け替えの `WmOp` の束(J-8449)、焦点の移し(Q10)、`Change::OverviewSent(id, mode)`、`follow` は `declared_ask` 注(2026-11-28、M8 の Codex の見直し R の W1。145.4 の J-11236、J-11238、J-11239、J-11240): クリックの送りは押しの窓(`ActedBy`)、送り先の当たりは GROUP の見えの項だけ、ワークスペースが変わる窓は切り替えのスライドから外れる、タスクバーの答えはモードの答えにならない(`SwitchOrigin`) |
| 新 `KC/app/overview/open/flight.rs`(純粋) | 飛ぶ縮図: 放した時の四隅から送り先の四隅へ、四隅を p で補間した四辺形から毎フレーム homography を作る(タイルの写しが平行移動だけ違う既定の expo では平行移動と同じ。大きさや透視の違う型紙でもつながる)。投影できない、有限でないときはすぐ置く。p は SwiftUI 風のばねで、放しの速度を始めの速度に。持ち上げの間は `T(ポインタの動き) ∘ H_from`。同時の飛行は 4 つまで(越えれば古いものをすぐ置く)。飛行はモードの `moving` と `declared_deadline` に数え、着けば外す(`output_animating` が着くまでフレームを求める。J-8441) 注(2026-11-20、W-O): 純粋な `flight.rs` と状態の側の新 `open/carry.rs` に分けた(J-8661)。p は `SpringSpec::SMOOTH`、始めの速度は ±20/秒で頭打ち(J-8663)。行き先の四隅は毎フレーム読む(J-8664)。キーの送りと家族の窓も飛ぶ(J-8665)。4 つまで、四隅が 0.5 物理 px の内なら飛ばない(J-8666)。 |
| `KC/app/policy/bridge.rs` | `Change::OverviewSent` → `WindowChanged{Interactive, overview: Some(mode)}` |
| `KC/app/overview_draw/{nodes,hits}.rs` | 持ち上げ中と飛行中の窓を一番手前の追加のノードとして、**そのモードの GROUP の道(expo)の縮図**で描き、expo の予算、試用の印、隔離に数える(WINDOW のノードにすると switcher の道が開いた後に増え、開く時の判定を迂回する。`draw_path` は変えない。J-8442)。元のタイルの並びから外す。当たりは持たない(下のタイルが hover と落とし先に見える) 注(2026-11-28、M8 の Codex の見直し R の W1。145.4 の J-11244): 当たりは持たないまま、押しとポインタの下の窓の選び(`group_windows_on`)は運ぶ窓を外し、下のタイルの窓を見つける |

- 毎フレーム: 送りの解きは入力の時に 1 回、飛行は飛行ごとに O(1) の算術(4 つまで)。frame のプログラムには触らない(KIR の費用と CPU の見張りの外)。
- 終わり: ロック、VT、作り直し、出力の消えと変化、ワークスペースの宣言の変化、CPU の見張りの止めは今のとおりモードを終え、持ち上げは送らずに消える。持ち上げた窓が unmap されれば持ち上げを捨てる。

**溜め、予算、census**: 新しい溜めも GPU の物もない(縮図はタイルのもの、1 フレーム 6 枚の上限のまま)。census の行は増えない。kokectl の数は送りの回数と、確かめ直しで送らなかった回数(`kokectl effects status` の概観の節。J-8451)。damage は概観が開いている間の出力の全体の描き直しの内。 注(2026-11-20、W-O): census の行は増えていない(飛行 4 つまで、運ぶものの並び 5 つまで、持ち上げの速度の標本はモードと一緒に消える。J-8669)。kokectl の行は `overview sends:` で、数えるのは送りの回数(J-8645、J-8696)。

**デバイスの作り直し**: 開いたモードは今のとおり `End::Rebuilt` で終わる。持ち上げの途中なら送らない。飛行の途中なら送りはもう当たっていて、飛行は絵だけなので捨てる。

**写し**: 既定のパッケージの expo に `drop` が入れば、宣言の写しの段は段 5 の物を持つ(4 章の写し)。

**C# SDK**(名は案):

```csharp
// 既定の expo(勧め): 窓を持ち上げて別のワークスペースのタイルへ落とす
Inputs = [ ..., new(new OverviewTrigger.Drop(0), OverviewAction.SendDragged()) ],
// 自分のポリシーで足せるキーの形: ポインタの下の窓を Shift+1 で 1 番目のワークスペースへ
new(new OverviewTrigger.Key("Shift+1"),
    new OverviewAction.SendWindow(new SendWindow.UnderPointer(), new SendTarget.Number(1))),
```

- `OverviewTrigger.Drop(int Node)`、`OverviewAction.SendWindow(SendWindow, SendTarget) { Follow }`、`SendWindow.Dragged/UnderPointer/Chosen`、`SendTarget.UnderPointer/Chosen/Number/Direction`、便宜の `OverviewAction.SendDragged()`。組の誤りは `OverviewMode` の検べで `ArgumentException`。事象 `WindowChanged.Overview`(`OverviewModeId?`)。`WireMapping.Overview.cs`。`TierGate` は段 4 以下の接続で段 5 の入力と動作を外し(モードは残る)、1 回 WARN。訳し手は変えない。 注(2026-11-20、W-O の O3): 組の誤りは `OverviewMode` の `ArgumentException` でなく、今の SDK の形のとおり `OverviewDeclaration.Of` の `OverviewException`(J-8678)。名は案のまま(J-8681)。
- 既定のパッケージ: `Expo.Mode()` の入力に `Drop(0) → SendDragged()`(10 の Q7 の勧め)。cube と 2 つの切り替えは変えない(J-8416)。

**試験**:

| 層 | 中身 |
|---|---|
| L0 Rust | 段 5 の wire の往復と proptest の strategies、段の門(段 4 の接続の `drop` の断り、出の `overview` の落とし)、検べの組の規則が 1 行ずつ断る(`GROUP_ROW` の `drop` も)、送り先の解き(穴のある格子の番号、端の向き)、置き場の表の 1 行ずつ(普通、最大化、全画面、snap × ドラッグ、キー)、何も変わらない送りは知らせない、ワークスペースか位置が変わった送りは知らせる、押しの状態機械(距離の内の放しはクリック、越えは持ち上げ、外は取り消し、持ち上げの間の Escape と開閉のキーは送らずに閉じる、ほかのボタンは無視)、組の規則(GROUP でない源の `under_pointer` と `to_under_pointer`、落としの `follow` は通る)、家族の束(親とダイアログが同じワークスペースへ、同じずれ)、送りの束に最小化と戻しの遷移がない、飛行(始めは落とした所、p = 1 で送り先、大きさの違う四隅でつながる、有限でないときはすぐ置く、5 つ目で古いものが着く) |
| L1 C# | SDK の形と検べ(GROUP でない源の `UnderPointer` の断り)、wire の写し、`TierGate` の段 4 の外し(expo は丸ごと断られない)、`DefaultOverviewModesTests` の expo の `drop`、共有の見本 `testdata/tier5/overview-send` |
| L2 headless | expo を開きタイル 1 の窓を押して動かしタイル 3 で放す → 窓のワークスペースはタイル 3 のもの、モードは開いたまま、段 5 の接続は `WindowChanged{INTERACTIVE, overview}`、段 4 の接続は `overview` なし。動かさない押しは放しで窓を見せる。タイルの外は何も変えない。持ち上げ中のロック、VT、作り直し、宣言の変化は送らない。家のある窓は家を保つ。段 3 のホストの写しの既定の段の expo で送れる。`follow` は送り先を見せて閉じる。持ち上げの間にポリシーが窓を別の出力へ動かすと送らない。飛行の間はフレームを求め、着けば求めない。持ち上げた窓は expo の予算と試用の印に数えられ、switcher の道は増えない。家: 出力 A を抜く → B の expo で送る → A を挿す → 元の場所、モード、ワークスペースに戻ることを本物の `GroupWorkspaces.Follow`、`Tag`、`Rejoin` を通して見る。焦点: 焦点を持つ窓を見えないワークスペースへ送り Escape で閉じると、キーは見えているワークスペースの一番手前の窓へ行く(`follow` では送った窓へ)。遷移: 見せているワークスペースから出す送りと入れる送りで Minimize と Restore の遷移が始まらず、効果の試用と CPU の見張りに何も数えない。家族: モーダルのダイアログを持つ親を送ると両方が移る。2 つの出力: 持ち上げてほかの出力へ渡り放すと何も変わらず `WindowChanged` も出ない。段 3 のホスト(M6 の SDK の follower)で写しの既定の段の expo から送っても tag が `Group` と合う。送らなかった確かめ直しの DEBUG の行が窓の ID と理由だけ |
| L3 GPU | 持ち上げ中の 1 フレームと飛行の終わりの 1 フレームの画素の探り、持ち上げ中のロスト(送らない) |
| e2e | 既定のホストで expo を開き窓を別のワークスペースへドラッグし、kokectl と画素で窓のワークスペースを見る(ポインタの移動、押し、放しは `nested_overview.rs` の今の形で流す) |

- 注(2026-11-20、W-O): L2 の段 3 のホスト(M6 の SDK の follower)の行は F へ(J-8658)。F はモードが開いている間の版 5 から 4 へのホストの切り替えも見る。W-O は段 2、3、4 の作り物のホストで契約を留めた(J-8695)。L3 の 3 つと e2e `nested_overview::nested_expo_drag_send` は書いてコンパイルしたが、回していない(Q38。J-8671、J-8677)。

## 4. 契約の段 5

表は `docs/design/m8-stage5-freeze.md`(案)。ここは要約。

- **足し算だけ**(ADR-022 決定 1、5)。今のメッセージの空いた番号の末尾にフィールドか列挙の値を足し、新しいメッセージは 4 つ(`UiTextShadows`、`UiTextShadow`、`CursorLive`、`OverviewSend`)。段 3 と段 4 の凍った面と意味の読みは変えない。`tier1`–`tier4.binpb` は作り直さない。
- **足さないもの**: 新しい `Command`、`Event`、`FromPolicy`、`Request`、`DeclarationKind`、`DeclarationRefusal`、Welcome のフィールド(上限は契約の固定の値)。`KEPT_FOR_LATER`(`Command`/`Event` の 100–199、`UiDeclare` の 3、`OverviewNode` の 6)は使わない。`ChangeReason`、`GroupSwitchCause`、`UiInteraction` に値を足さない。新しいシェーダはない。
- **番号**(3 つの機能の間でぶつからない): `UiStyle` 36、`UiProperty` 10、`UiBindTarget` 11(文字の影)、`DeclareCursor` 7、`UiInputComponent` 7(カーソル)、`OverviewAction` 9、`OverviewInput.on` 5、`WindowChanged` 4(送り)。注(2026-11-24、段 5 の改め。judgment-log 132 章): `UiBinding` 6–8(live の角の追いと戻り。J-9039)。
- **版**: kokeWM `PROTOCOL_VERSIONS = [2, 5]`、出荷のホスト `ProtocolVersion = 5, MinProtocolVersion = 2`、k = 2 のまま、SDK の API 5(`KokeSdkApi(5)`、`SdkApi/records-5.txt`、skel の `sdk_api = 5`)。Rust の `Command::version` は中身で決める(`UiDeclare`、`UiPatch`、`DeclareCursor` は `shader_filled` の bool を「要る段」の最大に替え、`DeclareOverview` も中身で 4 か 5)。版 4 以下の接続の段 5 の部分は `NotInVersion` で断る(種類ごとに 1 回 WARN、切らない)。C# の `TierGate` は `WithoutVersion4` と同じ形の `WithoutVersion5` で、段 5 の部分を**外して**送る(命令ごと落とさない。デコレーション、カーソル、expo が消えない。J-8419)。外しは**上の段から順に**行い、最後に版を判定し直す(J-8438): 版 5 未満の接続で `VersionOf` が 5 なら `WithoutVersion5`、その結果が版 4 で接続が版 4 未満なら(版 2 以上で)`WithoutVersion4`、`VersionOf` が接続の版以下になった命令だけを送る(`Place`、`SetState`、`SetMinimized` の版 1 の枝はその後のまま)。今の `Commands` は `WithoutVersion4` の結果を判定し直さずに送るので、後ろに重ねるだけでは段 4 の接続で段 4 の塗りが消え、段 5 の列挙の値(M7 の読み手が `BadEnum` で命令ごと捨てる)が残る。
- **段 [2, 4] のホスト**: 何も変わらない(段 2 の接続には `UiDeclare`、`UiPatch`、`DeclareCursor`(版 3)も `DeclareOverview`(版 4)も今のとおり送らない)。Welcome は min(ホストの最大, 5)。段 5 の事象のフィールド(`WindowChanged.overview`)は送らない。kokeWM から UiStyle は送らない。写しの既定の段の expo で送りがあれば、段 2・3 のホストは移動の落としと同じ `WindowChanged{INTERACTIVE}` を受ける。段 3/4 のホストの pressed を持つカーソルの木は休みのまま。
- **段 5 のホストと M7 の kokeWM**: Hello (5, 2) → 4。SDK が段 5 の部分を外す(影なし、休みのカーソル、送りのない expo)。
- **宣言の写し**(J-8418): M8 の書き手は、段が段 5 の物(`drop` か `send_window`)を持つときだけ頭を `STAGE = 5` にし、持たなければ今と同じ `STAGE = 4` のバイト。M8 の読み手は 4 と 5 を読み、段を写しの STAGE の版の束として検べる(`tier.rs:301` の 4 を STAGE に)。 注(2026-11-20、W-O): 既定の expo に `drop` が入ったので、既定のパッケージの宣言の写しはふだん STAGE 5(J-8680)。ロールバックの注は書いたとおりで変えない。`testdata/tier4/overview-default` は版 4 の `TierGate` を通した形(J-8679)。
- **UI の写し**(J-8405、J-8452): 3.1 のとおり、動かない `text_shadows` は書き、段 5 の動き(`TEXT_SHADOWS`)と binding(`TEXT_SHADOW_MIX`)は外して書く(古い段に留めない)。
- **M7 の版へのロールバック**(ユーザーが今使う 9764574a か m7 のマージの先): `STAGE = 5` の宣言の写しは `FormatError::Stage` で丸ごと使わない(WARN 1 回)。デコレーションは UI の写し(影は落ちる)、効果と概観は非常用で始まり、M7 のホスト(段 4)の最初の束(約 1 秒)で宣言に戻り、M7 が段 4 の写しを書き直す。既定の expo に送りを入れると写しはふだん段 5 なので、ロールバックの直後の約 1 秒は非常用になる。受ける(ロールバックは稀)。M8 に戻すと段 4 の写しを読む。SDK 5 の API を使う利用者の C# は M7 のホストでコンパイルできない(前の世代か既定のポリシーになる。J-7661 と同じ種類。`docs/daily-use.md` のロールバックの節に書く)。
- **m3(M6)へのロールバック**: M6 は宣言の写しを読まず、UI の写しのフィールド 36 を読み飛ばす。カーソルはどちらの写しにもない。M7 の `nested_m7_m6_m7_round_trip` と同じ形で M8 → m3 → M8 を見る。
- **F で凍らせるもの**: `frozen/tier5.binpb` を `frozen/README.md` の作り方で(`protoc` 36.1、`--include_imports`、ソースの情報なし、capped の下で 2 回作って同じバイト、`tier4.binpb` を元のスキーマから作り直してバイトが同じ)。R の最後の凍結は今のスキーマで作り直してバイトを比べる。
- **互換の試験で変わるもの**(`crates/koke-policy/tests/compatibility.rs`): `the_frozen_stages_are_in_the_schema_unchanged` に `tier5`、`the_fifth_stage_keeps_the_fourth`、`the_fifth_stage_s_entries_are_the_freeze_table_s`(`STAGE5_FIELDS`、`STAGE5_VALUES`)、`the_fifth_stage_holds_its_entries`、`KEPT_FOR_LATER` は変えない、版の行列 `every_host_and_kokewm_of_m2_to_m8_…` に kokeWM M8 [2, 5] とホスト (5, 2)、(5, 5) の行。**J-7932 の直し**: `Shapes` が列挙の reserved の範囲と名、メッセージの reserved の名を持ち、`UiStyleState` の `reserved 4` を値にする変更が落ちる(段 K で入れ、段 1–4 の記録と今のスキーマの違いが出れば段 5 の凍結の前に記録する。J-8420)。
- **文書**: ADR-022 の追記「M8 の段 5(表の案)」(K)、「M8 の段 5(凍結の候補 / 凍結)」(F / R)。ADR-031 の追記(文字の影、live カーソル)、ADR-032 決定 15 の注(送りは段 5 で入った)。 注(2026-11-20、CP-M8-2): ADR-031 の注(文字の影、live カーソル、台帳の鍵)と ADR-032 決定 15 の注(送りは段 5 で入った)を書いた(J-8730、J-8731)。

## 5. 波と関門

共通の門: `scripts/check.sh`(cargo test、fmt、clippy、SPDX など)、`scripts/check-cs.sh`、GPU の試験は `scripts/check-gpu.sh` で(段は `--tier smoke|full|s9` だけ。波の GPU の試験は `-p` の包みと nextest の絞りで選ぶ。例: `scripts/check-gpu.sh -p kokewm-core -E 'test(/text_shadow/)'`。J-8453)。どのメモリを使う走りも `scripts/capped.sh` を先に(cap を先に)。作業者ごとの作業木と target(target は作業木をまたいで共有しない)、ディスクの床 60 GB(作業者ごとに約 7 GB)。どの新しい試験も 1 行の変異で赤を見る(116.14、120.9 の J-8188)。見直しは波ごとに軽く(読む確かめ手 1 人)。Codex は R だけ。

| 段 | 中身 | 門 | 見直し |
|---|---|---|---|
| **M8-0**(これ) | 計画、段 5 の表の案、judgment-log 122 章。読み手 4 人 | 文書だけ | Codex の計画の見直し 2 束(CXP1、CXP2。J-8427)、抜けの確かめ 1 人、統合の読み |
| **P0**(捨てる作業木。製品の木に何も入れない。記録は `docs/research/evidence/m8-p0/`) | **P0-T**(CPU。0.25 日): 影のマスク(距離変換 + 3 回の箱のぼかし)の worker の時間とバイト。典型(約 900 × 64 px の題、半径 8)と最悪(4096 論理 px の題、尺度 2、半径 32 と 64、spread 16、ラスタの上限の近く)。目安(推論): 典型 ≤ 2 ms、最悪 ≤ 50 ms。結果のラスタと作業配列を分けた最大のバイトと、同じ被覆を半径と spread で分けたときの仕事を記録する(J-8431)。半径の上限 32 か 64 を決める。3 回の箱と Gaussian の差の 1 枚。**P0-C1**(CPU。0.1–0.25 日): `TreeLook::raster` の 1 フレームの費用(24 px のリング 3 品目、64 px の波紋 10 品目、最悪 256 px 64 ノード、尺度 1/1.5/2、全画素の `each` と外接矩形の `each`)。主のループ(≤ 100 µs)か worker と 1 フレームの遅れかを決め、画素·品目の上限の値を決める(上限は一時の待ちで、1 フレームに少なくとも 1 枚は描く。J-8435)。**P0-C2**(GPU、短い。A770。0.25 日): 144 Hz で 10 秒、絵の変化ごとの `import_memory` と同じ大きさのテクスチャの書き換えの時間、確保の回り、census。`overlay.rs` の道を決める。W-C の頭で回してもよい。送りは P0 なし(RO: 新しい資源も費用の不明もない。J-8412)。注(2026-11-20): P0-T と P0-C1 は済み(測った。頭の記録「K と P0」、`docs/research/evidence/m8-p0/`。judgment-log 123.2)。P0-C2 は M7 のマージの問い Q38(机の指紋)の答えを待ち、答えの後に W-C の頭で回す(J-8524)。注(2026-11-20、ユーザーの答え): Q38 は閉じた(121.10 の J-8276)。P0-C2 は次のワークフローの GPU の回で回す(126 章の J-8769) 注(2026-11-21、GPU の回): P0-C2 は済み(測った。`docs/research/evidence/m8-p0/P0-C2.md`。judgment-log 127.3 の J-8792、J-8793)。今の絵ごとの import のまま(見本のリングの大きさで 1 回の中央値 18.7–23.6 µs、p99 56.5–80.3 µs。同じテクスチャの書き換えは 11–16 µs 軽いが、9 章の性能の際) | capped、`check-gpu.sh`(P0-C2)、指紋 | なし(数を計画に戻す) |
| **K**: 契約と段 5 の共通の配管 | `PROTO` の足し、prost の生成、koke-policy の型、変換、検べ(上限、live の規則、送りの組)、`Command::version` の中身の版、`session.rs` [2, 5]、`tier.rs` の出の落とし。C# の Wire の生成、`TierGate.WithoutVersion5`、`PolicySession` 5、`KokeSdkApi(5)` と `records-5.txt`、skel。`testdata/tier5/` の見本の下書き(5 つ: text-shadows、cursor-live、overview-send、stripped-for-tier4、mixed-tier4-tier5(段 4 の塗りと段 5 の部分を両方持つ命令))。`TierGate` の外しの順と判定し直し(J-8438)。`compatibility.rs` の段 5 の下書きと J-7932 の直し。ADR-022 の追記(表の案)。注(2026-11-20): 済み(作業者 K1、K2。頭の記録「K と P0」、judgment-log 123.3、123.4)。段 5 の宣言は受けて検べて運び、描き、再生、送りは波 | `check.sh`、`check-cs.sh` | CP-M8-1(軽い: 読む確かめ手 1 人。表と `PROTO` を 1 行ずつ照らす)。注(2026-11-20): 合格、軽い文書の指摘 1 つを直した(123.5) |
| **W-T** 文字の影(作業木 1) | T1: koke-text の `shadow.rs`(P0-T の後)と koke-ui(Part、Paint、Look、継承、golden)。T2: app の溜めの層、影と見せている文字の鍵の一致、(ノード, 層)の放し、描き、`shadow_reach`、census、UI の写し(段 5 の動きを外す)。T3: SDK の API、見本、L3、e2e、`daily-use.md`(書き方と VRAM の行) 注(2026-11-20): 済み(fcde4944、1717918f、4b308d28、直し eb6593dc。05:10–12:15、約 7.1 時間。W-C、W-O と並べ、build.lock の待ちを含む。judgment-log 124.1)。門は `check.sh` と `check-cs.sh` で、どのコミットもその木で緑。`check-gpu.sh -p kokewm-core`(影の試験の絞り)は Q38 の答えの後の最初の GPU の回で回し、L3 4 つと e2e 1 つ(`E2E_SMOKE`)の赤をそれぞれ 1 行の変異で見る(J-8524、J-8563、J-8564、J-8566)。 | `check.sh`、`check-cs.sh`、`check-gpu.sh -p kokewm-core`(影の試験の絞り) | 波の終わりに 1 人。注(2026-11-20): 読む確かめ手 1 人で合格、軽い指摘 8 つ。F1–F7 を直し、F8 は J-8568 のまま(J-8567、J-8569–J-8576) |
| **W-C** 動くカーソル(作業木 2) | C1: koke-ui の `Heading` と Angle、`WindowMotion` の規則の列挙、`app/cursor/live.rs`、入力の結び。C2: 外接矩形のラスタ、live の絵の溜め、フレームの道、予算と数え、census、テクスチャの道(P0-C2)。C3: SDK、見本、L3、e2e、`daily-use.md`(live カーソルの見本と画面の録画の 1 行) 注(2026-11-20): 済み(b597fa11、0a2f7343、622720ad、直し b5518035。05:10–12:37、約 7.4 時間。judgment-log 124.2)。門は `check.sh` と `check-cs.sh` だけで、各コミットの木で緑。`check-gpu.sh -p kokewm-core`(カーソルと overlay の絞り)、L3 の 4 つ、e2e `nested_cursor_live` の回し、`nested_cursor_decoration` の回し直し、P0-C2 は Q38 の答えの後の最初の GPU の回で(J-8620、J-8632、J-8634)。テクスチャの道は今の絵ごとの import のまま(J-8610)。 | `check.sh`、`check-cs.sh`、`check-gpu.sh -p kokewm-core`(カーソルと overlay の試験の絞り) | 波の終わりに 1 人。注(2026-11-20): 読む確かめ手 1 人で合格、軽い指摘 4 つ(WC-R1–WC-R4)を直した(J-8635、J-8637–J-8641) |
| **W-O** 送り(作業木 3) | O1: 押しの状態機械、`send.rs`、bridge、段の門の出。O2: `flight.rs`、overview_draw の追加のノードとタイルから外す。O3: SDK、既定の expo、L3、e2e、`daily-use.md`(expo のドラッグ、放しのクリック、元に戻す方法) 注(2026-11-20): 済み(27555279、37daa4da、87e7bfbc、直し b598ed49。05:10–11:55、約 6.7 時間。judgment-log 124.3)。門は `check.sh` と `check-cs.sh` だけで、どのコミットもその木で緑。`check-gpu.sh -p kokewm-core`(概観の試験の絞り)は Q38 の答えの後。GPU 待ちは L3 3 つと e2e `nested_expo_drag_send`(頭の記録「3 つの波と CP-M8-2」の表)。 | `check.sh`、`check-cs.sh`、`check-gpu.sh -p kokewm-core`(概観の試験の絞り) | 波の終わりに 1 人。注(2026-11-20): 読む確かめ手 1 人で合格、F1–F4 を直した(F2 だけが振る舞いの直し。J-8687、J-8693–J-8696) |
| **CP-M8-2** | 3 つの波を `m8` に合わせ、合わせた木で門を回す。軽い見直し(3 つまとめて 1 人と確かめ手 1 人)。判断と文書(architecture、daily-use、ADR の注)。注(2026-11-20): 合わせ(33cf5166、0fb11d00、00e36ce6。git のぶつかりは 7 つで、どれも 2 つの波の和で解いた。持ち上げの上の live カーソルの L2 の行を 1 つ足した。judgment-log 124.4)、合わせた木の門(緑)、判断の 124 章と仮の番号の付け直し、文書(architecture、ADR-005、ADR-020、ADR-022、ADR-031、ADR-032、この計画、README、daily-use。124.5)を済ませた。軽い見直しとその直しも済ませた(124.6)。GPU の門は Q38 の答えを待つ | 全部の門 | 軽い。注(2026-11-20): 読む見直し手 1 人と確かめ手 1 人で合格。軽い指摘 4 つ(m1–m4)と確かめ手が足した抜け 1 つは、どれも文書と記録の直しで、全部直した(J-8742–J-8756) |
| **m7 の直しの取り込み** | m7 のマージの準備の直し(Codex の見直しの直しなど)を `m8` にマージ(J-8209)。F の前に 1 回(凍結と互換の試験をマージした木で回す)。ぶつかれば `policy.proto` の注と SDK を先に。m7 が `main` にマージされていれば、`tier4-subject.sh` の固定を 9764574a からマージの先へ替える(J-8422、J-8453)。注(2026-11-20): K の始めに取り込んだ(8b31b67a。d678ab47 まで。ぶつかりは文書だけ。J-8457)。後の取り込みは文書だけ(m7 のマージの書類と、m7 が `main` に入った後の `main` の先)の見込みで、F はこの取り込みを含む木で凍結と互換を回す。`tier4-subject.sh` の固定は F のまま。注(2026-11-20、ユーザーの答え): m7 のマージの書類(4fb38bad。ユーザーの答え、ADR の状態、S12 の閉じ)を文書だけで取り込んだ(ac6bde09。126 章の J-8770)。m7 には普段使いの直し 4(枝 `m7-fix4`、judgment-log 125 章)がコードで入るので、F の前にそれを取り込み、全部の門を回す。`main` は指揮が m7 へ早送りする(121.10 の J-8279)。注(2026-11-21、GPU の回): 普段使いの直し 4(`m7` の a5444db5。graphical-session.target、Q29 の網のガラス、見直しの直し)を `--no-ff` で取り込んだ(judgment-log 127.1 の J-8775–J-8781)。ぶつかりは文書だけ(README と judgment-log)で、コードは git がぶつからずに合わせた。合わせた木で `check.sh` と `check-cs.sh` を回した。直し 4 の GPU の L3 1 本(125.2 の J-8318)は、M8 の GPU の回と一緒にこの木で回す(J-8780)。F はこの木で凍結と互換を回す。`tier4-subject.sh` の固定は F のまま。注(2026-11-21、直し 4 の後の分の取り込み): `m7` の a5444db5 の後の 4 つのコミット(d394e7dd の `graphical-session-pre.target`、86560e72 の kokewm 自身の持ち手、cdbffb3a の zombie の試験、91e659a6 の文書)を `--no-ff` で取り込んだ(judgment-log 127.8 の J-8826–J-8832)。ぶつかりは文書だけ(README と judgment-log)で、m8 は 4 つのコミットのコードのファイルを変えていない。合わせた木で `check.sh`(持ち手の試験を含む)と `check-cs.sh` を回した。`m7` の今の先 91e659a6 まで `m8` にある。F はこの木で凍結と互換を回す。`tier4-subject.sh` の固定は F のまま。注(2026-11-21、F の 1 つ目): 固定は 91e659a6 にした(judgment-log 128.1 の J-8833。`main` が別の所で終われば R が固定し直す) | 全部の門 | — |
| **F** | `tier5.binpb` の候補、`compatibility.rs` の段 5、`tier5_matrix`(L2。`tier4_matrix` の形: 始め × 接続)、`scripts/tier4-subject.sh`(9764574a から合成器と C# launcher を `tier3-subject.sh` と同じ形で作る。初回の Rust と dotnet のビルドを含む)、行列の e2e(下の 7 章。新しい e2e は `E2E_FULL_IGNORED` と subject の環境変数に登録する)、`check-gpu.sh` の full の段が `tier4-subject.sh` を `tier2-`、`tier3-subject.sh` と同じく呼び、`KOKEWM_E2E_TIER4_BIN` と `KOKEWM_E2E_TIER4_CS` を渡す(J-8453)、往復の e2e(写しの往復と、利用者のポリシーの往復。J-8443)、合わせた release の測り(記録だけ。関門でない)、凍結の表の頭を「凍結の候補」、S13 の紙 `docs/design/m8-s13-checklist.md`、`docs/daily-use.md` の新しい節「M8 の版に移るとき」(文字の影の書き方、live カーソルの見本、expo のドラッグと送り、expo のクリックが押しから放しへ移ること、元に戻す方法、M7 へのロールバックの直後の約 1 秒の非常用、SDK 5 の API を使うソースは M7 で前の世代か既定のポリシーになること。新しい文は「ワークスペース」と書き、触れる行の古い言い方もワークスペースに言い換える。J-8210、J-8453)。**答えのない 10 章の問い**を並べ、それに頼る振る舞いを確定と見なさない。注(2026-11-20、ユーザーの答え): 10 章の問いは全部答えがあり、並べるものはない(126 章) 注(2026-11-21、F の 1 つ目。judgment-log 128.1): `scripts/tier4-subject.sh` を足し(固定は 91e659a6。J-8833)、`check-gpu.sh` の full の段に結んだ(J-8835)。行列の e2e は `nested_stages_tier5` の 4 本(7 章の (i)–(iii) と M6 の本物の SDK の follower)と `nested_cursor_live_hosts_5_4_3_2`(互換の行列のカーソルの行)で、どれも GPU で緑と 1 行の変異の赤を見た。follower の行は、表の案の L2 でなく e2e(J-8841)。残りは `tier5.binpb` の候補、`compatibility.rs` の段 5、`tier5_matrix`、往復の e2e、release の測り、凍結の表の頭、S13 の紙、`docs/daily-use.md` の節、full の GPU の段 注(2026-11-21、F の 2 つ目。judgment-log 128.2): 往復の e2e(`nested_rollback_tier5` の 4 本。M8 → m3 → M8 は前からの M7 の名の 2 本が担う)を入れ、GPU で緑と 1 行の変異の赤を見た。残りは `tier5.binpb` の候補、`compatibility.rs` の段 5、`tier5_matrix`、release の測り、凍結の表の頭、S13 の紙、`docs/daily-use.md` の節、full の GPU の段 注(2026-11-21、F の 3 つ目。judgment-log 128.3): `tier5.binpb` の候補(`frozen/README.md` の作り方。2 回作って同じバイト、`tier4.binpb` も元のスキーマから同じバイトに作り直せる)、`compatibility.rs` の段 5(記録の行、記録を見る `the_fifth_stage_keeps_the_fourth` と `the_fifth_stage_holds_its_entries`、段 5 の壊す変更 5 つ)、L2 `tier5_matrix`(5 つの始め × 6 つの接続。接続はホストなし、段 2、段 3、段 4、段 5、既定のパッケージを宣言しない段 5)、凍結の表の頭、ADR-022 の追記を入れた。どの新しい試験も赤を見た(記録のない回と 1 行の変異)。凍結の表 4 章の見本 `unknown-enum-to-policy-tier5` はまだない(J-8872)。残りは release の測り、S13 の紙、`docs/daily-use.md` の節、full の GPU の段、その見本 注(2026-11-21、F の 4 つ目。judgment-log 128.4): 合わせた release の測り(M7 の F の 20 の回と、M8 の行の 4 つ。記録だけ)、S13 の紙、`docs/daily-use.md` の節「M8 の版に移るとき」を入れた。残りは full の GPU の段とその見本(頭の記録「F」の「残り」) 注(2026-11-21、F の門。judgment-log 128.5): full の GPU の段を F の最後の木で回し、緑。残りは見本 `unknown-enum-to-policy-tier5` 注(2026-11-21、F の見直しの直し。judgment-log 128.6): 3 つ目の注の「どの新しい試験も赤を見た」は、`tier5_matrix` の 5 本のうち 2 本(`the_matrix_on_a_stage_5_copy`、`the_matrix_on_the_m6_copy_alone`)にだけ当たっていた。残りの 3 本は 1 行の変異で赤を見た(J-8901)。見本は `unknown-enum-from-policy-tier5`(from_policy)として入れた(J-8907–J-8910)。F の行の残りはない | 全部の門、full の e2e | — |
| **S13** | ユーザーの短い 1 回(30–45 分。M7 の S12 の形): 題の影の見本、live カーソルの見本(押し、波紋、ドラッグの向きの傾き、静まった後に CPU と GPU が静か、144 Hz の出力と別の出力をまたぐ)、expo で窓を別のワークスペースへ送る、M7 へのロールバックと戻り(任意)。R で手触りの値か操作を変えたら、その項だけを短く見直してもらう(新しい S は作らない。J-8447) | ユーザー | — |
| **R** | Codex の見直し(1 束か 2 束)、直し、残りの問いを聞く、最後の凍結(今のスキーマで `tier5.binpb` を作り直してバイトを比べる)。`main` へのマージはユーザーの承認のとき | 全部の門 | Codex |

- 波の並べ方(J-8417): K の後に W-T、W-C、W-O を並べる(触るファイルが分かれる: koke-text と app/ui、app/cursor と overlay、app/overview)。ぶつかりうるのは `KC/app/windows.rs` と `visual.rs`(W-C と W-O)、`TierGate.cs` と `PolicySession`(K に寄せた)、`docs/`。
- 削る順(期限のとき。案): 飛行のばね(即時に置く。そのときは 10 の Q8 の (a) の「飛んで収まる」を「すぐ収まる」と読む。J-8441)→ 波紋の見本の凝り → `TEXT_SHADOW_MIX` の binding。契約の面は K で決めたものを削るなら `reserved` にする。

## 6. 日程

- 5–8 暦日は**目当て**で、約束でない。前提: 飛行は配線ごと作るか削る(5 章の削る順)、カーソルのラスタは主のループに収まる(P0-C1 が worker を選べばその分が増える)。M7 の比を性質の違う仕事にそのまま移すのは強すぎるので、K と最初の波の後に残りの仕事だけを 1 回数え直す(新しい関門は足さない。J-8445)。Codex の計画の見直しで見つかった作業(置き場の表、飛行の配線、持ち上げの描く道、subject の C# と登録、利用者のポリシーの往復、段の外しの順)は下の表に足してある。抜けの確かめで足した作業(送りの焦点、家族、遷移の抑え、持ち上げの間のキー、UI の写しの外し、live カーソルの L2 の足し、`daily-use.md` の節、`check-gpu.sh` の結び)はどれも小さく、W と F の幅の内に数える(推論)。Q10、Q11 で勧めと違う方を選んでも費用はほぼ同じ。 注(2026-11-20): P0-C1 が worker と 1 フレームの遅れを選んだので(J-8468)、「カーソルのラスタは主のループに収まる」の前提は外れ、W-C はその分増える。K の本当の時間(取り込みから CP-M8-1 の直しまで約 3 時間、統合を足して約 0.15–0.2 暦日)と P0(並べて約 1.5 時間)は頭の記録「K と P0」。数え直しは上のとおり最初の波の後(J-8525)。
- M7 の本当の暦(judgment-log の各章の日付): M7-0(11-07)から最後の凍結(11-16)まで約 10 暦日。計画の見積りは集中の 30–42.5 週で、週の単位は実際の約 20–30 倍だった(RK の 2.2)。M8 は暦日で見積もる。
- 読み手の集中の見積りの和: 文字の影 13–17 日、カーソル 3.25–5 週、送り 1–1.5 週、共通と F と R で約 1.5–2 週 → 約 8–12 集中の週。M7 の比で 3–4 暦日の仕事に、CP、取り込み、F、R の固定の分を足す。

| 段 | 暦日(推論。ユーザーの待ちを除く) |
|---|---|
| M8-0 | 0.5(2026-11-19) |
| P0(K と並べてよい) | 0.25–0.5(本当: 約 0.06。P0-C2 を除く。2026-11-20) |
| K と CP-M8-1 | 0.75–1.25(外しの順と混ぜた見本を含む)(本当: 約 0.15–0.2。統合を含む。2026-11-20) |
| W-T、W-C、W-O(並べる) | 1.5–2.25(最長は W-C。W-O は置き場の表、飛行の配線、expo の道の持ち上げを含む)(本当: 約 0.3。05:10–12:37 の約 7.5 時間。2026-11-20) |
| CP-M8-2 | 0.25–0.5(本当: 約 0.1。12:40 ごろから見直しの直しのコミットまで約 2.5 時間(約 0.1 暦日)。2026-11-20) |
| m7 の直しの取り込み | 0.25(m7 のマージの準備の進みによる) |
| F | 0.75–1.25(subject の Rust と C# の初回のビルド、登録、利用者のポリシーの往復を含む) |
| S13 | 0.25(ユーザーの 30–45 分) |
| R(Codex、直し、問い、最後の凍結) | 0.75–1.25 |
| 計 | **約 5–8 暦日**(推論。目当てで約束しない。K と最初の波の後に数え直す) |

- 最長の道は K → W-C → CP-M8-2 → F。ユーザーの待ちは 10 章の答え(答えまで勧めで進む)と S13 と R の問い。注(2026-11-20): 10 章の答えは来た(judgment-log 126 章)。
- 注(2026-11-20、CP-M8-2。数え直し。J-8445、J-8525): 3 つの波は 2026-11-20 の 05:10–12:37 に並べて回り、約 7.5 時間 ≈ 0.3 暦日(見積り 1.5–2.25)。W-T は約 7.1 時間、W-C は約 7.4 時間、W-O は約 6.7 時間で、どれも build.lock を分け合った待ち(変異のビルドは 1 回で最大約 13 分待った)を含む。最長は見積りどおり W-C。ここまでの本当は M8-0 0.5(11-19)、P0 約 0.06、K と CP-M8-1 約 0.15–0.2、波 約 0.3 の和で約 1 暦日(見積りの和 3–4.5)。比を性質の違う仕事にそのまま移すのは強すぎる(J-8445)が、残り(CP-M8-2 の残り、m7 の取り込み、F、S13、R。見積り 2.25–3.5)もエージェントの分は見積りの数分の 1 の見込みで、約 1–1.5 暦日(推論)。F の subject の初回のビルドと最初の GPU の回(L3 11、e2e 3、P0-C2)は比が効きにくく、GPU の回で赤が出ればその直しが足される。ユーザーの待ち(Q1–Q11、Q38、S13、R の問い)は数えない。CP-M8-2 の本当の時間は下の注(J-8737、J-8755)。
- 注(2026-11-20、CP-M8-2 の見直しの直し。J-8755): CP-M8-2 は 12:40 ごろ(最初の合わせ 33cf5166 は 12:42)から見直しの直しのコミットまで約 2.5 時間(約 0.1 暦日)(見積り 0.25–0.5)。合わせ 2 つと門で約 45 分、統合で約 40 分、軽い見直しで約 30 分、直しと門で約 30 分。ここまでの本当は約 1.1 暦日(見積りの和 3.25–5)。残り(m7 の取り込み、F、S13、R。見積り 2–3 暦日)のエージェントの分の読み(約 1–1.5 暦日。推論)は変えない。ユーザーの待ちは数えない。

## 7. 試験の方針

- 116–120 章の教えを保つ: 試験は製品の道を通す(試験だけの読み口にしない。本物のホスト、本物の M7 と M6 の subject)。e2e の見えは画面の画素(grim)で読み、壁時計のきつい線に頼らない(J-7885、J-7892)。どの新しい試験も 1 行の変異で赤を見て、赤の記録を `target/m8/.../red/` に残す。溜めには最初から上限、census、忘れ(J-8085)。振る舞いを変えるときは doc、留める試験、judgment-log を一緒に。断りは種類ごとに 1 回、クライアントを切らない(120.8)。
- 層: L0(純粋。koke-policy、koke-text、koke-ui、kokewm-core の純粋な型)、L1(C#)、L2(headless の testkit)、L3(GPU。`check-gpu.sh` の段)、e2e(入れ子の kokeWM。full の重いものは `#[ignore]`)。各機能の表は 3 章。
- 段 5 の行列(F): `tier5_matrix`(L2): 始め(空、M6 の写しだけ、正常な段 4 の写し、正常な段 5 の写し、壊れた写し)× 接続(段 3、段 4、段 5 のホスト、段 5 で既定のパッケージを宣言しないホスト)。接続には段 2 のホストも入れる。e2e: `nested_tier4_host_on_tier5_compositor`、`nested_tier5_host_on_tier4_compositor`(M7 の subject)、`nested_tier_switch_5_4_5`、`nested_m8_m7_m8_round_trip`(写しの STAGE 4/5 と UI の写しの影)、M8 → m3 → M8。利用者のポリシーの往復(M7 の `nested_m7_m6_m7_round_trip_with_the_users_policy` の形、J-7661): 同じ旧い API の利用者のソース、state、cache で M8 → M7 → M8 と M8 → m3 → M8 を各版の launcher で通す。別に、SDK 5 の API を使うソースが M7 で前の世代か既定のポリシーになり、M8 へ戻すと元に戻ることを見る。M7 の subject は新しい `scripts/tier4-subject.sh`(`tier3-subject.sh` の形で、ユーザーの入れた 9764574a の合成器と C# launcher をオフラインで作る。J-8422)。新しい full の e2e は `scripts/e2e-tiers.sh` の `E2E_FULL_IGNORED` と subject の環境変数に登録する(名を足して `#[ignore]` にするだけでは full で回らない。J-8443)。関門ごとの `--tier smoke`(`E2E_SMOKE`)には 3 つの機能の e2e(見本 `ui-text-shadow`、`nested_cursor_live`、expo の送り)を入れ、段の行列と往復は full だけ(J-8453)。 注(2026-11-21、F の 1 つ目。judgment-log 128.1): `nested_tier4_host_on_tier5_compositor`(M7 の本物の既定のホスト、state の始め 5 つ)、`nested_tier5_host_on_tier4_compositor`(M7 の kokewm に出荷のホスト、カーソルの見本、文字の影の見本)、`nested_tier_switch_5_4_5`、M6 の本物の SDK の follower の行(`nested_m6_host_follows_a_send_in_the_copy_s_expo`)、カーソルの互換の行(`nested_cursor_live_hosts_5_4_3_2`)を入れた。M7 の subject は 91e659a6(J-8833)。古い版を要る 3 本は `E2E_FULL_IGNORED`、ほかの 2 本は `E2E_FULL`(J-8845)。`tier5_matrix` と往復はまだ。 注(2026-11-21、F の 2 つ目。judgment-log 128.2): 往復は新しい module `nested_rollback_tier5` の `nested_m8_m7_m8_round_trip`(写しの STAGE 5 を M7 が丸ごと断り、UI の写しの影は M7 で描かれず M8 で戻る)、`nested_m8_m6_m8_round_trip`(同じく M6 で)、`nested_m8_m7_m8_round_trip_with_the_users_policy`(旧い API の源、各版の launcher、M7 が段 4 の写しを書き M8 が読む)、`nested_m8_m7_m8_round_trip_with_an_sdk5_source`(SDK 5 の源は M7 でコンパイルできず組み込みの既定のポリシー、M8 で溜めから戻る)。M8 → m3 → M8 の利用者のポリシーと宣言の写しの分は前からの `nested_m7_m6_m7_round_trip_with_the_users_policy` と `nested_m7_m6_m7_round_trip`(この木では M8 → m3 → M8)。どれも `E2E_FULL_IGNORED`。行列の (iii) に L2 を 1 本足した(持ち上げの途中の版 5 から 4 への切り替え)。`tier5_matrix` はまだ。 注(2026-11-21、F の 3 つ目。judgment-log 128.3): L2 `tier5_matrix` を `tier4_matrix` の形で入れた: 始め 5 つ(空、M6 の写しだけ、正常な段 4、正常な段 5、壊れた段 5)× 接続 6 つ(`tier4_matrix` のホストなしの列と、段 2、段 3、段 4、段 5、既定のパッケージを宣言しない段 5)。升目は expo の中で窓を別のワークスペースのタイルへ運んだ結果(送るか、ホストへの知らせにモードがあるか)と、ポリシーの UI の段 5 のスロットの数も見る。
- 測り: P0 の数のほかは記録だけ(J-6105)。カーソルの割り当て、影の worker の時間、送りの飛行は F の合わせた release の測りに 1 行ずつ。 注(2026-11-21、F の 4 つ目。judgment-log 128.4 の J-8876–J-8885): 合わせた測りは M7 の筋書きのまま回し(M7 と並べて読む)、3 つの行は別の測りにした: live カーソルの割り当て `app::cursor::measure`、送りの持ち上げと飛行 `app::overview_draw::measure` の `a_send_s_carry_and_flight_against_the_share`、影の worker の時間は koke-text の `loop_budget.rs` の前からの 2 本。記録は `docs/research/evidence/m8-meas/`。
- 注(2026-11-20、3 つの波): `E2E_SMOKE` に `nested_text_shadow::nested_text_shadow_sample`、`nested_cursor_live::nested_cursor_live`、`nested_overview::nested_expo_drag_send` を登録した(J-8564、J-8632、J-8677)。どれもまだ回していない(Q38)。 注(2026-11-21、GPU の回): 3 つとも回して緑(`nested_text_shadow_sample` と `nested_expo_drag_send` は試験の誤りを直した後。judgment-log 127.2、127.4)。

## 8. 危うい所

| 危うさ | 重さ | 手当て |
|---|---|---|
| live カーソルの CPU のラスタが主のループを食う(今の `each` は品目 × キャンバスの画素) | 中 | 外接矩形の `each`、1 フレームの仕事の上限は一時の待ち(1 フレームに少なくとも 1 枚。J-8435)、P0-C1。重ければ worker と 1 フレームの遅れ。注(2026-11-20、P0-C1): 主のループに入るのは 24 px のリングの尺度 1.5 までだったので、worker と 1 フレームの遅れにした(J-8468) 注(2026-11-20、W-C): worker で入れた(J-8602、J-8605)。 |
| 絵の変化ごとの VkImage の作り直し(144 Hz で毎フレームの確保になりうる) | 中 | P0-C2 で同じテクスチャの書き換えかを決める。1,000 回の変化で census が平らな L3 注(2026-11-20、W-C): P0-C2 を待つ。1,000 回の変化の L3 は書いた(回していない。J-8610、J-8620)。 注(2026-11-21、GPU の回): P0-C2 は今の import のまま(J-8793)。1,000 回の変化の L3 は試験の直しの後に緑(J-8789)。 |
| Smithay がポインタの錠の中から `cursor_image` を呼ぶので、そこでポインタの位置を読むと待ち続ける(注(2026-11-20、W-C の C1 で起き、C2 の L2 が移動の grab の下で見つけた) | 高 | 求めは印だけにし、Smithay がポインタもキーボードも持たない所(入力の後、クライアントの要求の後、押しの境、フレーム)で追う(J-8617)。L2 が移動の grab とクライアントの面を出る動きで留める |
| 主のループの割り当ての和はもう 868 µs の線に対して 850 µs | 低 | カーソルの分は記録して既知の際に(J-6105)。重いと感じたら最適化 |
| 文字のラスタの回り(J-4798 の種類)が影の層の数だけ増える。要らなくなった層が残る | 中 | 色とずれのない鍵、共有の LRU と予算、別の census の行、(ノード, 層)での放し(J-8429)、作業配列の上限(J-8431) |
| 文字と影の届く時が違う(題の変化) | 低 | 待たない。影は見せている文字と被覆の鍵が合うときだけ描き、合わない間は影なし(数フレーム影が消えうる。J-8428) |
| 影が節点やデコレーションの外へ出て、damage、効果の写し、ガラスの網、曲げの層が切る | 中 | `shadow_reach` に箱の影と同じ読み(休みの値)で足し、動きの途中の越えは箱の影と同じ既知の際。W-T の T2 の最初に描く範囲を L2 と L3 で見る(隣の出力に出る影を含む。J-8430) 注(2026-11-20、CP-M8-2): L2 は W-T が足した(`KC/app/ui/drive/tests/text_shadow_reach.rs`。2 つの出力と版 5 のホスト。J-8549)。W-T の L3 の 4 つは届きを見ない(硬い影、光、色のグリフ、ロスト)。届きの L3 は足していない: GPU の回の前に赤を見られず(Q38)、L2 が `shadow_reach` の値と隣の出力の描きを留める。F の GPU の回の前に足すかを決める(J-8738)。 注(2026-11-21、F の 2 つ目): 届きの L3 `app::headless::gpu_tests::text_shadows::a_text_shadow_past_its_frame_is_drawn_on_the_next_output` を書き、GPU で緑と 1 行の変異の赤を見た(judgment-log 128.2 の J-8859)。 注(2026-11-27、M8 の R の W2。judgment-log 145.2 の J-11151): 届きは品目の休みの変換と品目の置き場で読む(品目の箱を影の分だけ広げ、休みの変換で写した外接の箱が飾った箱から出る分の最大。箱の影も文字の影も同じ。J-8430 を改めた。文字の影は箱を先に上下へ走りの測った高さまで広げる: 145.2 の J-11165)。 |
| 段 5 のホストと M7 の kokeWM: 部分を外さないと expo、デコレーション、カーソルが丸ごと断られる。外しの順を誤ると段 4 の塗りが黙って消える | 高 | `TierGate.WithoutVersion5` が外し、上の段から順に外して最後に版を判定し直す(J-8438)。L1、混ぜた見本(段 4 の接続で塗りが残り段 5 だけが落ちる、段 3 の接続で両方落ちる)、e2e `nested_tier5_host_on_tier4_compositor` |
| 宣言の写しが段 5 だと、M7 へのロールバックの直後の約 1 秒は非常用 | 低 | 受ける(J-8418)。`daily-use.md` に書く |
| 既定の expo のクリックが押しから放しへ移る(M7 との見た目の違い) | 低 | `daily-use.md` に 1 行、S13 で見る |
| 窓を持たないワークスペースの考えの自前のポリシー: どのワークスペースにもない窓を送るとワークスペースが付く | 低 | 入力を宣言したポリシーの同意と読む。`SetGroup` で戻せる |
| ANGLE の揺れ(速度の推定のノイズ) | 低 | 不感帯と 100 ms の窓、S13 で手触り。ほどきと戻しは段の後で、傾き ±1 の Map だけなので正しい(J-8433) |
| REPLACE の live カーソルは kokeWM 自身の移動とリサイズの形の間は隠れる | 低 | J-4597 のまま。ドラッグ中も見たいなら DECORATE |
| 押した style が根の大きさを変えても絵の箱は変わらない | 低 | SDK が断り、kokeWM は基の箱に描く(3.2。J-8452) |
| 送りが今の最小化と戻しの遷移を起こし、飛行と二重に動く | 中 | 送りの束は遷移なしの付け替え(J-8449)、L2 で遷移が始まらないことを見る 注(2026-11-20、W-O): `SetGroup` はもともと遷移を起こさない。送りは `State::reassign` で当てる(J-8652)。 |
| 焦点を持つ窓を見えないワークスペースへ送るとキーが見えない窓へ行く | 中 | 10 の Q10(勧めは見えている窓へ移す。J-8448) |
| 親とダイアログが別のワークスペースに分かれる | 中 | 10 の Q11(勧めは家族ごと。J-8450) |
| 凍結した後は live の意味(どこの押しも数える、全部のノードが pressed、大域の論理 px の起点)を変えられない | 中 | S13 の手触りの後に R で凍結 |
| m7 の直しの取り込みのぶつかり(`policy.proto` の注、SDK) | 中 | F の前に 1 回取り込み、合わせた木で凍結と互換を回す |
| J-7932 の直しで凍った段 1–4 の記録と今のスキーマの違いが出る | 低 | 出たら段 5 の凍結の前に記録する |
| SDK 5 の API を使う利用者の C# は M7 でコンパイルできない | 低 | `daily-use.md` のロールバックの節 |

## 9. 後に回すこと

- A3(J-6256 の閉じる相と OPEN の向き、F1 の出力の尺度、S4/F1 のキーのきっかけ、S1 の背景の α)。概観の UI のノード(`OverviewNode` の 6、J-5557)。はみ出し(J-8157)。ポリシーの overlay の場所(`UiDeclare` の 3、A8)。
- 段 4 の写しの UI の部分(J-7416、J-7536。ユーザーの B3 のまま)。
- アイコン、画像の影(10 の Q2)。影の半径と spread の変化のクロスフェード(J-8404)。A8 のマスクの upload と shader(VRAM が重ければ)。
- live カーソルを cursor plane に載せる(10 の Q4)、押した点に残る波紋(10 の Q5。選べば `CursorLive.mark = 2`)、worker のラスタか UI の GPU の道(P0-C1 が重いと言えば。注(2026-11-20): worker のラスタは M8 の W-C で入れる(J-8468)。GPU の道(カーソルの木を UI の要素で描きラスタをなくす)は重いと感じたときの次の手として残す)。
- live の絵の同じ大きさのテクスチャの書き換え(注(2026-11-21、P0-C2): 1 回あたり中央値で約 11–16 µs と片付けの 0.7–4.1 µs 軽く、GPU の画像の作りと壊しがない。今は絵ごとの import のまま。性能の際として、使って重いと感じたら入れる。J-8793、`docs/research/evidence/m8-p0/P0-C2.md` の 5 章)。 注(2026-11-21、見直しの直し): 128 px と 256 px の絵では、どちらの道でも 1 回の変化の p99 が 166–215 µs で、主のループのカーソルの割り当て(≤ 100 µs。J-8410)を越える。staging への写しが主で、道の選びでは変わらない。3.2 の溜めと予算の扱いのとおり既知の際として記録し、関門にしない(J-6105。judgment-log 127.7 の J-8817)。
- ANGLE のデコレーションと効果での使い、live の木の WINDOW_DRAG/RESIZE(J-8407)。
- 出力をまたぐ送り(持ち上げた窓をほかの出力の概観へ落とす。M8 ではモードの出力の外の放しは取り消し。J-8451)、送りを断る要求、持ち上げの状態を読む frame の記号(行き先の光り `CARRIED_OVER` を含む。J-8415)、cube と切り替えでの送り(J-8416)、`GROUP_ROW` の `drop`(cube の面からの持ち上げ。J-8442)、置き場の選びのフィールド(`OverviewSend` の 9)。
- 遠隔入力と Agent の Computer Use(2026-12-10 のユーザーの頼み。judgment-log 150 章の J-12543、J-12561): wayvnc に向けた仮想ポインタ(`zwlr_virtual_pointer_manager_v1`)など、Agent のためのキャプチャと操作の API(窓ごとに仮想マウスをいくつでも)。M9 の候補。計画は `docs/design/remote-input-and-agent-plan.md`(問い Q1–Q11 はまだ決めていない)。
- Win7 の曲げの B(自由度のため、後で。judgment-log 150 章の J-12562): 閉じるも曲げる(閉じるゴーストを効果のシェーダで描く)、曲げの間もガラスをぼかす(組み込みの曲げか契約の足し。J-8271 に触れる)。開くの曲げ(A)はユーザーのポリシーで使っている(J-12541)。
- Aero の塗り(judgment-log 150 章の J-12546): Aero のテーマの窓は fx の道(`Drawn::Under`)で枠のグラデーションの塗りが落ちる。直す案だけ(`Drawn::Under` でも Fill を描くか、fx の道に Fill を残す)。

## 10. ユーザーに決めてもらうこと

答えまで勧めで進める。ただし、ユーザーが決める振る舞いは、答えを judgment-log に記録してから確定とする(F の凍結の候補の前に答えのない問いを並べる)。費用はどれも 6 章と同じ暦日で書く(推論。読み手の集中の見積りを 6 章の比、集中の 1 週 ≈ 0.25–0.5 暦日で直した。J-8453)。 注(2026-11-20、3 つの波): W-T は Q1 (a)、Q2 (a)、W-C は Q3 (c)、Q4 (a)、Q5 (a)、Q6 (a)、W-O は Q7–Q11 の (a) の勧めで作った(J-8561、J-8562、J-8586、J-8611、J-8615、J-8624、J-8625、J-8633、J-8649、J-8650、J-8653、J-8665、J-8675、J-8677、J-8685)。答えを記録するまで確定と見なさない。 注(2026-11-20、ユーザーの答え): ユーザーが「全部おすすめで」と答えた。Q1 (a)、Q2 (a)、Q3 (c)、Q4–Q11 (a) で決まり、どれも上の判断で作った形のまま(judgment-log 126 章の J-8757–J-8767)。下の問いの文は答えの前のまま残す。

**Q1. 既定の装飾の題(タイトル)に、ぼかした文字の影を付けますか。**
- (a) 付けない。既定の見た目はそのままで、見本 `ui-text-shadow` と `daily-use.md` の書き方を足す。自分の装飾では 1 行で付けられる。
- (b) 控えめな影を付ける(例: 黒 40%、半径 3 px、下へ 1 px)。既定の見た目が変わる。
- 勧め: **(a)**。既定の見た目は Wayfire に合わせてあり(`DefaultDecoration.cs:12-13`)、普段使いの見た目が勝手に変わらないようにする。題を読みやすくしたいなら (b) を選んでください。値は後で変えられます。

**Q2. 影を文字だけに付けますか、アイコン(閉じる、最大化、最小化)にも付けますか。**
- (a) 文字だけ。
- (b) 文字とアイコン(アイコンは描き方が違う SDF の線なので、もう 1 つの道が要る。約 0.1–0.5 暦日を足す)。
- 勧め: **(a)**。頼みは「文字の輪郭」で、ボタンの光は今の箱の影(`Shadow.Glow`)で描けます。要れば後の段で足せます。

**Q3. どのボタンで「押した」にしますか(押している間の見た目、押しの波紋、ドラッグの向きの傾きのきっかけ)。**
- (a) 全部のボタン。
- (b) 左ボタンだけ。
- (c) C# がカーソルごとに選ぶ(既定は全部)。
- 勧め: **(c)**。契約のフィールド 1 つで済み、左だけの見た目も右クリックで波紋を出す見た目も書けます。どれでも、kokeWM が自分で使う押し(Mod+ドラッグ、概観、pick)も「押した」に数えます(手の動きをそのまま見せる)。

**Q4. カーソルが動いている間、hardware のカーソルプレーンを使いますか、合成しますか。**
- (a) 合成する(今のポリシーのカーソルと同じ。DECORATE なら普通のカーソルはプレーンのまま)。
- (b) REPLACE の live カーソルも、収まるときはプレーンに載せ、変わるたびに写す(約 0.25–0.5 暦日を足す)。
- 勧め: **(a)**。今のポリシーのカーソルはもう合成で、足す仕事がありません。(b) は波紋の大きさ、HDR の明るさ、回転した出力で条件の出入りが多い。使って重い・遅いと感じたら後で (b)。

**Q5. クリックの波紋(M6 で後に回したもの)をどうしますか。**
- (a) カーソルの木の中の押しの動きとして描く(ポインタと一緒に動く。契約の足しなし。見本に入れる)。
- (b) (a) に加えて、押した点に残る波紋(押したまま動いても押した所に残る。約 0.25–0.5 暦日を足す)。
- (c) M8 では作らない。
- 勧め: **(a)**。クリックはふつうポインタが止まった所で起きるので、見た目はほぼ (b) と同じで、契約が増えません。

**Q6. 既定のパッケージに動くカーソルを入れますか。**
- (a) 入れない(今のまま既定はポリシーのカーソルを宣言しない。live カーソルは見本から写して使う)。
- (b) 控えめな live カーソル(押すと少し縮む DECORATE のリング)を既定に入れる。
- 勧め: **(a)**。カーソルは好みが強く、普段使いの見た目を変えないため。見本をそのまま自分のポリシーに置けばすぐ使えます。

**Q7. 概観で窓を別のワークスペースへ送る操作は、何で行いますか。**
- (a) ドラッグだけ: expo でタイルの中の窓をつかみ、別のワークスペースのタイルへ落とす。
- (b) ドラッグとキー: (a) に加えて、ポインタの下の窓を Shift+数字(そのワークスペースへ)か Shift+矢印(隣のワークスペースへ)で送る。キーで送るのは**ポインタの下の窓**で、焦点のある窓ではない(expo で選んでいるのはワークスペースのタイルで、窓を選ぶ手がないため。キーだけでは窓を選べない)。ポインタの下の窓をキーで送る形は今の契約の案にある。焦点のある窓をキーで送る形はまだなく、(b) か (c) を選ぶときに、焦点のある窓も送れるようにするかを一緒に答えてください(するなら `OverviewSend.window` に `focused` を足す。空いた番号 10 で、9 は置き場の選びに空けてある)。
- (c) キーだけ(上の (b) の注と同じく、ポインタの下の窓。焦点のある窓も送るなら `focused` を足す)。
- 勧め: **(a)**。Wayfire の expo と同じ手の動きです。キーで送る操作は概観の外に既にあります(Ctrl+Shift+Mod+矢印)。契約は (b) の形も持つので、自分のポリシーでいつでもキーを足せます。帰結: expo のクリック(窓を見せる)は、押した時でなく動かさずに放した時に働くようになります。

**Q8. 送った後、画面は窓についていきますか。**
- (a) 留まる: expo は開いたまま、窓の縮図が送り先のタイルへ飛んで収まる(期限で飛行を削ったときはすぐ収まる)。続けてほかの窓も送れる。
- (b) ついていく: 送り先のワークスペースを見せて expo を閉じる(Ctrl+Shift+Mod+矢印と同じ)。
- 勧め: **(a)**。Wayfire の expo と同じで、何枚かをまとめて整理できます。ついていきたいときは、送った後にそのタイルを Return かクリックで選べば済みます。

**Q9. 送った窓は、送り先のワークスペースのどこに置きますか。**(第 2 版で書き直し。J-8440)
- (a) 落とした位置(範囲を絞る): 普通の窓は、掴んだ点を保って放した所に置く(画面からはみ出さないよう収める)。同じタイルの中へ落とせば、そのワークスペースの中で窓を動かせる。最大化、全画面、画面の端に寄せた(snap)窓は、ワークスペースだけが替わり、大きさと元に戻す時の大きさはそのまま。キーで送るとき(自分のポリシーで足した場合)は元の位置のまま。
- (b) 元の位置のまま: どの窓もワークスペースだけが替わり、位置、大きさ、最大化や snap の状態は変わらない。同じタイルへ落としても何もしない。(a) より軽い。
- 費用(暦日。推論):

  | 窓 | (a) | (b) |
  |---|---|---|
  | 普通の窓のドラッグの送り | ワークスペースの付け替えと、同じ画面の上の置き直し 1 つ(掴んだ点を保ち、画面の内に収める) | ワークスペースの付け替えだけ |
  | 最大化、全画面、snap の窓 | ワークスペースの付け替えだけ | 同左 |
  | キーの送り | ワークスペースの付け替えだけ | 同左 |
  | 差 | (a) は (b) に普通の窓の置き直しの枝と、その試験(窓のモードごとの表、同じタイルの中の移動)を足す。0.1 暦日未満 | — |

- どちらでも、送る直前に窓がまだあるか、同じ画面にいるか、送り先があるかを確かめ直し、違えば送りません。元に戻す操作はありません: 窓を元のタイルへドラッグし直すか、概観の外で Ctrl+Shift+Mod+矢印を使います。(a) では位置は戻した時に落とした所になり、(b) では位置は変わりません。窓の「家」(画面を抜き差ししても元の画面に戻る仕組み、J-8096)はどちらでも保たれます。
- 勧め: **(a)**。Wayfire の expo と同じで、放した所に窓が収まる見た目と合い、縮図が飛ぶ距離も短くなります。(b) との差は普通の窓の置き直し 1 つで、最大化や snap の窓は (b) と同じ扱いなので、複雑な場合は増えません。軽さを優先するなら (b) を選んでください。

**Q10. 送った窓がキーの行き先(焦点)だったとき、焦点はどうなりますか。**(第 3 版で足した。J-8448)
- (a) 今見えているワークスペースの一番手前の窓へ移す(ワークスペースを切り替えた時と同じ。見えている窓がなければ焦点なし)。送り先へついていくとき(Q8 の (b))は送った窓のまま。
- (b) 送った窓に残す。expo を閉じた後、キーは見えない窓へ行く(送り先のワークスペースへ移れば続けて打てる)。
- 費用: どちらも 0.1 暦日未満(推論)。
- 勧め: **(a)**。見えない窓へキーが行くのは打ち間違いのもとで、ワークスペースを切り替えた時の今の動きと同じになります。今の kokeWM は送りで焦点を動かさないので、決めないと (b) になります。

**Q11. 親の窓とそのダイアログ(保存の確かめなど、親に付いた子の窓)は、どう送りますか。**(第 3 版で足した。J-8450)
- (a) 一緒に送る: 親を送るとダイアログも同じワークスペースへ移り、置き場が動くときは同じだけずらす。ダイアログを持ち上げても親ごと送る(Wayfire の expo も親子をまとめて動かすと読んだ。確かめていない)。
- (b) 持ち上げた窓だけを送る。親とダイアログが別のワークスペースに分かれうる。
- 費用: (a) は (b) に約 0.1–0.25 暦日を足す(推論)。
- 勧め: **(a)**。ダイアログだけが別のワークスペースに残ると、親が応えないように見えて探す手間になります。

問いにしないもの(エージェントの選び。judgment-log の 122.3 と 122.5 に書き、ユーザーが覆せる): 文字の影の継承、半径と spread の即時の切り替え、文字の色の α を影に掛けないこと(J-8404)。送りを使う概観は expo だけ(J-8416)。REPLACE の live カーソルは kokeWM 自身の grab の形に譲る(J-8409)。送りはポリシーに聞かずに当てて知らせる(J-8413)。宣言の写しの STAGE の形とロールバックの直後の非常用(J-8418)。開いた概観からの送りは最小化と戻しの遷移を起こさず飛行だけが動く(J-8449)。持ち上げの間の Escape と開閉のキーは送らずに閉じ、ほかのボタンは無視し、モードの出力の外の放しは取り消し(J-8451)。UI の写しは段 5 の動きと binding を外して書く、live カーソルの根の大きさの読み、クライアントが隠したカーソルの間の押しの状態(J-8452)。注(2026-11-20): 持ち上げの間のカーソルの形(J-8718)は指揮がユーザーに聞き、「こだわりなし」で今のまま(judgment-log 126 章の J-8768)。
