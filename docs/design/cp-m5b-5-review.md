<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# CP-M5b-5 の Codex の見直しと直し(記録)

- ステータス: 記録(2026-10-22、CP-M5b-5 の直しの統合の時点。コミット「CP-M5b-5 fixes: the A/B samples four times longer, a loss inside a capture on the tone-mapped path, s10-lost's switch and s10-wsi's scRGB, the review's triage」)。M5b の波 5 の後の、S10 の前の最後の Codex の見直しの仕分けと、確かな major の直し(L3-1、L3-2、L4-2、L4-3)の記録。
- 範囲: ブランチ `m3` の 5c089bc(M5b の波 5)。Codex は 4 つの束を読むだけで見た(m5b-plan 5 章の CP-M5b-5 の点: WSI のクライアントと外のアプリ / 失敗の段の注入 / 予測と時間 / FakeKms の組み合わせ / 文書)。範囲はどれも `59d8c7d..5c089bc` の差分とその周り。**L1**(CP-M5b-3 の直しの束と不安定な試験の直し: 非有限の値の入口での 0、J-3057 のチャネルごとの上限、J-3058 の `extended_target_volume`、立方体の面とカーソルの色、expo、starts、wobble、C# の `/proc`、IME の基準の静止。`crates/koke-render`、`koke-color`、`koke-gpu`、`KC/elements`、`KC/app`、`crates/kokewm/tests/e2e`、`policy`)、**L2**(CP-M5b-4 の直し: 層で描く surface の dmabuf feedback、覆われた HDR の窓。`KC/output`、`KC/app`、`KC/elements`、`KC/testkit`)、**L3**(WSI の試験のクライアント E1、失敗とロストの注入 E2、時間と `headless_color_budget` の E3、A/B の判定の規則の変え J-3210。`crates/kokewm-core`、`crates/kokewm/tests/e2e`、`crates/koke-timing`)、**L4**(6.1 の e2e、FakeKms の組み合わせ、S10 の道具。`crates/kokewm/tests/e2e`、`scripts`、`KC/testkit`、`docs/design/m5b-s10.md`)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5b-5/{L1,L2,L3,L4}.md`(と `.err`、`.exit`、`.pid`)、(2 回目の回の答えで上書きされた。3.5)、直しの作業者の patch とログと赤 `target/m5b/cp5-fix/`(`L3.patch`、`L4.patch`、`L3-logs/`、`L4-logs/`、`red/L3-1/`、`red/L3-2/`、`red/L4-2/`、`red/L4-3/`、`red/L4-compile/`)、統合の記録と門 `target/m5b/cp5-integ/`(止まった統合の index と作業木の写し、`c1/` が門)。
- 判断: `docs/design/judgment-log.md` の 55 章(J-3215–J-3249)。55.1 が仕分けと J-3210 の決め、55.2 と 55.3 が直しの作業者 L3、L4 とその見直し手、55.4 が統合(2 回目の Codex の回の仕分けを含む)。
- 略: m5b-plan の略(`KC/`、`KCO/`、`KG/`、`KR/`、`CM`)と同じ。`L1-1` は束 L1 の 1 番目の指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 4 つの束。どれも 1 回目で終了コード 0(やり直しはない)。Codex は読むだけで、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。stderr にあるのは終わりの MCP のセッションの DELETE への HTTP 501、関わりのない MCP の接続の誤り、無視された設定の警告だけで、見直しの中身に関わらない。
- **指摘**: 16 件(Codex の重さ: critical 0、major 15、minor 1)。束ごとに L1 3、L2 1、L3 3、L4 9。
- **仕分けの後**: critical 0、**major 6**、minor 10。判定は確か 14、重複 2(L4-8、L4-9)。下げたのは major → minor 9 件(L1-1、L1-2、L2-1、L3-3、L4-1、L4-4、L4-5、L4-6、L4-7)。
- **確かな major で新しいもの**(4 件。**どれも閉じた**。5 章): **L3-1**(J-3210 の二項の規則は悪化の証拠のないときに通す規則で、3840 フレームずつでは許しの 2 倍でも 58 % の回が通る。J-3210 の「倍を越えれば落ちる」は検出力として言えない)、**L3-2**(トーンマップの道のキャプチャの中のロストの L3 の段は、キャプチャの要求がサーバに届く前に GPU を失わせ、4.10 の段に当たっていなかった)、**L4-2**(手順どおりの s10-lost は 5 回目の `lost switch` の HDR の切り替えで必ず落ちる)、**L4-3**(s10-wsi は scRGB を note にし、未実行、exit 2、exit 1 でも通り、計画 7.1 の数も読まない)。
- **重複の major**(2 件): **L4-8**(S10 の 2 つの数の書き手。J-3182)と **L4-9**(WSI の試験のクライアントの build の ID と texels。J-3187)は、並べて走った M5b の残りの作業者 M5L1 の持ち分で、次のコミット(「M5b leftovers」)で閉じる。
- **J-3210 の決め**(4 章): 二項分布の規則(J-3210 の (d))を保ち、**標本を 4 倍にした**(`MIN_FRAMES` 3600 → 14400、各設定 8 塊、約 15360 フレーム)。許しの 2 倍の率で通る見込みは 58 % から 13 % に、許しの線で落ちる見込みは約 6 %。点の比べには戻さない(測った率で 24–27 % の回が落ちる)。J-3210 の読みを改めた(変更の記録)。
- **2 回目の Codex の回**(3.5): 同じ 4 束をもう一度回した 18 件は、仕分けの後 major 6(どれも 1 回目と同じ所見で、閉じたか M5L1 の持ち分)、minor 12。**新しい確かな major はない**。新しい minor は L1b-1、L3b-2、L3b-4、L4b-5、L4b-10 と、M5L2 が閉じる L1b-2。4 つの仕分けとも J-3210 は二項の規則と 4 倍の標本を保つと決めた(4.1)。
- **後に回すもの**(6 章): minor の 10 件と 2 回目の新しい minor 5 件、直しの作業者と見直し手の開いた項。
- **ユーザーに聞くこと**: ない。どの直しもユーザーの決めたことを変えない(goal の下の推奨の採用。出どころ A)。仕分けの L3-2 の期待(最初のフレームは `Failed`)は、作業者が ADR-010 決定 14 のとおり `Ready` に改め、見直し手が確かめた(J-3224)。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| L1 | CP-M5b-3 の直しの束と不安定な試験の直し(非有限の値、FP16 と HDR10 の L3、`extended_target_volume`、立方体の面とカーソルの色、flake の直し) | gpt-6.1-sol、medium、read-only | 149,565 | 0 / 2 / 1 | 0 / 0 / 3 | 3 / 0 / 0 / 0 |
| L2 | CP-M5b-4 の直し(層で描く surface の feedback、覆われた HDR の窓) | gpt-6.1-sol、fast、medium、read-only | 116,015 | 0 / 1 / 0 | 0 / 0 / 1 | 1 / 0 / 0 / 0 |
| L3 | E1(WSI の試験のクライアント)、E2(失敗とロストの注入)、E3(時間と `headless_color_budget`)、J-3210 | gpt-6.1-sol、medium、read-only | 156,580 | 0 / 3 / 0 | 0 / 2 / 1 | 3 / 0 / 0 / 0 |
| L4 | 6.1 の e2e、FakeKms の組み合わせ、S10 の道具(`tty-run.sh`、`tty_report`、m5b-s10) | gpt-6.1-sol、medium、read-only | 204,731 | 0 / 9 / 0 | 0 / 4 / 5 | 7 / 0 / 0 / 2 |
| L1b(2 回目) | L1 と同じ | gpt-6.1-sol、fast、medium、read-only | 158,303 | 0 / 3 / 0 | 0 / 0 / 3 | 1 / 0 / 0 / 2 |
| L2b(2 回目) | L2 と同じ | gpt-6.1-sol、fast、medium、read-only | 132,400 | 0 / 1 / 0 | 0 / 0 / 1 | 0 / 0 / 0 / 1 |
| L3b(2 回目) | L3 と同じ | gpt-6.1-sol、read-only | 204,569 | 0 / 4 / 0 | 0 / 2 / 2 | 2 / 0 / 0 / 2 |
| L4b(2 回目) | L4 と同じ | gpt-6.1-sol、fast、medium、read-only | 174,072 | 0 / 7 / 3 | 0 / 4 / 6 | 8 / 0 / 0 / 2 |

- L1 の重点項目(入口での 0、J-3057、J-3058、ほかの flake の直し)は、Codex の評価に同意した。戻す理由は見つからず、flake の直しはどれも原因に当てた直しで、期限を延ばしただけのものではない。
- L2 で Codex が整合と見た K1-1 と K3-1 の feedback の直し(`scene.rs` の素の ID の集め、`render_state.rs` の写し、`dmabuf.rs` の引き渡し)は、仕分けでも追加の不具合はないと見た。
- L3 の WSI の模様の比べ(`shows` は窓の全部の画素を ±1 で比べ、記述は wire で別に確かめる)には指摘がない。HDR の出力の読み戻しは S10 に任せた(記録どおり)。
- L4 の締めの注(PID ファイルの止め方、S10 の ways_out に救出の 1 行を直に出す案)は所見でなく、S10 の HDR の ways_out は既に `kokectl output DP-2 hdr off` と SysRq の道を出しているので取らない。

## 2. 仕分けの規則

- どの指摘も、Codex が引いた行を 5c089bc のコード(`git show 5c089bc:<path>`)と記録(ADR-010、ADR-021、ADR-029、m5b-plan、m5b-s10、頭の記録の開いた項、judgment-log 52–54 章)で読んで確かめた。J-3210 の数は 4 つの束の仕分けがそれぞれ python3 で数えた(二項の正確な和、両方の半分を数え上げ)。仕分けではビルドも試験も回していない。
- 重さは cp-m5b-4-review 2 章と同じ物差し: 製品が正しく試験や記録の覆いだけが弱いもの、普通の構成で届かないもの、一時的で自ずと直るものは minor。決めた規則や関門を持続的に破るもの(L3-1: 2.1 の 15 の門、L3-2: 4.10 の段、L4-2 と L4-3: S10 の行が手順どおりの実行で落ちるか、失敗を通す)は major。
- 重複は、cp-m5b-0..4 の見直しの記録と、並べて走った M5b の残りの作業者 M5L1、M5L2 の持ち場(K1-2、K1-5、J-3182、J-3190、J-3187、J-3043、J-3130、FB2 の見直し手の使われない層)と照らした。
- 直しはどれも試験を先に書く。ユーザーが自分で決めたことを変える直しはない。

## 3. 仕分けの表

### 3.1 L1(CP-M5b-3 の直しの束と不安定な試験の直し)

Codex の 3 件(major 2、minor 1)は、3 件とも機構は正しい(確か)。L1-1 と L1-2 は試験の道具だけの話で製品に影響せず、どちらも負荷による止まりや pts の確かめとの偶然の重なりが要る狭い窓なので、major から minor に下げた。L1-1 は J-3062 の開いた項「長い dispatch の中の止まり(厳しい側)」の一般化だが、並行の直しとは重ならない。

| ID | Codex | 判定 | 重さ | 指摘 | 確かめたこと | 直し |
|---|---|---|---|---|---|---|
| L1-1 | major | 確か | **minor**(下げた) | 止まりの時刻を `dispatch()` の前に取るので、`now` の後から受信までの止まりが別の回の `Stall` に結ばれる。1 回の dispatch で受けた 2 つ目以降のフレームの隙にも結ばれない | 機構はそのとおり(`dispatch` は Timeout 0 で止まらない)。ただし、起き遅れは `now` の前に入るので正しく測れる。危ない窓は走っている短い間だけで、外れる向きは主に厳しい側(偽の失敗)。J-3062 の開いた項の一般化 | 後に回す(6 章)。試験を先に: `ReadFrame` に受信時刻を足し、空の見の始めを記録する。length = 受信(b) − max(前のフレームの受信, 最後の空の見)。L0 に Codex の 3 つの場合と「空の見のある kokewm の抜けは落ちる」を入れる。直したら J-3062 のその項を閉じる |
| L1-2 | major | 確か | **minor**(下げた) | `saturating_sub` のせいで、重複や逆行の seq が `missed=0` になり、止まりの例外で通る | `[10,10,11]` と `stall(10,50)` は通ってしまう(59d8c7d では落ちていた)。screencast の 2 か所は `assert_frames` の pts の単調増加で多くを拾う。見逃すのは pts だけが進むヘッダの誤りが止まりの直後と重なった場合に限られる(`nested_xdp_gnome` の 2 か所は pts を見ない) | 後に回す。試験を先に: 重複と逆行で止まりの記録があっても落ちる L0 を赤にし、単調増加を無条件に assert して前向きの隙だけを例外に渡す |
| L1-3 | minor | 確か | minor | crossfade の L3 は old と new に同じテクスチャを使うので、mix の後の sanitize への退行を見分けられない。適応ありの crossfade には 0 にした後の layer しか渡していない | `half_float.rs` で確かめた。シェーダは今は正しい(各 sample を mix の前に sanitize。`crossfade.frag`、`crossfade_adapt.frag`) | 後に回す。old=NaN、new=0.8、t=0.5 → 0.4(誤りなら 0)。入れ替え、±∞、α も入れる。適応のあり・なしの両方で、生の FP16 を直接渡す。赤は写しのシェーダの変異で確かめる |

### 3.2 L2(CP-M5b-4 の直し)

Codex の 1 件(major)は確か(新規。K2-1 の残りの穴で、J-3075 の記録にない)。minor に下げた。

| ID | Codex の重さ | 仕分けの重さ | 判定 | 指摘 | 根拠 | 直しと時期 |
|---|---|---|---|---|---|---|
| L2-1 | major | minor(下げた) | 確か(新規) | `shows_past` は窓の `bbox_with_popups` 全体から隠す矩形を引く。この bbox は surface と popup の view の外接矩形(Smithay の `Rectangle::merge`)なので、surface の間の空白を含む。各 surface が前の不透明な窓にすっかり覆われても、空白が覆われずに残れば HDR が見えている扱いになり、キャプチャは hold の後も clip にならない(SDR の白は 243 のまま) | 5c089bc の `hdr_content.rs` と Smithay の `window.rs`、`utils.rs`、`geometry.rs` で確かめた。本体 x=0..100、subsurface x=200..300 を 2 枚の不透明な窓が別々に覆うと、100..200 の帯が残る。整数の論理座標、倍率 1 でも起き、J-3075 の小数の倍率の注とは別。下げた理由: 届くのは、bbox を埋めない surface の木(離れた subsurface、L 字の popup)と、各部を覆いながら空白を残す複数の窓の重なりがそろったときだけ。倒れる向きは J-3075 が選んだ「見える側(トーンマップのまま)」で、影響はキャプチャの SDR の白 243 対 255 だけ | 後に回す(6 章)。試験を先に(`app::capture::tests::tone` の L2、短い hold): (a) 本体と離れた subsurface を持つ PQ の窓を 2 枚の不透明な SDR の窓で別々にちょうど覆い、hold の後に Clip。(b) 片方を 1 論理 pixel ずらして ToneMapped。(c) 任意で L 字の popup。直し: `shows_past` は木の各 mapped surface の view と popup の木の各 surface を列挙し、各矩形を外へ丸めて area で切り、隠す矩形を引く。走査は `opaque_rects` と共有し、「surface の木の置かれた view」と名付ける。J-3075 の (b) と cp-m5b-4-review の K2-1 に注 |

### 3.3 L3(E1、E2、E3、J-3210)

Codex の 3 件(major 3)は 3 件とも確か。L3-1 と L3-2 は major のままで、この CP で直した(作業者 L3)。L3-3 は minor に下げた。J-3210 は Codex の診断に同意するが、勧める直し(点の比べへの戻し)は採らない(4 章)。

| ID | Codex | 判定 | 重さ | 要点 | 直し |
|---|---|---|---|---|---|
| L3-1 | major | 確か | major | J-3210 の二項の片側の確かめは「悪化の証拠がない」ときに通す規則で、許しの内であることは示さない。3840 フレームずつでは、本当に倍(なし 0、あり 0.2 %)でも通る見込みが 0.50、許しの 2 倍(0.03 % → 0.23 %)でも 0.58。J-3210 の「倍を越えれば落ちる」は検出力の言い方として成り立たない。なしが推定であることの誤差は小さく、許しの線での誤落ちは 5 % でなく 5.7〜6 % | **二項の規則は残し、標本を 4 倍にした**(4 章、5.1)。**閉じた** |
| L3-2 | major | 確か | major | `capture_frame` はクライアントで要求を作るだけで、サーバーはまだ受けていない。その直後の `lose_by_ipc` はその場で GPU を lost にするので、キャプチャはロストの後に新しい世代で初めて処理される。最初のフレームは Pending 以外なら何でも通り、`hdr_tonemapped > 0` は復旧の後の `again` だけで満たせる。4.10 の段「キャプチャの中(トーンマップの道)」に当たっていない | サーバが待ちのフレームを持つことを確かめてから、それを運ぶ DP-2 の submit を拒ませる(5.2)。仕分けは最初のフレームを `Failed` と書いたが、拒まれた submit では ADR-010 決定 14 のとおり `Ready`(J-3224)。**閉じた** |
| L3-3 | major | 確か | minor(下げた) | 色のロストの L3 が比べるのは CPU の事実(plan、記述、事象、census)だけで、画面を読み戻さない。FP16 のバッファの中身は未定義(`export_rgb` の文書のとおり)で、頭の文書の「filled」と食い違う。復旧の後の decode、YUV、FP16 の誤りを見逃しうる | 下げた理由: 2.1 の 14 と 4.10 の判定の一覧に出力の色はない。パイプラインと import は起動と同じ道で作り直し、色の L3 の golden がそれを見ている。S10-1b が実機でロストを目で見る。後に回す(6 章): FP16 に既知の模様を書き、頭の文書を直し、2 つ目の装置の `read_image` で DP-2 と HDMI-A-2 の golden を取り、各ロストの後に比べる(B12 の `device_lost.rs` と同じ形) |
| WSI | 指摘なし | — | — | `shows` は窓の全部の画素を ±1 で比べ、記述は wire で別に確かめる。HDR の出力の読み戻しは S10 に任せた(記録どおり) | なし |

### 3.4 L4(6.1 の e2e、FakeKms の組み合わせ、S10 の道具)

Codex の 9 件(全部 major)は、確か 7、重複 2(L4-8 は J-3182、L4-9 は J-3187。どちらも M5L1 の持ち分)。重さは 5 件を下げた(L4-1、L4-4–L4-7)。major のままは L4-2 と L4-3(この CP で直した。作業者 L4)。L4-3 の HDR10 の部分(exit 0 だけでは足りない)は、クライアントが形式の不在で exit 2、提示の失敗で exit 1 を返すので、exit 0 が形式、swapchain、提示を含意し、残る穴は `last_waited` だけ。

| ID | Codex の重さ | 重さ | 判定 | 内容 | 直し(試験を先に) |
|---|---|---|---|---|---|
| L4-2 | major | major | 確か | 手順どおりの s10-lost(5 回目の `lost switch` の HDR の toggle)は、期待の `switches: &[]` と食い違っていつも FAIL。`check_dp2_in_hdr` を全区間にかけるので、切り替え後の SDR のカーソルプレーンも落とす | Lost 専用の `HdrSteps`(切り替えは `Done(Sdr)` の 1 回)、ログの時刻で「切り替えの途中のロスト」、HDR の検べはログの HDR の区間だけ(5.3)。**閉じた** |
| L4-3 | major | major | 確か | s10-wsi は scRGB を note に固定し(理由の J-2535 は J-3206 と食い違う)、未実行、exit 2、exit 1 でも通る。HDR10 は exit 0 が形式・swapchain・提示を含意するので、残る穴は `last_waited` だけ | 両方の swapchain を必須にし、`wsi-*.log` の `surface_format`、`swapchain images=`、`presented frames=` と `last_waited` を検べる。ready2 は note(5.4)。**閉じた** |
| L4-1 | major | minor(下げた) | 確か | 指紋が変わっても(比べられなくても)`s9_fingerprint_compare` は 0 で戻り、`passed` に入らないので、並べて打った次の実行が始まる。hygiene はグループの最後で、報告は FAIL にするので下げた | 後に回す。偽の `desktop-fingerprint.sh`(exit 1、2、基準なし)で赤。関数は status を返し、片付けの後に `passed` の条件に入れる |
| L4-4 | major | minor(下げた) | 確か | `check_dp2_in_hdr` は DP-2 のフレームが空でも、列がなくても通る。`HdrOutput` の合成を require しない。本題(プレーン、スキャンアウト)は捕まるので下げた | 後に回す。DP-2 の行なし、列なし、not-taken の 3 つで赤。DP-2 のフレームと列を必須にし、見せたカーソルはみな `composited:HdrOutput`。カーソルを見せる行だけ数 > 0 |
| L4-5 | major | minor(下げた) | 確か | commit sequences の新旧バッファが同じ pattern で、新旧の取り違えを区別できない。callback は別の commit。旧の release で attach は証され、安定の絵では原子性はもともと見えないので下げた | 後に回す。2 つ目を別の絵にし、紛らわしい 2 つの参照が離れていることを試験の中で assert。callback を同じ commit で求め、release と一緒に待つ |
| L4-6 | major | minor(下げた) | 確か | `nested_color_device_lost` は復旧の後の絵を見ない。計画 2.1 の 14 と 4.10 の判定は満たしており、画素はその外なので下げた | 後に回す。最初と各復旧の後に CPU 参照と ±1 の `expect_screen`。復旧後に新しい内容を commit し、callback と新しい絵を待つ。写しの木で復旧の pipeline を壊して赤 |
| L4-7 | major | minor(下げた) | 確か | 再生は mpv の前の start の印だけで数え、mpv の終了値を捨てる。目視が合格の条件なので下げた | 後に回す。start だけ、exit=1、end なしで赤。手伝いは `end exit=$status`、`check_played` は exit=0 と mpv のログの VO の行を require |
| L4-8 | major | major | 重複(J-3182) | J-3182 の書き手だけでは、`check_surfaces` は値を検べず、`check_shots` は 243 ± 1 と clip の sha256 を証さない | M5L1 の持ち分。その完了条件に、構造の検べ、画像の数の検べ、負の試験を入れるよう渡した。次のコミット(「M5b leftovers」)で閉じる |
| L4-9 | major | major | 重複(J-3187) | WSI のクライアントが `KOKEWM_BUILD_ID` を埋めないので、事前の検べを通らない。texels は有無だけ | M5L1 の持ち分(`option_env!` で起動の行に出し、texels を manifest に結ぶ)。次のコミットで閉じる |

### 3.5 2 回目の Codex の回(4 束とも。2026-10-22 の 16:48–16:55)

同じワークフローが、1 回目(12:39–12:42)の仕分けと直しの後に、4 束を同じ範囲(5c089bc)でもう一度 Codex に回した。どの回も 1 回目で終了コード 0(L1 は gpt-6.1-sol、fast、medium、158,303 tokens。L2 は 132,400、L3 は 204,569、L4 は 174,072)。Codex は 5c089bc だけを読み、stage 済みの直しとこの記録(git の外)は見ていない。`target/codex-review/cp-m5b-5/{L1,L2,L3,L4}.md` は 2 回目の答えで上書きされ、1 回目の答えは要点がこの記録の 3.1–3.4 に残るだけ。仕分けは束ごとに 2 回目の答えを 5c089bc で確かめた(読むだけ。J-3210 の数は python3)。ID は 1 回目と分けるため `L1b-1` の形(b は 2 回目)。

- **数**: 18 件(Codex の重さ critical 0、major 15、minor 3。L1b 3、L2b 1、L3b 4、L4b 10)。仕分けの後 major 6(どれも 1 回目と同じ所見で、閉じたか M5L1 の持ち分)、minor 12。**新しい確かな major はない**。
- **1 回目と同じ所見**: L1b-3 = L1-2、L2b-1 = L2-1、L3b-1 = L3-1(閉じた)、L3b-3 = L3-2(閉じた)、L4b-1 = L4-2(閉じた)、L4b-2 = L4-3(閉じた)、L4b-3 = L4-9 と L4b-4 = L4-8(M5L1)、L4b-6 = L4-6、L4b-7 = L4-5、L4b-8 = L4-4、L4b-9 = L4-1。
- **新しい所見**(どれも確か、minor、後に回す。6 章): L1b-1(立方体の間の HDR の窓の数え)、L1b-2(立方体の面の layer-shell の YCbCr。J-3062 の開いた項で、M5L2 が次のコミットで閉じる)、L3b-2(scRGB の模様で 1 を越える色の付いた patch がない)、L3b-4(LostUnproven の保持の確かめ)、L4b-5(FakeKms のキャプチャの行がフレームを要求しない)、L4b-10(s10-hygiene の抜け方が名で止める)。
- 2 回目の L2 の仕分けは L2b-1 を「新規」としたが、それは cp-m5b-0..4 との照らしで、この記録の 1 回目の L2-1 と同じ所見(`shows_past` が外接矩形から引く)なので、統合が重複と読んだ(J-3244)。

#### L1b(2 回目)

| ID | Codex | 判定 | 重さ | 指摘 | 確かめたこと | 直し |
|---|---|---|---|---|---|---|
| L1b-1 | major | 確か | **minor**(下げた) | 立方体の間、`HdrContent::shown_in` は隠しを止めるが、数えるのは `scene.windows`(今の群の窓。立方体の不透明な背景の後ろ)だけで、面が描く `scene.cube.faces[*].windows`(ほかの群)を見ない。見える隣の面の PQ の窓でキャプチャは Clip のまま。逆に、見えない面の今の群の HDR の窓でトーンマップ | 5c089bc の `hdr_content.rs:82-101`、`windows.rs`(`scene_at`、`drawn_windows`)、`cube.rs:405-432`(`shown_if(id, group)`)、`tone.rs:551-577`(`faces: Vec::new()`)で確かめた。J-3077 に「立方体の面の窓の数え漏れ(ほかの群の窓)は前からのまま」とあるが、開いた項にも持ち場にもない(M5L2 の patch は `shown_in` を変えない)。下げた理由: 立方体を開いている間だけの一時のことで、影響は HDR 出力のキャプチャだけ。外れ方も限られる(明部の切れか、SDR の白 243 対 255) | 後に回す。試験を先に(`app::capture::tests::tone` の L2): (a) 今の群は SDR、見える隣の面の群に PQ の窓 → ToneMapped。(b) PQ の窓は今の群だけで、その面が見えない姿勢 → hold の後に Clip。面の空の試験は面に窓を置く形に改める。直し: 立方体の間は面の窓を遮蔽なしで数え、layer はいつも数える。J-3077 と ADR-029 決定 25 の注を改める。直すまでは J-3062 の開いた項に足す |
| L1b-2 | major | 重複(J-3062 の開いた項。M5L2 が並行で直した) | **minor**(下げた) | 立方体の YUV の直しは窓だけで、Bottom と Background の layer-shell の NV12/P010 の panel は `PlaneElement` のまま。`TextureYuv` でない操作から外れ、立方体の間だけ黒になる | `cube.rs:71-91`、`:283-297` で確かめた。m5b-plan の頭の記録(J-3062)に「立方体の面の bottom と background の layer-shell の YCbCr の surface は描かれない」とある。`target/m5b/leftover/M5L2.patch` が layer-shell の根の素の層と、立方体の面の NV12 の背景の panel の L2/L3 を足している。下げた理由: 立方体の間だけで、YUV の dmabuf を直に渡す壁紙のクライアントは珍しく、閉じれば戻る | M5L2 の持ち分(次のコミット「M5b leftovers」で閉じる)。見直し手に渡したこと: Bottom と Background、NV12 と P010、立方体の前後の画素、係数と range だけを変えた commit で面が改まること(層の revision と適応の鍵を面の commit に入れる)。層を用意できないときの縮退(黒の fill と 1 回の記録)をはっきり決める |
| L1b-3 | major | 重複(1 回目の L1-2) | **minor**(下げた) | `assert_no_gap` は `saturating_sub` を使うので、重複や逆行の seq が `missed=0` になり、止まりの例外で通る(`[10,11,11,12]` と `stall(11)`、`[10,11,9,10]` と `stall(9)`) | 5c089bc の `screencast.rs:418-445` で確かめた。1 回目の L1-2(3.1。確か、minor、後に回す)と同じ。screencast.rs の 2 か所は `assert_frames` の pts の単調増加(462 行)で多くを拾い、`nested_xdp_gnome` の 2 か所は pts を見ない。根の原因が分からないことは J-3062 に既にある | 1 回目の L1-2 と同じ。試験を先に: 重複、逆行、止まりのない前向きの隙が落ちる L0 を赤にする。前向きの隙だけを止まりの例外に渡す(`checked_sub` で、0 以下はいつも隙)。4K60 の変えは「観測を足し、条件つきで許す」と記す |

- 重点項目(入口での 0、J-3057、J-3058、expo、starts、wobble、IME、C# の flake の直し)は Codex の評価に同意する(1 回目の仕分けと同じ)。

#### L2b(2 回目)

| ID | Codex の重さ | 仕分けの重さ | 判定 | 要点 | 根拠 | 直し |
|---|---|---|---|---|---|---|
| L2b-1 | major | **minor**(下げた) | 確か(1 回目の L2-1 と同じ所見。J-3244) | `shows_past` が窓の描く所を `bbox_with_popups` の外接矩形で測る。そのため離れた surface(親と離れた subsurface や popup)の間の空白が覆われずに残ると、各 surface が別々の不透明な SDR 窓に完全に覆われていても HDR の窓が見えると判定され、hold が終わらない(キャプチャの白が 243 のまま) | Smithay の `bbox_from_surface_tree` は `Rectangle::merge` で外接矩形を作るので、空白を含む。`opaque_rects` は空白を引けない。整数の座標でも起き、J-3075 が受け入れた丸めの誤差とは別物。下げた理由: 離れた surface と、空白を残す何枚もの覆いが要り、普通の構成では起きない。外接矩形の全体を覆えば clip に戻り、K2-1 の本線(1 枚の不透明な窓で覆う場合)は閉じている。誤りの向きは J-3075 と J-3076 の言う安全な側(トーンマップが長いだけで、誤った clip にはならない) | 1 回目の L2-1 と同じ(6 章)。試験を先に(L2 の `tone`)。PQ の窓に、親から離した subsurface を付け、それぞれを別の不透明な窓で覆う → hold の後に Clip(今は赤)。片方を一部露出させる → ToneMapped。実装は外接矩形の代わりに `drawn_rects`(`opaque_rects` と同じ形で view の `offset`+`dst` を集め、popup も置く)の集合から hidden を引く。J-3075 の (b) を改め、architecture.md も直す |
| (確認) | — | — | 閉じた | K1-1 と K3-1 の feedback の修正(scene.rs:1302 から render_state.rs:566 への ID の写し、dmabuf.rs:368 の `hand_over`) | Codex と同じ見立て。既存の object と後から要求した object の試験がある | なし |

#### L3b(2 回目)

| ID | Codex の重さ | 仕分けの重さ | 判定 | 指摘 | 根拠 | 直し |
|---|---|---|---|---|---|---|
| L3b-1 | major | major | 重複(1 回目の L3-1。J-3219 で直した) | J-3210 の二項の片側の確かめは「悪化の証拠なし」で通す規則で、3840 フレームずつでは許しの倍でも約半分の回が通る | 厳密に数えた。なし 0 なら 8 件から落ちる。許しの 2 倍(0.03→0.23 %)で通る見込みは 3840 で 0.577、15360 で 0.128。許しの線で通るのは 0.939。点の比べは測った率(0.09/0.02 %)でも 3840 で 32.6 %、15360 で 12.5 % 落ちる。非劣性(UCL95 ≦ 0.1 %)は約 33000 フレーム/設定で通る見込みがやっと半分 | **閉じた**(5.1)。新しい直しはしない。足すのは診断だけ(後に回す。6 章): 点の比べの結果と、塊ごとの過分散(分散/平均)を文に出す。J-3130 の原因が分かったら決め直す |
| L3b-3 | major | major | 重複(1 回目の L3-2。J-3224、J-3225 で直した。場合 2 は 6 章の「描いた後のロスト」) | キャプチャの中のロストの段は、要求がサーバに届く前に GPU を失わせ、古い世代で描かれていない | 5c089bc の 513–531 行: `capture_frame` の直後に `lose_by_ipc`、最初のフレームは Pending 以外なら通る、`hdr_tonemapped > 0` は `again` だけで満たされる | **閉じた**(5.2)。場合 2(古い世代で描いたが届けていない → `Failed(Unknown)`、二重の知らせなし)は 6 章のとおり次の直しの束で |
| L3b-2 | major | **minor**(下げた) | 確か(新規) | scRGB の模様で 1 を越えるのは灰色 4 だけで、ClampOnly の SDR では 1 に切った灰色と同じ白になり、per-channel の `min(1)` を見分けられない | Mesa の記述は ExtLinear+sRGB だけで headroom は 1 → ClampOnly(maxRGB の比の clamp)。[4,0.5,0.25] は比の clamp で約 [1,0.125,0.06]、per-channel では [1,0.5,0.25] で大きく違う。製品は正しく、kokeWM の中の比の clamp は goldens と L3 が見ているので minor | 後に回す(6 章)。試験を先に: L0 `the_reference_tells_a_clamp_to_one_from_the_scrgb_pattern`(正しい texel と min(1) をかけた texel で on_sdr が許しを越えて違う。いまは赤)→ `patch("above one, colored", [4.0,0.5,0.25,1.0])` を足して緑 → `ext_wsi_scrgb_pattern` を 1 回。模様は次のコミットで `testkit::wsi_pattern` に移る(M5L1。J-3187)ので、そこに足す |
| L3b-4 | major | **minor**(下げた) | 確か(明示の同期の release point を直接見る部分は J-3109 の開いた項と重複) | LostUnproven の確かめは `held() > 0` と、Smithay も持つ今のバッファの非解放だけで、GPU だけが持つバッファや保持の一部を捨てる誤りを見ていない | in_flight.rs の doc のとおり、今のバッファは Smithay が持つので `assert_shown_kept` はこの性質について何も確かめていない。PQ の shm は差し替えない。全部を捨てる退行は `> 0` で落ちるので minor | 後に回す(6 章)。試験を先に: A を読む古いフレームの fence を来ないものに替える → B を commit → A が GPU だけの保持で未解放なことを確かめ、`held()` を控える → LostUnproven → `held()` が等しく、A の release が teardown まで来ない。赤は写しで、保持を 1 つ捨てる変異で作る |

#### L4b(2 回目)

Codex の 10 件(major 7、minor 3)は、確か 8、重複 2(L4b-3 は J-3187、L4b-4 は J-3182。どちらも M5L1 の持ち分)。重さは 3 件を major から minor に下げた(L4b-5、L4b-6、L4b-7)。**新しい確かな major はない**。L4b-1 と L4b-2 は 1 回目の L4-2 と L4-3 と同じ所見で、stage 済みの作業木で閉じている(5.3、5.4)。

| ID | Codex の重さ | 重さ | 判定 | 内容 | 確かめたこと | 直し(試験を先に) |
|---|---|---|---|---|---|---|
| L4b-1 | major | major | 確か(1 回目の L4-2) | 手順どおりの s10-lost は 5 回目の `lost switch` で HDR → SDR に切り替わる。期待の `switches: &[]` と終わりの SDR の戻しに合わず、全区間の `check_dp2_in_hdr` で切り替え後の SDR のカーソルプレーンも落ちる | 5c089bc の `s10` の閉包が `in_hdr` を渡す(1323–1333、1642–1648)。手伝いは `hdr toggle &` の後 0.5 秒で注入。`row != Switch` で全区間を検べる。赤は `red/L4-2/` | **閉じた**(stage 済み、J-3230–J-3233。5.3)。新しい作業はなく、このコミットに入る |
| L4b-2 | major | major | 確か(1 回目の L4-3) | s10-wsi は scRGB を note にし(理由の J-2535 は J-3206 で解けた)、未実行、exit 2、exit 1 でも通る。HDR10 も exit 0 は `last_waited=true` を含まない | `needed=false` は note だけ(303–322)。クライアントは `last_waited=false` や `unsupported` でも 0 を返す | **閉じた**(J-3234–J-3236。5.4) |
| L4b-3 | major | major | 重複(J-3187。1 回目の L4-9) | WSI のクライアントが `KOKEWM_BUILD_ID` を埋めないので、事前の検べは手順どおりのビルドでも通らない。texels は有無だけ | クライアントのソースに `option_env!` がない。事前の検べは `[[ -f ]]` だけ | M5L1 の持ち分(次のコミットで閉じる) |
| L4b-4 | major | major | 重複(J-3182。1 回目の L4-8) | 書き手を足すだけでは数の門にならない。`debug surfaces` は空の答えでも note。`counted` が実行全体なので、plain の区間に session がなくても 0 で clip として通る。PNG の白 243 ±1 と clip の参照を見ない | `rfind(... exit == Some(0))` からすぐ note。`counted` は 1 回だけ数え、空の集合の和 0 が `!tone_mapped` に合う。PNG は読まない | M5L1 の持ち分(次のコミット)。完了条件の残り(各 shot の区間の session、素材ごとの採取、白 243 ±1 と sha256、負の fixture)は次のコミットの記録で照らす |
| L4b-5 | major | **minor**(下げた) | 確か(新規) | FakeKms の色の組のキャプチャはセッションを作り constraints を読むだけで、フレームを要求しない。6.3 の軸の clip とトーンマップの道は回らず、確かめるのはプレーンの抑えだけ | `start_capture` は `capture_output` と `capture_constraints` だけ。下げた理由: 6.3 の「見ること」はプレーンだけで、キャプチャの中身は `app::capture::tests::tone`(L2)、`device_lost::color` のトーンマップの段(L3)、`headless_color_budget`、s10-capture が見る | 後に回す(6 章)。キャプチャのある行で SDR、HDR、SDR に戻った後に各 1 フレームを要求し、`Ready`、clip の窓は `hdr_tonemapped` 0、PQ / scRGB / P010 は HDR で > 0、白が CPU 参照の ±1 内、Embedded はカーソルのタイルがあることを見る。写しの木でトーンマップを外して赤。J-3180 に注 |
| L4b-6 | major | **minor**(下げた) | 確か(1 回目の L4-6) | `nested_color_device_lost` は最初の表示も復旧の後も画面を読み戻さない | `plane_views == 2`、`told`、`is_dmabuf_released`、`expect_back` だけ | 1 回目の L4-6 と同じ(6 章) |
| L4b-7 | major | **minor**(下げた) | 確か(1 回目の L4-5) | commit sequences の新旧のバッファが同じ pattern | 2 回とも `PatternIn(Xrgb8888)` | 1 回目の L4-5 と同じ(6 章) |
| L4b-8 | minor | minor | 確か(1 回目の L4-4) | `check_dp2_in_hdr` は `HdrOutput` の合成を数えるだけで要らない。フレームなし、列なし、MisfitColor の合成でも通る | 空のフレームでは全部 0 で通る | 1 回目の L4-4 と同じ(6 章)。MisfitColor の赤を足す |
| L4b-9 | minor | minor | 確か(1 回目の L4-1) | 指紋が変わっても関数は 0 で戻り、`passed` に入らない | `return $status` がない | 1 回目の L4-1 と同じ(S10-1a/1b を続けて打つ前) |
| L4b-10 | minor | minor | 確か(新規) | S10 の SDR の行(s10-hygiene)の抜け方は `pkill -TERM -x kokewm`。m5b-s10 1.3 の 2 は「PID で止める。名で殺さない」 | `hdr=false ends=exit` で `ways_out` の最後の else に落ちる。K0 の分岐には `/proc/<pid>/exe` で確かめる形がある。軽い理由: 始めの検べで別の kokewm はなく、30 秒の見るだけの行 | 後に回す(6 章。S10-1a の前)。s10-hygiene の dry-run の `ways_out` に `pkill -x kokewm` がなく、確かめ付きの PID の行があることを試験で赤に。K0 と同じ `readlink /proc/$p/exe` の照らしの行を出す |

- Codex が穴なしと見たもの: ユーザーのセッションの検出(`find_desktop_vt`、`precheck_desktop_vt`)。入れ子の HDR の切り替えと HDR の出力のキャプチャを TTY の試験に任せること(頭の記録、J-2945)。仕分けも同意する。
- ユーザーに聞くこと: ない(4 束とも)。どの直しもユーザーの決めたことを変えない。

## 4. J-3210(A/B の取りこぼしの判定)の決め

規則(J-3210 の (d)): 「なし」の率 + 0.1 % の Binomial(n, p) で、「あり」の数以上が出る見込みが 5 % 未満なら落とす。4 つの束の仕分けがそれぞれ python3 で数えた。数は束の間でそろう(観測の水準の取り方で少し違う)。

- **落ちる境(n = 3840)**: なし 0 → あり ≥ 8、なし 1 → ≥ 10、なし 2 → ≥ 11、なし 3 → ≥ 12、なし 4 → ≥ 14、なし 5 → ≥ 15。前の点の比べでは、なし 0 → あり ≥ 4 で落ちた。
- **偽の失敗の率**(なしの数の揺れも模擬に入れた): 観測の水準(あり 3840 あたり 3.3–4、なし 1–1.5)で、二項の規則は 0.6–2.2 %(7 回で 1 回でも落ちる見込み 6 %)、点の比べは 23–39 %(7 回で 88 %)。あり の真の平均が 5(観測の最大)で、二項 6.4 %、点 56 %。「同じ木の 7 回のうち半分が落ちた」(J-3210)は点の比べの 40–56 % と合う。
- **許しの線**(あり = なし + 0.1 %)での落ちは、二項で 4.2–6.0 %(名目の 5 % に近い。なしの率を定数と見るぶん少し上ぶれ)、点の比べで約 54 %。点の比べは許しの 0.1 % を実際には 0 に近い許しとして扱っていた。
- **検出力**(本当の増え Δ に対して落とす率、n = 3840): Δ = 0.2 %(許しの 2 倍)で 41–42 %、0.3 % で 79–80 %、0.4 % で 95 %、0.5 % で 99 %。許しの 2 倍の率で通る見込みは 0.58。
- **数の照らし**: L0 の「5 of 3835: a third」は P(X ≥ 5 | 0.1 %) = 33.9 % で正しい。統合の回の「見込み 95.4 %」(あり 2/3838、なし 1/3840)も計算と合う。

選んだもの(judgment-log の J-3219):

1. **規則は保つ**。点の比べには戻さない: 測った率で 24–27 % の回が落ち、門が決まらない(統合での 2 回の落ちと合う)。2 標本の非劣性の確かめ(なしの揺れも入れる)は α の 0.8 ポイントしか得がなく、甘くなるだけ。製品の予測の余裕(J-2201)と許し(J-3121)は変えない。
2. **標本を 4 倍にする**(L3 の仕分け。L1、L2、L4 の仕分けは文書の直しだけを勧めたが、それでは 2.1 の 15 の門として許しの 2 倍を 4–6 割通す)。`MIN_FRAMES` を `color_budget.rs` から `testkit::color_ab` に移して 3600 → 14400(6.4 の「3600 以上」の内)、`SECTIONS` 4 → 16(34 秒の交互の塊のまま、各設定 8 塊、約 15360 フレーム)。15360 フレームで通る見込みは、許しの線 0.94、測った率 0.999、許しの 2 倍 0.13、倍(なし 0)0.06。回は約 6.8 分延び(約 9.5 分)、nextest の打ち切りはこの試験だけ 25 分(J-3221)。
3. **J-3210 の読みを改めた**(作業者 L3 の J-3220。変更の記録): 規則は「あり」の率が「なし」+ 0.1 % を越える 5 % の証拠でだけ落とし、差が許しの内であることは示さない。m5b-plan 6.4 の注、ADR-029 決定 44 の E3 の注、architecture.md、`e2e-tiers.sh`、L0 の doc も同じ読みに。
4. L4 の仕分けの「3840 フレームの閾の境の L0(7 は通り 8 は落ちる、なし 1 で 9 と 10)」は、標本が変わったので足さない。両方の半分を `MIN_FRAMES` で数え上げる L0 `the_rules_samples_catch_twice_the_allowance` が規則の検出力を固める。
5. 残る弱み: なしの率を確かな値として扱う。J-3130(encode の尾)で あり の真の平均が上がると偽の失敗が増える。そのときは、落ちたら 1 回だけ回し直す、または 2 標本の確かめを考える。見直しの時は J-3210 の「S10-1b の数が出たとき」と同じ。

### 4.1 2 回目の 4 つの仕分けの数(J-3247)

4 つの 2 回目の仕分けも、それぞれ python3 で正確に数え(両方の半分を数え上げ、なしの数の揺れも入れた)、どれも **二項の規則を保ち、標本は 4 倍(J-3219 のとおり)。点の比べには戻さない** とした。数は 4 章とそろう。

| n(各設定) | 落ちる境(なし 0 / 1 / 2 / 3 / 4 / 5) | 測った率(なし 1.25、あり 4 / 3840)で落ちる | 許しの線(0.03 % → 0.13 %)で落ちる | 許しの 2 倍(→ 0.23 %)で通る | 倍(なし 0、あり 0.2 %)で通る |
|---|---|---|---|---|---|
| 3840(前) | あり ≥ 8 / 10 / 11 / 12 / 14 / 15 | 二項 1.8 %、点 35.5 % | 二項 5.7 %、点 53.8 % | 二項 57.7 %、点 8.5 % | 二項 49.8 % |
| 15360(今) | あり ≥ 23 / 24 / 25 / 27 / 28 / 29 | 二項 0.6 %、点 16.2 % | 二項 6.1 %、点 48.0 % | 二項 12.8 %、点 0.6 % | 二項 6.3 % |

- (L4b の仕分けの表。L1b、L2b、L3b の仕分けの数も同じ水準: 許しの線で通る見込み 15360 で 93.9 %、測った率で落ちる見込み二項 0.2–0.7 %、点 9–33 %。)
- L2b の仕分けの検出力(n = 3840): 本当の増え 0.1 / 0.2 / 0.3 / 0.4 % を 6 / 41 / 79 / 95 % で捕まえる。1 回の門は 0.3 % 以上の増えだけを確かに捕まえる。4 倍の標本で許しの 2 倍の 87 % を落とす。
- L3b の仕分け: 非劣性の確かめ(UCL95 ≦ 0.1 %)は、測った増え 0.07 % で通る見込みが半分になるのに各設定約 33000 フレームが要り、門として回せない。手当ては J-3130 の原因を知ること(次のコミットの M5L1 が i915 の 1 ms の timeslice と読んだ)。周期的な encode の尾は二項が仮定する独立を崩すので、塊ごとの過分散(8 塊の取りこぼしの分散/平均)を診断に出すことを勧めた(6 章。J-3222 の塊ごとの数の行が材料)。
- 残る弱みは 4 章の 5 のとおり(なしを確かな値と見る。S10-1b の数が出たときに見直す)。ユーザーに聞くことはない(J-3121、J-3210、J-3219 はどれも出どころ A)。

## 5. 直し

### 5.1 L3-1(作業者 L3。`target/m5b/cp5-fix/L3.patch`。judgment-log 55.2)

- 二項の規則は変えない。`MIN_FRAMES` を `testkit::color_ab` に移して 14400 に、`headless_color_budget` の `SECTIONS` を 16 に(4 章)。`verdicts()` は `min_frames` を引数のまま取る(呼び手が `color_ab::MIN_FRAMES` を渡す。J-3223)。
- 試験(L0、`the_rules_samples_catch_twice_the_allowance`): 両方の半分の二項を `MIN_FRAMES` で数え上げて `verdicts()` を呼び、許しの 2 倍で通る見込み ≤ 0.2、許しの線で通る見込み ≥ 0.9 を求める。3600 では「twice the allowance passes 58.4 %」で落ちた(`red/L3-1/`)。14400 で緑(許しの 2 倍で 15 %、許しの線で 94 %)。
- `result.txt` に塊ごとの kokeWM の取りこぼしの数を記録の行で出す(判定でない。J-3222)。`.config/nextest.toml` に、この試験だけの上書き(`terminate-after = 25`)を GPU の試験の上書きの前に(J-3221)。
- 見直し手は受けた(直しなし)。python3 で見込みを数え直し、J-3220 と L0 と合うことを確かめた。

### 5.2 L3-2(作業者 L3。judgment-log 55.2)

- koke-gpu: 試験の口 `testing::loss_armed(device)`(`LossInjection::armed`: submit の拒みか段のロストがまだ撃たれていなければ真。模した idle の待ちは数えない。J-3227)。kokewm-core: `CaptureSessionInfo.waiting`(`#[cfg(test)]`。`CopySink::waiting_frames` の、どの出力のフレームもまだ運ばないフレームの数。J-3226)。どちらも赤を先に(L0 の注入の試験、L2 `an_output_frame_is_delivered_once_its_gpu_work_completes`)。
- 段の書き直し(`app/tty/gpu_tests/device_lost/color.rs`、J-3225): 頭が休むのを待ち、`Session::dispatch_until`(iteration の終わりなしの dispatch。何も描かない)でサーバがフレームを持ち `hdr_tonemapped` が 0 であることを見て、HDMI-A-2 と DP-4 の時計を `Session::hold_head` で止め、`inject_loss_at_submission(gpu, 1)` と `Session::redraw_head_in_full(DP2)`。`loss_armed` が偽になるまで回し、世代と `last_submitted` が変わらず、時計の続く失敗が DP-2 だけ 1 であることを確かめてから時計を戻す。作り直しの後、最初のフレームは終わりの事象が 1 回で `Ready`、`hdr_tonemapped` 1、`again` は `Ready` で 2、census は基準と合う。
- 元の段の赤(J-3228): 前の並びでは `lose_by_ipc` のときサーバが持つフレームは 0 だった(`red/L3-2/capture_stage_ordering.log`)。新しい段は 20 回の繰り返しで全部通った(ほかの頭を止めないと 10 回に 1 回 DP-4 の submit が先に拒まれた)。
- 仕分けとの違い(J-3224): 拒まれた submit は `capture::abandon` で答えずに ticket を落とし、`CopySink::device_lost` は答えが `Drawn` のものだけを落とすので、描かれなかったフレームは新しい装置のフレームに乗り直して `Ready`(ADR-010 決定 14、追記 M3 の 11)。仕分けの `Failed` は描いた後のロストの枝で、L2 `a_device_loss_fails_the_frames_drawn_on_it` が覆う。見直し手が確かめて受けた。
- 見直し手の判断(J-3229): 拒まれた DP-2 の submit がキャプチャのトーンマップのパスを運んだことの確かめは足さない(新しい試験の口が要り、軽い見直しの外)。

### 5.3 L4-2(作業者 L4。`target/m5b/cp5-fix/L4.patch`。judgment-log 55.3)

- s10-lost の期待は `HdrSteps { from_the_start: true, switches: &[Done(Sdr)], restore: &[] }`(L3 の `a_loss_at_each_failure_stage_with_color_windows_on_the_screens` と同じく、切り替えの途中のロストで切り替えは終わる。巻き戻しは許さない。J-3230)。
- 新しい報告の行「the loss during the HDR switch (kokewm's log)」(`check_loss_during_switch`): `color switch` が `gpu lost` より前、その `color switch done` が対応する `gpu recovered` より後(J-3231)。DP-2 の HDR の検べはログの HDR の区間だけ(`logged_hdr_periods`。J-3232)。
- 手伝いの `lost switch`(`scripts/tty-run.sh`)は 0.5 秒の固定の待ちでなく、kokewm.log に `color switch n=` が出てから注入する。5 秒で出なければ注入せず `lost N failed` の印(J-3233)。
- 赤は s10-lost の実行の写しで取った(「HDR switches: to SDR (expected none)」「color restore at the exit: none (expected ok)」「DP-2 in HDR over the whole run」。`red/L4-2/`)。写しの変種(ロストの前に終わった切り替え、巻き戻した切り替え、DP-2 が HDR の間のスキャンアウト)も落ちる。手伝いの試験も赤から。
- 見直し手は受けた(直しなし)。J-3233 は仕分けの直しの一覧を越えるが、0.5 秒の待ち(切り替え約 0.45 秒より長い)では J-3231 の検べがほとんどの実機の回を落とすので受けた。

### 5.4 L4-3(作業者 L4。judgment-log 55.3)

- s10-wsi は hdr10 と scrgb の両方に、exit 0、要求した形式と色空間の `surface_format` の行、`swapchain images=N`(N > 0)、`presented frames=1800 last_waited=true` を要る(`unsupported` は note で通す)。ready2 は TTY の実行に wire の記録がないので note(J-3234)。
- 1800 は報告の定数 `WSI_FRAMES` で、試験が `tty-run.sh` の `--frames 1800` とクライアントの 3 つの書式に照らす(J-3235)。実行のディレクトリの読み手は `wsi-*.log` も読む(`helper_logs` が接頭辞を取る。J-3236)。
- 赤: scrgb の未実行、exit 2(`missing`)、ログなし、提示 0、`last_waited=false`、組の不在の 6 つ(`red/L4-3/`、`red/L4-compile/`)。
- m5b-s10 2.2 の s10-wsi と s10-lost の行と、`tty-run.sh` の s10-wsi と s10-lost の案内を改めた。

### 5.5 統合で合わせたこと(judgment-log 55.4)

- L3 と L4 は別のファイルを変え(重なるのは judgment-log だけ)、どちらも衝突なしに当たった。仮の番号は 55 章に写した(L3 は J-3220–J-3228、L4 は J-3230–J-3238。見直し手の判断は統合が J-3229 と J-3239 に)。
- git の外の手順書(`target/m5b/s10/s10-1a.md` の scrgb を「記録だけ」とする所、`s10-1b.md` の `lost switch`)は、次のコミットの M5L1 の手順書の写しと合わせて直す(J-3241)。
- L4-8 と L4-9 は次のコミット(M5L1)で閉じる。そのときこの表の行に閉じたことを書く。
- **閉じた(2026-10-22、次のコミット「M5b leftovers」。judgment-log 56 章)**: L4-9(J-3187)は WSI のクライアントが `KOKEWM_BUILD_ID` を最初の行に出し、模様を自分で描く(texels のファイルは要らなくなった。J-3258、J-3259)。L4-8(J-3182)は `kokectl debug surfaces` の値を s10-mpv と s10-yuv が判定し(空の答えは落ちる)、s10-capture は撮りごとの `hdr_tonemapped_frames` を読む。統合で、撮りの区間に数を持つ session がない撮りを落とすようにした(J-3292)。PNG の白(243 ±1)は報告が読まず、S10 で目で見る(後に回す。6 章)。2 回目の L1b-2(立方体の面の YCbCr の panel)は M5L2 が閉じた(J-3282)。
- **止まった統合の続き**(J-3248): 1 回目の統合はこのコミットの e2e の門の途中で止まった(nextest が SIGTERM。落ちた試験はない)。止まった時の index は L3 と L4 の patch を 5c089bc に当てたものとバイトで同じ(judgment-log を除く。judgment-log と文書の番号の写しは未 stage で残っていた)ので、それを引き継いだ。index、未 stage の差分、`git status` は `target/m5b/cp5-integ/interrupted-*` に写した。写しの作業木 `target/wt-integ-s` と `target/wt-integ-w`(M6 までの 5 つのコミットの写し)は、写しのコミットを patch に残して消した。
- 2 回目の Codex の回の仕分け(3.5、J-3243–J-3247)はこの統合で記録に足した。直しの要る新しい major はなく、新しい minor は 6 章に足した。

## 6. 後に回すもの

| 項 | 何を | どこで |
|---|---|---|
| L1-1 | screencast の止まりの記録をフレームの受信時刻に結ぶ(L0 の赤を先に)。J-3062 の項を閉じる | 次の直しの束 |
| L1-2 | 重複と逆行の seq を止まりの例外で通さない(L0 の赤を先に) | 次の直しの束 |
| L1-3 | crossfade の L3 で old と new に別の値(NaN と 0.8)、適応のあり・なし、生の FP16 | 次の直しの束 |
| L2-1 | `shows_past` を surface の木の置かれた view ごとに(L2 の赤を先に)。J-3075 と K2-1 に注 | 次の直しの束 |
| L3-3 | 色のロストの L3 で画面を読み戻して golden と比べる。FP16 の既知の模様 | 次の直しの束か S10 の後 |
| L4-1 | 指紋が変わったら次の実行を止める | S10 の前の直し(S10-1a/1b を続けて打つ前) |
| L4-4 | `check_dp2_in_hdr` が DP-2 のフレームと列と `HdrOutput` の合成を要る | 次の直しの束 |
| L4-5 | commit sequences の新旧の絵を分け、callback を同じ commit で | 次の直しの束 |
| L4-6 | `nested_color_device_lost` で復旧の後の絵を CPU 参照と比べる | 次の直しの束 |
| L4-7 | 再生の mpv の終了値と VO の行 | 次の直しの束 |
| `headless_color_budget` の新しい長さ(L3) | 約 9.5 分の回と 25 分の打ち切りを `--tier full` で確かめる | この統合の門(55.4 の J-3249) |
| 描いた後のロスト(L3 の見直し手) | キャプチャを描いた後のロスト(`Failed` の枝)の L3 の段。拒まれた submit がトーンマップのパスを運んだことの確かめ | 次の直しの束(L2 `a_device_loss_fails_the_frames_drawn_on_it` が今は覆う) |
| s10-lost の巻き戻し(J-3230) | 実機の s10-lost で巻き戻しが出たら、正しい振る舞いと決めるか | S10-1b |
| L1b-1 | 立方体の間の HDR の窓の数え(面の窓を遮蔽なしで、layer はいつも)。直すまで J-3062 の開いた項 | 次の直しの束 |
| L3b-1 の診断 | `result.txt` に点の比べの結果と、塊ごとの過分散(分散/平均) | 次の直しの束 |
| L3b-2 | scRGB の模様に 1 を越える色の付いた patch(`[4.0,0.5,0.25,1.0]`)と、min(1) を見分ける L0 | 次の直しの束(`testkit::wsi_pattern`) |
| L3b-4 | LostUnproven で GPU だけが持つバッファの保持を確かめる L3 | 次の直しの束(J-3109 と合わせて) |
| L4b-5 | FakeKms の色の組のキャプチャでフレームを要求し、clip とトーンマップの道を見る | 次の直しの束 |
| L4b-10 | s10-hygiene の抜け方を確かめ付きの PID の行に | S10-1a の前の直し |
| L4-8 の残り | s10-capture の PNG の白(243 ±1)と clip の参照の sha256 を報告が読む | 次の直しの束(S10 では目で見る) |
| `lost switch` の遅い始まり(L4 の見直し手) | 5 秒を越えて切り替えが始まると `lost N failed` の後も DP-2 は SDR に替わり、もう一度打つと HDR に戻って報告は 2 回の切り替えで落ちる。待ちの後に知らせるか、DP-2 が HDR の間だけ `hdr off` で打ち直す | 次の直しの束 |

## 7. 門と記録

- 直しの作業者の赤: `target/m5b/cp5-fix/red/L3-1/`、`red/L3-2/`(`capture_stage_ordering.log`、`capture_waiting.log`、`injection_armed.log`)、`red/L4-2/red.txt`、`red/L4-3/red.txt`、`red/L4-compile/build.txt`。
- 作業者の門(作業木 `target/wt-m5b-cp5-fix-L3`、`-L4`。`target/m5b/cp5-fix/L3-logs/`、`L4-logs/`): L3 は `scripts/check.sh`(5064 本)、`check-gpu.sh --tier smoke -p koke-gpu -p kokewm-core -p kokewm`(GPU の試験 4020 本。1 回目の 1 本は既知の koke-gpu の時刻の flake `marked_sections_are_monotonic_and_within_the_submissions_span`(J-767、J-1559)で、回し直しで通った)、煙の e2e 25 本(新しい作業木で C# の方針を `check-cs.sh` で作った後)、`device_lost::color::*` の 20 回の繰り返し。L4 は `scripts/check.sh`(5066 本)、`check-cs.sh`、`check-gpu.sh --tier smoke -p kokewm`(25 本)、見直し手の `tty_report::` と `tty_run_script::` の 267 本。どの GPU の回の前後も指紋は `unchanged`。
- 統合の門(`target/m5b/cp5-integ/c1/`): judgment-log 55.4 の J-3249 と m5b-plan の頭の記録「CP-M5b-5 の直しの統合」に書いた。
- 改めた文書: この記録、m5b-plan(頭の記録、4.10 と 6.4 の注、5 章の CP-M5b-5 の行)、m5b-s10 2.2、ADR-021 の E2 の 4 の注、ADR-029 決定 44 の E3 の注、`docs/architecture.md`、judgment-log 55 章と数の行と変更の記録(J-3210)、handoff.md。
