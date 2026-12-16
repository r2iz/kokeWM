#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Y0c (throwaway): runs the WSI query client against the headless kokeWM that started it
# (kokewm --run), once per advertisement of the fake wp_color_manager_v1. $1 is the file the
# fake reads at each bind, $2 the global's version, $3 the output directory.
set -u
cfg=$1 version=$2 out=$3
client=$(dirname "$0")/client/y0c-wsi-query
mkdir -p "$out"

# The advertisement of m5b-plan 4.4 for the version (windows_scrgb in: 12 の 8's FP16).
base_intents="0"
base_features="1 2 4 5 7"
base_tf="1 2 5 11"
base_primaries="1 6 8 9"
case $version in
  1) base_tf="$base_tf 9" ;;
  2) base_tf="$base_tf 14" ;;
  3) base_tf="$base_tf 14"; base_features="$base_features 8" ;;
esac
# Every value the protocol has at the version (the most Mesa could take).
all_intents="0 1 2 3 4"
all_features="0 1 2 3 4 5 6 7"
all_tf="1 2 3 4 5 6 7 8 9 10 11 12 13"
all_primaries="1 2 3 4 5 6 7 8 9 10"
if ((version >= 2)); then all_intents="$all_intents 5"; all_tf="$all_tf 14"; fi
if ((version >= 3)); then all_features="$all_features 8"; fi

advertise() {
  printf 'version %s\nintents %s\nfeatures %s\ntf %s\nprimaries %s\n' \
    "$version" "$1" "$2" "$3" "$4" >"$cfg"
}

query() {
  local name=$1
  shift
  cp "$cfg" "$out/$name.advert"
  WAYLAND_DEBUG=client "$client" "$@" >"$out/$name.out" 2>"$out/$name.wire"
  echo "exit $?" >>"$out/$name.out"
}

without() {
  local drop=$1 list=$2 v kept=''
  for v in $list; do [[ $v == "$drop" ]] || kept="$kept $v"; done
  echo "${kept# }"
}

advertise "$base_intents" "$base_features" "$base_tf" "$base_primaries"
query base
query base-no-colorspace-ext --no-colorspace-ext
advertise "$all_intents" "$all_features" "$all_tf" "$all_primaries"
query all
if ((version == 3)); then
  advertise "$all_intents" "$all_features" "$all_tf" "$all_primaries"
  WAYLAND_DEBUG=client vulkaninfo >"$out/vulkaninfo.out" 2>"$out/vulkaninfo.wire"
  echo "exit $?" >>"$out/vulkaninfo.out"
  for f in $all_features; do
    advertise "$all_intents" "$(without "$f" "$all_features")" "$all_tf" "$all_primaries"
    query "all-without-feature-$f"
  done
  for t in $all_tf; do
    advertise "$all_intents" "$all_features" "$(without "$t" "$all_tf")" "$all_primaries"
    query "all-without-tf-$t"
  done
  for p in $all_primaries; do
    advertise "$all_intents" "$all_features" "$all_tf" "$(without "$p" "$all_primaries")"
    query "all-without-primaries-$p"
  done
  for i in $all_intents; do
    advertise "$(without "$i" "$all_intents")" "$all_features" "$all_tf" "$all_primaries"
    query "all-without-intent-$i"
  done
  advertise "" "" "" ""
  query nothing
fi
echo done >"$out/driver.done"
