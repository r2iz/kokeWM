# C# でデコレーションと効果を定義する: 今の状態と提案(記録)

- ステータス: 提案(2026-10-16)。出どころ A。**4.3 の 4 つの問いは、どれも推奨の (a) を仮に採った**(judgment-log 46 章、J-2695–J-2698)。ユーザーの確かめを待つ。ユーザーの答えが違えば、そちらを採り、この文書と m6-plan の頭の追記と judgment-log 46 章を日付つきの注で改める。コードはまだ何も変えていない。注(2026-10-23): ユーザーが決めた。(1) と (3) は (a) のまま、(2) と (4) は推奨と違った(下の 2026-10-23 の追記)。
- 元: 2026-10-16 のユーザーの求め(M5b の作業の途中)。求めの原文はリポジトリにない。中身は 0 章の表の問いのとおり: (1) 窓のデコレーションを C# で自由に定義できるか、(2) 開く、閉じる、最小化、リサイズのアニメーションを C# で定義できるか、(3) 効果そのものを C# から(GLSL のシェーダをリンクして)定義できるか、(4) osu!framework のような木の形で UI を定義できるか。そして、今できないものをどうすればできるかの提案。ユーザーに送った答えは git の外の `target/design/csharp-ui-effects/answer.md` で、この文書はその中身を保ったまま写したもの(0 章から 4 章。見出しの番号と表はそのまま)。
- 調べた木: ブランチ `m3` の 30feb93(CP-M5b-1)。コードと文書は読んだだけで、ビルドと試験はしていない。見積りはどれも推論。この文書を書いた 56163de(M5b の波 2)までに、本文が引くファイル(`core/decor/`、`core/elements/decoration.rs`、`core/app/decoration.rs`、`core/app/interactive.rs`、`core/fx/`、`KP/transition.rs`、`policy.proto`、`policy/`、`koke-gpu/src/spirv_iface.rs`、`koke-render/src/plan.rs`、m3、m4、m6 の計画、設計書、ADR-018、021、023)は変わっていないので、行の番号はどちらでも同じ。ただし m6-plan はこの記録で頭に追記を 1 行足したので、本文の `m6-plan.md` の行の番号(`:49`、`:145`、`:936`、186–199 行、618 行)は、この記録の後の木では 1 つ後ろになる。
- 置き場の決め(4.3 の 1 の (a)): 層 A(osu!framework 風の SDK と、計画の UI の木のノードの「描くだけの transform」の track)は M6 の契約の段 3 に入れ、M6 の始めに計画へ足して K5 の凍結の前に作る(m6-plan の頭の追記 2026-10-16)。層 B(効果の定義)と層 C(利用者のシェーダ)は新しい M7(契約の段 4)にし、M6 の後に計画する。ADR-022 決定 8 の「利用者の GLSL は契約に入れない」は、M6 の始めに書く ADR(4.2 の 0)で改める。それまでその一文は今のまま効く。
- 見つけた文書のずれ(1.1 の最後): m4-plan 7.1 の s8-decor の「SSD の角丸」と、m6-plan 1.1 の古いテーマの行を、日付つきの注で直した(J-2701、J-2702)。
- M6 の波 0 の記録(2026-10-22。作業者 W0B。ブランチ `m3`、5c089bc の上の作業木 `target/wt-m6-wave0-W0B`。文書だけ。コミットは統合): 4.2 の 0 の ADR を書き、1–3 を M6 の計画に入れた。(1) 新しい ADR は **ADR-032**(C# で定義する効果とシェーダ。`docs/adr/0032-csharp-effects-and-shaders.md`。草案、仮でユーザーの確かめ待ち)。ADR-022 決定 8 の 2 文を段 4 から改める案で、承認まで決定 8 は今のまま効く(ADR-022 の決定 8 の下に注)。層 A の中身は **ADR-031**(UI の木と文字。草案)の決定 14–17。(2) m6-plan に層 A を足した(頭の 2026-10-22 の追記、3 の 28 と 34 の注、3 の 57、4.3 の `UiMotion` と `SetMotion` と上限、4.3a、4.11、4.12、5 章の A3、K1、K4、U5、9 章の +2.5–3.75 週、12 の 29 でこの文書の 4.3 の確かめを聞く)。形は 3.3 のままで、細部を決めた: 値の動きは segment の列(待ち、長さ、行き先の値、曲線)と繰り返し 1–16、色は掛け(osu!framework の `Colour`)、基点は箱の真ん中、終わった値は保つ、同じきっかけで同じ性質を動かす 2 つの track は断る、C# から track を始める命令は段 3 に入れない(judgment-log 59 章)。(3) 5c089bc との照らし: 本文が引いたコードの行は `koke-render/src/plan.rs` のほかは変わっていない。`plan.rs` は M5b の色の decode で行がずれ(`:428` の `PlanePush` は `:486`、`:672` の埋め込みは `:768-795` の `committed`)、push の割り当てが変わった(3.5 の注)。UI のノードの位置のずれ、拡大、回転は今の `DrawOp::Sdf.map` と `PlanePlace.transform` の写像で描けるので、層 A に新しいシェーダは要らない。
- 追記(2026-10-23、ユーザーとの相談。作業者 M7S。ブランチ `m3` の 8958cc9 に M6 の波 0 の 3 つの patch を当てた作業木 `target/wt-m6-decisions-M7S`。文書だけ。コミットは統合): 4.3 の 4 つの問いはユーザーが決めた(judgment-log 62 章の J-3448–J-3451。控えは git の外の `target/m6/decisions-2026-10-23.md`)。(1) **置き場**は (a) のまま。層 A は M6 の段 3 で、Aero の primitive(背景のぼかし、グラデーション、画面か窓に付く画像、glow、合成の仕方)も M6 に入る。M7 は M6 の後で、順は効果 → 物理 → 概観のモード → シェーダ。(2) **シェーダの渡し方は推奨と違った**: GLSL の源でなく **SPIR-V** を、どの言語からでも受ける(GLSL、HLSL、Slang、WGSL、C# から生成したもの)。SDK は GLSL → glslc の helper を持つ。kokeWM はホストの SPIR-V を信じず、spirv-val、決まった interface、ループなし、命令と sample の上限で検査する。(3) **シェーダの縛り**は (a) のまま。(4) **組み込みの持ち方も推奨と違った**: 組み込みの効果と既定のデコレーションは全部、既定のパッケージの C# で定義する。ホストがいない間(起動、落ちと起動し直し、ホットリロードのコンパイルの誤り)は、kokeWM が state のディレクトリに写した最後に良かった宣言(木、効果、SPIR-V)を使い、まだ何も写していないときだけ Rust の最小の非常の枠と即時の遷移で動く。ほかに、3.4 と 3.8 の 6 の「wobbly と概観のモードは Rust に残す」も改まった: M7 で C# から定義できる(物理は `WindowSimulation`。制限した C# の `Step` を Roslyn がループのない中間形に訳し、kokeWM が CPU で 240 Hz の固定の step で回す。概観は `OverviewMode`。3D は平面の透視だけ)。効果は 3.4 の keyframe の track でなく、M6 の UI の木と同じばね(速度を保つ retarget)と Interaction の模型で動く。ホットリロードは要る。曲げた窓のデコレーションは M6 の UI の木のデコレーションと一緒に直す。M6 の側では、C# で宣言する UI はデコレーションだけになり(3.3 の overlay の場所 U7 は外した)、状態ごとの見た目は SDK の先の評価と組み直しで、遷移は色と不透明度だけでなくばねの暗黙のアニメーションと FLIP と対話の値になった(ADR-031 決定 1、7、30–37。judgment-log 61 章)。本文(0–4 章)は 2026-10-16 の答えの写しのまま残す。今の形は **ADR-031**(UI の木と文字。M6)、**ADR-032**(効果、物理、概観のモード、シェーダ。2026-10-23 に書き直した)、`docs/design/m6-plan.md`(M6)、`docs/design/m7-plan.md`(M7。第 0 版の骨)を見る。
- 略: 本文のファイルの場所は、断りがなければ `crates/kokewm-core/src/` からの道(`decor/layout.rs` は `crates/kokewm-core/src/decor/layout.rs`)。`3 の 25` などは m6-plan 3 章の項。

## 0. 先に答え

| 問い | 答え |
|---|---|
| デコレーションを C# で自由に定義できるか | **できません**。C# が決められるのは、窓ごとに「クライアントが描く(CSD)か kokeWM が描く(SSD)か」だけです。見た目は Rust の定数です |
| 開く・閉じる・最小化のアニメーションを C# で定義できるか | **選ぶだけです**。組み込みの 7 つの効果から選び、長さ、曲線、少しのパラメータを決められます。効果の形そのものは Rust のコードです |
| リサイズのアニメーション | 枠を掴んでのリサイズには**アニメーションがありません**。ポリシーの配置、大きさの状態、スナップは crossfade だけです |
| 効果そのものを C# で(GLSL をリンクして) | 今はなく、**どの計画にもありません**。契約は「利用者のシェーダは契約に入れない」と決めています |
| osu!framework のような木構造の UI 定義 | M6 に**宣言の UI の木**の計画があります(SwiftUI 形の builder)。ただしシェーダはなく、遷移は色と不透明度だけです |

3 章の提案(当時の答え)の結論は「**できます**」です。ただし形は「C# が宣言し、Rust が毎フレーム評価して描き、シェーダは kokeWM がコンパイルして検査する」に限ります。C# が毎フレーム描く形(osu!framework の `Update()` や `DrawNode`)は、この設計では採れません。

## 1. 今の状態

### 1.1 デコレーション

| 項目 | 今 | 場所 |
|---|---|---|
| 描くもの | 4 辺の枠(3 px)、題の帯(25 px)、右端のボタン 3 つ(右から閉じる、最大化、最小化。順は固定)、影(SSD で浮動の窓だけ) | `crates/kokewm-core/src/decor/layout.rs:68-95`、`decor/mod.rs:52-54`、`elements/decoration.rs` |
| 角丸 | 枠と帯にはありません(`Radii::SQUARE`。`elements/decoration.rs:86,137,143`)。ボタンだけが円です(`:74`)。注(2026-10-16、記録のとき): 枠と帯は `DecorationPart::Solid` の整数の物理 px の矩形(`:109-121`)で、`:86` の `Radii::SQUARE` は最大化の印の □、`:137,143` は影の形と切り抜き | — |
| 題の文字、hover と押したときの見た目 | ありません(M6 で入る) | `decor/mod.rs:2-4` |
| 値 | `Theme::DEFAULT`(Wayfire の値)の定数だけ。差し替える口はありません | `decor/layout.rs:74`、`app/decoration.rs:69` |
| config.toml | `[decoration] preferred = "client" \| "server"` だけ | `data/skel/config.toml` |
| C# | `WindowRule.Decoration(DecorationMode)` だけ(既定は Client) | `policy/Koke.Policy.Sdk/WindowRule.cs:45,107`、`policy.proto:415-428` |
| 当たりと動作 | Rust です。`DecorationLayout::part_at` が辺、題の帯、ボタンを返し、移動、リサイズ、閉じる、最大化、最小化を Rust が行います。ポリシーには後から知らせるだけです | `decor/layout.rs:315`、`app/decoration.rs:428-440` |
| 契約 | `Event` と `Command` の 100–199 番を UI の木のために空けてあるだけです | `proto/kokewm/policy/v1/policy.proto:25` |
| 効果の間 | デコレーションは窓の α と写しで、窓と一緒に描かれます。デコレーション自身のアニメーションはありません | `elements/decoration.rs:13-14` |

文書のずれが 2 つあります。`m4-plan.md:623` の s8-decor は「SSD の角丸」を期待しています。`m6-plan.md:49` は古いテーマ(枠 4、題 24、不透明)と「E7 で SDF の角丸」を書いています。コードには枠の角丸がありません。(2026-10-16 に両方へ日付つきの注を足した。J-2701、J-2702。Wayfire の decoration も角を丸めないので、s8-decor が見るのは四角の角)

### 1.2 アニメーション

C# が選べるのは契約の段 2 の `AnimationSpec` です(`policy.proto:530-614`。SDK は `Animation.cs` の `Transition` と `Curve`)。

| 変化 | C# が選べる効果 | C# の入口 | Rust に固定のもの |
|---|---|---|---|
| 開く | Fade、Zoom | `ManageReply.open`(`PolicyBuilder.OpenWith`) | 形(`fx/look.rs`。zoom の始めの大きさ 1/3 など) |
| 閉じる | Fade、Zoom、Zap | 前もって宣言する規則だけ(`SetAnimationRules` の CLOSE)。surface が消えてからホストに聞けないため(ADR-022 決定 9) | 閉じる窓のスナップショット(`fx/ghost.rs`) |
| 最小化 | Fade、Zoom、Squeezimize | `SetMinimized.transition`、規則の MINIMIZE | squeezimize の網(`fx/look.rs`) |
| リサイズ(配置、大きさの状態、スナップ) | Crossfade だけ | `Place`、`SetState`、`SnapZone.transition`、規則の STATE | 古い中身と新しい中身の混ぜ方(`fx/crossfade.rs`) |
| 群の切り替え | Slide だけ | `ActivateGroup.transition` | 滑り方(`fx/slide.rs`) |
| 枠を掴んでの移動とリサイズ | なし | — | 移動は wobbly(config.toml の `[effects.wobbly]`)、リサイズは configure を送るだけ(`app/interactive.rs:11-13`) |
| expo、cube、switcher など | なし | — | Rust の組み込みのモード(ADR-027 決定 9) |

- 決められる値: 長さ(5000 ms で切る)、曲線(cubic-bezier、2–64 点の表、spring。spring は表に引いて使う)、効果ごとのパラメータ(zoom の `from_scale`、slide の `gap_px`、squeezimize の `target`)。表は `crates/koke-policy/src/transition.rs:6-26,94-104` にあります。
- 優先は「命令の遷移 → 規則 → config.toml の `[animations]`」です(ADR-027 決定 10)。
- C# は時刻を見ず、毎フレームの処理にも関わりません。始めの時刻は Rust が付け、sim clock の目標の提示時刻で値を引きます(ADR-022 決定 8、`fx.rs:9-17`)。
- シェーダは `crates/koke-render/shaders/` を前もって SPIR-V にして埋め込んだものだけです(`plan.rs:672`)。`Effect` の列挙は閉じていて、段 2 として凍結済みです。
- 小さなずれ: config.toml は群の切り替えに `fade` を受けます(`config/animations.rs:79`)が、契約は断ります(`transition.rs:100`)。

### 1.3 リサイズのアニメーション

- **枠を掴む**: アニメーションはありません。窓はポインタに付いていき、走っている crossfade も止めます(`app/interactive.rs:223-225`)。
- **ポリシーの命令とスナップ**: crossfade だけです。トランザクションが放したときに始まります(ADR-027 決定 6)。指定がなければ即時です。
- **大きさを補間するだけの効果**(幾何の tween)はありません。

## 2. 計画にあるもの、ないもの

### 2.1 M6: 宣言の UI の木(契約の段 3。段 A なので削らない)

出典は `docs/design/m6-plan.md` の 3 の 25–35(186–199 行)、4.2–4.5、K4(618 行)と、ADR-022 決定 12 です。

- **crate**: `koke-ui`(木、差分、taffy のレイアウト、当たり、`UiScene`)と `koke-text`(cosmic-text、CPU のラスタ、worker)が新しく入ります。`app::ui` が窓ごとの実体、`:hover`/`pressed`/`inactive`、遷移、Custom の事象を持ちます。
- **契約**: `ui_declare = 100`、`ui_patch = 101`、`Event.ui = 100`、`DeclareImage`。差分は Replace、Insert、Remove、SetStyle、SetText、SetInsets で、全部当たるか何も当たらないかです。
- **ノードの中身**: 箱、文字(固定の文字列、窓の題、app_id。題は Rust が差し込む)、画像、組み込みの icon、`ClientArea`(1 つだけ)。
- **役割**: Close、Maximize、Minimize、Move、ResizeEdge、Title は Rust が行い、Custom の押しだけが C# へ戻ります。
- **スタイル**: 型つきのフィールド(flex、背景、枠、角丸、影、不透明度、フォント)。CSS の文字列は解きません。
- **C# の SDK**: SwiftUI 形の builder `Decoration(match, insets).Row(...).Title().Button(Role.Close, Icon.Close)`。前の木との差分で `UiPatch` を作ります。見本は `policy/samples/ui-decoration` です。
- **既定**: Rust の定数の組み込みの木(Wayfire の値に題の文字が加わる)。DefaultPolicy は木を宣言しません(J-403)。

M6 でも足りない所があります。

- 遷移は色と不透明度だけで、レイアウトの性質は動きません(3 の 28)。insets は宣言ごとに固定です(3 の 30)。
- 動かす、拡大する、回す(osu の `MoveTo`、`ScaleTo`、`RotateTo`)はありません。
- シェーダのノード、グラデーション、ぼかしはありません(ぼかしは Wayfire で使っていないので削る順の先頭。`m3-plan.md:930`)。
- 書き方: 設計書は「メソッドチェーンを主に、record の初期化子(osu!framework 風)でも書ける。取り込むのはコンポーネントのクラス、Bindable 風の状態、transform の書き味だけ」と書いています(`architecture-proposal.md:1239-1241`)。一方 M6 の計画は SwiftUI 形の builder しか名指していません。

### 2.2 利用者の GLSL(マイルストーンなし)

- 2026-10-08 のユーザーの決定 4: デバイスロストからの復帰、試用中の隔離、遅さの見張りがそろった後(M4 の後)に入れる(`m3-plan.md:73`)。
- 前提の一覧は `m3-plan.md:965-967` にあります。そろったものはデバイスロストの作り直し(ADR-021)、試用中の印(`app::trial`)、遅さの見張り(`app::effects::budget`)です。まだのものは、実行時の glslc と spirv-val、ADR-014 の「検査済みの語」の safe な入口、版のある ABI、パイプラインを先に作る helper です。
- 時期は S8 で決めます。採った推奨は「M6 の後」(J-165)で、M6 は触りません(`m6-plan.md:936`)。
- 契約には入れません(ADR-022 決定 8、`policy.proto:530`)。ファイルとして入れる想定で、C# からリンクする案はありません。

### 2.3 どこにもないもの

- C# で新しい効果を定義すること(`Effect` は閉じた列挙)。
- C# からシェーダを渡すこと、UI のノードをシェーダで描くこと。
- デコレーションのノードの位置、拡大、回転の遷移。
- 枠を掴んでのリサイズのアニメーション、幾何の補間の効果。

M6 のおまけの「C# のデコレーションカーソル」(`DeclareCursor`)は、マウスカーソルの見た目の話で、窓の枠ではありません(削る順の先頭)。

## 3. 提案

### 3.1 前提: 何を C# に、何を Rust に置くか

| C# が持つ | Rust が持つ |
|---|---|
| UI の木の宣言と差分、効果の定義(keyframe の track、曲線、どの変化に使うか)、シェーダの源、パラメータの型と範囲、Custom のクリックの処理 | 毎フレームの評価(sim clock)、レイアウト、当たり、役割の実行、文字の組とラスタ、シェーダのコンパイルと検査とパイプライン、GPU の予算と隔離、デバイスロスト、既定(組み込み)の木と効果 |

理由は 3 つです。

- **遅れ**: 往復の p99 は 27–36 µs ですが、全 CPU の負荷の下で 1.9 ms、Roslyn のコンパイル中は最大 17 ms です(ADR-018:15、ADR-023:16)。144 Hz の 1 フレームは 6.94 ms なので、毎フレームの IPC はフレームを落とします。
- **ホストがいないとき**: GiveUp、ホストの起動し直し、FloatingPolicy の間も同じ見た目で動く必要があります(ADR-027 決定 10)。閉じる窓はホストに聞けません(ADR-022 決定 9)。
- **決まった結果**: sample は目標の提示時刻の純粋な関数です(`fx.rs:9-17`)。

このため osu!framework から取るのは**書き方**(コンポーネントのクラス、子の初期化子、Bindable、transform の連鎖)で、**実行の形**(`Update()`、`OnHover` の override、`DrawNode`)は取りません。osu!framework 自身も「更新のスレッドが木を作り、描画のスレッドがその写しを描く」形なので、「C# が木を作り、kokeWM が写しを描く」は同じ考え方の延長です(osu!framework の中身は一般の知識からで、ソースは照らしていません)。

### 3.2 全体の形(3 つの層)

| 層 | 中身 | 契約 | シェーダ |
|---|---|---|---|
| A. UI の木 | M6 の木 + osu 風の SDK + ノードの「描くだけの transform」の track | 段 3(M6 の凍結の前に足す) | なし |
| B. 効果の定義 | 窓の `VisualState` の track で書く効果(開く、閉じる、最小化、リサイズ、群の切り替え)。組み込みの効果もこの形のデータにする | 段 4 | なし |
| C. 利用者のシェーダ | `DeclareShader`(GLSL の源)。B の効果と A のノードが使う | 段 4 | GLSL → SPIR-V |

A と B だけで、シェーダのいらない効果(fade、zoom、zap、slide、多くの自作の動き)は全部書けます。C は「燃える」「溶ける」「歪む」「光る」のような画素ごとの見た目のためです。

### 3.3 層 A: UI の木

**木の置き場**

- C# の SDK は osu 風のクラスの木(`Container`、`FillFlow`、`Box`、`WindowTitle`、`Sprite`、`IconButton`、`ClientArea`)を持ちます。Bindable が変わるとその部分だけ作り直し、前の木と比べて `UiPatch` にします(K4 の差分をそのまま使う)。
- Rust は今の計画どおりです。`koke-ui` が場所(slot)ごとの保持の木を、`app::ui` が窓ごとの実体(レイアウト、当たり、状態、track の再生)を持ちます(3 の 25–27)。
- 同じ木で overlay の場所(U7)にも描けます。

**状態の分け方**

- Rust が持つ状態(フォーカス、hover、押下、最大化、題、app_id)は C# の Bindable にせず、宣言の上書き(`Inactive`、`Hover`、`Pressed`、題のノード)にします。フォーカスが変わるたびに往復しないためです。
- C# が持つ状態(利用者のテーマの切り替えなど)だけが、Bindable から差分になります。

**transform の track(M6 への足し算)**

- osu の `FadeTo`、`MoveTo`、`ScaleTo`、`RotateTo`、`FadeColour`、`Delay`、`Then`、`Loop(n)` を、SDK が宣言の track に変えます。track は「性質、keyframe(ms と値)、曲線」の列です。`Easing` は今の `Curve`(bezier か表)に写します。
- きっかけは状態です: 現れる、hover に入る・出る、押す、フォーカスを得る・失う、Custom の事象の後。
- 動かすのは**描くだけの性質**(位置のずれ、拡大、回転、不透明度、色)です。レイアウトは動かしません(insets が変わると configure が要るため。3 の 28)。当たりはレイアウトの位置のままです(ADR-027 決定 5 と同じ規則)。
- 再生は `app::ui` が koke-anim の `Anim<T>` で sim clock の上で行い、`needs_frame` で駆動します。途中で状態が変われば、今の値と速度から retarget します。
- 終わらない `Loop` は v1 では断ります(`needs_frame` が止まらず、電力と VRR に効くため)。

**C# の書き方の例**(案):

```csharp
public sealed class MyFrame : DecorationComponent
{
    public MyFrame() : base(WindowMatch.All, new Insets(top: 30, right: 4, bottom: 4, left: 4)) { }

    protected override Drawable Build() => new Container
    {
        CornerRadius = 10,
        Background = Colour.FromHex("#1e1e2ecc"),
        Inactive = s => s.Background = Colour.FromHex("#313244dd"),
        Children =
        [
            new FillFlow
            {
                Direction = FlowDirection.Row, Height = 30, Padding = new(0, 8), Gap = 6,
                Children =
                [
                    new WindowTitle { Grow = 1, Font = new("sans-serif", 13), Role = UiRole.Move },
                    new IconButton(UiRole.Minimize, UiIcon.Minimize),
                    new IconButton(UiRole.Maximize, UiIcon.Maximize),
                    new IconButton(UiRole.Close, UiIcon.Close)
                    {
                        OnHover = t => t.ScaleTo(1.15, 120, Easing.OutQuint).FadeColour(Colour.Red, 120),
                    },
                ],
            },
            new ClientArea(),
            new ResizeEdges(band: 6),
        ],
    };
}
```

`OnHover` は C# のコールバックではありません。SDK が「hover に入ったらこの track」という宣言に変え、Rust が再生するので往復はありません。本物のコールバックは Custom のノードの `OnClick` だけです(`Event.ui`)。

**文字と画像**は M6 のままです。題は Rust が差し込み、`koke-text` の worker で組んでラスタにします。画像は `DeclareImage` の、内容のハッシュで引く置き場です。

### 3.4 層 B: 効果の定義

**形**(案): `DeclareEffect { id, kinds, duration, curve, tracks, mesh, inputs, shader?, params, reach, fallback }`

- `kinds`: どの変化に使えるか(開く、閉じる、最小化、リサイズ、群の切り替え)。今の固定の表(`transition.rs:94-104`)を、宣言ごとの値にします。
- `tracks`: 窓の `VisualState` の keyframe です。今の項目(描く矩形、α、網、squeeze、crossfade の割合、回転。`fx/look.rs:18-40`)がそのまま track の対象になります。値は「今の値から」「行き先へ」「相対で」と書けます。
- `mesh`: 網で歪める効果のために、組み込みの網(squeeze とその行き先)を選びます。網の頂点を C# で自由に書くのは v1 では採りません。
- `inputs`: スナップショット(閉じる)、古い中身(リサイズ)、窓の層(窓とデコレーションを 1 枚にしたもの)。シェーダで歪めるときは、デコレーションも同じ層に入れて一緒に歪めます。
- `fallback`: 予算を越えた、隔離された、シェーダの準備がまだ、のときに使う組み込みの効果です。

**組み込みの効果をデータにする**

- Fade、Zoom、Zap、Slide、Squeezimize、Crossfade を、Rust の中で同じ形のデータ(`fx::builtin`)に書き直します。ホストがいなくてもこの表で動くので、ADR-027 決定 10 を守れます。
- 同じ定義を SDK に `Effects.Zoom` などとして置き、見本 `policy/samples/effects` にします。C# の定義と Rust の表がバイトで同じことを試験で確かめます。利用者はこれを写して変えます。
- 書き直しの前後で、今の L3 のゴールデンと見た目が変わらないことを関門にします。
- wobbly(ドラッグの物理)と概観のモードは Rust に残します。時間の track ではなく、ポインタに付いて動く状態機械だからです。C# は今までどおり値を変えるだけです。

**契約**: 段 2 の `AnimationSpec` と `Effect` は変えません。段 4 で `AnimationSpec` に `user_effect`(宣言した効果の id)を足し、「段 4 の kokeWM はこれを使い、段 3 以下は今の `effect` を使う」とします。今の `effect` がそのまま、古い kokeWM での代わりになります。閉じる効果は今までどおり規則の表で前もって選びます。

**リサイズ**: リサイズの効果は「古い中身(aux)、新しい中身(src)、古い矩形から新しい矩形への track」で書けます。crossfade のほかの形(拡大しながら切り替わる、など)が作れます。枠を掴んでのリサイズは窓がポインタに付く必要があるので、効果にはしません。掴んでいる枠を光らせる、のようなデコレーションの状態の track は層 A でできます。

### 3.5 層 C: 利用者のシェーダ

**言語とコンパイル**

- 言語は **GLSL**(Vulkan 1.3 の GLSL)です。組み込みのシェーダと同じ道具(`scripts/compile-shaders.sh` の `glslc --target-env=vulkan1.3 -O` と `spirv-val`)が使えます。
- 道具はオフラインでそろっています: `/usr/bin/glslc`、`spirv-val`、`spirv-opt`、`glslangValidator`。新しい crate は要りません。naga は cargo の溜めにありますが Cargo.lock になく、足すなら依存の承認が要ります。shaderc-sys は C++ のビルドが要ります。
- C# の側では、raw string(`"""..."""`)に書くか、`.cs` の横の `.glsl` を `Shader.FromFile("burn.glsl")` で読みます。SDK が源と ABI の版を `DeclareShader { key = 源のハッシュ, abi, kind, source }` で送ります(`DeclareImage` と同じ、内容のハッシュの置き場)。
- **コンパイルと検査は kokeWM の側**(子プロセス)で行います。ホストが作った SPIR-V は信じません。ADR-014 決定 3 の「spirv-val が受けた語」という約束を、kokeWM 自身が確かめるためです。ホストも同じ glslc を回してエディタに早く誤りを出すのはよいですが、それは便利のためだけです。
- C# の式を GLSL に訳す形(ComputeSharp のような Roslyn の生成器)は大きな仕事なので、後の候補にします。

**決まった ABI(v1。推論)**

書くのは fragment の 1 関数だけです。vertex は組み込み(`plane.vert` か `mesh.vert`)で、prelude と epilogue は kokeWM が付けます。

```glsl
// kokeWM が付ける prelude(案)
struct KokeIn {
    vec2 uv;        // binding 0 の座標
    vec2 local;     // 窓の枠の中の論理 px
    vec2 size;      // 窓の論理の大きさ
    float scale;    // 出力のスケール
    float progress; // 曲線を通した 0..1
    float time;     // 効果の始めからの秒(相対。値を小さく保つ)
    vec4 p[5];      // 利用者のパラメータ(C# が型と範囲を宣言)
};
// sampler2D koke_src(binding 0)、koke_aux(binding 1。任意)
vec4 koke_effect(KokeIn i);   // 利用者が書く。premultiplied のブレンド空間の値を返す
```

- **入力**: binding 0 は窓の層かスナップショット、binding 1 は 2 つ目(古い中身、背景の写し)です。今の共有のレイアウトは set 0 の binding 0 と 1 の sampler だけで、push は 256 B です(`crates/koke-gpu/src/spirv_iface.rs:4-5,34`)。
- **パラメータ**: `Plane` の push が 152 B(`koke-render/src/plan.rs:428`)なので、残りは 104 B です。進み、時刻、大きさ、スケールを引くと、利用者の値は vec4 が 5 つほどです(推論)。もっと多くの入力には ADR-014 のレイアウトの変更が要ります。注(2026-10-22、5c089bc との照らし): `PlanePush` は `plan.rs:486` で 152 B のまま。ただし M5b の色の decode で、decode する面の push は `PlaneColor`(256 B)と `MeshAdapt`(256 B)まで埋まったので、104 B が残るのは入力がブレンド空間の層かスナップショット(decode の要らない入力)のときだけ。網(`mesh.vert` の 240 B)の上の利用者の効果には 16 B しか残らない(ADR-032 決定 6。M7 のスパイクで決める)。
- **出力**: 1 つの premultiplied の vec4 を、FP16 のシーンへ「over」で重ねます。値を [0, 1] と仮定せず、HDR でも同じ意味です(decode の後のブレンド空間の値。ADR-029 決定 26)。
- **はみ出し**(光る縁など)は `reach`(論理 px)で宣言し、描く四角と damage を CPU が広げます。

**検査と重さの上限**

1. 源の大きさの上限と、知っている ABI の版かを見ます。
2. prelude と epilogue で包み、子プロセスで glslc(時間とメモリの上限つき)、`spirv-opt` でループを開き、`spirv-val` を回します。
3. `spirv_iface::check_pair` で、組み込みの vertex と合うか、binding と push の形が ABI どおりかを見ます。
4. **ループを残しません**。開いた後に後ろへの枝(`OpLoopMerge`)が残れば断ります。命令の数(例 4096)と sample の数(例 16)にも上限を置きます。GLSL には再帰がないので、これで 1 画素の重さが定数で縛られ、描く面積も縛られるので、7.5 秒の hang は作りの上で起きません(推論。spirv-opt がよくある定数のループを開けるかはスパイクで確かめます)。
5. 1 フレームに同時に走る利用者の効果の数にも上限(例 8)を置き、越えたら fallback にします。

**GPU の守り(今の仕組みを使う)**

- **試用中の印**: (シェーダのハッシュ, ビルド)ごとに付けます。印のあるうちにデバイスロストか落ちがあれば、次からそのシェーダを隔離して fallback にします(ADR-027 決定 13)。
- **予算の見張り**: 今はシーンのパスの中の描画を計っていません(ADR-027 決定 12。見張るのは Snapshot、Layer、MipGen、Post)。利用者の効果は自分のオフスクリーンのパス(新しい種類 `User`)で描いて計り、越え続ければ fallback に戻します。状態と戻しは `kokectl effects` で見ます。
- **パイプライン**: 先に短命の helper のプロセスで作り(ドライバのコンパイラが落ちても kokeWM は落ちない。Mesa の溜めも温まる)、それから kokeWM が作ります。組み込みでも冷えた作りに 232 ms ほどかかった(`m4-plan.md:13`、J-961)ので、主のループでは作りません。宣言のときに作り始め、準備ができるまでは fallback にします。
- **デバイスロスト**: 利用者のパイプラインはレンダラの世代が持ちます。SPIR-V の語は CPU に残し、作り直しのたびに作り直します(ADR-027 決定 14)。古い世代には残しません。
- **ホットリロード**: 新しいハッシュは新しいパイプラインになります。走っている効果は終わるまで古いものを使います。コンパイルの誤りは `ShaderRejected { key, log }` の事象で C# に返し、ホストのログに出します。

**UI のノードのシェーダ**(層 A から使う): `UiContent.shader { key, params, animated }`。ABI は別の版です(窓の画像はなく、ノードの大きさ、状態、時刻、任意で背景の写し)。`animated = false` なら(窓, スケール)ごとに 1 回だけ描いてテクスチャに溜め、毎フレームの重さを 0 にします。`animated = true` は、そのノードが見える間 `needs_frame` が続くと文書に書きます。

### 3.6 性能と遅れの目安

| 所 | 目安 | 根拠 |
|---|---|---|
| 宣言の往復 | 宣言のときだけ。p99 27–36 µs | ADR-018:15 |
| Custom のクリック | 1 回の往復 | 同上 |
| track の評価 | 窓とノードごとに数個の値。毎フレームの CPU は小さい | 推論 |
| 文字 | worker で組む。1 つの題の組とラスタは 1.5 で 2 ms が止める点 | `m6-plan.md` 2.3 |
| シェーダのコンパイル | 宣言のときに非同期。最初の 1 回は fallback になりうる | 推論 |
| GPU | 利用者の効果は命令、sample、面積で縛る。オフスクリーンの層は 4K で 1 枚 66 MB(FP16) | `m4-plan.md` 12 の 20 |
| 直接スキャンアウト | 効果の間だけ合成し、終われば素の surface に戻る。いつも掛かる窓のシェーダは v1 では採らない | ADR-027 決定 2 |

### 3.7 安全

- C# のポリシーは今も利用者の権限で好きなコードを動かしています。シェーダは新しい権限を増やしません。読めるのは渡されたテクスチャだけで、書けるのは画面だけです(バッファも storage もない)。
- 本当の危険は**可用性**です。暴走したシェーダは A770 で画面全体を 7.5 秒以上止めます(Gen12 はシェーダのスレッドの途中で preempt できない。`target/m3-0/z2-rebuild/r0-i915.md:234`、ADR-021:19,89)。kokeWM の文脈がリセットされるとロストになるとみられ(推論)、既定の `RealLoss::Exit`(`app/recovery.rs:66-74`)ではセッションが終わります(2026-12-10 の注: 既定は `RealLoss::Rebuild` になり(J-12539)、カーネルの証明があれば作り直して続きます。7.5 秒以上の停止は残ります)。3.5 の「ループなし、上限つき」はこれを作りの上で防ぐためで、残るのはドライバの不具合だけです(helper と試用中の印で受けます)。
- ソケットで話すのはホストだけなので、ほかのアプリはシェーダを差し込めません(今の契約のまま)。

### 3.8 Rust に残すもの(固い限界)

1. 毎フレームの評価と時刻、`needs_frame`、damage。
2. 当たり、役割(移動、リサイズ、閉じる)、ポインタの掴み、カーソル。
3. 閉じる効果の選びは前もって決める(surface が消えてから聞けない)。
4. シェーダのコンパイル、検査、パイプライン、予算、隔離、デバイスロスト。
5. 組み込みの木と効果(ホストがいないとき用)。C# の見本はその写し。
6. wobbly と概観のモード。
7. レイアウトの性質の遷移(insets が変われば configure になる)。動きは描くだけ。
8. 利用者の vertex シェーダと、網の頂点の自由な定義(damage の矩形と当たりが崩れる)。
9. 好きなループのあるシェーダ(重さを縛れない)。

## 4. 進め方の案

### 4.1 置き場所

- M6 にはすでに、UI の木、文字、画像、組み込みの木、SwiftUI 形の builder(K4)、段 3 の凍結(K5)があります。層 A の足し算は段 3 の面に入るので、**K5 の凍結の前に足す**のがいちばん安くつきます(凍結の後は段 4 まで待つ。`m6-plan.md:145`)。
- 層 B と C は新しいマイルストーン **M7(C# の効果とシェーダ。契約の段 4)** にします。M6 は今でも 30.35–43.1 週(推論)あり、利用者の GLSL の前提にも残りがあるためです。

### 4.2 順番と見積り(どれも推論。集中の週)

| # | 中身 | 見積り | 置き場 |
|---|---|---|---|
| 0 | ADR: ADR-022 決定 8 を改め、新しい ADR(C# の効果とシェーダ)を書く。M6 の計画の追記 | 0.25–0.5 | M6 の始め |
| 1 | osu 風の SDK の層(コンポーネントのクラス、子の初期化子、Bindable、transform の連鎖を宣言に変える)。K4 の builder の上に作る | 1–1.5 | M6 の K4 |
| 2 | UI のノードの描くだけの transform の track と、状態のきっかけ(`koke-ui`、`app::ui`、段 3 の `UiTransition` を広げる) | 1–1.5 | M6 の U5、K1 |
| 3 | 見本 `ui-decoration` を組み込みの木と同じにし、同値の試験を足す | 0.25 | M6 の K4 |
| 4 | 効果の定義の模型(track、kinds、inputs、fallback)。組み込みの効果をデータに書き直し、ゴールデンが変わらないことを確かめる | 2–3 | M7a |
| 5 | 段 4: `DeclareEffect`、`AnimationSpec.user_effect`、SDK の `Effects.*`、見本 | 1–1.5 | M7a |
| 6 | シェーダのスパイク(捨てる枝): glslc → spirv-opt → spirv-val の子プロセス、ループの検査、helper で先に作る、世代が持つパイプラインの表、ロストでの作り直し、`User` のパスの計り | 1–1.5 | M7b |
| 7 | `DeclareShader`、ABI v1、利用者の面の `DrawOp`、試用中の印と予算をハッシュの鍵に、`kokectl effects`、`ShaderRejected` | 3–4 | M7b |
| 8 | UI のノードのシェーダ(溜めつき) | 1.5–2 | M7c |
| 9 | TTY の関門のセッション、soak、段 4 の凍結 | 1 | M7 |

計: M6 への足し算が 2.5–3.75 週、M7 が 9.5–13 週ほどです(推論)。

### 4.3 決めてほしいこと(推奨の (a) を仮に採った)

1. **置き場**: (a) 層 A(osu 風の SDK と描くだけの transform)を M6 の段 3 に入れ、効果とシェーダは M7(段 4)にする。(b) 全部を M6 の段 3 に入れ、凍結の前に間に合わせる。(c) 全部を M6 の後にする。
   **推奨: (a)**。段 3 の面は凍結の前に足すのが安く、シェーダには前提の残りとスパイクが要ります。
   **仮に (a) を採った**(J-2695)。注(2026-10-23): ユーザーが (a) を選んだ。M6 の層 A に Aero の primitive も入り、M7 の順は効果 → 物理 → 概観のモード → シェーダ(J-3448)。
2. **シェーダの渡し方**: (a) C# の中(raw string か横の `.glsl`)に書き、契約の `DeclareShader` で源を送り、kokeWM がコンパイルと検査をする。(b) `~/.config/kokewm/shaders/` のファイルを名前で指す(契約の外のまま。ADR-022 決定 8 を守る)。(c) C# の式を GLSL に訳す。
   **推奨: (a)**。ホットリロードと誤りの返しが C# の道 1 つで済みます。(c) は後の候補です。
   **仮に (a) を採った**(J-2696)。ADR-022 決定 8 を改めることになる(M6 の始めの ADR。4.2 の 0)。注(2026-10-23): ユーザーは (a) と違い、wire を SPIR-V にした(源の言語は何でもよく、kokeWM が検査する。SDK は GLSL の helper。J-3449、ADR-032 決定 5)。
3. **シェーダの縛り**: (a) ループを残さず、命令と sample の数に上限を置く(hang が作りの上で起きない。大きなぼかしは書けない)。(b) 定数で縛ったループを許し、試用中の印と予算に任せる。(c) 縛らない(hang は 7.5 秒の停止とセッションの終わり)。
   **推奨: (a)**。後から (b) へ緩めることはできますが、逆に締めると利用者のシェーダを壊します。
   **仮に (a) を採った**(J-2697。安全の規則の全体は J-2700)。注(2026-10-23): ユーザーが (a) を選んだ(J-3450)。
4. **既定の効果と木の持ち方**: (a) 組み込みは Rust のデータのまま(ホストがいなくても動く)にし、同じ定義を C# の見本として置き、同値を試験で見る。(b) DefaultPolicy が C# で宣言する(J-403 の (b))。
   **推奨: (a)**。J-403 の理由(ホットリロード、GiveUp、ホストがいないときにも見た目が変わらない)がそのまま効き、利用者は見本を写して変えられます。
   **仮に (a) を採った**(J-2698。J-403 の (a) のまま)。注(2026-10-23): ユーザーは (a) と違い、組み込みを全部、既定のパッケージの C# で定義し、kokeWM が最後に良かった宣言を写す形にした(写しがないときだけ Rust の非常用。J-3451、ADR-032 決定 13)。

## 5. 記録と次の手

- 判断: judgment-log 46 章(J-2695–J-2705。仮の番号がそのまま空いた番号に当たり、統合で割り直しはなかった。統合の判断は J-2706)。4.3 の 4 つの (a)(J-2695–J-2698)、「C# が宣言し、Rust が毎フレーム評価する」の分け方(3.1。J-2699)、シェーダの安全の規則(3.5 と 3.7。J-2700)、文書の作業の判断(J-2701–J-2705)。
- m6-plan の頭の追記(2026-10-16): 層 A を M6 の段 3 に入れること(M6 の始めに計画へ足し、K5 の凍結の候補の前に作る。4.2 の 1–3 の 2.5–3.75 週は M6 の見積りの外の足し算で、M6 の始めに 9 章へ入れる)、層 B と C を M6 の後に計画する M7 に置くこと、ADR-022 決定 8 を M6 の始めの ADR で改めること。
- まだしないこと: コード、契約、SDK、ADR は変えない。M6 の始めの ADR(4.2 の 0)まで、ADR-022 決定 8 と m6-plan の「利用者の GLSL は M6 は触らない」(11 章)は今のまま効く。M7 の計画は M6 の後に書く。
- ユーザーに確かめること: 4.3 の 4 つ。答えが (a) と違えば、そちらを採り、上の 3 つの場所を日付つきの注で改める。注(2026-10-23): 確かめた(頭の 2026-10-23 の追記)。
