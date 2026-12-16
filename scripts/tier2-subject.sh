#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the compositor of the policy contract's second stage for the e2e of m6-plan K5's
# compatibility matrix (ii), a host of stages 2 and 3 with a kokeWM of stages 1 and 2
# (`nested_stages::nested_tier3_host_on_tier2_compositor`, which check-gpu.sh's full tier
# runs): M5b's kokewm, the tree of its last commit below (the M5b build that goes to `main`;
# its .proto is the frozen proto/kokewm/policy/v1/frozen/tier2.binpb's stage 2), exported with
# `git archive` into target/e2e-tier2-src and built there offline with product features only
# into target/e2e-tier2-subject, never into target/tty-subject or target/stage (m4-plan 6.5).
# The export is made again only when it holds another commit; cargo builds what changed.
# The commit is of the history before publication: a clone of the published repository lacks
# it, so the export stops there (README.md, 開発・テスト).
# Usage: scripts/tier2-subject.sh (no arguments); prints the binary's path.
set -euo pipefail
cd "$(dirname "$0")/.."
if (($#)); then
  echo "usage: scripts/tier2-subject.sh (no arguments); refuses '$1'" >&2
  exit 2
fi
commit=d6210dace75c61419daf1b598fd9feef26d49e67
src=$PWD/target/e2e-tier2-src
out=$PWD/target/e2e-tier2-subject
mark=$src/.kokewm-tier2-commit
if [[ $(cat "$mark" 2>/dev/null) != "$commit" ]]; then
  rm -rf "$src"
  mkdir -p "$src"
  git archive "$commit" | tar -x -C "$src"
  echo "$commit" >"$mark"
fi
(cd "$src" && CARGO_TARGET_DIR=$out cargo build --offline --locked -p kokewm)
echo "$out/debug/kokewm"
