// SPDX-License-Identifier: GPL-3.0-or-later
//! `scripts/check-forbidden.sh` on trees of its own: it fails on code (doctests included),
//! scripts, configuration and build files that name a way to inject input into a real seat
//! or the user's desktop, wherever they are in the tree, and passes comments, words that
//! merely contain those names, prose and recorded logs.
//!
//! The forbidden names are assembled at run time (`forbidden`), so that this file passes
//! the check it tests.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::artifacts::Artifacts;

const SCRIPT: &str = "scripts/check-forbidden.sh";

/// The workspace root.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A forbidden name from its two halves.
fn forbidden(head: &str, tail: &str) -> String {
    format!("{head}{tail}")
}

fn run(root: &Path) -> Output {
    Command::new(workspace().join(SCRIPT))
        .arg(root)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("cannot run {SCRIPT}: {e}"))
}

/// A tree of `files` (path, contents) in the test's artifacts.
fn tree(artifacts: &Artifacts, files: &[(&str, String)]) -> PathBuf {
    let root = artifacts.path("tree");
    for (path, contents) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, contents).unwrap();
    }
    root
}

/// The `file:line` of each finding the script reports.
fn findings(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter_map(|l| l.strip_prefix("check-forbidden: "))
        .filter_map(|l| {
            let (file, rest) = l.split_once(':')?;
            let (line, _) = rest.split_once(':')?;
            Some(format!("{file}:{line}"))
        })
        .collect()
}

#[test]
fn the_check_fails_on_each_way_into_a_real_seat() {
    let artifacts = Artifacts::new("check_forbidden_fails");
    let kernel_device = forbidden("uin", "put");
    let crate_name = forbidden("evd", "ev");
    let typer = forbidden("wt", "ype");
    let root = tree(
        &artifacts,
        &[
            (
                "crates/a/tests/inject.rs",
                format!("fn main() {{\n    let _ = std::process::Command::new(\"{typer}\");\n}}\n"),
            ),
            (
                "crates/a/src/dev.rs",
                format!("const DEV: &str = \"/dev/{kernel_device}\";\n"),
            ),
            (
                "scripts/press.sh",
                format!("#!/bin/sh\n{} key 28:1 28:0\n", forbidden("ydo", "tool")),
            ),
            (
                "scripts/replay.py",
                format!("import os\nos.system('{}-play')\n", forbidden("eve", "mu")),
            ),
            (
                "crates/b/src/raw.rs",
                format!(
                    "// the node\nlet node = \"{}event3\";\n",
                    forbidden("/dev/inp", "ut/")
                ),
            ),
            (
                "crates/b/Cargo.toml",
                format!("[dev-dependencies]\n{crate_name} = \"0.12\"\n"),
            ),
            (
                "crates/c/Cargo.toml",
                format!(
                    "[dependencies]\n{}.workspace = true\n",
                    forbidden("input-li", "nux")
                ),
            ),
            // The ways in that an earlier version of the check missed.
            (
                "scripts/keys.py",
                format!(
                    "from {crate_name} import UI{}\ndev = UI{}()\n",
                    "nput", "nput"
                ),
            ),
            (
                "crates/d/Cargo.toml",
                format!(
                    "[package]\nname = \"d\"\n\n[dependencies.{crate_name}]\nversion = \"0.12\"\n"
                ),
            ),
            (
                "crates/e/Cargo.toml",
                format!(
                    "[dependencies]\nkeys = {{ package = \"{crate_name}\", version = \"0.12\" }}\n"
                ),
            ),
            (
                "crates/e/src/ffi.rs",
                format!(
                    "unsafe {{ lib{crate_name}_{kernel_device}_create_from_device(dev, fd, &mut out) }};\n"
                ),
            ),
            (
                "crates/e/src/handle.rs",
                format!(
                    "use {}::UI{}Handle;\n",
                    forbidden("input_li", "nux"),
                    "nput"
                ),
            ),
            (
                "scripts/daemon.sh",
                format!("#!/bin/sh\n{}d &\n", forbidden("ydo", "tool")),
            ),
            ("scripts/press", format!("#!/bin/sh\n{typer} -k Return\n")),
            (
                "docs/research/evidence/x3-spike/sway/config",
                format!("# the host\nexec {typer} hello\n"),
            ),
            (
                "docs/research/evidence/x1-spike/probe.c",
                format!("#include <lib{crate_name}/lib{crate_name}-{kernel_device}.h>\n"),
            ),
            (
                "docs/research/evidence/x1-spike/run.sh",
                format!(
                    "#!/bin/sh\nsudo {}-event /dev/null\n",
                    forbidden("EVE", "MU")
                ),
            ),
            // The user's X server through an inherited DISPLAY.
            (
                "scripts/x11-type.sh",
                format!("#!/bin/sh\n{} type hello\n", forbidden("xdo", "tool")),
            ),
            (
                "scripts/x11-key.sh",
                format!("#!/bin/sh\n{} 'key Return'\n", forbidden("x", "te")),
            ),
            (
                "crates/f/src/xt.rs",
                format!(
                    "use x11rb::protocol::{};\nunsafe {{ {}FakeKeyEvent(dpy, 38, 1, 0) }};\n",
                    forbidden("x", "test"),
                    forbidden("X", "Test")
                ),
            ),
            // Build files that run commands: MSBuild's (the C# policy) and make's.
            (
                "docs/research/evidence/x2-spike/cs/A.csproj",
                format!(
                    "<Project>\n  <Target Name=\"T\" AfterTargets=\"Build\">\n    <Exec Command=\"{typer} hello\" />\n  </Target>\n</Project>\n"
                ),
            ),
            (
                "policy/Directory.Build.targets",
                format!(
                    "<Project>\n  <!-- the tests -->\n  <Exec Command=\"{} type hello\" />\n</Project>\n",
                    forbidden("ydo", "tool")
                ),
            ),
            ("Makefile", format!("test:\n\t{typer} hello\n")),
            // Doctests: `cargo test` runs the fenced blocks of doc comments.
            (
                "crates/f/src/lib.rs",
                format!(
                    "//! The crate.\n//!\n//! ~~~\n//! std::process::Command::new(\"{typer}\").status().unwrap();\n//! ~~~\n\
                     /// Opens it.\n///\n/// ```no_run\n/// # let dev = \"/dev/{kernel_device}\";\n\
                     /// let _ = std::fs::File::open(\"/dev/{kernel_device}\");\n/// ```\npub fn f() {{}}\n"
                ),
            ),
        ],
    );

    let out = run(&root);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let mut found = findings(&out);
    found.sort();
    assert_eq!(
        found,
        [
            "Makefile:2",
            "crates/a/src/dev.rs:1",
            "crates/a/tests/inject.rs:2",
            "crates/b/Cargo.toml:2",
            "crates/b/src/raw.rs:2",
            "crates/c/Cargo.toml:2",
            "crates/d/Cargo.toml:4",
            "crates/e/Cargo.toml:2",
            "crates/e/src/ffi.rs:1",
            "crates/e/src/handle.rs:1",
            "crates/f/src/lib.rs:10",
            "crates/f/src/lib.rs:4",
            "crates/f/src/lib.rs:9",
            "crates/f/src/xt.rs:1",
            "crates/f/src/xt.rs:2",
            "docs/research/evidence/x1-spike/probe.c:1",
            "docs/research/evidence/x1-spike/run.sh:2",
            "docs/research/evidence/x2-spike/cs/A.csproj:3",
            "docs/research/evidence/x3-spike/sway/config:2",
            "policy/Directory.Build.targets:3",
            "scripts/daemon.sh:2",
            "scripts/keys.py:1",
            "scripts/keys.py:2",
            "scripts/press.sh:2",
            "scripts/press:2",
            "scripts/replay.py:2",
            "scripts/x11-key.sh:2",
            "scripts/x11-type.sh:2",
        ],
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Comments may name the tools (to say that they are not used), longer words that contain
/// a name (`ViewType`, `newtype`, `menuInput`, `EVDEV_OFFSET`, `context`, `nextest`) are not
/// the name, and prose and recorded logs are not code. A doc comment's prose is a comment;
/// only its fenced blocks are code.
#[test]
fn the_check_passes_comments_and_longer_words() {
    let artifacts = Artifacts::new("check_forbidden_passes");
    let kernel_device = forbidden("uin", "put");
    let typer = forbidden("wt", "ype");
    let crate_name = forbidden("evd", "ev");
    let root = tree(
        &artifacts,
        &[
            (
                "crates/a/src/vk.rs",
                format!(
                    "// {typer}'s own keymap is not applied.\n/// Never {kernel_device}.\nfn f() {{}}\n"
                ),
            ),
            (
                "crates/a/src/image.rs",
                "let t = vk::ImageViewType::TYPE_2D; // a newtype\n".to_owned(),
            ),
            (
                "scripts/run.sh",
                format!("#!/bin/sh\n# no {typer} here\necho ok\n"),
            ),
            (
                "crates/a/Cargo.toml",
                format!(
                    "[dependencies]\n# {crate_name} is read by libinput, not by us\ninput = \"0.10\"\n"
                ),
            ),
            (
                "crates/a/src/keys.rs",
                format!(
                    "const {}_OFFSET: u32 = 8;\nlet menuInput = 0;\nlet context = 0; // cargo nextest\n",
                    crate_name.to_uppercase()
                ),
            ),
            (
                "crates/a/src/doc.rs",
                format!(
                    "/// ```\n/// let x = 1;\n/// ```\n/// Never {typer}.\n// ```\n/// The {crate_name} code.\nfn g() {{}}\n"
                ),
            ),
            (
                "docs/research/evidence/x2-spike/cs/B.csproj",
                format!("<Project>\n  <!-- no {typer} here -->\n</Project>\n"),
            ),
            (
                "crates/a/Makefile",
                format!("# no {typer} here\nall:\n\techo ok\n"),
            ),
            ("docs/notes.md", format!("{typer} is prose, not code\n")),
            (
                "docs/research/evidence/x1-spike/sway.log",
                format!("[libinput] event3: {crate_name} device\n"),
            ),
            ("docs/research/evidence/x1-spike/data", format!("{typer}\n")),
        ],
    );

    let out = run(&root);

    assert!(out.status.success(), "{out:?}");
    assert!(findings(&out).is_empty(), "{out:?}");
}

/// The files that start a session's programs or open devices without a `#!` line are
/// scanned too: desktop entries, systemd units and D-Bus service files, MSBuild's and
/// other XML, udev rules, and pacman's PKGBUILD and install scripts; their comment lines
/// are not code.
#[test]
fn the_check_fails_on_session_service_and_package_files() {
    let artifacts = Artifacts::new("check_forbidden_service_files");
    let typer = forbidden("wt", "ype");
    let daemon = forbidden("ydo", "tool");
    let kernel_device = forbidden("uin", "put");
    let root = tree(
        &artifacts,
        &[
            (
                "data/kokewm.desktop",
                format!("[Desktop Entry]\n# no {typer} here\nExec={typer} hello\n"),
            ),
            (
                "data/systemd/keys.service",
                format!("[Unit]\nDescription=k\n\n[Service]\nExecStart=/usr/bin/{daemon}d\n"),
            ),
            (
                "data/systemd/keys.socket",
                format!("[Socket]\nListenStream=%t/{daemon}_socket\n"),
            ),
            (
                "data/dbus-1/services/org.kokewm.Keys.service",
                format!("[D-BUS Service]\nName=org.kokewm.Keys\nExec={typer} hello\n"),
            ),
            (
                "policy/build/keys.xml",
                format!(
                    "<?xml version=\"1.0\"?>\n<!-- no {typer} here -->\n<Project><Target \
                     Name=\"T\"><Exec Command=\"{typer} hello\" /></Target></Project>\n"
                ),
            ),
            (
                "PKGBUILD",
                format!("# Maintainer: k\npkgname=kokewm\ndepends=('{daemon}')\n"),
            ),
            (
                "kokewm.install",
                format!("post_install() {{\n  modprobe {kernel_device}\n}}\n"),
            ),
            (
                "data/udev/70-kokewm.rules",
                format!("# keys\nKERNEL==\"{kernel_device}\", MODE=\"0666\"\n"),
            ),
        ],
    );

    let out = run(&root);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let mut found = findings(&out);
    found.sort();
    assert_eq!(
        found,
        [
            "PKGBUILD:3",
            "data/dbus-1/services/org.kokewm.Keys.service:3",
            "data/kokewm.desktop:3",
            "data/systemd/keys.service:5",
            "data/systemd/keys.socket:2",
            "data/udev/70-kokewm.rules:2",
            "kokewm.install:2",
            "policy/build/keys.xml:3",
        ],
        "{out:?}"
    );
}

/// The workspace itself passes (as `scripts/check.sh` requires), the script included.
#[test]
fn the_workspace_passes_the_check() {
    let out = run(&workspace());

    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
