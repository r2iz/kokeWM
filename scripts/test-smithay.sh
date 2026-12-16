#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Runs the vendored Smithay's unit tests of its DRM backend, where kokeWM's patch 13 (VRR
# without a modeset) has its tests against fake TEST_ONLY commits and patch 23 those of the
# plane destination on a turned output, and of ext-foreign-toplevel-list, whose list kokeWM
# serves (app::toplevel_list) and whose upstream fix 023b78b came with the M5b bump, and of
# xdg-shell's positioner, where patch 22 (a positioner outside 32-bit coordinates) has its
# tests, and of the renderer utils, where patch 23 has those of a surface's damage
# (third_party/smithay/README.md).
#
# Smithay is no workspace member and has dev-dependencies, so cargo refuses to test it by
# name ("cannot be tested because it requires dev-dependencies"). Nor can it be a member of
# a workspace of its own: offline, cargo cannot lock its optional dependencies that kokeWM
# does not use (pixman, winit). So the crate is copied under target/ without its
# dev-dependencies, examples and benches (the files that use them are not vendored), as the
# path dependency (backend_drm, backend_gbm, under which the DRM compositor builds, and
# wayland_frontend only, and excluded from the members) of
# an empty package in a workspace of its own with the workspace's lock and its drm-ffi and
# wayland-backend patches, and tested there by name, offline. Copies keep their mtimes, so an unchanged tree is not
# built again. Run by scripts/check.sh; takes no arguments.
set -euo pipefail
cd "$(dirname "$0")/.."
if (($#)); then
  echo "usage: scripts/test-smithay.sh (no arguments)" >&2
  exit 2
fi
root=$PWD
work=$root/target/smithay-tests

# Replaces $2 with $1 only when they differ, keeping the mtime of an unchanged file.
install_if_changed() {
  if cmp -s "$1" "$2"; then
    rm "$1"
  else
    mv "$1" "$2"
  fi
}

mkdir -p "$work/smithay" "$work/src"
rm -rf "$work/smithay/src"
cp -a third_party/smithay/src third_party/smithay/build.rs third_party/smithay/LICENSE.txt \
  third_party/smithay/test_gbm_bo_create_with_modifiers2.c \
  third_party/smithay/test_gbm_bo_get_fd_for_plane.c "$work/smithay/"
# Smithay's own [workspace] (members not vendored), dev-dependencies, examples and benches go.
awk '
  /^\[/ { skip = ($0 ~ /^\[(workspace|dev-dependencies)\]$/ || $0 ~ /^\[\[(example|bench)\]\]$/) }
  !skip
' third_party/smithay/Cargo.toml >"$work/smithay/Cargo.toml.new"
install_if_changed "$work/smithay/Cargo.toml.new" "$work/smithay/Cargo.toml"
cat >"$work/Cargo.toml.new" <<MANIFEST
[package]
name = "smithay-tests"
version = "0.0.0"
edition = "2024"
publish = false

[dependencies]
smithay = { path = "smithay", default-features = false, features = ["backend_drm", "backend_gbm", "wayland_frontend"] }

[workspace]
exclude = ["smithay"]

[patch.crates-io]
drm-ffi = { path = "$root/third_party/drm-ffi" }
wayland-backend = { path = "$root/third_party/wayland-backend" }
MANIFEST
install_if_changed "$work/Cargo.toml.new" "$work/Cargo.toml"
[[ -e $work/src/lib.rs ]] || : >"$work/src/lib.rs"
cp Cargo.lock "$work/Cargo.lock.new"
install_if_changed "$work/Cargo.lock.new" "$work/Cargo.lock"

cargo test --offline --manifest-path "$work/Cargo.toml" -p smithay --lib -- backend::drm:: \
  backend::renderer::utils:: wayland::foreign_toplevel_list:: wayland::shell::xdg::
