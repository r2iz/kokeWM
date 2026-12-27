<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-032 C# で定義するエフェクト、物理シミュレーション、オーバービュー、シェーダ

承認済み。2026-11-20、J-8260。Tier 4 で ADR-022 の決定 8 と ADR-027 の決定 8〜10 の一部を変更した。

## 背景

ウィンドウを開く位置やドラッグ中の動きは、ポリシーから変更したい。一方で、フレームごとに C# の応答を待つと、GC や再コンパイルの間は描画も入力も止まる。そこで、ポリシーが動きを記述できる範囲と、kokeWM が実行前に検証できる範囲を決めた。

## 決定

### 描画と入力の分担

1. C# は状態、式、アニメーションを宣言する。Rust が入力を処理し、各フレームで式を評価して描画する。ヒットテスト、時刻、ダメージの計算も Rust が担当する。
2. Tier 2 と Tier 3 では組み込みのエフェクトとパラメータだけを使う。Tier 4 からはウィンドウのエフェクト、シミュレーション、オーバービュー、SPIR-V シェーダも宣言できる。
3. UI ツリー、ばね、`Interaction`、背景のぼかしなどは Tier 3 の [ADR-031](0031-ui-tree-and-text.md) に従う。ポインタやドラッグの状態は Rust が更新する。
4. `WindowEffect` は開始時と終了時の見た目、プロパティごとのばねと初速度を指定する。UI と同じ方法で入力値をプロパティに結び付けられる。次の設計例では、クリックした場所からウィンドウを開き、ポインタの速度を引き継ぐ。

     ```csharp
     public sealed class LaunchOpen : WindowEffect
     {
         public LaunchOpen() : base(EffectKinds.Open) { }

         protected override Effect Build(EffectContext e) => new()
         {
             From = new Look
             {
                 Center = e.Origin.Center,   // 起動の起点: ランチャかタスクバーで押した点
                 Scale = 0.2,
                 Opacity = 0,
             },
             To = Look.Rest,                 // 休む矩形、拡大 1、不透明、回さない
             Animation = Spring.Bouncy,      // 全部の性質の既定
             Animations = { [Prop.Opacity] = Spring.Smooth },
             Velocity = { [Prop.Center] = e.Origin.Velocity },  // 押したときのポインタの速度(論理 px/s)
         };
     }
     ```

### カスタムシェーダ

5. ポリシーホストは `DeclareShader` でコンパイル済みの SPIR-V を渡す。ソース言語やコンパイラはホスト側で選べる。kokeWM はファイルパスを受け取らず、届いたバイナリを検証する。
6. ABI v1 は `WindowPlane`、`WindowMesh`、`UiFill` の 3 種類。頂点シェーダは組み込みで、フラグメントシェーダはアルファ乗算済みの色を出力する。プッシュ定数は最大 256 B。パラメータの上限は順に 16、4、16 個。`WindowMesh` のシェーダは、ウィンドウを描くときと同じ値で装飾のガラスのマスクも描き、その α の範囲だけ背後をぼかす（2026-12-27）。閉じるウィンドウを描く `WindowPlane` のシェーダも同じで、背景を読むシェーダではガラスの色だけを描く。以前はシェーダを使う間ガラスを描かなかった。閉じるときのエフェクトにも `WindowPlane` と `WindowMesh` を使える（[ADR-027](0027-effects-and-fx.md) の決定 3）。
7. 関数のインライン化とループ展開後も呼び出しや後方分岐が残る場合は拒否する。重み付き命令数の上限は 4,096 で、テクスチャのサンプリングは 1 回の実行につき 16 回まで。出力ごとに 1 フレームで最大 8 回、合計描画面積は出力面積の 3 倍までとし、面積と命令数から計算するコストにも上限を設ける。
8. 最初の描画前に試用中のキーを記録する。表示後 10 秒間デバイスロストがなければ合格とする。試用中のデバイスロストや異常終了で隔離したキーは同じビルドでは再試行しない。GPU 時間の超過が続いた場合はセッション中の使用を停止する。`kokectl effects reset` で解除できる。
9. UI ノードの `ShaderFill` は矩形全体をテクスチャに描いてから形状やクリッピングを適用する。静止画はキャッシュし、`animated = true` の場合だけ表示中に再描画を続ける。
10. ホストはユーザー権限で動作する。kokeWM はホストから受け取った中間表現と SPIR-V をそれぞれ検証する。シェーダが読み取れるのは許可した入力だけで、ストレージへの書き込みは許可しない。静的な検証ではドライバ障害を防ぎきれないため、試用と隔離を併用する。

### 互換性とフォールバック

11. M6 で UI を導入し、M7 でエフェクト、物理シミュレーション、オーバービュー、シェーダの順に拡張した。メッセージ番号とバージョンごとの送信条件は [Tier 4 の仕様](../design/m7-stage4-freeze.md)を参照。
12. 展開できないループは拒否する。メッシュのパラメータは 4 個に制限し、既存の頂点シェーダとプッシュ定数を共有する。エフェクト開始時にシェーダが使えなければ `fallback` をたどり、指定がなければ即座に終了状態にする。実行中の描画が上限を超えた場合は、そのフレームだけ組み込みシェーダを使う。
13. デフォルトの宣言も `Koke.Policy.Defaults` に置く。起動時は最後に受理した宣言のスナップショットを使い、復元できないときは Rust の最小構成で動作する。CPU 時間の超過でデフォルトのエフェクトを停止した場合や、対応するデフォルトがない遷移には Rust の組み込みエフェクトを使う（J-7988）。

### 物理シミュレーションとオーバービュー

14. `WindowSimulation<TState>` では、固定長の状態と各ステップの更新式を C# のサブセットで記述する。Roslyn が定数回のループを展開し、中間表現に変換する。kokeWM は型と計算量を検証し、CPU で 1/240 秒ごとに状態を更新する。

     ```csharp
     public sealed class Wobbly : WindowSimulation<SpringGrid>
     {
         public Wobbly() : base(reach: 160) { }

         // 制限した C#。Roslyn がループのない中間形に訳し、kokeWM が 1/240 秒ごとに回す
         protected override void Step(ref SpringGrid g, in StepInput i)
         {
             for (int p = 0; p < SpringGrid.Count; p++)   // 定数の回数: 訳すときに開く
             {
                 var force = g.SpringForce(p) - g.Velocity[p] * Friction;
                 g.Velocity[p] += force / Mass * i.Dt;
                 g.Position[p] = g.IsAnchor(p) ? i.Anchor : g.Position[p] + g.Velocity[p] * i.Dt;
             }
         }
     }
     ```

    `Reach` で制御点の移動範囲を制限し、前後のメッシュの外接矩形から再描画範囲を求める。値が非有限になった場合はウィンドウを元の矩形に戻す。時刻の扱いは [ADR-006](0006-time-model.md) に従う。

15. `OverviewMode` では配置、見た目、入力に対応する操作を定義する。デフォルトは `Expo`、`Cube`、`Switcher`、`FastSwitcher`。Rust が選択状態と入力を管理し、画面ロックや VT 切り替えを優先する。Tier 5 では `OverviewInput.on.drop` と `OverviewAction.send_window` で別のワークスペースに移動できる。移動に伴ってフォーカスが変わる場合は `FocusChanged` を先に送り、その後で `WindowChanged{INTERACTIVE}` を送る。
16. ホットリロードでは `ResetDeclarations` に続けて世代ごとの宣言全体を送る。コンパイルに失敗したら前の世代を使い続ける。kokeWM が個別に拒否した ID には直前の宣言を残し、適用後のセットを保存する。実行中のエフェクト、シミュレーション、開いているオーバービューには開始時の宣言を使い、UI のばねは現在値と速度を保って新しい目標へ向ける。

## 検討した代替案と結果

C# のコールバックをフレームごとに呼ぶ方式では、ホストの停止中にアニメーションを進められない。組み込みのパラメータだけでは、新しい変形や塗りを追加するたびに Rust 側の変更が必要になる。宣言と検証を分けたことで、ポリシーの再読み込み中も描画を続けられる。一方、任意の C# の処理や実行回数の決まらないループは表現できない。

## 参照

- [ポリシー契約](0022-policy-contract-v2.md)と[ホットリロード](0023-csharp-policy-source-and-hot-reload.md)
- [エフェクトの実行と監視](0027-effects-and-fx.md)
- [シェーダの書き方、検証エラー、隔離からの復旧](../writing-shaders.md)
- [Tier 5 の拡張案](../design/m8-stage5-freeze.md)
