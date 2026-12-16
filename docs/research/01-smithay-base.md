# Using Smithay as kokeWM's base, and how (or whether) to fork it

確信度: **high**

## Executive summary

Recommendation: don't fork Smithay at the start. Depend on upstream master pinned to a commit (a git rev), the same way niri, cosmic-comp and pinnacle do today. Put everything kokeWM-specific in kokeWM's own crates, built on Smithay's extension points. Create a thin "soft fork" (upstream plus a few small patches) only when a real blocker appears. None of these three compositors carries a Smithay fork. Each pins a commit of upstream master, and niri and cosmic-comp move that pin roughly every 2–6 weeks. There has been no crates.io release since 0.7.0 on 2025-06-24, so a git dependency is the only realistic choice. Current master has almost all the protocol plumbing we need: xdg-shell v7, layer-shell, text-input-v3, input-method-v2, fractional-scale, viewporter, linux-dmabuf v4+ feedback, drm-syncobj, presentation-time, fifo, commit-timing, content-type, cursor-shape, ext-image-copy-capture, ext-background-effect, session-lock, security-context and more. Since Jan/Feb 2026 it also has a first-class 'framebuffer effect' API (Element::is_framebuffer_effect / RenderElement::capture_framebuffer), which niri and cosmic-comp already use for blur without patching Smithay. Smithay has no Vulkan renderer on master: backend::vulkan only covers instance/physical-device setup plus a dmabuf allocator. Drakulix, Smithay's lead maintainer at System76, opened a very early draft VulkanRenderer PR (#2165) on 2026-09-09. The Renderer, Frame, Bind, Import* and ExportMem traits are fully generic, and DrmCompositor and OutputDamageTracker take any R: Renderer (+ Bind<Dmabuf>). So kokeWM can ship its own Vulkan renderer crate that implements Smithay's traits, with no patch. HDR is the biggest gap. There is no color-management or color-representation protocol support (draft PR #1143 has sat since 2023), no colour-space notion in the Renderer trait, and no typed API for HDR_OUTPUT_METADATA/Colorspace or plane COLOR_PIPELINE properties in DrmSurface or DrmCompositor. Most of this can still live in kokeWM: the protocols in-tree via wayland-protocols 0.32.13 bindings plus Smithay's Cacheable state, and colour-aware drawing through kokeWM's own surface render element calling methods of its own Vulkan frame. Only per-plane colour pipelines (for HDR scanout on overlay planes) need a DrmCompositor patch. IME is the other likely patch area: PR #2147 (open) fixes the IME keyboard grab conflicting with popup grabs. Smithay is MIT-licensed and very active: 453 commits and about 22.8k inserted lines in src/ since 0.7.0, and 69 authors in the last 12 months. It churns APIs often (Dispatch2 migration, a new cache parameter on RenderElement::draw, xdg state accessors), so budget a few hours per bump. Two things constrain strategy. First, all the prior-art compositors (niri, cosmic-comp, pinnacle, jay, xdg-desktop-portal-cosmic) are GPL-3, so copying their code makes kokeWM GPL. Second, Smithay's AI.md strongly discourages AI-generated contributions and requires disclosure, which matters for any 'upstream-first' plan. jay proves that dropping Smithay gets you a complete Vulkan + HDR + color-management stack, but at roughly 240k lines of hand-written Rust including its own wire codegen, io_uring runtime, PipeWire client and XCB. That is not a sensible path for one developer.

## Recommendation

1. Adopt option B now and keep option C ready. Pin upstream master (928d4a9b as of 2026-09-26) with default-features = false and features = backend_drm, backend_gbm, backend_libinput, backend_udev, backend_session_libseat, backend_vulkan, backend_x11, desktop, wayland_frontend, renderer_pixman (DrmCompositor cursor fallback), plus renderer_test in dev-dependencies. Do NOT enable renderer_gl, renderer_multi, backend_winit, use_system_lib or xwayland: use xwayland-satellite, and use the X11 backend under Xwayland, or a small custom wl-client backend, as the Vulkan nested dev mode. Bump every 2–4 weeks in a dedicated commit; CI job builds against upstream HEAD weekly to spot churn early. Open the soft-fork branch (sim1222/smithay, branch kokewm) only when a concrete blocker appears. Keep at most about 5 patches, each tied to an upstream PR or issue, rebased at every bump, wired in via [patch."https://github.com/Smithay/smithay.git"] so removal is one line. Never hard-fork.

2. Build the Vulkan renderer in-house (option G) as a crate implementing Smithay's renderer traits. Put kokeWM's effect and colour needs behind kokeWM-owned extension traits implemented by the Vulkan frame, not behind Smithay traits: an EffectFrame with blur passes, deformed-mesh draws for wobbly, offscreen snapshots for animations, and a colour-aware texture draw. Follow #2165 and adopt its backend::vulkan building blocks when they merge.

3. Where each requirement lives:
   - Blur: framebuffer-effect RenderElement (no patch; niri/cosmic prove it).
   - Wiggle and animations: own RenderElements that render the window's surface tree into an Offscreen texture, then draw a deformed mesh (no patch).
   - Capture: Smithay's ext-image-copy-capture handlers render into client dmabufs via Bind<Dmabuf>; zero-copy, and frame pacing is under our frame clock (no patch).
   - HDR: in-tree color-management-v1/color-representation-v1 using wayland-protocols 0.32.13 bindings + Cacheable state. Our own surface RenderElement (replacing WaylandSurfaceRenderElement) passes the image description to the Vulkan frame. FP16 linear composition, PQ encode to a 10-bit primary plane. Connector HDR properties via an out-of-band atomic commit at modeset (niri pattern), primary plane only (disable overlay scanout via FrameFlags) until a DrmCompositor plane-colour patch is justified.
   - IME: use Smithay's text-input-v3/input-method-v2; test fcitx5 + LibreOffice/GTK popups early, and carry PR #2147 in the soft fork if the grab conflict hits.
   - VRR: DrmSurface::use_vrr + our own frame scheduler.
   - Missing protocols (wlr-foreign-toplevel for the taskbar, output-management, kde-blur, ext-workspace, tearing later): in-tree modules.

4. Decide the licence early. MIT/Apache keeps Smithay compatibility but forbids copying from niri/cosmic/jay (all GPL-3). GPL-3 allows borrowing their blur, HDR and portal code. And if you want to upstream to Smithay, the patches must be human-authored or AI-disclosed per AI.md.

## Verified facts

- Smithay crate is version 0.7.0 on master, MIT licensed, edition 2024, MSRV 1.87  
  根拠: scratchpad/repos/smithay-upstream/Cargo.toml:3,5,13 (as of 2026-09-26 (HEAD 928d4a9b))
- Last crates.io release is v0.7.0 (tag dated 2025-06-24); previous releases 0.4.0 2025-01-23, 0.5.0 2025-02-27, 0.6.0 2025-04-25. Master has an 'Unreleased' changelog with many breaking changes  
  根拠: git tag dates in smithay-upstream; CHANGELOG.md:3-5,269 (as of 2026-09-26)
- 453 commits on master since 2025-06-24; src/ diff v0.7.0..HEAD: 239 files, +22862/-9243; 69 distinct authors in the last 12 months (top: Victoria Brekenfeld 113, Ian Douglas Scott 56, Brian J. Tarricone 43, Ivan Molodetskikh 14, Christian Meissl 10)  
  根拠: git log / git diff --stat in scratchpad/repos/smithay-upstream (as of 2026-09-26)
- The user's ~/git/smithay (HEAD 85f83ab, 2026-05-22) is 143 commits / +7368 -1962 lines in src behind upstream master; crates.io 0.7.0 lacks background_effect, dispatch2, image_capture_source, image_copy_capture, pointer_warp  
  根拠: git rev-list --count 85f83ab..HEAD in smithay-upstream; diff of src/wayland listings (as of 2026-09-26)
- backend::vulkan only provides Instance/PhysicalDevice abstractions; the module doc says it does not provide logical devices, rendering or memory allocation. A Vulkan dmabuf allocator exists in backend/allocator/vulkan  
  根拠: smithay-upstream/src/backend/vulkan/mod.rs:1-8; src/backend/allocator/vulkan/mod.rs (as of 2026-09-26)
- There is no Vulkan renderer on master. Draft PR #2165 'vulkan renderer' by Drakulix was opened 2026-09-09 (+4746/-1652, 38 files, adds src/backend/renderer/vulkan/*, moves allocator code into backend/vulkan, touches drm sync). Its description says it 'still lacks a lot of functionality needed to run a full compositor'  
  根拠: https://github.com/Smithay/smithay/pull/2165 (GitHub API /pulls/2165 and /files) (as of 2026-09-28)
- cosmic-comp tracks a Vulkan renderer as issue #2055 (motivated by HDR/night light), planned for COSMIC Epoch 2; HDR (#1384) is planned for Epoch 3  
  根拠: https://github.com/pop-os/cosmic-comp/issues/2055 ; https://system76.com/blog/post/cosmic-epoch-2-and-3-roadmap/ (2026-02-04) (as of 2026-09-28)
- Renderer traits are generic and externally implementable: Bind<Target>, Texture, Frame, RendererSuper, Renderer (incl. cleanup_texture_cache, invalidate_caches), Offscreen, ImportMem(Wl), ImportDma(Wl), ImportAll, ExportMem, Blit, BlitFrame  
  根拠: smithay-upstream/src/backend/renderer/mod.rs:216-874 (as of 2026-09-26)
- DrmCompositor::render_frame is generic over R: Renderer + Bind<Dmabuf>; OutputDamageTracker::render_output over R: Renderer. So a third-party Vulkan renderer works with both  
  根拠: smithay-upstream/src/backend/drm/compositor/mod.rs:1686-1697; src/backend/renderer/damage/mod.rs:326-338 (as of 2026-09-26)
- ImportAll's blanket impl requires ImportEgl when the features backend_egl + use_system_lib are both enabled, otherwise only ImportMemWl + ImportDmaWl  
  根拠: smithay-upstream/src/backend/renderer/mod.rs:704-744 (as of 2026-09-26)
- Framebuffer-effect API for blur-like elements: Element::is_framebuffer_effect() and RenderElement::capture_framebuffer(); draw() gained a `cache: Option<&UserDataMap>` parameter. The default capture_framebuffer panics with unimplemented!  
  根拠: smithay-upstream/src/backend/renderer/element/mod.rs:556-606; CHANGELOG.md:214-219; commits 53075c72/70626053 (2026-01-22), 432cefa3 (2026-03-09) (as of 2026-09-26)
- niri and cosmic-comp implement blur as custom RenderElements on top of the framebuffer-effect API, GLES-specific (niri: GlesFrame/GlesTexture; cosmic: AsGlowRenderer), without patching Smithay  
  根拠: scratchpad/repos/niri/src/render_helpers/framebuffer_effect.rs:1-60 (457 lines); scratchpad/repos/cosmic-comp/src/backend/render/wayland/blur_effect.rs:363-483 (705 lines) (as of niri 1f03391 2026-09-25; cosmic-comp 9f746ea 2026-09-22)
- ext-background-effect-v1 (client-requested blur) was added to Smithay on 2026-02-04  
  根拠: smithay-upstream/src/wayland/background_effect/; commit 2608eb12; CHANGELOG.md:130 (as of 2026-09-26)
- DrmCompositor assigns elements to primary/overlay/underlay/cursor planes via atomic test commits, falling back to rendering; uses pixman for cursor-plane rendering when direct scanout is not possible; FrameFlags control which planes may be used  
  根拠: smithay-upstream/src/backend/drm/compositor/mod.rs:1-45, 146-149, 1022-1040 (as of 2026-09-26)
- DrmSurface exposes VRR helpers (vrr_supported/use_vrr) but no general API for connector properties like HDR_OUTPUT_METADATA, Colorspace or max bpc, and no async page flip  
  根拠: smithay-upstream/src/backend/drm/surface/mod.rs:162-170, 313-336; surface/atomic.rs:558-622; grep for HDR_OUTPUT_METADATA/Colorspace in src returns nothing (as of 2026-09-26)
- niri works around the missing connector-property API by adding raw atomic properties (reset HDR_OUTPUT_METADATA/Colorspace, set max bpc) in its own atomic request  
  根拠: scratchpad/repos/niri/src/backend/tty.rs:3326-3380 (as of 2026-09-25)
- Color management / color representation protocol support is only a draft PR (#1143, opened by Drakulix 2023-09-25). The maintainer says the blocker is colour-space-aware rendering, not the protocol  
  根拠: https://github.com/Smithay/smithay/pull/1143 (as of 2026-09-28)
- The wayland-protocols crate 0.32.13 already ships server bindings for color-management, color-representation, tearing-control, ext-workspace, xdg-toplevel-drag, ext-transient-seat, xdg-session-management  
  根拠: ~/.cargo/registry/src/*/wayland-protocols-0.32.13/src/wp.rs:20,72,136; src/ext.rs:142; protocols/staging listing (as of 2026-09-28)
- Smithay exposes the building blocks to implement new surface-state protocols out of tree: Cacheable double-buffered state, pre/post commit hooks, commit blockers  
  根拠: smithay-upstream/src/wayland/compositor/cache.rs:58-63; src/wayland/compositor/mod.rs:454,482,554 (as of 2026-09-26)
- The DRM async page flip (tearing) PR #1948 (cmeissl, 2026-02-28) is still open and notes Intel format limitations; wayland-side tearing-control PR #1325 is open; an AI-generated duplicate #2099 was closed  
  根拠: https://github.com/Smithay/smithay/pull/1948 ; https://github.com/Smithay/smithay/pull/1325 ; https://github.com/Smithay/smithay/pull/2099 (as of 2026-09-28)
- The IME popup/grab conflict fix PR #2147 is open. The maintainer prefers a general nested-grab refactor. text-input-v3 'done' issue #1883 is open. xx_input_method_v1 PR #1745 is open. text_input_v1 PR #1950 was closed unmerged  
  根拠: https://github.com/Smithay/smithay/pull/2147 ; GitHub search API results for repo:Smithay/smithay (as of 2026-09-28)
- ext-workspace-v1 exists only as a draft PR #2171 (opened 2026-09-12)  
  根拠: https://github.com/Smithay/smithay/pull/2171 (as of 2026-09-28)
- ext-image-capture-source + ext-image-copy-capture were added in Jan 2026 with output, toplevel and custom sources, and a handler-driven frame() callback  
  根拠: smithay-upstream/src/wayland/image_capture_source/mod.rs:1-18; src/wayland/image_copy_capture/mod.rs:772-850; commits 1602f961, 30beb47b (as of 2026-09-26)
- niri pins Smithay by git rev 79bbed5e (2026-09-20, upstream master) with default-features=false and no [patch]; it does not enable 'xwayland' (it uses xwayland-satellite) but does enable use_system_lib  
  根拠: scratchpad/repos/niri/Cargo.toml:28-38,100-116; Cargo.lock smithay source line (as of 2026-09-25)
- cosmic-comp uses [patch.crates-io] smithay = git rev e3d461a (2026-08-25, upstream master), enables backend_vulkan and renderer_glow  
  根拠: scratchpad/repos/cosmic-comp/Cargo.toml:94-113,148-150 (as of 2026-09-22)
- pinnacle pins git rev 599857c (2026-02-11, upstream master); its last commit is 2026-06-27, so it lags. Its [patch.crates-io] only patches taffy/softbuffer  
  根拠: scratchpad/repos/pinnacle/Cargo.toml:57-60,108,202-204 (as of 2026-06-27)
- Bump cadence: niri 'Update Smithay' commits on 2026-02-02, 04-16, 04-20, 04-24 (x2), 07-19 (x2, incl. Dispatch2 refactor), 08-12, 09-08, 09-22; cosmic-comp 'update smithay' about 20 times from 2025-09 to 2026-08  
  根拠: https://api.github.com/repos/YaLTeR/niri/commits?path=Cargo.toml ; https://api.github.com/repos/pop-os/cosmic-comp/commits?path=Cargo.toml (as of 2026-09-28)
- niri implements missing protocols in-tree (ext_workspace, foreign_toplevel, gamma_control, output_management, screencopy, virtual_pointer, mutter_x11_interop); cosmic-comp does the same (workspace, toplevel_info/management, output_configuration, overlap_notify, corner_radius, ...)  
  根拠: scratchpad/repos/niri/src/protocols/; scratchpad/repos/cosmic-comp/src/wayland/protocols/ (as of 2026-09)
- niri uses desktop::Space only as a 'global space' for output positions and runs its own layout; cosmic-comp uses Space<CosmicMapped> for its floating layout  
  根拠: scratchpad/repos/niri/src/niri.rs:236-242; scratchpad/repos/cosmic-comp/src/shell/layout/floating/mod.rs:57 (as of 2026-09)
- backend_winit forces renderer_gl and WinitGraphicsBackend owns an EGLDisplay/EGLSurface. The X11 backend hands out Dmabuf buffers (X11Surface::buffer/submit), so it is renderer-agnostic  
  根拠: smithay-upstream/Cargo.toml:93-94; src/backend/winit/mod.rs:199-204; src/backend/x11/surface.rs:73,95 (as of 2026-09-26)
- Recent upstream work fixed several renderer/cache memory leaks (multigpu caches, EGLImage, PBO, WeakWindow for VRAM leaks, image-copy mem::forget)  
  根拠: commits 347b2b30, 2800e70e, 33d0e3ea, d1da9512, 4e8da008, 9479cd6c, 599857c6, 3d3f9e35 in smithay-upstream; CHANGELOG.md:229-265 (as of 2026-09-26)
- Smithay's AI.md requires AI use to be disclosed in commits and 'strongly advise[s] against' LLM-generated contributions  
  根拠: scratchpad/repos/smithay-upstream/AI.md (as of 2026-02-12 (last change))
- jay (GPL-3.0-only, v1.15.0) does not use Smithay: own Vulkan+GL renderers (src/gfx_apis about 12.7k lines, Vulkan about 9.9k incl. EOTF shaders), color-management-v1 and color-representation, tearing-control, fifo, commit-timer, input-method-v2/text-input-v3, own PipeWire client, own portal, own XCB (xcon), io_uring runtime, protocol codegen; about 240k lines in src plus an 11.5k-line integration-test harness (src/it)  
  根拠: scratchpad/repos/jay: Cargo.toml (license, members); git ls-files src/ifs, src/gfx_apis, src/pipewire, src/portal, src/it (as of 2026-09-28 (cc66acd))
- niri, cosmic-comp, pinnacle, xdg-desktop-portal-cosmic are GPL-3 (niri/pinnacle/xdp-cosmic -or-later, cosmic-comp -only)  
  根拠: Cargo.toml license fields in scratchpad/repos/* (as of 2026-09)
- A third-party COSMIC+Smithay HDR reference integration exists (not upstreamed). It patches atomic connector colour state, color-management protocol, renderer hooks and async flip, and uses an 8-bit intermediate buffer. Intel is unvalidated  
  根拠: https://github.com/franzjeger/cosmic-hdr-reference (as of 2026-09-02)

## Smithay status

### Provided

- Backends: drm (atomic+legacy DrmDevice/DrmSurface, VRR helpers, syncobj), DrmCompositor (primary/overlay/underlay/cursor plane assignment with test commits, pixman cursor fallback), DrmOutputManager/LockedDrmOutputManager (multi-output modeset with modifier/bandwidth fallback), gbm, egl, libinput, udev, session/libseat, x11 (DRI3/dmabuf, renderer-agnostic), winit (EGL-only), libei (reis), smithay-drm-extras (DrmScanner, display-info)
- Renderers: GlesRenderer (+glow), MultiRenderer (GraphicsApi trait, only GBM/GLES impl), PixmanRenderer, test/dummy renderer (renderer_test)
- Vulkan: backend::vulkan Instance/PhysicalDevice, VulkanAllocator (dmabuf images)
- Rendering infrastructure: RenderElement/Element traits, render_elements! macro, OutputDamageTracker, framebuffer-effect API (blur), Id namespaces, SyncPoint/Fence (exportable fds), texture-cache cleanup/invalidate_caches
- desktop: Space, Window/WeakWindow, LayerMap, PopupManager, render helpers (optional; niri uses Space only for outputs)
- Protocols: wl_* core, xdg-shell v7, xdg-decoration, kde server-decoration, wlr-layer-shell, xdg-output, linux-dmabuf v3-v5+ with feedback tranches, linux-drm-syncobj-v1, viewporter, fractional-scale-v1, presentation-time, fifo-v1, commit-timing-v1, content-type-v1, alpha-modifier-v1, single-pixel-buffer-v1, cursor-shape-v1, text-input-v3, input-method-v2, virtual-keyboard-v1, xdg-activation-v1, ext-foreign-toplevel-list-v1, ext-image-capture-source-v1, ext-image-copy-capture-v1, ext-background-effect-v1, ext-session-lock-v1, ext-idle-notify-v1, idle-inhibit-v1, security-context-v1, pointer-constraints, relative-pointer, pointer-gestures, pointer-warp-v1, tablet-v2, keyboard-shortcuts-inhibit, xdg-dialog-v1, xdg-toplevel-icon-v1, xdg-toplevel-tag-v1, xdg-system-bell-v1, xdg-foreign-v2, drm-lease-v1, xwayland-shell-v1, xwayland-keyboard-grab, primary-selection, ext-data-control, wlr-data-control, wl_fixes
- XWayland: X11Wm (optional; not needed with xwayland-satellite)

### Missing / partial

- Vulkan renderer: missing on master (draft PR #2165, 2026-09-09, early)
- Colour pipeline: the Renderer/Frame traits have no colour-space/EOTF concept; Color32F only
- color-management-v1 and color-representation-v1: missing (draft PR #1143 since 2023)
- KMS HDR: no typed API for HDR_OUTPUT_METADATA, Colorspace, max bpc or plane COLOR_PIPELINE in DrmSurface/DrmCompositor
- tearing-control-v1 + async page flip: missing (PRs #1325, #1948 open)
- IME: input-method grab conflicts with popup grabs (PR #2147 open); text-input-v3 done-event issue #1883 open; no xx-input-method/xx-keyboard-filter; no text-input-v1/v2
- No frame scheduler / frame clock / VRR pacing logic (the compositor must write its own)
- ext-workspace-v1 (draft PR #2171), xdg-toplevel-drag, ext-transient-seat, xdg-session-management: missing
- wlr-foreign-toplevel-management, wlr-output-management, wlr-screencopy, wlr-gamma-control, wlr-virtual-pointer, org_kde_kwin_blur: missing (compositors implement in-tree)
- Winit nested backend is EGL/GLES-only

### Likely patches needed

- IME: carry PR #2147 (or an equivalent input-interceptor change) if the fcitx5 + popup-menu conflict reproduces; possibly a text-input-v3 done-event fix (#1883)
- HDR scanout on overlay planes: DrmCompositor/atomic plane state must carry per-plane colour-pipeline properties (DRM_CLIENT_CAP_PLANE_COLOR_PIPELINE); avoidable at first by compositing HDR into the primary plane only and disabling overlay scanout via FrameFlags
- Connector HDR properties inside the same atomic commit as the modeset (HDR_OUTPUT_METADATA/Colorspace): avoidable with an out-of-band raw atomic commit (niri style) or a small DrmSurface 'extra properties' patch
- Tearing (optional): carry PR #1948 if wanted; not a must-have
- Probably NOT needed: Vulkan renderer (external trait impl), blur (framebuffer-effect API), wobbly (custom element + renderer-specific frame method), capture (ext-image-copy-capture handlers), color-management protocol (in-tree via wayland-protocols bindings + Cacheable), foreign-toplevel/output-management/kde-blur (in-tree)

## Prior art

### niri
- Approach: Git rev pin of upstream Smithay master, default-features=false, no fork. The author (YaLTeR) upstreams fixes (14 commits in 12 months) and bumps 1–3 times a month. Own layout; Space only for output positions. Missing protocols live in-tree under src/protocols. Blur via the framebuffer-effect API with GLES-specific elements. Xwayland via xwayland-satellite.
- Lessons: Proves the 'upstream master + in-tree extensions' model works for a large compositor without a fork. Downside: every bump can need API migration (e.g. the 2026-07-19 'Update Smithay to Dispatch2 refactor'). HDR is not planned 'any time in the near future' (niri discussion #2685).

### cosmic-comp (System76)
- Approach: [patch.crates-io] to an upstream master rev (smithay-egui depends on the crates.io name). The Smithay lead maintainer works at System76, so features land upstream first: framebuffer effects, image-copy capture changes, Dispatch2, and now the Vulkan renderer draft. Blur is in-tree over GLES.
- Lessons: Upstream Smithay direction (Vulkan renderer, HDR later) is driven by COSMIC's roadmap: Vulkan in Epoch 2, HDR in Epoch 3. kokeWM should design its renderer boundary so it can adopt the upstream VulkanRenderer's building blocks later rather than compete with them.

### pinnacle
- Approach: Git rev pin (Feb 2026), no Smithay fork. Custom out-of-process decoration protocol (snowcap-decoration-v1) so a separate client draws server-side decorations. Lua/gRPC config API.
- Lessons: Pins drift when the project slows (7 months behind). A Wayland-protocol-based decoration surface is a crash-isolated way to make decorations customizable and pluggable, relevant to kokeWM's future plugin idea.

### jay
- Approach: No Smithay or wlroots. Own wire codegen, io_uring async engine, Vulkan and GL renderers, color-management/representation, HDR, tearing, VRR, own PipeWire and portal implementation, own XCB, config as a dlopen'ed shared library, and an 11.5k-line integration-test harness.
- Lessons: Gains: full control of the render/colour pipeline and object lifetimes (leak tracking in src/leaks.rs), first-class HDR and Vulkan. Costs: about 240k lines maintained by essentially one author, re-implementing things Smithay gives for free. GPL-3, so its Vulkan/HDR code cannot be copied into a permissively licensed kokeWM. Good as a design reference (EOTF handling, blend buffers, descriptor management), not as a template.

### Smithay PR #2165 (VulkanRenderer draft)
- Approach: Generalizes backend::vulkan (device, image, format, instance), adds renderer/vulkan with shaders, descriptors, command buffers and drm-syncobj integration, implementing Smithay's renderer traits.
- Lessons: Upstream intends Vulkan to be a peer of GlesRenderer behind the same traits. kokeWM's own renderer should implement the same trait set so both stay swappable. Watch the review: early comments already flag queue synchronization and submission batching issues.

### franzjeger/cosmic-hdr-reference
- Approach: Patch set over COSMIC + Smithay: atomic connector colour state, color-management protocol, renderer hooks, async flip, 10-bit scanout. Validated on NVIDIA and AMD, not Intel.
- Lessons: Shows exactly which Smithay seams HDR needs (connector state, protocol plumbing, renderer hooks), and that an 8-bit intermediate buffer is a known shortcut to avoid. kokeWM should composite in FP16 linear from day one in its own Vulkan renderer.

### Wayfire (user's daily driver)
- Approach: A C++ plugin architecture over wlroots, with the render graph exposed to plugins (blur, wobbly).
- Lessons: The user's blur buffer-pool patch shows why kokeWM's effect and renderer layer needs explicit resource ownership and release policies (per-output, per-effect budgets). The Smithay framebuffer-effect API gives a per-element UserDataMap cache, so kokeWM must own the eviction policy.

## Options

### A. crates.io smithay 0.7.0 (effort S, risk high)
Plain versioned dependency on the last release.

Pros:
- Reproducible, no git deps
- Stable API for a while

Cons:
- 15 months stale (2025-06-24)
- Lacks framebuffer-effect API, ext-image-copy-capture, background-effect, Dispatch2, many leak fixes
- Every real Smithay compositor has left it; migrating later means a big-bang API update

### B. Git rev pin on upstream master (niri/cosmic model) + in-tree extensions (effort S, risk low)
workspace.dependencies.smithay = { git = upstream, rev = <sha>, default-features = false, features = [...] }. Everything kokeWM-specific (Vulkan renderer, effects, missing protocols, HDR plumbing) lives in kokeWM crates on top of Smithay's traits and hooks. Bump every 2–4 weeks.

Pros:
- Same model as niri, cosmic-comp and pinnacle, which proves it works
- Zero fork maintenance
- Gets upstream leak fixes and the future VulkanRenderer for free
- Forces good module boundaries (kokeWM owns its domain; Smithay is infrastructure)

Cons:
- API churn on every bump (Dispatch2, draw() signature, xdg state accessors)
- Blocked if a bug needs a Smithay-internal change (IME grabs, DrmCompositor plane colour props)

### C. Soft fork on demand (B + [patch] to own branch with a small patch queue) (effort M, risk low)
Keep the dependency declared against upstream, plus [patch."https://github.com/Smithay/smithay.git"] smithay = { git = <sim1222/smithay>, rev = ... }. The branch = upstream rev + at most about 5 small, self-contained commits, each linked to an upstream PR or issue, rebased at every bump. Remove the [patch] entry once everything is merged. .cargo/config.toml [patch] with path = ../smithay for local hacking.

Pros:
- Unblocks IME/HDR/tearing fixes immediately
- Deleting the [patch] section returns to option B
- Patch list documents exactly where kokeWM diverges

Cons:
- Rebase cost grows with patch size; DrmCompositor (4.4k lines) patches are conflict-prone
- Upstreaming is constrained by Smithay's AI.md (disclosure; LLM code discouraged)

### D. Hard fork (vendor Smithay, diverge freely) (effort XL, risk high)
Copy Smithay into the workspace or a long-lived fork and change internals (e.g. add colour space to the Frame trait, rewrite DrmCompositor).

Pros:
- Full freedom to change core traits (colour-aware Frame, custom plane assignment)

Cons:
- About 450 upstream commits per 15 months to cherry-pick by hand; loses leak and security fixes
- Loses the upstream VulkanRenderer/HDR work as it lands
- High long-term cost for a single developer

### E. No Smithay (jay path) (effort XL, risk high)
Write protocol layer, DRM/KMS, input and renderer from scratch (or on raw wayland-server + drm-rs + ash).

Pros:
- Total control of object lifetimes, render graph and HDR pipeline
- No upstream churn

Cons:
- jay is about 240k lines; years of work before reaching feature parity
- Re-implements solved problems (xdg-shell edge cases, dmabuf feedback, DnD, XWM)
- Delays the user's actual differentiators (effects, HDR, capture)

### F. Vulkan renderer: vendor upstream draft PR #2165 via soft fork (effort L, risk high)
Carry #2165 as a fork patch and build on it.

Pros:
- Aligns with the future upstream API
- Maintainer-authored design

Cons:
- Very early, self-described as not ready for a full compositor
- It will be force-pushed and redesigned; huge rebase pain (+4.7k/-1.6k lines touching the allocator and drm sync)
- You would be debugging someone else's moving target

### G. Vulkan renderer: own crate implementing Smithay renderer traits (recommended) (effort L, risk medium)
koke-render-vk implements RendererSuper/Renderer, Frame, Bind<Dmabuf>, Offscreen<VkTexture>, ImportMem(Wl), ImportDma(Wl), ExportMem, plus kokeWM-specific extension traits (effects, mesh draw, colour transforms). Reuse smithay::backend::vulkan Instance/PhysicalDevice where convenient. Revisit adopting upstream once #2165 lands.

Pros:
- No Smithay patch needed; works with DrmCompositor and OutputDamageTracker as-is
- Intel-Arc-only scope keeps it small (jay's full Vulkan renderer is about 10k lines incl. HDR; an MVP can be much less)
- Colour/HDR and effect APIs designed for kokeWM's needs; explicit GPU memory ownership addresses the user's leak concerns

Cons:
- Owns all Vulkan correctness (sync2, dmabuf import/export, modifiers, queue ownership transfers)
- May duplicate the eventual upstream renderer

## Protocols and interfaces

- P0 wl_compositor/subcompositor/shm/seat/output/data_device - Smithay: provided
- P0 xdg-shell (v7) - provided (src/wayland/shell/xdg/mod.rs:1250)
- P0 xdg-decoration-unstable-v1 (+ org_kde_kwin_server_decoration) - provided; needed for server-side, customizable decorations
- P0 wlr-layer-shell-v1 - provided (taskbar/launcher as layer clients)
- P0 linux-dmabuf v4+ with feedback - provided (dmabuf/mod.rs:592-615; tranche logic 455-471)
- P0 linux-drm-syncobj-v1 (explicit sync) - provided
- P0 viewporter + fractional-scale-v1 - provided (mixed-scale multi-monitor)
- P0 presentation-time - provided
- P0 text-input-v3 + input-method-v2 + virtual-keyboard-v1 (fcitx5) - provided; open issues #1883, #2147
- P0 ext-image-capture-source-v1 + ext-image-copy-capture-v1 (portal screencast, per-window capture) - provided (Jan 2026)
- P0 xdg-activation-v1 - provided
- P0 cursor-shape-v1 - provided
- P0 ext-session-lock-v1, ext-idle-notify-v1, idle-inhibit-v1 - provided
- P0 pointer-constraints, relative-pointer, pointer-gestures - provided
- P0 KMS: atomic modesetting, VRR_ENABLED/vrr_capable - provided (DrmSurface::use_vrr)
- P0 Vulkan: VK_EXT_image_drm_format_modifier, VK_EXT_external_memory_dma_buf, VK_KHR_external_semaphore_fd (sync_file), timeline semaphores - Smithay: instance/phys-device only; renderer is ours
- P1 color-management-v1 (staging) - MISSING in Smithay (PR #1143 draft); bindings in wayland-protocols 0.32.13; implement in-tree
- P1 color-representation-v1 (staging) - MISSING; implement in-tree
- P1 KMS HDR: connector HDR_OUTPUT_METADATA, Colorspace, max bpc - MISSING typed API; out-of-band raw atomic commit (niri tty.rs:3326) or a small patch
- P1 ext-background-effect-v1 - provided (client-requested blur)
- P1 org_kde_kwin_blur - MISSING; in-tree (many Qt/KDE clients use it)
- P1 fifo-v1, commit-timing-v1 - provided
- P1 content-type-v1, alpha-modifier-v1, single-pixel-buffer-v1 - provided
- P1 ext-foreign-toplevel-list-v1 - provided; wlr-foreign-toplevel-management-v1 - MISSING (taskbar activation/minimize), in-tree like niri
- P1 wlr-output-management-v1 - MISSING; in-tree
- P1 xdg-toplevel-icon-v1 (taskbar icons), xdg-dialog-v1, xdg-toplevel-tag-v1, xdg-system-bell-v1 - provided
- P1 security-context-v1 - provided
- P1 keyboard-shortcuts-inhibit, tablet-v2, xdg-foreign-v2, drm-lease-v1, data-control (ext+wlr), primary-selection - provided
- P1 libei (portal RemoteDesktop/InputCapture) - provided (backend_libei)
- P1 D-Bus: org.freedesktop.impl.portal.ScreenCast/Screenshot/RemoteDesktop - outside Smithay (separate portal backend process)
- P2 tearing-control-v1 + DRM async flip - MISSING (PRs #1325, #1948 open; Intel caveats)
- P2 KMS plane COLOR_PIPELINE (DRM_CLIENT_CAP_PLANE_COLOR_PIPELINE) - MISSING; needs DrmCompositor patch; defer
- P2 ext-workspace-v1 - MISSING (draft PR #2171); in-tree if needed
- P2 xdg-toplevel-drag-v1, ext-transient-seat-v1, xdg-session-management-v1 - MISSING
- P2 xx-input-method-v1 / xx-keyboard-filter-v1 / xx-text-input (experimental) - MISSING (PR #1745 open)
- P2 wlr-screencopy, wlr-gamma-control, wlr-virtual-pointer - MISSING (legacy; in-tree only if a client needs them)
- N/A xwayland-shell-v1 / X11Wm - provided but not needed if xwayland-satellite is used

## Design sketch

Workspace layout (dependencies flow downward; Smithay types stay out of pure-policy crates):

kokewm/ (bin, application layer, anyhow)
  main.rs: wires everything together; owns the calloop EventLoop and the State struct that impls Smithay handler traits by delegating to the modules below

crates/koke-wm (pure policy, no Smithay/Vulkan): floating stacking model, focus rules, window geometry and snapping policy, animation timelines (spring/curve math) and wobbly physics (mass-spring grid). Deterministic, clock-injected, 100% unit-testable. Future plugin boundary: trait WmPolicy { fn on_map(&mut self, w: WindowId, ctx: &mut dyn WmOps); ... }

crates/koke-render (renderer boundary, thiserror):
  pub trait KokeRenderer: smithay Renderer + ImportAll + ImportMem + Bind<Dmabuf> + Offscreen<Self::TextureId> + ExportMem {}
  pub trait EffectFrame {                      // implemented by the Vulkan frame
      fn blur(&mut self, src: &Tex, region, params) -> Result<Tex>;      // dual-kawase; pooled targets with explicit budgets
      fn draw_mesh(&mut self, tex: &Tex, mesh: &Mesh, damage) -> Result<()>;   // wobbly
      fn draw_texture_cm(&mut self, tex: &Tex, desc: &ImageDescription, ...) -> Result<()>; // HDR/colour-aware
  }
  Resource ownership: every cached GPU object has an owner key (surface/output/effect) plus an explicit release; invalidate_caches/cleanup_texture_cache honoured; allocation counters exposed for tests.

crates/koke-render-vk (ash; Intel Arc only): VkRenderer: impl smithay renderer traits + EffectFrame. FP16 linear intermediate, PQ/sRGB output encoders, dmabuf import/export with modifiers, sync_file-based SyncPoint/Fence. Reuses smithay::backend::vulkan::{Instance, PhysicalDevice}.

crates/koke-elements (RenderElements, generic over R: KokeRenderer, R::Frame: EffectFrame):
  SurfaceElement (replacement for WaylandSurfaceRenderElement; carries the colour description from cached state)
  BlurElement (is_framebuffer_effect = true; capture_framebuffer -> EffectFrame::blur)
  WobblyElement / AnimatedWindowElement (window snapshot via Offscreen, then draw_mesh)
  DecorationElement (server-side decorations; later provided by an out-of-process decoration client)

crates/koke-protocols (in-tree protocol impls missing in Smithay, each module = one protocol): color_management, color_representation, foreign_toplevel_management (wlr), output_management (wlr), kde_blur, later tearing_control/ext_workspace. Built on wayland-protocols bindings + smithay compositor::{Cacheable, add_pre_commit_hook, add_blocker}.

crates/koke-output (KMS side): per-output FrameClock (VRR-aware scheduling, presentation feedback), a DrmCompositor/DrmOutputManager wrapper, HDR connector-state applier (raw atomic props), plane policy (FrameFlags per output: HDR -> primary-only).

crates/koke-capture: ImageCopyCaptureHandler impl, capture sessions rendered from the same element list at the output frame (zero-copy into client dmabuf), toplevel capture = render a single window tree offscreen.

crates/koke-backend: udev/libseat/libinput session; nested dev backend = smithay X11 backend (dmabuf) or a small wl-client backend.

Smithay dependency (workspace Cargo.toml):
[workspace.dependencies.smithay]
git = "https://github.com/Smithay/smithay.git"
rev = "928d4a9b222b2adcd739a2c60caf3e8f304a45a5"
default-features = false
features = ["backend_drm","backend_gbm","backend_libinput","backend_udev","backend_session_libseat","backend_vulkan","backend_x11","desktop","wayland_frontend","renderer_pixman"]
# only when a blocker appears:
# [patch."https://github.com/Smithay/smithay.git"]
# smithay = { git = "https://github.com/sim1222/smithay.git", rev = "<kokewm branch sha>" }

Frame data flow per output: FrameClock tick -> koke-wm computes scene (window list, transforms, animation state) -> koke-elements builds Vec<KokeElement> (cursor, layers, decorations, blur, windows, effects) -> capture sessions get the same list -> DrmCompositor::render_frame(VkRenderer, elements, FrameFlags from plane policy) -> queue_frame -> presentation feedback -> FrameClock.

## Pitfalls

- Smithay's default features pull in GLES, winit, xwayland and multigpu. Always use default-features = false. backend_winit forces renderer_gl (Cargo.toml:93) and WinitGraphicsBackend is EGL-bound, so it cannot serve as the Vulkan nested dev backend.
- Enabling use_system_lib together with backend_egl changes the ImportAll blanket impl to require ImportEgl (renderer/mod.rs:704-725). A Vulkan-only renderer must not enable it (niri does, because it is GLES).
- Element::is_framebuffer_effect() = true with a wrapper that doesn't forward capture_framebuffer hits the default unimplemented!() panic (element/mod.rs:597-606). Use render_elements! or forward manually. Use Id::namespaced for multiple instances of one effect (element/mod.rs:198).
- WaylandSurfaceRenderElement draws through the generic Frame::render_texture_from_to with no colour information. HDR/colour management needs kokeWM's own surface element; don't try to squeeze colour state through Smithay's generic traits.
- DrmCompositor may scan out SDR client buffers directly on overlay or primary planes, bypassing your colour conversion on an HDR output. Restrict FrameFlags (e.g. no overlay/primary scanout) on HDR outputs until plane colour pipelines are supported.
- No Smithay API sets connector HDR properties in the same commit. Out-of-band raw atomic commits (niri tty.rs:3326) must not race DrmCompositor's page flips; do them at modeset or while the surface is inactive.
- Smithay has no frame scheduler. VRR, frame pacing for capture ('no dropped frames') and animations need your own per-output frame clock driven by presentation feedback.
- API churn: Dispatch2 replaced all delegate_* macros (2026-04-24), RenderElement::draw gained a cache parameter (2026-03-09), and xdg/layer state accessors changed. Pinning an old rev for months (pinnacle) makes the eventual bump painful; bump in small steps.
- Upstream VulkanRenderer (#2165) may land with different abstractions. Keep kokeWM effect code against the KokeRenderer/EffectFrame traits so the backend can be swapped or merged.
- GPU memory: Smithay caches imported textures per surface in RendererSurfaceState keyed by renderer ContextId. Your renderer must implement cleanup_texture_cache/invalidate_caches correctly or you will reproduce the leaks upstream fixed in 2026 (multigpu caches, EGLImage, PBO, stale Window handles; use WeakWindow).
- Effect buffer pools (blur ping-pong targets, window snapshots for animations) must have explicit per-output/per-window lifetimes and budgets, the same failure mode the user patched in Wayfire's blur.
- Licence trap: niri, cosmic-comp, pinnacle, jay and xdg-desktop-portal-cosmic are GPL-3. Copying shaders or code into an MIT/Apache kokeWM is not allowed.
- Upstreaming trap: Smithay's AI.md requires disclosure of AI-generated code and strongly discourages it. PRs written with heavy AI help may be rejected, so a soft-fork patch may live longer than planned.
- Intel Arc: async page flips have format/modifier restrictions (noted in PR #1948). Don't make tearing a core dependency; VRR is the must-have and is already supported.
- IME: Smithay's input-method keyboard grab and popup grabs are mutually exclusive (PR #2147). Test fcitx5 with context menus (LibreOffice, GTK) in the first milestone.

## Test strategy

1) Keep policy pure: koke-wm (stacking, focus, geometry, animation curves, wobbly spring physics) has no Smithay or Vulkan types and is TDD'd with plain unit and property tests using an injected clock. 2) Smithay-level logic (element list building, damage behaviour of Blur/Wobbly elements, capture scheduling) is tested with Smithay's renderer_test dummy renderer plus OutputDamageTracker, asserting damage rectangles and needs_capture flags. 3) Protocol integration: an in-process compositor with a headless backend and wayland-client test clients driven by calloop (niri's dev-deps pattern: wayland-client + calloop-wayland-source). Cover xdg-shell configure/ack, fractional scale per output, text-input-v3/input-method-v2 round trips (a scripted fake IME), image-copy-capture frames, color-management state caching. jay's src/it harness (11.5k lines) is a reference for how far this can go. 4) Vulkan renderer: offscreen golden-image tests (render to an Offscreen texture, read back with ExportMem, compare with tolerance), run with validation layers and sync validation enabled in CI on the A770; PQ/sRGB encode/decode round-trip tests on known values. 5) Leak tests: churn scenarios (map/unmap 1000 windows, attach/detach outputs, start/stop capture sessions, toggle blur) and assert that the renderer's own allocation counters (VkDeviceMemory, images, descriptor sets, dmabuf imports) return to baseline. Additionally run under heaptrack/valgrind for CPU memory. 6) Conformance: wlcs (Smithay ships wlcs_anvil as a template) for core protocol behaviour. 7) Upstream-churn canary: a weekly CI job builds and tests kokeWM against Smithay master HEAD, so migrations arrive in small, known pieces.

## Open questions for user

- Which licence for kokeWM? MIT/Apache-2.0 means Smithay-compatible, but no code can be copied from niri, cosmic-comp, jay or xdg-desktop-portal-cosmic (all GPL-3). GPL-3 allows borrowing their blur, HDR and portal code.
- Do you want to upstream fixes to Smithay yourself? Their AI.md requires disclosing AI-generated code and discourages it, which affects how quickly soft-fork patches can be dropped.
- Vulkan renderer strategy: build our own permanently (recommended now), or treat it as temporary and switch to upstream Smithay's VulkanRenderer (#2165) once it matures?
- Nested development mode on Vulkan: is running kokeWM through Smithay's X11 backend (via Xwayland inside Wayfire) acceptable, or should we budget a small native Wayland-client nested backend?
- HDR scope for v1: output-side HDR only (PQ + HDR_OUTPUT_METADATA, SDR content mapped in), or also full color-management-v1 for clients (HDR video/games) from the start?
- Xwayland: confirm xwayland-satellite, so Smithay's 'xwayland' feature and X11Wm stay disabled.
- Should the taskbar and launcher be separate layer-shell clients (needs wlr-foreign-toplevel-management in-tree) or rendered inside the compositor?
