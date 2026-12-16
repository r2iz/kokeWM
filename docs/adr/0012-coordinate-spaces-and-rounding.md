# ADR-012: 座標空間と丸め

- ステータス: 承認済み(2026-09-29)。M1a、M2 の追記は M2 の完了(2026-10-08)で実装と照らして確定。M3-0 の Z18 の追記(2026-10-09。`geom_bridge` を通らなかった 6 か所の変換を寄せた)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)

## 背景

- ユーザーの決定により、スケールはハードコードせず、出力ごとに可変で、実行中にも変えられる(設計書 §0、§6.8)。1.0 / 1.25 / 1.5 / 1.75 / 2.0 の混在で、隙間やにじみがないことが受け入れ基準である(§2.4)。
- 混在スケールの不具合の多くは丸めから来る【事実: docs/research/07】。
  - `round(x*s) + round(w*s) != round((x+w)*s)`。位置と幅を別々に丸めると、隣り合う矩形の間に 1px の隙間や重なりが出る。
  - スナップは出力ローカルの物理座標で行う必要がある。出力の原点は整数の論理座標でも、原点 × スケールは整数の画素とは限らない。
  - n/120 で正確に表せないスケール(1.33 など)を f64 で持つと、合成器とクライアントで値がずれる。
  - 論理サイズが整数にならないスケール(2560px を 1.5 で 1706.67)は、出力間の継ぎ目や重なり、ポインタの死角を生む。
- wp_fractional_scale はスケールを n/120 の整数で送り、toplevel のバッファサイズには round half away from zero を求める。
- 論理 / 物理、グローバル / 出力ローカル、transform の前 / 後を取り違えると、型の上では区別がつかない。

## 決定

1. **座標空間を型で区別する**(`koke-geom`。M0 実装計画の改訂 2 で設計書 §5.3 の 4 空間を細分化した)。
   | 空間 | 意味 |
   |---|---|
   | `GlobalLogical` | 全出力を並べた論理座標 |
   | `OutputLogical` | 1 出力の論理座標(原点は出力の左上) |
   | `OutputPhysical` | 1 出力の物理ピクセル。transform 適用後の向き(Smithay の `Physical` と同じ意味) |
   | `Framebuffer` | mode / スキャンアウトバッファの向きの物理ピクセル |
   | `Buffer` | クライアントのバッファ座標 |
   - 幾何型は `Point<N, S>`、`Size<N, S>`、`Rect<N, S>`(N = i32 / f64)。Smithay に依存しない自前の型にする。
   - `Rect` は半開区間 `[left, right) × [top, bottom)`。幅と高さは 0 以上で、負は構築時に拒否する。空矩形は許し、`is_empty()` で判定する。
   - 整数演算の overflow は `Result` で返す。暗黙の飽和はしない。
2. **スケールは `Scale120(NonZeroU32)` で持ち、f64 では持たない。**
   - wire 値は 1..=`MAX_WIRE`(120 × 16)。`ceil_int()` は `preferred_buffer_scale` 用。
   - 辺の変換は、`logical_edge_to_physical` が `edge × n / 120`、`physical_edge_to_logical` が `edge × 120 / n` を計算する。どちらも i64 で計算して round half away from zero で丸め、i32 に収まらなければ `ScaleError` を返す。
3. **矩形は 4 辺を個別に丸めて変換する。** 「位置 + 丸めた幅」にはしない。これで隣接する矩形の間に隙間も重なりも出ない。
4. **出力は `OutputFrame`(原点 `GlobalLogical`、mode のサイズ `Framebuffer`、`Scale120`、`Transform`)で表す。** グローバル座標から出力の物理座標への変換は、これを通してだけ行う。
   - `snap` は出力ローカルの物理格子にスナップし、`Point<i32, OutputPhysical>` を返す。`rect_to_physical` は辺ごとに丸める。どちらも f64 の非有限値と i32 の overflow を `GeomError` で返す。
   - `rect_to_physical` は出力の境界に切り詰めない。論理サイズが整数にならない出力では、`logical_rect()` を変換し直すと物理サイズからスケールの半分程度までずれる(はみ出す場合も足りない場合もある)。出力に描く用途では、結果を `Rect::from_size(physical_size())` と交差させる。
   - 論理サイズが整数にならない場合、`logical_size()` はエラー(`NonIntegralLogicalSize`)を返す。配置には `physical_edge_to_logical` で丸めた `logical_size_rounded()` を使う。
   - transform は `OutputFrame` の中に持ち、呼び出し側が忘れないようにする。
5. **出力配置は `validate_layout` で検査する。** 出力がなければ Ok。空矩形、重なり(重複を含む)、非連結はエラー。連結は「正の長さの辺を共有する 4 近傍」で判定し、角だけの接触は非連結とする。
6. **ウィンドウの位置は f64 の `GlobalLogical` で持ち、モデルの中では丸めない。** 描画するときに出力ごとにスナップする。f64 の足し算の後は丸め直す。
7. **Smithay の型との変換は L2 の 1 か所だけに置く。** `EffectOps` は Smithay の `Rectangle<i32, Physical>` を使い、M1a の `vk_smithay` が DrawOp を作るところで 1 回だけ koke-geom に変換する(ADR-003)。
8. **スケールの選び方**: 自動で選ぶスケールは論理サイズが整数になるものに限る(Mutter と同じ規則)。ユーザーは任意の n/120 を指定でき、論理サイズが整数にならないときは警告する。設定値からの変換(`from_f64_rounded`)と、跨ぎウィンドウの `ScaleSelector`(表示面積最大 + ヒステリシス)は M2 で足す。

## 検討した代替案

- **Smithay の汎用幾何型に自前のマーカーを付ける**(docs/research/07 の推奨案 A): Smithay との境界で変換が要らない。ただし L0 の crate が smithay に依存してはならない(ADR-007)ので、自前の型にした(設計書 v0.2 の変更)。変換は L2 の 1 か所に閉じる。
- **Smithay の `Logical` i32 と `desktop::Space` で配置する**: i32 の論理座標では物理ピクセル単位の配置や滑らかなアニメーションを表せず、跨ぎウィンドウのスケール方針も表現できない。
- **スケールを f64 で持つ**: n/120 との往復でずれる。仕様の丸めを正確に再現できない。
- **位置と幅を別々に丸める**: 隣接する矩形の間に 1px の隙間や重なりが出る。
- **空間を 4 つ(Global / OutputLocal / Physical / Buffer)にする**(設計書 §5.3): transform の前後(`Framebuffer` と `OutputPhysical`)と、論理座標の原点の違い(`GlobalLogical` と `OutputLogical`)を区別できない。

## 結果

- 良い点
  - 空間の取り違えがコンパイルエラーになる。
  - 丸めが純粋な関数に集まり、網羅テストと proptest で固定できる(n∈30..=480、edge∈±16384 の網羅、1.0–2.0 の対応表、負の辺、隣接出力の隙間 / 重なり、transform の往復、snap の冪等性、overflow)。
- 悪い点・影響
  - Smithay との境界で型の変換が要る。変換を 1 か所に閉じないと、変換コードが散らばる。
  - 論理サイズが整数にならない出力では、`logical_size()` がエラーになる。呼び出し側は丸めた値を使うかどうかを明示的に選ぶ必要がある。
  - 内部では `Scale120` と、Smithay 側の f64 のスケールが共存する。

## 追記: M1a(2026-09-29)

M1a 実装計画の第 4 版に基づく草案。M1a の完了(CP5)で、実装と照らして確定する。決定 7 の「1 か所」を具体化する。

1. **koke-geom と Smithay の幾何型の変換は、kokewm-core の `geom_bridge` だけに置く。**
   - 対象: `Point` / `Size` / `Rect`(`OutputPhysical` ⇔ Smithay の `Physical`、`Buffer` ⇔ Smithay の `Buffer`)、`Transform`、`Scale120` → `smithay::output::Scale::Fractional`。
   - 段階 3 で足したもの: 出力の位置(`GlobalLogical` → Smithay の `Logical`、`global_point_to_smithay`)と、mode の大きさ(`Framebuffer` → Smithay の `Physical`、`mode_size_to_smithay`。Smithay の `Mode.size` は transform の前の向き)。`output::render_state` が Output に書くときに使う。
   - CP3 の修正(F8 / F27)で足したもの: 窓の位置と大きさ(`global_point_from_smithay`、`global_point_to_smithay_rounded`(f64 の GlobalLogical から、round half away from zero(決定 2)。非有限値と overflow はエラー)、`global_size_to_smithay` / `global_size_from_smithay`(負の大きさはエラー))。app(配置、fullscreen の大きさ、enter の矩形)と `elements::scene` は、窓の幾何を手で変換しない。出力の `OutputFrame` はバックエンドが State に渡し、State は Smithay の `Output` から組み立て直さない。
   - `vk_smithay`、`elements`、`output` は、この変換だけを使う。決定 7 の「M1a の `vk_smithay` が DrawOp を作るところで 1 回だけ」は、このモジュールに移す。
   - `vk_smithay::frame_ops` は、Smithay が Frame に渡す `Physical` の矩形を、出力の transform の逆変換で `Framebuffer` の DrawOp に 1 回だけ変換する。koke-render のシーンは `Framebuffer` の向きに置くので、encode は 1:1 になる。
   - `EffectOps` は、決定 7 のとおり Smithay の型のままにする。
2. **形式の変換は `geom_bridge` ではなく `vk_smithay::formats` に置く。**
   - koke-gpu の形式の型(`Fourcc`、`Modifier`)と Smithay の drm_fourcc の相互変換は、koke-gpu の型を使ってよい唯一の場所である `vk_smithay` の中に置く(ADR-007 の追記の形式の型の検査)。
   - drm-fourcc 2.2.0 に名前のない DG2 の修飾子(4_TILED、RC_CCS、MC_CCS、RC_CCS_CC)の定数は、`kokewm-core::drm_modifiers` の 1 か所に置く。
3. **ネストのホストの幾何も、決定 2 の丸めを使う。** ホストに渡すバッファの各辺は `Scale120::logical_edge_to_physical`(round half away from zero。fractional-scale-v1 の規定と同じ)で求める(ADR-013)。
4. **ウィンドウの描画位置**: `elements::scene` は、ウィンドウの `GlobalLogical` の位置を `OutputFrame::snap` で出力の物理格子にスナップしてから、`geom_bridge` で Smithay の型にして `Window::render_elements` に渡す(決定 4・6。`surface_elements_snap_to_output_grid` で、スケール 1、1.25、1.5、2 を確かめる)。

## 追記: M2(2026-10-08)

M2 の実装(ブランチ `m2`、1b4fe94)と照らして書いた。m2-plan.md 4.4、段階 2 の B2 と B3、3 の 17 と 10 章の「`ScaleSelector`、`from_f64_rounded`、`repack`」を扱う。決定 8 の「M2 で足す」をここで受ける。ステータスは変えない(m2-plan の P1。M1a の追記と一緒に後で確定する)。

1. **`Scale120::from_f64_rounded`**(`koke-geom/src/scale.rs`): 設定の値(`outputs.toml` の `scale = 1.5` など)を、`value × 120` を round half away from zero で丸めた wire 値にする。1..=`MAX_WIRE` に入らない値と NaN は `ScaleError::NotRepresentable`。
   - `outputs.toml` は最も近い 1/120 に丸めて受ける。kokectl の `output NAME scale` は、1/120 で正確に表せない値を、最も近い値を示して断る(`app/ipc/answer.rs` の `exact_scale`。ADR-020)。

2. **`ScaleSelector<K: Copy + Ord>`**(`koke-geom/src/selector.rs`): 跨ぐ surface のスケールを決める出力を選ぶ(設計書 §3.4 の「最大面積 + ヒステリシス」)。
   - 最初は最も多く重なる出力(同じなら小さいキー)。その後は、最も多く重なる出力が今の出力の 1.5 倍を超えて重なったときだけ替える。どの出力にも重ならなければ、今の出力がまだあればそれを保つ。
   - `update` は窓の矩形(`Rect<f64, GlobalLogical>`)と出力の矩形を取る。キーは app の `OutputId`(L0 は app の ID を知らない)。
   - 窓の出力(ADR-019 決定 10)はこれで選ぶ。窓の surface(subsurface と popup はルートの窓に従う)は、その出力のスケールを fractional-scale と `preferred_buffer_scale`(`ceil_int`)で告げられる。移動の間も一歩ごとに選び直す(m2-plan 3 の 17。2026-10-07 のユーザーの決定。それまでの `moving` の引数はなくした)。境目での行き来はヒステリシスが吸う。
   - layer の surface は自分の出力、カーソルとドラッグのアイコンは触れる出力の最大のスケールを使う(設計書 §6.8)。
   - 試験: 振動しないこと、1.5 倍を超えるまで替わらないこと、同じ入力で変わらないことの proptest(`koke-geom/tests/selector.rs`)。

3. **`repack`**(`koke-geom/src/repack.rs`): 出力の大きさが変わった後(スケール、モード、transform)、出力を隙間も重なりもなく並べ直す。
   - 最初の出力が原点を保つ。ほかの出力は、変わる前にいちばん近かった並べた出力に、前と同じ側で付ける。その辺に沿って、近い方の端か中央からのずれを保つ(端にそろえた出力、中央にそろえた出力は、そのまま)。重なるなら、隣から離れる向きに滑らせる。
   - 自分の大きさで正しい配置は、そのまま返す(冪等)。大きさが空の出力は `RepackError::EmptyOutput`、i32 に収まらなければ `Overflow`。
   - `app::profiles::resolve` が、`outputs.toml` の位置と既定の並び(位置のない出力は右へ)の後に使う(ADR-019 決定 4)。詰められなければ WARN を出して、求めた位置のままにする。
   - 試験: 結果が `validate_layout` を通ること、冪等であること、正しい配置を保つこと、横の並びの順を保つことの proptest(`koke-geom/tests/repack.rs`)。

4. **スケールの変化は、出力の枠の変化として 1 回で当てる**(設計書 §6.8。`State::outputs_changed`)。fractional scale と `preferred_buffer_scale` の送り直し、`repack`、窓が出力に付いて行くこと(縮んだ出力や外ならクランプ)、カーソルの画像の削減、layer の再 configure、描画状態の無効化(ADR-011 の追記 M2)をまとめて行う。L2 の 1000 回(`a_thousand_scale_changes_leave_no_gaps_and_every_window_reachable`)で隙間と到達可能を、L3 の 100 回で台帳を見る。

5. **Smithay の `LayerMap` の丸めは、koke-geom と必ずしも合わない**(m2-plan 3 の 28 の「一致する」は成り立たなかった。15.5 の D1)。
   - `LayerMap` は出力の論理の大きさを Smithay の出力の状態(スケールは f64)から取る。f64 の誤差で、いくつかのスケール(1 と 4 の間では 368/120 だけ)で、ちょうど半分の画素の大きさを Smithay は切り捨て、kokeWM は切り上げる(`app/layers/tests.rs` の 368/120 の試験)。
   - 使える領域は kokeWM の論理の矩形にクランプする(`app::layers` の `usable_area`)。そのとき、右か下で 1 論理 px 足りないことがある。出力の外へは出ない。

6. **決定 8 のうち M2 で入れなかったもの**: 自動で選ぶスケールはない(既定はスケール 1。`resolve`)。ユーザーが論理の大きさが整数にならないスケールを指定しても、警告は出していない(`OutputFrame::logical_size` を使う場所がなく、配置は `logical_rect` の丸めた大きさを使う)。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、決定と各追記(M1a、M2)を、ブランチ `m2` の 96b6baf のコードと照らした。後に回した M1a の完了の照合も、ここで一緒に行った。決定は変えない。

1. コードのとおりだったもの: koke-geom の 5 つの空間と `Point` / `Size` / `Rect`、`Scale120`(`MAX_WIRE` = 120 × 16、`ceil_int`、i64 で round half away from zero の辺の変換、`ScaleError`)、`OutputFrame` の `snap`、`rect_to_physical`、`logical_size`(`NonIntegralLogicalSize`)、`logical_size_rounded`、`validate_layout`、Smithay の矩形のままの `EffectOps`、`geom_bridge` の変換と `vk_smithay::formats`、`drm_modifiers`、ネストのバッファの辺の丸め、`elements::scene` の `snap`。M2 の追記の `from_f64_rounded`、`ScaleSelector`(1.5 倍、移動の引数なし)、`repack`(`RepackError`、詰められなければ `resolve` が WARN)、`exact_scale`、`usable_area` と 368/120 の試験、`a_thousand_scale_changes_leave_no_gaps_and_every_window_reachable` と L3 の 100 回(`a_hundred_scale_changes_never_touch_kms_and_leave_the_census_as_it_was`)。
2. **追記 M1a の 1 の「変換は `geom_bridge` だけ」は、M2 のコードで守られていない**(決定との食い違い。ここには事実だけを書き、どうするかはユーザーの決定に回した)。`geom_bridge` を通さずに koke-geom と Smithay の幾何を行き来する所が、M2 で入った:
   - `app::windows::smithay_size`: ポリシーが決めた窓の大きさ(`Size<f64, GlobalLogical>`)を、configure に載せる Smithay の `Size<i32, Logical>` にする(`round`。丸めは決定 2 と同じ round half away from zero)。追記 M1a の 1 の「app は窓の幾何を手で変換しない」に当たる。
   - `app::tty::heads`: head のモードの大きさ(`Framebuffer`)を Smithay の `Mode` の大きさにする(`mode_size_to_smithay` を使わない)。
   - `app::ime::popup` の `input_popup_hit`: 押した位置(`GlobalLogical`)を、IM の popup の surface の Smithay の座標にする。
   - `app::popups::area_from`: 出力の矩形を、popup の親から見た Smithay の論理の矩形にする(内側へ丸める。ceil と floor)。
   - `app::layers::usable_area`: Smithay の `LayerMap` の zone を kokeWM の論理の矩形にする(出力の矩形にクランプ。追記 M2 の 5)。
   - `elements::scene` の窓の要素: 出力のスケールを `Scale::from(out.scale().as_f64())` で Smithay の `Scale<f64>` にする。
3. **追記 M2 の 4 の「1 回で当てる」の分担**: `State::outputs_changed` が自分で行うのは、layer の並べ直しと使える領域、窓が出力に付いて行くこと、surface の enter / leave と、描くスケール(fractional scale と `preferred_buffer_scale`)の送り直し、fullscreen と最大化の窓の覆い直し、lock、カーソルの画像の削減、描き直しまで。`repack` はその前に `app::profiles::resolve` が望む位置を決めるときに行い、描画状態の無効化は、バックエンドが出力を新しいシーンで `reconfigure` するときに行う(TTY は `TtyApp::lay_out_heads` の `relayout`、ネストは `follow_host`。ADR-011 の追記 M2)。バックエンドはその後で `outputs_changed` を呼ぶ。1 つの変化の中で全部が当たることは変わらない。

## 追記: M2 の完了でのユーザーの決定(2026-10-09)

照合の追記の 2 でユーザーに回したもの(案は git の外の `target/premerge/adr-status-proposal.md` の A6)に、ユーザーが推奨どおり両方で答えた(2026-10-09、「全部すすめで」)。これで追記 M1a の 1 を含めて確定した(ステータスの行)。

1. **単純な変換は `geom_bridge` の名前のある関数に移す**(A6 の (a)): M3-0 で、照合の追記の 2 のうち、`app::windows::smithay_size`、`app::tty::heads` のモードの大きさ、`app::ime::popup` の `input_popup_hit`、`elements::scene` の `Scale::from` の変換を、`geom_bridge` の名前のある関数にする(m3-plan 5 章の Z18)。丸めは今のまま(決定 2 の round half away from zero)。
2. **自分の丸めや clamp を持つ領域の計算は、その module に残してよい**(A6 の (b)): `app::popups::area_from`(内側への丸め)と `app::layers::usable_area`(出力の矩形へのクランプ)は、それぞれの module に残す。その中の型の変換(koke-geom と Smithay の `Point` / `Size` / `Rect` の行き来)だけを `geom_bridge` に通す(これも Z18)。追記 M1a の 1 の「変換は `geom_bridge` だけ」は、型の変換の規則と読む。
3. Z18 までは、HEAD のコードは照合の追記の 2 の 6 か所で追記 M1a の 1 から外れたまま。

## 追記: M3-0 の Z18(2026-10-09)

M2 の完了でのユーザーの決定の追記の 1 と 2 を、M3-0 の Z18 で入れた(m3-plan 5 章の Z18)。照合の追記の 2 の 6 か所は、どれも型の変換を `geom_bridge` の名前のある関数で行うようになった。丸めとクランプの中身は変えない。決定とステータスは変えない。

1. **足した関数**(kokewm-core の `geom_bridge`)
   - `global_size_to_smithay_rounded(Size<f64, GlobalLogical>) -> Result<Size<i32, Logical>, GeomError>`: ポリシーが決めた窓の大きさを、configure に載せる大きさにする。各辺を round half away from zero で丸め(決定 2。`global_point_to_smithay_rounded` と同じ丸め)、i32 に収まらなければ `Overflow`。koke-geom の `Size` は負の値と非有限値を作るときに断るので、この関数には来ない。
   - `global_rect_to_smithay(Rect<i32, GlobalLogical>) -> Rectangle<i32, Logical>`: 論理の矩形を辺のまま。面の論理の座標の矩形(popup の置ける区域。原点は親)にも使う(`global_point_from_smithay` が論理のずれにも使うのと同じ読み)。
   - `output_rect_from_smithay(Rectangle<i32, Logical>) -> Result<Rect<i32, OutputLogical>, GeomError>`: 出力の論理の座標の Smithay の矩形(layer map の zone)を `OutputLogical` の矩形にする。負の大きさは `NegativeSize`、i32 を超える辺は `Overflow`。
   - `render_scale_to_smithay(Scale120) -> Scale<f64>`: 出力のスケールを、Smithay の render element を作るスケール(両方の軸に同じ値)にする。n/120 のどれでも正確。
2. **6 か所**
   - `app::windows::smithay_size` はなくした。`State::client_size` が `global_size_to_smithay_rounded` を使う。i32 を超える大きさ(ポリシーが検査した大きさは `koke_policy::check::MAX_EXTENT` 以下なので来ない)は、WARN を出して 0(クライアントが決める)にする。前は `as i32` で飽和した。
   - `app::tty::heads::tty_output` のモードの大きさは `mode_size_to_smithay`。
   - `app::ime::popup` の `input_popup_hit`: popup の角から押した位置までのずれは `global_point_f64_to_smithay`、Smithay が返した surface の位置は `global_point_from_smithay` で渡す。差と和は koke-geom の値で計算する。
   - `elements::scene` の 3 か所の `Scale::from(out.scale().as_f64())` は `render_scale_to_smithay`。
   - `app::popups::area_from`: 内側への丸め(左と上は ceil、右と下は floor)は module に残し、丸めた辺で作った koke-geom の矩形を `global_rect_to_smithay` で渡す。整数の画素がなければ、左上の角の空の矩形(前と同じ)。
   - `app::layers::usable_area`: 出力の矩形へのクランプは module に残し、zone を先に `output_rect_from_smithay` で koke-geom の矩形にしてから、i64 で出力の原点を足してクランプする。koke-geom にできない zone は出力の全体にする(クランプが矩形にならないときと同じ扱い)。Smithay の layer map は zone の大きさを 0 以上にし、位置と大きさを同じ量だけ反対に動かすので、来ない。
3. **試験**: L0 の `geom_bridge::tests` に 5 本足した。`unrounded_global_sizes_round_half_away_from_zero`(0.5、1.5、2.49、2.5、0.49、i32 の端と、その外の `Overflow`、`Size` が断る負の値と非有限値)、`unrounded_global_offsets_pass_unchanged`(負の f64 のずれはそのまま)、`global_rectangles_convert_to_smithay`(負の位置と空の矩形)、`output_local_rectangles_convert_from_smithay`(負の大きさと `Overflow`)、`render_scales_are_exact_for_n_over_120`。窓の configure、popup の区域、layer の区域(368/120 の試験を含む)、IM の popup の当たりの既存の試験は、変えずに通った(kokewm-core の試験と GPU の試験の全部)。
4. 照合の追記の 2 と、ユーザーの決定の追記の 3(Z18 までは 6 か所が追記 M1a の 1 から外れたまま)は、ここで閉じる。6 か所のほかを新しく調べ直してはいない。

## 追記: M4 の波 2 の N5(2026-10-10)— 効果と概観の間の当たり

ADR-027 決定 5(当たりは論理の形で見る)の、波 2 で入れた部分。

1. **窓の効果の間**: fx の見た目の状態(開く、閉じる、最小化、wobbly、vswitch)は当たりを変えない。当たりは今までどおり `State::hit` が論理の位置と大きさで見る(fx は `hit` に何も渡さない)。
2. **概観のモードが開いている間**: `State::hit` は(lock でなければ)`Hit::Cover` を返し、ポインタはどのクライアントにも届かない(押しは窓を前に出さず、フォーカスも変えない)。開いたときにあるポインタの grab(押したままのクリック、移動とリサイズ、ドラッグ)はそこで終わる(ADR-027 の追記 13)。モードが閉じたら、ポインタはその下の surface へ戻る。モードの中の当たり(縮図や面を射影の逆、3×3 の homography の逆で窓の平面の UV に写す)はモードの中身と一緒に入れる(E9 から。koke-geom の `Homography` を使う)。

## 参照

- [設計書 §0(スケール)、§2.4 受け入れ基準(混在スケール)、§5.1、§5.3(koke-geom)、§6.8 複数画面・混在スケーリング、§7 テスト戦略(koke-geom)](../design/architecture-proposal.md)
- [docs/research/07-scaling-multimonitor.md](../research/07-scaling-multimonitor.md)(Coordinates A–C、Pitfalls、Test strategy)
- [M0 実装計画](../design/m0-plan.md)(koke-geom、テスト 4)
- [M1a 実装計画](../design/m1a-plan.md)(kokewm-core の drm_modifiers、geom_bridge、vk_smithay、elements::scene、大きさとスケール)
- ADR-003(レンダラ境界)、ADR-007(依存辺)、ADR-013(ネストした Wayland バックエンド)
- 追記 M2: [M2 実装計画](../design/m2-plan.md)(3 の 17、3 の 28、4.4、段階 2 の B2、B3、段階 5 の O2b、15.2 の B2 + O2a、15.5 の B3 と D1、15.9)、[設計書 §3.4、§6.8](../design/architecture-proposal.md)。コード: `crates/koke-geom/src/{scale,selector,repack}.rs`、kokewm-core の `app/profiles.rs`(`resolve`)、`app/output.rs`(`outputs_changed`)、`app/preferred_scale.rs`、`app/pointer_surfaces.rs`、`app/layers.rs`(`usable_area`)、`app/ipc/answer.rs`(`exact_scale`)。ADR-011(無効化)、ADR-019(窓の出力、出力の構成)、ADR-020(`outputs.toml`、kokectl)
- 追記 M3-0 の Z18: [M3 実装計画](../design/m3-plan.md)(5 章の Z18)。コード(kokewm-core): `geom_bridge.rs`、`app/windows.rs`(`client_size`)、`app/tty/heads.rs`(`tty_output`)、`app/ime/popup.rs`(`input_popup_hit`)、`elements/scene.rs`、`app/popups.rs`(`area_from`)、`app/layers.rs`(`usable_area`)
