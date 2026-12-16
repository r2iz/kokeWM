# エフェクト拡張トレイトの形を決めたコンパイル実験(2026-09-28)

Smithay master `928d4a9b` の `RendererSuper::Frame<'frame, 'buffer>`(`where 'buffer: 'frame, Self: 'frame`)をそのまま写したモックで、
エフェクト拡張の 2 つの形を rustc 1.98.1(edition 2024)でコンパイルして比べた。設計書 §3.4 / §5.3 の根拠。

| ファイル | 内容 | 結果 |
|---|---|---|
| `candidate_a_hrtb_fails.rs` | Frame 側の拡張 + `for<'frame, 'buffer> R::Frame<'frame, 'buffer>: EffectFrame<'frame, 'buffer>` の汎用境界 | 失敗(`lifetime bound not satisfied`、OutputRenderer では `borrowed data escapes`。rust-lang/rust#100013) |
| `candidate_b_missing_self_f_fails.rs` | renderer 側のアクセサ。GAT の where 句に `Self: 'f` がない | 失敗(`missing required bound on Ops`。rust-lang/rust#87479) |
| `candidate_b_compiles.rs` | renderer 側のアクセサ + `Self: 'f`。VkRenderer と `OutputRenderer<'r>` の両方、汎用の `impl<R: EffectRenderer> RenderElement<R>` | 成功 |

`common.rs` は b 系のファイルが `include!` する共通のモック。

`common.rs` と `candidate_a_hrtb_fails.rs` の trait の宣言(`Texture`、`Frame`、`RendererSuper`、`Renderer`、`RenderElement`)は、Smithay 928d4a9b の `src/backend/renderer/mod.rs` と `src/backend/renderer/element/mod.rs` の宣言(MIT。Copyright (c) 2017 Victor Berger and Victoria Brekenfeld。許諾の全文は `third_party/smithay/LICENSE.txt`)を縮めて写したもの(2026-12-11 に書き足した。ADR-001 の追記「公開の前の出自の見直し」)。

```sh
rustc --edition 2024 --crate-type lib --out-dir /tmp/gatcheck candidate_b_compiles.rs
```

M0 の最初のテストで、モックではなく実物の Smithay に対して同じことを確認する。
