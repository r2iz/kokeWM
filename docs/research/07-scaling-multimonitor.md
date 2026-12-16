# Robust multi-monitor support with mixed fractional scales, plus output management (fractional-scale/viewporter/preferred_buffer_scale, pixel snapping, cursor/effects/capture scaling, Xwayland scaling, wlr-output-management/hotplug/mirroring, coordinate-type design and property tests)

確信度: **high**

## Executive summary

Smithay (master, 2026-09-25) already covers the protocol plumbing for mixed-scale setups: wp_fractional_scale_v1, wp_viewporter, wl_surface v6 preferred_buffer_scale/transform (send_surface_state), wl_output/xdg-output (including a per-client "client_scale" for Xwayland), cursor-shape v2, output enter/leave (output_update), and primary-scanout-output tracking. So this area probably needs no fork patches. The hard part is policy and rounding, and those belong in kokeWM's own code. Do not use smithay::desktop::Space for layout, because it stores window positions as i32 logical. Follow niri: keep window positions as f64 in a global logical space, snap to each output's physical pixel grid at render time, and turn rectangles into pixels by rounding their edges, not their sizes. Smithay's WaylandSurfaceRenderElement already computes size as round(loc+size)-round(loc). Scales should be an exact integer type counted in 1/120 steps (as Jay does), because wp_fractional_scale sends n/120 values and the spec requires round-half-away-from-zero for toplevel buffer sizes. niri and cosmic are mostly one-output-per-window designs. A floating WM needs an explicit rule for which scale a window that spans outputs gets. I recommend the output with the largest visible area, with a hysteresis threshold, kept separate from the output that drives frame callbacks. Smithay's default compare function prefers higher refresh rate, which is wrong for choosing a scale. For Xwayland, xwayland-satellite (spawned on demand, as niri does) is the right first step, since the user accepted blur. It uses a single X scale, and its README says mixed-DPI setups get the smallest monitor's DPI. The upgrade path is Smithay's X11Wm plus set_client_scale plus XSETTINGS Xft/DPI, which cosmic-comp ships as "descale_xwayland". Wayfire 0.11 added per-output X scaling through a separate physical-pixel X layout. Rootless Xwayland itself still has no per-window HiDPI as of the 26.1 RCs (Aug 2026). For output management, Smithay has no wlr-output-management-unstable-v1, so we implement v4 ourselves; niri's ~860-line implementation is a good reference. Its `test` request should do a real DRM atomic TEST_ONLY commit, which niri leaves as a FIXME. Our own config and profiles should stay the source of truth. Mirroring is not in the wlr protocol and should come later. The experimental xx-fractional-scale-v2 (KDE, 8.24 fixed point, pixel-precise client coordinates) is the long-term fix for logical-integer rounding. The core should keep a per-surface "client coordinate scale" concept so it can be adopted later. Layout maths should live in a pure crate without I/O, tested with proptest (edge rounding, no gaps, idempotent snapping, exact n/120 arithmetic, reachable output union, hysteresis without oscillation), plus golden-image gap tests on the Vulkan renderer.

## Recommendation

1) Build a pure `kokewm-geom` library crate first (TDD, proptest). It holds: Scale120 (exact n/120 plus round-half-away integer maths); markers Global and OutputLocal on Smithay's generic geometry; OutputFrame (origin i32 Global, mode px, Scale120, Transform), the only way to convert Global<->Physical; snapping (round the origin to the output-local pixel grid, then convert rectangles by rounding edges); output auto-placement; pointer clamping; and a ScaleSelector (largest visible area + hysteresis). No Smithay I/O and no Wayland objects in this crate.
2) Rounding policy, in order of application: (a) scales are n/120 exactly; auto-picked scales additionally give integer logical output sizes (Mutter rule), while user-set scales may be any n/120, with a log warning if the logical size is fractional. (b) Output positions are i32 Global. (c) Window positions are f64 Global and are never rounded in the model. At render time, per output, compute the output-local physical origin with round(). Sizes follow the fractional-scale spec (round-half-away of logical*scale) so client buffers map 1:1 and are never resampled when not animating. (d) Derived rectangles (decorations, blur regions, damage) are converted with edge rounding: round(x0*s), round(x1*s). (e) Borders and gaps use a max(1px) rule. (f) Post-round anything that went through f64 addition (niri lesson).
3) Scale sent to clients: floating windows use the largest-visible-area output with hysteresis. Popups and subsurfaces inherit from their root. Layer surfaces use their own output. Cursor and DnD surfaces use the max overlapping scale. Always send both wp_fractional_scale (preferred) and preferred_buffer_scale = ceil (for v6-only clients). Clamp to >= 1.0 unless the user explicitly configures < 1 (Chromium issue). Keep frame-callback/VRR pacing output selection as a separate policy.
4) Cursor: render named cursors per output at pixel size round(base_size*scale), loading the nearest theme size >= target and scaling down with linear filtering. Cache is keyed by (shape, px_size) and holds only the scales currently in use (Jay-style registry), evicted when outputs or scales change. The hotspot is computed per output.
5) Effects: blur, wiggle and decorations are specified in logical units and rendered per output at that output's scale. Blur kernels and radii are converted per output. Offscreen and animation buffers are allocated per (window, target scale) from a pool with explicit release on output removal, scale change and animation end (lesson from the user's Wayfire blur patch). Wiggle meshes live in Global space so the deformation is continuous across output seams.
6) Capture: output capture = output mode pixels. Window capture = window size at its current preferred scale (to_physical_precise_up). Optionally pin the capture scale for a session so moving the window between outputs does not force buffer renegotiation (fewer dropped frames). When the size really changes, re-send ext-image-copy-capture constraints.
7) Xwayland: M1 = xwayland-satellite behind an `XwaylandBridge` boundary (spawn on demand, niri pattern). Later = Smithay X11Wm + client_scale + XSETTINGS (cosmic 'descale' modes), selectable by config. The Wayfire-style per-output X layout is only an optional experiment.
8) Output management: implement wlr-output-management v4 (with adaptive_sync) and wlr-output-power-management in the app layer, on top of an OutputManager with EDID-identity profiles. test() must perform a real atomic TEST_ONLY. Debounce hotplug (Arc + DP MST can flap). On removal, re-home windows whose visible area drops below a threshold, keeping their relative position. Mirroring (later): render the mirrored region per target output at that output's scale, via our own IPC/config, since wlr has no mirror concept.
9) Keep xx-fractional-scale-v2 in mind: store a per-surface 'client coordinate scale' concept in the surface model (default 1), so pixel-precise sizes can be adopted later without redesign.

## Verified facts

- Smithay defines coordinate-space marker types Logical, Physical, Buffer, Raw (public) and Client (pub(crate), used for Xwayland/client scale); Point/Size/Rectangle are generic over any Kind marker, so compositors can add their own markers.  
  根拠: scratchpad/repos/smithay-upstream/src/utils/geometry.rs:10,15,19,23,27,385 (as of smithay master 928d4a9 (2026-09-25))
- cosmic-comp adds its own Global and Local marker types on top of Smithay's generic Point/Size/Rectangle, with extension traits (as_global, to_local(output), ...).  
  根拠: scratchpad/repos/cosmic-comp/src/utils/geometry.rs:14-60 (as of cosmic-comp 9f746ea (2026-09-25))
- Smithay output::Scale has Integer, Fractional(f64) and Custom{advertised_integer, fractional}; integer_scale() for Fractional is ceil(), which is what integer-only protocols (wl_output.scale, preferred_buffer_scale) see.  
  根拠: scratchpad/repos/smithay-upstream/src/output.rs:177-215 (as of 2026-09-25)
- Smithay send_surface_state() sends wl_surface.preferred_buffer_scale/transform only for wl_surface version >= 6 and only on change (cached in SuggestedSurfaceState).  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/compositor/mod.rs:411-431; src/wayland/compositor/tree.rs:536-555 (as of 2026-09-25)
- Smithay implements wp_fractional_scale_manager_v1 (version 1) with per-surface set_preferred_scale(f64).  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/fractional_scale/mod.rs:81-97,237-256 (as of 2026-09-25)
- The fractional-scale-v1 spec says buffer size = surface size * scale, wl_surface buffer scale stays 1, toplevel sizes are rounded halfway away from zero, subsurface rounding is undefined, and the scale is sent as a numerator over 120.  
  根拠: scratchpad/repos/wayland-protocols/staging/fractional-scale/fractional-scale-v1.xml:26-44,97 (as of wayland-protocols 819004a (2026-09-09))
- Smithay renders surface trees at an integer physical location, and WaylandSurfaceRenderElement computes its physical size as round(location+size)-round(location) (edge rounding), which keeps adjacent subsurfaces free of seams.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/renderer/element/surface.rs:152-156,326-329,363-365 (as of 2026-09-25)
- smithay::desktop::Space stores element and output locations as Point<i32, Logical>.  
  根拠: scratchpad/repos/smithay-upstream/src/desktop/space/mod.rs:102,323,354 (as of 2026-09-25)
- Smithay output_update() sends wl_surface enter/leave for a whole surface tree, based on an i32 logical overlap rectangle per output.  
  根拠: scratchpad/repos/smithay-upstream/src/desktop/space/wayland/mod.rs:24-80 (as of 2026-09-25)
- Smithay's default_primary_scanout_output_compare switches the primary output when the new one has at least 2x the visible area OR a higher refresh rate; the compare function is pluggable.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/renderer/element/mod.rs:428-457; src/desktop/wayland/utils.rs:180-205 (as of 2026-09-25)
- cosmic-comp picks each surface's fractional scale from its primary scan-out output and clamps it to >= 1.0 as a Chromium workaround; new fractional-scale objects fall back to root surface, then visible output, then the seat's active output.  
  根拠: scratchpad/repos/cosmic-comp/src/state.rs:957-1000; src/wayland/handlers/fractional_scale.rs:11-58 (as of 2026-09-25)
- niri keeps layout positions in f64 logical coordinates, rounds them to the output's physical pixel grid at render time (to_physical_precise_round(scale).to_logical(scale)), post-rounds to fight f64 drift, and asserts this in verify_invariants.  
  根拠: scratchpad/repos/niri/src/layout/floating.rs:88,318-344; src/layout/monitor.rs:1496-1500,2220-2230; src/layout/focus_ring.rs:117-122 (as of niri 1f03391 (2026-09-25))
- niri has helpers round_logical_in_physical and round_logical_in_physical_max1 (for borders and gaps, so they never vanish), and send_scale_transform, which sends both the integer preferred_buffer_scale and the fractional preferred scale.  
  根拠: scratchpad/repos/niri/src/utils/mod.rs:177-199,266-276 (as of 2026-09-25)
- niri snaps configured scales to multiples of 1/120 (closest_representable_scale) and ports Mutter's monitor-scale guessing heuristic (135 dpi target below 20 inches, 110 dpi above, steps of 0.25, minimum logical area 800x480).  
  根拠: scratchpad/repos/niri/src/utils/scale.rs:8-58,70-119 (as of 2026-09-25)
- Jay represents scale as Scale(u32) in 1/120 units and converts logical to pixels with integer round-half-away-from-zero arithmetic.  
  根拠: scratchpad/repos/jay/src/scale.rs:14-64 (as of jay cc66acd (2026-09-28))
- niri gives cursor and DnD surfaces the maximum fractional scale among overlapped outputs (with a FIXME about transforms), and renders named xcursors from a cache keyed by (icon, integer scale), with the hotspot computed per output.  
  根拠: scratchpad/repos/niri/src/niri.rs:4015-4060,4086-4128,3885-3899; src/cursor.rs:107-143 (as of 2026-09-25)
- niri places outputs at integer logical positions: configured positions are rejected if they overlap, and unconfigured outputs go left-to-right sorted by make/model/serial, then connector name.  
  根拠: scratchpad/repos/niri/src/niri.rs:2840-2960 (as of 2026-09-25)
- Mutter only offers fractional scales for which width*den % num == 0 and height*den % num == 0, so logical output sizes are integers (denominator <= 4, scale range 1..4).  
  根拠: https://gitlab.gnome.org/GNOME/mutter/-/raw/main/src/backends/meta-monitor.c (for_each_scale / meta_get_closest_monitor_scale_factor_for_resolution) (as of 2026-09-28)
- Smithay has per-client fractional client_scale (CompositorClientState::set_client_scale). Smithay applies it to wl_output/xdg-output geometry and to X11Wm geometry, which enables KWin-style Xwayland scaling. anvil, cosmic-comp and pinnacle use it.  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/compositor/mod.rs:663-676; src/wayland/output/xdg.rs:55-74; src/xwayland/xwm/surface.rs:466-472; anvil/src/state.rs:830-836; commit ff1689b4 (2025-04-02) (as of 2026-09-25)
- cosmic-comp's Xwayland descaling sets the client_scale to the max output scale (or a chosen 'xwayland_primary' output's scale), pushes XSETTINGS Xft/DPI, Gdk/UnscaledDPI, Gdk/WindowScalingFactor and Gtk/CursorThemeSize through X11Wm::set_xsettings, then reconfigures all X11 window geometries.  
  根拠: scratchpad/repos/cosmic-comp/src/xwayland.rs:640-740; smithay-upstream/src/xwayland/xwm/mod.rs:1372 (as of 2026-09-25)
- niri integrates xwayland-satellite by owning the X11 sockets and spawning satellite on demand.  
  根拠: scratchpad/repos/niri/src/utils/xwayland/mod.rs:1-60; src/utils/xwayland/satellite.rs:35-53 (as of 2026-09-25)
- xwayland-satellite needs xdg_shell and wp_viewporter (used for scaling), acts as an XSETTINGS manager, and for mixed-DPI setups 'will choose the smallest monitor's DPI'.  
  根拠: https://raw.githubusercontent.com/Supreeeme/xwayland-satellite/main/README.md (as of 2026-09-28)
- There is an open xwayland-satellite issue about blurry X11 content at scale 1.25 at certain window sizes (reported on Jay, Aug 2026).  
  根拠: https://github.com/Supreeeme/xwayland-satellite/issues/479 (as of 2026-08-14)
- Wayfire's workarounds/force_xwayland_scaling gives X11 a separate xdg-output layout: outputs laid out left-to-right at their transformed physical resolution. Each X window is scaled by its output's scale.  
  根拠: ~/git/wayfire-github/src/core/xdg-output-management.cpp:141-170; src/view/xwayland/xwayland-toplevel.cpp:58-93; metadata/workarounds.xml:108-112 (as of wayfire-github 4ffa601 (2026-05-11))
- Wayfire 0.11.0 (2026-07-30) shipped floating-point geometry for fractional scaling and Xwayland HiDPI support.  
  根拠: https://alternativeto.net/news/2026/7/wayfire-0-11-0-adds-improved-fractional-scaling-and-xwayland-hidpi-support/ (as of 2026-07)
- Jay offers an X scaling mode 'DOWNSCALED': a wire scale for all Xwayland clients equal to the max ceil(scale) of the outputs in use, with the X app scaling itself (e.g. GDK_SCALE).  
  根拠: scratchpad/repos/jay/src/state.rs:1929-1956; jay-config/src/xwayland.rs:20-41 (as of 2026-09-28)
- Hyprland's xwayland force_zero_scaling makes X windows unscaled (1 buffer pixel per physical pixel); users then set toolkit scaling such as GDK_SCALE.  
  根拠: https://wiki.hypr.land/Configuring/Advanced-and-Cool/XWayland/ ; https://github.com/hyprwm/Hyprland/issues/2985 (as of 2026-09-28)
- Xwayland 26.1 RC (Aug 2026) is a large feature release (rootful clipboard bridge, Xi2 multi-seat, wl_fixes, xdg-system-bell, RandR emulation fixes). The reported changes list no rootless per-window HiDPI; mixed-scale rootless scaling is still the compositor's job.  
  根拠: https://www.phoronix.com/news/XWayland-26.1-RC1 (as of 2026-08)
- wayland-protocols has an experimental xx-fractional-scale-v2 (maintainer Xaver Hugl) with bidirectional per-surface scale factors in 8.24 fixed point, so client and compositor can talk in pixel-precise coordinates.  
  根拠: scratchpad/repos/wayland-protocols/experimental/xx-fractional-scale/xx-fractional-scale-v2.xml:26-120; README (as of 2026-09-09)
- KWin 6.3 overhauled fractional scaling to snap everything to the screen's pixel grid, which reduced blur and gaps.  
  根拠: https://blogs.kde.org/2024/12/14/this-week-in-plasma-better-fractional-scaling/ (as of 2024-12)
- Smithay does NOT implement wlr-output-management-unstable-v1. niri (v4, 862 lines), cosmic-comp and pinnacle each implement it. niri's apply path has 'FIXME: actually test the configuration with TTY'.  
  根拠: grep over smithay-upstream/src (no hits); scratchpad/repos/niri/src/protocols/output_management.rs:29,81,541; cosmic-comp/src/wayland/protocols/output_configuration/; pinnacle/src/protocol/output_management.rs (as of 2026-09-25)
- wlr-output-management v4 adds adaptive_sync (VRR) state on heads and a set_adaptive_sync request.  
  根拠: ~/.cargo/registry/src/*/wayland-protocols-wlr-0.3.12/wlr-protocols/unstable/wlr-output-management-unstable-v1.xml:42,354-365,603 (as of crate 0.3.12)
- cosmic-comp supports output mirroring through its own cosmic output-management extension (the wlr protocol has no mirroring concept).  
  根拠: scratchpad/repos/cosmic-comp/src/wayland/protocols/output_configuration/mod.rs:103-144,440-466; handlers/wlr.rs:233-246 (as of 2026-09-25)
- Smithay provides DRM atomic TEST_ONLY commits (DrmSurface::test_state), reads and writes the VRR_ENABLED CRTC property, and ships smithay-drm-extras (DrmScanner for connector hotplug, display_info via libdisplay-info).  
  根拠: scratchpad/repos/smithay-upstream/src/backend/drm/surface/mod.rs:375; src/backend/drm/surface/atomic.rs:123-135,371,667; smithay-drm-extras/src/drm_scanner.rs, display_info.rs:21 (as of 2026-09-25)
- ext-image-copy-capture gives the capture buffer size in buffer pixels. Sizes can be re-sent at any time, and a mismatched buffer fails with failure_reason buffer_constraints.  
  根拠: scratchpad/repos/wayland-protocols/staging/ext-image-copy-capture/ext-image-copy-capture-v1.xml:88-118,349-354 (as of 2026-09-09)
- niri's window screencast renders at the scale of the window's output and uses to_physical_precise_up for the buffer size.  
  根拠: scratchpad/repos/niri/src/screencasting/mod.rs:189-193,632-698 (as of 2026-09-25)
- Smithay's wp_cursor_shape_manager_v1 global is version 2.  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/cursor_shape.rs:152 (as of 2026-09-25)
- niri uses proptest with proptest-derive Arbitrary operation sequences for layout fuzzing, and calls verify_invariants after operations.  
  根拠: scratchpad/repos/niri/Cargo.toml:122-123; src/layout/tests.rs:9-60,287-350; src/layout/mod.rs:2420 (as of 2026-09-25)

## Smithay status

### Provided

- Generic geometry Point/Size/Rectangle<N, Kind> with Logical/Physical/Buffer markers, Scale<f64>, Transform, and precise conversions (to_physical_precise_round/up/down, to_i32_round, and so on)
- output::Output + wl_output v4 + zxdg_output_v1 (name/description), output::Scale {Integer, Fractional, Custom}
- wp_fractional_scale_v1 (FractionalScaleManagerState, with_fractional_scale/set_preferred_scale)
- wp_viewporter (surface_view src/dst handled in RendererSurfaceState)
- wl_compositor v6 preferred_buffer_scale/transform via send_surface_state()
- Surface enter/leave via desktop::space::output_update, primary scanout output tracking with a pluggable compare closure
- Edge-rounded element geometry (round(loc+size)-round(loc)) in WaylandSurfaceRenderElement
- wp_cursor_shape_v1 v2 (CursorImageStatus::Named, rendered by the compositor)
- Per-client client_scale, applied to wl_output/xdg-output/X11Wm/relative pointer/gestures (KWin-style Xwayland scaling)
- X11Wm with xwayland_shell_v1, set_xsettings, set_cursor; XWayland process spawning
- DRM: atomic TEST_ONLY, VRR_ENABLED property, DrmScanner hotplug, libdisplay-info EDID in smithay-drm-extras
- ext-image-capture-source / ext-image-copy-capture modules

### Missing / partial

- wlr-output-management-unstable-v1 (and wlr-output-power-management): not in Smithay, must be implemented in the compositor (reference: niri/src/protocols/output_management.rs)
- No mirroring abstraction
- desktop::Space is i32-logical and not suited to a floating WM with f64 animated positions and per-output pixel snapping
- No policy for which scale a window spanning outputs should get (only the primary-scanout helper, whose default favours refresh rate)
- xx-fractional-scale-v2 (experimental) not implemented; the Client coordinate space is pub(crate)
- wp_color_management_v1 (output image description) not implemented (overlaps with the HDR topic)
- Renderer is GLES-only upstream. The Vulkan renderer (other topic) must match GLES semantics for fractional src rects (f64 Buffer coordinates), linear filtering, and integer physical dst rects
- Named-cursor loading is left to the compositor (no fractional-size xcursor helper)

### Likely patches needed

- None strictly required for this area; policy lives in kokeWM
- Optional: make the Client coordinate space and the related to_client* conversions public, if kokeWM wants to prototype xx-fractional-scale-v2 outside the fork
- Optional: add xx-fractional-scale-v2 server support in the fork (upstreamable) once toolkits adopt it
- Optional: expose a hook in output_update to take f64 overlap rectangles (avoids double rounding for f64-positioned windows); workaround is rounding outward before calling

## Prior art

### niri
- Approach: Layout in f64 logical space; every position and size is rounded to the output's physical grid (round_logical_in_physical, max1 variants for borders and gaps); post-rounding against f64 drift; verify_invariants asserts the rounding; scales snapped to n/120; Mutter-derived auto-scale guess; integer logical output positions with non-overlap checks; cursor gets the max overlapping scale; xwayland-satellite spawned on demand; wlr-output-management v4 mapped onto its config types.
- Lessons: The best reference for rounding discipline and property testing. Its one-output-per-workspace model avoids the spanning-window scale question, which kokeWM (floating) must solve. Its output-management 'test' does not really test against KMS.

### cosmic-comp
- Approach: Hybrid tiling/floating; Global/Local marker types on Smithay geometry; preferred fractional scale = scale of the surface's primary scanout output (Smithay compare + disabled-head check), clamped to >= 1 for Chromium; Xwayland descaling modes (Disabled / Enabled = max integer scale / Fractional = max or designated primary output) using client_scale + XSETTINGS; own output-configuration protocol extension for mirroring.
- Lessons: Shows how to add custom coordinate markers without forking Smithay, and a production example of X11Wm+client_scale. The primary-scanout compare prefers refresh rate, so a scale-specific policy is still needed.

### Jay
- Approach: Own (non-Smithay) compositor: Scale(u32) in 1/120 units with integer round-half-away arithmetic, a refcounted set of scales in use (Scales/ScaleIndex) for per-scale caches, and an Xwayland 'DOWNSCALED' mode with a global wire scale = max ceil(scale).
- Lessons: An exact scale type removes float ambiguity, and matches the wire format and the spec's rounding. The 'scales in use' registry is a good pattern for bounded per-scale caches (cursor textures, decoration atlases, blur buffers), which matters for GPU memory hygiene.

### Wayfire (0.11, and user's daily driver)
- Approach: 0.11 moved to floating-point geometry for fractional scaling; force_xwayland_scaling builds a separate X11 output layout at physical resolution and scales each X window by its output's scale.
- Lessons: Per-output X scaling is possible without Xwayland changes, at the cost of a second coordinate layout that X clients see. Windows moving between outputs change X-side size, and spanning windows are ambiguous. Good optional mode later; not a first milestone.

### KWin 6.3+
- Approach: Snaps everything to the pixel grid (Vlad Zahorodnii / Xaver Hugl overhaul); Xwayland 'apply scaling themselves' with a single global scale + Xft.dpi; drives xx-fractional-scale-v2 upstream.
- Lessons: Confirms pixel-grid snapping as the industry answer to blur and gaps. xx-fractional-scale-v2 is the future fix for integer-logical rounding loss, so kokeWM's surface model should not assume client sizes are integer logical forever.

### Mutter
- Approach: Only offers fractional scales that give integer logical monitor sizes; xwayland-native-scaling experimental feature (X protocol space = stage * ceil(max scale)).
- Lessons: Constraining auto-picked scales to integer logical sizes removes a whole class of output-seam and pointer-edge bugs; allow arbitrary n/120 only by explicit user choice, with a warning.

### Hyprland
- Approach: xwayland force_zero_scaling: X apps unscaled (1:1 physical), the user sets GDK_SCALE and similar.
- Lessons: Simple, crisp, but manual and global. Equivalent to client_scale=output scale without setting DPI. Worth offering as a config variant of the X11Wm path.

### xwayland-satellite
- Approach: External X11 WM that presents X windows as xdg_toplevels; uses wp_fractional_scale + viewporter; XSETTINGS manager; picks the smallest monitor DPI in mixed setups.
- Lessons: Zero X11 code in the compositor and crash isolation, which fits the user's 'it just needs to work'. It has known blur edge cases at 1.25, so keep an abstraction so it can be replaced by an in-process X11Wm later.

### kanshi / wdisplays / way-displays
- Approach: Clients of wlr-output-management that apply profiles or GUI edits.
- Lessons: Implementing wlr-output-management v4 correctly (serials, test vs apply, adaptive_sync) makes these tools work and removes the need for a built-in display settings GUI early on.

## Options

### Coordinates A (recommended): Smithay generic geometry + own markers + exact Scale120 (effort S, risk low)
Reuse smithay::utils::{Point,Size,Rectangle} with kokeWM markers: Global (compositor layout space, logical f64), OutputLocal, plus Smithay's Logical (surface-local, client-facing) and Physical (output framebuffer pixels). Scale is a Scale120(NonZeroU32) newtype. Global-to-Physical conversion only goes through an OutputFrame value (origin, mode, scale, transform) with one snapping and edge-rounding policy.

Pros:
- No conversion friction at the Smithay render/protocol boundary
- The type system prevents mixing layout-global and output-local maths
- Exact n/120 arithmetic matches the wire format and the spec's rounding
- Pure crate, easy to proptest

Cons:
- Smithay's Kind is only a phantom marker; custom conversions need extension traits (cosmic-style)
- Two scale types coexist (Scale120 internally, Scale<f64>/output::Scale at the Smithay boundary)

### Coordinates B: fully own geometry crate (Jay-style) (effort M, risk medium)
Own Rect/Point types and an integer scale; convert to Smithay types only at the edges.

Pros:
- Full control, no dependency on Smithay's API churn
- Can be integer-first everywhere

Cons:
- Constant conversions at every Smithay call
- Duplicates well-tested Smithay code
- More surface for bugs

### Coordinates C: Smithay Logical i32 + desktop::Space (anvil-style) (effort S, risk high)
Use Space for window and output placement.

Pros:
- Least code at the start

Cons:
- i32 logical positions cannot express physical-pixel-exact placement or smooth animation
- Wiggle and animations need f64 anyway
- The spanning-window scale policy is not addressable
- Hard to test

### Spanning-window scale policy 1 (recommended): largest-visible-area output with hysteresis (effort S, risk low)
Preferred fractional and integer scale = scale of the output holding the largest share of the window's visible area. Switch only if the new output's share exceeds the current one by a factor (e.g. >= 1.5x), or the current share drops below a minimum. Frame-callback/VRR pacing output is tracked separately (highest refresh among visible outputs, or the primary).

Pros:
- Matches user intuition (the window is 'on' the output where most of it is)
- No oscillation while dragging
- Memory proportional to the actual target

Cons:
- The part on the other output is resampled (slightly blurry or aliased) while spanning
- Needs a custom compare instead of Smithay's default

### Spanning-window scale policy 2: max scale of all overlapped outputs (effort S, risk medium)
Always ask for the highest scale among the outputs the window touches (niri does this for cursors).

Pros:
- Crisp everywhere (downsampling looks better than upsampling)

Cons:
- Up to 2-3x buffer memory/bandwidth for windows barely touching a HiDPI output
- The logical size may not map 1:1 on either output
- Frequent scale flips at edges without hysteresis

### Xwayland X1 (recommended for M1): xwayland-satellite, spawned on demand (effort S, risk low)
The compositor owns the X11 sockets (niri pattern) and spawns satellite on first connect. X windows are ordinary xdg_toplevels, so all scaling logic stays in the Wayland path.

Pros:
- No X11Wm code in the core
- Crash isolation
- Uses fractional-scale + viewporter, which we implement anyway
- Fits the 'blur tolerated' decision

Cons:
- One global X DPI (smallest monitor's), so small text on HiDPI outputs
- Known blur edge cases at 1.25 (issue #479)
- Less control over X-specific WM semantics

### Xwayland X2 (upgrade path): in-process Smithay X11Wm + client_scale + XSETTINGS (KWin/cosmic 'descale') (effort M, risk medium)
Set the Xwayland client's client_scale to the max (or a chosen primary) output scale, push Xft/DPI, Gdk/WindowScalingFactor, Gdk/UnscaledDPI and cursor size through set_xsettings, and reconfigure X geometries on change. Optionally offer a Hyprland-style 'zero scaling' variant.

Pros:
- Crisp X apps on the highest-scale output
- Proven in cosmic-comp and pinnacle
- Full control of X11 window management

Cons:
- Still a single global X scale
- Apps ignoring Xft.dpi look tiny
- More core code (X11Wm event handling, stacking)
- An X11 bug can take the compositor down unless isolated

### Xwayland X3 (later/optional): Wayfire-style per-output X layout (effort L, risk high)
Expose a separate physical-pixel output layout to Xwayland via xdg-output and scale each X window by its output's scale.

Pros:
- Per-output crisp X apps

Cons:
- Second coordinate system
- Spanning or moving windows resize on the X side
- Edge cases in DnD, popups and override-redirect

### Output management OM1 (recommended): config-file profiles as truth + wlr-output-management v4 adapter + real TEST_ONLY (effort M, risk low)
An OutputManager module owns the desired configuration (profiles keyed by EDID identity). The wlr-output-management adapter translates requests into OutputManager operations. test() runs a DRM atomic TEST_ONLY commit through a DisplayBackend trait. Mirroring and HDR/image description come later through our own IPC.

Pros:
- kanshi, wdisplays and way-displays work
- A single place for policy
- Testable with a fake backend
- Honest test semantics

Cons:
- We have to write about 900 lines of protocol code
- Conflicts if the user runs kanshi plus built-in profiles (make built-in profiles optional)

## Protocols and interfaces

- P0 wl_output v4: Smithay provided (output::Output)
- P0 zxdg_output_manager_v1 v3 (xdg-output): Smithay provided; needed by Xwayland and portals; honours client_scale
- P0 wp_fractional_scale_manager_v1 v1: Smithay provided (FractionalScaleManagerState)
- P0 wp_viewporter v1: Smithay provided (needed by fractional-scale clients and xwayland-satellite)
- P0 wl_compositor/wl_surface v6 preferred_buffer_scale + preferred_buffer_transform: Smithay provided (send_surface_state)
- P0 wl_surface enter/leave correctness: Smithay helper output_update (i32 logical overlap)
- P0 wp_cursor_shape_manager_v1 v2: Smithay provided; compositor renders named cursors
- P0 KMS: udev connector hotplug (smithay-drm-extras DrmScanner), atomic modeset + TEST_ONLY (Smithay DrmSurface::test_state), EDID/libdisplay-info (smithay-drm-extras display_info), VRR_ENABLED / vrr_capable: Smithay provided at DRM level
- P0 ext-image-capture-source-v1 + ext-image-copy-capture-v1 (scale-aware buffer_size): Smithay provided modules (capture topic)
- P1 zwlr_output_manager_v1 v4 (wlr-output-management incl. adaptive_sync): NOT in Smithay; implement in kokeWM (reference niri/src/protocols/output_management.rs)
- P1 zwlr_output_power_manager_v1 (DPMS for tools like swayidle): NOT in Smithay; cosmic/pinnacle have implementations
- P1 xwayland_shell_v1 + X11Wm + XSETTINGS: Smithay provided (only if in-process Xwayland is chosen; satellite needs none of these)
- P1 wp_color_management_v1 output image description (HDR, per-output): NOT in Smithay (HDR topic)
- P2 xx_fractional_scale_manager_v2 (experimental, pixel-precise coordinates): NOT in Smithay
- P2 mirroring: no standard protocol; own IPC/config (cosmic uses a private extension)
- P2 mutter_x11_interop (portal parent windows for X11 apps): not in Smithay; niri implements it

## Design sketch

Workspace crates/modules (dependencies point downward only):

kokewm-geom (lib, pure, no I/O; thiserror)
  pub struct Global;        // compositor layout space, logical px (f64 for windows, i32 for outputs)
  pub struct OutputLocal;   // logical px relative to one output's origin
  // re-used: smithay::utils::{Logical /*surface-local, client-facing*/, Physical /*output fb px*/, Buffer}
  #[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
  pub struct Scale120(NonZeroU32);
  impl Scale120 {
      pub fn from_wire(n: u32) -> Result<Self, ScaleError>;
      pub fn nearest(f: f64) -> Result<Self, ScaleError>;      // clamps and validates
      pub fn to_wire(self) -> u32; pub fn as_f64(self) -> f64; pub fn ceil_int(self) -> i32;
      pub fn logical_len_to_px(self, v: i32) -> i32;           // round half away from zero, integer maths (spec)
  }
  pub struct OutputFrame { origin: Point<i32, Global>, mode: Size<i32, Physical>, scale: Scale120, transform: Transform }
  impl OutputFrame {
      pub fn logical_rect(&self) -> Rectangle<f64, Global>;
      pub fn snap(&self, p: Point<f64, Global>) -> Point<f64, Global>;               // onto this output's pixel grid
      pub fn rect_to_physical(&self, r: Rectangle<f64, Global>) -> Rectangle<i32, Physical>; // edge rounding
      pub fn point_to_global(&self, p: Point<f64, Physical>) -> Point<f64, Global>;
  }
  pub fn supported_auto_scales(mode: Size<i32, Physical>) -> impl Iterator<Item = Scale120>; // integer logical size rule
  pub fn guess_scale(size_mm, mode) -> Scale120;                                             // Mutter/niri heuristic
  pub fn auto_place(outputs: &[PlacementInput]) -> Vec<Point<i32, Global>>;                  // non-overlapping, edge-adjacent
  pub fn clamp_to_union(outputs: &[OutputFrame], p: Point<f64, Global>) -> Point<f64, Global>;
  pub struct ScaleSelector { switch_ratio: f64, min_share: f64 }
  impl ScaleSelector { pub fn choose(&self, current: Option<OutputId>, overlaps: &[(OutputId, f64 /*visible area*/)]) -> Option<OutputId>; }

kokewm-outputs (lib; depends on kokewm-geom; defines traits, no Smithay types in its public API)
  pub trait DisplayBackend { fn connectors(&self) -> Vec<ConnectorInfo>; fn test(&mut self, cfg: &OutputsConfig) -> Result<(), BackendError>; fn apply(&mut self, cfg: &OutputsConfig) -> Result<(), BackendError>; }
  pub struct OutputManager { profiles: ProfileStore, current: OutputsConfig, layout: Vec<(OutputId, OutputFrame)> }
  impl OutputManager {
      pub fn on_hotplug(&mut self, b: &mut dyn DisplayBackend) -> Result<LayoutChange, OutputError>;   // debounced upstream
      pub fn request(&mut self, b: &mut dyn DisplayBackend, cfg: OutputsConfig, mode: ApplyMode /*Test|Apply*/) -> Result<LayoutChange, OutputError>;
      pub fn layout(&self) -> &[(OutputId, OutputFrame)];
  }
  // OutputId = stable identity (EDID make/model/serial, fallback connector name)

app layer (kokewm binary; anyhow allowed; Smithay wiring)
  backend::drm      impl DisplayBackend via Smithay DrmSurface (atomic TEST_ONLY / commit, VRR_ENABLED), DrmScanner hotplug -> debounce -> OutputManager::on_hotplug
  protocols::wlr_output_management  (v4) -> OutputManager::request; listens to LayoutChange to send head/mode/done
  wm::floating      windows: Point<f64, Global> + size (logical i32 from configure); uses ScaleSelector per window after each layout/move
  wm::scale_sync    for each surface tree: send_surface_state(ceil) + set_preferred_scale(n/120), cursor/DnD = max overlap; popups inherit root
  render::scene     per output: Global scene -> OutputFrame::snap / rect_to_physical -> Smithay RenderElements (i32 Physical) -> Vulkan renderer
  render::effects   blur/wiggle/decor in logical units; per-(window, scale) buffer pool with explicit release on LayoutChange
  cursor            named cursor cache keyed by (shape, px_size) for scales in use; per-output hotspot
  xwayland::bridge  trait XwaylandBridge { fn start(&mut self) -> Result<..>; fn on_scales_changed(&mut self, scales: &[Scale120]); }
                    impls: SatelliteBridge (M1), X11WmBridge (client_scale + XSETTINGS, later)
  capture           window capture scale = window's selected scale (optionally pinned for the session); re-send constraints on real size change

Data flow on hotplug: udev -> DrmScanner -> debounce -> OutputManager (profile match -> backend.test -> backend.apply -> auto_place) -> LayoutChange -> {Smithay Output::change_current_state (wl_output/xdg-output), wlr-output-management notify, WM re-home windows, ScaleSelector re-evaluate -> scale_sync, cursor cache prune, effect-pool release, capture constraint updates, XwaylandBridge::on_scales_changed}.
Data flow per frame per output: Global scene (f64) -> snap per OutputFrame -> Physical i32 elements -> damage -> Vulkan submit -> frame callbacks to surfaces whose pacing output == this output.

## Pitfalls

- round(x*s)+round(w*s) != round((x+w)*s). Convert rectangles by rounding edges, but snap the window origin to the pixel grid first, so the client's round-half-away buffer size lands 1:1. Otherwise a 1px resample makes the window blurry (a likely cause of 'blurry at some sizes' reports).
- Snap in output-local physical space, (p - output.origin) * scale, not in global space. Output origins are integer logical, but origin*scale may not be an integer pixel.
- f64 accumulation: sums of pre-rounded values drift (niri saw y=0.0000000000002 and pointer hits missed at the monitor edge). Post-round the results, and compare with epsilon in invariants.
- Scales not exactly representable in n/120 (e.g. 1.33) cause mismatches between the value the compositor uses and the one clients receive. Store Scale120, never f64.
- Non-integer logical output sizes (e.g. 2560px at 1.5 = 1706.67) produce seams or overlaps between outputs and pointer dead zones. Prefer scales that give integer logical sizes when auto-selecting, and define clamping and edge-crossing explicitly.
- Smithay's default primary-scanout compare prefers higher refresh. Using it for scale choice makes a window on a 60Hz 4K monitor take the 144Hz 1080p output's scale as soon as it touches it.
- Scale flip-flop while dragging across outputs. Every flip makes the client re-render at a new size. Use hysteresis, and do not re-send while an interactive move is in progress (apply on drop or after a debounce).
- Fractional scales below 1.0 break Chromium (cosmic clamps to 1.0).
- Integer-only clients get ceil(scale) (2 for 1.25), which roughly doubles buffer memory. That is acceptable, but account for it in GPU memory budgets.
- Subsurface position and size rounding is undefined by fractional-scale-v1, so seams between CSD subsurfaces are possible. Edge rounding in Smithay mitigates this; do not replace it with size rounding in the Vulkan path.
- Transforms: logical size swaps for 90/270 degrees; xdg-output logical_size must be the transformed size (Smithay does this). Keep transform inside OutputFrame so no caller forgets it.
- Cursor: xcursor themes have discrete sizes, the hotspot differs per output, and a cursor straddling two outputs is drawn twice at different scales. Per-scale caches must be pruned when scales disappear, or they leak.
- Effects across output seams: blur kernels in physical pixels differ per output, so compute radii in logical units. Per-(window, output) offscreen buffers multiply GPU memory; tie their lifetime to LayoutChange and animation end (the Wayfire blur pooling lesson).
- Window capture: if the capture follows the window's scale, moving it across outputs changes buffer_size and forces PipeWire renegotiation (frame drops). Pinning the capture scale per session avoids this.
- Xwayland: all rootless X clients share one scale. XSETTINGS/Xft.dpi is honoured only by some toolkits (GTK/Qt yes, Wine/Java/Electron-X11 variable). Changing client_scale at runtime requires reconfiguring every X window (cosmic backs up geometries).
- xwayland-satellite in mixed-DPI setups uses the smallest monitor's DPI, so X apps are small on HiDPI outputs. Set expectations with the user.
- Hotplug on DG2 with DP MST or docks can flap or re-enumerate connector names. Key profiles on EDID identity with a connector fallback, and debounce events.
- wlr-output-management: honour serials (reject stale configurations), send done atomically after all head updates, and make test() a real TEST_ONLY (niri FIXME). Mode lists can be large; send preferred and current first.
- Output removal: windows fully on the removed output must be re-homed. Remember their per-output relative position, so they return when the monitor comes back.
- VRR and multiple outputs: frame callbacks should follow a single pacing output per surface, or a window spanning a VRR and a fixed-rate output gets double-paced. This is a separate policy from scale selection.

## Test strategy

Layer 1, pure proptest in kokewm-geom (fast, run on every change):
- Exactness: for all n in 30..=480 and all v in -16384..=16384, logical_len_to_px(v) equals the spec rule round_half_away(v*n/120), computed with i64 rationals. This test is exhaustive, not sampled.
- Scale representability: Scale120::nearest(x).to_wire() round-trips; nearest() is idempotent.
- Snap idempotence: frame.snap(frame.snap(p)) == frame.snap(p); snapped points map to integer physical coordinates within 1e-9.
- Edge-rounding tiling: for arbitrary scales and arbitrary logical rectangles that share an edge (A.right == B.left), rect_to_physical(A).right == rect_to_physical(B).left, so there is never a gap or overlap. A partition of a rectangle into N parts maps to a partition in physical space.
- 1:1 buffer mapping: for a window whose origin is snapped and whose logical size is w, the physical dst width equals logical_len_to_px(w) exactly (no resampling).
- Round-trip bounds: |point_to_global(to_physical(p)) - p| <= 0.5/scale.
- Output placement: auto_place yields pairwise non-overlapping rectangles, every output is edge-adjacent to at least one other (connected union), and the result is deterministic under input permutation (sorted identity).
- Pointer: clamp_to_union(p) always lies inside some output rectangle; moving along a shared edge crosses without getting stuck.
- ScaleSelector: no oscillation. Moving the window by +d then -d returns the original choice, and for any sequence of epsilon moves around the 50% point the number of switches is at most 1.
- Damage: physical damage for a logical damage rect always covers the rounded element rect (never smaller).
Use proptest-derive Arbitrary operation sequences (add/remove output, change scale or transform, move/resize window) with verify_invariants() after each step, niri-style.
Layer 2, snapshot tests (insta): guess_scale on the Mutter/niri device table; supported_auto_scales for common modes (1080p, 1440p, 4K, 2560x1600); wlr-output-management event sequences.
Layer 3, policy and unit tests with fakes: OutputManager against a FakeDisplayBackend (test failures, apply failures, rollback, hotplug debounce, profile matching by EDID, window re-homing on removal and restore on return).
Layer 4, headless integration: an in-process Smithay server plus wayland-client test clients (niri src/tests fixture pattern). Assert that preferred_scale and preferred_buffer_scale are sent on map and on cross-output moves (with hysteresis), enter/leave correctness, xdg-output logical sizes, and wlr-output-management flows used by kanshi (apply, test, serial rejection).
Layer 5, render golden tests with the Vulkan renderer offscreen (lavapipe in CI for determinism, A770 locally): two adjacent solid-colour windows plus a server-side border at scales 1.25/1.5/1.75/2.0 and transforms 0/90. Assert no background-colour pixel between them and that a client buffer is sampled 1:1 (checkerboard buffer renders without interpolated colours).
Layer 6, manual matrix on the user's hardware: A770 with one HiDPI plus one 1x monitor, drag GTK4/Qt6/Chromium/Firefox/xwayland-satellite apps across, hotplug a DP monitor 20 times, and track GPU memory (intel_gpu_top / DRM fdinfo) before and after to confirm the per-scale caches and pools are freed.

## Open questions for user

- What is your concrete monitor setup (resolution, size, desired scale, rotation, refresh/VRR for each monitor)? This decides whether fractional logical sizes (e.g. 2560px at 1.5) must be supported from day one.
- For a window that spans two monitors, do you prefer 'crisp on the monitor holding most of it' (recommended: less memory, a brief rescale when crossing) or 'always crisp on the highest-DPI monitor' (more GPU memory)?
- Which X11 apps must work well (Steam, Wine/Proton games, JetBrains/Java, Electron-X11, old GTK2)? This decides whether xwayland-satellite's single-DPI behaviour is enough or the X11Wm+client_scale path is needed early.
- Do you want to keep using kanshi/wdisplays for monitor profiles, or should kokeWM have built-in EDID-keyed profiles (or both, with built-in profiles disableable)?
- Do you need output mirroring (e.g. projector or presentation) in the first milestones?
- Should scales below 1.0 be allowed (they break Chromium), and should scales be limited to 'clean' values (1/4 or 1/8 steps with integer logical size), or may any n/120 value be used?
- Should window positions be remembered per monitor configuration (e.g. laptop docked vs undocked) and restored when a monitor returns?
- For window capture, is a fixed capture resolution per session acceptable (stable stream, no renegotiation), even if the window moves to a monitor with a different scale?
