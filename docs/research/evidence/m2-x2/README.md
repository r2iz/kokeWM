# X2 スパイク: C# のポリシーの wire(M2 段階 0、2026-10-04)

計画 `docs/design/m2-plan.md` の段階 0 の X2 の出典(止める点: 往復の p99 が 20 ms を超える)。判定は計画の 14 章。

- 本体は `target/m2-x2/`。この節のファイルはその写し: `proto/`(スパイクの `.proto`)、`rust/`(prost の区切りの読み書き `src/frame.rs`、統計 `src/stats.rs`、計測の駆動 `src/bin/x2-driver.rs`)、`cs/`(`Koke.Policy.Wire`、`Koke.Policy.Host`、`Koke.Policy.Tests`。protoc の生成物 `Generated/Policy.g.cs` は 245 KB なので写していない。`gen-cs.sh` で作り直せる)、計測と検査のスクリプト、`results/` のログ(赤と緑、restore、計測)。
- 版: .NET SDK 10.0.112(`global.json`、rollForward latestPatch)、ランタイム 10.0.12、net10.0。protoc 36.1。**Google.Protobuf `[3.36.2]`**(nuget.org の最新の安定版。4.0.0-rc2 も出ている。protoc と同じ 36.x / 3.36.x にそろえる)。xunit 2.9.3、xunit.runner.visualstudio 3.1.4、Microsoft.NET.Test.Sdk 17.14.1 は手元のキャッシュから。Rust 側は prost / prost-build 0.14.4、rustix 1.1.5、rustc 1.98.1(すべてオフライン)。
- テスト: Rust 10 件(赤 → 緑)、C# 18 件(17 件を赤から緑、18 件目も赤から)。host の warm-up と fd の扱い(`Warmup.cs`、`Native.cs`、`Program.cs`)は計測でだけ確かめた。

## ネットにつないだ restore(ユーザーの決定 3 の (a) の 1 回)

1. 空のフィードでの事前の試し(`--source <空のディレクトリ>`): 足りないのは Google.Protobuf だけ。
2. すべてのソースを消して nuget.org だけを足すスパイクの `nuget.config` で、ネットの restore を 1 回。脆弱性の索引、`google.protobuf/index.json`、3.36.2 のパッケージを取った。
3. 1 の失敗が残した `packages.lock.json` のため Host と Tests が NU1101 になった。それを消して、`--source <空>`(手元のキャッシュだけ)で restore し直した。以後のビルドとテストは `--no-restore`。

ユーザーの `NuGet.Config` には資格情報つきの私的なフィードがある(どこにも写していない)。リポジトリの `nuget.config` で消さないと、restore がそこへつなぎに行く。

## 計測

i9-10850K(20 スレッド)、governor は powersave、ページキャッシュは温まった状態、デスクトップの負荷 5–7。すべて `build.lock` を持ち、ビルドと並べていない。host は継いだ socketpair の上の Release の apphost。ログは `results/measure-2.log` と `results/measure-load-2.log`。

**1 万回の連続の往復**(host は Hello の前に warm-up、Welcome の後に ping 3 回):

| 場面 | バイト(行き → 帰り) | p50 | p99 | p99.9 | 最大 |
|---|---|---|---|---|---|
| ping | 5 → 5 | 8.8 µs | 27 µs | 58 µs | 0.17 ms |
| manage | 64 → 40 | 12.1 µs | 36 µs | 127 µs | 0.59 ms |
| manage(パスのソケット) | 64 → 40 | 11.8 µs | 32.7 µs | — | — |
| 全状態(64 窓) | 6.3 KB → 199 B | 81 µs | 149 µs | — | 0.80 ms |
| manage(warm-up なし) | 64 → 40 | — | 31.5 µs | — | 11.5 ms(最初の要求) |

- **休んでいる host を要求ごとに起こす**: 10 ms 間隔 × 1000 で p50 68 µs、p99 168 µs、最大 0.53 ms。1 s 間隔 × 30 で p50 131 µs、最大 0.71 ms。
- **20 CPU をすべて塞ぐ**(同じ cgroup の busy loop。悲観的): 連続で p99 109 µs、p99.9 1.1 ms、最大 2.2 ms(前の実行では最大 11.6 ms)。10 ms 間隔で p99 1.9 ms、最大 2.8 ms。
- **大きい全状態**: 1024 窓(102 KB)で p50 0.74 ms、p99 1.8 ms。8000 窓(808 KB。1 MiB の上限の内)で p50 6.5 ms、p99 11.7 ms。
- **新しい host の最初の要求**: warm-up なしで最初が約 12 ms、2 つ目が約 5 ms(最初の本当の非同期の読み。.NET がソケットとスレッドプールのコードをコンパイルする)。メモリの中だけの warm-up では 5 ms が 2–3 つ目へずれるだけ。ping での呼び水だけでは最初の Manage が 4–9 ms。**メモリの中と、私的な socketpair の上で warm-up してから Hello を送る**と、最初の要求は 0.09–0.14 ms で山がない。
- **起動から handshake まで**(spawn → Hello、20 回、p50 / 最大): ランタイムの床(手で作った Hello、Google.Protobuf を読まない)28.1 / 31.3 ms。warm-up なし 37.4 / 39.4 ms(最初の Pong は 45.4 ms)。warm-up あり 74.1 / 77.0 ms(最初の Pong は同じ時刻)。全 CPU の負荷の下で 112–139 ms。host のメモリは 38–62 MB、12–15 スレッド。冷えたページキャッシュ(ログイン後の最初の起動)は測っていない。

## 期限の案(輸送と自明なポリシーの分。既定のポリシーの計算と GC は W5 / W7 で測り直す)

- **handshake(spawn → Hello)5 s**。外れたら Supervisor のバックオフでは落ちたものと数える。暖かい状態で 37–77 ms、負荷の下で 139 ms まで。余裕はログイン時の冷えたディスクの分。待つ間は FloatingPolicy。
- **ping は計画どおり 1 s ごと**。Pong は休みで最大 0.7 ms、負荷の下で 2.8 ms。
- **budget_ms**: Manage 100 ms(Wayfire の transaction の timeout)、Callback 50 ms(入力を保留している)、Activate 100 ms。
- **準備の点**: host は Hello の前に warm-up(メモリと socketpair)を済ませ、Hello を「準備できた」の意味にする。

## W1(Rust の wire)へ

- prost の `encode_length_delimited` と Google.Protobuf の `WriteDelimitedTo` は同じバイトを出す。golden の枠 `05 1A 03 08 AC 02` を両側で試験し、計測のすべての返事も言語をまたいで確かめた。
- **varint の覗きは自前で**。prost の `decode_length_delimiter` は不完全な前置きと不正な前置きを区別できない。1 MiB の上限なら前置きは 3 バイトまでなので、3 バイト目に継続の bit があればすぐ断る(`rust/src/frame.rs`)。
- **全状態は(再)接続のときだけ、後は差分**。64 窓で約 0.15 ms、8000 窓で約 12 ms。1 MiB にはこの形の窓が約 9–10k 入る。
- **ソケットは fd で渡せる**。.NET は `new Socket(new SafeSocketHandle(fd, true))` で受け、パスのソケットと同じ遅れ。Rust 側は子の端の CLOEXEC を外す(スパイクは rustix の `fcntl_setfd`)。`ClientLauncher` は posix_spawn の file actions の dup2 で行う。
- **.NET は継いだ fd に close-on-exec を付けない**(W2 に効く)。観測した flags は `04002`(O_NONBLOCK、CLOEXEC なし)。host が起こしたプロセスがソケットを持ち続けるので、host が死んでも compositor に EOF が来ない。host が自分で FD_CLOEXEC を付けること(付けると `02004002`)。Supervisor も EOF に頼らず、pidfd が終了を告げたら接続を閉じる。

## W3(C# の host)へ

- **区切りの読み書きは自前で**。`ParseDelimitedFrom` には大きさの上限がなく、NetworkStream では varint を 1 バイトごとの syscall で読む。スパイクの版は `cs/Koke.Policy.Wire/Frames.cs`(1 MiB の上限と 3 バイトの前置きの制限、`CalculateSize` と `WriteTo(Span)` で 1 枠 1 回の write)。
- **Hello の前の warm-up が要る**。メモリの中だけでは足りず、socketpair の上の 1 周が 5 ms の山を消す。`socketpair` と `fcntl` の P/Invoke が要り(`Native.cs`、`Warmup.cs`)、Hello の前に約 37 ms かかる。
- **生成物**: protoc はこの小さい proto から 245 KB、6967 行の `.g.cs` を 1 つ書く。コミットし、検査で作り直して差分を見る(Rust 側と同じ)。
- **`check-cs.sh` の作り方**: リポジトリの `nuget.config`(全ソースを消して nuget.org だけ)。`global.json` の固定、`--locked-mode` の lock ファイル、`dotnet restore --source <空>` のオフラインの restore、その後は `--no-restore` でビルドとテスト。`--disable-build-servers`、`MSBUILDDISABLENODEREUSE=1`、`UseSharedCompilation=false`(MSBuild とコンパイラのサーバが `capped.sh` より長く生きないように)。`DOTNET_CLI_TELEMETRY_OPTOUT=1`、`DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1`、`DOTNET_NOLOGO=1`。restore が失敗したら `packages.lock.json` を消してからやり直す。SDK の "Failed to load prune package data" は害がない。
- ReadyToRun と Native AOT は試していない(どちらもキャッシュにない NuGet のパックが要り、もう 1 回ネットの restore になる)。主に 37–74 ms の起動を縮めるもの。インラインのソケットの完了は効果が小さい(p50 12 → 8.5 µs、30 スレッド)。
- リポジトリの下の Rust のスパイクには、空の `[workspace]` と空の `clippy.toml` が要った(リポジトリの clippy の規則が `Instant::now` を禁じる)。

## 片付け

`target/worker-m2-x2`(366 MB)は消した。`target/m2-x2`(17 MB)は計測を作り直しなしで回せるよう、駆動のバイナリの写しを `bin/` に持つ。

注(2026-12-15、公開のための片付け): 12 のログ、4 つのスクリプトと駆動のソース 1 つの、作者のホームのディレクトリのパス(246 か所)は `~` で始まる形にした。ほかの行は変えていない。駆動の Rust の定数の文字列の `~` は展開されないので、回し直すときは自分の絶対パスにする。
