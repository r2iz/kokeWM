# ADR-007: crate の切り出し基準と、許可する依存辺

- ステータス: 承認済み(2026-09-29)。M1a、M2、drm-ffi の写しの追記は M2 の完了(2026-10-08)で実装と照らして確定。M3-0 の追記(2026-10-09)あり(crate と依存の 1–2 は M3 の完了で確定するとしていた。M3 の P2 と P5 の追記と一緒に、2026-11-20 の M7 のマージで確定した: ユーザーの答え Q1 の (a)、judgment-log 121.10 の J-8259)。M3 の P2 の追記(2026-10-10)あり: koke-dbus を作った(async-io を直接の依存に足し、koke-time に依存しない、`unix:path=` だけを受ける)。M3 の R1 の追記(2026-10-10)あり: kokewm-core の rustix に feature `rand`(xdg-foreign の handle)。M3 の P5 の追記(2026-10-10)あり: koke-pipewire を作った(pipewire だけ、libspa は再公開を使う、`connect_fd`、`check-deps.sh` の PipeWire の既定の remote の検査、feature `testing`)。M4 の N1 と G5 の追記(2026-10-10)あり: koke-anim を作った(thiserror)、koke-resource が koke-time と thiserror を使う、`check-deps.sh` の koke-anim の時計の検査。M4 の波 1 の統合の追記(2026-10-10)あり: koke-render → koke-time。M4 の G2 の追記(2026-10-10)あり: koke-geom → glam(面の写像。glam の型は公開の API に出さない)

## 背景

- kokeWM は「小さく定義のはっきりしたライブラリを作り、それを組み合わせる」方針で作る。下位の層は汎用にし、アプリ固有の知識は上位(app 層)に置く。
- ただし crate を細かく分けすぎると、M0 の段階で境界が固まり、変更のたびに複数の Cargo.toml と公開 API を直すことになる。
- 純粋な層(L0)が Smithay や Vulkan に依存しないことは、レビューだけでは守りきれない。コンパイラと CI に強制させたい。
- v0.2 では testkit を別 crate `koke-testkit` にしていたが、エフェクト拡張トレイトは `kokewm-core` の中で `pub(crate)` として定義するので、別 crate の `RecordingRenderer` からは実装できなかった(v0.3 で修正)。

## 決定

1. **crate に分けるのは、依存の禁止をコンパイラに強制させたい最小限のものだけにする。**
   - それ以外は `kokewm-core` の中の `mod`(`pub(crate)`)で始め、2 つ目の利用者が現れたとき、またはリファクタリングのセッションで切り出す。
   - crate を作るのは、その crate を最初に使うマイルストーンにする。使わない crate を先に作らない。
2. **M0 の構成**:
   | crate | 層 | M0 の中身 |
   |---|---|---|
   | koke-time | L0 | `MonoTime`、`Clock`、`ManualClock` |
   | koke-geom | L0 | 座標空間とスケールの算術(ADR-012) |
   | koke-resource | L0 | `census` だけ(retire は M1a、pool は M4) |
   | koke-render | L1 | 純粋な `history` モジュールだけ(ADR-011) |
   | kokewm-core | L2 / L3 | `elements`、`wm`、`app`、`testkit` |
   | kokewm | bin | `main.rs` だけ |
   - koke-resource は 1 crate の中に census / retire / pool の 3 モジュールを置き、公開トレイトを分ける。
3. **bin crate `kokewm` は薄くする。** `main.rs` は引数と環境を読み、`kokewm-core` の起動関数を呼ぶだけにする。統合テストと testkit が同じコードを起動できるように、中身はすべて `kokewm-core` に置く。
4. **testkit は `kokewm-core` の中のモジュールにする。** `testkit` feature の下で `pub` にし、`kokewm-core` 自身のテストは self dev-dependency でこの feature を有効にする。
5. **許可する依存辺を表で決め、`scripts/check-deps.sh` で照合する。**
   | crate | 依存してよい workspace crate |
   |---|---|
   | koke-time / koke-geom / koke-color | なし |
   | koke-anim | koke-time、koke-geom |
   | koke-resource / koke-timing | koke-time |
   | koke-gpu | koke-resource(+ ash、gpu-allocator) |
   | koke-render | koke-gpu、koke-color、koke-geom、koke-resource |
   | kokewm-core | すべての L0 / L1 crate(+ smithay など) |
   | kokewm | kokewm-core(+ anyhow) |
   - L0 は smithay、wayland-*、calloop、ash、gpu-allocator、pipewire、zbus、drm 系に依存しない。
   - L1 は smithay、wayland-*、calloop、pipewire、zbus に依存しない。ash と gpu-allocator は koke-gpu 経由で許す(M1a)。
   - 依存は上の層から下の層へのみで、循環は禁止する。
   - エフェクト拡張トレイトは、それを必要とする `elements` 側が定義する(ADR-003)。
6. **可視性とエラー**
   - crate をまたいで使う型だけを `pub` にし、既定は `pub(crate)` にする。L0 / L1 crate は `#![warn(missing_docs)]`。
   - ライブラリのエラーは crate ごとの `thiserror` の型にする。`anyhow` は M0 では bin の `main.rs` だけで使う。
7. **workspace 共通の規則**: `unsafe_code = "deny"`(M1a の koke-gpu だけ許可する予定)。`clippy.toml` で壁時計(`Instant::now`、`SystemTime::now`、`smithay::utils::Clock::now`)を禁止する。`scripts/check.sh` で test、fmt、clippy(`-D warnings`)、依存ルールをまとめて検査する。

## 検討した代替案

- **最初から細かく crate に分ける**(v0.1 の構成): 使い方が固まる前に公開 API が増え、変更の負担が大きい。
- **すべてを bin crate の中に置く**: bin の中で定義したトレイトは別 crate から実装できず、統合テストからも使いにくい。
- **testkit を別 crate にする**(v0.2): 上の理由で M0 の最初のテストが書けなかった。
- **koke-resource を koke-census / koke-pool / koke-retire の 3 crate に分ける**(アーキテクチャレビューの指摘): レビュー自身が許容していた「1 crate 3 モジュール + 公開トレイトの分離」を選び、M0 の crate 数を抑えた。
- **依存の図を手で書いて管理する**: 実装とずれる。許可する辺を表にして CI で照合し、図は `cargo tree` から生成する。

## 結果

- 良い点
  - L0 / L1 が Smithay や Wayland に依存しないことを、CI が機械的に保証する。
  - `kokewm-core` の中のモジュールは、境界が固まるまで気軽に作り直せる。
- 悪い点・影響
  - `kokewm-core` が大きくなる。モジュール間の依存はコンパイラが強制しないので、レビューとリファクタリングのセッションで守る。
  - 新しい crate を足すときは、`check-deps.sh` の表と設計書 §5.2 を同時に更新する必要がある。

## 追記: M1a(2026-09-29)

M1a 実装計画の第 4 版に基づく草案。M1a の完了(CP5)で、実装と照らして確定する。決定 1(使うマイルストーンで crate を作る)に従って、M1a で次のように広げる。

1. **M1a の構成**
   | crate | 層 | M1a で足す中身 |
   |---|---|---|
   | koke-resource | L0 | `retire`(純粋。ADR-005 の追記) |
   | koke-gpu | L1 | 新規。Vulkan デバイスを所有し、GPU オブジェクトがそれを使う全 submit より長生きすることを保証する。workspace で唯一、unsafe を(モジュール単位で)許す(ADR-014)(2026-10-01 の注: koke-gpu の外の許可は関数 1 つずつで、koke-render の `PipelineKind::shaders` と kokewm-core の `ShmBuffer::copy_rows`。下の 5) |
   | koke-render | L1 | `history` に加えて、公開の `ops::DrawOp<T>`、純粋な `plan`、CPU リファレンス `reference`(feature `testing`)、GPU の実行部、シェーダ |
   | kokewm-core | L2 / L3 | `drm_modifiers`、`geom_bridge`、`vk_smithay`、`backend::{nested, tty}`、`output`、`elements::scene`、app の配線、testkit の追加 |
   | kokewm | bin | 引数を kokewm-core に渡すだけ。e2e テスト(feature `e2e`) |
   - `vk_smithay` は kokewm-core の中のモジュールのまま置く(設計書 §3.2 の「後で `koke-vk-smithay` crate に切り出す」は、2 つ目の利用者が現れたときに行う)。
2. **koke-color は M1b に移す(承認済み、2026-09-29)。** M1a の出力は SDR だけで、encode は clamp だけなので、色の定義を使う箇所がない(ADR-004)。M1a の koke-render は koke-color に依存しない。依存の許可表の辺(koke-render → koke-color)はそのまま残す。
3. **依存の表**(`check-deps.sh` で照合する)
   | crate | 依存してよい workspace crate | 外部 crate |
   |---|---|---|
   | koke-resource | (koke-time は許可のまま。M1a では使わない) | なし |
   | koke-gpu | koke-resource | ash、gpu-allocator、rustix、thiserror、tracing(feature `testing` の間だけ gbm) |
   | koke-render | koke-gpu、koke-geom、koke-resource(koke-color は M1b) | thiserror、tracing |
   | kokewm-core | koke-time、koke-geom、koke-resource、koke-gpu、koke-render | smithay、wayland-client、wayland-protocols、calloop、calloop-wayland-source、rustix、nix、drm-ffi、thiserror、tracing |
   | kokewm | kokewm-core | anyhow、tracing、tracing-subscriber |
   - L1 の禁止リスト(smithay、wayland-*、calloop、pipewire、zbus、input、udev、libseat)は変えない。gbm は L1 で許す。
   - 辺、外部 crate の許可リスト、L0 / L1 の禁止リストは、通常の依存と build-dependencies の両方を調べる(`cargo tree -e normal,build`)。dev-dependencies は意図して調べない。テストのバイナリにしか入らず、テストは他の層のテスト支援を使ってよいため(例: koke-render のテストが koke-gpu の `testing` を使う)。
   - wayland-client は kokewm-core の通常の依存にする(M0 では testkit だけの optional だった)。ネストのホストとの接続に使う(ADR-013)。
   - `anyhow` は bin だけに許す(決定 6 のまま)。app の起動関数は thiserror の `LaunchError` を返し、bin は `LaunchError::exit_code()` の終了コードで終える(anyhow の Err を main から返すと、終了コードが常に 1 になるため)。
4. **外部依存とバージョンの固定**(オフラインで解決できることを確認済み)
   - `ash = "=0.38.0"`(Smithay と同じ。features は `loaded`、`debug`、`std`)、`gpu-allocator = "=0.28.0"`(既定の features は d3d12 / metal を引き込むので `vulkan`、`std` だけ)、`gbm = "=0.18.0"`(koke-gpu の feature `testing` と dev-dependency だけ)。
   - `rustix = "1.1.5"`(features は crate ごと)、`nix = "0.31.3"`(`signal`。posix_spawn と waitpid。calloop の signals で既にロックに入っている)、`calloop = "0.14.4"`(Smithay と同じ版、`signals`)、`calloop-wayland-source = "0.4.1"`、`wayland-protocols = "0.32.13"`(`client`、`server`、`staging`、`unstable`)、`tracing-subscriber = "0.3.23"`(bin だけ)。
   - `drm-ffi = "=0.9.1"`(kokewm-core の通常の依存。`output::drm::kms` が AUTH_MAGIC(0) で、断られた modeset が DRM のマスターを失ったためかを確かめる。テストでは `drm::control::Mode` を作るのにも使う。Smithay の drm 0.14.1 を通して Cargo.lock に既にある)。段階 4 の CP4 のレビューで、テストだけの依存から移した(ADR-016 決定 7)。
   - ネットワークから取得したのは `libseat 0.2.3`、`libseat-sys`、`input 0.10.0`、`input-sys` の 4 つだけ(2026-09-29 に許可)。段階 4 の Cargo.lock が固定したのは `libseat 0.2.4` と `libseat-sys 0.2.0`(どちらもキャッシュにあった。システムの libseat 0.9.3 をリンクする)。Smithay の `backend_session_libseat`(M1a の TTY)と `backend_libinput`(M2)が要求する。
5. **unsafe の検査**(決定 7 の実体。方針は ADR-014)
   - workspace の `unsafe_code = "deny"` は変えない。全 crate が `[lints] workspace = true` を持つことを確かめる。
   - `(allow|expect|warn)(... unsafe_code` を、テストも含めて grep する(複数行に分かれた属性も含む)。`crates/koke-gpu/` の外にあれば失敗にする。外で唯一許すのは、koke-render の `src/plan.rs` の `PipelineKind::shaders` に付けた `#[allow(unsafe_code, reason = ..)]`(コミットした SPIR-V を `ShaderCode::from_validated_words` で包む。ADR-014 決定 1)。koke-gpu の中で許すのは、`src/lib.rs` の `#[allow(unsafe_code)]` を直前に置いた `mod <名前>;`(device、diagnostics、dmabuf、image、memory、pipeline、submit、sync。`pub mod` は不可)と、S1 の `tests/spike_gate.rs` だけにする。(2026-10-01、ADR-014 の「追記: M1a 段階 5」の 5 で変えた: koke-gpu の外の許可は、koke-render の `PipelineKind::shaders` と、kokewm-core の `src/vk_smithay/renderer/shm.rs` の `ShmBuffer::copy_rows`(`pub(super) fn copy_rows(` に直接付いたもの)の 2 か所になり、`check-deps.sh` は表 `allowed_sites` で、関数に直接付いたものを各 1 回だけ許す)
   - `crates/*/Cargo.toml` に `unsafe_code` のキーがあれば失敗にする。
6. **features の検査**
   - テスト用の features は、`scripts/test-features.sh` の 1 か所にだけ書く: koke-gpu と koke-render の `testing` / `gpu-tests`、kokewm-core の `testkit` / `gpu-tests`、kokewm の `e2e`。
   - 製品の `kokewm` の各パッケージの有効な features(`cargo tree -p kokewm -e normal --prefix none --format '{p} [{f}]'`)に、テスト用の features が現れないことを確かめる。`-e features` の順方向の木は根のパッケージが有効にした features を示さないので使わない。
   - `scripts/check.sh` は、テスト用 features を有効にした clippy も回す(GPU テストと e2e をコンパイルして lint するが、実行しない)。
   - e2e の対象の kokewm は、製品の features だけで別の target ディレクトリにビルドする(features の統合で testkit 入りの kokewm を試さないため)。
7. **形式の型の検査**: koke_gpu の形式の型(`Fourcc`、`Modifier`、`ModifierInfo`、`FormatTable`)の参照が、`crates/kokewm-core/src/vk_smithay/` の外にあれば失敗にする。(注 2026-10-22、M5b の波 5 の E6、J-3177: kokewm の試験 `crates/kokewm/tests/`(e2e)は除く。試験のクライアントが dev-dependency の koke-gpu で自分の NV12 と RGB10 の dmabuf を作り、製品の型の写しはしない。)
   - コメントを除いてから、`koke_gpu::<型>` のパスと、koke_gpu を含む `use` 文を `;` まで調べる。koke_gpu の別名と glob も失敗にする。
   - 他の crate の再公開や、vk_smithay の中の型の別名を経由する参照は検査しない。コードレビューで見る。
   - kokewm-core の中の形式の型は、Smithay の drm_fourcc(`Fourcc`、`Modifier`、`FormatSet`)に統一し、変換は `vk_smithay::formats` だけで行う(ADR-012 の追記)。
8. **Smithay の features の変更**(ADR-002 決定 1 の一覧を広げる。features は kokewm-core だけが指定する)
   - 段階 1 から: `wayland_frontend`、`desktop`、`backend_drm`、`backend_gbm`。段階 4(TTY)で `backend_session_libseat` を足す。`backend_udev` と `backend_libinput` は M2。
   - 設計書 §3.1 の一覧から `backend_x11` と `renderer_pixman` を外す(X11 ネストの廃止。ADR-013)。
   - 有効にしてはならないもの: `renderer_gl`、`renderer_glow`、`renderer_multi`、`renderer_pixman`、`backend_winit`、`backend_x11`、`backend_egl`、`backend_vulkan`、`use_system_lib`、`xwayland`。
     - `use_system_lib` と `backend_egl` が同時に有効だと、`ImportAll` の blanket impl が `ImportEgl` を要求するように変わる(`SU/src/backend/renderer/mod.rs:706-744`)。`backend_x11` は `backend_egl` を有効にする(`SU/Cargo.toml:94`)。
   - `check-deps.sh` は、製品と `--all-features` の両方の `cargo tree --workspace -e normal --prefix none --format '{p} [{f}]'` から smithay の有効な features を読み、この一覧のどれかがあれば失敗にする。

## 追記: M2(2026-10-03)

M2 実装計画(`docs/design/m2-plan.md`)の 3 の 9 と 3 の 39、4.1、段階 0 の P3 に基づく草案。ステータスは変えない(計画の P1。M1a / M1b の完了の文書と一緒に後で確定する)。M2 の完了で実装と照らして確定する。

1. **契約の区分**(層に足す)
   - 他のプロセスと共有する語彙を持つ crate を「契約」と呼ぶ: `koke-policy`(WM のポリシーの契約。唯一のスキーマは `proto/kokewm/policy/v1/` の `.proto`)と `koke-ipc`(kokectl と kokeWM の間の要求と応答と行の区切り)。
   - workspace の依存は koke-time だけ(`koke-policy` の `session` の期限)。koke-ipc は workspace の crate に依存しない。
   - L0 と同じ禁止リスト(smithay、wayland-*、calloop、ash、gpu-allocator、pipewire、zbus、drm 系、gbm、input、udev、libseat)を、推移的に検査する。
   - app の語彙(窓、出力、フォーカス、バインド)は契約に出してよい。kokewm-core の内部の型(Smithay の型、`WindowId`、koke-geom の型)は出さない。変換は app の `policy::bridge` の 1 か所(計画 3 の 10)。
   - `koke-policy` の中で、`contract`(DTO)は prost を見ず、`wire` だけが prost を見る。`check-deps.sh` は、`src/contract.rs` と `src/contract/` の下のファイルで、コメントを除いた `prost`(`prost_types` などを含む)の名前を落とす。
   - 契約の crate も `#![warn(missing_docs)]` にする(決定 6 の L0 と同じ)。
2. **M2 の構成**(決定 1 のとおり、crate は使う段階で作る。下の表は `check-deps.sh` の行で、crate がまだなければ何も検査しない)
   | crate | 層 | 作る段階 | 依存してよい workspace crate | 外部 crate |
   |---|---|---|---|---|
   | koke-timing | L0 | 段階 1 の F1a | koke-time | なし |
   | koke-policy | 契約 | 段階 1 の A3(wire は W1) | koke-time | prost、thiserror |
   | koke-ipc | 契約 | 段階 3 の D10 | なし | serde、serde_json、thiserror |
   | kokewm-core | L2 / L3 | — | 既存 + koke-timing、koke-policy、koke-ipc | 既存 + xcursor、toml、serde |
   | kokectl | bin | 段階 3 の D10 | koke-ipc | anyhow |
   - `anyhow` は bin(kokewm と kokectl)だけに許す。kokectl は kokewm-core に依存しない(IPC の語彙だけで話す)。
   - koke-anim の行は M0 からの予約のまま(M2 では作らない)。
3. **外部依存とバージョン**(2026-10-03 に、計画の形の骨の crate を置いた写しの workspace でオフラインに解決できることを確かめた。`[workspace.dependencies]` に置き、使う crate が `.workspace = true` で選ぶ)
   - `xcursor = "0.3.11"`(MIT。カーソルのテーマ。段階 1 の A6)、`toml = "1.1.6"`(既定の features。`outputs.toml` を `--save` で書くので display も要る。A8、O2)、`serde = "1.0.228"`(`derive`。解決は 1.0.229)、`serde_json = "1.0.149"`(解決は 1.0.151。D10)、`prost = "0.14.4"`(W1)、`prost-build = "0.14.4"`(koke-policy の dev-dependency だけ。生成物は木に入れ、試験が生成し直して比べ、`KOKE_REGEN=1` で書き直す。protoc 36.1 はその試験だけが使う)。
   - prost-build を通常の依存や build-dependencies に置くと、外部依存の許可リストにないので `check-deps.sh` が落とす(dev-dependencies は追記 M1a の 3 のとおり検査しない)。
   - 入れないもの: zbus(M3)、smithay-drm-extras、notify(設定の見張りは rustix の inotify)。
4. **rustix の features**: kokewm-core に `net` を足す(段階 0 から)。testkit の `host_input` の守りの `SO_PEERCRED`、段階 3 の socketpair(`ClientCaps`)と X のソケットに使う。
5. **Smithay の features**: 段階 0 と 1 で足すものはない(xkbcommon と cursor-icon は Smithay の必須の依存で、段階 1 のプロトコルは `wayland_frontend` の中にある)。`backend_libinput` と `backend_udev` は段階 2 の B5(TTY の入力)で足す(追記 M1a の 8 の予定のまま)。有効にしてはならない一覧は変えない。
6. **検査の確かめ**: 新しい行と規則は、写しの workspace に計画の形の骨の crate を置いて `check-deps.sh` を回して確かめた。計画の形は通り、次は落ちる: `contract` が prost を名指す(`contract.rs` と `contract/` の下の両方)、koke-ipc → anyhow、koke-policy → koke-geom、koke-policy → calloop、koke-policy の build-dependency の prost-build、koke-timing → serde。dev-dependency の prost-build と、コメントの中の prost は通る。

## 追記: drm-ffi の写し(2026-10-08)

ユーザーの決定(2026-10-08。M2 の Codex の束 B3 の UD1 を推奨のまま「(a)」)。決定の理由と patch の中身は ADR-002 の追記(drm-ffi の写しと patch)と `third_party/drm-ffi/README.md`。

1. **依存の表は変えない。** kokewm-core の外部依存 `drm-ffi`(追記 M1a の 4 の `=0.9.1`)も、`[workspace.dependencies]` の版のピンも、`check-deps.sh` の表の行もそのまま。
2. **path の依存への差し替え**: workspace の `[patch.crates-io]` の `drm-ffi = { path = "third_party/drm-ffi" }` が、crates.io の drm-ffi を kokeWM の patch を当てた写しに差し替える。kokewm-core と Smithay の直接の依存と、drm 0.14.1(Smithay と gbm の下)の依存が同じ写しを使う(`cargo tree -i drm-ffi` で確かめた)。
   - `Cargo.lock` の変化は、drm-ffi の項目から `source` と `checksum` が消えることだけ(path の項目になる)。他の依存は同じ版のままオフラインで解ける。ネットの取得はない。
   - 写しは workspace の member ではない(Smithay の写しと同じ。`cargo fmt --all`、clippy、`check-deps.sh` の member の表の外)。`check-forbidden.sh` はこの木も見る。
3. **ライセンスと unsafe**: 写しは MIT(`third_party/drm-ffi/LICENSE`)のままで、kokeWM の SPDX のタグは付けない(ADR-001 の決定 3 の許諾の範囲)。kokeWM の crate の外なので、workspace の `unsafe_code = "deny"` と追記 M1a の 5 の検査はかからない。patch は本番のコードに unsafe を足さない(もとの ioctl の unsafe のブロックを閉包の中へ移しただけ)。足した unsafe は、試験のビルドだけの偽のカーネルの書き込み 1 か所。
4. **検査**: `check.sh` が、写しの試験(`cargo test --offline -p drm-ffi`。member でないので名前で選ぶ)と、`kokewm.patch` の逆当て(`patch --dry-run --reverse`。Smithay の写しと同じ)を回す。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、m1b-plan.md 10 章で M1b に書く予定だった追記(koke-color。書いていなかった)を含めて、HEAD(96b6baf)のコードと照らした。`check-deps.sh` は HEAD で通る。決定は変えない。

1. **koke-color(M1b、L0)**: 決定 1 のとおり、使う M1b で作った。外部の依存は thiserror だけ(`ColorError`)で、`#![warn(missing_docs)]`。比較の指標 `metrics` は feature `testing` の下(`#[cfg(any(test, feature = "testing"))]`)にあり、`testing` は `scripts/test-features.sh` の `TEST_FEATURES` と、`check-deps.sh` の製品で禁じる features に入れた。辺 koke-render → koke-color と kokewm-core → koke-color は、決定 5 の表と `check-deps.sh` の `allowed` で許可済みのものを使う(追記 M1a の 2 の「M1a の koke-render は koke-color に依存しない」は M1b で終わった)。
2. **HEAD の直接の依存**(通常と build。`cargo tree -e normal,build --depth 1`)
   | crate | workspace の crate | 外部の crate |
   |---|---|---|
   | koke-time、koke-resource | なし | なし |
   | koke-geom、koke-color | なし | thiserror |
   | koke-timing | koke-time | なし |
   | koke-policy | koke-time | prost、thiserror |
   | koke-ipc | なし | serde、serde_json、thiserror |
   | koke-gpu | koke-resource | ash、gpu-allocator、rustix、thiserror、tracing |
   | koke-render | koke-color、koke-geom、koke-gpu、koke-resource | thiserror、tracing |
   | kokewm-core | koke-time、koke-timing、koke-geom、koke-color、koke-resource、koke-gpu、koke-render、koke-policy、koke-ipc | smithay、wayland-client、wayland-protocols、calloop、calloop-wayland-source、rustix、nix、drm-ffi、thiserror、tracing、xcursor、toml、serde |
   | kokewm | kokewm-core | anyhow、tracing、tracing-subscriber |
   | kokectl | koke-ipc | anyhow |
   - koke-resource はまだ koke-time を使わない。koke-anim は作っていない。
3. **drm-ffi の使い道**(追記 M1a の 4 は、AUTH_MAGIC(0) とテストの `Mode` だけを挙げる): M1b から `backend::tty::kms` が HDR_OUTPUT_METADATA の blob を作って壊し(`create_property_blob`、`destroy_property_blob`)、書いた値を読み直す(`get_properties`)。`backend::tty::color::hdr_metadata` はその型(`hdr_output_metadata`)を使う。M2 の波 9 から `backend::tty::card` の `ConnectorReading` が、probe しない GETCONNECTOR を自分で出す(`drm_ffi::mode::get_connector`。drm-rs の `get_connector` が mode のないコネクタを読むたびに probe したため。S6a)。どれも外部の依存の許可の中で、表は変わらない。workspace と kokewm-core の `Cargo.toml` の drm-ffi の注は、まだ AUTH_MAGIC の確かめ(と試験の `Mode`)だけを書く。
4. **rustix の features**(追記 M2 の 4): kokewm-core は `time`、`fs`、`pipe`、`event`、`net`、`process`(`process` も M2 で足した: IPC のソケットの持ち主の `getuid` と、監督するサービスの pidfd)。koke-gpu は `fs`、`mm`、`event`。kokectl の rustix(`net`)は試験だけの dev-dependency。
5. **テスト用の features**(追記 M1a の 6): `TEST_FEATURES` は `koke-color/testing,koke-gpu/gpu-tests,koke-render/gpu-tests,kokewm-core/gpu-tests,kokewm/e2e`(`gpu-tests` は `testing` / `testkit` を含む)。製品の検査は、`check-deps.sh` の `product_forbidden_features` が禁じる features を名前で持つ(M1a から。M1b で koke-color の `testing` を足して 8 つ)。
6. **unsafe の許可**(追記 M1a の 5)と **Smithay の features**(追記 M1a の 8、追記 M2 の 5)は、追記のとおり。koke-gpu の外の許可は koke-render の `PipelineKind::shaders` と kokewm-core の `ShmBuffer::copy_rows` の 2 か所、koke-gpu の中は `src/lib.rs` の 8 つの `mod` の宣言と `tests/spike_gate.rs`。smithay の features は kokewm-core の `wayland_frontend`、`desktop`、`backend_drm`、`backend_gbm`、`backend_session_libseat`、`backend_libinput`、`backend_udev`。

## 追記: M3-0(2026-10-09)

M3 実装計画(`docs/design/m3-plan.md` 第 1 版と 2026-10-09 の追記)の 3 の 17–18、3 の 44、3 の 47、4.1、4.4、5 章の Z11、13 章に基づく。草案(2026-10-08、波 0。git の外の `target/m3-0/addenda.md`)を、Z11 でブランチ `m3` の b357d02 の木と照らし、検査を `scripts/check-deps.sh` に入れて貼った。ステータスは変えない。検査の形(3–6)は Z11 の実装と試験のとおりで、crate と依存(1–2)は M3 の完了で実装と照らして確定する(2026-11-20 に確定した。J-8259)。M4–M6 の行は予定で、各マイルストーンの計画で確かめ直す。

1. **adapter の区分**(層に足す)
   - 外のサービスと話す crate を「adapter」と呼ぶ。

     | crate | 責務(一文) | 作る段階 |
     |---|---|---|
     | koke-dbus | D-Bus の面を専用のスレッドで受け持つ。`mutter`(Mutter 互換の画面共有の面)と `logind`(眠りの前後の知らせ)の 2 つのモジュールで、それぞれトレイトで境を引く | M3 の P2(波 3) |
     | koke-pipewire | kokeWM のバッファとフォーマットの交渉の上に、PipeWire のビデオのストリームを出す | M3 の P5(波 4) |

   - 決定 1 のとおり、crate は使う段階で作る。`check-deps.sh` の行は Z11 で足した。crate がまだないので、今は何も検査しない(M2 の追記 2 と同じ)。
   - workspace の依存は koke-time だけ(koke-dbus の `Reply<T>` の期限)。koke-geom が要るときは、この ADR に追記して足す。koke-pipewire は今の案では workspace の crate に依存しない(koke-time は許可のまま。M1a の追記 3 の koke-resource と同じ書き方)。
   - 推移的な禁止(`cargo tree -e normal,build`、既定と `--all-features`。`check-deps.sh` の `adapter_forbidden` と、adapter ごとの `dbus_forbidden`、`pipewire_forbidden`):
     - L1 の禁止リストの smithay、wayland-*、calloop、input、udev、libseat。
     - ash、gpu-allocator、gbm、tokio と tokio-*(3 の 17 の「tokio は入れない」を検査にする)。
     - workspace の koke-gpu、koke-render、koke-policy、kokewm-core。
     - 相手の adapter の IPC の crate: koke-dbus には pipewire*、libspa*。koke-pipewire には zbus*。
     - m3-plan 4.1 は「L1 の禁止リスト(Smithay、Wayland、calloop、input、IPC)に … を足したもの」と書くが、L1 の禁止リストの IPC の項は pipewire*、libspa*、zbus*(`check-deps.sh` の `l1_forbidden`)で、そのままでは adapter が自分の zbus や pipewire にも依存できない。各 adapter から自分の IPC の crate だけを外すと読んだ(m3-plan 4.1 の直し)。
   - kokewm-core の外部の許可表に zbus、async-channel、pipewire、libspa を入れない。app は adapter を通してだけ使い、kokewm-core(app)が adapter に依存して結線する(`core/app/portal` が koke-dbus を、`core/app/capture` が koke-pipewire を。m3-plan 4.1)。設計書 §5.2 の表の「kokewm-core (lib) | すべての L0 / L1 crate + smithay / pipewire / zbus」を置き換える(設計書 v0.5 の注。m3-plan 10 章)。
   - adapter は calloop を見ない。メインへの知らせ(`DbusEvent`、`SleepEvent`、`MutterBackend` の問い)は、app が渡す送り口(トレイトか `Send` の閉包)か、app が calloop の源に包む受け手で渡す。m3-plan 4.4 の `SleepEvent` の「calloop のチャネルへ」は、app の側の結線と読む。koke-pipewire はループの fd を出し(`VideoStream::fd`)、calloop への登録は app がする(4.4)。
   - adapter は自分の領域の型(`DisplayState`、`CastRequest`、`BufferPlanes`、`VideoFormat` など)を持ち、kokewm-core の型を見ない(依存がないのでコンパイラが守る)。koke-pipewire の形式は fourcc と modifier の整数で持ち、koke_gpu の形式の型を見ない。kokewm-core の中の変換は今と同じく `vk_smithay::formats` だけ(M1a の追記 7)。
   - 公開のエラーは thiserror の型(`DbusError`、`StreamError`)で、外部の型(`zbus::Error`、`pipewire::Error`)を出さず、`#[source] Box<dyn std::error::Error + Send + Sync>` で包む。外部の crate と型を再公開しない(`pub use zbus` など)。この 2 つはコンパイラも `check-deps.sh` も守らないので、レビューで見る。
   - 既定の可視性は `pub(crate)`、`#![warn(missing_docs)]`、anyhow は使わない(決定 6。`check-deps.sh` は bin の外の anyhow を落とす)。
   - unsafe: koke-dbus は持たない。koke-pipewire は FFI のモジュール `spa_fill` の宣言だけに許す(6、ADR-014 の M3-0 の追記)。
   - アドレスは app が明示に渡す(m3-plan 3 の 47。検査は 5): adapter は既定のバスと PipeWire のアドレスを自分で探さず、値がなければその面を出さずに WARN を 1 回出す。zbus は環境がないと `$XDG_RUNTIME_DIR/bus`(それもなければ `/run/user/<euid>/bus`)と `/var/run/dbus/system_bus_socket` に落ちる(`zbus-5.14.0/src/address/mod.rs:62-103`)。PipeWire も既定の remote(`pipewire-0`)に落ちる。
     - 提案(計画にない。推論。P2 で決める): koke-dbus は `unix:` のアドレスだけを受け、他の transport を断る。Linux の zbus がプロセスを起こすのは `unixexec:` と `ibus:` の transport だけで(`zbus-5.14.0/src/address/transport/mod.rs:25-28, 47-48`、`unixexec.rs:6`、`ibus.rs:1` が `crate::process` を使う)、明示に渡すアドレスの文字列から子を起こす道を閉じるため。
     - 提案(計画にない。推論。P5 で決める): koke-pipewire は、渡された socket のパスを自分で connect し、`Context::connect_fd` に渡す(`pipewire-0.10.0/src/context/mod.rs:71`)。`Context::connect`(`:60`)の既定の remote への落ちを、型の上でなくす。

2. **M3–M6 の外部依存**(m3-plan 3 の 44、13 章。一度に並べる)
   - 版と license は、レジストリのキャッシュ(`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`)の各 `Cargo.toml` から読んだ。
   - **オフラインの解決の試し**(Z11、2026-10-09。M2 の追記 3 と同じく、`Cargo.toml` と `Cargo.lock` と `crates/` と `third_party/` を写した workspace に計画の形の骨の crate を置いた。写しは `target/` の下で、作業木の `Cargo.toml` は変えていない。記録は git の外の `target/m3-0/wave1/z11-resolve/`)。骨は koke-dbus(koke-time、`zbus = "=5.14.0"` の `default-features = false, features = ["async-io"]`、`async-channel = "2.5.0"`、thiserror、tracing)、koke-pipewire(`pipewire = "=0.10.0"`、`libspa = "=0.10.0"`、thiserror、tracing)、kokewm-core に足した koke-dbus、koke-pipewire、`png = "0.18.1"`、`sha2 = { version = "0.11.0", default-features = false }`。
     - `cargo tree --offline` がロックに足したのは、レジストリの 82 パッケージ(と path の骨の 2 つ)だけで、既存のパッケージの版は 1 つも動かなかった。足したパッケージはすべて `.crate` がキャッシュにあり(`~/.cargo/registry/cache/`)、展開済みだった。`cargo metadata --offline --locked`(どのプラットフォームの依存も manifest を読む)と `cargo fetch --offline` も通り、取得の要るものは 0。
     - `cargo check --offline -p koke-dbus -p koke-pipewire`(と png と sha2 だけを使う骨)が通った。pipewire-sys と libspa-sys の bindgen が libclang を読み、pkg-config が libpipewire-0.3 と libspa-0.2 を見つけた(7 の前提が揃っている)。
     - 新しいロックに tokio はない。zbus の features は `async-io` が引く async-executor、async-fs(空の feature)、async-lock、async-process、async-task、blocking だけ。
     - 足したロックに `check-deps.sh` を回すと通る(ライセンス、adapter の表と禁止を含む)。
     - `cargo generate-lockfile --offline`(全部を解き直す)も通るが、キャッシュにある新しい版へ cc 1.5.1 → 1.6.0、lazy_static 1.5.0 → 1.5.1、libc 0.2.189 → 0.2.190 を上げる。依存を足すときは、使う crate の `Cargo.toml` を変えて cargo に最小の足し算をさせ、`generate-lockfile` は使わない。
     - png 0.17.16 と sha2 0.10.9 の組もオフラインで解ける(bitflags 1.3.2、generic-array 0.14.7(キャッシュにある版。0.14.9 はない)、cpufeatures 0.2.17、version_check を足し、block-buffer、crypto-common、digest を下げる)。版はこの試しで決めた: png 0.18.1(bitflags 1 を引かない)と sha2 0.11.0(generic-array を引かない)。
     - M6 の taffy 0.12.1 と cosmic-text 0.19.0 も、同じ写しで dev-dependencies に置いてオフラインで解けた(34 パッケージを足す。self_cell 1.2.2 を含む)。
     - 結論: zbus、async-channel、pipewire、libspa、png、sha2 は、決めること 1 のネットの 1 回(Z1)に入れなくてよい。Z1 の取得は Smithay の上げ(と、上げが `Cargo.lock` を動かした分の crate)だけ。
   - 依存に足すのは、使う項目の実装のとき(決定 1)。`[workspace.dependencies]` の行は先に置いてよい(使う member がなければロックに入らない)。
   - 版の固定: zbus、pipewire、libspa と、M6 の taffy、cosmic-text は `=` で固定する。ADR がその中身(zbus のアドレスの落ち先、pipewire-rs の生のバッファの API と libspa の `Data` の形)を引いて約束を書くため(M1a の追記 4 の ash、gpu-allocator、gbm の `=` と同じ扱い)。async-channel、png、sha2 は M2 の追記 3 と同じく `^`。

   **M3**

   | crate と版 | license | 使う所 | features | 新しく入る推移的な依存と license(Z11 の試しのロック) |
   |---|---|---|---|---|
   | `zbus = "=5.14.0"` | MIT | koke-dbus | `default-features = false`、`async-io`(既定の `blocking-api` は使わない。tokio は入れない。3 の 17) | zbus 系(zvariant 5.10.0、zbus_names 4.3.1、zbus_macros 5.14.0、zvariant_derive、zvariant_utils 3.3.0、endi 1.1.1、winnow 0.7.15)は MIT。async-io 2.6.0、async-executor 1.14.0、async-lock 3.4.2、async-process 2.5.0、async-signal 0.2.14、async-task 4.7.1、blocking 1.6.2、async-broadcast 0.7.2、event-listener 5.4.2、futures-lite 2.6.1、piper、uuid 1.27.0、serde_repr、async-trait、async-recursion、ordered-stream、hex、proc-macro-crate 3.5.0 と toml_edit 0.25.15 ほかは MIT と Apache-2.0 の OR。winnow は toml の 1.0.4 と 0.7.15 が並ぶ。Windows だけの uds_windows と memoffset(MIT)もロックに入る |
   | `async-channel = "2.5.0"` | Apache-2.0 OR MIT | koke-dbus(`Reply<T>` の bounded(1)。3 の 17) | 既定 | event-listener-strategy 0.5.4 ほか(zbus の `async-io` も同じものを引く) |
   | `pipewire = "=0.10.0"`、`libspa = "=0.10.0"` | MIT | koke-pipewire | 既定(版の feature は付けない) | pipewire-sys、libspa-sys 0.10.0、nom 8.0.0、cookie-factory 0.3.3(MIT)。ビルドだけ: bindgen 0.72.1(BSD-3-Clause。`runtime` で clang-sys 1.9.1(Apache-2.0)と、ロックにある libloading が libclang を実行時に読む)、cexpr 0.6.0 と nom 7.1.3、system-deps 7.0.8 と cfg-expr 0.20.10(MIT OR Apache-2.0)、target-lexicon 0.13.5(Apache-2.0 WITH LLVM-exception)、version-compare 0.2.1(MIT)、itertools 0.13.0、rustc-hash 2.1.3、annotate-snippets 0.11.5 ほか |
   | `png = "0.18.1"` | MIT OR Apache-2.0 | kokewm-core の `app::capture`(1 回きりのスクリーンショットのシンク、P6a の Shell.Screenshot)。M4 の cube の skydome。kokewm の dev-dependency(e2e の PNG のゴールデンを読む。P6a) | 既定 | fdeflate 0.3.7、flate2 1.1.10、crc32fast 1.5.2(MIT OR Apache-2.0)、miniz_oxide 0.8.9 と 0.9.1(MIT OR Zlib OR Apache-2.0)、adler2 2.0.1(0BSD OR MIT OR Apache-2.0)、simd-adler32 0.3.10(MIT)。flate2 の zlib-rs 0.6.8(Zlib)もロックに入る(ビルドの木には出ない) |
   | `sha2 = "0.11.0"` | MIT OR Apache-2.0 | kokewm-core の `core/defaults`(manifest のファイルごとの sha256。K2。2026-10-10 に K2 で入れた) | `default-features = false` | digest 0.11.3、block-buffer 0.12.1、crypto-common 0.2.2、hybrid-array 0.4.15、typenum 1.20.1(MIT OR Apache-2.0)。cpufeatures 0.3.1 はロックにある |

   - M3 の他の項目(xdg-foreign v1、security-context、ext-image-capture-source、ext-image-copy-capture、ext-foreign-toplevel-list、logind)は今の依存(wayland-protocols 0.32.13 の `unstable` と `staging`、Smithay)と koke-dbus の中にあり、新しい crate はない。
   - 試験の道具(専用の PipeWire の読み手など)が Rust の crate を足すなら dev-dependencies で、辺の検査の外、4 のライセンスの検査の中。X5 の偽の Mutter は python(m3-plan 3 の 14)で、crate を足さない。

   **M3 の C#**(決定 3 の 1 回の restore、2026-10-08。m3-plan 1.3、3 の 29–30、3 の 34)

   | パッケージと版 | license | 使う所 | 備考 |
   |---|---|---|---|
   | Microsoft.CodeAnalysis.CSharp `[5.9.0]` | MIT | `policy/Koke.Policy.Compiler`(H2) | net10.0 の依存は下の 2 つだけ |
   | Microsoft.CodeAnalysis.Common 5.9.0 | MIT | 同上 | CSharp が `[5.9.0, 5.9.0]` で引く |
   | Microsoft.CodeAnalysis.Analyzers 5.9.0-1.26328.17 | MIT | 同上 | 解析器だけで `lib/` がなく、実行時の資産はない |

   - 版は csproj の完全一致と `packages.lock.json` の locked mode で固定する(`policy/Directory.Build.props`、`scripts/check-cs.sh`)。以後は `--no-restore`。
   - 配るのは Microsoft.CodeAnalysis.dll(3.1 MB)と Microsoft.CodeAnalysis.CSharp.dll(7.1 MB。どちらも `lib/net10.0`、合わせて 10.2 MB で m3-plan 3 の 34 と同じ)。各言語の資源の dll は `SatelliteResourceLanguages` で外す(3 の 34)。
   - 今の C# の依存は Google.Protobuf `[3.36.2]`(BSD-3-Clause。M2)と、試験だけの Microsoft.NET.Test.Sdk、xunit、xunit.runner.visualstudio。C# の依存は 4 の検査の外。

   **M4**

   | crate と版 | license | 使う所 | 備考 |
   |---|---|---|---|
   | `wayland-protocols-plasma = "0.3.12"` | MIT | kokewm-core の `protocols`(kde-blur の `org_kde_kwin_blur`。設計書 §5.1) | `server`。推移的な wayland-backend、wayland-scanner、wayland-server はロックにある。ブラーは M4 の削る順の先頭(m3-plan 13.1)なので、ブラーを作るときだけ足す |

   - ext-background-effect は wayland-protocols 0.32.13 の `staging` にある。cube の skydome の画像は M3 の png。文字の組のスパイク(cosmic-text。13.1)は証拠の中だけで、製品の依存にしない。

   **M5a、M5b**: 新しい crate はない。drm は今と同じく Smithay の再公開(`smithay::reexports::drm`)で使う。color-management-v1 と color-representation は wayland-protocols 0.32.13 の `staging` にある。

   **M6**

   | crate と版 | license | 使う所 | features | 新しく入る推移的な依存と license |
   |---|---|---|---|---|
   | `taffy = "=0.12.1"` | MIT | UI の木のレイアウト(設計書 §5.1 の `ui`。置き場は M6 の計画で決める) | 既定(`std`、`taffy_tree`、`flexbox`、`grid`、`block_layout`、`float_layout`、`calc`、`content_size`、`detailed_layout_info`)。`parse` と `parse_faster` は付けない。付けると cssparser 0.37.0 と dtoa-short 0.3.5(MPL-2.0)がロックに入り、4 の検査が落ちる(Z11 の試しで確かめた) | grid 1.0.1(MIT)、slotmap 1.1.1(Zlib)、arrayvec 0.7.8(MIT OR Apache-2.0) |
   | `cosmic-text = "=0.19.0"` | MIT OR Apache-2.0 | UI の木の文字(題) | 既定(`std`、`swash`、`fontconfig`) | self_cell 1.2.2(Apache-2.0 OR GPL-2.0-only。Apache-2.0 を選ぶ。4)、unicode-linebreak 0.1.5(Apache-2.0)、harfrust 0.5.2、fontdb 0.23.0、fontconfig-parser、core_maths、libm(MIT)、swash 0.2.9、zeno、yazi、linebender_resource_handle(Apache-2.0 OR MIT)、skrifa、read-fonts、font-types、ttf-parser、roxmltree、memmap2、sys-locale、smol_str、unicode-bidi、unicode-script、unicode-segmentation(MIT OR Apache-2.0)、rangemap(MIT/Apache-2.0)、slotmap(Zlib)、bytemuck、tinyvec(Zlib OR Apache-2.0 OR MIT) |

   - wlr-foreign-toplevel-management、wlr-output-management、wlr-output-power は wayland-protocols-wlr 0.3.12(MIT)にある。Smithay が `server` で依存しロックにある。今の kokewm-core は testkit だけで `client` を使う。Smithay の再公開(`smithay::reexports::wayland_protocols_wlr`)で使うか、通常の依存(`server`)に移すかは M6 の計画で決める。ext-workspace は wayland-protocols 0.32.13 の `staging`。

3. **依存の表**(`check-deps.sh` の `allowed`、`external` に Z11 で足した行)

   | crate | 層 | 依存してよい workspace crate | 外部 crate |
   |---|---|---|---|
   | koke-dbus | adapter | koke-time | zbus、async-channel、thiserror、tracing |
   | koke-pipewire | adapter | koke-time(今の案では使わない) | pipewire、libspa、thiserror、tracing |
   | kokewm-core | L2 / L3 | 既存 + koke-dbus、koke-pipewire | 既存 + png、sha2(M3)。M4 の wayland-protocols-plasma(ブラーを作るとき)、M6 の taffy、cosmic-text(`ui` を kokewm-core の中に置くとき)は、そのときに足す |

   - kokewm と kokectl の行は変えない(png は kokewm の dev-dependency で、辺の検査の外)。
   - adapter の推移的な禁止は 1 のとおり。adapter ごとに禁止が違うので、`check_layer` を adapter ごとの式で回す(L0、L1 のような 1 つの式にしない)。
   - pipewire は `pipewire::sys` と `pipewire::spa` を、libspa は `spa::sys` を再公開する(`pipewire-0.10.0/src/lib.rs:170-171`、`libspa-0.10.0/src/lib.rs:17`)ので、koke-pipewire は pipewire-sys と libspa-sys を直接の依存にしない(外部の許可表にない)。

4. **ライセンスの検査**(m3-plan 3 の 44。`check-deps.sh` の Licenses の節)
   - それまでの `check-deps.sh` は辺と直接の外部の名前だけを見て、license を見なかった。
   - 入力: `cargo metadata --offline --all-features --format-version 1` の `packages`。`Cargo.lock` のすべてのパッケージ(normal、build、dev と、どのプラットフォームの依存も)の manifest の `license` で、レジストリのパッケージは `~/.cargo/registry` のもの、path のパッケージ(member と、写しの `third_party/smithay`、`third_party/drm-ffi`)は木のものを、ネットなしで読む。既定と `--all-features` は今のロックで同じ 184 パッケージを返したので 1 回にした。代わりに `Cargo.lock` の `[[package]]` がすべて並ぶことを照らし、並ばないものは落とす(ロックの全部を見る約束を守るため)。
   - workspace の member の license は `GPL-3.0-or-later` ちょうど。
   - 他のパッケージは SPDX の式を読む(`AND`、`OR`、`WITH`、括弧。古い `/` は OR と読む。式でなければ落とす)。式に出る license がすべて許可の表の中なら通す。
   - 許可の表: MIT、Apache-2.0、Apache-2.0 WITH LLVM-exception、BSD-2-Clause、BSD-3-Clause、0BSD、ISC、Zlib、Unicode-3.0、Unicode-DFS-2016、CC0-1.0、Unlicense。どれも GPL-3.0 と組める。
   - 表にない license(MPL-2.0、GPL-2.0-only、LGPL、GPL-3.0-only を含む他の GPL)を式に含むパッケージは、選んだ表に名前と選んだ license を書いたときだけ通す。選んだものは、その式の license の 1 つで表の中にあり、式は表の中の license だけで成り立たなければならない(選びを記録に残すため。選んだものが式から消えれば落ちる)。`license-file` だけで式がないものは通さない。初めの行:

     | パッケージ | 式 | 選んだもの | 理由 |
     |---|---|---|---|
     | self_cell | Apache-2.0 OR GPL-2.0-only | Apache-2.0 | GPL-2.0-only は GPL-3.0 と組めない。M6 の cosmic-text が引く |
     | r-efi | MIT OR Apache-2.0 OR LGPL-2.1-or-later | MIT | 今のロックにある(5.3.0 と 6.0.0。getrandom の UEFI のターゲットだけの依存で、Linux ではビルドしない) |

   - MPL-2.0 を許可の表に入れないので、taffy の `parse` を付けると cssparser と dtoa-short で落ちる(m3-plan 3 の 44 の「cssparser の feature は切る」をこれで守る)。MPL-2.0 は自分の §3.3 で GPL と組めるが、ファイルごとのソースの義務と表記が増え、使わない機能なので入れない。
   - 2026-10-09 のロック(184 パッケージ。レジストリの 170、path の 14(member の 12、写しの smithay と drm-ffi。どちらも MIT))は、この規則ですべて通る(r-efi は選んだ表で)。2 の M3 の依存を足したロック(268 パッケージ)も通る。
   - 試験(Z11、TDD で赤を先に見た): e2e の crate の純粋な試験 `dependency_rules`(`crates/kokewm/tests/e2e/dependency_rules.rs`。`check.sh` が回す)が、小さな workspace(レジストリの代わりに、workspace の外の path の crate を置く)に `check-deps.sh` を回す。見本の違反で落ちる: MPL-2.0(cssparser)、選んだ表にない `Apache-2.0 OR GPL-2.0-only`、`license-file` だけ、選んだ Apache-2.0 が式にない self_cell、GPL-3.0-only、license が `GPL-3.0-or-later` でない member。表の形(`/`、`WITH`、括弧と `AND`、CC0-1.0、Unlicense、選んだ表の self_cell と r-efi)は通る。本物の crate でも、写しの workspace で `parse` を付けた taffy が cssparser 0.37.0 と dtoa-short 0.3.5 で落ち、cosmic-text 0.19.0 の self_cell 1.2.2 が通った。
   - C# の依存はこの検査の外(m3-plan 3 の 44 は cargo の依存だけ)。2 の表に記録し、版は lock で固定する。
   - 出自(Smithay の `image_copy_capture` のように、表示が MIT でも元が GPL のもの)はこの検査では見えない。ADR-001 の M3-0 の追記 2 の grep で見る。

5. **既定のアドレスの検査**(m3-plan 3 の 47)
   - `check-deps.sh` は、`crates/` の Rust のファイルで、パスつきの引数のない `session()` と `system()` の呼び出し(`\b\w+\s*::\s*(session|system)\s*\(\s*\)`)で落ちる。zbus の次の関連関数が、どれも環境の変数か既定のパスに落ちるため: `Connection`(`zbus-5.14.0/src/connection/mod.rs:1217, 1222`)、`connection::Builder`(`src/connection/builder.rs:92, 97`)、`blocking::Connection`(`src/blocking/connection/mod.rs:31, 36`)、`blocking::connection::Builder`(`src/blocking/connection/builder.rs:29, 34`)、`Address`(`src/address/mod.rs:65, 90`)。型の名前でなく形で当てるので、別名で入れた型(`use zbus::Connection as C;`)にも当たる。
   - コメントは除くが、doc コメントのフェンスの中はコードとして見る(`cargo test` が doctest として走らせ、ユーザーのバスにつなぐため。`check-forbidden.sh` と同じ扱い)。草案はコメントを除くだけだった。
   - 2026-10-09 の木に当たりはない(`crates/` にパスつきの `session()`、`system()` はない。引数のない `session()` は試験の自前の関数で、パスがない)。
   - 試験: `dependency_rules` の見本で、`zbus::Connection::system()`、`zbus::connection::Builder::session()`、別名の `C :: session ( )`、doctest の中の `zbus::Connection::session()` が落ち、行のコメント、ブロックのコメント、doc の地の文の中の名前は通る。
   - PipeWire の既定の remote への落ち(`Context::connect`)は、この検査に入れない(3 の 47 は zbus だけを挙げる)。1 の提案(`connect_fd`)をとるなら、`Context::connect` の名前で落ちる検査を同じ形で足せる。

6. **unsafe の場所の検査**(ADR-014 の M3-0 の追記の実体)
   - koke-gpu の外の許可の表 `allowed_sites` は「ファイル 1 つに関数 1 つ」だった。ファイルごとに許す宣言の一覧を持ち、各宣言に直接付いた許可を 1 回だけ許す形に変えた: koke-render の `src/plan.rs` の `pub(crate) fn shaders(`、kokewm-core の `src/vk_smithay/renderer/shm.rs` の `pub(super) fn copy_rows(` と `pub(super) fn write_rows(`(計画。C2 で、app の capture から呼ぶ口を決めて形を合わせる)、koke-pipewire の `src/lib.rs` の `#[allow(unsafe_code)]` を直前に置いた `mod spa_fill;`(計画。P5。koke-gpu の `gpu_ffi_decl` と同じ形で、`pub mod` は不可)。
   - それ以外の許可は落ちる: koke-pipewire の他のファイルや他のモジュールの許可、`pub mod spa_fill;`、shm.rs の 3 つ目の関数の許可、`mod shm;` への許可、koke-dbus の許可。
   - 試験: `dependency_rules` の見本で、この 5 つが落ち、計画の形(`mod spa_fill;` と、shm.rs の `copy_rows` と `write_rows`)は通る。
   - `check-deps.sh` の頭の注も、adapter、ライセンス、アドレス、新しい unsafe の場所に合わせて書き直した。

7. **ビルドの前提**(pipewire-sys と libspa-sys)
   - bindgen の `runtime` が libclang を実行時に読む: clang 23.1.1(`/usr/lib/libclang.so`。パッケージの license は Apache-2.0 WITH LLVM-exception)。
   - system-deps が pkg-config で `libpipewire-0.3` と `libspa-0.2` を探す: libpipewire 1:1.6.9(MIT)の `/usr/lib/pkgconfig/libpipewire-0.3.pc` と `libspa-0.2.pc`。
   - libspa と libspa-sys の build.rs が cc で C をコンパイルする(libspa は `tests/pod.c` をいつもコンパイルする。`libspa-0.10.0/build.rs`)ので、C のコンパイラが要る。
   - 配るバイナリに入るのは、libpipewire-0.3 への動的なリンクと、libspa-sys がビルドで作る C の静的ライブラリ(libspa-sys の `src/*.c` 4 つ(crate は MIT)と、bindgen の `wrap_static_fns` が SPA のヘッダの `static inline` 関数を包んだ `static_fns.c`(SPA のヘッダは MIT。`/usr/include/spa-0.2/spa/buffer/meta.h:4` など)。`libspa-sys-0.10.0/build.rs`)。bindgen と libclang はビルドの機械の中だけ。
   - Z11 の試し(2)の `cargo check --offline` が、この前提で通った。

8. **`check-deps.sh` の引数**: `scripts/check-deps.sh [ROOT]`。ROOT は検査する workspace で、既定はこのリポジトリ(`check.sh` は引数なしで呼ぶ)。試験が自分の小さな workspace を渡すために足した(`check-forbidden.sh [ROOT]` と同じ形)。

## 追記: M3 の P2(2026-10-10)

M3 の波 3 の P2 と P3(m3-plan 3 の 17、3 の 47、4.1、4.4、5 章。ADR-024 の草案)で koke-dbus を作り、kokewm-core の `app::portal` につないだ。追記 M3-0 の 1 の adapter の規則を照らした結果と、そこからの差を書く。M3 の完了で確定する。(2026-11-20 に確定した。J-8259)

1. **koke-dbus の依存**
   - 直接の依存は zbus(`=5.14.0`、`default-features = false`、`async-io`)、async-channel(`2.5.0`)、async-io(`2.6.0`)、thiserror、tracing。`[workspace.dependencies]` に置いた。`Cargo.lock` に足されたのは Z11 の試しの zbus の側のパッケージだけで、既存の版は動かない(winnow の 2 つの版の名指しが変わっただけ)。tokio はない(`check-deps.sh` の adapter の禁止が通る)。
   - **async-io を直接の依存に足した**(追記 M3-0 の 2 の表にない。`check-deps.sh` の `external[koke-dbus]` に足した)。`Reply<T>` を期限つきで待つタイマ(`async_io::Timer`)と、専用のスレッドの `async_io::block_on` に要る。zbus の `async-io` feature が引く同じ版(2.6.0、MIT OR Apache-2.0)で、ロックに新しいパッケージは入らない。zbus の `block_on` は `#[doc(hidden)]` で、タイマは zbus の外に出ていないので、zbus の非公開に頼らずに直接使う。
   - **koke-time に依存しない**: 期限の待ちには実時間のタイマが要り、koke-time は時刻の型と注入の時計だけを持つ。koke-time の辺は許可の表に残す(koke-pipewire と同じ書き方)。
   - workspace の crate には依存しない(koke-geom も使わない。領域の型は koke-dbus 自身の `DisplayState`、`Monitor`、`MonitorId`、`LogicalMonitor`、`Transform` で、kokewm-core の `app::portal` が出力の表から写す)。
   - 公開のエラーは `DbusError::Thread(std::io::Error)` だけ。zbus のエラーは中で WARN にし、外に出さない。zbus と zvariant の型を再公開しない(公開の API に zbus の型はない。レビューで見る点)。

2. **アドレスは `unix:path=` だけ**(追記 M3-0 の 1 の提案を採った)。`BusAddress::parse` は `unix:path=` の 1 つの項目(`guid` は可)で、`%XX` を解いたパスが絶対のものだけを受け、`unixexec:`、`ibus:`、`tcp:`、`autolaunch:`、`launchd:`、`vsock:`、`systemd:`、`unix:runtime=yes`、`dir=`、`tmpdir=`、`abstract=`、`;` で並べたもの、相対のパスを断る。明示に渡すアドレスの文字列から子を起こす道と、既定のソケットを探す道を、型の上でなくす。

3. **feature `testing`**: 偽の `MutterBackend`(`FakeMutterBackend`)と、知らせを数える `MutterHandle::recording()`、試験の `Reply::wait_blocking`。kokewm-core の `testkit` が有効にする。製品の kokewm では `check-deps.sh` の `product_forbidden_features` の `koke-dbus testing` で落ちる。

4. **kokewm-core**: 通常の依存に koke-dbus を足した(辺は追記 M3-0 で許可済み)。外部の許可表に zbus は入れない(app は koke-dbus を通してだけ使う)。dev-dependencies に zbus(`blocking-api`)を足した: `app::portal` の専用のバスの統合の試験のクライアント(`GetCurrentState` を呼び、`MonitorsChanged` を待つ)だけが使う。`check-deps.sh` は dev-dependencies の辺を検査しない(決定のとおり)ので許され、ライセンスの検査には入る(zbus は MIT)。試験の依存では zbus の `blocking-api` が koke-dbus の zbus にも統合されるが、製品のビルド(`cargo tree -e normal`)には入らない。

5. **検査**: `check-deps.sh` は koke-dbus を adapter の表(辺 koke-time、外部 zbus、async-channel、async-io、thiserror、tracing)と `dbus_forbidden` の推移的な禁止(既定と `--all-features`)で見て、通る。
## 追記: M3 の R1(2026-10-10)— rustix の `rand`

kokewm-core の rustix の features に `rand` を足した(決定 4 と追記 M2 の 4 の表に足す)。自前の xdg-foreign(`protocols::xdg_foreign`。m3-plan R1)の export の handle を `getrandom` で作る(他のクライアントが当てられない値。Smithay の xdg-foreign は `rand` の crate で作っていた)。新しい crate はなく、`Cargo.lock` の crate の集合は変わらない。

## 追記: M3 の P5(2026-10-10)

M3 の波 4 の P5(m3-plan 3 の 18、3 の 47、4.1、4.4、5 章)で koke-pipewire を作り、kokewm-core の `app::screencast` につないだ。追記 M3-0 の 1 と 2 の adapter の規則を照らした結果と、そこからの差を書く。M3 の完了で確定する。(2026-11-20 に確定した。J-8259)

1. **koke-pipewire の依存**
   - 直接の依存は koke-time(`Debounce` の時刻)、pipewire(`=0.10.0`、既定の feature。版の feature は付けない)、thiserror、tracing。**libspa は直接の依存にしない**: pipewire が `pipewire::spa` として再公開する(`pipewire-0.10.0/src/lib.rs:171`)ので足りる。`check-deps.sh` の `external[koke-pipewire]` に libspa は残す(許可は上限)。`Cargo.lock` に足されたのは Z11 の試しの pipewire の側のパッケージで、既存の版は動かない(shlex と itertools の 2 つの版の名指しが変わっただけ)。
   - 版の feature を付けないので、`Stream::trigger_process`(`v0_3_34`)と `Stream::is_driving` の safe な包みはない。どちらも `spa_fill` の中で `pw_sys` の関数として呼ぶ(ADR-014 の追記 M3 の P5)。`PropertyFlags::DONT_FIXATE`(`v0_3_33`)も `spa::sys::SPA_POD_PROP_FLAG_DONT_FIXATE` から作る。
   - koke-time の辺は追記 M3-0 で許可済み(初めて使う)。kokewm-core の辺 `kokewm-core → koke-pipewire` も許可済みで、外部の許可表に pipewire は入れない(app は koke-pipewire を通してだけ使う)。
2. **アドレス**(追記 M3-0 の 1 の提案を採った): `PipeWireRemote::new(path)` は絶対のパスだけを受け、`PipeWire::connect` はそのソケットに自分で `UnixStream::connect` して `ContextRc::connect_fd_rc` に渡す。`Context::connect` と `ContextRc::connect_rc`(`PIPEWIRE_REMOTE` か既定の `pipewire-0` に落ちる)は使わない。`check-deps.sh` は context の `connect(None)`、`connect(Some(…))`、`connect_rc(` で落ちる(`default PipeWire remote at …`。ストリームの `connect(Direction, …)` は通す。赤を見た試験 `dependency_rules::the_address_check_fails_on_pipewire_default_remotes`)。app の側の値は `app::screencast::pipewire_remote`(ADR-024 決定 14)。
3. **クライアントの設定**: `pw_context_new` は設定(`client.conf`)を `PIPEWIRE_CONFIG_DIR` か標準の場所から読む。製品は PipeWire のまま(`ClientConfig::Default`)。試験のプロセスは環境を変えられない(edition 2024 の `set_var` は unsafe)ので、`ClientConfig::File(path)` で context の `config.name` に絶対のパスを渡す(PipeWire は絶対のパスをそのまま開く。strace で、専用の `client.conf` だけを開き、ユーザーの設定の場所を開かないことを確かめた)。
4. **スレッド**: koke-pipewire はスレッドを起こさない。ループは pipewire-rs の `LoopRc` で、app が fd を calloop の `Generic` で見て `dispatch` で回す。libpipewire の context は内部に data loop のスレッドを持つ(libpipewire の実装で、kokeWM の D-Bus のスレッドのような受け持ちのスレッドではない)。ストリームは `RT_PROCESS` を付けないので、コールバックは app のループで走る。
5. **feature `testing`**: 試験の読み手 `koke_pipewire::testing::Reader`(消費者のストリームと link-factory のリンク。safe な pipewire-rs だけ)と `BufferId::from_raw`。kokewm-core の `testkit` が有効にし、kokewm の e2e は dev-dependency で有効にする(検査しない dev-dependencies)。製品の kokewm では `check-deps.sh` の `product_forbidden_features` の `koke-pipewire testing` で落ちる(足した)。kokewm の dev-dependencies に、e2e の portal の backend の代わりとして zbus(`blocking-api`)と serde も足した。
6. **公開の API の型**: 形式は DRM の fourcc と修飾子の整数(`FormatOffer`、`VideoFormat`、`Memory`)、バッファは `BufferId` と `BufferMemory { memory, planes: Vec<Plane { fd: OwnedFd, offset, stride }> }`、事象は `StreamEvent`、メモリの作り手は app が実装するトレイト `BufferAllocator`(`makes_dmabufs`、`dmabuf(w, h, fourcc, modifier)`、`memfd(len)`)。pipewire-rs と libspa の型は出さない(レビューで見る点)。m3-plan 4.4 の `VideoStream::attach(BufferId, BufferPlanes)` は採らなかった: PipeWire は `ALLOC_BUFFERS` の producer にバッファのメモリを `add_buffer` の中ですぐ求めるので、app がメモリを後から付ける形にできない。代わりに `BufferAllocator` をストリームに渡す。(軽い見直しで改めた(2026-10-10): `dmabuf` は修飾子を 1 つだけ取る。GBM は複数を渡すと自分の好み(Mesa の iris は圧縮を先)で選び、kokeWM の順(ADR-010 決定 13)を無視するので、ストリームが自分の順で 1 つずつ試す。赤を見た L0 `stream::tests::the_producer_fixes_the_modifier_in_kokewms_order`。また `PipeWire` の core の listener を core より先に落とす(`pw_core_disconnect` が listener の hook のつながる list を解放する。逆の順では valgrind が `spa_hook_remove` の解放後の書き込みを見た。`app::screencast::pipewire_tests::a_pipewire_connection_and_its_stream_close_cleanly` を valgrind で回して確かめる)。消費者が memfd を取った後に固めた DMA-BUF の形式を取り直したとき、`Buffers` が memfd の stride で出ていたのも直した(L0 `stream::tests::the_fixed_dmabufs_layout_outlives_a_memfd_format`))

## 追記: M3 の P6a(2026-10-10)— png の使い所と e2e の zbus

1. **png 0.18.1**(M3-0 の追記の表のとおり、既定の機能): kokewm-core の `app::screenshot`(表の `app::capture` ではなく、撮りの組みと書き込みを持つ独立の module にした。ADR-024 決定 16)が 8 bit の RGB の PNG を書く(`Compression::Fast`)。kokewm の dev-dependency にもして、e2e の `nested_screenshot` が書かれた PNG を読む。ロックに足したのは png、fdeflate、flate2、miniz_oxide(0.8.9)、crc32fast、simd-adler32、adler2 とその表のとおりの版。`check-deps.sh` の kokewm-core の表には M3-0 から png がある。
2. **kokewm の dev-dependency に zbus**(`blocking-api`): e2e が Sandbox の専用のバスの上で D-Bus の呼び手(`nested_screenshot`)と偽の logind(`nested_logind_sleep`)になる。アドレスはいつも明示(`check-deps.sh` の `session()` と `system()` の検査は e2e のコードにも掛かる)。dev-dependency は辺の検査の外で、ライセンスの検査は掛かる。

## 追記: CP-M3-2 の直し、F2 の束(2026-10-10。koke-pipewire のカーソル)

koke-pipewire の公開の API に、カーソルのメタデータを足した(依存の辺は変えない。pipewire-rs と libspa の型は出さないまま)。

1. `StreamOffer::cursor`(bool): フレームがカーソルをメタデータで告げる(`SPA_META_Cursor` を提示する)。`FrameMeta::cursor`(`Option<CursorMeta>`): `CursorMeta::Off`(カーソルなし)か `CursorMeta::On { position, hotspot, bitmap: Option<CursorBitmap> }`。`CursorBitmap { width, height, pixels }` は RGBA の premultiplied の行(詰め物なし)で、0 × 0 は見えないカーソル。`CURSOR_SIZE_MAX`(384)はメタデータが運べる一辺。カーソルを PipeWire の形に置く規則(id、`bitmap_offset`、形式)は crate の中(`cursor`、`spa_fill`)にとどめる。
2. feature `testing` の読み手 `ReadFrame` に、pts、damage、transform、カーソル(`ReadCursor`、`ReadBitmap`、`BITMAP_RGBA`)、画素の標本(ハッシュ、変わった数、damage の外の数)を足した。読むのは pipewire-rs の安全な `find_meta` だけで、transform は版の feature がないので、`Metadata` を実装した crate の中の型で読む。

## 追記: M4 の N1 と G5(2026-10-10。koke-anim と koke-resource::pool)

M4 の波 1 の N1 と G5 の汎用の部分で、2 つの L0 の crate の依存が増えた(ブランチ `m3` の d16e787 の上)。新しい package の解決はない(どれも workspace と lock にある)。

1. **koke-anim**(新。L0。予約の行 `koke-anim → koke-time / koke-geom` を使う): 直接の外部依存は thiserror(`CurveError`、`SpringError`、`WobblyError`)。`check-deps.sh` の外部の表に `[koke-anim]="thiserror"` を足した。kokewm-core の辺(予約済み)はまだ使わない(fx の N3 から)。
2. **koke-resource → koke-time**(表にあった辺を使い始めた。`pool` の `MonoTime`)と、直接の外部依存 thiserror(`PoolError`)。表を `[koke-resource]="thiserror"` にした。
3. **時計を読まないことの検査**(m4-plan 5 章の N1): `check-deps.sh` は、koke-anim のコード(doc コメントのフェンスの中を含む。コメントは除く)が `Clock`、`ManualClock`、`Instant`、`SystemTime` を語として名指したら落とす。依存の表(koke-time は時計の型も持つ)と clippy の `disallowed-methods`(`Instant::now` など)だけでは、koke-time の `Clock` を受け取って読むことを止められないため。fixture の試験 `the_clock_check_fails_when_koke_anim_names_a_clock`(`crates/kokewm/tests/e2e/dependency_rules.rs`)。


## 追記: M4 の波 1 の統合(2026-10-10。koke-render → koke-time)

koke-render は koke-time を使い始めた(許可表 `[koke-render]` に koke-time を足した)。koke-resource の `SizeClassPool::maintain(now: MonoTime, ..)` を koke-render のプールが呼び、`Renderer::maintain_offscreen(now: MonoTime)` は app の `clock.now()` を受ける。G5 の GPU の部分は辺を足さないため呼び手の起点からの `Duration` を取っていたが、`SizeClassPool` が `MonoTime` を取るので、koke-render で起点からの時間を `MonoTime` に作り直すより辺を足す方が型が正しい。koke-time は L0 で workspace の依存を持たず、koke-render は koke-resource を通して既に推移的に依存していた。

## 追記: M4 の G2(2026-10-10。koke-geom → glam)

M4 の波 2 の作業者 1(G2)で、計画の裁定(m4-plan 3 の 13。PR-22)のとおり、koke-geom の直接の外部依存に glam を足した(ブランチ `m3` の 7d702ec の上)。

1. **koke-geom → glam 0.33.11**: 面の写像(`Affine2`、`Homography`、`Projective`)の行列の計算に使う(`DAffine2`、`DMat3`、`DMat4`)。package は Smithay が使い `Cargo.lock` にある版で、新しい解決はない(lock の差は koke-geom の依存の列に `glam` の 1 行)。workspace の `[workspace.dependencies]` に `glam = "0.33.11"` を足し、`check-deps.sh` の外部の表を `[koke-geom]="glam thiserror"` にした。default feature(`std`)のまま。
2. **公開の API に glam の型を出さない**: 型は koke-geom の座標の空間の型を持ち(`Homography<From, To>` など)、行の配列(`from_rows`、`rows`)と点で読み書きする。glam の版を替えても使い手は変わらない。L0 の koke-geom にとどまり(`l0_crates`)、L0 の禁止の表(Smithay、Vulkan など)に当たらない。
3. adapter の表には入れない(koke-geom の中だけ。m4-plan 4.1)。

## 追記: M5a の始め(2026-10-15。calloop 0.14.5)

- Smithay の 8a27023(ADR-002 の追記「M5a の始めの上げ」)は calloop の下限を 0.14.5 に上げた。workspace の `calloop` を `"0.14.5"` にし(前の追記の「Smithay と同じ版」のまま。前の追記の `calloop = "0.14.4"` はこれで読み替える)、ロックは cargo のキャッシュの 0.14.5 でオフラインに解けた(`cargo update --offline -p calloop --precise 0.14.5`。変わりは calloop の 1 項目で、新しい package はない)。kokewm-core の features は `signals` のまま。`check-deps.sh` の辺の表は変わらない。

## 追記: M5a の V3(2026-10-16。content-type は Smithay の module で、新しい依存なし)

M5a の波 3 の V3(m5a-plan 5 章の V3、4.6)が wp_content_type_v1 の global を出した。その依存の扱いを書く(波 3 の V3 の渡し。M5a の波 4 の作業者 LEF)。

1. **新しい crate も package もない**(m5a-plan 0 章と 1.3、この ADR の「M5a、M5b: 新しい crate なし」のとおり)。サーバの側は vendored の Smithay の `wayland::content_type`(`ContentTypeState`、surface の committed な `ContentTypeSurfaceCachedState`)で、kokewm-core の Smithay の features の `wayland_frontend` に入っている。global は `app::globals::timing`(`TimingGlobals`)が作り、窓の content type は `app::vrr` が根の surface の committed な状態から読む。kokewm-core の外部の許可表と `check-deps.sh` の辺の表は変わらない。
2. **プロトコルの定義**は workspace の wayland-protocols 0.32.13(features `staging` は前からある)。testkit の試験のクライアント(`testkit::client::content_type`)は同じ package の `wp::content_type::v1::client` を使う。`Cargo.toml` と `Cargo.lock` の差はない(2a77d24..2fd8106 で確かめた)。
3. **使わないもの**(m5a-plan 0 章と 1.3 の再掲): pixman(Smithay の `renderer_pixman`)と libdisplay-info はオフラインで解けないので使わない。カーソルは shm と Memory の ARGB8888 の写しの道だけ、VRR の範囲は木の中の EDID の解析(`backend::tty::edid::vrr`)で読む。
4. まだのもの: K0 の探り(git の外の `target/m5a/kms-probe/`)が seat を取る libseat の扱いの記録は、M5a の終わりの文書の更新で足す(m5a-plan 10 章)。

## 追記: M6 の U3(2026-10-23。koke-text と UI の crate の規則)

M6 の波 1b の作業者 U3(m6-plan 5 章の U3。`check-deps.sh` と workspace の `Cargo.toml` の持ち主)が、新しい crate `koke-text` を入れ、同じ波の U12 が作る `koke-ui` の行も足した(ブランチ `m3` の 524416e の上。ADR-031 決定 2–5、judgment-log 68.1)。

1. **workspace**: `[workspace.dependencies]` に `koke-ui` と `koke-text` の path、`taffy = "=0.12.1"`(`default-features = false`、`std`、`taffy_tree`、`flexbox`、`block_layout`、`content_size`。M6 P0 の組。`parse` と `parse_faster` は付けない)、`cosmic-text = "=0.19.0"`(`std`、`swash`、`fontconfig`)、`unicode-script = "0.5.8"`(cosmic-text の `Fallback` の型の `Script`)を足した。どれもオフラインで解けた。lock に足した package は koke-text の 26(cosmic-text とその下。前の追記の「34」と計画の「32」は taffy を含む数で、taffy の分は koke-ui を入れるときに足される)。今の版は動かない。
2. **font の stack を 1 つの版に**: cosmic-text 0.19.0 は skrifa 0.40 を、swash 0.2.10 は `>= 0.31.1, <= 0.44` を求め、素の解決は skrifa 0.40.0 と 0.44.0(read-fonts と font-types も 2 つ)になった。`cargo update --offline -p skrifa@0.44.0 --precise 0.40.0` で skrifa 0.40.0、read-fonts 0.37.0、font-types 0.11.3 にそろえた(M6 P0 の 8 の 6)。`check-deps.sh` は lock の skrifa、read-fonts、font-types が 1 つの版でなければ落とす。
3. **koke-text**(UI の crate。依存は koke-geom(`Scale120`)、koke-ui(`TextMeasure` の trait だけ。koke-ui が入ってから。統合の注: 実装と辺は U4 が足す。judgment-log 68.6 の J-3768)、cosmic-text、swash(`0.2.10`、`default-features = false`、`std`、`scale`。cosmic-text の下で解けている版で、glyph の像の出どころ `Source` を見るため。色の bitmap は straight、色の outline は premultiplied。見直しの J-3697)、unicode-script、sha2(`ShapeKey` の文字の SHA-256)、thiserror、tracing(INFO `fonts loaded`)): cosmic-text と swash の型は公開の API に出さない。試験だけの rustix(`time`。スレッドの CPU 時間)は dev-dependency。
4. **koke-ui**(U12 の行。依存は koke-geom、koke-anim、koke-time、taffy、thiserror。ADR-031 決定 2)。
5. **検査**(`scripts/check-deps.sh`): 辺の表に `koke-ui → koke-geom / koke-anim / koke-time`、`koke-text → koke-geom / koke-ui`、`kokewm-core → koke-ui / koke-text` を、外部の表に koke-ui の taffy と thiserror、koke-text の cosmic-text、swash、unicode-script、sha2、thiserror、tracing を足した。ほかの member の外部の表に taffy と cosmic-text はないので、ほかの member が直に依れば落ちる。koke-ui と koke-text は「UI の crate」として L0 の禁止(Smithay、Wayland、Vulkan、KMS、IPC)を推移的に見る。taffy の feature `parse` と `parse_faster` は、どの feature の組でも有効なら落ちる(前の追記の「付けると license の検査で落ちる」に、feature の名で落ちる検査を足した)。fixture の試験 `the_ui_crates_keep_their_own_crates_and_taffy_stays_without_parse`、`the_font_stack_resolves_to_one_version`(`crates/kokewm/tests/e2e/dependency_rules.rs`。赤を先に見た)。

## 追記: M6 の U1、U2(2026-10-23。koke-ui と taffy)

1. **koke-ui** を作った(ADR-031 決定 2。m6-plan 4.1): デコレーションの UI の木を持ち、差分を当て、スタイルを解き、レイアウトし、当たりを解き、描く物の列にする。契約の型、Wayland、GPU、文字の shape を知らない。`check-deps.sh` の辺は koke-time、koke-geom、koke-anim(今使うのは koke-geom と koke-anim)、外部は taffy と thiserror で、L0 の禁止の表をかける。
2. **taffy** は `=0.12.1`、`default-features = false` で `std`、`taffy_tree`、`flexbox`、`block_layout`、`content_size`(P0 が測った組。`parse` と `parse_faster`(cssparser は MPL-2.0。m3-plan 3 の 44)と grid は入れない)。オフラインで解け、`Cargo.lock` に taffy、arrayvec、slotmap、grid(lock には載るが grid の feature を入れないので build しない)、version_check(slotmap の build の依存)の 5 つが足された(MIT、Zlib(slotmap)、MIT OR Apache-2.0。どれも表の内)。taffy は koke-ui の中だけで、公開の型に出さない。ほかの member の外部の表にないので、直に依ることは今の検査が断る。注(2026-10-30、M6 の波 4b の UQ。judgment-log 82.7 の J-4809): `taffy_tree` を外した(koke-ui の layout は taffy の低い層の trait の上の自分の木で、`TaffyTree` を使わない。J-4278 の (1))。`Cargo.lock` は変わらない(slotmap は fontdb も引き、lock は taffy の任意の依存も載せる)。
3. workspace の `Cargo.toml` と `check-deps.sh` の行は波 1b の作業者 U12 が足した(持ち主は U3。koke-text → cosmic-text と koke-text → koke-ui の辺は U3 が足す。統合で重ねる)。

## 追記: M7 の E0(2026-11-07。koke-ir)

M7 の波 E の E0(m7-plan 4.1、4.3、6 章の E の表。作業者 IR。枝 `m7` の 0fa3a58f の上。judgment-log 95.3 の J-5604–J-5628)が新しい crate `koke-ir` を入れた。

1. **koke-ir**(新。L0。一文責務: ループのない中間形 KIR1 を読み、呼び手の期待(`Interface`: 入力、slot、入口)に照らして検査し、重みつきの費用で縛り、安全な match のループで決まった時間で解く): 直接の外部依存は thiserror だけ(`IrError`、`Problem`、`Fault`、`CaseError`)。workspace の依存はなく、契約の型も知らない(呼び手が契約の記号を入力に、出力と状態を slot に写し、上限の値も呼び手が渡す)。unsafe はなく、MXCSR も変えない(subnormal はソフトウェアで流す)。
2. **workspace**: `[workspace.dependencies]` に `koke-ir` の path を足した。`Cargo.lock` の差は koke-ir の項(依存は thiserror)だけで、新しい package の解決はない。試験だけの依存も足さない(KIR1 の書き手は試験の中の `tests/support`)。
3. **検査**(`scripts/check-deps.sh`): 辺の表に `[koke-ir]=""`、外部の表に `[koke-ir]="thiserror"`、`l0_crates` に koke-ir(L0 の禁止の表を推移的に見る)。m7-plan 4.1 の辺 `koke-anim → koke-ir` と `kokewm-core → koke-ir` は、使い始める作業(simulation と E2)がそのときに表へ足す(使わない辺を先に許さない。今の表はその依存を断る)。赤は `check-deps: koke-ir is not in the allowed-edge table` を先に見た。 注(2026-11-07、M7 の 2 回目の作業者 JN。judgment-log 97.5 の J-5751): kokewm-core の試験だけが koke-ir を dev-dependency で使う(E0 と E1 の継ぎ目の `fx::look::ir_join`。check-deps は dev を見ない。製品の辺は E2 が足す)。kokewm の e2e の binary は koke-policy を dev-dependency で使う(S11 の報告が段の範囲を読む。judgment-log 97.5 の J-5757)。

## 追記: M7 の E2(2026-11-09。kokewm-core → koke-ir)

M7 の波 E の E2(m7-plan 4.4、4.11、6 章の E の表。作業者 E2。枝 `m7` の 66043882 の上。judgment-log 102.5 の J-6148–J-6165)が、E0 の追記の 3 が後に回した製品の辺 `kokewm-core → koke-ir` を足した。

1. **使うところ**: `fx::declared`(宣言の効果の評価: 場合ごとの 2 つのプログラムを `koke_ir::Program::check` で検査し、`Solver` で始めに 1 回と毎フレーム解く)。koke-ir は契約を知らないまま(fx が契約の記号を入力に、出力を slot に写す。契約からの写しは `app::effects::declared`)。
2. **Cargo**: kokewm-core の `[dependencies]` に `koke-ir.workspace = true`。dev-dependency の行(E0/E1 の継ぎ目の試験だけの依存)は消した(製品の辺がそれを含む)。`Cargo.lock` の差はない(同じ package)。
3. **検査**(`scripts/check-deps.sh`): 辺の表の `[kokewm-core]` に koke-ir。頭の注を改めた。`koke-anim → koke-ir` は simulation(S)が使い始めるときに足す(まだ断る)。
4. **統合**(2026-11-11、judgment-log 102.5 の J-6165、102.8): コミット「E2: fx evaluates declared effects, the CPU watch」で入った。辺の向きは変わらない(koke-ir は thiserror だけに依る)。

## 追記: M7 の S3(2026-11-12。koke-anim → koke-ir)

M7 の波 S の S3 の 1 段目(m7-plan 4.1、4.5、6 章の S の表。作業者 SIM。枝 `m7` の 96a03825 の上。判断 J-6438–J-6461)が、E0 の追記の 3 と E2 の追記の 3 が後に回した辺 `koke-anim → koke-ir` を足した。

1. **使うところ**: koke-anim の `DeclaredSimulation`(宣言の simulation の入口ごとのプログラムを `koke_ir::Program::check` で検べる)と `IrSimulation`(`Solver` で解く)。koke-anim は契約を知らないまま(凍結の表 1.3 の `SimulationSymbol` と入口を自分の型 `SimSymbol`、`SimEntry` に持ち、契約からの写しは app。S3 と S4 の JOIN)。
2. **Cargo**: koke-anim の `[dependencies]` に `koke-ir.workspace = true`。`Cargo.lock` の差は koke-anim の依存の行だけ。新しい外の依存はない。
3. **検査**(`scripts/check-deps.sh`): 辺の表の `[koke-anim]` に koke-ir。頭の注を改めた。koke-ui は koke-anim を通して koke-ir に推移的に届く(L0 の禁止の表は推移的に見るので、koke-ir が thiserror だけである限り変わらない)。


## 追記: M7 の O4 の DBUS(2026-11-14)— koke-dbus の rustix

M7 の波 O の 3 回目(O4)の段 1 の作業者 DBUS(J-6846 の直し。judgment-log 109.6 の J-6936–J-6947)が、koke-dbus の外部の許可表に rustix を足した。

1. **使うところ**: koke-dbus の `bus_socket`(D-Bus の接続の下のソケット)が、受ける fd を `MSG_CMSG_CLOEXEC` で受けるための `rustix::net::recvmsg`(と試験の `sendmsg`)。zbus 5.14 の unix ソケットは受けた fd に close-on-exec を付けず、std には安全な `recvmsg` がない(`unix_socket_ancillary_data` は安定でない)。
2. **Cargo**: koke-dbus の `[dependencies]` に `rustix = { workspace = true, features = ["net"] }`。rustix 1.1.5 は zbus がすでに同じ版と `net` で引いているので、`Cargo.lock` の差は koke-dbus の依存の行だけで、新しいパッケージも新しく組むものもない。新しい unsafe はない。
3. **検査**(`scripts/check-deps.sh`): `external[koke-dbus]` に rustix。adapter の推移的な禁止(`dbus_forbidden`)は変わらない(rustix は禁止の表にない)。追記 M3 の P2 の 5 の外部の並びは「zbus、async-channel、async-io、rustix、thiserror、tracing」になる。

## 追記: M8 の窓のアイコンの SVG(2026-12-01。記録は 2026-12-03)— kokewm-core → resvg 0.47.0

ユーザーの枝 `sim1222/fix-kokewm-core-review` の d9805e96(積んだもの 00a35708。judgment-log 145.7 の J-11362、確かめは J-11367)が足した外部依存を、W7 の文書の段が書いた(ユーザーの答え Q-UB4 の (a): 文書はコードに従う)。辺の向きと crate の層は変えない。出どころ U。

1. **使うところ**: kokewm-core の `icons`(窓のアプリのアイコンを探して解く。`docs/architecture.md` の kokewm-core の `icons`)が、theme、pixmaps、.desktop の絶対の path の SVG のアイコンを、求める物理の px に縦横比を保って描く(`icons::bitmap::load_svg`。usvg で木を作り、resvg と tiny-skia で premultiplied の RGBA8 の pixmap に描く)。解く前と描く前の数え(`icons::svg_xml`、`icons::svg_xml::materials`、`icons::svg_render_budget`)は usvg が再公開する roxmltree と usvg の木を読む。resvg、usvg、tiny-skia の型は `icons` の外に出さない(外へは kokeWM の `IconBitmap`)。
2. **Cargo**: workspace の `[workspace.dependencies]` に `resvg = { version = "=0.47.0", default-features = false }`、kokewm-core の `[dependencies]` に `resvg.workspace = true`。feature は 1 つも入れない(`text`、`system-fonts`、`memmap-fonts`、`raster-images` なし: 文字、フォントの読み、埋め込みの PNG と JPEG の解きを持たない)。`Cargo.lock` に足したのは 19 の package(resvg 0.47.0、usvg 0.47.0、tiny-skia 0.12.0、tiny-skia-path 0.12.0、kurbo 0.13.1、svgtypes 0.16.1、roxmltree 0.21.1、simplecss 0.2.2、euclid 0.22.14、polycool 0.4.0、data-url 0.3.2、base64 0.22.1、imagesize 0.14.0、float-cmp 0.9.0、strict-num 0.1.1、rgb 0.8.53、pico-args 0.5.0、xmlwriter 0.1.0、arrayref 0.3.9)で、オフラインで解けた。license は MIT、MIT OR Apache-2.0、BSD-3-Clause(tiny-skia の 2 つ)、BSD-2-Clause(arrayref)で、どれも ADR-001 決定 3 の表の中。
3. **検査**(`scripts/check-deps.sh`): 外部の表の `[kokewm-core]` に resvg。resvg に入った feature があれば落とす(`resvg has enabled features`)。
4. **予算**(依存の外の守り): resvg と usvg は入力の大きさと広がりを縛らないので、kokeWM が先に縛る。SVG のファイルは 1 MiB まで、gzip の頭は断る(usvg は SVGZ を上限なしに解く)。解く前に XML の要素 8192、深さ 64、`use` 128、効果の定義 256、広げた属性 4 MiB と、CSS(16 KiB、選び 128、宣言 256、写し 65536 と 8 MiB)、filter と gradient の広がりを数える。外と埋め込みの画像の参照は解かない(`ImageHrefResolver` が何も返さない)。木を作るときの usvg の panic は `catch_unwind` で受けて断る。描く前に節 4096、path の線分 65536、破線、filter 64 と primitive 256、中間の buffer の画素、層の辺 1024、clip と mask を数え、pattern は断る。出す絵は一辺 256 px まで(`MAX_ICON_DIM`)。
5. **試験**: `icons::tests` の SVG の試験(予算ごとの断り、gzip、外の画像、縦横比、透明の出力)と、`check-deps.sh` の門。

## 参照

- [設計書 §5.1 crate / モジュールの一覧と一文責務、§5.2 依存の向き、§5.3 の末尾(エラー型と可視性)](../design/architecture-proposal.md)
- [open-questions-and-changelog.md](../design/open-questions-and-changelog.md)(v0.3 の M7、採用しなかったレビュー指摘)
- [M0 実装計画](../design/m0-plan.md)(workspace、並行作業の進め方)
- [M1a 実装計画](../design/m1a-plan.md)(ユーザーの回答、workspace と crate の変更、依存ルール、unsafe の方針、外部依存、Smithay の features、features とテスト用 feature)
- ADR-002(Smithay の features の置き場所)、ADR-004(ブレンド空間)、ADR-013(ネストした Wayland バックエンド)、ADR-014(GPU 資源の所有と unsafe の境界)
- [M2 実装計画](../design/m2-plan.md)(3 の 9 と 3 の 39、4.1 の層と依存、段階 0 の P3)
- [M3 実装計画](../design/m3-plan.md)(3 の 17–18、3 の 44、3 の 47、4.1、4.4、5 章の Z11、13 章)
- ADR-001(コードの出自と、新しい依存のライセンス)、ADR-014 の M3-0 の追記(`spa_fill` と `ShmBuffer::write_rows`)
- ADR-024(ポータルと D-Bus の面。koke-dbus の設計)
