# CP-M7-4 の Codex の見直し、概観の普段使いの監査、直し、締め

- ステータス: 記録(2026-11-14、CP-M7-4 の統合の時点)。ブランチ `m7`。出どころは、仕分けと監査と直しと統合の決めが A。ユーザーの決めを変える直しはない。ユーザーに見せる点は 9 章。締めは 12 章。
- CP-M7-4 の観点(m7-plan 6 章の CP-M7-4 の行。「Codex と軽い監査」): lock、VT、pick、作り直しの順(状態機械と終わりの理由)、parity(数と画素、既定でない設定の値、入力の Rust の決まり)、入口のバインドの鎖(Alt+Tab の返し)、Custom の往復(続けての Custom、保存、窓の消え、再接続)、退避の後にキー、ポインタ、IME が戻り、遅れた古い答えが状態を戻さない(L2。CX3-5)、段階を合わせた主のループの負荷(4.11)。O4 から足した観点(付録 A の「O4 の開いた点」の (2)): J-6964、J-6977、J-6993、J-7005、J-7033、J-7036 (1)、今の Rust のモードを消すか(J-7011、J-7023)。持ち込みの記録だけの点: J-7030。J-6110 の軽い確かめの下で、Codex の束 4 つと、ユーザーが M7 の版へ乗り換えるときの概観の普段使いの監査 1 つにした(指揮の選び (a)、J-7112)。
- 束: CX10(MODEL: 宣言のモデル)、CX11(APP: 開き、描き、配線、写し、kokectl、koke-dbus、e2e)、CX12(CS: 契約と C#)、CX13(PARITY: parity の道具、既定のパッケージの 4 つのモードと今の Rust のモード、docs/daily-use.md)。範囲はどれも `f775641a..38dd0d51`(波 O、S3 と S4 の後追い、koke-dbus)、読むだけの作業木 `target/wt-cp-m7-4`(38dd0d51、clean。この統合で消した)。監査 AU は同じ木を読むだけ。ワークフロー `wf_9bfc8e6e-f34`(台本 `m7-cp4`、写しは `target/m7/cp4/m7-cp4-v1.js`。2026-11-14 10:51 に 4 つの束を並べて始め、10:54–10:55 に終わった)。
- 直し: 持ち主ごとの 3 つの鎖。指摘はどれも直しの入るファイルの持ち主の鎖へ回した(J-7112)。MODEL(作業木 `target/wt-m7-C4M`): 作業者 MODEL(O4 の項 J-7005、J-6964)→ MODEL2(CX10、CX11-3、CX13 の確かな指摘)→ 確かめ手 1 人。APP(`target/wt-m7-C4A`): 作業者 APP(O4 の項 J-6977、J-6993、J-7033、J-7036 (1))→ APP2(CX11-1、CX11-2、AU-2、AU-3、AU-6、AU-11)→ 確かめ手 1 人。CS(`target/wt-m7-C4C`): 作業者 CS(J-7030)→ CS2(CX12、AU-1)→ 確かめ手 1 人。patch は `target/m7/cp4/{CS,MODEL,APP}.patch`(どれも 38dd0d51 からの差分)、赤は `target/m7/cp4/red/<鍵>/`、ログは `target/m7/cp4/*-logs/`。統合は 3 つの署名なしのコミット(CS、MODEL、APP)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m7-4/{CX10,CX11,CX12,CX13}.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX10.triage.md`–`CX13.triage.md`(3 章)、監査 `AU.audit.md`(4 章、11 章)。
- 判断: `docs/design/judgment-log.md` の 110 章(110.1 仕分けの J-7042–J-7045、110.2 監査の J-7046、110.3 CS の J-7047–J-7061、110.4 MODEL の J-7062–J-7090、110.5 APP の J-7091–J-7111、110.6 統合の J-7112–J-7121。作業者の仮の番号を統合で割り直した)。

## 0. 要約

- **回した**: 4 つの束(gpt-6.1-sol、reasoning effort medium、`service_tier="fast"`、read-only)。4 つとも 1 回で終了コード 0。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。監査 AU も読むだけ。
- **指摘**: Codex 14 件(critical 1、major 10、minor 3)、監査 11 件(major 1、minor 10)。
- **仕分けの後**: Codex は 14 件とも確か(重複 0、取り下げ 0)で、重さは critical 0、**major 1**(CX10-1: 断りの表に上限がない。CP-M7-2 の CX4-1、CX5-1 と同じ形で critical から下げた)、minor 13(既定のパッケージだけのふだんの構成では届かないか、parity の道具の門の弱さで製品は変わらないので、major の 10 件を minor に下げた)。監査は確か 5(AU-1 は major: Super を押したままの expo のキーが何もしない)、重複 4、取り下げ 2。
- **直した**: 確かな Codex の指摘 14 件と監査の確かな 5 件は全部、持ち主の鎖が試験を先にして直した(5 章)。CX10-2 は提案の「COUNT は源の数(65)」でなく CX11-3 の道(項を 64 に縛り、paging、巡り、frame が同じ数を読む)で直した(2 つの提案がぶつかった。J-7074)。
- **O4 の観点の項**(6 章): J-7005(ばねの OPEN の閉じが寄せを待つ)、J-6964(離散の入力で動かす値を入力の時から。ドラッグと wheel はフレームのまま)、J-6977、J-6993(強調の持ち主は開いているモード)、J-7033(迎えから最初の束までは `emergency`)、J-7036 (1)(止まった cube の押しは窓へ)、J-7030(C# の試験の壁の時計)は直した。今の Rust のモードは parity の参照として残す(J-7114)。
- **確かめ手が見つけて直したもの**(8 章): J-6964 の直しが開きの前に retarget し、CHOICE_MOTION に付く値が開きで滑った(J-7084)。AU-1 の直しで、expo を Mod と自分のキー(Mod+space など)に付けると開きの押しで選ぶか動いた(J-7056)。open/pointer.rs の doc の表の切れ(J-7106)。
- **統合**: 衝突は 3 か所(`parity/expo_tests.rs` の終わりの 2 つの台本、`open.rs` の `declared_step` の doc、docs/daily-use.md の同じ行)で、両側を残して結んだ。どの鎖も直さなかったもの: `parity/cube_gpu_tests.rs` の古い注(J-6993 の後)、daily-use の S4/F1 の「Escape で進む(M6 は閉じた)」(F1 の行では M6 も Escape で進む。J-7083)、J-7058 を違いの一覧に(J-7117、J-7118)。
- **ユーザーの決め**: どの直しもユーザーの決め、段 3 の凍った面、段 4 の契約を変えない(9 章)。ユーザーに見せる点: O4 の知っている違い(勧めは既知の違いとして受ける)、J-7058(Super を一度放してから Super と矢印か数字を押すと expo は何もしない。E4 の種)、閉じの相の記号(E1、C1。J-7069、J-7081)、凍結の表と proto の注の言葉(J-7059、J-7052、J-7086)。
- **門**(10 章): 最後の木の門は緑(`check.sh` 7,370 passed、0 failed、37 ignored、`check-cs.sh` 1,444/1,444、GPU の `--tier full -p koke-gpu -p koke-render -p kokewm-core` は 6,100/6,100 と重い 1/1、`KOKEWM_SHELL_SOAK_SECS=600 --tier full -p kokewm` は 802 のうち 801 と重い 16/16(600 秒の soak を含む)。落ちた 1 本 `nested_effects_source::nested_tier4_host_without_default_package` は記録の競り J-6296/J-6365 で、単独の回し直しで通った。指紋は前、間、後と回し直しの前後で unchanged)。**CP-M7-4 は閉じる**(12 章)。
- **次**: G(シェーダ)。ユーザーの M7 の版への乗り換え(11 章の勧め)。

## 1. 束の記録

| 束 | 中身(範囲 `f775641a..38dd0d51`) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX10 | MODEL: 宣言のモデル `KC/app/overview/declared`(check、choice、facts、measure、mode、rules、scene、sound、values、watch と試験)、`modes`(contract、sample、world)、koke-ir の overview の試験とゴールデン、S3/S4 の後追いの koke-anim と fx | gpt-6.1-sol、medium、fast、read-only | 231,926 | 1 / 2 / 0 | 0 / 1 / 2 | 3 / 0 / 0 |
| CX11 | APP: 開いたモードの一生と入力(`KC/app/overview/open*`)、描き(`overview_draw*`)、配線、写し、kokectl、koke-dbus、e2e | 同上 | 205,210 | 0 / 3 / 0 | 0 / 0 / 3 | 3 / 0 / 0 |
| CX12 | CS: 契約(proto の概観の命令)、koke-policy、SDK の `Overview` と `PolicyBuilder`、訳し手の概観の記号、既定のパッケージ、見本 | 同上 | 180,190 | 0 / 1 / 1 | 0 / 0 / 2 | 2 / 0 / 0 |
| CX13 | PARITY: parity の道具(`KC/app/overview/parity*`)とモードごとの台本、既定のパッケージの 4 つのモード、参照の今の Rust のモード、docs/daily-use.md の概観の違いの一覧 | 同上 | 209,485 | 0 / 4 / 2 | 0 / 0 / 6 | 6 / 0 / 0 |
| AU | 監査(Codex でない): ユーザーが m3(M6)から M7 の版へ乗り換えるときの概観(expo、cube、switcher、速い切り替え)の見えるものと崩れうるもの | — | — | 0 / 1 / 10 | 0 / 1 / 10 | 5 / 4 / 2 |

- 仕分けは束ごとの仕分け役が、引かれた行を 38dd0d51 の木(`target/wt-cp-m7-4`)で読み直して確かめた(読むだけ)。重複は並べて直している O4 の項(J-6977、J-6993、J-7005、J-7033、J-7036 (1))と付録 A の「O1 の段 1 の開いた点」から「O4 の開いた点」に照らした。Codex の指摘はどれもそれらと重ならなかった。
- CX10-2 と CX11-3 は同じ所(64 を越える項)を逆の向きで直すよう求めた(COUNT 65 と 64)。MODEL2 が CX11-3 の向きを採り、確かめ手が同意した(J-7074、J-7088)。
- docs/ は持ち主の表にない。仕分けは CX13-6 を MODEL に、AU-2 と AU-3 を APP に割った(どれも記録の出どころの持ち主)。

## 2. Codex の回し方

- 形(束ごと。台本 `m7-cp4`): `scripts/capped.sh --mem 4G --timeout 5400 -- codex exec --skip-git-repo-check --sandbox read-only --cd <読むだけの作業木> -m gpt-6.1-sol -c 'service_tier="fast"' "<求め>" < /dev/null > <束>.md 2> <束>.err; echo "codex exit $?" > <束>.exit`(背景で、PID を `<束>.pid` に)。モデルは gpt-6.1-sol(CP-M7-3 と同じ。指揮の選び (e)、J-7116)、reasoning effort は medium(`.err` の頭)、sandbox は read-only。`.err` にはローカルの MCP の口の接続の失敗の行と、Codex が読んだ手元の道具の説明の写しがあるが、答えには響いていない。
- 求め(`<束>.request.txt`)には束の名、対象のパス、特に見てほしい点、範囲、設計の文書(m7-plan、凍結の表、ADR-032、ADR-007、ADR-021、judgment-log 107–109 章と付録 A)、ユーザーの決めの一覧、既知の開いた点(重ねて指摘しなくてよい)、重さの言葉、性能の際は指摘しない(J-6105)、「読むだけで何も動かさない、ほかのモデルを起こさない」を入れた。
- 作業木: `target/wt-cp-m7-4`(38dd0d51、clean。仕分けと監査の間は変えず、この統合で消した)。
- 監査 AU は Codex でなく、同じ木を読むだけの監査役 1 人(ビルド、試験、実行なし)。観点は「ユーザーは m3 の c9698c24 から入れた kokeWM を同梱の既定のホストで毎日使い、次に M7 のビルドを入れる。expo、cube、switcher、速い切り替えについて、そのとき見えるものと崩れうるもの」。

## 3. 束ごとの仕分けの表

表は仕分けの表(`CX*.triage.md`)を短くしたもの。行の場所は仕分けの時の木(38dd0d51)のもので、直しで動いたものがある。直しと判断の ID は 5 章。重さは cp-m6-r-review の 2 章の規則(65 章の J-3536)。

### 3.1 束 CX10(宣言のモデル)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX10-1 | critical | major(下げた) | 確か | `OverviewModes.refused`(kokectl に出す ID ごとの最後の断り)に上限がない。毎回新しい ID で断られる宣言を送り続けるホストで、合成器のメモリと `kokectl effects status` の返事が縛られずに増える。壊れたか敵意のあるホストだけが届く(SDK は ID を順に振る)。CX4-1、CX5-1 の前例で critical から下げた | `KC/app/overview/modes.rs:84`、`modes.rs:153-169`、`modes.rs:377-385` | MODEL |
| CX10-2 | major | minor(下げた) | 確か | `evaluate_indexed` は項を 64 に切った後の数を COUNT として frame と動かす値の目標に渡す。65 以上の項では frame の COUNT と Rust の paging と巡りの数が食い違う。既定のパッケージで COUNT を読むのは cube だけで、65 を越える群は現実にない | `KC/app/overview/declared/scene.rs:378`、`open.rs:384`、`open/pointer.rs:220` | MODEL |
| CX10-3 | major | minor(下げた) | 確か | 既定の段の条件 `sound()` は固定の状態ごとに新しいシーンを開き、同じ状態を 6 つの時刻で評価する。動かす値は初めの目標で休んだまま動かないので、文書の「途中の値」を見ていない(ばねの行き過ぎで角が `w ≤ ε` になっても通る)。既定の段に入るのは配る既定のパッケージのモードだけ | `KC/app/overview/declared/sound.rs:11`、`sound.rs:64-93`、`declared/values.rs:35-43` | MODEL |

### 3.2 束 CX11(開き、描き、配線、写し、kokectl、e2e)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX11-1 | major | minor(下げた) | 確か | Custom の 100 ms の期限が実の時刻で見られない。描きの道はフレームの目標の時刻(次の vblank)で期限を切るので間に合った答えが 1 リフレッシュまで早く落ち、`overview_answer` と `Customs::answer` は時刻を見ないので、期限の後の答えもタイマーかフレームが切る前なら当たる。期限の後でタイマーの前のキーは落ちる。Custom を宣言するモードだけ(既定のパッケージにない) | `KC/app/overview/open.rs:432-446`、`open.rs:745-751`、`open/custom.rs:53-61`、`open/keys.rs:71,115` | APP |
| CX11-2 | major | minor(下げた) | 確か | Custom の答えを待つ間も、押しているドラッグがポインタの入力を取る(動きが DRAG_X を変え、放しが寄せと選びと `on_release` を走らせる。J-6790 の「待つ間ドラッグは無視」と違う)。既定のパッケージは Custom を宣言しない | `KC/app/overview/open/pointer.rs:78-94`、`pointer.rs:207-246`、`open.rs:706-730` | APP |
| CX11-3 | major | minor(下げた) | 確か | シーンの評価と描きは 64 項で止まるが、開いたモードの項と場所(巡り、向き、番号、放しの選び)は全部の項を持つ。65 以上の窓で Tab が描かれない項へ進み、放しが画面にカードのない窓を出す。COUNT(64)と COLUMNS(65 以上)も食い違う | `KC/app/overview/declared/scene.rs:378`、`modes/world.rs:158-201`、`declared/choice.rs:42-58` | MODEL |

- Codex は lock、VT、デバイスロスト、pick、バインドの鎖、写しの既定の段と非常用、kokectl の書き、e2e、koke-dbus の close-on-exec には何も言わなかった(仕分けの注: 黙っていることは、そこがきれいな証ではない。監査 AU の観点の 4、10 が別に見た)。

### 3.3 束 CX12(契約と C#)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX12-1 | major | minor(下げた) | 確か | `AFrameCompileStopsAtItsDeadline` は期限がコンパイルを止めたことも、同じコンパイラの次のコンパイルが組めることも見ない(子の期限の枝は「compiled」を書かないので `DoesNotContain("compiled yes")` は空の主張)。仕組み自身は simulation の試験が同じ道で留めているので下げた | `CS/Koke.Policy.Tests/Overview/OverviewSdkTests.cs:478-487`、`CS/Koke.Policy.Tests/Program.cs:36-46` | CS |
| CX12-2 | minor | minor | 確か | 訳し手は概観の出力の名を黙って切る(`Layouts.Cut` の 256 字、`Payload.Str8` の 255 UTF-8 バイト。列の途中でも)。SDK は名の `IndexOf` でフィールドを引くので、255 バイトの頭が同じ 2 つのフィールドがぶつかり、長い Homography の道は `.M11` の尾をなくす。害は書き手のモードの中だけ(約 85 字の日本語の識別子から) | `CS/Koke.Policy.Translate/Layouts.cs:187-224`、`RawCode.cs:160-196`、`CS/Koke.Policy.Sdk/Overview/OverviewDeclaration.cs:214-232` | CS |

- Codex が指摘に数えなかった結びの言葉(仕分けの注に記録だけ): 2 段の検べの食い違いはその ID を束の前の宣言に戻す(設計どおり)、`PolicyBuilder` は既定のパッケージを足した後に 16 の上限を見る、既定のモードは設定を記号で読む(cube の 7 つの道。wheel の端は既知の C6)、段 3 の剥がしと概観の記号の断りはある、利用者が選んだ `[policy] host` には Launcher の 1 GiB の `DOTNET_GCHeapHardLimit` が付かない(利用者自身のホストで、M7 の新しい穴でない)。Roslyn のスタックの溢れは既知の J-6532。

### 3.4 束 CX13(parity の道具、既定と今のモード、docs/daily-use.md)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX13-1 | major | minor(下げた) | 確か | parity の比べは出力と当たりを zip するので、片側にだけあるものは比べない。`Report::passes()` は標本 0 でも真、`scenario::check()` も標本 0 を受け、両側とも開かなかった標本も通る。今の台本は同じ世界から作るので誤った合格はない | `parity/diff.rs:55-57, 102, 105-109`、`parity/scenario.rs:87-124` | MODEL |
| CX13-2 | major | minor(下げた) | 確か | `Rows::number` は両側の bit の同じ NaN と同じ符号の無限を等しいとみなす。片側の NaN の行が既知の類に入れば `f64::max` が NaN を捨てて上限を越えない。製品の写しが NaN を出す道は見当たらない | `parity/diff.rs:172-178`、`parity/scenario.rs:95-97` | MODEL |
| CX13-3 | major | minor(下げた) | 確か | 付録 A は試験が知っている違いを測った大きさで留めると言うが、C1(下限だけ)、C6(上限なし)、F1(行を 1 本求めるだけ。2 回目の Q の閉じは台本にない)は留めていない | `parity/cube_tests.rs:438-446, 505-516`、`parity/fast_switcher_tests.rs:211-229` | MODEL |
| CX13-4 | major | minor(下げた) | 確か | 速い切り替えの 2 つの出力の台本は全部の窓を出力 0 に置きポインタも (100,100) なので、「いつも最初の出力」の誤りでも通る。F3 の台本は 2 つ目の出力が空で、記録した違い(M6 はほかの出力の窓も薄くする)を回していない | `parity/fast_switcher_tests.rs:21-49, 67-74, 129-184` | MODEL |
| CX13-5 | minor | minor | 確か | C1 の記録の「開いた後と閉じの間は今と同じ傾き」は、開きの途中で傾けて放したときは当たらない(宣言の傾きは OPEN を掛けて p から閉じ、今のは全部の傾きから閉じる)。違いは閉じの間も続く | `CS/Koke.Policy.Defaults/Overview/Cube.cs:48`、`KC/app/overview/cube.rs:103-117`、`open.rs:214-218` | MODEL |
| CX13-6 | minor | minor | 確か | docs/daily-use.md の E2 は hover の明るさの違いでなく、開きの間に選びと寄せの先がポインタに付いて最大 126 物理 px の位置の違い。F3 の「薄くする窓がない」は出力が複数なら誤り(M6 はほかの出力の窓を薄くする) | `docs/daily-use.md:66, 68`、`parity/expo_tests.rs:422-462`、`parity/fast_switcher_tests.rs:162-165` | MODEL |

- 仕分けは Switcher.cs、FastSwitcher.cs、Cube.cs の定数と単位が今の Rust のモードと合うことを読み(Codex も同じ)、道具の作り(入力のすぐ後に 1 フレームを描く)が J-6964 を隠すことは既知の項なので指摘に入れなかった。

## 4. 監査 AU(普段使いを M7 のビルドへ移したときの概観)

| ID | 重さ | 判定 | ユーザーの決め | 持ち主 | 要約 | 行き先 |
|---|---|---|---|---|---|---|
| AU-1 | major | 確か | いいえ | CS | expo を開いた修飾(Super)を押したまま打つと、矢印、Return、space、テンキーの Enter、数字が何もしない。M6 の expo は keysym だけを見たので動いた。docs/daily-use.md の一覧にも parity の台本にもなかった(どの台本も Super を放してからキーを打つ) | 既定の `Expo` が `HoldsModifiers = true`(Release の入力は言わない。J-7052)。確かめ手の J-7056 |
| AU-2 | minor | 確か | いいえ | APP | daily-use の「M6 の木のホストを名指すときも同じモードが開く」は写しがあるときだけ正しい。段 3 のホストだけで写しがなければ概観のモードは一つも開かず、WARN と文書は遷移の即時だけを言う | WARN に「no overview mode opens」、daily-use の 2 か所(J-7103) |
| AU-3 | minor | 確か | いいえ | APP | daily-use の 3 つの不正確: S4/F1 が当たるのは修飾を除いて Tab か Escape でないキーだけ(Super+Tab は M6 と同じ)、Alt+Tab がポリシーの順に戻るのは止まったのが switcher のときだけ、J-6964 の遅れは 60 Hz で 17 ms | 文書だけ(J-7103) |
| AU-4 | minor | 重複(S1、J-6963) | はい | CS | S1(Alt+Tab の暗い背景が初めから 0.4)は、速い Alt+Tab の 1 回押しのたびに一瞬見えうる | ユーザーの番のまま(契約の変更が要る)。一覧の言葉は「どれも小さい」のまま、11 章の勧めの 4 に書いた |
| AU-5 | minor | 重複(J-6977) | いいえ | APP | switcher を開いている間に最小化か別の群の窓が閉じると、次の入力まで消えた窓のカードが残りうる | J-6977 の直し(J-7091) |
| AU-6 | minor | 確か(J-7036 (1)) | いいえ | APP | CPU の見張りが既定の cube を止めると、そのセッションの間 Alt+Ctrl+左のクリックがアプリに届かない。daily-use にない | J-7036 (1) の直し(J-7096)と daily-use の 1 文(J-7103) |
| AU-7 | minor | 重複(J-7033) | いいえ | APP | 迎えから最初の束までの間、`overview modes from:` は `emergency` でなく `none declared` を言う | J-7033 の直し(J-7094) |
| AU-8 | minor | 重複(J-6964) | はい | MODEL | 動かす値は次の vblank で目標を取る | 離散の入力は入力の時から(J-7066)。ドラッグと wheel はフレームのまま |
| AU-9 | minor | 取り下げ(J-6993) | いいえ | — | DRAW の在る所の強調の持ち主の取り違えは製品の道で届かない(今の Rust の速い切り替えは退いた) | 届かないが、観点の項として直した(J-7092) |
| AU-10 | minor | 取り下げ(J-7005) | いいえ | — | ばねの OPEN の断りが寄せの前に閉じうるのはポリシーだけのモード(既定の 4 つの OPEN は時間の動きか None) | ポリシーのモードのために観点の項として直した(J-7062) |
| AU-11 | minor | 確か | いいえ | APP | 宣言のモードのキーで kokeWM が読めないものの WARN が開くたびに出る(「1 回」の規則の外)。既定のパッケージでは出ない | (id、kokeWM の revision)ごとに 1 回(J-7102) |

- 監査の結び(短く): 写しのない最初の起動とその後の起動は文書どおり。`[effects.cube]` の 7 つは全部記号で読まれ、次に開いたときから効く。`[effects.expo]` と `[effects.switcher]` はない。lock、VT、デバイスロスト、出力の変化、群の変化はどれも機械の `End` で即時に終え、キー、ポインタ、IME のフォーカスを M6 と同じ道で返す。J-6846 の直しは logind の inhibitor の fd を覆う。入れる道は波 O で変わっていない。ログの中身は名、ID、版、源の名、時間の数だけ。

## 5. 指摘ごとの直しと記録

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CX10-1 | 両方の書き込みを `remember_refusal` に通し、`REFUSALS_CAP` = 1,024 を越えれば、ポリシーの今の組にない ID の断りを束の数えの古い順に捨てる(組の ID は捨てない。組は高々 16)。詳細は 512 バイトで文字の境に切る。赤: 2,000 の束の後に 2,001 の断りが残った | J-7073、J-7089 |
| CX10-2 | CX11-3 の直しで(COUNT は項を 64 に縛ったモードの項の数。提案の 65 は採らない: 縛った後で 65 を渡すと食い違いが戻る)。L2 で COUNT、ROWS、COLUMNS が (64, 1, 64) | J-7074、J-7088 |
| CX10-3 | `sound()` は固定の状態ごとに、閉じた状態で休んだシーンと、最後の項で開いた状態で休んだシーンの 2 つから行き、6 つの時刻で評価する。赤: OPEN から 1 − 0.9·OPEN へ向かう行き過ぎるばねの値を w に読むモードが Ok だった(今は NearPlane)。既定の 4 つは通る | J-7076 |
| CX11-1 | 期限は `Customs` が時計で持つ: `answer(conn, n, now)` は先に過ぎた求めを切り、`waiting(now)` は期限から偽。`declared_step(t)` は `clock.now()` で切り、`t` は動きだけに使う。L0 1 本、固定した時計の L2 2 本 | J-7098、J-7099 |
| CX11-2 | 答えを待つ間、押しているドラッグの動きは錨をポインタへ移し速度を 0 にするだけ(待ちの後に跳ばない)。待つ間の放しは押しを終えるだけ(選びと `on_release` なし)で、頁のドラッグの 1 つ目の軸は今の選びの頁へ戻る(`OpenDeclared::page_to`)。確かめ手が待ちの後に跳ばないことを L2 で確かめた | J-7100、J-7101、J-7105 |
| CX11-3 | `Gathered::bounded` が集めの終わりで項と場所を 64(`MAX_ITEMS`)に切る(行の源は COLUMNS を数に、群の格子は広がりを保つ)。開き、巡り、paging、frame が同じ 64 項を見る。`evaluate_indexed` の切りは守りとして残す。赤: 65 窓で既定の switcher の項が 65 | J-7075 |
| CX12-1 | 子の `deadline` は `deadline MS FILE NEXT`: NEXT で温め、FILE を期限の下で組んで `stopped-after-ms` と `deadline-stopped` を書き、同じコンパイラで NEXT を組んで `then-compiled` を書く。新しい試験は構造の予算を通るが訳し手の歩みがとても長い frame(4,096 回 × 4,096 の畳んだ文)を 4 秒の期限で組み、止まったこと、12 秒の内、次が組めることを見る。訳し手が取り消しを無視する変異で、前の試験は緑、新しい試験は赤(25.6 秒で止まった) | J-7050、J-7061 |
| CX12-2 | `SimulationTranslation.Prepare` は 255 UTF-8 バイトを越える概観の出力の道を KOKE7014 で断る(simulation の名は今のまま)。SDK の再生は同じ出力の名を 2 度言う payload を `OverviewException` で断る。3 つの例の Theory、255 バイトの道が切られない対照、手で作った KOP1 の payload | J-7051 |
| CX13-1 | `passes()` は標本が 1 つ以上を求め、比べは出力の数、当たりの数、探りの座標の行を足す。`check()` は標本 0 で落ち、新しい `check_opens()` は名指した標本で両側がモードを見せたことを求める(相か fx の強調) | J-7077 |
| CX13-2 | 数は両側とも有限で許しの内のときだけ合う(両側の同じ NaN や無限も行)。`check()` は有限でない差の行を断る | J-7078 |
| CX13-3 | C1 と C6 を `check_opens` と上限つきの類に(測った値と 5–10% の余り: C1 は写し 250、tint 0.065、C6 は写し 145)。F1 の行を両側の文字まで留め、Q をもう一度押すと宣言の速い切り替えが何も聞かずに閉じる台本を足した。F1 の試験の doc の「今のは Escape で閉じる」を行に合わせて正した | J-7079 |
| CX13-4 | 2 つ目の出力に窓 f と g を置き(`with_second_output_windows`)、そこで開くと両側とも f と g だけを巡り、1 つ目で開くと a、b、d、e だけを巡る。F3 は 2 つ目の出力の窓を残しても行は 1 本 | J-7080 |
| CX13-5 | 100 ms で傾け 200 ms で放す台本(閉じの写しの行が出ることを確かめ、C1 の類として留める。写し 110、tint 0.07)。C1 の言葉を試験の doc と docs/daily-use.md で正した | J-7081 |
| CX13-6 | docs/daily-use.md の E2(開きの間に選びと寄せの先がポインタに付き最大約 126 物理 px)、E8(閉じの間の明るさ)、F3(ほかの出力の窓も薄くしない)、C1(開ききる前に放すと閉じの間も違う)と J-6964 の行 | J-7082 |
| AU-1 | 既定の `Expo` が `HoldsModifiers = true`(Release の入力は言わないので、Super を放しても押さえの組を消すだけ)。Super を押している間も放した後も、裸のキーが合う。Super+E のもう一度と Escape は閉じる。赤は Super を押したまま Right、Down、Return を押す parity の台本(46 の行)。見本 `overview-default` を作り直した(expo の revision が 2190520604 から 3843038531 に。koke-ir のゴールデンは同じ)。確かめ手が、expo を Mod と自分のキーに付けた形の開きの押しを直した(J-7056) | J-7052–J-7054、J-7056、J-7057 |
| AU-2 | 段 3 の WARN の文に「its transitions are at once and no overview mode opens」(文字の試験を先に)。docs/daily-use.md の「同じモードが開く」を写しに既定の段があるときに絞り、M6 のホストの段に「概観のモードも開かない」 | J-7103 |
| AU-3 | 文書だけ: S4/F1 は修飾を除いて Tab(速い切り替えは Escape)でないキーだけ、止まった Switcher だけが Alt+Tab をポリシーの順に返す、J-6964 の遅れは高々 1 リフレッシュ(60 Hz で 17 ms) | J-7103 |
| AU-6 | コードの直しは J-7036 (1)(J-7096)。docs/daily-use.md に、cube が止まると Alt+Ctrl と左のボタンはポインタの下の窓に届く、を足した | J-7096、J-7103 |
| AU-11 | `keys::parse` は誤りを返し、`State::declared_keys` が (id、revision) ごとに 1 回だけ WARN(`Overview.unreadable_keys`)。L2: 2 回開いて WARN 1 回 | J-7102 |
| 重複と取り下げ | AU-4 はユーザーの番のまま。AU-5、AU-7、AU-8 は O4 の観点の項の直しで(6 章)。AU-9、AU-10 は取り下げだが、観点の項として直した | — |

## 6. O4 の観点の項と持ち込みの点

| 点 | どうしたか | 判断 |
|---|---|---|
| J-7005(MODEL) | 確かな誤りだった(既定の cube の frame は DRAG_X を OPEN を掛けずに足す)。ポリシーの cube の OPEN がばねだと、OPEN が 0 で休んだ後の断りと、寄せが動く間の許した答えで、回った面から机へ跳んだ。宣言のモードの閉じは OPEN が休み、ドラッグの寄せも休んでから終わる(`AfterMotionAndAnswer` は答えも)。今の cube は姿勢の全部を待つ。既定のパッケージは同じ `effects.cube.opening` で寄せと OPEN が同時に始まり同時に終わるので変わらない。確かめ手が凍結の表と合うことを確かめた(注 786 (1) が断りの頁の寄せを閉じの動きに含める) | J-7062–J-7065、J-7086 |
| J-6964(MODEL、時間を区切って量る) | 小さかったので直した: 動く選び(キー、hover、番号、放しの頁の選び)、閉じ(選びか取り消し)、断りは、モードと項の動かす値をその入力の時刻で目標へ向ける(`Scene::retarget`、`State::retarget_declared`、`frame_inputs` は `evaluate_declared` と共有)。ドラッグと wheel、窓の変化に付いて行く項はフレームのまま。確かめ手が、開きの前の retarget で CHOICE_MOTION に付く値が滑るのを見つけて直した(初めての値は最初のフレームを待つ。J-7084)。E1(expo の閉じの寄せの 1 フレーム)は変わらない(閉じの入力の時は OPEN が 1 で寄せの目標が NaN。J-7069) | J-7066–J-7071、J-7084、J-7085、J-7090 |
| J-6977(APP) | `declared_windows_changed` は項が付いて行った後(取り消すときも)いつも `redraw_moved` を呼ぶ。製品の道でこれが見える道は見つからなかった(どの呼び手も先に damage する)ので、赤の試験は付いて行く手を直に回す | J-7091、J-7109 |
| J-6993(APP) | 持ち主を 1 つに: fx の強調は開いている概観のモードのもので、そのモードと一緒に終わる。`Out::GiveInputBack` がどのモードでも巡りと強調を消し、`fast_switcher_ended` は消した。DRAW は宣言のフレームを描く間だけ、値が変わったときだけ書く。確かめ手が錠とデバイスロストでも強調が消えることを L2 で確かめた | J-7092、J-7093、J-7105 |
| J-7033(APP) | 段 4 のホストの空の組は、そのホストの束が概観のモードを宣言するまで「どちらでもない」: 退いた組み込みでは `emergency`、組み込みが代わる間は `none`。モードを宣言しない束は `declared`(none declared)のまま。確かめ手が GiveUp、新しい迎え、起動し直しで名とキーが合うことを確かめた。記録: その間 kokectl の emergency の文の「no copy」は、写しがあるときは正しくない(J-7107) | J-7094、J-7095、J-7107 |
| J-7036 (1)(APP) | `begin_declared_pointer` は、入口のモードが CPU の見張りで止まっていれば偽を返し、押しはモードがないときと同じく製品の道では窓へ、組み込みが代わる間は今の cube へ行く。下の優先のモードへは落ちない(設定の動作も止まったモードを飛ばさない)。道の門が断った押しは今までどおり飲む。確かめ手が reset の後と組み込みの代わりで確かめた | J-7096、J-7105 |
| J-7030(CS、時間を区切って) | 原因は試験の壁の時計だった(競りでも製品の誤りでもない): 試験の助け `Decorated.Set` は計画の既定の上限(`TimeProvider.System`、1 回の呼びに 50 ms)で、負荷の下で作り直しの中の再宣言の前計算が 50 ms を越え、学んだ atom が space でなく作り直しの入力へ行った。既定の助けは立ったままの `StepClock`、時間でない上限を見る 5 本にも同じ時計。製品の期限の振る舞い(m6-plan 4.11)は変えない。記録: `PolicyBuilder` の道の試験は同じ 50 ms の呼びの上限のまま(確かめ手が作業者の数を正した。J-7060) | J-7047–J-7049、J-7060 |
| 今の Rust のモードを消すか(J-7011、J-7023) | 消さない: parity の参照として、ユーザーが M7 の概観を毎日使うまで残す。消すのは R の別の片づけとして勧める | J-7114 |

## 7. m7-plan の観点

- **lock、VT、pick、作り直しの順**: 監査が道を追った(錠 `lock.rs:306`、VT を離れる `tty.rs:806`、デバイスロスト `effects.rs:716`。どれも `End` で即時に終え `GiveInputBack` が `follow_focus` と `refresh_pointer` を呼ぶ)。J-6993 の直しの後も、錠、デバイスロスト、フレームの中の CPU の止めがどれも `GiveInputBack` を出し強調を消すことを確かめ手が L2 で見た(J-7105)。J-7005 の閉じの待ちは寄せの上限(`MAX_SPRING` 10 秒、`MAX_SEGMENT_MS` 5 秒)で縛られ、閉じの間の新しいドラッグは押しの門(Opening と Active だけ)で始まらない(J-7086、J-7089)。
- **parity**: 道具の門を固くした(CX13-1–CX13-4。標本 0、片側だけの出力と当たり、両側の NaN、C1、C6、F1 の上限、2 つの出力の速い切り替え)。新しい台本: C1 の開きの途中の放し(CX13-5)、Super を押したままの expo のキー(AU-1)、自分のキーに付けた expo(J-7056)、ばねの OPEN の cube(J-7005)、入力の時の expo の明るさ(J-6964)、CHOICE_MOTION に付く値の開き(J-7084)。既定でない設定の値と入力の Rust の決まりは O4 の台本のまま緑。
- **入口のバインドの鎖**: 止まった cube の押しは窓へ(J-7036 (1))。Alt+Tab の返しは止まった Switcher だけ(文書を正した。AU-3)。expo を Mod と自分のキーに付けると、開きの押しは開くだけでもう一度の押しは閉じる(J-7056)。
- **Custom の往復**: 期限は時計(CX11-1)、待つ間のドラッグ(CX11-2)。遅れた古い答えは `asked` と相の門で状態を戻さない(確かめ手が `declared_refused` からの新しい retarget でも見た。J-7089)。
- **退避の後の戻り**: キー、ポインタ、IME の戻りを変える塊はない(確かめ手。J-7105 の表)。J-7033 の名は GiveUp、新しい迎え、起動し直しでキーと合う。
- **段階を合わせた主のループの負荷(4.11)**: 入力の時の retarget は概観の CPU の見張りの外で、離散の入力 1 回ごとに 1 回、展開した後の総費用 65,536 単位で縛られる(性能の際として記録。J-7068、J-7090)。J-6977 の再描画は WmOp の束、unmap、destroy ごとに高々 1 フレーム(commit ごとでない。J-7109)。段階を合わせた負荷の測りは回していない(J-6110 の軽い確かめ。release の数は O4 の J-7029 のまま)。

## 8. 確かめ手が見つけたもの

- **MODEL**: J-6964 の直しが、モードの最初のフレームの前(Alt+Tab の開きのキーの一歩)にも retarget を走らせ、CHOICE_MOTION に付くポリシーの値が開いたときの項から一歩の項へ滑った(赤: 最初のフレームで 2 のはずが 1.166)。`Driven::retarget` は状態のある値だけを動かし、初めての値は最初のフレームを待つ(J-7084、J-7085)。既定のパッケージは変わらない。記録だけ: ドラッグを押したままのキーの選び(Return など)はドラッグを押したままにし、`declared_released` は相の門がない(ポリシーのモードだけ、前からの APP の振る舞い。J-7087)。
- **APP**: 振る舞いの誤りはなかった。CX11-2 の段落が open/pointer.rs の doc の表を切っていたので表の後へ移した(doc だけ。J-7106)。検べの試験 4 本(錠とデバイスロストの強調、Custom の待ちの後に跳ばない、GiveUp と迎えと起動し直しの源の名、reset の後と組み込みの代わりの止まった cube)。記録だけ: 迎えから最初の束までの kokectl の emergency の文の「no copy」(J-7107)、待つ間の放しの後に求めが答えなしで切れれば cube は押しなしで開いたまま(J-7108)。
- **CS**: AU-1 の直しと J-6783(開きのキーは開いたときに 1 回モードに入る)が重なり、expo を Mod+space、Mod+Return、Mod+矢印、Mod+数字に付けると開きの押しで選ぶか動き、Super を押したままの 2 回目の押しが閉じずに選んだ。`declared_key_taken` で、修飾を押さえるが Release の入力を言わないモードは開きのバインドに合うキーを自分のキーに取らない(APP の `open/keys.rs` の小さな塊、parity の台本は MODEL の `expo_tests.rs`。J-7056、J-7057)。記録だけ: Super を一度放してから Super と矢印か数字を押すと宣言の expo は何もしない(M6 は動く。E4 の種。J-7058)。J-7049 の数を正した(`PolicyBuilder` の道も 1 回の呼びに 50 ms。J-7060)。

## 9. ユーザーの決め

- どの直しもユーザーの決め(C# が宣言し Rust が評価、毎フレームの往復なし、M6 のばねと揺れの模型、既定のパッケージと写しと非常用、記号の設定、`WithoutDefaultPackage()`、デコレーションだけ、効果 → 物理 → 概観 → シェーダの順)を変えない。段 3 の凍った面と段 4 の契約(wire、凍結の表、`policy.proto`)も変えない(AU-1 は既定のパッケージの 1 行、J-6964 は凍結の表が「目標が変われば retarget」とだけ言い、いつ目標を評価するかを言わない。J-7070)。
- **ユーザーに見せる点**:
  1. **O4 の知っている違い**(付録 A の「O4 の開いた点」の (1)): 勧めはどれも既知の違いとして受ける(指揮の選び (d)、J-7115)。CP-M7-4 で変わったもの: J-6964 は離散の入力で済み、残りは「ドラッグと wheel の後はフレームから」。C1 は「開ききる前に放すと閉じの間も違う」に正した(CX13-5)。E2 と F3 の言葉を正した(CX13-6)。
  2. **J-7058(新しい違い、記録だけ)**: expo を開いて Super を一度放し、また Super と矢印か数字を押すと、M7 の expo は何もしない(M6 は動く)。記録の E4(修飾を押したキーは合わない)と同じ仕組み。直すには Release の入力のないモードで Super をずっと無視する kokeWM の読みを足す。勧め: E4 と一緒に既知の違いとして受ける。
  3. **閉じの相の記号(E1、C1)**: expo の閉じの寄せの 1 フレームの遅れ(J-7069)と、開ききる前に放した cube の閉じの傾き(J-7081)は、契約に閉じの相か OPEN の向きの記号を足せば正確に直る(段 4 の契約の変更)。勧めは今のまま受ける。
  4. **凍結の表と proto の注の言葉**: `holds_modifiers` の注の「修飾を放すと選ぶ」は kokeWM の振る舞い(押さえた修飾を除いてキーを読み、放しは Release の入力だけが動く)より緩い(J-7052)。J-7056 は凍結の表 3 章の J-6783 の読み(開きのキーは開いたときに 1 回入る)を、Release の入力のない押さえるモードで狭める(J-7059)。J-7005 の閉じが寄せを待つことは凍結の表の注 786 (1) の内だが、1.4 の CUBE の注に 1 行足すとはっきりする(J-7086)。どれも契約の文なので言葉は変えず、まとめて言い直す勧めとして見せる。
  5. **S1**(AU-4): 速い Alt+Tab で暗い背景が一瞬出る。背景の alpha を OPEN で動かすのは契約の変更。使ってから決める(J-6105)。
- ユーザーの番のまま: J-6909、J-6730/J-6747、J-6704、J-6293、J-6296/J-6313、J-6256、J-6270、CP-M7-3 の J-6550 と CX8-1 は答えで閉じたまま(108.1)。

## 10. 門

- 作業者と確かめ手の門は judgment-log 110.3–110.5 の各節の頭(どれも緑)。
- 統合の門(主のチェックアウト、`target/m7/cp4/integ/logs/`。どの回も待ちの道具が 0 を返してから、build lock と `capped.sh --mem 16G` の下。`target/locks/no-gpu` はなかった):

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| CS の後 | 「CP-M7-4: the contract and C# fixes」の木 | `scripts/check.sh` 7,342 passed、0 failed、37 ignored(fmt、clippy 3 回、check-deps、check-forbidden、check-spdx も)。`scripts/check-cs.sh` C# 1,444/1,444 と段 | `cs-check.log`、`cs-check-cs.log` |
| MODEL の後 | 「CP-M7-4: the declared overview model fixes」の木(`parity/expo_tests.rs` の衝突を両側で結んだ) | `scripts/check.sh` 7,356 passed、0 failed、37 ignored(同上) | `model-check.log` |
| 継ぎ目の結び | APP の patch と 2 つの衝突の結び(`open.rs` の doc、docs/daily-use.md) | `cargo fmt --all --check` 緑、kokewm-core の lib の `overview`、`tier4`、`policy::tests` の 441 本が緑 | `seam-fmt.log`、`seam-overview.log` |
| 最後の木 | APP の patch、継ぎ目の結び、どの鎖も直さなかった注、文書 | `scripts/check.sh` 7,370 passed、0 failed、37 ignored(同上)。`scripts/check-cs.sh` 1,444/1,444 と段。指紋。`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` 6,100/6,100(42 skipped)と重い `headless_color_budget` 1/1。指紋は同じ。`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm --no-fail-fast` 801/802(26 skipped)と重い 16/16(600 秒の soak を含む)。指紋は同じ | `final-*.log`、`final-fp-*.txt` |
| 回し直し | 落ちた 1 本を単独で(待ちの道具と指紋を前後に) | `nested_effects_source::nested_tier4_host_without_default_package` 1/1。指紋は同じ | `rerun-tier4-1.log` |

- 落ちた 1 本は「the copy's write of the launcher's own policy's default package: 0 of 1 within 30s」(名のある言葉)で、kokewm のログではソースのポリシーの束(`resets=2`)が Launcher の束の 0.99 秒後、写しの 1 秒の書きの束ねの内に来て、既定の段が書かれなかった。CP-M7-2 から記録の競り J-6296/J-6365(「その時は試験が名で落ちる」)そのもので、この回の変更は写しの書きに触れない。作業の文の決まりで 1 回回し直し、単独で 5.4 秒で通った。全部の門で出たのは初めてなので、J-6296 の直し(書き手が束ねの窓の間に見た既定の段を保つ)を指揮の持ち物として付録 A に書いた(J-7120)。
- 継ぎ目や前のコミットから来た落ちはなかった。

## 11. M7 の版へ移るときの勧め(監査、直しの後の形)

監査 AU の勧め(`AU.audit.md`)を、この回の直しの後の形に合わせて平文で書く。CP-M7-2 の記録の 10 章と CP-M7-3 の記録の 11 章はそのまま効く。

1. **最初の M7 のログインの前に**、`config.toml` の `[policy] host` を消すかコメントにする。M6 の版のホストを名指したままだと写しに既定の段が書かれず、概観のモードも、遷移のアニメーションも、揺れも出ない(ログの WARN が今は「概観のモードも開かない」とも言う)。
2. **最初のログインで** `kokectl effects status` を見る。1 秒ほど(ポリシーを組み直す間はもっと長く)で、`overview modes from:` が `declared (the policy's)` になり `(default)` の付いた 4 行が出る。`emergency` のままなら、ポリシーのホストが動いていない。
3. **expo**: Super+E の後、Super を押したままでも矢印、Return、space、数字が効く(AU-1 を直した。M6 と同じ)。数字は群を選ぶだけで、Return かクリックで開く(E4)。Super を一度放してから Super と矢印や数字を押しても何もしない(J-7058。Super を放したままキーを打てば効く)。
4. **速い Alt+Tab** で、M6 より背景が一瞬暗く見える(S1)。気になれば知らせる(変えるには契約の変更)。
5. `switcher` か `fast-switcher` を Tab と Escape 以外のキー(Alt+grave など)に付け替えていると、そのキーは最初の一歩を進まず、もう一度押すと閉じる。Alt+Tab と Super+Tab は M6 と同じ。
6. **モードが開かなくなったら** `kokectl effects status` を見る。`stopped (cpu)` なら `kokectl effects reset` か設定の読み直しで戻る。cube が止まっている間、Alt+Ctrl+左のクリックはポインタの下の窓に届く(J-7036 (1) を直した)。
7. **戻すとき**: `scripts/install-session.sh --rollback` で安全に M6 に戻る。
8. 重く感じたら、そのときのログと `kokectl effects status` を残して知らせる(直しは使ってから。J-6105)。

## 12. CP-M7-4 の締め(2026-11-14。judgment-log 110.6 の J-7120)

- **決め: CP-M7-4 は閉じる**(J-7120)。決まり(作業の文): 最後の門が緑で、確かな critical と major がユーザーの決めなしに直さずに残らないこと。
  - 最後の木の門は緑(10 章。e2e の 1 本は記録の競り J-6296/J-6365 で、作業の文の決まりどおり単独で回し直して通った)。
  - 確かな major の 2 件(CX10-1 断りの表の上限、AU-1 Super を押したままの expo のキー)は直した。critical はない(CX10-1 は仕分けで critical から major)。確かな minor も全部直した(CX10-2 は CX11-3 の道で)。
  - O4 の観点の項(J-7005、J-6964、J-6977、J-6993、J-7033、J-7036 (1))と J-7030 は直した。今の Rust のモードは parity の参照に残す(J-7114)。
  - 確かめ手の見つけた 2 つの誤り(J-7084、J-7056)は直した。J-7058 は記録で、ユーザーに見せる。
- **ユーザーに見せる点**(どれも待たず、G を止めない): 9 章の 1–5(O4 の知っている違い、J-7058、閉じの相の記号、凍結の表と proto の注の言い直し、S1)と前からのユーザーの番。付録 A の「CP-M7-4 の開いた点」。
- **指揮の持ち物**: 今の Rust のモードを消す片づけ(R。J-7114)、kokectl の emergency の文(J-7107)、J-7087(ドラッグを押したままのキーの選びと Closing の間の放し)、`PolicyBuilder` の道の試験の時計(J-7060)、J-6296/J-6365 の競りの直し(全部の門で 1 回出た)。
- **次**: G(シェーダ)。ユーザーの M7 の版への乗り換え(11 章)。
