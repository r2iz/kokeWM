# Rendering pipeline for Wayfire-class effects on a Smithay-based, Vulkan-only compositor (kokeWM): animations, backdrop blur, wiggle (wobbly windows), and custom server-side decorations

確信度: **high**

## Executive summary

Recommendation: do not port Wayfire's scene graph. In Wayfire each transformer node keeps its own offscreen buffer (view-transform.hpp:57), and its buffers are dmabufs from wlr_allocator (render.cpp:260). Those two facts cause most of the buffer churn and pooled memory you have been patching.
Instead, treat effects as data. The WM/animation layer produces a pure `VisualState` per window (affine transform, opacity, rounded clip, optional mesh deform, optional shader, optional backdrop). A small element builder turns it into Smithay `RenderElement`s for your own Vulkan renderer. Direct scanout comes back automatically when the visual state is identity, because the builder then emits plain surface elements.
The blur hook no longer needs a Smithay fork. Smithay master (after 0.7.0) has a framebuffer-effect API: `Element::is_framebuffer_effect` plus `RenderElement::capture_framebuffer` with a cache per damage tracker. The damage tracker re-captures and damages the whole element rectangle whenever anything below it changes. DrmCompositor never puts such elements on a plane. niri 26.04 and cosmic-comp already build blur on this API and on ext-background-effect-v1.
Blur design: offer two tiers, as niri and Hyprland do. The default is 'xray': the wallpaper and bottom layers are blurred once and cached, and re-blurred only when that content changes. The second tier is live blur via the framebuffer-effect API, sampling only inside the element rectangle with clamp-to-edge. This makes blur damage expansion unnecessary by construction. Wayfire's padded-damage and saved-pixels scheme should be skipped.
On Vulkan, dual Kawase becomes fragment passes over ONE image with a mip chain: down 0→N, then up N→0 into the same levels. That is one allocation of about 4/3 × base per size class, and every buffer index has a fixed size (the same invariant your plan_kawase_passes enforces). Use RGBA16F, or B10G11R11_UFLOAT, which I verified is colour-attachment-capable on your A770 (Mesa 26.2.3), because a backdrop needs no alpha.
All intermediates must be plain VkImages from a suballocator, never dmabufs. They are handed out as RAII leases from a size-quantized pool with LRU eviction, idle trimming, a global byte budget tied to VK_EXT_memory_budget, and destruction deferred on the timeline semaphore.
Wiggle: port the Compiz/Wayfire 4×4 spring model with a fixed timestep. Evaluate the bicubic Bezier patch in a vertex shader over a static shared index grid, so there are no per-window GPU allocations. Sample the client texture directly when the window is a single surface.
Animations: pure functions of time (analytic springs as in libadwaita/niri, cubic-bezier easing). They are sampled at each output's target presentation time through an injected clock, and retargeting preserves value and velocity. This makes them deterministic and unit-testable, and correct for several outputs with different refresh rates or VRR.
Rendering must be linear-light FP16 so effects stay HDR-compatible. The cost is roughly 2× the memory for intermediates; a 4K FP16 offscreen is about 66 MB. So isolation (window offscreen) must be the exception, and the budget and pool are first-class modules.

## Recommendation

Adopt option B with blur sub-option B2, and make the following fixed design rules.
1. Effects are data. The animation and WM layer emits `VisualState` only. The renderer-facing `effects` crate/module converts it to elements. No plugin or WM code ever holds GPU handles.
2. Identity means plain. If a window's VisualState is identity (no transform, alpha 1, no clip or clip radius 0, no deform, no backdrop), emit the unmodified Smithay surface elements with Kind::ScanoutCandidate. This is how VRR, capture and power keep direct scanout.
3. Affine and opacity effects never use offscreens. Scale, translate, alpha and rounded clip become per-draw parameters of the textured-quad pipeline (clip as an SDF in the fragment shader). Rotation is fine with a transformed quad.
4. Isolation is the exception. An offscreen per window is needed only for non-affine deform (wiggle) of multi-surface windows, group opacity of overlapping subsurfaces, custom whole-window shaders, and close snapshots. Allow at most one isolation image per (window, output-scale), leased from the pool.
5. Blur: xray by default. Keep a cached blurred backdrop per output and per render target, recomputed only when the backdrop layers' own damage tracker reports damage. Live blur is an opt-in framebuffer-effect element that samples only inside its rect with clamp-to-edge, so no damage expansion is needed. Composite the blurred result through the window's rounded-rect or ext-background-effect region mask.
6. Vulkan blur: fragment passes with dynamic rendering. The first downsample reads the FP16 blend image directly (transition it to SHADER_READ; no copy). Mips 1..N live in one image with N mip levels; upsample back through the same levels, with a barrier per level. Use B10G11R11_UFLOAT where supported, else RGBA16F. Keep compute as a later optimisation only.
7. Memory: one `GpuImagePool` owns all effect intermediates. It quantizes sizes (64px like your patch, coarser above 1024), keys by (w, h, format, usage, mips), hands out RAII leases, evicts with LRU after an idle period (e.g. 2 s or 120 frames), trims to a global budget (min(config, a fraction of the VK_EXT_memory_budget heap budget)), and destroys through a timeline-point deferred queue. Byte counters are exported via IPC and a debug overlay.
8. Animations: pure `value_at(t)` curves (analytic spring, cubic-bezier, linear), sampled at each output's target presentation time through an injected `FrameClock`. Retarget from the current value and velocity. Wiggle is the one integrated model: fixed 1/240 s substeps, capped step count, advanced once per tick to the latest target time.
9. Decorations: a pure `DecorationLayout` (from a `DecorationPolicy` trait, which the future plugin boundary will implement) renders as SDF rounded rect, border, analytic erf shadow, and cached per-scale text and icon textures. Hit-testing uses the same layout, so tests need no GPU.
Build the milestones in this order: anim and clock (pure), identity/affine/clip elements, pool, xray blur, live blur, close snapshot and open/close animations, wiggle, custom shaders.

## Verified facts

- Wayfire transformers each own an offscreen 'inner_content' auxiliary buffer; children are rendered into it unless the single child can be converted zero-copy to a texture  
  根拠: ~/git/wayfire-github/src/api/wayfire/view-transform.hpp:57, :91-142 (zero_copy_texture / get_texture) (as of wayfire master 4ffa601 (2026-05-11))
- Wayfire auxiliary buffers are allocated via wlr_allocator_create_buffer (GBM/dmabuf) and are freed and reallocated whenever the requested size changes  
  根拠: ~/git/wayfire-github/src/render.cpp:233-270 (allocate: if size==same return; free(); wlr_allocator_create_buffer) (as of 2026-05-11)
- Wayfire blur expands the whole frame's damage by the blur padding at render_pass_begin, re-renders a padded ring, and restores it from 'saved_pixels'. Upstream allocates a full output-sized saved_pixels buffer per concurrently active blur node, held in a std::list pool that never shrinks  
  根拠: ~/git/wayfire-github/plugins/blur/blur.cpp:63-90 (pool with 'taken' flag), :134-177 (padding, saved region, pixels.allocate(target.get_size())), :273-283 (damage.expand_edges(padding)) (as of 2026-05-11)
- The user's local Wayfire patch quantizes saved-pixel and blur-source boxes to a 64px grid, plans Kawase passes so each buffer index always has one size (so no realloc from ping-pong), and fixes a leak in auxilliary_buffer_t move-assignment that did not free the previous buffer  
  根拠: git -C ~/git/wayfire diff (blur.cpp storage_box + saved_pixels_quantum=64; kawase.cpp plan_kawase_passes; src/render.cpp operator= now calls free()); ~/git/wayfire/plugins/blur/blur-passes.hpp:57 (plan_kawase_passes), :130 (quantize_axis) (as of 2026-09-28 working tree)
- The Wayfire wobbly model is the Compiz 4x4 spring grid (GRID_WIDTH/HEIGHT=4) with explicit Euler steps of fixed 15 ms, accumulated from wall-clock deltas (wf::get_current_time). It is rendered as a bicubic-Bezier-patch mesh with x_cells*y_cells*2 triangles  
  根拠: ~/git/wayfire-github/plugins/wobbly/wobbly.c:40-43, :338-371 (modelStep, time/15.0f), :550-590 (bezierPatchEvaluate mesh); wobbly.cpp:701 (get_current_time), :986-1057 (as of 2026-05-11)
- Wayfire upstream now has Vulkan effect hooks (custom_vulkan_subpass, WF_HAS_VULKANFX); wobbly has a Vulkan pipeline that reuses vertex buffers when not in flight  
  根拠: ~/git/wayfire-github/plugins/wobbly/wobbly.cpp:895-1057; src/api/wayfire/vulkan.hpp (as of 2026-05-11)
- Smithay master has a framebuffer-effect API: Element::is_framebuffer_effect() and RenderElement::capture_framebuffer(frame, src, dst, cache), and draw() receives a cache: Option<&UserDataMap>  
  根拠: scratchpad/repos/smithay-upstream/src/backend/renderer/element/mod.rs:556-605; commits 53075c72, 70626053, 667dcf2f, c54e4769 (2026-02-24), 432cefa3 (2026-03-09) (as of smithay master 928d4a9 (2026-09-25))
- The framebuffer-effect API is NOT in the smithay 0.7.0 crates.io release; it is present in the user's 2026-05-22 clone and upstream master  
  根拠: grep is_framebuffer_effect: no match in ~/.cargo/registry/src/*/smithay-0.7.0/src; match in ~/git/smithay/src/backend/renderer/damage/mod.rs:134 (as of 2026-09-28)
- The Smithay damage tracker re-captures a framebuffer effect and damages the ENTIRE element rectangle if any damage below it overlaps it, and removes opaque regions above it. Duplicated effect IDs force recapture every frame. Effect caches are per damage tracker, keyed by element Id, and pruned when the element disappears  
  根拠: smithay-upstream/src/backend/renderer/damage/mod.rs:185, :606-615, :690-735, :827-829, :930-950 (as of 2026-09-25)
- DrmCompositor never assigns framebuffer-effect elements to planes  
  根拠: smithay-upstream/src/backend/drm/compositor/mod.rs:2845-2847 (as of 2026-09-25)
- Smithay ships an ext-background-effect-v1 handler (smithay::wayland::background_effect); the protocol is in wayland-protocols staging with a single 'blur' capability  
  根拠: smithay-upstream/src/wayland/background_effect/; scratchpad/repos/wayland-protocols/staging/ext-background-effect/ext-background-effect-v1.xml (as of 2026-09)
- Smithay has no Vulkan renderer: src/backend/vulkan only covers instance/physical device. Renderers are GLES, Glow, Pixman, multigpu, plus a DummyRenderer for tests  
  根拠: ls smithay-upstream/src/backend/renderer/ and src/backend/vulkan/{inner,mod,phd,version}.rs; renderer/test.rs:37 (as of 2026-09-25)
- The Smithay Frame trait only offers clear, draw_solid, render_texture_from_to, transformation, wait and finish. Custom shaders and meshes must go through a renderer-specific frame type (niri uses GlesFrame and GlesTexProgram directly)  
  根拠: smithay-upstream/src/backend/renderer/mod.rs:270-365; niri/src/render_helpers/framebuffer_effect.rs:152-437 (as of 2026-09-25)
- niri 26.04 (April 2026) added blur with ext-background-effect support. Xray blur (blur the backdrop once, reuse) is the default and cheap; non-xray blur reads the framebuffer mid-frame  
  根拠: https://github.com/niri-wm/niri/releases/tag/v26.04 ; https://niri-wm.github.io/niri/Window-Effects.html ; niri/src/render_helpers/{xray.rs,framebuffer_effect.rs,effect_buffer.rs,background_effect.rs} (as of niri 1f03391 (2026-09-25))
- niri keeps xray effect buffers per render target to avoid rerender thrash while screencasting. It re-blurs only when the offscreen damage tracker reports damage, and uses 8-bit Abgr8888 intermediates  
  根拠: niri/src/render_helpers/xray.rs:25-30; effect_buffer.rs:120-325 (blurred=None on damage); blur.rs prepare_textures (Fourcc::Abgr8888) (as of 2026-09-25)
- niri's framebuffer blur sizes its textures from element geometry × scale instead of the per-frame dst size, to avoid reallocating every frame during zoom. It clamps dst to the framebuffer for clamp-to-edge behaviour  
  根拠: niri/src/render_helpers/framebuffer_effect.rs capture_framebuffer (comments on dst.size shrinking causing realloc each frame) (as of 2026-09-25)
- cosmic-comp also implements blur as a Smithay framebuffer effect (Kawase down/upsample shaders) with ext-background-effect  
  根拠: scratchpad/repos/cosmic-comp/src/backend/render/wayland/blur_effect.rs:34-35, :363-432; src/wayland/handlers/background_effect.rs (as of cosmic-comp 9f746ea (2026-09-25))
- The niri animation clock is frozen at the output's predicted next presentation time for each redraw. Springs are analytic (libadwaita-derived), and animations support restart with initial velocity, a clock rate and complete-instantly  
  根拠: niri/src/niri.rs:4749-4752; src/frame_clock.rs:56-; src/animation/clock.rs; src/animation/spring.rs:40-60; src/animation/mod.rs:111 (restarted) (as of 2026-09-25)
- niri supports user GLSL custom shaders for open, close and resize animations, with a fixed prelude interface and fallback to the previous or default shader on compile failure  
  根拠: niri/docs/wiki/Configuration:-Animations.md:182-191; src/render_helpers/shaders/open_prelude.frag (as of 2026-09-25)
- The niri shadow shader uses Evan Wallace's closed-form fast rounded-rectangle shadow (erf approximation), so there is no blur pass  
  根拠: niri/src/render_helpers/shaders/shadow.frag:23-40; https://madebyevan.com/shaders/fast-rounded-rectangle-shadows/ (as of 2026-09-25)
- Hyprland caches a per-monitor precomputed blur framebuffer (m_blurFB). It is re-rendered only when m_blurFBDirty and new_optimizations are set; xray windows reuse it instead of live blur  
  根拠: https://raw.githubusercontent.com/hyprwm/Hyprland/main/src/render/Renderer.cpp (preBlurQueued, m_blurFBDirty), src/render/OpenGL.cpp (usePrecomputedBlur = data.xray && !blurProviderRequiresLiveBlur()); https://github.com/hyprwm/Hyprland/issues/6774 (as of fetched 2026-09-28 (summarised by fetch tool, not line-verified))
- Jay (a Rust Vulkan compositor) composites into an FP16 (ABGR16161616F) 'blend buffer', cached by size behind Weak references, then runs an output pass with the inverse EOTF. It uses gpu-alloc and ash and commits precompiled SPIR-V  
  根拠: scratchpad/repos/jay/src/gfx_apis/vulkan/blend_buffer.rs:27-60; format.rs:100-108; renderer.rs:204; Cargo.toml:61-63; shaders_bin/ (as of jay cc66acd (2026-09-28))
- The user's A770 on Mesa 26.2.3 exposes Vulkan 1.4, VK_EXT_memory_budget, VK_KHR_dynamic_rendering, timeline semaphores, VK_EXT_descriptor_buffer, VK_KHR_push_descriptor and VK_EXT_graphics_pipeline_library. B10G11R11_UFLOAT_PACK32 supports COLOR_ATTACHMENT with linear filtering. No lavapipe ICD is installed  
  根拠: local `vulkaninfo` and `vulkaninfo --show-formats`; /usr/share/vulkan/icd.d contains intel, intel_hasvk, nvidia, radeon only (as of 2026-09-28)
- Dual Kawase ('dual filtering') originates from Bjørge's SIGGRAPH 2015 'Bandwidth-Efficient Rendering'  
  根拠: https://community.arm.com/cfs-file/__key/communityserver-blogs-components-weblogfiles/00-00-00-20-66/siggraph2015_2D00_mmg_2D00_marius_2D00_notes.pdf

## Smithay status

### Provided

- RenderElement/Element traits generic over Renderer; OutputDamageTracker (element-ID based damage, opaque regions, buffer age)
- Framebuffer-effect API (is_framebuffer_effect / capture_framebuffer / per-tracker UserDataMap cache, pruned when the element leaves). Master only, after 0.7.0
- DrmCompositor plane assignment (overlay/primary/cursor) that automatically excludes framebuffer effects; Kind::ScanoutCandidate hints
- Element combinators: RescaleRenderElement, CropRenderElement, RelocateRenderElement, plus TextureRenderElement, SolidColorRenderElement and MemoryRenderBuffer
- ext-background-effect-v1 handler (wayland/background_effect), alpha_modifier, presentation-time, commit_timing, fifo, fractional_scale, viewporter, xdg-decoration and KDE decoration handlers
- DummyRenderer (renderer/test.rs) for renderer-free element and damage tests

### Missing / partial

- No Vulkan renderer (the vulkan module covers only instance and physical-device selection), so every effect primitive must be written for kokeWM's own renderer
- The Frame trait has no custom-shader, mesh, SDF or blur primitives; effects must be RenderElement<KokeVk> impls that use a renderer-specific frame API
- Only one framebuffer-effect policy exists: full-rect recapture when anything below changes. There is no partial or padded re-blur and no 'sample margin' concept
- Effect caches live per damage tracker with no global memory budget. A screencast tracker duplicates every blur cache
- No animation framework, clock abstraction or frame-time prediction (niri's are app-level); no wobbly model
- No colour-management protocol module in src/wayland (relevant to HDR effects; covered by another researcher)

### Likely patches needed

- Probably none are needed for effects if kokeWM tracks Smithay git master (the framebuffer-effect API is unreleased). Pin a commit rather than fork at first
- Optional: make the framebuffer-effect capture policy pluggable, for example a callback deciding whether below-damage requires recapture (xray layers could skip it)
- Optional: a hook or eviction callback for the per-tracker effects_cache, so pooled leases stored there count toward the global budget and can be trimmed
- Helpers such as smithay::desktop render_elements are generic over R: Renderer + ImportAll + ImportMem, so the Vulkan renderer must implement those traits (renderer foundation's job, not a patch)

## Prior art

### Wayfire (upstream + user's blur patch)
- Approach: Scene graph with a chain of transformer nodes, each rendering its children into its own auxiliary buffer. Blur is a transformer: it expands global damage by the blur radius, re-renders a padded ring, then restores the ring from saved pixels. Aux buffers are wlr_allocator dmabufs. Wobbly is a Compiz spring model drawn as a mesh. Vulkan subpass hooks now exist upstream.
- Lessons: (1) One offscreen per transformer multiplies memory; fold affine transforms into draw parameters and allow at most one isolation buffer per window. (2) Never use dmabufs for internal intermediates; resize means GEM free/alloc churn that drivers reclaim lazily. (3) Pools need both size quantization (your 64px grid) and eviction; a 'taken' flag list that never shrinks keeps peak memory forever. (4) Plan multi-pass algorithms so each buffer has a fixed size. (5) Global damage expansion for blur costs every frame even when nothing blurred is damaged. (6) Wall-clock timing in effects (get_current_time) instead of presentation time causes judder under VRR and on multiple outputs. (7) RAII moves must release old resources (your operator= fix); in Rust Drop gives this for free, but GPU objects still need deferred destruction.

### niri (26.04+)
- Approach: Effects are Smithay RenderElements. Blur is either xray (a cached blurred backdrop via EffectBuffer with its own damage tracker, re-blurred on damage) or non-xray (a FramebufferEffect using capture_framebuffer). Rounded corners via a per-surface clip shader, analytic shadows, OffscreenBuffer for open animations, snapshots for close and resize, user GLSL custom shaders with prelude and epilogue. The animation clock is frozen at the target presentation time; springs are analytic.
- Lessons: Closest template for kokeWM's architecture. Copy the xray-by-default policy, the per-render-target caches, the size-from-geometry trick that avoids per-frame reallocation, the clock design, and the custom-shader fallback. Do not copy the 8-bit Abgr8888 intermediates (HDR) or the GLES-specific code paths.

### cosmic-comp
- Approach: Kawase blur as a Smithay framebuffer effect driven by ext-background-effect regions.
- Lessons: Confirms the Smithay framebuffer-effect API is the shared, maintained path; there is no need to invent a damage scheme for blur.

### Hyprland
- Approach: Per-monitor precomputed blur framebuffer (blur of background layers), recomputed only when dirty (new_optimizations). 'xray' windows sample it; other windows need live blur.
- Lessons: Most blur cost can be eliminated with a cached backdrop. Live blur of stacked windows should be opt-in per window or layer.

### Jay
- Approach: Own Vulkan renderer (ash + gpu-alloc) compositing into an FP16 blend buffer cached by size with Weak references, then an output pass with the inverse EOTF. Shaders are precompiled SPIR-V checked into the repo.
- Lessons: Validates the linear FP16 plus output-pass architecture on Vulkan and the Weak-keyed image cache. The build-time SPIR-V approach avoids a runtime shaderc dependency for built-in shaders.

### Compiz wobbly / libadwaita springs
- Approach: Mass-spring grid integrated with a fixed timestep, surface evaluated as a bicubic Bezier patch; libadwaita's closed-form damped-harmonic spring for UI animations.
- Lessons: A fixed timestep makes physics deterministic given the same time sequence. Closed-form springs make ordinary animations pure functions of time, so they are trivially testable and safe to sample per output.

## Options

### A. Port Wayfire's scene graph (nodes + render instances + transformer chain) (effort XL, risk high)
Recreate Wayfire's node tree in Rust, with transformer nodes that render children offscreen, blur as a transformer with saved-pixels damage handling, and plugins manipulating nodes.

Pros:
- Familiar to the user
- Very expressive for plugins (arbitrary node insertion)
- Proven effect catalogue

Cons:
- Duplicates Smithay's element and damage machinery instead of using it
- The transformer-per-offscreen design is the root of the memory issues
- Saved-pixels blur is complex and needs output-sized buffers
- Hard to keep direct scanout reasoning local

### B. Smithay-native: VisualState data → element builder → effect RenderElements on the Vulkan renderer (recommended) (effort L, risk medium)
The WM and animation layer produce pure per-window VisualState values. An element builder maps them to Smithay RenderElements: plain surface elements when identity, parameterised surface draws for affine, opacity or clip, an isolation offscreen only when required, MeshElement for wiggle, and BackdropBlurElement as a framebuffer effect or xray sample. OutputDamageTracker and DrmCompositor do damage and planes. Effect GPU work goes through an EffectFrame extension trait implemented by the Vulkan frame.

Pros:
- Reuses the maintained Smithay damage and plane logic, including the new framebuffer-effect API
- Effects are data, so the future plugin boundary (C#) is a protocol over VisualState and DecorationLayout, not over GPU objects, which serves stability
- Direct scanout falls out naturally
- Pure modules (animation, wobble, blur plan, pool policy) are unit-testable without a GPU

Cons:
- Tied to Smithay's damage-tracker policies (full-rect recapture for live blur)
- Needs Smithay git master (API not in 0.7.0)
- capture_framebuffer mid-frame forces the Vulkan frame to split dynamic rendering (end, barrier, blur, resume)

### C. Own render graph inside the Vulkan renderer, bypassing OutputDamageTracker (Jay-style) (effort XL, risk high)
Keep Smithay for protocols only; the renderer builds a frame graph (passes, resources, barriers) from a kokeWM scene, with custom damage including partial padded re-blur.

Pros:
- Full control of barriers, pass merging, partial re-blur and aliasing of transient images
- Can schedule blur work optimally (e.g. async compute)

Cons:
- Reimplements damage tracking, plane assignment and scanout heuristics
- Much more code before the first pixel
- Diverges from niri and cosmic-comp prior art

### Blur sub-option B1: xray only (effort S, risk low)
Blur only wallpaper and bottom or background layers, cached; windows and panels sample the cached texture in screen space.

Pros:
- Almost free per frame
- Nothing below forces re-blur except wallpaper change
- Trivial damage

Cons:
- Windows behind a translucent window are not seen through the blur

### Blur sub-option B2: xray default + live framebuffer-effect blur opt-in (recommended) (effort M, risk low)
Per window or layer rule chooses xray or live. Live blur uses capture_framebuffer with in-rect sampling and clamp-to-edge; the result is cached per (element, tracker) and recomputed only on below-damage.

Pros:
- Wayfire-like 'true' blur where wanted
- Bounded cost
- No blur damage expansion or saved-pixels

Cons:
- Live blur re-blurs the whole rect when anything below changes (e.g. a video behind a translucent terminal)
- No bleed from content just outside the rect

### Blur sub-option B3: Wayfire-style padded partial re-blur (effort L, risk high)
Expand damage by the radius, re-blur only the damaged sub-rect, and restore the ring from saved pixels.

Pros:
- Minimal pixels blurred for small damage

Cons:
- Needs extra buffers and complex correctness
- Conflicts with Smithay's tracker policy (needs a patch)
- Is exactly where your memory bugs came from

## Protocols and interfaces

- P0 xdg-decoration-unstable-v1 (request SSD for custom decorations): Smithay supported (wayland/shell/xdg/decoration.rs)
- P0 wp-presentation-time (feedback for frame clock prediction): Smithay supported (wayland/presentation)
- P0 wp-fractional-scale-v1 + wp-viewporter (per-output scale; effect buffers sized per output scale): Smithay supported
- P0 wlr-layer-shell (taskbar and panels that request blur; xray backdrop = background/bottom layers): Smithay supported (wayland/shell/wlr_layer)
- P1 ext-background-effect-v1 (clients and shell request blur regions; capability 'blur'): Smithay supported (wayland/background_effect); protocol in wayland-protocols staging
- P1 wp-commit-timing-v1 / wp-fifo-v1 (client pacing, interacts with animations and VRR): Smithay supported
- P1 KDE org_kde_kwin_server_decoration (older Qt apps' SSD negotiation): Smithay supported (wayland/shell/kde/decoration.rs)
- P2 wp-alpha-modifier-v1 (client-driven opacity composes with VisualState alpha): Smithay supported
- P2 xdg-toplevel-icon-v1 (icons in decorations and taskbar): Smithay supported (xdg_toplevel_icon.rs)
- Vulkan P0: dynamic rendering (core 1.3), timeline semaphores (core 1.2), R16G16B16A16_SFLOAT colour attachment + blend: all present on the A770, Mesa 26.2.3 (vulkaninfo)
- Vulkan P0: VK_EXT_memory_budget for the pool budget: present on the A770
- Vulkan P1: B10G11R11_UFLOAT_PACK32 as a colour attachment for the blur chain: supported on the A770 (query at runtime, fall back to RGBA16F)
- Vulkan P1: VK_KHR_push_descriptor or VK_EXT_descriptor_buffer for cheap per-draw texture binding: present
- Vulkan P2: VK_EXT_graphics_pipeline_library for fast linking of user custom-shader pipelines without hitches: present
- Smithay API P0: Element::is_framebuffer_effect + RenderElement::capture_framebuffer (git master after 0.7.0)

## Design sketch

Layering (dependencies flow downward only):

app (kokeWM bin, anyhow)
 ├─ wm/            policy: floating layout, rules → decides targets (geometry, minimized, …)
 ├─ anim/          PURE: clock + curves + AnimatedValue<T>   (no smithay, no vulkan)
 ├─ wobble/        PURE: spring-grid model, fixed-step integrator → [Vec2; 16] control points
 ├─ visual/        PURE data: VisualState, RoundedRect, Affine2, Backdrop, DecorationLayout
 ├─ effects/       smithay elements for KokeVk: builder + element types (thiserror)
 └─ render_vk/     Vulkan renderer (other researcher) + gpu_pool + blur + pipelines

// ---- anim (pure) ----
pub trait FrameClock { fn target_time(&self) -> Duration; }   // injected; tests use ManualClock
pub trait Curve { fn value_at(&self, t: Duration) -> f64; fn velocity_at(&self, t: Duration) -> f64; fn end(&self) -> Duration; }
pub struct Spring { from: f64, to: f64, v0: f64, params: SpringParams, start: Duration }   // closed form
pub struct Ease { from: f64, to: f64, start: Duration, dur: Duration, bezier: CubicBezier }
pub struct Animated<T: Lerp> { anim: AnimKind, from: T, to: T }
impl<T: Lerp> Animated<T> {
    pub fn sample(&self, t: Duration) -> T;               // pure, per-output time OK
    pub fn retarget(&mut self, to: T, t: Duration);       // keeps value+velocity continuous
    pub fn is_done(&self, t: Duration) -> bool;
}

// ---- wobble (pure) ----
pub struct WobbleModel { objs: [Obj; 16], springs: ..., acc: Duration, last: Duration }
impl WobbleModel {
    pub fn grab(&mut self, p: Vec2); pub fn drag_to(&mut self, p: Vec2); pub fn release(&mut self);
    pub fn advance_to(&mut self, t: Duration);            // fixed 1/240s substeps, max N per call
    pub fn control_points(&self) -> [Vec2; 16];           // fed to the vertex shader
    pub fn bounds(&self) -> Rect; pub fn is_settled(&self) -> bool;
}

// ---- visual (pure data, also the future plugin wire format) ----
pub struct VisualState {
    pub transform: Affine2, pub opacity: f32,
    pub clip: Option<RoundedRect>,            // SDF clip, radius per corner
    pub deform: Option<Deform>,               // Deform::BezierPatch([Vec2;16])
    pub shader: Option<ShaderId>,             // niri-style user shader + uniforms(progress…)
    pub backdrop: Option<Backdrop>,           // Backdrop{ mode: Xray|Live, region, saturation, noise }
    pub shadow: Option<Shadow>,
}
impl VisualState { pub fn is_identity(&self) -> bool; }

// ---- effects (Smithay-facing) ----
pub(crate) enum KokeElement {                 // smithay render_elements! enum
    Surface(WaylandSurfaceRenderElement<KokeVk>),       // identity → scanout candidate
    Quad(ParamSurfaceElement),                          // affine/alpha/clip params, no offscreen
    Isolated(IsolatedWindowElement),                    // leased offscreen + optional shader/mesh
    Mesh(MeshElement),                                  // wiggle: static index grid + control pts
    Backdrop(BackdropElement),                          // is_framebuffer_effect()=Live; Xray samples cache
    Shadow(ShadowElement), Decoration(DecorationElement),
}
pub trait ElementBuilder { fn build(&mut self, w: &WindowRenderInput, vs: &VisualState, out: &OutputCtx, push: &mut dyn FnMut(KokeElement)); }
// Rules: vs.is_identity() → Surface; affine/clip → Quad; deform/shader/group-alpha → Isolated or Mesh.

// ---- render_vk extension used by effect elements ----
pub trait EffectFrame {                        // implemented by KokeVk's Frame
    fn draw_quad(&mut self, tex: &VkTex, p: &QuadParams, damage: &[Rect]) -> Result<(), VkError>;
    fn draw_patch(&mut self, tex: &VkTex, ctrl: &[Vec2;16], p: &QuadParams, damage: &[Rect]) -> Result<(), VkError>;
    fn draw_sdf(&mut self, p: &SdfParams, damage: &[Rect]) -> Result<(), VkError>;   // decor, border, erf shadow
    fn blur_backdrop(&mut self, src: Rect, plan: &BlurPlan) -> Result<Lease<VkImage>, VkError>; // splits rendering, reads blend img
    fn run_custom(&mut self, id: ShaderId, tex: &VkTex, u: &Uniforms, damage: &[Rect]) -> Result<(), VkError>;
}

// ---- gpu_pool (render_vk internal, policy unit-tested with a fake allocator) ----
pub(crate) trait ImageAllocator { fn alloc(&mut self, k: &ImageKey) -> Result<RawImage, AllocError>; fn free(&mut self, i: RawImage); }
pub(crate) struct ImageKey { w: u32, h: u32, fmt: Format, usage: Usage, mips: u8 }   // w,h quantized
pub(crate) struct GpuImagePool<A: ImageAllocator> { free: HashMap<ImageKey, Vec<Idle>>, budget: Budget, graveyard: VecDeque<(TimelinePoint, RawImage)>, stats: PoolStats }
impl<A> GpuImagePool<A> {
    pub fn lease(&mut self, want: Size, fmt, usage, mips) -> Result<Lease, PoolError>;   // quantize+reuse
    pub fn end_frame(&mut self, now_frame: u64, completed: TimelinePoint);             // evict idle/over-budget, reap graveyard
    pub fn stats(&self) -> PoolStats;                                                  // bytes by category → IPC
}
// Lease: Drop returns the image to the pool tagged with the frame's timeline point (never frees immediately).

// ---- blur plan (pure) ----
pub(crate) struct BlurPlan { base: Size, levels: u8, offset: f32, passes: Vec<Pass> } // Pass{src_level,dst_level,size}
pub(crate) fn plan_dual_kawase(src: Size, radius_px: f32) -> BlurPlan;  // chooses levels from radius; 1 image, N mips

// Per-frame data flow for one output:
// frame clock → target t → anim.sample(t), wobble.advance_to(t) → VisualState per window
// → ElementBuilder → Vec<KokeElement> → DrmCompositor::render_frame (planes; effects composited)
//   → OutputDamageTracker: for Backdrop(Live) elements with below-damage → capture_framebuffer → EffectFrame::blur_backdrop
// → FP16 blend image → output-encode pass (inverse EOTF / tonemap) → scanout buffer
// → presentation feedback → frame clock → pool.end_frame(...)

## Pitfalls

- capture_framebuffer runs mid-frame. On Vulkan the frame must end dynamic rendering, transition the blend image to sampled, run the blur passes, and resume with LOAD_OP_LOAD. The Vulkan-foundation design must support splitting a Frame's rendering (coordinate with that researcher).
- Smithay effect caches are per damage tracker. A screencast or image-copy tracker re-blurs and holds a second set of buffers. Count those leases in the global budget, or make full-output capture copy the composited output instead of re-rendering.
- Duplicate element Ids for framebuffer effects force recapture every frame (damage/mod.rs:606-615). Namespace Ids per output and target (Smithay has Id namespacing, commit 228b74ee).
- Live blur re-blurs the whole element rect whenever anything below changes, for example a video behind a translucent terminal. That is acceptable on an A770, but keep the blur at half resolution from the first pass and default to xray.
- Blur clamp-to-edge inside the rect gives slightly different edges from Wayfire, where content outside the window bleeds in. This is a deliberate trade for having no damage expansion.
- Per-frame size jitter from fractional scale rounding, zoom or damage-driven boxes causes a reallocation every frame (as in the niri overview comment and your Wayfire patch). Size buffers from geometry × scale and quantize.
- The FP16 memory cost is large: a 3840×2160 RGBA16F isolation image is about 66 MB. Never isolate by default; prefer sampling client textures directly (zero-copy) and B10G11R11 for the blur chain.
- Dropping a VkImage in Rust Drop while a command buffer still uses it is use-after-free. All GPU frees must go through a timeline-point graveyard; niri's is_unique_reference recreate paths show the same hazard in GL.
- Direct scanout silently disappears if the builder emits shader elements for identity states (e.g. clip radius 0, alpha 1.0 after an animation ends). Test is_identity() → plain Surface element.
- Rounded-corner clipping of client surfaces disables planes for those surfaces. Turn the clip off for fullscreen or maximized windows.
- Bezier animations carry no velocity. Interrupted move or resize animations look wrong unless springs are used or the bezier derivative seeds the new curve.
- Sampling animations with wall-clock now() instead of the target presentation time gives judder with VRR and with outputs of different refresh rates (Wayfire wobbly uses get_current_time).
- The wobble integrator needs a capped substep count (spiral of death after suspend or long stalls) and a re-init on client resize (Wayfire wobbly_resize).
- Close animations need the last buffers kept alive (or snapshotted) before the client destroys the surface, including subsurfaces and popups. Prefer holding the imported textures (zero copy) and fall back to an isolation snapshot.
- Linear-light blending makes fades and shadows look different from Wayfire's sRGB-space GL blending. Tune shadow and opacity curves perceptually, or expose a 'perceptual alpha' option.
- User custom shaders: compile off the render path (naga or shaderc to SPIR-V, graphics-pipeline-library or pipeline cache), validate them, and fall back to the default on error, as niri does. Never let a shader compile block a frame.
- Wiggle and blur together: while a window is deformed, the backdrop should be masked by the mesh (draw the mesh sampling the blurred backdrop in screen space) or blur should be disabled during the wobble. Otherwise a rectangular blurred halo appears.

## Test strategy

1. Pure unit tests (no GPU, TDD-first). anim: golden values of Spring and Ease at fixed times; retarget continuity (|value_before - value_after| < eps and continuous velocity); is_done monotonic; property tests (proptest) that every curve reaches `to` exactly at or after end(). wobble: a fixed input sequence gives identical control points, so results are deterministic; settles within N seconds for default params; the substep cap holds for huge dt. blur plan: every pass reads a level different from the one it writes, each level has a fixed size, levels are chosen monotonically in radius; port your plan_kawase_passes and quantize_axis tests. pool policy with a FakeAllocator: reuse after quantization, eviction after idle frames, budget enforcement, graveyard frees only after the completed timeline point, and stats return to zero after all leases drop. visual: is_identity edge cases. decoration: layout hit-testing.
2. Element-builder tests with Smithay's DummyRenderer or a fake EffectFrame: identity state produces a Surface element with Kind::ScanoutCandidate; affine never produces Isolated; damage of a moving element covers the union of old and new bounding boxes (run OutputDamageTracker with the dummy renderer).
3. GPU golden-image tests: headless KokeVk renders fixed scenes (blur of a checkerboard, SDF rounded rect and shadow, wobble patch with fixed control points) into FP16 images, read back and compared against reference PNG/EXR files with a tolerance. Run them on the A770 locally, and on lavapipe in CI. Lavapipe is not installed today, so the user needs to add vulkan-swrast. Enable validation layers and synchronization validation in these tests.
4. Memory soak tests (the 'no leaks' requirement): a headless compositor with ManualClock that scripts 10k open/close/move/blur toggles and output-scale changes, then asserts pool bytes and allocator block counts return to baseline, with no validation-layer object leaks at device destroy. Track VkDeviceMemory count via the allocator's stats. Also run a long real-session test with the debug overlay's byte counters watched.
5. Timing tests: a FrameClock fake with 60/144 Hz and VRR sequences checks that animation sampling uses the target time and that outputs at different rates sample consistent values.

## Open questions for user

- Blur semantics: is 'xray' (see-through to the wallpaper only, cheap) acceptable as the default, with true live blur of windows underneath opt-in per window rule? Or do you want Wayfire-style live blur everywhere?
- Blending looks different in linear light (fades and shadows) from Wayfire's sRGB-space GL. Is that acceptable, or should shaders offer a perceptual-alpha mode for a Wayfire-identical look?
- Wiggle scope: only while dragging windows, or also on open, maximize and snap as Wayfire does? Should blur be masked by the wobbling mesh or simply suspended during the wobble?
- Is depending on Smithay git master acceptable (the framebuffer-effect API is not in 0.7.0)? Should we pin a commit and delay the fork until a real patch is needed?
- Do you want user-authored custom animation shaders (niri-style GLSL snippets compiled at runtime) in an early milestone, or only built-in effects at first?
- What GPU memory budget should effect intermediates target (for example 256–512 MB cap, idle trim after 2 s)?
- May I ask you to install lavapipe (vulkan-swrast) so GPU golden tests can also run without the A770?
- Decorations: always request SSD via xdg-decoration? For GTK/libadwaita CSD windows, should the compositor still apply its own rounded clip and shadow?
