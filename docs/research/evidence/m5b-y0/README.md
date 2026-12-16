# M5b の Y0a と Y0b(成立の確認。A770、2026-10-16)

m5b-plan 4.7 と 5 章の Y0a(YCbCr の道、P010 の view の形式、chroma の 6 つの位置、memory plane の数)と Y0b(VA-API の本物の書き出し)の記録の要約。作業者 Y0AB(M5b の波 1)、木は 4515929。試しのコード(koke-gpu の写しの試しのモジュール、headless の kokeWM の写しの広告と記録、VA-API の書き出しの探り)は捨てる枝のもので、git に入れない(`target/m5b/y0/proto.patch`)。生の記録は git の外の `target/m5b/y0/`(`y0a.md`、`vaapi.md`、`y0a-capabilities.md`、`y0a-draws.md`、`vaapi/`)。判断は judgment-log 42.5。決めは CP-M5b-1(m5b-plan 4.7 の「決め」)。

- 注(2026-10-16、CP-M5b-1。`docs/design/cp-m5b-1-review.md`、judgment-log 43 章): 決めた。YUV は NV12 も P010 も shader の道、P010 は R16 / R16G16 の view と `65535/65472` の補正(push の YUV の表の番号の 10 ビットの行に畳む)、DISJOINT は要らず D5 は後、W4 の候補は NV12 と P010 × {LINEAR、X_TILED、4_TILED} から能力の確かめが通った組、`nested_yuv_nv12` は ANV の書き出し。この記録の値は D3 の合格に数えない(D3 の L3 で奇数の crop、6 つの位置の均一でない模様、回転と拡大縮小を見る)。

装置と版: Intel Arc A770(DG2)、Mesa 26.2.4(ANV、iris)、intel-media-driver(iHD)26.3.5、libva 2.24.1、ffmpeg 9.0.2、mpv 0.41.0。GPU の試しは render node だけ、validation(core + sync)の誤り 0、指紋は前後で変わらない。

## 1. modifier と memory plane(Y0a の 1)

| 形式 | ANV が出す modifier | memory plane | `DISJOINT` | YCbCr の conversion の機能(MIDPOINT / COSITED / YCBCR_LINEAR_FILTER) |
|---|---|---|---|---|
| NV12(`G8_B8R8_2PLANE_420_UNORM`) | LINEAR、X_TILED、4_TILED | 2 | なし | あり / あり / あり |
| P010(`G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16`) | LINEAR、X_TILED、4_TILED | 2 | なし | **なし / なし / なし** |

- Y_TILED、4_TILED_DG2_RC_CCS、4_TILED_DG2_MC_CCS、RC_CCS_CC は YUV に出ない。plane の view の形式(R8、R8G8、R10X6、R10X6G10X6、R16、R16G16)はこの 3 つの modifier で SAMPLED と FILTER_LINEAR を持つ。
- 画像の問い合わせ(DMA_BUF、`SAMPLED | TRANSFER_DST`)は、shader の道(`MUTABLE_FORMAT | EXTENDED_USAGE` と view の形式の一覧)も sampler の道も、3 つの modifier の全部で通る。`combinedImageSamplerDescriptorCount` = 2。
- GBM(iris)は NV12 も P010 も作れない(`is_format_supported` が偽、作りは EINVAL)。試しの dmabuf は ANV の書き出しと iHD の VA-API の書き出し。

## 2. 2 つの道と参照との差(Y0a の 2–4)

差は R'G'B' のコード(8 ビットは 255、10 ビットは 1023 の段)の最大。参照は H.273 の式(K6 はまだないので試しが計算)と m5b-tables 4.7.6 の T9(試験が表を読む)。6 つの chroma の位置は chroma の段差と 1 px の線の絵で比べ、別の位置の参照とは 8 ビットで 11、10 ビットで 46 コード離れる。

| 道 | NV12(3 つの modifier) | P010(3 つの modifier) |
|---|---|---|
| shader の道(plane の view を binding 0 と 1。共有のレイアウトのまま) | T9 0、6 つの位置 ≤ 1、16 × 10 の 15 × 9 の crop 0 | R16 の view と `65535/65472`: 全部 0。R10X6 の view: 2–3(T9 の 1 行が 3) |
| sampler の道(conversion、immutable sampler、conversion ごとの layout とパイプライン) | T9 0、type 0–3 ≤ 1、type 4、5 は 21(VkChromaLocation にない。MIDPOINT に寄せた) | **作れない**(chroma の offset の機能がない) |
| sampler の道で 6 つの位置を作り直す形(`RGB_IDENTITY`、COSITED_EVEN、Y と CbCr を別の座標で 2 回、範囲と行列は shader) | 全部 ≤ 1 | 作れない |

- ANV は P010 の `R10X6` の view を `R16` と同じ値(`64v/65535`)で sample する(コード 940 で 0.917982757 = 64·940/65535。`v/1023` は 0.918866080)。m5b-plan 4.7 の「R10X6 の view なら v/1023」は ANV で成り立たない。R16 の view と `65535/65472` は 2e-8 以内で `v/1023`。
- 読み(CP-M5b-1 の材料): m5b-plan 4.7 の「決め」の 2(shader の道)が NV12 と P010 の両方で通り、3(sampler の道)は P010 で成り立たない。推奨は shader の道、P010 は R16 の view と補正。ADR-014 の共有のレイアウトは変えない。

## 3. VA-API の本物の書き出し(Y0b)

| クリップ(CPU で符号化) | iHD の書き出し | BO | modifier | plane 0 / plane 1(offset, pitch) | 色の記述 → CR の組(推論) |
|---|---|---|---|---|---|
| H.264 High 8 ビット 1920 × 1080 | NV12、VA の寸法 1920 × **1088** | 1 | 4_TILED | (0, 1920) / (2088960, 1920) | bt709、limited、type_0 |
| HEVC Main 10 1920 × 1080 | P010、1920 × 1080 | 1 | 4_TILED | (0, 3968) / (4317184, 3968) | bt2020、limited、type_2 |
| AV1 10 ビット 1280 × 720 | P010、1280 × 720 | 1 | 4_TILED | (0, 2688) / (1978368, 2688) | bt2020、limited、位置なし |

- composed の層(mpv の vo_dmabuf_wayland の形)も separate の層(libavutil の hwmap の形)も同じ BO と offset。BO はいつも 1 つで、DISJOINT は要らない(m5b-plan 12 の 20 の (a): D5 は後に回す)。
- MC_CCS も RC_CCS も出ない。iHD は VA の surface の作りに渡した modifier の一覧を見ない(どの一覧でも 4_TILED)。kokeWM の広告(NV12、P010 × LINEAR、X_TILED、4_TILED。MC_CCS は ANV がもともと出さない)の下で選ばれるのは **4_TILED、BO 1 つ、memory plane 2**。4_TILED を広告しなければ VA-API の動画は dmabuf で届かない(推論。試していない)。
- iHD が書き出した 1920 × 1080 の NV12 と P010(4_TILED、上の offset と pitch)は ANV に明の plane の layout で import でき、shader の道(P010 は R16 の view と補正)で 6 つの位置、中央と隅の crop の全部が参照と 0 コードの差(NV12 は sampler-exact も 0)。
- mpv の入れ子(計画の形): 試しの kokeWM が dmabuf の feedback に NV12 と P010 × {LINEAR, X_TILED, 4_TILED} を足し、来た dmabuf を記録して断る。headless の e2e の session で `mpv --vo=dmabuf-wayland --hwdec=vaapi` を 3 つのクリップに。mpv 0.41 は 3 つとも VA-API で復号し、`zwp_linux_buffer_params_v1.add` を plane ごとに(別の fd、同じ BO)、4_TILED、上の表と同じ offset と stride で送り、`create_immed` の寸法はフレームの寸法(H.264 でも 1920 × 1080。plane 1 の offset が 1088 行の位置を指す)。viewporter の crop はない。mpv は `wp_color_manager_v1` と `wp_color_representation_surface_v1` を探す(あれば使う)。
- color-representation: kokeWM はまだ CR を広告しないので、上の組はフレームの色の記述からの推論。確かめは Q5 の後(E2、S10 の s10-yuv)。
