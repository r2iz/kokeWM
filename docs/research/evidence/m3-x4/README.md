# X4 スパイク: C# のポリシーのソースの形のホットリロード(Roslyn と collectible ALC。M3-0、2026-10-08)

> この写し(`docs/research/evidence/m3-x4/`)には、計測のコードとスクリプトと `results/` を固めた `results.tar.xz` を置いた。`bin/`、`obj/`、`sdk-build/`、`tmp/` は入れていない。下の `target/m3-x4/` は計測した場所。
>
> 注(2026-12-13、公開のための片付け): `results.tar.xz` を詰め直した。`~/.nuget/packages` の一覧(2 つの `nuget-packages-*.txt`)は、計測した機械のパッケージのキャッシュの全体の一覧なので、公開のために除いた。下の表(落ちてきた 3 つのパッケージ)は変えていない。伏せたもの: ホームのディレクトリのパス(`*.jsonl`、`build.log`、`restore-online.log` の 12 のファイル、92 か所)は `~` で始まる形にした。tar の所有者を 0/0(番号だけ)にし、メンバーを名前の順に並べた。各メンバーの時刻とモード、ほかの行は変えていない。xz の設定(プリセットと CRC64)はもとと同じ。

ポリシーのホスト(`policy/Koke.Policy.Host`)の中で、ユーザーの `.cs` を Roslyn でメモリの上にコンパイルし、collectible な AssemblyLoadContext(ALC)に世代として読み込んで差し替える方式(調査の案 A)の計測。計画が決めることは 4 つ: 保存から効くまでの時間、冷えた起動、コンパイルを子プロセスへ移すか、参照アセンブリの出どころ。M2 の計画の X4(3 の 22、複数出力の調停)とは別のもの。

- 本体は `target/m3-x4/`(追跡しない)。`X4.Spike/`(nuget.org の Roslyn。候補)、`X4.SdkRoslyn/`(SDK に同梱の Roslyn。比べるためだけ)、両方が使う `src/`(`Compiler.cs` コンパイル、`Generations.cs` 世代の差し替え、`Probes.cs` 遅れの見張り、`Program.cs` 計測の型、`Measure.cs` 統計と /proc)、`policies/`(`DefaultPolicy.cs` の写しと変種 3 つ)、`measure.py`(計測の駆動。区画ごと)、`analyze.py`(表にする)、`section.sh`(区画を build.lock と `capped.sh --mem 4G` の下で回す)、`x4` と `run.sh`(1 つだけ回す)、`build-sdk.sh`、`restore-online.sh`、`build.sh`、`results/`(`nice19/*.jsonl`、`nice0/*.jsonl`、各区画のログ、`summary.txt`、restore のログ、NuGet のキャッシュの前後の一覧)。
- 版: .NET SDK 10.0.112(リポジトリの `global.json` の写し、rollForward latestPatch)、ランタイム 10.0.12、net10.0。**Microsoft.CodeAnalysis.CSharp `[5.9.0]`**(nuget.org の最新の安定版。その前は 5.6.0、5.3.0、5.0.0。net10.0 の群がある。MIT)。比較の Roslyn は `/usr/share/dotnet/sdk/10.0.112/Roslyn/bincore`(Arch の source-build、パッケージの版 5.0.0-dev、アセンブリの版 42.42.42.42)。Koke.Policy.Sdk / Wire / Default と Google.Protobuf 3.36.2 は HEAD 1b4fe94 を使い捨ての worktree `target/wt-x4` で Release、オフラインでビルドした(`sdk-build/`。本の木に obj/Release を書かないため)。
- GC はリポジトリの既定のまま: workstation、concurrent。`policy/Directory.Build.props` にも runtimeconfig にも GC の設定はない。TieredCompilation も既定。計測の .NET はホストと同じく `DOTNET_EnableDiagnostics=0`。

## 判定

- **保存から効くまで**: debounce + 約 20–30 ms。コンパイルが p50 15–16 ms、p95 21–24 ms(1 行の編集、温まった後)、読み込みと factory と試しの呼び出しが約 2 ms。数百回コンパイルした後は 7–8 ms まで下がる。コンパイルのエラーは 7–9 ms で診断が出る。
- **冷えた起動**: プロセスの起動から最初のコンパイルまで 1.8 s(nuget.org の Roslyn は ReadyToRun でなく、ほぼすべて JIT)。ReadyToRun の Roslyn なら 0.8 s。Hello の 5 s には収まるが、Hello は待たせず、コンパイルは Hello の後に裏で 1 回して温めておく。冷えたコンパイルの間もセッションの往復は最大 10.1 ms だった。
- **子プロセスは要らない**(遅れの面)。コンパイルの最中の kokeWM 側の往復は最大 12.6 ms、p99 1.8 ms。各世代の後に GC を 2 回強いる最悪の連続でも最大 17 ms。どの形でも 50 ms(Binding の予算)を超えた試料は 0(コンパイルする形の温まった相で 28972、冷えた相で 4042。nice19 と nice0 の計)。代わりにメモリを払う: ホストは 51 MB から約 120 MB になり、コンパイルの回数とともにゆっくり増える(1000 回で約 170 MB)。
- **参照は targeting pack**(`packs/Microsoft.NETCore.App.Ref/<版>/ref/net10.0`)。4.4 MB、読むのに 7 ms。ランタイムの TRUSTED_PLATFORM_ASSEMBLIES(TPA)でも `DefaultPolicy.cs` はエラーも警告もなくコンパイルできるが、匿名のメモリが 68 MB 増える(実装のアセンブリは 57 MB あり、Roslyn が参照を丸ごとメモリへ読むため。推論)。TPA は pack のない環境の予備。
- **アンロードは確かめられた**。1000 世代まで、手放した文脈はどれも GC 2 回で消えた。メモリの増え方は、読み込まずにコンパイルだけする対照と同じ。ただし、長く回るメソッドの中で `AssemblyLoadContext.All` を数えると、tier-0 のコードがその一時変数を生かし、1 つおきの世代が次の差し替えまで残った(下の c)。

## ネットにつないだ restore(ユーザーの決定 3 の 1 回)

1. **版の調べ**(2026-10-08 00:57、curl で GET 2 回): `https://api.nuget.org/v3-flatcontainer/microsoft.codeanalysis.csharp/index.json`(安定版の最後は 5.9.0)と、5.9.0 の nuspec。net10.0 の群の依存は `Microsoft.CodeAnalysis.Common [5.9.0]` と `Microsoft.CodeAnalysis.Analyzers 5.9.0-1.26328.17`(安定版の Roslyn がプレリリースの版の analyzers を指す。`exclude="Build,Analyzers"` なのでビルドに何も足さない)。写しは `results/flat-index-*.json` と `results/*.nuspec`。
2. **restore**(2026-10-08 01:07:01–01:07:04、`restore-online.sh`): スパイクの `nuget.config`(`<clear />` と nuget.org だけ)を `--configfile` で渡し、`dotnet restore X4.Spike/X4.Spike.csproj --disable-build-servers -v n`。2.14 s。GET は 9 回: 3 つのパッケージの `index.json` と `.nupkg` で 6 回、NuGetAudit の脆弱性の索引で 3 回(`v3/vulnerabilities/index.json`、`vulnerability.base.json`、`vulnerability.update.json`)。サービスの索引は NuGet の HTTP キャッシュから。ログは `results/restore-online.log`。
3. 落ちてきたもの(`~/.nuget/packages`、77 → 80 項目。他は変わらない。`results/nuget-packages-{before,after}.txt`。この 2 つは 2026-12-13 に公開のために除いた。上の注):

| パッケージ | 版 | .nupkg | 展開後 | contentHash(lock ファイル) |
|---|---|---|---|---|
| microsoft.codeanalysis.csharp | 5.9.0 | 12,210,215 B | 52,392,230 B | `7JGDA0UT1+h7k9ZcA3rF4eFC8+QPq1xyYaXxag4p8r/zzPurEJxvdi7aM+MRL/SfP7XADXpWF/pl/eUYXOq/ww==` |
| microsoft.codeanalysis.common | 5.9.0 | 4,530,869 B | 19,856,446 B | `IYaIaUWdIx539AReKZOBEqTskFusZfCh/wFSPilDvCn5Say8MegLw2LONcSIcVy+v3Gzv53qYBspgvBGSErfbQ==` |
| microsoft.codeanalysis.analyzers | 5.9.0-1.26328.17 | 2,532,171 B | 9,750,936 B | `HP9NNk8ZjOSI2hgOyXnQg+kv7/X837Vr2nAlXiGAtqtYnYKjRRa1UmQFr8KFs5ynGYKqfbb8zB9APoWjiAGdMg==` |

4. 以後はオフライン: `dotnet restore --source <空のディレクトリ> --configfile nuget.config --locked-mode --disable-build-servers`、ビルドは `--no-restore`(`build.sh`)。lock ファイルは `X4.Spike/packages.lock.json`。リポジトリの `check-cs.sh` と同じく `MSBUILDDISABLENODEREUSE=1`、`DOTNET_CLI_USE_MSBUILD_SERVER=0`、`UseSharedCompilation=false`、`DOTNET_CLI_TELEMETRY_OPTOUT=1`、TMPDIR は `target/m3-x4/tmp`。
5. ユーザーの `~/.nuget/NuGet/NuGet.Config` には別のフィードがある(読んでも写してもいない)。スパイクの `nuget.config` の `<clear />` がそれを外す。製品のホストに入れるときも、lock ファイルに増えるのはこの 3 つ。

## 方法

- **コンパイル**(`src/Compiler.cs`): `DefaultPolicy.cs`(HEAD 1b4fe94 の写し、54 行)と、SDK の ImplicitUsings と同じ `global using` 7 行の木の 2 つ。`CSharpCompilation.Create`、DLL、`OptimizationLevel.Release`、nullable enable、deterministic、`LanguageVersion.Default`(C# 14)。`Emit` は MemoryStream へ、PDB は埋め込み(`DebugInformationFormat.Embedded`)。`MetadataReference.CreateFromFile` の参照はプロセスの中で使い回す。
- **参照**: (i) pack: `/usr/share/dotnet/packs/Microsoft.NETCore.App.Ref/10.0.12/ref/net10.0` の 167 個と Sdk、Wire、Google.Protobuf で 170。(ii) tpa: 走っているランタイムの TPA のうち `shared/Microsoft.NETCore.App/10.0.12` の下のもの全部と同じ 3 つで 176。
- **1 行の編集**: Alt+Mod+F のコールバックの行を、偶数の回は `WindowState.Fullscreen`、奇数の回は `WindowState.Maximized` にし、行末に `// edit N` を付ける。世代ごとにそのコールバックを呼び、決めた状態がその回のものかを確かめた(食い違いは 1000 世代で 0)。
- **変種**(`policies/`): `error`(`FocusedWindow.Clos()`、CS0117)、`throw-factory`(`AllowActivation` の引数で投げる。factory が投げる)、`throw-callback`(Alt+Mod+F のコールバックが投げる。試しの `Decide` が投げる)。
- **世代の差し替え**(`src/Generations.cs` の `GenerationHost.Replace`): コンパイル → 新しい collectible ALC(`Load` は null を返し、Sdk、Wire、Protobuf、フレームワークは既定の ALC から)→ `LoadFromStream` → 引数がすべて省略できて `IPolicy` を返す public static のメソッドを探して呼ぶ → 試す(`Connected` の SetBindings から Alt+Mod+F のコールバックを探し、`Decide(Binding)` と `Decide(Manage)`)→ ここまで通ったら現役にし、前の世代を `Unload`。WeakReference と `GC.Collect` + `WaitForPendingFinalizers` の回数で消えたのを確かめる。世代 10 は error、20 は throw-factory、30 は throw-callback。
- **遅れの見張り**(`src/Probes.cs`、`measure.py`): 10 ms ごとに 2 つ。(1) **kokeWM の端は別のプロセス**(Python の駆動、普通の優先度)。継いだ socketpair(`X4_PEER_FD`。kokeWM の `KOKE_POLICY_FD` と同じ形)で 64 B を送り、ホスト側の非同期のループ(スレッドプールの上の `NetworkStream.ReadExactlyAsync`、`PolicySession` の形)が `DefaultPolicy.Decide(Manage)` を呼んで 40 B を返す。往復を Python 側で測る。(2) 専用のスレッドがスレッドプールに仕事を 1 つ置き、それが始まるまでの遅れを**その刻みの予定の時刻から**測る。相: warmup 1 s、baseline 3 s、cold(そのプロセスで最初のコンパイル)、warm(続けてコンパイルし、15 s まで。nice0 は 10 s)、after 1 s。GC は `GC.GetTotalPauseDuration` と回数の差、`GC.GetGCMemoryInfo` を刻みごとに覗いて見えた 1 回の停止の最大。
- **形**: idle(コンパイルしない)/ pool + concurrentBuild true / pool + false / 専用スレッド + true / 専用スレッド + false / 専用スレッド + false + そのスレッドだけ nice 19(`setpriority(PRIO_PROCESS, gettid(), 19)`)/ cycle(専用スレッド + false で、1 回ごとにコンパイル、読み込み、試し、アンロード、GC 2 回を強いる。最悪の連続)。
- **方法の誤りを 1 つ直した**: 最初の版は両方の見張りを .NET の中のスレッドで測った(kokeWM 役もプロセスの中、遅れは置いた時刻から)。GC がスレッドを止めると、見張りのスレッド自身が時刻を取る前に止まるので、停止がほとんど見えなかった(GC の停止が時間の約 3 % なのに往復の p99 が 0.2 ms)。捨てて上の形にした。古い記録は `results/*/latency-v1-inprocess-probes.jsonl`。
- **環境**: i9-10850K(20 スレッド)、メモリ 109 GB、governor は powersave、カーネル 7.2.2-1-cachyos-bore。ユーザーの U4 の kokeWM のセッションが動いていた(触っていない)。負荷平均 4.4–7.6(ほかの作業者)。ページキャッシュは温まった状態。各区画は build.lock を持ち(ビルドと並べない)、`capped.sh --mem 4G` の下。**nice19**: .NET のプロセスを `nice -n 19` で。latency、alc300、alc1000 の区画では駆動(と kokeWM 役)は普通の優先度、先に回した cold、warm、alc、rss では駆動ごと nice 19(駆動はほとんど寝ているので数には効かない)。**nice0**: nice なしで cold、warm、latency(各 1 回)を 1 度。この機械はコアが余っている(20 スレッドに負荷 5–7)ので、nice 19 はほとんど効かない。nice19 と nice0 の差は回ごとのばらつきの内(温まったコンパイルの p50 が 15.3 と 16.0 ms)。

## 数字(`results/summary.txt`)

### a. 冷えた起動(プロセスの起動 → 最初のコンパイル。中央値 / p95 / 最大、ms)

| Roslyn | 参照 | 回 | 起動 → Main | Main → コンパイル済み | うち Emit | 参照を作る | RSS |
|---|---|---|---|---|---|---|---|
| nuget.org 5.9.0 | pack | 20 | 23 / 24 / 24 | **1777 / 1799 / 1801** | 1616 / 1633 / 1639 | 7 / 8 / 9 | 111 MB |
| nuget.org 5.9.0 | tpa | 20 | 23 / 24 / 24 | 1823 / 1848 / 1859 | 1639 / 1667 / 1674 | 31 / 32 / 33 | 180 MB |
| nuget.org 5.9.0 | pack、concurrentBuild false | 10 | 23 / 25 / 25 | 1763 / 1806 / 1806 | 1602 / 1637 / 1637 | 7 / 7 / 7 | 110 MB |
| nuget.org 5.9.0 | pack、現役にするまで | 10 | 24 / 26 / 26 | 1802 / 1830 / 1830(読み込み 1、factory 9、試し 31) | 1604 / 1625 / 1625 | 7 / 8 / 8 | 112 MB |
| SDK(ReadyToRun) | pack | 10 | 23 / 24 / 24 | **781 / 794 / 794** | 720 / 732 / 732 | 6 / 6 / 6 | 113 MB |
| SDK(ReadyToRun) | tpa | 10 | 23 / 24 / 24 | 855 / 871 / 871 | 771 / 787 / 787 | 29 / 30 / 30 | 185 MB |
| nice0: nuget.org | pack | 10 | 23 / 25 / 25 | 1766 / 1805 / 1805 | 1608 / 1646 / 1646 | 7 / 8 / 8 | 111 MB |
| nice0: SDK | pack | 5 | 24 / 26 / 26 | 789 / 798 / 798 | 728 / 733 / 733 | 6 / 6 / 6 | 113 MB |

- どの組でもエラー 0、警告 0。TPA でも `DefaultPolicy.cs` はきれいに通る。
- 冷えた時間はほぼ Roslyn の JIT。ユーザーの CPU 時間が壁の時間とほぼ同じ(試しの 1 回で 1.78 s / 1.94 s)。concurrentBuild は効かない。ReadyToRun の Roslyn で半分以下になる。
- 起動 → Main の 23 ms はランタイムの床(X2 の 28 ms と同じ程度)。

### b. 温まった後(1 行の編集を続けて 300 回。ms)

| Roslyn / 参照 / 形 | 1 回目 | 2 回目 | 2–10 回の p50 | 11–50 回の p50 / p95 | 51 回目から p50 / p95 / 最大 | エラーの診断 p50 | 投げる変種 p50 |
|---|---|---|---|---|---|---|---|
| nuget / pack / concurrentBuild true | 1701 | 30 | 16.3 | 16.8 / 23.1 | **15.3 / 21.2 / 24.0** | 9.4 | 12.4 |
| nuget / pack / false | 1654 | 28 | 16.3 | 20.4 / 25.5 | 16.1 / 21.6 / 23.4 | 6.8 | 10.9 |
| nuget / pack / true、`ReplaceSyntaxTree` で前のを使う | 1706 | 39 | 17.0 | 18.9 / 21.9 | 16.7 / 21.9 / 24.6 | 8.3 | 10.7 |
| nuget / tpa / true | 1712 | 33 | 18.0 | 22.2 / 26.6 | 15.8 / 23.7 / 26.5 | 6.9 | 11.7 |
| SDK / pack / true | 736 | 41 | 18.8 | 19.5 / 26.1 | 18.8 / 21.8 / 24.3 | 11.1 | 13.2 |
| nice0: nuget / pack / true | 1665 | 28 | 17.6 | 20.0 / 23.2 | 16.0 / 19.3 / 20.4 | 8.0 | 11.3 |

- 前のコンパイルを使い回しても(`ReplaceSyntaxTree`)、並列にしても速くならない。54 行のファイルでは束ねる仕事がない。
- 続けると速くなる: 1000 世代の記録で、コンパイルは 2–100 回目 p50 18–23 ms、100–300 回目 14–17 ms、500–1000 回目 **7–8 ms**(p95 8–10 ms)。tier-1 の JIT が行きわたるため(推論)。
- エラーの文は `DefaultPolicy.cs(34,38): error CS0117: 'FocusedWindow' does not contain a definition for 'Clos'`(行と列つき)。

### c. collectible ALC の世代

- **50 世代**(nice19、`results/nice19/alc.jsonl`): 現役になったのが 47。断ったのが決めたとおり 3: 世代 10 はコンパイルのエラーで前の世代のまま、20 は factory が投げて候補をアンロード、30 は試しの `Decide` が投げて候補をアンロード。食い違い 0。手放した文脈は**すべて GC 2 回で消えた**(確かめに 12 / 15 / 19 ms。中央値 / p95 / 最大)。差し替えの全体(コンパイル、読み込み、factory、試し)は 22 / 33 / 43 ms。うち読み込み p50 0.23 ms、factory 1.25 ms、試し 0.4 ms。投げた例外(collectible の世代のコードのスタックを持つ)は、捨てれば文脈を生かさない。
- **300 世代**: アンロードあり 120 MB(世代 2)→ 149 MB(世代 300)、1 世代あたり 89 KB。アンロードなし(前の世代を全部持つ)115 → 170 MB、179 KB。持ち続けた世代 1 つは約 70 KB。
- **1000 世代**(読み込まずにコンパイルだけする対照と並べた):

| | 世代 2 | 50 | 100 | 300 | 600 | 1000 | 増え方(50–300 / 300–600 / 600–1000) |
|---|---|---|---|---|---|---|---|
| コンパイルだけ: VmRSS | 113 MB | 128 | 133 | 147 | 165 | 172 | 75 / 61 / 24 KB/回 |
| 読み込み + アンロード: VmRSS | 120 MB | 122 | 128 | 150 | 155 | 166 | 98 / 22 / 25 KB/回 |
| コンパイルだけ: RssAnon / RssShmem / GC ヒープ | 31 / 29 / 10 | | | 50 / 42 / 15 | | 70 / 48 / 22 | |
| 読み込み + アンロード: 同じ | 36 / 30 / 11 | | | 49 / 45 / 14 | | 57 / 53 / 22 | |

  増えるのは Roslyn と JIT の側(読み込まなくても同じだけ増え、だんだん鈍る)。RssShmem は .NET の W^X の二重写しの実行コード、GC ヒープは Roslyn のキャッシュ(推論)。世代をアンロードする仕組みは測れるほどのものを残さない。1000 世代でも、アンロードの確かめは毎回 GC 2 回(500–1000 世代で 20 / 27 / 33 ms。ヒープが大きくなった分)。
- **落とし穴**: 計測のループの中(長く回る `Alc` の本体)で `AssemblyLoadContext.All.Count()` を呼ぶと、**1 つおきの世代が GC 60 回でも消えず、次の差し替えで消えた**。同じ数えを `[MethodImpl(NoInlining)]` の小さいメソッドへ移すと、また `DOTNET_TieredCompilation=0` にすると、すべて 2 回で消える。切り分け(`alcmin`): 読み込んですぐアンロード、新旧を重ねる、型を列べる、factory を呼ぶ、のどれでも 2 回。原因は、tier-0 のコードが長く回るメソッドの一時変数(最後に返した文脈を持つ列挙子)を生かしていること(推論。ランタイムのソースは読んでいない)。`results/nice19/alc.jsonl` の 3 行目(`--census inline`)が記録。
- **ホストに似たプロセスの RSS**(`rss`。VmRSS / RssAnon / RssFile、スレッド): 起動直後 33 MB(5)→ 既定のポリシーで 200 回 `Decide` し見張りを 2 s 回した後 **51 MB**(12–13。X2 の 38–62 MB と同じ程度)→ 最初の世代の後 **122–124 MB**(17–27)→ 20 世代と GC の後 119–122 MB。RssAnon は 12 → 30–39 MB、RssFile は 33 → 56 MB(Roslyn の DLL)。TPA の参照では最初の世代の後 193 MB、20 世代の後 189 MB(RssAnon 105 MB)。
- **大きさ**: nuget.org の Roslyn は `Microsoft.CodeAnalysis.CSharp.dll` 7,079,208 B と `Microsoft.CodeAnalysis.dll` 3,103,056 B(計 10.2 MB)。CorFlags は ILOnly、ManagedNativeHeader なし、**ReadyToRun でない**。出力にはほかに 13 の言語の付属の資源が 6.8 MB(`SatelliteResourceLanguages` で外せる)。出力の全体は 18.1 MB。SDK の Roslyn は 20.4 MB と 8.75 MB、ILLibrary と ManagedNativeHeader 196 B(ReadyToRun)。参照は pack の 167 個で 4.36 MB、ランタイムのディレクトリの 172 個で 57.5 MB。

### d. コンパイルとセッションの遅れの干渉(ms)

nice19、各形 3 回。温まった相は約 4000 試料、冷えた相は約 500 試料。kokeWM 役の往復の p50 / p99 / p99.9 / 最大(10 ms を超えた数)。50 ms を超えた試料はどの形でも 0。

| 形 | 冷えた相(最初のコンパイル) | 温まった相(続けてコンパイル) | 温まった相の GC(停止の合計 / 1 回の最大) |
|---|---|---|---|
| idle | — | 0.09 / 0.21 / 0.28 / 0.91(0) | なし |
| pool、concurrentBuild true | 0.10 / 3.20 / 7.54 / 7.54(0) | 0.09 / 1.75 / 3.05 / 10.12(1) | 1185 ms / 13.6 |
| pool、false | 0.09 / 0.35 / 9.52 / 9.52(0) | 0.09 / 1.58 / 2.77 / 8.90(0) | 1165 ms / 12.9 |
| 専用スレッド、true | 0.09 / 1.05 / 4.00 / 4.00(0) | 0.09 / 1.61 / 4.18 / 12.62(2) | 1229 ms / 12.5 |
| 専用スレッド、false | 0.09 / 0.61 / 9.80 / 9.80(0) | 0.09 / 1.58 / 2.50 / 8.47(0) | 1161 ms / 12.7 |
| 専用スレッド、false、スレッドの nice 19 | 0.08 / 1.89 / 5.27 / 5.27(0) | 0.09 / 1.61 / 3.27 / 10.71(1) | 1216 ms / 11.8 |
| cycle(毎回アンロードと GC 2 回) | 0.09 / 3.66 / 7.62 / 7.62(0) | **0.17 / 10.41 / 12.72 / 17.00(34)** | 18888 ms / 13.6 |

- 温まった相の GC: コンパイルだけの形で約 40 s のうち停止 1.2 s(約 3 %)、cycle で約 45 s のうち 18.9 s(約 40 %)。1 回の停止の最大は 11.8–13.6 ms。
- スレッドプールの仕事の遅れ(予定の時刻から)も同じ形: 温まった相の p99 1.4–1.8 ms、最大 6–12 ms。cycle で p99 9.8 ms、最大 12.5 ms。置いた時刻からの遅れは最大 2.2 ms(cycle で 11 ms)。プールは飢えない(コンパイルが pool を使うとプールはスレッドを足す)。
- **nice0**(各形 1 回、温まった相は約 830 試料): 往復の p99 0.80–1.49 ms、最大 5.3–10.5 ms。cycle で p99 9.65 ms、最大 12.55 ms。50 ms を超えた試料は 0。
- 読み: この機械では、コンパイルをどこで回すか(プールか専用スレッドか)も concurrentBuild もスレッドの nice も、測れる差を作らない。セッションに届くのは GC だけ。ブロックする GC はすべてのマネージドのスレッドを止めるので、停止の最中に来た要求は最大で約 13 ms 待つ。アンロードを確かめるために GC を強いるのが一番高い(続けると p99 10 ms)。最悪の 17 ms でも Binding の 50 ms の 3 分の 1。

## 計画へ

1. **保存から効くまで**: debounce + コンパイル(p50 15–16 ms、p95 21–24 ms。数百回の後は 7–8 ms)+ 読み込み、factory、試し(約 2 ms)+ SetBindings の往復(1 ms 未満、X2)。ConfigWatcher と同じ 50 ms の静けさなら約 70–80 ms、150–300 ms の debounce なら 170–330 ms。アンロードの確かめ(GC 2 回、13–27 ms)は効くまでの道に置かない。
2. **最初の保存を速くするには温めておく**: ホストの起動から最初のコンパイルまでは 1.8 s(Roslyn の JIT)。Hello は今までどおりすぐ送り(キャッシュした世代、最後に動いた世代、内蔵の既定のポリシーのどれか)、その後にコンパイルの専用スレッドで今のソースを 1 回コンパイルする。冷えたコンパイルの間もセッションの往復は最大 10.1 ms だった(nice0 の cycle。nice19 では 9.8 ms)。NuGet の Roslyn を ReadyToRun にするなら発行時の crossgen2(`PublishReadyToRun`)で、そのランタイムのパックを nuget.org から取るもう 1 回の restore が要る。温めておけば要らない。
3. **コンパイルはホストの中**で、専用スレッド、`concurrentBuild: false`(速さは同じで、コアを 1 つしか使わない。コアの少ない機械で kokeWM と競らない。この機械では差を測れなかった)。子プロセスに移す理由は遅れにはない。払うのはメモリ: Roslyn を入れたホストは約 120 MB で、コンパイルのたびにゆっくり増える(1000 回で約 170 MB、増え方は 1 回 25 KB へ鈍る)。上限が要るなら、世代の数か RSS の上限でホストを起動し直す(道はある。S6 で 0.5–1 s、その間は FloatingPolicy)。保存ごとに子プロセスでコンパイルすると、ホストは 51 MB のままだが保存のたびに 1.8 s(ReadyToRun でも 0.8 s)かかり、生かしておく子は同じメモリを別のプロセスで持つだけ。
4. **参照は targeting pack を先に、無ければ TPA**。pack はランタイムと同じ major.minor(10.0.*)の最も新しいもの。Arch では dotnet-targeting-pack(dotnet-sdk が依存する。ランタイムだけの入れ方には無い)。TPA は依存を増やさず `DefaultPolicy.cs` も通るが、匿名のメモリが 68 MB 増え、実装のアセンブリを参照するので型の置き場所の違いに弱い(Basic.Reference.Assemblies の README の言う "fragile")。Basic.Reference.Assemblies.Net100(約 2 MB、もう 1 回の restore)は 3 つ目の道で、測っていない。
5. **ホストのコードの決まり**(c から):
   - 世代に触るもの(読み込み、factory、呼び出し、アンロード、WeakReference の確かめ)はすべて小さい `[MethodImpl(NoInlining)]` のメソッドに置く。長く回るメソッド(セッションのループ、監視のループ)で文脈を持たない、`AssemblyLoadContext.All` を列べない。tier-0 のコードが一時変数を生かす。
   - 試してから現役にする(`Connected` と、空の世界での `Decide`)。コンパイルのエラー、factory の例外、試しの例外のどれでも前の世代が残る。
   - アンロードの確かめは遅らせる。「次の差し替えまでに消えていなければ漏れ」と数え、「すぐ GC を N 回して消えなければ漏れ」とはしない。GC を強いるなら要求の道の外で、1 回あたり約 13 ms の停止を払う。
6. **配布**: Roslyn で 10.2 MB(付属の資源 6.8 MB は外せる)、lock ファイルに 3 つ(CSharp、Common、Analyzers。最後のはプレリリースの版で、ビルドに何も足さない)。どれも MIT。

## 測っていないこと

- 冷えたページキャッシュ(ログインの直後): 今のホストより Roslyn の 10 MB と参照の 4.4 MB を多く読む。
- コアの少ない機械。concurrentBuild true は、そこでは kokeWM と競るはず(推論)。
- 本物のホスト(`PolicySession`、Supervisor、kokeWM)の中での差し替え。スパイクの kokeWM 役は Python。
- 複数のファイルのポリシー、大きいポリシー、`#load` のような取り込み。
- ポリシーがスレッド、タイマー、イベントの購読を残す場合のアンロード(ドキュメントでは止まる)。
- Server GC、ReadyToRun にした NuGet の Roslyn、Basic.Reference.Assemblies。

## 片付け

- `target/m3-x4` は 56 MB(`X4.SdkRoslyn/bin` の SDK の Roslyn の写しが 36 MB、`X4.Spike/bin` が 18 MB)。使い捨ての worktree `target/wt-x4`(Sdk のビルドに使った)は残してある(`git worktree remove target/wt-x4` で消せる)。
- `~/.nuget/packages` に上の 3 つ(展開後 82 MB)。NuGet の HTTP キャッシュ(`~/.local/share/NuGet/http-cache`)にもその応答が入った。
- 追跡しているファイルは変えていない。

注(2026-12-15、公開のための片付け): 6 つのスクリプトの、作者のホームのディレクトリのパス(6 か所)は `~` で始まる形にした。ほかの行は変えていない。
