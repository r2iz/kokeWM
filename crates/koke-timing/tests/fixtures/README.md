# koke-timing's test fixtures

- `z14-dp2-144.stats.log`: the replay's fixture (`tests/replay.rs`; m5a-plan 6.3, ADR-006's
  M5a addendum, 12). The first 1500 lines of M3-0 Z14's headless baseline 3
  (`target/m3-0/close/z14/baseline3/stats.log`, outside git: DP-2 at 3840x2160 144 Hz,
  scale 1.5, FakeScanout on a paced display, the session's profile), trimmed to the fields the
  replay reads (`output seq t_render t_commit t_frame_done outcome vblank_seq work_at_done
  modeset gpu gpu_*`), its times made relative to the first `t_render`. Times and durations
  only, and the connector's name. Made by M5a wave 1's T13 with
  `target/m5a/wave1/T13-logs/make_fixture.py` (outside git) from that file and 1500.
