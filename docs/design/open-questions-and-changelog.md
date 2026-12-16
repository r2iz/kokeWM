# 設計ドラフトの補足

## 2026-09-28 のユーザー回答

| 質問 | 回答 |
|---|---|
| Q1 ライセンス | GPL-3.0-or-later。ただし niri などの GPL コードは流用しない(アイデアのみ) |
| Q2 モニタ構成 | 27M2V(4K、DP-2、HDR10 / VRR 48–160Hz)をスケール 1.5 で使用中。ただしスケールはハードコードせず可変にする |
| Q3 HDR の運用 | 出力ごとの手動切り替え |
| Q4 見た目の既定値 | 回答なし → 推奨を仮採用 |
| Q5 IME | fcitx5 のみ(ibus は不要)。起動・監督方式は推奨どおり |
| Q6 ポータル | GNOME の非公開 API(Mutter 互換 D-Bus)を実装して xdp-gnome を流用 |
| Q7 開発ツール | すべて導入済み |
| Q8 GPU メモリ予算 | 回答なし → 推奨を仮採用 |
| マイルストーン | §8 の順序でよい |

## v0.4 → v0.5 の注(2026-10-08)

- 設計書の本文は v0.4 のまま、M1a、M1b、M2 の実装と M3-0〜M6 の計画で変わったこと(fastset と max bpc、needs_sync、Smithay の写しと patch、X11 ネストの廃止、crate とモジュール、トレイト、自前の VK、複数出力、スナップの逸脱、見積り、ADR、2026-10-08 のユーザーの決定)を、`architecture-proposal.md` の末尾の「v0.5 の注」に節ごとにまとめた。ユーザーが確かめた(2026-10-09。m1a-plan の段階 5 の 8 の 12)。

## v0.2 → v0.3 の変更履歴(2026-09-28)

ユーザーの決定と、Codex(smart-friend-cdx)による実装前レビューの指摘を反映した。Codex の判定は「M0 着手は条件付きで可」。着手前に直すべきとされた 8 項目をすべて反映し、重大指摘の根拠は Smithay master `928d4a9b` のソースで再確認した。

- §0 を新設し、ユーザーの決定(ライセンス GPL-3.0-or-later、GPL コードはアイデアのみ、Mutter 互換 D-Bus のポータル、HDR は手動切り替え、スケールは可変、fcitx5 のみ、マイルストーン、ツール導入済み)をまとめた
- §6.8 にスケールをハードコードしない設計を追加した(優先順位、実行中の変更経路の一本化、変更時の処理、churn テスト)
- C1: `render_frame` の後にキャプチャの encode を足す流れを廃止した。Smithay は `render_frame` の中で `finish()` まで呼ぶ(damage/mod.rs:874, 957)。`render_frame` の前に `OutputFramePlan` を持たせた `OutputRenderer` を渡し、`finish()` がシーン・スキャンアウト・キャプチャをまとめて 1 submit にする。ダメージが空だと Frame が作られない(damage/mod.rs:365-367)ので、capture-only の submit を追加した
- C2: `register_scanout_target` を廃止した。swapchain は非公開(drm/compositor/mod.rs:1074)で事前登録はできない。`OutputRenderer` のスコープ中の `Bind<Dmabuf>` を、その出力のスキャンアウト先と解釈する
- C3: HDR 切り替えを状態機械にした(描画停止 → pending フリップの完了 → 黒フレーム → 色状態の適用 → set_format → 全面無効化 → 全面描画)。失敗時はまとめてロールバックし、HDR メタデータの blob は台帳で管理する。暗転の要否は M1a 冒頭の実機スパイクで測る
- C4: ダメージの履歴をシーン / スキャンアウト / キャプチャの 3 つに分け、シーンを全面無効にする条件を列挙した
- M1: `needs_sync() == true` を、ログではなくフレーム提示の失敗にした。dmabuf の implicit sync の blocker を M1a に前倒しした。GPU 上の寿命と Rust の寿命を分けることを明記した
- M2: ネストしたフレームを独立 submit せず、外側の display list のパスとして合流させることにした。Backdrop を論理ハンドルにした
- M3: 色の数式、NaN / 負値 / ヘッドルーム、色域クリッピングの位置、アルファの unpremultiply / premultiply の契約を、koke-color の CPU リファレンスとして仕様化した
- M4: HDR カーソルの既定を合成に変えた。PQ 事前 encode + カーソルプレーンは、半透明の縁が数学的に正しくなく、Smithay のカーソルコピーは crop / scale / transform で無効になる(drm/compositor/mod.rs:4217-4223)ので、検証済みの場合だけの実験的最適化に下げた
- M5: エフェクト拡張トレイトを、Frame 側(`EffectFrame<'frame, 'buffer>`)と renderer 側(`EffectRenderer`)の 2 案とし、M0 のコンパイル契約テストで決めることにした
- M6: `PresentTarget` を、ドメインの操作 `OutputPresenter::present(PresentRequest)` に置き換えた。`FrameSink::submit` がエラーを返すようにした
- M7: `kokewm-core` lib + 薄い bin にした。bin の中のトレイトは別 crate の testkit から実装できないため、testkit を `kokewm-core` の cfg モジュールにした。koke-anim、プール、wobbly、ブラーの資源管理を M0 から外した
- 軽微: Fence は `Send + Sync` なので `Arc` を使う。`export()` は呼ぶたびに新しい fd を返す。M1a のアダプタは Renderer / Frame / Bind<Dmabuf> / 実際に通る import だけから始める。修飾子は LINEAR → 4_TILED → CCS_CC の順。4K FP16 の帯域を測る。バックプレッシャとデバイスロストを定義した。DPMS off などで trim する
- M1a の冒頭に、2–3 週の実機スパイク(dmabuf import → FP16 → encode → sync_fd → IN_FENCE フリップ)をゲートとして置いた

### v0.3 の整合性チェック(3 観点の読み取り専用チェック)で直したもの

- **エフェクト拡張トレイトを renderer 側のアクセサ `EffectRenderer` に確定した。** Frame 側の汎用 HRTB 境界は、Smithay の Frame GAT を写したモックでは rustc 1.98.1 で通らなかった(rust-lang/rust#100013)。アクセサ形式は `Self: 'f` を付ければ、VkRenderer と `OutputRenderer<'r>` の両方と汎用の要素実装を含めて通った。実験のファイルは `docs/research/evidence/gatcheck/`
- `OutputRenderer` は `RendererSuper` と Import 系(`ImportMem` / `ImportMemWl` / `ImportDma` / `ImportDmaWl`)も委譲実装し、`context_id()` を VkRenderer と揃える。要素列は `&mut OutputRenderer` を使って作る
- Fence: SYNC_FD は submit 直後に 1 回だけエクスポートし、`export()` では dup を返す。`is_signaled` / `wait` は fd の poll で実装する
- Backdrop は `Clone + 'static` の論理ハンドルにし、エフェクトキャッシュには `RefCell<Option<Backdrop>>` で持つ(§1、§6.2 の記述も統一した)
- HDR 出力で合成するカーソルは、シーンバッファではなく encode パスの後段で描く(キャプチャに二重に写らないようにするため)
- マイルストーンの食い違いを直した: 最小の kokectl と実行中のスケール変更を M2 に入れた。dmabuf の blocker の重複を M2 から外した。HDR 切り替えの暗転の測定を M1a のスパイクに統一した。VRR の完了条件を、HDR 出力ではカーソルを合成する前提に合わせた
- 軽微な修正: Cargo の features の置き場所(kokewm-core)、wobbly.c の許諾(HPND 系)、プールの型名(`SizeClassPool`)、台帳に KMS の blob 数を追加、koke-geom と koke-color のテスト項目、HDR の受け入れ基準(手動切り替えと設定の保存)、ADR-009 の表現、重複していたリスク行の統合、§3.5 の番号

以下は v0.2 作成時点の質問(推奨付き)と変更履歴。

## 未決事項(ユーザーに決めてほしいこと)

### Q1. kokeWM のライセンスを何にするか

- GPL-3.0-or-later(ファイルごとに SPDX を付ける。jay / cosmic-comp 由来のコードを入れると、実質 -only になる)
- GPL-3.0-only(jay / cosmic-comp のコードも自由に流用できる)
- MIT / Apache-2.0(Smithay と同じ。GPL の先行実装からは発想しか借りられない)

**推奨**: GPL-3.0-or-later にする。流用は niri(-or-later)と wlroots / gamescope(MIT / BSD)を優先し、jay / cosmic-comp(-only)のコードは本当に必要なときだけ取り込み、出典をファイル単位で記録する

**理由**: M0 で決めないとコードを書き始められず、後から変えるのは極めて難しい。niri のブラーや Mutter 互換 D-Bus を流用できるかどうかが、これで決まる

### Q2. モニタ構成を教えてほしい(機種、解像度、希望するスケール、リフレッシュレートと VRR の範囲、HDR 対応の有無、DP と HDMI のどちらでつなぐか)。また、2 画面にまたがるウィンドウをどう扱いたいか

- 跨ぎは『表示面積が最大の出力でシャープ』+ ヒステリシス
- 跨ぎは『常に DPI が最大の出力でシャープ』(GPU メモリを多く使う)

**推奨**: VRR / HDR のモニタは DP で直結する(A770 の HDMI とドック経由では VRR が使えない)。跨ぎは表示面積最大 + ヒステリシスにする

**理由**: M1b の HDR / VRR スパイクの対象と、論理サイズが整数にならないスケールへの対応がいつ必要になるかが、これで決まる

### Q3. HDR をどう運用したいか

- その出力では常に HDR(デスクトップも HDR)
- 出力ごとに手動で切り替え、設定を保存する
- 全画面のゲームや動画を検出して自動で切り替える

**推奨**: v1 は出力ごとの手動切り替えにし、設定を保存する。自動切り替えは後回し。SDR の明るさの既定値は 203 nits から調整する

**理由**: max bpc を先に設定しておけば、切り替えは fastset で済む見込みである。それでも一部のモニタは一瞬暗転するため、自動で頻繁に切り替える UX は実機で確かめてから決めたい

### Q4. 見た目の既定値(ブラー、ブレンド、Wiggle)をどうするか

- ブラーは xray が既定で、live はウィンドウルールで opt-in
- 全ウィンドウで live ブラー(Wayfire 相当)
- ブレンドは gamma 2.2(既定)か linear か
- Wiggle はドラッグ中だけか、開く・最大化のときにも使うか

**推奨**: xray を既定にし、live は opt-in にする。ブレンドは gamma 2.2。Wiggle は v1 ではドラッグ中だけにし、wobbly 中はブラーを止める

**理由**: エフェクトの調整値はブレンド空間とブラーの方式に依存し、GPU の負荷とメモリ予算もこれで決まる

### Q5. IME をどう運用するか

- kokeWM が fcitx5 を特権ソケット付きで起動・監督する(再起動は kokectl 経由)
- systemd や autostart で起動し、IM / VK のグローバルを sandbox 外の全クライアントに見せる
- ibus も対応が必要か
- fcitx5 のアプリ別の入力状態(DetectApplication)を使っているか

**推奨**: kokeWM が起動・監督する方式にする。fcitx5 だけに対応する。アプリ別の状態を使っているなら、IM 向けの wlr-foreign-toplevel を P1 にする

**理由**: キー入力を見られる権限をどのクライアントに与えるかというセキュリティの問題であり、M2 の起動処理とテスト内容がこれで決まる

### Q6. ポータルの段階1で GNOME のプライベート API(Mutter 互換 D-Bus)に依存してよいか。画面共有は主に Flatpak のアプリから行うか

- はい。xdp-gnome を流用し、v1 はそれで完了とする
- いいえ。最初から自前ポータルを作る(規模が大きく増える)

**推奨**: はい。自前ポータルは M7+ に回し、GlobalShortcuts が必要になった時点で最小のものから作る

**理由**: 日常運用に必要な画面共有とウィンドウ共有を最短で得られる。GNOME の API に依存するのは振り分けの設定だけなので、後から外せる

### Q7. 開発ツールを導入してほしい

- vulkan-validation-layers
- glslang または shaderc
- cargo-nextest
- heaptrack
- tracy
- vulkan-swrast(lavapipe。任意)

**推奨**: M1a の前に上の 5 つを入れる。lavapipe は GPU を使わない CI を作るときだけでよい

**理由**: リーク検出(オブジェクトトラッカ)、同期の検証、シェーダのビルド、テストごとのプロセス分離に必要。CLAUDE.md で、ツールの導入は人間に頼むことになっている

### Q8. GPU メモリの予算と、キャプチャのバッファ数をどうするか

- エフェクト用プールは min(384 MiB, memory_budget の 10%)で、2 秒アイドルで追い出す
- 256 MiB 固定
- 512 MiB 以上

**推奨**: min(384 MiB, memory_budget の 10%)にし、2 秒のアイドルで追い出す。キャプチャはストリームあたり 4 バッファにする

**理由**: Wayfire のブラーでプールが解放されなかった問題を繰り返さないための上限であり、ソークテストの閾値にもなる。バッファ数は VRAM と missed frame のトレードオフである

## v0.1 → v0.2 の変更履歴

- 要約: ブレンド空間、HDR カーソル、コネクタ色状態、キャッシュ所有の二層化、時間の二層化、キャプチャの相乗り、VK の条件付き採用、規模の再見積りを反映した。主要決定と戻しやすさの表を追加した
- §2.1 Colorspace / HDR_OUTPUT_METADATA の変更に ALLOW_MODESET が必須という記述を訂正した。i915 は fastset が可能なら driver の atomic_check 内で mode_changed を解除し、DRM core の allow_modeset 検査はその後に行われるため、不要である。ALLOW_MODESET が必須なのは max bpc の変更(connectors_changed)だけである。L/drm_atomic.c:1502-1513、drm_atomic_helper.c:734-736、SP/intel_display.c:5880-5887 で確認した
- §2.1 VRR の説明を訂正した。VRR が使えるのは eDP と直結の DP SST だけで、HDMI コネクタは常に不可、MST / branch device / ドックも不可である。v0.1 の「PCON のため」という説明は不正確だった
- §2.1 i915 のカーソルプレーンが LINEAR の ARGB8888(64/128/256)のみであることを追記した(drm_info で確認)。async flip では、カーソルプレーン更新と同じコミットに入れられないことと、MC_CCS も不可であることを追記した
- §2.1 ANV の修飾子対応は能力クエリだけで確認した事実であると明記した。RC_CCS_CC が 2 プレーンであることと、CCS が device-local 前提であることを追記し、実際の検証は M1a / M1b に回した
- §2.2 と §8: v0.1 は『レンダラ 4–6 か月』と『M1a 3–4 週』が自己矛盾していた。各マイルストーンにレンダラ作業の週数を明記し(合計 16–24 週)、全体を 41–56 週に見積り直した。日常運用ゲートまで 19–26 週、乗り換え検討まで 32–43 週とし、Wayfire を併用する前提を明記した
- §2.4 受け入れ基準を、合成器の実装だけで検証できるものに絞った。HDR は mpv gpu-next / gamescope ネスト / Proton の Wayland ドライバを主な対象とし、Chromium は best effort にした。再変換は surrounding text 対応のクライアントに限定した。Steam と Zoom は best effort にした。キャプチャ中の出力側 missed vblank 0、HDR 出力のカーソル、wobbly の静止を基準に追加した
- §2.5 自前ポータルと RemoteDesktop / InputCapture を v1 の非目標に移した(旧 M8 → M7+)
- §2.6 cosmic-comp と jay は GPL-3.0-only で、取り込むと実質 -only になることを明記した。ファイルごとに SPDX と出典を記録することにした
- §3.1 niri は git rev、cosmic-comp は [patch.crates-io]、pinnacle は数か月遅れであることを正確に書き直した
- §3.1 Cargo 設定: workspace.dependencies の smithay から features を外し、各 crate で個別に指定するようにした(全メンバーが継承するのを防ぐ)。L0 / L1 が smithay に依存していないことを CI で検査する。backend_x11 が実行時に EGL の初期化を先に試すことを追記した
- §3.1 VK の記述を訂正した。client_keyboards が公開されているので、自前の VK は書ける。避ける本当の理由は active_keymap のキャッシュがずれることである。Smithay の VK が全クライアントへキーマップを送ること、VK のキーが押下台帳を迂回して押しっぱなしになりうることを既知のコストとして記録した。M2 の判定テストと、ソフトフォークの候補(VK を KeyRouter に通す)を追加した
- §3.2 Fence の記述を訂正した。DrmCompositor 自身は待たず、needs_sync() が true のときに呼び出し側が待つ。is_exportable() と export() の両方を満たし、needs_sync を異常として計上することにした
- §3.2 逆方向の implicit sync(b')を追加した。共有 dmabuf に描き直す前に EXPORT_SYNC_FILE(WRITE)で読み手の fence を集め、wait semaphore として import する。dma-buf.h の意味論と wlroots / jay の方式で確認した
- §3.2 クライアント dmabuf の implicit sync は、Smithay が自動でやるのではなく、compositor が generate_blocker を pre-commit hook に付ける必要があると訂正した。syncobj の acquire blocker とあわせて M2 の項目にした
- §3.2 スキャンアウト dmabuf と出力の対応を register_scanout_target で明示するようにした。ネストした FrameContext を別セグメントにすること、finish されない Frame の意味論(Backdrop を無効化し次フレームを全面ダメージ)を追加した
- §3.2 RAII ハンドルと retire 内の生ペイロードを型で分け、Rc<DeviceShared> をアダプタの内部に隠し、retire の再入テストを追加した。MemoryCategory に EffectCache を追加した
- §3.3 主な開発ループを M1a の途中から TTY にした。X11 ネストの制約(fence を取らない、修飾子を照合しない、8bit、EGL を先に試す)を明記し、補助に格下げした
- §3.4 / §6.6 ブレンド空間を、出力の primaries から BT.709 固定(符号付き gamma 2.2、1.0 = reference white、拡張範囲)に変えた。出力 primaries への変換は encode パスに移した。KWin は 1.0 = ピークなので前例にはならず、kokeWM 独自の推論であると明記し、M1b で比較する
- §3.4 reset_state の記述を訂正した(ACTIVE / MODE_ID も書く)。activate との関係と、復帰のたびに再適用することを追記した
- §3.4 / §5.3 EffectFrame(Frame 側のトレイト)は GAT と HRTB の問題で書けないので、renderer 側のアクセサ EffectRenderer に変えた(niri の AsGlesFrame と同じ型)。capture_backdrop / draw_backdrop の 2 段階にした。M0 の最初のテストでコンパイルできることを確認する
- §3.4 / §6.2 ブラーの中間形式を B10G11R11 から RGBA16F に変えた。バンディングと負値が失われる問題のためで、B10G11R11 は SDR 専用の省メモリ設定としてだけ残した
- §5.1 crate 構成を見直した。M0 では koke-time / koke-geom / koke-anim / koke-resource だけを crate にし、残りは bin 内のモジュールから始める。koke-geom は smithay に依存しない自前の幾何型にした。koke-timing から VRR 判定とキャプチャスケジューラを外し、VRR 判定は app 層、キャプチャは capture モジュールに移した。decor を scene から分けた。色の定義は koke-color だけに置いた。出力プロファイルは app 層に移した
- §5.2 依存図を、許可する辺の表に置き換え、CI で照合して図を自動生成するようにした
- §5.3 時刻を MonoTime と Duration に分け、ArmTimer { at } にした。disallowed_methods で壁時計を禁止した。プールの追い出しは時刻だけで行い、end_frame を maintain(now, completed) にした。lease は内部可変にした
- §5.3 OutputFrame::snap が Physical を返すようにした。Animated の型の境界を VectorSpace にした
- §5.3 DisplayBackend を OutputConfigurator(設定の検証と適用)に改名し、フレームの提示用に PresentTarget トレイトを追加した(DRM / X11 / headless の 3 実装で、同じフレーム経路をテストする)
- §5.3 / §6.5 キャプチャの境界を明確にした。バッファはシンクが所有し(SinkBuffer)、完了は OwnedFd で渡す。CompletionSource で GPU 完了をテストから注入できるようにした
- §5.3 / §6.1 koke-ime の出力を RelayAction だけにし、InputMethodPort はシェル内部の実装にした
- §5.4 / §6.7 『レジストリが唯一の所有者』を『kokeWM のドメインレコードの唯一の所有者』と言い直した。WindowRegistry<P> で Smithay の Window をペイロードにし、ClientResources と purge_client で削除の入口を 1 つにした
- §5.5 / §6.5 キャプチャのスケジューリングの矛盾を解消した。出力ソースは出力の再描画に相乗りし、同じ submit の中でシーンバッファから encode する。キャプチャ中はその出力の直接スキャンアウトを止める。ウィンドウソースは独立したダメージ駆動にした
- §6.1 Chromium を ≥137(stable は 2025-05)と正確に書いた。明示フラグが優先されることを追記した。fcitx5 の再起動経路(kokectl ime restart)を追加した。fcitx5 5.1.22 でのフィルタ方式のグラブを(未検証)とし、トレーステストで確かめることにした
- §6.2 / §6.3 時間を二層にした(単調な step と純粋な sample、1/240 秒の大域グリッド)。出力をサンプルする順序に依存しないことを proptest で確かめる
- §6.2 エフェクトキャッシュとプールの二層所有を明記した(Backdrop が Lease を保持し、寿命は Smithay、再利用と予算はプール)
- §6.2 ghost(閉じかけのウィンドウ)を fx が単独で所有し、全出力で提示が終わってから解放することにした
- §6.2 framebuffer-effect の要素と重なる要素を underlay にしない、というプレーン方針の不変条件を追加した
- §6.3 wobbly の静止判定(0.25 px、1 px/s)を追加した。静止したら正確な恒等変換に戻し、直接スキャンアウトを復活させる
- §6.4 ポータル起動前に Mutter 互換の D-Bus 名を取得すること、restore token のために DisplayConfig で安定したモニタ ID を返すこと、xdp-gnome 50 以降の互換を(未検証)とすることを追記した
- §6.5 キャプチャで提示する修飾子の順番を、4_TILED / LINEAR を CCS より先にした。DG2 の修飾子の受け入れを(未検証)とした
- §6.6 HDR 出力のカーソルの設計を追加した。PQ に事前 encode した ARGB8888 の MemoryRenderBuffer をカーソルプレーンに載せ、フォールバックは合成 + VRR 中の間引きとした
- §6.6 コネクタの色状態を『望ましい状態』とし、起動 / 再構成 / 復帰 / ホットプラグ / 終了のたびに SDR の既定値も含めて全項目を書くようにした。max bpc は有効化時に一度だけ設定し、HDR の切り替えは ALLOW_MODESET なしの TEST_ONLY を先に試す。DrmCompositor は作り直さず set_format で切り替える。同期コミットは待ち禁止の唯一の例外として明記した
- §6.6 color-management で srgb を広告するのは v1 でバインドしたクライアントだけにし、v2 以上には compound_power_2_4 を広告するようにした(仕様の非推奨規則)
- §6.6 YUV(NV12 / P010)の import を M5 に入れた。パイプラインの変種は必要時に生成し、対応するまで YUV を広告しない
- §6.9 VRR の判定規則を app 層に移した。SKIP_CURSOR_ONLY_UPDATES はカーソルプレーン専用であることを明記した。tearing ではカーソルの更新を別コミットにし、使える修飾子を制限した
- §6.11 WmPolicy を M2 では同期にし、Reply::Pending を削除した。sans-IO エンジン、期限切れの意味論(コアの安全動作 + 切断・再送)、.proto によるバージョン管理は M7+ に回した。契約の型は自前の DTO にした
- §7 追加したテスト: EffectRenderer のコンパイル、Fence / needs_sync、逆方向の sync、dmabuf blocker、scanout target の対応、Frame の Drop、バージョン別の広告、セッション復帰での再適用、VK の churn と押しっぱなし、fcitx5 の再起動、エフェクトキャッシュの 0 戻り、HDR のカーソルと FrameFlags、実機の fastset 測定
- §8 マイルストーンを組み替えた。M1 はレンダラ MVP と捨てる前提のスパイクに絞った。M2 と M3 を統合して日本語入力込みの日常運用ゲートにし、漏れていたプロトコルと復帰の項目を追加した。キャプチャとポータルをエフェクトより前(M3)にした。自前ポータルは M7+ にした
- §10 ユーザーへの質問を 8 問に絞り、M0 で書く ADR の一覧を追加した

## 採用しなかったレビュー指摘

- 実現性レビューの HDR カーソル案 (b)(ARGB2101010 の bo をソフトフォークのパッチで載せる)は採用しない。drm_info で i915 のカーソルプレーンが LINEAR の ARGB8888 しか受け付けないことを確認したため、2101010 は使えない。代わりに、PQ に事前 encode した ARGB8888 のメモリバッファを Memory ストレージで渡す。この方法はパッチなしで同じ目的を果たせる
- 実現性レビューの『キャプチャの再描画は、直接スキャンアウト中と HDR→SDR トーンマップ時だけ』は部分的に採用しない。HDR→SDR のトーンマップは、FP16 シーンバッファからの encode パスの変種で済むので、再描画は要らない。直接スキャンアウト中も再描画せず、キャプチャ中はその出力のスキャンアウトを止める。こうすると経路が 1 本になり、テストしやすい
- 実現性レビューの『wobbly は、これから描く出力の target の最大値まで進める』は修正して採用した。先の時刻まで進めると、ドラッグ入力の反映が遅れる。そこで、各出力は自分の target まで単調に step し(過去の時刻なら何もしない)、1/240 秒の大域グリッドと補間 sample で順序非依存を保つ
- 実現性レビューの『YUV のパイプラインは push descriptor のみの方針と衝突する』は、衝突を前提としない。immutable sampler は push descriptor と併用できる見込みなので、push descriptor のみの方針は保つ。緩めるのは『全パイプラインを起動時に作る』だけにした。ただし併用できるかは(未検証)とした
- アーキテクチャレビューの『koke-resource を koke-census / koke-pool / koke-retire の 3 crate に分ける』は、レビュー自身が許容していた『1 crate 3 モジュール + 公開トレイトの分離』を選んだ。M0 の crate 数を抑えるためである
- 実現性レビューの見積り『日常運用の成立は集中 9–12 か月』は、そのままは採用しない。項目ごとに積み上げ直した結果、日本語入力込みの日常運用ゲートは 19–26 週、エフェクト込みの乗り換え水準は 32–43 週になった。Wayfire の併用という結論は同じである
- 事実確認レビューの『SDR モードでも max bpc を 10 / 12 に一度だけ設定する』は、10 を採用した。12 は帯域の副作用が大きい可能性があり、10 でも SDR でパイプの bpp が上がる副作用がありうるので、M1b で測定する項目とした
