<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# M7 のマージの準備: CP-M7-R の後のコミットの Codex の見直しと直し

- ステータス: 記録(2026-11-20、マージの準備の統合の時点)。ブランチ `m7`。出どころは、仕分けと直しと統合の決めが A、順と言葉の答え(J-8209、J-8210)が U。**`main` へのマージはここではしていない**(ユーザーの答えと承認の後。問いは `docs/design/m7-merge-questions.md`)。
- なぜ: ユーザーの決まり「Claude だけのコミットは `main` に入る前に Codex の見直しを通す」。CP-M7-R(`docs/design/cp-m7-r-review.md`)は 2125750e までを見た。その後の 10 コミット(最後の凍結の 3 つと普段使いの直し 1–3 の 7 つ)はまだ見ていなかった。ユーザーの答え(2026-11-19、J-8209「並べて進める」)で、M8 の計画(枝 `m8`)と並べてこの準備をした。
- 束(どれも 9764574a の木を読むだけ。作業木 `target/wt-m7-merge-ro`。この統合で消した): CXM1(最後の凍結 `2125750e..e9125f77`)、CXM2(普段使いの直し 1 `e9125f77..6c273038`)、CXM3(普段使いの直し 2 `6c273038..6b6c72f7`)、CXM4(普段使いの直し 3 `6b6c72f7..9764574a`)。分け方は普段使いの回ごと(指揮の選び、J-8252)。直しの後に、直しの差分全部を見る CXMR(作業木 `target/wt-m7-MF` の `git diff 9764574a`)。CXMR は CLAUDE.md のコミット前のコードの見直しの代わりも兼ねる(J-8253)。
- 直し: 作業者 MF(作業木 `target/wt-m7-MF`、9764574a から)が確かな 10 件を試験を先に直し、確かめ手 MF-v が変異で確かめ、MF の退行を 1 つ見つけて直した。CXMR の確かな 1 件は統合の手が主のチェックアウトで試験を先に直した。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/m7-merge/CXM{1,2,3,4}.md`、`CXMR.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CXM1.triage.md`–`CXM4.triage.md`、`CXMR.triage.md`。直しの patch、赤、log は `target/m7/merge/`(`MF.patch`、`red/`、`MF-logs/`、`MF-v-logs/`、統合の `integ/`)。
- 判断: `docs/design/judgment-log.md` の 121 章(121.1 ユーザーの答えの J-8209、J-8210、121.2–121.5 仕分けの J-8211–J-8214、121.6 作業者 MF の J-8215–J-8236、121.7 確かめ手 MF-v の J-8237–J-8249、121.8 R の J-8250–J-8251、121.9 統合の J-8252–J-8257。作業者と確かめ手の仮の番号は統合で付け直した)。

## 0. 要約

- **回した**: 5 つの Codex の回(gpt-6.1-sol、reasoning effort high、`service_tier="fast"`、sandbox read-only)。5 つとも 1 回で終了コード 0、4–6 分。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。
- **指摘**: 束で 11 件(Codex の重さ: critical 1、major 9、minor 1)、R で 1 件(minor)。
- **仕分けの後**: 12 件とも確か(重複 0、取り下げ 0)。重さは **major 3**(CXM1-1: 写しのシェーダが 1 つの接続のホットリロードの版ごとに増え続ける。CXM3-1: 左の画面を抜いて残りが詰められると、最大化や全画面を解いた窓が画面の外へ出る。CXM3-2: 全部の画面が消えて同じ形で戻ると、C# の SDK だけが古い家を持ち続け、連れていった窓が元のワークスペースへ勝手に戻りうる)、**minor 9**。どれもユーザーの決め、凍った段 3 と段 4 の面(`policy.proto`、`frozen/tier3.binpb`、`frozen/tier4.binpb`、凍結の表の行)、vendored Smithay、ダウンロードに触れない。**ユーザーの決めになる指摘はなかった**。
- **直した**: 12 件とも直した(試験を先に。赤は `target/m7/merge/red/`。枝 `m7` の署名なしのコミット 0cefb712「M7 merge prep: copied shaders bounded, window places across fullscreen and output changes, dmabuf and odd YUV edges (CXM1–CXM4, CXMR-1)」。この記録は次のコミット「M7 merge prep: the Codex review record and the merge questions」)。記録だけにしたのは直しの中の小さな残り(J-8220、J-8222、J-8226、J-8231、J-8239、J-8240、J-8248)。
- **確かめ手が見つけて直したもの**: MF の CXM2-2 の直し(`going_back`)が、全画面で始まった窓の 2 度目の出で起動した時の場所へ戻す退行を入れていた(9764574a にはない)。`wm::Windows` で直した(J-8237)。CXM1-1 の「走っている効果」の項を留める試験を足した(J-8238)。
- **R**: CXMR-1(minor): CXM2-1 の直しは「クライアントが答えていない」を ack の前だけで見ていた。ack して commit する前の 2 度目の名指しの全画面が残っていた。主のチェックアウトで直した(J-8251)。
- **門**(6 章): 最後の木の門は緑(落ちた試験なし、回し直しなし)。**ただし最後の指紋が変わった**: kokewm の e2e の回の間に、ユーザーのセッションで `xdg-desktop-portal-gnome` がユーザーの systemd から起きた。ユーザーの操作の見込みが高いが確かめられないので、この後の GPU の回は止め、ユーザーに聞く(J-8256)。
- **マージの前に残るもの**(7 章): `docs/design/m7-merge-questions.md` へのユーザーの答えと、ユーザーの承認。どの範囲も Codex の見直しが済んだ(見直しの欠けた範囲はない)。

## 1. 束の記録

| 束 | 範囲と中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CXM1 | `2125750e..e9125f77`: 最後の凍結(段 4 の凍結、予約の 6、答えた契約の行)、A1 と A2(1,024 の既知の鍵の上限、ホットリロードの版の壁をなくす)、A11(シェーダが描けないときの `fallback`) | gpt-6.1-sol、high、fast、read-only | 264,358 | 1 / 0 / 0 | 0 / 1 / 0 | 1 / 0 / 0 |
| CXM2 | `e9125f77..6c273038`: 普段使いの直し 1(dmabuf の import の溜めの上限と census、全画面の出入り、抜き差しの後のほかのモニタのワークスペース、曲げた窓の下のぼかし) | 同上 | 231,279 | 0 / 4 / 0 | 0 / 0 / 4 | 4 / 0 / 0 |
| CXM3 | `6c273038..6b6c72f7`: 普段使いの直し 2(抜いた画面の窓の家、画面が戻るとワークスペースが窓と一緒に戻る) | 同上 | 196,958 | 0 / 2 / 0 | 0 / 2 / 0 | 2 / 0 / 0 |
| CXM4 | `6b6c72f7..9764574a`: 普段使いの直し 3(奇数の大きさの NV12/P010、使えない dmabuf でクライアントを切らない、拒否の WARN と census) | 同上 | 212,094 | 0 / 3 / 1 | 0 / 0 / 4 | 4 / 0 / 0 |
| 計(束) | CP-M7-R の後の 10 コミット | | 904,689 | 1 / 9 / 1 | 0 / 3 / 8 | 11 / 0 / 0 |
| CXMR | 直しの差分(作業木 `target/wt-m7-MF` の `git diff 9764574a`。MF と MF-v の直しの全部) | 同上 | 180,060 | 0 / 0 / 1 | 0 / 0 / 1 | 1 / 0 / 0 |

- 仕分けは束ごとの仕分け役が、引かれた行を 9764574a の木(R は作業木)で読み直して確かめた(読むだけ)。重さは cp-m6-r-review の 2 章の規則(65 章の J-3536: major = 普通の使い方で間違った振る舞いか資源が縛られない、minor = 普通の構成で届かない、一時的、試験)。重複は付録 A の開いた点と 118–120 章の記録だけの行に照らした。
- Codex がほかに書いたこと(仕分けでは別に確かめていないものもある。何も無いという証しではない): CXM1 は凍結の `tier4.binpb` が候補と予約の 6 と長さだけ違い、SHA-256 が記録と合うと書いた。CXM2 は溜めの追い出しの texture の保ち、census の対称、`may_show` の守り、曲げた窓のぼかしと damage、デバイスの作り直しに穴はないと書いた。CXM3 は二度の抜き差し、窓の閉じ、ホストの落ち、kokeWM の起動し直し、ドラッグの落としに新しい指摘はなかった(仕分け役は `proto/` と `frozen/` に差分がないことを見た)。CXM4 は覚え(`unusable`)の destroy、sweep、作り直しと WARN の行の欄に穴も私的な中身もないと書いた(仕分け役も読んで同じ)。CXMR はほかの直しが指摘を閉じ、試験もその道を通ると読んだ。

## 2. Codex の回し方

- 形(束ごと): CP-M7-R と同じく `scripts/capped.sh` の下の `codex exec`(読むだけの木を `--cd`、標準入力は空)を背景で切り離して 1 回、答えを `<束>.md`、誤りの出力を `<束>.err`、終了コードを `<束>.exit`、PID を `<束>.pid` に。`.err` の頭で確かめた設定: Codex 0.170.0、モデル gpt-6.1-sol、sandbox read-only、reasoning effort high(CP-M7-R の medium より上げた)、`service_tier` fast。`.err` にはローカルの MCP の口の接続の失敗の行があるが、答えには響いていない。回す前に待ちの道具が 0 を返した。どの束も 1 回で、回し直していない。
- 求め(`<束>.request.txt`)には束の名、範囲(`git diff`)、特に見てほしい点、設計の文書(m7-plan の頭の記録、凍結の表、ADR、architecture、daily-use、judgment-log の出どころ U の決めと 117–120 章と付録 A)、ユーザーの決めの一覧(変えない)、既知の開いた点(重ねて指摘しなくてよい)、重さの言葉、性能の際は指摘しない(J-6105)、「読むだけで何も動かさない、ほかのモデルを起こさない」を入れた。
- 作業木: 束は `target/wt-m7-merge-ro`(9764574a、clean。最初の仕分け役が作り、ほかの束は同じ木を使った。この統合で消した)。R は `target/wt-m7-MF`(直しが staged のまま。R の間は変えず、この統合で消した)。

## 3. 束ごとの仕分けの表

表は仕分けの表(`CXM*.triage.md`)を短くしたもの。行の場所は 9764574a のもので、直しで動いたものがある。直しと判断の ID は 5 章。略: `KC` = `crates/kokewm-core/src`、`KR` = `crates/koke-render/src`、`KG` = `crates/koke-gpu/src`、`SDK` = `policy/Koke.Policy.Sdk`。

### 3.1 束 CXM1(最後の凍結)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| CXM1-1 | critical | major(下げた) | 確か(J-7519、J-7567、J-7534 の記録だけの行と近いが、それらは A2 の前の縛りを前提にしていた) | A2 で `ResetDeclarations` が接続の名指さない鍵を忘れるようになったが、写しの `DeclaredShaders::copies`(検べた SPIR-V の語)は刈られない。写しが既定の段を取るたびに接続のパイプラインを作ったことのある鍵が足され、1 つの接続のままホットリロードを重ねると(壊れたか敵意のあるポリシーの新しい鍵でも)、持つ語が上限なく増える。64 の接続、1,024 の既知の鍵、128 のシェーダの写しのファイル、32 MiB のセッションの溜めのどれも止めない。試験 `seventy_hot_reload_saves_never_meet_the_budget` はパイプラインも段の取りも進めず、穴があっても通る | `KC/app/shaders/declared.rs`(`forget_unnamed`、`reread_copies`、`copies()`)、`KC/app/policy/shaders.rs`(`copy_shaders` は `ever_built` で絞るだけ)、`KC/app/declared_copy/app.rs` |

- 重さ: 届くのは長いホットリロードか壊れたポリシーだけで、増え方は遅い(1 秒に 1 回の段の取り)。資源が縛られない major(CX17-1 の前例)。仕分け役の気づき: `policy.ever_built` も刈られない(語は持たず、版ごとに数十バイト)。直し手が記録だけにした(J-8220)。

### 3.2 束 CXM2(普段使いの直し 1)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| CXM2-1 | major | minor(下げた) | 確か | 同じ大きさの別の出力 B を名指した 2 度目の全画面が、クライアントが 1 度目の configure に答える前に来ると、B へすぐ置かれ、1 度目の束に持った `Place(A)` が次の commit か 100 ms の期限で後から当たり、窓は A に戻る(5f418bf6 からの新しい道) | `KC/app/arrange.rs`(`send_pending_configure` が `None` なら `apply_now`)、`KC/wm/txn.rs` |
| CXM2-2 | major | minor(下げた) | 確か | 全画面を出る configure にクライアントが答える前にまた全画面に入ると、restore が全画面の矩形になり、次に出ると出力の大きさで (0,0) へ戻る。最大化を解いてすぐ最大化する同じ形は M2 から | `KC/app/arrange.rs`(`take_restore` を求めの時に消す、`keep_restore`)、`KC/wm/windows.rs` |
| CXM2-3 | major | minor(下げた) | 確か | 最初の commit の前に set_maximized、set_fullscreen、unset_fullscreen を送るクライアントが、最大化でなく normal で始まる(最初の configure の前の道が `after_fullscreen` の読み替えを飛ばす) | `KC/app/arrange.rs`(`client_set_mode` の最初の configure の前の枝) |
| CXM2-4 | major | minor(下げた) | 確か | L3 `a_shown_buffer_outlives_its_idle_import` は前後の一致しか見ない。クライアントの dmabuf の中身は分からず、GPU の clear は黒なので、surface が描かれなくても通る(J-8193 と同じ種の盲点で、別の試験) | `KC/app/dmabuf/gpu_tests.rs` |

- 重さ: CXM2-1–3 は全画面の出入りの順の稀な重なりで、ふつうの F11、mpv、Alt+Mod+F には届かず、窓は見えて手で直せる。CXM2-4 は試験。重複は J-8023、J-8033、J-8037、J-8038、J-8039、J-8041、J-8087、J-8088、J-8192、J-8193 と照らし、どれとも道が別。

### 3.3 束 CXM3(普段使いの直し 2)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| CXM3-1 | major | major | 確か | `rehome` は最大化、全画面、snap の restore を隣へずらす(J-8108)が、そのあと残った出力が詰め直される(tty は抜いた後に head を隙間なく並べ直す)と、`Windows::relocate` は位置だけ動かし restore は古い座標のまま。抜いている間に最大化や全画面を解くと、窓がどの出力にも乗らない。束の前は restore がたまたま隣に乗っていたので、この道は後退 | `KC/wm/windows.rs`(`rehome`、`relocate`)、`KC/app/output.rs`(`windows_follow_outputs`)、`KC/app/tty/hotplug.rs` |
| CXM3-2 | major | major | 確か | SDK の `Changes.Place` は矩形が同じなら家を外すかを判じる前に返る。全部の画面が消えて同じ形で戻ると、家の矩形のまま家の画面に戻った窓の家が C# の既定のホストにだけ残り(kokeWM、koke-policy、Rust の FloatingPolicy は外す)、古い `away=` の札も残る。その後の連れていきとドラッグで、窓が元のワークスペースへ戻され隠れうる(J-8156 に反する) | `SDK/Changes.cs`、`SDK/Homes.cs`、`SDK/GroupWorkspaces.cs`、`crates/koke-policy/testdata/home-places.txt` |

- 重さ: どちらも普段の抜き差し(左の画面を抜く、DP のモニタの電源を切る)で届き、窓が見えなくなる(major)。CXM3-1 の `relocate` の穴は M2 からあるが、束の `rehome` で抜き差しの道に出たので束の指摘として受けた。

### 3.4 束 CXM4(普段使いの直し 3)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| CXM4-1 | major | minor(下げた) | 確か | y を反転した奇数の高さの NV12/P010 で、色差の uv が足した行の分ずれ、色差が半行ずれる | `KR/ops.rs`(`within_picture`)、`KR/plan/color.rs`(`DecodePush`) |
| CXM4-2 | major | minor(下げた) | 確か | `vkGetMemoryFdPropertiesKHR` の失敗だけが `shared.error` を通り、メモリ切れが「使えない」として覚えられ、メモリが戻っても黒いまま(J-8171 に反する) | `KG/dmabuf.rs`、`KG/error.rs` |
| CXM4-3 | major | minor(下げた) | 確か | 拡大した描きで、src の切り取りが絵の最後の半 texel の中にあると、締めで幅か高さが 0 になり描きが落ちる(不透明の surface なら古い画素が残りうる) | `KR/ops.rs`、`KR/plan.rs` |
| CXM4-4 | minor | minor | 確か | koke-gpu は形式の表と plane の数より先に「全部の plane が 1 つの BO か」を見るので、plane の数の誤ったバッファが別々の BO なら `PlaneLayout`(使えない)になり、失敗にならず黒で描かれる。F29 の守り(fd が先)は保たれている | `KG/dmabuf.rs`(`plane_bo`、`import_shaped`) |

- 重さ: CXM4-1 は Y_INVERT の YUV の dmabuf を出すものが知られておらず色のにじみだけ、CXM4-2 は一時的、CXM4-3 は奇数の 4:2:0 の端の半 texel の切り取りの拡大だけ。CXM4-3 の Codex の案(シェーダで clamp)は J-8176(`glslc -O` を回せない)にかかるので、Rust の側の直しに替えた。仕分け役の気づき(記録だけ): 一時の失敗の黒は次の commit まで続く(J-8171 の設計)ので、1 度しか commit しない surface は一時の失敗の後ずっと黒い。

### 3.5 R(CXMR: 直しの差分)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| CXMR-1 | minor | minor | 確か(CXM2-1 の直しの穴。J-8222 とは別) | CXM2-1 の直しは「答えていない」を Smithay の `pending_configures` で見るが、クライアントが 1 度目の configure を ack してまだ commit していない間はそれが空になる。その間の 2 度目の名指しの全画面はすぐ当たり、1 度目の束の `Place(A)` が後から当たって A に終わる。GTK のように configure の処理で ack し次のフレームで commit するクライアントでは、その間が 1 フレームほどある。MF の試験は ack を挟まないので通っていた | `KC/app/arrange.rs`(`awaits_answer`)、`third_party/smithay/src/wayland/shell/xdg/mod.rs`(`ack_configure` が `pending_configures` から除く)、`KC/wm/txn.rs` |

- 直しの形: Codex の案(`Place` を持つなら差がなくても必ず configure を送る)は、層や出力の変化のたびに大きさの変わらない最大化の窓にも configure を出し、その `Place` を commit か期限まで待たせるので取らず、「この窓を待つ束がまだある」で判じる形にした(仕分け役の勧め。J-8250、J-8251)。

## 4. 指摘ごとの直しと記録

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CXM1-1 | 写しが新しい既定の段を取るたびに、写しのシェーダを要る鍵だけに刈り、読み直しもその鍵だけにする(`DeclaredShaders::retain_copies`、`State::copy_took_tier`、`DeclaredCopy::shader_keys`)。要る鍵 = 写しの段が名指す鍵 + 宣言が描く鍵(今と前に名指した鍵、UI の塗り)+ 走っている効果の鍵。古い順に切るのは取らない。L2 `tier4_shader_copy_bounds`(130 回の保存で写しのシェーダは 3 以下。直しの前は 130)。J-7519 の行に日付の注 | J-8215–J-8219。記録だけ: `ever_built`(J-8220)、写しの段の項の試験(J-8239)、刈った鍵の読み直しの info の行(J-8240)。走っている効果の項の試験(確かめ手、J-8238) |
| CXM2-1、CXMR-1 | `Place` を持つ mode の変化は、クライアントが答えていない configure がある間(ack の前)か、この窓を待つ束がある間(ack して commit の前。`wm::txn::Transactions::waits_for`)は、状態が同じでも configure を送ってその serial を待つ。束は古い順に当たるので最後に名指した出力に終わる | J-8221、J-8251(統合)。記録だけ: 期限の差で前の出力が 1 フレームほど見えうる(J-8222) |
| CXM2-2 | `take_restore` が返した場所は、そこへの `Place` が当たるまで戻る先(`going_back`)として残り、その間の `keep_restore` はそれを覚える。snap の取り消しは `forget_restore`。最大化も同じく直る。確かめ手が、大きさのない戻る先(全画面で始まった窓)はどの `Place` でも消える規則を足した(MF の退行の直し) | J-8223、J-8237。記録だけ: 戻りの `Place` を待つ間の出力の変化(J-8248) |
| CXM2-3 | 全画面の窓への normal の読み替えを `State::mode_taken` 1 つにし、最初の configure の前と後の両方が使う | J-8224 |
| CXM2-4 | L3 を、左が赤、右が青のバッファ(GBM から CPU で書く)を決めた場所に置き、追い出しの前と後に色で見る形に。wl_buffer を destroy した版を足した。確かめ手は「追い出しの後だけ描かない」変異でも落ちることを見た | J-8225、J-8241。記録だけ: 効果が走る間の追い出しの GPU 試験(J-8226) |
| CXM3-1 | restore も、それを持つ出力に窓と同じ `followed` の規則で従う(`Windows::relocate(id, at, restore_at)`。出力が縮んでも中に入る。家はそのまま) | J-8227、J-8228、J-8243(反証) |
| CXM3-2 | SDK の `Changes.Place` は家が外れるかを先に判じ、同じ矩形でも外れるなら家を外して `Place` を送る。`home-places.txt` に「already home」の行、C# の hotplug の試験 | J-8229、J-8244(反証) |
| CXM4-1 | `TextureDraw::added_rows`(`within_picture` が y 反転の絵の src を動かした行)を足し、`DecodePush` が色差の offset を正す | J-8230、J-8247(反証)。記録だけ: GPU の y 反転の奇数の試験(J-8231) |
| CXM4-2 | `vkGetMemoryFdPropertiesKHR` の失敗を `allocation_error` に(メモリ切れは一時)。testing の口 `fail_dmabuf_memory_query` | J-8232、J-8246(反証) |
| CXM4-3 | 締めで軸が空になったら、端の texel の中心で終わる `EDGE_EPS`(1/256 texel)の幅を残す(Rust で。J-8176) | J-8233 |
| CXM4-4 | koke-gpu の import の順を fd → 形式の表 → plane の数 → BO に。kokewm-core の順は変えない | J-8234、J-8245(反証) |

- どの直しも契約、wire、`policy.proto`、凍結の表、Smithay、ユーザーの決めを変えない。新しい GPU の持ち物はない(ADR-021)。試験だけの足し(J-8236)は cfg(test) か feature `testing` の後ろ。

## 5. 確かめ手 MF-v

- 10 件の直しは、どれも 1 行の変異で試験が落ちた(戻した)。作業者が赤を見なかった L0 2 本(CXM2-2、CXM3-1)も落ちた。GPU の変異(CXM2-4、CXM4-2、CXM4-4)の前後で指紋は unchanged。
- 見つけて直したもの: (1) **MF の退行**(J-8237): 全画面で始まった窓は restore が大きさのない矩形で、全画面から出ると中心に置かれる。その矩形の `Place` は来ないので `going_back` が残り、次の最大化か全画面の後に出ると、最初の commit の前の場所へ大きさ 0 の configure で戻っていた。L2 2 本と L0 1 本で赤を見て直した。(2) CXM1-1 の「走っている効果」の項を外しても作業者の試験が通っていた。2 回の保存をまたぐ L2 を足した(J-8238)。
- 反証して崩れなかったもの: J-8240、J-8242–J-8247(刈った鍵の読み直し、CXM2-1 の configure の強い、どの出力にも届かない restore、C# の同じ矩形の繰り返し、120 章の切らない規則と F29、ほかの Vulkan の誤りの種類、plane の道の `added_rows`)。

## 6. 門

- 作業者と確かめ手の門は judgment-log 121.6 の J-8235、121.7 の J-8249。
- 統合の門(主のチェックアウト、`target/m7/merge/integ/`。どの回も待ちの道具が 0 を返してから、build lock と `capped.sh --mem 16G` の下。GPU の回は `target/locks/no-gpu` がないことを見て、`MESA_SHADER_CACHE_DIR` を `target/m7/merge/integ/mesa-cache` に)の結果は judgment-log 121.9 の J-8256 に書いた。

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| R の赤 | MF の patch の上に CXMR-1 の試験と、常に偽を返す `waits_for` | L2 `a_second_fullscreen_after_the_first_was_acked_but_not_committed_ends_there` が両方の回(commit と期限)で赤(窓は (1280, 0)。名指した出力は (0, 0))。L0 `a_window_is_waited_for_until_its_batches_apply` も赤 | `red-cxmr1.log`、`red-cxmr1-b.log`(写しは `target/m7/merge/red/R/CXMR-1/`) |
| R の緑 | `waits_for` を入れた木 | `app::arrange`、`wm::txn`、`wm::windows` の 75 本が緑 | `green-cxmr1.log` |
| 最後の木 | 上と文書 | `scripts/check.sh` 7,936 passed、0 failed、39 ignored(fmt、clippy、check-deps、check-forbidden、check-spdx、patch の逆当ても)。`scripts/check-cs.sh` C# 1,544/1,544 と cargo の段 3、8、1、1、1。指紋(前)。`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` 6,678/6,678(53 skipped)と重い 1/1。指紋(間)は unchanged。`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm --no-fail-fast` 833/833(31 skipped)と重い 21/21(600 秒の soak を含む)。**指紋(後)は変わった**(下) | `check.log`、`check-cs.log`、`check-gpu.log`、`check-gpu-kokewm.log`、`fp-before.txt`、`fp-mid.diff`、`fp-after.diff` |

- **指紋の変わり**(J-8256): 最後の比べで、ユーザーのセッションの bus に `org.freedesktop.impl.portal.desktop.gnome` の持ち主と `xdg-desktop-portal-gnome` のプロセスが増えていた。起こしたのはユーザーの systemd の user のインスタンス(`app.slice` の `xdg-desktop-portal-gnome.service`)で、時刻は 01:09:22(kokewm の e2e の回の間)。試験の portal は試験の runtime の dir の下で直に起こし、指紋はそれを除く。ユーザーが画面のキャプチャや portal を使うアプリを使った見込みが高いが、確かめられない。決まりのとおり、この後の GPU と e2e の回はしていない。そのプロセスには触れていない。**ユーザーへの問い**: その時刻ごろに、スクリーンショット、画面共有、ファイルの選び(portal)を使ったか。覚えがなければ、portal を使う e2e を 1 本ずつ指紋の間で回して確かめる。

## 7. マージの前に残るもの

- **ユーザーの答え**: `docs/design/m7-merge-questions.md`(1 章と 3 章がマージを止める。2 章は答えがなければ今のまま。4 章は後でよい)。この回の指摘からユーザーの決めになるものはなかったので、指摘からの問いは足していない。門の指紋の変わりは Q38 に足した。
- **ユーザーの承認**: 答えの後に、前回と同じ早送り(`git fetch . m7:main`)。エージェントはマージしない。
- **Codex の見直しの欠けた範囲**: ない。`main`(6ab8dbd)から `m7` の先までの範囲は、M3–M6 は各 CP と CP-M6-R、M7 は各 CP と CP-M7-R(2125750e まで)、その後の 10 コミットはこの回の束、この回の直しは CXMR が見た。
- **記録だけで残したもの**(どれもマージを止めない。judgment-log 付録 A の「M7 のマージの準備の開いた点」): J-8220、J-8222、J-8226、J-8231、J-8239、J-8240、J-8248 と、CXM4 の仕分け役の気づき(一時の失敗の黒が次の commit まで続く)。

## 8. 直し 4 の Codex の見直し(2026-11-21)

- ステータス: 記録(2026-11-21)。枝 `m7-close`(`m7` の a5444db5 の上。作業木 `target/wt-m7-close`)。出どころは A(仕分けと直し)。`main` への早送りの承認はユーザーの答え(judgment-log 125.4 の J-8337「Codex の後で早送り」): ユーザーが自分のセッションで画面共有を確かめ、Codex が直し 4 を見直し、確かめた指摘を直した後に、指揮が早送りする。エージェントは `main` に触れない。
- なぜ: 普段使いの直し 4(judgment-log 125 章)のコミットは、Codex の見直しをまだ通っていなかった(ユーザーの決まり「Claude だけのコミットは `main` に入る前に Codex の見直しを通す」と J-8337)。
- 束: CX4(`4fb38bad..d394e7dd`: 7a788bd4 graphical session、b4532660 Q29 の網のシェーダの下のガラス、a5444db5 見直しの直し、d394e7dd ユーザーの答えと pre target)。d394e7dd の木を読むだけ(作業木は回の前と後で clean)。直しの後の R(CX4R)は 8.4。R の直しの後の最後の見直し R2(CX4R2)と、それと別に確かめ手 1 人が cdbffb3a の動く道を読み合わせた確かめ(RT)は 8.7 と 8.8。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): `target/codex-review/m7-fix4/CX4.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX4.triage.md`。赤、緑、門の log は `target/m7/fix4-close/`。
- 判断: judgment-log 125.5(J-8340–J-8346)。R は 125.6(J-8347–J-8349)。R2 と RT は 125.7(J-8350–J-8356)。

### 8.1 束の記録

| 束 | 範囲と中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX4 | `4fb38bad..d394e7dd`: 直し 4(graphical-session.target を持つ一時の unit と pre target、Q29 の網のシェーダの下のガラス、見直しの直し、ユーザーの答え) | gpt-6.1-sol、high、fast、read-only | 164,973 | 0 / 0 / 1 | 0 / 0 / 1 | 1 / 0 / 0 |

- 回し方は 2 章と同じ(`scripts/capped.sh --mem 4G` の下の `codex exec`、`--cd` は作業木、背景で切り離して 1 回、終了コード 0、約 4 分)。exec の行は rg、sed、git、man の読みだけで、ビルド、試験、スクリプト、`systemctl`、`systemd-run` は動いていない。
- 仕分けの重さは 1 章と同じ規則(65 章の J-3536)。重複は judgment-log 付録 A の「M7 の普段使いの直し 4 の開いた点」と 125.3 の記録だけの行に照らした。
- Codex がほかに書いたこと(何も無いという証しではない): systemd の依存と順、import と戻しの順、ネストと headless で走らないこと、手で作った unit との名の分け、GDM の起動の流れ(`scripts/kokewm-session.sh`)との重なり、Q29 の描きと mask が同じ規則を読むこと、足したログに私的な中身がないことに、新しい食い違いはない。仕分けも、`bent_glasses` と `attach_bent` が同じ `SceneWindow::glass_under_mesh` を読み、その条件が `user_shade(…, Mesh)` の返す条件と同じことを確かめた。

### 8.2 仕分けの表

略: `KC` = `crates/kokewm-core/src`。行は d394e7dd のもの。

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| CX4-1 | minor | minor | 確か(付録 A の直し 4 の項と 125.3 の記録だけの行にない。J-8301 と J-8306 の理由「tail は kokewm が落ちても殺されても終わる」の前提の穴) | 一時の unit の `tail --pid=<kokewm の pid>` は、pid の番号を約 1 秒ごとに `kill(pid, 0)` で見る(GNU coreutils 9.12。pidfd は使わない)。kokeWM が落ちて回収された後、次の見までに同じ番号が別の長く生きるプロセスに使われると tail は終わらず、unit が `BindsTo=` で `graphical-session.target`(と pre target)を user manager の終わりまで保つ。普通の終わりは unit を止めるので、穴は落ちたときだけ。起動の間に競りはない(`systemd-run` は kokeWM の生きる間に待つ)。この机の `pid_max`(4194304)ではまず起きず、kokeWM を落とす道でも、セッションの起動を止める道でもない | `KC/app/env_import/user_managers.rs` の `session_command`(94–97 行)、終わりの道は `KC/app/env_import.rs` の `Imported::restore` |

- 仕分けの勧めは記録だけだった(直すか記録だけかは指揮の選び)。指揮の段は確かな指摘を直すと決め、直した(J-8341)。

### 8.3 直したもの

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CX4-1 | unit のプロセスを kokewm 自身の持ち手 `--hold-graphical-session <pid> <start>` に替えた(`KC/app/env_import/session_holder.rs`。名は `kokewm-hold`)。持ち手は番号で pidfd を開き、その番号のプロセスの始まりの時(`/proc/<pid>/stat` の 22 番目の欄)が kokeWM の渡したものと同じときだけ pidfd を待つ。違うか、なければすぐ終わる。`session_command` は kokeWM の `current_exe()` の道と `--expand-environment=no` を入れる。`main.rs` が旗を最初に振り分ける。L0 5 本と作った二進の 3 本を足し、コマンド行の試験の期待を替えた。赤は `target/m7/fix4-close/red/CX4-1/`(kokewm-core の 3 本、kokewm の 3 本)、緑は `green/CX4-1/` | J-8341–J-8344 |

- 契約、wire、`policy.proto`、凍結の表、Smithay、ユーザーの決め(出どころ U)は変えていない。`ActivationEnv` の境界と `scripts/kokewm-session.sh` も変えていない。
- ユーザーの決めになる指摘: なかった。

### 8.4 R(CX4R: 直しの差分)

| 束 | 範囲と中身 | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX4R | `d394e7dd..86560e72`: CX4-1 の直し(持ち手 `--hold-graphical-session`、コマンド行、試験、文書) | gpt-6.1-sol、high、fast、read-only | 81,359 | 0 / 1 / 0 | 0 / 0 / 1 | 1 / 0 / 0 |

- 回し方は CX4 と同じ(終了コード 0)。exec の行は 24 で、nl、sed、rg、git、cat と man(pidfd_open(2)、systemd-run(1))の読みだけ。Codex は自分の skill の説明を 1 度読んだが、ほかのモデルは起こしていない。元の記録は `target/codex-review/m7-fix4/CX4R.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX4R.triage.md`。
- Codex は CX4-1 の直しそのものは閉じていると書いた(番号で開いた pidfd を、始まりの時が合ったときにその fd のまま待つ。開く前と照らす前の使い直しは始まりの時の違いで除かれる)。ほかの具体的な不具合や後退はないと書いた(何も無いという証しではない)。

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| CX4R-1 | major | minor(下げた。試験の穴で、コードに不具合はない) | 確か | 使い直しの試験は待ち始める前から始まりの時が違う場合だけで、終わりの試験は見る相手を kill して回収した後に持ち手の終わりを見る。それで「始まりの時を 1 度だけ比べ、後は `kill(pid, 0)` で番号を待つ」誤った実装でもどの試験も通る(待つ間の使い直しで CX4-1 がまた起きる形) | `KC/app/env_import/session_holder.rs` の試験、`crates/kokewm/tests/hold_graphical_session.rs` |

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CX4R-1 | 試験だけを足した(製品のコードは変えていない)。L0 `the_wait_ends_before_the_process_is_reaped` と作った二進の `the_holder_ends_before_the_process_is_reaped`: 見る相手を kill だけして回収せず、待ち(持ち手)が終わり、その時まだ zombie が番号と同じ始まりの時を持つ。pidfd はプロセスが終わった時に読めるようになるので通り、番号の待ちは zombie が番号を持つ間終わらない。赤は 1 行の変異(照らしの後の待ちを `kill(pid, 0)` の繰り返しに替える)で、新しい 2 本だけが落ち、前の試験は全部通った(Codex の言うとおり)。変異は戻した。待つ間の使い直しを偽物の世代で作る案は取らない(OS の境を trait にする要があり、zombie の形で本物のカーネルで同じ分けができる) | judgment-log 125.6 の J-8347–J-8349 |

### 8.5 門

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| 赤 | 試験と、形だけの持ち手(番号だけで待つ)、`tail` の行のままの `session_command`、振り分けなし | kokewm-core の `env_import` 24 本のうち 3 本、kokewm の `hold_graphical_session` 3 本全部が赤 | `target/m7/fix4-close/red/CX4-1/core.log`、`bin.log` |
| 緑 | 直した木 | 24 本と 3 本が緑 | `target/m7/fix4-close/green/CX4-1/` |
| 最後の木 | 直しと文書 | judgment-log 125.5 の J-8346 | `target/m7/fix4-close/logs/fix-check.log`、`fix-check-cs.log`、`fix-tree.txt` |
| R の赤 | R の試験 2 本と、照らしの後の待ちを番号だけにする 1 行の変異 | kokewm-core の `env_import` 25 本のうち新しい 1 本、kokewm の `hold_graphical_session` 4 本のうち新しい 1 本だけが赤 | `target/m7/fix4-close/red/CX4R-1/` |
| R の緑 | 変異を戻した木 | 25 本と 4 本が緑 | `target/m7/fix4-close/green/CX4R-1/` |
| R の最後の木 | R の試験と文書 | judgment-log 125.6 の J-8349 | `target/m7/fix4-close/logs/fixr-check.log`、`fixr-check-cs.log`、`fixr-tree.txt` |
| R2 と RT の最後の木 | 文書だけ(8.8) | 文書の門(`scripts/check-spdx.sh` と `scripts/check-forbidden.sh`、`git diff --cached --check`、足した文に home のパス、URL、ワークスペースの古い呼び名がないことの確かめ)。judgment-log 125.7 の J-8356 | `target/m7/fix4-close/logs/fix2-docs.log`、`fix2-tree.txt` |

### 8.6 早送りの前に残るもの

- **ユーザーの番**: 直し 4 を入れたセッションで画面共有を確かめる(付録 A の「M7 の普段使いの直し 4 の開いた点」の (1))。
- **Codex**: 直し 4 の見直し(CX4)と、その直しの見直し(CX4R)は済み、確かめた指摘(CX4-1、CX4R-1)は直した。最後の見直し R2(CX4R2)は指摘なし。動く道の確かめ(RT)の確かな 2 件(RT-1、RT-3)は文書で直した(8.7、8.8)。J-8337 の早送りの条件のうち、残るのはユーザーの画面共有の確かめだけ。
- **記録だけ**: RT-2(速い入り直しで target の stop の job と次の start がぶつかりうる)は J-8328 と同じ道で、変えていない(付録 A の「M7 の普段使いの直し 4 の開いた点」の (7))。
- **指揮**: その後に `m7` を `m7-close` へ、`main` を `m7` へ早送りする(J-8337。merge のコミットは作らない)。
- **次のワークフロー**: GPU と session の e2e(付録 A の同じ項の (2)、(5))。

### 8.7 R2(CX4R2: 直しの差分の最後の見直し)と動く道の確かめ(RT)

| 束 | 範囲と中身 | モデル | tokens | 見直し手の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX4R2 | `d394e7dd..cdbffb3a`: CX4-1 と CX4R-1 の直し(持ち手 `--hold-graphical-session`、コマンド行、zombie の試験、文書) | gpt-6.1-sol、high、fast、read-only | 113,890 | 0 / 0 / 0 | 0 / 0 / 0 | 0 / 0 / 0 |
| RT | cdbffb3a の起動、保持、終わり(正常、致命的なエラー、panic、KILL)の道を、この机の systemd 262.2、procps-ng 4.0.7、kernel 7.3.4 の上で読み合わせる | 確かめ手 1 人(Codex でない。読むだけで、CX4R2 の答えは読まずに) | — | 0 / 0 / 3(疑って自分で退けた 6 は数えない) | 0 / 0 / 3(重複の 1 を含む) | 2 / 1 / 6 |

- CX4R2 の回し方は CX4 と同じ(終了コード 0、約 1 分 45 秒)。作業木は回の前と後で clean(cdbffb3a)。exec の行は 17 で、git(status、rev-parse、diff、log、diff --check)、cat、nl、sed、rg と、gzip で読んだ man(systemd-run(1)、pidfd_open(2)、systemd.service(5))、cargo の registry の rustix 1.1.5 の源の読みだけ(16 が成功、1 は当たりのない rg)。ビルド、試験、スクリプト、kokewm、`systemctl`、`systemd-run` は動いていない。ほかのモデルは起こさず、skill のファイルも読んでいない。回の始めに、Codex 自身の設定の MCP の客が手元の口へつなごうとして 3 度失敗した(Codex の設定の物で、コマンドの実行ではない)。元の記録は `target/codex-review/m7-fix4/CX4R2.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX4R2.triage.md`。
- Codex は「指摘なし」と書いた。CX4R-1 の zombie の試験は番号だけの待ちと pidfd の待ちを分け、落ちたときも子を kill して wait する片付けがあること、本物の systemd からの起動と画面共有は確かめていない(読むだけ)ことも書いた(その限りは付録 A の「M7 の普段使いの直し 4 の開いた点」の (1) と (2) にある。何も無いという証しではない)。
- RT の記録は `target/m7/fix4-close/RT.check.md`(git の外)。ビルド、試験、コミットはせず、`systemctl` と `systemd-run` は `--help` と `--version` の外は走らせていない。答え: 起動、保持、終わりのどの道でも、持ち手は kokeWM のプロセスと一緒に終わり、unit と target は残らない。`tail --pid` の形より確かで(番号の使い直しと 1 秒の見回りがない)、退行は見つからなかった。`crates/kokewm/tests/hold_graphical_session.rs` は番号だけを見る持ち手なら落ちる形で、通るべきでないのに通る試験は見つからなかった。
- 二つの表の重ね: CX4R2 は指摘なしなので、二つの表の間で合わさるものはない。RT-4(取り下げ)の残る隙(開発の木で起動から import までの間に二進が作り直されると `current_exe()` が ` (deleted)` を返し、unit が起きず WARN)は、CX4R2 の仕分けの付け足しと同じ道で、1 つと数え、記録済み(ADR-024 の追記「M7 の普段使いの直し 4」の 8、125.5)。RT-2 は J-8328 と同じ道。RT-3 の「終わりで portal も止める」直しは J-8324 の (b) と同じ。

略: `KC` = `crates/kokewm-core/src`。行は cdbffb3a のもの。

| ID | 確かめ手 | 仕分け | 判定 | 指摘(要約) | 場所 |
|---|---|---|---|---|---|
| (CX4R2) | 指摘なし | — | — | — | — |
| RT-1 | minor | minor | 確か | VRAM の見方の `ls -l /proc/$(pidof kokewm)/fd` は、procps-ng の pidof がプロセスの名(comm)だけでなくコマンドの最初の語と実行ファイルの basename でも合わせるので、持ち手(`<版>/bin/kokewm --hold-graphical-session …`。名を `kokewm-hold` にしても、最初の語と実行ファイルは kokewm)にも当たる。後片付け役(`kokewm --reap-leftovers`)には直し 4 の前から当たっていたので、GDM のセッションでは前から PID 2 つで壊れていた。今は 3 つ。読むだけのコマンドで害はない | `docs/daily-use.md` の 96 行 |
| RT-2 | minor | minor | 重複(J-8328、付録 A の同じ項の (7)) | `systemd-run` の job の形の既定は `fail` なので、前のセッションの終わりの target の stop の job が待つ間に次の kokeWM が import すると、持ち手の unit の transaction は断られうる(WARN `cannot bring up graphical-session.target`、そのセッションは画面共有ができない)。窓は portal の止まりの 1 秒足らずで、GDM の入り直しではまず当たらない。`tail --pid` の形も同じで、退行ではない | `KC/app/env_import/user_managers.rs` の `session_command`(88–108 行。`--job-mode` なし) |
| RT-3 | minor | minor | 確か(新しいのは failed の記録。portal も止める直しは J-8324 の (b) と重複) | 画面共有を使ったセッションの後、xdg-desktop-portal-gnome は止められるより先に Wayland の接続を失い、GTK が 0 でない終了コード(`_exit(1)`)で終わらせうる(この机の GTK 4.24.1 はその道の文を持つ。実機では見ていない)。`Restart=` がないので unit は failed の記録を残す。そのあと target と xdg-desktop-portal も止まり、動くものは残らない。次の D-Bus の起動は普通。`tail --pid` の形も同じ | `KC/app/env_import.rs` の `Imported::restore`(198–214 行。持ち手の unit だけを止める)、xdg-desktop-portal-gnome の unit(`Requisite=`、`PartOf=`) |
| RT-4–RT-9 | (疑い) | — | 取り下げ(確かめ手が自分で) | RT-4 セッション中に別の版を入れると持ち手の道が消える(道は import の時に一度読み、`exec` で走った後は自分の inode。入れた版は書き換えず、使われている版は消さない)。RT-5 起動役、後片付け役、前の確かめが名で kokewm を探して持ち手を殺すか惑う(後片付け役は自分の子だけを pidfd で扱い、持ち手は user manager の子。`pgrep -x` はプロセスの名で合わせる)。RT-6 持ち手が kokeWM の環境を要る(振り分けはログ、設定、信号の用意より前で、使うのは prctl、/proc の読み、pidfd、poll だけ)。RT-7 /proc の hidepid か kernel が子でないプロセスを見せない(hidepid なし、kernel 7.3.4)。RT-8 戻しの stop の SIGTERM で failed の unit が残る(SIGTERM は oneshot の外で成功の終わり、`--collect`)。RT-9 始まりの時がずれて持ち手がすぐ終わる(同じ PID と時の名前空間、始まりの時は fork の時) | — |

### 8.8 直したもの(R2 と RT)

| 指摘 | 直したもの | 判断 |
|---|---|---|
| RT-1 | `docs/daily-use.md` の VRAM の見方: `pidof kokewm` の行を、起動役の PID(`latest.log` が指すログの名の最後の数)から、その子の後片付け役(`pgrep -P … -x kokewm-reap`)、その子の kokewm(`pgrep -P … -x kokewm`)を辿る行に替え、`pidof` を使わない理由を 1 段落書いた(固まったときの止め方と同じ辿り方)。文書だけなので赤の試験はない。新しい行は、作った偽の木(起動役、後片付け役、kokewm と、木の外の同じ名のプロセス)の上で、bash と zsh の両方で木の kokewm の PID 1 つだけを返した(`target/m7/fix4-close/green/RT-1/snippet.log`。道具は `tools/rt1-snippet.sh`。起こしたものは PID で止めた) | J-8352 |
| RT-2 | 変えていない。J-8328 の記録だけのまま(新しい事実はなく、変えるときの「その WARN がログに出たとき」は来ていない)。変えるなら `--job-mode=replace`(`systemd-run` の `--job-mode=` は 258 から) | J-8353 |
| RT-3 | `docs/daily-use.md` の設定の 1 に「終わった後」の 1 行: `systemctl --user --failed` に `xdg-desktop-portal-gnome.service` が failed と出ることがあり、害はなく、消すなら `systemctl --user reset-failed`。コードは変えない(J-8324 のまま: 戻しで portal も止めても、すぐ後にクライアントを切るので、SIGTERM が接続の切れより先に届くとは限らない) | J-8354 |

- 製品のコード、試験、契約、wire、`policy.proto`、凍結の表、Smithay、ユーザーの決め(出どころ U)は変えていない。ADR-024 の追記と `docs/architecture.md` も、直しで言うことが変わらないので変えていない。
- 製品のコードを変えていないので、直しの差分の Codex の見直し(CX4R3)は回さない。
- ユーザーの決めになる指摘: なかった。

## 9. 普段使いの直し 5: ログアウトの SIGHUP(2026-11-23)

- ステータス: 記録(2026-11-23)。枝 `m7-fix5`(`m7` の 91e659a6 の上。作業木 `target/wt-m8`)。出どころは A(診断、直し、試験)。Codex の見直しはまだ(この章の 9.4)。(2026-11-23)Codex の見直し CX5 と読み手の見直しの仕分けと直しは 9.5–9.8(確かな指摘は試験を先に直した)。直しの差分の Codex の R(CX5R)は次の段。(2026-11-23)R は 9.9(確かな指摘は試験を先に直した)。`main` への早送りは、ユーザーの番(直し 4 の画面共有の確かめ)とこの直しの Codex の見直しの後で、指揮がする(エージェントは `main` に触れない)。
- なぜ: ユーザーが M8(e5e705a7)を入れた最初のセッションで、装飾が既定のものに戻っていた。M8 の変更が起こしたものではなく、M7 の版(9764574a)の普段使いのログアウトが、ポリシーのホストの落ちとして数えられていた。
- 判断: judgment-log 125.8(J-8357–J-8364)。ADR-023 の追記「M7 の普段使いの直し 5」。利用者の手当ては `docs/daily-use.md` の「自分のポリシーが脇に置かれた」。
- 元の記録(git の外): 赤、緑、確かめ、門の log は `target/m7/fix5/fix/`。ユーザーのログと目印は読むだけで見て、ここには日付、信号の名、数だけを書く。

### 9.1 原因

| 事実 | 出どころ |
|---|---|
| M8 の最初の起動で、Launcher は今のソースが脇に置かれていると書き、目印は `running builtin` と、ユーザーの last-good のハッシュの `quarantined` を持っていた(`last-good` の行はない) | ユーザーのログと目印(指揮の診断) |
| M8 の前の 3 回のセッション(2026-11-19 の 2 回と、2026-11-19 から 2026-11-23 の 1 回。どれも M7 の 9764574a)は、どれもログアウトで終わり、kokewm のログで、ホストは `Signaled(…, SIGHUP, …)` で終わった。kokewm が `ending a service … service=PolicyHost`(ホストのプロセスグループへの SIGTERM)を書いた後、数 ms から約 130 ms の内。kokewm 自身も SIGHUP と SIGTERM を受けた(`exiting on a signal`)。その前の 2 回は、ホストが SIGTERM で終わった | ユーザーのログ(指揮の診断。作業者が数を読み直した) |
| `PolicyHost.cs` は SIGTERM にだけ handler を持つ。SIGHUP の既定の動作は、どの handler が目印を書くより前にもホストを終わらせ、`running` が残る。次の起動の規則(`MarkerRules.Started`)はそれを走っていたソースの悪い終わりとして数え、3 回続くと(`CrashesToQuarantine`)そのソースを、last-good でも、脇に置く(last-good もなくなる) | コード |

- 送り手: kokewm 自身も両方を受けていたので、SIGHUP はセッションの終わりから来たと見ている(logind のセッションの scope の止めの `SendSIGHUP=` と見ている。確かめていない)。どちらが先に届いても、ホストが SIGTERM の目印を書き終える前に SIGHUP が届けば、同じことが起きる。
- これは M3 の H4 が閉じた A16 の穴(ログアウトのたびに `running` が残り、3 回で last-good が脇に置かれる。judgment-log の J-328)の残りで、M3 の H4 の試験は SIGTERM だけを送っていた。

### 9.2 直したもの

| 変更 | 場所 | 判断 |
|---|---|---|
| SIGHUP も `PosixSignalRegistration` で SIGTERM と同じ handler(`Terminated`)に渡す。呼び出しの合間なら正しい終わり、最中なら目印を変えない(SIGTERM と同じ)。2 つが続けて来れば先の 1 つが最後の変更をし、後の 1 つはその書き込みが終わるまで錠で待ってから既定の動作で終わる | `policy/Koke.Policy.Host/PolicyHost.cs`(と `PolicyMarkers.cs` の doc の文) | J-8358、J-8359 |
| 利用者の手当て: 脇に置かれたことの見え方(ログの行、状態のファイルの problem、目印の `quarantined` の行)と、直し方(`.cs` に変更を保存し、その変更を残す) | `docs/daily-use.md` | J-8362 |

- 契約、wire、`policy.proto`、目印のファイルの形、kokeWM の側(監督、終了コードの写像)、ユーザーの決め(出どころ U)は変えていない。

### 9.3 試験

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| 赤 | 新しい試験と、直す前の製品のコード(91e659a6) | 新しい 5 本(本物の Launcher の `ProcessTests.ASighupBetweenCallsEndsTheRunWell`、`ALogoutBetweenCallsOfTheLastGoodEndsItsRunWell` の 3 つ(SIGHUP、SIGHUP と SIGTERM、SIGTERM と SIGHUP)、`LogoutsInARowDoNotPutTheLastGoodAside`)が全部赤。理由はどれも、SIGHUP でホストが目印を書かずに終わり `running` が残ること(最後の 1 本は last-good が脇に置かれた)。前からの `ASigtermBetweenCallsEndsTheRunWell` は緑。SIGTERM が先の組の赤は、2 つの kill の間(マイクロ秒)が目印の書き込み(fsync を含む)より短いことに頼るので、その 3 つをもう 5 回回し、どれも赤 | `target/m7/fix5/fix/red/` |
| 緑 | 直した木 | `ProcessTests` と `MarkerTests` の全部が緑。新しい 5 本を 10 回続けて回し、どれも緑 | `target/m7/fix5/fix/green/` |
| 確かめ | SIGHUP を無視して起こしたホスト(試験は残していない) | handler は走らず、ホストは生きて答え、目印は変わらず、閉じで正しく終わった | `target/m7/fix5/fix/probe/` |
| 最後の木 | 直しと文書 | judgment-log 125.8 の J-8364 | `target/m7/fix5/fix/logs/` |

- 呼び出しの最中の SIGHUP は、本物のプロセスの段に SIGTERM の対の試験がないので足していない。目印の変更は信号を問わない `PolicyMarkers.Terminated` で、L1 の 2 本(合間と最中)がそれを見る(J-8360)。(2026-11-23、9.5)本物のプロセスの段に足した(`ASighupDuringACallLeavesTheRunToTheNextStart`。CX5 の M3)。SIGTERM が先の組の赤は時に頼り、組の 2 つは送る順の煙の試験で handler の順は決めない。続けたログアウトの試験は SIGHUP だけにした(CX5 の M2)。

### 9.4 早送りの前に残るもの

- **Codex**: この直しのコミット(`91e659a6..` の直し 5)の見直しはまだ。(2026-11-23)CX5 は済み(9.5)、確かな指摘は直した(9.6)。残るのは直しの差分の R(CX5R)。(2026-11-23)R も済み(9.9)。Codex の回はこれで終わり(指揮の段の指図で 1 回)。記録だけの開いた点は judgment-log 付録 A の直し 5 の項の (4)–(6)。ユーザーの決まり「Claude だけのコミットは `main` に入る前に Codex の見直しを通す」のとおり、次の段で回す(記録は `target/codex-review/m7-fix5/`)。
- **ユーザーの番**: 直し 4 の画面共有の確かめ(8.6)。直し 5 を入れた版では、脇に置かれた自分のソースを 1 回保存し直す(`docs/daily-use.md`)。
- **次のワークフロー**: 8.6 のとおり(GPU と session の e2e)。M8 への取り込みは指揮。

### 9.5 Codex の見直し CX5 と読み手の見直し(2026-11-23)

| 束 | 範囲と中身 | モデル | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|
| CX5 | `91e659a6..2e3f7c28`: 直し 5(SIGHUP の登録、試験、文書) | gpt-6.2-sol、high、fast、read-only | 0 / 3 / 3 | 0 / 0 / 6 | 6 / 0 / 0(m2 のうち ADR の道のりの部分だけ取り下げ) |
| 読み手 | 2e3f7c28(Claude の読み手 1 人。Codex の答えは読まずに) | — | minor 2、info 6 | minor 2、info 6 | 重複 3(F1、F2、I3)、採った 2(I1、I2)、記録だけ 3(I4、I5、I6)、取り下げ 0 |

- 回し方: 指揮の段の回し手が `codex exec` を切り離して起こした(終了コード 0、`.err` に使用の上限の字はない)。作業木は回の前と後で clean。Codex はビルドも試験も回さず、上流の dotnet/runtime、Linux、systemd の源を URL で引いた(読んだのか覚えからかは分からない)。元の記録は `target/codex-review/m7-fix5/CX5.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、読み手のものは `target/m7/fix5/review.md`。
- 確かめ方: 作業者が各指摘をコードで確かめた。.NET 10 の `PosixSignalRegistration`(同じ信号の handler を新しい順に 1 つの `PosixSignalContext` で呼び、どれも取り消さなければ既定の動作に戻す。SIGTERM、SIGQUIT、SIGINT は専用のスレッド、ほかはスレッドプール)は、この机の 10.0.14 の `System.Private.CoreLib` を ilspycmd で読んだ(`target/m7/fix5/fixup/notes/`)。重さは J-3536 の規則(普通の構成で届くか。judgment-log 125.9 の J-8367)。

| 指摘 | 中身(要約) | 判定 | 仕分けの重さ | どうしたか |
|---|---|---|---|---|
| CX5 M1 | ポリシーが自分の `PosixSignalRegistration` で SIGHUP を取り消しても、ホストの handler は `Cancel` を見ずに、合間なら正しい終わりで目印を封じる。ホストは生き続け、その後の目印の変更(世代の交代、昇格、止まり)と、後の本当の落ちの判定を失う | 確か(ポリシーは .NET の参照の全部に対してコンパイルされ、ホストの登録はどの世代より先なので最後に呼ばれる)。SIGTERM は M3 の H4 から同じ | minor(取り消す handler を持つポリシーだけ) | 直した(9.6、J-8368) |
| CX5 M2 | 組の試験は送る順しか決めず、handler の順を決めない。旧版でも SIGTERM が先の組は緑になりうる。直した版でも 2 つ目の `kill` が回収の後の ESRCH(や番号の使い直し)に当たりうる。子は親の SIG_IGN とマスクを受け継ぐ | 確か(カーネルは保留の 2 つを番号の小さい方から渡し、.NET は 2 つを別のスレッドで呼ぶ) | minor(試験だけ) | 直した(9.6、J-8370)。先の handler を錠の中で止める競合の試験は採らない(製品に鉤が要る) |
| CX5 M3 | 呼び出しの最中に信号を受けた Launcher の試験がなく、`Watchdog.InFlight` からの配線をいつも「合間」にする退行が直し 5 の 5 本を全部通る | 確か(コードは正しく、試験の穴) | minor(試験だけ) | 試験を足した(9.6、J-8371。赤は 1 行の変異で) |
| CX5 m1 | 見張りが時間超えを決めた後、`Hung` が目印を取る前に呼び出しが返り、そこへ信号の handler が来ると、合間と読んで正しい終わりで封じ、止まりを書けない | 確か(M3 の H4 から。窓はマイクロ秒) | minor | 直した(9.6、J-8369。Codex の案の形でなく目印の側で) |
| CX5 m2 | 文書の終わりの規則がコードより広い(「ログアウトは数えない」、最中なら「数えが 1 増えるだけ」)。「先の信号」「セッションの終わりが SIGHUP を送る」の言い方。ADR の `CS/Koke.Policy.Host/PolicyHost.cs` の道のり | 規則の文と言い方は確か。道のりは取り下げ(ADR-023 の 10 行目が `CS/` = `policy/` と決めている) | minor | 文書を直した(9.6、J-8372) |
| CX5 m3 | 利用者向けの見え方が、別の last-good が走る場合を漏らす(トップレベルの `policy` はそのハッシュで、装飾もその版)。元に戻しても走る世代は外れない | 確か(`GenerationFeed.RunAsync` は last-good を先に載せ、今のソースが隔離なら組まない) | minor | 文書を直した(9.6、J-8372) |
| 読み手 F1 | 2 つ目の `kill` が回収された PID に当たりうる | 確か。CX5 M2 と重複 | minor | M2 で直した |
| 読み手 F2 | 「数えが 1 増えるだけ」は試用中のソースを見落とす(その 1 回で隔離される) | 確か。CX5 m2 と重複 | minor | m2 で直した |
| 読み手 I1 | SIGHUP の handler はスレッドプールで走る(専用のスレッドは SIGINT、SIGQUIT、SIGTERM だけ) | 確か | info | ADR-023 の追記の 2 に 1 文 |
| 読み手 I2 | 試験が終わりの値を見ない | 確か | info | `LogOutAsync` と最中の試験が終わりの値を見る |
| 読み手 I3 | SIGTERM が先の組の赤は時に頼る | 確か。CX5 M2 と重複 | info | M2 で(煙の試験と書き、J-8360 に注) |
| 読み手 I4 | 最中の規則の残る危うさ(試用中のソースは 1 回で脇に置かれる) | 確か | info | 記録だけ(J-8359 の変えるとき)。文書は m2 で正した |
| 読み手 I5 | 片方が最中、片方が合間の L1 の試験がない | 記録だけ | info | 足さない(先の handler の判定が封で残ることは `PolicyMarkers` の 1 つの封が決め、前からの 2 本が封の後を見る) |
| 読み手 I6 | `m8` への取り込みで README、`docs/daily-use.md`、judgment-log がぶつかる | 確か | info | 記録だけ(取り込みは指揮。125.8 と 125.9 は 125.7 の後、126 の前、付録 A と変更の記録は合わせる) |

### 9.6 直したもの(CX5)

| 変更 | 場所 | 判断 |
|---|---|---|
| SIGTERM と SIGHUP の handler は `PosixSignalContext.Cancel` を見て、ポリシーが取り消した信号では何もしない(ホストも実行も続く)。ホストの登録はどの世代より先なので、.NET は最後に呼ぶ | `policy/Koke.Policy.Host/PolicyHost.cs` | J-8368 |
| 目印の最後の変更を、信号のものと止まりのものに分けた。止まりは信号の変更の後でも書き、信号は止まりの後に変えず、セッションのスレッドはどちらの後も変えない | `policy/Koke.Policy.Host/PolicyMarkers.cs` | J-8369 |
| ログアウトの試験: 1 つの pidfd で送り 2 つ目からの ESRCH を許す、子が信号を無視かブロックで受け継いでいないことを先に見る、終わりの値を見る、殺した後は終わりを待つ。続けたログアウトは SIGHUP だけ。組は送る順の煙の試験と書いた | `policy/Koke.Policy.Tests/ProcessTests.cs`、`TestNative.cs` | J-8370 |
| 新しい試験: `ProcessTests.ASighupThePolicyCancelsEndsNoRun`(見本 `CancelsHangups`)、`ASighupDuringACallLeavesTheRunToTheNextStart`(見本 `SaysItHangsAsItStarts`)、`MarkerTests.AHangCaughtBeforeASignalsChangeIsStillRecorded` | `policy/Koke.Policy.Tests/` | J-8371、J-8373 |
| 利用者の文書と ADR の文(別の last-good、トップレベルの `policy`、読み込まれる `.cs`、最中の判定、「先に錠を取った handler」、SIGHUP は報告のログアウトで見た) | `docs/daily-use.md`、ADR-023 の追記「M7 の普段使いの直し 5」 | J-8372 |

- 契約、wire、`policy.proto`、目印のファイルの形、kokeWM の側、ユーザーの決め(出どころ U)は変えていない。

### 9.7 試験(CX5)

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| 赤 A | 新しい試験と、直す前の製品のコード(2e3f7c28) | `ASighupThePolicyCancelsEndsNoRun`(取り消した SIGHUP の後に `running` が消えた)と `MarkerTests.AHangCaughtBeforeASignalsChangeIsStillRecorded`(止まりが書かれず pending が残った)が赤。ほかの 84 本は緑(コードの正しい `ASighupDuringACallLeavesTheRunToTheNextStart` も) | `target/m7/fix5/fixup/red/A-head-product.*` |
| 赤 B | 同じ試験と、直し 5 の前の `PolicyHost.cs`、`PolicyMarkers.cs`(91e659a6) | 形を変えた直し 5 の 5 本が全部赤(`running` が残る。SIGHUP だけの続けたログアウトで last-good が脇に置かれた) | `red/B-before-fix5-product.*` |
| 赤 C | 赤 A の木に 1 行の変異(`Terminated` がいつも `callInFlight: false` を渡す。CX5 M3 の退行) | `ASighupDuringACallLeavesTheRunToTheNextStart` が赤(`running` が `builtin` でなく消えた)。変異は戻した | `red/C-mutation.*` |
| 緑 | 直した木 | `ProcessTests`、`MarkerTests`、`WatchdogTests`、`HostTests` の 117 本が緑。新しい 3 本、直し 5 の 5 本、前からの SIGTERM の対の 9 本を 10 回続けて、90 本全部緑 | `green/` |

### 9.8 門(CX5)

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| 最後の木 | 直しと文書 | judgment-log 125.9 の J-8375(`check-cs.sh` の 1 回目は J-8382 の揺れで 1 本落ち、同じ木の 2 回目が全部緑。J-8386) | `target/m7/fix5/fixup/logs/check.log`、`check-cs.run1.log`、`check-cs.log`、`tree.txt` |
| R の最後の木 | R の直しと文書(9.9) | judgment-log 125.10 の J-8385 | `target/m7/fix5/fixup/logs/r-check.log`、`r-check-cs.log`、`r-tree.txt` |

- 製品のコードを変えたので(CX5 の M1 と m1)、直しの差分の Codex の R(CX5R)を次に回す(記録は `target/codex-review/m7-fix5/CX5R.*`)。

### 9.9 R(CX5R: CX5 の直しの差分)

| 束 | 範囲と中身 | モデル | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|
| CX5R | `2e3f7c28..8992d15c`: CX5 の直し(取り消された信号、信号の後の止まり、ログアウトの試験、最中の試験、文書) | gpt-6.2-sol、high、fast、read-only | 1 / 3 / 3 | 0 / 0 / 7 | 7 / 0 / 0 |

- 回し方: 作業者が CX5 と同じ形で切り離して起こした(`capped.sh --mem 4G` の下。終了コード 0、`.err` に使用の上限の字はない。作業木は回の前と後で clean)。Codex はビルドも試験も回さず、上流の源を URL で引いた。元の記録は `target/codex-review/m7-fix5/CX5R.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)。指揮の段の指図のとおり、R は 1 回だけ。
- Codex は、M1 の直し(ホストの登録が最も古く、`Cancel` を最後に見る)、二連送の pidfd と 2 つ目の ESRCH、封の後の `Activated`、`EndWell`、`Promote` の途中、文書の `policy` と last-good の文、125.9 の 11 行の 9 欄はコードと合うと書いた(何も無いという証しではない)。
- 重さは J-3536 の規則(judgment-log 125.10 の J-8376)。

| 指摘 | 中身(要約) | 判定 | 仕分けの重さ | どうしたか |
|---|---|---|---|---|
| R1(critical) | 試験の pidfd を開く前に子が終わって回収され、番号が使い直されると、HUP や後片付けの KILL が試験を回す人のほかのプロセスに届く | 筋としては確か。番号の使い直しには `pid_max`(この机は 4194304)を巡る割り当てが窓の内に一回りする要があり、普通は届かない。前からの試験の `Process.Kill()` も同じ形 | minor | 直した: 起動の直後に pidfd を開き、開いた後に .NET の終わりの記録と照らし、信号と KILL をそれで送る(J-8377) |
| R2(major) | CX5 m1 の直しは、見張りの止まりがホストの終わりより先に目印に届く順だけを閉じる。信号の handler が合間と読んで封じ、既定の動作がホストを先に終えれば止まりは残らない(`Hung` は目印の前に標準エラーへ書くので窓はマイクロ秒でない)。セッションの正常な終わりも同じ。J-8369 の「同じ規則」は誤り | 確か | minor(狭い窓の競合。失うのは 1 回の止まりの記録で、次に止まれば捕まる) | 信号の側を直した: 見張りは捕まえた呼び出しを覚え(`Watchdog.EndsInACall`)、信号はそれを呼び出しの中と読む。セッションの正常な終わりは記録だけ。J-8369 を日付の注で正した(J-8378) |
| R3(major) | 取り消しの試験は、HUP の callback が走らなくても通る(2 秒の待ちも Pong も、それが走り終えたことを示さない) | 確か | minor(試験だけ) | 直した: 見本の handler が走ったことをファイルで知らせ、試験はそれを待ってから目印を見る(ホストの handler は同じスレッドで次に走る。J-8379) |
| R4(major) | 最中の試験は 1 秒の起動の見張りと競り、正しい実装でも偽の赤がありうる(偽の緑はない) | 確か | minor(試験だけ) | 記録だけ(J-8380。揺れたら試験用の子に止めた時計の見張りを渡す) |
| R5(minor) | `IgnoresOrBlocks` は主のスレッドの `SigBlk` をプロセスの前提として扱う | 確か | minor | doc に主のスレッドのもの(子が始まったマスク)と書いた。前提の確かめのまま(J-8381) |
| R6(minor) | daily-use: 良いソースになる前に元に戻しても、走る試用の世代が後で良いソースになれば、次の起動でその写しが走る | 確か(`GenerationalPolicy` は試用の世代の `SourceSet` を昇格させる) | minor | 文書を直した(J-8381) |
| R7(minor) | 文書の言い切り: 「合間に来た」(判定は handler が走る時)、ADR の合間の行の `compiling`、「どれも取り消さなかったときだけ」、m7-plan の「脇に置かれなくなる」 | 確か | minor | 文書を直した(J-8381) |

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| 赤 D | R の試験の最初の形と 8992d15c の製品のコード | 見張りの試験の最初の形(`InFlight` が捕まえた呼び出しを返す)が赤。その形は `GenerationTests` の 4 本が留める `InFlight` の意味を変えたので捨てた | `target/m7/fix5/fixup/red/D-cx5-product.*` |
| 赤 F | R の試験と、`EndsInACall` が前のとおり答える形だけの実装 | `WatchdogTests.AHostEndsInACallTheWatchdogCaughtAfterItReturns` だけが赤(捕まえた呼び出しが返った後に偽) | `red/F-stub.*` |
| 赤 E2 | R の試験と、CX5 の前の `PolicyHost.cs`、`PolicyMarkers.cs`、`Watchdog.cs` に形だけの `EndsInACall` | 強めた `ASighupThePolicyCancelsEndsNoRun`(見本の知らせの後に `running` が消えた)、見張りの新しい 1 本、CX5 の止まりの 1 本が赤 | `red/E2-before-cx5-product.*`(最初の形の試験の `E-*` も同じ 3 本) |
| 緑 | 直した木 | `ProcessTests`、`MarkerTests`、`WatchdogTests`、`HostTests`、`GenerationTests` の 173 本が緑。R で変えた試験と新しい 1 本の 10 本を 10 回続けて、100 本全部緑 | `green/R-*` |
