# CP-M7-5 の Codex の見直し、利用者のシェーダの普段使いの監査、直し、締め

- ステータス: 記録(2026-11-15、CP-M7-5 の統合の時点)。ブランチ `m7`。出どころは、仕分けと監査と直しと統合の決めが A。ユーザーの番の項のうち勧めで決めたもの(J-7430、J-7355 ほか)はユーザーが覆せる(judgment-log 113.7 の J-7572)。ユーザーに見せる点は 9 章。締めは 12 章。
- CP-M7-5 の観点(m7-plan 6 章の CP-M7-5 の行): 信頼の境(子の判定、返した語の hash、unsafe の 1 か所、型の走査の総量、子と親と helper と SDK の glslc の上限、断りの道の表)、GPU の時間と隔離(共通の予算)、ロストと blob(作りの途中のロスト)、シェーダの状態(検査を手で止めた L2)、`KC/app/shaders/` の G1 と G4 の境(CX3-13)。持ち込みの G の項(付録 A の「G の 2 回目の開いた点」の (2)): J-7397/J-7377/J-7432、J-7416、J-7429、J-7431、J-7422、J-7313、4.8 の既定の段の条件、J-7335、断ったシェーダの fallback の画素の e2e、J-7430、J-7355。J-6110 の軽い確かめの下で、Codex の束 5 つと、利用者のシェーダの普段使いの監査 1 つにした(指揮の選び (a)、J-7570)。
- 束: CX14(TRUST: 検査の子と親、`spirv_bounds` と interface の走査、`ValidatedSpirv`)、CX15(GPU: 共通の予算、見張り、描きの道、塗り)、CX16(LOST: helper、blob、パイプライン、デバイスの作り直し)、CX17(STATE: シェーダの状態、写し、試用、kokectl、G1/G4 の境)、CX18(CS: 契約と C#)。範囲はどれも `196e627a..df4165e9`(波 G)、読むだけの作業木 `target/wt-cp-m7-5`(df4165e9、clean。この統合で消した)。監査 AU は同じ木を読むだけ。ワークフロー `wf_3fb3323c-d81`(台本 `m7-cp5`、写しは `target/m7/cp5/m7-cp5-v1.js`。2026-11-15 06:26 に 5 つの束を並べて始め、06:29–06:31 に終わった)。
- 直し: 持ち主ごとの 4 つの鎖。指摘はどれも直しの入るファイルの持ち主の鎖へ回した(J-7570)。GPU(作業木 `target/wt-m7-C5G`): 作業者 GPU(J-7355、J-7313、J-7431)→ GPU2(CX14-4、CX15-1、CX15-2、CX15-3、CX16-5)→ 確かめ手 1 人。SHD(`target/wt-m7-C5S`): 作業者 SHD(止めた検査の L2、断りの道の表、J-7187/J-7188/J-7189 の見直し、G1/G4 の境)→ SHD2(CX14-2、CX14-3、CX16-1–CX16-3、CX16-6–CX16-8、CX17-4、CX17-5、AU-2、AU-3、AU-7)→ 確かめ手 1 人。APP(`target/wt-m7-C5A`): 作業者 APP(J-7397、J-7430、J-7335、4.8、J-7416、J-7429、J-7422、断ったシェーダの fallback)→ APP2(CX15-4、CX17-2、CX17-3、AU-4、AU-6、AU-8)→ 確かめ手 1 人。CS(`target/wt-m7-C5C`): 持ち込みの項がなく 1 人目は起こさず、CS2(CX18-1、CX18-2、CX18-4、AU-5、AU-9)→ 確かめ手 1 人。patch は `target/m7/cp5/{CS,GPU,SHD,APP}.patch`(どれも df4165e9 からの差分)、赤は `target/m7/cp5/red/<鍵>/`、ログは `target/m7/cp5/*-logs/`。統合は 4 つの署名なしのコミット(CS、GPU、SHD、APP)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m7-5/{CX14,CX15,CX16,CX17,CX18}.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX14.triage.md`–`CX18.triage.md`(3 章)、監査 `AU.audit.md`(4 章、11 章)。
- 判断: `docs/design/judgment-log.md` の 113 章(113.1 仕分けの J-7439–J-7443、113.2 監査の J-7444、113.3 CS の J-7445–J-7460、113.4 GPU の J-7461–J-7490、113.5 SHD の J-7491–J-7523、113.6 APP の J-7524–J-7569、113.7 統合の J-7570–J-7579。作業者の仮の番号を統合で割り直した)。

## 0. 要約

- **回した**: 5 つの束(gpt-6.1-sol、reasoning effort medium、`service_tier="fast"`、read-only)。5 つとも 1 回で終了コード 0。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。監査 AU も読むだけ。
- **指摘**: Codex 27 件(critical 4、major 20、minor 3)、監査 15 件(major 1、minor 14)。
- **仕分けの後**: Codex は確か 22、取り下げ 5(CX14-1、CX14-5、CX14-6、CX16-4、CX18-3)、重複 0。確かなものの重さは **critical 1**(CX15-1: 検査を通ったシェーダの範囲の外の読みが Vulkan の未定義の振る舞い)、**major 1**(CX17-1: 1 つの接続の断った鍵が数の上限なく溜まる。ユーザーの番)、minor 20。監査は確か 9(どれも minor)、重複 5、取り下げ 1。既定のパッケージ(シェーダを宣言しない)の使い手に届く指摘はない。
- **直した**: CX15-1 は両側(GPU2 の像の robustness と、統合で足した子の R2S の `--graphics-robust-access`。J-7473–J-7477、J-7575)。ほかの確かな minor も全部直したか、性能の際として記録した(5 章)。CX17-1 は契約の読みが要り、ユーザーの番(勧め (b))。
- **持ち込みの G の項**(6 章): J-7397 の安全の穴は閉じた(試用と見張りは予算が描かせた描きだけを数える。層の描きも統合の継ぎ目で、J-7574)。J-7355 の重み 6/12/4 と J-7430 の尺度ごとの枠は勧めで決めた。J-7313(層の窓の効果も利用者のシェーダで)、J-7431(落ちたフレームの後の待ちの塗り。本当の誤りだった)、J-7335、4.8 の既定の段、J-7429、J-7416 の安全の半分、J-7422 の e2e、断ったシェーダの fallback の e2e、検査を手で止めた L2、断りの道の表、J-7187 の追い、G1/G4 の境は済み。R へ: J-7416 の段 4 の写しの UI の部分、J-7422 の kokewm-core の GPU 試験、項 8 の e2e を見分けるもの(J-7563)。
- **確かめ手が見つけて直したもの**(8 章): CS は呼びの後に残る期限(J-7456)、SHD は写しのパイプラインの断りと待つ写しの隔離(J-7517、J-7518)、APP は AU-8 の上限で 2 つの出力が溜めを奪い合う回帰(J-7555。統合で入れた)、GPU は J-7397 × J-7313 の継ぎ目(J-7487。統合で直した)。
- **統合**: 衝突は 2 か所(SHD の `declared.rs` の `reread_copies` と docs/writing-shaders.md の 8 章)で、両側を残して結んだ。どの鎖も直さなかったもの: J-7397 × J-7313 の継ぎ目(J-7574)、CX15-1 の子の側(J-7575)。確かめ手の AU-8 の直しと GPU の 3 本の試験を入れた(J-7576、J-7577)。
- **ユーザーの決め**: どの直しもユーザーの決め、段 3 の凍った面、段 4 の契約の wire と意味を変えない(9 章)。ユーザーに見せる点: CX17-1、ホットリロードの 64 の壁(J-7498)、壁時計だけの `COMPILE_BUDGET`(AU-3)、AU-10 の試用の広げ、J-7562(いつも断られるシェーダの印)、勧めで決めた項。
- **門**(10 章): 最後の木の門は緑(`check.sh` 7,697 passed、0 failed、37 ignored、`check-cs.sh` 1,488/1,488、GPU の `--tier full -p koke-gpu -p koke-render -p kokewm-core` は 6,440/6,440 と重い 1/1、`KOKEWM_SHELL_SOAK_SECS=600 --tier full -p kokewm` は 819/819 と重い 16/16(600 秒の soak を含む)。指紋は前、間、後で unchanged。回し直しなし)。**CP-M7-5 は閉じる**(12 章)。
- **次**: F、S12、R(m7-plan 6 章)。ユーザーの M7 の版への乗り換え(11 章の勧め)。

## 1. 束の記録

| 束 | 中身(範囲 `196e627a..df4165e9`) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX14 | TRUST: 検査の子と親(`KC/app/shaders/` の checker、child、run_child、tools、tool_paths、limits、source、protocol、recheck、reason)、kokewm の main の子の入口、`KG/spirv_bounds*`、`KG/spirv_iface.rs`、`KR/validated_spirv.rs`、`tests/check_spirv.rs` | gpt-6.1-sol、medium、fast、read-only | 171,652 | 1 / 4 / 1 | 0 / 0 / 3 | 3 / 0 / 3 |
| CX15 | GPU: 共通の予算、`UserWatch` と `Pass::User`、描きの道(`DrawOp::User`、binding 1、網、層)、UI の塗り(`KR/user_fill.rs`、`KC/app/ui/paint/fills.rs`)、時刻の印 | 同上 | 194,811 | 1 / 3 / 0 | 1 / 0 / 3 | 4 / 0 / 0 |
| CX16 | LOST: helper(`pipeline_helper`、`pipeline_run`、`pipeline_maker`)、blob と置き場、`COMPILE_BUDGET`、`KR/user_pipelines.rs`、デバイスの作り直し | 同上 | 190,214 | 1 / 6 / 1 | 0 / 0 / 7 | 7 / 0 / 1 |
| CX17 | STATE: シェーダの状態(`state.rs`、`declared.rs`)、写し、試用、kokectl、G1/G4 の境 | 同上 | 172,595 | 1 / 4 / 0 | 0 / 1 / 4 | 5 / 0 / 0 |
| CX18 | CS: 契約(シェーダのメッセージ)、koke-policy、SDK の `Shaders`(`FromGlsl`、`FromSpirv`、`Fill`)、ホスト、見本 | 同上 | 145,973 | 0 / 3 / 1 | 0 / 0 / 3 | 3 / 0 / 1 |
| AU | 監査(Codex でない): 既定のパッケージで M7 の版へ移るとき、と利用者が初めてシェーダを書くときの普段使い | — | — | 0 / 1 / 14 | 0 / 0 / 15 | 9 / 5 / 1 |

- 仕分けは束ごとの仕分け役が、引かれた行を df4165e9 の木(`target/wt-cp-m7-5`)で読み直して確かめた(読むだけ)。重複は持ち込みの G の項と付録 A の「G の 1 回目の段 1 の開いた点」から「G の 2 回目の開いた点」に照らした。Codex の指摘で既知の項と重なったのは CX15-4 の試用の側(J-7397 と同じ根)と CX17-2(J-7399 と同じ根、違う害)。
- 監査の重複: AU-1 = CX18-1、AU-11 = J-7363 (2)、AU-12 = J-7400、AU-13 = J-7430、AU-14 = J-7397。
- docs/ は持ち主の表にない。仕分けは docs/writing-shaders.md の直しを、SDK の使い方なら CS、断りと置き場の意味なら SHD に割った。

## 2. Codex の回し方

- 形(束ごと。台本 `m7-cp5`): `scripts/capped.sh --mem 4G --timeout 5400 -- codex exec --skip-git-repo-check --sandbox read-only --cd <読むだけの作業木> -m gpt-6.1-sol -c 'service_tier="fast"' "<求め>" < /dev/null > <束>.md 2> <束>.err; echo "codex exit $?" > <束>.exit`(背景で切り離し、PID を `<束>.pid` に)。モデルは gpt-6.1-sol(CP-M7-4 と同じ。指揮の選び (d)、J-7573)、reasoning effort は medium(`.err` の頭)、sandbox は read-only。`.err` にはローカルの MCP の口の接続の失敗の行があるが、答えには響いていない。使いの上限には当たっていない。
- 求め(`<束>.request.txt`)には束の名、対象のパス、特に見てほしい点、範囲(`git diff 196e627a..df4165e9 -- <パス>` とその周り)、設計の文書(m7-plan 4.7、4.8、6 章、凍結の表 1.5、2–3 章、ADR-014、ADR-020、ADR-021、ADR-027、ADR-032、judgment-log 111–112 章と付録 A)、ユーザーの決めの一覧、既知の開いた点(重ねて指摘しなくてよい)、重さの言葉、性能の際は指摘しない(J-6105)、「読むだけで何も動かさない、ほかのモデルを起こさない」を入れた。
- 作業木: `target/wt-cp-m7-5`(df4165e9、clean。仕分けと監査の間は変えず、この統合で消した)。
- 監査 AU は Codex でなく、同じ木を読むだけの監査役 1 人(ビルド、試験、実行なし)。観点は「ユーザーは m3 の c9698c24 から入れた kokeWM を毎日使い、次にシェーダを宣言しない既定のパッケージで M7 のビルドを入れる。そのとき変わるもの、そして初めてシェーダを書いて試すときに見えるものと崩れうるもの」。

## 3. 束ごとの仕分けの表

表は仕分けの表(`CX*.triage.md`)を短くしたもの。行の場所は仕分けの時の木(df4165e9)のもので、直しで動いたものがある。直しと判断の ID は 5 章。重さは cp-m6-r-review の 2 章の規則(65 章の J-3536)。

### 3.1 束 CX14(信頼の境)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX14-1 | critical | minor | 取り下げ | `kokewm --make-pipeline` を直に起こすと spirv-val を通っていない語がドライバに届く、という主張。製品の道の helper は検べた語だけを受け、直に起こせるのは同じ uid の者でドライバに自分で届くので境を越えない。`validated_spirv.rs` の doc の「唯一の呼び手」は文字どおりには違う(J-7187 の言葉として SHD が正した) | `KC/app/shaders/pipelines.rs:407-411`、`pipeline_maker.rs:205`、`KR/validated_spirv.rs:46-49` | GPU |
| CX14-2 | major | minor(下げた) | 確か | kokeWM が SIGKILL か abort で死ぬと、検査の子と helper の 2 秒の壁、RSS 1 GiB と 20 秒の見張りが止まる(PDEATHSIG なし)。子は CPU の上限で終わり、helper は CPU 11 秒で止まるが記憶は縛られない。セッションはもう失われているので下げた | `run_child.rs:143-147`、`:213-223`、`pipeline_helper.rs:72-82` | SHD |
| CX14-3 | major | minor(下げた) | 確か | 子を刈った後は群を殺さないので、子が道具の途中で死ぬと道具が残る(SIGPIPE か CPU 1 秒で終わる。最悪 1–2 秒の CPU) | `run_child.rs:131-141`、`:199-223` | SHD |
| CX14-4 | major | minor(下げた) | 確か | `spirv_bounds::Module::count` は import × ext-inst を 2 乗で走り(`Vec` の `contains`)、4,096 は数えた後に見る。嘘をつく子だけが届き、検査の worker のスレッドの上(主のループでない) | `KG/spirv_bounds.rs:607-646`、`:339-344` | GPU |
| CX14-5 | major | minor | 取り下げ | `tests/check_spirv.rs` の待ちに上限がない。製品の期限、殺し、群の片づけ、刈り、出力の上限は単体と e2e が縛り、止まる子は capped.sh の期限で落ちる | `tests/check_spirv.rs` | SHD |
| CX14-6 | minor | minor | 取り下げ | 子、道具、helper に RLIMIT_NOFILE がない。fd の数を増やす入力がない(子の道具は 1 つずつ、Codex も認めた) | — | SHD |

### 3.2 束 CX15(GPU の時間と隔離)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX15-1 | critical | critical | 確か | 検査を通ったシェーダが実行時に範囲の外を読む: `texelFetch` は sample として数えるだけで座標を縛らず、デバイスは robustImageAccess も pipeline robustness も有効にせず、CLAMP_TO_EDGE は整数の fetch に効かない。実行時の添字の push と Function/Private の配列も縛られない(spirv-val は範囲を証さない)。悪いシェーダから Vulkan の未定義の振る舞いに届く | `KG/spirv_bounds.rs:486-492`、`KG/device/open.rs:415-446`、`KG/pipeline.rs:293-297`、`KC/app/shaders/pipeline_helper.rs:151` | GPU(子の側は SHD) |
| CX15-2 | major | minor(下げた) | 確か | 網の利用者の描きは制御点の外枠の面積で数え、網が自分に折れる重なりを数えない(裏の面を除かないので折れは何度も塗る)。重なりは縛られ(双三次で約 18 倍まで、ふつうの揺れで 2 倍未満)、2 ms の見張りが後ろを守る | `KR/plan/user.rs:166-193`、`KR/ops/mesh.rs:194-210`、`KG/pipeline.rs:479-482` | GPU |
| CX15-3 | major | minor(下げた) | 確か | 時刻の印 64(J-7359)は 1 つの submission の使う数を縛らず、63 を越えるとその submission の時間を全部捨てる。ガラスが多いと利用者の時間も Unknown になり、`UserWatch` は Unknown を数えないので続く越えを戻さない(約 28 以上のガラスの窓) | `KG/device/timestamps.rs:19-22`、`:131-145`、`KR/frame.rs:748-790` | GPU |
| CX15-4 | major | minor(下げた) | 確か | 出力 A のフレームが共通の予算で断った UI の塗りは待ちに残り、出力 B の次の `finish_with` が描くが、時間は B の `PassTimes::user` に入り B の `EffectUses.shaders` にない(誰にも帰さないか、B のほかのシェーダを戻す)。試用の側は J-7397 と同じ根 | `KR/frame.rs:333-347`、`KC/app/ui/paint/frames.rs:219-237`、`KC/app/effects.rs:385-391` | APP |

### 3.3 束 CX16(ロストと blob)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX16-1 | critical | minor(下げた) | 確か | blob の一時ファイルは決まった名(`<鍵>.tmp`)で `File::create`(リンクを辿り切り詰める)、`COMPILE_BUDGET` の記録の `fs::write` も同じ。状態ディレクトリに同じ uid で手を入れる要があり、特権の境を越えない | `pipeline_store.rs:277-283`、`compile_budget.rs:45-55` | SHD |
| CX16-2 | major | minor(下げた) | 確か | `PipelineStore::get` は型と大きさを見る前に blob を丸ごと読む。大きいか疎か FIFO に替えたファイルで maker のスレッドが限りなく取るか止まる | `pipeline_store.rs:135-149` | SHD |
| CX16-3 | major | minor(下げた) | 確か | 64 MiB の記憶の上限は実の記憶を縛らない: `ShaderPipelines::blobs` が置き場の LRU が追い出した blob の `Arc` も持つ(数十 MB) | `pipeline_store.rs:206-232`、`pipelines.rs:352-357` | SHD |
| CX16-4 | major | major | 取り下げ | worker の作りの `VK_ERROR_DEVICE_LOST` が覚える `DRIVER` になる、という主張。vk.xml はそれらの関数の誤りに DEVICE_LOST を挙げない。作りの途中のロストは門と adopt の断りで扱う(J-7255、J-7286) | `KG/pipeline/build.rs:85-105` | GPU |
| CX16-5 | major | minor(下げた) | 確か | 鍵を忘れて古い作りの Done の前に頼み直すと、古い結果が新しい Building の slot に合い採られる(J-7304 の約束を破る)。入力は同じで、違う結果は一時の失敗だけ | `KR/user_pipelines.rs:270-299` | GPU |
| CX16-6 | major | minor(下げた) | 確か | `PipelineMaker` の Drop は helper を止めた後も主のスレッドで worker を join し、置き場のディスクの I/O で止まりうる | `pipeline_maker.rs:143-155`、`pipelines.rs:423-438` | SHD |
| CX16-7 | major | minor(下げた) | 確か | `COMPILE_BUDGET` の記録に数の上限も刈りもない(起動をまたいで増える) | `compile_budget.rs:45-55` | SHD |
| CX16-8 | minor | minor | 確か | blob の書きは同時、片づけ、耐久を扱わない(2 つのプロセスが同じ `.tmp`、失敗した `.tmp` は刈られない、rename の後にディレクトリを sync しない) | `pipeline_store.rs:255-283` | SHD |

### 3.4 束 CX17(シェーダの状態、写し、試用、kokectl、G1/G4 の境)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX17-1 | critical | major(下げた) | 確か(ユーザーの番) | 1 つの接続で断った鍵が上限なく溜まる(`past_store` は断った鍵を数えず、断りは log とともに接続と `states.declared` に残り、`bound` は今の接続の鍵を追い出さない)。壊れたか敵意のあるポリシーだけが届く | `declared.rs:559-576`、`:287-357`、`state.rs:220-246` | SHD |
| CX17-2 | major | minor(下げた) | 確か | 渡しの間(か見放しの後)に検べを通ったシェーダが `readied` を立て、`declared_copy_changed` が凍った書きを消して kokeWM 自身の空の宣言を写しの今の段に書く(J-7399 と同じ根、違う害) | `KC/app/policy/shaders.rs:101-109`、`declared_copy.rs:433-488` | APP |
| CX17-3 | major | minor(下げた) | 確か | 写しの書き手は段を決める前に `shaders.bin` を job のシェーダで替える。段が大きすぎるか書きが落ちると、残る段が消えたシェーダを名指し、次の起動でその効果は fallback | `KC/app/declared_copy/writer.rs:147-212` | APP |
| CX17-4 | major | minor(下げた) | 確か | セッションの溜めの追い出し(J-7315)は今の接続の鍵だけを守り、写しのシェーダの語が追い出されうる(効果は fallback のまま、kokectl は checking、次の書きで落ちる) | `state.rs:175-238`、`declared.rs:379-428` | SHD |
| CX17-5 | major | minor(下げた) | 確か | 隔離の解き(`kokectl effects reset`)で検査の待ちが満ちていると、鍵を黙って表から消す(ホストに告げず、効果は再接続まで fallback、後の名指しは `UNKNOWN_SHADER`) | `declared.rs:583-649` | SHD |

### 3.5 束 CX18(契約と C#)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX18-1 | major | minor(下げた) | 確か | 入口の `Shader.FromGlsl` はホストの 1 秒の起動の見張りの下で helper(CPU 5 秒、壁 10 秒)を待つので、1 秒を越えるコンパイルは hang とされ、源を脇へ置き FailFast(文書の「前の世代が続く」にならない) | `CS/Koke.Policy.Host/GenerationalPolicy.cs:263`、`Watchdog.cs:24`、`PolicyHost.cs:202-216`、`GlslCompiler.cs:39-45` | CS |
| CX18-2 | major | minor(下げた) | 確か | helper の壁時計は glslc のプロセスだけを縛り、終わった後に子が管を握ると読みと `input.Wait()` が限りなく待つ(`OneAtATime` を持ったまま)。本物の glslc は fork しない | `GlslCompiler.cs:108-149` | CS |
| CX18-3 | major | minor | 取り下げ | glslc の診断が例外と log に出て源が漏れる、という主張。書き手自身の診断を log に出すのは Roslyn と同じ前からの設計(J-7135、凍結の表 1.5「log と editor のため」) | `GenerationFeed.cs:151-153` | CS |
| CX18-4 | minor | minor | 確か | デコレーションの `Shader.Fill` だけでシェーダを使うポリシーは `ShaderSet.Handle` を登録せず、`ShaderRejected` と SHADER の断りが SDK の log に出ない | `CS/Koke.Policy.Sdk/PolicyBuilder.cs:606-627` | CS |

## 4. 監査 AU(利用者のシェーダの普段使い)

| ID | 重さ | 判定 | ユーザーの決め | 持ち主 | 要約 | 行き先 |
|---|---|---|---|---|---|---|
| AU-1 | minor(major から) | 重複(CX18-1) | いいえ | CS | 入口の `FromGlsl` が 1 秒の起動の見張りの下で待つ。Build や handler の中では 100 ms の見張り | CX18-1 の直し(J-7445–J-7447)と文書 |
| AU-2 | minor | 確か | 数え方はユーザー | SHD | ホットリロードの編集ごとに接続に新しい鍵が足され、64 の受けた版の後は新しい編集が `BUDGET`(効果は `UNKNOWN_SHADER`)。文書は BUDGET を「次の世代に送り直せば」と言っていた | 文書(J-7513)、数え方はユーザーの番(J-7498) |
| AU-3 | minor | 確か | セッションだけにするのはユーザー | SHD | 壁時計の 20 秒だけを越えた(負荷で CPU が足りない)helper も `COMPILE_BUDGET` をディスクに残し、消す道がなかった | 文書と名なしの `kokectl effects reset` が記録を消す(J-7514) |
| AU-4 | minor | 確か | いいえ | APP | 試用の印が使えないとき利用者のシェーダは描かれないのに、kokectl は「ready, pipeline built, trial untried」 | `off (not drawn)` と頭の行(J-7547) |
| AU-5 | minor | 確か | いいえ | CS | 文書の例 `File.ReadAllText("wave.frag")` はホストの今のディレクトリ(ふつう $HOME)で解かれる | 文書(J-7452) |
| AU-6 | minor | 確か | いいえ | APP | シェーダのあるセッションで、ポリシーの wake のたびに Ready のシェーダの語を新しい `Arc` に写す(32 MiB で縛られる) | `reads_source`(J-7548) |
| AU-7 | minor | 確か | いいえ | SHD | 新しい鍵の初めの描きの試用の印の fsync が主のループの上(重い書き戻しで数百 ms) | 性能の際として記録(J-7515) |
| AU-8 | minor | 確か | いいえ | APP | UI の塗りの溜めは効果の層と同じ 1 GiB の池から借り、自分の上限がない | 256 MiB の上限(J-7549、J-7550)、確かめ手の回帰の直し(J-7555、J-7556、J-7576) |
| AU-9 | minor | 確か | いいえ | CS | GLSL の helper の header の一時ディレクトリを消さず、作れなければ `Lazy` が例外を覚え、`FromGlsl` は再起動まで投げ続ける | コンパイルごとの `mkdtemp`(J-7451) |
| AU-10 | minor | 確か | 試用の広げはユーザー | SHD | 試しを通った後にデバイスを落とすシェーダは隔離されず、3 回のロストで kokeWM が終わり、次の起動で写しの同じシェーダが描く | CX15-1 を先に直し(J-7473、J-7575)、戻し方を文書に(J-7578)。直前の submission のシェーダを隔離するのは ADR-027 決定 13 の広げ |
| AU-11 | minor | 重複(J-7363 (2)) | — | SHD | M6 へ戻すと M7 の `user-` の記録の行を壊れと言う | なし |
| AU-12 | minor | 重複(J-7400) | ユーザー(受けた) | SHD | 初めの描きから約 10 秒の内のきれいなログアウトで次の起動が隔離 | 勧めで受けた(J-7572) |
| AU-13 | minor | 重複(J-7430) | ユーザー(勧めで決めた) | APP | 尺度の違う 2 つの出力の塗りの溜め | 尺度ごとの枠(J-7530) |
| AU-14 | minor | 重複(J-7397) | — | GPU | 予算がいつも後に回す重いシェーダが描かずに試しを通る | J-7524 |
| AU-15 | minor | 取り下げ | — | SHD | ユーザーのセッションで `NO_TOOLS`。GDM の PATH は /usr/bin を含み spirv-tools は入っている | なし |

## 5. 指摘ごとの直しと記録

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CX14-2 | `spawned.rs` が検査の子と helper を kokeWM と一緒に死なせる(親の死の信号と、親の pid の環境の照らしで親が先に死んだ競りも閉じる)。実のバイナリで親を殺す `tests/parent_death.rs` | J-7504 |
| CX14-3 | 子か helper が終わったら、刈る前に(pid がまだ自分のもののうちに)その群を殺す(共有の `Spawned`) | J-7505 |
| CX14-4 | `count` は 4,096 命令を越える module ですぐ返し、GLSL.std.450 の import の組を `HashSet` に。40k 命令の post は 1.76 秒から 50 ms の内 | J-7472 |
| CX15-1 | **像**: 利用者のパイプラインだけに `VK_EXT_pipeline_robustness` の robustImageAccess2(なければ robustImageAccess)をパイプラインごとに。どちらもない機械は利用者のパイプラインを断り(`Driver`、効果は fallback)、組み込みのパイプラインは変わらない。robustness はパイプラインの鍵に入る(前の blob は 1 回作り直し)。**添字**(統合): 子の R2S に `--graphics-robust-access`(実行時の添字を `SClamp`/`UClamp` で範囲に)。この機械の Arc はパイプラインごとの robustImageAccess2 を持つ(GPU の門) | J-7473–J-7477、J-7575 |
| CX15-2 | 網の面積は max(前の外枠の面積, 格子の各枡の外枠の和)、枡の中の折れは 2 回数える。平らな網は前のまま | J-7480、J-7481 |
| CX15-3 | koke-gpu の `Marks` に予約と exact の区(利用者のシェーダを描きうる submission で 17)。印があふれても利用者の時間は残る | J-7478、J-7479、J-7486 |
| CX15-4 | 待ちの塗りの時間と使いは描いた出力へ(`asked` の表)。見張りか試用が鍵を戻すと待ちの塗りも取り消す | J-7544–J-7546、J-7560 |
| CX16-1、CX16-8 | 自分の名の新しい一時ファイルにリンクを辿らず書き、失敗で消し、rename の後にディレクトリを sync、古い一時ファイルを刈る。`COMPILE_BUDGET` の記録も新しく作るだけ | J-7506、J-7516 |
| CX16-2 | 普通のファイルで上限の内のときだけ読み、FIFO を待たない | J-7507 |
| CX16-3 | 世代の表が受けたら主のスレッドは blob の写しを放す | J-7508 |
| CX16-5 | job の id で、slot と合わない結果は報告せず返す | J-7482 |
| CX16-6 | maker の Drop は helper を殺し、スレッドを高々 200 ms 待つ | J-7509 |
| CX16-7 | `COMPILE_BUDGET` の記録は高々 4,096(古い順に刈る) | J-7510 |
| CX17-1 | **直していない(ユーザーの番)**。全部を縛るには凍結の表 1.5 の BUDGET の行に条件(勧め (b): 接続の知る鍵を断りも含めて 1,024 に、越えた新しい鍵は `DeclarationsRefused(SHADER, BUDGET)`)。壊れたか敵意のあるポリシーだけが届き、既定のパッケージは届かない | J-7499 |
| CX17-2 | `take_readied` はいつも呼び、写しの変えはホストが話すときだけ(`set_built_pipelines` も) | J-7542、J-7552 |
| CX17-3 | シェーダのファイルは job のシェーダとディスクに残る段が名指すシェーダの和。和が 128 を越えるときは古いファイルを保つ(記録の際) | J-7543、J-7553、J-7565 |
| CX17-4 | 写しの Ready のシェーダは自分の検べた語を持つ(持ち込みの J-7188/J-7189 の見直しで先に直した)。確かめ手が写しのパイプラインの断りの回帰を直した | J-7493、J-7511、J-7517、J-7519 |
| CX17-5 | 待ちが満ちていれば解いた鍵は待つ(忘れず、後で BUDGET を告げない) | J-7512 |
| CX18-1 | ホストが見張る呼びの残りの時間を SDK の internal な `CallDeadline` で運び、GLSL の helper はその残り − 100 ms と 10 秒の小さい方で、時間がなければ `LimitHit`。入口の重いコンパイルは「読み込めない」で前の世代が続く(hang でない)。確かめ手が呼びの後に残る期限を直した | J-7445–J-7447、J-7456 |
| CX18-2 | `setsid --wait prlimit … -- glslc`、時間切れで `kill(-pgid, SIGKILL)`、`LimitHit`。setsid は util-linux(prlimit と同じ包み)の新しい実行の依存 | J-7448–J-7450 |
| CX18-4 | 段 4 以上ではいつも `ShaderSet` と log の handler を登録 | J-7453 |
| AU-2 | 文書: 受けた版はどれも接続の 64 に数え、`kokectl policy restart` で空く。数え方はユーザーの番 | J-7513、J-7498 |
| AU-3 | 文書(記録の場所)と、名なしの `kokectl effects reset` が記録を消す。壁時計だけの越えをセッションだけにするのはユーザーの番 | J-7514 |
| AU-4 | 印が使えないときの kokectl の `off (not drawn)` と頭の行 | J-7547 |
| AU-5 | 文書: 例を C# の生の文字列に、入口の `FromGlsl` は 1 秒の起動に数える、多いときは `FromSpirv` | J-7452 |
| AU-6 | 写しの書きが要るときだけ `copies()` の語を作る | J-7548 |
| AU-7 | 性能の際として記録(J-6105) | J-7515 |
| AU-8 | 塗りの溜めの和の上限 256 MiB、最も前に塗った溜めから捨てる。確かめ手の回帰の直し(2 つの出力が奪い合わない、1 つで上限を越えるものはすぐ断る)を統合で入れた | J-7549、J-7550、J-7555、J-7556、J-7576 |
| AU-9 | コンパイルごとの 0700 の `mkdtemp`、作れなければそのコンパイルだけ `LimitHit` | J-7451 |
| AU-10 | CX15-1 を両側で直した。戻し方(ポリシーからシェーダを除き `<state>/declared/shaders.bin` を消す)を docs/writing-shaders.md 8 章に。試用の規則を広げるのはユーザーの番 | J-7578 |
| 重複と取り下げ | AU-1 は CX18-1 で、AU-12 と AU-13 は勧めで決めた項で、AU-14 は J-7397 で。AU-11 は記録の J-7363 (2)。取り下げの CX14-1(doc の言葉は J-7492 で正した)、CX14-5、CX14-6、CX16-4、CX18-3(ユーザーへの問いの候補: 書き手の診断を log に出さないか)、AU-15 | — |

## 6. 持ち込みの G の項(付録 A の「G の 2 回目の開いた点」と前の回)

| 点 | どうしたか | 判断 |
|---|---|---|
| J-7397、J-7377、J-7432(APP。安全の限りの穴: 予算が断った描きも試用の「使った」に) | 閉じた。koke-render が `Encoded::user_drawn`(予算が通し画素を塗った効果の描きと、判定が Draw の塗り)を返し、`VkRenderer::take_user_drawn` と `UserDrawView` と `FrameOutcome::Queued.user_drawn` を経て tty、nested、headless の `effects_submitted` へ。試用の初めの使いと見張りの帰属はそれだけで数える(印は慎重に受け入れの時のまま)。層の描きは統合の継ぎ目で同じ一覧に入れた。いつも断られるシェーダは試しを通らず、次の起動で隔離される(J-7562。開いたまま) | J-7524–J-7529、J-7558、J-7574 |
| J-7416(APP。段 4 の写しの UI の部分と M6 のファイルに書かない規則) | 安全の半分: シェーダの塗りを持つ UI の段は M6 のファイルを書き換えない(M6 へ戻すとその前の段)。段 4 の写しのファイルの UI の部分は R | J-7536 |
| J-7429(APP。binding 1 の塗りが続くリサイズで消える) | 直した: テクスチャは各辺 64 px ごとに切り上げ、越えたフレームは入る分を伸ばして描く | J-7532 |
| J-7431(GPU。submit の失敗の後のフレームでない submission が待った塗りを落とす) | 本当の誤りだった(赤の L3)。フレームでない submission は判定を戻し、`encode_scene` は待った塗りを記録しない | J-7464 |
| J-7422(APP。塗りの製品の道の試験) | e2e `nested_user_shader_fills_a_decoration`(ホストの写しで飾りがマゼンタ)。kokewm-core の製品の道の GPU 試験は R | J-7537 |
| J-7313(GPU。窓の効果の層の利用者の描き) | 曲げた窓とオフスクリーンの層の上でも利用者のパイプラインで描く(binding 1 は透明、予算はその層を記録するフレームの、時間は `Pass::User`)。フレームでない submission とスナップショットとサムネイルは fallback。一度断られた層は描き直すまで fallback のまま(J-7488。記録) | J-7465–J-7471、J-7488 |
| 4.8 の既定の段の条件(APP) | 写しはパイプラインをこの機械で 1 度作ったシェーダだけを持ち、写しが持たないシェーダを名指す効果は既定の段から外す | J-7535、J-7566 |
| J-7335(APP。見放しの後の既定の段) | 見放しの後も起動し直しと同じく描く(検べた鍵はすぐ写しに。SHD の写しの直しと統合で結んだ) | J-7533、J-7567 |
| 断ったシェーダの fallback の画素の e2e(APP) | 開きの e2e が断ったシェーダの効果の窓は白くマゼンタにならないことを見る。確かめ手が、その窓は solid のパイプラインの前に開くので見分けないと記録(並べ替えは R) | J-7538、J-7563 |
| J-7430(APP。ユーザーの番を勧めで) | 溜めは(窓、ノード、尺度)ごとの枠。wire と凍結の表 1.5 の意味は変えない(ADR-032 の注) | J-7530、J-7531、J-7572 |
| J-7355(GPU。ユーザーの番を勧めで) | 重みを `Determinant` 6、行列 × 行列 12、行列 × ベクトル 4(逆 16 と外積 4 はそのまま)。前に通った行列の重いシェーダが `LIMIT` になりうる | J-7461–J-7463、J-7572 |
| 検査を手で止めた L2(SHD。m7-plan の観点) | 実の止まった子で、ループの呼びが待たず、最後の接続の鍵だけが告げられ、何も残らないことを見た。誤りなし | J-7491 |
| 断りの道の表(SHD) | freeze 1.5 のどの理由も製品のコードで鍵に届き、送り直しは「覚える」の列どおり。誤りなし | J-7501 |
| J-7187、J-7188、J-7189 の見直し(SHD) | J-7187: critical なし(製品の呼び手は 3 つ、どれも検べた語)。J-7188/J-7189: 写しの 3 つの誤りを直した(溜めの上限、待ちのあふれ、一時の失敗)。子が道具を起こせない場合は記録 | J-7492–J-7497、J-7517、J-7518、J-7522 |
| G1/G4 の境(SHD。CX3-13) | 依存は 1 方向。`Wake` を `shaders/mod.rs` へ | J-7502 |
| J-7134、J-7269/J-7290(ユーザーの番を勧めで) | m7-plan の G2 の文(100,000 回の見本は helper を通り、きれいな誤りは前処理の爆弾と壁時計)と G4 の L3 の文(重みの内で最も重い mat215 を下げた上限で `COMPILE_BUDGET`)を直した | J-7572 |

## 7. m7-plan の観点

- **信頼の境**: 子の判定と返した語の hash(親の検べ直しは語の SHA-256 を計り直して子の hash と合わせ、写しの読み直しは写しの hash も。J-7492、J-7522)、unsafe の 1 か所(`ValidatedSpirv::new` の製品の呼び手は 3 つ、`CheckedShader` の作りは検べ直しだけ。koke-render の doc の言葉を正した)、型の走査の総量(CX14-4 の 2 乗の走査を直した)、上限(子と helper は kokeWM と一緒に死に、群を殺してから刈る。CX14-2、CX14-3。SDK の glslc は呼びの残りの時間と setsid の群で縛る。CX18-1、CX18-2)、断りの道の表(J-7501)。実行時の範囲の外の読みは像と添字の両側で縛った(CX15-1)。
- **GPU の時間と隔離**: 共通の予算は層の描き(J-7313)と折れた網(CX15-2)も数え、試用と見張りは予算が描かせたものだけを数える(J-7397、層も J-7574)。印のあふれで見張りが盲にならない(CX15-3)。待ちの塗りは描いた出力に帰す(CX15-4)。塗りの溜めに自分の上限(AU-8)。
- **ロストと blob**: 作りの途中のロストは前の門のまま(CX16-4 は取り下げ)。blob の読み書きを縛り(CX16-1、CX16-2、CX16-8)、記憶を放し(CX16-3)、古い結果を採らず(CX16-5)、maker の Drop は限りのある待ち(CX16-6)、`COMPILE_BUDGET` の記録に上限(CX16-7)。
- **シェーダの状態**: 検査を手で止めた L2(J-7491)は緑。写しのシェーダの溜め、待ち、一時の失敗、隔離の解きの待ち(J-7493–J-7495、CX17-5)、確かめ手の 2 つの直し(J-7517、J-7518)。1 つの接続の断った鍵の数(CX17-1)とホットリロードの 64 の壁(J-7498)はユーザーの番。
- **G1/G4 の境(CX3-13)**: 依存は 1 方向で、中への手は `Wake` だけ(移した。J-7502)。Codex も誤りなしと言った。

## 8. 確かめ手が見つけたもの

- **CS**: CX18-1 の期限は `AsyncLocal` の写しで、見張りの呼びが始めた task か timer にも呼びの後まで残り、その中の `FromGlsl` はすぐ `LimitHit` だった。呼びごとの共有の Call を Dispose で終わりにし、終わった呼びを飛ばす(J-7456)。逆らう試験 6 本を残した(J-7457)。記録だけ: glslc の log がホストの log に出る(J-7459)、`#include` の絶対パス(J-7460)。
- **GPU**: 誤りなし(14 の筋書き)。J-7397 × J-7313 の継ぎ目(層の描きが `Encoded::user_drawn` に入らない。J-7487)は統合で直した(J-7574)。記録だけ: 一度断られた層の fallback が残る(J-7488)、CX15-3 の予約の下の畳んだ印の名(J-7489)。足した 3 本の試験は統合で入れた(J-7577)。
- **SHD**: 2 つの誤りを直した: J-7493 の後、接続も宣言する写しのシェーダのパイプラインが断られても写しに残った(回帰。J-7517)、待っている写しのシェーダが隔離されても読み直された(J-7518)。記録だけ: 写しのシェーダが持つ記憶は約 120 MiB まで(J-7519)、`copies_retry` の間の見え方(J-7520)、`COMPILE_BUDGET` の記録の道に置いたリンク(J-7521)。
- **APP**: 組めず読みだけ。AU-8 の上限で 2 つの出力が溜めを奪い合う回帰(フレームごとに大きなテクスチャを作り、どちらの塗りも出ず、フレームを頼み続ける。J-7555)と、1 つで上限を越えるテクスチャ(J-7556)の赤と直しを残し、統合で入れた(J-7576)。開いたまま: いつも断られる塗りがフレームを頼み続ける(J-7561。G6 から)、いつも断られるシェーダの印(J-7562。J-7400 の広げ)、項 8 の e2e が見分けない(J-7563。R)。記録だけ: J-7559、J-7564–J-7567。

## 9. ユーザーの決め

- どの直しもユーザーの決め(C# が宣言し Rust が評価、毎フレームの往復なし、既定のパッケージと写しと非常用、デコレーションだけ、効果 → 物理 → 概観 → シェーダの順、利用者のシェーダは M4 の後に検査の後ろで)を変えない。段 3 の凍った面と段 4 の契約の wire と意味(凍結の表、`policy.proto`)も変えない(J-7430 の枠は 1.5 の鍵の下の形で、1.5 は「1 つの枠」と言わない。J-7531。子の R2S の足しの pass は 1.5 の上限と理由を変えない。J-7575)。Smithay の patch もダウンロードもない。
- **勧めで決めた項**(指揮の選び (c)、J-7572。ユーザーが覆せる): J-7430(尺度ごとの枠)、J-7355(重み 6/12/4)、J-7398、J-7400、J-7408(今のまま受ける)、J-7266–J-7268/J-7283(helper の上限)、J-7262/J-7284(blob の上限)、J-7238(色の適応なし、知っている点)、J-7163(子の AS 256 MiB)、J-7158(J-7355 で置き換え)、J-7269/J-7290 と J-7134(計画の文を直した)。
- **ユーザーに見せる点**(どれも CP-M7-5 を止めない):
  1. **CX17-1**(major): 1 つの接続で断った鍵の数に上限がない(壊れたか敵意のあるポリシーだけが届く)。全部を縛るには凍結の表 1.5 の BUDGET の行に条件を足す。勧め (b): 接続の知る鍵を断りも含めて 1,024 に、越えた新しい鍵は `DeclarationsRefused(SHADER, BUDGET)`(J-7499)。
  2. **ホットリロードの 64 の壁**(J-7498、AU-2): 保存ごとに受けた版が接続の 64 に数えられ、約 64 回の編集の後は新しい版が断られる(`kokectl policy restart` で空く。文書に書いた)。勧め: 今の宣言が名指す鍵とまだ検べている鍵だけ数え、`ResetDeclarations` でほかを忘れる(日付の凍結の注)。
  3. **壁時計だけの `COMPILE_BUDGET`**(AU-3): 機械が忙しく helper が 20 秒の壁だけを越えても、そのシェーダは起動をまたいで断られる(名なしの `kokectl effects reset` で消える)。セッションの間だけにするのは断りの表の変更。勧め: 今のまま(reset で足りる)。
  4. **AU-10**: 試しを通った後にデバイスを落とすシェーダは隔離されない。CX15-1 を直し、戻し方を文書に書いた。直前の submission のシェーダも隔離するのは ADR-027 決定 13 の広げ。勧め: 今は文書と CX15-1 だけ。
  5. **J-7562**(J-7400 の続き): いつも予算に断られるシェーダは印を持ったまま試しを通らず、次の起動で隔離される。勧め: きれいな終わりで使わなかった試しの印を消す(SHD か R)。
  6. **CX18-3 の取り下げ**: ポリシーの書き手自身の診断(Roslyn と glslc)をふつうの log に出す前からの設計を変えるか(問いの候補)。
- ユーザーの番のまま: 前の回の付録 A の項(「G の 1 回目の段 1 の開いた点」の (1) は勧めで閉じた。「CP-M7-4 の開いた点」の (1) ほか)。

## 10. 門

- 作業者と確かめ手の門は judgment-log 113.3–113.6 の各節の頭。APP2 のコードは作業木で組まれず、統合の木で初めて組んだ(113.7 の J-7578)。
- 統合の門(主のチェックアウト、`target/m7/cp5/integ/logs/`。どの回も待ちの道具が 0 を返してから、build lock と `capped.sh --mem 16G` の下。GPU の回は `target/locks/no-gpu` がないことを見て、`MESA_SHADER_CACHE_DIR` を `target/m7/cp5/integ/mesa-cache` に):

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| CS の後 | 「CP-M7-5: the contract and C# fixes」の木 | `scripts/check.sh` 7,631 passed、0 failed、37 ignored(fmt、clippy 3 回、check-deps、check-forbidden、check-spdx も)。`scripts/check-cs.sh` C# 1,488/1,488 | `cs-check.log`、`cs-check-cs.log` |
| GPU の後 | 「CP-M7-5: the render fixes, layered user draws, the instruction weights」の木 | `scripts/check.sh` 7,640 passed、0 failed、37 ignored(同上) | `gpu-check.log` |
| SHD の後 | 「CP-M7-5: the checker and shader state fixes, the refusal table, the stopped-checker L2」の木 | `scripts/check.sh` 7,673 passed、0 failed、37 ignored(同上) | `shd-check.log` |
| 統合の赤 | APP の patch と衝突の結びの上に、統合の試験だけ | AU-8 の 2 本が赤(`the_cap_does_not_trade_the_caches_two_outputs_show`、`a_texture_past_the_cap_alone_lets_go_of_nothing`)、`r2s_clamps_a_runtime_index_into_an_array` が赤(clamp がない)、L3 `a_layer_user_draw_the_budget_lets_through_comes_back_as_drawn` が赤(`user_drawn` が空)。指紋は同じ | `red-au8.log`、`red-robust.log`、`red-seam2.log`(写しは `target/m7/cp5/red/integ/`) |
| 統合の緑 | 直しの後 | kokewm-core の `ui::paint::fills` と `app::shaders` 157 本、`check_spirv` 10/10、GPU の `user_draw`、`timestamps`、`plan::user`、`user_fill`、`user_pipelines` の 53/53(確かめ手 GPU-gpu の 3 本を含む)。指紋は同じ | `green-*.log` |
| 最後の木 | APP の patch、継ぎ目の結び、統合の直し、文書 | `scripts/check.sh` 7,697 passed、0 failed、37 ignored(同上)。`scripts/check-cs.sh` 1,488/1,488。指紋。`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` 6,440/6,440(46 skipped)と重い 1/1。指紋は同じ。`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm --no-fail-fast` 819/819(26 skipped)と重い 16/16(600 秒の soak を含む)。指紋は同じ | `final-*.log`、`final-fp-*.txt` |
| 文書の後 | 記録と文書を書いた後 | `scripts/check-forbidden.sh`、`scripts/check-spdx.sh` 緑 | `docs-forbidden.log`、`docs-spdx.log` |

- 落ちた試験はなく、回し直しも要らなかった。継ぎ目や前のコミットから来た落ちはなかった。APP2 のコードはこの統合の木で初めて組み、門で回った。

## 11. M7 の版へ移るとき、と初めてシェーダを書くときの勧め(監査、直しの後の形)

監査 AU の勧め(`AU.audit.md`)を、この回の直しの後の形に合わせて平文で書く。CP-M7-4 の記録の 11 章はそのまま効く。

**既定のパッケージのまま M7 へ移るとき**

1. することはない。既定のパッケージはシェーダを宣言しないので、検査の子も helper もパイプラインの worker も起きず、状態のディレクトリに新しいファイルも書かれない。`kokectl effects status` に「user shaders」の節が出ないことが、仕組みが休んでいる印。
2. 前の M7 の版でシェーダを試したことがあれば、起動で写しの `declared/shaders.bin` のシェーダを 1 度読み直す(それだけ)。M6 へ戻すと、M6 は試用の記録の `user-` の行に WARN を出す(M7 でシェーダを試したときだけ)。

**初めてシェーダを書くとき**

1. GLSL は C# の源の中に生の文字列で書く。相対パスはポリシーのフォルダでなくホームのディレクトリから読まれる。
2. `Shader.FromGlsl` はポリシーの入口で 1 度だけ呼ぶ。デコレーションの Build やイベントの handler では呼ばない(1 回の呼びは 100 ms までで、越えればすぐ誤り)。入口でもホストの 1 秒の起動に数えるので、シェーダが多ければ前もって `glslc -O0` で SPIR-V にし(`-O` は使わない)、`Shader.FromSpirv` を使う。GLSL の helper は glslc、prlimit、setsid(util-linux)を要る。
3. 見本から始める: 窓の効果は `policy/Koke.Policy.Tests/Shaders/Samples/wave.frag`、UI の塗りは `gradient.frag`。
4. `kokectl effects status` で進みを見る: `checking`、それから `ready, pipeline pending`、`pipeline built`。試用は `trying` から約 10 秒で `proven`。断られた理由はセッションの log の「kokeWM rejected shader <12 桁>」の行。
5. 新しい版が初めて描かれてから約 10 秒はログアウトや kokeWM の起動し直しを待つ。試しの間に終わると隔離され、名なしの `kokectl effects reset` で外れる。
6. ホットリロードで約 64 回保存すると新しい版が効かなくなる。`kokectl policy restart` を回す。
7. シェーダを簡単にしても `COMPILE_BUDGET` が続くときは、名なしの `kokectl effects reset`(記録を消す)か `<state>/shaders/compile-budget/` を消して kokeWM を起動し直す。
8. UI の塗りは検べている間、作っている間、断られたときに透明。形が見えるように、下に普通の塗りのノードを置く。`animated` はその出力を毎フレーム描き直すので要るときだけにし、hover は状態の bits で見せる。窓の大きさの塗りのノードは GPU の記憶を食う(塗りの溜めは合わせて 256 MiB まで)。
9. シェーダでセッションが何度も落ちる(3 回のロストで kokeWM が終わる)ときは、ポリシーからそのシェーダを除き、`<state>/declared/shaders.bin` を消す。
10. シェーダの中の範囲の外の読みは、像は透明 0、配列は端の要素になる(CX15-1。Arc の anv では像の robustness がある)。行列の重いシェーダは前より早く `LIMIT` になりうる(J-7355 の重み)。

## 12. CP-M7-5 の締め(2026-11-15。judgment-log 113.7 の J-7579)

- **決め: CP-M7-5 は閉じる**(J-7579)。決まり(作業の文): 最後の門が緑で、確かな critical と major がユーザーの決めなしに直さずに残らないこと。
  - 最後の木の門は緑(10 章。回し直しなし、指紋は前、間、後で同じ)。
  - 確かな critical は CX15-1 だけで、像の robustness(GPU2)と子の R2S の添字の収め(統合)の両側で直した。
  - 確かな major は CX17-1 だけで、全部を縛るには凍結の表 1.5 の BUDGET の行の変更が要るのでユーザーの番(勧め (b))。壊れたか敵意のあるポリシーだけが届き、既定のパッケージは届かない。
  - 確かな minor は全部直したか性能の際として記録した(AU-7)。持ち込みの G の項は全部見た(6 章)。
  - 確かめ手の見つけた誤り(J-7456、J-7517、J-7518、J-7555、J-7556、継ぎ目の J-7487)は直した。
- **ユーザーに見せる点**(どれも待たず、F、S12 を止めない): 9 章の 1–6 と勧めで決めた項。付録 A の「CP-M7-5 の開いた点」。
- **R の持ち物**: J-7416 の段 4 の写しの UI の部分、J-7422 の塗りの kokewm-core の GPU 試験、項 8 の e2e の並べ替え(J-7563)、J-7561、J-7496、J-7500、J-7520、APP2 の試験の赤を見ていないこと(J-7578)。
- **次**: F、S12、R。ユーザーの M7 の版への乗り換え(11 章)。
