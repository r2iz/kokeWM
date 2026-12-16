#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Quality gate without a GPU: run before every commit.
# The project's required checks are the workspace tests, fmt and clippy; the rest are
# stricter additions. GPU tests and e2e run in scripts/check-gpu.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
# No gate builds or runs the S7 acceptance run's GPU hang tool (m3-plan 7.2: feature s7-hang,
# example s7_hang): only scripts/tty-run.sh's hang run starts it, after the user typed HANG.
# Any argument that names it, in any case, is refused before anything is built.
for arg in "$@"; do
  if [[ ${arg,,} =~ s7[-_]hang ]]; then
    echo "check: refuses the argument '$arg': the GPU hang tool (s7-hang) runs only in" \
      "scripts/tty-run.sh's S7 run" >&2
    exit 2
  fi
done
# It takes no other argument either (Codex's C4-09): one it would pass over, --all-features
# among them, is a usage error, not a gate run as if it had not been given.
if (($#)); then
  echo "usage: scripts/check.sh (no arguments); refuses '$1'" >&2
  exit 2
fi
# A runaway build or test is killed alone, not by the kernel's OOM killer (scripts/capped.sh).
[[ -n ${KOKEWM_CAPPED:-} ]] || exec scripts/capped.sh --mem 32G -- "$0" "$@"
# Nothing the gate runs (tests, doctests, build scripts) reaches the user's desktop session:
# a runtime directory and a session bus of its own, and no display (scripts/gate-env.sh).
source scripts/gate-env.sh
source scripts/test-features.sh
# No test writes its golden in place of comparing it: the goldens' writers are for one test
# run by hand, never for a gate (AU-T-5).
unset KOKE_REGEN KOKE_UI_BLESS
cargo test --offline --workspace
# The vendored drm-ffi is no workspace member: its own tests (the two-call ioctls against a
# fake kernel; third_party/drm-ffi/README.md) run by name.
cargo test --offline -p drm-ffi
# Nor is the vendored Smithay, which cargo will not test by name: its DRM backend's unit tests
# (patch 13's rule against fake TEST_ONLY commits; patch 23's plane destination on a turned
# output), ext-foreign-toplevel-list's, xdg-shell's positioner's (patch 22) and the renderer
# utils' surface damage (patch 23) run on a copy (scripts/test-smithay.sh).
scripts/test-smithay.sh
# The e2e crate's own unit tests: its oracles (the configure/ack order, the pacing rules,
# the wire, stats and kokewm logs, images, deadlines) need neither a GPU nor sway. The tests
# that start a session are named nested_*, headless_*, fixture_* or ext_* (an outside
# application in kokewm's headless backend) and run in check-gpu.sh; without
# KOKEWM_LOCK_DIR and KOKEWM_E2E_BIN one that is named otherwise fails here at its start.
env -u KOKEWM_LOCK_DIR -u KOKEWM_E2E_BIN \
  cargo test --offline -p kokewm --features e2e --test e2e -- --skip ::nested_ --skip ::fixture_ \
  --skip ::headless_ --skip ::ext_
# S11's test client's own unit tests (m6-s11 3: the screenshot portal's calls on a private
# session bus, which kokewm-core's testkit cannot make: it never uses zbus).
cargo test --offline -p kokewm-core --features shell-client --example shell_client
# The cost weights' evidence tool holds each of its patterns to the argument its name gives
# (CX2-3's self-check; it times nothing with --check), so that it cannot drift back to
# measuring another argument unnoticed (T3-7).
cargo run --offline -p koke-ir --example cost_weights -- --check
cargo fmt --all --check
cargo clippy --offline --workspace --all-targets -- -D warnings
# Compiles and lints the test-support code (GpuTestEnv, SecondDevice, GpuSlot, gpu_tests,
# spike_gate, e2e) without running it. Needs libgbm and the Vulkan headers, not a GPU.
cargo clippy --offline --workspace --all-targets --features "$TEST_FEATURES" -- -D warnings
# kokewm-core as the product builds it: the lines above build its dev-dependencies, which turn
# its testkit feature on, so a cfg(feature = "testkit") slip shows only here (J-6364).
cargo clippy --offline -p kokewm-core --lib -- -D warnings
scripts/check-deps.sh
# No code or script injects input into a real seat or the user's desktop (M2 plan, 5 章).
scripts/check-forbidden.sh
# Every source file names its license: its SPDX tag, or REUSE.toml (ADR-001, m3-plan Z10);
# and every file's license is its area's: MIT on the policy author's side, GPL-3.0-or-later
# elsewhere (ADR-001's 2026-12-10 addendum).
scripts/check-spdx.sh
# The vendored Smithay carries its recorded patch: every hunk applies in reverse
# (third_party/smithay/README.md). Only that; whether the tree is exactly the pinned rev plus
# the patch is checked at each bump, by applying the patch to the rev's export (step 4 of the
# README's bump procedure).
patch --dry-run --reverse --force --silent -p1 -d third_party/smithay <third_party/smithay/kokewm.patch
# Its patch and README are of the rev Cargo.toml pins: a bump changes all three (ADR-025).
smithay_rev=$(sed -n 's/^smithay = {.* rev = "\([0-9a-f]\{40\}\)".*/\1/p' Cargo.toml)
if ! grep -qF "of Smithay ${smithay_rev:?} " < <(head -n 1 third_party/smithay/kokewm.patch) ||
  ! grep -qF "rev \`$smithay_rev\`" third_party/smithay/README.md; then
  echo "third_party/smithay is not of the pinned Smithay rev $smithay_rev" >&2
  exit 1
fi
# So does the vendored drm-ffi, its hunks applying in reverse (third_party/drm-ffi/README.md).
patch --dry-run --reverse --force --silent -p1 -d third_party/drm-ffi <third_party/drm-ffi/kokewm.patch
# And the vendored wayland-backend (third_party/wayland-backend/README.md), which the lock
# resolves wayland-backend to alone: a wayland-rs or Smithay bump that asks for another version
# would leave the [patch] unused (cargo only warns) and its fix out.
patch --dry-run --reverse --force --silent -p1 -d third_party/wayland-backend \
  <third_party/wayland-backend/kokewm.patch
backend_lock=$(awk '/^\[\[package\]\]$/ { name = "" } /^name = / { name = $3 }
  name == "\"wayland-backend\"" && /^(version|source) = / { print }' Cargo.lock)
if [[ $backend_lock != 'version = "0.3.17"' ]]; then
  echo "Cargo.lock does not resolve wayland-backend to third_party/wayland-backend alone:" \
    "$backend_lock" >&2
  exit 1
fi
# The shell scripts (tty-run.sh runs on a VT, where a syntax error is costly).
for script in scripts/*.sh; do bash -n "$script"; done
shellcheck -x -S warning scripts/*.sh
