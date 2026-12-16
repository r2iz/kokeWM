<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# koke-text の試験のフォント

m6-plan 12 の 15 の (a)(J-402)と ADR-031 決定 20: koke-text の試験はこの 5 つの subset だけを読み、システムのフォントを読まない(m6-plan 6.5)。どれも SIL Open Font License 1.1(`OFL.txt`。Reserved Font Name はない)。REUSE.toml の注釈が覆う(ADR-001 の M6 の追記)。

| ファイル | 元(Arch Linux の package、2026-10-23 の機械) | 版 | 字 | 役目 |
|---|---|---|---|---|
| `NotoSans-Regular.subset.ttf` | noto-fonts の `NotoSans-Regular.ttf`(Copyright 2022 The Noto Project Authors) | 2.015 | U+0020–007E、U+00A0、U+2014 —、U+2026 … | 主の族(`sans-serif`)。ラテンだけ(coverage の違い) |
| `NotoSans-Bold.subset.ttf` | 同じ package の `NotoSans-Bold.ttf` | 2.015 | 同じ | 太さ 700 の face |
| `NotoSansCJKjp-Regular.subset.otf` | noto-fonts-cjk の `NotoSansCJK-Regular.ttc` の face 0(© 2014-2021 Adobe) | 2.004 | ASCII、—、…、端 末 直 骨 | `ja-JP` の漢字(KokeFallback) |
| `NotoSansCJKsc-Regular.subset.otf` | 同じ ttc の face 2 | 2.004 | 同じ | 既定の鎖の漢字(characterization)。端 直 骨 は JP と字形が違う |
| `NotoColorEmoji.subset.ttf` | noto-fonts-emoji の `/usr/share/fonts/noto/NotoColorEmoji.ttf`(Copyright 2022 Google Inc.。package の `LICENSE` は `OFL.txt` とバイトで同じ。2026-11-06 の機械) | 2.057(`pacman -Q noto-fonts-emoji`: `1:2.057-1`) | U+1F7E5 🟥、U+1F7E6 🟦(CBDT の色のビットマップ、109 ppem の 1 つの strike。中は `#F44336` と `#1976D2`) | 色の glyph(m6-plan 付録 C の C-18。L3 `vk_smithay::gpu_tests::ui::ui_text_alpha_colour_glyph`)。ほかの字を持たないので、ほかの試験の fallback を変えない |

作り方(fonttools の `pyftsubset`。既定の layout の feature と hinting を保つ):

```
pyftsubset NotoSans-Regular.ttf --unicodes="U+0020-007E,U+00A0,U+2014,U+2026" --output-file=NotoSans-Regular.subset.ttf
pyftsubset NotoSans-Bold.ttf --unicodes="U+0020-007E,U+00A0,U+2014,U+2026" --output-file=NotoSans-Bold.subset.ttf
pyftsubset NotoSansCJK-Regular.ttc --font-number=0 --unicodes="U+0020-007E,U+2014,U+2026,U+7AEF,U+672B,U+76F4,U+9AA8" --output-file=NotoSansCJKjp-Regular.subset.otf
pyftsubset NotoSansCJK-Regular.ttc --font-number=2 --unicodes="U+0020-007E,U+2014,U+2026,U+7AEF,U+672B,U+76F4,U+9AA8" --output-file=NotoSansCJKsc-Regular.subset.otf
```

`NotoColorEmoji.subset.ttf` はネットワークなしで、入っている fonttools(python-fonttools 4.67.0)で作った(同じ命令で 2 回作り、バイトで同じ):

```
python3 -I -m fontTools.subset /usr/share/fonts/noto/NotoColorEmoji.ttf --unicodes="U+1F7E5,U+1F7E6" --output-file=NotoColorEmoji.subset.ttf
```

sha256: `NotoSans-Regular.subset.ttf` a214d39e…cb305、`NotoSans-Bold.subset.ttf` d16b2501…4c595、`NotoSansCJKjp-Regular.subset.otf` 0c207c89…84b23、`NotoSansCJKsc-Regular.subset.otf` 83e0831d…7da09、`NotoColorEmoji.subset.ttf` e6052f91774c9eb42bb18dbab7723fcc148d7bb70b2ce93d670e6d539b509e31(1932 バイト。元の `NotoColorEmoji.ttf` は 15671215ab769fdc7162a045d56fd7d7e477c51b04e6b3c761d914d8fdd6cc44)。ラスタのゴールデン(`tests/text.rs` の `GOLDEN`)はこのバイトと koke-text の依存の版(cosmic-text 0.19.0、swash 0.2.10、skrifa 0.40.0)の値で、どれかを変えれば撮り直す。
