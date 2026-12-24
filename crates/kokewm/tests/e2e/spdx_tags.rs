// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/check-spdx.sh` on trees of its own, each a git repository: it fails on a source
//! file that git tracks, or would (not ignored), without an `SPDX-License-Identifier` in its
//! first lines, unless `REUSE.toml` covers it (a file that can carry a comment only by a glob
//! without `**`); on a `REUSE.toml` annotation that names no license or no path, or with a
//! glob that covers no file; and on a license that the file's area does not allow
//! (ADR-001's 2026-12-10 addendum): the policy author's side (the SDK, Wire, the default
//! package, Translate, the contract's `proto/`, the skel, the shader and UI samples, KIR1's
//! op table) is MIT, every other path GPL-3.0-or-later, each held by the tags in its head,
//! the annotations that cover it and, in the MIT areas, the MSBuild items that pull files
//! in. It passes the vendored trees, upstream's protocol XML under
//! `crates/kokewm-core/protocols/`, the spikes' code under `docs/research/evidence/`, the
//! copies of third parties' notices under `data/licenses/` (each under its own license, MIT
//! too), ignored files, and prose, configuration and data outside the MIT areas unless
//! `REUSE.toml` gives them MIT (ADR-001's addenda, m3-plan Z10). It requires the license
//! texts under `LICENSES/` (chapter 151's U1210#5 and #12), which every tree here holds.
//! Chapter 151's U1210#4, #6–#8: it follows what an MIT project imports (its items resolve
//! against the project's directory, the implicit `Directory.Build.props` holds properties
//! only outside the MIT areas, symbolic links fail in the MIT areas and are followed in
//! paths, only the skel's exact references pass through a property), takes the copyright
//! line from the last annotation, reads tag lines below the head in both areas, and refuses
//! what it cannot be sure REUSE reads as it does (no `version = 1`, `**/`, a list of
//! licenses, a nested `REUSE.toml`, a `.license` file).
//!
//! The workspace's own `REUSE.toml` is read here too, for what the script does not hold: the
//! annotation that applies to a file (REUSE 3.3: the last one that matches it) names the
//! holders and the license of the files whose notices differ from their directory's, and the
//! precedence of the one whose own notice joins them (ADR-001's addendum of 2026-12-11); and
//! its globs use `**` only in the forms whose reading is settled.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::artifacts::Artifacts;

const SCRIPT: &str = "scripts/check-spdx.sh";
/// The tag, put together at run time: the reuse tool reads every line of this file.
fn tag() -> String {
    tag_of("GPL-3.0-or-later")
}

/// The tag of the license expression `expr`, put together at run time as [`tag`] is.
fn tag_of(expr: &str) -> String {
    format!("SPDX-License-{}: {expr}", "Identifier")
}

/// The copyright line of kokeWM's MIT side, put together at run time as [`tag`] is.
fn holder() -> String {
    format!("SPDX-File{}: 2026 sim1222", "CopyrightText")
}

/// The additional permission under GPLv3 section 7 that kokeWM's GPL-licensed code carries
/// (ADR-001's 2026-12-10 addendum, item 5).
const PERMISSION: &str = "LICENSES/kokeWM-policy-exception.txt";

/// The first line of [`PERMISSION`].
const PERMISSION_TITLE: &str = "Additional permission under GNU GPL version 3 section 7";

/// The copyright line of `LICENSES/MIT.txt`, put together at run time as [`tag`] is.
fn mit_copyright(holder: &str) -> String {
    format!("Copy{}ght (c) {holder}", "ri")
}

/// The license texts every tree of the check holds (it requires them): kokeWM's MIT text
/// with the copyright line of kokeWM's MIT side, and [`PERMISSION`].
fn license_texts() -> [(&'static str, String); 2] {
    [
        (
            "LICENSES/MIT.txt",
            format!("MIT License\n\n{}\n", mit_copyright("2026 sim1222")),
        ),
        (PERMISSION, format!("{PERMISSION_TITLE}\n")),
    ]
}

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(root: &Path) -> Output {
    Command::new(workspace().join(SCRIPT))
        .arg(root)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {SCRIPT}: {e}"))
}

/// A git repository of [`license_texts`] and `files` (path, contents) in the test's
/// artifacts; nothing is added to its index (the check reads what git would track too).
fn tree(artifacts: &Artifacts, files: &[(&str, String)]) -> PathBuf {
    let root = artifacts.path("tree");
    for (path, contents) in license_texts().into_iter().chain(files.iter().cloned()) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
    }
    let out = Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .args(["init", "-q"])
        .current_dir(&root)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git init: {out:?}");
    root
}

/// The path of each finding the script reports.
fn findings(out: &Output) -> Vec<String> {
    let mut found: Vec<String> = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter_map(|l| l.strip_prefix("check-spdx: "))
        .filter_map(|l| l.split_once(": ").map(|(path, _)| path.to_owned()))
        .collect();
    found.sort();
    found
}

/// Findings the script is expected to report, each a path and a part of the reason it gives
/// for it (`check-spdx: PATH: WHY`).
type Expected<'a> = &'a [(&'a str, &'a str)];

/// Asserts the script failed with exactly the `expected` findings, so that a file failing for
/// another reason does not pass.
fn assert_findings(out: &Output, expected: Expected) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    if let Err(wrong) = compare_findings(out, expected) {
        panic!("{wrong}");
    }
}

/// Whether the script's findings are exactly `expected` (as [`assert_findings`] reads them):
/// with none expected, whether it passed.
fn compare_findings(out: &Output, expected: Expected) -> Result<(), String> {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let code = if expected.is_empty() { 0 } else { 1 };
    if out.status.code() != Some(code) {
        return Err(format!(
            "exit {:?}, not {code}:\n{stderr}",
            out.status.code()
        ));
    }
    let mut left: Vec<(String, String)> = stderr
        .lines()
        .filter_map(|l| l.strip_prefix("check-spdx: "))
        .filter_map(|l| l.split_once(": "))
        .map(|(path, why)| (path.to_owned(), why.to_owned()))
        .collect();
    for (path, why) in expected {
        let Some(at) = left.iter().position(|(p, w)| p == path && w.contains(why)) else {
            return Err(format!("no finding `{path}` with `{why}`:\n{stderr}"));
        };
        left.remove(at);
    }
    if !left.is_empty() {
        return Err(format!("findings not expected: {left:?}\n{stderr}"));
    }
    Ok(())
}

/// The red test of the check: a sample source file without a tag fails it, whatever its
/// kind (code, a script without a name's extension, MSBuild, JSON), and so does a tag below
/// the head of the file.
#[test]
fn the_check_fails_on_an_untagged_source_file() {
    let artifacts = Artifacts::new("check_spdx_fails");
    let tag = tag();
    let root = tree(
        &artifacts,
        &[
            (
                "crates/a/src/lib.rs",
                format!("// {tag}\npub fn f() {{}}\n"),
            ),
            ("crates/a/src/untagged.rs", "pub fn g() {}\n".to_owned()),
            (
                "crates/a/src/late.rs",
                format!("//! A module.\n//!\n//! More.\n//!\n//! Still more.\n// {tag}\n"),
            ),
            ("scripts/run", "#!/bin/sh\necho run\n".to_owned()),
            ("scripts/ok.sh", format!("#!/bin/sh\n# {tag}\necho ok\n")),
            ("policy/A/A.cs", "namespace A;\n".to_owned()),
            ("policy/A/A.csproj", "<Project>\n</Project>\n".to_owned()),
            ("proto/v1/conformance/case.json", "{}\n".to_owned()),
            ("crates/b/shaders/x.frag", "#version 450\n".to_owned()),
        ],
    );

    let out = run(&root);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        findings(&out),
        [
            "crates/a/src/late.rs",
            "crates/a/src/untagged.rs",
            "crates/b/shaders/x.frag",
            "policy/A/A.cs",
            "policy/A/A.csproj",
            "proto/v1/conformance/case.json",
            "scripts/run",
        ],
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Codex's C4-10: the tag is a line of its own, a comment of the file's kind whose text is
/// the tag and a license expression that is not empty. A tag with nothing after it (or
/// only blanks, or only the comment's end) fails, and so does the tag inside a string or
/// after code; the forms the workspace uses pass (`//`, `//!`, `#`, `/* */`, `<!-- -->`, an
/// expression of two licenses). Codex's D4-07: the tag is in the file's leading comments,
/// after at most a `#!` line, an XML declaration and blank lines; one below the first line
/// that is not a comment of the file's kind (a multi-line string, a Rust attribute, a GLSL
/// directive, code after a block comment's end) fails.
#[test]
fn the_check_takes_only_a_tag_line_with_an_expression() {
    let artifacts = Artifacts::new("check_spdx_tag_line");
    let name = format!("SPDX-License-{}:", "Identifier");
    let root = tree(
        &artifacts,
        &[
            ("src/empty.rs", format!("// {name}\npub fn f() {{}}\n")),
            ("src/blank.rs", format!("// {name}   \npub fn f() {{}}\n")),
            (
                "src/in_a_string.rs",
                format!("const TAG: &str = \"{name} GPL-3.0-or-later\";\n"),
            ),
            (
                "src/after_code.rs",
                format!("pub fn f() {{}} // {name} GPL-3.0-or-later\n"),
            ),
            (
                "policy/Empty.csproj",
                format!("<!-- {name} -->\n<Project />\n"),
            ),
            ("scripts/empty.sh", format!("#!/bin/sh\n# {name}\n")),
            ("src/line.rs", format!("// {name} GPL-3.0-or-later\n")),
            ("src/inner.rs", format!("//! {name} GPL-3.0-or-later\n")),
            (
                "src/two.rs",
                format!("// {name} GPL-3.0-or-later AND MIT\n"),
            ),
            ("src/block.c", format!("/* {name} GPL-3.0-or-later */\n")),
            (
                "policy/Ok.csproj",
                format!("<!-- {name} GPL-3.0-or-later -->\n<Project />\n"),
            ),
            (
                "scripts/ok.sh",
                format!("#!/bin/sh\n# {name} GPL-3.0-or-later\n"),
            ),
            (
                "src/raw_string.rs",
                format!("const HEAD: &str = r\"\n// {name} GPL-3.0-or-later\n\";\n"),
            ),
            (
                "scripts/triple.py",
                format!("#!/usr/bin/env python3\n\"\"\"\n# {name} GPL-3.0-or-later\n\"\"\"\n"),
            ),
            (
                "src/after_attribute.rs",
                format!("#![allow(dead_code)]\n// {name} GPL-3.0-or-later\n"),
            ),
            (
                "src/after_directive.frag",
                format!("#version 450\n// {name} GPL-3.0-or-later\n"),
            ),
            (
                "src/after_doc.rs",
                format!("//! A module.\n//!\n// {name} GPL-3.0-or-later\n"),
            ),
            (
                "src/multi.c",
                format!("/*\n * {name} GPL-3.0-or-later\n */\n"),
            ),
            (
                "policy/Declared.csproj",
                format!(
                    "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- {name} GPL-3.0-or-later -->\n<Project />\n"
                ),
            ),
            (
                "scripts/spaced.sh",
                format!("#!/bin/sh\n\n# {name} GPL-3.0-or-later\n"),
            ),
            (
                "src/after_block.rs",
                format!(
                    "/* A module. */ const HEAD: &str = r\"\n// {name} GPL-3.0-or-later\n\";\n"
                ),
            ),
            (
                "src/after_block_end.c",
                format!("/*\n * A file.\n */ const char *head = R\"(\n// {name} MIT\n)\";\n"),
            ),
        ],
    );

    let out = run(&root);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        findings(&out),
        [
            "policy/Empty.csproj",
            "scripts/empty.sh",
            "scripts/triple.py",
            "src/after_attribute.rs",
            "src/after_block.rs",
            "src/after_block_end.c",
            "src/after_code.rs",
            "src/after_directive.frag",
            "src/blank.rs",
            "src/empty.rs",
            "src/in_a_string.rs",
            "src/raw_string.rs",
        ],
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// What `REUSE.toml` covers passes without a tag (JSON, which has no comments, and
/// generated code, which the gates compare with a fresh generation and the annotation names
/// file by file), and so does what the check does not look at: the vendored trees, upstream's
/// protocol XML, the spikes' code, the third parties' notices the package installs (`data/licenses/`, MIT
/// among them), prose, configuration, data, and what git ignores.
#[test]
fn the_check_passes_what_reuse_toml_covers_and_what_is_out_of_its_range() {
    let artifacts = Artifacts::new("check_spdx_passes");
    let tag = tag();
    let reuse = format!(
        "# {tag}\nversion = 1\n\n[[annotations]]\npath = [\"policy/global.json\", \
         \"policy/*/packages.lock.json\"]\nSPDX-License-Identifier = \"GPL-3.0-or-later\"\n\n\
         [[annotations]]\npath = \"proto/v1/conformance/*.json\"\n\
         SPDX-FileCopyrightText = \"2026 sim1222\"\nSPDX-License-Identifier = \"MIT\"\n\n\
         [[annotations]]\npath = \"crates/p/src/wire/v1/gen.rs\"\n\
         SPDX-License-Identifier = \"GPL-3.0-or-later\"\n\n\
         [[annotations]]\npath = \"crates/kokewm-core/protocols/p-v1.xml\"\n\
         SPDX-FileCopyrightText = \"2018 A Holder\"\nSPDX-License-Identifier = \"MIT\"\n\n\
         [[annotations]]\npath = \"data/licenses/kokewm/wlroots.txt\"\n\
         SPDX-FileCopyrightText = \"2017 A Holder\"\nSPDX-License-Identifier = \"MIT\"\n"
    );
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse),
            (".gitignore", "/target\n".to_owned()),
            ("policy/global.json", "{}\n".to_owned()),
            ("policy/A/packages.lock.json", "{}\n".to_owned()),
            ("policy/B/packages.lock.json", "{}\n".to_owned()),
            ("proto/v1/conformance/case.json", "{}\n".to_owned()),
            ("crates/p/src/wire/v1/gen.rs", "pub struct M;\n".to_owned()),
            ("crates/p/src/lib.rs", format!("// {tag}\nmod wire;\n")),
            (
                "crates/p/Policy.csproj",
                format!("<!-- {tag} -->\n<Project />\n"),
            ),
            (
                "scripts/run.sh",
                format!("#!/usr/bin/env bash\n# {tag}\necho\n"),
            ),
            (
                "third_party/vendored/src/lib.rs",
                "pub fn v() {}\n".to_owned(),
            ),
            (
                "crates/kokewm-core/protocols/p-v1.xml",
                "<protocol name=\"p_v1\"/>\n".to_owned(),
            ),
            (
                "docs/research/evidence/spike/src/main.rs",
                "fn main() {}\n".to_owned(),
            ),
            (
                "data/licenses/kokewm/wlroots.txt",
                "Copyright (c) 2017 A Holder\n".to_owned(),
            ),
            (
                "data/licenses/crates/bare-1.0.0/LICENSE-MIT.txt",
                "MIT License\n".to_owned(),
            ),
            ("docs/notes.md", "# Notes\n".to_owned()),
            ("Cargo.toml", "[workspace]\n".to_owned()),
            ("crates/p/tests/fixtures/edid.bin", "\u{0}\u{1}".to_owned()),
            (
                "target/debug/build/out.rs",
                "pub fn built() {}\n".to_owned(),
            ),
        ],
    );

    let out = run(&root);

    assert!(out.status.success(), "{out:?}");
    assert!(findings(&out).is_empty(), "{out:?}");
}

/// A `REUSE.toml` annotation that names no license covers nothing (its files fail), one
/// whose paths match no file fails itself (it outlived the files it was written for), and so
/// does one that names no path.
#[test]
fn the_check_fails_on_a_stale_or_licenseless_reuse_toml() {
    let artifacts = Artifacts::new("check_spdx_reuse_toml");
    let reuse = "version = 1\n\n[[annotations]]\npath = \"proto/*.json\"\n\n\
                 [[annotations]]\npath = \"policy/gone.json\"\n\
                 SPDX-License-Identifier = \"GPL-3.0-or-later\"\n\n\
                 [[annotations]]\nSPDX-License-Identifier = \"GPL-3.0-or-later\"\n";
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse.to_owned()),
            ("proto/case.json", "{}\n".to_owned()),
        ],
    );

    let out = run(&root);

    assert_findings(
        &out,
        &[
            ("REUSE.toml", "names no license"),
            ("REUSE.toml", "the glob `policy/gone.json` covers no file"),
            ("REUSE.toml", "names no path"),
            ("proto/case.json", "REUSE.toml does not cover it"),
        ],
    );
}

/// ADR-001's 2026-12-10 addendum: the policy author's side (the SDK, Wire, the default
/// package, Translate, `proto/`, the skel, the shader and UI samples, and KIR1's op table by
/// its exact name) is MIT, every other path GPL-3.0-or-later, a new top-level directory too.
/// Each tag in a file's head and each `REUSE.toml` annotation that covers it must be one of
/// its area's expressions exactly: no other license joined to it and no choice of licenses.
/// In an MIT area a tag below the head fails too (the first tag is not the only one read),
/// and an untagged source that can carry a comment is not covered by a `**` glob. Untagged
/// files that are not sources (fonts, their license, configuration) are held only where
/// their area is MIT.
#[test]
fn the_check_holds_each_area_to_its_license() {
    let artifacts = Artifacts::new("check_spdx_areas");
    let (gpl, mit, holder) = (tag(), tag_of("MIT"), holder());
    let reuse = format!(
        "# {gpl}\nversion = 1\n\n[[annotations]]\npath = [\"policy/Koke.Policy.Sdk/**\", \
         \"policy/Koke.Policy.Defaults/**\", \"proto/**\", \"data/skel/**\", \
         \"policy/samples/**\", \"policy/Koke.Policy.Tests/Shaders/Samples/**\", \
         \"crates/koke-ir/data/kir1-ops.txt\"]\nSPDX-FileCopyrightText = \"2026 sim1222\"\n\
         SPDX-License-Identifier = \"MIT\"\n\n\
         [[annotations]]\npath = \"policy/Koke.Policy.Host/packages.lock.json\"\n\
         SPDX-License-Identifier = \"GPL-3.0-or-later\"\n\n\
         [[annotations]]\npath = \"proto/v1/*.json\"\n\
         SPDX-License-Identifier = \"GPL-3.0-or-later\"\n\n\
         [[annotations]]\npath = \"crates/a/tests/fonts/*\"\n\
         SPDX-License-Identifier = \"OFL-1.1\"\n"
    );
    let sdk = "policy/Koke.Policy.Sdk";
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse),
            // Pass.
            (
                &format!("{sdk}/Ok.cs"),
                format!("// {mit}\nnamespace Koke;\n"),
            ),
            (
                "policy/Koke.Policy.Defaults/Port.cs",
                format!(
                    "// {}\nnamespace Koke;\n",
                    tag_of("MIT AND HPND-sell-variant")
                ),
            ),
            (&format!("{sdk}/packages.lock.json"), "{}\n".to_owned()),
            (
                "policy/Koke.Policy.Host/packages.lock.json",
                "{}\n".to_owned(),
            ),
            (
                "policy/samples/ui/Ui.cs",
                format!("// {mit}\n// {holder}\nnamespace Ui;\n"),
            ),
            (
                "policy/Koke.Policy.Tests/Shaders/Samples/s.frag",
                format!("// {mit}\n// {holder}\n#version 450\n"),
            ),
            ("data/skel/config.toml", "[effects]\n".to_owned()),
            ("data/x.conf", format!("# {gpl}\n[preferred]\n")),
            (
                "crates/a/src/port.rs",
                format!(
                    "// {}\npub fn f() {{}}\n",
                    tag_of("GPL-3.0-or-later AND MIT")
                ),
            ),
            (
                "crates/a/src/hpnd.rs",
                format!(
                    "// {}\npub fn g() {{}}\n",
                    tag_of("GPL-3.0-or-later AND HPND-sell-variant")
                ),
            ),
            ("crates/a/tests/fonts/f.ttf", "\u{0}\u{1}".to_owned()),
            (
                "crates/a/tests/fonts/OFL.txt",
                "Open Font License\n".to_owned(),
            ),
            (
                "crates/koke-ir/data/kir1-ops.txt",
                format!("# {mit}\nadd f32 1\n"),
            ),
            ("docs/x.md", format!("<!-- {gpl} -->\n# X\n")),
            ("Cargo.toml", "[workspace]\n".to_owned()),
            // Fail.
            (&format!("{sdk}/Gpl.cs"), format!("// {gpl}\n")),
            (
                "policy/Koke.Policy.Defaults/Both.cs",
                format!("// {}\n", tag_of("GPL-3.0-or-later AND MIT")),
            ),
            (
                &format!("{sdk}/Cc.cs"),
                format!("// {}\n", tag_of("MIT AND CC-BY-SA-4.0")),
            ),
            (
                &format!("{sdk}/Second.cs"),
                format!("// {mit}\n// {gpl}\nnamespace Koke;\n"),
            ),
            (
                &format!("{sdk}/Late.cs"),
                format!("// {mit}\nnamespace Koke;\n\n\n\n\n\n// {gpl}\n"),
            ),
            (
                &format!("{sdk}/Untagged.cs"),
                "namespace Koke;\n".to_owned(),
            ),
            ("proto/v1/case.json", "{}\n".to_owned()),
            ("crates/a/src/lib.rs", format!("// {mit}\n")),
            (
                "crates/a/src/dual.rs",
                format!("// {}\n", tag_of("GPL-3.0-or-later OR MIT")),
            ),
            ("scripts/x.sh", format!("#!/bin/sh\n# {mit}\n")),
            ("policy/Koke.Policy.Host/Host.cs", format!("// {mit}\n")),
            ("crates/koke-ir/data/other.txt", format!("# {mit}\n")),
            (
                "crates/koke-ir/data/kir1-ops.txt.orig",
                format!("# {mit}\n"),
            ),
            ("sdk/x.cs", format!("// {mit}\n")),
        ],
    );

    let out = run(&root);

    let (outside, in_mit) = (
        "outside the MIT areas the license is GPL-3.0-or-later",
        "in an MIT area the license is one of",
    );
    assert_findings(
        &out,
        &[
            ("crates/a/src/dual.rs", outside),
            ("crates/a/src/lib.rs", outside),
            ("crates/koke-ir/data/kir1-ops.txt.orig", outside),
            ("crates/koke-ir/data/other.txt", outside),
            ("policy/Koke.Policy.Defaults/Both.cs", in_mit),
            ("policy/Koke.Policy.Host/Host.cs", outside),
            (
                "policy/Koke.Policy.Sdk/Cc.cs",
                "found `MIT AND CC-BY-SA-4.0`",
            ),
            ("policy/Koke.Policy.Sdk/Gpl.cs", in_mit),
            (
                "policy/Koke.Policy.Sdk/Late.cs",
                "a license tag below its head",
            ),
            (
                "policy/Koke.Policy.Sdk/Second.cs",
                "found `GPL-3.0-or-later`",
            ),
            (
                "policy/Koke.Policy.Sdk/Untagged.cs",
                "only through a `**` glob",
            ),
            (
                "proto/v1/case.json",
                "annotation `GPL-3.0-or-later` covers it",
            ),
            ("scripts/x.sh", outside),
            ("sdk/x.cs", outside),
        ],
    );
}

/// `REUSE.toml` is held to the areas too: each glob of an annotation must cover a file (not
/// only one of its globs), an annotation over a source or a tagged file outside the MIT areas
/// must give GPL, one over any other file there must not give MIT (prose, a man page: an MIT
/// glob that strays out of the areas), and every file of an MIT area, tagged or not, needs an
/// annotation that gives it MIT and the copyright line of kokeWM's MIT side, that line and
/// not another holder's.
#[test]
fn the_check_holds_reuse_toml_to_the_areas() {
    let artifacts = Artifacts::new("check_spdx_reuse_areas");
    let mit = tag_of("MIT");
    let reuse = "version = 1\n\n[[annotations]]\npath = [\"policy/Koke.Policy.Sdk/**\", \
                 \"policy/Koke.Policy.Gone/**\"]\nSPDX-FileCopyrightText = \"2026 sim1222\"\n\
                 SPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = \"proto/**\"\nSPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = \"crates/a/src/y.rs\"\n\
                 SPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = [\"docs/x.md\", \"data/man/x.1\"]\n\
                 SPDX-FileCopyrightText = \"2026 sim1222\"\nSPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = \"policy/Koke.Policy.Wire/**\"\n\
                 SPDX-FileCopyrightText = \"2024 Someone Else\"\n\
                 SPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = [\"docs/notes.txt\", \"crates/a/tests/fonts/*\"]\n\
                 SPDX-License-Identifier = \"GPL-3.0-or-later\"\n\n\
                 [[annotations]]\npath = \"crates/a/tests/fonts/*\"\n\
                 SPDX-License-Identifier = \"OFL-1.1\"\n";
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse.to_owned()),
            ("policy/Koke.Policy.Sdk/Ok.cs", format!("// {mit}\n")),
            ("docs/notes.txt", "Notes.\n".to_owned()),
            ("crates/a/tests/fonts/f.ttf", "\u{0}\u{1}".to_owned()),
            // Fail.
            ("proto/v1/a.json", "{}\n".to_owned()),
            ("crates/a/src/y.rs", format!("// {}\n", tag())),
            ("policy/samples/x/X.cs", format!("// {mit}\n")),
            ("data/skel/new.toml", "[x]\n".to_owned()),
            ("docs/x.md", "# X\n".to_owned()),
            ("data/man/x.1", ".TH X 1\n".to_owned()),
            ("policy/Koke.Policy.Wire/W.cs", format!("// {mit}\n")),
        ],
    );

    let out = run(&root);

    let no_holder = "no REUSE.toml annotation gives it MIT and";
    assert_findings(
        &out,
        &[
            (
                "REUSE.toml",
                "the glob `policy/Koke.Policy.Gone/**` covers no file",
            ),
            ("crates/a/src/y.rs", "annotation `MIT` covers it"),
            ("data/man/x.1", "annotation `MIT` covers it"),
            ("data/skel/new.toml", no_holder),
            ("docs/x.md", "annotation `MIT` covers it"),
            ("policy/Koke.Policy.Wire/W.cs", no_holder),
            ("policy/samples/x/X.cs", no_holder),
            ("proto/v1/a.json", no_holder),
        ],
    );
}

/// An MSBuild file in an MIT area (`.csproj`, `.props`, `.targets`) pulls in only files of
/// the MIT areas (its items' paths, `Include` and `Update`, relative to it, with `\` as `/`,
/// each of a `;` list, and its `Import`s without `Sdk=`) and only the policy's own assemblies
/// through a property (`$(KokePolicyLibDir)/…`, and a property anywhere in a path, which can
/// lead out of the areas); assembly names, packages and an SDK's imports are not paths, and
/// neither is what its comments say. A file that cannot be read as XML fails.
#[test]
fn the_check_keeps_msbuild_includes_in_the_mit_areas() {
    let artifacts = Artifacts::new("check_spdx_msbuild");
    let mit = tag_of("MIT");
    let reuse = "version = 1\n\n[[annotations]]\npath = [\"policy/Koke.Policy.Sdk/**\", \
                 \"policy/Koke.Policy.Wire/**\", \"policy/Koke.Policy.Defaults/**\", \
                 \"policy/Koke.Policy.Translate/**\", \"data/skel/**\"]\n\
                 SPDX-FileCopyrightText = [\"2026 sim1222\"]\nSPDX-License-Identifier = \"MIT\"\n";
    let project = |items: &str| {
        format!(
            "<!-- {mit} -->\n<Project Sdk=\"Microsoft.NET.Sdk\">\n  <ItemGroup>\n{items}  </ItemGroup>\n</Project>\n"
        )
    };
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse.to_owned()),
            // Pass.
            (
                "policy/Koke.Policy.Sdk/Sdk.csproj",
                project(
                    "    <InternalsVisibleTo Include=\"Koke.Policy.Host\" />\n    \
                     <!-- <Compile Include=\"../Koke.Policy.Host/Z.cs\" /> -->\n    \
                     <EmbeddedResource Include=\"../../crates/koke-ir/data/kir1-ops.txt\" />\n    \
                     <EmbeddedResource Include=\"Shaders/glsl/*.glsl\" />\n",
                ),
            ),
            (
                "policy/Koke.Policy.Defaults/Defaults.csproj",
                project(
                    "    <ProjectReference Include=\"../Koke.Policy.Sdk/Sdk.csproj\" />\n    \
                     <PackageReference Include=\"Google.Protobuf\" Version=\"[3.36.2]\" />\n",
                ),
            ),
            (
                "data/skel/policy/Policy.csproj",
                format!(
                    "<!-- {mit} -->\n<Project>\n  <Import Project=\"Sdk.props\" Sdk=\"Microsoft.NET.Sdk\" />\n  \
                     <ItemGroup>\n    <Reference Include=\"Koke.Policy.Sdk\" \
                     HintPath=\"$(KokePolicyLibDir)/Koke.Policy.Sdk.dll\" Private=\"false\" />\n    \
                     <Analyzer Include=\"$(KokePolicyLibDir)/Koke.Policy.Translate.dll\" />\n  \
                     </ItemGroup>\n  <Import Project=\"Sdk.targets\" Sdk=\"Microsoft.NET.Sdk\" />\n</Project>\n"
                ),
            ),
            // Fail.
            (
                "policy/Koke.Policy.Wire/Wire.csproj",
                project("    <EmbeddedResource Include=\"../../crates/a/data/x.txt\" />\n"),
            ),
            (
                "policy/Koke.Policy.Translate/T.csproj",
                project("    <Compile Include=\"../Koke.Policy.Host/X.cs\" Link=\"X.cs\" />\n"),
            ),
            (
                "policy/Koke.Policy.Translate/List.csproj",
                project("    <Compile Include=\"T.cs;../Koke.Policy.Host/Z.cs\" />\n"),
            ),
            (
                "data/skel/other/Other.csproj",
                project("    <Analyzer Include=\"$(KokePolicyLibDir)/Koke.Policy.Host.dll\" />\n"),
            ),
            (
                "data/skel/other/Hint.csproj",
                project(
                    "    <Reference Include=\"X\">\n      \
                     <HintPath>../../../policy/Koke.Policy.Host/bin/X.dll</HintPath>\n    \
                     </Reference>\n",
                ),
            ),
            (
                "policy/Koke.Policy.Defaults/Back.csproj",
                project("    <Compile Include=\"..\\Koke.Policy.Host\\Y.cs\" />\n"),
            ),
            (
                "policy/Koke.Policy.Wire/Broken.csproj",
                format!("<!-- {mit} -->\n<Project>\n"),
            ),
            (
                "policy/Koke.Policy.Sdk/Build.props",
                project("    <Compile Include=\"../Koke.Policy.Host/P.cs\" />\n"),
            ),
            (
                "policy/Koke.Policy.Sdk/Build.targets",
                format!(
                    "<!-- {mit} -->\n<Project>\n  <Import Project=\"../../scripts/x.targets\" />\n</Project>\n"
                ),
            ),
            (
                "policy/Koke.Policy.Translate/Up.csproj",
                project("    <None Update=\"../Koke.Policy.Host/appsettings.json\" />\n"),
            ),
            (
                "policy/Koke.Policy.Defaults/Mid.csproj",
                project("    <Compile Include=\"../$(Other)/a.cs\" />\n"),
            ),
            (
                "policy/Koke.Policy.Sdk/Inside.csproj",
                project("    <EmbeddedResource Include=\"Shaders/$(Dir)/a.glsl\" />\n"),
            ),
        ],
    );

    let out = run(&root);

    let property = "outside the MIT areas (through a property only";
    assert_findings(
        &out,
        &[
            (
                "data/skel/other/Hint.csproj",
                "`<Reference>` pulls in `../../../policy/Koke.Policy.Host/bin/X.dll`",
            ),
            ("data/skel/other/Other.csproj", property),
            (
                "policy/Koke.Policy.Defaults/Back.csproj",
                "(policy/Koke.Policy.Host/Y.cs), outside the MIT areas",
            ),
            ("policy/Koke.Policy.Defaults/Mid.csproj", property),
            (
                "policy/Koke.Policy.Sdk/Build.props",
                "(policy/Koke.Policy.Host/P.cs), outside the MIT areas",
            ),
            (
                "policy/Koke.Policy.Sdk/Build.targets",
                "`<Import>` pulls in `../../scripts/x.targets` (scripts/x.targets)",
            ),
            ("policy/Koke.Policy.Sdk/Inside.csproj", property),
            (
                "policy/Koke.Policy.Translate/List.csproj",
                "(policy/Koke.Policy.Host/Z.cs), outside the MIT areas",
            ),
            (
                "policy/Koke.Policy.Translate/T.csproj",
                "(policy/Koke.Policy.Host/X.cs), outside the MIT areas",
            ),
            (
                "policy/Koke.Policy.Translate/Up.csproj",
                "`<None>` pulls in `../Koke.Policy.Host/appsettings.json`",
            ),
            (
                "policy/Koke.Policy.Wire/Broken.csproj",
                "cannot be read as MSBuild's XML",
            ),
            (
                "policy/Koke.Policy.Wire/Wire.csproj",
                "(crates/a/data/x.txt), outside the MIT areas",
            ),
        ],
    );
}

/// U1210#4 (chapter 151): what an MIT project pulls in beyond its own items. The items of a
/// file it imports resolve against the project's directory (MSBuild's rule), not the imported
/// file's; through a property only the skel's exact references pass (the SDK and the default
/// package by `HintPath`, Translate as the analyzer); a symbolic link in an MIT area fails (an
/// SDK project's globs may follow it), and a path through one is read at its target; and the
/// `Directory.Build.props` MSBuild imports implicitly holds properties only when it stands
/// outside the MIT areas (reported once, whichever projects import it). An import whose items
/// stay in the areas passes.
#[test]
fn the_check_follows_what_an_mit_project_pulls_in() {
    let artifacts = Artifacts::new("check_spdx_msbuild_follow");
    let (gpl, mit) = (tag(), tag_of("MIT"));
    let reuse = "version = 1\n\n[[annotations]]\npath = [\"policy/Koke.Policy.Sdk/**\", \
                 \"policy/Koke.Policy.Wire/**\", \"policy/Koke.Policy.Defaults/**\", \
                 \"policy/Koke.Policy.Translate/**\"]\n\
                 SPDX-FileCopyrightText = \"2026 sim1222\"\nSPDX-License-Identifier = \"MIT\"\n";
    let project = |body: &str| {
        format!("<!-- {mit} -->\n<Project Sdk=\"Microsoft.NET.Sdk\">\n{body}</Project>\n")
    };
    let items = |items: &str| project(&format!("  <ItemGroup>\n{items}  </ItemGroup>\n"));
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse.to_owned()),
            ("policy/Koke.Policy.Host/X.cs", format!("// {gpl}\n")),
            // Pass.
            (
                "policy/Koke.Policy.Translate/T.csproj",
                project("  <Import Project=\"build/Ok.props\" />\n"),
            ),
            (
                "policy/Koke.Policy.Translate/build/Ok.props",
                items("    <EmbeddedResource Include=\"Data/a.txt\" />\n"),
            ),
            (
                "policy/Koke.Policy.Translate/Skel.csproj",
                items(
                    "    <Reference Include=\"Koke.Policy.Sdk\" \
                     HintPath=\"$(KokePolicyLibDir)/Koke.Policy.Sdk.dll\" />\n    \
                     <Reference Include=\"Koke.Policy.Defaults\" \
                     HintPath=\"$(KokePolicyLibDir)/Koke.Policy.Defaults.dll\" />\n    \
                     <Analyzer Include=\"$(KokePolicyLibDir)/Koke.Policy.Translate.dll\" />\n",
                ),
            ),
            // Fail.
            (
                "policy/Koke.Policy.Sdk/Sdk.csproj",
                project("  <Import Project=\"build/Extra.props\" />\n"),
            ),
            (
                "policy/Koke.Policy.Sdk/build/Extra.props",
                items("    <Compile Include=\"../Shared.cs\" />\n"),
            ),
            (
                "policy/Koke.Policy.Wire/Wire.csproj",
                items("    <EmbeddedResource Include=\"$(X)/Koke.Policy.Sdk.dll\" />\n"),
            ),
            (
                "policy/Koke.Policy.Defaults/D.csproj",
                items("    <Compile Include=\"host/X.cs\" />\n"),
            ),
            (
                "policy/Directory.Build.props",
                format!(
                    "<!-- {gpl} -->\n<Project>\n  <ItemGroup>\n    \
                     <Compile Include=\"Koke.Policy.Host/X.cs\" />\n  </ItemGroup>\n</Project>\n"
                ),
            ),
        ],
    );
    std::os::unix::fs::symlink(
        "../Koke.Policy.Host",
        root.join("policy/Koke.Policy.Defaults/host"),
    )
    .expect("a symbolic link to make");

    let out = run(&root);

    assert_findings(
        &out,
        &[
            ("policy/Directory.Build.props", "properties only"),
            (
                "policy/Koke.Policy.Defaults/D.csproj",
                "(policy/Koke.Policy.Host/X.cs), outside the MIT areas",
            ),
            (
                "policy/Koke.Policy.Defaults/host",
                "a symbolic link in an MIT area",
            ),
            (
                "policy/Koke.Policy.Sdk/Sdk.csproj",
                "(policy/Shared.cs), outside the MIT areas",
            ),
            (
                "policy/Koke.Policy.Wire/Wire.csproj",
                "outside the MIT areas (through a property only",
            ),
        ],
    );
}

/// U1210#6 (chapter 151): REUSE 3.3 takes the last annotation that covers a file, so an MIT
/// file's copyright line is the last one's (an earlier annotation with kokeWM's line does not
/// make up for a later one with another holder, and a later one with it does for an earlier
/// one without); and the REUSE files the check does not read (a `REUSE.toml` below the top, a
/// `.license` file) fail instead of being passed over.
#[test]
fn the_check_takes_the_last_annotation_and_no_other_reuse_file() {
    let artifacts = Artifacts::new("check_spdx_reuse_last");
    let mit = tag_of("MIT");
    let reuse = "version = 1\n\n\
                 [[annotations]]\npath = \"policy/Koke.Policy.Sdk/**\"\n\
                 SPDX-FileCopyrightText = \"2026 sim1222\"\nSPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = \"policy/Koke.Policy.Sdk/data/*.json\"\n\
                 SPDX-FileCopyrightText = \"2024 Someone Else\"\nSPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = \"proto/*.json\"\nSPDX-License-Identifier = \"MIT\"\n\n\
                 [[annotations]]\npath = \"proto/a.json\"\n\
                 SPDX-FileCopyrightText = \"2026 sim1222\"\nSPDX-License-Identifier = \"MIT\"\n";
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse.to_owned()),
            // Pass.
            ("policy/Koke.Policy.Sdk/Ok.cs", format!("// {mit}\n")),
            ("proto/a.json", "{}\n".to_owned()),
            // Fail.
            ("policy/Koke.Policy.Sdk/data/a.json", "{}\n".to_owned()),
            (
                "policy/Koke.Policy.Sdk/REUSE.toml",
                "version = 1\n".to_owned(),
            ),
            ("docs/x.png.license", format!("{}\n", tag())),
        ],
    );

    let out = run(&root);

    assert_findings(
        &out,
        &[
            ("docs/x.png.license", "check-spdx does not read"),
            (
                "policy/Koke.Policy.Sdk/REUSE.toml",
                "check-spdx does not read",
            ),
            (
                "policy/Koke.Policy.Sdk/data/a.json",
                "the last REUSE.toml annotation that covers it",
            ),
        ],
    );
}

/// U1210#7 (chapter 151): a tag below the head is a tag line (a comment line of its own, as
/// in the head), not the tag's text anywhere: an MIT C# file with the text in a string passes.
/// Outside the MIT areas a source fails on one whose license its area does not allow (an MIT
/// tag below a GPL head), and passes one its area allows (a script's head in a string, as
/// `kokectl`'s completions hold); prose there may show other heads (an MIT sample in a
/// fence).
#[test]
fn the_check_reads_tag_lines_below_the_head_in_both_areas() {
    let artifacts = Artifacts::new("check_spdx_below_head");
    let (gpl, mit) = (tag(), tag_of("MIT"));
    let reuse = "version = 1\n\n[[annotations]]\npath = \"policy/Koke.Policy.Sdk/**\"\n\
                 SPDX-FileCopyrightText = \"2026 sim1222\"\nSPDX-License-Identifier = \"MIT\"\n";
    let root = tree(
        &artifacts,
        &[
            ("REUSE.toml", reuse.to_owned()),
            // Pass.
            (
                "policy/Koke.Policy.Sdk/Strings.cs",
                format!(
                    "// {mit}\nnamespace Koke;\n\nstatic class S\n{{\n    \
                     const string Tag = \"{mit}\";\n}}\n"
                ),
            ),
            (
                "crates/a/src/completions.rs",
                format!(
                    "// {gpl}\npub const BASH: &str = r\"#!/bin/bash\n# Generated.\n\n\n\
                     # {gpl}\ncomplete\n\";\n"
                ),
            ),
            (
                "docs/x.md",
                format!("<!-- {gpl} -->\n# X\n\n\n\n\n```glsl\n// {mit}\n```\n"),
            ),
            // Fail.
            (
                "crates/a/src/late.rs",
                format!("// {gpl}\npub fn f() {{}}\n\n\n\n\n// {mit}\n"),
            ),
        ],
    );

    let out = run(&root);

    assert_findings(
        &out,
        &[("crates/a/src/late.rs", "a license tag below its head")],
    );
}

/// U1210#8 (chapter 151): `REUSE.toml` is read only as far as the check can be sure REUSE 3.3
/// reads it the same: `version = 1` is required; a glob with `**/` fails (whether REUSE lets
/// it match no directory is not settled here: the check does not guess); a license given as a
/// list of one expression is that expression, and a longer list fails (the check does not
/// combine them); outside the MIT areas an annotation whose expression names MIT in any case
/// or choice fails over any file (but GPL's own expressions), while another license alone (a
/// font's OFL-1.1) passes.
#[test]
fn the_check_reads_reuse_toml_only_as_far_as_it_is_sure() {
    let mit = tag_of("MIT");
    let annotation = |path: &str, license: &str| {
        format!("[[annotations]]\npath = \"{path}\"\nSPDX-License-Identifier = {license}\n")
    };
    let notes = annotation("docs/notes.txt", "\"GPL-3.0-or-later\"");
    let cases: [(&str, String, (&str, String), Expected); 9] = [
        (
            "no_version",
            notes.clone(),
            ("docs/notes.txt", "Notes.\n".to_owned()),
            &[("REUSE.toml", "version = 1")],
        ),
        (
            "version_2",
            format!("version = 2\n\n{notes}"),
            ("docs/notes.txt", "Notes.\n".to_owned()),
            &[("REUSE.toml", "version = 1")],
        ),
        (
            "version_true",
            format!("version = true\n\n{notes}"),
            ("docs/notes.txt", "Notes.\n".to_owned()),
            &[("REUSE.toml", "version = 1")],
        ),
        (
            "globstar_slash",
            format!(
                "version = 1\n\n{}",
                annotation("docs/**/x.md", "\"GPL-3.0-or-later\"")
            ),
            ("docs/a/x.md", "# X\n".to_owned()),
            &[("REUSE.toml", "the glob `docs/**/x.md` has `**/`")],
        ),
        (
            "mit_or",
            format!(
                "version = 1\n\n{}",
                annotation("docs/notes.txt", "\"MIT OR OFL-1.1\"")
            ),
            ("docs/notes.txt", "Notes.\n".to_owned()),
            &[(
                "docs/notes.txt",
                "annotation `MIT OR OFL-1.1` covers it, outside the MIT areas",
            )],
        ),
        (
            "mit_lowercase",
            format!(
                "version = 1\n\n{}",
                annotation("docs/notes.txt", "\"OFL-1.1 AND mit\"")
            ),
            ("docs/notes.txt", "Notes.\n".to_owned()),
            &[(
                "docs/notes.txt",
                "annotation `OFL-1.1 AND mit` covers it, outside the MIT areas",
            )],
        ),
        (
            "list_of_one",
            format!(
                "version = 1\n\n{}SPDX-FileCopyrightText = \"2026 sim1222\"\n",
                annotation("policy/Koke.Policy.Sdk/**", "[\"MIT\"]")
            ),
            ("policy/Koke.Policy.Sdk/Ok.cs", format!("// {mit}\n")),
            &[],
        ),
        (
            "list_of_two",
            format!(
                "version = 1\n\n{}",
                annotation("docs/notes.txt", "[\"GPL-3.0-or-later\", \"OFL-1.1\"]")
            ),
            ("docs/notes.txt", "Notes.\n".to_owned()),
            &[("REUSE.toml", "a list of license expressions")],
        ),
        (
            "ofl_alone",
            format!(
                "version = 1\n\n{}",
                annotation("crates/a/tests/fonts/*", "\"OFL-1.1\"")
            ),
            ("crates/a/tests/fonts/f.ttf", "\u{0}\u{1}".to_owned()),
            &[],
        ),
    ];
    let mut wrong = Vec::new();
    for (case, reuse, file, expected) in cases {
        let artifacts = Artifacts::new(&format!("check_spdx_reuse_read_{case}"));
        let root = tree(&artifacts, &[("REUSE.toml", reuse), file]);

        let out = run(&root);

        if let Err(why) = compare_findings(&out, expected) {
            wrong.push(format!("{case}: {why}"));
        }
    }
    assert!(wrong.is_empty(), "REUSE.toml read wrongly:\n{wrong:#?}");
}

/// U1210#5 and #12 (chapter 151): the check requires kokeWM's license texts,
/// `LICENSES/MIT.txt` with the copyright line of kokeWM's MIT side and [`PERMISSION`] with its
/// title (ADR-001's 2026-12-10 addendum, items 3 and 5). A tree without either, or with
/// another copyright line or title, fails; one with both passes (every other test's tree).
#[test]
fn the_check_requires_the_license_texts() {
    let other = format!("MIT License\n\n{}\n", mit_copyright("2026 Someone Else"));
    let cases = [
        ("mit_missing", "LICENSES/MIT.txt", None, "is missing"),
        ("mit_holder", "LICENSES/MIT.txt", Some(other), "has no line"),
        ("permission_missing", PERMISSION, None, "is missing"),
        (
            "permission_title",
            PERMISSION,
            Some("Additional permission\n".to_owned()),
            "has no line",
        ),
    ];
    let mut wrong = Vec::new();
    for (case, path, contents, why) in cases {
        let artifacts = Artifacts::new(&format!("check_spdx_license_texts_{case}"));
        let root = tree(&artifacts, &[("src/lib.rs", format!("// {}\n", tag()))]);
        match contents {
            None => fs::remove_file(root.join(path)).expect("a license text to remove"),
            Some(text) => fs::write(root.join(path), text).expect("a license text to change"),
        }

        let out = run(&root);

        let stderr = String::from_utf8_lossy(&out.stderr);
        let found: Vec<_> = stderr
            .lines()
            .filter_map(|l| l.strip_prefix("check-spdx: "))
            .filter_map(|l| l.split_once(": "))
            .collect();
        if out.status.code() != Some(1)
            || found.len() != 1
            || found[0].0 != path
            || !found[0].1.contains(why)
        {
            wrong.push(format!("{case}: {:?}\n{stderr}", out.status.code()));
        }
    }
    assert!(wrong.is_empty(), "license texts not required:\n{wrong:#?}");
}

/// The workspace itself passes (as `scripts/check.sh` requires).
#[test]
fn the_workspace_passes_the_spdx_check() {
    let out = run(&workspace());

    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The annotations of the workspace's `REUSE.toml`, in their order.
fn reuse_annotations() -> Vec<toml::Table> {
    let text = fs::read_to_string(workspace().join("REUSE.toml")).expect("REUSE.toml reads");
    let mut document: toml::Table = text.parse().expect("REUSE.toml parses");
    match document.remove("annotations") {
        Some(toml::Value::Array(annotations)) => annotations
            .into_iter()
            .map(|a| match a {
                toml::Value::Table(table) => table,
                other => panic!("REUSE.toml: an annotation that is not a table: {other}"),
            })
            .collect(),
        other => panic!("REUSE.toml: no [[annotations]] ({other:?})"),
    }
}

/// The strings of an annotation's `key`, which holds one string or a list of them.
fn annotation_strings(annotation: &toml::Table, key: &str) -> Vec<String> {
    match annotation.get(key) {
        None => Vec::new(),
        Some(toml::Value::String(s)) => vec![s.clone()],
        Some(toml::Value::Array(list)) => list
            .iter()
            .map(|v| v.as_str().expect("a string").to_owned())
            .collect(),
        Some(other) => panic!("REUSE.toml: `{key}` is {other}"),
    }
}

/// Whether a `REUSE.toml` path glob matches `path` (REUSE 3.3): `*` within a directory,
/// `**` across directories, `\` taking the next character as it is.
fn reuse_glob_matches(glob: &str, path: &str) -> bool {
    let rest_from = |end: usize| {
        let mut at: Vec<usize> = path[..end].char_indices().map(|(i, _)| i).collect();
        at.push(end);
        at
    };
    if let Some(rest) = glob.strip_prefix("**") {
        return rest_from(path.len())
            .into_iter()
            .any(|i| reuse_glob_matches(rest, &path[i..]));
    }
    if let Some(rest) = glob.strip_prefix('*') {
        let directory_end = path.find('/').unwrap_or(path.len());
        return rest_from(directory_end)
            .into_iter()
            .any(|i| reuse_glob_matches(rest, &path[i..]));
    }
    let glob = match glob.strip_prefix('\\') {
        Some(escaped) if !escaped.is_empty() => escaped,
        _ => glob,
    };
    let mut glob_chars = glob.chars();
    match (glob_chars.next(), path.chars().next()) {
        (None, None) => true,
        (Some(g), Some(p)) if g == p => {
            reuse_glob_matches(glob_chars.as_str(), &path[p.len_utf8()..])
        }
        _ => false,
    }
}

/// The license, the copyright lines (sorted) and the `precedence` (None where it sets none)
/// that `REUSE.toml` gives `path`: those of the last annotation whose globs match it
/// (REUSE 3.3), if any does.
fn effective_annotation(
    annotations: &[toml::Table],
    path: &str,
) -> Option<(String, Vec<String>, Option<String>)> {
    let annotation = annotations.iter().rev().find(|a| {
        annotation_strings(a, "path")
            .iter()
            .any(|glob| reuse_glob_matches(glob, path))
    })?;
    let license = annotation_strings(annotation, &format!("SPDX-License-{}", "Identifier"));
    let mut holders = annotation_strings(annotation, &format!("SPDX-File{}", "CopyrightText"));
    holders.sort();
    let precedence = annotation.get("precedence").map(|p| match p {
        toml::Value::String(s) => s.clone(),
        other => panic!("REUSE.toml: `precedence` is {other}"),
    });
    Some((license.join(" "), holders, precedence))
}

/// Whether `glob` has `**` only as the whole glob or as its whole last segment (`dir/**`).
/// An escaped star next to another counts as `**` too, which only fails closed.
fn double_star_only_as_last_segment(glob: &str) -> bool {
    match glob.find("**") {
        None => true,
        Some(at) => (at == 0 || glob[..at].ends_with('/')) && at + 2 == glob.len(),
    }
}

/// The globs of `REUSE.toml` as REUSE 3.3 reads them, which the table below relies on.
#[test]
fn reuse_globs_take_star_within_a_directory_and_double_star_across() {
    assert!(reuse_glob_matches(
        "third_party/*/README.md",
        "third_party/smithay/README.md"
    ));
    assert!(!reuse_glob_matches(
        "third_party/*/README.md",
        "third_party/smithay/src/README.md"
    ));
    assert!(reuse_glob_matches(
        "third_party/smithay/**",
        "third_party/smithay/src/utils/user_data.rs"
    ));
    assert!(reuse_glob_matches(
        "fonts/NotoSans-*.ttf",
        "fonts/NotoSans-Bold.ttf"
    ));
    assert!(!reuse_glob_matches(
        "fonts/NotoSans-*.ttf",
        "fonts/NotoSansCJKjp-Regular.ttf"
    ));
    assert!(reuse_glob_matches("a/\\*.txt", "a/*.txt"));
    assert!(!reuse_glob_matches("a/\\*.txt", "a/b.txt"));
}

/// `REUSE.toml` uses `**` only as a whole glob or a whole last segment (`dir/**`), where
/// [`reuse_glob_matches`] and `check-spdx.sh` (`**` as any characters, `/` too: ADR-001's
/// Z10 addendum) cover the same files as a reading of `**` by whole directories. Elsewhere
/// the readings part: by characters `a/**/b` does not match `a/b`, by directories it does,
/// and which one REUSE 3.3 means is not settled offline (no copy of the spec or of the reuse
/// tool here). So a glob of another form fails here, until both resolvers follow one
/// confirmed rule.
#[test]
fn reuse_toml_uses_double_star_only_as_a_last_segment() {
    for glob in [
        "**",
        "third_party/smithay/**",
        "third_party/*/README.md",
        "a/\\*\\*",
    ] {
        assert!(
            double_star_only_as_last_segment(glob),
            "`{glob}` is refused"
        );
    }
    for glob in ["a/**/b", "**/b", "a/**.x", "a/b**", "a/***", "a/**/**"] {
        assert!(!double_star_only_as_last_segment(glob), "`{glob}` passes");
    }
    let globs: Vec<String> = reuse_annotations()
        .iter()
        .flat_map(|a| annotation_strings(a, "path"))
        .collect();
    assert!(
        globs.iter().any(|g| g.ends_with("/**")),
        "REUSE.toml has no `dir/**` glob: {globs:?}"
    );
    let unsettled: Vec<&String> = globs
        .iter()
        .filter(|g| !double_star_only_as_last_segment(g))
        .collect();
    assert!(
        unsettled.is_empty(),
        "REUSE.toml: `**` other than as a whole glob or last segment: {unsettled:?}"
    );
}

/// The annotation that applies to each file whose holders are not its directory's (REUSE 3.3
/// applies the last that matches): kokeWM's changes to the vendored crates (each
/// `kokewm.patch`, the two files drm-ffi's patch adds) and its notes on them carry its
/// copyright line besides the upstream ones; the code Smithay took from lockless its holder;
/// each font subset its own font's holder, and the license text beside them none; the copies
/// of wayland-protocols' files the holders in their heads (ADR-001's addendum of 2026-12-11);
/// the copies of third parties' notices the package installs (`data/licenses/`) their
/// holders and licenses (none for a license text that names none), and kokeWM's notes beside
/// them GPL-3.0-or-later.
/// A file of a vendored tree with no notice of its own keeps its crate's holders.
/// Only the annotation of the file Smithay took from lockless, whose own notice is in it, sets
/// `precedence`, to `aggregate` (for the reason `REUSE.toml` gives beside it). The table pins
/// the key, not what each value does (unverified here: ADR-001's addendum of 2026-12-11).
#[test]
fn reuse_toml_gives_each_file_its_holders() {
    const USER_DATA: &str = "third_party/smithay/src/utils/user_data.rs";
    const SMITHAY: &str = "2017 Victor Berger and Victoria Brekenfeld";
    const WAYLAND_BACKEND: &str = "2015 Elinor Berger";
    const KOKEWM: &str = "2026 sim1222";
    const NOTO: &str = "2022 The Noto Project Authors";
    const ADOBE: &str = "2014-2021 Adobe";
    const FONTS: &str = "crates/koke-text/tests/fonts";
    const CM: &str = "docs/research/evidence/m5b-cm";
    let fonts = |file: &str| format!("{FONTS}/{file}");
    let cm = |file: &str| format!("{CM}/{file}");
    let table: Vec<(String, &str, Vec<&str>)> = vec![
        (
            "third_party/smithay/kokewm.patch".into(),
            "MIT",
            vec![SMITHAY, KOKEWM],
        ),
        (
            "third_party/wayland-backend/kokewm.patch".into(),
            "MIT",
            vec![WAYLAND_BACKEND, KOKEWM],
        ),
        (
            "third_party/drm-ffi/kokewm.patch".into(),
            "MIT",
            vec![KOKEWM],
        ),
        (
            "third_party/drm-ffi/src/fake_kernel.rs".into(),
            "MIT",
            vec![KOKEWM],
        ),
        (
            "third_party/drm-ffi/src/tests.rs".into(),
            "MIT",
            vec![KOKEWM],
        ),
        ("third_party/drm-ffi/src/mode.rs".into(), "MIT", vec![]),
        (
            USER_DATA.into(),
            "MIT",
            vec![SMITHAY, "Diggory Blake <diggsey@googlemail.com>"],
        ),
        (
            "third_party/smithay/src/lib.rs".into(),
            "MIT",
            vec![SMITHAY],
        ),
        (
            "third_party/smithay/src/wayland/shell/xdg/mod.rs".into(),
            "MIT",
            vec![SMITHAY],
        ),
        (
            "third_party/wayland-backend/src/lib.rs".into(),
            "MIT",
            vec![WAYLAND_BACKEND],
        ),
        ("third_party/README.md".into(), "MIT", vec![KOKEWM]),
        ("third_party/smithay/README.md".into(), "MIT", vec![KOKEWM]),
        ("third_party/drm-ffi/README.md".into(), "MIT", vec![KOKEWM]),
        (
            "third_party/wayland-backend/README.md".into(),
            "MIT",
            vec![KOKEWM],
        ),
        (fonts("NotoSans-Regular.subset.ttf"), "OFL-1.1", vec![NOTO]),
        (fonts("NotoSans-Bold.subset.ttf"), "OFL-1.1", vec![NOTO]),
        (
            fonts("NotoSansCJKjp-Regular.subset.otf"),
            "OFL-1.1",
            vec![ADOBE],
        ),
        (
            fonts("NotoSansCJKsc-Regular.subset.otf"),
            "OFL-1.1",
            vec![ADOBE],
        ),
        (
            fonts("NotoColorEmoji.subset.ttf"),
            "OFL-1.1",
            vec!["2022 Google Inc."],
        ),
        (fonts("OFL.txt"), "OFL-1.1", vec![]),
        (
            cm("color-management-v1.xml"),
            "MIT",
            vec![
                "2019 Sebastian Wick",
                "2019 Erwin Burema",
                "2020 AMD",
                "2020-2024 Collabora, Ltd.",
                "2024 Xaver Hugl",
                "2022-2025 Red Hat, Inc.",
            ],
        ),
        (
            cm("color-representation-v1.xml"),
            "MIT",
            vec![
                "2022 Simon Ser",
                "2022 Red Hat, Inc.",
                "2022 Collabora, Ltd.",
                "2022-2025 Red Hat, Inc.",
            ],
        ),
        (
            "crates/kokewm-core/protocols/xdg-session-management-v1.xml".into(),
            "MIT",
            vec![
                "2018 Mike Blumenkrantz",
                "2018 Samsung Electronics Co., Ltd",
                "2018 Red Hat Inc.",
            ],
        ),
        (
            "data/licenses/kokewm/wlroots.txt".into(),
            "MIT",
            vec![
                "2017, 2018 Drew DeVault",
                "2014 Jari Vetoniemi",
                "2023 The wlroots contributors",
            ],
        ),
        (
            "data/licenses/kokewm/compiz-wobbly.txt".into(),
            "HPND-sell-variant",
            vec!["2005 Novell, Inc.", "2014 Scott Moreau"],
        ),
        (
            "data/licenses/kokewm/lockless.txt".into(),
            "MIT",
            vec!["Diggory Blake <diggsey@googlemail.com>"],
        ),
        (
            "data/licenses/kokewm/pipewire-spa.txt".into(),
            "MIT",
            vec!["2018 Wim Taymans"],
        ),
        (
            "data/licenses/kokewm/INDEX.tsv".into(),
            "GPL-3.0-or-later",
            vec![KOKEWM],
        ),
        (
            "data/licenses/nuget/Google.Protobuf-3.36.2/LICENSE".into(),
            "BSD-3-Clause",
            vec!["2008 Google Inc."],
        ),
        (
            "data/licenses/nuget/Google.Protobuf-3.36.2/FALLBACK.txt".into(),
            "GPL-3.0-or-later",
            vec![KOKEWM],
        ),
        (
            "data/licenses/nuget/Microsoft.CodeAnalysis.Common-5.9.0/NOTICES.tsv".into(),
            "GPL-3.0-or-later",
            vec![KOKEWM],
        ),
        (
            "data/licenses/nuget/Microsoft.CodeAnalysis.CSharp-5.9.0/NOTICES.tsv".into(),
            "GPL-3.0-or-later",
            vec![KOKEWM],
        ),
        (
            "data/licenses/nuget/Microsoft.CodeAnalysis.Analyzers-5.9.0-1.26328.17/NOTICES.tsv"
                .into(),
            "GPL-3.0-or-later",
            vec![KOKEWM],
        ),
        (
            "data/licenses/crates/gbm-sys-0.4.0/LICENSE".into(),
            "MIT",
            vec!["2017 Victor Brekenfeld"],
        ),
        (
            "data/licenses/crates/profiling-1.0.18/LICENSE-APACHE.txt".into(),
            "Apache-2.0",
            vec![],
        ),
        (
            "data/licenses/crates/profiling-procmacros-1.0.18/LICENSE-MIT.txt".into(),
            "MIT",
            vec!["Philip Degarmo <aclysma@gmail.com>"],
        ),
        (
            "data/licenses/crates/harfrust-0.5.2/LICENSE".into(),
            "MIT",
            vec!["HarfBuzz developers", "2020 Yevhenii Reizner"],
        ),
        (
            "data/licenses/crates/garde-0.23.0/LICENSE-MIT".into(),
            "MIT",
            vec!["2022 Jan Procházka"],
        ),
        (
            "data/licenses/crates/garde_derive-0.23.0/LICENSE-APACHE".into(),
            "Apache-2.0",
            vec!["2021 Jan Procházka"],
        ),
        (
            "data/licenses/crates/jsonschema-graph-0.66.1/LICENSE".into(),
            "MIT",
            vec!["2020-2026 Dmitry Dygalo"],
        ),
        (
            "data/licenses/crates/uuid-simd-0.8.0/LICENSE".into(),
            "MIT",
            vec!["2021 Nugine"],
        ),
        (
            "data/licenses/crates/regex-syntax-0.8.12/EXTRA.tsv".into(),
            "GPL-3.0-or-later",
            vec![KOKEWM],
        ),
        (
            "data/licenses/crates/taffy-0.12.1/LICENSE-MIT.txt".into(),
            "MIT",
            vec![
                "Alice Cecile <alice.i.cecile@gmail.com>",
                "Johnathan Kelley <jkelleyrtp@gmail.com>",
                "Nico Burns <nico@nicoburns.com>",
            ],
        ),
        (
            cm("COPYING.wayland-protocols"),
            "MIT",
            vec![
                "2008-2013 Kristian Høgsberg",
                "2010-2013 Intel Corporation",
                "2013 Rafael Antognolli",
                "2013 Jasper St. Pierre",
                "2014 Jonas Ådahl",
                "2014 Jason Ekstrand",
                "2014-2015 Collabora, Ltd.",
                "2015 Red Hat Inc.",
            ],
        ),
    ];
    let annotations = reuse_annotations();

    let mut wrong = Vec::new();
    for (path, license, holders) in &table {
        assert!(
            workspace().join(path).is_file(),
            "{path} is not in the tree"
        );
        let mut holders: Vec<String> = holders.iter().map(|h| (*h).to_owned()).collect();
        holders.sort();
        let precedence = (path == USER_DATA).then(|| "aggregate".to_owned());
        let expected = Some((license.to_string(), holders, precedence));
        let found = effective_annotation(&annotations, path);
        if found != expected {
            wrong.push(format!("{path}: expected {expected:?}, found {found:?}"));
        }
    }
    assert!(wrong.is_empty(), "REUSE.toml:\n{}", wrong.join("\n"));
}
