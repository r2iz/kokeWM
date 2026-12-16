# CP-M7-R の Codex の見直し、3 つの観点の監査、直し、締め

- ステータス: 記録(2026-11-16、CP-M7-R の統合の時点)。ブランチ `m7`。出どころは、仕分けと監査と直しと統合の決めが A。ユーザーの番の項は 10 章(A1–A12、B11、C1、C2、覆せる B の項)。監査の勧めの平文は 12 章。締めは 13 章。**最後の凍結(A の答えの後)と `main` へのマージ(ユーザーの承認)はここではしていない**。追記(2026-11-16): ユーザーの答えと最後の凍結は 14 章(judgment-log 117 章)。
- CP-M7-R の観点(m7-plan 6 章の R の行): 最後の Codex と 3 つの観点の監査(継ぎ目、契約、試験の確かさ)。U の問いの答えが judgment-log にあり、採った振る舞いと parity の例外と公開の契約がそれと合うかを見る(CX3-9)。持ち込みの R の項(付録 A の「F の 2 段目の開いた点」の (2)): J-7744、J-7617/J-7638、J-7661/J-7754、J-7615 の (b)、4.9 の文(B7)、J-7711、J-7562 の m3 の注、凍結の候補の作り直しとバイトの比べ(J-7685)。Codex の回は CLAUDE.md のコミット前のコードの見直しの代わりも兼ねる(F の範囲。J-7706)。
- 束: CXR1(F の範囲 `9435ca1b..7671a9eb` の差分。コミット前の見直しの代わり)、CXR2(波の継ぎ目)、CXR3(契約とユーザーの答え)、CXR4(試験の確かさ)、CXR5(ユーザーの乗り換えと戻し)。範囲は M7 の全部 `c9698c24..7671a9eb`(CXR1 は F の範囲)、読むだけの作業木 `target/wt-cp-m7-r`(7671a9eb、clean。この統合で消した)。監査は AU-S(継ぎ目: M7 で全部を合わせたユーザーの 1 日)、AU-C(契約と U の答え)、AU-T(試験の確かさ)で、同じ木を読むだけ。ワークフロー `wf_6fad84a0-bd8`(台本 `m7-cpr`、写しは `target/m7/cpr/m7-cpr-v1.js`。2026-11-15 22:58 に 5 つの束を並べて始め、23:02–23:03 に終わった)。
- 直し: 持ち主ごとの 5 つの鎖(作業木はどれも 7671a9eb から)。指摘はどれも直しの入るファイルの持ち主の鎖へ回した(J-7904)。RENDER(`target/wt-m7-CRR`): 1 人目は持ち込みの項がなく起こさず、RENDER2(CXR4-1、CXR4-2、CXR4-4)→ 確かめ手。FX(`target/wt-m7-CRF`): 1 人目は起こさず、FX2(AU-T-9)→ 確かめ手。POLICY(`target/wt-m7-CRP`): POLICY(J-7744、J-7617/J-7638、J-7711、J-7562 の m3 の注)→ POLICY2(CXR1-1、CXR1-2、CXR2-1、CXR2-2、CXR2-3、CXR3-2、CXR5-1、AU-S-1、AU-T-1、AU-T-3、AU-T-6、AU-T-7)→ 確かめ手。CS(`target/wt-m7-CRC`): CS(J-7615 の (b))→ CS2(CXR4-5、AU-C-6)→ 確かめ手。E2E(`target/wt-m7-CRE`): E2E(J-7661/J-7754)→ E2E2(CXR4-3、AU-T-2、AU-T-4、AU-T-5、AU-T-8、AU-T-10)→ 確かめ手。docs/ だけの直し(DOCS)と、どの鎖も直さなかったものは統合の手(J-7909、J-7910)。patch は `target/m7/cpr/{CS,RENDER,FX,POLICY,E2E}.patch`、統合の作業は `target/m7/cpr/integ/`。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m7-r/CXR{1,2,3,4,5}.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CXR1.triage.md`–`CXR5.triage.md`(3 章)、監査 `AU-S.audit.md`、`AU-C.audit.md`、`AU-T.audit.md`(4 章、12 章)。
- 判断: `docs/design/judgment-log.md` の 116 章(116.1 仕分けの J-7786–J-7790、116.2 監査の J-7791–J-7793、116.3–116.5 CS の J-7794–J-7811、116.6–116.7 RENDER の J-7812–J-7826、116.8–116.9 FX の J-7827–J-7841、116.10–116.12 POLICY の J-7842–J-7872、116.13–116.15 E2E の J-7873–J-7903、116.16 統合の J-7904–J-7913。作業者の仮の番号を統合で割り直した)。

## 0. 要約

- **回した**: 5 つの束(gpt-6.1-sol、reasoning effort medium、`service_tier="fast"`、read-only)。5 つとも 1 回で終了コード 0。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。3 つの監査も読むだけ(AU-C だけが凍った記述子を読む capped の python の読み手を 1 回回した)。
- **指摘**: Codex 19 件(critical 1、major 14、minor 4)、監査 25 件(major 1、minor 24)。
- **仕分けの後**: Codex は確か 17、重複 2(CXR3-3 = CX18-3/J-7459、CXR5-2 = CX18-3/J-7768)、取り下げ 0(CXR4-3 は一部だけ取り下げ)。確かなものの重さは **major 1**(CXR3-1: シェーダが描けないときに契約が約束する `EffectBody.fallback` の効果が走らない。直しの選びが段 4 の意味に触れるのでユーザーの番)、minor 16。CXR5-1(Codex の critical: 利用者のシェーダの試用の記録を m3 が消す)は既定のパッケージでは届かず、ロストは ADR-021 で戻るので minor に下げ、直した。監査は確か 18(major 1 = AU-C-1、ユーザーの番)、重複 5、取り下げ 2。既定のパッケージ(シェーダを宣言しない)で m3 から M7 へ移るユーザーに、今日届く確かな誤りはない。
- **直した**(5 章): ユーザーの決めの要らない確かな指摘は全部直した(試験を先に、赤は `target/m7/cpr/red/`)。持ち込みの R の項(6 章)は、J-7744(段 4 より前のホストが話す間は宣言の写しを変えない)、J-7661/J-7754(m3 の kokewm と m3 の launcher が利用者のポリシーを運ぶロールバックの e2e)、J-7615 の (b)(作り直しの方針)を閉じ、J-7617/J-7638、J-7711、J-7562 の m3 の注は記録だけで閉じ、4.9 の文を実装に合わせて書き直した(B7)。凍結の候補 `tier4.binpb` は今の `PROTO` からバイトまで同じに作り直せた(9 章。J-7685 を閉じる)。
- **確かめ手が見つけて直したもの**(8 章): FX は短い回が誤って通る 4 つの道(組み込みが代わる、Rust の switcher が代わる、入力が戻らない、開きの途中だけを回す。J-7835–J-7838)、E2E は最初の乗り換えの e2e が ERROR の行を見ていなかったこと(J-7896)と、ユーザーの本当の乗り換え(m3 と m3 の launcher が skel のポリシーを証明し、その上で M7)の e2e(J-7897)、CS は段 4 の作り直しの方針が書き直すものの一覧の抜け(J-7809)、RENDER は文書の「緑」の誤り(J-7822)、POLICY は試験の穴 1 つ(終わった接続の鍵のパイプラインの断り。統合で試験を先に足した: J-7868、J-7910)。
- **統合**: 継ぎ目は 1 つ: RENDER の `set_after_send`(CXR4-2)と POLICY2 の `set_after_notice`(AU-T-3)が、koke-render の worker の同じ点(結果を送れた後)に 2 つの口を足し、`shader_losses.rs` の `BeforeAdoption` を 2 通りに直していた。job の id を運ぶ RENDER の形に 1 つにし、POLICY の口と `Noticed` を外した(POLICY のコミットで。J-7908)。DOCS の指摘(CXR3-4、CXR5-3–CXR5-5、AU-S-2、AU-C-3–AU-C-5、CXR5-2 の J-7768 の文)は最後のコミットで直した(J-7909)。
- **ユーザーの決め**(10 章): どの直しもユーザーの決め、段 3 の凍った面、段 4 の契約の wire と意味(凍結の表の行、`policy.proto`、`tier4.binpb`)を変えない。新しい問い: A11(CXR3-1。`fallback` の意味)、A12(AU-C-2。概観の「窓を群へ送る」。A3 と一緒に)、B11(AU-C-1。組み込みの効果が安全網として残ることを J-5125 (6) の例外として受けるか)。
- **門**(11 章): 最後の木の門は緑(`check.sh` 7,787 passed、0 failed、38 ignored、`check-cs.sh` 1,498/1,498、GPU の `--tier full -p koke-gpu -p koke-render -p kokewm-core` は 6,511/6,511 と重い 1/1、`KOKEWM_SHELL_SOAK_SECS=600 --tier full -p kokewm` は 833/833 と重い 21/21(600 秒の soak、2 つの往復、2 つの最初の乗り換え、M6 の subject との行列を含む)。指紋は前、間、後で unchanged。回し直しなし)。
- **CP-M7-R は閉じる**(13 章)。最後の凍結と `main` へのマージはユーザーの番のまま。
- **次**: S12(ユーザーと 1 回の短いセッション。`docs/design/m7-s12-checklist.md`。この記録のコミットを入れる)、ユーザーの A と C の答え、最後の凍結、ユーザーの承認での `main` へのマージ。

## 1. 束の記録

| 束 | 中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CXR1 | F の範囲 `9435ca1b..7671a9eb` の差分の全部(写しの書き手、きれいな終わりの印の消し、helper の一時の失敗、断られた塗り、LoopShare、互換の試験、`tier4.binpb` と README、`tier3-subject.sh`、e2e)。CLAUDE.md のコミット前の見直しの代わり | gpt-6.1-sol、medium、fast、read-only | 237,544 | 0 / 2 / 0 | 0 / 0 / 2 | 2 / 0 / 0 |
| CXR2 | 波の継ぎ目: 段 4 の束の当て方と、効果、simulation、概観、シェーダ、UI の間(`KC/app/policy`、`declared_copy`、`recovery`、`runtime.rs`、`effects`、`fx`、`overview`、`shaders`、`trial`、`ui`、バックエンド) | 同上 | 230,310 | 0 / 3 / 0 | 0 / 0 / 3 | 3 / 0 / 0 |
| CXR3 | 契約: 凍結の表と `PROTO` と凍結の候補と見本に対する実装(koke-policy、app、C# の SDK と訳し手)と、ユーザーの答えと採った振る舞い | 同上 | 271,542 | 0 / 3 / 1 | 0 / 1 / 3 | 3 / 1 / 0 |
| CXR4 | 試験の確かさ(kokewm-core、koke-policy、koke-render、koke-gpu、koke-ir の試験、e2e、C#、門のスクリプト) | 同上 | 220,688 | 0 / 4 / 1 | 0 / 0 / 5 | 5 / 0 / 0 |
| CXR5 | ユーザーの乗り換えと戻し(`install-session.sh`、skel、launcher、host、既定のパッケージ、写し、M6 のファイル、試用、config、S12 のチェックリスト、daily-use) | 同上 | 198,696 | 1 / 2 / 2 | 0 / 0 / 5 | 4 / 1 / 0 |
| 計 | | | 1,158,780 | 1 / 14 / 4 | 0 / 1 / 18 | 17 / 2 / 0 |
| AU-S | 監査(Codex でない): 継ぎ目。写しのない最初のログインからログアウトまでの 1 日、2 つの出力、ホストの落ち、CPU の見張り、ロールバック | — | — | 0 / 0 / 2 | 0 / 0 / 2 | 2 / 0 / 0 |
| AU-C | 監査: 契約と U の答え(凍結の表、`PROTO`、凍った記述子、SDK、出どころ U の行、parity の例外) | — | — | 0 / 1 / 7 | 0 / 1 / 7 | 6 / 2 / 0 |
| AU-T | 監査: 試験の確かさ(誤って通る、誤って落ちる、どの門も回さない) | — | — | 0 / 0 / 15 | 0 / 0 / 15 | 10 / 3 / 2 |

- 仕分けは束ごとの仕分け役が、引かれた行を 7671a9eb の木(`target/wt-cp-m7-r`)で読み直して確かめた(読むだけ)。重さは cp-m6-r-review の 2 章の規則(65 章の J-3536): 試験だけの穴は minor(M7 の前例 CX5-6、CX3-9)、利用者のシェーダの構成だけで届き見た目が一時のものは minor。重複は付録 A の開いた点と持ち込みの R の項に照らした。
- 監査の重複: AU-C-7 = B2(J-6296、J-6313)、AU-C-8 = A1/A2、AU-T-11 = J-7190、AU-T-12 = J-7363 (2)(CXR5-1 の直しで閉じた)、AU-T-13 = J-7661/J-7754(E2E が閉じた)。取り下げ: AU-T-14(C# の段 4 の見本の試験は `KOKE_REGEN=1` でも bin の写しと比べるので空にならない)、AU-T-15(M7 の試験の口はどれも cfg(test) か testkit で、製品の道に届かない)。
- docs/ は持ち主の表で統合の手のもの。仕分けは docs だけの直しを DOCS とした。

## 2. Codex の回し方

- 形(束ごと。台本 `m7-cpr`): `scripts/capped.sh --mem 4G --timeout 5400 -- codex exec --skip-git-repo-check --sandbox read-only --cd target/wt-cp-m7-r -m gpt-6.1-sol -c 'service_tier="fast"' "<求め>" < /dev/null > <束>.md 2> <束>.err; echo "codex exit $?" > <束>.exit`(背景で切り離し、PID を `<束>.pid` に)。Codex は 0.167.2、モデルは gpt-6.1-sol(CP-M7-4、CP-M7-5 と同じ。指揮の選び (d)、J-7907)、reasoning effort は medium(`.err` の頭)、sandbox は read-only。`.err` にはローカルの MCP の口の接続の失敗の行があるが、答えには響いていない。使いの上限には当たっていない。5 つとも 4–5 分で終わった(181 のファイルの F の範囲には短く、黙っていることは弱い証しと仕分け役が書いた)。
- 求め(`<束>.request.txt`)には束の名、対象のパス、特に見てほしい点、範囲(M7 の `c9698c24..7671a9eb`、CXR1 は F の範囲)、設計の文書(m7-plan の頭の記録と 4、6、7、12 章、凍結の表、ADR-021、ADR-022 の段 4 の追記、ADR-027、ADR-032、architecture、daily-use の M7 の節と知っている違い、writing-shaders、judgment-log の出どころ U の決めと 113–115 章と付録 A)、ユーザーの決めの一覧(変えない)、既知の開いた点(重ねて指摘しなくてよい)、重さの言葉、性能の際は指摘しない(J-6105)、「読むだけで何も動かさない、ほかのモデルを起こさない」を入れた。
- 作業木: `target/wt-cp-m7-r`(7671a9eb、clean。仕分けと監査の間は変えず、この統合で消した)。
- 監査は Codex でなく、同じ木を読むだけの監査役 3 人(ビルド、試験、実行なし。ほかのモデルなし)。観点は m7-plan の R の行の 3 つ: 継ぎ目(AU-S)、契約と U の答え(AU-C)、試験の確かさ(AU-T)。

## 3. 束ごとの仕分けの表

表は仕分けの表(`CXR*.triage.md`)を短くしたもの。行の場所は仕分けの時の木(7671a9eb)のもので、直しで動いたものがある。直しと判断の ID は 5 章。

### 3.1 束 CXR1(F の範囲。コミット前の見直しの代わり)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CXR1-1 | major | minor(下げた) | 確か | 既存のテクスチャに積んだ塗りの中身の変わり(params か状態の語)は次のフレームを頼まない。同じ submission の共通の予算に断られる(9 つ以上が一度に変わる)と、積まれたまま何も頼まず、ほかの理由のフレームまで古い絵のまま。G6 からの穴を F の J-7701 の L0 が「頼まない」と留めていた | `KC/app/ui/paint/fills.rs:525-590`、`KR/user_budget.rs:51-55`、`fills/tests.rs:673-677` | POLICY |
| CXR1-2 | major | minor(下げた) | 確か | 予算を越える 10 の塗りのロストの GPU 試験は、描きが 2 つ以上の submission に分かれたことと溜めの数だけを見て、全部のノードが描いたことも積み残しがないことも見ない(J-7701 の後は落ち着きが「待つものなし」を意味しない) | `KC/app/headless/gpu_tests/shader_losses.rs:864-874`、`:1001-1008` | POLICY |

- Codex がこの範囲で穴を見なかったもの(仕分け役が読んで合っていたもの): きれいな終わりの印の消し(既知の J-7711 の外)、写しの書き手の既定の段、helper の一時の失敗の頼み直し、試験の口の製品のビルドへの漏れ、M6 の subject(c9698c24 の丸ごとを `--offline --locked`)、e2e の state の隔て。

### 3.2 束 CXR2(波の継ぎ目)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CXR2-1 | major | minor(下げた) | 確か | ホットリロードで新しい鍵 B が検査を通ると、前のシェーダ A が欲しいパイプラインから外れ、B のパイプラインができるまで効果は A でなく fallback を描く(ADR-032 決定 8、16 と m7-plan 4.9 の「パイプラインの準備がまだなら前の世代」に反する)。試験の偽の検査はどのシェーダにも同じ出力の語を返し、A と B が 1 つのパイプラインの鍵を分けて穴を隠していた | `KC/app/policy/shaders.rs:186-257`、`KC/app/shaders/declared.rs:619-642`、`pipelines.rs:334-357`、`tier4_shaders.rs:49-72` | POLICY |
| CXR2-2 | major | minor(下げた) | 確か | 走っている効果は始めた宣言のシェーダの鍵 A を出すが、欲しいパイプラインは今の宣言からだけ作られる。効果が B に替わる、忘れられる、源が既定の段に替わると、A のパイプラインが落ち、走っている移りが途中で fallback に変わる(B が作られた後でも) | `KC/fx/declared/run.rs:339-346`、`KC/app/policy/shaders.rs:186-257` | POLICY(FX の小さな塊) |
| CXR2-3 | major | minor(下げた) | 確か | 手での渡しの間にホストが送る UI の宣言は G6 の `fills_known` の検べ(知らない鍵や窓の種類の鍵の塗り)を通らず、戻すときにそのまま当たる。ふつうの道なら断られるので、受けるかどうかが渡したかどうかで変わり、塗りは透明に描く | `KC/app/policy.rs:1141-1168`、`declarations.rs:141-149`、`:1400-1403` | POLICY |

### 3.3 束 CXR3(契約とユーザーの答え)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CXR3-1 | major | **major** | 確か(**ユーザーの番**) | シェーダが描けないとき(検べ中、パイプライン待ち、断り、隔離、見張り、フレームの予算越え)、契約と SDK と公開の文書は宣言の `EffectBody.fallback` の効果(なければ即時)を約束するが、実装は同じ効果の IR の見た目をシェーダなしで描き続ける。`fallback` の ID を引くのは CPU の見張りが止めた宣言の始めだけ。試験は「シェーダが描かない」を fallback と読んでいた | `PROTO:2075-2078`、凍結の表 342-344、`CS/Koke.Policy.Sdk/Effects/WindowEffect.cs:55-63`、`EffectShader.cs:5-14`、`docs/writing-shaders.md:125-136`、`KC/app/policy/shaders.rs:228-262`、`KC/fx.rs:574-600`、`tier4_shaders.rs:322-345` | FX(文だけなら CS と DOCS) |
| CXR3-2 | major | minor(下げた) | 確か | CXR2-2 と同じ根: 同じ効果 ID の新しいシェーダ B が Ready になると、始めた世代の A を持つ走っている効果が A のパイプラインを失う(U の「新しいシェーダは次の効果から」、J-3413、J-3456 に反する) | `KC/app/policy/shaders.rs:185-214`、`KC/app/shaders/lookup.rs:49-70` | POLICY |
| CXR3-3 | major | minor(下げた) | 重複(CX18-3、J-7443、J-7459) | glslc の診断と `ShaderRejected.log` の先頭の行がホストのふつうの log に出る | `CS/Koke.Policy.Sdk/Shaders/GlslCompiler.cs:216-226`、`ShaderSet.cs:30-33` | CS |
| CXR3-4 | minor | minor | 確か | writing-shaders 9 章の注「倍率の違う 2 つの出力が描くと溜めは(窓、ノード)に 1 つでフレームごとに描き直し」は、同じ章の表の行(CP-M7-5 の尺度ごとの溜め)と実装に合わない古い文 | `docs/writing-shaders.md:169`、`:180`、`KC/app/ui/paint/fills.rs:349-352` | DOCS |

- Codex は `tier4.binpb` の SHA-256 が記録と合うと読んだ(作り直しのバイトの比べは 9 章)。

### 3.4 束 CXR4(試験の確かさ)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CXR4-1 | major | minor(下げた) | 確か | 「blob にないパイプラインを主のプロセスが作らない」2 つの GPU 試験は、Mesa のディスクの溜めが切れていなければ `Ok` も通し、どの門も溜めを切らない。`FAIL_ON_PIPELINE_COMPILE_REQUIRED` を外しても通る(J-7279 はそれを書いていない) | `KG/pipeline/build/gpu_tests.rs:111-126`、`KR/tests/gpu_tests/user_pipelines.rs:322-343`、`scripts/check-gpu.sh:62-64` | RENDER |
| CXR4-2 | major | minor(下げた) | 確か | 4 つの試験が送りの印でなく 50 ms の時計を待ち、後で作りの口が結果を送る前に走る。worker が遅れると、主張する道を通らずに通る(CX16-5 の遅い結果、忘れた鍵、採る直前のロスト、F の `BeforeAdoption`) | `KR/src/user_pipelines.rs:134-147`、`KR/tests/gpu_tests/user_pipelines.rs:299-416`、`KC/app/headless/gpu_tests/shader_losses.rs:664-670` | RENDER(POLICY の小さな塊) |
| CXR4-3 | major | minor(下げた) | 確か(一部取り下げ) | ホットリロードの e2e の効果は `Opacity` を結ばず、見えるものを何も変えない。試験は CPU の見張りの版とフレームの数だけを読むので、見た目が場面に届かないリロードも通る。「400 ms の採りを確かめていない」の部分は取り下げ(順の assert が 400 ms と 15 s を分ける) | `crates/kokewm/tests/e2e/nested_effects_reload.rs:61-77`、`:178-189` | E2E |
| CXR4-4 | major | minor(下げた) | 確か | koke-ir の C# の出力との bit の突き合わせは長さを見ずに zip する。短いか空の `expect`(概観)か `state`(simulation)の行は何も比べず、回の数(14、28)だけで通る | `crates/koke-ir/tests/overview_sdk.rs:114-262`、`simulation_sdk.rs:206-234` | RENDER |
| CXR4-5 | minor | minor | 確か | C# の `TheWaitForAnotherCompilationCountsAgainstTheCall` は遅い偽の glslc が 300 ms の後に順番を持つと決めてかかり、500 ms の壁時計で終わる(負荷で誤って落ちる)。作業者 CS2 は読み直して「誤って通る」も起きると正した(J-7799) | `CS/Koke.Policy.Tests/Shaders/GlslCompilerTests.cs:263-276` | CS |

- Codex の門の要約(check.sh は GPU の試験、セッションの e2e、C# を回さない。check-cs.sh は C# と名指したホストの ignored の試験。check-gpu.sh は選んだ包みの GPU 試験と e2e、full の段は名指した ignored の試験も)と、e2e の sandbox がユーザーのセッションから離れていることは、仕分け役がスクリプトで確かめて合っていた。

### 3.5 束 CXR5(乗り換えと戻し)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CXR5-1 | critical | minor(下げた) | 確か | M7 は利用者のシェーダの隔離と証明の行(`user-<64 hex>`)を m3 と共有の `trial/` の記録に書く。m3 はその行を壊れとして捨て、次の書き直しで消すので、ロールバックの往復の後、デバイスロストで隔離したシェーダを同じ M7 のビルドがまた試す。既定のパッケージでは届かず、ロストは ADR-021 で戻るので下げた | M7 `KC/app/trial/records.rs:36-50`、`trial.rs:496-512`。m3(c9698c24)の `trial/records.rs:29-38`、`trial.rs:368-422` | POLICY |
| CXR5-2 | major | minor(下げた) | 重複(CX18-3、J-7443、J-7768) | glslc の診断がホストのふつうの log に出る。J-7768 の CX18-3 の括弧の文はコードと逆を言う(文書の直しは DOCS) | `GlslCompiler.cs:228`、`Generations.cs:95`、`ShaderSet.cs:31-33` | CS(文は DOCS) |
| CXR5-3 | major | minor(下げた) | 確か | S12 の 5(窓を開いたまま止めて起動しても隔離されない)は、2 で zap を見せた後に回るので zap はもう証明済みで印を書かず、製品の `effects_end_in_order()` が壊れていても通る。自動の試験も製品の終わりの道を通らない | `docs/design/m7-s12-checklist.md:26,29`、`KC/app/trial.rs:467-475`、`:536-560`、`KC/app/runtime.rs:1458-1460` | DOCS(任意の E2E の塊) |
| CXR5-4 | minor | minor | 確か | S12 の 4 は「どこかの `;`」を消して壊すと言うが、片付けは足した行を消すだけなので、元の行の `;` を消すと源は壊れたまま | `docs/design/m7-s12-checklist.md:28` | DOCS |
| CXR5-5 | minor | minor | 確か | S12 の報告は WARN と ERROR の行だけを求めるが、ホストのコンパイルの失敗は段のない stderr の行(「does not compile」と診断)で、4 の証しが落ちる | `docs/design/m7-s12-checklist.md:47`、`CS/Koke.Policy.Host/GenerationFeed.cs:151-153` | DOCS |

- 仕分け役の気づき: B5 の m3 の zap の隔離は m3 の zap がまだ証明されていないときだけ起きるので、S12 の 6 はふつう通る。既定のパッケージでは新しいプロセス、helper、worker は起きない。

## 4. 監査

### 4.1 AU-S(継ぎ目: M7 で全部を合わせたユーザーの 1 日)

| ID | 重さ | 判定 | ユーザーの決め | 持ち主 | 要約 | 行き先 |
|---|---|---|---|---|---|---|
| AU-S-1 | minor | 確か(CXR5-1 と同じ根) | いいえ | POLICY | 利用者のシェーダの試用の記録を m3 と同じ `trial/proven`、`trial/quarantined` に書く。m3 は壊れと WARN し、書き直しで消す。往復の後、隔離したシェーダがまた試され、証明済みも試しに戻る | `trial/users-proven`、`trial/users-quarantined` に分けた(J-7856) |
| AU-S-2 | minor | 確か | 証明の規則を広げるのはユーザー(B5) | DOCS | きれいな終わりでも、その版で初めて見せた重い道の試用で 10 秒の証明の前のものは印が残り、次の起動が隔離する。版は install ごとに変わるので、新しい版の最初のセッションで「Alt+Tab をして 10 秒以内にログアウト」すると switcher が隔離される。daily-use にも S12 の 5 にもなかった | daily-use と S12 のチェックリストに書いた(J-7909) |

- なぞって誤りのなかった筋(読みの記録): 写しのない最初のログイン(約 1 秒の即時)、最初の束が効果、揺れ、概観を一緒に替える、ホストの見放し、渡しと戻し、起動し直し、CPU の見張りからの戻り(名なしの `kokectl effects reset` と設定の読み直し。3 つの種類とも)、VT の切り替え、suspend と resume(resume はロストと扱わない)、m3 は `declared/` を読まない、C# のコンパイルの溜めは SDK の版で鍵を分けるので m3 のホストは M7 が作ったポリシーを読まない。

### 4.2 AU-C(契約と U の答え)

| ID | 重さ | 判定 | ユーザーの決め | 持ち主 | 要約 | 行き先 |
|---|---|---|---|---|---|---|
| AU-C-1 | **major** | 確か | **はい** | DOCS(断れば FX) | 製品はまだ Rust の組み込みの効果に落ちる: CPU の見張りが止めた既定の効果は組み込みで走り(J-6391)、`Retired` の下で代わる既定の効果のない移りは組み込みのまま(`stand_in.rs` の「none」の行)、J-6313(B2)。U の J-5125 (6)(組み込みは関門の後に製品の道を離れ、試験の参照だけ)、J-3451、J-5683 の「道を 1 つ」に反し、A の一覧にも B の一覧にもなかった。振る舞いそのものは M6 と同じで安全 | 問い B11(10 章)。勧め: 安全網の例外として受け、U の行に記録し、m7-plan 12.6 と 4.2 に注 |
| AU-C-2 | minor | 確か | はい | DOCS | U の J-3454 と ADR-032 決定 15 は概観の固定の操作に「窓を群へ送る」を挙げるが、段 4 の面(`OverviewAction` 1–8)にない。J-5400 と J-7680(どちらも A)がユーザーに聞かずに段 5 へ送った。M6 の expo にもないので後退ではない | 問い A12(A3 と一緒に、最後の凍結の前)。勧め: 入れずに段 5 で |
| AU-C-3 | minor | 確か | いいえ | DOCS | writing-shaders 9 章の「再起動」は、写した UI の塗りが写しのシェーダの Ready の後に描くと言うが、シェーダの塗りを持つ UI の段はどの写しにもない(M6 の UI の写しはその前の段を保ち J-7536、段 4 の写しのファイルに UI の部分がない J-7416) | 文を今の振る舞いに直した(J-7909) |
| AU-C-4 | minor | 確か | いいえ | DOCS | 凍結の表の proto の塊の一部が `PROTO` と `tier4.binpb` に合わない: 1.2 の `EffectBinding` は `UiBinding binding = 2` のまま(実は source 2、component 3、stages 4)、1.4 の `DeclareOverview` に revision 5(ユーザーの J-6722)がない、1020 行の「E1 で決める」は 7.3 で閉じた、ADR-022 の T6/T9 は 6.2 の e2e を「作る」と言う(J-7772 で作った) | 塊と文を実に合わせた(行の意味は変えない。J-7909) |
| AU-C-5 | minor | 確か | いいえ | DOCS | daily-use の「M7 の版に移るとき」に、parity の門が記録した見える違い(J-6256、J-6277: 効果の途中の大きさ変えで squeeze の行き先が動かず固定の場所から作った縁が動く、zap の 2 px の線が太る)と、「壊れた写し」の場合(J-5683 が利用者の文書の既知の違いに割った)がない | daily-use に 2 行(J-7909) |
| AU-C-6 | minor | 確か | いいえ | CS | SDK の効果の `Config.Number`/`Bool` の道の上限が 255 バイト。凍結の 1.7 と koke-policy と SDK のほかの道は 256 | 256 に(J-7803) |
| AU-C-7 | minor | 重複(B2) | — | CS | `PolicyBuilder.WithoutDefaultPackage` の doc が、写しの既定の段が残り外したポリシーもそれで動くことを言わない | B2 の答えと一緒に |
| AU-C-8 | minor | 重複(A1/A2) | — | DOCS | writing-shaders 2 章と 5 章は A1、A2 に頼る振る舞いを決まったものとして書く | A1、A2 の答えの後に |

- AU-C の読み: `tier4.binpb` は段 3 の 182 の型を変えずに全部持ち、52 を足す。README の SHA と大きさはファイルと合う。`tier3.binpb` は c9698c24 から変わっていない。段 3 のメッセージに足した段 4 のフィールドと列挙の値は凍結の 1.1 と 1.6 に合う。新しい型はどれも凍結の表に塊を持つ(古い 2 つは AU-C-4)。U の答えの行(61、67.1、71.1、75、89、89.1、91.1、96.1、101.1、108.1)は judgment-log にあり、採った振る舞いはそれと合う(AU-C-1 と AU-C-2 のほか)。parity の例外は daily-use の一覧とコードで合う(AU-C-5 のほか。O4 の小さな類は B6 として既知)。

### 4.3 AU-T(試験の確かさ)

| ID | 重さ | 判定 | 持ち主 | 要約 | 行き先 |
|---|---|---|---|---|---|
| AU-T-1 | minor | 確か | POLICY | 既定の段の 2 つの GPU 試験が、debug で helper のコンパイルと並んで、ループの各回の壁時計 868 µs を求める(1 回の preemption で誤って落ちる) | スレッドの CPU < 868 µs と壁 < 50 ms(J-7858) |
| AU-T-2 | minor | 確か | E2E | `nested_hot_reload_effects` は launcher の保存の作りが約 12 秒を越えると誤って落ちる(最初の開きが 15 秒) | 最初の開きを 117 秒に、越えれば load-bound と名指して落ちる(J-7885) |
| AU-T-3 | minor | 確か | POLICY | ten losses の `BeforeAdoption` の点は 50 ms の sleep 頼みで、負荷の下では点に来ずに通る | 送りの印を待つ(RENDER の CXR4-2 と同じ直し。継ぎ目で 1 つに: J-7908) |
| AU-T-4 | minor | 確か | E2E | 「kokewm-pipeline のスレッドがない」の検べに、どの e2e にも正の対照がない | スレッドの名の 15 バイトの頭で 2 つあることを見る(J-7888) |
| AU-T-5 | minor | 確か | E2E | `KOKE_REGEN=1` が環境に残ると Wobbly の golden の試験は書いて比べずに返す。門は `KOKE_REGEN` と `KOKE_UI_BLESS` を外さない | `check.sh` と `check-gpu.sh` が外す(J-7889) |
| AU-T-6 | minor | 確か | POLICY | 止めた検査の L2 は試験のプロセスの止まった子を全部数え、並ぶ試験の子でも満たされる | 検査の子の印で数える(J-7860) |
| AU-T-7 | minor | 確か | POLICY | 合わせた主のループの煙の試験が、本物の時計で止まりの前後の間を 200–250 ms の 50 ms の窓で求める | 止まりが走ったことだけ(≥ 200 ms)を見る(J-7861) |
| AU-T-8 | minor | 確か | E2E | 本物の M6 が書いた state のディレクトリで M7 を始める e2e がない(ユーザーの本当の最初の乗り換え) | `nested_m6_m7_first_move`(J-7890)、確かめ手が利用者のポリシーの版も(J-7897) |
| AU-T-9 | minor | 確か | FX | E4、O1、O2/O3 の JOIN、O4、S3 の release の測りに、どの門も回す短い回がない | 7 つの短い回(J-7827–J-7833、確かめ手の直し J-7835–J-7838) |
| AU-T-10 | minor | 確か | E2E | `check_spirv.rs` が CPU の重い敵意の入力に壁時計の上限を置く | 子は自分の上限で殺されないことだけ、親の検べ直しはスレッドの CPU で 100 ms(J-7892) |
| AU-T-11 | minor | 重複(J-7190) | E2E | `check-gpu.sh` が `MESA_SHADER_CACHE_DIR` を置かず、e2e の外の GPU 試験がユーザーの `~/.cache` の Mesa の溜めを使う | 記録のまま(12 章の勧め) |
| AU-T-12 | minor | 重複(J-7363 (2)) | POLICY | M6 が M7 の `user-` の試用の行を捨てる | CXR5-1 の直しで閉じた |
| AU-T-13 | minor | 重複(J-7661/J-7754) | E2E | 往復の M6 は M7 の C# のホストを段 3 に抑えて使う | E2E が m3 の launcher の e2e を足して閉じた |
| AU-T-14 | minor | 取り下げ | CS | C# の段 4 の見本の試験が `KOKE_REGEN=1` で空になる | 取り下げ(bin の写しと比べる) |
| AU-T-15 | minor | 取り下げ | POLICY | 試験の口が製品の道に届く | 取り下げ(どれも cfg(test) か testkit) |

- AU-T の読み: 製品の誤りはない。知っている揺れ: J-5144 は再現せず(10/10 を 2 回)、J-6365 は B1 の後は緑、J-6478(`loop_audit`)はまだ開いている(この回でも 1 回落ちた。11 章)。

## 5. 指摘ごとの直しと記録

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CXR1-1 | 既存のテクスチャに積んだ中身の変わりも、パイプラインが ready なら次のフレームを頼む(`UiFills::queue` の Ok の枝の 1 行)。J-7701 の数えはそのまま。9 つが一度に変わり予算 8 の L0。J-7701 の L0 の期待を「頼む」に | J-7851 |
| CXR1-2 | 試験だけの `UiFills::pending_count`(`UiPaint::pending_fills`、`Runtime::pending_ui_fills`)。10 の塗りのロストの試験は落ち着きごとに積み残し 0 と、ロストの後の 10 のノードの params の変わりが 2 つ以上の submission で描かれ積み残しがないことを見る | J-7852 |
| CXR2-1 | 効果ごとの候補の列(`State::shader_candidates`): 自分のシェーダ、自分のパイプラインができるまでは前に名指したもの。どれも欲しく、作られた最初のものが描く。試験の偽の検査は出力のハッシュを選べる | J-7853 |
| CXR2-2、CXR3-2 | FX の問い `Fx::running_shader_keys()`(窓ごとの移り、crossfade、slide の最新の段と、閉じる ghost)。ループごとに `policy.running` に入れて、そのパイプラインを欲しいままに。終わった接続の鍵は走っている効果だけが CPU の側の検べた語で描け(`DeclaredShaders::ready(key, started)`)、そのパイプラインの断りは落とす。リロード、忘れる束、見放しの L2 | J-7854、J-7865–J-7872(確かめ手)、J-7868 の試験(統合) |
| CXR2-3 | `Decision::Held` の枝も `hold` の前に `fills_known` を回す(断った数だけを debug に) | J-7855 |
| CXR3-1 | **直していない(ユーザーの番、問い A11)**。勧め: (a) 始めにシェーダが今描けなければ `fallback`(なければ即時)を選ぶ、と (b) フレームの予算越えと効果の途中の隔離は「その効果をシェーダなしで描く」と文を直す。どちらの文の変えも凍結の候補の `EffectBody.fallback` の意味を変える | J-7788、J-7911 |
| CXR3-3、CXR5-2 | 重複。CX18-3 は J-7768 で今のまま(B の項、ユーザーが覆せる)。J-7459 を閉じた。J-7768 の括弧の文(書き手の診断はふつうの log に出ない)はコードと逆なので「出る(今のまま)」に正した | J-7909 |
| CXR3-4 | writing-shaders 9 章の古い注を、溜めは(窓、ノード、尺度)ごとに 1 つで尺度の違いだけでは描き直さない、に | J-7909 |
| CXR4-1 | 2 つの試験はデバイスの前に `GpuTestEnv::without_driver_disk_cache`(nextest の 1 試験 1 プロセスで `MESA_SHADER_CACHE_DISABLE=true`。`unsafe` は FFI の `pipeline` のモジュールの内)、`CompileRequired`/`NotInBlob` だけを通す。J-7279 に日付の注 | J-7812–J-7814、J-7822 |
| CXR4-2 | 試験だけの `UserPipelines::set_after_send`(送れた job の id)。3 つの koke-render の試験と F の `BeforeAdoption` は送りを待つ | J-7815–J-7817、J-7908 |
| CXR4-3 | 試験の C# が `Opacity = alpha.Current` を結び、ホストの画面で最初の窓が開きの途中で透け、保存した 4.4 秒の版の次の窓が途中で透け終わりで不透明なことを見る | J-7883、J-7884 |
| CXR4-4 | koke-ir の読み手と解き手が長さを確かめ、`expect`(`state`)のない `run` を断る。L0 12 | J-7818、J-7819 |
| CXR4-5 | 偽の glslc は始まりと放しの印、速い方の走った印。LimitHit と印のないことを見て、壁時計は 5 秒の内 | J-7799–J-7802、J-7807 |
| CXR5-1、AU-S-1 | 利用者のシェーダの記録を `trial/users-proven`、`trial/users-quarantined` に(`records::Shelf`、`Shelved`)。組み込みは共有のファイルのまま、変わるファイルだけを書き(利用者のを先に)、起動で前の M7 の版が共有のファイルに残した `user-` の行を鍵の下で移す。印は元の場所。m3 は新しいファイルを 1 度 WARN して残す | J-7856、J-7867 |
| CXR5-3、CXR5-4、CXR5-5 | S12 のチェックリスト: 止めて起動する確かめを、窓を閉じる前の最初の M7 のログインに移し(zap の行が `untried` のまま。もう `proven` なら確かめられないと伝える)、壊すのは足した行の末の `;` だけ、報告に「does not compile」の行と後の診断(自分の源が入りうるので見てから)を。CXR5-3 の任意の e2e の塊は足していない(B5 の終わりの道は FIXES-v の GPU の L2 が受け持つ。J-7707) | J-7909 |
| AU-S-2 | daily-use の終わり方の項と S12 の終わりに「新しい版で初めて見せた重い効果の 10 秒の内に終えると次の起動が隔離する。少なくとも 10 秒待ってから」 | J-7909 |
| AU-C-1 | **直していない(ユーザーの番、問い B11)** | J-7792、J-7911 |
| AU-C-2 | **直していない(ユーザーの番、問い A12)** | J-7792、J-7911 |
| AU-C-3 | writing-shaders 9 章の再起動の文を、シェーダの塗りを持つ飾りは写さず、再起動の後はホストが宣言するまで前の飾りが出る、に | J-7909 |
| AU-C-4 | 凍結の表 1.2 の `EffectBinding` と 1.4 の `DeclareOverview` の塊を `PROTO` に合わせ、1020 行に閉じた注、ADR-022 の T6/T9 の e2e の文を今に。行の意味は変えない | J-7909 |
| AU-C-5 | daily-use に J-6256/J-6277 の違いと壊れた写しの 2 行(J-6256 は A3 の答えで消えうる) | J-7909 |
| AU-C-6 | SDK の `Config.MaxPath` を 256(UTF-8)に | J-7803、J-7810 |
| AU-T-1 | スレッドの CPU < 868 µs と壁 < 50 ms(`Longest`) | J-7858 |
| AU-T-2 | 最初の開きを 117 秒に。越えれば load-bound と名指して落ちる。確かめ手が 40 秒の遅い保存で通り、17 秒の開きで名指して落ちることを見た | J-7885–J-7887、J-7895 |
| AU-T-3 | 送りを待つ(継ぎ目で RENDER の口に 1 つに) | J-7859、J-7908 |
| AU-T-4 | 15 バイトの頭のスレッドがちょうど 2 つ | J-7888 |
| AU-T-5 | `check.sh` と `check-gpu.sh` が `KOKE_REGEN`、`KOKE_UI_BLESS` を外す。`the_gates_run_no_golden_writer` | J-7889 |
| AU-T-6 | 検査の子は命令の行の印で数える | J-7860 |
| AU-T-7 | 止まりが走ったこと(≥ 200 ms)だけ。上限は ignored の release の測りに | J-7861 |
| AU-T-8 | `nested_m6_m7_first_move`(本物の M6 → ホストなしの M7 → 既定のホストの M7)と確かめ手の `nested_m6_m7_first_move_with_the_users_policy` | J-7890–J-7891、J-7896、J-7897 |
| AU-T-9 | 7 つの短い回(`Plan::SHORT` と `Plan::MEASURED`)、確かめ手の 4 つの直し | J-7827–J-7841 |
| AU-T-10 | 子は殺されないこと、親はスレッドの CPU で 100 ms。製品の 2 秒の期限を見なくなったこと(J-7898)は記録 | J-7892、J-7898 |
| 重複と取り下げ | AU-C-7 は B2、AU-C-8 は A1/A2、AU-T-11 は J-7190(記録)、AU-T-12 は CXR5-1 で閉じ、AU-T-13 は J-7661 の e2e で閉じた。取り下げの AU-T-14、AU-T-15、CXR4-3 の一部 | — |

## 6. 持ち込みの R の項(付録 A の「F の 2 段目の開いた点」の (2)、「F の 1 段目の開いた点」の (2))

| 点 | どうしたか | 判断 |
|---|---|---|
| J-7744(段 4 より前のホストの束が宣言の写しの今の段になる) | 閉じた。写しに止め(`DeclaredCopy::hold`)を足し、迎えのたびに `State::declared_copy_welcomed` が決める。段 4 より前のホストが話す間は、その束も、UI の変化も、戻しも、写しの書きを頼むシェーダの知らせも写しを変えない。写しは最後の段 4 のホストの書いたままで、空の state では何も書かない(`declared/` は前どおり作る)。M6 の `ui/last-good.bin` の道は変えない。L2 `tier4_copy_earlier_host.rs` 2 本、e2e の J-7744 の留め 3 つを裏返した(確かめ手が e2e を変異で回して 3 つとも落ちることを見た)。凍結の表 6.2 の注を今に | J-7842、J-7843、J-7844、J-7845、J-7866 |
| J-7617/J-7638(C16 の 100 回を製品の公開の道で回す L2) | 今の形で足りると記録してコードは変えない(作り直しは描き手と種の文脈を替えるだけで UI の版に触れず、L2 は製品の `published_over` で描きの道に入り、ロストをまたぐ公開の道は `UiDeclare` の GPU 試験 `ten_losses_with_users_shaders_drawing` が受け持つ) | J-7846 |
| J-7661/J-7754(利用者自身のポリシーの源をロールバックに運ぶ e2e) | 閉じた。m3 の C# は c9698c24 からオフラインで作れた(17 の包みはどれもローカルの NuGet の溜めにある)。`scripts/tier3-subject.sh` が m3 の launcher と既定のホストも `target/e2e-tier3-subject/cs` に作り、`KOKEWM_E2E_TIER3_CS` で e2e に渡す。`nested_m7_m6_m7_round_trip_with_the_users_policy`(full の重い ignored): 利用者の M6 の skel のポリシーを M7、m3 の kokewm と launcher、M7 で、同じ state と溜めで回す。製品の誤りはなし | J-7873–J-7882 |
| J-7615 の (b)(golden の作り直しの方針) | 閉じた。golden の format 1 の写しと段 4 の見本の `KOKE_REGEN=1` の規則をそれぞれの試験の doc に。確かめ手が、段 4 の回が書き直すほかのファイル(koke-ir の golden、`Effects/Golden/`、`SdkApi/records-<版>.txt`)を足した | J-7794–J-7798、J-7809 |
| m7-plan 4.9 の文(B7) | 書き直した: 注を本文にし、simulation は体が変われば休み、源の切り替えでは休むまで続く、効果と概観は始めた世代のまま、シェーダはパイプラインの準備まで前の世代(CXR2-1、CXR2-2 の直しで実装が文に合った) | J-7905 |
| J-7711(B5 の縁: 終わりと競る提示) | 記録だけ。印を消すのは要求の止まりで終わりの GPU の待ちが成功したときだけで、hang、ロスト、落ち、SIGKILL は全部の印を残す。さらに狭めるのは B5 の読みを変えるのでユーザーの番 | J-7847 |
| J-7562 の m3 の注(m3 は古い zap の振る舞いのまま) | 記録だけ。m3 は変えない。両向きのロールバックでの効き目を書き、M7 の側の隔離は `kokectl effects reset` で外れる | J-7848 |
| 凍結の候補の作り直しとバイトの比べ(J-7685) | 9 章。バイトまで同じ。J-7685 の穴(候補の後の `PROTO` の変更を試験が捕まえない)は、R の時点で変更がないことで閉じた | J-7906 |
| 凍結の表 6.2 の実の試験の名の最後の確かめ | 6.2 の名は今の木と合う(J-7744 の留めを裏返した注を足した) | J-7909 |

## 7. 3 つの観点

- **継ぎ目**(監査 AU-S、束 CXR2、CXR5、確かめ手、統合): m3 と共有の試用の記録(AU-S-1 = CXR5-1、直した)、きれいな終わりと 10 秒の証明の縁(AU-S-2、文書)、ホットリロードとシェーダの世代(CXR2-1、CXR2-2、CXR3-2、直した)、渡しの間の UI の検べ(CXR2-3、直した)、塗りの中身の変わりと予算(CXR1-1、直した)。統合の継ぎ目: RENDER と POLICY が koke-render の worker の同じ点に 2 つの試験の口を足した(J-7908)。ほかの継ぎ目(写しの書き手と段 3 のホスト、効果と simulation と概観の源の切り替え、ロスト、CPU の見張りの戻り、VT、suspend)は監査がなぞって誤りなし。
- **契約と U の答え**(監査 AU-C、束 CXR3): `fallback` の意味と実装の違い(CXR3-1、ユーザーの番 A11)、組み込みの安全網と U の J-5125 (6)(AU-C-1、ユーザーの番 B11)、「窓を群へ送る」(AU-C-2、ユーザーの番 A12)、SDK の 1 バイト(AU-C-6、直した)、文書の食い違い(AU-C-3、AU-C-4、AU-C-5、CXR3-4、直した)、CX18-3 の記録の食い違い(J-7768 の文、直した)。凍結の候補はバイトまで作り直せ(9 章)、段 3 の記述子は変わらず、U の答えの行は judgment-log にある。parity の例外は一覧とコードで合う(足した 2 行のほか)。
- **試験の確かさ**(監査 AU-T、束 CXR4、確かめ手): 誤って通る試験(CXR1-2、CXR4-1–CXR4-4、AU-T-3–AU-T-6、AU-T-8、AU-T-9)と誤って落ちる試験(CXR4-5、AU-T-1、AU-T-2、AU-T-7、AU-T-10)を全部直した。確かめ手が直しの穴を変異で見つけた(FX の 4 つ、E2E の ERROR の行、POLICY の終わった接続の鍵の断り)。揺れ: 11 章。

## 8. 確かめ手が見つけたもの

- **CS**(CS-v、J-7807–J-7811): 4 つの SDK の変異(255、257、UTF-16 の長さ、呼びの待ちの時限なし)でどれも新しい試験が落ちる。`KOKE_REGEN=1` の全部の C# の試験の回は木をバイトで変えない(決定的)。段 4 の作り直しの方針が書き直すものの一覧を足した(J-7809。J-7796 の JSON の一覧も同じく足りなかった)。
- **RENDER**(RENDER-v、J-7822–J-7826): / の空きが 40 GB の下で作りを止めたので読みだけ。作業者の赤(旗を外した木、id の照らしを外した木、元の読み手)を変異の証しと読んだ。J-7814 の「製品の木では緑」を正した(J-7822)。新しい GPU 試験の最初の緑は統合の門(11 章)。
- **FX**(FX-v、J-7834–J-7841): 7 つの短い回は 1 行の変異でどれも落ちる。誤って通る 4 つの道を試験を先に直した: E4 は組み込みが代わっても通った(`Fx::declared_runs`、cfg(test))、Alt+Tab の既定のパッケージの回は Rust の switcher でも通った、回ごとに入力が戻ることを見ていなかった、JOIN と O4 の短い回は開きの相だけを描いていた(`warm` を 200 に。J-7830 の主張を正した)。GPU の門の指紋の違い 1 つ(`-listen @/tmp/.X11-unix/X90`)は同時に回った別の作業者の入れ子の e2e の表示 :90 で、ユーザーの :0 は変わっていない。
- **POLICY**(POLICY-v、J-7865–J-7872): 新しいか裏返したどの試験も 1 行の変異で落ちる(CPU の L0/L1/L2、2 つの GPU 試験、3 つの e2e の留め)。J-7744 の止めは、段 4 のホストの待つ書きの 1 秒の内の段 3 の束、4 → 3 → 見放し → 4、移しの途中で切れた記録でも正しい(一時の試験で確かめ、patch には入れていない)。試験の穴 1 つ: 終わった接続だけが宣言した鍵のパイプラインの断り(`refuse_pipeline` の新しい枝)は、変異で壊してもどの試験も落ちなかった(J-7868)。統合で単体の試験を先に足した(J-7910)。
- **E2E**(E2E-v、J-7895–J-7903): 6 つの直しはどれも 1 行の変異で落ちる。J-7661 の往復は、M7 の kokewm と m3 の launcher の組でも落ちる。`nested_m6_m7_first_move` の「ほかに何も警告しない」が ERROR の行を見ていなかった(J-7896、直した)。ユーザーの本当の S12 の乗り換え(m3 と m3 の launcher が skel のポリシーを証明し、その上で M7 と M7 の launcher)を e2e にした(J-7897。製品の誤りなし)。AU-T-10 の直しは製品の 2 秒の期限を見なくなった(J-7898。記録、勧めは子とその道具の CPU の上限)。どの段にも入らない前からの ignored の e2e が 6 つある(J-7900。記録)。

## 9. 凍結の候補 `tier4.binpb` の作り直し(J-7685)

- 2026-11-16、主のチェックアウトで、README の作り方 `protoc --include_imports --proto_path=proto --descriptor_set_out=target/m7/cpr/tier4-regen.binpb kokewm/policy/v1/policy.proto` を `scripts/capped.sh --mem 4G --timeout 300` の下で回した(`protoc` 36.1、終了 0)。
- 結果: **バイトまで同じ**(`cmp` が一致、45,573 バイト、SHA-256 `266dc366e8daa91c4047a325db51b9700ff65e51b0158a066b1ff96d412e1c05`)。この回のどの鎖も `proto/` を変えていない(最後の木の `PROTO` は 7671a9eb と同じ)。コミットした `frozen/tier4.binpb` は変えていない。
- J-7685(候補の後に段 4 の新しいメッセージにフィールドが足されても、作り直さなければどの試験も落ちない)は、R の時点で変更がないことを見て閉じた。最後の凍結は A の答えの後に同じ作り方で作り直して比べる(答えが面を変えれば作り直したものを入れる)。ここではしていない。

## 10. ユーザーの決め

- どの直しもユーザーの決め(C# が宣言し Rust が評価、毎フレームの往復なし、組み込みは C# の既定のパッケージ、最後に良かった写しと Rust の非常の道、設定の値は記号で Rust が解く、デコレーションだけ、利用者のシェーダは検査の後ろ)を変えない。段 3 の凍った面と段 4 の契約の wire と意味(凍結の表の行、`policy.proto`、`tier4.binpb`)も変えない(AU-C-4 の直しは文書の塊を `PROTO` に合わせただけで、行の意味は同じ)。vendored の Smithay は触っていない。ダウンロードもない(m3 の C# はローカルの NuGet の溜めだけで作った)。
- **待っているユーザーの答え**:
  1. **A1–A10**(F の scout-plan 5 章、凍結の表 7 章、ADR-022 の T9): A1 断った鍵の数え(勧め (b))、A2 ホットリロードの 64 の版の壁、A3 面を足す束(勧め: 段 5 へ)、A4 Reach の上限、A5 見本 1 の規則、A6 文言の束、A7 `STALE`、A8 `UiDeclare` の 3 の予約、A9 `OverviewBody` の 6、A10 ホストの下限(勧め: 出荷の [2, 4])。答えが面か文を変えれば `PROTO` と文書を直して候補を作り直す。
  2. **A11(新、CXR3-1)**: シェーダが描けないときの `EffectBody.fallback` の意味。勧め: (a) 始めにシェーダが今描けなければ `fallback`(なければ即時)を選ぶ、と (b) フレームの予算越えと効果の途中の隔離は「その効果をシェーダなしで描く」と文を直す。最後の凍結の前に。
  3. **A12(新、AU-C-2)**: U の J-3454 の概観の「窓を群へ送る」は段 4 にない。勧め: 入れずに段 5 で(A3 と一緒に答える)。答えは U の行に、J-3454 と ADR-032 決定 15 に注。
  4. **B11(新、AU-C-1)**: CPU の見張りが止めた既定の効果と、代わる既定の効果のない移りが Rust の組み込みで動くことを、U の J-5125 (6) の例外(安全網)として受けるか。勧め: 受ける(m7-plan 12.6 と 4.2 に注)。断れば FX が即時に替える小さな変更と daily-use の直し。U の答えを変えるので勧めでは決めていない。
  5. **C1**: GPLv3 §7 の例外(SDK、Wire、`.proto`、Defaults、skel、ABI の GLSL の頭、シェーダの見本)。マージの前に。候補のバイトも振る舞いも変えない。 (2026-12-10)MIT にした: ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547。 (2026-12-12)C1 の答えは MIT で、§7 の例外ではなかった。§7 の追加の許可は別の問い(judgment-log J-12553)で、ユーザーが 2026-12-10 に付けると答え、`LICENSES/kokeWM-policy-exception.txt` に書いた(ADR-001 の 2026-12-10 の追記の 5、judgment-log 151 章の CP3 の段 UL)。
  6. **C2**(マージの問い): J-5366(ADR の状態)、Smithay の patch 9–13 と I3-01(ADR-002 決定 4)、J-5187 (b)、12 の 12 と 12 の 14、`main` が 6ab8dbd のままで m3 の履歴も一緒にマージされること。CLAUDE.md のコミット前のコードの見直しは、この回の Codex(CXR1)が F の範囲で代わった(J-7706、J-7907)。
  7. **覆せる B の項**(勧めで決めたもの。黙っていれば保つ): B1、B4、B5(J-7562 の広げ)、AU-3、AU-10、CX18-3(J-7459 も)、B7(4.9 の文はこの回で書き直した)、B9、B10(J-7768)、この回の指揮の選び (a)–(d)(J-7904–J-7907)、J-7711 の縁、J-7856 の記録の分け方(別のファイル。J-7805 の形)。
- 最後の凍結(A の答えの後に `tier4.binpb` を作り直してバイトを比べる)と `main` へのマージ(ユーザーの承認)はユーザーの番のまま。

## 11. 門

- 作業者と確かめ手の門は judgment-log 116.3–116.15 の各節。RENDER の新しい GPU 試験は作業木では / の空きのため回らず、統合の門で初めて回った。
- 統合の門(主のチェックアウト、`target/m7/cpr/integ/logs/`。どの回も待ちの道具が 0 を返してから、build lock と `capped.sh --mem 16G` の下。GPU の回は `target/locks/no-gpu` がないことを見て、`MESA_SHADER_CACHE_DIR` を `target/m7/cpr/integ/mesa-cache` に):

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| CS の後 | 3ff5c5ce | `scripts/check.sh` 7,754 passed、0 failed、38 ignored(fmt、clippy 3 回、check-deps、check-forbidden、check-spdx、shellcheck も)。`scripts/check-cs.sh` C# 1,498/1,498 と名指したホストの試験 | `c1-check.log`、`c1-checkcs.log` |
| RENDER の後 | c2825c01 | `scripts/check.sh` 7,766 passed、0 failed、38 ignored(同上。koke-ir の 12 の L0 を含む) | `c2-check.log` |
| FX の後 | 3876718a | `scripts/check.sh` 7,773 passed、0 failed、38 ignored(同上。7 つの短い回を含む) | `c3-check.log` |
| POLICY の後 | 42097a82(継ぎ目の結びを含む) | `scripts/check.sh` 7,785 passed、0 failed、38 ignored(同上) | `c4-check.log` |
| 統合の赤 | E2E の patch の上に J-7868 の試験、条件を前の `in_copy` だけに戻した木 | `a_pipeline_refusal_of_an_ended_connections_key_is_told_to_no_host` が赤(3 つ目の assert: 断りの後も走っている効果がそのシェーダを描く) | `j7868-red.log`(写しは `target/m7/cpr/red/INTEG/J-7868/`) |
| 統合の緑 | 戻した木 | `app::shaders::declared::tests` 31/31 | `j7868-green.log` |
| 最後の木 | E2E の patch、J-7868 の試験、文書 | `scripts/check.sh` 7,787 passed、0 failed、38 ignored(同上)。`scripts/check-cs.sh` 1,498/1,498。指紋。`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` 6,511/6,511(47 skipped)と重い 1/1。指紋は同じ。`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm --no-fail-fast` 833/833(31 skipped)と重い 21/21(`headless_shell_soak` 608 秒、`nested_m7_m6_m7_round_trip` と `_with_the_users_policy`、`nested_m6_m7_first_move` と `_with_the_users_policy`、`nested_tier4_host_on_tier3_compositor` ほか)。指紋は同じ | `f-check.log`、`f-checkcs.log`、`f-gpu-core.log`、`f-gpu-kokewm.log`、`fp-*.fp*`、`final.summary` |
| 文書の後 | 門の数を記録と文書に書いた後 | `scripts/check-forbidden.sh`、`scripts/check-spdx.sh`、`scripts/check.sh` の回し直し | `docs-forbidden.log`、`docs-spdx.log`、`f-recheck.log` |

- 落ちた試験はなく、回し直しも要らなかった。継ぎ目や前のコミットから来た落ちはなかった。RENDER の新しい GPU 試験(溜めを切った 2 つ、送りを待つ 3 つ、F の `BeforeAdoption`)はこの門で初めて回り、緑だった。作業者の回で揺れた試験(下の付録 A の「CP-M7-R の開いた点」)は統合の門では出なかった。
- `/` の空きは門の間 60–66 GB(40 GB の床の上)。e2e の M6 の subject(`target/e2e-tier3-subject`、m3 の C# を含む)は E2E の作業者が作ったものを `check-gpu.sh` が使った。

## 12. 監査の勧め(ユーザーへ、直しの後の形)

**既定のパッケージのまま M7 へ移るとき(S12)**

1. 重い効果(Alt+Tab、expo、cube、窓を引く揺れ、最小化、窓を閉じる zap)を新しい版で初めて見せた後は、**少なくとも 10 秒待ってから**ログアウトする。10 秒の内にきれいに終えると、その効果は次のログインで `quarantined` になる(Alt+Tab はポリシーの順に、窓は揺れず、閉じはその場に)。名なしの `kokectl effects reset` で戻る。チェックリストと daily-use に書いた。
2. 本物の m3 が書いた state の上で M7 を始める道(チェックリストの 2 と 6)は、今は e2e が確かめている(m3 と m3 の launcher が skel のポリシーを証明し、その上で M7 と M7 の launcher)。それでも S12 で最初に本物で回る道なので、2 と 6 はよく見る。
3. `[policy] host` が古いホストを名指しても、そのホストが話す間は写しが変わらなくなった(空にも上書きにもならない)。
4. ロールバックは前どおり安全。m3 は `declared/` を読まず、`ui/last-good.bin` は前どおり書かれる。利用者のシェーダの試用の記録は m3 が読まない別のファイルになった(シェーダを使ったときだけでき、m3 は起動で 1 度 WARN して残す)。

**ユーザーの答え**

5. AU-C-1(問い B11): M7 は 2 つの場合にまだ M6 の Rust の効果を使う(CPU の見張りが既定の効果を止めたとき、代わる既定の効果のない移り)。見た目は M6 と同じで安全。勧めは、前の答え(組み込みは製品の道を離れる)への書いた例外として受けること。その場で即時に変わる方がよければ小さな FX の変更。
6. AU-C-2(問い A12): 2026-10-23 の答えの「窓を群へ送る」の概観の操作は段 4 の契約に入っていない(エージェントが聞かずに段 5 へ送った。M6 にもない)。勧めは段 5 で、最後の凍結の前に A3 と一緒に答える。
7. CXR3-1(問い A11): 利用者のシェーダが描けないとき、契約の言う `fallback` の効果でなく同じ効果をシェーダなしで描く。シェーダを書くまでは見えない。最後の凍結の前に意味を決める。

**自分で門を回すとき**

8. `scripts/check-gpu.sh` を自分で回すと、Mesa のシェーダの溜めが `~/.cache` に書かれる(J-7190、AU-T-11)。`MESA_SHADER_CACHE_DIR` を `target/` の下に向けて回す(スクリプトに足すのは E2E の小さな直し)。壁時計の試験が落ちたら、名で回し直す(J-6105)。

## 13. CP-M7-R の締め(2026-11-16。judgment-log 116.16 の J-7912)

- **決め: CP-M7-R は閉じる**(J-7912)。決まり(作業の文): 最後の門が緑で、確かな critical と major がユーザーの決めなしに直さずに残らないこと。
  - 最後の木の門は緑(11 章。回し直しなし、指紋は前、間、後で同じ)。
  - 確かな critical はない。Codex の critical の CXR5-1(利用者のシェーダの試用の記録を m3 が消す)は既定のパッケージで届かず minor に下げ、別のファイルに分けて直した。
  - 確かな major は 2 つで、どちらもユーザーの番: CXR3-1(シェーダが描けないときの `EffectBody.fallback` の意味。直しの選びも文も凍結の候補の意味を変える。問い A11)と AU-C-1(組み込みの安全網と U の J-5125 (6)。U の答えを変える。問い B11)。
  - 確かな minor は、AU-C-2(ユーザーの番、問い A12)のほか全部直した。持ち込みの R の項は全部見た(6 章)。確かめ手の見つけた穴と、どの鎖も直さなかった J-7868 も直した。
  - 凍結の候補は今の `PROTO` からバイトまで作り直せた(9 章。J-7685 を閉じた)。
- **まだのこと**(どれもエージェントはしない): **S12**(ユーザーと 1 回の短いセッション。`docs/design/m7-s12-checklist.md`。枝 `m7` の先のこの記録のコミットを入れる)、ユーザーの答え(10 章: A1–A12、B11、C1、C2、覆せる B の項)、答えの後の**最後の凍結**(`tier4.binpb` を作り直してバイトを比べ、面が変われば作り直したものを入れる)、ユーザーの承認での **`main` へのマージ**。
- **記録だけで残すもの**: 付録 A の「CP-M7-R の開いた点」の (2)。

## 14. ユーザーの答えと最後の凍結(2026-11-16。judgment-log 117 章の J-7914–J-7995)

- **答え**(出どころ U、117.1 の J-7976–J-7989。10 章の問い): A1 と A2 は**両方入れる**(勧め)、A11 は**勧めの (a)+(b)**、A3–A10、A12、B11 は**全部勧めどおり**、C1 は「たぶん後でMITとかにする」(今は決めない。何も変えず、マージを止めない)。C2 のマージの問いと覆せる B の項はこの回では聞いていない。
- **変わったこと**(ワークフロー `wf_aced0b7b-28c`、台本 `m7-final`。作業者 FREEZE、SHADER、EFFECT と確かめ手 1 人ずつ、作業木はどれも 2125750e から。統合が署名なしの 3 つのコミットにした):
  1. 「M7: the final stage-4 freeze, reserved 6, the answered contract rows」(117.2、117.3): 凍結の表を「凍結」に。A9 の `OverviewBody` の `reserved 6;`(段 4 の wire の唯一の変更)と最後の `frozen/tier4.binpb`、`compatibility.rs` は凍った予約の番号の使い回しを落とす(取っておいた番号だけ通す)。A5 の 4 章の文、A6 の文言の束(`PROTO` の `holds_modifiers`、`snap_animation`、`SimulationBody` の `jump` の注と凍結の表、意味は変えない)、A10 の [2, 4](6.1 の (4, 3) の行を外し、試験は留める)、7 章の閉じ、ADR-022 の T10。
  2. 「M7: the 1,024 known-key bound, no hot-reload version wall (A1, A2)」(117.4、117.5): A1: 接続の知る鍵(検べ中、Ready、断った、隔離した)は 1,024 まで、越えた新しい鍵は `DeclarationsRefused(SHADER, BUDGET)`。A2: 置き場の 64 と 16 MiB は今の宣言が名指す鍵(前の版、走っている効果、UI の塗りも)、前の `ResetDeclarations` の後に宣言した鍵、検べ中の鍵だけを数え、`ResetDeclarations` でほかを忘れる。SDK は世代ごとにシェーダを送る。保存のホットリロードは約 64 回の編集の後に壁に当たらない(writing-shaders の `kokectl policy restart` の助言を外した)。確かめ手が窓の patch だけが名指す塗りのシェーダが忘れられる誤りを見つけて直した(J-7949)。凍結の表 1.5、1.7 の文を実装に合わせた(J-7990)。
  3. 「M7: the effect fallback when its shader cannot draw (A11), the user answers recorded」(117.6–117.8): A11: 宣言の効果の始まりで利用者のシェーダが今描けなければ(検べ中、この世代のパイプラインなし、断り、隔離、見張りの戻し、試用が許さない)`EffectBody.fallback` を走らせ、なければ即時。決めは始めに 1 度。走りの途中の予算越え、隔離、見張りの戻しは同じ効果をシェーダなしで。ホットリロードでは前に名指した鍵が描ければそれで始まる(J-7229、J-7398)。`PROTO` と凍結の表 1.2、1.5 の文、`ShaderRejected` の注、生成のコード(doc の行だけ)を合わせた(J-7991)。U の行、この章、付録 A、m7-plan、README、daily-use(B11 の 1 行)、ADR-032(B11、A12 の注)、handoff。
- **最後の `tier4.binpb`**: 45,579 バイト、SHA-256 `3a8ca5102f633c22357b03dda339c94ad90f0bc9cd10780d69f0d942f0612f7b`。作業者 FREEZE と確かめ手が README の作り方で 2 回作ってバイトまで同じ。統合が最後のコミットの `PROTO`(A11 の注を直した後。注は記録に入らない)からもう一度作って(`target/m7/final/tier4-final-check.binpb`、`capped.sh --mem 4G --timeout 300` の下の `protoc` 36.1)コミットしたファイルと比べた: **バイトまで同じ**(`cmp` が一致、45,579 バイト、SHA-256 `3a8ca5102f633c22357b03dda339c94ad90f0bc9cd10780d69f0d942f0612f7b`)。候補(`266dc366…412e1c05`、45,573 バイト)との違いは `OverviewBody` の `reserved_range {6, 7}` の 6 バイトだけ。
- **門**: 統合の門(主のチェックアウト、`target/m7/final/integ/`。どの回も待ちの道具が 0 を返してから、build lock と `capped.sh --mem 16G` の下。GPU の回は `target/locks/no-gpu` がないことを見て、`MESA_SHADER_CACHE_DIR` を `target/m7/final/integ/mesa-cache` に):

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| FREEZE の後 | 951a01dc | `scripts/check.sh` 7,788 passed、0 failed、38 ignored(fmt、clippy、check-deps、check-forbidden、check-spdx も)。`scripts/check-cs.sh` 生成のコードは今のスキーマのとおり、C# 1,498/1,498 と名指したホストの試験 | `c1-check.log`、`c1-check-cs.log` |
| SHADER の後 | c23e046d(A1、A2 の継ぎ目を含む) | `scripts/check.sh` 7,801 passed、0 failed、38 ignored。`scripts/check-cs.sh` C# 1,499/1,499 | `c2-check.log`、`c2-check-cs.log` |
| 最後の木 | EFFECT の patch、A11 の継ぎ目と生成のコード、記録と文書 | `scripts/check.sh` 7,816 passed、0 failed、38 ignored。`scripts/check-cs.sh` 生成のコードは今のスキーマのとおり、1,499/1,499。指紋。`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` 6,539/6,539(47 skipped)と重い 1/1。指紋は同じ。`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm --no-fail-fast` 833/833(31 skipped)と重い 21/21(`headless_shell_soak` 608 秒、`nested_m7_m6_m7_round_trip` と `_with_the_users_policy`、`nested_m6_m7_first_move` と `_with_the_users_policy`、`nested_tier4_host_on_tier3_compositor`、`nested_tier3_host_on_tier2_compositor` ほか)。指紋は同じ | `f-check.log`、`f-checkcs.log`、`f-gpu-core.log`、`f-gpu-kokewm.log`、`fp-*`、`final.summary` |
| 文書の後 | 門の数を記録に書いた後 | `scripts/check-forbidden.sh`、`scripts/check-spdx.sh` | `docs-forbidden.log`、`docs-spdx.log` |

  落ちた試験はなく、回し直しも要らなかった。継ぎ目や前のコミットから来た落ちもなかった(SHADER の試験と EFFECT の試験は最後の木で一緒に通った)。作業者の回の揺れ: FREEZE の 1 回目の `check.sh` で `app::shaders::pipeline_run::tests::a_helper_killed_by_a_signal_or_failing_has_no_answer` が 1 回(小さな sh の helper の VmRSS が 723,492 KiB と読まれた。名で 5/5、2 回目の門で通った。揺れの候補)。統合の門では出なかった。
- **まだのこと**(どれもエージェントはしない): **S12**(ユーザーと 1 回の短いセッション。`docs/design/m7-s12-checklist.md`。入れるのは枝 `m7` の先の 「M7: the effect fallback when its shader cannot draw (A11), the user answers recorded」)、**C2 のマージの問い**(10 章の 6)と覆せる B の項(10 章の 7。J-7992 も)、ユーザーの承認での **`main` へのマージ**。C1 は後で(ユーザー)。付録 A の「M7 の残り」。
