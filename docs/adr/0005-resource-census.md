# ADR-005: 資源の数え方(Census)

- ステータス: 承認済み(2026-09-29)。M1a、M2、M2 の Codex の見直しの追記は M2 の完了(2026-10-08)で実装と照らして確定。M3-0 の Z2 の追記(2026-10-09。`gpu.devices`)と Z3 の追記(2026-10-09。`gpu.query_pools`)と Z4 の追記(2026-10-09。`gpu.buffer.staging_idle`)は CP-M3-0 で確定した(2026-10-10。ユーザーの決定「全部おすすめで」。m3-plan 12.1)。Z4 の idle の staging の上限(4 本、128 MiB、使われずに 600 の完了した submit で放す)も今の値で確定した(12.1 の 3)。M3 の T1 と C1 の追記(2026-10-10。`capture.sessions`)あり。M3 の C2 の追記(2026-10-10。`capture.frames`、`capture.buffers`、`capture.readback`、`gpu.image.capture`)あり。M3 の C3 の追記(2026-10-10。`capture.offscreens`)あり。M3 の P5 の追記(2026-10-10。`screencast.casts`、`screencast.buffers`)あり。CP-M3-1b の直しの E1 の追記(2026-10-10。`capture.waits`)あり。M4 の G5 の汎用の部分の追記(2026-10-10。`koke-resource::pool`)あり。M4 の G1 の追記(2026-10-10。画像の台帳の種類と `Image::count_as`)と M4 の G5 の GPU の部分の追記(2026-10-10)あり。M4 の波 1 の統合の追記(2026-10-10。koke-render のプールを `SizeClassPool` に合わせた、`image_bytes`、予算の既定)あり。M4 の G6 の追記(2026-10-11。窓の素の層、`capture.offscreens`、終了の前の待ち)あり。M4 のプール、効果のキャッシュ、世代の物の追記(2026-10-10。草案)は 2026-11-20 の M7 のマージで確定した(ユーザーの答え Q1 の (a)、judgment-log 121.10 の J-8259)

## 背景

- 長時間動くコンポジタで「リークしない」ことを、道具だけで証明することはできない。
- 過去 12 か月の実際のリーク報告は、どれも単純なヒープのリークではなかった【事実: docs/research/08】。
  - プロトコルオブジェクトや user data に置いた強参照(Smithay #1929 で WeakWindow が入った)
  - 削除の契機がないサーフェス / 出力 / クライアント単位の map(cosmic-comp #2485、#2500)
  - 描画したときにしか排出されないキャッシュ、GPU コードのエラー経路、エフェクトバッファのサイズ変動
- そこで、資源ごとに所有者を 1 つに決め、その数をテストで読めるようにして、「リークしない」を実行可能な仕様にする(設計書 §1 の 10、§6.7)。
- サーフェスの data_map への `insert_if_missing_threadsafe` は値に `Send + Sync` を要求し、wayland-backend の `ClientData` は `DowncastSync` を要求する【事実】。数を持つハンドルをここに置くには、スレッド間で安全でなければならない。

## 決定

1. **資源の数は `koke-resource::census` で数える。** API は次のとおり(M0 実装計画)。
   - `CensusKey(&'static str)`: 資源の種類。利用側が定義する。
   - `Census`: `Clone + Default`。Arc で共有し、`Send + Sync`。`track(key)`、`track_bytes(key, bytes)`、`snapshot()` を持つ。
   - `Tracked`: RAII のハンドル。キーごとの `Arc<Counter>`(atomic)と、台帳本体への `Arc` を持ち、Drop で数を戻す。Clone しない。`Send + Sync`。
   - `CensusSnapshot`: `count(key)`、`bytes(key)`、`diff(&other)`。0 件のキーと存在しないキーを同じとみなす(PartialEq も同じ)。
   - **snapshot は一時点の値である。** 台帳と全 `Tracked` が共有するゲート(`RwLock<()>`)を置き、track と Drop はゲートを書き込みで取って件数とバイト数を一緒に更新し、snapshot は読み込みで取って全カウンタを読む。件数とバイト数が食い違った値(件数 0 なのにバイトが残るなど)は観測されない。
   - 件数とバイト数は u64 で、加算の overflow や減算の underflow は不変条件の違反として panic する(黙って wrap しない)。
2. **Drop はキーの map のロックを取らず、利用者のコードへ再入しない。** ゲートを短く取ってキーごとのカウンタを減らすだけにする(進行中の snapshot があれば、それが終わるまで待つ)。ロックの poison は許容する。
3. **台帳はインスタンスごとに持つ。** グローバルな可変カウンタは使わない。
4. **テストは基準線で判定する。**
   - 統合テストは、収束させた後の snapshot を基準線にし、操作の後に再び収束させて `assert_census_eq!(base, now)` で比べる。差分は読みやすく表示する。
   - churn(M0 では xdg_toplevel のマップと破棄 / 切断、役割だけの破棄を 200 回)の各反復の後に、生きているクライアント・toplevel・サーフェスの数を台帳で確かめ、最後に基準線に戻ること。最後の切断で初めて解放されるリークも、各反復の検査で見つかる。
   - わざと `WlSurface` や `Window` の複製を保持すると、台帳の該当項目が戻らないことを確かめ、検出器そのものをテストする。
   - 新しい種類の資源を追加するときは、台帳の項目と churn テストを先に書く。
5. **M0 で数えるもの**: `clients`、`surfaces`、`toplevels`(role を持ってから破棄まで)。
   - 「マップ済み」は台帳ではなく、状態として問い合わせる(`RendererSurfaceState::buffer().is_some()`)。
   - クライアントの `Tracked` は ClientData に、サーフェスの `Tracked` は data_map に置く。data_map は最後の `WlSurface` 参照が解放されたときに drop されるので、比較は dispatch とクリーンアップが収束した後に行う。
   - toplevel の `Tracked` は、登録簿が所有するレコード(`WindowRecord { window, tracked }`)に置く。`Window` の user data に置くと、どこかが `Window` の複製を保持している間は数が戻らず、「登録簿が唯一の所有者」という決定 6 と食い違う。`Window` の複製は `WlSurface` を保持するので、その間は `surfaces` が残る(正しい挙動で、テストで固定している)。
6. **所有の規則と組み合わせる。** kokeWM のドメインレコードはレジストリ(`WindowRegistry<P>`、世代 ID)が唯一の所有者になり、toplevel の破棄とクライアント切断のどちらの経路でも冪等に削除する。

## 検討した代替案

- **RAII だけに頼り、問題が出たらプロファイルする**: 上のリークはどれも論理的なリーク(生きた参照と、削除されない map)で、RAII では捕まらない。GPU と fd のリークはヒーププロファイラにも見えない。
- **jay の rc_tracking のような追跡アロケータ**: 参照元を特定できるが、重く、unsafe なポインタ走査が要り、CPU ヒープしか見えない。台帳の数で局所化できないリークが出たときに、feature で有効にする軽い変種を検討する。
- **単一スレッド用の台帳(Rc / Cell)**: data_map と ClientData に置けない。M0 実装計画の改訂 2 で `Send + Sync` にした。
- **「マップ済み」も台帳で数える**: 状態であって資源ではないので、台帳には入れない。

リークしやすい部分を外部プロセスに置くこと(xwayland-satellite、ポータル、将来のプラグイン)は、この決定と組み合わせて使う(設計書 §6.7)。

## 結果

- 良い点
  - 「リークしない」が TDD で書ける仕様になる。本番でも台帳を出せる(`kokectl debug census`、M2)。
  - atomic のカウンタなので、どのスレッドで Drop しても数が合う。
- 悪い点・影響
  - 新しい種類の資源ごとに台帳の項目を足す規律が要る。
  - 「収束」の定義(dispatch、クリーンアップ、後のマイルストーンではアニメーションと GPU 完了)を決定的にしないと、テストが不安定になる。
- この ADR の範囲外
  - 完了時点まで解放を遅らせる retire キューは M1a、エフェクト用のプールとエフェクトキャッシュの二層所有は M4 で扱う。GPU バイト数、fd 数などの項目もそのときに足し、この ADR を更新する。

## 追記: M1a(2026-09-29)

M1a 実装計画の第 4 版に基づく草案。M1a の完了(CP5)で、実装と照らして確定する。上の「この ADR の範囲外」のうち、retire キューと GPU・fd の項目をここで扱う。

1. **retire は `koke-resource::retire` の純粋な型で表す。** GPU の完了まで解放を遅らせる。
   - `GpuPoint(u64)`: timeline semaphore の値。`ZERO`、`new`、`get`、`next`(overflow は panic)。
   - `CompletionSource`: 完了が分かっている最新の点を返す(`completed()`)。ブロックしない。koke-gpu の `GpuDevice` が実装する(デバイスロストの後は `last_submitted()` を返す)。テストでは `ManualCompletion`(後退は panic)を使う。
   - `Retirement<G>`: `(GpuPoint, G)` の列。`defer(until, item)` の順は点の順とは限らない。`take_completed(completed)` は完了した点以下の項目を取り出し、`take_all()` はデバイスの破棄のときだけ使う。
   - 設計書 §5.3 の `collect` は `take_completed` に名前を変えた。
   - 利用者は 2 つ。koke-gpu は GPU オブジェクト(一時的な wait semaphore を含む)の破棄を、app はクライアントのバッファの release を、GPU が読み終わるまで遅らせる(`Retirement<Vec<Buffer>>`。ADR-015)。
2. **取り出してから破棄する。回収は描画に依存しない。**
   - `take_completed` と `take_all` は `#[must_use]` で、項目を返すだけにする。呼び出し側はキューの借用を離してから破棄する(`let done = q.borrow_mut().take_completed(p); drop(done);`)。破棄の中の Drop が同じキューに再び defer しても、`RefCell` を二重に借りない(`drop_that_defers_again_does_not_double_borrow`)。
   - 回収は、GPU の完了(sync_file の readable を calloop に登録する)と、1 秒のアイドルタイマで行う。描画があるかどうかに依存させない(設計書 §3.2 のメモリモデル)。「描画したときにしか排出されない」ものは、背景に挙げたリークの型の 1 つである。vk_smithay のキャッシュの掃除も、同じ理由でアイドルタイマから呼ぶ。
3. **`gpu.*` のキーは、本当に破棄したときに数を戻す。**
   - koke-gpu のハンドルの Drop は、中身を生の `Garbage` に移して retire に積むだけで、`Garbage` が台帳の `Tracked` を運ぶ(ADR-014)。したがって、数が減るのは GPU が使い終わって実際に破棄したときである。
   - 台帳のキーは、利用側が定義する(決定 1)。M1a で足すものは次のとおり。
     | 定義する側 | キー |
     |---|---|
     | koke-gpu(`census_keys`) | `gpu.image.imported_dmabuf`、`gpu.image.foreign_target`、`gpu.image.shm`、`gpu.image.scene`、`gpu.buffer.staging`、`gpu.buffer.readback`(件数とバイト数)、`gpu.pipeline`、`gpu.retire_pending`、`gpu.submit_in_flight`、`fd.sync_file`(件数) |
     | vk_smithay(件数のみ) | `vk_smithay.dmabuf_cache`、`vk_smithay.target_cache`、`vk_smithay.surface_textures`。キャッシュの保持と retire の遅れを区別する |
     | output::nested | `nested.host_buffers`(登録中)、`nested.in_flight`(ホストが保持中) |
     | app | `app.client_buffers_in_flight`、`app.pending_dmabuf_imports` |
4. **基準線の取り方(M1a)**
   - GPU テストは、`GpuTestEnv::baseline()`(完了まで maintain した後の台帳と、sync_file / dmabuf / memfd の fd の数)を基準線にする。gpu-allocator は空のブロックを 1 つ残すので、暖機の後に取る。
   - L2(`RecordingRenderer`)、L3(実 GPU)、e2e の終了時検査(`--census-check`)のすべてで、churn の後に基準線に戻ることを確かめる。`--census-check` は、クライアントがいなくなり GPU が完了するまで maintain した後のクライアント単位のキーと、出力と提示部を破棄した後の出力単位のキーを確かめる(M1a 実装計画の「kokewm(bin)と CLI」)。
   - kokewm の終了時に、validation のオブジェクトトラッカのリーク報告も 0 件であることを確かめる(ADR-014)。
   - 段階 3(m1a-plan.md 第 7 版): `--census-check` のクライアント単位のキーは、最初のフレームの値ではなく 0 と比べる。`--run` のクライアントは最初のフレームより前につながりうるので、その時点の値は基準線にならない。終了の手順はすべてのクライアントを終わらせ、タイムアウト 0 の dispatch で去ったクライアントの fence の待ちを外してから数える。app の台帳のキーに `app.fence_waits`(クライアント単位)がある。
   - 段階 5(m1a-plan.md 第 9 版の L1 と L2、2026-10-01): 上のオブジェクトトラッカの報告は、デバイスが本当に壊されたときにしか走らない。報告が走ったこと(デバイスを壊せたこと)を、終了の検査が要約の行の `device=destroyed|kept` で示す。台帳はデバイスの持ち手を数えないので、持ち手のリークは台帳ではなくこの検査が見つける(`device=kept` は ERROR を出し、`--census-check` のときは終了コード 3。逸脱 5)。gpu-allocator に残った割り当ても、`koke-gpu-allocator-leak` として validation の数に入る(validation の有無によらない)。詳しくは ADR-014 の「追記: M1a 段階 5」。

## 追記: M2(2026-10-08)

M2 の実装(ブランチ `m2`、1b4fe94)と照らして書いた。m2-plan.md 10 章の「台帳のキー、出力の集合が変わるときの基準線」を扱う。ステータスは変えない(m2-plan の P1。M1a / M1b の完了の文書と一緒に後で確定する)。

1. **M2 で足したキー**(決定 1 のとおり、利用側が定義する)
   | 定義する側 | キー | 数えるもの |
   |---|---|---|
   | app(`app::census_keys`) | `app.popups` | xdg_popup。作ってから xdg_popup が去るまで(A5) |
   | app | `app.drags` | クライアントの間のドラッグ。始めから落とすか取り消すまで(A11) |
   | app | `app.layers` | layer surface。作ってからクライアントが壊すまで(D1) |
   | app | `app.ime.text_inputs`、`app.ime.input_methods`、`app.ime.keyboard_grabs`、`app.ime.virtual_keyboards`、`app.ime.popups` | IME のシェルの資源。それぞれが去るか、そのクライアントが去るまで(I2–I6) |
   | app | `tty.outputs` | TTY の駆動している head。その出力の最初のフレームから head を手放すまで(B4) |
   | app | `app.output_globals` | TTY の head の `wl_output` の global。作ってから、head を手放した 5 秒後に消すまで(O4。ADR-019 決定 5) |
   | cursor(`cursor::cache`) | `cursor.images` | テーマのカーソルの画像。件数とバイト数(A6) |
   - 計画(m2-plan 1.1、4.4)の `app.outputs` は作らず、`tty.outputs` と `app.output_globals` の 2 つにした。タイマ、ポリシーの接続、監督しているサービス、IPC の接続には、M2 ではキーを作っていない。
   - 終了の検査(`app::selfcheck`)では、`app.popups`、`app.layers`、`app.ime.*` をクライアント単位の種類(0 と比べる)に、`tty.outputs` と `app.output_globals` を出力単位の種類に入れた。`app.drags` と `cursor.images` はどちらにも入れていない。

2. **出力の集合が変わるときの基準線**
   - 出力の集合が変わる試験は、同じ集合に戻してから比べる。去った head の global は 5 秒残るので、それが消えるまで待ってから台帳を取る(L3 の `a_hundred_unplug_cycles_leave_the_census_at_baseline`: 抜き差しの前の台帳と、100 回の後に去った head の global が消えてから取った台帳を比べる)。
   - pause をまたいで比べる種類(`STABLE_ACROSS_PAUSE`、ADR-016 決定 7)に `tty.outputs` と `app.output_globals` を足した。pause は出力の模型を壊さないので、同じでなければならない。hotplug は出力の集合を変えるが、pause の間は落ち着いた変更を当てない(ADR-019 決定 5)。
   - VT の往復、DPMS、起床、抜き差しの各 100 回(L3。m2-plan O7)は、VT の往復と同じキーで比べる。繰り返しの枠は `testkit::resume_cycles`(戻るまでの時間の要約の行も出す。製品の stats ではない)。
   - スケールの churn は、L3 の 100 回で台帳が元に戻り KMS に触れないこと(`a_hundred_scale_changes_never_touch_kms_and_leave_the_census_as_it_was`)を、L2 の 1000 回で隙間がなく全窓に届くこと(`a_thousand_scale_changes_leave_no_gaps_and_every_window_reachable`)を見る。

3. **長いセッションでの台帳**
   - 8 時間のソークの代わりに、15 分ごとと終了の手順の最初に、台帳の全種類の数とバイト数、RSS、開いた fd を 1 行に書く(`app::census_curve`。m2-plan 3 の 41)。U4 はこの曲線で、説明できない増え方がないかを見る。
   - `kokectl debug census` は、今の台帳を返す(ADR-020 決定 9)。

4. **M2 で見つけた論理的なリーク**(背景の型のとおり、台帳と終了の検査が見つけた)
   - S6a の s6-media(m2-plan 15.10): `app::idle` が idle-inhibitor の surface を強い `WlSurface` で持ち、Smithay は inhibitor がクライアントと一緒に去っても知らせないので、終了の検査で `surfaces`、`gpu.image.imported_dmabuf`、`vk_smithay.dmabuf_cache` が残った(終了コード 3)。`Weak<WlSurface>` で持つように直し、L2 と L3 の試験を足した。
   - Smithay 928d4a9 は、クライアントが壊した drm-syncobj のタイムラインの syncobj のハンドルを、kokeWM が終わるまで消さなかった。カーネルの中に溜まり、台帳には見えない。Smithay の patch で直した(ADR-015 の追記 M2)。台帳が見ない資源のリークは、GPU の試験がハンドルを数えて確かめる。

## 追記: M2 の Codex の見直し(2026-10-08)

M2 を main に入れる前の Codex の見直し(`docs/design/m2-codex-review.md`)の B1-05 を、直しの波 1 で直した。決定は変えない。ステータスも変えない。

1. **`GpuDevice` の `CompletionSource` は、読めない timeline を完了と数えない**(追記 M1a の 1 の「デバイスロストの後は `last_submitted()` を返す」をはっきりさせる。B1-05)。
   - `completed()` は、timeline が読めればその点、`GpuError::DeviceLost` なら `last_submitted`(もう何も走らない)、ほかの失敗(`vkGetSemaphoreCounterValue` の OUT_OF_HOST_MEMORY など)なら WARN を出して、前に読んだ点を返す(koke-gpu の `reported_completion`)。
   - 前は、どの失敗でも `last_submitted` を返したので、一時の失敗で retire の項目を GPU の完了の前に破棄しえた(文書の「ロストの後だけ」に反した)。今の使い手は届かない: koke-gpu の中は fallible な固有の `completed()` を使い、kokewm-core の `GpuTimeline` は Err をロストに上げる。
   - 前に読んだ点を返すので、値は後戻りしない(`ManualCompletion` の規則と同じ向き)。
   - M3-0 の Z2 で、ロストの後と世代をまたいで確かめ直す(m3-plan 5 章)。

## 追記: M2 の完了の照合(2026-10-08)

M2 を main に入れる前に、HEAD(96b6baf)のコードと照らした。決定は変えない。

1. **決定と追記 M1a の形はコードのとおり**: `koke_resource::census` の `CensusKey`、`Census`(`track`、`track_bytes`、`snapshot`)、`Tracked`(`#[must_use]`、Clone なし)、`CensusSnapshot`(`count`、`bytes`、`diff`。0 件のキーはないキーと同じ)、`RwLock<()>` のゲート、`checked_add` / `checked_sub` の panic、testkit の `assert_census_eq!`、`WindowRecord` が持つ toplevel の `Tracked`、`WindowRegistry<P>`。`koke_resource::retire` の型(`GpuPoint`、`CompletionSource`、`ManualCompletion`、`Retirement` と `#[must_use]` の `take_completed` / `take_all`)と `drop_that_defers_again_does_not_double_borrow` もそのまま。
2. **M1b で足したキー**(M1b の追記は書いていなかった)
   | 定義する側 | キー | 数えるもの |
   |---|---|---|
   | koke-gpu(`census_keys`) | `gpu.image.effect_cache` | 効果の捕捉の画像(`MemoryCategory::EffectCache`)。件数とバイト数(ADR-003 の追記「M1b と M2 の完了の照合」) |
   | koke-gpu | `gpu.image.compositor` | kokeWM が自分で作る画像のテクスチャ(`MemoryCategory::CompositorTexture`。オーバーレイの画像: M1b のデバッグのカーソル、M2 のテーマのカーソル)。件数とバイト数(ADR-009) |
   | backend::tty::color(`writer::PROPERTY_BLOB`) | `kms.property_blob` | HDR_OUTPUT_METADATA の blob(ADR-008) |
   - 3 つとも、終了の検査では出力単位の種類(`app::selfcheck` の `OUTPUT_SCOPED`)。pause をまたいで比べる種類(`STABLE_ACROSS_PAUSE`)には `kms.property_blob` だけを入れた(ADR-008)。
3. **回収の経路**(追記 M1a の 2): GPU の完了の fence を見張れないとき(fence をエクスポートできないなど)は、仕事が残っている間 4 ms ごとに timeline を読む(`app::completion` の `COMPLETION_POLL`。GPU-8)。アイドルの保守は 1 秒ごと(`app::runtime` の `MAINTAIN_INTERVAL`。キャッシュの掃除と retire。census の曲線の行もここで書く)。
4. **追記 M2 の事実**(キー、`app::selfcheck` の分け方、基準線の試験の名前、`app::census_curve` の 15 分、`kokectl debug census`、`app::idle` の `Weak<WlSurface>`)はコードのとおり。Codex の見直しの直しの波 1–3 は、キーも終了の検査の分け方も変えていない。

## 追記: M3-0 の Z2(2026-10-09。デバイスロストからの復帰)

ブランチ `m3` の Z2 の最初の波で、台帳にキーを 1 つ足した(ADR-021)。決定は変えない。

1. **`gpu.devices`**(koke-gpu の `census_keys::DEVICES`): 生きている `DeviceShared` の数。`DeviceShared` が開くときに `Tracked` を 1 つ取り、落ちるまで持つ(`KG/device.rs`)。定常は 1。デバイスロストからの復帰は、作り直しの後にこの値が基準線(1)に戻ることを試験で見る(古いデバイスがキャッシュや Smithay の surface の表に生き残っていないこと。ADR-021 決定 3)。
   - 終了の検査の分け方(`app::selfcheck`)には入れない(クライアント単位でも出力単位でもない。デバイスは最後に壊れる)。pause をまたいで比べる種類にも入れない。GPU の基準線の比較(`GpuTestEnv::assert_back_to`)では、デバイスは開いたままなので 1 のまま差が出ない。
   - `kokectl debug census` には出る(生きている資源のあるキーを並べる)。1 件以上で現れる。

## 追記: M3-0 の Z2 の作り直しの波 A-2(2026-10-09。`vk_smithay.textures`)

`VkTexture` を renderer の表のハンドルにした(ADR-014 の追記 M3-0 の Z2 の作り直しの波 A-2)ので、台帳にキーを 1 つ足した。決定は変えない。

1. **`vk_smithay.textures`**(`vk_smithay::texture_table::TEXTURES`。件数のみ): renderer の `TextureTable` の項目の数。import したテクスチャ(クライアントの dmabuf と shm、コンポジタ自身のメモリの画像)ごとに 1 つ。項目はハンドルの複製(キャッシュ、Smithay の surface ごとの表、オーバーレイのキャッシュ、要素)が 1 つでも生きている間と、それが消えた後の次の掃除(`sweep_caches`: フレームの開始、`cleanup_texture_cache`、1 秒ごとのアイドルの保守、終了の手順の検査の前)まで数える。
   - キャッシュの 3 つのキー(`dmabuf_cache`、`target_cache`、`surface_textures`)との違い: あちらはキャッシュが持つ項目、こちらはテクスチャの持ち主の表の項目で、キャッシュに入らないテクスチャ(メモリの画像、surface なしの shm の import)も数える。ハンドルが消えたのに表に残る数は、次の掃除までの遅れで、漏れではない。
   - 画像そのものは前のとおり koke-gpu の `gpu.image.*` で数える。表の項目は画像を持つので、ハンドルがすべて消えても、掃除までは画像も retire に入らない(前は最後の `VkTexture` が落ちたときに入った)。終了の手順は台帳の検査の前に掃除するので、`check_clients_gone` と `check_outputs_gone` の結果は変わらない。
   - 終了の検査の分け方(`app::selfcheck`)には入れない: クライアントのテクスチャとコンポジタ自身の画像が混じり、どちらの単位とも言えない。それぞれの画像は `gpu.image.shm`、`gpu.image.imported_dmabuf`(クライアント単位)と `gpu.image.compositor`(出力単位)が 0 と比べられる。pause をまたいで比べる種類にも入れない(オーバーレイの画像はその時の場面に従う)。
   - デバイスロストからの作り直し(ADR-021)では、古い renderer を落とすと古い表の項目が 0 になる。作り直しの後に台帳を基準線と比べるとき(計画の B10、B12)、このキーは各出力の 1 フレームの後に(描かれた surface の import の後に)見る。隠れた surface は描かれるまで import されないので、それまでは低くてよい。
   - `kokectl debug census` には出る。`gpu.devices` と同じく、1 件以上で現れる。
2. **試験**: L0 の `vk_smithay::texture_table::tests::entries_of_dropped_handles_are_swept`(掃除まで数え、掃除で減る)と `a_handle_resolves_while_its_entry_lives`。GPU の `vk_smithay::gpu_tests::churn_imports_binds_and_drops_back_to_baseline`(T-5)は、台帳の基準線の比較にこのキーも入る(各回の終わりの掃除の後に 0 に戻る)。


## 追記: M3-0 の Z3(2026-10-09。`gpu.query_pools`)

パスごとの GPU の時刻(ADR-014 の追記 M3-0 の Z3)で、台帳にキーを 1 つ足した。決定は変えない。

1. **`gpu.query_pools`**(koke-gpu の `census_keys::QUERY_POOLS`): 生きている timestamp の query の pool の数。時刻を書くデバイスが開くときに 1 つ作り、デバイスと一緒に壊す(`KG/device/timestamps.rs`)。定常は 1、時刻を書かない装置では 0。
   - pool はデバイスの世代に属し、作り直しで新しいデバイスのものに替わる。作り直しの後に 1 であることを、TTY の L3 `a_rebuild_leaves_no_query_pool_of_the_old_device` が `gpu.devices` 1 と一緒に見る(ADR-021 の追記 M3-0 の Z3)。
   - スロットごとの範囲は数えない(pool の中の割り当てで、Vulkan の物ではない)。開いた後は変わらないので、GPU の基準線の比較(`GpuTestEnv::assert_back_to`)に差は出ない。終了の検査の分け方と pause をまたぐ比較には入れない(`gpu.devices` と同じ)。
   - `kokectl debug census` には出る。1 件以上で現れる。


## 追記: M3-0 の Z4(2026-10-09。`gpu.buffer.staging_idle`)

shm を staging へ直接写し、staging のバッファを使い回す(ADR-014 の追記 M3-0 の Z4)ので、台帳にキーを 1 つ足した。決定は変えない。

1. **`gpu.buffer.staging_idle`**(koke-gpu の `census_keys::BUFFER_STAGING_IDLE`、`MemoryCategory::IdleStaging`。件数とバイト): upload が終わり、デバイスが次の upload のために持っている staging のバッファ。最大 4 本、128 MiB で、最後の使用の後に 600 の submit が完了しても使われなければ `maintain` で壊す。使い回されて upload を持つ間は `gpu.buffer.staging` に数える(同じバッファの数えるキーが替わる)。
   - `gpu.buffer.staging` の意味は「upload を持つ staging」になった。upload の完了と maintain の後に 0 に戻るのはこれまでどおりで、そのバッファは `gpu.buffer.staging_idle` に移る(koke-gpu の `maintain_frees_without_rendering` をこの形にした)。
   - idle の列はデバイスのもので、デバイスと一緒に壊れる(ロストの後は `discard_deferred` で)。終了の検査の分け方(`app::selfcheck`)と pause をまたぐ比較には入れない(staging はどちらにも入っていない)。GPU の基準線の比較(`GpuTestEnv::assert_back_to`)は暖機の後に取るので、同じ大きさの upload を繰り返す試験では差が出ない(使い回すので増えない)。
   - `kokectl debug census` には出る。1 件以上で現れる。

## 追記: M3 の T1 と C1(2026-10-10。`capture.sessions`)

ADR-010 決定 17 のキーの最初の 1 つを入れた。決定は変えない。

1. **`capture.sessions`**(kokewm-core の `app::census_keys::CAPTURE_SESSIONS`。件数だけ): ext-image-copy-capture のセッションとカーソルのセッションを、kokeWM が持つ間(Smithay が `new_session` か `new_cursor_session` で渡してから、源が消えて落とすか、クライアントが壊すか去るまで)。**CP-M3-1a の D2-1 で改めた(2026-10-10)**: 数えるのは Smithay がそのセッションの data を持つ間(`Tracked` をセッションの `user_data` に置く)。kokeWM が落とした後も、クライアントが object を壊すか去るまで数え、Smithay が data を落とさなければ(cursor session の循環。Smithay の patch 10 で直した)終了の検査で残る。クライアント単位の種類で、終了の検査(`app::selfcheck` の `CLIENT_SCOPED`)で 0 と比べる。PipeWire のストリームと 1 回きりのスクリーンショットは、それを作る P5 と P6a が同じキーに数える。
2. ADR-010 決定 17 の残りのキー(`capture.frames`、`capture.buffers`、`capture.offscreens`、`capture.readback`)は C2 と C3。

## 追記: M3 の C2(2026-10-10。`capture.frames`、`capture.buffers`、`capture.readback`、`gpu.image.capture`)

ADR-010 決定 17 のキーのうち C2 のものを入れた(ADR-010 の追記 M3 の C2 の 12)。決定は変えない。どれもクライアント単位の種類で、終了の検査(`app::selfcheck` の `CLIENT_SCOPED`)で 0 と比べる。

1. **`capture.frames`**(kokewm-core の `app::census_keys::CAPTURE_FRAMES`。件数だけ): image-copy のフレームを、kokeWM が `frame` で受けてから success か fail を送るまで(待ち、描いて完了待ち。クライアントが壊せば、そのとき落ちる)。
2. **`capture.buffers`**(`vk_smithay::renderer::capture::CAPTURE_BUFFERS`。件数とバイト): shm の道のセッション専用の画像を、レンダラのキャッシュが持つ間(セッションの鍵が落ちて次の掃除まで。作り直しでは古いレンダラと一緒に)。バイトは行 × 高さ(確保の丸めを含まない。丸めた大きさは下の 4)。
3. **`capture.readback`**(同じ所の `CAPTURE_READBACK`。件数とバイト): 読み戻して、まだクライアントのプールに書いていないもの(完了待ちのフレームの読み戻し)。
4. **`gpu.image.capture`**(koke-gpu の `census_keys::IMAGE_CAPTURE`。`MemoryCategory::CaptureBuffer`): 上の 2 の画像の GPU の確保。
5. 試験: L2 の `a_thousand_captures_leave_the_census_as_it_was` と `a_hundred_losses_during_a_capture_leave_the_census_as_it_was`(偽の描き手で `capture.frames` と `capture.sessions`)、L3 の headless の 10 回のロストと e2e `headless_capture`(`--census-check` の終了の検査)。`capture.offscreens` は C3。

## 追記: M3 の C3(2026-10-10。`capture.offscreens`)

ADR-010 決定 17 の最後のキーを入れた(ADR-010 の追記 M3 の C3 と C4 の 9)。決定は変えない。

1. **`capture.offscreens`**(kokewm-core の `app::census_keys::CAPTURE_OFFSCREENS`。件数とバイト): 窓のキャプチャとカーソルのセッションのオフスクリーン(`app::capture::Offscreens`)を、セッションの最初のフレームで作ってから、セッションの鍵が落ちて次の掃除まで(作り直しでは `Runtime::begin_rebuild` が全部落とす)。バイトは幅 × 高さ × 8(FP16 の RGBA)。オフスクリーンのシーンの GPU の画像は `gpu.image.scene` にも入る。クライアント単位の種類で、終了の検査(`app::selfcheck` の `CLIENT_SCOPED`)で 0 と比べる(`Runtime::clients_closed` が先に掃除する)。
2. カーソルのセッションはカーソルの絵のキャッシュ(`cursor.images`)を使う。セッションが終わっても、出力の大きさとほかのカーソルのセッションの大きさの絵は残る(キャッシュ。L2 の台帳の比べは、その絵を先に読んだ基準線と比べる)。
3. 試験: L3 の `a_toplevel_capture_shows_the_window_even_hidden`(1 つ)、e2e `headless_capture_toplevel`(`--census-check` の終了の検査)。

## 追記: M3 の P5(2026-10-10。`screencast.casts`、`screencast.buffers`)

1. `screencast.casts`(`KC/app/census_keys.rs`): ScreenCast の面のキャスト(PipeWire のストリーム)ごとに 1、始めてから止まるか終わるまで。
2. `screencast.buffers`: キャストの PipeWire のバッファ(件数とバイト。stride × 高さ)、ストリームが足してから外すかキャストが止まるまで。memfd の道のキャストの画像は C2 の `capture.buffers` と `gpu.image.capture` に数える。
3. どちらもクライアント単位(`CLIENT_SCOPED`): キャストはクライアントの接続ではなく D-Bus の面のものだが、終了の `close_clients` が最初にすべてのキャストを終える(`State::end_casts`)ので、クライアントを閉じた後の検査で 0。試験は L2 の `app::screencast::tests`(停止とロスト 100 回の後に基準線)と e2e の `screencast`(止めた後に 0、終了の `--census-check`)。

## 追記: CP-M3-1b の E2(2026-10-10。`app.sandbox_listeners`)

CP-M3-1b の見直しの E2-1 の直し(ADR-020 の追記 CP-M3-1b の E2)で 1 つ足した。決定は変えない。

1. **`app.sandbox_listeners`**(kokewm-core の `app::census_keys::SANDBOX_LISTENERS`。件数だけ): sandbox の launcher が commit した security-context の listen のソケットを、ループが受け持つ間(`SecurityContextHandler::context_created` から、launcher が close の fd を閉じるか、源が誤るか、受け付けるものなしに目覚め続けて外れるまで。足せなかった源はすぐ)。`SandboxListener` が `Tracked` を持つ。
2. 終了の検査(`app::selfcheck`)では比べない: context は作ったクライアントより長く生き(プロトコルの求め)、ループと一緒に落ちるので、クライアント単位でも出力単位でもない。`kokectl debug census` には出る。
3. 試験: L2 の `app::security_context::tests` の `a_closed_context_serves_no_new_client`(close で 1 から 0)、`a_listening_socket_its_launcher_shut_down_is_no_longer_served`、`a_listen_fd_that_is_not_a_listening_socket_is_refused`(断った fd は数えない)、`a_listener_that_fails_ends_its_context_and_not_the_loop`。

## 追記: CP-M3-1b の直し E1(2026-10-10。`capture.waits`)

1. `capture.waits`(`KC/app/census_keys.rs`): image-copy のフレームが、描き先の dmabuf の読み手と書き手を待つ calloop の source(ADR-010 の追記 CP-M3-1b の 1)ごとに 1、フレームが来てから、バッファが空くか、フレームが終わって source が次の dispatch で外れる(登録の前なら、その場で捨てる)まで。フレームはセッションに 1 つなので、セッションあたり 1 つまで。
2. クライアント単位(`CLIENT_SCOPED`。26 個になった): クライアントが去ればセッションとフレームが落ち、次の dispatch で 0。試験は L2 の `app::capture::tests::a_frame_whose_buffer_is_busy_waits_without_holding_the_others`(待ち 1、空いて 0、待つフレームを壊して 0、クライアントが去って基準線)と L3 の headless の dmabuf の試験(終了の検査)。

## 追記: M4 のプール、効果のキャッシュ、世代の物(2026-10-10。草案。M4 の G5、G6、N4)

M4 の効果は、層(窓の surface の木を描いた画像)、スナップショット(ghost と grid の古い中身)、概観の縮図のミップの写し、効果のキャッシュ(backdrop)の画像を、フレームより長く持ち、使い回す。その持ち主と数え方を決める。決定 1–6 は変えない。新しいキーを足し(決定 1)、基準線の取り方(決定 4)にプールの回収の完了と、効果を回す soak の判定を足す。

- 根拠: `docs/design/m4-plan.md`(第 1 版)の 2.1 の 5 と 8、3 の 19–22、4.4、4.7、5 章の G5、6.4 と、成立性のスパイクの記録 `docs/research/evidence/m4-p0/README.md`(以下 RESULTS。3 章、4 章、6 章の 2 と 4)。この ADR の「この ADR の範囲外」の「エフェクト用のプールとエフェクトキャッシュの二層所有は M4 で扱う」をここで扱う。M4 の波 0(2026-10-10)に git の外で書き、M4 の始めのコミットで入れた。G5、G6、N4 の完了で実装と照らして確定する(2026-11-20 に確定した。J-8259)。
- 数のうち、刻み(64 px と 256 px)、2 秒、1 秒の保守、回収と soak の判定は計画の値。予算の既定(1 GiB と `heapBudget` の 1/4 の小さい方)と、予算に当たったときに空きを古いものから放す規則は、この追記で埋めた値(推論。judgment-log J-652)で、G5 で測って決め直す。

1. **`SizeClassPool<A: PoolAllocator>`**(koke-resource。m4-plan 3 の 19、4.4)
   - 一文責務: 画像を大きさの刻みで使い回し、使われない物を時間で放し、予算を守る。koke-resource の汎用の型で GPU を知らず、確保は `PoolAllocator`(koke-render が GPU の画像で実装する。試験は偽の確保)が持つ(設計書 §5.3、§6.7 の規則 4)。
   - API: `lease(desc) -> Result<Lease, PoolError>`、`maintain(now, completed)`、`trim(reason)`、`stats()`。`Lease` を落とすと、最後の使用の点(`GpuPoint`)と一緒に返しの要求を積むだけで、その場で放さない。

   | 項目 | 値と規則 |
   |---|---|
   | 大きさの刻み | 幅と高さをそれぞれ、1024 px までは 64 px の倍数に、1024 px より上は 256 px の倍数に切り上げる |
   | 空きの鍵 | (刻んだ幅、刻んだ高さ、形式、usage、level の数)。違う鍵の空きは使わない |
   | 借り | 同じ鍵の空きがあれば、いちばん新しく空いた物を使う。なければ新しく確保する |
   | 返し | `Lease` を落とすと返しの途中(returning)。その最後の使用の点が完了したら(`maintain` の `completed`)空き(idle)に入る。完了の前に空きに入れず、放さない |
   | 放し(時間) | 空きに入ってから 2 秒使われない物を、次の `maintain` で放す(時間だけで。数の上限はない)。`maintain` はアイドルの保守(1 秒ごと。`MAINTAIN_INTERVAL`)と GPU の完了で呼ぶ |
   | trim | `trim(reason)` は空きを全部放す(返しの途中は完了を待つ)。きっかけ: 全部の出力の DPMS off、VT を離れる、長く隠れた出力、suspend、メモリの圧(`VK_EXT_memory_budget` の使用が予算に近い) |
   | 予算 | `min([effects] pool_budget_mib(既定 1024), デバイスローカルのヒープの heapBudget の 1/4)`(案。`heapBudget` は `memory_report` の最新の値。拡張がなければ設定の値だけ) |
   | 予算の数え方 | 借りている画像、空きの画像、返したが GPU の完了がまだの画像の和を、確保の本当の大きさ(`VkMemoryRequirements.size`。刻みの余白とミップを含む)で。いつも予算以下 |
   | 予算に当たったとき | 新しく確保すると予算を越えるなら、空きを古いものから放して入るかを見る(案)。それでも越えるなら `PoolError::OverBudget`(型つきの誤り)。呼び手は効果を簡単な形に落とす(層なしの wobbly は単一の surface の窓だけ、など。ADR-027) |

   - 回収の完了(m4-plan 2.1 の 5): 使い手が全部ハンドルを落とし、最後の使用の submit が GPU で完了し、そこから 2 秒の後の次の `maintain` で、空きのバイトが 0 になる。完了がなければ 0 にならない(L0。`ManualClock` と偽の完了)。
   - プールはレンダラの世代のもの(3)で、待ちの描画(ADR-003 の追記 M4 の 2)に握られている画像は返しの途中にも入れない(返しはその待ちを記録した submit の点の後。P0 の空きの表はハンドルだけを見て空きに入れた。RESULTS 6 章の 4)。

2. **画像のキーは今の持ち手で替わる**(決定 1 のキーは利用側が定義する、のまま)。プールの画像は、その時の持ち手の種類で数える。同じ画像の数えるキーが借りと返しで替わるのは、staging の `gpu.buffer.staging` と `gpu.buffer.staging_idle`(追記 M3-0 の Z4。`Block::count_as`)と同じ形にし、koke-gpu の画像にも数える種類を替える入口(案: `Image::count_as(MemoryCategory)`。台帳の数だけを替え、Vulkan に触れない)を足す。

   | 画像の状態 | キー(koke-gpu の `census_keys`) | `MemoryCategory`(新) | 終了の検査の分け方 |
   |---|---|---|---|
   | 層(素の層、合成の層、概観の縮図のミップの写し)として借りている | `gpu.image.layer` | `Layer` | どちらにも入れない |
   | スナップショット(ghost、grid の古い中身)として借りている | `gpu.image.snapshot` | `Snapshot` | どちらにも入れない |
   | 効果のキャッシュ(backdrop)として出力が借りている | `gpu.image.effect_cache`(今のキー) | `EffectCache`(今の種類) | 出力単位(`OUTPUT_SCOPED`)のまま |
   | 返したが最後の使用がまだ完了していない | `gpu.image.pool_returning` | `PoolReturning` | どちらにも入れない |
   | 空き | `gpu.image.pool_idle` | `PoolIdle` | どちらにも入れない |

   - 件数とバイト数を数える。バイトは確保の本当の大きさ。
   - **デバイスの寿命の種類**: `layer`、`snapshot`、`pool_returning`、`pool_idle` は、出力単位(`OUTPUT_SCOPED`)にもクライアント単位(`CLIENT_SCOPED`)にも入れない。層とスナップショットはフレームより長く生き、どの出力でも sample され(m4-plan 3 の 21)、空きはデバイスの寿命なので、出力を壊した後に 0 を求めると誤って落ちる(P0 で層を `gpu.image.effect_cache` で数えたら、終了の検査の `check_outputs_gone` で `CensusCheckFailed` になった。RESULTS 4 章の 1)。レンダラを落とすと 0 になる種類で、`gpu.devices` と同じく終了の検査の分け方と pause をまたぐ比較(`STABLE_ACROSS_PAUSE`)には入れない。
   - **効果のキャッシュの借りは出力単位のまま**: 出力の `Backdrops` が借りている間は `gpu.image.effect_cache` で数え、出力が壊れると借りは返り(`pool_returning` を経て `pool_idle`)、出力単位のキーは 0 になる。終了の検査の今の分け方は変えない。
   - m4-plan 4.1 の koke-gpu の行は新しい種類を Layer、Snapshot、PoolIdle の 3 つと書くが、4.4 と 2.1 の 5(返しの途中も予算に数える)のとおり `PoolReturning` も足して 4 つにする。
   - `kokectl debug census` には、どれも 1 件以上で現れる。
   - 注(2026-11-25、M8 の普段使い。judgment-log 139 章の J-10370。**表は変えない**): kokeWM が飾る窓のゴーストの絵は、写し(スナップショット)とデコレーションの部品から組み立てた層なので `gpu.image.layer`(`Layer`)に数える(層の view は Snapshot の種類の画像に描かない)。組み立ての元の写しは、組み立てる submit が完了するまで `gpu.image.snapshot`、それから返しの途中と空き。組み立てられなかったゴースト(写しだけ)、飾らない窓のゴースト、grid の古い中身は今のまま `gpu.image.snapshot`。だから「ghost は `snapshot`」は飾った窓では「ghost は `layer`」に読み替える(ユーザー向けは `docs/daily-use.md` の「閉じる窓が枠を保つ」)。
   - 注(2026-11-26、M8 の普段使い。judgment-log 142 章の K3。**表は変えない**): kokeWM が飾る窓の概観の縮図が写す飾った層(surface とカードのデコレーションの部品の 1 枚。曲げの層と同じ `LayerRoot::Decorated`)は `gpu.image.layer`(`Layer`)で、縮図(`OffscreenKind::Thumbnail`)は今のまま `gpu.image.layer`。新しい鍵はない。縮図を描く間、飾る窓は中身だけの素の層の代わりに飾った層を持つ(影の届きの分だけ大きい)。閉じると縮図は返しの途中(`pool_returning`)を経て空き(`pool_idle`)へ、層は使われない保ちの期の 2 つ目で同じく返る。返しの途中は次の保ち(1 秒ごと)まで予算に数えるので、保ちの前のすぐの開き直しは前の縮図の分も予算に入る(judgment-log 142.5)。

3. **世代の物(`GenerationResources`)**(m4-plan 3 の 21、22、4.4、4.7。PR-02)
   - 持ち主は `VkRenderer` の中の `GenerationResources { pool, layers, snapshots }` と、koke-render の `Renderer` の待ちの表(ADR-003 の追記 M4 の 2)。どれもレンダラの世代と一緒に落ちる。fx と要素の包みは GPU の物(`Lease`、koke-render の `Texture`、`Image`)を持たず、ハンドルだけを持つ。
   - 層とスナップショットの表は、新しい表でなく `TextureTable`(表の identity の `Weak` と id のハンドル `VkTexture`。ADR-014 の追記 M3-0 の Z2 の作り直しの波 A-2)に掃除の返し先(`sweep_with`)を足したもの(P0 の 4 章の 2)。`LayerHandle` は `VkTexture` に層の鍵(窓、スケール)と revision と幾何のずれを足した型、`SnapshotHandle` は `VkTexture` に大きさとスケールを足した型(m4-plan 4.4 の `LayerStore` と `SnapshotStore` は、この表の上の見え方の名前)。
   - ハンドルが全部消えたら、次の掃除(フレームの始め、1 秒ごとの保守、終了の手順の検査の前。追記 M3-0 の Z2 の作り直しの波 A-2 の `sweep_caches` と同じ所)がその画像をプールへ返す。解けないハンドル(別の世代、消えた物)は「無い」で、使い手が決めた扱いをする(層は描き直し、ghost と grid の古い中身は終わり。ADR-027)。
   - (窓, スケール) ごとに素の層は多くて 1 枚。
   - 注(2026-10-16、M5b の CP-M5b-0 で照らした。judgment-log 40 章の J-2351。M5b の A4 の J-2324、J-2338 の残り): `GenerationResources` は M4 の案の名で、実在する型ではない(この追記の頭の行と ADR-027 の同じ名もそう読む)。GPU の画像は `VkRenderer` の `TextureTable` と koke-render の `Renderer`(`OffscreenPool`)が持つ。`WindowLayers`(`app::window_layers`)は app の論理の表として世代をまたぎうるが、古いハンドルは新しい世代で解けない。`SnapshotTable` は `VkRenderer` が持つ。`KC/app/recovery/rebuild.rs` の `Generation` は作り直しの結果の記録で、`OffscreenImage` はテクスチャの表のハンドルで、どちらも GPU の物の持ち主でない。M5b の新しい表(`YcbcrSampling` の表)も `VkRenderer` に置く(ADR-029 決定 37)。注(2026-10-16、CP-M5b-1。judgment-log 43 章の J-2546): YUV は shader の道に決めたので `YcbcrSampling` の表は作らない。YUV の plane の view は import したテクスチャ(`TextureTable`)の一部。
   - 表の項目は今のキー `vk_smithay.textures` に数える(層とスナップショットの項目も、表の項目として 1 つずつ)。
   - **待ちの入力のキー**(案): `vk_smithay.offscreen_pending`(件数)。待ちの表が持つ描画と、まだ記録されていない入力の client の `Buffer` の数。待ちは submit がない間に溜まりうる(ADR-003 の追記 M4 の 7)ので、新しい種類の資源として台帳に足す(決定 4 の「新しい種類の資源を追加するときは、台帳の項目と churn テストを先に書く」)。クライアント単位(`CLIENT_SCOPED`)に入れる: 終了の手順はクライアントを閉じる前に待ちを記録させるか取り消すので、クライアントの後は 0。記録された後のバッファは今の `app.client_buffers_in_flight` に数える。

4. **効果のキャッシュの二層の所有**(m4-plan 3 の 20。ADR-003 決定 2 の「解決先の中間画像の所有(エフェクトキャッシュとプールの二層)は M4 で決める」を閉じる。ADR-003 の追記 M4 の 3)
   - 一層目(論理): Smithay の効果のキャッシュ(`BackdropSlot<B>(RefCell<Option<B>>)`)が論理のハンドル(`BackdropKey`。`Clone + 'static`、GPU の物を持たない)を持ち、寿命は Smithay が要素の `Id` で決める。
   - 二層目(物): 鍵が解ける画像は、出力の `Backdrops` の表がレンダラの世代のプールから借りる。使い回し、予算、遅らせた放しはプールが持つ(1)。
   - 鍵の複製が全部消えたら、その出力の次に終えたフレームが借りを返す(今の「次に終えたフレームが退かせる」を「プールへ返す」に)。返した画像は最後の使用の点まで返しの途中。
   - 古い世代の鍵は「無い」に解け(何も描かない)、次のフレームで取り直す。要素の `Id` が消えると、効果のキャッシュのバイトは 1 の回収の規則で 0 になる(L2)。
   - M4 の backdrop は Invert と Copy だけ(ブラーは作らない。ADR-009 決定 5 の確かめ)。ブラーを作るときも同じ道を使う。

5. **ロストと作り直し**(ADR-021): 作り直しは古いレンダラを落とすことで、プール(借り、空き、返しの途中)、層、スナップショット、ミップの写し、待ちの描画を全部落とす。古い GPU の仕事が済んだと証明された後(`finish_rebuild` の順のまま)に落ち、新しいレンダラを入れた直後に `gpu.devices == 1`。待ちの入力のバッファは retire の前に app の保持へ移す(`LostUnproven` では放さない。ADR-003 の追記 M4 の 5)。作り直しの後の台帳は、4 つのデバイスの寿命のキーが 0 から始まり、使われると増える。

6. **基準線と soak**(決定 4 を広げる。m4-plan 2.1 の 5、6.4)
   - プールの不変条件(L0、偽の確保): いつも予算以下(借り、空き、返しの途中を本当の大きさで)、完了 + 2 秒 + 1 回の `maintain` で空きが 0、完了の前に放さない、`Lease` の drop は返しの要求だけ、大きさの刻み。
   - 効果の churn(L2): 開閉、wobbly、expo、vswitch、grid の筋書きを 1000 回。最初の 10 回をならしにして、その後の台帳を基準線にする。100 回ごとの区切りで、効果が終わり回収が済んだ時点(上の回収の完了の後)の台帳が、どのキーも基準線と同じ。上限のある溜め(idle の staging の 4 本、target のキャッシュ)は上限以下。
   - ロスト(L2 100 回、重い効果ごとに L3 10 回): 効果の状態ごと(ghost の途中、wobbly の途中、expo を開いた間、vswitch の途中、grid の crossfade の途中、cube)に注入し、どの install の直後にも `gpu.devices == 1`、台帳が上の規則で基準線と同じ。
   - 本物の確保(L3): 1000 回の借りと返しの後に、台帳が基準線と同じ。
   - **効果を回す 8 時間の soak**(headless の e2e `headless_effects_soak`。`#[ignore]`。S8 の前に 1 回): 静かに置くのでなく効果の筋書きを回し続け、30 分ごとに 5 秒の静けさを入れる。静けさのたびに、`gpu.image.pool_idle` と `gpu.image.pool_returning` が 0、各キーの台帳の最大が最初の 2 時間の最大を越えない、RSS の増えが 1 時間あたり 1 MiB 以下(ならしの後の傾き。推論)。census の曲線(追記 M2 の 3。15 分ごとの行)を解析に使う。
   - 直しが層、スナップショット、保持、プール、世代の所有、台帳のキーに触れたら、soak を回し直す(m4-plan 7.4)。

7. **試験**
   - L0(`check.sh`): koke-resource の `SizeClassPool` の試験(1 と 6 の不変条件、刻み、鍵、予算に当たったとき、`trim`)。
   - L2(`check.sh`): 要素の `Id` が消えると効果のキャッシュのバイトが 0、trim のきっかけごと、ハンドルを持ったままの作り直しで `gpu.devices == 1` とハンドルが「無い」、待ちを残したままのロスト、効果の churn の 1000 回。
   - L3(`check-gpu.sh`): 本物の確保で 1000 回、走っている submit が sample している層の画像を返してすぐ次の層に使う(返しの途中を経る)、重い効果ごとのロスト 10 回。
   - e2e: 終了の `--census-check` が、出力単位とクライアント単位の今の検査に加えて、`vk_smithay.offscreen_pending` が 0 であることを見る。

### 悪い点・影響

- 同じ画像の数えるキーが持ち手で替わるので、台帳の 1 つのキーだけでは画像の数が分からない(プールの画像の数は 5 つのキーの和)。
- 予算は確保の本当の大きさで数えるので、大きさの刻みとミップの分だけ、効果が使える面積は見かけより小さい。
- デバイスの寿命のキーは終了の検査で 0 と比べないので、漏れは 8 時間の soak と、効果の churn と、ロストの試験の基準線の比較だけが見つける(終了ではデバイスの破棄(`device=destroyed`。追記 M1a の 4)が覆う)。

### 参照(この追記)

- m4-plan 2.1 の 5 と 8、3 の 19–22、4.4、4.7、5 章の G5、G6、N4、6.4、7.4
- `docs/research/evidence/m4-p0/README.md`(3 章、4 章、6 章の 2 と 4)
- ADR-003 の追記 M4(待ちの表と決定 2 の所有)、ADR-014 の追記 M4、ADR-021、ADR-027(効果の描画と fx)
- コード: `crates/koke-resource/src/`(新しい `pool`)、`crates/koke-gpu/src/memory.rs`(`MemoryCategory`、`census_keys`)、`crates/koke-render/src/backdrop.rs`、`crates/kokewm-core/src/vk_smithay/texture_table.rs`、`crates/kokewm-core/src/app/selfcheck.rs`

## 追記: M4 の G1(2026-10-10。画像の台帳の種類と `Image::count_as`)

追記 M4 の 2 の koke-gpu の部分を、G0 と G1 の担当(koke-gpu の `memory.rs` の持ち主。M4 の波 1)が入れた。プールとその使い手(G5、G6、N4)はまだない。

- `MemoryCategory::{Layer, Snapshot, PoolReturning, PoolIdle}` と台帳のキー `gpu.image.layer`、`gpu.image.snapshot`、`gpu.image.pool_returning`、`gpu.image.pool_idle`(`koke_gpu::census_keys::{IMAGE_LAYER, IMAGE_SNAPSHOT, IMAGE_POOL_RETURNING, IMAGE_POOL_IDLE}`。件数とバイト)。`MemoryReport::by_category` は 14 の種類になる。
- `Image::count_as(MemoryCategory)`(公開): 画像の memory の台帳の項目を別の種類のキーへ移す。staging の `Block::count_as`(追記 M3-0 の Z4)と同じ `Tracked::move_to` で、snapshot が同じ画像を 2 度数えない。Vulkan に触れず、画像の Drop は移した後のキーから引く。`ImageDesc.category` は作ったときの種類のまま(確保の誤りの `OutOfMemory { category }` に使う)。
- 出力単位とクライアント単位の分け方(kokewm-core の `app::census_keys`)と `STABLE_ACROSS_PAUSE` への入れ方は、使い手を入れる G5 が決める(この 4 つのキーはどれにも入れない、の案のまま)。
- 試験: L0 `generation_images_have_their_own_census_keys`(キーの名前と種類の対応)、L3 `an_image_is_counted_as_its_holder`(PoolIdle → Layer → PoolReturning でバイトがそのまま移り、Drop と `maintain` で 0)。

## 追記: M4 の G5 の汎用の部分(2026-10-10。`koke-resource::pool`)

M4 の波 1 で、追記 M4 の 1 の `SizeClassPool<A: PoolAllocator>` を koke-resource に作った(ブランチ `m3` の d16e787 の上。GPU の確保、`GenerationResources`、`MemoryCategory` の新しい種類、trim のきっかけの結線は G5 の GPU の部分)。追記 M4 の決定は変えず、草案の形を次のとおり決めた。形は `docs/architecture.md` の koke-resource::pool。

1. **API**: `lease(width, height, desc, purpose)`(大きさは呼び手の画素で、プールが刻む。`desc` は `PoolAllocator::Desc`(GPU では形式、usage、level の数)、`purpose` は `PoolAllocator::Purpose`(GPU では層、スナップショット、効果のキャッシュ))、`maintain(now, completed)`、`trim(TrimReason)`、`set_budget(bytes)`、`stats()`。`PoolAllocator` は `bytes(&key)`(確保の本当の大きさ。確保の前に予算を見るため)、`allocate(&key)`、`count_as(&mut item, Holding)` を持つ。
2. **台帳の数え直し**(追記 M4 の 2): プールは持ち手が替わるたびに `PoolAllocator::count_as` を `Holding::Leased(用途)`、`Returning`、`Idle` で呼ぶ。GPU の実装はこれを `Image::count_as(MemoryCategory)` に写し、`gpu.image.layer`、`gpu.image.snapshot`、`gpu.image.effect_cache`、`gpu.image.pool_returning`、`gpu.image.pool_idle` に数える。偽の確保の L0 で、台帳がどの操作の後も `stats()` と同じことを確かめた。
3. **trim と返しの途中**: `trim` は空きをその場で放し、そのときの返しの途中には「完了したら空きに入れずに放す」印を付ける(草案の「返しの途中は完了を待つ」を、待った後に放すと決めた。DPMS off や suspend の後に空きを残さないため)。
4. **予算に当たったとき**(追記 M4 の 1 の案): 空きを空いた時刻の古いものから放し、それでも越えるなら何も確保せず `PoolError::OverBudget { needed, budget, in_use }`(`in_use` は借りと返しの途中のバイト)。空きを全部放しても入らないとき(`in_use + needed > budget`)は、空きを 1 つも放さずにすぐ `OverBudget` にする(失敗する `lease` は何も変えない。波 1 の見直しで足した。L0 の `a_lease_that_cannot_fit_releases_no_idle_item` と proptest)。`set_budget` で予算を下げたときも同じ順で空きを放す(借りと返しの途中は放せないので、そのときだけ一時的に予算を越えうる。`heapBudget` が下がったときの app の扱いは G5 の GPU の部分)。`maintain` も、返しを取り込んで時間で放した後に、予算まで空きを古いものから放す。このため、予算を越えている間はプールに空きがなく(越えた分は借りと返しの途中だけ)、その間の借りは空きの使い回しでも新しい確保でも `OverBudget` になり、借りと返しの途中が戻った後の `maintain` で予算以下に戻る(2026-10-11、CP-M4-1 の直し H2-1。前は空きに入れるときに予算を見ず、返しの途中から戻った画像を予算 0 でも同じ鍵で貸し出せた。L0 の `a_lower_budget_holds_once_the_returns_complete` と、`set_budget` を足した proptest)。
5. **時間で放す規則**: 空きに入るのは完了を見た `maintain` で、その時刻から `IDLE_LIFETIME`(2 秒)以上たった次の `maintain` で放す(L0: 完了を見た 500 ms の `maintain` から 2 秒の 1 ns 前は残り、2500 ms で放す)。同じ鍵の空きは最後に空いたものから使う。
6. **スレッド**: `Lease` の返しはプールと `Rc<RefCell>` で分けた待ちの列に積むので、プールと `Lease` は 1 つのスレッドのもの(レンダラのスレッド)。`Lease` はプールより長く生きてよく、そのときは `Lease` が落ちたときに物が落ちる。

## 追記: M4 の G5 の GPU の部分(2026-10-10。M4 の波 1 の作業者 1)

上の追記 M4(草案)の 2、3、5 を、波 1 の作業者 1(P0 → G5 の GPU の部分と `GenerationResources`)が実装した。草案の決定は変えない。並行の作業者の持ち場(koke-resource の汎用の `SizeClassPool` は作業者 3、koke-gpu の `memory.rs` の持ち主は作業者 2)と分けるため、次のとおりにした(judgment は作業者の報告。統合で judgment-log に移す)。

1. **台帳の種類**(2 のとおり): koke-gpu の `MemoryCategory::{Layer, Snapshot, PoolReturning, PoolIdle}` とキー `gpu.image.layer`、`gpu.image.snapshot`、`gpu.image.pool_returning`、`gpu.image.pool_idle`(`memory_report` にも出る)。種類を替える入口は `Image::count_as(category)`(草案の案のとおり。ブロックを `RefCell` に入れ、`Tracked::move_to` で 2 度数えない)。どれも `OUTPUT_SCOPED`、`CLIENT_SCOPED`、`STABLE_ACROSS_PAUSE` に入れない(L0 `pool_images_are_device_wide_and_pending_inputs_client_scoped`)。
2. **プールの置き場**: 草案 3 の `GenerationResources { pool, layers, snapshots }` のうち、プールは koke-render の `Renderer` の中の `OffscreenPool<Texture>`(`crates/koke-render/src/pool.rs`)に置いた。返しの途中から空きへ移す判定(待ちの描画が描き先か入力として持つ間は返らない、最後の使用 `Image::last_use` の完了)は koke-render の中でしか分からないため。帳簿は純粋なトレイト `PoolImage` の上の型で、偽の画像で L0 を試す。今の帳簿(刻み、返しの途中、空き、2 秒、`trim`、`stats`)は作業者 3 の `SizeClassPool<A>` と同じ規則で、統合でそれに置き換える(koke-render の `Texture` を確保する部分が `PoolAllocator` の GPU の実装になる)。`maintain` の時刻は koke-render が koke-time に依らないよう `Duration`(呼び手の時計の起点からの時間)。
3. **予算はまだない**(1 の表の予算、予算の数え方、`OverBudget`): `SizeClassPool` と合わせるときに入れる。trim のきっかけ(DPMS off、VT、隠れた出力、suspend、メモリの圧)の配線もまだない(`trim_offscreen` の入口だけ)。app の 1 秒ごとの保守(`Runtime::maintain`)は `maintain_offscreen` を呼ぶ。
4. **画像**: FP16、sampled + render_target + copy_src(読み戻しの試験とキャプチャのため)。画像の大きさは刻んだ大きさで、`Texture::size()` もそれ。中身は原点から求めた大きさだけで、残りは層のパスの `Load::Clear` で透明。
5. **層とスナップショットの表**(3): `TextureTable::sweep_with` を足し、`VkRenderer` の掃除が offscreen の画像を `Renderer::return_offscreen` へ渡す。ハンドルは `OffscreenImage`(`VkTexture`、借りた種類、求めた大きさ)。層の鍵、revision、ずれを足した `LayerHandle` と `SnapshotHandle` は G6 と N4。
6. **待ちの入力のキー**(3 の案): `vk_smithay.offscreen_pending` は、待ちの描画が読むクライアントの `Buffer` の数(描画ごと、buffer ごとに 1)。描画そのものは数えない(バッファを持たない描画はクライアントのものでなく、プールの画像の台帳に出る)。`CLIENT_SCOPED` に入れた。終了の手順が待ちを記録させるか取り消す配線は G6(今は製品の道に待ちを積む使い手がない)。
7. **ロスト**(5): 試験 L2 `a_layer_and_its_pending_draw_across_a_device_loss_leave_one_device`(ヘッドレス。層のハンドルと記録されていない待ちの描画とその入力を持ったまま注入のロスト → `OldDeviceRetained` なし、`gpu.devices` 1、4 つのデバイスの寿命のキーと `vk_smithay.offscreen_pending` が 0、古いハンドルは解けない、新しいデバイスで層を描ける、保守が返った画像を空きにする)、L3 `offscreen_images_belong_to_the_renderer_generation`(自前のデバイス。記録されていない待ちを持ったまま retire してデバイスを壊せる。koke-render の `Texture` を外に持つと残る、の赤)。
8. **試験**(7 のうち入れたもの): L0 の koke-render `pool::tests`(返しの途中 → 空き → 2 秒で放す、持たれている間は返らない、いちばん新しい空き、`trim`、刻み)。L3 の koke-render `pool_images_are_counted_by_who_holds_them`(本物の確保で台帳のキーごとの数とバイト、刻みの再利用、2 秒、`trim`)、`a_returned_layer_waits_for_the_submission_that_samples_it`(7 の「走っている submit が sample している層の画像を返して、すぐ次の層に使う」: 返しの途中を経て、完了の後に使い回し、同期の検証 0 件)。1000 回の L3 と効果の churn の L2 はまだ(使い手が G6 から)。


## 追記: M4 の波 1 の統合(2026-10-10。プールの合わせ)

波 1 の統合で、上の追記「M4 の G5 の GPU の部分」の 2 と 3(koke-render の仮の `OffscreenPool<Texture>`、予算なし)を、追記「M4 の G5 の汎用の部分」の `SizeClassPool` に置き換えた。追記 M4 の決定は変えない。判断は J-663 から(judgment-log 20 章)。

1. **GPU の `PoolAllocator`**(1): koke-render の `pool::OffscreenImages`。`Desc` は形式と usage(`OffscreenDesc`。level の数は層とスナップショットには要らないので鍵に入れず、いつも 1。ミップの縮図を借りるときに足す)、`Item` は `Texture`、`Purpose` は `OffscreenKind`、`count_as` は `Holding` を `MemoryCategory::{Layer, Snapshot, PoolReturning, PoolIdle}` に写して `Image::count_as`。作るときの種類は PoolIdle で、プールがすぐ借りの種類に数え直す。
2. **本当の大きさ**(1 の予算の数え方): `bytes(&key)` は koke-gpu の新しい `GpuDevice::image_bytes(&ImageDesc)`(`vkGetDeviceImageMemoryRequirements` の `size`。画像を作らずに、作れば台帳が数えるバイトと同じ。L3 `image_bytes_are_the_bytes_the_census_counts`)。
3. **待ちの描画が持つ間は返らない**(3 と追記 G5 の GPU の部分の 2 の規則): `SizeClassPool` の `Lease` は落とすとすぐ返しの途中に入り、`used_by` の点だけを待つ。返した画像を待ちの描画やフレームがまだ持つ(`Texture` の `Rc`)間は返ってはいけないので、koke-render の `OffscreenPool<A>` が `Lease` を持ち続け、借り手には `Texture` の写しを渡す。`return_offscreen` はその場で PoolReturning に数え直し、`maintain_offscreen` は、`Lease` のほかに持ち手のない物の `Lease` にそのときの `Image::last_use` を `used_by` で付けて落としてから `SizeClassPool::maintain` を呼ぶ。返さずに落とされた画像も同じにプールへ戻る(仮のプールは放した)。帳簿は `SharedItem` のトレイトの上で、偽の物の L0 で試す。
4. **予算**(1): `Renderer::OFFSCREEN_BUDGET` = 1 GiB を既定にし、`Renderer::set_offscreen_budget(bytes)` で替える。`heapBudget` の 1/4 と `[effects] pool_budget_mib` の小さい方にする配線は、`[effects]` の設定と一緒に入れる(まだない)。越える借りは `RenderError::OverBudget { needed, budget, in_use }`。
5. **trim**(1 の表): `Renderer::trim_offscreen(TrimReason)`。きっかけの配線はまだない。trim のときにまだ待ちの描画が持っていた返した画像は、`SizeClassPool` の返しの途中に入る前なので印が付かず、後で空きに入って 2 秒で放される(DPMS off などの後に最大 2 秒残る)。
6. **時刻**: プールの時刻は `MonoTime`(app の `clock.now()`)。koke-render は koke-time に依存する(ADR-007 の追記 M4 の波 1 の統合)。

## 追記: M4 の G6(2026-10-11。窓の素の層、`capture.offscreens`、終了の前の待ち)

M4 の波 3 の G6(ADR-003 の追記 M4 の G6)で、台帳の数え方を 3 つ改めた。決定は変えない。

1. **`capture.offscreens`**(追記 M3 の C3 の 1): 窓のキャプチャは自前の FP16 のシーンを持たず、窓の素の層(`app::window_layers`)から encode する。`capture.offscreens` は今までどおりセッションのオフスクリーンの件数を数えるが、窓のものはバイト 0(その画素は窓の素の層の画像で、`gpu.image.layer` と、返したあとはプールのキーに出る)。カーソルの絵のオフスクリーンは今までどおり幅 × 高さ × 8。クライアント単位の扱いは変えない。
2. **`vk_smithay.offscreen_pending`**(追記 G5 の GPU の部分の 6): 終了の手順 3(`Runtime::clients_closed`)が、待ちの描画を記録させてから記録済みの入力を落とし、残りの待ちを取り消すので、クライアント単位の検査の前に 0 になる(L2 `a_pending_layer_draw_is_let_go_before_the_exit_census`)。ループの 1 回の終わりに、記録済みの入力はフレームの保持(`app.client_buffers_in_flight` の側)へ移る(L2 `the_offscreen_draws_inputs_are_held_after_every_iteration`)。置き換えた待ちの描画の入力は、その場で減る。
3. **窓の素の層の寿命**: 層の表はハンドルだけを持ち、保守の 1 周期(1 秒)使われない層、窓の消えた層を忘れる。作り直しと終了は全部忘れる。忘れた層の画像は、ほかのハンドルが消えた後の掃除でプールへ返る(返しの途中、空き、2 秒で放す。追記 M4 の波 1 の統合の 3)。

## 追記: M4 の E9、E13(2026-10-14。窓の縮図の写し。M4 の波 4 の作業者 MO)

M4 の波 4 の E9(expo)と E13(switcher)で、プールの画像の種類を 1 つ足した。決定は変えない。

1. **縮図の画像**(`OffscreenKind::Thumbnail`): 窓の素の層を半分の大きさで写したミップのある画像(ADR-027 決定 2 の 5 つ目の例外「概観の縮図のミップの写し」)。プールの鍵は `OffscreenDesc::FP16_MIPMAPPED`(FP16、sampled + render_target + copy_src + upload_dst、ミップは大きさの刻みの鎖を 4 level まで)で、層とスナップショットの画像とは別に使い回す。借りている間の台帳の種類は Layer(`gpu.image.layer`。縮図は合成の層の役を持つので種類を足さない)、返しの途中と空きは今までどおり。大きさは level の分も含めた本当の大きさ(`GpuDevice::image_bytes`)で予算に数える。
2. **寿命**: `app::thumbnails` の表はハンドルだけを持ち、概観のモードのシーンを解くたびに解かなかった縮図と窓の消えた縮図を忘れ、モードがどの出力にもないとき全部忘れる(開いている間だけ)。作り直しと終了も全部忘れる。忘れた縮図の画像は、ほかのハンドルが消えた後の掃除でプールへ返る(上の 3 と同じ)。L3 `the_expo_lays_out_the_groups_on_the_gpu` が、開いている間に 3 つ、閉じた後に 0 を見る。

## 追記: M5b の Q2(2026-10-16。色の記述の台帳と予算。M5b の波 2 の作業者 Q23)

color-management-v1 の記述の台帳とクライアントの予算(ADR-029 決定 15、CP-M5b-0 の D-16)で 3 つ足した。決定は変えない。

1. **`color.image_descriptions`**(`KC/app/census_keys.rs` の `COLOR_IMAGE_DESCRIPTIONS`。件数だけ): `app::color::descriptions` の台帳の記録。最初の参照(クライアントの ready の記述の object、surface の pending か current の状態、出力の記述)から最後の参照が落ちるまで。`Record` が `Tracked` を持つ。kokeWM が出力を記述する記録がいつも 1 つ以上あるので、クライアント単位でも出力単位でもない(終了の検査では比べない)。
2. **`color.image_description_objects`**(`COLOR_IMAGE_DESCRIPTION_OBJECTS`): クライアントの `wp_image_description_v1`(ready も failed も。作り手の `create`、scRGB、BT.2100、出力と preferred の記述)。object を作る要求の入口の予約から object が消えるまで。**`color.creators`**(`COLOR_CREATORS`): `create_parametric_creator` から `create`(作り手の destructor)かクライアントの去りまで(作り手の interface に destroy はない。クライアントが自分の側で捨てた作り手は、去るまで残る。2026-11-25 に「destroy」を直した: judgment-log 137 の J-10284)。どちらも予約(`Reservation`)が `Tracked` を持ち、クライアント単位(`CLIENT_SCOPED`。29 個になった。M5b の W7 の追記で 30 個)。
3. 試験: L2 の `app::color::tests::budgets` の `a_disconnected_client_leaves_no_color_objects_or_records`(作り手、記述、surface の記述、feedback のあるクライアントが去って 3 つとも基準線)、`creators_beyond_the_budget_end_the_client_with_no_memory`、`descriptions_beyond_the_budget_end_the_client_with_no_memory`、`failed_and_preferred_descriptions_count_against_the_budget`、作り手の `create` が場所を返す留めの `a_creators_create_gives_its_place_back` と `create_cycles_beyond_the_budget_keep_the_client`(`color.creators` が基準線に戻る。2026-11-25 に足した: judgment-log 137 の J-10281、J-10307)。L0 の `app::color::descriptions::tests` の proptest が、記録が全部落ちて `color.image_descriptions` が 0 を見る。`color.image_descriptions_rejected`(ADR-029 決定 15 の名)は台帳の種類でなく、台帳が断った数(`Descriptions::rejected`)で、IPC と stats にはまだ出さない。

## 追記: M5b の W7(2026-10-16。surface の色の plan。M5b の波 3 の作業者 W7)

色の変化の無効化(ADR-029 決定 39、40)で 1 つ足した。決定は変えない。

1. **`color.surface_plans`**(`KC/app/census_keys.rs` の `COLOR_SURFACE_PLANS`。件数だけ): `app::color::surfaces` の `SurfaceColorPlan` を持つ surface(色の object を持ったことのある surface が当てた最初の commit から、surface が消えるまで。plan は記述の記録の参照を持つ)。クライアント単位(`CLIENT_SCOPED`。30 個になった)。
2. 試験: L2 の `app::color::tests::revisions::every_kind_of_root_has_one_plan_per_surface_that_goes_with_it`(toplevel、popup、subsurface、カーソル、lock、layer、IME の popup のそれぞれで、色が何度変わっても 1 つ、クライアントの去りで `color.surface_plans` と `color.image_descriptions` が基準線)。

## 追記: M6 の U0(2026-10-23。ポリシーの画像の置き場。M6 の波 1b の作業者 U0)

ポリシーの画像の置き場(m6-plan 4.10、ADR-031 決定 26)で 2 つ足した。決定は変えない。

1. **`policy.images`**(`KC/app/census_keys.rs` の `POLICY_IMAGES`。件数と画素のバイト): `app::policy::images` が持つ画像(鍵の検算を通った `DeclareImage` から、置き場が追い出すまで)。GPU の世代とホストの再起動をまたいで保つので、クライアント単位でも出力単位でもない(終了の検査では比べない。置き場が落ちると 0)。
2. **`policy.images.pinned`**(`POLICY_IMAGES_PINNED`。件数とバイト): そのうち pin のある画像(最初の pin から、最後の pin が落ちた後の `trim` まで)。
3. 試験: L0 の `app::policy::images::tests`(追い出しで件数とバイトが減る、pin の数と落とした後の trim、置き場と pin が落ちて両方 0)。

## 追記: M6 の W3(2026-10-24。wlr-foreign-toplevel の handle。M6 の波 2b の作業者 W34)

タスクバーのプロトコル(m6-plan 4.4a の台帳、ADR-030 決定 5)で 1 つ足した。決定は変えない。

1. **`shell.toplevel_handles`**(`KC/app/census_keys.rs` の `SHELL_TOPLEVEL_HANDLES`。件数だけ): `zwlr_foreign_toplevel_handle_v1` の object(manager の `toplevel` の事象で作ってから、クライアントが destroy するか去るまで。`closed` の後の Inert の handle も数える)。持ち主は `app::shell::toplevels::taskbars`。クライアント単位(`CLIENT_SCOPED`。31 個になった)。注(2026-10-24、波 2b の統合。judgment-log 72.6 の J-4038、J-4039): 波 2b の 4 つのプロトコルの鍵は 6 つで、どれもクライアント単位: `shell.output_heads`、`shell.output_modes`、`shell.output_configurations`(W7 の protocol)、`shell.toplevel_handles`(W3)、`shell.workspace_handles`(W5 の protocol)、`shell.output_powers`(W8。統合で `CLIENT_SCOPED` に足した)。`CLIENT_SCOPED` は 36 個。L0 `selfcheck::tests::shell_protocol_objects_are_client_scoped` が 6 つを見る。
2. 試験: L2 の `app::shell::toplevels::taskbars::tests::lifetime_two_managers_of_a_client_and_the_ledger`(同じクライアントの 2 つの manager で 2、1 つの handle の destroy で 1、クライアントの去りで 0)。

## 追記: M8 の 3 つの波(2026-11-20。文字の影と live カーソル。CP-M8-2 の統合が書いた)

文字の影(W-T)と live カーソル(W-C)で 4 つ足した(m8-plan 3.1、3.2、judgment-log 124.1、124.2)。決定は変えない。どれもクライアント単位でも出力単位でもない(終了の検査では比べない)。概観の送り(W-O)は行を足さない(飛行と持ち上げの標本は開いたモードと一緒に消える)。

1. **`gpu.image.ui_text_shadow`**(`KC/app/ui/text_cache.rs` の `UI_TEXT_SHADOW_TEXTURES`。件数とバイト): デコレーションの文字の影のマスクの GPU のテクスチャ(行の帯ごとに 1 つ)。持ち主は renderer の世代(`ui_textures`)で、`gpu.image.ui_text` と同じ予算を分ける。注(2026-11-27、M8 の R の W2。judgment-log 145.2 の J-11154): 行は溜めが作り、upload で renderer の表の項目に渡す(`TextureTable::count_also`)。項目と一緒に最後の handle の後の sweep で消えるので、フレームの部品(`LatestPieces`、組み立て待ちのゴースト)がテクスチャを持つ間は数える(前は溜めの帯が持ち、溜めの追い出しで先に消えた)。`gpu.image.ui_text` と宣言の画像の `gpu.image.ui_image` も同じ。終わりの検べで比べないのは前のまま。
2. **`ui.text.shadow_raster_bytes`**(`UI_TEXT_SHADOW_RASTER_BYTES`。持つ間 1 件): 主のループの CPU のマスクのバイト(koke-text の `RasterUsage::shadows`。使用中と LRU)。`ui.text.raster_bytes` は文字のグリフのラスタだけになり、2 つは重ならない。
3. **`ui.text.shadow_work_bytes`**(`KC/app/ui/paint/decorations.rs` の `UI_TEXT_SHADOW_WORK_BYTES`。持つ間 1 件): 文字の worker の影の作業領域がマスクの間に持つバイト(1 MiB まで。worker が 10 秒求めなしなら放し、行が消える)。受け渡しのたびに読む。
4. **`cursor.policy_pictures`**(`KC/app/census_keys.rs` の `CURSOR_POLICY_PICTURES`。件数とバイト): ポリシーのカーソルの CPU の絵: 宣言の画像と静止の木の、出力が描く尺度ごとの絵と、live カーソルの直近の絵(見せている間は尺度ごとに 2 枚、見せない間は 1 枚)。宣言と一緒に消える。
5. 試験: L2 の `app::ui::text_cache::tests::shadows`、`app::ui::paint::decorations::tests::shadows`(行の数と使用中のバイトが放しで戻る、作業領域の行が使われない時間で消える)、`app::cursor::live_frame_tests`(宣言を消すと 0)。

## 追記: M8 の普段使い(2026-11-25。idle の抑え。judgment-log 138)

どの道で idle が止められているかを census で見る(138.1 の J-10318、138.2 の J-10326)。決定は変えない。

1. **`idle.inhibitors`**(`KC/app/census_keys.rs` の `IDLE_INHIBITORS`。件数だけ): クライアントの idle inhibitor(`zwp_idle_inhibitor_v1`)。`create_inhibitor` から、壊されるか surface の data が消えるまで。`Tracked` は surface の data map(`app::idle` の `CountedInhibitors`)に置くので、クライアントが去ればループの次の回を待たずに消える(終了の検べはその回なしに census を見る)。surface を先に壊して inhibitor を残したクライアントの inhibitor は、それぞれが壊されるまで 1 つずつ数える(壊されれば、去った surface の data からも 1 つ外す。J-10339)。クライアント単位(`CLIENT_SCOPED`。37 個になった)。
2. **`idle.dbus_holds`**(`IDLE_DBUS_HOLDS`。件数だけ): プログラムが D-Bus で持つ抑え(ScreenSaver と PowerManagement の `Inhibit` の cookie)の、koke-dbus が最後に主のループに知らせた数。クライアント単位でも出力単位でもない(Wayland のクライアントでないプログラムのもので、D-Bus の面はクライアントの後に終わる)。
3. 試験: L2 の `app::idle::tests::each_idle_inhibitor_is_counted_until_destroyed_or_its_client_goes`(2 つ、1 つ壊して 1、クライアントが去ってすぐ 0)、`an_inhibitor_whose_surface_went_first_is_counted_until_destroyed`(surface を壊して 2、1 つ壊して 1、もう 1 つで 0)、`programs_over_dbus_hold_the_notification_back`(2、1、0)、`app::portal::tests` の私的なバスの PowerManagement の試験(主のループを通して 1、2、1、0)、L0 の `selfcheck::tests::idle_inhibitors_are_client_scoped_and_dbus_holds_are_not`。

## 追記: M8 の普段使い(2026-11-28。主のスレッドの CPU の P3。judgment-log 146.3)

ワークスペースの変化を伝える manager の数を census で見る(146.3 の J-11840)。決定は変えない。

1. **`shell.workspace_managers`**(`KC/app/census_keys.rs` の `SHELL_WORKSPACE_MANAGERS`。件数だけ): bind した ext-workspace-v1 の manager だけ。bind から、クライアントが壊す(`stop` の `finished` を含む)か去るまで。`Tracked` は manager の user data(`protocols::workspace::ManagerData`)に、`shell.workspace_handles` の `Tracked` と並べて置く。鍵は app が protocol に渡す(`WorkspaceManagers::new(census, key, managers_key)`)。`shell.workspace_handles` は前のまま manager も数える(意味を変えない)。クライアント単位(`CLIENT_SCOPED`。38 個になった)。e2e の `SHELL_KINDS` には足さない(e2e は回していない。handles の鍵が manager を覆う)。
2. 試験: L2 の `protocols::workspace::tests::the_managers_are_counted_apart`(harness の bind で 1、2 つ目の bind で 2、`stop` を dispatch した回の後に 1、クライアントが去って 0)、L0 の `selfcheck::tests::shell_protocol_objects_are_client_scoped`(鍵を足した)。

## 追記: M8 の W8(2026-12-03–04。クライアントの dmabuf の終わりの検査と、pool の取り込んだ戻り。judgment-log 145.9)

W8 の組 A の G1c-sync-12(J-11458)と組 L の W7C-R3-2(J-12048)。決定は変えない。

1. **クライアントの dmabuf の鍵はクライアント単位**: 終了の検査の `CLIENT_SCOPED`(42 個になった)に `app.dmabuf_buffers` と release の状態の 3 つ(`app.dmabuf_never_attached`、`app.dmabuf_attached_unreleased`、`app.dmabuf_released_idle`)を足した。`app.dmabuf_destroyed_alive`(destroy の後も kokeWM が持つもの)はどちらの範囲にも入れない。`Runtime::clients_closed` は検査の前に `forget_gone_dmabufs` を呼ぶ(import を断られた dmabuf は wl_buffer を持たず、掃除まで数えに残る)。`app.fence_waits` の文は「dmabuf の implicit fence の待ちか、commit の acquire point の待ち(その commit のもの)」、`app.dmabuf_released_idle` の文は「最新の attach の後に wl_buffer.release を見た(別の surface がまだ見せうる)」に直した(G1c-sync-11)。試験: L0 の `app::selfcheck::tests::the_clients_dmabufs_are_client_scoped`(4 つのどれか 1 つを残す snapshot は、その鍵を名指して落ちる)。`clients_closed` の呼びは GPU の終わりの道で、回していない。 注(2026-12-11、151 章の CP2 の段 D。W8-R1#7): `clients_closed` は `State::let_go_of_client_dmabufs_at_exit` を呼ぶ。失った装置に当たって積み直した import(ADR-021 の追記「M5b の E2」の 1)を `failed` で答えて放してから `forget_gone_dmabufs` を呼ぶので、作り直さずに終えるロスト(`LostUnproven`、作り直しの失敗、見張りの諦め、`--debug-exit-on-real-loss`)の後も `app.pending_dmabuf_imports`、`app.dmabuf_buffers`、`app.dmabuf_never_attached` が 0 になる(前は 1 つずつ残り、検査が落ちた)。試験: L2 `app::deferred::tests::imports_held_over_a_lost_device_leave_the_exit_census`(終了の掃除と同じ `State` の口を呼ぶ。`clients_closed` そのものは GPU の道で回していない)。
2. **pool は保守で取り込んだ戻りを数える**: koke-render の `OffscreenPool::maintain` は、size class の pool の保守の前後の returning の差を数えに足し、`take_returned`(`Renderer::take_offscreen_returned`)が前に取った時からの数を返す。台帳の種類(`gpu.image.pool_returning`、`pool_idle`)と stats は変えない。断られた概観の待ち(`app::thumbnails::PoolWait`)は、この数で自分の画像より多くが戻ったかを見る(前は returning の数の減りで数え、1 つの戻りの終わりと新しい戻りが打ち消し合った)。試験: L0 の koke-render の `pool::tests::a_return_taken_in_is_counted_though_a_new_one_comes_with_it`。 注(2026-12-11、151 章の CP3 の段 H。W8-R3#5): 「自分の画像」は、失敗した番が借りて手放した画像の全部(縮図の画像と、番の間に借りた層の画像。`VkRenderer::offscreen_leases` の番の間の増え)。前は番ごとに 1 つと数え、飾った層とクライアントの層を借りる丸い角のカードの番が断られると、2 つの戻りで概観を起こした。試験: L0 の `app::thumbnails::tests::a_failed_turn_counts_every_image_it_lets_go`。配線の GPU の試験(`app::overview_draw::gpu_tests::cards`)は build だけ。

## 参照

- [設計書 §1 の 10、§6.7 メモリリーク対策、§7 テスト戦略(L2 のリーク回帰テンプレート)](../design/architecture-proposal.md)
- [docs/research/08-memory-lifecycle-testing.md](../research/08-memory-lifecycle-testing.md)(Options A–D)
- [M0 実装計画](../design/m0-plan.md)(koke-resource::census、kokewm-core の app、テスト 5 と 8)
- [M1a 実装計画](../design/m1a-plan.md)(koke-resource::retire、koke-gpu の所有のモデル、キャッシュ、クライアントのバッファを GPU 完了まで保持する、`--census-check`、テストの koke-resource::retire)
- ADR-014(GPU 資源の所有と unsafe の境界)、ADR-015(外部 dmabuf との同期)
- 追記 M3-0 の Z2 の作り直しの波 A-2: ADR-014(同じ波の追記)、ADR-021、`target/m3-0/z2-rebuild/plan.md`(4.2)。コード(kokewm-core): `src/vk_smithay/texture_table.rs`、`src/vk_smithay/renderer.rs`(`sweep_caches`)
- [M2 実装計画](../design/m2-plan.md)(1.1 の census、4.4、段階 5 の O7、15.3–15.7 の各項目の census、15.10 の s6-media)。コード(kokewm-core の `src/`): `app/census_keys.rs`、`app/selfcheck.rs`、`app/census_curve.rs`、`cursor/cache.rs`、`testkit/resume_cycles.rs`。ADR-019(出力の構成と hotplug)、ADR-020(kokectl)
