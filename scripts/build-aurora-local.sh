#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the local ARM64 desktop. Installation and session restart are separate.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -m) == aarch64 ]]
export RUSTC_WORKSPACE_WRAPPER="$PWD/scripts/aurora-rustc.sh"
cargo build --release --locked -p kokewm -p kokectl
for exe in target/release/kokewm target/release/kokectl; do
    objdump -d "$exe" | awk '$3 == "ldp" && $4 == $5 {print; bad=1} END {exit bad}'
done
cargo test --release --locked -p koke-dbus idle_holds
