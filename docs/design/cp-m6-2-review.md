# CP-M6-2 の Codex の見直しと決め(1 回目と 2 回目。記録)

- ステータス: 記録(2026-10-24、CP-M6-2 の 1 回目の統合の時点。2 回目は 10 章(同じ日、2 回目の統合の時点))。波 1b(U3、U1 → U2、U0、K3、W1)と CP-M6-1 の直し(C1-1 ほか)の見直し。ブランチ `m3` の 49bbf2d の木。出どころは、仕分けと直しと統合の決めが A。ユーザーの決めに当たる指摘はない。
- 範囲: 524416e..49bbf2d の差分。束 D1 は `crates/koke-ui`(U1、U2。木の検べ、差分、状態と照合、layout と worker、FLIP、当たり、場面)、束 D2 は `crates/koke-text`(U3)と画像の置き場 `KC/app/policy/images*`(U0)、束 D3 は C# の段 3 の型(`policy/`。K3)、`KC/wm`(W1 の `wm::export`)、`crates/koke-policy`(CP-M6-1 の C1-1 の直し)、P0 の記録 `docs/research/evidence/m6-p0/`。
- 注(2026-10-24、2 回目): 2 回目は波 2a(f002668)の見直しで、10 章に書いた(Codex の 4 つの束 E1–E4、15 件、仕分けの後 major 5、minor 10。判断は judgment-log 71 章)。2b の物は CP-M6-3 で見る(10.8)。0–9 章は 1 回目のまま。
- 5 章の CP-M6-2 の観点(出力の変更の 1 つの操作と TEST、4 つのプロトコル、`Request::Toplevel` と workspace の commit の束、シェルの所属の出力、電源の理由、能力のビットと sandbox、宣言の組の段 3)は波 2a と 2b の物で、2b の統合の後の 2 回目で見る(judgment-log 69 章の J-3793)。この 1 回目は、頭の記録「波 1b」が「Codex の見直しは CP-M6-2」とした 1b の物と、CP-M6-1 の直しを見た。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m6-2/{D1,D2,D3}.md`(と `.err`、`.exit`、`.pid`)、直しの patch と報告と赤 `target/m6/cp2-fix/`(`D1.patch`、`D2.patch`、`D3.patch`、`red/D1/`、`red/D2-01/`、`red/D2-02/`、`red/D2-03/`、`red/D2-01-review/`、`red/D3-1/`、`D1-logs/`、`D2-logs/`、`D3-logs/`)、統合の記録 `target/m6/integ-cp2-2a/`。
- 判断: `docs/design/judgment-log.md` の 69 章(J-3774–J-3794。作業者の仮の番号を統合で割り直した。この記録は「69 章の J-xxxx」と章を添えて引く)。
- 略: m6-plan の略(`KC/`、`KP/`、`KI/`、`KR/`、`CS/`、`PROTO`)。`D1-n` は束 D1 の n 番目の指摘(D2 は `D2-0n`)。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 3 つの束(gpt-6.1-sol、medium、read-only。D1 は fast)。3 つとも 1 回目で終了コード 0(やり直しはない)。stderr の誤りは MCP の session の HTTP 501 と transport の行だけで、見直しに関わらない。Codex は読むだけで、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。
- **指摘**: 10 件(Codex の重さ: critical 3、major 6、minor 1)。
- **仕分けの後**: 10 件とも**確か**。cp-m6-0、0b、1 の指摘と計画の開いた項目に重なるものはない。**critical 0**、**major 7**(D1-1、D1-3、D1-4、D2-01、D2-02、D2-03、D3-1)、**minor 3**(D1-2、D1-5、D2-04)。下げたのは D1-1 と D2-01(critical → major)、D1-2(critical → minor)、D2-04(major → minor)。69 章の J-3790。
- **確かな major**: どれも波 2a の統合の前に閉じた(3 の 50)。直しの作業者 D1、D2、D3 が波 2a の作業者と並べて試験が先で直し、見直し手が軽く見直した(6 章。69 章の J-3791)。
- **minor**: 次の持ち主へ試験が先で(D1-2 と D1-5 は U5、D2-04 は U4。7 章。69 章の J-3792)。
- **ユーザーの決め**: どの直しもユーザーの決め(`MAX_NODES` 4096、ユーザーに見せた Aero の上限、layout の worker の答え)を変えない。
- **画像の置き場(U0)**、C# の型と写し、W1 の一覧、C1-1 の直しの深さ、P0 の記録には指摘がない(Codex の答えと仕分けの読み)。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| D1 | `koke-ui`(U1、U2) | gpt-6.1-sol、medium、fast、read-only | 128,183 | 2 / 2 / 1 | 0 / 3 / 2 | 5 / 0 / 0 / 0 |
| D2 | `koke-text`(U3)と画像の置き場(U0) | gpt-6.1-sol、medium、read-only | 132,505 | 1 / 3 / 0 | 0 / 3 / 1 | 4 / 0 / 0 / 0 |
| D3 | C# の段 3 の型(K3)、`wm::export`(W1)、C1-1 の直し、P0 の記録 | gpt-6.1-sol、medium、read-only | 163,620 | 0 / 1 / 0 | 0 / 1 / 0 | 1 / 0 / 0 / 0 |

- 仕分けは、引かれた行を 49bbf2d の木で読み直して確かめた(読むだけ。何も動かしていない)。D1 は koke-ui の `src/patch.rs`、`tree.rs`、`node.rs`、`style.rs`、`resolve.rs`、`scene.rs`、`hit.rs`、`worker.rs`、`limits.rs` と試験(patch、hit、tree)、koke-policy の `src/ui/patch.rs` と `check.rs`、m6-plan 4.3 の Aero の行、judgment-log J-3536、J-3651–J-3656、J-3660、J-3700–J-3721、J-3770、`cp-m6-1-review.md`。D2 は koke-text の `raster.rs`、`shape.rs`、`style.rs`、`worker.rs`、`fonts.rs` を、cosmic-text 0.19.0 の `SwashCache`、`FontSystem::get_font`、`FontFallbackIter::next_item` と fontdb 0.23.0 の `make_shared_face_data` / `make_face_data_unshared`(レジストリのソース)と照らし、judgment-log J-3686、J-3687、J-3725、J-3769、J-3770 と前の CP の記録。D3 は `TierGate.cs`、`GenerationalPolicy.cs`(`Decide` と `ReplyOf`)、`Tier3SdkTests.cs`、Rust の `check.rs::version`、`bundle.rs` の版 1 の試験、`wire/convert.rs` の `TryFrom<pb::Command>`、`m6-stage3-freeze.md` 2 章。
- 下の 3–5 章の表は仕分けの表のまま(束ごとに列の形が少し違う)。

## 2. 仕分けの規則

- 重さは 65 章の J-3536 と同じ: **critical** は普通の入力で kokeWM が落ちうるもの、**major** は案のとおり作ると普通の使い方で間違うもの、資源が縛られないもの、凍結の前に決めないと意味が決まらないもの。**minor** は普通の構成で届かないもの、試験だけが足りないもの、ラベルと記録の問題。
- 49bbf2d では `koke-ui` と `koke-text` に kokewm の使い手がなく(U4、U5 が結ぶ)、ホストの入力は先に K1 の検べを通る。公開の API で入力の決める再帰や資源の上限がないものは、結ぶ前に直す major とした(D1-1、D2-01)。
- ユーザーの決めを変える決めはしない。
- 確かな critical と major が開いている間は、それに依る次の波を始めない(3 の 50)。この CP では直しの作業者を波 2a の作業者と並べ、直しを 2a の統合の前にコミットする。

## 3. 束 D1(`koke-ui`)

| ID | Codex の重さ | 仕分けの重さ | 判定 | 指摘 | 場所 | 直し(試験が先) | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| D1-1 | critical | major(下げた) | 確か | `Tree::patched` は全部の操作を検べずに当て、最後に一度だけ `Tree::new` を呼ぶ。そのため途中の木の深さとノード数に上限がない。32 段の鎖を前の鎖の先に挿し続けると、`find`、`remove`、途中の木の drop の再帰でスタックが溢れうる。途中で規則に反してから戻す差分(NaN から有効な値、深さ 65 から 64、4097 から 4096)も通る。K1 が J-3651 で採った操作ごとの規則(4.3、ADR-031 決定 8)と J-3701 の「K1 と同じ規則」に反する。CP-M6-1 の C1-1 と同じ種類だが、直しと並んで作った別のコード(重複ではない)。ホストの入力は先に K1 の操作ごとの検べを通り、49bbf2d では koke-ui に使い手がないので、主のループは落ちない。だから major に下げた。ただし公開の API で再帰に上限がなく(J-3655 と同じ理由)、U5 で繋ぐ前に直す | `crates/koke-ui/src/patch.rs:98-107`、`:120-131`、`:192-212`、`Instance` `:236-249` | 赤の試験を `tests/patch.rs` に、場所の差分(`Tree::patched`)と窓の差分(`with_diff`、`rebased`)の両方で書く。深いものは capped.sh で 1 本だけ回す: 32 段の鎖の Insert を 1024 個(49bbf2d では abort)、深さ 65 から 64、4097 から 4096、NaN から有効な値。どれも全部を断って元の木が残ることを見る。知らない ID への操作が持ち込む値は見ない(J-3652)。実装は K1 と同じにする: 前の木を 65 / 4097 で打ち切って測る。深さも返す反復の find で当てる先を探す。持ち込む部分木は写す前に反復で打ち切って測る。どの操作の後も深さ 64 以下、ノード 4096 以下を保つ(`Replace` は取り除く分を引く)。持ち込む値はその操作で検べる(部分木、`SetStyle`、`SetText`、`SetInsets`、`UpdateNode`。葉にするときは `ChildrenOfLeaf`)。木の全体でしか見えない規則は最後の `Tree::new` に残す。表、architecture.md、judgment-log を改める | 触れない |
| D1-3 | major | major(そのまま) | 確か | `Tree::new` は 4.3 の Aero の構造の上限(止め 2–8、クランプの後に昇順、影 4 つまで、1 つの窓のぼかしのノード 4)を見ない。これは J-3700 に反する。止めの数が外れた塗り、降順の塗り、影やぼかしのノードがいくつでもある木が検べを通る。影が 257 を越えると `i as u8` が折り返し、1 つのノードの要素の ID(3 の 54)が重なる。影の数に上限がないので、描く物も 4.11 の予算の前提を越えて増える。今は K1 の check.rs が断るのでホストの入力は届かないが、描く道は `Tree` の不変条件を頼る | `crates/koke-ui/src/tree.rs:349-360`、`style.rs:191-197`、`resolve.rs:207-248`、`scene.rs:277-281` | 赤の試験を `tests/tree.rs` に、base、hover、pressed、全部の case の層で書く: 止め 1 と 9 は断り、2 と 8 は通す。[0.5, 0.5] は通し、[0.6, 0.4] は断る。[1.5, 1.2] は断り、[1.2, 1.5] は通す(どちらも [1, 1] にクランプされる)。影 4 は通し 5 は断る。ぼかしのノード 4 は通し 5 は断る(K1 と同じ数え方)。窓の差分で 5 つ目を足すのも断る。scene の (node, part) が重ならないことも試験にする。実装: limits.rs に K1 と同じ値の上限、`TreeError` に 4 つの種類を足し、`check_style` と `check` のぼかしの数えで断る。表と doc も改める | 触れない |
| D1-4 | major | major(そのまま) | 確か | `band_edges` は角の届きを軸ごとに別々に足すので、一辺が 2×max(16, 帯) 論理 px より小さいリサイズの箱では向かいの辺が一緒に返る。例: 20×100 の (10,1) は top+left+right。100×25 の (1,10) は left+top+bottom。帯が箱の半分より太いと top+bottom。xdg の resize_edge にない組なので、U6 はリサイズの向きを決められない。小さいリサイズのノードや狭い窓という普通の宣言で起きる | `crates/koke-ui/src/hit.rs:220-242` | 赤の試験を `tests/hit.rs` に書く: 上の 2 つの点、帯 32 で高さ 40 の箱、真ん中の等しい距離の点(決まった優先)。32 未満の箱と帯より小さい箱を掃いて、`!(left && right) && !(top && bottom)` と、帯の中では空でないことを見る。実装: 帯の判定と角の延長の両方で、軸ごとに近い方の 1 辺を選んでから組み合わせる。hit.rs の表(J-3712)に注を足す | 触れない |
| D1-2 | critical | minor(下げた) | 確か | 深すぎる宣言を断るとき、`Tree::new` が持っている `Decoration` は普通の Drop で再帰して落ちる。反復の検べが届いていない深さもこの再帰で落とすので、とても深い `Node` の鎖ではスタックが溢れうる。4097 を越える木では、誤りの数を出すために全部を数え直す。minor に下げた理由: 深い木は呼び手がもう作った値で、ほかのどこで落としても同じく再帰する(`Tree::new` だけの問題ではない)。ホストの入力は K1(wire の再帰と深さ 64)の後でしか届かない。`patched` の途中の木は D1-1 で直る | `crates/koke-ui/src/tree.rs:183-186`、`:274-281`、`:248-264`、`node.rs:112-140` | 赤の試験(capped.sh で 1 本だけ回す): 反復で作った 200,000 段の鎖を `Tree::new` に渡し、`TooDeep` が返って試験が終わる。子が 100 万の root は数え直しに頼らず `TooManyNodes(n)`(n ≥ 4097)になる。実装: 断るときは木を反復でばらす(`impl Drop for Node` は patch.rs の `..node.clone()` を壊すので使わない)。`TooManyNodes` の数は K1 と同じく 4097 の下限にする(J-3655)。walk は深さごとに子の iterator を 1 つ持つ形にしてもよい | 触れない |
| D1-5 | minor | minor(そのまま) | 確か | worker.rs の doc は「見ている revision より新しい結果を当てる」と書いている。これは CP-M6-1 の C3-5 で捨てた revision だけの比べで、J-3660 の token の完全一致に反する。同じ宣言の revision の中でもリサイズ、`present`、文字の測りで入力は変わる。照らしの実装は U5 の持ち物(J-3770)なので、今直すのは公開の API の doc だけ | `crates/koke-ui/src/worker.rs:9`、`:24-32` | doc だけを改める(振る舞いは変えない): `key` は実体とその世代を運ぶ。`revision` は layout の入力が変わるたびに呼び手が進める求めの番号。待つ token と (key, revision) が等しい結果だけを、当たりと insets と 1 組の scene の revision で公開し、ほかは捨てる。J-3660 と J-3770 を引く | 触れない |

- 仕分けの読み: Codex は HEAD 49bbf2d だけを読み、何も動かしていない。5 件とも 49bbf2d を `git show` で読んで確かめた(読むだけ)。D1-1 は CP-M6-1 の C1-1 と同じ種類の誤りだが別のコードで、波 1b が koke-ui を C1 の直しと並んで作り、J-3651 を写していなかったので、J-3701 の「K1 と同じ規則」が成り立たなくなっていた。D1-5 は J-3770 がもう token の照らしの実装を U5 に渡していて、直すのは doc だけ。
- 直しの作業者に渡したのは D1-1、D1-3、D1-4(major)。D1-2 と D1-5(minor)は 7 章で U5 に回した(69 章の J-3792。表の「直し」の列は U5 でそのまま使う)。

## 4. 束 D2(`koke-text` と画像の置き場)

| ID | Codex の重さ | 判定 | 重さ(見直し) | 要旨 | 場所 | 扱い |
|---|---|---|---|---|---|---|
| D2-01 | critical | 確か | major(下げた) | glyph の像の溜めが件数だけで縛られ、箱の外の glyph も像にして溜める。256 px、Clip、高いスケールでは GiB 単位になる | raster.rs:147-151、shape.rs:272-274、shape.rs:119-120(J-3686) | マージの前に直す。試験が先。箱の外の glyph を飛ばし、glyph_images を Bound{count, bytes} にして、get_image_uncached とバイトで縛る LRU に替える。今は結線の前で届かないので critical から下げた |
| D2-02 | major | 確か | major | フォントの勘定が最後の glyph の face だけを数え、fallback の候補と "Ag" で読んだ face を数えない。上限が働かない | shape.rs:241、380-390、362-378 | マージの前に直す。試験が先(U+E000 で 4 面を読む)。db の Source::SharedFile をファイルごとに数え、それを勘定の唯一の出どころにする。上流の hook は採らない |
| D2-03 | major | 確か | major | 上限を越えて FontSystem を作り直しても、db の SharedFile(mmap)が残る。勘定だけが 0 に戻る | shape.rs:400-404 | マージの前に直す。試験が先(作り直しの後に、残る SharedFile を検べる)。db に渡す前に make_face_data_unshared を呼ぶ。D2-02 と一緒に直す |
| D2-04 | major | 確か | minor(下げた) | 先頭の置き換えでバイトを越えると、後ろの古い求めを捨てない(J-3687 と違う) | worker.rs:297-301、312-321 | 直しの波で直す。試験が先(A/B の場合)。今の id 以外の一番古いものを position で探して捨てる。既定の上限では届かないので major から下げた |
| (U0 の画像の置き場) | — | 指摘なし | — | ハッシュ、事前の検べ、予算、pin、ImagesEvicted、再アップロード。鍵を再検算しないのは J-3725 の決定 | — | 記録だけ |

- どれもユーザーの決定には触れない(J-3686 と J-3687 はどちらも作業者の決定 A)。cp-m6-0、cp-m6-0b、cp-m6-1 の見直しと重なる指摘はなく、波 2/3 の予定の項目にも入っていない。CP-M6-1 の C3-6 の L2 は J-3769 で U4 に回したとして、Codex は重ねて指摘していない。
- D2-04 の「直しの波で直す」は、直しの作業者 D2 の範囲(D2-01–D2-03)に入れず、minor として U4 に回した(7 章。69 章の J-3792)。

## 5. 束 D3(C# の段 3 の型、`wm::export`、C1-1 の直し、P0 の記録)

| ID | Codex の重さ | 判定の重さ | 判定 | 何が悪いか | 場所 | 直し(試験が先) | ユーザーの判断 |
|---|---|---|---|---|---|---|---|
| D3-1 | major | major(変えていない) | 確か | 段 2 の接続で、`Reply.Run` の中の `UiDeclare` と `UiPatch` が TierGate を素通りする。`TierGate.Reply` が `version >= 2` で早く return するので、命令を落とす枝が版 1 でしか走らない。凍結の表 2 章(段 2 には UI の命令を送らず、種類ごとに 1 回 WARN)に反する。今の kokeWM は命令ごとに NotInVersion で断るので Focus は残るが、WARN は 1 回ではなくなる。段 2 の古いビルドでは `Command.kind` がないとして返事全体が捨てられ、一緒の Focus も失われる | `policy/Koke.Policy.Host/TierGate.cs:83-90`、`GenerationalPolicy.cs:129`、`:385` | 先に 2 つの試験を足して赤を確かめる。`TierGateTests`: 段 2 では Commands の返事から UI の命令が落ちて Focus が残り、WARN は 2 行。段 3 では全部が残る。`Tier3SdkTests`: `Decide` が `Reply.Run` を返すときの結合の試験(段 2 と 3)。そのあと `Reply` の頭で、どの版でも Commands の返事に `Commands()` をかけてから版 2 以上の早い return を置き、switch の Commands の枝を消す | なし |

- 重複の照らし: cp-m6-0、0b、1 の指摘と m6-plan の残りの項目に同じ指摘はない(K3 の注では、この道は直したことになっている)。ほかの焦点(C# の型と写し、W1、C1-1 の深さの直し、P0 の記録)は Codex が欠陥なしとしており、こちらで足す指摘もない。

## 6. 直しと試験(確かな major)

| ID | 誰が | 直し | 試験(赤を先に見た) | 判断 |
|---|---|---|---|---|
| D1-1 | 作業者 D1(見直し手は直しなし) | `Tree::patched` はどの操作も当てるときに検べ(`Patched` がノードの数を次の操作へ運ぶ)、持ち込む部分木は clone の前に再帰しないで深さ 65、ノード 4097 で打ち切って測る(`size`)。`placed` が親の深さ + 部分木の深さ ≤ 64 と、ノードの数の和 ≤ 4096 を見る(`Replace` は取り除く分を引く)。ノードの探しは再帰しない(`path_to`、`at_path`。深さ優先の最初の一致は前と同じ)。持ち込むもの(ID 0、部分木の中の ID の重なり、箱でないノードの子、文字の長さ、case の数、印、スタイル、insets の場合分け、子を持つノードを箱でなくする `UpdateNode` の `ChildrenOfLeaf`)は `tree::Parts` で 1 つずつ検べ、`Tree::new` も同じ `Parts` を使う。知らない ID の操作は持ち込むものを見ない(J-3652)。木の全体の規則(木の全体の ID の重なり、`ClientArea` の数とその上の `present`、木の文字の和、ぼかしのノードの数)は最後の `Tree::new` | `crates/koke-ui/tests/patch.rs` の `a_patch_that_grows_deep_by_shallow_inserts_is_refused_whole`(深い 1 本。49bbf2d では stack overflow の abort で、名指しで 1 本だけ回した)、`a_patch_past_the_depth_cap_that_comes_back_is_refused`、`a_patch_past_the_node_cap_that_comes_back_is_refused`、`a_style_that_is_not_finite_is_refused_though_set_back`、`what_an_operation_brings_is_checked_as_it_applies`(9 つの場合を、場所の差分、窓の差分、錨のない木から当て直した窓の差分の 3 つの道で)、`an_operation_on_an_unknown_id_brings_nothing_to_check`(今の振る舞いを守る試験で、49bbf2d でも緑)。赤は `target/m6/cp2-fix/red/D1/`(値の食い違いで 13 本、深い 1 本は abort) | 69 章の J-3774–J-3777 |
| D1-3 | 作業者 D1 | `limits.rs` に K1 と同じ値と名の `STOPS`(2..=8)、`MAX_SHADOWS`(4)、`MAX_BACKDROP_NODES`(4)。`TreeError` に `StopCount`、`StopsOutOfOrder`(0..=1 にクランプした後で比べ、等しいのは昇順)、`TooManyShadows`、`BackdropNodes`(ノードのどれかのスタイルが持てば 1 つ。木の全体で、窓の木は差分の後で数える)。場面は始めの `MAX_SHADOWS` の影だけを描き(`Animator` の見た目も)、部品の番号は `u8::try_from` | `tests/tree.rs` の `a_gradient_has_2_to_8_stops`、`stops_ascend_after_their_clamp`、`a_style_has_at_most_4_shadows`、`a_tree_has_at_most_4_nodes_with_a_backdrop`、`a_windows_diff_may_not_bring_a_fifth_backdrop_node`(base、hover、pressed、case の全部の層で)、`tests/scene.rs` の `every_item_has_its_own_element_id`(影を 300 返す `Animator` で、49bbf2d では要素の ID が重なった) | 69 章の J-3778–J-3781。直しの案の「`[1.5, 1.2]` は断る」と違い、K1 と同じく受ける(J-3779) |
| D1-4 | 作業者 D1 | `band_edges` は帯の判定と角の延長の両方で、軸ごとに近い方の 1 辺を選んでから組み合わせる(等しければ左か上)。大きな箱では前と同じ | `tests/hit.rs` の `a_narrow_box_resolves_each_axis_to_its_nearer_side`、`a_band_wider_than_half_the_box_takes_the_nearer_edge`、`opposite_edges_never_come_together`(小さな箱の大きさと帯を掃く) | 69 章の J-3782 |
| D2-01 | 作業者 D2、見直し手(試験 1 本) | 新しい `koke-text` の `GlyphImages`(cosmic-text の `CacheKey` の鍵で件数とバイトの LRU。`SwashCache::get_image_uncached` で描き、`image_cache` は使わない。1 枚で予算を越える像は描いて溜めない)。`TypesetterLimits::glyph_images` は `Bound { count: 4096, bytes: 8 MiB }`(推論)。`raster::rasterize` は、送りの幅を両側に 1 em ずつ広げた範囲が 0..幅にかからない glyph を描かない | `shape::tests::only_glyphs_near_the_box_are_rasterized_within_the_images_bytes`、`glyph_images_stay_within_their_bytes_across_sizes`、`glyphs::tests` の 2 本(件数で追い出す、予算を越える像は残さない)。見直し手が足した `glyphs_far_from_the_box_are_not_rendered`(写しで飛ばしを外すと作業者の試験は緑のままだった。新しい試験は 26 対 2 で落ちた。`red/D2-01-review/`) | 69 章の J-3783、J-3786、J-3787 |
| D2-02 | 作業者 D2、見直し手(doc) | フォントの勘定(`Typesetter::usage().1`、`Accounts::fonts`)は db の `Source::SharedFile` だけから、path ごとに 1 度、mmap の長さで数える(TTC は 1 つ)。上限は次の組の前に守る(事後)。`note_faces` と `faces_read` は消した。見直し手が `koke_text::Accounts` の doc を「読んだフォントのファイルと mmap のバイト」に直した | `shape::tests::every_font_file_a_shape_reads_is_counted`(U+E000 で 4 つのファイルを読む。49bbf2d では 1) | 69 章の J-3784 |
| D2-03 | 作業者 D2 | `keep_faces_bound` は `into_locale_and_db` の後で `SharedFile` の face を `make_face_data_unshared` で戻してから新しい `FontSystem` を作り、swash の scale context も作り直す(`GlyphImages::release_fonts`)。像は残す(フォントのデータを持たず、同じ db で face の id は変わらない) | `shape::tests::a_rebuild_unmaps_the_files_read_before`(49bbf2d では 2 つのファイルが mmap のまま) | 69 章の J-3785 |
| D3-1 | 作業者 D3(見直し手は直しなし) | `TierGate.Reply` は `if (version >= 2) return reply;` の前で、どの版でも `Commands` の返事を `Commands()` に通す(命令ごとの `VersionOf` で落とし、種類ごとに 1 回 WARN)。switch の `Commands` の枝を消し、版 1 の `Manage` と `ActivateGroup` の枝は残す。試験のために `RecordingPolicy` に `RunAnswers` の列(空なら今までどおり `Reply.Run([])`) | xunit `TierGateTests.AVersion2ReplyDropsUiCommandsButKeepsOlderCommands`(版 2 は `[Focus]` と WARN 2 行、版 3 は全部、版 1 は版 1 と遷移のない版 2 の命令)、`Tier3SdkTests.TheUiCommandsACallbackRunsGoToASessionOfStage3Only(2, 3)`(`GenerationalPolicy.Decide` を通る結合の試験)。赤は段 2 の場合だけ(`red/D3-1/`) | 69 章の J-3788、J-3789 |

- 作業者の門: D1 は `scripts/check.sh` rc 0(試験 5375 本)、D2 の見直し手の回は rc 0(5367 本)、D3 は `check.sh` rc 0(5360 本)と `check-cs.sh` rc 0(xunit 464 本)。GPU の試験の要る変更はない(`koke-ui` と `koke-text` は L0、`TierGate` は C#)。どの作業者も、`nohup` で始めた 1 回目の門が無視の SIGHUP を受け継いで e2e の signal の試験で止まったら、自分の process だけを PID で止めて回し直した(68 章の J-3772 の形)。統合の門は 9 章。

## 7. 後に回すもの(minor と見直し手の注)

| ID | 行き先 | 中身 | 理由 |
|---|---|---|---|
| D1-2 | U5 | 深すぎる宣言を断るとき `Tree::new` が持つ値を反復でばらす、`TooManyNodes` の数を 4097 の下限に(3 章の表の「直し」の列) | U5 が `koke-ui` をホストの入力で結ぶ。ホストの入力は K1 の後で深さ 64 まで |
| D1-5 | U5 | `koke_ui::LayoutWorker` の doc を J-3660 の token の完全一致に(doc だけ) | `LayoutToken` の照らしは U5 の持ち物(68 章の J-3770) |
| D2-04 | U4 | `TextWorker` の列で先頭の置き換えがバイトを越えたら、今の id の外の最も古い求めを捨てる(J-3687)。A/B の場合の L0 | U4 が `TextWorker` を結ぶ次の持ち主。既定の上限では届かない |
| D1 の見直し手の注 | U5、U8 | `Node` の derive の Drop は再帰する(ホストの入力は深さ 64 まで)。`Animator` の `Look` は `STOPS` を越える止めの塗りを返しうる(場面は影だけを縛る) | 描く側で止めを縛るかは塗りの道(U8)と再生(U5)で決める |
| D2 の見直し手の注 | U5 の測り | どのフォントにもない字の 1 回の組は全部のフォントを読みうる(上限は次の組の前に守る。69 章の J-3784)。続く題で作り直しが毎回起きないかを見る | 69 章の J-3784 と ADR-031 決定 18 の注にある既知の形 |
| D3 の見直し手の注 | 直さない | `RecordingPolicy` の class の doc の 1 行が約 150 字 | 見た目だけ |

- どれも試験が先。minor なので次の波を止めない(3 の 50)。m6-plan 5 章の U4、U5、U8 の行の注。69 章の J-3792。

## 8. CP-M6-2 の 2 回目と暦

- 5 章の CP-M6-2 の観点は波 2a と 2b の物で、2b の統合の後の 2 回目で Codex に見せる(69 章の J-3793)。注(2026-10-24): 2 回目は 2b と並べて 2a の木だけを見た。2b の物は CP-M6-3 で見る(10.8。71 章の J-3948)。
- 暦の見直し(68 章の J-3771 の「CP-M6-2 で見直す」)は、波 1b と波 2a の実測を合わせて波 2a の統合でした(m6-plan の頭の記録「波 2a」、judgment-log 70 章)。

## 9. 門

- **門**(主の作業木の stage した木。69 章の J-3794。記録は git の外の `target/m6/integ-cp2-2a/c1/`): `scripts/check.sh` rc 0(試験 5382 本が通り、落ち 0、ignored 17。fmt、clippy、check-deps、check-forbidden、check-spdx も ok)、`scripts/check-cs.sh` rc 0(xunit 464 本)、`scripts/check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core` rc 0(GPU の試験 4485 本と重い 1 本)、`-p kokewm` rc 0(e2e 612 本と重い 14 本)。どの GPU の回の前後も指紋は変わらない(差 0)。門は `env --default-signal` の wrapper で始めた。
- 波 2a の 5 つの patch と合わせた木は、先に写しの作業木で `check.sh` rc 0(試験 5445 本)と `check-cs.sh` rc 0(xunit 518 本)を通した(70 章の J-3918)。
- **改めた文書**: この記録(新)、m6-plan(頭の記録「CP-M6-2(1 回目)」、5 章の CP-M6-2 の注と U4、U5、U8 の行の注。4.11 の shape の溜めの行の注は作業者 D2)、ADR-031 の決定 18 と 19 の注(作業者 D2)、`docs/architecture.md`(作業者)、`docs/design/m6-stage3-freeze.md` 2 章の注(作業者 D3)、judgment-log 69 章と変更の記録、handoff.md。

## 10. 2 回目(波 2a の見直し)

- 範囲: 49bbf2d..f002668 の波 2a の差分(コミット「M6 wave 2a」)。束 E1 は W7 の芯(`KC/app/output_change.rs`、`KC/app/tty/heads_change.rs`、`changes.rs`、`arbitration.rs`、`heads.rs`)と W2(`ClientCaps` の 4 つのビット)、束 E2 は K2(段 3 の app の結線、`KC/app/policy*`、`Request::Toplevel` の決定点 `toplevel.rs`)、束 E3 は W5 の純粋な部分(`KC/app/shell/workspace/`)、束 E4 は K4(C# の宣言の作り手、先の評価、差分、画像の API。`policy/`)。ブランチ `m3` の f002668 の木。
- 2b の物(4 つのプロトコルの結線、電源の理由の結線、K4 の残り)は 2b の作業者と並べて回したので、この回は見ていない。5 章の CP-M6-2 の観点のうち 2b の物は CP-M6-3 で見る(10.8。judgment-log 71.5 の J-3948)。
- 元の記録(どれも git の外。要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m6-2b/{E1,E2,E3,E4}.md`(と `.err`、`.exit`、`.pid`)、直しの patch と報告と赤 `target/m6/cp2b-fix/`(`E1.patch`、`E2.patch`、`E4.patch`、`red/E1-1/`、`red/E2-1-l0/`、`red/E2-1-l2/`、`red/E4/`、`red/E4-review/`、`E1-logs/`、`E2-logs/`、`E4-logs/`)、統合の記録 `target/m6/integ-cp2b-2b/`。
- 判断: judgment-log 71 章(J-3926–J-3951。作業者の仮の番号を統合で割り直した。71.1 はユーザーの答え)。`E1-n` は束 E1 の n 番目の指摘(E4 は `E4-0n`)。

### 10.0 要約

- **回した**: 4 つの束(gpt-6.1-sol、medium、read-only。E3 は fast)。4 つとも 1 回目で終了コード 0(やり直しはない)。stderr の誤りは MCP の session の後始末の DELETE が HTTP 501 を返した 1 行と transport の行だけで、見直しに関わらない。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。
- **指摘**: 15 件(Codex の重さ: critical 0、major 15、minor 0)。
- **仕分けの後**: 15 件とも**確か**。cp-m6-0、0b、1、2(1 回目)の指摘と計画の開いた項目に重なるものはない(E3-1 の最後の 1 文だけは 2b の W5 の L2 の項目と同じ中身)。**critical 0**、**major 5**(E1-1、E2-1、E4-01、E4-03、E4-06)、**minor 10**(E1-2、E1-3、E2-2、E2-3、E3-1、E4-02、E4-04、E4-05、E4-07、E4-08。どれも major から下げた)。71.5 の J-3947。
- **確かな major**: どれも波 2b の統合の前に閉じた(3 の 50)。直しの作業者 E1、E2、E4 が波 2b の作業者と並べて試験が先で直し、見直し手が軽く見直した(E4 の見直し手は E4-01 の残りを 1 つ直した。10.6。71.2–71.4)。
- **minor**: CP-M6-3 の前の直しの束と U5 へ、試験が先で(10.7。71.5 の J-3949)。
- **ユーザーの決め**: どの直しもユーザーの決めを変えない(E4 の J-3882、J-3912、J-3917、J-3920 はどれも出どころ A)。同じ回にユーザーが 70.1 の J-3814 と J-3815 に答えた(71.1。2b の W7 の protocol が入れた)。
- **指摘のないもの**: W2 の能力のビットには漏れがない(Codex の所見に同意。実の global の見える側の試験は今は空でも通るが、2b の留保 J-3921 のとおり 2b の global が入って意味を持つ)。`Welcome.ui_limits` は ADR-022 決定 3 の追加の規則のとおり。CP-M6-2 の 1 回目の D3-1 は直っている(`Reply.commands` は版の早い return より前に `TierGate` を通る)。画像の pin と組み直しの期限と答えは U5 の持ち場(J-3843)。

### 10.1 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| E1 | W7 の芯(出力の変更の 1 つの操作と TEST)、W2 | gpt-6.1-sol、medium、read-only(約 2 分) | 175,058 | 0 / 3 / 0 | 0 / 1 / 2 | 3 / 0 / 0 / 0 |
| E2 | K2(段 3 の app の結線、`Request::Toplevel`) | gpt-6.1-sol、medium、read-only | 155,488 | 0 / 3 / 0 | 0 / 1 / 2 | 3 / 0 / 0 / 0 |
| E3 | W5 の純粋な部分(workspace の模型と commit の束) | gpt-6.1-sol(Codex v0.163.0)、medium、fast、read-only | 89,430 | 0 / 1 / 0 | 0 / 0 / 1 | 1 / 0 / 0 / 0 |
| E4 | K4(C# の宣言の作り手、先の評価、差分、画像の API) | gpt-6.1-sol、medium、read-only | 137,689 | 0 / 8 / 0 | 0 / 3 / 5 | 8 / 0 / 0 / 0 |

- 仕分けは、引かれた行を f002668 の木で読み直して確かめた(`git show`。読むだけで、何も動かしていない)。E1 は `heads_change.rs`、`changes.rs`、`arbitration.rs`、`heads.rs` の adopt と `Adoption`、`outputs.rs` の `roll_back`、`output_config::configure`、`tty/vrr.rs` の `HeadVrr`。E2 は `toplevel.rs`(`TaskbarRequests::asked`、`ask_taskbar`、`taskbar_allowed`、`taskbar_set_mode`)、`app/policy.rs`(`apply_commands_then`、`transition_by_rules`、`tell_ui_click`)、`m6-stage3-freeze.md` 3 章、ADR-031 決定 44 の CP-M6-0 の注、judgment-log J-3703、J-3840、J-3842、J-3843。E3 は `commits/tests.rs`、`app/policy.rs` の `apply_group_switch`、`koke-policy/src/check.rs`。E4 は `Precompute.cs`、`Decorations.cs`、`TreeDiff.cs`、`Resolver.cs`、`UiImage.cs`、`GenerationalPolicy.cs` と Rust の `koke-policy` の `ui/patch.rs`、`check.rs`、`limits.rs`、`ui/declared.rs`、`koke-ui` の `patch.rs`。
- 下の 10.2–10.5 の表は仕分けの表のまま(束ごとに列の形が少し違う)。

### 10.2 束 E1(W7 の芯と W2)

| ID | Codex の重さ | 判定 | 重さ | 指摘 | 場所 | 直し(試験が先) | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| E1-1 | major | 確か | major(そのまま) | configure 自身の戻しは、head を前の mode で採り入れ直すだけ。それでも操作はすぐ RolledBack を返す。採り入れは power をいつも On にするので、DPMS off の head は点いたまま、shown は Off のまま残る。戻しの間に断られた HDR も捨てられる(結果は RolledBack、shown は HDR のまま)。下位の振る舞いは kokectl の want と前から共通だが、『全部戻した』という契約は波 2a で入った。J-3822 とは重ならない | heads_change.rs:87-92、heads.rs:879-895 と 1021、changes.rs:205-207、outputs.rs の roll_back | 赤: (a) DPMS off の DP-2 と、後で失敗する DP-4 の mode の変更。(b) 戻しの採り入れでだけ HDR が断られる場合。HeadPower、HDR の駆動、shown、望みを見る。直し: configure_heads が、戻しで採り入れ直した head の実の電源と色を shown に入れて返す(refused_color は照らしの後まで残す)。Err(Refused) の道も put_heads_back に入れ、電源と色を照らしてから RolledBack か RollbackFailed に決める。m6-output-change 2 章の 6 に注を書く | なし |
| E1-2 | major | 確か | minor(下げた) | 部分の成功の自分の戻しが Err で失敗すると、shown は候補のまま残る。レイアウトだけ変わる head の実のフレームは前のままで、Snapshot と入力と描画の座標が食い違う。2 回の失敗が要り、RollbackFailed はもともと劣った状態なので下げた | heads_change.rs:99-108 と 119-134、changes.rs:453-496 | 赤: DP-2 の mode と、DP-4 の位置かスケールだけの変更。DP-2 の色の段を断らせ、戻しの chain の作成も失敗させる。shown.frame()、runtime の output_frame、描画のフレームが等しいことを見る。直し: put_heads_back の Ok と Err の両方の後(E1-1 と同じ出口)で、条件なしに lay_out_heads() を呼ぶ | なし |
| E1-3 | major | 確か | minor(下げた) | 候補の adaptive_sync は TEST にも最初の modeset にも入らず、どちらも今の asked で動く。NeedsModeset の head に VRR off と mode の変更を求めると、VRR on のまま Applied になる。起きるのは NeedsModeset の head と mode の変更の組だけで、adaptive_sync は当たった値を出すので client に偽の値は見えない。だから下げた | heads_change.rs:187 と 88、arbitration.rs:151-162、heads.rs:730-742 と 924-930、vrr.rs:404-415 | 赤: NeedsModeset で VRR on の head に、VRR off と mode の変更を求める。TEST の EndState.vrr と最初の modeset の VRR が false であることを見る。直し: 候補の VRR を副作用なしに計算して Candidate に持たせ、desired と組で starts と Adoption に渡す。戻しには前の値を渡し、test は方針の状態を変えない | なし |

- 仕分けの読み: gpt-6.1-sol、medium、1 回目で終了コード 0(やり直しなし、約 2 分、175,058 tokens)。stderr は MCP の session の DELETE に HTTP 501 が返った transport の行だけで、見直しには関わらない。Codex は読むだけで、ビルドも試験も動かしていない。指摘は major 3 件。3 件とも f002668 の木で確かめた(heads_change.rs、changes.rs、arbitration.rs、heads.rs の adopt と Adoption、outputs.rs の roll_back、output_config::configure、tty/vrr.rs の HeadVrr)。3 件とも確か。cp-m6-0、cp-m6-1、cp-m6-2(1 回目)の指摘と計画の開いた項目に重なるものはない。J-3822(configure 自身の戻しの失敗の L2 を波 2b へ回した)は近いが、写しの試験の話で、下位の戻しが電源と色を戻さないことには触れていないので重複ではない。重さは E1-1 を major のまま、E1-2 と E1-3 を major から minor に下げた(理由は各指摘の欄)。E1-1 と E1-2 は同じ出口(結果を決める前に、実の状態と shown をそろえる 1 か所)で直せるので、まとめて直すとよい。W2(権限のビット)には漏れがないという Codex の所見に同意する。実の global の可視性の試験が今は空でも通る点は、波 2b の留保(J-3921)として扱った。ユーザーの決めに当たる直しはない。
- 直しの作業者に渡したのは E1-1(major)。E1-2 と E1-3(minor)は 10.7 で CP-M6-3 の前の直しの束に回した(表の「直し」の列はそのまま使う)。

### 10.3 束 E2(K2)

| ID | Codex の重さ | 仕分けの重さ | 判定 | 指摘 | 場所 | 直し(試験が先) | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| E2-1 | major | major | 確か | 同じ窓・同じ種類の新しい求めが早期 return(行 0c の変化なし、行 0f の lock 中の activate)で終わると、古い未回答の求めが残る。凍結の表 3 章の行 6「新しい求めが勝つ」に反する。未回答の SetMinimized(true) の後に (false) が来ると、古い true の許可か 100 ms の時間切れで最小化され、最後の求めと逆になる。lock では A の許可の `Allowed(along)` が B の `Ask` を置き換え、解除時に古い along が走る | `KC/app/policy/toplevel.rs:201-223`(`ask_taskbar`)、`TaskbarRequests::asked` 135-148、`taskbar_allowed` の lock の枝 290-296 | L0: `cancel_asked` で同じ窓・同じ種類だけが消える。L2(tier3)を赤で確認: true→false の後に古い許可が来る、true→false の後に時間切れ、Activate A → lock → B → A の許可 → 解除。どれも最後の求めのとおりで、古い答えは `AnswerDropped`。直し: mapped の確認の直後、`changes_nothing` と lock の判定より前に、同じ窓・同じ種類の未回答を取り消す。凍結の表の行 0c と 0f、mod の表、judgment-log に追記 | なし |
| E2-2 | major | minor(下げた) | 確か | `tell_ui_click` が通知時の `ui_revision(slot)` を付ける。ADR-031 決定 44 の CP-M6-0 注と凍結の表 1 の「押したときの宣言の revision」に反する。押下 → 同じ ID で再宣言 → 解放で、新しい revision が付き、古い押しが新しい callback に渡る。J-3842 も「今の revision」と記録している | `KC/app/policy.rs:1225-1247`(1235)、judgment-log J-3842 | L2(tier3): 宣言(rev 1) → 押下 → 同じ ID で再宣言(rev 2) → 解放。rev 1 で送るか、取り消して送らないかのどちらかで、2 は送らない。直し: 押下時の識別(slot、window、node、revision)を受け取る形にし、U5 の押しの集合が押下時の revision を持つ。J-3842 を直す。下げた理由: 本番の呼び手が U5/U6 までない。押下中の再宣言はホットリロードで space、rebuild_on、match、default_package が変わるときだけで、普通の構成では届かない。持ち主は U5(受け口の形は今直しても安い) | なし |
| E2-3 | major | minor(下げた) | 確か | タスクバーの最大化・fullscreen の許可で、STATE の遷移を `along` を当てる前の規則と窓の情報で選ぶ。同じ答えの along の SetAnimationRules、Reset、SetTag がその操作に効かない。凍結の表の行 1 と J-3840 に反する。最小化は visual.rs:173 で当てるときに選ぶので問題ない | `KC/app/policy/toplevel.rs:330-343`(337)、`KC/app/policy.rs:1053`、1180 | L2(tier3): along に規則の変更、Reset、タグの変更を入れた許可が、その操作の遷移に効くことを赤で確認。直し: 遷移の選択を束の中の along の効果の後へ移す(app の効果 `ClientMode` か、arrange.rs:385 のクライアントの道を後回しの効果にして共用)。J-3840 に注。下げた理由: 違うのはその 1 回の遷移の見た目だけで、DefaultPolicy の along は ActivateGroup だけ | なし |

- 重なり: cp-m6-0、1、2(1 回目)の指摘と計画の開いた項目に重なるものはない。J-3842 は tell_ui_click の呼び手を U5 としているが、revision の直しは計画にない。
- 問題なし(Codex と仕分けの読み): `Welcome.ui_limits` は ADR-022 決定 3 の追加規則のとおり。D3-1 は直っている(`Reply.commands` は版の早期 return より前に TierGate を通る)。画像の pin と組み直しの期限・回答は U5 の持ち場(J-3843)。
- 仕分けの読み: gpt-6.1-sol、reasoning は medium、read-only、1 回でやり直しなし、終了コード 0、155,488 tokens。`.err` の誤りは MCP の session の後始末の DELETE(HTTP 501)だけで、見直しに響かない。Codex の指摘は major 3、critical 0。3 件とも f002668 を `git show` で読んで確かめた(`toplevel.rs`、`app/policy.rs` の 1000–1080 の `apply_commands_then`、1180 の `transition_by_rules`、1225 の `tell_ui_click`、凍結の表 3 章、ADR-031 決定 44 の CP-M6-0 の注、judgment-log J-3703、J-3840、J-3842、J-3843)。3 件とも確か。cp-m6-0、1、2(1 回目)の指摘や波 2b と 3 の計画の項目と重なるものはない。J-3842 は `tell_ui_click` の呼び手を U5 に渡しているが、revision の直しは計画していない(J-3842 自身が「今の revision」と記録していて、凍結の規則と食い違う)。重さは E2-1 を major のまま、E2-2 と E2-3 を major から minor に下げた。どの直しもユーザーの決めを変えない。何も動かしていない(読むだけ)。
- 直しの作業者に渡したのは E2-1(major)。E2-2 は U5、E2-3 は CP-M6-3 の前の直しの束に回した(10.7)。

### 10.4 束 E3(W5 の純粋な部分)

| ID | Codex の重さ | 仕分けの後 | 判定 | 中身 | 場所 | 直し | ユーザーの決め |
|---|---|---|---|---|---|---|---|
| E3-1 | major | minor(下げた) | 確か | J-3540 の L0 の試験は、小さな世界 `World::apply` で答えを当てる。この世界は、答えの群が消えていても `along` を当てる。本物の `apply_group_switch`(J-3857 で唯一の出どころ)は、`along` の前に `check::command(ActivateGroup)` で群と出力の組を検べ、消えていれば答えも `along` も捨てて `AnswerDropped` を出す。今の入力(Undeclare 21 → Declare 21)を本物でなぞると、21 は戻らず出力 2 は切り替わらない。260 行の `shown == {1:11, 2:21}` と 261 行の `assert_ne!` は、起きない世界を正解にしている。初期の宣言 {11} も `desk()` と合わない。`settle` の順(`in_order == reversed`、同じ世界)は正しい規則でも成り立ち、製品のコードに欠陥はない。だから J-3536 の「試験だけが足りないもの」として minor に下げた。cp-m6-0/0b/1/2 とは重ならない | `crates/kokewm-core/src/app/shell/workspace/commits/tests.rs:199-225`、`:231-265`(:243、:250、:260、:261)。照らした先: `app/policy.rs` の `apply_group_switch`(冒頭の `check::command`)、`koke-policy/src/check.rs:15` | 試験を先に直す。製品のコードは変えない。(1) `World::apply` の頭に「群が宣言になければ return」(Deny も)を入れる。(2) 初期の世界を `desk()` と同じにする(少なくとも [11, 21])。(3) 順の試験は Undeclare(50) と Declare(50) に替え、`shown` が {1:11, 2:21}、50 が残ること、逆に着くと 50 が消える `assert_ne!` を見る。(4) Undeclare(21) と Declare(50) の L0 を足す。両方の着く順で `declared == {11}`、`shown == {1:11}`、50 は宣言されない。(4) が今の小さな世界で赤になることを確かめてから (1) を入れる。(5) 本物の経路で第二の答えに `AnswerDropped` が出ることは、波 2b の W5 の L2「答えの順の逆転」で見る(計画にある 2b の項目と重複)。J-3857 に注を足す | なし |

- 仕分けの読み: Codex は終了コード 0 で終わり、出力は最後までそろっていた(gpt-6.1-sol、Codex v0.163.0、reasoning medium、fast、89,430 tokens、1 回で再試行なし)。stderr の末尾にあるのは MCP の後始末の 1 行(DELETE が HTTP 501)だけで、見直しには響いていない。f002668 のコード(`git show`)で確かめ、確かと判定した。重さは major から minor に下げた。J-3536 / J-3790 の尺度では、試験だけが足りないものは minor にあたる。製品のコード(`Commits::settle` と `apply_group_switch`)は正しく、間違っているのは L0 の試験の中の小さな世界(試験の正解を出す側)と、それに頼る 2 つの assert だけ。指摘の最後の一文(本物の経路で第二の答えが `AnswerDropped` になること)は、計画 5 章の W5 の行にある波 2b の L2(答えの順の逆転)の中身にあたる。
- 統合の注(71.5 の J-3949): 2b の W5 の protocol(作業者 W5P)の L2 `a_commit_over_two_outputs_is_published_in_one_done` は答えの順の逆転と片方の断りを見るが、先の答えの `along` が後の答えの群を消す場合の `AnswerDropped` は見ていない。(5) も (1)–(4) と一緒に CP-M6-3 の前の直しの束に回した。

### 10.5 束 E4(K4 の C#)

| ID | Codex | 判定 | 重さ | 内容 | 場所 | 直し(試験が先) |
|---|---|---|---|---|---|---|
| E4-01 | major | 確か | major | 時間の上限を Build のループの中でしか見ない。重ね(Merger)、ClientAreaMoves、Insets は時間を見ず、原子を落としてやり直すたびに時計を取り直すので、呼びの 50 ms や開きの 500 ms を何倍も使える。J-3920 の「262,144 は時間の後ろに隠れる」は成り立たず、重いデコレーションでは 100 ms の見張りに当たる | Precompute.cs:183-251、105-137、283-310。Decorations.cs:135-150 | StepClock で「落としの試みが何度あっても呼びの時間の内」と「重ねの途中で時間を越えたら Over」の試験を先に書く。呼びと場所の Deadline を 1 つずつ作って Insets、Attempt、Merger で共有し、ノードごとに期限を見る |
| E4-03 | major | 確か | major | 窓の組み直しの木で読んだ Bindable と、Insets で読んだ Bindable を購読しない。題の枝などで初めて読む Bindable が変わっても差分が出ない | Decorations.cs:233-238、290-318。Precompute.cs:283-310、336-340 | 「題の枝で読む Bindable だけを変えたら窓の差分が出る」試験を先に書く。購読を場所、窓、Insets の和にし、窓の増減と再宣言で計算し直す |
| E4-06 | major | 確か | major | Flush で窓の組み直しが失敗(例外、root の id の違い、時間切れ)すると何も送らない。kokeWM は前の窓の差分を当て直して描き続け、SDK はクリックを場所の callback で扱う | Decorations.cs:209-212(Rebuild の 255-256 と食い違う) | 「窓の差分のあとで Bindable により窓の組み直しが失敗したら空の窓の差分が出る」試験を先に書く。窓がまだあれば空の UiPatch{Window} を送る |
| E4-02 | major | 確か | minor(下げた) | 原子を組み直しへ移すときに上限を見ないので、rebuild_on.atoms が 8 を越えて TooManyRebuildAtoms で断られる宣言を作りうる(13 状態を読み、さらに別の上限で落とすとき) | Precompute.cs:117、142-149、325-332。check.rs:67 | 13 状態と長い文字の部品で、例外または 8 以内の宣言になる試験を先に書く。Move で 8 を越えるなら DecorationException にする |
| E4-04 | major | 確か | minor(下げた) | 親から親へ大きな部分木を動かすと、差分が Insert を Remove より先に出し、途中で 4096 ノードを越えて丸ごと断られる | TreeDiff.cs:61-77。patch.rs:84-108 | 3000 ノードの部分木を A から B へ動かす差分を、操作ごとに上限を見る当て方で通す試験を先に書く。差分を順に当てて数え、越えるなら根の Replace にする |
| E4-05 | major | 確か | minor(下げた) | 上限を見たあとに SetInsets を足すので、1025 操作の差分を送りうる | TreeDiff.cs:26、Decorations.cs:204-208 | 「1024 操作と insets の変化」の試験を先に書く。最終の ops で数を見て、越えれば [Replace, SetInsets] にする |
| E4-07 | major | 確か | minor(下げた) | 送る前に SDK の基準と画像の「送った」を更新するので、Fitting(1 MiB)などで呼びが投げても戻らない。画像のほうは UnknownImage の送り直しで一度断られてから直る。J-3920 の 1 MiB の分け方とは別件 | Decorations.cs:197-231、UiImage.cs:113、GenerationalPolicy.cs:154-165 | 「送り出しの失敗のあとの小さな更新」と「開きの失敗のあとの同じ画像」の試験を先に書く。BeginEmission で保留して、Fitting の成功のあとに Commit する |
| E4-08 | major | 確か | minor(下げた) | Key をエスケープせずに道へ入れるので、`x~0` や `a/k:b` のような Key が変種や入れ子の道と同じになり、id が重なる | Resolver.cs:74、Precompute.cs:428、442、532-545 | 2 つの衝突の例で id が全部違う試験を先に書く。区切りの文字をエスケープするか、そういう Key を断る(ふつうの Key の id は変えない) |

- 仕分けの読み: Codex は正常に終わった(終了コード 0、gpt-6.1-sol、137,689 トークン)。`.err` にあるのは MCP のセッションを消すときの HTTP 501 だけで、見直しには影響しない。指摘は major 8 件、critical 0 件。Codex 自身はビルドも試験も回していない。8 件はすべて f002668 のコード(`Precompute.cs`、`Decorations.cs`、`TreeDiff.cs`、`Resolver.cs`、`UiImage.cs`、`GenerationalPolicy.cs` と Rust の `patch.rs`、`check.rs`、`limits.rs`、`declared.rs`、`koke-ui` の `patch.rs`)で仕組みを確かめた。cp-m6-0/1/2 の見直しや、J-3921 と m6-plan 5 章の K4 行にある 2b の残り(`Welcome.ui_limits`、e2e の UI の確かめ、Welcome の見本、1 MiB の分け方)と重なるものはない。E4-07 は J-3915/J-3920 の 1 MiB の残りと近いが、送らなかったものを送ったことにする状態の誤りなので別件。major のまま残したのは 3 件(E4-01、E4-03、E4-06)。残り 5 件(E4-02、04、05、07、08)は起きる条件が限られるので minor に下げた。どの直しもユーザーの決めを変えない(J-3882、J-3912、J-3917、J-3920 はすべて出どころ A)。
- 直しの作業者に渡したのは E4-01、E4-03、E4-06(major)。minor の 5 件は 10.7 で CP-M6-3 の前の直しの束に回した。

### 10.6 直しと試験(確かな major)

| ID | 誰が | 直し | 試験(赤を先に見た) | 判断 |
|---|---|---|---|---|
| E1-1 | 作業者 E1(見直し手は直しなし) | `TtyApp::configure_heads` は新しい `configure_heads_keeping_refused_colors` に任せ、構成が `ConfigureError::Refused` か `RollbackFailed` で終われば、先に `show_heads_as_driven` で head の実の状態を `shown` に入れる(電源は `HeadPower`、作るときに KMS が色を断った head は SDR。`RollbackFailed` の `off` の head は今までどおり切れたもの)。その後 `configure_heads` が断られた色を忘れる。`carry_out_heads_change` は変更の構成を残す方で回し、`RolledBack(Head)` ではすぐ返さずに実の状態から `put_heads_back(&shown, &desired, cause)` に入る(mode はもう合うので計画は電源と色の段だけで、2 回目の modeset はない)。戻しの `set_color` は残した断りの色を断りとして受け(`RollbackFailed`、`unwish_refused` が `kept_color(false)`)、全部の段が通れば `RolledBack`。ほかの出口は断られた色を忘れる。`TtyHead::color_refused` を足した | `gpu_tests::output_change` の `a_rollback_powers_a_head_that_was_off_off_again`(f002668 では DP-2 が点いたまま)、`a_rollback_that_cannot_give_a_head_its_hdr_back_fails_and_drops_that_color`(`RollbackFailed` でなく `RolledBack`)。赤は `target/m6/cp2b-fix/red/E1-1/` | 71.2 の J-3928–J-3933。60 章の J-3396 を改めた |
| E2-1 | 作業者 E2(見直し手は直しなし) | `State::ask_taskbar` は行 0b の mapped の確かめの直後、行 0c と 0f の前に、新しい private の `TaskbarRequests::cancel_asked(window, kind)` を呼ぶ。取り消した求めの答えは `answered()` が `None` を返し、「待っていない答え」の道に入る(ホストの答えは `AnswerDropped` で `along` を当てない。時間切れの FloatingPolicy の答えは `seq` がなく何もしない)。`TaskbarRequests::asked` はただ入れるだけになり、`cancel_asked` が置き換えの唯一の所 | L0 `toplevel::tests::a_newer_request_of_the_same_kind_wins`(凍結の表の名のまま `cancel_asked` で書き直した。f002668 では作れない)、L2 `app::policy::tests::tier3` の `a_newer_request_that_changes_nothing_cancels_the_pending_one`、`a_cancelled_request_is_not_allowed_when_it_times_out`、`an_activate_while_locked_cancels_the_pending_one`(3 本とも f002668 で落ちた)。赤は `red/E2-1-l2/`、`red/E2-1-l0/` | 71.3 の J-3934–J-3937 |
| E4-01 | 作業者 E4、見直し手(直し 1 つ) | 新しい internal の `Deadline`(時計、始め、長さ。経った時間が長さ以上で切れ。`Within(length)` は今からの長さと残りの早い方)。`DecorationSet` が呼びごと(`During(changes)`、`CallTime`)と開きごと(`Open`、`OpeningTime`)に 1 つ作り、場所と窓の先の評価はそれと `Time`(250 ms)の早い方の 1 つを始めに作って `Insets`、各 `Attempt`、`Merger` に渡す(`Attempt` は時計を取り直さない)。`Merger` はノードごとに見て、切れたら private の `Stopped` で抜けて `Merger.Late`、`Attempt` は新しい `Outcome.Late`。締め切りの後は insets のほかの原子を一度に組み直しへ移す(insets の原子だけが残れば今までどおり例外)。原子のない空間は断らない(J-3912)。最初の `Build` は場所の先の評価の 1 回目だけ許す。見直し手: 窓の先の評価は原子のない空間でも最初の `Build` から断る(`_window`。場所の木に落ちる) | xunit `AnEventsPrecomputeDoesNotSpendItsCallsTimeAgainForEachAtomItMoves`(直しの前は 60 ms までのところ 400 ms)、`TheMergeOfTheCombinationsIsTimedToo`(直しの前は Done)、`AWindowPastTheCallsTimeIsNotBuiltAtAll`(窓にも最初の呼びを許した木で 100 ms のところ 200 ms)、見直し手の `AWindowPastTheCallsTimeIsNotBuiltEvenInASpaceWithoutAtoms`(作業者の木で 100 ms のところ 200 ms)。赤は `red/E4/`、`red/E4-review/` | 71.4 の J-3938–J-3942、J-3946。70.5 の J-3912 を改め、70.6 の J-3920 を補った |
| E4-03 | 作業者 E4 | `Slot` が購読を持つ。`Windows` は `Keep`、`Forget`、`ForgetWindows` だけで変わる読むだけの見方。`Declared` の設定と窓の変化のたびに、宣言の `Bindable` と全部の窓の木の分の和を計り直し、外れたものの購読を外す。`Insets` の走りで読んだ `Bindable` も `Compiled.Bindables` に足す。呼びごとの `Watch` と `Slot.Watched` は消した | `ABindableReadOnlyInAWindowsRebuildPatchesThatWindow`、`ABindableReadOnlyInInsetsPatchesTheInsets`(どちらも直しの前の木で落ちた) | 71.4 の J-3943 |
| E4-06 | 作業者 E4 | `KeepsTheSlots` は新しい `SlotsTree` を通って `RebuildId` なしの空の窓の `UiPatch` を返し、窓を忘れる。`Rebuild` と `Flush` が同じものを使う。`WindowPatch` が null を返すのは窓が World にもうないときだけで、そのとき `Flush` は何も送らず、`Rebuild` は `RebuildId` つきの空の差分で答える | theory `AWindowsTreeThatCannotBeBuiltAgainInAFlushFallsBackToTheSlots`(root の型が変わる、呼びの時間が切れるの 2 つ) | 71.4 の J-3944。70.5 の J-3917 を補った |

- 作業者の門: E1 は `scripts/check.sh` rc 0(試験 5445 本)、`scripts/check-cs.sh` rc 0(xunit 518 本。e2e の C# のホストを作るため)、`scripts/check-gpu.sh --tier smoke -p kokewm-core -p kokewm`(kokewm-core の GPU の試験 3834 本が通り、e2e は C# のホストの未作成で止まった)の後に `--tier smoke -p kokewm` rc 0(e2e の煙 25 本)。どの GPU の回の前後も指紋は変わらない。E2 は `check.sh` rc 0(試験 5448 本。GPU の試験の要る変更はなく、`ask_taskbar` と `taskbar_request` は W3 が結ぶまで呼び手がない)。E4 は `check-cs.sh`(xunit 525 本)と `check.sh` rc 0(5445 本)、見直し手の直しの後に `check-cs.sh` rc 0(xunit 526 本)。GPU の門は回していない(変えたのは C# の SDK のデコレーションだけ。デコレーションの e2e は full の段で統合が回す)。統合の門は 10.9。

### 10.7 後に回すもの(minor と見直し手の注)

| ID | 行き先 | 中身 | 理由 |
|---|---|---|---|
| E1-2 | CP-M6-3 の前の直しの束(W7 の芯)。**済んだ**(2026-10-28、作業者 FXR。judgment-log 73.1 の J-4047、J-4048。試験が先: GPU の `app::tty::gpu_tests::output_change::a_put_back_that_fails_lays_the_outputs_out_where_the_heads_are_shown`。試験の差し込みは testkit の `FakeKms::refuse_chains_in`) | `put_heads_back` の Ok と Err の両方の後で条件なしに `lay_out_heads()`(10.2 の表の「直し」の列) | 2 回の失敗が要り、`RollbackFailed` はもともと劣った状態。E1-1 の直しで出口は 1 か所になった |
| E1-3 | CP-M6-3 の前の直しの束(W7 の芯)。**済んだ**(2026-10-28、作業者 FXR。73.1 の J-4049、J-4050。`VrrAsks` を `Candidate` に持たせ TEST と最初の modeset へ。試験が先: GPU の `gpu_tests::vrr::a_heads_change_carries_the_vrr_it_asks_into_its_test_and_first_modeset`。**残り**: kokectl の VRR の mode と mode を一緒に変える変更は同じ下の道で候補の VRR を運ばない(J-4050。output-management の候補が指摘の範囲。CP-M6-3 で決める)) | 候補の VRR を副作用なしに計算して `Candidate` に持たせ、TEST と最初の modeset に渡す | NeedsModeset の head と mode の変更の組だけで起き、`adaptive_sync` は当たった値を出す |
| E1 の見直し手の注 | CP-M6-3 の前の直しの束(W7 の芯)。**済んだ**(2026-10-28、作業者 FXR。(1) は 73.1 の J-4051: 純粋な `output::configure::hdr_within_rules` で、規則が今断る HDR を照らしで SDR に求め、色の段の断り(`RollbackFailed`)として電源は戻す。試験が先: L0 `hdr_the_rules_refuse_now_is_asked_in_sdr_with_their_refusal`、GPU `a_put_back_the_rules_refuse_hdr_of_still_puts_the_power_back`。(2) は J-4052: 新しい `gpu_tests::driven_after_rollback` の 3 本(kokectl、activation、hotplug。試験だけの穴なので土台でも通る)。見えた WARN は直さない(J-4053)) | (1) HDR の規則が最初の HDR の採り入れの後に下がった(`outputs.toml` の読み直し)とき、戻しの計画は色の段を `Rules` で断り、電源の段ごと戻し全体を断る(答えは正しい `RollbackFailed` だが、head は点いたままで何も外れない。段の失敗の戻しには直しの前からある形)。(2) J-3929(71.2。下位の戻しの後の実の状態はどの呼び手でも)は kokectl の `want` の Err、hotplug、activation の道にも効くが、試験は変更の道だけ | 推論。(1) は前からある。(2) は試験だけが足りない |
| E2-2 | U5。**済んだ**(2026-10-28、波 3a の作業者 U5E。judgment-log 74.2 の J-4112。試験が先: L2 `app::policy::tests::tier3::a_click_is_told_with_the_revision_it_was_pressed_on`(押しの後の再宣言でも事象が押したときの revision 1 を運ぶ。直しの前は 2)。今宣言されていない場所の押しは何も送らない) | `tell_ui_click` は押したときの識別(slot、window、node、revision)を受け、押しの集合が押したときの revision を持つ。J-3842 を直す | 本番の呼び手が U5/U6 までない |
| E2-3 | CP-M6-3 の前の直しの束(K2 の持ち場)。**済んだ**(2026-10-28、作業者 FXR。73.1 の J-4054、J-4055。`bridge::Effect::StateTransitionByRules` を束の中の前の効果の後で選ぶ。試験が先: tier3 の `the_commands_along_an_allowed_state_change_choose_its_transition`(試験だけの `Transitions::taken`)) | タスクバーの最大化と fullscreen の許しの遷移の選びを、束の中の `along` の効果の後へ。J-3840 に注 | 違うのはその 1 回の遷移の見た目だけ |
| E2 の見直し手の注 | 直さない | 新しい L2 3 本の名は凍結の表の試験の列になく、日付つきの注の文にだけある | 見た目だけ |
| E3-1 | CP-M6-3 の前の直しの束(W5 の持ち場)。**済んだ**(2026-10-28、作業者 FXR。73.1 の J-4056、J-4057。(1)–(3) の L0 の世界の直し、(4) L0 `an_answer_whose_group_the_earlier_one_took_away_is_dropped_in_either_order`((1) の前に赤)、(5) L2 `app::policy::tests::workspace::an_answer_whose_group_the_earlier_answer_took_away_is_dropped`(製品のコードは正しかったので土台でも通る)) | 10.4 の表の (1)–(5)。(5) は 2b の W5P の L2 になかったので、`app::policy::tests::workspace` に足す | 試験だけが足りない。製品のコードは正しい |
| E4-02、E4-04、E4-05、E4-07、E4-08 | CP-M6-3 の前の直しの束(K4 の持ち場。E4-07 は K5 の 1 MiB の決め(波 2b の K4R の案)と一緒に見る)。**済んだ**(2026-10-28、作業者 FXE4。73.3 の J-4077–J-4086。試験が先(xunit の新しい `DecorationContractTests` と `DecorationEmissionTests`): E4-02 `AnAtomPastTheRebuildsEightIsRefusedNotDeclared`(9 つ目は `DecorationException`)、E4-04 `ABigSubtreeMovedToAnEarlierParentStaysWithinTheSlotsNodesAtEveryOperation` と 2000 組の性質の試験(ノードを減らす操作を先に)、E4-05 `TheInsetsChangeCountsInThePatchsOperations`(`TreeDiff.Ops(.., added)`)、E4-07 `AChangeAfterAnEmissionThatWasNotSentIsSentByTheNextFlushToo` ほか(`UiSession` の送りの始めと確か。ホストは `Fitting` の後に確か。K5 の 1 MiB はどちらの案でも合う)、E4-08 `AKeyThatLooksLikeANestedPathHasAnIdOfItsOwn` ほか。**残り**: 送らなかった送りの戻しが `WindowUnmapped` で忘れた窓も戻す(J-4085。害は残らず次の `Flush` で直る。直しの形は J-4085 の行)、kokeWM が落とした遅い答えと一緒に送った命令は SDK で戻らない(J-4080。K5 の `AnswerDropped`/`Stale`)、場所の木と窓の木の間では塩の ID が重なりうる(J-4081。動きの引き継ぎだけ)) | 10.5 の表の「直し」の列 | どれも起きる条件が限られる(13 状態と別の上限、親から親への大きな部分木、1024 操作ちょうどと insets、1 MiB の失敗の後、区切りの文字を含む Key) |
| E4 の見直し手の注 | 直さない(設計どおり) | 時間で断られた窓は kokeWM の次の状態の知らせまで場所の木を描く(J-3940、J-3946)。`BuildCalls`(512)は `Attempt` ごとに戻る(範囲の外で変えていない) | 劣化は 1 回の知らせの間だけ |

- どれも試験が先。minor なので次の波を止めない(3 の 50)。CP-M6-3 の前の直しの束は波 3a の作業者と並べてよい(どれも波 3a の持ち場(U4、U5、I2、F1)と重ならない)。71.5 の J-3949。
- 注(2026-10-28、CP-M6-3 の前の直しの束の統合。judgment-log 73 章): 上の行のうち CP-M6-3 の前の直しの束の行(E1-2、E1-3、E1 の見直し手の注、E2-3、E3-1、E4-02/04/05/07/08)は 3 人の作業者 FXR(Rust の芯)、FXX(72.6 の J-4044 の (1)、XML の写しと版の門の表)、FXE4(C# の SDK)が試験が先で直し、コミット「CP-M6-3 pre-fixes: the second CP-M6-2 run's minors, the protocol XML tables and version gates」で入った。E2-2 は波 3a の U5E(同じ統合の 2 つ目のコミット「M6 wave 3a: the UI draw path, UI entities and revisions, springs and FLIP, the Aero paint passes, IPC event sources, the C# default package」で入った)。残りは各行の「残り」と 73.4 の J-4089。

### 10.8 範囲と波 2b(CP-M6-3 へ)

- 69.4 の J-3793 はこの 2 回目を「2b の統合の後」に、5 章の CP-M6-2 の観点(2a と 2b の物)を見るとしていた。実際は 2b の作業者と並べ、2a の木(f002668)だけを見た(Codex は 11:28–11:34、2b の作業者は 11:28 から)。2b の物(wlr-output-management、wlr-foreign-toplevel-management、ext-workspace、wlr-output-power-management の結線、電源の理由の結線、K4 の残り、2b の統合)は **CP-M6-3 で見る**(71.5 の J-3948。69.4 の J-3793 を改めた)。2b の見直し手が CP-M6-2 に回した W5P の注(段 2 の群の切り替えと束の切り替えが互いを落とさない。波 2b のコミットで記録する)もそこで見る。

### 10.9 門

- **門**(主の作業木の stage した木。71.5 の J-3951。記録は git の外の `target/m6/integ-cp2b-2b/c1/`): 主の作業木の stage した木で `scripts/check.sh` rc 0(試験 5448 本が通り、落ち 0、ignored 17。fmt、clippy、check-deps、check-forbidden、check-spdx も ok)、`scripts/check-cs.sh` rc 0(xunit 526 本)、`scripts/check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core` rc 0(GPU の試験 4556 本と重い 1 本)、`-p kokewm` rc 0(e2e 613 本と重い 14 本)。どの GPU の回の前後も指紋は変わらない(差 0、試験の runtime の process は 0)。門は `env --default-signal=INT,QUIT,HUP -u RUSTC_WRAPPER` の wrapper で始めた。門の後の変えは文書だけ(波 2b のコミットを先に引いた言い回しを改めた)
- 2b の 5 つの patch と合わせた木は、先に写しの作業木で `check.sh` と `check-cs.sh` を通した(波 2b のコミットの統合の行で記録する)。
- **改めた文書**: この記録の 10 章(新)と頭、m6-plan(頭の記録「CP-M6-2(2 回目)とユーザーの答え」、4.13 の注(作業者 E1)、5 章の W7 の行と CP-M6-2 の注)、`docs/design/m6-output-change.md` の 1 章の写しと 2 章の 6 の注(作業者 E1)、`docs/design/m6-stage3-freeze.md` 3 章の行 0c、0f、6 と K2 の注の下の注(作業者 E2)、`docs/architecture.md`(作業者 E2、E4)、judgment-log 71 章と変更の記録、handoff.md。
