# S1 evidence: headless readback with an independent reader (M1a stage 0, item 4)

Gate S1 of `docs/design/m1a-plan.md` (完了条件 > ゲート > S1). The test is
`crates/koke-gpu/tests/spike_gate.rs`, raw ash code that grew out of the scratch spike
`target/scratch-m1a-vkcore-r2`. The copy here, `spike_gate.rs`, is the source that produced
`run.log`. Stage 2 replaces the test with domain-API tests and then deletes it; this directory
stays as the evidence.

Machine: Intel Arc A770 (DG2), Mesa 26.2.3 (ANV and iris GBM), Vulkan 1.4.354, validation
layer 1.4.357.

## How it was run

```
scripts/check-gpu.sh -p koke-gpu --test spike_gate --no-capture                       # run.log
scripts/check-gpu.sh -p koke-gpu --test spike_gate --no-capture --run-ignored only    # negative-control.log
```

`check-gpu.sh` removes the desktop from the environment, disables implicit layers and sets
`KOKEWM_LOCK_DIR`. Both tests take a `GpuSlot` first.

## What the test does

Device A (the compositor) and device B (the reader, and in step 7 a client) each have their own
VkInstance and VkDevice on renderD128. Both run the validation layer with core and
synchronization validation turned on through `VK_EXT_layer_settings`: `validate_sync`,
`syncval_submit_time_validation`, `enable_message_limit=false` and a callback-only
`debug_action`. The messenger is also chained into instance creation, so messages from
creation and destruction are counted as well.

The test makes sure that synchronization validation really runs:
- It fails if the validation layer does not expose `VK_EXT_layer_settings`. Without the
  extension the layer would ignore the settings and leave synchronization validation off.
- Before the gate, a throwaway third device records two vkCmdFillBuffer of one buffer with no
  barrier between them. Exactly one validation message must arrive, and it must be a
  `SYNC-HAZARD`. `run.log`: "1 SYNC-HAZARD of 1 validation messages".

Synchronization follows the plan's submit rules:
- Every semaphore wait and signal uses ALL_COMMANDS.
- Acquire barriers from `QUEUE_FAMILY_FOREIGN_EXT` have NONE source masks.
- Release barriers to it have NONE destination masks and move the image to GENERAL.
- `Preserve` acquires from GENERAL; `Discard` and `Clear` acquire from UNDEFINED.

Steps 1 to 6 run on 16 targets: {LINEAR, 4_TILED, RC_CCS, RC_CCS_CC} × {ARGB8888, XRGB8888} ×
{GBM `RENDERING`, `SCANOUT | RENDERING`}. The targets are 64x64.

1. GBM allocates each target with exactly one modifier (LINEAR comes from a modifier list,
   never from the LINEAR flag). The test checks that every plane fd has the same
   (st_dev, st_ino): M1a imports single-BO dmabufs only. A imports the target as a
   COLOR_ATTACHMENT through an identity-swizzle view (XRGB included, VUID-09479).
   - Before importing, the test checks the modifier's plane count and tiling features, and runs
     `vkGetPhysicalDeviceImageFormatProperties2` with the same usage (IMPORTABLE).
   - The import is dedicated and its size comes from the image's memory requirements.
2. A draws an FP16 scene: clear, an opaque solid rect, a 50% blend (50% gray at 50% opacity), and
   a CPU-filled LINEAR dmabuf texture that A imports as SAMPLED.
3. A encodes the scene into the target in the same vkQueueSubmit2. The submit signals the
   timeline and an exportable binary semaphore; A exports SYNC_FD from the binary semaphore once.
4. A runs `IMPORT_SYNC_FILE(WRITE)` on the target with that sync_file, and
   `IMPORT_SYNC_FILE(READ)` on the texture.
5. B imports a dup of the same dmabuf fd as TRANSFER_SRC. It waits on `EXPORT_SYNC_FILE(READ)`
   through a temporary SYNC_FD semaphore, copies the image to a host buffer (with a
   TRANSFER_WRITE → HOST_READ barrier) and attaches its own fence with `IMPORT_SYNC_FILE(READ)`.
6. B submits a bounded heavy compute pass, followed by a read of the dmabuf in the same submit
   (a COMPUTE → COPY execution dependency orders them), and attaches that fence with
   `IMPORT_SYNC_FILE(READ)`.
   - The heavy pass is a dependent integer-hash loop. `heavy.comp` caps it at 2^21 iterations
     (about 110 ms on the A770, below i915's default preempt timeout of 640 ms). The test
     calibrates it to about 20 ms and fails if the calibrated pass, or any heavy read, takes
     100 ms or more. `run.log`: 17.9 ms calibrated, 18.6–20.3 ms per heavy read.
   - A exports `EXPORT_SYNC_FILE(WRITE)`, which must still be pending, and waits for it. Then A
     redraws only the damage rect: scene LOAD, and an encode acquired from GENERAL with
     loadOp LOAD, a damage-sized render area and a damage scissor.

After each frame, the test checks that the dma-buf carries A's fence for its readers. The
`EXPORT_SYNC_FILE(READ)` that a reader would wait for must not be signaled while A's own
sync_file, polled after it, is still pending. Unlike B's readback, this check does not depend on
how fast the GPU runs.

After both frames, the test checks the following:
- B's reads of frame 1 and frame 2.
- B's heavy read, which must still show frame 1.
- For LINEAR, the CPU mmap of frame 2 inside `DMA_BUF_IOCTL_SYNC` brackets.
- Frame 2's sync_file was still pending when A exported it (it waits behind B's heavy read),
  and it is readable once A's timeline reaches frame 2. Frame 1's sync_file must be readable
  after its timeline wait too; whether it was pending at export is printed, not required.

Step 7 runs on {RC_CCS, RC_CCS_CC} × {ARGB8888, XRGB8888} with clear color (0.25, 0.5, 0.75, 1).
RC_CCS also tries the default value (0, 0, 0, 0). The client buffers are 512x512, as the plan
asks: on platforms where Wa_18020603990 applies (`intel_needs_workaround`; the Mesa tree here
does not show which, and it is expected to be Xe2), ANV slow-clears 32 bpp surfaces of 256x256
or smaller. On this DG2 it does not apply. `client-size-256.log` is the final code with
the client size set to 256: every case was fast, and the RC_CCS_CC planes held the color. So the
control uses a partial render area, not a small surface (see "Open points").
- B plays the client:
  1. Imports the GBM buffer as a COLOR_ATTACHMENT.
  2. Acquires it from FOREIGN in UNDEFINED.
  3. Clears it with loadOp CLEAR over the whole render area.
  4. Draws an opaque rect.
  5. Releases it to FOREIGN in GENERAL, exports SYNC_FD and runs `IMPORT_SYNC_FILE(WRITE)`.
- A imports the buffer as SAMPLED (X formats get an α = ONE swizzle) and waits on
  `EXPORT_SYNC_FILE(READ)`. It acquires the buffer from GENERAL and samples it 1:1 into the FP16
  scene over a background, then encodes into a LINEAR target, which B reads back.
- The test process runs every case itself, as a cross-check. The proof is a child process:
  the test starts itself with `INTEL_DEBUG=perf` and the case, and its own environment is never
  changed.
  - The child runs the whole case on its own devices A and B: B clears, A samples, and B reads
    back and compares. ANV reports each warning site only once per process, so every case gets
    its own child.
  - The child reports its comparison, its validation count, and for RC_CCS_CC the clear-color
    plane. The test collects B's messenger lines (`[B WARNING PERFORMANCE] …`) that decline a
    fast clear or drop the aux surface:
    - "Slow clearing", "Not fast clearing" and "Don't fast-clear", from
      `anv_can_fast_clear_color`;
    - "Skipping aux" and "Disabling aux", from `anv_image.c`.
  - A case counts as fast when the child completes with 0 validation messages, its readback
    matches, B reports none of these messages, and for RC_CCS_CC the clear-color plane holds
    the clear color.
  - The clear-color plane is plane 1 of RC_CCS_CC, read through the dma-buf mmap inside
    `DMA_BUF_IOCTL_SYNC` brackets. `drm_fourcc.h` gives its layout: the raw color as four 32-bit
    channels, then the converted color. ANV stores the raw color as the format rounds it, and
    the converted color is the pixel in memory order. Only a fast clear writes the plane. For
    (0.25, 0.5, 0.75, 1), `run.log` shows raw [64, 128, 191, 255]/255 and converted
    `bf 80 40 ff`. The test process checks the plane of the buffer that it sampled as well.
  - A control child clears a partial render area. It must complete with 0 validation messages.
    B's decline must reach the messenger ("partial clear rect unsupported for fast clear. Slow
    clearing."), and the clear-color plane must not hold the color. `run.log`: the plane is all
    zeros. This shows that the warning channel works and that the plane tells a slow clear
    apart. The control sits behind the same checks in `anv_can_fast_clear_color` as the real
    clears.
  - Why "no warning" means a fast clear: ANV slow-clears silently only when the image has no
    aux surface (`anv_layout_to_fast_clear_type` returns NONE for `ISL_AUX_USAGE_NONE`). That
    cannot happen for an import that succeeded here. `check_drm_format_mod` in `anv_image.c`
    fails vkCreateImage when a render-compression modifier's image has no CCS_E aux usage, and
    every path that leaves a color image without aux warns ("Skipping aux…", "Disabling
    aux…"). For RC_CCS_CC the plane is positive evidence on top of that.
  - The test also fails when `INTEL_DEBUG` is inherited (for example `noccs` or `nofc`), since
    it would change what the test process's own clears exercise. The child always gets exactly
    `INTEL_DEBUG=perf`.
  - Every (modifier, format) pair needs at least one color that was proven fast; otherwise the
    test fails.

Comparisons follow the plan's 許容差: no channel may differ by more than 1, and at most 0.5% of
the pixels may be off by one. In XRGB the X byte is ignored. The FP16 scene is modelled with
round-to-nearest-even at 10 mantissa bits. The 1024 opaque texels of the texture quadrant must
match exactly. On a mismatch, the test writes actual, expected and diff PPMs to
`gpu-artifacts/spike_gate/` in the target directory it was built in, so CARGO_TARGET_DIR and
worktrees are respected. The diff is black where the pixels match, gray where they are off by
one and red beyond the tolerance.

## Results (`run.log`)

| Pass condition (plan) | Result |
|---|---|
| Every modifier, both formats: B's readback has 0 mismatches (±1) | 16 targets × 3 reads (frame 1, heavy read, frame 2): 0 mismatched, 0 off by one |
| Opaque texels 1024/1024 exact | 1024/1024 on frame 1 and on frame 2 of all 16 targets |
| Frame 2: B's heavy read shows frame 1; the outside is preserved | Every target: the WRITE fence was pending at frame 2 and A waited for it; B's heavy read had completed before A's frame 2 completed; heavy read = frame 1 exactly; frame 2 = model exactly |
| LINEAR also matches through CPU mmap | 4 LINEAR targets: 0 mismatched |
| sync_file readable after GPU completion | Every target: frame 2's sync_file pending at export (required) and readable after the timeline wait; frame 1's readable after its wait (it was pending at export in all 16 cases, which is printed, not required) |
| Validation (incl. synchronization) 0 on A and B | A: 0, B: 0, every probe child (its A and B): 0; the synchronization validation self-test saw its 1 hazard |
| Step 7: the clear area and the rect match (±1) | 6 cases, each 262144 px, in the test process and in the probe children: 0 mismatched, 0 off by one |
| Step 7: the fast clear really happened | Control: B's "partial clear rect unsupported for fast clear. Slow clearing." arrived, and its clear-color plane stayed zero. Every step 7 case: no decline and no aux message from B. RC_CCS_CC: the plane holds the color in the child and in the test process. RC_CCS is fast for both colors; RC_CCS_CC is fast for (0.25, 0.5, 0.75, 1) |
| Negative control (`#[ignore]`) | `negative-control.log`: A did not wait for the pending WRITE fence, and B's heavy read saw all 256 damage pixels of frame 2 on the first attempt |

GBM allocated all four modifiers with `SCANOUT | RENDERING` as well (RC_CCS_CC: planes
`[(0, 512), (32768, 64)]`, one BO).

## The gate reacts (mutations, file restored byte-identical afterwards)

- `mutation-syncval-missing-barrier.log`: the scene barrier's source scope was set to NONE
  (the transition COLOR_ATTACHMENT → SHADER_READ_ONLY is then unordered after the attachment
  writes). Synchronization validation reports `SYNC-HAZARD-WRITE-AFTER-WRITE` on A (32
  messages), and the test fails. The control child, whose A runs the same code, now reports 1
  validation message, and that fails the control as well.
- `mutation-no-write-fence.log`: A does not attach its sync_file with `IMPORT_SYNC_FILE(WRITE)`.
  The fence check fails for 31 of the 32 frames ("the dma-buf does not carry A's frame 1 fence
  for its readers"). B's read of frame 1 no longer waits and reads zeros on the first target
  (4096/4096 mismatched), and the test fails. Step 7 reads zeros as well, and the test writes
  actual, expected and diff PPMs. The readback alone depends on timing: B sees zeros only when
  its copy runs before A's frame has finished. In one run of an earlier version of this pass,
  without the fence check, the mutation went unnoticed. With the fence check, 6 of 6 runs
  failed, with 31 or 32 of the 32 frames flagged.
- `mutation-syncval-off.log`: `validate_sync` was set to false. Everything else passes, but the
  self-test reports "0 SYNC-HAZARD of 0 validation messages", so the test fails.
- `mutation-heavy-limit.log`: the 100 ms limit was lowered to 5 ms, and the calibration fails
  ("the calibrated heavy pass takes 17.3 ms, not less than 5 ms").

All mutation runs, and `client-size-256.log`, used the final code of `spike_gate.rs` in this
directory.

## Limits

- Synchronization validation does not see FOREIGN sharing across devices. The independent
  reader, the negative control and the mutations are what show implicit-sync correctness here.
- B runs on the same ANV driver as A, so B checks the FOREIGN hand-over and the synchronization,
  not another driver's CCS decoding. The plan covers that with S2 (host iris GL, gles2 e2e) and
  S3a (display engine).
- For RC_CCS, the proof of a fast clear is the absence of B's decline and aux messages, backed
  by ANV's rule that such an import has aux. RC_CCS has no clear-color plane that could show a
  fast clear directly, and on DG2 the CPU cannot read the CCS (flat CCS). Since the modifier
  carries no clear color, the hand-over to FOREIGN cannot leave fast-cleared blocks behind
  either (ANV derives the external aux state from `isl_drm_modifier_get_default_aux_state`).

## Open points

- The plan's step 7 says ANV slow-clears small 32 bpp surfaces because of Wa_18020603990. The
  workaround does not apply to this DG2, where 256x256 RC_CCS and RC_CCS_CC clears were fast
  (`client-size-256.log`). The 512x512 size still follows the plan and is harmless. The plan's
  reason should say "on platforms where the workaround applies".

Note (2026-12-15, cleanup for publication): in the six logs of this directory the author's home directory is written as `~` (8 places). No other line changed.
