# CP-M6-4 の Codex の見直しと決め(1 回目と 2 回目の記録)

- ステータス: 記録(2026-10-30、CP-M6-4 の 1 回目の統合の時点)。波 4a、minor の束 FX4、波 4a の監査の直しの見直し。ブランチ `m3` の d5ca51d1 の木。出どころは、仕分けと直しと統合の決めが A。ユーザーの決めに当たる指摘はない。
- 2 回に分けた(CP-M6-2 と同じ形。handoff.md の 21): **1 回目**(この記録)は 1d75f7b..d5ca51d1(コミット「FX4: the CP-M6-3 minors and wave 3c leftovers」、「M6 wave 4a: …」、「Wave 4a audit: …」)を波 4b と並べて見た。**2 回目**は波 4b(judgment-log 82 章のコミット)を 4b の後に見る。注(2026-11-05): 2 回目は済んだ(下の「2 回目」の部、12–22 章。judgment-log 85 章)。
- 範囲: 束 H1 はスクリーンショットの状態機械と覆いと入力の持ち方(X1)と監査の直し(`KC/app/screenshot*`、`crates/koke-dbus`、`KC/app/tty.rs`、`KC/app/runtime.rs`)、束 H2 はキャプチャ中の印と直接スキャンアウトの止め(X5)と G4-4(`KC/app/capture*`、`KR/plan.rs`、`KC/app/windows.rs`、`KC/elements/scene.rs`、`KC/output`、`KC/app/config`)、束 H3 はカーソルの宣言の解決(C2、おまけ)と面の方針の表と `FrameFacts`(`KC/app/cursor*`、`KC/output/planes*`、`docs/design/m5a-tables.md`)、束 H4 は段 3 の凍結の候補と互換の行列(K5)と SDK の `AnswerDropped`(`proto`、`frozen`、`crates/koke-policy`、`KC/app/policy*`、`CS/Koke.Policy.Sdk`、`CS/Koke.Policy.Host`、`CS/Koke.Policy.Tests`、e2e `nested_stages.rs`、ADR-022)、束 H5 は kokectl の toplevel と workspace(I4)とぼかしの効果の事象と FX4 の UI の直し(`crates/kokectl`、`KC/app/ipc*`、`crates/koke-ipc`、`data/man`、`data/completions`、`KC/app/ui`、`KC/elements/ui`、`crates/koke-ui`)。
- 同じ時に、波 4b の 7 人の作業者(X32、X4、C34、C5、F1、F2、UQ)を並べて回した。波 4b は 1 つ目のコミット(judgment-log 82 章)、この CP の直しは 2 つ目のコミット(83 章)。直しの作業者の木は d5ca51d1 で、4b の物は見ていない。重複の指摘(4a の統合が 4b に回した J-4586、J-4654 など)は 4b の作業者が直した。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m6-4a/{H1,…,H5}.md`(と `.err`、`.exit`、`.pid`。API の誤りで止まる前の回は `H1.prev.*`、`H2.prev1.*`–`H5.prev1.*`)、直しの patch と報告と赤 `target/m6/cp4a-fix/`(`H3.patch`、`H4.patch`、`red/H3/`、`red/H4/`、`H3-logs/`、`H3-verify-logs/`、`H4-logs/`、`H4-verify-logs/`)、統合の記録 `target/m6/integ-4b/`。
- 判断: `docs/design/judgment-log.md` の 83 章(J-4836–J-4848。作業者の仮の番号を統合で割り直した。この記録は「83 章の J-xxxx」と章を添えて引く)。
- 略: m6-plan の略(`KC/` = `crates/kokewm-core/src/`、`KR/` = `crates/koke-render/src/`、`CS/` = `policy/`、`PROTO`)。`H1-n` は束 H1 の n 番目の指摘、`H4-C1` と `H5-C1` は持ち越しの項(前の CP が残したもの)、`H5-P1` は前の回だけが出した指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 5 つの束(gpt-6.1-sol、medium、read-only)。1 回目の回が API の誤り(2026-10-29 23:48 の 403)で止まり、同じ Run ID で回し直した。5 つとも回し直しで終了コード 0。stderr の誤りは起動の時の MCP の接続(127.0.0.1:42069)の行だけで、見直しに関わらない。Codex は読むだけで、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。前の回の答え(`*.prev*`)も仕分けで読んだ。
- **指摘**: 最後の回で 13 件(Codex の重さ: critical 0、major 8、minor 5)と注 1 件(H3-3)。前の回だけが出したもの 2 件(H4-C1 として決めた J-4629 の古い宣言の上書き、H5-P1 のフェードの予算)と、持ち越しの項 1 件(H5-C1。81 章の J-4647、J-4650)を表に足して、17 行。
- **仕分けの後**: 確か 12(H1-3 は一部が重複、H2-2 は半分を取り下げ)、重複 5(H1-1、H1-2、H1-4、H2-1 は 81.6 の J-4654、J-4655 が 4b に回したもの、H3-3 は J-4653 と J-4655 の C34 の e2e)、取り下げ 0。**critical 0**、**major 5**(H1-1(重複)、H2-1(重複)、H3-1、H3-2、H4-1)、**minor 12**。下げたのは H1-2、H1-3、H4-C1、H5-1(major → minor)。83 章の J-4845。
- **確かな major**: どれもこの CP の統合で閉じた(3 の 50)。H3-1 と H3-2 は直しの作業者 H3、H4-1 は直しの作業者 H4 が試験が先で直し、見直し手が軽く見直し、確かめ手が壊れる筋道を試験で確かめた(H3 の確かめ手は直しが入れた後戻りを 1 つ見つけて直した: 83 章の J-4839)。重複の H1-1 と H2-1(J-4586、J-4665)は 4b の X32 が覆いを scanout だけの形に移して閉じた(82.2 の J-4699)。
- **minor**: 重複の H1-2 と H1-4 は 4b の X32 が直した(82.2 の J-4706、J-4705)。残りは CP-M6-4 の 2 回目に並べる minor の束と、全部の e2e の段と S11 へ、試験が先で(9 章。83 章の J-4846)。
- **ユーザーの決め**: どの直しもユーザーの決めを変えない。ユーザーの決めに触れる指摘はない(10 章。83 章の J-4847)。
- **次**: CP-M6-4 の 2 回目(波 4b の見直し)、全部の e2e、2 時間の soak、S11。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| H1 | スクリーンショットの状態機械と覆いと入力の持ち方(X1)と監査の直し | gpt-6.1-sol、medium、read-only | 146,564 | 0 / 3 / 1 | 0 / 1 / 3 | 1 / 0 / 0 / 3 |
| H2 | キャプチャ中の印と直接スキャンアウトの止め(X5)と G4-4 | gpt-6.1-sol、medium、read-only | 139,307 | 0 / 1 / 1 | 0 / 1 / 1 | 1 / 0 / 0 / 1 |
| H3 | カーソルの宣言の解決(C2、おまけ)と面の方針の表と `FrameFacts` | gpt-6.1-sol、medium、read-only | 132,790 | 0 / 2 / 0(注 1) | 0 / 2 / 1 | 2 / 0 / 0 / 1 |
| H4 | 段 3 の凍結の候補と互換の行列(K5)と SDK の `AnswerDropped` | gpt-6.1-sol、medium、read-only | 187,031 | 0 / 1 / 1(前の回の major 1) | 0 / 1 / 2 | 3 / 0 / 0 / 0 |
| H5 | kokectl の toplevel と workspace(I4)とぼかしの効果の事象と FX4 の UI の直し | gpt-6.1-sol、medium、read-only | 172,733 | 0 / 1 / 2(前の回の 1、持ち越し 1) | 0 / 0 / 5 | 5 / 0 / 0 / 0 |

- 仕分けは、束ごとの確かめ役が引かれた行を d5ca51d1 の木で読み直して確かめた(`git show d5ca51d1:…` で読むだけ。ビルドと試験はしていない)。H1 の答えの頭の 1 行(m6-plan の 9 行目の写し)と H5 の頭の grep の 1 行は、Codex の調べの出力が混じったもので、見直しに関わらない。
- 下の 3–7 章の表は仕分けの表のまま(束ごとに列の形が少し違う)。

## 2. 仕分けの規則

- 重さは 65 章の J-3536 と同じ: **critical** は普通の入力で kokeWM が落ちうるもの、**major** は案のとおり作ると普通の使い方で間違うもの、資源が縛られないもの、凍結の前に決めないと意味が決まらないもの。**minor** は普通の構成で届かないもの、試験だけが足りないもの、ラベルと記録の問題。
- 閉じる動きの間だけで取り直しが利くもの(H1-2)、本番の継ぎ目が 1 行で L0 が全部の組を見ている競りの試験の穴(H1-3)、二つの稀な事が重なったときだけ起き次の変化で多くは直るもの(H4-C1)、偶然に座標がそろったときだけ起きるもの(H5-1)は minor に下げた。
- 4a の統合が 4b や CP-M6-4 に回して記録したもの(81.6 の J-4654、J-4655)と同じ欠陥は重複とし、4b の持ち主の直しを答えとした。
- ユーザーの決めを変える決めはしない。
- 確かな critical と major が開いている間は、それに依る次の波を始めない(3 の 50)。この CP では直しの作業者を波 4b の作業者と並べ、直しを同じ統合の 2 つ目のコミットにした。

## 3. 束 H1(スクリーンショットの状態機械と覆いと入力の持ち方)

- Codex は major 3 件、minor 1 件(critical なし)。前の完全な回(`H1.prev.*`)も同じ 4 件。4 件とも d5ca51d1 のコードで照らし、どれも確か。H1-1、H1-2、H1-4 は記録と行き先があるので重複(J-4586、J-4665、J-4655 の CP-M6-4 の項と 4b の X32、J-4654 (2) と J-4655 の 4b の項)。H1-3 は一部だけ新しい: デバイスロストの入口の半分は J-4655 の CP-M6-4 の項と G3-6(4b)で重複、書き手のスレッドと中止を競らせる L2 の半分が新しい。重さは H1-2 と H1-3 を major → minor。ユーザーの決め(U)に触れる指摘はない。

| ID | Codex | 判定後 | 判定 | 要旨 | 根拠・振り先 |
|---|---|---|---|---|---|
| H1-1 | major | major | 重複 | pick が Active の間、覆いが `SceneSnapshot.overlays` に入る。同じ場面を符号化する ScreenCast、image-copy、普通の Shell.Screenshot に覆いが写り、4.6 に反する | windows.rs の scene_at で確かめた。overlays を入れた後に capture_plan を組む。scanout だけに描く道(`ScanoutShapeElement`/`draw_on_scanout`)は印にしか使われていない。J-4586、J-4665 に記録済みで、J-4655 で CP-M6-4 に回し、4b の X32(J-4586、C-14)の持ち場。移しても直接スキャンアウトを止めること、カーソルの下にあること、出し入れが damage になることを保つ。**4b で閉じた**(82.2 の J-4699、J-4700) |
| H1-2 | major | minor(下げた) | 重複 | 概観が Closing の間に押した Escape と右クリックが概観に落ち、cancel_overview が何もしないので取り消しが失われる。経路を変えるだけでは直らず、`active_pick()` で弾く条件も変える必要がある | input.rs、overview.rs:249、machine.rs:131 で確かめた。J-4654 (2) に記録済み(押し直せば取り消せる)で、J-4655 で 4b(X32/X3)に回した。閉じる動きの間だけで、取り直しが利くので minor。**Escape は 4b で閉じた**(82.2 の J-4706: 鍵の router が開いた pick に先に渡す)。閉じる動きの間の右クリックは pick が `Active` になるまで pick に届かない(`screenshot_pressed` は `active_pick()` を見る)ので、9 章で確かめる |
| H1-3 | major | minor(下げた) | 確か(一部は重複) | Producing の間の中止の L2 は読み戻しの前で中止しており、書き手のスレッド(write_screenshot)と中止の競りを確かめていない。試験の doc の「読み戻したものを捨てる」は言い過ぎ | pick_tests.rs:133 の producing() は FakeCaptureDrawer で読み戻しを済ませていない。競りは L0(OnceAnswer/PictureAnswer::deliver)で全ての組を見ていて、本番の継ぎ目は 1 行なので不具合は見当たらない。直し: 読み戻しを済ませてから中止する形に改め、cfg(test) の同期点で両方の順を確かめ、C-27 の注の試験名を正す。デバイス喪失の入口は J-4655 の CP-M6-4 の項と G3-6(4b)で、そこは重複(4b の X32 の `a_rebuild_cancels_an_open_pick` と UQ の G3-6 の L2 が果たした)。**後に回す**(9 章) |
| H1-4 | minor | minor | 重複 | VT を離れた後に来た D-Bus の pick を受けてしまい、何も見えないまま入力を取り、期限なしで待つ | pick.rs:47、tty.rs:780 で確かめた。J-4654 (2) に記録済み(begin_pick が Failed で断る形を推す)で、J-4655 で 4b に回した。消灯と VT 不在を混ぜないという Codex の注は 4b の作業者に渡す。**4b で閉じた**(82.2 の J-4705。どの出力も点いていない間はすぐ `Failed`。全部の出力の消灯も同じ扱いにした) |

## 4. 束 H2(キャプチャ中の印と直接スキャンアウトの止め)

- Codex は major 1 件、minor 1 件(critical なし)。前の回(`H2.prev1`)も同じ 2 件。major は Codex 自身が既知の開いた項(J-4586、J-4665)と書いたもので、4b の X32 の持ち分の重複。minor は半分だけ当たる: 公開の `EncodeDamage::Partial` は encode の矩形の重なりを禁じていないので重なる半分は確か、形の damage が重なる半分は ops.rs:524 が混ぜる操作の damage の重なりを禁じているので取り下げ。

| ID | Codex の重さ | 重さ | 判定 | 中身 | 場所 | 扱い |
|---|---|---|---|---|---|---|
| H2-1 | major | major(そのまま) | 重複 | pick が Active の間、覆い(黒、α0.4)が同じ出力の ScreenCast／image-copy／普通の Screenshot に入る。4.6「キャプチャの中身に覆いを入れない」に反する | windows.rs:608、cover.rs:33、capture.rs:655 | d5ca51d1 で確かめた。既知の J-4586／J-4665 で、J-4655 は CP-M6-4 の項に置いた。4b の X32(覆い、J-4586)の持ち分で重複。Codex の言う「カーソルのタイルは背景込み」も確か(cursor_pass は場面をそのまま写してからカーソルを描き、scanout の順は encode → タイル → scanout の形)。覆いをタイルの前に描くとカーソルの周りが抜け、後に描くとカーソルまで暗くなる。**4b で閉じた**(82.2 の J-4699: 覆いを scanout だけの形に)。カーソルとの順は X32 の確かめ手が開いたまま記録した(82.2 の J-4721: 合成したカーソルは覆いの下になる)。9 章 |
| H2-2 | minor | minor(そのまま) | 確か(半分は取り下げ) | EncodeDamage::Partial の矩形が重なると、scanout の形を同じ画素に 2 回混ぜ、縁が濃くなる(被覆 0.5 → 0.75)。draw_on_scanout の doc の「自分の上には混ぜない」に反する | plan.rs:1408–1414(scanout_pass の within)、frame.rs:25、frame.rs:186 | 合成器の道は damage を重ねないので、公開 API からだけ起きる。4b の持ち主はなく、前の CP の見直しにもない。試験を先に: Partial(vec![r, r])、r を重なる 2 つに分けたもの、Partial(vec![r]) で、丸の scissor の面積と画素が一致することを見る。直し: scanout_pass の頭で encode の矩形を一度だけ Rect::subtract で重ならないようにする。**後に回す**(9 章) |

- Codex が問題なしとした所(印の scanout とキャプチャの分け、flush の途中で最後のキャプチャが終わったときの再起床、設定、直接スキャンアウトの止めと戻し、`kokectl events` の capture の共通の数え、G4-4 の色付きの Texture／Plane の分かれ)は確かめていない。`nested_capture_indicator` は 4b の F1 が書いた(82.5。J-4572)。

## 5. 束 H3(カーソルの宣言の解決)

- Codex は major 2 件と注 1 件(critical なし)。前の回(`H3.prev1`)も同じ major 2 件。2 件ともコードを読んで確かめた。どちらも J-4655、J-4653、cp-m6-0..3 の見直しには置かれていない。J-4653 の未結線(`Held::take` の `cursors: _`)のため d5ca51d1 の本番からはまだ届かないが、4b の C34 が結線するので、結線の前に直す。2 件とも直す場所は `policy_cursor_shown` の 1 か所にまとまる(今の hit を 1 回だけ取り、窓・hover・守る形の判定をすべてそこから求める)。重さは 2 件とも Codex の major のまま。user_decision はどれも false(J-4594、J-4595、J-4597 は出所 A)。

| ID | Codex | 判定 | 重さ | 内容 | 場所 | 直し(試験が先) | ユーザー判断 |
|---|---|---|---|---|---|---|---|
| H3-1 | major | 確か | major(変えない) | 普通のタイトルバーやボタンの上でも override が Some(Default) になるため、REPLACE が必ず落ちる。hover の REPLACE はどこでも出ず、窓や全体の REPLACE もデコレーションの上で消える。J-4597 が守るつもりだったのは grab と辺の形だけ | cursor.rs:356、input/pointer.rs:381、decoration.rs:423 | 実際のポインタの経路の L2 を先に書く。ノードの上では REPLACE が出て(赤)、辺と grab の間は出ないこと(緑)。直しは、守る条件を `interactive.cursor().is_some()` か辺の hit に狭めること。hit は 1 回だけ取る。**直した**(8 章) | なし(J-4597 は出所 A) |
| H3-2 | major | 確か | major(変えない) | hover の scope を、キャッシュした ui.hovered から読む。ポインタを動かさずに窓を動かすと、refresh_pointer はフォーカスが None のまま変わらないので move_to を呼ばず、古い hover の宣言が勝つ。別の窓の飾りが下に来ると scope が混ざる | cursor.rs:333/341、ui/drive.rs:422、input/pointer.rs:455、arrange.rs:480 | ポインタを固定したままポリシーの Move をする L2 を先に書く。全体の宣言に戻ることと、別の slot に替わることを確かめる。直しは、現在の hit から `policy_nodes_hovered_at(id, at)`(公開した hit table の hovered_at)で求めること。refresh_pointer の :hover と形が古いまま残る件は、C2 より前からある別の minor として FX か S11 に置く。**直した**(8 章) | なし |
| H3-3 | 注 | 重複 | minor | 段の切り替えの e2e がカーソルを宣言しないので、C3 で結線した後に宣言が外れることの証拠にならない | policy/declarations.rs:60 | J-4653 と J-4655 の 4b(C34 と C5 の e2e)の持ち場。4b の C34 は結線と L2(`app::policy::tests::cursors`)を入れたが、e2e `nested_cursor_decoration`(C-31)は C5 の SDK を待って書かれていない(82.1)。**後に回す**(9 章) | なし |

- Codex が欠陥を見つけなかった範囲(画像の pin、同じ ID の宣言の順、Decorated の行の位置、飾りの出る出力の primary を止めること、10,368 組の総当たりでの I1–I11 と飾りなしとの比べ)は、異論なし。

## 6. 束 H4(段 3 の凍結の候補と互換、SDK の `AnswerDropped`)

- 回し直し(codex の終了コード 0、187,031 tokens)は 2 件: major 1、minor 1。指摘 1 は前の回(`H4.prev1.md`)の指摘 1 と同じ。前の回の指摘 2(持ち越しの J-4629 の、持たれた `along` の `UiDeclare` が新しい revision を上書きする)は H4-C1 として決めた。直しの選び方で 2 つが結び付く: H4-C1 を (b)(ホストが UI の命令を答えの前の別の `Commands` で送る)で直せば、`AnsweredUi`、`Lost`、`TakeDropped` の仕事がなくなり、H4-1 の道もなくなる。H4-1 の直しは小さく単独で立つので先に入れた。

| id | Codex | 判定 | 重さ | 何が起きるか | 場所 | 直し(試験が先) |
|---|---|---|---|---|---|---|
| H4-1 | major | 確か | major(Codex と同じ) | `AnswerDropped` の通知が投げると(ユーザーのハンドラ、follower、1 MiB 越え)、次の送りの戻しが `_dropped` と revision を元に戻す。ところが `_dropped` を読むのは `AnswerDropped` の `Lost` だけで、通常の `Flush` は読まない。そのため次の `AnswerDropped` か bindable の変化まで、kokeWM は R0、SDK は R1 のまま食い違い、クリックと組み直し通知が古いとして捨てられる。J-4080 の「送りが消した送ることは次の `Flush` で送る」と合わない | Decorations.cs:244-246, 251-254, 432-437、UiImage.cs:138-146, 168-174、GenerationalPolicy.cs:156-171 | xunit で、`On<AnswerDropped>` が 1 度だけ投げる場合(Decorate の前に登録した場合と後に登録した場合)、次の `ModifiersReleased` で新しい revision の宣言が出て、その次の通知では出ないことを見る。Swap の後に重ねて出ないことも見る。実装は `Flush` の頭で `Lost(changes)` を呼び、`Handle` からは外し、`Open` で `TakeDropped()` を捨てる。H4-C1 を (b) で直すと、この道ごとなくなる。**直した**(8 章) |
| H4-2 | minor | 確か | minor(Codex と同じ) | カーソルの木の中の `ImageKey` と `UiFill::Image` は 32 バイトの検査を通らない。製品では断りの種類が INVALID でなく UNKNOWN_IMAGE になるだけで、閉包の `KnownImages` なら通ってしまう。J-4610 と T0(1) の規則に合わない。d5ca51d1 ではカーソルが結ばれていない(J-4653)ので、実際のセッションには影響がない | cursor.rs:177-191、ui/check.rs:336, 603-605 | `cursor/tests.rs` で、2 種類の鍵それぞれについて、31/33 バイトは INVALID(KeyLength)、32 バイトの未知の鍵は UNKNOWN_IMAGE、断った後も前のカーソルが残ることを見る。実装は `checked` で `knows` を見る前に、集めた全部の鍵の長さを検べる。4b の C34 が結線したので、今は本番から届く。**後に回す**(9 章) |
| H4-C1 | major(前の回の 2) | 確か | minor(Codex より下げた。二つの稀な事が重なったときだけ起き、次にその場所が変われば多くは直るため) | 鍵の間や map まで kokeWM が持つ答えの `along` の UI は、後の束より後に当たる。J-4629 が書いた同じ revision の差分の順だけでなく、古い revision の `UiDeclare` が新しい revision を上書きする。受け入れられた宣言なので `AnswerDropped` も `STALE` も出ず、SDK は古い revision のクリックと組み直し通知を捨てる。K5 の前からあり、この diff が起こしたものではない。J-4655 で CP-M6-4 に置かれているので重複ではない | activation.rs:276-285, 293-316, 397-407、declared.rs:230-268, 279-285、GenerationalPolicy.cs:138 | 勧めは (b)。段 3 の面を変えない。ホストが UI の命令(`UiDeclare`、`UiPatch`、`DeclareCursor`)を答えの `along` や `Run` から抜き、答えの前に別の `Commands` で送る(画像と段 1 の前例に合う)。これで `AnsweredUi`、`Lost`、64 の制限、J-4659 の余分な宣言し直しがいらなくなる。xunit で、Activate と Binding の答えの `along` に UI がなく、その前の `Commands` に UI があることを見る。ADR-022 の T0(3)、J-4615、J-4629、J-4659 に注を足す。kokeWM の側で STALE を返す案は面の意味を広げるので、選ぶならユーザーに聞く。H4 の確かめ手も同じ危うさを開いたまま確かめた(H4-1 の直しは `Lost` という源を 1 つ足すが、3 つの稀な事が重なるときだけ)。**後に回す**(9 章) |

## 7. 束 H5(kokectl、ぼかしの事象、FX4 の UI の直し)

- Codex は 0 critical、1 major、2 minor(終了コード 0、172,733 tokens)。3 件とも d5ca51d1 で確かめ、#1 を major → minor に下げた。1 と 3 は前の回(`H5.prev1`)にもある。前の回の #2(フェードの revision の予算)は今回は出なかったが、コードで確かめて H5-P1 とした(CP-M6-3 の G2-04 の J-4538、J-4671 は members の数え方だけを直したので、重複ではない)。持ち越しの項 H5-C1(81 章の J-4647、J-4650)も決めた。ユーザーの決め(J-4544、J-4639、J-4650 はどれも出所 A)を変える指摘はない。H5.md の頭の grep の 1 行は混じった出力。

| id | Codex の重さ | 重さ | 判定 | 指摘 | 場所 | 直し |
|---|---|---|---|---|---|---|
| H5-1 | major | minor(下げた) | 確か | 曲げの層の塗りの commit の `lies` がグラデーションの種類(線形と放射)を捨てる。同じ止めで線形 0° と放射 (0.5,1)/0.5 を置き換えると、どちらも [5120,10240,5120,0] になり、古い層の絵が使い回される(J-4544 の穴)。偶然に座標がそろったときだけ起きるので下げた | `aero/fill.rs:172-182`、`fill.rs:397`(`content` は止めだけ)、`window_layers/bent.rs:208-221` | 試験が先: 同じ ID と大きさで線形と放射を入れ替えると commit が変わる L0(d5ca51d1 で赤)。`lies` に種類の印を付ける(0u8、1u8、2u8)。**後に回す**(9 章) |
| H5-2 | minor | minor | 確か | `debug ui` の後続ページについて、窓 ID、revision、`text_next == from + 長さ` を確かめない。壊れた答えでも、混ざった文字のまま成功で終わる(正しいサーバーは送らない) | `kokectl/src/ui_pages.rs:55-104` | 試験が先: revision 違い、窓 ID 違い、次の位置の食い違い。UiWindow のまま比べ、`checked_add` で次の位置を確かめる。最初のページも窓 ID と長さを見る。H5-3 と同じ道で直す。**後に回す** |
| H5-3 | minor | minor | 確か | 後続ページが壊れているか進まないと、kokectl が自分で `Failed` の誤りを作り、「kokeWM refused」と出して終了コード 1 になる。man の EXIT STATUS では、理解できない答えは 3 | `ui_pages.rs:85-96`、`main.rs:125-128`、`kokectl.1:151-161` | 試験が先: 壊れた後続ページは 3、本物の `Response::Error` は 1。`UiPagesEnd { Answer, Malformed }` に分け、Malformed は `Unreachable` へ送る。J-4639(出どころ A)の「failed」の書きを直す行を足す。**後に回す** |
| H5-P1 | minor(前の回 #2。今回は出なかった) | minor | 確か | FX4 のフェードは、予算に members の数しか取らないのに、前の revision の全部(木、layout、scene、HitTable)を持ち続ける。速い公開を続けて葉を 100 回フェードさせると、約 4,000 ノードの revision が約 100 個残り、262,144 を越える。G2-04(J-4538)の直しの範囲外で、重複ではない | `playback/window.rs:264-307`、`window.rs:497-499`、`ui/windows.rs:690-707` | 試験が先: 続けての公開でフェードが溜まる L0(予算が持つ revision の分を数えるか、余地の外のフェードを始めない)。`Fading::holding()`(木のノードと当たりの数。同じ revision は 1 回)で予約する。消える部分木だけを持つ形でもよい。**後に回す** |
| H5-C1 | —(持ち越しの項。81 章の J-4647、J-4650) | minor | 確か | I4 の注を決める: R1 は閉じる。R2(`window` のない `text_page` は無視)は注に留める。R3(app_id と群の名を escape しない)は安く直す。`toplevel list` の MAX_LINE 越えは `debug toplevels` と同じ限りとして残す。`try_reserve` は `try_reserve_exact` にする | `ipc/decorations.rs:144-170`、`kokectl/src/print/shell.rs:9-48`、`koke-ipc/src/event_stream.rs:217-229` | R3: 試験が先(空白や改行を含む名が 1 行に曖昧なく出る)で escape する。`try_reserve_exact` は試験が先(容量が限りを越えない)。残りは J の 1 行に記録し、J-4655 の CP-M6-4 の項を閉じる。**後に回す** |

## 8. 直しと試験(確かな major)

どれも試験が先で、赤を見てから直した(赤は git の外の `target/m6/cp4a-fix/red/H3/`、`red/H3-verify/`、`red/H4/`)。直しの作業者の木は d5ca51d1 で、統合が波 4b の 1 つ目のコミットの上に当てた(83 章の J-4848)。

| 指摘 | 作業者 | 直し | 試験(赤を見たもの) | 判断 |
|---|---|---|---|---|
| H3-1 | H3(確かめ手が狭めた) | `State::policy_cursor_shown` が今の当たりを 1 回だけ取り、置き換えのカーソルを止めるのは kokeWM が自分の形を実際に出している間だけ: `cursor.overridden.is_some() && (interactive.cursor().is_some() \|\| Hit::Decoration(_, Part::Edge(_)))`。タイトルバーやボタンの上の `override_cursor(Some(Default))` は変えないので、そこでは置き換えが出る | L2 `app::cursor::decoration_tests::a_replacing_cursor_shows_on_a_policy_decorations_title_bar`、書き直した `no_cursor_of_the_policys_shows_hidden_locked_or_under_kokewms_own_shape`(本物の辺と隅を押す resize の grab)、確かめ手の `an_edge_the_policy_moves_under_a_still_pointer_leaves_the_replacing_cursor_or_the_arrow`(作業者の当たりだけの条件では、ポインタの下に動いてきた辺が形のないまま置き換えを止め、d5ca51d1 より悪かった)。注(2026-10-30、波 4b の監査。judgment-log 83.4 の J-4859): 確かめ手が「grab の終わりで矢印が戻る」を見た probe(`a_resize_that_ends_on_an_edge_leaves_the_replacing_cursor_or_the_arrow`)はコミットになく、作業木と一緒に消えていたので書き直して `decoration_tests.rs` に入れた | 83 章の J-4836、J-4839。J-4597 の読みの注 |
| H3-2 | H3 | hover の scope のノードを写しの `ui.hovered` でなく今の当たりから: `State::policy_nodes_hovered_at(id, at)`(窓の今の revision の `HitTable::hovered_at`。ポリシーの宣言した飾り `Shown::Decorated { declared: Some(_) }` だけ。kokeWM の木と非常の枠は入らない: J-4594)。古い `policy_nodes_hovered` は呼び手がなく置き換えた | L2 `a_hover_cursor_follows_the_decorations_the_policy_moves_under_a_still_pointer`(2 つの slot と 2 つの app id。ポインタを動かさずに `Command::Place` で窓を動かす) | 83 章の J-4837。J-4594 の実装の場所の注 |
| H4-1 | H4 | `DecorationSet.Flush` が `Hold()` の直後に `Lost(changes)` を呼ぶ(毎回の Decide と Notify の終わりに走るので、落とされた答えの後の最初の送られた呼びが場所を宣言し直す)。`Handle` の `AnswerDropped` の腕と `Heard` の `AnswerDropped` を外した。`Open` は `UiSession.TakeDropped()` を取って捨てる(開きは場所を丸ごと宣言する。取りは戻せるので、送られない開きは走り続ける世代に戻す)。`Flush` の中では宣言し直しが先、同じ場所の変化はその新しい revision の差分 | xunit `ARedeclarationForADroppedAnswerThatWasNotSentIsSentByTheNextCall`(`GenerationalPolicy` の theory、`On<AnswerDropped>` を飾りの前と後に)、`AGenerationThatOpensTakesTheSlotsOfADroppedAnswer`(`Flush` の半分だけの木で赤)、`AnOpeningThatWasNotSentLeavesTheSlotsOfADroppedAnswerToTheGenerationThatRuns` | 83 章の J-4840–J-4843。見直し手の J-4844 |

- H3 の見直し手は直しなしで受けた(J-4597 の読みの注を足しただけ)。確かめ手は 6 つの筋道を試し、1 つを確かめて直し(J-4839)、5 つを退けた(resize の終わりは `button` が形を出し直す、grab の点は辺でなくクライアントに当たる、hover の求め方は `:hover` の写しと同じ計算、overview と pick と lock の間は `Hit::Cover`、文書は狭めた条件に合う)。
- H4 の見直し手は直しなしで受けた(J-4844)。確かめ手は 9 つの筋道を試し、8 つを退け(うち 2 つは一時の xunit の探りで確かめ、外した)、1 つは前からある危うさとして開いたまま記録した(H4-C1 と同じ。9 章の H4-C1 の行)。

## 9. 後に回すもの(minor と注)

83 章の J-4846。どれも試験が先で。行き先は CP-M6-4 の 2 回目と並べる minor の束(仮に FX5)、全部の e2e の段、S11、再関門 R。

| 項目 | 行き先 | 注 |
|---|---|---|
| H1-3(書き手と中止の競りの L2、試験の doc の言い過ぎ、C-27 の注の試験名) | FX5 | 本番の継ぎ目は 1 行で L0 が全部の組を見ている |
| H1-2 の右クリックの半分(概観が閉じる動きの間の右クリック) | FX5 | 試験が先で、閉じる動きの間の右クリックが取り消すか概観に落ちるかを見る。落ちれば Escape と同じく開いた pick に先に渡す |
| H2-2(重なる encode の矩形で scanout の形を 2 回混ぜる) | FX5(`KR/plan.rs` の持ち主) | 公開 API からだけ。4b で scanout の形が覆いと拡大鏡に増えたので、試験は覆いの形でも見る |
| H2-1 の残り: 合成したカーソルが scanout の覆いの下になる(82.2 の J-4721) | CP-M6-4 の 2 回目か S11 で決める | 直すなら koke-render に覆いをカーソルのタイルの前に描く道が要る(X5 の場所) |
| H3-3(カーソルを宣言する段の切り替えと C-31 の e2e `nested_cursor_decoration`) | 全部の e2e の段(C5 の SDK と見本 `policy/samples/ui-cursor` がある) | 82.1 と 82.4 の申し送り(82.4 の J-4751)。注(2026-10-30、波 4c の作業者 E31。judgment-log 84 章の J-4914–J-4916): e2e `nested_cursor_decoration::nested_cursor_decoration` を足した(見本を source にしたランチャーのホストを 3 → 2 → 3 に替え、段 2 で普通のカーソル、輪なし、pin 0、段 3 で十字と輪が戻る)。`E2E_FULL` |
| 波 4c の E31 が見つけた C-16 の越え(4096 ノードの木の組み直しの主のループの分が release で 868 µs を越える。大半は `Selection::new`。judgment-log 84 章の J-4922) | FX5B(`app::ui` の持ち主)か R | 直しの後に release の `#[ignore]` の測り(koke-ui の `largest_tree_budget::a_largest_tree_layout_stays_within_the_loop_budget`)が内に入るのを見る。形の案は J-4922(選びの使い回し、worker の側で解く、`Selection::new` の写しを減らす)。注(2026-11-05、S11 の前の残りの作業者 WM。judgment-log 87.1 の J-4994): koke-ui で直し、release の測りで内に入った。注(2026-11-05、WM の確かめ。judgment-log 87.1 の J-5007): 内に入ったのは測りの木の形(ほとんどのノードが何も置かない)だけで、どのノードもスタイルを置く 4096 ノードの木は release でまだ越える(p99 1.36–1.43 ms、当たる case も置くと 2.39–2.46 ms)。R に戻す |
| H3 の J-4838(ポリシーが動かした窓の下で `:hover` の見た目と override の形が古いまま) | FX5 か S11 | `refresh_pointer` がデコレーションの当たり(窓と部分)の変化で `decoration_pointer_moved` と `show_compositor_cursor` を呼ぶ(J-4301 の延長)。直れば J-4839 の `overridden` の項を外せる |
| H4-2(カーソルの木の鍵の長さ) | FX5(`KC/app/cursor` の持ち主) | 4b の結線で本番から届くようになった |
| H4-C1(持たれた `along` の古い `UiDeclare`) | CP-M6-4 の 2 回目で (b) を決める。kokeWM の側の STALE の案はユーザーに聞く | (b) なら H4-1 の道(`Lost`、`TakeDropped`)はなくなる。注(2026-10-30、FX5B): (b) で直した(ホストの `TakeUi`。xunit `DecorationEmissionTests.AnAnswersUiGoesBeforeItInCommandsOfItsOwn` の 4 つの要求、`AnAnswerWithoutUiGoesAlone`)。H4-1 の道と `AnsweredUi` は消した。kokeWM の側の STALE は選ばず、勧めを handoff.md に書いた |
| H5-1、H5-2、H5-3、H5-P1、H5-C1 | FX5 | H5-2 と H5-3 は同じ道で。H5-C1 で J-4655 の CP-M6-4 の I4 の項を閉じる。注(2026-10-30、FX5B): どれも試験が先で直した。H5-1 は `lies` の種類の印(L0 `elements::ui::aero::fill::tests::a_linear_and_a_radial_gradient_of_the_same_numbers_commit_apart`)、H5-2 と H5-3 は `UiPagesEnd`(L0 `ui_pages::tests` の 5 本、kokectl の試験 `a_page_that_is_not_the_next_exits_3_and_a_refusal_1`)、H5-P1 は fade が去った revision を丸ごと数える(L0 `fades_in_a_row_hold_no_more_of_their_revisions_than_the_room_has`)、H5-C1 は R3 の引用(L0 `a_name_that_would_read_two_ways_shows_quoted`)と `try_reserve_exact`(L0 `the_joined_text_holds_no_more_room_than_the_limit`)。R2 と `toplevel list` の MAX_LINE は注のまま。J-4655 の I4 の項は閉じた |

- 注(2026-11-05、波 4c の作業者 FX5A。judgment-log 84.1 の J-4863–J-4875。試験が先で): **H1-3**(書き手と終わりの競りの L2 `what_ends_a_written_picture_and_its_writer_answer_once_in_either_order`、試験の doc、C-27 の試験名)、**H1-2 の右クリックの半分**(閉じる動きの間の右クリックは概観に落ちていた。Escape と同じく pick に先に渡す)、**H2-2**(`scanout_pass` が形の矩形を重ならない組にする。L0 と L3 で覆いの暗い全面と拡大鏡の升と印で)、**H4-2**(木の鍵の長さを `knows` より先に)、**J-4838**(`refresh_pointer` がデコレーションと部分の変わりを追う)と J-4839 の `overridden` の項を閉じた。**J-4721** は X5 の場所では直せない(カーソルのタイルが不透明なシーンの写しで、覆いを前に描くと暗くない箱が出る)ので (a) で S11 に回した(J-4864)。

## 10. ユーザーの決めに触れるもの

- ない(83 章の J-4847)。どの指摘の直しも、ユーザーの決め(デコレーションだけ、`Build(WindowState)` と先の評価か組み直し、SwiftUI の形のばね、FLIP、窓の状態だけの insets、ClientArea の下の Aero のガラスと opaque の下の飛ばし、作ったままのぼかし、4096 ノードと 256 を越える木の worker と深い木の安全網、C# の組み込みと既定のデコレーション、最後に良かった宣言の写しと Rust の非常の枠、非常の枠を強いる kokectl の命令なし(12 の 30)、J-3814 (a)、J-3815 (b)、おまけのデコレーションカーソル(J-4532、J-4657))を変えない。H4-C1 の kokeWM の側の案(STALE を返す)は面の意味を広げるので、選ぶならユーザーに聞く(今は勧めない)。

## 11. 門

83 章の J-4848。主の作業木の stage した木(82 章のコミットの上)で、包み(`flock build.lock`、`capped.sh --mem 16G`、`env --default-signal=INT,QUIT,HUP`、sccache と表示とバスを外す)の下(`target/m6/integ-4b/c2/`): `scripts/check.sh` は workspace の試験 6207 通り、0 落ち、20 無視で、`cargo fmt --check` だけが H3 の試験の型の直しの 1 か所の並びで落ちた(`cargo fmt` で直し、並びだけの直しの後の木で `check.sh` を回し直して rc 0: `c2b/`、6207 通り、0 落ち)、`scripts/check-cs.sh` rc 0(xunit 614)、指紋、`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core` は GPU の試験 5259 のうち 5258 通り、1 落ち(`app::tty::gpu_tests::starts::a_start_that_passes_while_another_head_draws_arms_the_start_timer`: 「the first head waits for its start」。壁時計の試験で、C34 の確かめ手も負荷の下で 1 回落ちたもの。カーソルにも C# にも触れない。1 本だけで回し直して通ったので揺れと読む)。最初の nextest が落ちたので重い `headless_color_budget` は 1 本だけで回して通った(`c2r/`)、`check-gpu.sh --tier full -p kokewm`(`KOKEWM_SHELL_SOAK_SECS=600`)rc 0(e2e 678 と重い 16。soak の 10 分の形と `nested_real_shell_clients` も通った)、指紋。どの GPU の回も前後の指紋は同じ(`*.fp-rc` が 0)、`target/locks/no-gpu` はなく、ユーザーの kokewm の会はなかった。門の後に変えたのは文書だけ(`check.sh` の回し直しが check-forbidden と check-spdx を含む)。

# 2 回目(2026-11-05、波 4b の見直し)

- ステータス: 記録(2026-11-05、CP-M6-4 の 2 回目の統合の時点)。波 4b(コミット「M6 wave 4b: …」、「CP-M6-4 first run: review of wave 4a, fixes」、「Wave 4b audit: …」)の見直し。範囲は d5ca51d1..d3649bc4、ブランチ `m3` の d3649bc4 の木。出どころは、仕分けと直しと統合の決めが A。ユーザーの決めに当たる指摘はない。
- 同じ時に、CP-M6-4 の 2 回目に並べた束(FX5A、FX5B、SK、E31、S)を回した。束は 1 つ目のコミット(judgment-log 84 章、コミット「After wave 4b: the FX5 minors, soak readiness, the S11 tooling, the appendix-C tests」)、この CP の直しは 2 つ目のコミット(85 章)。直しの作業者の木は d3649bc4 で、束の物は見ていない。重複の指摘(J-4834 で束に置いたもの)は束の持ち主の直しを答えとした。
- 範囲: 束 I1 は対話のスクリーンショットと PickColor(X32、X4。`KC/app/screenshot*`、`KC/app/capture*`、`KC/elements/overlay*`)、束 I2 はデコレーションカーソルのタイルと木の look と C# の SDK のカーソルの API(C34、C5。おまけ。`KC/app/cursor*`、`crates/koke-ui`、`CS/Koke.Policy.Sdk`)、束 I3 は端の組み合わせの e2e と F1 の製品の直し(`crates/kokewm/tests/e2e/shell_*`、`nested_ui_last_good*`、`nested_capture_indicator*`、`KC/app/policy*`、`KC/app/ui/last_good*`)、束 I4 は UQ と 4b の監査の直し(J-4861 の作り直しのガラス、写しの `poll` の費用、試験の安定)、束 I5 は F2(1000 回の台帳、`headless_shell_soak`、`nested_real_shell_clients`)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m6-4b/{I1,…,I5}.md`(と `.err`、`.exit`、`.pid`)、直しの patch と報告と赤 `target/m6/cp4b-fix/`(`I4.patch`、`I5.patch`、`red/I4/`、`red/I5/`、`red/I5-verify/`、`I4-logs/`、`I4-verify-logs/`、`I5-logs/`、`I5-verify-logs/`)、統合の記録 `target/m6/integ-4c/`。
- 判断: `docs/design/judgment-log.md` の 85 章(J-4961–J-4972。作業者の仮の番号を統合で割り直した)。
- 略と言葉は 1 回目と同じ。`I1-n` は束 I1 の n 番目の指摘。

## 12. 要約(2 回目)

- **回した**: 5 つの束(gpt-6.1-sol、reasoning medium、read-only)。I1–I3 は 2026-10-30 13:10 ごろの回(週の利用の上限で workflow の agent が止まった回。切り離した Codex の process は終わった)、I4 と I5 は同じ日の 16:44 からの回(月の支払いの上限で止まる前に終わった)。5 つとも終了コード 0 で、2026-11-05 の再開では回し直さず、その出力を仕分けた。I5 の stderr の誤りは起動の時の MCP の接続(127.0.0.1:42069)の行だけで、見直しに関わらない。Codex は読むだけで、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。
- **指摘**: 19 件(Codex の重さ: critical 0、major 11、minor 8)。I5 の「その他」の項(HOME、XDG、バスの隔離、J-4856、段への登録)は Codex も穴なしとし、指摘に数えない。
- **仕分けの後**: 確か 15、重複 4(I3-4 = J-4778 (2)、I3-5 = H4-C1、I3-6 = J-4778 (1)、I5-1 = J-4835 と J-4834 の soak の判定の項)、取り下げ 0、推測のまま 0。**critical 0**、**major 5**(I4-1、I5-1(重複)、I5-2、I5-3、I5-4)、**minor 14**。下げたのは I1-1、I1-2、I1-3、I3-1、I3-2、I3-3(major → minor)。85 章の J-4968。
- **確かな major**: どれもこの CP で閉じた(3 の 50)。I4-1 は直しの作業者 I4、I5-2–I5-4 は直しの作業者 I5 が試験が先で直し、見直し手が軽く見直し、確かめ手が壊れる筋道を試験で確かめた(I4 の確かめ手は 8 つの筋道を退けた。I5 の確かめ手は `REBUILDS_A_CYCLE` の理由の誤りを記録で直した: J-4967)。重複の I5-1 は束の SK が閉じた(84.3 の J-4906)。
- **minor**: 重複の I3-4、I3-5、I3-6 は束の FX5B が決めて閉じた(84.2 の J-4888、J-4878、J-4887)。確かな 11 件(I1-1–I1-4、I2-1–I2-3、I3-1–I3-3、I4-2)は再関門 R と S11 へ、試験が先で(20 章。85 章の J-4969)。
- **ユーザーの決め**: どの直しもユーザーの決めを変えない。ユーザーの決めに触れる指摘はない(21 章。85 章の J-4970)。
- **次**: 3 つの観点の監査、2 時間の soak、S11 の前の残り、S11、R。

## 13. 束の記録(2 回目)

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| I1 | 対話のスクリーンショットと PickColor(X32、X4) | gpt-6.1-sol、medium、read-only | 166,567 | 0 / 3 / 1 | 0 / 0 / 4 | 4 / 0 / 0 / 0 |
| I2 | デコレーションカーソルのタイルと木の look と C# の SDK のカーソル(C34、C5) | gpt-6.1-sol、medium、read-only | 142,572 | 0 / 0 / 3 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |
| I3 | 端の組み合わせの e2e と F1 の製品の直し | gpt-6.1-sol、medium、read-only | 206,214 | 0 / 3 / 3 | 0 / 0 / 6 | 3 / 0 / 0 / 3 |
| I4 | UQ と 4b の監査の直し(作り直しのガラス、写しの `poll` の費用) | gpt-6.1-sol、medium、read-only | 228,158 | 0 / 1 / 1 | 0 / 1 / 1 | 2 / 0 / 0 / 0 |
| I5 | F2(1000 回の台帳、soak、本物のクライアントの煙) | gpt-6.1-sol、medium、read-only | 136,565 | 0 / 4 / 0 | 0 / 4 / 0 | 3 / 0 / 0 / 1 |

- 仕分けは、束ごとの確かめ役が引かれた行を d3649bc4 の木で読み直して確かめた(読むだけ。ビルドと試験はしていない)。下の 14–18 章の表は仕分けの表のまま(束ごとに列の形が少し違う)。
- 仕分けの規則は 2 章と同じ。I1-1、I1-3 は 1 フレームほどの競りでしか起きず、I1-2 の余分は出力 1 枚分の読み戻しで縛られ、I3-1–I3-3 は製品の道を L2 か L3 が見ている試験の弱さ(1 回目の H1-3 の前例)なので minor に下げた。

## 14. 束 I1(対話のスクリーンショットと PickColor)

- Codex は major 3 件、minor 1 件(critical なし)。4 件とも d3649bc4 のコードで確かめ、どれも確か。major の 3 件は minor に下げた。J-4834 の FX5、全部の e2e の段、soak、S11、R のどれとも重ならない。I1-2 (a) は J-4726(読み戻しごとの `CaptureImageKey`、FX5A)の隣にあるが別の問題(GPU の像の入れ替わりではなく、ホストのバイトが予算の外にあること)。I1-1 と I1-2 (b) は同じ根(撮りや読み戻しが求めた時の `OutputFrame` を描いた時の構成と照らさない)で、1 つの照合で両方が閉じる。I1-2 (b) の通常の撮影の側は P6a(M3)からある穴。ユーザーの決め(U)を変えるものや、契約の意味を広げるものはない(I1-3 は m6-plan 4.6 の本文「対象の出力や窓の消え」を実装に合わせるだけ、I1-4 は推論で決めた J-4701 の置き場の注を改める)。

| # | Codex の重さ | 重さ | 判定 | 指摘 | 場所 | 確かめ | 直し |
|---|---|---|---|---|---|---|---|
| I1-1 | major | minor(下げた) | 確か | PickColor の読み戻しは求めた時の OutputFrame で採色する。同じモードのままスケール、位置、transform が変わり、そのまま正常に描かれると、古い写し方で別の画素を読む(スケール 1→2 で (100,100) を読む。正しくは (200,200)) | color.rs:215-241、351-380(Again の枝 262-285 だけが frame を改める)、color/grid.rs:31-37 | d3649bc4 で確かめた。J-4737 の照合は落とされた経路にしかない。移動の試験は drop(carried) なので捕まえない。求めてから 1 フレームほどの間の構成の変化だけなので minor | 試験が先: スケール、位置、transform を変えて read_back まで進める L2(今は color_of(100,100) で赤)。完了と乗せる時に `output_frame != Some(reading.frame)` なら Progress::Again とし、J-4737 の道に任せる。I1-2(b) と同じ照合 |
| I1-2 | major | minor(下げた) | 確か | 512 MiB の予約が読み戻しの全部を縛らない。(a) PickColor の読み戻しは Held を持たず、予約しない。(b) 通常の撮影は開始時の mode で予約するが、Host の像は描く時の大きさで確保する(合成も古い frame) | screenshot.rs:197-243、329-363、394-427、color.rs:329-348、vk_smithay/renderer/capture.rs:231-245 | d3649bc4 で確かめた。余分は出力 1 枚分の読み戻しで縛られている。(b) は 1 フレームほどの間のモードの変化だけで、P6a からの穴。J-4726(GPU の像の入れ替わり)とは別 | 試験が先: 予算の境の撮影と PickColor を並べると pick が Failed になる L2。待つ間にモードが大きくなると Failed になりバイトが 0 に戻る L2。Reading に Held を足して予約し、Part の frame の照合で Failed にする。J-4710 に注 |
| I1-3 | major | minor(下げた) | 確か | クリックで選んだ窓が描く前に消えても、同じ矩形の後ろの絵を保存して (true, uri) で答える。4.6 の本文「対象の出力や窓の消え」は誤りで答えると言う | pick.rs:60-67、193-214、425-458、windows.rs:133-160、m6-plan.md:1154 | d3649bc4 で確かめた。窓の ID は Target::Area で失われ、窓を消す道は screenshot を呼ばない。J-4583、J-4704 は出力だけを決めた。1–2 フレームの競りなので minor | 試験が先: クリックの後、描く前の unmap と destroy で Err、ファイルが残らない。保存が先の順は成功 1 回。ほかの窓の消えでは続く。Target::Window { id, area } と `screenshot_window_gone`。ShotKind::Window は変えない。4.6 と J-4704 に注 |
| I1-4 | minor | minor | 確か | 印を区域の内側へ戻すかを全出力の最大の bottom で決めるので、高さの違う出力(左 1080、右 1440)の左の下端の区域では、印がどの出力にも出ない | pick.rs:254-264、cover.rs:96-111、88-92 | d3649bc4 で確かめた。J-4701(推論)は「デスクトップの下」とだけ決めた | 試験が先: 左 1080、右 1440 の L0 で、印の背景がどこかの出力の中に入る。載せる出力を 1 つ選び、その下端と左右に収める。J-4701 に注 |

- 注(2026-11-05、統合。85 章の J-4969): 仕分けは 4 件とも FX5A(スクリーンショットの minor)に足すのが自然としたが、FX5A は同じ時に走っていて自分の範囲(1 回目の後に回したものと J-4834 の項)で閉じたので、4 件は再関門 R へ回した。1 回目の後の FX5A の直し(R-X32-3 の `PictureSize::fit`、`pick_window_at` の層)とは重ならない。

## 15. 束 I2(デコレーションカーソル。おまけ)

- Codex は minor 3 件(critical と major はない)。3 件とも d3649bc4 のコードで確かめ、どれも確か。J-4834、1 回目の 9 章、cp-m6-0..4 の見直しの記録には置かれていないので重複ではない。重さは 3 件とも Codex の minor のまま。H3-1 と H3-2 の直しに新しい問題はないという Codex の読みと、C-31 の e2e がないことと J-4721(合成したカーソルが覆いの下になる)を既知として数えなかった扱いも、記録(H3-3 は全部の e2e の段、J-4721 は FX5A)と合っている。I2-1 は J-4684 の前提(契約の検べと koke-ui の検べのずれは普通の使い方で起きない)が成り立たないことを示すので、直すときに J-4684 の注も改める。

| ID | Codex | 判定 | 重さ | 内容 | 直し(持ち場) | ユーザーの決め |
|---|---|---|---|---|---|---|
| I2-1 | minor | 確か | minor(変えない) | TreeLook::new が足す frame と固定の ID(u32::MAX−1、u32::MAX)のため、契約が受けた合法な木が koke-ui で断られる。断られるのは、その ID を使う木(DuplicateId)と深さ 64 の鎖(中で 65 になり TooDeep)。follow_policy_cursors は debug ログを出して ID を忘れるだけで、同じ ID の前のカーソルも消える。J-4684 の前提(ずれは起きない)が成り立たない | L2 で二つの木を受理から scene_cursor_decoration まで通す(赤)。ID は宣言が使っていないものから選ぶ。深さは koke-ui に独立した木の layout の入口を足し、元の木で 64 を検べる。一般の MAX_DEPTH を 65 に緩めることと、契約を 63 に狭めることはしない。J-4684 の注を改める | なし |
| I2-2 | minor | 確か | minor(変えない) | 論理の大きさを丸めたラスタから逆算している。200×100 の木はスケール 3 で 255×127 px(scale120 153)になり、論理で 200×99.608(299 px)。分数のスケールでも起きる(25 px の木はスケール 1.25 で 24.8)。試験は 1 px 未満の誤差を許している | 異なるスケールで rect.size() が同じこと、スケール 3 で 600×300 px になることの試験(赤)。Picture に論理の大きさを持たせ、木は TreeLook::size に固定し、タイルが伸ばす。J-4675 の『1:1』の注を改める | なし |
| I2-3 | minor | 確か | minor(変えない) | C# の SDK が、描く塗りのない Replace の木(icon だけなど)を通す。Rust は J-4696 の DrawsNothing で黙って外すので、例外も DeclarationsRefused も届かない。公開の説明に、文字、icon、影、グラデーションを描かないこと(J-4679)が書かれていない | xunit で、icon だけの Replace は Cursors で断り、Decorate は通すことを見る(赤)。ValidateForDeclaration を Form が決まった後の PolicyBuilder.Cursors で呼ぶ。判定は塗りがあるかで、透明な画像は断らない。説明に描く対象を書く | なし |

- 注(2026-11-05、統合。85 章の J-4969): 仕分けの持ち場(I2-1 と I2-2 は FX5A、I2-3 は FX5B)は同じ時に走っていて閉じていたので、3 件は R へ回した。おまけの中の minor で、削る順の先頭であることは変えない。

## 16. 束 I3(端の組み合わせの e2e と F1 の製品の直し)

- Codex は major 3 件、minor 3 件。6 件を d3649bc4 のコードと m6-plan F1、付録 C(C-25、C-39、C-45、C-47、C-48)、judgment-log 82.5 と 83.3(J-4772–J-4780、J-4834、J-4846、J-4847、J-4858)、1 回目の H4-1 と H4-C1 に照らして確かめた(読むだけ)。確か 3(I3-1、I3-2、I3-3)、重複 3(I3-4 = J-4778 (2)、I3-5 = H4-C1、I3-6 = J-4778 (1)。3 件とも J-4834 か J-4846 で FX5 に置いてある)。Codex の major 3 件はどれも試験の弱さで、同じ道を下の段(L2 と L3)の試験が見ているので、1 回目の H1-3 の前例にならって minor に下げた。製品の側に新しい不具合は見つからず、J-4772、J-4774、J-4779、H4-1 の直しに後戻りはなかった。

| ID | Codex の重さ | 判定 | 重さ | 要点 | 場所 | 行き先 |
|---|---|---|---|---|---|---|
| I3-1 | major | 確か | minor(下げた) | GiveUp を組み直しの答えを待つ間に起こしておらず、GiveUp の後の木も `\|_\| true` で見ていない。製品の道(`policy_given_up` → `host_gone` と `decorations_declared`)は L2 が部品ごとに見ている | shell_edges.rs:320-345、shell_glass.rs:593、616-626 | L2(知らせが飛んでいる → GiveUp → 知らせなし、寿命の段の木)を先に書き、e2e は最後の殺しの前に during を呼び、後の木を寿命の段の表で求める |
| I3-2 | major | 確か | minor(下げた) | 写しを書く途中の終わりを必須にしていない(Before と AfterTheWrite も同じ成功条件)。SIGTERM は Drop の join で書き終える。本物の書き途中のファイルの状態はどの段にもない | nested_ui_last_good.rs:98-130、writer.rs:262、file.rs:151 | L2 に rename の前の止め口を足し、止めた状態で前の写しが残ること、次の open で読めて一時のファイルが消えることを見る。e2e は場合ごとに期待を分け、C-48 の注を狭める |
| I3-3 | major | 確か | minor(下げた) | ドラッグの e2e は対象の窓の曲げとガラスを画素で見ていない。ぼかしの数は最大化した窓を含む全体の合計。C-45 と C-47 の画素の証拠は L3 にある | shell_glass.rs:441-505、nested_shell.rs:82 | 窓に絞った数、またはホストの画面の画素で帯のずれと静止の後のぼかしを見る。C-47 の注を直す |
| I3-4 | minor | 重複 | minor | キャプチャの「印なし」は赤でないことだけを見る | nested_capture_indicator.rs:99 | J-4778 (2) と J-4834。束の FX5B が記録だけで閉じた(84.2 の J-4888: 印の中身は今の L3 と headless の試験が見る) |
| I3-5 | minor | 重複 | minor | 保留した `along` の古い `UiDeclare` が新しい revision を上書きする | GenerationalPolicy.cs:138、activation.rs:397、declared.rs:230 | H4-C1 と J-4846。束の FX5B が案 (b) で閉じた(84.2 の J-4878)。kokeWM の側の STALE はユーザーの決めで、選ばず勧めを handoff.md に |
| I3-6 | minor | 重複 | minor | 受理されていない UI の束でも `decorations_host_declared` が走る | policy.rs:1145 | J-4778 (1) と J-4834。束の FX5B が「`ResetDeclarations` か `UiDeclare` のある束」で判定する形で閉じた(84.2 の J-4887) |

- 注(2026-11-05、統合。85 章の J-4969): 確かな 3 件の持ち場(I3-1 と I3-2 は FX5B、I3-3 は E31 か FX5A)は同じ時に走っていて閉じていたので、3 件は R へ回した。E31 の総ざらいの表(付録 C の後)は C-45 と C-47 の穴を R に置いており(84.4 の J-4919)、I3-3 は同じ行き先に重なる。

## 17. 束 I4(UQ と 4b の監査の直し)

- Codex は major 1 件、minor 1 件(2026-10-30 16:50 の回)。I4-1 は Smithay(`third_party/smithay` の `damage/mod.rs`)の取り直しの判定と koke-render の `Backdrops` の表の同一性まで追って確か。I4-2 は試験の doc と計画の 32,768 の上限を照らして確か(費用そのものは J-4821 として J-4834 の FX5 と S11 に置き済み)。critical はない。

| ID | Codex の重さ | 判定の重さ | 判定 | 内容 | 場所 | 直し | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| I4-1 | major | major(変えない) | 確か | 出力の位置だけの変更(TTY の `lay_out_heads`)と nested の `follow_host` でシーンを交換しても UI の要素の ID が残る。ガラスは Smithay の効果の溜めにある旧シーンの `BackdropKey` を使い(新しいシーンの `Backdrops` は表が違い `drawable_area` が None)、下が変わるまで何も描かない。Smithay は geometry・commit・size/transform が同じ要素に capture を求めない(buffer age 0 でも)。J-4861 は装置の作り直しだけを閉じた | `app/tty/changes.rs:577`、`app/nested.rs:959`、`output/render_state.rs:346`、`app/ui/paint/frames.rs:169`、`elements/ui/aero/glass.rs:137` | 試験が先: GPU の L3 で、出力を同じ寸法のまま位置だけ動かし、新しいシーンで取り直すこと、'another scene' の道に入らないこと、画素が一致することを確かめる。nested の同じ寸法の `follow_host` にも 1 本。直し: `ui_device_rebuilt` を「シーンが替わった」操作に改め、`begin_rebuild`、`lay_out_heads`(changed が空でないとき)、`follow_host` から呼ぶ(J-4861 の (a) を広げる) | なし |
| I4-2 | minor | minor(変えない) | 確か | J-4821 の poll の費用の測りは「最大の写し」と書くが、4096 ノードの 1 slot だけ。全体の上限 32,768(4096 × 8 slot)の木の写し・比べ・job の写しを覆わない。費用そのものは J-4834 の FX5/S11 に置き済み | `app/ui/last_good/tests.rs:1188`、`app/ui/last_good/set.rs:92`、`app/ui/last_good.rs:423`、m6-plan 4.11(32,768) | J-4821 の項に足す: `poll_cost(slots, images)` を [(1, 63), (8, 0)] で回し、受理、保存形式の 16 MiB の内、同じ組を書かないことを確かめ、doc を測った形の記述に直す | なし |

- 注(2026-11-05、統合。85 章の J-4969): I4-1 は直しの作業者 I4 が閉じた(19 章)。I4-2 は、束の FX5B が J-4821 を release で測って同じ組を写さない形にした(84.2 の J-4893。測ったのは 4096 ノードと 256×256 の画像 63 枚の 1 slot)ので費用の大半は閉じた。8 slot の形の測りと doc の直しは、J-4893 の (c)(画素の共有)と一緒に S11 の release の測りへ回した。注(2026-11-05、監査。judgment-log 85.4 の J-4979): そういう段は S11 にない(エージェントは S11 の間に何も回さない)ので、行き先を「S11 の前の残り」(エージェントが release で回す。handoff.md)に改めた。

## 18. 束 I5(F2: 台帳、soak、本物のクライアント)

- Codex は major 4 件(critical 0、2026-10-30 16:48 の回。静的に読んだだけ)。4 件とも d3649bc4 のコードと突き合わせた。I5-1 は SK の受け持ち(J-4834 の「soak の判定の `gpu.image.effect_cache` をぼかしの予算のバイトで見ること」、J-4835 の揺れ)と重なるので重複。I5-2–I5-4 はどの過去の判断にも置かれていない試験の穴で確か(J-4800、J-4802、J-4805 は別の穴を塞いだもの)。重さは Codex のまま。I5-3 の直しには Codex が書いていない穴も足した(判じが通った直後に `try_wait` を 1 回呼ぶだけなので、最初の commit への protocol error で数百 ms 後に死ぬクライアントでも通る)。「2 時間の証拠がまだない」は J-4831 で soak の段に置いてあるので、指摘に数えない。

| # | Codex | 判定 | 重大度 | 内容 | 行き先・直し |
|---|---|---|---|---|---|
| I5-1 | major | 重複 | major(据え置き) | soak の verdict() が文字の LRU 以外を数だけで比べ、effect_cache などのバイトの増えを見逃す | SK の受け持ち(J-4834、J-4835)。Codex の「早い標本のバイトの最大」を境にすると、J-4835 の 8 KiB の揺れで同じように落ちる。effect_cache は数をやめ、BLUR_BYTES × 出力数のバイトの予算で見る。束の SK が閉じた(84.3 の J-4906) |
| I5-2 | major | 確か | major(据え置き) | 1000 回の台帳が watch するのは map の直後の 2 つの revision だけ。hover、題、焦点の戻りの revision の漏れを見ない(CPU の Fixture なので RSS でも拾えない) | 赤: 題の後の revision を持ち続けるフックの短い回で漏れを見つけないことを確かめる。直し: #[cfg(test)] の thread_local の RevisionAudit(Weak だけを持つ)を UiSceneRevision::new で記録し、ui.revisions = live_count にする。made() の下限も assert する |
| I5-3 | major | 確か | major(据え置き) | 本物のクライアントの煙が configure と一覧の事象だけで通る。ack、非 null の attach、commit を見ない。wdisplays は done も見ない。判じの直後に try_wait を 1 回呼ぶだけなので、最初の commit の protocol error で死んでも通る(Codex にない穴を足した) | L0: wire を手で作った 4 本の赤と 1 本の緑。ClientWire に presented_layer_surface と presented_xdg_toplevel(役の object と surface の対応を追う)。waybar、wofi、wdisplays の判じに足し、wdisplays には manager の done も足す。判じの後に 2 s の猶予で、生きていることと wl_display の error がないことを見る |
| I5-4 | major | 確か | major(据え置き) | soak が区間ごとのぼかしの進みと組み直しの進みを見ていない(全体で asked > 0 だけ。shows == decorated はぼかしの証拠にならない)。ガラスが黙って落ちても通る | L0: Stretch の判じ(出力ごとの blurs の増え、asked の増え ≥ 2 × cycles、answered の増え)の試験 3 本を先に書く。e2e: 区間の前後で ipc.effects().blur とログの数を取り、Stretch の failures を足す |
| 他 | — | — | — | HOME、XDG、バスの隔離、J-4856、段と gate_scripts への登録 | Codex の判断(穴なし)に反対しない。2 時間の証拠がまだないのは J-4831 の soak の段のもので、重複 |

## 19. 直しと試験(確かな major)

どれも試験が先で、赤を見てから直した(赤は git の外の `target/m6/cp4b-fix/red/I4/`、`red/I5/`、`red/I5-verify/`)。直しの作業者の木は d3649bc4 で、統合が束の 1 つ目のコミットの上に当てた(85 章の J-4972)。

| 指摘 | 作業者 | 直し | 試験(赤を見たもの) | 判断 |
|---|---|---|---|---|
| I4-1 | I4 | `State::ui_device_rebuilt` を `State::ui_scene_replaced` に改め(中身は `UiPaint::new_element_ids`)、`Runtime::begin_rebuild`、`TtyApp::lay_out_heads`(変わった出力があるとき、`outputs_changed` の前)、`NestedApp::follow_host`(`reconfigure` の後、`output_changed` の前)から呼ぶ。要素の ID は全部の出力の共有なので、1 つの出力のシーンの差し替えで全部の出力のデコレーションが 1 回描き直される(出力の構成の変わりは稀なので受ける)。ほかの `create_output_scene` の所(起動、head の採用、headless の始め、カーソルのキャプチャの offscreen)は新しい presenter と damage tracker を作るので要らない | L3 `app::tty::gpu_tests::scene_replaced::a_glass_decoration_blurs_again_after_its_output_moves`(出力だけを動かし、窓が付いていく。新しいシーンのガラスの数、`blur_status`、「another scene draws nothing」の WARN がないこと、ガラスの帯の下の画素が動かす前と同じ)、L3 `app::nested::gpu_tests::scene_replaced::a_glass_decoration_blurs_again_after_the_host_geometry_changes_alone`(`host_logical` だけを変える。偽のホストに読み戻しがないので画素は見ない)。どちらも直しの 2 つの呼びを外すと「the glass blurs on the new scene: GlassStats { runs: 0, … }」で落ちた | J-4961、J-4962 |
| I5-2 | I5 | `revision.rs` に `#[cfg(test)]` の `RevisionAudit`(thread_local に `Weak` を持ち、`begin` から `Drop` まで。`UiSceneRevision::new` の終わりで記録)。台帳は `ui.revisions = live_count()`、`made() >= KEPT_REBUILDS × ROUNDS` と始めの `ui.revisions >= 1` も見る。`RevisionWatch` と `UiSceneRevision::watch` は使い手が台帳だけなので外した | L2 `the_ledger_sees_a_revision_of_a_retitle_kept_past_its_round`(題の revision を回の後まで持つと `ui.revisions` が 1 増える。見張りの台帳では見なかった)、`revision::tests` の 4 本 | J-4963 |
| I5-3 | I5 | `ClientWire::presented_layer_surface` と `presented_xdg_toplevel`(役の object を作る要求の引数で `wl_surface` と結び、configure → ack → 非 nil の attach → commit を同じ surface で求める。surface の作り直しと destroy で役を忘れる。xdg は `get_toplevel` を求めるので popup は数えない)。waybar と wofi は「layer surface に描いた」、wdisplays は manager の `done` と「窓を描いた」。残るクライアントは通った後に 2 秒の猶予(`GRACE`)と `harmed()`(終わりを先に、それから wire の `wl_display.error`) | L0 `client_wire::tests`(手で作った log の 1 つの真と 4 つの偽、役の取り違え、ID の使い回し)、`nested_real_shell_clients::tests` の猶予の 3 本。確かめ手が前の全部の段の本物の log に別の実装で照らし、6 つとも通ることを見た | J-4964、J-4965 |
| I5-4 | I5 | L0 `shell_soak::Stretch`(出力ごとの blurs、組み直しの求めと答え、巡の数、残す窓の題の追い)と `failures()`。`headless_shell_soak` は保存の再宣言を待ってから区間の数を取り、どの区間も 1 巡以上回す。残す窓のデコレーションが題の変えのたびに変わることを `debug ui` のノードの数で見る。全体の `asked > 0 && answered > 0` は区間ごとの判じが含むので外した | L0 `shell_soak::tests` の区間の 5 本(赤は `red/I5/stretch/`)。e2e の実の回は全部の段の門で初めて回る(85 章の J-4972) | J-4966、J-4967 |

- I4 の見直し手は記録の日付だけを直して受けた(新しい記録の日付を 2026-11-05 に)。確かめ手は 8 つの筋道(ほかのシーンの差し替えの道、ほかの表の ID のガラス、Smithay の ID の使い回し、何も変えない `lay_out_heads` での描き直し、試験が誤った直しでも通るか、ほかの出力への害、改名と並べた patch の衝突、文書の食い違い)を試し、どれも退けた。新しい試験と J-4861 の試験と出力の変わりの試験を負荷の下で 3 回ずつ回し、37 本とも通った。
- I5 の見直し手は直しなしで受けた(最初の区間が 1 巡しか回らないときの潜んだ揺れを開いた項に)。確かめ手は 7 つの筋道を試し、1 つ(`REBUILDS_A_CYCLE` の理由の誤り)を記録の直しで閉じ(J-4967)、6 つを退けた(本物の libwayland の行に対して判じが厳しすぎないこと、残るクライアントへの `wl_display.error`、別の thread の revision、最初の区間の 1 巡、再宣言の待ちの数え、まだぼかしのない出力)。

## 20. 後に回すもの(minor と注。2 回目)

85 章の J-4969。どれも試験が先で(直しの形は 14–17 章の表)。行き先は再関門 R と S11。

| 項目 | 行き先 | 注 |
|---|---|---|
| I1-1、I1-2(PickColor と撮りの読み戻しを描いた時の構成と照らす、読み戻しの予約) | R(`KC/app/screenshot*` の持ち主)。注(2026-11-05、S11 の前の作業者 WP): S11 の前に直した | 1 つの照合で I1-1 と I1-2 (b) が閉じる。J-4710 に注。注(2026-11-05、WP。judgment-log 87.5): 色の読み戻しは待つ間と読み戻しの後に出力の frame を照らし、変わっていれば今の出力で読み直す(mode が変われば新しい読み戻し)。撮りの部分は読み戻しの前に出力が変われば `Failed`(バイトはすぐ返る)。色の読み戻しは出力 1 枚分のバイトを 512 MiB の内に予約し、越えれば選んだ画素は `Failed`、拡大鏡は読まない。L2 `color::tests::{a_readback_whose_output_changed_after_it_rode_is_read_again, the_color_readback_holds_its_bytes_of_the_shots_budget}`、`screenshot::tests::a_shot_whose_output_changed_before_it_was_read_back_fails`。注(2026-11-05、WP の検証。judgment-log 87.5 の J-5080): 乗せる時にも照らす(出力を変えた同じ回りで描くと、待つ部分が新しい mode の読み戻しに古い予約のまま乗っていた)。L2 `screenshot::tests::a_shot_rides_no_frame_of_an_output_changed_since_it_was_asked`、`color::tests::a_readback_rides_no_frame_of_an_output_changed_since_it_was_asked` |
| I1-3(描く前に消えた窓のクリックの撮り) | R。注(2026-11-05、WP): S11 の前に直した | 4.6 の本文と J-4704 に注。注(2026-11-05、WP): `Target::Window { id, area }` と `screenshot_window_gone`(窓の unmap と destroy の道から。`app::windows` に 2 行)。L2 `pick_tests::a_clicked_window_that_goes_before_it_is_drawn_fails_the_picture` |
| I1-4(高さの違う出力の左の下端の印) | R。注(2026-11-05、WP): S11 の前に直した | J-4701 に注。S11 の印の見た目で気づけば先に。注(2026-11-05、WP): 印は区域の下端の真ん中の下の出力(なければ区域の多くが載る出力)1 つに載せ、その下端と左右と上に収める(`Cover::desktop`)。L0 `cover::tests::the_label_lies_on_the_output_under_the_area`、L2 `pick_tests::the_label_of_an_area_at_a_shorter_outputs_bottom_shows_on_it` |
| I2-1、I2-2(カーソルの木の look の frame と ID、論理の大きさ) | R(`KC/app/cursor*`、koke-ui) | おまけ。J-4684 と J-4675 に注。注(2026-11-05、S11 の前の残りの作業者 WS。judgment-log 87.3): 閉じた(試験が先)。I2-1: 木は `koke_ui::Tree::standalone`(枠と ID の足しなし、深さは元の木で 64 まで)で組む。I2-2: `Picture` が論理の大きさを持ち、木は `TreeLook` の大きさ |
| I2-3(C# の SDK が描く塗りのないカーソルの木を通す) | R(`CS/Koke.Policy.Sdk`) | おまけ。J-4696 と J-4679。注(2026-11-05、WS。87.3): 閉じた(試験が先)。`PolicyBuilder.Cursors` が `Cursor.ValidateForDeclaration` を呼び、置き換えの木で描く塗り(単色と画像の塗り、縁、画像)がなければ `DecorationException`。透明な塗りは断らない。`Cursor(Node, Point)` の説明に描く物を書いた。注(2026-11-05、WS の検証者): 縁は幅があり色が透明でないものだけを数える(koke-ui の scene と同じ。xunit `AReplacingTreeOfABorderWithoutAColorIsRefusedByTheBuilder`) |
| I3-1、I3-2(GiveUp の段の e2e、写しの書き途中の L2) | R。注(2026-11-05、S11 の前の作業者 R2。judgment-log 87.2): S11 の前に直した | C-48 の注を狭める。注(2026-11-05、R2。87.2 の J-5011、J-5012): 下の注 |
| I3-3(ドラッグの e2e の窓に絞った証拠) | R。注(2026-11-05、R2。87.2): S11 の前に直した | E31 の総ざらいの C-45、C-47(84.4 の J-4919)と同じ行き先。注(2026-11-05、R2。87.2 の J-5013): 下の注 |
| I4-2(J-4821 の 8 slot の形の測り) | S11(release の測り)。注(2026-11-05、監査。judgment-log 85.4 の J-4979): S11 の前の残り | 84.2 の J-4893 の (c) と一緒に。S11 の中ではエージェントは何も回さない(m6-plan 7.0)ので、エージェントが S11 の前に release で `#[ignore]` の測り(`app::ui::last_good::tests::the_poll_s_sets_cost_on_the_main_loop` を 8 slot の形に広げたもの)を名指しで回す。注(2026-11-05、S11 の前の残りの作業者 WM。judgment-log 87.1 の J-4997、J-4998): 回して閉じた。`poll_cost(slot_count, images)` を [(1, 63), (8, 0)] で、受理、16 MiB の内、読み戻し、同じ組を書かないことと線を見る。8 slot の形が線を越えたので slot の木を `Arc` で分けた。(c) は採らない |
| I4 の長い守り(J-4861 の (b)(c): 溜めた鍵の表の同一性で取り直す。`ui_scene_replaced` の呼び忘れでも起きないように) | R か片付けの回。注(2026-11-05、R2。87.2 の J-5010): S11 の前に (c) で直した | 85 章の J-4962。82.9 の J-4834 の開いた項に足した |
| I5 の潜んだ揺れ(最初の区間が 1 巡だけだと「followed 0 of its 0 retitles」) | soak の段 | 門の長さ(10 分と 2 時間)では起きない(1 巡は約 0.5 秒、区間は 20 秒以上)。出たら残す窓を `TITLES[1]` で map する |

- 注(2026-11-05、S11 の前の作業者 R2。judgment-log 87.2): R の既知の項のうち、I3-1(J-5011)、I3-2(J-5012)、I3-3(J-5013)と I4 の長い守り(J-5010。`EffectOps::holds` で取り直し、`State::ui_scene_replaced` は外した)は S11 の凍結の前に試験つきで済ませた(m6-plan 5 章の R の行の注)。I1-1–I1-4、I2-1–I2-3 はこの回のほかの持ち場。

## 21. ユーザーの決めに触れるもの(2 回目)

- ない(85 章の J-4970)。どの直しも 10 章のユーザーの決めを変えない。束の FX5B が H4-C1 を (b) で閉じたので I3-5 は閉じ、kokeWM の側の STALE の案は面の意味を広げるのでユーザーの決めとして handoff.md に勧め(今は採らない)とともに置いた(84.2 の J-4878)。

## 22. 門(2 回目)

85 章の J-4972。主の作業木の stage した木(1 つ目のコミットの上)で、包み(`flock build.lock`、`capped.sh --mem 16G`、`env --default-signal=INT,QUIT,HUP`、sccache と表示とバスを外す)の下(`target/m6/integ-4c/c2/`): `scripts/check.sh` rc 0(workspace の試験 6294 通り、0 落ち、21 無視)、`scripts/check-cs.sh` rc 0(xunit 616)、指紋、`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core` は GPU の試験 5300 が通り、重い `headless_color_budget` だけが落ちた(29 / 15316。1 本だけの回し直しも 38 / 15307 で落ち、土台 d3649bc4 の写しも 41 / 15306 で落ちた。1 つ目のコミットの門(84 章の J-4960)と同じく機械の今の GPU の仕事と読む。推論)、指紋、`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm` は e2e 717 と重い 16 が全部通った(soak の 10 分の形は I5 の区間ごとの判じで通り、本物のクライアントの煙は I5 の判じで 6 つとも通った)、指紋は前後で同じ。
