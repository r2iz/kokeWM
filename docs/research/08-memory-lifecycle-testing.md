# Guaranteeing "no memory leaks" (CPU heap, GPU memory, fds) in kokeWM, a long-running Rust/Smithay compositor, plus a TDD-friendly test strategy and module boundaries

確信度: **high**

## Executive summary

No tool can prove that a compositor never leaks. What we can do is design so that every resource has exactly one owner, and give that owner a counter that tests can read. Then "no leaks" becomes something tests check: after N open/close/resize/hotplug cycles, all counters return to baseline, and every pool stays under its budget.

Real leak reports from the past 12 months show where leaks actually happen. None of them are plain Rust heap leaks. They come from:
- strong handles held in protocol objects or user data (Smithay #1929 added WeakWindow for this);
- per-surface, per-output or per-client maps without eviction (cosmic-comp #2485, #2500);
- renderer caches that are only drained when a frame is rendered (Smithay #2139, #2178/#2180, niri #3910/#4461);
- error paths in GPU code (Smithay #2080);
- size churn in effect buffers (your own Wayfire blur patch).

So kokeWM should rest on these rules:
- One registry owns each object; everything else refers to it by generational ID or Weak. No strong window or surface handles go into Smithay's UserDataMap, which is append-only.
- Every GPU object goes through an RAII handle into a deferred-destroy queue. The queue is drained by GPU completion (a timeline semaphore or sync_file event source), not by the render loop, so idle or DPMS-off outputs still free memory.
- Every effect buffer comes from a pool that rounds sizes up to a grid, evicts entries by age, has a global byte budget, and can be trimmed.
- calloop sources are wrapped in RAII guards, because RegistrationToken is a plain Copy value.
- Frame callbacks and buffer releases are tied to actual presentation.

For testing, the most useful prior art is jay: 96 in-process integration tests, each running the full compositor on a TestBackend with a CPU test renderer and exact-match QOI screenshots, plus an optional rc_tracking allocator that reports leaked protocol objects per client. niri adds a ManualClock-style `complete_instantly` clock, 5280 insta snapshots and proptest op-sequence tests for layout.

Recommended test pyramid:
- L0: pure core logic with unit tests and proptest.
- L1: contract tests with fakes (fake GPU allocator, RecordingRenderer).
- L2: in-process headless integration over socketpair clients, with census assertions.
- L3: feature-gated real-Vulkan tests on the A770 (golden images with tolerance, the validation layer's object tracker, VK_EXT_device_memory_report).
- Then WLCS, and a nightly soak test that fails if memory keeps rising.

On this machine, the A770 is driven by i915. Its fdinfo exposes drm-total/resident-{system0,local0,stolen-local0}, which gives a zero-cost production GPU-memory census. Xe uses vram0/gtt/system names instead, so the parser must be driver-agnostic.

Leak-prone subsystems should run out of process where possible (xwayland-satellite, the portal, future plugins). This keeps their leaks and crashes from piling up in the compositor.

## Recommendation

Adopt B as the backbone from milestone 0, and apply D to everything that can live outside the compositor (xwayland-satellite, portal, plugins). Postpone C. If B's counters show a leak you cannot localize, add a cheap feature-gated variant: per-type live counters plus creation backtraces for survivors, not a pointer-scanning allocator.

Concrete rules:
1. Ownership. WindowRegistry, SurfaceRegistry, OutputRegistry and ClientRegistry each own their objects via slotmap and generational IDs. Protocol user data and caches store only IDs or Weak handles (wayland_server::Weak, WeakWindow). Never store a strong WlSurface or Window in UserDataMap.
2. Every map keyed by a client- or protocol-derived key needs a named eviction trigger: surface destroyed, client disconnected, output removed, or refresh() retain(alive). Handlers must be idempotent.
3. GPU. All Vulkan objects are RAII handles. On drop they go into a DeferredDestroy queue tagged with the last-use timeline value. The queue is drained by a calloop source that fires on timeline and sync_file completion, plus an idle timer that calls trim(). It is never drained only by rendering. Error paths must use scope guards.
4. Pools. Every intermediate buffer (blur, wobbly, decorations, shadows, capture staging) comes from one SizeClassPool. The pool rounds sizes up to a grid (the Wayfire 64px lesson), evicts entries after N idle frames or T seconds, enforces a global byte budget, and supports trim() on DPMS off, suspend, output removal and memory pressure (VK_EXT_memory_budget).
5. Presentation coupling. Inactive outputs get no frame callbacks. Superseded un-presented buffers are released immediately. Capture holds buffers only until its fence signals.
6. File descriptors are OwnedFd end to end. FFI (GBM, PipeWire) is converted at the boundary.
7. calloop sources are held by a SourceGuard that removes them on Drop.

Tests: ManualClock everywhere, a headless backend with virtual outputs at mixed scales, in-process socketpair clients, and a census assertion at the end of every L2 test. Use cargo-nextest (process per test) so global allocator and dhat state never cross tests. Keep real-GPU tests behind a `gpu-tests` feature and run them on the A770.

## Verified facts

- User's Wayfire blur patch: reallocating an auxiliary buffer drops a dmabuf and creates a new one, which drivers release lazily; per-pass/per-window/per-frame reallocation accumulates faster than the driver frees. Fix = plan passes so each buffer index always has one size, and quantize boxes to a 64px grid.  
  根拠: ~/git/wayfire/plugins/blur/blur-passes.hpp:8-14 (untracked file), ~/git/wayfire diff plugins/blur/blur-base.cpp (allocation_quantum_after_degrade = 64), plugins/blur/kawase.cpp (plan_kawase_passes) (as of 2026-09-28)
- Wayfire's blur saved-pixels pool is a std::list that grows to the concurrent high-water mark and never shrinks (acquire/release only toggle `taken`).  
  根拠: ~/git/wayfire/plugins/blur/blur.cpp:70-100 (as of 2026-09-28)
- The user's patch also fixes a genuine leak in auxilliary_buffer_t move-assignment (the old wlr_buffer was overwritten without free()).  
  根拠: ~/git/wayfire diff src/render.cpp (operator= now calls free()) (as of 2026-09-28)
- Smithay UserDataMap is append-only (AppendList); it has get/get_or_insert/insert_if_missing but no remove. Values live until the owning object's data is dropped.  
  根拠: smithay-upstream/src/utils/user_data.rs:110-190 (as of 2026-09-25 (commit 928d4a9b))
- wayland-server generated resource structs hold `data: Option<Arc<dyn Any + Send + Sync>>`, so every strong resource clone keeps its user data alive; wayland_server::Weak explicitly does not.  
  根拠: ~/.cargo/registry/src/*/wayland-scanner-0.31.11/src/server_gen.rs:85; wayland-server-0.31.13/src/lib.rs:273-283 (as of 2026-09-28)
- Smithay PR #1929 (merged 2026-02-12) added Window::downgrade()/WeakWindow because protocol handles holding strong Window kept WindowInner→WlSurface→SurfaceData→data_map→GPU textures alive (VRAM leak in cosmic-comp).  
  根拠: https://github.com/Smithay/smithay/pull/1929 ; smithay-upstream/src/desktop/wayland/window.rs:136-154 (as of 2026-09-28)
- Smithay PR #2080 (merged 2026-07-16) fixed five GPU leaks: a thread-affine UserData cache pinning GBM dmabufs (~56 MiB), a PBO leaked on ExportMem error paths, a MultiRenderer per-surface texture cache missing destruction cleanup, orphaned EGLImages on import failure, plus a stale SHM damage correctness bug.  
  根拠: https://github.com/Smithay/smithay/pull/2080 (as of 2026-09-28)
- Smithay added Renderer::invalidate_caches because cleanup_texture_cache only frees resources whose source buffers are already dropped; a renderer that draws rarely keeps imports pinned. MultiRenderer also never cleaned 'other' devices' import caches.  
  根拠: smithay-upstream git show 33d0e3ea, 2800e70e; CHANGELOG.md:229-236, 256-260; src/backend/renderer/mod.rs:436-462 (as of 2026-07-30)
- Smithay DrmCompositor calls renderer.cleanup_texture_cache() on no-damage and direct-scanout frames. Commit 79bbed5e (fixes #2178) stopped this from making EGL contexts current and waking suspended dGPUs.  
  根拠: smithay-upstream/src/backend/drm/compositor/mod.rs:2257,2351; git show 79bbed5e (as of 2026-09-20)
- GLES textures are not freed on drop: drop sends a CleanupResource over a channel, and the renderer destroys it later during cleanup. Freeing is therefore tied to renderer activity.  
  根拠: smithay-upstream/src/backend/renderer/gles/texture.rs:39,133-160 (as of 2026-09-25)
- Smithay RendererSurfaceState clears its per-context texture map on new buffer attach and resets on a surface destruction hook (before user data drop), so client surface textures follow the surface lifetime. Compositor-owned caches (blur, decorations, shadows) are not covered.  
  根拠: smithay-upstream/src/backend/renderer/utils/wayland.rs:48,180,345-352,394-409 (as of 2026-09-25)
- Smithay's allocator Swapchain has a fixed SLOT_CAP of 4 and exposes reset_buffers(); DrmCompositor exposes reset_buffers()/clear().  
  根拠: smithay-upstream/src/backend/allocator/swapchain.rs:17,234; src/backend/drm/compositor/mod.rs:2631,4085 (as of 2026-09-25)
- Smithay has since 0.7 added framebuffer-effect support (Element::is_framebuffer_effect, RenderElement::capture_framebuffer) for effects like background blur.  
  根拠: smithay-upstream/CHANGELOG.md:214-217; src/backend/renderer/element/mod.rs:595-597; PR #1910 (as of 2026-09-25)
- Smithay's PixmanRenderer has unit tests pinning cache retention vs invalidation using a memfd-backed stand-in Dmabuf, a pattern reusable for GPU-free cache tests.  
  根拠: smithay-upstream/src/backend/renderer/pixman/mod.rs:1337-1400 (as of 2026-09-25)
- Smithay ships DummyRenderer (a no-op Renderer for tests), test_clients and a WLCS integration (wlcs_anvil).  
  根拠: smithay-upstream/src/backend/renderer/test.rs:36; test_clients/src/bin/*; wlcs_anvil/Cargo.toml:16 (as of 2026-09-25)
- cosmic-comp PR #2500 lists ten leak sources. Among them: strong refs in minimized windows after disconnect, unbounded cursor frame cache, never-pruned pending activations (Wayland and X11), lock surfaces surviving output removal, postprocess textures after GPU unplug, an Output→ZoomState→IcedElement→Output Rc cycle, renderer caches held between draws, and an unjoined surface thread.  
  根拠: https://github.com/pop-os/cosmic-comp/pull/2500 (as of 2026-06-25 (open))
- cosmic-comp #2485: the toplevel-manager SetRectangle handler appended rectangles without removing old ones (~23k entries for 5 windows after 2-3 h), causing a gradual CPU rise. Fixed by making the operation idempotent.  
  根拠: https://github.com/pop-os/cosmic-comp/pull/2485 (as of 2026-06-18)
- cosmic-comp #2344 observed VRAM growth of 30-450 MiB/h and 99 syncobj fds after 36 h.  
  根拠: https://github.com/pop-os/cosmic-comp/issues/2344 (as of 2026-05-16)
- niri #3910/#4461: VRAM grows while monitors are powered off because redraw loops, frame-callback timers and animations keep running and clients keep submitting buffers that are never presented. The fix PR was closed unmerged.  
  根拠: https://github.com/niri-wm/niri/pull/3910 ; https://github.com/niri-wm/niri/issues/4461 (as of 2026-09)
- The same mechanism appeared in Hyprland: a blurred lock screen kept committing frames while DPMS was off, and buffers were only released after a render. Growth was about 130 MB/min on Intel Arc.  
  根拠: https://github.com/omacom/omarchy/issues/10612 (as of 2026-09)
- niri #2441: the shm buffer is not released when screencopy sends `ready` (still open).  
  根拠: https://github.com/niri-wm/niri/issues/2441 (as of 2026-09-28)
- Smithay #1928 replaced mem::forget in the image-copy Frame, which leaked buffer references, with a bool flag.  
  根拠: https://github.com/Smithay/smithay/pull/1928 (as of 2026-02-10)
- Smithay #2075/#2076: SimpleCrtcMapper leaked CRTC reservations for connectors that vanished (DP-MST dock unplug), eventually making new outputs unassignable.  
  根拠: smithay-upstream/CHANGELOG.md:240-245; https://github.com/Smithay/smithay/pull/2076 (as of 2026-07-13)
- calloop RegistrationToken is Copy (not RAII). A source stays registered until LoopHandle::remove/kill is called.  
  根拠: ~/.cargo/registry/src/*/calloop-0.14.4/src/loop_logic.rs:31-37,266-267 (as of calloop 0.14.4)
- jay has an in-process integration test suite: 96 test cases, each starting the full compositor with TestBackend and TestGfxApi, clients over a socketpair, parallel test threads, and exact-match QOI screenshot comparison.  
  根拠: repos/jay/src/it.rs:45-100; src/it/testrun.rs:39-60; src/it/test_client.rs:64-81; ls src/it/tests (96 entries) (as of 2026-09-16)
- jay has an optional `rc_tracking` feature: per-object Tracker<T> registered per client and removed on Drop, a tracing global allocator, and at compositor exit log_leaked() prints leaked objects per client with the allocation chain that references them. jay also has break_loops() on objects for cycle breaking when a client is destroyed.  
  根拠: repos/jay/src/leaks.rs:1-40,184-253; Cargo.toml:144-147; src/compositor.rs:194,216; src/client/objects.rs:41-50 (as of 2026-09)
- jay's Vulkan renderer uses gpu-alloc. Its buffer cache rounds up to a power of two, reuses the smallest fitting buffer and discards the smallest undersized one. Blend buffers are cached by exact size through Weak refs (freed when unused).  
  根拠: repos/jay/Cargo.toml:62-63; src/gfx_apis/vulkan/buffer_cache.rs:79-123; src/gfx_apis/vulkan/blend_buffer.rs:28-48 (as of 2026-09)
- niri tests use a Fixture with a headless backend, clients over UnixStream::pair, a clock with set_complete_instantly for animations, insta snapshots (5280 snapshot files) and proptest random op sequences over a LayoutElement trait with TestWindow (slow cases gated behind RUN_SLOW_TESTS).  
  根拠: repos/niri/src/tests/fixture.rs:1-120; src/animation/clock.rs:12-80; src/layout/mod.rs:131; src/layout/tests.rs:26-152,4026-4045; Cargo.toml:21,122 (as of 2026-09)
- niri has Tracy integration, including allocation profiling via tracy_client::ProfiledAllocator and smithay/tracy_gpu_profiling.  
  根拠: repos/niri/Cargo.toml:139-144; src/main.rs:36-39 (as of 2026-09)
- On the user's machine the A770 is bound to i915, and DRM fdinfo exposes drm-total/shared/active/resident/purgeable for system0, local0 and stolen-local0 plus engine times. The running Wayfire held ~2.0 GiB drm-total-local0 on its renderD128 client and 284 dmabuf plus 253 memfd fds at sampling time (a snapshot, not proof of a leak).  
  根拠: /sys/class/drm/card1/device/driver -> i915; /proc/1262/fdinfo/13 (read 2026-09-28) (as of 2026-09-28)
- The kernel spec defines drm-total/shared/resident/purgeable/active-<region>. drm-memory-<region> is deprecated (amdgpu-only alias). drm-client-id maps 1:1 to a struct drm_file, so dedupe by it. Xe uses the region names system/gtt/vram0/stolen.  
  根拠: https://docs.kernel.org/gpu/drm-usage-stats.html ; https://docs.kernel.org/gpu/xe/xe-drm-usage-stats.html (as of 2026-09-28)
- ANV on the A770 (Mesa 26.2.3) exposes VK_EXT_memory_budget, VK_EXT_device_memory_report, VK_EXT_debug_utils, VK_EXT_external_memory_dma_buf, VK_EXT_image_drm_format_modifier and VK_KHR_timeline_semaphore. The Khronos validation layers, lavapipe (vulkan-swrast), heaptrack, bytehound and tracy are NOT installed. valgrind 3.25.1 and intel_gpu_top are installed.  
  根拠: local vulkaninfo, pacman -Q, which (2026-09-28) (as of 2026-09-28)
- dhat 0.3.3 supports heap-usage testing (Profiler::builder().testing(), HeapStats::get(), dhat::assert!). It needs #[global_allocator] dhat::Alloc, and because of global state it recommends one test per integration-test file.  
  根拠: https://docs.rs/dhat/latest/dhat/ (as of 2026-08-29)
- tikv-jemalloc-ctl 0.7.0 exposes epoch/stats::allocated/stats::resident via MIBs, giving cheap live-heap readings in production.  
  根拠: https://docs.rs/tikv-jemalloc-ctl/latest/tikv_jemalloc_ctl/ (as of 2026-07-28)
- niri's PipeWire screencast keeps dmabufs in a map keyed by fd, filled in add_buffer and removed in remove_buffer (symmetric lifecycle).  
  根拠: repos/niri/src/screencasting/pw_utils.rs:891-919,1415-1545 (as of 2026-09)

## Smithay status

### Provided

- Deferred GPU resource destruction for GLES (a drop channel drained by cleanup_texture_cache / Frame finish)
- Renderer::cleanup_texture_cache and (since 0.7, unreleased) Renderer::invalidate_caches; GpuManager equivalents
- RendererSurfaceState: per-surface textures cleared on buffer change and on the surface destruction hook
- compositor::add_destruction_hook for wl_surface; ClientData::disconnected for per-client cleanup
- WeakWindow (Window::downgrade) to avoid strong window refs in protocol handles
- Swapchain with a fixed 4-slot cap and reset_buffers(); DrmCompositor reset_buffers()/clear()
- DummyRenderer and PixmanRenderer (CPU) for tests; test_clients; wlcs_anvil WLCS harness
- tracy_gpu_profiling feature (GLES only)
- Framebuffer-effect element API (capture_framebuffer) for blur

### Missing / partial

- No Vulkan renderer: every deferred-destroy, import-cache and cleanup mechanism above exists only for GLES/Pixman/Multi, so kokeWM's Vulkan renderer must reimplement them
- No resource census or introspection API (live textures, imports, bytes) on the Renderer trait
- UserDataMap is append-only: no eviction for per-surface data
- Cache cleanup is driven by rendering (render_frame / Frame drop), not by GPU completion or timers, so outputs that are off or idle still accumulate (the niri/Hyprland DPMS-off pattern)
- No generic bounded-pool / budget utility for effect buffers
- calloop sources are not RAII
- No headless 'virtual output' backend with a real renderer in Smithay itself (niri and jay build their own)
- Upstream is still actively fixing leaks (Jul–Sep 2026), so a fork must rebase often to inherit them

### Likely patches needed

- Probably none required for leak-safety: implement the Vulkan renderer in kokeWM's own crate against Smithay's Renderer/Frame/ImportDma/ImportMemWl/Bind/Offscreen traits, and keep all pools and census logic on our side
- Optional upstreamable patch: a `ResourceCensus`-like introspection hook (or at least counts of queued-for-destruction resources) on renderers
- Optional: expose a hook so DrmCompositor does not call cleanup only on render. kokeWM can instead call invalidate/cleanup from its own idle timer without patching
- If kokeWM stores per-surface caches in Smithay types, a `UserDataMap::remove`-style API would help. Better: keep our caches in our own id-keyed maps and avoid the patch

## Prior art

### jay (non-Smithay, own Vulkan renderer)
- Approach: Full in-process integration tests: the whole compositor runs per test on a TestBackend and a CPU TestGfxApi, clients over a socketpair, parallel threads, exact QOI screenshot goldens. Optional rc_tracking feature that tracks every protocol object per client and prints leak chains at exit. break_loops() on client teardown. Vulkan pools with power-of-two sizing and Weak-keyed blend-buffer cache.
- Lessons: The best model for L2 tests and for a 'drop everything at shutdown, then report survivors' leak check. Exact-match screenshots only work because the test renderer is deterministic CPU code. Use tolerance for real-GPU goldens. A global tracing allocator is powerful but heavy; a per-type live counter captures most of the value.

### niri (Smithay)
- Approach: Headless Fixture plus Client/Server event loops over UnixStream::pair; a clock with complete_instantly; insta snapshots (5280) of layout state; proptest random Op sequences with verify_invariants over a LayoutElement trait with TestWindow; Tracy with a ProfiledAllocator; niri-visual-tests for rendering.
- Lessons: Keep the layout generic over a trait so it runs without Wayland. Put the animation clock behind an injectable type. Leak-wise, niri still has open DPMS-off VRAM growth and a screencopy shm release bug, so presentation-coupled buffer release has to be designed in, not patched later.

### cosmic-comp (Smithay)
- Approach: Leaks fixed piecemeal after field reports: IsAlive pruning in refresh, idempotent protocol handlers, joining surface threads, cache drains after config/screenshot/capture, breaking an Output cycle.
- Lessons: Nearly every leak was a collection that outlived the thing it referred to. A generic 'refresh(): retain(|x| x.alive())' rule plus id-keyed ownership would have prevented most of them. Measured with GPU censuses over hours, i.e. soak tests.

### Smithay upstream
- Approach: Recent (Jul–Sep 2026) leak fixes: error-path frees, device-wide cache cleanup, invalidate_caches, WeakWindow, no mem::forget. Tests on Mesa's software EGL device and Pixman with memfd stand-in dmabufs.
- Lessons: Error paths and 'cleanup only when rendering' are the main GPU leak classes. Memfd-backed fake dmabufs let you test cache semantics without a GPU. The same trick works for kokeWM's pool and import-cache tests.

### Wayfire (user's blur patch)
- Approach: Size quantization to a 64px grid, a planned pass-to-buffer assignment so each buffer index has a fixed size, and pure helper functions with Catch2 unit tests.
- Lessons: Driver-side lazy freeing means churn turns into apparent leaks, so the allocation policy (quantize + reuse + age-out) must be a first-class, pure, unit-tested module. A high-water-mark pool that never shrinks is also a leak for a daily-driven session: add eviction and trim.

### Hyprland / omarchy lock screen
- Approach: A blurred lock screen kept committing during DPMS off, and buffers were only released after a render, so client VRAM grew ~130 MB/min on Arc.
- Lessons: Compositor policy can cause leaks in the client. Stop frame callbacks for inactive outputs, and release superseded un-presented buffers immediately.

## Options

### A. RAII-only, profile when it hurts (effort S, risk high)
Rely on Rust ownership plus occasional heaptrack/Tracy sessions. No census, no leak regression tests.

Pros:
- Zero upfront cost
- Simple code

Cons:
- All real-world leaks above were logical leaks (live references and unbounded maps) that RAII does not catch
- GPU and fd leaks are invisible to heap profilers
- Regressions are found by the user after days of uptime

### B. Census-driven ownership + leak regression tests (recommended core) (effort M, risk low)
Single-owner registries with generational IDs; a per-instance ResourceLedger (not global statics) that every owning module reports into; GPU RAII handles with a completion-driven deferred-destroy queue; a bounded SizeClassPool with quantization, age eviction, a global budget and trim(); RAII calloop guards. Every integration test ends with settle() + assert census == baseline. Nightly soak checks slope.

Pros:
- Turns 'no leaks' into executable specs, which fits TDD
- Catches logical, GPU and fd leaks, not just heap
- Census can be exposed over IPC for field debugging at near-zero cost
- Pool policy is pure and property-testable (lessons from the Wayfire patch)

Cons:
- Discipline cost: each new resource type needs a ledger entry
- The settle() semantics (animations, GPU idle, deferred queues) must be carefully deterministic

### C. jay-style rc_tracking allocator (effort L, risk medium)
A feature-gated tracing global allocator plus per-object trackers. At shutdown, print surviving objects and the allocation chain referencing them.

Pros:
- Pinpoints where a leaked object is referenced from
- Proven in jay

Cons:
- Heavy (backtrace per allocation) and unsafe pointer scanning
- Only covers the CPU heap, not GPU or fds
- Overlaps with B's counters

### D. Process isolation for leak-prone subsystems (effort M, risk low)
Xwayland via xwayland-satellite, portal backend as a separate process, future plugins out of process (river-style protocol or IPC), optionally an encoder/capture helper.

Pros:
- Leaks and crashes in those parts cannot accumulate in the compositor; they can be restarted
- Matches the plugin stability goal

Cons:
- Needs IPC design and buffer sharing via dmabuf
- Some latency for capture paths

## Protocols and interfaces

- P0 /proc/self/fdinfo/<fd> DRM usage stats (drm-client-id, drm-total/resident-<region>): i915 regions system0/local0/stolen-local0 (verified locally); xe regions system/gtt/vram0/stolen. Kernel interface, no Smithay involvement.
- P0 /proc/self/fd readlink histogram (dmabuf, memfd, sync_file, syncobj, socket, /dev/dri/*) for fd census. Kernel interface.
- P0 Vulkan VK_KHR_timeline_semaphore plus sync_file export for completion-driven deferred destruction (ANV supports it; Smithay has no Vulkan renderer, so this is ours).
- P0 Vulkan VK_EXT_memory_budget for budget and trim decisions (ANV/A770 supports it).
- P1 Vulkan VK_EXT_device_memory_report: per-allocation create/free callbacks feeding the census in tests (ANV/A770 supports it).
- P1 Khronos validation layer (object tracker reports undestroyed objects at vkDestroyDevice) in gpu-tests (not installed locally).
- P1 VK_EXT_debug_utils object naming so validation and Tracy reports are readable.
- P0 wl_buffer.release semantics and wl_surface.frame throttling tied to presentation (core Wayland; Smithay provides the primitives).
- P1 ext-image-copy-capture-v1 / wlr-screencopy buffer release on ready (Smithay image_copy; see niri #2441).
- P1 linux-drm-syncobj-v1: syncobj and acquire/release point lifetimes (Smithay DrmSyncobj support exists).
- P1 WLCS conformance harness (Smithay wlcs_anvil as template).
- P2 Tracy (tracy-client) CPU zones plus allocation profiling via ProfiledAllocator. Vulkan GPU zones are manual (Smithay's tracy_gpu_profiling is GLES-only).

## Design sketch

Workspace crates (dependencies flow downward only):

koke-core    (no Smithay, no GPU; pure and property-tested)
  geometry/  scale math (fractional, per-output), rect/region, damage quantization
  anim/      trait Clock { fn now(&self) -> Duration }  + ManualClock (tests), MonotonicClock
             curves, springs; sampled at the frame's *target presentation time*
  wobbly/    mesh physics step(dt) -> deterministic; no allocation per step
  stack/     floating stacking policy over trait StackElement (like niri LayoutElement)
  pool/      SizeClassPool<A: PoolAllocator>
               trait PoolAllocator { type Buf; type Error; fn alloc(&mut self, class: SizeClass) -> Result<Self::Buf, Self::Error>; fn bytes(class) -> u64 }
               fn acquire(&mut self, want: Size) -> Result<Lease, PoolError>   // quantize → reuse → evict → alloc
               fn end_frame(&mut self, frame: u64)                             // age-out entries idle > N frames
               fn trim(&mut self, level: TrimLevel)                            // DPMS-off/suspend/pressure
               fn stats(&self) -> PoolStats { live, idle, bytes, high_water }
  census/    #[derive(PartialEq, Debug)] struct Census { windows, surfaces, clients, outputs,
               gpu_images, gpu_bytes_by_kind, deferred_destroy_len, dmabuf_imports,
               calloop_sources, pool: PoolStats, fds_by_kind }
             struct Ledger (per compositor instance, Rc<RefCell<..>> or Cell counters) + Live<K> RAII token
             (NOT global statics, so parallel tests cannot interfere)

koke-gpu     (Vulkan via ash, ANV-only; implements Smithay renderer traits)
  device.rs   VulkanDevice, timeline semaphore
  destroy.rs  DeferredDestroy { queue: VecDeque<(u64 /*timeline*/, Garbage)> }
              fn retire(&mut self, completed: u64) ; exposed as a calloop EventSource on sync_file/eventfd
  image.rs    GpuImage (RAII; Drop -> DeferredDestroy + Ledger decrement)
  import.rs   DmabufImportCache keyed by WeakDmabuf/buffer id; evict on buffer destroy + invalidate()
  pools.rs    impl PoolAllocator for VkImagePoolAllocator (effects buffers)
  renderer.rs impl smithay Renderer/Frame/ImportDma/ImportMemWl/Bind/Offscreen for KokeVkRenderer
              + fn census(&self) -> GpuCensus ; fn trim(&mut self, TrimLevel)
  error.rs    thiserror GpuError

koke-backend
  trait OutputBackend { fn outputs(&self) -> ...; fn schedule_frame(&mut self, OutputId);
                        fn set_active(&mut self, OutputId, bool); fn census(&self) -> BackendCensus; }
  drm/       Smithay DrmCompositor + GBM, VRR, reset_buffers() on disable
  headless/  virtual outputs (mode, scale, transform), renders offscreen with either
             RecordingRenderer (koke-testkit) or KokeVkRenderer (gpu-tests)

koke-compositor  (Smithay glue; protocol handlers only translate to core ops)
  registries: WindowRegistry / SurfaceRegistry / ClientRegistry (slotmap, generational ids)
  handlers store WindowId / wayland_server::Weak only; ClientData::disconnected -> purge_client(id)
  refresh(): every id-keyed map does retain(|id| registry.contains(id))
  SourceGuard(RegistrationToken, LoopHandle) : Drop => handle.remove(token)
  presentation: frame callbacks only for active outputs; superseded un-presented buffer => release now
  fn census(&self) -> Census   // aggregates ledger + backend + renderer + /proc/self fd & fdinfo

koke-testkit (dev-dependency)
  Fixture::headless().output("A", 2560x1440, scale 1.5).output("B", 1920x1080, 1.0)
  fixture.add_client() -> TestClient (wayland-client over UnixStream::pair; shm/single-pixel/dmabuf buffers)
  fixture.advance(Duration) / complete_animations() / render_all() / settle()
     settle = complete animations + render every output + GPU wait idle + drain DeferredDestroy + pool.trim(Idle) + dispatch idle
  RecordingRenderer: implements Smithay Renderer, records draw ops as text → insta snapshots
  assert_census_eq!(before, after) with a readable diff

koke (bin): anyhow at top, wires MonotonicClock + DrmBackend + KokeVkRenderer; IPC `kokectl debug census` (JSON)

Data flow for a GPU effect buffer:
  blur element -> pool.acquire(quantized size) -> Lease (RAII) -> used in cmd buffer at timeline T
  -> Lease drop returns buffer to pool (idle, tagged T) -> pool.end_frame ages it -> evicted image
  -> DeferredDestroy(T) -> freed when timeline >= T (fires even when no output renders).

## Pitfalls

- Treating RSS as a leak signal. glibc arenas and driver BO caches retain memory, and on your system freed dmabufs are released lazily (your own blur-passes.hpp comment). Measure live heap (jemalloc stats.allocated or a counting allocator), GPU drm-total by client-id, and object counts, then judge the slope after warm-up.
- Deferred GPU frees drained only on render. When outputs are off, idle or suspended nothing is freed. This is the exact class of Smithay #2139/#2178 and niri #3910. Drive retirement from GPU completion plus an idle timer.
- Strong WlSurface, Window or resource handles inside UserDataMap or protocol user data create cycles or keep-alives. UserDataMap cannot remove entries, and resource clones hold Arc<user data>.
- Maps keyed by client input without idempotence or eviction (cosmic SetRectangle: 23k entries). Also stale activations, minimized windows and lock surfaces after output removal.
- High-water-mark pools that never shrink (Wayfire saved_pixels list), and exact-size caches under resize or damage churn (every size is a new allocation). Always quantize and age out.
- Error paths in GPU code (Smithay #2080: PBO, EGLImage). With ash every vkCreate* needs a scope guard until ownership is transferred; jay uses on_drop()/forget().
- calloop RegistrationToken is Copy. Dropping it does not remove the source, and closures capturing Rc state then keep everything alive.
- Global static counters or a global allocator in a multi-threaded `cargo test` run leak across tests. Use per-instance ledgers and nextest (process per test). dhat recommends one test per file.
- Frame callbacks sent to surfaces on inactive outputs make clients queue buffers forever (Hyprland lock-screen report: ~130 MB/min on Arc, in the client). Also, not releasing the previous buffer when a newer one supersedes it before presentation.
- Screencast/PipeWire: add_buffer and remove_buffer must be symmetric, and renegotiation on resize must free the old set. Never hold capture buffers past their fence. Also watch the screencopy `ready` release rule (niri #2441).
- Exact-match golden images on a real GPU are flaky across Mesa updates. Use tolerances or perceptual diff for L3, and exact matches only for the deterministic RecordingRenderer and CPU paths.
- fdinfo quirks: multiple drm_file instances per process (Mesa opens its own render node; KMS uses the card node), so dedupe by drm-client-id. Region names differ between i915 (local0) and xe (vram0). Imported client dmabufs may appear as shared.
- Output hotplug and DP-MST: CRTC reservations and swapchains must be released for vanished connectors (Smithay #2075). Test with virtual output add/remove loops.
- Animations sampled with Instant::now() make tests nondeterministic and can keep redraw loops alive forever. Use the injected Clock and stop scheduling when nothing animates.
- Forking Smithay: upstream is actively landing leak fixes (Jul–Sep 2026). A long-lived fork silently misses them, so keep the fork thin and rebase often.

## Test strategy

Test pyramid (bottom = most tests, fastest):

L0 Pure unit tests and proptest (koke-core, milliseconds, run on every save):
- Fractional scale and rounding math across outputs (e.g. logical↔physical round-trip error ≤ 1px; property-based).
- Floating stack ops as random op sequences with verify_invariants (niri layout/tests.rs pattern).
- Animation curves on ManualClock; wobbly step(dt) determinism and energy decay.
- SizeClassPool policy against a FakeAllocator (proptest over random size and resize streams): bytes ≤ budget at all times; distinct allocations bounded by the number of size classes; after K idle frames or trim(), live == 0; reuse ratio above a threshold under churn. This is the Wayfire lesson turned into a spec.
- Blur pass planner: each buffer index has a fixed size, and pass input differs from output (port your Catch2 tests).

L1 Contract tests with fakes (koke-gpu without a GPU where possible, koke-compositor units):
- DeferredDestroy: garbage retires only when completed ≥ tag; draining works with zero renders.
- DmabufImportCache: import, buffer destroyed, entry gone; invalidate() drops live entries (Smithay pixman memfd-dmabuf trick, pixman/mod.rs:1337-1400).
- SourceGuard removes its calloop source on Drop (census.calloop_sources back to 0).
- Registries: purge_client removes every id-keyed entry (table-driven over all maps).

L2 In-process headless integration (koke-testkit; seconds; every commit):
- Fixture with two virtual outputs at scales 1.5 and 1.0; wayland-client test clients over socketpair (niri fixture.rs and jay testrun.rs pattern); ManualClock; RecordingRenderer producing insta snapshots of draw ops (including blur and decoration ops).
- Leak regression template:
      let mut f = Fixture::headless()...; warm_up(&mut f); f.settle(); let base = f.census();
      for i in 0..1000 { open toplevel, random size, commit; maybe maximize/move across outputs; resize storm; close or disconnect; f.advance(anim) }
      f.settle(); assert_census_eq!(base, f.census());
  Variants: client kill mid-animation, popups, subsurfaces, IME popup and text-input focus churn, output add/remove, DPMS off with a client committing (assert no frame callbacks and buffers released), screencopy/image-copy sessions start/stop, xdg-activation tokens never used.
- Protocol behaviour: buffer release (jay t2025_08_31_buffer_release.rs style), frame callbacks only when visible.

L3 Real Vulkan on the A770 (`--features gpu-tests`, locally and nightly; lavapipe optional if installed):
- Offscreen renders against golden PNGs with tolerance (e.g. max channel diff ≤ 2 on ≤ 0.1% of pixels) for blur, rounded corners, HDR/SDR conversions.
- The same churn loops as L2, but asserting the GPU census: ledger counts plus VK_EXT_device_memory_report live allocations back to baseline, drm-total-local0 of our client-id within a slack of the baseline, and fd histogram (dmabuf, sync_file, syncobj) equal to baseline.
- Run with VK_LAYER_KHRONOS_validation. Tear down with vkDestroyDevice and fail on any object-tracker 'undestroyed object' message.

L4 Conformance: WLCS via a wlcs_kokewm shim (copy the wlcs_anvil structure).

L5 Soak and field (nightly or manual):
- A scripted 8–24 h session (nested winit or headless-GPU) cycling clients, resizes, captures, DPMS and hotplug. Sample every 30 s: jemalloc allocated, fd histogram, drm-total/resident per region (deduped by client-id), VK memory budget. Fail if the least-squares slope after the first hour exceeds a threshold (e.g. > 1 MiB/h heap, > 4 MiB/h GPU, > 0 fds/h).
- Investigation tools: heaptrack or bytehound for heap growth, valgrind massif/memcheck for small repros (already installed), Tracy with ProfiledAllocator plus manual Vulkan zones, intel_gpu_top and nvtop for engine load, and `kokectl debug census` in production.

Test infrastructure rules: cargo-nextest (process isolation), no wall-clock time in tests, no global mutable counters, every new resource type ships with a ledger entry and a churn test (TDD: write the churn test first, see it fail, then add the eviction trigger).

## Open questions for user

- Can you install these tools, since CLAUDE.md says to ask before adding them: vulkan-validation-layers (object-leak detection in GPU tests), heaptrack and/or tracy, vulkan-swrast/lavapipe (Vulkan tests without the A770, e.g. in CI), and cargo-nextest?
- Will there be CI without a GPU (GitHub Actions etc.), or are real-GPU tests always local on the A770? This decides whether lavapipe support is worth maintaining.
- What GPU memory budget should the effect pools (blur, wobbly, shadows, decoration caches) get, e.g. 256 MiB, or a fraction of the VK_EXT_memory_budget heap? And how fast should idle pools shrink (frames vs seconds)?
- What should the leak criterion be: 'counts return exactly to baseline after settle()' for object counts, plus 'slope ≈ 0 over a soak' for bytes? Is that acceptable, or do you want hard byte ceilings?
- Do you plan to stay on i915 for the A770, or try xe? The census parser should support both region schemes (local0 vs vram0); should xe be tested at all?
- Should kokeWM expose the live census over IPC in release builds (near-zero cost, very useful when a leak shows up after days), or only in debug builds?
- Is running the soak test nested inside your Wayfire session acceptable, or do you want a headless-GPU soak mode that renders offscreen on the A770 without a display?
