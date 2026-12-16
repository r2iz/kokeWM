# M4 T1: 文字の組のスパイクの結果(cosmic-text 0.19.0)

- 日付: 2026-10-10。場所: `target/m4/text-spike/`(使い捨ての木。自分の `Cargo.lock`、`--offline`、`[workspace]` を持つ)。製品の木は変えていない。m4-plan 3 の 31 は記録を `docs/research/evidence/m4-text/` に置くと決めているので、そちらへの写しは呼び手に任せる。
- 環境: rustc 1.98.1、release、A770 の機械(CPU だけ)、`LANG=ja_JP.UTF-8`。フォントはシステムのもの(fontdb の fontconfig の feature で 2524 face を読んだ)。
- 依存: `cosmic-text = 0.19.0`(`std`、`swash`、`fontconfig`)、`png 0.18.1`、`unicode-script 0.5.8`(自前の `Fallback` を書くのに要る。cosmic-text は `Script` を reexport しない)。
- 値: WF の decoration に合わせて `title_height = 25`、`font_scale = 0.8` → em は 20 論理 px(WF は `pango_font_description_set_absolute_size(height × scale × font_scale)` を使う。`deco-theme.cpp:77`)、`font = sans-serif`、色 `#FFFFFFFF`。題の帯の幅は 560 論理 px(省略だけ 300 / 160 / 90 / 30)。
- 生の出力: `out/run1.txt`(ページキャッシュが冷えた回)、`out/run3.txt`(本計測)、`out/run4-unified.txt`(skrifa を 1 版にそろえた後)。絵: `out/*.png`(下の 7)。コード: `src/main.rs`。

## 1. 結論(M6 への推奨)

1. **cosmic-text 0.19 で足りる。** 日本語の題(かな、漢字、ラテン、絵文字、ヘブライ、アラビア)は notdef 0 で組めて、1.5 で CPU のラスタにできる。1 つの題の組とラスタは、glyph の溜めが温かいとき中央値 0.05–0.27 ms、冷たいとき最悪 1.7 ms(絵文字)で、M6 P0 の目安(1.5 で 2 ms)の内。初めてのフォントの読み込み(CJK で約 19 ms)と `FontSystem::new`(36 ms、ページキャッシュが冷えた回は 790–824 ms)は主のループで行えないので、M6 の計画どおり worker が要る。`FontSystem`、`SwashCache`、`Buffer` は `Send` で、worker に持たせられる(コンパイルで確かめた)。
2. **テクスチャは (題のラン, スタイル, スケール) ごと(M6 の 12 の 14 の (a))にし、GPU の atlas は作らない。** glyph の溜め(swash の CPU の画像)は 9 題 × 4 スケールで 697 項目、343 KiB で、worker の中にあれば十分。題 1 つのラスタは、幅 560 の帯の全体で 1.0 なら 56 KB、1.5 なら 128 KB、2.0 なら 224 KB。100 窓 × 2 スケールで 17.5 MiB(帯の全幅)。文字の幅(`line_w × scale`)に切れば約 1/2–1/3 になる(例: 「端末 — ~/git/kokeWM」を 1.5 で 305×38 = 46 KB)。絵文字のない題を R8 の coverage で持てば、さらに 1/4 になる(案)。
3. **組とラスタの 2 段の溜めは成り立つ。** 論理 px で 1 回組み、`LayoutGlyph::physical(offset, scale)` でスケールごとにラスタにした絵は、物理 px で組み直した絵と 1.0、1.25、1.5 で画素まで同じ(違う画素 0)。条件は、レイアウトの metrics の hinting を切ること(`Hinting::Disabled`。既定)。`RasterKey` の「小数の位置を 1/4 に丸め」は cosmic-text の `SubpixelBin`(x は 4 段、y は整数に切り捨て)にそのまま合う。
4. **CJK の代わりの鎖は自前の `Fallback` で持つ(必須)。** 既定の Unix の表は Han を locale の文字列全体で `"ja"` と比べるので、`ja-JP` では漢字が **Noto Sans CJK SC** になる(下の 3)。約 30 行の `KokeFallback`(言語の subtag で比べる)で全部 JP になった。代わりの族の名は設定から入れる。
5. **既定の族も設定で決める。** cosmic-text の `FontSystem::new` は sans-serif を `Open Sans`(この機械にない)に固定する。fontdb が fontconfig の alias から読む値は `Nimbus Sans Narrow`(最後の alias の prefer が勝つ)で、これも使えない。M6 の 3 の 37 のとおり、`[ui] font_sans` などから `db.set_sans_serif_family` を呼ぶ。
6. **基線は自分で決める。** cosmic-text の `line_y` は行の中で使ったフォントの ascent と descent の最大で中央に寄せるので、題によって 1.0 で 18.86–21.22 px と動く(ラテンだけ 20.26、CJK あり 21.17、アラビアあり 18.86)。題が変わると文字が上下に 1–3 px 跳ねる。`TextRaster.baseline` は主のフォント(Noto Sans)の metrics と `title_height` から決め、`physical()` の offset に渡す。
7. **swash は外さない。** 外すと cosmic-text にラスタライザがなくなる(`SwashCache` が消える)。swash が足す package は 5 つ(swash 0.2.9、zeno 0.3.3、yazi 0.2.1、skrifa 0.42.1、read-fonts 0.39.2)。skrifa と read-fonts の 2 つの版は上流のせいではなく解決の結果で、swash の要求は `skrifa >= 0.31.1, <= 0.42` なので、`cargo update -p skrifa@0.42.1 --precise 0.40.0` で 1 つの版(skrifa 0.40.0、read-fonts 0.37.0)にそろう。そろえた後も PNG は全部ハッシュまで同じ、時間も同じ。足す package は 3 つになり、spike のバイナリは 4.14 MB から 3.86 MB になった(間にコードの小さな足しもあるので目安)。M6 で `koke-text` を入れるとき、製品の lock でこの固定を検査する(次の `cargo update` でまた分かれうる)。
8. **ヒンティングは metrics を切り、輪郭のヒンティング(swash)は S11 で目で決める。** 下の 5。既定の案は「切る」(全部のスケールで同じ形になり、ゴールデンが安定する。推論)。

## 2. 計画の型への写し方

| 計画の物(m6-plan) | cosmic-text 0.19 の物 | 注 |
|---|---|---|
| `FontLibrary`(探しと読み込み) | `fontdb::Database`(`load_system_fonts`。2524 face で 33–37 ms、heap 1.03 MiB)→ `FontSystem::new_with_locale_and_db_and_fallback(locale, db, KokeFallback)` | `Database` は `Clone`。族の名は `set_*_family` で設定から。試験は同梱のフォントだけの `Database` を作る(`new_with_fonts` はシステムのフォントも読むので使わない) |
| `ShapeKey` → `ShapeId` | `Buffer`(`Metrics(20, 25)`、`Wrap::None`、`Ellipsize::End(Lines(1))`、`set_size(Some(幅), Some(25))`、`Shaping::Advanced`) | 結果は locale と代わりの表に依る。鍵に「代わりの表の epoch」(locale を含む)を足す |
| `RasterKey { ShapeId, scale, … }` → CPU のラスタ | `layout_runs()` の各 glyph の `physical((0, baseline × scale), scale)` → `SwashCache::get_image(cache_key)` → 自分で合成 | `CacheKey` は font、glyph、大きさ(f32 のビット)、x と y の bin、太さ、flags |
| `TextRaster { size_px, premultiplied RGBA8, baseline }` | 自前の合成(`raster()` の約 60 行) | swash の像は `Mask`(8 ビットの coverage)か `Color`(**straight** の RGBA。絵文字)。`SubpixelMask` は出なかった |
| 色の道(3 の 35) | coverage は decode せず、`rgb × coverage × α`(gamma 2.2 のブレンド空間の値のまま)、色の glyph は straight → premultiplied | 全部の帯で premultiplied の違反(`rgb > a`)は 0 画素 |
| 省略(3 の 38) | `Ellipsize::End`、U+2026 を主のフォントで(20 px で 15.8 px 幅) | glyph の単位で切る(空白のない日本語も)。`…` の glyph は文字の範囲が空(start == end) |
| `TextWorker` | `FontSystem` と `SwashCache` を 1 本のスレッドに持たせる | どちらも `Send`。`Sync` は要らない |

## 3. 代わりの鎖(fontconfig と cosmic-text)

fontconfig(WF の pango が使う)は `fc-match -s 'sans-serif:lang=ja'` で Noto Sans → **ヒラギノ角ゴシック(Hiragino Sans)** → DejaVu Sans → Nimbus Sans → Noto Sans CJK KR → …。fontconfig の上の WF は日本語をヒラギノで描く。cosmic-text は fontconfig の照合と並びを使わず、自分の表(Noto の名前の決め打ち)で探す。

| 設定 | 結果(glyph ごとのフォントの PostScript 名) |
|---|---|
| C0 そのまま(`FontSystem::new`。sans-serif = Open Sans、ない) | 「端末」「設定」「確認」「直角三角形」「骨格」= **NotoSansCJKsc**、かな = NotoSansCJKjp。ラテン = NotoSans(既定の族が見つからず、共通の表の先頭へ落ちる) |
| C1 sans-serif = Noto Sans、既定の表、locale `ja-JP` | C0 と同じ(漢字は SC) |
| C2 sans-serif = Noto Sans、`KokeFallback`、locale `ja-JP` | 漢字もかなも全角の記号も **NotoSansCJKjp**、ラテン = NotoSans |
| C3 sans-serif = Noto Sans、既定の表、locale `en-US`(合成器を `LANG` なしで起こしたとき) | 漢字は SC |

- 漢字の題(「直角三角形の骨格と遍歴、誤字の確認」)を 1.5 で SC と JP で描くと 2696 画素が違う(最大 255)。`out/kanji_C0_C1_C2_C3_s1.5.png` は上から C0、C1、C2、C3。
- 1 つの語の中で Han とかなが混ざると、表の順(先に出た字の script)で 1 つのフォントを試し、欠けた字だけ次へ回す。C1 では「ファイルの」(JP)「設定」(SC)「を」(JP)と字ごとにフォントが替わる。
- 絵文字: 🎉 ✨ 👨‍👩‍👧(ZWJ で 1 glyph)🇯🇵(1 glyph)は Noto Color Emoji。**☀ と ♥️(U+FE0F つき)は DejaVu Sans の白黒の字**になる(VS16 の絵文字の表示を見ない。共通の表で DejaVu Sans が Noto Color Emoji より前)。
- ヘブライとアラビアは Noto Sans Hebrew と Noto Sans Arabic。`ｶﾀｶﾅ`(半角)、`【】`、`（）`、`℃` は C2 で CJK JP と Noto Sans。
- 表の誤り: cosmic-text の表の `"Noto Sans Symbols2"` は、入っている族の名 `"Noto Sans Symbols 2"` と合わず、決して当たらない。

## 4. 時間とメモリ(C2、release、µs、中央値 / p99 / 最大)

1 つの題の時間(本計測 `out/run3.txt` の 1.5 の行。1.0、1.25、2.0 も同じ表にある)。「冷たい glyph」は空の `SwashCache` から。ラスタの時間は 560 論理 px の帯の確保とゼロ埋め、素朴な画素ごとの合成を含む。

| 題 | 組と配置(温) | ラスタ(冷たい glyph) | ラスタ(温) | 組 + ラスタ(温) |
|---|---|---|---|---|
| 端末 — ~/git/kokeWM | 13 / 34 / 34 | 491 / 534 / 534 | 32 / 51 / 68 | 46 / 70 / 102 |
| ファイルの設定を確認する — Mozilla Firefox | 60 / 94 / 95 | 679 / 820 / 820 | 67 / 108 / 109 | 133 / 183 / 193 |
| 直角三角形の骨格と遍歴、誤字の確認 | 41 / 61 / 81 | 264 / 343 / 343 | 70 / 107 / 109 | 116 / 172 / 195 |
| 🎉 リリースノート v0.4 ✨ 👨‍👩‍👧 🇯🇵 ♥️ | 168 / 254 / 255 | 1529 / 1766 / 1766 | 58 / 95 / 97 | 242 / 282 / 350 |
| 【公式】東京の天気 ☀ 22℃ / ｶﾀｶﾅ（半角）— café | 84 / 104 / 122 | 672 / 728 / 728 | 74 / 97 / 113 | 166 / 227 / 238 |
| Chat: שלום עולם / مرحبا بالعالم — 123 | 62 / 101 / 104 | 909 / 962 / 962 | 41 / 60 / 61 | 116 / 197 / 265 |
| 長い題(省略で 555.8 px) | 160 / 202 / 215 | 477 / 530 / 530 | 100 / 120 / 138 | 272 / 352 / 398 |
| README.md - kokeWM - Visual Studio Code | 15 / 34 / 43 | 938 / 970 / 970 | 57 / 99 / 101 | 74 / 125 / 134 |

- 4 つのスケールの全部で、組 + 冷たいラスタの中央値の最大は 1.9 ms(絵文字、2.0)、温かい組 + ラスタの中央値の最大は 0.33 ms(長い題、2.0)。
- 初めての使用(新しい `FontSystem`): 「端末 — ~/git/kokeWM」の組が 19.0–19.5 ms(Noto Sans と Noto Sans CJK JP の TTC の解析と harfrust の shaper)、絵文字の題の組が 1.2–3.5 ms と 1.5 でのラスタが 1.5–2.8 ms。
- `FontSystem::new`: 33–37 ms。4 回のうち 2 回は 790–824 ms(プロセスの最初の呼び出し。ページキャッシュが冷えていたと見る。推論。原因は確かめていない)。
- 100 個の題 × (1.0, 1.5): 40.9 ms(1 個あたり 0.2 ms)、ラスタ 17.52 MiB(平均 91840 B)、glyph の溜め 453 項目 0.15 MiB。
- メモリ: フォントの db は heap 1.03 MiB。3 つの題(CJK、絵文字、ヘブライとアラビアのフォントを読む)で heap +0.48 MiB、RSS 5.5 → 11.3 MB(その大半はフォントの mmap: RssFile 4.0 → 8.4 MB)。終わりの heap 3.08 MiB(ラスタを捨てた後)。
- glyph の溜め: 9 題を 1 つのスケールで 171–176 項目、1.0 で 40 KB、1.5 で 90 KB、2.0 で 156 KB。4 つのスケールで 697 項目 343 KiB(異なる (font, glyph, scale) は 520。x の bin で 1.34 倍)。内訳は NotoSansCJKjp 269 項目 170 KB、NotoColorEmoji 16 項目 80 KB(1 つ 5 KB)、NotoSans 304 項目 75 KB。

## 5. ヒンティング(分数のスケール)

A = 論理 px で組み、スケールでラスタ(swash の輪郭のヒンティングあり。cosmic-text の既定)。違う画素の数、最大の差、ink(α の和)の差:

| スケール | 題 | A と A(輪郭のヒンティングなし) | A と物理 px の組(metrics のヒンティングなし) | A と物理 px の組(`Hinting::Enabled`) |
|---|---|---|---|---|
| 1.0 | 端末 | 1070、185、-122 | 0 | 1285、255、-58 |
| 1.0 | 漢字 | 2923、255、-12768 | 0 | 0 |
| 1.5 | 端末 | 1744、255、-13771 | 0 | 572、128、+14 |
| 1.5 | 漢字 | 4677、255、-16567 | 0 | 0 |
| 1.5 | ラテン | 2871、255、-21729 | 0 | 5132、255、-51 |
| 1.25 | ラテン | 2219、220、-5823 | 0 | 2944、255、+92 |

- swash の輪郭のヒンティングは TrueType(Noto Sans)にも CFF(Noto Sans CJK)にも効き、1.5 で題ごとに 1700–4700 画素を変え、ink を減らす(細くなる)。
- `Hinting::Enabled`(advance を物理 px に丸める)は、論理 px で 1 回組む形と両立しない(1.5 で 572–5132 画素が違う)。2 段の溜めを使うなら切る。
- 4 つの見本は `out/hinting_latin_s1.5_A_Anohint_B_Bhint.png` と `out/hinting_kanji_s1.5_A_Anohint_B_Bhint.png`(上から A、A の輪郭のヒンティングなし、物理 px の組、物理 px の組の `Hinting::Enabled`)。どれを既定にするかは S11 で目で決める。

## 6. 省略、bidi、縦の収まり

- 省略(`Ellipsize::End(Lines(1))`、`Wrap::None`): 「端末 — ~/git/kokeWM」は 160 px で `端末 — ~/git/ko…`(160.0)、90 px で `端末 — …`(86.2)。長い日本語の題は 300 px で 14 字 + `…`(295.8)、160 px で 7 字 + `…`(155.8)。幅が `…` より狭い(30 px)と `…` だけ(15.8)。どの幅でも `line_w ≤ 幅`。
- bidi(unicode-bidi): 段落の向きは最初の強い字で決まる。RTL の段落(「שלום עולם — kokeWM 端末」)は既定で右に寄る(560 px の帯で右端 559 px)。題の帯で揃えを固定するなら `Align` を明示する。省略は論理の末尾で、RTL の段落では `k…` が左端に来る(glyph の x で確かめた)。LTR の段落の中の RTL の部分は、論理の末尾(`— 123`)から削る。アラビアの合字は正しく 1 つのクラスタになる。
- 縦: em 20 px に対して Noto Sans CJK の ascent + descent は約 29 px で、行の高さ 25 px を超える。cosmic-text は中央に寄せるので、1.0 で `g` の下などが 8 画素、絵文字(20 px で 24×23、1.5 で 37×35 に拡大される)が 32–40 画素、帯の外で切れる。WF も同じ em(25 × 0.8 = 20 px)で、上端 0 から描き中央に寄せない(`deco-theme.cpp`)ので、下が切れる。WF は省略もしない(帯の幅で切るだけ)。

## 7. 絵(`out/`。見た目は確かめていない。S11 か目で見る人が見る)

- `{term,firefox,kanji,emoji,mixed,bidi,rtl,long,latin}_s1.png` と `_s1.5.png`: 560 論理 px の帯。文字(premultiplied)を WF の active の帯 `#222222AA` と背景 `#1A1A1A` の上に重ねた不透明の RGB。
- `sheet_s1.png`、`sheet_s1.5.png`: 9 つの題を縦に並べたもの。
- `ellipsis_s1.5.png`: 5 つの題を 300 px と 160 px で省略したもの。
- `kanji_C0_C1_C2_C3_s1.5.png`: 3 の SC と JP の違い。
- `hinting_*.png`: 5 のヒンティングの 4 通り。
- 機械で確かめたこと: どの帯も ink がある。ink の右端は `line_w × scale` の 3 px 以内(RTL は右に寄る)。premultiplied の違反は 0。

## 8. リスク

| リスク | 程度 | 手当て |
|---|---|---|
| 既定の Unix の表で、`ja-JP` でも、`LANG` のない合成器でも漢字が SC の形になる | 高(日本語の UI で誤った字形) | `KokeFallback`(言語の subtag で比べる)と設定の CJK の族。`koke-text` の L0 で、同梱のフォントの JP と SC で確かめる |
| fontconfig の好み(この機械ではヒラギノ)を使わず、WF と字形が違う | 中(見た目の差。S11 の既知の差) | `[ui]` で CJK の族を名指せるようにする(既定は Noto Sans CJK JP)。fontconfig-parser の `prefer` の読みは信用しない(alias の結果は Nimbus Sans Narrow だった) |
| Noto Sans CJK がない機械では、Han とかなが「どこかの face」(`font_match_keys` の順)に落ちる | 中 | 起動のときに設定の族があるか確かめて WARN。試験は同梱のフォント |
| 絵文字の表示の選び(VS16)を見ない。☀ ♥️ が白黒になる | 低 | 受け入れる。要るなら `KokeFallback` の共通の表で Noto Color Emoji を DejaVu Sans より前に置く(その場合、絵文字のフォントにある記号はいつも色になる) |
| 色の glyph は straight の RGBA で来る。premultiply を忘れると縁が明るくなる | 低 | 3 の 35 の 1 つの道で変換する(スパイクで違反 0) |
| 絵文字と CJK の ink が 25 px の帯を超えて切れる | 低 | 帯の高さで切ると決める(WF と同じ)か、ラスタを ink の箱で作り、帯の外は切る |
| 基線が題の中身で 1–3 px 動く | 中(題が変わると跳ねる) | 基線を主のフォントの metrics から固定(1 の 6) |
| 分数のスケールでのヒンティング | 低 | metrics のヒンティングは切る。輪郭のヒンティングは raster の鍵の 1 ビットにし、S11 で決める |
| 初めてのフォントの読み込み 19 ms、`FontSystem::new` 36 ms(冷えると 0.8 s) | 中(主のループでは許せない) | M6 の `TextWorker` で全部を主のループの外に置く(計画どおり) |
| 上流の更新で skrifa と read-fonts が 2 つの版に戻る | 低 | lock の検査(`check-deps.sh` か deny で版の重複を見る) |
| 帯の全幅のラスタは 100 窓 × 2 スケールで 17.5 MiB | 低 | 文字の幅に切る、絵文字のない題は R8 にする(案) |

## 9. 片付け

`target/m4/text-spike/target/`(ビルドの物)は消した。残したのは `Cargo.toml`、`Cargo.lock`(skrifa を 0.40.0 にそろえたもの。そろえる前は `out/Cargo.lock.split-skrifa`)、`src/main.rs`、`out/`(PNG、生の出力、`cargo tree` の比較 `out/tree--features=swash.txt` と `out/tree--no-default-features.txt`。そろえる前の lock で取った)、この文書。

注(2026-12-15、公開のための片付け): `spike-main.rs` の、作者のホームのディレクトリのパス(1 か所)は `~` で始まる形にした。ほかの行は変えていない。Rust の定数の文字列の `~` は展開されないので、回し直すときは自分の絶対パスにする。
