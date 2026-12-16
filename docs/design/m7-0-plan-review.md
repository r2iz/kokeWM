# CP-M7-0 の Codex の計画の見直しと直し(記録)

- ステータス: 記録(2026-11-07、M7-0 の CP-M7-0)。M7 の計画の第 1 版(`docs/design/m7-plan.md`)と段 4 の凍結の表の案(`docs/design/m7-stage4-freeze.md`)を Codex が見て、束ごとに仕分け、直した。文書だけの作業で、製品のコード、記述子、試験は変えていない。出どころ A(ユーザーの決め(judgment-log の出どころ U)を変える指摘は採らずに、m7-plan 12 章でユーザーに聞く)。
- 範囲: 計画のコミット 007e9863(「M7-0: plan v1, the stage-4 freeze table draft and the P0 results」)。Codex は読むだけの作業木 `target/wt-m7-plan-review`(detached。直しの後に消した)で、計画、凍結の表、P0 の記録(`docs/research/evidence/m7-p0/`)、ADR-032、ADR-022、ADR-027、ADR-021、ADR-014、ADR-031、judgment-log の 62、89.1、93、94 章と、計画が前提にする M6 のコード(`crates/` と `policy/`)を読んだ。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): `target/codex-review/m7-0/CX<n>.md`(答え)、`.err`(実行の記録)、`.exit`、`.pid`、`CX<n>.triage.md`(仕分けの表)。台本は `target/m7/m7-0/m7-0-v2.js`。
- 判断: `docs/design/judgment-log.md` の 94.8(J-5513–J-5550)。
- 略: m7-plan の略(`KC/`、`KU/`、`KG/`、`KP/`、`CS/`、`PROTO`)。`CXn-m` は束 CXn の m 番目の指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 3 つの束 CX1–CX3。どれも 1 回目で終了コード 0(やり直しはない)。Codex は読むだけで、ビルド、試験、スクリプト、ほかのモデルは何も動かしていない。
- **指摘**: 41 件(Codex の重さ: critical 1、major 31、minor 6、注 3)。
- **仕分けの後**: 確か 34、重複 6、取り下げ 1。重複を 1 つに数えた**確かな穴は 36**(critical 1、major 22、minor 13)。major から minor に下げたのは 6 件(CX1-8、CX2-2、CX2-3、CX2-12、CX3-5、CX3-9)、注から minor にしたのは 2 件(CX1-12、CX1-13)。
- **critical**: CX2-1(SPIR-V の interface の型の走査が指数に展開し、rlimit のない検査の子と、親の再検査の両方でメモリが尽きる)。型 ID ごとのメモと総量の上限、子が stdin を読む前に自分の rlimit を掛ける形にした。
- **直し**: ユーザーの決めに触れない 35 の穴は全部、この版の計画と凍結の表に入れた(4 章)。台本の一覧は判定が「確か」のものだけを取り出したので、互いを重複と指した 2 組(CX2-6 と CX3-3、CX2-10 と CX3-6)が両方とも落ちていた。仕分けが確かと認めた穴なので、ここで直した(J-5513)。
- **ユーザーに聞くこと**: 1 つ(CX3-8)。段 3 のホストだけを使うと写しの既定の段ができず、効果は即時、揺れない、概観は開かないままになる。変えずに m7-plan **12 の 15** に書いた(勧め: 既知の違いとして受ける)。答えに依らない試験の行列(凍結の表 6.2)だけは足した。
- **見積り**: 第 1 版の C16 の小計は内訳の和と合わなかった(算術の直しで計 25.6–37.5 週)。見直しで足した仕事を項目ごとに足して **28.5–41 週 + 予備 2–3 週**(推論)。E2 と S3 は E1 の設計の後に見直す。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor / 注) | 仕分けの後(critical / major / minor) | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| CX1 | 窓の効果と物理(波 E と S、4.2–4.5、P0 (1)(4)、C-16 の worker の側の項目) | gpt-6.1-sol、high、fast、read-only | 265,869 | 0 / 10 / 1 / 3 | 0 / 9 / 4 | 13 / 0 / 1 / 0 |
| CX2 | 概観のモードとシェーダ(波 O と G、4.6、4.7、4.10、P0 (2)(3)) | 同上 | 282,232 | 1 / 12 / 1 / 0 | 1 / 7 / 4(重複 2 は major) | 12 / 0 / 0 / 2 |
| CX3 | 契約の段 4 と凍結の表、写しと非常用、ホットリロード、波の分けと関門と見積り(5 章、6–9 章、凍結の表) | 同上 | 282,117 | 0 / 9 / 4 / 0 | 0 / 4 / 5(重複 4 は major 3、minor 1) | 9 / 0 / 0 / 4 |

- 命令(束ごとに 1 つ。台本の写し。`<依頼>` は束ごとの日本語の依頼で、束の名、特に見てほしい点、形を決めた ADR、出どころ U の扱い、M6 のコードと照らすことを書いた):

  ```sh
  (codex exec --skip-git-repo-check --sandbox read-only --cd target/wt-m7-plan-review \
      -m gpt-6.1-sol -c 'service_tier="fast"' "<依頼>" < /dev/null \
      > target/codex-review/m7-0/CX<n>.md 2> target/codex-review/m7-0/CX<n>.err; \
   echo "codex exit $?" > target/codex-review/m7-0/CX<n>.exit) &
  ```

- モデルは `smart-friend-cdx` の skill が名指すもの(codex-cli 0.166.0、gpt-6.1-sol。reasoning effort は既定の high)。
- 束ごとの特に見てほしい点: CX1 は記号の文脈の `Build` が 6 つの組み込みと利用者の効果に足りるか、ばねと Interaction の retarget と起点、閉じる効果の前もっての選び、訳し手と中間形と解き手、C# との意味の差、240 Hz の格子と CPU の予算、wobbly と曲げたデコレーション、同じ見た目の許し、C-16 を波 E の前に置く理由と不変、見積り。CX2 は概観の状態機械を Rust に残す線、lock、VT、ロスト、出力の変化、平面の透視と当たり、SPIR-V の検査の子(順、上限、許しの表、印のないループ、敵意のある入力)、温めと溜め、ロスト、試用中の印と隔離と予算、`ShaderFill`、Slang と dxc がないこと、見積り。CX3 は段 4 が足し算だけか、番号と上限と互換の行列、写しの毒と読み直し、非常用の試験、ホットリロード、持ち物と CP の観点、試験の層、リスク、見積りと暦、ユーザーに聞くべきことの落ち。
- Codex の結び(要約): CX1 は頭で、記号の文脈で `Build` を回す形そのものは成り立つが、第 1 版の契約案は 6 つの組み込みを写す情報と、利用者の効果の中断、Interaction、終わりの情報が足りず、このまま E1 の契約を固めるのは避けるべき、とした。終わりで、C16 を E2 の前に置く理由は公開の道の 5–7 ms のままでは E と S の共通の予算を測れないこと、と結んだ。CX2 は頭で、実装に進む前に直しが要り、特に検査の子の資源の上限、正規化した SPIR-V の写しの形、概観の宣言で表せる情報、作りの途中のロストを先に詰めるべき、とした。終わりで、Slang と dxc がないことは欠陥に数えず(確かめたのは GLSL と glslang の HLSL だけと分けて書くこと)、出どころ U の境(J-3449、J-3450、J-3451、J-3454、J-3455、J-5125)を保つこと、12 の 10 と 11 を U の決定を置き換える根拠にしないこと、と結んだ。CX3 は頭で、段 4 の番号の足しはおおむね段 3 の凍結と合う(`Command` 20–24、`Event` 14–15、`FromPolicy` 7 は衝突なし、102–199 の予約と段 4 の接続だけの厳しさは足し算の方針どおり)が、宣言の差し替え、写し、非同期の検査、退避の規則に実装の前に埋めるべき穴がある、とした。最後の見積りの指摘では、週を工数の和と書き、暦は通しの経過時間からの外挿と明記するよう求めた。

## 2. 仕分けの規則

- どの指摘も、引かれた行を 007e9863 の文書と M6 のコードと記録で読んで確かめた(束ごとの仕分け手。読むだけ。ビルドも試験も回していない)。判定は 確か / 推測のまま / 取り下げ / 重複(計画の記録した限り、judgment-log 94 章、ほかの束の指摘と同じなら、どれかを書く)。
- 重さ: **critical** は、普通に作ると利用者のデスクトップかコンポジタを落とすもの。**major** は、案のとおり作ると普通の使い方で間違った振る舞いになるもの、資源が縛られないもの、段 4 の凍結の前に決めないと意味か wire が決まらないもの。**minor** は、一時的なもの、局所の順、試験の作りや持ち物の境、見積り。
- ユーザーの決め(出どころ U)を変える、凍った面(段 2 と段 3)を広げる、ダウンロードか Smithay の上げが要る直しには `user_decision` を立て、採らずに 12 章に残す。段 4 はまだ案なので、段 4 の形を変える直しはエージェントが決めてよい(足し算だけの原則は保つ)。

## 3. 仕分けの表

### CX1(窓の効果と物理、C-16 の worker の側)

| ID | Codex | 判定 | 重さ | 指摘(要約) | この版の直し | J |
|---|---|---|---|---|---|---|
| CX1-1 | major | 確か | major | `stands_for` だけでは段 2・3 の `AnimationSpec` の長さ、曲線、params が宣言の効果に届かない。squeeze の行き先、crossfade の旧矩形、開く/閉じるの向きもない | 4.4 に開始の文脈の表、凍結の表 1.2 に `EffectSymbol` 22–29 と `animation_from_trigger`。squeeze の行き先は始めの記号 `TARGET_*`。`stands_for` は文脈に写す | J-5514 |
| CX1-2 | major | 確か | major | 値ごとの koke-ui の `Transition` は `Anim<Look>::continuing` と同じにならない(速度 0 で `Anim::new`)。値は配列の位置でしか見分けない | 安定した channel(`EffectChannel`、`EffectLook`)と `StartMode::{Fresh, Carry}`、koke-ui の `Transition` に carry の入口。同じ channel だけ引き継ぐ | J-5515 |
| CX1-3 | major | 確か | major | Interaction の読みが放した後のばねに結ばれず、決定 4 の Delay と Then がない。動かす値のない続く効果はすぐ終わる | `EffectBinding { channel, binding }`、Held → Returning → Done、掴んでいる間は終わらない、`EffectSegments`(M6 の `UiSegment` の形) | J-5516 |
| CX1-4 | major | 確か | major | 休む矩形から一様の 512 px の `Reach` は slide、遠い起点、行き先への squeeze を壊す | 効果の `reach` は Rust の持つ始めと終わりの矩形の包みからの足し。simulation は局所のまま | J-5517 |
| CX1-5 | major | 確か | major | token ごとの押しの記録では OPEN の始めに起点が届かない(map を待つ道で落ち、map の後の activation は遅い) | 起点を窓と map の世代に結び OPEN の始めに 1 回採る。記録を数と期限で縛り、seat、入力の種類、クライアントを照らす | J-5518 |
| CX1-6 | major | 確か | major | 「i32 を f64 で正確に運ぶ」では wrapping、Round の丸め、select の NaN、subnormal と畳みが決まらない | 型つきの演算の意味の表を E0 の完了条件に(`RoundEven` と `RoundAway` を分ける、select は取った側だけ、流しを畳みと C# の参照でも) | J-5519 |
| CX1-7 | major | 確か | major | simulation の入口の要否が計画と凍結の表で食い違い、wobbly の速度は 15 ms の歩みごとで静止の閾が約 66.7 倍ゆるい | 1 つの入口の表(省けるのは drag、resize、scale、jump は init の回し直し)、`SimulationMesh.velocity_unit`、強いた休みは init で全部戻す | J-5520 |
| CX1-8 | major | 確か | minor(下げた) | プログラムごとの上限と後からの見張りでは、C16、E、S、O を合わせて 868 µs に収まる保証がない | 4.11 に共通の残りと波ごとの割り当て(推論)、窓をまたぐ追いつきの上限、合わせた release の測り。CX3-7 を合わせた | J-5521 |
| CX1-9 | major | 確か | major | C16 が worker の待ちが満ちたときと起きないときの主のループのレイアウトを無視し、C16-1 の「64 窓が TIMEOUT の内」は 1 本の worker の数と矛盾 | 大きな木は主のループで組まない(次のループで求め直し、非常の枠)、安全な revision を期限までに。C16-1 の L2 を改め、C16-6 に場合を足した | J-5522 |
| CX1-10 | major | 確か | major | worker の用意した FLIP と retarget は token だけでは照らせない(別の lane の公開の後に誤る) | `base_revision` と `measure_epoch`、違えば捨てて求め直す、ばねは公開のときに主で sample、lane をまたぐ試験 | J-5523 |
| CX1-11 | minor | 確か(暦の部分は計画の記録した限りと重複) | minor | C16 の内訳の和 1.85–3.0 と小計 1.75–2.5 が合わない。暦が未決の設計を入れていない | C16 を内訳の和に、見直しの仕事を足して 28.5–41 週。E2 と S3 は E1 の設計の後。CX3-12 を合わせた | J-5524 |
| CX1-12 | 注 | 確か | minor | 同じ見た目の関門の中断は開く途中の閉じるだけで、直した模型を通らない | 7 章の関門に中断の筋書き、許しは連続の値にだけ。自動の L2 | J-5525 |
| CX1-13 | 注 | 確か | minor | 「Smithay が buffer を放す前」を閉じる効果の E3 の不変にすべき | 閉じる commit で revision、fallback、画像を固め、その後は待たない。途中のホットリロードの L2 | J-5526 |
| CX1-14 | 注 | 取り下げ(計画のとおり) | — | 曲げたデコレーションの使い回しと C16 を E2 の前に置く理由 | 直しなし(Codex も追認) | — |

### CX2(概観のモードとシェーダ)

| ID | Codex | 判定 | 重さ | 指摘(要約) | この版の直し | J |
|---|---|---|---|---|---|---|
| CX2-1 | critical | 確か | critical | 型の展開が指数的になり、rlimit のない検査の子と親の再検査の両方でメモリが尽きる(`spirv_iface` の `layout_of` はメモも総量もない) | 型 ID ごとのメモ、訪問 4,096 か累計の offset 256 で `FORM`、子が stdin の前に自分の rlimit、同時の子と待ちと出力の上限、16 段の共有の型の関門 | J-5527 |
| CX2-2 | major | 確か | minor(下げた) | 前段の interface 検査に M6 の check を使うと R2S が変えるはずの HLSL の `Texture2D` と `SamplerState` を先に断る | 前段は R2S で変わらない検べだけ、interface と `check_pair` は R2S の後(子と親) | J-5528 |
| CX2-3 | major | 確か | minor(下げた) | `DemoteToHelperInvocation` を許すのにデバイスの feature を有効にしていない | `shaderDemoteToHelperInvocation` を有効に(helper も同じ組)、許しの表に feature の列、validation の試験 | J-5529 |
| CX2-4 | major | 確か | major | 主のループで `FAIL_ON` で溜めを照会すると、当たりでも P0 の数で 868 µs を越える | 主のループは worker の作った表を引くだけ(照会もしない)。J-5465 を改めた。温かい当たりの関門 | J-5530 |
| CX2-5 | major | 確か | major | worker でパイプラインを作っている途中のロストで、旧デバイスの放し方が決まっていない | 生の handle と epoch で返して主が包む、受付を止め作り途中を待ち、旧 epoch の結果は主で旧デバイスの前に壊す。4 点の試験 | J-5531 |
| CX2-6 | major | 重複(CX3-3) | major | 写しに正規化の語を `DeclareShader` として置くと鍵の検算が合わない | CX3-3 と一緒に直した(下) | J-5532 |
| CX2-7 | major | 確か | major | `OverviewNode` は 3×3 の homography だけで「奥から並べる」の拠り所がない | `OverviewNode.depth = 7`、画家のアルゴリズム、深さのバッファなし、明るさは `tint` の出力 | J-5533 |
| CX2-8 | major | 確か | major | 概観に項目ごとの動かす値がなく、expo のセルの明るさの retarget を再現できない | `OverviewValue`(モード 8、項目 4)、安定した ID で継ぐ、`IrSymbol.overview_value`、O4 の筋書き | J-5534 |
| CX2-9 | major | 確か | major | `ends_on_output_change` と試用中の印の写しが、宣言できる組を閉じていない | フラグを外して Rust が導く、試用中の印と予算は導いた描きの道の全部の門 | J-5535 |
| CX2-10 | major | 重複(CX3-6) | major | Custom の返事に開いた回の ID がなく、古い返事が次に開いたモードに当たる | CX3-6 と一緒に直した(下)。CX2 の側の足し(期限と取り消し)も入れた | J-5536 |
| CX2-11 | major | 確か | major | 上限がプログラムか効果ごとにしかなく、概観の展開と `ShaderFill` の描きの総量を縛らない | 展開した後の総費用(案 65,536)、`overview_total_cost`、利用者のシェーダの予算を効果と `ShaderFill` で共通に | J-5537 |
| CX2-12 | major | 確か | minor(下げた) | 今の `TrialEffect` の形のまま `User(hash)` を足しても次の起動で読み戻せない | `enum TrialKey { Builtin, User }`、settle で宣言の前に隔離、kokectl、G5 の再起動の関門 | J-5538 |
| CX2-13 | major | 確か | major | `ShaderFill` の溜めの単位と失効がなく、同じ窓の 2 つの塗りで誤る | (窓、ノードの構造 ID)と内容の鍵、失効、fallback、放し。G6 の関門 | J-5539 |
| CX2-14 | minor | 確か | minor | R2S の後のループの検べだけでは「印のないループは断る」と言い切れない | 「R2S の出力にループが残るもの」を断ると書き、利用者の文書に | J-5540 |

### CX3(段 4、写し、ホットリロード、波と見積り)

| ID | Codex | 判定 | 重さ | 指摘(要約) | この版の直し | J |
|---|---|---|---|---|---|---|
| CX3-1 | major | 確か | major | Reset の束で断った ID の「前の宣言を保つ」が M6 の当て方では成り立たない | 候補の組を作り、断った ID は束の前の宣言を戻して一度に公開。段 3 の UI の Reset は M6 のまま | J-5541 |
| CX3-2 | major | 確か | major | 検査は worker の子で非同期なのに、検査中の鍵を名指す直後の `DeclareEffect` の扱いがない | Absent / Checking / Ready / Rejected、検査中も知っている鍵、`UNKNOWN_SHADER` は届いていない鍵だけ。検査を手で止める L2 | J-5542 |
| CX3-3 | major | 重複(CX2-6) | major | 鍵は入力の語のハッシュ、写しは R2S の出力の語(M6 の写しは内容から鍵を検算する) | 写しの形を wire と分け、元の鍵、ABI、kind、出力の語、その sha256。参照と印と隔離は元の鍵。G1/G5 の関門 | J-5532 |
| CX3-4 | major | 確か | major | 段 4 の写しが自分だけで戻せない(画像が入らず、既定の段が組として参照の閉じを見ない) | 各段はそれだけで戻せる単位、`DeclareImage` を中身に、既定の段は組の参照の閉じを見る | J-5543 |
| CX3-5 | major | 確か | minor(下げた) | 通常のホットリロードと、退避、GiveUp、段の下げで、開いている利用者の概観の扱いが分かれていない | 保存と短い切断は世代を保ち、退避と段の下げでは宣言のモードを即時に終える。CP-M7-4 の L2 | J-5544 |
| CX3-6 | major | 重複(CX2-10) | major | `OverviewCommand` に開いた回と求めの識別がなく、`choose` の添え字の意味もない | instance と求めの番号を往復させ 1 回だけ当てる、`choose` は Custom の時の対象。期限と取り消し | J-5536 |
| CX3-7 | major | 重複(CX1-8) | major | 868 µs を C16、E、S、O が分けるのに、関門は波ごとの単独だけ | CX1-8 と一緒に直した(共通の残り、打ち切れる単位、合わせた測り、8 章の行) | J-5521 |
| CX3-8 | major | 確か | major | 互換の行列が写しの既定の段があることを前提にしている。段 3 のホストだけでは写しが作られない | **ユーザーに聞く**(12 の 15)。答えに依らない試験の行列(凍結の表 6.2)は足した | J-5545 |
| CX3-9 | major | 確か(凍結の表 7 章の 2 が一部を覆う) | minor(下げた) | 12 の 9–14 は「答えまで勧めで進める」だけで、U に触れる採否を確定する関門がない | 12 章の注、F と CP-M7-R に確定の関門、凍結の表 7 章の 11 | J-5546 |
| CX3-10 | minor | 確か | minor | 上限の表に `Commands` 全体の 1 MiB の枠が抜けている | 凍結の表 1.7 に行、7 章の 4 の材料、見本 13 と E1 の試験 | J-5547 |
| CX3-11 | minor | 確か | minor | wire の見本 3 が koke-policy では検べない中間形の費用を `INVALID` と期待している | 4 章に「検べる層」の列、見本 3 を層ごとに | J-5548 |
| CX3-12 | minor | 重複(CX1-11) | minor | C16 の和と小計の食い違い。週と暦の意味 | CX1-11 と一緒に直した(週は工数の和、暦は通しの外挿と明記) | J-5524 |
| CX3-13 | minor | 確か | minor | K が専有する `TierGate` が E1 の SDK の持ち物と重なり、G1 と G4 が `KC/app/shaders/` を共有する | `TierGate.cs` は K だけ、`KC/app/shaders/` は G1 と G4 のファイルに分ける。CP-M7-2 と CP-M7-5 の観点 | J-5549 |

## 4. 変えたこと

- **m7-plan**: 頭の状態と判断の行、頭の記録「M7-0: Codex の計画の見直し」(変えた 9 つ)、0 章の見積り、1.2 の範囲の行、3 章の 10、4.1(koke-ui の carry の入口、`KC/app/shaders` の分け)、4.2(`stands_for` の写し、12 の 15)、4.3(Round の 2 つ、subnormal の流し、型つきの演算の意味の表)、4.4(開始の文脈、channel と Fresh / Carry、段の順の動き、Interaction、squeeze の行き先、終わり、`Reach`、起点、閉じる commit)、4.5(入口の表、速度の単位、強いた休み、格子)、4.6(出力の変化の導き、深さ、動かす値、総費用、Custom の往復、描きの道の門、退避)、4.7(子の rlimit と上限、検べの順、型の走査、ループの文、demote の feature、写しの形、シェーダの状態、主のループは照会しない、作りの途中のロスト、共通の予算、`TrialKey`)、4.8(写しの中身と単位、12 の 15)、4.9(Reset の当て方、世代の保ち)、4.10(ロストと `ShaderFill` の行)、4.11(割り当て、追いつきの上限、合わせた測り)、5 章(Custom の行、`UNKNOWN_SHADER`、1 MiB の枠)、6 章(持ち物、CP-M7-0 の済み、E1 の前と C16 の中で決めること、C16-1、C16-5、C16-6、E0–E5、S3、O1–O4、G1、G4–G6、F、S12、R、CP-M7-2–5 の観点)、7 章(中断の筋書き、L1、L2、L3)、8 章(リスクの 4 行)、9 章(列「CP-M7-0 の後」、週と暦の意味)、10 章、12 章(U に触れる問いの注と 15)、13 章。
- **m7-stage4-freeze**: 頭に CP-M7-0 の行。1.2(`IrSymbol.overview_value`、`EffectSymbol` 22–29、`TARGET_*` と `SQUEEZE` の注、`EffectValue` の channel と `motion` の oneof(`animation_from_trigger`、`EffectSegments`)、`EffectChannel`、`EffectLook`、`EffectSegment(s)`、`EffectBinding`、`reach` の読み替え、`stands_for` の注と下の注)、1.3(`velocity_unit`、入口の表、規則)、1.4(`OverviewNode.depth`、`OverviewValue`、`ends_on_output_change` を外した、`mode_values` と `item_values`、`OverviewCommand` の instance と番号と `choose` の Empty、`OverviewCustom` の instance と番号、下の注)、1.5(`animated` の注、シェーダの状態、写しの形、`ShaderFill` の溜め)、1.6(`UNKNOWN_SHADER` の意味、`EffectLook`)、1.7(段の列、binding、総費用、動かす値、`Reach` の 2 行、`velocity_unit`、型の走査、検査の子、共通の描きの予算、`Commands` の 1 MiB、起点の記録、`overview_total_cost`)、2 章(効果の源、概観、Welcome の行)、3 章(列「走っているもの」、当て方、保存と短い切断の行、退避の行)、4 章(列「検べる層」、見本 3 の分け、見本 13)、6.2(state の始めごとの行、(iv))、7 章(4 の注、11、12)。
- **judgment-log**: 94.8(J-5513–J-5550)、改めた 16 の項(J-5377、J-5385、J-5386、J-5387、J-5394、J-5401、J-5408、J-5446、J-5447、J-5457、J-5464、J-5465、J-5496、J-5498、J-5503、J-5505)の印と、変更の記録の 9 行。
- **ADR-032**: 頭に CP-M7-0 の注(決定は変えていない)。**ADR-027**: M7 の追記の 4(概観)に、出力の変化で終わるかは Rust が導くという注。
- **P0 の記録**: P0-2(子そのものの rlimit と共有の型は試していない、検べの順)と P0-3(当たりの数も 868 µs を越える、作りの途中のロストは確かめていない)に注。
- **handoff.md**: 走っている作業の節(CP-M7-0 の済み)と、ユーザーの番に 12 の 15。

## 5. ユーザーに聞くこと

- **12 の 15**(CX3-8。J-5545): 段 3 のホストだけのときの効果と概観。(a) 既知の違いとして受ける(段 3 のホストだけのときは非常用の動きが続く)、(b) 既定のパッケージの生成した宣言を kokeWM が既定の段の種として持つ(12 の 6、12 の 13、ADR-032 決定 13 に触れる)。**勧め: (a)**。配るホストは段 4 で、段 3 のホストだけの組は互換の端。(b) は 12 の 13 の最初の起動の違いも消すので、そちらも変えたければ (b)。答えまで (a) で進める。
- 前からの問い(12 の 9–14)は変わらない。CP-M7-0 で、U に触れる問い(9、10、11、13、15)は選び直せる形の実装と試作までは勧めで進め、採る振る舞い、parity の例外、段 4 の凍結への反映は答えを記録してから確定すると決めた(J-5546)。

## 6. 後に回すこと

- 推論の値はどれも各波で測って決める: 子の rlimit と検査の上限(G1)、型の走査の総量(G1)、主のループの割り当て(C16 の後)、概観の総費用(O1)、描きの共通の予算の重み(G0)、起点の記録の数(E3)。
- E2 と S3 の見積りは、E1 の前に決める開始の文脈、channel、Interaction と順の動き(CX1-1–3)の後に見直す(CX1-11)。
- 凍結の表 7 章の 1(記号の名の形)、4(`continues`)、11(U の答え)、12(`OverviewBody` の 6 の予約)は凍結の候補の前に。

## 7. 作業木

- 読むだけの作業木 `target/wt-m7-plan-review`(007e9863)は、直しのコミットの前に `git worktree remove` で消した。Codex の答えと仕分けの表は git の外の `target/codex-review/m7-0/` に残る。
