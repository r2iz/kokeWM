# Extensibility / plugin architecture (future C# WM-policy + decoration plugins) and desktop-shell components (customizable SSD, taskbar, Launchpad/Spotlight launcher) for kokeWM

確信度: **medium**

## Executive summary

Recommendation: build the plugin boundary now as a policy contract. Do not build a plugin host yet. Design the contract as a transactional, message-shaped state machine, modelled on river-window-management-v1's manage/render sequences: the policy receives snapshots plus deltas and replies with a batch of commands. It must be allowed to answer late. Ship a built-in Rust FloatingPolicy behind that trait first; the core never learns what implements it.

For C#, the only option that meets both of your goals (expressive, and cannot take down the session) is an out-of-process policy host. Talk to it over a Unix socket with a versioned protobuf/gRPC schema; .NET's gRPC-over-UDS support is first-class. Give every step a deadline, fall back to the built-in policy on timeout, and resync full state on reconnect, as river does.

In-process .NET is a poor fit for a compositor:
- An unhandled exception terminates the host process.
- There is one CoreCLR per process and it cannot be unloaded, and NativeAOT libraries cannot be dlclose'd.
- GC pauses land on the compositor thread.

WebAssembly (wasmtime + WIT) gives real sandboxing: epoch interruption stops runaway code, and plugins can be reloaded. It suits small per-frame hooks such as custom animation curves or wobble deformations. But C# to WASI components (componentize-dotnet) is still a preview: 0.8.0-preview, June 2026, with a 15-month gap before that release. Treat it as a later option, not the C# path.

Everything per-frame stays in the compositor: animation ticking, wobbly physics, blur, shaders, pointer drags and keybinding matching. The policy only picks targets, triggers and parameters.

Decorations are best expressed as a declarative DecorationSpec that the compositor renders in Vulkan at each output's own scale. That handles mixed fractional scaling and GPU memory cleanly. Constrained shader snippets (niri's pattern) and external decoration surfaces (river_decoration_v1 / snowcap_decoration_v1) are later extensions.

Taskbar and launcher should be separate layer-shell clients. The protocols they need:
- Smithay master provides: wlr-layer-shell, xdg-activation, ext-foreign-toplevel-list, ext-image-capture-source/copy-capture (with toplevel sources), xdg-toplevel-icon, ext-background-effect.
- You must write yourself: wlr-foreign-toplevel-management (the upstream ext management protocols are still draft MRs) and ext-workspace-v1.

Be aware that libadwaita apps always draw their own decorations, so 'customizable decorations' can never be uniform across all apps.

## Recommendation

Phase it:

**M0–M2: option A only.**
- Create a `koke-wm-contract` crate: plain data types plus a `WmPolicy` trait with a Ready/Pending reply.
- Ship `FloatingPolicy` as the only implementation.
- Build the core transaction engine against a `FakePolicy` that can delay, time out or "crash".
- Write the contract as serde-able data (not callbacks into core state) so it can later be serialized unchanged.

**Keep all of these in the compositor, permanently:**
- keybinding matching, including IME interplay
- pointer/touch grabs, interactive move/resize, wobbly physics
- the animation clock and tweening, blur/shadows/shaders
- decoration rendering and hit-testing
- GPU resource ownership

The policy only says what should happen: target geometry, stacking, focus, workspace, DecorationSpec, and EffectTrigger such as {kind: Open|Close|Minimize|WorkspaceSwitch|Custom(name), curve, duration}. The compositor decides how to animate it.

**Later: option B for C#.**
- Add a `koke-policy-remote` adapter plus a C# SDK.
- Transport is a Unix socket carrying a bidirectional gRPC stream or length-prefixed protobuf.
- Follow river's manage/render sequence semantics, with deadlines (~50–100 ms) and automatic fallback to `FloatingPolicy`.
- On (re)connect, send full state.
- Gate the socket to processes the compositor spawned (it passes the fd).

**Only if per-frame customization is really wanted: option D.**
- Wasm hooks for curves/deforms/decoration layout, plus niri-style shader snippets compiled and validated by the core.

**Reject C and E.** In-process .NET or native plugins contradict "a plugin must not take down the session" and "no leaks".

**Decorations:**
- P0: compositor-rendered declarative `DecorationSpec` (title bar height, button set and order, fonts, colors, corner radius, shadow, blur-behind, per-state variants; hit regions mapped to actions), rendered in Vulkan per output scale.
- P2: shader snippets and external decoration surfaces (river_decoration_v1 / snowcap-like, with `sync_next_commit`).
- Negotiate SSD through both xdg-decoration and the KDE server-decoration protocol (GTK still uses the KDE one).
- Accept that libadwaita apps stay CSD.

**Shell:**
- Taskbar and launcher are separate layer-shell clients.
- Start with existing tools: Waybar's wlr/taskbar module plus fuzzel/walker/anyrun for the launcher.
- Later write kokeWM's own shell process (Rust, or C# once the SDK exists) using standard protocols wherever possible, plus kokeWM IPC for what the standards lack.
- Implement wlr-foreign-toplevel-management and ext-workspace in-tree.

## Verified facts

- river 0.4 moves all WM policy (position/size, bindings, focus, decorations, shell graphics) into a separate client via river-window-management-v1, and states the protocol is stable ('We do not break window managers').  
  根拠: river at fd5ea7f: README.md:36-49 (as of 2026-09-23)
- river_window_manager_v1 (version 6) splits state into 'window management state' (changed only inside manage_start/manage_finish) and 'rendering state' (applied atomically at render_finish); the loop is manage sequence -> configures to windows -> render sequence.  
  根拠: river at fd5ea7f: protocol/river-window-management-v1.xml:37-110 (as of 2026-09-23)
- river waits at most 100 ms for in-flight configures before starting the render sequence anyway ('timeout occurred, some imperfect frames may be shown').  
  根拠: river at fd5ea7f: river/WindowManager.zig:380-405 (as of 2026-09-23)
- If the river WM client disconnects, outputs, seats and windows are made inert and survive. Only one WM may bind (others get 'unavailable'). A newly bound WM triggers dirtyWindowing() and receives the full state, which is what makes WM hot-swap possible.  
  根拠: river at fd5ea7f: river/WindowManager.zig:110-160 (as of 2026-09-23)
- river's protocol covers decorations in three ways: compositor-drawn borders (set_borders, RGBA + width), WM-client-rendered decoration surfaces above or below the window (get_decoration_above/below -> river_decoration_v1 with set_offset and sync_next_commit), and WM shell surfaces placed in a render list (river_node_v1).  
  根拠: river at fd5ea7f: protocol/river-window-management-v1.xml:611-700,1195-1300 (as of 2026-09-23)
- In river, interactive move/resize is run by the WM: op_start_pointer, then op_delta events (each followed by a manage sequence), then op_end. The WM therefore sits on the per-motion path during drags.  
  根拠: river at fd5ea7f: protocol/river-window-management-v1.xml:1728-1800 (as of 2026-09-23)
- In river, keybindings are registered ahead of time (river_xkb_binding_v1). The compositor matches keys and sends pressed/released events; matched keys are not delivered to the focused client. There is no per-key round trip.  
  根拠: river at fd5ea7f: protocol/river-xkb-bindings-v1.xml:79-165 (as of 2026-09-23)
- Isaac Freund's blog: the protocol avoids a round trip with the WM every frame, so GC'd or slow languages don't hurt latency. Simple animations work; complex effects such as wobbly windows are out of scope for now.  
  根拠: https://isaacfreund.com/blog/river-window-management/ (as of 2026-09-28)
- Pinnacle exposes a gRPC API (tonic/tokio, protobuf packages versioned pinnacle.*.v1). RPCs are forwarded as boxed closures over a calloop channel (StateFnSender) and run with &mut State on the compositor thread. The API is fine-grained: separate getters such as GetTitle, GetLoc and GetSize, plus a streamed Layout RPC.  
  根拠: pinnacle, the upstream source as of 2026-06-27: src/api.rs:26-60; api/protobuf/pinnacle/window/v1/window.proto:216-249; api/protobuf/pinnacle/layout/v1/layout.proto:61-63 (as of 2026-06-27)
- Pinnacle and niri use blocker-based transactions with a 150 ms timeout so windows don't hang (Smithay compositor::Blocker).  
  根拠: the upstream sources read on 2026-09-26: pinnacle src/util/transaction.rs:1-40; Smithay src/wayland/compositor/mod.rs:121,547-554 (as of 2026-09-26)
- Pinnacle's snowcap_decoration_v1 protocol lets an external client (iced-based) draw server-side decorations as a wl_surface bound to an ext_foreign_toplevel_handle_v1, with set_location and set_bounds, where bounds extend the effective toplevel geometry.  
  根拠: pinnacle, the upstream source as of 2026-06-27: snowcap/snowcap-protocols/protocol/snowcap-decoration-v1.xml:39-57,99-120 (as of 2026-06-27)
- cosmic-comp draws its SSD headers inside the compositor with iced on the CPU (iced_tiny_skia) into MemoryRenderBuffers cached per scale factor, in a HashMap keyed by OrderedFloat scale.  
  根拠: cosmic-comp, the upstream source read on 2026-09-22: src/utils/iced/mod.rs:25,190,1010 (as of 2026-09-22)
- niri lets users supply GLSL snippets for open/close/resize animations. It falls back to the default or last working shader if compilation fails, and gives no backwards-compatibility guarantee for the shader interface.  
  根拠: niri, the upstream source read on 2026-09-25: docs/wiki/Configuration:-Animations.md:182-196 (as of 2026-09-25)
- niri IPC is newline-delimited JSON over a Unix socket. The event stream sends the full state up front; the niri-ipc crate is not semver-stable (pin an exact version).  
  根拠: niri, the upstream source read on 2026-09-25: niri-ipc/src/lib.rs:30-44,101-115 (as of 2026-09-25)
- Jay loads its config as an in-process shared library through a tiny versioned C ABI (ConfigEntry{version, init, unref, handle_msg}) carrying bincode-serialized messages. It reloads by dlopen'ing /proc/self/fd/N to get around glibc's library caching.  
  根拠: jay, the upstream source read on 2026-09-28: jay-config/src/_private.rs:22-35; src/config.rs:375-400 (as of 2026-09-28)
- Wayfire plugins are C++ shared objects checked against a date-based ABI constant (WAYFIRE_API_ABI_VERSION 2026'05'07). A mismatch refuses the load.  
  根拠: ~/git/wayfire-github/src/api/wayfire/plugin.hpp:110-115; src/core/plugin-loader.cpp:107-110 (as of 2026-09-28)
- Hyprland plugins must be built against the exact Hyprland headers (hyprpm checks a hash of the git commit and core library versions), and incompatible plugins can crash the compositor. The plugin docs cover 'Using Function Hooks' and 'Accessing private members'.  
  根拠: https://github.com/hyprwm/Hyprland/discussions/12232 ; https://wiki.hypr.land/Plugins/Development/Advanced/ (as of 2026-09-28)
- NativeAOT shared libraries cannot be unloaded (dlclose unsupported). Each NativeAOT library brings its own GC heap, background GC threads and finalizer thread; a .NET team member suggested about 5 per process is fine and about 25 is too many.  
  根拠: https://learn.microsoft.com/en-us/dotnet/core/deploying/native-aot/libraries ; https://github.com/dotnet/runtime/discussions/102048 (as of 2026-09-28)
- With hostfxr native hosting (netcorehost), only one .NET runtime can be loaded per process and loaded managed components cannot be unloaded.  
  根拠: https://github.com/dotnet/runtime/blob/main/docs/design/features/native-hosting.md ; crates.io netcorehost 0.22.0 (2026-07-26) (as of 2026-09-28)
- In .NET, unhandled exceptions on the main thread or on threads that entered the runtime from unmanaged code terminate the application.  
  根拠: https://learn.microsoft.com/en-us/dotnet/standard/threading/exceptions-in-managed-threads (as of 2026-03-13)
- .NET GC must stop all managed threads to reclaim memory. SustainedLowLatency only suppresses foreground gen2 collections; gen0/gen1 pauses remain.  
  根拠: https://learn.microsoft.com/en-us/dotnet/standard/garbage-collection/latency (as of 2026-03-30)
- componentize-dotnet (C# to WASI 0.2 component) is still a prerelease: v0.8.0-preview00011 on 2026-06-12, previous v0.7.0-preview00010 on 2025-03-20. It requires the .NET 10 SDK and NativeAOT-LLVM, and its README says the underlying tech is 'under heavy development'.  
  根拠: https://api.github.com/repos/bytecodealliance/componentize-dotnet/releases ; https://github.com/bytecodealliance/componentize-dotnet (as of 2026-09-28)
- WASI 0.3.0 (native async in the component model) was released 2026-06-11; Wasmtime 46+ implements it. Latest wasmtime on crates.io is 49.0.1 (2026-09-24).  
  根拠: https://bytecodealliance.org/articles/WASI-0.3 ; https://wasi.dev/releases/wasi-p3 ; crates.io API (as of 2026-09-28)
- Wasmtime offers fuel metering and the cheaper epoch-based interruption (reported 2-3x faster than fuel) for stopping runaway guest code.  
  根拠: https://docs.wasmtime.dev/api/wasmtime/struct.Config.html (as of 2026-09-28)
- .NET gRPC clients support Unix domain sockets via SocketsHttpHandler.ConnectCallback, and Kestrel can listen on UDS.  
  根拠: https://learn.microsoft.com/en-us/aspnet/core/grpc/interprocess-uds (as of 2026-09-28)
- WaylandSharp is a C# source generator for Wayland client bindings only (no server side).  
  根拠: https://github.com/X9VoiD/WaylandSharp (as of 2026-09-28)
- ext-foreign-toplevel-list-v1 is intentionally minimal (list only, no activate/minimize). Upstream management and state protocols are still open drafts: MR 156 'foreign-toplevel-management', MR 196 'foreign-toplevel-state'. An icon event for the list is MR 451, and a v2 of the list is MR 529 (opened 2026-08-26).  
  根拠: wayland-protocols, the upstream source read on 2026-09-28: staging/ext-foreign-toplevel-list/ext-foreign-toplevel-list-v1.xml:31-52 ; https://gitlab.freedesktop.org/api/v4/projects/wayland%2Fwayland-protocols/merge_requests?state=opened&search=toplevel (as of 2026-09-28)
- Waybar's wlr/taskbar module binds zwlr_foreign_toplevel_manager_v1 (and ext_workspace_manager_v1). nwg-dock only fully supports Sway and Hyprland through their IPC and runs in a degraded mode on other compositors.  
  根拠: https://github.com/Alexays/Waybar/blob/master/src/modules/wlr/taskbar.cpp ; https://lib.rs/crates/nwg-dock (as of 2026-09-28)
- Smithay master (928d4a9b, 2026-09-26) includes background_effect (added 2026-02-04), image_capture_source with toplevel sources, image_copy_capture (added 2026-01-10), foreign_toplevel_list, xdg_activation, xdg_toplevel_icon, xdg_toplevel_tag, wlr_layer, xdg decoration and kde server-decoration. The crates.io smithay 0.7.0 lacks background_effect, image_capture_source and image_copy_capture.  
  根拠: smithay-upstream/src/wayland/ (ls); git log --diff-filter=A (2608eb12, 1602f961); ~/.cargo/registry/src/*/smithay-0.7.0/src/wayland (ls) (as of 2026-09-26)
- Smithay has no wlr-foreign-toplevel-management or ext-workspace implementation. niri and pinnacle each carry their own (src/protocols/foreign_toplevel.rs, ext_workspace.rs); cosmic-comp uses its own cosmic toplevel/workspace protocols.  
  根拠: the upstream sources read on 2026-09-28: niri src/protocols/ ; pinnacle src/protocol/ ; cosmic-comp src/wayland/protocols/ (as of 2026-09-28)
- Smithay protocol states support per-client global filters (new_with_filter) for layer-shell, xdg/kde decoration, foreign-toplevel-list, image capture, etc.; cosmic-comp gates privileged globals with can_view filters and client_has_no_security_context.  
  根拠: smithay-upstream/src/wayland/shell/wlr_layer/mod.rs:226, foreign_toplevel_list/mod.rs:307, image_copy_capture/mod.rs:912; cosmic-comp/src/wayland/protocols/toplevel_management.rs:164-166, src/state.rs:643 (as of 2026-09-26)
- GTK's move from the KDE server-decoration protocol to xdg-decoration is still an open MR (GNOME/gtk !6398, state 'opened').  
  根拠: https://gitlab.gnome.org/api/v4/projects/GNOME%2Fgtk/merge_requests/6398 (as of 2026-09-28)
- Anvil's SSD is a toy (solid-color header and buttons). Smithay provides no decoration or text renderer.  
  根拠: Smithay, the upstream source read on 2026-09-26: anvil/src/shell/ssd.rs:1-45 (as of 2026-09-26)
- ext-background-effect-v1 (staging) lets a client ask for blur behind a region (set_blur_region); xx-hotkey-v1 (experimental, 2026-09) lets a client bind its own global hotkeys, with the compositor as arbiter.  
  根拠: wayland-protocols 1.49: staging/ext-background-effect/ext-background-effect-v1.xml:29-110 ; experimental/xx-hotkey/xx-hotkey-v1.xml (as of 2026-09-09)
- Zellij runs wasm plugins in wasmtime (optionally with the Winch single-pass compiler), passes protobuf messages between host and plugin, and has a runtime permission system.  
  根拠: https://zellij.dev/news/session-manager-protobuffs/ ; https://zellij.dev/documentation/plugins.html (as of 2026-09-28)

## Smithay status

### Provided

- wlr-layer-shell (wayland/shell/wlr_layer), with new_with_filter for privileged gating
- xdg-decoration (wayland/shell/xdg/decoration.rs) and org_kde_kwin_server_decoration (wayland/shell/kde), used to negotiate SSD
- ext-foreign-toplevel-list-v1 (wayland/foreign_toplevel_list)
- xdg-activation-v1 (wayland/xdg_activation), used when a launcher or taskbar focuses a window
- xdg-toplevel-icon-v1 (wayland/xdg_toplevel_icon), giving icons for an in-compositor taskbar or window switcher
- xdg-toplevel-tag-v1, for stable window-rule keys
- ext-image-capture-source-v1 including toplevel sources, and ext-image-copy-capture-v1, for per-window thumbnails and per-window capture (master only, since 2026-01)
- ext-background-effect-v1 (master only, since 2026-02), so taskbar/launcher clients can ask for blur
- xdg-dialog-v1 (shell/xdg/dialog.rs), for modal placement in a floating policy
- security-context-v1, for separating sandboxed from privileged clients
- compositor::Blocker / Barrier, the building block for transactions (niri/pinnacle use it)
- calloop event loop plus channels, for bridging an IPC thread to the compositor thread (pinnacle's pattern)

### Missing / partial

- wlr-foreign-toplevel-management-v1 (taskbar activate/minimize/close): not in Smithay, implement in-tree (niri and pinnacle each have ~1 file). Bindings are in the wayland-protocols-wlr crate.
- ext-workspace-v1: not in Smithay; niri and pinnacle have in-tree implementations
- Any plugin, IPC or policy infrastructure (by design; this is application-layer work)
- An SSD renderer, text shaping/raster and an icon/theme loader: nothing usable (anvil's is a solid-color toy); must be built on the kokeWM Vulkan renderer
- smithay 0.7.0 on crates.io lacks background_effect and image capture, so depend on git master (pinned rev)

### Likely patches needed

- None required for the plugin/policy architecture itself. Keep it entirely in kokeWM crates; it does not justify a fork.
- Optional upstream contributions, not fork patches: wlr-foreign-toplevel-management and ext-workspace handler modules (ideally shared with niri/pinnacle)
- If external decoration surfaces are added later (river_decoration_v1-like), only a custom role and commit syncing via Blocker are needed, which the public API already supports

## Prior art

### river 0.4 (river-window-management-v1)
- Approach: The whole WM policy runs in a separate Wayland client. Globally double-buffered manage/render sequences, a 100 ms configure timeout, keybindings and pointer bindings registered ahead of time, WM-rendered decoration and shell surfaces, and hot-swap by rebinding with a full-state resync.
- Lessons: Best reference for the shape of the contract: transactions, the manage vs render split, 'policy may be slow but never per-frame'. Weaknesses for kokeWM: the WM drives pointer ops per motion (op_delta), which conflicts with compositor-side wobbly and drag animations; there is no animation/effect vocabulary; with no WM connected, windows are simply unmanaged. kokeWM should keep drags and animations in the compositor and always have a built-in fallback policy.

### Pinnacle (Smithay, gRPC API, Lua/Rust clients, snowcap)
- Approach: tonic gRPC over a Unix socket; each RPC becomes a closure run on the calloop thread. Streams carry signals, keybinds and layout. The config is a separate process. snowcap_decoration_v1 lets an iced client draw SSD keyed by an ext-foreign-toplevel handle.
- Lessons: Shows gRPC is workable and client-friendly (C# gRPC is first-class). But the fine-grained imperative RPCs (GetTitle, SetGeometry, ...) are chatty and non-atomic, so prefer snapshot + delta + batched commands. The hybrid model (RPC for policy, a Wayland protocol for surfaces keyed by foreign-toplevel identifier) is a good template for plugin-rendered decorations later.

### niri (IPC + custom shaders)
- Approach: JSON-lines IPC for query, action and event stream (full state first); no WM plugins. User GLSL snippets for open/close/resize animations, with a fallback on compile failure and an explicitly unstable interface.
- Lessons: The event stream with full initial state suits external shells and bars. The shader-snippet pattern (a fixed prologue/epilogue, a user function in the middle) is the safest way to let users or plugins change per-frame visuals without giving them the GPU.

### Jay (config as dlopen'd Rust cdylib)
- Approach: A minimal versioned C ABI of 4 function pointers carrying serialized messages (bincode); a reload trick via /proc/self/fd; catch_unwind on the client side.
- Lessons: A message-passing ABI makes in-process and out-of-process transports interchangeable. A NativeAOT C# library could export the same 3-4 entry points with [UnmanagedCallersOnly]. But a crash in the library is still a compositor crash, and NativeAOT cannot be unloaded, so in-process C# gives up the 'must not take down the session' requirement.

### Wayfire C++ plugins (your daily driver)
- Approach: In-process C++ .so with a date-based ABI constant; full access to internals (transformers, render hooks, signals).
- Lessons: Maximum expressiveness, but plugins share the compositor's fate and its memory. Your own blur-plugin buffer-pool fix shows that a plugin owning GPU resources is where leaks come from. kokeWM should keep GPU resource ownership in the core; plugins describe, the core allocates and frees.

### Hyprland plugins
- Approach: C++ .so loaded via hyprpm, built against exact headers (hash check); function hooks/trampolines into private internals.
- Lessons: The textbook case of ABI fragility: every compositor update breaks plugins, and a mismatch or plugin bug crashes the session. Avoid.

### KWin scripts / effects
- Approach: JS/QML scripts for WM policy and a declarative animate() API for effects; QML SceneEffect; performance-critical effects stay C++ in-process.
- Lessons: Confirms the split: policy and simple animations in a high-level language, heavy per-frame effects native in-compositor. A declarative animation vocabulary (animate(window, {type, from, to, curve, duration})) is a good model for kokeWM's policy-to-FX triggers.

### cosmic-comp SSD
- Approach: iced widgets rendered on the CPU (tiny-skia) into per-scale MemoryRenderBuffers inside the compositor; a panel and launcher run as separate processes.
- Lessons: In-compositor SSD rendered at each output scale solves fractional-scale sharpness. The per-scale cache needs explicit eviction on output removal or scale change, or it becomes a slow leak. CPU raster plus upload is simple, but a Vulkan-native renderer fits kokeWM better.

### Zellij (wasm plugins)
- Approach: wasmtime plus protobuf messages plus runtime permissions; plugins in any wasm language.
- Lessons: Proves that a wasm plugin host with a permission model and protobuf messages is maintainable by a small team. The same protobuf schema could serve both wasm and out-of-process transports.

## Options

### A. Built-in Rust policy behind a transactional trait (no plugin host yet) (effort S, risk low)
Define a koke-wm-contract crate (events, snapshots, command batches, DecorationSpec, EffectTrigger) and a WmPolicy trait whose reply may be Ready or Pending. Ship FloatingPolicy (macOS/Windows-like stacking, focus-on-click, workspaces, snapping later) as the only implementation. The core owns transactions, deadlines, animation, input grabs and rendering.

Pros:
- Zero plugin runtime risk; fully testable with pure unit tests
- Pending/deadline semantics exercised from day 1 with a fake delayed policy, so a remote policy later is a drop-in
- Matches the CLAUDE.md principles: trait at the boundary, app knowledge pushed up, core generic

Cons:
- No third-party extensibility until option B/D lands
- Designing the contract before a second implementer exists risks over- or under-fitting (mitigate with a second toy policy in tests)

### B. Out-of-process policy host (C# first) over a versioned message protocol (effort L, risk medium)
A RemotePolicy adapter implements WmPolicy by forwarding manage/render requests (snapshot deltas) over a Unix socket: protobuf frames, or a gRPC bidirectional stream for easy C#. It enforces deadlines (such as 50-100 ms for manage, as in river), falls back to FloatingPolicy on timeout or crash, and resyncs full state on reconnect. A C# SDK wraps it in an idiomatic API. A kokeWM shell/decoration Wayland protocol (river_decoration_v1 / snowcap_decoration_v1 style) is added later if plugins must render surfaces.

Pros:
- A plugin crash or hang cannot take down the session; hot reload and swap come free
- Any language; C# gets mature gRPC over UDS; GC pauses only delay policy decisions, never frames
- Same contract works for Rust, Python or anything else; well trodden (river, pinnacle, niri IPC)

Cons:
- Latency of about one IPC round trip per manage transaction (fine for placement and focus, not for per-frame work)
- Two schemas to maintain (Rust types and wire schema); needs codegen or a single source of truth
- Plugin-rendered decorations need an additional Wayland protocol and commit synchronization

### C. In-process .NET (hostfxr via netcorehost, or NativeAOT cdylib with [UnmanagedCallersOnly], loaded via libloading) (effort M, risk high)
Load C# into the compositor process and call it through a Jay-style message ABI (init/handle_msg/unref) or direct function pointers.

Pros:
- Lowest call latency (ns to µs); could in principle run per-frame hooks
- A single process simplifies deployment

Cons:
- An unhandled managed exception on a thread entered from native code terminates the compositor
- One CoreCLR per process, no unload; NativeAOT libraries cannot be dlclose'd, so no hot reload
- GC stop-the-world pauses on the compositor thread; each NativeAOT library brings its own GC and threads
- The runtime's own signal handling and threads inside the compositor (inference: likely interference with Rust panic/abort handling and debugging)
- Violates the stated goal that a plugin must not take down the session

### D. In-process WebAssembly component host (wasmtime + WIT) (effort L, risk medium)
Sandboxed plugins for hot, small hooks: custom easing curves, wobble or deformation grid tick functions, declarative decoration layout, window rules. Epoch interruption gives a per-call deadline; ResourceLimiter caps memory; a trap disables the plugin without crashing. C# via componentize-dotnet once it matures; Rust, TinyGo and JS via jco work today.

Pros:
- Real isolation within the process: a crash is a trap; memory and time can be bounded
- Fast enough for per-frame CPU-side math (µs-scale calls)
- Hot reload; a WIT interface is a versioned, language-neutral contract

Cons:
- C# to component tooling is still preview (0.8.0-preview, June 2026, NativeAOT-LLVM)
- No GPU access: plugins can only return data (curves, meshes, specs) or shader text that the core validates
- A new dependency surface (wasmtime at ~monthly majors: 49.x by Sept 2026)

### E. Native Rust/C++ ABI plugins (Wayfire/Hyprland style) (effort M, risk high)
dlopen shared objects that link against compositor internals.

Pros:
- Maximum expressiveness and performance

Cons:
- ABI fragility (Rust has no stable ABI; abi_stable/stabby help but constrain types)
- Plugin bugs and GPU leaks become compositor bugs, the failure mode you are already patching in Wayfire
- Contradicts the stability requirement

### F. river-window-management-v1 compatibility layer (effort L, risk medium)
Additionally implement river's stable protocol as another adapter behind WmPolicy, so existing river WMs can drive kokeWM.

Pros:
- A stable, documented, externally maintained protocol with an ecosystem of WMs in many languages
- Proves the contract is expressive enough

Cons:
- Semantic mismatch: the WM drives drags per motion, owns render order, and has no animation, effect or blur vocabulary; wobbly and animations would fight the WM
- Mostly tiling-oriented WMs; limited value for a floating-first desktop

## Protocols and interfaces

- P0 wlr-layer-shell-unstable-v1: taskbar, launcher, wallpaper. Smithay: provided (wayland/shell/wlr_layer).
- P0 xdg-decoration-unstable-v1: SSD negotiation. Smithay: provided (shell/xdg/decoration.rs).
- P0 org_kde_kwin_server_decoration: needed because GTK still uses it (GTK xdg-decoration MR !6398 open). Smithay: provided (shell/kde).
- P0 xdg-activation-v1: launchers and taskbars transfer focus; policy decides whether to honour tokens. Smithay: provided.
- P0 text-input-v3 + input-method-v2 focus-following for layer-shell launchers (IME in the Spotlight search field). Smithay: provided; kokeWM must route keyboard focus to exclusive or on_demand layer surfaces.
- P1 ext-foreign-toplevel-list-v1: window list for shells; also the key that thumbnails and decoration clients reference. Smithay: provided.
- P1 wlr-foreign-toplevel-management-unstable-v1: taskbar activate/minimize/maximize/close (Waybar wlr/taskbar needs it). Smithay: NOT provided; implement in-tree (niri/pinnacle precedent). Upstream ext replacements are drafts (wayland-protocols MR 156, 196).
- P1 ext-workspace-v1: workspace indicators in bars. Smithay: NOT provided; implement in-tree (niri/pinnacle precedent).
- P1 ext-image-capture-source-v1 (toplevel source) + ext-image-copy-capture-v1: live window thumbnails for taskbar hover, Launchpad/Exposé, per-window capture. Smithay: provided on master only (image_copy_capture added 2026-01-10).
- P1 xdg-toplevel-icon-v1: window icons for an in-compositor switcher or decoration. Smithay: provided. Note foreign-toplevel-list has no icon event yet (MR 451), so external taskbars use app_id to .desktop lookup.
- P1 ext-background-effect-v1: shell surfaces request blur behind them, reusing the core blur. Smithay: provided on master only (added 2026-02-04).
- P1 security-context-v1 + per-global filters (new_with_filter / can_view): restrict management, capture and workspace globals to trusted or compositor-spawned clients. Smithay: provided.
- P1 xdg-dialog-v1: modal placement in the floating policy. Smithay: provided.
- P1 kokeWM policy IPC (own): versioned protobuf schema over a Unix socket (gRPC bidi stream or framed messages), handshake {contract_major, contract_minor, capabilities}. Smithay: N/A (application layer).
- P2 kokeWM query/event IPC for scripts and shells (niri-style JSON-lines event stream with full initial state). Smithay: N/A.
- P2 xdg-toplevel-tag-v1: stable keys for window rules in policies. Smithay: provided.
- P2 xx-hotkey-v1 (experimental): launcher registers its own global hotkey; until then the compositor binding spawns or toggles the launcher. Smithay: not provided.
- P2 own decoration-surface protocol (river_decoration_v1 / snowcap_decoration_v1 style, keyed by ext_foreign_toplevel_handle_v1, with sync_next_commit into the transaction). Smithay: custom role on public API + Blocker.
- P2 wasmtime component host (WIT world 'koke:fx', 'koke:policy-hooks') for sandboxed per-frame hooks. Smithay: N/A.
- P2 river-window-management-v1 compatibility adapter (optional). Smithay: N/A (custom global).

## Design sketch

Crate/module layering (dependencies flow downward only):

  kokewm (bin, application layer: anyhow, config, wiring)
   ├─ koke-shell-policy-floating   (built-in FloatingPolicy: impl WmPolicy)
   ├─ koke-policy-remote  [later]  (impl WmPolicy via socket; deadline+fallback; thiserror)
   ├─ koke-policy-wasm    [later]  (impl FxHook/DecoLayout via wasmtime)
   ├─ koke-core           (window model, transactions, focus/stack bookkeeping; no Smithay types in its public API)
   │    uses → koke-wm-contract (pure data + traits, serde, no deps on Smithay/Vulkan)
   ├─ koke-fx             (animation clock, tween, wobbly physics, effect presets; consumes EffectTrigger)
   ├─ koke-deco           (DecorationSpec -> layout -> draw list + hit regions; text via cosmic-text-like shaper)
   ├─ koke-render-vk      (Vulkan renderer; the ONLY owner of GPU resources)
   └─ koke-wayland        (Smithay glue: xdg/layer/decoration/foreign-toplevel/workspace/activation handlers)

koke-wm-contract (sketch):

  pub struct ContractVersion { pub major: u16, pub minor: u16 }
  pub const CONTRACT: ContractVersion = ContractVersion { major: 0, minor: 1 };

  #[non_exhaustive] pub enum Event {
      WindowMapped(WindowInfo), WindowUnmapped(WindowId), WindowChanged(WindowId, WindowDelta),
      RequestMaximize{..}, RequestFullscreen{..}, RequestMinimize(WindowId), RequestMove{win, seat, serial}, RequestResize{..},
      RequestActivate{win, token_valid: bool}, ForeignRequest(ForeignToplevelRequest),  // from taskbar
      WorkspaceRequest(ExtWorkspaceRequest), Interaction{seat, target: Target, button},
      BindingTriggered{id: BindingId, phase: Press|Release}, DecorationAction{win, action: DecoAction},
      OutputAdded(OutputInfo /* name, mode, scale (fractional), usable_area after exclusive zones */), OutputChanged(..), OutputRemoved(OutputId),
      SessionLocked, SessionUnlocked, DragEnded{win, pointer, candidates: SnapHints},
  }
  pub struct World<'a> { /* read-only snapshot: windows, outputs, workspaces, focus, stack */ }

  #[non_exhaustive] pub enum Command {
      Configure{win, rect: LogicalRect, states: WindowStates /* maximized, fullscreen, tiled edges, activated */},
      Place{win, pos}, Stack{win, op: Raise|Lower|Above(WindowId)}, Focus{seat, target: Option<Target>},
      Show(WindowId), Hide(WindowId /* minimize */), Close(WindowId), AssignWorkspace{win, ws}, ActivateWorkspace(ws),
      SetDecoration{win, mode: Csd|Ssd, spec: Option<DecorationSpecRef>},
      StartInteractive{win, kind: Move|Resize(Edges), seat, serial},  // compositor runs the grab (wobbly!)
      Animate(EffectTrigger), RegisterBinding(Binding), UnregisterBinding(BindingId),
  }
  pub struct EffectTrigger { pub target: WindowId, pub kind: EffectKind, pub curve: Curve, pub duration_ms: u32 }

  pub enum Reply { Ready(Vec<Command>), Pending(Ticket) }

  pub trait WmPolicy {
      fn caps(&self) -> PolicyCaps;                         // negotiated feature bits
      fn manage(&mut self, world: &World<'_>, events: &[Event]) -> Reply;   // WM state: sizes, focus, states
      fn render(&mut self, world: &World<'_>) -> Reply { Reply::Ready(vec![]) } // after configures acked: positions/stack/deco
  }
  // Remote/wasm adapters return Pending and later deliver PolicyOutcome{ticket, commands} through the event loop.

Core transaction engine (koke-core), river-style:
  Idle -> Manage{seq}: build deltas -> policy.manage -> (Ready | await Pending with deadline D1) -> validate commands
       -> send configures, add Smithay Blockers -> InflightConfigures (timeout D2 ~100-150 ms)
       -> Render{seq}: policy.render -> apply positions/stack/deco atomically -> koke-fx starts animations -> Idle
  On deadline miss or adapter error: log, mark policy Degraded, run FloatingPolicy for this seq; supervisor restarts or reconnects the remote.
  All commands validated (unknown ids ignored, rects clamped, focus must target a mapped surface), so a buggy policy cannot corrupt state.

Latency budget: where each piece lives
  per-frame (≤ 1 vblank): fx tick, wobbly, blur, deco draw, damage → in-process core only (wasm hook optional).
  per-input-event: binding match, IME routing, grabs → core; policy gets BindingTriggered asynchronously.
  per-transaction (new window, state request, focus-on-click, workspace switch): policy, may be remote; placement happens before the first configure, which clients already wait for.
  rare (config reload, rules): anything.

Decoration pipeline: policy → DecorationSpec (data) → koke-deco layout at each output's scale → draw list (rects, rounded rects, text runs, icons, shadow, blur-behind) → koke-render-vk. Per-(window, scale) cache with explicit eviction on scale change, output removal or unmap. Hit regions → DecorationAction events back to policy.

Shell: separate processes (layer-shell). kokeWM exposes: wlr-foreign-toplevel-management, ext-foreign-toplevel-list, ext-workspace, image-copy-capture (toplevel), background-effect; privileged globals filtered to spawned or trusted clients.

## Pitfalls

- Chatty imperative RPC (pinnacle-style GetTitle/SetGeometry per call) gives non-atomic intermediate frames and many round trips. Use snapshot + delta in and a batched command list out, applied atomically per transaction.
- Letting the policy drive pointer drags per motion (river's op_delta → manage sequence) makes wobbly and drag animations depend on IPC latency. Keep interactive move/resize grabs in the compositor; the policy gets DragEnded/snap hints.
- Keybinding matching must happen in the compositor before input-method forwarding, or bindings break or double-fire with fcitx5 composition. Never do a per-key round trip to a plugin.
- Any in-process .NET: an unhandled exception from a thread that entered from native code kills the compositor; CoreCLR cannot be unloaded; NativeAOT cannot be dlclose'd; GC stop-the-world pauses land on the render thread.
- componentize-dotnet / NativeAOT-LLVM are preview; don't put C#-via-wasm on the critical path.
- Plugin-supplied shaders can hang the GPU (a GPU reset on DG2 can take the session with it; the recovery path is driver-dependent). Only accept snippets inserted into a fixed template, compiled and validated by the core, with fallback on failure (niri pattern); keep this P2.
- Plugins must never own GPU resources. Your Wayfire blur-pool leak shows why: all buffers, pools and caches belong to koke-render-vk with explicit budgets and eviction.
- Per-scale decoration caches (cosmic-comp keeps a HashMap per scale) grow when monitors are hot-plugged or scale changes. Evict on output removal, scale change and unmap, and test for it.
- A window straddling two outputs with different fractional scales: render the decoration per output at that output's scale, not once at the max scale; hit-testing stays in logical coordinates.
- libadwaita apps always use CSD and GTK negotiates SSD through the KDE server-decoration protocol (xdg-decoration MR still open), so 'custom decorations everywhere' is impossible. Expose both negotiation protocols and set expectations.
- ext-foreign-toplevel-list is list-only; taskbars that activate or minimize need wlr-foreign-toplevel-management (not in Smithay). Upstream management and state protocols are unmerged drafts and may replace it later, so keep the implementation behind an internal ToplevelRegistry so a second protocol is cheap.
- Many docks (nwg-dock) depend on Sway/Hyprland IPC, and Waybar workspace modules often call compositor-specific IPC. Only Waybar's wlr/taskbar and ext/workspaces modules are generic.
- Privileged protocols (toplevel management, capture, workspace, policy socket) exposed to every client means any app can screenshot or steer others. Gate them with Smithay global filters, security-context and compositor-spawned fds.
- A remote policy reconnect with stale IDs: IDs must be generation-tagged and a full-state resync sent on bind (river does dirtyWindowing on bind).
- Contract versioning: #[non_exhaustive] enums in Rust, additive-only protobuf fields; unknown commands are rejected per command, not per connection; the major version is the protobuf package suffix (pinnacle's pinnacle.*.v1 pattern).
- Using smithay 0.7.0 from crates.io loses background_effect and image-copy-capture; pin a git rev and budget time for breaking API churn (e.g., the Dispatch2 change in 2026-04).
- Layer-shell launcher plus IME: keyboard focus must move to the layer surface (exclusive or on_demand) and text-input-v3 enter must follow it, or Japanese input in the Spotlight field silently fails.

## Test strategy

1) Contract-level pure tests: `FloatingPolicy` is a pure function of (World snapshot, events) → commands. Use table-driven and golden tests (new window centred on the output under the pointer, respects usable_area after exclusive zones, dialogs centred on parent, focus-on-click, raise-on-focus, minimize/restore, workspace moves) with no Wayland or GPU needed.

2) Property tests (proptest; pinnacle already uses it) on the core bookkeeping after arbitrary event sequences:
- focus always targets a mapped surface or none
- the stack is a permutation of mapped windows
- every mapped window intersects some output
- no command references a dead ID

3) Transaction-engine tests with a `FakePolicy` that returns Pending, answers after N ms, never answers, returns garbage, or disconnects mid-sequence. Assert that fallback to FloatingPolicy kicks in within the deadline, that no frame is presented with half-applied state, and that the IPC-free path is used when the policy is Ready. Use a mock clock injected into calloop timers.

4) Protocol conformance suite for external policies: scenarios expressed as data (JSON/protobuf transcripts) replayed against any implementation, Rust built-in or C# SDK. The same suite runs in CI for both, and doubles as the versioning compatibility test (old transcripts must keep passing).

5) Headless integration: run the compositor with a headless backend and in-process Wayland test clients (niri/pinnacle test-fixture style; consider WLCS as pinnacle does) to cover:
- xdg-decoration and KDE decoration negotiation
- layer-shell exclusive zones feeding usable_area
- foreign-toplevel activate/minimize from a fake taskbar
- ext-workspace
- xdg-activation token flows
- toplevel image-copy-capture

6) Decoration rendering: golden-image tests of DecorationSpec at scales 1.0/1.25/1.5/2.0 through the Vulkan renderer offscreen, on the A770 locally; lavapipe in CI is an option if you accept a software Vulkan device for tests only.

7) Leak and soak tests: loop map/unmap, scale changes, output hotplug and policy reconnects 10k times. Assert RSS and Vulkan allocation counters (the core's own allocator stats) return to baseline, and that decoration and thumbnail caches evict.

8) IME: scripted test with a virtual input method (input-method-v2 test client) confirming bindings are matched before IME forwarding and that a layer-shell launcher receives text-input enter.

## Open questions for user

- What must C# plugins do in the first iteration: placement/focus/workspace policy only, or also draw UI (decorations, taskbar)? The answer decides whether a surface protocol is needed early.
- Is hot-swapping the WM policy without restarting the session a hard requirement? It strongly favours out-of-process.
- Is a sub-frame 'policy decides per frame' use case really needed (e.g., a C# plugin computing custom animations), or is choosing from compositor-provided effect presets with parameters enough?
- Taskbar and launcher: reuse existing tools (Waybar + fuzzel/walker) initially, or build a first-party kokeWM shell? If first-party, which UI stack: Rust (iced/Slint) or C# (e.g., Avalonia, which would need layer-shell support)?
- Should decoration customization be theme-level (DecorationSpec: colors, fonts, buttons, radius, blur) or fully programmable (arbitrary widgets)? The first is P0-feasible; the second implies external decoration surfaces.
- Workspaces: macOS-like Spaces per output, or global workspaces? This affects the ext-workspace group mapping and the contract's Workspace model.
- Security posture: may any client capture or steer other windows, or should privileged protocols be limited to compositor-spawned or trusted clients (recommended)?
- Wire format preference for the external contract: gRPC (best C# ergonomics) or plain length-prefixed protobuf/MessagePack over a Unix socket (fewer deps, easier to embed in wasm later)?
