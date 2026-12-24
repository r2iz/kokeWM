#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Rust 1.100.1 / LLVM 23 emitted ldp x8,x8 in the arm64 idle-hold watcher.
# Restrict the workaround to this crate so the renderer retains load pairing.
case " $* " in
    *" --crate-name koke_dbus "*) set -- "$@" -Cllvm-args=-aarch64-enable-ldst-opt=false ;;
esac
exec "$@"
