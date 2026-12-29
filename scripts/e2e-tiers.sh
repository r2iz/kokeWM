# SPDX-License-Identifier: GPL-3.0-or-later
# The tiers of the e2e (m3-plan 3 の 43, 6.1), sourced by check-gpu.sh (`--tier`): the smoke
# at every checkpoint (minutes), the full tier before the user's sessions, and S9's gate (the
# full tier and the scheduler's headless A/B; m5a-plan 7.0). Each name is module::test of
# crates/kokewm/tests/e2e (e2e's gate_scripts test checks that each exists, that the smoke's
# and E2E_FULL's run by default, that E2E_FULL_IGNORED's and E2E_S9_GATE's are #[ignore]d,
# and that no test is in two lists).
# shellcheck shell=bash

# The smoke: the sway fixture and the test frames, and one session of each part a
# checkpoint can break (input, the exit, layers, the pattern on the Vulkan host, the input
# method after a Smithay bump, the C# policy, X through the satellite, the GPU device-loss
# recovery, the headless backend without a host, grim's capture of an output, a hidden
# window's capture at its own pace, the ScreenCast face's casts of an output and of a
# minimized window on a private PipeWire, the effects' opening at the configured defaults,
# the groups' slide of the contract's second stage, a host of its first stage alone refused by
# a kokeWM of the second and third (m6-plan K5, k = 2), and a dragged window's wobble: m4-plan
# 6's smoke; and color-management-v1's
# versions on a real start, a PQ window's picture, and NV12 and 10-bit RGB dmabufs the test
# client's device filled, against the CPU reference: m5b-plan 6.1, J-2520); and M6's shell
# protocols, one session each (m6-plan 6.1's smoke): a taskbar of waybar's shape on
# wlr-foreign-toplevel, a taskbar's workspace activate on ext-workspace, and the
# output-power controls on a backend that cannot power its outputs, through S11's client's
# procedure (m6-plan C-11); and M7's users' shaders end to end, a policy's plane shader drawing
# an opening and a policy without shaders starting none of their threads (wave G's JOIN);
# M8's text shadows end to end, the C# sample's title glowing and mixed by the pointer
# (m8-plan 3.1, J-8453); M8's live cursor, the C# sample's ring squashed while a button
# is held (m8-plan 3.2, J-8453); M8's window dragged into another workspace in the
# default package's expo (m8-plan 7, J-8453); and the C# sample's on-screen display, from
# kokectl's message to the screen (ADR-047).
# shellcheck disable=SC2034 # read by the scripts that source this file
E2E_SMOKE=(
  sway::fixture_session_bus_works
  private_services::fixture_private_session_and_system_buses_answer
  private_services::fixture_private_bus_ends_what_it_activated
  private_services::fixture_private_pipewire_opens_no_device
  nested_input::nested_input_types_into_foot
  nested_exit::nested_host_close_exits_0
  nested_layer::nested_layer_swaybg_covers_the_output
  nested_pattern::nested_pattern_exact_vulkan_s150_fixed1
  nested_ime::nested_ime_skk_commits_nihongo_into_foot_and_again_after_a_restart
  nested_policy::nested_policy_cs_places_switches_and_comes_back
  nested_satellite::nested_satellite_serves_xdpyinfo_and_xterm
  nested_device_lost::nested_device_lost
  headless::headless_serves_clients_on_its_outputs_without_a_host
  headless::headless_capture
  headless::headless_capture_toplevel
  screencast::headless_mutter_screencast
  screencast::headless_mutter_window_screencast
  nested_effects::nested_effects_open_close
  nested_groups::nested_groups_vswitch
  nested_stages::nested_stage1_host_is_refused
  nested_wobbly::nested_wobbly_drag
  nested_color::nested_color_manager_versions
  nested_color::nested_color_surface_pq
  nested_color_buffers::nested_yuv_nv12
  nested_color_buffers::nested_rgb10_dmabuf
  nested_taskbar::nested_foreign_toplevel_taskbar
  nested_workspace::nested_ext_workspace_activate
  nested_output_power::nested_output_power_reports_and_fails
  nested_user_shaders::nested_user_shader_draws_an_opening
  nested_user_shaders::nested_no_shader_starts_no_checker
  nested_text_shadow::nested_text_shadow_sample
  nested_osd::nested_osd_sample
  nested_cursor_live::nested_cursor_live
  nested_overview::nested_expo_drag_send
)

# The e2e tests the plans name for the full tier that run by default (not ignored, so that
# the full tier's run of every test that is not ignored takes them; the smoke leaves them
# out): m4-plan 6.1's full tier (the expo's pick, the snap zones, the grid's keys, a hot
# reload's Reset and declarations, the hosts of stages 3, 2 and 3 in one session (m6-plan K5's
# matrix (iii)), the effects through device losses, a trial marker left by a killed session) and the effects
# its 2026-10-14 record still had no e2e for (the cube's turn, wrot's drag, annotate's
# line, the zoom's wheel and the fisheye's lens); and M5a's (m5a-plan 6.1, F1): VRR's faces
# without a TTY (the content-type global, `kokectl output status`), headless and nested, and
# the nested kokewm's faces of what only a TTY has (the dmabuf feedback's render tranche alone,
# the presentation of the frames by their IDs). M5a's planes, VRR and their combinations with
# a device loss are the TTY loop's on the fakes (kokewm-core's GPU tests, which every tier
# runs: `app::tty::gpu_tests::combinations`), not e2e. M5b's (m5b-plan 6.1): the
# color-representation global and its commit check on a real start, losses of the GPU with a
# PQ window and an NV12 window shown (E2), the window capture's tone mapping and clip, the
# nested output's refused HDR switch, and the commit sequences of 4.2 (the HDR output's
# capture and switch are the TTY's GPU tests on the fake KMS device,
# `app::tty::gpu_tests::{capture_tone, hdr_changes}`: J-2945); and M6's (m6-plan 6.1, 付録 C): a
# window minimized by its own client and from a taskbar, restored from the taskbar (PR-01),
# and ext-workspace's commit while the session is locked (C-33) and over two outputs (C-06);
# and F1's frame (m6-plan F1, wave 3b): the shell's clients kept bound through appendix C's
# abnormal shapes and the e2e edges, on a headless kokewm of two outputs; and K5's (m6-plan
# 2.1's 8, PR-23): a host of the second stage with the kokeWM of the third (the matrix's (i)),
# the user's handover to FloatingPolicy and back, and a stage 3 policy's UI through hot
# reloads; and X3's and X2's (m6-plan 5 章): InteractiveScreenshot's three forms and
# SelectArea picked with the host's pointer at scale 1.5, an area across the scales 1 and 1.5
# and the picture's limits at their edge on a headless kokewm of two outputs; and X4's
# (m6-plan 5 章, 付録 C の C-27): PickColor's color of a pixel set by the test client and its
# Escape (GNOME Shell's cancel); and F1's of wave
# 4b (m6-plan 6.1, 付録 C の C-21, C-25, C-48): the e2e edges with the glass and bending
# combinations on a nested kokewm (a frame of glass dragged with wobbly, maximize and its
# insets under the lock, a rebuild awaited while the host hangs and after its GiveUp), ten
# losses with the shell's clients and decorated windows, the last good copy of the policy's UI
# across a restart with kokeWM ended as it writes the copy, and the capture indicator on the
# host's screen and not in the capture; and E31's of wave 4c (m6-plan 付録 C の C-31, C-22;
# judgment-log J-4834): the C# cursor sample's decoration cursors on the composed path through
# a host's switch of stages 3, 2 and 3, and a thousand shell clients gone midway with the
# shell's census at zero at each hundredth; and R's before S11 (m6-plan 付録 C の C-32): a
# taskbar's request the stopped host never answers, FloatingPolicy's at its deadline; and M7's
# F (m7-plan chapter 6's F, stage 1): the user's real move, the policy of M6's skel built
# against the SDK of the fourth stage, and a user's shader drawing through injected losses;
# and F's stage 2: a host of the third stage on M7 across the state directories a user starts
# on and hosts of stages 4, 3 and 4 in one session (m7-stage4-freeze 6.2's (i) and (iii)), a
# hot reload of a policy's effect (J-6110: the full tier only), a user's shader quarantined by
# a loss during its trial, and the default package's switchers through the host's keys
# (J-7656); and M8's F (m8-plan chapter 7's stage 5 matrix): hosts of stages 5, 4 and 5 in one
# session, the default expo open through the switch (m8-stage5-freeze 6.2's (iii)), and the
# live cursor on hosts of stages 5, 4, 3 and 2 (m8-plan 3.2's row of the matrix, J-8634).
# shellcheck disable=SC2034
E2E_FULL=(
  nested_overview::nested_expo_pick
  nested_groups::nested_snap_zones
  nested_grid::nested_grid_keys
  nested_policy::nested_policy_reset_bundle
  nested_stages::nested_tier_switch_3_2_3
  nested_device_lost::nested_effects_device_lost
  nested_trial::nested_trial_marker
  nested_overview::nested_cube_turn
  nested_pointer_effects::nested_wrot_drag
  nested_pointer_effects::nested_annotate_draw
  nested_post::nested_zoom_wheel
  nested_post::nested_fisheye_lens
  headless_vrr::headless_content_type_reaches_the_window_and_vrr_is_a_ttys
  nested_without_kms::nested_content_type
  nested_without_kms::nested_dmabuf_feedback_render_only
  nested_without_kms::nested_presentation_follows_frame_ids
  nested_color::nested_color_representation_errors
  nested_device_lost::nested_color_device_lost
  nested_color::nested_color_commit_sequences
  nested_color::nested_color_output_switch
  nested_capture_hdr::nested_capture_hdr_tonemapped
  nested_capture_hdr::nested_capture_hdr_clip_unchanged
  nested_taskbar::nested_taskbar_minimized_restore
  nested_workspace::nested_workspace_lock_waits
  nested_workspace::nested_workspace_multi_output_commit
  headless_shell_edges::headless_shell_edges_frame
  nested_stages::nested_tier2_host_on_tier3_compositor
  nested_stages::nested_tier_manual_failover_return
  nested_policy::nested_policy_ui_hot_reload
  nested_screenshot_pick::nested_interactive_screenshot_forms
  nested_screenshot_pick::nested_select_area
  nested_pick_color::nested_screenshot_pick_color
  headless_screenshot::headless_screenshot_area_across_scales
  headless_screenshot::headless_screenshot_limits_at_their_edge
  headless_kokectl_screenshot::headless_kokectl_screenshot_window
  headless_kokectl_windows::headless_kokectl_moves_a_window_and_ends_the_session
  headless_sessions::headless_windows_come_back_after_a_restart
  nested_shell::nested_shell_edges
  nested_shell::nested_shell_device_lost
  nested_ui_last_good::nested_ui_last_good_restart
  nested_capture_indicator::nested_capture_indicator
  nested_xdp_gnome::nested_xdp_gnome_switchable_share
  nested_xdp_gnome::nested_xdp_gnome_virtual_monitor
  nested_xdp_gnome::nested_xdp_gnome_virtual_monitor_refused
  nested_cursor_decoration::nested_cursor_decoration
  headless_shell_disconnect_census::headless_shell_clients_disconnect_census
  nested_kokectl_shell::nested_toplevel_request_policy_timeout
  nested_effects_source::nested_m6_skel_policy_on_sdk4
  nested_user_shaders::nested_user_shader_device_lost
  nested_stages_tier4::nested_tier3_host_on_tier4_compositor
  nested_stages_tier4::nested_tier_switch_4_3_4
  nested_effects_reload::nested_hot_reload_effects
  nested_user_shaders::nested_user_shader_quarantined_after_a_loss
  nested_overview::nested_default_switchers
  nested_stages_tier5::nested_tier_switch_5_4_5
  nested_cursor_live::nested_cursor_live_hosts_5_4_3_2
)

# What the full tier adds to every e2e test that runs by default: the heavy ones, #[ignore]d
# for their length (each also runs alone with --run-ignored only), the contract of the
# portal stack recorded by X5 (m3-plan 3 の 14), the ScreenCast face's 4K cast for ten
# minutes (P5), xdpw's cast behind the portal (P1), X5's contract, the restore token
# and a window's cast through xdp-gnome with kokewm's faces (P7, CP-M3-2 F2-6), and the C#
# host of stages 2 and 3 with a kokeWM of stages 1 and 2 (m6-plan K5's matrix (ii): M5b's
# build, which check-gpu.sh's full tier builds first with scripts/tier2-subject.sh); and M5b's
# external
# applications (m5b-plan 6.1, 3 の 36): Mesa's Vulkan WSI presenting HDR10 and linear half
# floats (m5b-plan E1: the WSI test client, which check-gpu.sh's full tier builds), and on a
# nested kokewm mpv's VA-API dmabufs and its gpu-next PQ output through Vulkan's WSI; and
# M6's (m6-plan 6.1's #[ignore] list, F2): the shell's 2-hour soak on the headless backend
# (glass that springs and is rebuilt; C-24) and the real shell clients on a nested kokewm
# (waybar, wofi, wlr-randr, wdisplays, kanshi and fcitx5 in the sandbox; C-29); and M7's F
# (m7-plan chapter 6's F, stage 1): the user's rollback, M7, M6 and M7 again on one state
# directory (M6's build, the user's m3, which check-gpu.sh's full tier builds first with
# scripts/tier3-subject.sh), the same rollback with the user's own policy source built by each
# build's launcher (M6's built by that script from the same commit; J-7661), the user's first
# move on a state directory that M6 wrote (M6, then M7 without and with a host; AU-T-8), the
# same move with the user's own policy built by each build's launcher, and
# stage 2's shipped host of the fourth stage on that M6 build (m7-stage4-freeze 6.2's (ii));
# and M8's F (m8-plan chapter 7's stage 5 matrix): M7's host on the kokewm under test across
# the state directories a user starts on, the shipped host of the fifth stage on M7's kokewm
# (M7's build, the user's installed m7, which check-gpu.sh's full tier builds first with
# scripts/tier4-subject.sh, with its C# launcher), and M6's host following a send in the
# default expo of a copy of the fifth stage (m8-stage5-freeze 6.2's (i), (ii) and (iv); J-8658);
# and the user's rollbacks from M8 (its (v), (v') and (vi); J-8443): M8, M7 and M8 again on one
# state directory, and M8, M6 and M8, with the copies of the text shadow sample's session; the
# same rollback to M7 with the user's own policy source of the old API built by each build's
# launcher; and one with a source of SDK 5's API, which M7's launcher does not compile.
# shellcheck disable=SC2034
E2E_FULL_IGNORED=(
  nested_clients::nested_acceptance_clients_churn_gles2
  nested_clients::nested_acceptance_clients_churn_vulkan
  nested_device_lost::nested_device_lost_during_an_ime_restart
  xdp_gnome::fixture_xdp_gnome_contract
  screencast::headless_mutter_screencast_4k60
  nested_xdpw::nested_xdpw_screencast
  nested_xdp_gnome::nested_xdp_gnome_contract
  nested_xdp_gnome::nested_portal_restore_token
  nested_xdp_gnome::nested_xdp_gnome_window_cast
  nested_stages::nested_tier3_host_on_tier2_compositor
  ext_wsi::ext_wsi_hdr10_pattern
  ext_wsi::ext_wsi_scrgb_pattern
  ext_mpv::ext_mpv_vaapi_dmabuf
  ext_mpv::ext_mpv_gpu_next_pq
  headless_shell_soak::headless_shell_soak
  nested_real_shell_clients::nested_real_shell_clients
  nested_effects_source::nested_m7_m6_m7_round_trip
  nested_effects_source::nested_m6_m7_first_move
  nested_effects_source::nested_m7_m6_m7_round_trip_with_the_users_policy
  nested_effects_source::nested_m6_m7_first_move_with_the_users_policy
  nested_stages_tier4::nested_tier4_host_on_tier3_compositor
  nested_stages_tier5::nested_tier4_host_on_tier5_compositor
  nested_stages_tier5::nested_tier5_host_on_tier4_compositor
  nested_stages_tier5::nested_m6_host_follows_a_send_in_the_copy_s_expo
  nested_rollback_tier5::nested_m8_m7_m8_round_trip
  nested_rollback_tier5::nested_m8_m6_m8_round_trip
  nested_rollback_tier5::nested_m8_m7_m8_round_trip_with_the_users_policy
  nested_rollback_tier5::nested_m8_m7_m8_round_trip_with_an_sdk5_source
)

# What S9's gate adds to the full tier (m5a-plan 7.0, 6.3; `--tier s9`): the scheduler's
# headless A/B, #[ignore]d for its length (about nine minutes) and in no other tier, run on a
# kokewm of Cargo's session profile (check-gpu.sh builds it; the A/B refuses another). Its pass
# and the full tier's on the build S9 runs are the gate's record (target/m5a/s9/gate-<ID>.txt:
# `e2e` and `headless_scheduler_ab`). It judges the predictive start, which m5a-plan T2 wires:
# before T2 it fails at its first switch.
# shellcheck disable=SC2034
E2E_S9_GATE=(
  headless_scheduler::headless_scheduler_ab
)

# The GPU tests the full tier adds (and S9's gate with it) after the GPU tests that run by
# default, when kokewm-core's are selected: the heavy measurements of kokewm-core, #[ignore]d
# for their length and run alone (m5b-plan E3, 6.4: the color paths' budget and their A/B on
# the headless backend, about 9.5 minutes). Each name is the test's path in kokewm-core's
# library (e2e's gate_scripts test checks that each exists and is #[ignore]d).
# shellcheck disable=SC2034
GPU_FULL_IGNORED=(
  app::headless::gpu_tests::color_budget::headless_color_budget
)
