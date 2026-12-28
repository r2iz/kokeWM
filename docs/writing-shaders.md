<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ポリシーのシェーダを書く

C# ポリシー（ポリシー契約のステージ 4）から、ウィンドウのエフェクトや装飾用 UI ノードの塗りに独自のフラグメントシェーダを指定できます。SDK で GLSL をコンパイルするか、手元でコンパイルした SPIR-V を渡してください。

kokeWM は受け取った SPIR-V を子プロセスで検証します。パイプラインの作成にはヘルパーを使い、描画スレッドとは別のワーカーで組み立てます。エフェクトと UI の塗りには、出力ごとに共通の描画上限と監視ルールが適用されます。設計の詳細は [ADR-032 の決定 5–9](adr/0032-csharp-effects-and-shaders.md) を参照してください。

## 1. 必要なツールとシェーダの種類

kokeWM を起動する前に、SPIRV-Tools の `spirv-opt` と `spirv-val` があるディレクトリを絶対パスで `PATH` に追加してください。SDK で GLSL をコンパイルする場合は `glslc` `prlimit` `setsid` も必要です。

kokeWM は最初の検証時に一度だけ両ツールを検索し、以降は絶対パスで実行します。起動時の `PATH` に含まれる空の要素や `.` などの相対パスは無視します。ツールが見つからない場合は WARN を 1 回出力し、すべてのシェーダを `NoTools` で拒否します。エフェクトはフォールバックで描画します。

デフォルトパッケージなど、シェーダを宣言しないポリシーではツールを検索しません。検証用の子プロセス、ヘルパー、パイプライン用のワーカーも起動しません。

| `ShaderKind` | 用途 | ヘッダー | パラメータ数の上限 |
|---|---|---|---|
| `WindowPlane` | 平面のウィンドウに適用するエフェクト | [`koke/plane.glsl`](../policy/Koke.Policy.Sdk/Shaders/glsl/plane.glsl) | 16 |
| `WindowMesh` | シミュレーションや squeeze で変形するウィンドウのエフェクト | [`koke/mesh.glsl`](../policy/Koke.Policy.Sdk/Shaders/glsl/mesh.glsl) | 4 |
| `UiFill` | ウィンドウ装飾の UI ノードの塗り | [`koke/ui_fill.glsl`](../policy/Koke.Policy.Sdk/Shaders/glsl/ui_fill.glsl) | 16 |

頂点シェーダには組み込みの `plane.vert` または `mesh.vert` を使います。フラグメントシェーダはどの種類でも location 0 の `v_local` を受け取り、location 0 にアルファ乗算済みの色を `vec4` で出力します。

`WindowMesh` のシェーダは、ウィンドウ装飾のガラスがどこに見えるかも決めます。kokeWM はガラスごとに、ガラスの形に切り抜いた不透明な画像を用意し、ウィンドウと同じメッシュ、同じ値でシェーダに描かせます。その出力のアルファに応じて、背後のぼかしが見えます。シェーダで透明にした部分にはぼかしも残りません。

- ガラスのあるウィンドウでは、シェーダをガラスの数だけ余分に実行します。[フレームごとの上限](#フレームごとの描画上限)に達するとぼかしを省き、ガラスの色（tint）だけを描きます。
- ガラスの画像の色は binding 0 のウィンドウと同じですが、アルファは形の内側で常に 1 です。残す部分は位置、パラメータ、色で決めてください。アルファで決めると、半透明のガラスの部分だけ結果が変わります。
- ガラスの画像を描くときの `gl_FragCoord` は、出力の画素の位置と一致しません。模様は `koke_uv(v_local)` のようなウィンドウ内の位置から作ってください。

`WindowPlane` のシェーダでは、開いているウィンドウと閉じるウィンドウでガラスの扱いが異なります。

- 開いているウィンドウの装飾はシェーダを通りません。シェーダが描くのはウィンドウの内容だけなので、装飾のガラスはそのままぼかします。アプリが要求したぼかしは消えます。
- 閉じるウィンドウは装飾を含む 1 枚の画像をシェーダで描くので、ガラスの画像も `WindowMesh` と同じように描かせます。上の 3 つの注意が当てはまります。背景（`koke_second`）を読むシェーダでは、ガラスの色だけを描きます。

## 2. SDK でシェーダを指定する

ウィンドウを開閉するときに横方向に波打たせる例です。振幅 `6f` を `p[0].x` に、不透明度 `alpha.Current` を `p[0].y` に渡します。

以下は抜粋です。`Sway` をクラスとして定義し、`const string WaveGlsl` 以降を [Default.cs](../data/skel/policy/Default.cs) の `Create(PolicyContext context)` に組み込んでください。

```csharp
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Shaders;

sealed class Sway(Shader wave) : WindowEffect(EffectKinds.Open | EffectKinds.Close)
{
    protected override EffectSpec Build(EffectContext e)
    {
        var alpha = new EffectValue(EffectProp.Opacity, Sym.Select(e.Showing, 0.0, 1.0), Sym.Select(e.Showing, 1.0, 0.0));
        // 動く値は ShaderParams に順に(静的な値の後の p[] に入る)。
        return new EffectSpec { Values = { alpha }, Opacity = alpha.Current, ShaderParams = { alpha.Current } };
    }
}

// GLSL は C# の生の文字列に書く(下の注)。
const string WaveGlsl = """
    #version 450
    #extension GL_GOOGLE_include_directive : require
    #include "koke/plane.glsl"
    void main() {
        vec2 local = v_local;
        local.x += sin(local.y * 0.05 + koke_time() * 6.0) * p[0].x;
        koke_out = texture(koke_window, koke_uv(local)) * p[0].y;
    }
    """;

var wave = Shader.FromGlsl(WaveGlsl, ShaderKind.WindowPlane);
var policy = new PolicyBuilder(context)
    .Effects(new Sway(wave) { Shader = new EffectShader(wave, 6f) })
    .Build();
```

### 閉じるときに変形させる

`EffectKinds.Close` のエフェクトは、閉じたウィンドウの最後の画像を描画します。画像にはウィンドウの内容、装飾、影が 1 枚にまとまっています。`Squeeze` を指定すると、開くときや最小化するときと同じように画像全体が変形し、装飾のガラスも変形に合わせて背後をぼかします。

```csharp
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Effects;

sealed class SqueezeAway : WindowEffect
{
    public SqueezeAway() : base(EffectKinds.Close) => Input = EffectInput.Snapshot;

    protected override EffectSpec Build(EffectContext e)
    {
        var squeeze = new EffectValue(EffectProp.Squeeze, 0.0, 1.0);
        return new EffectSpec
        {
            Values = { squeeze },
            Animation = EffectMotion.FromTrigger(Animation.Timed(300)),
            Squeeze = Sym.Clamp(squeeze.Current, 0.0, 1.0), // 出力の下端の中央へ縮む（最小化の途中で閉じたときは、その行き先へ）
        };
    }
}
```

`.Effects(new SqueezeAway())` で登録し、`.Animate(AnimationTrigger.Close, Transition.Fade(...) with { UserEffect = new EffectId(1) })` のように閉じるときの規則から番号で指定します。

- 自作のエフェクトでは `Rotation` と、`WindowPlane` / `WindowMesh` のシェーダも閉じるときに使えます。シェーダは装飾と影を含む画像全体を 1 回で描きます。画像は影の届く範囲まで含むため、`koke_uv` が指す範囲は表示中のウィンドウより広いことがあります。
- `WindowMesh` のシェーダを使うには、エフェクトが `Squeeze` を出力する必要があります。縮めずにシェーダだけを使う場合は `Squeeze = 1e-6` のような小さい値を指定します。
- 色変換が必要なウィンドウと、装飾をまとめた画像を確保できなかった角丸のウィンドウでは、シェーダを使わずに変形だけを適用します。シェーダは色変換と角丸を再現できないためです。
- ユーザーが回したり傾けたりしたウィンドウでは、エフェクトの動きをその向きの上に重ねます。傾けたウィンドウは曲げられないため、`Squeeze` では平面のまま目標へ縮み、`WindowMesh` のシェーダは使いません。
- 変形には最小化の squeezimize と同じ描画経路を使います。squeezimize が試用や GPU 時間の監視で止まっている間は、規則の `UserEffect` 以外の部分（上の例ではフェード）で閉じます。

### GLSL の配置とコンパイルのタイミング

ポリシーディレクトリでビルドの対象になるのは `*.cs` だけです。ホストの作業ディレクトリは kokeWM と同じで、GDM では通常 `$HOME` です。`File.ReadAllText("wave.frag")` のような相対パスでポリシー内のファイルを読むと `FileNotFoundException` が発生します。上の例のように C# の生文字列リテラル `"""` を使うか、絶対パスで読み込んでください。

`Shader.FromGlsl(source, kind)` は呼び出した時点で `glslc` を実行します。小さなシェーダでも 1 つあたり約 0.1 秒かかります。数が多い場合やコンパイルに時間がかかる場合は、事前に SPIR-V にコンパイルして `Shader.FromSpirv(words, kind)` で渡してください。6 章の `glslangValidator -V` は GLSL にも使えます。

| `FromGlsl` の呼び出し元 | 制限時間 |
|---|---|
| ポリシーのエントリポイント `[PolicyEntry]` | 起動時の制限時間 1 秒のうち、残り時間から 100 ms を引いた分 |
| ポリシーの判断処理やイベントハンドラ | 制限時間が 100 ms なので、常に `LimitHit` |
| 呼び出し元の処理が終了した後に実行されるタスクやタイマー | ヘルパーの制限時間 10 秒のみ |

時間が足りない場合、ヘルパーは `GlslCompileException` を理由 `LimitHit` で送出します。ホストはハングと判定せず、新しい世代の読み込みを中止して前の世代を使い続けます。

### パラメータとテクスチャ

`WindowEffect.Shader = new EffectShader(shader, 静的な値...)` で固定値を指定し、`EffectSpec.ShaderParams` で動的な値 `SHADER_PARAM` を渡します。シェーダには**固定値、動的な値の順**で届きます。合計が平面で 16、メッシュで 4 を超えると、kokeWM が `INVALID` を返す前に SDK が `EffectException` を送出します。

binding 1 の入力は `EffectShader.Second` で選びます。`Old` は入力が `OldAndNew` のエフェクトでのみ指定できます。`Backdrop` はウィンドウの背景のコピーです。

### シェーダの宣言と再送

[`Shader.Key`](../policy/Koke.Policy.Sdk/Shaders/Shader.cs) は `"kokewm-shader-v1"`、ABI バージョン、kind、SPIR-V のワード列を順に連結したデータの SHA-256 です。ABI バージョンと kind はそれぞれリトルエンディアンの u32 です。

- エフェクトで使うシェーダと `PolicyBuilder.Shaders(shader)` で登録したシェーダは、SDK が接続時と保存時に世代ごとに 1 回、参照元の宣言より先に送信します。kokeWM がすでに保持しているキーには応答がありません。`UNKNOWN_SHADER` または `BUDGET` で拒否された場合は、次の宣言時に再送します。
- 装飾の `Build` 内で `shader.Fill(params, animated)` を呼ぶと、SDK が `UiFill.Shader` の参照先も同様に送信します。ウィンドウ単位のパッチも対象です。`UNKNOWN_SHADER` が返った場合は宣言と一緒に 1 回再送します。キーだけで塗りを指定する場合は `PolicyBuilder.Shaders(shader)` に登録してください。

検証に失敗すると `Event.ShaderRejected` にキー、拒否理由、最大 4 KiB の診断メッセージが届きます。`PolicyBuilder.OnShaderRejected` で受け取れます。ハンドラの有無にかかわらず SDK はログを 1 行出力します。

### 接続ごとの上限

シェーダの保存上限は 1 接続あたり 64 個、合計 16 MiB です。世代の宣言を始める `ResetDeclarations` で、次のキーだけを残します。

- 現在のエフェクトと UI の塗りが参照するキー
- 新しいシェーダが使えるまで残しておく旧バージョンのキーと、実行中のエフェクトが開始時に使っていたバージョンのキー
- 前回の `ResetDeclarations` 以降に送信したキー。今回の宣言に先立って送信し、後からウィンドウ単位のパッチだけで使う塗りも含みます。
- 検証中のキー

ホットリロードのたびに過去の全バージョンが蓄積することはありません。接続から削除したキーについても、kokeWM はセッション中、検証済みのワード列や拒否・隔離の記録を保持します。同じキーを再送すると、再検証なしで利用できるか、前回と同じ拒否理由が返ります。

別途、1 接続で管理するキーには検証中・検証済み・拒否済み・隔離中を合わせて 1,024 個の上限があります。上限に達すると新しいキーは `BUDGET` で拒否し、記録しません。既知のキーには引き続き応答します。再接続するとカウントはリセットされます。

## 3. ABI v1 のレイアウト

GLSL では `#extension GL_GOOGLE_include_directive : require` を指定し、`#include "koke/plane.glsl"` などでヘッダーを読み込みます。ヘッダーにはプッシュ定数ブロック、バインディング、`v_local` と `koke_out`、`koke_uv` や `koke_time` などの関数が定義されています。関数は検証時にインライン展開されます。

プッシュ定数ブロックは最大 256 B です。使用する範囲だけ宣言してください。宣言しなくても描画できます。kokeWM はシェーダが読み取る範囲だけを送信し、`p[]` の未指定の要素を 0 で埋めます。エフェクトの進捗を表す共通の変数はないので、必要に応じて動的な値で渡してください。

| 種類 | オフセット（バイト） | 内容 |
|---|---|---|
| `WindowPlane` | 0–151 | `plane.vert` の先頭部分。`koke_corner` `koke_drawn` `koke_plane` `koke_radii` `koke_tint` `koke_uv_origin` `koke_uv_s` `koke_uv_t` |
| | 152–159 | パディング |
| | 160 | `koke_tpsx` — エフェクト開始からの秒数、予約値 0、スケール、予約値 0 |
| | 176 | `koke_size` — ウィンドウレイヤーの物理幅・高さ、論理幅・高さ |
| | 192 | `p[4]` |
| `WindowMesh` | 0–239 | `mesh.vert` の先頭部分 |
| | 240 | `p0` |
| `UiFill` | 0–79 | `plane.vert` の `Plane` |
| | 80 | `koke_size` — ノードの物理幅・高さ、論理幅・高さ |
| | 96 | `koke_tsx` — ノードの表示開始からの秒数（`animated` が無効なら 0）、スケール、0、0 |
| | 112 | `koke_state` — 状態ワードのバージョン 1、状態ビット、0、0 |
| | 128 | `p[4]` |
| | 192–255 | 予約領域 |

`koke_state` のビット n−1 はポリシー契約のステージ 3 の `UiStateAtom` 番号 n に対応します。対象は 1 の HOVERED から 13 の XWAYLAND までです。ステージ 5 の 14 CAPTURED は含みません。

| 種類 | binding 0 | binding 1 |
|---|---|---|
| `WindowPlane` と `WindowMesh` | `koke_window` — ウィンドウレイヤーまたはスナップショット | `#define KOKE_SECOND` で `koke_second` が有効 |
| `UiFill` | 宣言すると `INTERFACE` で拒否 | `#define KOKE_BACKDROP` で `koke_backdrop` が有効。背景を読む塗りは毎フレーム再描画 |

## 4. SDK での GLSL コンパイル

[`GlslCompiler.Default`](../policy/Koke.Policy.Sdk/Shaders/GlslCompiler.cs) は 1 プロセスあたり 1 件ずつ shaderc の `glslc -O0` を実行します。util-linux の `setsid` で独立したセッションを作り、`prlimit --as=512MiB --cpu=5 --core=0` でリソース使用量を制限します。

実時間の上限は 10 秒です。ホストのウォッチドッグが監視する処理では、2 章の制限時間も適用されます。ソースの書き込みからコンパイラの終了、子プロセスが保持するパイプのクローズまでが対象です。`PATH` 上の `glslc` が子プロセスを残すラッパースクリプトでも、タイムアウト時にはプロセスグループ全体を強制終了します。次のコンパイルはすぐに実行できます。

コンパイルごとに `TMPDIR` 配下（未設定なら `/tmp`）にパーミッション 0700 の `koke-glsl-*` ディレクトリを作成します。ここに `koke/<種類>.glsl` を書き込み、終了後に削除します。容量不足などで書き込めなかった場合も、次回は新たに作成します。

失敗すると `GlslCompileException` が発生し、ホストは前の世代を使い続けます。

| 理由 | 原因 |
|---|---|
| `ToolMissing` | `glslc` `prlimit` `setsid` のいずれかが見つからない |
| `LimitHit` | リソースや時間の上限に達した、または一時ファイルの書き込みに失敗した |
| `CompileError` | コンパイルエラー。`Log` は最大 4 KiB |

最適化とループ展開は kokeWM の検証時に行います。100,000 回繰り返す `[[unroll]]` のサンプルでは、`glslc -O` は 46 GB を消費しました。`-O0` ではループを展開せず、約 0.1 秒、85 MiB でコンパイルできました。検証用の子プロセスが展開中に上限に達すると `UNROLL_BUDGET` になります。

## 5. シェーダが拒否される条件

### 受信時のチェック

次のいずれかに該当すると、kokeWM は `DeclarationsRefused(SHADER, INVALID)` を返します。対象のキーは `RefusedDeclaration.Shader` に入ります。同じデータを再送しても結果は変わりません。

- SPIR-V のサイズが 960 KiB を超える、またはバイト数が 4 の倍数でない
- ABI バージョンが 1 以外、または kind が未定義
- キーが内容から計算した SHA-256 と一致しない

2 章の接続ごとの上限を超えた場合や、検証待ちキューが満杯の場合は `BUDGET` を返します。この拒否は記録されないため、次の世代で再送できます。

### 検証とパイプライン作成

検証用の子プロセスやパイプライン作成用のヘルパーで問題が起きると、`Event.ShaderRejected` が届きます。`CompileBudget` と `Driver` は検証に合格した後のパイプライン作成中に発生します。通知には宣言時のキーが含まれます。

| 理由 | 拒否条件 |
|---|---|
| `Form` | SPIR-V のバージョン、capability、extension、import、実行モード、特殊化定数、エントリポイント、型の走査上限が検証条件を満たさない |
| `Invalid` | `spirv-opt` または `spirv-val` がエラーを返した |
| `Loop` | 展開後もループ、後方分岐、関数呼び出しが残る |
| `Limit` | 展開後の重み付き命令数、サンプル数、ID の上限値のいずれかが規定値を超える。規定値は順に 4,096、16、65,536 |
| `Interface` | プッシュ定数ブロック、バインディング、入出力が ABI に合わない |
| `UnrollBudget` | 大規模なループ展開などで検証プロセスが時間やメモリの上限に達した |
| `CompileBudget` | パイプライン作成用のヘルパーが時間やメモリの上限に達した |
| `NoTools` | 実行時に SPIRV-Tools が見つからない |
| `Driver` | パイプライン作成用のヘルパーが異常終了した |
| `Quarantined` | 試用中にデバイスロストが発生した、または kokeWM が異常終了した |

GPU の処理時間に上限を設けるため、命令数には重みを付けます。`inverse` は 16、`determinant` は 6、行列 × 行列は 12、`outerProduct` と行列 × ベクトルは各 4、それ以外は 1 です。

### ループ・関数・discard

反復回数が固定のループには GLSL なら `[[unroll]]`、HLSL なら `[unroll]` を付けてください。kokeWM はネストしたループも展開します。次のようなループが展開後も残ると `Loop` になります。

- 展開指定がないループや、反復回数が動的に決まるループ
- `break` を含む `while (true)` や do-while ループ
- `[[unroll]]` の中に `break` `return` `continue` があるループ

コンパイラや kokeWM が削除した到達不能なループは拒否の対象外です。ヘッダーの関数も自作の関数もインライン展開できれば使えます。再帰などで関数呼び出しが残ると `Loop` になります。

`discard` は使用できます。glslang が生成する `OpDemoteToHelperInvocation` に対応する機能を kokeWM が有効にします。

### 再試行のタイミング

拒否されたキーを再送すると、原則として同じ理由がすぐに返ります。

- `NoTools` と `Driver` は次の起動時に再試行します。
- 検証プロセス自体の失敗でも `UnrollBudget` が返ります。実時間 2 秒以内に応答がなかった場合や応答が壊れていた場合は、その接続中だけ結果を保持します。ホストの再起動などで再接続すると、次の宣言時に再検証します。
- `CompileBudget` は再起動後も有効です。高負荷で CPU 時間を確保できず、実時間 20 秒の上限だけを超えた場合も記録されます。

`CompileBudget` の記録は状態ディレクトリの `shaders/compile-budget/` にあります。検証済みワード列の SHA-256 とドライバの組み合わせごとに空ファイルを 1 つ作成し、上限の 4,096 件を超えると古い順に削除します。引数なしの `kokectl effects reset` かファイルの削除で記録を消すと、次の起動時にパイプラインを再作成します。現在のセッションでは拒否されたままです。

## 6. HLSL を自分でコンパイルする

SDK には HLSL コンパイラが付属しません。glslang で SPIR-V にコンパイルし、`Shader.FromSpirv` に渡してください。

```sh
prlimit --as=536870912 --cpu=30 --core=0 -- \
  glslangValidator -V -D -S frag -e main --target-env vulkan1.3 -o fx.spv fx.hlsl
```

`-O` は付けず、最適化とループ展開は kokeWM に任せてください。glslang の HLSL フロントエンドは `[unroll]` を自ら展開するため、上の例のようにリソース使用量を制限します。100,000 回のループでは 1.29 GB、26 秒かかりました。

- ウィンドウには binding 0、2 枚目のテクスチャには binding 1 を使います。同じ binding の `Texture2D` と `SamplerState` は kokeWM が `--convert-to-sampled-image` で結合します。
- 旧形式の `sampler2D` と `tex2D` を使う場合は `--hlsl-dx9-compatible` を指定してください。
- プッシュ定数は `[[vk::push_constant]]` 付きの cbuffer で宣言し、ヘッダーとオフセットを合わせます。`WindowPlane` の `p` はオフセット 192 です。

Slang、DXC、spirv-cross での動作は未検証です。生成する SPIR-V の要件はどのツールでも同じです。

## 7. エフェクトのフォールバック

kokeWM は**エフェクト開始時に 1 回だけ**シェーダを使えるかどうかを判定します。使えない場合は指定した `Fallback` を実行します。`Fallback` が未設定の場合や、そちらのシェーダも使えない場合は即座に切り替わります。

`Fallback` の実行中にシェーダの準備が整っても、最後まで `Fallback` が続きます。逆に、実行中にシェーダが使えなくなった場合は、元のエフェクトを組み込みの平面またはメッシュで描画し続けます。ポリシー側で切り替えを実装する必要はありません。

### エフェクト開始時の判定

| 状況 | 挙動 |
|---|---|
| 検証中（1 件あたり数 ms から約 200 ms） | `Fallback`。ホットリロード時に同じエフェクトの旧シェーダが Ready でパイプラインもあれば旧版を使用 |
| パイプライン作成中 | `Fallback`。作成後に開始するエフェクトからシェーダを使用。初回の作成に約 1 秒かかる場合もある。バイナリ（blob）があればワーカーで数 ms |
| `ShaderRejected` で拒否、または `Quarantined` で隔離 | `Fallback`。同じエフェクトの旧シェーダとパイプラインが利用可能なら旧版を使用 |
| 2 ms の監視でシェーダが無効化された | 設定の再読み込みまたは `kokectl effects reset` まで、そのセッションでは `Fallback` |
| 状態ディレクトリがない、または別の kokeWM が使用中で試用マーカーを管理できない | セッション中はカスタムシェーダを指定したすべてのエフェクトで `Fallback` |
| デバイスロストからの復旧中 | CPU に保持した blob からパイプラインを再構築するまで `Fallback`。ヘルパーは不要 |

### フレームごとの描画上限

ウィンドウのエフェクトと UI の塗りを合わせて、出力ごとに 1 フレームあたり次の上限があります。

| 項目 | 上限 |
|---|---|
| カスタムシェーダの描画回数 | 8 回 |
| 物理ピクセルでの描画面積の合計 | 出力面積の 3 倍 |
| Σ 描画面積 ×（重み付き命令数 + 16 × サンプル数） | 6×10⁹ |

GPU への送信順に集計し、上限を超える描画は加算しません。該当するエフェクトはそのフレームだけ組み込みシェーダで描画します。UI の塗りについては 9 章を参照してください。

次の場合も、該当フレームではカスタムシェーダを使いません。

- エフェクトがウィンドウを変形させたのに `WindowPlane` を指定しているなど、描画方法と種類が一致しない場合。描画方法はフレームごとに決まり、開始時の判定には含まれません。ログに WARN が 1 回出ます。
- パラメータ数が平面で 16、メッシュで 4 を超えた場合
- 動画プレーヤーなどの YCbCr ウィンドウを平面で描画する場合

変形したウィンドウなどのオフスクリーンレイヤーでもシェーダを使えます。binding 1 は透明です。描画回数や面積は出力のフレームに加算します。アイドル時のアップロードなど、フレーム外のコマンド送信でレイヤーを記録する場合だけカスタムシェーダを使いません。

### テクスチャと配列の読み取り

`EffectSecond.Old` ではグリッドのクロスフェードなどで保持している変更前のウィンドウ内容を読み取れます。変更前の画像がない場合は透明です。`Backdrop` は、そのウィンドウを描く直前の背景のコピーです。変形したウィンドウでは透明になります。

シェーダはウィンドウレイヤーの値を色変換せずに読み取ります。カラーマネジメントが有効なウィンドウでは、組み込みシェーダと色が異なる場合があります。

- `texelFetch` で画像外の座標や存在しない mip レベルを指定すると、`robustImageAccess2` により透明な 0 が返ります。`texture` は画像の端にクランプします。
- GPU が `VK_EXT_pipeline_robustness` に対応していないとパイプラインの作成に失敗し、`Driver` で拒否されます。kokeWM の検証に使った Arc（anv）は対応しています。
- プッシュ定数や関数内の配列、ベクトル、行列の動的な添字は、検証時の R2S で `--graphics-robust-access` を適用して範囲内に収めます。範囲外の添字では端の要素を読みます。追加した命令も 4,096 命令の上限に含まれ、`LIMIT` になる場合があります。

### 再起動時の復元

kokeWM は最後に正常に適用できた宣言とともに、参照先の検証済み SPIR-V を元のキーで `<state>/declared/shaders.bin` に保存します。再起動時はポリシーの接続前でもこのスナップショットを使えます。

復元時には `spirv-val` と kokeWM 内部のチェックを再実行します。Ready になってパイプラインが完成するまでに始まるエフェクトや、保存されていないキーを参照するエフェクトには `Fallback` を使います。

## 8. 試用・隔離と GPU 時間の監視

カスタムシェーダには、ウィンドウを閉じる際のスナップショット、キューブ、魚眼など、負荷の高い組み込みエフェクトと同じ試用の仕組みを使います。[ADR-027 の決定 13](adr/0027-effects-and-fx.md) に詳細があります。

### 状態を調べる

`kokectl effects status` を実行すると、エフェクト一覧の後に `user shaders` セクションが表示されます。シェーダごとに 1 行でキーと次の情報を確認できます。シェーダがないセッションではこのセクションは表示されません。

| 項目 | 表示 |
|---|---|
| 検証・描画状態 | `checking` は検証中、`ready` は検証済み。`pipeline pending` はパイプライン作成中、`pipeline built` は描画可能 |
| 拒否・隔離 | `rejected (理由)` または `quarantined` |
| 監視による無効化 | `sent back (user)`。無効化後に宣言から外れたシェーダは `absent` |
| 試用状態 | `untried` は未試用、`trying` は試用中、`proven` は合格、`quarantined` は隔離中 |

状態ディレクトリに書き込めない場合や別の kokeWM が使用中の場合は、試用マーカーを管理できず、シェーダは描画されません。試用状態は `off (not drawn)`、先頭行は `no heavy effect or user shader runs` になります。GPU 時間の集計表には出力ごとに `user` 行が表示されます。

### 試用と隔離

そのビルドで初めてシェーダを使うフレームを送信する前に、kokeWM は状態ディレクトリに `trial/user-<鍵の 16 進>` というマーカーを書き込みます。キーには宣言時の SHA-256 を使います。スナップショットから復元したシェーダも同じキーです。

GPU がそのフレームの処理を終えて画面に表示してから 10 秒間デバイスロストがなければ、試用に合格し、マーカーが消えます。7 章の上限を超えて描画を見送った分は試用にも監視にも含めません。毎回上限を超えるシェーダは試用中のままです。

試用中にデバイスロストが起きると、試用中の全シェーダを隔離し、`ShaderRejected` でポリシーに通知します。拒否理由は `Quarantined` です。SIGKILL などで kokeWM が異常終了するとマーカーが残ります。次の起動時にはポリシーの宣言を受け付ける前に、マーカーが残っているシェーダを隔離します。

隔離したキーの `DeclareShader` は検証せずに `Quarantined` で拒否します。そのキーを使うエフェクトの宣言は受け付け、7 章のルールで描画します。同じビルドでは設定を再読み込みしても隔離は続きます。新しいビルドでは再び試用します。

合格と隔離の記録はカスタムシェーダ用の `trial/users-proven` `trial/users-quarantined` と、組み込み用の `trial/proven` `trial/quarantined` に分かれています。m3（M6）はカスタムシェーダ用のファイルを読み書きしないため、m3 に戻してから同じ M7 ビルドに戻しても記録は残ります。

### GPU 時間の監視

出力ごとにカスタムシェーダを使ったフレームの GPU 時間 `PassTimes.user` を監視します。直近 2 秒間に対象が 24 フレーム以上あり、その半数以上で基準値 2 ms の 2 倍を超えると、対象フレームで使ったシェーダをセッション中は無効にします。`WindowMesh` のシェーダと、閉じるウィンドウを描く `WindowPlane` のシェーダがガラスの画像を描く時間は、ここには含まれず `PassTimes.scene` に入ります。

ログには WARN が 1 回出ます。新たに開始するエフェクトには `Fallback` を使い、実行中のエフェクトは組み込みシェーダで続けます。設定の再読み込みか `kokectl effects reset` で再び有効にできます。

### 隔離の解除と復旧

引数なしの `kokectl effects reset` で全シェーダの隔離と監視による無効化を解除します。kokeWM は宣言済みの SPIR-V を再検証し、起動時に隔離されていたスナップショットも読み直します。ポリシーからの再送は不要です。検証済みのキーはすぐに使え、次の描画時に試用が始まります。

`CompileBudget` の記録も削除され、次の起動時にパイプラインを再作成します。組み込みエフェクトの名前を指定した `kokectl effects reset EFFECT` はカスタムシェーダに影響しません。

**デバイスロストを繰り返す場合**は、ポリシーから原因のシェーダを取り除き、`<state>/declared/shaders.bin` を削除してから kokeWM を起動してください。試用に合格したシェーダはデバイスロストが起きても隔離されません。60 秒以内に 3 回発生すると kokeWM は終了しますが、次の起動で同じシェーダが復元されます。

## 9. UI ノードの塗り

`UiFill.Shader` ではノードの矩形全体を塗ってください。kokeWM がノードの物理サイズに合わせた RGBA16F テクスチャに描画し、画像の塗りと同じ方法で合成します。形状、角丸、クリッピング、不透明度、tint は kokeWM が適用します。

### キャッシュと再描画

キャッシュはウィンドウ、ノード、スケールの組み合わせごとに 1 つです。スケールの違う 2 つの出力にまたがるウィンドウでは、それぞれの出力に対応するキャッシュを使います。出力間のスケール差だけで毎回描き直すことはありません。

| タイミング | 挙動 |
|---|---|
| 初回描画、物理サイズの変更、デバイスの再作成 | フレーム終了後にキャッシュを作成。そのフレームでは何も描かないか、前のキャッシュを引き伸ばして使い、次のフレームから切り替える |
| シェーダ、params、物理・論理サイズ、スケール、状態ワードの変更 | そのフレームの送信開始時、キャッシュを読み取る前に再描画。状態ワードには hover などステージ 3 の `UiStateAtom` が入る |
| `animated` が有効 | ノードの表示中は出力が次のフレームを要求し、毎フレーム再描画。表示開始からの秒数は、その出力でノードを描かないフレームを挟むと再表示時に 0 に戻る |
| 描画上限を超過 | 前のキャッシュを維持し、空なら透明。再描画は次のフレームに繰り越す。初回生成とデバイスロスト後の再作成も同じ上限が適用される |
| ウィンドウの unmap または破棄 | キャッシュを破棄 |
| ノードを最後に描画した出力で 240 フレーム連続して未描画 | キャッシュを破棄。他の出力のフレームは数えないため、出力が停止している間は保持 |

`#define KOKE_BACKDROP` で binding 1 を読む場合は描画結果を使い回しません。毎フレーム、ノードを描く直前に背景をコピーして再描画します。変形したウィンドウやオフスクリーンレイヤーでは binding 1 は透明です。

描画先テクスチャは各辺を 64 px 単位で切り上げ、リサイズ中も使い続けます。サイズを超えたフレームでは収まる範囲を描いて引き伸ばすため、塗りが消えることはありません。

7 章の描画上限は、キャッシュの再描画、binding 1 を読む塗り、ウィンドウのカスタムエフェクトの順に適用します。

### 透明になる条件

- シェーダの検証中、パイプラインの作成中、またはシェーダが拒否された場合。拒否時にはキャッシュも破棄します。
- 試用中のデバイスロストで隔離された場合や、試用マーカーを書き込めない場合。試用にはエフェクトと同じく元のキーを使い、隔離は `kokectl effects reset` で解除できます。
- 2 ms の監視で無効化された場合。塗りの GPU 時間も `PassTimes.user` に含まれます。キャッシュは破棄され、設定の再読み込みか `kokectl effects reset` で再び有効になります。
- カーソルの UI ツリーに指定した場合。カーソルはスケールごとに CPU で描画します。

### 宣言のエラーと再起動

`UiDeclare` とスロット単位の `UiPatch` で、この接続でまだ送信していないキーを使うと、kokeWM は該当キーとともに `UNKNOWN_SHADER` を返します。ウィンドウエフェクト用のキーなら `INVALID` を返します。どちらもスロットは変更しません。ウィンドウ単位の `UiPatch` は受け付け、不明なキーの塗りを透明にします。

再起動用の `<state>/declared/shaders.bin` には、UI の塗りが参照するシェーダも元のキーで保存されます。ただし、シェーダで塗る装飾自体は保存されません。M6 の `ui/last-good.bin` にはステージ 3 で保存した UI ツリーが残ります。ステージ 4 のスナップショットには UI が含まれません。

再起動後にホストが装飾を宣言するまでは、以前の UI ツリーか非常用の枠が表示されます。デフォルトパッケージではシェーダによる塗りを使いません。

## ライセンス

`koke/*.glsl` ヘッダー、SDK（`Koke.Policy.Sdk`）、デフォルトパッケージ、Wire、Translate、`.proto`、skel、シェーダと UI のサンプルは [MIT ライセンス](../LICENSES/MIT.txt) です。この文書のコード例も MIT ライセンスで利用できます。コピーする際は著作権表示（Copyright (c) 2026 sim1222）とライセンス表記を残してください。対象範囲は [ADR-001 の決定 1](adr/0001-license-and-code-provenance.md) を参照してください。

kokeWM 本体には [GPLv3 §7 に基づく追加許諾](../LICENSES/kokeWM-policy-exception.txt) があります。許諾本文に列挙された MIT ライセンスのインターフェースだけを介して kokeWM と連携するシェーダとポリシーは、任意の条件で配布できます。

kokeWM と同梱する場合は、kokeWM 自体をこの追加許諾付きの GPL-3.0-or-later で配布してください。kokeWM の GPL 対象コードの改変や、そこから取り出したコードには追加許諾は適用されません。正確な条件は英語の許諾本文に従ってください。
