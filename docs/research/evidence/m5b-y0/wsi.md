# Y0c: Mesa の Vulkan WSI が color-management に求めるもの(要約)

m5b-plan 4.7 の Y0c の成立の確認(捨てる枝)の要約。全文の記録は git の外の `target/m5b/y0/wsi.md`、生の記録(WAYLAND_DEBUG の wire、クライアントの出力)は `target/m5b/y0/wsi/results/`。2026-10-16、M5b の波 1 の作業者 Y0CH2。

- 環境: A770(DG2)、mesa / vulkan-intel 26.2.4、kernel 7.2.2。kokeWM は 4515929 の写しに広告だけをする仮の `wp_color_manager_v1` を足した headless(`wsi/y0c_cm.rs`、`wsi/fake-manager.diff`)。砂箱の中で回し、ユーザーのディスプレイとバスには繋いでいない。デスクトップの指紋は前後で同じ。
- クライアント: `wsi/y0c-wsi-query.c`(libwayland-client と libvulkan。役割のない `wl_surface` の `VkSurfaceKHR` で `vkGetPhysicalDeviceSurfaceFormatsKHR` と `...Formats2KHR` を問う。swapchain は作らない)。回し方は `wsi/run.sh`(`KOKEWM_Y0C_BIN` に捨てる木の kokewm)と `wsi/driver.sh`、集計は `wsi/analyze.py`(出力は `wsi/table.txt`)。

## 分かったこと

1. **Mesa は `wp_color_manager_v1` を版 1 で bind する**(グローバルが v2、v3 でも)。問い合わせのたびに bind して事象を受け、すぐ destroy する。問い合わせの間の要求は bind と destroy だけ(`get_surface` などは swapchain の作成の時。E1)。同時に `wp_presentation` v2、`wp_fifo_manager_v1`、`wp_commit_timing_manager_v1`、`wp_linux_drm_syncobj_manager_v1`、`zwp_linux_dmabuf_v1` v4 を bind する。
2. **形式は kokeWM の dmabuf feedback から**: 今の feedback(8 ビットだけ)では `B8G8R8A8_{UNORM,SRGB}` と `R8G8B8A8_{UNORM,SRGB}` だけ。RGB10 と FP16 は出ない(D0、12 の 8)。Mesa は全部の形式 × 全部の色空間を出す(8 ビットの `HDR10_ST2084` も出る)。
3. `FormatsKHR` と `Formats2KHR` は同じ。`VK_EXT_swapchain_colorspace` を有効にしなくても同じ色空間を出す。`VK_EXT_hdr_metadata` はある。
4. 色空間と広告の対応(1 つずつ抜いて消えたものから読んだ。推論): `BT709_NONLINEAR` = srgb の primaries + bt1886、`BT709_LINEAR` = srgb + ext_linear、`EXTENDED_SRGB_LINEAR` = srgb + ext_linear + feature `extended_target_volume`、`DISPLAY_P3_LINEAR` = display_p3 + ext_linear、`DISPLAY_P3_NONLINEAR` = display_p3 + tf `srgb`、`BT2020_LINEAR` = bt2020 + ext_linear、`HDR10_ST2084` = bt2020 + st2084_pq、`HDR10_HLG` = bt2020 + hlg、`ADOBERGB_LINEAR` = adobe_rgb + ext_linear。`SRGB_NONLINEAR` と `PASS_THROUGH` は color-management がなくても出る。ほかの feature(parametric、set_primaries、set_luminances、set_mastering_display_primaries、windows_scrgb、windows_bt2100)と intent は一覧に効かない。
5. m5b-plan 4.4 の v1 の列(Mesa が受ける列)で出るもの: `BT709_NONLINEAR`、`BT709_LINEAR`、`DISPLAY_P3_LINEAR`、`DISPLAY_P3_NONLINEAR`、`BT2020_LINEAR`、`HDR10_ST2084`(と SRGB_NONLINEAR、PASS_THROUGH)。HDR10 の道に足りない広告はない。

- 注(2026-10-16、CP-M5b-1 の Codex の見直し H4-4。`docs/design/cp-m5b-1-review.md`、J-2542): 仮の manager(`wsi/y0c_cm.rs`)と `wsi/driver.sh` は、送る広告の列を**グローバルの版**で選んでいた(`manager.version()` は記録に出すだけ)。Mesa は v2、v3 のグローバルにも版 1 で bind するので、`wsi/table.txt` の v2 と v3 の `base` の行は「v1 の object に v2 / v3 の列(compound_power_2_4、v3 は windows_bt2100 を含み、srgb の tf を含まない)を送った」結果で、本物の Q1(bind した版の列を送る。`KC/protocols/color_management/advertisement.rs`)の下の振る舞いを写さない(本物では Mesa は v1 の列を受け、`DISPLAY_P3_NONLINEAR` も出る)。有効なのは v1 の `base` の行、「Mesa は版 1 で bind する」(wire)、1 つずつ抜く回の色空間と広告の対応。抜く回の `all-without-feature-5` は feature 6 を feature 5 なしに出した(XML の前提の外)が、何も消えていないので結論はそれに依らない。版ごとの本物の確かめは e2e の煙 `nested_color_manager_versions` と E1。

## 計画への意味(CP-M5b-1 の材料)

- 12 の 8 の FP16 / scRGB を Vulkan のアプリに通すには、4.4 が出さない `extended_target_volume` が要る(`windows_scrgb` では Mesa は `EXTENDED_SRGB_LINEAR` を出さない)。
- kokeWM は 8 ビットの PQ の surface を受けうる(K4 / Q3 の試験の材料)。
- E1 で確かめること: swapchain の作成と提示で Mesa が送る要求と setter、`VK_EXT_hdr_metadata` の写し方、版 1 の `ready` の待ち方。
- 注(2026-10-16、CP-M5b-1。J-2535、J-2536): 決めた。4.4 の表はそのまま(Mesa は v1 の列を受ける)、`extended_target_volume` は `ColorSupport` の別の欄で、FP16 の能力と範囲の外の値の道の試験が入るまで出さない。8 ビットの PQ の surface は K4 と Q3 の行(J-2544)。
