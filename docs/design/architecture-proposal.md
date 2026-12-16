# kokeWM アーキテクチャ提案 (v0.4 / 2026-09-30)

> **ステータス: 下書き(設計相談中)。** 調査ワークフロー(9 トピック並列調査 → 統合 → 3 観点の批判レビュー → 改訂)の出力。トピック別の調査結果は `docs/research/` にある。
>
> **v0.5 の注(2026-10-08)**: 本文は v0.4 のまま。その後の M1a、M1b、M2 の実装と M3-0〜M6 の計画で変わったことは、末尾の「v0.5 の注」にまとめた(ユーザーが確かめた(2026-10-09))。

表記:
- `SU/` = `R/smithay-upstream`(Smithay master `928d4a9b`, 2026-09-25)
- `R/` = 調査時に shallow clone した参照リポジトリ(一時領域。下記のコミットで再現できる)
  - `R/cosmic-comp`: https://github.com/pop-os/cosmic-comp @ `9f746ea3ff` (2026-09-22)
  - `R/jay`: https://github.com/mahkoh/jay @ `cc66acd134` (2026-09-28)
  - `R/niri`: https://github.com/YaLTeR/niri @ `1f03391ea6` (2026-09-25)
  - `R/pinnacle`: https://github.com/pinnacle-comp/pinnacle @ `12d0241ea6` (2026-06-27)
  - `R/river`: https://codeberg.org/river/river @ `fd5ea7fe82` (2026-09-23)
  - `R/smithay-upstream`: https://github.com/Smithay/smithay @ `928d4a9b22` (2026-09-26)
  - `R/smithay-vkrenderer`: https://github.com/Smithay/smithay.git @ `8764a5d632` (2026-09-09)
  - `R/wayland-protocols`: https://gitlab.freedesktop.org/wayland/wayland-protocols.git @ `819004adb3` (2026-09-09)
  - `R/xdg-desktop-portal-cosmic`: https://github.com/pop-os/xdg-desktop-portal-cosmic @ `38ddd40b3b` (2026-09-24)
- `SP/` = 調査時の一時領域に置いた証拠ファイル(この PC の `drm_info`、`vulkaninfo`、修飾子の能力クエリ、カーネルのソース抜粋など。リポジトリには含めていない)
- `L/` = `~/git/linux-6.17.9`
- 【事実】= ソースコード・仕様・実測で確認済み。【推論】= 設計者の判断・推測。(未検証) = 根拠を確認できていないもの。確認するマイルストーンを併記する。
- v0.4(2026-09-30): ユーザーの設計方針の追加を反映した。C# のポリシーは M2 と同時に作り、通信は長さ付きの protobuf とする(同日のユーザー決定)。ウィンドウ管理のポリシーは C# で書けるのを理想形にし(別プロセス、Unix ソケット、期限で FloatingPolicy に切り替え、復帰で全状態を再送)、デコレーションなどの UI は「C# で宣言、合成器が描く」(taffy の flexbox、CSS のサブセット)、C# の API は SwiftUI 型にする。§0、§1 の 11、§5.1 の `policy` と `ui`、§5.3 の素描、§6.10、§6.11、§8 の M6 と M7+ を改めた。
- v0.3: ユーザーの決定(§0)と、Codex(smart-friend)による実装前レビューの指摘 8 件 + 軽微な指摘を反映した。重大指摘の根拠(`render_frame` が内部で `finish()` まで呼ぶこと、ダメージが空なら Frame を作らないこと、swapchain が非公開であること、カーソル BO へのコピーの条件、`Fence` が `Send + Sync` を要求すること)は Smithay のソースで再確認した。変更点は `open-questions-and-changelog.md` を参照。
- v0.2: v0.1 に、事実確認・実現性・アーキテクチャの 3 レビューを反映した。v0.2 を書く際に次の事実を自分で再確認した。
  - `DrmCompositor::set_format` が存在すること
  - `needs_sync()` の待機は呼び出し側の責任であること
  - `reset_state` が ACTIVE と MODE_ID も書くこと
  - i915 の fastset では mode_changed が解除されるが、max bpc の変更は connectors_changed を立てること
  - DrmCompositor のカーソルプレーン経路と、i915 のカーソルプレーンが LINEAR の ARGB8888 しか受け付けないこと
  - `SKIP_CURSOR_ONLY_UPDATES` がカーソルプレーンにしか効かないこと
  - virtual keyboard の `send_keymap` が全クライアントへ送られること
  - color-management の「非推奨の伝達関数を広告してはならない」規則
  - dma-buf の `EXPORT_SYNC_FILE` における WRITE の意味

---

## 0. ユーザー決定事項(確定した前提)

設計相談でユーザーが決めたこと。本文の推奨より優先する。

| 項目 | 決定 | 日付 |
|---|---|---|
| WM のスタイル | フローティング(重なり型)。タイリングやスナップは後でポリシーとして足す | 2026-09-28 |
| Xwayland | 動けばよい。xwayland-satellite などの外部実装に任せる。スケーリング時のぼやけは当面許容する | 2026-09-28 |
| GPU / グラフィクス API | Intel Arc(A770)と Vulkan のみ。GLES、NVIDIA、AMD、マルチ GPU は対象外 | 2026-09-28 |
| プラグイン | 今は構想だけ。入れるなら表現力と安定性の両方を保つ。コアは境界だけ用意する | 2026-09-28 |
| C# のポリシー(理想形) | 合成器は Rust、ウィンドウ管理のポリシーの大半(配置、フォーカス、重なり順、ワークスペース、レイアウト、ルール、キーバインドの動作、デコレーションの宣言、アニメーションのきっかけ)は C#。C# は別プロセスで Unix ソケットでつなぐ。落ちるか応答しなければ期限で Rust の FloatingPolicy に切り替え、復帰したら全状態を送り直す。合成器の機能は検査付きの命令として C# から使え、毎フレームのものは宣言だけ送る(§6.11) | 2026-09-30 |
| UI(デコレーションなど) | C# で宣言し、合成器が描く。C# は UI の木(箱、テキスト、ボタン + スタイル)の差分を送るだけ。レイアウト(flexbox、taffy)、描画、ヒットテスト、:hover、transition、ドラッグ領域は合成器で完結し、C# には意味のあるイベントだけを返す。スタイルは CSS のサブセットで、HTML エンジンは入れない(§6.11) | 2026-09-30 |
| C# の API | SwiftUI 型(状態 → 変更できない木 → 差分)。メソッドチェーンが主で、record の初期化子(osu!framework 風)でも書ける。osu からはコンポーネントのクラス、Bindable 風の状態、transform の書き味だけを取り込み、毎フレームの Update と入力の override は取り込まない(§6.11) | 2026-09-30 |
| 他プロジェクトのコード | **niri などの GPL プロジェクトのコードは流用しない。アイデアだけを参考にする**(§2.6) | 2026-09-28 |
| ライセンス | **GPL-3.0-or-later**。各ファイルに SPDX タグを付ける((2026-12-10)ポリシーを書く側は MIT。ADR-001 の 2026-12-10 の追記) | 2026-09-28 |
| ポータル | 段階1 として、GNOME の非公開 API(Mutter 互換 D-Bus)を実装し、xdg-desktop-portal-gnome を流用する | 2026-09-28 |
| HDR の運用 | 出力ごとの手動切り替え。設定は保存する | 2026-09-28 |
| スケール | **ハードコードしない。出力ごとに可変で、実行中も変えられる。** 現在の 4K 画面は 1.5 で使っている(§6.8) | 2026-09-28 |
| IME | 当面は fcitx5 だけに対応する。ibus は対象外 | 2026-09-28 |
| マイルストーン | §8 の順序(M0 → M1a → M1b → M2 → M3 → M4 → M5 → M6)で進める | 2026-09-28 |
| 開発ツール | vulkan-validation-layers、shaderc / glslang、cargo-nextest、heaptrack、tracy を導入済み | 2026-09-28 |

---

## 1. 要約

1. **Smithay はフォークしない(当面)。**
   - upstream master を git rev でピン留めする。niri と cosmic-comp も同じ方式で master に追従している。pinnacle は数か月遅れており、遅れの反面教材になる。
   - ブロッカーが出たときだけ `[patch]` でソフトフォークを作る。ハードフォークはしない。
2. **Vulkan レンダラは自作 crate にする。**
   - ash 0.38 と gpu-allocator 0.28 を使う。コアは Smithay に依存させず、Smithay のトレイトは唯一のアダプタで実装する。DrmCompositor と OutputDamageTracker は無改造で使う。
   - Frame は display list にする。submit は 1 フレーム 1 回で、メインスレッドでは GPU を待たない。
   - DrmCompositor には、`render_frame` の前にフレーム計画(色計画、キャプチャ要求)を持たせた出力単位の view `OutputRenderer` を渡す。`needs_sync()` が true なら提示を失敗させる。
   - レンダラは複数のマイルストーンに分けて段階的に作る(合計 16–24 週、§8)。
3. **色パイプラインは最初から HDR 前提で作る。**
   - 出力ごとに FP16 シーンバッファを持つ。ブレンド空間は**どの出力でも同じ**にする: BT.709 primaries、符号付き gamma 2.2、1.0 = reference white、拡張範囲。
   - 出力 primaries への変換、PQ / SDR の encode、トーンマップは最後の encode パスで行う。変換はすべてシェーダで行う。
4. **HDR 出力のカーソルは、既定では合成に含める。**
   - i915 のカーソルプレーンは LINEAR の ARGB8888 しか受け付けず、DrmCompositor はカーソルの画素を色変換なしでコピーする。
   - PQ へ事前 encode してカーソルプレーンに載せる案は、半透明の縁が正しくないので、M1b で検証する実験的最適化に下げた(v0.3)。
5. **コネクタの色状態(Colorspace / HDR_OUTPUT_METADATA / max bpc)は「望ましい状態」として持つ。**
   - 起動、出力の再構成、セッション復帰、ホットプラグ、終了のたびに全項目を書き込む。
   - max bpc は出力を有効にするときに一度だけ設定する。これで HDR の切り替えが fastset(ALLOW_MODESET なし)で済む見込み。
   - HDR の切り替えは、描画停止 → pending フリップの完了 → 黒フレーム → 色状態の適用 → `set_format` → 全面無効化、の状態機械で行い、失敗時はまとめて元に戻す。
6. **エフェクトは「データ」として扱う。GPU 中間バッファの所有は二層にする。**
   - Backdrop は `finish()` で解決される論理ハンドルにする。解決先の中間画像(プールの Lease)は Smithay のエフェクトキャッシュのエントリが保持する。寿命は Smithay が決め、再利用・予算・遅延解放はプールが受け持つ。
   - ブラーの既定は xray で、live は opt-in。中間バッファの形式は RGBA16F。
7. **時間を二層に分ける。**
   - 状態を持つシミュレーション(wobbly、アニメーションの完了判定)は、単調な sim clock で進める。
   - 出力ごとの描画は、その状態を純粋にサンプルするだけにする。
8. **キャプチャはコンポジタ内の push 型 PipeWire プロデューサで行う。**
   - 出力ソースは、ダメージのあるフレームでは出力の再描画と同じ submit で FP16 シーンバッファから encode する。ダメージがないフレームでは capture-only の submit を行う。キャプチャ中はその出力の直接スキャンアウトを止める。
   - ウィンドウソースは、独立したダメージ駆動のスケジューラで描く。
   - ポータルは xdg-desktop-portal-gnome を流用する段階1 で v1 を完了とする。
9. **IME は自前の純粋 Relay と KeyRouter で作る。KeyboardGrab は使わない。**
   - virtual keyboard(VK)は当面 Smithay の実装を IM クライアント専用で使う。
   - 既知の欠点が 2 つある: キーマップが全クライアントへ往復すること、VK のキーが押下台帳を迂回すること。これを M2 の判定テストで確かめ、ダメならソフトフォークで VK を KeyRouter に通す。
10. **「リークしない」を実行可能な仕様にする。**
    - kokeWM のドメインレコードはレジストリが唯一の所有者になる。プロトコルオブジェクトは Smithay が所有する。
    - 参照は世代 ID で行い、すべての資源を台帳(Census)に記録する。GPU 資源の解放は GPU 完了を契機にする。
    - 全統合テストの最後で、台帳が基準線に戻ったことを assert する。
11. **ウィンドウ管理のポリシーは C# で書けるのを理想形にする(2026-09-30 ユーザー決定、§6.11)。**
    - 合成器は Rust、ポリシーの大半は別プロセスの C#(Unix ソケット)。落ちるか応答しなければ期限で Rust の `FloatingPolicy` に切り替え、復帰したら全状態を送り直す。
    - デコレーションなどの UI は、C# が木の差分を宣言し、合成器がレイアウト(taffy)、描画、ヒットテスト、:hover、transition を受け持つ。
    - C# のポリシーは M2 と同時に作る(2026-09-30 ユーザー決定)。通信は長さの接頭辞付きの protobuf(prost / Google.Protobuf)。
12. **規模は集中作業で 41–56 週(週 40h 換算)。**
    - 日本語入力込みの日常運用ゲート(M2 末)まで 19–26 週。
    - Wayfire から乗り換えられる水準(キャプチャとエフェクトが揃う M4 末)まで 32–43 週。
    - 趣味ペースならその 3–4 倍かかる。その間は Wayfire を併用する。

**主要決定と戻しやすさ**

| 決定 | 推奨 | 戻しやすさ |
|---|---|---|
| Smithay の依存方法 | master の rev ピン。必要時のみソフトフォーク | 中 |
| レンダラ | 自作 Vulkan、display list、1 submit、待ち禁止、出力単位の view | 難 |
| 色 | FP16 シーンバッファ、BT.709 固定ブレンド空間、encode パス | 難 |
| 資源の所有 | 登録簿 + 台帳 + 完了駆動 retire、エフェクトキャッシュとプールの二層 | 難 |
| ダメージ履歴 | シーン / スキャンアウト / キャプチャの 3 つに分離 | 難 |
| 時間 | sim clock(単調 step)と純粋 sample | 中 |
| キャプチャ | 出力は相乗り encode、ウィンドウは独立スケジューラ | 中 |
| ポータル | xdp-gnome 流用(Mutter 互換 D-Bus)【決定】 | 易 |
| IME | 自前 Relay と KeyRouter、VK は条件付きで Smithay | 中 |
| HDR カーソル | 既定は合成。PQ 事前 encode + カーソルプレーンは検証済みの場合だけの最適化 | 易 |
| ポリシー | C# が主(別プロセス、protobuf、期限で FloatingPolicy に切り替え)。M2 と同時に作る | 中 |
| ライセンス | GPL-3.0-or-later【決定】。GPL プロジェクトのコードは流用しない(§2.6) | 難 |

---

## 2. 前提と制約

### 2.1 ハードウェアと環境

**GPU**
- Intel Arc A770 (DG2)。i915 がバインドされている。xe は DG2 に対してまだ `require_force_probe` である【事実: SP/xe_pci.c:351-363】。
- Mesa 26.2.3 ANV、Vulkan 1.4。

**ANV で使える機能**【事実: vulkaninfo と能力クエリ(SP/modq.c)。実際の import・描画・スキャンアウトは未実施】
- timeline semaphore、synchronization2、dynamic rendering、push descriptor
- `VK_EXT_image_drm_format_modifier`、`external_memory_dma_buf`、`queue_family_foreign`、外部 semaphore / fence の fd
- `memory_budget`、`device_memory_report`、`host_image_copy`
- ARGB8888 / ARGB2101010 / RGBA16F は、LINEAR / 4_TILED / DG2_RC_CCS / DG2_RC_CCS_CC のすべてで「描画・サンプル・dmabuf import 可」と報告される。
  - DG2_RC_CCS は 1 プレーン。DG2_RC_CCS_CC は clear color 用のプレーンを含む 2 プレーンなので、import と GBM のコードで扱う必要がある。
  - CCS 修飾子は、同じ GPU の device-local メモリに置いたバッファでしか使えない。
  - 実際に import・描画・スキャンアウトできるかは、M1a と M1b のテストで修飾子ごとに確かめる。
- Full ReBAR が有効。B10G11R11_UFLOAT をカラーアタッチメントに使える。

**KMS**【事実: SP/drm_info.txt】
- コネクタに HDR_OUTPUT_METADATA、Colorspace(BT2020_RGB を含む)、max bpc(最大 12)がある。
- `vrr_capable=1` を報告するのは直結の DP コネクタ 1 つだけ。HDMI 端子は HDMI-A コネクタとして見える。
- プライマリプレーンは 2101010 と FP16 をスキャンアウトできる。
- **カーソルプレーンは LINEAR の ARGB8888 のみ**で、サイズは 64 / 128 / 256(SP/drm_info.txt:1470-1492)。

**ドライバ制約**【事実】
- **VRR**:
  - i915 が VRR を許すのは、eDP と、直結の DP SST シンク(MST でも DP branch device でもないもの)だけ。
  - HDMI コネクタは常に不可。ドックやアクティブアダプタを経由した DP も不可。LFC(低フレームレート補償)もない(SP/intel_vrr.c:37-85)。
- **Colorspace と HDR_OUTPUT_METADATA の変更**:
  - i915 は変更時に `mode_changed` を立てる(L/drivers/gpu/drm/i915/display/intel_atomic.c:134-146)。
  - ただし fastset が可能なら、ドライバの atomic_check の中でそれを解除する(SP/intel_display.c:5880-5887)。
  - DRM core が allow_modeset を検査するのはその後である(L/drivers/gpu/drm/drm_atomic.c:1502-1513)。したがって **fastset が可能なら ALLOW_MODESET は要らない**。
- **max bpc の変更**:
  - DRM core が `connectors_changed` を立て(L/drivers/gpu/drm/drm_atomic_helper.c:734-736)、i915 はそれを解除しない。
  - そのため ALLOW_MODESET が必須で、画面が消える full modeset になることが多い。
- **async flip**:
  - 使えるのは PLANE_1(プライマリ)だけ。RC_CCS_CC と MC_CCS の修飾子は不可。
  - 1 つのコミットに含まれる全プレーンが async 対応でなければならないので、カーソルプレーンの更新と同じコミットに入れられない(SP/intel_display.c:6093-6110、SP/skl.c:508-531, 2940-2951)。

**開発ツール**
- 導入済み(2026-09-28 に確認): vulkan-validation-layers 1.4.357、shaderc 2026.3(glslc)、glslang 16.4、cargo-nextest 0.9.146、heaptrack 1.5.0、tracy 0.14.1(`tracy-profiler` / `tracy-capture`)、valgrind、intel_gpu_top。
- lavapipe(vulkan-swrast)は未導入。GPU を使わない CI を作るときに改めて検討する。

### 2.2 開発体制と規模の見積り【推論】

- 一人の経験豊富な開発者で進める前提。
- Vulkan レンダラは 8–12k 行で、実用品質まで集中して 4–6 か月かかる。参考: jay の Vulkan 部は約 9.9k 行、wlroots は約 6.2k 行(C)。
  - v0.1 は「4–6 か月」と見積もりながら、M1a に 3–4 週しか割り当てていなかった。この自己矛盾を直した。
  - 本版では各マイルストーンに「うちレンダラ作業 x 週」を明記し、その合計(16–24 週)が上の見積りと一致するようにした(§8)。
- 全体の見積り:
  - 集中作業で合計 **41–56 週**(週 40h 換算)。
  - 日常運用ゲート(M2 末。日本語入力込み、エフェクトなし)まで **19–26 週**。
  - 乗り換えを検討できる水準(M4 末。キャプチャとエフェクトあり)まで **32–43 週**。
  - 趣味ペースならその 3–4 倍。乗り換えまでは Wayfire を併用する。
- Nice-to-have は既存ツールで代用する(Waybar、fuzzel / walker)。

### 2.3 Smithay のバージョン
- crates.io の最新 0.7.0(2025-06-24)には、次のものが**含まれない**【事実】:
  - framebuffer-effect API
  - ext-image-copy-capture
  - ext-background-effect
  - Dispatch2
  - 2026 年に入ったリーク修正群(#1929 WeakWindow、#2080 など)
- そのため upstream master を rev でピン留めする。初期値は `928d4a9b222b2adcd739a2c60caf3e8f304a45a5`。
- ユーザーのローカル clone(85f83ab)は 143 コミット遅れているので使わない。

### 2.4 「必須」の受け入れ基準(提案)

受け入れ基準は、合成器の実装だけで検証できるものに絞った。

| 要件 | v1 受け入れ基準 |
|---|---|
| IME | fcitx5 + mozc で、GTK3/4、Qt6、Chromium ≥137 / Electron ≥37、Firefox、foot に入力できる。再変換は surrounding text に対応したクライアント(GTK4、Qt6、Chromium)で動く。候補窓が、スケールの違う 2 画面のどちらでも正しい位置・解像度で出る。IME 有効中もポップアップメニューが動く。VK 経由のキーも含め、キーが押しっぱなしにならない。fcitx5 を再起動しても入力が戻る |
| アニメ / ブラー | 開閉・最小化・最大化・移動のアニメーションと、半透明のウィンドウ・パネルの背景ブラーがある。4K@60 と 1440p@144 で、キャプチャ中も含めフレーム落ちがない |
| Wiggle | ドラッグ中に wobbly が効く。物理は決定論的で、出力をサンプルする順序に依存しない。離した後、有限時間で正確な恒等変換に戻り、直接スキャンアウトも復活する |
| ポータル | OBS、Chromium / Firefox の WebRTC、Discord で、画面共有・ウィンドウ共有・スクリーンショットができる。ピッカーがあり、restore token が効く。Steam と Zoom は best effort |
| キャプチャ | 受け手が追いつく限り、出力リフレッシュ(≤144Hz)で 10 分間 missed frame が 0。**4K@60 の出力キャプチャ中、live ブラー有効でも出力側の missed vblank が 0**。メインスレッドの GPU 待ちは 0。カウンタは IPC で取得できる |
| HDR | DP 直結のモニタで、出力単位の HDR10 モードを手動で切り替えられる(`kokectl` と設定ファイル)。切り替えた設定は EDID をキーにした出力プロファイルに保存され、再起動後に復元される。SDR コンテンツの明るさ(reference white)を設定できる。主な検証対象は mpv `--vo=gpu-next`、gamescope のネスト(Wayland バックエンド)、Proton の Wayland ドライバ(`PROTON_ENABLE_WAYLAND=1`)。Chromium は best effort。HDR 出力でもカーソルの色と明るさが正しい。キャプチャは SDR にトーンマップされる |
| リーク | 所定の churn テストの後、台帳(オブジェクト数、GPU バイト数、fd 数)が基準線に戻る。8h 以上のソークで増加傾向がない(閾値は §7) |
| 混在スケール | 1.0 / 1.25 / 1.5 / 1.75 / 2.0 の混在で、隙間やにじみがない。2 画面にまたがるウィンドウは、表示面積の大きい側でシャープに描かれる |
| VRR | DP 直結で OnDemand モードが動く。SDR 出力では、カーソルだけの更新でリフレッシュレートが跳ねない。HDR 出力では(カーソルを合成するため)カーソルだけの再描画を設定した上限まで間引く。事前 encode カーソルの実験が検証を通れば、HDR 出力でも SDR と同じ基準にする |

### 2.5 v1 の非目標
- GLES、NVIDIA、AMD、マルチ GPU
- ICC、KMS / CRTC のカラーパイプライン、tearing(P2)
- タイリング
- インプロセスプラグイン
- タッチ / OSK
- text-input-v1
- 自前ポータル(xdg-desktop-portal-kokewm)、RemoteDesktop / InputCapture。いずれも M7+ に回す
- ibus への対応(fcitx5 だけに対応する)

### 2.6 ライセンスとコードの出自
**決定: kokeWM は GPL-3.0-or-later。** Cargo.toml の `license` と、各ソースファイル先頭の `SPDX-License-Identifier: GPL-3.0-or-later` で示す。 (2026-12-10)ポリシーを書く側(SDK、Wire、既定のパッケージ、Translate、`proto/`、skel、シェーダと UI の見本、KIR1 の命令表)は MIT にした(ADR-001 の 2026-12-10 の追記、judgment-log J-12537、J-12547)。

**決定: GPL プロジェクトのコードは流用しない。アイデアだけを参考にする。** ライセンス上は niri(-or-later)のコードを取り込めるが、ユーザーの方針として取り込まない。
- 対象: niri、pinnacle、xdg-desktop-portal-cosmic(GPL-3.0-or-later)、cosmic-comp、jay(GPL-3.0-only)【事実: 各 Cargo.toml】。
- 読んで設計を理解するのはよいが、コードの断片(シェーダ、D-Bus の XML 定義の写し、アルゴリズムの逐語的な移植を含む)は持ち込まない。自分の言葉で書き直す。
- 移植してよいもの(ファイルごとに SPDX タグと出典を記録する):
  - Smithay (MIT)、wlroots (MIT)、gamescope (BSD-2)
  - Compiz 由来の wobbly.c(Novell の HPND 系許諾)【事実: `~/git/wayfire-github/plugins/wobbly/wobbly.c:1-26`】
  - Mutter の D-Bus インターフェース定義は GPL の Mutter に含まれる。インターフェース(メソッド名と型)は仕様として参照し、XML ファイルそのものは写さない(未検証: 扱いは ADR-001 で確認する)。
- 移植した MIT / BSD / HPND 系のコードは、元のライセンス表記と出典をファイルに残す(GPL-3.0-or-later と両立する)。

---

## 3. 基盤: Smithay の扱いと Vulkan レンダラ

### 3.1 Smithay: master をピン留めし、ソフトフォークは必要時のみ

**決定**
- upstream master を rev でピン留めし、拡張は kokeWM の中で行う。ソフトフォーク用のブランチ(`sim1222/smithay` の `kokewm`)は、ブロッカーが出るまで作らない。

**理由**【事実】
- どの主要コンポジタもフォークしていない。
  - niri: git rev でピン留め(R/niri/Cargo.toml:28-31)。
  - cosmic-comp: `version = "0.7.0"` に `[patch.crates-io]` で rev を当てている(R/cosmic-comp/Cargo.toml:94-95, 148-149)。
  - どちらも 2–6 週ごとに master に追従している。
  - pinnacle は 2026-02 の rev(R/pinnacle/Cargo.toml:108)のまま数か月遅れている。遅れるほど移行がまとめて重くなるという反面教材である。
- 必要な拡張点は公開 API に揃っている。
  - Renderer 系のトレイトはどれも外部から実装できる(`SU/src/backend/renderer/mod.rs:216-874`)。
  - DrmCompositor と OutputDamageTracker は、レンダラについてジェネリックである。
  - framebuffer-effect API、`Cacheable`、pre/post commit hook、blocker もある。
- ハードフォークは割に合わない。upstream は約 450 コミット / 15 か月のペースで進んでおり、追従できなくなる。jay 路線(Smithay を使わない)は約 24 万行の自前実装になる。

**Cargo 設定**
```toml
[workspace.dependencies]
smithay = { git = "https://github.com/Smithay/smithay.git",
            rev = "928d4a9b222b2adcd739a2c60caf3e8f304a45a5",
            default-features = false }
# features は、smithay を使う crate / bin で個別に指定する。
# workspace 側に書くと、smithay.workspace = true とした全メンバーが継承してしまうため。
# kokewm-core(L2 モジュールを含む。薄い bin の kokewm は smithay に直接依存しない):
#   backend_drm, backend_gbm, backend_libinput, backend_udev, backend_session_libseat,
#   backend_x11, desktop, wayland_frontend, renderer_pixman
#   (backend_vulkan は Instance / PhysicalDevice を使う場合のみ)
# dev-dependencies: renderer_test。libei は将来。
# L0 の crate(koke-time / geom / anim / resource / color / timing)と、
# L1 の crate(koke-gpu / koke-render)は smithay に依存しない。CI で cargo tree を検査する。
# ブロッカー発生時のみ(この 1 行を消せば戻せる):
# [patch."https://github.com/Smithay/smithay.git"]
# smithay = { git = "https://github.com/sim1222/smithay.git", rev = "<kokewm branch>" }
```

- 有効にしない feature:
  - `renderer_gl` / `renderer_multi`
  - `backend_winit`: renderer_gl を強制する
  - `use_system_lib`: 有効にすると ImportAll に ImportEgl が必要になる
  - `xwayland`: Xwayland は satellite に任せる
- `backend_x11` は `backend_egl` も引き込む。さらに実行時は、まず EGL の初期化を試し、失敗したときだけ DRI3 に切り替える(SU/src/backend/x11/mod.rs:346-353)。そのため実行時に libEGL が必要になる。
- 運用:
  - 2–4 週ごとに、専用のコミットで rev を上げる。
  - 週次の CI カナリアで、upstream HEAD に対してビルドとテストを回す。

**ソフトフォークの候補パッチ**

| 候補 | 必要になる条件 | 当面の回避策 |
|---|---|---|
| コネクタの色状態を型付きで扱う API | HDR 切り替えの状態機械でも、一瞬の不整合や EBUSY を避けられない場合 | 「望ましい状態」をアウトオブバンドで毎回適用し、切り替えは状態機械(描画停止 → pending フリップの完了 → 黒フレーム → 適用 → set_format → 全面無効化)で page flip と競合させない(§6.6) |
| VK を KeyRouter に通す(`send_keymap` の公開、または `active_keymap` を無効化する API) | M2 の VK 判定テスト(キーマップの往復、押しっぱなし)に失敗した場合 | Smithay の VK を IM クライアント専用で使う |
| async page flip の PR #1948 と tearing-control の PR #1325 | tearing が必要になったとき(P2) | なし |
| プレーンの COLOR_PIPELINE | HDR でオーバーレイプレーンに載せたいとき | HDR 出力ではプライマリプレーンだけで合成する |
| PR #2159(VK を入力デバイスとして扱う) | wtype などが合成器のショートカットを迂回する問題が気になったとき | IM 専用なので実害はない |

**IME まわりの確認結果**【事実】

- seat のフックは無害なので、パッチは要らない。
  - `enter_internal` と `leave` がこのフックを持つ(`SU/src/wayland/seat/keyboard.rs:245-259, 280-291`)。
  - Smithay の `InputMethodManagerState` を作らなければ、フックは `text_input.set_focus` だけになる。set_focus はイベントを送らない。
- キーの傍受には公開 API を使える: `input_from_source` / `input_intercept` / `input_forward`(`SU/src/input/keyboard/mod.rs:1026-1160`)。
- virtual keyboard を自前で書くこと自体は可能である。
  - `KeyboardHandle::client_keyboards(&Client)` は公開されているので、キーマップやキーを直接送れる(`SU/src/wayland/seat/keyboard.rs:46-51`)。
  - ただし Smithay は `active_keymap` をキャッシュしている(`SU/src/input/keyboard/mod.rs:814-820`)。外から別のキーマップを送るとこのキャッシュがずれ、次の物理キーで seat のキーマップを送り直さなくなる。
  - これが、自前の VK を避ける本当の理由である。v0.1 は「`send_keymap` が pub(crate) だから書けない」と書いていたが、これは誤り。
- Smithay の VK には既知のコストがある。
  - VK のキーを受けるたびに `send_keymap` を呼び(`SU/src/wayland/virtual_keyboard/virtual_keyboard_handle.rs:103-120`)、`send_keymap` は**全クライアントの全 wl_keyboard** に送る(`SU/src/input/keyboard/mod.rs:822-837`)。キーマップの内容ハッシュが同じなら送らない。
  - VK のキーは KeyboardHandle の押下集合を通らず、フォーカス先へ直接送られる。そのため VK で press した直後にフォーカスが移ると、release が別のクライアントに届き、キーが押しっぱなしになる可能性がある【推論】。
  - M2 のゲートでこれを明示的にテストする(§6.1)。

**AI.md の制約**
- Smithay の AI.md は、AI 生成コードの開示を求め、そうした貢献を強く非推奨としている【事実】。
- したがって upstream へのパッチ提出は前提にしない。ソフトフォークのパッチは長く残る想定で小さく保つ。

### 3.2 Vulkan レンダラ

**選択肢と裁定**

| 案 | 評価 |
|---|---|
| **A. 自作 crate + Smithay トレイトのアダプタ(採用)** | DrmCompositor のプレーン割当・直接スキャンアウト・カーソル・バッファ年齢をそのまま使える。メモリ・同期・寿命を完全に制御できる |
| B. upstream のドラフト PR #2165 | 非常に初期の段階。compute シェーダ、rgba8 固定、描画ごとの submit、`todo!()` が残り、`finish()` で CPU busy-wait する。6–12 か月後に再評価する |
| C. jay 流に KMS 周りも自作 | 規模が XL になる |
| D. wgpu 30 | sync_file の相互運用がなく、資源の寿命が隠蔽される |
| E. vulkano | 同期モデルが外部の dmabuf / syncobj とぶつかる |

**crate の構成**
- `koke-gpu`: Vulkan デバイスを所有し、GPU オブジェクトが、それを使う全 submit より長生きすることを保証する。
- `koke-render`: DrawOp の列を、1 ターゲットへの GPU 作業に変換する。色の変換は `koke-color` の計画を実行するだけで、色空間を定義しない。
- `vk_smithay` モジュール(後で `koke-vk-smithay` crate に切り出す): 上の 2 つを Smithay の Renderer 群と、kokeWM のエフェクト拡張(§5.3)として見せる**唯一の**アダプタ。
  - M1a で実装するのは `Renderer`、`Frame`、`Bind<Dmabuf>`、実際に通る import 経路(ImportMem / ImportMemWl / ImportDma / ImportDmaWl)だけにする。`Offscreen`、`ExportMem`、`Blit` は必要になったマイルストーンで足す(v0.3)。

**フレームモデル(戻しにくい)**

1. `Frame` は display list のレコーダにする。`clear`、`draw_solid`、`render_texture_from_to` は DrawOp を積むだけ。`finish()` でコマンドバッファ 1 本を記録し、`vkQueueSubmit2` を 1 回呼ぶ。
2. **出力単位の renderer view(`OutputRenderer`)を介して DrmCompositor に渡す**(v0.3。v0.1–v0.2 の `register_scanout_target` は廃止)。
   - `DrmCompositor::render_frame` は、内部で swapchain のスロットを取得し(swapchain は非公開: `SU/src/backend/drm/compositor/mod.rs:1074`)、dmabuf を `Bind` に渡し、`OutputDamageTracker` 経由で `Frame::finish()` まで呼ぶ(`SU/src/backend/renderer/damage/mod.rs:874, 957`)。したがって、`render_frame` から戻った後に同じコマンドバッファへ何かを足すことはできず、swapchain の dmabuf を事前に列挙して登録することもできない【事実】。
   - そこで、`render_frame` の**前に**その出力のフレーム計画(`OutputFramePlan`: 出力 ID、色計画、キャプチャの encode 要求)を持った `OutputRenderer<'a>` を作り、これを renderer として渡す。
   - `OutputRenderer` は Smithay の `RendererSuper`(Error / TextureId / Framebuffer / Frame は VkRenderer と同じ型)、`Renderer`、`Bind<Dmabuf>` に加え、`ImportMem` / `ImportMemWl` / `ImportDma` / `ImportDmaWl` も委譲実装する。`render_frame` は `E: RenderElement<OutputRenderer<'a>>` を要求し、クライアントのサーフェス要素 `WaylandSurfaceRenderElement<R>` は `R: ImportAll` を要求するためである(`SU/src/backend/drm/compositor/mod.rs:1686-1696`、`SU/src/backend/renderer/element/surface.rs:152-163, 440-443`)。
   - `context_id()` は VkRenderer と同じ値を返す。サーフェスのテクスチャキャッシュは `context_id` をキーにしている(`SU/src/backend/renderer/utils/wayland.rs:501-507`)ので、値が違うと出力ごとに再 import が起きる。
   - 要素列は `OutputRenderer` を作った**後に**、`&mut OutputRenderer` を使って作る(要素の型が `RenderElement<OutputRenderer<'_>>` でなければならないため)。
   - スコープ中の `Bind<Dmabuf>` は「この出力のスキャンアウト先」と解釈する。`finish()` は、シーン描画、スキャンアウトへの encode、キャプチャへの encode をまとめて 1 本のコマンドバッファに記録する。
   - `render_frame` の後に `OutputRenderer::take_capture_result()` でキャプチャの結果(バッファと完了 fd)を回収する。
3. framebuffer-effect のために、**レンダリングの分割点**を最初から持たせる。手順は次のとおり:
   - dynamic rendering を終了する
   - FP16 シーンバッファを SHADER_READ に遷移させる
   - ブラーのパスを実行する
   - `LOAD_OP_LOAD` で描画を再開する
   - display list はパスの列(`Scene` → `Blur` → `ResumeScene` → `EncodeScanout` → `EncodeCapture`)として表す。`Backdrop` は実体の画像ではなく、`finish()` で解決される論理ハンドルにする。
4. 出力ごとに**永続する FP16 シーンバッファ**を持つ。描画はダメージ範囲に scissor をかけて行い、最後に encode パスで GBM のスキャンアウトバッファに書き出す。
   - **履歴を 3 つに分ける**(v0.3):
     - `SceneHistory`(kokeWM 所有): シーンバッファが有効か、epoch、ダメージのリング
     - スキャンアウトの履歴(Smithay の swapchain が buffer age で管理)
     - `CaptureHistory`(キャプチャバッファごとの年齢とダメージ)
   - 各フレームの規則:
     ```text
     scene_damage          = scene が無効なら出力全面、そうでなければ要素のダメージ
     scanout_encode_damage = scene_damage ∪ Smithay の buffer age 由来のダメージ
     capture_encode_damage = そのキャプチャバッファの年齢以降の scene_damage ∪ シンクが要求したダメージ
     ```
     初期実装では、Smithay が Frame に渡す描画・clear 範囲の和集合を、scene と scanout encode の両方に使ってよい(安全側)。
   - **シーンを全面無効にする条件**: シーン画像の生成・再生成・追い出し、モード / スケール / transform / 出力サイズの変更、色計画や reference white の変更、レンダラのエラー、finish されない Frame の Drop、VT 復帰、直接スキャンアウトから合成への復帰、デバイスロスト後の再構築。
   - `DrmCompositor::reset_buffer_ages()` が直すのはスキャンアウトの履歴だけ。シーンの有効性は kokeWM が明示的にリセットする。
5. **ネストしたフレーム**:
   - `FrameContext::renderer()` を使うと、外側のフレームが有効なまま、オフスクリーン用の別フレームを開ける(`SU/src/backend/renderer/mod.rs:366-373`)。
   - 内側のフレームは独立に submit せず、論理的なパス / セグメントとして外側の display list に合流させ、依存順に実行する。テストで固定する。
6. **finish されずに Drop されたフレーム**(DrmCompositor のエラー経路):
   - 記録済みの DrawOp を破棄し、そのフレームで作った Backdrop のハンドルを無効にする。
   - `SceneHistory` を無効にし、`reset_buffer_ages()` を呼ぶ。次のフレームは全面ダメージになる。
7. **GPU 上の寿命と Rust の寿命は別物**: submit した後、Frame が借りていたテクスチャや dmabuf は、Rust の Frame が消えても timeline 上の完了まで retire キューで保持する。
8. **バックプレッシャ**: 出力ごとの frames-in-flight の上限(既定 2)、swapchain の枯渇、submit の失敗、デバイスロストを `PresentError` の種類として定義する。デバイスロスト時はレンダラを作り直し、全シーンを無効にし、クライアントのバッファを再 import させる。

**同期モデル**

1 回の submit ごとに、timeline semaphore の値を進め、SYNC_FD をエクスポートできる binary semaphore を signal する。その sync_file を次のように使う。

- (a) **Smithay の Fence**
  - `is_exportable()` は true、`export()` は Some を返すように実装する。
  - DrmCompositor はこれを KMS の IN_FENCE_FD に使う。DrmCompositor 自身は待たない。
  - fence を出せないと `RenderFrameResult::needs_sync()` が true になり、呼び出し側が `sync.wait()` しなければならない(`SU/src/backend/drm/compositor/frame_result.rs:59-66`、`SU/src/backend/drm/output.rs:1022-1025`)。
  - kokeWM では `needs_sync() == true` を**フレーム提示の失敗**として扱う(v0.3。v0.2 の「ログとカウンタだけ」から強化)。そのフレームは KMS に渡さず、`reset_buffer_ages()` を呼んで `PresentError::NonExportableRenderFence` を返す。待たないという原則を、黙って破らないためである。
  - Smithay の `Fence` は `Debug + Send + Sync + Downcast` を要求する(`SU/src/backend/renderer/sync/mod.rs:24`)。Fence の実装は `Rc<DeviceShared>` を持たず、submit 直後に binary semaphore から **1 回だけ**エクスポートした sync_file(`Arc<OwnedFd>`)と timeline 値だけを持つ。`export()` はその fd を dup して毎回新しい所有 fd を返す(SYNC_FD のエクスポートは copy transference で semaphore を unsignal するので、同じ semaphore から 2 回エクスポートしてはならない。VUID-VkSemaphoreGetFdInfoKHR-handleType-03254)。`is_signaled()` と `wait()` はその fd の poll で実装し、Vulkan の device を必要としない(`wait()` はメインスレッドでは呼ばない)。binary semaphore 自体は retire キューが所有し、GPU 完了後に破棄する。
- (b) **自分が書いた共有 dmabuf**(スキャンアウト、キャプチャ、X11 present): `DMA_BUF_IOCTL_IMPORT_SYNC_FILE` で render fence を付ける。
- (b') **逆方向の待ち**(v0.1 で欠けていた項目):
  - 他プロセスと共有する dmabuf(キャプチャバッファ、X11 present バッファ)に描き直す前に、`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` を `DMA_BUF_SYNC_WRITE` で呼ぶ。これで既存の読み手・書き手すべての fence が得られる(/usr/include/linux/dma-buf.h:123-131)。
  - それを、その submit の wait semaphore として import する。CPU では待たない。
  - wlroots と jay も、外部 dmabuf の fence を取り出してから使っている(`~/git/wlroots/render/vulkan/renderer.c:1004`、`R/jay/src/gfx_apis/vulkan/renderer.rs` の import_sync_file)。
- (c) **explicit sync のクライアント**: drm-syncobj の release point に import する。
- (d) **calloop に登録**し、GPU 完了の通知として資源の retire に使う。

その他の規則:
- クライアント dmabuf の implicit sync は Smithay が自動でやってくれるわけではない。Smithay は `Dmabuf::generate_blocker()` を提供するだけである(`SU/src/backend/allocator/dmabuf.rs:272`)。
  - kokeWM が pre-commit hook で blocker を付け、DmabufSource を calloop に登録する(anvil や niri と同じ方式)。
  - drm-syncobj のクライアントには、acquire point の blocker を別に付ける。
  - v0.3: dmabuf の implicit sync の blocker は **M1a に前倒しする**(実アプリの dmabuf を表示する M1a の完了条件に必要なため)。drm-syncobj の acquire blocker は M2 のまま。
- メインスレッドでは `vkQueueWaitIdle`、`vkWaitSemaphores`、`SyncPoint::wait` を**禁止**する。
  - 唯一の例外は、出力の再構成(モード設定、HDR の切り替え)の同期コミットである。まれな操作なので許す(§6.6)。

**メモリモデル**

- 内部の画像とバッファは gpu-allocator 0.28 で確保する。取り込んだ dmabuf は dedicated memory にする。スキャンアウトバッファは Smithay の `GbmAllocator` で確保する。
- **所有の型を 2 つに分ける**:
  - 利用者向けの RAII ハンドル。Drop すると、最後に使った timeline 値を付けて retire キューに入る。
  - retire キューの中の生ペイロード。Drop を持たず、キューが device 経由で破棄する。
  - ハンドルは `Rc<DeviceShared>` を 1 本だけ持つ。DeviceShared は device、retire キュー、台帳のカウンタを内包する。これはアダプタ内部の実装詳細で、公開 API には出さない。
  - retire 中の Drop が、再び retire キューに積もうとして RefCell の二重借用で panic しないこと(再入しないこと)を、L1 の契約テストにする。
- retire キューは、GPU 完了(fd の readable)とアイドルタイマで回す。描画があるかどうかに依存させない。
- `MemoryCategory` ごとに利用量を集計する: ImportedDmabuf / ShmTexture / SceneBuffer / TransientPool / **EffectCache** / Staging / Capture / Pipeline。`VK_EXT_memory_budget` も併用する。
- descriptor は push descriptor だけを使う。
- シェーダは GLSL で書き、xtask で SPIR-V にコンパイルしてリポジトリにコミットする。
- パイプラインは原則として起動時に全部作る。例外は YUV の変種で、必要になったときに生成してキャッシュする(§6.6)。

**参照できる先行実装**
- wlroots render/vulkan (MIT)
- gamescope (BSD-2)
- jay(GPL-3.0-only。アイデアのみ参照し、コードは流用しない。§2.6)

### 3.3 開発環境(TTY を主にする)

- **主な開発ループは、M1a の途中から TTY にする。**
  - 同じ GPU 上の Wayfire と VT 切替で往復できる。これが libseat の復帰とコネクタ色状態の再適用のテストを兼ねる。
  - M1a の完了条件に「TTY で foot が IN_FENCE 付きでフリップされる」を入れる。
- **X11 ネスト**(Wayfire の Xwayland 上)は、UI と WM ロジックを反復するための補助にとどめる。制約【事実】:
  - `X11Surface::submit` は fence を受け取らない(`SU/src/backend/x11/surface.rs:92-120`)。submit の前に必ず render fence を IMPORT_SYNC_FILE で付ける。
  - 修飾子を X サーバの対応と照合するのは dri3 < 1.2 のときだけ(`SU/src/backend/x11/mod.rs:384-399`)。そのため LINEAR と 4_TILED に制限する。Xwayland が DG2 の CCS を受け付けるかは(未検証)。
  - ウィンドウの形式は X visual(8bit)で決まる。HDR、10bit、VRR はネストでは検証できない。
  - EGL の初期化を先に試すので、実行時に libEGL が必要になる。
- テストは headless バックエンドで行う(§7)。

### 3.4 調査結果の食い違いと裁定

| 論点 | 食い違い | 裁定 |
|---|---|---|
| ブレンド空間 | linear か gamma 2.2 か。primaries を出力に合わせるか | **BT.709 primaries 固定、符号付き gamma 2.2、1.0 = reference white、拡張範囲。** 出力 primaries への変換は encode パスで行う。v0.1 の「出力の primaries でブレンド」では、非線形 encode の前に行列をかけるため、同じ SDR の半透明 UI でも SDR 出力と BT.2020 の HDR 出力でブレンド結果がずれる。KWin(Plasma 6.2)も gamma 2.2 でブレンドするが、1.0 = モニタのピークで、拡張範囲は使わない【事実: zamundaaa の blog part 4】。jay 1.12 の既定も gamma 2.2(R/jay/src/backends/metal/present.rs:281)。「1.0 = reference white + 拡張範囲」は kokeWM 独自の判断【推論】なので、M1b で、HDR ハイライトの上に半透明を重ねたテストパターンを使い KWin 方式と比べる。linear は設定で選べる |
| IME にフォークが要るか | 要るという報告 | seat のフックは不要。VK は条件付き(§3.1) |
| HDR コネクタのプロパティ | 型付き API のパッチか、アウトオブバンドか | **アウトオブバンドで「望ましい状態」を毎回適用する。** Smithay の `reset_state` は、コネクタの CRTC_ID、プレーンの CRTC_ID / FB_ID、CRTC の ACTIVE / MODE_ID を書くが、色のプロパティには触れない(`SU/src/backend/drm/device/atomic.rs:163-233`。v0.1 は「CRTC_ID と FB_ID だけ」と誤記していた)。`DrmDevice::activate` は disable_connectors が true のとき reset_state を呼ぶ(`SU/src/backend/drm/device/mod.rs:430-440`)。いずれにせよ、Smithay は色のプロパティを書かず、セッションが止まっている間に他の DRM マスタが値を変えうる。だから復帰のたびに再適用する |
| 要素の型 | Frame 側の `EffectFrame<'frame, 'buffer>` か、renderer 側のアクセサ `EffectRenderer` か | Codex レビューは Frame 側(niri の AsGlesFrame に近い形)を勧めたが、Smithay の Frame GAT を写したモックを rustc 1.98.1 でコンパイルしたところ、汎用の HRTB 境界は通らなかった(rust-lang/rust#100013)。niri も具象 renderer ごとに RenderElement を実装して回避している。**renderer 側のアクセサ `EffectRenderer`(`Self: 'f` を付けた GAT)に確定する**(v0.3)。汎用の要素実装と `OutputRenderer<'r>` の両方でコンパイルできることを確認済み。M0 の最初のテストで実物の Smithay に対して再確認する。`dyn` での利用は目指さない。Backdrop は `Clone + 'static` の論理ハンドル |
| ポータル | 最初から自前か | 段階1(xdp-gnome の流用)で v1 を完了とする。自前は M7+ |
| ブラーの中間形式 | B10G11R11 か RGBA16F か | **RGBA16F。** B10G11R11 は仮数部が 6 / 5 bit しかなく、グラデーションでバンディングが出やすい。符号がないので、拡張範囲の負値も失われる。SDR 出力専用の省メモリ設定としてだけ残す |
| PipeWire のバッファ数 | 8 か 3–4 か | ストリームあたり 4 |
| 跨ぎウィンドウのスケール | 最大スケールか最大面積か | 最大面積 + ヒステリシス。カーソルと DnD アイコンだけは最大スケール |
| DG2 の COLOR_PIPELINE | client cap の要否 | v1 では使わない |
| HDR 出力のカーソル | 合成に含めるか、PQ に事前 encode してカーソルプレーンに載せるか | v0.3: **既定は合成に含める**(正しさを保証できる唯一の方法)。PQ 事前 encode + カーソルプレーンは、半透明の縁を PQ のコード値空間でブレンドしてしまい、8bit の量子化も入るので、数学的には正しくない。さらに Smithay のカーソル BO へのコピーは、crop / scale / transform があると使われない(`SU/src/backend/drm/compositor/mod.rs:4217-4223`)。そこで事前 encode は **M1b の実験的最適化**とし、ゴールデンテストの許容差を満たしたときだけ有効にする。合成時は VRR 中のカーソルだけの再描画を間引く。2101010 案は i915 のカーソルプレーンが ARGB8888 のみなので不可 |
| キャプチャのスケジューリング | 出力の再描画に相乗りか独立か(v0.1 は §5.5 と §6.5 で矛盾していた) | 出力ソースは、ダメージがあるフレームでは出力の再描画に相乗りし、`OutputFramePlan` で事前に要求した encode を同じ submit で行う。**ダメージがないフレームでは Smithay が Frame を作らない**(`SU/src/backend/renderer/damage/mod.rs:365-367`)ので、キャプチャの期限だけが来た場合は、永続シーンバッファからの capture-only submit を別に行う(v0.3)。ウィンドウソースは独立したスケジューラで描く |

### 3.5 戻しにくい決定(M1 で実機検証するもの)
1. Frame を display list にすること、分割点、1 submit、待ち禁止。出力単位の renderer view(`OutputRenderer` と `OutputFramePlan`)。
2. FP16 シーンバッファと encode パス、BT.709 固定のブレンド空間。
3. 資源の所有と retire のモデル。エフェクトキャッシュとプールの二層所有。
4. Smithay の RenderElement 体系に乗ることと、renderer 側のアクセサ `EffectRenderer` によるエフェクト拡張(v0.3 でモックのコンパイルにより確定。M0 で実物の Smithay に対して再確認する)。
5. シーン / スキャンアウト / キャプチャの履歴の分離と、シーンを全面無効にする条件。
6. 時間の二層モデル(sim clock と、純粋なサンプル)。
7. ライセンス(GPL-3.0-or-later に決定)。

---

## 4. プロセス / スレッドモデル

```
kokewm プロセス
├─ main スレッド (calloop)
│   ├─ Wayland dispatch / libinput / udev / DRM vblank / libseat のイベント
│   ├─ フレームクロックのタイマ → fx.step → 要素の構築 → OutputPresenter → Vulkan の submit(非ブロッキング)
│   ├─ sync_file fd(GPU 完了)→ retire / プールの maintain / キャプチャバッファの queue / image-copy の ready
│   ├─ PipeWire MainLoop の fd(niri と同じ方式。専用スレッドは作らない)
│   └─ calloop::channel の受信側(D-Bus スレッドやワーカーからの型付きコマンド)
├─ zbus スレッド: Mutter 互換の ScreenCast / Introspect / DisplayConfig / ServiceChannel /
│                Shell.Screenshot / freedesktop.ScreenSaver
│                (メインスレッドは決して D-Bus で待たない)
└─ ワーカー: 大きな shm の memcpy、shm キャプチャの読み戻し、HDR カーソル画像の encode(必要なら)

外部プロセス(kokewm のスーパーバイザが起動し、バックオフ付きで再起動する)
├─ xwayland-satellite(最初の X 接続時に起動)
├─ fcitx5(特権 WAYLAND_SOCKET を渡して起動。kokectl からの要求でも再起動する)
├─ xdg-desktop-portal + -gnome / -gtk
│    (D-Bus 起動。起動前に環境を import し、Mutter 互換の D-Bus 名を取得しておく)
├─ タスクバー / ランチャー(layer-shell クライアント。当初は Waybar と fuzzel / walker)
└─ 将来: xdg-desktop-portal-kokewm、ポリシーホスト(C#)
```

**レンダースレッドは作らない。理由【推論】:**
- Smithay の状態はシングルスレッドである。
- GPU の作業はもともと非同期で、CPU 側の submit は 1 フレーム 1 回と軽い。
- DrawOp はただのデータなので、測定でフレームの予算を超えることがわかったときに、実行部だけを別スレッドへ移せる。
- Vulkan のキューはメインスレッドだけが所有する。

---

## 5. モジュール構成

### 5.1 crate / モジュールの一覧と一文責務

**切り出しの基準**(ADR に記録する)
- M0 で crate に分けるのは、依存の禁止をコンパイラに強制させたい最小限のものだけにする。
- それ以外は、ライブラリ crate `kokewm-core` の中の `mod`(`pub(crate)`)で始める。2 つ目の利用者が現れたとき、またはリファクタリングのセッションで切り出す。
- **bin crate `kokewm` は薄くする**(v0.3): `main.rs` は引数と環境を読み、`kokewm-core` の起動関数を呼ぶだけにする。統合テストと testkit が同じコードを起動できるように、中身はすべて `kokewm-core` に置く。
- crate を作るのは、その crate を最初に使うマイルストーンにする。使わない crate を先に作らない。

**L0 純粋層**(smithay、ash、pipewire、zbus に依存しない。CI で `cargo tree` を検査する)
- `koke-time`(M0): 単調時刻 `MonoTime`(CLOCK_MONOTONIC の絶対時刻)と区間 `Duration` を型で分け、`Clock` トレイトと `ManualClock` を提供する。
- `koke-geom`(M0): 自前の小さな幾何型と、座標空間・スケール・出力配置の算術を提供する。
  - 幾何型は Point / Size / Rect<N, Space>。Space は Global / OutputLocal / Physical / Buffer。
  - 正確なスケール `Scale120`、出力ローカルの物理格子へのスナップ、出力配置の算術を含む。
  - Smithay の型との変換は、L2 の 1 か所だけに置く。
- `koke-anim`(M4。v0.3 で M0 から移動): アニメーションの数学を提供する。
  - 曲線(解析解のばね、cubic-bezier)は時刻の純関数にする。
  - wobbly のばね格子は、「単調に進める step」と「純粋な sample」の二相の API にする。
- `koke-resource`: 高価な資源の寿命と量を管理する部品群。3 つのモジュールに分け、公開トレイトも分ける。
  - `census`(M0): 数える
  - `retire`(M0 は純粋なキューだけ): 完了時点まで解放を遅らせる。`CompletionSource` もここに置く
  - `pool`(M4。v0.3 で M0 から移動): サイズクラスで再利用し、予算を守る
- `koke-color`(M1a): 色の唯一の定義を、CPU のリファレンス実装付きで提供する。
  - 色記述、伝達関数、primaries の行列、ブレンド空間、トーンマップ、出力の色計画(`plan()`)を含む。
- `koke-timing`(M2): 出力ごとのフレームクロックと再描画スケジューラ(描画時間の推定を内包する)を、純粋な状態機械として提供する。

**L1 GPU 層**(Smithay に依存しない。M1a から crate にする)
- `koke-gpu`
- `koke-render`

**L2 統合層**(最初は `kokewm-core` 内のモジュール。API が固まったら切り出す)
- `elements`: VisualState と装飾のレイアウトを、Smithay の RenderElement 列に変換する。エフェクト拡張トレイト `EffectRenderer` を定義する(依存性逆転)。
- `vk_smithay`: koke-render を Smithay の Renderer 群とエフェクト拡張トレイトとして実装する、唯一のアダプタ。出力単位の view `OutputRenderer` もここに置く。
- `protocols`: Smithay にないプロトコルを 1 モジュール 1 プロトコルで実装する。
  - Smithay 流の Handler トレイトと delegate で独立させ、モジュール同士の参照は禁止する。
  - 対象: color-management、color-representation、text-input-v3 / input-method-v2 のシェル、wlr-foreign-toplevel-management、wlr-output-management、wlr-output-power、ext-workspace、org_kde_kwin_blur。
- `output`: 出力に関する機構を受け持つ。
  - フレームの提示(`OutputPresenter`)と、出力設定の検証・適用(`OutputConfigurator`)。
  - HDR 切り替えの状態機械(§6.6)。
  - コネクタ色状態の適用。
  - 望ましい VRR 状態を debounce して KMS に反映すること。
- `capture`: キャプチャ要求をシンクに届ける。CaptureScheduler、シンクのトレイト、統計を持ち、キャプチャに関するものはここに集める。
- `dbus`: D-Bus サービスを別スレッドで提供し、型付きの要求を calloop::channel に流す。キャプチャとの接続は app 層で行う。

**`kokewm-core` 内のドメインモジュール**(純粋で、将来の切り出し候補)
- `wm`: ウィンドウ登録簿 `WindowRegistry<P>`(世代 ID、ペイロードはジェネリック)、フォーカスとスタックの簿記、ポリシーの呼び出し。
- `policy`: WM ポリシーの契約と、組み込みの `FloatingPolicy`。契約は C# との通信と同じ形(要求の連番、期限、全状態の再送)にし、`FloatingPolicy` はそれをプロセス内で実装したものにする(§6.11)。
- `visual`: ウィンドウの見た目 `VisualState` を表す純データ。
- `ui`: 宣言された UI の木(箱、テキスト、ボタン + CSS のサブセットのスタイル)を持ち、差分を当て、レイアウト(taffy の flexbox)、ヒットテスト、:hover と transition の状態、ドラッグ領域を計算する。描画は要素に変換して `elements` に渡す。デコレーションもこれで作る(§6.11。v0.3 の `decor` / `DecorationSpec` を置き換える)。
- `fx`: EffectTrigger と sim clock から VisualState を作る。アニメーション、wobbly、閉じかけのウィンドウ(ghost)のインスタンスを所有する。
- `ime`: text-input と input method の中継、キーの所有権台帳、候補ポップアップの配置。

**L3 アプリ層**(`kokewm-core` の `app` モジュール = コンポジションルート。薄い bin `kokewm` から起動する)
- `app` には次のものを置く。`anyhow` を使ってよいのは `app` の最上位の起動・監督処理と `main.rs` だけで、`app` から下位モジュールへは漏らさない。
  - Smithay のハンドラ(下位へ委譲するだけ)、依存の配線、設定、キーバインド、ウィンドウルール、エフェクトのプリセット
  - 特権クライアントの判定、プロセスの監督、IPC
  - **VRR の判定規則**、**EDID をキーにした出力プロファイル**

**開発用**
- `testkit` モジュール(`kokewm-core` の中、`#[cfg(any(test, feature = "testkit"))]`): headless フィクスチャ、wayland-client のテストクライアント、`RecordingRenderer`、`assert_census_eq!`、手動で進める `CompletionSource`。
  - v0.2 は別 crate `koke-testkit` にしていたが、bin crate の中で定義したトレイトは別 crate から実装できない。そのため RecordingRenderer がエフェクト拡張トレイトを実装できず、M0 の最初のテストが書けなかった(v0.3 で修正)。

### 5.2 依存の向き

許可する依存の辺を明示し、CI で照合する。`cargo tree --workspace -e normal` の出力から docs/architecture.md の図を自動生成する。

| crate | 依存してよいもの |
|---|---|
| koke-time | なし |
| koke-geom | なし |
| koke-color | なし |
| koke-anim | koke-time, koke-geom |
| koke-resource | koke-time |
| koke-timing | koke-time |
| koke-gpu | koke-resource, ash, gpu-allocator |
| koke-render | koke-gpu, koke-color, koke-geom, koke-resource |
| kokewm-core (lib) | すべての L0 / L1 crate + smithay / pipewire / zbus |
| kokewm (bin) | kokewm-core、anyhow |

- 依存は上の層から下の層へのみ。循環は禁止。
- エフェクト拡張トレイトは、それを必要とする `elements` 側(`kokewm-core` の中)が定義する。
- `policy` の DTO は `visual`、`fx`、`ui` の型に依存しない。対応付けは app 層で行う。

### 5.3 主なトレイトの素描

```rust
// ---- koke-time ----
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonoTime(Duration);                 // 絶対時刻。区間は Duration
pub trait Clock { fn now(&self) -> MonoTime; }  // テストでは ManualClock

// ---- koke-geom ----(smithay 非依存)
pub struct Global; pub struct OutputLocal; pub struct Physical; pub struct Buffer;
/// wp_fractional_scale の wire 値と同じ、1/120 単位の正確なスケール。
pub struct Scale120(NonZeroU32);
impl Scale120 {
    pub fn from_wire(n: u32) -> Result<Self, ScaleError>;
    pub fn ceil_int(self) -> i32;                  // preferred_buffer_scale 用
    pub fn logical_len_to_px(self, v: i32) -> i32; // 仕様どおり round-half-away、整数演算
}
pub struct OutputFrame { /* id, origin: Point<i32, Global>, mode, scale: Scale120, transform */ }
impl OutputFrame {
    /// 出力ローカルの物理格子にスナップし、その出力の物理座標として返す
    pub fn snap(&self, p: Point<f64, Global>) -> Point<i32, Physical>;
    pub fn rect_to_physical(&self, r: Rect<f64, Global>) -> Rect<i32, Physical>; // 辺ごとに丸める
}

// ---- koke-anim ----
pub trait VectorSpace: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<f64, Output = Self> { const ZERO: Self; }
impl<T: VectorSpace> Spring<T> {                 // 解析解。値と速度を持つ
    pub fn sample(&self, t: MonoTime) -> T;
    pub fn velocity(&self, t: MonoTime) -> T;
    pub fn retarget(&mut self, to: T, t: MonoTime); // 値と速度の連続性を保つ
}
impl Wobbly {                                    // 4×4 格子。1/240 秒の大域グリッドで積分する
    pub fn step(&mut self, until: MonoTime);     // 単調。過去の時刻なら no-op。1 回のステップ数に上限
    pub fn sample(&self, t: MonoTime) -> [[f32; 2]; 16]; // 保持している区間のグリッド状態を補間する純関数
    pub fn grab(&mut self, p: [f32; 2]); pub fn drag_to(&mut self, p: [f32; 2]); pub fn release(&mut self);
    pub fn is_settled(&self) -> bool;            // 変位 ≤ 0.25 物理 px かつ速度 ≤ 1 px/s
}

// ---- koke-resource ----
pub mod pool {
    pub trait PoolAllocator { type Buf; type Error: std::error::Error;
        fn alloc(&mut self, key: &PoolKey) -> Result<Self::Buf, Self::Error>; fn bytes(key: &PoolKey) -> u64; }
    impl<A: PoolAllocator> SizeClassPool<A> {
        pub fn lease(&self, want: PoolRequest) -> Result<Lease<A::Buf>, PoolError<A::Error>>; // 内部可変。量子化 → 再利用 → 追い出し → 確保
        pub fn maintain(&self, now: MonoTime, completed: GpuPoint); // 時刻だけで追い出し、完了済みを解放する
        pub fn trim(&self, level: TrimLevel);                       // DPMS off、VT 離脱、長時間表示されない出力、suspend、メモリ逼迫時
        pub fn stats(&self) -> PoolStats;
    }
    // Lease の Drop は「返却要求」を積むだけ。実際の返却と解放は maintain で行う
}
pub mod retire {
    pub struct Retirement<G> { /* VecDeque<(GpuPoint, G)> */ }     // defer(point, g) / collect(completed)
    pub trait CompletionSource { fn completed(&self) -> GpuPoint; } // GPU 実装と、テスト用の手動実装
}

// ---- elements(kokewm-core 内。利用側が定義する)----
// v0.3 で renderer 側のアクセサ(旧「候補 B」)に確定した。根拠: Smithay の Frame GAT をそのまま写したモックを
// rustc 1.98.1 でコンパイルして比べた(docs/research/evidence/gatcheck)。
//  - Frame 側の拡張 `for<'frame, 'buffer> R::Frame<'frame, 'buffer>: EffectFrame<'frame, 'buffer>` という汎用の境界は、
//    GAT の where 句('buffer: 'frame, Self: 'frame)のため通らない(rust-lang/rust#100013。OutputRenderer<'a> では
//    'a: 'static を要求される)。通すには niri のように具象 renderer ごとに RenderElement を実装するしかなく、
//    elements が vk_smithay の型に依存して依存性逆転(§5.2)が崩れる。
//  - 下のアクセサ形式は、VkRenderer と OutputRenderer<'r> の両方の実装と、汎用の impl<R: EffectRenderer> RenderElement<R>
//    を含めてコンパイルできた。M0 の最初のテストで、実物の Smithay に対して同じことを確認する。
// dyn での利用は目指さない(Renderer は GAT を持つのでオブジェクト安全ではない)。静的ディスパッチに限る。
pub(crate) trait EffectRenderer: Renderer {
    type Ops<'a, 'f, 'b>: EffectOps<Tex = Self::TextureId, Error = Self::Error>
    where Self: 'f, 'b: 'f, 'f: 'a;                 // Self: 'f は Frame GAT の要求(rust-lang/rust#87479)
    fn effects<'a, 'f, 'b>(frame: &'a mut Self::Frame<'f, 'b>) -> Self::Ops<'a, 'f, 'b> where 'b: 'f;
}
pub(crate) trait EffectOps {
    type Tex; type Error;
    /// 実体ではなく、finish() で解決される論理ハンドル。UserDataMap に RefCell<Option<Backdrop>> で保持するため 'static
    type Backdrop: Clone + 'static;
    fn draw_surface(&mut self, t: &Self::Tex, d: &SurfaceDraw, damage: &[Rect<i32, Physical>]) -> Result<(), Self::Error>; // 色記述付きの変換 + アフィン + 角丸 + α
    fn draw_patch(&mut self, t: &Self::Tex, ctrl: &[[f32; 2]; 16], d: &SurfaceDraw, damage: &[Rect<i32, Physical>]) -> Result<(), Self::Error>;
    fn draw_sdf(&mut self, s: &SdfShape, damage: &[Rect<i32, Physical>]) -> Result<(), Self::Error>;
    /// Smithay の capture_framebuffer から呼ぶ。描画の分割点を作り、背景のブラーを予約する
    fn capture_backdrop(&mut self, region: Rect<i32, Physical>, plan: &BlurPlan) -> Result<Self::Backdrop, Self::Error>;
    /// Smithay の draw から呼ぶ
    fn draw_backdrop(&mut self, b: &Self::Backdrop, dst: Rect<i32, Physical>, clip: &RoundedClip, damage: &[Rect<i32, Physical>]) -> Result<(), Self::Error>;
}
// 要素側: impl<R: EffectRenderer> RenderElement<R> for BlurElement { fn draw(..) { R::effects(frame).draw_backdrop(..) } }

// ---- koke-timing ----
pub enum SchedAction { ArmTimer { at: MonoTime }, RenderNow { target: MonoTime }, SendFrameCallbacks, SignalBarriers { target: MonoTime } }
impl RepaintScheduler {
    pub fn on_damage(&mut self, now: MonoTime) -> SmallVec<[SchedAction; 2]>;
    pub fn on_vblank(&mut self, presented: MonoTime, seq: u64) -> SmallVec<[SchedAction; 4]>;
    pub fn on_timer(&mut self, now: MonoTime) -> SmallVec<[SchedAction; 2]>;
}

// ---- policy(kokewm-core 内)----
/// 契約は C# との通信と同じ形にする(§6.11、2026-09-30)。要求には連番を付け、応答には期限がある。
/// FloatingPolicy はこの契約をプロセス内で実装し、その場で応答する特別な場合として扱う。
/// (具体的な型は M2 の計画で決める。以下は v0.3 の素描で、応答を待つ形に置き換える予定)
pub(crate) trait WmPolicy {
    fn manage(&mut self, world: &World<'_>, events: &[Event]) -> Vec<Command>;
    fn render(&mut self, world: &World<'_>) -> Vec<Command> { Vec::new() }
}
// Event / World / Command は自前の DTO(PolicyWindowId、自前の Rect、UI の木の差分、EffectRequest)。
// コマンドはすべて検証する(未知の ID は無視、矩形はクランプ、フォーカス先はマップ済みに限る)

// ---- capture ----
pub(crate) trait FrameSink {                    // PipeWire ストリーム / ext-image-copy セッション / 1 回きりのスクショ
    fn constraints(&self) -> SinkConstraints;
    fn try_acquire(&mut self) -> Option<SinkBuffer>;  // バッファはシンクが所有する。None なら missed を計上
    /// fd が readable になったら描画順に queue する。停止中・再ネゴシエーション中・受け手の詰まりはエラーで返す
    fn submit(&mut self, id: BufferId, info: FrameInfo, ready: OwnedFd) -> Result<(), SinkSubmitError>;
}
pub(crate) trait SourceRenderer {               // アプリ層が実装する(シーンを知っているのはアプリ層だけ)
    type Target;
    fn render(&mut self, src: SourceId, target: &mut Self::Target, o: CaptureOpts) -> Result<Rendered, CaptureError>;
}

// ---- output ----
/// 1 出力へのフレーム提示(v0.3: DrmCompositor の形をなぞる PresentTarget をやめ、ドメインの操作にした)。
/// 実装は DRM 版、X11 版、headless 版(vblank を ManualClock で合成)の 3 つ。
/// Smithay の RenderElement 型は DRM アダプタとアプリの合成層に閉じ込め、この契約には出さない。
pub(crate) struct PresentRequest<'a> {
    pub output: OutputId,
    pub scene: &'a SceneSnapshot,                   // 要素列の元になるデータ(VisualState、レイヤ、カーソル)
    pub color: &'a OutputColorPlan,
    pub capture: Option<CaptureRequest<'a>>,       // ダメージがなければ capture-only の submit になる
    pub planes: PlanePolicy,
}
pub(crate) trait OutputPresenter {
    fn present(&mut self, req: PresentRequest<'_>) -> Result<PresentTicket, PresentError>;
    fn presented(&mut self, ev: VblankEvent) -> Result<PresentedInfo, PresentError>;
}
// PresentError: NonExportableRenderFence / FramesInFlightExceeded / SwapchainExhausted / SubmitFailed / DeviceLost / Kms(..)

// ---- vk_smithay(アダプタ内部)----
/// render_frame の前に作り、Smithay の Renderer / Bind<Dmabuf> を委譲実装する出力単位の view
pub(crate) struct OutputFramePlan<'a> { pub output: OutputId, pub color: &'a OutputColorPlan, pub capture: Option<CaptureEncode<'a>> }
pub(crate) struct OutputRenderer<'a> { renderer: &'a mut VkRenderer, plan: OutputFramePlan<'a> }
impl VkRenderer { pub(crate) fn for_output<'a>(&'a mut self, plan: OutputFramePlan<'a>) -> OutputRenderer<'a>; }
impl OutputRenderer<'_> { pub(crate) fn take_capture_result(&mut self) -> Option<CaptureResult>; }
// 使い方: let mut r = vk.for_output(plan);
//         let elems = build_elements(&mut r, req.scene);   // 要素は OutputRenderer<'_> 型で作る(vk は r が生きている間借用中)
//         compositor.render_frame(&mut r, &elems, clear, flags)?; let cap = r.take_capture_result();

/// 出力設定の検証(atomic TEST_ONLY)と適用
pub(crate) trait OutputConfigurator {
    fn connectors(&self) -> Vec<ConnectorInfo>;
    fn test(&mut self, cfg: &OutputsConfig) -> Result<(), ConfigError>;
    fn apply(&mut self, cfg: &OutputsConfig) -> Result<(), ConfigError>;
}

// ---- ime ----
impl Relay { pub(crate) fn handle(&mut self, ev: RelayEvent) -> SmallVec<[RelayAction; 8]>; } // 出力は RelayAction だけ
pub(crate) fn place_ime_popup(cursor: Rect<i32, Global>, popup: Size<i32, Global>, outs: &[OutputGeom]) -> Option<Placement>;
// InputMethodPort は protocols 側のシェルの内部実装にする。im-v1 への差し替えもシェル側で行う
```

- エラー型は各ライブラリ crate と `kokewm-core` の各モジュールで `thiserror` を使って定義する。`anyhow` は `main.rs` と app の最上位だけで使う。
- 可視性は既定で `pub(crate)` とし、`pub` は上の素描に出てくるものだけにする。
- `clippy.toml` の `disallowed_methods` で、`std::time::Instant::now` と `smithay::utils::Clock::now` を禁止する。これを呼んでよいのは、app 層の Clock 実装 1 か所だけ。

### 5.4 アプリ層に置くもの
- 設定ファイルの形式、キーバインド、ウィンドウルール、エフェクトのプリセット
- 特権クライアントの判定、グローバルのフィルタ
- プロセスの起動と監督、portals.conf の配布、環境変数の import
- `WindowRegistry<P>` のペイロードとして、Smithay の Window を入れること。これで削除の入口が 1 つになる。WlSurface と WindowId の対応表を別に持たない
- `ClientResources`: クライアント単位の map を集約したもの。`purge_client` を唯一の削除トリガにする
- VRR の判定規則(全画面、ルール一致、content-type)、EDID をキーにした出力プロファイル
- ポリシーの選択、IPC サーバ(台帳、キャプチャのカウンタ、プールの統計)

### 5.5 1 フレームのデータの流れ(出力 1 つ)
1. `koke-timing` が `RenderNow{target}` を出す。
2. `fx` が `step(target)` を呼ぶ(単調で、過去の時刻なら何もしない)。続けて `sample(target)` で各ウィンドウの `VisualState` を得る。
3. `elements` が要素列の元データ(`SceneSnapshot`)を作る。Smithay の要素列そのものは、手順 4 で `OutputRenderer` を得た後に `&mut OutputRenderer` を使って作る(`render_frame` が `E: RenderElement<OutputRenderer<'_>>` を要求するため)。並びは前面から順に: カーソル → overlay レイヤ → IME ポップアップ → ウィンドウ(装飾、ブラー、サーフェス) → bottom レイヤ → 背景。
4. `OutputPresenter::present` の中で次を行う(v0.3)。
   - その出力の `OutputFramePlan`(色計画、キャプチャの期限が来ていれば encode 要求)を作り、`VkRenderer::for_output(plan)` で `OutputRenderer` を得る。続けて、`&mut OutputRenderer` で要素列を作る。
   - `DrmCompositor::render_frame(&mut output_renderer, ...)` を呼ぶ。Smithay が内部で `Bind<Dmabuf>` → `render` → 要素の描画 → `finish()` まで呼ぶ。アダプタは DrawOp を記録し、`finish()` でシーン描画・スキャンアウトへの encode・キャプチャへの encode(HDR 出力なら SDR へのトーンマップ版)を 1 本のコマンドバッファにまとめて 1 回だけ submit し、`SyncPoint(sync_file)` を返す。
   - `needs_sync()` が true なら提示せず `PresentError` を返す(§3.2)。
   - `queue_frame` を IN_FENCE 付きで呼ぶ。`take_capture_result()` でキャプチャの結果を回収する。
   - ダメージがなく Smithay が Frame を作らなかった場合、キャプチャの期限が来ていれば、永続シーンバッファからの capture-only submit を別に行う。
5. vblank が来たら、presentation feedback、frame callback、fifo / commit-timing のバリア signal を行う。
6. fence の fd が readable になったら、retire、プールの `maintain`、キャプチャバッファの queue を行う。

ウィンドウソースのキャプチャは、独立したスケジューラが別のタイミングでオフスクリーンに描く(§6.5)。

---

## 6. 要件ごとの設計

### 6.1 IME(fcitx5 + mozc)

**方針**
- 自前の `ime::Relay` を作る。Wayland の型を持たず、イベントを受けて `RelayAction` を返すだけの純粋な状態機械にする。
- `protocols` の薄いシェルが、アクションをプロトコルに適用する。`InputMethodPort` はシェル内部の実装詳細にする。
- 最初のバックエンドは input-method-v2。

**Smithay の IME モジュールを使わない理由**【事実】
- 新しい IM ではなく、既存の IM に `unavailable` を送ってしまう(`SU/src/wayland/input_method/input_method_handle.rs:57-68`)。
- commit、preedit、delete を double-buffer しない。古い serial の commit も捨てない。
- キーグラブが KeyboardGrab として実装されているので、ポップアップのグラブと共存できない。PR #2147 がこの問題を扱っている。
- キーマップの変更時に再送しない。4000 バイトの上限を検査しない。

**キーの経路**
1. libinput
2. `KeyboardHandle::input_from_source` のフィルタ(xkb の状態を更新する)
3. 合成器のショートカット。keyboard-shortcuts-inhibit を尊重する。
4. フォーカスとポップアップのグラブで宛先を決める。
5. `KeyRouter`: IM がグラブしていれば傍受して IM に送り、そうでなければクライアントへ forward する。
   - release は、対応する press を受け取った側へ送る。
   - グラブが終わったとき、または IM が死んだときは、合成した release を送る。
   - IM のグラブへは、キーマップ、モディファイア、repeat_info を KeyRouter が自分で送る。変更があったときも再送する。
6. IM の VK から来たキーは、Smithay の VK モジュールを通ってクライアントへ直接届く。IM 段もショートカットも通らない。
   - 既知のコスト: キーマップが全クライアントへ往復する。VK のキーは押下台帳を迂回する(§3.1)。
   - **M2 の判定テスト**:
     - (a) VK 経由のキーと物理キーを交互に入れたときの、キーマップイベントの回数
     - (b) VK で press した直後にフォーカスを移したとき、キーが押しっぱなしにならないか
     - (c) fcitx5 のレイアウト切替を含む、キーマップの churn
   - 失敗したら、ソフトフォークの候補 2 を当て、VK のキーも KeyRouter の台帳に通す。

**Relay の不変条件**
- IM は seat あたり 1 つだけ。2 つ目の IM には `unavailable` を返す。
- フォーカスを切り替えたときに送った done の serial より古い IM の commit は捨てる。
- IM が切断されたら、古い text-input に空の preedit と done を送る。
- 状態が変わっていなければ `done` を送らない。
- Chromium は enter より先に enable を送ってくることがある。これを許容する。

**ポップアップの配置**(純粋関数)
- カーソル矩形をグローバル論理座標に変換する。
- その矩形を含む出力を選ぶ。なければ最寄りの出力を選ぶ。
- xdg-positioner と同じ規則(flip-y、slide-x)で、出力の使用可能領域に収める。
- 物理格子にスナップする。
- 最初の configure より前に、`wl_surface.enter` と fractional scale を送る。
- ポップアップは最前面の層に置き、wobbly や開閉のアニメーションで変形させない。

**起動と環境**
- 【決定】対応する IM は当面 fcitx5 だけ。ibus は対象外。
- kokeWM が fcitx5 を起動し、特権 `WAYLAND_SOCKET` を渡す。input-method と VK のグローバルは、そのクライアントにだけ見せる。
- ユーザーが `fcitx5 -r` などで直接再起動すると、新しいプロセスは特権ソケットを持たず、IM が使えなくなる。そのため `kokectl ime restart` を用意し、スーパーバイザ経由で再起動させる。このシナリオをテストする。
- 環境変数: `XMODIFIERS=@im=fcitx`、`QT_IM_MODULES="wayland;fcitx"`。`GTK_IM_MODULE` は設定しない。
- xwayland-satellite の DISPLAY を、fcitx5 より先に用意する。

**クライアントの状況**【事実】
- Chromium は **137(stable は 2025-05)以降**、text-input-v3 がフラグなしで既定になった。
  - 変更は e48954bd(2025-04-10)で、最初に含まれたのは 137.0.7121.0。
  - `--enable-wayland-ime` / `--disable-wayland-ime` を明示すると、そちらが優先される。`--wayland-text-input-version=1` を付けると v1 が選ばれる。
- Electron は ≥37 ならフラグ不要。34–36 は `--enable-wayland-ime --wayland-text-input-version=3` を付けるか、XWayland で動かす。

| プロトコル | 優先度 | Smithay |
|---|---|---|
| zwp_text_input_v3(manager v1) | P0 | あるが使わない。自前のシェルで実装 |
| zwp_input_method_v2 + input_popup + keyboard_grab | P0 | 不具合があるので自前(バインディングは wayland-protocols-misc) |
| zwp_virtual_keyboard_v1 | P0 | Smithay のものを IM 専用にフィルタして使う(条件付き) |
| wp_fractional_scale / viewporter | P0 | 提供あり |
| wlr-foreign-toplevel-management(fcitx5 のアプリ別状態) | P1 | 未実装。自前 |
| ext-background-effect(ポップアップのブラー) | P1 | 提供あり |
| text-input-v3 v2、im-v1 バックエンド、SimpleIm | P2 | 未実装 |

**リスク**
- ユーザーは今、Wayfire で input-method-v1 を使っている。v2 の挙動(repeat、modifier の復元)は M2 で判定する。問題があれば、シェルの側に im-v1 のバックエンドを足す。
- fcitx5 5.1.22 が、フィルタ方式のグラブで問題なく動くかは(未検証)。プロトコル上はグラブの実装方式の違いは見えない。フェイクの IM で、グラブ時に届く keymap、repeat_info、modifiers を記録するトレーステストで確かめる。
- fcitx5 は、有効化のたびに VK を作り直し、表示のたびにポップアップのサーフェスを作り直す。リークテストの対象にする。
- IM がハングしたときのために、IM 段より前で処理する緊急バイパスキーと再起動キーを用意する。

### 6.2 ウィンドウアニメーションとブラー

**時間(二層)**
- 状態を持つシミュレーション(wobbly、アニメーションの完了判定、ghost の解放判定)は、単調な sim clock だけで進める。
  - 各出力の描画は `step(自分の target)` を呼ぶ。過去の時刻なら何もしない。
  - そのあと `sample(target)` で状態を読む。sample は保持しているグリッド状態を補間する純関数なので、出力をサンプルする順序に結果が依存しない。
- 純粋な曲線(ばね、ベジエ)は、出力ごとの目標提示時刻でそのままサンプルする。
- 途中で目標が変わったら、値と速度の連続性を保って retarget する。ベジエは導関数で速度を補う。

**VisualState から要素への変換規則**
1. 恒等変換の VisualState からは、素のサーフェス要素を出す(`Kind::ScanoutCandidate`)。
2. アフィン変換、α、角丸は、描画パラメータとして表現する。
3. 分離バッファ(ウィンドウ単位のオフスクリーン)を使うのは例外的な場合だけ。例: 複数サーフェスを持つウィンドウの wobbly、グループ単位の不透明度、閉じるときのスナップショット、カスタムシェーダ。
   - 分離バッファは (ウィンドウ, スケール) ごとに最大 1 枚とし、プールから借りる。

**閉じかけウィンドウ(ghost)の所有**
- `ClosingWindow { snapshot: Lease, anim }` を、fx の 1 つのコレクションだけが所有する。
- アニメーションが完了し、かつ全出力で最後のフレームが提示されたら、まとめて Drop する。
- fx の map は、`on_window_removed(id) -> Option<ClosingSeed>` で明示的に掃除する。

**ブラー**
- **既定は xray**: 出力とレンダーターゲットごとに、背景層と bottom 層をブラーしたキャッシュを持つ。その層のダメージトラッカーがダメージを報告したときだけ、ブラーをやり直す。
- **live は opt-in**: framebuffer-effect の要素として実装する。サンプリングは矩形の内側だけで行い、端は clamp-to-edge にする。DrmCompositor は framebuffer-effect の要素をプレーンに載せない(`SU/src/backend/drm/compositor/mod.rs:2845-2847`)。
- **所有は二層にする**:
  - キャプチャした背景(Backdrop)は、次のフレーム以降も使うので、Smithay のダメージトラッカー内の `effects_cache: HashMap<Id, UserDataMap>` に置く必要がある。要素 Id が消えると retain で消える(`SU/src/backend/renderer/damage/mod.rs:185, 827-829, 936-941`)。
  - そこで、Backdrop は `finish()` で実体に解決される論理ハンドル(`Clone + 'static`)にし、解決先の中間画像(プールの Lease)を Smithay のエフェクトキャッシュ側のエントリが保持する。`UserDataMap` は `&T` しか返さないので、エントリは `RefCell<Option<Backdrop>>` にする。**寿命は Smithay が決め、再利用・予算・遅延解放はプールが受け持つ。** finish されずに Drop された Frame で作ったハンドルは無効にし、次のフレームを全面ダメージにする(§3.2)。
  - 台帳では EffectCache カテゴリとして数える。
  - churn テスト: 要素 Id が消えたら、キャッシュのバイト数が 0 に戻ること。
- **プレーン方針の不変条件**:
  - DrmCompositor は underlay プレーンに対応している(`SU/src/backend/drm/compositor/mod.rs:33-44`)。
  - framebuffer-effect の要素と重なる要素は underlay にしない。underlay にすると、ブラーが穴(透明)をキャプチャしてしまう。
  - i915 ではプライマリが最下層なので現状は起きないが、不変条件として明記し、テストで固定する。
- **アルゴリズム**:
  - Dual Kawase を、ミップチェーン付きの画像 1 枚で行う。各レベルのサイズは固定になる。
  - 形式は **RGBA16F**。最初のパスから半解像度にする。
- **見た目**: 角丸は SDF、影は erf の閉形式で描く。

**メモリ**
- 中間バッファはすべて `SizeClassPool`(GPU 画像用の `PoolAllocator` 実装)から借りる。
  - サイズを量子化する: 64px 単位、1024px を超えたらもっと粗く。
  - 使われなくなって 2 秒経ったら追い出す(判定は時刻だけで行う)。
  - 予算は min(設定値, memory_budget の一定割合)。
  - 解放は timeline 上の完了時点まで遅延する。
- 出力キャプチャはシーンバッファから encode するので、エフェクトキャッシュが二重にならない。ウィンドウキャプチャのトラッカーが持つキャッシュは、予算に数える。

| プロトコル | 優先度 | Smithay |
|---|---|---|
| ext-background-effect-v1 | P1 | 提供あり(master) |
| org_kde_kwin_blur | P1 | 未実装。自前 |
| wlr-layer-shell | P0 | 提供あり |
| wp-alpha-modifier | P2 | 提供あり |

**リスク**
- 分割描画の Vulkan 実装(M1b で検証する)。
- エフェクト要素の Id が重複すると、毎フレーム再キャプチャになる。出力とターゲットごとに Id の名前空間を分ける。
- 恒等状態から誤ってシェーダ要素を出すと、直接スキャンアウトが失われる。テストで固定する。

### 6.3 Wiggle(wobbly)
- **物理**:
  - Compiz 由来の wobbly.c の 4×4 ばね格子を移植する(元コードは Novell の HPND 系許諾。元のライセンス表記と出典をファイルに残す。§2.6)。
  - **1/240 秒の大域グリッド**で積分する。step の境界を時刻の原点からのグリッドに揃えるので、`step(100); step(110)` と `step(110)` の結果が一致する。
  - 1 回の呼び出しで回すステップ数に上限を付ける。suspend の後に暴走しないようにするためである。
  - つかむ(`grab`)、引っ張る(`drag_to`)、離す(`release`)の API を持つ。クライアントがリサイズしたら初期化し直す。
- **静止判定**:
  - `is_settled()`(全制御点の変位 ≤ 0.25 物理 px、かつ速度 ≤ 1 px/s)になったら、状態を正確な恒等変換に置き換え、位置をスナップ済みの値にする。
  - これをしないと、スケール 1.25 / 1.75 などでサブピクセルの残差が残る。そうなると恒久的にバイリニアでサンプリングされて文字がにじみ、直接スキャンアウトにも戻らない。
  - proptest で、全スケール(n/120)について、release の後に有限時間で恒等変換に戻ることを検査する。
- **描画**:
  - 双三次ベジエパッチを頂点シェーダで評価する。インデックス格子は全ウィンドウ共通で静的に持ち、制御点 16 個を push constant で渡す。
  - 単一サーフェスのウィンドウはクライアントのテクスチャを直接サンプルする。複数サーフェスのウィンドウは、分離バッファにまとめてから描く。
- **ダメージ**: メッシュの外接矩形の、前回分と今回分の和をダメージにする。
- **ブラーとの関係**: v1 では wobbly 中はブラーを止める。
- **範囲**: v1 はドラッグ中だけ。

### 6.4 xdg-desktop-portal

**【決定】段階1(M3)で v1 を完了とする。** Mutter 互換の D-Bus(GNOME の非公開 API)を zbus スレッドで提供し、xdg-desktop-portal-gnome(xdp-gnome)を流用する。インターフェースは Mutter / xdp-gnome の公開されている定義を仕様として参照し、niri の実装コードは流用しない(§2.6)。

- 実装するサービス:
  - `org.gnome.Mutter.ScreenCast`(API v4)
  - `org.gnome.Shell.Introspect`
  - `Mutter.DisplayConfig`
  - `Mutter.ServiceChannel`
  - `org.gnome.Shell.Screenshot`
  - `org.freedesktop.ScreenSaver`
- **起動順序**:
  - xdp-gnome は、`org.gnome.Mutter.ScreenCast` の名前があるときだけ ScreenCast を公開する。
  - そのため、ポータルが D-Bus 起動されるより前に、名前を取得しておく。間に合わなかった場合は xdp-gnome を再起動する。
- **restore token**:
  - xdp-gnome の restore token は、DisplayConfig が返すモニタの識別子に依存する。
  - DisplayConfig は EDID 由来の安定した ID(connector、vendor、product、serial)を返す。これを M3 の完了条件に入れる。
- xdp-gnome 49 は、niri で動いた実績がある【事実: niri discussion #3085】。50 以降でも動くかは(未検証: M3 で確認)。
- portals.conf:
```ini
[preferred]
default=gtk
org.freedesktop.impl.portal.ScreenCast=gnome
org.freedesktop.impl.portal.Screenshot=gnome
org.freedesktop.impl.portal.FileChooser=gtk
org.freedesktop.impl.portal.Secret=gnome-keyring
```
- 環境:
  - `XDG_CURRENT_DESKTOP=kokeWM` を設定し、ポータルが起動する前に、systemd --user と D-Bus の起動環境へ import する。
  - Zoom だけは起動時に個別に `XDG_CURRENT_DESKTOP=GNOME` を指定する。

**段階2(M7+。v1 の外)**
- GlobalShortcuts が必要になった時点で、そのインターフェースだけを持つ最小の `xdg-desktop-portal-kokewm` を作る。portals.conf では、そのインターフェースだけを振り分ける。
- RemoteDesktop と InputCapture は、EIS サーバ、権限 UI、入力注入の安全性まで含む、独立したプロジェクトとして扱う。

**不採用**
- xdp-wlr: pull 型で、止まる問題がある。ピッカーが外部コマンドになる。
- xdp-hyprland: Hyprland 専用。

### 6.5 フレーム落ちしない画面キャプチャ

**構成**
- エンジンは合成器の中に置き、push 型にする。
- シンクは PipeWire ストリーム、ext-image-copy のセッション、1 回きりのスクリーンショットの 3 種類。

**出力ソース(出力の再描画に相乗りする)**
- その出力にキャプチャが 1 つでもある間は、プレーン方針で、**プライマリとオーバーレイへの直接スキャンアウトを止める**。SDR 出力ではカーソルプレーンを許可する。
  - HDR 出力(既定でカーソルを合成する)や、カーソルプレーンに載らず合成に回った SDR のカーソルは、シーンバッファには描かず、スキャンアウトへの encode パスの後段で描く。これで FP16 シーンバッファには、どの出力でも常に画面全体(カーソルを除く)が入り、カーソルをメタデータで送るキャプチャに二重に写らない。カーソルだけの更新も、シーンの再描画なしに encode 範囲の再描画で済む。
- キャプチャは、`render_frame` の**前に** `OutputFramePlan` で要求した encode パスとして、出力フレームと同じ submit の中で作る。シーンバッファからキャプチャバッファへ書き込む(§3.2。`render_frame` の後から追加することはできない)。
  - SDR の出力なら SDR の encode、HDR の出力なら SDR へトーンマップする encode を使う。シーンを再描画する必要はない。
  - **ダメージがないフレームでは Smithay が Frame を作らない**ので、キャプチャの期限だけが来たときは、永続シーンバッファからの **capture-only submit** を別に行う。シーンが無効なら、次のシーン描画まで待つ。
  - キャプチャの encode 範囲は、そのキャプチャバッファの年齢以降のシーンダメージと、シンクが要求したダメージの和にする(`CaptureHistory`)。
- カーソルは、既定ではメタデータとして送る。埋め込みモードでは、カーソルの quad をキャプチャのパスで描く。
- 上限フレームレートの期限は、「間に合っている限り interval ずつ進め、遅れたら取り直す」(niri PR #4623 の教訓)。
- 出力が idle の間は、500ms ごとに最後のバッファを送り直す(Zoom 対策、niri #4587)。

**ウィンドウソース(独立したダメージ駆動)**
- ウィンドウのツリーをオフスクリーンに描く。スケールは、セッション開始時のウィンドウのスケールに固定する。これで、ウィンドウが別スケールの出力に移っても再ネゴシエーションが起きない。
- 隠れたウィンドウや最小化されたウィンドウも描く。ポップアップは既定で含める(設定で変えられる)。
- 専用のダメージトラッカーを持つ。そのエフェクトキャッシュは予算に数える。

**規則**
1. メインスレッドでは待たない。submit したら sync_file を calloop に登録し、readable になった時点で、描画した順番に queue する。
2. キャプチャバッファを再利用する前に、§3.2 の (b') の手順で、受け手が読み終わるのを GPU 上で待つ。
3. バッファはストリームあたり 4 本。RAII のプールで持ち、再ネゴシエーションや停止のときに解放する。
4. フォーマットネゴシエーションは PipeWire の DONT_FIXATE 手順に従う。
   - 提示する修飾子の順番は、4_TILED と LINEAR を CCS より先にする。
   - OBS や Chromium が DG2 の修飾子を受け付けるかは(未検証: M3)。
   - memfd の shm フォールバックを持つ。shm は 1 バッファにつき 1 回だけ mmap する。
   - どの経路で動いているかをログに出す。
5. メタデータ: Header の seq、VideoDamage、Cursor、VideoTransform。
6. インタラクティブなリサイズ中は、再ネゴシエーションを debounce する。

**「フレーム落ちなし」の計測**
- `missed_frames`、`late_frames`、ネゴシエーション経路、プールのバイト数、**キャプチャ中の出力側 missed vblank** を IPC で公開する。
- テストでは、非公開の PipeWire インスタンスに受け手を接続し、seq に抜けがないことを検証する(§7)。

| プロトコル / IF | 優先度 | 状況 |
|---|---|---|
| ext-image-capture-source-v1(output / toplevel) | P0 | Smithay master にあり |
| ext-image-copy-capture-v1 + カーソルセッション | P0 | Smithay master にあり |
| ext-foreign-toplevel-list-v1 | P0 | Smithay にあり |
| PipeWire(pipewire-rs 0.10) | P0 | 自前 |
| DMA_BUF IMPORT / EXPORT_SYNC_FILE | P0 | 自前(rustix の ioctl) |
| security-context によるグローバルのフィルタ | P1 | Smithay にあり |
| SPA_META_SyncTimeline | P2 | 型はある |
| wlr-screencopy | P2 | 必要なら自前 |

### 6.6 素直な HDR

**出力モード**
- `Sdr { depth }`: gamma 2.2、BT.709。
- `Hdr10 { sdr_white_nits, peak/min の上書き }`: PQ、BT.2020、XRGB2101010。
- **【決定】HDR のオン / オフは出力ごとの手動切り替えにする。** 切り替えは `kokectl output <name> hdr on|off` と設定ファイルで行い、EDID をキーにした出力プロファイルに保存して次回起動時に復元する。全画面の検出による自動切り替えは v1 ではやらない。
- SDR の明るさ(`sdr_white_nits`、既定 203)も出力ごとの設定にし、実行中に変えられるようにする。

**パイプライン**
- **CPU のリファレンス実装(`koke-color`)を仕様そのものにする**(v0.3)。シェーダは CPU 版と同じ結果になることをゴールデンテストで固定する。次を明文化する:
  - 符号付き gamma 2.2: `encode(x) = sign(x)·|x|^(1/2.2)`、`decode(x) = sign(x)·|x|^2.2`
  - NaN / Inf の扱い(0 に置き換える)、負値をどこまで保持するか、FP16 シーンの最大ヘッドルーム
  - 色域のクリッピングはシーン描画では行わず、encode パスで行う
  - アルファ: 元の伝達関数の領域で unpremultiply し(α=0 なら 0)、ブレンド空間へ変換してから premultiply し直す
  - `reference_white_nits` を変えたらシーンの epoch を進める(全面無効)
- Smithay 標準の `render_texture_from_to()` には、テクスチャの色記述が渡らない。そのため、色管理の対象になるサーフェスと、合成に含めるカーソルは、自前の要素(エフェクト拡張の `draw_surface`)で描く。
- サーフェスごとの変換はフラグメントシェーダで行う。
  - 伝達関数をデコードする → 3×3 行列でブレンド空間の primaries(BT.709)へ変換する → 輝度をスケールする → 符号付き gamma 2.2 で encode する。
  - タグのない SDR と「srgb」タグのコンテンツは、区分 sRGB ではなく純粋な gamma 2.2 でデコードする。
- 輝度の対応: `out = in × out_ref / content_ref`。
- トーンマップ: ピークの約 80% より上だけを、色相を保つ maxRGB のロールオフで圧縮する。
- encode パス: BT.709 → 出力 primaries の行列 → 輝度 → PQ または gamma 2.2。
- 直接スキャンアウトは、要素の色記述が出力と完全に一致するときだけ許す。HDR 出力ではオーバーレイを使わない。
- YUV:
  - NV12 / P010 の dmabuf を、VkSamplerYcbcrConversion で import する(M5)。
  - パイプラインの変種は、必要になったときに生成してキャッシュする。immutable sampler を push descriptor と併用できるかは(未検証)。
  - 対応するまでは、dmabuf feedback で YUV のフォーマットを広告しない。

**HDR 出力のカーソル**【事実: `SU/src/backend/drm/compositor/mod.rs:3290-3361, 4197-4223`、SP/drm_info.txt:1470-1492】
- DrmCompositor は、カーソル要素の Wayland / Memory ストレージを、pixman で ARGB8888 の GBM バッファへ色変換なしにコピーする。コピーするのは crop / scale / transform がない場合だけである。i915 のカーソルプレーンは、LINEAR の ARGB8888 しか受け付けない。
- **既定(v0.3): HDR 出力ではカーソルを合成に含める。** `ALLOW_CURSOR_PLANE_SCANOUT` を外し、カーソルは通常の要素として色変換付きで描く。正しさを保証できるのはこの方法だけである。
  - `SKIP_CURSOR_ONLY_UPDATES` はカーソルプレーンだけの更新にしか効かない(`SU/src/backend/drm/compositor/mod.rs:2378-2393`)。そのため VRR 中は、カーソルだけの再描画を最大 60Hz などに間引く(値は設定可能)。
- **実験的最適化(M1b で検証)**: カーソル画像(xcursor とクライアントのカーソルサーフェス)を PQ / BT.2020(SDR white 基準)に事前 encode した ARGB8888 の `MemoryRenderBuffer` にしてカーソルプレーンに載せる。
  - 数学的には正しくない: 半透明の縁は KMS が PQ のコード値空間でブレンドし、8bit の PQ 量子化も入る。
  - 不透明なカーソル、不透明な内側 + AA の縁、各 Scale120、回転した出力でゴールデンテストを行い、許容差を満たした場合だけ設定で有効にする。条件を満たさないときは必ず合成に戻す。
- テスト: HDR 出力のカーソル要素の Kind、ストレージ、色記述、FrameFlags を検査する(既定では合成経路になっていること)。

**コネクタの色状態(ライフサイクル)**
- `ConnectorColorState { colorspace, hdr_metadata, max_bpc }` を、出力ごとの「望ましい状態」として持つ。
- 全項目を書く場面。SDR の既定値(Colorspace=Default、HDR_OUTPUT_METADATA=0)も含めて書く:
  - 起動時。他の DRM マスタが HDR のまま残したコネクタを直すため。
  - 出力の有効化 / 再構成
  - セッションの再アクティブ化と、suspend からの復帰
  - ホットプラグ
  - 終了時。best effort で、通常の終了、SIGTERM、panic フックで行う。
- 書いた後に値を読み戻して確認する。
- **max bpc** は、出力を有効にするときに一度だけ設定する。シンクが HDR に対応していれば 10 にする。
  - これで HDR の切り替えが Colorspace とメタデータの変更だけになる。
  - SDR モードでもパイプの bpp が上がるなどの副作用が出うる(未検証: M1b で測定)。
- **HDR の切り替えは状態機械にする**(v0.3)。Smithay の atomic request には、任意のコネクタプロパティを同じ commit に足す公開フックがない(`SU/src/backend/drm/surface/atomic.rs:1641` 以降)。page flip が pending のまま別の atomic commit を送ると、EBUSY や順序の競合が起き、新しいフォーマットの FB と古い色状態が一時的に食い違う。手動切り替えなので**一瞬の暗転は許容**し、代わりに順序を厳密にする。
  ```text
  Active
    → StopScheduling            その出力の再描画スケジューラを止める
    → WaitForOutstandingFlip    pending / queued のフレームがなくなるまで(vblank イベントで進む。CPU では待たない)
    → PresentBlack              黒のフレームを 1 枚出す(古い形式の FB が新しい色状態で解釈されて一瞬ギラつくのを防ぐ)
    → ApplyConnectorColorState  ALLOW_MODESET なしの TEST_ONLY → 通れば commit。EINVAL なら ALLOW_MODESET 付きでやり直す
    → SetFormat                 DrmCompositor::set_format(allocator, XRGB2101010 / XRGB8888, modifiers)(SU/src/backend/drm/compositor/mod.rs:2780)
    → Invalidate                reset_buffer_ages()、SceneHistory を無効化、色計画の epoch を更新
    → PresentFullFrame          全面ダメージで最初のフレームを出す
    → Active
  ```
  - 失敗したら、フォーマット、HDR メタデータ、Colorspace、max bpc を**まとめて元に戻す**(ロールバック)。
  - HDR_OUTPUT_METADATA の blob は台帳で管理し、置き換えたら古い blob を破棄する。
  - 状態機械は `output` モジュールの純粋な型にし、KMS の操作は `OutputConfigurator` 越しに行う。フェイクを使って各遷移と失敗時のロールバックをテストする。
  - ApplyConnectorColorState の同期 commit は、待ち禁止の唯一の例外として許す(まれな操作)。
  - A770 で暗転が本当に必要か(fastset で済むか)は、**M1a の実機スパイク**で早めに測る。
  - 一瞬の不整合も許せなくなったら、Smithay に「追加の型付き atomic プロパティ」を差し込む小さなソフトフォークを当てる(§3.1 の候補)。
- メタデータは出力ごとに静的にする。EDID の HDR ブロックは libdisplay-info で読む。

**プロトコル**
- `protocols` に color-management-v1 v3 と color-representation-v1 を実装する。
  - バインディングは wayland-protocols 0.32.13 のものを使う。サーフェスごとの状態は `Cacheable` で持つ。
- **広告する伝達関数は、クライアントがバインドしたバージョンで変える。**
  - v1 でバインドしたクライアント: gamma22、srgb、ext_linear、st2084_pq、bt1886。
  - v2 以上: gamma22、compound_power_2_4、ext_linear、st2084_pq、bt1886。
  - srgb と ext_srgb は v2 で非推奨になり、「バインドされたバージョンで非推奨のものを広告してはならない」と定められている(R/wayland-protocols/staging/color-management/color-management-v1.xml:330, 340, 391, 551-559)。
  - features と intents にも同じ規則を適用する。単体テストで固定する。
  - gamescope がどのバージョンでバインドし、srgb を要求するかは(未検証: M5)。
- features: parametric、set_primaries、set_luminances、mastering、windows_scrgb、windows_bt2100。レンダリングインテントは perceptual のみ。
- 仕様の検証は、厳しくしすぎず、緩めもしない。Proton の不正なメタデータは、ログで追えるようにする。

**v1 でやらないこと**
- ICC、KMS / CRTC の LUT、HLG、ナイトライト、動的メタデータ、クライアントのメタデータの素通し。

**リスク**
- EDID の値が誤っていることがある。上書き設定を用意する。
- 他の DRM マスタの残骸。上のライフサイクルで対処する。
- wayland-rs #949。pure Rust のバックエンドを使う。
- 色状態を変えた後は、全面ダメージにする必要がある。

### 6.7 メモリリーク対策

**設計規則**
1. **kokeWM のドメインレコードは、レジストリが唯一の所有者になる。**
   - WlSurface や Output などのプロトコルオブジェクトは、wayland-server と Smithay が参照カウントで所有する。
   - `WindowRegistry<P>` はペイロードについてジェネリックにし、app 層は Smithay の Window を同じスロットに入れる。これで削除の入口が 1 つになる。
   - Surface や Client 単位の map は、app 層の `ClientResources` に集約し、`purge_client` を唯一の削除トリガにする。
   - プロトコルの user data とキャッシュには、ID か `Weak` / `WeakWindow` だけを置く。`UserDataMap` は追記専用なので、強参照を入れてはならない。
2. クライアントやプロトコルに由来するキーを持つ map には、名前の付いた削除トリガを必ず付ける。ハンドラは冪等にする。
3. GPU 資源は RAII のハンドルで持ち、解放は完了時点まで遅延させる。retire は GPU 完了とアイドルタイマで回す(§3.2)。画面が消えている間は frame callback を止める。DPMS off、VT 離脱、長時間表示されない出力では、シーンバッファとエフェクトのプールを trim する。提示されないまま置き換えられたバッファは、すぐに release する。
4. プールは `SizeClassPool` に統一する。エフェクトキャッシュの Lease も含めて台帳に数える。
5. fd は `OwnedFd` で持つ。
6. calloop の登録は `SourceGuard` で包む(`RegistrationToken` は Copy なので、Drop で解除されない)。
7. GPU コードのエラー経路は scope guard で守る。
8. ghost は fx が単独で所有する(§6.2)。

**台帳(Census)**
- 集計する項目: windows、surfaces、clients、outputs、gpu_images、カテゴリ別の gpu_bytes(EffectCache を含む)、retire キューの長さ、dmabuf の import 数、calloop のソース数、プールの統計、種類別の fd 数、KMS のプロパティ blob 数(HDR_OUTPUT_METADATA)。
- 台帳はインスタンスごとに持つ。本番でも `kokectl debug census` で出せるようにする。
- DRM の fdinfo も読む。i915 は local0 / system0、xe は vram0 / gtt という名前になる。`drm-client-id` で重複を除く。

**プロセス分離**
- xwayland-satellite、ポータル、将来のプラグインは外部プロセスに置く。

### 6.8 複数画面・混在スケーリング(と Xwayland)

**スケールと座標**
- スケールは `Scale120` で持ち、f64 では持たない。
  - 自動で選ぶスケールは、論理サイズが整数になるものに限る(Mutter と同じ規則)。
  - ユーザーは任意の n/120 を指定できるが、論理サイズが整数にならないときは警告する。
- 幾何型は `koke-geom` の自前の型を使う。Smithay の型への変換は L2 の 1 か所だけで行う。
- 出力の位置は i32 の Global 座標。ウィンドウの位置は f64 の Global 座標で持ち、モデルの中では丸めない。
  - 描画するとき、出力ごとに原点を出力ローカルの物理格子へスナップする。`snap` は物理座標(`Point<i32, Physical>`)を返す。
  - 矩形は辺ごとに丸める。
  - 枠線と隙間は最低 1px にする。
  - f64 の足し算の後は丸め直す。
- Smithay の `desktop::Space` は、ウィンドウの配置には使わない。

**【決定】スケールはハードコードしない(出力ごとに可変、実行中にも変更可能)**
- スケールは出力ごとの設定値であり、コードに定数として書かない。現在の環境(27M2V の 4K を 1.5)も設定値の 1 例にすぎない。
- 値の決まり方(優先順):
  1. 実行中の変更(`kokectl output <name> scale <値>`、M6 以降は wlr-output-management 経由の wdisplays / kanshi)
  2. EDID をキーにした出力プロファイル(設定ファイル。ホットリロード対応)
  3. プロファイルがない出力の自動選択(物理サイズと解像度からの DPI 推定。論理サイズが整数になる候補から選ぶ)
- 実行中の変更は M2 から入れる(設定のホットリロードと kokectl)。変更時にやること:
  - その出力に載っているサーフェスへ `preferred_buffer_scale` と fractional scale を送り直す
  - 出力の論理サイズと配置を再計算し、ウィンドウが到達不能な位置に残らないようクランプする
  - スケールをキーにしたキャッシュ(カーソル、デコレーション、エフェクトの中間バッファ)を削る。ウィンドウキャプチャのセッションは開始時のスケールを保つ(§6.5)
  - layer-shell のサーフェスを再 configure し、その出力を全面ダメージにする
- 変更の経路は 1 つにする: 設定・kokectl・output-management のどれから来ても、app 層で `OutputsConfig` を作り、`OutputConfigurator::test` → `apply` を通す。
- テスト: 実行中のスケール変更を繰り返す churn テスト(台帳が基準線に戻ること、出力間に隙間や重なりがないこと、全ウィンドウが到達可能なこと)。フィクスチャでは 1.0 / 1.25 / 1.5 / 1.75 / 2.0 と、論理サイズが整数にならない値も使う。

**スケールの選択**
- 2 画面にまたがるウィンドウは、表示面積が最大の出力のスケールを使う。切り替えにはヒステリシスを付ける(相手の面積が 1.5 倍を超えたら切り替える)。
- インタラクティブな移動の最中も一歩ごとに出力を選び直し(1.5 倍のヒステリシス)、変わればすぐスケールを送る(2026-10-07 のユーザーの決定。m2-plan 3 の 17)。
- ポップアップはルートに従う。レイヤーサーフェスは自分の出力に従う。カーソルと DnD は最大スケールを使う。
- クライアントには fractional scale と整数の ceil の両方を送る。1.0 未満にはしない。
- frame callback と VRR の基準にする出力は、スケールとは別の方針で選ぶ。

**スケールに依存するもの**
- カーソル: (形状, px サイズ) をキーにキャッシュし、使われているスケールの分だけを保持する。出力やスケールが変わったら削る。事前 encode カーソルの実験を有効にした場合は、HDR 出力の encode 済みカーソルも同じ規則で削る。
- エフェクト: パラメータは論理単位で持つ。wobbly のメッシュは Global 座標で持つ。

**Xwayland**
- xwayland-satellite を `XwaylandBridge` トレイトの裏に置き、最初の X 接続時に起動する。
- 混在 DPI では、satellite は最も小さいモニタの DPI を採用する【事実: README】。
- 必要になったら、Smithay の X11Wm + `client_scale` + XSETTINGS の方式に移る。

**出力管理**
- M6 で wlr-output-management v4 を実装する。`test` 要求では、実際に atomic TEST_ONLY を行う。
- 設定の正は、EDID をキーにした app 層のプロファイルにする。ホットプラグは debounce する。
- 出力が外れたら、そこにいたウィンドウを移し、出力が戻ったら元の位置に戻す。
- 将来の xx-fractional-scale-v2 に備え、サーフェスごとに「クライアント座標スケール」の置き場を用意しておく。

### 6.9 VRR とフレームスケジューリング

**スケジューラ**
- `RepaintScheduler` は純粋な状態機械にし、クロックを注入する。
- M2 の版:
  - vblank が来たら描画する。
  - 推定 vblank のタイマで、アイドル時も frame callback の周期を保つ。
  - 見えないサーフェスへの frame callback は約 1Hz に絞る。
- M5 の版:
  - 予測的に遅く描き始める。開始時刻は「予測 vblank − (推定 CPU + GPU 時間 + マージン)」。
  - GPU 時間は Vulkan の timestamp で測る。推定には、揺らぎを考慮した窓内の最大値を使う。
  - モード変更の後は履歴を捨てる。
- fifo のバリアと commit-timing は、そのサーフェスの主出力でだけ処理する。

**VRR の方針**(Off / OnDemand / Always。既定は OnDemand)
- VRR を有効にする判定は app 層で行う: 最前面が全画面、ルールに一致、content-type が game。
- 判定結果は `output` が debounce して反映する。
- カーソルだけの更新は `SKIP_CURSOR_ONLY_UPDATES` でスキップする。これはカーソルがカーソルプレーンにあるときだけ効く。HDR 出力では既定でカーソルを合成に含めるので効かず、カーソルだけの再描画を間引いて影響を抑える(§6.6)。事前 encode の実験が検証を通れば、HDR 出力でもスキップが効く。
- presentation-time の refresh には最小間隔を入れる。
- A770 で VRR が使えるのは、eDP と直結の DP SST だけ。HDMI、ドック、アクティブアダプタでは使えない。これはユーザー向けの文書に書く。LFC はない。

**tearing(P2)**
- PR #1948 と #1325 をソフトフォークに入れる。
- tearing 用のバッファは LINEAR / X / 4_TILED / RC_CCS に限る(RC_CCS_CC と MC_CCS は不可)。
- カーソルの更新は、別の同期コミットで送るか、カーソルを合成に含める。

| プロトコル | 優先度 | Smithay |
|---|---|---|
| wp_presentation | P0 | あり |
| wp_fifo_v1 / wp_commit_timing_v1 | P0 | あり(バリアの signal は合成器側) |
| wp_content_type_v1 | P1 | あり |
| wp_tearing_control_v1 + async flip | P2 | PR が未マージ |

### 6.10 Nice-to-have

**ウィンドウ単位のキャプチャ**: §6.5 で扱う。

**カスタマイズ可能なデコレーション**
- §6.11 の「UI の宣言」で行う: C# が UI の木と CSS のサブセットのスタイルを宣言し、合成器がレイアウト(taffy の flexbox)、描画、ヒットテスト、:hover、transition、ドラッグ領域を受け持つ。組み込みの既定のデコレーションも同じ UI の木で定義する。
- 描画は SDF とグリフアトラスで行い、(ウィンドウ, スケール) ごとにキャッシュする。キャッシュは、出力の削除、スケールの変更、unmap のときに追い出す。
- テキストのシェーピングには cosmic-text などを使う。ライセンスは要確認。
- SSD は、xdg-decoration と org_kde_kwin_server_decoration の両方でネゴシエーションする。libadwaita のアプリは CSD のままになる。

**タスクバー**
- layer-shell の別プロセスにする。当初は Waybar の `wlr/taskbar` と `ext/workspaces` を使う。
- wlr-foreign-toplevel-management と ext-workspace は自前で実装する。

**スタートメニュー**
- layer-shell のクライアントにする。当初は fuzzel / walker を使う。
- 検索欄で IME を使えるように、キーボードフォーカスを layer サーフェスに移し、text-input の enter をそれに追従させる。テストする。

**特権グローバル**
- toplevel の管理、キャプチャ、workspace、IM、VK のグローバルは、特権クライアントだけに見せる。

### 6.11 ウィンドウ管理のポリシーを C# で書く(理想形。2026-09-30 ユーザー決定)

**目標**: 合成器は Rust で書き、ウィンドウ管理のポリシーの大半を C# で書けるようにする。これを理想形とし、組み込みの Rust の `FloatingPolicy` は、C# が使えないときの代わりにする。

**分担**
| C#(ポリシー) | Rust(合成器) |
|---|---|
| 配置、フォーカス、重なり順、ワークスペース、レイアウト、ウィンドウのルール | 描画、エフェクトの実行 |
| キーバインドの動作(どのキーで何をするかの宣言と、その処理) | 入力の振り分け(キーの照合、ポインタのグラブ、ドラッグの追従を含む) |
| デコレーションなどの UI の宣言(下の「UI の宣言」) | UI のレイアウト、描画、ヒットテスト、:hover、transition、ドラッグ領域 |
| アニメーションのきっかけ | アニメーションの実行(毎フレーム) |
| | IME、プロトコル、資源管理、C# からの命令の検査 |

**プロセスと接続**
- C# は別プロセスで動かし、Unix ソケットでつなぐ。インプロセスの .NET は採らない(未処理の例外でセッションが落ちる、ランタイムをアンロードできない、GC の停止がメインスレッドに乗る)。
- 合成器の機能は、**検査付きの命令**として C# から使えるようにする。命令はすべて合成器が検査する(未知の ID は無視、矩形はクランプ、フォーカス先はマップ済みに限るなど)。ポリシーのバグが合成器の状態を壊さないようにするためである。
- 毎フレーム動くもの(アニメーション、ドラッグの追従、hover、transition)は、C# からは**宣言だけ**を送り、実行は合成器が行う。C# は毎フレームの処理に関わらない。
- **期限と切り替え**: C# が落ちるか、要求に期限内に応答しなければ、合成器は組み込みの `FloatingPolicy` に自動で切り替える。C# が復帰したら、全状態を送り直して C# に戻す。
  - 切り替えで画面が乱れないよう、`FloatingPolicy` はその時点の状態(位置、大きさ、重なり順、フォーカス、ワークスペース)を**並べ替えずにそのまま引き継ぐ**。新しいウィンドウだけを既定の規則で置く。v0.3 で「明示的な操作にする」としていた懸念(別のポリシーが途中から引き継ぐと一貫性が壊れる)は、この「引き継ぎ時に状態を変えない」規則で解消する。
  - C# が戻ったときは全状態のスナップショットを送り、並べ直すかどうかは C# が決める。
  - river も応答しない WM を `unresponsive` で切断する(R/river/protocol/river-window-management-v1.xml:118-119)。期限の長さは実測して決める。

**UI の宣言(デコレーションなど)**: C# が宣言し、合成器が描く
- C# は UI の木(箱、テキスト、ボタンとスタイル)の**差分**を送るだけにする。
- レイアウト(flexbox。taffy を想定)、描画、ヒットテスト、:hover、transition、ドラッグ領域は合成器の中で完結させる。C# に返すのは、意味のあるイベント(ボタンが押された、など)だけにする。
- スタイルは CSS のサブセットにする。HTML のエンジンは入れない。
- 組み込みの既定のデコレーションも、同じ UI の木として Rust 側で定義する(C# がないときにも同じ経路で描く)。
- 描画は Vulkan のレンダラで行う(角丸と影は SDF、テキストはグリフアトラス)。(ウィンドウ, スケール)ごとにキャッシュし、出力の削除、スケールの変更、unmap で追い出す。

**C# の API**
- SwiftUI の型にする: 状態 → 変更できない木 → 差分。
- 書き方はメソッドチェーンを主にし、record の初期化子(osu!framework 風)でも書けるようにする。
- osu!framework から取り込むのは、コンポーネントのクラス、Bindable 風の状態、transform の書き味だけ。毎フレームの `Update` と入力の override は取り込まない(毎フレームの処理と入力は合成器が持つため)。

**時期と、今から守ること**
- **時期(2026-09-30 ユーザー決定): M2 と同時に作る。** C# を最初から主のポリシーにし、M2 で契約、C# のホスト、ソケットの通信、C# の SDK、Rust の `FloatingPolicy`(切り替え先)をまとめて作る。M2 の規模は大きく増えるので、見積りは M2 の計画で立て直す。
- M2 で作るポリシーの契約は、**C# との通信と同じ形**にする。`FloatingPolicy` は、その契約をプロセス内で実装したものとして作る。契約の型は内部の型にせず、自前の DTO(Event、World のスナップショット、Command、PolicyWindowId、自前の Rect、UI の木の差分、EffectRequest)にする。
- 応答を待つ形(要求の連番、期限、再送)を最初から契約に入れる。同期の実装(FloatingPolicy)は、その場で応答する特別な場合として扱う。
- **wire の形式(2026-09-30 ユーザー決定): 長さの接頭辞付きの protobuf を Unix ソケットに流す。** Rust は prost、C# は Google.Protobuf。gRPC(tonic / hyper が重い)と MessagePack(版の管理が弱い)は採らない。フィールド番号とハンドシェイク(`protocol_version`)で版を管理し、内部の型を wire にしない。

**不採用**
- インプロセスの .NET、ネイティブの .so プラグイン、HTML エンジン、C# による毎フレームの処理。

---

## 7. テスト戦略

**L0: 純粋な単体テストと proptest**(ミリ秒単位、毎回実行)
- **koke-geom**:
  - `logical_len_to_px` を、全 n∈30..=480、全 v∈±16384 で網羅的に検査する。1.0 / 1.25 / 1.5 / 1.75 / 2.0 の対応表をゴールデンで固定する。
  - 負座標の丸め方向、transform 後のダメージ矩形。
  - 辺を丸めたときに隙間や重なりが出ないこと(隣接出力の間に 1px の隙間や重なりを作らないこと)、スナップの冪等性、出力配置が重ならず連結していること、ScaleSelector が振動しないこと。
- **koke-anim**:
  - ばねとベジエのゴールデン値、retarget での連続性。
  - wobbly の決定性、**step の順序を入れ替えても、sample の結果が同じになること**。
  - サブステップの上限、release の後に恒等変換へ戻ること(全スケール)。
- **koke-color**:
  - 伝達関数の往復(符号付き gamma 2.2 の負値を含む)、PQ の参照値、行列、トーンマップの単調性と色相保存。
  - NaN / Inf が 0 になること、色域クリッピングが encode パスでだけ起きること、α=0 の unpremultiply が 0 になること、unpremultiply → 変換 → premultiply の順序。
  - **BT.709 固定ブレンドで、SDR の半透明の結果が出力の色域に依存しないこと**。
- **koke-resource**:
  - プールの検査: 常に予算以下であること、アイドル後に 0 になること、完了前には解放しないこと、Lease の Drop が返却要求になること。
  - retire の再入が起きないこと。
- **koke-timing**: `ManualClock` と台本化した vblank で `SchedAction` を検査する。
- **ime**: Relay の表駆動シナリオと、KeyRouter の所有権を検査する。
- **wm / policy**: 操作列の proptest に `verify_invariants` を組み合わせる。

**L1: フェイクを使った契約テスト**
- **M0 の最初の 3 本**(v0.3。アニメーションより先に、レンダラ契約とダメージの正しさを固定する):
  ```rust
  #[test] fn effect_renderer_bound_compiles_for_recording_and_output_renderer() {} // 実物の Smithay の GAT に対して EffectRenderer が通ることを固定する
  #[test] fn framebuffer_effect_captures_before_effect_draw_and_only_on_damage() {} // 実物の OutputDamageTracker を使う
  proptest! {
      #[test] fn persistent_scene_plus_age_matches_full_redraw(changes in arbitrary_scene_changes(), ages in arbitrary_buffer_ages()) {
          // CPU ラスタで、部分的なシーン更新 + 部分的な encode の結果が、毎回全面を描き直した参照画像と一致すること
      }
  }
  ```
- アダプタの Fence が `Send + Sync` で、`is_exportable()` と `export()`(呼ぶたびに新しい fd)を満たすこと。`needs_sync()` が true のとき提示が失敗すること。
- `OutputRenderer` のスコープ中の `Bind<Dmabuf>` が、その出力のスキャンアウト先として扱われること。`finish()` がキャプチャの encode を同じ submit に含めること。ダメージがないときに capture-only の submit になること。
- シーンを全面無効にする各条件(§3.2)で、次のフレームが全面描画になること。
- HDR 切り替えの状態機械: 各遷移と、失敗時のロールバック(フェイクの `OutputConfigurator`)。
- ネストした FrameContext が、独立 submit ではなく外側の display list のパスとして記録されること。
- finish されずに Drop された Frame の扱い。
- retire キューが、完了点に達するまで解放しないこと。描画がなくても排出されること。
- import キャッシュ(memfd で作った偽の dmabuf)。
- **逆方向の implicit sync**: 未完了の fence を持つ偽の dmabuf で、submit の wait に入ることを確かめる。偽の dmabuf は、sw_sync か vgem と udmabuf で作る(未検証: 可用性)。
- dmabuf blocker: まだ準備できていない偽の dmabuf を commit すると、ブロックされること。
- color-management で広告する伝達関数が、バージョンに応じて変わること。
- `SourceGuard`、`purge_client`。

**L2: headless 統合テスト(`kokewm-core` の testkit)**(秒単位、コミットごと)
- フィクスチャ: 仮想出力 2 枚(スケールは引数で指定。既定の組み合わせは 1.5 と 1.0)、ManualClock、手動で進める CompletionSource、UnixStream のペアでつなぐテストクライアント、headless の `OutputPresenter`。
- `RecordingRenderer` の DrawOp を insta で比較する。
- リークの回帰テンプレート:
  ```rust
  let mut f = Fixture::headless().output("A", (2560,1440), 1.5).output("B", (1920,1080), 1.0);
  warm_up(&mut f); f.settle(); let base = f.census();
  for _ in 0..1000 { /* map、ランダムなサイズ、画面を跨ぐ移動、リサイズ連打、close または kill */ f.advance(ANIM); }
  f.settle(); assert_census_eq!(base, f.census());
  ```
  `settle()` の手順: アニメーションの完了 → 全出力の描画 → CompletionSource を最新まで進める → retire の排出 → `trim(Idle)`。
- テンプレートの変種:
  - ポップアップ、サブサーフェス
  - IME のフォーカス churn
  - **VK のキーマップ churn と、押しっぱなしのテスト**
  - **fcitx5 の再起動**
  - 出力の追加と削除
  - **セッションの再アクティブ化**(`OutputConfigurator` のフェイクで、色プロパティが再適用されることを記録して確かめる)
  - DPMS off 中にコミットし続けるクライアント
  - キャプチャの開始と停止
  - **要素 Id が消えたら、エフェクトキャッシュのバイト数が 0 に戻ること**
  - ghost の解放
- HDR 出力について、カーソル要素と FrameFlags を検査する(既定では合成経路)。
- キャプチャ: 非公開の PipeWire に受け手を接続し、seq に抜けがないこと、PTS が単調であること、500ms ごとに 1 フレーム以上届くことを確かめる。**出力キャプチャ中にプライマリのスキャンアウトが止まっていること**も確かめる。

**L3: 実 GPU テスト**(`--features gpu-tests`、A770 上でローカルと夜間)
- ゴールデン画像との許容差比較。
- dmabuf の import テスト: LINEAR / 4_TILED / RC_CCS / RC_CCS_CC(2 プレーン)。
- 実 GPU での churn: `VK_EXT_device_memory_report`、fdinfo、fd の種類別ヒストグラムで検証する。
- validation layer(オブジェクトトラッカと同期検証)。
- **実機の KMS**:
  - HDR の切り替えで画面が消えるか(drm.debug で fastset を確認する)。
  - Wayfire との VT 往復の後に色状態が戻ること。
  - HDR 出力でのカーソルの見た目(合成経路。事前 encode の実験を有効にした場合はその許容差)。
  - 4K の FP16 シーンでの GPU 時間と帯域(timestamp で測る。4K の FP16 を毎フレーム全面で読み書きすると、144Hz で概算 19 GB/s になる)。

**L4: 適合性テスト**: wlcs_kokewm。

**L5: ソーク**
- 8–24 時間回す。最初の 1 時間を除いた最小二乗の傾きで判定する。
- 失敗の閾値: ヒープ > 1 MiB/h、GPU > 4 MiB/h、fd > 0/h。

**運用規則**
- テストランナーは cargo-nextest。
- テストでは壁時計を使わない(`disallowed_methods`)。グローバルな可変カウンタを使わない。
- CI では、L0 と L1 の crate の依存(`cargo tree`)と、許可した依存の辺を検査する。
- 新しい種類の資源を追加するときは、台帳の項目と churn テストを**先に**書く。
- 品質ゲートは `cargo test && cargo fmt --check && cargo clippy`。

---

## 8. マイルストーン

規模は集中作業の週数。括弧内はそのうちのレンダラ作業で、合計すると 16–24 週(§2.2 の 4–6 か月と一致)になる。各マイルストーンは、デモできることとテストが通ることを完了条件にする。

| M | 内容 | デモ / 完了条件 | 規模(うちレンダラ) |
|---|---|---|---|
| **M0 土台** | workspace(`kokewm-core` lib + 薄い bin `kokewm`)、GPL-3.0-or-later と SPDX、Smithay のピン、CI(test / fmt / clippy / cargo tree / 依存辺)、koke-geom、koke-time、エフェクト拡張トレイトのコンパイル契約テスト、RecordingRenderer、実物の OutputDamageTracker を使うダメージ / エフェクトのテスト、CPU ラスタによる永続シーン + buffer age の proptest、headless の xdg_toplevel ライフサイクル、最小の retire キューと台帳の骨格、docs/ と ADR。**koke-anim、プール、wobbly、ブラーの資源管理は M0 に入れない**(v0.3) | テストクライアントが xdg_toplevel をマップする。台帳が基準線に戻る。**`EffectRenderer` が実物の Smithay に対して RecordingRenderer と OutputRenderer の両方でコンパイルできる**。永続シーン + age の proptest が通る | 2–3 週(0–1) |
| **M1a レンダラ MVP** | **最初に 2–3 週の実機スパイクをゲートとして置く**: GBM の dmabuf を Vulkan に import → FP16 シーンに描画 → スキャンアウトの dmabuf へ encode → exportable な sync_fd → KMS の IN_FENCE 付きフリップ(HDR 切り替えで暗転が要るかもここで測る)。通ったら次の順で作る: koke-color の CPU リファレンスと規格ベクトル → 純粋なパスプランナ → timeline retire → Vulkan デバイス + 空の submit + sync_fd の export / import → オフスクリーンの FP16 シーン → SDR encode のゴールデンテスト → shm テクスチャ → LINEAR の dmabuf import とスキャンアウト → Smithay アダプタ(`OutputRenderer`、Frame、`Bind<Dmabuf>`、Fence の契約)→ TTY + DrmCompositor + IN_FENCE → dmabuf の implicit sync の blocker → 4_TILED → 最後に CCS_CC(2 プレーン) | TTY で foot、gtk4-demo、vkcube、weston-simple-dmabuf-feedback が表示される。IN_FENCE 付きのフリップ。needs_sync による提示失敗が 0。オフスクリーンのゴールデンテスト。validation の問題が 0。churn で台帳が基準線に戻る。Wayfire との VT 往復。4K FP16 の GPU 時間と帯域を測って記録する | 6–8 週(6–8) |
| **M1b 実機スパイク(判定ゲート)** | 分割描画の実証(背景反転)。HDR スパイク(PQ のテストパターン、有効化時の max bpc、HDR 切り替えの状態機械、set_format、合成カーソル、事前 encode カーソルの実験、VT 往復の後の再適用、HDR の残骸がある状態からの SDR 起動)。ブレンド空間の比較 | 実モニタに PQ のテストパターンとカーソルが正しく出る。HDR 切り替えの状態機械(黒フレームとロールバックを含む)が実機で動く(暗転の要否は M1a のスパイクで測定済み)。**レンダラ方式とブレンド空間を続行するか判定する** | 2–3 週(2–3) |
| **M2 日常運用ゲート** | 次の項目を含む(一覧は下に記す) | 下に記す | 9–12 週(1–2)。C# のポリシーを同時に作るため増える(M2 の計画で立て直す) |
| **M3 キャプチャ + ポータル段階1** | image-capture-source / copy-capture(output、toplevel、カーソル)、PipeWire プロデューサ、出力は相乗り・ウィンドウは独立のスケジューリング、キャプチャ用 encode の変種、読み手の fence を待つ処理、Mutter 互換 D-Bus(安定したモニタ ID)、portals.conf、スクリーンショット | OBS で 4K@60 を 10 分間 missed 0、同時に出力側の missed vblank も 0。Chromium の WebRTC でウィンドウ共有。restore token が効く。`grim -T` | 5–7 週(1–2) |
| **M4 エフェクト** | koke-anim と koke-resource::pool をここで作る。開閉・最小化・最大化のアニメーション、VisualState → 要素、`SizeClassPool`(GPU 画像)とエフェクトキャッシュの二層所有、角丸と影、xray / live ブラー(RGBA16F)、ext-background-effect と kde-blur、ghost、静止判定付きの wobbly | Wayfire と同等の見た目。プールのソークを通る。live ブラー中のキャプチャでも missed が 0。**ここで乗り換えを検討する** | 8–10 週(4–5) |
| **M5 HDR / 色管理 + VRR** | color-management v3(バージョンに応じた広告)、color-representation、トーンマップ、HDR 切り替えの UX、YUV の import、VRR の OnDemand、予測的なスケジューラ | mpv gpu-next、gamescope のネスト、Proton の Wayland ドライバで HDR が出る。Chromium は best effort。DP で VRR が動く。SDR 出力ではカーソルだけの更新でレートが跳ねない。HDR 出力ではカーソルだけの再描画が設定した上限以下に間引かれる(事前 encode カーソルの実験が検証を通った場合は SDR と同じ基準) | 6–8 週(2–3) |
| **M6 シェル連携** | wlr-foreign-toplevel-management、ext-workspace、wlr-output-management v4(実際の TEST_ONLY)、output-power、UI の木による既定のデコレーション、IPC のイベントストリーム、kokectl の拡充(イベント購読など) | Waybar のタスクバー、kanshi、fuzzel / walker が動く | 3–5 週(0) |
| **M7+ 将来** | 自前ポータル(まず GlobalShortcuts だけ)、RemoteDesktop / InputCapture、自前のシェル、カスタムシェーダ、tearing、X11Wm、xx-fractional-scale-v2。(2026-12-10)遠隔入力(wayvnc に向けた仮想ポインタ)と Agent の Computer Use の API は M9 の候補: `docs/design/remote-input-and-agent-plan.md`、judgment-log 150 章の J-12543、J-12561。 | — | — |

**M2 日常運用ゲートの内容**(v0.1 の M2 と M3 を統合した)
- 基盤: udev / libseat / libinput。混在スケール。wm + 同期 FloatingPolicy。xdg-shell / layer-shell。簡易 SSD。cursor-shape と xcursor のスケール別キャッシュ(削る処理つき)。バインドと設定。xwayland-satellite。実行中のスケール変更(設定のホットリロードと `kokectl output <name> scale`。`OutputConfigurator::test` → `apply` の経路、§6.8)。最小の kokectl(`ime restart`、`output … scale`、`output … hdr`、`debug census`)。
- 描画・同期のプロトコル: fractional-scale、viewporter、presentation-time、単純なスケジューラ、fifo / commit-timing、dmabuf feedback、drm-syncobj、**drm-syncobj の acquire point の blocker**(dmabuf の implicit sync の blocker は M1a で実装済み)。
- その他のプロトコル: session-lock、idle-notify、idle-inhibit、keyboard-shortcuts-inhibit、**pointer-constraints、relative-pointer、pointer-gestures、primary-selection、data-control(ext と wlr)、xdg-activation、xdg-foreign-v2**、xdg-decoration と KDE decoration。
- 復帰: **VT 切替、suspend、ホットプラグ、DPMS からの復帰**。
- **C# のポリシー(2026-09-30 追加、§6.11)**: 通信と同じ形の契約、C# のホスト(別プロセスの起動と監督、期限、切り替えと全状態の再送)、長さ付き protobuf の通信、C# の SDK(SwiftUI 型の API)、Rust の `FloatingPolicy`、検査付きの命令。
- **IME 一式**: Relay、KeyRouter、配置、ti-v3 / im-v2 のシェル、VK のフィルタと判定テスト、fcitx5 の特権起動と再起動、環境変数。

**M2 の完了条件**
- GTK / Qt / Chromium / Firefox で日本語入力と再変換ができる。IME 有効中にポップアップメニューが動く。
- VK の判定テストを通る。通らなければソフトフォークを当てて通す。
- VT 切替、suspend、ホットプラグ、DPMS から 10 回復帰した後、台帳が基準線に戻る。
- クリップボードマネージャが動く。
- ネイティブの Wayland ゲームでマウスルックが動く。satellite 経由の X ゲームについては(未検証)。
- 2 画面の混在スケールで隙間がない。実行中のスケール変更を繰り返す churn テストで、台帳が基準線に戻り、出力間に隙間がなく、全ウィンドウが到達可能である。

**合計**
- M0–M6 で 41–56 週。
- 日常運用ゲート(M2 末)まで 19–26 週、乗り換え検討(M4 末)まで 32–43 週。

**並びの理由**
- 最も戻しにくい決定(レンダラ、色、同期、所有)を M1 に集めた。
- 日本語入力は日常運用の前提なので M2 に入れた。
- キャプチャはシーンバッファと encode の設計に依存し、日常的にも必要なので、エフェクトより前(M3)に置いた。

---

## 9. リスクと対策

| リスク | 影響 | 対策 |
|---|---|---|
| 一人では規模が大きすぎる | 高 | 各マイルストーンにレンダラ作業を明示的に配分した。M2 で日常運用を成立させ、Wayfire を併用する。Nice-to-have と自前ポータルは v1 から外した |
| Vulkan の正しさ(同期、CCS、修飾子、レイアウト遷移) | 高 | M1a で TTY を主にする。validation layer を常時有効にする。ゴールデンテスト。LINEAR / 4_TILED へのフォールバック |
| 共有 dmabuf の読み手を待たずに上書きする | 高 | §3.2 の (b') と契約テスト |
| 分割描画が DrmCompositor の前提と合わない | 中 | M1b で実証する。ダメなら当面 xray だけでしのぐ |
| Smithay アダプタの前提違い(`render_frame` 内で finish まで進む、swapchain が非公開など) | 高 | 出力単位の view で吸収する(§3.2)。M1a 冒頭の実機スパイクで早期に確かめる |
| 4K FP16 シーンの帯域(144Hz で概算 19 GB/s) | 中 | ダメージ範囲だけ描く。M1a で GPU 時間と帯域を測る。足りなければ SDR 出力では 2101010 のシーンを検討する |
| デバイスロスト、submit 失敗、frames-in-flight の超過 | 中 | `PresentError` の種類として定義する。デバイスロスト時はレンダラを作り直し、全シーンを無効にし、新しい ContextId でクライアントのバッファを再 import させる。この経路を早めにテストする |
| HDR 出力でカーソルが崩れる | 中 | 既定は合成(正しい色)。VRR 中はカーソルだけの再描画を間引く。事前 encode + カーソルプレーンは検証を通った場合だけの最適化。テストで固定 |
| 他の DRM マスタの色状態が残る / HDR 切り替えで画面が消える | 中 | 望ましい状態を毎回適用する。max bpc は有効化時に設定する。切り替えは黒フレーム + ロールバック付きの状態機械で行い、pending フリップと競合させない。暗転の要否は M1a 冒頭のスパイクで測定する |
| VK によるキーマップの往復と押しっぱなし | 中 | M2 の判定テスト。ソフトフォークの候補を用意済み |
| キャプチャの負荷で出力側がフレームを落とす | 中 | 出力は相乗りの encode(再描画しない)。完了条件に出力側の missed vblank を入れた |
| エフェクトキャッシュの所有が曖昧でリークする | 高 | 二層所有、EffectCache のカテゴリ、churn テスト |
| Smithay の API 変化 | 中 | 小刻みに rev を上げる。週次のカナリア |
| upstream の VulkanRenderer が別の設計で着地する | 中 | エフェクトはエフェクト拡張トレイトの裏に置く。6–12 か月後に再評価する |
| GNOME のプライベート API への依存 | 低 | 振り分けを変えるだけで外せる。restore token のモニタ ID を固定する |
| GPU メモリの増加 | 高 | 単一のプールと予算、台帳、ソーク、描画に依存しない retire |
| GPL コードの混入 | 高 | GPL プロジェクトはアイデアのみ参照する(§2.6)。移植したファイルには SPDX と出典を記録する |
| wayland-rs #949 | 低 | pure Rust のバックエンドを使う。fuzz する |

---

## 10. ユーザーに決めてほしいこと / ADR

**回答済み**(2026-09-28。§0 に反映)
- ライセンスとコードの出自 → GPL-3.0-or-later。GPL コードは流用せず、アイデアのみ
- ポータル → Mutter 互換 D-Bus を実装して xdp-gnome を流用
- HDR の運用 → 出力ごとの手動切り替え
- スケール → ハードコードせず可変(現在の 4K は 1.5)
- IME → fcitx5 のみ。起動・監督は kokeWM が行う(推奨どおり。異論なし)
- マイルストーンの順序 → §8 のとおり
- 開発ツール → 導入済み

**推奨のまま仮採用**(異論が出たら見直す)
- ブラーは xray が既定で live は opt-in、ブレンドは gamma 2.2、Wiggle は v1 ではドラッグ中だけ
- エフェクト用プールの予算は min(384 MiB, memory_budget の 10%)、2 秒のアイドルで追い出す。キャプチャはストリームあたり 4 バッファ

**未決**
- なし(M0 に着手可能)

ADR は `docs/adr/` に置く(一覧と未作成分は `docs/adr/README.md`)。m0-plan.md で番号を整理し直したので、次が現在の番号である。

M0 で書いた ADR:
- ADR-001 ライセンス(GPL-3.0-or-later)とコードの出自(GPL プロジェクトはアイデアのみ)
- ADR-002 Smithay の追従方針(ピン、更新の周期、ソフトフォークの条件)
- ADR-003 レンダラ境界(renderer 側のアクセサ `EffectRenderer`、出力単位の view、display list と 1 submit、待ち禁止)
- ADR-005 資源の数え方(Census と RAII の Tracked、基準線テスト)
- ADR-007 crate の切り出し基準と、許可する依存辺
- ADR-011 ダメージ履歴(buffer age の定義、シーン / スキャンアウト / キャプチャの分離、成功時だけの確定)
- ADR-012 座標空間と丸め(空間の型、Scale120、辺ごとの丸め、非整数の論理サイズ)

その機能を実装するマイルストーンで書く ADR:
- ADR-004 ブレンド空間(BT.709 固定、符号付き gamma 2.2、1.0 = reference white)(M1a / M1b)
- ADR-006 時間モデル(MonoTime、sim clock と sample)(M4)
- ADR-008 コネクタの色状態のライフサイクルと HDR 切り替えの状態機械(M1b)
- ADR-009 HDR 出力のカーソル(既定は合成、PQ 事前 encode + カーソルプレーンは検証を通った場合だけ有効にする実験的最適化)(M1b)
- ADR-010 キャプチャのスケジューリング(出力は計画付きの相乗り + capture-only、ウィンドウは独立)(M3)

後で書く ADR: ポリシーの期限切れの意味論(M7+)。

`docs/architecture.md` は、実装に合わせて更新し続ける(CLAUDE.md の方針)。M0 時点の内容は作成済み。

---

## v0.5 の注(2026-10-08)

> **この節はユーザーが確かめた(2026-10-09)**(m1a-plan の段階 5 の 8 の 12 と 9 の 12。見積りの組み直しを含む)。

- v0.4 の本文は書き換えていない。v0.4(2026-09-30)の後に、M1a、M1b、M2 の実装と、M3-0〜M6 の計画(`m3-plan.md`、2026-10-08)で変わったことを、本文の節ごとに並べる。
- 決定の本体は ADR(`docs/adr/`)と各計画(`m1a-plan.md`、`m1b-plan.md`、`m2-plan.md`、`m3-plan.md`)にあり、この節はその索引。本文と食い違うときは、この節と ADR と計画を採る。コードについての文は 96b6baf で確かめた。
- 状況: M0〜M2 は実装した。M1a と M1b の完了の記録は m1a-plan の段階 5 の 13 と m1b-plan の 15 章、M2 の完了条件の記録は m2-plan 15.13、`main` に入れる前の Codex の見直しは `m2-codex-review.md`。M1a、M1b、M2 は `m2` を 1 回のマージで `main` に入れる(ユーザーの承認)。

### §0 ユーザー決定事項

- **窓のスナップ(§0 の「タイリングやスナップは後でポリシーとして足す」からの逸脱)**: U4 の間のユーザーの求めで、スナップの規則(上の縁で最大化、最大化からの移動など)を Rust(`wm::snap`、`app::interactive::snap`)に入れた(1b4fe94。m2-plan 15.11、15.12)。計画: 契約 v2(ADR-022)でスナップの区域をポリシーの宣言にし、Rust は宣言を持ってフレームごとの判定と予告の描画を続ける(m3-plan 3 の 33)。
- **2026-10-08 のユーザーの決定**(m2-plan 15.12、m3-plan 1.2):
  - 進め方: M2 を閉じる(U4 の判定、ADR-017–020、Codex の再レビュー、`main` へのマージ)→ M3-0(準備)→ M3 → M4 → M5a / M5b → M6。
  - M3〜M6 の間、日常は Wayfire に戻り、kokeWM は決めた時間のセッションだけで使う。マイルストーンごとの TTY のセッションを関門にし、M4 の後に Wayfire から乗り換えるかを決める。
  - デバイスロストからの復帰を M3-0 の最初に作る(下の §9)。
  - C# のホストに Roslyn(Microsoft.CodeAnalysis.CSharp、MIT)を入れる。nuget.org からの restore は一度だけ許し、版を固定する。
  - 利用者が書く任意の GLSL のシェーダは M4 の後(デバイスロストからの復帰、試用中の隔離、遅さの見張りがそろってから)。それまでは組み込みのシェーダとパラメータだけ。
  - M4 の効果の一覧は、ユーザーの今の Wayfire の構成に合わせる(m3-plan 13.1)。
  - M5 を M5a(予測のスケジューラ、VRR、直接スキャンアウト、カーソルプレーン。SDR)と M5b(色の管理、HDR のクライアント、YUV)に分ける。
  - おまけ(デコレーションカーソル): 普通のカーソルは M5a から SDR の出力でカーソルプレーンに載せる(今はすべて合成。ADR-009 の決定 1。HDR の出力は合成のまま)。C# で定義するデコレーションカーソルは合成で描く(M6。契約 v2 に宣言の場所を取る)。

### §1-5、§2.1、§3.4、§6.6、§9: fastset と max bpc

- v0.4 は「fastset が可能なら ALLOW_MODESET は要らない」「max bpc は有効化時に一度だけ設定し、HDR の切り替えは ALLOW_MODESET なしの TEST_ONLY を先に試す」とした。M1a の S3 で、i915 は Colorspace、HDR_OUTPUT_METADATA、max bpc のどの変更も fastset にせず full modeset にした(TEST_ONLY は 5 通りとも ALLOW_MODESET が要った。パイプが 41 ms 消え、モニタは約 3 秒暗い。`docs/research/evidence/tty-s3/`)。
- 今の形(ADR-008): HDR の切り替えは毎回 full modeset。max bpc は色状態の一部として切り替えの commit で書く(SDR は 8、HDR は 10。`backend::tty::color`)。黒フレーム、TEST、ブロックする ALLOW_MODESET の commit、読み直し(link-status を含む)、`set_format`、全面の順で、失敗はロールバック。M1b の S4 で実機で通った(`docs/research/evidence/m1b-s4/`)。切り替えは 141.7–445.0 ms(m1b-plan 14.5)。§9 の「HDR 切り替えで画面が消える」の対策は、この形に置き換わる。
- DP-2 の HDR は 60 Hz まで(`config.toml` の `[outputs] hdr_max_refresh_hz` の既定 60)。144 Hz の HDR(DSC)は M5b で見直す。HDR は出力ごとの手動の切り替え(`kokectl output … hdr`、`outputs.toml`。M2)。

### §6.6 の続き: EDID とカーソル

- EDID の HDR ブロックは libdisplay-info でなく、hdr-probe の解析を試験ごと移植した自前の `backend::tty::edid` で読む(m1b-plan 12 章の決めること 3。M5 で再検討)。M2 で識別(make、model、serial)まで広げ、出力のプロファイルのキーにした(m2-plan 1.5 の C11)。
- HDR の出力のカーソル(ADR-009): 既定の合成のまま。PQ に事前 encode してカーソルプレーンに載せる実験は閾値を外れた。カーソルプレーンは M5a で SDR の出力だけ(上の §0)。

### §1-2、§3.2 (a)、§5.5、§7: needs_sync

- v0.4 は `needs_sync() == true` を常に提示の失敗にした。今の形(ADR-015 の段階 4 の追記の 4): TTY では、needs_sync で fence が未完了のときだけ失敗にする(ERROR、バッファの age を忘れる、`PresentError::NonExportableRenderFence`、終了コード 4。KMS の恒久の性質なので再試行しない)。fence が完了していれば queue する(`output::drm` の `DrmPresenter`)。

### §3.1 Smithay

- Smithay は 928d4a9 のピンのまま。M2 で `third_party/smithay` に写し、kokeWM の patch(`kokewm.patch`、5 項目)をワークスペースの `[patch]` で当てる(ユーザーの決定。ADR-002 の M2 の追記)。v0.4 の「ブロッカーのときだけ自分の fork に向ける」は、この写しの形になった。drm-ffi 0.9.1 も `third_party/drm-ffi` に写して patch を当てた(2026-10-08。Codex の見直しの B3-01。ADR-002 と ADR-007 の追記)。上流に出すかはユーザーが決める(ADR-002 の決定 4)((2026-12-10)出さない(基本的には): ADR-002 の追記「upstream へは出さない」、judgment-log 150 章の J-12538、J-12559)。
- kokewm-core の Smithay の features は `wayland_frontend`、`desktop`、`backend_drm`、`backend_gbm`、`backend_session_libseat`、`backend_libinput`、`backend_udev`(`crates/kokewm-core/Cargo.toml`)。v0.4 の `backend_x11`(下の §3.3)と `renderer_pixman` は使っていない。
- Smithay の rev は M3-0 の Z1 で上げる(m3-plan)。

### §3.3 開発環境

- X11 のネストはやめ、ホストの Wayland の中で 1 枚の窓として動くネストのバックエンド(開発専用、Vulkan のみ)にした(ADR-013)。e2e は headless sway の中のネストで、ホストの描画は gles2 と vulkan の 2 つ。`--backend headless` と `--dump-frames` は M3(m1a-plan の「ユーザーの回答」)。M2 でホストの入力の転送を入れた(ADR-013 の M2 の追記)。

### §5.1 crate とモジュール、§5.2 依存の向き

- 今の crate(`crates/`): L0 は koke-time、koke-geom、koke-resource、koke-color(M1b。v0.4 は M1a)、koke-timing(M2)。L1 は koke-gpu、koke-render。契約の区分(ADR-007 の M2 の追記)に koke-policy(ポリシーの契約、Rust の `FloatingPolicy`、wire。v0.4 の `kokewm-core` の `policy` モジュールを crate にした)と koke-ipc。bin は kokewm と kokectl。C# は `policy/`(Koke.Policy.Sdk、Wire、Host、Default、Tests)、スキーマは `proto/`。
- kokewm-core の中: v0.4 の `elements`、`vk_smithay`、`protocols`、`output`、`wm`、`ime` はある(`protocols` は今、text-input-v3、input-method-v2、virtual-keyboard、ext-idle-notify)。ほかに `backend`(tty、nested)、`input`(`KeyRouter`、バインド、緊急の組。ADR-017)、`decor`(簡易 SSD)、`cursor`、`config`、`geom_bridge`、`drm_modifiers`。`capture`、`dbus`、`visual`、`ui`、`fx` はまだない(M3 以降)。キーの所有の台帳は `ime` から `input` の `KeyRouter` に移した(ADR-017)。
- 計画(m3-plan 4.1、10 章。A15): `dbus` は crate `koke-dbus`(adapter。Mutter 互換の面と logind)にし、PipeWire のストリームは crate `koke-pipewire`。キャプチャのシンクはトレイト(`FrameSink`)。kokewm-core の外部の依存に zbus と pipewire を入れない。

### §5.3 主なトレイトの素描

- `RepaintScheduler` は、koke-timing の純粋な時計 `FrameClock`(トレイト。`VblankClock`、`HostFrameClock`、`FallbackTimer`)と `callback_due` になった(m2-plan 1.5 の C1。ADR-019)。
- 提示は `present(…)` のまま。presentation は app が出す。`DeviceLost` は M2 に入れなかった(C2)。M3-0 で作る(ADR-021)。
- 出力の構成: app の `DesiredOutputs` を唯一の源にし、`plan` が KMS、色、並べ直し、電源に分ける。`OutputConfigurator` は KMS の手順を試して当てるトレイト(`output::configure`)。HDR の切り替えは `output::color_switch::ColorSwitch` と `app::tty::hdr::HdrDriver`(C3。ADR-019、ADR-008)。
- ポリシー: v0.4 の「M2 では同期、期限切れの意味論は M7+」は、ADR-018(`.proto` が唯一のスキーマ、決定点 3 つと期限、`Failover`、全状態)に置き換わった(C6)。

### §6.1 IME

- VK は「Smithay のものを IM 専用にフィルタして使う(条件付き)」から、自前の VK(`protocols::virtual_keyboard`)に変えた。VK のキーも `KeyRouter` の台帳を通る。Smithay の IME の State は作らない。text-input-v3 と input-method-v2 のシェルも自前(m2-plan 3 の 4、1.5 の C9。ADR-017)。
- fcitx5 は kokeWM が起動して監督し、`kokectl ime restart` で起動し直せる(ADR-017、ADR-020)。本物の fcitx5-skk で M2 の完了条件 1 を満たした(m2-plan 15.13)。

### §6.4 xdg-desktop-portal

- 計画(m3-plan): Mutter 互換 D-Bus と xdp-gnome 50 の前に、xdpw 0.8.4 を ext-image-copy-capture の上の暫定の経路に使う。Mutter 互換の面は X5 の後に作り、portal の backend にだけ答える(ADR-024)。
- 子の環境は M2 で渡す。systemd と D-Bus への環境の import は設定で入れる(既定は切。m2-plan 1.5 の C13。v0.4 は M3)。

### §6.5 キャプチャ

- 計画(m3-plan 3 の 11、ADR-010): HDR の出力のキャプチャは M5b まで clip する(SDR の encode)。v0.4 の「HDR の出力なら SDR へトーンマップする encode」を M5b まで置き換える。カーソルはカーソルのタイルで描く(koke-render。ADR-009 の決定 5 を閉じる)。

### §6.8 複数画面と混在スケール

- TTY は M2 で複数出力になった。M1a の「1 つの出力だけを駆動し、ほかは消えたまま」はやめ、つながっている head を望みのとおり 1 つずつ点ける(装置は今も全出力を切って開く。ADR-016 の M2 の追記)。Smithay の `DrmOutputManager` は使わず、自前の調停にした(装置全体の TEST はない。M5a で drm-rs で組む)。
- 出力のプロファイルは EDID の識別をキーにした `outputs.toml`(`kokectl output … --save` が書く)。hotplug は 5 秒の落ち着きで束ね、戻ったコネクタが同じモニタかを EDID で見る。DPMS は組み込みの idle と `kokectl output … power`(C12)。どれも ADR-019。
- スケール: koke-geom の `ScaleSelector` のヒステリシスで窓の出力を選び、移動の間も一歩ごとに選び直す(C10。ADR-012 の M2 の追記)。クライアント向けの fractional-scale は M2 で入れた(M1a はクライアントに ceil(scale) を見せた)。
- Xwayland は xwayland-satellite(M2)。

### §6.9 VRR

- kokeWM は `DrmCompositor::use_vrr` を呼ばないので、Smithay が VRR_ENABLED を 0 で書き、M1a から今まで VRR は切れている(m1b-plan 1.2)。VRR は M5a。

### §6.11 C# のポリシー

- M2 で作った: C# のホスト(別プロセス、監督、期限、`Failover`、全状態の再送)、長さ付き protobuf の wire、SDK、既定のポリシー(ADR-018、ADR-020)。UI の木は `.proto` に場所を予約しただけ(C7)。
- 計画(m3-plan): ソースの形の C# のポリシーを、ホストの中の Roslyn でコンパイルしてホットリロードする(X4 のスパイク `docs/research/evidence/m3-x4/`、ADR-023)。契約 v2(ADR-022)は M3-0 で設計する。

### §7 テスト戦略と計測

- M1a の R(`docs/research/evidence/m1a-acceptance/`): 4K FP16 の 1 フレーム(release、validation なし)の `finish()` から fence まで p50 0.571–0.595 ms、p99 1.298–1.764 ms(144 Hz の予算の p50 8.2–8.6 %)。帯域の見積り(1 画素 40 バイト)は量の上限で、帯域を測ったものではない。P2(frame done から commit、debug、validation なし)は p50 0.553–0.583 ms。shm の写し(`copy_rows`)は 4K で 4.195 ms、5120x2880 で 8.368 ms。
- §9 の「4K FP16 シーンの帯域」の対策の「足りなければ SDR 出力では 2101010 のシーンを検討する」は、この数では引き金に当たらない(決めてはいない)。
- パスごとの GPU の時刻(timestamp の query)は M3-0(m3-plan。ADR-014 の追記の予定)。

### §8 マイルストーン

- 中身の移動: koke-color は M1a から M1b。`--backend headless` と `--dump-frames` は M3。ネストの入力の転送(C16)、子の環境(C13)、組み込みの DPMS(C12)、自前の VK(C9)、窓のスナップ(上の §0)は M2 に入れた。M3 の前に M3-0(準備: Smithay の上げ、デバイスロストからの復帰、ADR-006 / 010 / 021 / 022 など。m3-plan 2.1、5 章)を置いた。M5 は M5a と M5b に分けた。
- 見積り(集中作業。各計画の数。推論):

| M | v0.4 | 今 | 出どころ |
|---|---|---|---|
| M0 | 2–3 週 | 2–3 週(変えていない) | — |
| M1a | 6–8 週 | 10–13 週 | m1a-plan(承認済み 2026-09-29) |
| M1b | 2–3 週 | 2.5–4 週(koke-color の 0.5–1 週を足した) | m1b-plan 9 章 |
| M2 | 9–12 週 | 16.25–22 週 + 予備 0.5–1.5 週 | m2-plan 9 章 |
| M3-0 | — | 7.25–8.85 週 + Z15 の 0–1.5 週 + 予備 0.5–1 週 | m3-plan 9 章 |
| M3 | 5–7 週 | 20–23.75 週 + 予備 1.5–3 週 | m3-plan 9 章 |
| M4 | 8–10 週 | 14–20 週 | m3-plan 13 章 |
| M5 | 6–8 週 | M5a 5–7 週、M5b 5–7 週 | m3-plan 13 章 |
| M6 | 3–5 週 | 6–9 週 | m3-plan 13 章 |

- 合計(予備と Z15 を除く): M0–M2 は 30.75–42 週、M3-0〜M6 は約 57–75 週(m3-plan 13 章)、M0–M6 は約 88–118 週(v0.4 は 41–56 週)。どれも各マイルストーンの計画で数え直す。
- 暦: エージェントの作業では、集中作業の週は暦の日数よりずっと大きい単位になった。M0 のコミット(2026-09-29)から M2 の Codex の見直しの直し(2026-10-08)まで暦で約 10 日。M2 は計画の 16.25–22 週を、計画(2026-10-03)から U4(2026-10-07)まで暦 4 日で作った(集中作業 1 週あたり暦 0.18–0.25 日。セッションとレビューを含む。m3-plan 9 章)。律速はユーザーの時間(セッション、決めることの往復、Codex のレビュー)。

### §9 リスク

- デバイスロスト: v0.4 は「この経路を早めにテストする」。M3-0 の最初に作る(2026-10-08 の決定。ADR-021。m3-plan 4.2)。
- 分割描画が DrmCompositor の前提と合わない: M1b で実証し、go(m1b-plan 14.8)。
- HDR の切り替え、4K FP16 の帯域: 上の §6.6、§7。
- Smithay の API の変化と patch: 上の §3.1。

### §10 ADR

- M1a で ADR-013(ネストした Wayland のバックエンド。§3.3 の X11 ネストを置き換える)、ADR-014(GPU 資源の所有と unsafe の境界)、ADR-015(外部 dmabuf との同期)、ADR-016(TTY バックエンド)を足した。M1b で予定どおり ADR-008、ADR-009 を書いた。M2 で ADR-017(入力とキーの所有)、ADR-018(ポリシーの契約。「後で書く ADR: ポリシーの期限切れの意味論(M7+)」を置き換える)、ADR-019(出力の構成、hotplug、復帰、フレームの時計)、ADR-020(プロセス、設定、IPC)を足した。一覧とステータスは `docs/adr/README.md`。
- ステータスの確定(M1a の草案と追記、ADR-004 / 008 / 009 と M1b の追記、ADR-017–020 と M2 の追記)は、M2 の `main` へのマージのときにまとめて行う(ユーザーの決定、2026-10-08。`m2-codex-review.md` の 6 章の 5)。(2026-10-09: ユーザーが承認した。`docs/adr/README.md`)
- 計画(m3-plan 10 章): ADR-006(時間モデル。v0.4 は M4)を M3-0 で、ADR-010(キャプチャのスケジューリング)を M3-0 で草案にして M3 で確定。新しく ADR-021(デバイスロストからの復帰)、ADR-022(ポリシーの契約 v2)、ADR-023(C# のポリシーのソースとホットリロード)、ADR-024(ポータルと D-Bus の面)。

### 変更履歴

- `open-questions-and-changelog.md` の「v0.4 → v0.5 の注(2026-10-08)」。
- 2026-12-10 8 章の M7+ の行に注: 遠隔入力と Agent の Computer Use の計画(`remote-input-and-agent-plan.md`、judgment-log 150 章の J-12561)。
