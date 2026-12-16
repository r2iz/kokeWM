# Screen capture without dropped frames, per-window capture, and a proper xdg-desktop-portal setup for kokeWM (Smithay, Vulkan-only, Intel Arc), as of 2026-09

確信度: **medium**

## Executive summary

Recommendation: put the capture engine inside the compositor. It should be a push-model PipeWire producer, as in niri, jay and mutter. Do not build it around a portal that pulls frames over ext-image-copy-capture (xdg-desktop-portal-wlr, xdg-desktop-portal-cosmic). Only the compositor knows the scene, damage, presentation times and GPU fences. Cutting out the extra IPC hop and the portal's own pacing logic removes most sources of dropped frames.

Smithay master already implements ext-image-capture-source-v1 (output and foreign-toplevel sources) and ext-image-copy-capture-v1 (including cursor sessions, damage and a client filter). The crates.io 0.7.0 release does not have these modules, so kokeWM must track git master or its fork. wlr-screencopy, hyprland-toplevel-export, PipeWire and the D-Bus side are not in Smithay.

Dropped frames in today's compositors have clear causes, each with a local code reference below:
- blocking GPU waits and CPU readback on the main thread (cosmic-comp shm path, wlroots copy_shm)
- capture that only happens when the output repaints (niri FIXME)
- frame-cadence bugs (niri PR 4623, merged 2026-09-21: 45 to 60 fps; KWin bug 525619 with commit-timing)
- per-frame mmap churn (niri PR 4588)
- pull-model portal pacing (xdg-desktop-portal-wlr 0.8.3 warned it "will sometimes stall")
- apps that ignore the first frame, such as Zoom (niri issue 4587, 2026-09-14)

The fixes:
- dmabuf zero-copy with correct DONT_FIXATE modifier negotiation
- a small, bounded, RAII buffer pool for each stream
- fence waits through a sync_file registered in calloop, never a blocking wait
- a scheduler for each capture source, driven by damage and deadlines instead of output repaint
- keep-alive frames when nothing changes
- cursor sent as metadata
- optionally, explicit sync via SPA_META_SyncTimeline

With a Vulkan renderer on Intel there is one extra requirement: attach the render-complete sync_file to exported dmabufs with DMA_BUF_IOCTL_IMPORT_SYNC_FILE, or queue buffers only after the fence signals. Jay does this.

For the portal, go in stages. First, reuse xdg-desktop-portal-gnome by implementing the private org.gnome.Mutter.ScreenCast, org.gnome.Shell.Introspect, Mutter.DisplayConfig, Mutter.ServiceChannel and org.gnome.Shell.Screenshot APIs, as niri does (about 1k lines of Rust in niri). This gives monitor and window casting with a working picker quickly. Later, add a thin own backend (xdg-desktop-portal-kokewm) for the things xdg-desktop-portal-gnome cannot do without mutter or gnome-shell: RemoteDesktop over libei, GlobalShortcuts, InputCapture, Settings and a picker drawn by the compositor. Route each interface through kokewm-portals.conf; FileChooser goes to gtk.

HDR capture is not solved anywhere in the ecosystem yet. Portals negotiate 8-bit formats with unset colorimetry. So always render the capture as its own pass into SDR sRGB (tone-mapped), separate from the output's HDR pipeline, and treat 10-bit or PQ capture as a later option.

## Recommendation

Choose option (e) and build it in this order.

M1 (with the first Vulkan renderer): capture is just another render target.
- Implement Smithay's Fence for the Vulkan renderer: timeline semaphore or VkFence exported as SYNC_FD.
- After every submit that writes an exported dmabuf, attach the fence with DMA_BUF_IOCTL_IMPORT_SYNC_FILE.
- Write a pure-logic CaptureScheduler with fake-clock tests.

M2: Wayland capture.
- ext-image-capture-source for output and toplevel, ext-image-copy-capture with cursor sessions, all through Smithay.
- Only unsandboxed clients see these globals (security_context filter).
- dmabuf path: re-render the source into the client buffer, then send ready from a calloop fd source when the fence signals.
- shm path: GPU copy into a staging buffer, then memcpy on a worker thread. Never block the main thread.
- Verify with grim -T and wl-screenrec.

M3: PipeWire producer in the compositor.
- Run the PipeWire loop as a calloop fd source (niri pattern). Use DRIVER|ALLOC_BUFFERS.
- Modifier negotiation per the PipeWire spec. Test-allocate with the Vulkan modifier list for DG2, and keep an explicit shm (MemFd) fallback for old consumers.
- 3–4 buffers per stream by default (not 8), held in an RAII pool dropped on renegotiation or stop.
- Buffers go to PipeWire in order, only after their fence signals.
- SPA_META_Header sequence numbers, VideoDamage, Cursor metadata (cursor mode Metadata) and VideoTransform.
- Scheduling:
  - driven by damage for each source, not by output repaint;
  - rate cap by deadline with carry-over (the niri PR 4623 logic);
  - keep-alive re-queue of the last frame about every 500 ms when idle (Zoom);
  - debounced renegotiation during interactive window resizes.
- Window casts render at the window's preferred fractional scale, independent of whether the window is visible. HDR outputs are tone-mapped to SDR sRGB in the capture pass.

M4: portal front-end, stage 1.
- Mutter-compat zbus services (ScreenCast v4 with RecordMonitor/RecordWindow, Introspect.GetWindows plus WindowsChanged, DisplayConfig, ServiceChannel, Shell.Screenshot) and freedesktop.ScreenSaver for Inhibit.
- Ship kokewm-portals.conf:
  - default=gtk
  - ScreenCast=gnome, Screenshot=gnome
  - FileChooser=gtk
  - Access=gtk, Notification=gtk
  - Secret=gnome-keyring or oo7
- Set XDG_CURRENT_DESKTOP=kokeWM and import the environment into systemd --user and D-Bus activation before any portal starts.
- Test OBS, Chromium and Firefox WebRTC, Discord, Zoom (XDG_CURRENT_DESKTOP=GNOME for Zoom only) and Steam -pipewire.

M5: xdg-desktop-portal-kokewm, stage 2.
- GlobalShortcuts, backed by the compositor's key-binding engine.
- RemoteDesktop and InputCapture over EIS (Smithay libei backend); ScreenCast inside a RemoteDesktop session.
- Settings: color-scheme, accent-color, reduced-motion from kokeWM config.
- Finally ScreenCast and Screenshot with a picker drawn by the compositor, then flip routing and put the Mutter-compat layer behind a Cargo feature.

M6: optional extras.
- SPA_META_SyncTimeline explicit sync, only if a consumer needs it; Intel implicit sync works once the IMPORT_SYNC_FILE step is done.
- wlr-screencopy compatibility for wf-recorder and old tools.
- 10-bit or PQ capture with PipeWire colorimetry once consumers exist.

## Verified facts

- Smithay master (2026-09-25) implements ext-image-copy-capture-v1 with Session/CursorSession RAII (drop sends stopped), BufferConstraints {size, shm formats, dma: {node, formats+modifiers}}, Frame::success(transform, damage, presentation_time), and a frame() handler callback  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/image_copy_capture/mod.rs:1-81,127-145,711-742,772-850 (as of 2026-09-25)
- Smithay master implements ext-image-capture-source-v1 with OutputCaptureSourceHandler and ToplevelCaptureSourceHandler (toplevel_source_created receives a ForeignToplevelHandle), plus new_with_filter for globals  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/image_capture_source/mod.rs:360-413,494-551 (as of 2026-09-25)
- The image-copy-capture modules were added to Smithay in January 2026 and are NOT in the crates.io smithay-0.7.0 release (present in ~/git/smithay of 2026-05-22)  
  根拠: git log in smithay-upstream: 1602f961 2026-01-10 'feat(wayland): implement ext-image-copy-capture-v1'; ls ~/.cargo/registry/src/*/smithay-0.7.0/src/wayland has no image_* dirs (as of 2026-09-28)
- Smithay has no wlr-screencopy or hyprland-toplevel-export implementation; niri carries its own 720-line wlr-screencopy implementation  
  根拠: grep -rli screencopy smithay-upstream/src only matches image_copy_capture/mod.rs; scratchpad/repos/niri/src/protocols/screencopy.rs (720 lines) (as of 2026-09-25)
- Smithay's SyncPoint wraps a Fence trait with is_signaled/wait/is_exportable/export(-> OwnedFd), so a custom Vulkan renderer can plug in by implementing Fence over an exportable VkFence/semaphore  
  根拠: scratchpad/repos/smithay-upstream/src/backend/renderer/sync/mod.rs:24-45
- Smithay has DRM syncobj timeline helpers (export_sync_file, import_sync_file, eventfd), usable to produce PipeWire SyncTimeline points  
  根拠: scratchpad/repos/smithay-upstream/src/wayland/drm_syncobj/sync_point.rs:86-244
- Smithay master ships a libei (reis 0.7) input backend, the building block for RemoteDesktop/InputCapture via EIS  
  根拠: scratchpad/repos/smithay-upstream/Cargo.toml:77; src/backend/libei/mod.rs
- ext-image-copy-capture-v1 is version 1, has no explicit-sync mechanism; 'ready' means the buffer is readable; the compositor may wait indefinitely for content change before copying (damage-driven allowed); client damage_buffer lets the compositor copy only accumulated damage  
  根拠: scratchpad/repos/wayland-protocols/staging/ext-image-copy-capture/ext-image-copy-capture-v1.xml:243-341 (as of 2026-09-09)
- wayland-protocols added experimental xx-hotkey-v1 (client-managed global hotkeys) on 2026-09-09  
  根拠: scratchpad/repos/wayland-protocols/experimental/xx-hotkey/xx-hotkey-v1.xml (commit 819004a) (as of 2026-09-09)
- niri renders PipeWire casts on the main thread when an output redraws (render_for_screen_cast, render_windows_for_screen_cast) and has a FIXME saying hidden windows are not properly redrawn for window casts  
  根拠: scratchpad/repos/niri/src/niri.rs:4851-4866 (as of 2026-09-25)
- niri integrates the PipeWire MainLoop into calloop (fd source), uses StreamFlags::DRIVER|ALLOC_BUFFERS, requests 2..16 buffers (default 8), and queues buffers to PipeWire only after the render SyncPoint's exported sync_fd becomes readable, preserving order  
  根拠: scratchpad/repos/niri/src/screencasting/pw_utils.rs:358-384,783-790,933,1136-1200
- niri implements the private GNOME APIs used by xdg-desktop-portal-gnome: org.gnome.Mutter.ScreenCast (version 4, RecordMonitor/RecordWindow, rejects remote-desktop sessions), org.gnome.Shell.Introspect.GetWindows, Mutter.DisplayConfig, Mutter.ServiceChannel, Shell.Screenshot, freedesktop.ScreenSaver; these run on zbus blocking connections and talk to the compositor through calloop channels  
  根拠: scratchpad/repos/niri/src/dbus/mod.rs:1-80; src/dbus/mutter_screen_cast.rs:106-143,237; src/dbus/gnome_shell_introspect.rs:36-56
- niri's portals.conf: default=gnome;gtk; Access and Notification go to gtk; Secret goes to oo7-portal or gnome-keyring. niri sets XDG_CURRENT_DESKTOP=niri and imports it into the systemd/D-Bus activation environment  
  根拠: scratchpad/repos/niri/resources/niri-portals.conf; src/main.rs:94,289
- xdg-desktop-portal-gnome exports the ScreenCast impl only when the D-Bus name org.gnome.Mutter.ScreenCast is present (g_bus_watch_name). Reported working with niri on xdg-desktop-portal-gnome 49  
  根拠: https://github.com/niri-wm/niri/discussions/3085
- xdg-desktop-portal-gnome has used Nautilus for FileChooser since 47; without Nautilus, route FileChooser to gtk  
  根拠: https://github.com/NixOS/nixpkgs/pull/360101 ; https://github.com/niri-wm/niri/issues/3765
- cosmic-comp's shm capture path blocks the main thread: renderer.wait(&sync) then copy_framebuffer + map_texture + memcpy, with a TODO 'Don't block in this function'; its dmabuf path waits asynchronously via a calloop Generic on the exported fence  
  根拠: scratchpad/repos/cosmic-comp/src/wayland/handlers/image_copy_capture/render.rs:86-117,160-185
- cosmic-comp answers toplevel captures right away (render_window_to_buffer). Output captures are tied to schedule_render. Toplevel capture sources are only offered to clients that are not sandboxed (new_with_filter)  
  根拠: scratchpad/repos/cosmic-comp/src/wayland/handlers/image_copy_capture/mod.rs:298-308; src/state.rs:690
- xdg-desktop-portal-cosmic is a separate process: it uses ext-image-copy-capture as a Wayland client, runs one PipeWire thread per stream, and implements Access, FileChooser, RemoteDesktop, Screenshot, Settings and ScreenCast  
  根拠: scratchpad/repos/xdg-desktop-portal-cosmic/src/screencast_thread.rs:146-180; data/cosmic.portal
- The wlroots 0.20-rc1 ext-image-copy-capture shm path reads back the whole texture every time (TODO: only copy damaged region). Its dmabuf path submits a render pass and sends ready immediately, relying on implicit sync  
  根拠: ~/git/wlroots/types/wlr_ext_image_copy_capture_v1.c:95-150
- jay's portal is a separate process that jay forks. It uses a private push-model jay_screencast protocol: the compositor announces a buffer pool, sends ready(idx) and missed_frame, and the client calls release_buffer(idx). Routing: ScreenCast and RemoteDesktop go to jay, default=gtk, FileChooser=gtk4, Inhibit=none  
  根拠: scratchpad/repos/jay/wire/jay_screencast.txt; etc/jay-portals.conf; etc/jay.portal; src/portal.rs:73-190
- jay's Vulkan renderer imports the render-complete sync_file into client and exported dmabufs with DMA_BUF_IOCTL_IMPORT_SYNC_FILE, so consumers that rely on implicit sync still see finished frames  
  根拠: scratchpad/repos/jay/src/gfx_apis/vulkan/renderer.rs:2012-2035; src/video/dmabuf.rs:142-150; /usr/include/linux/dma-buf.h:180-181
- PipeWire 1.6.8 (installed) defines SPA_META_SyncTimeline (acquire_point/release_point, SPA_META_FEATURE_SYNC_TIMELINE_RELEASE, UNSCHEDULED_RELEASE flag) and SPA_DATA_SyncObj; pipewire-rs/libspa 0.10 expose MetaSyncTimeline  
  根拠: /usr/include/spa-0.2/spa/buffer/meta.h:39,182-205; /usr/include/spa-0.2/spa/buffer/buffer.h:45; ~/.cargo/registry/src/*/libspa-0.10.0/src/buffer/meta.rs:476-505
- PipeWire DMA-BUF negotiation: the producer offers EnumFormat with modifiers (MANDATORY|DONT_FIXATE) plus a fallback without them, test-allocates on param_changed, then re-announces a single fixated modifier; DRM_FORMAT_MOD_INVALID means an implicit modifier  
  根拠: https://docs.pipewire.org/devel/page_dma_buf.html
- OBS added PipeWire explicit sync (SPA_META_SyncTimeline) in 31.1 (merged 2025-02-05) and falls back to implicit sync  
  根拠: https://github.com/obsproject/obs-studio/pull/11708
- niri merged ext-image-copy-capture for outputs and cursors on 2026-09-12 (window casting still goes through the Mutter D-Bus path)  
  根拠: https://github.com/niri-wm/niri/pull/4554 ; grep shows no ToplevelCaptureSource in niri/src (as of 2026-09-28)
- niri PR 4623 (merged 2026-09-21) fixed screencast cadence drift from about 45 to 60 fps by moving the deadline forward by the negotiated interval instead of re-anchoring it to late frames  
  根拠: https://github.com/niri-wm/niri/pull/4623 ; scratchpad/repos/niri/src/screencasting/pw_utils.rs:1024-1040
- niri PR 4588 (merged 2026-09-21): mapping the memfd once per buffer instead of once per frame made the shm screencast path about 50% faster  
  根拠: https://github.com/niri-wm/niri/pull/4588
- Zoom window sharing is blank on niri because the window stream reports a 1x1 size in Parameters and static windows produce only one frame, which Zoom discards. The proposed fix is a correct size plus a 500 ms keep-alive redraw  
  根拠: https://github.com/niri-wm/niri/issues/4587 (as of 2026-09-14)
- KWin 6.7.90 fixed-rate screencasts stutter after the commit-timing protocol landed (bug 525619, 2026-09-12)  
  根拠: http://www.mail-archive.com/kde-bugs-dist@kde.org/msg1209719.html
- xdg-desktop-portal-wlr: ext-image-copy-capture backend with window (toplevel) capture since 0.8.x, falls back to wlr-screencopy. The WINDOW source type is advertised only when the foreign-toplevel source manager is bound. Window resize can cause a protocol error that stops the cast. 0.8.3 release notes warn it 'will sometimes stall screen recording'  
  根拠: https://github.com/emersion/xdg-desktop-portal-wlr/releases ; https://deepwiki.com/emersion/xdg-desktop-portal-wlr/3.3-capture-backends
- xdg-desktop-portal-hyprland is a fork of xdg-desktop-portal-wlr. Window sharing depends on Hyprland-only hyprland-toplevel-export and a window list that Hyprland passes to its picker, so it is not usable for other compositors  
  根拠: https://wiki.hypr.land/Hypr-Ecosystem/xdg-desktop-portal-hyprland/
- grim 1.5.0 supports ext-image-copy-capture-v1 and toplevel capture (-T). wf-recorder has an open request for ext-image-copy-capture with no linked PR  
  根拠: https://www.mail-archive.com/ports@openbsd.org/msg133893.html ; https://github.com/ammen99/wf-recorder/issues/273
- portals.conf lookup lowercases each XDG_CURRENT_DESKTOP entry (DESKTOP-portals.conf, then portals.conf) and supports per-interface keys, 'none' and '*'  
  根拠: https://flatpak.github.io/xdg-desktop-portal/docs/portals.conf.html
- xdg-desktop-portal 1.21 (2026-01-21) adds a reduced-motion setting to Settings and ConfigureShortcuts to GlobalShortcuts  
  根拠: https://www.phoronix.com/news/XDG-Desktop-Portal-1.21
- Zoom only enables its portal ScreenCast path when XDG_CURRENT_DESKTOP looks like GNOME/KDE; the common workaround is launching it with XDG_CURRENT_DESKTOP=GNOME  
  根拠: https://github.com/emersion/xdg-desktop-portal-wlr/wiki/FAQ ; https://community.zoom.com/t5/Zoom-Meetings/share-screen-linux-wayland-broken/td-p/184192
- HDR over the ScreenCast portal is not solved yet: portals negotiate 8-bit formats with unset colorimetry, and KWin's screencast offers only 8-bit formats  
  根拠: https://discuss.kde.org/t/kwin-hdr-10-bit-screencast-support-how-to-debug-a-plugin/43983 ; https://github.com/LizardByte/Sunshine/issues/5716 (as of 2026)

## Smithay status

### Provided

- ext-image-capture-source-v1: output and foreign-toplevel sources (ImageCaptureSource, OutputCaptureSourceHandler, ToplevelCaptureSourceHandler, new_with_filter)
- ext-image-copy-capture-v1: sessions, cursor sessions (position and hotspot), BufferConstraints for shm and dmabuf with modifiers, buffer validation, client damage (FrameRef::damage), Frame::success/fail with RAII fail-on-drop
- ext-foreign-toplevel-list (needed for toplevel handles)
- SyncPoint / Fence abstraction with sync_fd export (async waits in calloop)
- drm_syncobj timeline helpers (import/export sync_file, eventfd), usable for PipeWire SyncTimeline
- allocator: gbm, dmabuf, FormatSet; OutputDamageTracker for damage computation per capture target
- libei input backend (reis 0.7), the basis for RemoteDesktop and InputCapture via EIS
- security_context (lets capture globals be hidden from sandboxed clients)

### Missing / partial

- No wlr-screencopy-unstable-v1 (needed only for legacy tools such as wf-recorder or old xdg-desktop-portal-wlr; niri has its own ~720-line implementation)
- No hyprland-toplevel-export (not worth implementing)
- No PipeWire producer or any D-Bus portal support (application layer, as in niri and cosmic-comp)
- Not in the crates.io 0.7.0 release: requires git master or a fork
- The ext-image-copy-capture protocol itself has no explicit sync, so ready must be sent only after the fence signals, or the fence must be attached to the dmabuf implicitly
- No Vulkan renderer: GLES and Pixman only. kokeWM's Vulkan renderer must implement the Renderer, Offscreen, Bind<Dmabuf>, ExportMem and Fence traits so that capture (and every other Smithay helper) can use it

### Likely patches needed

- None strictly required for capture. The image_copy_capture API is good enough (niri and cosmic-comp use it as is)
- Possibly: have Frame::success accept a presentation time from the compositor's clock domain (it already takes a Duration); possibly expose session-level buffer-constraint change notifications for resize debouncing
- Vulkan renderer (in the fork or in the kokeWM tree) implementing Smithay's Fence over VkFence or a timeline semaphore with SYNC_FD export, so SyncPoint::export works for capture
- If explicit sync to PipeWire is wanted: a helper to create a DRM syncobj timeline (DrmTimeline currently wraps an imported fd); a small helper, or use the drm crate directly

## Prior art

### niri
- Approach: In-process PipeWire producer (DRIVER|ALLOC_BUFFERS) on the calloop main loop. Private Mutter/GNOME Shell D-Bus APIs so that stock xdg-desktop-portal-gnome provides the picker and permission UX. Monitor and window casts, a dynamic cast target, block-out rules and a cast indicator window rule. Async fence to queue buffers in order. ext-image-copy-capture for outputs only (merged 2026-09-12). Own wlr-screencopy.
- Lessons: Proven that the xdg-desktop-portal-gnome route works with ~1k lines of D-Bus code. Its bugs show what to design for: render only on output redraw (hidden windows starve), cadence drift (PR 4623), per-frame mmap (PR 4588), Zoom blank window share (issue 4587). Its default of 8 buffers per stream is expensive in VRAM at 4K (8 x 33 MB).

### cosmic-comp + xdg-desktop-portal-cosmic
- Approach: The compositor implements ext-image-copy-capture (output, toplevel, workspace) with Smithay. A separate portal process (libcosmic UI) is the ext-image-copy-capture client and runs one PipeWire thread per stream. The portal implements ScreenCast, Screenshot, RemoteDesktop (EIS), FileChooser, Access and Settings.
- Lessons: Clean separation and a nice own picker, but the pull model adds one round trip per frame, and pacing lives in the portal. The compositor's shm path blocks on renderer.wait. Toplevel capture is filtered to unsandboxed clients: a good security default.

### jay
- Approach: Own Vulkan renderer. A portal process forked by the compositor, speaking a private push-model jay_screencast protocol (compositor-owned buffer pool, ready(idx), missed_frame, release_buffer). Own PipeWire protocol implementation. Only ScreenCast and RemoteDesktop in the portal; everything else goes to gtk.
- Lessons: Best reference for the Vulkan-specific pieces: implicit-sync interop through DMA_BUF_IOCTL_IMPORT_SYNC_FILE and async shm transfers. The push model with an explicit missed_frame signal is the right shape. Writing your own PipeWire client is overkill for kokeWM.

### wlroots 0.20 + xdg-desktop-portal-wlr (the user's current Wayfire stack)
- Approach: The compositor answers ext-image-copy-capture or wlr-screencopy requests. xdg-desktop-portal-wlr pulls frames and produces PipeWire. The picker is an external chooser command (slurp, wofi, etc.).
- Lessons: Generic but slow to evolve (release notes warn of stalls, and window resize can error out). The shm copy is a full readback. Useful as a zero-effort fallback only.

### mutter / KWin
- Approach: In-compositor PipeWire producers with explicit sync (mutter MR 3876 open; KWin MR 6204 adds SyncTimeline). KWin separates fixed-rate and variable-rate casts.
- Lessons: Explicit sync to PipeWire is becoming standard (OBS 31.1, Chromium). Fixed-rate cadence is easy to break with new timing protocols such as commit-timing (KWin bug 525619).

### xdg-desktop-portal-generic (lamco, Rust, 0.9)
- Approach: A standalone backend using ext-image-copy-capture, libei and ext-data-control, with wlr fallbacks. Implements ScreenCast v6, RemoteDesktop, Clipboard, Settings and Screenshot.
- Lessons: Could be used as a stopgap for RemoteDesktop, but it is still a pull model and immature. Watch it, don't depend on it.

## Options

### (a) Reuse xdg-desktop-portal-wlr on top of Smithay ext-image-copy-capture (effort S, risk medium)
Implement ext-image-capture-source (output + toplevel) and ext-image-copy-capture in the compositor; route ScreenCast/Screenshot to wlr in kokewm-portals.conf.

Pros:
- Smallest compositor effort: Smithay does most protocol work
- Window capture works via ext-foreign-toplevel source
- The same protocols also serve grim and other CLI tools

Cons:
- Pull model: a round trip for every frame, pacing controlled by the portal; history of stalls
- Window-resize protocol error in xdg-desktop-portal-wlr
- Picker is an external chooser command, a poor UX
- No RemoteDesktop, GlobalShortcuts or Settings
- No control over PipeWire buffer count, modifiers or explicit sync

### (b) Reuse xdg-desktop-portal-gnome via private Mutter/Shell D-Bus APIs (niri model) (effort M, risk low)
The compositor owns the PipeWire producers and exports org.gnome.Mutter.ScreenCast (+Session/Stream), org.gnome.Shell.Introspect, Mutter.DisplayConfig, Mutter.ServiceChannel and org.gnome.Shell.Screenshot through zbus on its own thread.

Pros:
- Push model inside the compositor: full control of pacing, buffers, modifiers, sync and cursor metadata
- GTK picker with monitor and window lists, restore tokens and permission store for free
- Proven with niri against OBS, Chromium, Firefox and Discord
- About 1k lines of Rust (niri reference)

Cons:
- Private GNOME APIs can change with GNOME releases (ScreenCast API version 4 today)
- RemoteDesktop and InputCapture need org.gnome.Mutter.RemoteDesktop/InputCapture (niri skips them); GlobalShortcuts is tied to gnome-shell
- Pulls in GNOME dependencies; FileChooser needs Nautilus unless routed to gtk
- Picker UX is GNOME's (no live thumbnails)

### (c) Own portal backend xdg-desktop-portal-kokewm (cosmic/jay model) (effort L, risk medium)
A separate Rust process (zbus) implementing org.freedesktop.impl.portal.{ScreenCast, Screenshot, RemoteDesktop, GlobalShortcuts, InputCapture, Settings, Inhibit?} on top of a small private kokeWM D-Bus API (org.kokewm.Capture1 etc.). The compositor still produces PipeWire streams (push model), and the source picker is drawn by the compositor itself.

Pros:
- Best UX: compositor-drawn picker with live thumbnails, and a cast indicator
- Covers GlobalShortcuts, RemoteDesktop (EIS), InputCapture and Settings coherently
- No dependency on GNOME-private APIs; crash isolation (portal crash does not kill the session)
- A clean boundary that later plugins can also use

Cons:
- Most work: sessions, restore/persist tokens, permission handling and Flatpak app-id checks must be written by you
- Compatibility bugs (Zoom, Steam, Chromium quirks) must be found by you, not inherited

### (d) xdg-desktop-portal-hyprland (effort M, risk high)
Fork of xdg-desktop-portal-wlr whose window sharing depends on hyprland-toplevel-export and Hyprland IPC.

Pros:
- Qt picker

Cons:
- Window sharing only works on Hyprland; on other compositors it degrades to the xdg-desktop-portal-wlr feature set
- Would require implementing Hyprland-private protocols and IPC

### (e) Recommended hybrid: in-compositor capture engine + (b) first, then (c) for the missing interfaces (effort L, risk low)
Build one CaptureEngine behind traits. Front-end 1 is the Wayland ext-image-copy-capture adapter; front-end 2 is the PipeWire producer. Start by exposing it through the Mutter-compatible D-Bus adapter (xdg-desktop-portal-gnome). Then ship xdg-desktop-portal-kokewm for RemoteDesktop, GlobalShortcuts, InputCapture, Settings and eventually ScreenCast with a compositor-drawn picker, switching routing per interface in kokewm-portals.conf.

Pros:
- Working monitor and window sharing early
- The frame-drop-sensitive parts (engine, pacing, pool) are written once and fully under your control
- The GNOME-API dependency is removable later by changing routing only

Cons:
- The Mutter-compat adapter is partly throwaway (about 1k lines)
- Two front-ends to test during the transition

## Protocols and interfaces

- P0 ext-image-capture-source-v1 (output + ext_foreign_toplevel sources): Smithay master provides it
- P0 ext-image-copy-capture-v1 including cursor sessions: Smithay master provides it (not in 0.7.0)
- P0 ext-foreign-toplevel-list-v1 (toplevel handles for capture sources, taskbar): Smithay provides it
- P0 linux-dmabuf-v1 with feedback (capture buffers from clients): Smithay provides it
- P0 PipeWire stream producer (libpipewire 0.3 API via pipewire-rs 0.10: EnumFormat with DRM modifiers + DONT_FIXATE, Buffers, Meta Header/VideoDamage/Cursor/VideoTransform): not in Smithay, application layer
- P0 Kernel: DMA_BUF_IOCTL_IMPORT_SYNC_FILE/EXPORT_SYNC_FILE (Linux 6.0+), poll()-able sync_file fds: not in Smithay (use rustix/ioctl; jay has a reference)
- P0 Vulkan: VK_EXT_image_drm_format_modifier, VK_KHR_external_memory_fd + VK_EXT_external_memory_dma_buf, VK_KHR_external_semaphore_fd / external_fence_fd (SYNC_FD): kokeWM's own renderer
- P0 D-Bus (zbus 5, own thread): org.gnome.Mutter.ScreenCast (+.Session/.Stream, API version 4), org.gnome.Shell.Introspect (GetWindows, WindowsChanged), org.gnome.Mutter.DisplayConfig, org.gnome.Mutter.ServiceChannel (OpenWaylandServiceConnection), org.gnome.Shell.Screenshot: application layer (niri reference)
- P0 portals.conf routing (kokewm-portals.conf, XDG_CURRENT_DESKTOP=kokeWM) + systemd/D-Bus activation environment import: packaging
- P1 org.freedesktop.ScreenSaver (Inhibit via xdg-desktop-portal-gtk, and idle inhibit for video players): application layer (niri reference)
- P1 org.freedesktop.impl.portal.GlobalShortcuts (own backend; experimental xx-hotkey-v1 could be the Wayland-side channel if the backend lives out of process): not in Smithay
- P1 org.freedesktop.impl.portal.RemoteDesktop + ConnectToEIS, InputCapture: Smithay libei backend (reis 0.7) provides the EIS side
- P1 org.freedesktop.impl.portal.Settings (org.freedesktop.appearance color-scheme, accent-color, contrast, reduced-motion since xdg-desktop-portal 1.21): own backend, or gtk reading gsettings
- P1 FileChooser: delegate to xdg-desktop-portal-gtk (xdg-desktop-portal-gnome needs Nautilus). Access and Notification: gtk. Secret: gnome-keyring or oo7-portal
- P1 security-context-v1 filtering of capture globals for sandboxed clients: Smithay provides it
- P2 SPA_META_SyncTimeline + SPA_DATA_SyncObj (PipeWire explicit sync; DRM syncobj timeline): PipeWire 1.6.8 and libspa 0.10 have the types; Smithay has DrmTimeline helpers
- P2 wlr-screencopy-unstable-v1 (wf-recorder, old xdg-desktop-portal-wlr): not in Smithay; copy niri's own implementation if needed
- P2 PipeWire colorimetry (SPA_FORMAT_VIDEO_colorPrimaries/transferFunction) for HDR capture: ecosystem not ready
- Skip: hyprland-toplevel-export-v1 (Hyprland-only; no benefit)

## Design sketch

Workspace crates or modules (pub(crate) by default; thiserror in libraries; anyhow only in the kokewm binary):

capture_core/ (pure domain; no smithay, pipewire or zbus types)
  pub enum SourceId { Output(OutputId), Window(WindowId) }            // stable ids owned by the WM layer
  pub struct CaptureRequest { source: SourceId, cursor: CursorMode /*Hidden|Embedded|Metadata*/, max_fps: Option<Fraction> }
  pub struct FrameInfo { seq: u64, pts: Duration, damage: Vec<Rect>, transform: Transform, size: Size }
  /// The consumer side of a capture: a PipeWire stream, an ext-image-copy session or a one-shot screenshot.
  pub trait FrameSink {
      fn constraints(&self) -> SinkConstraints;          // size, formats+modifiers, shm allowed
      fn try_acquire(&mut self) -> Option<TargetId>;     // never blocks; None => record a missed frame
      fn submit(&mut self, t: TargetId, info: FrameInfo, done: CompletionFd); // queued when fd readable
  }
  /// Pure scheduler: decides when each sink gets rendered. Unit-tested with a fake clock.
  pub struct CaptureScheduler { .. }
  impl CaptureScheduler {
      pub fn on_damage(&mut self, src: SourceId, now: Duration);
      pub fn on_sink_ready(&mut self, sink: SinkId);
      pub fn poll(&mut self, now: Duration) -> Vec<RenderJob>;   // RenderJob { sink, source, reason: Damage|KeepAlive|First }
      pub fn next_wakeup(&self) -> Option<Duration>;            // calloop Timer
  }
  // Cadence rule: deadline += interval while on time; restart after a miss (niri PR 4623); keep-alive every 500 ms when idle.

capture_render/ (application-facing trait; the WM + renderer layer implements it)
  pub trait SourceRenderer {
      type Target;
      fn render(&mut self, src: SourceId, target: &mut Self::Target, opts: RenderOpts /*scale, cursor, color: SdrSrgb|Hdr*/)
          -> Result<(Vec<Rect> /*damage*/, SyncPoint), RenderError>;
  }
  // The implementation re-renders the scene elements (not a copy of scanout), so capture works with direct scanout, VRR, HDR outputs and hidden windows.

pw_cast/ (adapter: pipewire-rs 0.10)
  struct PwCore  // MainLoop fd registered in calloop; no extra thread
  struct Negotiator  // pure fn: (vk_modifiers, consumer_pod) -> Offer | Fixate(mod) | FallbackShm; unit-tested on pods
  struct BufferPool { bufs: SmallVec<[PooledBuffer; 4]> }  // RAII: Drop frees the VkImage/dmabuf/memfd; rebuilt on renegotiation
  struct PwStreamSink impl FrameSink  // DRIVER|ALLOC_BUFFERS; metas: Header(seq), VideoDamage, Cursor, VideoTransform, [SyncTimeline]

wl_capture/ (adapter: Smithay ImageCopyCaptureHandler -> FrameSink over client wl_buffers; shm via staging buffer + worker memcpy)

dbus_mutter_compat/ (adapter, feature "xdp-gnome"): zbus services on their own executor thread
  -> calloop::channel<CaptureCmd> -> CaptureService (app layer) -> creates PwStreamSink, returns node_id

portal backend (later, separate binary xdg-desktop-portal-kokewm): impl.portal.* over the org.kokewm.* D-Bus API;
  the compositor exposes SelectSources(types, multiple) and shows its own picker overlay.

Data flow (per frame):
  client commit / scene change -> WM layer maps damage to SourceIds -> scheduler.on_damage
  -> calloop idle/timer -> scheduler.poll -> for each job: sink.try_acquire (else count a missed frame)
  -> SourceRenderer::render into target (Vulkan, main thread, submit only)
  -> fence sync_file: IMPORT_SYNC_FILE into the dmabuf (implicit-sync consumers) and register it in calloop
  -> when readable: sink.submit -> pw_stream_queue_buffer in order / ext frame.success(ready)

Threads: main (calloop + Smithay + Vulkan submit + PipeWire loop); zbus executor thread(s); one small worker for shm memcpy. No blocking waits on main.

## Pitfalls

- Blocking GPU waits on the main thread (SyncPoint::wait or renderer.wait before a readback) stall every output and all input. cosmic-comp's shm path does exactly this (render.rs:163-184). Always export a sync_file and wait in calloop.
- With a Vulkan renderer, implicit sync is NOT automatic for exported dmabufs. Consumers such as OBS without explicit sync, Chromium and VA-API encoders may read unfinished frames unless the sync_file is attached with DMA_BUF_IOCTL_IMPORT_SYNC_FILE (jay renderer.rs:2012-2035), or the buffer is queued only after the fence signals.
- Tying capture to output repaint: occluded, minimized or other-workspace windows get no frames (niri FIXME niri.rs:4857). Under VRR, cadence follows the game's frame rate. Direct scanout can bypass composition. Schedule per source from damage instead.
- Cadence math bugs silently lose about 25% of frames (niri PR 4623: 45 vs 60 fps). New timing protocols such as commit-timing or fifo can break fixed-rate casts (KWin bug 525619). Unit-test the scheduler with a fake clock.
- Zoom ignores the first frame of a static window, so the share stays blank. Send keep-alive frames (re-queue the last buffer every ~500 ms) and report the real window size in the stream parameters (niri issue 4587).
- Buffer count vs VRAM: 8 buffers of 4K ARGB8888 is about 265 MB per stream (niri default). Use 3–4, free the pool on renegotiation or stop, and expose live pool bytes as a metric. The user's Wayfire blur patch shows why unbounded pools matter.
- Window-resize renegotiation storms: every size change renegotiates the PipeWire format and reallocates buffers. xdg-desktop-portal-wlr even hits a protocol error. Debounce during interactive resize, or quantize sizes to a grid (like the user's blur allocation_quantum) and crop.
- Modifier negotiation: DG2 prefers tiled-4 and CCS modifiers that some consumers cannot import. Implement the DONT_FIXATE test-allocate-then-fixate dance and the linear/implicit fallback, and log whether a stream runs dmabuf or shm. A silent shm fallback is the classic 'why is it slow' bug.
- Per-frame mmap/munmap of memfd shm buffers is slow. Map once per buffer (niri PR 4588: about 50% faster).
- Ordering: queue PipeWire buffers in render order even if fences signal out of order (niri queue_completed_buffers).
- D-Bus: never answer D-Bus on the main thread with blocking calls. Run zbus on its own executor and talk through calloop channels (niri pattern). The xdg-desktop-portal-gnome ScreenCast impl only appears when org.gnome.Mutter.ScreenCast is owned on the bus.
- Portal activation environment: portals are D-Bus-activated and read XDG_CURRENT_DESKTOP and WAYLAND_DISPLAY from the activation environment. Import them before anything triggers a portal, or routing uses the wrong conf file.
- Do not set XDG_CURRENT_DESKTOP to kokeWM:GNOME globally. That makes GNOME autostart entries, gnome-portals.conf and GNOME-specific app behavior apply. Use a per-app override for Zoom only.
- Routing footguns: without a conf file, installing both gnome and wlr portals makes the result depend on arbitration (niri issue 3798). xdg-desktop-portal-gnome FileChooser needs Nautilus. Always ship kokewm-portals.conf.
- Security: expose toplevel and output capture globals only to unsandboxed clients (security_context filter, as cosmic-comp does). Sandboxed apps must go through the portal. Keep the private D-Bus capture API on the session bus but check caller identity if not needed publicly.
- HDR: copying scanout buffers of an HDR output into an 8-bit stream gives washed-out or clipped video. Render capture as its own pass with its own color target (SDR sRGB by default).
- Fractional scaling: window casts should use the window's preferred buffer scale (max over its outputs), not the output the portal happened to query. Steam, for example, sizes its capture from the wrong monitor on some compositors.
- Teardown leaks: a stream must be destroyed when the portal session closes, the D-Bus peer disappears, the target window or output is destroyed, or PipeWire disconnects. Steam issue 13340 shows hangs when sessions are not released.

## Test strategy

Unit tests (TDD, no GPU):
- CaptureScheduler with a fake clock:
  - damage bursts, rate cap, 59.94 vs 60 Hz drift absorption
  - restart after a miss, keep-alive, VRR-like irregular damage
  - an assertion of zero unnecessary skips over 10k simulated frames
- Negotiator as pure functions over built and parsed SPA pods:
  - modifier intersection, DONT_FIXATE flow, fallback to MOD_INVALID and to shm
- In-order queueing with out-of-order fence completion.
- Mutter-compat and portal session state machines: CreateSession, then Record*, then Start, then node id, then Stop or peer vanish, all leading to teardown.

Integration tests (headless backend, real Vulkan on the A770 in a dev loop):
- Private PipeWire instance: spawn pipewire with a temporary XDG_RUNTIME_DIR. A pipewire-rs consumer counts frames, checks SPA_META_Header sequence gaps and PTS monotonicity, and verifies pixels of a known test pattern.
  - Assert 60/60 frames under synthetic 60 Hz damage.
  - Assert at least one frame per 500 ms when idle.
- An in-process wayland-client test that runs ext-image-copy-capture on output and toplevel, with shm and dmabuf buffers and damage.
- Leak tests: open and close 1,000 casts, resize a window 1,000 times during a cast, and kill the consumer mid-stream. Check that live buffer-pool bytes, VkDeviceMemory count, dmabuf fd count (/proc/self/fd) and PipeWire node count return to baseline. Run under valgrind or ASan-built PipeWire occasionally.

Manual compatibility matrix per release:
- OBS 31+ (dmabuf and explicit/implicit sync; monitor and window)
- Chromium and Firefox WebRTC (window and monitor), Discord, Zoom (with XDG_CURRENT_DESKTOP=GNOME), Steam -pipewire Remote Play
- grim / grim -T, wl-screenrec
- gst-launch-1.0 pipewiresrc for quick checks
- pw-top to watch ERR and xrun counters

Instrumentation: tracy spans around render, submit and queue. Counters for missed frames (no free buffer), negotiation path (dmabuf or shm) and pool bytes, exposed through a kokeWM debug IPC so regressions show up as numbers.

## Open questions for user

- Do you mainly share through Flatpak or sandboxed apps (Discord Flatpak, Zoom Flatpak)? That decides how early the own portal with a permission store and restore tokens matters, compared with relying on xdg-desktop-portal-gnome.
- Are you OK with depending on GNOME's private Mutter/Shell D-Bus APIs (org.gnome.Mutter.ScreenCast etc.) as the first stage, to get monitor and window sharing with a working picker quickly?
- Should the source picker be drawn by the compositor itself (macOS-like, live thumbnails, needs an in-compositor UI layer), or is a GTK dialog acceptable long-term?
- Do you still need wf-recorder or other wlr-screencopy-only tools from your Wayfire setup, or is it enough to switch to grim 1.5+, wl-screenrec and OBS?
- Is RemoteDesktop/InputCapture (Sunshine, RustDesk, Deskflow, Steam Remote Play input) needed early, or can it wait for the own portal stage?
- HDR capture: is SDR (tone-mapped) screen recording acceptable at first, or do you need HDR10 recording of HDR games from the start?
- Window capture semantics: include popups and menus in window casts? Capture minimized or hidden windows? Show a visible 'being captured' indicator on the decoration?
- Buffer budget: is 3–4 buffers per stream acceptable (lower VRAM, slightly higher risk of a missed frame with slow consumers), or do you prefer more headroom?
