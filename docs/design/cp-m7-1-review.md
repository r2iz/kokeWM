# CP-M7-1 の Codex の見直し、C16 の関門の直し、3 つの観点の監査、締め

- ステータス: 記録(2026-11-08、CP-M7-1 の前半の統合の時点。2026-11-09 に 3 つの観点の監査(9 章)と締め(10 章)を足した: 閉じない。judgment-log 100.11 の J-6095。同じ日にユーザーの答えで**閉じた**(11 章。judgment-log 101 章の J-6109))。ブランチ `m7`。出どころは、仕分けと直しと統合の決めが A。ユーザーの決めを変える直しはない(仕分けの `user_decision` はどの行も false)。ユーザーに見せる点が 1 つある(7 章の J-5928)。
- CP-M7-1 の観点(m7-plan 6 章の CP-M7-1 の行): **Codex の見直し**(この記録)、**C16 の関門の赤の直し**(98.7 の J-5816、J-5878。5 章)、**静かな時の関門の回し直し**(このワークフローで統合の後に測りの係が回す)、**3 つの観点の監査**(9 章)、**締め**(10 章)。付録 C の C-16 の行(`deferred=C-16`)を閉じるかは、静かな時の回し直しが決める。
- 束: CX1(C16: 主のループの予算)、CX2(E0/E1: koke-ir、段 4 の効果の契約、SDK の Effects、継ぎ目)、CX3(S2/JF: 訳し手、SDK の Simulations、Compiler の driver、Host のコンパイルの試し、起こし手の GC の上限)。範囲はどれも `0fa3a58f..4817699d`(M7 の 1 回目の始めから 3 回目の関門の測りまで)、読むだけの作業木 `target/wt-cp-m7-1`(4817699d、clean。この統合で消した)。ワークフロー `wf_7e0f8580-0b0`(台本 `m7-cp1`、2026-11-08 05:41 に 3 つを並べて始め、05:47–05:48 に終わった)。計画の行は 2 束だったが、E0/E1/S2/JF の差分が約 3 万行なので 3 束にした(指揮の判断 J-5975)。
- 直し: 2 つの鎖。鎖 C16(作業木 `target/wt-m7-FX16`): 作業者 FX16(関門の赤、J-5721、J-5820 の (i))→ FXC1(CX1 の確かな 3 件)→ 確かめ手 2 人(C16-budget: UI の時計と始めの規則と測り。C16-order: 落としの道と主と worker の順)。鎖 ES(作業木 `target/wt-m7-FXE`): 作業者 FXE(CX2、CX3 の確かな 13 件と J-5859)→ 確かめ手 1 人(ES-es)。patch は `target/m7/cp1/{C16,ES}.patch`(どれも 4817699d からの差分)、赤は `target/m7/cp1/red/<鍵>/`、ログは `target/m7/cp1/{C16-logs,C16-verify,C16-order,ES-logs,ES-es-logs}/`。統合は 2 つの署名なしのコミット(C16、ES。J-5226)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m7-1/{CX1,CX2,CX3}.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX1.triage.md`–`CX3.triage.md`(3 章に載せた)、直しの patch と報告と赤とログ `target/m7/cp1/`。
- 判断: `docs/design/judgment-log.md` の 99 章(99.1 CX1 の仕分けの J-5884–J-5888、99.2 FX16 の J-5889–J-5906、99.3 FXC1 の J-5907–J-5919、99.4 C16-budget の J-5920–J-5929、99.5 C16-order の J-5930–J-5937、99.6 CX2 の仕分けの J-5938–J-5941、99.7 CX3 の仕分けの J-5942–J-5944、99.8 FXE の J-5945–J-5963、99.9 ES-es の J-5964–J-5970、99.10 統合の J-5971–J-5981。作業者の仮の番号 J-6600–J-6799 を統合で割り直した)、100 章(後半: 100.1–100.5 の関門の最後の直しの J-5993–J-6042、100.6 の静かな時の関門の 3 回目の J-6043–J-6052、100.7 の監査の指摘と行き先、100.8 の AFX の J-6053–J-6079、100.9 の確かめの J-6080–J-6087、100.10 の統合の J-6088–J-6094、100.11 の締めの J-6095–J-6103)。
- 略: m7-plan の略(`KC/` = `crates/kokewm-core/src/`、`KU/` = `crates/koke-ui/src/`、`KI/` = `crates/koke-ir/`、`CS/` = `policy/`)。`CX1-2` は束 CX1 の 2 番目の指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と cp-m6-r-review の 2 章と同じ。

## 0. 要約

- **回した**: 3 つの束(gpt-6.1-sol、reasoning effort high、`service_tier="fast"`、read-only)。3 つとも 1 回で終了コード 0。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。
- **指摘**: 21 件(Codex の重さ: critical 0、major 18、minor 3)。
- **仕分けの後**: 確か 16、重複 3(CX1-1 = J-5816、CX1-5 = J-5721/J-5801、CX1-8 = J-5820 の (i))、取り下げ 2(CX1-3、CX1-6)。重さは critical 0、**major 6**(確かな major 5: CX1-2、CX1-4、CX1-7、CX2-1、CX3-1。重複 1: CX1-1)、minor 13(取り下げの 2 件は重さなし)。
- **直した**: 確かな 16 件は全部、試験を先にして直した(4 章)。重複の 3 件は関門の直しの回(FX16)が直した(CX1-8 は `discard` の分だけ。`unlock` の競りは開いたまま: J-5933)。CX2-3 は道具を直し、数の測り直しは静かな時の測りの係に回した。
- **関門の赤の直し**(5 章): J-5816 の (a)(最初でない単位は見積もりが UI の時計の残りに収まるときだけ始める。J-5593 の始めの決まりに代わる)、J-5878(道具 7 の部品で原因を確かめ、worker の結果の見積もった run の受け渡しを縛った)、J-5721(宣言、提案、保ち、kokeWM の木、pin の木の最後の落としを worker へ)、J-5820 の (i)、J-5859(古い crashes の行の刈り)。
- **確かめ手が見つけて直したもの**(6 章): 道具 7 の温めの段がプロセスの最初の組みを測っていなかった(J-5920)、例外のループの中身を出す(J-5921)、pin の木の主の落とし(J-5930)、変換した宣言の off-loop の落としに試験がなかった(J-5932)、`Math.Clamp` の流れた上下限(J-5965)、snap zone の遷移の `user_effect` の段の門(J-5964)。
- **測った数**(どれも負荷の下で、関門の読みでない): FX16 の 5 回で道具 7 のループの木の 8 窓は 5 回とも 500 µs の内(p99 363–402 µs、最長 373–496 µs)、Bare の 1 窓は 5 回とも内(最長 ≤ 337 µs)、ループの木の 1 窓は 2 回が線の際で越えた(511、528 µs。J-5904)。FXC1 の後は worker の木の結果が入るようになり、道具 7 と 8 が大きな木の公開を測るようになった(J-5918)。Crowded ×8 には公開の 1 単位で約 4–5 ms の例外がある(J-5922)。
- **ユーザーの決め**: どの直しもユーザーの決めを変えない(7 章)。ユーザーに見せる点: CX1-4 の直しで、257–4096 ノードで現れるノードが 256 以下の木は M6 の主のループでなく worker で組まれる(J-5928)。
- **次**: このワークフローで静かな時の C16 の関門の回し直しと M6 の終わりの木との A/B(J-5976)と J-5612 の重みの測り直し、次の回で 3 つの観点の監査(9 章)と CP-M7-1 の締め、その後に E2(CPU の見張りの値を先に決める)、S3。
- **後半、監査、締め**(2026-11-09 に足した。8.2、9 章、10 章): 静かな時の関門の 3 回目は緑(上限 384)、監査は 23 件で、どれも直したか行き先の行がある。監査の直しの後の静かな時の道具 7、8 が 12 回のうち 6 回線を越えたので **CP-M7-1 は閉じない**(J-6095)。付録 C の C-16 は保留(J-6097)。次の回は CP-M7-1 の 3 つ目の部分(越えた単位の原因を部品で見て、要れば上限を取り直し、静かな時の関門をもう一度。J-6096、J-6098、J-6100)。

## 1. 束の記録

| 束 | 中身(範囲 `0fa3a58f..4817699d`) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX1 | C16: koke-ui の純粋な作りと `LayoutWorker`、koke-text の測りの差分と写し、app/ui の worker の作りと入れ、公開の道、UI の時計、手放しの順、worker の起こし直し、`DeferredDrops`、スレッドをまたぐ `RevisionAudit`、測りの道具 | gpt-6.1-sol、high、fast、read-only | 251,764 | 0 / 7 / 1 | 0 / 4 / 2(取り下げ 2 は重さなし) | 3 / 3 / 2 |
| CX2 | E0/E1: koke-ir(KIR1 の形、検べ、重み、解き手、subnormal、hypot)、段 4 の効果の契約、SDK の Effects、継ぎ目の試験とゴールデン、fx の `ir_join` | 同上 | 262,175 | 0 / 2 / 1 | 0 / 1 / 2 | 3 / 0 / 0 |
| CX3 | S2/JF: 訳し手 `Koke.Policy.Translate`、SDK の Simulations と `SimulationMath`、Compiler の driver、Host のコンパイルの試し、起こし手の `DOTNET_GCHeapHardLimit` | 同上 | 205,004 | 0 / 9 / 1 | 0 / 1 / 9 | 10 / 0 / 0 |

- 仕分けは束ごとの仕分け役が、引かれた行を 4817699d の木(`target/wt-cp-m7-1`)で読み直して確かめた(読むだけ)。重複は開いた項(J-5816、J-5878、J-5721/J-5801、J-5820、J-5857–J-5860、J-5740、3 回目の頭の記録の開いた点)と照らした。
- 下の 3 章の表は仕分けの表のまま(束ごとに列の形が少し違う)。行の場所(file と行の番号)は仕分けの時の木のもので、直しで動いたものがある。

## 2. Codex の回し方

- 形(束ごと。台本 `m7-cp1` の写しは `target/m7/cp1/m7-cp1-v1.js`):
  `scripts/capped.sh --mem 4G --timeout 5400 -- codex exec --skip-git-repo-check --sandbox read-only --cd <読むだけの作業木> -m gpt-6.1-sol -c 'service_tier="fast"' "<求め>" < /dev/null > <束>.md 2> <束>.err; echo "codex exit $?" > <束>.exit`(背景で、PID を `<束>.pid` に)。モデルは gpt-6.1-sol、reasoning effort は high(`.err` の頭)、承認は on-request、sandbox は read-only。求め(`<束>.request.txt`)には束の名、対象のパス、特に見てほしい点、範囲(コミットの範囲)、設計の文書、ユーザーの決めの一覧、重さの言葉、「読むだけで何も動かさない、ほかのモデルを起こさない」を入れた。
- 作業木: `target/wt-cp-m7-1`(4817699d、clean。仕分けの間は変えず、この統合で消した)。
- 仕分けの規則は cp-m6-r-review の 2 章と同じ(65 章の J-3536 の重さ)。下げた理由は束ごとの表の頭と行に書いた。C# と値が違う訳し手の穴(CX3-2–CX3-7)は、kokeWM が C# の体を走らせず訳した KIR1 は検べと予算を通るので minor に下げた(J-5942)。製品でまだ届かない潜んだ振る舞い(CX2-2: `user_effect` は E5 まで当てない)も minor(J-5938)。
- ユーザーの決め(出どころ U)を変える直しはしない。契約の面を広げるもの、vendored Smithay を変えるもの、ダウンロードの要るものは勧めて記録するだけにする(この回にはなかった)。

## 3. 束ごとの仕分けの表

### 3.1 束 CX1(C16: 主のループの予算)

Codex: exit 0、8 件(major 7、minor 1)、tokens used 251,764。4817699d のコード(`target/wt-cp-m7-1`)で 8 件とも読んで確かめた。確か 3 件(CX1-2、CX1-4、CX1-7。どれも major)、重複 3 件(CX1-1 = J-5816、CX1-5 = J-5721/J-5801、CX1-8 = J-5820 の (i))、取り下げ 2 件(CX1-3、CX1-6)。重さは cp-m6-r-review の 2 章の規則(65 章の J-3536)。どの直しもユーザーの決め(J-4253 の 256 ノードと費用 768 の境、4096 ノード、C# が宣言し Rust が評価)を変えない。持ち主はどれも C16 の鎖(`KC/app/ui/`、`KU/`)。

| ID | Codex | 仕分け | 判定 | 指摘 | 場所 | 確かめたこと | 直し(試験が先) | ユーザーの決め | 持ち主 |
|---|---|---|---|---|---|---|---|---|---|
| CX1-1 | major | major | 重複(J-5816、J-5877) | 最初でない単位を、終わりの費用を見ずに始めるので 8 窓のループの木で 500 µs を越える | `KC/app/ui/ui_clock.rs:88`、`windows.rs:847`、`drive/tests/loop_audit.rs:192` | 指摘のとおりだが J-5816 の (a) そのもので、関門の赤(98.7)の原因として記録済み。`loop_audit` の 900 µs の L2 は今の決まり(J-5593)を留めているので、(a) を採るときに一緒に改める | J-5816 の (a) の直しの回で: 最初でない単位は presence の費用(と公開の見込み)から見積もった時間が残りに入るときだけ始める。L2 `loop_audit` の 300 µs × 2 の期待を「2 つ目は次のループへ」に改めて赤を見る | なし((c) だけがユーザーのもの) | C16 |
| CX1-2 | major | major | 確か | worker の 1 つの仕事が窓の変わる間隔より長いと、返る結果はいつも古い token として捨てられ、変わり続ける間は decoration が入らない(飢え)。測りの道具 7 も入れの数を数えないので見落とす | `KC/app/ui/windows.rs:847-858`(待つのは `installs.waits` の結果だけ)、`windows.rs:1276-1284`(サイズが変われば組み直す)、`entity.rs:421-457`(`propose` が lane の token を進める)、`entity.rs:497-499`(`install` は完全一致)、`KU/worker.rs:439-454`(待つ求めだけを置き換え、走っている仕事は残る)、`drive/tests/ui_clock_budget.rs:291-327` | 走っている仕事 1 の間に組み直しが 2、3 を出すと awaited は 3、1 は `Install::Stale`。worker が 3 を取っても間に 4 が来れば同じ。J-5595 は「待ちの列の結果だけを待たせ、worker にある求めは置き換える」を飢えを避けるために選んだが、走っている仕事の結果が古くなる筋(間隔 < 仕事の時間)は扱っていない。J-5489 は 4096 ノード 8 つの遅れを 1 本で 39–124 ms と測っており、1 窓の仕事でも 144 Hz の commit の間隔(約 6.9 ms)に近いか越えうる(推論)。道具 7 は約 1 ms ごとに全窓をリサイズし、測る間の入れと公開の数を求めないので、worker の木の組の数が古い結果を捨てるだけのループでも緑になりうる(推論。数は持っていない) | 試験が先: L2(`windows::tests::invariants`)で偽の worker の最初の仕事を止め、その間に毎ループのリサイズを続け、止めを解いた後もリサイズを続けながら数ループの内に新しい revision が公開されることを見る(今は赤のはず)。直し: lane ごとに「worker にある token」と「後に欲しい最新の入力」を分け、走っている仕事がある間のふつうのリサイズや hover は最新の入力だけを溜め、結果が返ったら(base と epoch を見て)入れてから溜めた入力で求める。新しい configure、mapping、unmap はいまの cancel と求め直しのまま。または Now の lane だけ「走っている token より新しくない結果でも見えより新しければ入れて、すぐ最新を求める」。道具 7 と本物の測りに、測る間の入れと公開の数(組ごと)と最後の入力への収束を成り立ちの条件として足す。J-5595 に注 | なし | C16 |
| CX1-3 | major | — | 取り下げ | 期限の代わりの非常の枠が configure した insets と違う insets を出し、外枠が 6 px と 11 px 増える | `KC/app/ui/entity.rs:473-479`、`KC/app/decoration.rs:300-307`、`KC/app/ui/drive.rs:461-466` | 何も見せていない(`Shown::Bare`)飾った窓の枠の幾何は、`shown_insets` で revision がなければもう `emergency_insets()`。代わりの枠(`Shown::Emergency`)も同じ insets なので、`follow_decoration_insets` は枠を変えない。configure を求めないのは J-5598 の決め(「revision のない窓の枠の幾何はもう非常の insets」)のとおり。木の insets への跳びは木が来たときの 1 回で、M6 の Bare の窓と同じ | — | — | C16 |
| CX1-4 | major | major | 確か | present が少ない 4096 ノードの木は `Place::Frame` になり、主のループが全部のノードを選ぶ(と新しい木なら `MotionDecl::of` も全部) | `KU/presence.rs:24-45`(費用は present のノードだけ)、`KU/resolve.rs:68-115`(`Selection::new` は absent の判定の前に全ノードの style を解く)、`KC/app/ui/windows.rs:1381-1388`(Frame は主で `job.build`)、`windows/kept.rs:40-65`、`layouts/job.rs:143-146` | 根と ClientArea だけが present で残りが absent の木は presence が Frame。組み直し(組の変わり、hover の層のある所の hover)のたびに主で 4096 ノードの選び(J-5485 の Crowded の選び p99 1,040 µs と同じ桁、推論)。1 つの単位だけで越えるので UI の時計の例外に数えられ、関門の「例外でないループ」の線にも入らない。audit も presence で「ループの木」と数えるので windows の L2 の不変も見ない。J-5694 の「主のループで大きな木を選ばない」に反する | 試験が先: KU の L0 で 4096 ノード、present 2 の木の presence が Frame であることを留め、KC の L2 で audit が主のスレッドの選びの数をノードの数で見て(またはその木の選びが主で 0 であることを見て)赤を見る。直し: `Place::of` に木の全ノードの数(と case、motion の数)を入れた「準備の費用」の決まりを足し、`tree.len() > SYNC_LAYOUT_NODES` の木は選びと `MotionDecl` を worker で作る(レイアウトの 256/768 の境はそのまま)。あるいは `Selection::new` で absent の部分木の style を解かず飛ばす(L0 で M6 の道と同じ結果を確かめる)。両方なら主の費用は present の数に比例する | なし(J-4253 の境はレイアウトのまま) | C16 |
| CX1-5 | major | minor(下げた) | 重複(J-5721、J-5801) | 宣言、提案、保ち、own が持つ木の最後の drop が主に残る | `KC/app/ui/revision.rs:97`、`windows.rs:299`、`places.rs:178`、`windows/tests/drop_cost.rs:70` | J-5801 で測って記録した開いた点(Crowded 約 4.2 ms、再宣言の道で UI の時計の外)。勧めの向き(`places` と窓の持ち手の木を `DeferredDrops` と同じ溜めへ)も同じ。再宣言のときの 1 回の止まりで、ふつうの使い方で振る舞いは違わないので minor | J-5801 の勧めの回で: 一度も revision にならなかった木の最後の落としのスレッドを audit で数える L2 を先に足す | なし | C16 |
| CX1-6 | major | — | 取り下げ | 待つ求めの上限があっても garbage、notes、forget は際限なく溜まり、chores が仕事を飢えさせる | `KU/worker.rs:385-394`(`next` は chores を全部まとめて取る)、`worker.rs:439-454`、`KC/app/ui/layouts/job.rs:32-42` | 溜まるのは 1 つの仕事が走る間に主が渡した分だけで、worker は次の仕事の前に全部をまとめて落とす(`std::mem::take` の 3 つ)。置き換えた求め(`RevisionJob`)は `Arc` と小さな値で、捨てる結果はループごとに鍵あたり 1 つ。仕事は有限の純粋な計算(4096 ノードまで)なので量は「仕事の時間 × ループの頻度」で縛られる。chores の処理は落としと note の適用だけで短く、まとめて取るので仕事の前の 1 回で空く。際限のない溜めにはならない | — | — | C16 |
| CX1-7 | major | major | 確か | 本物の測りの変種は worker の木だけを測り、主のループの 256 ノードのレイアウトを本物の `LayoutMeasure` で測っていない | `KC/app/ui/windows/tests/real_measure_budget.rs:221-251`、`294-316`(`largest(dress)` だけ)、`drive/tests/ui_clock_budget.rs:216-232`(ループの木は固定の送りの fixture)、`text_cache/measure.rs:68` | 指摘のとおり。ループの木の組は固定の送りでもう線の際(1 窓 p99 346–399 µs、J-5877)。J-5816 自身が「本物の測りの session ではレイアウトがもっと重い」と書くが、それを測る道具がない。J-5816 の (a) の直しの後の関門は固定の送りの数だけで緑になりうる | 試験が先: `real_measure_budget` の組に `largest_loop_tree` 相当(256 ノード、費用 ≤ 768、文字の葉)を足し、その組では主のスレッドの layout の数(audit の `Work::Layout, On::Loop`)が 0 より大きいことを any build の試験で求める。測りは冷えた時(見積もった run がある)と全 run を測れた後を分けて、組ごとに母集団の数、入れ、公開、見積もった run、例外を出す | なし | C16 |
| CX1-8 | minor | minor | 重複(J-5820 の (i)) | `alive()` の後に worker が終わると、`discard` と `unlock` が持ち物を主で落とす | `KC/app/ui/layouts/worker.rs:187`、`KU/worker.rs:228-252` | J-5820 の (i) と同じ競り(worker が終わる回だけ、セッションに 3 回まで)。向き(死んだ worker からも持ち物を `into_leftovers` へ返す)も記録のとおり | J-5820 の (i) を直すとき(koke-ui の API を変える) | なし | C16 |

注:
- CX1-2 の後半(道具 7 が入れの数を求めない)は CX1-7 と同じ「測りの道具が言うものを測っているか」の穴だが、根(走っている仕事の結果の飢え)が別なので CX1-2 に入れた。CX1-2 の直しの前に、道具 7 の worker の木の組で測る間の入れの数を出すだけでも、関門の worker の木の数(98.7)がどれだけ入れを含むかが分かる。
- CX1-4 の直しは J-5816 の (a)(費用の見積もり)と同じ所(`Place::of`、`presence`)に触れるので、同じ回で見ると見積もりの決まりを 1 つにできる。
- J-5878(Bare の 1 窓の最長)と重なる指摘はない。CX1-2 の筋が道具 7 の worker の木の組の母集団を変えうるので、J-5878 の部品の分け(最長のループの番号と部品)と一緒に見ると原因の候補が絞れる(推論)。

### 3.2 束 CX2(E0/E1: koke-ir、段 4 の効果の契約、SDK の Effects、継ぎ目)

束 CX2: E0/E1(koke-ir、段 4 の効果の契約、SDK の Effects、継ぎ目の試験とゴールデン、fx の ir_join)。

Codex: gpt-6.1-sol(high、service_tier fast)、exit 0、262,175 tokens、3 件(Codex の重さ: critical 0、major 2、minor 1)。読みだけ(ビルド、試験、dotnet は回していない)。コードは 4817699d(`target/wt-cp-m7-1`)で 3 件とも確かめた。

- 仕分けの後: 確か 3、重複 0、取り下げ 0。重さは critical 0、**major 1**(CX2-1)、minor 2(CX2-2 は major から下げた、CX2-3 は同じ)。ユーザーの決め(U)に触れる指摘はない。持ち手はどれも ES。
- 開いた項(J-5816、J-5878、J-5721/J-5801、J-5820、J-5857–J-5860、J-5740、3 回目の頭の記録の開いた点)とは重ならない。CX2-3 は 3 回目の開いた点「静かな時の hypot の重みの測り直し」と同じ道具(`examples/cost_weights.rs`)の別の op で、重複ではないが同じ回で直して測り直すとよい。
- 頼みの対象のパス `crates/kokewm-core/src/app/fx` はない(実のパスは `crates/kokewm-core/src/fx/look/ir_join.rs`)。Codex は自分で実のパスを見つけて読んだ。
- Codex が当たらないとしたこと(仕分けで見直さず、そのまま記録): 検査を通った KIR1 で解き手が panic、UB、際限のない時間やメモリになる道はない。hypot は Rust と C# で同じ手順。カーソルの厳しい読みは段 4 の接続だけ、`tier3.binpb` に差分なし、効果の proto は凍結の表と一致。ゴールデン(C# の生成、Rust の解き手、fx)はつながっている。仕分けの読み(`check.rs` の型と範囲の検べ、`solve.rs` の評価、`math.rs`、`hypot.rs` と `SimulationMath.Hypot`、`IrMath.Apply`)でもこれと違う所は見つけていない。

| ID | Codex | 仕分け | 判定 | 指摘 | 場所 | 確かめたこと | 直し(試験が先) | ユーザーの決め | 持ち手 |
|---|---|---|---|---|---|---|---|---|---|
| CX2-1 | major | major(同じ) | 確か | 記録の切り分け(`Cut`)が、毎フレームの条件の `Select` の取らない側にある始めの類の合成の式を始めの出力に上げるので、その式が ±inf や NaN になると始めの写しが非有限を書き、始めの入口を見張る形(継ぎ目の試験の `Interface`、`EntrySpec::new` の既定)では `Fault::NonFinite` で落ちる。C# の参照は有限な値を出す | `policy/Koke.Policy.Sdk/Effects/EffectRecorder.cs` 241–257(`Cut`)、259–268(`FrameInput` の `StartOutput`)、`crates/koke-ir/tests/effects_grid/mod.rs` 150–171(始めは見張りあり、毎フレームは `without_finite_watch`)、`crates/koke-ir/src/solve.rs` 564–568、`crates/koke-ir/src/interface.rs` 93–101(見張りは既定で入)、m7-plan 4.3 の表の `Select` の行(274: 取らない側の非有限は見張りにも出ない)、J-5609 | `Cut` は毎フレームの出力から辿り、`PhaseOf(n) == Start` の節で止めてそれを始めの出力にする。`Select(e.Time >= 0, 1, e.Rest.Width / 0)` のような式では条件が Frame、割りが Start なので、割りの節が始めの slot になる。始めの写しは `Stores::EverySlot` でその slot を必ず書く。見張りは入口ごとで slot を選べない(`CheckedEntry::watch`)ので、始めの入口を見張ると取らない側の非有限で落ちる。`EffectReference.Evaluate` は値で Build を回し、取った側だけを出す。今の 4 つの見本(fade、zoom、zap、squeezimize)とゴールデン(`effects-sdk-grid.txt`)にこの形はない。製品の評価(E2)はまだつながっておらず、凍結の注(m7-stage4-freeze 1.2 の J-5650)は E2 の `Interface` の `Phase` と `Stores` を決めるが見張りを決めていない。継ぎ目の試験が既定の見張りでこの形を表しているので、E2 がそれに倣うと普通の効果(行き先の幅で割る式を片側に持つ select など)が落ちる | 試験が先: C# の `EffectGridTests`(か `EffectRecordTests`)と koke-ir の `tests/effects_sdk.rs` に、毎フレームの条件で片側が始めの類の非有限(`Rest.Width / 0`、`0 / 0`)の `Select` を持つ見本を両腕の向きで足し、C# の参照、記録した 2 つのプログラム、Rust の解き手が同じ出力を出すことを見て、今の継ぎ目の `Interface` で赤(`NonFinite`)を見る。直し(勧め): 費用を変えない形を選ぶ。始めの slot の順は J-5650 で「動かす値の from、to、velocity、段の行き先、その後に切った値」なので、koke-ir に「この slot だけを見張る」(例 `EntrySpec::watch_slots(0..n)`。一般の API で、効果の知識を入れない)を足し、継ぎ目の試験(と E2)は始めの入口の見張りを動かす値の場所だけにする。切った値の非有限は毎フレームの写しに運ばれ、取った側だけが出力の見張り(4.3、4.4 の縁の検べ)に掛かる。Codex の案(始めの記号の葉だけを切り、合成の式を毎フレームに残す)は意味は正しいが毎フレームの費用が増え、ゴールデンの program が全部変わるので採らない(採るなら費用の見直しとゴールデンの作り直し)。どちらでも m7-stage4-freeze 1.2 の J-5650 の注に「始めの入口の見張りは動かす値の場所だけ」を足す | なし | ES(koke-ir、SDK の Effects、koke-ir の試験) |
| CX2-2 | major | minor(下げた) | 確か | `effect = UNSPECIFIED` で `user_effect` を持つ遷移は、命令の検べで丸ごと「指定なし」になり `user_effect` が消える | `crates/koke-policy/src/transition.rs` 76–97(84 の早い return)、`crates/koke-policy/src/check.rs` 406–418(`transition_of`)、`transition.rs` 63–73(`by_command` も `Unspecified` で `Configured`)、`crates/koke-policy/src/check/declarations.rs` 84–96(規則の道)、`proto/kokewm/policy/v1/policy.proto` 690–695、`policy/Koke.Policy.Sdk/Animation.cs` 90–96 | proto と SDK の文書は「`user_effect` を `effect` の代わりに走らせ、`effect` は低い段の接続と忘れた、断った ID が取る」。SDK は `Transition.Unspecified with { UserEffect = … }` を作れる(`UserEffect` は `init`)。`transition::check` は `effect` だけを見て `Ok(None)` を返し、`SetMinimized`、`SetState`、`Place`、`ActivateGroup`、`ManageReply.open` の検べ(`transition_of`)で遷移が `None` になる。規則の道は `..spec` で元の spec を戻すので `user_effect` は残る(ただし締めていない duration、検べていない curve と params も残る)。下げた理由: 4817699d ではどの道も `user_effect` を当てない(`app/policy/bridge.rs` 553 は `user_effect: _`、m7-stage4-freeze 1.1 の注 J-5630「app はまだ当てない」)ので、今の振る舞いは変わらない。E5 が当てる前に直す | 試験が先: koke-policy の L0 に、`effect = Unspecified`、`user_effect = Some(EffectId(1))` の `SetMinimized` と `ManageReply.open` を `check` に通し、検べの後も `Some(EffectId(1))` が残ることを見る(今は赤)。規則の道は、断った spec(NaN のばね)と `Unspecified` の spec で `user_effect` が残るときに duration が締まり、curve が検べた形であることを見る(今は赤)。直し: `transition::check` は `effect == Unspecified && user_effect.is_none()` のときだけ `Ok(None)`。`user_effect` があれば duration を締め curve を検べ、params は「`effect` が Unspecified のときの params をどう読むか」(今は `ParamsOfAnotherEffect` で断る)を決めて記録する。規則の道の `..spec` は検べた値から作り直す(断ったときは `user_effect` も外すか、検べた部分だけ残すかを決めて記録)。`by_command` の `Unspecified` と `None` の扱いは E5 が `user_effect` を読む所で揃える(ここでは文書の注だけ) | なし | ES(koke-policy) |
| CX2-3 | minor | minor(同じ) | 確か | 重みの測りの「sqrt -1 (NaN)」の型は、最初のブロックの後は sqrt(NaN) を測っている | `crates/koke-ir/examples/cost_weights.rs` 87(型)、326–343(`Shape::Carried`: `t = x · 0 + A`) | 運びは前の結果 `x` から `x · 0 + A` で引数を戻す。`sqrt(-1)` が NaN を返すと、次からは `NaN · 0 + (-1)` = NaN なので、4,096 ブロックのうち負の引数は最初の 1 回だけ。ほかの型で非有限を出すものはない(`exp 700`、`tan near pi/2`、`hypot 1e300 1e300` などはどれも有限)。sqrt の重み 3 が足りないとは言えない(負の引数の sqrtsd が assist を取るとは限らない)が、行の名の通りには測っていない | 試験が先(道具の自分の検べ): `cost_weights` に、どの型でも 2 ブロック目の運ばれた引数が型の `A` の bit であることを小さな program を解いて assert する検べを足し、今の `sqrt -1` で落ちるのを見る。直し: 負の引数の型は引数を前の結果から作らない形(各ブロックが自分の負の定数を読み、鎖は別の有限な値で運ぶ。`Shape::Random` の定数の読みと同じ作り)にする。比べと select で NaN を断つ形(Codex の案)は解き手の `Select` が分岐になりうり依存の鎖が切れるので、使うなら鎖が保たれることを記録する。3 回目の開いた点の「静かな時の hypot の重みの測り直し」と同じ回で測り直し、`docs/research/evidence/m7-e0/` と m7-plan 4.3 の重みの注を直す | なし | ES(koke-ir) |

### 3.3 束 CX3(S2/JF: 訳し手、SDK の Simulations、Compiler、Host の試し、GC の上限)

束 CX3: S2/JF(訳し手 `Koke.Policy.Translate`、SDK の Simulations と `SimulationMath`、Compiler の driver、Host のコンパイルの試し、kokeWM の起こし手の `DOTNET_GCHeapHardLimit`)。

Codex: exit 0、tokens 205,004、10 件(critical 0、major 9、minor 1)。4817699d のコード(`target/wt-cp-m7-1`)で 10 件とも確かめた。**どれも確か**(重複 0、取り下げ 0)。重さは仕分けの後で **major 1(CX3-1)、minor 9**。ユーザーの決めに触れる指摘はない(どれも出どころ A の持ち物の中で直せる)。持ち主はどれも ES の鎖(`policy/` と、起こし手の試験 `KC/app/services/tests/csharp.rs`)。

下げた理由(CX3-2–CX3-7 に共通): どれも利用者がわざと書かないと届かない形(下限が上限より大きい `Math.Clamp`、受け手に副作用のある `Config`、`[StructLayout(Explicit)]`、`System.Math` の名前の自前の型、static constructor、`new virtual` で隠した入口)で、`WindowSimulation` の doc comment のとおり kokeWM は C# の体を走らせない(SDK の試験の参照だけ)。訳した KIR1 はどれも検べと予算を通る有限のプログラムで、kokeWM と利用者のデスクトップは落ちない。崩れるのは「受けた C# と同じ値」という訳し手の約束だけなので、J-3536 の「普通の構成で届かない」に当たる。CX3-8–CX3-10 は行ごとの理由。

| ID | Codex | 重さ | 判定 | 指摘 | 場所 | 確かめたこと | 直し(試験が先) | ユーザーの決め | 持ち主 |
|---|---|---|---|---|---|---|---|---|---|
| CX3-1 | major | major | 確か | 0 lane の struct の 2 分の DAG(`E0 {}`、`E1 { E0 a, b; }` … `E60`)を状態にすると、名前の歩きが 2^60 回の再帰になり、期限も予算も効かずコンパイラのスレッドが戻らない。0 lane の要素の大きな InlineArray も同じ | `Translate/Layouts.cs:133-142`(`Array`)、`:159-176`(`AddNames`)、`Translate/SimulationTranslation.cs:173-187`(`Prepare` → `NamesOf`)、`Compiler/PolicyCompiler.cs:126-139`(期限は協調の取り消し) | `Of` は型ごとに溜めるので速いが、`AddNames` は `Fields.Count > 0` なら lane が 0 でも全部の field に降りる。lane の数は 0 なので `TypeLanes` と `MaxSlots` を通り、深さは一定なので `IfTooDeep` も止めない。`Prepare` と `Layouts` は `CancellationToken` を持たない(`ThrowIfCancellationRequested` は `EntryRun` の 2 か所だけ)。期限の `CancelAfter` は Roslyn と訳し手が見に来るときだけ効くので、`CompileAsync` の Task は終わらず、専用のスレッド 1 本の `_work` の後ろの保存も組み立てられず、ホストが終わるまで印 `compiling <hash>` が残る(走る世代は続く)。`[InlineArray(int.MaxValue)]` に `E0` 1 つの struct は `inner.Size * length == 0` で上限を通り、`Array` の 2^31 回の `AddRange` と `AddNames` の 2^31 回の文字列の組み立てになる。資源が縛られないので major のまま | 試験が先: 悪い見本 `Hostile/EmptyDag.cs`(E0–E60 の状態)と `Hostile/EmptyInlineArray.cs` を `TranslatorHostileTests` に足し、2G/60s の capped の子で KOKE7014 か期限の 1 行の診断で 10 秒の内に終わり、**その後の正しいコンパイルが通る**ことを見る(今は 60 秒で殺されるはず: 赤を記録)。直し: `Layouts` に `CancellationToken` と型の歩きの予算(例 `Budget.TypeVisits` = 65,536、`Of` と `AddNames` の 1 回ごとに数え、越えれば KOKE7014)を渡し、`AddNames` の頭で `ct.ThrowIfCancellationRequested()`。`layout.Size == 0` の部分木は歩かず、`Array` は `inner.Size == 0` なら繰り返さずに空の layout を返す(0 lane の state の field は名前を持たない) | なし | ES |
| CX3-2 | major | minor(下げた) | 確か | `Math.Clamp(x, lo, hi)` は実行時の上下限でも受け、C# の `lo > hi` の `ArgumentException` を KIR1 の投げない clamp に置き換える | `Translate/EntryRun.Calls.cs:195`、`Sdk/Effects/IrMath.cs:22-23` | 組み込みの表は上下限を見ずに `Op.Clamp` を出す。KIR1 の clamp が投げないのは E0 の決めのまま(m7-plan 6 章 E0 の注)で正しいが、訳し手は投げうる他の形(実行時の割り算 `RunTimeDivision`、`DoubleToInt`)を断っていて、clamp だけが穴。試験 `TranslatorOrderAndAliasTests.cs:164` は `b` と `b + Abs(c)` の順の上下限だけ、`TranslatorSemanticsTests` は意味の表の値だけで、逆の上下限を見ない | 試験が先: `Refusals/ClampBounds.cs`(`Math.Clamp(i.Dt, i.Scale, 1.0)` と `Math.Clamp(x, 2.0, 1.0)`)が KOKE7005 になる断りの見本(今は受けるので赤)。直し: 両方の上下限が定数で `!(lo > hi)` のときだけ `Op.Clamp`、ほかは KOKE7005(誤りの文が投げない SDK の `SimulationMath.Clamp` を名指す。KOKE7018 の hypot と同じ形)。`SimulationMath.Clamp` を足すなら doc comment に `IrMath.Clamp` の順を書き、`TranslatorOrderAndAliasTests` の行はそれに替える | なし | ES |
| CX3-3 | major | minor(下げた) | 確か | `SimulationInput.Config` の受け手を評価しないので、受け手の式の副作用が消え、その体の断るべき形(throw、再帰、static の書き込み)も検べない | `Translate/EntryRun.Calls.cs:26`(`BuiltIn` は受け手の扱いより前)、`:211-217` | `Config` の分かれは `inv.Arguments[0]` の定数だけを見て `inv.Instance` に触れない。`Touch(ref s, in i).Config("…")` は C# では `s.X = 42` を走らせるが、訳した後は消える。`Touch` の体は `Inline` を通らないので白の表を通らない。`default(SimulationInput).Config(…)` は C# では投げる(`SimulationInput.cs:38-41`)が、訳すとふつうの config の入力 | 試験が先: 断りの見本 `Refusals/ConfigReceiver.cs`(受け手が `Touch(ref s, in i)`、`default(SimulationInput)`、局所の写し `j`)が KOKE7099 か KOKE7007 になる(今は受ける)、と正しい見本(入口の `in` 引数から直接)が今の値のまま通る。直し: `Config` の受け手は入口の `SimulationInput` の引数(`IParameterReferenceOperation` で今の入口の frame の input、inline した先ではその引数の place が input の store を指すとき)だけを受け、ほかは断る | なし | ES |
| CX3-4 | major | minor(下げた) | 確か | `[StructLayout(LayoutKind.Explicit)]` の重なった field を別々の lane にするので、`p.A = 1; p.B = 2; s.X = p.A;` が C# の 2 でなく 1 になる | `Translate/Layouts.cs:105-112` | 自前の struct は `IFieldSymbol` を順に並べるだけで、`StructLayout` と `FieldOffset` を見ない(訳し手に `StructLayout` の語はない)。unsafe なしで参照の別名を持ち込める | 試験が先: `Refusals/ExplicitLayout.cs` を状態、局所、inline の引数の 3 か所で KOKE7013(今は受ける)。直し: `Make` で自前の struct の `INamedTypeSymbol.GetAttributes()` に `System.Runtime.InteropServices.StructLayoutAttribute` があり `LayoutKind.Explicit` なら、または field に `FieldOffsetAttribute` があれば KOKE7013(Roslyn の source の記号は擬似属性も `GetAttributes` に持つ。念のため `TypeLayout` の `Kind` も見る)。`Sequential` と `Auto` は今のまま | なし | ES |
| CX3-5 | major | minor(下げた) | 確か | 組み込みを型の表示名で見分けるので、ポリシーが自前の `namespace System { static class Math { … } }` を書くと、C# が選ぶ自前の `Sqrt`(CS0436 の警告)を訳し手は組み込みの sqrt にし、その体も検べない。SDK の型と演算子と property も同じ | `Translate/EntryRun.Calls.cs:149`(`key` は `ContainingType.ToDisplayString()`)、`:26-27`(`BuiltIn` は `InSource` の前)、`:99`、`:120`、`Translate/Layouts.cs:85-103` | 自前の型と参照の型がぶつかると C# は自前を選んで CS0436(警告)を出し、`PolicyCompiler.IsError` は Error だけを落とすのでコンパイルは通る。`BuiltIn` の `key` は "System.Math.Sqrt" で同じなので組み込みになる。`Layouts.Make` も "Koke.Policy.Sdk.Simulations.Vec2" の名前で決まった表を使い、自前の同名の struct の本当の field を見ない | 試験が先: `Refusals/ShadowedMath.cs`(source の `System.Math.Sqrt`)と `ShadowedVec2.cs` が KOKE7010 か今の inline の規則(自前の型として訳し、値が C# と同じ)になる(今は組み込みとして受ける)。直し: `SimulationTranslation` が一度だけ参照のアセンブリの記号を解く(`compilation.References` から `System.Runtime`/`System.Private.CoreLib` と `Koke.Policy.Sdk` のアセンブリの `GetTypeByMetadataName` で `Math`、`Double`、`MidpointRounding`、SDK の 4 つの型。source の型を拾わないように `IAssemblySymbol` を名指して引く)、`BuiltIn`、`Operator`、`Property`、`Layouts.Make`、`StateOf` は `SymbolEqualityComparer.Default.Equals(m.ContainingType, known.Math)` で比べる。source の同名の型は `InSource` の道(inline か断り)へ | なし | ES |
| CX3-6 | major | minor(下げた) | 確か | inline する呼び先の型の static constructor(型の初期化)を見ないので、C# では型の初期化で投げる呼びを、ただの値として受ける | `Translate/EntryRun.Calls.cs:228-266`(`Inline` は `ExecBody` だけ)、`Translate/SimulationTranslation.cs:90-115`(`BodyOf`) | `Inline` も `BodyOf` も `ContainingType.StaticConstructors` を見ない。明示の `static Hidden() { throw … }` は C# で `TypeInitializationException`。field の初期化子だけの型は beforefieldinit なので、static のメソッドの呼びで初期化が走るとは限らず(static の field を読む形は KOKE7007 で断る)、違いが確かに出るのは明示の static constructor | 試験が先: `Refusals/StaticConstructor.cs`(明示の static constructor を持つ型の static メソッドと、struct のインスタンスのメソッド、それに static constructor を持つ simulation の型そのもの)が KOKE7007(今は受ける)。直し: `Inline` の頭(と `Prepare` で入口の型と基の型)で、`InSource` の型の `StaticConstructors` のうち `IsImplicitlyDeclared == false` のものがあれば KOKE7007「type initialization is not translatable」。暗黙の(field の初期化子だけの)ものは beforefieldinit なので受けるかを試験の注に書く | なし | ES |
| CX3-7 | major | minor(下げた) | 確か | 入口の選びが「同じ名前、引数 2 つ、`IsOverride`」だけなので、`new virtual` で隠した `Step` の override や、引数 2 つの別の overload の override を入口にする | `Translate/SimulationTranslation.cs:201-209`(`OverrideOf`)、`Sdk/Simulations/WindowSimulation.cs:60-74`(SDK の `Run` は基の slot を呼ぶ) | `Shadow : WindowSimulation<S>` が `protected new virtual void Step(ref S, in SimulationInput)`、`Actual : Shadow` がそれを override すると、`OverrideOf(Actual, "Step")` は `Actual.Step` を返すが、SDK の `Run` の `Step` は基の空の体(C# では何もしない)。基のユーザーの型に `protected virtual void Step(ref S s, double k)` があり両方を override すると、`FirstOrDefault` は書いた順で選ぶ | 試験が先: `TranslatorSemanticsTests` に、隠した入口と別の overload の 2 つ(訳した結果が `WindowSimulation.Run` の C# の参照と bit で同じ)を足す(今は違う)。直し: SDK の入口の記号(`WindowSimulation<TState>` の `OriginalDefinition` の `GetMembers(name)` の 1 つ)を引き、候補の `OverriddenMethod` を根までたどって `OriginalDefinition` が `SymbolEqualityComparer` で同じものだけを選ぶ | なし | ES |
| CX3-8 | major | minor(下げた) | 確か | キャッシュの last-good が走る間の温めのコンパイル(同じ last-good のソース)の途中でホストが落ちると、試しの印がなく、次の起動が走っていた last-good を数え、3 回で last-good を脇に置く | `Host/GenerationFeed.cs:33-41`(`_warm` は今のソース = last-good)、`:68`、`:139-151`(`trusted` なら `BeginCompile` しない)、`Compiler/CompiledGenerations.cs:46-47`(何もコンパイルしていなければ温めは 1 回コンパイル)、`Tests/MarkerTests.cs:662-674`(`TheLastGoodCompilesWithoutATrial` は数え 1 を求める) | 道は本当にある。ただし ADR-023 の追記「M7 の 3 回目」の 2 の最後の文(last-good のソースは「今までどおり試さずにコンパイルする」)と試験が決めた振る舞いで、同じ追記の「last-good はコンパイルの落ちでは脇に置かれない」は試しの印のある(last-good でない)コンパイルの話。J-5860 は組み込みが走る間の写しからのコンパイル(何も数えない)だけを見ていて、last-good が走る間の温めは開いた点にない。届くのは同じコンパイラの版で一度は通ったソースのコンパイルが落ちるとき(ホストのヒープの上限に近い山、runtime の致命の失敗)だけなので minor | 試験が先: `FeedTests` に、キャッシュの last-good を申し出て走らせ、温めのコンパイルで死ぬホストを同じ状態のディレクトリで 3 回始め、last-good と写しが残ることを見る(今は 3 回目で脇に置かれる: 赤)。直し(Host の持ち主の判断、出どころ A): 温めとコンパイルを全部 `BeginCompile`/`EndCompile` で囲み、`MarkerRules.Started` で `compiling == LastGood` なら何も数えない(J-5860 と同じ形。落ち続けるなら監督の 20 秒に 5 回が止める)。`TheLastGoodCompilesWithoutATrial` の数え 1 は 0 に改め、ADR-023 の追記の 2 と表の行を直す | なし(ADR-023 の追記は出どころ A) | ES |
| CX3-9 | major | minor(下げた) | 確か(一部) | GC の上限の L2 が「写しが継ぐ」を見ていない。上限を外した変異が落ちる保証も弱い | `KC/app/services/tests/csharp.rs:291-337`(`a_source_past_the_hosts_heap_bound_stops_the_host_alone`、#[ignore]、check-cs.sh が回す)、m7-plan 6 章 S2 の行と 4.3 の 3(「ホストだけが止まり写しが継ぐ」) | 確か: 試験の前に last-good の宣言がない(最初のソースがそのまま悪い見本)ので、次のホストは組み込みで答え、`policy_answering()` は組み込みの答えも通る。計画の「写しが継ぐ」は確かめていない。推論で確かでない: 変異の生き残り。上限を外すと 96 × 16 MiB = 1.5 GiB まで育ち、`peak_kib < 1 GiB` で落ちるはず(見張りか working set の上限が 1 GiB より前にホストを止めるかはこの読みでは決まらない)。OOM を握りつぶすので「上限に当たった」ことは出力で言えない。試験だけの穴なので minor | 試験が先: 先に正しいソース(`Mod+1` の bind)を last-good にし(10 秒の試用と答え 1 つ)、それから悪いソースを保存して、ホストが替わった後も `Mod+1` の bind の宣言で答える(組み込みでない)ことを見る。悪い見本は `catch (OutOfMemoryException) { Console.Error.WriteLine("heap-limit-hit"); throw; }` にして 2 秒の眠りを外し、ホストの stderr かログに印があることを求める。上限の値を外した起こし手で同じ試験が赤になることを一度記録する(`target/m7/cp1/red/<key>/`) | なし | ES |
| CX3-10 | minor | minor | 確か | 生成の hint name とクラス名は型の表示名の英数字以外を `_` にするだけなので、`A.B` と `A_B` の 2 つの simulation がぶつかり、2 つ目の `AddSource` が投げて正しいポリシー全体が CS8785 で落ちる | `Translate/SimulationTranslation.cs:121`(`HintName`)、`:159`(`KokeSimulation_` の名前)、`Translate/SimulationGenerator.cs:32`(`AddSource`) | 名前空間 `A` の `B` と大域の `A_B` はどちらも `A_B.KokeSimulation.g.cs` と `KokeGenerated.KokeSimulation_A_B`。同じ hint name の `AddSource` は `ArgumentException` で、`PolicyCompiler` は生成器の例外を CS8785 の誤りにして落とす。hint name を分けてもクラス名が CS0101 でぶつかる | 試験が先: `TranslatorCompileTests` に `A.B`/`A_B` と `A.B_C`/`A_B.C` の組が通り、両方が登録される試験(今は CS8785)。直し: 完全修飾名(`SymbolDisplayFormat.FullyQualifiedFormat`)の決まった hash(SHA-256 の先頭 16 桁。netstandard2.0 にある)を hint name とクラス名の両方の接尾に使い、読みやすさのために今の名前を前に残す(`A_B_<hash>.KokeSimulation.g.cs`) | なし | ES |

#### 確かめた上で指摘にしなかった点(Codex の結び)

- 訳し手の MVID は溜めの鍵に入り、生成器の例外は `generatorFailed` でコンパイルを落とす(`PolicyCompiler.cs:149-157`)。
- 試用とコンパイルが重なるときの同時の隔離は J-5845/J-5858 の受けた選び(開いた点)で、Codex も数えていない。
- `[5.0.0]` の固定、`packages.lock.json`、空の feed の offline の restore、hypot の共有の手順とデータ、凍った `tier3.binpb` の変更なしは Codex が確かめたと書いており、この仕分けでは読み直していない。

## 4. 指摘ごとの直しと記録

どの直しも試験を先に作り、赤を見てから直した(赤は `target/m7/cp1/red/<鍵>/`)。

| ID | 仕分け | 直し、記録 | 試験(赤) | 判断 |
|---|---|---|---|---|
| CX1-1 | 重複(J-5816)、major | 直した(FX16): 最初でない単位は、見積もり(種類ごとにこの機械で学ぶ控えめな率 × 単位の大きさ。主のループのレイアウトは `koke_ui::Presence::cost`)と後の公開の見積もりが UI の時計の残りに収まるときだけ始める(`UiClock::fits`、`ui_clock::rates::UnitRates`)。待った単位は次のループの最初 | L0 `ui_clock::tests`、L2 `windows::tests::fit::*`、`drive::tests::ui_clock_budget::eight_windows_of_the_loop_tree_each_land_within_a_bounded_number_of_loops`(`red/FX16/fit/`) | J-5889–J-5893、J-5898、J-5972 |
| CX1-2 | 確か、major | 直した(FXC1): lane ごとに worker へ送った求め(`WorkerLane::sent`)を持ち、その結果が戻るまで同じ木と宣言の求め直しを送らない(`UiWindows::hold_for_worker`)。戻ったら入れ、そのときの入力で求める。新しい configure、木、宣言、map、unmap は前のまま置き換えか cancel。待つ窓の毎ループの計画のために前の数えを窓ごとに 2 つ持つ(`windows::precount::KeptPresences`)。道具 7 と 8 は入れ、レイアウト、公開を数え、最後の大きさに落ち着かない回を成り立たないとして落とす | L2 `windows::tests::invariants`(公開 0 で赤)、`ui_clock_budget::a_worker_tree_resized_every_loop_installs_and_publishes_its_results`(入れ 0、公開 0 で赤)、`precount` の L0(`red/FXC1/`) | J-5907–J-5911、J-5915、J-5916 |
| CX1-3 | 取り下げ | なし(Bare の窓の枠は前から非常の insets) | — | J-5886 |
| CX1-4 | 確か、major | 直した(FXC1): `koke_ui::Place::of_tree`: ノードが 256 を越える木は present の数によらず worker で組む(`Presence::place` は組む場所)。レイアウトの線(present 256、費用 768。J-4253)は変えない | koke-ui の L0(Frame に置いて赤)、KC の L2(ループで 1 回選んで赤)(`red/FXC1/few-present-*`) | J-5912、J-5913、J-5928 |
| CX1-5 | 重複(J-5721/J-5801)、minor | 直した(FX16、確かめ手): 宣言(`places` の slot と差分)、lane の提案、保ち、kokeWM の木、`declarations` の前の写し、窓の画像の pin の木を `revision::HeldTree` で持ち、主のスレッドの最後の落としは revision と同じ溜め(`DeferredDrops`)から layout worker で落とす。変換した宣言は `revision::drop_off_loop` | L2 `windows::tests::held_drops::*`、`drive::tests::loop_audit::a_tree_the_pins_held_past_its_proposal_ends_off_the_main_thread`(`red/FX16/held-drops/`、`red/C16-order/{pins,converted}/`) | J-5900、J-5930、J-5932、J-5973 |
| CX1-6 | 取り下げ | なし(worker は仕事の前ごとに山を全部取る) | — | J-5887 |
| CX1-7 | 確か、major | 直した(FXC1): 道具 8 にループの組む最も大きな木(256 ノード、文字の葉)を足し、どの build でも回る試験が audit の `Layout On::Loop` > 0 を求める。組ごとに全部、冷えた、測り終えたループを分けて出す | `real_measure_budget::the_real_measure_configurations_lay_a_tree_out_on_the_main_loop`(`red/FXC1/loop-tree-real/`) | J-5914 |
| CX1-8 | 重複(J-5820 の (i))、minor | `discard` の分を直した(FX16): koke-ui の `LayoutWorker::discard` は死んだ worker の持ち物を `Leftovers` で返し、app は代わりの worker へ渡す。`unlock` の競りは開いたまま | koke-ui `tests/jobs.rs`(`red/FX16/discard/`) | J-5902、J-5933 |
| CX2-1 | 確か、major | 直した(FXE): koke-ir に一般の `EntrySpec::watch_slots(range)`。継ぎ目は始めの入口を動かす値の場所だけ見張る(グリッドの `driven-places`)。切り分けとゴールデンのプログラムは変えない。E2 の `Interface` の決まりは m7-stage4-freeze 1.2 の J-5650 の注 | `KI/tests/effects_sdk.rs` の `untaken`、`untaken-swapped`(`NonFinite` で赤)、C# の `EffectGridTests`/`EffectRecordTests` | J-5939、J-5945–J-5947、J-5963 |
| CX2-2 | 確か、minor(下げた) | 直した(FXE): `transition::check` は effect が Unspecified で `user_effect` もないときだけ `None`。`user_effect` があれば長さを clamp し曲線と params(自分の効果の決まり)を検べる。規則の道の断った spec は素の指定のない spec に。確かめ手が段の門を足した(`user_effect` つきの zone の遷移の `DeclareSnapZones` は版 4) | koke-policy の L0(4 つで赤)、`check::tests::a_snap_zone_naming_a_declared_effect_is_version_4_s`、`TierGateTests.AVersion3SessionSendsSnapZonesWithoutTheirUserEffect`(`red/ES-es/`) | J-5938、J-5940、J-5948–J-5950、J-5964 |
| CX2-3 | 確か、minor | 道具を直した(FXE): `cost_weights` の自分の検べ(`--check`)と `Shape::OffChain`。数の測り直しは静かな時の測りの係(hypot の重みの測り直しと一緒に) | `cost_weights --check`(sqrt -1 の引数で赤) | J-5951 |
| CX3-1 | 確か、major | 直した(FXE): `Layouts` は lane のない部分木を歩かず、0 lane の inline array は繰り返さずに作り、`Budget.TypeVisits` = 65,536(越えれば KOKE7014)と取り消しで縛る | `TranslatorHostileTests` の `EmptyDag`、`EmptyInlineArray`(2G/60s の子。直す前は 60 秒の殺し) | J-5952、J-5967 |
| CX3-2 | 確か、minor(下げた) | 直した(FXE、確かめ手): `Math.Clamp` は定数で順の上下限だけ(両方が ±0 に流れれば C# の定数の値で見る)、ほかは KOKE7005 と新しい SDK の `SimulationMath.Clamp` | `Refusals/ClampBounds.cs` と流れた上下限の 3 つ(`red/FXE/cs-red.log`、`red/ES-es/`) | J-5953、J-5965 |
| CX3-3 | 確か、minor(下げた) | 直した(FXE): `Config` は入口の入力の store の offset 0 の受け手だけ、ほかは KOKE7099 | `Refusals/ConfigReceiver.cs` | J-5954 |
| CX3-4 | 確か、minor(下げた) | 直した(FXE): 明示の配置の struct か `FieldOffset` の field は KOKE7013 | `Refusals/ExplicitLayout.cs` | J-5955 |
| CX3-5 | 確か、minor(下げた) | 直した(FXE): `KnownTypes` が組み込みと SDK の型を参照のアセンブリの記号で解き、ソースの同名の型は自前の型 | `Refusals/ShadowedMath.cs` と値の一致の試験 | J-5956 |
| CX3-6 | 確か、minor(下げた) | 直した(FXE): 明示の static constructor を持つソースの型への呼びと、それを持つ simulation は KOKE7007 | `Refusals/StaticConstructor.cs` | J-5957 |
| CX3-7 | 確か、minor(下げた) | 直した(FXE): 入口は SDK の virtual の slot に `OverriddenMethod` の鎖が届く override だけ | `TranslatorSemanticsTests` の隠した入口と多重定義 | J-5958 |
| CX3-8 | 確か、minor(下げた) | 直した(FXE。Host の持ち主の判断): どのコンパイルにも印を付け、compiling が last-good なら起動は何も数えない。確かめ手: これは last-good 自身の呼びが温めの間に落とすときも数えない(開いたまま、勧め 2 つ) | `FeedTests.DeathsInTheLastGoodsWarmUpDoNotPutItAside`、`TheLastGoodsCompileCountsNoDeath` | J-5943、J-5960、J-5966 |
| CX3-9 | 確か(一部)、minor(下げた) | 直した(FXE): ヒープの上限の L2 は良いソースを先に last-good にし、育つソースの後に `running <last-good>` と印のファイル(上限に当たった)を求める | `a_source_past_the_hosts_heap_bound_stops_the_host_alone`(上限を 8 GiB にした変異で赤: `red/FXE/cx3-9-unbounded-launcher.log`) | J-5962 |
| CX3-10 | 確か、minor | 直した(FXE): 生成する hint の名とクラスの名に完全な名の SHA-256 の 16 桁 | `TranslatorCompileTests` の A.B/A_B、A.B_C/A_B.C | J-5959 |

## 5. 関門の赤の直し(Codex の外。指揮の判断)

- **J-5816 の (a)**(J-5972): 4 章の CX1-1 の行。J-5593 の仕事ごとの割り当て(入れ 300 µs、レイアウト 500 µs)は始めの条件として残る。何も変えない組み直しは単位でない(J-5898)。
- **J-5878**(J-5974): 道具 7 が最長のループの番号と部品(`ui_clock::Parts`)、最初のループ、見積もりで待った単位、温めの段を出す。部品から原因は worker の結果の見積もった run の受け渡し(結果 1 つが約 1,900 の run を持ち、主のスレッドが毎ループ重複を除いて渡す。負荷 9 で 175–195 µs)と分かり、結果 1 つとループ 1 つでそれぞれ 256 までに縛った(`layouts::job::MAX_ESTIMATED_RUNS`。J-5896、J-5897)。
- **J-5721 / J-5801**(J-5973): 4 章の CX1-5 の行。koke-policy の `UiDeclarations` の契約の宣言の落としは主のまま(ES の鎖の持ち物。J-5901)。
- **J-5820 の (i)**: 4 章の CX1-8 の行。
- **J-5859**(J-5977): 監視の始めに今のソースと last-good のほかの crashes の行を刈る(J-5961。落とすものは J-5968)。

## 6. 確かめ手が見つけたもの

| 確かめ手 | 直したもの(試験が先) | 記録して開いたもの |
|---|---|---|
| C16-budget(UI の時計、始めの規則、測り) | 道具 7 の温めの段が窓の map と最初の組みを止まった試験の CPU で回し、プロセスの最初のループを読んでいなかった(J-5920)。最長の例外のループの中身を出す(J-5921) | Crowded ×8 の公開の 1 単位の約 4–5 ms の例外(4095 ノードの retarget。J-5922)、landed within は道具の 3 つの幅の見かけで遅れは約 8 ループ(J-5923)、率が木の形を見分けない(J-5924)、2 つの lane を組む 1 単位(J-5925)、道具 8 のループの木が線の際(負荷の下で 509 µs。J-5927)、CX1-4 の M6 との見えの違い(J-5928) |
| C16-order(落としの道、主と worker の順) | 窓の画像の pin(`drive::WindowPins`)の木の主の落とし(J-5930)、変換した宣言の off-loop の落としの試験(J-5932) | pin が放した木を次の公開まで持つ(J-5931)、koke-ui の `unlock` の競り(J-5933)、worker の最初の起きの前の落とし(J-5934) |
| ES-es(意味、段の門、ホストの印) | `Math.Clamp` の流れた上下限(J-5965)、snap zone の遷移の `user_effect` の段の門(J-5964) | CX3-8 の決まりが last-good 自身の落ちを隠す(J-5966)、0 lane の悪い状態を受けること(J-5967)、刈りが落とすもの(J-5968) |

退けた場面(どれも証拠で): 待った単位の飢え、率の上がりっぱなし、数えの二重、時計の外の費用、J-5878 の仕事の主への戻り、CX1-2 の待ちの永久の保ち、`HeldTree` の二重の落とし、worker の止まりと起こし直しをまたぐ持ち物と token、`KeptPresences` の ABA と保ち、unmap と新しい map(C16)。切った値の watch、版 2/3 の命令の新しい断り、OffChain の型の死んだコード、0 lane の inline array の別の歩き、`Config` の受け手、struct の constructor、影の型と入口、刈りの壊れ、bit の一致(ES)。

## 7. ユーザーの決め

- どの直しもユーザーの決め(出どころ U: C# が宣言し Rust が評価、毎フレームの往復なし、ループのない中間形、組み込みは C# の既定のパッケージ、最後に良かった写しと Rust の非常の道、デコレーションだけ、SwiftUI 風のばね、FLIP、4096 ノードと worker への 256 ノード / 費用 768 の境、C16 → 効果 → 物理 → 概観 → シェーダの順)を変えない。凍った段 3 の面(`tier3.binpb`)、vendored Smithay、ダウンロードには触れていない。12 の 10、11(概観)は開いたまま。
- **見せる点**(J-5928): CX1-4 の直し(`Place::of_tree`)で、ノードが 257–4096 で現れるノードが 256 以下の木は、M6 では主のループで組まれ、今は worker で組まれる(最初の表示は worker の仕事を 1 つ待ち、worker が動かないときは非常の枠)。既定のデコレーション(十数ノード)は変わらない。J-4253 の線(レイアウトを主のループで組む present 256、費用 768)は変えていないが、J-4253 の「変えるとき」(安全網が普通の宣言を worker に回しすぎるとき)に当たりうる。
- ループの木の 1 窓の線の際(J-5904、J-5927)の道のうち、J-4253 の境を下げるのはユーザーのもので、触れていない。

## 8. 門

統合の手が主のチェックアウトで、包み(`flock build.lock`、`capped.sh --mem 16G`、`env --default-signal=INT,QUIT,HUP`、sccache と表示とバスを外す)の下で、毎回ユーザーのセッションの待ちの後に回した。数は judgment-log 99.10 の J-5981 と m7-plan の頭の記録の門の項。作業者と確かめ手の門は judgment-log の各節と報告(`target/m7/cp1/`)。

### 8.1 静かな時の C16 の関門(測りの係)

統合の後に測りの係が、統合した木 997ae13f の release の binary で C16 の関門(5 つの名の測り、道具 6–8、記録の 9 と 10)を J-5277 の静かな時の決まりで 5 回ずつ回し、5 つの名の測りは M6 の終わりの木 c9698c24 の同じ測りと同じ回で続けて回した(A/B)。J-5612 の重みも静かな時に 1 回回した。判断は judgment-log 99.11 の J-5982–J-5992、記録は `docs/research/evidence/m7-c16/release-measurements-2026-11-08-cp1.txt`。

- **関門は赤**(J-5985): 道具 8(本物の測り)のループの組む 256 ノードの木の 1 窓が静かな 4 回のうち 3 回(最長 503.9–589.4 µs)、8 窓が 2 回、Cased の 8 窓が 1 回、道具 7 のループの木の 1 窓が 1 回(521.5 µs)で 500 µs を越えた。どれも断れない最初の単位(256 ノードの木の 1 つのレイアウト)と待てない公開だけのループの形(J-5904、J-5986)。
- **直した赤は静かな時に内**: J-5816(道具 7 のループの木の 8 窓、5 回とも内)と J-5878(Bare の 1 窓、5 回とも内)。5 つの名の測りと公開も 5 回とも内。
- **A/B**(J-5988): 大きな木の道は M6 の 4–140 分の 1、256 ノードのレイアウトは M6 と同じ。M6 は自分の試験の線を 185 の行のうち 47 で越え、M7 は 0。
- **重み**(J-5989): hypot 12 と sqrt 3 はそのまま、i32 の rem は規則では 6(勧め)。
- 付録 C の C-16 の行は閉じない。3 つの観点の監査と締めで J-5904 の読みと道具 8 の読み(J-5987)を決めてから回し直す(J-5991)。

### 8.2 静かな時の C16 の関門の 3 回目(後半の測りの係)

CP-M7-1 の後半(judgment-log 100 章)の最後の直しを入れた木 22cbf7d3 で、測りの係が C16 の関門(5 つの名の測り、道具 6–8、記録の 9 と 10、新しい `loop_bound`)を J-5277 の静かな時の決まりで 5 回ずつ回した(55 の測りが全部静か)。判断は judgment-log 100.6 の J-6043–J-6052、記録は `docs/research/evidence/m7-c16/release-measurements-2026-11-08-cp1b.txt`。

- **関門は緑**(J-6046): 線の 146 の行がどれも 5 回とも内。道具 7 のループの木(上限から作る 134 ノード、費用 383)の最長 ≤ 408.6 µs、道具 8 ≤ 417.6 µs、測ったループの UI の時計の例外 0、`loop_bound` の上限 384 での最長 ≤ 319.6 µs。8.1 の赤(J-5904 の形)は上限 384(J-6033)で消えた(J-6047)。
- 付録 C の C-16 の行を閉じた(M6 の `pre_accept` の `deferred=C-16` も。J-6050)。
- 線の外で監査へ: 最初の組みの公開の例外(Crowded ×8 で 2.15–3.42 ms。J-6004、J-6014)、ばねを始める公開(J-6013。この関門は測らない)、FIT_HEADROOM の受け(J-6035。静かな時に飢えは見えなかった)(J-6051)。

## 9. 3 つの観点の監査

2026-11-08、静かな時の関門の 3 回目の後の b68505b5(code は 22cbf7d3 のまま)を、m7-plan 6 章の CP-M7-1 の行の 3 つの観点で読むだけの監査(このワークフローの監査の役。Codex やほかのモデルは使っていない)。主のチェックアウトは触れず、judgment-log も書いていない。観点 1 だけが `git archive` の写し(`target/m7/cp1b/audit-scratch/lens1/`。自分の CARGO_TARGET_DIR、3 つの `#[ignore]` の捨てる試験)で release の試しを回した(7 段の鎖を道具 7 に入れた 2 回は 1 分の負荷 3.01 で静か。再宣言と画像の鍵の歩きは負荷 4.4–12 で静かでないが、差は揺れよりずっと大きく、同じプロセスに対照を置いた)。観点 2、3 は読むだけ(観点 3 は 2 つの検べを Python で書き直して照らした)。

- **指摘**: 23 件(観点 1 が 7、観点 2 が 7、観点 3 が 9)。重いもの(major)5: L1-1、L1-2、L1-3、T3-1、T3-2。ほかは minor。持ち手は C16 が 13、ES が 4、文書が 6。
- **ユーザーの決め**: どの指摘もユーザーの決め(出どころ U)を変えない。`user_decision` は L1-4 だけで、J-6041 のユーザーの確かめを C-16 の閉じの条件と書くこと(確かめそのものはユーザーの番。10 章)。
- **確かめて欠けのなかったこと**(観点ごとの「checked」の要旨): 3 回目の関門の記録は報告と合い、J-5552 などの読みの下で緑は数から出る。99.11 の赤の形は上限 384 で消えた。worker と主の継ぎ目に正しさの欠けはない(印、2 つの lane、base と epoch の照らし、放しと取り消しの順、restart の残り、用意した retarget は揃い、再生は公開する所で base を照らし直す)。試験の数え(RevisionAudit)、M6 との同じの L2、KIR1 の意味の表、訳し手の断りは強い。
- **判断の ID**: 監査は判断の番号を使っていない(指摘と行き先の表は judgment-log 100.7)。行き先の判断は 100.8(作業者 AFX の J-6053–J-6079)、100.9(確かめ手の J-6080–J-6087)、100.10(統合の J-6088–J-6094)、100.11(締めの J-6095–J-6103)。

### 9.1 観点 1: 主のループの予算

| 指摘 | 重さ | 持ち手 | 要旨 | 行き先 | 判断 |
|---|---|---|---|---|---|
| L1-1 | major | C16 | 4096 ノードの装った木の新しい公開(最初の map と、記録のなかった再宣言: ホットリロード、テーマの変え)が窓ごとに主のループで 0.55–1.2 ms(Crowded ×8 の最初の組みは 1 単位 2.1–3.4 ms)。base のない公開の見積もりが 16 単位で最初の入れが 1 ループに詰まり、画像の pin が新しい木を窓ごとに歩く | 直した: 画像の鍵は木ごとに 1 回(`Tree::image_keys`)、描く道の刈りは索引(`Tree::contains`)、新しい木の公開の見積もりはノードの 4 分の 1、道具 7 は最初の組みと再宣言 4 つ(Styled → Crowded、作り直した Crowded、1 窓と 8 窓)も 500 µs の線で読む。静かな時の最初の組み ≤ 277.3 µs、再宣言 ≤ 141.4 µs。鍵の歩きは主のスレッドの policy の同期に残る | J-6053–J-6055、J-6078、J-6079、J-6084 |
| L1-2 | major | C16 | 窓の 2 つの lane が 1 単位で組まれ、上限の内で最も重い形(7 段の鎖、費用 347)では道具 7 のループが割り当てを越える(2 lane の単位 554–578 µs)。上限の内の木の早い公開の 400–680 µs は原因が分からない | 直した: lane ごとの単位(`windows::by_lane`。configured の lane は収まらなければ次のループへ)、道具 7、8 に上限の 7 段の鎖の組。早い公開は静かな時に出ず、原因は推論(J-6053 で消えた歩き)。**ただし 1 lane の 1 単位が静かな時に 504–555 µs に届く**(10 章、J-6087、J-6096) | J-6058、J-6059、J-6086、J-6087 |
| L1-3 | major | 文書 | C-16 の閉じの注が「越えを満たした」と言うが、関門は動きを宣言しない木だけを測る(ばねを始める公開、新しい木の公開、記録 9 の切り替えは測らない) | 文書: 「関門の組(動きを宣言しない木、定まった後のループ)について閉じた」と残る穴(J-6013、J-5743、J-5901)。J-6013 は E2 の前提。締めで C-16 は保留 | J-6072、J-6074、J-6097 |
| L1-4 | minor | 文書(user) | C-16 の緑は上限 384 だけに拠り、ユーザーは J-4253 の下でまだ確かめていない(J-6041) | 文書(統合): C-16 の注と README に「ユーザーが 384 を退ければ開き直す」。ユーザーに聞く(勧め: 確かめる) | J-6089、J-6101 |
| L1-5 | minor | C16 | 3 回目の関門が 4.11 の A/B を外し、その理由(名の測りの道は変わらない)が誤り(J-5993 が layout の溜めを変えた) | J-6043 の理由を直した。f75479fe との A/B は締めに渡され、締めで次の回の関門に入れた(回っていない) | J-6073、J-6098 |
| L1-6 | minor | 文書 | 名の測りの 2 つ(U5、`deep_nesting`)と記録 10 はもう主のループの仕事を測らない。再宣言の道に残る主の落とし(`UiDeclarations`)は測られていない | 文書: README と `drop_cost.rs` の doc。`UiDeclarations` の落としは E2 の前提 | J-6072、J-6071 |
| L1-7 | minor | C16 | 道具 7 の装った worker の木の 8 窓の行は走りに入れと公開が 1–3 回で、「内」は求めだけのループに拠る | 文書: 「装いの 8 窓が内」の拠り所は `install_budget` と道具 6(J-6006 は開いたまま) | J-6072 |

### 9.2 観点 2: layout の worker と主のループの継ぎ目

| 指摘 | 重さ | 持ち手 | 要旨 | 行き先 | 判断 |
|---|---|---|---|---|---|
| L2-1 | minor | C16 | drive の worker の restart と失った知らせの配線(`worker_restarted`、全部の窓の測り直し)を試す試験がない。消すと lane が死んだ worker の印を持ち続ける | 直した: 試験の継ぎ目(監査が次の仕事で worker を終わらせる、`miss_a_note`)と drive の L2 2 つ。drive の follow の 2 つの写しを `follow_layout_worker` 1 つに | J-6062、J-6084 |
| L2-2 | minor | C16 | 「1 回」の守り(写しの起こし直しは見逃し 1 回に 1 回)の試験が守りの要る場合を作らない | 直した: 古い写しの 2 つ目の結果を起こし直しの後に poll する | J-6063 |
| L2-3 | minor | C16 | worker で用意した公開(`Prepared`)はメモリの予算に入らず(4096 ノードで約 25 MB)、主のスレッドで落ちる | 直した: retarget の数は公開ごとの店に数の分だけ(608 → 160 B 以下)、当てた、置き換えた、別の base の用意は worker で落とす。configured の lane の `Made` の用意の Rebase などの主の落としは E2 の前に | J-6061、J-6083、J-6085、J-6099 |
| L2-4 | minor | C16 | 公開の見積もりが公開しない窓も数え(幻の単位)、後の単位を無駄に待たせる | 直した: ループが公開する窓だけ。確かめ手が、configure が時間切れになるループの configured の入れの数え落とし(直しが入れた穴)も直した | J-6060、J-6081、J-6082 |
| L2-5 | minor | 文書 | 「144 Hz のリサイズで worker の木は 5 フレームの内」の閉じは 1 窓、作り 3 フレームの L2 だけに拠る | 文書: 作り 3 フレーム以下の 1 窓と限り、数窓の重い木は J-6006 で開いたまま | J-6075 |
| L2-6 | minor | ES | J-5966(起動の温めの間の last-good 自身の落ちが数えられない)が、決める点(監査か締め)に来ても決まっていない | 決めずに ES の鎖の E2 の始めへ、勧めつき(走る世代が試しを通ってから温める。ADR-023 の追記)。m7-plan の S の注に写した | J-6070、J-6099 |
| L2-7 | minor | 文書 | 「変えるとき」が CP-M7-1 の締めの継ぎ目の 4 件(J-5931、J-5933、J-5934、J-5901)が開いた点の一覧から落ちている | J-5933 は受ける。J-5934(勧めつき)、J-5931、J-5901 は E2 の前提(m7-plan の E2 の行) | J-6071、J-6099 |

### 9.3 観点 3: 試験の確かさ

| 指摘 | 重さ | 持ち手 | 要旨 | 行き先 | 判断 |
|---|---|---|---|---|---|
| T3-1 | major | C16 | 道具 7、8 は UI の時計の例外で落ちない(例外は数えて出すだけ、例外でないループがなければ分位は 0)。J-5922 の形の後戻りが通る | 直した: 走りの例外は 1 つまで、その単位は 870 µs まで。例外でないループのない走りも越え。確かめ手がコードを書いた読み(組ごとでなく走りの全部で 1 つ)に合わせた | J-6056、J-6080 |
| T3-2 | major | C16 | worker で組んだ木の最初の公開の主の歩き(Appear)を縛る線も数えもない。E2 のばねはこの道に入る | 直した: 見積もりが新しい木の歩きを数え、道具 7 は最初の組みを線で読む。Appear の歩きの用意を worker に移すのは E2 の前提 | J-6054、J-6055、J-6057 |
| T3-3 | minor | C16 | 「ループは worker の木を作らない」の数えが retarget を入れず、retarget の数えも `Prepared::over` の外 | 直した: `over` の中で数え、`App` の drop と道具が retarget も見る | J-6064 |
| T3-4 | minor | C16 | J-4253 の「変えるとき」の見張りが既定のパッケージの宣言を見ない | 直した: 既定のパッケージをどの組でもループで、費用は上限の 8 分の 1 以下 | J-6065 |
| T3-5 | minor | C16 | 条件の検べ手が試験を file の道で探し、`mod` の宣言と feature を見ない。C-16 の接頭の行は 1 つ残れば通る | 直した: `lib.rs` から `mod` を辿り、門の外の feature は無いと読む。接頭の行を名に。複数行の `cfg` は読まない(次の回の C16 の鎖) | J-6066、J-6085、J-6100 |
| T3-6 | minor | ES | 訳し手の歩きの予算(KOKE7014)に届く試験がない | 直した: 予算に届く書いた見本(2 GiB、60 s の子で) | J-6067 |
| T3-7 | minor | ES | 重みの道具の自分の検べ(`cost_weights --check`)がどの門でも回らない | 直した: `scripts/check.sh` で回す | J-6068 |
| T3-8 | minor | ES | 重みの固い pin が op の表の一部だけ | 直した: 全部を値で pin | J-6069 |
| T3-9 | minor | 文書 | 揺れる GPU の試験(J-6042、J-5144)に持ち手も開いた点の行もない | 開いた点: 持ち手はフレームの時計と tty の鎖、CP-M7-R の前(m7-plan の R の行) | J-6076、J-6099 |

### 9.4 直し、確かめ、統合

- **作業者 AFX**(作業木 `target/wt-m7-AFX`、b68505b5 から。judgment-log 100.8 の J-6053–J-6079): 16 件を code か試験で直し(どれも赤を先に見た。`target/m7/cp1b/red/AFX-*`)、5 件(L1-3、L1-6、L1-7、L2-5、T3-9)を文書で、L1-5 の理由を文書で直し、L2-6、L2-7 は決めて渡した。L1-4 は AFX の直しに入っておらず、統合が書いた(J-6089)。
- **確かめ手**(judgment-log 100.9 の J-6080–J-6087): 直しを外す変異 12 のうち 10 が AFX の試験で落ち、生き残った 2 つ(configured の入れの公開を数えないこと、置き換えた用意を worker で落とすこと)に試験を足した。L2-4 の直しが入れた数え落とし(configure が時間切れになるループの configured の入れ)を直し(J-6081)、道具の例外の数えを書いた読み(走りの全部で 1 つ)に合わせた(J-6080)。直さない小さな点は J-6085。
- **統合**(judgment-log 100.10 の J-6088–J-6094): 1 つの署名なしのコミット 705150ec。門は全部 1 回目で通った(`scripts/check.sh` 6,722 passed、`scripts/check-cs.sh` xunit 1,294/1,294、GPU の full 5,532/5,532 と `kokewm` の 794/794、soak 608.2 秒)。

### 9.5 監査の直しの後の道具 7、8(静かな時)

監査の直しは UI の時計の単位(lane ごと)、公開の見積もり、道具の読みを変えたので、道具 7、8 を J-5277 の静かな時の決まりで測り直した(記録は git の外の `target/m7/cp1b/AFX-logs/quiet/` と `target/m7/cp1b/AFX-verify-logs/quiet/`)。

| binary | 回 | 1 分の負荷 | 結果 | 主な数(µs) |
|---|---|---|---|---|
| AFX の最後(確かめの直しの前。f1–f3) | 道具 7、8 を 3 回ずつ | 3.13–3.47 | 6 回とも内、例外 0 | ループの木 1 窓 最長 ≤ 383.2(道具 7)、8 窓 ≤ 438.7、7 段の鎖 ≤ 413.9、最初の組み ≤ 277.3、再宣言 ≤ 141.4。道具 8 ≤ 384.6 |
| 確かめの後(B。今の木の code。w1–w3、ab1–ab3) | 道具 7、8 を 6 回ずつ | 3.1–3.6 | **12 回のうち 6 回が越え** | 7 段の鎖のレイアウトの 1 単位 504–555 の例外(w1 道具 8 の 8 窓で 6 つ、p99 529、最長 568)、例外でないループの最長 503–524、Styled 1 窓の最初の組みの単位の外の 2.07 ms(1 回) |
| AFX の最後(A。B と交互に ab1–ab3) | 道具 7、8 を 3 回ずつ | 3.1–3.6 | 6 回とも内 | 7 段の鎖の 1 窓に 504 前後の例外が 2 回、最長 490 まで |

中央値は A と B で同じ(ループの木 192–205、鎖 245–274 µs)で、B の見積もりの変わり(J-6081)は単位を伸ばしえない。越えは同じ形の 1 つのレイアウトの揺れと読めるが、上限 384 の 5 分の 4 の余り(J-5994)が静かな時の決まりの負荷の上限で成り立たないことを示す(J-6086、J-6087)。

## 10. CP-M7-1 の締め(2026-11-09。judgment-log 100.11 の J-6095–J-6103)

### 10.1 決め: 閉じない

| 締めの条件 | 結果 | 拠り所 |
|---|---|---|
| 静かな時の関門が緑 | 満たす | 22cbf7d3 の 5 回、55 の測りが全部静か、146 の行がどれも内(8.2、J-6046) |
| 監査の指摘はどれも直したか、理由と行き先の計画の行がある | 満たす | 23 件の行き先(9.1–9.3、judgment-log 100.7)。頭の記録にしかなかった行き先は m7-plan 6 章の E2、S、R の行に写した(J-6099)。f75479fe との A/B(L1-5)は次の回の関門(J-6098) |
| 監査の直しが主のループのコードを変えたなら、測り直した道具 7、8 が緑のまま | **満たさない** | 今の木の code で 12 回のうち 6 回が越え(9.5、J-6086)。AFX の 6 回の緑は確かめの直しの前の binary で、交互の回でも揺れの例外を出した |
| E2 を止めるユーザーの決めの要る指摘がない | 満たす | L1-4 は確かめを条件と書くことだけで、E2 を止めない(10.4) |

**CP-M7-1 は閉じない**(J-6095)。m6-plan 付録 C の C-16 の行は**保留**にした: 22cbf7d3 の木で閉じた記録は残し、今の木では閉じたと読まない(M6 の `pre_accept` の `deferred=C-16` も同じ。J-6097)。

### 10.2 J-6087 の道

静かな時の決まり(J-5277。負荷 3.5 未満)は変えない(結果に合わせて測りの場を狭めると、利用者の負荷で余りのないことを隠しうる。22cbf7d3 の緑は同じ決まりで出た)。先に原因を見る: 同じ形(上限の 7 段の鎖、費用 347)が `loop_bound` では最長 ≤ 319.6 µs、道具 7、8 の中では 1 単位 504–555 µs になる差を、越えた単位の部品(selection、layout、scene、当たりの表、公開)、同じループの worker の仕事、窓の数、同じ走りの前の組で分けて出す。Styled 1 窓の最初の組みの単位の外の 2.07 ms も同じ回で部品を出す。差が製品の費用なら、道具と同じ条件の掃きで、最も重い形の 1 単位の最長が 400 µs に収まる上限を取り直す(見当 320–352。同梱と見本の装いと非常の枠は費用 17–29 でループに残り、J-4253 の「変えるとき」に当たらない)。差が測りの場のものと部品で示せたら、読みを変えるときは判断として記録する(線は動かさない)(J-6096)。

### 10.3 次の回: CP-M7-1 の 3 つ目の部分(J-6100)

1. J-6096 の部品の測りと、要れば上限の取り直し(試験を先に。`loop_bound` の線と既定のパッケージの見張り J-6065 は残す)。
2. 条件の検べ手の複数行の `cfg`(J-6085。小)。
3. 静かな時の関門: 5 つの名の測り、道具 6–8、`loop_bound`、記録 9、10 を J-5277 の決まりで 5 回と、f75479fe との `deep_nesting`、U5、`largest_tree_budget` の A/B(J-6098)。
4. 緑なら C-16 を閉じ直して CP-M7-1 を閉じる。3 つの観点の監査はやり直さず、1 と 2 の直しに確かめ手を付ける。

その後に E2(CPU の見張りの値を先に決める。前提は m7-plan の E2 の行: J-6013 のばねを始める公開、J-6004 の Appear の歩き、J-5934、J-5931、J-5901、J-6085 の (1))→ S3。J-5966 は ES の鎖が E2 の始めに決める(J-6070)。12 の 10、11 は波 O の前に聞く。

### 10.4 ユーザーに聞くこと(どれも待たず、E2 を止めない。J-6101)

1. **J-6041(J-4253 の下の確かめ)**: 上限 384 で費用 385–768 の木(M6 ではループで組んだ)は worker で組まれ、hover、リサイズ、最初の map が作り 1 回分遅れて見える(144 Hz のリサイズで作り 3 フレームの 1 窓なら 5 フレームまで、窓が worker を分けると伸びる)。次の回で上限を下げれば、幅は「新しい上限より上、768 まで」に広がる。同梱と見本の装い(費用 15–29)は変わらない。**勧め: 確かめる**(上限は 500 µs の割り当てから取り直す出どころ A の値とし、同梱と見本の装いがループに残ることを条件に)。退ければ C-16 は開いたままで、道は J-5904 の (b)(関門を単位ごとに読む)か割り当て(4.11)の見直し。
2. **J-5187 の (b)**(C-16 の選び直しを 1 フレームの線で受けるか。C16 の関門の後に見直す約束): **勧め: 選ばない**(M7 の C16 は大きな木を worker に移し、主のループの線は 500 µs の割り当て)。
3. **12 の 10、11**(概観の snap と wheel): 波 O の前に聞く。**勧め: (a)、(a)**(変わらない)。
4. **手順**: CLAUDE.md の「コミットの前のコードの見直し」は、このワークフローがほかのモデルを禁じるので監査の直し(705150ec)に回っていない。**勧め: CP-M7-R の Codex の見直しか `main` へのマージの前に回す**。
5. M6 の受け入れ(凍結の木 `target/session-m6`)は変わらずユーザーの番。

ユーザーの決め(出どころ U)、凍った段 3 の面(`tier3.binpb`)、vendored Smithay、ダウンロードには、CP-M7-1 のどの直しも触れていない。

### 10.5 CP-M7-1 の要約

- **前半**(99 章): Codex の 3 つの束で 21 件、確か 16 件を全部直した。関門の赤も直した(後の単位は見積もりが残りに収まるときだけ始める J-5816 の (a)、worker の結果の run の受け渡し J-5878、大きな木の最後の落としを worker へ J-5721)。静かな時の関門の 2 回目は赤(ループで組む 256 ノードの木の 1 窓。J-5904)。M6 との A/B で大きな木の道は 4–140 分の 1。
- **後半**(100.1–100.6): ループで組む木の費用の上限を 768 から 384 に(J-4253 の仕組みのまま。J-5994)、worker の木の公開の retarget と FLIP の用意を worker へ(J-5998)、公開の見積もりを公開の仕事で、道具 8 を道具 7 と同じ読みに、i32 の rem の重み 6。静かな時の関門の 3 回目は緑で C-16 を閉じた(J-6046、J-6050)。
- **監査**(100.7–100.10): 23 件。新しい木の公開の主の歩き(最初の組みと再宣言が 0.55–3.4 ms → ≤ 277 µs)、2 つの lane の 1 単位、道具が例外で落ちること、用意した公開のメモリと落とし、継ぎ目と条件の検べ手と ES の試験を直した。
- **締め**(100.11): 監査の直しの後の道具 7、8 が静かな時に 12 回のうち 6 回越えたので**閉じない**。C-16 は保留。次の回で原因を部品で見て、要れば上限を取り直し、静かな時の関門をもう一度回す。

## 11. CP-M7-1 を閉じた(2026-11-09。judgment-log 101 章の J-6104–J-6110)

- ユーザーの答え(出どころ U): J-6041 を確かめた(上限 384 のまま。J-6104)。進め方は「まずは実際に使用するのが目標なので、重かったりしたらそれから最適化すればいいです」(J-6105)。12 の 10 と 11 はどちらも (a)(J-6106、J-6107)。
- 3 つ目の部分のワークフロー(`wf_06e1e848-b0b`)は code に触れる前に止めた(J-6108)。
- **決め: 閉じた**(J-6109)。10.1 の 4 つの条件のうち欠けていた「監査の直しの後の道具 7、8 の静かな時の緑」は、ユーザーの受けた既知の点として記録する。上限の 7 段の鎖の 1 単位が道具の中で 504–555 µs(`loop_bound` では ≤ 319.6 µs)になる差の原因(J-6096)と J-5925 の lane ごとの単位は、ユーザーが重さを報告したとき、または CP-M7-R で見る(m7-plan の R の行の注)。
- 付録 C の C-16 の行は閉じた: 拠り所は 22cbf7d3 の静かな関門の緑(J-6046)。際の越えは m6-plan の行の注に書いた。M6 の `pre_accept` の `deferred=C-16` は閉じた。
- 次: E2(CPU の見張りの値を先に決める)→ E3–E5 → S3、S4 → O → G。確かめは鎖ごとに軽くし、静かな時の 5 回の測りは F の関門か重さの報告のときだけ(J-6110)。
