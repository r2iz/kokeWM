# M5a の表(面の方針、保持と feedback、VRR、組み合わせと状態の移り)

`m5a-plan.md` の 4.3a、4.3b、4.5、4.6 の表と 6.2 の軸、対の選び、状態の移りの表を、実装と試験の表として詰めた案。M5a の波 0 の作業者 ADR が書いた(2026-10-14)。

- ステータス: 案(2026-10-14、M5a の波 0)。m5a-plan 第 1 版の 3 章、4 章、6.2 と、ブランチ `m3` の bdf5e81(M4 の波 4 と CP-M4-3 の直しの後の木)のコードに基づく。CP-M5a-0 で m5a-plan と照らし、P0–P3 の結論(CP-M5a-P)と K0 の結果(S9a)で改める。改めるときは日付つきの注を足し、行を消さない。
- 計画の本文との関係: m5a-plan 4.3a、4.3b、4.5、4.6、6.2 の表は、この文書の表の要約として読む。食い違いはこの文書の側を案として CP-M5a-0 で決める(m5a-plan の冒頭の 2026-10-14 の記録)。ADR-028(草案)の決定はこの文書の表を指す。
- 判断の記録: `docs/design/judgment-log.md` の 25 章(M5a の波 0。作業者 ADR は 25.1 の J-1330–J-1350)。

略: `core/` = `crates/kokewm-core/src/`、`KT/` = `crates/koke-timing/src/`、`SU/` = `third_party/smithay/src/`(cf43a02 と kokeWM の patch。2026-10-15 の A0 で 8a27023 に上げた。8a27023 は `src/backend/` に触れないので、この文書の `SU/` の行番号はそのまま。2026-10-16 の M5b の始めに 023b78b に上げたが、それも `src/backend/` に触れない。2026-10-22 の M6 の始めの 24647fc は `src/` に触れない)、`4.5` などは m5a-plan の節、`3 の 8` は m5a-plan 3 章の 8 項、`12 の 7` は m5a-plan 12 章の 7。表の `—` は「起きない」か「変わらない」(各表の注に書く)。

## 0. 読み方

- **望む道と取れた道**: 1–2 章の表は `output::planes::decide` が出す**望む道**(`PlaneWish`)で、純関数の L0 で総当たりに試す。Smithay が実際に**取れた道**は `PlaneOutcome`(3.1)で、L2 で FakeScanout の取れた結果と注入で試す。表の「許す」は「Smithay に試させる」で、取れることは約束しない(ADR-028 決定 7)。
- **上から先に当たる行が勝つ**。どの行も理由(列挙の名)を 1 つ残し、`kokectl debug frames` に出る。理由の名は Rust の列挙の名の案で、実装で名を変えたらこの文書を同じコミットで改める。
- **bdf5e81 の事実との対応**: 入力の各欄が、今の木のどこから来るかを 1.1 に書いた。今の木にないもの(新)は M5a で足す。

## 1. スキャンアウトの方針(m5a-plan 4.3a)

### 1.1 入力と bdf5e81 の出どころ

| 欄 | 値 | 出どころ(bdf5e81) | M5a で足すもの |
|---|---|---|---|
| `OutputFacts.encode.code_values_pass_through` | bool | なし。koke-color の `EncodePlan`(`crates/koke-color/src/output.rs`)は深さを持たない | D2: `EncodePlan::code_values_pass_through()`(SDR の clamp で真、PQ と BT.2020 の行列で偽) |
| `OutputFacts.encode.blends_in_code_space` | bool | なし | D2: `EncodePlan::blends_in_code_space()`(SDR の clamp で真) |
| `OutputFacts.depth` | `Bits8` / `Bits10` | `ScanoutChain::depth()`(`core/output/drm.rs`。作るときは 8 ビット、`core/output/drm/kms.rs:139`) | — |
| `OutputFacts.transform` | wl の 8 つ | 出力の transform | — |
| `OutputFacts.capture` | `None` / `NoCursor` / `Embedded` | その出力のフレームに相乗りするキャプチャ(`app::capture` の出力と領域の源、撮り)の `capture::sink::CursorMode`(`core/capture/sink.rs:12`。`Hidden` と `Metadata` は `NoCursor`、`Embedded` は `Embedded`)。窓の源(C3。窓の層とオフスクリーンから描く)は数えない(J-1333) | D2 の集め(app) |
| `OutputFacts.locked` | bool | `app::lock` | — |
| `OutputFacts.cursor_plane` | `Option<sizes>` | Smithay の `DrmDevice::cursor_size()`(`core/backend/tty/kms.rs:309`。SIZE_HINTS があれば Smithay が読む)。プレーンを `Planes` に入れていない今は使っていない | D1: `Planes.cursor` |
| `OutputFacts.overlays` | 0–4 | `DrmSurface::planes().overlay` の数(今は `Planes.overlay` を空で渡す。`kms.rs:125-129`) | D1、D5 |
| `OutputFacts.vrr` | `{ applied, cursor_throttled }` | なし | V2、V4(4 章) |
| `OutputFacts.disabled` | `[scanout] direct`、`[scanout] overlay`、`[cursor] plane` | なし(`[cursor]` は theme と size だけ。`core/config/mod.rs:185`) | 設定(3 の 4)。`[cursor]` は今の節に `plane` を足す(J-1335) |
| `FrameFacts.framebuffer_effect` | bool | 要素の `is_framebuffer_effect()`(`core/elements/backdrop.rs:84` の backdrop。M4 の `BackdropEffect::Invert`) | D2 の集め |
| `FrameFacts.post_pass` | bool | `elements::scene::ScenePost`(M4 の E17 と E18 の zoom と fisheye。`core/app/effects/post.rs` の頭書きは「後処理のフレームは直接スキャンアウトの候補でない」) | D2 の集め |
| `FrameFacts.cursor` | `Hidden` / `Theme { px }` / `Surface { single, shm_argb8888, unscaled, px }` | `app::cursor` と `elements::cursor::CursorElement` の部品 | C1: `CursorSource` |
| `FrameFacts.primary_candidate` | `Option<SourceFacts>` | 候補の規則(1.3) | D3 |
| `FrameFacts.overlay_candidates` | `Vec<SourceFacts>`(4 つまで) | 候補の規則(1.3) | D5 |
| `SourceFacts.format_class` | `Rgb8` / `Rgb10` / `Yuv` / `Other` | dmabuf の fourcc | D2 |
| `SourceFacts.visual_identity` | bool | fx の `VisualState` が恒等(`core/elements/scene.rs` の `plain_window_elements` を通る窓) | — |
| `SourceFacts.uses_layer` | bool | `app::window_layers`(M4 の G6)がその窓の層を描く | — |

- 注(2026-10-15、M5a の波 1 の D2。`core/output/planes.rs`): 実装の形で改めた欄(判断は judgment-log の波 1 の D2)。`encode` は `EncodeFacts::of(&EncodePlan)`。`depth` は `output::planes` の自分の `Depth`(`output::drm` の `ScanoutDepth` を使うと、`PlaneFlags` を読む `output::drm` との間で依存が輪になる。app が写す)。`capture` は `Capture::{None, NoCursor, Embedded}`。`vrr` は `cursor_throttled` だけ(`applied` を読む行がない)、`overlays` は置かない(読む行がない。D5 が要れば足す)。`cursor_plane` はカーソルの最大の大きさ(`Size<i32, OutputPhysical>`)。2.1 の行 7 の入力に `cursor_rest: Option<NotTakenAt>`(休みの状態は C1 が持つ)。`FrameFacts.cursor` は `Hidden` / `Theme { size }` / `Surface { tree, buffer: ShmArgb8888 | ShmOther | Dmabuf, buffer_size, shown_size }`(2.2 の `Dmabuf` と `Format` を分け、`Scaled` は 2 つの大きさを比べる)。`SourceFacts` は `buffer: NotDmabuf | Dmabuf(FormatClass)`(1.3 の行 1 と行 4 の欄を 1 つに)、`visual_identity`、`uses_layer`、`lock_surface`(1.2 の行 3 と I2 の lock の面)。`FormatClass::of` は DRM の fourcc の `u32` を取る。
- 注(2026-10-15、M5a の波 1 の D2 の見直し): 上の表の「D2 の集め」の 3 つ(`capture`、`framebuffer_effect`、`post_pass`)は波 1 の D2(持ち物は `output/planes.rs` と koke-color だけ)に入っていない。`decide` を描き始めに結ぶ D3(キャプチャと lock と backdrop の Invert で止まる L2 を持つ)が app で集める。`EncodeFacts::of` と `ScanoutDepth` → `Depth`、`CursorMode` → `Capture` の写しも同じ所(判断は judgment-log の波 1 の D2)。

- 注(2026-10-15、M5a の波 3 の作業者 D5P): 欄の結線を足した。`OutputFacts.cursor_plane` は鎖の `ScanoutChain::cursor_plane()`(`KmsScanout` は CRTC にカーソルのプレーンがあれば装置のカーソルの大きさ。`kms.rs` の私的な値を口で出す。J-1853)、`cursor_rest` は render state の `cursor_rest()`、`FrameFacts.cursor` は `app::cursor::facts::cursor_facts`(`OutputPlanes::wish` が出力のスケールで読む)。`FrameFacts.overlay_candidates` は D5(1.3 の行 6 の注)。`OutputFacts.overlays`(数)は置かないまま(偽物と Smithay が数を見る。`decide` の上限は 4)。

- 注(2026-10-16、M5a の波 4 の作業者 LEF。J-2163、J-2164): `OutputFacts.settings`(上の表の `OutputFacts.disabled` の行)の出どころは `config.toml` の `[scanout] direct`、`[scanout] overlay` と `[cursor] plane`(どれも既定で真)。`app::output_planes::plane_settings(&Config)` が `PlaneSettings` にし、TTY の `drive_for` が各フレームの事実に置く(この 1 行は `app/tty.rs` の持ち主に渡した。それまで本番は既定の値)。

### 1.2 出力ごとの決定(primary と overlay の旗)

| 順 | 条件 | primary | overlay | 理由 |
|---|---|---|---|---|
| 1 | `[scanout] direct = false` | 立てない | 立てない | `Disabled` |
| 2 | `capture` が `None` でない | 立てない | 立てない | `Capture` |
| 2' | `indicator`(出力がキャプチャ中の印を見せる。M6 の 4.12。下の 2026-10-29 の注) | 立てない | 立てない | `Indicator` |
| 3 | `locked` | lock の面だけを候補にする(窓の候補は外す。旗は lock の面が `Try` のときだけ。下の C2-1 の注) | 立てない | `Locked` |
| 4 | `code_values_pass_through` が偽(HDR) | 立てない | 立てない | `Encode(Hdr)` |
| 5 | `depth` が `Bits10` | 立てない | 立てない | `Encode(Depth10)` |
| 6 | `framebuffer_effect` | 立てない | 立てない | `FramebufferEffect` |
| 7 | `post_pass` | 立てない | 立てない | `PostPass` |
| 7a | デコレーションカーソル(M6 のおまけ。m6-plan 4.8)の飾りか置き換えがこの出力に見える(`FrameFacts.cursor_decoration` か `cursor == Decorated`) | 立てない(タイルを primary に合成する) | 今のまま(行 8、9 で決める) | `CursorDecoration`(primary だけ) |
| 8 | 候補がない | 立てない(2026-10-15 の C2-1 の注。前は `ALLOW_PRIMARY_PLANE_SCANOUT`(試すものがない)) | `ALLOW_OVERLAY_PLANE_SCANOUT`(`[scanout] overlay` が真のとき) | `NoCandidate` |
| 9 | ほか | `ALLOW_PRIMARY_PLANE_SCANOUT` は primary の候補が 1.3 を通った(`Try`)ときだけ(C2-1 の注。1.3 を通った候補だけを `Kind::ScanoutCandidate` に) | `ALLOW_OVERLAY_PLANE_SCANOUT`(`[scanout] overlay` が真のとき。偽なら `OverlayDisabled`) | `Allowed` |

- 注(2026-10-29、M6 の波 4a の作業者 X5。m6-plan 4.12、ADR-010 の追記「M6 の波 4a の X5」、judgment-log 81.1): 行 2' を足した。`OutputFacts.indicator` は出力のフレームのシーンが印を持つか(`SceneSnapshot::indicator`。TTY の `drive_for` が置く)。印は合成した scanout の encode の後ろに描くので、面に出したバッファは印を覆うか、印のない絵を見せる。何かがキャプチャしている間は全部の出力に印が出るので、窓のキャプチャやほかの出力のキャプチャでもこの出力の面は止まる(行 2 はこの出力に乗るキャプチャだけ)。印の矩形に重なる面だけを止める形(m6-plan 4.12 の第 1 の書き方)は採らなかった(J-4566)。
- 注(2026-10-29、M6 の波 4a の作業者 C2。m6-plan 4.8、judgment-log 81.3): 行 7a を足した(飾りはタイルとして primary に合成するので、飾りが見える出力では primary の直接スキャンアウトをしない。overlay の面は今のまま)。行 1–7 の止めが先で、その理由が残る。lock の絞り(行 3 の primary の扱い)と行 8、9 より先(primary の理由は `CursorDecoration`、候補は `PlaneBlocked`)。飾りが見えないフレームの決定は M5a のまま(10368 の組のゴールデン `tests/golden/planes.txt` は 1 バイトも変わらない)。
- `ALLOW_PRIMARY_PLANE_SCANOUT_ANY` は立てない(3 の 2。10 ビットの swapchain では行 5 で止まるので、8 ビットだけが残る)。
- underlay は使わない(3 の 7)。旗の写し(`PlaneFlags` → Smithay の `FrameFlags`)は `core/output/drm/kms.rs` の中だけ。
- 注(2026-10-15、M5a の波 1 の D2): 「上から先に当たる」の読み方を 2 つ細かくした。(1) 行 3(lock)は overlay ではその行で止めるが、primary では lock の面に絞るだけで止めず、行 4–7 に任せる(行 3 で primary の旗を立てて終えると、lock の間の HDR、10 ビット、効果、後処理で I3 と I6 が破れる)。primary の理由は行 4–7 に当たらなければ `Locked`(旗は立つ)。(2) overlay は `[scanout] overlay = false` なら、行 8(候補がない)より先に `OverlayDisabled`(旗を立てない理由を設定にする)。
- 注(2026-10-15、CP-M5a-1 の直しの束 C2 の C2-1。`core/output/planes.rs`、`core/testkit/fake_scanout.rs`): **`Kind` は overlay とカーソルだけを絞り、primary は旗で絞る**。Smithay(`SU/backend/drm/compositor/mod.rs`)の `render_frame`(`:1990-2010`)は、遮られた要素を切った後に残る可視要素の最後の 1 つに primary を試す(CRTC の背景色がクリア色と合うか、出力を覆って不透明なとき。kokeWM の `KmsScanout` のクリア色は不透明の黒(`core/output/drm/kms.rs:92`)なので、背景色の条件はいつも満たされ、出力を覆わない要素も試す)。`try_assign_primary_plane`(`:2950-3045`)は旗、primary の状態、export できる storage、swapchain との形式、underlay、失敗の記録を見るが `Kind` を見ない(`Kind` を見るのは cursor の `:3076` と overlay の `:3761`)。だから `Kind::Unspecified` は primary から外さず、「候補がない」行 8 で旗を立てると、候補でない surface(壁紙のない出力のいちばん後ろの窓、最大化した窓)や断った候補が primary に載りうる。改めた規則: primary の旗は primary の候補の判定が `Try` のときだけ立つ(行 3 では lock の面が `Try` のとき、行 8 では立てない、行 9 では候補が 1.3 を通ったとき)。理由の列は今までどおり出力の決定(`Locked`、`NoCandidate`、`Allowed`)で、旗はそれと候補の判定の両方による。Smithay は patch しない(`RenderElement` に primary を問う口を足すのは ADR-002 の patch で、ユーザーの承認が要る)。残る前提は事実の集め(D3)の側: 下の 1.3 の注。

### 1.3 候補ごとの決定(要素の `Kind`)

上から先に当たる。どれにも当たらなければ `Kind::ScanoutCandidate`。当たれば `Kind::Unspecified` で、理由を `debug frames` の候補の列に残す。

| 順 | 条件 | 理由 |
|---|---|---|
| 1 | バッファが dmabuf でない(shm、単色) | `NotDmabuf` |
| 2 | `visual_identity` が偽(M4 の効果の途中: wobbly、α、変形、網) | `Effect` |
| 3 | `uses_layer`(M4 の素の層を使う窓) | `Layer` |
| 4 | `format_class` が `Rgb8` でない(`Rgb10`、`Yuv`、`Other`) | `Source` |
| 5 | primary の候補: その出力でいちばん上の全画面の窓のいちばん上の surface でない | `NotFullscreenTop` |
| 6 | overlay の候補: 動画らしくない(直近 1 秒の commit が 20 Hz 未満)か、面積の大きい順に 5 つ目以降 | `NotVideo` / `OverlayLimit` |

- **bdf5e81 との差**: 今は恒等の窓の surface の木の要素がどれも `Kind::ScanoutCandidate`(`core/elements/scene.rs:839`。subsurface を含み、popup とデコレーションと効果の窓は `Unspecified`)。KMS の鎖は `FrameFlags::empty()` なので今は何も起きないが、D3 はこの付け方を上の表に絞る(m5a-plan 1.1 の 2026-10-14 の注)。
- 修飾子で候補から外さない(3 の 6。Smithay に試させ、`FormatUnsupported` を feedback に使う)。
- 注(2026-10-15、CP-M5a-1 の直しの束 C2 の C2-1): この表の `Kind` は overlay の面とカーソルの面だけを絞る。primary の面は `Kind` を見ずに残る可視要素の最後の 1 つを試すので、`Kind::Unspecified` にしても primary から外れない。primary を絞るのは旗だけで、`decide` は primary の候補が `Try` のときだけ旗を立てる(1.2 の C2-1 の注)。**D3 への前提**: primary の候補にするのは、不透明な領域が出力を覆う surface だけ(行 5 の「全画面の窓のいちばん上の surface」に足す条件)で、その前の要素の不透明な領域が(1 つでも、合わせてでも)出力を覆わないもの。そうすれば候補の背後の要素は Smithay の遮りの切りで落ち、前の要素は overlay かカーソルの面に載るか、描かれて `primary_plane_elements` に入り primary を塞ぐので、旗が立ったフレームで Smithay が primary に載せうるのはその候補だけになる。前の要素が出力を不透明に覆うと、候補は見えずに `Skipped` になり、前の要素の 1 つが最後の要素になって試される(1 つで覆えばその要素、合わせて覆えばそのいちばん後ろのもの。それより前の要素がどれも overlay かカーソルの面に載れば primary を塞がない)。D3 はこれを候補を選ぶ規則に入れ、L2 で、候補でない dmabuf の surface が primary に載らないこと(FakeScanout は Smithay と同じく種類と大きさを見ない)を見る。単一画素のバッファが出力を覆う最後の要素のとき、Smithay はそれを消してクリア色にし、前の要素を最後にする(`:1918-1950`)。FakeScanout はこれを写していないが、そのときも前の要素が primary に載るのは旗が立つとき(候補が `Try`)だけ。FakeScanout が遮りで切るのは、1 つで出力を不透明に覆う要素の後ろだけで、前の要素が合わせて覆って隠す候補は切らない(`set_skipped` で見えなくする。ADR-028 決定 7 の注入の形)。だから D3 の L2 で「合わせて覆う」場合を見るときは、隠れる候補を `set_skipped` に渡す(CP-M5a-1 の C2 の見直し)。改め(2026-10-15、CP-M5a-1 の C2-3。判断の記録の J-1713 を改めた): FakeScanout は Smithay と同じく、前の見える要素の不透明な領域の和で隠れる要素を、面を割り当てる前に `Skipped` にする。合わせて覆う場合の L2 は `set_skipped` なしで書ける(注入はそのまま使える)。
- 注(2026-10-15、M5a の波 1 の D2): `decide` が当てるのは行 1–4 と、lock の間の窓の surface(`Locked`)、面の旗が立たない(`PlaneBlocked`。面の理由が 1.2 の理由)、overlay の上限(`OverlayLimit`。行 1–4 と lock を通った候補を面積の順に数え、5 つ目から)。行 5 の `NotFullscreenTop` と行 6 の `NotVideo` は、どの surface を候補として渡すかを決める事実の集め(D3、D5。シーンと commit の頻度が要る)の側の理由で、`output::planes` は持たない(D3 と D5 が `CandidateReason` に足す)。
- RGB の 8 ビットの源: `XRGB8888`、`ARGB8888`、`XBGR8888`、`ABGR8888`。alpha は premultiplied のまま、プレーンの pixel blend mode を Pre-multiplied に(3 の 3)。
- 注(2026-10-15、M5a の波 2 の D3。`core/elements/scene.rs` の `SceneSnapshot::scanout_facts`、`core/app/output_planes.rs`): 行 5 の「いちばん上の surface」は、その出力でいちばん前の全画面の窓(Wayland の toplevel)の木の根の surface と読んだ(木の前に subsurface があれば、Smithay の primary の割り当てが前の描く要素で断る)。lock の間は lock の面(`lock_surface`)だけが候補。X11 の窓は候補にしない(後の項)。候補の事実(行 1–4 の欄)は根の surface の今のバッファ(dmabuf なら fourcc から `FormatClass`)、窓の `visual` と crossfade(`visual_identity`)、窓の層(`uses_layer`)。方針の評決が `Try` の候補だけが `SceneSnapshot::scanout` に置かれ、その要素だけが `Kind::ScanoutCandidate`(ほかの surface の要素はどれも `Unspecified`)。行 5 の理由 `NotFullscreenTop` は `CandidateReason` に足していない(候補を事実に入れないことで表し、`decide` は `NoCandidate` を返す)。判断は judgment-log の「波 2 の作業者 D34」。
- 注(2026-10-15、M5a の波 3 の作業者 D5P。行 5、J-1854 と C2-1 の渡し): 上の D3 の注の「根の surface」を改めた。primary の候補は、いちばん前の全画面の窓の木(lock の間は lock の面の木)で出力に見える surface のいちばん前のもので、(a) その不透明な領域が出力を覆い(Smithay の要素の置き場と不透明な領域を写す `elements::scene` の `PlacedSurface`。alpha の modifier が 1 未満なら不透明でない)、(b) カーソルのほかに前に何もない(窓の popup、シーンの層で全画面より前のもの: post の印、fade、debug の重ね、drag の icon、annotate、IME の popup、overlay の層の panel とその ghost、概観と cube。lock の前は post の印、fade、debug の重ね、drag の icon)ときだけ。木のほかの surface(出力に見えるもの)に 8 ビットの RGB でない dmabuf があれば、候補の源の類をそれにする(Smithay が候補の代わりに primary に試しうるものも源の門を通る)。だから旗が立つフレームで Smithay が primary に試しうるのは候補だけになる: 候補の後ろは遮りで切られ、前にはカーソル(プレーンか、描かれて primary を塞ぐか)しかない。前に subsurface(動画の OSD など)があれば候補はなく、出力を覆う subsurface が前にあればそれが候補(8 ビットの RGB でなければ `Source`)。合成のカーソルが前にあるフレームでは旗は立つが Smithay は primary を塞がれて合成する(C2-1 の注のとおり害はない。カーソルプレーンがあればカーソルはプレーンへ: J-1853)。L2 は `core/app/output_planes/tests.rs` の `a_covering_subsurface_in_front_is_the_candidate_and_passes_the_source_check`、`anything_in_front_of_the_candidate_keeps_the_primary_flag_down`、`a_candidate_that_does_not_cover_the_output_opaquely_is_not_offered`、木の源の門(覆う 8 ビットの subsurface の後ろに 10 ビットの窓のバッファ)は `a_covering_subsurface_over_a_buffer_no_plane_may_show_is_not_offered`(D5P の軽い見直しで足した)。
- 注(2026-10-15、M5a の波 3 の作業者 D5P。行 6、m5a-plan D5): overlay の候補は、窓(Wayland の toplevel)の木の surface で、出力に見え、直近 1 秒に新しいバッファを 20 回以上 commit したもの(`app::content_rate`。`State::commit` が Smithay のバッファの処理の前に数える)。primary の候補は除く。出力の上で見える面積の大きい順に並べ、`decide` が行 1–4 と lock を通った 4 つまでを `Try` にする(5 つ目から `OverlayLimit`)。事実はその surface のバッファと窓の効果と層。lock の間、popup、層の surface、X11 の窓は候補にしない。`Try` の候補はどれも `Kind::ScanoutCandidate`(`ScanoutTarget` は複数の surface)。行 6 の理由 `NotVideo` も `CandidateReason` に足していない(事実に入れないことで表す)。同期の subsurface の新しいバッファは、親の commit が当てたとき(Smithay の transaction は子を親より先に当て、子の commit で数える)に数える(L2 `a_synchronized_video_subsurface_is_scanned_out_on_an_overlay_plane`。D5P の軽い見直しで足した)。

- 注(2026-10-21、M5b の波 4 の作業者 W5H3。m5b-plan W5、3 の 22 と 23、ADR-029 決定 27): 行 4 を `ScanoutEligibility` に替えた。候補の事実は `SourceBuffer::Dmabuf(ScanoutEligibility)`(`FormatClass` でなく)で、理由は `Source` から `Ineligible(ScanoutBlock)`(`Format` / `Alpha` / `Representation` / `ColorManaged`)に。値は `app::color::scanout_eligibility`(surface の plan の記述、今の color-representation、バッファの fourcc から koke-color の `SurfaceColorPlan::scanout()`)が出す: 8 ビットの RGB(XR24、AR24、XB24、AB24)で、α が premultiplied electrical、representation の metadata がなく、decode が恒等(タグなしか gamma22 / srgb の BT.709 の原色で `L_W = L_ref`)のときだけ `Eligible`。koke-color が decode しない形式(RGB565、packed の YUV など)は `Format`。出力の半分(HDR の encode)は 1.2 の行 4 の `Encode(Hdr)` のまま(同じ性質 `code_values_pass_through`)で、候補には `OutputEncode` は来ない。木の最悪(D5P の注)は「`Eligible` でない dmabuf があればそれ」に替えた(色を管理する subsurface の前の覆う 8 ビットの subsurface も出さない)。`FormatClass` は dmabuf feedback の scanout の tranche の形式(3.4)だけに残る。ゴールデン `tests/golden/planes.txt` は理由の名 `Source` が `Ineligible(Format)` に変わっただけ(1728 行。決定は同じ)。5.1 の「候補の源の形式」の 2 つ目の水準は `Ineligible(Format)` で、`Alpha`、`Representation`、`ColorManaged` も理由のほか同じ決定であることを assert する。

### 1.4 不変条件(L0 の総当たりで assert)

| ID | 不変条件 |
|---|---|
| I1 | `capture != None` ⇒ primary と overlay の旗なし |
| I2 | `locked` ⇒ 窓の surface は候補でない(lock の面は候補でよい)、overlay の旗なし |
| I3 | `code_values_pass_through` が偽か `depth == Bits10` ⇒ primary と overlay の旗なし |
| I4 | `format_class != Rgb8` ⇒ その候補は `Kind::Unspecified` |
| I5 | `blends_in_code_space` が偽 ⇒ カーソルはプレーンを望まない |
| I6 | `framebuffer_effect` か `post_pass` ⇒ カーソルの旗のほかに旗なし |
| I7 | `SKIP_CURSOR_ONLY_UPDATES` ⇒ カーソルがプレーンを望み、`vrr.cursor_throttled` |
| I8 | どの決定にも理由が 1 つある(primary、overlay、カーソルのそれぞれ) |
| I9 | (M6 のおまけ)デコレーションカーソルの飾りか置き換えが見える ⇒ primary の旗なし(行 1–7 に当たらなければ理由は `CursorDecoration`) |
| I10 | (M6 のおまけ)デコレーションカーソルは overlay の決定と候補の判定を変えない |
| I11 | (M6 のおまけ)飾り(DECORATE)はカーソルの決定を変えない。置き換え(REPLACE)が見える ⇒ カーソルはプレーンを望まない(合成。理由は行 2、3 か `Decorated`) |

- 注(2026-10-15、M5a の波 1 の D2): I8 は型で 1 つにし、L0 では理由と旗が合うこと(primary の旗 ⇔ `Locked` / `NoCandidate` / `Allowed`、overlay の旗 ⇔ `NoCandidate` / `Allowed`、カーソルの旗 ⇔ `Plane`)を assert する。ほかに、試す候補はその面の旗が立つときだけ、決定の候補の数は事実の候補の数と同じ、も見る。
- 注(2026-10-15、CP-M5a-1 の直しの束 C2 の C2-1): I8 の primary を改めた: primary の旗 ⇔ primary の候補が `Try`(そのとき理由は `Locked` か `Allowed`)。`NoCandidate` では旗が立たない。10368 の組のゴールデンは 552 行で primary の旗だけが `P` から `-` に変わった(旗が立つのは、キャプチャなし、全画面の候補、SDR の 8 ビット、効果なし、lock なし、源が 8 ビットの RGB の 24 行だけ)。
- 注(2026-10-29、M6 の波 3b の作業者 U8E。m6-plan 4.12 の CP-M6-0 の注の (2)、judgment-log 77.3 の J-4351): デコレーションのガラス(Aero の背景のぼかし)は I6 の `framebuffer_effect` に入れない(M4 の backdrop だけのまま)。「ガラスの読む領域に重なる面 → 合成」の行は表に足さず、ガラスの要素の形で満たす: ガラスの要素は framebuffer effect(Smithay はいつも primary で描く)で、その geometry は片の読む領域の和なので、読む領域の下の要素は primary の上の要素に重なり、Smithay の overlay の割り当て(`SU/backend/drm/compositor/mod.rs` の `try_assign_overlay_plane` の「primary の要素に重なる」の断り)が overlay に載せない。swapchain は XRGB で underlay はない(m5a-plan 3 の 7)。ガラスに重ならない動画の面は今のまま overlay の候補。

## 2. カーソルの方針(m5a-plan 4.3b、4.4)

### 2.1 出力ごとの決定

スキャンアウトの表と独立。上から先に当たる。

| 順 | 条件 | 望み | タイル | 理由 |
|---|---|---|---|---|
| 1 | カーソルが隠れている | なし | 描かない | `Hidden` |
| 2 | `[cursor] plane = false` | 合成 | 描く | `Disabled` |
| 3 | `capture == Embedded` | 合成 | 描く | `EmbeddedCapture`(12 の 7) |
| 3a | (M6 のおまけ。m6-plan 4.8)この出力でポリシーの置き換えのカーソルが見える(`CursorFacts::Decorated`) | 合成 | 描く(置き換えの絵。C3) | `Decorated` |
| 4 | `blends_in_code_space` が偽(HDR) | 合成 | 描く | `HdrOutput` |
| 5 | `transform != Normal` | 合成 | 描く | `Transform` |
| 6 | `cursor_plane` がない | 合成 | 描く | `NoPlane` |
| 7 | 同じ点で続けて取れなかった休みの中(10 フレーム) | 合成 | 描く | `Resting(点)` |
| 8 | `plane_fit` が通らない(2.2) | 合成 | 描く | 2.2 の理由 |
| 9 | ほか | プレーン(`ALLOW_CURSOR_PLANE_SCANOUT`、`cursor_throttled` なら `SKIP_CURSOR_ONLY_UPDATES`) | 取れたら描かない、取れなければ同じ提示の前に描く | `Plane` / `NotTaken(点)` |

- 注(2026-10-29、M6 の波 4a の作業者 C2。m6-plan 4.8 と 12 の 27、judgment-log 81.3): 行 3a を足した。置き換えが見える出力でだけプレーンを使わない(ほかの出力では置き換えは見えず、普通のカーソルも隠れるので行 1)。**飾り(DECORATE)はこの表の判定を変えない**(普通のカーソルはプレーンのまま): 飾りは普通のカーソルの下(背後と外側)に描く契約で、cursor plane は primary の上なので、プレーンでも合成(行 2–8)でもタイルの飾り → カーソルの順で見え方が同じ(描くのは C3)。飾りが見える出力は 1.2 の行 7a で primary を合成する。行 1 の「隠れている」はクライアントが隠したときで、そのときデコレーションカーソルも出さない。L0 は `output::planes::tests` の 2026-10-29 の 5 本(行の単独、行の順、10368 の組 × 飾りと置き換えで I1–I11)。
- 後処理(zoom、fisheye)の間もプレーンを望んでよい: bdf5e81 の encode はタイルのカーソルを歪めない(`crates/koke-render/src/frame.rs:81-82`)ので、プレーンでも合成でも見え方は同じ(J-1336)。
- 10 ビットの SDR の出力はプレーンを望んでよい(3 の 2。量子化と縁の差は L3 の許容差)。
- 行 7 の休みは m5a-plan 4.4 の「同じ点で続けて落ちる出力は 10 フレームの間プレーンを望まない」。「続けて」は 2 フレーム続けて同じ点で落ちたとき(J-1337)。
  - 注(2026-10-15、P1 の結論。決めるのは C1): 本番の点は patch なしではいつも `Unknown`(2.3 の注)なので「同じ点」は効かない。1 回だけの断りでもプレーン ↔ primary の移りで全面の描き直しが 3 回(入り、出、残りのバッファの追いつき)かかり、取る / 断るが交互に続くと休みに入らないまま毎フレーム全面になる。推奨は「直近 10 フレームに `NotTaken` が 2 回」で 10 フレーム休む(`docs/research/evidence/m5a-p/P1.md` の 6 の 7)。
  - 注(2026-10-15、P1 の結論): 9 行の「取れなければ同じ提示の前に描く」は Smithay の `render_frame` の中で起きる(割り当てが先、primary の描画が後。取れなかったカーソルは同じ描画に入り、`CursorElement::draw` がタイルに描く)。kokeWM は望む行(9 行)で `Kind::Cursor` と `show_cursor(None)` にし、望みが変わったらカーソルの commit を進める。
  - 注(2026-10-15、M5a の波 2 の C12。決めた): 行 7 の休みは「直近 10 の queue したフレームに `NotTaken` が 2 回」で、次の 10 の queue したフレームの間(`OutputRenderState` の `CursorRest`。`cursor_rest()` が `OutputFacts.cursor_rest` で、点は最後の断りの点)。数えるのは queue したフレームだけで、`NotTaken` のほか(`OnPlane`、`OnOverlay`、作り直しの後の `Composited`、`NotOffered`)は断りのないフレーム。休みの間の断りは数えず、休みが明けると窓は空から。新しいモード、スケール、変換(`reconfigure`)で休みも窓も捨てる。行 9 の旗はフレームの commit(`PlaneFlags.cursor`)がそのまま要素の `Kind` を決め(`CursorPlaneOffer`)、カーソルを埋め込むキャプチャが相乗りするフレームは旗によらず差し出さない(行 3 の守り。J-1720、J-1721)。

### 2.2 `CursorSource::plane_fit`(L0 の表)

| 源 | 条件 | 結果 |
|---|---|---|
| テーマの画像 | 出力ごとの物理の大きさの画像(1 テクセル 1 物理画素。ADR-009 決定 1)が、プレーンの最大の大きさ以下 | 通る(`Memory` の ARGB8888) |
| テーマの画像 | 大きい(`[cursor] size` は 256 まで受ける(`core/config/mod.rs:185-190`)ので、スケール 1.5 の DP-2 では 171 を越える size が 256 を越える) | `TooLarge` |
| クライアントの surface | subsurface がある | `SurfaceTree` |
| クライアントの surface | dmabuf | `Dmabuf` |
| クライアントの surface | shm で ARGB8888 でない(XRGB8888 を含む) | `Format` |
| クライアントの surface | `ScanoutEligibility` が `Eligible` でない(色を管理する、straight か optical の α、representation の metadata。M5b の W5) | `Ineligible(ScanoutBlock)` |
| クライアントの surface | バッファの物理の大きさ ≠ 要素の物理の大きさ(`buffer_scale` か viewporter の拡大) | `Scaled` |
| クライアントの surface | プレーンの最大の大きさより大きい | `TooLarge` |
| クライアントの surface | ほか | 通る(`Wayland(buffer)`) |

- 判定の順は表の上から。XRGB8888 を `Format` にするのは、Smithay の写しの道 `copy_element_to_cursor_bo` が ARGB8888 だけを受けるため(m5a-plan 1.1 の「カーソル」の行)。
- 注(2026-10-15、M5a の波 1 の D2): 2.2 は `elements::cursor` の `CursorSource::plane_fit` でなく、`output::planes` の中で `CursorFacts` から判定する(`output` から `elements` へ依存しないため。C1 の `CursorSource` が `CursorFacts` を出す)。理由は `CursorReason::Misfit(CursorMisfit::{SurfaceTree, Dmabuf, Format, Scaled, TooLarge})`。大きさは幅と高さのどちらかがプレーンの最大を越えると `TooLarge`(等しいものは通る)。
- 注(2026-10-15、M5a の波 2 の C12): 源 → `CursorFacts` は `app::cursor::facts::cursor_facts(snapshot のカーソル, 出力の scale)`。テーマの画像は `Theme { size }`(出力ごとの画像の画素の大きさ)、cursor surface は木の中のバッファのある surface の数(2 つ以上で `tree`)、最初のもののバッファの種類(shm の ARGB8888 / ほかの shm と single-pixel など / dmabuf)、バッファの大きさ(変換の前)と見せる大きさ(論理の大きさ × scale、半分は 0 から遠い方へ)。バッファのない木は `Hidden`。表にない「切り抜きか変換で、大きさがたまたま合う」バッファ(正方形の回転、ちょうどの拡大の切り抜き)は事実では通るが、要素が storage を出さないのでプレーンは取らない(`NotTaken`、休みで抑える。J-1723)。要素の storage は Smithay の速い道 `copy_element_to_cursor_bo`(`renderer_pixman` なし)が受けるものだけ: 1 つの部品で、テーマの画像の ARGB8888 の memory か、バッファを丸ごと正立で 1 画素 1 物理画素に見せる shm の surface。
- 注(2026-10-15、CP-M5a-2 の B1-1): 要素の storage を出す shm の surface は、ARGB8888 で行が詰まったもの(stride = 幅 × 4。プールの中の始まりの位置は問わない)だけ。Smithay の写しは src の stride のバイトを 1 行ずつ写して stride を検べないので、詰め物のある行は詰め物が画素として見え、BO の stride より長い行はコンポジタの panic になる。事実(`CursorFacts`)は stride を読まないので、この表は通し、プレーンが `NotTaken(Copy)` で取らず同じ描画で合成する(J-1860)。

- 注(2026-10-21、M5b の波 4 の作業者 W5H3。m5b-plan W5、3 の 23、ADR-029 決定 27、PR-20): 表に「クライアントの surface | `Format` の後で、`ScanoutEligibility` が `Eligible` でない(色を管理する、straight か optical の α、representation の metadata) | `Ineligible(ScanoutBlock)`」の行を足した(`Scaled` の前)。`CursorFacts::Surface` は窓の surface と同じ `color: ScanoutEligibility` を持つ(`app::cursor::facts` が `app::color::scanout_eligibility` で求める。テーマの画像はコンポジタの物で、いつも恒等)。stats の名は `MisfitColor`。HDR の出力は 2.1 の行 4 の `HdrOutput` のまま(ADR-009 決定 1。色の行より前)。

### 2.3 取れなかった点(`NotTaken`)

| 点 | Smithay の所(`SU/backend/drm/compositor/mod.rs:3022-3266`) | 注入(FakeScanout) |
|---|---|---|
| `Claim` | プレーンの claim が取れない | あり |
| `Allocate` | GBM の BO の確保 | あり |
| `Export` | FB の export | あり |
| `Copy` | CPU の写し | あり |
| `Test` | TEST_ONLY の commit | あり |
| `Unknown` | 点を結果と trace から読めない | なし(読めないことを L2 で別に見る) |

- 注(2026-10-15、P1 の結論): Smithay の `try_assign_cursor_plane` は `Option` を返し、`RenderFrameResult` のカーソルの要素の状態は理由のない `Rendering` なので、patch なしの本番の点はいつも `Unknown`(点はログの文にだけ出る: 大きすぎと claim と写しは trace、BO と FB は debug、TEST は info、フレーム全体の TEST は trace)。上の 5 つの点は FakeScanout の注入の名にとどまる。点を読む小さな patch を足すかは C1 で決める(戻りの形には効かない)。フレーム全体の TEST(`:2082-2147`)が戻すのも同じ道で、表にない 6 つ目の点。P1 の FakeScanout の模型(`set_cursor_plane(CursorPlane::{Absent, Takes, Refuses})`)は点を持たない。
- 注(2026-10-15、M5a の波 2 の C12。決めた): 点を読む Smithay の patch は足さない(J-1726)。本番の点は `Unknown` のまま(休みの鍵は点を見ない。見える化は `NotTaken` の数で足りる)。FakeScanout の写しの模型(`copy_cursor_like_smithay`)が Smithay の速い道の条件で写せないカーソルは `Copy` で取らない。

## 3. 直接スキャンアウト、保持、feedback(m5a-plan 4.5)

### 3.1 取れた結果(`PlaneOutcome`)の作り

`kms` の中で Smithay の `RenderFrameResult` から作り、Smithay の型を外に出さない。

| Smithay | `PlaneOutcome` |
|---|---|
| `primary_element` が `Swapchain` | `primary: Composited` |
| `primary_element` が `Element`(その要素の `Buffer`) | `primary: Scanout(Id, Buffer)`(sync はその要素から。今の `kms.rs:180-182` の誤りを除く) |
| overlay のプレーンの要素 | `overlays: Vec<(Id, Buffer)>` |
| カーソルのプレーンの要素がある | `cursor: OnPlane` |
| カーソルの要素が primary に描かれた(望んだのに) | `cursor: NotTaken(点)`(2.3) |
| カーソルを望まなかった | `cursor: Composited` か `None`(隠れている) |
| `RenderElementPresentationState::ZeroCopy` | `states[id] = ZeroCopy` |
| `Rendering { reason: None }` | `states[id] = Rendering(None)` |
| `Rendering { reason: Some(FormatUnsupported) }` | `states[id] = Rendering(FormatUnsupported)` |
| `Rendering { reason: Some(ScanoutFailed) }` | `states[id] = Rendering(ScanoutFailed)` |
| `Skipped` | `states[id] = Skipped` |
| カーソルの要素が overlay のプレーンの要素にある(P1 の 6 の 5) | `cursor: OnOverlay`(見せ方は D5) |

- 注(2026-10-15、M5a の波 1 の D1。J-1585、J-1592): 実装の名は `PlaneOutcome { primary: Composited \| Scanout(ScannedOut { id, buffer }), overlays: Vec<ScannedOut>, cursor, elements: Id → ElementOutcome }`(`core/output/scanout_planes.rs`)。カーソルの行は、見える前の `Kind::Cursor` の要素の行き先で決める(`kms::cursor_outcome`): カーソルプレーン → `OnPlane`、overlay → `OnOverlay`、primary に描かれた → 旗がカーソルプレーンを許していれば `NotTaken(Unknown)`、許していなければ `Composited`(作り直しの後の合成。休みの鍵に数えない)、見える要素がない → `NotOffered`(表の `None`。チェーンは隠れたカーソルと、プレーンを望まずに `Unspecified` で合成されたカーソルを区別できない。区別は望む道と組で app がする)。要素の状態は `elements[id]`(表の `states[id]`)で `ZeroCopy`、`Rendering(Option<FormatUnsupported \| ScanoutFailed>)`、`Skipped`。primary の要素のフレームは GPU の仕事がなく、sync は signaled。取れた結果は `PresentedFrame` でなく `PresentOutcome::Queued` の 2 つ目と `FrameOutcome::Queued.planes` で渡る。

### 3.2 保持の状態の移り(`app::scanout_holds`。F2 の (1) の表の 1)

状態は出力・プレーン・保持の項ごと。`無` は項がない(落とした)。退役の証拠は `ReplacedBy(FrameId)` と `Disabled` の 2 つだけで、ほかの落としは「KMS に届いていない」項だけ(Prep)。

| 事象 | `Prep` から | `Queued(n)` から | `OnScreen(k)` から | `Unknown(k)` から |
|---|---|---|---|---|
| H-E1 draw で取れた(フレーム n) | 前の `Prep` は落とし、新しい `Prep` | —(保留のフリップの間は draw しない。`DrmPresenter` が断る) | そのまま | そのまま |
| H-E2 queue が通った(n) | `Queued(n)` | — | そのまま | そのまま |
| H-E3 queue が断られた(EACCES、EBUSY、`Inactive`)、draw の後に queue せず落とした | `無`(KMS に届いていない) | — | そのまま | そのまま |
| H-E4 n のフリップ(同じプレーン) | — | `OnScreen(n)` | k < n なら `無`(`ReplacedBy(n)`) | `無`(`ReplacedBy(n)`) |
| H-E5 n のフリップで、そのプレーンを使わなかった(合成に戻った、プレーンを消した) | — | — | `無`(`ReplacedBy(n)`) | `無`(`ReplacedBy(n)`) |
| H-E6 遅れて来る古いフリップの事象(abandon の前の時刻) | そのまま | そのまま | そのまま | そのまま(`core/app/tty/wake.rs` の規則で無視) |
| H-E7 `abandon_flip`(起床で 3 refresh 待った後)、suspend と起床 | — | `Unknown(n)` | `Unknown(k)` | そのまま |
| H-E8 DPMS の消しの commit が済んだ(`turn_off`) | `無` | —(`turn_off` は保留のフリップがない間だけ) | `無`(`Disabled`) | `無`(`Disabled`) |
| H-E9 抜きの消しの commit が通った、全部の出力の消し | `無` | — | `無`(`Disabled`) | `無`(`Disabled`) |
| H-E10 抜きの消しの commit が断られた、KMS が connector を失った | `無` | `Unknown(n)` | そのまま(`Unproven`) | そのまま(`Unproven`) |
| H-E11 H-E10 の後に、その CRTC を含む構成の commit が通った、装置を閉じた | — | — | `無`(`Disabled`) | `無`(`Disabled`) |
| H-E12 VT の pause | — | そのまま(`Unproven`) | そのまま(`Unproven`) | そのまま(`Unproven`) |
| H-E13 VT の activate と resume の最初のフリップ(m) | — | `無`(`ReplacedBy(m)`) | `無`(`ReplacedBy(m)`) | `無`(`ReplacedBy(m)`) |
| H-E14 色の切り替えの commit(modeset。ADR-008)が済んだ、resume の activate の色の書き込みが済んだ | `無` | — | そのまま(証拠でない) | そのまま(証拠でない) |
| H-E15 作り直し(`LostRetired`) | そのまま | そのまま | そのまま | そのまま(KMS の側。ADR-021 決定 6) |
| H-E16 `LostUnproven` | そのまま | そのまま | そのまま | そのまま(何も放さない。ADR-021 決定 11) |
| H-E17 正常の終わり | `無` | `無`(`Disabled`) | `無`(`Disabled`) | `無`(`Disabled`。全部の CRTC を消すか fd を閉じた後) |
| H-E18 `Stop::Fatal` | fd と一緒に落とす | 同じ | 同じ | 同じ |
| H-E19 surface の破棄、client の切断 | そのまま | そのまま | そのまま | そのまま(保持は `Buffer` の写しを持ち続ける。退役の後に最後の写しが落ちる) |

- 保持は自分で `wl_buffer.release` も release point の signal もしない。どちらも `Buffer` の最後の写しが落ちたときに出る(Smithay の frame の状態、`ClientBuffersInFlight`、ほかの出力の保持、M4 の層とスナップショットの待ちの入力(`VkRenderer::take_submitted_inputs`、`core/vk_smithay/renderer/generation.rs:269`)、キャプチャ)。
- H-E4 と H-E5: 同じバッファを次のフレームでもスキャンアウトすると、新しいフレームの項(H-E1)が自分の写しを持つので、古い項が退いても release は出ない。
- H-E14: 色の切り替えの commit(`ColorWriter` のブロックする modeset)はコネクタと CRTC の色の属性だけを書き、プレーンの FB を替えない(`core/backend/tty/color.rs` の頭書き)ので、退役の証拠にならない(J-1338)。切り替えは黒のフレームのフリップを待ってから当てる(`core/output/color_switch.rs`。`WaitingFlip` → `ShowingBlack` → `Apply`)ので、普通の切り替えではその黒のフリップが H-E5 で項を退かせ、H-E14 のときに項は残っていない。残るのは resume の activate の書き込み(pause の前のバッファがまだプレーンにある)で、それは H-E13 の最初のフリップで退く。HDR の間はスキャンアウトしない(1.2 の行 4)ので、その後の項はできない。
- 注(2026-10-15、M5a の波 1 の H1。`core/app/scanout_holds.rs`): 実装は 1 つの出力に 1 つの `ScanoutHolds` で、事象はメソッドにした: H-E1 `drawn`、H-E2 `queued`、H-E3 と H-E14 `not_queued`(色の切り替えの commit は証拠でなく、そのときの `Prep` は queue されなかった draw なので H-E3 と同じ)、H-E4、H-E5、H-E13 `flipped`、H-E7 `flip_abandoned`(suspend と起床も)、H-E8、H-E9、H-E11、H-E17 `disabled`、H-E10 `disable_unproven`。持ち続けるだけの行(H-E12、H-E15、H-E16、H-E19)はメソッドを持たない(呼ぶものがない)。H-E18 は `ScanoutHolds` を落とすこと。細かくしたもの: (1) `flipped(n)` は待っているフレーム(最後の `queued` の n)のフリップだけを証拠にし、ほかの ID(H-E6 の遅れて来る事象、`abandon_flip` の後に来るもの、同じ事象の 2 度目)は何もしない(呼ぶ側の時刻の規則と重ねた守り。持ち続けるのは安全の側)。(2) n のフリップは、n の項を `OnScreen(n)` にし、n より前のどの項(`Queued`、`OnScreen`、`Unknown`。どの面でも)も `ReplacedBy(n)` で退かせる(1 つのフリップは出力の全部の面を新しく決める。H-E4 と H-E5 は同じ規則)。面(`ScanoutPlane::{Primary, Overlay}`)は知らせるだけ。(3) `—` の升目の振る舞いは決めてある(`DrmPresenter` の断りで起きないが、起きても放さない側): 待つフリップのある間の `drawn` は `Prep` だけを替え、`queued(m)` は前の `Queued(n)` を残して待つフレームを m にし(m のフリップで退く。H-E13 の Queued の升目と同じ)、`disabled` は `Queued` も `Disabled` で退かせる(H-E17)。(4) `disable_unproven` と `flip_abandoned` と `disabled` は待つフリップを忘れる(後から来たそのフリップは (1) で無視)。L0 の試験は表の升目(`—` を除く)と proptest、L2 は 3.3 の筋書きのうち保持の側で書ける (1)–(7)、(9)–(13)((5) と (9) は `gpu-tests`。(2)、(3)、(8) の提示部の側は D3)。

### 3.3 保持の 13 の筋書きと表の升目

m5a-plan 4.5 の筋書き(L2)が、どの升目を通るか。F2 の状態の移りの表(全部の升目)は、この 13 で覆えない升目を単独の L2 で足す。

| 筋書き | 通る升目 |
|---|---|
| (1) 全画面のクライアントが次のバッファを commit した直後に前のバッファを使い直す | H-E1、H-E2、H-E4 |
| (2) スキャンアウトから合成へ | H-E5 |
| (3) 合成からスキャンアウトへ | H-E1、H-E2、H-E4(`Queued` から) |
| (4) commit の失敗と `abandon_flip` | H-E3、H-E7、次のフリップで H-E4 / H-E5 |
| (5) 明示の同期の release point | H-E4(release point は最後の写しで) |
| (6) 注入のロストと `LostUnproven` | H-E15、H-E16 |
| (7) 同じバッファを 2 つの出力でスキャンアウトと合成 | 出力ごとの H-E4 と `ClientBuffersInFlight` |
| (8) 同じ出力でスキャンアウトとキャプチャの GPU の読み | キャプチャの始まりで H-E5(1.2 の行 2) |
| (9) 同じ `wl_buffer` の再 commit と違う release point | H-E1 と H-E4 の注 |
| (10) surface の破棄と client の切断 | H-E19 |
| (11) overlay → 合成で、置き換えのフリップの後も GPU が読んでいる | H-E5 と `ClientBuffersInFlight` |
| (12) DPMS で消して `Disabled` で回収(census が 0) | H-E8 |
| (13) 抜きの消しの commit の失敗で持ち続け、次の構成で回収 | H-E10、H-E11 |

単独で足す升目: H-E6(古い事象)、H-E9(全部の出力の消し)、H-E12 と H-E13(VT)、H-E14(色)、H-E17(正常の終わり)。

- 注(2026-10-15、M5a の波 2 の D3): 提示部の側の筋書きは `core/app/output_planes/tests.rs` の L2(Fixture の全画面の dmabuf の窓、`OutputRenderState` と `DrmPresenter<FakeScanout>`、`OutputPlanes`)。(1) と (3) は `a_fullscreen_dmabuf_is_scanned_out_held_and_retired_by_the_next_flip`、(2) と (8) は `a_capture_composites_the_next_frame_and_its_end_scans_out_again`、(4) と (12) は `an_abandoned_flip_keeps_the_hold_and_a_turn_off_retires_it`。TTY の道全体(本物の `TtyApp`、GPU、FakeScanout の primary)は `core/app/tty/gpu_tests/scanout.rs`。TTY の結線(`presented` の `drawn` と `queued`、`on_vblank` の `flipped`、起床の `flip_abandoned`、DPMS の `disabled`、head の手放しの drop の順)は `core/app/tty.rs`、`app/tty/heads.rs`、`app/tty/power.rs`、`app/tty/wake.rs`。H-E10(断られた消し)は結んでいない(ADR-028 の追記「M5a の波 2 の D3 と D4」の 4)。
- 注(2026-10-15、M5a の波 3 の作業者 D5P): 提示部の側の筋書きを足した(同じ L2、試験のクライアントは dmabuf の `wl_buffer.release` を数えるようにした): (1) のクライアントの側(`a_replaced_buffer_is_released_at_the_flip_that_retires_its_hold`)、(6) 作り直しの後の強いた合成のフリップまで保持を持つ(`a_rebuild_keeps_the_holds_until_the_composited_frame_flips`)、(7) 片方の出力でスキャンアウト、もう片方で合成(`a_buffer_scanned_out_on_one_output_and_composited_on_another_waits_for_both`)、(10) 窓の破棄(`a_destroyed_window_keeps_its_buffer_held_until_the_next_flip`)、(11) overlay → 合成(`a_video_back_to_composition_is_released_after_the_gpu_reads_it`)。(5) と (9)(明示の同期の release point)は保持の側の H1 の `gpu-tests`(syncobj に DRM の装置が要る)に残し、(13)(H-E10)は結線がない(X1)。TTY の道の overlay は `core/app/tty/gpu_tests/scanout.rs` の `a_video_subsurface_is_scanned_out_on_an_overlay_plane_of_the_head`。

- 注(2026-10-16、M5a の波 4 の作業者 F2。cp-m5a-2-review の B2-2): (13)(H-E10、H-E11)を TTY の head に結んだ。head を手放すとき chain の前に提示部の `turn_off` で CRTC を消し、通れば `disabled`(H-E9)、断られた、フリップ待ちで消せない、セッションがないときは `disable_unproven`(H-E10)で、まだ見えうるバッファの保持だけを `DrivenHeads` に残し(chain は落とす)、その CRTC を新しく設定した構成の最初のフレームの commit、activation、終わりで `disabled`(H-E11)。TTY の道全体の筋書き(本物の `TtyApp`、GPU、FakeScanout)は `core/app/tty/gpu_tests/state_tables.rs`(手放し、断られた消し、pause の間の手放し、VT、作り直し、DPMS、遅れて来るフリップの事象、queue の断り、`LostUnproven`、IPC の注入の点、20 回の作り直しの census)。

### 3.4 feedback の選び(D4)

surface の primary の出力(`update_surface_primary_scanout_output`。Smithay の既定の比べ方)で選ぶ。上から先に当たる。

| 順 | その primary の出力での surface | 送る feedback |
|---|---|---|
| 1 | primary の出力がない(どの出力にも見えていない、出力が消えた) | render だけ |
| 2 | `Skipped`(見えていない) | 前のまま |
| 3 | 方針で資格がない(1.2 の行 1–7 のどれか、1.3 の行 2–4) | render だけ |
| 4 | 候補でない(1.3 の行 1、5、6) | render だけ |
| 5 | `ZeroCopy` | scanout の tranche、render の tranche の順 |
| 6 | `Rendering(FormatUnsupported)`、`Rendering(ScanoutFailed)` | scanout の tranche、render の tranche の順 |
| 6a | `Rendering(None)` で、バッファ(dmabuf)が primary の swapchain と違う形式か修飾子(2026-10-15 の CP-M5a-2 の B2-3 で足した。下の注) | scanout の tranche、render の tranche の順 |
| 7 | `Rendering(None)` | render だけ |

- 送るのは選びが前と変わったときだけ。作り直しの後は新しいレンダラの formats で tranche を作り直し、同じなら送らない。
- scanout の tranche: target の装置は primary の node、`TrancheFlags::Scanout`、formats は (primary か overlay の IN_FORMATS)∩(レンダラが sample できる dmabuf の formats)を形式と修飾子の組で。CCS の修飾子は K0 の (6) の結果で入れるか決める。render の tranche は今の `core/app/dmabuf.rs` のもの(render の node、レンダラの formats)。
- ネストは render の tranche だけのまま(`nested_dmabuf_feedback_render_only`)。
- 注(2026-10-15、M5a の波 2 の D4。`core/app/dmabuf.rs` の `OutputFeedback`、`choose`、`scanout_formats`): 行 2–7 は `choose(評決, 要素の取れた結果)`(行 2 の `Skipped` が評決より先)。行 1 は出力ごとの「前に試した surface」を、候補でなくなったとき(行 4 も)と出力が消えたとき(DPMS の消し、手放し)に、ほかの出力が primary の出力になっていなければ render に戻すことで当てる。scanout の tranche の候補は方針が試す primary の候補の surface だけ(overlay の候補は D5)で、ほかの surface は global の既定(render)のまま。primary の出力は Smithay の `update_surface_primary_scanout_output` に、見えた要素はどれも面積 1 として渡す(kokeWM の取れた結果は面積を持たない)。scanout の tranche の formats は primary のプレーンの IN_FORMATS(`core/backend/tty/card.rs` の `primary_plane_formats`。IN_FORMATS がなければ暗黙の修飾子)とレンダラの dmabuf の formats の (fourcc, 修飾子) の交わりで、overlay の IN_FORMATS は D5、CCS は除かない(K0 の (6) で見直す)。作り直しは同じ formats を求める(`Runtime::keeps_formats`)ので、feedback は作り直しをまたいで同じ。Smithay の primary の割り当ては swapchain と同じ形式と修飾子だけを取り、違えば理由なし(`Rendering(None)`、行 7)なので、最初のバッファが swapchain と違うクライアントには scanout の tranche が送られない(S9-1 で見る)。
- 注(2026-10-15、CP-M5a-2 の直しの束 B2。B2-3。judgment-log 33 章の J-1866–J-1873): 上の注の最後の文(最初のバッファが swapchain と違うクライアントには scanout の tranche が送られない)を直した。(1) primary の scanout の tranche の formats は、IN_FORMATS ∩ レンダラの formats のうち、primary が swapchain のバッファの形式で取れる組だけ(`app::dmabuf::primary_scanout_formats`、`primary_takes`: fourcc を不透明にしたものと修飾子が swapchain のバッファのものと同じ。XR24 の swapchain なら同じ修飾子の AR24 も、IN_FORMATS にあれば入る)。Smithay は `ALLOW_PRIMARY_PLANE_SCANOUT_ANY` なしでは primary にほかの組を取らない(`SU/backend/drm/compositor/mod.rs:2993-3007`)ので、それまでの tranche はこの道が取らない組も勧めていた。(2) swapchain の形式は `ScanoutChain::swapchain_format`(各フレームが示したもの: 合成ならそのバッファ、primary がクライアントのバッファを取ったならその不透明にした形式)で、変わったら scanout の feedback を作り直す。分からない間は scanout の tranche はない(render)。(3) 行 6a: 方針が試し(`Try`)、Smithay が理由なしで合成し、surface の dmabuf が swapchain と違う組なら scanout の tranche(`choose` の 3 つ目の入力)。同じ組で理由なしなら行 7 のまま render(J-1761 の 1 往復はそのまま。形式でないほかの理由が続くと往復がありうる: J-1869)。順の L2 は `core/app/dmabuf/tests.rs` の `a_client_in_another_format_gets_the_swapchains_pair_and_is_scanned_out_once_it_changes`(違う修飾子 → scanout の tranche は swapchain の組だけ → 替える → `ZeroCopy` が続き、送り直しがない)。FakeScanout は Smithay のこの比べを写した。

- 注(2026-10-15、M5a の波 3 の作業者 D5P): (1) **行 2a**(J-1761): 方針が `Try` とした候補でも、そのフレームが候補の面を許さずに描かれた(提示部が合成を強いた: 作り直しの後の `composite_next`、VRR を運ぶ保険の合成)なら前のまま。取れた結果に、そのフレームを描いた旗 `PlaneOutcome::allowed` を chain が書き、`choose(評決, 取れた結果, 面を試したか)` が読む。作り直しや VRR の切り替えのたびの render → scanout の 1 往復がなくなる。(2) feedback を送る surface は、primary の候補に overlay の候補(D5)を足した(`app::output_planes::Judged`。面ごとに許されたかを持つ)。overlay の候補の scanout の tranche も primary のプレーンの IN_FORMATS から作る(overlay の IN_FORMATS は読まない。M5a の源は 8 ビットの RGB だけで、A770 の overlay の RGB の形式は primary と同じと読む。推論。S9-1 で取れた面の列を見る)。2 つの出力にまたがる動画の primary の出力は今までどおり面積 1 の比べ(J-1750)。
- 注(2026-10-15、M5a の波 3 の統合。J-2034): 1 つ目のコミットの B2-3(行 6a、swapchain の形式の primary の tranche)と D5P(行 2a、overlay の候補)を合わせた。選びは `choose(評決, 取れた結果, 面を試したか, 形式が違う)` で、行 2a が行 6a より先。「形式が違う」は primary の候補だけが持つ(overlay のプレーンに swapchain はなく、overlay の理由なしの断りは render のまま)。scanout の tranche は primary の候補が swapchain の形式で取れる組、overlay の候補が共有の組(primary の IN_FORMATS ∩ render。J-1904)。

- 注(2026-10-16、M5a の波 4 の作業者 LEF。cp-m5a-2-review の B2-4、B2-6。J-2167、J-2168): 行 1 の「primary の出力がない」は、旧出力が離した surface を、ほかの出力の最後の申し出(その出力が primary の出力なら送る feedback と、そのフレームの見え方。surface の `SurfaceFeedback`)を Smithay の比べ方に通して決め直してから当てる: ほかの出力が見せていれば、その出力が primary の出力になり、その申し出をすぐ送る(移り先が先に描いた場合。前は次の queue まで render のまま)。見せていなければ、断っていれば render。選んだ feedback は surface に残り、feedback を後から求めたクライアントはそれを受ける(`new_surface_feedback`。前は global の既定の render)。
- 注(2026-10-22、CP-M5b-4 の直しの作業者 K3。cp-m5b-4-review の K3-1。judgment-log 53.4 の J-3081–J-3083): 出力が判じたのに、そのフレームが自分の id の要素で見せなかった surface(曲線の下の 2 つ以上の surface の窓は生のレイヤ 1 つで描かれる、CP-M5b-0 の D-2。方針は `Layer` で、要素はレイヤのものだけ)は、Smithay の比べ方でその出力が primary の出力を外し、primary の出力がなくなる。選び(行 3)が render なら、行 1 として離したときと同じに渡す(ほかの出力の申し出、なければ render。`OutputFeedback::hand_over`)。前は primary の出力がその出力でないので何も送らず、scanout の tranche が残り、後から求めたクライアントもそれを受けていた(ADR-028 決定 11 に反する)。ほかの出力が primary の出力なら送らない。L0 は `core/app/dmabuf/tests.rs` の `a_candidate_no_longer_shown_under_its_id_gets_the_render_tranche`、L2 は同じ所の `a_subsurface_drawn_in_its_windows_raw_layer_gets_the_render_tranche`(FakeScanout。GPU が作るレイヤは場面に置いて写す)。

## 4. VRR(m5a-plan 4.6)

### 4.1 モード

| `outputs.toml` の `vrr` | vrr_capable と範囲 | 求め |
|---|---|---|
| どれでも | vrr_capable が 0、prop がない(HDMI)、範囲が読めない | 求めない(INFO 1 回。範囲が読めないのは WARN 1 回) |
| `off` | 読めた | 求めない |
| `on-demand`(既定) | 読めた | 4.2 のきっかけで |
| `always` | 読めた | 禁止(4.2 の行 1–4)のほかはいつも |
| `on-demand` で切り替えに modeset が要る出力(K0 か実行時の初回の `NeedsModeset`) | 読めた | 12 の 4 の落ち先(推奨 `always` として扱う。記録と `kokectl output status`) |

- `outputs.toml` はモニタの識別ごとのプロファイル(`core/app/profiles.rs`)なので、`vrr` はプロファイルの欄に足し、`kokectl output vrr` は今の `Overrides` に入れる(J-1339)。
- 注(2026-10-15、M5a の波 3 の V3。ADR-028 の追記「M5a の波 3 の V3」): 作った(`OutputSettings.vrr`、`OutputWishes::vrr_mode`、`app::vrr::mode_ask`)。最後の行の落ち先は、モードが on-demand でも always でも「禁止を当てずいつも入」(`pinned`)にした: 禁止の切は試しなしでは届かず、次の modeset が運ぶとその後は戻らないため。off は切。力のない head でも方針は回るが、`HeadVrr::wanted` が力で絞る(ログは力のある head だけ)。

### 4.2 OnDemand のきっかけと禁止(`app::vrr`)

その出力について、上から先に当たる。

| 順 | 条件 | 中身の求め(`content_requests_vrr`) | 種類 |
|---|---|---|---|
| 1 | 出力が止まっている(DPMS で消えた、head がない)、セッションが非 active | 偽 | 禁止(すぐ) |
| 2 | lock の間 | 偽 | 禁止(すぐ) |
| 3 | 色の移り(HDR の切り替えの途中) | 偽 | 禁止(すぐ。移りの modeset に望みを含める) |
| 4 | 概観(M4 の expo、switcher、cube の概観のモード)の間 | 偽 | 禁止(すぐ) |
| 5 | フォーカスのある窓が `[[vrr.rule]]` の `vrr = "off"` に合う | 偽 | 普通(500 ms) |
| 6 | いちばん上に見えている窓が全画面 | 真 | 普通 |
| 7 | フォーカスのある窓が `[[vrr.rule]]` の `vrr = "on"` に合い、その出力に見えている | 真 | 普通 |
| 8 | フォーカスのある窓が content-type `game` で、その出力で全画面か最大化 | 真 | 普通 |
| 9 | ほか | 偽 | 普通 |

- 注(2026-10-15、M5a の波 3 の V3): 作った(`app::vrr::content_ask`、`State::vrr_facts`)。読み方: 行 1 は表のとおり禁止(VT の往復と DPMS の後は点ける modeset がその時の望みを運ぶ: 抜けから 1 秒の cooldown の中なら切で、cooldown の後に非 modeset の試しで戻る。それより長い往復では方針が描画の前に入り、modeset が入を運ぶ。V3 の軽い見直しで正した)。行 4 はその出力に見せている概観だけ。行 5 と 7 はフォーカスのある窓がその出力に見えているときだけ(表の頭の「その出力について」)。行 6 は窓の重なり(`front_fullscreen`。layer の surface は数えない)。行 8 は根の surface の committed な content type。色の移りは `HdrDriver::switching()`。

### 4.3 debounce と cooldown(`output::vrr`。L0 の状態機械)

状態: `Out`(抜けている)、`In`(入っている)、`Leaving(since)`(普通の偽が始まった)、`Cooldown(until)`(抜けた後の再入りの待ち)。望み `desired_vrr` は `In` と `Leaving` で真。

| 事象 | `Out` | `In` | `Leaving(s)` | `Cooldown(u)` |
|---|---|---|---|---|
| 求めが真になった(普通) | `In` | — | `In` | そのまま(u に `In` へ) |
| 求めが偽になった(普通) | — | `Leaving(now)` | — | — |
| 時刻 ≥ s + 500 ms(偽が続いた) | — | — | `Cooldown(now + 1 s)`(抜ける) | — |
| 時刻 ≥ u | — | — | — | 求めが真なら `In`、偽なら `Out` |
| 禁止が始まった | `Out` | `Cooldown(now + 1 s)`(すぐ抜ける) | `Cooldown(now + 1 s)` | そのまま |
| 禁止が外れた | 求めで「求めが真になった」を当てる | — | — | そのまま(cooldown に従う) |

- 時系列の試験(L0): lock → 解除 → popup の一瞬(偽が 200 ms)→ 概観 → 色の切り替えを 100 ms ごとに続け、`try_vrr` の呼びの数と順、禁止の間に入らないことを見る。
- 注(2026-10-15、M5a の波 3 の V3): 作った(`output::vrr::VrrDebounce`。L0 は `output/vrr/debounce_tests.rs` と `app/vrr/tests.rs` の時系列)。細部: 「`now + 1 s`」の now は実際に抜けを決めた歩の時刻(遅れて歩いても前の抜けから 1 秒)。500 ms の期限が来た歩は抜けだけをし、その時の求めは次の歩で cooldown の中として当てる。cooldown の中の入りの求めは 1 回だけ告げる(`Waits`、ログ「vrr cooldown」)。cooldown の中の普通の偽と禁止は告げ直しを許す。

### 4.4 VRR の 4 段の状態(F2 の (1) の表の 2)

`D` = `desired_vrr`、`P` = `prepared`(Smithay の `pending.vrr`)、`Q` = `queued`(値と `FrameId`)、`A` = `applied_vrr`(確か)。時計、presentation、カーソルの間引きは `A` だけを読む。

| 事象 | 変わるもの | 注 |
|---|---|---|
| V-E1 `D` が x に変わった(4.3 の後) | `D = x`。`x ≠ A` で `Q` がなければ `KmsOrder` に試しを積む | — |
| V-E2 試しの番(`KmsOrder`)でその CRTC にフリップが保留 | 何も変えない(`Busy`。次のフリップの後に試す) | 4.11 |
| V-E3 Smithay の `current ≠ pending`(ほかの変化が待つ) | 何も変えない(`Busy`) | 3 の 14 |
| V-E4 装置が非 active | 何も変えない(activate の後に試す) | — |
| V-E5 非 modeset の TEST_ONLY が通った | `P = x` | P2 の patch。modeset を予約しない |
| V-E6 非 modeset の TEST_ONLY が断られた | 何も変えない。初回なら `NeedsModeset` を記録し 4.1 の落ち先 | Smithay の状態も変えない |
| V-E7 `P` を運ぶフレーム n の queue が通った | `Q = (x, n)` | — |
| V-E8 その queue が断られた | `P = A`(patch が Smithay の `pending` も戻す)、`Q` なし。次の機会に試し直す | — |
| V-E9 n のフリップ | `A = x`、`Q` なし。推定の窓と時計の履歴を切る | T1、V4 |
| V-E10 n の `abandon_flip` | `Q` のまま。次のどのフリップでも `A = x`(Smithay の `page_flip` はいつも `current.vrr` を書く。`SU/backend/drm/surface/atomic.rs:880-890`) | — |
| V-E11 DPMS で消した | `A` のまま記録(CRTC は消えている)。点ける modeset に `D` を含め、その後のフリップで `A = D` | — |
| V-E12 VT の pause / activate | pause の間は試さない。resume の commit は Smithay の状態を書き直すので、最初のフリップで `A` = Smithay の `current.vrr` | — |
| V-E13 色の切り替えの modeset | 移りの間は禁止(4.2 の行 3)。`DeviceColorKms` は VRR_ENABLED に触れないので、済んだら読み戻し(`ReadBack.vrr_enabled`、`core/backend/tty/color.rs:126`)と `A` を照らし、違えば `A` を読み戻しに合わせて試し直す | — |
| V-E14 構成の modeset(起動、モード、構成の当て) | 終わりの状態に `D` を含める(4.8 の属性の表)。フリップの後に `A = D` | — |
| V-E15 作り直し | 何も変えない(値の変化と `try_vrr` の呼びが増えない) | 4.9 |

- 注(2026-10-15、P2。Smithay の patch 13): `P` を運ぶのは次の page flip(V-E7。差が用意した VRR だけなら `commit_pending` は偽のまま)。V-E8 の「patch が Smithay の `pending` も戻す」は、運んだフリップか commit が断られたときに Smithay が自分で戻す。加えて、まだ運ばれていない `P` は `resume`(Smithay の `reset_state`。V-E12)と `turn_off`(`clear`。V-E11)でも Smithay の側で `A` に戻る。V-E5 の非 modeset の TEST は CRTC の属性だけで、V-E6 の断りは `EINVAL` だけ(ほかの errno は誤りで、`NeedsModeset` に数えない)。`P` が待つ間に描いたフレームは、面の変化がなくても空にならない(CP-M5a-P の直し P1-1。静止画面の V-E7 も運ばれる)。`try_vrr` は描画の前。
- 注(2026-10-15、CP-M5a-P の直しの P3-2): V-E7 の「`P` を運ぶフレーム n」は、ダメージがなくても来る。試しは `DrmPresenter::try_vrr` を通し、V-E5 で `P` が変わったら presenter が次の present に全面の合成のフレームを queue させ(`composite_next`)、方針はその出力のフレームを求める。V-E8 で戻った値は次の機会の試しがまた同じフレームを立てる。止まった画面で OnDemand の期限が切った VRR もこれで届く。

- 注(2026-10-15、M5a の波 2 の V2。ADR-028 の追記「M5a の波 2 の V2」): 事象の当て方。`D` は app の `HeadVrr`(`app::tty::vrr`)、`P`、`Q`、`A` は提示部の `DrmPresenter::vrr()`(`P` = 次の commit が書く値、`Q` = 保留のフレームの `QueuedFrame.vrr` と `FrameId`、`A` = 最後にフリップしたフレームの値)。V-E1: 試しは `D` ≠ `P` のときに `KmsOrder` へ(`Q` があればフリップ待ちで V-E2 になる)。V-E3 と V-E4: `Busy` はその後にフレームが queue されるまで試さない(次の modeset が `D` を運ぶ。`DrmPresenter::want_vrr` と `ScanoutChain::vrr_in_modeset`)、非 active の間の試しは `KmsOrder` が待たせ、activate の後に `Stale` で返って求め直す。V-E6: 初回でなくても `Refused` は `VrrToggle::NeedsModeset`(同じ monitor の間。以後は試さない)。V-E7 の「`P` を運ぶフレーム」は P1-1 の前の面のままのフリップ(GPU の仕事なし)で、P3-2 の全面の合成は外した(描画が空なら全面の合成の保険)。V-E8: 戻した値は次の機会(そのフリップの後)に試し直し、運ぶ queue が 2 回続けて断られたら試しを休む(cp-m5a-p-review の P3-1)。V-E10: `abandon_flip` は `A` を変えない。V-E11、V-E12、V-E14: 光らせる modeset(DPMS の後、activate の後、head を採る最初)は present が描く前に `D` を載せる(`use_vrr`。もともと modeset のときだけ)。V-E13: 色の切り替えの終わりに Apply の読み戻しと `A` を照らし、違えば WARN と全面の合成のフレーム。終わりは装置の世代を進める。V-E15: 提示部と `HeadVrr` は作り直しをまたいで残り、試しも値の変化も増えない。L2 は `app/tty/vrr/tests.rs`、`output/drm/tests/vrr.rs`、`output/vrr/tests.rs`。

- 注(2026-10-16、M5a の波 4 の作業者 LEF。cp-m5a-2-review の B3-1。J-2165): V-E5 と V-E6 のほかの答え(非 modeset の TEST_ONLY が `Inactive`、`NotMaster` 以外の誤り。ENOMEM など): 何も変えず、全面の合成のフレームを求め(`composite_next`)、そのフリップの後の歩で試し直す。続けて 2 回なら試しを休み、`D` の変化、採用し直し、構成の世代の進み(activate、hotplug、色の切り替え、構成)で解ける。L2 は `app/tty/vrr/tests.rs` の `a_try_that_fails_once_is_made_again_after_the_flip_of_a_frame_it_asks_for` と `tries_that_keep_failing_rest_until_the_wish_or_the_generation_changes`。

### 4.5 カーソルの間引き(V4)

| `A` | 中身 | `cursor_throttled` | カーソルだけの更新 |
|---|---|---|---|
| 偽 | どれでも | 偽 | すぐ(今のまま) |
| 真 | `content_requests_vrr` が真 | 真 | 次の中身のフレームか、最後のフリップ + 応答の最大の待ち(既定は範囲の最も長い間。`[vrr] cursor_max_interval_ms` で縮める)まで遅らせる |
| 真 | モードが `always` で直近 1 秒に中身のフレームがある | 真 | 同じ |
| 真 | モードが `always` で中身が止まっている | 偽 | すぐ(机の上。rate が上がるのは受け入れる) |

- 注(2026-10-15、M5a の波 3 の V4。ADR-028 の追記「M5a の波 3 の V4」): 当て方。`A` は最後のフリップの値(`DrmPresenter::vrr().applied`)、「`content_requests_vrr` が真」と「モードが `always`」は方針(V3)が `TtyApp::set_head_vrr_drive` で渡す `VrrDrive`(V3 の前の既定は求めが真)、「直近 1 秒に中身のフレーム」は直近 1 秒に中身の damage(カーソルだけでない)が head の時計に渡ったこと。待ちは最後のフリップ + 最も長い間(1 / 範囲の最小。`[vrr] cursor_max_interval_ms` が縮める)で、待つ間は面の方針の `cursor_throttled` が真(プレーンのカーソルは `SKIP_CURSOR_ONLY_UPDATES`)、期限のフレームは偽。中身のフレームが queue されたら、それがカーソルを運んだとして待ちを消す。damage は出力に共通なので、ほかの出力の中身の変化で間引いている head にも合成のカーソルのフレームが出うる(J-1957)。L0 `app/tty/vrr_pacing/tests.rs::the_table_of_the_cursors_throttle`、`crates/koke-timing/tests/variable_refresh.rs`、L3 `app/tty/gpu_tests/vrr_pacing.rs`。

## 5. 組み合わせと状態の移り(m5a-plan 6.2)

### 5.1 L0 の総当たりの軸(`output::planes`)

| 軸 | 水準 | 写す先 |
|---|---|---|
| キャプチャ | なし / メタデータか隠す / 埋め込み | `OutputFacts.capture`: `None` / `NoCursor` / `Embedded` |
| 候補 | なし / 全画面の dmabuf / 動画の overlay | `primary_candidate` / `overlay_candidates` |
| 出力の色 | SDR 8 ビット / SDR 10 ビット / HDR | `encode` の 2 つの性質と `depth` |
| VRR | できない / できるが切 / 確かで間引く | `vrr`(`applied`、`cursor_throttled`) |
| フレームバッファの効果 | なし / あり(backdrop の Invert) | `framebuffer_effect` |
| カーソルの源 | テーマ / クライアント等倍 / クライアント拡大 / 隠れている | `FrameFacts.cursor` |
| 変換 | Normal / 90 | `transform` |
| 候補の窓の M4 の効果 | 恒等 / 恒等でない | `visual_identity` |
| lock | なし / あり | `locked` |
| 候補の源の形式 | Rgb8 / Yuv か Rgb10 | `format_class` |

- 3 × 3 × 3 × 3 × 2 × 4 × 2 × 2 × 2 × 2 = 10368 の組。各組で 1.4 の不変条件を assert し、決定(旗、カーソルの望み、理由)をゴールデンの文字の表 `tests/golden/planes.txt`(1 組 1 行、軸の順に水準の名、`=>`、primary、overlay、カーソル、理由の 3 つ)と比べる。
- 注(2026-11-26、M8 の普段使い。judgment-log 140 章): キャプチャの軸の「メタデータか隠す」→ `NoCursor` は、`[capture] policy_cursor = "embed"` で最後の乗りがポリシーのカーソルを埋め込んだ出力のメタデータのキャストでは `Embedded`(`capture_on_output`。ADR-028 決定 9 の注)。軸の水準、組、ゴールデンは変えない(`OutputFacts.capture` の水準は 3 つのまま)。
- 後処理(`post_pass`)、`[scanout]` と `[cursor]` の切、`cursor_plane` のない出力は軸に入れず、1.2 と 2.1 の行ごとの L0 で見る(総当たりの数を増やさない。J-1340)。
- 注(2026-10-15、M5a の波 1 の D2): ゴールデンは `crates/kokewm-core/tests/golden/planes.txt`(`KOKE_REGEN=1` で書き直す。頭の `#` の行に書き方)。行は軸の水準の名、`=>`、primary(`P`)、overlay(`O`)、カーソル(`C`、`SKIP_CURSOR_ONLY_UPDATES` は `C+skip`)の旗、3 つの理由、候補ごとの判定。軸の水準の写し: VRR の「できない」と「できるが切」はどちらも `cursor_throttled` が偽で同じ事実、カーソルのテーマは 36 px(24 のスケール 1.5)、クライアントは 32 px の shm ARGB8888(拡大は 64 px に見せる)、プレーンは 256 px、「Yuv か Rgb10」は NV12 の類で表に書き、同じ組を Rgb10 でも決めて同じ決定であることを assert する。

### 5.2 L2 の組(FakeKms + FakeScanout + 偽のキャプチャ。F1)

- 軸は 5.1 の 10 に、出力(DP-2 の 4K144 のスケール 1.5 で vrr_capable / DP-4 の 1080p60 / HDMI-A-2 の 1080p60)、面の注入(なし / primary 取れず / カーソル `NotTaken` / overlay 全部取れず)、ロストの注入の点(4.9 の 6 つ)を足した 13 の軸。
- 縛り: HDR は DP-2 だけ。VRR の「できるが切」と「確かで間引く」は DP-2 だけで、DP-2 は「できない」を取らない(Fixture の DP-2 は `drm_info の写し` のとおり vrr_capable)。候補がないときは源を Rgb8 に。primary の注入は全画面の候補、overlay の注入は動画の候補、カーソルの注入は隠れていないカーソルのときだけ。
- 下の P01–P32 は、決まった順の貪欲法で、縛りの中で取れる 2 つの軸の値の対 680 をすべて覆う(作り方は `target/m5a/wave0/ADR-logs/pairwise.py`。git の外。F1 で試験の表を作るときに同じ規則で作り直してよい)。加えて H01–H08 を手で足し、計 40 の組。
- どの組でも見るもの: 旗の記録、取れた結果、保持、`ZERO_COPY`、VRR の値、タイルを描いたか、ロストの注入の後に `gpu.devices == 1`、modeset がロストなしの同じ組と同じ、VRR の値の変化が増えない、作り直しの後の最初のフレームが合成、`ScanoutHolds` が退役の証拠の前に放さない。

| # | 出力 | キャプチャ | 候補 | 色 | VRR | カーソル | 変換 | 窓の効果 | fb の効果 | lock | 源 | 面の注入 | ロストの点 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| P01 | DP-2 | なし | なし | SDR8 | 切 | テーマ | Normal | 恒等 | なし | なし | Rgb8 | なし | 準備の前 |
| P02 | DP-2 | メタデータ/隠す | 全画面の dmabuf | SDR10 | 確かで間引く | クライアント等倍 | 90 | 恒等でない | Invert | あり | Yuv/Rgb10 | primary 取れず | queue の前 |
| P03 | DP-2 | 埋め込み | 動画の overlay | HDR | 切 | クライアント拡大 | 90 | 恒等 | Invert | なし | Yuv/Rgb10 | カーソル NotTaken | queue の後 |
| P04 | DP-2 | なし | 全画面の dmabuf | HDR | 確かで間引く | 隠れている | Normal | 恒等でない | なし | あり | Rgb8 | なし | 置き換えの前 |
| P05 | DP-2 | なし | 動画の overlay | SDR10 | 切 | クライアント等倍 | Normal | 恒等 | なし | あり | Rgb8 | overlay 全部取れず | pause の間 |
| P06 | DP-2 | なし | なし | SDR10 | 確かで間引く | クライアント拡大 | 90 | 恒等でない | なし | なし | Rgb8 | カーソル NotTaken | DPMS の消しの間 |
| P07 | DP-4 | なし | なし | SDR8 | できない | クライアント等倍 | 90 | 恒等でない | Invert | あり | Rgb8 | なし | queue の後 |
| P08 | DP-4 | メタデータ/隠す | 動画の overlay | SDR8 | できない | 隠れている | Normal | 恒等 | なし | なし | Yuv/Rgb10 | overlay 全部取れず | queue の前 |
| P09 | DP-4 | 埋め込み | 全画面の dmabuf | SDR8 | できない | テーマ | Normal | 恒等でない | Invert | あり | Rgb8 | primary 取れず | DPMS の消しの間 |
| P10 | DP-4 | 埋め込み | なし | SDR10 | できない | 隠れている | 90 | 恒等 | なし | なし | Rgb8 | なし | 置き換えの前 |
| P11 | DP-4 | メタデータ/隠す | なし | SDR8 | できない | クライアント拡大 | Normal | 恒等 | なし | あり | Rgb8 | カーソル NotTaken | pause の間 |
| P12 | DP-4 | メタデータ/隠す | 全画面の dmabuf | SDR10 | できない | テーマ | 90 | 恒等 | Invert | なし | Yuv/Rgb10 | primary 取れず | 準備の前 |
| P13 | HDMI-A-2 | なし | なし | SDR8 | できない | テーマ | Normal | 恒等 | なし | なし | Rgb8 | カーソル NotTaken | queue の前 |
| P14 | HDMI-A-2 | メタデータ/隠す | 全画面の dmabuf | SDR10 | できない | クライアント拡大 | 90 | 恒等でない | Invert | あり | Yuv/Rgb10 | なし | pause の間 |
| P15 | HDMI-A-2 | 埋め込み | 動画の overlay | SDR8 | できない | クライアント等倍 | Normal | 恒等でない | なし | なし | Rgb8 | overlay 全部取れず | 準備の前 |
| P16 | HDMI-A-2 | なし | なし | SDR8 | できない | 隠れている | Normal | 恒等 | Invert | なし | Rgb8 | なし | DPMS の消しの間 |
| P17 | HDMI-A-2 | なし | 全画面の dmabuf | SDR8 | できない | クライアント拡大 | Normal | 恒等 | なし | なし | Yuv/Rgb10 | primary 取れず | queue の後 |
| P18 | HDMI-A-2 | メタデータ/隠す | 動画の overlay | SDR8 | できない | テーマ | Normal | 恒等 | Invert | なし | Yuv/Rgb10 | overlay 全部取れず | 置き換えの前 |
| P19 | DP-2 | メタデータ/隠す | なし | HDR | 切 | テーマ | Normal | 恒等でない | なし | なし | Rgb8 | なし | queue の前 |
| P20 | DP-2 | メタデータ/隠す | なし | SDR10 | 確かで間引く | テーマ | Normal | 恒等 | なし | なし | Rgb8 | なし | queue の後 |
| P21 | DP-2 | メタデータ/隠す | 動画の overlay | HDR | 切 | クライアント等倍 | Normal | 恒等 | なし | なし | Yuv/Rgb10 | overlay 全部取れず | DPMS の消しの間 |
| P22 | DP-2 | 埋め込み | 動画の overlay | SDR8 | 確かで間引く | テーマ | Normal | 恒等 | なし | なし | Rgb8 | なし | pause の間 |
| P23 | DP-2 | 埋め込み | なし | SDR8 | 切 | クライアント拡大 | Normal | 恒等 | なし | なし | Rgb8 | なし | queue の前 |
| P24 | DP-2 | なし | 全画面の dmabuf | SDR8 | 切 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | primary 取れず | 置き換えの前 |
| P25 | DP-2 | なし | 全画面の dmabuf | SDR8 | 切 | クライアント等倍 | Normal | 恒等 | なし | なし | Rgb8 | カーソル NotTaken | 置き換えの前 |
| P26 | DP-2 | なし | 全画面の dmabuf | HDR | 切 | テーマ | Normal | 恒等 | なし | なし | Rgb8 | primary 取れず | pause の間 |
| P27 | DP-2 | なし | なし | HDR | 確かで間引く | クライアント拡大 | Normal | 恒等 | なし | あり | Rgb8 | カーソル NotTaken | 準備の前 |
| P28 | DP-2 | なし | 動画の overlay | SDR8 | 確かで間引く | クライアント拡大 | 90 | 恒等 | なし | なし | Rgb8 | overlay 全部取れず | queue の後 |
| P29 | DP-2 | なし | なし | SDR8 | 切 | クライアント拡大 | Normal | 恒等 | なし | なし | Rgb8 | なし | 置き換えの前 |
| P30 | DP-2 | なし | なし | SDR8 | 切 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | なし | 準備の前 |
| P31 | DP-2 | なし | なし | SDR8 | 切 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | なし | queue の後 |
| P32 | DP-2 | なし | なし | SDR8 | 切 | 隠れている | Normal | 恒等 | なし | なし | Rgb8 | なし | pause の間 |

- P29–P32 は残りの対を 1 つずつ覆う埋めの行で、F1 で H の行に寄せてよい(覆う対が減らないことを生成の検査で見る)。
- 手で足す組(2 つの対では出ない、3 つ以上の交わり):

| # | 中身 | 見るもの |
|---|---|---|
| H01 | DP-2 SDR8、確かな VRR、プレーンのカーソル、全画面のスキャンアウトの間にキャプチャ(メタデータ)が始まり終わる | 次のフレームで止まり(全面の合成。4.12)、終わりで戻る。capture-only の submit が古いシーンを encode しない(ADR-028 決定 12) |
| H02 | 同じバッファを DP-2 でスキャンアウト、DP-4 で合成 | 出力ごとの保持と `ClientBuffersInFlight`、release は両方の後 |
| H03 | DP-2(1.5)と DP-4(1.0)の境をまたぐカーソル、両方プレーン | 出力ごとの画像の大きさ、見える部分がちょうど 1 回 |
| H04 | lock の間の全画面の lock の面のスキャンアウトとテーマのカーソル | 窓の候補なし、lock の面は候補、overlay なし、VRR は禁止で抜ける |
| H05 | SDR → HDR の色の切り替えの途中(全画面のスキャンアウトと確かな VRR から) | `Encode` で止まる、カーソルは `HdrOutput`、VRR は禁止、移りの modeset に望みを含める、終わりに照らし |
| H06 | 全画面のスキャンアウト中に DPMS で消して点ける | H-E8 の `Disabled`、census が 0、点けた後に戻る |
| H07 | 全画面のスキャンアウトと確かな VRR の間に VT を往復 | H-E12、H-E13、V-E12 |
| H08 | 抜きの消しの commit が断られる(スキャンアウト中の head) | H-E10、次の構成で H-E11 |

- 注(2026-10-16、M5a の波 4 の F1。testkit の `combinations`、`app::tty::gpu_tests::combinations`): 表は `PAIRWISE`(P01–P32。下の表と同じ順と水準)で、波 0 の生成器の規則を写した `pairwise()` の出力と同じこと、縛りの中の 680 の対を全部覆うことを L0 で見る(P29–P32 は H に寄せず残した。生成の規則のまま)。各組は GPU の TTY の枠で、ロストなしとありの 2 回を同じ手順で回して比べる。写し方: 出力は小さなモード(DP-2 は 600x360 のスケール 1.5、ほかは 320x240 のスケール 1。それぞれ 50 Hz の 2 つ目のモード)、偽のプレーンは primary と overlay 1 つとカーソル(Smithay の写しの模型、256)、キャプチャは本物の image-copy のクライアント(メタデータ / 隠すは cursor を塗らない、埋め込みは塗る)、候補なしは全画面の shm の窓、動画は全画面の alpha の窓の上の subsurface(64x48、24 枚ずつ)、窓の効果は不透明度 0.5、fb の効果は `--debug-invert`、カーソルの等倍はスケール 1.5 で 48 画素のバッファを 32 の論理に、拡大はスケール 1 で 32 を 64 に(スケール 1.5 では 32 を 32 に)。**写せないもの**: `SDR10` は TTY の SDR の head が 8 ビットだけなので SDR 8 ビットで回す(その 7 組はほかの軸で面が止まり、見えが同じことを試験が確かめる)。源の「Yuv/Rgb10」は kokeWM がクライアントの 8 ビットの RGB でない dmabuf を取らないので、面の取れない shm のバッファで立てる。どちらの行も L0 の総当たりと `app::output_planes` の L2 が見る。ロストの点「queue の前」は窓の commit の後、present の前(IPC は draw と queue の間に届かない。5.3 (5) の注)、「準備の前」はロストの直後、作り直しの前の mode の変更。期待は 1.2、1.3、2.1 の行の写しで、合成のカーソルが前にあると全画面の候補は primary に載らない(1.3 の注)。H01–H08 は `combinations::hand`(H02 は全画面の窓より幅の広いクライアントのバッファが DP-4 に掛かる形、H04 は dmabuf の lock の面、H08 は DPMS の消しの断り。抜きの消しの H-E10 は結線がない)。判断は judgment-log の波 4 の F1。
- 注(2026-10-16、M5a の締めの作業者 FM。F1 の残り): (1) **H08 の抜きの形**(H-E10、H-E11): F2 が手放す head の消しを結んだので、`combinations::hand` に `h08_an_unplugged_heads_refused_off_commit_keeps_its_holds_until_its_crtc_is_set` を足した(DP-2 と DP-4 の 2 つの head。DP-2 の消しの commit を断らせて抜く → 保持は CRTC ごとに駐車(`Run::parked_holds` は census から head の保持を引いた数)→ ロスト → 作り直しは何も放さない → 挿し直すと同じ CRTC の新しい構成の最初のフレームで退き、窓はまたスキャンアウト)。ロストなしとありで同じ手順で比べる(`run_with`)。DPMS の形(`h08_a_refused_off_commit_keeps_the_holds_until_the_next_one`)も残した。全画面の窓は抜くとほかの head に移って家を持たないので、挿し直した後はクライアントが同じ名の出力に全画面を求め直す(testkit の `set_fullscreen_on` は同じ名の最新の出力。J-2116 と同じ)。(2) **Depth10 の行**: SDR の head を 10 ビットで駆動する設定はないので、TTY のループでは chain の深さを app の外から 10 ビットにして見る: HDR の駆動の「色と深さの食い違い」の黒の合成になり、どの面もクライアントのバッファを取らず(旗は `COMPOSITE`)、保持はそのフリップで退き、8 ビットに戻すとまたスキャンアウト(`combinations::an_sdr_head_at_10_bits_takes_no_client_buffer_on_a_plane`)。方針の `Encode(Depth10)` の理由そのものは L0 の総当たりと `app::output_planes` の L2 のまま(TTY では食い違いの黒が先に止める)。(3) **Source の行**: 8 ビットの RGB でない dmabuf(XR30、AR30)は kokeWM が import せず、`zwp_linux_buffer_params_v1.create` はプロトコルの誤り(「Format … is not supported」)で、面に届かない(`combinations::a_client_dmabuf_not_8_bit_rgb_is_not_imported`。YUV(NV12)は GPU の allocator が LINEAR で作れず外した)。(注 2026-10-16、M5b の波 2 の D03: D0 で確かめの通った 10 ビットの組は import するようになり、試験は `a_client_dmabuf_of_10_bit_rgb_is_imported_and_leaves_the_scanout_alone` に改めた。面に届かないのは選び手の `Source` の行と、8 ビットの RGB だけの scanout の tranche による。judgment-log J-2576)(4) **ADR-028 決定 12**(H01 の「capture-only の submit が古いシーンを encode しない」): スキャンアウトの間の永続のシーンは古い(前に見えていた subsurface の白い四角を残す)。セッションを持たないキャプチャのスクリーンショットは出力の次のフレームに相乗りし、そのフレームは出力を全面で描き(スキャンアウトの道の変化がシーンを不明にした。`InvalidateReason::PlanePath`)、古いシーンからの capture-only の encode で答えない(`combinations::hand::h01_a_screenshot_over_a_scanout_is_drawn_whole_not_from_the_stale_scene`)。(5) 準備の前のロストの組(P01、P12、P15、P27、P30)は、構成が準備の前に装置を作り直したこと(`recovery.rebuilds() >= 1`)も見る(5.3 (5) の I-before-prepare の証)。

### 5.3 状態の移りと失敗の点(F2。L2)

#### (1) 状態の移りの表

- 保持: 3.2 の表の全部の升目(— の升目は「起きない」ことを `DrmPresenter` の断りで見る)。
- VRR: 4.4 の表の全部の事象。
- `KmsOrder`(4.11):

| 操作 | その CRTC にフリップが保留 | 保留なし | 装置が非 active | 世代が古い(`Prepared`、`VrrTry`) |
|---|---|---|---|---|
| `present(head)` | 断る(今の `DrmPresenter` の規則) | する | 断る(`Inactive`) | —(世代を持たない) |
| `try_vrr(head, on)` | フリップの後に回す(`Busy`) | する | activate の後に回す | 捨てて試し直す(`Stale`) |
| `switch_color(head, …)` | フリップの後に回す(今の `when_idle`) | する | 今の ADR-008 の規則(resume で完了) | — |
| `turn_off(head)` | フリップの後に回す | する | 断る | — |
| `test(prepared)` | 全部の CRTC のフリップの後に回す | する | 試さない(`Unavailable`) | `Stale` |
| `apply(prepared)` | `test` に続けて、間に別の操作を入れない | する | 当てない(`Unavailable`) | `Stale` |

- 世代が進む事象: hotplug、VT の pause と activate、色の確かな変化、構成の当て。
- 注(2026-10-15、X0。`app::tty::kms_order`): `test` と `apply` は 1 つの番 `KmsOp::Configure` で、求めてから終わりまで装置を握る(ほかの操作は present も含めて番の後に求めた順で)。非 active の間の `turn_off` は表どおり断り(`Inactive`)、`switch_color` も `Inactive` を返す(activate が色を書く。ADR-008)。待っていた操作の世代が古くなれば、フリップを待たずに `Ready::Stale` で返る。
- 注(2026-10-15、X1): `apply` の「間に別の操作を入れない」は当ての入口の世代の照らし(`KmsOrder::before_apply`。`Stale` / `Inactive` で何も当てない)で見る。同期の構成(`configure_outputs`)は `configure_now` ですぐ番を取る(フリップ待ちのまま。J-1981)。提示は番が装置を握るときだけ待ち、DPMS の消しは順に求め、色は提示部の `when_idle` のまま(J-1983–J-1985)。行 K-apply の証は `app/tty/kms_order/tests.rs` の `an_apply_after_the_generation_went_on_is_stale` と `app/tty/outputs/configuration/tests.rs` の `a_hotplug_between_the_test_and_the_apply_makes_it_stale`(F2 の表への足しは波 4。J-1987)。

#### (2) 失敗の点の表

| 点 | 注入 | 期待 |
|---|---|---|
| prepare: 形式がない | FakeKms のプレーンの形式を空に | `PrepareError`、何も消さない、modeset 0 |
| prepare: FB の export の失敗 | FakeScanout | 同じ |
| TEST: 断り | FakeKms の拒否の規則 | `Refused { errno }`、modeset 0、前の構成のまま |
| TEST: `Inactive`、`NotMaster` | 偽の装置の状態 | `Unavailable`(断りと分ける) |
| queue: EACCES、EBUSY、`Inactive` | FakeScanout | H-E3、`Prep` を落とす、presentation は discarded、VRR は V-E8 |
| flip: 来ない | 偽の vblank を止める | 起床の 3 refresh の後に `abandon_flip`(H-E7、V-E10) |
| flip: 遅れて来る | 古い時刻の事象 | H-E6、無視 |
| flip: `abandon_flip` の後に来る | 古い時刻の事象 | 何も変えない、次の queue が早く終わらない |
| カーソルの `NotTaken` | 2.3 の 5 つの点のそれぞれ | 同じ提示の前に合成、ちょうど 1 回、2 回続けば 10 フレームの休み |
| overlay が全部取れない | FakeScanout | 合成、描画の道の移り(4.12)、overlay の保持は H-E5 |
| 当ての途中の失敗 | FakeKms の 2 つ目の head で断る | `ApplyError { head, stage }`、今の head ごとの戻し |
| 戻しの失敗 | 戻しの commit も断る | `RollbackFailed`、ログと `kokectl` |

- 注(2026-10-15、X1。`app/tty/outputs/configuration/tests.rs`、`backend/tty/device_test.rs`): 「prepare: 形式がない」は FakeKms の `set_primary_formats(空)` で `PrepareError::NoPrimaryFormat`、何も触れない。「TEST: 断り」は `Refused { errno: EINVAL }`、modeset 0、前の構成のまま、準備は全部落ちる(修飾子の段を尽くしてから)。「TEST: Inactive、NotMaster」は TEST をせず `Unavailable`。「当ての途中の失敗」は FakeKms の `refuse_prepared_chains`(2 つ目の head の chain が準備の BO を取らない)で `ApplyError::Failed { head, stage: Chain }` と、holder の最初のフレームの断りで `stage: FirstFrame`、どちらも前の駆動に戻る。「戻しの失敗」は `refuse_chains` で `ApplyError::RollbackFailed { off }`(kokectl への答えは X2)。「prepare: FB の export の失敗」の注入は FakeKms にない(F1)。

#### (3) 交差の表

| 事象 | primary のスキャンアウト | overlay | プレーンのカーソル | 確かな VRR |
|---|---|---|---|---|
| キャプチャの始まり / 終わり | 次のフレームで止まり全面の合成 / 終わりの次のフレームで戻る | 同じ | 埋め込みなら合成、メタデータと隠すならプレーンのまま | 変わらない(キャプチャは禁止でない) |
| lock / 解除 | 窓は候補でなく、lock の面は候補 / 戻る | 止まる / 戻る | テーマのカーソルでプレーンのまま | 禁止ですぐ抜ける / 解除の後はきっかけと cooldown |
| 色の切り替え(SDR → HDR → SDR) | `Encode` で止まる / 戻る | 同じ | `HdrOutput` で合成 / 戻る | 移りの間は禁止。移りの modeset に望みを含め、終わりに照らす(V-E13) |
| 作り直し | 保持は触らない、最初のフレームは合成、次から事実で | 同じ | 最初のフレームは合成、次からプレーン | 値の変化と `try_vrr` の呼びが増えない |
| VT の往復 | H-E12、H-E13 | 同じ | activate の後の最初のフレームからまた試す | 非 active は禁止。activate の後は V-E12 |
| DPMS の消しと点け | H-E8 / 点けた後に戻る | 同じ | 点けた後に試す | 消えた出力は禁止。点ける modeset に望みを含める |
| hotplug(ほかの head) | その head は H-E9 か H-E10。ほかの head はそのまま | 同じ | ほかの head はそのまま | 世代が進み、待っていた `VrrTry` は `Stale` で試し直す |

#### (4) 複数の出力

- 同じバッファを 2 つの出力で(スキャンアウトと合成。H02)、出力をまたぐ窓(片方で全画面のいちばん上の surface なら、その出力だけが primary の候補)とカーソル(H03)。

#### (5) IPC の注入の 6 つの点(4.9)と census

| 点 | その時の状態 | 期待 |
|---|---|---|
| 準備の前 | 構成の `prepare` の前 | 準備は新しいレンダラの formats で、試しの結果に関わらない |
| queue の前 | draw した後 | `Prep` は落ちる(H-E3)、次のフレームは合成で全面 |
| queue の後(フリップ待ち) | `Queued(n)` | H-E15 のまま、n のフリップで `OnScreen` |
| 置き換えの前 | `OnScreen(k)` で次のフレームが置き換える前 | 置き換えのフリップまで放さない |
| pause の間 | VT の pause | H-E12 と H-E15、activate の後の最初のフリップで退く |
| DPMS の消しの間 | `turn_off` の途中 | H-E8 か、消しが済む前なら今の保持のまま |

- census: `app.scanout_holds`、FB、カーソルの BO、DRM と dmabuf の fd を台帳に数え、20 回の作り直しで頭打ち(増えが 0)。
- 注(2026-10-15、M5a の波 2 の F2 の表の枠。`core/testkit/state_tables.rs`): 5.3 の 5 つの表を、行ごとの状態を持つ試験の表 `testkit::state_tables` の `ROWS`(98 行)にした。行の切り方: (1) の保持は事象ごと(H-E1–H-E19)と、起きない升目(`—`)の 2 行(`H-never-queued`: `Queued(n)` の列。フリップ待ちの間は `DrmPresenter` が draw、queue、`turn_off`、`set_format`、`when_idle` を断り、構成は `KmsOrder` が待たせる。`H-never-prep`: `Prep` の列。1 回の present が draw と queue をするので、draw した後 queue しない枠は present の外に残らない)、VRR は事象ごと(V-E1–V-E15)、`KmsOrder` は操作ごと(6 行。どの行も 4 つの列を升目ごとに試す)、(2) は 18 行(queue は EACCES / EBUSY / `Inactive`、カーソルは 2.3 の 5 つの点に分けた)、(3) は 28 の升目ごと、(4) は 3 行、(5) は 6 つの点と census の 7 行。各行は `Runs`(試験が期待の全部を見る。25 行)、`Partly`(一部を見て、残りを名指しの項目が作るのを待つ。56 行)、`Pending`(17 行)のどれかで、試験をファイルと名で指す。表の自身の試験が、升目ごとに 1 行あること、指した試験がそのファイルにあること、`Runs` の行に GPU なしの門の試験があること、待ちが波 3 か 4 に落ちること(待つ項目の波の次。波 4 の項目は波 4)、このモジュールの試験がどれも行を示すことを見る。今の木(H1、D1、X0、P0)で回せる升目は、新しい L2 の 10 本(本物の `DrmPresenter` と `FakeScanout` と `MemfdAllocator`、`KmsOrder`)とほかの作業者の試験で示した。分かったこと: (a) (5) の「queue の前」は IPC では届かない(present が draw と queue を 1 回でするので、IPC は present の間にしか来ない)。注入の点としては「フリップ待ちのない present の間」と同じで、`Prep` が残らないことは `H-never-prep` が見る。(b) `FakeScanout` は EBUSY を別に持たず、ほかの KMS の失敗(`CommitFailure::Kms`)で表す。(c) queue の `Inactive` は、本物の非 active の装置では draw が先に断る(`FakeScanout` も同じ)ので、queue で起きるのは commit の途中で装置が止まったとき(注入の `CommitFailure::Inactive`)で、そのときは V-E8 のとおり用意した VRR が戻る。(d) 保持(`app::scanout_holds`)は `app` の外から見えず、提示部とまだ結ばれていない(D3)ので、保持の升目は H1 の試験が示し、提示部と保持を組んだ升目は D3 の待ちにした。
- 注(2026-10-15、M5a の波 3 の作業者 S2。F2 の波 2 の行の改め): C1、C2、D3、V2 が入ったので、それらを待った行を、それらの作業者が書いた試験を指すものにした(`Source` に `HeadVrr`(`app/tty/vrr/tests.rs`)、`OutputPlanes`(`app/output_planes/tests.rs`)、`RenderCursor`(`output/render_state/cursor_plane_tests.rs`)、`CursorFacts`(`app/cursor/plane_tests.rs`)、GPU の `TtyScanout`、`TtyVrr`(`app/tty/gpu_tests/scanout.rs`、`vrr.rs`)を足した)。98 行は `Runs` 51、`Partly` 35、`Pending` 12(前は 25 / 56 / 17)。VRR の行は V-E2–V-E5、V-E7、V-E8、V-E10–V-E13、V-E15 が `Runs`(提示部の P・Q・A の試験、`HeadVrr` の L2)、V-E1 と V-E6 は V3、V-E9 は V4、V-E14 は X1 を待つ。カーソルの失敗の点の 5 行は休み(C1 の `CursorRest`)の試験で `Runs`。交差は capture/primary、capture/cursor、color/primary、color/vrr、rebuild/cursor、rebuild/vrr、vt/vrr、dpms/vrr が `Runs`、M-cursor-across と F-flip-never も `Runs`。残りのうち、コードはあるが試験がないもの(TTY の head の保持の L2 の多く。GPU の `TtyApp` の rig が要る。lock の面の候補、HDR から SDR に戻ったカーソル、出力ごとの候補、IPC の注入の点)は新しい `Item::F2`(波 4。F2 の波 4 の試験)の待ちにし、overlay の行の待ちは D5 だけにした。新しい試験は書いていない(指した試験はどれもほかの作業者のもの。表の自身の試験が名の実在を見る)。
- 注(2026-10-16、M5a の波 4 の作業者 F2。`core/testkit/state_tables.rs`、`core/app/tty/gpu_tests/state_tables.rs`): `Item::F2` の行と、波 3 が入って待ちの外れた行を試験にした。98 行は `Runs` 94、`Partly` 2、`Pending` 2(前は 51 / 35 / 12)。残りは波 4 のほかの作業者を待つ: V-E9 の推定の窓の切り(T2。時計が可変の grid を歩くのは V4 の L3 が見る)、F-rollback の kokectl への答え(X2)、F-prepare-export の FB の export の失敗の注入(F1)、I-before-prepare(構成の準備を `configure_outputs` に結ぶ X2)。TTY の head の行は GPU の rig の新しいファイル(`TtyApp` は Vulkan のレンダラを持つので L2 では組めない。J-1822)で、交差の行は primary と overlay(全画面の、alpha のある窓の動画の subsurface)の両方で回す。表の検査の「`Runs` の行に GPU なしの門の試験」は、TTY のループだけが見せる 2 行(M-window-across、I-census-20)を名指しで外し、その 2 行に GPU なしの試験がないことも見る(J-1829 を改めた)。分かったことと決めたこと: (a) (2) の queue の断りの「presentation は discarded」: TTY の app は断られたフレームに presentation を付けず、その commit の feedback は、それを見せる次の(やり直しの)フレームのフリップで presented(`ZERO_COPY`)になる。断られたフレームを presented と言わないことを試験で見る。(b) (5) の「queue の前」は「present の間」と読んだ(J-1834 の問い): 注入の後に `Prep` は残らず、作り直しの最初のフレームは面の望みに関わらず GPU が全面で描き(`PlaneFlags::COMPOSITE`)、そのフリップがスキャンアウトの保持を退かせ(H-E5)、次のフレームからまた面。(c) census: 台帳の `app.scanout_holds`、`app.client_buffers_in_flight`、`gpu.devices`、`gpu.image.imported_dmabuf`、`fd.sync_file` と、プロセスの開いた fd の数(偽の chain のバッファ、DRM と dmabuf の fd。nextest は試験ごとのプロセス)が、1 回目の作り直しの後から 20 回目まで同じ。実機の FB とカーソルの BO は Smithay の `DrmCompositor` の中で、作り直しは KMS の側に触れない(ADR-021 決定 6)。台帳の鍵は足さなかった(Smithay の patch が要る)。(d) VT と DPMS × カーソルの「また試す」は、休みの 10 フレームの間の activation と点けで赤だった。KMS が CRTC を新しく駆動する render state の無効化が休みを終えるようにした(ADR-028 の追記「M5a の波 4 の F2」の 2)。(e) hotplug の交差で、抜く head には窓を置かない(窓は残る head に移り、その head の候補を変える)。抜いた head 自身の保持(H-E9、H-E10)は構成の消しの試験が同じ道(`ChainHolder::release`)で見る。
- 注(2026-10-16、M5a の締めの作業者 FM。J-2187 を閉じた): 98 行がどれも `Runs` になった。残っていた 4 行の証: **V-E9** は render starts の L0 `a_change_of_the_vrr_applied_cuts_the_window` と、TTY の GPU の試験 `the_flips_that_change_the_vrr_applied_cut_the_heads_estimate`(暖まった推定、VRR の当てで `vrr` の始まり、VRR を外すフリップの後の最初のフレームは `cold`。窓を切るのはフリップ)。**F-prepare-export** は F1 の `a_framebuffer_the_device_cannot_make_refuses_the_preparation`(注入は FakeKms の `refuse_framebuffers`)。**F-rollback** は X1 の L2 に、kokectl の答えの L0(`ipc::answer` の `a_change_the_backend_does_not_make_says_why`: `RollbackFailed` は `failed`、「could not be turned on again」)と、TTY の GPU の試験 `a_change_whose_put_back_kms_refuses_names_the_head_left_off`(`change_output` の答え、ERROR の行、ほかの head はそのまま、消えた head は消えて見える)。**I-before-prepare** は F1 の準備の前のロストの組(P01、P12、P15、P27、P30)で、構成が準備の前に作り直したことも見る。TTY のループだけが見せるので、GPU だけの行(J-1829、J-2130)に足した(3 行)。表の型は `Row { proofs }` だけになり、`Status`、`Pending`、`Item` は消した(待ちの行を表す型が要るのは次の表を作るとき)。`Source` に `RenderStarts`、`IpcAnswer`、`TtyArbitration`、`TtyCombinations` を足した。
- 注(2026-10-16、M5a の R の作業者 M5M。cp-m5a-4-review の G3-3): 行 `H-never-queued` の文と証を改めた。フリップ待ちの間に起きないのは draw、queue、消し(`turn_off`)と色の commit で(提示部が断る。H-E1、H-E2、H-E3、H-E8、H-E9、H-E14)、構成は起きうる(同期の `KmsOrder::configure_now` はフリップを待たずに番を取る)。そのとき手放す head は CRTC を消せず、保持を駐車する(H-E10。`Queued` は `Unknown` になるので `Queued(n)` の升目は — のまま)、H-E11 がそれを退かせる。証から待つ型の `KmsOrder` の試験 `a_configuration_waits_for_every_flip_and_holds_the_device` を外し、TTY の GPU の試験 `a_head_let_go_while_its_flip_is_pending_keeps_its_holds_until_a_configuration_sets_its_crtc`(フリップ待ちで Disable、消しは chain に届かず保持 2 つは駐車、古いフリップの事象では退かず、同じ CRTC を設定する構成で両方の buffer が release される)を足した。同じ試験を H-E10 と H-E11 の行の証にも足した。
