# ADR-023: C# のポリシーのソースとホットリロード

- ステータス: 承認済み(2026-11-20、M7 のマージ。ユーザーの答え「全部おすすめで」(`docs/design/m7-merge-questions.md` の Q1 の (a)。judgment-log 121.10 の J-8258)で、M3 の実装と照らして確定した。M7 のホットリロードの e2e まで通っている。受け入れのセッションは 1 回の軽い受け入れと普段使いに替わった(J-5120–J-5122))。前は草案(2026-10-09、M3-0 の波 1b。m3-plan の H1–H3 を入れたときに書いた)。M3 の K2 の追記(2026-10-10。skel の雛形と SDK の版の印。3 は CP-M3-1a の直しで改めた: 前処理の記号なし、相対の `XDG_CACHE_HOME` を使わない)あり。M3 の H4 の追記(2026-10-10。見張り、SIGTERM の印の規則、75 の接続の持ち方)あり。M3 の H5 の追記(2026-10-10、M3 の波 3 の後半。ソースの監視、状態のファイル、通知、場所の変数、温めのコンパイル、CP-M3-1b の 3 つの開いた項: メモリの上限を超えさせたソースの隔離、見張りの始まりの限界、SIGTERM の規則)あり。CP-M3-1b の直し E3 の追記(2026-10-10。上限を超えさせて起動しなかったソースと最初の世代の隔離、last-good への昇格の報告、命令の列を歩く間の見張り、点のあるサブディレクトリの監視)あり。M7 の 3 回目の追記(2026-11-08。コンパイルの試し: コンパイルの途中のホストの落ちはそのソースの数え)あり。CP-M7-1 の追記(2026-11-08。last-good のコンパイルも印を付けて何も数えない、起動で古い crashes の行を刈る)あり。M7 の普段使いの直し 5 の追記(2026-11-23。ログアウトの SIGHUP も SIGTERM と同じ印の規則。その 5 は Codex の見直し CX5 の直し: ポリシーが取り消した信号は印を変えず、信号の変更の後でも見張りの止まりを書く。R の CX5R で、見張りが捕まえた呼び出しは返った後も信号に呼び出しの中と読ませる)あり。
  - m3-plan.md(第 1 版)の 3 の 29–32、4.5、14 章の A2、A5、A10、A13、A16 と、X4 の記録(`docs/research/evidence/m3-x4/README.md`)に基づく。コードは `policy/`(C#)だけで、kokeWM(Rust)は変えていない。
  - H4(止まったときの見張り、SIGTERM の印、kokeWM の側の終了コードの写像)、H5(ソースの監視、状態のファイル、`[policy]` の `source`、`watch`、`notify`、kokeWM が場所を渡すこと)、K2(雛形と置き場)の後に、M3 の完了で実装と照らして確定する。それまでの決定のうち H4 と H5 に関わるところは、この ADR に追記して改める。(2026-11-20 に M7 のマージで確定した。J-8258)
  - CP-M3-0 の Codex の見直し(2026-10-10、束 C5。仕分けは git の外の `target/codex-review/m3/C5-triage.md`)の直しを決定 4、7、8 に入れた: 形の悪い入口と壊れた画像は読み込みの失敗(C5-02)、読み込みに失敗した世代も放した数に入る(C5-03)、試用中に次の候補が起動しなくても試用の pending は残る(C5-04)、印は 1 つのファイルにして遷移を原子的にした(C5-05)。minor の C5-01(SDK の参照の画像と MVID の出どころ)と C5-06(SDK の一覧の写し)は M3 に送り、決定 10 と決定 2 に「既知の差」として書いた。
  - ADR-022 の決定 16(SDK の公開 API)の実装はこの ADR の決定 2 で、ADR-022 の追記 M3 の H1 に照らした結果を書いた。終了コード 75 は ADR-020 の追記にも書いた。
  - 2026-10-10 の M3 の波 3 で H4(止まったときの見張り、SIGTERM の印、kokeWM の側の終了コードの写像)を入れ、末尾の追記 M3 の H4 に書いた(決定 8 の表に 3 行を足す)。

パスの略: `CS/` = `policy/`(C#)、`KC/` = `crates/kokewm-core/src/`。

## 背景

- M2 のホストは、publish した `Koke.Policy.Default.dll` を kokeWM が `[policy] host` の argv で起こす。Default が実行ファイルで、ポリシーは組み込みの 1 つだけ。ソースを読むことも差し替えることもない。利用者のコードの例外は捕まえず、ホストが落ちて Supervisor が起こし直す(ADR-018 の結果)。SDK の公開の型は Wire.V1 の生成の型だった。
- ユーザーの決定 3(2026-10-08): ホストの中に Roslyn(Microsoft.CodeAnalysis.CSharp)を入れ、nuget.org からの restore は一度だけ。X4 でその 1 回を使い、5.9.0 に固定した(3 つのパッケージが `~/.nuget/packages` に入った)。
- X4 の数(要約): 1 行の編集のコンパイルは温まった後 p50 15–16 ms、冷えた最初の 1 回は 1.8 s(NuGet の Roslyn は ReadyToRun でない)。コンパイルの間もセッションの往復は最大 17 ms で、50 ms(バインドの期限)を超えた試料は 0。collectible ALC の世代は 1000 世代まで GC 2 回で消えたが、長く回るメソッドの中で `AssemblyLoadContext.All` を数えると tier-0 の一時変数が世代を生かした。Roslyn を読むとホストは約 51 MB から約 120 MB になり、コンパイルの回数とともにゆっくり増える。
- M2 の Codex の見直しの B9-03: 既定のホストは `KOKE_POLICY_FD` を読んで消し、FD_CLOEXEC を付けてからポリシーを作るべきだが、`Program.cs` は先にポリシーを作っていた(`DefaultPolicy.Create()` を `RunAsync` の引数で呼ぶ)。

## 決定

1. **C# を 3 つの役に分ける**(m3-plan 4.5、A13)。
   - `CS/Koke.Policy.Host`(ライブラリ。Roslyn を知らない): セッション、wire と SDK の写し、世代、印、始まりの世代の組み立て。世代の DLL は `IGenerationSource`(`Cached(source)` と `BuildAsync(source)`)で受ける。
   - `CS/Koke.Policy.Compiler`(ライブラリ): Roslyn、参照の組、キャッシュ。公開は `IGenerationSource` の実装 `CompiledGenerations.Open(cacheDirectory, log)` だけで、ほかは internal。
   - `CS/Koke.Policy.Launcher`(実行ファイル。合成の根): 環境の場所を読み、Host、Compiler、組み込みの既定(`Koke.Policy.Default`)を結ぶ。Roslyn は、ソースを組み立てるときだけ読む(`CompiledGenerations.Open` を呼ぶ `[MethodImpl(NoInlining)]` の関数の中。場所がなければ Compiler の型に触れない)。
   - `CS/Koke.Policy.Default` は、今は実行ファイルのまま残す: M2 のセッションと門(`scripts/policy-host.sh` の publish、`check-cs.sh` の 4–6、`check-gpu.sh` の e2e、kokewm の e2e のスクリプトの試験)が `Koke.Policy.Default.dll` を起こすため。中身は組み込みの既定だけのホスト(`PolicyHost.RunAsync(DefaultPolicy.Create, "koke-policy-default")`)で、ソースを読まず何も言わない。Launcher はこれを組み込みの既定として参照する(実行ファイルのプロジェクトを参照する)。セッションを Launcher に替え、Default をライブラリにして skel の `Default.cs` をリンクするのは H5 と K2(`[policy] source` と、既定の argv の `Koke.Policy.Launcher.dll`)。

2. **SDK の公開 API は SDK の型だけでできる**(H1。ADR-022 決定 16、m3-plan 3 の 50)。
   - SDK は自前の不変の型を持つ: `WindowId`、`OutputId`、`Rect`、`Size`、`Point`(record struct)、`HeadIdentity`、`OutputInfo`、`WindowInfo`、`Home`、`World`、`ManageHints`、`ActivationToken`、`BindingDecl`、`BindingFlags`、`RefusedBinding`(record)と列挙(`WindowState`、`KeyboardOwner`、`DecorationMode`、`ChangeReason`、`SessionState`、`BindingRefusal`。値は `.proto` と同じ)。要求、答え、事象、命令、バインドの動作は閉じた record の階層(`Request.Manage | Binding | Activate`、`Reply.Manage | Run | Allow`、`Event.WindowMapped …`、`Command.Place …`、`BindingAction.OnFocused | Callback`、`WindowAction.Close …`。基底の構築子は `private protected`)。一覧を持つ record(`World`、`Command.SetBindings`、`Command.Spawn`、`Reply.Run`、`Event.OutputsChanged`、`Event.BindingsRefused`、`Decision`)は一覧の中身で等しさを比べる。
   - `IPolicy { Decision Decide(World, Request); IReadOnlyList<Command> Notify(World, Event); IReadOnlyList<Command> Connected() }`。`Decision(Reply, Along)` は答えと、それと一緒に決めた命令の組で、M2 の `TakeCommands()` を置き換える(ADR-022 決定 20 の H1 の分。段 1 では、ホストが `Along` を今のとおり答えの直前の別の `Commands` で送る)。
   - `[PolicyEntry] public static IPolicy Create(PolicyContext context)` がソースの入口。`PolicyContext` は kokeWM が選んだ契約の段(`ProtocolVersion`)と、kokeWM のログに入る書き先(`Log`。ホストの標準エラー)を持つ。既定のポリシーも同じ形(`DefaultPolicy.Create(PolicyContext)`)。`PolicyBuilder.On<TEvent>` は事象の型で受ける(前は Wire の列挙)。
   - SDK の版の印 `[assembly: KokeSdkApi(1)]`(m3-plan 3 の 39)。この API が 1 で、足すたびに上げ、消さずに `Obsolete` で残す。
   - SDK は Koke.Policy.Wire と Google.Protobuf を参照しない(csproj に参照がない)。wire と SDK の型の写しはホストの `WireMapping`(internal)にある。kokeWM が必ず送るメッセージのフィールド(窓の矩形、出力のモニタ)が欠けていれば既定の値で読む(ADR-018 の検査は kokeWM の側)。知らない種類の要求と事象は SDK に渡さず、ホストが空の命令で答える(M2 と同じ wire の振る舞い)。
   - **既知の差(C5-06。minor、M3 に送る)**: 一覧を持つ record(`Command.Spawn`、`Command.SetBindings`、`Reply.Run`、`Decision`)と `World` の `init` は、渡された一覧を写さずに持つ。SDK の中でも `Changes.Commands` は内部の `List<Command>` を返し(`PolicyBuilder` がそれを `Decision.Along` に入れる)、`Changes.Restack` は `List<WindowId>` を `World.Stack` に入れる。呼び手が後から一覧を変えると、オブジェクトの中身と等しさが変わる(ホストの状態と kokeWM は壊れない: ホストは `Decide` と `Notify` の戻りを同期で wire に写し、`WireMapping` が作る一覧は読み取り専用)。SDK の API を確定する(3 の 50)ときに、公開の形を変えずに写す(positional record は同名の性質で `[.. Argv]` のように写し、`Changes` は読み取り専用の包みを返す。`ImmutableArray` は公開の型が変わるので使わない)。
   - 試験(xunit。`SdkApiTests`): SDK の公開の型のどのシグネチャ(基底、インターフェース、フィールド、性質、事象、構築子とメソッドの引数と戻り。配列の要素と型引数も)も Wire と Google.Protobuf の型を名指さず、SDK のアセンブリがその 2 つを参照しない。M2 の SDK では 2 本とも赤(記録は git の外の `target/m3-0/wave1b/csharp-logs/red-h1-sdk-api.log`)。

3. **ポリシーはソケットを持ってから作る**(B9-03)。`PolicyHost.RunAsync(Func<PolicyContext, IPolicy> create, name)` と `RunAsync(HostSetup)` は、`KOKE_POLICY_FD` を読んで環境から消し、`InheritedSocket.Take` で FD_CLOEXEC を付けてソケットとして持ち、warm-up の後にセッションを始め、ポリシーは `Welcome` の後に作る(`PolicyContext` に kokeWM の選んだ段を入れるため。決定 2)。組み立て役(`HostSetup.Generations`)も `Func<IGenerationSource>` で受け、Hello の後に、始まりの世代を申し出るタスク(決定 11)の中で作る(Roslyn の読み込みと参照の組で Hello を遅らせない。Debug の Launcher の計りで、ソースのある起動の Hello までの増しが約 140 ms から約 40 ms(印の fsync)になった。`HostTests.HelloDoesNotWaitForWhatBuildsTheSource`。記録は git の外の `target/m3-0/wave1b/csharp-rv-logs/hello-timing.log`)。試験: `HostTests.ThePolicyIsBuiltAfterTheSocketIsTakenAndItsVariableCleared`(作るときに変数が消え、fd に FD_CLOEXEC がある。M2 の順に戻した写しで赤。`red-h1-b9-03.log`)。

4. **世代は collectible ALC に 1 つずつ置き、触るコードは小さい `NoInlining` のメソッドに置く**(H3。3 の 29、X4)。
   - `GenerationLoader.Load` は世代ごとの `AssemblyLoadContext(isCollectible: true)` に画像(PDB を埋め込んだ DLL)を `LoadFromStream` で読む。`Load(AssemblyName)` は null を返し、SDK とフレームワークは既定の ALC から解く(世代の `IPolicy` がホストの `IPolicy` と同じ型になる)。入口は `[PolicyEntry]` の付いた public static のメソッドがちょうど 1 つで、`IPolicy (PolicyContext)` の形でなければ読み込みの失敗。delegate に束ねられない入口(generic のメソッドか generic の型のメソッド、`IPolicy` を実装する値型を返すもの)と、アセンブリでない画像(`BadImageFormatException`)も読み込みの失敗で、入口を呼んだ例外も読み込みの失敗。`Load` の外へは `GenerationLoadException` しか出さない(C5-02: 前は束ねる時の `ArgumentException` と画像の例外がセッションの外まで抜けてホストが落ちた。見本 `GenericEntry`、`GenericTypeEntry`、`StructEntry`、`GenerationTests.AnImageThatIsNoAssemblyLeavesTheOneThatRuns`、`ASessionGoesOnAfterAGenerationThatDoesNotLoad`)。
   - 世代を放すとき(`Generation.Unload`)は ALC を `Unload` し、その WeakReference(trackResurrection)を数えに残す。読み込み、入口の呼び出し、放す、生きているかの確かめは、どれも `[MethodImpl(MethodImplOptions.NoInlining)]` の小さいメソッドで行い、長く回るメソッド(セッションのループ)は ALC を持たない。
   - 読み込みに失敗した世代の ALC も同じく `Unload` し、その WeakReference を同じ数えに残す(`GenerationLoader.LetGo` を両方の道が通る)。入口は投げる前にスレッドやタイマを始め、既定の ALC の事象に登録できるため(C5-03: 前は数えず、その世代は「4 つを超えたら 75」に入らなかった。見本 `HoldsItselfAndThrows`、`GenerationTests.AGenerationThatDidNotLoadCountsAsHeldWhileItIs`、`GenerationsHeldThatDidNotLoadAskForARestart`)。
   - 漏れは次の差し替えのときに数える(X4 の 5 の決まり): 最後に放した 1 つを除き(回収された後も、次の数えでそれより前の生きている世代を代わりに除かない。`GenerationTests.TheLastGenerationLetGoIsLeftOutOfEveryCount`)、まだ回収されていないものが 4 つを超えたときだけ、GC を 2 回(約 13–27 ms。差し替えの合間で、要求の道の外)してから数え直し、それでも 4 つを超えて生きていれば、ホストは起動し直しを求める(決定 11)。ふつうの差し替えでは GC を強いない。世代のスレッド、タイマ、既定の ALC の事象への登録が世代を生かす(試験の見本 `HoldsItself` は `AppDomain.ProcessExit` に自分の handler を登録する)。

5. **差し替えはメッセージを 1 つ扱い終えた合間に行い、バインドを必ず宣言し直す**(3 の 29。ADR-022 決定 15 の段 1)。
   - セッションは専用のタスクが接続を読んで受け箱(`Channel`)に流し(区切りの途中で読みを取り消さない)、組み立てた世代の申し出(`PolicySession.Offer`。どのスレッドからでも)も同じ受け箱に並ぶ。ループは受け箱から 1 つずつ取り、メッセージなら答え、世代なら差し替える。`Welcome` の前に申し出た世代は、最初のものが最初の世代になり、残りは始めた直後に順に差し替える。
   - 差し替えでは、新しい世代の `Connected()` の命令に `SetBindings` がなければ、空の `SetBindings` を先頭に足す(前の世代のバインドを残さない)。最初の世代は今のとおり(バインドを宣言しないポリシーは kokeWM のバインドをそのままにする。M2 と同じ)。段 2 からは `ResetDeclarations` に替える(ADR-022 決定 15)。

6. **CallbackId に世代を入れる**(3 の 29、F15)。ホストが送るどの `SetBindings` の callback も `(世代の番号 & 0xFFFF) << 16 | n`(n はポリシーの番号。SDK は 1 から数える)にする。世代の番号はホストのプロセスごとに 0 から数えるので、差し替えないホスト(Default の実行ファイル、ソースのない Launcher)の宣言は M2 と同じ番号のまま(既定のポリシーの Alt+Tab は FloatingPolicy と同じ callback 1。kokewm-core の試験 `the_csharp_default_host_serves_a_session` が FloatingPolicy の宣言を含むことを見る)。n が 65535 を超える宣言は、世代の最初の命令なら読み込みの失敗、後の命令なら例外として扱う(決定 7)。kokeWM から来た Binding の要求の上位 16 ビットが今の世代でなければ、ポリシーを呼ばずに空の命令で答える(差し替えの直前の押下が、新しい世代の別の callback に当たらない)。kokeWM は変えない(ホストの callback は番号によらずホストのもので、FloatingPolicy が番号で代わりに答えることはない。CP-M2-1 の F2、`KC/app/policy/failover.rs` の `a_late_binding_does_nothing`)。

7. **呼び出しごとに例外を封じる**(3 の 29。H1 の問い「空の答えを種類ごとに作るか、B9-02 に頼るか」)。
   - `Decide` と `Notify` が投げたら、例外(埋め込みの PDB でソースの行が入る)をログに書き、空の答えを返す。空の答えはどの要求にも `Reply { Commands {} }` にする。Binding にはそのまま正しい答え(何もしない)で、Manage と Activate には種類の違う答えなので、kokeWM はその場で FloatingPolicy の代わりの答えを当てる(B9-02、ADR-018 の Codex の見直しの追記の 2)。B9-02 に頼るのは、種類ごとに作る空の答え(原点に置く、activation を断る)より FloatingPolicy の答えの方が既知の良い振る舞いで、規則が 1 つで済むため。事象には命令を返さない。
   - 世代の入口(`Create`)か最初の命令(`Connected`)が投げたら、読み込みの失敗として今の世代を残す。今の世代が試用中なら、その試用も続く(pending をそのハッシュに戻す。決定 8 の表。C5-04)。
   - 同じ世代が続けて 3 回投げたら(答えた呼び出しで数え直す)、その世代をやめる: 試用中(決定 8)なら、試用の間も読み込んだまま持っていた前の信頼できる世代(なければ組み込みの既定)に戻し、ソースを隔離する。信頼できる世代(last-good)なら組み込みの既定に戻す(隔離はしない。落ち続けるならプロセスの終わりの数え(決定 8)が隔離する)。組み込みの既定は替えない。戻した世代のバインドは決定 5 のとおり宣言し直す。

8. **印**(3 の 29、A16)。`KOKE_POLICY_STATE` の私的なディレクトリ(決定 10)に 1 つのファイルで持ち、変えるたびに状態の全体を書いて flush し、rename し、ディレクトリも fsync してから先へ進む。遷移は rename 1 回なので、書いている途中でホストが終わっても(kill、電源断)、次の起動は遷移の前か後の状態だけを読む(C5-05。`MarkerTests.AChangeCutShortIsJudgedAsIfItEndedBeforeOrAfterIt` が、表のどの遷移も書き込みの各途中で切り、次の起動の判定が遷移の前か後の状態のものと等しいことを見る。印をファイルごとに書いていた前の形では 16 の遷移のうち 9 が赤。記録は git の外の `target/m3-0/cp/red/C5-05/`)。
   - ファイル: `state`(`MarkerFile`。行ごとに `running <hash>`(走っている世代のソースのハッシュ。組み込みは `builtin`)、`pending <hash>`(試用中のハッシュ)、`compiling <hash>`(試しでコンパイルしているソースのハッシュ。追記 M7 の 3 回目)、`last-good <hash>`、`quarantined <hash>`、`crashes <hash> <回数>`(正しく終わらなかった回数)。知らない行とハッシュでない値は読み飛ばす)と、`last-good/<hash>/`(ソースの写し。`state` を書く前に作る)。前の形(`running`、`pending`、`last-good/current`、`quarantine/<hash>`、`crashes/<hash>` の別々のファイル)は読まない(M3-0 の中だけの形で、配っていない)。
   - 状態の遷移(`MarkerRules`。xunit の表の試験 `MarkerTests`):

     | きっかけ | 変わること |
     |---|---|
     | 起動(前の実行が正しく終わった。`running` がない) | pending を消す(隔離しない。今のソースとして試し直す。A16) |
     | 起動(`running` が残り、pending がある) | pending を隔離する(試用中に終わった。pending を書いた後、入口を呼ぶ前後の終わりも) |
     | 起動(`running` がハッシュ、pending も compiling もない) | そのハッシュの数えを 1 足し、3 回目で隔離する(last-good なら last-good もなくなる) |
     | 起動(`running` が残り、compiling がある。追記 M7 の 3 回目) | compiling のハッシュの数えを 1 足し、3 回目で隔離する。ただし compiling が last-good なら何も数えない(追記 CP-M7-1)。走っていた世代(last-good でも組み込みでも)は数えない。pending もあれば、それは上のとおり隔離する |
     | 起動(`running` が `builtin`、compiling がない) | 何もしない |
     | 起動(どの場合も最後に) | pending と compiling なし、`running` = `builtin` |
     | 信頼できない世代を作る前(入口を呼ぶ前) | pending = そのハッシュ |
     | ソースのコンパイルの前(温めのコンパイルも。追記 M7 の 3 回目。last-good のソースも: 追記 CP-M7-1) | compiling = そのハッシュ |
     | 監視の始め(今のソースを読めたとき。追記 CP-M7-1) | 今のソースと last-good のほかのハッシュの数え(`crashes`)を消す |
     | そのコンパイルが終わった(できてもできなくても、例外でも) | compiling を消す(そのハッシュのとき) |
     | 世代が走り始めた | `running` = そのハッシュ。信頼できる世代(last-good、組み込み)なら pending も消す(試用中の世代と替わった) |
     | 入口か最初の命令が投げた | pending を、まだ試用中の世代のハッシュに戻す(なければ消す。C5-04) |
     | 試用中に 3 回続けて投げた | そのハッシュを隔離し、pending を消す |
     | 試用中の世代が 10 秒走り、要求に 1 つ答えた | last-good = そのハッシュ(ソースの写しを先に)、pending を消し、そのハッシュの数えを消す |
     | kokeWM がストリームを閉じた(`ExitClosed`)、ホストが起動し直しを求めた(75) | `running` を消し、そのハッシュの数えを消す(compiling も消す。追記 M7 の 3 回目) |

   - `running` を消すのは、上の 2 つの終わり方のコードの道だけで、`AppDomain.ProcessExit` や finally では消さない(`Environment.Exit(0)` も ProcessExit を走らせ、印が捕まえるはずの終わり方を隠すため。F10)。75 の終わりでも消すのは、ホストが自分で選んだ終わりで、走っていた世代のせいではないため(消さなければ、メモリの上限で 3 回起動し直すと良い世代が隔離される)。
   - 試用の 10 秒と 1 つの要求は、要求に答えたときとどのメッセージの後(kokeWM は 1 秒ごとに ping を送る)にも確かめる。時計は `TimeProvider`(試験は手で進める)。
   - last-good と同じハッシュの世代は試用にしない(pending を書かない)。

9. **コンパイル**(H2。3 の 29)。
   - `PolicyCompiler` は名前のある専用のスレッド(`koke-policy-compiler`)で 1 つずつコンパイルする。そのスレッドだけを `setpriority(PRIO_PROCESS, gettid(), 19)` で最も低くする(Linux の `Thread.Priority` は効かない)。`concurrentBuild: false`(スレッドプールはセッションのもの)。X4 では置き場も nice も測れる差を作らなかったが、コアの少ない機械で kokeWM と取り合わないため。
   - ライブラリ、`OptimizationLevel.Release`、nullable は有効、deterministic、言語の版はこの Roslyn の既定(5.9.0 では C# 14.0)、定義なし。SDK の ImplicitUsings と同じ 7 行の `global using`(IDE のプロジェクトと同じに書けるように。`Koke.Policy.Sdk` は足さない)。PDB は埋め込み(例外の行が出る)。アセンブリの名前は `koke-policy-<ハッシュの先頭 16 桁>`。
   - 診断は警告と誤り(抑止したものを除く)を、誤りを先に、`path(line,col): error CSxxxx: message`(path はソースのファイルのパス、行と列は 1 から)の行にする。Roslyn の各言語の資源の dll は配らない(`SatelliteResourceLanguages` が `en`)ので、文は英語。

10. **参照、キャッシュ、置き場の検査**(H2。3 の 30、3 の 31、A10)。
    - フレームワークの参照は、走っているランタイムと同じ major.minor の targeting pack(`<dotnet>/packs/Microsoft.NETCore.App.Ref/<版>/ref/net<major>.<minor>`。いちばん新しい版)。なければ走っているランタイムのディレクトリの TRUSTED_PLATFORM_ASSEMBLIES に下がり、その理由をログに 1 回書く。
    - SDK の参照は、組み立て役を作るとき(ホストの始め)に、読み込んだ SDK のアセンブリのファイル(`Assembly.Location`)を読んだバイト列から `MetadataReference.CreateFromImage` で作って持ち続け、後からファイルを読まない。
    - **既知の差(C5-01。minor、M3 に送る)**: 実装は SDK の参照を Hello の後に組み立て役を作るとき(`CompiledGenerations.Open` → `ReferenceSet.Load`)に作り、キャッシュの key の MVID は読み込み済みのアセンブリから、参照のバイト列はそのときのファイルから別々に取る。ホストの起動から組み立て役を作るまで(数百 ms)にパッケージの更新が SDK のファイルを置き換えると、2 つが別のファイルから来うる(起きても `Create` の `MissingMethodException` か呼び出しごとの例外で止まり、汚れたキャッシュの key は古い MVID なので次の起動は使わない)。H2 の残りで、Launcher の始めに SDK の画像を読んで PEReader の MVID を読み込み済みのものと比べ、そのバイト列を `ReferenceSet` に渡す形に直す。
    - **計画からの違い**: Koke.Policy.Wire と Google.Protobuf は参照に入れない(3 の 30 は Sdk、Wire、Google.Protobuf)。SDK がその 2 つを名指さなくなった(決定 2)ので要らず、入れると利用者のソースが wire の型に依れてしまい、決定 2 の意味がなくなるため。
    - キャッシュは `KOKE_POLICY_CACHE/<key>/policy.dll`。key は「`kokewm-policy-cache 1`、ソースのハッシュ、SDK の MVID、Wire の MVID、Roslyn の informational version、言語の版、定義、フレームワークの参照の出どころ(`targeting pack <版>` か `runtime <版>`)」の SHA-256(16 進の小文字 64 桁)。MVID は読み込んだアセンブリのもの。書くのは私的な一時のディレクトリに書いて flush し、rename で置く(同じ key を同時に書いたら先のものを残す)。コンパイルできなかったソースは置かない。
    - ソースのハッシュ(`SourceSet.Hash`)は、ソースのディレクトリの `*.cs`(`bin`、`obj`、隠したディレクトリ、symlink は見ない)を名前の順に、名前と中身をそれぞれ長さつきで足した SHA-256。
    - キャッシュと印のディレクトリは私的でなければ使わない(`PrivateDirectory`): なければ 0700 で作り、あれば statx で symlink を追わずに見て、ディレクトリで、所有者がこのユーザーで、group と other が書けないこと。キャッシュは読むたびに、そのディレクトリと key のディレクトリを見直す。ホストはそこから読んだものを実行するので、ほかのユーザーが書ければこのユーザーとしてコードを走らせられるため。
    - last-good は DLL でなくソースのハッシュとソースの写しで持ち、DLL はキャッシュから引く。key が外れれば(パッケージの更新で SDK や Roslyn が替わった)写しをコンパイルし直す(その間は組み込みの既定。試験 `ASourceCompiledAgainstAnotherSdkIsCompiledAgain`)。

11. **始まりの世代と、起動し直しを求める道**。
    - `GenerationFeed`(ホスト。Hello を待たせない): last-good がキャッシュにあればすぐ申し出て、なければ写しからコンパイルし直して申し出る(A10。key が外れた後も、今のソースの試用が落ちたときの戻り先を last-good にするため。`FeedTests.TheLastGoodIsBuiltAgainBeforeTheSourceWhenTheCacheLostIt`)。次に、今のソースが隔離されておらず last-good と違えば組み立てて申し出る(コンパイルが要れば専用のスレッドで。冷えた最初の 1 回は約 1.8 s で、その間は last-good か組み込みの既定が答える)。今のソースが隔離されていれば、そう書いて組み立てない(保存し直せば H5 の監視が試し直す)。コンパイルできなければ診断をログに書き、走っている世代を続ける。保存のたびに組み立てること、キャッシュが当たったときに Roslyn を温める 1 回のコンパイル、状態のファイルと通知は H5。
    - warm-up(M2 の X2。Hello の前に、私的な socketpair の上で全種類のメッセージを流して JIT を温める)は、SDK の部品(規則、配置、バインドと callback、巡回、workspace、事象の handler)で作った自前のポリシーで回す。SDK を自前の型にした後、M2 の warm-up(部品を使わない小さいポリシー)では部品のコードが冷えたまま kokeWM の最初の要求に当たり、負荷の高い機械(負荷平均 22–25。ほかの作業者のビルド)で、適合の試験の最初の Alt+Tab の答えが 58.7 ms と期限の 50 ms を超えた。部品を温めた後、同じ負荷で最も遅い答えは 0.74 ms(binding。`target/m3-0/wave1b/csharp-logs/check-cs.log`)。本物のポリシーは warm-up で呼ばない(M2 のとおり)。
    - 終了コード(ADR-020 の追記): 0 は kokeWM がストリームを閉じた、1 は接続の失敗かプロトコルの違反、2 は使えるソケットがない、75(EX_TEMPFAIL)はホストが起動し直しを求めた。75 は差し替えの後に、放した世代が 4 つを超えて生きているとき(決定 4)と、working set が 300 MiB(既定。3 の 29 の例の値。Roslyn と JIT はコンパイルのたびに少しずつ増える)を超えたときに、メッセージの合間でセッションを終えて返す。75 を失敗に数えずに待たずに起こすこと、閉じていないのに 0 で終わったら失敗に数えることは kokeWM の側で、H4(Supervisor の `ExitKind::RestartWanted` と `ServiceSpec` の写像)。それまでの kokeWM は 75 も失敗に数えて起こし直す(待ちつき、20 秒に 5 回で諦める)が、75 になるのは数百回のコンパイルの後か、世代を漏らすポリシーを 5 回保存したときだけで、続けては起きない。

12. **場所は kokeWM が渡し、ホストは探さない**(3 の 32)。Launcher は `KOKE_POLICY_SOURCE`、`KOKE_POLICY_STATE`、`KOKE_POLICY_CACHE` を読み、3 つとも絶対パスのときだけソースを組み立てる。1 つでも欠ければ組み込みの既定だけで動き、それを 1 回ログに書く(印もキャッシュも持たない)。印かキャッシュのディレクトリが使えなければ(私的でない、作れない、印が読めない)、同じく組み込みの既定だけにして書く(`HostTests.MarkersTheHostCannotReadLeaveTheBuiltInPolicyServing`)。`KOKE_POLICY_STATUS` と、kokeWM が `Dirs` からこれらを渡すことは H5。

## 検討した代替案

- **空の答えを要求の種類ごとに作る**(Manage には原点に置く答え、Activate には断る答え): 作った答えはどれも FloatingPolicy の答えより悪く、規則が要求の種類ごとに増える。kokeWM は種類の違う答えをもう代わりの答えにしている(B9-02)。
- **SDK の型を Wire の生成の型のままにし、壊す変更を deprecated で避ける**(m3-plan 2.4 の削る順の H1): K2 の雛形が写された後に `.proto` の足し算が利用者のソースに出る。段の差(差分の World、ポインタ)を SDK が吸収できない。
- **写しを SDK の中に置き、Host に InternalsVisibleTo で見せる**: SDK が Wire と Google.Protobuf に依存し続け、利用者のコンパイルの参照にも要る。写しは wire を話す側(ホスト)の仕事で、SDK の公開の型だけで書ける。
- **利用者のコンパイルに Wire と Google.Protobuf も参照させる**(3 の 30 のとおり): 決定 10 の違いの理由。
- **差し替えのたびにすぐ GC を強いて、消えなければ漏れとする**: 1 回 13–27 ms の停止が保存のたびに入り、アンロードは GC 1–2 回かかるので誤って数える(X4 の 5)。
- **試用の間も前の世代を持たない**(戻すときに last-good をコンパイルし直す): 戻るまでに最大 1.8 s かかり、その間は組み込みの既定のバインドになる。持っておく世代は約 70 KB(X4)。
- **印をファイルごとに持ち、決まった順に書く**(H3 の最初の形): 遷移が複数のファイルにまたがり、途中で終わると一段甘い状態が残る(試用中の悪い終わりで pending を消した後、quarantine を書く前に終わると、次の起動は隔離せずに数えを 1 足すだけ)。どの遷移にも合う 1 つの順はない(正しい終わりの後の pending(A16)は pending を running より先に消す必要があり、試用中の悪い終わりは quarantine を pending より先に書く必要がある)。遷移ごとの順を決めるより、1 つのファイルの rename の方が規則が少ない(C5-05)。
- **pending を起動をまたいで残す**: 前の実行が正しく終わった後に pending があると、次の実行がその世代を走らせずに正しく終わらなかったときにも隔離されてしまう。起動のたびに消し、今のソースを試し直す(多くは同じハッシュ)。
- **Default を今ライブラリにし、Launcher だけを実行ファイルにする**: M2 のセッションのスクリプト、門、kokewm の e2e の試験の DLL の名前が一度に変わり、H5 と K2 の前に kokewm-core の外の多くに触る。

## 結果

- 良い点
  - 利用者のソースは SDK の公開 API だけに依る。wire の型と Google.Protobuf が変わっても、ソースは変わらない(ADR-022 決定 16)。
  - 壊れたソース(コンパイルの誤り、入口の例外、続けて投げる世代)でホストは落ちず、走っている世代か前の世代が答え続ける。投げた呼び出しは FloatingPolicy の答えになり、期限を待たない。
  - 捕まえられない終わり方(stack overflow、FailFast、`Environment.Exit`、kill)も、次の起動の印の規則が隔離し、同じソースで落ち続けない。正しいログアウトの直前に保存したソースは捨てない(A16)。
  - パッケージの更新の後も、キャッシュの key と last-good のソースの写しで、古い SDK に向けた DLL を読まない。
- 悪い点・影響
  - ソースを組み立てるホストは Roslyn で約 120 MB になり、コンパイルとともに増える(上限で 75)。組み立てないホスト(場所のない Launcher、Default)は Roslyn を読まない。
  - kokeWM の側(H4)が入るまで、75 は失敗に数えられる。
  - 実行ファイルが 2 つある(Default と Launcher)。H5 と K2 でセッションを Launcher に替えるまで。
  - 世代の漏れは次の差し替えまで見えず、そのときに GC を 2 回強いることがある。
  - 例外の封じ込めは捕まえられる例外だけで、止まる(無限ループ)、stack overflow、`Environment.Exit` は H4 の見張りと印に任せる。

## 追記: M3 の K2(2026-10-10)— skel の雛形と SDK の版の印

m3-plan の K2、3 の 34、39、4.5 と決めること 6(雛形のライセンス。(a) で承認済み)に基づく。決定は変えない。

1. **既定のポリシーの原本は skel の `Default.cs` 1 つ**(4.5): `CS/Koke.Policy.Default/DefaultPolicy.cs` を `data/skel/policy/Default.cs` へ移し、`Koke.Policy.Default` はそれをリンクとしてコンパイルする(`<Compile Include="../../data/skel/policy/Default.cs" Link="Default.cs" />`)。内蔵の既定と、ユーザーの `~/.config/kokewm/policy/` に写す雛形がずれない。`Koke.Policy.Default` は M2 のセッションと門のために実行ファイルのまま(決定 1 の後の注のとおり。ライブラリにしてセッションを Launcher に替えるのは H5)。雛形のライセンスは GPL-3.0-or-later のままで、「写しは自由に編集してよい」の 1 行を頭に足した(決めること 6 の (a))。
2. **SDK の版の印と skel**(3 の 39): SDK の `[assembly: KokeSdkApi(1)]`(H1 で入れた `CS/Koke.Policy.Sdk/IPolicy.cs` の `KokeSdkApiAttribute`)に、skel を結んだ。skel の `skel.toml` の `sdk_api` が雛形の書かれた版を言い、kokeWM は写すたびに manifest に記録する(ADR-020 の追記 M3 の K2 の 2)。xunit の `SkelTests` が、`skel.toml` の値と SDK の印が同じこと、skel の `policy/` がホストのコンパイラ(`PolicyCompiler`)で診断なしに通り世代として読めることを確かめる(試験の出力に `data/skel/**` を `skel/` として写す)。
3. **IDE の雛形 `data/skel/policy/Policy.csproj`**: IDE の補完と診断だけのためで、kokeWM はこのファイルを読まない(ホストは `*.cs` だけを読み、`bin`、`obj`、隠しディレクトリを見ない。`SourceSet.Read`)。Sdk、Wire、Google.Protobuf を `HintPath` で `$(KokePolicyLibDir)`(既定 `/usr/lib/kokewm/policy`。同じ名前の環境変数か `-p:` で上書き)から参照し(`Private=false`。2026-12-12 に改めた、judgment-log 151 章の CP3 の段 UL。U1210#2: 今は Sdk と既定のパッケージだけで、Translate を analyzer に持つ。決定 10 のとおり kokeWM のコンパイラは Wire と Google.Protobuf を渡さないので、前の雛形では Wire の型を名指すポリシーが IDE で通り kokeWM では組めなかった。前に写した利用者の雛形は前の参照のまま。xunit の `SkelTests` が参照の組をコンパイラの `ReferenceSet` と照らす)、言語の設定はホストのコンパイラと同じ(net11.0、C# 14.0(ホストの Roslyn に合わせて `LangVersion` を明示)、Nullable、ImplicitUsings。前処理の記号は定義しない: SDK の TRACE、DEBUG、RELEASE と枠の NET… の記号を切る。2026-10-10、CP-M3-1a の D4-04)。IDE のビルドは `$XDG_CACHE_HOME/kokewm/ide/`(絶対の `XDG_CACHE_HOME` だけ。相対のものは XDG の仕様と kokeWM の `Dirs` と同じく無視する。D4-06。なければ `~/.cache/kokewm/ide/`)に出し(SDK の props を明示に import する前に `BaseIntermediateOutputPath` と `BaseOutputPath` を決める)、ユーザーの設定のディレクトリ(dotfiles)に `bin/` と `obj/` を作らない。`check-cs.sh` の 7) が、`scripts/stage.sh` で publish した lib に向けて `-warnaserror` でビルドし、skel に何も残らないことを確かめる。同じ 7) が、どの記号でも `#error` になるファイルを足した写しをビルドし(D4-04)、`XDG_CACHE_HOME=cache` での `BaseOutputPath` と `BaseIntermediateOutputPath` が `$HOME/.cache` の下になることを評価で確かめる(D4-06)。
## 追記: M3 の H4(2026-10-10、M3 の波 3)

m3-plan の H4(3 の 29 の「止まったときの見張り」と SIGTERM の handler、kokeWM の側の終了コードの写像)を入れた。kokeWM の側(`ExitKind::RestartWanted` と `ServiceSpec::exit`)は ADR-020 の追記 M3 の H4。ここでは決定 8 と 11 に足すこと。

1. **見張り**(`CS/Koke.Policy.Host/Watchdog.cs`): ソースから組み立てた世代の呼び出し(入口の `Create`、最初の命令の `Connected`、`Decide`、`Notify`)を、セッションのスレッドが始めと終わりで知らせ(`GenerationalPolicy.Watched`)、見張りのスレッド(`koke-policy-watchdog`、10 ms ごと)が見る。1 つの呼び出しが `Watchdog.Limit`(100 ms)を超えたら 1 回だけ、ホストの決めた動作を呼ぶ。ホスト(`PolicyHost.Hung`)は理由を標準エラーに書き、印に「止まった」を書いて(下の 2)、`Environment.FailFast` で終わる(呼び出しは止められない)。kokeWM は FailFast(SIGABRT)を失敗に数えて backoff の後に起こし、次のホストはそのソースを組み立てない。100 ms は kokeWM が切る(期限 50 / 100 ms を 3 回続けて外す)より下で、X4 のコンパイルと GC の遅れ(最大 17 ms)より十分上。
   - 組み込みの既定は見張らない(信頼する世代で、隔離もできない。負荷の高い機械で既定の答えが遅れても、ホストを落とさない)。見張りがあるのは印を持つホスト(ソースを組み立てる Launcher)だけで、Default の実行ファイルとソースのない Launcher にはない。
2. **印の規則に足したもの**(決定 8 の表に足す行。`MarkerRules`):

   | きっかけ | 変わること |
   |---|---|
   | 見張りが止まった呼び出しを捕まえた(ホストはすぐ終わる) | その世代のハッシュを隔離し(last-good なら last-good もなくなる)、pending と `running` を消す(この終わりはもう判定した。次の起動は何もしない。compiling も消す: 追記 M7 の 3 回目) |
   | SIGTERM(呼び出しの合間) | `running` を消し、そのハッシュの数えを消す(kokeWM の終了と同じく正しい終わり。pending は残り、次の起動で試し直す。A16) |
   | SIGTERM(呼び出しの最中) | 変えない(悪い終わりとして次の起動が判定する: 試用中なら pending を隔離、でなければ数えを 1 足す。コンパイルの試し(compiling)があれば、数えるのは走っていた世代でなくそのソース: 追記 M7 の 3 回目、確かめ手。judgment-log 98.5 の J-5857) |

   - 注(2026-11-23、追記「M7 の普段使いの直し 5」): 表の SIGTERM の 2 行は SIGHUP にも同じく効く(報告のログアウトではホストに両方が届いた)。ポリシーの handler が取り消した信号はホストを終わらせないので、どちらの行も当てない。見張りが捕まえた止まりは、信号の変更の後でも 1 行目のとおり書く(同じ追記の 5)。
   - 見張りと SIGTERM の変更は「最後の変更」で、その後は印を変えない(`PolicyMarkers` は変更をロックの中で行い、最後の変更の後は何もしない。last-good に上げる途中なら、ソースの写しは作っても前の last-good の写しを消さない)。ホストが終わるまでセッションのスレッドが走り続けて、止まった世代の後の `Activated` や、切られた後の EOF の `ExitClosed` の道の `EndWell` が、書いた判定を消さないため(m3-plan 3 の 29 の「kokeWM の切断と競っても印が残る」)。
   - SIGTERM の handler は `PosixSignalRegistration` で、印の変更の後は取り消さず既定の動作で終わる。SIGTERM は kokeWM の再起動の求め、接続の departure、kokeWM の終了で来る(ADR-020 決定 1)。呼び出しの合間なら世代のせいではないので、正しい終わりにする。これがないと、ログアウトのたびに `running` が残り、last-good が 3 回のログアウトで隔離され、試用中のソースはログアウトで隔離された(A16 の穴。`ProcessTests.ASigtermBetweenCallsEndsTheRunWell` が M3-0 の形で赤)。呼び出しの最中の SIGTERM は、kokeWM が遅い答えで切った後の終わりでありうるので、その世代の悪い終わりとして残す(ログアウトがたまたま呼び出しに当たったときは、last-good の数えが 1 増えるだけで、次の正しい終わりで消える)。
3. **試験**(xunit): `WatchdogTests`(限界を超えた呼び出しだけを 1 回、返った呼び出しは数えない、見張りのスレッドが捕まえる、限界は 100 ms)、`GenerationTests.ADecisionOfASourceThatRunsPastTheLimitIsCaught` と `TheBuiltInPolicyIsNotWatched`、`MarkerTests` の表の 3 行(止まった試用、止まった入口、止まった last-good。書き込みの途中で切っても前か後の判定になる)と `AfterAHangTheMarkersChangeNoMore`、`ASigtermBetweenCallsEndsTheRunWell`、`ASigtermDuringACallLeavesTheRunEndedBadly`、本物のプロセスの `ProcessTests.ASigtermBetweenCallsEndsTheRunWell`(試用中の Launcher に SIGTERM を送ると、`running` が消え pending が残り、次の起動で隔離されない)、`ASourceThatHangsIsPutAsideAndTheHostEnds`(入口が戻らないソースは隔離され、ホストは 0 でない終了で終わる)と `AHostThatOutgrewItsMemoryEndsWith75`(400 MiB を持つソースを差し替えたホストは 75 で終わり、ソースは隔離されない)。見本 `Samples/Sleeps.cs`、`Samples/HangsAsItStarts.cs`、`Samples/Hog.cs`。赤の記録は git の外の `target/m3/wave3a/red/H4-csharp-watchdog-sigterm/`。kokeWM の監督の下の e2e は ADR-020 の追記 M3 の H4 の 3。
4. **75 の終わりでは接続をプロセスの終わりまで閉じない**(`PolicyHost.ServeAsync`): 前はセッションを終えるとすぐソケットを閉じ、それからランタイムが終わるまで数十 ms あった。kokeWM はその間に接続の departure を聞いて「接続を失った」として SIGTERM を送り、ホストは SIGTERM の既定の動作で終わって、終了コードが 75 でなくなった(失敗に数えられた)。e2e `a_host_that_outgrew_its_memory_starts_again_without_a_failure` が赤(git の外の `target/m3/wave3a/red/H4-e2e-restart-race/`)。起動し直しを求めるときは、ソケットを静的な場所に持ったまま返し、プロセスの終わりで kernel が閉じる(kokeWM がその departure を先に聞いても、SIGTERM は終わったプロセスに届かない)。ほかの終わり方(kokeWM が閉じた、失敗)は今のとおりすぐ閉じる。
5. **結果の「悪い点」の改め**: 「kokeWM の側(H4)が入るまで、75 は失敗に数えられる」は H4 で解けた(75 は失敗に数えず、待たずに起こす。10 分に 3 回を超えたら失敗)。「止まる、stack overflow、`Environment.Exit` は H4 の見張りと印に任せる」は、止まるものは見張りが、ほかは決定 8 の印が受ける。頼まれずに 0 で終わったホスト(`Environment.Exit(0)`)は kokeWM が失敗に数えて起こし直し、次の起動が印で判定する。

## 追記: M3 の H5(2026-10-10、M3 の波 3 の後半)

m3-plan の H5(3 の 29 の温め、3 の 32、4.5 の `PolicySource` と `StatusReport`)と、`docs/design/cp-m3-1a-review.md` と judgment-log の 13 章が CP-M3-1b に送った H4 の 3 つの開いた項(差し替えてすぐメモリの上限を超えるソース、見張りの Create と Load の限界(J-338)、SIGTERM の規則(J-328))を入れた。kokeWM の側(`[policy]`、`app::policy_host`、`ServiceSpec::vars`、記録の錠)は ADR-020 の追記 M3 の H5。決定 8、11、12 と追記 M3 の H4 の 1、2 に足す。

1. **ソースの監視**(`CS/Koke.Policy.Host/PolicySource.cs`、internal): ソースのディレクトリを再帰で `FileSystemWatcher` で見て、書き込みが 200 ms(`PolicySource.Debounce`)静かになったら 1 回「変わったかもしれない」と言う。IDE のビルド(`bin`、`obj`、隠しディレクトリ)とエディタのファイル(隠したもの、`.cs` でないもの)は変化にしない(`SourceSet.Read` が読まないもの。拡張子のない名前は消えたサブディレクトリでありうるので変化にする。追記 CP-M3-1b の直し E3 の 4 で、事象の種類ごとの規則に改めた)。ディレクトリの名前を親でも見て、同じ名前のディレクトリが作り直されたとき(rename、削除と mkdir)と、ディレクトリへの symlink が付け替えられたとき(dotfiles の checkout)は、今の場所を見直す(M2 の Codex の見直しの B5-09 と同じ穴。m3-plan 5 章の H5 の条件)。まだないディレクトリは親から見て、作られたら見る。親がなければ見ない。言われた側は読み直してハッシュで比べるので、何も変わらない変化は安い。試験 `PolicySourceTests`(一度だけ言う、IDE とエディタのファイル、置き換えたディレクトリ、消して作り直したディレクトリ、付け替えた symlink(前の先は見ない)、後で作るディレクトリ。赤の記録は git の外の `target/m3/wave3b/red/H5-PolicySource/`)。
2. **保存のたびの組み立て**(`GenerationFeed.WatchAsync`。決定 11 の「保存のたびに組み立てること」): 監視を読む前に始め、始まりの世代(決定 11 のまま)を申し出た後、保存のたびにソースを読み直し、前に読んだハッシュと同じなら何もしない。隔離されたハッシュなら組み立てず、そう言う(変えて保存すれば試す)。そうでなければ組み立てて申し出る(差し替えは決定 5 のまま)。コンパイルできなければ診断をログと報告(下の 4)に出し、走っている世代を続ける。保存の知らせは容量 1 のチャネルで、組み立ての間の保存はまとめて 1 回読む。`[policy] watch = false`(`KOKE_POLICY_WATCH=0`)なら監視せず、始まりの世代だけ(M3-0 と同じ)。試験 `FeedTests` の `ASavedSourceIsBuiltAndOffered`、`ASaveThatDoesNotCompileIsReported`、`ASaveOfASourcePutAsideIsNotBuilt`、本物のプロセスの `ProcessTests.TheLauncherBuildsEachSaveAndSaysHowItFares`、`WithoutWatchingASaveIsNotBuilt`。
3. **キャッシュが当たったときの温め**(3 の 29): `IGenerationSource.WarmUpAsync(source)` を足した。監視するホストは、始まりの世代を申し出た後に 1 回呼ぶ(今のソース、なければ last-good)。`CompiledGenerations` は、そのプロセスでまだ何もコンパイルしていないとき(キャッシュがすべて持っていた)だけ、コンパイラの専用のスレッドで 1 回コンパイルし、結果はキャッシュにも申し出にも使わない。最初の保存のコンパイルが冷えた 1.8 秒にならない(X4)。監視しないホストは呼ばないので、キャッシュが当たれば Roslyn を JIT しない(Roslyn のアセンブリはキャッシュの key のために読む: 計画の「watch が無効なら Compiler を読まない」からの違い)。試験 `CompilerTests.AWarmUpCompilesOnceWhenNothingWasCompiled`、`FeedTests.AWatchingHostWarmsTheCompilerUp`。
4. **報告**(`CS/Koke.Policy.Host/PolicyReport.cs`。3 の 32 の「誤りは 3 か所に出す」の 2 と 3): `IPolicyReport { Running(number, hash, onTrial); Failed(hash, problem, details) }` を `GenerationalPolicy`(走り始めた世代、読み込みの失敗、入口と最初の命令の例外、試用の失敗、組み込みへの戻り、メモリ)と `GenerationFeed`(コンパイルの誤り、隔離されたソース)とホスト(見張りが捕まえた止まり)が呼ぶ。
   - `StatusReport`: `KOKE_POLICY_STATUS` の JSON(`host`、`pid`、`source`、`generation`、`policy`(ハッシュか `builtin`)、`on_trial`、`problem { policy, what, details[] }` か null)。変わるたびに隣の一時ファイルに丸ごと書いて rename する。ディレクトリ(表示ごとの `kokewm-<表示>/`)はなければ 0700 で作り、私的でなければ書かない(`PrivateDirectory`)。新しいソースが走り始めたら(試用)問題を消し、信頼する世代へ戻ったときは戻した理由の問題を残す。書けなければ 1 回ログに書き、もう書かない。ソースのないホスト(`builtin`)も、変数があれば書く(`policy` は `builtin`)。
   - `DesktopNotifier`(`[policy] notify = true`、`KOKE_POLICY_NOTIFY=1`、印を持つホストだけ): 問題ごとに `setsid notify-send --app-name=kokeWM "kokeWM: the policy <what>" "<ハッシュ>\n<最初の 3 つの詳細>"` を起こし、待たず、2 秒(`DesktopNotifier.Limit`)で止める。`setsid` で自分のセッションにするのは、失敗したホストの group を kokeWM が終わらせる(ADR-026 決定 2)ので、group の member のままでは止まりや 75 の通知が届く前に終わるため。起こせなければ 1 回ログに書き、もう試さない。既定は切(決めること 9)。
   - 試験 `StatusTests`(状態と問題、戻りで問題を残す、書けないファイル、通知の引数、止まる通知を止めて待たない、ない通知のコマンドは 1 回だけ言う。通知の試験は偽の `notify-send` のスクリプトで、本物のバスに通知を出さない)、`GenerationTests.TheReportHearsWhatRunsAndWhatFails`。
5. **Launcher の変数**(決定 12 の H5 の分): `KOKE_POLICY_STATUS`(絶対パス。ソースの有無によらない)、`KOKE_POLICY_WATCH`(`0` で監視しない。既定は監視)、`KOKE_POLICY_NOTIFY`(`1` で通知)を読む。3 つの場所が揃わないときの 1 行は「KOKE_POLICY_SOURCE, KOKE_POLICY_STATE and KOKE_POLICY_CACHE are not all set; the built-in default policy runs alone」(`builtin` も変数を渡さないので、「kokeWM sets them」を外した)。変数のないホストは `XDG_CONFIG_HOME` などを読まず、状態とキャッシュの下に何も書かない(3 の 32。`ProcessTests.TheLauncherWithoutItsPlacesReadsNoneOfTheUsers`、e2e の `nested_policy_hot_reload` の後半)。
6. **差し替えでメモリの上限を超えさせたソースは試用の失敗**(CP-M3-1b の開いた項。決定 8 の表に足す行。追記 CP-M3-1b の直し E3 の 1 で、最初の世代と起動しなかったソースに広げた): 差し替えの前の working set が上限以下で、差し替えた後に上限を超え、差し替えた世代が試用中で走っているなら、その世代のせいとしてソースを隔離し(`MarkerRules.TrialFailed`)、報告し、起動し直しを求める(75)。前は 75 の正しい終わりで pending のまま隔離されず、次のホストもまた差し替えて 75 になり、10 分に 4 回目から失敗に数えられて `GiveUp` に届いた。前から上限を超えていたなら(コンパイラが育てた)、今までどおり 75 だけで何も隔離しない。working set を読む関数は `GenerationalPolicy` に渡せる(試験が決める)。試験 `GenerationTests.ASourceThatTakesTheHostPastItsMemoryLimitIsPutAside`、`AHostPastItsLimitBeforeASwapPutsNothingAside`、`ProcessTests.AHostThatASourceTookPastItsMemoryEndsWith75AndPutsItAside`(前の `AHostThatOutgrewItsMemoryEndsWith75` は隔離しないことを固めていた)、e2e `a_source_that_outgrew_the_memory_is_put_aside_without_a_failure`(次のホストはそのソースなしで答え続け、起動し直しは続かない)。

   | きっかけ | 変わること |
   |---|---|
   | 信頼されていないソースを試して(差し替えでも最初の世代でも、起動してもしなくても)上限を超えた(前は超えていなかった) | そのハッシュを隔離し、pending を、起動したならなしに、起動しなかったなら試用中の前のソース(あれば)にする(この後の 75 の終わりは決定 8 のとおり `running` を消す。追記 CP-M3-1b の直し E3 の 1) |

7. **見張りの始まりの限界**(J-338。追記 M3 の H4 の 1 を改める): 世代の始まり(読み込みと入口の `Create`、最初の命令の `Connected`)は `Watchdog.StartLimit`(1 秒)で見て、`Decide` と `Notify` は今までどおり `Watchdog.Limit`(100 ms)。ログインの負荷の下の冷えた JIT や `RegexOptions.Compiled` のように遅いが有限の入口が、1 回で良いソースを隔離しないため。戻らない入口は 1 秒で捕まえる。始まりの間はセッションのスレッドが止まるので、その間に kokeWM の要求が 3 つ期限を外せば kokeWM がホストを切り、呼び出しの最中の SIGTERM(追記 M3 の H4 の 2)としてそのソースは次の起動で隔離される(ログインの直後のように要求が来ない間の遅い入口だけを救う)。試験 `WatchdogTests.AStartHasALongerLimitOfItsOwn`、`GenerationTests.AStartSlowerThanADecisionIsNoHang`(見本 `Samples/StartsSlowly.cs`)。
8. **SIGTERM の印の規則**(J-328。追記 M3 の H4 の 2 を確かめる): 呼び出しの合間の SIGTERM は正しい終わり、最中は印を変えない、という H4 の規則を、計画 3 の 29 の文(`ExitClosed` の道だけが `running` を消し、SIGTERM は飛んでいる呼び出しの世代に印を書く)に代わる決定としてこの ADR で採る。計画の文のままでは、ログアウトのたびに `running` が残り、last-good は 3 回のログアウトで隔離され、試用中のソースはログアウトで隔離される(A16 の穴)。計画の「kokeWM の切断と競っても印が残る」は、最中の SIGTERM で印を変えないことと、最後の変更の封(追記 M3 の H4 の 2)で守る。CP-M3-1b の見直しで確かめる(m3-plan の 3 の 29 の文は計画の持ち主が改める)。
9. **まだしていないこと**: 決定 1 の後の注の「Default をライブラリにしてセッションを Launcher に替える」のうち、`Koke.Policy.Default` は M2 のセッションと門(`scripts/policy-host.sh`、`check-cs.sh` の 4–6、e2e の `nested_policy` の M2 の試験、tty-run と u4-session の設定)のために実行ファイルのまま残した。インストールした kokeWM の既定(`[policy] source` を書かない)は Launcher を起こす(ADR-020 の追記 M3 の H5 の 2)。

## 追記: CP-M3-1b の直し E3(2026-10-10)

CP-M3-1b の見直し(E3 の束。記録 `docs/design/cp-m3-1b-review.md`。判断は `docs/design/judgment-log.md` の 18 章の J-590–J-602)の 5 件を直した。どれもホストの中で閉じ、kokeWM の側(監督の `MAX_WANTED` と `GiveUp`)は変えない。

1. **上限を超えさせて起動しなかったソースも試用の失敗**(E3-01。追記 M3 の H5 の 6 と表の行を広げる): working set の前と後を `GenerationalPolicy.Activate(PolicyImage)` で測る(`Swap` から移した)。前が上限以下で後が超え、ソースが last-good でないなら、入口(`Create`)や `Connected` が投げて起動しなかったときも、そのソースを隔離し(`MarkerRules.TrialFailed(s, hash, stillOnTrial)`)、問題に「<起動しなかった訳>, and took the host past its memory limit: it is put aside」と元の詳細を付けて報告し、75 を求める。試用中の前のソースがあれば、pending はそれに戻す(1 回の書き込み。前の `AbandonTrial` と同じ。C5-04)。前は 75 の正しい終わりで何も判定されず、次のホストもまた試して 75 になり、`GiveUp` に届いた。後が上限を超えれば、隔離しなくても今までどおり 75 を求める。試験 `GenerationTests.ASourceThatTakesTheHostPastItsLimitAndDoesNotStartIsPutAside`(見本 `ThrowsAsItStarts` と新しい `Samples/ThrowsAsItConnects.cs`)、`ASourcePutAsideAsItDidNotStartLeavesTheTrialPending`、`ProcessTests.AHostThatAFailedStartTookPastItsMemoryEndsWith75AndPutsItAside`(新しい見本 `Samples/HogsAndThrows.cs`: 400 MiB を `ProcessExit` から届くように持って投げる)。
2. **Welcome の前に申し出た最初の世代も上限で見る**(E3-02): 1 の測りは `Start` の画像も通るので、Welcome の前の最初の世代(`PolicySession` は `Start` の後に `RestartWanted` を見る)が上限を超えさせれば隔離して 75 になる。前は `Start` が測らず、10 秒走って要求に答えれば last-good になり、その後はどのホストも 75 で終わった。last-good のソースは今までどおり隔離しない(75 だけ)。試験 `GenerationTests.AFirstGenerationThatTakesTheHostPastItsLimitIsPutAside`、`TheLastGoodSourcePastTheLimitAsItStartsIsNotPutAside`。
3. **返した命令の列を歩くのも見張る**(E3-03。追記 M3 の H4 の 1 と H5 の 7 に足す): `Connected`、`Notify`、`Decide`(`Along` と `Reply`)の wire への写し(`Outgoing`、`ReplyOf`)を `Watched` の中で行う。SDK の型は `IReadOnlyList` なので、ポリシーが自前の列を返せば、その列挙が止まりうる。前は見張りの外で、止まりは捕まらず、その間の SIGTERM は「合間」として正しい終わりになった。`Connected` の写しは始まりの限界(1 秒)で見る。試験 `GenerationTests.WalkingTheCommandsACallReturnedIsWatched`(新しい見本 `Samples/HangsInItsCommands.cs`)。
4. **監視は事象の種類ごとに決める**(E3-04。追記 M3 の H5 の 1 を改める): `bin`、`obj`、隠したものの中は今までどおり無視する。その外で、現れたもの(作成、移し入れ、rename の後の名)は `.cs` か、名によらずディレクトリなら変化、消えたもの(削除、移し出し、rename の前の名)は、ファイルかディレクトリかもう見分けられないので何でも変化、書き込み(`Changed`)は `.cs` だけ。前は拡張子のない名前だけをディレクトリと見たので、`Rules.v2` のような点のあるディレクトリを丸ごと動かすと(inotify はディレクトリの 1 つの事象だけを言う)見落とした。エディタの `notes.txt` や `Policy.cs~` を作っても変化にしない(`AnIdesBuildAndAnEditorsFilesAreNoChange` は同じまま通る)。消えた `.cs` でないファイル(バックアップの削除など)は余分な変化になるが、言われた側はハッシュで比べるので安い。試験 `PolicySourceTests.ADottedSubdirectoryMovedInRenamedOrMovedOutIsAChange`。
5. **last-good への昇格を報告する**(E3-05。追記 M3 の H5 の 4 に足す): `Tick` が試用を last-good にしたら `IPolicyReport.Running(番号, ハッシュ, onTrial: false)` を呼ぶ。前は報告しなかったので、状態のファイルの `on_trial` は次の切り替えか起動し直しまで true のままだった。`StatusReport.Running` は試用でないとき問題を消さないので、診断は失われない。試験 `GenerationTests.ATrialThatBecomesTheLastGoodOneIsReported`。e2e(`nested_policy_hot_reload`)に `on_trial` が false になるまで待つことは足していない(10 秒の試用を待つので、e2e の時間の枠に収めるかは統合で決める)。

赤の記録は git の外の `target/m3/cp1b-fix/red/E3-01/` から `E3-05/`。

## 追記: M7 の 3 回目(2026-11-08)— コンパイルの試し

指揮の決め(出どころ A。judgment-log 97 の J-5789 の勧めを採った。m7-plan の頭の記録「C16-4、C16-5、継ぎ目、S2(2 回目)」の開いた点 (ii)。judgment-log 98.4 の J-5842–J-5849)。ホストの中で閉じ、kokeWM の側(監督、`services/tests/csharp.rs` が読む `quarantined`、`pending`、`running` の行)は変えない。

1. **前の振る舞い**: 印の決まり(決定 8)はソースを世代にする時(`GenerationalPolicy.Activate` の `BeginTrial`)から試していた。コンパイルは `GenerationFeed` のスレッドで、セッションが last-good(か組み込み)で答える間に走るので、コンパイルの途中でホストのプロセスが落ちる(Roslyn か runtime の致命の失敗。訳し手の落ちる道は J-5786 で閉じた)と、次の起動は走っていた世代の落ちとして数え、3 回目で罪のない last-good を隔離し、悪いソースは起動ごとにまたコンパイルされた。
2. **今の振る舞い**: last-good でないソースは、コンパイルの前から終わるまで**コンパイルを試す**(`PolicyMarkers.BeginCompile`/`EndCompile`、`MarkerRules.CompileBegun`/`CompileEnded`、印の `compiling <hash>`)。コンパイルの途中の落ちはそのソースの数え(`crashes`)に入り、印の決まりの限界(`CrashesToQuarantine` = 3)でソースを脇に置く(`quarantined`)。走っていた世代は数えないので、last-good はコンパイルの落ちでは脇に置かれない。脇に置いたソースは変わるまでコンパイルしない(今までどおり `Usable`。温めのコンパイルも脇に置いたソースを選ばず last-good を選ぶ: 前は今のソースが脇に置かれていても温めでそれをコンパイルしていた)。変わったソース(新しいハッシュ)はまた試しでコンパイルする。last-good のソース(変わっていない良いソース。キャッシュが失ったものを写しからコンパイルし直すときも)は今までどおり試さずにコンパイルする(**CP-M7-1 で改めた**: last-good のコンパイルにも印を付け、その途中の落ちは何も数えない。下の追記 CP-M7-1 の 1)。
3. **細部**: (1) pending と別の印にした: pending はセッションのスレッドの世代の試用で、コンパイルは別のスレッドで並んで走る(試用中の世代があるときに次の保存をコンパイルしうる)ので、1 つの印を分けると `TrialFailed` や信頼できる世代の `Activated` がコンパイルの試しを消し、コンパイルの終わりが試用中の世代の pending を消す。(2) 限界は試用の 1 回でなく走る世代と同じ 3 回: コンパイルの途中の落ちは外からの終わり(kill など)でもありうる。3 回の落ちは監督の「20 秒に 5 回の失敗」に届かない。(3) 試用中の世代(pending)があるときの落ちは、pending を今までどおり隔離し、compiling も数える。(4) コンパイルの試しはコンパイル(`IGenerationSource.BuildAsync`、`WarmUpAsync`)の間だけ。できた画像を申し出てからセッションが `BeginTrial` するまでの落ちは前と同じく走る世代の数え。(5) 正しい終わり(`EndedWell`)と止まり(`Hung`)は compiling を消し、起動はいつも消す。前の版のホストは `compiling` の行を知らない行として読み飛ばす。
4. **試験**(xunit、試験が先。赤は git の外の `target/m7/r3/red/JF/compile-trial/`): `MarkerTests` の表の 11 行(コンパイルの途中の落ち 1–3 回目、試用中と組み込みの間の落ち、正しい終わり、始めと終わり、別のハッシュの終わり、閉じ、止まり)と書き込みの途中の切り、`FeedTests.DeathsCompilingANewSourceCountAgainstItNotAgainstTheLastGood`(試しの印をディスクに残したまま同じ状態のディレクトリで新しいホストを 3 回始め、3 回目の後は last-good が走り、脇に置いたソースはコンパイルも温めもしない)、`ASourcePutAsideForItsCompilesIsCompiledAgainOnceItChanges`、`TheLastGoodIsNeverPutAsideForCompilesThatKillTheHost`(違うソースで 6 回)、`TheLastGoodCompilesWithoutATrial`(CP-M7-1 で `TheLastGoodsCompileCountsNoDeath` に改めた)、`ACompileThatEndsEndsItsTrial`、確かめ手の `ADeathInTheWarmUpsCompileCountsAgainstItsSource`(温めのコンパイルの途中の落ちもそのソースの数え)。
5. **呼び出しの最中の SIGTERM**(確かめ手。judgment-log 98.5 の J-5857): 印を変えないので、コンパイルの試しが残っていれば次の起動はそのソースを数え、走っていた世代を数えない(上の表の H4 の行)。kokeWM が遅い答えでホストを切ったときに同時にコンパイルが走っていると、遅かった世代でなくコンパイルしたソースが数えられうる(どちらが遅さの元かはホストに分からない。コンパイルが CPU と GC でホストを遅くしうる)。3 回の限界があるので、ソースは 3 回目に脇に置かれ、その後は世代がまた数えられる。

## 追記: CP-M7-1(2026-11-08)— last-good のコンパイルと古い crashes の行

CP-M7-1 の Codex の見直しの束 CX3 の CX3-8(Host の持ち主の判断、出どころ A)と、指揮の決め J-5859(出どころ A)。judgment-log 99.8 の J-5960、J-5961、99.10 の J-5977。ホストの中で閉じ、kokeWM の側と印のファイルの形は変えない(前の版のホストも同じ行を読む)。

1. **last-good のコンパイル**(CX3-8): 前は last-good のソースのコンパイル(キャッシュの last-good が走る間の温めのコンパイル、キャッシュが失った last-good の写しからのコンパイル)に印を付けなかったので、その途中でホストが落ちると、次の起動は走っていた last-good の落ちとして数え、3 回目で last-good を脇に置いた(届くのは一度通ったソースのコンパイルが落ちるとき: ホストのヒープの上限に近い山、runtime の致命の失敗)。今は**どのコンパイルにも**印(`compiling <hash>`)を付け(`GenerationFeed.OnTrial`)、起動(`MarkerRules.Started`)は compiling が last-good なら何も数えない(J-5860 の組み込みが走る間の写しからのコンパイルと同じ扱い)。last-good はコンパイルの落ちで脇に置かれない。毎回のコンパイルでホストを殺す写しは、監督の「20 秒に 5 回」が止める(J-5860 と同じ)。試験: `FeedTests.DeathsInTheLastGoodsWarmUpDoNotPutItAside`(キャッシュの last-good が走り、温めのコンパイルで死ぬホストを同じ状態のディレクトリで 3 回。last-good と写しが残る)、`TheLastGoodsCompileCountsNoDeath`(前の `TheLastGoodCompilesWithoutATrial` の数え 1 を 0 に)。
   - 注(2026-11-08、CP-M7-1 の確かめ手。judgment-log 99.9 の J-5966。2026-11-09 に閉じた: 下の追記「M7 の波 E の 1 回目」で、走る世代が試しを通ってから温める): 落ち着いた状態では温めがどの起動でも今のソース = last-good をコンパイルし、その間 compiling = last-good なので、last-good 自身の呼びがその間にホストを落としても何も数えない(この追記の前は 3 回目に脇に置いた)。今は起動ごとに監督の「20 秒に 5 回」だけが縛る。勧め: (a) キャッシュの last-good が走り今のソースが last-good のときは、ポリシーのソースでないホストの中の決まったソースで温める(印を付けず、落ちは前のとおり走る世代に数える)、(b) compiling = running = last-good で呼びが飛んでいたら last-good に数える(呼びの印が要る)。3 つの観点の監査か CP-M7-1 の締めで決める。
2. **古い crashes の行**(J-5859): 数え(`crashes <hash> n`)は昇格か隔離でだけ消えたので、一度ホストを殺して二度とコンパイルされないソースごとに状態のファイルが 1 行育った。今は監視の始め(`GenerationFeed.RunAsync` が今のソースを読めたとき)に、今のソースと last-good のほかのハッシュの数えを消す(`MarkerRules.CrashesKept`、`PolicyMarkers.KeepCrashesOf`)。起動の判定(`Started`)の後なので、今の起動で数えた落ちは残る。今のソースが読めないとき(一時の失敗)は刈らない。試験: `FeedTests.TheStartDropsTheCrashCountsOfSourcesItWillNotCompileAgain`。

## 追記: M7 の波 E の 1 回目(2026-11-09)— 走る世代の試しの後の温め(J-5966)

指揮の決め(出どころ A。m7-plan の S の章の注、judgment-log 100.8 の J-6070 の勧めを採った。judgment-log 102.1 の J-6111–J-6115)。ホストの中で閉じ、印のファイルの形と kokeWM の側は変えない。

- **温めは走る世代が試しを通ってから**: `GenerationalPolicy.RunningProven` は、走る世代が試用の世代と同じ試し(`TrialTime` の 10 秒と答えた求め 1 つ)を通ったときに完了する(信頼された last-good も同じ。組み込みは試しを通さない: last-good の組み立てのキャッシュの外れは 10 秒を越えうるので、その間に組み込みが通れば last-good の最初の数秒の落ちが温めのコンパイルの間に入り何も数えない。組み込みだけが走り続ければ温めはなく、最初の保存の組み立てが温める。世代が替わるたびに数え直す。どのメッセージの後の `Tick` でも見る)。試用の世代が走る間は完了せず、試しを通る `Tick` で昇格の後に完了する(proven after promotion。CP-M7-2 の CX6-2: 温めのコンパイルが昇格の印の書き込みの間に始まり、そこでの落ちが試しを通った世代を pending のまま脇に置くことはない。世代は試しの始まりより少し前(印の書き込みの分)から走るので、走る時間だけでは昇格の前に完了しうる: CP-M7-2 の検証の J-6333。試験 `GenerationTests.APassedTrialIsTheLastGoodOneWhenTheRunningGenerationProvesItself` と `AGenerationOnTrialProvesItselfOnlyOnceItIsTheLastGoodOne`)。`GenerationFeed` は `runningProven` を受け、`WatchAsync` の温めの前にそれを待つ(`PolicyHost.FeedAsync` がセッションの `policy.RunningProven` を渡す)。
- **その窓の落ち**: 待つ間は何もコンパイルせず `compiling` の印もないので、ホストが落ちれば起動の規則(`MarkerRules.Started`)は前のとおり走る世代に数える(last-good も 3 回目で脇に置く。CP-M7-1 の追記の注の隠すもの J-5966 は閉じた)。温めのコンパイルそのものの落ちは CP-M7-1 の追記 1 のまま(last-good のコンパイルは数えない)。
- 試験(xunit、先に赤): `GenerationTests.TheRunningGenerationProvesItselfAsATrialDoes`、`GenerationTests.TheBuiltInDoesNotProveTheRunningGeneration`(確かめ手の見つけた穴、赤を先に)、`FeedTests.TheWarmUpWaitsForTheRunningGenerationsTrial`、`FeedTests.ADeathBeforeTheWarmUpCountsAgainstTheLastGood`、`FeedTests.ASaveBeforeTheRunningGenerationProvesItselfIsBuilt`。`runningProven` を渡さない feed(前からの試験)は前のとおりすぐ温める。
- 費用: 温めが最初の約 10 秒(と最初の答え)だけ遅れる。保存の世代のコンパイルは待たない: 待つ間に保存が来ればすぐ組み立て、温めはしない(その組み立てが温める。`FeedTests.ASaveBeforeTheRunningGenerationProvesItselfIsBuilt`)。
- 統合(2026-11-11、judgment-log 102.8 の J-6186): 指揮がこの形(J-6070 の勧め)を採り、コミット「E5: the stage-4 copy, …」で入った。99.9 の J-5966 の注の隠すものは閉じた。

## 追記: M7 の普段使いの直し 5(2026-11-23)— ログアウトの SIGHUP(A16)

指揮の診断と決め(出どころ A。judgment-log 125.8 の J-8357–J-8364)。ホストの中で閉じ、印のファイルの形、kokeWM の側(監督、終了コードの写像)、契約は変えない。

1. **前の振る舞い**: ホストは SIGTERM にだけ handler を持っていた(追記 M3 の H4 の 2)。ログアウトでは、kokeWM がサービスの終わりとしてホストのプロセスグループに SIGTERM を送り、ほぼ同時にホストに SIGHUP も届いた(報告のログアウトで見た。kokewm 自身も SIGHUP と SIGTERM を受けていた。送り手は確かめていない。logind のセッションの scope の止め(SIGTERM の直後に SIGHUP を送る `SendSIGHUP=`)と見ている)。SIGHUP の既定の動作はホストをすぐ終わらせ、SIGTERM の handler が印を書き終える前でもそうだった。`running` が残り、次の起動は走っていたソースの悪い終わりとして数え(決定 8)、間に正しい終わりのない 3 回目のログアウトで last-good を隔離した(last-good もなくなる)。試用中のソースは 1 回のログアウトで隔離された。追記 M3 の H4 の 2 が閉じた A16 の穴(judgment-log の J-328)の残り。普段使いでは、M7 の版(9764574a)の最後の 3 回のセッション(2026-11-19 から 2026-11-23)がどれもホストの SIGHUP の終わりで閉じ(その前の 2 回は SIGTERM の終わり)、M8 の最初の起動がユーザーの last-good を隔離して、組み込みの既定が走った。
2. **今の振る舞い**(`CS/Koke.Policy.Host/PolicyHost.cs`): SIGHUP も `PosixSignalRegistration` で SIGTERM と同じ handler(`PolicyHost.Terminated` → `PolicyMarkers.Terminated(callInFlight)`)に渡す。追記 M3 の H4 の 2 の表の 2 行は、こう読む:

   | きっかけ | 変わること |
   |---|---|
   | SIGTERM か SIGHUP(呼び出しの合間) | `running` と `compiling` を消し、`running` のハッシュの数えを消す(正しい終わり。pending は残り、次の起動で試し直す。A16。`compiling` は 2026-11-23 に書き足した: CX5R) |
   | SIGTERM か SIGHUP(呼び出しの最中) | 変えない(悪い終わりとして次の起動が判定する。前のとおり) |

   - 2 つが続けて来れば(ログアウト)、先に目印の錠を取った handler が最後の変更をし、後の 1 つは何も変えない(`PolicyMarkers` の最後の変更の封)。どちらが先かは送った順で決まらない(保留の 2 つは番号の小さい SIGHUP から渡り、.NET は SIGTERM の handler を専用のスレッドで、SIGHUP の handler をスレッドプールで呼ぶ。同じ追記の 5)。2 つの handler は別のスレッドで並びうるが、変更は錠の中なので、後の handler は先の書き込みが終わるまで待ち、それから既定の動作でホストを終わらせる。handler は取り消さないので、kokeWM には今までどおり SIGHUP か SIGTERM の終わりとして見える。
   - kokeWM は SIGHUP を送らない(サービスの終わりは SIGTERM と SIGKILL)。それでも呼び出しの最中の SIGHUP を正しい終わりにしないのは、ログアウトでは kokeWM の SIGTERM が先に来ることがあり(普段使いのログでは、kokeWM がホストに SIGTERM を送った行が、ホストの SIGHUP の終わりより前にあった)、そのとき先の SIGTERM の判定が残るから。規則が信号の順で変わらないように、2 つを同じにした。ログアウトがたまたま呼び出しに当たったときは、前のとおり次の起動が残った印から判定する: 試用中のソースはその 1 回で隔離され(追記 M3 の H4 の 2 の表の SIGTERM(呼び出しの最中)の行)、でなければ数えが 1 増え(コンパイルの試しがあればそのソースの数え)、走っていたソースの数えは次の正しい終わりで消える(2026-11-23、同じ追記の 5 で正した。前は「数えが 1 増えるだけ」と書いていた)。
   - SIGHUP を無視して起こされたホスト(親が無視していた。`/proc/<pid>/status` の `SigIgn`)には、.NET は handler を据えず、ホストは今までどおり SIGHUP を無視し、印も変えない(確かめた。judgment-log 125.8 の J-8361)。kokeWM が起こすホストは SIGHUP を無視しない(普段使いのログでは SIGHUP で終わった)。
3. **試験**(xunit、試験が先。赤は git の外の `target/m7/fix5/fix/red/`): 本物の Launcher の `ProcessTests.ASighupBetweenCallsEndsTheRunWell`(`ASigtermBetweenCallsEndsTheRunWell` の対。試用中のソースは隔離されず試し直す)、`ALogoutBetweenCallsOfTheLastGoodEndsItsRunWell`(last-good が走る間に、SIGHUP だけ、SIGHUP と SIGTERM、SIGTERM と SIGHUP を続けて。次の起動は数えず、last-good が残る)、`LogoutsInARowDoNotPutTheLastGoodAside`(`CrashesToQuarantine` の回数だけ続けたログアウト)。L1 の `MarkerTests` は信号を問わない `PolicyMarkers.Terminated` の 2 本(合間と最中)のまま。(2026-11-23、同じ追記の 5)組の 2 つは送る順の煙の試験で、handler の順は決めない。続けたログアウトの試験は SIGHUP だけにした。
4. **直しの前に隔離されたソース**: 隔離は印にあり、版を入れ替えても隔離のまま。読み込まれるソースの `.cs` に変更を保存すれば(ハッシュはファイルの名と本文から)、新しいハッシュとして試される(元の本文に戻すと、また隔離のハッシュになり組まれない。走っている世代はそのまま)。隔離の間も、別の last-good が残っていればそれが走る(隔離されたのが last-good そのものなら組み込みの既定)。`docs/daily-use.md` の「自分のポリシーが脇に置かれた」。
5. **Codex の見直し CX5 の直し**(2026-11-23。judgment-log 125.9):
   - **取り消された信号**(CX5 の M1): ポリシーのソースは .NET の参照の全部に対してコンパイルされるので、自分の `PosixSignalRegistration` で SIGHUP や SIGTERM を取り消せる。.NET 10 は同じ信号の handler を新しい順に 1 つの `PosixSignalContext` で呼び、全部の handler の後に `Cancel` が立っていなければ既定の動作に戻す(この机の 10.0.14 の `System.Private.CoreLib` で読んだ)。ホストの登録はどの世代のものより先なので最後に呼ばれ、`Cancel` が立っていれば印を変えない(ホストは生き続け、実行も続く)。前は取り消されても合間なら正しい終わりにして封じ、その後の世代の交代、昇格、見張りの止まり、本当の落ちの判定を失った(SIGTERM は追記 M3 の H4 から、SIGHUP は直し 5 から)。`PolicyHost.RunAsync` を呼ぶ側がホストより先に登録した handler の取り消しは、ホストの handler の後に呼ばれるので見えない(Launcher と Default は登録しない)。
   - **信号の後の止まり**(CX5 の m1): 見張りが時間超えを決めてから `Hung` が印を取るまでの間に呼び出しが返り、そこへ信号の handler が来ると、呼び出しはないと読んで正しい終わりで封じ、止まりを書けなかった(追記 M3 の H4 から。窓は `Hung` の標準エラーへの 1 行の書き込みを含む。前は「マイクロ秒」と書いていた)。`PolicyMarkers` の最後の変更は信号のものと止まりのものを分け、止まりは信号の変更の後でも書く(逆は書かない。セッションのスレッドはどちらの後も書かない)。(2026-11-23、CX5R の 2)それだけでは、止まりを書く前に信号の既定の動作がホストを終えれば止まりは残らない。見張りは捕まえた呼び出しを覚え(`Watchdog.EndsInACall`: 呼び出しが走っているか、捕まえた呼び出しがあれば真。返った後も)、信号の handler はその実行を呼び出しの中で終わったと読む: 印は変えず(次の起動が判定する: 試用中なら隔離、でなければ数え)、見張りの止まりが間に合えばすぐ隔離される。kokeWM がちょうどその間にセッションを閉じ、`EndWell` の後にプロセスが止まりより先に終わる道は残る(judgment-log 付録 A の直し 5 の項)。
   - **試験**(試験が先。赤は git の外の `target/m7/fix5/fixup/red/`): `ProcessTests.ASighupThePolicyCancelsEndsNoRun`(見本 `CancelsHangups`。取り消した SIGHUP の後も `running` が残り、ホストは答え、その後の落ちは数えられる)、`ASighupDuringACallLeavesTheRunToTheNextStart`(CX5 の M3。見本 `SaysItHangsAsItStarts` の入口の最中の SIGHUP: 終わりは SIGHUP、印は変わらず、次の起動が試用中のソースを隔離する。コードは正しかったので、赤は 1 行の変異で見た)、`MarkerTests.AHangCaughtBeforeASignalsChangeIsStillRecorded`。ログアウトの試験は 1 つの pidfd で送り(番号の使い直しに届かない。2 つ目の ESRCH は許す)、子が信号を無視かブロックで受け継いでいないことと、終わりがどれかの信号であることを見る(CX5 の M2、読み手の F1、I2)。(2026-11-23、CX5R)pidfd は起動の直後に開いて .NET の終わりの記録と照らし、信号と後片付けの KILL はそれで送る(番号の使い直しに届かない)。取り消しの試験は、見本の handler が走ったことをファイルで知らせてから目印を見る(ホストの handler は同じスレッドで次に走る)。`WatchdogTests.AHostEndsInACallTheWatchdogCaughtAfterItReturns` を足した。

## 参照

- [M3-0 と M3 の実装計画](../design/m3-plan.md)(1.3 の .NET、3 の 29–32、3 の 34、3 の 39、3 の 50、4.5、5 章の H1–H5 と「M2 の Codex の見直しから」の H1、6.1 の C#、14 章の A2、A5、A10、A13、A16、F10、F15)
- [X4 の記録](../research/evidence/m3-x4/README.md)
- [M2 の Codex の見直しの記録](../design/m2-codex-review.md)(B9-02、B9-03)
- ADR-018(ポリシーの契約。Codex の見直しの追記の 2)、ADR-020(監督。追記 M3-0 の波 1b)、ADR-022(契約 v2。決定 15、16、20 と追記 M3 の H1)
- コード: `CS/Koke.Policy.Sdk/`(`IPolicy.cs`、`World.cs`、`Requests.cs`、`Events.cs`、`Commands.cs`)、`CS/Koke.Policy.Host/`(`PolicyHost.cs`、`PolicySession.cs`、`GenerationalPolicy.cs`、`Generations.cs`、`CallbackIds.cs`、`WireMapping.cs`、`PolicyMarkers.cs`、`MarkerFile.cs`、`PrivateDirectory.cs`、`SourceSet.cs`、`GenerationFeed.cs`、`Watchdog.cs`、`PolicySource.cs`、`PolicyReport.cs`)、`CS/Koke.Policy.Compiler/`、`CS/Koke.Policy.Launcher/Program.cs`、`CS/Koke.Policy.Default/`、`CS/Koke.Policy.Tests/`(`SdkApiTests`、`HostTests`、`CompilerTests`、`GenerationTests`、`MarkerTests`、`FeedTests`、`ProcessTests`、`WatchdogTests`、`PolicySourceTests`、`StatusTests`、`Samples/`)、`KC/app/policy_host.rs`(H5)、`KC/app/supervisor.rs`、`KC/app/services.rs`、`KC/app/policy/remote.rs` の `host_exit`(H4)
