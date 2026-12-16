# HDR, VRR and frame scheduling for kokeWM (Smithay-based, Vulkan-only, Intel Arc A770/DG2) as of 2026-09-28

確信度: **high**

## Executive summary

1) The Wayland side is settled enough to build on. wp_color_management_v1 is in wayland-protocols 1.49 staging at interface v3: the sRGB transfer function is deprecated in favour of gamma 2.2, and v3 adds windows_bt2100 for Wine. wp_color_representation_v1 is at v1. KWin, Mutter, wlroots 0.20/sway, Jay and Hyprland ship them, and clients already use them: Mesa ≥25.1 Vulkan WSI (so DXVK/Proton and games), mpv 0.41, Chromium 141 (on by default), Firefox (behind a pref), and GTK (opt-in).
2) Smithay master (2026-09-25) has none of it. There is no color-management protocol, no Colorspace / HDR_OUTPUT_METADATA / max bpc, no plane color pipeline, no async page flip and no tearing-control. Only draft or open PRs exist (#1143, #982, #1948, #1325), and the Vulkan renderer PR #2165 is an early draft. Every Smithay-based HDR today is out of tree: niri-spicy, and cosmic-hdr-reference, which uses an 8-bit intermediate and has not been validated on Intel. The HDR pipeline will be kokeWM's own code plus a small Smithay fork patch for connector properties and async flips.
3) Smithay already covers VRR (VRR_ENABLED, cursor-only-update skipping), presentation-time, fifo-v1 and commit-timing-v1. The compositor still has to signal fifo/commit-timing barriers itself.
4) On DG2 (display version 13, i915; xe still needs force_probe), the kernel exposes Colorspace, HDR_OUTPUT_METADATA and max bpc on DP and HDMI. Since Linux 6.19 it also exposes a plane COLOR_PIPELINE, but only on the 3 HDR planes: a 128-entry pre-CSC LUT, a 3x4 CTM and a 32-entry post-CSC LUT. The 32-entry post-CSC LUT is too coarse to encode PQ well. Jay found the color pipelines on the drivers it tested buggy enough that it ships them disabled by default.
5) VRR on i915 only works on native DP/eDP, not MST. HDMI, including the A770's HDMI 2.1 port behind a DP-to-HDMI converter (PCON), is explicitly excluded. i915 also has no low-framerate compensation (LFC); amdgpu does it in the driver.
6) On i915, changing Colorspace or HDR metadata forces mode_changed. i915 handles it without blanking (a "fastset"), but the commit still needs ALLOW_MODESET, so HDR metadata must stay static per output, not change per frame.
7) What "straightforward" should mean for v1:
   - two output modes, SDR (sRGB / gamma 2.2) and HDR10 (BT.2020 + PQ, 10-bit scanout, static metadata from EDID or user override);
   - color conversion done entirely in shaders;
   - an FP16 per-output intermediate that blends in gamma 2.2 (KWin and Jay both moved away from linear blending because translucency looked wrong), then a final encode pass;
   - a single user "SDR brightness" (reference white) knob, and a simple hue-preserving roll-off tone mapper;
   - an image description allowed to bypass the shader (direct scanout) only when it exactly matches the output.
8) Deliberately not in v1: ICC profiles, KMS color-pipeline offload, per-client passthrough of HDR metadata, HLG, night light, HDR on SDR laptops.
9) For frame scheduling, use a pure, fake-clock-testable state machine:
   - predict the next vblank from page-flip timestamps and start rendering at vblank − (estimated GPU+CPU time + margin), as cosmic-comp and KWin do;
   - fire an estimated-vblank timer to keep frame callbacks going when nothing redraws;
   - signal fifo and commit-timing barriers after each repaint.
10) VRR policy should be Off / OnDemand (fullscreen or rule-matched) / Always, defaulting to OnDemand. Rate-limit cursor-only commits under VRR. Add tearing via the open Smithay async-flip PR. Intel allows async flips only on the primary plane and only with certain modifiers.

## Recommendation

Build option A now, and keep a seam in the design so B and C can be added later as optimizations that never change the result.

1. Output color modes:
   - Sdr: gamma 2.2, BT.709 primaries, 8- or 10-bit.
   - Hdr10: PQ, BT.2020, XRGB2101010 scanout, Colorspace=BT2020_RGB, max bpc ≥ 10.
   - HDR_OUTPUT_METADATA is static per output, built from EDID and user overrides (peak, min, max-FALL). Program it only in ALLOW_MODESET commits (i915 does a fastset) when the mode is switched, never per client.
   - Leave CRTC GAMMA_LUT, DEGAMMA_LUT and CTM in bypass in v1.

2. Blend space. Use FP16, output primaries, gamma-2.2 encoding with 1.0 = reference white, and a sign-mirrored power so negative and >1 values survive.
   - Blending in a pure power curve is scale-invariant, so translucency and blur look the same in SDR and HDR modes.
   - Offer "linear" as a debug and preference switch, as Jay does.
   - Keep blur, shadows and Wobbly in this space.

3. Per-surface color description via wp_color_management_v1 v3.
   - Features: parametric, set_primaries, set_luminances, set_mastering_display_primaries, extended_target_volume, windows_scrgb, windows_bt2100.
   - Transfer functions: gamma22, srgb (deprecated but advertised for gamescope; treat as gamma 2.2), ext_linear, st2084_pq, bt1886. Add hlg later.
   - Intent: perceptual only. No ICC creator.
   - Also implement wp_color_representation_v1, because Vulkan YUV import (VkSamplerYcbcrConversion) needs coefficients and range, and alpha mode matters for premultiplication.
   - Surfaces with no description are treated as sRGB/gamma 2.2 at reference white.

4. Luminance mapping:
   - out = in × output_ref / content_ref, in linear light.
   - HDR → HDR tone mapping: a hue-preserving max(RGB) roll-off only above about 80% of the output peak.
   - HDR → SDR: the same curve with peak = reference white.
   - Replace with ICtCp intensity mapping later.

5. Direct scanout only when the element's description equals the output's; otherwise composite.

6. Frame scheduler: a pure state machine with an injected clock.
   - Predicted render-late start, with render time from Vulkan timestamp queries plus CPU element-building time.
   - An estimated-vblank timer for frame callbacks when idle.
   - Signal fifo barriers and commit timers after each repaint, for surfaces whose primary output is the repainted one.
   - Double buffering only in v1; triple buffering only when predicted render time exceeds the refresh interval.

7. VRR:
   - OnDemand by default; DP only on the A770; debounce toggles.
   - Skip or rate-limit cursor-only commits.
   - presentation-time refresh = min interval.
   - Compositor-side LFC postponed, since i915 has none; the panel self-refreshes at vmax meanwhile.

8. Tearing:
   - Merge Smithay PR #1325 and PR #1948 into the fork.
   - Allow async flips only for a fullscreen surface that asks for them through wp_tearing_control and is scanned out on the primary plane with an async-capable modifier; otherwise fall back to a normal vsync flip.

9. Capture: tone-map the FP16 intermediate to sRGB/gamma 2.2 for portal and screencast consumers by default, with an HDR (PQ) capture option later.

10. Deliberately NOT in v1:
   - ICC profiles (input or output)
   - KMS plane color pipelines
   - CRTC LUT offload
   - per-client HDR metadata passthrough
   - HLG
   - night light
   - HDR on SDR panels / backlight tricks
   - dynamic metadata
   - compositor-side LFC
   - multi-GPU
   - xe driver-specific work (i915 is the default for DG2)

## Verified facts

- wayland-protocols in the local clone is version 1.49. color-management-v1 is in staging with all interfaces at version 3. The 'srgb' and 'ext_srgb' transfer functions are deprecated since v2, which recommends gamma22 for video and graphics. v3 adds create_windows_bt2100 and get_image_description.  
  根拠: wayland-protocols 1.49: meson.build:2; staging/color-management/color-management-v1.xml:80,330-345,587,601 (as of 2026-09-09)
- color-representation-v1 is in staging at v1 and covers alpha modes (premultiplied electrical/optical, straight), YCbCr coefficients, range and chroma location.  
  根拠: wayland-protocols 1.49: staging/color-representation/color-representation-v1.xml:47,164-349 (as of 2026-09-09)
- presentation-time v2: when the refresh rate is variable, the 'refresh' argument must be a compositor-picked rate (for example the fastest) or 0. tearing-control, fifo and commit-timing are staging v1.  
  根拠: wayland-protocols 1.49: stable/presentation-time/presentation-time.xml:227-232; staging/tearing-control/tearing-control-v1.xml:26 (as of 2026-09-09)
- Smithay master (928d4a9, 2026-09-25) has no color-management/HDR code. The atomic request builder sets only connector CRTC_ID, CRTC ACTIVE/MODE_ID/VRR_ENABLED and plane properties, with no hook for Colorspace, HDR_OUTPUT_METADATA, max bpc or COLOR_PIPELINE.  
  根拠: Smithay, the upstream source read on 2026-09-25: src/backend/drm/surface/atomic.rs:1641-1676 (grep for color_management/HDR_OUTPUT/Colorspace in src/ is empty) (as of 2026-09-25)
- Smithay has VRR support. vrr_supported() reads vrr_capable and returns RequiresModeset for HDMI as a flicker workaround. use_vrr() tries a TEST_ONLY commit without modeset, then with modeset. DrmCompositor::use_vrr exists, as does FrameFlags::SKIP_CURSOR_ONLY_UPDATES.  
  根拠: smithay-upstream/src/backend/drm/surface/atomic.rs:558-686; src/backend/drm/compositor/mod.rs:1024-1040,2378-2394,2729-2746 (as of 2026-09-25)
- Smithay's atomic page_flip uses only PAGE_FLIP_EVENT|NONBLOCK. DRM_MODE_PAGE_FLIP_ASYNC is not supported in master.  
  根拠: smithay-upstream/src/backend/drm/surface/atomic.rs:868-900 (as of 2026-09-25)
- Smithay provides wp_fifo_v1, wp_commit_timing_v1 and wp_presentation. The compositor must query barriers and commit timers and signal them. anvil signals fifo barriers in post_repaint for surfaces whose primary scanout output is the repainted output.  
  根拠: smithay-upstream/src/wayland/fifo/mod.rs:1-60; src/wayland/commit_timing/mod.rs:1-50; anvil/src/state.rs:934-1010 (as of 2026-09-25)
- Relevant Smithay PRs are all unmerged: #1143 color management/representation protocols (Drakulix, draft, 'completely untested'); #982 color management with lcms2 (draft); #1325 wayland side of tearing control (open); #1948 DRM async page flip v2 (open, compositor passes a PresentationMode, reported working on AMD/NVIDIA, notes that some Intel formats cannot async flip); #2165 Vulkan renderer (early draft, 2026-09-09).  
  根拠: https://github.com/Smithay/smithay/pull/1143 ; https://github.com/Smithay/smithay/pull/982 ; https://github.com/Smithay/smithay/pull/1325 ; https://github.com/Smithay/smithay/pull/1948 ; https://github.com/Smithay/smithay/pull/2165 (as of 2026-09-28)
- Neither cosmic-comp nor niri master has HDR. cosmic-comp has a VRR policy (Force / Enabled = fullscreen only / Disabled) and sets SKIP_CURSOR_ONLY_UPDATES when a fullscreen client drives the refresh at 30 fps or more. niri has always-on and on-demand (window rule) VRR plus a VBlankThrottle for early vblanks.  
  根拠: the upstream sources read on 2026-09-25: cosmic-comp src/backend/kms/surface/mod.rs:1026-1085; niri src/backend/tty.rs:1342-1363,2287-2310; niri src/utils/vblank_throttle.rs (as of 2026-09-25)
- cosmic-comp scheduler: render start = estimated next presentation − (average submit time + 3 ms). Without samples it uses max(3 ms, refresh/2) + 3 ms. Under VRR, if more than one refresh interval has passed it presents immediately. There is an NVIDIA workaround because page flips return early.  
  根拠: repos/cosmic-comp/src/backend/kms/surface/timings.rs:282-391 (as of 2026-09-25)
- Out-of-tree Smithay HDR work: niri-spicy folds personal HDR branches (dividebysandwich, kode54) into a fork, not upstream. cosmic-hdr-reference uses an 8-bit intermediate plus a final SDR-to-PQ pass, disables direct/overlay scanout in HDR, and is validated on NVIDIA and AMD but not Intel.  
  根拠: https://github.com/niri-wm/niri/discussions/4311 ; https://github.com/franzjeger/cosmic-hdr-reference (as of 2026-09)
- Jay (own Vulkan renderer, not Smithay) blends in a dedicated FP16 ABGR16161616F buffer, cached per size through Weak references so it is freed when unused. Since 1.12.0 (2026-03-16) the blend space is configurable, and the default became sRGB/gamma 2.2 because linear blending made transparent textures lighter than intended. 1.14 added CM v3 / windows BT.2100 for Wine. 1.15.0 (2026-09-28) added plane color pipelines, disabled by default because of API and driver bugs.  
  根拠: repos/jay/src/gfx_apis/vulkan/format.rs:100; repos/jay/src/gfx_apis/vulkan/blend_buffer.rs; repos/jay/src/backends/metal/present.rs:276-281; repos/jay/release-notes.md:25-65,687-700,1095-1107,1747-1800 (as of 2026-09-28)
- KWin (Plasma 6.2) moved from linear blending to gamma 2.2 blending. 1.0 is the monitor's maximum luminance, the output is 10-bit instead of FP16, and the hardware scanout (CRTC) LUT does the final encoding. Reasons given: fullscreen-copy cost, banding, and translucency looking different when HDR is on.  
  根拠: https://zamundaaa.github.io/wayland/2024/11/02/hdr-and-color-management-in-kwin-part-4.html (as of 2024-11-02)
- KWin maps SDR and HDR content to the user's reference luminance ('SDR brightness') by linear scaling, and tone maps only the intensity (I) channel in ICtCp. Windows' use of the piecewise sRGB curve for SDR content in HDR mode brightens dark areas and is the well-known mistake to avoid.  
  根拠: https://zamundaaa.github.io/wayland/2024/11/06/hdr-and-color-management-in-kwin-part-5.html ; https://zamundaaa.github.io/colormanagement/2025/03/31/about-brightness.html (as of 2025-03-31)
- KWin sets Colorspace=BT2020_RGB and HDR_OUTPUT_METADATA in HDR mode. AMD's DP Colorspace was broken until Linux 6.8. Plasma 6.6 uses per-plane DRM color pipelines (1D LUT, multiplier, matrix; 3D LUT partial). Plasma 6.1 added dynamic triple buffering with render-time prediction that accounts for volatility.  
  根拠: https://zamundaaa.github.io/wayland/2024/05/11/more-hdr-and-color.html ; https://www.phoronix.com/news/Plasma-6.6-Per-DRM-Plane-Color ; https://zamundaaa.github.io/wayland/2024/06/25/fixing-kwin-perf-on-old-hardware.html (as of 2026)
- The wlroots 0.20 Vulkan renderer composites in two passes: a blend image, then an output shader. It implements color-management-v1, color-representation-v1 and tearing-control-v1, and builds HDR_OUTPUT_METADATA blobs from the output image description.  
  根拠: ~/git/wlroots (0.20.0-rc1) render/vulkan/pass.c:211,424-450; types/wlr_color_management_v1.c; backend/drm/atomic.c:207-244 (as of 2026-02-01)
- The DRM Color Pipeline API (DRM_CLIENT_CAP_PLANE_COLOR_PIPELINE, plane COLOR_PIPELINE, drm_colorop) was merged in Linux 6.19 with AMD and VKMS, and Intel plane color was added late in the same cycle.  
  根拠: https://www.phoronix.com/news/Linux-6.19-Released ; https://lwn.net/Articles/1046818/ ; https://www.igalia.com/2026/02/09/Linux-619-Released.html (as of 2026-02)
- i915/xe display (tags v6.19, v7.0, v7.2 and master 7.3-rc5): plane color pipelines exist for DISPLAY_VER ≥ 12, only on HDR planes. The pipeline is a pre-CSC 1D LUT (128 entries) → 3x4 CSC → post-CSC 1D LUT (32 entries). A 3D LUT appears only on DISPLAY_VER ≥ 35 primary planes. DG2 is display version 13, so it has this pipeline without the 3D LUT.  
  根拠: https://raw.githubusercontent.com/torvalds/linux/v7.2/drivers/gpu/drm/i915/display/intel_color_pipeline.c ; skl_universal_plane.c (v7.2 :3026-3027); intel_color_pipeline.c (v7.2 :14-51,156-181) (as of 2026-09-28)
- DG2 (xe_hpd_display) CRTC color: DEGAMMA_LUT has 129 entries and GAMMA_LUT 1024. HDR planes accept XRGB2101010 and XBGR16161616F scanout.  
  根拠: linux master drivers/gpu/drm/i915/display/intel_display_device.c:1123-1128,1233-1241 (scratchpad/idd.c); skl_universal_plane.c:141-171 (scratchpad/skl.c) (as of 2026-09-28)
- i915 DP connectors get Colorspace (DP enum), max bpc 6-12, HDR_OUTPUT_METADATA when the gamut-metadata DIP exists, and vrr_capable. HDMI connectors get Colorspace, HDR_OUTPUT_METADATA (ver ≥ 10) and max bpc 8-12, but no VRR.  
  根拠: linux master drivers/gpu/drm/i915/display/intel_dp.c:6932-6950; intel_hdmi.c:2721-2728 (as of 2026-09-28)
- intel_vrr_is_capable() allows VRR only on eDP and non-MST DP. It rejects every DP branch device, which explicitly includes a DP-to-HDMI 2.1 PCON (TODO in code). It requires MSA-ignore and an EDID VRR range wider than 10 Hz. The A770's HDMI 2.1 port goes through a PCON, so VRR on A770 under Linux means DisplayPort.  
  根拠: linux master drivers/gpu/drm/i915/display/intel_vrr.c:37-85 (scratchpad/intel_vrr.c); https://community.intel.com/t5/Graphics/HDMI-2-1-UHD-144Hz-Arc-A750-A770/m-p/1452946 (as of 2026-09-28)
- i915 VRR code has no low-framerate compensation. amdgpu implements it in its freesync module as BTR.  
  根拠: grep lfc/low frame in linux master intel_vrr.c returns nothing; drivers/gpu/drm/amd/display/modules/freesync/freesync.c:38-41 (as of 2026-09-28)
- On i915, a change of Colorspace or HDR_OUTPUT_METADATA sets crtc_state->mode_changed. It is handled as a fastset, but the atomic commit must carry ALLOW_MODESET.  
  根拠: linux master drivers/gpu/drm/i915/display/intel_atomic.c:134-146 (as of 2026-09-28)
- On i915, async flips work only on PLANE_1 (primary). For DISPLAY_VER ≥ 12 the allowed modifiers are LINEAR, X, Y, 4-tiled and the RC_CCS variants; the *_RC_CCS_CC and MC_CCS variants are rejected.  
  根拠: linux master skl_universal_plane.c:508-531,2940-2951 (scratchpad/skl.c) (as of 2026-09-28)
- xe still marks DG2 as require_force_probe=true, so i915 is the default driver for the A770. Display code, including color pipelines and VRR, is shared between the two.  
  根拠: linux master drivers/gpu/drm/xe/xe_pci.c:351-363 (as of 2026-09-28)
- Atomic async page flips (DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP) landed in Linux 6.8.  
  根拠: https://www.phoronix.com/news/Linux-6.8-Atomic-Async-Flips (as of 2024)
- Mesa 25.1 Vulkan WSI implements Wayland color management, giving VK_EXT_swapchain_colorspace colorspaces and VK_EXT_hdr_metadata in shared WSI code (so it covers ANV as well). Mesa 24.3 uses fifo-v1 and commit-timing-v1 for FIFO present mode.  
  根拠: https://gitlab.freedesktop.org/mesa/mesa/-/merge_requests/31991 ; https://www.phoronix.com/news/Mesa-24.3-Vulkan-FIFO (as of 2025)
- Client status: mpv 0.41 supports color-management and color-representation. Chromium 141 enables WaylandWpColorManagerV1 by default. Firefox has gfx.wayland.hdr. GTK color management is opt-in (GDK_DEBUG=color-mgmt). Mutter supports the protocol since GNOME 48. gamescope's Wayland backend refuses HDR unless the compositor advertises the (deprecated) srgb transfer function.  
  根拠: https://ubuntuhandbook.org/index.php/2025/12/mpv-0-41-0-improved-wayland/ ; https://www.phoronix.com/news/Chrome-Lands-Wayland-CM ; https://mastransky.wordpress.com/2026/01/23/firefox-linux-in-2025/ ; https://blogs.gnome.org/gtk/2024/08/11/the-colors-of-gtk/ ; https://www.phoronix.com/news/GNOME-wp_color_management_v1 ; https://github.com/ValveSoftware/gamescope/issues/2221 (as of 2026-09)
- Wine/Proton Wayland HDR games send invalid mastering metadata (for example min_lum ≥ max_lum, or swapped max_cll/max_fall). Compositors that follow the spec (KWin, sway) then kill the game with a protocol error.  
  根拠: https://github.com/ValveSoftware/Proton/issues/9672 ; https://github.com/GloriousEggroll/proton-ge-custom/issues/751 (as of 2026)
- wayland-rs issue #949 (open, 2026-07-26): a use-after-free in the server 'sys' (libwayland) backend when Chromium destroys a wp_image_description_v1 and reuses its id within one dispatch. It causes heap corruption shortly after binding wp_color_manager_v1.  
  根拠: https://github.com/Smithay/wayland-rs/issues/949 (as of 2026-07-26)

## Smithay status

### Provided

- DrmSurface/DrmCompositor VRR: vrr_supported(), use_vrr(), VRR_ENABLED in atomic state, FrameFlags::SKIP_CURSOR_ONLY_UPDATES
- wp_presentation (presentation-time) and DrmEventMetadata page-flip timestamps/sequence for feedback
- wp_fifo_v1 and wp_commit_timing_v1 protocol state as blockers (compositor must signal barriers)
- wp_content_type_v1 (useful as an input to VRR/tearing policy)
- Scanout plane assignment in DrmCompositor with per-element opt-out (an element returning no underlying storage is never scanned out)
- linux-drm-syncobj, dmabuf feedback, fractional-scale (existing infrastructure the HDR path relies on)

### Missing / partial

- wp_color_management_v1 (v3) and wp_color_representation_v1 server implementations: only draft PR #1143, not merged and untested
- Any color-aware renderer API: Frame::render_texture_from_to has no color description parameter; the only stock renderers are GLES/Pixman; the Vulkan renderer (#2165) is an early draft
- Connector color properties: Colorspace, HDR_OUTPUT_METADATA (blob), max bpc: not part of AtomicRequest
- DRM plane color pipeline (DRM_CLIENT_CAP_PLANE_COLOR_PIPELINE, COLOR_PIPELINE, colorop objects)
- DRM_MODE_PAGE_FLIP_ASYNC / tearing: PR #1948 (DRM) and PR #1325 (wp_tearing_control_v1) open
- EDID HDR static metadata parsing (max/min luminance, EOTF support, colorimetry block): not in smithay-drm-extras as far as grep shows; must use an EDID crate or own parser
- Frame scheduler / render-time estimator: left to the compositor (cosmic-comp and niri each have their own)

### Likely patches needed

- drm/surface/atomic.rs: add a typed ConnectorColorState {colorspace, hdr_output_metadata blob, max_bpc} to pending/current State, include it in build_request for both TEST_ONLY and real commits, and treat changes as needing ALLOW_MODESET (i915 does a fastset)
- DrmCompositor: API to set connector color state along with the next frame (commit_frame with modeset allowed) and to force full damage and reset swapchain buffers when the output encoding changes
- Merge or rebase PR #1948 (async page flip v2) and PR #1325 (tearing-control) into the fork; add Intel modifier filtering for async-capable swapchains (exclude *_CC and MC_CCS modifiers)
- Optional later: expose COLOR_PIPELINE/colorop discovery in DrmDevice (property mapping for colorop objects) if KMS offload is pursued
- Keep wayland protocol handlers for color-management in kokeWM or in a separate crate first; upstream later. The Frame trait itself does not need forking if kokeWM's own render elements implement RenderElement<KokeVkRenderer> and call renderer-specific color-aware draw methods

## Prior art

### KWin (Plasma 6.x)
- Approach: Fully color-managed pipeline. It blends in gamma 2.2 with 1.0 = display peak into a 10-bit buffer, and the CRTC LUT does the final encoding (no extra pass). SDR and HDR are scaled to a user reference luminance, and tone mapping works on ICtCp intensity. Colorspace=BT2020_RGB and HDR_OUTPUT_METADATA are set. Per-plane color pipelines arrived in 6.6. Render-time prediction is volatility-aware, with dynamic triple buffering.
- Lessons: Linear blending was tried and reverted: it was costly (FP16, fullscreen copy) and made translucency look different in HDR. Gamma 2.2, not piecewise sRGB. EDID luminance data is unreliable, so offer overrides. Driver bugs in Colorspace exist. KMS offload is an optimization that arrived years after the shader path.

### Jay
- Approach: Own Vulkan renderer with a complete color-management library (cmm/: primaries, EOTFs, luminance, render intents, Bradford). Blending happens in an FP16 buffer, deduplicated per size through Weak references; areas under an opaque topmost texture skip the blend buffer. Blend space is configurable and defaults to sRGB-gamma2.2. Supports CM v3 including windows_scrgb/bt2100. Plane color pipelines are matched by a generated path search, off by default. Has an HDR10 screenshot mode and cursor Hz limiting under VRR.
- Lessons: The closest architecture to kokeWM's Vulkan-only plan. Jay also ended up blending in gamma 2.2 by default. Hardware color blocks give output that differs from the shader path, so keep the shader path authoritative and allow offload only where it matches bit-exactly or near-exactly. Cache big intermediates by size and drop them when unused.

### wlroots 0.20 / sway
- Approach: Vulkan two-pass render: a linear blend image, then an output shader for the TF/primaries conversion. Implements color-management-v1, color-representation-v1 and tearing-control, and fills HDR_OUTPUT_METADATA from the output image description. HDR is toggled per output (render_bit_depth 10, hdr on).
- Lessons: The simple two-pass design is proven and debuggable. Per-output explicit HDR toggle is acceptable UX for v1.

### cosmic-comp
- Approach: No HDR in master. VRR policy: Force / Enabled (fullscreen-only) / Disabled. Timings module predicts vblank and renders at presentation − (average submit + 3 ms). Uses an estimated-vblank timer for frame callbacks.
- Lessons: A good template for the scheduler and VRR policy. Note its per-vendor workaround (NVIDIA returns early). On Intel, page-flip completion timing is reliable enough to use submit-time averaging.

### niri
- Approach: FrameClock with next_presentation_time (VRR: present immediately if more than one interval elapsed). VRR on-demand via window rules. VBlankThrottle for drivers delivering early vblanks. Frame callbacks throttled to 995 ms for invisible surfaces. HDR only in the out-of-tree niri-spicy.
- Lessons: On-demand VRR through window rules is a good fit for a floating WM. Guard against early vblanks.

### cosmic-hdr-reference (out of tree)
- Approach: Smithay and cosmic-comp patches: typed atomic connector HDR state (Colorspace, HDR_OUTPUT_METADATA, 10-bit), an 8-bit SDR intermediate followed by an SDR-to-PQ pass, HDR fullscreen passthrough, tearing via async flips.
- Lessons: Shows exactly which Smithay DRM patch is needed (typed connector HDR state). Its 8-bit intermediate is acknowledged as a shortcut; do FP16 or 10-bit instead. Not validated on Intel.

### Smithay PR #982 (Drakulix, lcms2)
- Approach: Put an input and output profile into the Renderer/Frame traits, use LittleCMS transforms with 3D LUTs in GLES, and fall back to disabling KMS scanout when the transform is not identity.
- Lessons: Changing Smithay's core traits is invasive and has stalled since 2023. Prefer keeping color logic in kokeWM and plugging it in through its own render elements and renderer.

### Weston / pq color-and-hdr docs
- Approach: The reference design for protocol semantics (the image description as display plus viewing environment, reference white mapping), maintained by the protocol authors.
- Lessons: Use the normative appendix TF definitions and 203 cd/m² default reference white for PQ/HLG.

## Options

### A. Shader-only pipeline with FP16 per-output intermediate (recommended v1) (effort M, risk low)
Composite every element into a per-output FP16 intermediate in a fixed blend space: gamma 2.2 encoded, output primaries, 1.0 = reference white, extended range above 1.0 for HDR highlights. A final full-screen pass decodes, tone-maps if needed and encodes into the scanout buffer: XRGB2101010 PQ/BT.2020 for HDR10, XRGB8888 or 2101010 gamma 2.2 for SDR. Each surface draw applies decode → 3x3 matrix → luminance scale → encode-to-blend-space in its fragment shader. Direct scanout is allowed only when the element's color description equals the output's.

Pros:
- Deterministic and identical on every output; easy to unit-test on CPU against the shader
- Blur and animations (the Wayfire-like effects) operate in one well-defined space
- Screen capture can read the intermediate and produce SDR or HDR for PipeWire without re-rendering
- No dependence on buggy or limited KMS color blocks (DG2 post-CSC LUT has only 32 entries)

Cons:
- Extra fullscreen pass and 8 B/px memory (≈66 MB per 4K output)
- Direct scanout of mismatched fullscreen content (for example an SDR game on an HDR output) goes through composition

### B. KWin-style: gamma-2.2 blending straight into a 10-bit scanout buffer, CRTC GAMMA_LUT does the encode (effort M, risk medium)
Render directly into the scanout buffer in gamma 2.2 with 1.0 = display peak, and program the 1024-entry CRTC GAMMA_LUT (plus CTM) to convert to PQ/BT.2020.

Pros:
- No extra pass and less memory bandwidth
- KWin has proven it on AMD

Cons:
- Precision and behaviour of DG2's multi-segment gamma LUT for PQ is unverified
- Screen capture sees gamma2.2-to-peak data and must re-encode
- Blending space tied to display peak changes when the peak override changes
- Harder to test; KMS bugs show up as colour errors

### C. Full KMS plane color-pipeline offload (effort XL, risk high)
Discover drm_colorop pipelines and program the pre-CSC LUT, CTM and post-CSC LUT per plane, so fullscreen or overlay content with a different color description can be scanned out directly. This is the model of Jay 1.15 and KWin 6.6.

Pros:
- Power savings and lowest latency for fullscreen HDR/SDR games and video

Cons:
- DG2 exposes it only on 3 HDR planes with a 32-entry post-CSC LUT
- Jay found real-world output mismatches and ships it disabled by default
- Colorop teardown and driver bugs were still being fixed in 2026
- Large matching and search complexity

### D. ICC/LittleCMS-driven 3D-LUT pipeline (effort L, risk medium)
Represent every transform as an lcms2 pipeline baked into a 3D LUT texture, as in Smithay PR #982.

Pros:
- Arbitrary ICC output profiles are supported from day one

Cons:
- Heavy dependency
- 3D LUT precision issues with PQ
- Most client content is parametric anyway
- Hard to reason about and to test

### E. Rebase an out-of-tree Smithay HDR branch (niri-spicy / cosmic-hdr-reference) (effort M, risk high)
Take an existing patch set instead of writing kokeWM's own.

Pros:
- Fast start for the KMS property plumbing

Cons:
- GLES-based while kokeWM is Vulkan-only
- 8-bit intermediate
- Unreviewed and not validated on Intel
- Another moving fork to track

### VRR policy: OnDemand default (fullscreen / window rule / content-type=game), plus Always and Off (effort S, risk low)
Per-output setting. OnDemand enables VRR_ENABLED while a fullscreen surface, or one matched by a rule or with content-type game/video, is the topmost element on that output. Under VRR, cursor-only updates are rate-limited or skipped (Smithay flag) and animations drive the output at maximum rate.

Pros:
- Avoids the flicker and brightness pumping of desktop VRR on VA/OLED panels
- Matches cosmic-comp and niri behaviour

Cons:
- Toggling may cause a visible glitch on some monitors; debounce toggles

### Scheduler: render at vblank (simple) vs predicted render-late (effort M, risk medium)
Simple: start composition as soon as the vblank event arrives. Predicted: start at next_vblank − (estimated render + 2–3 ms margin), estimated from Vulkan timestamp queries and a windowed max with a volatility term.

Pros:
- Simple is trivially correct
- Predicted cuts latency by up to one refresh and lets late client commits make the frame

Cons:
- Simple adds latency
- Predicted risks missed frames if the estimate is wrong, so it needs a fallback and telemetry

## Protocols and interfaces

- P0 wp_presentation (stable v2): Smithay provides it; kokeWM supplies accurate timestamps and flags (VSYNC | HW_CLOCK | HW_COMPLETION), and under VRR refresh = min interval
- P0 wp_fifo_v1 (staging v1): Smithay provides the state; the compositor must signal barriers after presentation (see anvil post_repaint). Required for Mesa FIFO present mode
- P0 wp_commit_timing_v1 (staging v1): Smithay provides the state; the compositor releases commits whose target time ≤ the frame's predicted presentation time
- P0 wp_color_management_v1 v3 (staging): NOT in Smithay master, only draft PR #1143. Implement in kokeWM or a sibling crate, using the pure-Rust wayland-backend (wayland-rs issue #949 affects the sys backend)
- P1 wp_color_representation_v1 (staging v1): NOT in Smithay master (draft PR #1143). Needed for YUV dmabufs and alpha modes
- P1 wp_tearing_control_v1 (staging v1): Smithay PR #1325 open, not merged
- P2 wp_content_type_v1: Smithay provides it; an input to VRR on-demand policy
- P0 KMS VRR_ENABLED (CRTC) / vrr_capable (connector): Smithay provides it. i915 supports it on DP/eDP only, not via PCON/HDMI
- P0 KMS connector 'Colorspace' (BT2020_RGB), 'HDR_OUTPUT_METADATA' (blob, struct hdr_output_metadata type1 with EOTF=PQ), 'max bpc': missing in Smithay, fork patch needed. On i915, changes require ALLOW_MODESET (fastset)
- P0 KMS page-flip events with timestamps (DRM_EVENT_FLIP_COMPLETE, CLOCK_MONOTONIC): Smithay provides them via DrmEvent/DrmEventMetadata
- P1 DRM_MODE_PAGE_FLIP_ASYNC with atomic (DRM_CAP_ATOMIC_ASYNC_PAGE_FLIP, Linux ≥ 6.8): Smithay PR #1948 open. Intel: primary plane only, modifier restrictions
- P2 DRM_CLIENT_CAP_PLANE_COLOR_PIPELINE + plane COLOR_PIPELINE + drm_colorop (Linux ≥ 6.19; DG2 has pre-CSC LUT 128 / CTM 3x4 / post-CSC LUT 32 on HDR planes): missing in Smithay
- P2 CRTC GAMMA_LUT (1024) / DEGAMMA_LUT (129) / CTM on DG2: Smithay has legacy gamma only; not needed in v1
- P0 EDID CTA-861 HDR static metadata block and colorimetry block parsing (EOTF support, max/min luminance): own parser or EDID crate; not in Smithay
- P0 Vulkan: VK_EXT_image_drm_format_modifier, VK_KHR_external_memory_fd / dma-buf, sync_file import/export, R16G16B16A16_SFLOAT color attachment with blending, A2R10G10B10 render target. P1: timestamp queries (vkCmdWriteTimestamp, VK_KHR_calibrated_timestamps) for render-time estimation; VkSamplerYcbcrConversion for YUV
- P1 xdg-desktop-portal ScreenCast via PipeWire: export an SDR-tone-mapped stream by default. PipeWire HDR metadata is a later item

## Design sketch

Crate/module layout (each unit has one sentence of responsibility; traits at boundaries; pub(crate) by default):

color/ (pure math, no GPU, no Wayland; thiserror ColorError)
  pub struct Primaries { r, g, b, white: Chromaticity }        // + named constants BT709, BT2020, DISPLAY_P3
  pub enum TransferFunction { Gamma22, Srgb /*treated as Gamma22*/, ExtLinear, Pq, Bt1886, Power(f32) }
  pub struct Luminance { min: f32, max: f32, reference: f32 }  // cd/m²
  pub struct ColorDescription { primaries, tf, luminance, mastering: Option<Mastering>, target: Option<Luminance> }
  pub struct DescriptionId(u64); pub struct DescriptionRegistry  // interning: Arc<ColorDescription>, dedup by value, counters of live objects for leak tests
  pub struct ToneMap { src_peak: f32, dst_peak: f32 }         // hue-preserving maxRGB roll-off
  pub struct SurfaceTransform { decode: TransferFunction, matrix: [[f32;3];3], lum_scale: f32, tone_map: Option<ToneMap> } // content → blend space
  pub struct EncodeTransform { tone_map: Option<ToneMap>, matrix, lum_scale, encode: TransferFunction } // blend space → scanout
  pub fn surface_transform(src: &ColorDescription, blend: &BlendSpace) -> SurfaceTransform
  pub fn encode_transform(blend: &BlendSpace, out: &ColorDescription) -> EncodeTransform
  pub struct BlendSpace { primaries: Primaries, encoding: BlendEncoding /* Gamma22 | Linear */, reference_white: f32 }
  // CPU reference implementation `fn apply(&self, rgb: [f32;3]) -> [f32;3]` for every transform, used by tests and shader-parity tests

output_color/ (decides how one output is driven; pure)
  pub enum OutputColorMode { Sdr { depth: BitDepth }, Hdr10 { sdr_white_nits: f32, peak_override: Option<f32>, min_override: Option<f32> } }
  pub struct DisplayCaps { eotfs: EotfSet, max_lum: Option<f32>, max_fall: Option<f32>, min_lum: Option<f32>, primaries: Option<Primaries>, colorimetry_bt2020: bool } // from EDID
  pub struct OutputColorPlan { scanout_format: Fourcc, output_cd: Arc<ColorDescription>, blend: BlendSpace, encode: EncodeTransform, kms: ConnectorColorState }
  pub fn plan(mode: &OutputColorMode, caps: &DisplayCaps) -> Result<OutputColorPlan, PlanError>
  pub struct ConnectorColorState { colorspace: Colorspace, hdr_metadata: Option<HdrStaticMetadata>, max_bpc: u8 }  // compared for "needs modeset"

kms_color (in the Smithay fork, drm/surface/atomic.rs)
  impl AtomicDrmSurface { pub fn set_connector_color_state(&self, s: ConnectorColorStateRaw) -> Result<(), Error> } // stored in pending State, emitted by build_request, forces ALLOW_MODESET
  + PR #1948 PresentationMode { Vsync, Async } on queue_frame

render/ (Vulkan renderer implementing Smithay Renderer/Frame + kokeWM extensions)
  trait ColorAwareFrame { fn draw_surface(&mut self, tex: &VkTexture, xf: &SurfaceTransform, src, dst, damage, opaque, alpha) -> Result<(), RenderError>;
                          fn draw_effect(&mut self, effect: &dyn EffectPass /*blur, shadow, wobbly mesh*/, ...) }
  struct OutputTarget { intermediate: Rc<Fp16Image> /* pooled by (w,h) via Weak, like Jay */, finish(): runs EncodeTransform into bound scanout dmabuf }
  kokeWM render elements implement smithay::RenderElement<KokeVkRenderer> and call ColorAwareFrame; underlying_storage() returns None unless element CD == output CD (scanout gate)

color_protocol/ (Wayland frontend for wp_color_management_v1 + wp_color_representation_v1)
  translates requests into DescriptionRegistry lookups; strict spec validation; double-buffered SurfaceColorState in cached_state;
  sends preferred_changed2 when the surface's primary output (or its plan) changes; output image description = OutputColorPlan.output_cd

frame_sched/ (pure logic; injected Clock trait; emits actions)
  trait Clock { fn now(&self) -> Duration }
  struct FrameClock { last_presented: Option<Duration>, interval: Duration, min_interval: Duration, vrr: bool }  // fn next_presentation(now) -> Duration; handles early vblanks
  struct RenderTimeEstimator { samples: RingBuf<(cpu, gpu)> } // fn estimate() -> Duration = max(window) + k*stddev
  enum SchedState { Idle, Queued{at}, WaitingForVblank{redraw_needed}, WaitingForEstimatedVblank{queued: bool} }
  enum SchedAction { ArmTimer(Duration), RenderNow{target_presentation: Duration}, SendFrameCallbacks{seq}, SignalBarriers{target: Duration} }
  impl RepaintScheduler { fn on_damage(&mut self, now) -> Vec<SchedAction>; fn on_timer(..); fn on_vblank(&mut self, ts, seq) -> Vec<SchedAction>; fn on_submit_failed(..) }
  fn vrr_decision(cfg: VrrMode, scene: &SceneSummary /* fullscreen?, rule match, content_type, tearing hint, animations, cursor_only */) -> VrrDecision { vrr: bool, skip_cursor_only: bool, async_flip: bool }

app layer (kokewm binary, anyhow ok): per-output OutputDriver wires DrmCompositor + OutputColorPlan + RepaintScheduler + renderer;
  applies ConnectorColorState on mode change (modeset commit), resets damage/buffers, recomputes preferred descriptions.

Data flow per frame: scheduler.RenderNow(target) → collect elements (each with SurfaceTransform from surface CD → blend space) → DrmCompositor.render_frame (our renderer composes into the FP16 intermediate, then the encode pass writes into the swapchain buffer) → queue_frame (vsync or async) → vblank event → FrameClock.presented → presentation feedback + frame callbacks + fifo/commit-timing signalling.

## Pitfalls

- Piecewise sRGB vs gamma 2.2: decode sRGB-tagged and untagged content with pure gamma 2.2 (the protocol deprecated 'srgb' in v2). Using the piecewise curve lifts shadows, the Windows HDR mistake.
- Blending in PQ (or any HDR-encoded) space makes translucency and blur look wrong. Blending in linear light makes translucent UI look lighter than intended by toolkits; KWin and Jay both reverted to gamma 2.2 blending.
- i915 treats a Colorspace or HDR_OUTPUT_METADATA change as a mode change (fastset) that needs ALLOW_MODESET, so don't forward per-game metadata per frame. Keep metadata static per output.
- A770 HDMI goes through a DP-to-HDMI PCON, and i915 refuses VRR on any DP branch device. Tell users to connect VRR monitors via DisplayPort. HDMI VRR not working is expected behaviour, not a kokeWM bug.
- i915 has no LFC. Below the panel's VRR minimum the display self-refreshes at vmax, and frame pacing can judder. Don't assume amdgpu-like BTR behaviour.
- Under VRR, cursor-only updates make the refresh rate spike and can flicker. Use the cursor plane, and skip or rate-limit cursor-only commits (Smithay SKIP_CURSOR_ONLY_UPDATES, Jay's vrr_cursor_hz).
- Direct scanout or overlay planes silently bypass the shader color conversion. Gate scanout on an exact color-description match, or colors will be wrong only when a window is fullscreen.
- Intel async flips: primary plane only; only an FB change is allowed; RC_CCS_CC and MC_CCS modifiers are rejected. Allocate tearing-eligible buffers accordingly, and fall back to vsync when a flip is rejected (EINVAL).
- Intel plane color pipelines (6.19+): the post-CSC LUT has only 32 entries, too coarse for PQ. Drivers had teardown leaks and bugs in 2026, and Jay found output mismatches. Do not depend on them in v1.
- EDID luminance values are often missing or wrong. Provide user overrides for peak, min and max-FALL, and a sane default (for example 1000/0.005 nits for PQ targets, 203-nit reference white).
- Protocol strictness: invalid client metadata must raise the spec's protocol errors, and Proton games have died from this on KWin and sway. Follow the spec exactly (no stricter checks), and consider opt-out logging for debugging.
- gamescope nested HDR checks that the 'srgb' TF is advertised even though it is deprecated; advertise it for compatibility.
- wayland-rs issue #949: use-after-free in the libwayland-sys server backend with image-description id reuse (Chromium). Use the pure-Rust backend (Smithay default) and fuzz the create/destroy/id-reuse path in tests.
- GPU memory: an FP16 intermediate is 8 B/px (≈66 MB at 4K) per output, and blur ping-pong buffers double it. Pool them by quantized size, as in the user's Wayfire blur patch, and free them when an output is disabled or its mode changes. Count live VkImages in debug builds.
- Damage tracking does not know about color-state changes. Changing SDR brightness, HDR mode or the tone-map target must force full damage and reset DrmCompositor swapchain buffers.
- Screen capture from an HDR output taken without tone mapping looks washed out or clipped in SDR consumers (portals, OBS). Encode captures explicitly in SDR by default.
- Scheduling: some drivers deliver early vblanks (niri's VBlankThrottle), and render-time estimates spike after mode changes or shader compiles. Clear the history on mode or refresh changes, and use a volatility-aware margin rather than the mean.
- A frame callback storm or starvation happens when nothing redraws. Use an estimated-vblank timer to keep clients paced (cosmic-comp and niri pattern), and throttle hidden surfaces to about 1 Hz.
- fifo-v1 barriers must be signalled per output where the surface is primarily scanned out. Signalling on every output makes FIFO clients run at the fastest monitor's rate across mixed-refresh setups.
- xe does not bind DG2 by default (force_probe); test on i915. Display code is shared, so behaviour should match.

## Test strategy

1) Pure unit tests with TDD for color/:
   - every transfer function round-trips within 1e-5 relative error;
   - PQ encode and decode match reference values from the ST 2084 formula at 0, 100, 203, 1000 and 10000 nits;
   - the matrix from primaries to XYZ matches published BT.709 and BT.2020 matrices;
   - Bradford adaptation;
   - the reference-white mapping law out = in × out_ref / in_ref;
   - tone-map monotonicity and hue preservation (the ratio between channels is kept);
   - gamma-2.2 blending of SDR content is scale-invariant between SDR and HDR modes (property test with proptest).

2) Planner tests for output_color::plan() over a table of DisplayCaps (no HDR block, PQ without luminance, lying EDID) to OutputColorPlan / ConnectorColorState. Assert that 'needs modeset' is reported only when the ConnectorColorState changes.

3) Shader parity tests:
   - render each SurfaceTransform and EncodeTransform on a headless Vulkan device into an R16G16B16A16_SFLOAT image, read it back, and compare with the CPU reference apply();
   - run on lavapipe in CI and on ANV (A770) locally, with a tolerance of about 1e-3.

4) Protocol tests: an in-process Wayland client harness (wayland-client) that runs the create_parametric / windows_scrgb / windows_bt2100 flows, invalid-luminance errors, preferred_changed2 on output move, and rapid create/destroy with id reuse. Assert that DescriptionRegistry live counts return to baseline (leak test).

5) Scheduler tests: RepaintScheduler driven by a FakeClock and scripted vblank events (fixed 60/144 Hz, VRR 48-144, early vblank, missed deadline, idle). Assert the emitted SchedActions: render start time, frame-callback cadence, fifo/commit-timer signalling. vrr_decision() is table-tested.

6) KMS tests:
   - a recording fake behind a small trait over the atomic commit, to assert which properties are set and with which flags (TEST_ONLY and ALLOW_MODESET);
   - on hardware, check state with drm_info, and use the DRM debug log (drm.debug=0x1e) to confirm the fastset and no full modeset on HDR toggle.

7) Manual hardware validation on A770 over DP:
   - mahkoh/wayland-color-test and mpv HDR test patterns (--vo=gpu-next --target-colorspace-hint);
   - Chromium HDR YouTube;
   - a Proton game with PROTON_ENABLE_WAYLAND=1 PROTON_ENABLE_HDR=1;
   - the monitor OSD for HDR mode and live refresh rate under VRR;
   - vkcube / presentation-time logging for FIFO pacing;
   - intel_gpu_top plus a GPU memory counter over a 1-hour churn of window open/close, animations and blur, to catch VRAM growth.

## Open questions for user

- Which monitor(s) will you use for HDR and VRR (model, OLED vs LCD with local dimming, VRR range)? Are they on DisplayPort? A770 HDMI cannot do VRR on Linux.
- Should HDR be an always-on desktop mode on that monitor, or should it switch on only for games and video? Switching costs a modeset-flagged commit (fastset on i915), and many monitors blank briefly.
- Is the FP16 intermediate acceptable, at about 66 MB per 4K output plus blur buffers? Or do you prefer KWin's 10-bit plus CRTC-LUT approach and accept more risk on DG2?
- Blending look: default to gamma-2.2 blending, which matches KWin, Jay and most apps' expectations for translucent UI and blur, with linear as an option?
- What default VRR policy do you want: on-demand for fullscreen and window rules only, or always-on on the desktop?
- Do you need tearing (async flips) for competitive games in v1, or can it wait until the Smithay async-flip PR is merged into the fork?
- Is SDR-tone-mapped screen capture enough initially, or do you need HDR (PQ) recording or screenshots through the portal?
- Should kokeWM stay on i915 (the default) for DG2, or do you run xe with force_probe for its runtime power management?
