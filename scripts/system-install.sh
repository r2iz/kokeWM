#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Builds kokeWM from this tree and installs it under /usr, for a package: the packagers'
# entry, one step for each of a PKGBUILD's prepare(), build() and package()
# (docs/design/system-install-plan.md). The user's own install of a commit under ~/.local is
# scripts/install-session.sh. Usage, from any directory:
#   scripts/system-install.sh fetch
#       prepare(), online: the crates of Cargo.lock (cargo fetch --locked) and the packages of
#       the C# policy host, Koke.Policy.Launcher, from nuget.org alone and locked
#       (scripts/stage.sh's stage_restore)
#   KOKEWM_BUILD_ID=ID scripts/system-install.sh build
#       build(), offline: kokewm and kokectl in the session profile (Cargo.toml: optimized,
#       with the overflow checks and debug assertions kept), frozen, for
#       the native x86_64 or aarch64 GNU/Linux triple (--target: the notices bundle's, whatever
#       CARGO_BUILD_TARGET or a build.target of cargo's configuration say), with the build ID
#       ID and the install paths /usr/share/kokewm and /usr/lib/kokewm built in, without the
#       caller's RUSTC_WRAPPER, CARGO_BUILD_RUSTC_WRAPPER, RUSTC_WORKSPACE_WRAPPER and
#       CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER (a build.rustc-wrapper or a
#       build.rustc-workspace-wrapper of a cargo configuration file still applies), into
#       target/system/cargo whatever CARGO_TARGET_DIR or cargo's configuration say (kokewm and
#       kokectl in target/system/cargo/<triple>/session); then
#       the skel and the policy host staged into target/system/stage (stage_tree, with ID in
#       its BUILD); then the notices bundle (scripts/license-bundle.sh, its cargo as the
#       build's, without those wrappers and with target/system/cargo: the crates kokewm and
#       kokectl link or that generate code into them at build time, with their protocol XML
#       <copyright> blocks, the policy host's NuGet packages, the Rust standard library,
#       data/licenses/kokewm with kokeWM's own license texts of LICENSES/ (policy-MIT.txt,
#       kokeWM-policy-exception.txt), and the holders of PipeWire's SPA headers that
#       pkg-config names for libspa-0.2; the caller's environment must not set the variables
#       that would have libspa-sys's build read other SPA headers, and a cargo configuration's
#       [env] that sets them, or the plain PKG_CONFIG_PATH, for the build alone is not seen:
#       the bundle may then name other headers' holders) into target/system/licenses.next, swapped
#       in for target/system/licenses once it is complete (a build whose bundle misses a
#       notice fails); last, once the staged host names ID, kokewm and kokectl are there,
#       kokewm names ID and the bundle is there, target/system/BUILD with ID.
#       ID is what kokewm takes for a build ID (1 to 128 bytes of printable ASCII, no space;
#       a PKGBUILD gives $pkgver-$pkgrel): a missing, empty or other one is refused (exit 2)
#   scripts/system-install.sh install DESTDIR [LICENSE_NAME]
#       package(): the build installed under DESTDIR/usr. DESTDIR must be absolute, not /,
#       and fresh: no usr in it yet, as in makepkg's $pkgdir (a usr there, a link included,
#       could lead files outside DESTDIR or keep an earlier install's beside the build's);
#       anything else is refused with exit 2 before anything is written, so an install that
#       failed part way leaves a usr that the next one into the same DESTDIR refuses. It is
#       refused (1) unless target/system/BUILD is there, the staged host and kokewm are of
#       its ID, kokewm and kokectl are there and the notices bundle is there, and unless the
#       bundle and the staged trees hold files and directories alone; a find that fails
#       while it scans them or lists them, or a sed that fails as it fills GDM's entry, fails
#       the install (1). It writes nothing outside a fresh DESTDIR, builds
#       nothing, and gives each directory 755, each file 644 and each program 755 whatever
#       the umask: bin/kokewm, bin/kokectl, bin/kokewm-session (scripts/kokewm-session.sh),
#       share/kokewm/skel, share/kokewm/skills, lib/kokewm/agent-sdk, lib/kokewm/policy,
#       GDM's entry share/wayland-sessions/kokewm.desktop
#       (data/session/kokewm.desktop.in, named kokeWM, its Exec /usr/bin/kokewm-session; a
#       development install's is kokewm-dev.desktop in /usr/local/share/wayland-sessions/),
#       share/xdg-desktop-portal/kokewm-portals.conf and portals/kokewm.portal beside it, the
#       man page and the completions of kokectl, and the notices bundle
#       (target/system/licenses/bundle) in share/licenses/LICENSE_NAME/ (default kokewm; a
#       PKGBUILD gives $pkgname), its files 644 whatever their modes
# fetch and build run capped (scripts/capped.sh, 16G and 2h, as the installer's build), away
# from the desktop (no display, no session bus, the temporary directory target/tmp), with the
# local NuGet cache and .NET's home of the caller's (NUGET_PACKAGES, DOTNET_CLI_HOME), else
# target/system/nuget and target/system/dotnet-home: the two steps share them whatever the
# caller exports, and use the user's only when told to. None of the steps reads git.
#
# Sourced, it defines its functions and runs nothing.

# shellcheck source=scripts/stage.sh
source "$(dirname "${BASH_SOURCE[0]}")/stage.sh"
# shellcheck source=scripts/package-target.sh
source "$(dirname "${BASH_SOURCE[0]}")/package-target.sh"

readonly SYSTEM_OUT=target/system
readonly SYSTEM_CARGO=$SYSTEM_OUT/cargo
# The caller's rustc wrappers (sccache), left out of cargo's environment (env's arguments):
# RUSTC_WRAPPER and RUSTC_WORKSPACE_WRAPPER, and their CARGO_BUILD_ forms. A cargo
# configuration file's build.rustc-wrapper and build.rustc-workspace-wrapper still apply.
readonly -a SYSTEM_NO_WRAPPERS=(-u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER
  -u RUSTC_WORKSPACE_WRAPPER -u CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER)
readonly SYSTEM_STAGE=$SYSTEM_OUT/stage
readonly SYSTEM_BUILD=$SYSTEM_OUT/BUILD
readonly SYSTEM_TARGET_STAMP=$SYSTEM_OUT/TARGET
readonly SYSTEM_LICENSES=$SYSTEM_OUT/licenses
readonly SYSTEM_LAUNCHER=/usr/bin/kokewm-session
# GDM's entry's name and comment (sed's replacement: neither may hold & | or \).
readonly SYSTEM_ENTRY_NAME=kokeWM
readonly SYSTEM_ENTRY_COMMENT='kokeWM, a floating Wayland compositor'
readonly SYSTEM_MEMORY=16G
readonly SYSTEM_TIMEOUT=2h
readonly SYSTEM_USAGE='usage: scripts/system-install.sh fetch
       KOKEWM_BUILD_ID=ID scripts/system-install.sh build
       scripts/system-install.sh install DESTDIR [LICENSE_NAME]'

system_die() {
  echo "system-install: $*" >&2
  exit 2
}

system_fail() {
  echo "system-install: $*" >&2
  exit 1
}

# Whether $1 is a build ID kokewm takes (trial::records): 1 to 128 bytes, each printable
# ASCII but the space (in the C locale: bytes, and no other letters).
system_build_id_ok() (
  LC_ALL=C
  [[ ${#1} -ge 1 && ${#1} -le 128 && $1 =~ ^[[:graph:]]+$ ]]
)

# GDM's entry for the package: the template with the package's name and comment and the
# installed launcher.
system_session_entry() {
  sed -e "s|@NAME@|$SYSTEM_ENTRY_NAME|g" -e "s|@COMMENT@|$SYSTEM_ENTRY_COMMENT|g" \
    -e "s|@LAUNCHER@|$SYSTEM_LAUNCHER|g" data/session/kokewm.desktop.in
}

# Whether the build in target/system is of the ID $1: the staged policy host's BUILD is $1,
# kokewm and kokectl are there and kokewm names $1, and the notices bundle is there. Says
# which is not.
system_built_of() {
  local id=$1 binary
  if [[ $(cat -- "$SYSTEM_STAGE/usr/lib/kokewm/policy/BUILD" 2>/dev/null) != "$id" ]]; then
    echo "system-install: the staged policy host is not of $id" >&2
    return 1
  fi
  for binary in kokewm kokectl; do
    if [[ ! -f $SYSTEM_BINARIES/$binary ]]; then
      echo "system-install: the built $binary ($SYSTEM_BINARIES/$binary) is not there" >&2
      return 1
    fi
  done
  if ! grep -q -a -F -- "$id" "$SYSTEM_BINARIES/kokewm"; then
    echo "system-install: the built kokewm does not name $id" >&2
    return 1
  fi
  if [[ ! -f $SYSTEM_LICENSES/bundle/README.txt ]]; then
    echo "system-install: the notices bundle ($SYSTEM_LICENSES/bundle) is not there" >&2
    return 1
  fi
}

# fetch's and build's environment: capped (the script runs again under scripts/capped.sh
# with the arguments $@), away from the desktop as scripts/stage.sh's main is, and with the
# NuGet cache and .NET's home of the header.
system_build_environment() {
  # A runaway build is killed alone, not by the kernel's OOM killer (scripts/capped.sh).
  [[ -n ${KOKEWM_CAPPED:-} ]] ||
    exec scripts/capped.sh --mem "$SYSTEM_MEMORY" --timeout "$SYSTEM_TIMEOUT" -- \
      "$SYSTEM_SELF" "$@"
  unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
  export NUGET_PACKAGES=${NUGET_PACKAGES:-$PWD/$SYSTEM_OUT/nuget}
  export DOTNET_CLI_HOME=${DOTNET_CLI_HOME:-$PWD/$SYSTEM_OUT/dotnet-home}
  mkdir -p -- target/tmp "$NUGET_PACKAGES" "$DOTNET_CLI_HOME"
  export TMPDIR=$PWD/target/tmp
}

system_fetch() {
  cargo fetch --locked || system_fail "fetching the crates failed"
  stage_restore || system_fail "restoring the policy host's packages failed"
  echo "system-install: fetched the crates and the policy host's packages"
}

# Builds and stages the build $1; writes target/system/BUILD last.
system_build() {
  local id=$1
  rm -f -- "$SYSTEM_BUILD"
  echo "system-install: building $id"
  env "${SYSTEM_NO_WRAPPERS[@]}" CARGO_TARGET_DIR="$PWD/$SYSTEM_CARGO" KOKEWM_BUILD_ID="$id" \
    KOKEWM_DATADIR=/usr/share/kokewm KOKEWM_LIBDIR=/usr/lib/kokewm \
    cargo build --frozen --profile session --target "$SYSTEM_TARGET" -p kokewm -p kokectl ||
    system_fail "the build of $id failed"
  stage_tree "$SYSTEM_STAGE" "$id" ||
    system_fail "staging the skel and the policy host of $id failed"
  rm -rf -- "$SYSTEM_LICENSES.next"
  # cargo tree and metadata run rustc (through a wrapper) and cache what it says in the
  # target directory: the build's, as for the build.
  env "${SYSTEM_NO_WRAPPERS[@]}" CARGO_TARGET_DIR="$PWD/$SYSTEM_CARGO" \
    scripts/license-bundle.sh "$PWD" "$NUGET_PACKAGES" "$PWD/$SYSTEM_LICENSES.next" ||
    system_fail "the notices bundle of $id is not complete (scripts/license-bundle.sh, above)"
  rm -rf -- "$SYSTEM_LICENSES"
  mv -- "$SYSTEM_LICENSES.next" "$SYSTEM_LICENSES"
  system_built_of "$id" || system_fail "the build of $id is not whole"
  echo "$SYSTEM_TARGET" >"$SYSTEM_TARGET_STAMP"
  echo "$id" >"$SYSTEM_BUILD"
  echo "system-install: built $id; scripts/system-install.sh install DESTDIR installs it"
}

# Installs the file $1 as DESTDIR/$2 with the mode $3.
system_put() {
  install -d -m 755 -- "$system_dest/${2%/*}"
  install -m "$3" -- "$1" "$system_dest/$2"
}

# Installs the tree $1 as DESTDIR/$2: its directories 755, its files 644 (755 when
# executable). The paths are listed first (each directory before what it holds), so that a
# find or sort that fails is not a part of the tree taken for all of it.
system_put_tree() {
  local from=$1 to=$system_dest/$2 path mode paths
  mapfile -d '' -t paths < <(find "$from" -mindepth 1 -print0 | LC_ALL=C sort -z)
  wait "$!" || system_fail "cannot list $from"
  install -d -m 755 -- "$to"
  for path in "${paths[@]}"; do
    if [[ -d $path ]]; then
      install -d -m 755 -- "$to/${path#"$from"/}"
    else
      mode=644
      [[ ! -x $path ]] || mode=755
      install -m "$mode" -- "$path" "$to/${path#"$from"/}"
    fi
  done
}

# Installs the notices bundle $1 as DESTDIR/$2: its directories 755 and its files 644, none
# executable whatever its modes (listed first, as by system_put_tree).
system_put_notices() {
  local from=$1 to=$system_dest/$2 path paths
  mapfile -d '' -t paths < <(find "$from" -mindepth 1 -print0 | LC_ALL=C sort -z)
  wait "$!" || system_fail "cannot list $from"
  install -d -m 755 -- "$to"
  for path in "${paths[@]}"; do
    if [[ -d $path ]]; then
      install -d -m 755 -- "$to/${path#"$from"/}"
    else
      install -m 644 -- "$path" "$to/${path#"$from"/}"
    fi
  done
}

# Installs the build into the DESTDIR $1 with the license directory $2 (default kokewm).
system_install() {
  (($# == 1 || $# == 2)) || system_die "$SYSTEM_USAGE"
  local given=$1 license=${2-kokewm} id system_dest
  [[ $given == /* ]] || system_die "DESTDIR must be an absolute path, not '$given'"
  system_dest=$(realpath -m -- "$given") || system_die "cannot resolve DESTDIR $given"
  [[ $system_dest != / ]] || system_die "refusing DESTDIR $given: it is / itself"
  [[ $license =~ ^[A-Za-z0-9@_+][A-Za-z0-9@._+-]*$ ]] ||
    system_die "LICENSE_NAME must be a package's name, not '$license'"
  # Everything goes under DESTDIR/usr, which the install makes: a usr there already (a link
  # to elsewhere, an earlier install's) would lead files outside DESTDIR or keep files that
  # are not this build's beside it.
  [[ ! -e $system_dest/usr && ! -L $system_dest/usr ]] ||
    system_die "refusing DESTDIR $given: it holds usr already (install into a fresh" \
      "DESTDIR, as makepkg's \$pkgdir)"
  id=$(cat -- "$SYSTEM_BUILD" 2>/dev/null) ||
    system_fail "nothing is built: KOKEWM_BUILD_ID=ID scripts/system-install.sh build first"
  [[ $(cat -- "$SYSTEM_TARGET_STAMP" 2>/dev/null) == "$SYSTEM_TARGET" ]] ||
    system_fail "target/system was not built for $SYSTEM_TARGET: build again"
  system_built_of "$id" ||
    system_fail "target/system is not the build $id of $SYSTEM_BUILD: build again"
  local files=(
    "$SYSTEM_BINARIES/kokewm" usr/bin/kokewm 755
    "$SYSTEM_BINARIES/kokectl" usr/bin/kokectl 755
    scripts/kokewm-session.sh usr/bin/kokewm-session 755
    data/kokewm-portals.conf usr/share/xdg-desktop-portal/kokewm-portals.conf 644
    "$SYSTEM_STAGE/usr/share/xdg-desktop-portal/portals/kokewm.portal"
    usr/share/xdg-desktop-portal/portals/kokewm.portal 644
    data/man/kokectl.1 usr/share/man/man1/kokectl.1 644
    data/completions/kokectl.bash usr/share/bash-completion/completions/kokectl 644
    data/completions/_kokectl usr/share/zsh/site-functions/_kokectl 644
    data/completions/kokectl.fish usr/share/fish/vendor_completions.d/kokectl.fish 644
  )
  local trees=(
    "$SYSTEM_STAGE/usr/share/kokewm/skel" usr/share/kokewm/skel
    "$SYSTEM_STAGE/usr/share/kokewm/skills" usr/share/kokewm/skills
    "$SYSTEM_STAGE/usr/lib/kokewm/agent-sdk" usr/lib/kokewm/agent-sdk
    "$SYSTEM_STAGE/usr/lib/kokewm/policy" usr/lib/kokewm/policy
  )
  local i special entry scanned=("$SYSTEM_LICENSES/bundle")
  for ((i = 0; i < ${#files[@]}; i += 3)); do
    [[ -f ${files[i]} ]] || system_fail "${files[i]} is not there"
  done
  for ((i = 0; i < ${#trees[@]}; i += 2)); do
    [[ -d ${trees[i]} ]] || system_fail "${trees[i]} is not there"
    scanned+=("${trees[i]}")
  done
  [[ -f data/session/kokewm.desktop.in ]] ||
    system_fail "data/session/kokewm.desktop.in is not there"
  # A failing find is not taken for one that found nothing.
  special=$(find "${scanned[@]}" ! -type d ! -type f -print -quit) ||
    system_fail "cannot scan the notices bundle and the staged trees"
  [[ -z $special ]] ||
    system_fail "$special is neither a file nor a directory: build again"
  entry=$(system_session_entry) ||
    system_fail "cannot fill GDM's entry from data/session/kokewm.desktop.in"
  # Each mode is given; the umask is set too, for an install(1) whose -d gives the
  # directories it makes above the one it names the umask's mode.
  umask 022
  for ((i = 0; i < ${#files[@]}; i += 3)); do
    system_put "${files[i]}" "${files[i + 1]}" "${files[i + 2]}"
  done
  for ((i = 0; i < ${#trees[@]}; i += 2)); do
    system_put_tree "${trees[i]}" "${trees[i + 1]}"
  done
  system_put_notices "$SYSTEM_LICENSES/bundle" "usr/share/licenses/$license"
  system_put <(printf '%s\n' "$entry") usr/share/wayland-sessions/kokewm.desktop 644
  echo "system-install: installed the build $id into $system_dest/usr"
}

system_main() {
  set -euo pipefail
  local id
  SYSTEM_SELF=$(realpath "${BASH_SOURCE[0]}")
  cd "$(dirname "$SYSTEM_SELF")/.."
  local target
  target=$(package_target) || exit $?
  readonly SYSTEM_TARGET=$target
  readonly SYSTEM_BINARIES=$SYSTEM_CARGO/$SYSTEM_TARGET/session
  case ${1:-} in
    fetch)
      (($# == 1)) || system_die "$SYSTEM_USAGE"
      system_build_environment "$@"
      system_fetch
      ;;
    build)
      (($# == 1)) || system_die "$SYSTEM_USAGE"
      id=${KOKEWM_BUILD_ID-}
      system_build_id_ok "$id" ||
        system_die "KOKEWM_BUILD_ID must be a build ID (1 to 128 printable ASCII" \
          "characters, no space; a PKGBUILD gives \$pkgver-\$pkgrel), not '$id'"
      system_build_environment "$@"
      system_build "$id"
      ;;
    install)
      shift
      system_install "$@"
      ;;
    *)
      system_die "$SYSTEM_USAGE"
      ;;
  esac
}

if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
  system_main "$@"
fi
