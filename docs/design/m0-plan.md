# M0 実装計画(土台)

設計書 `architecture-proposal.md` v0.3 の §8 M0 を、実装できる粒度に落とした計画。M0 はバックエンド(DRM / Vulkan)を持たず、headless のテストだけで完結する。

改訂 3(2026-09-29): Codex のコードレビューを反映した。`SceneHistory::begin_frame` を `&mut self` にしてチケットに連番を持たせた(確定されなかったフレームは自動的に次を全面にする)、`EffectOps::Tex` を削除した、toplevel の台帳のハンドルを登録簿のレコード `WindowRecord` に移した、Census の snapshot をゲートで一時点の値にした。詳しくは ADR-005 / ADR-011 と `docs/architecture.md`。

改訂 2(2026-09-29): Codex による計画レビュー(条件付き No-Go → 9 点の修正で Go)を反映した。主な変更は、Census の `Send + Sync` 化、framebuffer-effect のテスト行列を Smithay の実際の意味論に合わせたこと、buffer age の定義と描画成功時だけの履歴確定、座標空間の細分化、非整数の論理サイズの API、fixture の有限ポンプ、並行作業のファイル所有。Retirement は M1a に、`BlurPlan` は M4 に移した。

## 完了条件

1. workspace が `kokewm-core`(lib)+ 薄い bin `kokewm` + L0 / L1 crate に分かれ、`scripts/check.sh`(`cargo test`、`cargo fmt --check`、`cargo clippy -D warnings`、依存ルール)が通る。
2. `EffectRenderer` が**実物の Smithay**(rev `928d4a9b222b2adcd739a2c60caf3e8f304a45a5`)に対して、`RecordingRenderer` と出力単位の view `RecordingOutputRenderer<'a>` の両方でコンパイルでき、`OutputDamageTracker::render_output` に渡せる。
   - M0 が保証するのは Renderer / Frame / EffectRenderer の境界だけ。クライアントのサーフェス描画(ImportMemWl など)や `DrmCompositor` との互換は M1a で保証する。
3. framebuffer-effect の要素について、`OutputDamageTracker` が「背景または要素自身の再 capture が必要なダメージ」に対して `capture_framebuffer → draw` の順で呼び、前面だけのダメージでは前回の backdrop を再利用することを、下のテスト行列で確かめる。
4. 永続シーン + buffer age の proptest(CPU ラスタ)が通る。
5. headless の Wayland サーバにテストクライアントが接続し、xdg_toplevel をマップ → 破棄 / 切断して、台帳(Census)が基準線に戻る。churn テストも通る。
6. M0 で確定する境界の ADR と、`docs/architecture.md`(現状の実装)が書かれている。

M0 の中は 2 段に分ける。M0a: workspace、koke-geom、koke-time、Census、RecordingRenderer、実 Smithay での effect テスト。M0b: history の proptest、headless の xdg ライフサイクル、ドキュメント。

## workspace

```
Cargo.toml              仮想 workspace(resolver 3、edition 2024、license GPL-3.0-or-later、rust-version 1.98)
clippy.toml             disallowed-methods: std::time::Instant::now、std::time::SystemTime::now、smithay::utils::Clock::now
scripts/check.sh        cargo test --workspace && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && scripts/check-deps.sh
scripts/check-deps.sh   許可した依存辺と、層ごとの禁止依存の照合(cargo tree)
crates/koke-time        L0
crates/koke-geom        L0
crates/koke-resource    L0(M0 は census だけ。retire は M1a、pool は M4)
crates/koke-render      L1(M0 は純粋な history モジュールだけ)
crates/kokewm-core      L2 / L3(elements、wm、app、testkit)
crates/kokewm           bin(main.rs だけ)
```

- すべての `.rs` の先頭に `// SPDX-License-Identifier: GPL-3.0-or-later`。
- workspace の lints: `unsafe_code = "deny"`(M1a の koke-gpu だけ許可する予定)。L0 / L1 crate は `#![warn(missing_docs)]`。
- Smithay は `[workspace.dependencies]` に `default-features = false` で置き、features は `kokewm-core` だけが指定する。M0 の features は `wayland_frontend` と `desktop` だけ。
- 依存ルール(check-deps.sh):
  - L0(koke-time / geom / color / anim / resource / timing): smithay、wayland-*、calloop、ash、gpu-allocator、pipewire、zbus、drm 系に依存しない。
  - L1(koke-gpu / koke-render): smithay、wayland-*、calloop、pipewire、zbus に依存しない。ash と gpu-allocator は koke-gpu 経由で許す(M1a)。
  - workspace 内の辺は設計書 §5.2 の表の部分集合であること。
- ライブラリのエラーは crate ごとの `thiserror` 型。`anyhow` は bin の `main.rs` だけ。
- 可視性: crate をまたいで使う型だけ `pub`。kokewm-core の `EffectRenderer` などは `pub(crate)`。testkit は `testkit` feature の下で `pub`(kokewm-core 自身のテストは self dev-dependency でこの feature を有効にする)。

## crate ごとの API

### koke-time(単調時刻)
```rust
pub struct MonoTime(Duration);             // CLOCK_MONOTONIC の絶対時刻。Ord、checked_add(Duration)、saturating_duration_since
pub trait Clock { fn now(&self) -> MonoTime; }   // &C、Rc<C>、Arc<C> にも実装
pub struct ManualClock;                    // new(start)、advance(d)(overflow は panic)、set(t)(過去の時刻は panic)
```
実時計(clock_gettime)は app 層の 1 か所に置く(M0 では作らない)。

### koke-geom(座標空間とスケールの算術)
座標空間(単位と座標系を区別する):
```rust
pub enum GlobalLogical {}   // 全出力を並べた論理座標
pub enum OutputLogical {}   // 1 出力の論理座標(原点は出力の左上)
pub enum OutputPhysical {}  // 1 出力の物理ピクセル。transform 適用後の向き(Smithay の Physical と同じ意味)
pub enum Framebuffer {}     // mode / スキャンアウトバッファの向きの物理ピクセル
pub enum Buffer {}          // クライアントのバッファ座標
pub struct Point<N, S>; pub struct Size<N, S>; pub struct Rect<N, S>;   // N = i32 / f64
```
- `Rect` は半開区間 `[left, right) × [top, bottom)`。幅・高さは 0 以上(負は構築時に拒否)。空矩形(幅か高さが 0)は許し、`is_empty()` で判定する。
- 整数演算の overflow は `Result`(暗黙の飽和はしない)。

スケール:
```rust
pub struct Scale120(NonZeroU32);           // wp_fractional_scale の wire 値(scale × 120)
impl Scale120 {
    pub const ONE: Self;                   // 120
    pub const MAX_WIRE: u32 = 120 * 16;
    pub fn from_wire(n: u32) -> Result<Self, ScaleError>;   // 1..=MAX_WIRE
    pub fn wire(self) -> NonZeroU32;
    pub fn as_f64(self) -> f64;
    pub fn ceil_int(self) -> NonZeroU32;   // wl_surface.preferred_buffer_scale 用
    pub fn logical_edge_to_physical(self, edge: i32) -> Result<i32, ScaleError>;  // edge × n / 120 を i64 で計算し、round half away from zero
    pub fn physical_edge_to_logical(self, edge: i32) -> Result<i32, ScaleError>;  // 逆方向(同じ丸め)
}
```
- 矩形の変換は「位置 + 丸めた幅」ではなく、4 辺を `logical_edge_to_physical` で個別に丸めて組み立てる。これで隣接する矩形の間に隙間も重なりも出ない。
- `from_f64_rounded`(設定ファイルの "1.5" など)は、設定を読む M2 で足す。

出力:
```rust
pub enum Transform { Normal, _90, _180, _270, Flipped, Flipped90, Flipped180, Flipped270 }
impl Transform {
    pub fn transform_size<N, S, T>(self, s: Size<N, S>) -> Size<N, T>;
    pub fn transform_rect_in(self, r: Rect<i32, Framebuffer>, container: Size<i32, Framebuffer>) -> Result<Rect<i32, OutputPhysical>, GeomError>; // 逆変換は inverse_transform_rect_in
}
pub struct OutputFrame { origin: Point<i32, GlobalLogical>, mode_size: Size<i32, Framebuffer>, scale: Scale120, transform: Transform }
impl OutputFrame {
    pub fn physical_size(&self) -> Size<i32, OutputPhysical>;                 // transform 適用後
    pub fn logical_size(&self) -> Result<Size<i32, OutputLogical>, NonIntegralLogicalSize>; // 割り切れないときはエラー
    pub fn logical_size_rounded(&self) -> Size<i32, OutputLogical>;           // physical_edge_to_logical で丸めた値(配置に使う)
    pub fn snap(&self, p: Point<f64, GlobalLogical>) -> Result<Point<i32, OutputPhysical>, GeomError>;
    pub fn rect_to_physical(&self, r: Rect<f64, GlobalLogical>) -> Result<Rect<i32, OutputPhysical>, GeomError>; // 辺ごとに丸める。出力に切り詰めない
}
pub fn validate_layout(outputs: &[Rect<i32, GlobalLogical>]) -> Result<(), LayoutError>;
```
- `validate_layout`: 出力がない場合は Ok。空矩形、重なり(重複を含む)、非連結はエラー。連結は「正の長さの辺を共有する 4 近傍」で判定する(角だけの接触は非連結)。
- スケールの選択(跨ぎウィンドウの ScaleSelector)は M2 で `wm` 側に作る。

### koke-resource::census(資源の数)
```rust
pub struct CensusKey(&'static str);        // 資源の種類は利用側が定義する
#[derive(Clone, Default)] pub struct Census;  // Arc 共有、Send + Sync。track(key) -> Tracked、track_bytes(key, bytes) -> Tracked、snapshot()
pub struct Tracked;                        // RAII。キーごとの Arc<Counter>(atomic)を持ち、Drop で数を戻す。Clone しない。Send + Sync
pub struct CensusSnapshot;                 // count(key)、bytes(key)、diff(&other)。0 件のキーと存在しないキーを同じとみなす(PartialEq も同じ)
```
- Drop はキーの map のロックを取らない(キーごとのカウンタを直接減らす)。Drop 中に利用者のコードへ再入しない。
- snapshot は一時点の値: 台帳と全 Tracked が共有するゲート(`RwLock<()>`)を、track / Drop は書き込み、snapshot は読み込みで取る。件数とバイト数の u64 の overflow / underflow は panic する(改訂 3)。

### koke-render::history(ダメージ履歴)
buffer age の定義(Smithay の `OutputDamageTracker` と同じ): age 0 は履歴なし(全面)。age k(≥ 1)は、現フレームのダメージに**直前の k − 1 フレーム**のダメージを足す。履歴が足りなければ全面。

```rust
pub struct DamageRing;                     // 直近のフレームのダメージを持つ。repair(current, age, full) -> Repair
pub enum Repair { Full(Rect<i32, OutputPhysical>), Partial(Vec<Rect<i32, OutputPhysical>>) }
pub struct FrameTicket;                    // begin_frame 時点の epoch と連番
pub struct SceneHistory;
impl SceneHistory {
    pub fn invalidate(&mut self);                                             // epoch を進め、次のフレームを全面にする
    pub fn begin_frame(&mut self, element_damage: &[Rect<i32, OutputPhysical>], full: Rect<i32, OutputPhysical>) -> (FrameTicket, Repair); // 以後シーンは不明扱い
    pub fn commit_drawn(&mut self, ticket: FrameTicket);                      // Frame::finish が成功したときだけ呼ぶ。最後に発行したチケット以外は無視
}
pub fn scanout_encode_damage(scene: &Repair, scanout_age_repair: &Repair, full: Rect<i32, OutputPhysical>) -> Repair;
```
- 無効化の理由(モード変更、セッション復帰など)は app 層のログと計測で扱い、koke-render には持ち込まない。
- CaptureHistory は M3(DamageRing を再利用する)。

### kokewm-core
- `elements`:
  ```rust
  pub(crate) trait EffectRenderer: Renderer {
      type Backdrop: Clone + 'static;            // finish() で解決される論理ハンドル
      type Ops<'a, 'f, 'b>: EffectOps<Error = Self::Error, Backdrop = Self::Backdrop>
      where Self: 'f, 'b: 'f, 'f: 'a;
      fn effects<'a, 'f, 'b>(frame: &'a mut Self::Frame<'f, 'b>) -> Self::Ops<'a, 'f, 'b> where 'b: 'f;
  }
  pub(crate) trait EffectOps {
      type Error; type Backdrop;
      fn capture_backdrop(&mut self, region: Rectangle<i32, Physical>) -> Result<Self::Backdrop, Self::Error>;
      fn draw_backdrop(&mut self, b: &Self::Backdrop, dst: Rectangle<i32, Physical>, damage: &[Rectangle<i32, Physical>]) -> Result<(), Self::Error>;
  }
  ```
  - EffectOps は L2 の Smithay アダプタ同士の契約なので、Smithay の `Rectangle<i32, Physical>` を使う。koke-geom への変換は M1a の vk_smithay が DrawOp を作るところで 1 回だけ行う。
  - `BackdropElement`: framebuffer-effect の要素。`impl<R: EffectRenderer> RenderElement<R>`。要素ごとに安定した一意の `Id` を持つ。capture_framebuffer で `capture_backdrop` を呼び、結果をエフェクトキャッシュのスロット `BackdropSlot<B>(RefCell<Option<B>>)` に置く。draw でスロットから取り出して `draw_backdrop`(スロットが空なら何も描かない。unwrap しない)。
  - ブラーの計画(`BlurPlan`)は M4 で足す。
- `wm`: `WindowRegistry<P>`(世代 ID `WindowId { index: u32, generation: u32 }`)。insert / remove / get / get_mut / iter(slot 順)/ len。古い ID は None。世代が u32 の最大に達したスロットは再利用しない。
- `app`: headless の `State`(CompositorState、XdgShellState、ShmState と各 Handler、`WindowRegistry<WindowRecord>`(`Window` と toplevel の Tracked を持つレコード)、Census)。
  - 台帳のキー: `clients`、`surfaces`、`toplevels`(role を持ってから破棄まで)。「マップ済み」は台帳ではなく状態として問い合わせる(`RendererSurfaceState::buffer().is_some()`)。
  - クライアントの Tracked は ClientData に、サーフェスの Tracked は `insert_if_missing_threadsafe` で data_map に置く。data_map は最後の `WlSurface` 参照が解放されたときに drop されるので、台帳の比較は dispatch とクリーンアップが収束した後に行う。
  - toplevel の破棄とクライアント切断のどちらの経路でも registry から外す。削除は冪等にする。
  - null バッファの commit による unmap は M0 の対象外(M2)。
- `testkit`(`testkit` feature):
  - `RecordingRenderer`: RendererSuper / Renderer / Frame / EffectRenderer を実装し、Frame の DrawOp(Clear、Solid、CaptureBackdrop、DrawBackdrop)をログに記録する。Frame はログを実際に借用する。`finish()` は `SyncPoint::signaled()` を返す。エラー型は `RecordingError` で、`fail_next_finish()` で次の `finish` を 1 回失敗させられる(改訂 3)。TextureId と Framebuffer は `Texture` を実装する。
  - `RecordingOutputRenderer<'a>`: `&'a mut RecordingRenderer` を持つ view。RendererSuper の GAT と `context_id()` を正しく委譲する。
  - `Fixture`: Display + State。UnixStream のペアでクライアントを接続する。`pump_until(pred)` は有限回(上限付き)のループで、client flush → server dispatch_clients → flush_clients → client の非ブロッキング read → dispatch_pending を繰り返し、収束しなければ `FixtureError::DidNotConverge`。クライアントのブロッキング roundtrip は使わない(同じスレッドでデッドロックするため)。
  - `TestClient`(wayland-client): マップの手順は、surface / xdg_surface / toplevel の作成 → バッファなしの初回 commit → サーバの configure → ack → shm バッファを attach して commit。破棄と切断(接続を drop)もできる。
  - `assert_census_eq!(base, now)`: 差分を読みやすく表示する。

### kokewm(bin)
`main.rs` だけ。M0 ではバックエンドがないので `--version` のみ。

## テスト

1. `effect_renderer_bound_compiles_for_recording_and_output_renderer`(kokewm-core 内の単体テスト。EffectRenderer は `pub(crate)` のため)
2. framebuffer-effect のテスト行列(実物の `OutputDamageTracker`。2 フレーム目以降は age 1):

   | 条件 | capture | effect の draw |
   |---|---|---|
   | 初回 | あり(draw より前) | あり |
   | 変化なし | なし(Frame 自体が作られない) | なし |
   | 背後の要素が変化(effect と重なる) | あり | あり |
   | effect 自身のダメージ・移動 | あり | あり |
   | 前面の要素だけが変化(effect と重なる) | なし | あり(前回の backdrop) |
   | effect と重ならない変化 | なし | なし |
   | effect の要素が消える / 出力サイズ・transform が変わる | 消えた場合はキャッシュが消える。出力の変化では全面なので、あり | あり(消えた場合はなし) |

   改訂 3 で、ADR-011 決定 6(レンダリング状態の無効化)の根拠となる行を足した:

   | 条件 | capture | effect の draw |
   |---|---|---|
   | buffer age 0 だけ | なし | あり(古い backdrop を全面に) |
   | `OutputDamageTracker` を作り直す | あり | あり |
   | 描画の失敗の次のフレーム | あり(キャッシュは失敗時に捨てられる) | あり |
   | effect の `Id` を付け替える(age 1 / 0) | あり(新しい `Id` で) | あり(古い backdrop は描かない) |

3. `persistent_scene_plus_age_matches_full_redraw`(proptest。age は独立な乱数ではなく、複数の swapchain スロット(1〜6 個)を順に使ったときの「最後に使ったフレーム」から計算する。invalidate、確定しなかったフレーム、描画の失敗、描いたが提示しなかったフレームを混ぜる)
4. koke-geom: Scale120 の網羅(n∈30..=480、edge∈±16384)、1.0 / 1.25 / 1.5 / 1.75 / 2.0 の対応表、負の辺の丸め、隣接出力の間に 1px の隙間 / 重なりがないこと、transform 後の矩形と往復、snap の冪等性、validate_layout の各ケース、overflow が Err になること
5. koke-resource: Tracked の Drop で基準線に戻る、別スレッドで Drop しても数が合う、並行する track / Drop 中の snapshot が一貫している、overflow の panic、0 件のキーの正規化
6. koke-time: ManualClock の advance / set(過去は panic)、MonoTime の演算
7. wm: 古い ID で get / remove が None、世代の上限、iter の順序
8. headless: xdg_toplevel のマップ(configure → ack → attach)、破棄、役割だけの破棄、クライアント切断、churn(200 回。各反復で台帳の件数を確かめる)の後に台帳が基準線に戻る。わざと `WlSurface` や `Window` の複製を保持して、該当する項目が戻らないこと(検出器の自己テスト)

## 並行作業の進め方

- **統合担当(メインのセッション)だけが編集する共有ファイル**: ルートの `Cargo.toml`、`Cargo.lock`、各 crate の `Cargo.toml`(下の例外を除く)、`crates/kokewm-core/src/lib.rs`、`scripts/`、`docs/design/`、`docs/architecture.md`。
  - 例外: wm / app 担当は `crates/kokewm-core/Cargo.toml` の `[dependencies]` に `koke-resource.workspace = true`(と必要なら `koke-time`)を足してよい。
- 作業者は git の index を触らない(add / commit / reset / checkout / stash をしない)。
- 作業者は自分の担当 package だけを `cargo test -p` / `cargo clippy -p <pkg> --all-targets -- -D warnings` / `cargo fmt -p` で確認する。`--offline` を付ける。`CARGO_TARGET_DIR` は作業者ごとに分ける。
- 依存順:
  ```text
  段 1(並行): koke-geom | koke-time + koke-resource::census | kokewm-core の elements + testkit/recording(effect テスト)| ADR
  段 2: koke-render::history(koke-geom の後)| kokewm-core の wm + app + testkit/fixture・client(census と elements の後)
  段 3: 統合担当が workspace 全体で check.sh、Codex のコードレビュー、docs/architecture.md
  ```
- ファイルの所有:
  - geom 担当: `crates/koke-geom/**`
  - time/resource 担当: `crates/koke-time/**`、`crates/koke-resource/**`
  - elements 担当: `crates/kokewm-core/src/elements/**`、`crates/kokewm-core/src/testkit/recording.rs`
  - history 担当: `crates/koke-render/**`
  - wm/app 担当: `crates/kokewm-core/src/{wm,app}/**`、`crates/kokewm-core/src/testkit/{fixture,client}.rs`、`crates/kokewm-core/tests/**`
  - ADR 担当: `docs/adr/**`
  - `crates/kokewm-core/src/testkit/mod.rs` は統合担当が先に書き、各モジュールを宣言しておく。

## M0 で書く ADR

M0 で実際に確定する境界だけを書く。残りは、その機能を実装するマイルストーンで書く。

- ADR-001 ライセンス(GPL-3.0-or-later)とコードの出自(GPL プロジェクトはアイデアのみ)
- ADR-002 Smithay の追従方針(rev ピン、更新の周期、ソフトフォークの条件)
- ADR-003 レンダラ境界(renderer 側のアクセサ `EffectRenderer`、出力単位の view、display list と 1 submit の方針)
- ADR-005 資源の数え方(Census と RAII の Tracked、基準線テスト)
- ADR-007 crate の切り出し基準と、許可する依存辺
- ADR-011 ダメージ履歴(buffer age の定義、シーン / スキャンアウト / キャプチャの分離、成功時だけの確定)
- ADR-012 座標空間と丸め(空間の型、Scale120、辺ごとの丸め、非整数の論理サイズ)

## M0 の後に回したこと

コードレビューで出た低重要度の指摘のうち、M0 では直さず後のマイルストーンで扱うもの。

- Census の並行テストは負荷をかけて torn snapshot を探す方式なので、旧実装でも運よく通る可能性がある。`loom` か、更新の途中に同期点を入れたテストで決定的にする(M1a で retire を足すとき)。
- persistent_scene の proptest は、確定しなかったフレームのスロットを age 0 に戻している。「使われなかったスロットが内容と age を保つ」経路(`Unused`)を足す(M1a でスワップチェーンと結合するとき)。
- `FrameTicket` を発行した `SceneHistory` に結びつける(出力ごとの ID)。出力を複数持つ M1a で、app 層の取り違えが起きうるなら足す。
