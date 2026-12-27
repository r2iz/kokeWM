#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Enforces the crate rules of ADR-007 and ADR-014 (docs/design/m1a-plan.md, 依存ルール and
# unsafe の方針; the M2 and M3-0 addenda):
#  - edges between workspace crates must be in the allowed table below;
#  - each crate's direct external dependencies must be in its allowlist (kokewm-core's has
#    neither zbus nor pipewire: the app reaches them through the adapters);
#  - pure (L0) crates must not depend on Smithay, Wayland, Vulkan, KMS or IPC crates;
#  - GPU (L1) crates must not depend on Smithay, Wayland, calloop, input or IPC crates;
#  - contract crates (koke-policy, koke-ipc; ADR-007, M2 addendum) obey the L0 prohibitions,
#    and koke-policy's `contract` module does not name prost (only its `wire` does);
#  - adapters (koke-dbus, koke-pipewire; ADR-007, M3-0 addendum) use their own IPC crate
#    only: never tokio, Smithay, Wayland, calloop, input, the GPU stack, the other adapter's
#    IPC crate or kokeWM's crates above L0;
#  - anyhow is only allowed in the binaries (application errors never leak into libraries);
#  - unsafe_code may be allowed only on the declarations of koke-gpu's FFI modules in its
#    src/lib.rs (and in its S1 gate test), on koke-render's `PipelineKind::shaders`, which
#    vouches for its committed SPIR-V (ShaderCode), and `ValidatedSpirv::shaders`, which
#    vouches for a user's shader that the checking child's spirv-val accepted (M7 G1), on
#    kokewm-core's `ShmBuffer::copy_rows` and `ShmBuffer::write_rows` (M3 C2), the audited
#    copies out of and into a client's shm pool, on the declaration of koke-pipewire's FFI
#    module `spa_fill` (M3 P5), and on the declaration of the Vulkan module of kokewm-core's
#    WSI test client (`examples/wsi_client`, m5b-plan E1); never in a manifest, and every
#    crate inherits the workspace lints;
#  - no code or doctest calls zbus's `session()` or `system()`, which fall back to the
#    user's buses, nor a PipeWire context's `connect` or `connect_rc`, which fall back to
#    the user's PipeWire (m3-plan 3 の 47): the app passes every address explicitly;
#  - every package of Cargo.lock has a license of the table below, or a recorded choice of
#    one for a dual license; the workspace's members are GPL-3.0-or-later;
#  - the product binary is built without test features;
#  - only koke-render's manifest names its feature `s7-hang`, the S7 GPU hang tool's
#    (m3-plan 7.2);
#  - Smithay features that change ImportAll or add other renderers and backends stay off;
#  - koke-gpu's format types are used in kokewm-core and the binary only by vk_smithay (the
#    e2e's test client excepted: J-3177);
#  - koke-anim names no clock (koke-time's `Clock` and `ManualClock`, std's `Instant` and
#    `SystemTime`): it takes the times it needs (ADR-006 decision 2; M4 N1);
#  - koke-ir (M7 E0; ADR-007's M7 E0 addendum) is an L0 crate with no workspace edge and
#    thiserror only: kokewm-core reaches it for the declared effects (fx::declared; M7 E2,
#    ADR-007's M7 E2 note), and koke-anim for the declared simulations (IrSimulation; M7 S3,
#    m7-plan 4.1);
#  - the UI crates (koke-ui, koke-text; ADR-031 decisions 2-5, ADR-007's M6 addendum) obey
#    the L0 prohibitions: taffy is koke-ui's alone and cosmic-text koke-text's (the tables
#    below refuse them elsewhere), taffy's `parse` and `parse_faster` (cssparser and
#    dtoa-short, MPL-2.0) stay off, and the font stack under cosmic-text (skrifa, read-fonts,
#    font-types) resolves to one version each (M6 P0 8.6).
# Dependency rules cover normal and build dependencies. Dev-dependencies are intentionally
# unchecked: they only reach test binaries, which may use test support from other layers
# (for example koke-gpu's `testing` in koke-render's tests). The license rule covers them
# too. Re-exports of koke_gpu format types through other crates or through type aliases,
# and of external crates and error types through the adapters, are left to code review.
#   scripts/check-deps.sh [ROOT]     ROOT defaults to the workspace (tests pass their own)
set -euo pipefail
cd "${1:-"$(dirname "$0")/.."}"

status=0
fail() { echo "check-deps: $*" >&2; status=1; }

# Source-level rules: checked first, so that they are reported even when a manifest no
# longer parses.
while IFS= read -r msg; do fail "$msg"; done < <(python3 - <<'EOF'
import pathlib, re

crates = pathlib.Path("crates")

# unsafe_code allowed (or weakened) anywhere, including tests and attributes that rustfmt
# split over several lines. Inside koke-gpu, the only allowances are `#[allow(unsafe_code)]`
# directly on the private declarations of the FFI modules in src/lib.rs, and the S1 gate.
# Outside it, each audited site is allowed once, directly on its declaration (ADR-014):
# koke-render's `PipelineKind::shaders` and `ValidatedSpirv::shaders` (M7 G1: a user's
# shader that the checking child's spirv-val accepted; ADR-014, G1 addendum), kokewm-core's
# `ShmBuffer::copy_rows` and `ShmBuffer::write_rows`, and koke-pipewire's FFI module,
# declared privately in its crate root as koke-gpu's are. write_rows came with M3 C2
# (ADR-014, C2 addendum); spa_fill with M3 P5 (ADR-014, P5 addendum); the WSI test client's
# `vulkan` with M5b E1 (ADR-014, E1 addendum): a test client's own Vulkan, on libwayland's
# surface, which koke-gpu's safe API does not make.
allow_unsafe = re.compile(r"\b(allow|expect|warn)\s*\([^)]*\bunsafe_code\b", re.S)
def allowance_on_fn(visibility, name):
    return re.compile(
        r"#\[allow\(\s*unsafe_code\s*,\s*reason\s*=\s*\"[^\"]*\"\s*,?\s*\)\]\s*"
        + visibility + r"\s+fn\s+" + name + r"\s*\(",
        re.S,
    )
allowed_sites = {
    crates / "koke-render" / "src" / "plan.rs": [allowance_on_fn(r"pub\(crate\)", "shaders")],
    crates / "koke-render" / "src" / "validated_spirv.rs": [allowance_on_fn(r"pub", "shaders")],
    crates / "kokewm-core" / "src" / "vk_smithay" / "renderer" / "shm.rs": [
        allowance_on_fn(r"pub\(super\)", "copy_rows"),
        allowance_on_fn(r"pub\(super\)", "write_rows"),
    ],
    crates / "koke-pipewire" / "src" / "lib.rs": [
        re.compile(r"#\[allow\(unsafe_code\)\]\s*mod\s+spa_fill\s*;"),
    ],
    crates / "kokewm-core" / "examples" / "wsi_client" / "main.rs": [
        re.compile(r"#\[allow\(unsafe_code\)\]\s*mod\s+vulkan\s*;"),
    ],
}
gpu = crates / "koke-gpu"
gpu_ffi_decl = re.compile(
    r"#\[allow\(unsafe_code\)\]\s*mod\s+(device|diagnostics|dmabuf|image|memory|pipeline|submit|sync)\s*;"
)
for path in sorted(crates.rglob("*.rs")):
    text = path.read_text()
    if not path.is_relative_to(gpu):
        for site in allowed_sites.get(path, []):
            text = site.sub("", text, count=1)
        if allow_unsafe.search(text):
            print(f"unsafe_code is allowed outside crates/koke-gpu: {path}")
        continue
    if path == gpu / "tests" / "spike_gate.rs":
        continue
    if path == gpu / "src" / "lib.rs":
        text = gpu_ffi_decl.sub("", text)
    if allow_unsafe.search(text):
        print(f"unsafe_code is allowed outside the koke-gpu module declarations: {path}")

lints = re.compile(r"^\[lints\][ \t]*\n[ \t]*workspace[ \t]*=[ \t]*true[ \t]*$", re.M)
for manifest in sorted(crates.glob("*/Cargo.toml")):
    text = manifest.read_text()
    if "unsafe_code" in text:
        print(f"{manifest} sets unsafe_code; only koke-gpu module declarations may allow it")
    if not lints.search(text):
        print(f"{manifest} does not inherit the workspace lints ([lints] workspace = true)")

# The S7 acceptance run's GPU hang tool (m3-plan 7.2) is koke-render's example behind
# koke-render's own feature `s7-hang`: no other manifest, the workspace's included, may name
# it (turn it on, forward it), so that no build of a test or of the product reaches the tool.
# Comments are stripped.
hang_feature = re.compile(r"s7[-_]hang", re.I)
own_manifest = crates / "koke-render" / "Cargo.toml"
for manifest in [pathlib.Path("Cargo.toml"), *sorted(crates.glob("*/Cargo.toml"))]:
    if manifest == own_manifest or not manifest.is_file():
        continue
    text = "\n".join(line.split("#", 1)[0] for line in manifest.read_text().splitlines())
    if hang_feature.search(text):
        print(f"the GPU hang tool's feature is koke-render's own: {manifest}")

# koke-gpu's own format types are converted in kokewm-core's vk_smithay only. Comments are
# stripped; every `use` statement that names koke_gpu is scanned up to its `;` (so nested
# braces cannot hide a name), and globs and aliases of koke_gpu are refused because they
# would bring the types in under other names. The binary's own tests (the e2e) are left out:
# its test client reaches koke-gpu through a dev-dependency, as a client, to make its own
# dmabufs (m5b-plan 6.1, J-3177).
format_types = re.compile(r"\b(Fourcc|Modifier|ModifierInfo|FormatTable)\b")
gpu_path = re.compile(r"\bkoke_gpu\s*::\s*(Fourcc|Modifier|ModifierInfo|FormatTable)\b")
gpu_alias = re.compile(r"\bkoke_gpu\s+as\b")
comments = re.compile(r"//[^\n]*|/\*.*?\*/", re.S)
use_stmt = re.compile(r"\buse\b[^;]*;", re.S)
def uses_gpu_format(code):
    if gpu_path.search(code) or gpu_alias.search(code):
        return True
    for stmt in use_stmt.findall(code):
        if "koke_gpu" in stmt and (
            format_types.search(stmt) or "*" in stmt or re.search(r"\bself\s+as\b", stmt)
        ):
            return True
    return False
vk_smithay = crates / "kokewm-core" / "src" / "vk_smithay"
e2e_tests = crates / "kokewm" / "tests"
for root in (crates / "kokewm-core", crates / "kokewm"):
    for path in sorted(root.rglob("*.rs")):
        if path.is_relative_to(vk_smithay) or path.is_relative_to(e2e_tests):
            continue
        if uses_gpu_format(comments.sub("", path.read_text())):
            print(f"koke_gpu format type used outside vk_smithay: {path}")

# The policy contract's DTOs are the .proto's shape without prost: only `wire` sees prost
# (ADR-007, M2 addendum). Comments are stripped, as above.
contract = crates / "koke-policy" / "src" / "contract"
for path in [contract.with_suffix(".rs"), *sorted(contract.rglob("*.rs"))]:
    if path.is_file() and re.search(r"\bprost(_[a-z]+)?\b", comments.sub("", path.read_text())):
        print(f"the policy contract names prost (only its wire may): {path}")

# zbus's `session()` and `system()` (of Connection, connection::Builder, their blocking
# twins and Address) connect to the user's buses when the environment names none
# (zbus-5.14.0/src/address/mod.rs:62-103): tests and development runs would take names on
# the user's session bus or inhibitors on the real logind (m3-plan 3 の 47). The app passes
# every address explicitly. Matched by shape, so that an alias is caught too. Comments may
# name them; the fenced blocks of doc comments are code (cargo test runs them as doctests).
default_bus = re.compile(r"\b\w+\s*::\s*(session|system)\s*\(\s*\)")
block_comment = re.compile(r"/\*.*?\*/", re.S)
def code_lines(text):
    text = block_comment.sub(lambda m: "\n" * m.group().count("\n"), text)
    fenced = False
    for line in text.split("\n"):
        body = line.lstrip()
        if body.startswith(("///", "//!")):
            prose = body[3:].lstrip()
            if prose.startswith(("```", "~~~")):
                fenced = not fenced
                yield ""
            else:
                yield prose if fenced else ""
        else:
            yield line.split("//", 1)[0]
# A PipeWire context's `connect` and `connect_rc` (pipewire-0.10.0/src/context/mod.rs:60,
# rc.rs:84) connect to the remote the environment or its properties name, else to
# PipeWire's own (`$XDG_RUNTIME_DIR/pipewire-0`, the user's); koke-pipewire connects the
# socket the app names and hands it to `connect_fd` (ADR-007, M3 P5 addendum). A stream's
# `connect` takes a direction first, which this does not match.
default_remote = re.compile(r"\.\s*connect_rc\s*\(|\.\s*connect\s*\(\s*(None\b|Some\s*\()")
# koke-anim's curves and models are pure functions of the times they are given (ADR-006
# decision 2; m4-plan 3 の 4): it names no clock, koke-time's or std's, so it cannot read one.
anim_clock = re.compile(r"\b(Clock|ManualClock|Instant|SystemTime)\b")
for path in sorted((crates / "koke-anim").rglob("*.rs")):
    for number, line in enumerate(code_lines(path.read_text()), 1):
        for name in anim_clock.finditer(line):
            print(f"koke-anim names a clock at {path}:{number} ({name.group()}); it takes times")
for path in sorted(crates.rglob("*.rs")):
    for number, line in enumerate(code_lines(path.read_text()), 1):
        for call in default_bus.finditer(line):
            print(f"default bus address at {path}:{number} ({call.group()}); pass the address")
        for call in default_remote.finditer(line):
            print(f"default PipeWire remote at {path}:{number} ({call.group()}); connect the socket")
EOF
)

declare -A allowed=(
  [koke-time]=""
  [koke-geom]=""
  [koke-color]=""
  [koke-correction]="koke-color"
  [koke-anim]="koke-time koke-geom koke-ir"
  [koke-ir]=""
  [koke-resource]="koke-time"
  [koke-timing]="koke-time"
  [koke-policy]="koke-time"
  [koke-ipc]=""
  [koke-gpu]="koke-resource"
  [koke-render]="koke-gpu koke-color koke-geom koke-resource koke-time"
  [koke-dbus]="koke-time"
  [koke-pipewire]="koke-time"
  [koke-ui]="koke-geom koke-anim koke-time"
  [koke-text]="koke-geom koke-ui"
  [kokewm-core]="koke-time koke-geom koke-color koke-correction koke-anim koke-ir koke-resource koke-timing koke-policy koke-ipc koke-gpu koke-render koke-dbus koke-pipewire koke-ui koke-text"
  [kokewm]="kokewm-core"
  [kokectl]="koke-ipc"
)
# Direct external (non-workspace) dependencies of the product build.
declare -A external=(
  [koke-time]=""
  [koke-geom]="glam thiserror"
  [koke-color]="thiserror"
  [koke-correction]="thiserror"
  [koke-anim]="thiserror"
  [koke-ir]="thiserror"
  [koke-resource]="thiserror"
  [koke-timing]=""
  [koke-policy]="prost thiserror"
  [koke-ipc]="serde serde_json thiserror"
  [koke-gpu]="ash gpu-allocator rustix thiserror tracing"
  [koke-render]="thiserror tracing"
  [koke-dbus]="zbus async-channel async-io rustix thiserror tracing"
  [koke-pipewire]="pipewire libspa thiserror tracing"
  [koke-ui]="taffy thiserror"
  [koke-text]="cosmic-text swash unicode-script unicode-segmentation sha2 thiserror tracing"
  [kokewm-core]="base64 smithay input reis wayland-client wayland-protocols wayland-protocols-plasma wayland-scanner calloop calloop-wayland-source rustix nix drm-ffi thiserror tracing xcursor toml serde serde_json serde_path_to_error garde jsonschema png resvg sha2 unicode-general-category"
  [kokewm]="anyhow tracing tracing-subscriber"
  [kokectl]="anyhow base64 rustix"
)
# Additional direct external dependencies allowed only behind test-support features.
declare -A external_testing=(
  [koke-gpu]="gbm"
  [kokewm-core]="wayland-protocols-wlr wayland-protocols-misc"
)
# L0: pure crates. L1: GPU crates (ash / gpu-allocator allowed from M1a, via koke-gpu).
l0_crates=(koke-time koke-geom koke-color koke-correction koke-anim koke-ir koke-resource koke-timing)
l1_crates=(koke-gpu koke-render)
# Contract crates: the vocabulary shared with other processes (ADR-007, M2 addendum).
contract_crates=(koke-policy koke-ipc)
# The UI crates (ADR-031 decisions 2-5): the tree's layout and its text, pure of the
# compositor's stacks; the GPU's textures of their rasters are the app's (ADR-031 decision 27).
ui_crates=(koke-ui koke-text)
# The binaries, the only crates that may use anyhow.
bin_crates=" kokewm kokectl "
l0_forbidden='^(smithay|wayland-.*|calloop|ash|gpu-allocator|pipewire.*|libspa.*|zbus.*|drm|drm-.*|gbm|input|udev|libseat)$'
l1_forbidden='^(smithay|wayland-.*|calloop|pipewire.*|libspa.*|zbus.*|input|udev|libseat)$'
# Adapters: the crates that talk to an outside service, each through its own IPC crate
# (ADR-007, M3-0 addendum). zbus runs on its own async-io thread, so tokio stays out
# (m3-plan 3 の 17); the GPU stack and kokeWM's crates above L0 stay out, as for L1.
adapter_forbidden='smithay|wayland-.*|calloop|input|udev|libseat|ash|gpu-allocator|gbm|tokio(-.*)?|koke-gpu|koke-render|koke-policy|kokewm-core'
dbus_forbidden="^($adapter_forbidden|pipewire.*|libspa.*)\$"
pipewire_forbidden="^($adapter_forbidden|zbus.*)\$"
# Features the product build must not enable, as "<package> <feature>".
product_forbidden_features=(
  "koke-color testing"
  "koke-dbus testing"
  "koke-pipewire testing"
  "koke-gpu testing" "koke-gpu gpu-tests"
  "koke-render testing" "koke-render gpu-tests" "koke-render s7-hang"
  "kokewm-core testkit" "kokewm-core gpu-tests" "kokewm-core wsi-client"
  "kokewm-core shell-client"
  "kokewm e2e"
)
# ImportAll requires ImportEgl when use_system_lib and backend_egl are both on
# (Smithay src/backend/renderer/mod.rs:706-744); the rest are renderers and backends
# that kokeWM does not use.
smithay_forbidden='^(renderer_gl|renderer_glow|renderer_multi|renderer_pixman|backend_winit|backend_x11|backend_egl|backend_vulkan|use_system_lib|xwayland)$'
# taffy's CSS parsing pulls in cssparser and dtoa-short (MPL-2.0; m3-plan 3 の 44, ADR-007).
taffy_forbidden='^(parse|parse_faster)$'

# Every feature combination the build uses: product (default) and all test features.
feature_modes=("" "--all-features")

members=$(cargo metadata --offline --no-deps --format-version 1 | python3 -c 'import json,sys; print("\n".join(p["name"] for p in json.load(sys.stdin)["packages"]))')

direct_deps() { # crate [cargo tree flags...]
  local crate=$1; shift
  cargo tree --offline -p "$crate" -e normal,build --depth 1 --prefix none --format '{p}' "$@" | awk 'NR > 1 { print $1 }' | sort -u
}

for crate in $members; do
  if [[ ! -v allowed[$crate] ]]; then
    fail "$crate is not in the allowed-edge table"; continue
  fi
  if [[ ! -v external[$crate] ]]; then
    fail "$crate is not in the external-dependency table"; continue
  fi
  for mode in "${feature_modes[@]}"; do
    permitted_external=" ${external[$crate]} "
    [[ -n "$mode" ]] && permitted_external+="${external_testing[$crate]:-} "
    for dep in $(direct_deps "$crate" $mode); do
      if [[ -v allowed[$dep] ]]; then
        [[ " ${allowed[$crate]} " == *" $dep "* ]] || fail "forbidden edge $crate -> $dep"
      elif [[ "$permitted_external" != *" $dep "* ]]; then
        fail "$crate: external dependency $dep is not allowed${mode:+ (with $mode)}"
      fi
      if [[ "$dep" == anyhow && "$bin_crates" != *" $crate "* ]]; then
        fail "$crate is a library and must not depend on anyhow"
      fi
    done
  done
done

check_layer() {
  local pattern=$1; shift
  for crate in "$@"; do
    grep -qx "$crate" <<<"$members" || continue
    for mode in "${feature_modes[@]}"; do
      bad=$(cargo tree --offline -p "$crate" -e normal,build --prefix none --format '{p}' $mode | awk '{print $1}' | sort -u | grep -E "$pattern" || true)
      if [[ -n "$bad" ]]; then
        fail "$crate must not depend on: $(echo $bad)${mode:+ (with $mode)}"
      fi
    done
  done
}
check_layer "$l0_forbidden" "${l0_crates[@]}"
check_layer "$l1_forbidden" "${l1_crates[@]}"
check_layer "$l0_forbidden" "${contract_crates[@]}"
check_layer "$l0_forbidden" "${ui_crates[@]}"
check_layer "$dbus_forbidden" koke-dbus
check_layer "$pipewire_forbidden" koke-pipewire

# Licenses (ADR-007, M3-0 addendum): every package of Cargo.lock (normal, build and dev, for
# every platform), as its manifest says, read offline: cargo metadata reads a registry
# package's from ~/.cargo/registry, a path package's (the copies in third_party/ too) from
# the tree. A member is GPL-3.0-or-later. Any other package needs an SPDX expression (the
# old `/` reads as OR) whose licenses are all in the table, or, when it also names one
# outside it, a recorded choice: one of its own licenses that is in the table, with the
# expression holding on its licenses in the table alone. A license-file alone does not pass.
while IFS= read -r msg; do fail "$msg"; done < <(python3 - <<'EOF'
import json, re, subprocess, tomllib

# What GPL-3.0-or-later can take in (ADR-001 決定 3). Not MPL-2.0: taffy's optional
# `parse` (cssparser, dtoa-short) stays off (m3-plan 3 の 44).
allowed = {
    "MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause",
    "0BSD", "MIT-0", "ISC", "Zlib", "Unicode-3.0", "Unicode-DFS-2016", "CC0-1.0", "Unlicense",
}
chosen = {
    # Apache-2.0 OR BSL-1.0 (garde via compact_str).
    "ryu": "Apache-2.0",
    # Apache-2.0 OR GPL-2.0-only; GPL-2.0-only does not combine with GPL-3.0 (M6's
    # cosmic-text brings it in).
    "self_cell": "Apache-2.0",
    # MIT OR Apache-2.0 OR LGPL-2.1-or-later (getrandom's, on UEFI targets only).
    "r-efi": "MIT",
}

def parse(expression):
    """The SPDX expression as a license (with its exception) or ("AND" | "OR", operands)."""
    tokens = re.findall(r"[()/]|[^\s()/]+", expression)[::-1]
    def keyword(token):
        return token.upper() if token.upper() in ("AND", "OR", "WITH") else None
    def license_id():
        if not tokens or tokens[-1] in ("(", ")", "/") or keyword(tokens[-1]):
            raise ValueError(expression)
        return tokens.pop()
    def term():
        if tokens and tokens[-1] == "(":
            tokens.pop()
            inner = any_of()
            if not tokens or tokens.pop() != ")":
                raise ValueError(expression)
            return inner
        name = license_id()
        if tokens and keyword(tokens[-1]) == "WITH":
            tokens.pop()
            name += " WITH " + license_id()
        return name
    def all_of():
        operands = [term()]
        while tokens and keyword(tokens[-1]) == "AND":
            tokens.pop()
            operands.append(term())
        return operands[0] if len(operands) == 1 else ("AND", operands)
    def any_of():
        operands = [all_of()]
        while tokens and (tokens[-1] == "/" or keyword(tokens[-1]) == "OR"):
            tokens.pop()
            operands.append(all_of())
        return operands[0] if len(operands) == 1 else ("OR", operands)
    tree = any_of()
    if tokens:
        raise ValueError(expression)
    return tree

def licenses(tree):
    if isinstance(tree, str):
        return {tree}
    return set().union(*(licenses(operand) for operand in tree[1]))

def holds(tree, usable):
    if isinstance(tree, str):
        return tree in usable
    test = all if tree[0] == "AND" else any
    return test(holds(operand, usable) for operand in tree[1])

def refusal(package, member):
    expression = package["license"]
    if member:
        return None if expression == "GPL-3.0-or-later" else f"`{expression}`; a member is GPL-3.0-or-later"
    if expression is None:
        return "no SPDX expression (a license-file only)"
    try:
        tree = parse(expression)
    except ValueError:
        return f"`{expression}` is not an SPDX expression"
    names = licenses(tree)
    if names <= allowed:
        return None
    choice = chosen.get(package["name"])
    if choice is None:
        outside = ", ".join(sorted(names - allowed))
        return f"`{expression}`: {outside} is not in the table, and no choice is recorded"
    if choice not in names & allowed or not holds(tree, names & allowed):
        return f"`{expression}`: the recorded choice {choice} is not one of its licenses in the table"
    return None

try:
    metadata = json.loads(subprocess.run(
        ["cargo", "metadata", "--offline", "--all-features", "--format-version", "1"],
        check=True, capture_output=True, text=True,
    ).stdout)
    members = set(metadata["workspace_members"])
    for package in metadata["packages"]:
        why = refusal(package, package["id"] in members)
        if why:
            print(f"license of {package['name']} {package['version']}: {why}")
    listed = {(p["name"], p["version"]) for p in metadata["packages"]}
    with open("Cargo.lock", "rb") as lock:
        for package in tomllib.load(lock)["package"]:
            if (package["name"], package["version"]) not in listed:
                print(f"license of {package['name']} {package['version']}: not read (cargo metadata does not list it)")
except Exception as error:
    print(f"licenses: the check did not run: {error!r}")
EOF
)

# Enabled features per package ("{f}" also shows features enabled by the root package,
# which a forward `-e features` tree does not).
enabled_features() { # cargo tree flags...
  cargo tree --offline -e normal --prefix none --format '{p} [{f}]' "$@" \
    | sed -nE 's/^([^ ]+) v[^ ]+( \([^)]*\))? \[([^]]*)\].*/\1 \3/p' | sort -u
}
product=$(enabled_features -p kokewm)
for entry in "${product_forbidden_features[@]}"; do
  pkg=${entry% *}; feature=${entry#* }
  if grep -qx "$feature" < <(grep -E "^$pkg " <<<"$product" | cut -d' ' -f2- | tr ',' '\n'); then
    fail "product build of kokewm enables $pkg feature $feature"
  fi
done

for mode in "${feature_modes[@]}"; do
  workspace_features=$(enabled_features --workspace $mode)
  smithay_features=$(awk '$1 == "smithay" { print $2 }' <<<"$workspace_features" | tr ',' '\n' | sort -u)
  for feature in $(grep -E "$smithay_forbidden" <<<"$smithay_features" || true); do
    fail "smithay feature $feature is enabled${mode:+ (with $mode)}"
  done
  taffy_features=$(awk '$1 == "taffy" { print $2 }' <<<"$workspace_features" | tr ',' '\n' | sort -u)
  for feature in $(grep -E "$taffy_forbidden" <<<"$taffy_features" || true); do
    fail "taffy feature $feature is enabled${mode:+ (with $mode)}"
  done
  resvg_features=$(awk '$1 == "resvg" && NF > 1 { print $2 }' <<<"$workspace_features")
  if [[ -n "$resvg_features" ]]; then
    fail "resvg has enabled features ($resvg_features)${mode:+ (with $mode)}"
  fi
done

# The font stack under cosmic-text resolves to one version of each package (M6 P0 8.6: swash
# and cosmic-text took two skrifa and read-fonts until the lock pinned skrifa to cosmic-text's;
# two would read the fonts with two parsers and double the build).
while IFS= read -r msg; do fail "$msg"; done < <(python3 - <<'EOF'
import tomllib
with open("Cargo.lock", "rb") as lock:
    packages = tomllib.load(lock).get("package", [])
for name in ("skrifa", "read-fonts", "font-types"):
    versions = sorted({p["version"] for p in packages if p["name"] == name})
    if len(versions) > 1:
        print(f"the font stack takes one version of {name}: Cargo.lock has {', '.join(versions)}")
EOF
)

[[ $status -eq 0 ]] && echo "check-deps: ok"
exit $status
