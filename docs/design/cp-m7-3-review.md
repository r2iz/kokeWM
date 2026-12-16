# CP-M7-3 の Codex の見直し、揺れの普段使いの監査、直し、締め

- ステータス: 記録(2026-11-13、CP-M7-3 の統合の時点)。ブランチ `m7`。出どころは、仕分けと監査と直しと統合の決めが A。ユーザーの決めを変える直しはない。ユーザーに見せる点が 2 つある(9 章: CX8-1 の大きさ変えの simulation、J-6550 の強いた跳びの後の掴みの蹴り)。締めは 12 章。
- CP-M7-3 の観点(m7-plan 6 章の CP-M7-3 の行。「Codex と軽い監査」): 訳し手の上限と時間(悪い入力、ホストのメモリ、`DOTNET_GCHeapHardLimit` の道)、bit の一致と許し(速度の単位、強いた休み)、CPU の予算と追いつき(窓をまたぐ上限、段階を合わせた負荷、長い止まりの後の強いた休みの数)。持ち込みの開いた点: J-6485、J-6493、J-6495、J-6496、J-6518、J-6520、`nested_shell_screenshot_golden`(J-6523 の (9))、T3-9。J-6110 の軽い確かめの下で、持ち主ごとの Codex の束 3 つと、ユーザーが M7 の版へ乗り換えるときの揺れの見方の監査 1 つにした(指揮の選び (a)、J-6592)。
- 束: CX7(CORE: koke-anim と fx)、CX8(APP: app、kokectl、koke-ipc、e2e)、CX9(CS: 契約、C#、訳し手)。範囲はどれも `96a03825..c0a1d3e2`(S3、S4 の差分)、読むだけの作業木 `target/wt-cp-m7-3`(c0a1d3e2、clean。この統合で消した)。監査 AU は同じ木を読むだけ。ワークフロー `wf_b2969d66-fe7`(台本 `m7-cp3`、写しは `target/m7/cp3/m7-cp3-v1.js`。2026-11-13 04:43 に 3 つの束を並べて始め、04:46–04:47 に終わった)。
- 直し: 持ち主ごとの 3 つの鎖。APP(作業木 `target/wt-m7-C3A`): 作業者 APP(試験の確かさ: T3-9、J-6520、J-6523 の (9))→ APP2(CX8 と AU の確かな指摘)→ 確かめ手 1 人。CORE(`target/wt-m7-C3K`): 作業者 CORE(CX7 と AU-1)→ 確かめ手 1 人。CS(`target/wt-m7-C3C`): 作業者 CS(CX9 の 2 件)→ 確かめ手 1 人。patch は `target/m7/cp3/{CS,CORE,APP}.patch`(どれも c0a1d3e2 からの差分)、赤は `target/m7/cp3/red/<鍵>/`、ログは `target/m7/cp3/*-logs/`。統合は 3 つの署名なしのコミット(CS、CORE、APP。J-5226)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m7-3/{CX7,CX8,CX9}.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX7.triage.md`–`CX9.triage.md`(3 章)、監査 `AU.audit.md`(4 章、11 章)。
- 判断: `docs/design/judgment-log.md` の 106 章(106.1 仕分けの J-6526–J-6528、106.2 監査の J-6529、106.3 CS の J-6530–J-6540、106.4 CORE の J-6541–J-6554、106.5 APP の J-6555–J-6590、106.6 統合の J-6591–J-6598。作業者の仮の番号 J-8500–J-8799 を統合で割り直した)。
- 略: m7-plan の略(`KC/` = `crates/kokewm-core/src/`、`KA/` = `crates/koke-anim/src/`、`CS/` = `policy/`)。`CX8-2` は束 CX8 の 2 番目の指摘、`AU-1` は監査の 1 番目。判定と重さの言葉は cp-m6-r-review の 2 章と同じ(65 章の J-3536: critical は普通の入力で落ちうるもの、major は普通の使い方で間違うものと資源が縛られないもの、minor は普通の構成で届かないものと試験だけの穴)。

## 0. 要約

- **回した**: 3 つの束(gpt-6.1-sol、reasoning effort medium、`service_tier="fast"`、read-only)。3 つとも 1 回で終了コード 0。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。監査 AU も読むだけ。
- **指摘**: Codex 14 件(critical 0、major 10、minor 4)、監査 17 件(どれも minor)。
- **仕分けの後**: Codex は 14 件とも確か(重複 0、取り下げ 0)で、重さは critical 0、major 0、**minor 14**。ユーザーが移る版のふつうの構成(C# の既定のホスト、既定のパッケージの `Wobbly` と規則だけ)では見える違いがないか、M6 の頃からの形で短い間だけ見えるので、major の 10 件を minor に下げた。CX7-2 と CX8-2 は同じ穴(放した後まだ揺れている窓を揺れない選びで掴み直すと前の網が残る)を別の束が見たもの。監査は確か 3(AU-1–AU-3)、重複 8、取り下げ 6。
- **直した**: 確かな Codex の指摘のうち 11 件(CX7-1、CX7-3–CX7-5、CX8-3–CX8-7、CX9-1、CX9-2)と監査の 3 件は、持ち主の鎖が試験を先にして直した(5 章)。どの鎖も自分の持ち物と見なかった CX7-2 = CX8-2 は、両側(fx と app)があるこの統合の最後のコミットで試験を先にして結んだ(J-6595)。CX8-1(大きさ変えで選んだ simulation が走らない)はユーザーの決めに触れるので直さず、勧めとともに見せる(9 章)。
- **持ち込みの開いた点**(6 章): J-6520(e2e の被験で koke-ir と koke-anim を opt-level 3 に、試験は強いた休みの数を読む)、`nested_shell_screenshot_golden`(host の合成の黒を診て許す)、T3-9(温めが見積もりの窓 60 フレームを満たす)は直した。J-6518 は見える分(GiveUp の後の Welcome で揺れが止まる)が CX8-3 の直しで消え、開く束の前の新しい引きが揺れない隙だけが残る。J-6485、J-6493、J-6495、J-6496 は観点として見て、確かな指摘のあるところだけ変えた(CX8-4 が J-6485 を空の組にも効かせ、CX9-2 が J-6493 の SDK の doc を合わせた)。
- **確かめ手が見つけて直したもの**(8 章): CX8-3 の半分の直し(切り替えの後の新しい出どころの最初の束が、切り替えの前の網を止めた。J-6581)、`nested_wobbly` の警告つきの合格が引く間の強いた休みでも通った(J-6583)、CX7-4 の残り(スケールが 1 より小さいとしきいが無限になる。J-6548)、CX7-3 の数えすぎ(掴んだまま静まった網を時計の跳びごとに数えた。J-6549)、CX9-2 の doc の残り(Jump は状態を何も書かれない。J-6534、J-6535)。
- **ユーザーの決め**: どの直しもユーザーの決め、段 3 の凍った面、段 4 の契約を変えない(9 章)。ユーザーに見せるのは CX8-1 と J-6550(引く途中で止めてから動かすと、M6 にない掴みの蹴りが入る)。
- **門**(10 章): 最後の木の門は 緑(`check.sh` 7,077 passed、`check-cs.sh` 1,373/1,373、GPU の `--tier full` 3 つの crate は 5,828 のうち 5,827 と重い 1 本。落ちた 1 本は前からの揺れ J-944 で単独 5/5、`-p kokewm` の `--tier full` は 802/802 と重い 16/16(600 秒の soak)、指紋は同じ)。**CP-M7-3 は閉じる**(12 章)。
- **次**: O(概観のモード)。ユーザーの M7 の版への乗り換え(11 章の勧め)。

## 1. 束の記録

| 束 | 中身(範囲 `96a03825..c0a1d3e2`) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX7 | 核: koke-anim の `IrSimulation`、`DeclaredSimulation::check`、`MeshSimulation`、格子、`Wobbly` の変更、試験のプログラムとゴールデン。fx の網、simulation の CPU の見張り、窓をまたぐ追いつきの上限、`forced_rests`、`simulation_stopped`、`fx.rs` の変更 | gpt-6.1-sol、medium、fast、read-only | 165,638 | 0 / 2 / 3 | 0 / 0 / 5 | 5 / 0 / 0 |
| CX8 | app: 宣言の simulation の組と製品の切り替え、写しの simulation、掴みと引きと放しの配線、ipc と koke-ipc と kokectl、config の `effects.wobbly`、bent の層、e2e の `nested_wobbly` | 同上 | 184,403 | 0 / 7 / 0 | 0 / 0 / 7 | 7 / 0 / 0 |
| CX9 | 契約と C#: proto の simulation の命令、koke-policy の検べと wire と束、C# の SDK の Simulations と `PolicyBuilder`、既定の `Wobbly.cs`、ホストの写し、訳し手の上限と時間、見本 `simulation-default` | 同上 | 160,234 | 0 / 1 / 1 | 0 / 0 / 2 | 2 / 0 / 0 |
| AU | 監査(Codex でない): ユーザーが m3(M6)から M7 の版へ乗り換えるときの揺れ(見えるもの、崩れうるもの) | — | — | 0 / 0 / 17 | 0 / 0 / 17 | 3 / 8 / 6 |

- 仕分けは束ごとの仕分け役が、引かれた行を c0a1d3e2 の木(`target/wt-cp-m7-3`)で読み直して確かめた(読むだけ)。重複は求めに書いた既知の開いた点(105 章と付録 A の「S3、S4 の段 1、段 2 の開いた点」)と照らした。
- CX7-2 と CX8-2 は同じ穴を別の束が見たもの(持ち主の見立ては CX7-2 が APP、CX8-2 が CORE。どちらの鎖も相手の物と読んだ)。統合が 1 度で直した(J-6595)。

## 2. Codex の回し方

- 形(束ごと。台本 `m7-cp3`): `scripts/capped.sh --mem 4G --timeout 5400 -- codex exec --skip-git-repo-check --sandbox read-only --cd <読むだけの作業木> -m gpt-6.1-sol -c 'service_tier="fast"' "<求め>" < /dev/null > <束>.md 2> <束>.err; echo "codex exit $?" > <束>.exit`(背景で、PID を `<束>.pid` に)。モデルは gpt-6.1-sol(CP-M7-2 と同じ。指揮の選び (c)、J-6594)、reasoning effort は medium(`.err` の頭)、承認は on-request、sandbox は read-only。CX8 の `.err` にはローカルの MCP の口の接続の失敗の行があるが、答えには響いていない。
- 求め(`<束>.request.txt`)には束の名、対象のパス、特に見てほしい点、範囲、設計の文書(m7-plan、凍結の表、ADR-032、ADR-007、ADR-021、judgment-log 104、105 章と付録 A)、ユーザーの決めの一覧、既知の開いた点(重ねて指摘しなくてよい)、重さの言葉、性能の際は指摘しない(J-6105)、「読むだけで何も動かさない、ほかのモデルを起こさない」を入れた。
- 作業木: `target/wt-cp-m7-3`(c0a1d3e2、clean。仕分けと監査の間は変えず、この統合で消した)。
- 監査 AU は Codex でなく、同じ木を読むだけの監査役 1 人(ビルド、試験、実行なし)。観点は「ユーザーは m3 の c9698c24 から入れた kokeWM を同梱の既定のホストで毎日使い、次に M7 のビルドを入れる。揺れる窓について、そのとき見えるものと崩れうるもの」。

## 3. 束ごとの仕分けの表

表は仕分けの表(`CX*.triage.md`)を短くしたもの。行の場所は仕分けの時の木(c0a1d3e2)のもので、直しで動いたものがある。直しと判断の ID は 5 章。

### 3.1 束 CX7(koke-anim と fx)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX7-1 | major | minor(下げた) | 確か | 新しい網の最初の `init`(`IrSimulation::new` の中)が `Meshes::declared()` の測りの外で、CPU の見張りに数えられない。費用は上限 8,192 単位で、掴みごとに 1 回(毎フレームでない)。J-6467(割り当ての外)の近くだが別(見張りの外) | `KC/fx/meshes.rs:228-241`、`KA/ir_simulation.rs:141` | CORE |
| CX7-2 | major | minor(下げた) | 確か | 放した後まだ揺れている窓を、次の動かしが none の選び(設定で無効、規則の変更、重い効果の門が断る)で掴むと、前の網が消えず、残りの揺れが新しい動かしに重なる(`carried` で今の矩形へ運ばれて描かれ、静まるか 3 秒で落ちる)。M6 の組み込みの道からある形 | `KC/app/interactive.rs:664-679`、`KC/fx.rs:904-907`、`KC/fx/meshes.rs:219-223` | APP(fx に小さな塊) |
| CX7-3 | minor | minor | 確か | `forced_rests()` は追いつきの割り当ての休みだけを数え、61 step の上限を越える追いつきと時計の跳びの休みを数えない。4.11 の「長い止まりの後の強いた休みの数」が 0 と読める(観測の欠け) | `KC/fx/meshes.rs:302-341`、`KC/fx.rs:1694-1696`、`KA/ir_simulation.rs:214-217` | CORE |
| CX7-4 | minor | minor | 確か | 有限で正の subnormal の `velocity_unit` は検べを通るが `1.0 / unit` が無限で、静止の速度のしきいが無限になり、速い網も位置が近ければ静止と見て snap する。宣言したポリシー自身の網だけ | `KA/ir_simulation.rs:504`、`KA/declared_simulation.rs:323` | CORE |
| CX7-5 | minor | minor | 確か | ポインタの速さの記号が、50 ms(12 格子点)動かなかったときに 0 にならず 1 点遅れる(`> STILL_TICKS`)。既定の `Wobbly` はポインタの速さを読まない | `KA/ir_simulation.rs:33,401`、`KA/declared_simulation.rs:124` | CORE |

- Codex は `parity_tests` が wire の見本 → app の写し → `IrSimulation` と独立の `Wobbly` を本当に比べていることを確かめ、比べを無効にする誤りはないとした(仕分けも同意)。

### 3.2 束 CX8(app、kokectl、e2e)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX8-1 | major | minor(下げた) | 確か | 大きさ変えの始めにも規則を選ぶ(`pick_move`)が、網の掴み、引き、放しは Move だけに配線され、大きさ変えで選んだ simulation は走らない。続く MOVE の効果は大きさ変えでも始まるので揃わない。M6 は大きさ変えで揺れず、既定の規則は動かしと大きさ変えを分けないので、既定の構成は M6 と同じ見た目。**ユーザーの決めに触れる**(直し方が M6 の見た目か ADR-032 決定 4 の読みか段 4 の契約を変える) | `KC/app/interactive.rs:259-269,626-630`、ADR-032 決定 4、J-6486 | APP |
| CX8-2 | major | minor(下げた) | 確か | CX7-2 と同じ穴(規則が `Nothing` か効果に替わったか、`enabled = false` に読み直したか、門が断った後の掴み直し) | `KC/app/interactive.rs:661-681`、`KC/fx.rs:895-921`、`KC/fx/meshes.rs:202-221` | CORE(APP の小さな呼びの塊つき) |
| CX8-3 | major | minor(下げた) | 確か | GiveUp、手での退避、段 2・3 の Welcome で選びの出どころが写しの既定の段に移ると、`keep_simulations` と `keep_picked` が既定の段にない(か revision の違う)simulation の網と引く途中の選びをすぐ捨てる。凍結の表 2 章と 3 章のその行は「静まるまで続ける」。利用者の simulation だけが届く | `KC/app/effects/simulations.rs:352-384`、`KC/app/policy.rs:790-800` | APP |
| CX8-4 | major | minor(下げた) | 確か | 段 4 のホストが空の simulation の組(`WithoutDefaultPackage`)を宣言していても、ホストが落ちて起き直す間(と起動の開く束の前)は写しの既定の段の `Wobbly` に落ちる。J-6485 が空の組で効かない(J-6518 の逆向き、同じ形の直し) | `KC/app/effects/simulations.rs:320-341`、`KC/app/declared_copy.rs:409-448`、`KC/app/policy.rs:777-785` | APP |
| CX8-5 | major | minor(下げた) | 確か | 規則が選ぶ続く MOVE の効果は `pick_move` から `fx.show` され、ほかの宣言の効果が通る `admitted`(重い道の門と試用の印の最初の書き)を通らない。既定のパッケージに MOVE の効果はない | `KC/app/effects/simulations.rs:431-448`、`KC/app/windows/visual.rs:139-160` | APP |
| CX8-6 | major | minor(下げた) | 確か | 既定の段を部分ごとに前から保つ(J-6512)とき、保った simulation の規則がもう段にない効果を名指しうる。`Tier::check` も simulation の規則の閉じを見ないので、自分だけで戻せない既定の段が書かれ使われる | `KC/app/declared_copy.rs:409-448`、`KC/app/declared_copy/tier.rs:229-313` | APP |
| CX8-7 | major | minor(下げた) | 確か | `nested_wobbly` の「放した後のフレーム数」の境は試験の側の読み(sway の sync の後)で、入れ子の kokeWM が放しを処理した時でない。被験が遅れれば引く間のフレームが入り、試験の側が止まれば放した後のフレームが落ちる。M4 からの境で J-6520 と別の競り | `crates/kokewm/tests/e2e/nested_wobbly.rs:124-158`、`stats_log.rs:24-40` | APP |

- Codex は revision の数えと忘れと替え(J-6515 を含む)、写しの形式 1 への足しと古い M7 の版の読み(J-6495)、途中で落ちた書き、M6 の写しとの共存、`set_stacking`、`kokectl effects status` の表示、ログの私的な中身、`effects.wobbly` の config の道に指摘を出さなかった。
- 仕分けの注: 凍結の表 3 章の束の行の「走っているもの: 始めた世代のまま」と J-6494 の「すぐ休む」の言葉の違い(Codex の指摘の外)は、表の注に 1 行書く勧め(付録 A)。

### 3.3 束 CX9(契約、C#、訳し手)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX9-1 | major | minor(下げた) | 確か | 訳し手の `PlaceOf` と `ReadOnlyPlace` はフィールドの受け手の列を再帰でたどるのに、ほかの再帰(`Eval`、`Exec`、`Layouts`)が持つ深さの検べ `Refusal.IfTooDeep`(KOKE7014)と取り消しの検べがない。参照型のフィールドを長く連ねた式で、static の根に着いて断る前にスタックを使い切り、Launcher が落ちうる(kokeWM は落ちない)。源は利用者自身のポリシー。S2 の訳し手のコード(差分の外) | `CS/Koke.Policy.Translate/EntryRun.cs:360-406`、`EntryRun.Calls.cs:68-85` | CS |
| CX9-2 | minor | minor | 確か | SDK の `Jump` の doc は「窓が新しい休む矩形へ跳んだ」とだけ書くが、kokeWM が `jump` を回すのは時計の跳びと、61 step か CPU の予算を越える追いつきだけ(J-6493)で、休む矩形は変わらないことがある。Codex の直し案の「kokeWM は呼ぶ前に状態を消す」は誤り(状態は保つ。`init` だけが 0 から) | `CS/Koke.Policy.Sdk/Simulations/WindowSimulation.cs:89-92`、`KA/ir_simulation.rs:212-217,310-322,429-436` | CS |

- Codex のほかの所見(koke-policy が受け koke_anim が断るときは app が前の体を戻す、8 と 256 の上限、`velocity_unit` 0 は 1、`enabled_by_config`、段の門、見本、skel)は誤りでない注で、仕分けしなかった。凍った proto の `jump` の注(「init を新しい休む矩形でもう一度」)も同じ読みを誘うが、契約の文でユーザーの番なので触れない。

## 4. 監査 AU(普段使いを M7 のビルドへ移したときの揺れ)

| ID | 重さ | 判定 | ユーザーの決め | 持ち主 | 要約 | 行き先 |
|---|---|---|---|---|---|---|
| AU-1 | minor | 確か | いいえ | CORE | 追いつきの上限の使った時間は `begin_frame` の区切りまでの全部の advance(入力の事象を含む)にまたがり、一度割り当てを越えると、その区切りの残りの advance のたびに宣言の網が全部(掴まれた窓も)休む。掴まれた窓は jump の後に掴み直され蹴りが入り直し、強いた休みの数も膨らむ。4.11 の「掴まれた窓が先」は 1 回の `step` の中でしか守られない(2–3 窓以上が揺れる中の 150–250 ms の止まり) | J-6544(掴まれた網は窓の和で休ませない) |
| AU-2 | minor | 確か | いいえ | APP | `kokectl effects reset wobbly` は CPU の見張りか非有限で止まった既定の `Wobbly` を戻さない(名なしの reset と設定の読み直しだけ。J-6181)。返事は重い効果の `wobbly` の行を戻ったように見せる | J-6577(kokectl が止めの下に戻し方を 1 行) |
| AU-3 | minor | 確か | いいえ | APP | `kokectl effects status` は `effects.wobbly.enabled = false` でも `runs` と言い、段 4 のホストの空の組を「宣言していない」と言い分けない | J-6578(`off (<道> = false)`、`none declared`) |
| AU-4 | minor | 重複 | はい | CORE | `Reach` 512 で速い投げの網が M6 より切れる | J-6424(ユーザーの番のまま) |
| AU-5 | minor | 重複 | いいえ | CORE | 放して 3 秒で静まらない網はそこで休む(M6 にない)。既定の (3, 8) では起きない | J-6492、J-6509(記録のまま) |
| AU-6 | minor | 重複 | いいえ | APP | M7 の最初の起動は写しがなく、開く束までの 1–2 秒は揺れない | J-6509 の (1)(変えない) |
| AU-7 | minor | 重複 | はい | APP | `[policy] host` が M6 の木のホストのままで写しもないと、揺れも効果も出ない(WARN 1 回) | J-6293、J-6358(移る前に確かめる) |
| AU-8 | minor | 重複 | いいえ | APP | GiveUp の後に段 4 のホストが来ると、開く束までの空の組で既定の段の揺れが止まる | J-6518(見える分は CX8-3 の直しで消えた。J-6569) |
| AU-9 | minor | 重複 | はい | APP | ホストが落ちて起き直す間はポリシーの最後の組で揺れる(指揮の選び (b) の文と違う) | J-6485(ユーザーの番のまま。既定のホストでは見える違いなし) |
| AU-10 | minor | 取り下げ | いいえ | CORE | J-6493: 追いつきの越えと時計の跳びに jump を回すのは 4.5 の文(init)と違う | 凍結の表 1.3 の「init (or jump)」の内。既定の `Wobbly` では錨だけの違いで見えない |
| AU-11 | minor | 取り下げ | いいえ | APP | J-6495: 古い M7 の版は simulation を持つ写しの段を読めない | ユーザーは m3 から直に移り、M7 の写しを持たない |
| AU-12 | minor | 取り下げ | いいえ | APP | J-6496: 写しの既定の段は段に閉じた規則だけ | 既定のホストでは M6 と同じ範囲 |
| AU-13 | minor | 取り下げ | いいえ | APP | J-6520: debug の e2e の被験で追いつきの上限が網を休ませる | 入れる版は `--profile session`(release を継ぐ)。試験の確かさとして APP へ(6 章) |
| AU-14 | minor | 取り下げ | いいえ | CORE | CPU の見張りがふだんの使いで既定の `Wobbly` を止める心配 | 窓ごと約 5.5 µs(60 Hz)で線 18.75 µs の下、1 回で止める 868 µs には 61 step の上限(約 85 µs)で届かない |
| AU-15 | minor | 重複 | はい | CS | `WithoutDefaultPackage()` の段 4 のポリシーは写しに既定の段があっても揺れない(効果は既定の段に落ちる。J-6296) | 凍結の表 2 章のとおり。M6 のポリシーはこの API を呼べないので乗り換えには届かない。J-6296/J-6313 と一緒にユーザーに見せる |
| AU-16 | minor | 重複 | いいえ | CORE | 重い利用者の simulation の強いた休みは割り当ての外で回る | J-6467、J-6474(記録のまま) |
| AU-17 | minor | 取り下げ | いいえ | APP | 新しい simulation のログの行の中身と量 | 種類、ID、revision、理由、µs だけ。止めごとに 1 回 |

- 監査の結び(短く): ふだんの見た目は M6 と同じ(bit の比べ。違いは `Reach` 512 と放して 3 秒の休み)。`[effects.wobbly]` の `enabled`、`friction`、`spring_k` は全部効き、読み直しは次の網から。最初の M7 の起動だけ 1–2 秒揺れない。崩れうるものは AU-1–AU-3 で、どれもこの回で直した。

## 5. 指摘ごとの直しと記録

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CX9-1 | `EntryRun.PlaceOf` と `ReadOnlyPlace` の頭で取り消しと `Refusal.IfTooDeep`(`Eval` と同じ)。境界の子(2 GiB、60 秒)で 5,000 のフィールドの列と、1,400 項の左に深い和の底の 2,000 の列が、前は終了 134(スタックの溢れ)、今は KOKE7014 で「compiled no」。確かめ手が `in` の引数、代入の先、struct の method の受け手の 3 つの道も探り、どれも KOKE7014 | J-6530–J-6532、J-6536 |
| CX9-2 | `WindowSimulation.Jump` の summary を実の呼びに(時計の跳びと上限か予算を越える追いつき、状態は消さない、省けば init)。確かめ手が「kokeWM は状態に何も書かない: Jump は位置を休む矩形に、速度を 0 に置く」を足し、`Wobbly.Jump` の summary も合わせた。doc だけ(公開面は変わらない) | J-6533、J-6534、J-6535 |
| CX7-1 | 新しい網は `IrSimulation::new` から掴みまでを 1 つの測りにし、`Meshes::declared()` を測りと記録(`record`)に分けた | J-6545 |
| CX7-2 = CX8-2 | どの鎖も直さなかったので統合が結んだ: `Fx::grab` は揺れない選びで前の網を捨て(早い return の前に)、`Meshes::grab` は止めた宣言の選びでも前の網を捨て、app の `wobble()` は選びが揺れないか門が断ったとき `Fx::grab` に none を渡す。L2 で設定の読み直しと規則の `Nothing` の 2 つ | J-6595 |
| CX7-3 | 理由ごとの数え `ForcedRest { CatchUpShare, StepCap, ClockJump }`、`IrSimulation::take_forced_rest()`、`forced_rests()` は合計のまま。確かめ手が、掴んだまま静まった網は数えない(`!resting && !settled`)に直した | J-6542、J-6543、J-6549 |
| CX7-4 | 逆数が有限でないときだけ px/s で比べる(普通の道の bit は同じ、`check()` は狭めない)。確かめ手が、スケールが 1 より小さくしきい自身が無限になる場合も同じ道へ(選びはしきいが有限か) | J-6541、J-6548 |
| CX7-5 | 12 格子点(50 ms)で 0(`>= STILL_TICKS`)。既定の `Wobbly` はポインタの速さを読まない | — |
| CX8-1 | 直さない。ユーザーの決め(9 章) | J-6588 |
| CX8-3 | `follow_declared_simulations` が前に従った出どころを覚え、出どころが替わった回は `keep_simulations` と `keep_picked` を呼ばない。走る網の ID は revision の上限が保つ(`Meshes::running_declarations`)。確かめ手が、替わった後の新しい出どころの次の束も切り替えの前の網を止めないように直した(`Simulations.carried`) | J-6566–J-6569、J-6581、J-6582 |
| CX8-4 | `Declarations::fourth_stage_declared`(版 4 以上の束がリセットか simulation の命令を持てば立つ。GiveUp と段 2・3 の Welcome で消え、退避の間は伏せる)を出どころの条件に。起動の場合(今の段の組が空の写し)は J-6495 とぶつかるので記録だけ | J-6570、J-6571 |
| CX8-5 | `pick_move` は `admitted(with_kind_context(..))` を通し、即時なら効果を始めず none(J-6514 を保つ) | J-6572 |
| CX8-6 | 保った simulation の部分を新しい段の効果で絞り直し(`Tier::default_simulations`)、`Tier::check` は閉じていない既定の段を NotClosed で断る | J-6573 |
| CX8-7 | 引きの後の IPC の往復を境の柵にし、放しの直前の CLOCK_MONOTONIC を境にして `t_render` で数える。「放した後に落とした矩形の外の画素の画面」は書かなかった(遅れた引きのフレームと揺れを見分けられず、J-6520 の揺れを戻す) | J-6574–J-6576 |
| AU-1 | 掴まれた網は窓の和(`spent > share`)で休ませず、自分の 1 回の追いつきの見積もり(`alone > share`)だけ。同じ区切りで `steps_until` が 0 の網は飛ばさない | J-6544 |
| AU-2 | kokectl は止まった simulation の下に「名なしの `kokectl effects reset` か設定の読み直しで戻る」を 1 行。J-6181(名のある reset は止めを戻さない)は見直さない | J-6577 |
| AU-3 | `reply::SimulationState.off_by_config`(足しだけ。serde の既定で省く)。kokectl は `off (effects.wobbly.enabled = false)`、空の宣言の組は `declared (the policy's): none declared` | J-6578 |
| 重複と取り下げ | AU-4–AU-17 は 4 章の行き先のまま | — |

## 6. 持ち込みの開いた点

| 点 | どうしたか | 判断 |
|---|---|---|
| J-6520 | (a) workspace の `Cargo.toml` で dev の `koke-ir` と `koke-anim` を opt-level 3(原因: e2e の被験は debug で、opt-level 0 の宣言の step が遅く負荷の下で追いつきの上限が休ませる。debug の assert と overflow の検べは残り、fast-math なしで bit は同じ)。(b) e2e は `kokectl effects status` の新しい `forced_rests` を読み、放しの後に上限が網を休ませたときだけ警告つきで通す(確かめ手が「放しの後」に絞った)。20 の busy loop の負荷で、前は 4 回のうち 3 回が強いた休み、今は 6 回とも 0 | J-6557–J-6561、J-6583、J-6584 |
| `nested_shell_screenshot_golden`(J-6523 の (9)) | 2 つの画面写しの試験が `recomposite::wait_counting` と診断と許し(`AnomalyLog::shared()`)で模様を待つ(`nested_pattern` と同じ)。許すのは診断した host の合成の異常だけで、画面写しの比べは前のまま | J-6562、J-6586 |
| T3-9 | 原因は試験: 温めが 40 フレームで、見積もりの窓 60 フレームに冷えた GPU の最初のフレームが残った。温めが窓を満たし、20 ms の遅い最初のフレームを先に入れて決まった赤を見た。単独 6/6 | J-6555、J-6556、J-6585 |
| J-6485 | 観点として見た。CX8-4 が空の組にも効かせた(落ちた間はポリシーの最後の組、空なら揺れない)。ほかは変えない(ユーザーが覆せる) | J-6570、J-6580 |
| J-6493 | 観点として見た。AU-10 は取り下げ(凍結の表 1.3 の内)。CX9-2 が SDK の doc を合わせた。確かめ手が強いた跳びの後の掴みの蹴りを見つけた(J-6550。ユーザーの決め、9 章) | J-6533、J-6534、J-6550 |
| J-6495 | 観点として見た。AU-11 は取り下げ(乗り換えに届かない)。CX8-4 の起動の場合はこれとぶつかるので記録だけ | J-6570 |
| J-6496 | 観点として見た。AU-12 は取り下げ。変えない | J-6580 |
| J-6518 | CX8-3 の直しで、GiveUp の後の段 4 の Welcome は出どころの切り替えになり、既定の段で揺れている窓は休まない。残るのは Welcome から開く束までの新しい引きが揺れないこと(記録) | J-6569 |

## 7. m7-plan の観点

- **訳し手の上限と時間**: フィールドの列の再帰に深さの守り(CX9-1)。左に深い和(約 1,850–1,900 項で `Eval` の守り)と列の組み合わせの溢れの窓(約 1,000–1,850 項)を測って試験の大きさを選んだ(J-6532)。約 7,700 の連なったメンバーの参照は訳し手の前に Roslyn の結びが既定のスタックのコンパイラのスレッドで溢れる(H4 の監督が源を脇に置く。記録。J-6532)。`&&` の右を毎回歩く 2 乗の歩きは 10 秒のコンパイルの期限が止める(性能の際として記録。J-6536)。ホストのメモリの道(`DOTNET_GCHeapHardLimit`)は変わらない。
- **bit の一致と許し**: 速度の単位(CX7-4 と残り。普通の道の bit は同じ)、ポインタの速さの 50 ms(CX7-5)、強いた休みの数え(CX7-3)。opt-level 3 でもゴールデンと bit の比べは bit で同じ(J-6558、J-6584)。既定の `Wobbly` の速度の単位の往復は f64 で正確(1/(1/0.015) = 0.015)、定数は koke_anim と同じ、掴みの hypot の違いは 1 ulp の同点だけ(J-6540)。確かめ手が、強いた跳びの後の掴み直しで既定の `Wobbly` の Grab の蹴りが入り、M6 の `Wobbly::jump` と違う網になることを 2 つの探りで示した(J-6550)。
- **CPU の予算と追いつき**: 窓をまたぐ上限は掴まれた窓を窓の和から外した(AU-1)、新しい網の最初の `init` を見張りに(CX7-1)、強いた休みを理由ごとに数え `kokectl effects status` に出す(CX7-3、J-6559)、掴んだまま静まった網は数えない(J-6549)。段階を合わせた負荷の測りは回していない(J-6110 の軽い確かめ。release の窓ごとの数は J-6507 のまま)。

## 8. 確かめ手が見つけたもの

- **CS**: CX9-1 の 3 つの別の道(`in` の引数、代入の先、struct の method の受け手)を探り、どれも断ると確かめた。CX9-2 の doc は「kokeWM は Jump の状態に何も書かない」が抜けていた(Jump が位置を残すと、掴まれた窓は次の歩みで前の形に戻る。J-6534)、`Wobbly.Jump` の summary も古かった(J-6535)。SDK と契約の上限は全部同じ、config の道の検べは kokeWM が断る(契約のとおり。J-6539)。全部の check-cs で `UiSampleTests.TheSampleCompilesStartsAndHotReloads` が 1 回落ちた(J-6118 の 2 度目。J-6537)。GPU の smoke で `nested_wobbly_drag` が 1 回落ちた(J-6520 の家族。c0a1d3e2 の木で APP の直しの前。J-6538)。
- **CORE**: CX7-4 の残り(スケールが 1 より小さいと `1/unit` が有限でもしきいが無限になる。J-6548)、CX7-3 の数えすぎ(掴んだまま静まった網を時計の跳びごとに数え、静かな机で引く途中に止めるたびに増えた。J-6549)。**開いたまま**: 強いた跳び(250 ms を越える止まり、目覚め、静かな机で 0.25 秒以上止めてから引き直す、掴まれた窓自身の割り当ての越え)の後、掴まれた窓は掴み直され既定の `Wobbly` の Grab の蹴りが入る。M6 の `Wobbly::jump` は蹴らない。凍結の表 1.3 の注 (5) が「grab をもう一度回す」と決めているのでユーザーの決め(J-6550)。GPU の門の 2 つの揺れ(T3-9 の試験と `map_render_destroy_200_back_to_baseline`)は記録(J-6551)。
- **APP**: CX8-3 の半分の直し(切り替えの後の新しい出どころの最初の束が、切り替えの前から走る網を止め引く途中の選びを捨てた。J-6581、J-6582)、`nested_wobbly` の警告つきの合格が引く間の強いた休みで通った(J-6583)。ほかの主張(J-6520 の直しの負荷の下の確かさ、opt-level 3 の bit、画面写しの許しの狭さ、T3-9 の原因、CX8-4–CX8-7、AU-2、AU-3、新しい返事の欄の互換)は確かめた(J-6584–J-6587)。

## 9. ユーザーの決め

- どの直しもユーザーの決め(C# が宣言し Rust が評価、毎フレームの往復なし、M6 のばねと揺れの模型、既定のパッケージと写しと非常用、記号の設定、`WithoutDefaultPackage()`、デコレーションだけ)を変えない。段 3 の凍った面と段 4 の契約(wire、凍結の表、`policy.proto`)も変えない(koke-ipc の返事の足しは kokectl の口で、契約の外。CX9-2 は SDK の doc だけで、凍った proto の注は変えない)。
- **ユーザーに見せる点**:
  1. **J-6550(勧めあり)**: M7 では、引いている窓を静かな机で 0.25 秒ほど止めてからまた動かすと(長い止まりや目覚めの後も)、窓が掴み直されて小さく揺れ直す。M6 は揺れ直さない。凍結の表 1.3 の注 (5) の「grab をもう一度回す」のとおりの振る舞い。勧め: `IrSimulation::forced_jump` で宣言の Jump が走ったときは Grab を回さずに掴みを保つ(錨、ポインタ、止まりの入力だけを置く)。Init のときは今のまま。注 (5) の言葉が変わるので答えを待つ。
  2. **CX8-1(勧めあり)**: 大きさ変えで規則が選んだ simulation は走らない(M6 も大きさ変えでは揺れない。既定の構成の見た目は同じ)。選び: (a) 配線する(既定の `Wobbly` が大きさ変えでも揺れ、M6 の見た目が変わる)、(b) `SimulationRule` に動かしと大きさ変えの別を足す(段 4 の契約の変更)、(c) simulation は動かしだけと文書にし ADR-032 決定 4 に注。勧めは (c)。
- ユーザーの番のまま: J-6424(`Reach` 512。AU-4)、J-6440、J-6485(AU-9)、J-6293(AU-7)、J-6296/J-6313(AU-15)。

## 10. 門

- 作業者と確かめ手の門は judgment-log 106.3–106.5 の各節の頭(どれも緑。途中の揺れは 8 章)。
- 統合の門(主のチェックアウト、`target/m7/cp3/integ/logs/`。どの回も待ちの道具が 0 を返してから、build lock と `capped.sh --mem 16G` の下。`target/locks/no-gpu` はなかった):

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| CS の後 | 「CP-M7-3: the contract and C# fixes」の木 | `scripts/check.sh` 7,056 passed、0 failed、33 ignored(fmt、clippy 3 回、check-deps、check-forbidden、check-spdx も)。`scripts/check-cs.sh` 1,373/1,373 と段 | `cs-check.log`、`cs-check-cs.log` |
| CORE の後 | 「CP-M7-3: the koke_anim and fx fixes」の木 | `scripts/check.sh` 7,065 passed、0 failed、33 ignored(同上) | `core-check.log` |
| 継ぎ目の結び | APP の patch と CX7-2 = CX8-2 の直し | 新しい L2 は直しの前に赤(「the new move drops the old mesh」)、後に simulation と fx と interactive と tier4 の 280 本が緑 | `target/m7/cp3/red/integ/` |
| 最後の木 | APP の patch、継ぎ目の結び、文書 | `scripts/check.sh` 7,077 passed、0 failed、33 ignored(同上)。`scripts/check-cs.sh` 1,373/1,373 と段。指紋。`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` は 2 回とも 5,828 のうち 5,827 passed、38 skipped で、同じ 1 本 `vk_smithay::gpu_tests::effects::cursor::a_capture_shows_the_cursor_a_frame_does_not_redraw` が `Gpu(Busy)` で落ちた(前からの揺れ J-944。単独で 5 回とも通った)。nextest の落ちで届かなかった重い `headless_color_budget` は単独で通った。指紋は同じ。`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm --no-fail-fast` 802 passed、26 skipped と重い 16 本 16 passed(シェルの soak 600 秒を含む。`nested_wobbly` と `nested_screenshot` も緑。許した host の合成の異常は `nested_debug_gpu_delay_gles2` の 1 つ)。指紋はどの GPU の回の後も同じ。文書を書いた後に `check-forbidden.sh` と `check-spdx.sh` を回し直した | `final-*.log`、`final-fp-*.txt`、`cursor-alone*.log`、`core-heavy.log` |

- 落ちた試験は J-944 の 1 本だけ。2 回の全部の回で同じ所(5,775 番目)で落ち、単独では 5 回とも通る。全部の回では 8 秒の重い `app::tty::gpu_tests::wake::a_hundred_wakes_leave_the_census_at_its_baseline` と並ぶ所に来る(試験の数が増えて順が動いた。推論)。この回の変更は vk_smithay の描きと cursor の道に触れない。J-944 の「全部の門で再び落ちたら、試験がフレームの完了を待つように直す」に当たるので、指揮の持ち物として付録 A に書いた(J-6598)。
- 継ぎ目や前のコミットから来た落ちはなかった。

## 11. M7 の版へ移るときの勧め(監査、直しの後の形)

監査 AU の勧め(`AU.audit.md`)を、この回の直しの後の形に合わせて平文で書く。CP-M7-2 の記録の 10 章(退避、`[policy] host`、入れ方、最初のログイン)はそのまま効く。

1. **最初の M7 のログインだけ**、ホストが既定のパッケージを宣言するまでの 1–2 秒、窓を引いても揺れない(その引きは終わるまで揺れない)。効果も約 1 秒は即時。次のログインからは最初から揺れる。
2. **見た目は M6 と同じ**(制御点が bit で同じ)。見える違いは 3 つ: 窓をとても速く投げると網が 512 px より外へ伸びない(`Reach`、J-6424)、`friction` を小さくした設定で放して 3 秒静まらない網はそこで休む、引いている窓を 0.25 秒ほど止めてから動かすと小さく揺れ直す(J-6550。ユーザーの決め)。
3. **`[effects.wobbly]`** の `enabled`、`friction`、`spring_k` は全部効く。設定の読み直しは次の掴みから効き、揺れている窓は静まるまで前の値のまま。この回から、揺れを切る読み直しの後に揺れている窓をまた掴むと、残りの揺れは消える(CX7-2 = CX8-2)。
4. **移る前に** `config.toml` の `[policy] host` を確かめる。M6 の版のホストを名指したままだと、揺れも効果も出ない(ログに WARN 1 回)。消すかコメントにする。
5. **揺れないとき**は `kokectl effects status` を見る。`simulations from: declared` か `default` と `simulation N rM (default): runs` は揺らすつもり。`off (effects.wobbly.enabled = false)` は設定が切っている。`declared (the policy's): none declared` はポリシーが揺れを宣言していない。`stopped (cpu)` か `stopped (not finite)` は名なしの `kokectl effects reset` か設定の読み直しで戻る(その下に 1 行の案内が出る。`kokectl effects reset wobbly` では戻らない)。重い効果の `wobbly` の行が隔離か戻しなら、それは M6 と同じく `kokectl effects reset wobbly` で戻る。`forced to rest by the catch-up cap: N windows` は長い止まりで後ろの窓が早く休んだ数(負荷のせいかを見分ける)。
6. **短い止まり**(約 0.2 秒)の後でも、引いている窓は休まない(AU-1 を直した)。休むのは後ろの窓だけ。
7. **CPU の見張り**がふだんの使いで既定の `Wobbly` を止めることは見込まない(窓あたり約 5.5 µs)。
8. **戻すとき**: `scripts/install-session.sh --rollback` で安全(M6 は `declared/` を読まない)。
9. 重く感じたら、そのときのログと `kokectl effects status` を残して知らせる(直しは使ってから。J-6105)。

## 12. CP-M7-3 の締め(2026-11-13。judgment-log 106.6 の J-6598)

- **決め: CP-M7-3 は閉じる**(J-6598)。決まり(作業の文): 最後の門が緑で、確かな critical と major がユーザーの決めなしに直さずに残らないこと。
  - 最後の木の門は緑(10 章。GPU の 1 本は既知の揺れ J-944 で、作業の文の決まりどおり単独で 5 回まで回して通った)。
  - 確かな critical と major はない(Codex の major 10 件は仕分けで minor に下げた)。確かな minor は CX8-1 のほか全部直した(CX7-2 = CX8-2 は統合が結んだ)。CX8-1 はユーザーの決めに触れるので勧めとともに見せる。
  - 確かめ手の開いた点 J-6550(強いた跳びの後の掴みの蹴り。ふだんの使いで見える違いだが、凍結の表 1.3 の注 (5) のとおりの振る舞い)は、ユーザーの決めを待つ点として見せる。
  - 持ち込みの開いた点(6 章)は割り当てのとおり済んだ。
- **ユーザーに見せる点**(どれも待たず、O を止めない): J-6550(勧め: 宣言の Jump が走ったときは Grab を回さず掴みを保つ)、CX8-1(勧め: (c) simulation は動かしだけと文書に)、前からの J-6424、J-6440、J-6485、J-6293、J-6296/J-6313。付録 A の「CP-M7-3 の開いた点」。
- **指揮の持ち物**: J-6537(J-6118 の揺れの 2 度目)、J-944 の揺れの直し(試験がフレームの完了を待つ)、J-6532(Roslyn の結びの溢れ。記録)、凍結の表 3 章の束の行と J-6494 の注。
- **次**: O(概観のモード)。ユーザーの M7 の版への乗り換え(11 章)。
