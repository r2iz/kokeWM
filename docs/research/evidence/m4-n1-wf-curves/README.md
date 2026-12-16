# M4 N1: Wayfire の曲線の参照の値(2026-10-10)

koke-anim の `Curve::wf_circle()`、`wf_sigmoid()`、`wf_linear()` を照らす表(`crates/koke-anim/tests/curve.rs` の `WF_GOLDEN`)の出どころ。

- 入れてある libwf-config 0.11.0(`/usr/lib/libwf-config.so.0.11.0`)の `wf::animation::smoothing::{linear, circle, sigmoid}` を、`probe.cpp` で x = i / 20(i = 0..=20)で呼んだ出力が `probe.out`。ビルドは `g++ -std=c++17 probe.cpp -o probe -lwf-config`(`target/m4/wave1/N-logs/wfprobe/` で。表示にもバスにもつながない)。
- ヘッダ(`/usr/include/wayfire/util/duration.hpp`)の注は sigmoid を `1 / (1 + exp(-12x + 6))` と書くが、実際の値は `(1 + e⁻⁶) / (1 + exp(-12x + 6))`(x = 0 で 0.0024787…、x = 1 でちょうど 1)。koke-anim はライブラリの値に合わせた。
- circle は `sqrt(2x − x²)`(出力と一致)。
