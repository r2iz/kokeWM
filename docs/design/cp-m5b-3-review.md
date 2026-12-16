<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# CP-M5b-3 の Codex の見直しと直し(記録)

- ステータス: 記録(2026-10-22、CP-M5b-3 の直しの統合の時点。コミット「CP-M5b-3 fixes and decisions: exports refuse a zero side, the review's triage and decisions」)。M5b の波 3 の Codex の見直しの仕分け、この CP で決める項の決め、確かな major の直し(J3-1)の記録。
- 範囲: ブランチ `m3` の fe1acfd(M5b の波 3)。Codex は 3 つの束を読むだけで見た(どれも `56163de..fe1acfd` と周りのコードと記録): **J1**(D1: 色の decode と適応のシェーダと CPU の参照、`koke-render` の色の L3)、**J2**(D3 の残りの YUV の描画と、D2 の SDR のトーンマップの encode)、**J3**(D4 の FP16 と scRGB の形式、W7 の色の無効化、CP-M5b-2 の直し)。束を回した後に、波 4 の前の直し FX0(21c7430)が入った。仕分けは fe1acfd で読み、決めは 21c7430 の上で行った(4 章。FX0 で閉じた項はそう書いた)。
- 元の記録(どれも git の外。ここには要点と ID だけを書き、Codex の答えそのものは写さない): Codex の答え `target/codex-review/cp-m5b-3/{J1,J2,J3}.md`(と `.err`、`.exit`、`.pid`)、直しの作業者 J3 の patch とログと赤 `target/m5b/cp3-fix/`(`J3.patch`、`J3-logs/`、`red/J3-1/`)、統合の門 `target/m5b/wave4/integ1/`。
- 判断: `docs/design/judgment-log.md` の 50 章(J-2886–J-2906)。50.1 が直しの作業者 J3、50.2 がその見直し手、50.3 が仕分けと決め、50.4 が統合。
- 略: m5b-plan の略(`KC/`、`KCO/`、`KG/`、`KR/`、`CM`)と同じ。`J1-1` は束 J1 の 1 番目の指摘。判定と重さの言葉は M2 の記録(`docs/design/m2-codex-review.md` の 4 章)と同じ。

## 0. 要約

- **回した**: 3 つの束。どれも 1 回目で終了コード 0。Codex は読むだけで、ビルド、試験、スクリプト、GPU、ほかのモデルは何も動かしていない。stderr にあるのは MCP の接続の拒否と設定の警告、MCP のセッションの DELETE への HTTP 501 だけで、見直しの中身に関わらない。
- **指摘**: 11 件(Codex の重さ: critical 1、major 5、minor 5)。束ごとに J1 4、J2 3、J3 4。
- **仕分けの後**: critical 0、**major 3**、minor 8。判定は確か 5(J1-1、J1-4、J2-1、J2-2、J3-1)、重複 6(J1-2、J1-3、J2-3、J3-2、J3-3、J3-4)。下げたのは critical → major 1 件(J3-1)、major → minor 3 件(J1-1、J1-2、J3-3)。仕分けの後の major は J3-1、J3-2、J3-4。
- **確かな major で新しいもの**(1 件。**閉じた**。5 章): **J3-1**(公開の `GpuDevice::export_filled_ycbcr` と共通の書き出しが寸法 0 を断らず、`vkCreateImage` に幅か高さ 0 を渡す。VUID-VkImageCreateInfo-extent-00944、-00945。ADR-014 決定 3 の不変条件。製品の呼び手は 16 × 16 の固定で、クライアントからは届かない)。
- **重複の major**(2 件): **J3-2**(広告済みの FP16 のタグなしの描画が素の `texture.frag` を通り、NaN と ±Inf がシーンに入ってぼかしで広がる。J-2835 と重なるが、タグなしの道は J-2835 の渡し先(D1 の decode か W1)では閉じない。**開いたまま**、CP-M5b-4 の前に直す。J-2901)、**J3-4**(起動の確かめの期限 250 ms。**FX0 で閉じた**: ユーザーの採った推奨で `Timeout` は広告しないだけ、期限 1 秒。J-2859、J-2860)。
- **この CP で決めたもの**(4 章): I1-1 / J-2796 は保ち I1-1 を直しなしで閉じる(J-2895)。I1-3 は FX0 の決めのまま、`Timeout` の後に `device_wait_idle` を呼ばない明示の操作は今は入れない(J-2896)。J-2771 / J-2779 の PQ の漏れの許容は大きさを保ち、J1-1 の直し(チャネルごとの誤差の上限)を次の直しの束で入れる(J-2897)。J-2772 を保つ(J-2898)。J-2790 / J-2802 の ±4 コード 2 % を保ち、範囲を縁に限る J2-1 の直しを次の直しの束で(J-2899)。YCbCr の書き出しの `TRANSFER_DST` を受け、YUV の広告の前提と ADR-029 決定 30 と J-2782 に書いた(J-2900)。3 つの束の決めの案は 3 つの項で食い違い、統合が決めた(J-2894)。
- **ユーザーに聞くこと**: ない。どの決めもユーザーの決めたことを変えない(goal の下の推奨の採用。出どころ A)。FX0 のユーザーの採った推奨(J-2859)は J3 の束の案(期限 2 秒、`Timeout` は致命のまま)より先。

## 1. 束の記録

| 束 | 中身(範囲) | モデル | tokens | Codex の重さ(critical / major / minor) | 仕分けの後 | 判定(確か / 推測 / 取り下げ / 重複) |
|---|---|---|---|---|---|---|
| J1 | 56163de..fe1acfd の D1(`KR/shaders/decode.glsl`、`tonemap.glsl`、`texture_color.frag` などの 4 つの変種、`KR/ops.rs` の `TextureColor`、koke-color の CPU の参照、`KR/tests/gpu_tests/color.rs`) | gpt-6.1-sol、medium、fast(約 3.5 分) | 143,756 | 0 / 2 / 2 | 0 / 0 / 4 | 2 / 0 / 0 / 2 |
| J2 | 同じ範囲の D3 の残り(YUV の描画、`KR/ycbcr_check.rs`、`KR/tests/gpu_tests/yuv.rs`、`KG` の満たし)と D2(`encode.frag` の選びの語 2) | gpt-6.1-sol、medium | 196,858 | 0 / 0 / 3 | 0 / 0 / 3 | 2 / 0 / 0 / 1 |
| J3 | 同じ範囲の D4(FP16 と scRGB の形式)、W7(色の revision と epoch)、CP-M5b-2 の直し(I2-1、I4-01、MIN) | gpt-6.1-sol、medium、fast | 166,360 | 1 / 3 / 0 | 0 / 3 / 1 | 1 / 0 / 0 / 3 |

- J1 の仕分けでは、引かれた行を fe1acfd の `git show` で全部読み、数は python3 で確かめた。PQ の漏れは、D1 の patch の xorshift と PQ の decode、BT.2020 と BT.709 の行列、FP16 の偶数丸めを写した模型で数えた。この模型は「2 コードを越えるチャネルは 6144 のうち 484」を出し、J-2771 の実測の約 500 と合う。
- J2 の期限の決めの根拠には、`target/e2e-artifacts` の kokewm.log 138 本にある起動の確かめの全体の時間を使った(36 組で 81–127 ms、中央値 112 ms)。
- 重点項目(J2: P010 の 65535/65472、chroma のアフィンと y_invert、1 BO の多面の import、`TRANSFER_DST`、Sdr と Pq のバイトの一致。J3: I2-1、I4-01、MIN、W7)に新しい指摘はない。I4-01 の activate と resume は I4-02(FX0 で閉じた)、W7 の古い色の画素の L3 は W1 の開いた項(波 4 の W12 が入れた)。

## 2. 仕分けの規則

- どの指摘も、Codex が引いた行を fe1acfd のコード(`git show fe1acfd:<path>`)と記録(ADR-029、ADR-014、m5b-plan、頭の記録、judgment-log 45–48 章、cp-m5b-0/1/2-review)で読んで確かめた。仕分けではビルドも試験も回していない(数は python3 の模型と e2e のログ)。
- 重さは cp-m5b-2-review 2 章と同じ物差し: 製品が正しく試験や記録の覆いだけが弱いものは minor。決めた不変条件を破るもの(J3-1: ADR-014 決定 3)と、普通の構成で誤った振る舞いが見えるもの(J3-2: 広告済みの FP16 のクライアントの非有限の値)は major。
- 重複は cp-m5b-2-review 6 章、m5b-plan の頭の記録の開いた項(波 3 の「CP-M5b-3 で見る」と W の開いた項)、judgment-log 48 章と照らした。仕分けの後に入った FX0(49 章)で閉じた項は、4 章と 6 章で「FX0 で閉じた」とした(J1-3 = I2-2、J3-4 = 期限)。
- 直しはどれも試験を先に書く。ユーザーが自分で決めたことを変える直しはない。

## 3. 仕分けの表

### 3.1 J1(D1: 色の decode と適応のシェーダと CPU の参照)

Codex の重さは critical 0 / major 2 / minor 2 で、仕分けの後は 0 / 0 / 4。判定は確か 2(J1-1、J1-4)、重複 2(J1-2 は J-2823 と J-2835、J1-3 は I2-2)。major の 2 件はどちらも試験の覆いの弱さなので、minor に下げた。

| ID | Codex | 仕分け | 判定 | 要点 | 根拠(確かめたこと) | 直し(先に試験) |
|---|---|---|---|---|---|---|
| J1-1 | major | minor(下げた) | 確か(直しの案は採らない) | PQ の例外の許容が画素の最も明るいチャネルの光に比例する。赤 10000 cd/m² の画素では、黒の青に 10 cd/m²(約 307 コード)が出ても通る | 2.2/2048×10000 = 10.74 cd/m²、10 cd/m² はコード 306.6。期待が 10000 の画素は実際にある(適応なしの PQ の行 1)。ただし模型では正しい FP16 の漏れが最大 4.56 cd/m²(緑 9281 cd/m² の赤チャネル)なので、Codex の案の上限 1 cd/m² は正しい描画を落とす。漏れは誤差の上限 2.2·2^-11·\|M709→2020\|·\|lin709\| の 0.82 倍の内に収まる。今の許容は赤から青への漏れで約 18 倍緩い。製品は正しく、弱いのは試験だけ | 判定を純粋な関数にし、許容をチャネルごとの誤差の上限 + コード 1 つ分に替える。単体の試験は (a) 赤 1023 で青に +10 cd/m² を拒む(今は通るので赤)、(b) 模型の行 2 の x=2 の組を受ける、の 2 本。ADR-029 決定 12 と m5b-tables 4.6.6 の「約 1 cd/m²、最大 0.31」に、混ざった色では 4.6 cd/m²(理論上約 8)と注を足す。次の直しの束(J-2897) |
| J1-2 | major | minor(下げた) | 重複(J-2823 と J-2835) | 「windows_scrgb (FP16)」のケースは UNORM8 のテクスチャを描いていて、負、1 越え、NaN、±∞、微小な α が decode に届かない | どのケースも `ShmFormat::Argb8888` で上げている。half_float.rs は texture.frag の道。GLSL と koke-color の定義域の規則は一致しており、f32 も溢れない(最大 2.5e26)。製品の欠陥は見つからない | J-2823 と J-2835 として、本物の FP16 のテクスチャに `decoded` を付けた L3 を書く(Codex の刺激、α の ±∞ と 0、3 つの α の形、適応あり・なし)。赤は写しの木で負の値を 0 に切る壊し。名の紛らわしいケースは直す。J3-3 と同じ直し |
| J1-3 | minor | minor | 重複(I2-2) | untagged の FP16 を `decoded` に渡すと色の道に進み、素通しの契約が破れる(65504 → 32752) | `is_identity` は UNORM を求め、`untagged` とは別の判定。fe1acfd の製品の道にはない(W1 の前) | **FX0 で閉じた**(I2-2。J-2872: `SurfaceDecode::apply` は素通し、`TextureColor::is_blend_space` はタグなしの decode を blend 空間と数える) |
| J1-4 | minor | minor | 確か | decode と適応を 1 つにまとめた道は中間の ±65504 の clamp を持たず、届く FP16 の入力では色相が CPU と変わる(J-2765 の「届かない」は誤り) | FP16 では届く: electrical で signal/α > 65504、または s > 1 の gamma 系の大きな E。UNORM では届かない。層の道とも食い違う | 本当の decode のときだけ、適応の前に線形の ±65504^2.2 で clamp する。区別は今 0 の `levels.w` に「decode の範囲(0 はなし)」を置く。m5b-tables 4.5.6.1、ADR-029 決定 24 の注、J-2765 を改める。L3 は J1-2 の FP16 の試験に足す。次の直しの束 |

### 3.2 J2(YUV の描画(D3 の残り)と SDR のトーンマップの encode(D2))

Codex は critical 0、major 0、minor 3。仕分けの後も minor 3 で、重さは変えていない。判定は確か 2、重複 1。

| ID | Codex の重さ | 判定 | 仕分けの重さ | 根拠 | 直しと時期 |
|---|---|---|---|---|---|
| J2-1 | minor | 確か | minor | `KR/tests/gpu_tests/yuv.rs` の `within()` は、主の許容(2)を超えた画素を位置を見ずに `edges` に数える。doc comment は「chroma の縁」と書いているが、実装は縁に限っていない。20/1152 = 1.74 % なので、平坦な所のまばらな +4 も (2, 4, 0.02) を通る。試験の強さの穴で、製品の誤りではない | 次の直しの束(試験だけ)。先に赤として比べの関数の単体の試験を足す: 平坦な所の数画素の +4 は落ち、縁の中だけなら通る。縁は参照の画像の 3×3 の近所の最大差(10 ビットで 512 コードほど)から決め、比べの結果からは決めない。±4 / 2 % は保つ(J-2899) |
| J2-2 | minor | 確か | minor | `YcbcrPicture::new` は長さを u32 の積で調べる。131072² も 65536² も u32 では 0 にラップする。session の profile は overflow-checks = true なので panic し、release では空の plane の `Some` が返る。公開の型の doc の約束に反する。クライアントからは届かない | 次の直しの束。先に赤(上の入力が `None` になる試験)。usize と `checked_mul` で長さを出し、`sample()` の添字も usize で計算する |
| J2-3 | minor(既知) | 重複(cp-m5b-2-review 6 章の I1-1、J-2853) | minor | RGB10 の確かめは copy で読み戻すので、view の形式と swizzle を通らない。コードの読みは正しい | この CP の決め(4 章の I1-1)で閉じた: 描かない(J-2895) |

### 3.3 J3(FP16 と scRGB の形式(D4)、色の無効化(W7)、CP-M5b-2 の直し)

Codex の重さは critical 1、major 3。仕分けの後は major 3、minor 1。判定は確か 1、重複 3。

| ID | Codex | 仕分け | 判定 | 要点 | 場所 | 直し(試験を先に) |
|---|---|---|---|---|---|---|
| J3-1 | critical | **major**(下げた) | 確か(新しい) | `export_filled_ycbcr` と共通の `export()` が寸法 0 を断らない。0 は偶数の検査を通り、`exportable()` は上限しか見ないので、幅か高さ 0 の `vkCreateImage` に進む(VUID-VkImageCreateInfo-extent-00944/00945)。`image.rs:243` と `dmabuf.rs:403` は 0 を断っており、書き出しだけが抜けている。製品の呼び手は 16 × 16 の固定なので、クライアントからは届かない。ADR-014 決定 3 の不変条件を破るので major | `KG/device/export.rs:147-155`、`:235`、`KG/device.rs:670` | **閉じた**(作業者 J3。5 章) |
| J3-2 | major | major | 重複(J-2835、m5b-plan の W の開いた項)。範囲は新しい | 広告済みの FP16 のタグなしの描画は `BLEND_SPACE` → 素の texture.frag を通るので、NaN と ±Inf がシーンに入り、ぼかしで広がる。ADR-029 決定 6 の「非有限は入口で 0」はタグなしの入口で成り立たない。J-2835 の渡し先(D1 の decode か W1)では、タグなしの道が残る | `KC/vk_smithay/formats.rs:212`、`frame_ops.rs:329`、`KR/shaders/texture.frag:22` | CP-M5b-4 の前(J-2901)。L3: R、G、B、α の NaN と ±Inf を 1 つずつ、正常な背景の上に描き、FP16 のシーンが有限で `sanitized()` の参照と合うこと、ぼかしで核の外が正常なことを見る(tagged の windows_scrgb も同じ表に)→ texture.frag で `isnan`/`isinf` の成分を 0 に(SPIR-V を作り直し、bounded の L3)→ J-2835、決定 6、J-2755 の「byte for byte」の注を改める |
| J3-3 | major | **minor**(下げた) | 重複(J-2823、m5b-plan の W の開いた項) | FP16 の範囲の外の値を実の scRGB / ext_linear の GPU decode に通す試験がない。color.rs の windows_scrgb は 8 ビットの upload だけ。タグのある FP16 は W1 まで製品の道に乗らず、弱いのは試験の覆いだけ | `KR/tests/gpu_tests/color.rs:145`、`:199`、`KG/tests/gpu_tests/half_float.rs:21`、`KR/tests/gpu_tests/half_float.rs:91` | J1-2 と同じ直し。FP16 dmabuf の刺激を `TextureColor::decoded` で描く L3(直接と層の両方で、FP16 のシーンも読み戻す。赤は decode の前に clamp する変異)。波 4 の W1 もこの L3 を入れていない(m5b-plan の頭の記録「M5b の波 4 の統合」の開いた項)。`extended_target_volume` はこの L3 まで偽 |
| J3-4 | major | major | 重複(J-2712、J-2836、J-2856) | 起動と作り直しの確かめが GPU の待ちに 250 ms しか待たず、GPU が混んでいると `Timeout` → 開くのに失敗する。作り直しの失敗はセッションの終わり | `KC/app/render_device.rs:32`、`:111-112`、`KG/device/capabilities.rs:439-474` | **FX0 で閉じた**(ユーザーの採った推奨。J-2859、J-2860: `Timeout` は広告しないだけ、期限 1 秒)。束の案(2 秒、`Timeout` は致命のまま)は採らない(J-2896) |

## 4. この CP で決めたもの

3 つの束は「CP-M5b-3 で決める項」にそれぞれ案を出し、3 つの項で食い違った(I1-1、I1-3、J-2771)。統合が 21c7430(FX0 の後)の木で決めた。決めの規則: FX0 でユーザーが採った推奨(J-2859)が束の案より先、残りは確かめた事実と多数の案、退けた案は理由とともに書く(J-2894)。

| 項目 | J1 の案 | J2 の案 | J3 の案 | 決め | 根拠 | 変えるとき |
|---|---|---|---|---|---|---|
| I1-1 / J-2796 / J-2853: RGB10 も描いて比べるか | 描かない | 描いて比べる(J-2796 を改める) | 描かない | **描かない**(J-2796 を保ち、I1-1 と J2-3 を直しなしで閉じる。J-2895)。RGB10 と FP16 の起動の確かめは、書いて copy で読み戻す比べのまま | kokeWM は Arc と Vulkan だけ(固定の条件)なので、ドライバは ANV に限られる。copy は製品の Sampled の import の layout、tiling、圧縮を通るので、修飾子ごとの import の誤りは見つかる。X の形式の α=1 は koke-gpu 自身の view の swizzle で、装置のメモリに依らない。sample の正しさは L3 が見ている(RGB10 は `rgb10_client_buffers_sample_their_codes_all_modifiers` で A770 の全部の修飾子、FP16 は koke-gpu の half_float の完全一致)。J-2796 の見直しの条件(「decode の要る RGB の形式」)に FP16 は当たらない(タグなしは恒等で、確かめに decode は要らない)。J2 の「決定 30 の目的はその装置と Mesa の版で広告する道が動くこと」は正しいが、ANV の view の誤りは A770 の L3 が見る道と同じで、描くと起動の GPU の仕事と最悪の遅れ(J-2864)が増える | 別の世代の Arc か KMD(xe)を支えるとき、または L3 の sample と copy が食い違ったとき |
| I1-3: 期限と後始末(J-2559、J-2712、J-2836、J-2856) | 1 秒。明示の操作は次の直しの束 | 待ちごとに 1 秒、最初の `Timeout` か `DeviceLost` の後は残りを打ち切る、明示の操作は今は入れない | 2 秒、`Timeout` は致命のまま、明示の操作は E3 か S10 の後 | **FX0 の決めのまま**(`Timeout` は広告しないだけ、期限は各 GPU の待ちに 1 秒。J-2859、J-2860)。`Timeout` の後に `device_wait_idle` を呼ばない明示の操作は**今は入れない**(J-2896) | 期限の目的は止まった GPU で起動が止まらないことで、その上限はもともと i915/xe の hangcheck にある。FX0 の後は `Timeout` が起動の失敗でないので、`device_wait_idle` は失敗の後始末でなく、確かめの終わりの待ちになる。J3 の「2 秒、致命」は FX0 の前の木で書いた案で、ユーザーの採った推奨と食い違う。J2 の doc の言い(「段ごと」→「待ちごと」)は FX0 が `app::render_device` の doc で直した。J2 の「最初の `Timeout` の後に打ち切る」は最悪の起動の遅れ(J-2864。今は約 7 秒)の直しの 1 つで、J-2861 と J-2864 の見直しで一緒に決める | E3 か S10 で確かめの時間を測ったとき、J-2861 か J-2864 を見直すとき |
| J-2771 / J-2779: PQ の漏れの許容 | チャネルごとの誤差の上限に締める(J1-1) | 保つ | 保つ(任意で許容に頼るチャネルの数に上限) | **許容の大きさは保ち、形を締める**: J1-1 の直し(許容をチャネルごとの誤差の上限 steps·2.2·2^-11·\|M709→2020\|·\|lin709\| + コード 1 つ分に。層の道は 2 段のまま)と、許容に頼るチャネルの数の上限の assert(J3 の任意の締め)を次の直しの束で入れる。決定 12 と m5b-tables 4.6.6 の数をそのとき直す(J-2897) | J2 と J3 の計算(1000 cd/m² の HDR10 の目標で許容の上限は直接 1.07 cd/m²、層 2.15 cd/m²。2 つの FP16 の道の差の上限は約 1.49·2^-11·L)は、許容の大きさが決定 12 と同じ仕組みの大きさだと示す。J1 の模型は、明るいチャネルの光で暗いチャネルを測るので赤から青で約 18 倍緩いこと、正しい漏れが混ざった色で 4.56 cd/m² に届くこと(決定 12 の「約 1」を越える)を示す。どれも製品は正しく、弱いのは試験の形だけ。Codex の案の上限 1 cd/m² は正しい描画を落とすので採らない | S10 で漏れが見えたとき |
| J-2772: 恒等の push の α=0 の texel | 保つ | 保つ | 保つ | **保つ**(J-2898)。α=0 の texel を透明の黒にして比べる | ADR-029 決定 9 の仕様(decode は α=0 を透明の黒にする)で、誤差を隠す許容ではない。そのほかは `Tolerance::BLENDED`(±1 を 0.5 % まで)。J1-3 の直し(FX0 の I2-2)の後も、置き換えは色の道を強いるケースだけ | — |
| J-2790 / J-2802: 10 ビットの線形の縁の ±4 を 2 % まで | 受ける | 値は保ち、範囲を縁に限る(J2-1) | ±4 / 2 % を凍り、m5b-plan 2.1 の 8 を改める | **±4 コード 2 % を保ち、範囲を縁に限る**(J2-1 の直しを次の直しの束で。そのとき m5b-plan 2.1 の 8 の文を測った値と理由で改める。J-2899) | 測った最大は 3 コード(P010 の 1.5 倍で 1152 画素のうち 15 画素、1.3 %)。Intel の sub-texel の重みは 8 ビット(1/512 texel のずれ)なので、10 ビットの傾き(Y 約 850、chroma 約 700 コード/texel)から 2–3 コードが出る。±4 の 10 ビットは 8 ビットの 1 コード。1:1 の描画は計画の ±2 を全部の画素で保つ。弱いのは値でなく、縁でない画素にも当てていること | 別の装置で subTexelPrecisionBits が違うとき |
| YCbCr の書き出しの `TRANSFER_DST`(D3R の見直し手、J-2782) | 保つ | 今のまま受ける | 受け、J-2782 と決定 30 に 1 行 | **受ける**(J-2900)。「YUV の広告には書き出しの `TRANSFER_DST` が前提」と J-2782 と ADR-029 決定 30 の注に書いた | `ImportShape::fill_of` が `TRANSFER_DST` を足すのは満たす用の import と書き出しだけで、クライアントの import は `SAMPLED` のまま(`ImportShape::of`、J-2565)。DRM の修飾子の image は layout を修飾子が決めるので、usage を足してもクライアントの buffer の読み方は変わらない。ANV の YUV の修飾子は全部 `TRANSFER_DST` を持つ(Y0a)。持たない装置では書き出しが `Unsupported` になり、YUV を広告しないだけ(安全な側) | 別の装置でその理由で `Unsupported` になったとき(INFO に理由を出すとよい) |

## 5. 直し

### 5.1 J3-1(作業者 J3。`target/m5b/cp3-fix/J3.patch`。judgment-log 50.1、50.2)

- `KG/device/export.rs` の `export()` は、`export_shape` の直後、4:2:0 の偶数の検査と `exportable()` の照会の前で、幅か高さが 0 なら `ExportError::Unsupported` を返す。`GpuDevice::export_filled_ycbcr`(`export_filled` から)、`testing::export_dmabuf`、起動の確かめ(`KG/device/capabilities.rs`)のどれも、`vkCreateImage` の前に断る。`image.rs` と `dmabuf.rs` の入口の 0 の検査と同じ形(J-2886、J-2887)。
- 試験(L3、`crates/koke-gpu/tests/gpu_tests/client_formats.rs` の `filled_yuv_exports_refuse_what_they_cannot_fill`): NV12 と P010 の LINEAR の (0, 2)、(2, 0)、(0, 0)(plane は空)が `Unsupported`。RGB の `testing::export_dmabuf`(ARGB8888 LINEAR、(0, 16))の panic の文が `Unsupported` の Display の文で終わる(`catch_unwind`。同じ試験の中なので `env.finish()` の validation の門を通る。J-2888)。赤: 直しの前は NV12 (0, 2) が `Err(Gpu(OutOfMemory { category: ImportedDmabuf }))`(ANV が `vkCreateImage` を誤りで返し、割り当ての誤りに写った。`red/J3-1/`)。
- 文書: doc comment(`GpuDevice::export_filled_ycbcr` の「(even, nonzero)」、`device::export`、`testing::export_dmabuf` の `# Panics`)、`docs/architecture.md` の D3R の段、J-2782(「0 と奇数の寸法」。変更の記録)。ADR-014 は直さない(D3R の満たしの段は断る形を挙げない)。
- 見直し手は受けた(直しなし。J-2889)。

## 6. 後に回すもの

- 注(2026-10-22、CP-M5b-3 の次の直しの束の作業者 FB1。judgment-log 52.1、m5b-plan の頭の追記): J3-2、J1-1、J1-2 / J3-3、J1-4、J2-1、J2-2 を試験から直した(統合の前)。J1-1 の 1 段は review の `2.2·2^-11` でなく FP16 の 1 ulp `2.2·2^-10`(Vulkan の RTE か RTZ。半段の上限は層を通る 2 つの L3 で正しい描画を落とした。J-3019)。`extended_target_volume` を出す(J-3027)。

| 項 | 何を | どこで |
|---|---|---|
| J3-2 | タグなしの FP16 の非有限の値を texture.frag で 0 に(L3 の赤を先に、SPIR-V の作り直しと bounded の L3)。J-2835、決定 6、J-2755 の注を改める | **CP-M5b-4 の前**(確かな major。J-2901) |
| J1-1 | PQ の漏れの許容をチャネルごとの誤差の上限に、許容に頼るチャネルの数に上限(単体の試験の赤を先に)。決定 12 と m5b-tables 4.6.6 の数 | 次の直しの束(CP-M5b-4 の前。J-2897) |
| J1-2 / J3-3 | 本物の FP16 のテクスチャの decode の L3(範囲の外、非有限、α の形、直接と層)。J-2823 と J-2835。`extended_target_volume` はこの L3 まで偽 | 次の直しの束(J3-2 と同じ L3 の表に) |
| J1-4 | 本当の decode のときだけ適応の前に ±65504^2.2 で clamp(`levels.w`)。m5b-tables 4.5.6.1、決定 24、J-2765 を改める | 次の直しの束 |
| J2-1 | 10 ビットの線形の縁の許容を縁に限る(比べの関数の単体の試験の赤を先に)。m5b-plan 2.1 の 8 を改める | 次の直しの束(J-2899) |
| J2-2 | `YcbcrPicture::new` の長さを usize と `checked_mul` で(赤を先に) | 次の直しの束 |
| I1-3 の明示の操作 | `Timeout` の後に `device_wait_idle` を呼ばない操作、最初の `Timeout` の後の打ち切り | J-2861 と J-2864 の見直し、E3 か S10 の測りの後(J-2896) |
| J1-3、J3-4 | — | FX0 で閉じた(J-2872、J-2859、J-2860) |
| I1-1、J2-3 | — | 閉じた(描かない。J-2895) |

## 7. 門と記録

- 直しの作業者の赤: `target/m5b/cp3-fix/red/J3-1/filled_yuv_exports_refuse_what_they_cannot_fill.log`(`Gpu(OutOfMemory { category: ImportedDmabuf })`)。
- 作業者の門(作業木 `target/wt-m5b-cp3-fix-J3`、`target/m5b/cp3-fix/J3-logs/`): `scripts/check.sh`(試験 4934 本、失敗 0、無視 17)、`scripts/check-cs.sh`、`scripts/check-gpu.sh -p koke-gpu --no-fail-fast`(307 本が通り 3 skip)、煙の e2e 22 本。どの GPU の回も前の指紋をとり、比べは `unchanged`(後の指紋のファイルは残していない。見直し手の所見)。
- 統合の門(`target/m5b/wave4/integ1/`): judgment-log 50.4 と m5b-plan の頭の記録「CP-M5b-3 と直しの統合」に書いた。
- 改めた文書: この記録、m5b-plan(頭の記録、5 章の CP-M5b-3 の行)、ADR-029(頭書きの注、決定 30 の注)、`docs/adr/README.md`、`docs/architecture.md`(J3)、judgment-log 50 章と数の行と変更の記録(J-2782)、handoff.md。
