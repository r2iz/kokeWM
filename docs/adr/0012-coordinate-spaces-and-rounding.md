<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# ADR-012 座標系とピクセルの丸め

承認済み。2026-09-29 に座標系と丸め方を承認。2026-10-08 に出力配置とスケール選択を確認し、2026-10-09 に Smithay との変換の例外を決定、2026-10-10 に実装を確認した。

## 背景

スケールが 1.5 の出力で幅 1 の矩形を 2 枚並べたとき、幅を個別に丸めると合計は 4 px になる。両端の位置を丸めれば合計は 3 px で、共有する辺も一致する。こうした違いが描画、入力、キャプチャの間で生じないよう、座標の単位と変換手順を統一する。

## 決定

### 1. 座標系を型で区別する

[`koke-geom`](../../crates/koke-geom/src/lib.rs) の `Point<N, S>`、`Size<N, S>`、`Rect<N, S>` は数値型 `N` と座標系 `S` を持つ。数値は `i32` または `f64` を使う。

| 型 | 原点と単位 |
|---|---|
| `GlobalLogical` | 全出力を配置したデスクトップの論理座標 |
| `OutputLogical` | 出力の左上を原点とする論理座標 |
| `OutputPhysical` | 出力の変換後の物理ピクセル。Smithay の `Physical` に対応 |
| `Framebuffer` | モードやスキャンアウトバッファの向きで数える物理ピクセル |
| `Buffer` | クライアントが渡したバッファの座標 |

`Rect` は半開区間 `[left, right) × [top, bottom)` とする。負の幅と高さは拒否し、空の矩形は `is_empty()` で識別する。整数演算でオーバーフローしたらエラーを返す。

### 2. スケールを 1/120 単位で表す

[`Scale120(NonZeroU32)`](../../crates/koke-geom/src/scale.rs) の値 `n` は 1 から `MAX_WIRE = 120 × 16` まで。`wp_fractional_scale_v1` の値を正確に保持し、整数の `preferred_buffer_scale` には `ceil_int()` を使う。

`logical_edge_to_physical` は `edge × n / 120`、逆変換は `edge × 120 / n` を `i64` で計算し、ちょうど半分なら 0 から遠い整数に丸める。結果が `i32` に収まらなければ `ScaleError` を返す。

### 3. 矩形の四辺を独立に丸める

左右と上下の位置をそれぞれ変換し、差を幅と高さにする。隣り合う矩形で同じ座標の辺に同じ変換を適用するため、丸めによる隙間や重なりが生じない。

### 4. 出力の変換条件を `OutputFrame` にまとめる

[`OutputFrame`](../../crates/koke-geom/src/output.rs) はグローバル原点、モードの `Framebuffer` サイズ、スケール、`Transform` を保持する。非有限値や範囲外の座標は `GeomError` になる。

論理サイズが整数にならないと `logical_size()` は `NonIntegralLogicalSize` を返す。配置には `logical_size_rounded()` を使う。逆変換では端がずれることがあり、`rect_to_physical` は自動でクリップしない。描画時は出力範囲との交差を取る。

### 5. 出力同士を辺で接続する

`validate_layout` は空の出力一覧を許す。空矩形、重複や重なり、非連結の配置は拒否する。正の長さの辺を共有する出力を隣接とし、角だけの接触は含めない。

サイズが変わったら [`repack`](../../crates/koke-geom/src/repack.rs) が最初の出力の原点を固定し、以前の相対位置や端、中央の位置をできるだけ保って並べ直す。正しい配置は変えない。空の出力は `RepackError::EmptyOutput`、範囲外は `Overflow` になる。

### 6. ウィンドウの位置は描画時に丸める

ウィンドウの位置は `GlobalLogical` の `f64` で保持し、出力ごとに物理ピクセルへ変換する。ウィンドウの開閉や変形アニメーション中も、ヒットテストには論理座標上の形を使う。概要表示中はロック画面を優先し、それ以外では `Hit::Cover` により背後のクライアントへの入力を遮断する。

### 7. Smithay との単純な変換は `geom_bridge` に置く

[`geom_bridge`](../../crates/kokewm-core/src/geom_bridge.rs) に変換を集約し、`koke-geom` は Smithay に依存しない。例外はポップアップの領域を内側に丸める `app::popups::area_from` と、レイヤーの使用可能領域を出力に収める `app::layers::usable_area`。それぞれ配置固有の制約を扱う。

Smithay の `LayerMap` は浮動小数点で計算するため、例えば `368/120` では右端か下端が 1 論理 px 短くなる場合がある。使用可能領域を出力の外には広げない。

### 8. 出力をまたぐ移動でスケールが頻繁に変わるのを防ぐ

デフォルトは 1。`outputs.toml` は `Scale120::from_f64_rounded` で最も近い 1/120 に丸める。範囲外や NaN は `ScaleError::NotRepresentable` になる。`kokectl output NAME scale` では正確に表せない値を拒否し、近い値を提示する。論理サイズが整数になる倍率の自動選択や、端数に対する警告は実装していない。

[`ScaleSelector`](../../crates/koke-geom/src/selector.rs) は最初に重なる面積が最大の出力を選び、同じならキーの小さい方を使う。移動中は、別の出力と重なる面積が現在の出力と重なる面積の 1.5 倍を超えたときだけ切り替える。どこにも重ならない場合は現在の出力が残っていれば維持する。レイヤーには所属する出力、カーソルとドラッグアイコンには重なる出力の最大スケールを使う。
