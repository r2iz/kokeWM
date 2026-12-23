#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Bundles the notices of the code kokeWM's package carries (docs/design/system-install-plan.md;
# scripts/system-install.sh build runs it). Into OUT, empty or not there yet, it writes
#   OUT/bundle/          what scripts/system-install.sh install puts in usr/share/licenses/NAME/:
#     crates/NAME-VERSION/   each crate kokewm and kokectl link, or that generates code into
#                            them at build time: cargo tree's over normal and build edges
#                            (proc-macros, build-dependencies and what they reach too; not
#                            dev-dependencies), on the native GNU/Linux target, offline with the
#                            lock frozen, but the workspace's members (kokeWM's own; the
#                            copies under third_party/ are no members, so they are here).
#                            Its license files as published, byte for byte: those of its root
#                            whose names start, in any case, with LICENSE, LICENCE, COPYING,
#                            COPYRIGHT, NOTICE, UNLICENSE, AUTHORS, THIRD-PARTY or
#                            THIRD_PARTY, the file its manifest's license_file names (at its
#                            path), and those below its root (so named, or in a directory
#                            named LICEN[CS]E*, as LICENSES/) that its review takes;
#                            Cargo-license.txt (its manifest's license, license_file, authors,
#                            repository, source); and PROTOCOL-COPYRIGHT.txt when its XML files
#                            (*.xml in any case, at any depth, also through links to
#                            directories, as Wayland's protocol definitions) hold <copyright>
#                            blocks, whose holders its license files need not name:
#                            under a heading "==> PATH <==" of each such file, the text of each
#                            block as the file holds it but for the tags, the markers of a
#                            CDATA section right inside them and the common indentation
#     nuget/ID-VERSION/      each package of the C# policy host's lock
#                            (policy/Koke.Policy.Launcher/packages.lock.json) but the projects,
#                            from NUGET_PACKAGES (ID/VERSION/ in lower case): its nuspec whole,
#                            its root notices (LICENSE*, LICENCE*, COPYING*, UNLICENSE*,
#                            NOTICE*, ThirdPartyNotices*, THIRD-PARTY*, any case) and the file
#                            its <license type="file"> names
#     rust-std/              the Rust standard library's notices, of the sysroot that
#                            `${RUSTC:-rustc} --print sysroot` names: rustup's
#                            share/doc/rust/COPYRIGHT-library.html and licenses/, else Arch's
#                            share/licenses/rust/
#     kokewm/                the notices of code kokeWM ported or carries in its own files,
#                            kokeWM's license texts of LICENSES/ (the policy side's MIT,
#                            the GPLv3 section 7 permission; the tests hold each of them
#                            indexed) and the LGPL 2.1 text of KDE's server-decoration
#                            protocol (whose code wayland-protocols-misc generates; its
#                            holder is in that crate's PROTOCOL-COPYRIGHT.txt), as
#                            data/licenses/kokewm/INDEX.tsv names them (a line
#                            of four fields between tabs: the name here, the source in the
#                            repository, the license, what it covers; # starts a comment); and
#                            pipewire-spa-holders.txt, which the bundle writes beside the MIT
#                            text of PipeWire's SPA headers (pipewire-spa.txt, PipeWire's
#                            COPYING), whose inline functions libspa-sys compiles into kokewm:
#                            each distinct value of the holders' SPDX tags (FileCopyrightText)
#                            and each distinct line that begins with "Copyright" of every *.h
#                            under spa/ (also through links to directories) of the first
#                            directory of `${PKG_CONFIG:-pkg-config} --cflags-only-I
#                            libspa-0.2` that holds spa/buffer/buffer.h (run with
#                            PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1, its "\ " read as a space, as
#                            pkg-config-rs does; as libspa-sys's build finds them, while none of
#                            the variables that build reads in place of that pkg-config's is
#                            set, below, in the environment or by a cargo configuration's
#                            [env], which this does not see; no version pinned, so a PipeWire
#                            update changes the list, not the outcome), in the order of
#                            LC_ALL=C, and the headers without a holder's or a license's tag
#                            (the license of one without a license's tag is not checked);
#                            recorded as MIT
#     README.txt             the index: each entry with its license, and the fallbacks
#   OUT/license-expressions.txt   each entry and its license expression whole (OR, AND, WITH
#                            and parentheses kept; cargo's old A/B read as A OR B, as cargo
#                            reads it; none: NOASSERTION, as for a crate's
#                            PROTOCOL-COPYRIGHT.txt, recorded as "crates/NAME-VERSION/
#                            PROTOCOL-COPYRIGHT.txt (protocol notices)"), for the review of a
#                            PKGBUILD's license=(); not installed
#   OUT/license-symbols.txt  each license identifier of those once; not installed
# A crate whose files hold no license text (no LICEN[CS]E*, COPYING* or UNLICENSE*, nor a
# license_file; an AUTHORS or a NOTICE alone is none), or none for a part of its license (an
# expression of parts joined by AND outside parentheses: some text's name holds, in any case,
# a word of each part, the identifier up to its first '-', as unicode for Unicode-3.0), or a
# NuGet package without a license text of its own (a root LICEN[CS]E*, COPYING* or
# UNLICENSE*, or the file its <license type="file"> names; a NOTICE* or a ThirdPartyNotices*
# alone is none) and without a record (below), takes its fallback from the repository,
# data/licenses/crates/NAME-VERSION/ or data/licenses/nuget/ID-VERSION/: a FALLBACK.txt that
# says where its texts come from and why, with one line "License: EXPRESSION" (the license of
# its texts, recorded in the lists), and the texts, copied beside the package's own files
# (each a file or a link to one; anything else in it fails).
# The license files a crate keeps below its root are its review's,
# data/licenses/crates/NAME-VERSION/EXTRA.tsv: a line for each, of four fields between tabs
# (take or skip, its path in the crate, its license, - when skipped, and why; # starts a
# comment); one taken is copied at its path and its license recorded. A NuGet package without
# a license text of its own may have a record instead of a fallback,
# data/licenses/nuget/ID-VERSION/NOTICES.tsv, one line of the same form: own, the root notice
# that holds the package's own license (as Roslyn's Common and CSharp hold their MIT in
# ThirdPartyNotices.rtf), that license (recorded), why; or unshipped, -, -, why, for a package
# the policy host does not ship, which holds only while its nuspec marks it a development
# dependency and it has no lib/, runtimes/, contentFiles/ or content/ (its build/ and
# buildTransitive/ MSBuild files are not read; as Roslyn's Analyzers, whose
# ThirdPartyNotices.txt holds others' notices, not its own MIT). Reviews and records are not
# copied. Every directory is 0755 and every file 0644, whatever the sources' modes and the
# umask; the order of the inputs does not matter, and no generated file (README.txt, the
# lists, each Cargo-license.txt and PROTOCOL-COPYRIGHT.txt, pipewire-spa-holders.txt) names
# the repository's or the packages folder's path.
# It fails (1), naming each, when a notice is missing: a crate or a package without its
# license file, record or fallback, a license file below a crate's root its review neither
# takes nor skips, a record that does not hold, a fallback that no package takes or a review
# or a record of no package of the bundle that needs it (after a version bump, or once the
# package ships its own), anything in data/licenses/crates/ or data/licenses/nuget/ that is
# no directory, a crate's XML file whose <copyright> blocks do not pair (one not closed, a
# </copyright> not opened, a block in another) or a crate whose directory in the bundle
# already holds a PROTOCOL-COPYRIGHT.txt (its license_file, or its fallback's), a cargo tree
# that lists no product or no crate, a crate cargo metadata does not list once, a lock that
# lists no package, a package not in NUGET_PACKAGES or without its nuspec, a license element
# or an expression it cannot read (SPDX's form: identifiers joined by OR and AND in upper
# case, a license WITH an exception, parentheses that pair), the standard library's notices,
# one of kokeWM's own or a file beside them its index does not name, the SPA headers (an
# environment that sets a variable libspa-sys's build reads in place of what that pkg-config
# reads: system-deps' SYSTEM_DEPS_LIBSPA_* and SYSTEM_DEPS_LIBPIPEWIRE_*, pkg-config-rs's
# HOST_ and TARGET_ forms of PKG_CONFIG, PKG_CONFIG_PATH, PKG_CONFIG_LIBDIR and
# PKG_CONFIG_SYSROOT_DIR and those with the native target suffix, '-' or '_';
# pkg-config failing for libspa-0.2 or naming no directory that holds spa/buffer/buffer.h, a
# header it cannot read, one whose license tag is not MIT: a change of PipeWire's license,
# to review, or one with a line that begins with "Copyright" but names no holder: no letter
# A-Z or a-z after the word and a (C), as a year alone, the holder on the next line, which is
# not read; an untagged header is listed, not failed; what a cargo configuration's [env] sets
# for the build alone, those variables or the plain PKG_CONFIG_PATH, is not seen, so not
# refused), a notice of the index named pipewire-spa-holders.txt or none named
# pipewire-spa.txt, and any list of what it copies or checks that it cannot take whole (a
# find that fails part way, a link that loops, an environment env cannot list, a step of
# license-symbols.txt that fails); and without jq, which reads cargo's and NuGet's JSON (a
# PKGBUILD's makedepends). Wrong arguments, or an OUT that holds anything: 2. What it leaves
# in OUT after a failure is not a bundle.
#   scripts/license-bundle.sh ROOT NUGET_PACKAGES OUT
#       ROOT the repository (cargo runs there), NUGET_PACKAGES the NuGet packages folder the
#       policy host was restored into; RUSTC, when set, the compiler whose library is linked;
#       PKG_CONFIG, when set, the pkg-config that names the SPA headers' directory (as for
#       libspa-sys's build; its plain PKG_CONFIG_PATH, PKG_CONFIG_LIBDIR and
#       PKG_CONFIG_SYSROOT_DIR are pkg-config's own on both sides, unless a cargo
#       configuration's [env] sets one for the build alone)

# jq first, with builtins alone: nothing else is asked for before it.
if ! command -v jq >/dev/null; then
  echo "license-bundle: jq is missing: it reads cargo's and NuGet's JSON (a PKGBUILD's" \
    "makedepends)" >&2
  exit 1
fi
set -euo pipefail
export LC_ALL=C
umask 022

# shellcheck source=scripts/package-target.sh
source "$(dirname "${BASH_SOURCE[0]}")/package-target.sh"
bundle_target=$(package_target) || exit $?
readonly BUNDLE_TARGET=$bundle_target
readonly BUNDLE_LOCK=policy/Koke.Policy.Launcher/packages.lock.json
readonly BUNDLE_FALLBACKS=data/licenses
readonly BUNDLE_OWN=data/licenses/kokewm
readonly BUNDLE_INDEX=data/licenses/kokewm/INDEX.tsv
readonly BUNDLE_USAGE='usage: scripts/license-bundle.sh ROOT NUGET_PACKAGES OUT'
# The names of a crate's license files, in any case (find's -iname).
readonly -a BUNDLE_NAMES=('licen[cs]e*' 'copying*' 'copyright*' 'notice*' 'unlicense*'
  'authors*' 'third[-_]party*')
# The standard library's license (its Cargo.toml's; COPYRIGHT-library names its parts').
readonly BUNDLE_STD_LICENSE='MIT OR Apache-2.0'
# PipeWire's SPA headers, whose inline functions libspa-sys compiles into kokewm: the
# pkg-config package that names their directory (as libspa-sys's build finds it), the header
# kokewm's code calls into, the list of their holders the bundle writes into kokewm/, and the
# MIT text of data/licenses/kokewm/ it goes beside.
readonly BUNDLE_SPA_PACKAGE=libspa-0.2
readonly BUNDLE_SPA_HEADER=spa/buffer/buffer.h
readonly BUNDLE_SPA_HOLDERS=pipewire-spa-holders.txt
readonly BUNDLE_SPA_TEXT=pipewire-spa.txt
# The variables libspa-sys's build reads in place of what that pkg-config reads: system-deps'
# overrides of its two libraries (SYSTEM_DEPS_LIBSPA_INCLUDE, ...), and pkg-config-rs's HOST_
# (TARGET_ when it cross-compiles) and target-suffixed forms of PKG_CONFIG, PKG_CONFIG_PATH,
# PKG_CONFIG_LIBDIR and PKG_CONFIG_SYSROOT_DIR (the suffix's '-' or '_': a name with '-' is no
# shell variable, but it is passed on, and env lists it). Those that a cargo configuration's
# [env] sets for the build alone are not in this environment, and are not seen.
readonly BUNDLE_SPA_OVERRIDES="^(SYSTEM_DEPS_(LIBSPA|LIBPIPEWIRE)_.*|(HOST|TARGET)_PKG_CONFIG\
(_PATH|_LIBDIR|_SYSROOT_DIR)?|PKG_CONFIG(_PATH|_LIBDIR|_SYSROOT_DIR)?_${BUNDLE_TARGET//-/[-_]})\$"
readonly SEP=$'\x1f'

bundle_die() {
  echo "license-bundle: $*" >&2
  exit 2
}

bundle_fail() {
  echo "license-bundle: $*" >&2
  exit 1
}

# A notice that is missing: said now; the bundle fails at its end, after the others.
bundle_missing=0
bundle_miss() {
  echo "license-bundle: $*" >&2
  bundle_missing=1
}

# Copies the file $1 (a link: its file) to $2, making $2's directories.
bundle_put() {
  install -D -m 644 -- "$1" "$2"
}

# Whether $1 is a license's or an exception's identifier (and no operator, in any case).
bundle_identifier() {
  [[ $1 =~ ^[A-Za-z0-9][A-Za-z0-9.+-]*$ && ${1^^} != OR && ${1^^} != AND && ${1^^} != WITH ]]
}

# The license expression $1 as the lists keep it (printed): none is NOASSERTION, cargo's old
# A/B is A OR B. Fails for anything else that is not SPDX's form: licenses joined by OR and
# AND, a license WITH an exception, parentheses that pair; the operators in upper case.
bundle_expression() {
  local expression=$1 token state=operand depth=0
  if [[ -z $expression ]]; then
    echo NOASSERTION
    return 0
  fi
  if [[ $expression =~ ^[A-Za-z0-9.+-]+(/[A-Za-z0-9.+-]+)+$ ]]; then
    expression=${expression//\// OR }
  fi
  [[ $expression != *[!A-Za-z0-9.+\(\)\ -]* ]] || return 1
  local spaced=${expression//(/ ( }
  spaced=${spaced//)/ ) }
  local IFS=' '
  # state: what the next token may be. operand: a license or '('; license: WITH, OR, AND,
  # ')' or the end; exception: the exception after WITH; closed: OR, AND, ')' or the end.
  for token in $spaced; do
    case $state:$token in
      operand:'(') depth=$((depth + 1)) ;;
      operand:* | exception:*)
        bundle_identifier "$token" || return 1
        if [[ $state == operand ]]; then state=license; else state=closed; fi
        ;;
      license:WITH) state=exception ;;
      license:OR | license:AND | closed:OR | closed:AND) state=operand ;;
      license:')' | closed:')')
        ((depth > 0)) || return 1
        depth=$((depth - 1))
        state=closed
        ;;
      *) return 1 ;;
    esac
  done
  [[ ($state == license || $state == closed) && $depth == 0 ]] || return 1
  echo "$expression"
}

# The parts the license expression $1 (one bundle_expression prints) joins with AND outside
# parentheses: a line for each, its licenses (not their exceptions) between spaces.
bundle_and_parts() {
  local spaced=${1//(/ ( } token depth=0 part='' exception=0
  spaced=${spaced//)/ ) }
  local IFS=' '
  for token in $spaced; do
    case $token in
      '(') depth=$((depth + 1)) ;;
      ')') depth=$((depth - 1)) ;;
      AND)
        if ((depth == 0)); then
          echo "${part# }"
          part=''
        fi
        ;;
      OR) ;;
      WITH) exception=1 ;;
      *)
        ((exception)) || part+=" $token"
        exception=0
        ;;
    esac
  done
  echo "${part# }"
}

# The parts of the license expression $1 (one bundle_expression prints) that no license text
# whose name is among $2... covers, when $1 joins two or more with AND: a line for each, of
# its licenses ("MIT or Apache-2.0"), a tab, and the words a name would hold ("mit or
# apache": an identifier up to its first '-', in lower case, a LicenseRef's after it).
bundle_uncovered() {
  local license=$1 part id name word covered words
  shift
  local -a parts
  mapfile -t parts < <(bundle_and_parts "$license")
  ((${#parts[@]} > 1)) || return 0
  for part in "${parts[@]}"; do
    covered=0
    words=''
    for id in $part; do
      word=${id,,}
      word=${word#licenseref-}
      word=${word%%-*}
      words+=" or $word"
      for name; do
        [[ ${name,,} != *"$word"* ]] || covered=1
      done
    done
    ((covered)) || printf '%s\t%s\n' "${part// / or }" "${words# or }"
  done
}

# The entries' licenses: lines of "ENTRY<TAB>EXPRESSION".
bundle_expressions=()
# Records the entry $1's license $2 (as declared); says so when it cannot be read.
bundle_record() {
  local expression
  if expression=$(bundle_expression "$2"); then
    bundle_expressions+=("$1"$'\t'"$expression")
    bundle_last_expression=$expression
  else
    bundle_miss "$1: its license '$2' is not an SPDX expression"
    bundle_last_expression='(unread)'
  fi
}

# The fallbacks the bundle took, as data/licenses/KIND/ENTRY, and the reviews it read (a
# crate's EXTRA.tsv, a NuGet package's NOTICES.tsv), as their paths.
declare -A bundle_used=() bundle_reviewed=()

# Whether the directory $1 holds a fallback: anything but a review (EXTRA.tsv, NOTICES.tsv).
bundle_has_fallback() {
  [[ -d $1 && -n $(find "$1" -mindepth 1 -maxdepth 1 ! -name EXTRA.tsv ! -name NOTICES.tsv \
    -print -quit) ]]
}

# Copies the fallback $1 (data/licenses/KIND/ENTRY) into the directory $2 and records the
# license of its texts when it is whole: a FALLBACK.txt with one "License: " line, and a text
# beside it, each a file or a link to one (its file copied). Says what is wrong otherwise,
# also anything in it that is neither a directory nor a file or a link to one.
bundle_fallback() {
  local from=$1 to=$2 file texts=0
  local -a license files
  bundle_used[$from]=1
  if [[ ! -f $from/FALLBACK.txt ]]; then
    bundle_miss "$from: no FALLBACK.txt (where its text comes from, and why)"
    return 0
  fi
  mapfile -d '' -t files < <(find "$from" ! -type d -printf '%P\0' | sort -z)
  if ! wait "$!"; then
    bundle_miss "$from: cannot list its files"
    return 0
  fi
  for file in "${files[@]}"; do
    [[ $file != EXTRA.tsv && $file != NOTICES.tsv ]] || continue
    if [[ ! -f $from/$file ]]; then
      bundle_miss "$from: $file is neither a file nor a link to one"
      continue
    fi
    [[ $file == FALLBACK.txt ]] || texts=$((texts + 1))
    bundle_put "$from/$file" "$to/$file"
  done
  ((texts > 0)) || bundle_miss "$from: no text beside its FALLBACK.txt"
  mapfile -t license < <(sed -n 's/^License: //p' -- "$from/FALLBACK.txt")
  if ((${#license[@]} == 1)); then
    bundle_record "${from#"$BUNDLE_FALLBACKS"/} (fallback)" "${license[0]}"
  else
    bundle_miss "$from: its FALLBACK.txt does not give the license of its texts on one" \
      "'License: ' line"
  fi
}

# Whether the file name $1 is a license text's: LICEN[CS]E*, COPYING*, UNLICENSE*, any case.
bundle_is_text() {
  local name=${1,,}
  [[ $name == licen[cs]e* || $name == copying* || $name == unlicense* ]]
}

# The names of the root files of the directory $1 whose names match one of the patterns
# after it (find's -iname), files or links to files, each ended by a NUL.
bundle_root_files() {
  local dir=$1 pattern matches=()
  shift
  for pattern; do
    ((${#matches[@]} == 0)) || matches+=(-o)
    matches+=(-iname "$pattern")
  done
  find "$dir" -mindepth 1 -maxdepth 1 \( "${matches[@]}" \) \( -type f -o -xtype f \) \
    -printf '%f\0' | sort -z
}

# Whether the relative path $1 stays inside its directory.
bundle_inside() {
  [[ -n $1 && $1 != /* && /$1/ != */../* ]]
}

# The license files below the root of the crate at $1 (named as BUNDLE_NAMES, or in a
# directory named LICEN[CS]E*: not the sources of a third_party/), but its license_file $2:
# their paths in it, files or links to files, each ended by a NUL. Fails when it cannot list
# them all.
bundle_below_root_files() {
  local dir=$1 license_file=$2 pattern file matches=()
  local -a files
  for pattern in "${BUNDLE_NAMES[@]}"; do
    matches+=(-iname "$pattern" -o)
  done
  matches+=(-ipath '*/licen[cs]e*/*')
  mapfile -d '' -t files < <(cd -- "$dir" &&
    find . -mindepth 2 \( "${matches[@]}" \) \( -type f -o -xtype f \) -printf '%P\0' |
    sort -z)
  wait "$!" || return 1
  for file in "${files[@]}"; do
    [[ $file == "$license_file" ]] || printf '%s\0' "$file"
  done
}

# The license texts' names a crate's notices hold (for bundle_uncovered), and the index
# lines of the files below its root it took.
bundle_texts=()
bundle_extra_lines=()

# Takes the license files below the root of the crate crates/$2 at $1 as its review,
# data/licenses/crates/$2/EXTRA.tsv, takes or skips each: one taken is copied at its path into
# $3 and its license recorded. $4 is the crate's license_file, its own already. Says each file
# the review neither takes nor skips, each line of the review that names none of them or is
# not of its form.
bundle_below_root() {
  local dir=$1 entry=$2 to=$3 license_file=$4
  local review=$BUNDLE_FALLBACKS/crates/$2/EXTRA.tsv line n=0 file
  local -a fields below
  local -A rows=() seen=()
  if [[ -f $review ]]; then
    bundle_reviewed[$review]=1
    while IFS= read -r line || [[ -n $line ]]; do
      n=$((n + 1))
      [[ -n $line && $line != \#* ]] || continue
      IFS=$'\t' read -r -a fields <<<"$line"
      if ((${#fields[@]} != 4)) || [[ ${fields[0]} != take && ${fields[0]} != skip ]] ||
        ! bundle_inside "${fields[1]}" || [[ -n ${rows[${fields[1]}]:-} ]] ||
        [[ ${fields[0]} == skip && ${fields[2]} != - ]]; then
        bundle_miss "$review line $n: not four fields between tabs (take or skip, a path in" \
          "the crate named once, its license or - when skipped, why)"
        continue
      fi
      if [[ ${fields[0]} == take ]] && ! bundle_expression "${fields[2]}" >/dev/null; then
        bundle_miss "$review line $n: the license '${fields[2]}' is not an SPDX expression"
        continue
      fi
      rows[${fields[1]}]=${fields[0]}$'\t'${fields[2]}
    done <"$review"
  fi
  mapfile -d '' -t below < <(bundle_below_root_files "$dir" "$license_file")
  if ! wait "$!"; then
    bundle_miss "crates/$entry: cannot list the license files below its root"
    return 0
  fi
  for file in "${below[@]}"; do
    seen[$file]=1
    if [[ -z ${rows[$file]:-} ]]; then
      bundle_miss "crates/$entry: $file is a license file below its root that $review" \
        "neither takes nor skips"
      continue
    fi
    [[ ${rows[$file]%%$'\t'*} == take ]] || continue
    bundle_put "$dir/$file" "$to/$file"
    bundle_record "crates/$entry/$file" "${rows[$file]#*$'\t'}"
    bundle_texts+=("${file##*/}")
    bundle_extra_lines+=("    $file  $bundle_last_expression")
  done
  for file in "${!rows[@]}"; do
    [[ -n ${seen[$file]:-} ]] ||
      bundle_miss "$review: $file is no license file below the crate's root"
  done
}

# Reads an XML file on stdin and prints the text of each of its <copyright> blocks, those of
# a file apart by a line "--": the block's lines but its tags and the markers of a CDATA
# section right inside them, the text that shares a tag's line set apart (a line of its own,
# or none when it is only spaces: the head, whose spaces before it are no indentation), the
# lines of spaces at either end, and the common indentation of its other lines that are not
# only spaces (each of those an empty line); a CR at a line's end is dropped, entities are
# left as written. Exits 3 when a block is not closed, a </copyright> was not opened, or a
# block opens in another.
readonly BUNDLE_COPYRIGHT_AWK='
BEGIN { inside = 0; blocks = 0; bad = 0 }
function lead(s) { match(s, /^[ \t]*/); return substr(s, 1, RLENGTH) }
function blank(s) { return s ~ /^[ \t]*$/ }
function emit(    i, j, k, m, head, has, indent, ws) {
  head = 1
  for (k = 1; k <= n && blank(L[k]); k++) ;
  for (m = n; m >= k && blank(L[m]); m--) ;
  if (k > m) return
  if (L[k] ~ /^[ \t]*<!\[CDATA\[/ && L[m] ~ /]]>[ \t]*$/) {
    sub(/^[ \t]*<!\[CDATA\[/, "", L[k])
    sub(/]]>[ \t]*$/, "", L[m])
    head = k
    for (; k <= n && blank(L[k]); k++) ;
    for (; m >= k && blank(L[m]); m--) ;
    if (k > m) return
  }
  has = 0
  for (i = k; i <= m; i++) {
    if (i == head || blank(L[i])) continue
    ws = lead(L[i])
    if (!has) { indent = ws; has = 1; continue }
    for (j = 1; j <= length(indent) && substr(indent, j, 1) == substr(ws, j, 1); j++) ;
    indent = substr(indent, 1, j - 1)
  }
  if (blocks++) printf "\n--\n\n"
  for (i = k; i <= m; i++) {
    if (blank(L[i])) print ""
    else if (i == head) print substr(L[i], length(lead(L[i])) + 1)
    else print substr(L[i], length(indent) + 1)
  }
}
{
  sub(/\r$/, "")
  rest = $0
  while (1) {
    found = match(rest, /<\/?copyright([ \t][^>]*)?>/)
    if (!inside) {
      if (!found) break
      tag = substr(rest, RSTART, RLENGTH)
      rest = substr(rest, RSTART + RLENGTH)
      if (tag ~ /^<\//) { bad = 1; exit }
      if (tag ~ /\/>$/) continue
      inside = 1
      n = 0
      continue
    }
    if (!found) { L[++n] = rest; break }
    if (substr(rest, RSTART, 2) != "</") { bad = 1; exit }
    L[++n] = substr(rest, 1, RSTART - 1)
    rest = substr(rest, RSTART + RLENGTH)
    inside = 0
    emit()
  }
}
END { if (bad || inside) exit 3 }
'

# The files the bundle writes from what it reads (each crate's Cargo-license.txt and
# PROTOCOL-COPYRIGHT.txt), for the last check that none names a host's path.
bundle_generated=()

# Writes $3/PROTOCOL-COPYRIGHT.txt for the crate crates/$2 at $1 (its name $4, its version
# $5) when its XML files (as Wayland's protocol definitions) hold <copyright> blocks, whose
# holders its license files need not name: a paragraph that says what it is, then for each
# such file, in the order of LC_ALL=C, a heading "==> PATH <==" (its path in the crate) and
# its blocks (BUNDLE_COPYRIGHT_AWK); the files are found in any case of *.xml, at any depth,
# also through links to directories. Records it as NOASSERTION (the bundle reads no license
# from the blocks: most name none, and some name an SPDX license) and lists it under the crate.
# Says each file it cannot list or read, each whose blocks do not pair, and a crate whose
# directory in the bundle already holds a PROTOCOL-COPYRIGHT.txt (its license_file, or its
# fallback's).
bundle_protocol_notices() {
  local dir=$1 entry=$2 to=$3 name=$4 version=$5 file text status sections='' n=0 count
  local notice=$3/PROTOCOL-COPYRIGHT.txt
  local -a files
  mapfile -d '' -t files < <(cd -- "$dir" &&
    find -L . -iname '*.xml' -type f -printf '%P\0' | sort -z)
  if ! wait "$!"; then
    bundle_miss "crates/$entry: cannot list its XML files"
    return 0
  fi
  for file in "${files[@]}"; do
    status=0
    text=$(awk "$BUNDLE_COPYRIGHT_AWK" <"$dir/$file") || status=$?
    if ((status == 3)); then
      bundle_miss "crates/$entry: $file: a <copyright> that is not closed, a </copyright>" \
        "that was not opened, or a block in another"
      continue
    elif ((status != 0)); then
      bundle_miss "crates/$entry: cannot read $file"
      continue
    fi
    [[ -n $text ]] || continue
    sections+=$'\n'"==> $file <=="$'\n\n'"$text"$'\n'
    n=$((n + 1))
  done
  ((n > 0)) || return 0
  if [[ -e $notice || -L $notice ]]; then
    bundle_miss "crates/$entry: PROTOCOL-COPYRIGHT.txt is a file of the crate (or of its" \
      "fallback), but the bundle writes one from the crate's <copyright> blocks"
    return 0
  fi
  {
    echo "The <copyright> blocks of the XML files of the crate $name $version (as Wayland's"
    echo "protocol definitions hold them), gathered by kokeWM's license bundle: under a heading"
    echo "for each file, its path in the crate, the text of each block as the file holds it but"
    echo "for its tags, the markers of a CDATA section right inside them and the common"
    echo "indentation of its lines. Entities such as &amp; are as the file writes them; a line"
    echo '"--" parts two blocks of one file.'
    printf '%s' "$sections"
  } >"$notice"
  bundle_generated+=("$notice")
  bundle_record "crates/$entry/PROTOCOL-COPYRIGHT.txt (protocol notices)" ""
  count="$n XML files"
  ((n > 1)) || count='1 XML file'
  text="    PROTOCOL-COPYRIGHT.txt  $bundle_last_expression"
  bundle_extra_lines+=("$text  (the <copyright> blocks of $count)")
}

bundle_crates_n=0
bundle_crates_lines=()
bundle_fallback_lines=()

# The crates: cargo tree's set, cargo metadata's attributes and paths.
bundle_crates() {
  local metadata tree line suffix=' (*)' key
  metadata=$(cargo metadata --frozen --format-version 1 --filter-platform "$BUNDLE_TARGET") ||
    bundle_fail "cargo metadata failed (offline, with the lock frozen: are the crates fetched?)"
  tree=$(cargo tree --frozen --target "$BUNDLE_TARGET" -e normal,build -p kokewm -p kokectl \
    --prefix none --format '{p}') ||
    bundle_fail "cargo tree failed (offline, with the lock frozen: are the crates fetched?)"
  local -A count=() info=()
  local name version kind license license_file dir source repository authors
  while IFS="$SEP" read -r name version kind license license_file dir source repository \
    authors; do
    key="$name $version"
    count[$key]=$((${count[$key]:-0} + 1))
    info[$key]="$kind$SEP$license$SEP$license_file$SEP$dir$SEP$source$SEP$repository$SEP$authors"
  done < <(jq -r --arg sep "$SEP" '
    def clean: tostring | gsub("[\n\r\t\u001f]"; " ");
    (.workspace_members // []) as $members | .packages[] |
    [.name, .version, (.id as $id | if ($members | any(. == $id)) then "member" else "-" end),
     (.license // ""), (.license_file // ""), (.manifest_path | sub("/Cargo.toml$"; "")),
     (.source // ""), (.repository // ""), ((.authors // []) | join(", "))]
    | map(clean) | join($sep)' <<<"$metadata")
  local -A wanted=()
  while IFS= read -r line; do
    [[ -n $line ]] || continue
    line=${line%"$suffix"}
    if [[ $line =~ ^([A-Za-z0-9_-]+)\ v([0-9A-Za-z.+-]+)(\ \(.*\))?$ ]]; then
      wanted["${BASH_REMATCH[1]} ${BASH_REMATCH[2]}"]=1
    else
      bundle_miss "cannot read cargo tree's line '$line'"
    fi
  done <<<"$tree"
  local keys=() entry to file strong rel fallback took expression line product
  local -a roots uncovered
  local -A products=()
  if ((${#wanted[@]})); then
    mapfile -t keys < <(printf '%s\n' "${!wanted[@]}" | sort)
  fi
  for key in "${keys[@]}"; do
    if [[ ${count[$key]:-0} != 1 ]]; then
      bundle_miss "crate $key: cargo metadata lists ${count[$key]:-0} packages of this name" \
        "and version"
      continue
    fi
    IFS="$SEP" read -r kind license license_file dir source repository authors \
      <<<"${info[$key]}"
    name=${key% *}
    version=${key#* }
    if [[ $kind == member ]]; then
      products[$name]=1
      continue
    fi
    entry=$name-$version
    to=$bundle/crates/$entry
    mkdir -p -- "$to"
    strong=0
    bundle_texts=()
    bundle_extra_lines=()
    # A part of the list can still hold one text of an OR, which satisfies the checks below:
    # a listing that fails is named here (the crate's other checks go on).
    mapfile -d '' -t roots < <(bundle_root_files "$dir" "${BUNDLE_NAMES[@]}")
    wait "$!" || bundle_miss "crates/$entry: cannot list its root license files"
    for file in "${roots[@]}"; do
      bundle_put "$dir/$file" "$to/$file"
      if bundle_is_text "$file"; then
        strong=1
        bundle_texts+=("$file")
      fi
    done
    if [[ -n $license_file ]]; then
      if bundle_inside "$license_file" && [[ -f $dir/$license_file ]]; then
        bundle_put "$dir/$license_file" "$to/$license_file"
        strong=1
        bundle_texts+=("${license_file##*/}")
      else
        bundle_miss "crates/$entry: its license_file $license_file is not a file of the package"
      fi
    fi
    bundle_below_root "$dir" "$entry" "$to" "$license_file"
    uncovered=()
    if ((strong)) && expression=$(bundle_expression "$license"); then
      mapfile -t uncovered < <(bundle_uncovered "$expression" "${bundle_texts[@]}")
    fi
    fallback=$BUNDLE_FALLBACKS/crates/$entry
    took=0
    if ((!strong || ${#uncovered[@]})); then
      if bundle_has_fallback "$fallback"; then
        bundle_fallback "$fallback" "$to"
        bundle_fallback_lines+=("  crates/$entry")
        took=1
      elif ((!strong)); then
        bundle_miss "crates/$entry: no license file (LICEN[CS]E*, COPYING*, UNLICENSE* or its" \
          "license_file) and no fallback $fallback/"
      else
        for line in "${uncovered[@]}"; do
          bundle_miss "crates/$entry: no license file of its own for ${line%%$'\t'*}, a part of" \
            "its license $license (no file's name holds ${line#*$'\t'}), and no fallback" \
            "$fallback/"
        done
      fi
    fi
    bundle_protocol_notices "$dir" "$entry" "$to" "$name" "$version"
    if [[ -z $source ]]; then
      rel='outside the repository'
      [[ $dir != "$root"/* ]] || rel=${dir#"$root"/}
      source="path ($rel)"
    fi
    printf 'name: %s\nversion: %s\nlicense: %s\nlicense-file: %s\nauthors: %s\nrepository: %s\nsource: %s\n' \
      "$name" "$version" "${license:--}" "${license_file:--}" "${authors:--}" \
      "${repository:--}" "$source" >"$to/Cargo-license.txt"
    bundle_generated+=("$to/Cargo-license.txt")
    bundle_record "crates/$entry" "$license"
    line="  crates/$entry  $bundle_last_expression"
    ((!took)) || line+='  (fallback)'
    bundle_crates_lines+=("$line" "${bundle_extra_lines[@]}")
    bundle_crates_n=$((bundle_crates_n + 1))
  done
  for product in kokewm kokectl; do
    [[ -n ${products[$product]:-} ]] ||
      bundle_miss "cargo tree's answer does not list the product $product"
  done
  ((bundle_crates_n > 0)) ||
    bundle_miss "cargo tree's answer lists no crate but the workspace's members"
}

bundle_nuget_n=0
bundle_nuget_lines=()
bundle_nuget_note=

# Reads $1, the record (data/licenses/nuget/ENTRY/NOTICES.tsv) of the NuGet package nuget/$2
# at $3 (its nuspec $4), which holds no license text of its own; $5... are the root notices
# taken from it. The record is one line of four fields between tabs: own, the one of those
# notices that holds the package's own license, that license (recorded), why; or unshipped,
# -, -, why, for a package the policy host does not ship, which holds only while the nuspec
# marks it a development dependency and it has no lib/, runtimes/, contentFiles/ or content/
# (its build/ and buildTransitive/ MSBuild files are not read). Sets bundle_nuget_note, what
# the index says of the package; says what is wrong.
bundle_nuget_record() {
  local record=$1 entry=$2 dir=$3 nuspec=$4 line n=0 name held=0
  local -a fields row=()
  shift 4
  bundle_reviewed[$record]=1
  bundle_nuget_note=''
  while IFS= read -r line || [[ -n $line ]]; do
    n=$((n + 1))
    [[ -n $line && $line != \#* ]] || continue
    IFS=$'\t' read -r -a fields <<<"$line"
    if ((${#row[@]} || ${#fields[@]} != 4)) ||
      ! { [[ ${fields[0]} == own ]] && bundle_inside "${fields[1]}" &&
        bundle_expression "${fields[2]}" >/dev/null ||
        [[ ${fields[0]} == unshipped && ${fields[1]} == - && ${fields[2]} == - ]]; }; then
      bundle_miss "$record line $n: not the one line of four fields between tabs (own, the" \
        "root notice that holds the package's license, that license, why; or unshipped, -," \
        "-, why)"
      return 0
    fi
    row=("${fields[@]}")
  done <"$record"
  if ((${#row[@]} == 0)); then
    bundle_miss "$record: no line (own or unshipped)"
    return 0
  fi
  if [[ ${row[0]} == own ]]; then
    for name; do
      [[ $name != "${row[1]}" ]] || held=1
    done
    if ((!held)); then
      bundle_miss "nuget/$entry: $record names ${row[1]}, which is no root notice of the" \
        "package"
      return 0
    fi
    bundle_record "nuget/$entry/${row[1]}" "${row[2]}"
    bundle_nuget_note="  (its license in ${row[1]})"
    return 0
  fi
  if ! grep -q -E '<developmentDependency>[[:space:]]*true[[:space:]]*</developmentDependency>' \
    -- "$dir/$nuspec"; then
    bundle_miss "nuget/$entry: $record says the package is not shipped, but its nuspec does" \
      "not mark it a development dependency"
    return 0
  fi
  for name in "$dir"/*; do
    name=${name##*/}
    case ${name,,} in
      lib | runtimes | contentfiles | content)
        bundle_miss "nuget/$entry: $record says the package is not shipped, but it holds" \
          "$name/ (what a project that takes it ships)"
        return 0
        ;;
    esac
  done
  bundle_nuget_note='  (not shipped: a development dependency without lib/, runtimes/,'
  bundle_nuget_note+=' contentFiles/ or content/)'
}

# The NuGet packages of the policy host's lock.
bundle_nuget() {
  local packages id version entry dir nuspec to file has license_lines line type value expression
  local note fallback
  local -a notices
  local license_re='^[[:space:]]*<license type="(expression|file)"( version="[^"]*")?>([^<]+)</license>[[:space:]]*$'
  [[ -f $BUNDLE_LOCK ]] || bundle_fail "$BUNDLE_LOCK is not there"
  packages=$(jq -r --arg sep "$SEP" '.dependencies[] | to_entries[]
    | select(.value.type != "Project") | [.key, (.value.resolved // "")] | join($sep)' \
    "$BUNDLE_LOCK" | sort -u) || bundle_fail "cannot read $BUNDLE_LOCK"
  [[ -n $packages ]] || bundle_miss "$BUNDLE_LOCK lists no package but the projects (an empty" \
    "lock, or one of another form)"
  while IFS="$SEP" read -r id version; do
    [[ -n $id ]] || continue
    if [[ ! $id =~ ^[A-Za-z0-9._-]+$ || ! $version =~ ^[A-Za-z0-9.+-]+$ ]]; then
      bundle_miss "$BUNDLE_LOCK: cannot read the package '$id' '$version'"
      continue
    fi
    entry=$id-$version
    dir=$nuget/${id,,}/${version,,}
    to=$bundle/nuget/$entry
    if [[ ! -d $dir ]]; then
      bundle_miss "nuget/$entry: not in the NuGet packages folder (${id,,}/${version,,}/;" \
        "scripts/system-install.sh fetch restores it)"
      continue
    fi
    nuspec=${id,,}.nuspec
    if [[ ! -f $dir/$nuspec ]]; then
      bundle_miss "nuget/$entry: no $nuspec in its package"
      continue
    fi
    mkdir -p -- "$to"
    bundle_put "$dir/$nuspec" "$to/$nuspec"
    has=0
    mapfile -t license_lines < <(grep -E '<license[[:space:]>]' -- "$dir/$nuspec" || true)
    if ((${#license_lines[@]} == 0)); then
      bundle_record "nuget/$entry" ""
      expression=$bundle_last_expression
    elif ((${#license_lines[@]} == 1)) && line=${license_lines[0]%$'\r'} &&
      [[ $line =~ $license_re ]]; then
      type=${BASH_REMATCH[1]}
      value=${BASH_REMATCH[3]}
      if [[ $type == expression ]]; then
        bundle_record "nuget/$entry" "$value"
        expression=$bundle_last_expression
      else
        bundle_record "nuget/$entry" ""
        expression=$bundle_last_expression
        value=${value//\\//}
        if bundle_inside "$value" && [[ -f $dir/$value ]]; then
          bundle_put "$dir/$value" "$to/$value"
          has=1
        else
          bundle_miss "nuget/$entry: its nuspec names the license file $value, which the" \
            "package does not hold"
        fi
      fi
    else
      bundle_miss "nuget/$entry: cannot read the license element of its $nuspec (one" \
        "<license type=\"expression|file\">…</license> line)"
      expression='(unread)'
    fi
    mapfile -d '' -t notices < <(bundle_root_files "$dir" 'licen[cs]e*' 'copying*' \
      'unlicense*' 'notice*' 'thirdpartynotices*' 'third[-_]party*')
    if ! wait "$!"; then
      bundle_miss "nuget/$entry: cannot list its root notices"
      continue
    fi
    for file in "${notices[@]}"; do
      bundle_put "$dir/$file" "$to/$file"
      if bundle_is_text "$file"; then
        has=1
      fi
    done
    note=''
    if ((!has)); then
      fallback=$BUNDLE_FALLBACKS/nuget/$entry
      if [[ -f $fallback/NOTICES.tsv ]]; then
        bundle_nuget_record "$fallback/NOTICES.tsv" "$entry" "$dir" "$nuspec" "${notices[@]}"
        note=$bundle_nuget_note
      elif bundle_has_fallback "$fallback"; then
        bundle_fallback "$fallback" "$to"
        bundle_fallback_lines+=("  nuget/$entry")
        note='  (fallback)'
      else
        bundle_miss "nuget/$entry: no license text of its own (a root LICEN[CS]E*, COPYING* or" \
          "UNLICENSE*, or the file its <license type=\"file\"> names; a NOTICE* or a" \
          "ThirdPartyNotices* alone is none), and neither a record $fallback/NOTICES.tsv nor" \
          "a fallback $fallback/"
      fi
    fi
    bundle_nuget_lines+=("  nuget/$entry  $expression$note")
    bundle_nuget_n=$((bundle_nuget_n + 1))
  done <<<"$packages"
}

bundle_std_line=

# The standard library's notices, of rustup's layout or of Arch's rust package.
bundle_rust_std() {
  local rustc=${RUSTC:-rustc} sysroot layout file version
  local -a files=()
  if ! sysroot=$("$rustc" --print sysroot) || [[ -z $sysroot ]]; then
    bundle_miss "rust-std: '$rustc --print sysroot' failed"
    return 0
  fi
  local rustup=$sysroot/share/doc/rust arch=$sysroot/share/licenses/rust
  if [[ -f $rustup/COPYRIGHT-library.html ]]; then
    bundle_put "$rustup/COPYRIGHT-library.html" "$bundle/rust-std/COPYRIGHT-library.html"
    if [[ -d $rustup/licenses ]]; then
      mapfile -d '' -t files < <(find "$rustup/licenses" -mindepth 1 -maxdepth 1 \
        \( -type f -o -xtype f \) -printf '%f\0' | sort -z)
      if ! wait "$!"; then
        bundle_miss "rust-std: cannot list $rustup/licenses/"
        return 0
      fi
    fi
    for file in "${files[@]}"; do
      bundle_put "$rustup/licenses/$file" "$bundle/rust-std/licenses/$file"
    done
    layout="rustup's layout"
  else
    if [[ -d $arch ]]; then
      mapfile -d '' -t files < <(find "$arch" -mindepth 1 -maxdepth 1 \
        \( -type f -o -xtype f \) -printf '%f\0' | sort -z)
      if ! wait "$!"; then
        bundle_miss "rust-std: cannot list $arch/"
        return 0
      fi
    fi
    if ((${#files[@]} == 0)); then
      bundle_miss "rust-std: the standard library's notices are in neither" \
        "$rustup/COPYRIGHT-library.html (rustup's layout) nor $arch/ (Arch's rust package)"
      return 0
    fi
    for file in "${files[@]}"; do
      bundle_put "$arch/$file" "$bundle/rust-std/$file"
    done
    layout="Arch's rust package"
  fi
  version=$("$rustc" --version) || version='rustc of an unknown version'
  bundle_expressions+=("rust-std"$'\t'"$BUNDLE_STD_LICENSE")
  bundle_std_line="  rust-std  $version, $layout"
}

bundle_own_n=0
bundle_own_lines=()

# kokeWM's own notices, as their index names them.
bundle_own() {
  local line n=0 fields name source about file
  local -a files
  local -A sources=() names=()
  if [[ ! -f $BUNDLE_INDEX ]]; then
    bundle_miss "$BUNDLE_INDEX is not there"
    return 0
  fi
  while IFS= read -r line || [[ -n $line ]]; do
    n=$((n + 1))
    [[ -n $line && $line != \#* ]] || continue
    IFS=$'\t' read -r -a fields <<<"$line"
    if ((${#fields[@]} != 4)); then
      bundle_miss "$BUNDLE_INDEX line $n: not four fields between tabs (the name in the" \
        "bundle, the source, the license, what it covers)"
      continue
    fi
    name=${fields[0]}
    source=${fields[1]}
    about=${fields[3]}
    if [[ ! $name =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ || -n ${names[$name]:-} ]]; then
      bundle_miss "$BUNDLE_INDEX line $n: the name '$name' is not a file's name, or twice"
      continue
    fi
    names[$name]=1
    sources[$source]=1
    if ! bundle_inside "$source" || [[ ! -f $source ]]; then
      bundle_miss "kokewm/$name: its source $source is not there"
      continue
    fi
    bundle_put "$source" "$bundle/kokewm/$name"
    bundle_record "kokewm/$name" "${fields[2]}"
    bundle_own_lines+=("  kokewm/$name  $bundle_last_expression  $about")
    bundle_own_n=$((bundle_own_n + 1))
  done <"$BUNDLE_INDEX"
  mapfile -d '' -t files < <(find "$BUNDLE_OWN" ! -type d -print0 | sort -z)
  if ! wait "$!"; then
    bundle_miss "$BUNDLE_OWN: cannot list its files"
    return 0
  fi
  for file in "${files[@]}"; do
    [[ $file == "$BUNDLE_INDEX" || -n ${sources[$file]:-} ]] ||
      bundle_miss "$file: not in $BUNDLE_INDEX"
  done
}

# Reads the files named as its arguments and prints a line for each line of theirs that holds
# a holder's SPDX tag (H) or a license's (L), or that begins, after a comment's marks (spaces,
# /, * and #), with "Copyright" and then a character that is no letter or the line's end (C;
# E when the value holds no letter A-Z or a-z after the word and a (C): it names no holder,
# as a year alone when the holder is on the next line, which is not read): the letter, the
# file and the value (after the tag and its spaces, or from "Copyright"; without the comment's
# end and the spaces before it), between tabs. A CR at a line's end is dropped and a tab read
# as a space. The tags' names and the word are written with [] so that no tool that reads
# SPDX tags or copyright lines takes them for this file's.
readonly BUNDLE_SPDX_AWK='
{
  sub(/\r$/, "")
  gsub(/\t/, " ")
  if (match($0, /SPDX-FileCopyrightText[:]/)) {
    kind = "H"
    value = substr($0, RSTART + RLENGTH)
  } else if (match($0, /SPDX-License-Identifier[:]/)) {
    kind = "L"
    value = substr($0, RSTART + RLENGTH)
  } else if (match($0, /^[ \/*#]*C[o]pyright([^A-Za-z]|$)/)) {
    kind = "C"
    match($0, /^[ \/*#]*/)
    value = substr($0, RLENGTH + 1)
  } else next
  sub(/^ +/, "", value)
  sub(/ *(\*\/ *)?$/, "", value)
  if (kind == "C" && value ~ /^C[o]pyright( *\([Cc]\))?[^A-Za-z]*$/) kind = "E"
  printf "%s\t%s\t%s\n", kind, FILENAME, value
}
'

# Writes kokewm/pipewire-spa-holders.txt, the holders of PipeWire's SPA headers, whose inline
# functions libspa-sys compiles into kokewm, beside their MIT text (PipeWire's COPYING,
# kokewm/pipewire-spa.txt): a paragraph that says what it is, each distinct value of the
# holders' SPDX tags (FileCopyrightText) and each distinct line that begins with "Copyright"
# (BUNDLE_SPDX_AWK) of every *.h under spa/ of the first directory of
# `${PKG_CONFIG:-pkg-config} --cflags-only-I libspa-0.2` (with
# PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1, as pkg-config-rs runs it) that holds spa/buffer/buffer.h
# (also through links to directories), in the order of LC_ALL=C, and the headers without a
# holder's tag or without a license's (whose license is then not checked). No version is
# pinned: a PipeWire update changes the list, not the outcome. Records it as MIT and lists it
# with kokeWM's own. Says when the environment sets a variable of BUNDLE_SPA_OVERRIDES or
# cannot be listed, when pkg-config fails, when no directory of its holds
# spa/buffer/buffer.h, when it cannot list or read the headers, each header whose license is
# not MIT (a change of PipeWire's license, to review), each line that begins with
# "Copyright" but names no holder (E), a notice of the index of the same name, and a bundle
# without pipewire-spa.txt.
bundle_spa() {
  local pkg_config=${PKG_CONFIG:-pkg-config} entry=kokewm/$BUNDLE_SPA_HOLDERS
  local notice=$bundle/kokewm/$BUNDLE_SPA_HOLDERS flags word include='' text kind file value
  local sorted count
  local -a environment overrides=() words headers untagged=()
  local -A holders=() tagged=() licensed=()
  [[ -f $bundle/kokewm/$BUNDLE_SPA_TEXT ]] ||
    bundle_miss "kokewm/$BUNDLE_SPA_TEXT, the MIT text of PipeWire's SPA headers, is not in" \
      "the bundle ($BUNDLE_INDEX names it)"
  if [[ -e $notice || -L $notice ]]; then
    bundle_miss "$entry: $BUNDLE_INDEX names it, but the bundle writes it from PipeWire's SPA" \
      "headers"
    return 0
  fi
  mapfile -d '' -t environment < <(env -0)
  if ! wait "$!"; then
    bundle_miss "$entry: cannot list the environment"
    return 0
  fi
  for word in "${environment[@]}"; do
    word=${word%%=*}
    [[ ! $word =~ $BUNDLE_SPA_OVERRIDES ]] || overrides+=("$word")
  done
  if ((${#overrides[@]})); then
    bundle_miss "$entry: the environment sets ${overrides[*]}, which libspa-sys's build" \
      "(system-deps, pkg-config-rs) reads in place of what '$pkg_config --cflags-only-I" \
      "$BUNDLE_SPA_PACKAGE' reads here, so that it may compile other SPA headers than those" \
      "this reads: unset it for the build"
    return 0
  fi
  # As pkg-config-rs runs it: else pkgconf leaves out an -I of a directory that CPATH,
  # C_INCLUDE_PATH or PKG_CONFIG_SYSTEM_INCLUDE_PATH names.
  flags=$(PKG_CONFIG_ALLOW_SYSTEM_CFLAGS=1 "$pkg_config" --cflags-only-I \
    "$BUNDLE_SPA_PACKAGE") || {
    bundle_miss "$entry: '$pkg_config --cflags-only-I $BUNDLE_SPA_PACKAGE' failed (PipeWire's" \
      "SPA headers are libpipewire's, a PKGBUILD's depends; pkg-config is pkgconf, its" \
      "makedepends)"
    return 0
  }
  # Without -r: pkg-config writes a space in a path as "\ ", and read takes it back, as
  # libspa-sys's build (pkg-config-rs) does.
  # shellcheck disable=SC2162
  read -a words <<<"$flags"
  for word in "${words[@]}"; do
    if [[ $word == -I?* && -f ${word#-I}/$BUNDLE_SPA_HEADER ]]; then
      include=${word#-I}
      break
    fi
  done
  if [[ -z $include ]]; then
    bundle_miss "$entry: no directory of '$pkg_config --cflags-only-I $BUNDLE_SPA_PACKAGE'" \
      "('$flags') holds $BUNDLE_SPA_HEADER, the SPA header kokewm's code calls"
    return 0
  fi
  mapfile -d '' -t headers < <(cd -- "$include" &&
    find -L spa -name '*.h' -type f -print0 | sort -z)
  if ! wait "$!"; then
    bundle_miss "$entry: cannot list the SPA headers under $include/spa/"
    return 0
  fi
  text=$(cd -- "$include" && awk "$BUNDLE_SPDX_AWK" "${headers[@]}" </dev/null) || {
    bundle_miss "$entry: cannot read the SPA headers under $include/spa/"
    return 0
  }
  while IFS=$'\t' read -r kind file value; do
    case $kind in
      H)
        if [[ -n $value ]]; then
          holders[$value]=1
          tagged[$file]=1
        fi
        ;;
      C) holders[$value]=1 ;;
      E)
        bundle_miss "$entry: $file has a line that begins with \"Copyright\" but names no" \
          "holder ('$value'; a holder on the next line is not read): to review"
        ;;
      L)
        licensed[$file]=1
        [[ $value == MIT ]] ||
          bundle_miss "$entry: $file declares the license '$value', not MIT: PipeWire's SPA" \
            "headers changed their license (review $BUNDLE_OWN/$BUNDLE_SPA_TEXT and this check)"
        ;;
    esac
  done <<<"$text"
  for file in "${headers[@]}"; do
    [[ -n ${tagged[$file]:-} && -n ${licensed[$file]:-} ]] || untagged+=("$file")
  done
  sorted=''
  if ((${#holders[@]})); then
    sorted=$(printf '%s\n' "${!holders[@]}" | sort) || {
      bundle_miss "$entry: cannot sort the holders of the SPA headers"
      return 0
    }
  fi
  count=${#headers[@]}
  {
    cat <<EOF
The holders of PipeWire's SPA headers, whose inline functions libspa-sys compiles into
kokewm: each distinct SPDX-FileCopyrightText, and each distinct line that begins with
"Copyright", of the headers under spa/ of the include directory pkg-config names for
libspa-0.2, as kokeWM's license bundle read them when the package was built, in the order
of LC_ALL=C. Each header that declares its license declares MIT; the MIT text is PipeWire's
COPYING, pipewire-spa.txt beside this file.
Headers read: $count.

EOF
    [[ -z $sorted ]] || printf '%s\n' "$sorted"
    echo
    if ((${#untagged[@]})); then
      echo "Headers without an SPDX-FileCopyrightText or an SPDX-License-Identifier (their lines that"
      echo "begin with \"Copyright\" are among the holders above; the license of one without an"
      echo "SPDX-License-Identifier is not checked, PipeWire's COPYING says MIT):"
      printf '  %s\n' "${untagged[@]}"
    else
      echo "Every header has an SPDX-FileCopyrightText and an SPDX-License-Identifier."
    fi
  } >"$notice"
  bundle_generated+=("$notice")
  bundle_record "$entry" MIT
  text="  $entry  $bundle_last_expression  The holders of PipeWire's SPA headers, which the"
  text+=" bundle writes from those of the build's host; their MIT text is $BUNDLE_SPA_TEXT."
  bundle_own_lines+=("$text")
  bundle_own_n=$((bundle_own_n + 1))
}

# The fallbacks of the repository that no package took, the reviews of no crate of the
# bundle, and what is neither in data/licenses/crates/ and data/licenses/nuget/.
bundle_unused_fallbacks() {
  local dir kind
  local -a kinds=() dirs=()
  for kind in crates nuget; do
    [[ ! -d $BUNDLE_FALLBACKS/$kind ]] || kinds+=("$BUNDLE_FALLBACKS/$kind")
  done
  ((${#kinds[@]})) || return 0
  mapfile -d '' -t dirs < <(find "${kinds[@]}" -mindepth 1 -maxdepth 1 -print0 | sort -z)
  if ! wait "$!"; then
    bundle_miss "cannot list $BUNDLE_FALLBACKS/crates/ and $BUNDLE_FALLBACKS/nuget/"
    return 0
  fi
  for dir in "${dirs[@]}"; do
    if [[ ! -d $dir || -L $dir ]]; then
      bundle_miss "$dir: not a directory (a fallback's or a crate's review's)"
      continue
    fi
    if [[ -f $dir/EXTRA.tsv && -z ${bundle_reviewed[$dir/EXTRA.tsv]:-} ]]; then
      bundle_miss "$dir/EXTRA.tsv: the review of no crate of the bundle (after a version" \
        "bump): remove it, or move it to the new version once checked"
    fi
    if [[ -f $dir/NOTICES.tsv && -z ${bundle_reviewed[$dir/NOTICES.tsv]:-} ]]; then
      bundle_miss "$dir/NOTICES.tsv: the record of no package that needs one (after a" \
        "version bump, or once the package ships a license text of its own): remove it, or" \
        "move it to the new version once checked"
    fi
    if [[ -z ${bundle_used[$dir]:-} ]] &&
      { bundle_has_fallback "$dir" || [[ ! -f $dir/EXTRA.tsv && ! -f $dir/NOTICES.tsv ]]; }; then
      bundle_miss "$dir: a fallback no package takes (after a version bump, or once the" \
        "package ships its own license file): remove it"
    fi
  done
}

bundle_readme() {
  cat <<EOF
kokeWM: the notices of the code its package carries

kokeWM is GPL-3.0-or-later; its policy side (the SDK, Wire, Defaults and Translate
assemblies and the skel's policy) is MIT (kokewm/policy-MIT.txt). kokeWM's GPL-licensed
code carries one additional permission under section 7 of the GNU GPL version 3, for
policies and shaders that interface with kokeWM only through its MIT side for policy
authors: kokewm/kokeWM-policy-exception.txt states it and its terms. Each directory here
holds the notices of code the package's programs carry, as that code publishes them:

  crates/    the Rust crates kokewm and kokectl link, or that generate code into them at
             build time (cargo tree over normal and build edges, on $BUNDLE_TARGET), each
             with its license files and Cargo-license.txt (its manifest's license, authors
             and repository), and PROTOCOL-COPYRIGHT.txt when its XML files hold
             <copyright> blocks (the bundle writes it from them)
  nuget/     the NuGet packages of the C# policy host, each with its nuspec and notices
  rust-std/  the Rust standard library's notices, of the toolchain that built kokewm
  kokewm/    kokeWM's own license texts of LICENSES/ (policy-MIT.txt,
             kokeWM-policy-exception.txt), the notices of code kokeWM ported or carries in
             its own files, the holders of PipeWire's SPA headers, whose inline
             functions libspa-sys compiles into kokewm (pipewire-spa-holders.txt, which the
             bundle writes from the headers of the build's host; their MIT text is
             pipewire-spa.txt), and the text of the GNU LGPL version 2.1 of KDE's
             server-decoration protocol, from which wayland-protocols-misc generates code
             kokewm carries (kde-server-decoration.txt; the protocol's holder is in that
             crate's PROTOCOL-COPYRIGHT.txt)

A crate's directory also holds, at their paths, the license files it keeps below its root
for code the programs carry; each is listed under its crate, with its license. A crate whose
XML files (as Wayland's protocol definitions, from which code is generated) hold <copyright>
blocks also holds PROTOCOL-COPYRIGHT.txt: those blocks, under each file's path in the crate,
listed under its crate with NOASSERTION (the bundle reads no license from the blocks: most
name none, and some name an SPDX license; see each block). A package marked
(fallback) ships no license file of its own, or none for a part of its license: the
FALLBACK.txt in its directory says where the texts beside it come from, and why. A NuGet
package marked (its license in FILE) ships its own license in that notice; one marked (not
shipped) is a development dependency (analyzers) the policy host does not carry, here with
its notices all the same.

Crates ($bundle_crates_n):
EOF
  printf '%s\n' "${bundle_crates_lines[@]}"
  printf '\nNuGet packages (%s):\n' "$bundle_nuget_n"
  ((bundle_nuget_n == 0)) || printf '%s\n' "${bundle_nuget_lines[@]}"
  printf '\nThe Rust standard library:\n%s\n' "$bundle_std_line"
  printf "\nkokeWM's own (%s):\n" "$bundle_own_n"
  ((bundle_own_n == 0)) || printf '%s\n' "${bundle_own_lines[@]}"
  printf '\nFallbacks (%s):\n' "${#bundle_fallback_lines[@]}"
  ((${#bundle_fallback_lines[@]} == 0)) || printf '%s\n' "${bundle_fallback_lines[@]}"
}

bundle_main() {
  (($# == 3)) || bundle_die "$BUNDLE_USAGE"
  [[ -d $1 ]] || bundle_die "ROOT $1 is not a directory"
  root=$(realpath -e -- "$1")
  nuget=$(realpath -m -- "$2")
  out=$(realpath -m -- "$3")
  local held
  if [[ -e $out || -L $out ]]; then
    [[ -d $out && ! -L $out ]] ||
      bundle_die "OUT $3 holds something: give an empty directory, or one not there yet"
    held=$(find "$out" -mindepth 1 -print -quit) || bundle_fail "cannot read OUT $3"
    [[ -z $held ]] ||
      bundle_die "OUT $3 holds something: give an empty directory, or one not there yet"
  fi
  bundle=$out/bundle
  mkdir -p -- "$bundle/crates" "$bundle/nuget" "$bundle/rust-std" "$bundle/kokewm"
  cd "$root"
  bundle_crates
  bundle_nuget
  bundle_rust_std
  bundle_own
  bundle_spa
  bundle_unused_fallbacks
  bundle_readme >"$bundle/README.txt"
  if ((${#bundle_expressions[@]})); then
    printf '%s\n' "${bundle_expressions[@]}" | sort -u >"$out/license-expressions.txt"
    cut -f 2 "$out/license-expressions.txt" | tr '()' '  ' | tr ' ' '\n' |
      grep -v -x -E 'OR|AND|WITH|' | sort -u >"$out/license-symbols.txt" ||
      bundle_fail "cannot write $out/license-symbols.txt"
  else
    : >"$out/license-expressions.txt"
    : >"$out/license-symbols.txt"
  fi
  find "$out" -type d -exec chmod 755 {} +
  find "$out" -type f -exec chmod 644 {} +
  local other generated
  other=$(find "$out" ! -type d ! -type f -printf '%P ') || bundle_fail "cannot scan $out"
  [[ -z $other ]] || bundle_miss "neither files nor directories in the bundle: $other"
  generated=$(grep -l -F -e "$root/" -e "$nuget/" -- "$bundle/README.txt" \
    "$out/license-expressions.txt" "$out/license-symbols.txt" "${bundle_generated[@]}") ||
    (($? == 1)) || bundle_fail "cannot read what it wrote in $out"
  [[ -z $generated ]] || bundle_miss "a host's path in what it wrote: $generated"
  if ((bundle_missing)); then
    bundle_fail "the bundle is not complete (above); $out is not one"
  fi
  echo "license-bundle: $bundle_crates_n crates, $bundle_nuget_n NuGet packages, the" \
    "standard library and $bundle_own_n of kokeWM's own notices (${#bundle_fallback_lines[@]}" \
    "by fallbacks) into $bundle"
}

bundle_main "$@"
