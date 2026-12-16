<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ポリシーのシェーダを書く

ポリシー(C# の SDK)は、窓の効果と、デコレーションのノードの塗りを、自分のフラグメントシェーダで描かせられる(契約の段 4。ADR-032 決定 5–9、m7-plan 4.7、m7-stage4-freeze 1.5)。シェーダは SPIR-V で kokeWM に送り、kokeWM が子プロセスで検べてから使う。この文書は、SDK で書く道、kokeWM が何を断るか、HLSL を自分でコンパイルするときの注意を書く。

- **今の状態(M7 の波 G の 2 回目の後)**: 窓の効果のシェーダは**描かれる**。ポリシーがシェーダとそれを名指す効果を宣言すると、kokeWM は子プロセスで検べ、パイプラインを helper で作り、描きのスレッドの外の worker で組み、組めたフレームから効果の窓をそのシェーダで描く(7 章)。UI の塗りのシェーダ(`UiFill`)も**描かれる**(G6: 9 章)。共通の予算(下の 7 章)は効いていて、効果と塗りで 1 つ(出力のフレームごと)。試用中の印での隔離(`Quarantined`)と 2 ms の見張りでの戻しも効いていて、効果と塗りで同じ(G5: 8 章)。
- **実行時に要るもの**: SPIRV-Tools の `spirv-opt` と `spirv-val` が、**kokeWM を起動した `PATH` の絶対のディレクトリ**にあること(m7-plan 12 の 3)。kokeWM は最初のシェーダを検べるときに 1 度だけ探して絶対の道で使う(空の要素や `.` のような相対の要素は探さない)。なければ、どのシェーダも `NoTools` で断られ、効果は fallback で描く(ログに WARN を 1 回)。シェーダを宣言しないポリシー(既定のパッケージを含む)では何も探さず、検べの子も helper もパイプラインの worker も起こさない。
- **ライセンス(2026-12-10)**: `koke/*.glsl` の header、SDK(`Koke.Policy.Sdk`)、既定のパッケージ、Wire、Translate、`.proto`、skel、シェーダと UI の見本は MIT(`LICENSES/MIT.txt`、Copyright (c) 2026 sim1222。ADR-001 の 2026-12-10 の追記)。この文書のコードの例も MIT で使ってよい(写すときは MIT の表記を残す)。(2026-12-12。文は 2026-12-13 にユーザーが承認した)本体の GPL には GPLv3 §7 の追加の許可が 1 つ付いた(`LICENSES/kokeWM-policy-exception.txt`): この header と SDK など、MIT の側のその文が挙げるものだけを通して書いたシェーダとポリシーは、kokeWM と一緒に配るときも好きな条件で配れ、そのときは kokeWM 自身を GPL-3.0-or-later とこの許可のまま配る。許可は kokeWM の GPL のコードを変えたものと、そのコードから取ったコードには及ばない(条件はそのファイルの英語の文のとおり)。

## 1. 3 つの種類

| 種類(`ShaderKind`) | 何を描くか | header | 利用者の値 |
|---|---|---|---|
| `WindowPlane` | 窓の効果(平らな窓) | `koke/plane.glsl` | 16 |
| `WindowMesh` | 窓の効果(simulation が曲げた窓、squeeze) | `koke/mesh.glsl` | 4 |
| `UiFill` | デコレーションのノードの塗り | `koke/ui_fill.glsl` | 16 |

頂点の段は kokeWM の組み込み(`plane.vert`、`mesh.vert`)で、利用者が書くのはフラグメントの段だけ。どの種類も入力は location 0 の `v_local`、出力は location 0 の `vec4`(前乗算の色)。

`WindowMesh` のシェーダが窓を描く間、kokeWM はその窓のデコレーションのガラスのぼかしを下に描かない(2026-11-20、judgment-log 125.2)。ガラスの色(tint)は binding 0 の層にあるので、シェーダが窓を透かせば、透けた所には何も残らない。kokeWM の組み込みの網が描くとき(シェーダのない効果、7 章の「シェーダなしで」描くフレーム)は、ぼかしは今までどおり。

## 2. SDK で書く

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

- **GLSL の置き場**: kokeWM がビルドするのはポリシーのディレクトリの `*.cs` だけで、ホストの作業ディレクトリはポリシーのディレクトリではない(kokeWM のもの。GDM の下ではたいてい `$HOME`)。`File.ReadAllText("wave.frag")` のような相対の道は見つからない(`FileNotFoundException`)。GLSL は上のように C# の生の文字列(`"""`)に書くか、絶対の道で読む(AU-5)。
- **時間**: `Shader.FromGlsl` は呼んだところで `glslc` を回す。ポリシーの入口(`[PolicyEntry]`)で呼べば、その時間はホストの入口の 1 秒(見張りの起動の上限)に数える。helper は入口の残りの時間(から 100 ms を引いたもの)しか使わず、足りなければ `GlslCompileException`(`LimitHit`)を投げ、その世代は読み込めず前の世代が続く(見張りの「固まった」にはならない。CX18-1)。小さなシェーダは 1 つ 0.1 秒ほどだが、シェーダが多いポリシーや重いシェーダは、前もって SPIR-V にコンパイルして `Shader.FromSpirv` で渡すのを勧める(6 章のコマンドの `glslangValidator -V` を GLSL にも使える)。決めや出来事(100 ms の見張り)の中の `FromGlsl` は時間が残らないので、いつも `LimitHit`。呼びが始めたタスクやタイマーが呼びの終わった後に回す `FromGlsl` は、その呼びの残りに縛られない(helper の壁時計 10 秒だけ)。

- `Shader.FromGlsl(source, kind)` は SDK の GLSL の helper でコンパイルする(4 章)。自分の SPIR-V は `Shader.FromSpirv(words, kind)`。鍵(`Shader.Key`)は契約のとおり `"kokewm-shader-v1"`、ABI、kind(それぞれ little-endian の u32)と語の SHA-256。
- 効果は `WindowEffect.Shader = new EffectShader(shader, 静的な値...)`。`EffectSpec.ShaderParams` が動く値(`SHADER_PARAM`)。**静的な値が先、動く値がその後**で、合わせて面 16、網 4 まで。越えれば SDK が `EffectException` を投げる(kokeWM の `INVALID` の前に)。`EffectShader.Second` は binding 1 に何を読むか(`Old` は入力が `OldAndNew` の効果だけ、`Backdrop` は窓の後ろの写し)。
- 効果が使うシェーダは SDK が効果と一緒に宣言する。UI の塗りは `shader.Fill(params, animated)`(`UiFill.Shader`)で、デコレーションの `Build` の中で作れば、SDK がそのシェーダを宣言と一緒に送る(段 4、世代に 1 回、名指す宣言の前に。窓ごとの patch の塗りも。kokeWM が `UNKNOWN_SHADER` で断れば宣言と一緒に 1 回送り直す)。鍵だけで作った塗りのシェーダは `PolicyBuilder.Shaders(shader)` で宣言する。
- ポリシーのシェーダ(効果が使うものと `PolicyBuilder.Shaders`)は世代ごと(接続の始めと保存のたび)に、宣言の前に送る(SDK がする。kokeWM が持っている鍵には何も返らない)。kokeWM が鍵を知らないと言った(`UNKNOWN_SHADER`)か置き場の予算で断った(`BUDGET`)ものは次の宣言で送り直す。
- 接続の置き場(64 個か 16 MiB)が数えるのは、今の宣言が名指す鍵とまだ検べている鍵だけ(2026-11-16 のユーザーの答え A2)。名指すのは宣言の効果と UI の塗りで、新しい版が描けるまで同じ効果が前に名指した版と、走っている効果が始めた時の版も入る(7 章の表)。前の `ResetDeclarations` の後に送った鍵も残る(世代の始めにその宣言の前に送ったシェーダ: 窓ごとの patch だけが後で名指す塗りも描ける)。`ResetDeclarations`(世代ごとの宣言の始め)で、ほかの鍵は接続から忘れられる。kokeWM のセッションの検べ済みの語、覚えた断り、隔離は残るので、忘れた鍵をまた送れば検べ直さずにすぐ使えるか同じ断りが返る。だからホットリロードで保存のたびに新しい版を送っても置き場は満ちない(満ちるのは、これらの鍵が合わせて 64 か 16 MiB を越えるときだけ)。
- 1 つの接続が知る鍵(検べ中、通った、断られた、隔離された)は 1,024 まで(2026-11-16 のユーザーの答え A1)。越えた新しい鍵は `BUDGET` で断られ、何も覚えない(知っている鍵の送り直しは前のとおり答える)。壊れたポリシーへの守りで、ふつうのポリシーは届かない。接続が新しくなれば数え直す。
- kokeWM の検べが断れば `Event.ShaderRejected`(鍵、理由、検べの言葉 4 KiB まで)が届く。`PolicyBuilder.OnShaderRejected` で聞ける(SDK はいつもログに 1 行書く)。

## 3. ABI v1(header が宣言するもの)

GLSL は `#extension GL_GOOGLE_include_directive : require` と `#include "koke/plane.glsl"` などで header を読む。header は push block、binding、`v_local`、`koke_out` と、少しの関数(`koke_uv`、`koke_time` など)を宣言する。関数は kokeWM の展開(R2S)で中に入るので使ってよい。

| 種類 | push block(256 B) | binding |
|---|---|---|
| `WindowPlane` | 0–151 `plane.vert` の頭(`koke_corner`、`koke_drawn`、`koke_plane`、`koke_radii`、`koke_tint`、`koke_uv_origin`、`koke_uv_s`、`koke_uv_t`)、152–159 揃え、160 `koke_tpsx`(効果が始まってからの秒、予約 0、スケール、予約 0)、176 `koke_size`(窓の層の物理の幅と高さ、論理の幅と高さ)、192 `p[4]` | 0 `koke_window`(窓の層かスナップショット)、1 `koke_second`(`#define KOKE_SECOND` のとき) |
| `WindowMesh` | 0–239 `mesh.vert` の頭、240 `p0` | 同上 |
| `UiFill` | 0–79 `plane.vert` の `Plane`、80 `koke_size`(ノードの物理と論理の寸法)、96 `koke_tsx`(`animated` ならノードが見え始めてからの秒、でなければ 0、スケール、0、0)、112 `koke_state`(状態の語の版 1、bits: bit n−1 が段 3 の `UiStateAtom` n(1 HOVERED – 13 XWAYLAND。段 5 の 14 CAPTURED は語に入らない)、0、0)、128 `p[4]`、192–255 予約 | 0 はない(宣言すれば `INTERFACE`)、1 `koke_backdrop`(`#define KOKE_BACKDROP` のとき。読む塗りは溜めず毎フレーム描き直す) |

- `p[]` に入らない値は 0。進み(progress)の記号はない: 要る効果は動く値で渡す。
- push block は要るところまでの宣言でよい(宣言しないシェーダも描ける。kokeWM はシェーダが読む長さだけ送る)。
- UI の塗りは kokeWM がノードの物理の寸法の溜めに描き、形、角、切り、不透明度は kokeWM が合わせる。シェーダは矩形の全部を塗ればよい。

## 4. GLSL の helper(SDK の実行時の依存: glslc、prlimit、setsid)

`GlslCompiler.Default`(`Shader.FromGlsl`)は shaderc の **`glslc -O0` だけ**を、util-linux の **`prlimit --as=512MiB --cpu=5 --core=0`** の子として、util-linux の `setsid` で自分のセッションに置き、壁時計 10 秒で殺す下で、プロセスの中で 1 度に 1 つ回す。最適化と展開は kokeWM の検べの仕事で、helper はしない(`glslc -O` は P0-2 で 100,000 回の `[[unroll]]` に 46 GB を取った)。

- `glslc`(shaderc)、`prlimit` と `setsid`(util-linux)がなければ `GlslCompileException`(`ToolMissing`)。上限に当たれば `LimitHit`、コンパイルの誤りは `CompileError`(`Log` は 4 KiB まで)。どれもホストの世代のコンパイルの誤りと同じく、前の世代が続く。
- **壁時計**は 1 回のコンパイルの全部を縛る: コンパイラの終わり、source の書き込み、コンパイラが残した子が持つ pipe の終わり(PATH の `glslc` が子を残す包みのスクリプトでも)。越えれば helper はコンパイラのセッション(プロセスの群)を殺して `LimitHit` を投げ、次のコンパイルはすぐ回る(CX18-2)。ホストが見張る呼び(ポリシーの入口など)の中では、壁時計は呼びの残りの時間から 100 ms を引いたものまで(2 章の「時間」)。
- include の道の header(`koke/<種類>.glsl`)は、コンパイルごとに一時のディレクトリ(`TMPDIR`、なければ `/tmp` の `koke-glsl-*`、0700)に書き、終わったら消す。書けなければ(一時のディレクトリが満ちた、など)そのコンパイルだけが `GlslCompileException`(`LimitHit`)で、次のコンパイルは書き直す(AU-9)。
- `-O0` は `[[unroll]]` を開かない: P0-2 の 100,000 回の見本も 0.1 秒、85 MiB ほどで、ループは kokeWM の検べに渡る(検べの子の上限で止まれば `UNROLL_BUDGET`)。

## 5. kokeWM が断るもの

**wire の形**(シェーダを読むとき。`DeclarationsRefused(SHADER, INVALID)`、`RefusedDeclaration.Shader` に鍵): 語が 960 KiB を越える、4 の倍数でない、ABI が 1 でない、知らない kind、鍵が中身の SHA-256 と合わない。同じバイトはいつも同じ断り(送り直しても通らない)。接続のシェーダが 64 か 16 MiB を越える、接続の知る鍵が 1,024 を越える新しい鍵、検べの待ちが満ちたときは `BUDGET`。どれも覚えない一時の断り(次の世代で送り直してよい)。置き場の 64 か 16 MiB は今の宣言が名指す鍵、前の `ResetDeclarations` の後に送った鍵、まだ検べている鍵だけを数え、`ResetDeclarations` でほかを忘れる(2 章)。

**検べ**(子プロセス。`Event.ShaderRejected`):

| 理由 | 何か | なぜ |
|---|---|---|
| `Form` | SPIR-V の版、capability、extension、import、実行の型、spec 定数、entry point、型の走査の上限 | 検べられる形だけを受ける |
| `Invalid` | `spirv-opt` か `spirv-val` が断った | — |
| `Loop` | 展開の後にループ、後ろへの枝、関数の呼びが残る | GPU の時間を前もって縛れない |
| `Limit` | 展開の後の命令が 4,096、sample が 16、id の上限が 65,536 を越える(命令は重みつき: `inverse` 16、`determinant` 6、行列 × 行列 12、`outerProduct` 4、行列 × ベクトル 4、ほかは 1) | 同上 |
| `Interface` | push block、binding、入出力が ABI と合わない | — |
| `UnrollBudget` | 検べの子が時間かメモリの上限に当たった(大きすぎる展開) | 展開は上限の下で回す |
| `CompileBudget` | パイプラインを作る helper が上限に当たった | — |
| `NoTools` | kokeWM の実行時の SPIRV-Tools がない(m7-plan 12 の 3) | — |
| `Driver` | パイプラインの helper が落ちた | — |
| `Quarantined` | 試用中にデバイスのロストか kokeWM の落ちがあった | — |

- **ループ**: 定数の回数の `[[unroll]]`(GLSL)と `[unroll]`(HLSL)のループは kokeWM が開く(入れ子も)。開けないもの(印のないループ、動的な境、`break` つきの `while (true)`、do-while、`[[unroll]]` の中の `break`、`return`、`continue`)が残れば `Loop`。前段のコンパイラか kokeWM の展開が消した死んだループは見えず、断らない。
- **関数**: header の関数や自分の関数は中に入るので使える。展開の後に呼びが残るもの(再帰など)は `Loop`。
- **discard**: 使える(glslang は `OpDemoteToHelperInvocation` にし、kokeWM は対応する feature を有効にする)。
- 断られた鍵は、同じ鍵の送り直しにすぐ同じ答えが返る(`CompileBudget` は起動をまたいで覚え、`NoTools` と `Driver` は次の起動で試し直す)。`CompileBudget` の記録は状態のディレクトリの `shaders/compile-budget/` に、検べた語の SHA-256 と driver ごとに空のファイル 1 つ(多くて 4,096、古いものから消える)。helper が壁時計の 20 秒を越えただけ(負荷で CPU が回らなかった)でも記録される。`kokectl effects reset`(名なし)か、そこのファイルを消すと、次の起動が作り直す(そのセッションの間は断ったまま)。ただし検べの子そのものの失敗(2 秒の壁時計を逃した、壊れた答え)は `UnrollBudget` と告げるがその接続の間だけ覚え、次の接続(ホストの再起動)の宣言は検べ直す。
- `CompileBudget` と `Driver` はパイプラインを作るときの答えで、シェーダが検べを通った後に `Event.ShaderRejected`(宣言した鍵で)として届く。

## 6. HLSL を自分でコンパイルする

SDK に HLSL の helper はない(glslang の HLSL の前段は `[unroll]` を自分で開き、100,000 回で 1.29 GB、26 秒かかった)。glslang の HLSL の前段で SPIR-V にし、`Shader.FromSpirv` に渡す:

```sh
prlimit --as=536870912 --cpu=30 --core=0 -- \
  glslangValidator -V -D -S frag -e main --target-env vulkan1.3 -o fx.spv fx.hlsl
```

- **`-O` を付けない**(展開は kokeWM の仕事)。`[unroll]` の回数が大きいと前段そのものが重いので、上のように自分で上限を掛ける。
- binding は ABI のとおり(窓は 0、二つ目は 1)。同じ binding の `Texture2D` と `SamplerState` は kokeWM の展開(`--convert-to-sampled-image`)が合わせる。古い `sampler2D` と `tex2D` は `--hlsl-dx9-compatible`。push block は header と同じ offset で宣言する(`[[vk::push_constant]]` の cbuffer。`p` は offset 192)。
- Slang、DXC、spirv-cross は kokeWM の確かめに使っていない(m7-plan 12 の 14)。SPIR-V の約束はどれでも同じ。

## 7. 何がいつ fallback で描くか

シェーダを名指す効果は、**始まるときに 1 度だけ**、そのシェーダを今描けるかを kokeWM が決める(2026-11-16 のユーザーの答え A11)。描けなければ、その変化は効果の `Fallback` を走らせる(`Fallback` がないか、`Fallback` の名指すシェーダも描けなければ即時)。決めは効果の終わりまで変わらない(`Fallback` で始まった効果は、途中でシェーダが描けるようになってもシェーダに切り替えない)。シェーダで始まった効果が走っている途中で描けなくなったとき(フレームの予算越え、隔離、見張りの戻し、ロスト)は、`Fallback` に切り替えず、**同じ効果をシェーダなしで**(その効果の見た目を kokeWM の組み込みの面か網の描きで)描き続ける。ポリシーの側は何もしなくてよい。シェーダを宣言しないポリシー(既定のパッケージを含む)の効果は何も変わらない。

| いつ | どうなる |
|---|---|
| シェーダを検べている(1 つ数 ms から 200 ms ほど) | 始まる効果は `Fallback`。同じ効果の前の宣言が名指したシェーダが Ready でパイプラインがあれば、それで始まる(ホットリロード) |
| 検べを通り、パイプラインを作っている(helper の冷えた作りは重いもので 1 秒ほど、blob があれば worker で数 ms) | 始まる効果は `Fallback`。作り終えた後に始まる効果からシェーダで描く(その前に始まった効果は `Fallback` のまま終わる) |
| 断られた(`ShaderRejected`) | 始まる効果はずっと `Fallback`(`Quarantined` は `kokectl effects reset` まで。8 章)。ただし同じ効果の前の宣言が名指したシェーダが Ready でパイプラインがあれば、それで始まる(ホットリロードで直したシェーダが断られたとき。J-7398) |
| 隔離された(8 章) | 始まる効果は `Fallback`(前の宣言が名指したシェーダが描ければそれで始まる。J-7398)。隔離のときに走っていた効果は、同じ効果をシェーダなしで描き続ける |
| 2 ms の見張りがそのシェーダを戻した(8 章) | セッションの間、始まる効果は `Fallback`(設定の読み直しか `kokectl effects reset` で戻る)。戻したときに走っていた効果は、同じ効果をシェーダなしで描き続ける |
| kokeWM の試用中の印が保てない(状態のディレクトリがない、ほかの kokeWM が持つ) | セッションの間、利用者のシェーダを名指す効果はどれも `Fallback` で始まる(重い効果と同じ) |
| 出力の 1 フレームの共通の予算を越えた(利用者の描き 8 つ、描く物理の面積の和が出力の 3 倍、Σ 面積 ×(重みつきの命令の数 + 16 × sample の数)が 6×10⁹。submit の順に数え、越えた描きは数えない) | 越えた描きはそのフレームだけ、同じ効果をシェーダなしで描く(`Fallback` ではない) |
| 効果の描き方とシェーダの種類が違う(`WindowPlane` のシェーダの効果が窓を曲げた、など) | そのフレームは同じ効果をシェーダなしで描く(kokeWM のログに WARN を 1 回)。描き方はフレームごとに決まるので、始めの決めには入らない |
| 利用者の値が種類の数(面 16、網 4)を越えた | 同じ効果をシェーダなしで描く |
| GPU が利用者のパイプラインの像の読みを境の内に収められない(`VK_EXT_pipeline_robustness` がない) | helper の作りが落ち、断られる(`Driver`)。kokeWM の Arc(anv)にはある |
| YCbCr の窓(動画のプレイヤーなど)の面 | 同じ効果をシェーダなしで描く |
| 窓のオフスクリーンの層(曲げた窓など)の上の描き | シェーダで描く(binding 1 は透明)。層を記録する submission がフレームのものでないとき(アイドルの upload の送りなど)はその回だけシェーダなし。層の描きも出力のフレームの共通の予算に数える |
| デバイスのロストの後 | パイプラインを CPU の blob から組み直すまで、始まる効果は `Fallback`、走っている効果はシェーダなし(helper は要らない) |
| UI の塗りのシェーダ | 9 章(塗りの fallback は透明。予算を越えた塗りは前の中身のまま) |

- **像の外の読み**: 利用者のパイプラインは像の読みを境の内に収める(robustImageAccess2。CX15-1): `texelFetch` の座標が像の外(負、寸法の先)や持たない mip の段なら透明 0 を読む。sampler の読み(`texture`)は今までどおり端で clamp する。配列の添字(push の配列、関数の中の配列、ベクトルと行列の要素)は、kokeWM の検査の R2S が実行時の添字を範囲に収めるので(`--graphics-robust-access`。CP-M7-5)、範囲の外の添字は端の要素を読む。添字の収めの命令も 4,096 の命令に数える(限りの近くのシェーダは `LIMIT` になりうる)。
- **binding 1**: `EffectSecond.Old` は窓の古い中身(グリッドのクロスフェードのような、古い中身を持つ効果のとき。なければ透明)、`Backdrop` は窓の後ろにそれまで描かれたものの写し(曲げた窓では透明)。
- **色**: シェーダは窓の層の値をそのまま読む(色の適応をしない。J-7238)。色を管理する窓では組み込みの描きと見え方が違いうる。
- **再起動**: kokeWM は最後に良かった宣言の写しに、その効果が名指すシェーダの検べた後の語(元の鍵で)も写す(`<state>/declared/shaders.bin`)。次の起動ではポリシーが来る前でも写しの効果がそのシェーダを名指せ、kokeWM が写しのシェーダを `spirv-val` と純粋な検べで読み直して Ready になり、パイプラインができてから始まる効果がシェーダで描く(それまで始まる効果は `Fallback`)。写しにない鍵を名指す効果は `Fallback` で始まる。

## 8. 試用、隔離、見張り、kokectl

利用者のシェーダは、組み込みの重い効果(閉じるときのスナップショット、キューブ、魚眼など)と同じ **試用中の印** で守られる(ADR-027 決定 13、m7-plan 4.7)。

- **試用**: kokeWM は、そのビルドで初めてシェーダを描くフレームを出す前に、状態のディレクトリの `trial/user-<鍵の 16 進>` に印を書く(鍵はポリシーが宣言した語の SHA-256。写しのシェーダも同じ鍵)。そのシェーダを描いたフレームが GPU で終わり画面に出てから 10 秒、デバイスのロストがなければ、試しは通り(`trial/users-proven`)、印は消える。「描いた」は共通の予算(7 章)がそのフレームで描かせた描きだけで、予算が fallback にした描きは試しも見張りも数えない(CP-M7-5。いつも予算で断られるシェーダは試し中のまま通らない)。
- **隔離**: 試しの間にデバイスがロストすると、試し中のシェーダはどれも隔離され、ポリシーに `ShaderRejected`(`Quarantined`)が届く。kokeWM が試しの間に落ちた(SIGKILL など)ときは印が残り、次の起動がポリシーの宣言を受ける前に隔離にする。隔離された鍵の `DeclareShader` は検べずにすぐ `Quarantined` で断られ、それを名指す効果は受け、始まるときに `Fallback` を走らせる(7 章)。隔離は `kokectl effects reset`(名なし)まで続き、設定の読み直しでは戻らない。新しいビルドの kokeWM は試し直す。利用者のシェーダの証しと隔離の記録(`trial/users-proven`、`trial/users-quarantined`)は組み込みの効果の記録(`trial/proven`、`trial/quarantined`)とは別のファイルで、m3(M6)の版は読みも書き換えもしないので、m3 へ戻してから同じ M7 の版へ戻っても残る(2026-11-15、CXR5-1)。
- **2 ms の見張り**: 出力ごとに、利用者のシェーダを描いたフレームの GPU の時間(`PassTimes.user`)を見る。最近 2 秒の 24 フレーム以上で、半分以上が 2 ms の 2 倍を越えると、それらのフレームが描いたシェーダをセッションの間 fallback に戻す(WARN を 1 回。始まる効果は `Fallback`、走っている効果は同じ効果をシェーダなしで。7 章)。設定の読み直しか `kokectl effects reset`(名なし)で戻る。
- **`kokectl effects status`**: 効果の表の後の「user shaders」の節に、kokeWM が知るシェーダを 1 行ずつ出す(シェーダのないセッションでは出ない): 鍵、状態(`checking` 検べている、`ready` 検べを通った(`pipeline pending` パイプラインを作っている / `pipeline built` 描ける)、`rejected (理由)`、`quarantined`、`absent` もう宣言されていないが見張りが戻した)、試用(`untried`、`trying`、`proven`、`quarantined`。試用の印が使えないセッション(状態ディレクトリが書けない、ほかの kokeWM が持っている)ではユーザーのシェーダは描かれず、`off (not drawn)` と出て、頭の行も `no heavy effect or user shader runs` になる)、見張りが戻したら `sent back (user)`。予算の窓の表には出力ごとの `user` の行が出る。
- **`kokectl effects reset`**(名なし): 隔離と見張りの戻しを全部外す。隔離で断られた鍵は kokeWM が宣言の語でもう一度検べ(ポリシーが送り直す必要はない)、起動のときに隔離していた写しのシェーダも読み直し、検べてあった鍵はすぐ描く。次に描くとき、また試用になる。パイプラインの予算の記録(`CompileBudget`、5 章)も消し、次の起動はそのシェーダのパイプラインを作り直す。`kokectl effects reset EFFECT`(組み込みの効果の名)は利用者のシェーダに触れない。
- **落ち続けるとき**: 試しを通った後のシェーダがデバイスを落とすと隔離されない(試し中のシェーダだけが隔離される)。60 秒の内に 3 回ロストすると kokeWM は終わり、次の起動でも写しの同じシェーダが描く。そのときはポリシーからそのシェーダを除き、`<state>/declared/shaders.bin` を消してから kokeWM を起こす(CP-M7-5 の監査 AU-10)。

## 9. UI の塗り(G6)

`UiFill.Shader` の塗りは、kokeWM がノードの物理の寸法の溜め(RGBA16F のテクスチャ)にシェーダで描き、それを宣言した画像の塗りと同じ道で合わせる(ノードの形、角、切り、不透明度と tint は kokeWM。シェーダは矩形の全部を塗ればよい)。

| いつ | どうなる |
|---|---|
| シェーダを検べている、パイプラインを作っている、断られた | 透明(塗りの fallback)。断られれば溜めも捨てる |
| ノードが初めて描かれるフレーム、物理の寸法が変わったフレーム、デバイスの作り直しの後 | 溜めはそのフレームの後に作るので、そのフレームは何も描かないか前の溜めを伸ばして描き、次のフレームから新しい溜め |
| 窓が尺度の違う 2 つの出力にまたがる | 溜めは出力の尺度ごとに 1 つずつで、どちらの出力もその尺度の絵を描く(CP-M7-5) |
| 入力(シェーダ、params、物理と論理の寸法、スケール、状態の語: hover などの段 3 の `UiStateAtom`)が変わった | 溜めを描き直す(そのフレームの submit の初め、溜めを読む描きの前) |
| `animated` | ノードを描くフレームごとに描き直す(時間はノードが見え始めてからの秒で、ノードの出力のフレームがノードを描かなかった後に見えればまた 0 から。そのあいだ出力は次のフレームを描く) |
| `#define KOKE_BACKDROP`(binding 1 を読む) | 溜めない。ノードを描くフレームごとに、フレームの描きの順の中でノードの下の写しを取ってから描き直す(曲げた窓の層とオフスクリーンの層では binding 1 は透明)。描く先のテクスチャは各辺 64 px ごとに切り上げた大きさで、リサイズの間もそれに描き、越えたフレームは入る分を描いて伸ばす(消えない。CP-M7-5) |
| 出力の 1 フレームの共通の予算(7 章)を越えた | 溜めは前の中身のまま(まだ中身のない溜めは透明)で、描き直しは次のフレームに回る(初めての生成とロストの後の作り直しも同じ予算から出し、あふれた分は次のフレーム) |
| 窓が unmap か消えた、ノードがしばらく(ノードを最後に描いた出力の 240 フレーム。ほかの出力のフレームは数えないので、止まった出力の上のノードは溜めを保つ)描かれない | 溜めを捨てる |
| 試用中にデバイスがロストした(隔離)、試用の印が書けない | 透明。効果のシェーダと同じ試用の印(元の鍵)で、`kokectl effects reset` まで |
| 2 ms の見張りがそのシェーダを戻した(8 章。塗りの描きも `PassTimes.user` に入り、見張りに数える) | 透明(溜めを捨てる)。設定の読み直しか `kokectl effects reset` で戻る |
| カーソルの木の塗り | 透明(カーソルは尺度ごとに CPU で描く) |

- **予算の順**: 1 フレームの中では、溜めの描き直し、binding 1 を読む塗り、効果の利用者の描きの順に数える。
- **同じ窓を倍率の違う 2 つの出力が描く**: 溜めは(窓、ノード、尺度)ごとに 1 つで、尺度の違いだけでは描き直さない(CP-M7-5、J-7430。CP-M7-R の CXR3-4 で古い注を直した)。
- **宣言の断り**: この接続で届いていない鍵の塗りを持つ `UiDeclare` とスロットの `UiPatch` は `UNKNOWN_SHADER`(鍵を名指す)、窓の効果の種類の鍵なら `INVALID` で断られ、スロットは前のまま。窓ごとの `UiPatch` は断らず、知らない鍵の塗りは透明。
- **再起動**: 最後に良かった宣言の写しは、UI の塗りが名指すシェーダも元の鍵で写す(`<state>/declared/shaders.bin`)が、**シェーダの塗りを持つ飾り(UI の段)はどの写しにも入らない**: M6 の UI の写し `ui/last-good.bin` はその前の段を保ち(J-7536)、段 4 の写しのファイルにはまだ UI の部分がない(J-7416。ユーザーの問い B3)。再起動の後は、ホストが宣言するまで前の飾り(前の段 3 の木か非常用の枠)が出る。既定のパッケージは塗りを使わない(CP-M7-R の AU-C-3)。
