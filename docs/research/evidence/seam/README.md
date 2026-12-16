# 継ぎ目全体の型検査(M1a 段階 0、2026-09-29)

M1a 計画(`docs/design/m1a-plan.md`)の段階 0「継ぎ目の型検査」の出典。並行作業の継ぎ目になるトレイトと型を確定する前に、それを使う汎用の本体 3 つを、実物の Smithay 928d4a9b に対して型検査した。rustc 1.98.1(edition 2024)。

スクラッチ crate は `target/scratch-seam`(このディレクトリはその写し)。

## 何を検査したか

確定する定義は写さずに、kokewm-core の実物のファイルを `#[path]` で読み込んだ。したがって、検査したのは段階 0 の骨格の本文そのものである。

| 読み込んだ実物(`crates/kokewm-core/src/`) | 中身 |
|---|---|
| `output/presenter.rs` | `OutputPresenter`、`PresentRenderer`、`PresentOutcome`、`PresentError` |
| `output/view.rs` | `OutputViewSource`、`OutputSceneOps` |
| `backend/`(`nested/` 全体) | `HostSurface`、`HostEvent`、`HostError`、`CommitPlan`、`BufferlessCommit` など |
| `vk_smithay/` | 実物の出力単位の view `OutputRenderer<'a>` と、その Smithay のトレイト実装(本体は骨格の `unimplemented!`) |
| `testkit/{recording,fake_scene,fake_host,memfd}.rs`、`elements/effect.rs` | 記録用の view、`FakeOutputScene`、`FakeHostSurface`、`MemfdAllocator` |

スクラッチが書いたのは、後の段階で書く本体だけである。

| スクラッチのファイル | 内容 |
|---|---|
| `src/output/render_state.rs` | 本体 1: 汎用の `OutputRenderState::present`。`src.view(&mut self.scene)` の `V::View<'_>` で `elements::scene::surface_elements` を呼び、要素列を `presenter.present` に渡す。Submitted なら要素の `buffer()` を集める |
| `src/output/drm.rs` | 本体 2: DRM の提示部。`DrmCompositor::render_frame` を呼び、エラーを `PresentError::Render(Box::new(e))` にする。is_empty → Skipped、needs_sync → `NonExportableRenderFence`、`R::completion_point` → `queue_frame` |
| `src/output/nested/{chain,presenter}.rs` | 本体 3: ネストの提示部。`chain.acquire` → `r.bind(&mut dmabuf)` → `OutputDamageTracker::render_output` → `host.commit_buffer` → `chain.submitted` |
| `src/elements/scene.rs` | `surface_elements`(`OutputFrame::snap` → `Window::render_elements`) |
| `src/testkit/recording_view.rs` | 段階 1 で adapter が `recording.rs` に足すもの: `Bind<Dmabuf>`、Import 系、`RecordingFence`、`PresentRenderer`、`OutputViewSource<FakeOutputScene>` |
| `src/instantiate.rs` | 3 つの本体を、両方の view(`VkRenderer` → `OutputRenderer<'a>`、`RecordingRenderer` → `RecordingOutputRenderer<'a>`)と、ネスト(テストの `FakeHostSurface` + `MemfdAllocator`、製品の `WaylandHostWindow` + `DmabufAllocator<GbmAllocator<File>>`)と DRM の提示部の組で具体化する。関数ポインタにして `cargo build` でも単相化する |

## 結果

- `cargo check --offline` と `cargo build --offline` が警告なしで通る(`check.log`)。
- 負の対照(`negative-controls.sh`、`negative-controls.log`): 実物の `view.rs` / `presenter.rs` の境界を 1 つずつ外すと、すべて型検査で落ちる。外した後はファイルをバイト単位で元に戻した。

  | 外した境界 | エラー |
  |---|---|
  | `Tex` の `'static` | E0310 |
  | `View<'a>` の `ImportAll` | E0277(`ImportAll` / `ImportMemWl`) |
  | `Err` の `Send + Sync` | E0277 |
  | `RendererSuper<TextureId = Self::Tex, Error = Self::Err>` の固定 | E0277(`TextureId: Clone`、`Error: Send`) |
  | `PresentRenderer` の `Bind<Dmabuf>` | E0277 / E0599(`bind`) |

  したがって、計画第 4 版の境界はどれも必要で、足りないものもない。

## 計画の文面からの変更

継ぎ目の形は、計画の「output」の節のままで通った。本体を書いて分かったことが 1 つある。

- `NestedPresenter` の `OutputPresenter` の impl には `A::Error: Send + Sync + 'static` が要る。`chain.acquire` のアロケータのエラーを `PresentError::Allocate(io::Error)` に入れるために `io::Error::other` を使うため(Smithay の `Allocator::Error` は `std::error::Error` しか要求しない)。`MemfdAllocator`(`io::Error`)と `DmabufAllocator<GbmAllocator<File>>`(`AnyError`)はどちらも満たす。構造体の境界(`A: Allocator<Buffer = Dmabuf>`)は変えていない。

## 再現

```sh
cd target/scratch-seam && cargo check --offline && cargo build --offline
target/scratch-seam/negative-controls.sh
```

`src/` の `#[path]` は `target/scratch-seam/src` からの相対パスなので、この写しの場所からはそのままではビルドできない。段階 1 で adapter が `vk_smithay/contract_tests.rs` の `generic_seam_typechecks` にこの本体を写す。

注(2026-12-15、公開のための片付け): ログ 1 つとスクリプト 1 つの、作者のホームのディレクトリのパス(3 か所)は `~` で始まる形にした。ほかの行は変えていない。
