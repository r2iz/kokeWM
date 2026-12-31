<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-031 UI ツリーとテキスト描画

承認済み。2026-11-20、J-8261。大規模レイアウトの性能評価 C-16 は保留。

## 背景

ポリシーはウィンドウ装飾の構造と状態ごとの見た目を宣言する。ホバーのたびに C# の応答を待つと入力が遅れるため、Rust 側で宣言を評価し、レイアウトと描画を進める。

装飾のサイズはクライアント領域にも影響する。描画と入力で異なる版のレイアウトを使うと、見えているボタンとは別の位置にクリックが届く。そこで配置とヒットテストの更新を同じリビジョンにまとめる。

## 決定

### 各モジュールの役割

1. ポリシーが宣言できるのはウィンドウ装飾。キャプチャインジケーターや OSD はコンポジタが管理する。任意のオーバーレイを登録するスロットは公開しない。

   2026-12-27 から、時間が来れば消え、入力を受け取らないオーバーレイだけはポリシーから出せる([ADR-047](0047-policy-overlays-and-messages.md)、提案)。常駐するパネルやクリックできる部品は公開しない。
2. [koke-ui](../../crates/koke-ui/src/) はツリーの差分適用、スタイル解決、レイアウト、ヒットテストを担当し、論理座標の描画要素を生成する。
3. [koke-text](../../crates/koke-text/src/) はフォントを選び、文字列をシェーピングしてスケールごとに CPU でラスタライズする。
4. [app::ui](../../crates/kokewm-core/src/app/ui/) はポリシーの宣言を変換し、ウィンドウごとに状態とリビジョンを管理する。
5. 依存はアプリケーションからライブラリへ向ける。UI と文字処理のライブラリには Wayland のオブジェクトや Vulkan のハンドルを渡さない。

### 宣言と差分

6. Tier 3 のノードにはコンテナ、文字、画像、組み込みアイコン、`ClientArea` がある。タイトルと app_id は Rust が埋め込む。後続の Tier ではシェーダによる塗りやアプリアイコンも扱う。
7. 装飾は最大 64 スロット。宣言順で最初に条件が一致したものを使う。クライアント側で装飾するウィンドウと全画面のウィンドウにはサーバー側の枠を描かない。
8. `UiPatch` は全操作を検証してから一括適用する。`UpdateNode` は子を維持しながらノード自身を更新する。部分的に失敗したツリーは公開しない。
9. 枠の幅、ツリー、配置、入力領域を一つのリビジョンで管理する。サイズ変更を伴う場合はクライアントの新しい内容と合わせて反映する。
10. ボタンから祖先へたどり、最も近い役割付きノードに入力を渡す。移動、リサイズ、閉じる操作はコンポジタの既存処理に委ねる。
11. 再宣言後も、現在の描画や終了アニメーションに必要なリビジョンは保持する。最後の利用者が解放した時点で関連リソースを解放する。

### スタイルとモーション

12. CSS 文字列の解析を避け、型付きフィールドでスタイルを指定する。通常、ホバー、押下の各状態で必要なプロパティを上書きできる。
13. `UiTransition` は色と不透明度の遷移を扱う。レイアウトの変更やばねの制御は決定 34〜37 に従う。
14. `UiMotion` は描画用のトランスフォームを時系列に並べる。順番に再生する演出に使う。
15. 再生は Rust が担当する。シミュレーション時刻と目標表示時刻から値を求め、フレーム間隔のばらつきに依存しないようにする。
16. 描画用の変形はレイアウト、入力領域、文字のラスタライズに影響させない。
17. SDK のアニメーション指定を共通の宣言形式に変換する。C# のコールバックをフレームごとに呼び出さない。

### 文字と描画

18. フォント検索、読み込み、シェーピング、ラスタライズは処理量に上限を設けたワーカーで行う。大きなツリーのレイアウトもワーカーに渡す。C-16 の測定で予算を超えたケースは記録し、合格扱いにしない。
19. シェーピング結果とラスタライズ結果を別々にキャッシュする。出力スケールが変わった場合も、条件が一致するシェーピング結果は再利用できる。
20. フォントは fontconfig に選ばせる。文字ごとに、`fc-match -s` が返す順番でその文字を持つ最初のフォントを使う。詳細は[フォントの選択](#フォントの選択)に示す。フォント構成の変更時には古い世代の結果を再利用しない。
21. ウィンドウタイトルは UTF-8 で 512 バイトまでとする。表示幅に収まらない場合は末尾を `…` で省略する。
22. UI の色は SDR のブレンド空間で指定する。色とアルファの変換は `app::ui::paint` に集約し、出力ごとのエンコードはレンダラが担当する。
23. リビジョンと表示内容の変更に合わせて再描画領域を更新する。不透明領域や直接スキャンアウトの可否にも装飾を反映する。
24. コンポジタ内蔵の UI も `koke-ui` で描画する。通常の装飾の定義と復元の優先順位は決定 41〜43 に従う。

### リソースと上限

25. [ツリー単位の上限](../../crates/koke-ui/src/limits.rs)と[全ウィンドウの上限](../../crates/kokewm-core/src/app/ui/budget.rs)を分ける。全体の集計には表示中、保留中、再宣言後も描画中のリビジョンを含める。同じツリーを 2 枚のウィンドウが使う場合は 2 枚分を数える。

    | 対象 | 上限 |
    |---|---:|
    | ツリーのノード数 / 深さ | 4096 / 64 |
    | 文字列リテラル / ツリー内のテキスト | 4096 バイト / 64 KiB |
    | パッチの操作数 | 1024 |
    | 全ウィンドウのノード数 | 262144 |
    | 全ウィンドウの入力領域数 | 65536 |

    追加分を確保できなければ現在の装飾を維持する。初回表示に必要な装飾も確保できない場合は、集計外の緊急用フレームを使う。

26. 表示中のリビジョンや終了アニメーションが参照する画像はキャッシュから追い出さない。画像を破棄したら利用側に通知する。
27. テキストと UI 画像の GPU テクスチャはレンダラのデバイス世代に属する。再構築時は古い GPU ハンドルを破棄し、CPU に残った結果を利用する。
28. メモリとテクスチャ数を区別して追跡する。たとえば `ui.text.raster_bytes` はラスターデータのバイト数、`gpu.image.ui_text` は GPU 画像数を示す。
29. 状態遷移と上限を単体テストし、リビジョンの反映をコンポジタ側で検証する。色、影、ぼかし、再描画範囲は GPU テストで確認する。[完了条件とテストの対応表](../design/m6-plan.md)を参照。

### 状態の評価と再構築

30. `Build` は装飾全体のホバーや押下、フォーカス、最大化やスナップなどの状態、タイトルや app_id などの属性を参照できる。ノード自身のホバーと押下はローカルに評価する。時刻、ウィンドウサイズ、出力スケールは Rust が扱う。
31. 条件が少なければ SDK が組み合わせを事前評価し、Rust が該当するツリーを選ぶ。状態の判定項目は最大 8 個、ケースは最大 16 件。タイトルと app_id のマッチには完全一致、前方一致、`*` と `?` による glob を使う。
32. 事前評価できない場合はホストに状態変更を通知する。ホストは対象ウィンドウのツリーを再構築し、差分を返す。再構築で初めて読んだ状態、タイトル、app_id は、まだ通知の対象になっていないので、SDK は値を使わずに（状態は false、名前は空で）差分を作り、同じ応答の中でスロットを宣言し直して対象に加える。宣言し直しは、新しいものを読んだときだけ行う。空の名前では作れない装飾（`Build` が例外を投げる）も、いったんスロットのツリーのままにして、宣言し直した後に本当の名前で作る。
33. `Insets` は最大化、全画面、スナップした辺などウィンドウの状態から決める。変更を対応する `configure` に合わせ、ホバーだけでクライアント領域を変えない。

### インタラクションとエフェクト

34. 同じウィンドウ内で配置が変わるときは FLIP で描画位置を補間する。ヒットテストには更新後の位置を直ちに使う。
35. プロパティの変化にはデフォルトでばねを使う。途中で目標値が変わっても現在の速度を引き継ぐ。
36. 順次再生には `Then` や `Delay` で組み立てたトラックを使う。1 区間は最大 5000 ms、繰り返しは最大 16 回。
37. ドラッグ中は入力に追従し、解放時に速度をばねに渡す。速度の算出には直近 100 ms の入力を使う。
38. グラデーション、影、背景のぼかしをスタイルとして宣言できる。グラデーションは 2〜8 点。テキストの影は Tier 5 の追加機能で、最大 4 個。
39. ガラスの背景は `ClientArea` の下にも描画する。不透明なクライアント領域に隠れる部分の処理は省く。
40. ぼかしは面積と処理時間を監視し、過負荷が続くと背景色だけの表示に切り替える。[負荷の確認方法](../daily-use.md#背景のぼかしが止まるとき)を参照。

### 復元とホットリロード

41. デフォルトの装飾は [Koke.Policy.Defaults](../../policy/Koke.Policy.Defaults/) が定義し、`DefaultPolicy` が宣言する。ユーザーの設定と同じ仕組みで差し替えられる。
42. コンポジタは最後に検証を通過した宣言を保存する。不正な内容や容量超過で正常なデータを上書きしない。[保存処理](../../crates/kokewm-core/src/app/ui/last_good.rs)を参照。
43. 有効な宣言を読み込めない場合は Rust の最小限のフレームで操作を維持する。
44. ノードは構造上のパスと任意の `Key` で識別する。ホットリロード時は同じ ID のノードに差分を適用し、進行中のアニメーションを引き継ぐ。
45. メッシュでウィンドウを変形するときは装飾も同じレイヤーに描き、一緒に変形する。入力判定は変形前の矩形を使う。移動、拡大縮小、回転、傾き、半透明では、グラデーションと画像の塗りも枠線や影と同じ変形と不透明度で描く。クライアントの周りだけに描く塗りは、変形した先でもクライアントの部分を空ける。ウィンドウに固定した画像はウィンドウと一緒に動き、画面に固定した画像は画面に残る。

### C# API

46. `DecorationComponent` の `Build` とオブジェクト初期化子で装飾を定義する。次の例ではフォーカスと最大化の 2 条件から 4 通りを事前評価できる。

      ```csharp
      public sealed class Glass : DecorationComponent
      {
          public Glass() : base(WindowMatch.All) { }

          // Insets may read the window state only: maximized, fullscreen, snapped edges.
          protected override Insets Insets(WindowState s) =>
              s.Maximized ? new(top: 30) : new(top: 30, right: 4, bottom: 4, left: 4);

          protected override Node Build(WindowState s) => new Box
          {
              CornerRadius = s.Maximized ? 0 : 10,
              Backdrop = new Blur(radius: 24),
              Background = s.Focused ? Colour.FromHex("#1e1e2e99") : Colour.FromHex("#31324466"),
              Animation = Spring.Snappy,
              Children =
              [
                  new Row
                  {
                      Height = 30, Padding = new(0, 8), Gap = 6, Role = UiRole.Move,
                      Children =
                      [
                          new WindowTitle { Grow = 1 },
                          new IconButton(UiRole.Close, UiIcon.Close)
                          {
                              Background = n => n.Pressed ? Colour.FromHex("#c0392b")
                                              : n.Hovered ? Colour.FromHex("#e74c3c") : Colour.Transparent,
                              Rotation = Interaction.Pointer.X.Map(-1, 1, -8, 8).Clamp(-8, 8),
                              Animations = { [Prop.Background] = Spring.Smooth },
                          },
                      ],
                  },
                  new ClientArea(),
                  new ResizeEdges(band: 6),
              ],
          };
      }
      ```

## フォントの選択

2026-12-26 に、決定 20 の選択を fontconfig の照合に置き換えた。それまでは cosmic-text に組み込まれた対応表を使っていた。cosmic-text は、対応表の族に指定と同じ太さのフォントがないと、その族を飛ばす。Noto Sans CJK には 600 と 800 がなく、600 の題では漢字とかなが太さの近い Noto Serif CJK になっていた。利用者の fonts.conf も参照していなかった。

- [`FontMatcher`](../../crates/koke-text/src/matching.rs) が、族、太さ、言語から順番付きのフォントの一覧を返す。koke-text はこの一覧に従って文字を組むだけで、fontconfig には触れない。cosmic-text のフォールバックは使わない。
- セッションの実装は [`app::fontconfig`](../../crates/kokewm-core/src/app/fontconfig.rs)。`fc-match -s` をワーカーのスレッドで起動し、5 秒で打ち切る。同じ族と太さの問い合わせは、フォントを読み直すまで 1 回だけで、問い合わせる族と太さの組は 64 個まで(絵文字は数えない)。セッションの終了は、実行中の `fc-match` を待つ。
- `fc-match` を使うのは、`FcFontSort` を直接呼ぶには新しい crate と `unsafe` の FFI が要るため。以前から依存に入っている `fontconfig-parser` は設定ファイルを読むだけで、照合はしない。
- `sans-serif`、`serif`、`monospace` も fontconfig に渡す。`[ui]` に族の指定があれば、`指定した族,総称` の順で渡す。
- 言語にはセッションのロケールを使う。文字の種類ごとに言語を変えることはしない。

`fc-match -s` の順番から外れるのは次の 2 つ。

- 絵文字として表示する文字は、先に総称族 `emoji` の先頭のフォントを試す。判定は Unicode の `Emoji_Presentation` と異体字セレクタによる。並びの順だけで選ぶと、DejaVu Sans などの白黒の字形になる。
- Noto CJK の `.ttc` に入った地域別のフォントは、どれも同じ文字を持つので、並びにはそのうち 1 つしか残らない。日本語、韓国語、中国語のセッションでは、同じファイルの中からその言語の字形を選ぶ。ポリシーや `[ui]` がその族を名前で指定した場合は変えない。fonts.conf で別の地域のフォントを優先していても、並びからは区別できないので、言語の字形になる。

フォントは、読む人にとっての 1 文字(書記素クラスタ)ごとに選ぶ。濁点の結合文字、絵文字の並び、インド系の文字の子音の連なりは、途中でフォントを変えない。区切りは cosmic-text と同じ `unicode-segmentation` で決める。

フォントが文字を持つかどうかは、異体字セレクタや結合子などの見えない符号位置を除いて調べる。Noto Sans のように、それらだけを持つフォントがあるため。末尾に付ける `…` は、文の先頭の文字にかかわらず、並びの中で `…` を持つ最初のフォントで組む。

最初の問い合わせが失敗するか、読めるフォントが 1 つもなければ、警告を出してそれまでの対応表に戻る。この場合、総称族と Noto Sans CJK にない太さは、同じ族の最も近い太さで代用する。後から使う族や太さは、次のどれかに当たるとき、`sans-serif` の太さ 400 の並びで組む。

- 問い合わせが失敗したか、1 つもフォントが返らなかった。
- 返ったフォントがどれも読めない(ファイルが消えている、壊れているなど)。
- 64 個を超えた。超えた分は問い合わせない。古いものを捨てて問い合わせ直すと、多くの族や太さを順に使うポリシーが、ワーカーに `fc-match` を起動させ続けてしまう。

どの場合も警告は 1 回だけ出し、フォントを読み直すまで問い合わせ直さない。

`--font-dir` は fontconfig を使わず、フォントの選び方も変えていない。

## 設計上の制約

すべての組み合わせを事前生成すると、判定項目が増えるほどメモリ使用量が増える。ケース数を制限し、条件の多い装飾では再構築の往復を許容する。エフェクト固有の宣言とシェーダの検証は [ADR-032](0032-csharp-effects-and-shaders.md) に従う。

## 名前の付け替え(2026-12-16。公開の前。judgment-log 152.8、152.9)

- 公開の前に、読む人とポリシーを書く人に見える「Aero」の名を付け替えた(ユーザーの答え(2026-12-16): 範囲は外に見えるものだけ、名は塗りの類が Rich、見本が Glass。judgment-log 152.8 の J-12781、J-12782。細部は 152.9 の J-12783–J-12791)。Aero は Microsoft が Windows Vista と 7 の見た目に使った名で、kokeWM はその絵を持たない(見本は手続きで描く)。
- 付け替えたもの:
  - 塗りの類(背景のぼかし、グラデーションと画像の塗り、光、normal でないブレンド)の呼び名: 今の文書の「Aero の塗り」「Aero の primitive」は「リッチな塗り」「リッチな塗りの primitive」(英語では rich paint)。この ADR の決定 38–40 の節の名も。
  - 契約の注: proto の 2 つの注 `// Aero paint (m6-plan 3.62).` は `// Rich paint (m6-plan 3.62).` に。生成した Rust と C# の wire のコードは作り直し、doc の行だけが変わった(契約の型、番号、名は同じ。凍結した記述子 `frozen/*.binpb` も同じ)。
  - 見本: `policy/samples/ui-decoration-aero/UiDecorationAero.cs`(名前空間 `Koke.Samples.UiDecorationAero`、class `Aero`)は `policy/samples/ui-decoration-glass/UiDecorationGlass.cs`(`Koke.Samples.UiDecorationGlass`、`Glass`)。C# の試験 `UiAeroSampleTests` は `UiGlassSampleTests`、e2e `nested_policy_ui_aero_sample` は `nested_policy_ui_glass_sample`、S11 のヘルパーの引数 `sh s11.sh policy aero` は `sh s11.sh policy glass`。
  - 段 3 の wire の見本 18: `testdata/tier3/ui-aero.json` と `.frames` は `ui-rich-paint.json` と `ui-rich-paint.frames`(`.frames` はバイトまで同じ。JSON は about の頭の語だけ)。凍結の記録(`docs/design/m6-stage3-freeze.md` の 4 章)に注。
  - 断りの文: 宣言の予算を越えたときの detail(koke-policy)は `past the whole budget of Aero nodes` から `past the whole budget of nodes with rich paint` に、SDK の文は `4096 nodes with Aero paint` から `4096 nodes with rich paint` に。detail は wire を渡るが、契約はそれを log のための言葉と定める(型と番号は同じ)。
- 変えないもの: 中の Rust と C# の名(`UiElement::Aero`、`elements::ui::aero`、`vk_smithay::frame::aero`、koke-render の `plan::aero`、`AeroElement`、`AeroFrame`、`DeclarationCounts.AeroNodes`、`IsAero`、`Resolver.Aero`、`UiCounts::aero_nodes`、`gpu_tests/aero.rs` とその試験の名など)、コードの注、設計と研究の記録(`docs/design/`、`docs/research/`。その日の名のまま)、この ADR の節「ユーザーとの相談(2026-10-23)」(その日の問いの言葉)、見た目を言う句(「Windows 7 Aero」、「Aero のテーマ」、「Aero 風」)。今の文書はこれらの名を code span で引く。中の名は公開の名でないので、後で付け替えても互換の費えはない。
- 互換: 前の名を受ける別名は置かない。MIT の SDK の公開の API と wire の名には、前からこの名がない(`DeclarationCounts` は SDK の internal。`UiCounts::aero_nodes` は GPL の crate koke-policy の `pub` の名で、MIT の SDK の名ではない)。見本と断りの文と見本 18 は公開の前に付け替えた。
- 試験: e2e の純粋な試験 `retired_names`(見える木のパスと行、今の文書の言葉、見本と見本 18 の前の名を断る。`docs/architecture.md` の「品質ゲート」の項)、`nested_policy::the_ui_samples_the_sessions_copy_are_the_trees`、`tty_run_script::s11::the_s11_helpers_policy_step_copies_the_trees_samples`、xunit の `UiGlassSampleTests`。
