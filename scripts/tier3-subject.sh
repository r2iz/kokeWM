#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the compositor of the policy contract's third stage for the e2e of the user's move
# between M6 and M7 (m7-plan chapter 6's F: `nested_effects_source::nested_m7_m6_m7_round_trip`,
# which check-gpu.sh's full tier runs, and stage 2's matrix (ii)): M6's kokewm, the tree of the
# commit the user's installed session runs (the m3 branch's M6 close; its .proto is the frozen
# proto/kokewm/policy/v1/frozen/tier3.binpb's stage 3). It is exported with `git archive` into
# the main checkout's target/e2e-tier3-src/COMMIT and built there offline with product
# features only into target/e2e-tier3-subject/COMMIT: never into target/tty-subject, an
# installed tree or a worktree's own target. The commit is fixed, so every worktree shares the
# one build (its source is not the worktree's). Without the registry's crates in Cargo's
# offline cache it stops with cargo's error (nothing is downloaded).
# The same commit's C# launcher (the host that builds the user's policy source, and its
# built-in default policy) is built beside it for the rollback with the user's own policy
# (`nested_effects_source::nested_m7_m6_m7_round_trip_with_the_users_policy`): the export's
# policy/ and data/ are copied into target/e2e-tier3-subject/COMMIT/cs, restored from the local
# NuGet cache alone (an empty source, the export's nuget.config and its lock files in locked
# mode, and no feed of the caller's MSBuild variables, as scripts/check-cs.sh does) and built
# there; a package missing from the cache stops it with NuGet's error (nothing is downloaded).
# Two runs at once (the full tiers of two worktrees) neither build it at once nor change a
# build another worktree's e2e runs (M8 R's C9-6): the build runs under the lock
# target/locks/tier3-subject.lock (its commands without the lock's fd), into the commit's own
# directories, and marks its directory .ready once complete; a ready build is never changed.
# One left without the mark (stopped midway) is made again by the next run: the export and
# the C# build anew, cargo's build from where it stopped.
# The commit is of the history before publication: a clone of the published repository lacks
# it, so the export stops there (README.md, 開発・テスト).
# Usage: scripts/tier3-subject.sh [--out]; prints the binary's path. With --out it builds
# nothing and prints the build's directory (its debug/kokewm and cs/), which check-gpu.sh
# names to the e2e.
set -euo pipefail
cd "$(dirname "$0")/.."
if (($# > 1)) || { (($#)) && [[ $1 != --out ]]; }; then
  [[ $1 == --out ]] && shift
  echo "usage: scripts/tier3-subject.sh [--out]; refuses '$1'" >&2
  exit 2
fi
commit=c9698c24c6cbd1da845709b7a97dea18e0e28982
target=$(realpath -m "$(git rev-parse --path-format=absolute --git-common-dir)/../target")
src=$target/e2e-tier3-src/$commit
out=$target/e2e-tier3-subject/$commit
if (($#)); then
  echo "$out"
  exit 0
fi
# shellcheck source=scripts/policy-host.sh
source scripts/policy-host.sh
mkdir -p "$target/locks"
exec 9>"$target/locks/tier3-subject.lock"
flock 9
if [[ ! -e $out/.ready ]]; then
  rm -rf "$src" "$out/cs"
  mkdir -p "$src"
  git archive "$commit" 9>&- | tar -x -C "$src" 9>&-
  (cd "$src" && CARGO_TARGET_DIR=$out cargo build --offline --locked -p kokewm >&2) 9>&-

  cs=$out/cs
  mkdir -p "$cs/empty-feed" "$cs/tmp"
  cp -R "$src/policy" "$cs/policy"
  cp -R "$src/data" "$cs/data"
  export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE=1
  export MSBUILDDISABLENODEREUSE=1 DOTNET_CLI_USE_MSBUILD_SERVER=0 TMPDIR=$cs/tmp
  launcher=Koke.Policy.Launcher/Koke.Policy.Launcher.csproj
  (cd "$cs/policy" && policy_host_drop_nuget_feeds &&
    dotnet restore "$launcher" --source "$cs/empty-feed" --configfile nuget.config \
      --locked-mode --disable-build-servers >&2 &&
    dotnet build "$launcher" --no-restore --disable-build-servers \
      -p:UseSharedCompilation=false >&2) 9>&-
  touch "$out/.ready"
fi
echo "$out/debug/kokewm"
