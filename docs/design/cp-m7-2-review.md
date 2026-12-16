# CP-M7-2 の Codex の見直し、普段使いの監査、直し、締め

- ステータス: 記録(2026-11-12、CP-M7-2 の統合の時点)。ブランチ `m7`。出どころは、仕分けと監査と直しと統合の決めが A。ユーザーの決めを変える直しはない(仕分けと監査の確かな指摘の `user_decision` はどの行も false)。ユーザーに 1 つの問いとして見せてよい点が 1 つある(8 章の J-6329)。締めは 11 章。
- CP-M7-2 の観点(m7-plan 6 章の CP-M7-2 の行。「Codex と監査。軽く」): 同じ見た目(`VisualState` の bit と中断、channel と Fresh / Carry、段の順の動き、Interaction の放しと取り消し)、段 4 の型と段 3 のホスト、写しと非常用、段 4 の当て方(Reset の束の断り)、主のループの費用(CPU の見張りの止め方と戻り、窓ごとの打ち切り)。J-6110 の軽い確かめの下で、持ち主ごとの Codex の束 3 つと、ユーザーが M7 の版へ乗り換えるときの見方の監査 1 つにした(指揮の選び (a)、J-6406)。
- 束: CX4(fx)、CX5(app と e2e)、CX6(C#)。範囲はどれも `66043882..87beca39`(波 E の 1 回目の始めから E4 の終わりまで)、読むだけの作業木 `target/wt-cp-m7-2`(87beca39、clean。この統合で消した)。監査 AU は同じ木を読むだけ。ワークフロー `wf_2e0decf0-84a`(台本 `m7-cp2`、写しは `target/m7/cp2/m7-cp2-v1.js`。2026-11-12 03:08 に 3 つの束を並べて始め、03:10–03:11 に終わった)。
- 直し: 持ち主ごとの 3 つの鎖。FX(作業木 `target/wt-m7-CPF`): 作業者 FX(持ち込みの J-6307、J-6255、J-6280、J-6301)→ FX2(CX4 と AU の確かな指摘)→ 確かめ手 1 人。APP(`target/wt-m7-CPA`): 作業者 APP(J-6112、J-6116、J-6310、J-6312、J-6322)→ APP2(CX5 と AU の確かな指摘)→ 確かめ手 1 人。CS(`target/wt-m7-CPC`): 作業者 CS(CX6 の確かな 2 件)→ 確かめ手 1 人。patch は `target/m7/cp2/{FX,APP,CS}.patch`(どれも 87beca39 からの差分)、赤は `target/m7/cp2/red/<鍵>/`、ログは `target/m7/cp2/*-logs/`、`CS-cs/`。統合は 3 つの署名なしのコミット(CS、APP、FX。J-5226)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m7-2/{CX4,CX5,CX6}.md`(と `.request.txt`、`.err`、`.exit`、`.pid`)、仕分けの表 `CX4.triage.md`–`CX6.triage.md`(3 章)、監査 `AU.audit.md`(4 章、10 章)。
- 判断: `docs/design/judgment-log.md` の 104 章(104.1 仕分けの J-6325–J-6327、104.2 監査の J-6328、104.3 CS の J-6329–J-6337、104.4 APP の J-6338–J-6370、104.5 FX の J-6371–J-6404、104.6 統合の J-6405–J-6410。作業者の仮の番号 J-7800–J-8059 を統合で割り直した)。
- 略: m7-plan の略(`KC/` = `crates/kokewm-core/src/`、`CS/` = `policy/`)。`CX4-2` は束 CX4 の 2 番目の指摘、`AU-1` は監査の 1 番目。判定と重さの言葉は cp-m6-r-review の 2 章と同じ(65 章の J-3536: critical は普通の入力で落ちうるもの、major は普通の使い方で間違うものと資源が縛られないもの、minor は普通の構成で届かないものと試験だけの穴)。

## 0. 要約

- **回した**: 3 つの束(gpt-6.1-sol、reasoning effort medium、`service_tier="fast"`、read-only)。3 つとも 1 回で終了コード 0。Codex は読むだけで、ビルド、試験、スクリプト、GPU は何も動かしていない。監査 AU も読むだけ。
- **指摘**: Codex 12 件(critical 2、major 9、minor 1)、監査 11 件(どれも minor)。
- **仕分けの後**: Codex は確か 11、重複 1(CX5-4 = J-6242/J-6231)、取り下げ 0。重さは critical 0、**major 3**(CX4-1 と CX5-1 は同じ穴: `Revisions` がどの ID の体も持ち続ける。CX5-2: koke-ir が断る体が組と写しに入る)、minor 9。監査は確か 4(AU-1–AU-4)、重複 4、取り下げ 3。
- **直した**: 確かな Codex の 11 件(10 の穴)と監査の 4 件は全部、試験を先にして直した(5 章)。重複の CX5-4 は J-6242 のまま記録。
- **持ち込みの開いた点**(6 章): J-6112、J-6116(4.9 の L2 の文で: 忘れた C は規則から選べない参照だけ)、J-6307(既定の crossfade と slide を窓の遷移の横に。関門の V6、V7 が回り、V10、V11 を足した)、J-6255(CPU の見張りの数えを窓ごとの線で単調に)、J-6280(fx の組み込みの 73 本を宣言の道でも)、J-6301(`effects-default` の koke-ir のゴールデン)、J-6312(非常用の Alt+Tab)、J-6322(`headless_effects` に写しを置く)。J-6310 は WARN を待たない形にしたが、J-6296 の競りは残る(J-6365)。
- **確かめ手が見つけて直したもの**(7 章): J-6307 の置き方の後退(滑らない宣言の切り替えが既定の slide を終えなかった。J-6396)と、空の群の間の fade で窓が瞬く前からの端(J-6397)、CX6-2 の残り(試しの pending のまま証明しうる。J-6333)、非常用の Alt+Tab の e2e が switcher と見分けなかった(J-6362)、testkit なしの製品の組みの警告(J-6364)。
- **ユーザーの決め**: どの直しもユーザーの決め、段 3 の凍った面、段 4 の契約を変えない(8 章)。
- **門**(9 章): 最後の木の門は緑。**CP-M7-2 は閉じる**(11 章)。
- **次**: S3、S4。ユーザーの M7 の版への乗り換え(10 章の勧め)。

## 1. 束の記録

| 束 | 中身(範囲 `66043882..87beca39`) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後(critical / major / minor) | 判定(確か / 重複 / 取り下げ) |
|---|---|---|---|---|---|---|
| CX4 | fx: 宣言の効果の評価(program、start、channel、run と Follow の写し直し)、CPU の見張り、組み込みの look と ghost と slide と crossfade と transition の変更、koke-ui の `Transition::carry`、kokectl と koke-ipc の表示、同じ見た目の関門の試験 | gpt-6.1-sol、medium、fast、read-only | 156,500 | 1 / 3 / 0 | 0 / 1 / 3 | 4 / 0 / 0 |
| CX5 | app: 規則と選び、閉じる固めと ghost、押しの起点、hold と release、群の切り替えと状態、段 4 の写しと当て方、既定の段と非常用、試用中の印、headless と e2e | 同上 | 219,204 | 1 / 5 / 0 | 0 / 2 / 4(重複 1 を含む) | 5 / 1 / 0 |
| CX6 | C#: 既定のパッケージ、SDK の外しと 64、ホストの試しの待ち、skel の段 4、見本、koke-policy の段 4 の選び | 同上 | 168,557 | 0 / 1 / 1 | 0 / 0 / 2 | 2 / 0 / 0 |
| AU | 監査(Codex でない): ユーザーが m3(M6)から M7 の版へ乗り換えるときに見えるものと崩れうるもの | — | — | 0 / 0 / 11 | 0 / 0 / 11 | 4 / 4 / 3 |

- 仕分けは束ごとの仕分け役が、引かれた行を 87beca39 の木(`target/wt-cp-m7-2`)で読み直して確かめた(読むだけ)。重複は求めに書いた既知の開いた点(J-6112、J-6116、J-6145、J-6146、J-6152/J-6174、J-6160、J-6172、J-6255、J-6256、J-6270、J-6280、J-6293、J-6296/J-6313、J-6301、J-6307、J-6310、J-6312、J-6322 と 102、103 章の開いた点)と照らした。
- CX4-1 と CX5-1 は同じ穴を別の束が見たもの。持ち主は APP で、1 度で直した(J-6354、J-6409)。

## 2. Codex の回し方

- 形(束ごと。台本 `m7-cp2`): `scripts/capped.sh --mem 4G --timeout 5400 -- codex exec --skip-git-repo-check --sandbox read-only --cd <読むだけの作業木> -m gpt-6.1-sol -c 'service_tier="fast"' "<求め>" < /dev/null > <束>.md 2> <束>.err; echo "codex exit $?" > <束>.exit`(背景で、PID を `<束>.pid` に)。モデルは gpt-6.1-sol、reasoning effort は medium(`.err` の頭。CP-M7-1 は high)、承認は on-request、sandbox は read-only。`.err` にはローカルの MCP の口の接続の失敗の行があるが、答えには響いていない。
- 求め(`<束>.request.txt`)には束の名、対象のパス、特に見てほしい点、範囲、設計の文書(m7-plan、凍結の表、ADR-032、031、023、021、judgment-log 101–103 と付録 A)、ユーザーの決めの一覧、既知の開いた点(重ねて指摘しなくてよい)、重さの言葉、性能の際は指摘しない(J-6105)、「読むだけで何も動かさない、ほかのモデルを起こさない」を入れた。
- 作業木: `target/wt-cp-m7-2`(87beca39、clean。仕分けと監査の間は変えず、この統合で消した)。
- 監査 AU は Codex でなく、同じ木を読むだけの監査役 1 人(ビルド、試験、実行なし)。観点は「ユーザーは m3 の c9698c24 から入れた kokeWM を同梱の既定のホストで毎日使い、次に M7 のビルドを入れる。そのとき見えるものと崩れうるもの」。

## 3. 束ごとの仕分けの表

表は仕分けの表(`CX*.triage.md`)を短くしたもの。行の場所は仕分けの時の木(87beca39)のもので、直しで動いたものがある。直しと判断の ID は 5 章。

### 3.1 束 CX4(fx)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX4-1 | critical | major(下げた) | 確か | `Revisions` が一度見たどの ID の体(`EffectBody` の写し)も持ち続け、忘れでも刈らない。ID を替えて宣言と忘れを繰り返すホストで kokeWM のメモリが際限なく増える。SDK は ID を 1..N で振るので届くのは壊れたか作ったホストだけ | `KC/app/effects/declared.rs:320-366`、`385-428` | APP |
| CX4-2 | major | minor(下げた) | 確か | 窓ごとの打ち切りで飛ばした窓は前のフレームの見た目(古い休む矩形と描く矩形)をそのまま描き、毎フレームの写し直しを通らない。動くかリサイズする窓が 1 フレーム古い所に描かれる。割り当て 50 µs を越えるフレームと効果の途中の動きが要る | `KC/fx.rs:997-1033`、`167-173`、`1116-1136` | FX |
| CX4-3 | major | minor(下げた) | 確か | Held からの戻り(`Driven::release`)が `Transition::new` を使うので、時間の戻りで速度がちょうど 0(取り消し)のときだけ曲線の始めの傾きで戻り出す。4.4 の「取り消しは速度 0 で戻る」に合わない。binding を時間の channel に結んだ利用者の効果だけが届く | `KC/fx/declared/channel.rs:206-225`、`koke-ui animate/transition.rs:58-93` | FX |
| CX4-4 | major | minor(下げた) | 確か | `reset_cpu_watch` が見張りだけを空にし、次の `begin_frame` で渡すフレームの費用を残すので、reset の直前の重い評価が reset の後にまた止める | `KC/fx.rs:559-563`、`1043-1061`、`KC/fx/cpu_watch.rs:142-195` | FX |

- Codex は関門の試験、kokectl と koke-ipc の表示、組み込みの look、ghost、slide、crossfade の変更に指摘を出さなかった。関門の hold の筋書きは binding のない効果だけを通る(既定のパッケージに binding がないので関門の目的には合う)。

### 3.2 束 CX5(app と e2e)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX5-1 | critical | major(下げた) | 確か | CX4-1 と同じ(Reset でも忘れでも刈らない。セッションに 1 つ) | `KC/app/effects/declared.rs:322-367`、`app/mod.rs:189,319` | APP |
| CX5-2 | major | major | 確か | 製品の束、退避の間の束、写しの読みが形だけの検べ(`ShapeOnly`)なので、koke-ir が断る体が組に入り、fx のコンパイルの失敗がその ID の前の良い宣言を忘れ、ホストに `DeclarationsRefused` がなく、壊れた体が写しの今の段に書かれる。凍結の表 3 章と 4 章の 3 の行と合わない(SDK と koke-ir が食い違うときに届く) | `KC/app/policy.rs:1256`、`policy/declarations.rs:75`、`declared_copy/app.rs:29`、`effects/declared.rs:405-420` | APP |
| CX5-3 | major | minor(下げた) | 確か | `heavy_paths_of` が wire の印(`default_package`/`stands_for`)を信じるので、印のある効果の体が Squeeze を出すと、Squeezimize の試用中の印が隔離している間も squeeze の mesh を描きうる。SDK の印は internal なので届くのは SDK でないホストだけ | `KC/app/effects.rs:113-121`、`app/windows/visual.rs:137` | APP |
| CX5-4 | major | minor | 重複 | 宣言の閉じる効果の ghost が回しと squeeze を落とす(J-6242、J-6231 で決めて記録した既知の点。既定のパッケージの閉じるは回しも squeeze も出さない) | `KC/app/windows/closing.rs:397-412`、`KC/fx/ghost.rs:340-365` | FX |
| CX5-5 | major | minor(下げた) | 確か | revision を体だけで数え、fx が同じ revision を持てば印を読まずに飛ばすので、同じ ID と体で印だけ変わる宣言し直し(「既定のパッケージだけ」と「同じ 6 つを自分で宣言」の間のホットリロード)で fx の `stands_for` が古いまま | `KC/app/effects/declared.rs:397-406`、`KC/fx.rs:1504-1525` | APP |
| CX5-6 | major | minor(下げた) | 確か | e2e の「既定のパッケージで zoom した」が、フレーム 12 以上と CPU の窓に何かの宣言があることだけを見て、効果の ID も形も見ない(試験だけの穴) | `crates/kokewm/tests/e2e/nested_effects_source.rs:74-115` | APP |

- Codex は押しの起点の偽りの道、写しのファイルの扱い、digest と rename、ログの私的な中身を見て、指摘を出さなかった。M7 → M6 → M7 の往復の所見は指摘でなく注(凍結した M6 のビルドに M7 の書いた state を読ませる e2e はない。S11 か CP-M7-R で決める。付録 A)。

### 3.3 束 CX6(C#)

| ID | Codex | 仕分け | 判定 | 指摘(要約) | 場所 | 持ち主 |
|---|---|---|---|---|---|---|
| CX6-1 | major | minor(下げた) | 確か | 自分の効果が 59 以上のポリシーは `WithoutDefaultPackage()` を呼ばないのに既定のパッケージが SDK のログ 1 行だけで外れ、試験はそれを正しいとして留める。A の J-6211 の選びが U の J-5685 の (c)(いつも宣言し、明示に外せる)と合わない | `CS/Koke.Policy.Sdk/PolicyBuilder.cs:419-433,504`、`DefaultEffectsTests.cs:191-199` | CS |
| CX6-2 | minor | minor | 確か | `Tick` で `RunningProven` が `Promote` の前に完了するので、温めのコンパイルが昇格の書き込みと並んで始まりうる。その間の落ちが試しを通った世代を脇に置く | `CS/Koke.Policy.Host/GenerationalPolicy.cs:219-229`、`GenerationFeed.cs:81-85`、`PolicyMarkers.cs:49-66,199-218` | CS |

- Codex は 6 つの効果の長さ、曲線、向き、`Look` の channel、M6 の skel の自動の宣言、見本の往復、`NoDeclaredEffects` の下の段 3 の選びに食い違いを見つけなかった。

## 4. 監査 AU(普段使いを M7 のビルドへ移すとき)

| ID | 重さ | 判定 | ユーザーの決め | 持ち主 | 要約 | 行き先 |
|---|---|---|---|---|---|---|
| AU-1 | minor | 確か | いいえ | FX | CPU の見張りが既定の効果(実際には群の切り替えの slide)をセッションの間止め、それからの始めが組み込みでなく即時になる。止まる窓の数は狭い帯(J-6180、J-6255: フレームの和がちょうど最後の窓で 50 µs を越え打ち切りが働かないとき。1 出力の 2 つの群に約 33–40 窓) | J-6372(窓ごとの線)、J-6391(止めた既定の効果は組み込みへ) |
| AU-2 | minor | 確か | いいえ | FX | `kokectl effects status` に効果の源と写しの状態がなく、止めた既定の効果は番号だけ、cpu の行が GPU の予算の見出しの下 | J-6392、J-6393 |
| AU-3 | minor | 確か | いいえ | APP | 写しのない M7 に段 3 のホスト(`[policy] host` が M6 の木のホストのまま)が来ると、遷移はセッションの間即時(J-6293 のとおり)で、それを言う行がない | J-6358(WARN 1 回。振る舞いは変えない) |
| AU-4 | minor | 確か | いいえ | APP | `docs/daily-use.md` に M7 への移りの注がない(J-5683 は E5 か F が書くとしたが、ユーザーは F より前に移る) | J-6359、J-6409 |
| AU-5 | minor | 重複 | いいえ | FX | 2 つの出力で「続けて 2 フレームは待たない」が出力のフレームごと(J-6174、J-6152) | 記録のまま(J-6105) |
| AU-6 | minor | 重複 | いいえ | FX | 関門の外の 2 つの見える違い(J-6307) | J-6373 で直した |
| AU-7 | minor | 重複 | はい | FX | 効果の途中で大きさが変わる窓で固定の場所から作った縁も動く(J-6256、J-6277) | ユーザーの番のまま |
| AU-8 | minor | 重複 | いいえ | APP | 段の外の `headless_effects` の負荷と soak が効果を測らない(J-6322) | J-6347 |
| AU-9 | minor | 取り下げ | いいえ | CS | 公開したホストに訳し手の dll がない疑い(`CopyToPublishDirectory`、e2e が公開したホストでソースを組む) | — |
| AU-10 | minor | 取り下げ | いいえ | CS | 落ちた M7 がホストの目印を残し m3 の利用者のソースを隔離する疑い(接続の終わりは `EndWell`、M6 の読み手は新しい行を無視) | — |
| AU-11 | minor | 取り下げ | いいえ | APP | 落ちた M7 が半分の写しを残す疑い(一時のファイル、fsync、rename、親の fsync、読みは頭、長さ、SHA-256、段ごとの検べ) | — |

- 監査の結び(短く): state のディレクトリの共有は安全(M7 は `declared/last-good.bin` を別に書き、M6 の `ui/last-good.bin` は同じ形式 1・段 3 で書き続ける。m3 は `declared/` を読まない)。最初の M7 の起動はホストの最初の段 4 の束まで約 1 秒即時(起動の 600 ms の fade と重なる)。M6 の skel から写したポリシーも SDK 4 で既定のパッケージを ID 1–6 で得る。config.toml の `[animations]` の名はどれも既定の効果に写る。見た目は関門で bit で同じ。

## 5. 指摘ごとの直しと記録

| 指摘 | 直したもの(試験は先に赤) | 判断 |
|---|---|---|
| CX4-1 = CX5-1 | `Revisions` は体を持たず、ID ごとに数、断りの印、体の wire の枠の SHA-256、fx に最後に渡した `stands_for`、最後に見た組。1,024 の ID を越えたら、今の組、写しの既定の段、CPU の見張りの止めと窓にない ID を古く見たものから忘れる(忘れた ID は revision 1 から)。L0 と L2(64 の新しい ID を 48 回で 1,024 を越えない) | J-6354、J-6409 |
| CX5-2 | `FxCompiles`(fx の `compile`)をポリシーの束、退避の間の束、写しの読みの 3 か所に。断った体は INVALID とその ID、前の宣言は組、fx、写しの今の段に残る。そういう体を持つ写しの段は使わない。`ShapeOnly` は試験だけ | J-6351–J-6353 |
| CX5-3 | 窓の squeeze は squeezimize が走れる間だけ描く(`drawn_windows`。印の道は変えない) | J-6356 |
| CX5-4 | 重複。直さない(J-6242 のまま)。勧め: 直す回で回しと squeeze を ghost に通し、それまでは閉じる種類の効果が回しか squeeze を出すとき WARN 1 回 | 付録 A |
| CX5-5 | 印だけ変わった宣言し直しは revision を上げずに fx に渡し直す | J-6355 |
| CX5-6 | e2e は写しの既定の段の zoom に立つ効果の ID が map の後に回ったことを見る(`opened_by_the_default_package`) | J-6357 |
| CX4-2 | 持つ見た目が別の休む矩形のものなら割り当てによらず評価する | J-6388 |
| CX4-3 | `Driven::release` は `Transition::carry`(Returning は Carry)。始めが垂直な曲線の端は記録 | J-6389、J-6399 |
| CX4-4 | `reset_cpu_watch` が渡す前のフレームの費用も空にする | J-6390 |
| CX6-1 | 合わせて 64 を越えれば `PolicyBuilder.Build` が `EffectException`(J-6211 の選び直し)。ホストは読み込めず、走る世代が続き、源は脇に置かない | J-6329、J-6330、J-6335 |
| CX6-2 | 昇格の後に `RunningProven` を完了し、試しが pending の間は完了しない | J-6331–J-6334 |
| AU-1 | 窓ごとの線(割り当て ÷ 8 = 6.25 µs)で越えを数える(J-6255 と同じ直し)。止めた既定の効果で走れる fallback がなければ立つ組み込みへ(`Fx::effect_to_run`。群の切り替えは組み込みの壁) | J-6371、J-6372、J-6391 |
| AU-2 | koke-ipc の Effects の答えに `source`、`copy`、`stands_for`(足しだけ、版 1 のまま)。kokectl に `effects from:`、`declared copy:`、CPU の窓の見出し、`(default slide)` | J-6392–J-6394 |
| AU-3 | 写しのない非常用で段 3 のホストを迎えたら WARN 1 回 | J-6358 |
| AU-4 | `docs/daily-use.md` に「M7 の版に移るとき」 | J-6359、J-6409 |

## 6. 持ち込みの開いた点

| 点 | どうしたか | 判断 |
|---|---|---|
| J-6112 | Reset の束で断った ID の戻した宣言が落ちる、束の忘れた C は、規則と命令から選べない**参照だけ**(fx は持ち fallback で走る)。4.9 の L2 の文のとおり | J-6338、J-6408 |
| J-6116 | 束の外の B が落ちる先 C を忘れる束は、B を外さず C を参照だけで持つ(忘れを断らない)。写しは参照だけを忘れの枠で書く(形式 1 のまま) | J-6339–J-6344、J-6366 |
| J-6307 | 既定の crossfade と slide を窓の遷移の横の自分の時の流れに置いた(段 4 の契約は変えない)。関門の V6、V7 が回り、V10(crossfade の途中の切り替え)、V11(slide の途中の状態の変化と最小化)、確かめ手の V12、V12b を足し、どれも組み込みと bit で同じ | J-6373–J-6375、J-6396–J-6398 |
| J-6255 | 越えの数えを窓ごとの平均と線で。越えは窓の数に単調(16 の費用 × 13 の窓の数の matrix)。1 µs × 60 窓は止めず、60 µs の 1 窓と 5 窓は止める | J-6371、J-6372 |
| J-6280 | fx の組み込みの 73 本を `on_both_paths!` で宣言の道でも(146 本)。宣言の道で 7 本が赤で、製品の直し 4 つ | J-6376–J-6380、J-6382 |
| J-6301 | `effects-default` の koke-ir のゴールデン(6 つ、1,584 点、C# の値と bit で同じ。12 のプログラムは wire の見本と byte で同じ) | J-6383、J-6384、J-6404 |
| J-6310 | e2e は WARN を待たず、ソースの束と写しの既定の段の書きを待つ。J-6296 の競りは残る(この機械で 0.2 秒の余り) | J-6345、J-6365 |
| J-6312 | 非常用の Alt+Tab はポリシーの順(製品の直し)。e2e は Alt を押したまま見る | J-6346、J-6362 |
| J-6322 | `headless_effects` の負荷と soak は既定のホストの写しを置いた state で始める(`#[ignore]`、回していない) | J-6347 |

- 変えずに記録のまま: J-6256、J-6270(ユーザー)、J-6293、J-6296/J-6313(指揮かユーザー)、J-6152/J-6174、J-6160(性能。J-6105)。J-6145、J-6146 はもう済んでいた(J-6230、J-6233)。

## 7. 確かめ手が見つけたもの

- **FX**: J-6307 の置き方の後退(既定の slide の途中に滑らない宣言の群の切り替え(規則か命令の fade)が来ると slide が終わらず、窓は fade しながら滑り、休む所へ跳んだ。関門 V12 で −1345.85 px、87beca39 では起きなかった)を直した(J-6396)。空の群の間の fade の切り替えで、slide が見えない所へ運んでいた窓が休む矩形で瞬く前からの端も直した(J-6397)。CX4-3 の始めが垂直な曲線の端は組み込みと同じなので記録(J-6399)。AU-1 の製品の道(止めた既定の slide の次の切り替えが組み込みの壁)を app の試験にした。J-6255 の単調、CX4-2、2 フレーム続けて飛ばさない、は探りで確かめた(J-6403)。
- **APP**: 非常用の Alt+Tab の e2e は Alt をすぐ放していたので switcher と見分けず、押したまま見る形にして直しを戻した製品で赤を見た(J-6362)。APP2 の並べ替えが testkit なしの製品の組みに unused import の警告を入れていた(J-6364。check.sh の clippy は testkit が入るので見えない)。参照だけの輪と鎖の筋書き(J-6363)。J-6343 の古い読み手の記述を正した(J-6366)。
- **CS**: CX6-2 の直しの後も、走る世代の始まりが試しより fsync の分だけ先なので、試しの pending のまま証明しうる隙が残っていた(J-6333)。CX6-1 のホストの道の試験を足した(J-6335)。M6 の skel を段 4 で組むと既定のパッケージを ID 1–6 で得ることを使い捨ての試験で確かめた(J-6336)。

## 8. ユーザーの決め

- どの直しもユーザーの決め(C# が宣言し Rust が評価、毎フレームの往復なし、M6 のばね、既定のパッケージと写しと非常用(J-5683)、記号の設定(J-5682)、J-5685、12 の 15 (a)(J-5684)、デコレーションだけ)を変えない。段 3 の凍った面と段 4 の契約(wire と凍結の表)も変えない(koke-ipc の答えの足しは kokectl の口で、契約の外)。
- 触れたもの:
  - **J-5685 の (c)**(CX6-1): 合わせて 64 を越えるポリシーは組めなくした(J-6329)。決めの文に合わせる直しだが、A の J-6211 を選び直すので、**ユーザーに 1 つの問いとして見せてよい**(「自分の効果が 59 以上のポリシーを組めなくするか、既定のパッケージを黙って外すか」)。
  - **J-5684 / J-6293**(AU-3): 振る舞い(段 3 だけは即時)は変えず、WARN を 1 回足しただけ(J-6358)。
  - **J-5683**(J-6312): 非常用の Alt+Tab は 4.8 の文のとおりポリシーの順(J-6346)。
  - **4.9 の L2 の文**(J-6112、J-6116): 計画の文で決めた(指揮の選び (c)。ユーザーが覆せる。J-6408)。
- ユーザーの番のまま: J-6256(正確に追うには段 4 の契約の変更)、J-6270(既定のパッケージは規則を宣言しない)、J-6293、J-6296/J-6313、J-6365(J-6296 の競り)。

## 9. 門

- 作業者と確かめ手の門は judgment-log 104.3–104.5 の各節の頭(どれも緑。GPU の揺れは前からの `map_render_destroy_200_back_to_baseline` だけ)。
- 統合の門(主のチェックアウト、`target/m7/cp2/integ/logs/`。どの回も待ちの道具が 0 を返してから、build lock と `capped.sh --mem 16G` の下。`target/locks/no-gpu` はなかった):

| 段 | 木 | 結果 | ログ |
|---|---|---|---|
| CS の後 | 「CP-M7-2: the C# fixes」の木 | `scripts/check.sh` 6,866 passed、0 failed、33 ignored(fmt、clippy 2 回、check-deps、check-forbidden、check-spdx も)。`scripts/check-cs.sh` 1,348/1,348 と段 | `cs-check.log`、`cs-check-cs.log` |
| APP の後 | 「CP-M7-2: the app fixes, …」の木 | `scripts/check.sh` 6,884 passed、0 failed、33 ignored(同上) | `app-check.log` |
| 最後の木 | FX の patch、継ぎ目の結び、文書 | `scripts/check.sh` 6,976 passed、0 failed、31 ignored(同上。J-6307 の 2 本が回る)。testkit なしの `cargo clippy -p kokewm-core --lib -- -D warnings` は警告なし(J-6364)。`scripts/check-cs.sh` 1,349/1,349 と段。指紋。`check-gpu.sh --tier full -p koke-gpu -p koke-render -p kokewm-core --no-fail-fast` 5,778 passed、36 skipped と重い 1 本 1 passed。指紋は同じ。`KOKEWM_SHELL_SOAK_SECS=600 check-gpu.sh --tier full -p kokewm --no-fail-fast` 798 passed、26 skipped と重い 16 本 16 passed(シェルの soak 600 秒を含む。`nested_effects_source` の 4 本も緑)。指紋は前後で同じ | `final-*.log`、`final-fp-*.txt` |

- 落ちた試験はなく、揺れの回し直しもない。継ぎ目や前のコミットから来た落ちはなかった(直しの試験は要らなかった)。文書は最後の木の門の間に書いた(`docs/daily-use.md` は門の前。それを読む e2e は緑)。

## 10. M7 の版へ移るときの勧め(監査、直しの後の形)

監査 AU の勧め(`AU.audit.md`)を、この回の直しの後の形に合わせて平文で書く。

1. **退避**(移る前に 1 回): `~/.config/kokewm/`(config.toml と policy/)と `~/.local/state/kokewm/`(ui/last-good.bin、ポリシーの目印と最後に良かったソース、defaults/、試しの記録)。`~/.cache/kokewm/` は作り直せるので要らない。M7 はこれらを壊さないが、戻すときの保険に。
2. **config.toml の `[policy]` に `host = ...` がないことを確かめる**。M6 の木のホストを名指したままだと、M7 では窓の遷移がずっと即時になる。この回から、そのときログに WARN が 1 回出る(J-6358)。
3. **入れ方**: `scripts/install-session.sh --commit <M7 のコミット>`。戻すときは `--rollback`(1 つ前へ)。M7 を 2 回入れると 1 つ前も M7 になり、古い m3 の版は 3 つより古くなると消えるので、M6 へ戻すときは `--commit m3`(なければ組み直す)。state のディレクトリはそのままで戻れる(m3 は `declared/` を読まない)。
4. **最初のログイン**: 最初の約 1 秒に開いた窓は動かずに出る(起動の fade の裏)。その間 Alt+Tab は切り替えの画面を開かず、ポリシーの順で次の窓へ(J-6346)。その後は M6 と同じ zoom、zap、squeezimize、fade、slide、crossfade。2 回目のログインからは最初から動く。`~/.config/kokewm/policy/` の M6 の写しは書き換えなくてよい(SDK が既定のパッケージを足す。J-6336)。
5. **遷移がおかしいと思ったら**: `kokectl effects status` を見る。この回から `effects from:`(declared、default、emergency)、`declared copy:` の行、CPU の見張りの見出し、止めた既定の効果の名(例 `(default slide)`)が出る(J-6393)。CPU の見張りが既定の効果を止めることは、安い効果を窓の数だけで止めなくなったので、まずない(J-6372)。止めても新しい変化は M6 の組み込みの動きで続く(J-6391)。`kokectl effects reset`(名なし)か config.toml の保存で戻る。
6. **まれに見える違い**: 監査が挙げた最大化や snap の直後の最小化と切り替え、開く途中の全画面の違い(J-6307)はこの回で直した。残るのは、効果の途中で大きさが変わる窓の縁(J-6256。ユーザーの番)と、遅れた出力のフレームの端(J-6382、J-6401)。
7. **重く感じたら**: そのときのログ(`~/.local/state/kokewm/logs/latest.log`)と `kokectl effects status` を残して知らせる。直しは使ってから(J-6105)。

## 11. CP-M7-2 の締め(2026-11-12。judgment-log 104.6 の J-6410)

- **決め: CP-M7-2 は閉じる**(J-6410)。決まり(作業の文): 最後の門が緑で、確かな critical と major がユーザーの決めなしに直さずに残らないこと。
  - 最後の木の門は全部緑(9 章)。
  - 確かな critical はない(Codex の critical 2 つは仕分けで major に下げた)。確かな major 3 つ(CX4-1 = CX5-1 の `Revisions`、CX5-2 の koke-ir の断り)はどれも直した(J-6354、J-6351)。確かな minor も全部直した。重複の CX5-4 は既知の点(J-6242)のまま。
  - 持ち込みの開いた点(6 章)は割り当てのとおり済んだ。J-6310 の e2e は J-6296 の競りに当たりうるまま(J-6365。指揮かユーザー)。
- **ユーザーに見せる点**(どれも待たず、S3、S4 を止めない): J-6329(自分の効果と既定のパッケージで 64 を越えるポリシーを組めなくした。J-6211 の選び直し)、J-6365(J-6296/J-6313 の競り)、前からの J-6256、J-6270、J-6293。付録 A の「CP-M7-2 の開いた点」。
- **指揮の持ち物**: J-6364(check.sh に testkit なしの clippy を足す)、M7 → M6 → M7 の往復の e2e(S11 か CP-M7-R)、CX5-4 の WARN の勧め。
- **次**: S3、S4。ユーザーの M7 の版への乗り換え(10 章)。
