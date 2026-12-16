#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Fails when code, a script or a configuration file in the repository uses a way to inject
# input into a real seat or into the user's desktop: the kernel's uinput, evdev nodes
# (/dev/input/), a crate or library that opens them (evdev, evdev-rs, libevdev,
# input-linux), ydotool and its daemon, evemu, wtype, or X's XTest (xdotool, xte, libXtst,
# x11rb's xtest) (docs/design/m2-plan.md, 5 章 and 6.5). Tests inject input only into the
# e2e harness's own headless host, through kokewm-core's testkit::host_input guard.
# Scanned: the whole tree but target/ and .git, the committed spikes under
# docs/research/evidence included; of it, source files, configuration files and build files
# (Makefiles, MSBuild's and other XML, desktop entries, systemd units and D-Bus service
# files, udev rules, pacman's PKGBUILD and install scripts) by name, and any file that
# starts with `#!`. Not scanned: prose (Markdown) and recorded output (logs, data).
# Names match in any case, from a character that is no letter or digit on (libevdev_uinput_*
# and UInput hold uinput, XTestFakeKeyEvent holds xtest, ViewType holds no wtype, nextest no
# xtest); evdev and xte end at one too (EVDEV_OFFSET is not the crate, context holds no xte).
# Comment lines may name these tools (to say they are not used); code may not. The fenced
# blocks of Rust doc comments are code: `cargo test` runs them as doctests.
#   scripts/check-forbidden.sh [ROOT]     ROOT defaults to the workspace
set -euo pipefail
root=${1:-"$(dirname "$0")/.."}
cd "$root"

# The bracketed letters keep these patterns from matching their own text.
pattern='(^|[^[:alnum:]])(u[i]nput|w[t]ype|y[d]otool|e[v]emu|libe[v]dev|i[n]put[-_]linux'
pattern+='|x[d]otool|x[t]est)'
pattern+='|(^|[^[:alnum:]_])(e[v]dev(_rs|_sys)?|x[t]e)([^[:alnum:]_]|$)|/dev/i[n]put'

# The comment marker of a file that is scanned; fails for a file that is not.
comment_marker() {
  local file=$1 magic=
  case $file in
    *.rs | *.c | *.h | *.cc | *.cpp | *.cs | *.proto | *.js | *.ts) echo '//' ;;
    *.sh | *.bash | *.py | *.toml | *.cfg | *.conf | *.ini | *.yaml | *.yml | config | */config)
      echo '#' ;;
    Makefile | */Makefile | *.mk) echo '#' ;;
    *.desktop | *.service | *.socket | *.rules | PKGBUILD | */PKGBUILD | *.install) echo '#' ;;
    *.csproj | *.props | *.targets | *.xml) echo '<!--' ;;
    *)
      { IFS= read -r -n 2 magic <"$file"; } 2>/dev/null || true
      [[ $magic == '#!' ]] && echo '#'
      ;;
  esac
}

# FILE line for line, with its comment lines blanked out. A comment line starts with
# COMMENT; with `//`, a `///` or `//!` doc line inside a fenced block (``` or ~~~) is code.
code_of() {
  LC_ALL=C awk -v comment="$2" '
    {
      text = $0
      sub(/^[[:space:]]+/, "", text)
      code = index(text, comment) != 1
      if (comment == "//" && text ~ /^\/\/[\/!]/) {
        prose = substr(text, 4)
        sub(/^[[:space:]]+/, "", prose)
        if (prose ~ /^(```|~~~)/) fenced = !fenced
        else code = fenced
      }
      print code ? $0 : ""
    }' "$1"
}

status=0
while IFS= read -r -d '' file; do
  file=${file#./}
  comment=$(comment_marker "$file") || continue
  while IFS= read -r hit; do
    echo "check-forbidden: $file:$hit" >&2
    status=1
  done < <(code_of "$file" "$comment" | grep -niE -- "$pattern" || true)
done < <(find . \( -name target -o -name .git \) -prune -o -type f -print0 | sort -z)

if ((status)); then
  echo "check-forbidden: input injection outside the e2e harness's host (see the header)" >&2
else
  echo "check-forbidden: ok"
fi
exit "$status"
