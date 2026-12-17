#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# GPU tests and e2e (this machine only; needs the GPU). Usage:
#   scripts/check-gpu.sh [--tier T]           GPU tests of koke-gpu, koke-render and
#                                             kokewm-core, then e2e
#   scripts/check-gpu.sh [--tier T] -p PKG... [ARGS...]
#                                             only these packages (kokewm = e2e); the other
#                                             arguments go to `cargo nextest run`, e.g.
#                                             `-p koke-gpu --test spike_gate`
# The e2e tiers (m3-plan 3 の 43; scripts/e2e-tiers.sh): `--tier smoke`, at every
# checkpoint, runs only the smoke's e2e tests; `--tier full`, before the user's sessions,
# builds the second, third and fourth stages' compositors (scripts/tier2-subject.sh;
# scripts/tier3-subject.sh and scripts/tier4-subject.sh into the main checkout's target, which
# every worktree shares, each under a lock into its commit's directory, which `--out` names),
# runs every e2e test that is not ignored and then the heavy ignored
# ones of the full tier; `--tier s9`, S9's gate
# (m5a-plan 7.0), runs the full tier and then the scheduler's headless A/B (E2E_S9_GATE) on a
# subject of Cargo's session profile, the build S9 runs (m5a-plan 6.3). Without a tier, every
# e2e test that is not ignored. `--session-subject` runs the e2e on the session profile's
# subject (the A/B alone: `--session-subject -p kokewm --run-ignored only -E
# 'test(=headless_scheduler::headless_scheduler_ab)'`). The GPU tests run whole either way;
# the full tier (and S9's) then runs kokewm-core's heavy GPU measurements (GPU_FULL_IGNORED)
# alone, when kokewm-core's GPU tests are selected. The full and s9 tiers build those compositors
# from commits of the history before publication: they do not run in a clone of the published
# repository (README.md, 開発・テスト).
#
# Tests never see the desktop: the gate environment (scripts/gate-env.sh) gives them a
# runtime directory and a session bus address of their own and no display, and implicit
# Vulkan layers are disabled. The machine-wide limits (2 GPU tests, 1 e2e) are the lock files
# in KOKEWM_LOCK_DIR, the main checkout's target/locks even from a worktree. While
# target/locks/no-gpu is there (the user touches it for VR, a stream or a call; m3-plan 3 の
# 42) nothing starts: the script exits with 75. Heavy tests are #[ignore]d; run them with
# `--run-ignored only` after asking the user, or with the full tier.
set -euo pipefail
cd "$(dirname "$0")/.."
# No gate builds or runs the S7 acceptance run's GPU hang tool (m3-plan 7.2: feature s7-hang,
# example s7_hang): only scripts/tty-run.sh's hang run starts it, after the user typed HANG.
# Any argument that names it, in any case, is refused before anything is built, and so is
# --all-features, which would build its example without naming it.
for arg in "$@"; do
  if [[ ${arg,,} =~ s7[-_]hang ]]; then
    echo "check-gpu: refuses the argument '$arg': the GPU hang tool (s7-hang) runs only in" \
      "scripts/tty-run.sh's S7 run" >&2
    exit 2
  fi
  if [[ $arg == --all-features ]]; then
    echo "check-gpu: refuses --all-features: it would build the GPU hang tool's example" \
      "(feature s7-hang), which runs only in scripts/tty-run.sh's S7 run" >&2
    exit 2
  fi
done
# A runaway build or test is killed alone, not by the kernel's OOM killer (scripts/capped.sh).
[[ -n ${KOKEWM_CAPPED:-} ]] || exec scripts/capped.sh --mem 32G -- "$0" "$@"
source scripts/gate-env.sh
source scripts/test-features.sh
source scripts/e2e-tiers.sh
# No test writes its golden in place of comparing it (scripts/check.sh's note; AU-T-5).
unset KOKE_REGEN KOKE_UI_BLESS

common_target=$(realpath -m "$(git rev-parse --path-format=absolute --git-common-dir)/../target")
lock_dir=$common_target/locks
if [[ -e $lock_dir/no-gpu ]]; then
  echo "check-gpu: $lock_dir/no-gpu is there (target/locks/no-gpu: the user's VR, stream or" \
    "call): no GPU test or e2e starts; it starts once the user removes the file" >&2
  exit 75
fi
mkdir -p "$lock_dir" target/tmp
common=(env -u WAYLAND_DISPLAY -u DISPLAY -u WAYLAND_SOCKET
  VK_LOADER_LAYERS_DISABLE='~implicit~' VK_DRIVER_FILES=/usr/share/vulkan/icd.d/intel_icd.json
  TMPDIR="$PWD/target/tmp" KOKEWM_LOCK_DIR="$lock_dir")

packages=()
nextest_args=()
tier=
session_subject=false
while (($#)); do
  case $1 in
    -p | --package | --tier)
      (($# > 1)) || { echo "check-gpu: $1 needs a value" >&2; exit 2; } ;;&
    -p | --package) packages+=("$2"); shift 2 ;;
    --package=*) packages+=("${1#--package=}"); shift ;;
    --tier) tier=$2; shift 2 ;;
    --session-subject) session_subject=true; shift ;;
    *) nextest_args+=("$1"); shift ;;
  esac
done
case $tier in
  '' | smoke | full | s9) ;;
  *) echo "check-gpu: no tier $tier (smoke, full or s9)" >&2; exit 2 ;;
esac

# The nextest filterset of the e2e tests named in "$@" (module::test).
filterset() {
  local name sets=()
  for name in "$@"; do
    sets+=("test(=$name)")
  done
  local IFS='|'
  echo "${sets[*]}" | sed 's/|/ | /g'
}
((${#packages[@]})) || packages=(koke-gpu koke-render kokewm-core kokewm)

gpu_selection=()
gpu_features=()
run_e2e=false
for pkg in "${packages[@]}"; do
  if [[ $pkg == kokewm ]]; then
    run_e2e=true
    continue
  fi
  feature=$(tr ',' '\n' <<<"$GPU_TEST_FEATURES" | grep "^$pkg/" || true)
  [[ -n $feature ]] || { echo "check-gpu: $pkg has no GPU test feature" >&2; exit 2; }
  gpu_selection+=(-p "$pkg")
  gpu_features+=("$feature")
done

# 1) GPU tests
if ((${#gpu_selection[@]})); then
  "${common[@]}" cargo nextest run --offline "${gpu_selection[@]}" \
    --features "$(IFS=,; echo "${gpu_features[*]}")" "${nextest_args[@]}"
fi
# 1b) The full tier's heavy GPU measurements (GPU_FULL_IGNORED: kokewm-core's), run alone
#     after the others when kokewm-core's GPU tests are selected.
if [[ $tier == full || $tier == s9 ]] && [[ " ${gpu_selection[*]} " == *" -p kokewm-core "* ]]; then
  "${common[@]}" cargo nextest run --offline -p kokewm-core --features kokewm-core/gpu-tests \
    --run-ignored only -E "$(filterset "${GPU_FULL_IGNORED[@]}")" "${nextest_args[@]}"
fi

if $run_e2e; then
  # 2) The e2e subject: product features only, in its own target directory, so that feature
  #    unification never puts testkit into the kokewm under test. It logs the source tree's
  #    ID (`kokewm starting build=`, as tty-run.sh's subject), which ties e2e evidence to a tree.
  #    The scheduler's A/B judges the session profile's subject (m5a-plan 6.3), in the same
  #    target directory (target/e2e-subject/session/).
  build_id=$(scripts/tty-run.sh --build-id)
  echo "check-gpu: e2e subject build $build_id"
  debug_subject="$PWD/target/e2e-subject/debug/kokewm"
  session_bin="$PWD/target/e2e-subject/session/kokewm"
  subject=$debug_subject
  # With the kokectl that the e2e of `kokectl events` runs (KOKEWM_E2E_KOKECTL; m6-plan I3),
  # whichever subject the e2e runs.
  if $session_subject; then
    subject=$session_bin
    KOKEWM_BUILD_ID=$build_id CARGO_TARGET_DIR="$PWD/target/e2e-subject" \
      cargo build --offline --locked -p kokectl
  else
    KOKEWM_BUILD_ID=$build_id CARGO_TARGET_DIR="$PWD/target/e2e-subject" \
      cargo build --offline --locked -p kokewm -p kokectl
  fi
  if $session_subject || [[ $tier == s9 ]]; then
    KOKEWM_BUILD_ID=$build_id CARGO_TARGET_DIR="$PWD/target/e2e-subject" \
      cargo build --offline --locked --profile session -p kokewm
  fi
  # The WSI test client of e2e's ext_wsi (m5b-plan E1): kokewm-core's example on libwayland
  # (feature wsi-client), in a target directory of its own, so that no other build takes
  # wayland-client's libwayland backend through feature unification. The full tier runs its
  # e2e, and so may a run that names them.
  wsi_client="$PWD/target/e2e-wsi-client/debug/examples/wsi_client"
  if [[ $tier == full || $tier == s9 || " ${nextest_args[*]} " == *ext_wsi* ]]; then
    CARGO_TARGET_DIR="$PWD/target/e2e-wsi-client" \
      cargo build --offline --locked -p kokewm-core --example wsi_client --features wsi-client
  fi
  # S11's test client (kokewm-core's example `shell_client`, feature shell-client), whose
  # SIGTERM e2e (headless_shell_client_term, not ignored) runs it as the TTY does, in a target
  # directory of its own as the WSI client's, so that testkit never reaches the subject: for
  # each run of the tests not ignored (not the smoke's list, nor `--run-ignored only`).
  shell_client="$PWD/target/e2e-shell-client/debug/examples/shell_client"
  if [[ $tier != smoke && " ${nextest_args[*]} " != *" --run-ignored only "* &&
    " ${nextest_args[*]} " != *" --run-ignored=only "* ]]; then
    CARGO_TARGET_DIR="$PWD/target/e2e-shell-client" \
      cargo build --offline --locked -p kokewm-core --example shell_client --features shell-client
  fi
  # 3) e2e. A tolerated host composite anomaly passes its test, and nextest shows no output
  #    of a passing test: report the lines this run added to the e2e's anomaly log. The C#
  #    policy's e2e (nested_policy) runs the default host and the launcher (the host that
  #    builds a policy's source) scripts/check-cs.sh built.
  anomalies="$PWD/target/e2e-artifacts/host-composite-anomalies.log"
  seen=$({ wc -l <"$anomalies"; } 2>/dev/null || echo 0)
  status=0
  # The third and fourth stages' builds, which every worktree shares: each in the directory of
  # its commit that its script names (M8 R's C9-6).
  tier3=$(scripts/tier3-subject.sh --out)
  tier4=$(scripts/tier4-subject.sh --out)
  e2e=("${common[@]}" KOKEWM_E2E_BIN="$subject"
    KOKEWM_E2E_TIER2_BIN="$PWD/target/e2e-tier2-subject/debug/kokewm"
    KOKEWM_E2E_TIER3_BIN="$tier3/debug/kokewm"
    KOKEWM_E2E_TIER3_CS="$tier3/cs"
    KOKEWM_E2E_TIER4_BIN="$tier4/debug/kokewm"
    KOKEWM_E2E_TIER4_CS="$tier4/cs"
    KOKEWM_E2E_WSI_CLIENT="$wsi_client"
    KOKEWM_E2E_SHELL_CLIENT="$shell_client"
    KOKEWM_E2E_KOKECTL="$PWD/target/e2e-subject/debug/kokectl"
    KOKEWM_E2E_POLICY_HOST="$PWD/policy/Koke.Policy.Default/bin/Debug/net11.0/Koke.Policy.Default.dll"
    KOKEWM_E2E_POLICY_LAUNCHER="$PWD/policy/Koke.Policy.Launcher/bin/Debug/net11.0/Koke.Policy.Launcher.dll"
    cargo nextest run --offline -p kokewm --features e2e)
  case $tier in
    smoke) "${e2e[@]}" -E "$(filterset "${E2E_SMOKE[@]}")" "${nextest_args[@]}" || status=$? ;;
    full | s9)
      # The compositor of the contract's second stage (M5b's) for the matrix's (ii), which a
      # heavy test of the full tier runs (KOKEWM_E2E_TIER2_BIN), and the third stage's (M6's,
      # the user's m3) for the round trip of the user's rollback (KOKEWM_E2E_TIER3_BIN), with
      # that commit's C# launcher for the user's own policy source (KOKEWM_E2E_TIER3_CS); and
      # the fourth stage's (M7's, the user's installed m7) for the stage 5 matrix between M7
      # and M8 (KOKEWM_E2E_TIER4_BIN), with that commit's C# launcher, M7's SDK and default
      # package (KOKEWM_E2E_TIER4_CS).
      scripts/tier2-subject.sh
      scripts/tier3-subject.sh
      scripts/tier4-subject.sh
      "${e2e[@]}" "${nextest_args[@]}" || status=$?
      "${e2e[@]}" --run-ignored only -E "$(filterset "${E2E_FULL_IGNORED[@]}")" \
        "${nextest_args[@]}" || status=$?
      if [[ $tier == s9 ]]; then
        # The same run with the session profile's subject in KOKEWM_E2E_BIN.
        "${e2e[@]/#KOKEWM_E2E_BIN=*/KOKEWM_E2E_BIN=$session_bin}" --run-ignored only \
          -E "$(filterset "${E2E_S9_GATE[@]}")" "${nextest_args[@]}" || status=$?
      fi
      ;;
    *) "${e2e[@]}" "${nextest_args[@]}" || status=$? ;;
  esac
  if new=$(tail -n "+$((seen + 1))" "$anomalies" 2>/dev/null) && [[ -n $new ]]; then
    echo "check-gpu: warning: the e2e tolerated host composite anomalies ($anomalies):" >&2
    echo "$new" >&2
  fi
  exit "$status"
fi
