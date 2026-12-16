# Test fixtures

## `host-feedback-wayfire.{bin,events}`

The default linux-dmabuf feedback (`zwp_linux_dmabuf_v1.get_default_feedback`, v4) of
this machine's Wayfire 0.11.0 (wlroots 0.20.2, Intel DG2, main device 226:128). It was
captured on 2026-09-29. `backend::nested::formats` tests read it.

- `.bin`: the format table exactly as the host shared it (5088 bytes = 318 entries of 16
  bytes: fourcc `u32`, 4 bytes of padding, modifier `u64`, native endian).
- `.events`: the feedback events in arrival order, one per line, as words separated by
  spaces:

  | line                               | event                                        |
  |------------------------------------|----------------------------------------------|
  | `main_device <dev_t>`              | `main_device` (the `dev_t` as a decimal u64) |
  | `tranche_target_device <dev_t>`    | `tranche_target_device`                      |
  | `tranche_flags <u32>`              | `tranche_flags`                              |
  | `tranche_formats <index>...`       | `tranche_formats` (u16 table indices)        |
  | `tranche_done`                     | `tranche_done`                               |
  | `done`                             | `done`                                       |

  The `format_table` event is not a line; its contents are the `.bin` file.

## Regenerating

`host-feedback-capture.rs` is the capture tool. No build compiles it. It binds only
the registry and `zwp_linux_dmabuf_v1`. It creates no surface and binds no output.

1. Make a scratch crate outside the workspace (for example under `target/`):

   ```toml
   [package]
   name = "scratch-feedback-capture"
   version = "0.1.0"
   edition = "2024"

   [workspace]

   [dependencies]
   wayland-client = "=0.31.15"
   wayland-protocols = { version = "=0.32.13", features = ["client", "staging", "unstable"] }
   ```

   Copy `host-feedback-capture.rs` to its `src/main.rs`.
2. Run it against the host, with `WAYLAND_DISPLAY` naming the host's socket:
   `cargo run --offline -- <out-prefix>`. It writes `<out-prefix>.bin` and
   `<out-prefix>.events`.

## `edid/{DP-2,DP-4,HDMI-A-2}.bin`

The EDIDs of this machine's three monitors (m2-plan 1.3), read on 2026-10-04 from
`/sys/class/drm/card1-<connector>/edid` (read-only sysfs; `/dev/dri` was not opened).
`backend::tty::edid` and `app::profiles` tests read them.

| file | make | model | serial |
|---|---|---|---|
| `DP-2.bin` (384 bytes: base, CTA-861, DisplayID) | `IOC` | `27M2V` | serial string only |
| `DP-4.bin` (256 bytes: base, CTA-861) | `BNQ` | `BenQ GW2480` | serial string and serial number |
| `HDMI-A-2.bin` (256 bytes: base, CTA-861; the AV amplifier) | `ONK` | `HTX-22HDX` | none |

The monitors' own serials are masked, so that the tree holds no device's unique numbers:
in the base block, a serial number (bytes 12–15) other than 0 became `0x12345678`, the
text of a serial number descriptor (tag `0xff`) became `MASKEDSERIAL` and the connector's
last character (13 bytes, as the original), and byte 127 was set again so that the block
sums to 0 mod 256. Nothing else changed; the extensions are as read. `edid-decode -c` finds
the same failures in the masked and the original files (the monitors' own).

To make them again, copy each `/sys/class/drm/card1-<connector>/edid` to a file under
`target/`, apply the masking above (for example with a few lines of Python), and check
the result with `edid-decode`.

## `recovery-log.txt`

The lines of `kokewm_core::app::recovery` that the readers of kokewm.log rely on (ADR-021;
m3-plan 7.1, 7.2), exactly as kokewm writes them with the scripts' `NO_COLOR=1`: an
injected loss rebuilt (`outcome=idle`), a loss the driver reported and the kernel retired,
rebuilt (`outcome=lost-retired`), and a third loss within the 60 s window that gives up
(`gpu lost too often`). Each `gpu recovered` line ends with how the loss was seen
(`cause=Injected` or `cause=Detected`) and whether the driver failed a submission with it
(`submit_failed=`; the second rebuild's is `true`), after `devices=` (U1210#10, #1; ADR-021).
Only the times are the fixture's own. It is the one copy of these lines:

- `app::recovery`'s test `the_recovery_writes_the_pinned_lines` runs the same losses
  through the production log format and asserts each line's text (the time only by its
  shape), so a change to the lines fails there first;
- kokewm's `the_log_format_writes_the_lines_the_scripts_read` asserts that the format
  main.rs installs (`log_format`) writes its first two lines the same way;
- the e2e's `tty_report::device_loss` test `the_readers_read_the_pinned_recovery_lines`
  feeds it to tty_report's reader (`DeviceLosses`) and to `scripts/tty-run.sh`'s patterns
  (`GPU_RECOVERED`, `GPU_GAVE_UP`, `ALLOWED_IN_S7A_LOST`).

Change it only together with the lines in `app::recovery`.

## `s10-log.txt`

The lines that S10's report (`tty_report::s10`, m5b-plan 7.2 and 7.4) reads of kokewm.log
and no other fixture pins, exactly as kokewm writes them with the scripts' `NO_COLOR=1`: a
capture session of an HDR output with an HDR window shown, which ends having tone mapped its
one frame (`capture session started`, `capture session ended … frames hdr_clipped
hdr_tonemapped_frames`), and a screen cast that stops after three frames, one missed for want
of a free buffer, never switching between the clip and the tone map and never drawing the
policy's cursor in (`a screen cast stopped … frames missed late tone_switches
cursor_embedded cursor_switches`). Only the times, the pid and
the executable are the fixture's own. It is the one copy of these lines (J-3182, J-3190):

- `app::capture`'s test `a_sessions_end_counts_its_frames_as_the_pinned_lines` and
  `app::screencast`'s `a_casts_stop_counts_its_frames_as_the_pinned_line` log them through the
  production log format and assert each line's text (the time, the pid and the executable
  only by their shape), so a change to the lines fails there first;
- the e2e's `tty_report::names` test finds the messages and the fields S10's reader reads in
  them.

Change it only together with those lines.

## `s11-log.txt`

The lines that S11's report (`tty_report::s11`, m6-plan 7.1 and 7.2; `m6-s11.md` 2.1) reads of
kokewm.log, one per message, exactly as kokewm writes them with the scripts' `NO_COLOR=1`: a
taskbar's bind (its pid and comm only by their shape), a head after an applied heads change
(DP-2 at its variable refresh), the decorations' text rasters up again after a rebuild, an
output compositing a replacing cursor, a pick's picture answered, an HDR output's color
picked, the stage kokeWM starts on, the decorations' declaration taken and settled, a
window's configures settled and its state set switched, a rebuild's notice and its answer, a
stale patch dropped, the summaries of a window's answers and patches dropped held back past
its budget of lines (J-5088 (1); S11's report fails its count of the rebuilds if one holds
answers or stale patches), an opaque window's glass, and kokeWM's own UI applying on GiveUp. Only
the times, the pid and the comm are the fixture's own. It is the one copy of these lines (the
audit before S11, as J-2218 and J-3256 pinned S9's and S10's):

- each writer's test asserts through `testkit::pinned_log` that it writes its line whole
  (`app::shell::toplevels::taskbars`, `app::tty::gpu_tests::output_change` (a GPU test),
  `app::ui::text_cache`, `app::cursor::path`, `app::screenshot::{pick_tests, color}`,
  `app::ui::{drive, last_good}`, `app::effects::glass_tests`), so a change to a line fails
  there first;
- the e2e's `tty_report::names` test finds each message, named by the reader's own constant,
  and the fields S11's reader reads in it.

Change it only together with the writer and `tty_report::s11`.
