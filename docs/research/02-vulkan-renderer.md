# Vulkan renderer foundation for kokeWM (Vulkan only, Intel Arc A770 / Mesa ANV, Smithay-based)

確信度: **high**

## Executive summary

Smithay master (2026-09-25) still has no Vulkan renderer. It ships only a thin ash-based Instance/PhysicalDevice module and a Vulkan dmabuf Allocator. An official VulkanRenderer exists as an early draft, Smithay PR #2165 by Drakulix (branch feat/vulkan-renderer, opened 2026-09-09). It is compute-shader based, hardcodes an rgba8 storage-image target, submits once per draw, still has todo!()s in Renderer::wait, filters and debug flags, and busy-waits on the CPU in Frame::finish. It is a signal of where upstream is heading (COSMIC wants Vulkan for HDR, cosmic-comp issue #2055), not something to build on today. Smithay's renderer abstraction is pluggable enough: DrmCompositor::render_frame and OutputDamageTracker only need `R: Renderer + Bind<Dmabuf>`, and surface elements need ImportAll/ImportMem/ImportDma. The GLES/EGL coupling sits at the edges: wl_drm/ImportEgl, the winit backend, and x11 pulling in backend_egl. It is not in DrmCompositor, dmabuf feedback, syncobj or image-copy-capture. So you do not need to fork Smithay for the renderer. Build your own renderer crate and implement Smithay's traits as a thin adapter over a domain-oriented core. Custom effects (blur, wobbly meshes) go through inherent methods on your concrete Frame type, the same way niri and cosmic downcast to GlesFrame today. The best prior art is jay (Rust, ash + gpu-alloc: FP16 blend buffer plus an output-encode pass, per-frame retention of every used resource until the GPU finishes, sync_file and syncobj-eventfd interop, async shm uploads on a transfer queue). Jay is GPL-3.0-only, so borrow its ideas, not its code, unless kokeWM is GPL-3. wlroots' Vulkan renderer (MIT) is the portable reference for staging, implicit-sync interop and output transforms including a 3D LUT. gamescope (BSD-2) is the reference for compute-based HDR composition, blur and RGB-to-NV12 for capture. Library choice: raw ash (same 0.38 as Smithay) plus gpu-allocator (it releases empty blocks and has allocation reports), shaders compiled to SPIR-V at build time. wgpu 30 can now import dmabufs but has no external semaphore or sync_file interop and hides memory and lifetimes. vulkano is too opinionated about sync. I probed your machine: Mesa 26.2.3 ANV on the A770 exposes everything needed (timeline semaphores, sync2, dynamic rendering, push descriptors, host_image_copy, memory_budget, queue_family_foreign). It renders to and samples the DG2 compressed modifiers (RC_CCS, RC_CCS_CC) for ARGB8888, ARGB2101010 and FP16. Full ReBAR is active (16 GiB of device-local memory is host-visible). Honest effort for one experienced developer to a production-quality renderer with blur, meshes, a linear/HDR color pipeline, capture paths and leak-tested lifetimes: 4–6 months focused, about 8–12k lines of Rust (jay's Vulkan backend is ~9.9k lines; wlroots' is ~6.2k lines of C). A first "windows on screen via DrmCompositor" milestone is 3–5 weeks.

## Recommendation

Choose Option A. Write kokeWM's own Vulkan renderer on raw ash 0.38 (the same version as Smithay, so no duplicate bindings; jay-ash/ash-git only if you later need 1.4-only headers) plus gpu-allocator 0.28 for internal images and buffers. Import dmabufs manually with dedicated imported memory, and allocate scanout buffers through Smithay's GbmAllocator so KMS sees normal GBM BOs. Implement Smithay's traits as a thin adapter over a domain-oriented core, and use Smithay master's DrmCompositor and OutputDamageTracker unchanged. Treat PR #2165 as upstream to watch; revisit in 6–12 months.

Concrete rules:
(1) Frame is a display-list recorder. Exactly one vkQueueSubmit2 per output frame, never a CPU wait on the main thread.
(2) Every submit signals the renderer timeline and an exportable SYNC_FD binary semaphore. The resulting sync_file backs the returned SyncPoint (so DrmCompositor gets IN_FENCE_FD), is imported into client dmabufs (DMA_BUF_SYNC_READ) and scanout dmabufs (WRITE) for implicit-sync peers, is imported into client release syncobj points for explicit-sync clients, and is registered with calloop to trigger retirement.
(3) All GPU objects are refcounted handles whose Drop pushes into a deferred-destroy queue keyed by the last-use timeline point. Nothing is destroyed synchronously.
(4) Composite in linear light into a persistent per-output FP16 scene buffer, then run an encode pass (sRGB/gamma 2.2 for SDR, PQ + BT.2020 for HDR, a 3D LUT later) into the GBM scanout buffer (ARGB8888 / ARGB2101010 / FP16 with DG2 CCS modifiers, all verified renderable on your ANV).
(5) Effects are inherent Frame operations: Mesh (wobbly), BackdropBlur (dual Kawase from the linear scene buffer via Smithay's framebuffer-effect hooks), RoundedClip/Shadow, and CustomPass(EffectId). Intermediates come from a size-bucketed transient pool with frame-age eviction and a hard byte budget. This directly addresses the pooled-never-freed problem you patched in Wayfire.
(6) Shm uploads go through a staging ring (optionally host_image_copy or direct ReBAR writes, both available on your A770), limited to damage. Large memcpys run on a worker thread.
(7) A MemoryReport API (per category plus VK_EXT_memory_budget) and leak tests that assert return-to-baseline, run under the validation layer's object tracker.
Do not fork Smithay for this area.

## Verified facts

- Smithay master's Vulkan module is only thin ash wrappers for Instance/PhysicalDevice and explicitly provides no logical-device, rendering or memory-allocation abstractions.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/vulkan/mod.rs:1-8 (commit 928d4a9, 2026-09-25) (as of 2026-09-25)
- Smithay has a VulkanAllocator (Allocator trait) that exports VkImages as dmabufs; it requires VK_EXT_image_drm_format_modifier, VK_EXT_external_memory_dma_buf and VK_KHR_external_memory_fd.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/allocator/vulkan/mod.rs:1-17, 351, 425 (as of 2026-09-25)
- Smithay PR #2165 'vulkan renderer' by Drakulix is open (created 2026-09-09, last updated 2026-09-11; 3 commits, +4746/-1652, 38 files) on branch Smithay/smithay feat/vulkan-renderer. It describes itself as a 'Very early draft' that 'still lacks a lot of functionality needed to run a full compositor'.  
  根拠: https://api.github.com/repos/Smithay/smithay/pulls/2165 ; https://github.com/Smithay/smithay/pull/2165 (as of 2026-09-28)
- The draft VulkanRenderer is compute-shader based and writes to an rgba8 storage image. It records and submits one command buffer per draw call, leaves Renderer::{downscale_filter, upscale_filter, set_debug_flags, debug_flags, wait} and Frame::wait as todo!(), and in Frame::finish busy-waits on the timeline semaphore when no DRM timeline is available.  
  根拠: scratchpad/repos/smithay-vkrenderer/src/backend/renderer/vulkan/shaders/texture.glsl:1-10; .../vulkan/mod.rs:252-289, 662-680, 900-925 (as of 2026-09-09)
- The draft requires Vulkan 1.3, timeline semaphores and VK_EXT_host_image_copy, creates its device with QueueType::Compute, and uses raw vkAllocateMemory (no sub-allocator).  
  根拠: scratchpad/repos/smithay-vkrenderer/src/backend/renderer/vulkan/mod.rs:120-170; capabilities.rs:63-80; src/backend/vulkan/image.rs:336; src/backend/renderer/vulkan/buffer.rs:73 (as of 2026-09-09)
- cosmic-comp tracks 'Vulkan renderer' (issue #2055, opened 2026-02-02) for HDR and night light, assigned to Drakulix and marked COSMIC Epoch 2 high priority. cosmic-comp master still renders with GLES/glow and uses Vulkan only for the X11-backend allocator.  
  根拠: https://github.com/pop-os/cosmic-comp/issues/2055 ; scratchpad/repos/cosmic-comp/Cargo.toml:94-113 ; scratchpad/repos/cosmic-comp/src/backend/x11.rs:275-307 (as of 2026-09-25)
- Otto merged an experimental Skia-on-Vulkan renderer (2026-09-25). It builds on a Smithay fork carrying the Vulkan device layer from smithay#2165 and implements Smithay renderer traits, with plane scanout disabled for now.  
  根拠: https://github.com/nongio/otto/pull/225 (as of 2026-09-25)
- niri has no Vulkan renderer. Its framebuffer effects (blur) are implemented against GlesFrame/GlesRenderer directly, and cosmic-comp's blur likewise downcasts to GlesFrame. Effects bypass Smithay's generic Frame API in both.  
  根拠: scratchpad/repos/niri/src/render_helpers/framebuffer_effect.rs:1-20 ; scratchpad/repos/cosmic-comp/src/backend/render/wayland/blur_effect.rs:11-15, 382, 416 (as of 2026-09-25)
- Smithay's Frame trait is immediate-mode style (clear, draw_solid, render_texture_from_to with damage, opaque_regions, transform and alpha; wait; finish -> SyncPoint). Renderer::render(framebuffer, size, transform) creates a Frame. Bind<Target>, Offscreen<Target>, ImportMem, ImportDma, ImportDmaWl, ExportMem and Blit are separate traits.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/renderer/mod.rs:216-231, 270-363, 402-465, 467-475, 511-558, 618-675, 747-835 (as of 2026-09-25)
- RenderElement<R>::draw receives &mut R::Frame, so elements can be implemented for one concrete renderer and call its inherent methods. Framebuffer effects (Element::is_framebuffer_effect + RenderElement::capture_framebuffer) exist on master since 2026-01-22 and are not in the 0.7.0 crates.io release.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/renderer/element/mod.rs:553-607 ; git log -S is_framebuffer_effect -> 53075c72 2026-01-22 ; ~/.cargo/registry/src/*/smithay-0.7.0 has 0 matches (as of 2026-09-25)
- DrmCompositor is generic over the allocator and framebuffer exporter. render_frame only requires `R: Renderer + Bind<Dmabuf>`, `E: RenderElement<R>`.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/drm/compositor/mod.rs:1048-1100, 1688-1697 (as of 2026-09-25)
- DrmCompositor turns the renderer's SyncPoint into a KMS IN_FENCE_FD via SyncPoint::export(). If the fence is not exportable it falls back to waiting, so a Vulkan fence must export a sync_file to avoid CPU blocking.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/drm/compositor/mod.rs:767-776 ; src/backend/drm/surface/atomic.rs:1285-1295 ; src/backend/renderer/sync/mod.rs:24-37 (as of 2026-09-25)
- GLES/EGL coupling in Smithay is at the edges: ImportEgl/wl_drm (renderer/mod.rs:567-615), the winit backend feature pulls in renderer_gl and backend_egl, the x11 backend feature pulls in backend_egl, the GBM framebuffer exporter has an EGL-specific branch, and the multi-GPU renderer only has GbmGlesBackend. src/wayland/* and src/desktop reference no GLES types.  
  根拠: scratchpad/repos/smithay-upstream/Cargo.toml:93-94,107-111 ; src/backend/drm/exporter/gbm.rs:95-121 ; src/backend/renderer/multigpu/mod.rs:8 ; grep of src/wayland, src/desktop (as of 2026-09-25)
- Smithay stores per-surface textures in RendererSurfaceState.textures (HashMap<ErasedContextId, Box<dyn Any>>). They live until a new commit or reset, so renderer texture types must free their GPU resources through a deferred path on Drop. The GLES renderer does this with a channel-based cleanup queue.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/renderer/utils/wayland.rs:40-53, 348-351, 495-510 ; src/backend/renderer/gles/mod.rs:98-110, 306-340 (as of 2026-09-25)
- Smithay's implicit-sync handling for client dmabufs happens at commit time. Dmabuf::generate_blocker(Interest::READ) delays the commit until the buffer is readable, as used by niri. DrmSyncPoint provides export_sync_file, import_sync_file and eventfd.  
  根拠: scratchpad/repos/smithay-upstream/src/backend/allocator/dmabuf.rs:272 ; src/wayland/drm_syncobj/sync_point.rs:127-258 ; scratchpad/repos/niri/src/handlers/compositor.rs:548 (as of 2026-09-25)
- jay is GPL-3.0-only and uses a forked ash ('jay-ash' 0.20.0+1.4.364) plus gpu-alloc 0.6 for memory.  
  根拠: scratchpad/repos/jay/Cargo.toml:6, 61-63 ; scratchpad/repos/jay/LICENSE:1-2 (as of 2026-09-28)
- jay requires external_memory_fd, external_semaphore_fd, external_fence_fd, external_memory_dma_buf, queue_family_foreign, image_drm_format_modifier and push_descriptor. It enables timeline semaphores, synchronization2 and dynamic rendering, and optionally descriptor_heap/descriptor_buffer and global queue priority. It picks a separate transfer queue when available.  
  根拠: scratchpad/repos/jay/src/gfx_apis/vulkan/device.rs:305-395, 470-540, 728-736 (as of 2026-09-28)
- jay's renderer executes a whole frame from a display list (GfxApiOp: FillRect/CopyTexture/Sync) in one command buffer and one vkQueueSubmit2. A PendingFrame holds Rc references to the framebuffer, blend buffer, every used texture, buffers and descriptor-heap entries until an async waiter sees the release sync signal.  
  根拠: scratchpad/repos/jay/src/gfx_api.rs:104-115 ; scratchpad/repos/jay/src/gfx_apis/vulkan/renderer.rs:341-356, 2061-2186 (as of 2026-09-28)
- jay composites into an FP16 (ABGR16161616F) blend buffer. Texture shaders linearize per source (EOTF, color matrix, premultiplied-electrical vs optical alpha modes), and an 'out' pass converts the blend buffer to the framebuffer's transfer function. Supported EOTFs include linear, PQ, BT.1886 and gamma 2.2/2.4/2.8.  
  根拠: scratchpad/repos/jay/src/gfx_apis/vulkan/format.rs:100 ; blend_buffer.rs ; eotfs.rs:1-84 ; shaders/tex.frag ; shaders/out.frag (as of 2026-09-28)
- jay imports dmabufs with VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT and explicit plane layouts, supporting disjoint planes and dedicated imported memory. It renders through an optimal-tiled 'bridge' image plus a copy when the modifier cannot be a color attachment.  
  根拠: scratchpad/repos/jay/src/gfx_apis/vulkan/image.rs:386-470, 592-636 ; renderer.rs:1781-1800 (as of 2026-09-28)
- jay imports sync_files as temporary binary semaphores (SYNC_FD). It exports its timeline semaphore as OPAQUE_FD into a DRM syncobj and uses a syncobj eventfd wait to learn about completion in the event loop, falling back to VkFence.  
  根拠: scratchpad/repos/jay/src/gfx_apis/vulkan/semaphore.rs ; scratchpad/repos/jay/src/vulkan_core.rs:230-256 ; scratchpad/repos/jay/src/vulkan_core/sync.rs:73-130 (as of 2026-09-28)
- jay uploads shm textures asynchronously: a CPU worker thread copies into staging and a transfer queue does the copy, with queue family ownership transfers. It passes a null VkPipelineCache and ships precompiled SPIR-V from an offline compile-shaders crate.  
  根拠: scratchpad/repos/jay/src/gfx_apis/vulkan/shm_image.rs:182-360, 385-470 ; pipeline.rs:204 ; scratchpad/repos/jay/compile-shaders/ (as of 2026-09-28)
- The wlroots Vulkan renderer (MIT) has a two-pass path: an R16G16B16A16_SFLOAT blend image, then an output subpass applying a matrix and an inverse sRGB/PQ/gamma 2.2/BT.1886 or a 3D LUT. It also has a single-pass sRGB-view path.  
  根拠: ~/git/wlroots/render/vulkan/shaders/output.frag ; ~/git/wlroots/render/vulkan/renderer.c:629-800, 824-940, 2076 (0.20.0-rc1) (as of 2026-02-01)
- wlroots signals a timeline semaphore plus an exportable SYNC_FD binary semaphore per render submit. It exports that sync_file into the render buffer's dmabuf (DMA_BUF_SYNC_WRITE) or into a DRM syncobj timeline point, and extracts client dmabuf fences via DMA_BUF export ioctls. Without that interop it must block.  
  根拠: ~/git/wlroots/render/vulkan/pass.c:539-615 ; ~/git/wlroots/render/vulkan/renderer.c:971-1060 (as of 2026-02-01)
- gamescope (BSD-2-Clause) composites with compute shaders, including blur, FSR/NIS/SGSR scaling and an RGB-to-NV12 conversion shader for capture.  
  根拠: https://api.github.com/repos/ValveSoftware/gamescope/contents/src/shaders ; https://raw.githubusercontent.com/ValveSoftware/gamescope/master/LICENSE (as of 2026-09-27)
- KWin gained basic Vulkan infrastructure in 2026, used for fast multi-GPU copies. A Vulkan compositing renderer is future work.  
  根拠: https://zamundaaa.github.io/wayland/2026/07/31/fixing-multi-gpu.html ; https://invent.kde.org/plasma/kwin/-/merge_requests/5602 (as of 2026-07-31)
- wgpu 30.0.1 has a VULKAN_EXTERNAL_MEMORY_DMA_BUF feature for importing dmabuf textures with explicit modifiers. The Features list has no external-semaphore or sync_fd feature.  
  根拠: https://docs.rs/wgpu/latest/wgpu/struct.Features.html (as of 2026-08-22)
- Latest crates: ash 0.38.0+1.3.281 (2024-04-01, the version Smithay uses), gpu-allocator 0.28.0, gpu-alloc 0.6.2, vk-mem 0.5.0, vulkano 0.35.2 (2025-08), wgpu 30.0.1.  
  根拠: crates.io API queries ; scratchpad/repos/smithay-upstream/Cargo.toml:31 (as of 2026-09-28)
- gpu-allocator 0.28 frees an empty memory block unless it is the last general block of its memory type. Allocations larger than the block size get a personal block that is freed immediately. Default blocks are 256 MiB (device) and 64 MiB (host). It exposes generate_report() with total_allocated_bytes/total_capacity_bytes and report_memory_leaks().  
  根拠: ~/.cargo/registry/src/*/gpu-allocator-0.28.0/src/vulkan/mod.rs:657-684, 921-972 ; src/lib.rs:439-449 (as of 2025-09-26)
- On your machine, Mesa 26.2.3 ANV (Vulkan 1.4.354) on the A770 exposes VK_EXT_image_drm_format_modifier, external_memory_dma_buf, queue_family_foreign, physical_device_drm, host_image_copy (feature on), memory_budget, KHR push_descriptor, synchronization2, dynamic_rendering, timeline_semaphore, external semaphore/fence fd, global_priority, descriptor_buffer, descriptor_heap, shader_object and graphics_pipeline_library.  
  根拠: local `vulkaninfo` run 2026-09-28 (as of 2026-09-28)
- ANV on your A770 supports LINEAR, X_TILED, 4_TILED, 4_TILED_DG2_RC_CCS (1 plane) and 4_TILED_DG2_RC_CCS_CC (2 planes) for B8G8R8A8_UNORM, A2R10G10B10 and R16G16B16A16_SFLOAT, with sampled, color-attachment and blend features, and dmabuf import both as render target and as sampled image.  
  根拠: scratchpad/modq.c probe output (vkGetPhysicalDeviceFormatProperties2 + VkDrmFormatModifierPropertiesList2EXT + vkGetPhysicalDeviceImageFormatProperties2 with DMA_BUF handle type) (as of 2026-09-28)
- Full ReBAR is active on your machine: heap 0 is 16288 MiB DEVICE_LOCAL and memory types 2 and 5 on it are DEVICE_LOCAL|HOST_VISIBLE|HOST_COHERENT.  
  根拠: scratchpad/modq.c probe output (vkGetPhysicalDeviceMemoryProperties) (as of 2026-09-28)
- The A770 runs on the i915 kernel driver here. The primary plane accepts XRGB/ARGB8888, 2101010 and FP16 (XBGR/ABGR16161616F) with the DG2 CCS and 4_TILED modifiers; Wayfire currently scans out XRGB8888 with 4_TILED_DG2_RC_CCS_CC. Connectors expose HDR_OUTPUT_METADATA, Colorspace (BT2020_RGB and others), 'max bpc' up to 12 and VRR_ENABLED. No plane COLOR_PIPELINE property is exposed.  
  根拠: local `drm_info` run and /sys/class/drm/card*/device/driver -> i915 (as of 2026-09-28)
- No Vulkan validation layers or lavapipe ICD are installed locally (only intel, intel_hasvk, nvidia and radeon ICDs). Reportedly, lavapipe only exposes dmabuf/modifier extensions when a real DRM device is present.  
  根拠: ls /usr/share/vulkan/icd.d /usr/share/vulkan/explicit_layer.d ; https://github.com/DisplayXR/displayxr-runtime/issues/1576 (as of 2026-09-28)
- Smithay's DRM layer has no handling for HDR_OUTPUT_METADATA, Colorspace or 'max bpc'. DrmCompositor::new picks the scanout format from an ordered color_formats list intersected with the renderer's formats.  
  根拠: grep of scratchpad/repos/smithay-upstream/src/backend/drm ; src/backend/drm/compositor/mod.rs:1110-1126, 1208 (as of 2026-09-25)

## Smithay status

### Provided

- Generic renderer traits: Renderer/RendererSuper, Frame, FrameContext, Bind<T>, Offscreen<T>, ImportMem/ImportMemWl, ImportDma/ImportDmaWl, ImportAll (blanket), ExportMem, Blit/BlitFrame, Texture/TextureMapping, ContextId (src/backend/renderer/mod.rs)
- RenderElement<R>/Element with underlying_storage (direct scanout), Kind (cursor), opaque regions, and framebuffer effects (is_framebuffer_effect/capture_framebuffer with a per-element UserDataMap cache; master only)
- OutputDamageTracker and DrmCompositor, generic over any R: Renderer + Bind<Dmabuf>, including plane assignment, cursor plane, direct scanout, GBM swapchain with buffer age, and IN_FENCE_FD from SyncPoint::export()
- SyncPoint/Fence trait (renderer-agnostic), DrmTimeline/DrmSyncPoint with sync_file import/export and eventfd, dmabuf commit blockers (implicit sync) and syncobj blockers
- linux-dmabuf v4 feedback (DmabufFeedbackBuilder takes only dev_t and formats), image-copy-capture and image-capture-source protocol plumbing, GBM allocator, udmabuf allocator (useful for tests), a Vulkan dmabuf allocator
- backend::vulkan Instance/PhysicalDevice (thin: DRM node lookup, format-modifier queries, driver info)
- renderer_test DummyRenderer for unit tests of element and damage logic

### Missing / partial

- No Vulkan Renderer on master. PR #2165 is an early, compute-based draft (rgba8 storage images, per-draw submits, todo!()s, CPU busy-wait in finish)
- No Vulkan Fence type in renderer::sync on master (only EGLFence and DrmSyncPoint)
- The generic Frame API cannot express meshes, multi-pass effects or color transforms. Effects must use renderer-specific extensions, as niri and cosmic do with GlesFrame
- No color management or HDR in the renderer traits (Color32F is plain premultiplied RGBA, no color description on textures or targets). No HDR_OUTPUT_METADATA/Colorspace/max-bpc handling in the DRM backend
- winit backend hard-requires EGL/GLES. The x11 backend pulls in backend_egl but presents allocator dmabufs, so it can host a Vulkan renderer
- MultiRenderer/multigpu only has a GBM+GLES backend (irrelevant for single-GPU kokeWM)
- ImportEgl/wl_drm has no Vulkan equivalent (not needed: modern Mesa clients and Xwayland use linux-dmabuf v4)

### Likely patches needed

- Probably none for the renderer itself: implement the traits in kokeWM's own crate. Prefer depending on Smithay master (git) over forking for this area
- Possibly: a way to annotate textures and targets with a color description for HDR without downcasting. Can live entirely inside kokeWM's element types; upstream only if you want generic elements (WaylandSurfaceRenderElement) to carry color info
- Possibly: DrmCompositor/DrmSurface hooks for HDR connector properties (HDR_OUTPUT_METADATA, Colorspace, max bpc) and for choosing FP16/10-bit color_formats per output mode (HDR area, not renderer)
- Possibly: when an element is a framebuffer effect on a scanout-capable output, DrmCompositor must keep rendering the primary plane. Verify the existing logic (it already rejects framebuffer effects for planes at compositor/mod.rs:1706-1708)
- If you adopt Smithay's upstream VulkanRenderer later: expect large churn in backend/vulkan and allocator/vulkan (PR #2165 moves allocator logic into backend/vulkan), so do not build on Smithay's vulkan module types now

## Prior art

### Smithay PR #2165 (Drakulix, feat/vulkan-renderer)
- Approach: Moves the Vulkan allocator into a general backend/vulkan device/image/format layer and adds renderer/vulkan implementing Renderer/Frame/Bind/ImportMem/ImportDma/ExportMem with compute pipelines (clear, texture) writing storage images. A timeline semaphore is optionally tied to a DRM timeline; host_image_copy is used for shm.
- Lessons: Shows the trait mapping is feasible. Also shows the pitfalls to avoid: per-draw submits (ids1024 flagged it in review), a CPU busy-wait in finish when there is no DRM timeline, rgba8-only targets (no FP16/HDR), no blending pipeline state. Watch it; do not depend on it yet.

### jay (Rust, not Smithay, GPL-3.0-only)
- Approach: ash + gpu-alloc. The whole frame arrives as a display list, is converted to ops, and runs in one command buffer with dynamic rendering and instanced quads (vertex pulling via buffer device address, specialization-constant pipelines). Passes go blend buffer (FP16) then an out pass for color conversion. PendingFrame retains all used resources until completion. Sync is sync_file into temporary semaphores and a timeline exported to a DRM syncobj with eventfd. Shm uploads are async on a transfer queue with CPU-worker memcpy. A bridge image is used when a dmabuf modifier cannot be a render target. Offline-compiled SPIR-V.
- Lessons: Closest architectural match to kokeWM's goals: explicit lifetimes, no main-thread blocking, HDR-ready linear blending. GPL-3.0-only means reuse ideas and structure, not code, unless kokeWM is GPL-3.0. Descriptor heap/buffer paths add complexity; push descriptors alone are enough for a compositor.

### wlroots render/vulkan (C, MIT, used by sway -Dvulkan)
- Approach: Render pass with an optional two-pass FP16 blend image and an output subpass (matrix + inverse EOTF or 3D LUT). Staging-buffer spans for shm uploads submitted before the render command buffer. A timeline semaphore for internal completion plus a SYNC_FD binary semaphore exported per submit. DMA_BUF export/import sync_file ioctls for implicit-sync interop. Syncobj timelines for explicit sync.
- Lessons: Mature, MIT-licensed reference for dmabuf import, format tables, the output transform shader and implicit-sync interop. Shaders and format tables can be ported with attribution. Its blocking fallbacks show what happens without sync_file interop; kokeWM should require the interop (kernel 7.x has it).

### gamescope (C++, BSD-2)
- Approach: Compute-shader composition over Vulkan with shaper plus 3D LUT colorimetry for HDR, blur shaders, FSR/NIS scaling, RGB-to-NV12 for PipeWire capture, and DRM plane scanout with KMS color properties.
- Lessons: Reference for HDR tone mapping (SDR-in-HDR, PQ output) and for a capture path that converts to NV12 on the GPU so capture never costs a CPU readback. Compute composition is fine for gamescope's few layers; for a desktop with many overlapping windows, graphics pipelines with hardware blending are simpler.

### niri / cosmic-comp (Smithay, GLES)
- Approach: Use Smithay's GlesRenderer. Blur and effects are implemented as framebuffer-effect elements that downcast to GlesFrame and issue GL directly. cosmic-comp uses the Smithay VulkanAllocator only for the X11 backend.
- Lessons: Confirms the pattern kokeWM should use: RenderElement<ConcreteRenderer> with renderer-specific inherent methods for effects. Also confirms that Smithay's generic Frame is not the extension point for effects.

### Otto (Smithay fork + Skia on Vulkan)
- Approach: A SkiaVkRenderer implementing Smithay renderer traits on top of the PR #2165 device layer, with dmabuf import/export, sync-file fences and retirement once Skia and the GPU are done. Plane scanout is disabled.
- Lessons: Skia gives rich 2D (text, paths) but adds an opaque C++ memory and sync layer, which conflicts with 'no leaks, measurable GPU memory'. Keep 2D UI (decorations, taskbar) in client processes or in simple textured quads rather than putting Skia in the core renderer.

### KWin
- Approach: Vulkan infrastructure added in 2026 for multi-GPU copies; a Vulkan renderer is planned but not done.
- Lessons: Even large teams stage Vulkan incrementally. Nothing reusable for kokeWM yet.

## Options

### A. Own Vulkan renderer crate implementing Smithay's traits (display-list Frame) + DrmCompositor (effort L, risk medium)
A kokeWM-owned library (koke-gpu + koke-render) built on ash + gpu-allocator, with a thin adapter implementing Renderer/Frame/Bind<Dmabuf>/ImportMem(Wl)/ImportDma(Wl)/Offscreen/ExportMem/Blit. Frame methods append to a display list; finish() records one command buffer, submits once, and returns an exportable sync_file-backed SyncPoint. Effects (blur, wobbly meshes, rounded corners, custom passes) are inherent methods on the concrete Frame, used by RenderElement<KokeRenderer> impls. DrmCompositor and OutputDamageTracker from Smithay master handle planes, damage and KMS.

Pros:
- Keeps Smithay's mature KMS plane assignment, direct scanout, cursor plane, damage tracking and surface-texture plumbing
- Full control over memory, sync and lifetimes (your core goals), testable in isolation
- No Smithay fork needed for the renderer; upstream churn stays in one small adapter module
- Can later swap internals or even adopt upstream VulkanRenderer pieces without touching elements

Cons:
- Must match Smithay Frame semantics exactly (transforms, src/dst rounding, damage/opaque handling, framebuffer-effect capture) or visual bugs appear
- Smithay's element types (WaylandSurfaceRenderElement) carry no color info; HDR needs kokeWM-side wrappers
- Still the full cost of writing a Vulkan compositor renderer

### B. Adopt and contribute to Smithay's upstream VulkanRenderer (PR #2165) (effort M, risk high)
Base kokeWM on the feat/vulkan-renderer branch (or a fork of it) and help finish it: graphics pipelines, a single submit per frame, FP16 targets, sync.

Pros:
- Ecosystem alignment (COSMIC wants it for HDR), shared maintenance long-term
- No duplicate device and allocator layers

Cons:
- Very early (compute-only, rgba8, todo!()s). The design is still being decided upstream (queue mutex, submission model under review)
- The API will churn heavily and your blur/wobbly/HDR needs may not match the maintainer's direction
- Timeline outside your control; the Smithay AI-contribution policy and review bandwidth apply

### C. Own renderer + own KMS presentation (jay-style), Smithay only for protocols (effort XL, risk high)
Skip DrmCompositor and OutputDamageTracker. Write a kokeWM output pipeline: scene graph to display list to Vulkan, plus your own atomic KMS commit, plane assignment, frame scheduling and VRR pacing.

Pros:
- Maximum freedom for HDR plane color pipelines, VRR pacing and capture scheduling
- No impedance mismatch with Smithay's immediate-mode Frame

Cons:
- Reimplements a lot of hard, bug-prone code (plane assignment, cursor plane, direct scanout, buffer age, atomic test commits, modeset recovery)
- Much larger scope before first pixels

### D. wgpu (with wgpu-hal escape hatches) (effort L, risk high)
Use wgpu 30 for rendering, dmabuf import via VULKAN_EXTERNAL_MEMORY_DMA_BUF, and raw Vulkan via as_hal for everything else.

Pros:
- Safe API, WGSL/naga shaders, a big ecosystem

Cons:
- No external semaphore / sync_file interop in wgpu, so explicit sync and KMS in-fences need hal hacks
- Hidden allocator and resource lifetimes (deferred destruction you cannot account for) undercut the 'no leaks' goal
- Cross-API abstraction you do not need (Vulkan-only, one GPU)

### E. vulkano (effort L, risk medium)
Use vulkano's safe wrappers and its sync/lifetime model.

Pros:
- Safety checks, a GpuFuture sync model

Cons:
- Opinionated sync and allocation that fights foreign dmabufs, external semaphores and syncobj interop
- Last release 0.35.2 (2025-08); heavy abstraction over what is a small, fixed set of Vulkan objects

## Protocols and interfaces

- P0 Vulkan 1.3 core features: timelineSemaphore, synchronization2, dynamicRendering (all true on ANV A770, verified)
- P0 VK_EXT_image_drm_format_modifier + VK_EXT_external_memory_dma_buf + VK_KHR_external_memory_fd: dmabuf import/export (verified). Smithay provides only the Dmabuf type and the GBM/Vulkan allocators; the renderer does the import
- P0 VK_EXT_queue_family_foreign: correct ownership/layout transitions for foreign dmabufs, preserving scanout contents for buffer-age damage (verified). Not wrapped by Smithay
- P0 VK_KHR_external_semaphore_fd (SYNC_FD import/export) + VK_KHR_external_fence_fd: sync_file interop (verified). Smithay only offers the Fence/SyncPoint trait; kokeWM implements a Vulkan fence
- P0 Kernel dma-buf DMA_BUF_IOCTL_EXPORT_SYNC_FILE / IMPORT_SYNC_FILE (Linux 6.0+) for implicit-sync interop. Smithay has blockers but no renderer-side import; kokeWM implements it (wlroots renderer.c:971-1060 pattern)
- P0 DRM syncobj (linux-drm-syncobj-v1 via Smithay drm_syncobj: DrmSyncPoint::{export_sync_file, import_sync_file, eventfd}). Provided by Smithay
- P0 KMS IN_FENCE_FD on planes. Provided by Smithay DrmCompositor when SyncPoint::export() returns Some
- P0 linux-dmabuf v4 feedback with renderer formats: Smithay DmabufFeedbackBuilder (renderer-agnostic); kokeWM supplies Vulkan-derived FormatSet
- P1 VK_KHR_push_descriptor: avoids descriptor pools and their fragmentation/leaks (verified). Not in Smithay
- P1 VK_EXT_memory_budget: memory accounting and leak tests (verified). Not in Smithay
- P1 VK_EXT_host_image_copy (verified hostImageCopy=true) or ReBAR direct writes for shm uploads; staging-buffer path as the baseline
- P1 VK_KHR_global_priority (high-priority graphics queue for the compositor; needs CAP_SYS_NICE or a permissive kernel policy); verified exposed
- P1 Separate transfer queue for async uploads (queue family ownership transfers), as jay does
- P2 VK_EXT_descriptor_buffer / descriptor_heap: not needed for a compositor's handful of textures per draw; skip
- P2 VK_EXT_graphics_pipeline_library / shader_object: only if user or plugin effects cause compile hitches; start with precompiled SPIR-V and a persisted VkPipelineCache
- P2 VK_EXT_calibrated_timestamps + timestamp queries: GPU time per frame for pacing/VRR telemetry (Tracy integration)

## Design sketch

Workspace layout (dependencies point one way, top to bottom):

crates/koke-gpu        (library; one sentence: "owns the Vulkan device and guarantees GPU objects outlive every submission that uses them")
  device.rs     GpuDevice::open(drm_render_node) -> Result<Arc<GpuDevice>, GpuError>   // picks A770 via VK_EXT_physical_device_drm, 1 gfx queue + optional transfer queue
  timeline.rs   struct GpuPoint(u64); struct Timeline { sem: vk::Semaphore, next: u64 }  fn completed() -> GpuPoint
  retire.rs     struct Retirement { pending: VecDeque<(GpuPoint, Garbage)> }  fn defer(point, garbage); fn collect(completed)
                enum Garbage { Image(..), Buffer(..), Memory(Allocation), ImageView(..), Semaphore(..), CommandBuffer(..) }
                Handles (Arc<ImageInner>) record `last_use: Cell<GpuPoint>`; Drop -> retire.defer(last_use, Garbage::Image)
  memory.rs     pub(crate) trait MemoryPool { fn alloc(&self, req, cat: MemoryCategory) -> Result<Block, MemError>; fn report(&self) -> MemoryReport }
                impl for gpu-allocator; MemoryCategory { ImportedDmabuf, ShmTexture, SceneBuffer, TransientPool, Staging, Capture, Pipeline }
                MemoryReport { per_category: [bytes; N], vk_budget: Vec<HeapBudget>, live_objects: ObjectCounts }
  external.rs   import_dmabuf(&Dmabuf, usage) -> Result<ForeignImage, ImportError>   // DRM_FORMAT_MODIFIER tiling, disjoint planes, dedicated alloc
                SyncFile(OwnedFd); fn import_wait(SyncFile) -> WaitSemaphore; fn export_signal() -> SyncFile
                dmabuf_fence::{export(&Dmabuf, Access) -> SyncFile, attach(&Dmabuf, Access, &SyncFile)}
  upload.rs     StagingRing (per-frame arena, sized by damage) + optional HostImageCopy path
  error.rs      thiserror enums (GpuError, ImportError, MemError); vk::Result wrapped, DEVICE_LOST surfaced distinctly

crates/koke-render     (library; "turns a list of compositing operations into GPU work for one target, in a defined color space")
  texture.rs    pub struct Texture (Arc) { kind: Imported | Shm | Internal, size, format, color: ColorDesc, has_alpha }
  target.rs     pub enum Target { Scanout(ForeignImage), Offscreen(Image), Capture(ForeignImage|Buffer) }
  color.rs      ColorDesc { primaries, transfer: Srgb|Gamma22|Pq|Linear|ExtLinear, luminance }; OutputEncoding
  ops.rs        pub enum DrawOp {
                  Quad { tex, src: RectF, dst: Rect, transform, alpha, clip: Option<RoundedRect>, filter },
                  Solid { dst, color: LinearRgba, clip },
                  Mesh { tex, vertices: MeshRef, alpha },                      // wobbly
                  CaptureBackdrop { region, slot: BackdropSlot },               // Smithay capture_framebuffer
                  Blur { slot, dst, params: BlurParams, clip },                 // dual kawase via transient pool
                  Custom { effect: EffectId, inputs, dst, params: Bytes },      // registered SPIR-V, validated layout
                }
  frame.rs      pub struct FrameRecorder { ops: Vec<DrawOp>, damage: Vec<Rect>, target, scene: SceneBufferRef }
  executor.rs   fn execute(recorder, &mut GpuContext) -> Result<Submitted { point: GpuPoint, done: SyncFile }, RenderError>
                  1 cmd buffer: acquire barriers (FOREIGN->gfx, preserve layout) -> render ops into FP16 scene buffer (damage-scissored)
                  -> encode pass scene->target (inverse EOTF / PQ, later 3D LUT) -> release barriers (gfx->FOREIGN) -> vkQueueSubmit2
  pools.rs      TransientPool { buckets by (format, w.next_multiple_of(64), h...) ; evict unused > N frames; budget bytes }
  effects.rs    EffectRegistry { register(EffectDesc{spirv, push_layout, inputs}) -> EffectId }  // future plugin boundary: data, not code
  pipelines.rs  Precompiled SPIR-V (build.rs via shaderc, or committed .spv), all pipelines created at startup, specialization constants

src/render/smithay_adapter.rs (application layer, pub(crate); the ONLY place that knows both Smithay and koke-render)
  pub struct KokeRenderer { core: koke_render::Renderer }  impl RendererSuper/Renderer, Bind<Dmabuf>, Bind<OffscreenImage>, Offscreen<OffscreenImage>,
    ImportMem, ImportMemWl, ImportDma, ImportDmaWl, ExportMem, Blit
  pub struct KokeFrame<'a,'b> { rec: FrameRecorder }  impl Frame: clear/draw_solid/render_texture_from_to -> rec.push(DrawOp::..)
    finish() -> executor::execute -> SyncPoint::from(VkSyncFence { sync_file, point, device })   // Fence: is_signaled via counter, export() -> dup(sync_file)
    inherent: draw_mesh(), blur_backdrop(), custom_pass(), set_clip()   // used by kokeWM elements only
  impl Fence for VkSyncFence (exportable = true, so DrmCompositor always gets IN_FENCE_FD)

src/render/elements/*  (application) WindowElement, DecorationElement, BlurElement(is_framebuffer_effect=true), WobblyElement(mesh) : RenderElement<KokeRenderer>

Per-frame data flow:
  client commit -> Smithay dmabuf/syncobj blocker (CPU-side readiness, no GPU wait needed) -> import_surface_tree(renderer) (cache keyed by WeakDmabuf, pruned every frame)
  -> build elements (front-to-back) -> DrmCompositor::render_frame(&mut KokeRenderer, &elements) -> planes assigned; primary: bind GBM dmabuf -> KokeFrame
  -> element.draw() pushes DrawOps -> finish(): one submit, signal timeline point P + SYNC_FD
  -> sync_file: (a) SyncPoint -> IN_FENCE_FD, (b) attach to sampled client dmabufs (READ) and to the scanout buffer (WRITE), (c) DrmSyncPoint::import_sync_file for explicit-sync release points
  -> calloop Generic(sync_file fd, readable) -> renderer.retire(): Retirement::collect(completed) frees garbage, returns transient images to the pool, runs pool eviction.

Screen capture (no frame drops): capture targets are rendered or blitted after the output submit on the same queue, never with CPU readback on the main loop. The PipeWire dmabuf path does a Blit or an encode pass into the capture buffer (SDR tone-map when the output is HDR; optional compute RGB-to-NV12). Per-window capture renders that window's elements into an Offscreen target.

Testing seams: koke-render's executor takes `&mut dyn GpuContext`-like internals only inside the crate. Public tests drive FrameRecorder -> execute on a real device (A770) with offscreen targets and read back via ExportMem. Op-building and damage logic are pure and unit-testable without a GPU.

## Pitfalls

- Blocking the event loop: never call vkQueueWaitIdle, vkWaitSemaphores or SyncPoint::wait on the main thread. The Smithay draft busy-waits in Frame::finish (smithay-vkrenderer/src/backend/renderer/vulkan/mod.rs:914-925), and DrmCompositor CPU-waits if SyncPoint::export() returns None (drm/compositor/mod.rs:767-776).
- Implicit sync is not automatic in Vulkan for foreign dmabufs (unlike Mesa GL). You must export and import sync_files on client and scanout dmabufs (wlroots renderer.c:971-1060, jay renderer.rs:2012-2059). Otherwise expect tearing or garbage with implicit-sync clients and with capture consumers.
- Using initialLayout/oldLayout UNDEFINED on a GBM scanout buffer discards its contents. That silently breaks buffer-age partial damage. Use QUEUE_FAMILY_FOREIGN_EXT acquire with a preserving layout, and track 'contents undefined' per image as jay does (renderer.rs:2090-2105).
- Per-draw command buffers and submits (as in the Smithay draft) cost CPU time and add sync overhead. Batch the whole frame into one submit.
- Resource lifetime: Smithay keeps textures in surface user data and in WeakDmabuf-keyed caches. Texture Drop must defer destruction until the last-use timeline point, and dead dmabuf cache entries must be pruned every frame, or you get use-after-free or leaks.
- Transient buffer churn: blur and effect intermediates sized by per-frame damage cause reallocation storms, or unbounded pools if never freed (the exact Wayfire issue you patched). Quantize sizes, evict by frame age, enforce a byte budget, and account per category.
- gpu-allocator keeps one empty 256 MiB device block per memory type forever (by design). Leak tests must compare against a post-warm-up baseline, or you should shrink AllocationSizes.
- Blending in linear light changes how translucent windows, shadows and antialiased edges look compared with GLES compositors (Wayfire blends gamma-encoded values). Straight versus premultiplied alpha conversions must happen around EOTF decoding (see jay tex.frag). Decide the look deliberately.
- Direct scanout of client buffers bypasses the color pipeline. On HDR outputs only allow it when the buffer's color description matches the output's.
- DG2 compressed modifiers (RC_CCS, RC_CCS_CC) are renderable and sampleable on your ANV (verified). They require device-local memory and are not CPU-mappable, so capture/PipeWire consumers that need LINEAR must get a separate blit target.
- Smithay's winit backend is EGL-only. For nested development use the x11 backend (DRI3 dmabuf present) running on your Wayfire/Xwayland session, or a headless/offscreen harness.
- Framebuffer effects (Smithay capture_framebuffer) are on master only, not 0.7.0. Pin Smithay by git rev and update deliberately.
- Device lost or GPU reset: detect VK_ERROR_DEVICE_LOST, recreate the renderer and let Smithay re-import through a new ContextId. Test this path early.
- Shader compilation hitches: precompile SPIR-V at build time, create every pipeline at startup (use specialization constants rather than many variants), and persist a VkPipelineCache.
- License: jay is GPL-3.0-only. Copying its code makes kokeWM GPL-3.0; wlroots (MIT) and gamescope (BSD-2) code can be ported with attribution.
- ash 0.38 is from 2024-04 (headers 1.3.281). It covers everything needed here; do not chase descriptor_heap (needs 1.4 headers / jay-ash) without a measured need.

## Test strategy

Layered and TDD-friendly.

(1) Pure unit tests with no GPU: DrawOp building from Smithay Frame calls (transform, src/dst rounding, damage clipping, opaque culling), TransientPool bucketing and eviction policy, Retirement ordering (garbage is released only when the completed point is at or past its point), color math (EOTF/inverse EOTF round-trips, PQ reference values), and format/modifier negotiation tables. Smithay's renderer_test DummyRenderer can cover element and damage logic.

(2) GPU integration tests on the A770 (feature-gated `gpu-tests`, run locally): render op lists into Offscreen FP16/8-bit targets and read back via ExportMem, compared against golden images with a tolerance (quads, transforms, alpha, rounded clip, blur kernel, mesh). Import dmabufs created with Smithay's GbmAllocator and udmabuf allocator (LINEAR, 4_TILED, RC_CCS) and verify sampling. Check sync_file interop by having a second queue or submit write a dmabuf and verifying the renderer waits.

(3) Leak and lifetime tests: open and close 1000 textures, dmabuf imports and blur regions of random sizes. After retire() and warm-up, MemoryReport per category and VK_EXT_memory_budget usage must return to baseline, and live-object counters must reach zero. Run under VK_LAYER_KHRONOS_validation (object tracking, sync validation) so any leaked VkObject is reported at device destroy.

(4) Soak and perf: a nested x11-backend session or TTY with scripted clients (weston-simple-dmabuf-feedback, vkcube, a shm spammer, mpv) for hours. Track per-frame CPU and GPU time with calibrated timestamps (Tracy), with zero main-loop waits above 1 ms. Fault injection: simulate VK_ERROR_DEVICE_LOST and OOM from the allocator.

Tooling to ask the user to install: vulkan-validation-layers and (optionally) lavapipe/vulkan-swrast. Note that lavapipe does not expose dmabuf/modifier extensions without a real DRM device, so the dmabuf tests stay on real hardware.

## Open questions for user

- What license will kokeWM use? If GPL-3.0 is acceptable, parts of jay's Vulkan backend can be reused directly; otherwise only ideas from jay, and code only from wlroots (MIT), gamescope (BSD-2) and Smithay (MIT).
- Are you OK with linear-light blending (the correct choice, required for HDR), even though translucency and shadows will look slightly different from Wayfire's gamma-space blending?
- HDR scope for the first HDR milestone: per-output PQ/BT.2020 with SDR content at a configurable reference white (e.g. 203 nits), with an FP16 or 10-bit scanout? Or also ICC/3D-LUT calibration early?
- Do you want to track or contribute to Smithay's upstream VulkanRenderer (PR #2165), or keep kokeWM's renderer fully independent and only revisit upstream later?
- Nested development: is running kokeWM as an X11 window under your Wayfire session (Smithay x11 backend) acceptable, or do you want a Vulkan-WSI Wayland nested backend (extra work)?
- Should decorations, taskbar and launcher be drawn by separate client processes (the recommended way to keep the renderer small, with no text or vector library in the core), or rendered inside the compositor?
- May I ask you to install vulkan-validation-layers (and optionally Tracy) for development and leak testing?
- For screen capture: is NV12/YUV conversion on the GPU for PipeWire needed from the start (lower bandwidth for OBS and browsers), or is RGBA dmabuf enough initially?
