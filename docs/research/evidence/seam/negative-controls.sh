#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Negative controls of the seam check: weaken one frozen bound in the real kokewm-core file,
# expect `cargo check` of the scratch to fail, restore the file byte for byte.
set -uo pipefail
repo=~/git/kokeWM
cd "$repo/target/scratch-seam"
export TMPDIR="$repo/target/tmp-seam" CARGO_BUILD_JOBS=4
view="$repo/crates/kokewm-core/src/output/view.rs"
presenter="$repo/crates/kokewm-core/src/output/presenter.rs"
trap 'for f in "$view" "$presenter"; do [[ -e $f.orig-neg ]] && mv "$f.orig-neg" "$f"; done' EXIT
status=0
control() { # name file from to
  local name=$1 file=$2 from=$3 to=$4 out
  cp -p "$file" "$file.orig-neg"
  python3 -c 'import sys; p,a,b=sys.argv[1:]; s=open(p).read(); assert a in s; open(p,"w").write(s.replace(a,b,1))' "$file" "$from" "$to"
  out=$(cargo check --offline 2>&1)
  mv "$file.orig-neg" "$file"
  if grep -q '^error' <<<"$out"; then
    echo "REJECTED $name: $(grep -E '^error' <<<"$out" | head -3 | tr '\n' ' ')"
  else
    echo "ACCEPTED $name (the check has no teeth here)"; status=1
  fi
}
control tex-without-static "$view" "type Tex: Texture + Clone + 'static;" "type Tex: Texture + Clone;"
control view-without-import-all "$view" "type View<'a>: PresentRenderer
        + ImportAll
        + RendererSuper" "type View<'a>: PresentRenderer
        + RendererSuper"
control err-without-send-sync "$view" "type Err: std::error::Error + Send + Sync + 'static;" "type Err: std::error::Error + 'static;"
control view-without-fixed-tex-and-err "$view" "RendererSuper<TextureId = Self::Tex, Error = Self::Err>" "RendererSuper"
control present-renderer-without-bind "$presenter" "pub(crate) trait PresentRenderer: Renderer + Bind<Dmabuf> {" "pub(crate) trait PresentRenderer: Renderer {"
echo "after restore:"; cargo check --offline 2>&1 | grep -E '^(error|warning)|Finished' || status=1
exit $status
