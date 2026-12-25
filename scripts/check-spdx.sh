#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Fails when a source file has no SPDX-License-Identifier in its first 5 lines and
# REUSE.toml does not cover it, or when a file carries a license its area does not allow
# (ADR-001 decision 1 and its addenda, the 2026-12-10 one for the areas; m3-plan Z10). The
# tag is a comment line of its own with a license expression that is not empty (not one in a
# string or after code), in the file's leading comments: after at most a `#!` line, an XML
# declaration and blank lines, and before the first line that is not a comment of the
# file's kind (Codex's D4-07: not in a multi-line string).
#  - Source files: of the files git tracks or would track (not ignored: the gate runs before
#    `git add`), by name: Rust, C, C#, GLSL, shell, Python, .proto, MSBuild (.csproj,
#    .props, .targets, .slnx), JSON and .conf; and any file that starts with `#!`.
#  - Not checked: third_party/ (vendored trees under their own licenses, ADR-001's M2
#    addendum 3), crates/kokewm-core/protocols/ (upstream's protocol XML as it is),
#    docs/research/evidence/ (the spikes' code, the user's decision of
#    2026-10-09), data/licenses/ (third parties' notices for the package's notices bundle,
#    each under its own license, MIT among them: scripts/license-bundle.sh); outside the MIT areas, prose, configuration (TOML), data and recorded output
#    without a tag of their own need no license (but REUSE.toml must not give them MIT).
#  - REUSE.toml (REUSE 3.3, `version = 1`, required) covers the files of an annotation's
#    `path` globs (`*` within a directory, `**` across them) when the annotation names a
#    license (a string, or a list of one); a source that can carry a comment (all but JSON)
#    only through a glob without `**`, which names it (it carries its own tag otherwise). An
#    annotation without a license or without a path fails, and so does each glob that matches
#    no file. What the check cannot be sure REUSE reads as it does fails too: a glob with
#    `**/` (whether it matches no directory), a list of more than one license, a REUSE.toml
#    below the top and a `.license` file.
#  - The areas (ADR-001's 2026-12-10 addendum): the policy author's side is MIT (MIT_DIRS and
#    MIT_FILES below: the SDK, Wire, the default package, Translate, proto/, the skel, the
#    shader and UI samples, KIR1's op table), every other path GPL-3.0-or-later, a new
#    top-level directory too. In an MIT area each tag in the head is `MIT` or
#    `MIT AND HPND-sell-variant`, no tag line stands below the head, each annotation that
#    covers the file gives one of those, and the last of them (REUSE takes the last) also
#    gives kokeWM's MIT copyright line (SPDX-FileCopyrightText exactly MIT_HOLDER), which
#    every file of the area needs (most carry no line of their own). Outside them a source,
#    or a file with a tag of its own, carries `GPL-3.0-or-later` alone or AND MIT or
#    HPND-sell-variant (code taken under those), in its tags (a source's below its head too)
#    and in the annotations that cover it; any other file there may be covered by an
#    annotation of another license (the fonts' OFL-1.1), but not of one that names MIT (an
#    MIT glob that strays out of the areas). The expressions are compared exactly: no other
#    license joined to them, and no choice of licenses. A tag line below the head is one as
#    in the head (a comment line of its own), not the tag's text in a string.
#  - An MSBuild file in an MIT area (.csproj, .props, .targets) pulls in only files of the
#    MIT areas: the paths of its Compile, EmbeddedResource, None, Content, AdditionalFiles,
#    ProjectReference and Analyzer items (Include and Update, each of a `;` list), its
#    References' HintPath and its Imports without Sdk=, relative to it (`\` read as `/`,
#    symbolic links followed), and through a property (`$(…)`, wherever it stands in the
#    path) only the skel's exact references (POLICY_PATHS). The items of a file an MIT
#    project imports (and of what that imports) resolve against the project's directory, as
#    MSBuild resolves them. The Directory.Build.props and .targets MSBuild imports into an MIT
#    project without its asking (the nearest above it) are read as its imports, and outside
#    the MIT areas hold properties only. A symbolic link in an MIT area fails (an SDK
#    project's globs may follow it). Assembly names (InternalsVisibleTo, a Reference's
#    Include), packages and comments are not paths.
#  - The license texts (ADR-001's 2026-12-10 addendum, items 3 and 5) are there, each with its
#    line: LICENSES/MIT.txt with the copyright line of kokeWM's MIT side, and
#    LICENSES/kokeWM-policy-exception.txt, the additional permission under GPLv3 section 7
#    that kokeWM's GPL-licensed code carries, with its title.
#   scripts/check-spdx.sh [ROOT]     ROOT, the top of a git work tree, defaults to the
#                                    workspace (tests pass their own)
set -euo pipefail
cd "${1:-"$(dirname "$0")/.."}"

python3 - <<'EOF'
import fnmatch, os, pathlib, posixpath, re, subprocess, sys, tomllib
import xml.etree.ElementTree as ElementTree

HEAD_LINES = 5
TAG = b"SPDX-License-Identifier:"
# The tag line (Codex's C4-10): a comment of its own (`//`, `//!`, `///`, `#`, `/*`, `*`,
# `<!--`) whose text is the tag and a license expression that is not empty, then at most the
# comment's end. Not the tag in a string or after code, and not a tag without an expression.
TAG_LINE = re.compile(
    rb"\s*(?://[/!]?|#|/\*+|\*|<!--)\s*" + re.escape(TAG)
    + rb"\s*([(\s]*[A-Za-z0-9][A-Za-z0-9.+:()\s-]*?)\s*(?:\*/|-->)?\s*"
)
SOURCE = re.compile(
    r"\.(rs|c|h|cs|frag|vert|comp|glsl|sh|bash|py|proto|csproj|props|targets|slnx|json|conf)$"
)
OUT_OF_RANGE = (
    "third_party/", "crates/kokewm-core/protocols/", "docs/research/evidence/", "data/licenses/",
)

# The areas (ADR-001's 2026-12-10 addendum). A directory by its prefix, a file by its name.
MIT_DIRS = (
    "policy/Koke.Policy.Sdk/", "policy/Koke.Policy.Wire/", "policy/Koke.Policy.Defaults/",
    "policy/Koke.Policy.Translate/", "proto/", "data/skel/", "policy/samples/",
    "policy/Koke.Policy.Tests/Shaders/Samples/",
)
MIT_FILES = ("crates/koke-ir/data/kir1-ops.txt",)
MIT_EXPRS = {"MIT", "MIT AND HPND-sell-variant"}
MIT_HOLDER = "2026 sim1222"
GPL_EXPRS = {"GPL-3.0-or-later", "GPL-3.0-or-later AND MIT", "GPL-3.0-or-later AND HPND-sell-variant"}
# What an MSBuild file of an MIT area may pull in through a property, as (element, path): the
# skel's references, those kokeWM's compile gives a policy (the SDK and the default package)
# and the translator it runs.
POLICY_PATHS = {
    ("Reference", "$(KokePolicyLibDir)/Koke.Policy.Sdk.dll"),
    ("Reference", "$(KokePolicyLibDir)/Koke.Policy.Defaults.dll"),
    ("Analyzer", "$(KokePolicyLibDir)/Koke.Policy.Translate.dll"),
}
# The license texts (ADR-001's 2026-12-10 addendum, items 3 and 5), each with a line of its own
# it must hold: kokeWM's MIT text with the copyright line of kokeWM's MIT side, and the
# additional permission under GPLv3 section 7 that kokeWM's GPL-licensed code carries.
LICENSE_TEXTS = {
    "LICENSES/MIT.txt": "Copy" "right (c) " + MIT_HOLDER,
    "LICENSES/kokeWM-policy-exception.txt": "Additional permission under GNU GPL version 3 section 7",
}
MSBUILD = re.compile(r"\.(csproj|props|targets)$")
MSBUILD_ITEMS = {
    "Compile", "EmbeddedResource", "None", "Content", "AdditionalFiles", "ProjectReference",
    "Analyzer",
}

def git(*args):
    done = subprocess.run(["git", *args], capture_output=True)
    if done.returncode != 0:
        sys.exit(f"check-spdx: git {' '.join(args)}: {done.stderr.decode().strip()}")
    return done.stdout

failed_paths = set()
reported = set()
def fail(path, why):
    if (path, why) not in reported:
        print(f"check-spdx: {path}: {why}", file=sys.stderr)
    reported.add((path, why))
    failed_paths.add(path)

top = pathlib.Path(git("rev-parse", "--show-toplevel").decode().strip())
if top.resolve() != pathlib.Path.cwd().resolve():
    sys.exit(f"check-spdx: {pathlib.Path.cwd()} is not the top of its git work tree ({top})")
listed = git("ls-files", "-z", "--cached", "--others", "--exclude-standard")
listed = sorted({p for p in listed.decode().split("\0") if p})
files = [p for p in listed if pathlib.Path(p).is_file() and not pathlib.Path(p).is_symlink()]

for path, line in LICENSE_TEXTS.items():
    if path not in files:
        fail(path, "is missing (ADR-001's 2026-12-10 addendum)")
    elif line not in pathlib.Path(path).read_text(errors="replace").splitlines():
        fail(path, f"has no line `{line}`")

def area_is_mit(path):
    return path in MIT_FILES or path.startswith(MIT_DIRS)

for path in listed:
    if area_is_mit(path) and pathlib.Path(path).is_symlink():
        fail(path, "a symbolic link in an MIT area (an SDK project's globs may follow it out "
             "of the areas)")
    name = posixpath.basename(path)
    if not path.startswith(OUT_OF_RANGE) and (
        (name == "REUSE.toml" and path != "REUSE.toml") or name.endswith(".license")
    ):
        fail(path, "a REUSE file check-spdx does not read (it reads the top REUSE.toml and "
             "each file's own tags only)")

def glob_regex(glob):
    """A REUSE.toml path glob as a regular expression (one without `**/`, see below)."""
    out, i = "", 0
    while i < len(glob):
        if glob.startswith("**", i):
            out, i = out + ".*", i + 2
        elif glob[i] == "*":
            out, i = out + "[^/]*", i + 1
        elif glob[i] == "\\" and i + 1 < len(glob):
            out, i = out + re.escape(glob[i + 1]), i + 2
        else:
            out, i = out + re.escape(glob[i]), i + 1
    return re.compile(out + r"\Z")

def strings(value):
    """A REUSE.toml value that is a string or a list of strings, as a list (None if not)."""
    value = [value] if isinstance(value, str) else value
    if isinstance(value, list) and all(isinstance(v, str) for v in value):
        return value
    return None

def license_ids(expression):
    """The license identifiers of an SPDX expression, in capitals and without a final `+`."""
    words = re.findall(r"[A-Za-z0-9.+:-]+", expression)
    return {w.rstrip("+").upper() for w in words} - {"AND", "OR", "WITH"}

# Each annotation that names a license: its globs (text, regex), its expression, and whether
# it gives kokeWM's MIT copyright line, in the file's order (REUSE 3.3 takes the last that
# covers a file). What the check cannot be sure REUSE reads as it does fails: a version other
# than 1, a glob with `**/` (whether it may match no directory), a list of more than one
# license expression (how they combine).
annotations = []
reuse = pathlib.Path("REUSE.toml")
if reuse.is_file():
    try:
        document = tomllib.loads(reuse.read_text())
    except tomllib.TOMLDecodeError as e:
        fail("REUSE.toml", f"cannot be read: {e}")
        document = {}
    version = document.get("version")
    if type(version) is not int or version != 1:
        fail("REUSE.toml", f"has no `version = 1` (REUSE 3.3), found `{version}`")
    for annotation in document.get("annotations", []):
        paths = strings(annotation.get("path", []))
        if paths is None:
            fail("REUSE.toml", "an annotation's path is not a string or a list of strings")
            continue
        if not paths:
            fail("REUSE.toml", "an annotation names no path")
        globs = []
        for text in paths:
            if "**/" in text:
                fail("REUSE.toml", f"the glob `{text}` has `**/`, which check-spdx does not "
                     "read (end the glob in `**` or name the files)")
                continue
            glob = glob_regex(text)
            if not any(glob.match(f) for f in files):
                fail("REUSE.toml", f"the glob `{text}` covers no file")
            globs.append((text, glob))
        expressions = strings(annotation.get("SPDX-License-Identifier"))
        if not expressions or not "".join(expressions).strip():
            fail("REUSE.toml", f"the annotation of {paths} names no license")
            continue
        if len(expressions) > 1:
            fail("REUSE.toml", f"the annotation of {paths} names a list of license "
                 "expressions, which check-spdx does not combine (write one expression)")
            continue
        holders = strings(annotation.get("SPDX-FileCopyrightText", [])) or []
        gives_mit_holder = any(" ".join(h.split()) == MIT_HOLDER for h in holders)
        annotations.append((globs, " ".join(expressions[0].split()), gives_mit_holder))

def covering(path):
    """The annotations that cover `path`, each with whether only `**` globs of it match."""
    out = []
    for globs, expression, holder in annotations:
        matched = [text for text, glob in globs if glob.match(path)]
        if matched:
            out.append((expression, holder, all("**" in text for text in matched)))
    return out

def is_source(path):
    if SOURCE.search(path):
        return True
    with open(path, "rb") as f:
        return f.read(2) == b"#!"

# The comments a file's head may hold, by its kind: line comments, and block comments with
# their ends. A file of another kind (a script without an extension's name) is a shell's.
SLASH = ((b"//",), ((b"/*", b"*/"),))
HASH = ((b"#",), ())
XML = ((), ((b"<!--", b"-->"),))
COMMENTS = {
    "rs": SLASH, "c": SLASH, "h": SLASH, "cs": SLASH, "frag": SLASH, "vert": SLASH,
    "comp": SLASH, "glsl": SLASH, "proto": SLASH, "json": SLASH,
    "sh": HASH, "bash": HASH, "py": HASH, "conf": HASH,
    "csproj": XML, "props": XML, "targets": XML, "slnx": XML,
}

def tags(path):
    """The tag lines among the file's leading comments, in its first lines: (the line's
    index, its license expression with blanks made single spaces)."""
    lines, blocks = COMMENTS.get(pathlib.Path(path).suffix[1:], HASH)
    with open(path, "rb") as f:
        head = [f.readline() for _ in range(HEAD_LINES)]
    found = []
    end = None  # the end of the block comment the line is in
    for n, line in enumerate(head):
        tag = TAG_LINE.fullmatch(line)
        if tag:
            found.append((n, " ".join(tag.group(1).decode("ascii").split())))
        text = line.strip()
        if end is not None:
            if end in text:
                if text.split(end, 1)[1].strip():
                    break  # code after the comment's end
                end = None
        elif n == 0 and text.startswith(b"#!") and not text.startswith(b"#!["):
            pass
        elif n == 0 and text.startswith(b"<?xml") and blocks == XML[1]:
            pass
        elif not text or (lines and text.startswith(lines)):
            pass
        else:
            block = next(((s, e) for s, e in blocks if text.startswith(s)), None)
            if block is None:
                break
            rest = text[len(block[0]):]
            if block[1] not in rest:
                end = block[1]
            elif rest.split(block[1], 1)[1].strip():
                break
    return found

for path in files:
    if path.startswith(OUT_OF_RANGE) or not is_source(path) or tags(path):
        continue
    covered = [doubled for _, _, doubled in covering(path)]
    if not covered:
        fail(path, f"no SPDX-License-Identifier in its first {HEAD_LINES} lines, "
             "and REUSE.toml does not cover it")
    elif all(covered) and not path.endswith(".json"):
        fail(path, f"no SPDX-License-Identifier in its first {HEAD_LINES} lines, and REUSE.toml "
             "covers it only through a `**` glob (a file that can carry a comment carries its "
             "tag, or a glob names it)")

def tags_below_head(path, head_tags):
    """The license expressions of the file's tag lines (TAG_LINE: a comment line of its own,
    not the tag's text in a string) other than its head's."""
    named = {n for n, _ in head_tags}
    found = []
    with open(path, "rb") as f:
        for n, line in enumerate(f):
            tag = TAG_LINE.fullmatch(line)
            if tag and n not in named:
                found.append(" ".join(tag.group(1).decode("ascii").split()))
    return found

def check_area(path):
    own = [expression for _, expression in tags(path)]
    annotated = covering(path)
    if area_is_mit(path):
        for expression in own:
            if expression not in MIT_EXPRS:
                return fail(path, "in an MIT area the license is one of "
                            f"{', '.join(sorted(MIT_EXPRS))}, found `{expression}` "
                            "(ADR-001's 2026-12-10 addendum)")
        if tags_below_head(path, tags(path)):
            return fail(path, "a license tag below its head")
        for expression, _, _ in annotated:
            if expression not in MIT_EXPRS:
                return fail(path, f"REUSE.toml's annotation `{expression}` covers it, "
                            "which its area does not allow")
        if not any(holder for _, holder, _ in annotated):
            return fail(path, "in an MIT area, no REUSE.toml annotation gives it MIT and "
                        f"kokeWM's copyright line (`{MIT_HOLDER}`)")
        if not annotated[-1][1]:
            return fail(path, "in an MIT area, the last REUSE.toml annotation that covers it "
                        f"(REUSE 3.3 takes the last) does not give kokeWM's copyright line "
                        f"(`{MIT_HOLDER}`)")
    elif own or is_source(path):
        for expression in own:
            if expression not in GPL_EXPRS:
                return fail(path, "outside the MIT areas the license is GPL-3.0-or-later "
                            f"(alone or AND MIT or HPND-sell-variant), found `{expression}`")
        if is_source(path):
            for expression in tags_below_head(path, tags(path)):
                if expression not in GPL_EXPRS:
                    return fail(path, f"a license tag below its head, `{expression}`, which "
                                "its area does not allow (outside the MIT areas)")
        for expression, _, _ in annotated:
            if expression not in GPL_EXPRS:
                return fail(path, f"REUSE.toml's annotation `{expression}` covers it, "
                            "which its area does not allow")
    else:
        for expression, _, _ in annotated:
            if "MIT" in license_ids(expression) and expression not in GPL_EXPRS:
                return fail(path, f"REUSE.toml's annotation `{expression}` covers it, "
                            "outside the MIT areas")

for path in files:
    if not path.startswith(OUT_OF_RANGE) and path not in failed_paths:
        check_area(path)

def msbuild_paths(root):
    """The (element, path) pairs an MSBuild project pulls files in by."""
    for element in root.iter():
        name = element.tag.rsplit("}", 1)[-1] if isinstance(element.tag, str) else None
        values = []
        if name in MSBUILD_ITEMS:
            values = [element.get("Include"), element.get("Update")]
        elif name == "Reference":
            values = [element.get("HintPath")] + [
                child.text for child in element if child.tag.rsplit("}", 1)[-1] == "HintPath"
            ]
        elif name == "Import" and element.get("Sdk") is None:
            values = [element.get("Project")]
        for value in values:
            for item in (value or "").split(";"):
                if item.strip():
                    yield name, item.strip()

TOP = os.path.realpath(".")

def resolve(base, item):
    """An MSBuild path relative to the directory `base`, with `\\` read as `/` and its
    symbolic links followed (the path that a glob in it stands for), relative to the top."""
    joined = posixpath.normpath(posixpath.join(base, item.replace("\\", "/")))
    return posixpath.normpath(os.path.relpath(os.path.realpath(joined), TOP))

def msbuild_root(path):
    try:
        return ElementTree.parse(path).getroot()
    except (ElementTree.ParseError, OSError) as e:
        fail(path, f"cannot be read as MSBuild's XML ({e})")
        return None

def check_msbuild(path):
    """The paths of an MSBuild file of an MIT area, relative to it."""
    root = msbuild_root(path)
    if root is None:
        return
    base = posixpath.dirname(path)
    for name, item in msbuild_paths(root):
        if "$(" in item:
            if (name, item.replace("\\", "/")) not in POLICY_PATHS:
                allowed = ", ".join(f"`<{n}>` {p}" for n, p in sorted(POLICY_PATHS))
                return fail(path, f"`<{name}>` pulls in `{item}`, outside the MIT areas (through "
                            f"a property only {allowed})")
            continue
        resolved = resolve(base, item)
        if not area_is_mit(resolved):
            return fail(path, f"`<{name}>` pulls in `{item}` ({resolved}), outside the MIT areas")

def implicit_imports(project):
    """The Directory.Build.props and Directory.Build.targets MSBuild imports into `project`
    without its asking: the nearest of each in its directory or above."""
    found = []
    for name in ("Directory.Build.props", "Directory.Build.targets"):
        directory = posixpath.dirname(project)
        while True:
            candidate = posixpath.join(directory, name)
            if candidate in files:
                found.append(candidate)
                break
            if not directory:
                break
            directory = posixpath.dirname(directory)
    return found

def holds_properties_only(path):
    """Fails `path`, outside the MIT areas and imported into an MIT project without its
    asking, unless it holds properties only."""
    root = msbuild_root(path)
    for element in root if root is not None else []:
        kind = element.tag.rsplit("}", 1)[-1] if isinstance(element.tag, str) else None
        if kind is not None and kind != "PropertyGroup":
            return fail(path, "MSBuild imports it into an MIT project without its asking; "
                        f"outside the MIT areas it holds properties only, found `<{kind}>`")

def check_project(project):
    """What an MIT project pulls in through the files it imports (its own Imports and the
    implicit ones, and theirs): their items resolve against the project's directory, their
    Imports against their own. (An Import out of the areas fails as a path of its file.)"""
    seen, queue = set(), [project] + implicit_imports(project)
    while queue:
        current = queue.pop(0)
        if current in seen:
            continue
        seen.add(current)
        if not area_is_mit(current):
            holds_properties_only(current)
            continue
        root = msbuild_root(current)
        if root is None:
            continue
        for name, item in msbuild_paths(root):
            if "$(" in item:
                continue
            if name == "Import":
                target = resolve(posixpath.dirname(current), item)
                matches = [f for f in files if fnmatch.fnmatchcase(f, target)]
                queue += [m for m in matches if area_is_mit(m) and MSBUILD.search(m)]
            elif current != project:
                resolved = resolve(posixpath.dirname(project), item)
                if not area_is_mit(resolved):
                    return fail(project, f"`<{name}>` of its import `{current}` pulls in "
                                f"`{item}` ({resolved}), outside the MIT areas")

for path in files:
    if area_is_mit(path) and MSBUILD.search(path) and path not in failed_paths:
        check_msbuild(path)
for path in files:
    if area_is_mit(path) and path.endswith(".csproj") and path not in failed_paths:
        check_project(path)

if failed_paths:
    sys.exit("check-spdx: a file without its license, or with one its area does not allow "
             "(see the header)")
print("check-spdx: ok")
EOF
