#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs kokewm on the TTY for the user's sessions: S3a and S3 (M1a stage 4), the acceptance
# session 3, s3final (stage 5), S4 (M1b chapter 7: s4-sdr and s4-hdr), S5a, S5, S6a and
# S6b (M2 plan 7.2, 7.3, 7.5, 7.6: s5a, s5, s6a and s6b, on the three heads), S7a (m3-plan
# 7.1: s7a, its check, s7a-baseline, s7a-lost's injected GPU device losses and s7a-ime), and
# S7's s7-hang (7.2: a GPU hang from another process, after the user typed HANG; it runs
# alone, with Wayfire logged out), and S8 (m4-plan 7: s8-1, the effects' core on the TTY,
# and s8-2, the real session with Wayfire logged out), and M5a's S9a and S9 (m5a-plan 7.1–7.5:
# s9a, drm_info's dump and the K0 probe; s9-1, s9-2, s9-3 and s9-4, the planes, VRR and time,
# color, the session and recovery, and the use), and M5b's S10 (m5b-plan 7.1–7.4: on the TTY
# s10-1a, s10-1b and s10-1c, the color's core, YUV with the capture, the switch and the losses,
# and 144 Hz's diagnosis; and s10-2, the real session with Wayfire logged out), M6's S11
# (m6-plan 7: s11-1a, s11-1b and s11-2), and the M6 acceptance (accept: judgment-log 89, which
# merged S9, S10 and S11 into one light run on the M6 build). The user runs it on a VT login
# (VT3), never from the desktop or over ssh. Usage:
#   scripts/tty-run.sh [--dry-run] SCENARIO...  runs the scenarios' runs in order, stopping
#                                               at the first that does not end as planned
#                                               (exit code 0; 137 for leftover-make, which
#                                               is KILLed on purpose; an HDR run also with
#                                               DP-2 needing no hdr-restore after it)
#   scripts/tty-run.sh --build-id               prints the ID of the source tree
#   scripts/tty-run.sh --list                   lists the scenarios, each with its runs
#   scripts/tty-run.sh --held-packages          prints the running kernel and the packages S8
#                                               holds back (m4-plan 12 の 17)
#   scripts/tty-run.sh --wf-reference           says how and where to record Wayfire's
#                                               effects for s8-anim (12 の 5); records nothing
#   scripts/tty-run.sh --drm-debug-guard VALUE  prints the root command that starts drm.debug's
#                                               guard for the runs that ask for the kernel's
#                                               KMS lines (m5b-plan 4.9); runs nothing
#   scripts/tty-run.sh --s10-packages           prints the running kernel and the packages S10
#                                               holds back (m5b-plan 12 の 16)
#   scripts/tty-run.sh --s9-return [record]     checks the way back to S9's build and says how to
#                                               take it once (m5b-plan 7.0); record keeps that
#                                               run's evidence for S10's pre-checks
#   scripts/tty-run.sh --s11-packages           prints the running kernel and the packages S11
#                                               holds back (m6-plan 12 の 24)
#   scripts/tty-run.sh --s10-return [record]    the same for the way back to S10's build before
#                                               S11 (m6-s11 1.2 の 1)
#   scripts/tty-run.sh --accept-packages        prints the running kernel and the packages the
#                                               acceptance holds back (its gate's pacman-q-<ID>.txt)
#
# --dry-run starts nothing and writes nothing: it prints the pre-checks, the commands of
# each run, the files the runs of M2's sessions would write and the session snapshot each
# run compares before and after, and exits with 1 if a pre-check failed (a real run would
# refuse to start).
#
# M2's sessions (S5a, S5) drive every head as the session's outputs.toml asks, without
# --connector. Each session of an invocation has a directory of its own,
# target/tty-sessions/<YYYYmmdd-HHMMSS>-<session>/, whose config/, state/ and cache/ are
# kokewm's --config-dir, --state-dir and --cache-dir (m3-plan 4.6; never the user's): the
# script writes its config.toml at the session's first run, and before each run the
# outputs.toml that run asks for (never the user's ~/.config/kokewm); the subject checks
# them (--check-config) before it starts. Each run but the check ends by the exit binding
# (Mod+Shift+E pressed twice within 2 s): kokewm gets no --exit-after, and the outer timeout
# TERMs it at the run's limit, which does not count as its end. Their pre-checks also
# refuse to start while firefox, thunderbird, chromium or an Electron app runs with the
# user's real profile (the runs start them with throwaway profiles in their directories),
# or while a VR runtime runs, and check that the runs' programs are installed. What was
# typed on this VT is dropped after each run and when the runs end (keys reach the VT after
# an Alt+SysRq+R), so that it starts nothing.
#
# M2's S6 sessions (S6a, S6b) write config.toml before each run too, as the run asks for
# it (the input method in s6-ime alone, the C# policy in s6-policy, the built-in DPMS), and
# give the run a kokectl of its own: <run>/bin/kokectl, first in PATH, runs the subject's
# and keeps each command with its exit code and answer in <run>/kokectl.log; each run's text
# names the kokectl commands the user types (in a foot window started in the run's
# directory, with the helper scripts written there). s6-hdr-restart reads the outputs.toml
# that s6-hdr-on saved (kokectl's --save) instead of one the script writes. s6-ime's fcitx5
# reads copies of the user's fcitx5 configuration and dictionary that the script makes in
# the session's XDG directories when s6-ime starts (once a session), given to fcitx5 alone
# by its [ime] command, and removes when the run ends (keeping only a list of them in the
# run's directory); the user's own stay untouched. s6-suspend suspends the machine ten times
# from the background while kokewm runs: the RTC's alarm with `sudo -n rtcwake -m no -s 20`
# (its only command as root; the user runs `sudo -v` on this VT before the script, which
# keeps the credentials fresh with `sudo -n -v` while it runs, and `-n` fails at once
# instead of asking), then `systemctl suspend`, each after kokewm logged the wake before it;
# its pre-checks also refuse a sleep inhibitor in block mode (WiVRn, wayvr). A dry run asks
# neither sudo nor logind anything and copies nothing.
#
# S7a's s7a-lost (m3-plan 7.1) runs kokewm with --debug-allow-gpu-lost and a run's kokectl as
# S6's, and injects a GPU device loss five times from the background: `kokectl debug
# gpu-lost` on kokewm's socket (its `IPC listening path=` line), the first 30 s after kokewm
# listens, each next one 40 s after kokewm logged the rebuild of the one before (`gpu
# recovered n=N`), so that the guard's 3 losses in 60 s never give up; lost.log keeps each
# step, which a window in kokeWM shows, and lost-driver-exit its driver's end (the run passes
# only when it ended with 0). The report reads each head's black time from kokewm's `gpu
# lost` line to the head's first flip after the rebuild and before the next loss, through
# the clock lines of start.txt and end.txt (CLOCK_REALTIME and CLOCK_MONOTONIC read together
# at the start and the end; not known when the two disagree by more than 20 ms).
#
# S7a's s7a-baseline (m3-plan 7.1, Z14) is ten minutes of the session's load that ends by
# itself: foot, firefox, mpv's test pattern, and a foot that floods itself with seq from
# FLOOD_AFTER s on, fullscreen on DP-2 (the shm load of 2.1 の 4). The report holds kokeWM's
# missed vblanks on all heads to 0 and gives DP-2's last minute its own times table; this
# summary splits each head's misses by cause as the report does (summarize_stats). s7a-ime
# is s6-ime's input method in foot alone.
#
# S8 (m4-plan 7, the session that decides the switch from Wayfire) has two parts, which may
# run on days of their own. S8-1 (s8-1, 7.1), with Wayfire left on its VT: s8-check (30 s: the
# heavy effects all untried on the session's fresh state directory), then a run a row of 7.1,
# each ended by the exit binding: s8-anim, s8-wobbly, s8-decor, s8-groups, s8-snap-grid,
# s8-alpha, s8-edges, s8-policy, s8-tier2, s8-load and s8-lost. S8-2 (s8-2, 7.2), with Wayfire
# logged out: s8-real, the user's own apps for about two hours on the login's own session bus
# and runtime directory (no bus of the run's), then s8-restart, kokeWM started again (the
# portals come back, a restore token goes through without a dialog). The two parts never run
# in one invocation. Every S8 run runs the subject with the staged tree (scripts/stage.sh:
# target/stage, its data and its C# policy host, which builds the session's copy of the
# default policy and builds it again at each save) and records what it runs in artifacts.txt
# before it starts (7.0): the build ID with its commit and kokewm's sha256, the sha256 of the
# configuration directory as the run reads it, the staged host's build and the SDK API its
# skel is written against (KokeSdkApi); tty_report adds the contract's tier the host said
# hello in. S8-1's configuration is the script's: s8-edges and s8-lost slow the close and the
# group switch down, so that the user can lock, power off, pull a cable or inject a loss
# during them, and s8-lost binds Mod+Shift+L to an injection. S8-2's is a copy of the user's
# ~/.config/kokewm made at the session's first run (followed links copied as files; the
# user's own stays untouched), its [policy] host commented out so that the staged host runs,
# with the session's outputs.toml when the copy has none. S8-2 stops the portals before each
# run and after it (systemctl --user stop 'xdg-desktop-portal*': m3-plan 7.0's (b)) and keeps
# the variables kokewm imports into the user's manager before and after it.
# The pre-checks of an S8 run (7.0) find the staged tree of this build, and in the main
# checkout's target/effects-runs/ (scripts/effects-run.sh) a full e2e, a 3-output load and an
# 8-hour soak that passed on this build and ran as long as S8 asks (their parameters.txt:
# phases of 120 s or more, 8 hours or more), the newest of each that did, and the packages held
# back for S8 as the full e2e found them; s8-anim's also the user's recording of Wayfire's
# effects in the main checkout's target/m4/wf-reference/, which s8-anim plays beside the
# effects; S8-2's also a run of S8-1 on this build (its s8-check), and Wayfire logged out.
# s8-load and s8-real take the load's verdict, its A/B, as load-ab.txt, which the report holds
# their misses to.
#
# S9a (m5a-plan 7.1, target/m5a/s9a/procedure.md), with Wayfire left on its VT: s9a-info dumps
# the DRM devices with drm_info -j into drm_info.json (it only reads), s9a-probe runs the K0
# probe the agent built into the main checkout's target/m5a/s9a/bin/ (kms-probe, its sha256
# beside it in kms-probe.sha256; the pre-checks find it as recorded and its dry run passing)
# with its output in the run's k0/; s9a-baseline, run by its name only when the agent asks
# for it, is s7a-baseline on a session of its own. Each run's start.txt and end.txt give the
# times of 7.1's s9a-timing. The probe takes the seat itself, puts DP-2 back as it found it
# and ends by itself (or Ctrl+C, Esc, a TERM); its exit code 0 is its pass line.
#
# S9 (m5a-plan 7.2–7.5; docs/design/m5a-s9.md), with Wayfire left on its VT: s9-1 (the planes
# and sync: s9-check, s9-cursor, s9-cursor-48, s9-scanout, s9-holds, s9-feedback, s9-capture,
# s9-effects, s9-hygiene), s9-2 (VRR and time: s9-check, s9-vrr, s9-vrr-toggle, s9-vrr-cursor,
# s9-sched, s9-hygiene), s9-3 (color, the session and recovery: s9-check, s9-hdr, s9-edges,
# s9-config, s9-lost, s9-hygiene) and s9-4 (s9-check, then two hours of use, s9-use), each a
# session of its own on a day of its own if need be; S9-R names its runs, s9-check first
# (7.6). Every S9 run runs the subject with the staged tree, as S8-1's (scripts/stage.sh), on
# the session's configuration (DP-2 at 144 Hz and scale 1.5; s9-hdr's at 60 Hz, HDR's rule),
# and records what it runs in artifacts.txt before it starts as S8's do, with kokectl's
# sha256 and Smithay's pinned rev and kokeWM's patch of it (7.0: the report's first line). Its
# pre-checks find the staged tree of this build, and in the main checkout's target/m5a/s9/ the
# gate's record of this build (gate-<ID>.txt: the whole e2e and headless_scheduler_ab, each
# passed) and the packages as the gate's e2e found them (pacman-q-<ID>.txt, 12 の 15). Each
# run but the check and the hygiene run has a helper, s9.sh, which the user (or the run
# itself: s9-sched's A/B) runs for each step of the row; each step is kept with its time in
# marks.log, which a window shows and the report cuts the run's frames by. The desktop's
# fingerprint (scripts/desktop-fingerprint.sh) is taken at the session's first run and
# compared after s9-hygiene (fingerprint.txt).
#
# S10 (m5b-plan 7.0–7.3; docs/design/m5b-s10.md), with Wayfire left on its VT: s10-1a (the
# color's core: s10-check, s10-sdr, s10-mpv, s10-path, s10-wsi, s10-hygiene), s10-1b (YUV, the
# capture, the switch and the losses: s10-check, s10-yuv, s10-capture, s10-switch, s10-lost,
# s10-hygiene) and s10-1c (144 Hz: s10-check, s10-144 with drm.debug held, s10-144-60 its 60 Hz
# comparison, s10-hygiene), each a session of its own; S10-R names its runs, s10-check first
# (7.6). Every S10 run runs as S9's do (the staged tree, the session's configuration, its
# artifacts, the helper s10.sh and marks.log, the desktop's fingerprint compared after
# s10-hygiene), on the session's configuration: DP-2 in HDR at 60 Hz and scale 1.5, but
# s10-switch's (144 Hz in SDR, switched by its helper) and s10-144's (144 Hz in HDR, a copy of
# the configuration with hdr_max_refresh_hz = 160); DP-4 and HDMI-A-2 in SDR. Its artifacts.txt
# adds the staged policy host's sha256, the packages' (packages.txt, its copy) and the test
# patterns' manifest's (m5b-s10 1.4). Its pre-checks find, besides S9's: in the main
# checkout's target/m5b/s10/ the gate's record of this build (gate-<ID>.txt: the whole e2e,
# the external apps' e2e and headless_color_budget, each passed) and the packages as the
# gate's e2e found them (pacman-q-<ID>.txt, --s10-packages), S9 passed (the S9 tree's
# s9-summary.txt) and the way back to it taken once (s9-return-*.txt, --s9-return record); the
# test patterns as their manifest's sha256 say (target/m5b/media/); grim, mpv and vulkaninfo;
# for s10-wsi the WSI test client built with this ID. The way back to S9 (--s9-return) is the
# S9 tree in the main checkout's target/session-s9 with its own build and the configuration
# its script writes: the user runs its s9-check there once before S10. S10-2 (s10-2: s10-game,
# s10-portal, s10-chromium, s10-daily; m5b-plan 7.4) is the real session in S8-2's form, with
# Wayfire logged out (M4 did not switch: J-3190): the login's runtime directory and session bus,
# a copy of the user's ~/.config/kokewm with the staged policy host, the portals stopped before
# and after each run, DP-2 in HDR at 60 Hz; its pre-checks add S10-1's run on this build.
#
# S11 (m6-plan 7.0–7.2; docs/design/m6-s11.md), with Wayfire left on its VT: s11-1a (the shell's
# core: s11-check, s11-taskbar, s11-ime, s11-launcher, s11-workspaces, s11-outputs, s11-power,
# s11-events, s11-panel, s11-hygiene) and s11-1b (the UI and the edges: s11-check, s11-decor,
# s11-glass, s11-policy, s11-edges, s11-cursor, s11-hygiene), each a session of its own; S11-R
# names its runs, s11-check first (7.4). Every S11 run runs as S10's do (the staged tree, the
# session's configuration, its artifacts, a helper, s11.sh, with marks.log, the desktop's
# fingerprint compared after s11-hygiene), DP-2 at 144 Hz in SDR and scale 1.5 (s11-outputs,
# s11-glass and s11-cursor in HDR at 60 Hz), and starts S11's test client's watches with kokeWM
# (sh s11.sh watch: foreign-toplevel, ext-workspace, output-management and DP-4's power, each
# record watch-*.jsonl, and kokectl events into events.jsonl), which tty_report reads; the test
# windows are titled S11-TITLE-<n>, which no record or log may hold. Its waybar runs on a copy
# of the user's config (m6-s11 4: the user's ~/.config/waybar read once a session, ext/workspaces
# added to modules-center; waybar/ in the session's directory with source.sha256), which a
# run refuses once the user's has changed. Its artifacts.txt adds to S10's the waybar copy's
# sha256s. Its pre-checks find, besides the staged tree: in the main checkout's target/m6/s11/
# the gate's record of this build (gate-<ID>.txt: the whole e2e, the 2-hour soak, the real
# shell clients and pre_s11, each passed) and the packages as the gate's e2e found them
# (pacman-q-<ID>.txt, --s11-packages), S10 passed (the S10 tree's s10-summary.txt) and the way
# back to it taken once (s10-return-*.txt, --s10-return record), the test client built with this
# ID, and the user's waybar config that the copy is made of. S11-2 (s11-2: s11-screenshot,
# s11-indicator, s11-daily; m6-plan 7.2) is the real session in S10-2's form, with Wayfire logged
# out; its pre-checks add S11-1's run on this build.
#
# The M6 acceptance (accept; judgment-log 89, J-5120–J-5123; m6-plan 7's note of 2026-11-06;
# target/m6/accept/procedure.md), with Wayfire left on its VT, replaces S9, S10 and S11 on the M6
# build: three runs in one session on the staged tree, DP-2 at 144 Hz in SDR and scale 1.5, about
# 40–60 minutes with the user's reading. accept-check is S11's s11-check as it is (the automatic
# smoke: 30 s, the test client's watches, kokectl's version, debug ui, output status and census);
# accept-sched is S9's s9-sched as it is (the scheduler's A/B, about 17 minutes, which decides the
# predictive render start's default: m5a-plan 12 の 16); accept-overlay keeps mpv's test pattern in
# a window on DP-2 while its helper, accept.sh, marks a warm-up and a counted section, and the
# report counts the overlay planes its frames took (the overlay default: m5a-plan 12 の 8). Each
# records S9's artifacts with the staged policy host's sha256 and the held packages' (no waybar
# copy, no desktop fingerprint). Its pre-checks keep every safety check of a session run and find
# the staged tree, the test client and, in the main checkout's target/m6/accept/, the gate's
# record of this build (gate-<ID>.txt: the whole e2e, the headless A/B, the 2-hour soak, the real
# shell clients and pre_accept, each passed) and the packages as the gate found them
# (pacman-q-<ID>.txt, --accept-packages); they ask for no S9, S10 or way back (the chain the old
# parts keep). tty_report's accept-summary.txt ends with `ACCEPT: PASS|FAIL on build <ID>` and the
# two defaults the runs support.
#
# The runs that ask for the kernel's KMS lines (spec's drm_debug: S10's s10-144, m5b-plan 4.9,
# H2) hold drm.debug at that value while they run. This script never runs sudo: drm.debug is
# root's alone (to read too), and scripts/drm-debug-guard.sh, which the user starts as root on
# this VT before the script (the line --drm-debug-guard VALUE prints), reads the value it
# finds, sets VALUE once this script writes its PID to target/tty-runs/drm-debug.hold right
# before the run, and sets the value it found back once the hold is gone: after the run, or by
# this script's EXIT trap at any other end (a Ctrl+C at a prompt, die, an error), or once this
# script's PID is gone (a KILL), or when the guard itself is ended. A guard serves one run
# (one such run per start of the script; a hold left by a KILL is waited past). The pre-checks
# find the guard waiting; the run's drm-debug.log keeps the guard's log, and a run whose
# drm.debug was not set back does not pass (its summary names the root command that sets it
# back).
#
# The subject is built beforehand, never on the VT (kokectl with it, for M2's sessions), with
# Cargo's session profile (Cargo.toml: a release that keeps the debug build's overflow checks
# and debug assertions; S5's unoptimized debug build took twice the time to draw a frame,
# and seven times for the loop's own work):
#   id=$(scripts/tty-run.sh --build-id) &&
#     KOKEWM_BUILD_ID=$id CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked \
#       --profile session -p kokewm -p kokectl &&
#     echo "$id" >target/tty-subject/BUILD
# and, for the sessions that run the C# policy (S6b, U4), its host beside it, into
# target/tty-subject/policy/ (scripts/policy-host.sh; its section names it only for this ID):
#   scripts/policy-host.sh publish
# and, for S7's s7-hang alone, the GPU hang tool beside it, with the same ID (no gate builds
# it; the pre-check finds the ID in it):
#   KOKEWM_BUILD_ID=$id CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked \
#     --profile session -p koke-render --features s7-hang --example s7_hang
# Any change to the tree afterwards (a commit, git add, an edit of a doc) changes the ID.
# The HDR probe, from its source kept as evidence (outside the workspace), from the
# repository root:
#   flock target/locks/build.lock scripts/capped.sh --mem 8G --timeout 900 -- \
#     env CARGO_TARGET_DIR=target/scratch-hdr-probe/target CARGO_BUILD_JOBS=2 \
#     TMPDIR=$PWD/target/tmp-hdr-probe-build cargo build --offline --locked \
#     --manifest-path docs/research/evidence/hdr-probe/Cargo.toml
#
# Each run writes target/tty-runs/<YYYYmmdd-HHMMSS>-<run>/: this script, cmd.txt, env.txt,
# start.txt, end.txt, stdout.log, kernel.log, desktop.log, hotplug.log (the kernel's DRM
# uevents from the start until the display state settled), exit-code and summary.txt; the
# display state before and after the run (state-before.txt, state-after.txt once it settled, and
# state-after-first.txt if it had not when first snapshotted) and the session's
# (session-before.txt, session-after.txt); for kokewm, kokewm.log, kokewm.pid, stats.log,
# cleanup.txt, rt/ (its runtime directory and session bus) and dbus.log, and without a
# session config/ (the copy it reads) and check-config.txt; for the probe,
# stderr.log and hdr-probe.log; for a run of M2's sessions, also config.toml and
# outputs.toml (what it read), check-config.txt, and its clients' files (s5-desk: ff/, the
# throwaway Firefox profile, page.html, chromium/, cliphist.db, notes.sh and notes.log, the
# notes window's lines with the time; an S6 run: bin/kokectl and kokectl.log, its helper
# scripts, s6-suspend's suspend.log, s6-scale's census-before.txt and census-after.txt,
# s6-policy's policy.pid, s6-ime's throwaway profiles; s7a-baseline: bin/kokectl,
# kokectl.log, its throwaway Firefox profile, page.html and flood.sh; s7a-lost: bin/kokectl,
# kokectl.log, its throwaway Firefox profile, lost.log and lost-driver-exit; s7a-ime:
# bin/kokectl, kokectl.log, notes.sh and notes.log; s7-hang: hang.log, hang-tool.pid,
# hang-tool-exit and hang-driver-exit; an S8 run: artifacts.txt, bin/kokectl, kokectl.log,
# trial-after.txt (the names in the session's state/trial/ after it) and its helper scripts,
# s8-load and s8-real load-ab.txt, s8-lost lost.log, s8-policy giveup.log, S8-2's runs
# portals-before.txt, portals-after.txt, imported-before.txt and imported-after.txt, and no
# rt/ or dbus.log). A run that was not started (a Ctrl+C
# while it was set up) has not-started.txt instead of logs.
# A run of kokewm without a session (M1's: check, smoke, pattern-*, flips600, and the others
# on DP-2 alone) reads config/ in its directory (--config-dir), a copy of config.toml and
# outputs.toml of the user's $XDG_CONFIG_HOME/kokewm (when that is an absolute path; else
# ~/.config/kokewm) made before it starts, links followed, whose config.toml turns the import
# of the session's environment off (its session bus is its own; the user's 2026-12-04 answer to
# J-12074) and starts none of the user's [[startup]] programs (the user's answer to J-12094
# (2)); the subject checks the copy (--check-config) before it starts. The user's files are
# only read, and kokewm keeps no state and no cache (--config-dir alone).
# kokewm runs with a runtime directory and a session bus of its own (no service
# directories), so that its clients start no portal or gvfs in the user's real session. It
# runs under the subject's reaper (`--reap-leftovers`; M2's Codex review R-03), which adopts
# what kokewm leaves (clients that outlive it, those of a kokewm KILLed at its limit) and
# ends it by the processes' identity when kokewm has ended: TERM, KILL 2 s later; cleanup.txt
# is its report (cmd.txt is the command it runs).
#
# The runs that go to the desktop and back (round_trips) wait for the routing gate (gate B of
# M2's pre-merge session): the CRTCs the desktop kept over its last pause (Wayfire's wlroots
# 0.19 and later keep them and resume on them: `connector X: Failed to disable CRTC N` after
# its last `Disabling seat` in this boot's journal) must be the kernel's, as the newest
# kokewm log of the invocation read them at its start (`connector name=X ...
# current_crtc=Some(N)`; a check run such as s5a-check comes first). Else every commit of the
# desktop fails once it is back, and nothing within kokeWM mends that: the invocation stops
# before the run and says to log out of the desktop and in again (or to restart).
#
# The desktop's VT, where the round trips switch to, is the VT of the user's one live
# (online or active) Wayland session that logind (loginctl) lists, of class user; logind
# also names the VT of a closing session, which a later login may hold (M2's pre-merge
# s6-vt-auto switched ten times to VT 2, a text login's, while Wayfire ran on VT 4).
# TTY_RUN_DESKTOP_VT=N gives it instead. The pre-checks of a real run ask logind, with it
# too, that the desktop's VT holds that live Wayland session and no other live session. An
# agent's dry run sets it (the desktop's VT changes with each login), so that the script
# asks logind nothing.
#
# The HDR runs (s4-hdr) may leave DP-2 in HDR on some ways out; scripts/tty-run.sh
# hdr-restore puts SDR back. Their pre-checks also check the probe that hdr-restore runs.
#
# Sourced (the e2e tests), it defines its functions and runs nothing.
set -uo pipefail
self=$(realpath "${BASH_SOURCE[0]}")
readonly SELF=$self
cd "$(dirname "$SELF")/.." || exit 2
# The C# default policy's host as the sessions take it (S6b's s6-policy): POLICY_HOST_DIR,
# POLICY_HOST_DLL and policy_host_section.
# shellcheck source=scripts/policy-host.sh
source scripts/policy-host.sh || exit 2

readonly CONNECTOR=DP-2
readonly SUBJECT=target/tty-subject/session/kokewm
readonly BUILD_FILE=target/tty-subject/BUILD
# The kokectl built with the subject, which each S6 run's own kokectl runs.
readonly KOKECTL=target/tty-subject/session/kokectl
# s6-suspend's suspends: the first this many seconds after kokewm listens, each this long
# (the RTC's alarm), the next this many seconds after kokewm logged the wake, which it waits
# for this long at most; sudo's credentials refreshed this often.
readonly SUSPENDS_FIRST_AFTER=30
readonly SUSPEND_SECONDS=20
readonly SUSPEND_PAUSE=30
readonly SUSPEND_WAKE_LIMIT=120
readonly SUDO_KEEPALIVE_EVERY=60
# s7a-lost's losses (m3-plan 7.1): the first this many seconds after kokewm listens, each next
# one this many seconds after kokewm logged the rebuild of the one before, which it waits for
# this long at most (the guard's 10 s for the first flip, and more).
readonly LOSSES_FIRST_AFTER=30
readonly LOSS_PAUSE=40
readonly LOSS_RECOVER_LIMIT=60
# s7a-baseline's flood (m3-plan 7.1): this many seconds after its window starts, 70 s before
# the run's end at 600 s, so that the report's last minute of DP-2 is all flood.
readonly FLOOD_AFTER=530
# The split of the missed vblanks by cause (m3-plan 3 の 52), as tty_report's misses makes it:
# the GPU's window spans the GPU times of this many lines of the head before the miss, and a
# damage within this many ns more of the due vblank is too late too.
readonly MISS_WINDOW=60
readonly MISS_MARGIN_NS=1000000
# S7's s7-hang (m3-plan 7.2): the GPU hang tool, koke-render's example built with the subject
# and its build ID (KOKEWM_BUILD_ID=$id CARGO_TARGET_DIR=target/tty-subject cargo build
# --offline --locked --profile session -p koke-render --features s7-hang --example s7_hang;
# no gate builds it); the hang this many
# seconds after kokewm listens; kokewm's lines about a loss read this long after the tool
# ended.
readonly HANG_TOOL=target/tty-subject/session/examples/s7_hang
readonly HANG_FIRST_AFTER=60
readonly HANG_SETTLE=30
# The tool's own end: its wait (60 s) and the drop of a lost device, with room; then a KILL.
readonly HANG_TOOL_LIMIT=150
# kokewm's lines of a rebuild and of its giving up (app::recovery; ADR-021, the rebuild wave's
# plan 3.2 step 8 and C2). The rebuild's carries n=, the count of rebuilds so far.
readonly GPU_RECOVERED=' INFO .*kokewm_core(::[a-z_]+)*: gpu recovered n='
readonly GPU_GAVE_UP=' (WARN|ERROR) .*kokewm_core(::[a-z_]+)*: gpu lost too often( |$)'
# kokewm's lines the suspends and the summaries read (app::tty::wake, M2 O6).
readonly WOKE=' INFO .*kokewm_core::app::tty(::[a-z_]+)*: woke from a suspend( |$)'
readonly HEAD_BACK=' INFO .*kokewm_core::app::tty(::[a-z_]+)*: the head is back from the suspend( |$)'
readonly HEAD_NOT_BACK_YET=' WARN .*kokewm_core::app::tty(::[a-z_]+)*: the head is not back from the suspend; driving it again( |$)'
readonly HEAD_GIVEN_UP=' WARN .*kokewm_core::app::tty(::[a-z_]+)*: the head did not come back from the suspend; leaving it as it is( |$)'
readonly PROBE=target/scratch-hdr-probe/target/debug/hdr-probe
# S8 (m4-plan 7): the staged tree its runs read (scripts/stage.sh), the packages it holds back
# from the full e2e on (12 の 17: the running kernel too), and the slow close and group switch
# of s8-edges and s8-lost, long enough to lock, power off, pull a cable or inject a loss during
# them (Wayfire's values elsewhere).
readonly STAGE_DATA=target/stage/usr/share/kokewm
readonly STAGE_LIB=target/stage/usr/lib/kokewm
readonly HELD_PACKAGES='mesa|lib32-mesa|vulkan-intel|lib32-vulkan-intel|xdg-desktop-portal[-a-z0-9]*|pipewire|wireplumber|fcitx5[-a-z0-9]*|obs-studio[-a-z0-9]*'
readonly SLOW_CLOSE_MS=5000
readonly SLOW_SWITCH_MS=3000
# s8-load's capture client: grim takes DP-2 this often for the load's two minutes.
readonly LOAD_SECS=120
readonly CAPTURE_EVERY=2
# S9a's K0 probe (m5a-plan 7.1): where the agent puts it in the main checkout's target/ (with
# its sha256 in kms-probe.sha256 beside it), its limit, and its time after the TERM to put
# DP-2 back; drm_info's limit.
readonly K0_PROBE_DIR=m5a/s9a/bin
readonly K0_LIMIT=600
readonly K0_KILL_AFTER=30
readonly DRM_INFO_LIMIT=30
# S9 (m5a-plan 7.0): where the gate records each build's e2e and headless A/B and the packages
# its e2e found, in the main checkout's target/.
readonly S9_RECORDS=m5a/s9
# S9's helper (m5a-s9 2): grim captures DP-2 this many times, once a second; the scheduler's
# A/B warms up this long, then switches the prediction every SCHED_SECTION s, eight times
# (m5a-plan 6.3: 17 minutes).
readonly CAPTURE_SECS=20
readonly SCHED_WARMUP=60
readonly SCHED_SECTION=120
# The flips each setting needs on each head before tty_report judges the A/B (its
# sched_ab::MIN_FLIPS); fewer fail s9-sched.
readonly SCHED_MIN_FLIPS=10000
# S9's 60 fps test pattern, and s9-effects' stand-in for a frame-buffer effect (backdrop's
# Invert, m4-plan 13): what is under the left half of HDMI-A-2 is inverted.
readonly S9_VIDEO="mpv --no-config --loop-file=inf 'av://lavfi:testsrc2=size=1920x1080:rate=60'"
readonly S9_INVERT_RECT=0,360,960,1080
# S10 (m5b-plan 7.0; m5b-s10 1.2): where the gate records each build's e2e, external apps' e2e
# and headless_color_budget and the packages its e2e found, and where the way back to S9 is
# recorded, in the main checkout's target/; the stages that record needs passed; the packages
# S10 holds back (12 の 16: the running kernel too); the test patterns (m5b-s10 3) and their
# manifest; the S9 tree, whose s9-summary.txt says whether S9 passed; the WSI test client
# s10-wsi runs (E1's `wsi_client` example, built with the subject's ID beside it, which draws
# its known pattern itself: J-3187) with the size of its window; the time between two of
# s10-lost's losses, which keeps the guard's 3 losses in 60 s away.
readonly S10_RECORDS=m5b/s10
readonly S10_GATE_STAGES='e2e ext headless_color_budget'
readonly S10_PACKAGES='linux|mesa|vulkan-intel|intel-media-driver|libva|mpv|libplacebo|proton-ge-custom[-a-z0-9]*|chromium'
readonly S10_MEDIA=m5b/media
readonly S10_SIZE=3840x2160
readonly S9_TREE=session-s9
readonly S9_SUMMARY=target/tty-runs/s9-summary.txt
readonly S10_WSI_CLIENT=target/tty-subject/session/examples/wsi_client
readonly S10_WSI_EXTENT=1920x1080
readonly S10_LOSS_SPACING=40
# S11 (m6-plan 7.0; m6-s11 1.2): where the gate records each build's whole e2e, 2-hour soak,
# real shell clients and the pre-S11 evidence of appendix C, the packages its e2e found and the
# way back to S10, in the main checkout's target/; the stages that record needs passed; the
# packages S11 holds back (12 の 24: the running kernel too); the S10 tree, whose
# s10-summary.txt says whether S10 passed; S11's test client (kokewm-core's example
# shell_client, built with the subject's ID beside it); the user's waybar config the session
# copies (read only); how long the workspace activation waits after it binds (the user locks
# meanwhile) and when the user unlocks (well after that commit, which the row asks while
# locked: J-4953), swayidle's timeout and the built-in DPMS of s11-power (12 の 10: the idle's off is
# lit by input, the outside's is not), the windows s11-events maps and unmaps (more than 1 MiB ×
# 1.5 of events: the e2e nested_shell_client_churn_lags_a_subscriber measured it), the time
# between two of s11-edges' losses, and the start of the test windows' titles.
readonly S11_RECORDS=m6/s11
readonly S11_GATE_STAGES='e2e soak real_clients pre_s11'
readonly S11_PACKAGES='linux|mesa|vulkan-intel|xdg-desktop-portal[-a-z0-9]*|pipewire|wireplumber|fcitx5[-a-z0-9]*|waybar|wdisplays|obs-studio[-a-z0-9]*'
readonly S10_TREE=session-s10
readonly S10_SUMMARY=target/tty-runs/s10-summary.txt
readonly S11_SHELL_CLIENT=target/tty-subject/session/examples/shell_client
readonly S11_ACTIVATE_AFTER=10
readonly S11_UNLOCK_AFTER=25
readonly S11_IDLE_AFTER=15
readonly S11_DPMS_TIMEOUT=60
readonly S11_CHURN_COUNT=4000
readonly S11_LOSS_SPACING=40
readonly S11_TITLE=S11-TITLE
# The M6 acceptance (judgment-log 89; m6-plan 7's note of 2026-11-06): where the gate records the
# build's stages and the packages it found, in the main checkout's target/; the stages that record
# needs passed (J-5169); the packages the acceptance holds back, of S9's and S11's held lists the
# three runs reach (the kernel and the GPU's userspace driver: J-5170; the running kernel too);
# accept-overlay's warm-up, in which the user puts mpv's window on DP-2, its counted section, and
# its limit.
readonly ACCEPT_RECORDS=m6/accept
readonly ACCEPT_GATE_STAGES='e2e headless_scheduler_ab soak real_clients pre_accept'
readonly ACCEPT_PACKAGES='linux|mesa|vulkan-intel'
readonly OVERLAY_WARMUP=30
readonly OVERLAY_SECS=120
readonly ACCEPT_OVERLAY_LIMIT=600
# The variables kokewm imports into the user's manager (app::env_import), which S8-2 keeps
# before and after each run (u4-session.sh's IMPORTED): a crash leaves them imported.
readonly IMPORTED='^(WAYLAND_DISPLAY|DISPLAY|XDG_CURRENT_DESKTOP|XCURSOR_THEME|XCURSOR_SIZE|XMODIFIERS|QT_IM_MODULES)='
# The recorded drm_info dump of this machine that the probe's restore dry run in the
# pre-checks reads, so that it opens no device (a dry run that reads the device opens the
# primary node, and only while the desktop is shown).
readonly PROBE_FACTS=docs/research/evidence/hdr-probe/fixtures/drm_info.json
readonly RUNS_DIR=target/tty-runs
readonly SESSIONS_DIR=target/tty-sessions
# drm.debug's guard (the runs that ask for the kernel's KMS lines; m5b-plan 4.9): the script
# the user starts as root, the hold this script writes its PID to while such a run runs, the
# guard's log (opened by the user's shell), how long the run waits for the guard's set and
# release, and the values drm.debug takes.
readonly DRM_DEBUG_GUARD=scripts/drm-debug-guard.sh
readonly DRM_DEBUG_HOLD=$RUNS_DIR/drm-debug.hold
readonly DRM_DEBUG_GUARD_LOG=$RUNS_DIR/drm-debug-guard.log
readonly DRM_DEBUG_WAIT=5
readonly DRM_DEBUG_NUMBER='^(0x[0-9a-fA-F]{1,8}|[0-9]{1,10})$'
# The programs that run one instance per profile (plan 7.0), as pgrep -x matches their names:
# the sessions' runs start them with throwaway profiles, so one already running (with the
# user's real profile) is refused.
readonly SINGLE_INSTANCE='firefox|thunderbird|chromium|vesktop|slack|electron[0-9]*'
# The VR runtimes, which S5 asks to stop first (plan 7.3).
readonly VR_RUNTIMES='wivrn-server|wayvr|monado-service'
readonly LOG_FILTER=${KOKEWM_LOG:-info,kokewm_core::app::tty=debug,kokewm_core::output::drm=debug,kokewm_core::backend::tty=debug,smithay::backend::session=debug,smithay::wayland::shm=debug}
readonly VKCUBE='VK_LOADER_LAYERS_DISABLE=~implicit~ vkcube --wsi wayland'
# foot runs sh -c, not the user's shell, whose rc files could reach the real session (the
# gpg-agent, tmux) through fixed paths.
readonly CLIENTS=(--run "foot --config=/dev/null sh -c 'echo foot on kokeWM; exec sleep 3600'"
  --run 'GTK_A11Y=none gtk4-demo' --run "$VKCUBE" --run weston-simple-dmabuf-feedback)
# kokewm's timeout is its --exit-after plus this, then KILL after KOKEWM_KILL_AFTER.
readonly KOKEWM_GRACE=30
readonly KOKEWM_KILL_AFTER=15
readonly PROBE_LIMIT=75
readonly PROBE_KILL_AFTER=10
# Run by sh -c: writes its pid, which the exec keeps, to the file $0, then runs the command.
# shellcheck disable=SC2016
readonly WRITE_PID_AND_EXEC='echo "$$" >"$0" && exec "$@"'
# sun_path is 108 bytes with its NUL; the runtime directory holds the bus, the wayland-N
# socket and kokewm's IPC socket, kokewm-wayland-N.sock (1 <= N <= 32).
readonly MAX_RUNTIME_DIR_LEN=84
# After the run, the display state is snapshotted every STATE_SETTLE_STEP s until it is
# back as before the run, for STATE_SETTLE_LIMIT s at most.
readonly STATE_SETTLE_STEP=0.5
readonly STATE_SETTLE_LIMIT=15
# desktop.log keeps this many lines of each message of the desktop's.
readonly DESKTOP_LOG_REPEATS=20
# The session bus of the e2e (crates/kokewm/tests/e2e/sway.rs, BUS_CONFIG): the standard
# session bus policy without service directories. ADDRESS is replaced by the bus address.
readonly BUS_CONFIG='<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>ADDRESS</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>'
# Expected warnings (plan 2.6, the G4a and CP4 reviews and U2; the same as tty_report's
# allowlist): the target and message pattern of each. Smithay's drm-master WARN once at the
# start; its WARN at each modeset from an off CRTC (it destroys the blob id 0 it read for no
# mode); calloop's WARN when a source is removed in the dispatch that had its event;
# kokewm's WARN abandoning a flip that a suspend lost (M2 O6, the designed end).
readonly -a ALLOWED=(
  ' WARN .*smithay::backend::drm::device::fd: Unable to become drm master, assuming unprivileged mode$'
  ' WARN .*smithay::backend::drm::surface::atomic: Failed to destroy old mode property blob: No such file or directory \(os error 2\)$'
  ' WARN .*calloop(::[a-z_]+)*: Received an event for non-existent source'
  ' WARN .*kokewm_core::app::tty(::[a-z_]+)*: the flip pending across the suspend did not complete; abandoning it( |$)'
)
# Smithay's WARN when KMS refused the TEST_ONLY commit before a modeset because logind had
# already dropped the DRM master. tty_report allows it only when kokewm's next line at INFO
# or above is its refusal of that frame for the session, and a pause follows that refusal
# before the next activation; this summary, more simply, when the log has such a refusal
# and a pause at all.
readonly ALLOWED_WITH_A_SESSION_REFUSAL=' WARN .*smithay::backend::drm::surface::atomic: New screen configuration invalid!:$'
readonly SESSION_REFUSAL=' INFO .*kokewm_core::app::tty: KMS refused a frame while the session goes away( |$)'
readonly SESSION_PAUSED=' INFO .*kokewm_core::app::tty: session paused( |$)'
# kokewm's WARN when activating the KMS device at a resume failed and is retried by a reset
# (the designed retry of stage 4, accepted in U2). This summary allows it as tty_report
# does: only while the session is paused and kokewm's next session line is the activation
# that ends that pause (not another pause, an activation while exiting, or its ERROR giving
# up on the activation).
readonly ALLOWED_BEFORE_A_RESUME=' WARN .*kokewm_core::app::tty: activating the KMS device failed; retrying( |$)'
readonly SESSION_ACTIVATED=' INFO .*kokewm_core::app::tty: session activated( [A-Za-z0-9_]+=|$)'
readonly ACTIVATION_GIVEN_UP=' ERROR .*kokewm_core::app::tty: activating the KMS device failed; giving up( |$)'
# Smithay's WARNs at the designed fallbacks of an HDR switch (M1b), each allowed, as by
# tty_report, only when kokewm's next line at INFO or above is the fallback's INFO:
# - KMS refused the TEST_ONLY commit of the new scanout buffers (DrmCompositor::set_format),
#   and kokewm asks again without the clear-color modifier (T1). A refused second ask
#   logs the WARN again, which no such INFO follows.
# - KMS refused a switch's first frame on Smithay's modeset path, and kokewm presents it
#   again (T3). Not expected in a session: a switch's first frames, the retries included,
#   are page flips, which Smithay does not log this for (M1b plan 14.5); kept, as it allows
#   the WARN only right before the retry. Not before the rollback's WARN: a rollback fails
#   every run but hdr-rollback, whose refusals are injected before KMS.
readonly ALLOWED_BEFORE_A_SCANOUT_RETRY=' WARN .*smithay::backend::drm::compositor: Mode-setting failed with buffer format '
readonly SCANOUT_RETRY=' INFO .*kokewm_core::output::drm::format: KMS refused the scanout buffers; asking again without the clear-color modifier( |$)'
readonly ALLOWED_BEFORE_A_FULL_STATE_RETRY=' WARN .*smithay::backend::drm::surface::atomic: New screen configuration invalid!:$'
readonly FULL_STATE_RETRY=' INFO .*kokewm_core::app::tty::hdr: the first frame of the color switch was refused; presenting it again with the whole state( |$)'
# kokewm's WARN rolling back the switch whose first frame and its retry hdr-rollback refuses on
# purpose (--debug-fail-hdr-first-frame, T3): allowed in that run only, for that step.
readonly ALLOWED_IN_HDR_ROLLBACK=' WARN .*kokewm_core::app::tty::hdr: a step of the color switch failed; rolling back( .*)? step="first_frame"( |$)'
# kokewm's WARN at each loss, its fields after it: allowed in the runs of the losses only,
# s7a-lost's injected ones (m3-plan 7.1), those the driver reports after s7-hang's GPU hang
# (7.2), and those the user injects in s8-lost, s9-lost and s10-lost; not the giving up, `gpu
# lost too often`.
readonly ALLOWED_GPU_LOST=' WARN .*kokewm_core::app::recovery(::[a-z_]+)*: gpu lost( [a-z_0-9]+=.*)?$'
# kokewm's WARN giving up on a service that keeps failing: allowed in s8-policy only, whose
# user kills the policy host five times in 20 s for it (m4-plan 7.1).
readonly ALLOWED_GIVE_UP=' WARN .*kokewm_core::app::services(::[a-z_]+)*: a service keeps failing; it is not started again until a restart is asked for( |$)'
# S11's (m6-plan 7.1; tty_report's allowlist): kokeWM's give-up on the policy host in the runs
# whose user asks it (sh s11.sh giveup; with ALLOWED_GIVE_UP), the host cut by sh s11.sh hang
# (its 5 s stop outlasts the ping) and s11-outputs' refused configuration (sh s11.sh refused).
readonly S11_GIVE_UP_RUNS=' s11-workspaces s11-decor s11-glass s11-policy '
readonly ALLOWED_POLICY_GIVE_UP=' WARN .*kokewm_core::app::policy(::[a-z_]+)*: kokeWM gave up on the policy host: its own declarations apply( |$)'
readonly ALLOWED_HOST_CUT=' WARN .*kokewm_core::app::policy(::[a-z_]+)*: cutting the policy host( |$)'
readonly ALLOWED_HEADS_REFUSED=' WARN .*kokewm_core::app::tty::heads_change(::[a-z_]+)*: the heads change was refused; nothing changed( |$)'
# kokewm's lines about a loss, which s7-hang's driver copies to hang.log: the loss, the
# rebuild, a rebuild that failed and the giving up.
readonly GPU_LOSS_LINES=' (INFO|WARN|ERROR) .*kokewm_core::app::recovery(::[a-z_]+)*: gpu (lost|recovered|recovery)( |$)'
# The kernel's lines (i915) that tell s7-hang's reset paths apart (target/m3-0/z2-rebuild/
# r0-i915.md): the hang and the reset of the hung context alone; a reset of the whole chip,
# which reaches every context on the GPU; a failed one, which wedges the GPU; bans.
readonly KERNEL_GPU_HANG='GPU HANG: '
readonly KERNEL_CONTEXT_RESET='context reset due to GPU hang'
readonly KERNEL_CHIP_RESET='Resetting chip for '
readonly KERNEL_CHIP_RESET_FAILED='Failed to reset chip|GuC failed to reset engine|wedged'
readonly KERNEL_BANNED='banned'
# kokewm's WARN of the designed retry of a head KMS refused (M2 plan 3.22), allowed, as by
# tty_report, only when that head's next outcome is the INFO that kokewm drove it (not a
# rollback, which logs its WARN, or one that left it off, its ERROR); and Smithay's WARNs of
# that refusal, allowed only when kokewm's next line at INFO or above is the retry: the
# refused TEST_ONLY commit of the head's chain (ALLOWED_BEFORE_A_SCANOUT_RETRY, and
# FORMAT_UNAVAILABLE) or of its first frame (ALLOWED_BEFORE_A_FULL_STATE_RETRY).
readonly HEAD_RETRY=' WARN .*kokewm_core::app::tty::outputs: KMS refused the head; asking again with implicit modifiers( |$)'
readonly HEAD_DRIVEN=' INFO .*kokewm_core::app::tty::outputs: head driven( |$)'
readonly HEAD_REFUSED=' (WARN|ERROR) .*kokewm_core::app::tty::outputs: (KMS refused a head; driving the heads as they were|the head cannot be driven again as it was; it is off)( |$)'
readonly FORMAT_UNAVAILABLE=' WARN .*smithay::backend::drm::compositor: Preferred format '
# The exit binding's line: how a run of M2's sessions ends as planned.
readonly EXIT_BY_BINDING=' INFO .*kokewm_core::app::actions: exiting on a binding( |$)'
# The lines that tell how a run stopped (app::stop, app::actions, app::ipc::shell).
readonly ENDINGS='exiting on a binding|exiting on kokectl'\''s request|exiting after the requested time|exiting on a signal|every client is gone|the session failed'
# kokewm's lines at INFO or above: what "kokewm's next line" means for the WARNs above.
readonly KOKEWM_LINE=' (INFO|WARN|ERROR) .*kokewm_core(::[a-z_0-9]+)*: '
# The guard's restore of the SDR default at kokewm's exit (M1b T2): read back, skipped while
# the session was paused (nothing could be written), or refused. No line: nothing to restore.
readonly RESTORE_OK=' INFO .*kokewm_core::app::tty: color restore ok( |$)'
readonly RESTORE_SKIPPED=' INFO .*kokewm_core::app::tty: color restore skipped: session paused( |$)'
readonly RESTORE_FAILED=' ERROR .*kokewm_core::app::tty: color restore failed( |$)'
# What kokewm's start found on the connector and what each write of a color state read back
# (M1b T2): the color properties with the max bpc 10 that leftover-make leaves, and the
# connector color lines, the SDR default among them (Default, no HDR metadata, max bpc 8, as
# tty_report's color::shown reads it).
readonly LEFTOVER_FOUND=' INFO .*kokewm_core::backend::tty::kms: color properties( .*)? max_bpc=10( |$)'
readonly COLOR_WRITTEN=' INFO .*kokewm_core::backend::tty::kms: connector color( |$)'
readonly SDR_WRITTEN=' INFO .*kokewm_core::backend::tty::kms: connector color colorspace=Default max_bpc=8( |$)'

readonly SCENARIOS='check smoke pattern flips600 clients validation scale150 roundtrip hdr-probe hdr-probe-commit hdr-restore s3a s3 s3final split delay hdr-pattern hdr-toggle hdr-rollback hdr-roundtrip leftover-make leftover-start s4-sdr s4-hdr s5a-check s5a-60hz s5a-144hz s5-desk s5-x s5-game s5a s5 s6-vt-auto s6-vt-bind s6-vt s6-suspend s6-suspend-lock s6-dpms s6-hotplug s6-scale s6-hdr-144 s6-hdr-on s6-hdr-restart s6-hdr s6-media s6-ime s6-policy s6a s6b s7a-check s7a-baseline s7a-lost s7a-ime s7a s7-hang s8-check s8-anim s8-wobbly s8-decor s8-groups s8-snap-grid s8-alpha s8-edges s8-policy s8-tier2 s8-load s8-lost s8-1 s8-real s8-restart s8-2 s9a-info s9a-probe s9a s9a-baseline s9-check s9-cursor s9-cursor-48 s9-scanout s9-holds s9-feedback s9-capture s9-effects s9-hygiene s9-1 s9-vrr s9-vrr-toggle s9-vrr-cursor s9-sched s9-2 s9-hdr s9-edges s9-config s9-lost s9-3 s9-use s9-4 s10-check s10-sdr s10-mpv s10-path s10-wsi s10-hygiene s10-1a s10-yuv s10-capture s10-switch s10-lost s10-1b s10-144 s10-144-60 s10-1c s10-game s10-portal s10-chromium s10-daily s10-2 s11-check s11-taskbar s11-ime s11-launcher s11-workspaces s11-outputs s11-power s11-events s11-panel s11-hygiene s11-1a s11-decor s11-glass s11-policy s11-edges s11-cursor s11-1b s11-screenshot s11-indicator s11-daily s11-2 accept-check accept-sched accept-overlay accept'
# The vkcube window is at the top left, 500 x 500 logical pixels: the still rectangle of
# split covers part of it and of the background.
readonly INVERT_RECT=300,200,600,400
readonly INVERT_MOVING=256,256

interrupted=false
ended_by_signal=false
# The newest kokewm log of the invocation with the kernel's CRTCs (the routing gate's).
routing_log=
# The sessions whose configuration a dry run has shown.
declare -A sessions_shown=()
# Whether this script holds drm.debug (its PID in DRM_DEBUG_HOLD).
drm_debug_held=false
trap 'interrupted=true' INT TERM HUP
# Every end of the script lets drm.debug go and stops sudo's keepalive (on_exit).
trap on_exit EXIT
# Ctrl+Z would stop kokewm as the DRM master with no time limit, and Ctrl+\ would end this
# script without its cleanup: both are ignored (kokewm and timeout inherit it).
trap '' TSTP QUIT

die() {
  echo "tty-run: $*" >&2
  exit 2
}

# The ID of the source tree: HEAD, the changes against it, and the untracked files with their
# contents.
build_id() {
  local head changes untracked
  head=$(git --no-optional-locks rev-parse --short=12 HEAD) || return 1
  changes=$(git --no-optional-locks diff HEAD --binary --no-color --no-ext-diff |
    sha256sum | cut -c1-12)
  untracked=$(git --no-optional-locks ls-files --others --exclude-standard -z |
    xargs -0 -r sha256sum | sha256sum | cut -c1-12)
  echo "$head-$changes-$untracked"
}

# The runs of a scenario, one per line.
expand() {
  case $1 in
    s3a) expand check && expand smoke && expand pattern ;;
    s3) for s in flips600 clients validation scale150 roundtrip hdr-probe; do expand "$s" || return; done ;;
    # The acceptance session 3 (M1a stage 5): S3 with the check first and without the probe.
    s3final) for s in check flips600 clients validation scale150 roundtrip; do expand "$s" || return; done ;;
    # S4 (M1b chapter 7), in two groups; each can be run alone.
    s4-sdr) printf '%s\n' split delay ;;
    s4-hdr) printf '%s\n' hdr-pattern hdr-toggle hdr-rollback hdr-roundtrip leftover-make leftover-start ;;
    # S5a and S5 (M2 plan 7.2, 7.3), each a session of its own.
    s5a) printf '%s\n' s5a-check s5a-60hz s5a-144hz ;;
    s5) printf '%s\n' s5-desk s5-x s5-game ;;
    # S6a and S6b (M2 plan 7.5, 7.6), each a session of its own; s6-suspend-lock (one suspend
    # with the screen locked before it) is S6a's optional run, run by its name.
    s6a) for s in s6-vt s6-suspend s6-dpms s6-hotplug s6-scale s6-hdr s6-media; do
      expand "$s" || return
    done ;;
    s6b) printf '%s\n' s6-ime s6-policy ;;
    # S7a (m3-plan 7.1): its check first, which reads the kernel's CRTCs for the routing gate.
    s7a) printf '%s\n' s7a-check s7a-baseline s7a-lost s7a-ime ;;
    # S8 (m4-plan 7.1, 7.2): each part a session of its own, on days of their own if need be.
    # S8-1's check comes first: the routing gate of s8-edges reads its kernel's CRTCs.
    s8-1) printf '%s\n' s8-check s8-anim s8-wobbly s8-decor s8-groups s8-snap-grid s8-alpha \
      s8-edges s8-policy s8-tier2 s8-load s8-lost ;;
    s8-2) printf '%s\n' s8-real s8-restart ;;
    # S9a (m5a-plan 7.1): drm_info's dump, then the K0 probe; s9a-baseline runs by its name, only
    # when the agent asks for it.
    s9a) printf '%s\n' s9a-info s9a-probe ;;
    # S9 (m5a-plan 7.2–7.5): each a session of its own, its check first; S9-R names its runs.
    s9-1) printf '%s\n' s9-check s9-cursor s9-cursor-48 s9-scanout s9-holds s9-feedback \
      s9-capture s9-effects s9-hygiene ;;
    s9-2) printf '%s\n' s9-check s9-vrr s9-vrr-toggle s9-vrr-cursor s9-sched s9-hygiene ;;
    s9-3) printf '%s\n' s9-check s9-hdr s9-edges s9-config s9-lost s9-hygiene ;;
    s9-4) printf '%s\n' s9-check s9-use ;;
    # S10 (m5b-plan 7.1–7.3): each a session of its own, its check first; S10-R names its runs.
    s10-1a) printf '%s\n' s10-check s10-sdr s10-mpv s10-path s10-wsi s10-hygiene ;;
    s10-1b) printf '%s\n' s10-check s10-yuv s10-capture s10-switch s10-lost s10-hygiene ;;
    s10-1c) printf '%s\n' s10-check s10-144 s10-144-60 s10-hygiene ;;
    # S10-2 (7.4): the real session, with Wayfire logged out (S8-2's form; J-3190).
    s10-2) printf '%s\n' s10-game s10-portal s10-chromium s10-daily ;;
    # S11 (m6-plan 7.1, 7.2; m6-s11 1.1): S11-1 in two sessions, each its check first (J-3378);
    # S11-R names its runs.
    s11-1a) printf '%s\n' s11-check s11-taskbar s11-ime s11-launcher s11-workspaces s11-outputs \
      s11-power s11-events s11-panel s11-hygiene ;;
    s11-1b) printf '%s\n' s11-check s11-decor s11-glass s11-policy s11-edges s11-cursor s11-hygiene ;;
    # S11-2 (7.2): the real session, with Wayfire logged out (S10-2's form).
    s11-2) printf '%s\n' s11-screenshot s11-indicator s11-daily ;;
    # The M6 acceptance (judgment-log 89): the smoke, the A/B and the overlay count in one session.
    accept) printf '%s\n' accept-check accept-sched accept-overlay ;;
    s6-vt) printf '%s\n' s6-vt-auto s6-vt-bind ;;
    s6-hdr) printf '%s\n' s6-hdr-144 s6-hdr-on s6-hdr-restart ;;
    pattern) printf '%s\n' pattern-linear pattern-tiled pattern-ccs pattern-all ;;
    check | smoke | flips600 | clients | validation | scale150 | roundtrip | hdr-probe | \
      hdr-probe-commit | hdr-restore | split | delay | hdr-pattern | hdr-toggle | \
      hdr-rollback | hdr-roundtrip | leftover-make | leftover-start | s5a-check | s5a-60hz | \
      s5a-144hz | s5-desk | s5-x | s5-game | s6-vt-auto | s6-vt-bind | s6-suspend | \
      s6-suspend-lock | s6-dpms | s6-hotplug | s6-scale | s6-hdr-144 | s6-hdr-on | \
      s6-hdr-restart | s6-media | s6-ime | s6-policy | s7a-check | s7a-baseline | s7a-lost | \
      s7a-ime | s7-hang | s8-check | s8-anim | s8-wobbly | s8-decor | s8-groups | \
      s8-snap-grid | s8-alpha | s8-edges | s8-policy | s8-tier2 | s8-load | s8-lost | \
      s8-real | s8-restart | s9a-info | s9a-probe | s9a-baseline | s9-check | s9-cursor | \
      s9-cursor-48 | s9-scanout | s9-holds | s9-feedback | s9-capture | s9-effects | \
      s9-hygiene | s9-vrr | s9-vrr-toggle | s9-vrr-cursor | s9-sched | s9-hdr | s9-edges | \
      s9-config | s9-lost | s9-use | s10-check | s10-sdr | s10-mpv | s10-path | s10-wsi | \
      s10-hygiene | s10-yuv | s10-capture | s10-switch | s10-lost | s10-144 | s10-144-60 | \
      s10-game | s10-portal | s10-chromium | s10-daily | s11-check | s11-taskbar | s11-ime | \
      s11-launcher | s11-workspaces | s11-outputs | s11-power | s11-events | s11-panel | \
      s11-hygiene | s11-decor | s11-glass | s11-policy | s11-edges | s11-cursor | \
      s11-screenshot | s11-indicator | s11-daily | accept-check | accept-sched | \
      accept-overlay) echo "$1" ;;
    *) return 1 ;;
  esac
}

# Sets kind (kokewm; probe, the HDR probe; info, drm_info; k0, the K0 probe), hdr (whether a
# kokewm run shows HDR or starts from the HDR
# that leftover-make left: it may leave DP-2 in HDR), ends (exit: it ends by itself; kill:
# it is KILLed at its limit on purpose, so 137 is its success; binding: the user ends it with
# the exit binding before its limit), limit (seconds before the run ends), what (for the
# user) and args (after the common part of the command) for run $1 in directory $2; for a
# run of M2's and M3's sessions also session (s5a, s5, s6a, s6b, s7a, s7: its configuration
# directory), outputs (the outputs.toml it writes before it starts: 60hz or 144hz, DP-2's
# refresh, 60hz-hdr with DP-2 in HDR; or kept, the one the run saved_by saved in the
# session), programs (that it starts) and files (it writes in its directory, each
# PATH:FUNCTION printing it, given the directory); for an S6 run (and S7a's but the check)
# also run_config (its config.toml is written before it, as it asks), ime (the input method,
# on copies of the user's fcitx5 configuration: s6-ime, s7a-ime), policy (the C# policy's host), suspends (how many times the script
# suspends the machine while it runs) and log_filter (kokewm's KOKEWM_LOG); for s7a-lost
# also losses (how many GPU device losses the script injects while it runs); for s7-hang also
# hang (the GPU hang tool runs once while it runs); for an S8 run also s8 (its part, 1 or 2;
# empty for the other runs), reference (s8-anim: it plays the user's recording of Wayfire's
# effects), slow (s8-edges, s8-lost: the slow close and group switch), inject (s8-lost:
# Mod+Shift+L injects a loss) and load_ab (s8-load, s8-real: the load's A/B as load-ab.txt); for
# an S9 run also s9 (true: the staged tree, its artifacts, its pre-checks), cursor_size (its
# config.toml's cursor) and fingerprint (s9-hygiene: the desktop's fingerprint compared after
# it); for an S10 run also s10 (true: S9's and S10's pre-checks and artifacts), hdr_refresh
# (s10-144: config.toml's [outputs] hdr_max_refresh_hz) and wsi (s10-wsi: the WSI test client);
# real (S8-2's, S10-2's and S11-2's runs: the real session, with Wayfire logged out, on the
# login's own runtime directory and session bus, on a copy of the user's ~/.config/kokewm, the
# portals stopped before and after it); for an S11 run also s11 (true: S11's pre-checks and
# artifacts, the waybar copy) and dpms (config.toml's [power] dpms_timeout: s11-power's); for
# the acceptance's runs also accept (true: its pre-checks and artifacts; s9 and s11 false).
spec() {
  local run=$1 dir=$2
  kind=kokewm hdr=false ends=exit session='' outputs='' saved_by=''
  run_config=false ime=false policy=false suspends=0 losses=0 hang=false log_filter=$LOG_FILTER
  s8='' reference=false slow=false inject=false load_ab=false
  s9=false cursor_size=24 fingerprint=false drm_debug=''
  s10=false hdr_refresh='' wsi=false real=false
  s11=false dpms=0 accept=false
  args=() programs=() files=()
  # S6's runs: a foot window in the run's directory, where the user types the run's kokectl
  # commands and runs its helper scripts.
  local typing
  typing=$(command_line foot --config=/dev/null --working-directory "$dir" sh)
  # S8's windows (m4-plan 7.1): foot with kokeWM's decorations (server-side: the title bar's
  # minimize button), with its own (client-side), translucent (alpha 0.8, decorated by
  # kokeWM), the notes window, gtk4-demo (popups), mpv's test pattern (and through
  # dmabuf-wayland, a subsurface).
  local ssd csd translucent notes pattern subsurface
  ssd=$(command_line foot --config=/dev/null -o csd.preferred=server sh -c 'echo foot; exec sleep 36000')
  csd=$(command_line foot --config=/dev/null -o csd.preferred=client sh -c 'echo foot; exec sleep 36000')
  translucent=$(command_line foot --config=/dev/null -o csd.preferred=server -o colors-dark.alpha=0.8 sh -c 'echo foot; exec sleep 36000')
  notes=$(command_line foot --config=/dev/null --title notes sh "$dir/notes.sh")
  pattern="mpv --no-config --loop-file=inf 'av://lavfi:testsrc2=size=1920x1080:rate=60'"
  subsurface="mpv --no-config --vo=dmabuf-wayland --loop-file=inf 'av://lavfi:testsrc2=size=1920x1080:rate=60'"
  case $run in
    check)
      limit=10
      what='checks the seat, GPU, KMS output and scanout format; the screen does not change'
      args=(--tty-check --exit-after 10s) ;;
    smoke)
      limit=20
      what='weston-simple-shm on DP-2: a black background and a small animated window'
      args=(--exit-after 20s --run weston-simple-shm) ;;
    pattern-*)
      limit=25
      what="vkcube on DP-2 with --modifiers ${run#pattern-}: a spinning cube"
      args=(--exit-after 25s --modifiers "${run#pattern-}" --run "$VKCUBE") ;;
    flips600)
      limit=60
      what='vkcube for 600 frames, then kokewm ends when it exits'
      args=(--exit-after 60s --exit-when-clients-exit --run "$VKCUBE --c 600") ;;
    clients)
      limit=60
      what='foot, gtk4-demo, vkcube and weston-simple-dmabuf-feedback, cascaded from the top left'
      args=(--exit-after 60s "${CLIENTS[@]}") ;;
    validation)
      limit=60
      what='the four clients with Vulkan validation (fatal)'
      args=(--exit-after 60s "${CLIENTS[@]}" --validation fatal) ;;
    scale150)
      limit=30
      what='the four clients at scale 1.5, as on the desktop'
      args=(--exit-after 30s "${CLIENTS[@]}" --tty-scale 1.5) ;;
    roundtrip)
      limit=300
      what="vkcube; after 20 s kokewm switches to the desktop (VT ${desktop_vt:-?}), return with Ctrl+Alt+F${XDG_VTNR:-3}; three times, then it ends 20 s after the third return (leaving again puts that off until 20 s after the next return). While the desktop is shown, use only Ctrl+Alt+F${XDG_VTNR:-3}, ssh or the agent: no SysRq there"
      args=(--exit-after 300s --tty-vt-roundtrip "${desktop_vt:-?}:20s" --run "$VKCUBE") ;;
    split)
      limit=60
      what="vkcube with what is under two rectangles inverted: a still one over part of vkcube and of the background ($INVERT_RECT), and one moving (${INVERT_MOVING/,/ x }); with Vulkan validation (fatal)"
      args=(--exit-after 60s --run "$VKCUBE" --debug-invert "$INVERT_RECT"
        --debug-invert-moving "$INVERT_MOVING" --validation fatal) ;;
    delay)
      limit=20
      what='vkcube with 25 ms of GPU work added to every frame (recorded, not judged): it must not break up'
      args=(--exit-after 20s --run "$VKCUBE" --debug-gpu-delay 25) ;;
    hdr-pattern)
      hdr=true limit=180
      what='HDR10 from the start: the HDR test pattern (PQ steps, BT.709 and BT.2020 patches, a gray ramp, the comparison band) and vkcube. The brightest patch (under 5 % of the screen) holds the highest PQ code'
      args=(--exit-after 180s --tty-hdr on --debug-hdr-pattern --run "$VKCUBE") ;;
    hdr-toggle)
      hdr=true limit=80
      what="the HDR test pattern, starting in SDR: HDR at 20 s, SDR at 40 s, HDR at 60 s; it ends in HDR at 80 s, and kokewm puts SDR back as it exits. Compare the pattern's 203 cd/m2 white in SDR and in HDR"
      args=(--exit-after 80s --debug-hdr-pattern --tty-hdr-toggle "20,40,60") ;;
    hdr-rollback)
      hdr=true limit=40
      what='SDR, then HDR at 10 s; at 25 s the switch back to SDR is made to fail at its first frame, and kokewm rolls back to HDR (dark twice within a second) and goes on in HDR until 40 s'
      args=(--exit-after 40s --tty-hdr-toggle "10,25" --debug-fail-hdr-first-frame 2) ;;
    hdr-roundtrip)
      hdr=true limit=300
      what="HDR10 from the start; after 20 s kokewm switches to the desktop (VT ${desktop_vt:-?}), which must show its normal SDR; return with Ctrl+Alt+F${XDG_VTNR:-3}, and DP-2 must be HDR again (the monitor's OSD); three times, then it ends 20 s after the third return. While the desktop is shown, use only Ctrl+Alt+F${XDG_VTNR:-3}, ssh or the agent: no SysRq there"
      args=(--exit-after 300s --tty-hdr on --tty-vt-roundtrip "${desktop_vt:-?}:20s") ;;
    leftover-make)
      hdr=true ends=kill limit=10
      what='HDR10 from the start, KILLed after 10 s on purpose: DP-2 and the console stay in HDR until the next run, leftover-start, resets them'
      args=(--exit-after 60s --tty-hdr on) ;;
    leftover-start)
      hdr=true limit=10
      what='SDR for 10 s: its start must put back what leftover-make left (Colorspace, the HDR metadata, max bpc)'
      args=(--exit-after 10s) ;;
    s5a-check)
      session=s5a outputs=60hz limit=10
      what="checks the seat, the GPU and KMS, and names the three monitors by their EDIDs, each with the [[output]] of the session's outputs.toml that applies to it; the screen does not change"
      args=(--tty-check --exit-after 10s) ;;
    s5a-60hz | s5a-144hz)
      session=s5a outputs=${run#s5a-} ends=binding limit=600
      programs=(foot)
      what="the three monitors, DP-2 at ${outputs%hz} Hz and scale 1.5, with foot. For at least 60 s look at the borders between the monitors, the cursor and the input; type in foot; make a VT round trip: Ctrl+Alt+F${desktop_vt:-2} (the desktop), then Ctrl+Alt+F${XDG_VTNR:-3} (back); then end the run with Mod+Shift+E pressed twice within 2 s"
      args=(--run "foot --config=/dev/null sh") ;;
    s5-desk)
      session=s5 outputs=144hz ends=binding limit=3600
      programs=(waybar mako foot firefox chromium thunar dolphin wl-paste cliphist alacritty wofi swaylock)
      files=(ff/user.js:firefox_prefs page.html:test_page notes.sh:notes_script)
      what="the desktop for 20 minutes or longer, DP-2 at 144 Hz and scale 1.5: waybar, mako, foot, a notes window (a foot: each line you type there is kept with the time), firefox and chromium (throwaway profiles), thunar, dolphin and cliphist; alacritty with Mod+Return, swaylock with Mod+Shift+Escape. Look at the borders, sharpness, cursor, menus, moving and resizing, the bindings, the clipboard (copy between apps), notifications (notify-send in foot), lock and unlock; make three VT round trips (Ctrl+Alt+F${desktop_vt:-2}, then Ctrl+Alt+F${XDG_VTNR:-3}); end with Mod+Shift+E twice"
      args=(--run waybar --run mako --run "foot --config=/dev/null sh"
        --run "$(command_line foot --config=/dev/null --title notes sh "$dir/notes.sh")"
        --run "$(command_line firefox --no-remote --profile "$dir/ff" "$dir/page.html")"
        --run "$(command_line chromium "--user-data-dir=$dir/chromium" --ozone-platform=wayland --no-first-run --no-default-browser-check --password-store=basic "$dir/page.html")"
        --run "$(command_line thunar "$dir")" --run "$(command_line dolphin "$dir")"
        --run "$(command_line wl-paste --watch cliphist -db-path "$dir/cliphist.db" store)") ;;
    s5-x)
      session=s5 outputs=144hz ends=binding limit=900
      programs=(xterm xeyes xwayland-satellite)
      what="X clients through xwayland-satellite, started at their first connection: xterm and xeyes; start your own X apps from xterm. Type in xterm; end with Mod+Shift+E twice"
      args=(--run "xterm -e sh" --run xeyes) ;;
    s5-game)
      session=s5 outputs=144hz ends=binding limit=1200
      programs=(foot xterm)
      what="a game with mouselook: start a native Wayland game from foot (an X game from xterm, only to note how it behaves), play, and end with Mod+Shift+E twice"
      args=(--run "foot --config=/dev/null sh" --run "xterm -e sh") ;;
    s6-*)
      session=s6a outputs=144hz ends=binding run_config=true
      files=(bin/kokectl:kokectl_wrapper)
      programs=(foot vkcube)
      args=(--run "$VKCUBE" --run "$typing")
      local back="Ctrl+Alt+F${XDG_VTNR:-3}" away="Ctrl+Alt+F${desktop_vt:-2}"
      case $run in
        s6-vt-auto)
          ends=exit limit=600
          what="vkcube and foot; kokeWM switches to the desktop (VT ${desktop_vt:-?}) 20 s into each period it is shown, ten times: return each time with $back. It ends by itself 20 s after the tenth return (leaving again puts that off until 20 s after the next return). While the desktop is shown, use only $back, ssh or the agent: no SysRq there"
          args+=(--exit-after 600s --tty-vt-roundtrip "${desktop_vt:-?}:20s:10") ;;
        s6-vt-bind)
          limit=600
          what="vkcube and foot: make two VT round trips by the binding ($away, the desktop, then $back), then end with Mod+Shift+E pressed twice within 2 s" ;;
        s6-suspend | s6-suspend-lock)
          limit=1200 suspends=10
          programs+=(systemctl rtcwake sudo jq systemd-inhibit)
          args+=(--run "$(command_line foot --config=/dev/null --title suspends tail -n +1 -F "$dir/suspend.log")")
          what="ten suspends of about $SUSPEND_SECONDS s each, which the script makes (sudo -n rtcwake -m no -s $SUSPEND_SECONDS, then systemctl suspend): the first $SUSPENDS_FIRST_AFTER s after kokeWM starts, each next one $SUSPEND_PAUSE s after the wake; the suspends window shows each step. After each wake, look that every monitor shows kokeWM again and vkcube spins. After the tenth (about 12 minutes; the window says done), end with Mod+Shift+E pressed twice within 2 s"
          if [[ $run == s6-suspend-lock ]]; then
            limit=600 suspends=1
            programs+=(swayidle swaylock)
            args+=(--run "swayidle -w before-sleep 'swaylock -f'")
            what="one suspend of about $SUSPEND_SECONDS s with the screen locked before it (swayidle's before-sleep runs swaylock), which the script makes $SUSPENDS_FIRST_AFTER s after kokeWM starts (sudo -n rtcwake -m no -s $SUSPEND_SECONDS, then systemctl suspend): after the wake, unlock with your password, look that every monitor shows kokeWM, then end with Mod+Shift+E pressed twice within 2 s"
          fi ;;
        s6-dpms)
          hdr=true outputs=60hz-hdr limit=1200
          files+=(dpms.sh:dpms_script)
          what="DP-2 at 60 Hz in HDR. In foot type: sh dpms.sh — it runs kokectl output '*' power off, waits 5 s, kokectl output '*' power on, ten times, then kokectl output DP-2 power off and on ten times (about 6 minutes), and says done. Hands off the mouse and keyboard while it runs (input powers the monitors on). Look how long each monitor takes to show again and at DP-2's HDR colors after each; end with Mod+Shift+E pressed twice within 2 s" ;;
        s6-hotplug)
          limit=1800
          files+=(hotplug-watch.sh:hotplug_watch_script)
          args+=(--run "$(command_line foot --config=/dev/null --title hotplug sh "$dir/hotplug-watch.sh")")
          what="press DP-4's power button (off, about 10 s, on) three times, then the AV amplifier's (HDMI-A-2) twice: no window should move (DP-4 stays connected while it is off, or its connector flaps for under a second; the amplifier's for about 2 s; kokeWM takes a monitor for gone after 5 s). Then unplug DP-4's cable once (the only unplug of the session: the connector wears), wait about 10 s (its windows move to the other monitors after 5 s) and plug it back (they come back). The hotplug window counts the kernel's hotplug events and shows the monitors kokeWM saw go and come; end with Mod+Shift+E pressed twice within 2 s" ;;
        s6-scale)
          limit=900
          files+=(scale.sh:scale_script)
          what="in foot type: sh scale.sh — it runs kokectl debug census, kokectl output DP-2 scale 1, 1.25, 1.5, 1.75 and 2 four times (4 s each) and back to 1.5, DP-4 the same once and back to 1, then kokectl debug census again (about 2 minutes). Move the pointer over the borders meanwhile; look for gaps or overlaps between the monitors, the cursor's size, and windows you cannot reach; end with Mod+Shift+E pressed twice within 2 s" ;;
        s6-hdr-144)
          hdr=true limit=600
          what="DP-2 at 144 Hz. In foot type: kokectl output DP-2 hdr on — kokeWM refuses it (it drives HDR up to 60 Hz: hdr_max_refresh_hz) and DP-2 stays SDR; end with Mod+Shift+E pressed twice within 2 s" ;;
        s6-hdr-on)
          hdr=true outputs=60hz limit=600
          what="DP-2 at 60 Hz in SDR. In foot type: kokectl output DP-2 hdr on --save — DP-2 goes dark for about 3 s and shows HDR (the monitor's OSD), kept in outputs.toml; compare the windows' white with SDR's; end with Mod+Shift+E pressed twice within 2 s (kokeWM puts SDR back as it exits)" ;;
        s6-hdr-restart)
          hdr=true outputs=kept saved_by=s6-hdr-on limit=600
          what="kokeWM starts again from the outputs.toml s6-hdr-on saved: DP-2 must show HDR from the start (the monitor's OSD). In foot type: kokectl output DP-2 hdr off --save — DP-2 shows SDR again; end with Mod+Shift+E pressed twice within 2 s" ;;
        s6-media)
          ends=exit limit=600
          programs=(mpv vkcube)
          args=(--exit-after 600s --run "$VKCUBE" --run "mpv --no-config --loop-file=inf --video-sync=display-resample 'av://lavfi:testsrc2=size=1920x1080:rate=60'")
          what="a 60 fps video (mpv, a test pattern; i shows its timing) and vkcube for 10 minutes: look for stutter and torn or late frames, on DP-2 at 144 Hz and on the 60 Hz monitors (move them between the monitors); it ends by itself" ;;
        s6-ime)
          session=s6b ime=true limit=3600
          programs=(fcitx5 foot gtk4-demo thunderbird dolphin firefox chromium electron)
          files+=(ff/user.js:firefox_prefs tb/user.js:thunderbird_prefs page.html:ime_test_page
            electron-app/package.json:electron_package electron-app/main.js:electron_main
            notes.sh:notes_script)
          args=(--run "$typing"
            --run "$(command_line foot --config=/dev/null --title notes sh "$dir/notes.sh")"
            --run 'GTK_A11Y=none gtk4-demo'
            --run "$(command_line thunderbird --no-remote --profile "$dir/tb")"
            --run "$(command_line dolphin "$dir")"
            --run "$(command_line firefox --no-remote --profile "$dir/ff" "$dir/page.html")"
            --run "$(command_line chromium "--user-data-dir=$dir/chromium" --ozone-platform=wayland --enable-wayland-ime --wayland-text-input-version=3 --no-first-run --no-default-browser-check --password-store=basic "$dir/page.html")"
            --run "$(command_line electron --ozone-platform=wayland --enable-wayland-ime --wayland-text-input-version=3 "--user-data-dir=$dir/electron" "$dir/electron-app")")
          what="Japanese input with fcitx5-skk, on copies of your fcitx5 configuration and dictionary (your own stay untouched): foot, gtk4-demo, thunderbird, dolphin, firefox, chromium and an Electron app (all with throwaway profiles; the browsers and the Electron app show a test page). In each: type and convert, look at the candidate window on DP-2 (1.5) and on DP-4 (1.0), open a right-click menu while the input method is on, hold a key down, reconvert as you do with SKK. Then in foot type: kokectl ime restart — and type again in each. Note what you see in the notes window; end with Mod+Shift+E pressed twice within 2 s" ;;
        s6-policy)
          session=s6b policy=true limit=2400
          log_filter=$LOG_FILTER,kokewm_core::app::policy=debug
          programs=(dotnet foot gtk4-demo dolphin)
          files+=(notes.sh:notes_script)
          args=(--run "$typing"
            --run "$(command_line foot --config=/dev/null --title notes sh "$dir/notes.sh")"
            --run 'GTK_A11Y=none gtk4-demo' --run "$(command_line dolphin "$dir")")
          what="the C# default policy: use the windows as every day (Alt+Tab, Mod+Up and Mod+Down, Alt+Mod+F, Mod+drag), switch workspaces with Ctrl+Mod+arrows and move windows with Ctrl+Shift+Mod+arrows. In foot type: kill -KILL \$(cat policy.pid) — the policy dies and comes back by itself: no window may move, and Alt+Tab still reaches every window; do it again on workspace 2, then type: kokectl policy restart. Note what you see in the notes window; end with Mod+Shift+E pressed twice within 2 s" ;;
        *) die "no run $run" ;;
      esac ;;
    s7a-check)
      session=s7a outputs=144hz limit=10
      what="checks the seat, the GPU and KMS, and names the three monitors by their EDIDs, each with the [[output]] of the session's outputs.toml that applies to it (DP-2 at 144 Hz, as S7a's runs drive it); the screen does not change"
      args=(--tty-check --exit-after 10s) ;;
    s7a-baseline | s9a-baseline)
      session=${run%-baseline} outputs=144hz run_config=true limit=600
      files=(bin/kokectl:kokectl_wrapper ff/user.js:firefox_prefs page.html:test_page
        flood.sh:flood_script)
      programs=(foot firefox mpv seq)
      args=(--exit-after 600s --run "$typing"
        --run "$(command_line foot --config=/dev/null --title flood sh "$dir/flood.sh")"
        --run "$(command_line firefox --no-remote --profile "$dir/ff" "$dir/page.html")"
        --run "mpv --no-config --loop-file=inf --video-sync=display-resample 'av://lavfi:testsrc2=size=1920x1080:rate=60'")
      what="ten minutes of the session's load, DP-2 at 144 Hz and scale 1.5: foot, firefox (a throwaway profile, a local page), mpv (a test pattern, as in s6-media) and the flood window (a foot), which says when, about 9 minutes in, it floods itself with seq: before then, move it to DP-2 (Mod+drag) and make it fullscreen with Alt+Mod+F, and keep your hands off afterwards. Meanwhile click, drag and Mod+drag the other windows with the mouse (one mouse), and in foot type: kokectl debug frames — kokeWM answers with each output's frame times. The run ends by itself after 10 minutes" ;;
    s7a-ime)
      session=s7a outputs=144hz ends=binding run_config=true ime=true limit=900
      files=(bin/kokectl:kokectl_wrapper notes.sh:notes_script)
      programs=(fcitx5 foot)
      args=(--run "$typing"
        --run "$(command_line foot --config=/dev/null --title notes sh "$dir/notes.sh")")
      what="Japanese input with fcitx5-skk in foot, after Smithay's upgrade, on copies of your fcitx5 configuration and dictionary (your own stay untouched): type, convert and commit in foot, and look at the candidate window on DP-2 (1.5) and on DP-4 (1.0; move foot there with Mod+drag). Then in foot type: kokectl ime restart — and type again. Note what you see in the notes window; end with Mod+Shift+E pressed twice within 2 s" ;;
    s7a-lost)
      session=s7a outputs=144hz ends=binding run_config=true limit=900 losses=5
      files=(bin/kokectl:kokectl_wrapper ff/user.js:firefox_prefs page.html:test_page)
      programs=(foot firefox mpv gtk4-demo)
      args=(--debug-allow-gpu-lost
        --run "$(command_line foot --config=/dev/null --title losses tail -n +1 -F "$dir/lost.log")"
        --run "$(command_line firefox --no-remote --profile "$dir/ff" "$dir/page.html")"
        --run "mpv --no-config --loop-file=inf --video-sync=display-resample 'av://lavfi:testsrc2=size=1920x1080:rate=60'"
        --run 'GTK_A11Y=none gtk4-demo')
      what="five GPU device losses, which the script injects (kokectl debug gpu-lost): the first $LOSSES_FIRST_AFTER s after kokeWM starts, each next one $LOSS_PAUSE s after kokeWM rebuilt its device; foot (the losses window shows each step), firefox (a throwaway profile), mpv (a test pattern) and gtk4-demo. Only watch: after each loss every monitor should come back within about a second, the windows as they were and the video playing. After the fifth (about 4 minutes; the window says done), end with Mod+Shift+E pressed twice within 2 s" ;;
    s7-hang)
      session=s7 outputs=144hz ends=binding limit=600 hang=true
      programs=(foot mpv gtk4-demo)
      args=(--debug-rebuild-real-loss
        --run "$(command_line foot --config=/dev/null --title hang tail -n +1 -F "$dir/hang.log")"
        --run "mpv --no-config --loop-file=inf --video-sync=display-resample 'av://lavfi:testsrc2=size=1920x1080:rate=60'"
        --run 'GTK_A11Y=none gtk4-demo')
      what="S7's GPU hang: $HANG_FIRST_AFTER s after kokeWM starts, the script runs the GPU hang tool once, from another process (one pass of about 15 s, which the kernel's reset may cut short); foot (the hang window shows each step), mpv (a test pattern) and gtk4-demo. Only watch: the monitors may freeze for up to about half a minute; kokeWM may lose its device and rebuild it, or only freeze (both are results). When the hang window says done, end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-*)
      spec_s8 "$run" "$dir" ;;
    s9a-info)
      kind=info limit=$DRM_INFO_LIMIT
      what="drm_info's dump of the DRM devices into drm_info.json (vrr_capable, the planes, SIZE_HINTS, IN_FORMATS and the planes' and CRTCs' properties); it only reads: the screen does not change"
      args=(-j) ;;
    s9a-probe)
      kind=k0 limit=$K0_LIMIT
      what="the K0 probe on DP-2 (target/m5a/s9a/procedure.md has its stages and the form): gray, then navy with a square at 64, 128 and 256 px (5 s each), then VRR on (teal) and off (gray) six times 10 s apart — note the OSD's rate and any black at each change — then purple: Ctrl+Alt+F${desktop_vt:-<W>} to the desktop, about 5 s, Ctrl+Alt+F${XDG_VTNR:-3} back; at green, Ctrl+C. It puts DP-2 back as it found it and ends; its summary's last line is its pass line"
      args=(--out "$dir/k0") ;;
    s9-*)
      spec_s9 "$run" "$dir" ;;
    s10-*)
      spec_s10 "$run" "$dir" ;;
    s11-*)
      spec_s11 "$run" "$dir" ;;
    accept-*)
      spec_accept "$run" "$dir" ;;
    hdr-probe)
      kind=probe limit=$PROBE_LIMIT
      what='the HDR probe, TEST_ONLY commits: a test image on DP-2, then the console and a table'
      args=(--connector "$CONNECTOR" --out "$dir/hdr-probe.log") ;;
    hdr-probe-commit)
      kind=probe limit=$PROBE_LIMIT
      what='the HDR probe switching DP-2 to HDR and back: image 1 SDR, 2 HDR (8 s), 3 SDR (3 s). After image 3, DP-2 goes dark once more when the probe removes its images, then the console returns: judge only the 1 to 2 and 2 to 3 changes'
      args=(--connector "$CONNECTOR" --out "$dir/hdr-probe.log" --commit) ;;
    hdr-restore)
      kind=probe limit=$PROBE_LIMIT
      what='puts Colorspace and the HDR metadata of DP-2 back to their defaults'
      args=(--connector "$CONNECTOR" --out "$dir/hdr-probe.log" --restore-sdr) ;;
    *) die "no run $run" ;;
  esac
}

# spec's S8 runs (m4-plan 7.1, 7.2): run $1 in directory $2, with spec's windows (typing,
# ssd, csd, translucent, notes, pattern, subsurface) in its scope. Every S8-1 run but the
# check ends by the exit binding, with the run's kokectl and the notes window; S8-2's runs
# take the user's own apps.
spec_s8() {
  local run=$1 dir=$2
  s8=1 session=s8-1 outputs=144hz run_config=true ends=binding
  files=(bin/kokectl:kokectl_wrapper notes.sh:notes_script)
  programs=(foot gtk4-demo)
  case $run in
    s8-check)
      ends=exit limit=30
      files=(bin/kokectl:kokectl_wrapper)
      programs=(foot)
      args=(--exit-after 30s --run 'sleep 5 && kokectl effects status && kokectl version')
      what="kokeWM starts for 30 s on the three monitors (DP-2 at 144 Hz and scale 1.5) with the session's fresh state directory, and its client asks kokectl effects status: every heavy effect untried, the trial markers on. Only watch; it ends by itself" ;;
    s8-anim)
      limit=900 reference=true
      files+=(apps.sh:apps_script mako.conf:mako_config)
      programs+=(mpv mako notify-send)
      args=(--run "$typing" --run "$notes" --run "$(command_line mako --config "$dir/mako.conf")"
        --run "$(command_line mpv --no-config --loop-file=inf --title=wayfire-reference "$(wf_reference_file)")")
      what="the windows' animations against your recording of Wayfire, which mpv plays (move it to HDMI-A-2). In foot type: sh apps.sh — foot (kokeWM's title bar), gtk4-demo and mpv's test pattern open (zoom, 400 ms); close each with Mod+Q (zap, 250 ms); open them again and minimize each with its title bar's minimize button (squeezimize, 500 ms), and bring them back with Alt+Tab; type: notify-send S8 overlay — a notification fades in and out on the overlay layer. Repeat on DP-2 and on the 60 Hz monitors until you can judge each beside the recording: same, small difference, fix, or stop the switch. Note what you see in the notes window; end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-wobbly)
      limit=600
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$ssd")
      what="wobbly: drag the foot windows by their title bars (or Mod+drag) within DP-2, from DP-2 to DP-4 and from DP-4 to HDMI-A-2, let go, and shake them fast; each should come to rest within 3 s of letting go. When one rests, type in foot: kokectl debug frames. Note what you see; end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-decor)
      limit=900
      programs+=(mpv)
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$csd" --run "$translucent"
        --run "$subsurface" --run 'GTK_A11Y=none gtk4-demo')
      what="decorations: a foot with kokeWM's title bar (rounded corners, 3 px border, translucent bar, active and inactive colors, shadow, buttons), one with its own, a translucent one (the windows below show through), mpv with a subsurface (dmabuf-wayland) and gtk4-demo (open its menus: popups do not animate). Open, close (Mod+Q) and minimize (the title bar's button) each, and move the focus between them; the subsurface must not slip during the animations. Start more with sh in foot if you closed them. Note what you see; end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-groups)
      limit=900
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$ssd" --run 'GTK_A11Y=none gtk4-demo')
      what="groups: Ctrl+Super+arrows go round the 4x3 groups of the output under the pointer (a slide with a gap of 20; it stops at the edges), Ctrl+Shift+Super+arrows take the focused window along; Super+E opens expo (the groups side by side, dimmed to 0.7, the hidden groups' windows small in them): choose with 1-9, the arrows and Return, or a click; Escape leaves. DP-2 and DP-4 have groups of their own; the keys of expo must not reach the windows. Note what you see; end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-snap-grid)
      limit=900
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$translucent" --run 'GTK_A11Y=none gtk4-demo')
      what="snapping and the grid: drag windows (Mod+drag, or by the title bar) to the top, left and right edges and the four corners of each monitor, the inner edges between monitors too: the preview shows where it snaps (half, quarter, maximized); Super+Up, Down, Left, Right and Super with the keypad's digits cross-fade the window into its slot (the translucent foot too: nothing of the old one stays at the end), Super+Down or keypad 0 gives it back its place. Note what you see; end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-alpha)
      limit=600
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$ssd" --run 'GTK_A11Y=none gtk4-demo')
      what="alpha and the fast switcher: Alt+Super and the wheel over a window make it more or less transparent (down to 0.1; back at 1.0 it is as before); Alt+Escape (and Alt+Shift+Escape) steps through the windows while Alt is held, the others dimmed to 0.7. When a window is opaque again, type in foot: kokectl debug frames. Note what you see; end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-edges)
      limit=1200 slow=true
      files+=(edges.sh:edges_script)
      programs+=(swaylock)
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$ssd" --run 'GTK_A11Y=none gtk4-demo')
      what="the effects' edges; this run closes windows in ${SLOW_CLOSE_MS} ms and switches groups in ${SLOW_SWITCH_MS} ms, so that you can act during them. In foot: (1) type sh edges.sh lock, and open expo (Super+E) before it locks; unlock; (2) sh edges.sh lock again, and close a window (Mod+Q) at 1; unlock; (3) drag a window and, still dragging, Ctrl+Alt+F${desktop_vt:-4} to the desktop and Ctrl+Alt+F${XDG_VTNR:-3} back; (4) sh edges.sh dpms, and switch the group (Ctrl+Super+arrow) at now: every monitor goes off for 5 s; (5) close a window on DP-4 (Mod+Q) and pull DP-4's cable during its close, wait 10 s, plug it back (skip it if the cable cannot be reached: say so in the notes); then type sh edges.sh census. Nothing may crash, the lock shows only the lock, no old pixels of a closed window stay. End with Mod+Shift+E pressed twice within 2 s" ;;
    s8-policy)
      limit=1200
      log_filter=$LOG_FILTER,kokewm_core::app::policy=debug
      files+=(reload.sh:reload_script giveup.sh:giveup_script)
      programs+=(pgrep)
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$ssd" --run 'GTK_A11Y=none gtk4-demo')
      what="the policy while it works: use the groups (Ctrl+Super+arrows, take a window along) and snap windows; meanwhile type in foot: (1) sh reload.sh — the policy's source is saved again and the host loads it (a few seconds); (2) kokectl policy restart; (3) sh giveup.sh — the host is killed five times as it comes back, and kokeWM gives it up: only its built-in bindings work then (Alt+Tab, Mod+Q); (4) kokectl policy restart — it comes back. Animations running meanwhile must not stop, no window hidden in a group may be lost, the bindings work. Note what you see; end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-tier2)
      limit=900
      programs+=(mpv)
      args=(--run "$typing" --run "$notes" --run "$ssd" --run "$ssd" --run 'GTK_A11Y=none gtk4-demo' --run "$pattern")
      what="the effects of tier 2: the cube (Alt+Ctrl and the left button, drag; the wheel moves it back), the switcher (Alt+Tab, Alt+Shift+Tab, while Alt is held), and wrot (Ctrl+Super and the right button turn a window; Ctrl+Super+R resets only the focused window). Judge each, and note whether you need it to switch. End with Mod+Shift+E pressed twice within 2 s" ;;
    s8-load)
      limit=600 load_ab=true
      files+=(load.sh:load_script)
      programs+=(mpv grim)
      args=(--run "$typing" --run "$pattern" --run "$ssd" --run "$ssd")
      what="the 3-output load: make mpv fullscreen on DP-2 (Mod+drag it there, Alt+Mod+F), put a foot on DP-4 and one on HDMI-A-2. In the first foot type: sh load.sh — for $LOAD_SECS s grim captures DP-2 every $CAPTURE_EVERY s while you shake the foot on DP-4 (wobbly) and open and close expo (Super+E, Escape) with the pointer on HDMI-A-2, in turns. When it says done, end with Mod+Shift+E pressed twice within 2 s" ;;
    s8-lost)
      limit=900 slow=true inject=true
      files+=(inject.sh:inject_script)
      args=(--debug-allow-gpu-lost
        --run "$(command_line foot --config=/dev/null --title losses tail -n +1 -F "$dir/lost.log")"
        --run "$typing" --run "$ssd" --run "$ssd" --run 'GTK_A11Y=none gtk4-demo')
      what="GPU device losses in the middle of the effects; this run closes windows in ${SLOW_CLOSE_MS} ms. Mod+Shift+L injects a loss at once (kokectl debug gpu-lost), and in foot sh inject.sh 5 one in 5 s; one at a time (the losses window says each step). Inject one (1) with expo open: type sh inject.sh 5, then Super+E; (2) just after you closed a window (Mod+Q, then Mod+Shift+L); (3) during a grid's cross-fade (Super+Left, then at once Mod+Shift+L); (4) while you drag and shake a window (Mod+Shift+L with the other hand). After each, every monitor should come back within about a second, the closing window and the cross-fade jump to their ends. End with Mod+Shift+E pressed twice within 2 s" ;;
    s8-real)
      s8=2 real=true session=s8-2 outputs='' run_config=false limit=10800 load_ab=true
      files=(bin/kokectl:kokectl_wrapper)
      programs=(systemctl)
      args=()
      what="your own session on kokeWM, for about two hours: Wayfire is logged out, kokeWM runs on your login's session bus with a copy of your ~/.config/kokewm and the staged policy host (tier 2). Use your apps as every day (browser, vesktop, editor, terminals), type Japanese with fcitx5, share the screen once with OBS through the portal (xdp-gnome). Note what differs from Wayfire as you go. End with Mod+Shift+E pressed twice within 2 s" ;;
    s8-restart)
      s8=2 real=true session=s8-2 outputs='' run_config=false limit=1800
      files=(bin/kokectl:kokectl_wrapper)
      programs=(systemctl)
      args=()
      what="kokeWM started again on the same session: the portals start again with it; share the screen with OBS once more: the restore token must go through without a dialog. End with Mod+Shift+E pressed twice within 2 s" ;;
    *) die "no run $run" ;;
  esac
}

# spec's S9 runs (m5a-plan 7.2–7.5; m5a-s9 2) of run $1 in directory $2, with spec's windows
# (typing, notes, ssd, translucent) in its scope: the session s9 on the staged tree, DP-2 at
# 144 Hz; each run but the check and the hygiene run ends by the exit binding, with the run's
# kokectl, the notes window and the helper s9.sh (s9_helper), whose marks a window shows.
spec_s9() {
  local run=$1 dir=$2
  s9=true session=s9 outputs=144hz run_config=true ends=binding
  files=(bin/kokectl:kokectl_wrapper notes.sh:notes_script s9.sh:s9_helper)
  programs=(foot)
  local marks helper
  marks=$(command_line foot --config=/dev/null --title marks tail -n +1 -F "$dir/marks.log")
  helper=$(command_line sh "$dir/s9.sh")
  args=(--run "$typing" --run "$notes")
  case $run in
    s9-check)
      ends=exit limit=30
      files=(bin/kokectl:kokectl_wrapper)
      args=(--exit-after 30s
        --run 'sleep 5 && kokectl output status && kokectl debug frames && kokectl debug census')
      what="kokeWM starts for 30 s on the three monitors (DP-2 at 144 Hz and scale 1.5) and its client asks kokectl output status (DP-2's VRR on demand with its range, none on DP-4 and HDMI-A-2; the cursor on its plane on each), the frame times with the taken planes, and the census. Meanwhile move the pointer over each of the three monitors in turn (HDMI-A-2, DP-2, DP-4: the cursor must be taken on its plane on each), nothing else; it ends by itself" ;;
    s9-cursor | s9-cursor-48)
      limit=900
      [[ $run != s9-cursor-48 ]] || cursor_size=48
      files+=(ff/user.js:firefox_prefs page.html:test_page)
      programs+=(firefox)
      args+=(--run "$(command_line firefox --no-remote --profile "$dir/ff" "$dir/page.html")")
      what="the cursor on its plane (size $cursor_size): move the pointer over the three monitors and across their borders, over foot's text (its text cursor) and over firefox's link (the hand). It must look as the composited cursor did (same, or a small difference), never cut or doubled at a border; note whether it lags less. Then in foot type: sh s9.sh frames. Note what you see; end with Mod+Shift+E pressed twice within 2 s" ;;
    s9-scanout)
      limit=1200
      programs+=(mpv vkcube weston-simple-dmabuf-egl)
      args+=(--run "$S9_VIDEO" --run "$VKCUBE" --run weston-simple-dmabuf-egl)
      what="direct scanout: move mpv's test pattern to DP-4 (Mod+drag) and make it fullscreen (Alt+Mod+F), 20 s; then vkcube and weston-simple-dmabuf-egl on DP-2, each fullscreen for 20 s; then mpv back to a window on DP-2 for 30 s (an overlay plane). Look for tearing, flicker, corruption and old pixels after each fullscreen ends. A video file of your own may be played from foot with mpv. Then type: sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-holds)
      limit=900
      programs+=(mpv)
      args+=(--run "$S9_VIDEO" --run 'sleep 5 && kokectl debug census >/dev/null')
      what="the scanout's holds: make mpv's test pattern fullscreen and leave it (Alt+Mod+F) fifty times, then in foot type: sh s9.sh census, then sh s9.sh frames. Nothing may be corrupted; end with Mod+Shift+E pressed twice within 2 s" ;;
    s9-feedback)
      limit=600
      programs+=(weston-simple-dmabuf-feedback)
      args+=(--run "$(command_line sh -c 'exec weston-simple-dmabuf-feedback >"$0" 2>&1' "$dir/feedback.log")")
      what="dmabuf feedback: move weston-simple-dmabuf-feedback to DP-2, make it fullscreen (Alt+Mod+F) for 10 s, back to a window; the same on DP-4 (its output goes to feedback.log). Then type: sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-capture)
      limit=900
      programs+=(grim vkcube)
      args+=(--run "$marks" --run "$VKCUBE")
      what="captures stop the scanout: make vkcube fullscreen on DP-2 (Mod+drag, Alt+Mod+F), then in foot type: sh s9.sh capture — grim captures DP-2 once a second for $CAPTURE_SECS s, the cursor left out — and then sh s9.sh capture cursor — with the cursor in the captures (move the pointer on DP-2 meanwhile). After each, the picture must be as before; the marks window shows each step. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-effects)
      limit=900
      programs+=(vkcube gtk4-demo)
      args=(--debug-invert "$S9_INVERT_RECT" "${args[@]}" --run "$ssd" --run "$translucent"
        --run "$VKCUBE" --run 'GTK_A11Y=none gtk4-demo')
      what="the effects stop the scanout and give it back: make vkcube fullscreen on DP-2 (Alt+Mod+F); then grab it with wobbly (Mod+drag, shake, let go), make it translucent (Alt+Super and the wheel, down to 0.9, then back), open and close expo (Super+E, Escape), open a popup of gtk4-demo over it; then move vkcube to HDMI-A-2, whose left half is inverted (the frame-buffer effect), and back. Keep still 5 s after each; no old pixels may stay. Then in foot type: sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-hygiene)
      ends=exit limit=30 fingerprint=true
      files=(bin/kokectl:kokectl_wrapper)
      args=(--exit-after 30s --run 'sleep 5 && kokectl debug census')
      what="kokeWM starts for 30 s and takes its census; then the script compares your desktop's fingerprint with the session's start. Only watch; it ends by itself" ;;
    s9-vrr)
      limit=900
      programs+=(vrrtest mpv)
      args+=(--run "$marks" --run vrrtest)
      what="VRR: make vrrtest fullscreen on DP-2 (Alt+Mod+F) for 30 s and read the monitor's OSD rate (it follows vrrtest's); leave fullscreen and watch 2 s. Then in foot type: sh s9.sh video — mpv plays a 60 fps test pattern fullscreen for 60 s: it must not judder. A game of yours from foot is optional. Then sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-vrr-toggle)
      limit=900
      files+=(mako.conf:mako_config)
      programs+=(mpv swaylock notify-send mako)
      args+=(--run "$marks" --run "$(command_line mako --config "$dir/mako.conf")" --run "$S9_VIDEO")
      what="VRR on and off: make mpv's test pattern fullscreen on DP-2 and leave it (Alt+Mod+F) thirty times; in between, in foot type sh s9.sh lock once (swaylock in 5 s; unlock it) and sh s9.sh notify once. No black at any change. Then sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-vrr-cursor)
      limit=600
      programs+=(vrrtest)
      args+=(--run "$marks" --run vrrtest)
      what="the cursor under VRR: make vrrtest fullscreen on DP-2 and pause it (its picture still), then in foot type: sh s9.sh still — start moving the pointer over DP-2 when it says and keep it moving without a pause (circles) until it says stop; it may move at the monitor's lowest rate but never freeze. Note whether the OSD's rate jumps. Then sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-sched)
      # A client drawing on each head all along: each setting needs SCHED_MIN_FLIPS flips on
      # each head, or the row fails (J-1800): vkcube for DP-2, a video for each 60 Hz head.
      limit=1500
      files+=(ff/user.js:firefox_prefs page.html:test_page)
      programs+=(firefox mpv vkcube)
      args+=(--run "$marks" --run "$(command_line firefox --no-remote --profile "$dir/ff" "$dir/page.html")"
        --run "$S9_VIDEO" --run "$S9_VIDEO" --run "$VKCUBE" --run "$helper sched")
      what="the scheduler's A/B, about $(((SCHED_WARMUP + 8 * SCHED_SECTION) / 60)) minutes: kokeWM's prediction goes on and off by itself every $SCHED_SECTION s after $SCHED_WARMUP s (the marks window shows each). Within the first $SCHED_WARMUP s put a moving window on each monitor and leave it there to the end: vkcube on DP-2, one test pattern on DP-4, the other on HDMI-A-2 (Mod+drag; windows, not fullscreen): each monitor needs $SCHED_MIN_FLIPS flips in each setting. Meanwhile work as usual in foot and firefox, but make nothing fullscreen. When the marks window says sched end, end with Mod+Shift+E pressed twice within 2 s" ;;
    s9-hdr)
      hdr=true outputs=60hz limit=900
      programs+=(vkcube)
      args+=(--run "$marks" --run "$VKCUBE")
      what="HDR, DP-2 at 60 Hz: make vkcube fullscreen on DP-2; in foot type: sh s9.sh hdr — DP-2 goes dark for about 3 s and shows HDR — watch vkcube 20 s, then sh s9.sh still and keep the pointer moving on DP-2 from when it says until it says stop; then sh s9.sh sdr, and watch 20 s more. No old pixels at either change; the cursor's white as the picture's. Then sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s (kokeWM puts SDR back as it exits)" ;;
    s9-edges)
      limit=1200
      programs+=(vrrtest swaylock)
      args+=(--run "$marks" --run vrrtest)
      what="the edges with VRR, the scanout and the cursor's plane on: make vrrtest fullscreen on DP-2, then in foot type sh s9.sh census; then sh s9.sh lock (unlock it); Ctrl+Alt+F${desktop_vt:-4} to the desktop and Ctrl+Alt+F${XDG_VTNR:-3} back; sh s9.sh dpms; then sh s9.sh unplug (pull DP-4's cable, 5 s, plug it back, Enter) or, if the cable cannot be reached, sh s9.sh output-off. Make vrrtest fullscreen again for 10 s, then sh s9.sh census and sh s9.sh frames. Nothing may crash; no old pixels. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-config)
      limit=600
      args+=(--run "$marks")
      what="the configuration's TEST: in foot type sh s9.sh config — kokectl output test tries the configuration as it is, and the screen may go dark once when one is applied; it must come back as it was. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-lost)
      limit=900
      programs+=(vrrtest)
      args=(--debug-allow-gpu-lost "${args[@]}" --run "$marks" --run vrrtest)
      what="three GPU device losses, each injected by sh s9.sh lost in foot, one at a time: (1) with vrrtest fullscreen on DP-2 (VRR on, scanned out); (2) while you move only the pointer over a still screen (type it, then move the pointer); (3) sh s9.sh lost dpms — DP-4 off during the loss. After each every monitor should come back within about a second. Then sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    s9-use)
      limit=7800
      what="two hours of your usual use (about; in one or two runs): start your apps from foot (browser, terminals, video, fullscreen in and out). Note what you see in the notes window; at the end in foot type sh s9.sh census and sh s9.sh frames. End with Mod+Shift+E pressed twice within 2 s" ;;
    *) die "no run $run" ;;
  esac
}

# spec's S10 runs (m5b-plan 7.1–7.3; m5b-s10 2) of run $1 in directory $2, with spec's windows
# (typing, notes) in its scope: the session s10 on the staged tree, DP-2 in HDR at 60 Hz and
# scale 1.5; each run but the check and the hygiene run ends by the exit binding, with the
# run's kokectl, the notes window and the helper s10.sh (s10_helper), whose marks a window
# shows and which plays the test patterns (m5b-s10 3) with its own log for each.
spec_s10() {
  local run=$1 dir=$2
  s10=true session=s10 outputs=60hz-hdr hdr=true run_config=true ends=binding
  files=(bin/kokectl:kokectl_wrapper notes.sh:notes_script s10.sh:s10_helper)
  programs=(foot mpv grim)
  local marks helper white
  marks=$(command_line foot --config=/dev/null --title marks tail -n +1 -F "$dir/marks.log")
  helper=$(command_line sh "$dir/s10.sh")
  white=$(command_line foot --config=/dev/null -o colors-dark.background=ffffff -o colors-dark.foreground=000000 sh -c 'echo white foot; exec sleep 36000')
  args=(--run "$typing" --run "$notes" --run "$marks")
  local fin='Then in foot type: sh s10.sh frames. End with Mod+Shift+E pressed twice within 2 s (kokeWM puts SDR back as it exits)'
  case $run in
    s10-check)
      ends=exit limit=30
      files=(bin/kokectl:kokectl_wrapper)
      args=(--exit-after 30s
        --run 'sleep 5 && kokectl output DP-2 color && kokectl output status && kokectl debug frames && kokectl debug census')
      what="kokeWM starts for 30 s on the three monitors, DP-2 in HDR at 60 Hz and scale 1.5 (DP-4 and HDMI-A-2 in SDR), and its client asks kokectl output DP-2 color (the description DP-2 is told by: PQ, BT.2020, reference white 203 cd/m2, the EDID's primaries as its target), output status, the frame times and the census. Meanwhile move the pointer over each of the three monitors in turn (HDMI-A-2, DP-2, DP-4), nothing else; it ends by itself" ;;
    s10-sdr)
      limit=900
      args+=(--run "$white" --run "$white" --run "$helper play white-ref pause")
      what="SDR on HDR and ADR-009's question (v) (s10-1a.md): put one white foot on DP-2 and one on DP-4 (Mod+drag), mpv's white-ref (paused) on DP-2 beside the white foot. On DP-2 put the theme's arrow (a) on the white foot, (b) on mpv's dark background, (c) across the foot's edge, then (d) on DP-4's white foot; at each type in foot: sh s10.sh mark v-a, v-b, v-c, v-d. Answer (v-a) the arrow's edge and (v-b) its white beside the foot and the 203 cd/m2 square in the form. $fin" ;;
    s10-mpv)
      limit=1200
      what="HDR10 in mpv (gpu-next, the colorspace hint): in foot type sh s10.sh play pq-steps, then the same with bt2020-primaries, gray-ramps, hdr10-motion and hdr10-over-metadata, one at a time (q ends each); look at each windowed and fullscreen (Alt+Mod+F) on DP-2, then move it to DP-4 (Mod+drag): the 203 cd/m2 white as the windows' white, highlights rolled off, not clipped; on DP-4 tone mapped. $fin" ;;
    s10-path)
      limit=900
      args+=(--run "$helper play pq-steps pause")
      what="the paths on a still HDR picture: make mpv's pq-steps (paused) fullscreen on DP-2; in foot type sh s10.sh mark cursor, then move the pointer onto DP-2 and off it three times; sh s10.sh capture (grim captures DP-2 ten times); sh s10.sh mark drag, then leave fullscreen and drag mpv's window over DP-2 (Mod+drag). Nothing may jump in brightness or color at any change. $fin" ;;
    s10-wsi)
      limit=600 wsi=true
      programs+=(vulkaninfo)
      what="the WSI test client (E1): in foot type sh s10.sh wsi hdr10 (RGB10 and PQ), look at its pattern (black, the reference white, the peak, saturated colors against the reference picture in s10-1a.md) until it ends, then sh s10.sh wsi scrgb (FP16 and scRGB) and look at it the same way until it ends; the report needs both. $fin" ;;
    s10-hygiene)
      ends=exit limit=30 fingerprint=true outputs=144hz hdr=false
      files=(bin/kokectl:kokectl_wrapper)
      args=(--exit-after 30s --run 'sleep 5 && kokectl debug census')
      what="kokeWM starts for 30 s in SDR (DP-2 at 144 Hz) and takes its census; then the script compares your desktop's fingerprint with the session's start. Only watch; it ends by itself" ;;
    s10-yuv)
      limit=1200
      what="YUV through VA-API (mpv's dmabuf-wayland): in foot type sh s10.sh yuv sdr-nv12-motion (NV12, BT.709 limited), then sh s10.sh yuv hdr10-motion (P010, HDR10), each windowed and fullscreen on DP-2 (q ends each); compare their colors and range with s10-mpv's gpu-next picture: no raised black. $fin" ;;
    s10-capture)
      limit=900
      what="the capture of DP-2 in HDR (grim, no portal): with no HDR window on DP-2, type in foot sh s10.sh shot plain; then sh s10.sh play hdr10-motion & and, with its window on DP-2, sh s10.sh shot hdr; q ends mpv. Look at the two shots later (shot-plain.png, shot-hdr.png): the highlights compressed, not blown out. $fin" ;;
    s10-switch)
      limit=900 outputs=144hz
      args+=(--run "$helper play hdr10-motion")
      what="the switch, DP-2 at 144 Hz in SDR with mpv's hdr10-motion: in foot type sh s10.sh hdr on (DP-2 goes dark about 3 s and shows HDR at 60 Hz), watch 20 s, sh s10.sh hdr off (back to SDR at 144 Hz), watch 20 s, then sh s10.sh hdr toggle. mpv must redraw after each, nothing old may stay. $fin" ;;
    s10-lost)
      limit=1200
      args=(--debug-allow-gpu-lost "${args[@]}" --run "$helper play hdr10-motion" --run "$helper yuv hdr10-motion")
      what="five GPU device losses with mpv (gpu-next, PQ), mpv (dmabuf-wayland, P010) and foot open, each by sh s10.sh lost in foot, one at a time and $S10_LOSS_SPACING s apart at least (the helper waits): (1) as it is; (2) after a VT round trip (Ctrl+Alt+F${desktop_vt:-4}, then Ctrl+Alt+F${XDG_VTNR:-3}); (3) sh s10.sh lost dpms (every monitor off during it); (4) after sh s10.sh unplug (DP-4's cable, 5 s); (5) sh s10.sh lost switch (the helper turns DP-2 to SDR and injects the loss once kokeWM logs the switch's start; DP-2 stays in SDR to the end; if it says the switch did not start, type it again). After each every client must still be there and the picture back. $fin" ;;
    s10-144)
      limit=900 outputs=144hz-hdr hdr_refresh=160 drm_debug=0x4
      args+=(--run "$helper play gray-ramps fs")
      what="DP-2 in HDR at 144 Hz (a copy of the configuration with hdr_max_refresh_hz = 160) with drm.debug held at 0x4 by its guard: look at gray-ramps fullscreen on DP-2 for 2 minutes and note the banding of each strip; s10-144-60 shows the same at 60 Hz next. $fin" ;;
    s10-144-60)
      limit=600
      args+=(--run "$helper play gray-ramps fs")
      what="the same gray-ramps fullscreen on DP-2 in HDR at 60 Hz: compare its banding with s10-144's and judge it in the form (12 の 6). $fin" ;;
    s10-game | s10-portal | s10-chromium | s10-daily)
      spec_s10_real "$run" "$dir" ;;
    *) die "no run $run" ;;
  esac
}

# spec's S10-2 runs (m5b-plan 7.4; m5b-s10 1.1; J-3190) of run $1 in directory $2: the real
# session as S8-2's (Wayfire logged out; the login's runtime directory and session bus; a copy
# of the user's ~/.config/kokewm with the staged policy host; the portals stopped before and
# after), DP-2 in HDR at 60 Hz (the session's outputs.toml over the copy's), each ended by the
# exit binding, with a foot in the run's directory for the helper s10.sh and the run's kokectl.
# Steam and the game are the user's to start (7.0).
spec_s10_real() {
  local run=$1 dir=$2
  s10=true real=true session=s10-2 outputs=60hz-hdr hdr=true run_config=false ends=binding
  files=(bin/kokectl:kokectl_wrapper s10.sh:s10_helper)
  programs=(systemctl foot)
  args=(--run "$(command_line foot --config=/dev/null --working-directory "$dir" sh)")
  local fin='End with Mod+Shift+E pressed twice within 2 s (kokeWM puts SDR back as it exits)'
  local profile
  profile=$(command_line "$dir/chromium-profile")
  case $run in
    s10-game)
      limit=1800
      what="your game in HDR on kokeWM, Wayfire logged out: start Steam yourself and the game chosen for S10 (m5b-plan 12 の 10) with GE-Proton11-6 and PROTON_ENABLE_WAYLAND=1 in its launch options; turn HDR on in the game. On its HDR calibration screen and again in a scene, type in foot: sh s10.sh surfaces (kokeWM tells the game's surface: winewayland's, PQ or scRGB). Play a few minutes; note the Proton version and what you saw in the form. $fin" ;;
    s10-portal)
      limit=900
      programs+=(obs mpv)
      what="the portal's screen capture of DP-2 in HDR: start OBS with a throwaway profile and scene collection (as M3's s7-obs), add a screen capture (PipeWire) source of DP-2 through the portal's dialog and record 2 minutes: the first with no HDR window on DP-2, then type in foot sh s10.sh play hdr10-motion & and keep its window on DP-2. Stop the recording, then the capture (OBS: remove the source); q ends mpv. Look at the recording later: the highlights compressed, the UI with no HDR window as in M3. $fin" ;;
    s10-chromium)
      limit=900
      programs+=(chromium)
      what="Chromium with color management, best effort: in foot type chromium --enable-features=WaylandWpColorManagerV1 --user-data-dir=$profile file://$(s10_media)/hdr10-motion-$S10_SIZE.mkv (a throwaway profile in the run's directory; if it cannot play the file, an HDR page of your choice). While it plays, type sh s10.sh surfaces. Note what it showed: its result is recorded, not judged. $fin" ;;
    s10-daily)
      limit=2400
      what="your usual apps for 30 minutes with DP-2 in HDR (browser, editor, terminals, vesktop): the SDR pictures and the cursor must look as they did in S9; note any difference. $fin" ;;
    *) die "no run $run" ;;
  esac
}

# spec's S11 runs (m6-plan 7.1; m6-s11 1.1, 2) of run $1 in directory $2: S10's form (the staged
# tree, the session's configuration, a foot to type in, the notes window, the helper s11.sh with
# marks.log), each with the test client's watches recording from kokeWM's start (sh s11.sh
# watch); DP-2 at 144 Hz in SDR and scale 1.5, but s11-outputs', s11-glass' and s11-cursor's in
# HDR at 60 Hz (their rows ask DP-2 in HDR). The test windows' titles start with S11_TITLE.
spec_s11() {
  local run=$1 dir=$2
  s11=true session=s11 outputs=144hz run_config=true ends=binding
  # The shell protocols' binds at DEBUG (a taskbar bound: s11-ime's fcitx5 among them).
  log_filter=$LOG_FILTER,kokewm_core::app::shell=debug
  files=(bin/kokectl:kokectl_wrapper notes.sh:notes_script s11.sh:s11_helper)
  programs=(foot jq)
  local helper marks
  helper=$(command_line sh "$dir/s11.sh")
  marks=$(command_line foot --config=/dev/null --title marks tail -n +1 -F "$dir/marks.log")
  args=(--run "$helper watch" --run "$typing" --run "$notes" --run "$marks")
  local fin='End with Mod+Shift+E pressed twice within 2 s'
  case $run in
    s11-check)
      ends=exit limit=30
      args=(--exit-after 30s --run "$helper watch" --run "$(s11_window 0)"
        --run 'sleep 5 && kokectl version && kokectl debug ui && kokectl output status && kokectl debug census')
      what="kokeWM starts for 30 s on the three monitors (DP-2 at 144 Hz and scale 1.5), the test client's watches record, a test window opens, and its client asks kokectl version, debug ui (the decorations' text form), output status and the census. Meanwhile move the pointer over each of the three monitors in turn, nothing else; it ends by itself" ;;
    s11-hygiene)
      ends=exit limit=30 fingerprint=true
      files=(bin/kokectl:kokectl_wrapper s11.sh:s11_helper)
      args=(--exit-after 30s --run "$helper watch" --run 'sleep 5 && kokectl debug census')
      what="kokeWM starts for 30 s and takes its census; then the script compares your desktop's fingerprint with the session's start. Only watch; it ends by itself" ;;
    s11-taskbar)
      limit=1200
      programs+=(waybar mpv)
      args+=(--run "$helper waybar" --run "$(s11_window 1 'タスクバーの題が十七字で切れるかを見る試験の窓')" --run "$(s11_window 2)"
        --run "mpv --no-config --loop-file=inf --title=$S11_TITLE-3 'av://lavfi:testsrc2=size=1280x720:rate=60'")
      what="the taskbar (s11-1a.md): waybar's wlr/taskbar on each monitor. Drag a test window from DP-2 to DP-4 (Mod+drag), slowly across the edge; left-click its button (the focused window minimizes into it, a minimized one comes back, another comes to the front); maximize one (Mod+Up) and make one fullscreen (Alt+Mod+F) and back; minimize one and bring it back from the bar; switch the group (Ctrl+Super+Right), then press a window of the other group in the bar (the group switches first); middle-click a button to close its window. Type sh s11.sh mark NAME at each step you want to find again. $fin" ;;
    s11-ime)
      limit=900 ime=true
      programs+=(wofi)
      args+=(--run "$(s11_window 1)" --run "$(s11_window 2)")
      what="the input method per app (s11-1a.md): fcitx5 on copies of your configuration (ShareInputState=No). Switch the focus among the two test foot windows and wofi (Mod+R), turning the Japanese input on in one and off in the other: each keeps its own state. $fin" ;;
    s11-launcher)
      limit=600
      programs+=(waybar wofi)
      args+=(--run "$helper waybar")
      what="the launcher, M2's regression (s11-1a.md): waybar's start button (custom/os_button) and Mod+R open wofi --show drun, Mod+Shift+Return wofi --show run; search in Japanese, start an app you choose and close it. $fin" ;;
    s11-workspaces)
      limit=1200
      programs+=(waybar swaylock)
      args+=(--run "$helper waybar" --run "$(s11_window 1)" --run "$(s11_window 2)")
      what="the workspaces (s11-1a.md): waybar's ext/workspaces on each monitor. Switch with Ctrl+Super+arrows, in expo (Super+E) and by the bar's buttons: the bar follows each monitor's group. Then in foot: sh s11.sh activate 2 — at once lock (Mod+Shift+Escape) and unlock after about $S11_UNLOCK_AFTER s (it commits after $S11_ACTIVATE_AFTER s); sh s11.sh bundle (DP-4 and DP-2 in one commit); sh s11.sh giveup, then click a group in the bar; kokectl policy restart, click again. $fin" ;;
    s11-outputs)
      limit=1500 outputs=60hz-hdr hdr=true
      programs+=(wdisplays wlr-randr kanshi)
      files+=(kanshi.conf:s11_kanshi_config)
      args+=(--run "$(s11_window 1)" --run wdisplays)
      what="the outputs' management (s11-1a.md), DP-2 in HDR at 60 Hz: in foot type sh s11.sh outputs before; keep wdisplays open and drag a monitor; wlr-randr (sh s11.sh randr: the list, --scale, --pos, --mode, --dryrun one at a time as it says); sh s11.sh refused (DP-2's fastest mode in HDR: refused, nothing changes); sh s11.sh kanshi (one profile); pull DP-4's cable and plug it back (sh s11.sh mark unplug first); sh s11.sh outputs after. The screen must not tear, wdisplays must follow. $fin" ;;
    s11-power)
      limit=900 dpms=$S11_DPMS_TIMEOUT
      programs+=(swayidle)
      args+=(--run "$(s11_window 1)")
      what="the outputs' power (s11-1a.md): in foot type sh s11.sh power off (DP-4 goes dark by the test client), press a key (DP-4 must stay dark), sh s11.sh power on; then sh s11.sh idle and leave the keyboard and mouse alone: after $S11_IDLE_AFTER s swayidle turns DP-4 off, after $S11_DPMS_TIMEOUT s kokeWM's own idle turns every monitor off; press a key: HDMI-A-2 and DP-2 come back at once, DP-4 when swayidle's resume asks it. $fin" ;;
    s11-events)
      limit=900
      what="the event subscription (s11-1a.md): in foot type sh s11.sh churn — a subscriber that does not read is started, $S11_CHURN_COUNT small windows are mapped and unmapped (a minute or two), then the subscriber reads; kokectl events keeps streaming all the while (events.jsonl). Only watch. $fin" ;;
    s11-panel)
      limit=600
      what="wf-panel, recorded only (12 の 22): in foot type sh s11.sh panel (wf-panel starts if it is installed, else the row is NOT_RUN); note what its window list shows and what is missing without wayfire-shell. $fin" ;;
    s11-decor)
      limit=1500
      args+=(--run "$(s11_window 1 '日本語の題')" --run "$(s11_window 2)")
      what="the decorations (s11-1b.md): the default tree on foot (DP-2 at 1.5, DP-4 at 1.0): hover and press the buttons, drag by the title, resize by the edges and corners, switch the focus, drag from DP-2 to DP-4; sh s11.sh still (5 s with hands off: the frames stop). Then sh s11.sh policy decoration (the sample tree by hot reload; its insets differ from the default's), sh s11.sh ui, sh s11.sh giveup (back to the default tree), kokectl policy restart. $fin" ;;
    s11-glass)
      limit=1800 outputs=60hz-hdr hdr=true
      args+=(--run "$(command_line foot --config=/dev/null -o csd.preferred=none -o colors-dark.alpha=0.6 --title "$S11_TITLE-1" sh "$dir/s11.sh" titled 1)"
        --run "$(s11_window 2)")
      what="the glass sample's glass (s11-1b.md), DP-2 in HDR: sh s11.sh policy glass (the sample by hot reload); a translucent and an opaque test window on DP-2 and DP-4: hover, press, focus, maximize (Mod+Up) and snap left and right, sh s11.sh title (the title changes), move over the buttons, throw a window by its title bar (wobbly), minimize it (squeezimize); sh s11.sh still; sh s11.sh effects; sh s11.sh hang (the host stops for 5 s); sh s11.sh giveup. The next run (s11-policy) starts kokeWM again on the copy this run left. $fin" ;;
    s11-policy)
      limit=1200 programs+=(waybar)
      args+=(--run "$helper waybar" --run "$(s11_window 1)" --run "$(s11_window 2)")
      what="the policy host's failures (s11-1b.md): first look at the decorations as kokeWM starts (the copy of s11-glass' stage before the host comes); then click the bar's buttons while sh s11.sh hang stops the host for 5 s (nothing may stop), sh s11.sh reload (hot reload), sh s11.sh giveup (the default tree), kokectl policy restart. $fin" ;;
    s11-edges)
      limit=1800 programs+=(waybar wdisplays swaylock)
      args=(--debug-allow-gpu-lost "${args[@]}" --run "$helper waybar" --run wdisplays --run "$(s11_window 1)" --run "$(s11_window 2)")
      what="the edges with every shell client bound (s11-1b.md): waybar, wdisplays, the watches and kokectl events stay: first sh s11.sh census (the census before the edges), then sh s11.sh lock (unlock it), a VT round trip (Ctrl+Alt+F${desktop_vt:-4}, then Ctrl+Alt+F${XDG_VTNR:-3}), sh s11.sh dpms, sh s11.sh unplug (DP-4's cable, with a test window on DP-4: it goes to another monitor while DP-4 is out), sh s11.sh lost three times ($S11_LOSS_SPACING s apart at least; the helper waits), then sh s11.sh census again. After each every client must still be there and the titles drawn again. $fin" ;;
    s11-cursor)
      limit=900 outputs=60hz-hdr hdr=true programs+=(grim)
      args+=(--run "$helper cursors" --run "$(s11_window 1)")
      what="the decoration cursor (s11-1b.md), DP-2 in HDR: sh s11.sh policy cursor (the sample: a replacing cross over foot, a decorating ring everywhere); move between DP-2 and DP-4, and over the foot window and off it a few times (the test client captures the cursor as metadata on both); sh s11.sh status (kokectl output status: the cursor's plane), sh s11.sh shot (grim captures DP-2), sh s11.sh reload (the images are not sent again). $fin" ;;
    s11-screenshot | s11-indicator | s11-daily)
      spec_s11_real "$run" "$dir" ;;
    *) die "no run $run" ;;
  esac
}

# A foot with kokeWM's decorations whose title is the test's mark with the number $1 (and the
# words $2), as one command line.
s11_window() {
  command_line foot --config=/dev/null -o csd.preferred=none --title "$S11_TITLE-$1${2:+ $2}" \
    sh -c "echo $S11_TITLE-$1; exec sleep 36000"
}

# spec's runs of the M6 acceptance (judgment-log 89, J-5120–J-5123) of run $1 in directory $2,
# with spec's windows in its scope: one session, accept, on the staged tree with S11's
# configuration (no input method, no X clients, no DPMS), DP-2 at 144 Hz in SDR and scale 1.5.
# accept-check is S11's s11-check and accept-sched S9's s9-sched as they are (their helpers,
# windows, limits and words: the report judges them as S11 and S9 do, the A/B deciding a default
# instead of the run). accept-overlay is the overlay count (m5a-plan 12 の 8): mpv's test pattern
# in a window, which the user puts on DP-2 during the helper's warm-up, then the counted section;
# it ends by the exit binding.
spec_accept() {
  local run=$1 dir=$2
  case $run in
    accept-check) spec_s11 s11-check "$dir" ;;
    accept-sched) spec_s9 s9-sched "$dir" ;;
    accept-overlay)
      run_config=true outputs=144hz ends=binding limit=$ACCEPT_OVERLAY_LIMIT
      files=(bin/kokectl:kokectl_wrapper accept.sh:accept_helper)
      programs=(foot mpv)
      local marks helper
      marks=$(command_line foot --config=/dev/null --title marks tail -n +1 -F "$dir/marks.log")
      helper=$(command_line sh "$dir/accept.sh")
      args=(--run "$marks" --run "$S9_VIDEO" --run "$helper overlay")
      what="the overlay count, about $(((OVERLAY_WARMUP + OVERLAY_SECS) / 60 + 1)) minutes: mpv's test pattern opens in a window. Within the first $OVERLAY_WARMUP s put it on DP-2 (Mod+drag) as a window, not fullscreen, with nothing over it, and leave it there; for the next $OVERLAY_SECS s the run counts the overlay planes its frames take (the marks window shows overlay start and overlay end). Meanwhile watch the pattern for tearing, flicker or corruption, and touch nothing. When the marks window says overlay end, end with Mod+Shift+E pressed twice within 2 s" ;;
    *) die "no run $run" ;;
  esac
  s9=false s11=false accept=true session=accept
}

# The helper of accept-overlay (scripts/tty-run.sh) for the run in directory $1: its steps, each
# kept with the time in marks.log.
accept_helper() {
  local dir
  dir=$(printf %q "$1")
  cat <<EOF
# The acceptance's helper (scripts/tty-run.sh): sh accept.sh STEP, each step kept with the time in marks.log.
#   overlay [WARMUP SECS]   (kokeWM starts it) the overlay count: a warm-up of $OVERLAY_WARMUP s to put mpv's
#                           window on DP-2, then $OVERLAY_SECS s counted, then kokeWM's frames
#   frames                  kokeWM's frame times, with the planes each frame took
dir=$dir
marks=\$dir/marks.log
mark() { echo "\$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ) \$*" >>"\$marks"; echo "\$*"; }
case \${1:-} in
  overlay)
    mark "overlay warm-up"
    sleep "\${2:-$OVERLAY_WARMUP}"
    mark "overlay start"
    sleep "\${3:-$OVERLAY_SECS}"
    mark "overlay end"
    kokectl debug frames >/dev/null
    echo "done: end with Mod+Shift+E pressed twice within 2 s" ;;
  frames) kokectl debug frames ;;
  *)
    sed -n '2,4p' "\$0"
    exit 2 ;;
esac
EOF
}

# spec's S11-2 runs (m6-plan 7.2; m6-s11 1.1) of run $1 in directory $2: the real session as
# S10-2's (Wayfire logged out; the login's runtime directory and session bus; a copy of the
# user's ~/.config/kokewm with the staged policy host; the portals stopped before and after),
# DP-2 at 144 Hz in SDR (the session's outputs.toml when the copy has none; s11-screenshot's
# helper turns DP-2's HDR on for one pick and off after it, unsaved, so that every run keeps the
# copy's outputs.toml), each ended by the exit binding, with a foot in the run's directory for
# the helper s11.sh and the run's kokectl, and waybar on the session's copy.
spec_s11_real() {
  local run=$1 dir=$2
  s11=true real=true session=s11-2 outputs='' run_config=false ends=binding
  files=(bin/kokectl:kokectl_wrapper s11.sh:s11_helper)
  programs=(systemctl foot waybar jq)
  args=(--run "$(command_line sh "$dir/s11.sh") watch"
    --run "$(command_line foot --config=/dev/null --working-directory "$dir" sh)"
    --run "$(command_line sh "$dir/s11.sh") waybar")
  local fin='End with Mod+Shift+E pressed twice within 2 s'
  case $run in
    s11-screenshot)
      limit=1500
      programs+=(grim)
      what="the interactive screenshots through the portal (s11-2.md): in foot type sh s11.sh portal shot area (pick an area across DP-2 and DP-4), sh s11.sh portal shot window (click a window), sh s11.sh portal shot screen (Enter), sh s11.sh portal pick pick (PickColor on DP-2 in SDR: foot's background, away from its text), sh s11.sh hdr on (DP-2 in HDR, not saved), sh s11.sh portal pick hdr (the same on DP-2 in HDR), sh s11.sh hdr off, sh s11.sh portal shot lock (lock with Mod+Shift+Escape during the pick), sh s11.sh portal shot cancel (Ctrl+C during the pick); and your apps' own screenshot feature. Each call and its answer are kept in portal-NAME.jsonl. $fin" ;;
    s11-indicator)
      limit=1500
      programs+=(obs ffmpeg grim)
      what="the capture indicator (s11-2.md): share a screen in OBS (xdg-desktop-portal-gnome, as M3) and record 1 minute into the run's directory (sh s11.sh obs-dir says where), then grim a monitor (sh s11.sh grim); the indicator shows at the top right of every monitor while it shares and goes when it stops. After it, sh s11.sh frames RECORDING counts the indicator's pixels in the recording (there must be none). $fin" ;;
    s11-daily)
      limit=3600
      what="your usual apps for 30–60 minutes with the taskbar and the workspaces in waybar, fcitx5 in Japanese; note what you notice in the notes window or the form. $fin" ;;
    *) die "no run $run" ;;
  esac
}

# The words $@ as one command line for sh -c (kokewm's --run).
command_line() {
  local line
  printf -v line '%q ' "$@"
  echo "${line% }"
}

# The directory of the session $1 (s5a, s5) of this invocation, whose config/, state/ and
# cache/ are kokewm's --config-dir, --state-dir and --cache-dir: at session_stamp, the
# invocation's start (YYYYmmdd-HHMMSS in a dry run).
session_dir() {
  echo "$PWD/$SESSIONS_DIR/${session_stamp:-YYYYmmdd-HHMMSS}-$1"
}

# The environment (for env) and the full command of the run set up by spec, in directory
# $1, into run_env and cmd. kokewm writes its pid to kokewm.pid, for the agent's way out. A
# run of M2's sessions drives every head as its session's configuration directory says; a run
# without a session drives DP-2 alone on the copy of the user's configuration in its
# directory (copy_config_for_run). An S6 run's clients (and an S8 run's) find its kokectl
# first in PATH. S8's runs read the staged tree; S8-2's and S10-2's run on the login's own
# runtime directory and session bus.
command_of() {
  local dir=$1
  run_env=(-u WAYLAND_DISPLAY -u DISPLAY -u WAYLAND_SOCKET RUST_BACKTRACE=1 NO_COLOR=1)
  if [[ $kind == kokewm ]]; then
    local rt=$dir/rt
    $real || run_env+=(XDG_RUNTIME_DIR="$rt" DBUS_SESSION_BUS_ADDRESS="unix:path=$rt/bus")
    run_env+=(VK_LOADER_LAYERS_DISABLE='~implicit~'
      VK_DRIVER_FILES="${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/intel_icd.json}" KOKEWM_LOG="$log_filter")
    ! $run_config && [[ -z $s8 ]] && ! $real || run_env+=(PATH="$dir/bin:$PATH")
    local stop=(--signal=TERM --kill-after="${KOKEWM_KILL_AFTER}s" "$((limit + KOKEWM_GRACE))s")
    case $ends in
      kill) stop=(--signal=KILL "${limit}s") ;;
      binding) stop=(--signal=TERM --kill-after="${KOKEWM_KILL_AFTER}s" "${limit}s") ;;
    esac
    local heads=(--connector "$CONNECTOR" --config-dir "$dir/config") home
    if [[ -n $session ]]; then
      home=$(session_dir "$session")
      heads=(--config-dir "$home/config" --state-dir "$home/state" --cache-dir "$home/cache")
    fi
    if [[ -n $s8 ]] || $s9 || $s10 || $s11 || $accept; then
      heads+=(--data-dir "$PWD/$STAGE_DATA" --lib-dir "$PWD/$STAGE_LIB")
    fi
    cmd=(env "${run_env[@]}"
      timeout --foreground "${stop[@]}"
      sh -c "$WRITE_PID_AND_EXEC" "$dir/kokewm.pid"
      "$SUBJECT" --backend tty "${heads[@]}" --census-check
      --stats "$dir/stats.log" "${args[@]}")
  else
    local program=$PROBE
    case $kind in
      info) program=drm_info ;;
      k0) program=$(k0_probe) ;;
    esac
    cmd=(env "${run_env[@]}"
      timeout --foreground --signal=TERM --kill-after="$(kill_after)s" "${limit}s"
      "$program" "${args[@]}")
  fi
}

# The seconds after its limit's TERM by which a run of a probe set up by spec is KILLed: the
# K0 probe's are its time to put DP-2 back.
kill_after() {
  if [[ $kind == k0 ]]; then
    echo "$K0_KILL_AFTER"
  else
    echo "$PROBE_KILL_AFTER"
  fi
}

# The K0 probe S9a runs (m5a-plan 7.1): the agent's build in the main checkout's target/.
k0_probe() {
  echo "$(main_target)/$K0_PROBE_DIR/kms-probe"
}

# The seconds after its start by which the run set up by spec has ended, whatever happens.
latest_end() {
  if [[ $ends == kill ]]; then
    echo "$limit"
  elif [[ $ends == binding ]]; then
    echo $((limit + KOKEWM_KILL_AFTER))
  elif [[ $kind == kokewm ]]; then
    echo $((limit + KOKEWM_GRACE + KOKEWM_KILL_AFTER))
  else
    echo $((limit + $(kill_after)))
  fi
}

# logind's live sessions, one per line: ID UID CLASS TYPE VT STATE (VT 0 without one). Live
# is online or active: logind still names the VT of a closing session, which a later login
# may hold (M2's pre-merge s6-vt-auto: the boot's Wayfire, closing on VT 2, where a text
# login was).
live_sessions() {
  local id uid key value class type vt state
  while read -r id uid _; do
    class='' type='' vt='' state=''
    while IFS='=' read -r key value; do
      case $key in
        Class) class=$value ;;
        Type) type=$value ;;
        VTNr) vt=$value ;;
        State) state=$value ;;
      esac
    done < <(loginctl show-session "$id" -p Class -p Type -p VTNr -p State 2>/dev/null)
    [[ $state == online || $state == active ]] || continue
    echo "$id $uid ${class:--} ${type:--} ${vt:-0} $state"
  done < <(loginctl list-sessions --no-legend 2>/dev/null)
}

# The VT of the user's Wayland session (the desktop): TTY_RUN_DESKTOP_VT if set (a VT
# number, or nothing is found), or else the VT of the user's one live Wayland session of
# class user (none when the user has two such sessions, even on one VT, or none).
find_desktop_vt() {
  if [[ -n ${TTY_RUN_DESKTOP_VT:-} ]]; then
    [[ $TTY_RUN_DESKTOP_VT =~ ^[1-9][0-9]*$ ]] || return 1
    echo "$TTY_RUN_DESKTOP_VT"
    return
  fi
  local me id uid class type vt found='' sessions=0
  me=$(id -u)
  while read -r id uid class type vt _; do
    [[ $uid == "$me" && $class == user && $type == wayland ]] || continue
    # Every live Wayland session of the user counts, one without a VT too: with two, which
    # one is the desktop is not known.
    sessions=$((sessions + 1))
    [[ $vt =~ ^[1-9][0-9]*$ ]] && found=$vt
  done < <(live_sessions)
  ((sessions == 1)) && [[ -n $found ]] || return 1
  echo "$found"
}

# The pre-check that VT $1, the desktop's, holds the user's one live Wayland session and no
# other live session (a second Wayland session of the user's among them): a switch to it
# must show the desktop, not a text login's console or another session's.
precheck_desktop_vt() {
  local vt=$1 me id uid class type on state yours=() elsewhere=() others=() joined what
  me=$(id -u)
  while read -r id uid class type on state; do
    if [[ $on != "$vt" ]]; then
      # The user's live Wayland sessions on other VTs or none: the desktop is not one.
      [[ $uid == "$me" && $class == user && $type == wayland ]] && elsewhere+=("$id")
      continue
    fi
    if [[ $uid == "$me" && $class == user && $type == wayland ]]; then
      yours+=("$id")
    else
      others+=("session $id (uid $uid, $type, $state)")
    fi
  done < <(live_sessions)
  what="yours: ${yours[*]:-none}"
  ((${#elsewhere[@]})) && what+="; your other Wayland sessions: ${elsewhere[*]}"
  if ((${#others[@]})); then
    printf -v joined '%s; ' "${others[@]}"
    what+="; also there: ${joined%; }"
  fi
  ((${#yours[@]} == 1 && ${#elsewhere[@]} == 0 && ${#others[@]} == 0))
  report $? "the desktop's VT $vt holds your live Wayland session and no other live session ($what)"
}

# s7-hang's pre-checks (m3-plan 7.2): Wayfire is logged out, so that the GPU's reset reaches
# no desktop of the user's: none of the user's Wayland sessions is live, and no Wayfire or OBS
# process of the user's runs (a closing session, or one started from a text login, leaves no
# live Wayland session).
precheck_logged_out() {
  local me id uid class type vt wayland=() programs=()
  me=$(id -u)
  while read -r id uid class type vt _; do
    [[ $uid == "$me" && $class == user && $type == wayland ]] && wayland+=("session $id")
  done < <(live_sessions)
  ((${#wayland[@]} == 0))
  report $? "Wayfire is logged out: no Wayland session of yours is live$(running_list "${wayland[@]}")"
  mapfile -t programs < <(running 'wayfire|obs')
  ((${#programs[@]} == 0))
  report $? "no Wayfire or OBS process of yours runs$(running_list "${programs[@]}")"
}

failed_checks=0
# Reports a pre-check whose condition ended with status $1.
report() {
  local status=$1 what=$2
  if ((status == 0)); then
    echo "  ok    $what"
  else
    echo "  FAIL  $what"
    failed_checks=$((failed_checks + 1))
  fi
}

# The user's programs whose names match the extended regex $1 (whole names), one per line in
# the order they first come: "NAME (PID)", or "NAME (N processes)". Before a session's runs,
# no run's client is left (each run ends its clients), so each is the user's own, with the
# user's real profile.
running() {
  pgrep -u "$(id -u)" -l -x "$1" | awk '
    !($2 in count) { order[++n] = $2 }
    { count[$2]++; pid[$2] = $1 }
    END {
      for (i = 1; i <= n; i++) {
        name = order[i]
        print name " (" (count[name] == 1 ? pid[name] : count[name] " processes") ")"
      }
    }'
}

# " (running: A, B)" for the processes $@, or nothing without one.
running_list() {
  (($#)) || return 0
  local joined
  printf -v joined '%s, ' "$@"
  echo " (running: ${joined%, })"
}

# The pre-checks of the runs in $@, by what spec says each run is (not by its name: an HDR
# run of kokewm needs its build checked as any other run of kokewm).
precheck() {
  local terminal kokewm_runs=false probe_runs=false hdr_runs=false session_runs=false run var
  local kokectl_runs=false suspend_runs=false ime_runs=false policy_runs=false hang_runs=false
  local s8_runs='' reference_runs=false logged_out_runs=false
  local info_runs=false k0_runs=false s9_runs=false drm_debug_runs='' s10_runs=false
  local wsi_runs=false real_s10_runs=false s11_runs=false real_s11_runs=false
  local accept_runs=false
  local needed=()
  for run in "$@"; do
    spec "$run" ''
    case $kind in
      probe) probe_runs=true ;;
      info) info_runs=true ;;
      k0) k0_runs=true ;;
      *) kokewm_runs=true ;;
    esac
    ! $s9 || s9_runs=true
    ! $s10 || s10_runs=true
    ! $s10 || ! $real || real_s10_runs=true
    ! $s11 || s11_runs=true
    ! $s11 || ! $real || real_s11_runs=true
    ! $accept || accept_runs=true
    ! $wsi || wsi_runs=true
    [[ -z $drm_debug ]] || drm_debug_runs=$drm_debug
    ! $hdr || hdr_runs=true
    if [[ -n $session ]]; then
      session_runs=true
      needed+=("${programs[@]}")
    fi
    ! $run_config && [[ -z $s8 ]] && ! $real || kokectl_runs=true
    ((suspends == 0)) || suspend_runs=true
    ! $ime || ime_runs=true
    ! $policy || policy_runs=true
    ! $hang || hang_runs=true
    [[ -z $s8 ]] || s8_runs=$s8
    ! $reference || reference_runs=true
    ! $hang && ! $real || logged_out_runs=true
  done
  echo "pre-checks:"
  terminal=$(tty 2>/dev/null) || terminal='not a terminal'
  [[ $terminal =~ ^/dev/tty[0-9]+$ ]]
  report $? "on a VT (tty: $terminal)"
  [[ ${XDG_SESSION_TYPE:-} == tty ]]
  report $? "a TTY login (XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-unset})"
  for var in WAYLAND_DISPLAY DISPLAY SSH_CONNECTION; do
    [[ -z ${!var:-} ]]
    report $? "$var is not set"
  done
  for run in kokewm hdr-probe; do
    ! pgrep -x "$run" >/dev/null
    report $? "no $run is running"
  done
  # s7-hang (m3-plan 7.2) runs with Wayfire logged out, so that the GPU's reset reaches no
  # desktop of the user's, and S8-2 (m4-plan 7.2) and S10-2 (m5b-plan 7.4), so that kokeWM is
  # the login's session: no desktop VT then.
  if $logged_out_runs; then
    if ${dry_run:-false}; then
      echo "  (run) Wayfire is logged out: no Wayland session of yours is live (a dry run asks logind nothing)"
      echo "  (run) no Wayfire or OBS process of yours runs (pgrep)"
    else
      precheck_logged_out
    fi
  else
    local vt_from='loginctl: the VT of your one live Wayland session'
    [[ -z ${TTY_RUN_DESKTOP_VT:-} ]] || vt_from=TTY_RUN_DESKTOP_VT
    [[ -n $desktop_vt ]]
    report $? "the desktop's VT is known (VT ${desktop_vt:-?}, from $vt_from)"
    [[ -n ${XDG_VTNR:-} && ${XDG_VTNR:-} != "$desktop_vt" ]]
    report $? "this VT (${XDG_VTNR:-unset}) is not the desktop's"
    if [[ -n $desktop_vt ]]; then
      if ${dry_run:-false} && [[ -n ${TTY_RUN_DESKTOP_VT:-} ]]; then
        echo "  (run) the desktop's VT $desktop_vt holds your live Wayland session and no other live session (a dry run given TTY_RUN_DESKTOP_VT asks logind nothing)"
      else
        precheck_desktop_vt "$desktop_vt"
      fi
    fi
  fi
  if $kokewm_runs; then
    local built
    built=$(cat "$BUILD_FILE" 2>/dev/null) || built=none
    [[ -x $SUBJECT ]]
    report $? "the subject $SUBJECT is built"
    [[ $built == "$tree_id" ]]
    report $? "it is the source tree's build ($BUILD_FILE: $built, tree: $tree_id)"
    grep -q -a -F -- "$tree_id" "$SUBJECT" 2>/dev/null
    report $? "the subject embeds that build ID (a failed rebuild left an older one)"
  fi
  if $probe_runs || $hdr_runs; then
    [[ -x $PROBE ]]
    report $? "the HDR probe $PROBE is built"
  fi
  if $hang_runs; then
    [[ -x $HANG_TOOL ]]
    report $? "the GPU hang tool $HANG_TOOL is built (KOKEWM_BUILD_ID=\$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked --profile session -p koke-render --features s7-hang --example s7_hang)"
    # As the subject's: the ID is read from the file, the tool is not run before HANG.
    grep -q -a -F -- "$tree_id" "$HANG_TOOL" 2>/dev/null
    report $? "the GPU hang tool is the source tree's build (it embeds $tree_id)"
  fi
  # Plan 7.0: the single-instance programs the sessions start with throwaway profiles, the
  # VR runtimes S5 asks to stop, and what the runs start.
  if $session_runs; then
    local apps=() vr=() missing=() program
    mapfile -t apps < <(running "$SINGLE_INSTANCE")
    ((${#apps[@]} == 0))
    report $? "no firefox, thunderbird, chromium or Electron app runs with the user's real profile$(running_list "${apps[@]}")"
    mapfile -t vr < <(running "$VR_RUNTIMES")
    ((${#vr[@]} == 0))
    report $? "no VR runtime runs (WiVRn, wayvr, Monado)$(running_list "${vr[@]}")"
    if ((${#needed[@]})); then
      mapfile -t needed < <(printf '%s\n' "${needed[@]}" | sort -u)
      for program in "${needed[@]}"; do
        command -v "$program" >/dev/null || missing+=("$program")
      done
      ((${#missing[@]} == 0))
      report $? "the programs of the runs are installed (${needed[*]})${missing[*]:+; missing: ${missing[*]}}"
    fi
  fi
  # S6 (plan 7.5, 7.6): the kokectl each run's own runs, s6-policy's C# policy, and what
  # s6-ime's fcitx5 reads copies of.
  if $kokectl_runs; then
    [[ -x $KOKECTL ]]
    report $? "the subject's kokectl $KOKECTL is built"
  fi
  if $policy_runs; then
    policy_host_section "$POLICY_HOST_DIR" "$tree_id" >/dev/null
    report $? "the C# default policy is published for this tree ($POLICY_HOST_DIR/$POLICY_HOST_DLL; scripts/policy-host.sh publish)"
  fi
  if $ime_runs; then
    [[ -d ${XDG_CONFIG_HOME:-$HOME/.config}/fcitx5 && -d ${XDG_DATA_HOME:-$HOME/.local/share}/fcitx5 ]]
    report $? "the user's fcitx5 configuration and dictionary are there to copy (${XDG_CONFIG_HOME:-~/.config}/fcitx5, ${XDG_DATA_HOME:-~/.local/share}/fcitx5)"
  fi
  if $suspend_runs; then
    if ${dry_run:-false}; then
      echo "  (run) no sleep inhibitor blocks a suspend (systemd-inhibit --list; a dry run asks logind nothing)"
      echo "  (run) sudo's credentials are cached on this VT (sudo -n true; a dry run asks sudo nothing)"
    else
      precheck_suspend
    fi
  fi
  [[ -z $s8_runs ]] || precheck_s8 "$s8_runs" "$reference_runs"
  ! $s9_runs || precheck_s9
  ! $s10_runs || precheck_s10 "$wsi_runs" "$real_s10_runs"
  ! $s11_runs || precheck_s11 "$real_s11_runs"
  ! $accept_runs || precheck_accept
  if $info_runs; then
    command -v drm_info >/dev/null
    report $? "drm_info is installed"
  fi
  ! $k0_runs || precheck_k0
  # drm.debug's guard, which the user started as root (the only root step of these runs; a
  # dry run reads its log too).
  if [[ -n $drm_debug_runs ]]; then
    drm_debug_guard_waiting "$drm_debug_runs"
    report $? "drm.debug's guard waits to set $drm_debug_runs ($DRM_DEBUG_GUARD_LOG; started with the line scripts/tty-run.sh --drm-debug-guard $drm_debug_runs prints)"
  fi
  # The way back to SDR after an HDR run that could not restore it: hdr-restore, as a dry run
  # on the recorded facts (it opens no device).
  if $hdr_runs; then
    [[ -x $PROBE ]] && "$PROBE" --dry-run --facts "$PROBE_FACTS" --connector "$CONNECTOR" \
      --restore-sdr </dev/null >/dev/null 2>&1
    report $? "hdr-restore --dry-run passes (the probe's restore of $CONNECTOR on $PROBE_FACTS)"
  fi
}

# The pre-checks of S8's runs (m4-plan 7.0) of the part $1 (1 or 2), with the Wayfire reference
# if $2 is true: the staged tree of this build; the full e2e, the 3-output load and the soak
# that passed on this build and ran as long as S8 asks (s8_record); the held packages as the full e2e found them (12 の
# 17); for s8-anim the user's recording of Wayfire (12 の 5); for S8-2 a run of S8-1 on this
# build (its check's start.txt). They read files and pacman's list, nothing more.
precheck_s8() {
  local part=$1 reference_runs=$2 staged kind what found status=0
  staged=$(cat "$STAGE_LIB/policy/BUILD" 2>/dev/null) || staged=none
  [[ $staged == "$tree_id" && -f $STAGE_DATA/skel/skel.toml ]] || status=1
  report "$status" "the staged tree is this build's ($STAGE_LIB/policy/BUILD: $staged, tree: $tree_id; scripts/stage.sh)"
  for kind in e2e load soak; do
    case $kind in
      e2e) what="the full e2e passed on this build (scripts/effects-run.sh e2e)" ;;
      load) what="the 3-output load passed on this build, with phases of 120 s or more (scripts/effects-run.sh load --approved)" ;;
      soak) what="the effects' 8-hour soak passed on this build, 8 hours or more (scripts/effects-run.sh soak --approved)" ;;
    esac
    found=$(s8_record "$kind")
    report $? "$what: $found"
  done
  what="the held packages are as the full e2e found them (m4-plan 12 の 17; scripts/tty-run.sh --held-packages)"
  if found=$(s8_record e2e); then
    local was now moved
    was=$(cat "$found/held-packages.txt" 2>/dev/null)
    now=$(held_packages)
    moved=$(comm -3 <(sort <<<"$was") <(sort <<<"$now") | sed 's/^\t/now: /; /^now: /!s/^/was: /' |
      paste -s -d ';' | sed 's/;/; /g')
    [[ $was == "$now" ]]
    report $? "$what${moved:+: $moved}"
  else
    report 1 "$what: no full e2e of this build to compare with"
  fi
  if $reference_runs; then
    local file dir
    file=$(wf_reference_file)
    dir=$(wf_reference_dir)
    [[ -n $file ]]
    report $? "the Wayfire reference recording is there ($dir${file:+: ${file##*/}}; scripts/tty-run.sh --wf-reference says how to record it)"
  fi
  if [[ $part == 2 ]]; then
    local start ran=false
    for start in "$RUNS_DIR"/*-s8-check/start.txt; do
      ! grep -q -x -F "tree: $tree_id" "$start" 2>/dev/null || ran=true
    done
    $ran
    report $? "S8-1 ran on this build (an s8-check of tree $tree_id in $RUNS_DIR)"
  fi
}

# The pre-checks of S9's runs (m5a-plan 7.0; m5a-s9 1.2): the staged tree of this build; the
# gate's record of this build in the main checkout's target/m5a/s9/, gate-<ID>.txt, with the
# whole e2e and the headless A/B passed (gate_record); the held packages as the gate's e2e found
# them (pacman-q-<ID>.txt; 12 の 15). They read files and pacman's list, nothing more.
precheck_s9() {
  local staged records said status=0 what
  staged=$(cat "$STAGE_LIB/policy/BUILD" 2>/dev/null) || staged=none
  [[ $staged == "$tree_id" && -f $STAGE_DATA/skel/skel.toml ]] || status=1
  report "$status" "the staged tree is this build's ($STAGE_LIB/policy/BUILD: $staged, tree: $tree_id; scripts/stage.sh)"
  records=$(main_target)/$S9_RECORDS
  said=$(gate_record "$records/gate-$tree_id.txt" e2e headless_scheduler_ab)
  report $? "the gate passed on this build ($records/gate-$tree_id.txt: $said)"
  what="the held packages are as the gate found them (m5a-plan 12 の 15; scripts/tty-run.sh --held-packages)"
  if [[ -f $records/pacman-q-$tree_id.txt ]]; then
    local was now moved
    was=$(cat "$records/pacman-q-$tree_id.txt")
    now=$(held_packages)
    moved=$(comm -3 <(sort <<<"$was") <(sort <<<"$now") | sed 's/^\t/now: /; /^now: /!s/^/was: /' |
      paste -s -d ';' | sed 's/;/; /g')
    [[ $was == "$now" ]]
    report $? "$what${moved:+: $moved}"
  else
    report 1 "$what: no record of this build ($records/pacman-q-$tree_id.txt)"
  fi
}

# The gate's record $1 of a session (S9's, m5a-plan 7.0; S10's, m5b-plan 7.0): a line a stage,
# `STAGE RESULT TIME`. Prints what it holds, and fails unless each of the stages $2... passed
# on its one line (a stage of two lines is a duplicate: a run again replaces its line; J-5215)
# and no stage has another result.
gate_record() {
  local file=$1 stage result problems=() said=()
  shift
  if [[ ! -f $file ]]; then
    echo "none"
    return 1
  fi
  for stage in "$@"; do
    result=$(awk -v s="$stage" '$1 == s { r = $2; n++ } END { print (n > 1 ? "duplicate" : r) }' "$file")
    if [[ -z $result ]]; then
      problems+=("no $stage")
    elif [[ $result != passed ]]; then
      problems+=("$stage $result")
    else
      said+=("$stage passed")
    fi
  done
  while read -r stage result _; do
    [[ -z $stage || " $* " == *" $stage "* || $result == passed ]] || problems+=("$stage $result")
  done <"$file"
  if ((${#problems[@]})); then
    printf -v result '%s, ' "${problems[@]}"
    echo "${result%, }"
    return 1
  fi
  printf -v result '%s, ' "${said[@]}"
  echo "${result%, }"
}

# The pre-checks of S10's runs (m5b-plan 7.0; m5b-s10 1.2) beyond S9's (the staged tree of this
# build): in the main checkout's target/m5b/s10/ the gate's record of this build, gate-<ID>.txt,
# with the whole e2e, the external apps' e2e and headless_color_budget passed (gate_record), and
# the packages S10 holds back as the gate's e2e found them (pacman-q-<ID>.txt; 12 の 16); S9
# passed, as the S9 tree's s9-summary.txt says, and the way back to that build taken once
# (s9-return-*.txt, from --s9-return record); the test patterns as their manifest says; for
# s10-wsi ($1 true) the WSI test client built with this ID; for S10-2's runs ($2 true) S10-1
# run on this build first (an s10-check of this tree). They read files and pacman's list,
# nothing more.
precheck_s10() {
  local wsi_runs=$1 real_runs=${2:-false} staged records said status=0 what passed
  staged=$(cat "$STAGE_LIB/policy/BUILD" 2>/dev/null) || staged=none
  [[ $staged == "$tree_id" && -f $STAGE_DATA/skel/skel.toml ]] || status=1
  report "$status" "the staged tree is this build's ($STAGE_LIB/policy/BUILD: $staged, tree: $tree_id; scripts/stage.sh)"
  records=$(main_target)/$S10_RECORDS
  # shellcheck disable=SC2086 # the stages are words
  said=$(gate_record "$records/gate-$tree_id.txt" $S10_GATE_STAGES)
  report $? "the gate passed on this build ($records/gate-$tree_id.txt: $said)"
  what="the packages S10 holds back are as the gate found them (m5b-plan 12 の 16; scripts/tty-run.sh --s10-packages)"
  if [[ -f $records/pacman-q-$tree_id.txt ]]; then
    local was now moved
    was=$(cat "$records/pacman-q-$tree_id.txt")
    now=$(s10_packages)
    moved=$(comm -3 <(sort <<<"$was") <(sort <<<"$now") | sed 's/^\t/now: /; /^now: /!s/^/was: /' |
      paste -s -d ';' | sed 's/;/; /g')
    status=0
    [[ $was == "$now" ]] || status=1
    report "$status" "$what${moved:+: $moved}"
  else
    report 1 "$what: no record of this build ($records/pacman-q-$tree_id.txt)"
  fi
  passed=$(s9_passed_build)
  report $? "S9 passed (m5b-plan 7.0; $(main_target)/$S9_TREE/$S9_SUMMARY: ${passed:-not passed})"
  said=$(s9_return_recorded "$passed")
  report $? "the way back to S9's build was taken once (scripts/tty-run.sh --s9-return; $said)"
  said=$(patterns_as_recorded)
  report $? "the test patterns are as their manifest says ($(s10_media)/manifest-$S10_SIZE.json: $said)"
  if $wsi_runs; then
    [[ -x $S10_WSI_CLIENT ]] && grep -q -a -F -- "$tree_id" "$S10_WSI_CLIENT" 2>/dev/null
    report $? "the WSI test client $S10_WSI_CLIENT is the source tree's build (it embeds $tree_id; KOKEWM_BUILD_ID=\$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked --profile session -p kokewm-core --features wsi-client --example wsi_client)"
  fi
  if $real_runs; then
    local start ran=false
    for start in "$RUNS_DIR"/*-s10-check/start.txt; do
      ! grep -q -x -F "tree: $tree_id" "$start" 2>/dev/null || ran=true
    done
    $ran
    report $? "S10-1 ran on this build (an s10-check of tree $tree_id in $RUNS_DIR)"
  fi
}

# The running kernel and the packages S10 holds back (m5b-plan 12 の 16) as pacman has them.
s10_packages() {
  echo "kernel $(uname -r)"
  pacman -Q 2>/dev/null | grep -E "^($S10_PACKAGES) " | sort
  return 0
}

# The build S9 passed on, as the last line of the S9 tree's s9-summary.txt says it (tty_report's
# `S9: PASS on build <ID>`); fails if it passed on none.
s9_passed_build() {
  local line
  line=$(tail -n 1 "$(main_target)/$S9_TREE/$S9_SUMMARY" 2>/dev/null)
  [[ $line =~ ^S9:\ PASS\ on\ build\ ([0-9a-f]{12}-[0-9a-f]{12}-[0-9a-f]{12})$ ]] || return 1
  echo "${BASH_REMATCH[1]}"
}

# Whether the newest record of the way back to S9 in the main checkout's target/m5b/s10/
# (s9-return-*.txt) is of the build $1 S9 passed on, and its s9-check run is there and ended
# with 0. Prints what it found.
s9_return_recorded() {
  local passed=$1 records newest build run
  records=$(main_target)/$S10_RECORDS
  newest=$(find "$records" -maxdepth 1 -name 's9-return-*.txt' 2>/dev/null | LC_ALL=C sort | tail -n 1)
  if [[ -z $newest ]]; then
    echo "no record in $records"
    return 1
  fi
  build=$(sed -n 's/^s9 build: //p' "$newest")
  run=$(sed -n 's/^run: //p' "$newest")
  if [[ -z $passed || $build != "$passed" ]]; then
    echo "${newest##*/} is of build ${build:-?}, S9 passed on ${passed:-none}"
    return 1
  fi
  if [[ $(cat "$run/exit-code" 2>/dev/null) != 0 ]]; then
    echo "${newest##*/}: its run ${run:-?} is not there or did not end with 0"
    return 1
  fi
  echo "${newest##*/}: s9-check of build $build"
}

# Whether each test pattern in the manifest of S10's patterns (m5b-s10 3.2) is there with the
# sha256 the manifest records. Prints how many, or what differs.
patterns_as_recorded() {
  local media manifest listed bad
  media=$(s10_media)
  manifest=$media/manifest-$S10_SIZE.json
  if [[ ! -f $manifest ]]; then
    echo "none"
    return 1
  fi
  listed=$(jq -r '.patterns[] | "\(.sha256)  \(.file)"' "$manifest" 2>/dev/null)
  if [[ -z $listed ]]; then
    echo "no patterns listed"
    return 1
  fi
  bad=$(cd "$media" && sha256sum --quiet -c <<<"$listed" 2>&1 | paste -s -d ';' | sed 's/;/; /g')
  if [[ -n $bad ]]; then
    echo "$bad"
    return 1
  fi
  echo "$(wc -l <<<"$listed") patterns"
}

# The way back to S9's build (m5b-plan 7.0; m5b-s10 1.3 の 4), from this tree: the S9 tree in the
# main checkout's target/session-s9, its subject built with its own build ID, and S9 passed on
# that build. Without $1 it checks them and says how to take the way back once (its s9-check);
# with $1 record it finds that run (the newest s9-check of the S9 tree's build that ended with
# 0 and started after this tree's subject was built: S9's own runs of that build do not show
# the way back taken for S10) and keeps it in the main checkout's
# target/m5b/s10/s9-return-<time>.txt, which S10's pre-checks look for. It starts nothing.
s9_return() {
  local mode=${1:-} s9 s9_id built passed failed=0 runs dir newest=''
  s9=$(main_target)/$S9_TREE
  echo "the way back to S9 (m5b-plan 7.0):"
  if [[ ! -d $s9 ]]; then
    report 1 "the S9 tree is there ($s9)"
    return 1
  fi
  report 0 "the S9 tree is there ($s9)"
  s9_id=$(cd "$s9" && build_id) || s9_id=
  built=$(cat "$s9/$BUILD_FILE" 2>/dev/null) || built=none
  local status=0
  [[ -n $s9_id && $built == "$s9_id" ]] && grep -q -a -F -- "$s9_id" "$s9/$SUBJECT" 2>/dev/null ||
    status=1 failed=1
  report "$status" "its subject is its own build ($s9/$BUILD_FILE: $built, tree: ${s9_id:-?})"
  passed=$(s9_passed_build) || passed=
  status=0
  [[ -n $passed && $passed == "$s9_id" ]] || status=1 failed=1
  report "$status" "S9 passed on that build ($S9_SUMMARY: ${passed:-not passed})"
  runs=$s9/$RUNS_DIR
  for dir in "$runs"/*-s9-check; do
    [[ -d $dir ]] || continue
    if grep -q -x -F "tree: $s9_id" "$dir/start.txt" 2>/dev/null &&
      [[ $(cat "$dir/exit-code" 2>/dev/null) == 0 && -f $BUILD_FILE &&
        $dir/start.txt -nt $BUILD_FILE ]]; then
      newest=$dir
    fi
  done
  if [[ $mode != record ]]; then
    echo "to take it once, on this VT (VT${XDG_VTNR:-3}): cd $s9 && scripts/tty-run.sh s9-check;"
    echo "then here: cd $PWD && scripts/tty-run.sh --s9-return record"
    ((failed == 0))
    return
  fi
  status=0
  [[ -n $newest ]] || status=1 failed=1
  report "$status" "an s9-check of that build ran after $BUILD_FILE and ended with 0 (${newest:-none in $runs})"
  ((failed == 0)) || return 1
  local records file
  records=$(main_target)/$S10_RECORDS
  file=$records/s9-return-$(date +%Y%m%d-%H%M%S).txt
  mkdir -p "$records" && {
    echo "s9 tree: $s9"
    echo "s9 build: $s9_id"
    echo "run: $newest"
    echo "exit code: $(cat "$newest/exit-code")"
    echo "recorded: $(date --iso-8601=seconds) from tree $tree_id"
  } >"$file.part" && mv "$file.part" "$file" || return 1
  echo "recorded: $file"
}

# The pre-checks of S11's runs (m6-plan 7.0; m6-s11 1.2) beyond a session run's: the staged
# tree of this build; in the main checkout's target/m6/s11/ the gate's record of this build,
# gate-<ID>.txt, with the whole e2e, the 2-hour soak, the real shell clients and the pre-S11
# evidence (pre_s11) passed (gate_record), and the packages S11 holds back as the gate's e2e
# found them (pacman-q-<ID>.txt; 12 の 24); S10 passed, as the S10 tree's s10-summary.txt says,
# and the way back to that build taken once (s10-return-*.txt, from --s10-return record); S11's
# test client built with this ID; the user's waybar config and style there, the config one the
# copy can be made of (m6-s11 4: read, never written); Noto Sans CJK among the fonts (a note:
# s11-decor's CJK title); for S11-2's runs ($1 true) S11-1 run on this build first (an
# s11-check of this tree). They read files, fc-list and pacman's list, nothing more.
precheck_s11() {
  local real_runs=${1:-false} staged records said status=0 what passed source
  staged=$(cat "$STAGE_LIB/policy/BUILD" 2>/dev/null) || staged=none
  [[ $staged == "$tree_id" && -f $STAGE_DATA/skel/skel.toml ]] || status=1
  report "$status" "the staged tree is this build's ($STAGE_LIB/policy/BUILD: $staged, tree: $tree_id; scripts/stage.sh)"
  records=$(main_target)/$S11_RECORDS
  # shellcheck disable=SC2086 # the stages are words
  said=$(gate_record "$records/gate-$tree_id.txt" $S11_GATE_STAGES)
  report $? "the gate passed on this build ($records/gate-$tree_id.txt: $said)"
  what="the packages S11 holds back are as the gate found them (m6-plan 12 の 24; scripts/tty-run.sh --s11-packages)"
  if [[ -f $records/pacman-q-$tree_id.txt ]]; then
    local was now moved
    was=$(cat "$records/pacman-q-$tree_id.txt")
    now=$(s11_packages)
    moved=$(comm -3 <(sort <<<"$was") <(sort <<<"$now") | sed 's/^\t/now: /; /^now: /!s/^/was: /' |
      paste -s -d ';' | sed 's/;/; /g')
    status=0
    [[ $was == "$now" ]] || status=1
    report "$status" "$what${moved:+: $moved}"
  else
    report 1 "$what: no record of this build ($records/pacman-q-$tree_id.txt)"
  fi
  passed=$(s10_passed_build)
  report $? "S10 passed (m6-s11 1.2 の 10; $(main_target)/$S10_TREE/$S10_SUMMARY: ${passed:-not passed})"
  said=$(s10_return_recorded "$passed")
  report $? "the way back to S10's build was taken once (scripts/tty-run.sh --s10-return; $said)"
  [[ -x $S11_SHELL_CLIENT ]] && grep -q -a -F -- "$tree_id" "$S11_SHELL_CLIENT" 2>/dev/null
  report $? "S11's test client $S11_SHELL_CLIENT is the source tree's build (it embeds $tree_id; KOKEWM_BUILD_ID=\$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked --profile session -p kokewm-core --features shell-client --example shell_client)"
  source=$(waybar_source)
  status=0
  [[ -f $source/config && -f $source/style.css ]] &&
    waybar_config_copy <"$source/config" >/dev/null 2>&1 || status=1
  report "$status" "the waybar copy can be made of your waybar config ($source/config and style.css, read only; m6-s11 4)"
  if grep -q 'Noto Sans CJK' < <(fc-list 2>/dev/null); then
    echo "  note  Noto Sans CJK is among the fonts (s11-decor's CJK title)"
  else
    echo "  note  no Noto Sans CJK among the fonts (fc-list): s11-decor's CJK title falls back"
  fi
  if $real_runs; then
    local start ran=false
    for start in "$RUNS_DIR"/*-s11-check/start.txt; do
      ! grep -q -x -F "tree: $tree_id" "$start" 2>/dev/null || ran=true
    done
    $ran
    report $? "S11-1 ran on this build (an s11-check of tree $tree_id in $RUNS_DIR)"
  fi
}

# The running kernel and the packages S11 holds back (m6-plan 12 の 24) as pacman has them.
s11_packages() {
  echo "kernel $(uname -r)"
  pacman -Q 2>/dev/null | grep -E "^($S11_PACKAGES) " | sort
  return 0
}

# The build S10 passed on, as the last line of the S10 tree's s10-summary.txt says it
# (tty_report's `S10: PASS on build <ID>`); fails if it passed on none.
s10_passed_build() {
  local line
  line=$(tail -n 1 "$(main_target)/$S10_TREE/$S10_SUMMARY" 2>/dev/null)
  [[ $line =~ ^S10:\ PASS\ on\ build\ ([0-9a-f]{12}-[0-9a-f]{12}-[0-9a-f]{12})$ ]] || return 1
  echo "${BASH_REMATCH[1]}"
}

# Whether the newest record of the way back to S10 in the main checkout's target/m6/s11/
# (s10-return-*.txt) is of the build $1 S10 passed on, and its s10-check run is there and ended
# with 0. Prints what it found.
s10_return_recorded() {
  local passed=$1 records newest build run
  records=$(main_target)/$S11_RECORDS
  newest=$(find "$records" -maxdepth 1 -name 's10-return-*.txt' 2>/dev/null | LC_ALL=C sort | tail -n 1)
  if [[ -z $newest ]]; then
    echo "no record in $records"
    return 1
  fi
  build=$(sed -n 's/^s10 build: //p' "$newest")
  run=$(sed -n 's/^run: //p' "$newest")
  if [[ -z $passed || $build != "$passed" ]]; then
    echo "${newest##*/} is of build ${build:-?}, S10 passed on ${passed:-none}"
    return 1
  fi
  if [[ $(cat "$run/exit-code" 2>/dev/null) != 0 ]]; then
    echo "${newest##*/}: its run ${run:-?} is not there or did not end with 0"
    return 1
  fi
  echo "${newest##*/}: s10-check of build $build"
}

# The way back to S10's build (m6-s11 1.2 の 1, 1.3 の 6), from this tree, as S10's to S9's
# (s9_return): the S10 tree in the main checkout's target/session-s10, its subject built with
# its own build ID, and S10 passed on that build. Without $1 it checks them and says how to take
# the way back once (its s10-check); with $1 record it finds that run (the newest s10-check of
# the S10 tree's build that ended with 0 and started after this tree's subject was built) and
# keeps it in the main checkout's target/m6/s11/s10-return-<time>.txt, which S11's pre-checks
# look for. It starts nothing.
s10_return() {
  local mode=${1:-} s10 s10_id built passed failed=0 runs dir newest=''
  s10=$(main_target)/$S10_TREE
  echo "the way back to S10 (m6-s11 1.2 の 1):"
  if [[ ! -d $s10 ]]; then
    report 1 "the S10 tree is there ($s10)"
    return 1
  fi
  report 0 "the S10 tree is there ($s10)"
  s10_id=$(cd "$s10" && build_id) || s10_id=
  built=$(cat "$s10/$BUILD_FILE" 2>/dev/null) || built=none
  local status=0
  [[ -n $s10_id && $built == "$s10_id" ]] && grep -q -a -F -- "$s10_id" "$s10/$SUBJECT" 2>/dev/null ||
    status=1 failed=1
  report "$status" "its subject is its own build ($s10/$BUILD_FILE: $built, tree: ${s10_id:-?})"
  passed=$(s10_passed_build) || passed=
  status=0
  [[ -n $passed && $passed == "$s10_id" ]] || status=1 failed=1
  report "$status" "S10 passed on that build ($S10_SUMMARY: ${passed:-not passed})"
  runs=$s10/$RUNS_DIR
  for dir in "$runs"/*-s10-check; do
    [[ -d $dir ]] || continue
    if grep -q -x -F "tree: $s10_id" "$dir/start.txt" 2>/dev/null &&
      [[ $(cat "$dir/exit-code" 2>/dev/null) == 0 && -f $BUILD_FILE &&
        $dir/start.txt -nt $BUILD_FILE ]]; then
      newest=$dir
    fi
  done
  if [[ $mode != record ]]; then
    echo "to take it once, on this VT (VT${XDG_VTNR:-3}): cd $s10 && scripts/tty-run.sh s10-check;"
    echo "then here: cd $PWD && scripts/tty-run.sh --s10-return record"
    ((failed == 0))
    return
  fi
  status=0
  [[ -n $newest ]] || status=1 failed=1
  report "$status" "an s10-check of that build ran after $BUILD_FILE and ended with 0 (${newest:-none in $runs})"
  ((failed == 0)) || return 1
  local records file
  records=$(main_target)/$S11_RECORDS
  file=$records/s10-return-$(date +%Y%m%d-%H%M%S).txt
  mkdir -p "$records" && {
    echo "s10 tree: $s10"
    echo "s10 build: $s10_id"
    echo "run: $newest"
    echo "exit code: $(cat "$newest/exit-code")"
    echo "recorded: $(date --iso-8601=seconds) from tree $tree_id"
  } >"$file.part" && mv "$file.part" "$file" || return 1
  echo "recorded: $file"
}

# The pre-checks of the acceptance's runs (judgment-log 89, J-5120): the staged tree of this
# build; in the main checkout's target/m6/accept/ the gate's record of this build, gate-<ID>.txt,
# with each of ACCEPT_GATE_STAGES passed (gate_record), and the packages the acceptance holds back
# as the gate found them (pacman-q-<ID>.txt; --accept-packages); accept-check's test client built
# with this ID. No S9, S10 or way back to either (the chain the old parts keep: S9 → S10 → S11).
# The safety checks of every session run are precheck's. They read files and pacman's list,
# nothing more.
precheck_accept() {
  local staged records said status=0 what
  staged=$(cat "$STAGE_LIB/policy/BUILD" 2>/dev/null) || staged=none
  [[ $staged == "$tree_id" && -f $STAGE_DATA/skel/skel.toml ]] || status=1
  report "$status" "the staged tree is this build's ($STAGE_LIB/policy/BUILD: $staged, tree: $tree_id; scripts/stage.sh)"
  records=$(main_target)/$ACCEPT_RECORDS
  # shellcheck disable=SC2086 # the stages are words
  said=$(gate_record "$records/gate-$tree_id.txt" $ACCEPT_GATE_STAGES)
  report $? "the gate passed on this build ($records/gate-$tree_id.txt: $said)"
  what="the packages the acceptance holds back are as the gate found them (scripts/tty-run.sh --accept-packages)"
  if [[ -f $records/pacman-q-$tree_id.txt ]]; then
    local was now moved
    was=$(cat "$records/pacman-q-$tree_id.txt")
    now=$(accept_packages)
    moved=$(comm -3 <(sort <<<"$was") <(sort <<<"$now") | sed 's/^\t/now: /; /^now: /!s/^/was: /' |
      paste -s -d ';' | sed 's/;/; /g')
    status=0
    [[ $was == "$now" ]] || status=1
    report "$status" "$what${moved:+: $moved}"
  else
    report 1 "$what: no record of this build ($records/pacman-q-$tree_id.txt)"
  fi
  [[ -x $S11_SHELL_CLIENT ]] && grep -q -a -F -- "$tree_id" "$S11_SHELL_CLIENT" 2>/dev/null
  report $? "the test client $S11_SHELL_CLIENT is the source tree's build (accept-check's watches; it embeds $tree_id; KOKEWM_BUILD_ID=\$(scripts/tty-run.sh --build-id) CARGO_TARGET_DIR=target/tty-subject cargo build --offline --locked --profile session -p kokewm-core --features shell-client --example shell_client)"
}

# The running kernel and the packages the acceptance holds back (J-5170) as pacman has them.
accept_packages() {
  echo "kernel $(uname -r)"
  pacman -Q 2>/dev/null | grep -E "^($ACCEPT_PACKAGES) " | sort
  return 0
}

# The user's waybar configuration directory that S11's copy is made of (read only).
waybar_source() {
  echo "${XDG_CONFIG_HOME:-$HOME/.config}/waybar"
}

# The waybar copy's config (m6-s11 4; J-3381) of the user's config on standard input: read as
# waybar reads it (JSON with // and /* */ comments and trailing commas, which are dropped outside
# the strings), "ext/workspaces" added to each bar's modules-center with its section; the rest
# as it was (as values: the copy is JSON without comments).
waybar_config_copy() {
  python3 -I -c '
import json, sys
def strip(text, keep):
    """The text without what keep(text, i) drops outside the strings: (how much, kept)."""
    out, i, n, quoted = [], 0, len(text), False
    while i < n:
        c = text[i]
        if quoted:
            out.append(text[i:i + 2] if c == "\\" else c)
            i += 2 if c == "\\" else 1
            quoted = c != "\""
            continue
        if c == "\"":
            quoted = True
        step, kept = keep(text, i)
        out.append(kept)
        i += step
    return "".join(out)
def comment(text, i):
    if text.startswith("//", i):
        j = text.find("\n", i)
        return (len(text) if j < 0 else j) - i, ""
    if text.startswith("/*", i):
        j = text.find("*/", i + 2)
        return (len(text) if j < 0 else j + 2) - i, ""
    return 1, text[i]
def trailing_comma(text, i):
    if text[i] == "," and text[i + 1:].lstrip()[:1] in ("}", "]"):
        return 1, ""
    return 1, text[i]
config = json.loads(strip(strip(sys.stdin.read(), comment), trailing_comma))
section = {"format": "{name}", "on-click": "activate", "sort-by-name": False,
           "sort-by-coordinates": True, "all-outputs": False}
def add(bar):
    if not isinstance(bar, dict):
        raise SystemExit("a bar of the config is not an object")
    center = list(bar.get("modules-center", []))
    if "ext/workspaces" not in center:
        center.append("ext/workspaces")
    bar["modules-center"] = center
    bar["ext/workspaces"] = section
    return bar
config = [add(bar) for bar in config] if isinstance(config, list) else add(config)
json.dump(config, sys.stdout, indent=4, ensure_ascii=False)
print()
'
}

# The waybar copy of S11's session in directory $1 (m6-s11 4), made once a session from the
# user's waybar config: waybar/config (waybar_config_copy), waybar/style.css as it is, and
# waybar/source.sha256 (sha256sum's lines of the user's config and style.css as they were read).
# The user's own stay untouched.
s11_waybar_copy() {
  local copy=$1/waybar source
  source=$(waybar_source)
  [[ ! -s $copy/source.sha256 ]] || return 0
  mkdir -p "$copy" &&
    (cd "$source" && sha256sum config style.css) >"$copy/source.sha256.part" &&
    waybar_config_copy <"$source/config" >"$copy/config" &&
    cp -- "$source/style.css" "$copy/style.css" &&
    mv "$copy/source.sha256.part" "$copy/source.sha256"
}

# Whether the user's waybar config and style are still as the session's copy in directory $1
# was made of (its source.sha256); prints what changed.
s11_waybar_unchanged() {
  local copy=$1/waybar said
  said=$(cd "$(waybar_source)" && sha256sum --quiet -c "$copy/source.sha256" 2>&1) && return 0
  echo "${said:-cannot compare}" | paste -s -d ';' | sed 's/;/; /g'
  return 1
}

# The pre-checks of S9a's probe run (m5a-plan 7.1): the K0 probe is built where the agent puts
# it, it is the build whose sha256 the agent recorded beside it (kms-probe.sha256), and its
# dry run passes (it opens no seat and no device, and writes nothing).
precheck_k0() {
  local probe recorded sha status=0
  probe=$(k0_probe)
  [[ -x $probe ]] || status=1
  report "$status" "the K0 probe is built ($probe; the agent builds it from target/m5a/kms-probe)"
  recorded=$(cut -d' ' -f1 "$probe.sha256" 2>/dev/null)
  sha=$({ sha256sum <"$probe"; } 2>/dev/null | cut -d' ' -f1)
  [[ -n $sha && $sha == "$recorded" ]]
  report $? "the K0 probe is the one recorded beside it ($probe.sha256: ${recorded:-none}; the probe: ${sha:-none})"
  [[ -x $probe ]] && "$probe" --dry-run --out "$RUNS_DIR/k0-dry-run" </dev/null >/dev/null 2>&1
  report $? "the K0 probe's dry run passes (it opens no seat and no device)"
}

# The main checkout's target/ (from a worktree too, such as target/session-s8): where the
# gate's records and the recording of Wayfire are.
main_target() {
  realpath -m "$(git --no-optional-locks rev-parse --path-format=absolute --git-common-dir)/../target"
}

# The newest record of scripts/effects-run.sh of kind $1 (e2e, load, soak) in the main
# checkout that passed on this build (tree_id) and ran as long as S8 asks (s8_run_length):
# its directory. Without one it says what the newest records of that kind were instead
# (with their length), and fails.
s8_record() {
  local kind=$1 records i dir id result length full others=()
  records=("$(main_target)/effects-runs/$kind-"*)
  for ((i = ${#records[@]} - 1; i >= 0; i--)); do
    dir=${records[i]}
    [[ -d $dir ]] || continue
    id=$(cat "$dir/build-id" 2>/dev/null) || id='no build-id'
    result=$(cat "$dir/result" 2>/dev/null) || result='no result'
    full=true
    length=$(s8_run_length "$kind" "$dir") || full=false
    if $full && [[ $id == "$tree_id" && $result == passed ]]; then
      echo "$dir"
      return 0
    fi
    ((${#others[@]} >= 3)) || others+=("${dir##*/} ($id, $result${length:+, $length})")
  done
  if ((${#others[@]})); then
    local joined
    joined=$(printf '%s; ' "${others[@]}")
    echo "none of this build that passed and ran as long as S8 asks; newest: ${joined%; }"
  else
    echo "none in $(main_target)/effects-runs"
  fi
  return 1
}

# Whether the record $2 of scripts/effects-run.sh of kind $1 ran as long as S8 asks (m4-plan
# 7.0), by its parameters.txt: of its kind, the load with phases of at least 120 s
# (load_phase_secs), the soak for at least 8 hours (soak_hours), each a whole number as
# effects-run.sh writes it. It prints the run's length (a load's "120 s", a soak's "8 h";
# nothing for the e2e) or what the record lacks, and fails for a record S8 does not count:
# a shorter run, another kind, or the old shape without parameters.txt.
s8_run_length() {
  local kind=$1 file=$2/parameters.txt recorded key unit least value
  if [[ ! -f $file ]]; then
    echo "no parameters.txt"
    return 1
  fi
  recorded=$(sed -n 's/^kind=//p' "$file" | paste -s -d '/')
  if [[ $recorded != "$kind" ]]; then
    echo "kind=${recorded:-none}"
    return 1
  fi
  case $kind in
    load) key=load_phase_secs unit=s least=120 ;;
    soak) key=soak_hours unit=h least=8 ;;
    *) return 0 ;;
  esac
  value=$(sed -n "s/^$key=//p" "$file" | paste -s -d '/')
  if [[ -z $value ]]; then
    echo "no $key"
    return 1
  fi
  echo "$value $unit"
  [[ $value =~ ^[1-9][0-9]{0,8}$ ]] && ((value >= least))
}

# The running kernel and the packages S8 holds back from the full e2e on (m4-plan 12 の 17),
# a line each, as pacman lists them.
held_packages() {
  echo "kernel $(uname -r)"
  pacman -Q 2>/dev/null | grep -E "^($HELD_PACKAGES) " | sort
  return 0
}

# Where the user puts the recording of Wayfire's effects (m4-plan 12 の 5), and the newest
# recording there (none: nothing).
wf_reference_dir() {
  echo "$(main_target)/m4/wf-reference"
}

wf_reference_file() {
  find "$(wf_reference_dir)" -maxdepth 1 -type f \( -name '*.mkv' -o -name '*.mp4' -o \
    -name '*.webm' \) -printf '%T@ %p\n' 2>/dev/null | sort -rn | head -n 1 | cut -d' ' -f2-
}

# How and where the user records Wayfire's effects once, before S8 (m4-plan 12 の 5): this
# script records nothing.
wf_reference_howto() {
  local dir
  dir=$(wf_reference_dir)
  cat <<EOF
The recording of Wayfire's effects that s8-anim is judged against (m4-plan 12 の 5): record
it once on Wayfire, before S8. Only test windows on the screen (no mail, chats or names).
From a terminal on HDMI-A-2 or DP-4 of your Wayfire session:
  mkdir -p $dir
  wf-recorder -o DP-2 -f $dir/wayfire-\$(date +%Y%m%d).mkv
Then on DP-2: open foot (Super+Enter) and close it with exit (zap); open it again and
minimize it with its title bar's minimize button (squeezimize), bring it back; drag it by
its title bar and shake it (wobbly); Ctrl+Super+arrows (vswitch); Super+E, then Escape
(expo); Super+Left and Super+Down (grid). About 2 minutes; Ctrl+C in the terminal ends
wf-recorder. s8-anim plays the newest .mkv, .mp4 or .webm in $dir, which stays outside git.
EOF
}

# The pre-checks of the runs that suspend the machine (plan 7.5), which only a real run
# makes: no sleep inhibitor in block mode (WiVRn and wayvr hold one; `systemctl suspend`
# would fail), and sudo's credentials cached on this VT, for the RTC's alarm (sudo -n never
# asks for a password: kokewm shows the screen meanwhile).
precheck_suspend() {
  local list blocking
  if list=$(systemd-inhibit --list --json=short 2>/dev/null) &&
    blocking=$(jq -r '[.[] | select((.mode | startswith("block")) and
        (.what | split(":") | index("sleep"))) | "\(.comm) (\(.pid)): \(.who)"] | join(", ")' \
      <<<"$list" 2>/dev/null); then
    [[ -z $blocking ]]
  else
    blocking='systemd-inhibit --list or jq failed'
    false
  fi
  report $? "no sleep inhibitor blocks a suspend${blocking:+ (blocking: $blocking)}"
  sudo -n true 2>/dev/null
  report $? "sudo's credentials are cached on this VT (run sudo -v here before the script; the suspends run sudo -n rtcwake -m no -s $SUSPEND_SECONDS)"
}

# The config.toml of the session $1 (s5a, s5, s6a, s6b; plan 7.0, 7.2, 7.3, 7.5, 7.6; s7a,
# s7: m3-plan 7.1, 7.2) for the run set up by spec in directory $2 (S6's): the user's keyboard
# (plan 1.3), appendix A's default bindings with the exit binding, the default cursor, no
# import of the environment into the user's service managers (the run's runtime directory and
# session bus are its own); S5's and S7's without DPMS (O5's) and without the input method but
# in s7a-ime, with X clients through xwayland-satellite in S5 only; S6's as the run asks
# (session_config_s6).
session_config() {
  local session=$1 dir=${2:-}
  cat <<EOF
# kokeWM's configuration for the TTY session $session (scripts/tty-run.sh), in place of the
# user's ~/.config/kokewm, which the session never reads.

[input.keyboard]
layout = "jp"
model = "pc105"
repeat = { delay_ms = 400, rate_hz = 40 }

[bindings]
# Super on the TTY.
mod = "auto"
# Appendix A's defaults: the exit binding (pressed twice within 2 s) ends the run. The
# built-in policy adds Mod+Q and Alt+F4 (close), Mod+Up and Mod+Down (maximize, restore),
# Alt+Mod+F (fullscreen), Alt+Tab and Alt+Shift+Tab (cycle); kokeWM itself Mod+left drag
# (move), Mod+right drag (resize) and Ctrl+Alt+F1 to F12 (the VT).
"Mod+Shift+E" = "exit"
"Mod+Return" = { spawn = ["alacritty"] }
"Mod+R" = { spawn = ["wofi", "--show", "drun"] }
"Mod+Shift+Return" = { spawn = ["wofi", "--show", "run"] }
"Mod+F" = { spawn = ["dolphin"] }
# The lock binding works while locked too: a locker that died leaves the session locked
# under a dark red cover, which only a new locker takes over (a refused one just exits).
"Mod+Shift+Escape" = { spawn = ["swaylock"], when_locked = true }
"XF86AudioRaiseVolume" = { spawn = ["amixer", "set", "Master", "5%+"], repeat = true }
"XF86AudioLowerVolume" = { spawn = ["amixer", "set", "Master", "5%-"], repeat = true }
"XF86AudioMute" = { spawn = ["amixer", "set", "Master", "toggle"] }
EOF
  if $inject; then
    echo "# s8-lost: a GPU device loss at once (inject.sh in the run's directory)."
    echo "\"Mod+Shift+L\" = { spawn = $(toml_array sh "$dir/inject.sh" 0) }"
  fi
  cat <<EOF

[cursor]
theme = "default"
size = $cursor_size

# A test run imports nothing into the user's service managers: kokewm runs on the run's own
# runtime directory and session bus.
[session]
import_environment = false

EOF
  case $session in
    s6a | s6b) session_config_s6 "$dir" ;;
    s8-1 | s9 | s10) session_config_s8 ;;
    s11 | accept) session_config_s11 ;;
    *)
      local x=false
      [[ $session != s5 ]] || x=true
      if $ime; then
        input_method_section
      else
        cat <<EOF
# No input method: S6b's and s7a-ime's (the user's fcitx5 and its dictionary stay untouched).
[ime]
enabled = false
EOF
      fi
      cat <<EOF

# X clients through xwayland-satellite at their first connection: S5's.
[xwayland]
enabled = $x

# No DPMS: the monitors stay on.
[power]
dpms_timeout = 0
EOF
      ;;
  esac
  [[ -z $hdr_refresh ]] || cat <<EOF

# s10-144: HDR up to $hdr_refresh Hz, so that DP-2 shows HDR at 144 Hz (m5b-plan 7.3, 12 の 6).
[outputs]
hdr_max_refresh_hz = $hdr_refresh
EOF
}

# The end of the config.toml of an S8-1 run set up by spec (m4-plan 7.1), and of an S9 run's
# (m5a-plan 7.2–7.5, without the slow close and group switch): no input method, no
# X clients, no DPMS (s8-edges powers the monitors off by kokectl), the policy the staged
# host builds from the session's copy of the default one (--lib-dir: no [policy] here), the
# effects at their defaults (Wayfire's values), but s8-edges' and s8-lost's slow close and
# group switch.
session_config_s8() {
  cat <<EOF
# No input method (S7a's s7a-ime covers it) and no X clients.
[ime]
enabled = false

[xwayland]
enabled = false

# No DPMS: the monitors stay on (s8-edges powers them off by kokectl).
[power]
dpms_timeout = 0
EOF
  $slow || return 0
  cat <<EOF

# s8-edges' and s8-lost's slow close and group switch, so that the user can lock, power off,
# pull a cable or inject a loss during them; the open and the minimize keep Wayfire's values.
[animations]
close = { effect = "zap", duration_ms = $SLOW_CLOSE_MS, curve = "linear" }
group_switch = { effect = "slide", duration_ms = $SLOW_SWITCH_MS, curve = "circle" }
EOF
}

# The end of the config.toml of an S11 run set up by spec (m6-plan 7.1; m6-s11 1.1), as S9's
# and S10's (the staged host builds the session's copy of the default policy, the effects at
# their defaults): the input method in s11-ime alone (on copies of the user's fcitx5, as
# s6-ime's), no X clients, and no DPMS but s11-power's, whose idle turns the monitors off
# after $dpms s (12 の 10: the idle's off is lit by input).
session_config_s11() {
  input_method_section
  cat <<EOF

[xwayland]
enabled = false

[power]
dpms_timeout = $dpms
EOF
}

# The end of the config.toml of an S6 run set up by spec in directory $1: the input method
# in s6-ime alone, X clients through xwayland-satellite, the built-in DPMS as the desktop's
# (plan 3.26, appendix B), and in s6-policy the C# default policy, once it is published for
# this tree (scripts/policy-host.sh), writing its pid to policy.pid in the run's directory
# (the user kills it by that).
session_config_s6() {
  local dir=$1
  input_method_section
  cat <<EOF

# X clients through xwayland-satellite at their first connection.
[xwayland]
enabled = true

# The built-in DPMS as the desktop's: 45 minutes idle, not while a fullscreen window shows.
[power]
dpms_timeout = 2700
disable_on_fullscreen = true
EOF
  $policy || return 0
  echo
  # Without the host published for this tree, a comment: s6-policy's pre-check fails then.
  policy_host_section "$POLICY_HOST_DIR" "$tree_id" "$dir/policy.pid" || true
}

# The [ime] section of the run set up by spec: s6-ime's and s7a-ime's fcitx5-skk on the copies
# of the user's configuration and dictionary in the XDG directories of the run's session
# (copy_input_method_config), given to fcitx5 alone by its command; else off.
input_method_section() {
  local copies
  copies=$(session_dir "$session")/xdg
  cat <<EOF
# The input method: s6-ime's and s7a-ime's fcitx5-skk, on the copies of the user's
# configuration and dictionary in the session's XDG directories (the user's own stay
# untouched; the other clients keep the user's).
[ime]
enabled = $ime
EOF
  ! $ime || echo "command = $(toml_array env "XDG_CONFIG_HOME=$copies/config" \
    "XDG_DATA_HOME=$copies/data" fcitx5)"
}

# The words $@ as a TOML array of basic strings.
toml_array() {
  local word joined=
  for word in "$@"; do
    word=${word//\\/\\\\}
    word=${word//\"/\\\"}
    joined+="${joined:+, }\"$word\""
  done
  echo "[$joined]"
}

# The outputs.toml of a run whose DP-2 runs at $1 (60hz, 144hz; 60hz-hdr in HDR): this
# machine's three monitors (plan 1.3) where kanshi places them, at the desktop's scales
# (DP-2 1.5, its VRR on demand: m5a-plan 12 の 9), the others in SDR, matched by connector
# (--tty-check names each monitor's EDID and the entry it matches).
session_outputs() {
  local dp2=${1%%hz*} dp2_hdr=
  [[ $1 != *-hdr ]] || dp2_hdr=$'\nhdr = true'
  cat <<EOF
# The monitors of this run (scripts/tty-run.sh): DP-2 at ${dp2} Hz${dp2_hdr:+ in HDR}.

[[output]]
match = { connector = "HDMI-A-2" }
mode = "1920x1080@60"
position = [0, 360]
scale = 1.0

[[output]]
match = { connector = "DP-2" }
mode = "3840x2160@$dp2"
position = [1920, 0]
scale = 1.5
vrr = "on-demand"$dp2_hdr

[[output]]
match = { connector = "DP-4" }
mode = "1920x1080@60"
position = [4480, 360]
scale = 1.0
EOF
}

# The user.js of s5-desk's throwaway Firefox profile.
firefox_prefs() {
  cat <<'EOF'
// The throwaway profile of a TTY run (scripts/tty-run.sh): Firefox offers neither to become
// the default browser nor its onboarding, which would change or read the user's real
// desktop (the default browser, the other browsers' data to import).
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
EOF
}

# The page Firefox and chromium open in s5-desk: somewhere to type, a menu, something to drag.
test_page() {
  cat <<'EOF'
<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8"><title>kokeWM S5</title></head>
<body>
<h1>kokeWM S5</h1>
<p>Type with the jp layout (@ [ ] : _ and Shift+2), copy and paste between the apps:</p>
<p><textarea rows="6" cols="60"></textarea></p>
<p>A menu: <select><option>one</option><option>two</option><option>three</option></select></p>
<p>Drag <a href="page.html">this link</a> or some selected text to foot or the other browser;
drop a file from thunar or dolphin here.</p>
</body>
</html>
EOF
}

# The script of s5-desk's notes window (a foot): each line typed there goes to notes.log
# beside it, with the time as kokewm.log shows it (UTC).
notes_script() {
  cat <<'EOF'
notes=$(dirname "$0")/notes.log
echo "Notes: type a line, then Enter; it is kept with the time in $notes."
while IFS= read -r line; do
  echo "$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ) $line" >>"$notes"
done
EOF
}

# s7a-baseline's flood window (m3-plan 7.1, 2.1 の 4): FLOOD_AFTER s after it starts, a foot the
# user made fullscreen on DP-2 floods itself with seq until the run ends, so that kokeWM uploads
# the whole of its 4K shm buffer at each frame.
flood_script() {
  cat <<EOF
# s7a-baseline's flood (scripts/tty-run.sh): DP-2's shm load in the run's last minute.
echo "At \$(date -d '+$FLOOD_AFTER seconds' +%H:%M:%S) this window floods itself with seq until the run ends."
echo "Before then: move it to DP-2 (Mod+drag) and make it fullscreen (Alt+Mod+F); hands off afterwards."
sleep $FLOOD_AFTER
exec seq 1000000000000
EOF
}

# s8-anim's windows (m4-plan 7.1), which the user opens with sh apps.sh in the run's foot:
# foot with kokeWM's decorations (the title bar's minimize button), gtk4-demo and mpv's test
# pattern, each on its own.
apps_script() {
  cat <<EOF
# s8-anim's windows (scripts/tty-run.sh): foot with kokeWM's title bar, gtk4-demo and mpv's
# test pattern; run it again for more.
$(command_line foot --config=/dev/null -o csd.preferred=server sh -c 'echo foot; exec sleep 36000') &
GTK_A11Y=none gtk4-demo &
mpv --no-config --loop-file=inf 'av://lavfi:testsrc2=size=1920x1080:rate=60' &
EOF
}

# s8-anim's notifications (m4-plan 7.1, the overlay layer's fade): mako on the overlay layer.
mako_config() {
  cat <<'EOF'
# s8-anim's notifications (scripts/tty-run.sh): on the overlay layer, whose surfaces fade in
# and out as Wayfire's animate fades them (fade_enabled_for = type equals "overlay").
layer=overlay
default-timeout=4000
EOF
}

# s8-edges' steps (m4-plan 7.1), which the user types in the run's foot: each says when it
# acts, then takes kokeWM's census, which the run's kokectl keeps in kokectl.log (the report
# reads the snapshots of the last one).
edges_script() {
  cat <<'EOF'
# s8-edges' steps (scripts/tty-run.sh):
#   sh edges.sh lock     swaylock in 5 s (open expo, or close a window at 1); unlock it
#   sh edges.sh dpms     every monitor off 1 s after "now" for 5 s (switch the group at now)
#   sh edges.sh census   kokeWM's census (after the cable of DP-4, and at the end)
count() { for n in 5 4 3 2 1; do echo "$n"; sleep 1; done; }
census() {
  sleep 3
  kokectl debug census | grep -E '^(gpu\.image\.snapshot|toplevels) ' ||
    echo "no snapshot in the census"
}
case ${1:-} in
  lock)
    echo "swaylock in 5 s: open expo (Super+E) now, or close a window (Mod+Q) at 1"
    count
    swaylock
    census ;;
  dpms)
    echo "every monitor goes off 1 s after now, for 5 s: switch the group (Ctrl+Super+arrow) at now"
    count
    echo now
    sleep 1
    kokectl output '*' power off
    sleep 5
    kokectl output '*' power on
    census ;;
  census) census ;;
  *)
    echo "usage: sh edges.sh lock|dpms|census"
    exit 2 ;;
esac
EOF
}

# s8-policy's hot reload (m4-plan 7.1): saves the session's copy of the policy's source
# (config/policy/Default.cs of the session's directory) again with a comment line more, which
# the host builds and loads.
reload_script() {
  local source
  source=$(session_dir "$session")/config/policy/Default.cs
  cat <<EOF
# s8-policy's hot reload (scripts/tty-run.sh): the policy's source saved again, a line more.
printf '// saved again by s8-policy at %s\n' "\$(date -u +%H:%M:%S)" >>$(printf %q "$source")
echo "saved the policy's source again: the policy host builds and loads it (a few seconds)"
EOF
}

# s8-policy's give-up (m4-plan 7.1) of the run in directory $1: kills the run's policy host
# five times as it comes back (the supervisor gives a service up after 5 failures in 20 s),
# each by the PID pgrep finds among the children of the run's kokewm (its kokewm.pid) whose
# command names the staged launcher; giveup.log keeps each kill and whether kokewm logged the
# give-up. Nothing else is signalled.
giveup_script() {
  local dir
  dir=$(printf %q "$1")
  cat <<EOF
# s8-policy's give-up (scripts/tty-run.sh): the policy host killed five times as it comes
# back, then kokeWM gives it up; kokectl policy restart brings it back.
dir=$dir
log=\$dir/giveup.log
kokewm=\$(cat "\$dir/kokewm.pid")
note() { echo "\$(date -u +%H:%M:%S) \$*" | tee -a "\$log"; }
last=
for n in 1 2 3 4 5; do
  pid=
  for i in \$(seq 1 100); do
    pid=\$(pgrep -P "\$kokewm" -f 'Koke\.Policy\.Launcher\.dll' | head -n 1)
    [ -n "\$pid" ] && [ "\$pid" != "\$last" ] && break
    pid=
    sleep 0.1
  done
  if [ -z "\$pid" ]; then
    note "no policy host came back within 10 s for kill \$n of 5: tell the agent"
    exit 1
  fi
  kill -KILL "\$pid"
  last=\$pid
  note "kill \$n of 5: the policy host \$pid"
done
for i in \$(seq 1 50); do
  if grep -q 'a service keeps failing' "\$dir/kokewm.log" 2>/dev/null; then
    note "kokeWM gave the policy host up: its built-in bindings work now; type: kokectl policy restart"
    exit 0
  fi
  sleep 0.1
done
note "kokeWM has not logged a give-up yet: note it, then type: kokectl policy restart"
EOF
}

# s8-load's two minutes (m4-plan 7.1, 6.3) of the run in directory $1: grim captures DP-2
# every CAPTURE_EVERY s for LOAD_SECS s (the load's capture client), while the user drives
# wobbly on DP-4 and expo on HDMI-A-2; load.log keeps the start, the end and the captures.
load_script() {
  local dir
  dir=$(printf %q "$1")
  cat <<EOF
# s8-load (scripts/tty-run.sh): grim captures DP-2 for $LOAD_SECS s.
log=$dir/load.log
echo "For $LOAD_SECS s from now: shake the foot on DP-4 (wobbly) and open and close expo (Super+E, Escape) with the pointer on HDMI-A-2, in turns; mpv plays fullscreen on DP-2 and grim captures it."
echo "\$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ) load start" >>"\$log"
end=\$((\$(date +%s) + $LOAD_SECS))
n=0
while [ "\$(date +%s)" -lt "\$end" ]; do
  grim -t ppm -o DP-2 - >/dev/null 2>>"\$log" && n=\$((n + 1))
  sleep $CAPTURE_EVERY
done
echo "\$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ) load end captures=\$n" >>"\$log"
echo "done: \$n captures of DP-2. Hands off; end with Mod+Shift+E pressed twice within 2 s"
EOF
}

# s8-lost's injections (m4-plan 7.1) of the run in directory $1: sh inject.sh [SECONDS]
# injects a GPU device loss SECONDS (0 by default) after it is typed, through the run's kokectl
# (first in PATH: kokectl debug gpu-lost, kept in kokectl.log), but only once kokewm logged the
# rebuild of each loss before (gpu recovered); Mod+Shift+L runs it with 0. Each step goes to
# lost.log, which the losses window shows; a refused or failed injection exits with 1.
inject_script() {
  local dir
  dir=$(printf %q "$1")
  cat <<EOF
# s8-lost's injections (scripts/tty-run.sh): sh inject.sh [SECONDS], one loss at a time.
dir=$dir
log=\$dir/lost.log
delay=\${1:-0}
note() { echo "\$(date -u +%H:%M:%S) \$*" | tee -a "\$log"; }
injected=\$(grep -c ' injected\$' "\$log" 2>/dev/null)
rebuilt=\$(grep -c ' gpu recovered n=' "\$dir/kokewm.log" 2>/dev/null)
n=\$((\${injected:-0} + 1))
if [ "\${injected:-0}" -gt "\${rebuilt:-0}" ]; then
  note "loss \$n: the loss before is not rebuilt yet; try again in a few seconds"
  exit 1
fi
if [ "\$delay" -gt 0 ]; then
  note "loss \$n in \$delay s"
  sleep "\$delay"
fi
if kokectl debug gpu-lost >/dev/null 2>&1; then
  note "loss \$n injected"
else
  note "loss \$n: kokectl debug gpu-lost failed"
  exit 1
fi
EOF
}

# The helper of an S9 run in directory $1 (m5a-s9 2; its s9.sh): sh s9.sh STEP takes one step
# of the run's row, through the run's kokectl (first in PATH, kept in kokectl.log), and keeps
# it with the time (UTC, as kokewm.log has it) in marks.log, which the marks window shows and
# the report cuts the frames by: a step that lasts marks its start and its end. A loss is
# injected only once kokewm logged the rebuild of the one before (`gpu recovered n=N`); one
# kokectl did not inject (`lost N failed`) may be tried again.
s9_helper() {
  local dir
  dir=$(printf %q "$1")
  cat <<EOF
# S9's helper (scripts/tty-run.sh): sh s9.sh STEP, each step kept with the time in marks.log.
#   census                  kokeWM's census
#   frames                  kokeWM's frame times, with the planes each frame took
#   capture [cursor]        grim captures DP-2 $CAPTURE_SECS times, once a second (cursor: with it),
#                           each shot marked
#   video                   mpv plays a 60 fps test pattern fullscreen for 60 s
#   still                   10 s of a still screen with the pointer kept moving, from 5 s on
#   hdr, sdr                DP-2 to HDR, and back to SDR
#   lock                    swaylock in 5 s; unlock it
#   dpms                    every monitor off for 5 s, in 5 s
#   output-off              DP-4 off for 5 s by kokectl, in place of its cable
#   unplug                  pull DP-4's cable, plug it back after 5 s, then press Enter
#   notify                  a notification
#   config                  kokectl output test of the configuration
#   lost [dpms]             a GPU device loss (dpms: DP-4 off during it), once the one before
#                           is rebuilt
#   sched [WARMUP SECTION]  the scheduler's A/B: the prediction on and off in turns
dir=$dir
marks=\$dir/marks.log
mark() { echo "\$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ) \$*" >>"\$marks"; echo "\$*"; }
count() { for n in 5 4 3 2 1; do echo "\$n"; sleep 1; done; }
frames() { kokectl debug frames >/dev/null; }
rebuilt() { c=\$(grep -c ' gpu recovered n=' "\$dir/kokewm.log" 2>/dev/null); echo "\${c:-0}"; }
case \${1:-} in
  census) kokectl debug census >/dev/null && mark census ;;
  frames) kokectl debug frames ;;
  capture)
    name=capture flag=
    if [ "\${2:-}" = cursor ]; then name=capture-cursor flag=-c; fi
    mark "\$name start"
    n=0
    for i in \$(seq $CAPTURE_SECS); do
      mark "\$name-shot start"
      if grim \$flag -o DP-2 "\$dir/\$name.png"; then
        n=\$((n + 1))
        mark "\$name-shot end ok \$i"
      else
        mark "\$name-shot end failed \$i"
      fi
      sleep 1
    done
    mark "\$name end captures=\$n sha256=\$(sha256sum <"\$dir/\$name.png" 2>/dev/null | cut -d' ' -f1)"
    frames ;;
  video)
    mark "video start"
    mpv --no-config --fs --length=60 'av://lavfi:testsrc2=size=1920x1080:rate=60'
    mark "video end"
    frames ;;
  still)
    echo "start moving the pointer over DP-2 now and keep moving it, in circles, until it says stop; touch nothing else"
    count
    mark "still start"
    sleep 10
    mark "still end"
    echo "stop moving the pointer"
    frames ;;
  hdr) kokectl output DP-2 hdr on && mark "hdr start" ;;
  sdr)
    kokectl output DP-2 hdr off && mark "hdr end"
    frames ;;
  lock)
    echo "swaylock in 5 s; unlock it"
    count
    mark "lock start"
    swaylock
    mark "lock end"
    frames ;;
  dpms)
    echo "every monitor goes off in 5 s, for 5 s"
    count
    mark "dpms start"
    kokectl output '*' power off
    sleep 5
    kokectl output '*' power on
    mark "dpms end"
    frames ;;
  output-off)
    mark "output-off start"
    kokectl output DP-4 power off
    sleep 5
    kokectl output DP-4 power on
    mark "output-off end"
    frames ;;
  unplug)
    mark "unplug start"
    echo "pull DP-4's cable now, plug it back after 5 s, then press Enter"
    read -r _
    mark "unplug end"
    frames ;;
  notify) notify-send S9 'a notification' && mark notify ;;
  config)
    mark "config start"
    kokectl output test
    mark "config end" ;;
  lost)
    n=\$((\$(rebuilt) + 1))
    last=\$(grep " lost \$n " "\$marks" 2>/dev/null | tail -n 1)
    if [ -n "\$last" ] && [ "\${last##* }" != failed ]; then
      echo "loss \$n: the one before is not rebuilt yet; try again in a few seconds"
      exit 1
    fi
    if [ "\${2:-}" = dpms ]; then
      kokectl output DP-4 power off
      sleep 2
    fi
    mark "lost \$n start"
    status=0
    if kokectl debug gpu-lost >/dev/null; then
      i=0
      while [ "\$(rebuilt)" -lt "\$n" ]; do
        i=\$((i + 1))
        if [ "\$i" -gt 600 ]; then
          mark "lost \$n not rebuilt"
          status=1
          break
        fi
        sleep 0.1
      done
      [ "\$status" != 0 ] || mark "lost \$n end"
    else
      mark "lost \$n failed"
      status=1
    fi
    if [ "\${2:-}" = dpms ]; then kokectl output DP-4 power on; fi
    exit "\$status" ;;
  sched)
    mark "sched warm-up"
    sleep "\${2:-$SCHED_WARMUP}"
    for setting in on off on off on off on off; do
      if kokectl debug scheduler predictive "\$setting" >/dev/null; then
        mark "sched \$setting"
      else
        mark "sched \$setting refused"
      fi
      sleep "\${3:-$SCHED_SECTION}"
    done
    mark "sched end"
    echo "done: end with Mod+Shift+E pressed twice within 2 s" ;;
  *)
    sed -n '2,16p' "\$0"
    exit 2 ;;
esac
EOF
}

# The test patterns S10 plays (m5b-s10 3): the main checkout's target/m5b/media/ (outside git).
s10_media() {
  echo "${media_dir:-$(main_target)/$S10_MEDIA}"
}

# The helper of an S10 run in directory $1 (m5b-s10 2; its s10.sh): sh s10.sh STEP takes one
# step of the run's row through the run's kokectl, each kept with the time (UTC, as
# kokewm.log has it) in marks.log, as S9's helper does. It plays the test patterns of the main
# checkout's target/m5b/media/ (`<name>-3840x2160.mkv`), each mpv with its log in the run's
# directory (mpv-<name>.log, yuv-<name>.log: its decoder and its formats). A loss is injected
# only once kokewm logged the rebuild of the one before and S10_LOSS_SPACING s after it.
s10_helper() {
  local dir media wsi
  dir=$(printf %q "$1")
  media=$(printf %q "$(s10_media)")
  wsi=$(printf %q "$PWD/$S10_WSI_CLIENT")
  cat <<EOF
# S10's helper (scripts/tty-run.sh): sh s10.sh STEP, each step kept with the time in marks.log.
#   mark WORDS              a mark (s10-sdr's v-a, v-b, v-c, v-d; s10-path's cursor, drag)
#   census                  kokeWM's census
#   frames                  kokeWM's frame times, with the planes each frame took
#   play NAME [fs|pause]    mpv (gpu-next, the colorspace hint) plays the pattern NAME; 5 s in,
#                           kokeWM's surfaces are asked (kokectl debug surfaces)
#   yuv NAME                mpv (dmabuf-wayland, VA-API) plays the pattern NAME; the same
#   surfaces                kokeWM's surfaces with their color (kokectl debug surfaces)
#   shot NAME               grim captures DP-2 once into shot-NAME.png, with kokectl debug capture
#   capture                 grim captures DP-2 ten times, once a second, each shot marked
#   hdr on|off|toggle       DP-2's HDR
#   wsi hdr10|scrgb         the WSI test client (E1) with that swapchain for 30 s, drawing its
#                           known pattern, its output in wsi-*.log
#   dpms                    every monitor off for 5 s, in 5 s
#   unplug                  pull DP-4's cable, plug it back after 5 s, then press Enter
#   lost [dpms|switch]      a GPU device loss (dpms: every monitor off during it; switch: during
#                           an HDR toggle), once the one before is rebuilt, $S10_LOSS_SPACING s after it
dir=$dir
media=$media
marks=\$dir/marks.log
mark() { echo "\$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ) \$*" >>"\$marks"; echo "\$*"; }
count() { for n in 5 4 3 2 1; do echo "\$n"; sleep 1; done; }
frames() { kokectl debug frames >/dev/null; }
surfaces_soon() { (sleep 5 && kokectl debug surfaces >/dev/null) & }
rebuilt() { c=\$(grep -c ' gpu recovered n=' "\$dir/kokewm.log" 2>/dev/null); echo "\${c:-0}"; }
pattern() { echo "\$media/\$1-$S10_SIZE.mkv"; }
case \${1:-} in
  mark) shift; mark "\$*" ;;
  census) kokectl debug census >/dev/null && mark census ;;
  frames) kokectl debug frames ;;
  surfaces) kokectl debug surfaces && mark surfaces ;;
  play)
    file=\$(pattern "\${2:-}")
    [ -f "\$file" ] || { echo "no pattern \$file"; exit 1; }
    extra=
    case \${3:-} in
      fs) extra=--fs ;;
      pause) extra=--pause ;;
    esac
    mark "play \$2 start"
    surfaces_soon
    mpv --no-config --vo=gpu-next --target-colorspace-hint=yes --loop-file=inf --keep-open=yes \$extra --log-file="\$dir/mpv-\$2.log" "\$file"
    wait
    mark "play \$2 end" ;;
  yuv)
    file=\$(pattern "\${2:-}")
    [ -f "\$file" ] || { echo "no pattern \$file"; exit 1; }
    mark "yuv \$2 start"
    surfaces_soon
    mpv --no-config --vo=dmabuf-wayland --hwdec=vaapi --loop-file=inf --log-file="\$dir/yuv-\$2.log" "\$file"
    wait
    mark "yuv \$2 end" ;;
  shot)
    name=\${2:-shot}
    kokectl debug capture >/dev/null
    mark "shot \$name start"
    if grim -o DP-2 "\$dir/shot-\$name.png"; then
      mark "shot \$name end ok sha256=\$(sha256sum <"\$dir/shot-\$name.png" | cut -d' ' -f1)"
    else
      mark "shot \$name end failed"
    fi
    kokectl debug capture >/dev/null
    frames ;;
  capture)
    mark "capture start"
    n=0
    for i in 1 2 3 4 5 6 7 8 9 10; do
      mark "capture-shot start"
      if grim -o DP-2 "\$dir/capture.png"; then
        n=\$((n + 1))
        mark "capture-shot end ok \$i"
      else
        mark "capture-shot end failed \$i"
      fi
      sleep 1
    done
    mark "capture end captures=\$n"
    frames ;;
  hdr)
    case \${2:-} in
      on | off | toggle) ;;
      *) echo "sh s10.sh hdr on|off|toggle"; exit 2 ;;
    esac
    mark "hdr \$2 start"
    kokectl output DP-2 hdr "\$2"
    status=\$?
    mark "hdr \$2 end exit=\$status"
    frames
    exit "\$status" ;;
  wsi)
    case \${2:-} in
      hdr10) format=A2B10G10R10_UNORM_PACK32 space=HDR10_ST2084_EXT pattern=hdr10 ;;
      scrgb) format=R16G16B16A16_SFLOAT space=EXTENDED_SRGB_LINEAR_EXT pattern=linear-half-float ;;
      *) echo "sh s10.sh wsi hdr10|scrgb"; exit 2 ;;
    esac
    [ -s "\$dir/vulkaninfo.txt" ] || vulkaninfo --summary >"\$dir/vulkaninfo.txt" 2>&1
    mark "wsi \$2 start"
    sleep 30 | $wsi --format "\$format" --color-space "\$space" --extent $S10_WSI_EXTENT --pattern "\$pattern" --frames 1800 >"\$dir/wsi-\$2.log" 2>&1
    status=\$?
    mark "wsi \$2 end exit=\$status"
    frames ;;
  dpms)
    echo "every monitor goes off in 5 s, for 5 s"
    count
    mark "dpms start"
    kokectl output '*' power off
    sleep 5
    kokectl output '*' power on
    mark "dpms end"
    frames ;;
  unplug)
    mark "unplug start"
    echo "pull DP-4's cable now, plug it back after 5 s, then press Enter"
    read -r _
    mark "unplug end"
    frames ;;
  lost)
    n=\$((\$(rebuilt) + 1))
    last=\$(grep " lost \$n " "\$marks" 2>/dev/null | tail -n 1)
    if [ -n "\$last" ] && [ "\${last##* }" != failed ]; then
      echo "loss \$n: the one before is not rebuilt yet; try again in a few seconds"
      exit 1
    fi
    before=\$(grep -E ' lost [0-9]+ end\$' "\$marks" 2>/dev/null | tail -n 1 | cut -d' ' -f1)
    if [ -n "\$before" ]; then
      wait=\$(( $S10_LOSS_SPACING - (\$(date -u +%s) - \$(date -u -d "\$before" +%s)) ))
      if [ "\$wait" -gt 0 ]; then
        echo "loss \$n in \$wait s ($S10_LOSS_SPACING s after the one before)"
        sleep "\$wait"
      fi
    fi
    case \${2:-} in
      dpms)
        kokectl output '*' power off
        sleep 2 ;;
      switch)
        switches() { c=\$(grep -c ' color switch n=' "\$dir/kokewm.log" 2>/dev/null); echo "\${c:-0}"; }
        started=\$(switches)
        kokectl output DP-2 hdr toggle >/dev/null &
        deadline=\$((\$(date -u +%s) + 5))
        while [ "\$(switches)" -le "\$started" ]; do
          if [ "\$(date -u +%s)" -ge "\$deadline" ]; then
            echo "loss \$n: the HDR switch did not start in 5 s; no loss injected, try again"
            mark "lost \$n failed"
            wait
            exit 1
          fi
          sleep 0.01
        done ;;
    esac
    mark "lost \$n start\${2:+ \$2}"
    status=0
    if kokectl debug gpu-lost >/dev/null; then
      i=0
      while [ "\$(rebuilt)" -lt "\$n" ]; do
        i=\$((i + 1))
        if [ "\$i" -gt 600 ]; then
          mark "lost \$n not rebuilt"
          status=1
          break
        fi
        sleep 0.1
      done
      [ "\$status" != 0 ] || mark "lost \$n end"
    else
      mark "lost \$n failed"
      status=1
    fi
    [ "\${2:-}" != dpms ] || kokectl output '*' power on
    wait
    exit "\$status" ;;
  *)
    sed -n '2,17p' "\$0"
    exit 2 ;;
esac
EOF
}

# The helper of an S11 run in directory $1 (m6-s11 2; its s11.sh): sh s11.sh STEP takes one step
# of the run's row through the run's kokectl and S11's test client (the subject's examples/
# shell_client), each kept with the time (UTC, as kokewm.log has it) in marks.log, as S10's
# helper does. `watch` starts with kokeWM (its --run): the test client's watches of the four
# shell protocols and kokectl events, each into its record in the run's directory, until the
# run's limit or kokeWM's end. The records hold ids, output names, states and counts, never a
# title. A loss is injected only once kokewm logged the rebuild of the one before and
# S11_LOSS_SPACING s after it.
s11_helper() {
  local dir client kokectl home tree
  dir=$(printf %q "$1")
  client=$(printf %q "$PWD/$S11_SHELL_CLIENT")
  kokectl=$(printf %q "$PWD/$KOKECTL")
  home=$(printf %q "$(session_dir "$session")")
  tree=$(printf %q "$PWD")
  cat <<EOF
# S11's helper (scripts/tty-run.sh): sh s11.sh STEP, each step kept with the time in marks.log.
#   watch               (kokeWM starts it) the test client's watches and kokectl events
#   cursors             (kokeWM starts it) the test client's captures of the cursor as metadata
#                       on DP-2 and DP-4 (cursor-DP-2.jsonl, cursor-DP-4.jsonl), to the run's end
#   mark WORDS          a mark
#   waybar              waybar on the session's copy (waybar.log)
#   activate N          activates DP-4's workspace N $S11_ACTIVATE_AFTER s after it binds (lock meanwhile)
#   bundle              DP-4's and DP-2's second workspaces in one commit
#   policy NAME         the policy's source: glass, decoration, cursor (the samples), default
#   reload | hang | giveup   the policy saved again | its host stopped 5 s | killed 5 times
#   title               the translucent test window changes its title
#   titled N            (kokeWM starts it) test window N's title, changed at each title
#   still               5 s with hands off: the frames must stop
#   ui | effects | status    kokectl debug ui | effects status | output status, each kept
#   outputs before|after     outputs.toml's sha256 and kokectl output status
#   randr | refused | kanshi wlr-randr's steps | DP-2's fastest mode in HDR | kanshi once
#   power off|on | idle      DP-4 by the test client | swayidle and kokeWM's idle
#   churn               an unread subscriber, $S11_CHURN_COUNT windows mapped and unmapped, then it reads
#   panel | lock | dpms | unplug | lost | shot    wf-panel | swaylock | every monitor off 5 s |
#                       DP-4's cable | a GPU loss | grim of DP-2
#   census              kokeWM's census (s11-edges' last step; reload takes one before and after)
#   portal shot|pick NAME | obs-dir | grim | frames FILE   S11-2's portal (the test client waits
#                       on the bus for the answer; Ctrl+C stops it, a cancel), OBS and recording steps
#   hdr on|off          DP-2 in HDR or in SDR again, not saved (S11-2's pick on DP-2 in HDR)
dir=$dir
client=$client
kokectl_bin=$kokectl
session=$home
tree=$tree
limit=$limit
marks=\$dir/marks.log
mark() { echo "\$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ) \$*" >>"\$marks"; echo "\$*"; }
count() { for n in 5 4 3 2 1; do echo "\$n"; sleep 1; done; }
rebuilt() { c=\$(grep -c ' gpu recovered n=' "\$dir/kokewm.log" 2>/dev/null); echo "\${c:-0}"; }
host() { pgrep -P "\$(cat "\$dir/kokewm.pid")" -f 'Koke\.Policy\.Launcher\.dll' | head -n 1; }
case \${1:-} in
  watch)
    # Each watch's exit code goes to watch-NAME.exit: its shell waits through the SIGTERM of
    # kokeWM's exit (the trap holds it until the client, which ends on it, has exited).
    watched() {
      name=\$1
      shift
      (
        trap : TERM
        "\$client" "\$@" >"\$dir/watch-\$name.jsonl" 2>"\$dir/watch-\$name.err"
        echo "\$?" >"\$dir/watch-\$name.exit"
      ) &
    }
    watched toplevels foreign-toplevel watch --for "\$limit"
    watched workspaces workspace watch --for "\$limit"
    watched outputs output-management watch --for "\$limit"
    watched power output-power watch DP-4 --for "\$limit"
    "\$kokectl_bin" events >"\$dir/events.jsonl" 2>"\$dir/events.err" &
    wait ;;
  cursors)
    for output in DP-2 DP-4; do
      "\$client" cursor-capture "\$output" --for "\$limit" >"\$dir/cursor-\$output.jsonl" 2>"\$dir/cursor-\$output.err" &
    done
    wait ;;
  mark) shift; mark "\$*" ;;
  waybar)
    exec waybar -c "\$session/waybar/config" -s "\$session/waybar/style.css" >"\$dir/waybar.log" 2>&1 ;;
  activate)
    mark "activate \${2:-2} start"
    echo "lock now (Mod+Shift+Escape) and unlock after about $S11_UNLOCK_AFTER s (it commits after $S11_ACTIVATE_AFTER s)"
    "\$client" workspace activate --output DP-4 --group "\${2:-2}" --after $S11_ACTIVATE_AFTER >"\$dir/activate.jsonl" 2>"\$dir/activate.err"
    mark "activate \${2:-2} end exit=\$?" ;;
  bundle)
    mark "bundle start"
    "\$client" workspace activate --output DP-4 --group 2 --output DP-2 --group 2 --after 0 >"\$dir/bundle.jsonl" 2>"\$dir/bundle.err"
    mark "bundle end exit=\$?" ;;
  policy)
    source=\$session/config/policy
    kept=\$session/policy-default
    [ -d "\$kept" ] || { mkdir -p "\$kept" && cp -p "\$source"/*.cs "\$kept"/; }
    case \${2:-} in
      glass) sample=ui-decoration-glass ;;
      decoration) sample=ui-decoration ;;
      cursor) sample=ui-cursor ;;
      default) sample= ;;
      *) echo "sh s11.sh policy glass|decoration|cursor|default"; exit 2 ;;
    esac
    rm -f "\$source"/*.cs
    if [ -n "\$sample" ]; then
      cp "\$tree/policy/samples/\$sample"/*.cs "\$source"/
    else
      cp -p "\$kept"/*.cs "\$source"/
    fi
    mark "policy \$2"
    echo "the policy host builds and loads it (a few seconds)" ;;
  reload)
    kokectl debug census >/dev/null
    for file in "\$session"/config/policy/*.cs; do
      printf '// saved again by s11 at %s\n' "\$(date -u +%H:%M:%S)" >>"\$file"
      break
    done
    mark reload
    echo "the policy host builds and loads it; its census in 20 s"
    sleep 20
    kokectl debug census >/dev/null && mark "reload census" ;;
  census)
    kokectl debug census >/dev/null && mark census ;;
  hang)
    pid=\$(host)
    [ -n "\$pid" ] || { echo "no policy host runs"; exit 1; }
    mark "hang start"
    kill -STOP "\$pid"
    sleep 5
    kill -CONT "\$pid"
    mark "hang end" ;;
  giveup)
    mark "giveup start"
    last=
    for n in 1 2 3 4 5; do
      pid=
      for i in \$(seq 1 100); do
        pid=\$(host)
        [ -n "\$pid" ] && [ "\$pid" != "\$last" ] && break
        pid=
        sleep 0.1
      done
      [ -n "\$pid" ] || break
      kill -KILL "\$pid"
      last=\$pid
      mark "giveup kill \$n"
    done
    mark "giveup end" ;;
  title)
    : >"\$dir/title-now"
    mark title ;;
  titled)
    n=\${2:-1}
    i=0
    while sleep 0.5; do
      [ -e "\$dir/title-now" ] || continue
      rm -f "\$dir/title-now"
      i=\$((i + 1))
      printf '\033]2;$S11_TITLE-%s changed %s\007' "\$n" "\$i"
    done ;;
  still)
    echo "hands off the keyboard and the mouse for 5 s"
    mark "still start"
    sleep 5
    mark "still end" ;;
  ui)
    kokectl debug ui >>"\$dir/ui.txt" && mark ui ;;
  effects)
    kokectl effects status >>"\$dir/effects.txt" && mark effects ;;
  status)
    kokectl output status && mark status ;;
  outputs)
    case \${2:-} in
      before | after) ;;
      *) echo "sh s11.sh outputs before|after"; exit 2 ;;
    esac
    {
      echo "outputs.toml sha256: \$(sha256sum <"\$session/config/outputs.toml" | cut -d' ' -f1)"
      kokectl output status
    } >"\$dir/outputs-\$2.txt"
    mark "outputs \$2" ;;
  randr)
    mark "randr list"
    wlr-randr
    echo "now, one at a time: wlr-randr --output DP-4 --scale 1.25; --pos 4480,0; --mode 1920x1080@60Hz;"
    echo "then: sh s11.sh mark dryrun, and wlr-randr --output DP-4 --scale 1.5 --dryrun (nothing changes)" ;;
  refused)
    mode=\$(wlr-randr --json | jq -r '.[] | select(.name == "DP-2") | .modes | max_by(.refresh) | "\(.width)x\(.height)@\(.refresh)Hz"')
    mark "refused \$mode start"
    wlr-randr --output DP-2 --mode "\$mode"
    mark "refused end exit=\$?" ;;
  kanshi)
    mark "kanshi start"
    timeout 15 kanshi -c "\$dir/kanshi.conf" >"\$dir/kanshi.log" 2>&1
    mark "kanshi end" ;;
  power)
    case \${2:-} in
      on | off) ;;
      *) echo "sh s11.sh power on|off"; exit 2 ;;
    esac
    mark "power \$2 start"
    "\$client" output-power "\$2" DP-4 >"\$dir/power-\$2.jsonl" 2>"\$dir/power-\$2.err"
    mark "power \$2 end exit=\$?" ;;
  idle)
    mark "idle start"
    echo "hands off: DP-4 goes off in $S11_IDLE_AFTER s (swayidle), every monitor in $S11_DPMS_TIMEOUT s (kokeWM); then press a key"
    timeout 300 swayidle -w timeout $S11_IDLE_AFTER "\$client output-power off DP-4 >>\$dir/idle.jsonl" resume "\$client output-power on DP-4 >>\$dir/idle.jsonl" >"\$dir/swayidle.log" 2>&1
    mark "idle end" ;;
  churn)
    mark "churn start"
    rm -f "\$dir/read-now"
    "\$client" ipc-subscriber --no-read-until "\$dir/read-now" --for 600 >"\$dir/subscriber.jsonl" 2>"\$dir/subscriber.err" &
    sleep 2
    "\$client" toplevel-churn --count $S11_CHURN_COUNT >"\$dir/churn.jsonl" 2>"\$dir/churn.err"
    mark "churn mapped exit=\$?"
    : >"\$dir/read-now"
    sleep 10
    mark "churn end" ;;
  panel)
    if command -v wf-panel >/dev/null; then
      mark "panel start"
      wf-panel >"\$dir/wf-panel.log" 2>&1
      mark "panel end exit=\$?"
    else
      mark "panel not installed: NOT_RUN"
    fi ;;
  lock)
    echo "swaylock in 5 s; unlock it"
    count
    mark "lock start"
    swaylock
    mark "lock end exit=\$?" ;;
  dpms)
    echo "every monitor goes off in 5 s, for 5 s"
    count
    mark "dpms start"
    kokectl output '*' power off
    sleep 5
    kokectl output '*' power on
    mark "dpms end" ;;
  unplug)
    mark "unplug start"
    echo "pull DP-4's cable now, plug it back after 5 s, then press Enter"
    read -r _
    mark "unplug end" ;;
  lost)
    n=\$((\$(rebuilt) + 1))
    before=\$(grep -E ' lost [0-9]+ end\$' "\$marks" 2>/dev/null | tail -n 1 | cut -d' ' -f1)
    if [ -n "\$before" ]; then
      wait=\$(( $S11_LOSS_SPACING - (\$(date -u +%s) - \$(date -u -d "\$before" +%s)) ))
      if [ "\$wait" -gt 0 ]; then
        echo "loss \$n in \$wait s ($S11_LOSS_SPACING s after the one before)"
        sleep "\$wait"
      fi
    fi
    mark "lost \$n start"
    if kokectl debug gpu-lost >/dev/null; then
      i=0
      while [ "\$(rebuilt)" -lt "\$n" ]; do
        i=\$((i + 1))
        [ "\$i" -le 600 ] || { mark "lost \$n not rebuilt"; exit 1; }
        sleep 0.1
      done
      mark "lost \$n end"
    else
      mark "lost \$n failed"
      exit 1
    fi ;;
  shot)
    mark "shot start"
    grim -o DP-2 "\$dir/shot.png"
    mark "shot end exit=\$?" ;;
  portal)
    case \${2:-} in
      shot) call=screenshot ;;
      pick) call=pick-color ;;
      *) echo "sh s11.sh portal shot|pick NAME"; exit 2 ;;
    esac
    name=\${3:-\$2}
    mark "portal \$name start"
    trap 'echo "the call was stopped"' INT
    "\$client" portal "\$call" --for 120 >"\$dir/portal-\$name.jsonl" 2>"\$dir/portal-\$name.err"
    rc=\$?
    trap - INT
    mark "portal \$name end exit=\$rc" ;;
  hdr)
    case \${2:-} in
      on | off) ;;
      *) echo "sh s11.sh hdr on|off"; exit 2 ;;
    esac
    mark "hdr \$2 start"
    kokectl output DP-2 hdr "\$2"
    mark "hdr \$2 end exit=\$?" ;;
  obs-dir)
    echo "record into \$dir (OBS: Settings, Output, Recording Path)" ;;
  grim)
    mark "grim start"
    grim "\$dir/grim.png"
    mark "grim end exit=\$?" ;;
  frames)
    [ -f "\${2:-}" ] || { echo "sh s11.sh frames RECORDING"; exit 2; }
    mark "frames start"
    ffmpeg -v error -i "\$2" -vf 'fps=2,crop=96:96:iw-96:0' -f rawvideo -pix_fmt rgb24 - |
      python3 -I -c 'import sys
d = sys.stdin.buffer.read()
px = [d[i:i + 3] for i in range(0, len(d) - 2, 3)]
red = sum(1 for p in px if p[0] > 180 and p[1] < 80 and p[2] < 80)
print("frames", len(px) // (96 * 96), "indicator_pixels", red)' >"\$dir/indicator-frames.txt"
    mark "frames end \$(cat "\$dir/indicator-frames.txt")" ;;
  *)
    sed '/^dir=/,\$d' "\$0"
    exit 2 ;;
esac
EOF
}

# The kanshi configuration of s11-outputs (m6-s11 2): one profile of the three monitors as the
# session's outputs.toml lays them out, DP-4 at another scale, which kanshi applies once.
s11_kanshi_config() {
  cat <<'EOF'
profile s11 {
  output HDMI-A-2 mode 1920x1080@60Hz position 0,360 scale 1
  output DP-2 position 1920,0 scale 1.5
  output DP-4 mode 1920x1080@60Hz position 4480,360 scale 1.25
}
EOF
}

# What to do after S9a's probe run in directory $2 ended with exit code $1 (the probe's: 0
# its pass line passed, 3 it ran to the end below it, 4 it stopped early, 1 it ended before it
# took the seat, with its reason on stderr; timeout gives 124 after its TERM and 137 after its
# KILL), as target/m5a/s9a/procedure.md 5 says (cp-m5a-4-review G4-3). The summary's evidence
# of the restore comes before the exit code (cp-m5a-2-review B4-1): RESTORE FAILED or
# RESTORE UNVERIFIED, the pass line's "restored Pass", or the session line's "restore skipped
# (stopped before any change: ..." (the probe's report.rs). It goes on after a probe that put
# DP-2 back and ended by itself at the end (0 or 3), one that stopped by itself before any
# change (4), and one that ended before it took the seat (1 without a summary, unless an
# earlier probe still runs); otherwise it says stop and fails, and the caller stops S9a.
k0_next_step() {
  local rc=$1 dir=$2 summary=$2/k0/summary.txt pass
  local back="Ctrl+Alt+F${desktop_vt:-<W>} (the desktop modesets it again)"
  pass=$(grep '^K0 pass line: ' "$summary" 2>/dev/null | tail -n 1)
  if [[ -z $pass ]]; then
    echo "the probe left no summary.txt or no pass line in it (k0/summary.txt; exit code $rc)"
    if ((rc == 1)) && grep -q ' is still running' "$dir/stderr.log" 2>/dev/null; then
      echo "next: stop: a probe started before is still running (stderr.log); stop it by the PID line of the ways out from the desktop, $back; tell the agent"
      return 1
    fi
    if ((rc == 1)) && grep -q '^kms-probe: ' "$dir/stderr.log" 2>/dev/null; then
      echo "next: it ended before it took the seat and changed nothing (stderr.log says why); tell the agent, then go on"
      return 0
    fi
    echo "next: stop: nothing shows DP-2 was put back or never touched; if DP-2 looks wrong, $back; tell the agent"
    return 1
  fi
  echo "$pass (exit code $rc)"
  if grep -q -E '^RESTORE (FAILED|UNVERIFIED)' "$summary"; then
    echo "next: stop: the probe could not show DP-2 was put back (k0/summary.txt); $back; tell the agent"
    return 1
  fi
  if [[ $pass == *', restored Pass,'* ]]; then
    case $rc in
      0) echo "next: go on" ;;
      3) echo "next: it ran to the end below its pass line; tell the agent, then go on" ;;
      *)
        echo "next: stop: it was ended or stopped early (exit code $rc) after it changed DP-2 and put it back; $back; tell the agent"
        return 1 ;;
    esac
  elif ((rc == 4)) && grep -q -E '^session: .*, restore skipped \(stopped before any change:' "$summary"; then
    echo "next: it stopped before any change and touched nothing; tell the agent, then go on"
  else
    echo "next: stop: the summary shows DP-2 neither put back by a probe that ended by itself nor untouched (exit code $rc); if DP-2 looks wrong, $back; tell the agent"
    return 1
  fi
}

# The desktop's fingerprint (scripts/desktop-fingerprint.sh) at the first S9 run of the
# session in directory $1, kept there (fingerprint-before.txt; m5a-plan 7.2 s9-hygiene).
s9_fingerprint_start() {
  local home=$1
  [[ ! -s $home/fingerprint-before.txt ]] || return 0
  scripts/desktop-fingerprint.sh >"$home/fingerprint-before.txt.part" 2>"$home/fingerprint-before.err" &&
    mv "$home/fingerprint-before.txt.part" "$home/fingerprint-before.txt"
}

# Why the run in directory $2 of the session whose directory is $1 cannot start (nothing if
# it can): its files cannot be prepared, the subject refuses the session's configuration, the
# run's artifacts cannot be recorded, or, for S9, the desktop's fingerprint at the session's
# first run cannot be taken (m5a-plan 7.2 s9-hygiene; without it a later run's would be the
# start, and s9-hygiene would miss what the first run changed: cp-m5a-2-review B4-4).
session_run_problem() {
  local home=$1 dir=$2 problem
  if ! problem=$(prepare_run "$home" "$PWD/$dir" 2>&1); then
    echo "the run's files cannot be prepared ($home, $dir)${problem:+: $problem}"
  elif ! cp "$home"/config/*.toml "$dir/" ||
    ! "$SUBJECT" --check-config --config-dir "$home/config" </dev/null \
      >"$dir/check-config.txt" 2>&1; then
    echo "the subject refuses the session's configuration (see $dir/check-config.txt)"
  elif [[ -n $s8 ]] && ! write_artifacts "$dir" "$home/config"; then
    echo "the run's artifacts cannot be recorded ($dir/artifacts.txt)"
  elif $s9 && ! write_artifacts "$dir" "$home/config" s9; then
    echo "the run's artifacts cannot be recorded ($dir/artifacts.txt)"
  elif ${s10:-false} && ! write_artifacts "$dir" "$home/config" s10; then
    echo "the run's artifacts cannot be recorded ($dir/artifacts.txt)"
  elif ${s11:-false} && ! problem=$(s11_waybar_unchanged "$home"); then
    echo "your waybar config changed since the session's copy was made: start a new session ($problem)"
  elif ${s11:-false} && ! write_artifacts "$dir" "$home/config" s11; then
    echo "the run's artifacts cannot be recorded ($dir/artifacts.txt)"
  elif ${accept:-false} && ! write_artifacts "$dir" "$home/config" accept; then
    echo "the run's artifacts cannot be recorded ($dir/artifacts.txt)"
  elif { $s9 || ${s10:-false} || { ${s11:-false} && ! $real; }; } && ! s9_fingerprint_start "$home"; then
    local first=S9
    [[ ${s10:-false} != true ]] || first=S10
    [[ ${s11:-false} != true ]] || first=S11
    echo "cannot record the desktop fingerprint before the first $first run ($home/fingerprint-before.err)"
  else
    return 0
  fi
  return 1
}

# Why the run of kokewm without a session in directory $1 (an absolute path) cannot start
# (nothing if it can): its copy of the user's configuration cannot be made, or the subject
# refuses the copy.
sessionless_run_problem() {
  local dir=$1 problem
  if ! problem=$(copy_config_for_run "$dir" 2>&1); then
    echo "the run's copy of your configuration cannot be made ($(user_config_dir) into $dir/config)${problem:+: $problem}"
  elif ! "$SUBJECT" --check-config --config-dir "$dir/config" </dev/null \
    >"$dir/check-config.txt" 2>&1; then
    echo "the subject refuses the run's copy of your configuration (see $dir/check-config.txt)"
  else
    return 0
  fi
  return 1
}

# The desktop's fingerprint compared with the session's start in directory $1, after
# s9-hygiene in directory $2: its fingerprint.txt says unchanged, or what changed (or why it
# could not be compared), which the report fails on.
s9_fingerprint_compare() {
  local home=$1 dir=$2 said status=0
  if [[ ! -s $home/fingerprint-before.txt ]]; then
    echo "not compared: no fingerprint of the session's start ($home/fingerprint-before.txt)" >"$dir/fingerprint.txt"
    return
  fi
  said=$(scripts/desktop-fingerprint.sh --compare "$home/fingerprint-before.txt" 2>&1) || status=$?
  if ((status == 0)); then
    echo unchanged
  else
    echo "changed (exit $status)"
    printf '%s\n' "$said"
  fi >"$dir/fingerprint.txt"
}

# The sha256 of the directory $1 as it is: of each file's path (from $1) and contents, in
# the order of their paths. A run's configuration directory as it starts (m4-plan 7.0). Fails
# when a file or directory cannot be read: no digest of part of it (CP-M4-R1 S4-4).
config_digest() {
  local sums
  sums=$(cd "$1" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum) ||
    return 1
  { [[ -z $sums ]] || printf '%s\n' "$sums"; } | sha256sum | cut -d' ' -f1
}

# What an S8 run in directory $1 runs (m4-plan 7.0), with the configuration directory $2, in
# its artifacts.txt: the build ID (tree_id) with its commit and kokewm's sha256, the
# configuration's sha256 (config_digest), the staged host's build and the SDK API its skel
# is written against (KokeSdkApi, skel.toml's sdk_api). tty_report makes its first line of
# them, with the contract's tier the host said hello in. The commit and the configuration's
# sha256 are taken first and must have their form, or nothing is written; the record appears
# whole (CP-M4-R1 S4-4). A missing subject, host or skel is written as none, which the report
# fails on. An S9 run's ($3 is s9; m5a-plan 7.0, m5a-s9 1.3) adds kokectl's sha256 and
# Smithay's pinned rev (the workspace's Cargo.toml) with the sha256 of kokeWM's patch of it; an
# S10 run's ($3 is s10; m5b-plan 7.0, m5b-s10 1.4) adds to those the staged policy host's
# sha256, the held packages' (their copy in packages.txt) and the test patterns' manifest's; an
# S11 run's ($3 is s11; m6-plan 7.0, m6-s11 1.4) adds to S9's the staged policy host's sha256,
# S11's held packages' and the waybar copy's config and style; an acceptance run's ($3 is accept;
# judgment-log 89) adds to S9's the staged policy host's sha256 and the acceptance's held
# packages' (accept_artifacts).
write_artifacts() {
  local dir=$1 config=$2 extra=${3:-} commit config_sha subject host sdk
  commit=$(git --no-optional-locks rev-parse HEAD) || return 1
  config_sha=$(config_digest "$config") || return 1
  [[ $commit =~ ^[0-9a-f]{40}([0-9a-f]{24})?$ && $config_sha =~ ^[0-9a-f]{64}$ ]] || return 1
  subject=$(sha256sum <"$SUBJECT" 2>/dev/null | cut -d' ' -f1)
  host=$(cat "$STAGE_LIB/policy/BUILD" 2>/dev/null)
  sdk=$(sed -n -E 's/^sdk_api *= *([0-9]+).*/\1/p' "$STAGE_DATA/skel/skel.toml" 2>/dev/null)
  {
    echo "build: $tree_id"
    echo "commit: $commit"
    echo "kokewm sha256: ${subject:-none}"
    echo "config sha256: $config_sha"
    echo "host build: ${host:-none}"
    echo "KokeSdkApi: ${sdk:-none}"
    [[ $extra != s9 && $extra != s10 && $extra != s11 && $extra != accept ]] || s9_artifacts
    [[ $extra != s10 ]] || s10_artifacts "$dir"
    [[ $extra != s11 ]] || s11_artifacts "$dir" "$(dirname "$config")"
    [[ $extra != accept ]] || accept_artifacts "$dir"
  } >"$dir/artifacts.txt.part" && mv "$dir/artifacts.txt.part" "$dir/artifacts.txt"
}

# S9's lines of artifacts.txt beyond S8's (m5a-s9 1.3): kokectl's sha256, and Smithay's rev
# with the sha256 of kokeWM's patch (none for what cannot be read).
s9_artifacts() {
  local kokectl rev patch
  kokectl=$({ sha256sum <"$KOKECTL"; } 2>/dev/null | cut -d' ' -f1)
  rev=$(sed -n -E 's/^smithay = \{ git = "[^"]*", rev = "([0-9a-f]{40})".*/\1/p' Cargo.toml 2>/dev/null)
  patch=$({ sha256sum <third_party/smithay/kokewm.patch; } 2>/dev/null | cut -d' ' -f1)
  echo "kokectl sha256: ${kokectl:-none}"
  echo "smithay: ${rev:-none} patch sha256 ${patch:-none}"
}

# S10's lines of artifacts.txt beyond S9's (m5b-s10 1.4) for the run in directory $1: the staged
# policy host's sha256 (of its directory, config_digest), the held packages' (s10_packages, kept
# as packages.txt) and the test patterns' manifest's (none for what cannot be read).
s10_artifacts() {
  local dir=$1 policy packages patterns
  policy=$(config_digest "$STAGE_LIB/policy" 2>/dev/null)
  s10_packages >"$dir/packages.txt" && packages=$(sha256sum <"$dir/packages.txt" | cut -d' ' -f1)
  patterns=$({ sha256sum <"$(s10_media)/manifest-$S10_SIZE.json"; } 2>/dev/null | cut -d' ' -f1)
  echo "policy sha256: ${policy:-none}"
  echo "packages sha256: ${packages:-none}"
  echo "patterns sha256: ${patterns:-none}"
}

# S11's lines of artifacts.txt beyond S9's (m6-plan 7.0; m6-s11 1.4) for the run in directory
# $1 of the session in directory $2: the staged policy host's sha256, the held packages' (S11's,
# kept as packages.txt) and the waybar copy's config and style (none for what cannot be read).
s11_artifacts() {
  local dir=$1 home=$2 policy packages config style
  policy=$(config_digest "$STAGE_LIB/policy" 2>/dev/null)
  s11_packages >"$dir/packages.txt" && packages=$(sha256sum <"$dir/packages.txt" | cut -d' ' -f1)
  config=$({ sha256sum <"$home/waybar/config"; } 2>/dev/null | cut -d' ' -f1)
  style=$({ sha256sum <"$home/waybar/style.css"; } 2>/dev/null | cut -d' ' -f1)
  echo "policy sha256: ${policy:-none}"
  echo "packages sha256: ${packages:-none}"
  echo "waybar config sha256: ${config:-none}"
  echo "waybar style sha256: ${style:-none}"
}

# The acceptance's lines of artifacts.txt beyond S9's (judgment-log 89) for the run in directory
# $1: the staged policy host's sha256 and the held packages' (accept_packages, kept as
# packages.txt; none for what cannot be read).
accept_artifacts() {
  local dir=$1 policy packages
  policy=$(config_digest "$STAGE_LIB/policy" 2>/dev/null)
  accept_packages >"$dir/packages.txt" && packages=$(sha256sum <"$dir/packages.txt" | cut -d' ' -f1)
  echo "policy sha256: ${policy:-none}"
  echo "packages sha256: ${packages:-none}"
}

# What S9a's probe run in directory $1 runs (m5a-plan 7.1), in its artifacts.txt: the build ID
# of the tree it was started from, the K0 probe's sha256 and the one recorded beside it.
write_probe_artifacts() {
  local dir=$1 probe sha recorded
  probe=$(k0_probe)
  sha=$({ sha256sum <"$probe"; } 2>/dev/null | cut -d' ' -f1)
  recorded=$(cut -d' ' -f1 "$probe.sha256" 2>/dev/null)
  {
    echo "build: $tree_id"
    echo "probe sha256: ${sha:-none}"
    echo "probe recorded sha256: ${recorded:-none}"
  } >"$dir/artifacts.txt.part" && mv "$dir/artifacts.txt.part" "$dir/artifacts.txt"
}

# The kokectl of an S6 run in directory $1 (its bin/kokectl, first in its clients' PATH): the
# subject's ($2, or the tree's), each command with its exit code and answer kept in the
# run's kokectl.log, as tty_report reads it: `<time> exit=<code> kokectl <args>`, then each
# line of the answer after `  | `.
kokectl_wrapper() {
  local log subject
  log=$(printf %q "$1/kokectl.log")
  subject=$(printf %q "${2:-$PWD/$KOKECTL}")
  cat <<EOF
#!/bin/sh
# kokectl for a run of scripts/tty-run.sh: the subject's, each command with its exit code and
# its answer kept in kokectl.log.
answer=\$($subject "\$@" 2>&1)
status=\$?
[ -z "\$answer" ] || printf '%s\n' "\$answer"
{
  printf '%s exit=%s kokectl' "\$(date -u +%Y-%m-%dT%H:%M:%S.%6NZ)" "\$status"
  printf ' %s' "\$@"
  printf '\n'
  [ -z "\$answer" ] || printf '%s\n' "\$answer" | sed 's/^/  | /'
} >>$log
exit "\$status"
EOF
}

# s6-dpms's script, which the user runs in the run's foot (plan 7.5): every monitor powered
# off for 5 s and on again, ten times, then DP-2 alone ten times, 10 s apart.
dpms_script() {
  cat <<'EOF'
# s6-dpms (scripts/tty-run.sh). Hands off the mouse and keyboard while it runs: input powers
# the monitors on.
sleep 3
for n in 1 2 3 4 5 6 7 8 9 10; do
  echo "every monitor off and on: $n of 10"
  kokectl output '*' power off || exit 1
  sleep 5
  kokectl output '*' power on || exit 1
  sleep 10
done
for n in 1 2 3 4 5 6 7 8 9 10; do
  echo "DP-2 off and on: $n of 10"
  kokectl output DP-2 power off || exit 1
  sleep 5
  kokectl output DP-2 power on || exit 1
  sleep 10
done
echo "done: end the run with Mod+Shift+E twice"
EOF
}

# s6-scale's script, which the user runs in the run's foot (plan 7.5): kokeWM's census, DP-2's
# scale over 1 to 2 four times and back to 1.5, DP-4's once and back to 1, and the census
# again, beside the script (census-before.txt, census-after.txt).
scale_script() {
  cat <<'EOF'
# s6-scale (scripts/tty-run.sh). Move the pointer over the borders meanwhile.
cd "$(dirname "$0")" || exit 1
kokectl debug census >census-before.txt || exit 1
for round in 1 2 3 4; do
  for scale in 1 1.25 1.5 1.75 2; do
    echo "DP-2 at scale $scale (round $round of 4)"
    kokectl output DP-2 scale "$scale" || exit 1
    sleep 4
  done
done
kokectl output DP-2 scale 1.5 || exit 1
for scale in 1 1.25 1.5 1.75 2; do
  echo "DP-4 at scale $scale"
  kokectl output DP-4 scale "$scale" || exit 1
  sleep 4
done
kokectl output DP-4 scale 1 || exit 1
sleep 3
kokectl debug census >census-after.txt || exit 1
echo "done: end the run with Mod+Shift+E twice"
EOF
}

# s6-hotplug's window (plan 7.5): the kernel's hotplug events (hotplug.log, beside it) counted
# as they come, and the monitors kokeWM saw go and come (kokewm.log).
hotplug_watch_script() {
  cat <<'EOF'
# s6-hotplug (scripts/tty-run.sh).
cd "$(dirname "$0")" || exit 1
echo "Press DP-4's power button (off, about 10 s, on) three times, then the AV amplifier's"
echo "twice: no window should move. Then unplug DP-4's cable once (about 10 s), plug it back."
tail -n +1 -F hotplug.log 2>/dev/null | while IFS= read -r line; do
  [ "$line" = HOTPLUG=1 ] || continue
  n=$((n + 1))
  echo "$(date +%H:%M:%S) the kernel's hotplug event $n"
done &
tail -n 0 -F kokewm.log 2>/dev/null |
  grep --line-buffered -o -E 'head (dis)?connected( with another monitor)? connector=[^ ]+'
EOF
}

# The user.js of s6-ime's throwaway Thunderbird profile.
thunderbird_prefs() {
  cat <<'EOF'
// The throwaway profile of a TTY run (scripts/tty-run.sh): Thunderbird offers neither to
// become the default mail client nor its reporting.
user_pref("mail.shell.checkDefaultClient", false);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
EOF
}

# The page the browsers and the Electron app open in s6-ime: somewhere to type Japanese, a
# right-click menu, a list.
ime_test_page() {
  cat <<'EOF'
<!DOCTYPE html>
<html lang="ja">
<head><meta charset="utf-8"><title>kokeWM S6b</title></head>
<body>
<h1>kokeWM S6b: 日本語入力</h1>
<p>Type and convert with fcitx5-skk in each field; open the context menu (right click) while
the input method is on; after <code>kokectl ime restart</code>, type again:</p>
<p><textarea rows="6" cols="60"></textarea></p>
<p><input type="text" size="60"></p>
<div contenteditable="true" style="border: 1px solid gray; min-height: 4em"></div>
<p>A menu: <select><option>一</option><option>二</option><option>三</option></select></p>
</body>
</html>
EOF
}

# s6-ime's Electron app: the test page beside it, with its profile in the run's directory.
electron_package() {
  cat <<'EOF'
{ "name": "kokewm-s6-ime", "version": "1.0.0", "private": true, "main": "main.js" }
EOF
}

electron_main() {
  cat <<'EOF'
// s6-ime's Electron app (scripts/tty-run.sh): the test page, its profile in the run's directory.
const { app, BrowserWindow } = require("electron");
const path = require("path");

app.setPath("userData", path.join(__dirname, "..", "electron"));
app.whenReady().then(() => {
  const window = new BrowserWindow({ width: 1000, height: 700 });
  window.loadFile(path.join(__dirname, "..", "page.html"));
});
app.on("window-all-closed", () => app.quit());
EOF
}

# Copies the user's fcitx5 configuration and data (its dictionary and what it learned) into
# the XDG directories of the session directory $1, once a session: what s6-ime's fcitx5
# learns stays in the session's copy. Symbolic links are copied as the files they point to,
# so that no copy leads back to the user's. Fails, telling why, if a copy names the user's
# own directories, which fcitx5 would read and write instead, or if fcitx5-skk's dictionary
# list has it write a dictionary outside its own data directory ($FCITX_CONFIG_DIR, the
# copy's), one the user shares with another SKK, say.
copy_input_method_config() {
  local session_dir=$1
  local config=${XDG_CONFIG_HOME:-$HOME/.config}/fcitx5
  local data=${XDG_DATA_HOME:-$HOME/.local/share}/fcitx5
  local copies=$session_dir/xdg writable
  if [[ ! -e $copies/config/fcitx5 ]]; then
    mkdir -p "$copies/config" && cp -R -L -p "$config" "$copies/config/fcitx5" || return 1
  fi
  if [[ ! -e $copies/data/fcitx5 ]]; then
    mkdir -p "$copies/data" && cp -R -L -p "$data" "$copies/data/fcitx5" || return 1
  fi
  if grep -r -l -F -e "$config" -e "$data" "$copies/config/fcitx5" "$copies/data/fcitx5" >&2; then
    echo "a copy of fcitx5's configuration (above) names the user's own $config or $data," \
      "which fcitx5 would use instead of the copies" >&2
    return 1
  fi
  # shellcheck disable=SC2016 # fcitx5-skk's own variable, written as it is in the list
  writable=$(awk -F, '{
      file = ""; mode = ""
      for (i = 1; i <= NF; i++) {
        if ($i ~ /^file=/) file = substr($i, 6)
        else if ($i ~ /^mode=/) mode = substr($i, 6)
      }
      if (mode == "readwrite" && index(file, "$FCITX_CONFIG_DIR/") != 1) print file
    }' "$copies/data/fcitx5/skk/dictionary_list" 2>/dev/null)
  if [[ -n $writable ]]; then
    echo "fcitx5-skk's dictionary list ($data/skk/dictionary_list) has it write" \
      "$(paste -sd ' ' - <<<"$writable"), outside the copies: s6-ime would change it" >&2
    return 1
  fi
}

# Removes the copies copy_input_method_config made in the session directory $1, once the
# run that read them ended (the user's decision of 2026-10-06: the dictionary and what fcitx5
# learned do not stay under target/). The run's directory $2 keeps a list of them, by path
# and size, never their contents.
drop_input_method_copies() {
  local session_dir=$1 dir=$2
  [[ -e $session_dir/xdg ]] || return 0
  (cd "$session_dir/xdg" && find . -type f -printf '%P %s\n' | sort) >"$dir/im-copies.txt" &&
    rm -rf -- "$session_dir/xdg"
}

# Writes what the run set up by spec reads, before it starts: the config.toml of its session
# in the session directory $1 (once, at the session's first run; before each run for S6's,
# whose runs ask for their own), the outputs.toml it asks for there (or none: it reads the
# one an earlier run saved, which must be there), the copies of the user's fcitx5
# configuration its input method reads, and its files in its directory $2. A failure says
# why on the error output.
prepare_run() {
  local session_dir=$1 dir=$2 entry file
  mkdir -p "$session_dir/config" || return 1
  if $real; then
    copy_user_config "$session_dir" || return 1
  elif $run_config || [[ ! -e $session_dir/config/config.toml ]]; then
    session_config "$session" "$dir" >"$session_dir/config/config.toml" || return 1
  fi
  if $load_ab; then
    local record
    record=$(s8_record load) && cp -- "$record/artifacts/verdict.txt" "$dir/load-ab.txt" || {
      echo "no verdict of a 3-output load of this build that passed with phases of 120 s or more (${record:-?})" >&2
      return 1
    }
  fi
  case $outputs in
    '') ;;
    kept)
      [[ -e $session_dir/config/outputs.toml ]] || {
        echo "the run starts from the outputs.toml $saved_by saved in this session: run it after $saved_by" >&2
        return 1
      } ;;
    *) session_outputs "$outputs" >"$session_dir/config/outputs.toml" || return 1 ;;
  esac
  ! $ime || copy_input_method_config "$session_dir" || return 1
  ! $s11 || s11_waybar_copy "$session_dir" || {
    echo "the waybar copy cannot be made of $(waybar_source) (m6-s11 4)" >&2
    return 1
  }
  for entry in "${files[@]}"; do
    file=$dir/${entry%%:*}
    mkdir -p "$(dirname "$file")" && "${entry#*:}" "$dir" >"$file" || return 1
    [[ $file != "$dir"/bin/* ]] || chmod +x "$file" || return 1
  done
}

# The user's configuration directory as kokewm finds it without --config-dir:
# $XDG_CONFIG_HOME/kokewm when that is an absolute path (kokewm drops any other), else
# ~/.config/kokewm.
user_config_dir() {
  local base=${XDG_CONFIG_HOME:-}
  [[ $base == /* ]] || base=$HOME/.config
  echo "$base/kokewm"
}

# kokewm's config.toml $1 (none: an empty one) for a run without a session: the import of
# the session's environment off, no [[startup]] program, and the rest as it was. The
# [session] table's import_environment lines (or a dotted session.import_environment before
# any table) say false, the key goes at the head of a [session] without it, and the table at
# the end when there is neither. Each [[startup]] table is dropped up to the next header, and
# the head says startup = [] (a byte-order mark the file starts with, which kokewm takes only
# there, is left out); a root line that says the same, startup = [] on one line, is dropped.
# A line that starts inside a multi-line string or inside an array or inline table over
# several lines is a value, kept as it is (or dropped with its table), and a file that ends
# inside one, or closes a bracket or brace it has not opened (also when a later one opens
# again), is not taken. Tables and keys are read with TOML's blanks inside a line, space and
# tab (a CRLF line end is a line end); a form this does not read (a quoted [session] or
# [[startup]], an inline table, a quoted key, other blanks, any other root startup) is kept
# and gets a second table or key, which kokewm refuses: the import is off and no program
# starts, or the configuration is refused. The awk runs in the C locale (bytes).
config_toml_for_run() {
  local file=$1
  [[ -f $file ]] || file=/dev/null
  LC_ALL=C awk '
    # Reads line: whether the next line starts inside a multi-line string (ml, its
    # delimiter) or inside brackets or braces (depth above 0), and whether a bracket or
    # brace was closed that was not open (over).
    function scan(line,    n, i, c, run) {
      n = length(line)
      for (i = 1; i <= n;) {
        c = substr(line, i, 1)
        if (ml != "") {
          if (ml == DQ3 && c == "\\") i += 2
          else if (substr(line, i, 3) == ml) {
            for (run = 0; run < 5 && substr(line, i, 1) == c; run++) i++
            ml = ""
          } else i++
        } else if (c == "#") {
          return
        } else if (substr(line, i, 3) == DQ3 || substr(line, i, 3) == SQ3) {
          ml = substr(line, i, 3)
          i += 3
        } else if (c == "\"") {
          for (i++; i <= n && substr(line, i, 1) != "\""; i++) if (substr(line, i, 1) == "\\") i++
          i++
        } else if (c == SQ) {
          for (i++; i <= n && substr(line, i, 1) != SQ; i++);
          i++
        } else {
          if (c == "[" || c == "{") depth++
          else if ((c == "]" || c == "}") && --depth < 0) over = 1
          i++
        }
      }
    }
    BEGIN {
      SQ = "\047"
      SQ3 = SQ SQ SQ
      DQ3 = "\"\"\""
      print "startup = [] # tty-run.sh: a run without a session starts none of your startup programs"
    }
    FNR == 1 { pass++; table = ""; ml = ""; depth = 0; sub(/^\357\273\277/, "") }
    # The rules read TOML blanks (space and tab) in l, the line without the CR of a CRLF end;
    # a line they do not read as a table or a key of theirs is kept as it is (any line that
    # starts with blanks of any kind and a bracket is a header of some other table).
    {
      inside = (ml != "" || depth > 0)
      scan($0)
      l = $0
      sub(/\r$/, "", l)
    }
    !inside && /^[[:space:]]*\[/ {
      if (l ~ /^[ \t]*\[[ \t]*session[ \t]*\][ \t]*(#.*)?$/) table = "session"
      else if (l ~ /^[ \t]*\[\[[ \t]*startup[ \t]*\]\][ \t]*(#.*)?$/) table = "startup"
      else table = "other"
      if (table == "session") has_table = 1
      if (pass == 2 && table != "startup") {
        print
        if (table == "session" && !has_key) print "import_environment = false"
      }
      next
    }
    table == "startup" { next }
    inside {
      if (pass == 2) print
      next
    }
    table == "session" && l ~ /^[ \t]*import_environment[ \t]*=/ {
      if (pass == 1) has_key = 1
      else print "import_environment = false"
      next
    }
    table == "" && l ~ /^[ \t]*session[ \t]*\.[ \t]*import_environment[ \t]*=/ {
      if (pass == 1) has_dotted = 1
      else print "session.import_environment = false"
      next
    }
    table == "" && l ~ /^[ \t]*startup[ \t]*=[ \t]*\[[ \t]*\][ \t]*(#.*)?$/ { next }
    pass == 2 { print }
    END {
      if (over) {
        print "config.toml closes more brackets or braces than it opens" >"/dev/stderr"
        exit 1
      }
      if (ml != "" || depth > 0) {
        print "config.toml ends inside a multi-line string or array" >"/dev/stderr"
        exit 1
      }
      if (!has_table && !has_dotted) {
        if (NR > 0) print ""
        print "[session]"
        print "import_environment = false"
      }
    }' "$file" "$file"
}

# The configuration a run of kokewm without a session (M1's: check, smoke, pattern-*,
# flips600 and the others on DP-2) reads, made before it starts in its directory $1: config/,
# its --config-dir, a copy of what kokewm given --config-dir alone reads of the user's
# (user_config_dir; the user's files are only read): config.toml and outputs.toml, each when
# it is there (a dangling link counts as none, as kokewm takes it), links followed so that
# kokewm writes no file of the user's through one. One that is there but is not a regular
# file (a FIFO, which cp would read and wait on) is not opened: kokewm refuses it, and the
# copy is not made. Its config.toml (made when the user has none) has the import of the
# session's environment off and no [[startup]] program (config_toml_for_run): the run's bus
# is its own, where the import could only fail and WARN (the user's 2026-12-04 answer to
# J-12074), and the user's programs (their bar, agents, mail on its real profile) are not the
# run's (the user's answer to J-12094 (2)). A config.toml that config_toml_for_run does not
# take, or a part file that cannot be renamed into place, leaves no partial copy
# (config.toml.part is removed; run_one removes it too after a Ctrl+C, which ends this
# function's subshell first); its reason stays on the error output, which
# sessionless_run_problem tells. With --config-dir alone, kokewm keeps no state
# and no cache either.
copy_config_for_run() {
  local config=$1/config from name
  from=$(user_config_dir)
  mkdir -p "$config" || return 1
  for name in config.toml outputs.toml; do
    if [[ -f $from/$name ]]; then
      cp -L --preserve=mode,timestamps -- "$from/$name" "$config/" || return 1
    elif [[ -e $from/$name ]]; then
      echo "$from/$name is not a regular file" >&2
      return 1
    fi
  done
  if ! config_toml_for_run "$config/config.toml" >"$config/config.toml.part" ||
    ! mv -- "$config/config.toml.part" "$config/config.toml"; then
    rm -f -- "$config/config.toml.part"
    return 1
  fi
}

# S8-2's configuration (m4-plan 7.2) in the session directory $1: a copy of the user's
# configuration directory (user_config_dir), made once a session (copied.txt says from
# where and when), links followed so that kokewm writes no file of the user's through one;
# its [policy] host commented out, so that the staged host runs (a host array over several
# lines is left, and kokewm's check of the configuration refuses it); the session's
# outputs.toml when the copy has none. The user's own stays untouched.
copy_user_config() {
  local session_dir=$1 from config
  from=$(user_config_dir)
  config=$session_dir/config
  [[ ! -e $session_dir/copied.txt ]] || return 0
  mkdir -p "$config" || return 1
  if [[ -d $from ]]; then
    cp -R -L --preserve=mode,timestamps -- "$from/." "$config/" || return 1
  fi
  if [[ -f $config/config.toml ]]; then
    sed -i -E '/^\[policy\]/,/^\[/ s/^([[:space:]]*host[[:space:]]*=)/# S8-2 runs the staged host: \1/' \
      "$config/config.toml" || return 1
  fi
  [[ -e $config/outputs.toml ]] || session_outputs 144hz >"$config/outputs.toml" || return 1
  echo "copied from $from at $(date --iso-8601=seconds)" >"$session_dir/copied.txt"
}

# Shows what prepare_run writes for the run set up by spec, with the session directory $1
# and its directory $2, each file after its path; config.toml only with $3 true (the
# session's first run, or any S6 run).
show_run_files() {
  local session_dir=$1 dir=$2 first=${3:-false} entry
  local config=${session_dir#"$PWD"/}/config
  if $real; then
    if $first; then
      echo "   copies ~/.config/kokewm ($(user_config_dir); a dry run reads none of it) into $config/, links followed; its [policy] host commented out (the staged host runs), the outputs.toml below when it has none"
      echo "   $config/outputs.toml (when the copy has none):"
      session_outputs 144hz | sed 's/^/   | /'
    else
      echo "   ($config/ as the session's first run copied it)"
    fi
    if [[ -n $outputs ]]; then
      echo "   $config/outputs.toml (over the copy's, before each run):"
      session_outputs "$outputs" | sed 's/^/   | /'
    fi
  elif $first || $run_config; then
    echo "   $config/config.toml:"
    session_config "$session" "$dir" | sed 's/^/   | /'
  else
    echo "   ($config/config.toml as the session's first run wrote it)"
  fi
  case $outputs in
    '') ;;
    kept) echo "   ($config/outputs.toml as $saved_by saved it)" ;;
    *)
      echo "   $config/outputs.toml:"
      session_outputs "$outputs" | sed 's/^/   | /' ;;
  esac
  ! $load_ab ||
    echo "   ${dir#"$PWD"/}/load-ab.txt: the verdict of the newest 3-output load of this build that passed with phases of 120 s or more (its A/B, which the report holds the run's misses to)"
  ! $ime || echo "   ${session_dir#"$PWD"/}/xdg/: copies of ${XDG_CONFIG_HOME:-~/.config}/fcitx5 and ${XDG_DATA_HOME:-~/.local/share}/fcitx5 (once a session; removed when the run ends, listed in im-copies.txt)"
  for entry in "${files[@]}"; do
    echo "   ${dir#"$PWD"/}/${entry%%:*}:"
    "${entry#*:}" "$dir" | sed 's/^/   | /'
  done
}

# Drops what was typed on this VT and not read yet (after an Alt+SysRq+R, the keys typed
# into kokewm reach the VT too), so that it starts nothing: neither a run at its prompt nor,
# once the script has ended, a command in the shell.
flush_input() {
  while read -r -s -t 0.05 -n 1024 _; do :; done
}

# The display and tty state (sysfs only: opening the primary node would make this process
# the DRM master and force a connector probe).
snapshot_state() {
  local f
  echo "tty0 active: $(cat /sys/class/tty/tty0/active 2>/dev/null)"
  for f in /sys/class/drm/card[0-9]*-*/; do
    [[ -r $f/status ]] || continue
    echo "$(basename "$f") status=$(cat "$f/status") enabled=$(cat "$f/enabled" 2>/dev/null)"
  done
}

# The display state after the run, in state-after.txt: snapshotted again until it is back
# as before the run (as kokewm exits, logind and fbcon give the console back, and a monitor
# may pulse its hot plug meanwhile: S3 flips600), or until STATE_SETTLE_LIMIT s pass. The
# whole snapshot counts, so a difference that stays fails the run. A first snapshot that
# differed is kept in state-after-first.txt, under a line with the time the state took to
# settle (or did not).
settle_state() {
  local dir=$1 before first after start elapsed=0 how=settled
  before=$(<"$dir/state-before.txt")
  start=${EPOCHREALTIME//[!0-9]/}
  first=$(snapshot_state)
  after=$first
  [[ $first == "$before" ]] ||
    echo "   the display state is not back as before the run yet: waiting up to ${STATE_SETTLE_LIMIT} s"
  while [[ $after != "$before" ]] && ((elapsed < STATE_SETTLE_LIMIT * 1000000)); do
    sleep "$STATE_SETTLE_STEP"
    after=$(snapshot_state)
    elapsed=$((${EPOCHREALTIME//[!0-9]/} - start))
  done
  if [[ $first != "$before" ]]; then
    [[ $after == "$before" ]] || how='not settled'
    {
      printf '%s after %d.%d s\n' "$how" $((elapsed / 1000000)) $((elapsed / 100000 % 10))
      printf '%s\n' "$first"
    } >"$dir/state-after-first.txt"
  fi
  printf '%s\n' "$after" >"$dir/state-after.txt"
}

# What kokewm's clients must not change in the user's session: the document portal and
# gvfs mounts, and the portal and gvfs processes.
snapshot_session() {
  local uid rt mount
  uid=$(id -u)
  rt=/run/user/$uid
  # One mountpoint per findmnt: given two paths, findmnt looks for one mount matching both.
  for mount in "$rt/doc" "$rt/gvfs"; do
    findmnt -n -o TARGET,SOURCE,FSTYPE --mountpoint "$mount" || echo "$mount: not mounted"
  done
  # By executable, so that the diff names it (a command line merely naming them does not count).
  echo "portal and gvfs processes:"
  pgrep -a -u "$uid" -f '^/usr/lib/(xdg-desktop-portal|gvfsd)' | awk '{ print $2 }' | sort | uniq -c
}

# The kernel's DRM uevents (hotplug and HPD pulses) from before the run until the display
# state settled, into $1. A monitor reading netlink needs no privilege and opens no device.
start_hotplug() {
  stdbuf -oL udevadm monitor --kernel --subsystem-match=drm --property </dev/null >"$1" 2>&1 &
  hotplug_pid=$!
}

stop_hotplug() {
  [[ -n ${hotplug_pid:-} ]] || return 0
  kill -TERM "$hotplug_pid" 2>/dev/null
  wait "$hotplug_pid" 2>/dev/null
  hotplug_pid=
}

# The desktop's side of a run from the epoch $1 (a VT round trip), as desktop.log keeps it:
# logind's lines, and Wayfire's and its wlroots' DRM, seat and output lines only (the
# swapchain tests and adaptive sync among them), since the journal also holds the user's
# private messages. Lines are kept by where they come from, never by what a message says:
# logind's by the journal's identifier, Wayfire's by the source file its log names right
# after the severity and the time ("EE 2026-10-08 17:15:08.042 - [backend/drm/atomic.c:82]
# ...", or "[libseat] [libseat/backend/logind.c:355] ..."). journalctl indents the further
# lines of a message, which are dropped. A desktop whose commits all fail logs the same
# lines thousands of times a second (M2's pre-merge s6-vt-auto): each message, its times
# aside, keeps its first DESKTOP_LOG_REPEATS lines, and the end gives how many it had and
# its last line.
desktop_log() {
  local journal='^\[[ 0-9.]*\] [^ ]+ ' logind='systemd-logind\[[0-9]+\]: '
  local code='backend/drm|backend/session|libseat|output-layout|types/output|wayfire/src/(core/)?output'
  local wayfire="[^:]+: [A-Z]{2} [0-9-]+ [0-9:.]+ - (\\[libseat\\] )?\\[[^]]*($code)[^]]*\\]"
  journalctl --since "@$1" --no-pager -o short-monotonic \
    _COMM=systemd-logind + _COMM=wayfire 2>&1 |
    grep -E "$journal($logind|$wayfire)" |
    awk -v limit="$DESKTOP_LOG_REPEATS" '
      {
        key = $0
        sub(/^\[[ 0-9.]*[]] /, "", key)
        sub(/[0-9]+-[0-9]+-[0-9]+ [0-9]+:[0-9]+:[0-9.]+ - /, "", key)
        if (!(key in count)) order[++n] = key
        if (++count[key] <= limit) print
        else last[key] = $0
      }
      END {
        for (i = 1; i <= n; i++) {
          key = order[i]
          if (count[key] > limit)
            print "-- capped: " count[key] " lines of this message, the first " limit " above; the last: " last[key]
        }
      }'
}

# The time and the line $2, appended to the suspends' log $1.
suspend_note() {
  echo "$(date +%H:%M:%S) $2" >>"$1"
}

# The suspends of a run (s6-suspend, plan 7.5) whose kokewm runs in the directory $1, $2
# times: once kokewm listens and the user had a first look, the RTC's alarm SUSPEND_SECONDS
# ahead (`sudo -n rtcwake -m no`, the only command as root: -n fails at once without the
# credentials cached on this VT, never asking), then logind's suspend, and the wake kokewm
# logs awaited before the next. Each step goes to suspend.log, which a window in kokeWM
# shows. Returns 1 at the first step that failed, and makes no more suspends.
suspend_driver() {
  local dir=$1 count=$2 log=$1/suspend.log n i woke
  : >>"$log"
  for ((i = 0; i < SUSPEND_WAKE_LIMIT; i++)); do
    grep -q -F 'IPC listening' "$dir/kokewm.log" 2>/dev/null && break
    sleep 1
  done
  suspend_note "$log" "the first suspend in $SUSPENDS_FIRST_AFTER s: look at the monitors first"
  sleep "$SUSPENDS_FIRST_AFTER"
  for ((n = 1; n <= count; n++)); do
    woke=$(grep -c -E "$WOKE" "$dir/kokewm.log" 2>/dev/null) || woke=0
    suspend_note "$log" "suspend $n of $count: the machine sleeps for about $SUSPEND_SECONDS s"
    # shellcheck disable=SC2024 # the log is the user's: this script writes it, not root
    if ! sudo -n rtcwake -m no -s "$SUSPEND_SECONDS" >>"$log" 2>&1; then
      suspend_note "$log" "sudo -n rtcwake -m no -s $SUSPEND_SECONDS failed (sudo's credentials expired?): no more suspends; end the run with Mod+Shift+E twice"
      return 1
    fi
    if ! systemctl suspend >>"$log" 2>&1; then
      suspend_note "$log" "systemctl suspend failed (an inhibitor?): no more suspends; end the run with Mod+Shift+E twice"
      return 1
    fi
    for ((i = 0; i < SUSPEND_WAKE_LIMIT; i++)); do
      (($(grep -c -E "$WOKE" "$dir/kokewm.log" 2>/dev/null) > woke)) && break
      sleep 1
    done
    if ((i == SUSPEND_WAKE_LIMIT)); then
      suspend_note "$log" "kokeWM logged no wake within $SUSPEND_WAKE_LIMIT s: no more suspends; end the run with Mod+Shift+E twice"
      return 1
    fi
    if ((n < count)); then
      suspend_note "$log" "woke ($n of $count); the next suspend in $SUSPEND_PAUSE s"
      sleep "$SUSPEND_PAUSE"
    else
      suspend_note "$log" "woke ($n of $count)"
    fi
  done
  suspend_note "$log" "done: $count suspends; end the run with Mod+Shift+E twice"
}

# The suspends of the run in the directory $1, $2 times, in the background (suspend_driver).
start_suspends() {
  suspend_driver "$1" "$2" &
  suspends_pid=$!
}

stop_suspends() {
  [[ -n ${suspends_pid:-} ]] || return 0
  end_helper "$suspends_pid"
  suspends_pid=
}

# sudo's credentials on this VT kept fresh in the background, while the runs that suspend the
# machine wait their turn (sudo forgets them after a few minutes); it stops at the first
# refresh sudo refuses (`-n`: it never asks).
start_sudo_keepalive() {
  while sleep "$SUDO_KEEPALIVE_EVERY"; do
    sudo -n -v 2>/dev/null || break
  done &
  sudo_keepalive_pid=$!
}

stop_sudo_keepalive() {
  [[ -n ${sudo_keepalive_pid:-} ]] || return 0
  end_helper "$sudo_keepalive_pid"
  sudo_keepalive_pid=
}

# The root command that starts drm.debug's guard for the value $1, which the user types on
# this VT before the script (it waits in the background; its log is opened by the user's
# shell, in the runs' directory it makes first; each path quoted).
drm_debug_guard_line() {
  printf 'mkdir -p -- %q && sudo -b %q %q %q >%q 2>&1\n' "$PWD/$RUNS_DIR" "$PWD/$DRM_DEBUG_GUARD" \
    "$1" "$PWD/$DRM_DEBUG_HOLD" "$PWD/$DRM_DEBUG_GUARD_LOG"
}

# Whether drm.debug's guard for the value $1 waits for this script's hold: its log names a
# guard of that value and of this hold whose process is there, which has not ended or held.
drm_debug_guard_waiting() {
  local value=$1 log=$DRM_DEBUG_GUARD_LOG first
  [[ -f $log ]] || return 1
  first=$(head -n 1 "$log")
  [[ $first =~ ^guard\ pid=([0-9]+)\ value=([^ ]+)\ hold=(.+)$ ]] || return 1
  [[ ${BASH_REMATCH[2]} == "$value" && ${BASH_REMATCH[3]} == "$PWD/$DRM_DEBUG_HOLD" ]] ||
    return 1
  [[ -d /proc/${BASH_REMATCH[1]} ]] || return 1
  grep -q -x 'waiting for the hold' "$log" && ! grep -q -E '^(held|untouched) ' "$log"
}

# Holds drm.debug at the value $1 for the run whose directory is $2 (none if empty): writes
# this script's PID to the hold, which the guard answers by setting it. True once the guard's
# log says it set $1 and read it back so, within DRM_DEBUG_WAIT s; else the hold is let go
# again (the guard's log kept as $2/drm-debug.log), with a warning if drm.debug may not be
# back. A guard serves one run: one that no longer waits (it served a run before, or ended)
# is refused before any hold is written.
drm_debug_hold() {
  local value=$1 dir=${2:-} deadline line set_value read_back
  [[ $value =~ $DRM_DEBUG_NUMBER ]] || return 1
  drm_debug_guard_waiting "$value" || return 1
  mkdir -p "$RUNS_DIR" &&
    echo "$$" >"$DRM_DEBUG_HOLD.new" &&
    mv -f "$DRM_DEBUG_HOLD.new" "$DRM_DEBUG_HOLD" || return 1
  drm_debug_held=true
  deadline=$((SECONDS + DRM_DEBUG_WAIT))
  while ((SECONDS <= deadline)); do
    line=$(grep -E '^set ' "$DRM_DEBUG_GUARD_LOG" 2>/dev/null | tail -n 1)
    if [[ $line =~ ^set\ ([^ ]+)\ read=([^ ]+)$ ]]; then
      set_value=${BASH_REMATCH[1]} read_back=${BASH_REMATCH[2]}
      [[ $set_value == "$value" && $read_back =~ $DRM_DEBUG_NUMBER ]] && ((read_back == value)) &&
        return 0
      break
    fi
    sleep 0.1
  done
  if ! drm_debug_release "$dir"; then
    echo "WARNING: drm.debug may not be back as it was: see ${dir:+$dir/drm-debug.log or }$DRM_DEBUG_GUARD_LOG" >&2
  fi
  return 1
}

# Lets drm.debug go: removes this script's hold, waits DRM_DEBUG_WAIT s at most for the guard
# to say it set drm.debug back (when it held it for this script), and keeps the guard's log as
# $1/drm-debug.log unless $1 is empty. True when drm.debug read back as the guard found it and
# the log was kept, or when this script held nothing.
drm_debug_release() {
  local dir=$1 deadline
  $drm_debug_held || return 0
  rm -f "$DRM_DEBUG_HOLD"
  drm_debug_held=false
  if grep -q -x "held pid=$$" "$DRM_DEBUG_GUARD_LOG" 2>/dev/null; then
    deadline=$((SECONDS + DRM_DEBUG_WAIT))
    until grep -q '^restored ' "$DRM_DEBUG_GUARD_LOG" || ((SECONDS > deadline)); do
      sleep 0.1
    done
  fi
  if [[ -n $dir ]] && ! cp -- "$DRM_DEBUG_GUARD_LOG" "$dir/drm-debug.log" 2>/dev/null; then
    echo "WARNING: drm.debug's guard log was not kept as $dir/drm-debug.log (it is $DRM_DEBUG_GUARD_LOG)" >&2
    return 1
  fi
  drm_debug_back "$DRM_DEBUG_GUARD_LOG"
}

# The value the guard's log $1 says it found (`saved V`), or nothing.
drm_debug_saved() {
  sed -n 's/^saved \([0-9a-fA-Fx]*\)$/\1/p' "$1" 2>/dev/null | tail -n 1
}

# Whether the guard's log $1 says drm.debug read back as the value it found once it set it
# back.
drm_debug_back() {
  local saved read
  saved=$(drm_debug_saved "$1")
  read=$(sed -n 's/^restored [^ ]* read=\([0-9a-fA-Fx]*\)$/\1/p' "$1" 2>/dev/null | tail -n 1)
  [[ $saved =~ $DRM_DEBUG_NUMBER && $read =~ $DRM_DEBUG_NUMBER ]] && ((saved == read))
}

# The summary's line of drm.debug from the guard's log $1 kept with a run.
drm_debug_summary() {
  local log=$1 saved set
  saved=$(drm_debug_saved "$log")
  set=$(sed -n 's/^set \([^ ]*\) read=.*$/\1/p' "$log" 2>/dev/null | tail -n 1)
  if drm_debug_back "$log"; then
    echo "drm.debug: set to ${set:-?} for the run and back to $saved (drm-debug.log)"
  elif [[ $saved =~ $DRM_DEBUG_NUMBER ]]; then
    echo "WARNING: drm.debug may not be back as it was ($saved; drm-debug.log):" \
      "type echo $saved | sudo tee /sys/module/drm/parameters/debug"
  else
    echo "WARNING: drm.debug may not be back as it was (unknown; drm-debug.log): the guard" \
      "did not say the value it found: read it with sudo cat /sys/module/drm/parameters/debug" \
      "and set back the one it had before the run"
  fi
}

# What every end of the script does (its EXIT trap): drm.debug let go, so that its guard sets
# it back (a Ctrl+C at a prompt, die, an error), and sudo's keepalive stopped.
on_exit() {
  if $drm_debug_held && ! drm_debug_release ''; then
    echo "WARNING: drm.debug may not be back as it was; see $DRM_DEBUG_GUARD_LOG" >&2
  fi
  stop_sudo_keepalive
}

# The losses of s7a-lost (m3-plan 7.1) whose kokewm runs in the directory $1, $2 times: once
# kokewm listens (its socket from its `IPC listening path=` line) and the user had a first
# look, `kokectl debug gpu-lost` through the run's kokectl, which keeps it in kokectl.log;
# each awaited until kokewm logged its rebuild (`gpu recovered n=N`), the next LOSS_PAUSE s
# after it. Each step goes to lost.log, which a window in kokeWM shows. Returns 1 at the first
# step that failed (kokewm gave up, `gpu lost too often`, or logged no rebuild in time), and
# injects no more.
lost_driver() {
  local dir=$1 count=$2 log=$1/lost.log n i socket=
  : >>"$log"
  for ((i = 0; i < LOSS_RECOVER_LIMIT; i++)); do
    socket=$(sed -n -E 's/.* IPC listening path=([^ ]+).*/\1/p' "$dir/kokewm.log" 2>/dev/null |
      tail -n 1)
    [[ -n $socket ]] && break
    sleep 1
  done
  if [[ -z $socket ]]; then
    suspend_note "$log" "kokeWM logged no IPC socket within $LOSS_RECOVER_LIMIT s: no loss injected; end the run with Mod+Shift+E twice"
    return 1
  fi
  suspend_note "$log" "the first GPU loss in $LOSSES_FIRST_AFTER s: look at the monitors first"
  sleep "$LOSSES_FIRST_AFTER"
  for ((n = 1; n <= count; n++)); do
    suspend_note "$log" "loss $n of $count: the monitors may go dark for a moment"
    KOKEWM_SOCKET=$socket "$dir/bin/kokectl" debug gpu-lost >>"$log" 2>&1 ||
      suspend_note "$log" "kokectl debug gpu-lost failed"
    for ((i = 0; i < LOSS_RECOVER_LIMIT; i++)); do
      if grep -q -E "$GPU_GAVE_UP" "$dir/kokewm.log" 2>/dev/null; then
        suspend_note "$log" "kokeWM gave up (gpu lost too often): no more losses"
        return 1
      fi
      grep -q -E "${GPU_RECOVERED}$n( |\$)" "$dir/kokewm.log" 2>/dev/null && break
      sleep 1
    done
    if ((i == LOSS_RECOVER_LIMIT)); then
      suspend_note "$log" "kokeWM logged no rebuild of loss $n within $LOSS_RECOVER_LIMIT s: no more losses; end the run with Mod+Shift+E twice"
      return 1
    fi
    if ((n < count)); then
      suspend_note "$log" "recovered ($n of $count); the next loss in $LOSS_PAUSE s"
      sleep "$LOSS_PAUSE"
    else
      suspend_note "$log" "recovered ($n of $count)"
    fi
  done
  suspend_note "$log" "done: $count losses; end the run with Mod+Shift+E twice"
}

# The losses of the run in the directory $1, $2 times, in the background (lost_driver). The
# driver's exit status goes to lost-driver-exit when it ends by itself (stop_losses cuts it
# short without one).
start_losses() {
  {
    lost_driver "$1" "$2"
    echo "$?" >"$1/lost-driver-exit"
  } &
  losses_pid=$!
}

stop_losses() {
  [[ -n ${losses_pid:-} ]] || return 0
  end_helper "$losses_pid"
  losses_pid=
}

# S7's GPU hang (m3-plan 7.2) while kokewm runs in the directory $1: once kokewm listens and the
# user had a first look, the tool $2 once, with `--confirm HANG` and KOKEWM_S7_HANG_RUN (only
# this script sets it, after the user typed HANG); its report goes to hang.log, which a window
# in kokeWM shows, then kokewm's lines about a loss (`gpu lost`, `gpu recovered`, `gpu lost too
# often`, a failed rebuild) logged by HANG_SETTLE s after it. The tool is KILLed at
# HANG_TOOL_LIMIT s. The PID of the tool's timeout, which leads the tool's own process group,
# and its start time go to hang-tool.pid (stop_hang ends it by them), the tool's exit status
# to hang-tool-exit. Returns 1 if kokewm never listened (no hang).
hang_driver() {
  local dir=$1 tool=$2 log=$1/hang.log i rc=0 tool_pid
  : >>"$log"
  for ((i = 0; i < LOSS_RECOVER_LIMIT; i++)); do
    grep -q -F ' IPC listening path=' "$dir/kokewm.log" 2>/dev/null && break
    sleep 1
  done
  if ((i == LOSS_RECOVER_LIMIT)); then
    suspend_note "$log" "kokeWM logged no IPC socket within $LOSS_RECOVER_LIMIT s: no GPU hang; end the run with Mod+Shift+E twice"
    return 1
  fi
  suspend_note "$log" "the GPU hang in $HANG_FIRST_AFTER s: look at the monitors first"
  sleep "$HANG_FIRST_AFTER"
  suspend_note "$log" "the GPU hang starts: the monitors may freeze for up to about half a minute"
  # The tool runs with kokewm's Vulkan loader settings (no implicit layers, the Intel ICD).
  # The subshell records its own PID and start time before it becomes the tool's timeout
  # (exec keeps both), so the record is there before the tool runs: read from outside after
  # the start, a tool that ends at once could be reaped first and leave no start time. A
  # tool it cannot record (no start time, or hang-tool.pid not written) does not run: stop_hang
  # could not end it by its record (Codex's D4-03); the subshell exits 1 instead.
  (
    me=$BASHPID
    start=$(process_start "$me") && [[ $start =~ ^[0-9]+$ ]] || exit 1
    printf '%s %s\n' "$me" "$start" >"$dir/hang-tool.pid" || exit 1
    exec env KOKEWM_S7_HANG_RUN=1 VK_LOADER_LAYERS_DISABLE='~implicit~' \
      VK_DRIVER_FILES="${VK_DRIVER_FILES:-/usr/share/vulkan/icd.d/intel_icd.json}" \
      timeout --kill-after=10s "${HANG_TOOL_LIMIT}s" "$tool" --confirm HANG >>"$log" 2>&1
  ) &
  tool_pid=$!
  wait "$tool_pid" || rc=$?
  echo "$rc" >"$dir/hang-tool-exit"
  suspend_note "$log" "the tool ended with $rc"
  sleep "$HANG_SETTLE"
  grep -E "$GPU_LOSS_LINES" "$dir/kokewm.log" >>"$log" 2>/dev/null ||
    suspend_note "$log" "kokeWM logged no GPU device loss"
  suspend_note "$log" "done; end the run with Mod+Shift+E twice"
}

# The GPU hang of run $1 in the directory $2 in the background (hang_driver), with the tool
# $3: only for the run the user typed HANG for (confirm_hang sets hang_confirmed), in a
# directory that is there, with a tool that is built; else it starts nothing and returns 1.
# The driver's exit status goes to hang-driver-exit when it ends by itself.
start_hang() {
  local run=$1 dir=$2 tool=$3
  [[ -n $run && ${hang_confirmed:-} == "$run" && -d $dir && -x $tool ]] || return 1
  {
    hang_driver "$dir" "$tool"
    echo "$?" >"$dir/hang-driver-exit"
  } &
  hang_pid=$!
}

# Ends the hang's driver of the run in the directory $1 and the tool it started: end_helper
# TERMs the driver's children, the tool's timeout among them, which passes the TERM on to the
# tool; a tool that outlived its driver is TERMed through a pidfd of the PID in hang-tool.pid
# while that PID is still the process the driver recorded (its start time; term_recorded).
# Never by name: another s7_hang of the user's is not this run's. When it cannot be stopped
# so, hang.log and standard error say it.
stop_hang() {
  local dir=$1 pid='' start='' why
  [[ -n ${hang_pid:-} ]] || return 0
  end_helper "$hang_pid"
  hang_pid=
  [[ -r $dir/hang-tool.pid ]] && read -r pid start <"$dir/hang-tool.pid"
  if [[ $pid =~ ^[0-9]+$ && $start =~ ^[0-9]+$ ]] &&
    ! why=$(term_recorded "$pid" "$start" 2>&1 >/dev/null); then
    suspend_note "$dir/hang.log" "could not stop the tool (PID $pid): $why"
    echo "tty-run: could not stop the GPU hang tool (PID $pid, maybe still running): $why" >&2
  fi
  return 0
}

# TERMs the process $1 if it is still the one that started at $2 (process_start's clock
# ticks), through a pidfd opened before the start time is compared (Codex's R2-01): one that
# ends after the comparison cannot be reached through it, nor can a process that took its PID
# after it. Fails, saying why on standard error, when no pidfd can be opened or carry the
# signal: it never falls back to the number. A process that is gone, or whose PID another
# process holds now, needs nothing.
term_recorded() {
  python3 - "$1" "$2" <<'EOF'
import os, signal, sys

pid, start = int(sys.argv[1]), sys.argv[2]
try:
    fd = os.pidfd_open(pid)
except ProcessLookupError:
    sys.exit(0)
except (AttributeError, OSError) as e:
    sys.exit(f"no pidfd of {pid}: {e}")
try:
    with open(f"/proc/{pid}/stat") as f:
        fields = f.read().rsplit(") ", 1)[-1].split()
except OSError:
    sys.exit(0)
if len(fields) < 20 or fields[19] != start:
    sys.exit(0)
try:
    signal.pidfd_send_signal(fd, signal.SIGTERM)
except ProcessLookupError:
    pass
except (AttributeError, OSError) as e:
    sys.exit(f"no signal through the pidfd of {pid}: {e}")
EOF
}

# The start time of the process $1, in clock ticks after boot (/proc/<pid>/stat's 22nd
# field); nothing if there is no such process.
process_start() {
  local stat fields
  stat=$(cat "/proc/$1/stat" 2>/dev/null) || return 1
  read -r -a fields <<<"${stat##*) }"
  echo "${fields[19]}"
}

# The ends the run's drivers recorded in the directory $1, a line each: s7a-lost's
# lost-driver-exit, s7-hang's hang-driver-exit and hang-tool-exit, with the status in each
# (none: the driver did not run to its end).
driver_ends() {
  local dir=$1 file files=()
  ((losses == 0)) || files+=(lost-driver-exit)
  ! $hang || files+=(hang-driver-exit hang-tool-exit)
  for file in "${files[@]}"; do
    echo "$file: $(cat "$dir/$file" 2>/dev/null || echo none)"
  done
}

# Whether the run's drivers in the directory $1 did their part (Codex's C4-06): s7a-lost's
# injected each loss and saw it rebuilt, s7-hang's ran the GPU hang tool to its end, and the
# tool ended with 0. A run without drivers needs nothing.
drivers_completed() {
  local end
  while read -r end; do
    [[ $end == *': 0' ]] || return 1
  done < <(driver_ends "$1")
  return 0
}

# The summary line of the GPU hang of the run in the directory $1, kokewm's log $2: how the
# tool ended, the kernel's lines of its reset paths (kernel.log), kokewm's losses.
hang_summary() {
  local dir=$1 err_log=$2 ended
  ended=$(grep -o -E 'the tool ended with [0-9]+' "$dir/hang.log" 2>/dev/null | tail -n 1)
  echo "GPU hang: ${ended:-the tool did not run};" \
    "kernel: GPU HANG $(grep -c -F "$KERNEL_GPU_HANG" "$dir/kernel.log" 2>/dev/null)," \
    "context resets $(grep -c -F "$KERNEL_CONTEXT_RESET" "$dir/kernel.log" 2>/dev/null)," \
    "chip resets $(grep -c -F "$KERNEL_CHIP_RESET" "$dir/kernel.log" 2>/dev/null)," \
    "failed chip resets $(grep -c -E "$KERNEL_CHIP_RESET_FAILED" "$dir/kernel.log" 2>/dev/null)," \
    "bans $(grep -c -F "$KERNEL_BANNED" "$dir/kernel.log" 2>/dev/null);" \
    "losses kokewm logged: $(grep -c -E "$ALLOWED_GPU_LOST" "$err_log" 2>/dev/null)," \
    "rebuilt: $(grep -c -E "$GPU_RECOVERED" "$err_log" 2>/dev/null)" \
    "(hang.log; the report gives S7's verdict on RealLoss::Rebuild)"
}

# CLOCK_REALTIME and CLOCK_MONOTONIC in nanoseconds, read together (the monotonic reading the
# middle of two around the realtime one), as the clock lines of start.txt and end.txt: the
# report places kokewm's log times (realtime) among its stats (monotonic) by them, when the
# two agree (CLOCK_REALTIME did not step during the run).
clock_line() {
  python3 -c 'import time
before = time.clock_gettime_ns(time.CLOCK_MONOTONIC)
real = time.clock_gettime_ns(time.CLOCK_REALTIME)
after = time.clock_gettime_ns(time.CLOCK_MONOTONIC)
print(f"clock: realtime_ns={real} monotonic_ns={(before + after) // 2}")'
}

# The end of the run in the directory $1, as end.txt: the time and the clock line.
end_record() {
  {
    echo "end: $(date --iso-8601=seconds)"
    clock_line
  } >"$1/end.txt"
}

# Ends the background helper $1 (a subshell this shell started with &) and the step it
# waits on (a sleep, an rtcwake): bash leaves the subshell none of this script's traps, so a
# TERM alone would end it and leave that step running. The helper is stopped first, so that
# it takes no next step in between. Nothing here runs as root: a step run as root may
# refuse the TERM, and a suspend already asked of logind still happens. A helper that has
# ended is no longer this shell's child (another process may have taken its PID): it is
# only waited for.
end_helper() {
  local pid=$1
  if [[ $(ps -o ppid= -p "$pid" 2>/dev/null) -eq $BASHPID ]]; then
    kill -STOP "$pid" 2>/dev/null
    pkill -TERM -P "$pid" 2>/dev/null
    kill -TERM "$pid" 2>/dev/null
    kill -CONT "$pid" 2>/dev/null
  fi
  wait "$pid" 2>/dev/null
}

start_bus() {
  local rt=$1 dir=$2
  local config=${BUS_CONFIG//ADDRESS/unix:path=$rt/bus}
  printf '%s\n' "$config" >"$rt/bus.conf"
  env -u DBUS_SESSION_BUS_ADDRESS dbus-daemon --config-file="$rt/bus.conf" --nofork \
    --nopidfile </dev/null >"$dir/dbus.log" 2>&1 &
  bus_pid=$!
  local i
  for ((i = 0; i < 50; i++)); do
    [[ -S $rt/bus ]] && return 0
    sleep 0.1
  done
  return 1
}

stop_bus() {
  [[ -n ${bus_pid:-} ]] || return 0
  kill -TERM "$bus_pid" 2>/dev/null
  wait "$bus_pid" 2>/dev/null
  bus_pid=
}

# Whether the run $1 goes to the desktop and back: kokewm's VT round trips (--tty-vt-roundtrip)
# and those the user makes.
round_trips() {
  case $1 in
    roundtrip | hdr-roundtrip | s5a-60hz | s5a-144hz | s5-desk | s6-vt-auto | s6-vt-bind | \
      s8-edges | s9-edges | s10-lost | s11-edges) return 0 ;;
    *) return 1 ;;
  esac
}

# The CRTC each connector was on at kokewm's start, from its log $1 (the first `connector`
# line of each): NAME CRTC (- for none), one per line.
kernel_routing() {
  sed -n -E 's/.* kokewm_core::app::tty: connector name=([^ ]+) .* current_crtc=(Some\(([0-9]+)\)|None) .*/\1 \3/p' "$1" |
    awk '!seen[$1]++ { print $1, ($2 == "" ? "-" : $2) }'
}

# The CRTCs the desktop kept over its last pause, from this boot's journal: NAME CRTC, one per
# line, those after its last `Disabling seat` (none when it kept none). Fails when the journal
# cannot be read: journalctl exits with 1 and says nothing when nothing matches, and says why
# when it fails.
desktop_routing() {
  local journal status=0
  journal=$(journalctl -b --no-pager -o cat _COMM=wayfire \
    --grep 'Disabling seat|Failed to disable CRTC' 2>&1) || status=$?
  ((status == 0)) || [[ $status == 1 && -z $journal ]] || return 1
  awk '
    /Disabling seat$/ { n = 0; next }
    match($0, /connector [^ :]+: Failed to disable CRTC [0-9]+/) {
      split(substr($0, RSTART + 10, RLENGTH - 10), f, /[: ]+/)
      kept[++n] = f[1] " " f[6]
    }
    END { for (i = 1; i <= n; i++) print kept[i] }' <<<"$journal"
}

# Gate B: prints its check line and fails unless the CRTCs the desktop kept over its last
# pause are those the kernel had at the start of the kokewm whose log is $1 (none yet: "").
desktop_routing_gate() {
  local log=$1 what="the desktop kept the kernel's CRTCs over its last pause" kept kernel
  if [[ -z $log ]] || ! kernel=$(kernel_routing "$log") || [[ -z $kernel ]]; then
    echo "  FAIL  $what: no kokewm run of this invocation read the kernel's CRTCs yet (a check run such as s5a-check comes first)"
    return 1
  fi
  if ! kept=$(desktop_routing); then
    echo "  FAIL  $what: the journal cannot be read (journalctl -b _COMM=wayfire)"
    return 1
  fi
  if [[ -z $kept ]]; then
    echo "  ok    the desktop kept no CRTC over its last pause"
    return 0
  fi
  local name crtc now differ=() same=()
  while read -r name crtc; do
    now=$(awk -v n="$name" '$1 == n { print $2 }' <<<"$kernel")
    if [[ $now == "$crtc" ]]; then
      same+=("$name $crtc")
    else
      differ+=("$name on CRTC $crtc where the kernel has ${now:-none}")
    fi
  done <<<"$kept"
  if ((${#differ[@]} == 0)); then
    echo "  ok    $what ($(IFS=,; echo "${same[*]}" | sed 's/,/, /g'))"
    return 0
  fi
  echo "  FAIL  $what: it kept $(IFS=,; echo "${differ[*]}" | sed 's/,/, /g'). wlroots 0.19 and later keep the CRTCs over a VT switch, and every commit of the desktop fails once it is back: log out of the desktop and log in again (or restart) before the session; going back to it now needs that too"
  return 1
}

# The WARN and ERROR lines of kokewm's log $1 of the run $2 outside the allowlist, in order.
outside_the_allowlist() {
  local log=$1 run=$2 allowed=("${ALLOWED[@]}")
  if grep -q -E "$SESSION_REFUSAL" "$log" 2>/dev/null &&
    grep -q -E "$SESSION_PAUSED" "$log" 2>/dev/null; then
    allowed+=("$ALLOWED_WITH_A_SESSION_REFUSAL")
  fi
  [[ $run != hdr-rollback ]] || allowed+=("$ALLOWED_IN_HDR_ROLLBACK")
  [[ $run != s7a-lost && $run != s7-hang && $run != s8-lost && $run != s9-lost && $run != s10-lost &&
    $run != s11-edges ]] ||
    allowed+=("$ALLOWED_GPU_LOST")
  [[ $run != s8-policy ]] || allowed+=("$ALLOWED_GIVE_UP")
  [[ $S11_GIVE_UP_RUNS != *" $run "* ]] || allowed+=("$ALLOWED_GIVE_UP" "$ALLOWED_POLICY_GIVE_UP")
  [[ $run != s11-glass && $run != s11-policy ]] || allowed+=("$ALLOWED_HOST_CUT")
  [[ $run != s11-outputs ]] || allowed+=("$ALLOWED_HEADS_REFUSED")
  without_warnings_allowed_where_they_are "$log" | grep -E '^[^ ]+ +(WARN|ERROR) ' |
    grep -v -E "$(IFS='|'; echo "${allowed[*]}")"
}

# The lines of kokewm's log $1 but the WARNs allowed only where they are: its activation
# retries logged while the session was paused before a resume (ALLOWED_BEFORE_A_RESUME),
# Smithay's WARNs that kokewm's next line at INFO or above follows with the designed
# fallback (ALLOWED_BEFORE_A_SCANOUT_RETRY, ALLOWED_BEFORE_A_FULL_STATE_RETRY, and those of a
# refused head before its retry, HEAD_RETRY), and the retries of heads that kokewm then drove
# (HEAD_DRIVEN before HEAD_REFUSED). The first pass marks them, the second prints the other
# lines, and the retries of a head not back from a suspend that was then back
# (HEAD_NOT_BACK_YET before HEAD_BACK, not HEAD_GIVEN_UP, for the connector they name). The
# patterns reach awk through its environment, which unlike -v keeps their backslashes.
without_warnings_allowed_where_they_are() {
  retry=$ALLOWED_BEFORE_A_RESUME paused=$SESSION_PAUSED activated=$SESSION_ACTIVATED \
    given_up=$ACTIVATION_GIVEN_UP kokewm=$KOKEWM_LINE \
    format_refused=$ALLOWED_BEFORE_A_SCANOUT_RETRY format_retry=$SCANOUT_RETRY \
    state_refused=$ALLOWED_BEFORE_A_FULL_STATE_RETRY state_retry=$FULL_STATE_RETRY \
    format_unavailable=$FORMAT_UNAVAILABLE head_retry=$HEAD_RETRY head_driven=$HEAD_DRIVEN \
    head_refused=$HEAD_REFUSED wake_retry=$HEAD_NOT_BACK_YET head_back=$HEAD_BACK \
    head_given_up=$HEAD_GIVEN_UP awk '
    # The connector a head line names (connector="DP-2").
    function connector(line) {
      return match(line, /connector="[^"]*"/) ? substr(line, RSTART + 11, RLENGTH - 12) : ""
    }
    # The connector a line of a wake names (connector=DP-2).
    function woken(line) {
      return match(line, / connector=[^ ]+/) ? substr(line, RSTART + 11, RLENGTH - 11) : ""
    }
    NR == FNR {
      if ($0 ~ ENVIRON["wake_retry"]) {
        not_back[woken($0)] = not_back[woken($0)] " " FNR
      } else if ($0 ~ ENVIRON["head_back"]) {
        split(not_back[woken($0)], pending, " ")
        for (n in pending) allowed[pending[n]] = 1
        delete not_back[woken($0)]
      } else if ($0 ~ ENVIRON["head_given_up"]) {
        delete not_back[woken($0)]
      }
      if ($0 ~ ENVIRON["format_refused"] || $0 ~ ENVIRON["format_unavailable"] ||
        $0 ~ ENVIRON["state_refused"]) {
        before_head_retry[FNR] = 1
      }
      if ($0 ~ ENVIRON["activated"]) {
        for (n in held) allowed[n] = 1
        delete held
        is_paused = 0
      } else if ($0 ~ ENVIRON["paused"] || $0 ~ ENVIRON["given_up"]) {
        delete held
        if ($0 ~ ENVIRON["paused"]) is_paused = 1
      } else if (is_paused && $0 ~ ENVIRON["retry"]) {
        held[FNR] = 1
      }
      if ($0 ~ ENVIRON["format_refused"]) {
        before_format_retry[FNR] = 1
      } else if ($0 ~ ENVIRON["state_refused"]) {
        before_state_retry[FNR] = 1
      } else if ($0 ~ ENVIRON["kokewm"]) {
        if ($0 ~ ENVIRON["format_retry"]) for (n in before_format_retry) allowed[n] = 1
        if ($0 ~ ENVIRON["state_retry"]) for (n in before_state_retry) allowed[n] = 1
        if ($0 ~ ENVIRON["head_retry"]) {
          for (n in before_head_retry) allowed[n] = 1
          retried[connector($0)] = retried[connector($0)] " " FNR
        } else if ($0 ~ ENVIRON["head_driven"]) {
          split(retried[connector($0)], pending, " ")
          for (n in pending) allowed[pending[n]] = 1
          delete retried[connector($0)]
        } else if ($0 ~ ENVIRON["head_refused"]) {
          delete retried[connector($0)]
        }
        delete before_format_retry
        delete before_state_retry
        delete before_head_retry
      }
      next
    }
    !(FNR in allowed)' "$1" "$1" 2>/dev/null
}

# What kokewm's log $1 of an S6 run tells of what the run exercised (plan 7.5, 7.6): the wakes
# from a suspend and the heads back after them, the power changes, the monitors that went
# and came, the outputs kokectl changed, the services' starts, exits and restarts; and the
# commands of its kokectl.log, beside the log, by exit code.
summarize_exercise() {
  local log=$1 commands
  awk '
    function service(line) {
      return match(line, / service=[^ ]+/) ? substr(line, RSTART + 9, RLENGTH - 9) : "?"
    }
    # The counts of each service in `counts`, in the order they first came.
    function listed(counts,   i, text) {
      for (i = 1; i <= n_services; i++) {
        if (services[i] in counts) text = text (text == "" ? "" : ", ") services[i] " " counts[services[i]]
      }
      return text == "" ? "none" : text
    }
    function seen(name) { if (!(name in known)) { known[name] = 1; services[++n_services] = name } }
    / kokewm_core::app::tty(::[a-z_]+)*: woke from a suspend( |$)/ { wakes++ }
    / kokewm_core::app::tty(::[a-z_]+)*: the head is back from the suspend( |$)/ { back++ }
    / WARN .*kokewm_core::app::tty(::[a-z_]+)*: the head is not back from the suspend; / { again++ }
    / kokewm_core::app::tty(::[a-z_]+)*: the flip pending across the suspend did not complete; / { abandoned++ }
    / kokewm_core::app::tty(::[a-z_]+)*: flip pending across a suspend for / { late_across++ }
    / kokewm_core::app::tty(::[a-z_]+)*: the head is powered off( |$)/ { off++ }
    / kokewm_core::app::tty(::[a-z_]+)*: the head is powered on( |$)/ { on++ }
    / kokewm_core::app::tty(::[a-z_]+)*: head disconnected( |$)/ { gone++ }
    / kokewm_core::app::tty(::[a-z_]+)*: head connected connector=/ { came++ }
    / kokewm_core::app::tty(::[a-z_]+)*: head connected with another monitor( |$)/ { gone++; came++ }
    / kokewm_core::app::tty(::[a-z_]+)*: the output changed( |$)/ { changed++; if (/ save=true( |$)/) saved++ }
    / kokewm_core::app::services: started client .*service=/ { seen(service($0)); started[service($0)]++ }
    / kokewm_core::app::services: service exited / { seen(service($0)); exited[service($0)]++ }
    / kokewm_core::app::ipc(::[a-z_]+)*: a restart was asked for over IPC / { seen(service($0)); asked[service($0)]++ }
    / kokewm_core::app::policy(::[a-z_]+)*: the policy did not answer a request in time( |$)/ { missed++ }
    / kokewm_core::app::census_curve: census at=exit / { census = $0; sub(/^.* census at=exit /, "", census) }
    END {
      printf "wakes from a suspend: %d; heads back: %d (driven again %d times); flips abandoned: %d; flips late across a suspend: %d\n",
        wakes, back, again, abandoned, late_across
      printf "heads powered off: %d, on: %d\n", off, on
      printf "monitors gone: %d, come: %d\n", gone, came
      printf "outputs changed by kokectl: %d (saved %d)\n", changed, saved
      printf "services started: %s; exited: %s; restarts asked: %s\n", listed(started),
        listed(exited), listed(asked)
      printf "policy requests FloatingPolicy answered in the host'"'"'s stead: %d\n", missed
      printf "census at the exit: %s\n", census == "" ? "none (no exit line)" : census
    }' "$log"
  commands=$(dirname "$log")/kokectl.log
  if [[ -r $commands ]]; then
    awk '
      /^[^ ]+ exit=[0-9]+ kokectl( |$)/ {
        n++
        code = substr($2, 6)
        if (code == 0) done++
        else if (code == 1) refused++
        else if (code == 2) typos++
        else unanswered++
      }
      END {
        printf "kokectl commands (kokectl.log): %d; exit 0: %d, refused: %d, typing errors: %d, unanswered: %d\n",
          n, done, refused, typos, unanswered
      }' "$commands"
  else
    echo "kokectl commands: none (no kokectl.log)"
  fi
}

# The summary of the stats file $1: each head's lines on their own (M2's heads write one
# file, each line beginning with output=NAME), in the order they first come (M1's name none),
# then all heads together. A flip is due when the frame before it flipped with work waiting,
# as tty_report counts them, except that this also skips the flip after a modeset line, and
# does not skip a flip still pending at a resume (only the log tells those): the gap after a
# modeset or an idle frame is no miss. Each missed vblank has its cause as tty_report's misses
# gives it (m3-plan 3 の 52, m5a-plan 3 の 20): the due vblank is the one after the flip
# before (the last line with a flip time), a step of the flips' vblanks apart, or a frame's
# target when it was planned under VRR (refresh=variable: missed when it flipped after the
# target and the interval, whatever the step); what a frame takes is its plan's estimate, or
# without one the GPU's window, the largest GPU time of the head's MISS_WINDOW lines before
# (none known: zero, counted), and MISS_MARGIN_NS; a damage (t_damage, or the render's start
# without one) after the due time less that is the client's (late-commit), else the miss is
# kokeWM's: its CPU's when its commit came at or after the due time, else its GPU's. A miss
# without a flip before it, or whose flip comes before that one's, is unclassified. The lines are taken in the file's
# order, a head driven again (its seq from 1) as the same head: tty_report sorts each
# instance by seq.
summarize_stats() {
  awk -v window="$MISS_WINDOW" -v margin="$MISS_MARGIN_NS" '
    # The cause of the miss of the line k of head o, the current line, counted in its array.
    function classify(o, k,   flip, step, due_t, gpu_window, j, arrival, deadline) {
      flip = f["t_frame_done"] + 0
      if (!(o in done_t) || done_vb[o] == "" || !("t_frame_done" in f) || flip < done_t[o]) {
        unclassified[o]++
        return
      }
      step = f["vblank_seq"] - done_vb[o]
      if (step <= 0) {
        unclassified[o]++
        return
      }
      if (f["refresh"] == "variable" && ("target" in f)) due_t = f["target"] + 0
      else due_t = done_t[o] + int((flip - done_t[o]) / step)
      if ("estimate" in f) {
        deadline = due_t - f["estimate"]
      } else {
        gpu_window = ""
        for (j = k - window; j < k; j++) {
          if (((o, j) in gpu) && (gpu_window == "" || gpu[o, j] > gpu_window)) gpu_window = gpu[o, j]
        }
        if (gpu_window == "") {
          no_window[o]++
          gpu_window = 0
        }
        deadline = due_t - gpu_window - margin
      }
      if (deadline < 0) deadline = 0
      arrival = ("t_damage" in f) ? f["t_damage"] + 0 : f["t_render"] + 0
      if (arrival > deadline) late[o]++
      else if (!("t_commit" in f) || f["t_commit"] + 0 >= due_t) cpu[o]++
      else gpu_late[o]++
    }
    function by_cause(late, cpu, gpu_late, unclassified, no_window) {
      return sprintf("late-commit %d, kokeWM\047s CPU %d, kokeWM\047s GPU %d; unclassified %d; no GPU time in the window %d",
        late, cpu, gpu_late, unclassified, no_window)
    }
    {
      delete f
      for (i = 1; i <= NF; i++) {
        eq = index($i, "=")
        f[substr($i, 1, eq - 1)] = substr($i, eq + 1)
      }
      o = ("output" in f) ? f["output"] : ""
      if (!(o in seen)) {
        seen[o] = 1
        outputs[++n] = o
      }
      k = ++lines[o]
      # The GPU window of a line spans the MISS_WINDOW lines before it.
      delete gpu[o, k - window - 1]
      if (("gpu_upload" in f) && ("gpu_scene" in f) && ("gpu_backdrop" in f) && ("gpu_encode" in f))
        gpu[o, k] = f["gpu_upload"] + f["gpu_scene"] + f["gpu_backdrop"] + f["gpu_encode"] \
          + f["gpu_capture"] + f["gpu_snapshot"] + f["gpu_layer"] + f["gpu_mip_gen"] + f["gpu_post"]
    }
    f["outcome"] == "submitted" { submitted[o]++ }
    ("in_fence" in f) { fence[o, f["in_fence"]]++ }
    f["gpu_done"] == "0" { not_done[o]++ }
    f["modeset"] == "1" { modesets[o]++ }
    ("vblank_seq" in f) {
      if (due_after[o] && f["modeset"] != "1") {
        due[o]++
        step = f["vblank_seq"] - last[o]
        if (f["refresh"] == "variable" && ("target" in f)) {
          late_flip = ("t_frame_done" in f) && f["t_frame_done"] + 0 > f["target"] + f["interval"]
        } else {
          late_flip = step > 1
        }
        if (late_flip) {
          missed[o]++
          classify(o, k)
        }
        if (step > max_step[o]) max_step[o] = step
      }
      last[o] = f["vblank_seq"]
      due_after[o] = f["work_at_done"] == "1" && f["modeset"] != "1"
    }
    !("vblank_seq" in f) { due_after[o] = 0 }
    # The flip before the next line: the last line with a flip time.
    ("t_frame_done" in f) {
      done_t[o] = f["t_frame_done"] + 0
      done_vb[o] = ("vblank_seq" in f) ? f["vblank_seq"] : ""
    }
    END {
      if (n == 0) outputs[++n] = ""
      for (i = 1; i <= n; i++) {
        o = outputs[i]
        named = o == "" ? "" : o ": "
        printf "%ssubmitted %d; in_fence pending %d, signaled %d, implicit %d; gpu_done=0 %d; modeset %d\n",
          named, submitted[o], fence[o, "pending"], fence[o, "signaled"], fence[o, "implicit"],
          not_done[o], modesets[o]
        printf "%smissed vblanks: %d of %d due flips (largest step of a due flip: %d)\n",
          named, missed[o], due[o], max_step[o]
        if (missed[o])
          printf "%smissed vblanks by cause (m3-plan 3 の 52): %s\n", named,
            by_cause(late[o], cpu[o], gpu_late[o], unclassified[o], no_window[o])
        all_late += late[o]
        all_cpu += cpu[o]
        all_gpu += gpu_late[o]
        all_unclassified += unclassified[o]
        all_no_window += no_window[o]
      }
      printf "all heads: missed vblanks by cause: %s; kokeWM\047s %d (s7a-baseline needs 0: m3-plan 2.1 の 9)\n",
        by_cause(all_late, all_cpu, all_gpu, all_unclassified, all_no_window), all_cpu + all_gpu
    }' "$1"
}

# The summary of a kokewm run in $1 for the run $2.
summarize_kokewm() {
  local dir=$1 run=$2
  if [[ -r $dir/stats.log ]]; then
    summarize_stats "$dir/stats.log"
  else
    echo "no stats"
  fi
  local unexpected
  unexpected=$(outside_the_allowlist "$dir/kokewm.log" "$run")
  echo "WARN and ERROR lines outside the allowlist: $(grep -c . <<<"$unexpected")"
  [[ -z $unexpected ]] || head -n 5 <<<"$unexpected"
  local line lines=('fencing supported=' 'scanout buffer ')
  # The heads of M2's runs make a chain each.
  [[ -z $session ]] || lines=()
  # A run KILLed on purpose has no exit summary.
  [[ $ends == kill ]] || lines+=(' exit status=')
  for line in "${lines[@]}"; do
    grep -m1 -F -e "$line" "$dir/kokewm.log" 2>/dev/null || echo "no line with '$line'"
  done
  [[ -z $session ]] || summarize_heads "$dir/kokewm.log"
  ! $run_config || summarize_exercise "$dir/kokewm.log"
  if $hdr; then
    # The last scanout buffer and connector color state: what DP-2 showed at the end, and
    # what the guard wrote at the exit.
    for line in 'scanout buffer ' 'connector color '; do
      grep -F -e "$line" "$dir/kokewm.log" 2>/dev/null | tail -n 1 | sed 's/^/last: /'
    done
    grep -E -e "$RESTORE_OK|$RESTORE_SKIPPED|$RESTORE_FAILED" "$dir/kokewm.log" 2>/dev/null ||
      echo "no color restore line (nothing to restore, or kokewm was killed)"
    kokewm_next_step "$rc" "$run" "$dir/kokewm.log"
  fi
  if $ended_by_signal; then
    echo "WARNING: kokewm ended on a signal (a way out): this run does not count"
  fi
  local build
  build=$(grep -m1 -o 'kokewm starting build=[^ ]*' "$dir/kokewm.log" 2>/dev/null)
  if [[ ${build#kokewm starting build=} != "$tree_id" ]]; then
    echo "WARNING: kokewm logged ${build:-no build}, not the tree's build $tree_id"
  fi
}

# What kokewm's log $1 of a run of M2's sessions set up by spec tells of the run: for its
# check, each monitor's EDID identity and the [[output]] of outputs.toml it matches; else how
# it ended, each chain's fencing and scanout buffer, the heads driven, refused and asked for
# again with implicit modifiers, and the round trips with the census after each resume.
summarize_heads() {
  local log=$1 monitors
  if [[ " ${args[*]} " == *" --tty-check "* ]]; then
    monitors=$(grep -o -E 'output identity .*' "$log" 2>/dev/null | sed 's/^output identity /  /')
    echo "monitors (connector, EDID identity, the [[output]] of outputs.toml that applies):"
    echo "${monitors:-  none named}"
    return
  fi
  local ending
  ending=$(grep -m1 -o -E "$ENDINGS" "$log" 2>/dev/null) || ending='no line tells'
  echo "how it ended: $ending"
  echo "fencing supported: $(grep -o -E ' fencing .*supported=[a-z]+' "$log" 2>/dev/null |
    sed 's/.*supported=//' | paste -sd ' ')"
  grep -o -E ' scanout buffer fourcc=[^ ]+ modifier=[^ ]+' "$log" 2>/dev/null | sort | uniq -c |
    sed 's/^ *\([0-9]*\)  *scanout buffer /scanout buffers (\1): /'
  driven=$HEAD_DRIVEN retry=$HEAD_RETRY refused=$HEAD_REFUSED awk '
    function field(name,   m) {
      if (!match($0, " " name "=[^ ]*")) return ""
      m = substr($0, RSTART + length(name) + 2, RLENGTH - length(name) - 2)
      gsub(/"/, "", m)
      return m
    }
    $0 ~ ENVIRON["driven"] {
      mhz = field("refresh_mhz")
      heads = heads sep field("connector") " " field("width") "x" field("height") "@" \
        sprintf("%d.%03d", int(mhz / 1000), mhz % 1000) " (" field("modifiers") ")"
      sep = ", "
    }
    $0 ~ ENVIRON["retry"] { retried = retried rsep field("connector"); rsep = ", " }
    $0 ~ ENVIRON["refused"] ||
      / (WARN|ERROR) .*kokewm_core::app::tty: the head(s)? cannot be driven/ { refused++ }
    / kokewm_core::app::actions: switching the VT | kokewm_core::app::tty: switching to VT / {
      switches++
    }
    / kokewm_core::app::tty: session paused( |$)/ { pauses++ }
    / kokewm_core::app::tty: session activated( [a-z_]+=|$)/ { resumes++ }
    / kokewm_core::app::tty: census after resume / {
      census = census csep (match($0, /changes=\[[^]]*\]/) ? substr($0, RSTART, RLENGTH) : "?")
      csep = ", "
    }
    END {
      printf "heads driven: %s\n", heads == "" ? "none" : heads
      printf "heads refused: %d; asked again with implicit modifiers: %s\n", refused,
        retried == "" ? "none" : retried
      printf "VT switches %d, pauses %d, resumes %d; census after resume: %s\n", switches,
        pauses, resumes, census == "" ? "none" : census
    }' "$log"
}

# Where the HDR run $2 of kokewm that ended with exit code $1, with its log $3, left DP-2:
#   restored  the guard put SDR back at kokewm's exit and read it back (RESTORE_OK)
#   failed    the guard's restore failed (RESTORE_FAILED)
#   skipped   the guard could not restore: the session was paused (RESTORE_SKIPPED)
#   kept      in HDR on purpose: leftover-make, KILLed (137)
#   signal    maybe in HDR: a signal ended kokewm (exit code above 128) with no restore, maybe
#             in the middle of a write
#   unknown   maybe in HDR: kokewm failed (exit code 1 to 128) with no restore line. A write
#             whose read-back failed is not logged, but the guard takes it as written: after
#             an HDR and its rollback to SDR both failed their read-back, the guard writes
#             nothing and the last line logged is an older SDR (a panic, 101, may also cut
#             the restore short)
#   hdr       maybe in HDR: exit code 0, no restore line, and kokewm's last color write was
#             not the SDR default, or it wrote none over the leftover HDR its start found
#             (leftover-start, or the max bpc 10 that leftover-make leaves)
#   sdr       in SDR: exit code 0, no restore line, and kokewm's last color write was the SDR
#             default, or it wrote none and found no leftover HDR
# The guard writes no restore line when the state it last wrote is the SDR default: after
# exit code 0 the log then tells what DP-2 shows.
color_after() {
  local rc=$1 run=$2 log=$3 last
  if grep -q -E "$RESTORE_FAILED" "$log" 2>/dev/null; then
    echo failed
  elif grep -q -E "$RESTORE_SKIPPED" "$log" 2>/dev/null; then
    echo skipped
  elif grep -q -E "$RESTORE_OK" "$log" 2>/dev/null; then
    echo restored
  elif [[ $run == leftover-make ]] && ((rc == 137)); then
    echo kept
  elif ((rc > 128)); then
    echo signal
  elif ((rc != 0)); then
    echo unknown
  else
    last=$(grep -E "$COLOR_WRITTEN" "$log" 2>/dev/null | tail -n 1)
    if [[ -n $last ]]; then
      if [[ $last =~ $SDR_WRITTEN ]]; then echo sdr; else echo hdr; fi
    elif [[ $run == leftover-start ]] || grep -q -E "$LEFTOVER_FOUND" "$log" 2>/dev/null; then
      echo hdr
    else
      echo sdr
    fi
  fi
}

# What to do after the HDR run $2 of kokewm ended with exit code $1, with its log $3: whether
# DP-2 may still show HDR (color_after) and what to do then.
kokewm_next_step() {
  local rc=$1 run=$2 log=$3
  local away="go to the desktop (Ctrl+Alt+F${desktop_vt:-2}), which writes its own colorimetry"
  case $(color_after "$rc" "$run" "$log") in
    failed)
      echo "next: kokewm could NOT put SDR back on $CONNECTOR: run scripts/tty-run.sh hdr-restore now, on this"
      echo "      VT (or $away); tell the agent" ;;
    skipped)
      echo "next: kokewm ended while its session was paused and could not put SDR back: run"
      echo "      scripts/tty-run.sh hdr-restore now, on this VT, or $away" ;;
    restored)
      if ((rc == 0)); then
        echo "next: kokewm put SDR back and read it back; go on"
      else
        echo "next: kokewm put SDR back and read it back, but exited with $rc; tell the agent"
      fi ;;
    kept)
      echo "next: $CONNECTOR stays in HDR on purpose (the console too) until the next run, leftover-start,"
      echo "      resets it: go on. To stop here instead, run scripts/tty-run.sh hdr-restore, or $away" ;;
    signal)
      echo "next: kokewm was ended by a signal (exit code $rc) before it could put SDR back: run"
      echo "      scripts/tty-run.sh hdr-restore now, on this VT, or $away; tell the agent" ;;
    unknown)
      echo "next: exit code $rc and no color restore line: $CONNECTOR may still be in HDR (a color write that failed its"
      echo "      read-back logs no line, so kokewm's log cannot tell): run scripts/tty-run.sh hdr-restore now, on this"
      echo "      VT, or $away; tell the agent" ;;
    hdr)
      echo "next: exit code $rc, no color restore line, and $CONNECTOR may still be in HDR (kokewm's last color"
      echo "      write was not the SDR default, or it wrote none over the leftover HDR its start found):"
      echo "      run scripts/tty-run.sh hdr-restore now, on this VT, or $away; tell the agent" ;;
    *)
      echo "next: $CONNECTOR is in SDR (the last color kokewm wrote was the SDR default, or it wrote none and found no"
      echo "      leftover HDR): nothing to put back; go on" ;;
  esac
}

# What the user is told when no run follows the run $1, which ended with exit code $2 (it
# was the last, or the runs stopped after it): the HDR that leftover-make keeps on purpose is
# reset only by a run after it.
after_the_last_run() {
  local run=$1 rc=$2
  if [[ $run == leftover-make ]] && ((rc == 137)); then
    echo "$CONNECTOR is still in HDR from leftover-make (the console too), and no leftover-start followed: run"
    echo "scripts/tty-run.sh leftover-start (its start resets it) or scripts/tty-run.sh hdr-restore now, on this"
    echo "VT, or go to the desktop (Ctrl+Alt+F${desktop_vt:-2}), which writes its own colorimetry."
  fi
}

# What to do after the probe run $2 ended with exit code $1, with its log $3 (the probe's
# exit codes: 0 done and restored, 1 ended early but restored, 2 usage, 3 not restored, 4
# refused before committing anything, 101 a panic; timeout gives 124 after its TERM and 137
# after its KILL). Where the exit code cannot tell, the log does: the probe writes
# "restore ok" only for a restore it read back.
probe_next_step() {
  local rc=$1 run=$2 log=$3
  case $rc in
    0)
      if [[ $run == hdr-restore ]]; then
        echo "next: Colorspace is Default and there is no HDR metadata (max bpc and VRR are left to the desktop); go on"
      else
        echo "next: the colorimetry is back as it was; go on"
      fi ;;
    1) echo "next: the probe ended early but put the colorimetry back; see hdr-probe.log for why, then tell the agent" ;;
    2) echo "next: the probe refused its command line (a bug of this script); tell the agent" ;;
    3)
      if [[ $run == hdr-restore ]]; then
        echo "next: the restore did not read back: run scripts/tty-run.sh hdr-restore once more;"
        echo "      if it fails again, Ctrl+Alt+F${desktop_vt:-2} (the desktop writes its own colorimetry at every"
        echo "      commit), power the monitor off and on if it shows no signal, and tell the agent"
      else
        echo "next: the colorimetry was NOT put back: run scripts/tty-run.sh hdr-restore now, on this VT"
      fi ;;
    4) echo "next: the probe refused and committed nothing; see hdr-probe.log for why, then tell the agent" ;;
    *)
      if grep -q '^restore ok ' "$log" 2>/dev/null; then
        echo "next: exit code $rc, but the probe restored and read back the colorimetry; tell the agent"
      elif grep -q '^restore not needed' "$log" 2>/dev/null; then
        echo "next: exit code $rc, but the probe had committed nothing; tell the agent"
      else
        echo "next: exit code $rc and no restore that read back: run scripts/tty-run.sh hdr-restore now, on this VT; tell the agent"
      fi ;;
  esac
}

# Whether the run set up by spec, $2, ended as planned with exit code $1 and kokewm's log $3:
# with 0, or 137 for a run KILLed on purpose (whose exit code 0 would mean it ended by itself,
# before its KILL); a run ended by the exit binding with 0 and the binding's line (not the
# TERM of its limit); an HDR run also only where DP-2 needs no hdr-restore after it (the guard
# put SDR back, DP-2 stayed in SDR, or leftover-make kept HDR on purpose). kokewm's exit code
# says nothing of the guard's restore.
ended_as_planned() {
  local rc=$1 run=$2 log=$3
  case $ends in
    kill) ((rc == 137)) || return 1 ;;
    binding) ((rc == 0)) && grep -q -E "$EXIT_BY_BINDING" "$log" 2>/dev/null || return 1 ;;
    *) ((rc == 0)) || return 1 ;;
  esac
  $hdr || return 0
  case $(color_after "$rc" "$run" "$log") in
    restored | sdr | kept) return 0 ;;
    *) return 1 ;;
  esac
}

# The ways out of the run set up by spec in directory $dir (the caller's), for the user,
# before it starts. S8-2's and S10-2's stop its kokewm by the PID it wrote (kokewm.pid), never
# by name (CP-M4-R1 S4-2).
ways_out() {
  if $real; then
    local pid_file=$PWD/$dir/kokewm.pid
    echo "   Wayfire is logged out: no VT shows a desktop. Ways out, in order:"
    echo "   1. Mod+Shift+E twice within 2 s: kokeWM ends, and every program in it (save first)."
    echo "   2. Ctrl+Alt+F4 shows VT 4: log in there; kokeWM ends with"
    echo "      kill -TERM \$(cat $pid_file)"
    echo "   3. If Ctrl+Alt+F4 does nothing within 2 s, kokeWM hangs: Alt+SysRq+R, then Ctrl+C at"
    echo "      once (type nothing else after Alt+SysRq+R: the keys reach this VT too); or"
    echo "      Alt+SysRq+R, Ctrl+Alt+F4, log in, the kill -TERM of 2; if kokeWM is still there"
    echo "      10 s later, kill -KILL \$(cat $pid_file)"
    if $hdr; then
      echo "   DP-2 shows HDR: back to SDR at once with kokectl output DP-2 hdr off (in the run's"
      echo "   foot; m5b-s10 1.3 の 1). Mod+Shift+E puts SDR back as kokeWM exits; after a kill"
      echo "   DP-2 may stay in HDR: scripts/tty-run.sh hdr-restore on this VT once kokeWM is gone."
    fi
    echo "   Back to Wayfire: when this script has ended, run systemctl --user stop"
    echo "   'xdg-desktop-portal*' (it does so itself when it ends), log out of this VT and start"
    echo "   Wayfire as you usually do."
  elif $hang; then
    echo "   The GPU hang starts $HANG_FIRST_AFTER s after kokeWM: the monitors may then freeze for up to"
    echo "   about half a minute, which is the plan, not a hang of kokewm. Wayfire is logged out:"
    echo "   no VT shows a desktop. Ways out, in order: wait (a minute after the hang window says"
    echo "   the GPU hang starts); Mod+Shift+E twice (the run's end); if nothing answers then,"
    echo "   Alt+SysRq+R, Ctrl+Alt+F4, log in and pkill -TERM -x kokewm (KILL after 10 s); the"
    echo "   same pkill over ssh. If the GPU stays wedged, reboot."
  elif [[ $kind == k0 ]]; then
    # The PID of the probe's file is signalled only once /proc/<pid>/exe is the probe
    # (J-1686, cp-m5a-2-review B4-2): a PID used again by another process is left alone.
    local stop
    stop="p=\$(cat $PWD/$dir/k0/kms-probe.pid) && [ \"\$(readlink /proc/\$p/exe)\" = \"\$(readlink -f $(k0_probe))\" ] && kill -TERM \$p || echo 'not the probe'"
    echo "   Ways out, in order: Ctrl+C or Esc on this VT (the probe reads the keys itself and puts"
    echo "   DP-2 back first); wait (at green it ends by itself within 60 s); from the desktop, this"
    echo "   line, which signals the PID of the probe's file only if it is the probe (shown"
    echo "   elsewhere, it touches nothing):"
    echo "     $stop"
    echo "   if no key answers, Alt+SysRq+R, Ctrl+Alt+F${desktop_vt:-<W>}, that line there and 10 s"
    echo "   later the same line with -KILL for -TERM (the seat is given back). If DP-2 looks wrong"
    echo "   after it, go to the desktop (Ctrl+Alt+F${desktop_vt:-<W>}), which modesets every"
    echo "   monitor again."
  elif [[ $kind == info ]]; then
    echo "   It only reads; it ends by itself."
  elif [[ $kind == probe ]]; then
    echo "   Ways out, in order: wait. ONLY while this VT is shown: Alt+SysRq+R then Ctrl+C"
    echo "   (the probe puts SDR back). Over ssh: pkill -TERM -x hdr-probe. Do not switch VTs"
    echo "   or use Alt+SysRq+K while it runs: the kernel then refuses its restore, or it is"
    echo "   killed without one. If that happened, run scripts/tty-run.sh hdr-restore on this"
    echo "   VT, or go back to the desktop, which writes its own colorimetry."
  elif $hdr && [[ $ends == binding ]]; then
    echo "   DP-2 goes dark for about 3 s at each switch between SDR and HDR. If it shows no"
    echo "   signal for 10 s or more after one, power the monitor off and on."
    ! $s10 ||
      echo "   Back to SDR at once: in foot, kokectl output DP-2 hdr off (m5b-s10 1.3 の 1)."
    echo "   Ways out, in order: Mod+Shift+E twice (the run's end; kokewm puts SDR back as it"
    echo "   exits); Ctrl+Alt+F${desktop_vt:-2} (the desktop, which writes its own colorimetry). If"
    echo "   Ctrl+Alt+F${desktop_vt:-2} does nothing within 2 s, kokewm hangs: ONLY while this VT is shown,"
    echo "   Alt+SysRq+R then Ctrl+C at once (kokewm puts SDR back and ends on a TERM while this"
    echo "   VT is shown; type nothing else after Alt+SysRq+R: the keys reach this VT too)."
    echo "   Every other way leaves DP-2 in HDR: a TERM while another VT is shown (pkill from"
    echo "   VT4, ssh, the agent), Alt+SysRq+K, the time limit's KILL. Then run"
    echo "   scripts/tty-run.sh hdr-restore on this VT, or go to the desktop. (Alt+SysRq+R on"
    echo "   the desktop's VT makes any later Ctrl+C there end the desktop: restart its session"
    echo "   before using Ctrl+C.)"
  elif $hdr; then
    echo "   DP-2 goes dark for about 3 s at each switch between SDR and HDR. If it shows no"
    echo "   signal for 10 s or more after one, wait for the run's end or power the monitor"
    echo "   off and on."
    echo "   Ways out, in order: wait. ONLY while this VT is shown: Alt+SysRq+R then Ctrl+C,"
    echo "   or ask the agent (kokewm puts SDR back and ends on a TERM while this VT is shown)."
    echo "   Every other way leaves DP-2 in HDR: a TERM while another VT is shown (pkill from"
    echo "   VT4, ssh, the agent), Alt+SysRq+K, the time limit's KILL. Then run"
    echo "   scripts/tty-run.sh hdr-restore on this VT, or go to the desktop, which writes its"
    echo "   own colorimetry (hdr-restore leaves max bpc at 10: the picture does not change,"
    echo "   and the next modeset of kokewm or the desktop puts it back). (Alt+SysRq+R on the"
    echo "   desktop's VT makes any later Ctrl+C there end the desktop: restart its session"
    echo "   before using Ctrl+C.)"
  elif [[ $ends == binding ]]; then
    echo "   Ways out, in order: Mod+Shift+E twice (the run's end); Ctrl+Alt+F${desktop_vt:-2} (the"
    echo "   desktop). If Ctrl+Alt+F${desktop_vt:-2} does nothing within 2 s, kokewm hangs: ONLY while"
    echo "   this VT is shown, Alt+SysRq+R then Ctrl+C at once (type nothing else after"
    echo "   Alt+SysRq+R: the keys reach this VT too); or Alt+SysRq+R, Ctrl+Alt+F4, log in and"
    echo "   pkill -TERM -x kokewm (KILL after 10 s). The same pkill over ssh; ask the agent."
    echo "   (Alt+SysRq+R on the desktop's VT makes any later Ctrl+C there end the desktop:"
    echo "   restart its session before using Ctrl+C.)"
  else
    echo "   Ways out, in order: wait. ONLY while this VT is shown, never on the desktop:"
    echo "   Alt+SysRq+R then Ctrl+C; or Alt+SysRq+R, Ctrl+Alt+F4, log in and"
    echo "   pkill -TERM -x kokewm (KILL after 10 s). The same pkill over ssh; ask the agent;"
    echo "   Alt+SysRq+K only while this VT is shown. (Alt+SysRq+R on the desktop's VT makes"
    echo "   any later Ctrl+C there end the desktop: restart its session before using Ctrl+C.)"
  fi
}

# Asks the user, before the first HDR run, to confirm that the monitor's HDR setting is on
# (S3 showed HDR only with it on; plan 12, decision 7); fails unless the answer is yes.
confirm_monitor_hdr() {
  echo
  echo "== Before the HDR runs: the monitor's HDR setting must be ON (in S3 the monitor showed"
  echo "   HDR only with it on). Check it in the monitor's menu now."
  flush_input
  # Ctrl+C here ends the script at once: nothing is set up yet.
  trap - INT
  local answer=
  read -r -p "   Is the monitor's HDR setting ON? Type yes and Enter (anything else stops here): " \
    answer || interrupted=true
  trap 'interrupted=true' INT
  ! $interrupted && [[ $answer == yes ]]
}

# Asks the user to type HANG before the GPU hang of run $1 (m3-plan 7.2): only the user's
# answer starts it.
confirm_hang() {
  hang_confirmed=
  echo
  echo "== Before $1: the GPU hang tool runs once while kokeWM runs. The monitors may freeze for"
  echo "   up to about half a minute while the kernel resets the hung work on the GPU."
  echo "   At worst the GPU stays wedged and the machine needs a reboot,"
  echo "   and other programs on the GPU lose their device too: leave no unsaved work anywhere."
  echo "   Wayfire and OBS are not running (the pre-checks said so); close the browsers too."
  flush_input
  # Ctrl+C here ends the script at once: nothing is set up yet.
  trap - INT
  local answer=
  read -r -p "   Type HANG and Enter to go on (anything else stops here): " answer ||
    interrupted=true
  trap 'interrupted=true' INT
  ! $interrupted && [[ $answer == HANG ]] || return 1
  hang_confirmed=$1
}

# S8-2's portals and imported variables (m4-plan 7.2, m3-plan 7.0's (b)) at $2 (before or
# after) the run in the directory $1: the portals stopped (portals-$2.txt keeps what
# systemctl said), the variables kokewm imports as the user's manager has them
# (imported-$2.txt; only those, not the rest of the environment).
portals_and_imports() {
  local dir=$1 when=$2
  systemctl --user stop 'xdg-desktop-portal*' >"$dir/portals-$when.txt" 2>&1
  systemctl --user show-environment 2>/dev/null | grep -E "$IMPORTED" >"$dir/imported-$when.txt"
  return 0
}

# Runs $1 in a new directory, after the run $2 that ended with exit code $3 (both empty for
# the first); sets rc, started (whether its command ran) and passed (whether it ended as
# planned).
run_one() {
  local run=$1 before=$2 before_rc=$3 stamp dir
  passed=false started=false
  stamp=$(date +%Y%m%d-%H%M%S)
  dir=$RUNS_DIR/$stamp-$run
  spec "$run" "$PWD/$dir"
  command_of "$PWD/$dir"
  echo
  echo "== $run: $what"
  echo "   directory: $dir"
  if [[ $kind == kokewm && " ${args[*]} " != *" --tty-check "* ]]; then
    if [[ -n $session ]]; then
      echo "   The three monitors go dark for a few seconds at its start (a modeset each) and at"
      echo "   each return from the desktop, which sets its outputs up again when you go to it."
    else
      echo "   All three monitors go dark while kokewm runs; DP-2 shows it after a modeset."
    fi
  fi
  if [[ $ends == binding ]]; then
    echo "   End it with Mod+Shift+E pressed twice within 2 s. Else a TERM ends it $limit s after"
    echo "   its start (which does not count as its end), within $(latest_end) s at the latest."
  else
    echo "   It ends by itself within $(latest_end) s of its start at the latest."
  fi
  ways_out
  # Keys typed while the previous run ended must not start this one.
  flush_input
  # Ctrl+C here ends the script at once (nothing is set up yet), still saying whether the run
  # before left DP-2 in HDR.
  trap 'echo; echo "stopped before $run."; after_the_last_run "$before" "$before_rc"; exit 130' INT
  if ! read -r -p "   Press Enter to start (Ctrl+C stops here). "; then
    interrupted=true
  fi
  trap 'interrupted=true' INT
  if $interrupted; then
    rc=130
    return
  fi
  echo "   started at $(date +%H:%M:%S); it ends by $(date -d "+$(latest_end) seconds" \
    +%H:%M:%S) at the latest"

  # A run's directory is its own: one a run set up in the same second made is not shared.
  mkdir -p -- "$RUNS_DIR" && mkdir -- "$dir" ||
    die "cannot create $dir (is it there already, from a run set up in the same second?)"
  cp "$SELF" "$dir/"
  printf '%q ' "${cmd[@]}" >"$dir/cmd.txt"
  echo >>"$dir/cmd.txt"
  local start_epoch
  start_epoch=$(date +%s)
  {
    echo "start: $(date --iso-8601=seconds) epoch=$start_epoch"
    echo "uptime: $(cat /proc/uptime)"
    clock_line
    echo "tree: $tree_id"
  } >"$dir/start.txt"
  snapshot_state >"$dir/state-before.txt"
  snapshot_session >"$dir/session-before.txt"

  env "${run_env[@]}" env | sort >"$dir/env.txt"
  rc=0
  local err_log=$dir/stderr.log why=
  # A run of M2's sessions: its session's configuration and its files, kept in its directory
  # as it reads them, and the subject's check of the configuration. A run of kokewm without a
  # session: its copy of the user's configuration, and the subject's check of the copy.
  if [[ -n $session ]]; then
    local home
    home=$(session_dir "$session")
    why=$(session_run_problem "$home" "$dir") || rc=1
  elif [[ $kind == kokewm ]]; then
    why=$(sessionless_run_problem "$PWD/$dir") || rc=1
  fi
  if [[ $kind == k0 ]] && ! write_probe_artifacts "$dir"; then
    rc=1 why="the run's artifacts cannot be recorded ($dir/artifacts.txt)"
  fi
  if [[ $kind == kokewm ]]; then
    err_log=$dir/kokewm.log
    # S8-2 and S10-2 run on the login's own runtime directory and session bus.
    if ! $real; then
      local rt=$PWD/$dir/rt
      ((${#rt} <= MAX_RUNTIME_DIR_LEN)) || die "the runtime directory $rt is too long for sockets"
      mkdir -m 0700 -- "$rt" || die "cannot create the runtime directory $rt"
      if ((rc == 0)) && ! start_bus "$rt" "$dir"; then
        rc=1 why="the session bus did not start (see $dir/dbus.log)"
      fi
    fi
  fi
  # S8-2 (m3-plan 7.0's (b)): the portals stopped before kokewm, which the session's clients
  # start again for it; the variables kokewm imports, as the user's manager had them.
  if ((rc == 0)) && $real; then
    portals_and_imports "$dir" before
  fi
  # A Ctrl+C, TERM or HUP after Enter, while the run was set up, still stops it here, told
  # as such whatever the setup said (a copy, a check or a bus it cut short).
  # A Ctrl+C reaches the copy's awk and subshells too, which end before they remove the part
  # file of a copy they cut short (a run without a session).
  if $interrupted; then
    rc=130 why='interrupted before the start'
    rm -f -- "$dir/config/config.toml.part"
  fi
  # s7-hang: its driver, which waits for kokewm to listen, or no run at all.
  if ((rc == 0)) && $hang && ! start_hang "$run" "$PWD/$dir" "$HANG_TOOL"; then
    rc=1 why="the GPU hang did not start (HANG typed for $run, the tool $HANG_TOOL built)"
  fi
  # A run that asks for the kernel's KMS lines: drm.debug set by its guard, or no run at all.
  if ((rc == 0)) && [[ -n $drm_debug ]] && ! drm_debug_hold "$drm_debug" "$dir"; then
    rc=1 why="drm.debug was not set to $drm_debug by its guard ($DRM_DEBUG_GUARD_LOG; scripts/tty-run.sh --drm-debug-guard $drm_debug prints the root command to type before this script)"
  fi
  ended_by_signal=false
  if ((rc == 0)); then
    start_hotplug "$dir/hotplug.log"
    ((suspends == 0)) || start_suspends "$PWD/$dir" "$suspends"
    ((losses == 0)) || start_losses "$PWD/$dir" "$losses"
    started=true
    local reaper=()
    [[ $kind != kokewm ]] || reaper=("$SUBJECT" --reap-leftovers "$dir/cleanup.txt" --)
    local out=stdout.log
    [[ $kind != info ]] || out=drm_info.json
    "${reaper[@]}" "${cmd[@]}" </dev/null >"$dir/$out" 2>"$err_log" || rc=$?
    end_record "$dir"
    ! $fingerprint || s9_fingerprint_compare "$(session_dir "$session")" "$dir"
    # S8-2: the portals stopped again before Wayfire may start, which keep kokeWM's desktop.
    ! $real || portals_and_imports "$dir" after
    # S8: the trial markers, proofs and quarantines the session's state holds after the run.
    [[ -z $s8 ]] || ls -A "$home/state/trial" >"$dir/trial-after.txt" 2>/dev/null
    stop_suspends
    stop_losses
    stop_hang "$PWD/$dir"
    hang_confirmed=
    # What was typed while it ran (after an Alt+SysRq+R) is dropped.
    flush_input
    # A way out (Ctrl+C, pkill, ssh, the agent) ends kokewm through its signal handling,
    # which may still exit with 0.
    if [[ $kind == kokewm ]] && grep -q -F ' exiting on a signal' "$err_log"; then
      ended_by_signal=true
    fi
  else
    echo "not started: $why" | tee "$dir/not-started.txt"
  fi
  echo "$rc" >"$dir/exit-code"
  # drm.debug let go right after the run: its guard sets it back (drm-debug.log).
  local drm_debug_back=true
  ! $drm_debug_held || drm_debug_release "$dir" || drm_debug_back=false
  if ended_as_planned "$rc" "$run" "$err_log" && drivers_completed "$dir" && $drm_debug_back
  then
    passed=true
  fi
  if [[ -n $session ]] && $ime; then
    drop_input_method_copies "$home" "$dir" ||
      echo "the copies of fcitx5's files in $home/xdg could not be removed: remove them by hand" >&2
  fi

  journalctl -k --since "@$start_epoch" --no-pager -o short-monotonic >"$dir/kernel.log" 2>&1
  desktop_log "$start_epoch" >"$dir/desktop.log"
  settle_state "$dir"
  stop_hotplug
  stop_bus
  # The kernel's CRTCs at this kokewm's start, for the routing gate of the runs after it.
  if [[ $kind == kokewm ]] && [[ -n $(kernel_routing "$dir/kokewm.log" 2>/dev/null) ]]; then
    routing_log=$PWD/$dir/kokewm.log
  fi
  snapshot_session >"$dir/session-after.txt"
  sync

  {
    echo "$run: exit code $rc"
    [[ ! -e $dir/artifacts.txt ]] || sed 's/^/artifacts: /' "$dir/artifacts.txt"
    if [[ -e $dir/not-started.txt ]]; then
      cat "$dir/not-started.txt"
    elif [[ $kind == kokewm ]]; then
      summarize_kokewm "$dir" "$run"
      [[ ! -e $dir/fingerprint.txt ]] ||
        echo "the desktop's fingerprint against the session's start: $(head -n 1 "$dir/fingerprint.txt")"
    elif [[ $kind == k0 ]]; then
      # Its next step decides whether S9a goes on (cp-m5a-4-review G4-3).
      k0_next_step "$rc" "$dir" || passed=false
    elif [[ $kind == info ]]; then
      echo "drm_info.json: $(wc -c <"$dir/drm_info.json") bytes"
    else
      cat "$dir/stdout.log"
      probe_next_step "$rc" "$run" "$dir/hdr-probe.log"
    fi
    if ! cmp -s "$dir/session-before.txt" "$dir/session-after.txt"; then
      echo "WARNING: the session's mounts or portal/gvfs processes changed:"
      diff "$dir/session-before.txt" "$dir/session-after.txt"
    fi
    if [[ -s $dir/cleanup.txt ]]; then
      echo "leftover clients were ended (cleanup.txt)"
    fi
    if [[ -e $dir/hotplug.log ]]; then
      echo "DRM hotplug events during the run: $(grep -c '^HOTPLUG=1' "$dir/hotplug.log")"
    fi
    if ((losses > 0)); then
      echo "GPU losses injected: $(grep -c -E ' loss [0-9]+ of ' "$dir/lost.log" 2>/dev/null)" \
        "of $losses, rebuilt: $(grep -c -E "$GPU_RECOVERED" "$err_log" 2>/dev/null)" \
        "(lost.log; the report gives each head's black time)"
    fi
    ! $hang || hang_summary "$dir" "$err_log"
    if $real && ! cmp -s "$dir/imported-before.txt" "$dir/imported-after.txt"; then
      echo "WARNING: the variables kokewm imports are not as before the run (imported-*.txt):"
      diff "$dir/imported-before.txt" "$dir/imported-after.txt"
      echo "put them back before Wayfire: systemctl --user unset-environment for each new one"
    fi
    ! $real || echo "the portals were stopped again; before you log in to Wayfire," \
      "run systemctl --user stop 'xdg-desktop-portal*' once more if this script was stopped"
    if ! drivers_completed "$dir"; then
      echo "a driver of the run did not do its part, so the run did not pass:" \
        "$(driver_ends "$dir" | paste -s -d ',' | sed 's/,/, /g')"
    fi
    grep -E -i 'flip_done timed out|FIFO underrun|\*ERROR\*' "$dir/kernel.log" | head -n 5 |
      sed 's/^/kernel: /'
    [[ ! -e $dir/drm-debug.log ]] || drm_debug_summary "$dir/drm-debug.log"
    if [[ $run == hdr-probe-commit || $run == hdr-toggle ]]; then
      echo "If you enabled drm.debug: sudo sh -c 'echo 0 > /sys/module/drm/parameters/debug'"
    fi
  } >"$dir/summary.txt" 2>&1
  cat "$dir/summary.txt"
}

dry_run_one() {
  local run=$1 dir=$RUNS_DIR/YYYYmmdd-HHMMSS-$1
  spec "$run" "$PWD/$dir"
  command_of "$PWD/$dir"
  echo
  echo "== $run: $what"
  if [[ $kind == kokewm ]] && ! $real; then
    echo "   directory: $dir (with rt/, kokewm's runtime directory and session bus)"
  else
    echo "   directory: $dir"
  fi
  case $ends in
    exit) echo "   ends by itself within $(latest_end) s" ;;
    kill)
      echo "   ends by itself within $(latest_end) s"
      echo "   KILLed at its limit on purpose: exit code 137 is its success" ;;
    binding)
      echo "   ends by the exit binding (Mod+Shift+E twice), else by a TERM within $(latest_end) s" ;;
  esac
  echo "   command: $(printf '%q ' "${cmd[@]}")"
  if [[ $kind == kokewm ]]; then
    echo "   under: $SUBJECT --reap-leftovers $dir/cleanup.txt -- (ends what kokewm leaves)"
  fi
  if round_trips "$run"; then
    echo "   (run) before it: the routing gate, journalctl -b _COMM=wayfire against the newest kokewm log"
  fi
  ! $hang ||
    echo "   runs the GPU hang tool once, $HANG_FIRST_AFTER s after kokewm listens, with its confirmation and the run's variable, KILLed after $HANG_TOOL_LIMIT s (hang_driver; its report, kokewm's lines about a loss and the kernel's counts go to hang.log and the summary)"
  [[ -z $drm_debug ]] ||
    echo "   holds drm.debug at $drm_debug while it runs: its guard ($DRM_DEBUG_GUARD, started as root before this script) sets it and sets back what it found after the run (drm-debug.log)"
  if $hdr || $real || [[ $kind == k0 ]]; then
    ways_out
  fi
  case $kind in
    k0) echo "   writes artifacts.txt (the build, the probe's sha256 and the one recorded beside it) before it starts; the probe writes k0/ (k0.json, summary.txt, k0.log, kms-probe.pid)" ;;
    info) echo "   writes drm_info.json (drm_info's output)" ;;
  esac
  if [[ -n $session ]]; then
    local first=false
    [[ -n ${sessions_shown[$session]:-} ]] || first=true
    sessions_shown[$session]=1
    ((suspends == 0)) ||
      echo "   suspends the machine $suspends times while kokewm runs (suspend_driver; sudo -n rtcwake -m no -s $SUSPEND_SECONDS, then systemctl suspend)"
    ((losses == 0)) ||
      echo "   injects a GPU loss $losses times while kokewm runs: the first $LOSSES_FIRST_AFTER s after kokewm listens, each next one $LOSS_PAUSE s after kokewm logged the rebuild of the one before (lost_driver; kokectl debug gpu-lost through the run's kokectl)"
    if $s10; then
      echo "   writes artifacts.txt (the build, its commit, kokewm's and kokectl's sha256, the configuration directory's sha256, the staged host's build and KokeSdkApi, Smithay's rev and the sha256 of kokeWM's patch, the staged policy host's sha256, the held packages' sha256 with their copy packages.txt, the test patterns' manifest's sha256) before it starts"
      echo "   (run) at the session's first run: the desktop's fingerprint (scripts/desktop-fingerprint.sh) into $(session_dir "$session" | sed "s|^$PWD/||")/fingerprint-before.txt"
      ! $fingerprint ||
        echo "   (run) after it: the desktop's fingerprint compared with the session's start (scripts/desktop-fingerprint.sh --compare), into fingerprint.txt"
    fi
    if $s11; then
      echo "   writes artifacts.txt (the build, its commit, kokewm's and kokectl's sha256, the configuration directory's sha256, the staged host's build and KokeSdkApi, Smithay's rev and the sha256 of kokeWM's patch, the staged policy host's sha256, the held packages' sha256 with their copy packages.txt, the waybar copy's config and style sha256) before it starts"
      echo "   (run) at the session's first run: the waybar copy of $(waybar_source) (read only; a dry run reads none of it) into $(session_dir "$session" | sed "s|^$PWD/||")/waybar/ (config with ext/workspaces in modules-center, style.css, source.sha256); each run refuses a changed source"
      if ! $real; then
        echo "   (run) at the session's first run: the desktop's fingerprint (scripts/desktop-fingerprint.sh) into $(session_dir "$session" | sed "s|^$PWD/||")/fingerprint-before.txt"
      fi
      ! $fingerprint ||
        echo "   (run) after it: the desktop's fingerprint compared with the session's start (scripts/desktop-fingerprint.sh --compare), into fingerprint.txt"
    fi
    if $accept; then
      echo "   writes artifacts.txt (the build, its commit, kokewm's and kokectl's sha256, the configuration directory's sha256, the staged host's build and KokeSdkApi, Smithay's rev and the sha256 of kokeWM's patch, the staged policy host's sha256, the acceptance's held packages' sha256 with their copy packages.txt) before it starts"
    fi
    if $s9; then
      echo "   writes artifacts.txt (the build, its commit, kokewm's and kokectl's sha256, the configuration directory's sha256, the staged host's build and KokeSdkApi, Smithay's rev and the sha256 of kokeWM's patch) before it starts"
      echo "   (run) at the session's first run: the desktop's fingerprint (scripts/desktop-fingerprint.sh) into $(session_dir "$session" | sed "s|^$PWD/||")/fingerprint-before.txt"
      ! $fingerprint ||
        echo "   (run) after it: the desktop's fingerprint compared with the session's start (scripts/desktop-fingerprint.sh --compare), into fingerprint.txt"
    fi
    if [[ -n $s8 ]]; then
      echo "   writes artifacts.txt (the build, its commit and kokewm's sha256, the configuration directory's sha256, the staged host's build and KokeSdkApi) before it starts, and trial-after.txt (the session's state/trial/) after it"
    fi
    ! $real ||
      echo "   before it and after it: systemctl --user stop 'xdg-desktop-portal*' (m3-plan 7.0's (b)), and the variables kokewm imports as your manager has them (imported-before.txt, imported-after.txt); no runtime directory or bus of its own"
    echo "   writes before it starts, then the subject checks the configuration (--check-config):"
    show_run_files "$(session_dir "$session")" "$PWD/$dir" "$first"
  elif [[ $kind == kokewm ]]; then
    echo "   (run) before it starts: copies config.toml and outputs.toml of $(user_config_dir) into $dir/config/ (a dry run reads none of it), each when it is there, links followed, with config.toml's [session] import_environment = false (the table added when it has none, config.toml made when there is none) and no [[startup]] program (startup = [] at its head); then the subject checks the copy (--check-config, into check-config.txt). kokewm reads only the copy and keeps no state and no cache"
  fi
}

main() {
  local dry=false
  case ${1:-} in
    --build-id)
      build_id
      return ;;
    --held-packages)
      held_packages
      return ;;
    --s10-packages)
      s10_packages
      return ;;
    --s11-packages)
      s11_packages
      return ;;
    --accept-packages)
      accept_packages
      return ;;
    --s10-return)
      [[ -z ${2:-} || ${2:-} == record ]] ||
        die "usage: scripts/tty-run.sh --s10-return [record]"
      tree_id=$(build_id) || die "cannot compute the build ID"
      s10_return "${2:-}"
      return ;;
    --s9-return)
      [[ -z ${2:-} || ${2:-} == record ]] ||
        die "usage: scripts/tty-run.sh --s9-return [record]"
      tree_id=$(build_id) || die "cannot compute the build ID"
      s9_return "${2:-}"
      return ;;
    --wf-reference)
      wf_reference_howto
      return ;;
    --drm-debug-guard)
      [[ ${2:-} =~ $DRM_DEBUG_NUMBER ]] ||
        die "usage: scripts/tty-run.sh --drm-debug-guard VALUE (drm.debug's categories while a run holds it, such as 0x4: KMS)"
      echo "Type this on this VT before scripts/tty-run.sh (sudo asks your password; the guard" \
        "waits in the background):"
      echo "  $(drm_debug_guard_line "$2")"
      return ;;
    --list)
      local scenario runs
      for scenario in $SCENARIOS; do
        runs=$(expand "$scenario" | paste -sd ' ')
        if [[ $runs == "$scenario" ]]; then
          echo "$scenario"
        else
          echo "$scenario: $runs"
        fi
      done
      return ;;
    --dry-run)
      dry=true
      shift ;;
  esac
  (($#)) || die "usage: scripts/tty-run.sh [--dry-run] SCENARIO... (--list shows the scenarios, --build-id, --s9-return)"

  local scenario runs=()
  for scenario in "$@"; do
    local expanded
    expanded=$(expand "$scenario") || die "no scenario $scenario (scenarios: $SCENARIOS)"
    mapfile -t -O "${#runs[@]}" runs <<<"$expanded"
  done

  # s7-hang ends S7 (m3-plan 7.2): it runs alone, with Wayfire logged out. S8-2's and S10-2's
  # runs run with Wayfire logged out too, apart from any run that keeps it on its VT.
  if ((${#runs[@]} > 1)); then
    local each parts=''
    for each in "${runs[@]}"; do
      spec "$each" ''
      ! $hang || die "$each runs alone (S7's last run, with Wayfire logged out): scripts/tty-run.sh $each"
      if $real; then parts+='2'; else parts+='x'; fi
    done
    [[ $parts != *2* || $parts != *x* ]] ||
      die "S8-2's and S10-2's runs run with Wayfire logged out, apart from the runs that keep it on its VT: scripts/tty-run.sh s8-2 (or s10-2)"
  fi

  tree_id=$(build_id) || die "cannot compute the build ID"
  media_dir=$(main_target)/$S10_MEDIA
  desktop_vt=$(find_desktop_vt) || desktop_vt=
  dry_run=$dry
  precheck "${runs[@]}"

  if $dry; then
    local run asked=false
    for run in "${runs[@]}"; do
      spec "$run" ''
      if $hdr && ! $asked; then
        asked=true
        echo
        echo "== before $run: asks the user to confirm that the monitor's HDR setting is ON"
      fi
      if $hang; then
        echo
        echo "== before $run: asks the user to type HANG (anything else stops before it)"
      fi
      dry_run_one "$run"
    done
    echo
    echo "the session snapshot each run compares before and after:"
    snapshot_session | sed 's/^/   /'
    echo
    if ((failed_checks)); then
      echo "dry run: $failed_checks pre-checks failed; a real run would not start"
      return 1
    fi
    echo "dry run: the pre-checks passed"
    return 0
  fi

  ((failed_checks == 0)) || die "$failed_checks pre-checks failed; nothing was started"
  session_stamp=$(date +%Y%m%d-%H%M%S)
  # The runs that suspend the machine use sudo's credentials cached on this VT before them.
  local run
  for run in "${runs[@]}"; do
    spec "$run" ''
    if ((suspends > 0)); then
      start_sudo_keepalive
      break
    fi
  done
  local status=0
  run_all "${runs[@]}" || status=$?
  stop_sudo_keepalive
  # What was typed while the last run ended must not reach the shell.
  flush_input
  return "$status"
}

# Runs the runs $@ in order, stopping at the first that does not end as planned; tells the
# user what to do then.
run_all() {
  local runs=("$@")
  # The last run whose command ran, and its exit code (what DP-2 shows comes from it).
  local i asked_monitor_hdr=false ran='' ran_rc='' gate
  # The way back: the desktop's VT, or none while the desktop is logged out (s7-hang).
  local back="Ctrl+Alt+F${desktop_vt:-?} returns to the desktop"
  [[ -n ${desktop_vt:-} ]] || back='log in to the desktop again on its VT'
  for ((i = 0; i < ${#runs[@]}; i++)); do
    ((i == 0)) || sleep 2
    spec "${runs[i]}" ''
    if $hdr && ! $asked_monitor_hdr; then
      asked_monitor_hdr=true
      if ! confirm_monitor_hdr; then
        echo
        echo "stopped before ${runs[i]}: the monitor's HDR setting was not confirmed. Turn it on"
        echo "in the monitor's menu, then run the HDR runs again (scripts/tty-run.sh s4-hdr, or"
        echo "${runs[i]} and the runs after it)."
        return 1
      fi
    fi
    if $hang && ! confirm_hang "${runs[i]}"; then
      echo
      echo "stopped before ${runs[i]}: HANG was not typed."
      return 1
    fi
    if round_trips "${runs[i]}"; then
      if ! gate=$(desktop_routing_gate "$routing_log"); then
        echo
        echo "stopped before ${runs[i]}, which goes to the desktop and back:"
        echo "$gate"
        after_the_last_run "$ran" "$ran_rc"
        return 1
      fi
      echo
      echo "$gate"
    fi
    run_one "${runs[i]}" "$ran" "$ran_rc"
    if $started; then
      ran=${runs[i]} ran_rc=$rc
    fi
    if ! $passed || $interrupted || $ended_by_signal; then
      echo
      echo "stopped after ${runs[i]} (exit code $rc). $back;"
      echo "tell the agent the directories under $RUNS_DIR (and $SESSIONS_DIR)."
      after_the_last_run "$ran" "$ran_rc"
      return 1
    fi
  done
  echo
  echo "done. $back; tell the agent the directories under"
  echo "$RUNS_DIR (and $SESSIONS_DIR) and what you saw."
  after_the_last_run "$ran" "$ran_rc"
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  main "$@"
fi
