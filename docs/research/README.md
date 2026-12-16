# 調査結果(2026-09-28)

設計ドラフト `docs/design/architecture-proposal.md` の元になったトピック別の調査。各エージェントが一次情報(ソース、プロトコル XML、カーネル、MR、ブログ)を根拠付きでまとめたもの。パス表記は設計ドラフトの冒頭を参照。

- [Using Smithay as kokeWM's base, and how (or whether) to fork it](01-smithay-base.md) — 確信度 high
- [Vulkan renderer foundation for kokeWM (Vulkan only, Intel Arc A770 / Mesa ANV, Smithay-based)](02-vulkan-renderer.md) — 確信度 high
- [Rendering pipeline for Wayfire-class effects on a Smithay-based, Vulkan-only compositor (kokeWM): animations, backdrop blur, wiggle (wobbly windows), and custom server-side decorations](03-rendering-effects.md) — 確信度 high
- [HDR, VRR and frame scheduling for kokeWM (Smithay-based, Vulkan-only, Intel Arc A770/DG2) as of 2026-09-28](04-hdr-vrr-scheduling.md) — 確信度 high
- [Screen capture without dropped frames, per-window capture, and a proper xdg-desktop-portal setup for kokeWM (Smithay, Vulkan-only, Intel Arc), as of 2026-09](05-capture-portal.md) — 確信度 medium
- [IME support for kokeWM (Japanese input with fcitx5 + mozc, possibly ibus): protocols, Smithay status, relay design and tests, as of 2026-09](06-ime-input.md) — 確信度 high
- [Robust multi-monitor support with mixed fractional scales, plus output management (fractional-scale/viewporter/preferred_buffer_scale, pixel snapping, cursor/effects/capture scaling, Xwayland scaling, wlr-output-management/hotplug/mirroring, coordinate-type design and property tests)](07-scaling-multimonitor.md) — 確信度 high
- [Guaranteeing "no memory leaks" (CPU heap, GPU memory, fds) in kokeWM, a long-running Rust/Smithay compositor, plus a TDD-friendly test strategy and module boundaries](08-memory-lifecycle-testing.md) — 確信度 high
- [Extensibility / plugin architecture (future C# WM-policy + decoration plugins) and desktop-shell components (customizable SSD, taskbar, Launchpad/Spotlight launcher) for kokeWM](09-plugins-shell.md) — 確信度 medium
