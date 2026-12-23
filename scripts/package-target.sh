#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The two native GNU/Linux hosts for system-install and its license bundle.
package_target() {
  local arch
  arch=$(uname -m) || return
  case $arch in
    x86_64|aarch64) printf '%s-unknown-linux-gnu\n' "$arch" ;;
    *) printf 'unsupported native package architecture: %s\n' "$arch" >&2; return 2 ;;
  esac
}
